//! Enhancement screen-specific handlers.

use super::*;

impl EnhancementRunner {
    pub(super) fn handle_home_menu_closed(&mut self) -> AutomationResult<()> {
        self.emit("Home", "主页 MENU 未展开，点击 MENU");
        Ok(
            if self.tap_template_or_point("Home", PROBE_BUTTON_MENU, HOME_MENU_BUTTON)? {
                thread::sleep(Duration::from_millis(700));
            },
        )
    }

    pub(super) fn handle_home_menu_open(&mut self) -> AutomationResult<()> {
        self.emit("HomeMenu", "进入强化菜单");
        Ok(
            if self.tap_template_or_point(
                "HomeMenu",
                PROBE_BUTTON_ENHANCEMENT,
                HOME_STRENGTHEN_BUTTON,
            )? {
                thread::sleep(Duration::from_millis(900));
            },
        )
    }

    pub(super) fn handle_enhance_menu(&mut self) {
        self.emit("EnhanceMenu", "进入从者强化");
        if self.tap_at("EnhanceMenu", ENHANCE_SERVANT_ENTRY_BUTTON) {
            thread::sleep(Duration::from_millis(900));
        }
    }

    pub(super) fn handle_servant_enhance(&mut self, ocr: &OcrRegionResult) -> AutomationResult<()> {
        let level = match self
            .sidecar()
            .read_level_digits(None, LEVEL_DIGIT_REGION)
            .recoverable()?
        {
            Ok(v) => v,
            Err(err) => {
                self.fail("ServantEnhance", format!("模板读取等级失败: {err}"));
                return Ok(());
            }
        };
        if let (true, Some(current), Some(max)) = (level.found, level.current, level.max_level) {
            self.emit("ServantEnhance", &format!("level digits: {}", level.text));
            if current < max {
                if self.exp_materials_verified {
                    self.emit(
                        "ServantEnhance",
                        &format!("当前等级 {current}/{max}，执行强化"),
                    );
                    self.pending_confirm = Some(PendingConfirm::Enhancement);
                    self.exp_materials_verified = false;
                    if self.tap_at("ServantEnhance", ENHANCE_CONFIRM_BUTTON) {
                        thread::sleep(Duration::from_millis(900));
                    }
                } else {
                    self.emit(
                        "ServantEnhance",
                        &format!("当前等级 {current}/{max}，进入素材页"),
                    );
                    if self.tap_at("ServantEnhance", MATERIAL_SELECT_BUTTON) {
                        thread::sleep(Duration::from_millis(900));
                    }
                }
                return Ok(());
            }

            if contains_keyword(&ocr.fragments, "霊基再臨") {
                self.exp_materials_verified = false;
                self.emit(
                    "ServantEnhance",
                    &format!("已满级 {current}/{max}，进入灵基再临"),
                );
                if self.tap_at("ServantEnhance", ASCENSION_ENTRY_BUTTON) {
                    thread::sleep(Duration::from_millis(900));
                }
                return Ok(());
            }

            self.transition_lifecycle(EnhancementLifecycleEvent::Finished);
            self.emit(
                "ServantEnhance",
                &format!("强化完成，当前等级 {current}/{max}"),
            );
            return Ok(());
        }

        self.emit(
            "ServantEnhance",
            &format!(
                "等级数字模板未命中({})，判定当前未选中目标从者，进入从者选择",
                level.fail_reason.as_deref().unwrap_or("unknown")
            ),
        );
        Ok(if self.tap_at("ServantEnhance", SERVANT_SELECT_BUTTON) {
            thread::sleep(Duration::from_millis(900));
        })
    }

