use super::*;

fn verified_story_tap(expected: &StoryQuestRow, rows: &[StoryQuestRow]) -> Result<Point, String> {
    validate_story_row_eligible(expected)?;
    let fresh = find_matching_story_row(rows, expected)
        .ok_or("当前剧情列表已变化，请重新核对后继续")?;
    validate_story_row_eligible(fresh)?;
    Ok(fresh.tap)
}

impl StoryPort for DevicePort {
    fn read(&self) -> Result<Saved, String> {
        self.checked()
    }
    fn save(&mut self, saved: Saved) -> Result<(), String> {
        <Self as Port>::save(self, saved)
    }
    async fn inspect_startup_screen(&mut self) -> Result<StoryStartupCheck, String> {
        self.checked()?;
        let cancel = self.cancel_handle();
        let app_for_read = self.app.clone();
        with_cn_menu_linked(
            self.app.clone(),
            Some(cancel),
            move |cv, frame, device, cancel| {
                crate::commands::automation::cn_nav::observe_with_recovery(
                    &app_for_read,
                    cv,
                    device,
                    cancel,
                    frame,
                    false,
                    |cv, frame, _| {
                        cancel.check()?;
                        let screen = cv.detect(Some(frame)).map_err(|e| e.to_string())?;
                        let modal = crate::commands::automation::cn_nav::probe_cn_modal(
                            cv,
                            frame,
                            Some(screen),
                        )?;
                        let attack_button_visible = if screen == Screen::Battle {
                            find_point(cv, frame, "Battle", "attack_button")?.is_some()
                        } else {
                            false
                        };
                        evaluate_story_startup_decision(screen, modal, attack_button_visible)
                    },
                )
            },
        )
        .await
    }
    async fn scan_list(&mut self, settle_rewards: bool) -> Result<StoryQuestListView, String> {
        self.checked()?;
        let cancel = self.cancel_handle();
        if settle_rewards {
            close_clear_reward(self.app.clone(), cancel.clone()).await?;
        }
        self.checked()?;
        let app_for_read = self.app.clone();
        with_cn_menu_linked(
            self.app.clone(),
            Some(cancel),
            move |cv, frame, device, cancel| {
                crate::commands::automation::cn_nav::observe_with_recovery(
                    &app_for_read,
                    cv,
                    device,
                    cancel,
                    frame,
                    false,
                    |cv, frame, _| {
                        cancel.check()?;
                        if let crate::commands::automation::cn_nav::CnModalDecision::PauseDanger {
                            reason,
                            ..
                        } = crate::commands::automation::cn_nav::probe_cn_modal(cv, frame, None)?
                        {
                            return Err(reason);
                        }
                        cv.read_cn_story_list(frame).map_err(|e| e.to_string())
                    },
                )
            },
        )
        .await
    }
    async fn auto_locate_story_list(&mut self) -> Result<Option<StoryQuestListView>, String> {
        self.checked()?;
        let cancel = self.cancel_handle();
        open_cn_main_interlude_story_list(self.app.clone(), cancel).await
    }
    async fn scroll_list_down(&mut self) -> Result<(), String> {
        self.checked()?;
        let cancel = self.cancel_handle();
        with_cn_menu_linked(
            self.app.clone(),
            Some(cancel),
            |cv, frame, device, cancel| {
                cancel.check()?;
                let (w, h) = tap_size(device, frame)?;
                let from = Point::new(0.74, 0.76).to_physical(w, h);
                let to = Point::new(0.74, 0.28).to_physical(w, h);
                crate::touch::swipe_settled_with_cv(device, cv, (w, h), from, to, 420, 240)?;
                cancel.wait(Duration::from_millis(750));
                cancel.check()?;
                Ok(())
            },
        )
        .await
    }
    async fn drive_phase_segment(
        &mut self,
        row_to_tap: Option<&StoryQuestRow>,
        route: &mut StoryPhaseRoute,
        _label: &str,
    ) -> Result<PhaseSegmentOutcome, String> {
        self.checked()?;
        let cancel = self.cancel_handle();
        let target = row_to_tap.cloned();
        let mut route_state = route.clone();
        let app_for_loop = self.app.clone();
        let (outcome, updated_route) = with_cn_menu_linked(
            self.app.clone(),
            Some(cancel),
            move |cv, frame, device, cancel| {
                let mut need_fresh = false;
                if let Some(ref expected) = target {
                    cancel.check()?;
                    // A live item price overrides AP 0. Return the decision separately
                    // from CV errors so a rejected row pauses without another probe.
                    let (size, decision) = crate::commands::automation::cn_nav::observe_with_recovery(
                        &app_for_loop,
                        cv,
                        device,
                        cancel,
                        frame,
                        false,
                        |cv, frame, size| {
                            let live = cv.read_cn_story_list(frame).map_err(|e| e.to_string())?;
                            Ok((size, verified_story_tap(expected, &live.rows)))
                        },
                    )?;
                    let tap = match decision {
                        Ok(tap) => tap,
                        Err(reason) => return Ok((PhaseSegmentOutcome::Paused(reason), route_state)),
                    };
                    cancel.check()?;
                    crate::touch::tap_humanized_with_cv(device, cv, size, tap)?;
                    cancel.wait(Duration::from_millis(650));
                    need_fresh = true;
                }

                loop {
                    cancel.check()?;
                    let (size, (obs, support_modal)) =
                        crate::commands::automation::cn_nav::observe_with_recovery(
                            &app_for_loop,
                            cv,
                            device,
                            cancel,
                            frame,
                            need_fresh,
                            |cv, frame, size| {
                                Ok((
                                    size,
                                    observe_story_frame(
                                        cv,
                                        frame,
                                        route_state.activity_seen(),
                                        route_state.allow_prebattle_support_modal(),
                                        route_state.support_modal_context(),
                                    )?,
                                ))
                            },
                        )?;
                    need_fresh = false;
                    let action = if let Some(modal_action) = support_modal {
                        route_state.advance_support_modal(modal_action)
                    } else {
                        route_state.next(&obs)
                    };
                    match action {
                        StoryPhaseAction::Tap { point, .. } => {
                            cancel.check()?;
                            crate::touch::tap_humanized_with_cv(device, cv, size, point)?;
                            need_fresh = true;
                            cancel.wait(Duration::from_millis(550));
                        }
                        StoryPhaseAction::Wait(_) => {
                            cancel.wait(Duration::from_millis(500));
                        }
                        StoryPhaseAction::HandOffBattle { direct_battle } => {
                            return Ok((
                                PhaseSegmentOutcome::HandOffBattle { direct_battle },
                                route_state,
                            ));
                        }
                        StoryPhaseAction::Pause(reason) => {
                            return Ok((PhaseSegmentOutcome::Paused(reason), route_state));
                        }
                        StoryPhaseAction::Settled => {
                            cancel.wait(Duration::from_millis(450));
                            let after = crate::commands::automation::cn_nav::observe_with_recovery(
                                &app_for_loop,
                                cv,
                                device,
                                cancel,
                                frame,
                                true,
                                |cv, frame, _| {
                                    cv.read_cn_story_list(frame).map_err(|e| e.to_string())
                                },
                            )?;
                            return Ok((PhaseSegmentOutcome::Settled(after), route_state));
                        }
                    }
                }
            },
        )
        .await?;
        *route = updated_route;
        Ok(outcome)
    }
    async fn battle(
        &mut self,
        config: RunConfig,
        attempt: String,
    ) -> Result<BattleOutcome, String> {
        self.checked()?;
        self.run_battle_inner(config, attempt, None).await
    }
}

