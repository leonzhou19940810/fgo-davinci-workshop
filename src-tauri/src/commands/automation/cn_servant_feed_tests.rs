use super::*;

fn target(name: &str, current: u32) -> EmberTarget {
    EmberTarget {
        serial: "sim".into(),
        servant: name.into(),
        current,
        cap: 80,
        remaining: if current == 80 { 0 } else { 120 },
        portrait: vec![2; 360],
        thumbnail: vec![1; 31],
        hp: Some(40),
        attack: Some(30),
    }
}

fn queue(targets: Vec<EmberTarget>) -> ServantFeed {
    let mut feed = ServantFeed::default();
    feed.replace_policy(
        InventoryEnhanceSettings {
            targets,
            ..Default::default()
        },
        120,
        false,
    )
    .unwrap();
    feed.begin("sim").unwrap();
    feed
}

#[derive(Default)]
struct Fake {
    cards: Vec<Vec<u8>>,
    held: u64,
    levels: u32,
    fail: &'static str,
    /// The player presses stop while this many batches have been sent.
    stop_after: Option<usize>,
    restored: Vec<String>,
    sent: Vec<u8>,
    renewed: Vec<(u32, u32)>,
    goals: Vec<u32>,
    /// The game fills the tray by itself, and how often that was used.
    autofill: bool,
    filled: u32,
    prepared: u32,
    returned_qp: u64,
    /// What the grail page offers, one for each visit. None: not possible.
    grails: Vec<Option<GrailStep>>,
    raised: Vec<(u32, u32)>,
    stock_checks: u32,
    saved: Vec<ServantFeed>,
}

fn game(cards: Vec<Vec<u8>>) -> Fake {
    Fake {
        cards,
        held: 6_000_000,
        levels: 1,
        ..Default::default()
    }
}

impl FeedGame for Fake {
    type Task = ServantFeed;
    fn check(&self, feed: &ServantFeed) -> Result<(), String> {
        if !feed.pending() && self.stop_after.is_some_and(|n| self.sent.len() >= n) {
            return Err("已停止".into());
        }
        Ok(())
    }
    fn restore(&mut self, target: &EmberTarget) -> Result<(), String> {
        self.restored.push(target.servant.clone());
        Ok(())
    }
    fn prepare(
        &mut self,
        t: &EmberTarget,
        goal: u32,
        _: bool,
    ) -> Result<Option<EmberBatch>, String> {
        self.prepared += 1;
        if self.goals.last() != Some(&goal) {
            self.goals.push(goal);
        }
        if self.cards.is_empty() {
            return Ok(None);
        }
        let stars = self.cards.remove(0);
        Ok(Some(EmberBatch {
            servant: t.servant.clone(),
            current: t.current,
            cap: t.cap,
            remaining: t.remaining,
            goal,
            experience: 500,
            qp: 100,
            badges: vec![vec![10; 144]; stars.len()],
            stars,
            portrait: t.portrait.clone(),
        }))
    }
    fn balance(&mut self, _: &EmberBatch, _: u64) -> Result<u64, String> {
        Ok(self.held)
    }
    fn withdraw(&mut self, feed: &mut ServantFeed) -> Result<(), String> {
        feed.receipt = None;
        self.save(feed)
    }
    fn submit(&mut self, intent: &PendingBatch) -> Result<Submitted, String> {
        let saved = self.saved.last().unwrap();
        assert!(saved.receipt.is_some(), "the receipt is saved first");
        if self.fail == "not sent" {
            return Ok(Submitted::NotSent("未识别按钮".into()));
        }
        self.sent.push(intent.batch.stars[0]);
        self.held -= intent.batch.qp;
        if self.fail == "tap" {
            return Err("未读到结果".into());
        }
        Ok(Submitted::Confirmed)
    }
    fn readback(
        &mut self,
        t: &EmberTarget,
        goal: u32,
        payment: Payment,
        sent: &EmberBatch,
    ) -> Result<EmberReadback, String> {
        let mut next = t.clone();
        next.current = (t.current + self.levels).min(t.cap);
        if next.current == t.cap {
            next.remaining = 0;
        } else if next.current == t.current {
            next.remaining -= 1;
        }
        if self.fail == "attack" {
            next.attack = None;
        }
        let ready = (self.autofill && next.current == t.current && next.current < goal.min(next.cap) && !self.cards.is_empty())
            .then(|| {
                let stars = self.cards.remove(0);
                self.filled += 1;
                ReadyBatch {
                    batch: EmberBatch {
                        current: next.current,
                        remaining: next.remaining,
                        badges: vec![vec![10; 144]; stars.len()],
                        stars,
                        ..sent.clone()
                    },
                    held: self.held,
                }
            });
        Ok(EmberReadback {
            spent: payment.spent(self.held + self.returned_qp, next.current == next.cap),
            target: next,
            ready,
        })
    }
}

