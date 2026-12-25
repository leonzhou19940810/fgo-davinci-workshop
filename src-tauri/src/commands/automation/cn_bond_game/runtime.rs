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
    bond_selector_text, card_size_tiles, list_page_signature, open_cn_bond_limit_linked, with_cn_menu_linked,
    BondPage,
};
use crate::commands::automation::{cn_activity, cn_chapter, cn_daily, cn_ember_workflow, cn_nav};
use crate::runner::RunConfig;
use crate::screen::{Point, Screen, SidecarClient};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Goes to the top of the list, then down to its end. The servant is taken as
/// soon as a page shows them, on either way: bond and cap belong to the servant,
/// so copies are interchangeable, and the preview still proves who was chosen.
#[derive(Default)]
struct BondScan {
    going_down: bool,
    previous: Option<BondPage>,
    stationary: u8,
    seen_thumb: bool,
}

impl BondScan {
    /// True once the end was reached after starting from the top. A missed swipe
    /// in the middle of a long list is not an end. Without a rail (short list),
    /// the list has to stand still twice.
    fn arrive(&mut self, page: BondPage) -> Result<bool, String> {
        self.seen_thumb |= page.has_thumb();
        let Some(prior) = self.previous.replace(page) else {
            return Ok(false);
        };
        let current = self.previous.as_ref().unwrap();
        if prior.moved(current, self.going_down) {
            self.stationary = 0;
            return Ok(false);
        }
        self.stationary += 1;
        if !current.at_edge(self.going_down) {
            if self.stationary < 2 {
                return Ok(false);
            }
            if self.seen_thumb {
                return Err("梦火列表未到边界且滑动未生效，请核对画面后重试".into());
            }
        }
        self.stationary = 0;
        Ok(std::mem::replace(&mut self.going_down, true))
    }
}

/// The button at the lower left cycles through three card sizes and returns the
/// list to its top. Large cards are read most reliably. An unreadable button or
/// one that does not react is no reason to stop, since any size can be searched.
const CARD_SIZE_BUTTON: Point = Point::new(44. / 1920., 1014. / 1080.);

fn at_rest(first: Point, now: Point) -> bool {
    (first.x - now.x).abs() <= 0.004 && (first.y - now.y).abs() <= 0.004
}

