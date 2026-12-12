use tauri_plugin_updater::{Updater, UpdaterExt};

const UPSTREAM_OFFICIAL_RELEASE_HOST: &str = "mash.xiaotongx.com/mash/releases/";

pub(crate) fn updater_endpoints_enabled_from_json(updater: Option<&serde_json::Value>) -> bool {
    let Some(endpoints) = updater
        .and_then(|value| value.get("endpoints"))
        .and_then(|value| value.as_array())
    else {
        return false;
    };
    if endpoints.is_empty() {
        return false;
    }
    endpoints.iter().all(|entry| {
        entry
            .as_str()
            .map(str::trim)
            .is_some_and(|url| !url.is_empty() && !url.contains(UPSTREAM_OFFICIAL_RELEASE_HOST))
    })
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
