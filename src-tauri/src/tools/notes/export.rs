//! Export and import of notes: plain text for one note, the encrypted
//! `ERXNOTES` container for backups, and the shapes that restore accepts.
//! No UI and no Tauri in this file.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::crypto::{CreateSettings, create_export, open};
use super::error::NotesError;
use super::format::{FLAG_USER_PASSPHRASE, HEADER_LEN, Header, MAGIC, MAX_PAYLOAD_BYTES};
use super::model::{
    ID_LEN, LineKind, MAX_NOTE_BODY_BYTES, MAX_NOTES, MAX_TITLE_BYTES, NOTE_FORMAT_TEXT, Note,
    NotesData, new_note_id,
};
use super::session::NoteView;
use crate::tools::vault::passphrase::normalize_passphrase;

/// The fixed passphrase that v0.5.0 used for every `.erxnote` export.
/// ONLY for opening files exported by v0.5.0. It must never be used to
/// write a new export: such files are effectively unprotected.
pub const LEGACY_EXPORT_PASSPHRASE: &str = "erx-notes-export-default";

/// The payload of a single-note encrypted export.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SingleNoteExport {
    note: NoteView,
}

/// The same shape, borrowing the note while it is serialized.
#[derive(Serialize)]
struct SingleNoteExportRef<'a> {
    note: &'a NoteView,
}

/// One note as plain text: `txt` has the title on its own line, `md` a
/// level-one heading.
pub fn note_to_plain(note: &NoteView, format: &str) -> Result<String, NotesError> {
    let mut result = match format {
        "txt" => format!("{}\n\n", note.title),
        "md" => format!("# {}\n\n", note.title),
        _ => return Err(NotesError::DataInvalid),
    };
    let mut styles = note.styles.iter().peekable();
    let mut number = 0;
    for (index, text) in note.body.split('\n').enumerate() {
        if index > 0 {
            result.push('\n');
        }
        let kind = styles
            .next_if(|style| style.line == index)
            .map_or(LineKind::Plain, |style| style.kind);
        if kind != LineKind::Number {
            number = 0;
        }
        match kind {
            LineKind::Check => result.push_str("- [ ] "),
            LineKind::Done => result.push_str("- [x] "),
            LineKind::Number => {
                number += 1;
                result.push_str(&format!("{number}. "));
            }
            LineKind::Bullet => result.push_str("- "),
            LineKind::Plain | LineKind::Heading => {}
        }
        result.push_str(text);
    }
    Ok(result)
}

/// The whole payload of a full backup, including settings.
pub fn export_payload_all(data: &NotesData) -> Result<Zeroizing<Vec<u8>>, NotesError> {
    data.to_payload()
}

/// The tagged payload of a single-note export.
pub fn export_payload_single(note: &NoteView) -> Result<Zeroizing<Vec<u8>>, NotesError> {
    let bytes =
        serde_json::to_vec(&SingleNoteExportRef { note }).map_err(|_| NotesError::DataInvalid)?;
    if bytes.len() > MAX_PAYLOAD_BYTES {
        return Err(NotesError::NotesTooLarge);
    }
    Ok(Zeroizing::new(bytes))
}

/// Appends every note of a full-backup or single-note payload to `target`.
/// Returns how many notes were added.
pub fn import_payload(bytes: &[u8], target: &mut NotesData) -> Result<usize, NotesError> {
    match NotesData::from_payload(bytes) {
        Ok(mut data) => append_notes(target, std::mem::take(&mut data.notes)),
        Err(NotesError::DataTooNew) => Err(NotesError::DataTooNew),
        Err(_) => {
            let single: SingleNoteExport =
                serde_json::from_slice(bytes).map_err(|_| NotesError::DataInvalid)?;
            let mut view = single.note;
            let note = Note {
                id: std::mem::take(&mut view.id),
                title: std::mem::take(&mut view.title),
                body: std::mem::take(&mut view.body),
                format: NOTE_FORMAT_TEXT.to_string(),
                created: view.created,
                modified: view.modified,
                styles: std::mem::take(&mut view.styles),
                pinned: false,
            };
            append_notes(target, vec![note])
        }
    }
}

