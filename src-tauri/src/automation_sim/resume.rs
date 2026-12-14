use super::*;

async fn paused() -> (SimWorld, tempfile::TempDir) {
    let disk = tempfile::tempdir().unwrap();
    let journal = disk.path().join("chapter-clear-attempt.json");
    let queue = disk.path().join("chapter-clear-workflow.json");
    let mut world = SimWorld::new(FaultInjector::one(1, Fault::DropTwice));
    world.store = CheckpointStore::File(journal.clone());
    world.execute().await;
    assert_eq!(world.saved.workflow.stage, ChapterClearStage::Paused);
    assert!(world.saved.workflow.paused_in_battle);
    assert!(!world.saved.awaiting_verification);
    assert_eq!(world.saved.workflow.battle_runs, 0);
    assert_eq!(world.rig.lock_or_recover().game.actions, [1, 1, 1, 2]);
    let data: serde_json::Value = read_json_or_default(&journal, "journal").unwrap();
    assert_eq!(data["phase"], "sealed", "{data}");
    assert_eq!(data["next"], 3);
    assert_eq!(data["baselines"].as_array().unwrap().len(), 4);
    write_json_atomic(&queue, &world.saved, "queue").unwrap();
    world.saved = read_json_or_default::<Option<Saved>>(&queue, "queue")
        .unwrap()
        .unwrap();
    world.store = CheckpointStore::File(journal);
    assert!(world.pending.is_none());
    (world, disk)
}

async fn reload_and_continue(world: &mut SimWorld) {
    prepare_auto_resume(&mut world.saved).unwrap();
    world.execute().await;
    world.assert_idle();
}

async fn assert_no_input(world: &mut SimWorld, may_probe_worker: bool) {
    let touches = world.rig.lock_or_recover().oracle.touches;
    let workers = world.workers;
    reload_and_continue(world).await;
    assert_eq!(world.saved.workflow.stage, ChapterClearStage::Paused);
    assert_eq!(world.saved.workflow.battle_runs, 0);
    let rig = world.rig.lock_or_recover();
    assert_eq!(rig.oracle.touches, touches, "unsafe takeover");
    assert_eq!(rig.oracle.entered, 1);
    assert!(rig.oracle.claimed.is_empty());
    assert_eq!(rig.oracle.presses[0], [1, 1, 1, 2]);
    if !may_probe_worker {
        assert_eq!(world.workers, workers, "unauthorized worker");
    }
}

#[tokio::test]
async fn chaos_resume_fourth_skill_after_durable_reload_never_replays_first_three() {
    let (mut world, _disk) = paused().await;
    let attempt = world.saved.attempt_id.clone().unwrap();
    reload_and_continue(&mut world).await;
    world.assert_complete();
    let rig = world.rig.lock_or_recover();
    assert_eq!(rig.oracle.presses[0], [1, 1, 1, 3]);
    assert_eq!(rig.oracle.accepted[0], [1, 1, 1, 1]);
    assert_eq!(rig.game.winners.get(&attempt), Some(&rig.oracle.route[0]));
    assert_eq!(rig.oracle.receipts.len(), PHASES);
    assert_eq!(rig.oracle.entered, PHASES);
    assert_eq!(world.workers, PHASES + 1);
    eprintln!(
        "resume: skill presses {:?}, accepted {:?}, entries={}, unique receipts={}",
        rig.oracle.presses[0],
        rig.oracle.accepted[0],
        rig.oracle.entered,
        rig.oracle.receipts.len()
    );
}

#[tokio::test]
async fn chaos_resume_unknown_switched_quest_or_changed_hud_no_takeover() {
    for change in 0..5 {
        let (mut world, _disk) = paused().await;
        {
            let mut rig = world.rig.lock_or_recover();
            match change {
                0 => rig.game.hud_visible = false,
                1 => {
                    let other = 93030603;
                    rig.game.active = Some(other);
                    rig.oracle.external_quest = Some(other);
                }
                2 => rig.game.turn = 2,
                3 => rig.game.page = Page::Attack,
                _ => rig.game.turn = 0,
            }
        }
        assert_no_input(&mut world, false).await;
    }
}

