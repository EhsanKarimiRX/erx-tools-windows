//! The Tauri layer of Secure Notes: managed state, the command wrappers, the
//! one-second timer thread and the save on exit.
//!
//! Every command first checks the window label. Commands that run Argon2 are
//! asynchronous and do their work on a blocking thread; all other commands are
//! asynchronous too, so they never run on the main UI thread.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use zeroize::Zeroizing;

use super::clipboard::{NotesClipboardState, Scope, cleanup, clear_flow};
use super::clock::RealClock;
use super::crypto::{CreateSettings, NOTES_KDF_TARGET, NotesKeys, tune_kdf};
use super::error::NotesError;
use super::export::{
    ExportCrypto, ImportPrep, open_export_typed, prepare_import, read_file_limited,
    render_all_export, render_note_export, write_export_file,
};
use super::format::MAX_FILE_BYTES;
use super::model::{MAX_NOTE_BODY_BYTES, NotesData, PreviewMode};
use super::session::{
    LockReport, NoteListItem, NoteView, NotesSession, NotesStatus, RefreshView, SaveState,
    SettingsView, TickOutcome, UnlockOutcome, WordsView,
};
use super::store::NotesStore;
use crate::tools::vault::passphrase::{
    NOTES_WORD_LIMITS, normalize_passphrase, validate_typed_words_with,
};

/// The label of the hardened notes window.
pub const NOTES_WINDOW_LABEL: &str = "notes";
/// The folder under the app data folder that holds the notes files.
pub const NOTES_DIR_NAME: &str = "notes";
/// How often the timer thread looks at the session.
pub const TICK_INTERVAL: Duration = Duration::from_secs(1);
/// Emitted when the session locks itself because of idle time.
pub const EVENT_AUTO_LOCKED: &str = "notes://auto-locked";
/// Emitted when an autosave ends.
pub const EVENT_AUTOSAVE: &str = "notes://autosave";

/// An error of a Secure Notes command, as the frontend sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NotesCommandError {
    pub code: String,
    pub message: String,
}

#[derive(serde::Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum HelloAction {
    Create,
    Enable,
    Unlock,
    Disable,
}

// Never hold the session lock across a Windows prompt. Locking the window
// invalidates the generation even if the prompt succeeds afterwards.
#[tauri::command]
pub async fn notes_hello(
    window: tauri::Window,
    state: State<'_, NotesState>,
    action: HelloAction,
    typed: Option<String>,
) -> Result<bool, NotesCommandError> {
    use HelloAction::*;
    check_window(&window)?;
    let _cleanup = cleanup(&window, Scope::Notebook);
    let hwnd = window.hwnd().map_err(|_| NotesCommandError::internal())?.0 as isize;
    let shared = Arc::clone(&state.shared);
    let words = Zeroizing::new(typed.unwrap_or_default());
    tauri::async_runtime::spawn_blocking(move || {
        if matches!(action, Create | Enable) && !super::hello::has_tpm() {
            return Err(NotesError::HelloUnavailable.into());
        }
        let generation = with_session(&shared, |session| {
            let status = session.status();
            match action {
                Create if !status.has_file && !status.unlocked => (),
                Enable if status.unlocked && !status.hello => {
                    session.verify_current_words(&words)?;
                }
                Unlock if !status.unlocked && status.hello => (),
                Disable if status.unlocked && status.hello => (),
                _ => return Err(NotesError::VerifyFailed),
            }
            Ok(session.generation())
        })?;
        drop(words);
        if matches!(action, Create | Enable) {
            let keys = NotesKeys::enroll(hwnd)?;
            let id = keys.hello_id().ok_or(NotesError::Internal)?;
            let result = with_session(&shared, |session| {
                if session.generation() != generation {
                    return Err(NotesError::VerifyFailed);
                }
                session.enable_hello(keys, action == Create)?;
                Ok(false)
            });
            if result.is_err() {
                super::hello::remove(&id, hwnd);
            }
            return result;
        }
        let (keys, backup) = read_hello(&shared, generation, |file| {
            NotesKeys::from_hello(file, hwnd)
        })?;
        if action == Disable {
            let settings = production_settings()?;
            let id = keys.hello_id().ok_or(NotesError::Internal)?;
            with_session(&shared, |session| {
                if session.generation() != generation {
                    return Err(NotesError::VerifyFailed);
                }
                session.disable_hello(&keys, &settings)
            })?;
            super::hello::remove(&id, hwnd);
            return Ok(false);
        }
        finish_hello_unlock(&shared, generation, keys, backup)
    })
    .await
    .map_err(|_| NotesCommandError::internal())?
}

