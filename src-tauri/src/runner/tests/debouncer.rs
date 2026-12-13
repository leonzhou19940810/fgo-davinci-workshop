use super::*;

#[test]
fn chaos_resume_result_flicker_does_not_restart_input_or_extend_the_deadline() {
    use crate::runner::clock::{Clock, VirtualClock};
    let mut screens = debouncer::ScreenDebouncer::default();
    let clock = VirtualClock::default();
    let budget = Duration::from_secs(65);
    let loot = Screen::BattleResultLoot;
    assert_eq!(
        screens.observe(loot, true, clock.now(), budget).unwrap(),
        loot
    );
    for noisy in [
        Screen::Battle,
        Screen::Attack,
        Screen::Unknown,
        Screen::TeamConfirm,
        Screen::Battle,
    ] {
        clock.sleep(Duration::from_secs(10));
        assert_eq!(
            screens.observe(noisy, true, clock.now(), budget).unwrap(),
            Screen::Unknown
        );
        assert_eq!(screens.previous(noisy), loot);
    }
    clock.sleep(Duration::from_secs(15));
    assert!(screens.observe(loot, true, clock.now(), budget).is_err());
    assert_eq!(
        screens
            .observe(Screen::APRecovery, true, clock.now(), budget)
            .unwrap(),
        Screen::APRecovery
    );
    assert_eq!(screens.previous(Screen::Unknown), Screen::Unknown);
    assert_eq!(
        screens.observe(loot, false, clock.now(), budget).unwrap(),
        loot
    );
    assert_eq!(
        screens
            .observe(Screen::Attack, false, clock.now(), budget)
            .unwrap(),
        Screen::Attack
    );
    assert_eq!(screens.previous(Screen::Unknown), Screen::Unknown);
}
