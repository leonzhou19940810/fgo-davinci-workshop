//! CN enhancement menu navigation, servant levels, and EXP inventory.
use crate::sync_util::MutexExt;
#[path = "cn_ember_batch.rs"]
mod batch;
#[path = "cn_ember_target.rs"]
mod target;
use super::{adb, input_size_for_taps, AdbDeviceSettings, Server};
use crate::device_operation::{OperationCancellation, ReserveError};
use crate::device_operation::{DeviceOperation, DeviceOperationCoordinator, DeviceOperationLease};
use crate::screen::{Point, SidecarClient};
pub(crate) use batch::*;
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};
pub(crate) use target::*;

#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Page {
    CloseServantList,
    ReturnFromServant,
    Terminal,
    TerminalMenu,
    ScrollToStart,
    ScrollToBond,
    EnhancementMenu,
    SelectBondTarget,
    Arrived,
}

#[derive(Clone, Copy, PartialEq)]
enum Destination {
    Servant,
    Bond,
}

fn read_page(
    cv: &mut SidecarClient,
    frame: &Path,
    destination: Destination,
) -> Result<Option<(Page, Point)>, String> {
    resolve_page(destination, &mut |screen, element| {
        cv.find_element_by_name(Some(frame), screen, element)
            .map(|m| m.found.then_some(Point::new(m.x, m.y)))
            .map_err(|e| e.to_string())
    })
}

fn resolve_page(
    destination: Destination,
    locate: &mut impl FnMut(&str, &str) -> Result<Option<Point>, String>,
) -> Result<Option<(Page, Point)>, String> {
    if destination == Destination::Bond {
        if locate("ServantEnhancement", "detect")?.is_some() {
            if locate("ServantEnhancement", "variants.servantSelect.detect")?.is_some() {
                if let Some(point) = locate("ServantEnhancement", "closeTargetList")? {
                    return Ok(Some((Page::CloseServantList, point)));
                }
            }
            if locate("ServantEnhancement", "variants.main.detect")?.is_some() {
                if let Some(point) = locate("ServantEnhancement", "backToEnhancementMenu")?
                    .or(locate("ServantEnhancement", "closeTargetList")?)
                {
                    return Ok(Some((Page::ReturnFromServant, point)));
                }
            }
        }
        if locate("Enhancement", "bondTitle")?.is_some() {
            if let Some(list) = locate("Enhancement", "bondSelect")? {
                return Ok(Some((Page::Arrived, list)));
            }
            for key in ["bondEmpty", "bondReselect"] {
                if let Some(point) = locate("Enhancement", key)? {
                    return Ok(Some((Page::SelectBondTarget, point)));
                }
            }
            return Ok(None);
        }
        if let Some(title) = locate("Enhancement", "synthesisMenuTitle")? {
            // The enhancement menu and subpages share similar titles. Only
            // scroll a confirmed menu with its own close and bottom menu buttons.
            if locate("ServantEnhancement", "closeTargetList")?.is_some()
                && locate("Enhancement", "terminalMenu")?.is_some()
            {
                if let Some(entry) = locate("Enhancement", "bondEntry")? {
                    return Ok(Some((Page::EnhancementMenu, entry)));
                }
                let step = if locate("Enhancement", "servantEntry")?.is_some() {
                    Page::ScrollToBond
                } else {
                    Page::ScrollToStart
                };
                return Ok(Some((step, title)));
            }
        }
    } else {
        if let Some(title) = locate("ServantEnhancement", "detect")? {
            if locate("ServantEnhancement", "variants.main.detect")?.is_some()
                || locate("ServantEnhancement", "variants.servantSelect.detect")?.is_some()
            {
                return Ok(Some((Page::Arrived, title)));
            }
        }
        if let Some(entry) = locate("Enhancement", "servantEntry")? {
            return Ok(Some((Page::EnhancementMenu, entry)));
        }
        if let Some(title) = locate("Enhancement", "synthesisMenuTitle")? {
            if locate("ServantEnhancement", "closeTargetList")?.is_some()
                && locate("Enhancement", "terminalMenu")?.is_some()
            {
                return Ok(Some((Page::ScrollToStart, title)));
            }
        }
    }
    if locate("Enhancement", "terminalTitle")?.is_some()
        || locate("Enhancement", "terminalMenu")?.is_some()
        || locate("Enhancement", "terminalEnhance")?.is_some()
    {
        if let Some(icon) = locate("Enhancement", "terminalEnhance")? {
            return Ok(Some((Page::TerminalMenu, icon)));
        }
        if let Some(button) = locate("Enhancement", "terminalMenu")? {
            return Ok(Some((Page::Terminal, button)));
        }
    }
    Ok(None)
}