// Only read/format failures may select the fallback file. Never retry a
// cancelled prompt, a missing provider or a failed write against the backup.
pub(super) fn read_hello(
    shared: &NotesShared,
    generation: u64,
    mut recover: impl FnMut(&[u8]) -> Result<NotesKeys, NotesError>,
) -> Result<(NotesKeys, bool), NotesCommandError> {
    let read = |backup| {
        let mut guard = lock_shared(shared);
        let session = guard.as_mut().ok_or(NotesError::NotUnlocked)?;
        if session.generation() != generation {
            return Err(NotesError::VerifyFailed);
        }
        session.hello_file(backup)
    };
    let mut attempt = |backup| -> Result<_, NotesError> {
        let file = read(backup)?;
        let keys = recover(&file)?;
        Ok((keys, backup))
    };
    match attempt(false) {
        Err(
            first @ (NotesError::DamagedFile
            | NotesError::NoNotesFile
            | NotesError::Io
            | NotesError::FileTooLarge),
        ) => match attempt(true) {
            Err(NotesError::NoNotesFile) => Err(first.into()),
            result => result.map_err(Into::into),
        },
        result => result.map_err(Into::into),
    }
}

pub(super) fn finish_hello_unlock(
    shared: &NotesShared,
    generation: u64,
    keys: NotesKeys,
    backup: bool,
) -> Result<bool, NotesCommandError> {
    with_session(shared, |session| {
        if session.generation() != generation {
            return Err(NotesError::VerifyFailed);
        }
        Ok(session.open_hello(keys, backup)?.used_backup)
    })
}

impl NotesCommandError {
    /// Secure Notes is not available (no session could be built).
    pub fn unavailable() -> NotesCommandError {
        NotesCommandError {
            code: "unavailable".to_string(),
            message: "Secure Notes is not available.".to_string(),
        }
    }

    /// A background task failed.
    pub fn internal() -> NotesCommandError {
        NotesCommandError {
            code: "internal".to_string(),
            message: "Internal error in Secure Notes.".to_string(),
        }
    }
}

impl std::fmt::Display for NotesCommandError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.message)
    }
}

impl From<NotesError> for NotesCommandError {
    fn from(error: NotesError) -> NotesCommandError {
        let code = match &error {
            NotesError::BackupFolder => "backup_folder",
            NotesError::BackupPrune => "backup_prune",
            NotesError::NotANotesFile => "not_a_notes_file",
            NotesError::UnsupportedVersion => "unsupported_version",
            NotesError::DamagedFile => "damaged_file",
            NotesError::WrongPassphraseOrHeader => "wrong_passphrase_or_header",
            NotesError::InvalidKdfParams => "invalid_kdf_params",
            NotesError::KeyDerivationFailed => "key_derivation_failed",
            NotesError::FileTooLarge => "file_too_large",
            NotesError::NotesTooLarge => "notes_too_large",
            NotesError::RandomUnavailable => "random_unavailable",
            NotesError::HelloCancelled => "hello_cancelled",
            NotesError::HelloUnavailable => "hello_unavailable",
            NotesError::Internal => "internal",
            NotesError::DataInvalid => "data_invalid",
            NotesError::DataTooNew => "data_too_new",
            NotesError::NoteTooLarge => "note_too_large",
            NotesError::TitleTooLong => "title_too_long",
            NotesError::TooManyNotes => "too_many_notes",
            NotesError::NoteNotFound => "note_not_found",
            NotesError::Io => "io",
            NotesError::NoNotesFile => "no_notes_file",
            NotesError::AlreadyExists => "already_exists",
            NotesError::VerifyFailed => "verify_failed",
            NotesError::NotUnlocked => "not_unlocked",
            NotesError::AlreadyUnlocked => "already_unlocked",
            NotesError::WordsNotConfirmed => "words_not_confirmed",
            NotesError::WordsNotRetyped => "words_not_retyped",
            NotesError::WrongImportPassphrase => "wrong_import_passphrase",
            NotesError::NoPendingImport => "no_pending_import",
            NotesError::Words(_) => "words",
        };
        NotesCommandError {
            code: code.to_string(),
            message: error.to_string(),
        }
    }
}

/// What one import step did, as the frontend sees it. JSON shapes:
/// `{"status":"cancelled"}`,
/// `{"status":"imported","count":2,"legacy":false}`,
/// `{"status":"needs_passphrase","token":"<32 hex chars>"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ImportResult {
    Cancelled,
    Imported { count: usize, legacy: bool },
    NeedsPassphrase { token: String },
}

/// The session behind the commands. `None` means Secure Notes is unavailable.
pub struct NotesShared {
    backup_job: Mutex<()>,
    session: Mutex<Option<NotesSession>>,
}

impl NotesShared {
    pub fn new(session: Option<NotesSession>) -> NotesShared {
        NotesShared {
            backup_job: Mutex::new(()),
            session: Mutex::new(session),
        }
    }
}

impl Default for NotesShared {
    fn default() -> NotesShared {
        NotesShared::new(None)
    }
}