impl Game for Fake {
    fn save(&mut self, feed: &ServantFeed) -> Result<(), String> {
        let bytes = serde_json::to_vec(feed).unwrap();
        self.saved.push(serde_json::from_slice(&bytes).unwrap());
        Ok(())
    }
    fn record(&mut self, feed: &ServantFeed) -> Result<(), String> {
        if self.fail == "stop at receipt" {
            return Err("已停止".into());
        }
        self.save(feed)
    }
    fn has_embers(&mut self, _: bool) -> Result<bool, String> {
        self.stock_checks += 1;
        Ok(!self.cards.is_empty())
    }
    fn offer_grail(&mut self, target: &EmberTarget, _: u64) -> Result<GrailOffer, String> {
        assert_eq!(target.current, target.cap);
        Ok(match self.grails.first().cloned().flatten() {
            Some(step) => GrailOffer::Ready(step),
            None => GrailOffer::Blocked("从者币不够（需要 30，持有 0）".into()),
        })
    }
    fn use_grail(&mut self, target: &EmberTarget, step: &GrailStep) -> Result<GrailUse, String> {
        let saved = self.saved.last().unwrap();
        assert_eq!(saved.grail_receipt.as_ref().unwrap().step, *step, "saved first");
        if self.fail == "grail not sent" {
            return Ok(GrailUse::NotSent("确认框与预览不符，未使用圣杯".into()));
        }
        self.grails.remove(0);
        self.raised.push((target.cap, step.next_cap));
        if self.fail == "grail" {
            return Err("已使用 1 个圣杯，但未读到结果".into());
        }
        let mut next = target.clone();
        (next.cap, next.remaining) = (step.next_cap, 120);
        Ok(GrailUse::Raised(next))
    }
    fn renew(&mut self, previous: &EmberTarget, next: &EmberTarget) {
        self.renewed.push((previous.current, next.current));
    }
}

#[test]
fn a_queue_is_fed_in_order_and_stays_on_the_enhancement_page() {
    let mut feed = queue(vec![target("满", 80), target("甲", 79), target("乙", 20)]);
    let mut game = game(vec![vec![4; 2], vec![4; 20], vec![5; 9]]);
    drive(&mut feed, &mut game).unwrap();
    assert_eq!(game.restored, ["甲", "乙"], "each servant is opened once");
    assert_eq!(game.sent, [4, 4, 5]);
    assert_eq!(game.renewed, [(79, 80), (20, 21), (21, 22)]);
    assert_eq!((feed.batches, feed.cards, feed.qp), (3, 31, 300));
    assert_eq!(feed.stage, FeedStage::Finished);
    assert!(feed.message.contains("种火已用完") && feed.message.contains("31 张"));
    assert_eq!(feed.policy.targets[2].current, 22);
    assert_eq!(game.saved.last().unwrap().stage, FeedStage::Finished);
}

