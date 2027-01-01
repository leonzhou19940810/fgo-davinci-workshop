//! Typed CV operations implemented over the shared sidecar transport.

use super::client::SidecarClient;
use super::error::CvError;
use super::protocol::{request, SidecarCommand};
use super::types::*;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) const RECOVERABLE_OCR_COMMAND_TIMEOUT: Duration = Duration::from_secs(60);

pub(super) fn parse_detect_response(resp: &serde_json::Value) -> Result<(String, f64), CvError> {
    if let Some(error) = resp.get("error").and_then(|value| value.as_str()) {
        return Err(format!("detect: {error}").into());
    }
    let screen = resp["screen"].as_str().unwrap_or("Unknown");
    let score = resp["score"].as_f64().unwrap_or(0.0);
    Ok((screen.to_string(), score))
}

fn parse_recovery_dialog(reply: &serde_json::Value) -> Result<(Screen, Option<String>), CvError> {
    // The general detector maps unrecognized labels to Unknown. Only an
    // explicit Unknown from the classifier may stand for a masked dialog.
    let (name, _) = parse_detect_response(reply)?;
    let screen = name.parse::<Screen>().map_err(|_| "无法核对回复确认画面")?;
    if screen == Screen::Unknown && reply["screen"].as_str() != Some("Unknown") {
        return Err("回复确认画面类别无效".into());
    }
    let slider = match &reply["apSliderTemplate"] {
        serde_json::Value::Null => None,
        serde_json::Value::String(key) => Some(key.clone()),
        _ => return Err("回复确认道具图标无效".into()),
    };
    Ok((screen, slider))
}

#[test]
fn apple_slider_detection_preserves_item_identity_and_rejects_missing_screen() {
    use serde_json::json;
    let key = "items/item_apple_bronzed_cobalt";
    let response = json!({"screen":"APRecovery","apSliderTemplate":key});
    assert_eq!(
        parse_recovery_dialog(&response).unwrap(),
        (Screen::APRecovery, Some(key.into()))
    );
    for invalid in [
        json!({}),
        json!({"screen":"Unrecognized"}),
        json!({"screen":"Unknown","apSliderTemplate":false}),
        json!({"screen":"APRecovery","error":"decoder stopped"}),
    ] {
        assert!(parse_recovery_dialog(&invalid).is_err());
    }
}

