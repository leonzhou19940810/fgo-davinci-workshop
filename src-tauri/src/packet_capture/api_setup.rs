//! Initialize Reqable's API through its own Android UI, without guessing its DB.
//! Only the dedicated Mash-Sync token is reused or created; no token is logged.
use super::{run_adb, AdbCommand};
use crate::device_operation::OperationCancellation;
use quick_xml::{events::Event, Reader};
use std::{
    path::Path,
    time::{Duration, Instant},
};

const TOKEN_NAME: &str = "Mash-Sync";
const MAX_XML: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
}

impl Rect {
    fn parse(value: &str) -> Option<Self> {
        let (a, b) = value
            .strip_prefix('[')?
            .strip_suffix(']')?
            .split_once("][")?;
        let (l, t) = a.split_once(',')?;
        let (r, b) = b.split_once(',')?;
        let rect = Self {
            left: l.parse().ok()?,
            top: t.parse().ok()?,
            right: r.parse().ok()?,
            bottom: b.parse().ok()?,
        };
        (rect.right > rect.left + 2
            && rect.bottom > rect.top + 2
            && rect.right <= 100_000
            && rect.bottom <= 100_000)
            .then_some(rect)
    }

    fn tap(self) -> String {
        let (dx, dy) = crate::touch::jitter_offset();
        let x = ((self.left + self.right) as i32 / 2 + dx)
            .clamp(self.left as i32 + 1, self.right as i32 - 1);
        let y = ((self.top + self.bottom) as i32 / 2 + dy)
            .clamp(self.top as i32 + 1, self.bottom as i32 - 1);
        format!("input tap {x} {y}")
    }
}

#[derive(Clone)]
struct Node {
    label: String,
    class: String,
    rect: Rect,
    clickable: bool,
    checked: bool,
}

struct Ui {
    nodes: Vec<Node>,
    screen: Rect,
}

fn inspect(xml: &[u8]) -> Result<Ui, String> {
    if xml.len() > MAX_XML {
        return Err("Reqable 界面结构超过读取上限".into());
    }
    let xml = std::str::from_utf8(xml).map_err(|_| "Reqable 界面编码无效")?;
    let mut reader = Reader::from_str(xml);
    let mut nodes = Vec::new();
    let mut screen = None;
    loop {
        let event = reader.read_event().map_err(|_| "Reqable 界面结构无效")?;
        let node = match event {
            Event::Start(node) | Event::Empty(node) => node,
            Event::Eof => break,
            _ => continue,
        };
        if node.name().as_ref() != b"node" {
            continue;
        }
        let (mut package, mut text, mut desc, mut class) =
            (String::new(), String::new(), String::new(), String::new());
        let (mut rect, mut enabled, mut clickable, mut checked) = (None, false, false, false);
        for attribute in node.attributes() {
            let attribute = attribute.map_err(|_| "Reqable 界面结构无效")?;
            let value = attribute
                .decode_and_unescape_value(reader.decoder())
                .map_err(|_| "Reqable 界面结构无效")?;
            match attribute.key.as_ref() {
                b"package" => package = value.into_owned(),
                b"text" => text = value.into_owned(),
                b"content-desc" => desc = value.into_owned(),
                b"class" => class = value.into_owned(),
                b"bounds" => rect = Rect::parse(&value),
                b"enabled" => enabled = value == "true",
                b"clickable" => clickable = value == "true",
                b"checked" => checked = value == "true",
                _ => {}
            }
        }
        if package != "com.reqable.android" {
            continue;
        }
        let Some(rect) = rect else {
            continue;
        };
        screen.get_or_insert(rect);
        nodes.push(Node {
            label: if text.is_empty() {
                desc.trim().into()
            } else {
                text.trim().into()
            },
            class,
            rect,
            clickable: clickable && enabled,
            checked,
        });
    }
    Ok(Ui {
        nodes,
        screen: screen.ok_or("请保持 Reqable 在前台以自动配置 API 服务")?,
    })
}

impl Ui {
    fn named(&self, names: &[&str]) -> Option<&Node> {
        self.nodes
            .iter()
            .find(|node| names.contains(&node.label.as_str()))
    }

    fn title(&self, names: &[&str]) -> Option<&Node> {
        self.nodes.iter().find(|node| {
            names.contains(&node.label.as_str()) && node.rect.top < self.screen.bottom / 8
        })
    }

