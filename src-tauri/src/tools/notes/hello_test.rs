//! Recovery tests use synthetic content and independent stores. Only the
//! explicitly ignored restart tests talk to the Windows credential provider.
use super::clock::RealClock;
use super::commands::{NotesShared, finish_hello_unlock, read_hello, with_session};
use super::crypto::{CreateSettings, NotesKeys};
use super::error::NotesError;
use super::export::{
    ExportCrypto, ImportPrep, open_export_typed, prepare_import, render_all_export,
    write_export_file,
};
use super::format::MAX_FILE_BYTES;
use super::session::NotesSession;
use super::store::{BACKUP_FILE_NAME, MAIN_FILE_NAME};
use super::test_support::{TempDir, real_store, scripted_store};
use std::{
    fs,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

const TITLE: &str = "Hello recovery test";
const BODY: &str = "Synthetic note\nآزمون بازیابی";

fn session(dir: &Path) -> NotesSession {
    NotesSession::new(real_store(dir), Box::new(RealClock))
}

fn create(dir: &Path, keys: NotesKeys) -> NotesSession {
    let mut source = session(dir);
    source.enable_hello(keys, true).unwrap();
    source.create_note(TITLE, BODY).unwrap();
    source.save_now().unwrap();
    source.lock();
    source
}

fn confirm_words(target: &mut NotesSession) -> Zeroizing<String> {
    let words = Zeroizing::new(target.generate_words(8).unwrap().words.join(" "));
    target.confirm_words_saved().unwrap();
    assert!(target.retype_words(&words).unwrap());
    words
}

fn verify_content(target: &mut NotesSession) {
    let notes = target.list("").unwrap();
    assert_eq!(notes.len(), 1);
    let note = target.get_note(&notes[0].id).unwrap();
    assert!(note.title == TITLE && note.body == BODY);
}

#[test]
fn cancelled_or_missing_hello_never_retries_or_writes() {
    let dir = TempDir::new();
    let shared = NotesShared::new(Some(create(&dir.path, NotesKeys::synthetic_hello())));
    let generation = with_session(&shared, |s| Ok(s.generation())).unwrap();
    let files = [MAIN_FILE_NAME, BACKUP_FILE_NAME].map(|name| dir.path.join(name));
    let snapshots = files.each_ref().map(|path| fs::read(path).unwrap());
    for (failure, code) in [
        (NotesError::HelloCancelled, "hello_cancelled"),
        (NotesError::HelloUnavailable, "hello_unavailable"),
    ] {
        let mut calls = 0;
        let result = read_hello(&shared, generation, |_| {
            calls += 1;
            Err(failure.clone())
        });
        assert_eq!(result.unwrap_err().code, code);
        assert_eq!(calls, 1);
        assert!(!with_session(&shared, |s| Ok(s.status().unlocked)).unwrap());
        for (path, snapshot) in files.iter().zip(&snapshots) {
            assert!(fs::read(path).unwrap() == *snapshot);
        }
    }
    let (keys, backup) =
        read_hello(&shared, generation, |_| Ok(NotesKeys::synthetic_hello())).unwrap();
    with_session(&shared, |s| Ok(s.lock())).unwrap();
    assert!(finish_hello_unlock(&shared, generation, keys, backup).is_err());
    assert!(!with_session(&shared, |s| Ok(s.status().unlocked)).unwrap());
}

#[test]
fn damaged_main_recovers_with_one_prompt() {
    let dir = TempDir::new();
    let mut source = create(&dir.path, NotesKeys::synthetic_hello());
    source
        .open_hello(NotesKeys::synthetic_hello(), false)
        .unwrap();
    source.create_note("Later", "Second note").unwrap();
    source.lock();
    let main = dir.path.join(MAIN_FILE_NAME);
    let mut bytes = fs::read(&main).unwrap();
    bytes[300] ^= 1;
    fs::write(&main, bytes).unwrap();
    let shared = NotesShared::new(Some(session(&dir.path)));
    let mut calls = 0;
    let (keys, backup) = read_hello(&shared, 0, |_| {
        calls += 1;
        Ok(NotesKeys::synthetic_hello())
    })
    .unwrap();
    assert!(finish_hello_unlock(&shared, 0, keys, backup).unwrap());
    assert_eq!(calls, 1);
    with_session(&shared, |s| {
        verify_content(s);
        Ok(())
    })
    .unwrap();
}

#[test]
fn interrupted_switch_in_both_directions_preserves_source() {
    let dir = TempDir::new();
    let mut source = session(&dir.path);
    let words = confirm_words(&mut source);
    source.finish_create(&CreateSettings::for_tests()).unwrap();
    source.create_note(TITLE, BODY).unwrap();
    source.lock();
    let failing = || {
        NotesSession::new(
            scripted_store(&dir.path, vec![1], false),
            Box::new(RealClock),
        )
    };
    let mut first = failing();
    first.unlock(&words).unwrap();
    assert!(
        first
            .enable_hello(NotesKeys::synthetic_hello(), false)
            .is_err()
    );
    drop(first);
    let mut retry = session(&dir.path);
    retry.unlock(&words).unwrap();
    verify_content(&mut retry);
    retry
        .enable_hello(NotesKeys::synthetic_hello(), false)
        .unwrap();
    retry.lock();
    let mut second = failing();
    second
        .open_hello(NotesKeys::synthetic_hello(), false)
        .unwrap();
    let new = confirm_words(&mut second);
    assert!(
        second
            .disable_hello(&NotesKeys::synthetic_hello(), &CreateSettings::for_tests())
            .is_err()
    );
    drop(second);
    let mut recovered = session(&dir.path);
    assert!(recovered.unlock(&new).is_err());
    recovered
        .open_hello(NotesKeys::synthetic_hello(), false)
        .unwrap();
    verify_content(&mut recovered);
}

#[test]
fn portable_restore_after_losing_hello() {
    let destination = TempDir::new();
    let path = destination.path.join("portable.erxnote");
    let words = {
        let dir = TempDir::new();
        let mut source = create(&dir.path, NotesKeys::synthetic_hello());
        source
            .open_hello(NotesKeys::synthetic_hello(), false)
            .unwrap();
        assert!(
            source
                .resolve_export_words(Some("current"), Some("invalid"))
                .is_err()
        );
        let typed = Zeroizing::new(source.generate_export_words(8).unwrap().words.join(" "));
        source.confirm_export_words_saved().unwrap();
        assert!(source.retype_export_words(&typed).unwrap());
        let words = source.resolve_export_words(Some("new"), None).unwrap();
        let crypto = ExportCrypto {
            words: &words,
            settings: &CreateSettings::for_tests(),
        };
        let file = render_all_export(&source.export_data().unwrap(), &crypto).unwrap();
        write_export_file(&path, &file).unwrap();
        source.lock();
        words
    };
    // The source directory has been dropped. Only a portable file remains.
    let mut target = session(&destination.path);
    let initial = confirm_words(&mut target);
    target.finish_create(&CreateSettings::for_tests()).unwrap();
    let file = fs::read(path).unwrap();
    let ImportPrep::NeedsPassphrase(bytes) =
        prepare_import(file, "portable", 0, MAX_FILE_BYTES, 1024).unwrap()
    else {
        panic!("Expected encrypted import")
    };
    let token = target.stage_import(bytes).unwrap();
    let bytes = target.pending_import(&token).unwrap();
    assert_eq!(
        target.finish_typed_import(&token, open_export_typed(&bytes, &initial)),
        Err(NotesError::WrongImportPassphrase)
    );
    assert!(target.list("").unwrap().is_empty());
    assert_eq!(
        target
            .finish_typed_import(&token, open_export_typed(&bytes, &words))
            .unwrap(),
        (1, false)
    );
    let new = confirm_words(&mut target);
    target
        .change_passphrase(&initial, &CreateSettings::for_tests())
        .unwrap();
    target.lock();
    let mut reopened = session(&destination.path);
    assert!(reopened.unlock(&initial).is_err());
    reopened.unlock(&new).unwrap();
    verify_content(&mut reopened);
}

// Run these separately so the test process, its handles and the entire
// machine can exit between enrollment and recovery.
fn restart_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/hello-restart-v056")
}

