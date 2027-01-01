//! Shared delivery for the current profile's unattended runs.
use reqwest::Url;
use serde_json::{json, Value};
use std::sync::OnceLock;
use std::time::Duration;

fn parse_webhook_url(raw: &str) -> Result<Url, String> {
    let raw = raw.trim();
    let invalid = "请输入包含主机名的 http:// 或 https:// Webhook 地址";
    // URL parsers can repair a missing authority (e.g. https:///path).
    let (scheme, rest) = raw.split_once("://").ok_or(invalid)?;
    let url = Url::parse(raw).map_err(|_| invalid)?;
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        || rest.starts_with(['/', '\\'])
        || !url.has_host()
    {
        return Err(invalid.into());
    }
    Ok(url)
}

pub(crate) fn validate_webhook_url(raw: &str) -> Result<String, String> {
    parse_webhook_url(raw)?;
    Ok(raw.trim().to_owned())
}

// Local failures may include arbitrary subprocess arguments, paths and device IDs.
// Only a fixed description, never the original error, can cross the network.
pub(crate) fn error_summary(message: &str) -> &'static str {
    let lower = message.to_ascii_lowercase();
    if [
        "offline",
        "disconnect",
        "device not found",
        "no devices",
        "设备不在线",
        "设备已断开",
        "设备离线",
        "设备未连接",
    ]
    .iter()
    .any(|s| lower.contains(s))
    {
        "ADB 设备连接异常或已断开，请检查设备连接后重试"
    } else if lower.contains("sidecar") || lower.contains("mash-cv") {
        "识别服务异常，请检查识别服务后重试"
    } else if lower.contains("adb") {
        "ADB 设备操作失败，请检查设备连接后重试"
    } else if message.contains("确认框文字未认全") {
        "吃苹果的确认框没认全，未点击确认，请核对画面后重新开始"
    } else if message.contains("苹果的库存状态") {
        "没认出苹果库存，未继续使用道具，请核对画面后重新开始"
    } else if message.contains("编队与任务") && message.contains("不一致") {
        "游戏编队与任务设置不一致，请核对从者和礼装"
    } else if message.contains("无法识别当前画面") {
        "无法识别当前画面，请在本机核对游戏画面"
    } else if message.contains("补给任务记录") {
        "无法读取补给任务记录，请在本机核对补给进度"
    } else if message.contains("等待确认") || message.contains("人工确认") {
        "等待确认，请在本机核对任务"
    } else if message.contains("败北") || message.contains("续关") {
        "战斗未通关，请在本机核对游戏画面"
    } else if message.contains("体力") || message.contains("AP 恢复") {
        "请在本机核对体力状态"
    } else if message.contains("超时") || lower.contains("timed out") {
        "识别超时"
    } else if message.contains("识别失败") {
        "识别失败"
    } else if message.contains("羁绊") || message.contains("换人") {
        "请在本机核对羁绊及编队状态"
    } else if message.contains("熔断") {
        "连续失败触发熔断，请在本机查看调度记录"
    } else {
        "请在本机查看任务详情"
    }
}

/// Outgoing messages must omit entire paths (including filenames), even for
/// errors assembled outside the diagnostic logger.
pub(crate) fn sanitize_webhook_text(raw: &str) -> String {
    static PRIVATE: OnceLock<regex::Regex> = OnceLock::new();
    let private = PRIVATE.get_or_init(|| {
        regex::Regex::new(concat!(
            r#"(?i)(?:/(?:users|home|private|tmp|var|opt|data|volumes|mnt|media)/|(?-u:\b)[a-z]:[\\/])[^"'，。；\r\n]+"#,
            r#"|(?:--serial|-s)(?:=|\s+|["']\s*,\s*)["']?[a-z0-9_.:\-]+"#,
            r#"|(?:设备(?:不在线|已断开|离线|序列号)?|device\b)\s*[:：]?\s*["']?[a-z0-9_.:\-]+"#,
            r#"|emulator-\d+|[a-z0-9_.\-]+:\d{1,5}(?-u:\b)"#,
            r#"|(?-u:\b)[a-z0-9]{2,}\d{6,}[a-z0-9]*(?-u:\b)"#,
        ))
        .unwrap()
    });
    let clean = private.replace_all(raw, "[已脱敏]");
    crate::recognition_diagnostics::logs::redact_text(&clean, &[])
}

