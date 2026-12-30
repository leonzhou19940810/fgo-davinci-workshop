//! Attack-card reads, taps, and stuck-selection recovery.

use super::*;

fn attack_picks(
    priority: &[AttackCard],
    cards: &[CommandCardMatch],
    nps: &[NoblePhantasmMatch],
    party_ids: &[Option<u32>; 3],
    party_supports: &[bool; 3],
    prefer_crit: bool,
) -> Vec<Pick> {
    let actionable = actionable_command_cards(cards);
    let mut used = HashSet::new();
    let mut picks = pick_by_priority_with_crit(
        priority,
        &actionable,
        nps,
        party_ids,
        party_supports,
        &mut used,
        &mut HashSet::new(),
        prefer_crit,
    );
    for pool in [actionable.as_slice(), cards] {
        if picks.len() < 3 {
            fill_remaining(&mut picks, pool, &mut used, prefer_crit);
        }
    }
    picks
}

impl Runner {
    /// Read the bottom NP gauges while the Battle screen is still visible.
    /// A one-second median-sample window avoids treating a transient dialogue
    /// overlay or visual effect as the final readiness state.
    pub(crate) fn read_noble_phantasm_gauges(
        &mut self,
        screen: &str,
        use_digit_readiness: bool,
    ) -> AutomationResult<Option<Vec<NoblePhantasmMatch>>> {
        let gauge_started = self.clock.now();
        loop {
            if self.attack_read_expired(gauge_started, "读取宝具数字") {
                return Ok(None);
            }
            let started = self.clock.now();
            let mut samples: Vec<Vec<NoblePhantasmMatch>> = Vec::new();

            loop {
                let sample = match if use_digit_readiness {
                    battle_step!(
                        self,
                        "battle.recognize_np",
                        self.sidecar().find_battle_noble_phantasms(None, None)
                    )
                    .recoverable()?
                } else {
                    battle_step!(
                        self,
                        "battle.recognize_np",
                        self.sidecar().find_noble_phantasms(None, None)
                    )
                    .recoverable()?
                } {
                    Ok(n) => n,
                    Err(err) => {
                        self.fail_action(screen, "读取宝具数字", err.to_string());
                        return Ok(None);
                    }
                };

                samples.push(sample);

                if self.is_cancelled() {
                    return Ok(None);
                }
                if np_gauge_sample_window_complete(self.clock.elapsed(started), samples.len()) {
                    break;
                }
                battle_step!(
                    self,
                    "battle.poll_wait",
                    self.clock.sleep(NP_GAUGE_SAMPLE_INTERVAL)
                );
            }

            let nps = if use_digit_readiness {
                aggregate_np_gauge_digit_samples(&samples)
            } else {
                aggregate_np_gauge_samples(&samples)
            };
            self.emit_np_recognition_diagnostics(screen, &nps);
            let read_complete = if use_digit_readiness {
                np_gauge_digit_read_complete(&nps)
            } else {
                np_gauge_read_complete(&nps)
            };
            if read_complete {
                return Ok(Some(nps));
            }
            if self.is_cancelled() {
                return Ok(None);
            }
            self.emit(screen, "宝具数字未识别完整，等待遮挡消失后重试");
            battle_step!(self, "battle.poll_wait", self.clock.sleep(ACTION_DELAY));
        }
    }

    /// Capture NP readiness before the attack button changes the screen to
    /// the command-card view. The result is consumed by `read_attack_state`.
    pub(crate) fn prepare_noble_phantasm_gauge_before_attack(&mut self) -> AutomationResult<bool> {
        if !self.current_attack_requires_np_recognition() {
            self.battle.pre_attack_nps = None;
            return Ok(true);
        }
        if !reads_np_gauge_before_attack(self.config.noble_phantasm_detection_mode) {
            return Ok(true);
        }

        self.battle.pre_attack_nps = None;
        if !self.battle.pre_attack_np_warning_emitted {
            self.emit_warn(
                "Battle",
                "当前使用攻击前宝具条识别，从者台词可能遮挡识别结果，请关闭台词",
            );
            self.battle.pre_attack_np_warning_emitted = true;
        }
        let Some(nps) = self.read_noble_phantasm_gauges("Battle", true)? else {
            return Ok(false);
        };
        self.battle.pre_attack_nps = Some(nps);
        Ok(true)
    }