fn parse_storm_stock_response(response: &serde_json::Value) -> Result<Option<u32>, CvError> {
    if let Some(error) = response["error"].as_str() {
        return Err(error.into());
    }
    match response.get("owned") {
        Some(serde_json::Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .filter(|owned| *owned <= 9)
            .map(|owned| Some(owned as u32))
            .ok_or_else(|| "风暴罐库存结果无效".into()),
        None => Err("风暴罐库存结果缺失".into()),
    }
}

impl SidecarClient {
    pub fn read_cn_free_quest(
        &mut self,
        image: &Path,
        title_region: NormRect,
    ) -> Result<FreeQuestProgress, CvError> {
        let req = request(
            SidecarCommand::ReadCnFreeQuest,
            serde_json::json!({"imagePath":image,"titleRegion":title_region}),
        )?;
        let response = self.send_recv_with_timeout(&req, RECOVERABLE_OCR_COMMAND_TIMEOUT)?;
        if let Some(error) = response["error"].as_str() {
            return Err(error.into());
        }
        serde_json::from_value(response).map_err(|e| format!("自由关进度无效：{e}").into())
    }

    pub fn read_cn_story_list(&mut self, image: &Path) -> Result<StoryQuestListView, CvError> {
        let req = request(
            SidecarCommand::ReadCnStoryList,
            serde_json::json!({"imagePath": image}),
        )?;
        let response = self.send_recv_with_timeout(&req, RECOVERABLE_OCR_COMMAND_TIMEOUT)?;
        if let Some(error) = response["error"].as_str() {
            return Err(error.into());
        }
        serde_json::from_value(response).map_err(|e| format!("剧情关卡列表无效：{e}").into())
    }

    pub fn find_cn_map_next_marker(
        &mut self,
        image: Option<&Path>,
    ) -> Result<MapNextMarkerResult, CvError> {
        let payload = match image {
            Some(path) => serde_json::json!({"imagePath": path}),
            None => serde_json::json!({}),
        };
        let req = request(SidecarCommand::FindCnMapNextMarker, payload)?;
        let response = self.send_recv(&req)?;
        if let Some(error) = response["error"].as_str() {
            return Err(error.into());
        }
        serde_json::from_value(response).map_err(|e| format!("地图下一步标记无效：{e}").into())
    }

    pub fn read_cn_terminal_hud(&mut self, image: &Path) -> Result<TerminalHudReading, CvError> {
        let req = request(
            SidecarCommand::ReadCnTerminalHud,
            serde_json::json!({"imagePath": image}),
        )?;
        let response = self.send_recv_with_timeout(&req, RECOVERABLE_OCR_COMMAND_TIMEOUT)?;
        if let Some(error) = response["error"].as_str() {
            return Err(error.into());
        }
        serde_json::from_value(response).map_err(|e| format!("终端体力读数无效：{e}").into())
    }

    pub fn find_cn_terminal_banner_badges(
        &mut self,
        image: &Path,
    ) -> Result<TerminalBannerBadges, CvError> {
        let req = request(
            SidecarCommand::FindCnTerminalBannerBadges,
            serde_json::json!({"imagePath": image}),
        )?;
        let response = self.send_recv(&req)?;
        if let Some(error) = response["error"].as_str() {
            return Err(error.into());
        }
        serde_json::from_value(response).map_err(|e| format!("终端横幅角标读数无效：{e}").into())
    }

    /// The class tab that the support page shows as selected. None when none stands out,
    /// as under a dialog or while the page fades in.
    pub(crate) fn read_support_class_tab(&mut self) -> Result<Option<String>, CvError> {
        let req = request(SidecarCommand::ReadSupportClassTab, serde_json::json!({}))?;
        let response = self.send_recv(&req)?;
        if let Some(error) = response["error"].as_str() {
            return Err(error.into());
        }
        Ok(response["tab"].as_str().map(str::to_owned))
    }

    pub fn find_ember_materials(
        &mut self,
        image: &Path,
        area: &str,
    ) -> Result<EmberCardView, CvError> {
        let req = request(
            SidecarCommand::FindEmberMaterials,
            serde_json::json!({"imagePath":image,"area":area}),
        )?;
        let response = self.send_recv(&req)?;
        if let Some(error) = response["error"].as_str() {
            return Err(error.into());
        }
        serde_json::from_value(response).map_err(|e| format!("种火列表无效：{e}").into())
    }

    pub fn read_ember_stock(&mut self, image: &Path) -> Result<EmberStock, CvError> {
        let req = request(
            SidecarCommand::ReadEmberStock,
            serde_json::json!({"imagePath": image}),
        )?;
        let response = self.send_recv_with_timeout(&req, RECOVERABLE_OCR_COMMAND_TIMEOUT)?;
        if let Some(error) = response["error"].as_str() {
            return Err(error.into());
        }
        serde_json::from_value(response).map_err(|err| format!("种火库存无效：{err}").into())
    }

    pub fn read_quest_items(
        &mut self,
        image: Option<&Path>,
        repeat: bool,
    ) -> Result<QuestItems, CvError> {
        let mut payload = serde_json::json!({"repeat": repeat});
        if let Some(path) = image {
            payload["imagePath"] = serde_json::json!(path);
        }
        let req = request(SidecarCommand::ReadQuestItems, payload)?;
        let response = self.send_recv(&req)?;
        if let Some(error) = response["error"].as_str() {
            return Err(error.into());
        }
        let mut items: QuestItems =
            serde_json::from_value(response).map_err(|err| format!("出击道具状态无效：{err}"))?;
        // An original ADB image cannot advance the scrcpy observation window.
        if image.is_some() {
            items.frame_id = None;
        }
        Ok(items)
    }

    /// Read the N/9 stock beside the verified pod control, without changing it.
    /// Pass `None` to use the live scrcpy frame.
    pub fn read_storm_stock(
        &mut self,
        image: Option<&Path>,
        repeat: bool,
    ) -> Result<Option<u32>, CvError> {
        let mut req = request(
            SidecarCommand::ReadStormStock,
            serde_json::json!({"repeat": repeat}),
        )?;
        Self::add_image_path(&mut req, image);
        parse_storm_stock_response(
            &self.send_recv_with_timeout(&req, RECOVERABLE_OCR_COMMAND_TIMEOUT)?,
        )
    }

    pub fn read_teapot(&mut self, image: &Path) -> Result<TeapotState, CvError> {
        let req = request(
            SidecarCommand::ReadTeapot,
            serde_json::json!({"imagePath":image}),
        )?;
        let response = self.send_recv(&req)?;
        if let Some(error) = response["error"].as_str() {
            return Err(error.into());
        }
        serde_json::from_value(response).map_err(|err| format!("茶壶状态无效：{err}").into())
    }

    /// Detect which screen is shown. Pass `None` to use the live scrcpy frame.
    pub fn detect(&mut self, image_path: Option<&Path>) -> Result<Screen, CvError> {
        let (screen, _) = self.detect_full(image_path)?;
        Ok(screen)
    }

    /// Like `detect` but also returns the classifier score.
    pub fn detect_full(&mut self, image_path: Option<&Path>) -> Result<(Screen, f64), CvError> {
        let (screen_str, score) = self.detect_label_full(image_path)?;
        let screen = screen_str.parse::<Screen>().unwrap_or(Screen::Unknown);
        Ok((screen, score))
    }

    /// Like `detect_full`, but preserves the raw configured screen name.
    pub fn detect_label_full(
        &mut self,
        image_path: Option<&Path>,
    ) -> Result<(String, f64), CvError> {
        parse_detect_response(&self.detect_response(image_path)?)
    }

    pub(crate) fn detect_recovery_dialog(&mut self) -> Result<(Screen, Option<String>), CvError> {
        let reply = self.detect_response(None)?;
        parse_recovery_dialog(&reply)
    }

    fn detect_response(&mut self, image_path: Option<&Path>) -> Result<serde_json::Value, CvError> {
        let mut req = request(
            SidecarCommand::Detect,
            serde_json::json!({"diagnostics": self.diagnostic_enabled}),
        )?;
        // Unscoped debug classification remains best-effort. Automation
        // supplies its own screen scope and treats missing templates as fatal.
        if let Some(screens) = &self.detection_screens {
            req["screenNames"] = serde_json::json!(screens);
        }
        Self::add_image_path(&mut req, image_path);
        let resp = self.send_recv(&req)?;
        if image_path.is_none() {
            self.observe_frame_status(&resp);
        }
        Ok(resp)
    }

    /// Search for a template element within a region. Pass `None` to use the
    /// live scrcpy frame.
    pub fn find_element(
        &mut self,
        image_path: Option<&Path>,
        template_key: &str,
        region: NormRect,
        threshold: f64,
    ) -> Result<Option<Point>, CvError> {
        self.find_element_with_optional_reference_width(
            image_path,
            template_key,
            region,
            threshold,
            None,
        )
    }

    /// Search for a template extracted from a frame with a known reference
    /// width. This keeps newer 1080p captures from being scaled as if they
    /// came from the default 2560px template set.
    pub fn find_element_with_reference_width(
        &mut self,
        image_path: Option<&Path>,
        template_key: &str,
        region: NormRect,
        threshold: f64,
        template_reference_width: f64,
    ) -> Result<Option<Point>, CvError> {
        self.find_element_with_optional_reference_width(
            image_path,
            template_key,
            region,
            threshold,
            Some(template_reference_width),
        )
    }

    fn find_element_with_optional_reference_width(
        &mut self,
        image_path: Option<&Path>,
        template_key: &str,
        region: NormRect,
        threshold: f64,
        template_reference_width: Option<f64>,
    ) -> Result<Option<Point>, CvError> {
        let mut req = request(
            SidecarCommand::FindElement,
            serde_json::json!({
                "templateKey": template_key,
                "region": {
                    "x": region.x,
                    "y": region.y,
                    "w": region.w,
                    "h": region.h,
                },
                "threshold": threshold,
            }),
        )?;
        if let Some(reference_width) = template_reference_width {
            req["templateReferenceWidth"] = serde_json::json!(reference_width);
        }
        Self::add_image_path(&mut req, image_path);
        let resp = self.send_recv(&req)?;
        // Sidecar surfaces hard errors through a stable errorCode with
        // details in the ``error`` field. Treat those as Err so callers don't
        // silently degrade to "not found" — historically this masked a
        // missing-template bug for hours during the support-select work.
        if let Some(err) = resp.get("error").and_then(|v| v.as_str()) {
            return Err(format!("find_element({template_key}): {err}").into());
        }
        if resp["found"].as_bool().unwrap_or(false) {
            let x = resp["x"].as_f64().unwrap_or(0.0);
            let y = resp["y"].as_f64().unwrap_or(0.0);
            Ok(Some(Point::new(x, y)))
        } else {
            Ok(None)
        }
    }

    /// Search for an AP recovery item icon, but only accept it when the
    /// surrounding row is enabled. Depleted rows keep the item icon visible
    /// under a dark overlay, so plain template matching is not enough. Only
    /// a located, darkened row proves the item has run out.
    pub fn find_enabled_ap_recovery_item(
        &mut self,
        image_path: Option<&Path>,
        template_key: &str,
        region: NormRect,
        threshold: f64,
    ) -> Result<ApRecoveryRow, CvError> {
        let mut req = request(
            SidecarCommand::FindElement,
            serde_json::json!({
                "templateKey": template_key,
                "region": {
                    "x": region.x,
                    "y": region.y,
                    "w": region.w,
                    "h": region.h,
                },
                "threshold": threshold,
                "requireApRecoveryEnabled": true,
            }),
        )?;
        Self::add_image_path(&mut req, image_path);
        let resp = self.send_recv(&req)?;
        if let Some(err) = resp.get("error").and_then(|v| v.as_str()) {
            return Err(format!("find_element({template_key}): {err}").into());
        }
        if resp["found"].as_bool().unwrap_or(false) {
            let x = resp["x"].as_f64().unwrap_or(0.0);
            let y = resp["y"].as_f64().unwrap_or(0.0);
            Ok(ApRecoveryRow::Enabled(Point::new(x, y)))
        } else if resp["apRecoveryRow"]["enabled"] == false
            && resp["apRecoveryRow"]["region"].is_object()
        {
            Ok(ApRecoveryRow::Depleted)
        } else {
            Ok(ApRecoveryRow::Unverified)
        }
    }

    /// Like `find_element`, but returns the full match (score + bounding box)
    /// for debug/visualization purposes.
    pub fn find_element_full(
        &mut self,
        image_path: Option<&Path>,
        template_key: &str,
        region: NormRect,
        threshold: f64,
    ) -> Result<ElementMatch, CvError> {
        let mut req = request(
            SidecarCommand::FindElement,
            serde_json::json!({
                "templateKey": template_key,
                "region": {
                    "x": region.x,
                    "y": region.y,
                    "w": region.w,
                    "h": region.h,
                },
                "threshold": threshold,
            }),
        )?;
        Self::add_image_path(&mut req, image_path);
        let resp = self.send_recv(&req)?;
        if let Some(err) = resp.get("error").and_then(|v| v.as_str()) {
            return Err(format!("find_element({template_key}): {err}").into());
        }
        let found = resp["found"].as_bool().unwrap_or(false);
        let score = resp["score"].as_f64().unwrap_or(0.0);
        let x = resp["x"].as_f64().unwrap_or(0.0);
        let y = resp["y"].as_f64().unwrap_or(0.0);
        let region = resp.get("region").and_then(|r| {
            Some(NormRect {
                x: r.get("x")?.as_f64()?,
                y: r.get("y")?.as_f64()?,
                w: r.get("w")?.as_f64()?,
                h: r.get("h")?.as_f64()?,
            })
        });
        Ok(ElementMatch {
            found,
            x,
            y,
            score,
            region,
        })
    }

    /// Look up an element by `(screen, element)` name in the loaded cv.json
    /// and run template matching for it.
    pub fn find_element_by_name(
        &mut self,
        image_path: Option<&Path>,
        screen: &str,
        element: &str,
    ) -> Result<ElementMatch, CvError> {
        let mut req = request(
            SidecarCommand::FindElementByName,
            serde_json::json!({
                "screen": screen,
                "element": element,
            }),
        )?;
        Self::add_image_path(&mut req, image_path);
        let resp = self.send_recv_with_timeout(&req, RECOVERABLE_OCR_COMMAND_TIMEOUT)?;
        if let Some(err) = resp.get("error").and_then(|v| v.as_str()) {
            if !resp.get("found").and_then(|v| v.as_bool()).unwrap_or(false) {
                return Err(CvError::Other(err.to_string()));
            }
        }
        let found = resp["found"].as_bool().unwrap_or(false);
        let score = resp["score"].as_f64().unwrap_or(0.0);
        let x = resp["x"].as_f64().unwrap_or(0.0);
        let y = resp["y"].as_f64().unwrap_or(0.0);
        let region = resp.get("region").and_then(|r| {
            Some(NormRect {
                x: r.get("x")?.as_f64()?,
                y: r.get("y")?.as_f64()?,
                w: r.get("w")?.as_f64()?,
                h: r.get("h")?.as_f64()?,
            })
        });
        Ok(ElementMatch {
            found,
            x,
            y,
            score,
            region,
        })
    }

    /// Return the mean grayscale luma for a normalized region.
    /// How complete the icon frame around each servant skill slot is, 0 to 1.
    pub fn read_skill_icon_edges(&mut self, points: &[Point]) -> Result<Vec<f64>, CvError> {
        let req = request(
            SidecarCommand::ReadSkillIconEdges,
            serde_json::json!({
                "points": points
                    .iter()
                    .map(|p| serde_json::json!({"x": p.x, "y": p.y}))
                    .collect::<Vec<_>>(),
            }),
        )?;
        let resp = self.send_recv(&req)?;
        if let Some(err) = resp.get("error").and_then(|value| value.as_str()) {
            return Err(CvError::Other(err.to_string()));
        }
        let edges: Vec<f64> = resp["edges"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|value| value.as_f64())
            .collect();
        if edges.len() != points.len() {
            return Err("read_skill_icon_edges response is incomplete".into());
        }
        Ok(edges)
    }

    pub fn read_region_luma(
        &mut self,
        image_path: Option<&Path>,
        region: NormRect,
    ) -> Result<f64, CvError> {
        let mut req = request(
            SidecarCommand::ReadRegionLuma,
            serde_json::json!({
                "region": {
                    "x": region.x,
                    "y": region.y,
                    "w": region.w,
                    "h": region.h,
                },
            }),
        )?;
        Self::add_image_path(&mut req, image_path);
        let resp = self.send_recv(&req)?;
        if let Some(err) = resp.get("error").and_then(|value| value.as_str()) {
            return Err(CvError::Other(err.to_string()));
        }
        if !resp["ok"].as_bool().unwrap_or(false) {
            return Err("read_region_luma failed".into());
        }
        Ok(resp["meanLuma"]
            .as_f64()
            .ok_or_else(|| "read_region_luma response missing meanLuma".to_string())?)
    }

    /// Check the bright selection marker above one in-battle Order Change slot.
    /// The sidecar samples all marker points from one frame without template
    /// matching, so a successful probe means it is safe to leave the slot alone.
    pub fn probe_order_change_selection(
        &mut self,
        image_path: Option<&Path>,
        slot_x: f64,
        slot_y: f64,
        server: crate::Server,
    ) -> Result<OrderChangeSelectionProbe, CvError> {
        let mut req = request(
            SidecarCommand::ProbeOrderChangeSelection,
            serde_json::json!({
                "slotX": slot_x,
                "slotY": slot_y,
                "server": server.to_string(),
            }),
        )?;
        Self::add_image_path(&mut req, image_path);
        let resp = self.send_recv(&req)?;
        if let Some(err) = resp.get("error").and_then(|value| value.as_str()) {
            return Err(CvError::Other(err.to_string()));
        }
        if !resp["ok"].as_bool().unwrap_or(false) {
            return Err("probe_order_change_selection failed".into());
        }
        Ok(serde_json::from_value(resp)
            .map_err(|err| format!("invalid order-change selection probe: {err}"))?)
    }

    /// Return mean grayscale luma and HSV saturation/value for a normalized region.
    #[allow(dead_code)] // Retained as a generic sidecar primitive for other automation flows.
    pub fn read_region_color(
        &mut self,
        image_path: Option<&Path>,
        region: NormRect,
    ) -> Result<RegionColorStats, CvError> {
        let mut req = request(
            SidecarCommand::ReadRegionLuma,
            serde_json::json!({
                "region": {
                    "x": region.x,
                    "y": region.y,
                    "w": region.w,
                    "h": region.h,
                },
            }),
        )?;
        Self::add_image_path(&mut req, image_path);
        let resp = self.send_recv(&req)?;
        if let Some(err) = resp.get("error").and_then(|value| value.as_str()) {
            return Err(CvError::Other(err.to_string()));
        }
        if !resp["ok"].as_bool().unwrap_or(false) {
            return Err("read_region_luma failed".into());
        }
        let mean_luma = resp["meanLuma"]
            .as_f64()
            .ok_or_else(|| "read_region_luma response missing meanLuma".to_string())?;
        let mean_saturation = resp["meanSaturation"]
            .as_f64()
            .ok_or_else(|| "read_region_luma response missing meanSaturation".to_string())?;
        let mean_value = resp["meanValue"]
            .as_f64()
            .ok_or_else(|| "read_region_luma response missing meanValue".to_string())?;
        Ok(RegionColorStats {
            mean_luma,
            mean_saturation,
            mean_value,
        })
    }

    /// Match a skill-use dialog and return the confirm button luma.
    pub fn probe_skill_use_dialog(
        &mut self,
        image_path: Option<&Path>,
        template_key: &str,
        dialog_region: NormRect,
        dialog_threshold: f64,
        confirm_region: NormRect,
    ) -> Result<SkillUseDialogProbe, CvError> {
        let mut req = request(
            SidecarCommand::ProbeSkillUseDialog,
            serde_json::json!({
                "templateKey": template_key,
                "dialogRegion": {
                    "x": dialog_region.x,
                    "y": dialog_region.y,
                    "w": dialog_region.w,
                    "h": dialog_region.h,
                },
                "dialogThreshold": dialog_threshold,
                "confirmRegion": {
                    "x": confirm_region.x,
                    "y": confirm_region.y,
                    "w": confirm_region.w,
                    "h": confirm_region.h,
                },
            }),
        )?;
        Self::add_image_path(&mut req, image_path);
        let resp = self.send_recv(&req)?;
        let found = resp["found"].as_bool().unwrap_or(false);
        let score = resp["score"].as_f64().unwrap_or(0.0);
        let mean_luma = resp["meanLuma"].as_f64().unwrap_or(0.0);
        let region = resp.get("region").and_then(|r| {
            Some(NormRect {
                x: r.get("x")?.as_f64()?,
                y: r.get("y")?.as_f64()?,
                w: r.get("w")?.as_f64()?,
                h: r.get("h")?.as_f64()?,
            })
        });
        let error = resp
            .get("error")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        Ok(SkillUseDialogProbe {
            found,
            score,
            mean_luma,
            region,
            error,
        })
    }

    /// Only the ordinary input guard can select the compact detector.
    pub(crate) fn compact_dialog(&mut self, region: NormRect) -> Result<OcrRegionResult, CvError> {
        let req = request(
            SidecarCommand::OcrRegion,
            serde_json::json!({
                "region": region, "compactDialog": true, "inputEpoch": self.input_epoch,
            }),
        )?;
        let reply = self.send_recv_with_timeout(&req, RECOVERABLE_OCR_COMMAND_TIMEOUT)?;
        if let Some(err) = reply.get("error").and_then(|v| v.as_str()) {
            return Err(CvError::Other(err.to_owned()));
        }
        serde_json::from_value(reply).map_err(|e| format!("invalid dialog OCR: {e}").into())
    }

    pub(crate) fn recycle_ocr_if_due(&mut self) -> Result<(), CvError> {
        let req = request(SidecarCommand::RecycleOcrIfDue, serde_json::json!({}))?;
        let reply = self.send_recv_with_timeout(&req, RECOVERABLE_OCR_COMMAND_TIMEOUT)?;
        if reply["ok"] != true {
            return Err(CvError::Other("OCR 预热未完成".into()));
        }
        Ok(())
    }

    /// Run OCR inside the given normalized region and return raw
    /// fragments plus a joined text blob.
    pub fn ocr_region(
        &mut self,
        image_path: Option<&Path>,
        region: NormRect,
    ) -> Result<OcrRegionResult, CvError> {
        self.ocr_region_inner(image_path, region, None)
    }

    /// Run OCR inside the given normalized region with an explicit per-call
    /// RapidOCR `minScore` threshold (e.g. `0.30` for safety-critical danger/cost
    /// scans without lowering thresholds for unrelated recognition calls).
    pub fn ocr_region_with_min_score(
        &mut self,
        image_path: Option<&Path>,
        region: NormRect,
        min_score: f64,
    ) -> Result<OcrRegionResult, CvError> {
        self.ocr_region_inner(image_path, region, Some(min_score.clamp(0.0, 1.0)))
    }

    fn ocr_region_inner(
        &mut self,
        image_path: Option<&Path>,
        region: NormRect,
        min_score: Option<f64>,
    ) -> Result<OcrRegionResult, CvError> {
        let mut payload = serde_json::json!({
            "region": {
                "x": region.x,
                "y": region.y,
                "w": region.w,
                "h": region.h,
            },
        });
        if let Some(score) = min_score {
            payload["minScore"] = serde_json::json!(score);
        }
        let mut req = request(SidecarCommand::OcrRegion, payload)?;
        Self::add_image_path(&mut req, image_path);
        let resp = self.send_recv_with_timeout(&req, RECOVERABLE_OCR_COMMAND_TIMEOUT)?;
        if let Some(err) = resp.get("error").and_then(|v| v.as_str()) {
            return Err(CvError::Other(err.to_string()));
        }
        Ok(serde_json::from_value::<OcrRegionResult>(resp)
            .map_err(|e| format!("invalid ocr_region response: {e}"))?)
    }

    /// CN activity titles contain isolated Roman I glyphs omitted by OCR.
    /// Pass `None` for `image_path` to read from the live scrcpy frame, and an
    /// optional `target_title` to skip redundant high-tier rechecks on other rows.
    pub fn ocr_activity(
        &mut self,
        image_path: Option<&Path>,
        region: NormRect,
        target_title: Option<&str>,
    ) -> Result<OcrRegionResult, CvError> {
        let mut payload = serde_json::json!({
            "region": region,
            "scale": 2.0,
            "completeActivityTitles": true,
        });
        if let Some(title) = target_title {
            payload["targetTitle"] = serde_json::json!(title);
        }
        let mut req = request(SidecarCommand::OcrRegion, payload)?;
        Self::add_image_path(&mut req, image_path);
        let response = self.send_recv_with_timeout(&req, RECOVERABLE_OCR_COMMAND_TIMEOUT)?;
        if let Some(error) = response.get("error").and_then(|e| e.as_str()) {
            return Err(error.to_owned().into());
        }
        serde_json::from_value(response).map_err(|e| format!("invalid activity OCR: {e}").into())
    }

    /// Read the servant-enhancement level pair (``current/max``) using the
    /// sidecar's digit-template mapper.
    pub fn read_level_digits(
        &mut self,
        image_path: Option<&Path>,
        region: NormRect,
    ) -> Result<LevelDigitsResult, CvError> {
        let mut req = request(
            SidecarCommand::ReadLevelDigits,
            serde_json::json!({
                "region": {
                    "x": region.x,
                    "y": region.y,
                    "w": region.w,
                    "h": region.h,
                },
            }),
        )?;
        Self::add_image_path(&mut req, image_path);
        let resp = self.send_recv(&req)?;
        if let Some(err) = resp.get("error").and_then(|v| v.as_str()) {
            return Err(CvError::Other(err.to_string()));
        }
        Ok(serde_json::from_value::<LevelDigitsResult>(resp)
            .map_err(|e| format!("invalid read_level_digits response: {e}"))?)
    }
}

mod battle;
mod enhancement;
mod interlude;
mod rank_up_quest;
mod support;
mod team_verification;
pub(crate) use team_verification::{GrandCeArtwork, GrandCeObservation, OwnedGrandCeFrame};
mod template_matching;

#[cfg(test)]
mod storm_stock_tests {
    use super::*;
    use crate::commands::automation::cn_storm_pod_shop::{stock_decision, StockDecision};

    #[test]
    fn verified_inventory_and_unknown_keep_distinct_wire_states() {
        for owned in 0..=9 {
            assert_eq!(
                parse_storm_stock_response(&serde_json::json!({"owned": owned})),
                Ok(Some(owned))
            );
        }
        assert_eq!(
            parse_storm_stock_response(&serde_json::json!({"owned": null})),
            Ok(None)
        );
        for response in [
            serde_json::json!({}),
            serde_json::json!({"owned": -1}),
            serde_json::json!({"owned": 10}),
            serde_json::json!({"owned": "0"}),
            serde_json::json!({"owned": 0.5}),
            serde_json::json!({"owned": 0, "error": "stale sidecar"}),
        ] {
            assert!(parse_storm_stock_response(&response).is_err());
        }
        let request = request(
            SidecarCommand::ReadStormStock,
            serde_json::json!({"imagePath":"frame.png", "repeat":true}),
        )
        .unwrap();
        assert_eq!(request["cmd"], "read_storm_stock");
        assert_eq!(request["repeat"], true);
    }

    #[test]
    fn captured_full_stock_responses_continue_without_restock() {
        // Frozen runtime results for the same TeamConfirm screenshot at
        // 1280, 1920 and 2560 pixels; the first response is set_server.
        let responses: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("fixtures/storm-stock-team-confirm.json")).unwrap();
        assert_eq!(responses.len(), 4);
        for response in &responses[1..] {
            let owned = parse_storm_stock_response(response).unwrap();
            assert_eq!(owned, Some(9));
            assert_eq!(stock_decision(owned, 1), StockDecision::Ready);
        }
        let unknown = parse_storm_stock_response(&serde_json::json!({"owned":null})).unwrap();
        assert_eq!(stock_decision(unknown, 1), StockDecision::ReadAgain);
    }
}