#[test]
fn feeding_goes_on_to_the_wanted_level_without_a_batch_limit() {
    let mut feed = queue(vec![target("甲", 20), target("乙", 45), target("丙", 70)]);
    feed.goal = 40;
    let mut game = game(vec![vec![4; 20]; 30]);
    drive(&mut feed, &mut game).unwrap();
    assert_eq!(game.sent.len(), 20, "far more than the 5 batches of a relief");
    assert_eq!(game.restored, ["甲"]);
    assert_eq!(game.goals, [40]);
    assert!(feed.message.contains("都已到 Lv.40"), "{}", feed.message);
    assert_eq!(feed.policy.targets[0].current, 40);
}

#[test]
fn a_cap_below_the_wanted_level_ends_with_the_way_to_continue() {
    let mut feed = queue(vec![target("甲", 78), target("乙", 79)]);
    let mut game = game(vec![vec![4; 20]; 9]);
    drive(&mut feed, &mut game).unwrap();
    assert_eq!(game.sent.len(), 3);
    assert_eq!(game.goals, [80], "never asks for more than the cap");
    assert_eq!(feed.stage, FeedStage::Finished);
    assert!(
        feed.message.contains("甲 Lv.80、乙 Lv.80 已到当前等级上限")
            && feed.message.contains("重新添加"),
        "{}",
        feed.message
    );
    assert!(feed.begin("sim").unwrap_err().contains("已到当前等级上限"));
}

#[test]
fn nothing_is_sent_without_stock_reserve_or_the_allowed_stars() {
    for reason in ["stock", "reserve", "five", "low", "mixed"] {
        let mut feed = queue(vec![target("甲", 20)]);
        let mut game = game(vec![vec![4; 20]]);
        match reason {
            "stock" => game.cards.clear(),
            "reserve" => game.held = 5_000_099,
            "five" => {
                feed.policy.preserve_five_star = true;
                game.cards = vec![vec![5]];
            }
            "low" => game.cards = vec![vec![3]],
            _ => game.cards = vec![vec![4, 5]],
        }
        let error = drive(&mut feed, &mut game).unwrap_err();
        feed.end(false, error);
        assert!(game.sent.is_empty(), "{reason}");
        assert_eq!(feed.stage, FeedStage::Failed, "{reason}");
        assert!(feed.message.contains("未消耗种火"), "{}", feed.message);
    }
}

#[test]
fn an_unread_result_blocks_every_further_batch_until_it_is_checked() {
    for fail in ["tap", "attack"] {
        let mut feed = queue(vec![target("甲", 20), target("乙", 20)]);
        let mut game = Fake {
            fail,
            ..game(vec![vec![4; 20]; 3])
        };
        let error = drive(&mut feed, &mut game).unwrap_err();
        feed.end(false, error);
        assert_eq!(game.sent.len(), 1, "{fail}");
        assert_eq!(feed.stage, FeedStage::NeedsCheck);
        assert!(feed.begin("sim").is_err());
        assert!(feed.replace_policy(Default::default(), 120, false).is_err());
        // The same holds when the app closed before the result was handled.
        let mut disk = game.saved.last().unwrap().clone();
        assert!(disk.interrupt());
        assert_eq!(disk.stage, FeedStage::NeedsCheck);
        assert!(!disk.interrupt());
        assert!(disk.begin("sim").is_err());

        feed.acknowledge().unwrap();
        assert!(feed.acknowledge().is_err());
        assert_eq!(feed.policy.targets.len(), 1);
        assert_eq!(feed.policy.targets[0].servant, "乙");
        feed.begin("sim").unwrap();
    }
}

#[test]
fn a_stop_finishes_the_batch_that_was_sent_and_keeps_the_new_level() {
    let mut feed = queue(vec![target("甲", 20)]);
    let mut game = Fake {
        stop_after: Some(1),
        ..game(vec![vec![4; 20]; 3])
    };
    let error = drive(&mut feed, &mut game).unwrap_err();
    feed.end(true, error);
    assert_eq!(game.sent.len(), 1);
    assert_eq!(feed.stage, FeedStage::Stopped);
    assert!(feed.receipt.is_none() && feed.message.contains("共喂 1 批"));
    assert_eq!(feed.policy.targets[0].current, 21);
}

