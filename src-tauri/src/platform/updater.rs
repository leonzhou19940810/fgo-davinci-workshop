use base64::Engine as _;
use tauri_plugin_updater::{Updater, UpdaterExt};

// Upstream Mash macOS & Windows Minisign public keys — a fork updater must NEVER
// ship with upstream signing keys enabled, even if re-encoded with a different comment.
const UPSTREAM_MASH_PUBKEYS: &[&str] = &[
    "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEVGODc4MTM2NzI2OTM1NDQKUldSRU5XbHlOb0dINzFpNWk5TnBIQUJzKzN5YXBkZU51VEhLUksyTzg3N2hDOUljSTZVRTcwZ0YK",
    "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDg4MzRBQjM3NjcxNEQwNzYKUldSMjBCUm5ONnMwaUNqeHU1cExrZkdqUEwxZUJJREhia0t6YXRzS1IyQlhYZGQ1UzdleVdwdk0K",
];

/// Decodes a Tauri updater `pubkey` (base64-encoded 2-line Minisign public key)
/// down to its canonical 42-byte Minisign payload (`"RW"` + 8-byte key ID + 32-byte Ed25519 key).
fn decode_minisign_pubkey_body(encoded: &str) -> Option<[u8; 42]> {
    let text_bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .ok()?;
    let text = std::str::from_utf8(&text_bytes).ok()?;
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let _comment = lines.next()?;
    let body_b64 = lines.next()?;
    if lines.next().is_some() {
        return None;
    }
    let raw = base64::engine::general_purpose::STANDARD
        .decode(body_b64)
        .ok()?;
    if raw.len() != 42 || &raw[0..2] != b"Ed" {
        return None;
    }
    let mut out = [0u8; 42];
    out.copy_from_slice(&raw);
    Some(out)
}

fn is_upstream_mash_pubkey(encoded: &str) -> bool {
    let Some(candidate) = decode_minisign_pubkey_body(encoded) else {
        return true; // Invalid or malformed pubkey is never allowed.
    };
    UPSTREAM_MASH_PUBKEYS
        .iter()
        .filter_map(|key| decode_minisign_pubkey_body(key))
        .any(|upstream| upstream == candidate)
}

fn is_allowed_fork_endpoint(raw_url: &str) -> bool {
    let Ok(parsed) = tauri::Url::parse(raw_url.trim()) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    let Some(host) = parsed.host_str().map(|h| h.to_ascii_lowercase()) else {
        return false;
    };
    if host == "mash.xiaotongx.com" || host.ends_with(".mash.xiaotongx.com") {
        return false;
    }
    let path = parsed.path().to_ascii_lowercase();
    if host == "github.com" && path.starts_with("/zaizhetingdun/mash-app") {
        return false;
    }
    true
}

pub(crate) fn updater_endpoints_enabled_from_json(updater: Option<&serde_json::Value>) -> bool {
    let Some(updater) = updater else {
        return false;
    };
    let Some(endpoints) = updater.get("endpoints").and_then(|value| value.as_array()) else {
        return false;
    };
    if endpoints.is_empty() {
        return false;
    }
    let Some(pubkey) = updater.get("pubkey").and_then(|value| value.as_str()) else {
        return false;
    };
    if is_upstream_mash_pubkey(pubkey) {
        return false;
    }
    endpoints
        .iter()
        .all(|entry| entry.as_str().is_some_and(is_allowed_fork_endpoint))
}

pub(crate) fn updater_endpoints_enabled(config: &tauri::Config) -> bool {
    updater_endpoints_enabled_from_json(config.plugins.0.get("updater"))
}

pub(crate) fn application_updater(webview: &tauri::Webview) -> tauri_plugin_updater::Result<Updater> {
    let builder = webview.updater_builder();
    // The Windows updater runs this hook before launching the installer. Keep
    // windows and update resources available if launch fails; a successful
    // launch is followed by process exit in the updater itself.
    #[cfg(windows)]
    let builder = builder.on_before_exit(|| {});
    builder.build()
}
