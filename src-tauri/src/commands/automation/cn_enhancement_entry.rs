//! CN enhancement menu navigation, servant levels, and EXP inventory.
use crate::sync_util::MutexExt;
#[path = "cn_ember_batch.rs"]
mod batch;
#[path = "cn_ember_target.rs"]
mod target;
use super::{adb, input_size_for_taps, AdbDeviceSettings, Server};
use crate::device_operation::OperationCancellation;
use crate::device_operation::{DeviceOperation, DeviceOperationCoordinator, DeviceOperationLease};
use crate::screen::{Point, SidecarClient};
pub(crate) use batch::*;
use std::{
    path::Path,
    sync::Mutex,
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

impl CnMenuSession {
    fn connect(
        app: &crate::ProfileApp,
        external_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    ) -> Result<Self, String> {
        if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
            return Err("此功能使用国服游戏菜单".into());
        }
        let serial = app
            .state::<Mutex<AdbDeviceSettings>>()
            .lock_or_recover()
            .selected_adb_serial
            .clone();
        let lease = app
            .state::<DeviceOperationCoordinator>()
            .reserve(DeviceOperation::NavigateMenus)?;
        let cancel = lease.cancellation();
        let link = crate::device_operation::CancellationLink::new(external_cancel.clone(), cancel.clone());
        cancel.check()?;
        let mut device = adb::Adb::new(app, serial);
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
