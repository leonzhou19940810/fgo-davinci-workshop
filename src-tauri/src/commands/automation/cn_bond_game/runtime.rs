//! Device-backed transitions for the durable dreamfire transaction.
use super::super::transaction::{BondGame, Submission, SubmitFailure, REFUSED, STOPPED};
use super::super::{get_pending_bond_route, BondQuote, BondRoute};
use super::readings::{button, confirmation_point, has_text, matched_name, rect, same_card};
use super::{
    number, pair, preview_read, read_result, refresh, require_preview, rows, settle, tap,
    tap_checked, NativeBondGame,
};
use crate::commands::automation::cn_battle_maintenance as maintenance;
use crate::commands::automation::cn_enhancement_entry::{
    bond_selector_text, list_page_signature, open_cn_bond_limit_linked, with_cn_menu_linked,
    BondPage,
};
use crate::commands::automation::{cn_activity, cn_chapter, cn_daily, cn_ember_workflow, cn_nav};
use crate::runner::RunConfig;
use crate::screen::{Point, Screen};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum ScanPhase {
    #[default]
    SeekTop,
    Audit,
    Return,
}

#[derive(Default)]
struct BondScan {
    phase: ScanPhase,
    previous: Option<BondPage>,
    stationary: u8,
    offset: i32,
    candidate: Option<(f64, i32)>,
    seen_thumb: bool,
}

impl BondScan {
    // A missed swipe in the middle of a long list is not an endpoint.
    // When there is no rail (short list), verify stasis twice.
    fn arrive(&mut self, page: BondPage) -> Result<bool, String> {
        let down = self.phase == ScanPhase::Audit;
        self.seen_thumb |= page.has_thumb();
        let Some(prior) = self.previous.replace(page) else {
            return Ok(false);
        };
        let current = self.previous.as_ref().unwrap();
        let movement = if down {
            prior.advance(current)?
        } else {
            current.advance(&prior)?
        };
        if movement != 0 {
            self.stationary = 0;
            self.offset += if down {
                movement as i32
            } else {
                -(movement as i32)
            };
            return Ok(false);
        }
        self.stationary += 1;
        if !current.at_edge(down) {
            if self.stationary < 2 {
                return Ok(false);
            }
            if self.seen_thumb {
                return Err("梦火列表未到边界且滑动未生效，请核对画面后重试".into());
            }
        }
        self.stationary = 0;
        if self.phase == ScanPhase::SeekTop {
            self.phase = ScanPhase::Audit;
            self.offset = 0;
            return Ok(false);
        }
        Ok(true)
    }

    fn observe(&mut self, hits: &[Point], at_edge: bool) -> Result<Option<Point>, String> {
        if hits.len() > 1 {
            return Err("同一画面有多个相同从者，请核对梦火对象".into());
        }
        if let Some(&point) = hits.first() {
            let y = self.offset + (point.y * 540.).round() as i32;
            if let Some((x, prior)) = self.candidate {
                // Even the smallest grid has ~100 px column/row pitch. The
                // margin allows subpixel resize drift over a whole return trip.
                let tolerance = if self.phase == ScanPhase::Return {
                    32
                } else {
                    8
                };
                if (x - point.x).abs() > 0.02 || y.abs_diff(prior) > tolerance {
                    return Err(
                        "列表中有多个相同从者或顺序已变化，请在游戏中点选后重新读取预览".into(),
                    );
                }
                if self.phase == ScanPhase::Return {
                    return Ok(Some(point));
                }
            }
            self.candidate = Some((point.x, y));
        }
        if at_edge && self.phase == ScanPhase::Audit && self.candidate.is_some() {
            if let Some(&point) = hits.first() {
                return Ok(Some(point));
            }
            self.phase = ScanPhase::Return;
        }
        Ok(None)
    }
}

/// Pulled past either end, the list springs back for about 0.6 seconds. A page
/// read meanwhile makes the next one appear to move against the swipe.
fn settled_page(
    mut read: impl FnMut() -> Result<BondPage, String>,
    mut wait: impl FnMut(),
) -> Result<BondPage, String> {
    let mut page = read()?;
    for _ in 0..12 {
        wait();
        let next = read()?;
        let settled = page.same_position(&next);
        page = next;
        if settled {
            break;
        }
    }
    Ok(page)
}

