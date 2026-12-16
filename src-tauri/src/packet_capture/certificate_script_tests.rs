//! Run the real installer with isolated fake namespaces, never with ADB/root.
use super::{
    install_certificate, root_shell, target, APEX_INSTALL_SCRIPT, CA, CERT_PATHS, INSTALL_SCRIPT,
};
use crate::Server;
use sha2::{Digest, Sha256};
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Output};

struct Device {
    dir: tempfile::TempDir,
}

impl Device {
    fn new() -> Self {
        let device = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        fs::create_dir(device.path("bin")).unwrap();
        fs::create_dir(device.path("packages")).unwrap();
        fs::write(device.path("source.crt"), b"reqable certificate").unwrap();
        fs::write(device.path("original.crt"), b"reqable certificate").unwrap();
        fs::write(device.path("packages/zygote"), "100").unwrap();
        fs::write(device.path("packages/zygote64"), "200").unwrap();
        fs::write(device.path("packages/com.reqable.android"), "300").unwrap();
        fs::write(device.path("packages/com.bilibili.fatego"), "400").unwrap();
        for pid in [100, 200, 300, 400] {
            fs::create_dir_all(device.path(&format!("proc/{pid}/ns"))).unwrap();
            std::os::unix::fs::symlink(
                format!("mnt:[{pid}]"),
                device.path(&format!("proc/{pid}/ns/mnt")),
            )
            .unwrap();
            fs::create_dir_all(device.store(pid)).unwrap();
            // Different namespaces deliberately have different original roots.
            fs::write(
                device.store(pid).join(format!("original-{pid}.0")),
                format!("root-{pid}"),
            )
            .unwrap();
        }
        let mock = r#"#!/bin/sh
set -eu
case "${0##*/}" in
  id) echo 0 ;;
  pidof) test -s "$MOCK_ROOT/packages/$1" && cat "$MOCK_ROOT/packages/$1" ;;
  getenforce)
    test "${MOCK_SELINUX:-}" != missing || exit 127
    test "${MOCK_SELINUX:-}" != failed || exit 1
    echo "${MOCK_SELINUX:-Disabled}" ;;
  log) echo "$*" >> "$MOCK_ROOT/log" ;;
  cp)
    if test -n "${MOCK_NO_XATTR:-}" && test "$1" = -a; then exit 1; fi
    exec /bin/cp "$@" ;;
  chown) : ;;
  chcon) echo called > "$MOCK_ROOT/chcon"; exit 1 ;;
  sha256sum)
    if cmp -s "$1" "$MOCK_ROOT/original.crt"; then echo "$MOCK_HASH  $1"; else echo "invalid  $1"; fi ;;
  nsenter)
    pid=${1#--mount=}; pid=${pid%/ns/mnt}; pid=${pid##*/}
    test "$pid" != "${MOCK_DENY_ENTER:-}" || exit 1
    shift 2
    command=$(printf %s "$3" | sed "s|/cacerts|$MOCK_ROOT/proc/$pid/root/cacerts|g")
    export MOCK_PID=$pid
    exec /bin/sh -c "$command" ;;
  mount)
    echo "mount $MOCK_PID" >> "$MOCK_ROOT/operations"
    test "$MOCK_PID" != "${MOCK_FAIL_MOUNT:-}" || exit 1
    if test "$MOCK_PID" = "${MOCK_BAD_READBACK:-}"; then rm "$3/cafebabe.0"; fi
    mv "$4" "$4.original"
    ln -s "$3" "$4"
    if test -n "${MOCK_INHERIT:-}" && test "$MOCK_PID" = 400; then
      child=$MOCK_ROOT/proc/$MOCK_INHERIT
      mkdir -p "$child/ns" "$child/root/cacerts.original"
      ln -s "mnt:[$MOCK_INHERIT]" "$child/ns/mnt"
      ln -s "$MOCK_ROOT/staging/100" "$child/root/cacerts"
    fi
    if test "$MOCK_PID" = "${MOCK_STOP_REQABLE:-}"; then rm "$MOCK_ROOT/packages/com.reqable.android"; fi ;;
  umount)
    echo "umount $MOCK_PID" >> "$MOCK_ROOT/operations"
    test "$MOCK_PID" != "${MOCK_FAIL_ROLLBACK:-}" || exit 1
    rm "$1"
    mv "$1.original" "$1" ;;