    pub(crate) fn pick_and_tap_attack_cards(
        &mut self,
        cards: &[CommandCardMatch],
        nps: &[NoblePhantasmMatch],
        party_ids: &[Option<u32>; 3],
        party_supports: &[bool; 3],
        attack_priority_override: Option<&[AttackCard]>,
        combo: Option<CardCombo>,
    ) -> AutomationResult<()> {
        #[cfg(dev)]
        let decision = battle_span!(self, "battle.card_decision").entered();
        let configured: Option<Vec<_>> = if attack_priority_override.is_some() {
            None
        } else {
            let members = self.normal_current_party_members();
            attack_priority_for_current_scene(
                self.advanced_mode,
                self.battle.scene_config_used,
                &self.scenes,
                self.battle.current_scene_index,
                self.battle.current_turn_index,
            )
            .map(|cards| cards.iter().map(|c| attack_card_for_members(c, &members)).collect())
        };
        let priority = attack_priority_override.or(configured.as_deref());
        if priority.is_none() {
            self.emit("Attack", "场景未变更，按默认顺序补位");
        }
        let mut picks = attack_picks(
            priority.unwrap_or_default(),
            cards,
            nps,
            party_ids,
            party_supports,
            self.config.prefer_higher_critical_chance,
        );

        if let Some(combo) = combo {
            match choose_combo_picks(
                combo,
                priority.unwrap_or_default(),
                &picks,
                cards,
                party_ids,
                party_supports,
            ) {
                Ok(chosen) => {
                    self.emit("Attack", &format!("出卡打法：{}", combo.label()));
                    picks = chosen;
                }
                Err(reason) => self.emit(
                    "Attack",
                    &format!("{}：{reason}，本回合按配置的顺序出卡", combo.label()),
                ),
            }
        }

        if picks.is_empty() {
            self.emit("Attack", "未能选出任何卡，跳过");
            self.battle.scene_config_used = false;
            return Ok(());
        }

        #[cfg(dev)]
        drop(decision);
        self.tap_picks("Attack", &picks, cards, party_ids)?;
        Ok(())
    }

