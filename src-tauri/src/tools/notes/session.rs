//! The Secure Notes session: the lock state, the words flows, the note
//! operations, autosave and the idle lock. No UI and no Tauri in this file.

use std::fmt;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use super::backup::{BackupView, Config};
use super::clock::{Clock, utc_parts};
use super::crypto::{CreateSettings, NotesKeys};
use super::error::NotesError;
use super::export::ImportOutcome;
use super::model::{
    LineStyle, MAX_AUTO_LOCK_MINUTES, MIN_AUTO_LOCK_MINUTES, Note, NotesData, PreviewMode,
    Settings, default_title, preview_line,
};
use super::search::search_titles;
use super::security::{self, Kind};
use super::store::{LoadSource, NotesStore, SaveReport};
use crate::tools::vault::passphrase::{
    NOTES_WORD_LIMITS, PassphraseError, PassphraseSession, normalize_passphrase, strength,
    validate_typed_words_with,
};

/// How long after the last edit an autosave happens.
pub const AUTOSAVE_DELAY: Duration = Duration::from_secs(2);
/// How long to wait before retrying a failed autosave.
pub const AUTOSAVE_RETRY: Duration = Duration::from_secs(5);
/// Longest note preview shown in the list.
pub const PREVIEW_MAX_CHARS: usize = 120;

/// Whether a notes file exists and whether it is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotesStatus {
    pub hello: bool,
    pub has_file: bool,
    pub unlocked: bool,
}

/// The words of a new passphrase for display, with their strength.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WordsView {
    pub words: Vec<String>,
    pub replacements_left: Vec<u8>,
    pub entropy_bits: f64,
    pub weak: bool,
}

/// One replaced word for display.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshView {
    pub word: String,
    pub replacements_left: u8,
}

/// How an unlock ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnlockOutcome {
    pub used_backup: bool,
}

/// One row of the note list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteListItem {
    pub id: String,
    pub title: String,
    pub preview: Option<String>,
    pub pinned: bool,
    pub created: i64,
    pub modified: i64,
}

/// One note with its text. The manual `Debug` and `Drop` keep the text out
/// of logs and wipe it when it is no longer needed.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteView {
    pub id: String,
    pub title: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<LineStyle>,
    pub created: i64,
    pub modified: i64,
}

impl fmt::Debug for NoteView {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "NoteView {{ id: {}, .. }}", self.id)
    }
}

impl Drop for NoteView {
    fn drop(&mut self) {
        self.title.zeroize();
        self.body.zeroize();
    }
}

/// The settings shown to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    pub preview: PreviewMode,
    pub auto_lock_minutes: u32,
}

/// What locking did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LockReport {
    pub was_unlocked: bool,
    pub final_save_failed: bool,
}

/// What one timer tick did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TickOutcome {
    pub autosaved: bool,
    pub autosave_failed: bool,
    pub locked: Option<LockReport>,
}

/// How the open notes compare with the file on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SaveState {
    Saved,
    Pending,
    Failed,
}

impl TickOutcome {
    fn nothing() -> TickOutcome {
        TickOutcome {
            autosaved: false,
            autosave_failed: false,
            locked: None,
        }
    }
}

/// The open notes and their timers. Never printed.
struct Unlocked {
    backup_pending: bool,
    keys: NotesKeys,
    data: NotesData,
    main_is_good: bool,
    dirty: bool,
    save_failed: bool,
    last_activity: Instant,
    last_edit: Option<Instant>,
    last_failed_attempt: Option<Instant>,
}

/// An import file that waits for the export words. Only the encrypted bytes
/// are kept; they are useless without the words.
struct PendingImport {
    token: String,
    bytes: std::sync::Arc<Vec<u8>>,
}

/// The Secure Notes session. The manual `Debug` never shows the notes.
pub struct NotesSession {
    generation: u64,
    store: NotesStore,
    clock: Box<dyn Clock>,
    words: PassphraseSession,
    retyped: bool,
    export_words: PassphraseSession,
    export_retyped: bool,
    unlocked: Option<Unlocked>,
    pending_import: Option<PendingImport>,
}

impl fmt::Debug for NotesSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "NotesSession {{ unlocked: {}, .. }}",
            self.unlocked.is_some()
        )
    }
}

impl NotesSession {
    pub fn new(store: NotesStore, clock: Box<dyn Clock>) -> NotesSession {
        NotesSession {
            generation: 0,
            store,
            clock,
            words: PassphraseSession::new(NOTES_WORD_LIMITS),
            retyped: false,
            export_words: PassphraseSession::new(NOTES_WORD_LIMITS),
            export_retyped: false,
            unlocked: None,
            pending_import: None,
        }
    }

    pub fn status(&self) -> NotesStatus {
        NotesStatus {
            hello: self.uses_hello(),
            has_file: self.store.exists(),
            unlocked: self.unlocked.is_some(),
        }
    }

