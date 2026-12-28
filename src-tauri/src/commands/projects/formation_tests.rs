use super::*;
use serde_json::{json, Value};
use std::panic::{catch_unwind, AssertUnwindSafe};

const NORMAL: &str = "projects/p/battle_scenes.json";
const GRAND: &str = "projects/p/advanced_battle_scenes.json";
const TEAM: &str = "projects.json";

fn write(root: &Path, path: &str, value: Value) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
}

fn read(root: &Path, path: &str) -> Value {
    serde_json::from_slice(&fs::read(root.join(path)).unwrap()).unwrap()
}

/// The support is a borrowed copy of the servant in the first seat.
fn stored() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, TEAM, json!([
        {"id": "other", "name": "别的队", "slots": []},
        {"id": "p", "name": "队", "supportServantId": 7, "slots": [
            {"id": "slot-0", "type": "servant", "servantId": 7, "craftEssenceId": 11,
                "ownedGrandMode": true, "ownedCraftEssenceMlb": true},
            {"id": "slot-1", "type": "servant", "servantId": 8},
            {"id": "slot-2", "type": "support", "craftEssenceIds": [21, 22], "craftEssenceMultiSelect": true},
        ], "grandCardStrategy": {"customRules": [{"id": "r", "name": "", "slots": [
            {"memberId": "slot-2", "slotIndex": 2, "servantId": 7, "isSupport": true}]}]}},
    ]));
    write(root, NORMAL, json!([{"id": "s", "turns": [{"id": "t", "attackPriority": [
        {"id": "1", "card": "servant_1_np", "servantId": 7},
        {"id": "2", "card": "servant_3_np", "servantId": 7, "isSupport": true}]}]}]));
    write(root, GRAND, json!([{"id": "g", "mainOutput": {"servant": "servant_3", "memberId": "slot-2"},
        "rules": []}]));
    dir
}

fn save(root: &Path, change: &FormationChange) -> Result<Project, String> {
    change_in_root(root, "p", change, |path, bytes| {
        crate::storage::write_bytes_atomic(path, bytes, "测试")
    })
}

fn support_to_front() -> FormationChange {
    serde_json::from_value(json!({"type": "move", "slotId": "slot-2", "overSlotId": "slot-0"}))
        .unwrap()
}

fn everything(root: &Path) -> Vec<Option<Vec<u8>>> {
    [TEAM, NORMAL, GRAND, "formation_undo.json"]
        .iter()
        .map(|path| fs::read(root.join(path)).ok())
        .collect()
}

#[test]
fn moving_a_member_saves_the_team_and_both_command_files_together() {
    let dir = stored();
    let root = dir.path();
    let saved = save(root, &support_to_front()).unwrap();
    let ids: Vec<_> = saved.slots.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["slot-2", "slot-0", "slot-1"]);
    // What belongs to a seat travels with it.
    assert!(saved.slots[1].owned_grand_mode);
    assert_eq!(saved.slots[1].owned_craft_essence_mlb, Some(true));
    assert_eq!(saved.slots[0].craft_essence_ids, [21, 22]);
    let rule = &saved.grand_card_strategy.custom_rules[0].slots[0];
    assert_eq!((rule.slot_index, rule.member_id.as_deref()), (Some(0), Some("slot-2")));

    let cards = &read(root, NORMAL)[0]["turns"][0]["attackPriority"];
    assert_eq!((&cards[0]["card"], &cards[0]["memberId"]), (&json!("servant_2_np"), &json!("slot-0")));
    assert_eq!((&cards[1]["card"], &cards[1]["memberId"]), (&json!("servant_1_np"), &json!("slot-2")));
    assert_eq!(read(root, GRAND)[0]["mainOutput"]["servant"], "servant_1");
    assert_eq!(json!(read_projects_from_path(&root.join(TEAM)).unwrap()[1]), json!(saved));
    assert_eq!(read(root, TEAM)[0]["id"], "other");
    assert!(everything(root)[3].is_none());

    // And back again, from what is on disk.
    save(root, &serde_json::from_value(
        json!({"type": "move", "slotId": "slot-2", "overSlotId": "slot-1"})).unwrap()).unwrap();
    let cards = &read(root, NORMAL)[0]["turns"][0]["attackPriority"];
    assert_eq!((&cards[0]["card"], &cards[1]["card"]), (&json!("servant_1_np"), &json!("servant_3_np")));
}