    pub(crate) fn tap_picks(
        &mut self,
        screen: &str,
        picks: &[Pick],
        cards: &[CommandCardMatch],
        party_ids: &[Option<u32>; 3],
    ) -> AutomationResult<()> {
        #[cfg(dev)]
        let submission = battle_span!(self, "battle.submit_cards").entered();
        if picks.is_empty() {
            self.emit(screen, "未能选出任何卡，跳过");
            self.battle.scene_config_used = false;
            return Ok(());
        }

        let mut pending: VecDeque<Pick> = picks.iter().cloned().collect();
        let mut replacements = replacement_command_card_picks_with_crit(
            picks,
            cards,
            self.config.prefer_higher_critical_chance,
        );
        while pending.len() < 3 {
            let Some(replacement) = replacements.pop_front() else {
                self.fail_action(screen, "补足选卡", "没有其他可用指令卡".into());
                return Ok(());
            };
            pending.push_back(replacement);
        }

        let mut selected_count = 0usize;
        let mut submitted_picks = Vec::with_capacity(3);
        while selected_count < 3 {
            let Some(pick) = pending.pop_front() else {
                self.fail_action(screen, "补足选卡", "没有其他可用指令卡".into());
                return Ok(());
            };
            let is_np = matches!(&pick, Pick::Np { .. });
            let submitted_pick = pick.clone();
            let (msg, point, selected_pick) = match pick {
                Pick::Card {
                    slot,
                    point,
                    servant_id,
                    suit,
                    from_priority,
                } => {
                    let label = match from_priority.as_deref() {
                        Some(p) => format!("选择 {p} → C{}", slot + 1),
                        None => format!("补位: C{}", slot + 1),
                    };
                    let detail = format!(
                        " ({}{})",
                        suit.as_deref().unwrap_or("?"),
                        servant_id.map(|id| format!("/{id}")).unwrap_or_default(),
                    );
                    (
                        format!("{}/3 {}{}", selected_count + 1, label, detail),
                        point,
                        AttackLogSelectedPick {
                            step: selected_count + 1,
                            total: 3,
                            from_priority,
                            kind: AttackLogPickKind::Card,
                            slot,
                            suit,
                            servant_id,
                        },
                    )
                }
                Pick::Np {
                    slot,
                    point,
                    from_priority,
                } => (
                    format!(
                        "{}/3 选择 {} → NP{}",
                        selected_count + 1,
                        from_priority,
                        slot + 1,
                    ),
                    point,
                    AttackLogSelectedPick {
                        step: selected_count + 1,
                        total: 3,
                        from_priority: Some(from_priority),
                        kind: AttackLogPickKind::Np,
                        slot,
                        suit: None,
                        servant_id: party_ids.get(slot as usize).copied().flatten(),
                    },
                ),
            };
            if screen == "Attack" {
                self.emit_attack(
                    &msg,
                    AttackLogMeta {
                        front_servant_ids: *party_ids,
                        candidate_servant_ids: None,
                        command_cards: None,
                        ready_np_slots: None,
                        selected_pick: Some(selected_pick),
                    },
                );
            } else {
                self.emit(screen, &msg);
            }
            if !self.tap_pick_with_stuck_selection_test(screen, point, selected_count) {
                return Ok(());
            }
            battle_step!(self, "battle.poll_wait", self.clock.sleep(ACTION_DELAY));

            if is_np {
                let cannot_use_np = match self
                    .observations()
                    .element(ATTACK_SCREEN, CANNOT_USE_NP_CLOSE_BUTTON_ELEMENT)
                    .recoverable()?
                {
                    Ok(matched) => matched.found,
                    Err(err) => {
                        self.fail_action(screen, "检测宝具是否可用", err.to_string());
                        return Ok(());
                    }
                };
                if cannot_use_np {
                    self.emit_warn(screen, "宝具无法使用，关闭提示并改用其他指令卡");
                    if !self.tap_at(screen, CANNOT_USE_NP_CLOSE_POINT) {
                        return Ok(());
                    }
                    battle_step!(self, "battle.poll_wait", self.clock.sleep(ACTION_DELAY));
                    let Some(replacement) = replacements.pop_front() else {
                        self.fail_action(screen, "替换无法使用的宝具", "没有其他可用指令卡".into());
                        return Ok(());
                    };
                    pending.push_back(replacement);
                    continue;
                }
            }

            submitted_picks.push(submitted_pick);
            selected_count += 1;
        }

        if let Some(turn) = self.battle.known_turn() {
            let positions = submitted_picks
                .iter()
                .filter_map(|pick| match pick {
                    Pick::Np { slot, .. } => Some(*slot as usize),
                    Pick::Card { .. } => None,
                })
                .collect();
            self.battle.fought.press(turn, positions);
        }
        self.last_attack_plan = Some(AttackRetryPlan {
            picks: submitted_picks,
            cards: cards.to_vec(),
            party_ids: *party_ids,
        });
        #[cfg(dev)]
        drop(submission);
        let transition = self.transition_battle_flow(BattleFlowEvent::AttackCardsSubmitted {
            at: self.clock.now(),
        });
        #[cfg(dev)]
        if transition.accepted {
            if let Some(plan) = &self.last_attack_plan {
                self.battle_trace.record_submission(&plan.picks);
            }
        }
        #[cfg(not(dev))]
        let _ = transition;

        // Reset for next cycle
        self.battle.scene_config_used = false;
        Ok(())
    }

