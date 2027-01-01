//! Rust-side vocabulary for the line-delimited JSON sidecar protocol.
//!
//! Payloads remain JSON because individual CV operations evolve quickly, but
//! command names live in one typed list so spelling drift is caught at compile
//! time and the protocol surface is easy to audit.

#[derive(Debug, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SidecarCommand {
    Detect,
    ConfigureRecognitionDiagnostics,
    GetRecognitionDiagnostics,
    FindCommandCards,
    FindEmberMaterials,
    FindElement,
    FindElementByName,
    FindEnhancementServantGrid,
    FindInterludeRows,
    FindItemGrid,
    FindNoblePhantasms,
    FindRankUpQuestRows,
    FindRegion,
    FindSupports,
    GetFrame,
    FreezeStreamFrame,
    VerifyConfirmation,
    ClearFrozenFrame,
    LoadConfig,
    LoadTemplates,
    OcrRegion,
    Ping,
    ProbeOrderChangeSelection,
    ProbeSkillUseDialog,
    SampleSkillState,
    ProbeBattleReady,
    Quit,
    ReadBattleScene,
    ReadBondLevelUp,
    ReadTeapot,
    ReadQuestItems,
    ReadStormStock,
    ReadEmberStock,
    ReadCnFreeQuest,
    ReadCnStoryList,
    FindCnMapNextMarker,
    FindCnTerminalBannerBadges,
    ReadSupportClassTab,
    ReadCnTerminalHud,
    ReadCraftEssenceGrid,
    ReadCraftEssenceMainTarget,
    ReadLevelDigits,
    ReadRegionLuma,
    ReadSkillIconEdges,
    RecognizeOwnedGrandCe,
    ReleaseOcr,
    RecycleOcrIfDue,
    SetDigitRecognitionMode,
    SetSequenceRecognitionMode,
    SetServer,
    StartStream,
    StopStream,
    ScrcpyTouch,
    VerifySupportCe,
    VerifyTeamSlots,
}

/// Commands that only observe, or replace the frozen frame they set. Repeating
/// one after a lost reply can neither touch the device nor change a setting.
pub(super) fn is_repeatable(request: &serde_json::Value) -> bool {
    request["cmd"].as_str().is_some_and(|command| {
        ["find_", "read_", "probe_", "verify_"]
            .iter()
            .any(|prefix| command.starts_with(prefix))
            || matches!(
                command,
                "detect"
                    | "ocr_region"
                    | "sample_skill_state"
                    | "recognize_owned_grand_ce"
                    | "get_frame"
                    | "freeze_stream_frame"
                    | "clear_frozen_frame"
            )
    })
}

pub(super) fn request(
    command: SidecarCommand,
    fields: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let mut object = fields
        .as_object()
        .cloned()
        .ok_or_else(|| "sidecar request payload must be a JSON object".to_string())?;
    object.insert(
        "cmd".to_string(),
        serde_json::to_value(command).map_err(|error| error.to_string())?,
    );
    Ok(serde_json::Value::Object(object))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_and_configuration_commands_are_never_repeated() {
        use SidecarCommand::*;
        for command in [
            ScrcpyTouch,
            StartStream,
            StopStream,
            LoadConfig,
            LoadTemplates,
            SetServer,
            ReleaseOcr,
            Quit,
        ] {
            assert!(!is_repeatable(&request(command, serde_json::json!({})).unwrap()));
        }
        for command in [Detect, OcrRegion, FindElement, FreezeStreamFrame] {
            assert!(is_repeatable(&request(command, serde_json::json!({})).unwrap()));
        }
    }

    #[test]
    fn command_names_use_python_protocol_spelling() {
        let value = request(
            SidecarCommand::FindSupports,
            serde_json::json!({ "expectedName": "Mash" }),
        )
        .unwrap();

        assert_eq!(value["cmd"], "find_supports");
        assert_eq!(value["expectedName"], "Mash");

        let mode = request(
            SidecarCommand::SetDigitRecognitionMode,
            serde_json::json!({ "mode": "shadow" }),
        )
        .unwrap();
        assert_eq!(mode["cmd"], "set_digit_recognition_mode");
        let sequence_mode = request(
            SidecarCommand::SetSequenceRecognitionMode,
            serde_json::json!({ "mode": "shadow" }),
        )
        .unwrap();
        assert_eq!(sequence_mode["cmd"], "set_sequence_recognition_mode");
    }
}
