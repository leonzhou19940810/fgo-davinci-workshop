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
const LICENSE_TITLES: &[&str] = &[
    "License Agreement",
    "许可协议",
    "用户许可协议",
    "用户协议",
    "許可協議",
    "用戶許可協議",
    "用戶協議",
    "使用者授權協議",
    "授權協議",
];
const TOKEN_TITLES: &[&str] = &["Manage Access Tokens", "管理访问令牌", "管理存取權杖"];
const API_SERVICE_TITLES: &[&str] = &["API Service", "API服务", "API服務"];
const SETTINGS_TITLES: &[&str] = &["Settings", "设置", "設定"];
const HOME_TITLES: &[&str] = &["Traffic", "流量", "Debug", "调试", "調試", "偵錯"];
const CANCEL_LABELS: &[&str] = &["Cancel", "取消"];
const DONE_LABELS: &[&str] = &["Done", "完成", "确定", "確定"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CopyTokenError {
    LicenseAgreement(String),
    Other(String),
}

impl CopyTokenError {
    #[cfg(test)]
    pub(super) fn message(&self) -> &str {
        match self {
            Self::LicenseAgreement(message) | Self::Other(message) => message,
        }
    }
}

impl From<String> for CopyTokenError {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

impl From<&str> for CopyTokenError {
    fn from(message: &str) -> Self {
        Self::Other(message.into())
    }
}

fn normalize_label(value: &str) -> String {
    value
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .map(|ch| ch.to_ascii_lowercase())
        .collect()
}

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
        format!("tap {x} {y}")
    }
}

#[derive(Clone)]
struct Node {
    label: String,
    normalized_label: String,
    class: String,
    rect: Rect,
    clickable: bool,
    checked: bool,
}

struct Ui {
    nodes: Vec<Node>,
    screen: Rect,
    scroll_bounds: Option<Rect>,
}

fn inspect(xml: &[u8]) -> Result<Ui, String> {
    if xml.len() > MAX_XML {
        return Err("Reqable 界面结构超过读取上限".into());
    }
    let xml = std::str::from_utf8(xml).map_err(|_| "Reqable 界面编码无效")?;
    let mut reader = Reader::from_str(xml);
    let mut nodes = Vec::new();
    let mut screen = None;
    let mut scroll_bounds: Option<Rect> = None;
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
        let (mut rect, mut enabled, mut clickable, mut checked, mut scrollable) =
            (None, false, false, false, false);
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
                b"scrollable" => scrollable = value == "true",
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
        let is_scroll_container = scrollable
            || matches!(
                class.as_str(),
                "android.widget.ScrollView"
                    | "androidx.recyclerview.widget.RecyclerView"
                    | "android.widget.ListView"
            );
        if is_scroll_container {
            let area = (rect.right - rect.left) as u64 * (rect.bottom - rect.top) as u64;
            let best_area = scroll_bounds
                .map(|r| (r.right - r.left) as u64 * (r.bottom - r.top) as u64)
                .unwrap_or(0);
            if area > best_area {
                scroll_bounds = Some(rect);
            }
        }
        let label: String = if text.is_empty() {
            desc.trim().into()
        } else {
            text.trim().into()
        };
        let normalized_label = normalize_label(&label);
        nodes.push(Node {
            label,
            normalized_label,
            class,
            rect,
            clickable: clickable && enabled,
            checked,
        });
    }
    Ok(Ui {
        nodes,
        screen: screen.ok_or("请保持 Reqable 在前台以自动配置 API 服务")?,
        scroll_bounds,
    })
}

impl Ui {
    fn matches_any(node: &Node, names: &[&str]) -> bool {
        if node.normalized_label.is_empty() {
            return false;
        }
        names
            .iter()
            .any(|name| node.normalized_label == normalize_label(name))
    }

    fn named(&self, names: &[&str]) -> Option<&Node> {
        self.nodes.iter().find(|node| Self::matches_any(node, names))
    }

