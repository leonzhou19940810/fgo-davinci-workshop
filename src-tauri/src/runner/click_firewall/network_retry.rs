//! CN connection dialogs authorize only their own exact retry button.
//! The ordinary dialog check would request another OCR frame, so do its
//! resource checks here on the same full-area read that supplies the target.
use super::*;
use crate::commands::automation::cn_nav::normalize_cjk_ocr_variants;
use crate::screen::OcrFragment;

pub(super) const FORBIDDEN: &[&str] = &[
    "圣晶石",
    "令咒",
    "灵脉石",
    "苹果",
    "果实",
    "树苗",
    "AP",
    "体力",
    "行动力",
    "续关",
    "继续战斗",
    "是否继续",
    "复活",
    "败北",
    "战败",
    "战斗失败",
    "全灭",
    "撤退",
    "放弃",
    "购买",
    "消耗",
    "消费",
    "使用道具",
    "自动使用设定",
    "维护",
    "数据更新",
    "版本更新",
    "重新下载",
    "下载数据",
    "更新数据",
    "其他设备",
    "异地登录",
    "账号",
    "帐号",
    "封禁",
    "日付",
    "日期变更",
    "日期已变更",
    "返回标题重新登录",
    "新版本",
];

fn network_retry_button(rows: &[OcrFragment]) -> Option<Point> {
    if contains_ap_recovery_prompt(rows) || contains_defeat_revive_prompt(rows) {
        return None;
    }
    let mut all = String::new();
    let mut body = String::new();
    let mut retry = None;
    let mut companion = false;
    for row in rows {
        let text = normalize_cjk_ocr_variants(&row.text);
        // Include even zero-score fragments and join split danger words.
        let word: String = text.chars().filter(|c| c.is_alphanumeric()).collect();
        all.push_str(&word);
        let r = row.region;
        let center = Point::new(r.x + r.w * 0.5, r.y + r.h * 0.5);
        let in_body = (0.16..=0.62).contains(&center.y) && row.ocr_confidence >= 0.85;
        if (0.18..=0.86).contains(&center.x)
            && (0.54..=0.88).contains(&center.y)
            && row.ocr_confidence >= 0.50
        {
            let label: String = text.chars().filter(|c| !c.is_whitespace()).collect();
            match label.as_str() {
                "重试" => {
                    if retry.is_some()
                        || row.ocr_confidence < 0.90
                        || !(0.25..=0.85).contains(&center.x)
                    {
                        return None;
                    }
                    retry = Some(center);
                    continue;
                }
                "返回标题" | "回到标题" | "取消" | "关闭" => {
                    if companion {
                        return None;
                    }
                    companion = true;
                    continue;
                }
                // The upper edge of the button band overlaps the last line of text.
                _ if in_body => {
                    if matches!(
                        word.as_str(),
                        "决定"
                            | "确定"
                            | "确认"
                            | "开始"
                            | "开启"
                            | "使用"
                            | "购买"
                            | "交换"
                            | "兑换"
                            | "是"
                            | "否"
                            | "继续战斗"
                            | "任务开始"
                            | "撤退"
                            | "重试"
                    ) {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        if in_body {
            body.push_str(&word);
        }
    }
    let point = retry?;
    let all = all.to_uppercase();
    if FORBIDDEN.iter().any(|word| all.contains(word)) {
        return None;
    }
    let network = ["网络", "通信", "服务器", "连线"]
        .iter()
        .any(|w| body.contains(w));
    let failure = [
        "失败",
        "超时",
        "错误",
        "异常",
        "中断",
        "断开",
        "不佳",
        "无法连接",
        "连接不到",
        "请重试",
        "再次尝试",
    ]
    .iter()
    .any(|w| body.contains(w));
    (body.contains("连接超时") || (network && failure)).then_some(point)
}

fn scan(port: &mut dyn io::DialogStream) -> io::Reading<Option<Point>> {
    let result = port.ocr_with_min_score(DIALOG_AREA, 0.0)?;
    Ok(network_retry_button(&result.fragments))
}

// A fresh frame ID alone cannot distinguish an unchanged dialog over an
// animated background from a different Unknown dialog. Sample the body and
// both halves of the label on the OCR frame and again just before dispatch.
fn dialog_luma(cv: &mut dyn io::DialogStream, point: Point) -> io::Reading<[f64; 3]> {
    let label = |x| NormRect {
        x,
        y: point.y - 0.025,
        w: 0.035,
        h: 0.05,
    };
    Ok([
        cv.luma(NormRect {
            x: 0.3,
            y: 0.25,
            w: 0.4,
            h: 0.27,
        })?,
        cv.luma(label(point.x - 0.035))?,
        cv.luma(label(point.x))?,
    ])
}

fn same_dialog(screen: Screen, before: [f64; 3], after: [f64; 3]) -> bool {
    // Allow a couple of grayscale levels of video compression noise.
    screen == Screen::Unknown
        && before
            .into_iter()
            .zip(after)
            .all(|(a, b)| (a - b).abs() <= 2.0)
}

// A static reply already compares the OCR frame with the live decoder
// head. If it advanced, allow one non-OCR verification, then require that
// exact verified frame to remain at the head after releasing the snapshot.
fn still_current(
    stream: &mut dyn io::DialogStream,
    id: u64,
    point: Point,
    before: [f64; 3],
) -> bool {
    let mut verified = false;
    let newer = stream.read_frame(Some(id), &mut |frame| {
        let screen = frame.screen()?;
        verified =
            screen == Screen::Unknown && same_dialog(screen, before, dialog_luma(frame, point)?);
        Ok(())
    });
    match newer {
        Ok(None) => true,
        Ok(Some(next)) if next > id && verified => {
            matches!(stream.read_frame(Some(next), &mut |_| Ok(())), Ok(None))
        }
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::runner) enum NetworkRetryAction {
    NoMatch,
    Reobserve,
    Tapped,
    Exhausted,
}

impl ClickFirewall {
    pub(in crate::runner) fn try_network_retry(
        &mut self,
        port: &mut dyn io::ObservationPort,
        cancel: &AtomicBool,
        exhausted: bool,
    ) -> AutomationResult<NetworkRetryAction> {
        self.try_dialog(port, cancel, exhausted, scan)
    }

    pub(super) fn try_dialog(
        &mut self,
        port: &mut dyn io::ObservationPort,
        cancel: &AtomicBool,
        exhausted: bool,
        scan: fn(&mut dyn io::DialogStream) -> io::Reading<Option<Point>>,
    ) -> AutomationResult<NetworkRetryAction> {
        use NetworkRetryAction::*;
        if !self.cn || self.last_screen != Some(Screen::Unknown) || cancel.load(Ordering::Acquire) {
            return Ok(NoMatch);
        }
        let Some(stream) = port.dialog_stream() else {
            return Ok(NoMatch);
        };
        let mut candidate = None;
        let mut luma = None;
        let snapshot = stream.read_frame(None, &mut |frame| {
            candidate = scan(frame)?;
            if let Some(point) = candidate {
                if !cancel.load(Ordering::Acquire) && frame.screen()? == Screen::Unknown {
                    luma = Some(dialog_luma(frame, point)?);
                }
            }
            Ok(())
        });
        let Some(point) = candidate else {
            // Only errors *before* a match are ordinary recoverable misses.
            let _ = snapshot.recoverable()?;
            return Ok(NoMatch);
        };
        let (Ok(Some(id)), Some(before)) = (snapshot, luma) else {
            return Ok(Reobserve);
        };
        if id == 0
            || cancel.load(Ordering::Acquire)
            || !still_current(stream, id, point, before)
            || cancel.load(Ordering::Acquire)
        {
            return Ok(Reobserve);
        }
        if exhausted {
            return Ok(Exhausted);
        }
        self.send_if_active(cancel, Gesture::Tap(point))?;
        Ok(Tapped)
    }
}

#[cfg(test)]
#[path = "network_retry_tests.rs"]
mod tests;
