use super::*;
use sha2::{Digest, Sha256};

/// Only a prefix of individually identifiable servant skills is resumable.
/// Never infer the state of a swap, menu, dialog or repeated slot.
fn unambiguous_slots(turn: &BattleTurn) -> Vec<Point> {
    let mut points = Vec::new();
    for action in turn_preparation_actions(turn) {
        let Action::Servant {
            servant, skill, id, ..
        } = action
        else {
            break;
        };
        let Some(point) = skill_position(servant.as_deref(), skill.as_deref()) else {
            break;
        };
        if id.is_empty() || points.contains(&point) {
            break;
        }
        points.push(point);
    }
    points
}

impl Runner {
    pub(crate) fn attach_attempt(
        &mut self,
        session: AttemptSession,
        serial: Option<&str>,
        revision: u64,
        generation: u64,
    ) -> Result<(), String> {
        session.check_device(serial, revision, generation)?;
        let id = session.data.identity.as_ref().ok_or(UNPROVEN)?;
        if !self.config.chapter_clear
            || self.config.story_clear
            || self.server != Server::Cn
            || self.config.project_id != id.project
            || self.config.max_mission_runs != Some(1)
            || !self.config.verify_skill_activation
            || self.config.repeat_mission
            || self.config.use_teapot
            || self.config.use_storm_pod
            || !self.config.ap_recovery_items.is_empty()
        {
            return Err(UNPROVEN.into());
        }
        if self.advanced_mode {
            return if session.is_resume() {
                Err(UNPROVEN.into())
            } else {
                Ok(())
            };
        }
        if session.is_resume() {
            let (scene, turn) = session.data.position.ok_or(UNPROVEN)?;
            self.scenes
                .get(scene)
                .and_then(|s| s.turns.get(turn))
                .ok_or(UNPROVEN)?;
            self.battle.current_scene_index = scene;
            self.battle.current_turn_index = turn;
            self.battle.last_screen_scene = Some(scene as u32 + 1);
        }
        self.attempt = Some(session);
        Ok(())
    }

    pub(in crate::runner) fn resume_pending(&self) -> bool {
        self.attempt.as_ref().is_some_and(AttemptSession::is_resume)
    }

    pub(in crate::runner) fn begin_skill_sequence(
        &mut self,
        turn: &BattleTurn,
    ) -> AutomationResult<usize> {
        let Some(mut session) = self.attempt.take() else {
            return Ok(0);
        };
        let points = unambiguous_slots(turn);
        let position = (
            self.battle.current_scene_index,
            self.battle.current_turn_index,
        );
        let digest = serde_json::to_vec(&(&self.config, &self.scenes, turn))
            .map(|bytes| format!("{:x}", Sha256::digest(bytes)))
            .map_err(|err| err.to_string())?;
        let data = &mut session.data;
        let offset = if session.resuming {
            let next = data.next.ok_or(UNPROVEN)?;
            if data.position != Some(position)
                || data.plan_digest != digest
                || next >= points.len()
                || session.store.load()? != *data
            {
                return Err(UNPROVEN.into());
            }
            // Revalidate under the battle lease, not just the earlier menu
            // lease. No gesture is allowed while the evidence is incomplete.
            for frame in 0..2 {
                if frame > 0 {
                    self.clock.sleep(SKILL_POLL_INTERVAL);
                }
                if self.is_cancelled()
                    || !self
                        .observations()
                        .battle_frame(&points[..=next])?
                        .proves(data)
                {
                    return Err(UNPROVEN.into());
                }
            }
            data.battle_generation = Some(session.expected_generation);
            data.phase = Phase::Confirmed;
            session.resume_baseline = Some(data.baselines[next]);
            data.baselines.truncate(next);
            session.store.save(data)?;
            session.resuming = false;
            next
        } else {
            data.position = Some(position);
            data.plan_digest = digest;
            data.anchor = if points.is_empty() {
                None
            } else {
                self.observations()
                    .ocr(HUD_AREA)
                    .recoverable()?
                    .ok()
                    .and_then(|v| battle_fingerprint(&v.fragments))
                    .filter(BattleFingerprint::has_turn)
            };
            data.next = (!points.is_empty()).then_some(0);
            data.phase = Phase::Incomplete;
            data.baselines.clear();
            0
        };
        self.attempt = Some(session);
        Ok(offset)
    }

    pub(in crate::runner) fn arm_skill(
        &mut self,
        turn: &BattleTurn,
        index: usize,
        slot: Option<(Point, f64)>,
    ) -> AutomationResult<()> {
        let Some(session) = self.attempt.as_mut() else {
            return Ok(());
        };
        let data = &mut session.data;
        if let Some(original) = session.resume_baseline.take() {
            if data.next != Some(index)
                || !slot.is_some_and(|(_, level)| (original - level).abs() <= original * 0.10)
            {
                return Err(UNPROVEN.into());
            }
        }
        if data.next != Some(index) {
            return Ok(());
        }
        if let Some((_, pre)) = slot.filter(|(pos, pre)| {
            (35.0..=255.0).contains(pre) && unambiguous_slots(turn).get(index) == Some(pos)
        }) {
            data.baselines.push(pre);
            data.phase = Phase::InFlight;
        } else {
            data.next = None;
            data.phase = Phase::Incomplete;
        }
        session.store.save(data)?;
        Ok(())
    }

    pub(in crate::runner) fn confirm_skill(&mut self, index: usize) -> AutomationResult<()> {
        if let Some(session) = self.attempt.as_mut() {
            let data = &mut session.data;
            if data.phase == Phase::InFlight && data.next == Some(index) {
                data.next = Some(index + 1);
                data.phase = Phase::Confirmed;
                session.store.save(data)?;
            }
        }
        Ok(())
    }

    pub(in crate::runner) fn record_skill_miss(
        &mut self,
        turn: &BattleTurn,
        index: usize,
    ) -> AutomationResult<()> {
        let Some(session) = self.attempt.as_ref() else {
            return Ok(());
        };
        if session.data.phase != Phase::InFlight
            || session.data.next != Some(index)
            || session.data.anchor.is_none()
            || self.is_cancelled()
        {
            return Ok(());
        }
        let points = unambiguous_slots(turn);
        let Some(slots) = points.get(..=index) else {
            return Ok(());
        };
        let frame = self.observations().battle_frame(slots)?;
        if self.is_cancelled() {
            return Ok(());
        }
        if let Some(session) = self.attempt.as_mut() {
            if frame.proves(&session.data) {
                session.data.phase = Phase::Missed;
                session.store.save(&session.data)?;
            }
        }
        Ok(())
    }
}