    pub fn uses_hello(&self) -> bool {
        self.unlocked
            .as_ref()
            .map_or_else(|| self.store.uses_hello(), |u| u.keys.hello_id().is_some())
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn security_activity(
        &self,
        action: security::Action,
    ) -> Result<security::View, NotesError> {
        let open = self.unlocked.as_ref().ok_or(NotesError::NotUnlocked)?;
        security::manage(self.store.dir(), &open.keys, action)
    }

    pub(super) fn hello_unavailable(&self, generation: u64) {
        if self.generation == generation && self.unlocked.is_none() {
            security::failed(self.store.dir(), &NotesError::HelloUnavailable);
        }
    }

    pub fn hello_file(&self, backup: bool) -> Result<Vec<u8>, NotesError> {
        self.store.hello_file(backup)
    }

    pub fn enable_hello(&mut self, keys: NotesKeys, create: bool) -> Result<(), NotesError> {
        if keys.hello_id().is_none() {
            return Err(NotesError::Internal);
        }
        if create {
            if self.store.exists() || self.unlocked.is_some() {
                return Err(NotesError::AlreadyExists);
            }
            let data = NotesData::new_empty();
            self.store.replace_local_copies(&keys, &data)?;
            let _ = security::remove(self.store.dir());
            self.install(keys, data, false);
        } else {
            let u = self.unlocked.as_mut().ok_or(NotesError::NotUnlocked)?;
            if u.keys.hello_id().is_some() {
                return Err(NotesError::AlreadyUnlocked);
            }
            if !u.main_is_good {
                self.store.save(&u.keys, &u.data, false)?;
                u.main_is_good = true;
            }
            self.store.replace_local_copies(&keys, &u.data)?;
            let _ = security::changes(self.store.dir(), &u.keys, &keys, &[Kind::HelloEnabled]);
            u.keys = keys;
            u.dirty = false;
            u.save_failed = false;
            self.generation += 1;
        }
        self.clear_words();
        self.clear_export_words();
        Ok(())
    }

    pub fn open_hello(
        &mut self,
        keys: NotesKeys,
        backup: bool,
    ) -> Result<UnlockOutcome, NotesError> {
        if self.unlocked.is_some() {
            return Err(NotesError::AlreadyUnlocked);
        }
        // After a successful prompt, only reuse the verified key for a backup
        // with the exact same authenticated header and wrapped shares.
        let read = |fallback| {
            let file = self.store.hello_file(fallback)?;
            NotesData::from_payload(&keys.open_body(&file)?)
        };
        let (data, used_backup) = match read(backup) {
            Ok(data) => (data, backup),
            Err(NotesError::DamagedFile) if !backup => (read(true)?, true),
            Err(error) => return Err(error),
        };
        self.install(keys, data, used_backup);
        Ok(UnlockOutcome { used_backup })
    }

    pub fn disable_hello(
        &mut self,
        verified: &NotesKeys,
        settings: &CreateSettings,
    ) -> Result<SaveReport, NotesError> {
        let u = self.unlocked.as_ref().ok_or(NotesError::NotUnlocked)?;
        if verified.hello_id().is_none() || !verified.same_protection(&u.keys) {
            return Err(NotesError::VerifyFailed);
        }
        if !self.retyped {
            return Err(NotesError::WordsNotRetyped);
        }
        let words = self
            .words
            .normalized_for_kdf()
            .map_err(|_| NotesError::WordsNotConfirmed)?;
        self.rotate(&words, settings, !u.main_is_good)
    }

    pub fn generate_words(&mut self, count: usize) -> Result<WordsView, NotesError> {
        if self.unlocked.is_none() && self.store.exists() {
            return Err(NotesError::NotUnlocked);
        }
        let words = self
            .words
            .generate(count)
            .map_err(|error| NotesError::Words(error.to_string()))?;
        self.retyped = false;
        let replacements_left = (0..words.len())
            .map(|slot| self.words.replacements_left(slot).unwrap_or(0))
            .collect();
        let figures = strength(words.len());
        Ok(WordsView {
            words,
            replacements_left,
            entropy_bits: figures.bits,
            weak: figures.is_weak,
        })
    }

    pub fn refresh_word(&mut self, slot: usize) -> Result<RefreshView, NotesError> {
        if self.unlocked.is_none() && self.store.exists() {
            return Err(NotesError::NotUnlocked);
        }
        let word = self
            .words
            .refresh(slot)
            .map_err(|error| NotesError::Words(error.to_string()))?;
        let replacements_left = self.words.replacements_left(slot).unwrap_or(0);
        Ok(RefreshView {
            word,
            replacements_left,
        })
    }

    pub fn confirm_words_saved(&mut self) -> Result<(), NotesError> {
        self.words
            .confirm_saved()
            .map_err(|error| NotesError::Words(error.to_string()))
    }

    pub fn retype_words(&mut self, typed: &str) -> Result<bool, NotesError> {
        match self.words.typed_matches(typed) {
            Ok(true) => {
                self.retyped = true;
                Ok(true)
            }
            Ok(false) => Ok(false),
            Err(PassphraseError::NotConfirmed) => Err(NotesError::WordsNotConfirmed),
            Err(error) => Err(NotesError::Words(error.to_string())),
        }
    }

    pub fn clear_words(&mut self) {
        self.words.clear();
        self.retyped = false;
    }

    /// The words as one text (single spaces) for copying. Fails when there are no words. The caller must wipe the text; the pieces are wiped here.
    pub fn words_text(&self) -> Result<Zeroizing<String>, NotesError> {
        let mut parts = self.words.display_words();
        if parts.is_empty() {
            return Err(PassphraseError::NoPassphrase)
                .map_err(|error| NotesError::Words(error.to_string()));
        }
        let joined = parts.join(" ");
        for part in parts.iter_mut() {
            part.zeroize();
        }
        Ok(Zeroizing::new(joined))
    }

    // ---- Export words: a separate session (never shares `self.words`). ----

    pub fn generate_export_words(&mut self, count: usize) -> Result<WordsView, NotesError> {
        if self.unlocked.is_none() {
            return Err(NotesError::NotUnlocked);
        }
        let words = self
            .export_words
            .generate(count)
            .map_err(|error| NotesError::Words(error.to_string()))?;
        self.export_retyped = false;
        let replacements_left = (0..words.len())
            .map(|slot| self.export_words.replacements_left(slot).unwrap_or(0))
            .collect();
        let figures = strength(words.len());
        Ok(WordsView {
            words,
            replacements_left,
            entropy_bits: figures.bits,
            weak: figures.is_weak,
        })
    }

    pub fn refresh_export_word(&mut self, slot: usize) -> Result<RefreshView, NotesError> {
        if self.unlocked.is_none() {
            return Err(NotesError::NotUnlocked);
        }
        let word = self
            .export_words
            .refresh(slot)
            .map_err(|error| NotesError::Words(error.to_string()))?;
        let replacements_left = self.export_words.replacements_left(slot).unwrap_or(0);
        Ok(RefreshView {
            word,
            replacements_left,
        })
    }

    pub fn confirm_export_words_saved(&mut self) -> Result<(), NotesError> {
        self.export_words
            .confirm_saved()
            .map_err(|error| NotesError::Words(error.to_string()))
    }

    pub fn retype_export_words(&mut self, typed: &str) -> Result<bool, NotesError> {
        match self.export_words.typed_matches(typed) {
            Ok(true) => {
                self.export_retyped = true;
                Ok(true)
            }
            Ok(false) => Ok(false),
            Err(PassphraseError::NotConfirmed) => Err(NotesError::WordsNotConfirmed),
            Err(error) => Err(NotesError::Words(error.to_string())),
        }
    }

    pub fn clear_export_words(&mut self) {
        self.export_words.clear();
        self.export_retyped = false;
    }

    /// The export words as one text (single spaces) for copying. The caller must wipe the text; the pieces are wiped here.
    pub fn export_words_for_copy(&self) -> Result<Zeroizing<String>, NotesError> {
        let mut parts = self.export_words.display_words();
        if parts.is_empty() {
            return Err(NotesError::Words(PassphraseError::NoPassphrase.to_string()));
        }
        let joined = parts.join(" ");
        for part in parts.iter_mut() {
            part.zeroize();
        }
        Ok(Zeroizing::new(joined))
    }

    /// The normalized export words for the key derivation. Refused until the
    /// words were confirmed saved AND retyped correctly.
    pub fn export_words_for_kdf(&self) -> Result<Zeroizing<String>, NotesError> {
        let words = match self.export_words.normalized_for_kdf() {
            Ok(words) => words,
            Err(PassphraseError::NotConfirmed) => return Err(NotesError::WordsNotConfirmed),
            Err(error) => return Err(NotesError::Words(error.to_string())),
        };
        if !self.export_retyped {
            return Err(NotesError::WordsNotRetyped);
        }
        Ok(words)
    }

    /// Checks the typed current notebook words against the notebook file and
    /// returns them normalized. Does not change the session. The loaded notes
    /// are dropped at once: they are only the proof that the words are right.
    pub fn verify_current_words(&self, typed: &str) -> Result<Zeroizing<String>, NotesError> {
        if self.unlocked.is_none() {
            return Err(NotesError::NotUnlocked);
        }
        if self.uses_hello() {
            return Err(NotesError::HelloUnavailable);
        }
        let current = normalize_passphrase(typed);
        validate_typed_words_with(current.as_str(), NOTES_WORD_LIMITS)
            .map_err(|error| NotesError::Words(error.to_string()))?;
        drop(self.store.load(current.as_str())?);
        Ok(current)
    }

    /// Takes the confirmed and retyped export words for ONE export and wipes
    /// the export-words session in every case (success or error).
    pub fn take_export_words(&mut self) -> Result<Zeroizing<String>, NotesError> {
        let result = if self.unlocked.is_none() {
            Err(NotesError::NotUnlocked)
        } else {
            self.export_words_for_kdf()
        };
        self.clear_export_words();
        result
    }

    /// Picks the passphrase for ONE encrypted export and wipes the export-words
    /// session in every case, success or error. `mode` is "new" (the confirmed
    /// and retyped export words; `current_typed` must be None) or "current"
    /// (the typed current notebook words, verified against the notebook file;
    /// `current_typed` is required). Anything else is `DataInvalid`.
    pub fn resolve_export_words(
        &mut self,
        mode: Option<&str>,
        current_typed: Option<&str>,
    ) -> Result<Zeroizing<String>, NotesError> {
        match (mode, current_typed) {
            (Some("backup"), None) => {
                self.clear_export_words();
                let open = self.unlocked.as_ref().ok_or(NotesError::NotUnlocked)?;
                if open.keys.hello_id().is_none() {
                    return Err(NotesError::DataInvalid);
                }
                let config = open.data.backup.as_ref().ok_or(NotesError::DataInvalid)?;
                Ok(Zeroizing::new(config.words.clone()))
            }
            (Some("new"), None) => self.take_export_words(),
            (Some("current"), Some(typed)) => {
                let result = self.verify_current_words(typed);
                self.clear_export_words();
                result
            }
            _ => {
                self.clear_export_words();
                Err(NotesError::DataInvalid)
            }
        }
    }

    pub fn finish_create(&mut self, settings: &CreateSettings) -> Result<(), NotesError> {
        if self.unlocked.is_some() {
            return Err(NotesError::AlreadyUnlocked);
        }
        if self.store.exists() {
            return Err(NotesError::AlreadyExists);
        }
        let normalized = match self.words.normalized_for_kdf() {
            Ok(words) => words,
            Err(PassphraseError::NotConfirmed) => return Err(NotesError::WordsNotConfirmed),
            Err(error) => return Err(NotesError::Words(error.to_string())),
        };
        if !self.retyped {
            return Err(NotesError::WordsNotRetyped);
        }
        let data = NotesData::new_empty();
        let keys = self.store.create_new(&normalized, settings, &data)?;
        let _ = security::remove(self.store.dir());
        self.install(keys, data, false);
        self.clear_words();
        Ok(())
    }

    fn install(&mut self, keys: NotesKeys, data: NotesData, backup: bool) {
        self.generation += 1;
        let now = self.clock.now();
        self.unlocked = Some(Unlocked {
            backup_pending: data.backup.as_ref().is_some_and(|c| c.enabled),
            keys,
            data,
            main_is_good: !backup,
            dirty: false,
            save_failed: false,
            last_activity: now,
            last_edit: None,
            last_failed_attempt: None,
        });
    }

    pub fn unlock(&mut self, typed: &str) -> Result<UnlockOutcome, NotesError> {
        if self.unlocked.is_some() {
            return Err(NotesError::AlreadyUnlocked);
        }
        if !self.store.exists() {
            return Err(NotesError::NoNotesFile);
        }
        let normalized = normalize_passphrase(typed);
        validate_typed_words_with(normalized.as_str(), NOTES_WORD_LIMITS)
            .map_err(|error| NotesError::Words(error.to_string()))
            .inspect_err(|error| {
                if !normalized.is_empty() {
                    security::failed(self.store.dir(), error);
                }
            })?;
        let loaded = self.store.load(normalized.as_str()).inspect_err(|error| {
            security::failed(self.store.dir(), error);
        })?;
        let used_backup = loaded.source == LoadSource::Backup;
        self.install(loaded.keys, loaded.data, used_backup);
        Ok(UnlockOutcome { used_backup })
    }

    pub fn lock(&mut self) -> LockReport {
        self.generation += 1;
        self.pending_import = None;
        self.export_words.clear();
        self.export_retyped = false;
        self.words.clear();
        self.retyped = false;
        let Some(unlocked) = self.unlocked.take() else {
            return LockReport {
                was_unlocked: false,
                final_save_failed: false,
            };
        };
        let mut final_save_failed = false;
        if unlocked.dirty
            && self
                .store
                .save(&unlocked.keys, &unlocked.data, unlocked.main_is_good)
                .is_err()
        {
            final_save_failed = true;
        }
        drop(unlocked);
        LockReport {
            was_unlocked: true,
            final_save_failed,
        }
    }

    pub fn activity(&mut self) {
        let now = self.clock.now();
        if let Some(unlocked) = self.unlocked.as_mut() {
            unlocked.last_activity = now;
        }
    }

    pub fn tick(&mut self) -> TickOutcome {
        let Some(unlocked) = self.unlocked.as_ref() else {
            return TickOutcome::nothing();
        };
        let now = self.clock.now();
        let idle_limit =
            Duration::from_secs(u64::from(unlocked.data.settings.auto_lock_minutes) * 60);
        let idle = now.duration_since(unlocked.last_activity) >= idle_limit;
        if idle {
            let report = self.lock();
            return TickOutcome {
                autosaved: false,
                autosave_failed: false,
                locked: Some(report),
            };
        }
        let last_edit = unlocked.last_edit.unwrap_or(unlocked.last_activity);
        let autosave_due = unlocked.dirty
            && now.duration_since(last_edit) >= AUTOSAVE_DELAY
            && unlocked
                .last_failed_attempt
                .is_none_or(|failed| now.duration_since(failed) >= AUTOSAVE_RETRY);
        if !autosave_due {
            return TickOutcome::nothing();
        }
        match self.save_open(now) {
            Ok(_) => TickOutcome {
                autosaved: true,
                autosave_failed: false,
                locked: None,
            },
            Err(_) => TickOutcome {
                autosaved: false,
                autosave_failed: true,
                locked: None,
            },
        }
    }

    pub fn backup_view(&self) -> Result<BackupView, NotesError> {
        let open = self.unlocked.as_ref().ok_or(NotesError::NotUnlocked)?;
        Ok(Config::view(open.data.backup.as_ref()))
    }

    pub(crate) fn take_backup(&mut self) -> Result<Option<(Config, NotesData)>, NotesError> {
        let open = self.unlocked.as_mut().ok_or(NotesError::NotUnlocked)?;
        if !std::mem::take(&mut open.backup_pending) {
            return Ok(None);
        }
        let Some(config) = open.data.backup.as_ref().filter(|c| c.enabled) else {
            return Ok(None);
        };
        let mut policy = config.clone();
        // A recovered, possibly older notebook must never prune newer copies.
        if !open.main_is_good {
            policy.keep = None;
        }
        Ok(Some((policy, self.export_data()?)))
    }

    pub fn configure_backup(
        &mut self,
        action: super::backup::Action,
        folder: Option<std::path::PathBuf>,
    ) -> Result<BackupView, NotesError> {
        use super::backup::Action::*;
        let open = self.unlocked.as_ref().ok_or(NotesError::NotUnlocked)?;
        let mut next = open.data.backup.clone();
        let mut changes = Vec::new();
        match action {
            Setup { keep } => {
                let words = self.take_export_words()?;
                if let Some(config) = next.as_mut() {
                    changes.push(Kind::BackupReplaced);
                    config.words.zeroize();
                    config.words = words.to_string();
                    config.keep = keep;
                } else {
                    changes.extend([Kind::BackupCreated, Kind::BackupsEnabled]);
                    next = Some(Config::new(
                        folder.ok_or(NotesError::BackupFolder)?,
                        keep,
                        words,
                    )?);
                }
            }
            Update { enabled, keep } => {
                let config = next.as_mut().ok_or(NotesError::DataInvalid)?;
                if config.enabled != enabled {
                    changes.push(if enabled {
                        Kind::BackupsEnabled
                    } else {
                        Kind::BackupsDisabled
                    });
                }
                config.enabled = enabled;
                config.keep = keep;
            }
            Folder => {
                next.as_mut().ok_or(NotesError::DataInvalid)?.folder =
                    folder.ok_or(NotesError::BackupFolder)?
            }
            Forget => {
                if let Some(config) = next.take() {
                    if config.enabled {
                        changes.push(Kind::BackupsDisabled)
                    }
                    changes.push(Kind::BackupRemoved);
                }
            }
            _ => return Err(NotesError::DataInvalid),
        }
        if next.as_ref().is_some_and(|c| c.keep == Some(0)) {
            return Err(NotesError::DataInvalid);
        }
        let open = self.unlocked.as_mut().ok_or(NotesError::NotUnlocked)?;
        if !open.main_is_good {
            self.store.save(&open.keys, &open.data, false)?;
            open.main_is_good = true;
        }
        let old = std::mem::replace(&mut open.data.backup, next);
        if let Err(error) = self.store.replace_local_copies(&open.keys, &open.data) {
            open.data.backup = old;
            return Err(error);
        }
        open.dirty = false;
        open.save_failed = false;
        open.last_activity = self.clock.now();
        let _ = security::changes(self.store.dir(), &open.keys, &open.keys, &changes);
        self.backup_view()
    }

    pub fn save_state(&self) -> SaveState {
        match self.unlocked.as_ref() {
            Some(unlocked) if unlocked.dirty => {
                if unlocked.save_failed {
                    SaveState::Failed
                } else {
                    SaveState::Pending
                }
            }
            _ => SaveState::Saved,
        }
    }

    pub fn save_now(&mut self) -> Result<SaveReport, NotesError> {
        let dirty = self.unlocked.as_ref().ok_or(NotesError::NotUnlocked)?.dirty;
        if !dirty {
            return Ok(SaveReport {
                old_backup_gone: true,
            });
        }
        let now = self.clock.now();
        self.save_open(now)
    }

    pub fn settings(&mut self) -> Result<SettingsView, NotesError> {
        let now = self.clock.now();
        let unlocked = self.unlocked.as_mut().ok_or(NotesError::NotUnlocked)?;
        unlocked.last_activity = now;
        Ok(SettingsView {
            preview: unlocked.data.settings.preview,
            auto_lock_minutes: unlocked.data.settings.auto_lock_minutes,
        })
    }

    pub fn set_settings(
        &mut self,
        preview: PreviewMode,
        auto_lock_minutes: u32,
    ) -> Result<(), NotesError> {
        let now = self.clock.now();
        let unlocked = self.unlocked.as_mut().ok_or(NotesError::NotUnlocked)?;
        if !(MIN_AUTO_LOCK_MINUTES..=MAX_AUTO_LOCK_MINUTES).contains(&auto_lock_minutes) {
            return Err(NotesError::DataInvalid);
        }
        unlocked.data.settings = Settings {
            preview,
            auto_lock_minutes,
        };
        unlocked.dirty = true;
        unlocked.save_failed = false;
        unlocked.last_edit = Some(now);
        unlocked.last_activity = now;
        Ok(())
    }

    pub fn list(&mut self, query: &str) -> Result<Vec<NoteListItem>, NotesError> {
        let now = self.clock.now();
        let unlocked = self.unlocked.as_mut().ok_or(NotesError::NotUnlocked)?;
        unlocked.last_activity = now;
        let show_preview = unlocked.data.settings.preview == PreviewMode::FirstLine;
        let mut indices = search_titles(&unlocked.data.notes, query);
        indices.sort_by(|&left, &right| {
            let left = &unlocked.data.notes[left];
            let right = &unlocked.data.notes[right];
            // Stable sorting preserves the user-defined order of pinned rows.
            if left.pinned || right.pinned {
                return right.pinned.cmp(&left.pinned);
            }
            right
                .modified
                .cmp(&left.modified)
                .then_with(|| right.created.cmp(&left.created))
        });
        Ok(indices
            .into_iter()
            .map(|index| {
                let note = &unlocked.data.notes[index];
                NoteListItem {
                    id: note.id.clone(),
                    title: note.title.clone(),
                    pinned: note.pinned,
                    preview: show_preview.then(|| preview_line(&note.body, PREVIEW_MAX_CHARS)),
                    created: note.created,
                    modified: note.modified,
                }
            })
            .collect())
    }

    pub fn get_note(&mut self, id: &str) -> Result<NoteView, NotesError> {
        let now = self.clock.now();
        let unlocked = self.unlocked.as_mut().ok_or(NotesError::NotUnlocked)?;
        unlocked.last_activity = now;
        let index = unlocked
            .data
            .find_index(id)
            .ok_or(NotesError::NoteNotFound)?;
        let note = &unlocked.data.notes[index];
        Ok(NoteView {
            id: note.id.clone(),
            title: note.title.clone(),
            body: note.body.clone(),
            styles: note.styles.clone(),
            created: note.created,
            modified: note.modified,
        })
    }

    /// A copy of the open notes for a full export. Fails when locked.
    pub fn export_data(&self) -> Result<NotesData, NotesError> {
        let unlocked = self.unlocked.as_ref().ok_or(NotesError::NotUnlocked)?;
        let mut data = unlocked.data.clone();
        data.backup = None;
        Ok(data)
    }

    /// Appends notes to the open notes, giving colliding ids a new value.
    /// Returns how many notes were added.
    pub fn import_notes(&mut self, imported: &[Note]) -> Result<usize, NotesError> {
        let now = self.clock.now();
        let unlocked = self.unlocked.as_mut().ok_or(NotesError::NotUnlocked)?;
        let count = super::export::append_notes(&mut unlocked.data, imported.to_vec())?;
        if count > 0 {
            unlocked.dirty = true;
            unlocked.save_failed = false;
            unlocked.last_edit = Some(now);
            unlocked.last_activity = now;
        }
        Ok(count)
    }

    /// Keeps the bytes of an encrypted import file until the user types the
    /// words. Replaces any earlier waiting file. Returns a random token.
    pub fn stage_import(&mut self, bytes: Vec<u8>) -> Result<String, NotesError> {
        if self.unlocked.is_none() {
            return Err(NotesError::NotUnlocked);
        }
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).map_err(|_| NotesError::RandomUnavailable)?;
        let token: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        self.pending_import = Some(PendingImport {
            token: token.clone(),
            bytes: std::sync::Arc::new(bytes),
        });
        Ok(token)
    }

