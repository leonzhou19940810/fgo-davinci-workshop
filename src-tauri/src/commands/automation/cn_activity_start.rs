//! Selected activity quest ingress and battle use one owned/cancellable session.
use super::cn_activity::{self, ActivityPreview};
use super::*;
use crate::commands::quest_guide::{
    activity_quest_for, free_quest_for, ActivityQuest, QuestGuideCache,
};
use crate::device_operation::OperationCancellation;
use crate::models::ActivityQuestTarget;
use crate::screen::SidecarClient;

pub(super) fn selected(
    config: &RunConfig,
    route_token: Option<&str>,
    server: Server,
) -> Result<Option<ActivityQuestTarget>, String> {
    // Internal continuations already navigated their verified stored route.
    if config.maintenance_id.is_some()
        || config.chapter_clear
        || config.rank_up_quest.is_some()
        || config.interlude.is_some()
    {
        return Ok(None);
    }
    let Some(target) = config.activity_quest.clone() else {
        return Ok(None);
    };
    if server != Server::Cn {
        return Err("已选关卡使用国服页面，请切回国服或清除选关".into());
    }
    if route_token.is_some() {
        return Err("本次已选择目标关卡，请清除旧关卡绑定后重试".into());
    }
    if target.quest_id == 0 {
        return Err("请选择有效的关卡".into());
    }
    Ok(Some(target))
}

/// Turn a quotation into a transient selected target, never a paid battle
/// route. The ordinary ingress coordinator still has to verify the live row.
pub(super) fn select_raid_preview(
    config: &mut RunConfig,
    route: &cn_bond_workflow::BondRoute,
    server: Server,
) -> Result<ActivityQuestTarget, String> {
    if !route.zero_pod_raid_preview() || config.activity_quest.is_some() {
        return Err("活动关卡绑定与预览不一致".into());
    }
    config.activity_quest = Some(ActivityQuestTarget {
        quest_id: route.quest_id,
        ap: route.ap,
        storm_pods: 0,
        free_quest: false,
    });
    config.use_storm_pod = false;
    selected(config, None, server)?.ok_or_else(|| "当前任务无法使用柱子战预览".into())
}

pub(super) fn check_raid_preview(
    preview: &cn_bond_workflow::BondRoute,
    quest: &ActivityQuest,
) -> Result<(), String> {
    if !preview.zero_pod_raid_preview()
        || quest.kind != "raid"
        || quest.quest_id != preview.quest_id
        || quest.title != preview.title
        || quest.ap != preview.ap
        || quest.storm_pods != 0
    {
        return Err("柱子战目录与预览不一致，请重新定位".into());
    }
    Ok(())
}

pub(super) fn resolve(
    app: &crate::ProfileApp,
    target: &ActivityQuestTarget,
) -> Result<ActivityQuest, String> {
    let cache = tauri::Manager::state::<QuestGuideCache>(app.global());
    if target.free_quest {
        return tauri::async_runtime::block_on(free_quest_for(app, &cache, target.quest_id))?
            .with_entry_cost(target.ap, 0);
    }
    tauri::async_runtime::block_on(activity_quest_for(app, &cache, target.quest_id))?
        .with_entry_cost(target.ap, target.storm_pods)
}

pub(super) enum EntryResult {
    Arrived(ActivityPreview),
    Restock(ActivityPreview),
    InventoryFull(ActivityPreview),
}
impl EntryResult {
    pub(super) fn inventory_full(&self) -> bool {
        matches!(self, Self::InventoryFull(_))
    }
    pub(super) fn needs_restock(&self) -> bool {
        matches!(self, Self::Restock(_))
    }
    pub(super) fn quote(&self) -> &ActivityPreview {
        match self {
            Self::Arrived(q) | Self::Restock(q) | Self::InventoryFull(q) => q,
        }
    }
}

trait EntryGame {
    fn check(&mut self) -> Result<(), String>;
    fn travel(&mut self, quest: &ActivityQuest, enter: bool) -> Result<ActivityPreview, String>;
    fn held_pods(&mut self) -> Result<Option<u32>, String>;
}

