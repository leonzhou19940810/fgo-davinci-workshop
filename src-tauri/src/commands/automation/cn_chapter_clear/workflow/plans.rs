use super::*;

pub(in crate::commands::automation::cn_chapter_clear) fn new_saved(
    config: RunConfig,
    plan: ChapterClearPlan,
    serial: Option<String>,
) -> Saved {
    let total_quests = plan.quests.len();
    let chapter_id = plan.chapter_id;
    let chapter_name = plan.chapter_name.clone();
    Saved {
        suspended: None,
        start_from_quest_id: None,
        queued_story_quests: BTreeMap::new(),
        unconfirmed_story: Vec::new(),
        story_ap_balance: None,
        story_phase_ap: None,
        story_phase_apple_key: None,
        story_phase_apple_counts: Default::default(),
        legacy_story_phase_apples_used: None,
        ap_recovery_usage: Default::default(),
        bond_rotation: None,
        pending_bond_observations: Vec::new(),
        workflow: ChapterClearWorkflow {
            ap_policy: Default::default(),
            waiting_ap: None,
            bond_rotation: None,
            allow_natural_ap: false,
            allow_apple_recovery: false,
            use_teapot: false,
            id: uuid::Uuid::new_v4().to_string(),
            dock_revision: 0,
            mode: ChapterClearMode::Free,
            chapter_id,
            chapter_name: chapter_name.clone(),
            project_id: config.project_id.clone(),
            stage: ChapterClearStage::Scanning,
            quests: plan
                .quests
                .into_iter()
                .map(|q| ChapterClearQuestProgress {
                    catalog_ap: None,
                    catalog_phases: None,
                    special_reason: None,
                    clear_dependencies: q.clear_dependencies,
                    quest_id: q.quest_id,
                    chapter_id,
                    chapter_name: chapter_name.clone(),
                    title: q.name,
                    spot: q.spot,
                    status: ChapterClearQuestStatus::Pending,
                    completed_runs: 0,
                    observed_remaining: None,
                    message: "待读取首通进度".into(),
                    skip_reason: None,
                    special_quest: false,
                    assigned_team_name: None,
                })
                .collect(),
            chapters: Vec::new(),
            current_chapter_index: 0,
            queued_chapter_ids: vec![chapter_id],
            story_chapter_count: None,
            paused_by_activity_end: false,
            ignore_ledger: false,
            awaiting_manual_confirmation: false,
            paused_in_battle: false,
            can_safe_retreat_zero_ap: false,
            can_force_enter_unread_ap: false,
            unread_ap_pause: None,
            can_skip_current_chapter: false,
            current_quest_id: None,
            completed_quests: 0,
            skipped_quests: 0,
            total_quests,
            battle_runs: 0,
            message: "正在读取章节首通状态".into(),
        },
        config,
        serial,
        prior: None,
        awaiting_verification: false,
        attempt_id: None,
        counted_attempt: None,
        skip_team_verification: false,
        quest_team_overrides: BTreeMap::new(),
        confirmed_special_quests: Vec::new(),
        pause_on_special_quests: false,
        confirmed_special_titles: Vec::new(),
        pending_special_quest_id: None,
        pending_special_title: None,
        ignore_ledger: false,
        consecutive_not_zero_ap: 0,
        consecutive_not_zero_ap_spots: Vec::new(),
        retry_only_quest_ids: Vec::new(),
        retry_resume_snapshot: None,
        read_failure: None,
    }
}

