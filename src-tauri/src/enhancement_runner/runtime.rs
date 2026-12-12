//! Device-facing servant enhancement orchestration.
//!
//! Screen classification and OCR parsing remain in the parent module; this
//! module owns runner lifecycle, device input, routing, and sidecar reuse.

use crate::sync_util::MutexExt;
use super::*;

impl EnhancementRunner {
    pub fn new(
        adb: Adb,
        sidecar: SidecarClient,
        app_handle: crate::ProfileApp,
        state: Arc<Mutex<EnhancementRunnerState>>,
        cancel: Arc<AtomicBool>,
        screen_size: (u32, u32),
        target: EnhancementTarget,
        sidecar_cache: Option<Arc<Mutex<Option<SidecarClient>>>>,
    ) -> Self {
        let touch = touch::build(&adb, &sidecar, &app_handle, screen_size);
        Self {
            touch,
            sidecar: Some(sidecar),
            sidecar_cache,
            app_handle,
            state,
            cancel,
            screen_w: screen_size.0,
            screen_h: screen_size.1,
            target,
            pending_confirm: None,
            exp_materials_verified: false,
            servant_select_density_checked: false,
        }
    }

    pub fn run(mut self) {
        if let Err(message) = self.run_loop() {
            self.fail("CV", message.to_string());
        }
    }

    fn run_loop(&mut self) -> AutomationResult<()> {
        self.transition_lifecycle(EnhancementLifecycleEvent::WorkerStarted);
        self.emit(
            "",
            &format!(
                "强化自动化已启动，目标: {} / {} / {}星 / {}",
                self.target.name_jp,
                self.target.class_name,
                self.target.rarity,
                self.target.variant_key
            ),
        );

        let mut unknown_count = 0_u32;
        loop {
            if self.is_cancelled() {
                self.transition_lifecycle(EnhancementLifecycleEvent::StopRequested);
                self.emit("", "强化自动化已停止");
                return Ok(());
            }

            let (screen, ocr) = match self.detect_screen().recoverable()? {
                Ok(result) => result,
                Err(err) => {
                    self.fail("", format!("画面识别失败: {err}"));
                    return Ok(());
                }
            };

            if screen != EnhancementScreen::ServantSelect {
                self.servant_select_density_checked = false;
            }

            match screen {
                EnhancementScreen::HomeMenuClosed => {
                    unknown_count = 0;
                    self.handle_home_menu_closed()?;
                }
                EnhancementScreen::HomeMenuOpen => {
                    unknown_count = 0;
                    self.handle_home_menu_open()?;
                }
                EnhancementScreen::EnhanceMenu => {
                    unknown_count = 0;
                    self.handle_enhance_menu();
                }
                EnhancementScreen::ServantEnhance => {
                    unknown_count = 0;
                    self.handle_servant_enhance(&ocr)?;
                }
                EnhancementScreen::ServantSelect => {
                    unknown_count = 0;
                    self.handle_servant_select(&ocr)?;
                }
                EnhancementScreen::FilterDialog => {
                    unknown_count = 0;
                    self.handle_filter_dialog(&ocr)?;
                }
                EnhancementScreen::MaterialSelect => {
                    unknown_count = 0;
                    self.handle_material_select(&ocr)?;
                }
                EnhancementScreen::ConfirmDialog => {
                    unknown_count = 0;
                    self.handle_confirm_dialog(&ocr)?;
                }
                EnhancementScreen::Ascension => {
                    unknown_count = 0;
                    self.handle_ascension();
                }
                EnhancementScreen::AscensionNotReady => {
                    unknown_count = 0;
                    self.handle_ascension_not_ready();
                }
                EnhancementScreen::AscensionResult => {
                    unknown_count = 0;
                    self.handle_ascension_result()?;
                }
                EnhancementScreen::ProfileUpdateDialog => {
                    unknown_count = 0;
                    self.handle_profile_update_dialog(&ocr);
                }
                EnhancementScreen::Unknown => {
                    unknown_count += 1;
                    self.emit(
                        "Unknown",
                        &format!(
                            "未能识别当前页面，继续观察… ({unknown_count}/6) OCR={}",
                            summarize_ocr(&ocr)
                        ),
                    );
                    if unknown_count >= 6 {
                        self.fail(
                            "Unknown",
                            format!(
                                "连续多次无法识别当前页面，请提供当前截图。最后一次 OCR={}",
                                summarize_ocr(&ocr)
                            ),
                        );
                        return Ok(());
                    }
                    thread::sleep(Duration::from_millis(800));
                }
            }
        }
    }