fn use_large_cards<C>(
    game: &mut C,
    mut tiles: impl FnMut(&mut C) -> Result<Option<usize>, String>,
    mut press: impl FnMut(&mut C) -> Result<(), String>,
) -> Result<(), String> {
    for _ in 0..3 {
        // The search that follows takes its own frame and reports a lost page,
        // so a failed tap only means that the size stays as it is.
        if !matches!(tiles(game)?, Some(3 | 4)) || press(game).is_err() {
            break;
        }
    }
    Ok(())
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

/// A tap the emulator dropped would strand the way back on the success page, so
/// it is repeated while the same verified result is still showing.
fn leave_result<C>(
    game: &mut C,
    mut read: impl FnMut(&mut C) -> Result<Option<Point>, String>,
    mut press: impl FnMut(&mut C, Point) -> Result<(), String>,
) -> Result<(), String> {
    for _ in 0..3 {
        let Some(point) = read(game)? else {
            return Ok(());
        };
        press(game, point)?;
    }
    Ok(())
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
                    refresh(cv, frame, device, cancel)?;
                    let list_open = |cv: &mut SidecarClient| -> Result<bool, String> {
                        Ok(cv
                            .find_element_by_name(Some(frame), "Enhancement", "bondSelect")?
                            .found
                            || bond_selector_text(cv, frame)?)
                    };
                    let press = |cv: &mut SidecarClient, point| {
                        let size = cn_nav::input_size_for_frame(device, frame)?;
                        cancel.check()?;
                        crate::touch::tap_humanized_with_cv(device, cv, size, point)
                    };
                    use_large_cards(
                        cv,
                        |cv| {
                            if !list_open(cv)? {
                                return Err("梦火从者列表已变化，请重新读取预览".into());
                            }
                            card_size_tiles(frame)
                        },
                        |cv| {
                            press(cv, CARD_SIZE_BUTTON)?;
                            let wait = Duration::from_millis(900);
                            cn_nav::refresh_after_input(cv, device, frame, cancel, wait)
                        },
                    )?;
                    cancel.check()?;
                    let mut scan = BondScan::default();
                    let mut selected = false;
                    // 1000 large cards take about 150 swipes each way.
                    for _ in 0..400 {
                        let page = settled_page(
                            || {
                                refresh(cv, frame, device, cancel)?;
                                list_page_signature(frame)
                            },
                            || cancel.wait(Duration::from_millis(90)),
                        )?;
                        if !list_open(cv)? {
                            return Err("梦火从者列表已变化，请重新读取预览".into());
                        }
                        let find = |cv: &mut SidecarClient| -> Result<Option<Point>, String> {
                            let found =
                                cv.find_cn_bond_servants(frame, &target.face_template_paths)?;
                            Ok(found
                                .matches
                                .iter()
                                .find(|m| m.found && m.score >= 0.90)
                                .map(|m| Point::new(m.x, m.y)))
                        };
                        if let Some(first) = find(cv)? {
                            // A list that is still gliding must not be tapped.
                            refresh(cv, frame, device, cancel)?;
                            let Some(point) = find(cv)?.filter(|now| at_rest(first, *now)) else {
                                continue;
                            };
                            press(cv, point)?;
                            selected = true;
                            break;
                        }
                        if scan.arrive(page)? {
                            break;
                        }
                        let (w, h) = cn_nav::input_size_for_frame(device, frame)?;
                        cancel.check()?;
                        // 227 px on a 540 px viewport leaves 173 px overlap.
                        // Hold before lift to avoid inertial flings, then get a
                        // fresh frame. No second 450 ms sleep or blind scroll.
                        let top = Point::new(0.45, 0.36).to_physical(w, h);
                        let bottom = Point::new(0.45, 0.78).to_physical(w, h);
                        let (from, to) = if scan.going_down {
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
                    leave_result(
                        cv,
                        |cv| read_result(cv, frame, &quote),
                        |cv, point| {
                            let size = cn_nav::input_size_for_frame(device, frame)?;
                            cancel.check()?;
                            crate::touch::tap_humanized_with_cv(device, cv, size, point)?;
                            // Only a frame newer than the tap may ask for another.
                            let wait = Duration::from_millis(1200);
                            cn_nav::refresh_after_input(cv, device, frame, cancel, wait)
                        },
                    )?;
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
    fn the_success_page_is_pressed_only_while_it_is_still_showing() {
        let point = Point::new(0.5, 0.93);
        for (closes_after, presses) in [(0, 0), (1, 1), (2, 2), (9, 3)] {
            let mut pressed = 0;
            leave_result(
                &mut pressed,
                |pressed| Ok((*pressed < closes_after).then_some(point)),
                |pressed, at| {
                    assert_eq!((at.x, at.y), (point.x, point.y));
                    *pressed += 1;
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(pressed, presses);
        }
        let stopped = leave_result(
            &mut (),
            |_| Ok(Some(point)),
            |_, _| Err("操作已取消".into()),
        );
        assert!(stopped.is_err());
    }

    #[test]
    fn the_card_size_is_cycled_to_large_and_never_blocks_the_search() {
        // Tiles on the button: 2 is large, 3 medium, 4 small.
        for (start, presses) in [(Some(2), 0), (Some(3), 2), (Some(4), 1), (None, 0)] {
            let mut game = (start, 0);
            use_large_cards(
                &mut game,
                |game| Ok(game.0),
                |game| {
                    *game = (game.0.map(|n| if n == 4 { 2 } else { n + 1 }), game.1 + 1);
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(game.1, presses, "{start:?}");
        }
        let mut stuck = 0;
        use_large_cards(&mut stuck, |_| Ok(Some(4)), |n| Ok(*n += 1)).unwrap();
        assert_eq!(stuck, 3);
        // A tap that cannot be sent leaves the size alone, a lost page does not.
        assert!(use_large_cards(&mut (), |_| Ok(Some(4)), |_| Err("触控断开".into())).is_ok());
        assert!(use_large_cards(&mut (), |_| Err("列表已变化".into()), |_| Ok(())).is_err());
    }

    #[test]
    fn a_card_is_tapped_only_where_it_was_just_seen() {
        let card = Point::new(0.27, 0.545);
        assert!(at_rest(card, Point::new(0.271, 0.543)));
        assert!(!at_rest(card, Point::new(0.27, 0.56)), "8 px further down");
        assert!(!at_rest(card, Point::new(0.416, 0.545)), "another card");
    }

    #[test]
    fn blinking_labels_and_a_swipe_stalled_mid_list_do_not_end_the_search() {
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
        assert!(scan.going_down, "the top was reached");
        assert!(!scan.arrive(page(227, 240, false)).unwrap());
        assert!(!scan.arrive(page(227, 240, true)).unwrap());
        assert!(scan.arrive(page(227, 240, false)).is_err());
        assert!(page(227, 490, false).at_edge(true));

        // On 2026-12-25 pages that could not be laid over each other stopped the
        // run. They only have to differ for the search to go on.
        let mut scan = BondScan::default();
        assert!(!scan.arrive(page(0, 156, false)).unwrap());
        assert!(!scan.arrive(page(0, 156, false)).unwrap());
        assert!(!scan.arrive(page(312, 320, false)).unwrap());
        assert!(!scan.arrive(page(600, 490, false)).unwrap());
        assert!(scan.arrive(page(600, 490, true)).unwrap(), "the end");

        // 2026-12-24 20:13: pulled past the top, the list was read 19 px and then
        // 8 px away from rest. Only the page it comes to rest on may be compared.
        let sprung = |down: usize| page(300 - down, 156, false);
        let mut scan = BondScan::default();
        for swipe in [[19, 8, 0, 0], [14, 3, 0, 0]] {
            let mut downs = swipe.into_iter();
            let mut waits = 0;
            let rest = settled_page(|| Ok(sprung(downs.next().unwrap())), || waits += 1).unwrap();
            assert!(rest.same_position(&sprung(0)));
            assert_eq!(waits, 3);
            assert!(!scan.arrive(rest).unwrap());
        }
        assert!(scan.going_down);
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