/// What an export contains.
pub enum ExportKind<'a> {
    Single(&'a NoteView),
    All(&'a NotesData),
}

/// Builds one encrypted export file (fresh randomness, FLAG_USER_PASSPHRASE
/// set). `normalized_words` must already be normalized by the caller.
pub fn export_bytes(
    kind: ExportKind<'_>,
    normalized_words: &str,
    settings: &CreateSettings,
) -> Result<Vec<u8>, NotesError> {
    let payload = match kind {
        ExportKind::Single(note) => export_payload_single(note)?,
        ExportKind::All(data) => export_payload_all(data)?,
    };
    let (file, keys) = create_export(normalized_words, settings, payload.as_slice())?;
    drop(keys);
    Ok(file)
}

/// The words and the key-derivation settings for one encrypted export.
pub struct ExportCrypto<'a> {
    pub words: &'a str,
    pub settings: &'a CreateSettings,
}

/// Builds the bytes of one exported note. `txt` and `md` are plain and must
/// come with `crypto == None`; `erxnote` is encrypted and needs `Some`.
/// Anything else is `DataInvalid`.
pub fn render_note_export(
    note: &NoteView,
    format: &str,
    crypto: Option<&ExportCrypto<'_>>,
) -> Result<Zeroizing<Vec<u8>>, NotesError> {
    match (format, crypto) {
        ("txt" | "md", None) => Ok(Zeroizing::new(note_to_plain(note, format)?.into_bytes())),
        ("erxnote", Some(crypto)) => {
            let file = export_bytes(ExportKind::Single(note), crypto.words, crypto.settings)?;
            Ok(Zeroizing::new(file))
        }
        _ => Err(NotesError::DataInvalid),
    }
}

/// Builds the bytes of an encrypted backup of all notes.
pub fn render_all_export(
    data: &NotesData,
    crypto: &ExportCrypto<'_>,
) -> Result<Vec<u8>, NotesError> {
    export_bytes(ExportKind::All(data), crypto.words, crypto.settings)
}

/// Result of trying to open an encrypted export. No variant carries
/// plaintext except the two that opened.
#[derive(Debug)]
pub enum ImportOutcome {
    /// Opened with one of the candidate passphrases.
    Opened(Vec<Note>),
    /// Opened with the built-in v0.5.0 passphrase.
    LegacyOpened(Vec<Note>),
    /// Nothing worked yet: ask the user for the words.
    NeedsPassphrase,
    /// The typed words did not open the file.
    WrongPassphrase,
}

fn parse_header(bytes: &[u8]) -> Result<Header, NotesError> {
    if bytes.len() < HEADER_LEN {
        return Err(NotesError::DamagedFile);
    }
    Header::parse(&bytes[..HEADER_LEN])
}

fn decode_notes(payload: &[u8]) -> Result<Vec<Note>, NotesError> {
    let mut staging = NotesData::new_empty();
    import_payload(payload, &mut staging)?;
    Ok(std::mem::take(&mut staging.notes))
}

