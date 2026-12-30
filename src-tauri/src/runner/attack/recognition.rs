//! Card presentation, bounded owner recognition and NP readiness reads.
use super::*;

impl Runner {
    fn current_attack_is_critical(&self) -> bool {
        !self.advanced_mode
            && normal_turn_for_current_scene(
                &self.scenes,
                self.battle.current_scene_index,
                self.battle.current_turn_index,
            )
            .is_some_and(|turn| turn.attack_mode == AttackMode::Critical)
            || self.active_card_combo() == Some(CardCombo::Critical)
    }

    fn capture_unrecognized_critical_chance_screenshot(&mut self) -> AutomationResult<PathBuf> {
        let dir = unrecognized_critical_chance_screenshot_dir_in_root(&crate::profile_data_dir(
            self.app(),
        ));
        std::fs::create_dir_all(&dir).context("创建暴击率识别截图目录失败")?;
        let path = dir.join(unrecognized_critical_chance_screenshot_filename(
            std::time::SystemTime::now(),
            self.completed_mission_runs,
        ));
        let jpeg = self
            .sidecar()
            .get_frame_jpeg(0.0)
            .context("获取暴击率识别视频帧失败")?;
        std::fs::write(&path, jpeg).context("写入暴击率识别截图失败")?;
        Ok(path)
    }

    pub(super) fn read_np_cards(
        &mut self,
        action: &str,
    ) -> AutomationResult<Option<Vec<NoblePhantasmMatch>>> {
        let started = self.clock.now();
        let mut attempt = 0;
        loop {
            if self.is_cancelled() || self.attack_read_expired(started, action) {
                return Ok(None);
            }
            let mut nps = match battle_step!(
                self,
                "battle.recognize_np",
                self.sidecar().find_noble_phantasms(None, None)
            )
            .recoverable()?
            {
                Ok(nps) => nps,
                Err(err) => {
                    self.fail_action("Attack", action, err.to_string());
                    return Ok(None);
                }
            };
            self.emit_np_recognition_diagnostics("Attack", &nps);
            if !np_card_read_complete(&nps) {
                self.emit("Attack", "宝具卡尚未识别完整，等待卡面稳定后重试");
            } else if np_card_needs_reveal_retry(&nps, attempt) {
                attempt += 1;
                self.emit("Attack", "宝具条已亮，等待宝具卡显示后重试");
            } else {
                apply_np_detection_mode(&mut nps, NoblePhantasmDetectionMode::Card);
                return Ok(Some(nps));
            }
            battle_step!(
                self,
                "battle.card_settle_wait",
                self.clock.sleep(ACTION_DELAY)
            );
        }
    }