fn navigate(
    app: crate::ProfileApp,
    selected: Option<String>,
    lease: DeviceOperationLease,
    destination: Destination,
) -> Result<(), String> {
    let mut device = adb::Adb::new(&app, selected);
    device.connect_for_automation()?;
    lease.bind_device(device.serial().ok_or("ADB 尚未连接")?)?;
    let cancellation = lease.cancellation();
    let mut cv = super::cn_nav::CnSidecarGuard::acquire(&app, &device, &cancellation)?;
    let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let frame = temp.path().join("entry.png");
    let mut previous = None;
    let mut scrolls = 0;
    let mut need_fresh = false;
    let mut deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline {
        cancellation.check()?;
        let (size, resolved) = super::cn_nav::observe_with_recovery(
            &app,
            &mut cv,
            &device,
            &cancellation,
            &frame,
            need_fresh,
            |cv, frame, size| Ok((size, read_page(cv, frame, destination)?)),
        )?;
        need_fresh = false;
        if let Some((page, point)) = resolved {
            if page == Page::Arrived {
                return Ok(());
            }
            if matches!(page, Page::ScrollToBond | Page::ScrollToStart)
                && previous.is_none_or(|prior| prior < Page::EnhancementMenu)
            {
                if scrolls >= 6 {
                    break;
                }
                cancellation.check()?;
                let top = Point::new(0.78, 0.22).to_physical(size.0, size.1);
                let bottom = Point::new(0.78, 0.78).to_physical(size.0, size.1);
                let (from, to) = if page == Page::ScrollToBond {
                    (bottom, top)
                } else {
                    (top, bottom)
                };
                crate::touch::swipe_settled_with_cv(&device, &cv, size, from, to, 380, 240)?;
                scrolls += 1;
                need_fresh = true;
                cancellation.wait(Duration::from_millis(550));
                continue;
            }
            if previous.is_none_or(|prior| page > prior) {
                cancellation.check()?;
                crate::touch::tap_humanized_with_cv(&device, &cv, size, point)?;
                previous = Some(page);
                need_fresh = true;
                deadline = Instant::now() + Duration::from_secs(6);
            }
        }
        cancellation.wait(Duration::from_millis(450));
    }
    Err("未识别到下一步。请将国服停在终端或强化菜单后重试".into())
}

#[tauri::command]
pub(crate) async fn open_cn_servant_enhancement(app: crate::ProfileApp) -> Result<(), String> {
    open_cn_enhancement_page(app, Destination::Servant, None).await
}

#[tauri::command]
pub(crate) async fn open_cn_bond_limit(app: crate::ProfileApp) -> Result<(), String> {
    open_cn_bond_limit_linked(app, None).await
}