    fn header_button(&self, right: bool) -> Result<Rect, String> {
        let nodes: Vec<_> = self
            .nodes
            .iter()
            .filter(|node| {
                node.clickable
                    && node.label.is_empty()
                    && node.rect.top < self.screen.bottom / 8
                    && node.rect.bottom < self.screen.bottom / 6
                    && if right {
                        node.rect.left > self.screen.right * 9 / 10
                    } else {
                        node.rect.right < self.screen.right / 5
                    }
            })
            .collect();
        if nodes.len() == 1 {
            Ok(nodes[0].rect)
        } else {
            Err("未能明确识别 Reqable 导航按钮".into())
        }
    }

    fn api_switch(&self) -> Option<&Node> {
        let title = self.named(&["API Service", "API 服务"])?;
        let manage = self.named(&["Manage Access Tokens", "管理访问令牌"])?;
        let switches: Vec<_> = self
            .nodes
            .iter()
            .filter(|node| {
                node.class == "android.widget.Switch"
                    && node.clickable
                    && node.rect.left > self.screen.right * 4 / 5
                    && node.rect.top > title.rect.top
                    && node.rect.bottom <= manage.rect.bottom + 20
            })
            .collect();
        (switches.len() == 1).then(|| switches[0])
    }

    fn swipe(&self, down: bool) -> String {
        let (dx, dy) = crate::touch::jitter_offset();
        let x = (self.screen.right as f64 * 0.83) as i32 + dx;
        let high = (self.screen.bottom as f64 * 0.31) as i32 + dy;
        let low = (self.screen.bottom as f64 * 0.88) as i32 + dy;
        let (from, to) = if down { (low, high) } else { (high, low) };
        format!("input swipe {x} {from} {x} {to} 480")
    }
}

pub(super) fn copy_sync_token(
    adb_path: &Path,
    serial: &str,
    cancellation: &OperationCancellation,
    progress: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let started = Instant::now();
    drive(
        serial,
        &mut |args| run_adb(adb_path, args),
        cancellation,
        progress,
        &mut || cancellation.wait(Duration::from_millis(250)),
        &|| started.elapsed(),
    )
}