/// The managed state of Secure Notes.
#[derive(Default)]
pub struct NotesState {
    shared: Arc<NotesShared>,
}

impl NotesState {
    /// The shared session, for the other Secure Notes modules.
    pub(crate) fn shared(&self) -> Arc<NotesShared> {
        Arc::clone(&self.shared)
    }
}

/// Locks the session. A poisoned lock is recovered: the app aborts on a panic
/// in release builds, so this only matters in tests and development.
pub(crate) fn lock_shared(shared: &NotesShared) -> MutexGuard<'_, Option<NotesSession>> {
    shared
        .session
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Runs `f` on the session, or fails with "unavailable" when there is none.
pub fn with_session<T>(
    shared: &NotesShared,
    f: impl FnOnce(&mut NotesSession) -> Result<T, NotesError>,
) -> Result<T, NotesCommandError> {
    let mut guard = lock_shared(shared);
    let session = guard.as_mut().ok_or_else(NotesCommandError::unavailable)?;
    f(session).map_err(NotesCommandError::from)
}

/// True only for the window that may use Secure Notes.
pub fn check_window_label(label: &str) -> bool {
    label == NOTES_WINDOW_LABEL
}

/// Rejects every window except the one named by `NOTES_WINDOW_LABEL`.
fn check_window(window: &tauri::Window) -> Result<(), NotesCommandError> {
    if check_window_label(window.label()) {
        Ok(())
    } else {
        Err(NotesCommandError {
            code: "wrong_window".to_string(),
            message: "This window may not use Secure Notes.".to_string(),
        })
    }
}

/// Saves (unless forced) and locks. A failed save leaves the session unlocked.
pub(super) fn lock_impl(
    shared: &NotesShared,
    force: bool,
    clear: impl FnOnce(),
) -> Result<LockReport, NotesCommandError> {
    with_session(shared, |session| {
        if !force && session.status().unlocked {
            session.save_now()?;
        }
        let report = session.lock();
        clear();
        Ok(report)
    })
}

/// Completes the create flow with `settings`.
pub fn finish_create_impl(
    shared: &NotesShared,
    settings: &CreateSettings,
) -> Result<(), NotesCommandError> {
    with_session(shared, |session| session.finish_create(settings))
}

/// What changing the passphrase did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangePassphraseResult {
    pub old_backup_gone: bool,
}

/// Changes the passphrase and reports what happened to the old backup.
pub fn change_passphrase_impl(
    shared: &NotesShared,
    current_typed: &str,
    settings: &CreateSettings,
) -> Result<ChangePassphraseResult, NotesCommandError> {
    with_session(shared, |session| {
        let report = session.change_passphrase(current_typed, settings)?;
        Ok(ChangePassphraseResult {
            old_backup_gone: report.old_backup_gone,
        })
    })
}

/// Tunes the KDF for this machine and builds the production settings. This
/// takes about one second, so it must run outside the session lock.
pub fn production_settings() -> Result<CreateSettings, NotesError> {
    let kdf = tune_kdf(NOTES_KDF_TARGET)?;
    CreateSettings::new(kdf)
}

/// One timer tick. Never blocks: a busy session is skipped.
pub(super) fn tick_once(shared: &NotesShared, clear: impl FnOnce()) -> Option<TickOutcome> {
    let mut guard = match shared.session.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::WouldBlock) => return None,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
    };
    let outcome = guard.as_mut()?.tick();
    if outcome.locked.is_some() {
        clear();
    }
    Some(outcome)
}

/// The payload of the autosave event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutosaveEvent {
    pub ok: bool,
}

/// The payload of the auto-locked event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoLockedEvent {
    pub final_save_failed: bool,
}

/// The events a tick produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TickEvents {
    pub autosave: Option<AutosaveEvent>,
    pub auto_locked: Option<AutoLockedEvent>,
}

/// Turns one tick outcome into the events the frontend listens for.
pub fn events_for(outcome: &TickOutcome) -> TickEvents {
    let autosave = if outcome.autosaved {
        Some(AutosaveEvent { ok: true })
    } else if outcome.autosave_failed {
        Some(AutosaveEvent { ok: false })
    } else {
        None
    };
    let auto_locked = outcome.locked.map(|report| AutoLockedEvent {
        final_save_failed: report.final_save_failed,
    });
    TickEvents {
        autosave,
        auto_locked,
    }
}

/// Locks the session at exit, blocking until the lock is free.
pub fn exit_save(shared: &NotesShared) -> Option<LockReport> {
    let mut guard = lock_shared(shared);
    guard.as_mut().map(|session| session.lock())
}