#[test]
fn a_stop_that_precedes_the_receipt_spends_nothing_and_needs_no_check() {
    let mut feed = queue(vec![target("甲", 20)]);
    let mut game = Fake {
        fail: "stop at receipt",
        ..game(vec![vec![4; 20]])
    };
    let error = drive(&mut feed, &mut game).unwrap_err();
    feed.end(true, error);
    assert!(game.sent.is_empty() && feed.receipt.is_none());
    assert_eq!(feed.stage, FeedStage::Stopped);
    assert_eq!(feed.policy.targets.len(), 1);
    feed.begin("sim").unwrap();
}

#[test]
fn the_page_never_receives_the_receipt() {
    let mut feed = queue(vec![target("甲", 20)]);
    let mut game = Fake {
        fail: "tap",
        ..game(vec![vec![4; 20]])
    };
    drive(&mut feed, &mut game).unwrap_err();
    assert!(serde_json::to_value(&feed).unwrap().get("receipt").is_some());
    let mut keys: Vec<_> = serde_json::to_value(ServantFeedView::from(&feed))
        .unwrap()
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    keys.sort();
    assert_eq!(keys, [
            "batches", "cards", "goal", "grailNeeds", "grails", "message", "needs", "policy", "qp",
            "stage", "useGrails"
        ]);
}

#[test]
fn starting_needs_a_queue_from_this_device_with_room_to_level() {
    let mut feed = ServantFeed::default();
    assert!(feed.begin("sim").unwrap_err().contains("添加"));
    let set = |feed: &mut ServantFeed, targets| {
        feed.replace_policy(
            InventoryEnhanceSettings {
                targets,
                ..Default::default()
            },
            120,
            false,
        )
    };
    assert!(set(&mut feed, vec![target("甲", 20); 6]).is_err());
    set(&mut feed, vec![target("甲", 80)]).unwrap();
    assert!(feed.begin("sim").unwrap_err().contains("上限"));
    set(&mut feed, vec![target("甲", 20)]).unwrap();
    assert!(feed.begin("other").unwrap_err().contains("其他设备"));
    for goal in [0, 1, 121] {
        assert!(feed.replace_policy(feed.policy.clone(), goal, false).is_err());
    }
    assert_eq!(feed.goal, 120);
    feed.begin("sim").unwrap();
    // Closing the app without a receipt cannot have spent anything.
    assert!(feed.interrupt());
    assert_eq!(feed.stage, FeedStage::Stopped);
}

#[test]
fn the_page_shows_what_the_whole_queue_still_needs() {
    let mut feed = ServantFeed::default();
    assert!(needs(&feed.policy, 120, false).is_none());
    let mut high = target("甲", 109);
    (high.cap, high.remaining) = (110, 8_741_400);
    feed.policy.targets = vec![high.clone(), target("满", 80), high];
    let all = needs(&feed.policy, 120, false).unwrap();
    assert_eq!((all.five_star.cards, all.five_star.batches), (180, 10));
    assert_eq!((all.four_star.cards, all.four_star.batches), (540, 28));
    let lower = needs(&feed.policy, 109, false);
    assert!(lower.is_none(), "nothing to do below the wanted level");
    feed.policy.targets = vec![target("满", 80)];
    assert!(needs(&feed.policy, 120, false).is_none());
}

fn grail(level: u32, next_cap: u32) -> Option<GrailStep> {
    Some(GrailStep {
        level,
        next_cap,
        grails_held: 83,
        coins: 30,
        coins_held: 350,
        qp: 1_000,
        qp_held: 9_000_000,
    })
}

fn capped(name: &str, current: u32, cap: u32) -> EmberTarget {
    let mut t = target(name, current);
    t.cap = cap;
    t
}