#[test]
#[ignore = "Requires a real Windows Hello prompt. Keep fixture for the reboot test."]
fn prepare_windows_restart() {
    let path = restart_dir();
    assert!(!path.exists(), "An earlier restart test is still pending");
    let keys = NotesKeys::enroll(0).unwrap();
    let source = create(&path, keys);
    assert!(!source.status().unlocked);
    assert!(source.status().hello);
}

#[test]
#[ignore = "Press Cancel in the Windows Hello prompt on the prepared test notebook"]
fn cancel_windows_prompt() {
    let path = restart_dir();
    let shared = NotesShared::new(Some(session(&path)));
    let before = fs::read(path.join(MAIN_FILE_NAME)).unwrap();
    let result = read_hello(&shared, 0, |file| NotesKeys::from_hello(file, 0));
    assert_eq!(result.unwrap_err().code, "hello_cancelled");
    assert!(!with_session(&shared, |s| Ok(s.status().unlocked)).unwrap());
    assert!(fs::read(path.join(MAIN_FILE_NAME)).unwrap() == before);
}

#[test]
#[ignore = "Verify Windows Hello on the prepared notebook after restarting Windows"]
fn verify_windows_restart() {
    let path = restart_dir();
    let shared = NotesShared::new(Some(session(&path)));
    let (keys, backup) = read_hello(&shared, 0, |file| NotesKeys::from_hello(file, 0)).unwrap();
    assert!(!finish_hello_unlock(&shared, 0, keys, backup).unwrap());
    with_session(&shared, |s| {
        verify_content(s);
        s.lock();
        Ok(())
    })
    .unwrap();
}
