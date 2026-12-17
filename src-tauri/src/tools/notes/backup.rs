//! Local backup policy and portable, verified .erxnote snapshots.
use super::{
    crypto::{self, CreateSettings},
    error::NotesError,
    export::{self, ExportCrypto},
    format::MAX_FILE_BYTES,
    model::NotesData,
};
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::{fs, path::PathBuf, time::SystemTime};
use zeroize::{Zeroize, Zeroizing};

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Action {
    Read,
    Run,
    Setup { keep: Option<u32> },
    Update { enabled: bool, keep: Option<u32> },
    Folder,
    Forget,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Config {
    pub folder: PathBuf,
    pub keep: Option<u32>,
    pub enabled: bool,
    pub words: String,
    owner: [u8; 16],
    signing_key: [u8; 32],
}

impl Drop for Config {
    fn drop(&mut self) {
        self.words.zeroize();
        self.signing_key.zeroize();
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupView {
    pub folder: Option<PathBuf>,
    pub keep: Option<u32>,
    pub enabled: bool,
    pub configured: bool,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum FileId {
    Random(u128),
    Legacy(u64),
}

impl FileId {
    fn parse(stem: &str, prefix: &str) -> Option<Self> {
        if let Some(token) = stem.strip_prefix('V') {
            if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            return Some(Self::Random(u128::from_str_radix(&token[..32], 16).ok()?));
        }
        let (stamp, tag) = stem.strip_prefix(prefix)?.split_once('-')?;
        if stamp.len() != 20 || tag.len() != 32 || !tag.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some(Self::Legacy(stamp.parse().ok()?))
    }
}

impl Config {
    pub fn new(
        folder: PathBuf,
        keep: Option<u32>,
        words: Zeroizing<String>,
    ) -> Result<Self, NotesError> {
        let mut owner = [0; 16];
        let mut signing_key = [0; 32];
        getrandom::fill(&mut owner).map_err(|_| NotesError::RandomUnavailable)?;
        getrandom::fill(&mut signing_key).map_err(|_| NotesError::RandomUnavailable)?;
        Ok(Self {
            folder,
            keep,
            enabled: true,
            words: words.to_string(),
            owner,
            signing_key,
        })
    }

    pub fn view(config: Option<&Self>) -> BackupView {
        BackupView {
            folder: config.map(|c| c.folder.clone()),
            keep: config.map_or(Some(20), |c| c.keep),
            enabled: config.is_some_and(|c| c.enabled),
            configured: config.is_some(),
        }
    }

    fn prefix(&self) -> String {
        format!("ERX-{:032x}-", u128::from_be_bytes(self.owner))
    }

    // Only remove snapshots whose name AND contents authenticate with this
    // notebook's independent retention key, even in a shared destination.
    pub(super) fn legacy_name(&self, stamp: u64, bytes: &[u8]) -> Result<String, NotesError> {
        let mut mac =
            Hmac::<Sha256>::new_from_slice(&self.signing_key).map_err(|_| NotesError::Internal)?;
        mac.update(&stamp.to_be_bytes());
        mac.update(bytes);
        let tag = mac.finalize().into_bytes();
        let short = u128::from_be_bytes(tag[..16].try_into().unwrap());
        Ok(format!(
            "{}{:020}-{:032x}.erxnote",
            self.prefix(),
            stamp,
            short
        ))
    }

    fn name(&self, nonce: u128, bytes: &[u8]) -> Result<String, NotesError> {
        let mut mac =
            Hmac::<Sha256>::new_from_slice(&self.signing_key).map_err(|_| NotesError::Internal)?;
        mac.update(b"ERX automatic backup name v2");
        mac.update(&nonce.to_be_bytes());
        mac.update(bytes);
        let tag = mac.finalize().into_bytes();
        let short = u128::from_be_bytes(tag[..16].try_into().unwrap());
        Ok(format!("V{nonce:032x}{short:032x}.erxnote"))
    }

    fn candidates(&self) -> Result<Vec<(SystemTime, PathBuf, FileId)>, NotesError> {
        let prefix = self.prefix();
        let mut files = Vec::new();
        for entry in fs::read_dir(&self.folder).map_err(|_| NotesError::BackupFolder)? {
            let entry = entry.map_err(|_| NotesError::BackupFolder)?;
            if !entry
                .file_type()
                .map_err(|_| NotesError::BackupFolder)?
                .is_file()
            {
                continue;
            }
            let name = entry.file_name();
            let Some(stem) = name.to_str().and_then(|s| s.strip_suffix(".erxnote")) else {
                continue;
            };
            if let Some(id) = FileId::parse(stem, &prefix) {
                let modified = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .map_err(|_| NotesError::BackupFolder)?;
                files.push((modified, entry.path(), id));
            }
        }
        files.sort_unstable();
        Ok(files)
    }

    pub fn snapshot(&self, data: &NotesData, settings: &CreateSettings) -> Result<(), NotesError> {
        if !self.enabled
            || self.keep == Some(0)
            || !self.folder.is_absolute()
            || !self.folder.is_dir()
        {
            return Err(NotesError::BackupFolder);
        }
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(|_| NotesError::RandomUnavailable)?;
        let bytes = export::render_all_export(
            data,
            &ExportCrypto {
                words: &self.words,
                settings,
            },
        )?;
        let path = self
            .folder
            .join(self.name(u128::from_be_bytes(random), &bytes)?);
        if path.try_exists().map_err(|_| NotesError::BackupFolder)? {
            return Err(NotesError::BackupFolder);
        }
        export::write_export_file(&path, &bytes).map_err(|_| NotesError::BackupFolder)?;
        let read = export::read_file_limited(&path, MAX_FILE_BYTES as u64)?;
        if read != bytes {
            return Err(NotesError::VerifyFailed);
        }
        drop(bytes);
        let (_, payload) = crypto::open(&read, &self.words)?;
        if payload.as_slice() != data.to_payload()?.as_slice() {
            return Err(NotesError::VerifyFailed);
        }
        let Some(keep) = self.keep else { return Ok(()) };
        let mut previous = self.candidates()?;
        previous.retain(|(_, p, _)| p != &path);
        if previous.len() < keep as usize {
            return Ok(());
        }
        let mut remaining = keep - 1;
        for (_, old, id) in previous.into_iter().rev() {
            let Ok(contents) = export::read_file_limited(&old, MAX_FILE_BYTES as u64) else {
                continue;
            };
            let expected = match id {
                FileId::Random(nonce) => self.name(nonce, &contents)?,
                FileId::Legacy(index) => self.legacy_name(index, &contents)?,
            };
            if old != self.folder.join(expected) {
                continue;
            }
            if remaining > 0 {
                remaining -= 1;
                continue;
            }
            fs::remove_file(&old).map_err(|_| NotesError::BackupPrune)?;
        }
        Ok(())
    }
}