pub(super) async fn open_cn_bond_limit_linked(
    app: crate::ProfileApp,
    cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> Result<(), String> {
    open_cn_enhancement_page(app, Destination::Bond, cancel).await
}

async fn open_cn_enhancement_page(
    app: crate::ProfileApp,
    destination: Destination,
    external_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> Result<(), String> {
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return Err("此导航使用国服菜单".into());
    }
    let selected = app
        .state::<Mutex<AdbDeviceSettings>>()
        .lock_or_recover()
        .selected_adb_serial
        .clone();
    let lease = app
        .state::<DeviceOperationCoordinator>()
        .reserve(DeviceOperation::NavigateMenus)?;
    let _link =
        crate::device_operation::CancellationLink::new(external_cancel, lease.cancellation());
    lease.cancellation().check()?;
    tauri::async_runtime::spawn_blocking(move || navigate(app, selected, lease, destination))
        .await
        .map_err(|e| e.to_string())?
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SelectedServantLevel {
    pub(crate) current: u32,
    pub(crate) cap: u32,
    pub(crate) remaining: Option<u64>,
    pub(crate) name: Option<String>,
    pub(crate) ember_class: Option<String>,
}

fn number_in(
    cv: &mut SidecarClient,
    frame: &Path,
    region: crate::screen::NormRect,
) -> Result<Option<u64>, String> {
    let result = cv
        .ocr_region(Some(frame), region)
        .map_err(|e| e.to_string())?;
    let mut numbers = result
        .fragments
        .iter()
        .filter(|f| f.ocr_confidence >= 0.88)
        .filter_map(|f| {
            let text = f.text.trim().replace([',', '，'], "");
            text.parse::<u64>().ok()
        });
    Ok(numbers.next().filter(|_| numbers.next().is_none()))
}

/// Field order returns the stream to the cache before releasing device ownership.
pub(super) struct CnMenuSession {
    cv: super::cn_nav::CnSidecarGuard,
    temp: tempfile::TempDir,
    device: adb::Adb,
    _link: crate::device_operation::CancellationLink,
    lease: DeviceOperationLease,
}

#[derive(Debug, PartialEq, Eq)]
struct MenuSelection {
    server: Server,
    serial: Option<String>,
    revision: u64,
}

impl MenuSelection {
    fn read(app: &crate::ProfileApp) -> Self {
        let server = *app.state::<Mutex<Server>>().lock_or_recover();
        let settings = app.state::<Mutex<AdbDeviceSettings>>();
        let settings = settings.lock_or_recover();
        Self {
            server,
            serial: settings.selected_adb_serial.clone(),
            revision: settings.selection_revision,
        }
    }

    fn reserve(
        read: impl Fn() -> Self,
        reserve: impl FnOnce() -> Result<DeviceOperationLease, String>,
    ) -> Result<(Self, DeviceOperationLease), String> {
        let expected = read();
        if expected.server != Server::Cn {
            return Err("此功能使用国服游戏菜单".into());
        }
        let lease = reserve()?;
        // A -> B -> A invalidates the old request even though the serial matches.
        if read() != expected {
            return Err("游戏区服或设备已变化，请重新核对后继续".into());
        }
        Ok((expected, lease))
    }
}

// Called only inside the blocking connector. Unlinked actions remain one-shot.
fn reserve_menu_navigation(
    coordinator: &DeviceOperationCoordinator,
    external_cancel: Option<&AtomicBool>,
) -> Result<DeviceOperationLease, String> {
    let start = Instant::now();
    reserve_menu_navigation_with(
        external_cancel,
        || coordinator.reserve_typed(DeviceOperation::NavigateMenus),
        || start.elapsed(),
        std::thread::sleep,
    )
}

fn reserve_menu_navigation_with(
    external_cancel: Option<&AtomicBool>,
    mut reserve: impl FnMut() -> Result<DeviceOperationLease, ReserveError>,
    now: impl Fn() -> Duration,
    mut wait: impl FnMut(Duration),
) -> Result<DeviceOperationLease, String> {
    let cancelled = || external_cancel.is_some_and(|flag| flag.load(Ordering::Acquire));
    let deadline = now() + Duration::from_secs(4);
    loop {
        if cancelled() {
            return Err("操作已停止".into());
        }
        let busy = match reserve() {
            Err(error @ ReserveError::Busy(DeviceOperation::NavigateMenus))
                if external_cancel.is_some() =>
            {
                error
            }
            result => return result.map_err(ReserveError::into_message),
        };
        let retry_at = deadline.min(now() + Duration::from_millis(200));
        // Match CancellationLink's cadence without increasing reserve frequency.
        loop {
            if cancelled() {
                return Err("操作已停止".into());
            }
            let current = now();
            if current >= deadline {
                return Err(busy.into_message());
            }
            if current >= retry_at {
                break;
            }
            wait((retry_at - current).min(Duration::from_millis(25)));
        }
    }
}

impl CnMenuSession {
    fn connect(
        app: &crate::ProfileApp,
        external_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    ) -> Result<Self, String> {
        let (selection, lease) = MenuSelection::reserve(
            || MenuSelection::read(app),
            || {
                reserve_menu_navigation(
                    &app.state::<DeviceOperationCoordinator>(),
                    external_cancel.as_deref(),
                )
            },
        )?;
        let cancel = lease.cancellation();
        let link = crate::device_operation::CancellationLink::new(external_cancel.clone(), cancel.clone());
        cancel.check()?;
        let mut device = adb::Adb::new(app, selection.serial);
        device.connect_for_game()?;
        lease.bind_device(device.serial().ok_or("ADB 尚未连接")?)?;
        if let Some(external) = &external_cancel {
            app.state::<super::ChapterClearWorkflowStore>()
                .check_story_lease(app, external, &cancel)?;
        }
        let mut cv = super::cn_nav::CnSidecarGuard::acquire(app, &device, &cancel)?;
        let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let frame = temp.path().join("enhancement.png");
        super::cn_nav::observe_file_with_recovery(
            app,
            &mut cv,
            &device,
            &cancel,
            &frame,
            false,
            |_, _, _| Ok(()),
        )?;
        Ok(Self {
            cv,
            temp,
            device,
            _link: link,
            lease,
        })
    }
}

pub(super) async fn with_cn_menu_session<T: Send + 'static>(
    session: &mut Option<CnMenuSession>,
    app: crate::ProfileApp,
    external_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    read: impl FnOnce(&mut SidecarClient, &Path, &adb::Adb, &OperationCancellation) -> Result<T, String>
        + Send
        + 'static,
) -> Result<T, String> {
    let current = session.take();
    let (connected, result) = tauri::async_runtime::spawn_blocking(move || {
        let mut connected = match current {
            Some(existing) => existing,
            None => CnMenuSession::connect(&app, external_cancel)?,
        };
        let cancel = connected.lease.cancellation();
        cancel.check()?;
        let frame = connected.temp.path().join("enhancement.png");
        let result = read(&mut connected.cv, &frame, &connected.device, &cancel)?;
        cancel.check()?;
        Ok::<_, String>((connected, result))
    })
    .await
    .map_err(|e| e.to_string())??;
    *session = Some(connected);
    Ok(result)
}

fn ember_class_name(class: &str) -> Option<&'static str> {
    Some(match class {
        "saber" => "剑",
        "archer" => "弓",
        "lancer" => "枪",
        "rider" => "骑",
        "caster" => "术",
        "assassin" => "暗",
        "berserker" => "狂",
        _ => return None,
    })
}