    pub(super) fn handle_servant_select(&mut self, ocr: &OcrRegionResult) -> AutomationResult<()> {
        if !self.servant_select_density_checked {
            if !self.ensure_servant_select_max_density()? {
                return Ok(());
            }
            self.servant_select_density_checked = true;
        }

        self.emit(
            "ServantSelect",
            &format!("查找从者头像 {}", self.target.name_jp),
        );
        let face_template_paths = self.target.face_template_paths.clone();
        match self
            .sidecar()
            .find_enhancement_servant_grid(
                None,
                &face_template_paths,
                SERVANT_LIST_REGION,
                SERVANT_FACE_MATCH_CROP,
                Some(SERVANT_FACE_TEMPLATE_SIZE),
                0.85,
                1.2,
            )
            .recoverable()?
        {
            Ok(result) => {
                self.emit(
                    "ServantSelect",
                    &format!(
                        "网格 anchors={} cells={} best={:.3}",
                        result.anchors.len(),
                        result.grid_cells.len(),
                        result.score
                    ),
                );
                if result.found {
                    if self.tap_at("ServantSelect", Point::new(result.x, result.y)) {
                        thread::sleep(Duration::from_millis(900));
                    }
                    return Ok(());
                }
            }
            Err(err) => {
                self.fail("ServantSelect", format!("头像网格匹配失败: {err}"));
                return Ok(());
            }
        }

        let _ = self.tap_fragment_if_present("ServantSelect", &ocr.fragments, "Lv.順");
        thread::sleep(Duration::from_millis(250));
        let _ = self.tap_fragment_if_present("ServantSelect", &ocr.fragments, "降順");
        thread::sleep(Duration::from_millis(250));

        Ok(
            if self.swipe_at(
                "ServantSelect",
                SERVANT_LIST_SCROLL_FROM,
                SERVANT_LIST_SCROLL_TO,
                450,
            ) {
                thread::sleep(Duration::from_millis(800));
            },
        )
    }

    pub(super) fn ensure_servant_select_max_density(&mut self) -> AutomationResult<bool> {
        Ok(self.ensure_scale_level_3("ServantSelect")?)
    }

    pub(super) fn handle_filter_dialog(&mut self, ocr: &OcrRegionResult) -> AutomationResult<()> {
        self.emit("FilterDialog", "设置仅经验值素材筛选");
        let type_probe = self.probe_template(PROBE_TEXT_FILTER_SETTING_TYPE)?;
        if !type_probe.found {
            self.fail(
                "FilterDialog",
                format!(
                    "筛选弹窗中未能确认素材种类区域，停止以避免误消耗素材。{}",
                    type_probe.summary()
                ),
            );
            return Ok(());
        }
        for _ in 0..5 {
            if let Some(center) = find_exp_material_filter_center(&ocr.fragments) {
                if self.tap_at("FilterDialog", center) {
                    thread::sleep(Duration::from_millis(400));
                }
                let _ = self.tap_at("FilterDialog", FILTER_CONFIRM_BUTTON);
                thread::sleep(Duration::from_millis(900));
                return Ok(());
            }
            if !self.swipe_at("FilterDialog", FILTER_SCROLL_FROM, FILTER_SCROLL_TO, 500) {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(700));
            let refreshed = match self.ocr_region(FILTER_DIALOG_REGION).recoverable()? {
                Ok(v) => v,
                Err(err) => {
                    self.fail("FilterDialog", format!("刷新筛选 OCR 失败: {err}"));
                    return Ok(());
                }
            };
            if let Some(center) = find_exp_material_filter_center(&refreshed.fragments) {
                if self.tap_at("FilterDialog", center) {
                    thread::sleep(Duration::from_millis(400));
                }
                let _ = self.tap_at("FilterDialog", FILTER_CONFIRM_BUTTON);
                thread::sleep(Duration::from_millis(900));
                return Ok(());
            }
        }

        self.fail(
            "FilterDialog",
            "未找到「サーヴァント(経験値)」筛选项，请确认素材筛选页面".to_string(),
        );
        Ok(())
    }

    pub(super) fn handle_material_select(&mut self, ocr: &OcrRegionResult) -> AutomationResult<()> {
        if !self.exp_materials_look_safe(ocr) {
            self.emit("MaterialSelect", "当前素材页未确认是纯经验素材，打开筛选");
            if self.tap_at("MaterialSelect", FILTER_BUTTON) {
                thread::sleep(Duration::from_millis(900));
            }
            return Ok(());
        }

        self.exp_materials_verified = true;
        if !self.ensure_max_density()? {
            return Ok(());
        }

        self.emit("MaterialSelect", "尝试拖选 20 个经验素材");
        let _ = self.swipe_at("MaterialSelect", MATERIAL_DRAG_FROM, MATERIAL_DRAG_TO, 1100);
        thread::sleep(Duration::from_millis(1000));

        let selected_after_drag = match self.read_selected_count().recoverable()? {
            Ok(v) => v,
            Err(err) => {
                self.fail("MaterialSelect", format!("读取已选数量失败: {err}"));
                return Ok(());
            }
        };

        if selected_after_drag < 20 {
            self.emit("MaterialSelect", "拖选未凑满 20，改用逐个点击回退");
            for point in MATERIAL_GRID_POINTS {
                if self.is_cancelled() {
                    return Ok(());
                }
                if !self.tap_at("MaterialSelect", point) {
                    return Ok(());
                }
                thread::sleep(Duration::from_millis(140));
                if let Ok(count) = self.read_selected_count().recoverable()? {
                    if count >= 20 {
                        break;
                    }
                }
            }
        }

        let final_count = match self.read_selected_count().recoverable()? {
            Ok(v) => v,
            Err(err) => {
                self.fail("MaterialSelect", format!("读取最终已选数量失败: {err}"));
                return Ok(());
            }
        };
        if final_count < 20 {
            self.fail(
                "MaterialSelect",
                format!("经验素材选择不足，当前仅选择了 {final_count}/20"),
            );
            return Ok(());
        }

        self.emit("MaterialSelect", "已选择 20 个经验素材，返回强化页");
        Ok(if self.tap_at("MaterialSelect", MATERIAL_CONFIRM_BUTTON) {
            thread::sleep(Duration::from_millis(900));
        })
    }

