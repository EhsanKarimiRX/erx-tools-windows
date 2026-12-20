use super::{
    backup::Action,
    clock::RealClock,
    crypto::{CreateSettings, NotesKeys},
    error::NotesError,
    export::{ImportOutcome, open_export_typed},
    session::NotesSession,
    test_support::{TempDir, real_store},
};
use std::fs;
use zeroize::Zeroizing;

fn setup(session: &mut NotesSession, folder: &TempDir) -> Zeroizing<String> {
    let words = Zeroizing::new(session.generate_export_words(8).unwrap().words.join(" "));
    session.confirm_export_words_saved().unwrap();
    assert!(session.retype_export_words(&words).unwrap());
    session
        .configure_backup(Action::Setup { keep: None }, Some(folder.path.clone()))
        .unwrap();
    words
}

#[test]
fn hello_backup_is_portable_and_keeps_secrets_out_of_exports() {
    let dir = TempDir::new();
    let folder = TempDir::new();
    let mut notes = NotesSession::new(real_store(&dir.path), Box::new(RealClock));
    notes
        .enable_hello(NotesKeys::synthetic_hello(), true)
        .unwrap();
    notes.create_note("Test", "آزمون").unwrap();
    assert!(
        notes
            .configure_backup(Action::Setup { keep: Some(20) }, Some(folder.path.clone()))
            .is_err()
    );
    let words = setup(&mut notes, &folder);
    notes.lock();
    let mut reopened = NotesSession::new(real_store(&dir.path), Box::new(RealClock));
    reopened
        .open_hello(NotesKeys::synthetic_hello(), false)
        .unwrap();
    assert!(
        reopened
            .resolve_export_words(Some("backup"), None)
            .unwrap()
            .as_str()
            == words.as_str()
    );
    let (config, data) = reopened.take_backup().unwrap().unwrap();
    assert!(reopened.take_backup().unwrap().is_none());
    assert!(data.backup.is_none());
    let mut local = data.clone();
    local.backup = Some(config.clone());
    assert!(local.to_payload().unwrap()[..] == data.to_payload().unwrap()[..]);
    config
        .snapshot(&data, &CreateSettings::for_tests())
        .unwrap();
    let file = fs::read(
        fs::read_dir(&folder.path)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path(),
    )
    .unwrap();
    assert!(matches!(
        open_export_typed(&file, "wrong words").unwrap(),
        ImportOutcome::WrongPassphrase
    ));
    let ImportOutcome::Opened(restored) = open_export_typed(&file, &words).unwrap() else {
        panic!("Restore failed")
    };
    assert!(restored == data.notes);
    let new = setup(&mut reopened, &folder);
    assert!(matches!(
        open_export_typed(&file, &new).unwrap(),
        ImportOutcome::WrongPassphrase
    ));
    reopened
        .configure_backup(
            Action::Update {
                enabled: false,
                keep: Some(20),
            },
            None,
        )
        .unwrap();
    reopened.lock();
    reopened
        .open_hello(NotesKeys::synthetic_hello(), false)
        .unwrap();
    assert!(reopened.take_backup().unwrap().is_none());
    assert!(
        reopened
            .resolve_export_words(Some("backup"), None)
            .unwrap()
            .as_str()
            == new.as_str()
    );
    reopened.configure_backup(Action::Forget, None).unwrap();
    assert!(reopened.resolve_export_words(Some("backup"), None).is_err());
}

