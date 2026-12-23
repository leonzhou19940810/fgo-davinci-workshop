//! Read-only inventory diagnostics are shared across activity entry and
//! battle repeats. A generic capacity word can never authorize an input.
use super::*;
use crate::runner::click_firewall::Gesture;
use crate::screen::OcrFragment;

// Broad veto used by free summons. In battle we also require a subject,
// a complete capacity statement, and a uniquely verified close control.
pub(crate) const FULL: &[&str] = &[
    "从者数已超上限",
    "数已超上限",
    "超过上限",
    "持有数已达上限",
    "超过持有上限",
    "持有上限",
    "灵基保管室",
    "仓库已满",
];

pub(crate) const AREA: NormRect = NormRect {
    x: 0.12,
    y: 0.10,
    w: 0.76,
    h: 0.82,
};
pub(crate) const PAUSED: &str = "仓库容量不足，已暂停";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Servant,
    CraftEssence,
    CommandCode,
    Uncertain,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Warning {
    pub(crate) kind: Kind,
    close: Option<Point>,
}
impl Warning {
    pub(crate) fn message(self) -> String {
        let detail = match self.kind {
            Kind::Servant => "请清理从者背包，或在手动编队出击中设置满仓自动强化",
            Kind::CraftEssence => "请手动清理概念礼装",
            Kind::CommandCode => "请手动清理指令纹章",
            Kind::Uncertain => "仓库类别或弹窗信息不明确，请手动核对",
        };
        format!("{PAUSED}。{detail}")
    }
    pub(crate) fn close(self, authorized: bool) -> Result<Point, String> {
        if self.kind != Kind::Servant || !authorized {
            return Err(self.message());
        }
        self.close
            .ok_or_else(|| format!("{PAUSED}。未能核实唯一的关闭按钮，请手动核对"))
    }
    pub(crate) fn same(self, other: Self) -> bool {
        self.kind == other.kind
            && matches!((self.close,other.close),
            (Some(a),Some(b)) if (a.x-b.x).abs() <= 0.012 && (a.y-b.y).abs() <= 0.012)
    }
}

fn compact(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).collect()
}

const LIMITS: &[&str] = &[
    "数已超上限",
    "数超上限",
    "数已超过上限",
    "数超过上限",
    "已超上限",
    "已超过上限",
    "持有数已达上限",
    "持有数已达到上限",
    "持有数达到上限",
    "持有数超过上限",
    "持有数已超过上限",
    "超过持有上限",
    "已达持有上限",
    "已达到持有上限",
    "仓库已满",
    "背包已满",
    "数已达上限",
    "数已达到上限",
    "持有量已达上限",
    "持有量已达到上限",
];