fn check_quote(quest: &ActivityQuest, quote: &ActivityPreview) -> Result<(), String> {
    if quote.quest_id != quest.quest_id || quote.title != quest.title {
        return Err("现场关卡与所选目标不一致，未启动战斗".into());
    }
    if quest.kind == "raid" && (quote.ap != quest.ap || quote.storm_pods != quest.storm_pods) {
        return Err("柱子战实价与目标不一致，请重新核对".into());
    }
    if quote.ap > quest.ap || quote.storm_pods > quest.storm_pods {
        return Err(format!(
            "现场费用为 {} AP、{} 个风暴罐，超过所选上限 {} AP、{} 个；请重新核对目标关卡",
            quote.ap, quote.storm_pods, quest.ap, quest.storm_pods
        ));
    }
    Ok(())
}

/// Resource simulation drives this exact coordinator, while navigation itself
/// retains the existing at-most-once receipt and same-target support checks.
fn drive(
    game: &mut impl EntryGame,
    quest: ActivityQuest,
    restock: bool,
) -> Result<EntryResult, String> {
    game.check()?;
    let quote = game.travel(&quest, false)?;
    check_quote(&quest, &quote)?;
    game.check()?;
    if quote.servant_box_full {
        return Ok(EntryResult::InventoryFull(quote));
    }
    // Only a matching persisted ingress receipt can yield Arrived at this stage.
    if !quote.confirmation_required {
        return Ok(EntryResult::Arrived(quote));
    }
    if quote.storm_pods > 0 {
        let held = game
            .held_pods()?
            .ok_or("未能读取风暴罐持有量，已停在费用预览")?;
        if held < quote.storm_pods {
            return if restock {
                Ok(EntryResult::Restock(quote))
            } else {
                Err("风暴罐不足，已停在费用预览；可补充后重试或启用自动补购".into())
            };
        }
    }
    let mut actual = quest;
    actual.ap = quote.ap;
    actual.storm_pods = quote.storm_pods;
    game.check()?;
    let arrived = game.travel(&actual, true)?;
    check_quote(&actual, &arrived)?;
    if arrived.servant_box_full {
        game.check()?;
        return Ok(EntryResult::InventoryFull(arrived));
    }
    if arrived.confirmation_required {
        return Err("尚未核对到所选关卡助战页，未启动战斗".into());
    }
    game.check()?;
    Ok(EntryResult::Arrived(arrived))
}

pub(super) enum EntrySession<'a> {
    Battle {
        input_size: (u32, u32),
        allow_ap_recovery_handoff: bool,
        allow_inventory_enhance: bool,
    },
    Scheduler(cn_activity::ScheduledEntry<'a>),
}

pub(super) fn enter(
    app: &crate::ProfileApp,
    quest: ActivityQuest,
    restock: bool,
    cv: &mut SidecarClient,
    device: &adb::Adb,
    session: EntrySession<'_>,
    cancel: &OperationCancellation,
) -> Result<EntryResult, String> {
    struct Native<'a> {
        app: &'a crate::ProfileApp,
        cv: &'a mut SidecarClient,
        device: &'a adb::Adb,
        session: EntrySession<'a>,
        cancel: &'a OperationCancellation,
        last_held_pods: Option<u32>,
        last_confirm: Option<cn_activity::VerifiedConfirm>,
    }
    impl EntryGame for Native<'_> {
        fn check(&mut self) -> Result<(), String> {
            self.cancel.check()
        }
        fn travel(
            &mut self,
            quest: &ActivityQuest,
            enter: bool,
        ) -> Result<ActivityPreview, String> {
            let fast_confirm = if enter {
                self.last_confirm.take()
            } else {
                None
            };
            let preview = match &mut self.session {
                EntrySession::Battle {
                    input_size,
                    allow_ap_recovery_handoff,
                    allow_inventory_enhance,
                } => cn_activity::travel_in_battle_session(
                    self.app,
                    quest.clone(),
                    enter,
                    self.cv,
                    self.device,
                    *input_size,
                    self.cancel,
                    fast_confirm,
                    *allow_ap_recovery_handoff,
                    *allow_inventory_enhance,
                ),
                EntrySession::Scheduler(session) => session.travel(
                    self.app,
                    quest.clone(),
                    enter,
                    self.cv,
                    self.device,
                    self.cancel,
                    fast_confirm,
                ),
            }?;
            self.last_held_pods = preview.held_storm_pods;
            if !enter && preview.confirmation_required {
                self.last_confirm = preview.confirm_point.map(|_| cn_activity::VerifiedConfirm {
                    quest_id: preview.quest_id,
                    ap: preview.ap,
                    storm_pods: preview.storm_pods,
                    verified_at: std::time::Instant::now(),
                });
            }
            Ok(preview)
        }
        fn held_pods(&mut self) -> Result<Option<u32>, String> {
            if let Some(pods) = self.last_held_pods {
                return Ok(Some(pods));
            }
            let view = self
                .cv
                .ocr_activity(None, cn_activity::CONFIRM_AREA, None)
                .map_err(|error| error.to_string())?;
            Ok(cn_activity::quantity(&view.fragments, "风暴罐持有"))
        }
    }
    drive(
        &mut Native {
            app,
            cv,
            device,
            session,
            cancel,
            last_held_pods: None,
            last_confirm: None,
        },
        quest,
        restock,
    )
}