esac
"#;
        for name in [
            "id",
            "pidof",
            "getenforce",
            "log",
            "cp",
            "chown",
            "chcon",
            "sha256sum",
            "nsenter",
            "mount",
            "umount",
        ] {
            let path = device.path(&format!("bin/{name}"));
            fs::write(&path, mock).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        device
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
    fn store(&self, pid: u32) -> PathBuf {
        self.path(&format!("proc/{pid}/root/cacerts"))
    }

    fn run(&self, env: &[(&str, &str)]) -> Output {
        self.run_for(Server::Cn, env)
    }

    fn run_for(&self, server: Server, env: &[(&str, &str)]) -> Output {
        self.run_for_package(server, target::package(server), env)
    }

    fn run_for_package(&self, server: Server, package: &str, env: &[(&str, &str)]) -> Output {
        let script = APEX_INSTALL_SCRIPT
            .replace("__GAME_PACKAGE__", package)
            .replace("__GAME_LABEL__", target::label(server))
            .replace(
                "trust_dir=/apex/com.android.conscrypt/cacerts",
                "trust_dir=/cacerts",
            );
        self.run_script(&script, env)
    }

    fn run_legacy(&self, env: &[(&str, &str)]) -> Output {
        // On legacy Android the shell and Reqable see the same trust store.
        let script = INSTALL_SCRIPT
            .replace("/proc/$pid/root$trust_dir", "/proc/$pid/root/cacerts")
            .replace("/system/etc/security/cacerts", "/proc/300/root/cacerts");
        self.run_script(&script, env)
    }

    fn run_script(&self, script: &str, env: &[(&str, &str)]) -> Output {
        let hash = format!("{:x}", Sha256::digest(b"reqable certificate"));
        let script = script
            .replace("__CERT_PATH__", self.path("source.crt").to_str().unwrap())
            .replace(
                "/data/local/tmp/mash-capture-ca-__SESSION_ID__",
                self.path("staging").to_str().unwrap(),
            )
            .replace("__SOURCE_SHA256__", &hash)
            .replace("__SUBJECT_HASH__", "cafebabe")
            .replace("/proc/", &format!("{}/proc/", self.dir.path().display()))
            .replace("/system/bin/sh", "/bin/sh");
        std::process::Command::new("/bin/sh")
            .args(["-c", &script])
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.path("bin").display()),
            )
            .env("MOCK_ROOT", self.dir.path())
            .env("MOCK_PID", "300")
            .env("MOCK_HASH", hash)
            .envs(env.iter().copied())
            .output()
            .unwrap()
    }

    fn operations(&self) -> String {
        fs::read_to_string(self.path("operations")).unwrap_or_default()
    }
}

fn assert_success(output: &Output, marker: &str) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), marker);
}

#[test]
fn failed_chcon_is_tolerated_only_outside_enforcing_mode() {
    for installer in [Device::run_legacy, Device::run] {
        let device = Device::new();
        let output = installer(&device, &[("MOCK_SELINUX", "Permissive")]);
        assert_success(&output, "MASH_CA_INSTALLED");
        assert!(device.path("chcon").exists());
        assert!(device.store(300).join("cafebabe.0").exists());
        assert!(device.store(300).join("original-300.0").exists());

        let device = Device::new();
        let output = installer(&device, &[("MOCK_SELINUX", "Enforcing")]);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("设置系统证书 SELinux 上下文失败"));
        assert!(device.operations().is_empty());
        assert!(!device.path("staging").exists());
        assert!(!device.store(300).join("cafebabe.0").exists());
        assert!(device.store(300).join("original-300.0").exists());
    }
}

#[test]
fn unknown_selinux_state_warns_once_but_disabled_does_not() {
    for installer in [Device::run_legacy, Device::run] {
        for state in ["Disabled", "missing", "failed"] {
            let device = Device::new();
            let output = installer(&device, &[("MOCK_SELINUX", state)]);
            assert_success(&output, "MASH_CA_INSTALLED");
            assert!(!device.path("chcon").exists());
            let log = fs::read_to_string(device.path("log")).unwrap_or_default();
            if state == "Disabled" {
                assert!(log.is_empty());
            } else {
                assert_eq!(log.matches("SELinux 状态未知").count(), 1);
            }
        }
    }
}