pub(crate) fn classify(rows: &[OcrFragment]) -> Option<Warning> {
    let mut body = vec![];
    let mut buttons = vec![];
    let mut all = String::new();
    for row in rows {
        let r = row.region;
        let center = Point::new(r.x + r.w * 0.5, r.y + r.h * 0.5);
        if !(0.14..=0.86).contains(&center.x)
            || !(0.12..=0.90).contains(&center.y)
            || !(0.0..=1.0).contains(&r.w)
            || !(0.0..=0.20).contains(&r.h)
            || r.w == 0.0
            || r.h == 0.0
        {
            continue;
        }
        let text = compact(&row.text);
        all.push_str(&text);
        if text == "关闭" {
            buttons.push((center, row.ocr_confidence));
        } else if center.y <= 0.67 && !text.is_empty() {
            body.push((r, text, row.ocr_confidence));
        }
    }
    // Expiring pod notices, storage links and other inventory types in a
    // page behind a dialog are never permission to select a servant.
    if !all.contains("上") && !all.contains("已满") {
        return None;
    }
    body.sort_by(|a, b| a.0.y.total_cmp(&b.0.y));
    let mut lines: Vec<Vec<_>> = vec![];
    for item in body {
        if lines
            .last()
            .is_none_or(|line: &Vec<(NormRect, String, f64)>| {
                let first = line[0].0;
                (item.0.y + item.0.h / 2.0 - first.y - first.h / 2.0).abs() > 0.020
            })
        {
            lines.push(vec![]);
        }
        lines.last_mut()?.push(item);
    }
    let mut evidence = vec![];
    let mut ordered = Vec::new();
    for mut line in lines {
        line.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
        ordered.extend(line);
    }
    for i in 0..ordered.len() {
        if !["从者", "概念礼装", "指令纹章", "从", "概", "指"]
            .iter()
            .any(|word| ordered[i].1.contains(word))
        {
            continue;
        }
        let before = evidence.len();
        let mut words = String::new();
        let mut reliable = true;
        for j in i..(i + 5).min(ordered.len()) {
            let (r, text, score) = &ordered[j];
            if j > i {
                let last = ordered[j - 1].0;
                let same_row = (last.y + last.h / 2.0 - r.y - r.h / 2.0).abs() <= 0.020;
                if (same_row && r.x - last.x - last.w > 0.045)
                    || (!same_row && (r.y - last.y - last.h > 0.05 || j > i + 2))
                {
                    break;
                }
            }
            words.push_str(text);
            reliable &= (0.90..=1.0).contains(score);
            for (subject, kind) in [
                ("从者", Kind::Servant),
                ("概念礼装", Kind::CraftEssence),
                ("指令纹章", Kind::CommandCode),
            ] {
                let Some((_, after)) = words.split_once(subject) else {
                    continue;
                };
                let after = after.strip_prefix('的').unwrap_or(after);
                if LIMITS.iter().any(|limit| after.starts_with(limit)) {
                    evidence.push(if reliable { kind } else { Kind::Uncertain });
                }
            }
            if evidence.len() != before {
                break;
            }
        }
    }
    let mut kind = *evidence.first()?;
    if evidence.iter().any(|k| *k != kind)
        || [
            "圣晶石",
            "令咒",
            "恢复AP",
            "AP恢复",
            "购买",
            "网络错误",
            "通信错误",
            "风暴罐超过持有上限",
            "是否消耗",
        ]
        .iter()
        .any(|word| all.contains(word))
        || (kind == Kind::Servant && (all.contains("概念礼装") || all.contains("指令纹章")))
    {
        kind = Kind::Uncertain;
    }
    let close = match buttons.as_slice() {
        [(p, score)]
            if (0.92..=1.0).contains(score)
                && (0.20..=0.80).contains(&p.x)
                && (0.60..=0.89).contains(&p.y) =>
        {
            Some(*p)
        }
        _ => None,
    };
    Some(Warning { kind, close })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::runner) enum Trigger {
    Repeat,
    Raid,
}
#[derive(Clone, Copy)]
pub(in crate::runner) struct Probe {
    trigger: Trigger,
    armed: Instant,
    last: Option<Instant>,
}

// The battle counter can show through the CN capacity dialog. Check the
// attack button again on each frozen frame used to authorize a close.
fn may_show_warning(
    port: &mut (impl io::ObservationPort + ?Sized),
    screen: Screen,
) -> io::Reading<bool> {
    Ok(match screen {
        Screen::Unknown | Screen::BattleResultContinue => true,
        Screen::Battle => !port.element(BATTLE_SCREEN, ATTACK_BUTTON_ELEMENT)?.found,
        _ => false,
    })
}

fn read_warning(port: &mut dyn io::ObservationPort) -> io::Reading<Option<(u64, Warning)>> {
    let Some(stream) = port.dialog_stream() else {
        return Ok(None);
    };
    let mut warning = None;
    let id = stream.read_frame(None, &mut |frame| {
        let screen = frame.screen()?;
        if may_show_warning(frame, screen)? {
            warning = classify(&frame.ocr(AREA)?.fragments);
        }
        Ok(())
    })?;
    Ok(id.zip(warning))
}

impl Runner {
    pub(in crate::runner) fn arm_inventory_check(&mut self, trigger: Trigger) {
        if self.server == Server::Cn
            && (self.io.app().is_some()
                || self.config.inventory_enhance
                || self.config.scheduler_zero_spend)
        {
            self.inventory_check = Some(Probe {
                trigger,
                armed: self.clock.now(),
                last: None,
            });
        }
    }

