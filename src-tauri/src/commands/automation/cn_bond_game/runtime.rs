//! Device-backed transitions for the durable dreamfire transaction.
use super::super::transaction::{BondGame, Submission, SubmitFailure, STOPPED};
use super::super::{get_pending_bond_route, BondQuote, BondRoute};
use super::readings::{button, confirmation_point, has_text, matched_name, rect, same_card};
use super::{
    number, pair, preview_read, read_result, refresh, require_preview, rows, settle, tap,
    tap_checked, NativeBondGame,
};
use crate::commands::automation::cn_battle_maintenance as maintenance;
use crate::commands::automation::cn_enhancement_entry::{
    open_cn_bond_limit_linked, with_cn_menu_linked,
};
use crate::commands::automation::{
    cn_activity, cn_chapter, cn_daily, cn_ember_workflow, input_size_for_taps,
};
use crate::runner::RunConfig;
use crate::screen::{Point, Screen};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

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
                    use crate::commands::automation::cn_enhancement_entry::{
                        list_page_signature, same_list_page, CandidateTrack, PageSignature,
                    };
                    let mut previous = PageSignature::default();
                    let mut phase = 0;
                    let mut track = CandidateTrack::default();
                    let mut selected = false;
                    for _ in 0..1600 {
                        refresh(cv, frame, device, cancel)?;
                        if !cv
                            .find_element_by_name(Some(frame), "Enhancement", "bondSelect")?
                            .found
                        {
                            return Err("梦火从者列表已变化，请重新读取预览".into());
                        }
                        let signature = list_page_signature(frame)?;
                        if same_list_page(&signature, &previous) {
                            if phase == 0 {
                                phase = 1;
                                previous = PageSignature::default();
                                continue;
                            }
                            if phase == 1 && track.count == 1 {
                                phase = 2;
                                previous = PageSignature::default();
                                continue;
                            }
                            break;
                        }
                        let found = cv.find_cn_bond_servants(frame, &target.face_template_paths)?;
                        let mut points = Vec::new();
                        for hit in found.matches.iter().filter(|m| m.found && m.score >= 0.90) {
                            if !points.iter().any(|p: &Point| {
                                (p.x - hit.x).abs() < 0.01 && (p.y - hit.y).abs() < 0.01
                            }) {
                                points.push(Point::new(hit.x, hit.y));
                            }
                        }
                        if points.len() > 1 {
                            return Err("同一画面有多个相同从者，请核对梦火对象".into());
                        }
                        if phase == 1 {
                            track.observe(&points).map_err(|_| {
                                "列表中有多个相同从者，请在游戏中点选梦火对象后重新读取预览"
                                    .to_string()
                            })?;
                        }
                        if phase == 2 {
                            if let Some(point) = points.first() {
                                tap(device, frame, cancel, *point)?;
                                selected = true;
                                break;
                            }
                        }
                        previous = signature;
                        let bytes = std::fs::read(frame).map_err(|e| e.to_string())?;
                        let size = png::Decoder::new(bytes.as_slice())
                            .read_info()
                            .map_err(|e| e.to_string())?
                            .info()
                            .size();
                        let (w, h) = input_size_for_taps(device.screen_size(), size);
                        cancel.check()?;
                        let top = Point::new(0.45, 0.42).to_physical(w, h);
                        let bottom = Point::new(0.45, 0.56).to_physical(w, h);
                        let (from, to) = if phase == 1 {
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
                            450,
                            240,
                        )?;
                        cancel.wait(Duration::from_millis(450));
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
                    return Err("梦火确认框或费用与已核对预览不一致，未点击决定".into());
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
            if let Some(signal) = &self.cancel {
                tauri::async_runtime::block_on(cn_activity::return_to_activity_controlled(
                    self.app.clone(),
                    route.quest_id,
                    route.ap,
                    activity.storm_pods,
                    signal.clone(),
                ))?;
            } else {
                tauri::async_runtime::block_on(cn_activity::return_to_activity(
                    self.app.clone(),
                    route.quest_id,
                    route.ap,
                    activity.storm_pods,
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