#[tokio::test]
async fn chaos_resume_mismatched_owner_or_intervening_lease_rejected() {
    for change in 0..6 {
        let (mut world, _disk) = paused().await;
        match change {
            0 => world.selection_revision += 2,
            1 => drop(
                world
                    .coordinator
                    .reserve(DeviceOperation::NavigateMenus)
                    .unwrap(),
            ),
            2 => world.saved.attempt_id = Some(uuid::Uuid::new_v4().to_string()),
            3 => world.saved.workflow.id = uuid::Uuid::new_v4().to_string(),
            4 => world.saved.serial = Some("other-device".into()),
            _ => world.saved.prior.as_mut().unwrap().ap = Some(20),
        }
        assert_no_input(&mut world, false).await;
    }
}

#[tokio::test]
async fn chaos_resume_legacy_missing_corrupt_or_in_flight_journals_never_authorize() {
    for change in 0..7 {
        let (mut world, disk) = paused().await;
        let path = disk.path().join("chapter-clear-attempt.json");
        let mut data: serde_json::Value = read_json_or_default(&path, "journal").unwrap();
        match change {
            0 => data = serde_json::json!({}),
            1 => data["phase"] = "inFlight".into(),
            2 => data["process"] = "another-instance".into(),
            3 => data["next"] = serde_json::Value::Null,
            4 => data["baselines"] = serde_json::json!([142.0]),
            5 => data["identity"]["quest"] = 93030602.into(),
            _ => data = serde_json::json!({"version":"bad"}),
        }
        write_json_atomic(&path, &data, "journal").unwrap();
        assert_no_input(&mut world, false).await;
    }
}

#[tokio::test]
async fn chaos_resume_rechecks_plan_slots_dialog_and_fresh_frame_before_first_input() {
    for change in 0..6 {
        let (mut world, _disk) = paused().await;
        match change {
            0 => world.scenes[0].turns[0].preparation_actions.swap(0, 1),
            1 => world.rig.lock_or_recover().game.used[1] = None,
            2 => {
                let mut rig = world.rig.lock_or_recover();
                rig.game.used[3] = Some(rig.clock.now());
            }
            3 => world.rig.lock_or_recover().game.dialog = true,
            4 => world.rig.lock_or_recover().game.replace_on_frame = true,
            _ => world.saved.config.servant_selections[1].servant_id = 303,
        }
        assert_no_input(&mut world, true).await;
    }
}

#[tokio::test]
async fn chaos_resume_targeted_servant_skill_drop_twice_seals_checkpoint() {
    // Regression: a targeted servant skill (e.g. Koyanskaya S1 targeting a teammate)
    // whose two taps both drop without opening the target picker MUST still seal
    // the attempt checkpoint instead of stranding the user in UNPROVEN.
    let disk = tempfile::tempdir().unwrap();
    let journal = disk.path().join("chapter-clear-attempt.json");
    let mut world = SimWorld::new(FaultInjector::one(1, Fault::DropTwice));
    if let crate::Action::Servant { target, .. } =
        &mut world.scenes[0].turns[0].preparation_actions[3]
    {
        *target = Some("servant_2".into());
    }
    world.store = CheckpointStore::File(journal.clone());
    world.execute().await;
    assert_eq!(world.saved.workflow.stage, ChapterClearStage::Paused);
    assert!(world.saved.workflow.paused_in_battle);
    assert!(
        world.saved.workflow.message.contains("战斗局内"),
        "expected in-battle guidance, got: {}",
        world.saved.workflow.message
    );
    assert!(
        world.saved.workflow.message.contains("技能"),
        "expected preserved skill failure reason, got: {}",
        world.saved.workflow.message
    );
    let data: serde_json::Value = read_json_or_default(&journal, "journal").unwrap();
    assert_eq!(data["phase"], "sealed", "{data}");
    assert_eq!(data["next"], 3);
    assert_eq!(data["baselines"].as_array().unwrap().len(), 4);
    assert!(
        crate::runner::checkpoint::UNPROVEN.contains("撤退回地图"),
        "UNPROVEN must direct users to finish or retreat to map: {}",
        crate::runner::checkpoint::UNPROVEN
    );
}

