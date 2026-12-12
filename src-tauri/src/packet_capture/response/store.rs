//! Capture-session ownership and response watcher lifecycle.

use crate::sync_util::MutexExt;
use super::*;

impl Drop for ResponseWatchPoll {
    fn drop(&mut self) {
        self.store.0.lock_or_recover().watch_polls -= 1;
    }
}

impl ResponseStore {
    pub(crate) fn snapshot(&self) -> ResponseState {
        self.0.lock_or_recover().state.clone()
    }

    pub(crate) fn watch_delay(&self, generation: u64) -> Option<Duration> {
        let inner = self.0.lock_or_recover();
        (inner.generation == generation && inner.state.phase == ResponsePhase::Waiting)
            .then(|| Duration::from_millis(inner.state.retry_after_ms))
    }

    pub(crate) fn begin_watch_poll(&self, generation: u64) -> Option<ResponseWatchPoll> {
        let mut inner = self.0.lock_or_recover();
        if inner.generation != generation || inner.state.phase != ResponsePhase::Waiting {
            return None;
        }
        inner.watch_polls += 1;
        Some(ResponseWatchPoll {
            store: self.clone(),
        })
    }

    pub(crate) fn has_watch_polls(&self) -> bool {
        self.0.lock_or_recover().watch_polls != 0
    }

    pub(crate) fn ensure_client_selection_allowed(&self) -> Result<(), String> {
        let inner = self.0.lock_or_recover();
        if inner.state.phase == ResponsePhase::Waiting
            || (inner.state.phase == ResponsePhase::Error && inner.state.serial.is_some())
        {
            return Err("请先停止抓包，再选择客户端或配置环境".into());
        }
        Ok(())
    }

    pub(crate) fn mark_stopped(&self, message: &str) {
        let mut inner = self.0.lock_or_recover();
        inner.generation = inner.generation.wrapping_add(1);
        inner.state.phase = ResponsePhase::Idle;
        inner.state.message = message.into();
        inner.interrupted_stop_target = None;
        inner.interrupted_owner = None;
        inner.session = None;
    }

    pub(crate) fn mark_stop_failed(
        &self,
        serial: &str,
        error: &str,
        owner: Option<crate::device_operation::OperationCancellation>,
    ) {
        let mut inner = self.0.lock_or_recover();
        inner.generation = inner.generation.wrapping_add(1);
        inner.interrupted_stop_target = Some(serial.into());
        inner.state.serial = Some(serial.into());
        inner.state.phase = ResponsePhase::Error;
        inner.state.message = format!("停止失败：{error}");
        if owner.is_some() {
            inner.interrupted_owner = owner;
        }
    }

    pub(crate) fn interrupted_stop_target(&self) -> Option<String> {
        self.0.lock_or_recover().interrupted_stop_target.clone()
    }

    pub(crate) fn stop(&self, adb_path: &Path, intent: StopIntent) -> Result<(), String> {
        self.stop_authenticated_using(intent, |serial, key| {
            super::super::stop::stop_capture(adb_path, serial, key).or_else(|api_error| {
                if intent == StopIntent::Shutdown {
                    return Err(api_error);
                }
                // A manual stop can also finish a session whose control API is gone.
                super::super::stop::force_stop_reqable(adb_path, serial).map_err(|adb_error| {
                    format!("{api_error}；通过 ADB 关闭 Reqable 失败（{adb_error}），请检查设备连接后重试")
                })
            })
        })
    }

    #[cfg(test)]
    pub(super) fn stop_using(
        &self,
        stop: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        self.stop_authenticated_using(StopIntent::Manual, |serial, _| stop(serial))
    }