fn checked_level_pair(split: Option<(u64, u64)>, line: Option<&str>) -> Option<(u64, u64)> {
    let combined = line.and_then(|text| {
        let (left, right) = text.trim().split_once('/')?;
        Some((left.trim().parse().ok()?, right.trim().parse().ok()?))
    });
    if combined.is_some() && split.is_some() && combined != split {
        return None;
    }
    combined
        .or(split)
        .filter(|&(current, cap)| current > 0 && current <= cap && cap <= 120)
}

fn selected_level(cv: &mut SidecarClient, frame: &Path) -> Result<SelectedServantLevel, String> {
    use crate::screen::NormRect;
    let mut find = |target| {
        cv.find_element_by_name(Some(frame), "ServantEnhancement", target)
            .map_err(|e| e.to_string())
    };
    if !find("detect")?.found
        || !find("variants.main.detect")?.found
        || !find("targetSelected")?.found
    {
        return Err("请在国服从者强化页选好目标从者，再读取等级".into());
    }
    let slash = find("levelSlash")?;
    let unreadable = "等级数字未能辨认，请手动填写";
    let bounds = slash.region.filter(|_| slash.found).ok_or(unreadable)?;
    let read_box = |x, y, w, h| NormRect { x, y, w, h };
    let start = bounds.x + bounds.w;
    let current = number_in(
        cv,
        frame,
        read_box(
            656. / 1920.,
            682. / 1080.,
            bounds.x - 656. / 1920.,
            62. / 1080.,
        ),
    )?;
    let cap = number_in(cv, frame, read_box(start, 0.628, 0.463 - start, 0.065))?;
    let line = cv
        .ocr_region(
            Some(frame),
            read_box(652. / 1920., 680. / 1080., 248. / 1920., 64. / 1080.),
        )
        .map_err(|e| e.to_string())?;
    let confident_line = match line.fragments.as_slice() {
        [single] if single.ocr_confidence >= 0.92 => Some(single.text.as_str()),
        _ => None,
    };
    let (current, cap) = checked_level_pair(current.zip(cap), confident_line).ok_or(unreadable)?;
    let remaining = if current == cap {
        Some(0)
    } else {
        number_in(
            cv,
            frame,
            read_box(985. / 1920., 732. / 1080., 238. / 1920., 48. / 1080.),
        )?
    };
    let name = cv
        .ocr_region(Some(frame), read_box(0.0475, 0.8578, 0.215, 0.0422))
        .ok()
        .and_then(|r| r.fragments.into_iter().find(|f| f.ocr_confidence >= 0.90))
        .map(|f| f.text)
        .filter(|s| s.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c)));
    let ember_class = name
        .as_deref()
        .and_then(|name| {
            let catalog = crate::commands::catalog::selectable_servants_data().ok()?;
            let normalized = name.replace('奧', "奥");
            let classes: std::collections::BTreeSet<_> = catalog
                .iter()
                .filter(|s| {
                    s.name_cn == normalized
                        || s.name_cn_server.as_deref() == Some(&normalized)
                        || s.recognition_names_cn.contains(&normalized)
                })
                .map(|s| s.class.to_lowercase())
                .collect();
            if classes.len() != 1 {
                return None;
            }
            Some(ember_class_name(classes.first()?).unwrap_or("").to_owned())
        })
        .or_else(|| {
            let result = cv
                .ocr_region(
                    Some(frame),
                    read_box(128. / 1920., 865. / 1080., 331. / 1920., 75. / 1080.),
                )
                .ok()?;
            result
                .fragments
                .iter()
                .filter(|f| f.ocr_confidence >= 0.92)
                .find_map(|f| {
                    ember_class_name(&f.text.trim().to_ascii_lowercase()).map(str::to_owned)
                })
        });
    Ok(SelectedServantLevel {
        current: current as u32,
        cap: cap as u32,
        remaining,
        name,
        ember_class,
    })
}

