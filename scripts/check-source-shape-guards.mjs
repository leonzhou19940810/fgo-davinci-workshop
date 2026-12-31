#!/usr/bin/env node
import { readFileSync, readdirSync } from "node:fs";
import ts from "typescript";
import path from "node:path";
import { fileURLToPath } from "node:url";

// Legacy regex source-shape guards (STRICTLY NON-INCREASING / 只减不增).
// Run automatically alongside the bug-fix ledger from `pnpm check:invariants`
// and `pnpm check:source-guards`, as well as PR CI (`rust.yml`) and release CI.
//
// Policy:
// - Do NOT add new regex source-shape guards here unless a cross-layer boundary
//   cannot be expressed as an executable behavioral test.
// - Prefer real Rust/Vitest/pytest behavioral tests. When an existing guard is
//   replaced by a verified behavioral test, delete the regex entry here.
export function checkImplementation(root) {
  const errors = [];
  const read = file => readFileSync(path.join(root, file), "utf8");
  const rust = file => read("src-tauri/src/" + file + ".rs");
  const requireCheck = (ok, message) => {
    if (!ok) errors.push(message);
  };
  // ProjectPatch rejects complete snapshots by type. Check the IPC boundary
  // as well, including files added outside the existing workspace hooks.
  let writers = 0;
  function scanProjectWriters(dir) {
    for (const item of readdirSync(path.join(root, dir), { withFileTypes: true })) {
      const file = dir + "/" + item.name;
      if (item.isDirectory()) {
        if (!["__tests__", "test", "devMock", "assets"].includes(item.name)) scanProjectWriters(file);
        continue;
      }
      if (!file.endsWith(".ts") && !file.endsWith(".tsx")) continue;
      const source = read(file);
      if (!source.includes("update_project")) continue;
      const ast = ts.createSourceFile(file, source, ts.ScriptTarget.Latest, true);
      function visit(node) {
        if (ts.isCallExpression(node) && node.arguments[0] && ts.isStringLiteralLike(node.arguments[0])
            && node.arguments[0].text === "update_project") {
          writers++;
          const owner = node.parent.parent;
          requireCheck(file === "src/App.tsx" && ts.isArrowFunction(node.parent)
            && ts.isNewExpression(owner) && owner.expression.getText(ast) === "ProjectSaveQueue",
          file + " must use ProjectSaveQueue.patch or .command instead of writing a project snapshot.");
        }
        ts.forEachChild(node, visit);
      }
      visit(ast);
    }
  }
  scanProjectWriters("src");
  requireCheck(writers === 1, "Expected exactly one queue-owned update_project IPC boundary.");
  const ceLimits = [
    rust("models/project").match(/SUPPORT_CE_LIMIT: usize = (\d+)/)?.[1],
    read("src/features/team/supportCraftEssenceLimit.ts").match(/SUPPORT_CE_LIMIT = (\d+)/)?.[1],
  ];
  requireCheck(ceLimits[0] != null && ceLimits[0] === ceLimits[1],
    "The craft essence pickers must allow exactly what the backend keeps.");
  const nav = rust("commands/automation/cn_nav");
  const memory = nav.split("fn observe_with_recovery<T>")[1]?.split("fn observe_core")[0] ?? "";
  requireCheck(!/\.screen_size\s*\(|"wm"\s*,\s*"size"/.test(nav) &&
    memory.includes("cached_screen_size(") &&
    /serial\s*==\s*serial\s*&&\s*c\.display_id\s*==\s*self\.display_id/.test(rust("adb")),
    "CN navigation must use the serial/display-specific size cache.");
  requireCheck(/freeze_stream_frame[\s\S]+read_frozen[\s\S]+capture_adb_frame/.test(memory) &&
    !/save_stream_frame_png|capture_frame_with_size_mode|fs::write/.test(memory) &&
    /impl Drop for FrozenFrame[\s\S]+clear_frozen_frame/.test(rust("screen/client")) &&
    /int\(meta\["frameId"\]\)\s*<=\s*after/.test(read("sidecar/cv-code/mash_cv/cv.py")),
    "Live observations must pin one fresh frame, release it and keep the ADB fallback.");
  const fast = rust("commands/automation/cn_activity/runtime").split("if let (Some(verified)")[1]?.split("for _ in")[0] ?? "";
  requireCheck(/ocr_activity[\s\S]+CONFIRM_AREA[\s\S]+can_fast_confirm[\s\S]+cost_checked[\s\S]+live_quote\.ap != verified\.ap[\s\S]+live_quote\.storm_pods != verified\.storm_pods[\s\S]+live_quote\.confirm_point[\s\S]+write_json_atomic[\s\S]+tap\(/.test(fast),
    "Grand entry must recheck the fresh quote, expiry and live button before recording and tapping.");
  const batch = read("sidecar/cv-code/mash_cv/cn_activity.py").split("def _verify_cost_batch")[1]?.split("def complete_cost_rows")[0] ?? "";
  requireCheck(/len\(nearby\) != 1[\s\S]+recognize\(crops\)[\s\S]+len\(readings\) != len\(crops\)[\s\S]+actual != expected[\s\S]+score >= \.88/.test(batch),
    "Batch recognition must only accept unambiguous, complete, agreeing cost crops.");
  const chapter = rust("commands/automation/cn_chapter/free_card").split("fn enter_probed_card")[1]?.split("fn same_zero_ap_card")[0] ?? "";
  requireCheck(!chapter.includes("fs::read(frame)") &&
    /observe_with_recovery[\s\S]+abort_if_dangerous_resource_screen[\s\S]+validate_free_entry\(&live\)[\s\S]+same_zero_ap_card[\s\S]+enter_card\(/.test(chapter),
    "Recheck live zero AP, resource prompts and card identity before entering the chapter.");
  const mumu = rust("platform/mumu").split("fn resolve_device_displays")[1]?.split("#[cfg")[0] ?? "";
  requireCheck(/if !display_kind\(output\)\?[\s\S]+return Ok\(Some\(0\)\)[\s\S]+validate_mumu_installation/.test(mumu) &&
    !/validate_mumu_installation|selected_path\.as_deref\(\)\.ok_or/.test(rust("adb")),
    "A stale installation must never block an ordinary Android display.");
  const adb = rust("commands/adb");
  requireCheck(["multiple_devices", "selected_offline", "ldplayer_adb_disabled"].every(issue =>
    adb.includes(issue) && read("src/features/status/StatusBarView.tsx").includes(issue)) &&
    /Emulators::probe[\s\S]*deduplicate_devices/.test(adb.split("fn refresh_adb_devices_with_previews")[1] ?? ""),
    "ADB discovery must deduplicate boot aliases and expose all three actionable statuses.");
  requireCheck(/fn restart_adb_server[\s\S]+reserve_io\(\)[\s\S]+reserve_adb_restart\(\)[\s\S]+restart_server\(/.test(adb),
    "Restart must reserve profile work and exclusive ADB ownership.");
  const cancel = rust("commands/automation/cn_chapter_clear").split("fn cancel_cn_chapter_clear_workflow")[1]?.split("#[tauri::command]")[0] ?? "";
  requireCheck(cancel.includes("discard_chapter_task") && !/connect|resolve_effective_adb_serial|check_adb/.test(cancel),
    "Discarding a saved chapter must work offline.");
  const single = rust("commands/automation/cn_chapter_clear/workflow")
    .split("fn single_battle_config")[1]?.split("fn single_story_battle_config")[0] ?? "";
  requireCheck(["storm_pod_restock", "bond_rotation", "auto_dreamfire", "maintenance_id"]
    .every(field => single.includes(`config.${field} = None;`)) &&
    single.includes("config.ap_recovery_items.clear()") &&
    ["use_teapot", "use_storm_pod", "repeat_mission"].every(field => single.includes(`config.${field} = false;`)),
    "Chapter battles must not enable resource spending, repeat or an independent maintenance task.");
  const bondCapture = rust("commands/automation/cn_bond_workflow");
  const settlement = rust("runner/results/bond").split("fn apply_bond_result")[1] ?? "";
  requireCheck(/fn ensure_capture_allowed[\s\S]*?if config\.chapter_clear\s*\{\s*return Err/.test(bondCapture) &&
    /fn capture_stop\([\s\S]*?\{\s*ensure_capture_allowed\(config\)\?;/.test(bondCapture) &&
    /BondStopPolicy::ChapterClear[\s\S]*?record_bond_observation\([\s\S]*?return true;[\s\S]*?bond_observations[\s\S]*?return false;/.test(
      settlement.split(/capture_(?:auto_)?bond_stop/)[0]),
    "Chapter bond upgrades must be journaled before dismissal and never create a dreamfire ticket.");
  requireCheck(rust("runner/support/navigation_runtime").includes("interlude_fixed_row(") &&
    rust("runner/support/runtime").includes("try_interlude_fixed_support("),
    "Interlude support misses must consider verified NPC rows.");
  for (const file of ["models", "models/project"]) {
    requireCheck(/#\[serde\(default(?:,\s*skip_serializing_if\s*=\s*"std::ops::Not::not")?\)\]\s*pub avoid_adjacent_same_servant:\s*bool/.test(rust(file)),
      file + " must default avoidAdjacentSameServant to false for old projects.");
  }
  requireCheck(/avoidAdjacentSameServant\s*\?\?\s*false/.test(read("src/features/advanced/advancedCommandModel.ts")) &&
    rust("runner/grand/selection").includes("prefer_alternating_cards(") &&
    rust("runner/grand/rules").includes("prefer_alternating_cards("),
    "Keep the card preference opt-in and apply it to both ordinary and Grand rules.");
  const ocr = read("sidecar/cv-code/mash_cv/cv.py").split("def _ocr_region(")[1]?.split("# ---")[0] ?? "";
  requireCheck(/scale = min\(max\(1\.0, float\(scale\)\), 1280\.0 \/ max\(rw, rh\)\)/.test(ocr) &&
    /target = .*rw \* scale.*rh \* scale/.test(ocr) &&
    read("sidecar/cv-code/tests/test_cn_activity_costs.py").includes("[1280, 1600, 1920, 2560, 3840]"),
    "Cap the scaled OCR input, including 1080p dialogs, and replay all five resolutions.");
  const capture = rust("packet_capture/capture").split("fn start_controlled_using(")[1] ?? "";
  requireCheck(/preflight::inspect_certificate\([\s\S]*CertificateState::Missing[\s\S]*super::install_certificate\([\s\S]*am force-stop com\.reqable\.android[\s\S]*am start -W -n com\.reqable\.android[\s\S]*api\(port, Request::Start\)/.test(capture) &&
    capture.indexOf("preflight::inspect_certificate(") < capture.indexOf("api(port, Request::Start)") &&
    capture.includes("appops get com.reqable.android ACTIVATE_VPN"),
    "Verify and repair a missing Reqable CA before capture, then check VPN appops on timeout.");
  const story = rust("commands/automation/cn_chapter_clear/story_phase");
  const pick = story.split("fn select_next_story_row(")[1]?.split("fn story_titles_fuzzy_same")[0] ?? "";
  requireCheck(/imaginary_point_gate\(view\)[\s\S]*validate_story_row_eligible[\s\S]*StoryListDecision::Pause\(reason\)[\s\S]*StoryListDecision::Done/.test(pick) &&
    /view\.rows\.is_empty\(\)\s*&&\s*view\.point_gate_text\.is_empty\(\)/.test(story) &&
    read("sidecar/cv-code/mash_cv/cn_story_quest.py").includes('"pointGateText": gate_text'),
    "A locked exploration gate may yield a verified zero-AP row or pause, never completion.");
  const packs = rust("commands/assets/download");
  const cache = packs.split("fn obtain_verified_asset_zip(")[1]?.split("fn download_from_mirrors")[0] ?? "";
  const runtime = rust("commands/runtime/download").split("fn download_and_install(")[1] ?? "";
  requireCheck(/verify_asset_artifact\([\s\S]*return Ok\(true\)[\s\S]*remove_installed_archive\([\s\S]*download\(\)/.test(cache) &&
    /install_base_pack_once\([\s\S]*\.intact\(root, pack\)[\s\S]*return Ok\(\(\)\)[\s\S]*install_asset_zip_merge/.test(packs) &&
    /install_cached_runtime\([\s\S]*return Ok\(result\)[\s\S]*download_runtime_artifact_candidates/.test(runtime) &&
    /sha256_reader\(&mut archive\)[\s\S]*runtime_sha256[\s\S]*extract_runtime_zip\(archive,/.test(rust("commands/runtime/install")),
    "Check local archives before network access and skip only intact installed packs.");
  const storage = rust("commands/resource_storage");
  const move = storage.split("fn migrate_resources(")[1]?.split("#[tauri::command]")[0] ?? "";
  requireCheck(/copy_verified\([\s\S]*commit\(\)[\s\S]*if let Err\(error\) = result[\s\S]*moved\.iter\(\)\.rev\(\)[\s\S]*return Err\(errors\.join/.test(move) &&
    move.indexOf("fs::remove_dir_all(&transfer.source)") > move.indexOf("return Err(errors.join") &&
    !/remove_dir_all\(&?source\)/.test(move) &&
    /migrate_resources\([\s\S]*write_json_atomic\([\s\S]*refresh_asset_protocol_scope\(/.test(storage.split("fn set_resource_storage_root(")[1] ?? ""),
    "Resource migration must verify copies, commit settings atomically and roll back before any source cleanup.");
  const changeRoot = storage.split("fn set_resource_storage_root(")[1]?.split("#[cfg(test)]")[0] ?? "";
  requireCheck(!changeRoot.includes("custom_path") && /blocking_pick_folder\(\)[\s\S]*custom_destination\(/.test(changeRoot) &&
    /if marked\(folder\)[\s\S]+folder\.join\(DEDICATED\)/.test(storage) &&
    storage.includes('".davinci-resource-root.json"') && storage.includes('"davinci-resources"') &&
    /require_owned\(old, default\)[\s\S]*claim_empty_root\(target\)[\s\S]*require_owned\(target, default\)/.test(move) &&
    [packs, rust("commands/assets/import")].every(source => source.includes('writable_tree(&app, "assets")')),
    "B01: only the native picker may select an external directory. Claim an empty dedicated tree and check ownership before writes.");
  const trust = rust("commands/runtime/trust");
  const installer = rust("commands/runtime/install");
  requireCheck(/extract_runtime_zip\(archive,[\s\S]*RuntimeTrust::measure\(&staging/.test(installer) &&
    /default\.join\(TRUST\)/.test(trust) && /fingerprint\([\s\S]*sha256_file\(&item\)/.test(trust) &&
    /fn checked_runtime_status[\s\S]*RuntimeTrust::load\(default\)[\s\S]*verify_at\(/.test(trust) &&
    /fn checked_runtime_paths[\s\S]*checked_runtime_status\([\s\S]*if !status\.runtime_installed/.test(trust) &&
    [rust("commands/runtime"), runtime].every(source => source.includes("checked_runtime_status(") && /\.trust\s*\.save\(/.test(source)) &&
    /fn resolve_verified_sidecar[\s\S]*checked_runtime_paths\(/.test(rust("commands/runtime/resolution")) &&
    /resolve_verified_sidecar\(app\)\?[\s\S]*\.command\(&exe\)[\s\S]*\.spawn\(\)/.test(rust("screen/client")) &&
    /migration_trust\([\s\S]*trust\.verify_at\([\s\S]*trust\.save\([\s\S]*write_json_atomic/.test(changeRoot),
    "B02: all runtimes must match a verified install or migration in app data for status, reuse and spawn.");
  const publisher = rust("platform/publisher").split("#[cfg(test)]")[0];
  const ld = rust("platform/ldplayer").split("#[cfg(test)]")[0];
  requireCheck(!/\.ancestors\(|Get-PSDrive|dnmultiplayer|[A-Z]:\\LDPlayer/i.test(ld) &&
    /"process" =>[\s\S]*"install" => path[\s\S]*_ => return None/.test(ld) &&
    ['"dnplayer.exe"', '"vms"', '"ldconsole.exe"', '"dnconsole.exe"', "symlink_metadata"].every(s => ld.includes(s)) &&
    /installation_console\(source, path\)[\s\S]*publisher::verified_images\([\s\S]*Vendor::LdPlayer[\s\S]*\.arg\("list2"\)/.test(ld),
    "B03: never run an unverified LDPlayer candidate or search arbitrary drives and ancestors.");
  const locks = rust("device_operation/shared");
  requireCheck(/fn probe_boot_id[\s\S]*0\.\.2[\s\S]*platform::boot_id[\s\S]*fn device_boot_id[\s\S]*probe_boot_id\([\s\S]*output_with_timeout[\s\S]*\/proc\/sys\/kernel\/random\/boot_id/.test(rust("adb")) &&
    /physical_device_lock_key\(serial\)[\s\S]*acquire_key\(&key, serial\)/.test(locks) &&
    rust("device_operation").includes("crate::adb::device_boot_id") && rust("profiles/runtime").includes(".with_adb_path(") &&
    rust("device_operation/cancellation").includes("devices.reserve_device(serial)") &&
    [adb, rust("commands/automation/startup"), rust("packet_capture/capture")].every(s => s.includes(".bind_device(")),
    "B04: physical boot identity must be shared by device leases across profiles and processes.");
  const display = rust("platform/mumu");
  // Keep each check inside the function it guards. A later helper must not
  // accidentally satisfy a missing stderr check or an out-of-order return.
  const displayBody = name => (display.split("fn " + name + "(")[1]?.split("\n}")[0] ?? "")
    .replace(/\/\/[^\n]*/g, "").replace(/\s+/g, " ").trim();
  const fatal = displayBody("fatal_display_error");
  const notice = displayBody("harmless_adb_notice");
  const output = displayBody("check_display_output");
  const kind = displayBody("display_kind");
  const record = displayBody("has_structured_display_record");
  const containsAll = (body, terms) => terms.every(term => body.includes('"' + term + '"'));
  const fatalTerms = ["permission denial", "permission denied", "can't find service", "securityexception", "exception occurred"];
  const noticePrefixes = [
    'lower.is_empty()',
    'lower == "* daemon started successfully"',
    'lower == "* daemon started successfully *"',
    'lower == "* daemon not running; starting now"',
    'lower.starts_with("* daemon not running; starting now ")',
    'lower.starts_with("adb: warning:")',
  ];
  requireCheck(/for attempt in 0\.\.2 .*display_kind\(&display\)\?.*if attempt == 1 .*return DisplayProbe::ProbeFailed/.test(displayBody("display_probe")) &&
    /DisplayProbe::ProbeFailed\(error\) => return Err\(error\)/.test(display) &&
    /fn run_display_dump[\s\S]*check_display_output\(output\.status\.success\(\), &output\.stdout, &output\.stderr\)/.test(display) &&
    /strip_prefix\("Display "\).*strip_prefix\("mDisplayId="\).*strip_prefix\("DisplayDeviceInfo\{"\).*strip_suffix\('\}'\)/.test(record) &&
    !/display manager/i.test(record + kind) &&
    containsAll(fatal, fatalTerms) && [...fatal.matchAll(/"[^"]*"/g)].length === fatalTerms.length &&
    /\.any\(\|text\| lower\.contains\(text\)\)$/.test(fatal) &&
    containsAll(notice, ["device offline", "device not found", "unauthorized", "error:", "failed"]) &&
    /if fatal_display_error\(&lower\) \|\| .*\.any\(\|text\| lower\.contains\(text\)\) \{ return false; \} lower\.is_empty\(\)/.test(notice) &&
    notice.endsWith(noticePrefixes.join(" || ")) &&
    /if !success \{ return Err\(.*if !err_text\.is_empty\(\) \{ if !err_text\.lines\(\)\.all\(harmless_adb_notice\) \|\| !has_structured_display_record\(&out\) \{ return Err\(.*tracing::warn!.*\} Ok\(out\)$/.test(output) &&
    !/return Ok|return true/.test(output + notice) &&
    /let lower = output\.to_ascii_lowercase\(\); if fatal_display_error\(&lower\) \{ return Err\(.*?\); \} if has_structured_display_record\(output\) \{ return Ok\(lower\.contains\("mumuscreen"\)\); \} if \["error", "failed", "not found", "unable to"\] \.iter\(\) \.any\(\|text\| lower\.contains\(text\)\) \{ return Err\(.*?\); \} Err\(/.test(kind),
    "B05: retry failed probes once. Reject fatal display errors before structured records, allow only harmless ADB stderr with a valid tree, and ignore diagnostic fields inside valid dumps.");
  const shop = rust("commands/automation/cn_storm_pod_shop");
  const verify = shop.split("fn verify_purchase_with(")[1]?.split("fn exit_to_terminal_with(")[0] ?? "";
  requireCheck(/observe_file_with_recovery\([\s\S]*true,[\s\S]*purchase_snapshot\([\s\S]*read_dialog,\s*read_list,/.test(verify) &&
    !/read_list\(|observe_with_recovery\(/.test(verify) &&
    /fn purchase_snapshot[\s\S]*text\(cv, frame\)[\s\S]*list\(cv, frame, &rows\)/.test(shop),
    "B06: receipt text, icons and balances must be read inside one fresh observation.");
  const certificate = rust("packet_capture/preflight").split("fn inspect_certificate(")[1]?.split("#[cfg(test)]")[0] ?? "";
  requireCheck(/shell_check = if sdk < 34[\s\S]*check_dir "\$trust_dir"[\s\S]*zygote = if sdk >= 34/.test(certificate) &&
    ["pidof zygote", "pidof zygote64", "pidof com.reqable.android", "pidof {package}", "/proc/$pid/root$trust_dir"].every(s => certificate.includes(s)) &&
    certificate.split('check_dir "$trust_dir"').length === 2,
    "B07: Android 14+ must check target process APEX namespaces without requiring the shell overlay.");
  requireCheck(rust("commands/projects/member_relocation_tests").includes('"avoidAdjacentSameServant": true'),
    "B08: party relocation must preserve per-turn card preferences.");
  const assets = rust("commands/assets");
  requireCheck(/IMAGE_DIRS: .* = \["servants", "ces", "mystic-codes", "icons"\]/.test(assets) &&
    /app\.state::<ExternalImageGrants>\(\)[\s\S]*allow_directory\(dir, true\)[\s\S]*reconcile_image_grants\([\s\S]*forbid_directory\(dir, true\)/.test(assets) &&
    /fn external_images[\s\S]*canonicalize\(\)[\s\S]*fn revoke_historical[\s\S]*is_redirect[\s\S]*forbid\(safe\)[\s\S]*forbid\(dir\)/.test(assets) &&
    /history\.retain[\s\S]*revoke_historical\([\s\S]*errors\.push[\s\S]*history\.insert\(/.test(assets) &&
    /current\.switch_to\(target\)[\s\S]*refresh_asset_protocol_scope\(/.test(changeRoot) &&
    rust("lib").includes("ExternalImageGrants::default()") &&
    rust("lib").includes("refresh_asset_protocol_scope(app.handle())"),
    "B09: authorize only four image subdirectories including icons, revoke previous external grants and refresh on startup.");
  const catalog = rust("commands/catalog/data");
  requireCheck(!/ASSETS_ROOT|static .*Mutex<Option<PathBuf>>|static .*AtomicU64/.test(catalog) &&
    catalog.includes("app.state::<Arc<ResourceRoot>>()") && catalog.includes("upgrade()?.snapshot()") &&
    /fn switch_to[\s\S]*self\.root = target[\s\S]*self\.generation =/.test(storage) &&
    /current\.switch_to\(target\)[\s\S]*drop\(current\)/.test(changeRoot),
    "B10: catalog location and generation must come from the same managed state snapshot.");
  const points = read("sidecar/cv-code/mash_cv/cn_story_quest.py");
  const select = adb.split("fn select_adb_device(")[1]?.split("#[tauri::command]")[0] ?? "";
  requireCheck(/gate_text = _point_text\(all_fragments\)[\s\S]*row_text = _point_text\(raw_fragments\)[\s\S]*gate_text = row_text/.test(points) &&
    story.includes(":：") && points.includes(":："), "S04: normalize the same row and screen evidence for point gates.");
  requireCheck(select.includes("output_with_timeout(") && !/\.output\(\)/.test(select), "S08: manual ADB selection must be bounded.");
  requireCheck(["Allowed", "Denied", "Unknown"].every(mode => capture.includes("VpnPermission::" + mode)) &&
    capture.includes("无法确认 VPN 授权状态"), "S10: failure to read appops cannot establish a VPN denial.");
  requireCheck(publisher.includes("Get-AuthenticodeSignature -LiteralPath") && publisher.includes('status != "Valid"') &&
    /fn publisher_fields[\s\S]*"O" \|\| field == "CN"[\s\S]*fn trusted_signature[\s\S]*publisher_fields\(subject\)[\s\S]*== normalize\(name\)/.test(publisher) &&
    !/\.contains\(|-notmatch|-like/.test(publisher) && !/SignerCertificate\.Subject\s+-\w*match/.test(ld + display),
    "N01/B03: require valid signatures and exact normalized O or CN values for each emulator vendor.");
  const mumuWindows = display.split("#[cfg(windows)]\nmod imp")[1] ?? "";
  requireCheck(!/\.ancestors\(|\.take\(7\)/.test(display) &&
    /fn installation_root[\s\S]*"nx_main"[\s\S]*"shell"[\s\S]*"nx_device"[\s\S]*manager_path\(root\)\?/.test(display) &&
    /fn plain_component[\s\S]*is_redirect[\s\S]*fn manager_path[\s\S]*has_core/.test(display) &&
    /fn verified_manager[\s\S]*publisher::verified_images\([\s\S]*Vendor::MuMu/.test(mumuWindows) &&
    /fn verified_sdk[\s\S]*verify_sdk_with\(sdk_path\(root\)[\s\S]*publisher::verified_images\([\s\S]*Vendor::MuMu/.test(mumuWindows) &&
    /fn sdk_display[\s\S]*verified_sdk\(&instance\.root[\s\S]*Library::load\(&path\)\?[\s\S]*drop\(_sdk_handles\)/.test(mumuWindows) &&
    /fn endpoints[\s\S]*verified_manager\([\s\S]*external_command\(manager\)/.test(mumuWindows) &&
    /fn matching_adb_serials[\s\S]*verified_manager\([\s\S]*query\(&manager/.test(mumuWindows) &&
    /fn resolve_multiple[\s\S]*verified_manager\([\s\S]*run\(&manager/.test(mumuWindows),
    "N01: use fixed MuMu layouts and verified managers/SDK DLLs for every automatic query.");
  const atomic = rust("storage");
  const updates = ["commands/assets/import", "commands/assets/patches", "commands/assets/import_validation",
    "commands/runtime/archive", "commands/download_util", "commands/resource_storage"].map(name => rust(name).split("#[cfg(test)]")[0]);
  requireCheck(/fn staged_output[\s\S]*NamedTempFile::new_in\(parent\)[\s\S]*fn copy_file_atomic[\s\S]*io::copy[\s\S]*\.persist\(target\)/.test(atomic) &&
    updates.every(code => !/fs::copy\(|File::create\(|\.truncate\(true\)|\.append\(true\)/.test(code)) &&
    updates[0].includes("copy_file_atomic(&source_path, &destination_path)") &&
    updates[1].includes("copy_file_atomic(source, target)") &&
    [updates[0], updates[2], updates[3], updates[4]].every(source => /staged_output\([\s\S]*\.persist\(/.test(source)) &&
    /fn fresh_partial[\s\S]*fresh_partial\(\s*&partial,[\s\S]*fresh_partial\(\s*&partial,/.test(updates[4]),
    "B01: detach hard links via fresh same-directory staged files for merges, patches, ZIP extraction and resumed writes.");
  const migration = trust.split("fn migration_trust(")[1] ?? "";
  requireCheck(!/(?:old|root)\s*[!=]=\s*default/.test(trust) && !migration.includes("RuntimeTrust::measure") &&
    /RuntimeTrust::load\(default\)\.ok_or\(INVALID\)\?[\s\S]*trust\.verify_at\(old/.test(migration) &&
    trust.includes("status.needs_verification = !trusted") && !rust("lib").includes("cleanup_installed_runtime_downloads(") &&
    /install_cached_runtime\([\s\S]*result\.trust\.save\(default\)\?[\s\S]*remove_installed_archive\(zip_path\)/.test(rust("commands/runtime/download")) &&
    read("src/features/settings/RuntimeBundleButton.tsx").includes("status.needsVerification"),
    "B02: a legacy receipt cannot authorize executing, migrating or removing the last verifiable cached ZIP.");
  const integration = read("src-tauri/tests/device_lock_multiprocess.rs");
  requireCheck(/physical-identity-barrier\.lock[\s\S]*if identity\.is_some\(\)[\s\S]*barrier\.try_lock_shared\(\)[\s\S]*else[\s\S]*barrier\.try_lock\(\)[\s\S]*WouldBlock[\s\S]*SharedDeviceLease \{[\s\S]*barrier,/.test(locks) &&
    ["known_holder_excludes_unknown_alias", "unknown_holder_excludes_known_alias", "pair_different_devices_can_overlap"].every(name => integration.includes(name)),
    "B04: unconfirmed devices need an exclusive identity barrier; known devices must share the barrier.");
  const testRustJob = read(".github/workflows/davinci-release.yml").split("\n  test-rust:\n")[1]?.split("\n  test-cv:\n")[0] ?? "";
  requireCheck(/^      - run: cargo test --locked --lib --manifest-path src-tauri\/Cargo\.toml\s+- run: cargo test --locked --test device_lock_multiprocess --manifest-path src-tauri\/Cargo\.toml\s*$/m.test(testRustJob),
    "S11: run the cross-process device lease tests in the release test-rust job.");
  requireCheck(/origin:\s*BondTicketOrigin::Ordinary/.test(bondCapture) &&
    !/static\s+SUSPECTS/.test(bondCapture) &&
    /pub\(crate\)\s+struct\s+LegacyBondTicketSuspects/.test(bondCapture) &&
    /save\(path, state\)\?;\s*suspects\.sync_saved\(path, state\);/.test(bondCapture) &&
    /ticket\.origin == BondTicketOrigin::Ordinary[\s\S]*return Ok\(false\);[\s\S]*ticket\.legacy_chapter_suspect = true/.test(bondCapture) &&
    read("src/features/workflows/WorkflowDock.tsx").includes("&& !bondIsLegacySuspect"),
    "Bond ticket provenance must use managed state, clear suspects only after write success, and separate Ordinary from LegacyUnknown.");
  const chapterRuntime = rust("commands/automation/cn_chapter/runtime");
  const freeRuntime = rust("commands/automation/cn_chapter/free_card");
  requireCheck(/guard\.record_danger\(abort_if_dangerous_resource_screen\(/.test(freeRuntime) &&
    /if progress\.reward_conflict\s*\{\s*guard\.record_reward_conflict\(\)\?;/.test(freeRuntime) &&
    read("sidecar/cv-code/mash_cv/cn_free_quest.py").includes('"rewardConflict": False'),
    "Free-card guards must record danger modals and structured rewardConflict before any recovery or retry.");
  const interludeSettlement = rust("runner/interlude/settlement");
  requireCheck(/classify_in_run_story_skip_yes_prompt\(&ocr_frags, false\)/.test(interludeSettlement) &&
    /fn should_probe_interlude_skip_yes[\s\S]*runtime\.skip_confirm_attempts > 0/.test(interludeSettlement) &&
    /runtime\.skip_confirm_attempts >= MAX_INTERLUDE_SKIP_CONFIRM_TAPS/.test(interludeSettlement) &&
    /InterludeSettlementStep::PromptTapped => true,/.test(rust("runner/engine")),
    "Interlude story skip fallback must keep probing skip_yes across confirm retries, cap retries, and preserve Unknown timeout on PromptTapped.");
  const chapterRouting = rust("commands/automation/cn_chapter/routing");
  const chapterReadings = rust("commands/automation/cn_chapter/readings");
  const chapterTests = rust("commands/automation/cn_chapter/tests");
  requireCheck(/let has_top_left_control =[\s\S]*if has_top_left_control[\s\S]*RouteAction::Arrived[\s\S]*self\.unsettled_ui_frames < 8/.test(chapterRouting) &&
    /self\.button_waits \+= 1;\s*if self\.button_waits < 6 \{\s*return Ok\(ListingAction::Wait\);/.test(chapterRouting) &&
    /RouteAction::Wait => \{\s*need_fresh = true;\s*slide\.expect_page\(\);\s*\}/.test(chapterRuntime) &&
    chapterTests.includes("fn chapter_entry_waits_for_top_left_control_slide_in_before_arriving_or_failing"),
    "Chapter entry routing must wait for top-left control slide-in, require a fresh frame and a list at rest after RouteAction::Wait, and keep ListingRoute bounded.");
  requireCheck(/resolve_free_card_title\(&mut scratch, title\)/.test(chapterRouting) &&
    /const FREE_LISTING_AREA:\s*\[f64;\s*4\]\s*=\s*\[0\.596,\s*0\.13,\s*0\.285,\s*0\.70\];/.test(freeRuntime) &&
    (freeRuntime.match(/resolve_free_card_title\(&mut rows,/g) || []).length >= 4 &&
    /canonical_title\.chars\(\)\.count\(\) >= 4 && canonical_title\.chars\(\)\.all\(is_cjk_ideograph\)/.test(chapterReadings) &&
    /let window = &line\[start\.\.start \+ win_len\];/.test(chapterReadings) &&
    chapterTests.includes("fn free_card_title_merges_same_line_splits_and_aligns_with_listing_scroll"),
    "Free-quest title matching must unify resolve_free_card_title across probe/settle/entry/ListingScroll, restrict 0.84 to pure >=4 CJK titles, and merge only contiguous same-line windows.");
  return errors;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { runCli } = await import("./shared/check-fix-invariants.mjs");
  runCli(checkImplementation);
}
