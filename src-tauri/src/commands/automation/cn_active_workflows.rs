//! Dock visibility is profile-local. Never remove or alter the underlying workflow journals.
use super::cn_battle_maintenance::{BattleMaintenanceSummary, MaintenancePhase};
use super::cn_bond_workflow::{BondPhase, BondWorkflow};
use super::cn_chapter_clear::{ChapterClearStage, ChapterClearWorkflow};
use super::cn_ember_workflow::{EmberStage, EmberWorkflow};
use crate::scheduler::{SchedulerDockSummary, SchedulerPhase};
use crate::storage::{read_json_or_default, write_json_atomic};
use crate::sync_util::MutexExt;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::Manager;

const FILE: &str = "workflow-dock-dismissals.json";
const LABEL: &str = "工作流收起记录";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum WorkflowDockKind {
    Ember,
    Bond,
    Maintenance,
    ChapterClear,
    Scheduler,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DismissWorkflowDockItem {
    kind: WorkflowDockKind,
    token: String,
}

type Tokens = BTreeMap<WorkflowDockKind, String>;

#[cfg_attr(test, derive(Clone, Deserialize))]
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CnActiveWorkflows {
    pub ember: Option<EmberWorkflow>,
    pub bond: Option<BondWorkflow>,
    pub maintenance: Option<BattleMaintenanceSummary>,
    pub chapter_clear: Option<ChapterClearWorkflow>,
    pub scheduler: Option<SchedulerDockSummary>,
}

impl CnActiveWorkflows {
    fn load(app: &crate::ProfileApp) -> Result<Self, String> {
        Ok(Self {
            ember: super::cn_ember_workflow::get_cn_ember_workflow(app.clone())?,
            bond: super::cn_bond_workflow::get_cn_bond_workflow(app.clone())?,
            maintenance: super::cn_battle_maintenance::get_cn_battle_maintenance(app.clone())?,
            chapter_clear: super::cn_chapter_clear::get_cn_chapter_clear_workflow(app.clone())?,
            scheduler: crate::scheduler::dock_summary(app)?,
        })
    }

    // A matching ID alone is never sufficient. Re-evaluate safety for every read,
    // including when a dedicated page reopens a previously completed journal.
    fn dismissible(&self, boot: bool) -> Tokens {
        use WorkflowDockKind::*;
        let mut tokens = Tokens::new();
        if let Some(w) = &self.ember {
            // The ember module keeps its fields private. Read the same identity
            // the dock sees on the wire and leave unknown states visible.
            #[derive(Deserialize)]
            struct EmberCard {
                id: String,
                stage: EmberStage,
            }
            if let Ok(card) = serde_json::to_value(w).and_then(serde_json::from_value::<EmberCard>)
            {
                if matches!(
                    card.stage,
                    EmberStage::Completed | EmberStage::Stopped | EmberStage::Failed
                ) || (!boot
                    && matches!(
                        card.stage,
                        EmberStage::Interrupted | EmberStage::AwaitingResources
                    ))
                {
                    tokens.insert(Ember, card.id);
                }
            }
        }
        if let Some(w) = &self.bond {
            if matches!(w.phase, BondPhase::Finished | BondPhase::Cancelled) {
                tokens.insert(Bond, w.id.clone());
            }
        }
        if let Some(w) = &self.maintenance {
            if !w.can_retry
                && !w.needs_verification
                && matches!(
                    w.phase,
                    MaintenancePhase::Finished | MaintenancePhase::Cancelled
                )
            {
                tokens.insert(Maintenance, w.id.clone());
            }
        }
        if let Some(w) = &self.chapter_clear {
            if matches!(
                w.stage,
                ChapterClearStage::Completed | ChapterClearStage::Stopped
            ) && w.bond_rotation.as_ref().is_none_or(|r| {
                serde_json::to_value(r).is_ok_and(|v| v["needsVerification"] == false)
            }) {
                tokens.insert(ChapterClear, w.dock_token());
            }
        }
        if let Some(w) = &self.scheduler {
            if !boot
                && matches!(
                    w.phase,
                    SchedulerPhase::Paused | SchedulerPhase::CircuitBroken
                )
            {
                tokens.insert(Scheduler, w.dock_token.clone());
            }
        }
        tokens
    }

    fn filtered(mut self, eligible: Tokens, dismissed: &Tokens) -> Self {
        for (kind, token) in eligible {
            if dismissed.get(&kind) == Some(&token) {
                match kind {
                    WorkflowDockKind::Ember => self.ember = None,
                    WorkflowDockKind::Bond => self.bond = None,
                    WorkflowDockKind::Maintenance => self.maintenance = None,
                    WorkflowDockKind::ChapterClear => self.chapter_clear = None,
                    WorkflowDockKind::Scheduler => self.scheduler = None,
                }
            }
        }
        self
    }
}

// This path must never call a runtime getter. Loading a recoverable journal
// before the app is ready would make profile shutdown treat it as a live run.
fn read_history(root: &Path) -> Tokens {
    #[derive(Deserialize)]
    struct MaintenanceJournal {
        summary: BattleMaintenanceSummary,
    }

    fn record<T: serde::de::DeserializeOwned>(path: PathBuf) -> Option<T> {
        read_json_or_default::<Option<T>>(&path, "工作流历史").unwrap_or_else(|error| {
            eprintln!("[workflow-dock] {error}");
            None
        })
    }

    CnActiveWorkflows {
        ember: record(root.join("ember-workflow.json")),
        bond: record(root.join("workflows/bond.json")),
        maintenance: record::<MaintenanceJournal>(root.join("workflows/battle-maintenance.json"))
            .map(|saved| saved.summary),
        chapter_clear: super::cn_chapter_clear::read_dock_history(root).unwrap_or_else(|error| {
            eprintln!("[workflow-dock] {error}");
            None
        }),
        scheduler: None,
    }
    .dismissible(true)
}

#[derive(Default)]
struct ProfileDockState {
    seeded: bool,
    pending_history: bool,
    dismissed: Tokens,
}

impl ProfileDockState {
    fn seed(&mut self, root: &Path) {
        if self.seeded {
            return;
        }
        // Fix the cutoff even if a journal is missing or unreadable. A later
        // completion belongs to this session. Defer writes to a filtered read.
        let history = read_history(root);
        self.seeded = true;
        match read_json_or_default::<Tokens>(&root.join(FILE), LABEL) {
            Ok(mut saved) => {
                self.pending_history = history.iter().any(|(k, v)| saved.get(k) != Some(v));
                saved.extend(history);
                self.dismissed = saved;
            }
            Err(error) => {
                eprintln!("[workflow-dock] {error}");
                self.dismissed = history;
            }
        }
    }

    fn apply(
        &mut self,
        root: &Path,
        live: CnActiveWorkflows,
        items: &[DismissWorkflowDockItem],
    ) -> Result<CnActiveWorkflows, String> {
        if items.is_empty() && self.dismissed.is_empty() {
            return Ok(live);
        }
        let eligible = live.dismissible(false);
        let mut next = self.dismissed.clone();
        for item in items {
            if eligible.get(&item.kind) == Some(&item.token) {
                next.insert(item.kind, item.token.clone());
            }
        }
        let file = root.join(FILE);
        if next != self.dismissed {
            // A damaged preferences file must never be overwritten. Merge any
            // pending history into the same atomic write as the first click.
            read_json_or_default::<Tokens>(&file, LABEL)?;
            write_json_atomic(&file, &next, LABEL)?;
            self.dismissed = next;
        } else if self.pending_history {
            if let Err(error) = write_json_atomic(&file, &self.dismissed, LABEL) {
                eprintln!("[workflow-dock] {error}");
            }
        }
        self.pending_history = false;
        Ok(live.filtered(eligible, &self.dismissed))
    }
}

#[derive(Default)]
pub(crate) struct WorkflowDockDismissalStore(Mutex<HashMap<PathBuf, Arc<Mutex<ProfileDockState>>>>);

impl WorkflowDockDismissalStore {
    fn profile(&self, root: &Path) -> Arc<Mutex<ProfileDockState>> {
        self.0
            .lock_or_recover()
            .entry(root.to_owned())
            .or_default()
            .clone()
    }

    pub(crate) fn seed_workflow_dock(&self, root: &Path) -> tauri::async_runtime::JoinHandle<()> {
        let profile = self.profile(root);
        let root = root.to_owned();
        tauri::async_runtime::spawn_blocking(move || profile.lock_or_recover().seed(&root))
    }

    pub(super) fn snapshot(
        &self,
        root: &Path,
        load: impl FnOnce() -> Result<CnActiveWorkflows, String>,
        items: &[DismissWorkflowDockItem],
        include_dismissed: bool,
    ) -> Result<CnActiveWorkflows, String> {
        let profile = self.profile(root);
        let mut state = profile.lock_or_recover();
        state.seed(root);
        let live = load()?;
        if include_dismissed {
            return Ok(live);
        }
        state.apply(root, live, items)
    }
}

async fn snapshot(
    app: crate::ProfileApp,
    items: Option<Vec<DismissWorkflowDockItem>>,
    include_dismissed: bool,
) -> Result<CnActiveWorkflows, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let updated = app
            .global()
            .state::<WorkflowDockDismissalStore>()
            .snapshot(
                app.data_root(),
                || CnActiveWorkflows::load(&app),
                items.as_deref().unwrap_or_default(),
                include_dismissed,
            )?;
        if items.is_some() {
            let _ = app.emit("cn-workflow-dock-updated", ());
        }
        Ok(updated)
    })
    .await
    .map_err(|error| format!("工作流卡片任务失败：{error}"))?
}