#[test]
fn a_failed_write_leaves_every_file_as_it_was() {
    for failing in 0..3 {
        let dir = stored();
        let before = everything(dir.path());
        let mut count = 0;
        let error = change_in_root(dir.path(), "p", &support_to_front(), |path, bytes| {
            count += 1;
            if count > failing {
                return Err("磁盘已满".into());
            }
            crate::storage::write_bytes_atomic(path, bytes, "测试")
        })
        .unwrap_err();
        assert_eq!(error, "磁盘已满");
        assert_eq!(everything(dir.path()), before, "第 {failing} 个文件之后");
        // Nothing is left behind that would refuse the next try.
        save(dir.path(), &support_to_front()).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn a_folder_that_refuses_changes_fails_the_save_but_not_every_team() {
    use std::os::unix::fs::PermissionsExt;
    let dir = stored();
    let root = dir.path();
    let before = everything(root);
    let commands = root.join("projects/p");
    fs::set_permissions(&commands, fs::Permissions::from_mode(0o555)).unwrap();
    let result = save(root, &support_to_front());
    let locked = ProjectStoreLock::new(root.into(), Default::default()).lock().map(|_| ());
    fs::set_permissions(&commands, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(result.is_err());
    assert_eq!(locked, Ok(()));
    assert_eq!(everything(root), before);
}

#[test]
fn an_app_closed_halfway_reopens_with_the_old_team_and_its_commands() {
    for written in 0..=3 {
        let dir = stored();
        let root = dir.path();
        let before = everything(root);
        let mut count = 0;
        let crash = catch_unwind(AssertUnwindSafe(|| {
            change_in_root(root, "p", &support_to_front(), |path, bytes| {
                if count == written {
                    panic!("closed");
                }
                count += 1;
                crate::storage::write_bytes_atomic(path, bytes, "测试")?;
                if count == 3 && written == 3 {
                    panic!("closed after the last file");
                }
                Ok(())
            })
        }));
        assert!(crash.is_err());
        assert!(everything(root)[3].is_some());
        let store = ProjectStoreLock::new(root.into(), Default::default());
        assert_eq!(everything(root), before, "写完 {written} 个文件时关闭");
        drop(store.lock().unwrap());
    }
}

#[test]
fn a_file_the_change_created_is_removed_again() {
    let dir = stored();
    let root = dir.path();
    fs::rename(root.join(NORMAL), root.join("projects/p/turns.json")).unwrap();
    let before = everything(root);
    change_in_root(root, "p", &support_to_front(), |path, bytes| {
        if path.ends_with(TEAM) {
            return Err("磁盘已满".into());
        }
        crate::storage::write_bytes_atomic(path, bytes, "测试")
    })
    .unwrap_err();
    assert_eq!(everything(root), before);
    assert!(root.join("projects/p/turns.json").exists());

    // The old file name is retired together with a successful save.
    save(root, &support_to_front()).unwrap();
    assert!(!root.join("projects/p/turns.json").exists());
    assert_eq!(read(root, NORMAL)[0]["turns"][0]["attackPriority"][1]["card"], "servant_1_np");
}

#[test]
fn a_record_that_cannot_be_put_back_blocks_until_it_can() {
    let dir = stored();
    let root = dir.path();
    let good = everything(root);
    write(root, "formation_undo.json", json!([
        {"path": ["projects.json"], "contents": String::from_utf8(good[0].clone().unwrap()).unwrap()}]));
    fs::remove_file(root.join(TEAM)).unwrap();
    fs::create_dir(root.join(TEAM)).unwrap();
    let store = ProjectStoreLock::new(root.into(), Default::default());
    assert!(store.lock().err().unwrap().contains("恢复原编队失败"));
    fs::remove_dir(root.join(TEAM)).unwrap();
    drop(store.lock().unwrap());
    assert_eq!(everything(root), good);
}

#[test]
fn a_damaged_record_is_set_aside_instead_of_locking_the_teams() {
    let dir = stored();
    let before = everything(dir.path());
    fs::write(dir.path().join("formation_undo.json"), "{").unwrap();
    let store = ProjectStoreLock::new(dir.path().into(), Default::default());
    drop(store.lock().unwrap());
    assert_eq!(everything(dir.path()), before);
    assert!(dir.path().join("formation_undo.damaged.json").exists());
}

#[test]
fn a_new_servant_takes_over_the_seat_and_its_commands_but_not_the_old_ones_equipment() {
    let dir = stored();
    let saved = save(dir.path(), &serde_json::from_value(json!({
        "type": "servant", "slotId": "slot-0", "servantId": 9, "servantVariantKey": "9:1"
    })).unwrap()).unwrap();
    let seat = &saved.slots[0];
    assert_eq!((seat.servant_id, seat.servant_variant_key.as_deref()), (Some(9), Some("9:1")));
    assert!(!seat.owned_grand_mode);
    assert_eq!(seat.craft_essence_id, Some(11));
    let cards = &read(dir.path(), NORMAL)[0]["turns"][0]["attackPriority"];
    assert_eq!(cards[0]["servantId"], 9);
    assert_eq!((&cards[1]["servantId"], &cards[1]["memberId"]), (&json!(7), &json!("slot-2")));
}

#[test]
fn essence_choices_touch_only_their_seat_and_no_command_file() {
    let dir = stored();
    let root = dir.path();
    let commands = everything(root)[1..].to_vec();
    let change = |value: Value| save(root, &serde_json::from_value(value).unwrap()).unwrap();
    let saved = change(json!({"type": "craftEssences", "slotId": "slot-2",
        "craftEssenceIds": [31, 32, 33], "mlbRequired": false}));
    let seat = &saved.slots[2];
    assert_eq!((seat.craft_essence_id, seat.craft_essence_multi_select), (Some(31), true));
    assert_eq!(seat.craft_essence_ids, [31, 32, 33]);
    assert!(!seat.craft_essence_mlb_required);
    let saved = change(json!({"type": "mlbRequired", "slotId": "slot-2", "required": true}));
    assert_eq!(saved.slots[2].craft_essence_ids, [31, 32, 33]);
    assert!(saved.slots[2].craft_essence_mlb_required);
    let saved = change(json!({"type": "craftEssences", "slotId": "slot-0", "craftEssenceIds": []}));
    assert_eq!((saved.slots[0].craft_essence_id, saved.slots[0].owned_craft_essence_mlb), (None, None));
    assert_eq!(everything(root)[1..], commands);
}

#[test]
fn saving_another_setting_from_an_older_copy_keeps_the_current_seats() {
    let dir = stored();
    let older = read_projects_from_path(&dir.path().join(TEAM)).unwrap().remove(1);
    let current = save(dir.path(), &serde_json::from_value(json!({
        "type": "servant", "slotId": "slot-1", "servantId": 9})).unwrap()).unwrap();
    let mut renamed = older;
    renamed.name = "改名".into();
    let saved = merge_project_edit(&current, renamed);
    assert_eq!(saved.name, "改名");
    assert_eq!(json!(saved.slots), json!(current.slots));
}

#[test]
fn a_seat_or_team_that_is_gone_changes_nothing() {
    let dir = stored();
    let before = everything(dir.path());
    for change in [
        json!({"type": "move", "slotId": "slot-9", "overSlotId": "slot-0"}),
        json!({"type": "servant", "slotId": "slot-2", "servantId": 3}),
    ] {
        assert!(save(dir.path(), &serde_json::from_value(change).unwrap()).is_err());
    }
    assert!(change_in_root(dir.path(), "gone", &support_to_front(), |_, _| Ok(())).is_err());
    assert_eq!(everything(dir.path()), before);
}
