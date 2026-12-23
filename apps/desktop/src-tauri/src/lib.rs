//! Tauri command surface for the desktop client.
//!
//! Each read command is a thin async wrapper over [`McpService`] — the same
//! read-only service the `dbboard-mcp` stdio server exposes to external
//! agents (ADR-0046). Sharing it is deliberate: the engine-enforced
//! read-only guarantee has one implementation, and this crate adds a
//! transport (Tauri IPC in place of JSON-RPC over stdio), not DB logic.
//!
//! Errors are flattened to `String` because Tauri serialises a command's
//! `Err` to the frontend as JSON; the frontend only needs the message,
//! not the typed variant.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

mod ai;
mod browse;
mod connections;
mod dump;
mod history;
mod queries;
mod restore;
mod review;
mod startup;
mod ui_state;

use dbboard_config::activity::{ActivityLog, Via};
use dbboard_config::secrets::{os_secret_store, SecretStore};
use dbboard_config::update_attempt;
use dbboard_config::{AnnotationsAdmin, ConnectionAdmin, SavedQueryAdmin};
use dbboard_mcp::McpService;

/// The managed state backing every command.
///
/// `service` is the read path: [`McpService`] reads `connections.toml`
/// fresh on each call and caches adapters. `admin` is the write path:
/// [`ConnectionAdmin`] owns the same `connections.toml` plus the keyring
/// and is the *only* thing that mutates them (ADR-0062). The two share
/// one `connections.toml`, so after a write we evict the matching cached
/// adapter from `service` to keep the read path from serving stale
/// credentials.
///
/// `annotations` is the note write path: [`AnnotationsAdmin`] owns
/// `annotations.toml` (the same file `service` reads, and the egui app and
/// MCP server share). Notes never touch the database or the read adapters,
/// so — unlike a connection write — a note write needs no cache eviction;
/// `service` re-reads the file on the next `get_annotations` (ADR-0045).
///
/// `dump_cancel` is the one shared cancellation flag for a logical backup
/// (ADR-0049): [`dump::run_dump`] polls it between tables, [`dump::cancel_dump`]
/// flips it. Only one dump runs at a time, so a single flag suffices; a new
/// run clears it first (see `dump::run_dump`). `restore_cancel` is the
/// symmetric flag for a logical restore (ADR-0051), owned by the `restore`
/// submodule — a restore and a dump are never in flight together, but keeping
/// the flags separate avoids one cancelling the other by accident.
///
/// Fields are `pub(crate)` so the `dump` and `restore` submodules' commands
/// can reach the service and the cancel flags.
pub(crate) struct AppState {
    pub(crate) service: McpService,
    pub(crate) admin: Mutex<ConnectionAdmin>,
    pub(crate) annotations: Mutex<AnnotationsAdmin>,
    /// The saved-query write path: [`SavedQueryAdmin`] owns
    /// `saved-queries.toml`. Like notes, a saved query never reaches a
    /// database or an adapter, so a write needs no cache eviction (ADR-0147).
    pub(crate) saved_queries: Mutex<SavedQueryAdmin>,
    pub(crate) dump_cancel: Arc<AtomicBool>,
    pub(crate) restore_cancel: Arc<AtomicBool>,
    /// The AI assistant layer (ADR-0052): the live provider slot, the optional
    /// `ai-providers.toml` admin, the shared keyring handle, and the in-flight
    /// cancel flag. Owned by the `ai` submodule; see [`ai::AiState`].
    pub(crate) ai: ai::AiState,
    /// Launch-to-first-paint, as the app itself saw it (ADR-0156).
    /// `docs/startup-measurement.md` could only time the window *existing*;
    /// what the webview does afterwards is invisible from outside.
    pub(crate) startup: startup::StartupClock,
}