#[tauri::command]
pub(crate) async fn get_cn_active_workflows(
    app: crate::ProfileApp,
    include_dismissed: Option<bool>,
) -> Result<CnActiveWorkflows, String> {
    snapshot(app, None, include_dismissed.unwrap_or(false)).await
}

#[tauri::command]
pub(crate) async fn dismiss_cn_workflow_dock_items(
    app: crate::ProfileApp,
    items: Vec<DismissWorkflowDockItem>,
) -> Result<CnActiveWorkflows, String> {
    snapshot(app, Some(items), false).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduler::SchedulerState;
    use serde_json::json;
    use WorkflowDockKind::*;

    #[test]
    fn active_workflows_serializes_expected_camel_case_keys() {
        let value = serde_json::to_value(CnActiveWorkflows {
            ember: None,
            bond: None,
            maintenance: None,
            chapter_clear: None,
            scheduler: None,
        })
        .unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "ember": null,
                "bond": null,
                "maintenance": null,
                "chapterClear": null,
                "scheduler": null
            })
        );
    }

    fn records(
        ember: &str,
        bond: &str,
        maintenance: &str,
        chapter: &str,
        verify: bool,
    ) -> CnActiveWorkflows {
        serde_json::from_value(json!({
            "ember": {
                "id": "e", "stage": ember, "goal": 90, "questId": 1, "expectedAp": 20,
                "runs": 1, "completedRuns": 1, "message": "种火补刷",
                "target": {"servant": "测试", "current": 80, "cap": 90, "remaining": 0,
                    "serial": "device", "portrait": [], "thumbnail": []}
            },
            "bond": {
                "id": "b", "phase": bond, "servant": "测试", "level": 10, "completedRuns": 1,
                "message": "梦火", "config": {"projectId": "team", "servantSelections": [],
                    "maxSupportScrolls": 5, "repeatMission": true, "maxMissionRuns": 8}
            },
            "maintenance": {
                "id": "m", "phase": maintenance, "message": "自动续刷", "completedRuns": 1,
                "purchased": 0, "manaPrismsSpent": 0, "purchaseLimit": 0, "manaPrismLimit": 0,
                "rotations": 0, "needsVerification": false
            },
            "chapterClear": {
                "id": "c", "stage": chapter, "chapterName": "奏章", "chapterId": 1, "projectId": "team",
                "quests": [], "completedQuests": 1, "skippedQuests": 0, "totalQuests": 1,
                "battleRuns": 1, "message": "推图", "bondRotation": {
                    "enabled": true, "mode": "listed", "rotations": 0, "advice": {},
                    "needsVerification": verify, "canContinueWithoutRotation": false
                }
            }
        })).unwrap()
    }

    fn item(kind: WorkflowDockKind, token: &str) -> DismissWorkflowDockItem {
        DismissWorkflowDockItem {
            kind,
            token: token.into(),
        }
    }

    fn read(
        store: &WorkflowDockDismissalStore,
        root: &Path,
        live: &CnActiveWorkflows,
        items: &[DismissWorkflowDockItem],
    ) -> CnActiveWorkflows {
        store
            .snapshot(root, || Ok(live.clone()), items, false)
            .unwrap()
    }

    fn journals(full: &CnActiveWorkflows) -> [(&'static str, serde_json::Value); 4] {
        [
            ("ember-workflow.json", json!(full.ember)),
            ("workflows/bond.json", json!(full.bond)),
            (
                "workflows/battle-maintenance.json",
                json!({"summary":full.maintenance}),
            ),
            (
                "chapter-clear-workflow.json",
                json!({"workflow":full.chapter_clear}),
            ),
        ]
    }

    fn save_history(root: &Path, full: &CnActiveWorkflows) {
        for (file, data) in journals(full) {
            write_json_atomic(&root.join(file), &data, "test").unwrap();
        }
    }

    #[tokio::test]
    async fn boot_filters_pure_history_without_changing_the_full_persisted_records() {
        for (ember, bond, maintenance, chapter) in [
            ("completed", "finished", "finished", "completed"),
            ("stopped", "cancelled", "cancelled", "stopped"),
            ("failed", "finished", "cancelled", "completed"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mut full = records(ember, bond, maintenance, chapter, false);
            if ember == "failed" {
                full.chapter_clear.as_mut().unwrap().bond_rotation = None;
            }
            let root = dir.path();
            save_history(root, &full);
            let store = WorkflowDockDismissalStore::default();
            store.seed_workflow_dock(root).await.unwrap();
            assert!(!root.join(FILE).exists());
            let filtered = read(&store, root, &full, &[]);
            assert!(filtered.ember.is_none() && filtered.bond.is_none());
            assert!(filtered.maintenance.is_none() && filtered.chapter_clear.is_none());
            let raw = store
                .snapshot(root, || Ok(full.clone()), &[], true)
                .unwrap();
            assert_eq!(json!(raw), json!(full));
            for (file, expected) in journals(&full) {
                assert_eq!(
                    read_json_or_default::<serde_json::Value>(&root.join(file), "test").unwrap(),
                    expected
                );
            }
            let saved: serde_json::Value =
                read_json_or_default(&dir.path().join(FILE), LABEL).unwrap();
            assert_eq!(
                saved,
                json!({"ember":"e","bond":"b","maintenance":"m","chapterClear":"c:0"})
            );
        }
    }

    #[test]
    fn protected_stages_ignore_clicks_and_matching_saved_tokens() {
        let items = [
            item(Ember, "e"),
            item(Bond, "b"),
            item(Maintenance, "m"),
            item(ChapterClear, "c:0"),
        ];
        for (ember, bond, maintenance, chapter) in [
            ("awaitingApproval", "awaitingApproval", "paused", "paused"),
            (
                "awaitingBond",
                "awaitingPreview",
                "restockPending",
                "interrupted",
            ),
            ("preparing", "submitted", "running", "waitingAp"),
            ("preparingBatch", "opened", "submitted", "scanning"),
            ("farming", "resuming", "returning", "entering"),
            ("returning", "submitted", "paused", "battling"),
            ("applying", "opened", "restockPending", "verifying"),
            ("readingResult", "awaitingApproval", "finished", "completed"),
            ("farming", "awaitingPreview", "cancelled", "stopped"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let store = WorkflowDockDismissalStore::default();
            let mut full = records(
                ember,
                bond,
                maintenance,
                chapter,
                matches!(chapter, "completed" | "stopped"),
            );
            full.maintenance.as_mut().unwrap().can_retry = maintenance == "finished";
            full.maintenance.as_mut().unwrap().needs_verification = maintenance == "cancelled";
            save_history(root, &full);
            let visible = read(&store, root, &full, &items);
            assert!(visible.ember.is_some() && visible.bond.is_some());
            assert!(visible.maintenance.is_some() && visible.chapter_clear.is_some());
            assert!(!root.join(FILE).exists());
            write_json_atomic(
                &root.join(FILE),
                &json!({
                    "ember":"e","bond":"b","maintenance":"m","chapterClear":"c:0"
                }),
                LABEL,
            )
            .unwrap();
            let reopened = read(&WorkflowDockDismissalStore::default(), root, &full, &[]);
            assert!(reopened.ember.is_some() && reopened.bond.is_some());
            assert!(reopened.maintenance.is_some() && reopened.chapter_clear.is_some());
        }
    }

    #[test]
    fn in_session_completions_stay_visible_until_a_matching_click_or_restart() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let store = WorkflowDockDismissalStore::default();
        read(&store, root, &CnActiveWorkflows::default(), &[]);
        let mut full = records("completed", "finished", "finished", "completed", false);
        let visible = read(
            &store,
            root,
            &full,
            &[item(ChapterClear, "old"), item(Ember, "old")],
        );
        assert!(visible.ember.is_some() && visible.chapter_clear.is_some());
        assert!(visible.maintenance.is_some() && visible.bond.is_some());
        assert!(!root.join(FILE).exists());
        let items: Vec<DismissWorkflowDockItem> = serde_json::from_value(json!([
            {"kind":"chapterClear","token":"c:0"},{"kind":"bond","token":"b"},{"kind":"maintenance","token":"stale"}
        ])).unwrap();
        let partial = read(&store, root, &full, &items);
        assert!(partial.chapter_clear.is_none() && partial.bond.is_none());
        assert!(partial.maintenance.is_some() && partial.ember.is_some());
        full.chapter_clear.as_mut().unwrap().id = "new".into();
        assert!(read(&store, root, &full, &items).chapter_clear.is_some());
        save_history(root, &full);
        let rebooted = read(&WorkflowDockDismissalStore::default(), root, &full, &[]);
        assert!(rebooted.chapter_clear.is_none() && rebooted.ember.is_none());
    }

    #[tokio::test]
    async fn page_reloads_do_not_seed_a_completion_before_the_first_dock_poll() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let store = WorkflowDockDismissalStore::default();
        store.seed_workflow_dock(root).await.unwrap();
        let live = records("completed", "finished", "finished", "completed", false);
        save_history(root, &live);
        store.seed_workflow_dock(root).await.unwrap();
        assert_eq!(json!(read(&store, root, &live, &[])), json!(live));
        assert!(!root.join(FILE).exists());
    }

    #[test]
    fn failed_initial_read_does_not_turn_a_later_live_completion_into_history() {
        let dir = tempfile::tempdir().unwrap();
        let store = WorkflowDockDismissalStore::default();
        assert!(store
            .snapshot(dir.path(), || Err("unavailable".into()), &[], false)
            .is_err());
        let live = records("completed", "finished", "finished", "completed", false);
        let visible = read(&store, dir.path(), &live, &[]);
        assert!(visible.ember.is_some() && visible.chapter_clear.is_some());
    }

    #[test]
    fn dismissal_returns_the_validated_snapshot_without_a_second_fallible_load() {
        let dir = tempfile::tempdir().unwrap();
        let store = WorkflowDockDismissalStore::default();
        let live = records(
            "interrupted",
            "awaitingApproval",
            "paused",
            "interrupted",
            false,
        );
        let mut loads = 0;
        let result = store
            .snapshot(
                dir.path(),
                || {
                    loads += 1;
                    if loads > 1 {
                        return Err("journal unavailable after write".into());
                    }
                    Ok(live.clone())
                },
                &[item(Ember, "e")],
                false,
            )
            .unwrap();
        assert_eq!(loads, 1);
        assert!(result.ember.is_none() && result.bond.is_some());
        assert_eq!(
            read_json_or_default::<serde_json::Value>(&dir.path().join(FILE), LABEL).unwrap(),
            json!({"ember":"e"})
        );
    }

    #[test]
    fn slow_profile_io_does_not_block_other_profiles_or_lose_same_profile_writes() {
        use std::sync::mpsc;
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        let store = WorkflowDockDismissalStore::default();
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        let live = records("interrupted", "finished", "paused", "interrupted", false);
        let first_snapshot = live.clone();
        let (started, waiting) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        let (done, other) = mpsc::channel();
        std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                store
                    .snapshot(
                        &a,
                        move || {
                            started.send(()).unwrap();
                            resume.recv().unwrap();
                            Ok(first_snapshot)
                        },
                        &[item(Ember, "e")],
                        false,
                    )
                    .unwrap()
            });
            waiting.recv_timeout(Duration::from_secs(5)).unwrap();
            let second = scope.spawn(|| read(&store, &a, &live, &[item(Bond, "b")]));
            scope.spawn(|| done.send(read(&store, &b, &live, &[])).unwrap());
            let independent = other.recv_timeout(Duration::from_secs(5));
            release.send(()).unwrap();
            assert!(independent.unwrap().ember.is_some());
            assert!(first.join().unwrap().ember.is_none());
            let updated = second.join().unwrap();
            assert!(updated.ember.is_none() && updated.bond.is_none());
        });
        let saved = read_json_or_default::<Tokens>(&a.join(FILE), LABEL).unwrap();
        assert_eq!(
            saved,
            Tokens::from([(Ember, "e".into()), (Bond, "b".into())])
        );
    }

    #[test]
    fn nonterminal_dismissals_survive_restarts_and_do_not_cross_profiles() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("one");
        let second = dir.path().join("two");
        for (stage, phase) in [
            ("interrupted", SchedulerPhase::Paused),
            ("awaitingResources", SchedulerPhase::CircuitBroken),
        ] {
            let mut scheduler = SchedulerState::default();
            scheduler.set_phase(phase);
            let mut full = records(stage, "awaitingApproval", "paused", "stopped", true);
            full.scheduler = scheduler.dock_summary();
            let token = full.scheduler.as_ref().unwrap().dock_token.clone();
            let root = first.join(stage);
            let store = WorkflowDockDismissalStore::default();
            let stale = read(&store, &root, &full, &[item(Scheduler, "stale")]);
            assert!(
                stale.scheduler.is_some() && stale.ember.is_some() && stale.chapter_clear.is_some()
            );
            let batch = [
                item(Ember, "e"),
                item(Bond, "b"),
                item(Maintenance, "m"),
                item(ChapterClear, "c:0"),
                item(Scheduler, &token),
            ];
            let filtered = read(&store, &root, &full, &batch);
            let guide = store
                .snapshot(&root, || Ok(full.clone()), &[], true)
                .unwrap();
            assert!(guide.ember.is_some() && guide.scheduler.is_some());
            assert!(filtered.ember.is_none() && filtered.scheduler.is_none());
            assert!(
                filtered.bond.is_some()
                    && filtered.maintenance.is_some()
                    && filtered.chapter_clear.is_some()
            );
            for _ in 0..3 {
                let restarted = WorkflowDockDismissalStore::default();
                let hidden = read(&restarted, &root, &full, &[]);
                assert!(hidden.scheduler.is_none() && hidden.ember.is_none());
                let other = read(&restarted, &second, &full, &[]);
                assert!(other.scheduler.is_some() && other.ember.is_some());
            }
            for active in [SchedulerPhase::Running, SchedulerPhase::Sleeping] {
                scheduler.set_phase(active);
                full.scheduler = scheduler.dock_summary();
                let current = &full.scheduler.as_ref().unwrap().dock_token;
                assert!(read(&store, &root, &full, &[item(Scheduler, current)])
                    .scheduler
                    .is_some());
            }
            scheduler.set_phase(phase);
            full.scheduler = scheduler.dock_summary();
            assert!(read(&store, &root, &full, &batch).scheduler.is_some());
        }
    }

    #[test]
    fn corrupt_dismissals_do_not_erase_records_or_block_live_cards() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        std::fs::write(&file, "{broken").unwrap();
        let live = records(
            "interrupted",
            "awaitingApproval",
            "paused",
            "completed",
            false,
        );
        let store = WorkflowDockDismissalStore::default();
        save_history(dir.path(), &live);
        let visible = read(&store, dir.path(), &live, &[]);
        assert!(
            visible.ember.is_some() && visible.bond.is_some() && visible.chapter_clear.is_none()
        );
        assert!(store
            .snapshot(dir.path(), || Ok(live.clone()), &[item(Ember, "e")], false)
            .is_err());
        assert!(read(&store, dir.path(), &live, &[]).ember.is_some());
        assert_eq!(std::fs::read_to_string(file).unwrap(), "{broken");
    }
}
