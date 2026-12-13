//! Build the same worker with no app handle, transport or sidecar.
use super::*;

impl Runner {
    pub(crate) fn offline(
        config: RunConfig,
        scenes: Vec<BattleScene>,
        run: &BattleRunHandle,
        clock: Arc<dyn clock::Clock>,
        observations: Box<dyn io::ObservationPort>,
        touch: Box<dyn TouchBackend>,
    ) -> Self {
        Self::from_io(
            io::RunnerIo::Offline(observations),
            clock,
            touch,
            config,
            scenes,
            false,
            vec![],
            run.state.clone(),
            run.cancel.clone(),
            run.stop_after_current.clone(),
            (1920, 1080),
            (1920, 1080),
            None,
            None,
            vec![],
            Server::Cn,
            None,
            None,
            run.progress.clone(),
            run.team_verification.clone(),
            TeamCheckPlan {
                formation: vec![],
                owned_grand: vec![],
            },
            None,
            #[cfg(dev)]
            uuid::Uuid::nil(),
        )
    }
}