    fn transition_lifecycle(
        &self,
        event: EnhancementLifecycleEvent,
    ) -> EnhancementLifecycleTransition {
        let mut state = self.state.lock_or_recover();
        let transition = enhancement_lifecycle_transition(state.clone(), event);
        if transition.accepted {
            *state = transition.next.clone();
        }
        transition
    }

    fn emit(&self, screen: &str, message: &str) {
        self.emit_with_level(screen, message, LogLevel::Info);
    }

    /// Debug-level counterpart to [`emit`]; see `Runner::emit_debug` for
    /// the full rationale. Use sparingly for technical diagnostics that
    /// don't belong in the user-facing operation log.
    #[allow(dead_code)]
    fn emit_debug(&self, screen: &str, message: &str) {
        self.emit_with_level(screen, message, LogLevel::Debug);
    }

    fn emit_with_level(&self, screen: &str, message: &str, level: LogLevel) {
        let (state_str, status) = {
            let s = self.state.lock_or_recover();
            (format!("{:?}", *s), s.status())
        };
        let _ = self.app_handle.emit(
            ENHANCEMENT_EVENT_NAME,
            EnhancementAutomationEvent {
                state: state_str,
                status,
                current_screen: screen.to_string(),
                message: message.to_string(),
                level,
            },
        );
    }

    fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn fail(&self, screen: &str, message: String) {
        self.transition_lifecycle(EnhancementLifecycleEvent::Failed {
            message: message.clone(),
        });
        self.emit(screen, &message);
    }

    fn route_to_screen(
        &mut self,
        route: EnhancementRoute,
        probes: &[TemplateProbeResult],
    ) -> AutomationResult<(EnhancementScreen, OcrRegionResult)> {
        let screen = match (route.screen, route.variant, route.status) {
            (EnhancementTopScreen::Main, EnhancementVariant::Main, EnhancementStatus::MenuOpen) => {
                EnhancementScreen::HomeMenuOpen
            }
            (EnhancementTopScreen::Main, EnhancementVariant::Main, _) => {
                EnhancementScreen::HomeMenuClosed
            }
            (EnhancementTopScreen::Enhancement, EnhancementVariant::Main, _) => {
                EnhancementScreen::EnhanceMenu
            }
            (EnhancementTopScreen::ServantEnhancement, EnhancementVariant::Main, _) => {
                EnhancementScreen::ServantEnhance
            }
            (EnhancementTopScreen::ServantEnhancement, EnhancementVariant::ServantSelect, _)
            | (EnhancementTopScreen::Ascension, EnhancementVariant::ServantSelect, _) => {
                EnhancementScreen::ServantSelect
            }
            (
                EnhancementTopScreen::ServantEnhancement,
                EnhancementVariant::MaterialSelect,
                EnhancementStatus::FilterDialogOpen,
            ) => EnhancementScreen::FilterDialog,
            (EnhancementTopScreen::ServantEnhancement, EnhancementVariant::MaterialSelect, _) => {
                EnhancementScreen::MaterialSelect
            }
            (
                EnhancementTopScreen::Ascension,
                EnhancementVariant::Main,
                EnhancementStatus::NotReady,
            ) => EnhancementScreen::AscensionNotReady,
            (EnhancementTopScreen::Ascension, EnhancementVariant::Main, _) => {
                EnhancementScreen::Ascension
            }
            _ => EnhancementScreen::Unknown,
        };

        let ocr = match screen {
            EnhancementScreen::ServantEnhance => self.ocr_region(ASCENSION_ENTRY_OCR_REGION)?,
            EnhancementScreen::ServantSelect => self.ocr_region(SERVANT_LIST_REGION)?,
            EnhancementScreen::MaterialSelect => {
                let material_list = self.ocr_region(MATERIAL_LIST_REGION)?;
                let material_counter = self.ocr_region(MATERIAL_COUNTER_REGION)?;
                merge_ocr_results(&[&material_list, &material_counter])
            }
            EnhancementScreen::FilterDialog
            | EnhancementScreen::ConfirmDialog
            | EnhancementScreen::ProfileUpdateDialog => self.ocr_region(FILTER_DIALOG_REGION)?,
            _ => probe_diagnostics_as_ocr(probes),
        };
        Ok((screen, ocr))
    }
}

impl Drop for EnhancementRunner {
    fn drop(&mut self) {
        if let Some(sidecar) = self.sidecar.take() {
            sidecar.return_to_cache_arc(self.sidecar_cache.as_ref());
        }
    }
}

mod device;
mod screens;