#[tokio::test]
async fn chaos_resume_selection_dialog_drop_twice_seals_and_blocks_popup_or_cooldown_drift() {
    let disk = tempfile::tempdir().unwrap();
    let journal = disk.path().join("chapter-clear-attempt.json");
    let mut world = SimWorld::new(FaultInjector::one(1, Fault::DropTwice));
    if let crate::Action::Servant {
        skill_selection, ..
    } = &mut world.scenes[0].turns[0].preparation_actions[3]
    {
        *skill_selection = Some(crate::SkillSelection {
            selection_type: "SelectAddInfo".into(),
            index: 0,
            option_count: Some(2),
            label: None,
        });
    }
    world.store = CheckpointStore::File(journal.clone());
    world.execute().await;
    assert_eq!(world.saved.workflow.stage, ChapterClearStage::Paused);
    assert!(world.saved.workflow.paused_in_battle);
    let data: serde_json::Value = read_json_or_default(&journal, "journal").unwrap();
    assert_eq!(data["phase"], "sealed", "{data}");
    assert_eq!(data["next"], 3);

    // If a confirmation/danger dialog appears OR the skill transitions to cooldown
    // before resume re-verification completes, resume MUST send zero input.
    for drift in ["dialog", "late_cooldown"] {
        let mut drifted = SimWorld::new(FaultInjector::one(1, Fault::DropTwice));
        if let crate::Action::Servant {
            skill_selection, ..
        } = &mut drifted.scenes[0].turns[0].preparation_actions[3]
        {
            *skill_selection = Some(crate::SkillSelection {
                selection_type: "SelectAddInfo".into(),
                index: 0,
                option_count: Some(2),
                label: None,
            });
        }
        let sub_dir = tempfile::tempdir().unwrap();
        drifted.store = CheckpointStore::File(sub_dir.path().join("attempt.json"));
        drifted.execute().await;
        {
            let mut rig = drifted.rig.lock_or_recover();
            if drift == "dialog" {
                rig.game.dialog = true;
            } else {
                rig.game.used[3] = Some(rig.clock.now());
            }
        }
        assert_no_input(&mut drifted, true).await;
    }
}

#[tokio::test]
async fn chaos_resume_targeted_skill_does_not_seal_when_popup_appears_after_timeout() {
    // Regression: the 4th skill (TargetPicker) actually drops twice ([1, 1, 1, 2]),
    // then a late popup appears right when `record_skill_miss` captures its evidence
    // frame. `BattleFrame::proves` MUST refuse to seal (`phase == "inFlight"`), and
    // a subsequent resume MUST send zero input.
    let disk = tempfile::tempdir().unwrap();
    let journal = disk.path().join("chapter-clear-attempt.json");
    let mut world = SimWorld::new(FaultInjector::one(1, Fault::DropTwice));
    if let crate::Action::Servant { target, .. } =
        &mut world.scenes[0].turns[0].preparation_actions[3]
    {
        *target = Some("servant_2".into());
    }
    world.rig.lock_or_recover().game.popup_on_miss_frame = true;
    world.store = CheckpointStore::File(journal.clone());
    world.execute().await;
    assert_eq!(world.saved.workflow.stage, ChapterClearStage::Paused);
    assert_eq!(
        world.rig.lock_or_recover().oracle.presses[0],
        [1, 1, 1, 2],
        "targeted 4th skill must actually be attempted twice before miss capture"
    );
    let data: serde_json::Value = read_json_or_default(&journal, "journal").unwrap();
    assert_eq!(
        data["phase"], "inFlight",
        "late popup during miss capture must leave checkpoint unsealed: {data}"
    );
    let touches_before = world.rig.lock_or_recover().oracle.touches;
    reload_and_continue(&mut world).await;
    assert_eq!(world.saved.workflow.stage, ChapterClearStage::Paused);
    assert_eq!(
        world.rig.lock_or_recover().oracle.touches,
        touches_before,
        "unsealed popup checkpoint must never tap"
    );
}