/// Builds the session from the app data folder and starts the timer thread.
/// Without the timer there is no auto-lock, so a failure fails closed.
pub fn init(app: &AppHandle) {
    let Ok(app_local_data_dir) = app.path().app_local_data_dir() else {
        return;
    };
    let dir = app_local_data_dir.join(NOTES_DIR_NAME);
    let session = NotesSession::new(NotesStore::new(dir), Box::new(RealClock));
    let shared = Arc::clone(&app.state::<NotesState>().shared);
    *lock_shared(&shared) = Some(session);

    let handle = app.clone();
    let thread_shared = Arc::clone(&shared);
    let spawned = std::thread::Builder::new()
        .name("notes-tick".to_string())
        .spawn(move || {
            loop {
                std::thread::sleep(TICK_INTERVAL);
                if let Some(outcome) = tick_once(&thread_shared, || {
                    let clipboard = handle.state::<NotesClipboardState>();
                    clipboard.clear_through(Scope::Notes, clipboard.watermark());
                }) {
                    let events = events_for(&outcome);
                    if let Some(payload) = events.autosave {
                        let _ = handle.emit_to(NOTES_WINDOW_LABEL, EVENT_AUTOSAVE, payload);
                    }
                    if let Some(payload) = events.auto_locked {
                        let _ = handle.emit_to(NOTES_WINDOW_LABEL, EVENT_AUTO_LOCKED, payload);
                    }
                }
            }
        });
    if spawned.is_err() {
        *lock_shared(&shared) = None;
    }
}