    /// The waiting file for this token (shared, not copied).
    pub fn pending_import(&self, token: &str) -> Result<std::sync::Arc<Vec<u8>>, NotesError> {
        if self.unlocked.is_none() {
            return Err(NotesError::NotUnlocked);
        }
        match &self.pending_import {
            Some(pending) if pending.token == token => Ok(std::sync::Arc::clone(&pending.bytes)),
            _ => Err(NotesError::NoPendingImport),
        }
    }

    /// Forgets the waiting file (cancel).
    pub fn cancel_import(&mut self) {
        self.pending_import = None;
    }

    /// Appends opened notes and forgets the waiting file in EVERY case
    /// (success or failure): the file was opened, so it is no longer waiting.
    pub fn finish_import(&mut self, token: &str, notes: &[Note]) -> Result<usize, NotesError> {
        self.pending_import(token)?;
        let result = self.import_notes(notes);
        self.pending_import = None;
        result
    }

    /// Turns the result of opening the waiting file with typed words into an
    /// import. Returns (notes added, legacy).
    /// - the token must still match, else `NoPendingImport` (`NotUnlocked` if locked);
    /// - wrong words: `WrongImportPassphrase`, the file KEEPS waiting so the
    ///   user can retry; the message never says whether the file is damaged;
    /// - any other error: the file is forgotten and the error is returned.
    pub fn finish_typed_import(
        &mut self,
        token: &str,
        outcome: Result<ImportOutcome, NotesError>,
    ) -> Result<(usize, bool), NotesError> {
        self.pending_import(token)?;
        match outcome {
            Ok(ImportOutcome::Opened(notes)) => self
                .finish_import(token, &notes)
                .map(|count| (count, false)),
            Ok(ImportOutcome::LegacyOpened(notes)) => {
                self.finish_import(token, &notes).map(|count| (count, true))
            }
            Ok(ImportOutcome::WrongPassphrase) | Ok(ImportOutcome::NeedsPassphrase) => {
                Err(NotesError::WrongImportPassphrase)
            }
            Err(error) => {
                self.pending_import = None;
                Err(error)
            }
        }
    }

