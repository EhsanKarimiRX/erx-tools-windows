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
use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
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
    fn name(&self, stamp: u64, bytes: &[u8]) -> Result<String, NotesError> {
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

    fn candidates(&self) -> Result<Vec<(u64, PathBuf)>, NotesError> {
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
            let Some(rest) = name
                .to_str()
                .and_then(|s| s.strip_prefix(&prefix))
                .and_then(|s| s.strip_suffix(".erxnote"))
            else {
                continue;
            };
            let Some((stamp, tag)) = rest.split_once('-') else {
                continue;
            };
            if stamp.len() == 20
                && tag.len() == 32
                && tag.bytes().all(|b| b.is_ascii_hexdigit())
                && let Ok(index) = stamp.parse::<u64>()
            {
                files.push((index, entry.path()));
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
        let previous = self.candidates()?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| NotesError::Internal)?
            .as_millis() as u64;
        let stamp = now.max(
            previous
                .last()
                .map_or(0, |f| f.0)
                .checked_add(1)
                .ok_or(NotesError::BackupFolder)?,
        );
        let bytes = export::render_all_export(
            data,
            &ExportCrypto {
                words: &self.words,
                settings,
            },
        )?;
        let path = self.folder.join(self.name(stamp, &bytes)?);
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
        if previous.len() < keep as usize {
            return Ok(());
        }
        let mut remaining = keep - 1;
        for (index, old) in previous.into_iter().rev() {
            let Ok(contents) = export::read_file_limited(&old, MAX_FILE_BYTES as u64) else {
                continue;
            };
            if old != self.folder.join(self.name(index, &contents)?) {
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