/// An activity whose entry was sent but never confirmed would later take the support
/// list of the free quest for its own. It has to be settled first, as between two activities.
pub(super) fn check_unsettled_entry(
    target: Option<&ActivityQuestTarget>,
    pending: impl FnOnce() -> Result<Option<u32>, String>,
) -> Result<(), String> {
    if target.is_some_and(|t| t.free_quest) {
        refuse_unsettled(pending()?)?;
    }
    Ok(())
}

fn refuse_unsettled(pending: Option<u32>) -> Result<(), String> {
    if pending.is_some() {
        return Err("上次进入戴冠战或柱子战的结果还没核对，未前往自由本。请先选回原来那一关开始一次，核对后再刷自由本".into());
    }
    Ok(())
}

/// A free quest has no cost dialog and no receipt: the game charges its AP when the
/// party departs. Its price is read from the card before the only tap.
pub(super) fn enter_free(
    app: &crate::ProfileApp,
    quest: ActivityQuest,
    cv: &mut SidecarClient,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    refill_follows: bool,
) -> Result<EntryResult, String> {
    // Again on the device really connected, which need not have been selected before.
    refuse_unsettled(cn_activity::pending_quest_on(app, device.serial())?)?;
    let arrival = cn_chapter::enter_free_quest_in_battle_session(
        app, quest.quest_id, quest.ap, cv, device, cancel, refill_follows,
    )?;
    let message = match arrival.entry {
        cn_chapter::CardEntry::Arrived => format!("已到达「{}」的助战列表", arrival.title),
        cn_chapter::CardEntry::OutOfAp => format!(
            "已点选「{}」，检测到 AP 回复弹窗，交由战斗流程按设置处理",
            arrival.title
        ),
    };
    Ok(EntryResult::Arrived(ActivityPreview {
        quest_id: quest.quest_id,
        title: arrival.title,
        war: quest.war,
        ap: arrival.ap,
        storm_pods: 0,
        confirmation_required: false,
        message,
        servant_box_full: false,
        held_storm_pods: None,
        confirm_point: None,
    }))
}

/// Only the route written by this very entry may own the runs that follow.
fn route_matches(
    route: &cn_bond_workflow::BondRoute,
    quote: &ActivityPreview,
    free_quest: bool,
    awaiting_entry: bool,
) -> bool {
    route.quest_id == quote.quest_id
        && route.title == quote.title
        && route.ap == quote.ap
        && route.awaiting_entry == awaiting_entry
        && match &route.activity {
            Some(activity) => !free_quest && activity.storm_pods == quote.storm_pods,
            None => free_quest && !route.ember,
        }
}