impl StoryChapterPort for DevicePort {
    fn read(&self) -> Result<Saved, String> {
        self.checked()
    }
    fn save(&mut self, saved: Saved) -> Result<(), String> {
        <Self as Port>::save(self, saved)
    }
    fn resolve_project_config(&self, project_id: &str) -> Result<RunConfig, String> {
        let project = crate::commands::projects::read_projects(&self.app)?
            .into_iter()
            .find(|p| p.id == project_id)
            .ok_or_else(|| format!("特殊关卡自选队伍已不存在（{project_id}），请重新选择"))?;
        if project.advanced_mode {
            return Err(format!("特殊关卡自选队伍「{}」需为普通队伍", project.name));
        }
        Ok(RunConfig::from_project(&project))
    }
    async fn locate_quest_list(
        &mut self,
        quest_id: u32,
        chapter_quest_titles: &[String],
        settle_rewards: bool,
    ) -> Result<StoryQuestListView, String> {
        self.checked()?;
        let cancel = self.cancel_handle();
        if settle_rewards {
            close_clear_reward(self.app.clone(), cancel.clone()).await?;
        }
        self.checked()?;
        locate_cn_story_chapter_quest(
            self.app.clone(),
            quest_id,
            chapter_quest_titles.to_vec(),
            cancel,
        )
        .await
    }
    async fn scan_current_list(&mut self) -> Result<StoryQuestListView, String> {
        <Self as StoryPort>::scan_list(self, false).await
    }
    async fn scroll_list_down(&mut self) -> Result<(), String> {
        <Self as StoryPort>::scroll_list_down(self).await
    }
    async fn drive_phase_segment(
        &mut self,
        row_to_tap: Option<&StoryQuestRow>,
        route: &mut StoryPhaseRoute,
        label: &str,
    ) -> Result<PhaseSegmentOutcome, String> {
        <Self as StoryPort>::drive_phase_segment(self, row_to_tap, route, label).await
    }
    async fn battle(
        &mut self,
        config: RunConfig,
        attempt: String,
    ) -> Result<BattleOutcome, String> {
        <Self as StoryPort>::battle(self, config, attempt).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pre_tap_checks_both_prices_and_only_returns_a_verified_live_point() {
        let rows: Vec<StoryQuestRow> = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../sidecar/cv-code/tests/test_data/cn_story_item_cost_rows.json"
        ))).unwrap();
        for item in rows {
            let mut ordinary = item.clone();
            ordinary.item_cost = false;
            ordinary.ap = Some(0);
            for (expected, fresh) in [(&ordinary, &item), (&item, &ordinary)] {
                let reason = verified_story_tap(expected, std::slice::from_ref(fresh)).unwrap_err();
                assert!(reason.contains("活动专属道具") && reason.contains(&item.title));
            }
            let mut moved = ordinary.clone();
            moved.tap.y = 0.7;
            assert_eq!(verified_story_tap(&ordinary, &[moved]).unwrap().y, 0.7);
        }
    }
}