#[test]
fn retention_only_prunes_verified_files_from_the_same_notebook() {
    let dir = TempDir::new();
    let folder = TempDir::new();
    let mut notes = NotesSession::new(real_store(&dir.path), Box::new(RealClock));
    notes
        .enable_hello(NotesKeys::synthetic_hello(), true)
        .unwrap();
    setup(&mut notes, &folder);
    notes.lock();
    notes
        .open_hello(NotesKeys::synthetic_hello(), false)
        .unwrap();
    let (mut config, data) = notes.take_backup().unwrap().unwrap();
    let settings = CreateSettings::for_tests();
    let files = || {
        let mut list: Vec<_> = fs::read_dir(&folder.path)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        list.sort();
        list
    };
    let mut before = Vec::new();
    for i in 0..3 {
        config.snapshot(&data, &settings).unwrap();
        let mut path = files().into_iter().find(|p| !before.contains(p)).unwrap();
        let stem = path.file_stem().unwrap().to_str().unwrap();
        assert_eq!(stem.len(), 65);
        assert!(stem.starts_with('V') && stem[1..].bytes().all(|b| b.is_ascii_hexdigit()));
        if i == 1 {
            let legacy = folder
                .path
                .join(config.legacy_name(1, &fs::read(&path).unwrap()).unwrap());
            fs::rename(&path, &legacy).unwrap();
            path = legacy;
        }
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(100 + i))
            .unwrap();
        before.push(path);
    }
    assert_eq!(before.len(), 3);
    fs::write(&before[0], b"unmanaged content").unwrap();
    let manual = folder.path.join("manual.erxnote");
    fs::copy(&before[1], &manual).unwrap();
    config.keep = Some(2);
    let mut unavailable = config.clone();
    unavailable.folder = folder.path.join("missing");
    assert_eq!(
        unavailable.snapshot(&data, &settings),
        Err(NotesError::BackupFolder)
    );
    assert!(before.iter().all(|p| p.exists()));
    config.snapshot(&data, &settings).unwrap();
    assert!(manual.exists() && before[0].exists() && before[2].exists());
    assert!(!before[1].exists());
    assert_eq!(files().len(), 4);
    config.keep = Some(1);
    config.snapshot(&data, &settings).unwrap();
    assert_eq!(files().len(), 3);
}

#[test]
#[ignore = "Windows disk regression with production backup encryption"]
fn default_history_survives_unavailable_destination_and_keeps_latest_twenty() {
    let dir = TempDir::new();
    let root = TempDir::new();
    let folder = root.path.join("destination");
    let offline = root.path.join("offline");
    fs::create_dir(&folder).unwrap();
    let mut notes = NotesSession::new(real_store(&dir.path), Box::new(RealClock));
    notes
        .enable_hello(NotesKeys::synthetic_hello(), true)
        .unwrap();
    notes.create_note("Synthetic", "آزمون 📝").unwrap();
    let keep = notes.backup_view().unwrap().keep;
    assert_eq!(keep, Some(20));
    let words = Zeroizing::new(notes.generate_export_words(8).unwrap().words.join(" "));
    notes.confirm_export_words_saved().unwrap();
    assert!(notes.retype_export_words(&words).unwrap());
    notes
        .configure_backup(Action::Setup { keep }, Some(folder.clone()))
        .unwrap();
    let settings = super::commands::production_settings().unwrap();
    let mut history = std::collections::VecDeque::new();
    for index in 1..=24 {
        notes.lock();
        notes
            .open_hello(NotesKeys::synthetic_hello(), false)
            .unwrap();
        let (config, data) = notes.take_backup().unwrap().unwrap();
        assert_eq!(config.keep, keep);
        assert!(notes.take_backup().unwrap().is_none());
        if index == 21 || index == 22 {
            fs::rename(&folder, &offline).unwrap();
            if index == 22 {
                fs::write(&folder, b"occupied").unwrap();
            }
            assert_eq!(
                config.snapshot(&data, &settings),
                Err(NotesError::BackupFolder)
            );
            if index == 22 {
                assert_eq!(fs::read(&folder).unwrap(), b"occupied");
                fs::remove_file(&folder).unwrap();
            }
            fs::rename(&offline, &folder).unwrap();
            assert_eq!(fs::read_dir(&folder).unwrap().count(), 20);
            assert!(history.iter().all(|p: &std::path::PathBuf| p.exists()));
            continue;
        }
        config.snapshot(&data, &settings).unwrap();
        let files: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(files.len(), (history.len() + 1).min(20));
        let new = files.iter().find(|p| !history.contains(p)).unwrap().clone();
        history.push_back(new);
        if history.len() > 20 {
            assert!(!history.pop_front().unwrap().exists());
        }
        assert!(history.iter().all(|p| p.exists()));
        if index == 24 {
            let file = fs::read(history.back().unwrap()).unwrap();
            assert!(matches!(
                open_export_typed(&file, "invalid").unwrap(),
                ImportOutcome::WrongPassphrase
            ));
            let ImportOutcome::Opened(restored) = open_export_typed(&file, &words).unwrap() else {
                panic!("Restore failed");
            };
            assert!(restored == data.notes);
        }
    }
}