#[test]
fn grails_raise_the_cap_until_the_goal_when_they_are_allowed() {
    let mut feed = queue(vec![capped("甲", 109, 110), capped("乙", 60, 70)]);
    (feed.goal, feed.use_grails) = (113, true);
    let mut game = Fake {
        grails: vec![grail(110, 112), grail(112, 114), None],
        ..game(vec![vec![5; 20]; 40])
    };
    drive(&mut feed, &mut game).unwrap();
    // Two caps for 甲, then 乙 is fed to its own cap and cannot be raised.
    assert_eq!(game.raised, [(110, 112), (112, 114)]);
    assert_eq!(game.restored, ["甲", "乙"]);
    assert_eq!(feed.policy.targets[0].current, 113);
    assert_eq!(feed.policy.targets[1].current, 70);
    assert_eq!((feed.grails, feed.stage), (2, FeedStage::Finished));
    assert!(
        feed.message.contains("乙 停在 Lv.70：从者币不够") && feed.message.contains("2 个圣杯"),
        "{}",
        feed.message
    );
    assert_eq!(feed.qp, 100 * u64::from(feed.batches) + 2_000);
}

#[test]
fn no_grail_is_used_without_consent_or_without_embers_to_follow() {
    let mut feed = queue(vec![capped("甲", 109, 110)]);
    let mut without = Fake {
        grails: vec![grail(110, 112)],
        ..game(vec![vec![5; 20]; 9])
    };
    drive(&mut feed, &mut without).unwrap();
    assert!(without.raised.is_empty() && without.stock_checks == 0);
    assert!(feed.message.contains("重新添加"));

    let mut feed = queue(vec![capped("甲", 109, 110)]);
    feed.use_grails = true;
    let mut empty = Fake {
        grails: vec![grail(110, 112)],
        ..game(vec![vec![5; 20]])
    };
    drive(&mut feed, &mut empty).unwrap();
    assert!(empty.raised.is_empty());
    assert!(feed.message.contains("种火已用完"), "{}", feed.message);

    // A capped servant that is not selected any more has no way to its grail.
    let mut feed = queue(vec![capped("甲", 109, 110)]);
    feed.use_grails = true;
    feed.policy.targets[0].current = 110;
    let mut late = Fake {
        grails: vec![grail(110, 112)],
        ..game(vec![vec![5; 20]])
    };
    drive(&mut feed, &mut late).unwrap();
    assert!(late.raised.is_empty() && late.sent.is_empty());
}

#[test]
fn an_unread_grail_is_never_used_twice() {
    let mut feed = queue(vec![capped("甲", 109, 110), target("乙", 20)]);
    feed.use_grails = true;
    let mut game = Fake {
        fail: "grail",
        grails: vec![grail(110, 112), grail(110, 112)],
        ..game(vec![vec![5; 20]; 9])
    };
    let error = drive(&mut feed, &mut game).unwrap_err();
    feed.end(false, error);
    assert_eq!(game.raised.len(), 1);
    assert_eq!(feed.stage, FeedStage::NeedsCheck);
    assert!(feed.message.contains("圣杯转临的结果"));
    assert!(feed.begin("sim").is_err());
    let mut disk = game.saved.last().unwrap().clone();
    assert!(disk.interrupt() && disk.stage == FeedStage::NeedsCheck);
    feed.acknowledge().unwrap();
    assert_eq!(feed.policy.targets.len(), 1);
    assert_eq!(feed.policy.targets[0].servant, "乙");

    // Stopping before the receipt uses none.
    let mut feed = queue(vec![capped("甲", 109, 110)]);
    feed.use_grails = true;
    let mut stopped = Fake {
        grails: vec![grail(110, 112)],
        stop_after: Some(1),
        ..self::game(vec![vec![5; 20]; 9])
    };
    let error = drive(&mut feed, &mut stopped).unwrap_err();
    feed.end(true, error);
    assert!(stopped.raised.is_empty());
    assert_eq!(feed.stage, FeedStage::Stopped);
}

#[test]
fn an_old_queue_does_not_start_to_use_grails() {
    let mut saved = serde_json::to_value(queue(vec![target("甲", 20)])).unwrap();
    for key in ["useGrails", "grails"] {
        saved.as_object_mut().unwrap().remove(key);
    }
    let old: ServantFeed = serde_json::from_value(saved).unwrap();
    assert!(!old.use_grails && old.grails == 0);
    let view = ServantFeedView::from(&old);
    assert_eq!(view.grail_needs.unwrap().grails, 17, "80 to 120, stated before consent");
}