    pub fn create_note(&mut self, title: &str, body: &str) -> Result<NoteView, NotesError> {
        let now = self.clock.now();
        let created = self.clock.unix();
        let title = self.effective_title(title, created);
        let unlocked = self.unlocked.as_mut().ok_or(NotesError::NotUnlocked)?;
        let index = unlocked.data.add_note(&title, body, created)?;
        unlocked.dirty = true;
        unlocked.save_failed = false;
        unlocked.last_edit = Some(now);
        unlocked.last_activity = now;
        let note = &unlocked.data.notes[index];
        Ok(NoteView {
            id: note.id.clone(),
            title: note.title.clone(),
            body: note.body.clone(),
            styles: note.styles.clone(),
            created: note.created,
            modified: note.modified,
        })
    }

    pub fn update_note(
        &mut self,
        id: &str,
        title: &str,
        body: &str,
        styles: Vec<LineStyle>,
    ) -> Result<(), NotesError> {
        let now = self.clock.now();
        let modified = self.clock.unix();
        let created = {
            let unlocked = self.unlocked.as_ref().ok_or(NotesError::NotUnlocked)?;
            unlocked
                .data
                .notes
                .iter()
                .find(|note| note.id == id)
                .map(|note| note.created)
                .ok_or(NotesError::NoteNotFound)?
        };
        let title = self.effective_title(title, created);
        let unlocked = self.unlocked.as_mut().ok_or(NotesError::NotUnlocked)?;
        unlocked
            .data
            .update_note(id, &title, body, modified, styles)?;
        unlocked.dirty = true;
        unlocked.save_failed = false;
        unlocked.last_edit = Some(now);
        unlocked.last_activity = now;
        Ok(())
    }