pub(in crate::commands::automation::cn_chapter_clear) fn new_free_queue_saved(
    config: RunConfig,
    plans: Vec<ChapterClearPlan>,
    serial: Option<String>,
    claimed_ledger: &HashSet<u32>,
    ignore_ledger: bool,
) -> Result<Saved, String> {
    if plans.is_empty() {
        return Err("所选章节没有可清理的自由关卡".into());
    }
    let queued_chapter_ids: Vec<u32> = plans.iter().map(|p| p.chapter_id).collect();
    let first_chapter_id = plans[0].chapter_id;
    let first_chapter_name = plans[0].chapter_name.clone();
    let mut quests = Vec::new();
    for plan in plans {
        let cid = plan.chapter_id;
        let cname = plan.chapter_name;
        for q in plan.quests {
            let pre_skipped = !ignore_ledger && claimed_ledger.contains(&q.quest_id);
            quests.push(ChapterClearQuestProgress {
                catalog_ap: None,
                catalog_phases: None,
                special_reason: None,
                clear_dependencies: q.clear_dependencies,
                quest_id: q.quest_id,
                chapter_id: cid,
                chapter_name: cname.clone(),
                title: q.name,
                spot: q.spot,
                status: if pre_skipped {
                    ChapterClearQuestStatus::Skipped
                } else {
                    ChapterClearQuestStatus::Pending
                },
                completed_runs: 0,
                observed_remaining: pre_skipped.then_some(0),
                message: if pre_skipped {
                    "已领台账命中，跳过".into()
                } else {
                    "待读取首通进度".into()
                },
                skip_reason: pre_skipped.then_some(ChapterClearSkipReason::ClaimedLedger),
                special_quest: false,
                assigned_team_name: None,
            });
        }
    }
    if quests.is_empty() {
        return Err("所选章节没有可清理的自由关卡".into());
    }
    let mut workflow = ChapterClearWorkflow {
        ap_policy: Default::default(),
        waiting_ap: None,
        bond_rotation: None,
        allow_natural_ap: false,
        allow_apple_recovery: false,
            use_teapot: false,
        id: uuid::Uuid::new_v4().to_string(),
        dock_revision: 0,
        mode: ChapterClearMode::FreeQueue,
        chapter_id: first_chapter_id,
        chapter_name: first_chapter_name,
        project_id: config.project_id.clone(),
        stage: ChapterClearStage::Scanning,
        quests,
        chapters: Vec::new(),
        current_chapter_index: 0,
        queued_chapter_ids,
        story_chapter_count: None,
        paused_by_activity_end: false,
        ignore_ledger,
        awaiting_manual_confirmation: false,
        paused_in_battle: false,
        can_safe_retreat_zero_ap: false,
        can_force_enter_unread_ap: false,
        unread_ap_pause: None,
        can_skip_current_chapter: false,
        current_quest_id: None,
        completed_quests: 0,
        skipped_quests: 0,
        total_quests: 0,
        battle_runs: 0,
        message: "正在读取多章首通队列进度".into(),
    };
    refresh_counts(&mut workflow);
    Ok(Saved {
        suspended: None,
        start_from_quest_id: None,
        queued_story_quests: BTreeMap::new(),
        unconfirmed_story: Vec::new(),
        story_ap_balance: None,
        story_phase_ap: None,
        story_phase_apple_key: None,
        story_phase_apple_counts: Default::default(),
        legacy_story_phase_apples_used: None,
        ap_recovery_usage: Default::default(),
        bond_rotation: None,
        pending_bond_observations: Vec::new(),
        workflow,
        config,
        serial,
        prior: None,
        awaiting_verification: false,
        attempt_id: None,
        counted_attempt: None,
        skip_team_verification: false,
        quest_team_overrides: BTreeMap::new(),
        confirmed_special_quests: Vec::new(),
        pause_on_special_quests: false,
        confirmed_special_titles: Vec::new(),
        pending_special_quest_id: None,
        pending_special_title: None,
        ignore_ledger,
        consecutive_not_zero_ap: 0,
        consecutive_not_zero_ap_spots: Vec::new(),
        retry_only_quest_ids: Vec::new(),
        retry_resume_snapshot: None,
        read_failure: None,
    })
}

pub(in crate::commands::automation::cn_chapter_clear) fn new_story_list_saved(
    config: RunConfig,
    chapter_id: u32,
    chapter_name: String,
    serial: Option<String>,
) -> Saved {
    Saved {
        suspended: None,
        start_from_quest_id: None,
        queued_story_quests: BTreeMap::new(),
        unconfirmed_story: Vec::new(),
        story_ap_balance: None,
        story_phase_ap: None,
        story_phase_apple_key: None,
        story_phase_apple_counts: Default::default(),
        legacy_story_phase_apples_used: None,
        ap_recovery_usage: Default::default(),
        bond_rotation: None,
        pending_bond_observations: Vec::new(),
        workflow: ChapterClearWorkflow {
            ap_policy: Default::default(),
            waiting_ap: None,
            bond_rotation: None,
            allow_natural_ap: false,
            allow_apple_recovery: false,
            use_teapot: false,
            id: uuid::Uuid::new_v4().to_string(),
            dock_revision: 0,
            mode: ChapterClearMode::StoryList,
            chapter_id,
            chapter_name,
            project_id: config.project_id.clone(),
            stage: ChapterClearStage::Scanning,
            quests: Vec::new(),
            chapters: Vec::new(),
            current_chapter_index: 0,
            queued_chapter_ids: Vec::new(),
            story_chapter_count: None,
            paused_by_activity_end: false,
            ignore_ledger: false,
            awaiting_manual_confirmation: false,
            paused_in_battle: false,
            can_safe_retreat_zero_ap: false,
            can_force_enter_unread_ap: false,
            unread_ap_pause: None,
            can_skip_current_chapter: false,
            current_quest_id: None,
            completed_quests: 0,
            skipped_quests: 0,
            total_quests: 0,
            battle_runs: 0,
            message: "正在扫描当前画面的 0 AP 剧情关卡".into(),
        },
        config,
        serial,
        prior: None,
        awaiting_verification: false,
        attempt_id: None,
        counted_attempt: None,
        skip_team_verification: false,
        quest_team_overrides: BTreeMap::new(),
        confirmed_special_quests: Vec::new(),
        pause_on_special_quests: false,
        confirmed_special_titles: Vec::new(),
        pending_special_quest_id: None,
        pending_special_title: None,
        ignore_ledger: false,
        consecutive_not_zero_ap: 0,
        consecutive_not_zero_ap_spots: Vec::new(),
        retry_only_quest_ids: Vec::new(),
        retry_resume_snapshot: None,
        read_failure: None,
    }
}

