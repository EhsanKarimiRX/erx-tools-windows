//! Optional device-only journal. The file's presence is the opt-in.
//! DPAPI permits recording an unsuccessful request before notebook unlock.
//! Change details additionally require a key derived from the unlocked notebook.
use super::{crypto::NotesKeys, error::NotesError, export};
use chacha20poly1305::{
    XNonce,
    aead::{Aead, Payload},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::Path,
    ptr::{null, null_mut},
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};
use zeroize::{Zeroize, Zeroizing};

const FILE: &str = "security-activity.dat";
const LIMIT: usize = 50;
const AGE: u64 = 30 * 86400;
const MAX_BYTES: u64 = 65536;
type Result<T> = std::result::Result<T, NotesError>;

#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Summary,
    View,
    Dismiss,
    Enable,
    Disable,
    Clear,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    UnlockFailed,
    HelloUnavailable,
    PassphraseChanged,
    HelloEnabled,
    HelloDisabled,
    BackupCreated,
    BackupReplaced,
    BackupRemoved,
    BackupsEnabled,
    BackupsDisabled,
}
#[derive(Serialize)]
pub struct Event {
    pub at: u64,
    pub kind: Kind,
}
#[derive(Serialize, Default)]
pub struct View {
    pub enabled: bool,
    pub unread: usize,
    pub events: Vec<Event>,
}
#[derive(Serialize, Deserialize)]
enum Detail {
    Failed,
    Unavailable,
    Change { nonce: [u8; 24], sealed: Vec<u8> },
}
#[derive(Serialize, Deserialize)]
struct Row {
    at: u64,
    detail: Detail,
    unread: bool,
}
#[derive(Serialize, Deserialize)]
struct Journal {
    binding: [u8; 32],
    rows: Vec<Row>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn dpapi(input: &[u8], protect: bool) -> Result<Zeroizing<Vec<u8>>> {
    // Domain separation only. This constant is public, not a secret.
    const DOMAIN: &[u8] = b"ERX Secure Notes activity v1";
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: DOMAIN.len() as u32,
        pbData: DOMAIN.as_ptr().cast_mut(),
    };
    let blob = CRYPT_INTEGER_BLOB {
        cbData: input
            .len()
            .try_into()
            .map_err(|_| NotesError::FileTooLarge)?,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: inputs stay valid across these synchronous calls. Windows allocates
    // the output with LocalAlloc. No machine scope, prompt or description.
    unsafe {
        let ok = if protect {
            CryptProtectData(
                &blob,
                null(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &blob,
                null_mut(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 || output.pbData.is_null() {
            return Err(NotesError::Io);
        }
        let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let value = Zeroizing::new(bytes.to_vec());
        bytes.zeroize();
        LocalFree(output.pbData.cast());
        Ok(value)
    }
}

fn binding(keys: &NotesKeys) -> Result<[u8; 32]> {
    Ok(Sha256::digest(keys.activity_key()?.as_slice()).into())
}

impl Journal {
    fn read(dir: &Path) -> Result<Option<Self>> {
        let path = dir.join(FILE);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            _ => return Err(NotesError::Io),
        }
        let bytes = export::read_file_limited(&path, MAX_BYTES)?;
        let value: Self =
            serde_json::from_slice(&dpapi(&bytes, false)?).map_err(|_| NotesError::DataInvalid)?;
        if value.rows.len() > LIMIT {
            return Err(NotesError::DataInvalid);
        }
        Ok(Some(value))
    }
    fn write(&self, dir: &Path) -> Result<()> {
        let json = Zeroizing::new(serde_json::to_vec(self).map_err(|_| NotesError::Internal)?);
        export::write_export_file(&dir.join(FILE), &dpapi(&json, true)?)
    }
    fn prune(&mut self, time: u64) {
        self.rows
            .retain(|row| row.at <= time && time - row.at < AGE);
        self.rows.drain(..self.rows.len().saturating_sub(LIMIT));
    }
    fn events(&self, keys: &NotesKeys) -> Result<Vec<Event>> {
        if self.binding != binding(keys)? {
            return Err(NotesError::DataInvalid);
        }
        let cipher = super::crypto::build_cipher(&*keys.activity_key()?);
        self.rows
            .iter()
            .map(|row| {
                let kind = match &row.detail {
                    Detail::Failed => Kind::UnlockFailed,
                    Detail::Unavailable => Kind::HelloUnavailable,
                    Detail::Change { nonce, sealed } => {
                        let bytes = Zeroizing::new(
                            cipher
                                .decrypt(
                                    &XNonce::from(*nonce),
                                    Payload {
                                        msg: sealed,
                                        aad: &row.at.to_be_bytes(),
                                    },
                                )
                                .map_err(|_| NotesError::DataInvalid)?,
                        );
                        serde_json::from_slice(&bytes).map_err(|_| NotesError::DataInvalid)?
                    }
                };
                Ok(Event { kind, at: row.at })
            })
            .collect()
    }
}

fn seal(keys: &NotesKeys, at: u64, kind: Kind) -> Result<Detail> {
    let mut nonce = [0; 24];
    getrandom::fill(&mut nonce).map_err(|_| NotesError::RandomUnavailable)?;
    let cipher = super::crypto::build_cipher(&*keys.activity_key()?);
    let json = Zeroizing::new(serde_json::to_vec(&kind).map_err(|_| NotesError::Internal)?);
    let sealed = cipher
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: &json,
                aad: &at.to_be_bytes(),
            },
        )
        .map_err(|_| NotesError::Internal)?;
    Ok(Detail::Change { nonce, sealed })
}

// Never let a logging failure change the result of authentication or a save.
pub(super) fn failed(dir: &Path, error: &NotesError) {
    let detail = match error {
        NotesError::WrongPassphraseOrHeader | NotesError::Words(_) => Detail::Failed,
        NotesError::HelloUnavailable => Detail::Unavailable,
        _ => return,
    };
    if let Ok(Some(mut log)) = Journal::read(dir) {
        let at = now();
        log.rows.push(Row {
            at,
            unread: matches!(detail, Detail::Failed),
            detail,
        });
        log.prune(at);
        let _ = log.write(dir);
    }
}

pub(super) fn changes(
    dir: &Path,
    old: &NotesKeys,
    current: &NotesKeys,
    kinds: &[Kind],
) -> Result<()> {
    if kinds.is_empty() {
        return Ok(());
    }
    let Some(mut log) = Journal::read(dir)? else {
        return Ok(());
    };
    let at = now();
    log.prune(at);
    if log.binding != binding(old)? {
        return Err(NotesError::DataInvalid);
    }
    if !old.same_protection(current) {
        let events = log.events(old)?;
        for (row, event) in log.rows.iter_mut().zip(events) {
            if matches!(row.detail, Detail::Change { .. }) {
                row.detail = seal(current, row.at, event.kind)?;
            }
        }
        log.binding = binding(current)?;
    }
    for &kind in kinds {
        log.rows.push(Row {
            at,
            detail: seal(current, at, kind)?,
            unread: false,
        });
    }
    log.prune(at);
    log.write(dir)
}

pub(super) fn remove(dir: &Path) -> Result<()> {
    match fs::remove_file(dir.join(FILE)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(NotesError::Io),
    }
}

pub(super) fn manage(dir: &Path, keys: &NotesKeys, action: Action) -> Result<View> {
    if action == Action::Disable {
        remove(dir)?;
        return Ok(View::default());
    }
    let exists = dir.join(FILE).try_exists().map_err(|_| NotesError::Io)?;
    if !exists && action != Action::Enable {
        return Ok(View::default());
    }
    if action == Action::Clear || !exists {
        Journal {
            binding: binding(keys)?,
            rows: vec![],
        }
        .write(dir)?;
    }
    let Some(mut log) = Journal::read(dir)? else {
        return Ok(View::default());
    };
    if log.binding != binding(keys)? {
        return Err(NotesError::DataInvalid);
    }
    let count = log.rows.len();
    log.prune(now());
    let mut dirty = log.rows.len() != count;
    if matches!(action, Action::Dismiss | Action::View) {
        for row in &mut log.rows {
            dirty |= row.unread;
            row.unread = false;
        }
    }
    let mut events = if action == Action::View {
        log.events(keys)?
    } else {
        vec![]
    };
    events.reverse();
    if dirty {
        log.write(dir)?;
    }
    Ok(View {
        enabled: true,
        unread: log.rows.iter().filter(|r| r.unread).count(),
        events,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::notes::{
        backup,
        clock::RealClock,
        crypto::CreateSettings,
        session::NotesSession,
        test_support::{TempDir, real_store},
    };

    #[test]
    fn journal_limits_and_expiration() {
        let mut journal = Journal {
            binding: [0; 32],
            rows: vec![],
        };
        for at in 1..=55 {
            journal.rows.push(Row {
                at,
                unread: true,
                detail: Detail::Failed,
            });
        }
        journal.prune(55);
        assert_eq!(journal.rows.len(), 50);
        assert_eq!(journal.rows[0].at, 6);
        journal.prune(AGE + 54);
        assert_eq!(journal.rows.len(), 1);
        journal.prune(AGE + 55);
        assert!(journal.rows.is_empty());
    }

    #[test]
    fn dismissal_keeps_history_and_disable_stops_recording() {
        let dir = TempDir::new();
        let keys = NotesKeys::synthetic_hello();
        manage(&dir.path, &keys, Action::Enable).unwrap();
        failed(&dir.path, &NotesError::WrongPassphraseOrHeader);
        assert_eq!(manage(&dir.path, &keys, Action::Dismiss).unwrap().unread, 0);
        assert_eq!(
            manage(&dir.path, &keys, Action::View).unwrap().events.len(),
            1
        );
        manage(&dir.path, &keys, Action::Disable).unwrap();
        failed(&dir.path, &NotesError::WrongPassphraseOrHeader);
        assert!(!dir.path.join(FILE).exists());
        assert!(
            manage(&dir.path, &keys, Action::Enable)
                .unwrap()
                .events
                .is_empty()
        );
    }

    fn words(session: &mut NotesSession) -> Zeroizing<String> {
        let value = Zeroizing::new(session.generate_words(8).unwrap().words.join(" "));
        session.confirm_words_saved().unwrap();
        assert!(session.retype_words(&value).unwrap());
        value
    }

    #[test]
    fn local_activity_tracks_only_completed_changes_and_survives_rotation() {
        let dir = TempDir::new();
        let mut s = NotesSession::new(real_store(&dir.path), Box::new(RealClock));
        let settings = CreateSettings::for_tests();
        let first = words(&mut s);
        s.finish_create(&settings).unwrap();
        assert!(!s.security_activity(Action::Summary).unwrap().enabled);
        s.lock();
        assert!(s.security_activity(Action::Enable).is_err());
        assert!(
            s.unlock("wrong wrong wrong wrong wrong wrong wrong wrong")
                .is_err()
        );
        assert!(!dir.path.join(FILE).exists());
        s.unlock(&first).unwrap();
        let before = s.export_data().unwrap().to_payload().unwrap();
        s.security_activity(Action::Enable).unwrap();
        let different = words(&mut s);
        s.lock();
        assert!(s.security_activity(Action::View).is_err());
        assert!(matches!(
            s.unlock(&different),
            Err(NotesError::WrongPassphraseOrHeader)
        ));
        assert!(
            s.unlock("wrong wrong wrong wrong wrong wrong wrong wrong")
                .is_err()
        );
        s.unlock(&first).unwrap();
        assert_eq!(s.security_activity(Action::Summary).unwrap().unread, 2);
        let second = words(&mut s);
        assert!(s.change_passphrase("wrong", &settings).is_err());
        s.change_passphrase(&first, &settings).unwrap();
        s.lock();
        s.unlock(&second).unwrap();
        s.enable_hello(NotesKeys::synthetic_hello(), false).unwrap();
        s.lock();
        failed(&dir.path, &NotesError::HelloCancelled);
        s.hello_unavailable(s.generation());
        s.open_hello(NotesKeys::synthetic_hello(), false).unwrap();
        let third = words(&mut s);
        s.disable_hello(&NotesKeys::synthetic_hello(), &settings)
            .unwrap();
        s.lock();
        s.unlock(&third).unwrap();
        let view = s.security_activity(Action::View).unwrap();
        assert_eq!(
            view.events.iter().map(|e| e.kind).collect::<Vec<_>>(),
            [
                Kind::HelloDisabled,
                Kind::HelloUnavailable,
                Kind::HelloEnabled,
                Kind::PassphraseChanged,
                Kind::UnlockFailed,
                Kind::UnlockFailed
            ]
        );
        assert_eq!(s.security_activity(Action::Summary).unwrap().unread, 0);
        assert!(s.export_data().unwrap().to_payload().unwrap() == before);
        let outer = dpapi(&fs::read(dir.path.join(FILE)).unwrap(), false).unwrap();
        let json = std::str::from_utf8(&outer).unwrap();
        assert!(
            !json.contains("passphraseChanged")
                && !json.contains("wrong")
                && !json.contains(first.as_str())
        );
        s.security_activity(Action::Clear).unwrap();
        assert!(s.security_activity(Action::View).unwrap().events.is_empty());
        fs::write(dir.path.join(FILE), b"invalid").unwrap();
        s.lock();
        s.unlock(&third).unwrap();
        assert!(s.security_activity(Action::Summary).is_err());
        s.security_activity(Action::Disable).unwrap();
        assert!(!dir.path.join(FILE).exists());
    }

    #[test]
    fn backup_history_does_not_include_destination_or_words() {
        let dir = TempDir::new();
        let folder = TempDir::new();
        let mut s = NotesSession::new(real_store(&dir.path), Box::new(RealClock));
        s.enable_hello(NotesKeys::synthetic_hello(), true).unwrap();
        s.security_activity(Action::Enable).unwrap();
        for _ in 0..2 {
            let value = Zeroizing::new(s.generate_export_words(8).unwrap().words.join(" "));
            s.confirm_export_words_saved().unwrap();
            assert!(s.retype_export_words(&value).unwrap());
            s.configure_backup(
                backup::Action::Setup { keep: None },
                Some(folder.path.clone()),
            )
            .unwrap();
        }
        for enabled in [true, false, true, false] {
            s.configure_backup(
                backup::Action::Update {
                    enabled,
                    keep: Some(3),
                },
                None,
            )
            .unwrap();
        }
        s.configure_backup(backup::Action::Forget, None).unwrap();
        let view = s.security_activity(Action::View).unwrap();
        assert_eq!(
            view.events.iter().map(|e| e.kind).collect::<Vec<_>>(),
            [
                Kind::BackupRemoved,
                Kind::BackupsDisabled,
                Kind::BackupsEnabled,
                Kind::BackupsDisabled,
                Kind::BackupReplaced,
                Kind::BackupsEnabled,
                Kind::BackupCreated
            ]
        );
    }
}