    /// Store pin order in the encrypted notes array. An anchor identifies
    /// a position even when the list is filtered by a search.
    pub fn set_pin(
        &mut self,
        id: &str,
        pinned: bool,
        anchor: Option<&str>,
        after: bool,
    ) -> Result<(), NotesError> {
        let now = self.clock.now();
        let unlocked = self.unlocked.as_mut().ok_or(NotesError::NotUnlocked)?;
        let data = &mut unlocked.data;
        let from = data.find_index(id).ok_or(NotesError::NoteNotFound)?;
        let destination = if let Some(other) = anchor {
            let to = data.find_index(other).ok_or(NotesError::NoteNotFound)?;
            if !pinned || !data.notes[from].pinned || !data.notes[to].pinned || from == to {
                return Err(NotesError::DataInvalid);
            }
            to + usize::from(after) - usize::from(from < to)
        } else if data.notes[from].pinned == pinned {
            return Ok(());
        } else if pinned {
            0
        } else {
            from
        };

        if pinned && !data.notes[from].pinned {
            let old_version = data.version;
            data.version = data.version.max(2);
            data.notes[from].pinned = true;
            if let Err(error) = super::export::check_payload_size(data) {
                data.notes[from].pinned = false;
                data.version = old_version;
                return Err(error);
            }
        }
        let mut note = data.notes.remove(from);
        note.pinned = pinned;
        data.notes.insert(destination, note);
        unlocked.dirty = true;
        unlocked.save_failed = false;
        unlocked.last_edit = Some(now);
        unlocked.last_activity = now;
        Ok(())
    }