#[test]
fn a_grail_that_was_not_confirmed_leaves_nothing_to_check() {
    let mut feed = queue(vec![capped("甲", 109, 110)]);
    feed.use_grails = true;
    let mut game = Fake {
        fail: "grail not sent",
        grails: vec![grail(110, 112)],
        ..game(vec![vec![5; 20]; 9])
    };
    let error = drive(&mut feed, &mut game).unwrap_err();
    feed.end(false, error);
    assert!(game.raised.is_empty() && feed.grails == 0);
    assert_eq!(feed.stage, FeedStage::Failed);
    assert_eq!(feed.policy.targets[0].servant, "甲", "still in the queue");
    assert!(game.saved.last().unwrap().grail_receipt.is_none());
}

#[test]
fn the_estimate_ends_a_batch_at_every_cap() {
    let mut t = capped("甲", 109, 110);
    t.remaining = 8_741_400;
    let policy = InventoryEnhanceSettings {
        targets: vec![t],
        ..Default::default()
    };
    let to_cap = needs(&policy, 111, false).unwrap().five_star;
    assert_eq!((to_cap.cards, to_cap.batches), (90, 5));
    let past = needs(&policy, 111, true).unwrap().five_star;
    let beyond = need_to_level(110, 111, level_experience(110), 5);
    assert_eq!(past.batches, to_cap.batches + beyond.batches);
    assert_eq!(past.cards, to_cap.cards + beyond.cards);
}

#[test]
fn a_batch_that_was_not_confirmed_keeps_the_servant_and_can_be_started_again() {
    // 2026-12-27: the button was read in a dark moment, the servant had to be added again.
    let mut feed = queue(vec![target("甲", 20)]);
    let mut game = Fake {
        fail: "not sent",
        ..game(vec![vec![5; 20]; 9])
    };
    let error = drive(&mut feed, &mut game).unwrap_err();
    feed.end(false, error);
    assert!(game.sent.is_empty());
    assert_eq!(feed.stage, FeedStage::Failed);
    assert_eq!((feed.batches, feed.cards, feed.qp), (0, 0, 0));
    assert!(game.saved.last().unwrap().receipt.is_none());
    assert_eq!(feed.policy.targets.len(), 1);
    feed.begin("sim").unwrap();
}

#[test]
fn what_the_game_fills_in_is_fed_without_choosing_again() {
    // As at level 112, where a batch is a small part of a level.
    let mut feed = queue(vec![target("甲", 20)]);
    let mut game = Fake {
        autofill: true,
        levels: 0,
        ..game(vec![vec![5; 20]; 4])
    };
    drive(&mut feed, &mut game).unwrap();
    // The first batch, and the look at the end that finds nothing more.
    assert_eq!((game.prepared, game.filled, feed.batches), (2, 3, 4));
    assert_eq!(game.restored, ["甲"]);
    // Every batch still has its own receipt before it is sent.
    assert_eq!(game.saved.iter().filter(|f| f.receipt.is_some()).count(), 4);

    // After a new level, and for the next servant, the cards are chosen again.
    let mut feed = queue(vec![target("甲", 20), target("乙", 20)]);
    feed.goal = 22;
    let mut game = Fake {
        autofill: true,
        ..self::game(vec![vec![5; 20]; 9])
    };
    drive(&mut feed, &mut game).unwrap();
    assert_eq!(game.restored, ["甲", "乙"]);
    assert_eq!((game.prepared, game.filled), (4, 0));

    // The reserve holds for these batches too.
    let mut feed = queue(vec![target("甲", 20)]);
    feed.policy.min_qp_reserve = 9_000;
    let mut poor = Fake {
        autofill: true,
        levels: 0,
        held: 9_150,
        ..self::game(vec![vec![5; 20]; 9])
    };
    assert!(drive(&mut feed, &mut poor).is_err());
    assert_eq!(poor.sent.len(), 1);
}