impl NativeBondGame {
    fn check_return(&self) -> Result<(), String> {
        if let Some(ticket) = &self.automatic {
            maintenance::check_auto_resume(&self.app, ticket)?;
        }
        Ok(())
    }
}

impl BondGame for NativeBondGame {
    fn preview(&mut self, name: &str, level: u32) -> Result<BondQuote, String> {
        if let Some(id) = &self.ember_workflow_id {
            cn_ember_workflow::ensure_ember_bond_active(&self.app, &self.ticket_id, id)?;
        }
        let app = self.app.clone();
        let name = name.to_owned();
        let prior = self.quote.clone();
        if prior.is_none() {
            let expected_name = name.clone();
            let allowed_ids = self.owned_servants.clone();
            let selected = tauri::async_runtime::block_on(with_cn_menu_linked(
                app.clone(),
                self.cancel.clone(),
                move |cv, frame, device, cancel| {
                    refresh(cv, frame, device, cancel)?;
                    if require_preview(cv, frame).is_ok() {
                        return preview_read(cv, frame, &expected_name, &allowed_ids).map(Some);
                    }
                    Ok(None)
                },
            ))?;
            if let Some(quote) = selected {
                if quote.level != level {
                    return Err("所选从者的牵绊等级与满绊对象不一致".into());
                }
                self.quote = Some(quote.clone());
                return Ok(quote);
            }
            settle(app.clone(), self.cancel.clone())?;
            tauri::async_runtime::block_on(open_cn_bond_limit_linked(
                app.clone(),
                self.cancel.clone(),
            ))?;
        }
        let target = if prior.is_none() {
            let servants = crate::commands::catalog::servants_data()?;
            let selected_id = crate::commands::catalog::resolve_cn_servant_identity_name(
                &name,
                &self.owned_servants,
            )?;
            let selected = servants
                .iter()
                .find(|s| s.id == selected_id)
                .ok_or("满绊从者未能与原队伍的自有从者匹配")?;
            Some(crate::commands::catalog::load_enhancement_target(
                &app,
                &selected.variant_key,
            )?)
        } else {
            None
        };
        let allowed_ids = self.owned_servants.clone();
        let quote = tauri::async_runtime::block_on(with_cn_menu_linked(
            app,
            self.cancel.clone(),
            move |cv, frame, device, cancel| {
                if let Some(target) = target {
                    let mut scan = BondScan::default();
                    let mut selected = false;
                    for _ in 0..1600 {
                        let page = settled_page(
                            || {
                                refresh(cv, frame, device, cancel)?;
                                list_page_signature(frame)
                            },
                            || cancel.wait(Duration::from_millis(90)),
                        )?;
                        if !cv
                            .find_element_by_name(Some(frame), "Enhancement", "bondSelect")?
                            .found
                            && !bond_selector_text(cv, frame)?
                        {
                            return Err("梦火从者列表已变化，请重新读取预览".into());
                        }
                        let edge = scan.arrive(page)?;
                        if scan.phase != ScanPhase::SeekTop {
                            let found =
                                cv.find_cn_bond_servants(frame, &target.face_template_paths)?;
                            let points: Vec<_> = found
                                .matches
                                .iter()
                                .filter(|m| m.found && m.score >= 0.90)
                                .map(|m| Point::new(m.x, m.y))
                                .collect();
                            let returning = scan.phase == ScanPhase::Return;
                            if let Some(point) = scan.observe(&points, edge)? {
                                tap(device, frame, cancel, point)?;
                                selected = true;
                                break;
                            }
                            if edge && (returning || scan.candidate.is_none()) {
                                break;
                            }
                        }
                        let (w, h) = cn_nav::input_size_for_frame(device, frame)?;
                        cancel.check()?;
                        // 227 px on a 540 px viewport leaves 173 px overlap.
                        // Hold before lift to avoid inertial flings, then get a
                        // fresh frame. No second 450 ms sleep or blind scroll.
                        let top = Point::new(0.45, 0.36).to_physical(w, h);
                        let bottom = Point::new(0.45, 0.78).to_physical(w, h);
                        let (from, to) = if scan.phase == ScanPhase::Audit {
                            (bottom, top)
                        } else {
                            (top, bottom)
                        };
                        crate::touch::swipe_settled_with_cv(
                            device,
                            cv,
                            (w, h),
                            from,
                            to,
                            300,
                            240,
                        )?;
                        cancel.wait(Duration::from_millis(160));
                    }
                    if !selected {
                        return Err(format!(
                            "当前可开放列表未找到「{name}」，请核对牵绊上限与筛选"
                        ));
                    }
                    let end = Instant::now() + Duration::from_secs(8);
                    while Instant::now() < end {
                        cancel.wait(Duration::from_millis(350));
                        refresh(cv, frame, device, cancel)?;
                        if let Ok(quote) = preview_read(cv, frame, &name, &allowed_ids) {
                            if quote.level == level {
                                return Ok(quote);
                            }
                            return Err("所选从者的牵绊等级已变化".into());
                        }
                    }
                    return Err("所选从者的梦火预览尚未读全，请等待后重试".into());
                }
                let mut actual = preview_read(cv, frame, &name, &allowed_ids)?;
                if let Some(prior) = prior {
                    if !same_card(&actual.portrait, &prior.portrait) {
                        return Err("梦火对象卡面发生变化，请重新核对".into());
                    }
                    // Preserve the initial normalized fingerprint after confirming it.
                    actual.portrait = prior.portrait;
                }
                Ok(actual)
            },
        ))?;
        self.quote = Some(quote.clone());
        Ok(quote)
    }
    fn confirm_once(&mut self, quote: &BondQuote) -> Result<(), SubmitFailure> {
        let submission = std::sync::Arc::new(Submission::default());
        let worker = submission.clone();
        let automatic = self.automatic.clone();
        let quote = quote.clone();
        let app = self.app.clone();
        let ticket_id = self.ticket_id.clone();
        let ember_id = self.ember_workflow_id.clone();
        let allowed_ids = self.owned_servants.clone();
        let result = tauri::async_runtime::block_on(with_cn_menu_linked(
            self.app.clone(),
            self.cancel.clone(),
            move |cv, frame, device, cancel| {
                refresh(cv, frame, device, cancel)?;
                let actual = preview_read(cv, frame, &quote.servant, &allowed_ids)?;
                if !same_card(&actual.portrait, &quote.portrait)
                    || actual.level != quote.level
                    || actual.previous_cap != quote.previous_cap
                    || actual.next_cap != quote.next_cap
                    || actual.qp != quote.qp
                    || actual.lanterns != quote.lanterns
                    || actual.owned_lanterns != quote.owned_lanterns
                    || actual.owned_qp != quote.owned_qp
                {
                    return Err("梦火预览已变化，已停止提交".into());
                }
                let point = button(&rows(cv, frame, rect(772, 466, 958, 537))?, "开放")
                    .ok_or("未能核对开放按钮")?;
                let check = || {
                    if let Some(id) = &ember_id {
                        cn_ember_workflow::ensure_ember_bond_active(&app, &ticket_id, id)?;
                    }
                    if let Some(ticket) = &automatic {
                        maintenance::check_dreamfire(&app, ticket, true)
                            .map_err(|_| STOPPED.to_string())?;
                    }
                    cancel.check()
                };
                tap_checked(device, frame, cancel, point, || {
                    worker.before_input(false, check)
                })?;
                // The CN dialog identifies the operation and its QP, but omits
                // the servant's name. Identity comes from the stable bound
                // preview immediately above; fees are independently read here.
                for _ in 0..10 {
                    cancel.wait(Duration::from_millis(400));
                    refresh(cv, frame, device, cancel)?;
                    let dialog = rows(cv, frame, rect(135, 75, 825, 500))?;
                    if !has_text(&dialog, "是否进行牵绊等级上限开放") {
                        continue;
                    }
                    let cost = number(cv, frame, rect(510, 226, 657, 259))?;
                    let owned = number(cv, frame, rect(480, 264, 660, 295))?;
                    if let Some(point) = confirmation_point(&dialog, cost, owned, &quote) {
                        tap_checked(device, frame, cancel, point, || {
                            worker.before_input(true, check)
                        })?;
                        return Ok(());
                    }
                    return Err(REFUSED.into());
                }
                Err("未能核对梦火最终确认框，请检查游戏；不会重发开放操作".into())
            },
        ));
        self.confirmed_submission = result.is_ok();
        result.map_err(|error| {
            let stopped = self
                .cancel
                .as_ref()
                .is_some_and(|flag| flag.load(Ordering::Acquire));
            submission.failure(stopped, error)
        })
    }
    fn opened(&mut self, quote: &BondQuote) -> Result<bool, String> {
        let quote = quote.clone();
        let confirmed_submission = self.confirmed_submission;
        let allowed_ids = self.owned_servants.clone();
        tauri::async_runtime::block_on(with_cn_menu_linked(
            self.app.clone(),
            self.cancel.clone(),
            move |cv, frame, device, cancel| {
                let end = Instant::now() + Duration::from_secs(30);
                while Instant::now() < end {
                    refresh(cv, frame, device, cancel)?;
                    if require_preview(cv, frame).is_ok() {
                        if let Ok((level, cap)) = pair(cv, frame, rect(329, 175, 421, 219)) {
                            if level == quote.level
                                && cap == quote.next_cap
                                && matched_name(
                                    &rows(cv, frame, rect(55, 466, 253, 485))?
                                        .iter()
                                        .filter(|r| r.ocr_confidence >= 0.90)
                                        .map(|r| r.text.as_str())
                                        .collect::<String>(),
                                    &quote.servant,
                                    &allowed_ids,
                                )
                                && same_card(
                                    &cv.find_ember_materials(frame, "tray")?.portrait,
                                    &quote.portrait,
                                )
                            {
                                return Ok(true);
                            }
                        }
                    }
                    if read_result(cv, frame, &quote)?.is_some() {
                        if confirmed_submission {
                            // Do not dismiss the only success evidence here.
                            // apply() persists Opened before resume() may leave.
                            return Ok(true);
                        }
                        return Err(
                            "本次最终确认记录无法核对，请选回同一从者核对上限；不会重复使用梦火"
                                .into(),
                        );
                    }
                    if cv
                        .find_element_by_name(Some(frame), "Enhancement", "bondEmpty")?
                        .found
                    {
                        return Err(
                            "已返回空白梦火页面，请选回同一从者核对上限；不会重复使用梦火".into(),
                        );
                    }
                    cancel.wait(Duration::from_millis(450));
                }
                Ok(false)
            },
        ))
    }
    fn resume(&mut self, route: Option<&BondRoute>, config: RunConfig) -> Result<(), String> {
        self.check_return()?;
        if let Some(quote) = self.quote.clone() {
            // The workflow has durably saved Opened before this adapter is
            // called. It is now safe to dismiss the verified result animation,
            // which returns to the CN empty selection page.
            tauri::async_runtime::block_on(with_cn_menu_linked(
                self.app.clone(),
                self.cancel.clone(),
                move |cv, frame, device, cancel| {
                    refresh(cv, frame, device, cancel)?;
                    if let Some(point) = read_result(cv, frame, &quote)? {
                        tap(device, frame, cancel, point)?;
                        cancel.wait(Duration::from_millis(700));
                    }
                    Ok(())
                },
            ))?;
        }
        if route.is_none() {
            tauri::async_runtime::block_on(with_cn_menu_linked(
                self.app.clone(),
                self.cancel.clone(),
                |cv, frame, device, cancel| {
                    refresh(cv, frame, device, cancel)?;
                    if cv.detect(Some(frame))? != Screen::SupportSelect {
                        return Err("请先手动返回原关卡的助战选择页，再继续剩余场数".into());
                    }
                    Ok(())
                },
            ))?;
            self.check_return()?;
            return cn_ember_workflow::start_battle_after_bond(
                self.app.clone(),
                config,
                self.ticket_id.clone(),
                self.completed_runs,
                self.ember_workflow_id.clone(),
                None,
            );
        }
        let route = route.unwrap();
        if let Some(activity) = &route.activity {
            self.check_return()?;
            let refill_follows = config.may_refill_ap();
            if let Some(signal) = &self.cancel {
                tauri::async_runtime::block_on(cn_activity::return_to_activity_controlled(
                    self.app.clone(),
                    route.quest_id,
                    route.ap,
                    activity.storm_pods,
                    signal.clone(),
                    refill_follows,
                ))?;
            } else {
                tauri::async_runtime::block_on(cn_activity::return_to_activity(
                    self.app.clone(),
                    route.quest_id,
                    route.ap,
                    activity.storm_pods,
                    refill_follows,
                ))?;
            }
            self.check_return()?;
            return cn_ember_workflow::start_battle_after_bond(
                self.app.clone(),
                config,
                self.ticket_id.clone(),
                self.completed_runs,
                self.ember_workflow_id.clone(),
                get_pending_bond_route(self.app.clone())?
                    .filter(|r| r.quest_id == route.quest_id)
                    .map(|r| r.token)
                    .ok_or("返回关卡绑定已变化")
                    .map(Some)?,
            );
        }
        // Return from the bond preview to the ordinary menu before reusing the
        // same route that led into the interrupted run.
        tauri::async_runtime::block_on(with_cn_menu_linked(
            self.app.clone(),
            self.cancel.clone(),
            |cv, frame, device, cancel| {
                for _ in 0..4 {
                    refresh(cv, frame, device, cancel)?;
                    let terminal_title = cv
                        .find_element_by_name(Some(frame), "Enhancement", "terminalTitle")?
                        .found;
                    if terminal_title {
                        return Ok(());
                    }
                    let top = rows(cv, frame, rect(0, 0, 138, 66))?;
                    if cv
                        .find_element_by_name(Some(frame), "Enhancement", "terminalMenu")?
                        .found
                        && button(&top, "通知").is_some()
                    {
                        return Ok(());
                    }
                    let p = button(&top, "返回强化菜单")
                        .or_else(|| button(&top, "关闭"))
                        .ok_or("未能识别返回菜单按钮")?;
                    tap(device, frame, cancel, p)?;
                    cancel.wait(Duration::from_millis(700));
                }
                Err("未能返回国服终端".into())
            },
        ))?;
        if self.route.as_ref().map(|r| r.quest_id) != Some(route.quest_id) {
            return Err("原关卡记录已变化".into());
        }
        self.check_return()?;
        if route.ember {
            tauri::async_runtime::block_on(cn_daily::enter_cn_ember_quest_controlled(
                self.app.clone(),
                route.quest_id,
                route.ap,
                self.cancel.clone().unwrap_or_default(),
            ))?;
        } else if let Some(signal) = &self.cancel {
            tauri::async_runtime::block_on(cn_chapter::return_to_cn_chapter_quest_controlled(
                self.app.clone(),
                route.quest_id,
                route.ap,
                signal.clone(),
            ))?;
        } else {
            tauri::async_runtime::block_on(cn_chapter::return_to_cn_chapter_quest(
                self.app.clone(),
                route.quest_id,
                route.ap,
            ))?;
        }
        self.check_return()?;
        cn_ember_workflow::start_battle_after_bond(
            self.app.clone(),
            config,
            self.ticket_id.clone(),
            self.completed_runs,
            self.ember_workflow_id.clone(),
            get_pending_bond_route(self.app.clone())?
                .filter(|r| r.quest_id == route.quest_id)
                .map(|r| r.token)
                .ok_or("返回关卡绑定已变化")
                .map(Some)?,
        )
    }
}