    pub fn delete_note(&mut self, id: &str) -> Result<(), NotesError> {
        let now = self.clock.now();
        let unlocked = self.unlocked.as_mut().ok_or(NotesError::NotUnlocked)?;
        unlocked.data.delete_note(id)?;
        unlocked.dirty = true;
        unlocked.save_failed = false;
        unlocked.last_edit = Some(now);
        unlocked.last_activity = now;
        Ok(())
    }

    pub fn change_passphrase(
        &mut self,
        current_typed: &str,
        settings: &CreateSettings,
    ) -> Result<SaveReport, NotesError> {
        if self.unlocked.is_none() {
            return Err(NotesError::NotUnlocked);
        }
        let new_words = match self.words.normalized_for_kdf() {
            Ok(words) => words,
            Err(PassphraseError::NotConfirmed) => return Err(NotesError::WordsNotConfirmed),
            Err(error) => return Err(NotesError::Words(error.to_string())),
        };
        if !self.retyped {
            return Err(NotesError::WordsNotRetyped);
        }

        if self.uses_hello() {
            return Err(NotesError::HelloUnavailable);
        }
        let current = normalize_passphrase(current_typed);
        validate_typed_words_with(current.as_str(), NOTES_WORD_LIMITS)
            .map_err(|error| NotesError::Words(error.to_string()))?;
        let loaded = self.store.load(current.as_str())?;
        let used_backup = loaded.source == LoadSource::Backup;
        drop(loaded);

        self.rotate(&new_words, settings, used_backup)
    }