pub(in crate::commands::automation::cn_chapter_clear) fn new_story_chapter_saved(
    config: RunConfig,
    plan: MainInterludePlan,
    start_from_quest_id: Option<u32>,
    serial: Option<String>,
    quest_team_overrides: BTreeMap<u32, String>,
    team_names: &BTreeMap<String, String>,
) -> Result<Saved, String> {
    new_story_queue(
        config,
        interlude_plan(plan)?,
        start_from_quest_id,
        serial,
        quest_team_overrides,
        team_names,
        None,
    )
}

fn interlude_plan(plan: MainInterludePlan) -> Result<ChapterClearPlan, String> {
    if plan.auto_route_mode == MainInterludeRouteMode::ListOnly {
        return Err(
            "该主线物语含多层地图或迷宫机关，不支持全自动跨地点寻路，请先在游戏内打开目标列表后使用「仅推当前列表」"
                .into(),
        );
    }
    if plan.quests.is_empty() {
        return Err("该主线物语清单为空，请刷新目录".into());
    }
    Ok(ChapterClearPlan {
        chapter_id: plan.chapter_id,
        chapter_name: plan.chapter_name,
        quests: plan.quests,
    })
}

impl Saved {
    pub(in crate::commands::automation::cn_chapter_clear) fn queue_story_chapters(
        &mut self,
        plans: Vec<MainInterludePlan>,
        team_names: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        let plans = plans.into_iter().map(interlude_plan).collect::<Result<Vec<_>, _>>()?;
        for plan in plans {
            let id = plan.chapter_id;
            let quests = story_quests(plan, 0, &self.quest_team_overrides, team_names, None);
            self.queued_story_quests.insert(id, quests);
            self.workflow.queued_chapter_ids.push(id);
        }
        if !self.workflow.queued_chapter_ids.is_empty() {
            self.workflow.story_chapter_count = Some(1 + self.workflow.queued_chapter_ids.len());
        }
        Ok(())
    }
}

