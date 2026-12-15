//! Leases for the ADB server and individual transports across Mash windows.
//! Lock files stay in place so closing one window cannot unlink a peer's lock.

use crate::storage::{open_lock_file, read_json_or_default, write_json_atomic};
use sha2::{Digest, Sha256};
use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use uuid::Uuid;

type BootProbe = fn(&Path, &str) -> Option<String>;

#[derive(Clone, Debug)]
pub(super) struct SharedDevices {
    app_data: PathBuf,
    profile: Uuid,
    probe: Option<(PathBuf, BootProbe)>,
}

impl SharedDevices {
    pub(super) fn new(app_data: &Path, profile: Uuid) -> Self {
        Self {
            app_data: app_data.into(),
            profile,
            probe: None,
        }
    }

    pub(super) fn set_boot_probe(&mut self, path: PathBuf, probe: BootProbe) {
        self.probe = Some((path, probe));
    }

    fn physical_device_lock_key(&self, serial: &str) -> Option<String> {
        let (path, probe) = self.probe.as_ref()?;
        let id = probe(path, serial)?;
        Some(format!("boot:{id}"))
    }

    fn adb_server_file(&self) -> Result<File, String> {
        open_lock_file(&self.app_data.join("device-locks/adb-server.lock"))
            .map_err(|error| format!("打开 ADB 操作锁失败：{error}"))
    }
    pub(super) fn reserve_adb_restart(&self) -> Result<File, String> {
        let lock = self.adb_server_file()?;
        match lock.try_lock() {
            Ok(()) => Ok(lock),
            Err(TryLockError::WouldBlock) => {
                Err("达·芬奇工房正在使用 ADB 设备，请先停止相关任务再重置连接".into())
            }
            Err(TryLockError::Error(error)) => Err(format!("锁定 ADB 操作失败：{error}")),
        }
    }

    pub(super) fn reserve_device(&self, serial: &str) -> Result<SharedDeviceLease, String> {
        let adb_server = self.adb_server_file()?;
        match adb_server.try_lock_shared() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err("ADB 连接正在重置，请稍后重试".into()),
            Err(TryLockError::Error(error)) => return Err(format!("锁定 ADB 操作失败：{error}")),
        }

        // Keep the original serial lock as well: an intermittent probe failure
        // must not let another window acquire the very same transport.
        let transport = self.acquire_key(serial, serial)?;
        let identity = self.physical_device_lock_key(serial);
        // Unknown could be an alias of any boot. The shared side admits multiple
        // identified devices. The exclusive side is safe only when alone.
        let barrier = open_lock_file(
            &self
                .app_data
                .join("device-locks/physical-identity-barrier.lock"),
        )
        .map_err(|e| format!("打开设备身份锁失败：{e}"))?;
        let acquired = if identity.is_some() {
            barrier.try_lock_shared()
        } else {
            barrier.try_lock()
        };
        match acquired {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(if identity.is_none() {
                "当前存在其他运行中的设备任务且无法核验本设备物理身份，为防同机冲突已暂停，请重试".into()
            } else {
                "其他设备任务的物理身份尚未确认，为防同机冲突已暂停，请稍后重试".into()
            }),
            Err(TryLockError::Error(error)) => return Err(format!("锁定设备身份失败：{error}")),
        }
        let physical = identity
            .map(|key| self.acquire_key(&key, serial))
            .transpose()?;
        Ok(SharedDeviceLease {
            _transport: transport,
            barrier,
            physical,
            adb_server_lock: adb_server,
        })
    }

    fn acquire_key(&self, identity: &str, serial: &str) -> Result<IdentityLease, String> {
        let key = format!("{:x}", Sha256::digest(identity.as_bytes()));
        let directory = self.app_data.join("device-locks");
        let lock = open_lock_file(&directory.join(format!("{key}.lock")))
            .map_err(|error| format!("打开设备操作锁失败：{error}"))?;
        let owner_path = directory.join(format!("{key}.json"));
        match lock.try_lock() {
            Ok(()) => {
                if let Err(error) = write_json_atomic(&owner_path, &self.profile, "设备占用信息")
                {
                    eprintln!("[device-lock] {error}");
                }
                Ok(IdentityLease {
                    owner_path,
                    device_lock: lock,
                })
            }
            Err(TryLockError::WouldBlock) => {
                let owner = read_json_or_default::<Option<Uuid>>(&owner_path, "设备占用信息")
                    .ok()
                    .flatten()
                    .and_then(|id| crate::profiles::stored_name(&self.app_data, id));
                Err(owner
                    .map(|name| format!("ADB 设备 {serial} 正由账号配置「{name}」使用"))
                    .unwrap_or_else(|| format!("ADB 设备 {serial} 正由另一个账号窗口使用")))
            }
            Err(TryLockError::Error(error)) => Err(format!("锁定设备操作失败：{error}")),
        }
    }
}

#[derive(Debug)]
pub(super) struct SharedDeviceLease {
    _transport: IdentityLease,
    barrier: File,
    physical: Option<IdentityLease>,
    adb_server_lock: File,
}

#[derive(Debug)]
struct IdentityLease {
    owner_path: PathBuf,
    device_lock: File,
}

impl Drop for IdentityLease {
    fn drop(&mut self) {
        // Metadata is advisory. Delete it while the transport is still locked.
        let _ = fs::remove_file(&self.owner_path);
        // A duplicate handle can outlive this lease, so release the locks explicitly.
        let _ = self.device_lock.unlock();
    }
}

impl Drop for SharedDeviceLease {
    fn drop(&mut self) {
        self.physical.take();
        let _ = self.barrier.unlock();
        let _ = self.adb_server_lock.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropping_the_device_lease_releases_locks_even_with_duplicate_handles() {
        let root = tempfile::tempdir().unwrap();
        let devices = SharedDevices::new(root.path(), Uuid::new_v4());
        let lease = devices.reserve_device("serial").unwrap();
        let device_handle = lease._transport.device_lock.try_clone().unwrap();
        let adb_handle = lease.adb_server_lock.try_clone().unwrap();
        let barrier = lease.barrier.try_clone().unwrap();
        assert!(devices
            .reserve_device("other")
            .unwrap_err()
            .contains("物理身份"));
        assert!(devices.reserve_device("serial").is_err());
        assert!(devices.reserve_adb_restart().is_err());

        drop(lease);

        assert!(devices.reserve_device("serial").is_ok());
        assert!(devices.reserve_adb_restart().is_ok());
        drop((device_handle, adb_handle, barrier));
    }
}