#[test]
fn legacy_installer_needs_neither_xattr_copy_nor_getenforce() {
    let device = Device::new();
    let original = device.store(300).join("original-300.0");
    fs::set_permissions(&original, fs::Permissions::from_mode(0o600)).unwrap();
    let output = device.run_legacy(&[("MOCK_NO_XATTR", "1"), ("MOCK_SELINUX", "missing")]);
    assert_success(&output, "MASH_CA_INSTALLED");
    assert!(!device.path("chcon").exists());
    for file in [original, device.store(300).join("cafebabe.0")] {
        assert_eq!(
            fs::metadata(file).unwrap().permissions().mode() & 0o777,
            0o644
        );
    }
}

#[test]
fn legacy_mount_failure_reports_the_step_and_removes_staging() {
    let device = Device::new();
    let output = device.run_legacy(&[("MOCK_FAIL_MOUNT", "300")]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("挂载系统证书目录失败"));
    assert_eq!(device.operations(), "mount 300\n");
    assert!(!device.path("staging").exists());
    assert!(device.store(300).join("original-300.0").exists());
}

#[test]
fn silent_su_exit_retries_once_with_a_verified_script_and_always_cleans_up() {
    for (root, sdk, error, scenario) in [
        ("su -c", 28, "", "success"),
        (
            "/system/xbin/bstk/su -c",
            34,
            "ADB 命令异常退出（exit status: 1）",
            "success",
        ),
        ("su -c", 28, "exit status: 2", "tamper"),
        ("su -c", 28, "", "existing directory"),
        ("su 0 sh -c", 28, "", "write failure"),
        ("su -c", 28, "", "script failure"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("installer.sh");
        let mut direct = String::new();
        let mut remote = String::new();
        let mut private_dir = String::new();
        let mut chunks = 0;
        let mut verified = false;
        let result = install_certificate(
            Server::Cn,
            target::package(Server::Cn),
            "device-1",
            root,
            sdk,
            (CERT_PATHS[0], CA),
            &mut |args| {
                assert_eq!(&args[..3], &["-s", "device-1", "shell"]);
                let command = args[3];
                if direct.is_empty() {
                    assert!(command.starts_with(root) && command.contains("MASH_CA_INSTALLED"));
                    direct = command.to_owned();
                    let id = direct
                        .split_once("mash-capture-ca-")
                        .unwrap()
                        .1
                        .lines()
                        .next()
                        .unwrap();
                    remote = format!("/data/local/tmp/mash-ca-run-{id}.sh");
                    private_dir = format!("/data/local/mash-ca-root-{id}");
                    return Err(error.into());
                }
                assert!(command.is_ascii() && !command.contains(['\r', '\n']));
                assert!(command.len() <= 700 && command.contains(&remote));
                let command = if command.starts_with(root) {
                    assert!(!verified && command.contains(&private_dir));
                    verified = true;
                    assert_eq!(
                        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
                        0o700
                    );
                    let script = fs::read_to_string(&file).unwrap();
                    assert_eq!(root_shell(root, &script), direct);
                    fs::write(dir.path().join("expected.sh"), &script).unwrap();
                    if scenario == "existing directory" {
                        fs::create_dir(dir.path().join("private")).unwrap();
                        fs::write(dir.path().join("private/run.sh"), b"existing").unwrap();
                    }
                    if scenario == "tamper" {
                        fs::write(&file, format!("{script}# changed")).unwrap();
                    }
                    fs::copy(&file, dir.path().join("uploaded.sh")).unwrap();
                    let digest = Sha256::digest(fs::read(&file).unwrap());
                    // Run the real copy, permission checks and trap without root.
                    // Recreate the upload with different bytes just after hashing.
                    let guard = command
                        .strip_prefix(&format!("{root} '"))
                        .unwrap()
                        .strip_suffix('\'')
                        .unwrap();
                    assert!(!guard.contains('\''));
                    format!(
                        r#"chown() {{
  test "$1" = 0:0 && test "$2" = private && test "$(ls -ld private | cut -c1-10)" = drwx------ || exit 2
  test ! -e private/run.sh && echo owned > owned
}}
sha256sum() {{
  test -f owned || exit 2
  test "$1" = private/run.sh && test ! -e installer.sh || exit 2
  test "$(ls -l "$1" | cut -c1-10)" = -rwx------ || exit 2
  cmp -s "$1" uploaded.sh || exit 2
  echo "{digest:x}  $1"
  echo changed > installer.sh
}}
sh() {{
  test "$1" = private/run.sh && cmp -s "$1" expected.sh || exit 2
  test "$(cat installer.sh)" = changed || exit 2
  echo invoked > invoked
  if test "{scenario}" = "script failure"; then echo denied >&2; exit 1; fi
  echo MASH_CA_INSTALLED
}}
{guard}"#
                    )
                } else {
                    if command.contains("base64") {
                        chunks += 1;
                        if scenario == "write failure" && chunks == 2 {
                            assert!(file.exists());
                            return Err("write failed".into());
                        }
                    }
                    command.to_owned()
                };
                let command = command
                    .replace(&remote, "installer.sh")
                    .replace(&private_dir, "private");
                let output = std::process::Command::new("/bin/sh")
                    .args(["-c", &command])
                    .current_dir(dir.path())
                    .output()
                    .unwrap();
                if scenario == "existing directory" && command.contains("sha256sum") {
                    assert_eq!(
                        fs::read(dir.path().join("private/run.sh")).unwrap(),
                        b"existing"
                    );
                } else if command.contains("sha256sum") {
                    assert!(
                        !file.exists() && !dir.path().join("private").exists(),
                        "{scenario}"
                    );
                }
                if output.status.success() {
                    Ok(output.stdout)
                } else {
                    Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
                }
            },
            &crate::device_operation::OperationCancellation::default(),
            &mut |message| panic!("unexpected warning: {message}"),
        );
        assert!(chunks >= 2);
        assert_eq!(verified, scenario != "write failure");
        assert!(!file.exists(), "{scenario}");
        assert_eq!(
            dir.path().join("invoked").exists(),
            matches!(scenario, "success" | "script failure")
        );
        match scenario {
            "success" => assert!(!result.unwrap().already_installed),
            "write failure" => assert!(result.unwrap_err().contains("write failed")),
            "script failure" => assert!(result.unwrap_err().contains("denied")),
            "existing directory" => assert!(result.is_err()),
            _ => assert!(result.unwrap_err().contains("校验")),
        }
    }
}