    pub(super) fn handle_confirm_dialog(&mut self, ocr: &OcrRegionResult) -> AutomationResult<()> {
        if normalize_text(&ocr.full_text).contains("★4以上") && !self.exp_materials_verified {
            self.fail(
                "ConfirmDialog",
                "出现高星素材警告，但当前未能确认素材仅为经验值".to_string(),
            );
            return Ok(());
        }

        self.emit("ConfirmDialog", "确认执行强化");
        if !self.tap_at("ConfirmDialog", DIALOG_CONFIRM_BUTTON) {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(900));

        Ok(match self.pending_confirm.take() {
            Some(PendingConfirm::Enhancement) => {
                let _ = self
                    .skip_until(
                        "EnhancementAnimation",
                        &[EnhancementScreen::ServantEnhance],
                        Duration::from_secs(30),
                    )
                    .recoverable()?;
            }
            Some(PendingConfirm::Ascension) => {
                let _ = self
                    .skip_until(
                        "AscensionAnimation",
                        &[
                            EnhancementScreen::AscensionResult,
                            EnhancementScreen::Ascension,
                            EnhancementScreen::AscensionNotReady,
                        ],
                        Duration::from_secs(90),
                    )
                    .recoverable()?;
            }
            None => {}
        })
    }

    pub(super) fn handle_ascension(&mut self) {
        self.emit("Ascension", "执行灵基再临");
        self.pending_confirm = Some(PendingConfirm::Ascension);
        if self.tap_at("Ascension", ENHANCE_CONFIRM_BUTTON) {
            thread::sleep(Duration::from_millis(900));
        }
    }

    pub(super) fn handle_ascension_not_ready(&self) {
        self.fail(
            "Ascension",
            "检测到灵基再临 not_ready 状态，停止以避免无效点击；请确认材料或补充可执行状态模板"
                .to_string(),
        );
    }

    pub(super) fn handle_ascension_result(&mut self) -> AutomationResult<()> {
        self.emit("AscensionResult", "灵基再临完成，返回从者强化页");
        Ok(
            if self.tap_template_or_point(
                "AscensionResult",
                PROBE_BUTTON_ASCENSION_TO_SERVANT,
                ASCENSION_RESULT_RETURN_BUTTON,
            )? {
                thread::sleep(Duration::from_millis(900));
            },
        )
    }

    pub(super) fn handle_profile_update_dialog(&mut self, ocr: &OcrRegionResult) {
        self.emit("ProfileDialog", "关闭资料更新弹窗");
        if let Some(center) = find_best_fragment_center(&ocr.fragments, "閉じる") {
            if self.tap_at("ProfileDialog", center) {
                thread::sleep(Duration::from_millis(700));
            }
        } else if self.tap_at("ProfileDialog", PAGE_CENTER_TAP) {
            thread::sleep(Duration::from_millis(700));
        }
    }

    pub(super) fn exp_materials_look_safe(&self, ocr: &OcrRegionResult) -> bool {
        let normalized = normalize_text(&ocr.full_text);
        let exp_count = normalized.matches("expup").count() + normalized.matches("exp").count();
        let banned = normalized.contains("atk")
            || normalized.contains("hp")
            || normalized.contains("フォウ")
            || normalized.contains("fou");
        exp_count >= 8 && !banned
    }
}