pub(super) async fn with_cn_menu<T: Send + 'static>(
    app: crate::ProfileApp,
    read: impl FnOnce(&mut SidecarClient, &Path, &adb::Adb, &OperationCancellation) -> Result<T, String>
        + Send
        + 'static,
) -> Result<T, String> {
    with_cn_menu_linked(app, None, read).await
}

pub(crate) async fn with_cn_menu_linked<T: Send + 'static>(
    app: crate::ProfileApp,
    external_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    read: impl FnOnce(&mut SidecarClient, &Path, &adb::Adb, &OperationCancellation) -> Result<T, String>
        + Send
        + 'static,
) -> Result<T, String> {
    with_cn_menu_session(&mut None, app, external_cancel, read).await
}

#[tauri::command]
pub(crate) async fn read_cn_servant_level(
    app: crate::ProfileApp,
) -> Result<SelectedServantLevel, String> {
    let app_for_read = app.clone();
    with_cn_menu(app, move |cv, frame, device, cancel| {
        super::cn_nav::observe_with_recovery(
            &app_for_read,
            cv,
            device,
            cancel,
            frame,
            false,
            |cv, frame, _| selected_level(cv, frame),
        )
    })
    .await
}

#[tauri::command]
pub(crate) async fn read_cn_ember_stock(
    app: crate::ProfileApp,
) -> Result<crate::screen::EmberStock, String> {
    let app_for_read = app.clone();
    with_cn_menu(app, move |cv, frame, device, cancel| {
        read_stock(&app_for_read, cv, frame, device, cancel)
    })
    .await
}

