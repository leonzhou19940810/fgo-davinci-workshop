use crate::runner::clock::{Clock, VirtualClock};
use std::path::Path;
use std::time::Duration;

#[test]
fn runner_clock_boundary_rejects_direct_time_calls() {
    fn scan(dir: &Path, pattern: &regex::Regex, failures: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_stem().unwrap().to_str().unwrap();
            if name == "tests" || name.ends_with("_tests") {
                continue;
            }
            if path.is_dir() {
                scan(&path, pattern, failures);
                continue;
            }
            if !path.ends_with("clock.rs") && path.extension().is_some_and(|e| e == "rs") {
                let source = std::fs::read_to_string(&path).unwrap();
                // A few production files also have an inline test module.
                let mut test_attr = false;
                let mut test_module = false;
                for (i, line) in source.lines().enumerate() {
                    if test_module {
                        if line == "}" {
                            test_module = false;
                        }
                        continue;
                    }
                    if test_attr && line.starts_with("mod ") && line.ends_with('{') {
                        test_module = true;
                    }
                    test_attr = line == "#[cfg(test)]";
                    let code = line.split("//").next().unwrap();
                    if pattern.is_match(code) {
                        failures.push(format!("{}:{} {}", path.display(), i + 1, line.trim()));
                    }
                }
            }
        }
    }
    let pattern =
        regex::Regex::new(r"\b(?:thread\s*::\s*sleep|Instant\s*::\s*now)\s*\(|\.elapsed\s*\(\s*\)")
            .unwrap();
    let mut failures = vec![];
    scan(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src/runner"),
        &pattern,
        &mut failures,
    );
    assert!(
        failures.is_empty(),
        "bypassed Clock:\n{}",
        failures.join("\n")
    );
}

#[test]
fn virtual_time_isolated_and_post_result_wait_independent_of_poll_frequency() {
    let other = VirtualClock::default();
    let untouched = other.now();
    for step in [1, 16, 160, 500, 970] {
        let clock = VirtualClock::default();
        let start = clock.now();
        let budget = crate::runner::engine::unknown_screen_budget(100, true, true);
        assert!(budget >= Duration::from_secs(65));
        while clock.elapsed(start) < budget {
            clock.sleep(Duration::from_millis(step));
        }
        assert!(clock.elapsed(start) < budget + Duration::from_millis(step));
    }
    assert_eq!(other.elapsed(untouched), Duration::ZERO);
    assert_eq!(
        crate::runner::engine::unknown_screen_budget(100, false, true),
        Duration::from_secs(50)
    );
    assert_eq!(
        crate::runner::engine::unknown_screen_budget(300, true, true),
        Duration::from_secs(150)
    );
}

#[test]
fn loading_deadline_survives_retry_and_only_manual_verification_restarts_it() {
    use crate::runner::{BattleFlowEvent, BattleLoadGate, BattleLoadSource, BattleState, Screen};
    let clock = VirtualClock::default();
    let mut state = BattleState::new();
    let mut start = clock.now();
    let tap = |at| BattleFlowEvent::QuestStartTapped {
        source: BattleLoadSource::TeamConfirm,
        at,
    };
    state.transition(tap(start));
    let observe = |state: &mut BattleState, screen| {
        let event = state.battle_load_observation(screen, clock.now(), 100);
        state.transition(event).battle_load_gate.unwrap()
    };
    for _ in 0..1000 {
        clock.sleep(Duration::from_millis(20));
        assert_eq!(
            observe(&mut state, Screen::Unknown),
            BattleLoadGate::Waiting
        );
    }
    state.transition(tap(clock.now()));
    clock.sleep(Duration::from_secs(159));
    assert_eq!(
        observe(&mut state, Screen::Unknown),
        BattleLoadGate::Waiting
    );
    clock.sleep(Duration::from_secs(1));
    assert_eq!(
        observe(&mut state, Screen::Unknown),
        BattleLoadGate::TimedOut
    );
    start = clock.now();
    state.resume_after_team_verification(start);
    clock.sleep(Duration::from_secs(179));
    assert_eq!(
        observe(&mut state, Screen::Unknown),
        BattleLoadGate::Waiting
    );
    clock.sleep(Duration::from_secs(1));
    assert_eq!(
        observe(&mut state, Screen::Battle),
        BattleLoadGate::NotWaiting
    );
}