pub(in crate::commands::automation::cn_chapter_clear) fn new_story_queue(
    config: RunConfig,
    plan: ChapterClearPlan,
    start_from_quest_id: Option<u32>,
    serial: Option<String>,
    quest_team_overrides: BTreeMap<u32, String>,
    team_names: &BTreeMap<String, String>,
    costs: Option<&BTreeMap<u32, Option<u32>>>,
) -> Result<Saved, String> {
    let start_idx = match start_from_quest_id {
        Some(target) => plan
            .quests
            .iter()
            .position(|q| q.quest_id == target)
            .ok_or(if costs.is_some() {
                "所选起始节次不在该章主线清单中"
            } else {
                "所选起始节次不在该主线物语清单中"
            })?,
        None => 0,
    };
    let mut workflow = ChapterClearWorkflow {
        ap_policy: Default::default(),
        waiting_ap: None,
        bond_rotation: None,
        allow_natural_ap: false,
        allow_apple_recovery: false,
            use_teapot: false,
        id: uuid::Uuid::new_v4().to_string(),
        dock_revision: 0,
        mode: ChapterClearMode::StoryChapter,
        chapter_id: plan.chapter_id,
        chapter_name: plan.chapter_name.clone(),
        project_id: config.project_id.clone(),
        stage: ChapterClearStage::Scanning,
        quests: story_quests(plan, start_idx, &quest_team_overrides, team_names, costs),
        chapters: Vec::new(),
        current_chapter_index: 0,
        queued_chapter_ids: Vec::new(),
        story_chapter_count: None,
        paused_by_activity_end: false,
        ignore_ledger: false,
        awaiting_manual_confirmation: false,
        paused_in_battle: false,
        can_safe_retreat_zero_ap: false,
        can_force_enter_unread_ap: false,
        unread_ap_pause: None,
        can_skip_current_chapter: false,
        current_quest_id: None,
        completed_quests: 0,
        skipped_quests: 0,
        total_quests: 0,
        battle_runs: 0,
        message: "正在自动寻路并核对主线物语进度".into(),
    };
    refresh_counts(&mut workflow);
    Ok(Saved {
        suspended: None,
        start_from_quest_id,
        queued_story_quests: BTreeMap::new(),
        unconfirmed_story: Vec::new(),
        story_ap_balance: None,
        story_phase_ap: None,
        story_phase_apple_key: None,
        story_phase_apple_counts: Default::default(),
        legacy_story_phase_apples_used: None,
        ap_recovery_usage: Default::default(),
        bond_rotation: None,
        pending_bond_observations: Vec::new(),
        workflow,
        config,
        serial,
        prior: None,
        awaiting_verification: false,
        attempt_id: None,
        counted_attempt: None,
        skip_team_verification: false,
        quest_team_overrides,
        confirmed_special_quests: Vec::new(),
        pause_on_special_quests: false,
        confirmed_special_titles: Vec::new(),
        pending_special_quest_id: None,
        pending_special_title: None,
        ignore_ledger: false,
        consecutive_not_zero_ap: 0,
        consecutive_not_zero_ap_spots: Vec::new(),
        retry_only_quest_ids: Vec::new(),
        retry_resume_snapshot: None,
        read_failure: None,
    })
}

fn story_quests(
    plan: ChapterClearPlan,
    start_idx: usize,
    quest_team_overrides: &BTreeMap<u32, String>,
    team_names: &BTreeMap<String, String>,
    costs: Option<&BTreeMap<u32, Option<u32>>>,
) -> Vec<ChapterClearQuestProgress> {
    let chapter_id = plan.chapter_id;
    let chapter_name = plan.chapter_name;
    plan.quests
        .into_iter()
        .enumerate()
        .map(|(i, q)| {
            let skipped = i < start_idx;
            let special = is_special_story_quest_entry(&q);
            let assigned_team_name = quest_team_overrides.get(&q.quest_id).map(|pid| {
                if pid == SPECIAL_QUEST_PAUSE_TOKEN {
                    "到本关暂停选队".into()
                } else {
                    team_names.get(pid).cloned().unwrap_or_else(|| pid.clone())
                }
            });
            ChapterClearQuestProgress {
                catalog_ap: costs.and_then(|m| m.get(&q.quest_id).copied().flatten()),
                catalog_phases: q.phase_count,
                special_reason: (costs.is_some() && special).then(|| {
                    let mut reasons = q
                        .battle_intel
                        .as_ref()
                        .map(|i| i.special_reasons.clone())
                        .unwrap_or_default();
                    if q.no_continue {
                        reasons.push("禁续关".into());
                    }
                    if let Some(lv) = q.recommend_lv.filter(|lv| *lv >= 90) {
                        reasons.push(format!("推荐等级 {lv}"));
                    }
                    if reasons.is_empty() {
                        reasons.push("关卡名称含高难战关键词".into());
                    }
                    reasons.join("、")
                }),
                clear_dependencies: q.clear_dependencies,
                quest_id: q.quest_id,
                chapter_id,
                chapter_name: chapter_name.clone(),
                title: q.name,
                spot: if q.spot.trim().is_empty() || q.spot.trim() == "0" {
                    "章节入口".into()
                } else {
                    q.spot
                },
                status: if skipped {
                    ChapterClearQuestStatus::Skipped
                } else {
                    ChapterClearQuestStatus::Pending
                },
                completed_runs: 0,
                observed_remaining: if skipped { Some(0) } else { q.phase_count },
                message: if skipped {
                    "已按所选起始节次跳过".into()
                } else {
                    "待自动寻路核对".into()
                },
                skip_reason: skipped.then_some(ChapterClearSkipReason::UserStart),
                special_quest: special,
                assigned_team_name,
            }
        })
        .collect()
}