    fn token_copy_target(&self) -> Result<Option<Rect>, String> {
        let title = self.title(TOKEN_TITLES).ok_or("未能识别访问令牌列表")?;
        let mut rows = self.nodes.iter().filter(|node| {
            node.label.lines().next().map(str::trim) == Some(TOKEN_NAME)
                && node.rect.top >= title.rect.bottom
        });
        let Some(row) = rows.next() else {
            return Ok(None);
        };
        if rows.next().is_some() {
            return Err("有多个同名 Mash-Sync 令牌，请手动选择并复制".into());
        }
        // Some hierarchies expose a non-clickable label and a separate
        // action. Never borrow a neighbouring token's copy button.
        let mut copies = self.nodes.iter().filter(|node| {
            let y = (node.rect.top + node.rect.bottom) / 2;
            node.clickable
                && (row.rect.top..row.rect.bottom).contains(&y)
                && Self::matches_any(
                    node,
                    &[
                        "Copy",
                        "Copy token",
                        "Copy access token",
                        "Copy API key",
                        "复制",
                        "复制令牌",
                        "复制访问令牌",
                        "复制 API key",
                        "複製",
                        "複製存取權杖",
                    ],
                )
        });
        if let Some(copy) = copies.next() {
            if copies.next().is_none() {
                return Ok(Some(copy.rect));
            }
        } else if row.clickable {
            return Ok(Some(row.rect));
        }
        Err("已找到 Mash-Sync，但未能确定复制按钮，请手动复制".into())
    }

    fn header_bottom_limit(&self) -> u32 {
        let height = self.screen.bottom - self.screen.top;
        self.scroll_bounds
            .filter(|scroll| scroll.top > self.screen.top + 40)
            .map(|scroll| scroll.top)
            .unwrap_or_else(|| self.screen.top + (height / 5).clamp(160, 240))
    }

    fn title(&self, names: &[&str]) -> Option<&Node> {
        let limit = self.header_bottom_limit();
        self.nodes.iter().find(|node| {
            Self::matches_any(node, names)
                && node.rect.top >= self.screen.top
                && node.rect.top < limit
                && node.rect.bottom <= limit
        })
    }

    fn header_button(&self, right: bool) -> Result<Rect, String> {
        let limit = self.header_bottom_limit();
        let bounds = self.container();
        let width = bounds.right - bounds.left;
        let nodes: Vec<_> = self
            .nodes
            .iter()
            .filter(|node| {
                node.clickable
                    && node.label.is_empty()
                    && node.rect.top >= self.screen.top
                    && node.rect.top < limit
                    && node.rect.bottom <= limit
                    && if right {
                        node.rect.left > bounds.left + width * 9 / 10
                    } else {
                        node.rect.right < bounds.left + width / 5
                    }
            })
            .collect();
        if nodes.len() == 1 {
            Ok(nodes[0].rect)
        } else {
            Err("未能明确识别 Reqable 导航按钮".into())
        }
    }

    fn container(&self) -> Rect {
        self.scroll_bounds.unwrap_or(self.screen)
    }

    fn api_switch(&self) -> Option<&Node> {
        let title = self.named(API_SERVICE_TITLES)?;
        let manage = self.named(TOKEN_TITLES)?;
        if manage.rect.top < title.rect.top {
            return None;
        }
        let container = self.container();
        let container_width = container.right - container.left;
        let prev_switch_bottom = self
            .nodes
            .iter()
            .filter(|node| {
                node.class == "android.widget.Switch" && node.rect.bottom <= title.rect.top
            })
            .map(|node| node.rect.bottom)
            .max();
        let next_item_top = self
            .nodes
            .iter()
            .filter(|node| {
                !node.normalized_label.is_empty()
                    && node.rect.top > manage.rect.bottom
                    && node.rect.left < container.left + container_width / 2
            })
            .map(|node| node.rect.top)
            .min();
        let band_top = prev_switch_bottom
            .unwrap_or(0)
            .max(title.rect.top.saturating_sub(24));
        let band_bottom = next_item_top
            .map(|y| y.min(manage.rect.bottom.saturating_add(48)))
            .unwrap_or_else(|| manage.rect.bottom.saturating_add(48));
        let switches: Vec<_> = self
            .nodes
            .iter()
            .filter(|node| {
                node.class == "android.widget.Switch"
                    && node.clickable
                    && node.rect.left >= container.left + container_width * 3 / 5
                    && node.rect.right <= container.right
                    && node.rect.left > title.rect.right
                    && node.rect.top >= band_top
                    && node.rect.bottom <= band_bottom
            })
            .collect();
        (switches.len() == 1).then(|| switches[0])
    }

