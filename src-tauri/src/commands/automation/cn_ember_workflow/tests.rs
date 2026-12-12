use super::engine::finished_normally;
use crate::runner::RunnerState;
#[test]
fn interrupted_or_short_battles_do_not_feed_the_servant() {
    assert!(finished_normally(
        &RunnerState::Finished,
        2,
        2,
        false,
        false
    ));
    assert!(!finished_normally(
        &RunnerState::Finished,
        1,
        2,
        false,
        false
    ));
    assert!(!finished_normally(
        &RunnerState::Finished,
        2,
        2,
        true,
        false
    ));
    assert!(!finished_normally(
        &RunnerState::Finished,
        2,
        2,
        false,
        true
    ));
    assert!(!finished_normally(&RunnerState::Idle, 2, 2, false, false));
}
