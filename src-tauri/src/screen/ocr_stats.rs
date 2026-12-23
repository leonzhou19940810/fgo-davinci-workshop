//! Per-battle timings. Only durations and counts enter the operation log.
#[derive(Default)]
pub(super) struct OcrStats {
    times: Vec<f64>,
    cold: usize,
    hits: usize,
}

impl OcrStats {
    pub(super) fn record(&mut self, response: &serde_json::Value) {
        if response.get("ocrCacheHit").and_then(|v| v.as_bool()) == Some(true) {
            self.hits += 1;
        }
        if let Some(samples) = response.get("ocrSamples").and_then(|v| v.as_array()) {
            for sample in samples {
                if let Some(ms) = sample
                    .get(0)
                    .and_then(|v| v.as_f64())
                    .filter(|ms| *ms >= 0.)
                {
                    self.times.push(ms);
                    self.cold += usize::from(sample.get(1).and_then(|v| v.as_u64()) == Some(1));
                }
            }
        }
    }

    pub(super) fn summary(mut self) -> Option<String> {
        let count = self.times.len();
        if count == 0 {
            return None;
        }
        self.times.sort_unstable_by(f64::total_cmp);
        let quantile = |pct: usize| self.times[(count * pct).div_ceil(100) - 1];
        Some(format!(
            "[ocr] 调用 {count} 次，推理合计 {:.0} ms，P50 {:.0} ms，P95 {:.0} ms，冷启动 {} 次，同帧复用 {} 次",
            self.times.iter().sum::<f64>(), quantile(50), quantile(95), self.cold, self.hits,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reports_only_successful_reads_and_separates_cache_hits() {
        let mut stats = OcrStats::default();
        stats.record(&serde_json::json!({"ocrSamples":[[500,1],[30,0],[9,0],[-4,0],null]}));
        stats.record(&serde_json::json!({"ocrCacheHit":true}));
        assert_eq!(
            stats.summary().unwrap(),
            "[ocr] 调用 3 次，推理合计 539 ms，P50 30 ms，P95 500 ms，冷启动 1 次，同帧复用 1 次"
        );
        assert!(OcrStats::default().summary().is_none());
    }
}