    pub(in crate::runner) fn poll_inventory_check(
        &mut self,
        screen: Screen,
    ) -> AutomationResult<GuardedPoll> {
        // A first raid entry can transfer directly to the AP dialog before
        // the game checks capacity. Keep watching after the authorized refill.
        if self.inventory_check.is_none() && screen == Screen::APRecovery && self.bound_cn_raid() {
            self.arm_inventory_check(Trigger::Raid);
        }
        let Some(mut probe) = self.inventory_check else {
            return Ok(GuardedPoll::Proceed);
        };
        if screen == Screen::APRecovery {
            probe.armed = self.clock.now();
            probe.last = None;
            self.inventory_check = Some(probe);
            return Ok(GuardedPoll::Proceed);
        }
        if !may_show_warning(self.io.port(), screen)? {
            self.inventory_check = None;
            return Ok(GuardedPoll::Proceed);
        }
        if self.clock.elapsed(probe.armed) < Duration::from_millis(320) {
            return Ok(GuardedPoll::Reobserve);
        }
        if probe
            .last
            .is_some_and(|t| self.clock.elapsed(t) < Duration::from_millis(550))
        {
            return Ok(GuardedPoll::Proceed);
        }
        probe.last = Some(self.clock.now());
        self.inventory_check = Some(probe);
        let Some((id, warning)) = read_warning(self.io.port())? else {
            return Ok(GuardedPoll::Proceed);
        };
        let enabled = self.config.inventory_enhance
            && !self.config.scheduler_zero_spend
            && self.config.maintenance_id.is_some()
            && self.bond_route.is_some()
            && !self.is_cancelled()
            && !self.should_stop_after_current();
        let point = warning.close(enabled)?;
        let stop = &self.stop_after_current;
        let mut verified_frame = id;
        let closed =
            self.touch
                .dispatch_if(self.io.port(), &self.cancel, Gesture::Tap(point), |port| {
                    let proof = read_warning(port)?;
                    let Some((fresh, next)) = proof else {
                        return Ok(false);
                    };
                    verified_frame = fresh;
                    Ok(!stop.load(Ordering::Acquire) && fresh > id && warning.same(next))
                })?;
        if !closed {
            return Err(format!("{PAUSED}。未能在新画面再次确认从者背包已满，未点击").into());
        }
        if probe.trigger == Trigger::Repeat {
            self.exit_inventory_result(verified_frame)?;
        }
        if self.is_cancelled() || self.should_stop_after_current() {
            return Ok(GuardedPoll::Stop(None));
        }
        if let Some(app) = self.io.app() {
            crate::commands::automation::cn_battle_maintenance::request_inventory_enhance(
                app,
                &self.config,
                self.completed_mission_runs,
                &self.ap_recovery_usage,
            )?;
        }
        self.inventory_check = None;
        self.transition_lifecycle(RunnerLifecycleEvent::Finished);
        Ok(GuardedPoll::Stop(Some((
            "BattleMaintenance",
            "从者背包已满，正在准备强化",
        ))))
    }

    fn exit_inventory_result(&mut self, after: u64) -> AutomationResult<()> {
        let started = self.clock.now();
        while self.clock.elapsed(started) < Duration::from_secs(5) {
            self.clock.sleep(ACTION_DELAY);
            if self.is_cancelled() || self.should_stop_after_current() {
                return Err("已停止，未继续强化".into());
            }
            if self.io.port().screen()? != Screen::BattleResultContinue {
                continue;
            }
            let stop = &self.stop_after_current;
            let exited = self.touch.dispatch_if(
                self.io.port(),
                &self.cancel,
                Gesture::Tap(BATTLE_RESULT_CONTINUE_STOP),
                |port| {
                    let Some(stream) = port.dialog_stream() else {
                        return Ok(false);
                    };
                    let mut clear = false;
                    let id = stream.read_frame(None, &mut |frame| {
                        if frame.screen()? == Screen::BattleResultContinue {
                            let rows = frame.ocr(AREA)?.fragments;
                            clear = confirmed_continue_exit(&rows);
                        }
                        Ok(())
                    })?;
                    Ok(id.is_some_and(|id| id > after) && clear && !stop.load(Ordering::Acquire))
                },
            )?;
            if exited {
                self.clock.sleep(ACTION_DELAY);
                return Ok(());
            }
        }
        Err("未能核实退出结算页，未开始强化".into())
    }
}

fn confirmed_continue_exit(rows: &[OcrFragment]) -> bool {
    if classify(rows).is_some() {
        return false;
    }
    let matches = |text: &str, at: Point| {
        rows.iter().any(|r| {
            let center = Point::new(r.region.x + r.region.w / 2.0, r.region.y + r.region.h / 2.0);
            compact(&r.text) == text
                && (0.90..=1.0).contains(&r.ocr_confidence)
                && (center.x - at.x).abs() < 0.065
                && (center.y - at.y).abs() < 0.06
        })
    };
    matches("关闭", BATTLE_RESULT_CONTINUE_STOP)
        && matches("连续出击", BATTLE_RESULT_CONTINUE_REPEAT)
}

#[cfg(test)]
mod tests;