pub(crate) fn build_webhook_payload(event: &str, title: &str, message: &str) -> Value {
    let event = sanitize_webhook_text(event);
    let title = sanitize_webhook_text(title);
    let message = sanitize_webhook_text(message);
    json!({
        "msg_type": "text",
        "content": { "text": format!("【{title}】{message}") },
        "title": title,
        "text": message,
        "event": event,
        "message": message,
        "timestamp": chrono::Utc::now().timestamp(),
    })
}

fn payload_for_endpoint(url: &Url, event: &str, title: &str, message: &str) -> Value {
    let mut payload = build_webhook_payload(event, title, message);
    // Native DingTalk and WeCom bots expect text.content instead of a flat text field.
    if matches!(
        url.host_str(),
        Some("oapi.dingtalk.com" | "qyapi.weixin.qq.com")
    ) {
        payload["msgtype"] = json!("text");
        payload["text"] = json!({ "content": payload["content"]["text"] });
    }
    payload
}

fn webhook_request(
    url: &str,
    event: &str,
    title: &str,
    message: &str,
) -> Result<reqwest::RequestBuilder, String> {
    let url = parse_webhook_url(url)?;
    let payload = payload_for_endpoint(&url, event, title, message);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "无法初始化 Webhook 网络连接")?;
    Ok(client.post(url).json(&payload))
}

pub(crate) async fn send_webhook(
    url: &str,
    event: &str,
    title: &str,
    message: &str,
) -> Result<(), String> {
    let response = webhook_request(url, event, title, message)?
        .send()
        .await
        .map_err(|err| {
            // Never print a webhook URL: it frequently includes the bot token.
            if err.is_timeout() {
                "Webhook 请求超时（10 秒），请检查网络后重试"
            } else {
                "Webhook 请求失败，请检查网络和推送地址"
            }
        })?;
    check_webhook_response(response).await
}

async fn check_webhook_response(mut response: reqwest::Response) -> Result<(), String> {
    check_webhook_status(response.status())?;
    let fields: &[&str] = match response.url().host_str() {
        Some("open.feishu.cn" | "open.larksuite.com") => &["code", "StatusCode"],
        Some("oapi.dingtalk.com" | "qyapi.weixin.qq.com") => &["errcode"],
        _ => return Ok(()),
    };
    const MAX_BYTES: usize = 16 * 1024;
    let mut body = Vec::new();
    while body.len() < MAX_BYTES {
        let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| "无法读取 Webhook 机器人响应，请重试")?
        else {
            break;
        };
        body.extend_from_slice(&chunk[..chunk.len().min(MAX_BYTES - body.len())]);
    }
    if let Ok(value) = serde_json::from_slice::<Value>(&body) {
        for field in fields {
            if let Some(code) = value[*field].as_i64().filter(|&code| code != 0) {
                return Err(format!(
                    "Webhook 接收端拒收（业务错误码 {code}），请检查机器人关键词或签名安全设置"
                ));
            }
        }
    }
    Ok(())
}

fn check_webhook_status(status: reqwest::StatusCode) -> Result<(), String> {
    if !status.is_success() {
        return Err(format!(
            "Webhook 推送失败（HTTP {status}），请检查地址和接收端配置"
        ));
    }
    Ok(())
}

/// Tells the person at this computer: a system notification, a sound the page plays and
/// the icon asking for attention. Each works where the others are switched off.
pub(crate) fn notify_desktop(app: &crate::ProfileApp, title: &str, message: &str) {
    let (title, message) = (sanitize_webhook_text(title), sanitize_webhook_text(message));
    if let Err(error) = app.emit("run-notice", &title) {
        eprintln!("[notice] 提示音未发出：{error}");
    }
    app.request_attention();
    crate::platform::show_notification(app.global(), title, message);
}