/// Ok(Some) = opened, Ok(None) = wrong words, Err = anything else.
fn try_open(bytes: &[u8], normalized_words: &str) -> Result<Option<Vec<Note>>, NotesError> {
    match open(bytes, normalized_words) {
        Ok((keys, payload)) => {
            drop(keys);
            Ok(Some(decode_notes(payload.as_slice())?))
        }
        Err(NotesError::WrongPassphraseOrHeader) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Tries each already-normalized candidate in order, then the legacy
/// passphrase. The legacy attempt is skipped when the header carries
/// FLAG_USER_PASSPHRASE: the flag is only a hint (a tampered flag breaks the
/// commitment, it can never make a wrong passphrase succeed).
pub fn open_export_candidates(
    bytes: &[u8],
    candidates: &[&str],
) -> Result<ImportOutcome, NotesError> {
    let header = parse_header(bytes)?;
    for words in candidates {
        if let Some(notes) = try_open(bytes, words)? {
            return Ok(ImportOutcome::Opened(notes));
        }
    }
    if header.flags & FLAG_USER_PASSPHRASE == 0 {
        let legacy = normalize_passphrase(LEGACY_EXPORT_PASSPHRASE);
        if let Some(notes) = try_open(bytes, legacy.as_str())? {
            return Ok(ImportOutcome::LegacyOpened(notes));
        }
    }
    Ok(ImportOutcome::NeedsPassphrase)
}

/// Opens with words the user typed (already normalized). Never tries the
/// legacy passphrase.
pub fn open_export_typed(
    bytes: &[u8],
    normalized_words: &str,
) -> Result<ImportOutcome, NotesError> {
    parse_header(bytes)?;
    Ok(match try_open(bytes, normalized_words)? {
        Some(notes) => ImportOutcome::Opened(notes),
        None => ImportOutcome::WrongPassphrase,
    })
}

/// True when the bytes start with the `ERXNOTES` magic.
pub fn is_encrypted_container(bytes: &[u8]) -> bool {
    bytes.starts_with(&MAGIC)
}

/// Reads a file of at most `limit` bytes. Bigger files are `FileTooLarge`;
/// anything that is not a readable regular file is `Io`.
pub fn read_file_limited(path: &Path, limit: u64) -> Result<Vec<u8>, NotesError> {
    let file = std::fs::File::open(path).map_err(|_| NotesError::Io)?;
    let meta = file.metadata().map_err(|_| NotesError::Io)?;
    if !meta.is_file() {
        return Err(NotesError::Io);
    }
    if meta.len() > limit {
        return Err(NotesError::FileTooLarge);
    }
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| NotesError::Io)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(NotesError::FileTooLarge);
    }
    Ok(bytes)
}

/// What a picked import file turned into.
#[derive(Debug, PartialEq)]
pub enum ImportPrep {
    /// The notes are ready to append. `legacy` is true for a v0.5.0 file
    /// that was opened with the built-in passphrase.
    Ready { notes: Vec<Note>, legacy: bool },
    /// Encrypted with words only the user knows. The bytes are handed back
    /// so the caller can keep them until the words are typed.
    NeedsPassphrase(Vec<u8>),
}

/// Plain text becomes one note titled `title_stem` (or "Imported note").
/// Encrypted containers are tried with the built-in legacy passphrase only;
/// otherwise they need the user's words. Size limits are checked first.
pub fn prepare_import(
    bytes: Vec<u8>,
    title_stem: &str,
    now: i64,
    max_file_bytes: usize,
    max_text_bytes: usize,
) -> Result<ImportPrep, NotesError> {
    if is_encrypted_container(&bytes) {
        if bytes.len() > max_file_bytes {
            return Err(NotesError::FileTooLarge);
        }
        return match open_export_candidates(&bytes, &[])? {
            ImportOutcome::Opened(notes) => Ok(ImportPrep::Ready {
                notes,
                legacy: false,
            }),
            ImportOutcome::LegacyOpened(notes) => Ok(ImportPrep::Ready {
                notes,
                legacy: true,
            }),
            ImportOutcome::NeedsPassphrase | ImportOutcome::WrongPassphrase => {
                Ok(ImportPrep::NeedsPassphrase(bytes))
            }
        };
    }
    if bytes.len() > max_text_bytes {
        return Err(NotesError::NoteTooLarge);
    }
    let body = String::from_utf8(bytes).map_err(|_| NotesError::DataInvalid)?;
    let title = if title_stem.is_empty() {
        "Imported note"
    } else {
        title_stem
    };
    Ok(ImportPrep::Ready {
        notes: vec![Note {
            id: new_note_id()?,
            title: title.to_string(),
            body,
            format: NOTE_FORMAT_TEXT.to_string(),
            created: now,
            modified: now,
            styles: Vec::new(),
            pinned: false,
        }],
        legacy: false,
    })
}

