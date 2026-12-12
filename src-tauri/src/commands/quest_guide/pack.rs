//! Verified offline CN data pack loader, SHA-256 integrity guard, and fallback chain.
//!
//! Load priority (no network required for cold start):
//!   1. User-updated verified pack (`<app_data>/data-pack/cn-v1.json.gz` + `manifest.json`)
//!   2. Bundled offline fallback pack (`<resource_dir>/resources/data-pack/`)
//!   3. Legacy uncompressed cache (`<app_data>/quest-guide/cn-v1.json`)
//!   4. Live rebuild (explicit refresh or when no valid local/bundled pack exists)

use super::{load_guide, Guide, QuestGuideCache};
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tauri::Manager;

const PACK_FILE_NAME: &str = "cn-v1.json.gz";
const MANIFEST_FILE_NAME: &str = "manifest.json";
const DEFAULT_DATA_PACK_MANIFEST_URL: &str =
    "https://github.com/leonzhou19940810/fgo-davinci-workshop/releases/download/data-pack-cn-latest/manifest.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DataPackSourceMeta {
    pub name: String,
    pub url: String,
    pub license: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DataPackManifest {
    pub schema_version: u32,
    pub data_version: String,
    pub region: String,
    pub built_at: i64,
    pub updated_at: i64,
    pub quest_count: usize,
    pub map_count: usize,
    #[serde(default)]
    pub intel_quest_count: usize,
    pub pack_file: String,
    pub pack_sha256: String,
    pub pack_bytes: usize,
    #[serde(default)]
    pub sources: Vec<DataPackSourceMeta>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum DataPackOrigin {
    UserPack,
    Bundled,
    LegacyCache,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DataPackStatus {
    pub origin: DataPackOrigin,
    pub data_version: String,
    pub built_at: i64,
    pub updated_at: i64,
    pub quest_count: usize,
    pub map_count: usize,
    #[serde(default)]
    pub intel_quest_count: usize,
    pub stale_days: i64,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

fn stale_days_from(built_at: i64, now: i64) -> i64 {
    if built_at <= 0 || now <= built_at {
        0
    } else {
        (now - built_at) / 86_400
    }
}

fn validate_manifest_header(manifest: &DataPackManifest) -> Result<(), String> {
    if manifest.schema_version != 1 || manifest.region != "CN" {
        return Err("不支持的数据包版本或区服".into());
    }
    if manifest.pack_file != PACK_FILE_NAME {
        return Err(format!("数据包文件名不受允许：{}", manifest.pack_file));
    }
    if manifest.pack_sha256.len() != 64
        || !manifest.pack_sha256.chars().all(|c| c.is_ascii_hexdigit())
    {
        return Err("数据包校验值无效".into());
    }
    Ok(())
}

pub(super) fn verify_and_decode_pack(dir: &Path) -> Result<(Guide, DataPackManifest), String> {
    let manifest_bytes =
        std::fs::read(dir.join(MANIFEST_FILE_NAME)).map_err(|e| format!("读取数据包清单失败：{e}"))?;
    let manifest: DataPackManifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| format!("数据包清单格式无效：{e}"))?;
    validate_manifest_header(&manifest)?;
    let pack_path = dir.join(PACK_FILE_NAME);
    let gzip_bytes = std::fs::read(&pack_path).map_err(|e| format!("读取离线数据包失败：{e}"))?;
    let actual_sha = sha256_hex(&gzip_bytes);
    if !actual_sha.eq_ignore_ascii_case(&manifest.pack_sha256) {
        return Err("离线数据包校验失败（SHA-256 不匹配）".into());
    }
    let mut decoder = GzDecoder::new(gzip_bytes.as_slice());
    let mut raw_json = Vec::new();
    decoder
        .read_to_end(&mut raw_json)
        .map_err(|e| format!("解压离线数据包失败：{e}"))?;
    let guide: Guide =
        serde_json::from_slice(&raw_json).map_err(|e| format!("解析离线数据包失败：{e}"))?;
    Ok((guide, manifest))
}

pub(super) fn write_verified_pack(dir: &Path, guide: &Guide) -> Result<DataPackManifest, String> {
    let raw_json = serde_json::to_vec(guide).map_err(|e| e.to_string())?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(&raw_json).map_err(|e| e.to_string())?;
    let gzip_bytes = encoder.finish().map_err(|e| e.to_string())?;
    let pack_sha256 = sha256_hex(&gzip_bytes);
    let now = chrono::Utc::now().timestamp();
    let data_version = chrono::DateTime::from_timestamp(now, 0)
        .map(|dt| dt.format("%Y.%m.%d").to_string())
        .unwrap_or_else(|| "local".into());
    let manifest = DataPackManifest {
        schema_version: 1,
        data_version,
        region: "CN".into(),
        built_at: now,
        updated_at: guide.updated,
        quest_count: guide.quests.len(),
        map_count: guide.maps.as_ref().map_or(0, Vec::len),
        intel_quest_count: guide
            .quests
            .iter()
            .filter(|q| q.battle_intel.is_some())
            .count(),
        pack_file: PACK_FILE_NAME.into(),
        pack_sha256,
        pack_bytes: gzip_bytes.len(),
        sources: vec![],
    };
    crate::storage::write_bytes_atomic(&dir.join(PACK_FILE_NAME), &gzip_bytes, "离线数据包")?;
    crate::storage::write_json_atomic(&dir.join(MANIFEST_FILE_NAME), &manifest, "离线数据包清单")?;
    Ok(manifest)
}

fn user_pack_dir(app: &crate::ProfileApp) -> PathBuf {
    crate::paths::app_data_dir(app).join("data-pack")
}

fn bundled_pack_candidates(app: &crate::ProfileApp) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(resource_dir) = app.global().path().resource_dir() {
        dirs.push(resource_dir.join("resources").join("data-pack"));
        dirs.push(resource_dir.join("data-pack"));
    }
    #[cfg(debug_assertions)]
    {
        dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/data-pack"));
    }
    dirs
}

fn status_from_manifest(origin: DataPackOrigin, manifest: &DataPackManifest) -> DataPackStatus {
    let now = chrono::Utc::now().timestamp();
    DataPackStatus {
        origin,
        data_version: manifest.data_version.clone(),
        built_at: manifest.built_at,
        updated_at: manifest.updated_at,
        quest_count: manifest.quest_count,
        map_count: manifest.map_count,
        intel_quest_count: manifest.intel_quest_count,
        stale_days: stale_days_from(manifest.built_at, now),
    }
}

pub(super) fn load_best_local_pack_from_dirs(
    user_dir: &Path,
    bundled_dirs: &[PathBuf],
    legacy_path: &Path,
) -> Option<(Guide, DataPackStatus)> {
    let user = verify_and_decode_pack(user_dir)
        .ok()
        .map(|(guide, manifest)| (guide, manifest, DataPackOrigin::UserPack));
    let bundled = bundled_dirs.iter().find_map(|dir| {
        verify_and_decode_pack(dir)
            .ok()
            .map(|(guide, manifest)| (guide, manifest, DataPackOrigin::Bundled))
    });
    match (user, bundled) {
        (Some((ug, um, uo)), Some((bg, bm, bo))) => {
            if (ug.version, um.built_at) >= (bg.version, bm.built_at) {
                return Some((ug, status_from_manifest(uo, &um)));
            }
            return Some((bg, status_from_manifest(bo, &bm)));
        }
        (Some((g, m, o)), None) | (None, Some((g, m, o))) => {
            return Some((g, status_from_manifest(o, &m)));
        }
        (None, None) => {}
    }
    if let Ok(bytes) = std::fs::read(legacy_path) {
        if let Ok(guide) = serde_json::from_slice::<Guide>(&bytes) {
            let now = chrono::Utc::now().timestamp();
            let status = DataPackStatus {
                origin: DataPackOrigin::LegacyCache,
                data_version: "legacy".into(),
                built_at: guide.updated,
                updated_at: guide.updated,
                quest_count: guide.quests.len(),
                map_count: guide.maps.as_ref().map_or(0, Vec::len),
                intel_quest_count: guide
                    .quests
                    .iter()
                    .filter(|q| q.battle_intel.is_some())
                    .count(),
                stale_days: stale_days_from(guide.updated, now),
            };
            return Some((guide, status));
        }
    }
    None
}

pub(super) fn decode_verified_remote_pack(
    manifest: &DataPackManifest,
    gzip_bytes: &[u8],
    min_version: u32,
) -> Result<Guide, String> {
    validate_manifest_header(manifest)?;
    let actual_sha = sha256_hex(gzip_bytes);
    if !actual_sha.eq_ignore_ascii_case(&manifest.pack_sha256) {
        return Err("远端离线数据包校验失败（SHA-256 不匹配）".into());
    }
    let mut decoder = GzDecoder::new(gzip_bytes);
    let mut raw_json = Vec::new();
    decoder
        .read_to_end(&mut raw_json)
        .map_err(|e| format!("远端数据包解压失败：{e}"))?;
    let guide: Guide =
        serde_json::from_slice(&raw_json).map_err(|e| format!("远端数据包解析失败：{e}"))?;
    let required_version = min_version.max(super::FORCE_FALSE_FILTERED_GUIDE_VERSION);
    if guide.version < required_version {
        return Err("远端数据包修订号过旧".into());
    }
    Ok(guide)
}

async fn download_remote_pack(
    manifest_url: &str,
    dest_dir: &Path,
    min_version: u32,
) -> Result<(Guide, DataPackManifest), String> {
    let client = reqwest::Client::new();
    let manifest: DataPackManifest = super::download(&client, manifest_url).await?;
    validate_manifest_header(&manifest)?;
    let base = manifest_url
        .rsplit_once('/')
        .map(|(prefix, _)| prefix)
        .ok_or("远端数据包地址无效")?;
    let pack_url = format!("{base}/{PACK_FILE_NAME}");
    let response = client
        .get(&pack_url)
        .timeout(std::time::Duration::from_secs(60))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    let gzip_bytes = response.bytes().await.map_err(|e| e.to_string())?;
    let guide = decode_verified_remote_pack(&manifest, &gzip_bytes, min_version)?;
    crate::storage::write_bytes_atomic(&dest_dir.join(PACK_FILE_NAME), &gzip_bytes, "离线数据包")?;
    crate::storage::write_json_atomic(&dest_dir.join(MANIFEST_FILE_NAME), &manifest, "离线数据包清单")?;
    Ok((guide, manifest))
}

pub(super) async fn ensure_loaded_guide(
    app: &crate::ProfileApp,
    cache: &QuestGuideCache,
    refresh: bool,
    min_version: u32,
) -> Result<Option<DataPackStatus>, String> {
    let mut memory = cache.inner.lock().await;
    let user_dir = user_pack_dir(app);
    let bundled_dirs = bundled_pack_candidates(app);
    let legacy_path = crate::paths::app_data_dir(app).join("quest-guide/cn-v1.json");

    if !refresh && memory.as_ref().is_none_or(|g| g.version < min_version) {
        if let Some((guide, status)) =
            load_best_local_pack_from_dirs(&user_dir, &bundled_dirs, &legacy_path)
        {
            if guide.version >= min_version {
                // Only clean up legacy uncompressed cache when a verified user pack
                // is already active on disk (never when reading the bundled fallback,
                // which could be older than a refreshed legacy cache).
                if status.origin == DataPackOrigin::UserPack {
                    remove_superseded_legacy_cache(&legacy_path, &guide);
                }
                *memory = Some(guide);
                return Ok(Some(status));
            }
            // Keep lower-version local pack if we don't have one yet so network errors degrade safely.
            if memory.is_none() {
                *memory = Some(guide);
            }
        }
    }

    if refresh || memory.as_ref().is_none_or(|g| g.version < min_version) {
        let remote_manifest_url = match std::env::var("MASH_DATA_PACK_MANIFEST_URL") {
            Ok(url) => {
                let trimmed = url.trim().to_string();
                (!trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("off")).then_some(trimmed)
            }
            Err(_) => Some(DEFAULT_DATA_PACK_MANIFEST_URL.to_string()),
        };
        if let Some(manifest_url) = remote_manifest_url {
            if let Ok((guide, manifest)) =
                download_remote_pack(&manifest_url, &user_dir, min_version).await
            {
                if verify_and_decode_pack(&user_dir).is_ok() {
                    remove_superseded_legacy_cache(&legacy_path, &guide);
                }
                *memory = Some(guide);
                return Ok(Some(status_from_manifest(DataPackOrigin::UserPack, &manifest)));
            }
        }
        let mut guide = load_guide().await?;
        if let Some(prev) = memory.as_ref() {
            super::intel::merge_preserved_pack_metadata(&mut guide, prev);
        } else if let Some((prev, _)) =
            load_best_local_pack_from_dirs(&user_dir, &bundled_dirs, &legacy_path)
        {
            super::intel::merge_preserved_pack_metadata(&mut guide, &prev);
        }
        let manifest = write_verified_pack(&user_dir, &guide)?;
        if verify_and_decode_pack(&user_dir).is_ok() {
            remove_superseded_legacy_cache(&legacy_path, &guide);
        }
        *memory = Some(guide);
        return Ok(Some(status_from_manifest(DataPackOrigin::UserPack, &manifest)));
    }

    Ok(load_best_local_pack_from_dirs(&user_dir, &bundled_dirs, &legacy_path).map(|(_, s)| s))
}

fn remove_superseded_legacy_cache(legacy_path: &Path, replacement: &Guide) {
    if !legacy_path.is_file() {
        return;
    }
    // Preserve legacy cache if it cannot be verified as older/covered by the
    // verified replacement pack (e.g. when a user points MASH_DATA_PACK_MANIFEST_URL
    // at an older historical pack).
    #[derive(Deserialize)]
    struct LegacyHeader {
        #[serde(default)]
        version: u32,
        #[serde(default)]
        updated: i64,
    }
    let Ok(bytes) = std::fs::read(legacy_path) else {
        return;
    };
    let Ok(legacy) = serde_json::from_slice::<LegacyHeader>(&bytes) else {
        return;
    };
    if replacement.version < legacy.version || replacement.updated < legacy.updated {
        return;
    }
    if std::fs::remove_file(legacy_path).is_ok() {
        if let Some(parent) = legacy_path.parent() {
            let _ = std::fs::remove_dir(parent);
        }
    }
}