    pub(crate) fn read_attack_state(
        &mut self,
        party_ids: &[Option<u32>; 3],
        recognize_command_cards: bool,
        tolerate_missing_owners: bool,
    ) -> AutomationResult<Option<(Vec<CommandCardMatch>, Vec<NoblePhantasmMatch>)>> {
        let tolerate_missing_owners =
            tolerate_missing_owners || self.config.prefer_higher_critical_chance;
        let recognize_critical_chance = should_log_command_card_crit_chances(
            self.config.prefer_higher_critical_chance,
            self.current_attack_is_critical(),
        );
        let include_critical_chance = recognize_critical_chance
            || self.advanced_mode
            || self.active_card_combo().is_some()
            || normal_turn_for_current_scene(
                &self.scenes,
                self.battle.current_scene_index,
                self.battle.current_turn_index,
            )
            .is_some_and(|turn| turn.attack_mode == AttackMode::Advanced);
        let recognition_settle_delay =
            command_card_recognition_settle_delay(recognize_critical_chance);
        if !recognition_settle_delay.is_zero() {
            self.emit("Attack", "等待 1 秒后识别指令卡暴击率");
            battle_step!(
                self,
                "battle.card_settle_wait",
                self.clock.sleep(recognition_settle_delay)
            );
        }

        // Start with the expected front line for speed. If owner recognition
        // repeatedly fails, a servant probably died and a back-line member
        // moved forward, so broaden the template candidates to the full team.
        let full_candidate_ids = command_card_candidate_ids(&self.build_full_party_ids());
        let configured_frontline_count = party_ids.iter().flatten().count();
        let mut candidate_ids = if self.battle.command_card_owner_fallback_to_full_party {
            full_candidate_ids.clone()
        } else {
            command_card_candidate_ids(party_ids)
        };

        let np_detection_mode = self.config.noble_phantasm_detection_mode;
        let mut await_card_presentation =
            should_wait_for_command_card_presentation(np_detection_mode);
        let cards_started = self.clock.now();
        let cards = if recognize_command_cards {
            self.emit_attack(
                &format!("指令卡候选从者: {:?}", candidate_ids),
                AttackLogMeta {
                    front_servant_ids: *party_ids,
                    candidate_servant_ids: Some(candidate_ids.clone()),
                    command_cards: None,
                    ready_np_slots: None,
                    selected_pick: None,
                },
            );

            if self.assets_dir.is_none() {
                self.emit("Attack", "未找到从者资源目录，将无法按从者匹配指令卡");
            }

            let assets_dir = self.assets_dir.clone();
            let mut full_party_missing_owner_attempts: u32 = 0;
            loop {
                if self.attack_read_expired(cards_started, "识别指令卡") {
                    return Ok(None);
                }
                let used_full_party_candidates =
                    self.battle.command_card_owner_fallback_to_full_party;
                let cards = match battle_step!(
                    self,
                    "battle.recognize_cards",
                    self.observations().cards(
                        &candidate_ids,
                        assets_dir.as_deref(),
                        std::mem::take(&mut await_card_presentation),
                        include_critical_chance,
                    )
                )
                .recoverable()?
                {
                    Ok(c) => c,
                    Err(err) => {
                        self.fail_action("Attack", "识别指令卡", err.to_string());
                        return Ok(None);
                    }
                };
                if !command_cards_visible(&cards) {
                    if self.is_cancelled() {
                        return Ok(None);
                    }
                    self.emit("Attack", "指令卡尚未完全出现，等待卡面稳定后重试");
                    battle_step!(
                        self,
                        "battle.card_settle_wait",
                        self.clock.sleep(ACTION_DELAY)
                    );
                    continue;
                }
                if !should_retry_command_card_owner_detection(
                    &cards,
                    &candidate_ids,
                    configured_frontline_count,
                ) {
                    if configured_frontline_count < 3
                        && cards
                            .iter()
                            .any(|card| !card.is_stunned && card.servant_id.is_none())
                    {
                        self.emit_warn(
                            "Attack",
                            "当前从者配置不满三位，跳过强制识别所有指令卡归属。",
                        );
                    }
                    if !self.battle.command_card_owner_fallback_to_full_party {
                        self.battle.command_card_owner_failure_count = 0;
                    }
                    break cards;
                }
                if used_full_party_candidates {
                    full_party_missing_owner_attempts += 1;
                    if allow_missing_card_owner_fallback(
                        tolerate_missing_owners,
                        self.config.story_clear,
                        full_party_missing_owner_attempts,
                    ) {
                        self.emit_warn(
                            "Attack",
                            "警告：全队候选仍有指令卡成员未识别（可能已换上未配置的助战或后排从者），将按原卡位继续出卡",
                        );
                        break cards;
                    }
                }
                if !self.battle.command_card_owner_fallback_to_full_party {
                    self.battle.command_card_owner_failure_count += 1;
                }
                if self.battle.command_card_owner_failure_count
                    >= COMMAND_CARD_FRONTLINE_OWNER_FAILURE_LIMIT
                    && !self.battle.command_card_owner_fallback_to_full_party
                {
                    self.battle.command_card_owner_fallback_to_full_party = true;
                    candidate_ids = full_candidate_ids.clone();
                    self.emit_warn(
                        "Attack",
                        "警告：指令卡归属已连续 3 次识别失败，本场战斗后续将改为检测全队六人",
                    );
                    self.emit_attack(
                        "指令卡归属连续识别失败，改用全队六人候选",
                        AttackLogMeta {
                            front_servant_ids: *party_ids,
                            candidate_servant_ids: Some(candidate_ids.clone()),
                            command_cards: None,
                            ready_np_slots: None,
                            selected_pick: None,
                        },
                    );
                }
                if self.is_cancelled() {
                    return Ok(None);
                }
                self.emit("Attack", "指令卡从者未识别，等待卡面稳定后重试");
                battle_step!(
                    self,
                    "battle.card_settle_wait",
                    self.clock.sleep(ACTION_DELAY)
                );
            }
        } else {
            let cards = loop {
                if self.attack_read_expired(cards_started, "等待指令卡") {
                    return Ok(None);
                }
                let cards = match battle_step!(
                    self,
                    "battle.recognize_cards",
                    self.observations().cards(
                        &[],
                        None,
                        std::mem::take(&mut await_card_presentation),
                        include_critical_chance,
                    )
                )
                .recoverable()?
                {
                    Ok(c) => c,
                    Err(err) => {
                        self.fail_action("Attack", "等待指令卡出现", err.to_string());
                        return Ok(None);
                    }
                };
                if command_cards_visible(&cards) {
                    break cards;
                }
                if self.is_cancelled() {
                    return Ok(None);
                }
                self.emit("Attack", "指令卡尚未完全出现，等待卡面稳定后重试");
                battle_step!(
                    self,
                    "battle.card_settle_wait",
                    self.clock.sleep(ACTION_DELAY)
                );
            };
            self.emit("Attack", "未配置普通指令卡，跳过指令卡归属识别");
            cards
        };
        if recognize_critical_chance {
            self.emit(
                "Attack",
                &format!("指令卡暴击率：{}", format_command_card_crit_chances(&cards)),
            );
        }
        if should_capture_unrecognized_critical_chance(
            self.config.auto_capture_unrecognized_critical_chance,
            recognize_critical_chance,
            &cards,
        ) {
            match self
                .capture_unrecognized_critical_chance_screenshot()
                .recoverable()?
            {
                Ok(path) => self.emit(
                    "Attack",
                    &format!("无法识别暴击率截图已保存: {}", path.display()),
                ),
                Err(err) => self.emit_warn(
                    "Attack",
                    &format!("无法识别暴击率截图保存失败，继续选卡: {err}"),
                ),
            }
        }
        let recognize_noble_phantasms = self.current_attack_requires_np_recognition();
        let nps = if !recognize_noble_phantasms {
            self.battle.pre_attack_nps = None;
            Vec::new()
        } else {
            match np_detection_mode {
                NoblePhantasmDetectionMode::Card => {
                    let Some(nps) = self.read_np_cards("识别宝具卡")? else {
                        return Ok(None);
                    };
                    nps
                }
                NoblePhantasmDetectionMode::Gauge => {
                    let Some(nps) = self.read_noble_phantasm_gauges("Attack", false)? else {
                        return Ok(None);
                    };
                    nps
                }
                NoblePhantasmDetectionMode::GaugeBeforeAttack => {
                    let Some(nps) = self.battle.pre_attack_nps.clone() else {
                        self.fail_action(
                            "Attack",
                            "读取攻击前宝具条",
                            "未找到攻击前缓存的宝具条识别结果".into(),
                        );
                        return Ok(None);
                    };
                    nps
                }
            }
        };

        if recognize_command_cards {
            let card_summary: Vec<String> = cards
                .iter()
                .map(|c| {
                    let owner = c
                        .servant_id
                        .and_then(|id| {
                            Some(format!("{id}{}", if c.is_support { "[支]" } else { "" }))
                        })
                        .unwrap_or_else(|| "未识别".into());
                    format!(
                        "C{}={}/{}",
                        c.slot + 1,
                        c.suit.as_deref().unwrap_or("?"),
                        owner,
                    )
                })
                .collect();
            self.emit_attack(
                &format!("指令卡: {}", card_summary.join(" ")),
                AttackLogMeta {
                    front_servant_ids: *party_ids,
                    candidate_servant_ids: None,
                    command_cards: Some(command_cards_log_meta(&cards)),
                    ready_np_slots: None,
                    selected_pick: None,
                },
            );
        }
        if recognize_noble_phantasms {
            let ready: Vec<String> = nps
                .iter()
                .filter(|n| n.ready)
                .map(|n| format!("NP{}", n.slot + 1))
                .collect();
            let ready_np_slots: Vec<u32> = nps.iter().filter(|n| n.ready).map(|n| n.slot).collect();
            if ready.is_empty() {
                self.emit_attack(
                    "宝具就绪: 无",
                    AttackLogMeta {
                        front_servant_ids: *party_ids,
                        candidate_servant_ids: None,
                        command_cards: None,
                        ready_np_slots: Some(ready_np_slots),
                        selected_pick: None,
                    },
                );
            } else {
                self.emit_attack(
                    &format!("宝具就绪: {}", ready.join(" ")),
                    AttackLogMeta {
                        front_servant_ids: *party_ids,
                        candidate_servant_ids: None,
                        command_cards: None,
                        ready_np_slots: Some(ready_np_slots),
                        selected_pick: None,
                    },
                );
            }
        }

        if reads_np_gauge_before_attack(np_detection_mode) {
            self.battle.pre_attack_nps = None;
        }

        Ok(Some((cards, nps)))
    }
}