/// Appends notes to `target`, giving a colliding id a fresh value and
/// keeping the original timestamps. Nothing is appended when any note is
/// invalid or the target would become too full.
pub(crate) fn append_notes(
    target: &mut NotesData,
    mut notes: Vec<Note>,
) -> Result<usize, NotesError> {
    let room = MAX_NOTES.saturating_sub(target.notes.len());
    if notes.len() > room {
        return Err(NotesError::TooManyNotes);
    }
    let mut ids: std::collections::HashSet<_> =
        target.notes.iter().map(|note| note.id.clone()).collect();
    for note in &mut notes {
        validate_note(note)?;
        if !ids.insert(note.id.clone()) {
            let mut fresh = None;
            for _ in 0..10 {
                let candidate = new_note_id()?;
                if ids.insert(candidate.clone()) {
                    fresh = Some(candidate);
                    break;
                }
            }
            note.id = fresh.ok_or(NotesError::Internal)?;
        }
    }
    let count = notes.len();
    let original_len = target.notes.len();
    let old_version = target.version;
    for note in &notes {
        target.version = target
            .version
            .max(super::model::required_version(note.pinned, &note.styles));
    }
    target.notes.append(&mut notes);
    if let Err(error) = check_payload_size(target) {
        target.notes.truncate(original_len);
        target.version = old_version;
        return Err(error);
    }
    Ok(count)
}

pub(super) fn check_payload_size(target: &NotesData) -> Result<(), NotesError> {
    // Measure the exact saved representation, including escaping, without
    // allocating a second plaintext copy of the notebook.
    let mut size = PayloadSize(0);
    if serde_json::to_writer(&mut size, &target).is_err() {
        return Err(NotesError::NotesTooLarge);
    }
    Ok(())
}

struct PayloadSize(usize);

impl Write for PayloadSize {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self.0.saturating_add(bytes.len());
        if self.0 > MAX_PAYLOAD_BYTES {
            return Err(std::io::ErrorKind::FileTooLarge.into());
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn validate_note(note: &Note) -> Result<(), NotesError> {
    super::model::validate_styles(&note.body, &note.styles)?;
    if !is_valid_id(&note.id) || note.format != NOTE_FORMAT_TEXT {
        return Err(NotesError::DataInvalid);
    }
    if note.title.len() > MAX_TITLE_BYTES {
        return Err(NotesError::TitleTooLong);
    }
    if note.body.len() > MAX_NOTE_BODY_BYTES {
        return Err(NotesError::NoteTooLarge);
    }
    if note.created < 0 || note.modified < 0 {
        return Err(NotesError::DataInvalid);
    }
    Ok(())
}

fn is_valid_id(id: &str) -> bool {
    id.len() == ID_LEN
        && id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Writes `bytes` to `path` atomically: a temporary file next to the target
/// is written, synced and read back, then renamed over the target. The
/// temporary file is removed on every failure.
pub fn write_export_file(path: &Path, bytes: &[u8]) -> Result<(), NotesError> {
    let temp = export_temp_path(path)?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(|_| NotesError::Io)?;
    let written = (|| -> std::io::Result<()> {
        file.write_all(bytes)?;
        file.flush()?;
        file.sync_all()?;
        Ok(())
    })();
    drop(file);
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
        return Err(NotesError::Io);
    }
    match read_file_limited(&temp, bytes.len() as u64).map(Zeroizing::new) {
        Ok(read_back) if read_back.as_slice() == bytes => {}
        _ => {
            let _ = std::fs::remove_file(&temp);
            return Err(NotesError::Io);
        }
    }
    if std::fs::rename(&temp, path).is_err() {
        let _ = std::fs::remove_file(&temp);
        return Err(NotesError::Io);
    }
    Ok(())
}

/// A temporary name next to the target: `<name>.<8 hex>.erxtmp`.
fn export_temp_path(path: &Path) -> Result<PathBuf, NotesError> {
    let name = path.file_name().ok_or(NotesError::Io)?;
    let mut random = [0u8; 4];
    getrandom::fill(&mut random).map_err(|_| NotesError::RandomUnavailable)?;
    let hex: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    let mut temp_name = name.to_os_string();
    temp_name.push(format!(".{hex}.erxtmp"));
    Ok(path.with_file_name(temp_name))
}