    pub(super) fn stop_authenticated_using(
        &self,
        intent: StopIntent,
        stop: impl FnOnce(&str, Option<&str>) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut inner = self.0.lock_or_recover();
        let target = inner.state.serial.as_ref().filter(|_| {
            matches!(
                inner.state.phase,
                ResponsePhase::Waiting | ResponsePhase::Error
            )
        });
        let result = target.map_or(Ok(()), |serial| stop(serial, inner.api_key.as_deref()));
        if let Err(error) = result {
            // Returning from the close confirmation must allow the watcher to resume.
            if intent == StopIntent::Manual {
                inner.generation = inner.generation.wrapping_add(1);
                inner.state.phase = ResponsePhase::Error;
                inner.state.message = format!("停止失败：{error}");
            }
            return Err(error);
        }
        inner.generation = inner.generation.wrapping_add(1);
        inner.state.phase = ResponsePhase::Idle;
        inner.state.message = "抓包已停止".into();
        inner.interrupted_stop_target = None;
        inner.interrupted_owner = None;
        inner.session = None;
        Ok(())
    }

    pub(crate) fn set_warnings(&self, warnings: Vec<String>) {
        self.0.lock_or_recover().state.warnings = warnings;
    }

    pub(crate) fn reset(&self) {
        let mut inner = self.0.lock_or_recover();
        inner.generation = inner.generation.wrapping_add(1);
        inner.baseline = Baseline::default();
        inner.game_launch_failed = false;
        inner.failures = 0;
        inner.next_poll = None;
        inner.api_key = None;
        inner.state = ResponseState::default();
        inner.interrupted_stop_target = None;
        inner.interrupted_owner = None;
        inner.session = None;
    }

    #[cfg(test)]
    pub(crate) fn begin(&self, serial: String, baseline: HashSet<String>) {
        self.begin_authenticated(Server::Cn, serial, baseline.into(), None, false);
    }

    #[cfg(test)]
    pub(super) fn begin_authenticated(
        &self,
        server: Server,
        serial: String,
        baseline: Baseline,
        key: Option<String>,
        game_launch_failed: bool,
    ) {
        self.begin_session(server, serial, baseline, key, game_launch_failed, None);
    }

    pub(in crate::packet_capture) fn begin_session(
        &self,
        server: Server,
        serial: String,
        baseline: Baseline,
        key: Option<String>,
        game_launch_failed: bool,
        session: Option<crate::device_operation::CaptureSessionLease>,
    ) -> u64 {
        let mut inner = self.0.lock_or_recover();
        inner.generation = inner.generation.wrapping_add(1);
        inner.server = server;
        inner.baseline = baseline;
        inner.failures = 0;
        inner.next_poll = None;
        inner.api_key = key;
        inner.game_launch_failed = game_launch_failed;
        inner.interrupted_stop_target = None;
        inner.interrupted_owner = None;
        inner.session = session;
        inner.state = ResponseState {
            phase: ResponsePhase::Waiting,
            serial: Some(serial),
            message: waiting_message(game_launch_failed).into(),
            response: None,
            warnings: inner.baseline.warnings.clone(),
            retry_after_ms: 1000,
        };
        inner.generation
    }

    pub(crate) fn poll(
        &self,
        generation: u64,
        adb_path: &Path,
        debug: &mut dyn FnMut(&str),
    ) -> ResponseState {
        let debug = std::cell::RefCell::new(debug);
        let before = {
            let inner = self.0.lock_or_recover();
            (
                inner.state.phase.clone(),
                inner.state.message.clone(),
                inner.state.warnings.len(),
            )
        };
        let state = self.poll_authenticated_using(
            Some(generation),
            |server, serial, baseline, key| {
                let client = client::Client::with_api_key(key)?;
                client::on_device(adb_path, serial, |port, run| {
                    scan_session(
                        server,
                        &client,
                        port,
                        serial,
                        baseline,
                        run,
                        &mut |message| debug.borrow_mut()(message),
                    )
                })
            },
            |serial, key| {
                debug.borrow_mut()("已保存完整响应到会话内存，开始自动停止 Reqable");
                let began = Instant::now();
                let result = super::super::stop::stop_capture(adb_path, serial, key);
                debug.borrow_mut()(&format!(
                    "自动停止 Reqable 完成，成功={}，耗时 {} ms",
                    result.is_ok(),
                    began.elapsed().as_millis()
                ));
                result
            },
        );
        if before
            != (
                state.phase.clone(),
                state.message.clone(),
                state.warnings.len(),
            )
        {
            debug.borrow_mut()(&format!(
                "抓包状态更新：{:?}，提醒数={}，重试间隔={} ms",
                state.phase,
                state.warnings.len(),
                state.retry_after_ms
            ));
        }
        state
    }