#[test]
fn jp_installer_updates_the_running_japanese_game_namespace() {
    let device = Device::new();
    fs::rename(
        device.path("packages/com.bilibili.fatego"),
        device.path("packages/com.aniplex.fategrandorder"),
    )
    .unwrap();
    assert_success(&device.run_for(Server::Jp, &[]), "MASH_CA_INSTALLED");
    assert!(device.operations().contains("mount 400\n"));
    assert!(device.store(400).join("cafebabe.0").exists());
    assert!(device.store(400).join("original-400.0").exists());
}

#[test]
fn channel_installer_updates_the_selected_game_without_the_official_app() {
    let device = Device::new();
    fs::rename(
        device.path("packages/com.bilibili.fatego"),
        device.path("packages/com.bilibili.fgo.mi"),
    )
    .unwrap();
    assert_success(
        &device.run_for_package(Server::Cn, "com.bilibili.fgo.mi", &[]),
        "MASH_CA_INSTALLED",
    );
    assert!(device.operations().contains("mount 400\n"));
    assert!(device.store(400).join("cafebabe.0").exists());
}

#[test]
fn installs_into_both_zygotes_and_running_apps_preserving_roots_and_hash_collisions() {
    let device = Device::new();
    fs::write(
        device.store(300).join("cafebabe.0"),
        "unrelated colliding CA",
    )
    .unwrap();
    assert_success(&device.run(&[]), "MASH_CA_INSTALLED");
    assert_eq!(
        device.operations(),
        "mount 100\nmount 200\nmount 300\nmount 400\n"
    );
    for pid in [100, 200, 300, 400] {
        assert_eq!(
            fs::read_to_string(device.store(pid).join(format!("original-{pid}.0"))).unwrap(),
            format!("root-{pid}")
        );
    }
    assert_eq!(
        fs::read_to_string(device.store(300).join("cafebabe.0")).unwrap(),
        "unrelated colliding CA"
    );
    assert_eq!(
        fs::read_to_string(device.store(300).join("cafebabe.1")).unwrap(),
        "reqable certificate"
    );
    // Repeated setup does not add another bind mount, including when the CA is
    // beyond a hash collision. Use a new session path as production does.
    fs::rename(device.path("staging"), device.path("previous-staging")).unwrap();
    for pid in [100, 200, 300, 400] {
        fs::remove_file(device.store(pid)).unwrap();
        std::os::unix::fs::symlink(
            device.path(&format!("previous-staging/{pid}")),
            device.store(pid),
        )
        .unwrap();
    }
    assert_success(&device.run(&[]), "MASH_CA_ALREADY_INSTALLED");
    assert_eq!(device.operations().lines().count(), 4);
    assert!(!device.path("staging").exists());
}

