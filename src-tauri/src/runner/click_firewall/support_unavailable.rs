//! Dismiss only the single-button CN support replacement notice.
use super::*;
use crate::commands::automation::cn_nav::normalize_cjk_ocr_variants;
use crate::screen::OcrFragment;

fn dismiss_button(rows: &[OcrFragment]) -> Option<Point> {
    if contains_ap_recovery_prompt(rows) || contains_defeat_revive_prompt(rows) {
        return None;
    }
    let mut all = String::new();
    let mut body = String::new();
    let mut button = None;
    for row in rows {
        let text = normalize_cjk_ocr_variants(&row.text);
        let word: String = text.chars().filter(|c| c.is_alphanumeric()).collect();
        all.push_str(&word);
        let r = row.region;
        let p = Point::new(r.x + r.w / 2., r.y + r.h / 2.);
        if (0.18..=0.86).contains(&p.x) && (0.54..=0.88).contains(&p.y) {
            // A complete last line can overlap the button band. Never
            // exempt an action or an ambiguous second label there.
            if p.y <= 0.62
                && row.ocr_confidence >= 0.85
                && is_support_notice(&word)
                && ![
                    "决定",
                    "开始",
                    "使用",
                    "购买",
                    "交换",
                    "兑换",
                    "是",
                    "否",
                    "继续战斗",
                    "撤退",
                    "重试",
                    "关闭",
                    "确定",
                    "确认",
                ]
                .iter()
                .any(|label| word.contains(label))
            {
                body.push_str(&word);
                continue;
            }
            // Every other label in the controls area vetoes the tap, even
            // an uncertain second button or an unrecognized action.
            let label: String = text.chars().filter(|c| !c.is_whitespace()).collect();
            if button.is_some()
                || !(0.35..=0.65).contains(&p.x)
                || !(row.ocr_confidence >= 0.90)
                || !matches!(label.as_str(), "关闭" | "确认" | "确定")
            {
                return None;
            }
            button = Some(p);
        } else if (0.16..=0.62).contains(&p.y) && row.ocr_confidence >= 0.85 {
            body.push_str(&word);
        }
    }
    let all = all.to_uppercase();
    if network_retry::FORBIDDEN.iter().any(|w| all.contains(w)) {
        return None;
    }
    button.filter(|_| is_support_notice(&body))
}

fn is_support_notice(body: &str) -> bool {
    let support = body.contains("助战") || (body.contains("支援") && body.contains("从者"));
    let changed = [
        "取消",
        "变更",
        "更新",
        "更改",
        "变动",
        "失效",
        "不存在",
        "已删除",
        "已移除",
        "无法选择",
        "不可选择",
        "不能选择",
        "无法出击",
        "重新选择",
        "编成已",
        "好友状态",
    ]
    .iter()
    .any(|w| body.contains(w));
    support && changed
}

fn eligible(server: Server, screen: Screen, count: u32, selected: bool, last: Screen) -> bool {
    server == Server::Cn
        && screen == Screen::Unknown
        && count >= 2
        && count % 2 == 0
        && (selected || last == Screen::SupportSelect)
}

impl Runner {
    pub(in crate::runner) fn handle_support_unavailable(
        &mut self,
        screen: Screen,
        last: Screen,
        count: u32,
        dismissed: &mut u8,
    ) -> AutomationResult<NetworkRetryAction> {
        if !eligible(self.server, screen, count, self.support_selected, last)
            || self.resume_pending()
        {
            return Ok(NetworkRetryAction::NoMatch);
        }
        let action =
            self.touch
                .try_dialog(self.io.port(), &self.cancel, *dismissed >= 5, |frame| {
                    Ok(dismiss_button(
                        &frame.ocr_with_min_score(DIALOG_AREA, 0.0)?.fragments,
                    ))
                })?;
        match action {
            NetworkRetryAction::Exhausted => {
                return Err("助战已连续取消或变更 5 次，请核对助战列表后重试".into())
            }
            NetworkRetryAction::Tapped => {
                *dismissed += 1;
                self.support_selected = false;
                self.support_selected_at = None;
                self.support_scroll_count = 0;
                self.emit(
                    "Unknown",
                    "检测到助战已取消或变更弹窗，已关闭并重新选择助战",
                );
            }
            _ => {}
        }
        Ok(action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(text: &str, y: f64, score: f64) -> OcrFragment {
        OcrFragment {
            text: text.into(),
            ocr_confidence: score,
            region: NormRect {
                x: 0.45,
                y,
                w: 0.1,
                h: 0.04,
            },
        }
    }
    #[test]
    fn only_one_verified_safe_dismissal_in_context() {
        for (text, label) in [
            ("所选助战从者已取消", "关闭"),
            ("助战从者信息已变更，请重新选择", "确定"),
            ("无法选择该助战从者", "确认"),
            ("支援从者已失效", "关闭"),
        ] {
            let body = || row(text, 0.32, 0.85);
            let button = || row(label, 0.72, 0.90);
            assert!(dismiss_button(&[body(), button()]).is_some());
            assert!(dismiss_button(&[row(text, 0.56, 0.90), button()]).is_some());
            assert!(dismiss_button(&[row("助战已变更任务开始", 0.56, 0.90), button()]).is_none());
            for word in network_retry::FORBIDDEN {
                assert!(
                    dismiss_button(&[body(), button(), row(word, 0.4, 0.)]).is_none(),
                    "{word}"
                );
            }
            for action in [
                "关闭",
                "任务开始",
                "决定",
                "使用",
                "重试",
                "是",
                "否",
                "取消",
            ] {
                assert!(dismiss_button(&[body(), button(), row(action, 0.68, 0.1)]).is_none());
            }
            assert!(dismiss_button(&[body(), row(label, 0.72, 0.89)]).is_none());
            assert!(dismiss_button(&[row(text, 0.32, 0.84), button()]).is_none());
            assert!(dismiss_button(&[row("情报已更新", 0.32, 1.), button()]).is_none());
        }
        assert!(!eligible(
            Server::Cn,
            Screen::Unknown,
            2,
            false,
            Screen::Battle
        ));
        assert!(!eligible(
            Server::Cn,
            Screen::Unknown,
            1,
            true,
            Screen::SupportSelect
        ));
        assert!(eligible(
            Server::Cn,
            Screen::Unknown,
            2,
            false,
            Screen::SupportSelect
        ));
    }
}