fn read_stock(
    app: &crate::ProfileApp,
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
) -> Result<crate::screen::EmberStock, String> {
    let find = |cv: &mut SidecarClient, frame: &Path, key: &str| -> Result<Option<Point>, String> {
        let m = cv
            .find_element_by_name(Some(frame), "ServantEnhancement", key)
            .map_err(|e| e.to_string())?;
        Ok(m.found.then_some(Point::new(m.x, m.y)))
    };
    let missing = "请打开国服从者强化页并选好强化对象，或停在从者选择页";
    enum InitialStockState {
        AlreadyInList(crate::screen::EmberStock),
        OpenList { size: (u32, u32), open: Point },
    }
    let initial = super::cn_nav::observe_with_recovery(
        app,
        cv,
        device,
        cancel,
        frame,
        false,
        |cv, frame, size| {
            if find(cv, frame, "variants.servantSelect.detect")?.is_some() {
                return Ok(InitialStockState::AlreadyInList(
                    cv.read_ember_stock(frame).map_err(|e| e.to_string())?,
                ));
            }
            if find(cv, frame, "variants.main.detect")?.is_none() {
                return Err(missing.into());
            }
            let open = find(cv, frame, "targetSelected")?.ok_or(missing)?;
            Ok(InitialStockState::OpenList { size, open })
        },
    )?;
    let (size, open) = match initial {
        InitialStockState::AlreadyInList(stock) => return Ok(stock),
        InitialStockState::OpenList { size, open } => (size, open),
    };
    let wait_page = |cv: &mut SidecarClient, key: &str| -> Result<(u32, u32), String> {
        let deadline = Instant::now() + Duration::from_secs(6);
        while Instant::now() < deadline {
            cancel.wait(Duration::from_millis(260));
            let (fresh_size, found) = super::cn_nav::observe_with_recovery(
                app,
                cv,
                device,
                cancel,
                frame,
                true,
                |cv, frame, size| Ok((size, find(cv, frame, key)?.is_some())),
            )?;
            if found {
                return Ok(fresh_size);
            }
        }
        Err("强化页面未能确认，请查看模拟器再重试".into())
    };
    cancel.check()?;
    crate::touch::tap_humanized_with_cv(device, cv, size, open)?;
    wait_page(cv, "variants.servantSelect.detect")?;
    let stock = super::cn_nav::observe_with_recovery(
        app,
        cv,
        device,
        cancel,
        frame,
        false,
        |cv, frame, _| cv.read_ember_stock(frame).map_err(|e| e.to_string()),
    );
    // OCR can take seconds. Recheck the list and its close button on a fresh
    // frame before restoring the selected servant.
    let (close_size, close_point) = super::cn_nav::observe_with_recovery(
        app,
        cv,
        device,
        cancel,
        frame,
        true,
        |cv, frame, size| {
            if find(cv, frame, "variants.servantSelect.detect")?.is_none() {
                return Err("游戏页面已变化，请再次读取库存".into());
            }
            let pt = find(cv, frame, "closeTargetList")?
                .ok_or("未识别从者列表关闭按钮，请手动返回后重试")?;
            Ok((size, pt))
        },
    )?;
    cancel.check()?;
    crate::touch::tap_humanized_with_cv(device, cv, close_size, close_point)?;
    wait_page(cv, "variants.main.detect")?;
    stock
}

#[cfg(test)]
mod tests {
    use super::checked_level_pair;
    #[test]
    fn inconsistent_readings_cannot_silently_lower_a_servants_level() {
        assert_eq!(checked_level_pair(Some((60, 110)), Some("109/110")), None);
        assert_eq!(
            checked_level_pair(Some((109, 110)), Some("109/110")),
            Some((109, 110))
        );
        assert_eq!(checked_level_pair(Some((1, 25)), None), Some((1, 25)));
        assert_eq!(checked_level_pair(None, Some("90/90")), Some((90, 90)));
        assert_eq!(checked_level_pair(None, Some("112")), None);
    }
}

