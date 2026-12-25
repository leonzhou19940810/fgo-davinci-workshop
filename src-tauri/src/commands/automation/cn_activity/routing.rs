//! Pure activity navigation transitions.

use super::*;

impl RouteState {
    pub(super) fn next(
        &mut self,
        v: &View,
        q: &ActivityQuest,
        enter: bool,
    ) -> Result<Action, String> {
        let grand_list = grand_difficulty_list(&v.rows);
        if q.kind != "raid"
            && (v.support || v.terminal || v.grand || grand_list || v.leave.is_some())
        {
            self.unrecognized = 0;
        }
        if v.support {
            return if self.sent.is_some() {
                Ok(Action::Arrived)
            } else {
                Err("当前已在助战页，无法从该页核对活动身份，请返回活动目录定位".into())
            };
        }
        if q.kind == "raid" {
            if self.sent.is_some() {
                return Ok(Action::Wait);
            }
            return match raid_preflight(v, q)? {
                RaidList::Target(point) if self.wait_until_scroll_settled(point.y) => {
                    Ok(Action::Wait)
                }
                RaidList::Target(point) if enter => Ok(Action::EnterRow(point)),
                // Both battle and scheduler still owe a single row submission.
                RaidList::Target(_) => Ok(Action::Quote(ActivityPreview {
                    confirmation_required: true,
                    ..preview(q, false)
                })),
                RaidList::WrongAp => Err("柱子战 AP 与目标不一致，未点击关卡".into()),
                RaidList::Defeated => Err(RAID_DEPLETED.into()),
                RaidList::Siblings(key) => {
                    self.unrecognized = 0;
                    self.scroll(key).map_err(|_| RAID_DEPLETED.into())
                }
                RaidList::Outside if self.unrecognized >= 10 => {
                    Err("请先在游戏中打开目标空想树的关卡列表，或在关卡资料定位后重试".into())
                }
                RaidList::NeedsTierEvidence | RaidList::Unreadable | RaidList::Outside => {
                    self.pending_scroll_target_y = None;
                    self.unrecognized += 1;
                    if self.unrecognized > 10 {
                        Err(format!(
                            "柱子战标题、难度顺序或 AP 无法核实，请检查弹窗和目标列表（诊断：{}）",
                            raid_failure_reason(q, v)
                        ))
                    } else {
                        Ok(Action::Wait)
                    }
                }
            };
        }
        match cost_checked(&v.rows, q, enter) {
            Ok(Some(quote)) => {
                self.unrecognized = 0;
                self.cost_read_retries = 0;
                if self.sent == Some(Sent::Confirmation) {
                    return Ok(Action::Wait);
                }
                if !enter {
                    return Ok(Action::Quote(quote));
                }
                return Ok(Action::Confirm(
                    quote
                        .confirm_point
                        .ok_or("未能确认任务开始按钮，请重新核对入场费用")?,
                    quote.storm_pods,
                ));
            }
            Ok(None) => {
                self.cost_read_retries = 0;
            }
            Err(CostReadError::ConfirmedMismatch(err)) => {
                self.cost_read_retries = 0;
                return Err(err);
            }
            Err(CostReadError::Unreadable(err)) => {
                // Fast scrcpy capture right after tapping a quest row can catch
                // the Unity confirmation modal mid-fade-in while background list
                // text still bleeds into the cost rows. Wait up to 4 strictly-newer
                // frames for the modal to settle; never click while unreadable.
                self.unrecognized = 0;
                if self.cost_read_retries < 4 {
                    self.cost_read_retries += 1;
                    return Ok(Action::Wait);
                }
                return Err(err);
            }
        }
        if self.sent.is_some() {
            return Ok(Action::Wait);
        }
        let key = v
            .rows
            .iter()
            .filter(|r| r.ocr_confidence >= 0.85)
            .map(|r| format!("{}:{}", canonical(&r.text), (r.region.y * 40.).round()))
            .collect::<Vec<_>>()
            .join("|");
        if self.clicked.as_ref() == Some(&key) {
            self.unchanged += 1;
            if self.unchanged > 10 {
                return Err("活动菜单未切换，请核对游戏画面后重试".into());
            }
            return Ok(Action::Wait);
        }
        self.unchanged = 0;
        let point = unique(&v.rows, &q.title, area(0.47, 0.12, 0.47, 0.77));
        if let Some(point) = point {
            // Right after scrolling a list, verify the target row's vertical
            // position is stationary across two consecutive frames before
            // tapping, so residual scroll inertia can never slide an adjacent
            // quest (such as 5 AP `冠位认定战`) under the tap coordinate.
            if self.wait_until_scroll_settled(point.y) {
                return Ok(Action::Wait);
            }
            self.reset_scroll_search();
            self.clicked = Some(key);
            return Ok(Action::Tap(point));
        }
        if let Some(point) = v.leave {
            self.reset_scroll_search();
            self.clicked = Some(key);
            return Ok(Action::Tap(point));
        }
        if v.terminal {
            if let Some(point) = terminal_grand_entry(&v.rows) {
                if self.wait_until_scroll_settled(point.y) {
                    return Ok(Action::Wait);
                }
                self.reset_scroll_search();
                self.clicked = Some(key);
                return Ok(Action::Tap(point));
            }
            return self.scroll(key);
        }
        if v.grand || grand_list {
            if let Some(challenge) = unique(&v.rows, "挑战", area(0.65, 0.7, 0.3, 0.18)) {
                let class = q.war.lines().last().ok_or("活动目录缺少职阶")?;
                if selected_grand_class(&v.rows, class) {
                    self.reset_scroll_search();
                    self.clicked = Some(key);
                    return Ok(Action::Tap(challenge));
                }
                return self.grand_arrow(v, key);
            }
            let target_class = q.war.lines().last().unwrap_or("");
            let is_target_class = v.rows.iter().any(|r| {
                r.ocr_confidence >= 0.85
                    && is_grand_list_row_text(&r.text)
                    && matches_grand_class_text(&r.text, target_class)
            });
            if is_target_class {
                return self.scroll(key);
            }
            if let Some(back) = v.back {
                self.reset_scroll_search();
                self.clicked = Some(key);
                return Ok(Action::Tap(back));
            }
        }
        // Android can return a loading/animation frame after a verified menu tap.
        // Do not turn that transient absence into a failed navigation or a second tap.
        self.unrecognized += 1;
        if self.unrecognized <= 10 {
            return Ok(Action::Wait);
        }
        Err("未能核对活动入口，请从终端或已定位的活动列表重试".into())
    }
    fn grand_arrow(&mut self, v: &View, key: String) -> Result<Action, String> {
        const MISSING: &str = "冠位职阶轮播未找到目标职阶，请核对开放进度";
        let repeated = self.seen.contains(&key);
        if repeated && self.upward {
            return Err(MISSING.into());
        }
        let mut upward = self.upward || repeated;
        let arrow = match (if upward { v.up } else { v.down }, v.up, v.down) {
            (Some(point), _, _) => point,
            (None, None, None) if self.grand_arrow_waits >= 4 => {
                return Err("未能核对戴冠职阶轮播按钮".into());
            }
            (None, Some(point), _) if self.grand_arrow_waits >= 2 => {
                upward = true;
                point
            }
            (None, _, Some(_)) if self.grand_arrow_waits >= 2 => return Err(MISSING.into()),
            _ => {
                self.grand_arrow_waits += 1;
                return Ok(Action::Wait);
            }
        };
        if upward != self.upward {
            self.upward = upward;
            self.seen.clear();
        }
        self.grand_arrow_waits = 0;
        self.seen.push(key.clone());
        self.clicked = Some(key);
        Ok(Action::Tap(arrow))
    }

    fn wait_until_scroll_settled(&mut self, y: f64) -> bool {
        if !self.just_scrolled {
            return false;
        }
        let settled = self
            .pending_scroll_target_y
            .is_some_and(|prev_y| (prev_y - y).abs() <= 0.015);
        if !settled {
            self.pending_scroll_target_y = Some(y);
            return true;
        }
        self.just_scrolled = false;
        self.pending_scroll_target_y = None;
        false
    }
    pub(super) fn reset_scroll_search(&mut self) {
        self.upward = false;
        self.grand_arrow_waits = 0;
        self.scrolls = 0;
        self.seen.clear();
        self.just_scrolled = false;
        self.pending_scroll_target_y = None;
    }
    pub(super) fn scroll(&mut self, key: String) -> Result<Action, String> {
        if self.seen.contains(&key) || self.scrolls >= 28 {
            if self.upward {
                return Err("当前活动列表未找到原关卡，请核对开放进度".into());
            }
            self.upward = true;
            self.seen.clear();
            self.scrolls = 0;
        }
        self.seen.push(key);
        self.scrolls += 1;
        self.just_scrolled = true;
        self.pending_scroll_target_y = None;
        Ok(Action::Scroll(self.upward))
    }
}