/// Build the service against the platform default `connections.toml` /
/// `annotations.toml` (the same files the egui app and MCP server read)
/// and run the Tauri app.
///
/// # Panics
///
/// Panics if no per-user config directory can be resolved or the Tauri
/// runtime fails to start — both are unrecoverable at launch and there is
/// no UI yet to surface them.
pub fn run() {
    // **Before anything else.** Every line above this one is invisible to the
    // measurement and silently flatters the number (ADR-0156).
    let startup = startup::StartupClock::started();

    let secrets: Arc<dyn SecretStore> = os_secret_store();
    let path =
        dbboard_config::default_path().expect("resolve platform config paths for connections.toml");

    // Copy `connections.toml` aside the first time each build runs, before
    // anything here can write to it (ADR-0155).
    //
    // **This is for rolling back, not for upgrading.** An older build that
    // meets a `kind` it does not know refuses the whole file rather than the
    // one entry, so going back to the last release that worked — the thing a
    // person reaches for when a new one does not — can land them on a build
    // showing no connections at all.
    //
    // **A failure here must never stop the launch.** It is a safety net; a
    // net that drops the thing it was strung under is worse than no net. The
    // reason goes to stderr and the app carries on.
    match dbboard_config::store::snapshot_before_version(&path, env!("CARGO_PKG_VERSION")) {
        Ok(Some(taken)) => {
            eprintln!(
                "[dbboard] kept a copy of connections.toml at {}",
                taken.display()
            );
        }
        Ok(None) => {}
        Err(err) => {
            eprintln!("[dbboard] could not keep a copy of connections.toml: {err}");
        }
    }

    let admin = ConnectionAdmin::open(path, Arc::clone(&secrets))
        .expect("open connections.toml for connection management");
    let annotations =
        AnnotationsAdmin::open_default().expect("open annotations.toml for local note editing");
    let saved_queries =
        SavedQueryAdmin::open_default().expect("open saved-queries.toml for saved queries");
    // Stand up the optional AI layer before the service consumes `secrets` —
    // both need the same keyring handle (the `ai.` keyring infix keeps their
    // namespaces apart). A misconfigured assistant degrades to "no provider",
    // never a launch failure (ADR-0052).
    let ai = ai::AiState::bootstrap(&secrets);
    let service = McpService::with_default_paths(secrets)
        .expect("resolve platform config paths for connections.toml");
    // Everything a person runs from the window goes in the activity log next
    // to what agents run over MCP (ADR-0178). No config dir means no log,
    // never a failed launch.
    let service = match ActivityLog::at_default(Via::App) {
        Ok(log) => service.with_activity_log(log),
        Err(_) => service,
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        // Auto-update (ADR-0067). `updater` verifies + installs a signed
        // release; `process` gives the frontend `relaunch()` after install.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(AppState {
            service,
            admin: Mutex::new(admin),
            annotations: Mutex::new(annotations),
            saved_queries: Mutex::new(saved_queries),
            dump_cancel: Arc::new(AtomicBool::new(false)),
            restore_cancel: Arc::new(AtomicBool::new(false)),
            ai,
            startup,
        })
        .invoke_handler(tauri::generate_handler![
            startup::report_first_paint,
            startup::startup_timing,
            browse::list_connections,
            browse::list_tables,
            browse::list_databases,
            browse::describe_table,
            browse::edit_verdict,
            browse::edit_table,
            browse::get_annotations,
            browse::set_table_note,
            browse::set_column_note,
            browse::search_schema,
            browse::diff_schemas,
            browse::list_relationships,
            browse::run_read_query,
            browse::classify_editor_statement,
            browse::run_editor_write,
            browse::browse_page,
            browse::update_row,
            history::commit_log,
            history::row_history,
            history::commit_diff,
            history::blame,
            history::history_row_key,
            review::pending_changes,
            review::approve_change,
            review::reject_change,
            queries::list_saved_queries,
            queries::save_query,
            queries::delete_saved_query,
            config_path,
            connections::fields::connection_edit_fields,
            connections::connection_marks,
            connections::probe_ssh_host_key,
            connections::add_connection,
            connections::update_connection,
            connections::delete_connection,
            connections::move_connection,
            connections::set_connection_mark,
            connections::duplicate_connection,
            connections::repair_connection_ref,
            connections::foreign_connection_refs,
            connections::reconnect_connection,
            connections::transfer::export_connections,
            connections::transfer::import_connections,
            connections::transfer::save_text_file,
            dump::plan_dump,
            dump::run_dump,
            dump::cancel_dump,
            restore::plan_restore,
            restore::run_restore,
            restore::cancel_restore,
            ai::ai_status,
            ai::ai_explain,
            ai::ai_suggest,
            ai::cancel_ai,
            ai::providers::list_ai_providers,
            ai::providers::add_ai_provider,
            ai::providers::update_ai_provider,
            ai::providers::delete_ai_provider,
            ai::providers::set_active_ai_provider,
            ui_state::get_ui_locale,
            ui_state::set_ui_locale,
            ui_state::report_ui_command_result,
            update_opt_out,
            record_update_attempt,
            take_stalled_update
        ])
        // Start watching `ui-settings.toml` and `ui-command.toml` once state
        // is managed: every path comes from the service, so a watcher and the
        // writer it listens to can never end up on two different files.
        .setup(|app| {
            use tauri::Manager;

            let state = app.state::<AppState>();
            let path = state.service.ui_settings_path().to_path_buf();
            let initial = state.service.ui_locale().locale;
            let handle = app.handle().clone();
            std::thread::spawn(move || ui_state::watch_ui_locale(handle, path, initial));

            let command_path = state.service.ui_command_path();
            let result_path = state.service.ui_result_path();
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                ui_state::watch_ui_command(handle, command_path, result_path)
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("start the dbboard-desktop Tauri app");
}

/// Absolute path of the `connections.toml` this app reads. Pure lookup —
/// resolves the platform config path without touching the file — so the
/// frontend can tell a first-run user *where* to register a connection
/// while the app itself still has no write surface (ADR-0046/0059).
#[tauri::command]
fn config_path() -> Result<String, String> {
    dbboard_config::default_path()
        .map(|p| p.display().to_string())
        .map_err(|e| e.to_string())
}

/// Env var that disables the startup auto-update check. Any non-empty value
/// opts out — parity with the egui client (ADR-0040) so the same knob silences
/// both binaries.
const UPDATE_OPT_OUT_ENV: &str = "DBBOARD_NO_UPDATE_CHECK";

/// Whether the auto-update check is disabled via [`UPDATE_OPT_OUT_ENV`]. The
/// frontend calls this before `check()` so the network request is skipped
/// entirely when the user opted out.
#[tauri::command]
fn update_opt_out() -> bool {
    opt_out(std::env::var(UPDATE_OPT_OUT_ENV).ok().as_deref())
}

/// True when the opt-out env var is present and non-empty. Split out so the
/// policy is unit-testable without mutating process env (mirrors the egui
/// client's `opt_out`).
fn opt_out(value: Option<&str>) -> bool {
    matches!(value, Some(v) if !v.is_empty())
}

/// The running build, as compiled in. The updater plugin reports the same
/// string as `currentVersion` (both come from the workspace version, which
/// `scripts/release-cut.mjs` moves in one step), so a breadcrumb written by
/// one build is always comparable with the build that reads it back.
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Note that an update to `to` is about to be installed.
///
/// Called immediately before the installer takes over, because from that
/// point on this process may never run another line: ADR-0067 hands control
/// to an installer that replaces the binary and relaunches it. When the
/// relaunch does not happen, this file is the only trace left.
#[tauri::command]
fn record_update_attempt(to: String) -> Result<(), String> {
    let path = update_attempt::default_update_attempt_path().map_err(|e| e.to_string())?;
    update_attempt::record(&path, APP_VERSION, &to).map_err(|e| e.to_string())
}

/// Report an update that was started and did not land, once.
///
/// Returns `None` when there is nothing to say — no attempt, or one that
/// finished. Consumes the record either way, so the notice appears on the
/// launch after the failure and not on every launch after that.
#[tauri::command]
fn take_stalled_update() -> Result<Option<update_attempt::StalledUpdate>, String> {
    let path = update_attempt::default_update_attempt_path().map_err(|e| e.to_string())?;
    Ok(update_attempt::take(&path, APP_VERSION))
}

/// Treat a blank/whitespace optional field as absent (matches the egui
/// form's `optional()` helper for D1's `base_url`).
pub(crate) fn none_if_blank(v: Option<String>) -> Option<String> {
    v.filter(|s| !s.trim().is_empty())
}

pub(crate) fn lock_poisoned() -> String {
    "connection store lock was poisoned by a previous panic".to_string()
}

#[cfg(test)]
mod tests {
    //! What is left at the crate root is wiring: the commands delegate to
    //! `McpService` or to a submodule, and both are covered where they live.
    //! These two pin the only decisions made here — when the auto-update
    //! check is silenced, and what counts as an absent optional field.
    use super::none_if_blank;

    #[test]
    fn update_opt_out_only_triggers_on_a_non_empty_value() {
        // Parity with the egui client: any non-empty DBBOARD_NO_UPDATE_CHECK
        // silences the auto-update check; absent/blank leaves it on.
        assert!(super::opt_out(Some("1")));
        assert!(super::opt_out(Some("anything")));
        assert!(!super::opt_out(Some("")));
        assert!(!super::opt_out(None));
    }

    #[test]
    fn none_if_blank_treats_whitespace_as_absent() {
        assert_eq!(none_if_blank(None), None);
        assert_eq!(none_if_blank(Some("   ".to_string())), None);
        assert_eq!(none_if_blank(Some("\t\n".to_string())), None);
        assert_eq!(
            none_if_blank(Some(" v ".to_string())),
            Some(" v ".to_string()),
            "a non-blank value is passed through verbatim, not trimmed"
        );
    }
}