#[cfg(test)]
mod entry_tests {
    use super::*;
    use std::cell::Cell;

    // Run against real leases, advancing only the connector's monotonic clock.
    fn simulate_menu_wait(
        coordinator: &DeviceOperationCoordinator,
        cancel: Option<&AtomicBool>,
        attempts: &mut Vec<u64>,
        mut on_wait: impl FnMut(u64),
    ) -> Result<DeviceOperationLease, String> {
        let ms = Cell::new(0);
        reserve_menu_navigation_with(
            cancel,
            || {
                attempts.push(ms.get());
                coordinator.reserve_typed(DeviceOperation::NavigateMenus)
            },
            || Duration::from_millis(ms.get()),
            |delay| {
                assert!(delay > Duration::ZERO && delay <= Duration::from_millis(25));
                ms.set(ms.get() + delay.as_millis() as u64);
                on_wait(ms.get());
            },
        )
    }

    #[test]
    fn linked_menu_retries_a_transient_menu_lease_only() {
        let coordinator = DeviceOperationCoordinator::default();
        let mut lease = Some(coordinator.reserve(DeviceOperation::NavigateMenus).unwrap());
        let mut attempts = vec![];
        assert!(simulate_menu_wait(&coordinator, None, &mut attempts, |_| panic!()).is_err());
        assert_eq!(attempts, [0]);
        attempts.clear();
        let cancel = AtomicBool::new(false);
        let next = simulate_menu_wait(&coordinator, Some(&cancel), &mut attempts, |ms| {
            if ms >= 400 {
                drop(lease.take());
            }
        })
        .unwrap();
        assert_eq!(attempts, [0, 200, 400]);
        assert!(coordinator.require_idle().is_err());
        drop(next);
        assert!(coordinator.require_idle().is_ok());
    }

    #[test]
    fn linked_menu_stops_retrying_a_persistent_menu_conflict_after_four_seconds() {
        let coordinator = DeviceOperationCoordinator::default();
        let _lease = coordinator.reserve(DeviceOperation::NavigateMenus).unwrap();
        let cancel = AtomicBool::new(false);
        let mut attempts = vec![];
        let mut elapsed = 0;
        let error = simulate_menu_wait(&coordinator, Some(&cancel), &mut attempts, |ms| {
            elapsed = ms;
        })
        .unwrap_err();
        assert_eq!(error, "正在浏览游戏菜单，请稍后重试");
        assert_eq!(elapsed, 4000);
        assert_eq!(attempts, (0..4000).step_by(200).collect::<Vec<_>>());
    }

    #[test]
    fn linked_menu_does_not_wait_for_battles_capture_maintenance_or_cancellation() {
        use crate::device_operation::AutomationKind;
        let coordinator = DeviceOperationCoordinator::default();
        let cancel = AtomicBool::new(false);
        for operation in [
            DeviceOperation::Automation(AutomationKind::Battle),
            DeviceOperation::StartPacketCapture,
            DeviceOperation::UpdateApplication,
            DeviceOperation::ResetAdbConnection,
        ] {
            let _lease = coordinator.reserve(operation).unwrap();
            let expected = coordinator
                .reserve(DeviceOperation::NavigateMenus)
                .unwrap_err();
            let mut attempts = vec![];
            let result =
                simulate_menu_wait(&coordinator, Some(&cancel), &mut attempts, |_| panic!());
            assert_eq!(result.unwrap_err(), expected);
            assert_eq!(attempts, [0]);
        }
        cancel.store(true, Ordering::Release);
        let mut attempts = vec![];
        let result = simulate_menu_wait(&coordinator, Some(&cancel), &mut attempts, |_| panic!());
        assert_eq!(result.unwrap_err(), "操作已停止");
        assert!(attempts.is_empty());
    }

