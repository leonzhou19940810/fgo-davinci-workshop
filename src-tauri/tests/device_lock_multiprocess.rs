//! Exercise the private production file locks and lease ownership code directly.
//! No profile database or real transport is present in these temporary roots.
#[allow(dead_code)]
#[path = "../src/device_operation/cancellation.rs"]
mod cancellation;
#[path = "../src/device_operation/shared.rs"]
mod shared;
#[allow(dead_code)]
#[path = "../src/storage.rs"]
mod storage;
#[allow(dead_code)]
#[path = "../src/sync_util.rs"]
mod sync_util;

// The production conflict diagnostic has an optional display-name lookup.
// This test has no registered profiles. It still reads/writes real owner JSON.
mod profiles {
    pub fn stored_name(_: &std::path::Path, _: uuid::Uuid) -> Option<String> {
        None
    }
}

use cancellation::OperationCancellation;
use shared::SharedDevices;
use std::fs;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq)]
enum Resource {
    Device(&'static str),
    Server,
}
use Resource::{Device, Server};

#[derive(Clone, Copy, PartialEq)]
enum End {
    Drop,
    Abrupt,
    Cancel,
    TwoGuards,
    CloneOnly,
}
use End::*;

const A: Resource = Device("offline-A");
const B: Resource = Device("offline-B");

struct Case {
    held: Resource,
    requested: Resource,
    end: End,
    same_profile: bool,
    allowed_while_held: bool,
    unknown: Option<Resource>,
}

// Files are IPC barriers only. Waiting never grants a lock or deletes one.
fn mark(root: &Path, event: &str) {
    fs::write(root.join(event), b"1").unwrap();
}

fn await_event(root: &Path, event: &str, child: Option<&mut Child>) {
    let mut child = child;
    let deadline = Instant::now() + Duration::from_secs(20);
    while !root.join(event).exists() {
        if let Some(child) = child.as_mut() {
            assert!(
                child.try_wait().unwrap().is_none(),
                "child exited before {event}"
            );
        }
        assert!(Instant::now() < deadline, "missing IPC event {event}");
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn devices_with_aliases(root: &Path, profile: Uuid, case: &Case) -> SharedDevices {
    let mut devices = SharedDevices::new(root, profile);
    let unknown = match case.unknown {
        Some(Device(serial)) => serial,
        _ => "",
    };
    devices.set_boot_probe(unknown.into(), |missing, serial| {
        if missing == Path::new(serial) {
            return None;
        }
        Some(
            match serial {
                "offline-B" => "4f040df5-945b-4e91-a337-ed4c6c47c3bd",
                _ => "c63a9905-b9a5-4750-aa04-42c73939b5e2",
            }
            .into(),
        )
    });
    devices
}

fn holder(root: &Path, case: &Case) {
    let devices = devices_with_aliases(root, Uuid::from_u128(1), case);
    let token = OperationCancellation::with_devices(Some(devices.clone()));
    let observer = token.clone();
    let mut guard = Some(token.acquire_lease_guard());
    let mut second = (case.end == TwoGuards).then(|| token.acquire_lease_guard());
    let restart = match case.held {
        Server => Some(devices.reserve_adb_restart().unwrap()),
        Device(serial) => {
            token.bind_device(serial).unwrap();
            None
        }
    };
    match case.end {
        Cancel => token.cancel(), // the worker has not unwound yet
        TwoGuards | CloneOnly => drop(guard.take()),
        _ => {}
    }
    mark(root, "held");
    await_event(root, "release", None);
    if case.end == Abrupt {
        // Intentionally skip destructors. The OS must close the open handles.
        std::process::exit(0);
    }
    drop((guard, second.take(), restart));
    mark(root, "dropped");
    await_event(root, "done", None);
    // A UI clone may outlive the worker, but cannot re-bind a dead lease.
    if let Device(serial) = case.held {
        assert!(observer.bind_device(serial).is_err());
    }
}

fn attempt(devices: &SharedDevices, resource: Resource) -> Result<(), String> {
    match resource {
        Server => devices.reserve_adb_restart().map(drop),
        Device(serial) => devices.reserve_device(serial).map(drop),
    }
}

fn contender(root: &Path, case: &Case) {
    let profile = Uuid::from_u128(if case.same_profile { 1 } else { 2 });
    let devices = devices_with_aliases(root, profile, case);
    let result = attempt(&devices, case.requested);
    if case.allowed_while_held {
        result.unwrap();
    } else {
        let error = result.expect_err("concurrent exclusive access");
        let reason = match (case.held, case.requested) {
            (_, Server) => "正在使用 ADB 设备",
            (Server, _) => "连接正在重置",
            _ if case.unknown == Some(case.requested) => "无法核验本设备物理身份",
            _ if case.unknown == Some(case.held) => "其他设备任务的物理身份尚未确认",
            _ => "另一个账号窗口使用",
        };
        assert!(error.contains(reason), "unexpected lock error: {error}");
    }
    mark(root, "attempted");
    await_event(root, "retry", None);
    // Exactly one new reservation after explicit release/confirmed process
    // exit. A stale advisory JSON file must never prevent OS acquisition.
    attempt(&devices, case.requested).unwrap();
    attempt(&devices, case.held).unwrap();
    mark(root, "acquired");
}

fn spawn_worker(root: &Path, test: &str, role: &str) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env("DAVINCI_LOCK_TEST_ROOT", root)
        .env("DAVINCI_LOCK_TEST_ROLE", role)
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
}

fn run(test: &str, case: Case) {
    if let Some(root) = std::env::var_os("DAVINCI_LOCK_TEST_ROOT") {
        match std::env::var("DAVINCI_LOCK_TEST_ROLE").unwrap().as_str() {
            "holder" => holder(Path::new(&root), &case),
            "contender" => contender(Path::new(&root), &case),
            _ => panic!("unexpected role"),
        }
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let mut first = spawn_worker(root, test, "holder");
    await_event(root, "held", Some(&mut first));
    let mut second = spawn_worker(root, test, "contender");
    assert_ne!(first.id(), second.id());
    await_event(root, "attempted", Some(&mut second));
    mark(root, "release");
    if case.end == Abrupt {
        assert!(first.wait().unwrap().success());
    } else {
        await_event(root, "dropped", Some(&mut first));
    }
    mark(root, "retry");
    assert!(second.wait().unwrap().success());
    assert!(root.join("acquired").exists());
    mark(root, "done");
    assert!(first.wait().unwrap().success());
    let files: Vec<_> = fs::read_dir(root.join("device-locks"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert!(files
        .iter()
        .all(|p| p.extension().is_some_and(|e| e == "lock")));
    let has_device = case.held != Server || case.requested != Server;
    assert_eq!(
        files
            .iter()
            .any(|p| p.ends_with("physical-identity-barrier.lock")),
        has_device
    );
    // Permanent files: server, identity barrier, one per transport and per known boot.
    let expected = match (case.held, case.requested) {
        (Server, Server) => 1,
        (A, B) => 6,
        (Device(a), Device(b)) if a != b => 5,
        _ => 4,
    };
    assert_eq!(files.len(), expected);
}

macro_rules! pair {
    ($name:ident, $held:expr, $requested:expr, $end:expr, $same:expr, $allowed:expr) => {
        #[test]
        fn $name() {
            run(
                stringify!($name),
                Case {
                    held: $held,
                    requested: $requested,
                    end: $end,
                    same_profile: $same,
                    allowed_while_held: $allowed,
                    unknown: None,
                },
            );
        }
    };
}

fn alias_failure(test: &str, unknown: Resource) {
    run(
        test,
        Case {
            held: Device("127.0.0.1:5555"),
            requested: Device("emulator-5554"),
            end: Drop,
            same_profile: false,
            allowed_while_held: false,
            unknown: Some(unknown),
        },
    );
}

#[test]
fn known_holder_excludes_unknown_alias() {
    alias_failure(
        "known_holder_excludes_unknown_alias",
        Device("emulator-5554"),
    );
}

#[test]
fn unknown_holder_excludes_known_alias() {
    alias_failure(
        "unknown_holder_excludes_known_alias",
        Device("127.0.0.1:5555"),
    );
}

pair!(
    pair_aliases_across_processes_and_profiles,
    Device("127.0.0.1:5555"),
    Device("emulator-5554"),
    Drop,
    false,
    false
);
pair!(
    pair_same_device_different_profiles,
    A,
    A,
    Drop,
    false,
    false
);
pair!(pair_same_device_same_profile, A, A, Drop, true, false);
pair!(pair_different_devices_can_overlap, A, B, Drop, false, true);
pair!(pair_device_excludes_restart, A, Server, Drop, false, false);
pair!(pair_restart_excludes_device, Server, A, Drop, false, false);
pair!(
    pair_restart_excludes_restart,
    Server,
    Server,
    Drop,
    false,
    false
);
pair!(
    pair_cancel_does_not_release_live_worker,
    A,
    A,
    Cancel,
    false,
    false
);
pair!(pair_second_guard_keeps_lease, A, A, TwoGuards, false, false);
pair!(pair_clone_cannot_extend_lease, A, A, CloneOnly, false, true);
pair!(pair_os_reclaims_crashed_owner, A, A, Abrupt, false, false);