    fn rotate(
        &mut self,
        new_words: &str,
        settings: &CreateSettings,
        used_backup: bool,
    ) -> Result<SaveReport, NotesError> {
        // Restore a usable main file before rotation retires the old backup.
        if used_backup {
            let unlocked = self.unlocked.as_mut().ok_or(NotesError::NotUnlocked)?;
            self.store.save(&unlocked.keys, &unlocked.data, false)?;
            unlocked.main_is_good = true;
        }

        let (keys, report) = {
            let unlocked = self.unlocked.as_ref().ok_or(NotesError::NotUnlocked)?;
            self.store
                .change_passphrase(new_words, settings, &unlocked.data)?
        };
        let unlocked = self.unlocked.as_mut().ok_or(NotesError::NotUnlocked)?;
        self.generation += 1;
        let event = if unlocked.keys.hello_id().is_some() {
            Kind::HelloDisabled
        } else {
            Kind::PassphraseChanged
        };
        let _ = security::changes(self.store.dir(), &unlocked.keys, &keys, &[event]);
        unlocked.keys = keys;
        unlocked.main_is_good = true;
        unlocked.dirty = false;
        unlocked.save_failed = false;
        unlocked.last_failed_attempt = None;
        self.words.clear();
        self.retyped = false;
        Ok(report)
    }

    /// Saves the open notes and updates the save timers.
    fn save_open(&mut self, now: Instant) -> Result<SaveReport, NotesError> {
        let unlocked = self.unlocked.as_ref().ok_or(NotesError::NotUnlocked)?;
        let saved = self
            .store
            .save(&unlocked.keys, &unlocked.data, unlocked.main_is_good);
        let unlocked = self.unlocked.as_mut().ok_or(NotesError::NotUnlocked)?;
        match saved {
            Ok(report) => {
                unlocked.dirty = false;
                unlocked.main_is_good = true;
                unlocked.save_failed = false;
                unlocked.last_failed_attempt = None;
                Ok(report)
            }
            Err(error) => {
                unlocked.save_failed = true;
                unlocked.last_failed_attempt = Some(now);
                Err(error)
            }
        }
    }

    fn effective_title(&self, title: &str, created: i64) -> String {
        if !title.trim().is_empty() {
            return title.to_string();
        }
        let parts = match self.clock.local_parts(created) {
            Some(parts) => parts,
            None => utc_parts(created),
        };
        default_title(parts.year, parts.month, parts.day, parts.hour, parts.minute)
    }
}