pub(super) fn consume_route(
    app: &crate::ProfileApp,
    result: &EntryResult,
    free_quest: bool,
) -> Result<cn_bond_workflow::BondRoute, String> {
    let awaiting = result.needs_restock() || result.inventory_full();
    let route = cn_bond_workflow::get_pending_bond_route(app.clone())?
        .filter(|r| route_matches(r, result.quote(), free_quest, awaiting))
        .ok_or("选关导航返回位置未能绑定，已停止")?;
    cn_bond_workflow::take_route(app, Some(&route.token))?.ok_or("选关导航返回位置已变化".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    fn quest() -> ActivityQuest {
        ActivityQuest {
            quest_id: 700,
            title: "冠位钻研战〔魔术师〕Ⅰ".into(),
            war: "冠位戴冠战\n魔术师".into(),
            spot: String::new(),
            recommend_lv: None,
            kind: "grand".into(),
            ap: 40,
            storm_pods: 1,
        }
    }
    fn quote(ap: u32, pods: u32, confirm: bool) -> ActivityPreview {
        let q = quest();
        ActivityPreview {
            quest_id: q.quest_id,
            title: q.title,
            war: q.war,
            ap,
            storm_pods: pods,
            confirmation_required: confirm,
            message: String::new(),
            servant_box_full: false,
            held_storm_pods: None,
            confirm_point: None,
        }
    }
    struct Sim {
        quotes: VecDeque<Result<ActivityPreview, String>>,
        held: Option<u32>,
        calls: Vec<(bool, u32, u32)>,
        checks: usize,
        stop_at: Option<usize>,
        resources: (u32, u32),
    }
    impl EntryGame for Sim {
        fn check(&mut self) -> Result<(), String> {
            self.checks += 1;
            if self.stop_at == Some(self.checks) {
                Err("已停止".into())
            } else {
                Ok(())
            }
        }
        fn travel(&mut self, q: &ActivityQuest, enter: bool) -> Result<ActivityPreview, String> {
            self.calls.push((enter, q.ap, q.storm_pods));
            let result = self.quotes.pop_front().expect("unexpected navigation");
            if enter && result.as_ref().is_ok_and(|r| !r.servant_box_full) {
                self.resources.0 += q.ap;
                self.resources.1 += q.storm_pods;
            }
            result
        }
        fn held_pods(&mut self) -> Result<Option<u32>, String> {
            Ok(self.held)
        }
    }
    fn sim(quotes: Vec<Result<ActivityPreview, String>>, held: Option<u32>) -> Sim {
        Sim {
            quotes: quotes.into(),
            held,
            calls: vec![],
            checks: 0,
            stop_at: None,
            resources: (0, 0),
        }
    }
    #[test]
    fn full_before_entry_does_not_report_arrival_charge_or_repeat_the_ingress() {
        let mut full = quote(40, 0, false);
        full.servant_box_full = true;
        let mut first = sim(vec![Ok(quote(40, 0, true)), Ok(full.clone())], None);
        let mut recovery = sim(vec![Ok(full)], None);
        for (game, count) in [(&mut first, 2), (&mut recovery, 1)] {
            let result = drive(game, quest(), true).unwrap();
            assert!(result.inventory_full() && !result.needs_restock());
            assert_eq!(game.calls.len(), count);
            assert_eq!(game.resources, (0, 0));
        }
    }

    #[test]
    fn zero_pod_raid_preview_uses_verified_ingress_once_without_restock() {
        let project =
            crate::commands::projects::new_project("raid".into(), false, Default::default());
        let mut config = RunConfig::from_project(&project);
        config.use_storm_pod = true;
        config.storm_pod_restock = None;
        let preview: cn_bond_workflow::BondRoute = serde_json::from_value(serde_json::json!({
            "questId":4000806, "title":"大蛇·冻土 追忆战α", "ap":40, "ember":false,
            "awaitingEntry":true, "activity":{"kind":"raid","stormPods":0},
            "token":"preview","serial":"device","enteredAt":1
        }))
        .unwrap();
        assert!(!cn_battle_maintenance::preview_entry(&config, Some(&preview)).unwrap());
        let target = select_raid_preview(&mut config, &preview, Server::Cn).unwrap();
        assert!(!config.use_storm_pod);
        let q = ActivityQuest {
            quest_id: target.quest_id,
            title: preview.title.clone(),
            kind: "raid".into(),
            storm_pods: 0,
            ..quest()
        };
        check_raid_preview(&preview, &q).unwrap();
        for bad in [
            ActivityQuest {
                title: "大蛇·冻土 追忆战β".into(),
                ..q.clone()
            },
            ActivityQuest {
                quest_id: 4000805,
                ..q.clone()
            },
            ActivityQuest {
                ap: 26,
                ..q.clone()
            },
            ActivityQuest {
                storm_pods: 1,
                ..q.clone()
            },
            ActivityQuest {
                kind: "grand".into(),
                ..q.clone()
            },
        ] {
            assert!(check_raid_preview(&preview, &bad).is_err());
        }
        let live = |confirm| ActivityPreview {
            quest_id: target.quest_id,
            title: preview.title.clone(),
            ..quote(40, 0, confirm)
        };
        let mut game = sim(vec![Ok(live(true)), Ok(live(false))], None);
        assert!(matches!(
            drive(&mut game, q.clone(), false),
            Ok(EntryResult::Arrived(_))
        ));
        assert_eq!(game.calls, [(false, 40, 0), (true, 40, 0)]);
        assert_eq!(game.resources, (40, 0));
        let mut resumed = sim(vec![Ok(live(false))], None);
        assert!(matches!(
            drive(&mut resumed, q, false),
            Ok(EntryResult::Arrived(_))
        ));
        assert_eq!(resumed.calls, [(false, 40, 0)]);
        assert_eq!(resumed.resources, (0, 0));
    }

    #[test]
    fn raid_ap_recovery_handoff_arrives_without_resubmitting_the_row() {
        let q = ActivityQuest {
            title: "大蛇·冻土 追忆战α".into(),
            kind: "raid".into(),
            storm_pods: 0,
            ..quest()
        };
        let message = format!(
            "已点选「{}」，检测到 AP 回复弹窗，交由战斗流程按设置处理",
            q.title
        );
        let handoff = ActivityPreview {
            title: q.title.clone(),
            message: message.clone(),
            ..quote(40, 0, false)
        };
        let preview = ActivityPreview {
            title: q.title.clone(),
            ..quote(40, 0, true)
        };
        let mut fresh = sim(vec![Ok(preview), Ok(handoff.clone())], None);
        let mut resumed = sim(vec![Ok(handoff)], None);
        for game in [&mut fresh, &mut resumed] {
            let EntryResult::Arrived(arrival) = drive(game, q.clone(), false).unwrap() else {
                panic!("AP recovery must pass control to the battle runner");
            };
            assert!(!arrival.confirmation_required);
            assert_eq!(arrival.message, message);
        }
        assert_eq!(fresh.calls, [(false, 40, 0), (true, 40, 0)]);
        assert_eq!(resumed.calls, [(false, 40, 0)]);
    }

    #[test]
    fn raid_row_quote_requires_one_submission_and_never_reads_pod_inventory() {
        let mut q = quest();
        q.kind = "raid".into();
        q.storm_pods = 0;
        let mut g = sim(vec![Ok(quote(40, 0, true)), Ok(quote(40, 0, false))], None);
        assert!(matches!(
            drive(&mut g, q.clone(), false),
            Ok(EntryResult::Arrived(_))
        ));
        assert_eq!(g.calls, [(false, 40, 0), (true, 40, 0)]);
        assert_eq!(g.resources, (40, 0));
        let mut g = sim(vec![Ok(quote(26, 0, true))], None);
        assert!(drive(&mut g, q, false).is_err());
        assert_eq!(g.resources, (0, 0));
    }

    #[test]
    fn scheduler_first_entry_submits_only_the_verified_discount_and_resumes_without_repaying() {
        for pods in [0, 1] {
            let mut g = sim(
                vec![Ok(quote(20, pods, true)), Ok(quote(20, pods, false))],
                (pods > 0).then_some(1),
            );
            let entry = drive(&mut g, quest(), false).unwrap();
            assert_eq!((entry.quote().ap, entry.quote().storm_pods), (20, pods));
            assert_eq!(g.calls, [(false, 40, 1), (true, 20, pods)]);
            assert_eq!(g.resources, (20, pods));

            let mut resumed = sim(vec![Ok(quote(20, pods, false))], None);
            let entry = drive(&mut resumed, quest(), false).unwrap();
            assert_eq!((entry.quote().ap, entry.quote().storm_pods), (20, pods));
            assert_eq!(resumed.calls, [(false, 40, 1)]);
            assert_eq!(resumed.resources, (0, 0));
        }
    }

    #[test]
    fn scheduler_never_confirms_after_cancellation_shortage_or_excess_quote() {
        for (ap, pods, held, stop_at) in [
            (20, 1, Some(1), Some(3)),
            (20, 1, Some(0), None),
            (20, 1, None, None),
            (41, 1, Some(9), None),
            (20, 2, Some(9), None),
        ] {
            let mut g = sim(vec![Ok(quote(ap, pods, true))], held);
            g.stop_at = stop_at;
            assert!(drive(&mut g, quest(), false).is_err());
            assert_eq!(g.calls, [(false, 40, 1)]);
            assert_eq!(g.resources, (0, 0));
        }
    }

    #[test]
    fn zero_pod_promotion_uses_live_quote_and_enters_once() {
        let mut g = sim(
            vec![Ok(quote(20, 0, true)), Ok(quote(20, 0, false))],
            Some(0),
        );
        let result = drive(&mut g, quest(), true).unwrap();
        assert!(!result.needs_restock());
        assert_eq!(g.calls, vec![(false, 40, 1), (true, 20, 0)]);
        assert_eq!(g.resources, (20, 0));
    }
    #[test]
    fn no_discount_guesses_and_price_increase_never_enters() {
        for q in [quote(41, 1, true), quote(40, 2, true)] {
            let mut g = sim(vec![Ok(q)], Some(9));
            assert!(drive(&mut g, quest(), true).is_err());
            assert_eq!(g.resources, (0, 0));
            assert_eq!(g.calls.len(), 1);
        }
        // A target saved during the free-pod promotion is still capped at 0
        // when the game later returns to its normal cost of 1.
        let saved_free = ActivityQuest {
            storm_pods: 0,
            ..quest()
        };
        let mut g = sim(vec![Ok(quote(40, 1, true))], Some(9));
        assert!(drive(&mut g, saved_free, true).is_err());
        assert_eq!(g.resources, (0, 0));
        assert_eq!(g.calls, vec![(false, 40, 0)]);
    }
    #[test]
    fn shortage_uses_existing_restock_handoff_without_entering() {
        let mut g = sim(vec![Ok(quote(40, 1, true))], Some(0));
        let result = drive(&mut g, quest(), true).unwrap();
        assert!(result.needs_restock());
        assert_eq!(g.resources, (0, 0));
        for held in [None, Some(0)] {
            let mut g = sim(vec![Ok(quote(40, 1, true))], held);
            assert!(drive(&mut g, quest(), false).is_err());
            assert_eq!(g.calls.len(), 1);
        }
    }
    #[test]
    fn cancel_before_ingress_does_not_spend() {
        for stop in 1..=3 {
            let mut g = sim(
                vec![Ok(quote(40, 1, true)), Ok(quote(40, 1, false))],
                Some(9),
            );
            g.stop_at = Some(stop);
            assert!(drive(&mut g, quest(), true).is_err());
            assert_eq!(g.resources, (0, 0));
        }
    }
    #[test]
    fn unknown_ingress_never_becomes_success_or_second_confirmation() {
        let mut g = sim(
            vec![Ok(quote(40, 1, true)), Err("已发送入场，未知回执".into())],
            Some(9),
        );
        assert!(drive(&mut g, quest(), false).is_err());
        assert_eq!(g.calls.len(), 2);
    }
    #[test]
    fn same_target_receipt_resume_does_not_repeat_paid_entry() {
        let mut g = sim(vec![Ok(quote(20, 0, false))], None);
        let result = drive(&mut g, quest(), true).unwrap();
        assert!(!result.needs_restock());
        assert_eq!(g.calls.len(), 1);
        assert_eq!(g.resources, (0, 0));
    }
    #[test]
    fn wrong_target_and_navigation_failure_never_start() {
        let mut wrong = quote(40, 1, false);
        wrong.quest_id = 701;
        for q in [Err("当前在其他助战页".into()), Ok(wrong)] {
            let mut g = sim(vec![q], Some(9));
            assert!(drive(&mut g, quest(), true).is_err());
            assert_eq!(g.resources, (0, 0));
        }
    }
    #[test]
    fn selected_target_serde_and_internal_continuations_are_isolated() {
        let mut config = RunConfig::from_project(
            &serde_json::from_value(serde_json::json!({"id":"sim","name":"sim"})).unwrap(),
        );
        config.activity_quest = Some(ActivityQuestTarget {
            quest_id: 700,
            ap: 40,
            storm_pods: 1,
            free_quest: false,
        });
        assert!(selected(&config, Some("old"), Server::Cn).is_err());
        assert!(selected(&config, None, Server::Jp).is_err());
        let encoded = serde_json::to_value(&config).unwrap();
        assert_eq!(encoded["activityQuest"]["questId"], 700);
        config.maintenance_id = Some("resume".into());
        assert!(selected(&config, None, Server::Cn).unwrap().is_none());
        config.maintenance_id = None;
        config.chapter_clear = true;
        assert!(selected(&config, None, Server::Cn).unwrap().is_none());
    }
    #[test]
    fn a_free_target_is_kept_apart_from_activities_on_disk_and_on_the_way() {
        let old: ActivityQuestTarget =
            serde_json::from_value(serde_json::json!({"questId":700,"ap":40,"stormPods":1})).unwrap();
        assert!(!old.free_quest);
        assert!(serde_json::to_value(&old).unwrap().get("freeQuest").is_none());
        let free: ActivityQuestTarget = serde_json::from_value(
            serde_json::json!({"questId":93000101,"ap":9,"stormPods":0,"freeQuest":true}),
        )
        .unwrap();
        assert_eq!(serde_json::to_value(&free).unwrap()["freeQuest"], true);

        assert!(check_unsettled_entry(Some(&free), || Ok(Some(700))).is_err());
        assert!(check_unsettled_entry(Some(&free), || Err("回执读取失败".into())).is_err());
        assert!(check_unsettled_entry(Some(&free), || Ok(None)).is_ok());
        assert!(refuse_unsettled(Some(700)).is_err() && refuse_unsettled(None).is_ok());
        // The activity itself resumes from its own receipt.
        assert!(check_unsettled_entry(Some(&old), || Ok(Some(700))).is_ok());
        assert!(check_unsettled_entry(None, || Ok(Some(700))).is_ok());

        let mut config = RunConfig::from_project(
            &serde_json::from_value(serde_json::json!({"id":"sim","name":"sim","activityQuest":free})).unwrap(),
        );
        assert_eq!(selected(&config, None, Server::Cn).unwrap(), Some(free.clone()));
        assert!(selected(&config, None, Server::Jp).is_err());
        config.maintenance_id = Some("resume".into());
        assert!(selected(&config, None, Server::Cn).unwrap().is_none());

        let route = |activity: Option<u32>| -> cn_bond_workflow::BondRoute {
            serde_json::from_value(serde_json::json!({
                "questId":700, "title":quest().title, "ap":40, "ember":false, "token":"t", "serial":"s",
                "enteredAt":1, "activity":activity.map(|pods| serde_json::json!({"kind":"grand","stormPods":pods})),
            }))
            .unwrap()
        };
        assert!(route_matches(&route(None), &quote(40, 0, false), true, false));
        assert!(route_matches(&route(Some(1)), &quote(40, 1, false), false, false));
        // Neither may take the place of the other, nor a route with another price.
        assert!(!route_matches(&route(None), &quote(40, 0, false), false, false));
        assert!(!route_matches(&route(Some(0)), &quote(40, 0, false), true, false));
        assert!(!route_matches(&route(None), &quote(20, 0, false), true, false));
        assert!(!route_matches(&route(None), &quote(40, 0, false), true, true));
    }
    #[test]
    fn battle_lease_prevents_duplicate_start_and_menu_interleaving_through_ingress() {
        let coordinator = DeviceOperationCoordinator::default();
        let lease = coordinator
            .reserve(DeviceOperation::Automation(AutomationKind::Battle))
            .unwrap();
        assert!(coordinator
            .reserve(DeviceOperation::Automation(AutomationKind::Battle))
            .is_err());
        assert!(coordinator.reserve(DeviceOperation::NavigateMenus).is_err());
        let mut g = sim(
            vec![Ok(quote(40, 1, true)), Ok(quote(40, 1, false))],
            Some(9),
        );
        assert!(matches!(
            drive(&mut g, quest(), false).unwrap(),
            EntryResult::Arrived(_)
        ));
        assert!(coordinator.reserve(DeviceOperation::NavigateMenus).is_err());
        drop(lease);
        assert!(coordinator.require_idle().is_ok());
    }
}