    #[test]
    fn linked_menu_cancellation_interrupts_an_active_wait() {
        let coordinator = DeviceOperationCoordinator::default();
        let _lease = coordinator.reserve(DeviceOperation::NavigateMenus).unwrap();
        let cancel = AtomicBool::new(false);
        let mut attempts = vec![];
        let result = simulate_menu_wait(&coordinator, Some(&cancel), &mut attempts, |ms| {
            assert!(ms <= 50);
            if ms == 50 {
                cancel.store(true, Ordering::Release);
            }
        });
        assert_eq!(result.unwrap_err(), "操作已停止");
        assert_eq!(attempts, [0]);
    }

    #[test]
    fn menu_wait_rejects_device_switch_round_trip_or_server_change_before_connecting() {
        for (server, serial, revision) in [
            (Server::Cn, "B", 8),
            (Server::Cn, "A", 9),
            (Server::Jp, "A", 7),
            (Server::Cn, "A", 7),
        ] {
            let coordinator = DeviceOperationCoordinator::default();
            let mut lease = Some(coordinator.reserve(DeviceOperation::NavigateMenus).unwrap());
            let cancel = AtomicBool::new(false);
            let selected = Cell::new((Server::Cn, "A", 7));
            let mut attempts = vec![];
            let result = MenuSelection::reserve(
                || {
                    let (server, serial, revision) = selected.get();
                    MenuSelection {
                        server,
                        serial: Some(serial.into()),
                        revision,
                    }
                },
                || {
                    simulate_menu_wait(&coordinator, Some(&cancel), &mut attempts, |ms| {
                        if ms == 100 && revision != 7 {
                            selected.set((Server::Cn, "B", 8));
                        }
                        if ms == 300 {
                            selected.set((server, serial, revision));
                        }
                        if ms == 400 {
                            drop(lease.take());
                        }
                    })
                },
            );
            assert_eq!(attempts, [0, 200, 400]);
            assert_eq!(coordinator.game_generation(), 2);
            if (server, serial, revision) == (Server::Cn, "A", 7) {
                let (_, owned) = result.unwrap();
                assert!(coordinator.require_idle().is_err());
                drop(owned);
            } else {
                assert_eq!(
                    result.unwrap_err(),
                    "游戏区服或设备已变化，请重新核对后继续"
                );
            }
            coordinator.require_idle().unwrap();
        }
    }

    fn page(keys: &[(&str, &str)], target: Destination) -> Option<Page> {
        resolve_page(target, &mut |screen, key| {
            Ok(keys
                .contains(&(screen, key))
                .then_some(Point::new(0.1, 0.05)))
        })
        .unwrap()
        .map(|(page, _)| page)
    }
    #[test]
    fn dream_entry_returns_from_selected_servant_then_reaches_bond_list() {
        let main = [
            ("ServantEnhancement", "detect"),
            ("ServantEnhancement", "variants.main.detect"),
            ("ServantEnhancement", "backToEnhancementMenu"),
        ];
        assert!(page(&main, Destination::Bond) == Some(Page::ReturnFromServant));
        assert!(page(&main, Destination::Servant) == Some(Page::Arrived));
        let select = [
            ("ServantEnhancement", "detect"),
            ("ServantEnhancement", "variants.servantSelect.detect"),
            ("ServantEnhancement", "closeTargetList"),
        ];
        assert!(page(&select, Destination::Bond) == Some(Page::CloseServantList));
        assert!(Page::CloseServantList < Page::ReturnFromServant);
        assert!(Page::ReturnFromServant < Page::EnhancementMenu);
        let menu = [
            ("Enhancement", "synthesisMenuTitle"),
            ("ServantEnhancement", "closeTargetList"),
            ("Enhancement", "terminalMenu"),
            ("Enhancement", "bondEntry"),
        ];
        assert!(page(&menu, Destination::Bond) == Some(Page::EnhancementMenu));
        assert!(
            page(
                &[("Enhancement", "bondTitle"), ("Enhancement", "bondSelect")],
                Destination::Bond
            ) == Some(Page::Arrived)
        );
    }
    #[test]
    fn dream_entry_does_not_tap_a_back_button_on_an_unidentified_page() {
        assert!(page(
            &[("ServantEnhancement", "backToEnhancementMenu")],
            Destination::Bond
        )
        .is_none());
    }
}