/// Saves and locks on exit; the result is ignored.
pub fn on_exit(app: &AppHandle) {
    let _ = exit_save(&app.state::<NotesState>().shared);
    let clipboard = app.state::<NotesClipboardState>();
    clipboard.clear_through(Scope::Notes, clipboard.watermark());
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowStatus {
    #[serde(flatten)]
    notebook: NotesStatus,
    has_tpm: bool,
}

#[tauri::command(async)]
pub fn notes_status(
    window: tauri::Window,
    state: State<'_, NotesState>,
) -> Result<WindowStatus, NotesCommandError> {
    check_window(&window)?;
    let has_tpm = super::hello::has_tpm();
    let notebook = with_session(&state.shared, |session| Ok(session.status()))?;
    Ok(WindowStatus { notebook, has_tpm })
}

#[tauri::command]
pub async fn notes_backup(
    window: tauri::Window,
    state: State<'_, NotesState>,
    action: super::backup::Action,
) -> Result<Option<super::backup::BackupView>, NotesCommandError> {
    use super::backup::Action::*;
    check_window(&window)?;
    let app = window.app_handle().clone();
    let shared = state.shared();
    let _cleanup = matches!(action, Setup { .. } | Forget).then(|| cleanup(&window, Scope::Export));
    let (generation, view) = with_session(&shared, |s| Ok((s.generation(), s.backup_view()?)))?;
    if matches!(action, Read) {
        return Ok(Some(view));
    }
    tauri::async_runtime::spawn_blocking(move || {
        // Serialize publication, pruning and policy changes without blocking
        // note editing or the lock timer while doing IO or deriving keys.
        let _job = shared
            .backup_job
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if matches!(action, Run) {
            let job = with_session(&shared, |s| {
                if generation != s.generation() {
                    return Err(NotesError::NotUnlocked);
                }
                s.take_backup()
            })?;
            if let Some((config, data)) = job {
                config.snapshot(&data, &production_settings()?)?;
            }
            return Ok(Some(view));
        }
        let folder =
            if matches!(action, Folder) || (matches!(action, Setup { .. }) && !view.configured) {
                let Some(path) = app
                    .dialog()
                    .file()
                    .set_title("Choose an automatic backup folder")
                    .blocking_pick_folder()
                else {
                    if matches!(action, Setup { .. }) {
                        with_session(&shared, |s| {
                            if s.generation() == generation {
                                s.clear_export_words();
                            }
                            Ok(())
                        })?;
                    }
                    return Ok(None);
                };
                Some(path.into_path().map_err(|_| NotesError::BackupFolder)?)
            } else {
                None
            };
        with_session(&shared, |s| {
            if generation != s.generation() {
                return Err(NotesError::NotUnlocked);
            }
            s.configure_backup(action, folder).map(Some)
        })
    })
    .await
    .map_err(|_| NotesCommandError::internal())?
}

#[tauri::command(async)]
pub fn notes_generate_words(
    window: tauri::Window,
    state: State<'_, NotesState>,
    count: usize,
) -> Result<WordsView, NotesCommandError> {
    check_window(&window)?;
    with_session(&state.shared, |session| {
        session
            .generate_words(count)
            .inspect(|_| clear_flow(&window, Scope::Notebook))
    })
}

#[tauri::command(async)]
pub fn notes_refresh_word(
    window: tauri::Window,
    state: State<'_, NotesState>,
    slot: usize,
) -> Result<RefreshView, NotesCommandError> {
    check_window(&window)?;
    with_session(&state.shared, |session| {
        session
            .refresh_word(slot)
            .inspect(|_| clear_flow(&window, Scope::Notebook))
    })
}

#[tauri::command(async)]
pub fn notes_confirm_words_saved(
    window: tauri::Window,
    state: State<'_, NotesState>,
) -> Result<(), NotesCommandError> {
    check_window(&window)?;
    with_session(&state.shared, |session| session.confirm_words_saved())
}

#[tauri::command(async)]
pub fn notes_retype_words(
    window: tauri::Window,
    state: State<'_, NotesState>,
    typed: String,
) -> Result<bool, NotesCommandError> {
    check_window(&window)?;
    let typed = Zeroizing::new(typed);
    with_session(&state.shared, |session| {
        session.retype_words(typed.as_str())
    })
}

#[tauri::command(async)]
pub fn notes_clear_words(
    window: tauri::Window,
    state: State<'_, NotesState>,
) -> Result<(), NotesCommandError> {
    check_window(&window)?;
    with_session(&state.shared, |session| {
        session.clear_words();
        clear_flow(&window, Scope::Notebook);
        Ok(())
    })
}

#[tauri::command(async)]
pub fn notes_export_generate_words(
    window: tauri::Window,
    state: State<'_, NotesState>,
    count: usize,
) -> Result<WordsView, NotesCommandError> {
    check_window(&window)?;
    with_session(&state.shared, |session| {
        session
            .generate_export_words(count)
            .inspect(|_| clear_flow(&window, Scope::Export))
    })
}

#[tauri::command(async)]
pub fn notes_export_refresh_word(
    window: tauri::Window,
    state: State<'_, NotesState>,
    slot: usize,
) -> Result<RefreshView, NotesCommandError> {
    check_window(&window)?;
    with_session(&state.shared, |session| {
        session
            .refresh_export_word(slot)
            .inspect(|_| clear_flow(&window, Scope::Export))
    })
}

#[tauri::command(async)]
pub fn notes_export_confirm_words_saved(
    window: tauri::Window,
    state: State<'_, NotesState>,
) -> Result<(), NotesCommandError> {
    check_window(&window)?;
    with_session(&state.shared, |session| {
        session.confirm_export_words_saved()
    })
}

#[tauri::command(async)]
pub fn notes_export_retype_words(
    window: tauri::Window,
    state: State<'_, NotesState>,
    typed: String,
) -> Result<bool, NotesCommandError> {
    check_window(&window)?;
    let typed = Zeroizing::new(typed);
    with_session(&state.shared, |session| {
        session.retype_export_words(typed.as_str())
    })
}

#[tauri::command(async)]
pub fn notes_export_clear_words(
    window: tauri::Window,
    state: State<'_, NotesState>,
) -> Result<(), NotesCommandError> {
    check_window(&window)?;
    with_session(&state.shared, |session| {
        session.clear_export_words();
        clear_flow(&window, Scope::Export);
        Ok(())
    })
}

#[tauri::command(async)]
pub fn notes_lock(
    window: tauri::Window,
    state: State<'_, NotesState>,
    force: bool,
) -> Result<LockReport, NotesCommandError> {
    check_window(&window)?;
    lock_impl(&state.shared, force, || clear_flow(&window, Scope::Notes))
}

#[tauri::command(async)]
pub fn notes_activity(
    window: tauri::Window,
    state: State<'_, NotesState>,
) -> Result<(), NotesCommandError> {
    check_window(&window)?;
    with_session(&state.shared, |session| {
        if !session.status().unlocked {
            return Err(NotesError::NotUnlocked);
        }
        session.activity();
        Ok(())
    })
}

#[tauri::command(async)]
pub fn notes_save_state(
    window: tauri::Window,
    state: State<'_, NotesState>,
) -> Result<SaveState, NotesCommandError> {
    check_window(&window)?;
    with_session(&state.shared, |session| Ok(session.save_state()))
}

#[tauri::command(async)]
pub fn notes_save_now(
    window: tauri::Window,
    state: State<'_, NotesState>,
) -> Result<(), NotesCommandError> {
    check_window(&window)?;
    with_session(&state.shared, |session| {
        session.save_now()?;
        Ok(())
    })
}

#[tauri::command(async)]
pub fn notes_get_settings(
    window: tauri::Window,
    state: State<'_, NotesState>,
) -> Result<SettingsView, NotesCommandError> {
    check_window(&window)?;
    with_session(&state.shared, |session| session.settings())
}

#[tauri::command(async)]
pub fn notes_set_settings(
    window: tauri::Window,
    state: State<'_, NotesState>,
    preview: PreviewMode,
    auto_lock_minutes: u32,
) -> Result<(), NotesCommandError> {
    check_window(&window)?;
    with_session(&state.shared, |session| {
        session.set_settings(preview, auto_lock_minutes)?;
        session.save_now()?;
        Ok(())
    })
}

#[tauri::command(async)]
pub fn notes_list(
    window: tauri::Window,
    state: State<'_, NotesState>,
    query: String,
) -> Result<Vec<NoteListItem>, NotesCommandError> {
    check_window(&window)?;
    with_session(&state.shared, |session| session.list(&query))
}

#[tauri::command(async)]
pub fn notes_get_note(
    window: tauri::Window,
    state: State<'_, NotesState>,
    id: String,
) -> Result<NoteView, NotesCommandError> {
    check_window(&window)?;
    with_session(&state.shared, |session| session.get_note(&id))
}

#[tauri::command(async)]
pub fn notes_create_note(
    window: tauri::Window,
    state: State<'_, NotesState>,
    title: String,
    body: String,
) -> Result<NoteView, NotesCommandError> {
    check_window(&window)?;
    let title = Zeroizing::new(title);
    let body = Zeroizing::new(body);
    with_session(&state.shared, |session| {
        session.create_note(title.as_str(), body.as_str())
    })
}

#[tauri::command(async)]
pub fn notes_update_note(
    window: tauri::Window,
    state: State<'_, NotesState>,
    id: String,
    title: String,
    body: String,
    styles: Option<Vec<super::model::LineStyle>>,
) -> Result<(), NotesCommandError> {
    check_window(&window)?;
    let title = Zeroizing::new(title);
    let body = Zeroizing::new(body);
    with_session(&state.shared, |session| {
        session.update_note(
            &id,
            title.as_str(),
            body.as_str(),
            styles.unwrap_or_default(),
        )
    })
}

#[tauri::command(async)]
pub fn notes_set_pin(
    window: tauri::Window,
    state: State<'_, NotesState>,
    id: String,
    pinned: bool,
    anchor: Option<String>,
    after: bool,
) -> Result<(), NotesCommandError> {
    check_window(&window)?;
    with_session(&state.shared, |session| {
        session.set_pin(&id, pinned, anchor.as_deref(), after)
    })
}

#[tauri::command(async)]
pub fn notes_delete_note(
    window: tauri::Window,
    state: State<'_, NotesState>,
    id: String,
) -> Result<(), NotesCommandError> {
    check_window(&window)?;
    with_session(&state.shared, |session| session.delete_note(&id))
}

#[tauri::command]
pub async fn notes_finish_create(
    window: tauri::Window,
    state: State<'_, NotesState>,
) -> Result<(), NotesCommandError> {
    check_window(&window)?;
    let _cleanup = cleanup(&window, Scope::Notebook);
    let shared = Arc::clone(&state.shared);
    tauri::async_runtime::spawn_blocking(move || {
        let settings = production_settings()?;
        finish_create_impl(&shared, &settings)
    })
    .await
    .map_err(|_| NotesCommandError::internal())?
}

#[tauri::command]
pub async fn notes_unlock(
    window: tauri::Window,
    state: State<'_, NotesState>,
    typed: String,
) -> Result<UnlockOutcome, NotesCommandError> {
    check_window(&window)?;
    let _cleanup = cleanup(&window, Scope::Notebook);
    let typed = Zeroizing::new(typed);
    let shared = Arc::clone(&state.shared);
    tauri::async_runtime::spawn_blocking(move || {
        with_session(&shared, |session| session.unlock(typed.as_str()))
    })
    .await
    .map_err(|_| NotesCommandError::internal())?
}

#[tauri::command]
pub async fn notes_change_passphrase(
    window: tauri::Window,
    state: State<'_, NotesState>,
    current_typed: String,
) -> Result<ChangePassphraseResult, NotesCommandError> {
    check_window(&window)?;
    let _cleanup = cleanup(&window, Scope::Notebook);
    let current_typed = Zeroizing::new(current_typed);
    let shared = Arc::clone(&state.shared);
    tauri::async_runtime::spawn_blocking(move || {
        let settings = production_settings()?;
        change_passphrase_impl(&shared, current_typed.as_str(), &settings)
    })
    .await
    .map_err(|_| NotesCommandError::internal())?
}

/// A short, safe file name stem taken from a note title.
fn safe_file_stem(title: &str) -> String {
    const MAX_STEM_CHARS: usize = 80;
    let mut stem = String::with_capacity(title.len().min(MAX_STEM_CHARS));
    for ch in title.chars().take(MAX_STEM_CHARS) {
        let clean = if ch.is_control()
            || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        {
            '_'
        } else {
            ch
        };
        stem.push(clean);
    }
    let trimmed = stem.trim().trim_end_matches('.').trim();
    if trimmed.is_empty() {
        return "note".to_string();
    }
    let upper = trimmed.to_ascii_uppercase();
    let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.as_bytes()[3].is_ascii_digit());
    if reserved {
        return format!("_{trimmed}");
    }
    trimmed.to_string()
}