#[cfg(test)]
mod scan_tests {
    use super::*;

    #[test]
    fn cannot_select_until_the_last_page_and_return_must_relocate_the_same_card() {
        let p = Point::new(0.52, 0.54);
        let mut scan = BondScan {
            phase: ScanPhase::Audit,
            ..Default::default()
        };
        assert_eq!(scan.observe(&[p], false).unwrap(), None);
        scan.offset = 227;
        assert_eq!(scan.observe(&[], true).unwrap(), None);
        assert!(scan.phase == ScanPhase::Return);
        scan.offset = 0;
        assert_eq!(scan.observe(&[p], false).unwrap(), Some(p));
        assert!(scan.observe(&[Point::new(0.52, 0.74)], false).is_err());
        assert!(scan.observe(&[p, p], true).is_err());
    }

    #[test]
    fn overlapping_card_is_one_but_same_column_second_copy_can_also_move_up() {
        let mut scan = BondScan {
            phase: ScanPhase::Audit,
            ..Default::default()
        };
        let point = |y: f64| Point::new(0.52, y / 540.);
        scan.observe(&[point(449.)], false).unwrap();
        scan.offset = 227;
        assert_eq!(scan.observe(&[point(222.)], false).unwrap(), None);
        assert_eq!(
            scan.observe(&[point(222.)], true).unwrap(),
            Some(point(222.))
        );
        // At the same x a different copy one 7-column row lower can still
        // move upwards from 449 to 328 across one large page turn.
        assert!(scan.observe(&[point(328.)], true).is_err());
    }