    pub(in crate::runner) fn read_noble_phantasms_for_retry(
        &mut self,
    ) -> AutomationResult<Option<Vec<NoblePhantasmMatch>>> {
        if !self.current_attack_requires_np_recognition() {
            self.battle.pre_attack_nps = None;
            return Ok(Some(Vec::new()));
        }
        Ok(match self.config.noble_phantasm_detection_mode {
            NoblePhantasmDetectionMode::Card => self.read_np_cards("重试时识别宝具卡")?,
            NoblePhantasmDetectionMode::Gauge => {
                self.read_noble_phantasm_gauges("Attack", false)?
            }
            NoblePhantasmDetectionMode::GaugeBeforeAttack => {
                let nps = self.battle.pre_attack_nps.clone();
                if nps.is_none() {
                    self.fail_action(
                        "Attack",
                        "重试时读取攻击前宝具条",
                        "未找到重新识别的宝具条结果".into(),
                    );
                }
                nps
            }
        })
    }

    pub(crate) fn retry_attack_picks(
        &self,
        picks: &[Pick],
        cards: &[CommandCardMatch],
        party_ids: &[Option<u32>; 3],
        nps: &[NoblePhantasmMatch],
    ) -> Vec<Pick> {
        let prefer_crit = self.config.prefer_higher_critical_chance;
        let members = self.normal_current_party_members();
        let priority = if self.is_story_clear_overtime_turn() {
            Some(story_generic_attack_priority("story_overtime"))
        } else {
            normal_turn_for_current_scene(
                &self.scenes,
                self.battle.current_scene_index,
                self.battle.current_turn_index,
            )
            .filter(|t| !self.advanced_mode && t.attack_mode == AttackMode::Normal)
            .map(|t| {
                t.attack_priority
                    .iter()
                    .map(|card| attack_card_for_members(card, &members))
                    .collect()
            })
        };
        if let Some(priority) = &priority {
            let ready = priority
                .iter()
                .filter_map(|entry| parse_priority_card(entry.card.as_deref()?))
                .any(|(pos, kind)| {
                    kind == "np" && nps.iter().any(|np| np.ready && np.slot as usize == pos - 1)
                });
            if ready {
                // Recovery reopens the same turn, including any order changes.
                let supports = members
                    .map(|member| member.is_some_and(|m| m.is_support));
                let picks = attack_picks(priority, cards, nps, party_ids, &supports, prefer_crit);
                return self
                    .active_card_combo()
                    .and_then(|combo| {
                        choose_combo_picks(combo, priority, &picks, cards, party_ids, &supports)
                            .ok()
                    })
                    .unwrap_or(picks);
            }
        }
        refresh_retry_picks_for_np_state(picks, cards, nps, prefer_crit)
    }

