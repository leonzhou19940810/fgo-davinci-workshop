//! The game may fetch data between the support page and the battle. The screen
//! is black but for a progress bar, and can take longer than any battle load.
use super::*;
use crate::screen::OcrFragment;

const PROBE_EVERY: Duration = Duration::from_secs(10);
/// While downloading, to notice the end soon.
const PROBE_AGAIN: Duration = Duration::from_secs(3);
/// A slow line pauses for minutes. Only a bar that never moves is given up.
const STALLED_AFTER: Duration = Duration::from_secs(10 * 60);
const PROGRESS_AREA: NormRect = NormRect {
    x: 0.0,
    y: 0.86,
    w: 0.42,
    h: 0.10,
};

#[derive(Default)]
pub(super) struct DownloadWatch {
    probed_at: Option<Instant>,
    /// The last amount read, and when it was first seen. A look that misses the
    /// amount does not start the ten minutes again.
    progress: Option<(String, Instant)>,
    /// Looks left to miss before the download counts as over.
    showing: u8,
}

#[derive(Debug, PartialEq, Eq)]
enum Download {
    Going,
    Stalled,
}

impl DownloadWatch {
    /// The first probe waits as long as the others, so an ordinary load reads nothing.
    fn due(&mut self, now: Instant) -> bool {
        let last = *self.probed_at.get_or_insert(now);
        let every = if self.showing > 0 {
            PROBE_AGAIN
        } else {
            PROBE_EVERY
        };
        if now.saturating_duration_since(last) < every {
            return false;
        }
        self.probed_at = Some(now);
        true
    }

    fn missed(&mut self) -> bool {
        self.showing = self.showing.saturating_sub(1);
        self.showing > 0
    }

    fn observe(&mut self, amount: &str, now: Instant) -> Download {
        self.showing = 2;
        match &self.progress {
            Some((seen, since)) if seen == amount => {
                if now.saturating_duration_since(*since) >= STALLED_AFTER {
                    return Download::Stalled;
                }
            }
            _ => self.progress = Some((amount.to_owned(), now)),
        }
        Download::Going
    }
}

/// `26.28MB/72.42MB` beside `下载中`. The speed, `0.00B/秒`, is not an amount.
fn downloaded(rows: &[OcrFragment]) -> Option<String> {
    let texts: Vec<String> = rows
        .iter()
        .map(|r| {
            crate::commands::automation::cn_nav::normalize_cjk_ocr_variants(&r.text)
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>()
                .to_uppercase()
        })
        .collect();
    if !texts.iter().any(|t| t.contains("下载")) {
        return None;
    }
    let number = |c: &char| c.is_ascii_digit() || *c == '.';
    texts.iter().find_map(|text| {
        text.match_indices("B/").find_map(|(at, _)| {
            let left = text[..at].trim_end_matches(['K', 'M', 'G']);
            let done: String = left.chars().rev().take_while(number).collect();
            let total: String = text[at + 2..].chars().take_while(number).collect();
            (!done.is_empty() && !total.is_empty()).then(|| {
                let done: String = done.chars().rev().collect();
                format!("{done}{}B/{total}", &text[left.len()..at])
            })
        })
    })
}

impl Runner {
    /// True when the game is downloading. Every wait for the battle starts over,
    /// and the raid opening is not tapped through until a look finds no download.
    pub(super) fn wait_for_download(
        &mut self,
        screen: Screen,
        watch: &mut DownloadWatch,
    ) -> AutomationResult<bool> {
        if self.server != Server::Cn
            || screen != Screen::Unknown
            || self.battle.awaiting_attack_resolution()
        {
            *watch = DownloadWatch::default();
            return Ok(false);
        }
        if !watch.due(self.clock.now()) {
            return Ok(watch.showing > 0);
        }
        let reading = self.observations().ocr(PROGRESS_AREA);
        let Some(amount) = self
            .recoverable_probe(reading)?
            .ok()
            .and_then(|read| downloaded(&read.fragments))
        else {
            return Ok(watch.missed());
        };
        let now = self.clock.now();
        if watch.observe(&amount, now) == Download::Stalled {
            return Err("游戏下载资源长时间没有进展，请检查网络后继续".into());
        }
        self.battle.resume_after_team_verification(now);
        self.emit("Unknown", &format!("游戏正在下载资源（{amount}），继续等待"));
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(text: &str) -> OcrFragment {
        serde_json::from_value(serde_json::json!({
            "text": text, "ocrConfidence": 0.98,
            "region": {"x": 0.01, "y": 0.89, "w": 0.1, "h": 0.03}
        }))
        .unwrap()
    }

    #[test]
    fn the_amount_is_read_only_beside_the_download_label() {
        let amount = |texts: &[&str]| downloaded(&texts.iter().map(|t| row(t)).collect::<Vec<_>>());
        let read = Some("26.28MB/72.42".to_owned());
        assert_eq!(amount(&["下载中 (0.00B/秒)", "26.28MB/72.42MB 35.9%"]), read);
        assert_eq!(amount(&["下载中(1.20MB/秒)26.28MB/72.42MB35.9%"]), read);
        assert_eq!(amount(&["下载中 (0.00B/秒)"]), None);
        assert_eq!(amount(&["加载中..."]), None);
        assert_eq!(amount(&["26.28MB/72.42MB"]), None);
    }

    #[test]
    fn a_moving_bar_is_waited_for_and_a_stuck_one_is_not() {
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        let mut watch = DownloadWatch::default();
        assert!(!watch.missed());
        assert!(!watch.due(at(0)) && !watch.due(at(9)) && watch.due(at(10)));
        assert!(!watch.due(at(19)) && watch.due(at(20)));
        watch.observe("1.00MB/72.42", at(20));
        assert!(!watch.due(at(22)) && watch.due(at(23)));
        assert_eq!(watch.observe("26.28MB/72.42", at(0)), Download::Going);
        assert_eq!(watch.observe("26.28MB/72.42", at(599)), Download::Going);
        assert_eq!(watch.observe("30.01MB/72.42", at(600)), Download::Going);
        assert_eq!(watch.observe("30.01MB/72.42", at(1190)), Download::Going);
        // One missed look is forgiven, two end it. Neither restarts the clock.
        assert!(watch.missed() && !watch.missed());
        assert_eq!(watch.observe("30.01MB/72.42", at(1199)), Download::Going);
        assert_eq!(watch.observe("30.01MB/72.42", at(1200)), Download::Stalled);
    }
}