    fn swipe(&self, down: bool, gentle: bool) -> String {
        let container = self.container();
        let width = (container.right - container.left) as f64;
        let height = (container.bottom - container.top) as f64;
        let (dx, dy) = crate::touch::jitter_offset();
        let x = (container.left as f64 + width * 0.78) as i32 + dx;
        let x = x.clamp(container.left as i32 + 8, container.right as i32 - 8);
        let (high_ratio, low_ratio) = if gentle { (0.38, 0.68) } else { (0.30, 0.78) };
        let high = (container.top as f64 + height * high_ratio) as i32 + dy;
        let low = (container.top as f64 + height * low_ratio) as i32 + dy;
        let high = high.clamp(container.top as i32 + 8, container.bottom as i32 - 8);
        let low = low.clamp(container.top as i32 + 8, container.bottom as i32 - 8);
        let (from, to) = if down { (low, high) } else { (high, low) };
        format!("swipe {x} {from} {x} {to} 480")
    }
}

fn current_display(serial: &str, run: &mut AdbCommand<'_>) -> Result<u32, String> {
    super::credentials::reqable_input_display(&mut |cmd| run(&["-s", serial, "shell", cmd]))
}

fn send_input(
    serial: &str,
    run: &mut AdbCommand<'_>,
    cancel: &OperationCancellation,
    display: u32,
    action: &str,
) -> Result<(), CopyTokenError> {
    cancel.check()?;
    if current_display(serial, run)? != display {
        return Err("Reqable 前台显示屏已变化，已停止自动配置".into());
    }
    let command = format!("{} {action}", crate::adb::input_command(display));
    cancel.check()?;
    run(&["-s", serial, "shell", &command]).map_err(|_| "Reqable API 界面操作失败，请重试")?;
    Ok(())
}