fn drive(
    serial: &str,
    run: &mut AdbCommand<'_>,
    cancellation: &OperationCancellation,
    progress: &mut dyn FnMut(&str),
    pause: &mut dyn FnMut(),
    elapsed: &dyn Fn() -> Duration,
) -> Result<(), String> {
    let mut api_ready = false;
    let mut created = false;
    let mut pending_enable = false;
    let mut previous_page = String::new();
    let mut repeated = 0;
    let mut down = true;
    progress("正在自动启用 Reqable API 并准备专用访问令牌…");
    loop {
        cancellation.check()?;
        if elapsed() > Duration::from_secs(120) {
            return Err("自动配置 Reqable API 超时，请保持 Reqable 打开后重试".into());
        }
        let path = format!(
            "/data/local/tmp/mash-api-ui-{}.xml",
            uuid::Uuid::new_v4().simple()
        );
        let script = format!("set -e; p={path}; trap 'rm -f \"$p\"' EXIT; uiautomator dump \"$p\" >/dev/null 2>&1 || test -s \"$p\"; head -c {} \"$p\"", MAX_XML + 1);
        let xml = run(&["-s", serial, "shell", &script])
            .map_err(|_| "无法读取 Reqable API 设置界面，请重试")?;
        cancellation.check()?;
        let ui = inspect(&xml)?;
        if ui
            .title(&["License Agreement", "许可协议", "用户许可协议"])
            .is_some()
        {
            return Err("请先在 Reqable 阅读并确认许可协议，再重试同步".into());
        }
        let command = if ui
            .title(&["Manage Access Tokens", "管理访问令牌"])
            .is_some()
        {
            if !api_ready {
                ui.header_button(false)?.tap()
            } else {
                let matches: Vec<_> = ui
                    .nodes
                    .iter()
                    .filter(|node| node.clickable && node.label.lines().next() == Some(TOKEN_NAME))
                    .collect();
                if let Some(node) = matches.first() {
                    run(&["-s", serial, "shell", &node.rect.tap()])
                        .map_err(|_| "无法自动复制 Reqable 专用令牌")?;
                    cancellation.check()?;
                    progress("专用令牌已自动复制，正在验证本机控制接口…");
                    return Ok(());
                }
                if created {
                    return Err("Reqable 未显示刚创建的专用令牌，请重试".into());
                }
                created = true;
                ui.header_button(true)?.tap()
            }
        } else if let Some(edit) = ui
            .nodes
            .iter()
            .find(|node| node.class == "android.widget.EditText")
        {
            if !edit.label.is_empty() && edit.label != TOKEN_NAME {
                return Err("Reqable 正在编辑其他内容，请关闭该对话框后重试".into());
            }
            let cancel = ui
                .named(&["Cancel", "取消"])
                .filter(|node| node.clickable)
                .ok_or("未能识别令牌创建对话框")?;
            if !api_ready {
                cancel.rect.tap()
            } else if edit.label.is_empty() {
                // Flutter exposes the whole dialog as EditText. Its middle is
                // the verified name field; never send a key or password as input.
                run(&["-s", serial, "shell", &edit.rect.tap()])
                    .map_err(|_| "无法选择令牌名称输入框")?;
                cancellation.check()?;
                format!("input text {TOKEN_NAME}")
            } else if edit.label == TOKEN_NAME {
                ui.named(&["Done", "完成", "确定"])
                    .filter(|node| node.clickable)
                    .ok_or("令牌创建按钮尚未就绪")?
                    .rect
                    .tap()
            } else {
                return Err("Reqable 正在编辑其他内容，请关闭该对话框后重试".into());
            }
        } else if ui.title(&["Settings", "设置"]).is_some() {
            if let Some(switch) = ui.api_switch() {
                if switch.checked {
                    api_ready = true;
                    ui.named(&["Manage Access Tokens", "管理访问令牌"])
                        .filter(|node| node.clickable)
                        .ok_or("访问令牌管理入口不可用")?
                        .rect
                        .tap()
                } else {
                    if pending_enable {
                        return Err("Reqable API 服务未确认启用，请重试".into());
                    }
                    pending_enable = true;
                    switch.rect.tap()
                }
            } else {
                let signature = ui
                    .nodes
                    .iter()
                    .map(|node| node.label.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                if signature == previous_page {
                    repeated += 1;
                } else {
                    repeated = 0;
                }
                previous_page = signature;
                if repeated >= 2 {
                    if down {
                        down = false;
                        repeated = 0;
                    } else {
                        return Err("此 Reqable 设置页未找到 API 服务，请检查版本".into());
                    }
                }
                ui.swipe(down)
            }
        } else if let Some(settings) = ui
            .named(&["Settings", "设置"])
            .filter(|node| node.clickable)
        {
            settings.rect.tap()
        } else if ui.title(&["Traffic", "流量", "Debug", "调试"]).is_some() {
            ui.header_button(false)?.tap()
        } else {
            return Err("Reqable 当前页面无法自动配置，请返回流量或调试页后重试".into());
        };
        cancellation.check()?;
        run(&["-s", serial, "shell", &command]).map_err(|_| "Reqable API 界面操作失败，请重试")?;
        pause();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DATA: &str = "../../tests/fixtures/packet-capture/api-setup/";
    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("src/packet_capture")
                .join(DATA)
                .join(name),
        )
        .unwrap()
    }

    fn replay(
        pages: &[&str],
        cancellation: &OperationCancellation,
    ) -> (Result<(), String>, Vec<String>) {
        replay_xml(
            pages.iter().map(|name| fixture(name)).collect(),
            cancellation,
        )
    }

    fn replay_xml(
        pages: Vec<Vec<u8>>,
        cancellation: &OperationCancellation,
    ) -> (Result<(), String>, Vec<String>) {
        let mut commands = Vec::new();
        let mut pages = pages.into_iter();
        let result = drive(
            "device",
            &mut |args| {
                assert_eq!(&args[..3], &["-s", "device", "shell"]);
                if args[3].contains("uiautomator dump") {
                    return Ok(pages.next().expect("unexpected page request"));
                }
                commands.push(args[3].into());
                Ok(Vec::new())
            },
            cancellation,
            &mut |_| {},
            &mut || {},
            &|| Duration::ZERO,
        );
        (result, commands)
    }

    #[test]
    fn actual_reqable_screens_enable_service_and_create_only_named_token() {
        let (result, commands) = replay(
            &[
                "home.xml",
                "drawer.xml",
                "settings-top.xml",
                "api-disabled.xml",
                "api-enabled.xml",
                "tokens-empty.xml",
                "create-empty.xml",
                "create-named.xml",
                "tokens-existing.xml",
            ],
            &OperationCancellation::default(),
        );
        result.unwrap();
        assert_eq!(
            commands
                .iter()
                .filter(|command| *command == "input text Mash-Sync")
                .count(),
            1
        );
        assert_eq!(
            commands
                .iter()
                .filter(|command| command.starts_with("input swipe"))
                .count(),
            1
        );
        assert!(commands
            .iter()
            .all(|command| command.starts_with("input tap")
                || command.starts_with("input swipe")
                || command == "input text Mash-Sync"));
    }

    #[test]
    fn existing_token_is_reused_after_enabled_service_is_verified() {
        let (result, commands) = replay(
            &[
                "tokens-existing.xml",
                "api-enabled.xml",
                "tokens-existing.xml",
            ],
            &OperationCancellation::default(),
        );
        result.unwrap();
        assert_eq!(commands.len(), 3);
        assert!(commands
            .iter()
            .all(|command| command.starts_with("input tap")));
    }

    #[test]
    fn service_switch_target_is_scoped_to_api_block_not_data_masking() {
        let ui = inspect(&fixture("api-disabled.xml")).unwrap();
        let switch = ui.api_switch().unwrap();
        assert_eq!(
            switch.rect,
            Rect {
                left: 960,
                top: 1261,
                right: 1046,
                bottom: 1330
            }
        );
        assert!(!switch.checked);
        assert!(
            inspect(&fixture("api-enabled.xml"))
                .unwrap()
                .api_switch()
                .unwrap()
                .checked
        );
    }

    #[test]
    fn other_app_or_cancelled_task_never_receives_inputs() {
        let xml = String::from_utf8(fixture("api-enabled.xml"))
            .unwrap()
            .replace("com.reqable.android", "other.app");
        assert!(inspect(xml.as_bytes()).is_err());
        let cancellation = OperationCancellation::default();
        cancellation.cancel();
        let (result, commands) = replay(&[], &cancellation);
        assert!(result.is_err());
        assert!(commands.is_empty());
    }

    #[test]
    fn debug_home_title_is_recognized_as_reqable_home_screen() {
        for title in ["调试", "Debug"] {
            let home_xml = String::from_utf8(fixture("home.xml"))
                .unwrap()
                .replace("Traffic", title)
                .into_bytes();
            let pages = vec![
                home_xml,
                fixture("drawer.xml"),
                fixture("settings-top.xml"),
                fixture("api-enabled.xml"),
                fixture("tokens-existing.xml"),
            ];
            let (result, commands) = replay_xml(pages, &OperationCancellation::default());
            assert!(
                result.is_ok(),
                "Reqable home title {title:?} must enter drawer and complete setup: {result:?}"
            );
            assert!(
                commands.len() >= 4,
                "expected navigation taps from {title:?} home screen, got {commands:?}"
            );
            assert!(
                commands[0].starts_with("input tap"),
                "first action on {title:?} home screen must tap header drawer button, got {commands:?}"
            );
        }

        // Negative: a screen with `调试`/`Debug` header that lacks a unique left header
        // navigation button (or carries an unknown/non-home layout) must error without tapping.
        let non_home_xml = r#"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?>
<hierarchy rotation="0">
  <node index="0" text="" resource-id="" class="android.widget.FrameLayout" package="com.reqable.android" content-desc="" checkable="false" checked="false" clickable="false" enabled="true" focusable="false" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[0,0][1080,1920]">
    <node index="0" text="调试" resource-id="" class="android.widget.TextView" package="com.reqable.android" content-desc="" checkable="false" checked="false" clickable="false" enabled="true" focusable="false" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[180,80][320,150]" />
    <node index="1" text="" resource-id="" class="android.widget.ImageButton" package="com.reqable.android" content-desc="返回" checkable="false" checked="false" clickable="true" enabled="true" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[20,70][120,170]" />
  </node>
</hierarchy>"#;
        let (result, commands) = replay_xml(
            vec![non_home_xml.as_bytes().to_vec()],
            &OperationCancellation::default(),
        );
        assert!(result.is_err());
        assert!(commands.is_empty());
    }

    #[test]
    fn license_agreement_never_receives_an_automatic_acceptance() {
        let xml = String::from_utf8(fixture("home.xml"))
            .unwrap()
            .replace("Traffic", "License Agreement")
            .into_bytes();
        let (result, commands) = replay_xml(vec![xml], &OperationCancellation::default());
        assert!(result.unwrap_err().contains("许可协议"));
        assert!(commands.is_empty());
    }

    #[test]
    fn unrelated_text_is_preserved_before_and_after_service_verification() {
        let xml = String::from_utf8(fixture("create-named.xml"))
            .unwrap()
            .replace("Mash-Sync", "User Draft")
            .into_bytes();
        for verified in [false, true] {
            let mut pages = Vec::new();
            if verified {
                pages.push(fixture("api-enabled.xml"));
            }
            pages.push(xml.clone());
            let (result, commands) = replay_xml(pages, &OperationCancellation::default());
            assert!(result.unwrap_err().contains("正在编辑其他内容"));
            assert_eq!(commands.len(), usize::from(verified));
        }
    }
}