/// A run stopped or finished. Goes to this computer and to the webhook, each if switched on.
pub(crate) fn notify_async(
    app: &crate::ProfileApp,
    event: &'static str,
    title: &'static str,
    message: String,
) {
    use crate::sync_util::MutexExt;
    let desktop = app
        .state::<std::sync::Mutex<crate::paths::AppUiSettings>>()
        .lock_or_recover()
        .notify_on_stop;
    if desktop {
        notify_desktop(app, title, &message);
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let url = match crate::scheduler::get_webhook_url(app).await {
            Ok(Some(url)) => url,
            Ok(None) => return,
            Err(_) => {
                eprintln!("[webhook] 读取通知设置失败");
                return;
            }
        };
        if let Err(error) = send_webhook(&url, event, title, &message).await {
            eprintln!("[webhook] {event}：{error}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::{BodyExt, Full};
    use hyper::body::{Bytes, Incoming};
    use hyper::service::service_fn;
    use hyper::{Request, Response, StatusCode};
    use hyper_util::rt::TokioIo;
    use tokio::net::TcpListener;

    #[test]
    fn common_overnight_stops_name_what_to_check() {
        for (reason, expected) in [
            ("回复确认框文字未认全，未点击决定", "确认框"),
            ("未能识别已配置苹果的库存状态，已暂停核对", "苹果库存"),
            (
                "核对羁绊候补轮换失败: 游戏编队与任务的从者／礼装不一致，未继续出击",
                "从者和礼装",
            ),
            ("无法识别当前画面", "无法识别"),
        ] {
            assert!(error_summary(reason).contains(expected), "{reason}");
        }
    }

    #[test]
    fn outgoing_fields_hide_devices_paths_and_credentials() {
        let examples = [
            ("所选 ADB 设备不在线：127.0.0.1:5555", "127.0.0.1"),
            ("设备 emulator-5554", "emulator-5554"),
            ("无法连接emulator-5554，请重试", "emulator-5554"),
            ("连接127.0.0.1:5555失败", "127.0.0.1"),
            ("路径 /Users/test/a.png，识别失败", "a.png"),
            ("设备 R5CR12345678 已断开", "R5CR12345678"),
            ("ADB 设备不在线：USB_ABC123", "USB_ABC123"),
            ("R5CR12345678", "R5CR12345678"),
            ("adb -s XYZ", "XYZ"),
            ("Command '['adb', '-s', 'USB_XY7']' timed out", "USB_XY7"),
            (r#"["adb", "--serial", "USB_XY7"]"#, "USB_XY7"),
            ("/Volumes/Backup Drive/私人目录/scene.png", "scene.png"),
            ("--serial ABC123", "ABC123"),
            ("host:5555", "host:5555"),
            ("/Users/alice/secret/a.png", "a.png"),
            ("/home/alice/My Files/file.txt", "file.txt"),
            (r"C:\Users\bob\file.json", "file.json"),
            (
                "https://open.feishu.cn/open-apis/bot/v2/hook/SECRET",
                "SECRET",
            ),
            ("https://example.com/SECRET?key=SECRET", "SECRET"),
            ("token=SECRET ?key=SECRET access_token=SECRET", "SECRET"),
        ];
        for (raw, secret) in examples {
            let payload = build_webhook_payload(raw, raw, raw);
            assert!(!payload.to_string().contains(secret), "{raw}");
        }
        assert_eq!(sanitize_webhook_text("识别超时"), "识别超时");
    }

    #[tokio::test]
    async fn http_ok_still_checks_bot_business_codes_without_echoing_secrets() {
        use reqwest::ResponseBuilderExt;
        let response = |host: &str, body: &'static str| {
            Response::builder()
                .status(200)
                .url(Url::parse(&format!("https://{host}/SECRET")).unwrap())
                .body(body)
                .unwrap()
                .into()
        };
        for host in ["open.feishu.cn", "open.larksuite.com"] {
            for body in [
                r#"{"code":19024,"msg":"secret_msg"}"#,
                r#"{"code":0,"StatusCode":19024,"StatusMessage":"secret_msg"}"#,
            ] {
                let err = check_webhook_response(response(host, body))
                    .await
                    .unwrap_err();
                assert!(
                    err.contains("19024") && !err.contains("secret_msg") && !err.contains("SECRET")
                );
            }
            check_webhook_response(response(host, r#"{"code":0}"#))
                .await
                .unwrap();
        }
        for host in ["oapi.dingtalk.com", "qyapi.weixin.qq.com"] {
            let error = check_webhook_response(response(
                host,
                r#"{"errcode":310000,"errmsg":"secret_msg"}"#,
            ))
            .await
            .unwrap_err();
            assert!(
                error.contains("310000")
                    && !error.contains("secret_msg")
                    && !error.contains("SECRET")
            );
            check_webhook_response(response(host, r#"{"errcode":0}"#))
                .await
                .unwrap();
        }
        for body in ["", r#"{"ok":true}"#, r#"{"code":1,"errcode":1}"#] {
            check_webhook_response(response("custom.example", body))
                .await
                .unwrap();
        }
    }

    #[test]
    fn validates_absolute_http_urls_with_hosts() {
        for valid in ["http://localhost:8080/hook", "https://example.org/h?key=1"] {
            assert_eq!(
                validate_webhook_url(&format!(" {valid} \n")).unwrap(),
                valid
            );
        }
        for bad in [
            "",
            " ",
            "javascript:alert(1)",
            "file:///tmp/x",
            "ftp://example.org",
            "https://",
            "https:///missing",
            "http:host",
            "http://:80",
            "https://bad host",
        ] {
            assert!(validate_webhook_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn preserves_bot_and_generic_fields() {
        let body = build_webhook_payload("battle_error", "战斗", "失败");
        assert_eq!(body["msg_type"], "text");
        assert_eq!(body["content"]["text"], "【战斗】失败");
        assert_eq!(body["title"], "战斗");
        assert_eq!(body["text"], "失败");
        assert_eq!(body["event"], "battle_error");
        assert_eq!(body["message"], "失败");
        assert!(body["timestamp"].is_i64());
        for host in ["oapi.dingtalk.com", "qyapi.weixin.qq.com"] {
            let url = Url::parse(&format!("https://{host}/")).unwrap();
            let body = payload_for_endpoint(&url, "test", "标题", "测试");
            assert_eq!(body["msgtype"], "text");
            assert_eq!(body["text"]["content"], "【标题】测试");
        }
    }

    #[test]
    fn constructs_json_post_and_checks_http_status() {
        let request = webhook_request(" http://localhost/hook ", "test", "标题", "内容")
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(request.method(), "POST");
        assert_eq!(request.headers()["content-type"], "application/json");
        let body: Value =
            serde_json::from_slice(request.body().unwrap().as_bytes().unwrap()).unwrap();
        assert_eq!(body["event"], "test");
        assert_eq!(body["content"]["text"], "【标题】内容");
        check_webhook_status(StatusCode::OK).unwrap();
        check_webhook_status(StatusCode::NO_CONTENT).unwrap();
        assert!(check_webhook_status(StatusCode::INTERNAL_SERVER_ERROR)
            .unwrap_err()
            .contains("HTTP 500"));
    }

    #[tokio::test]
    async fn posts_json_and_reports_http_failure_without_leaking_the_url() {
        for status in [StatusCode::OK, StatusCode::INTERNAL_SERVER_ERROR] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!(
                "http://davinci:SECRET@{}/hook?token=SECRET",
                listener.local_addr().unwrap()
            );
            let server = tokio::spawn(async move {
                let (socket, _) = listener.accept().await.unwrap();
                let service = service_fn(move |request: Request<Incoming>| async move {
                    assert_eq!(request.method(), "POST");
                    assert_eq!(request.headers()["content-type"], "application/json");
                    // The local notification hub checks the address's own password.
                    assert_eq!(
                        request.headers()["authorization"],
                        "Basic ZGF2aW5jaTpTRUNSRVQ="
                    );
                    let bytes = request.into_body().collect().await.unwrap().to_bytes();
                    let body: Value = serde_json::from_slice(&bytes).unwrap();
                    assert_eq!(body["event"], "test");
                    assert_eq!(body["content"]["text"], "【标题】内容");
                    assert_eq!(body["message"], "内容");
                    Ok::<_, std::convert::Infallible>(
                        Response::builder()
                            .status(status)
                            .body(Full::new(Bytes::new()))
                            .unwrap(),
                    )
                });
                hyper::server::conn::http1::Builder::new()
                    .keep_alive(false)
                    .serve_connection(TokioIo::new(socket), service)
                    .await
                    .unwrap();
            });
            let result = send_webhook(&url, "test", "标题", "内容").await;
            if status.is_success() {
                result.unwrap();
            } else {
                let error = result.unwrap_err();
                assert!(error.contains("HTTP 500"));
                assert!(!error.contains("SECRET"));
            }
            server.await.unwrap();
        }
    }
}