pub(super) fn copy_sync_token(
    adb_path: &Path,
    serial: &str,
    cancellation: &OperationCancellation,
    progress: &mut dyn FnMut(&str),
) -> Result<u32, CopyTokenError> {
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
) -> Result<u32, CopyTokenError> {
    cancellation.check()?;
    let display = current_display(serial, run)?;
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
        if ui.title(LICENSE_TITLES).is_some() {
            return Err(CopyTokenError::LicenseAgreement(
                "请先在 Reqable 阅读并确认许可协议，再重试同步".into(),
            ));
        }
        let command = if ui.title(TOKEN_TITLES).is_some()
            && !ui
                .nodes
                .iter()
                .any(|node| node.class == "android.widget.EditText")
        {
            if !api_ready {
                ui.header_button(false)?.tap()
            } else {
                if let Some(target) = ui.token_copy_target()? {
                    cancellation.check()?;
                    send_input(serial, run, cancellation, display, &target.tap())?;
                    cancellation.check()?;
                    progress("已点击复制，正在读取并验证 Reqable 专用令牌…");
                    return Ok(display);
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
                .named(CANCEL_LABELS)
                .filter(|node| node.clickable)
                .ok_or("未能识别令牌创建对话框")?;
            if !api_ready {
                cancel.rect.tap()
            } else if edit.label.is_empty() {
                // Flutter exposes the whole dialog as EditText. Its middle is
                // the verified name field; never send a key or password as input.
                send_input(serial, run, cancellation, display, &edit.rect.tap())?;
                cancellation.check()?;
                format!("text {TOKEN_NAME}")
            } else if edit.label == TOKEN_NAME {
                ui.named(DONE_LABELS)
                    .filter(|node| node.clickable)
                    .ok_or("令牌创建按钮尚未就绪")?
                    .rect
                    .tap()
            } else {
                return Err("Reqable 正在编辑其他内容，请关闭该对话框后重试".into());
            }
        } else if ui.title(SETTINGS_TITLES).is_some() {
            if let Some(switch) = ui.api_switch() {
                if switch.checked {
                    api_ready = true;
                    ui.named(TOKEN_TITLES)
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
                // If the API section title is partially visible near the edge while
                // the Manage button or switch is clipped off-screen, nudge gently
                // instead of jumping past it.
                let partial_api = ui.named(API_SERVICE_TITLES);
                let (swipe_down, gentle) = if let Some(api_title) = partial_api {
                    if repeated == 0 {
                        let container = ui.container();
                        let mid_y = container.top + (container.bottom - container.top) / 2;
                        let nudge_down =
                            ui.named(TOKEN_TITLES).is_none() || api_title.rect.top >= mid_y;
                        (nudge_down, true)
                    } else {
                        (down, true)
                    }
                } else {
                    (down, false)
                };
                ui.swipe(swipe_down, gentle)
            }
        } else if let Some(settings) = ui.named(SETTINGS_TITLES).filter(|node| node.clickable) {
            settings.rect.tap()
        } else if ui.title(HOME_TITLES).is_some() {
            ui.header_button(false)?.tap()
        } else {
            return Err("Reqable 当前页面无法自动配置，请返回流量或调试页后重试".into());
        };
        cancellation.check()?;
        send_input(serial, run, cancellation, display, &command)?;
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
    ) -> (Result<(), CopyTokenError>, Vec<String>) {
        replay_xml(
            pages.iter().map(|name| fixture(name)).collect(),
            cancellation,
        )
    }

    fn replay_xml(
        pages: Vec<Vec<u8>>,
        cancellation: &OperationCancellation,
    ) -> (Result<(), CopyTokenError>, Vec<String>) {
        let mut commands = Vec::new();
        let mut pages = pages.into_iter();
        let result = drive(
            "device",
            &mut |args| {
                assert_eq!(&args[..3], &["-s", "device", "shell"]);
                if args[3].starts_with("dumpsys window") {
                    return Ok(focus_dump(0));
                }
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
        (result.map(|_| ()), commands)
    }

    fn focus_dump(id: u32) -> Vec<u8> {
        format!("Display: mDisplayId={id} (organized)\nmCurrentFocus=Window{{a u0 com.reqable.android/.Main}}\nmTopFocusedDisplayId={id}").into_bytes()
    }

    #[test]
    fn secondary_display_is_bound_for_all_inputs_and_drift_stops_before_injection() {
        for drift_at in [None, Some(1), Some(8)] {
            let mut pages = [
                "home.xml",
                "drawer.xml",
                "settings-top.xml",
                "api-disabled.xml",
                "api-enabled.xml",
                "tokens-empty.xml",
                "create-empty.xml",
                "create-named.xml",
                "tokens-existing.xml",
            ]
            .into_iter();
            let mut inputs = Vec::new();
            let mut checks = 0;
            let result = drive(
                "device",
                &mut |args| {
                    let cmd = args[3];
                    if cmd.starts_with("dumpsys window") {
                        let changed = drift_at == Some(checks);
                        checks += 1;
                        return Ok(focus_dump(if changed { 0 } else { 4 }));
                    }
                    if cmd.contains("uiautomator dump") {
                        return Ok(fixture(pages.next().unwrap()));
                    }
                    assert!(cmd.starts_with("input -d 4 "), "{cmd}");
                    inputs.push(cmd.to_owned());
                    Ok(vec![])
                },
                &OperationCancellation::default(),
                &mut |_| {},
                &mut || {},
                &|| Duration::ZERO,
            );
            if let Some(at) = drift_at {
                assert!(result.is_err());
                assert_eq!(inputs.len(), at - 1);
            } else {
                assert_eq!(result, Ok(4));
                for kind in ["tap", "swipe", "text"] {
                    assert!(inputs
                        .iter()
                        .any(|cmd| cmd.starts_with(&format!("input -d 4 {kind} "))));
                }
            }
        }
        for focus in [
            b"mCurrentFocus=com.reqable.android".as_slice(),
            b"Display: mDisplayId=0\nmCurrentFocus=com.launcher/.Home\nmTopFocusedDisplayId=0",
        ] {
            let result = drive(
                "device",
                &mut |args| {
                    assert!(args[3].starts_with("dumpsys window"));
                    Ok(focus.to_vec())
                },
                &OperationCancellation::default(),
                &mut |_| {},
                &mut || {},
                &|| Duration::ZERO,
            );
            assert!(result.is_err());
        }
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
    fn token_copy_uses_only_the_dedicated_button_on_the_named_row() {
        for label in ["Copy", "复制", "複製存取權杖"] {
            let page = format!(
                r#"<hierarchy>
                <node package="com.reqable.android" bounds="[0,0][1080,1920]">
                <node package="com.reqable.android" text="管理访问令牌" bounds="[140,60][500,120]"/>
                <node package="com.reqable.android" text="Mash-Sync" bounds="[32,320][500,405]"/>
                <node package="com.reqable.android" content-desc="复制" enabled="true" clickable="true" bounds="[900,190][1040,255]"/>
                <node package="com.reqable.android" content-desc="{label}" enabled="true" clickable="true" bounds="[900,330][1040,398]"/>
                </node></hierarchy>"#
            );
            let (result, commands) = replay_xml(
                vec![fixture("api-enabled.xml"), page.as_bytes().to_vec()],
                &OperationCancellation::default(),
            );
            result.unwrap();
            assert_eq!(commands.len(), 2);
            let coords: Vec<u32> = commands[1]
                .split_whitespace()
                .skip(2)
                .map(|part| part.parse().unwrap())
                .collect();
            assert!((900..1040).contains(&coords[0]) && (330..398).contains(&coords[1]));
            let missing = page.replace("[900,330][1040,398]", "[900,510][1040,578]");
            assert!(inspect(missing.as_bytes())
                .unwrap()
                .token_copy_target()
                .is_err());
        }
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
        for title in ["License Agreement", "用户协议", "用户许可协议"] {
            let xml = String::from_utf8(fixture("home.xml"))
                .unwrap()
                .replace("Traffic", title)
                .into_bytes();
            let (result, commands) = replay_xml(vec![xml], &OperationCancellation::default());
            assert!(
                matches!(result, Err(CopyTokenError::LicenseAgreement(ref msg)) if msg.contains("许可协议")),
                "expected typed LicenseAgreement error for {title:?}, got {result:?}"
            );
            assert!(commands.is_empty());
        }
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
            assert!(result.unwrap_err().message().contains("正在编辑其他内容"));
            assert_eq!(commands.len(), usize::from(verified));
        }
    }

    #[test]
    fn real_reqable_3317_simplified_chinese_settings_and_tokens_complete_automatically() {
        let disabled_zh = String::from_utf8(fixture("settings-zh-api.xml"))
            .unwrap()
            .replacen(
                r#"bounds="[960,1005][1046,1075]""#,
                r#"__API_SWITCH_MARKER__"#,
                1,
            );
        assert!(
            disabled_zh.contains("__API_SWITCH_MARKER__"),
            "real Simplified Chinese Reqable 3.3.17 fixture must contain API switch bounds"
        );
        let disabled_zh = disabled_zh
            .replace(
                r#"checked="true" clickable="true" enabled="true" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" __API_SWITCH_MARKER__"#,
                r#"checked="false" clickable="true" enabled="true" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[960,1005][1046,1075]""#,
            )
            .into_bytes();

        let ui_disabled = inspect(&disabled_zh).unwrap();
        let sw = ui_disabled
            .api_switch()
            .expect("must recognize no-space Simplified Chinese 'API服务' switch");
        assert_eq!(
            sw.rect,
            Rect {
                left: 960,
                top: 1005,
                right: 1046,
                bottom: 1075,
            }
        );
        assert!(!sw.checked);

        let (result, commands) = replay_xml(
            vec![
                fixture("home-zh.xml"),
                fixture("drawer-zh.xml"),
                fixture("settings-zh-top.xml"),
                disabled_zh,
                fixture("settings-zh-api.xml"),
                fixture("tokens-zh.xml"),
            ],
            &OperationCancellation::default(),
        );
        assert!(
            result.is_ok(),
            "Simplified Chinese Reqable 3.3.17 end-to-end flow must succeed: {result:?}"
        );
        assert_eq!(
            commands
                .iter()
                .filter(|cmd| cmd.starts_with("input swipe"))
                .count(),
            1
        );
        assert!(commands.iter().any(|cmd| cmd.starts_with("input tap")));
    }

    #[test]
    fn real_reqable_3317_traditional_chinese_settings_are_recognized() {
        let ui = inspect(&fixture("settings-tw-api.xml")).unwrap();
        assert!(ui.title(SETTINGS_TITLES).is_some());
        let sw = ui
            .api_switch()
            .expect("must recognize Traditional Chinese 'API服務' + '管理存取權杖' switch");
        assert_eq!(
            sw.rect,
            Rect {
                left: 960,
                top: 1005,
                right: 1046,
                bottom: 1075,
            }
        );
        assert!(sw.checked);
    }

    #[test]
    fn landscape_single_line_and_pillarboxed_settings_match_api_switch_not_data_masking() {
        // 1920x1080 landscape with centered narrow column [420,120][1500,1080] and
        // single-line Chinese description where the Switch centers slightly above title.top.
        let xml = r#"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?>
<hierarchy rotation="1">
  <node index="0" text="" resource-id="" class="android.widget.FrameLayout" package="com.reqable.android" content-desc="" checkable="false" checked="false" clickable="false" enabled="true" focusable="false" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[0,0][1920,1080]">
    <node index="0" text="" resource-id="" class="android.view.View" package="com.reqable.android" content-desc="设置" checkable="false" checked="false" clickable="false" enabled="true" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[500,48][580,96]" />
    <node index="1" text="" resource-id="" class="android.widget.ScrollView" package="com.reqable.android" content-desc="" checkable="false" checked="false" clickable="false" enabled="true" focusable="false" focused="false" scrollable="true" long-clickable="false" password="false" selected="false" bounds="[420,120][1500,1080]">
      <node index="0" text="" resource-id="" class="android.view.View" package="com.reqable.android" content-desc="API服务" checkable="false" checked="false" clickable="false" enabled="true" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[444,500][566,540]" />
      <node index="1" text="" resource-id="" class="android.widget.Button" package="com.reqable.android" content-desc="管理访问令牌" checkable="false" checked="false" clickable="true" enabled="true" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[960,545][1160,585]" />
      <node index="2" text="" resource-id="" class="android.widget.Switch" package="com.reqable.android" content-desc="" checkable="true" checked="false" clickable="true" enabled="true" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[1380,492][1466,562]" />
      <node index="3" text="" resource-id="" class="android.view.View" package="com.reqable.android" content-desc="数据脱敏" checkable="false" checked="false" clickable="false" enabled="true" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[444,630][580,670]" />
      <node index="4" text="" resource-id="" class="android.widget.Switch" package="com.reqable.android" content-desc="" checkable="true" checked="true" clickable="true" enabled="true" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[1380,636][1466,706]" />
    </node>
  </node>
</hierarchy>"#;
        let ui = inspect(xml.as_bytes()).unwrap();
        assert!(ui.title(SETTINGS_TITLES).is_some());
        let sw = ui
            .api_switch()
            .expect("must match API switch in landscape pillarboxed single-line layout");
        assert_eq!(
            sw.rect,
            Rect {
                left: 1380,
                top: 492,
                right: 1466,
                bottom: 562,
            }
        );
        assert!(!sw.checked);
        let swipe = ui.swipe(true, false);
        let x: i32 = swipe.split_whitespace().nth(1).unwrap().parse().unwrap();
        assert!(
            (428..=1492).contains(&x),
            "swipe x={x} must stay inside ScrollView [420..1500], not pillarbox margin"
        );
    }

    #[test]
    fn partial_api_section_at_bottom_edge_uses_gentle_nudge_to_reveal_switch() {
        let clipped = r#"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?>
<hierarchy rotation="1">
  <node index="0" text="" resource-id="" class="android.widget.FrameLayout" package="com.reqable.android" content-desc="" checkable="false" checked="false" clickable="false" enabled="true" focusable="false" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[0,0][1280,720]">
    <node index="0" text="" resource-id="" class="android.view.View" package="com.reqable.android" content-desc="设置" checkable="false" checked="false" clickable="false" enabled="true" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[120,44][200,92]" />
    <node index="1" text="" resource-id="" class="android.widget.ScrollView" package="com.reqable.android" content-desc="" checkable="false" checked="false" clickable="false" enabled="true" focusable="false" focused="false" scrollable="true" long-clickable="false" password="false" selected="false" bounds="[0,112][1280,720]">
      <node index="0" text="" resource-id="" class="android.view.View" package="com.reqable.android" content-desc="API服务" checkable="false" checked="false" clickable="false" enabled="true" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[24,670][146,716]" />
    </node>
  </node>
</hierarchy>"#;
        let (result, commands) = replay_xml(
            vec![
                clipped.as_bytes().to_vec(),
                fixture("settings-zh-api.xml"),
                fixture("tokens-zh.xml"),
            ],
            &OperationCancellation::default(),
        );
        assert!(result.is_ok(), "clipped API section must recover cleanly: {result:?}");
        let swipe = commands
            .iter()
            .find(|cmd| cmd.starts_with("input swipe"))
            .expect("must swipe gently to reveal clipped Manage Access Tokens");
        let parts: Vec<i32> = swipe
            .split_whitespace()
            .skip(2)
            .take(4)
            .map(|v| v.parse().unwrap())
            .collect();
        let dy = parts[1] - parts[3];
        assert!(
            dy > 0 && dy < 240,
            "gentle nudge on 720p clipped API section must scroll down modestly, got dy={dy} ({swipe})"
        );
    }

    #[test]
    fn clipped_manage_button_at_scrollview_top_is_not_mistaken_for_token_page_title() {
        let xml = r#"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?>
<hierarchy rotation="0">
  <node index="0" text="" resource-id="" class="android.widget.FrameLayout" package="com.reqable.android" content-desc="" checkable="false" checked="false" clickable="false" enabled="true" focusable="false" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[0,0][1080,1920]">
    <node index="0" text="" resource-id="" class="android.view.View" package="com.reqable.android" content-desc="设置" checkable="false" checked="false" clickable="false" enabled="true" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[134,82][202,126]" />
    <node index="1" text="" resource-id="" class="android.widget.ScrollView" package="com.reqable.android" content-desc="" checkable="false" checked="false" clickable="false" enabled="true" focusable="false" focused="false" scrollable="true" long-clickable="false" password="false" selected="false" bounds="[0,160][1080,1920]">
      <node index="0" text="" resource-id="" class="android.widget.Button" package="com.reqable.android" content-desc="管理访问令牌" checkable="false" checked="false" clickable="true" enabled="true" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[581,160][780,174]" />
    </node>
  </node>
</hierarchy>"#;
        let ui = inspect(xml.as_bytes()).unwrap();
        assert!(ui.title(SETTINGS_TITLES).is_some());
        assert!(
            ui.title(TOKEN_TITLES).is_none(),
            "button clipped inside ScrollView top edge must never be classified as token page title"
        );
    }
}