#[test]
fn partial_install_repairs_missing_namespaces_and_allows_game_to_start_later() {
    let device = Device::new();
    fs::copy(
        device.path("source.crt"),
        device.store(100).join("cafebabe.0"),
    )
    .unwrap();
    fs::remove_file(device.path("packages/com.bilibili.fatego")).unwrap();
    assert_success(&device.run(&[]), "MASH_CA_INSTALLED");
    assert_eq!(device.operations(), "mount 200\nmount 300\n");
}

#[test]
fn shared_mount_namespace_is_installed_only_once() {
    let device = Device::new();
    fs::remove_file(device.path("proc/300/ns/mnt")).unwrap();
    std::os::unix::fs::symlink("mnt:[100]", device.path("proc/300/ns/mnt")).unwrap();
    fs::remove_dir_all(device.store(300)).unwrap();
    std::os::unix::fs::symlink(device.store(100), device.store(300)).unwrap();
    assert_success(&device.run(&[]), "MASH_CA_INSTALLED");
    assert_eq!(device.operations(), "mount 100\nmount 200\nmount 400\n");
}

#[test]
fn inaccessible_namespace_fails_before_any_mount() {
    let device = Device::new();
    let result = device.run(&[("MOCK_DENY_ENTER", "300")]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("root 允许 nsenter"));
    assert!(device.operations().is_empty());
    assert!(!device.path("staging").exists());
}

#[test]
fn mount_failure_rolls_back_in_reverse_order_and_preserves_original_roots() {
    let device = Device::new();
    let result = device.run(&[("MOCK_FAIL_MOUNT", "300")]);
    assert!(!result.status.success());
    assert_eq!(
        device.operations(),
        "mount 100\nmount 200\nmount 300\numount 200\numount 100\n"
    );
    assert!(device.path("staging/100/cafebabe.0").exists());
    for pid in [100, 200, 300, 400] {
        assert!(!device.store(pid).join("cafebabe.0").exists());
        assert!(device.store(pid).join(format!("original-{pid}.0")).exists());
    }
}

#[test]
fn failed_rollback_keeps_backing_files_and_reports_recovery() {
    let device = Device::new();
    let result = device.run(&[("MOCK_FAIL_MOUNT", "300"), ("MOCK_FAIL_ROLLBACK", "200")]);
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("未能确认回滚"),
        "stderr: {}; operations: {}",
        String::from_utf8_lossy(&result.stderr),
        device.operations()
    );
    assert!(device.path("staging/200/cafebabe.0").exists());
    assert!(device.store(200).join("cafebabe.0").exists());
    assert!(!device.store(100).join("cafebabe.0").exists());
}

#[test]
fn readback_failure_rolls_back_the_successful_mount_too() {
    let device = Device::new();
    let result = device.run(&[("MOCK_BAD_READBACK", "300")]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("回读校验失败"));
    assert_eq!(
        device.operations(),
        "mount 100\nmount 200\nmount 300\numount 300\numount 200\numount 100\n"
    );
    assert!(device.path("staging/100/cafebabe.0").exists());
}

#[test]
fn reqable_exit_during_installation_is_not_reported_as_success() {
    let device = Device::new();
    let result = device.run(&[("MOCK_STOP_REQABLE", "400")]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("证书未对 Reqable 生效"));
    assert_eq!(device.operations(), "mount 100\nmount 200\nmount 300\nmount 400\numount 400\numount 300\numount 200\numount 100\n");
    assert!(device.path("staging/100/cafebabe.0").exists());
}

#[test]
fn rollback_also_unmounts_new_apps_that_inherited_the_zygote_overlay() {
    let device = Device::new();
    let result = device.run(&[("MOCK_INHERIT", "500"), ("MOCK_STOP_REQABLE", "400")]);
    assert!(!result.status.success());
    assert!(device.operations().ends_with("umount 100\numount 500\n"));
    assert!(!device.store(500).join("cafebabe.0").exists());
    assert!(device.path("staging/100/cafebabe.0").exists());
}

#[test]
fn missing_zygote_or_apex_store_never_changes_any_mount() {
    let device = Device::new();
    fs::remove_file(device.path("packages/zygote")).unwrap();
    fs::remove_file(device.path("packages/zygote64")).unwrap();
    let result = device.run(&[]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("未找到 Zygote"));
    assert!(device.operations().is_empty());

    let device = Device::new();
    fs::remove_dir_all(device.store(300)).unwrap();
    let result = device.run(&[]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("APEX 证书目录"));
    assert!(device.operations().is_empty());
}