    #[cfg(test)]
    pub(super) fn poll_using(
        &self,
        scan: impl FnOnce(&str, &HashSet<String>) -> Result<Option<LoginResponse>, ScanError>,
        stop: impl FnOnce(&str) -> Result<(), String>,
    ) -> ResponseState {
        self.poll_authenticated_using(
            None,
            |_, serial, baseline, _| {
                scan(serial, &baseline.uids).map(|response| ScanOutcome {
                    response,
                    baseline: baseline.clone(),
                })
            },
            |serial, _| stop(serial),
        )
    }

    pub(super) fn poll_authenticated_using(
        &self,
        expected_generation: Option<u64>,
        scan: impl FnOnce(Server, &str, &Baseline, Option<&str>) -> Result<ScanOutcome, ScanError>,
        stop: impl FnOnce(&str, Option<&str>) -> Result<(), String>,
    ) -> ResponseState {
        let (generation, server, serial, baseline, key, _session) = {
            let inner = self.0.lock_or_recover();
            if inner.state.phase != ResponsePhase::Waiting
                || expected_generation.is_some_and(|generation| generation != inner.generation)
                || inner.next_poll.is_some_and(|time| Instant::now() < time)
            {
                return inner.state.clone();
            }
            (
                inner.generation,
                inner.server,
                inner.state.serial.clone().unwrap(),
                inner.baseline.clone(),
                inner.api_key.clone(),
                inner.session.clone(),
            )
        };
        let result = target::login(server)
            .map_err(ScanError::Fatal)
            .and_then(|login| {
                scan(server, &serial, &baseline, key.as_deref())
                    .map(|outcome| (login.response_label, outcome))
            });
        let mut inner = self.0.lock_or_recover();
        // A configuration change or a new start supersedes any in-flight poll.
        if inner.generation == generation && inner.state.phase == ResponsePhase::Waiting {
            match result {
                Ok((response_label, outcome)) => {
                    inner.baseline = outcome.baseline;
                    inner.state.warnings = inner.baseline.warnings.clone();
                    inner.failures = 0;
                    inner.next_poll = None;
                    inner.state.retry_after_ms = 1000;
                    let Some(response) = outcome.response else {
                        inner.state.message = waiting_message(inner.game_launch_failed).into();
                        return inner.state.clone();
                    };
                    inner.state.response = Some(response);
                    // Keep the complete body before stopping: Reqable may release
                    // its temporary files. Serialize stop with reset/begin so a
                    // stale poll cannot switch off a newer capture session.
                    match stop(&serial, key.as_deref()) {
                        Ok(()) => {
                            inner.session = None;
                            inner.state.phase = ResponsePhase::Found;
                            inner.state.message =
                                format!("已获取{response_label} 响应，抓包已停止");
                        }
                        Err(error) => {
                            inner.state.phase = ResponsePhase::Error;
                            inner.state.message = format!("已获取{response_label} 响应；{error}");
                        }
                    }
                }
                Err(error) if error.is_fatal() => {
                    inner.state.phase = ResponsePhase::Error;
                    inner.state.message = format!("{error}；请停止后重新开始抓包");
                }
                Err(error) => {
                    inner.failures = inner.failures.saturating_add(1);
                    let delay = Duration::from_secs(1 << inner.failures.min(3));
                    inner.next_poll = Some(Instant::now() + delay);
                    inner.state.retry_after_ms = delay.as_millis() as u64;
                    inner.state.message = format!("{error}；连接恢复后将自动继续等待");
                }
            }
        }
        inner.state.clone()
    }
}

pub(super) fn waiting_message(game_launch_failed: bool) -> &'static str {
    if game_launch_failed {
        "等待数据中，自动启动游戏失败，请重新进入游戏……"
    } else {
        "等待数据中，请重新进入游戏……"
    }
}