    /// Recover a chain whose three issued taps left the game on the Attack
    /// screen. Reuse the command-card hand after returning to Battle and
    /// refresh NP readiness only when the current turn requires it.
    pub(crate) fn recover_stuck_attack_selection(&mut self) -> AutomationResult<()> {
        let Some(plan) = self.last_attack_plan.clone() else {
            self.emit_warn("Attack", "选卡未完成，但没有可复用的选卡记录");
            return Ok(());
        };
        #[cfg(dev)]
        self.battle_trace.begin_retry();
        #[cfg(dev)]
        let _retry = battle_span!(self, "battle.attack_retry").entered();

        self.emit_warn(
            "Attack",
            "选卡提交后仍停留在指令卡画面，返回并复用本轮选卡重试",
        );
        if !self.tap_at("Attack", ATTACK_SCREEN_RETURN) {
            return Ok(());
        }
        battle_step!(self, "battle.poll_wait", self.clock.sleep(ACTION_DELAY));
        if !self.wait_for_attack_button("Battle", ATTACK_RETRY_NAVIGATION_TIMEOUT)? {
            self.emit_warn("Attack", "选卡重试返回 Battle 超时，稍后继续恢复");
            return Ok(());
        }

        self.transition_battle_flow(BattleFlowEvent::BattleActionable);
        if !self.tap_attack_button()? {
            return Ok(());
        }
        if !self.wait_for_retry_attack_screen_stable(ATTACK_RETRY_NAVIGATION_TIMEOUT)? {
            self.emit_warn("Attack", "选卡重试等待指令卡画面稳定超时");
            return Ok(());
        }
        self.transition_battle_flow(BattleFlowEvent::AttackScreenDetected);
        battle_step!(
            self,
            "battle.poll_wait",
            self.clock.sleep(ATTACK_RETRY_SCREEN_SETTLE)
        );

        let Some(nps) = self.read_noble_phantasms_for_retry()? else {
            return Ok(());
        };
        let retry_picks = battle_step!(
            self,
            "battle.card_decision",
            self.retry_attack_picks(&plan.picks, &plan.cards, &plan.party_ids, &nps)
        );
        if retry_picks.len() < 3 {
            self.fail_action(
                "Attack",
                "重试选卡",
                "宝具不可用且没有足够的指令卡补位".into(),
            );
            return Ok(());
        }
        self.emit("Attack", "指令卡画面已稳定，重试选卡");
        self.tap_picks("Attack", &retry_picks, &plan.cards, &plan.party_ids)?;
        if !self.battle.awaiting_attack_resolution() {
            return Ok(());
        }

        Ok(
            if self.confirm_retried_attack_submission(ATTACK_SUBMISSION_STUCK_TIMEOUT)? {
                self.emit("Attack", "已确认重试选卡成功");
            } else {
                self.emit_warn("Attack", "重试选卡后仍未离开指令卡画面，将再次恢复");
            },
        )
    }

    fn wait_for_retry_attack_screen_stable(&mut self, timeout: Duration) -> AutomationResult<bool> {
        let started_at = self.clock.now();
        let mut consecutive_attack_polls = 0u32;
        loop {
            if self.is_cancelled() {
                return Ok(false);
            }
            match self.detect_run_screen().recoverable()? {
                Ok(Screen::Attack) => {
                    consecutive_attack_polls += 1;
                    if consecutive_attack_polls >= ATTACK_RETRY_SCREEN_STABLE_POLLS {
                        return Ok(true);
                    }
                }
                Ok(_) | Err(_) => consecutive_attack_polls = 0,
            }
            if self.clock.elapsed(started_at) >= timeout {
                return Ok(false);
            }
            battle_step!(
                self,
                "battle.poll_wait",
                self.clock.sleep(SKILL_POLL_INTERVAL)
            );
        }
    }

    fn confirm_retried_attack_submission(&mut self, timeout: Duration) -> AutomationResult<bool> {
        let started_at = self.clock.now();
        let mut consecutive_non_attack_polls = 0u32;
        loop {
            if self.is_cancelled() {
                return Ok(false);
            }
            let screen = self.detect_run_screen().recoverable()?;
            if let Ok(screen) = screen {
                self.battle.observe_submitted_cards(screen, self.clock.now());
            }
            match screen {
                Ok(Screen::Attack) => consecutive_non_attack_polls = 0,
                Ok(_) => {
                    consecutive_non_attack_polls += 1;
                    if consecutive_non_attack_polls >= 2 {
                        return Ok(true);
                    }
                }
                Err(_) => consecutive_non_attack_polls = 0,
            }
            if self.clock.elapsed(started_at) >= timeout {
                return Ok(false);
            }
            battle_step!(
                self,
                "battle.poll_wait",
                self.clock.sleep(SKILL_POLL_INTERVAL)
            );
        }
    }
}