    #[test]
    fn measured_overlap_blinking_and_stalled_mid_list_do_not_end_the_audit() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("page.png");
        let page = |offset: usize, thumb: usize, blink: bool| {
            let mut rgb = vec![0u8; 960 * 540 * 3];
            for y in 140..530 {
                for x in (63..730).step_by(16) {
                    let pos = (y + offset) * 960 + x;
                    let value = ((pos * 7919 ^ (pos >> 5) * 3571) % 241) as u8;
                    let p = (y * 960 + x) * 3;
                    rgb[p..p + 3].fill(if blink && y < 151 { 255 } else { value });
                }
            }
            for y in thumb..thumb + 26 {
                rgb[(y * 960 + 755) * 3..(y * 960 + 764) * 3].fill(250);
            }
            let mut enc = png::Encoder::new(std::fs::File::create(&path).unwrap(), 960, 540);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&rgb).unwrap();
            list_page_signature(&path).unwrap()
        };
        let mut scan = BondScan::default();
        assert!(!scan.arrive(page(0, 156, false)).unwrap());
        assert!(!scan.arrive(page(0, 155, true)).unwrap());
        assert!(scan.phase == ScanPhase::Audit);
        assert!(!scan.arrive(page(227, 240, false)).unwrap());
        assert_eq!(scan.offset, 227);
        assert!(!scan.arrive(page(227, 240, true)).unwrap());
        assert!(scan.arrive(page(227, 240, false)).is_err());
        assert!(page(0, 156, false).advance(&page(312, 320, false)).is_err());
        assert!(page(227, 490, false).at_edge(true));

        // 2026-12-24 20:13: pulled past the top, the list was read 19 px and then
        // 8 px away from rest. Only the page it comes to rest on may be compared.
        let sprung = |down: usize| page(300 - down, 156, false);
        let mut scan = BondScan::default();
        assert!(!scan.arrive(sprung(19)).unwrap());
        assert!(scan.arrive(sprung(8)).is_err());
        let mut scan = BondScan::default();
        for swipe in [[19, 8, 0, 0], [14, 3, 0, 0]] {
            let mut downs = swipe.into_iter();
            let mut waits = 0;
            let rest = settled_page(|| Ok(sprung(downs.next().unwrap())), || waits += 1).unwrap();
            assert!(rest.same_position(&sprung(0)));
            assert_eq!(waits, 3);
            assert!(!scan.arrive(rest).unwrap());
        }
        assert!(scan.phase == ScanPhase::Audit);
        // A list that never stops is still read, and arrive decides about it.
        let mut reads = 0;
        let moving = || {
            reads += 1;
            Ok(page(reads * 20, 156, false))
        };
        assert!(settled_page(moving, || ()).is_ok());
        assert_eq!(reads, 13);
    }
}