/// Adds the extension when the chosen name has none.
fn ensure_extension(path: PathBuf, extension: &str) -> PathBuf {
    if path.extension().is_none() {
        path.with_extension(extension)
    } else {
        path
    }
}

/// Builds the file bytes of one note. The KDF is tuned ONCE, and only when the
/// export is encrypted (`words` is Some).
fn build_note_export(
    note: &NoteView,
    format: &str,
    words: Option<&str>,
) -> Result<Zeroizing<Vec<u8>>, NotesError> {
    match words {
        Some(words) => {
            let settings = production_settings()?;
            let crypto = ExportCrypto {
                words,
                settings: &settings,
            };
            render_note_export(note, format, Some(&crypto))
        }
        None => render_note_export(note, format, None),
    }
}

fn export_note_blocking(
    app: &AppHandle,
    note: NoteView,
    format: &str,
    words: Option<&str>,
) -> Result<Option<String>, NotesCommandError> {
    let (label, extension) = match format {
        "txt" => ("Text file", "txt"),
        "md" => ("Markdown file", "md"),
        "erxnote" => ("ERX Secure Notes file", "erxnote"),
        _ => return Err(NotesError::DataInvalid.into()),
    };
    let target = app
        .dialog()
        .file()
        .add_filter(label, &[extension])
        .set_file_name(format!("{}.{extension}", safe_file_stem(&note.title)))
        .blocking_save_file();
    let Some(target) = target else {
        return Ok(None);
    };
    let path = ensure_extension(target.into_path().map_err(|_| NotesError::Io)?, extension);
    if path.as_os_str().is_empty() {
        return Ok(None);
    }
    let bytes = build_note_export(&note, format, words)?;
    write_export_file(&path, bytes.as_slice())?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

fn export_all_blocking(
    app: &AppHandle,
    data: NotesData,
    words: &str,
) -> Result<Option<String>, NotesCommandError> {
    let target = app
        .dialog()
        .file()
        .add_filter("ERX Secure Notes backup", &["erxnote"])
        .set_file_name("secure-notes-backup.erxnote")
        .blocking_save_file();
    let Some(target) = target else {
        return Ok(None);
    };
    let path = ensure_extension(target.into_path().map_err(|_| NotesError::Io)?, "erxnote");
    if path.as_os_str().is_empty() {
        return Ok(None);
    }
    let settings = production_settings()?;
    let crypto = ExportCrypto {
        words,
        settings: &settings,
    };
    let bytes = render_all_export(&data, &crypto)?;
    write_export_file(&path, bytes.as_slice())?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

fn unix_now() -> Result<i64, NotesError> {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| NotesError::Internal)?
        .as_secs();
    i64::try_from(seconds).map_err(|_| NotesError::Internal)
}

/// Picks a file and imports it, or keeps it waiting for the export words.
fn import_blocking(
    app: &AppHandle,
    shared: &NotesShared,
) -> Result<ImportResult, NotesCommandError> {
    // Fail before the dialog when the notes are locked.
    with_session(shared, |session| {
        if session.status().unlocked {
            Ok(())
        } else {
            Err(NotesError::NotUnlocked)
        }
    })?;
    let target = app
        .dialog()
        .file()
        .add_filter("ERX Secure Notes or text", &["erxnote", "txt", "md"])
        .add_filter("All files", &["*"])
        .blocking_pick_file();
    let Some(target) = target else {
        return Ok(ImportResult::Cancelled);
    };
    let path = target.into_path().map_err(|_| NotesError::Io)?;
    let limit = u64::try_from(MAX_FILE_BYTES.max(MAX_NOTE_BODY_BYTES)).unwrap_or(u64::MAX);
    let bytes = read_file_limited(&path, limit)?;
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("")
        .to_string();
    match prepare_import(
        bytes,
        &stem,
        unix_now()?,
        MAX_FILE_BYTES,
        MAX_NOTE_BODY_BYTES,
    )? {
        ImportPrep::Ready { notes, legacy } => {
            let count = with_session(shared, |session| session.import_notes(&notes))?;
            Ok(ImportResult::Imported { count, legacy })
        }
        ImportPrep::NeedsPassphrase(bytes) => {
            let token = with_session(shared, |session| session.stage_import(bytes))?;
            Ok(ImportResult::NeedsPassphrase { token })
        }
    }
}

/// Saves one note as `txt`, `md` or an encrypted `erxnote` file. Returns the
/// written path, or `None` when the dialog was cancelled.
///
/// `txt` and `md` are plain and take no passphrase arguments. `erxnote`
/// needs `passphrase_mode`: "new" (the confirmed and retyped export words of
/// the export-words session) or "current" (the current notebook words, typed
/// again in `current_words` and verified against the notebook file). The
/// export-words session is wiped in every case.
#[tauri::command]
pub async fn notes_export_note(
    window: tauri::Window,
    app: AppHandle,
    state: State<'_, NotesState>,
    id: String,
    format: String,
    passphrase_mode: Option<String>,
    current_words: Option<String>,
) -> Result<Option<String>, NotesCommandError> {
    check_window(&window)?;
    if !matches!(format.as_str(), "txt" | "md" | "erxnote") {
        return Err(NotesError::DataInvalid.into());
    }
    let encrypted = format == "erxnote";
    let _cleanup = encrypted.then(|| cleanup(&window, Scope::Export));
    let current_words = current_words.map(Zeroizing::new);
    let (note, words) = with_session(&state.shared, |session| {
        if !encrypted {
            session.clear_export_words();
            clear_flow(&window, Scope::Export);
            if passphrase_mode.is_some() || current_words.is_some() {
                return Err(NotesError::DataInvalid);
            }
            return Ok((session.get_note(&id)?, None));
        }
        let words = session.resolve_export_words(
            passphrase_mode.as_deref(),
            current_words.as_ref().map(|typed| typed.as_str()),
        )?;
        Ok((session.get_note(&id)?, Some(words)))
    })?;
    drop(current_words);
    tauri::async_runtime::spawn_blocking(move || {
        export_note_blocking(&app, note, &format, words.as_ref().map(|w| w.as_str()))
    })
    .await
    .map_err(|_| NotesCommandError::internal())?
}

/// Saves every note as one encrypted `erxnote` backup. Returns the written
/// path, or `None` when the dialog was cancelled. `passphrase_mode` and
/// `current_words` work exactly as in `notes_export_note` and are required.
#[tauri::command]
pub async fn notes_export_all(
    window: tauri::Window,
    app: AppHandle,
    state: State<'_, NotesState>,
    passphrase_mode: Option<String>,
    current_words: Option<String>,
) -> Result<Option<String>, NotesCommandError> {
    check_window(&window)?;
    let _cleanup = cleanup(&window, Scope::Export);
    let current_words = current_words.map(Zeroizing::new);
    let (data, words) = with_session(&state.shared, |session| {
        let words = session.resolve_export_words(
            passphrase_mode.as_deref(),
            current_words.as_ref().map(|typed| typed.as_str()),
        )?;
        Ok((session.export_data()?, words))
    })?;
    drop(current_words);
    tauri::async_runtime::spawn_blocking(move || export_all_blocking(&app, data, words.as_str()))
        .await
        .map_err(|_| NotesCommandError::internal())?
}

/// Step 1 of an import. Plain text and old v0.5.0 backups are added at once.
/// Any other `erxnote` file is kept in Rust and `needs_passphrase` with a
/// token is returned; the user then types the export words
/// (`notes_import_with_passphrase`). Returns `cancelled` when the dialog was
/// cancelled. Notes are only added, never replaced.
#[tauri::command]
pub async fn notes_import(
    window: tauri::Window,
    app: AppHandle,
    state: State<'_, NotesState>,
) -> Result<ImportResult, NotesCommandError> {
    check_window(&window)?;
    let shared = Arc::clone(&state.shared);
    tauri::async_runtime::spawn_blocking(move || import_blocking(&app, &shared))
        .await
        .map_err(|_| NotesCommandError::internal())?
}

/// Step 2 of an import: opens the waiting file with the typed export words.
/// Wrong words give `wrong_import_passphrase` and the file keeps waiting, so
/// the user can try again; the error never says whether the file is damaged.
/// Words that are not a valid word list give a `words` error and the file
/// keeps waiting. Any other error forgets the file.
#[tauri::command]
pub async fn notes_import_with_passphrase(
    window: tauri::Window,
    state: State<'_, NotesState>,
    token: String,
    typed: String,
) -> Result<ImportResult, NotesCommandError> {
    check_window(&window)?;
    let _cleanup = cleanup(&window, Scope::Import);
    let typed = Zeroizing::new(typed);
    let normalized = normalize_passphrase(typed.as_str());
    drop(typed);
    let bytes = with_session(&state.shared, |session| session.pending_import(&token))?;
    validate_typed_words_with(normalized.as_str(), NOTES_WORD_LIMITS)
        .map_err(|error| NotesError::Words(error.to_string()))?;
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        open_export_typed(bytes.as_slice(), normalized.as_str())
    })
    .await
    .map_err(|_| NotesCommandError::internal())?;
    let (count, legacy) = with_session(&state.shared, |session| {
        session.finish_typed_import(&token, outcome)
    })?;
    Ok(ImportResult::Imported { count, legacy })
}

/// Forgets the file that waits for its export words.
#[tauri::command(async)]
pub fn notes_import_cancel(
    window: tauri::Window,
    state: State<'_, NotesState>,
) -> Result<(), NotesCommandError> {
    check_window(&window)?;
    with_session(&state.shared, |session| {
        session.cancel_import();
        clear_flow(&window, Scope::Import);
        Ok(())
    })?;
    Ok(())
}
