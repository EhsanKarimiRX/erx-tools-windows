//! Export and import tests: the plain text shapes, the two payload shapes
//! and the id handling when notes are appended.

use std::fs;
use std::path::Path;

use super::crypto::{CreateSettings, create, open};
use super::error::NotesError;
use super::export::{
    ExportCrypto, ExportKind, ImportOutcome, ImportPrep, LEGACY_EXPORT_PASSPHRASE, export_bytes,
    export_payload_all, export_payload_single, import_payload, is_encrypted_container,
    note_to_plain, open_export_candidates, open_export_typed, prepare_import, read_file_limited,
    render_all_export, render_note_export, write_export_file,
};
use super::format::MAX_FILE_BYTES;
use super::model::{MAX_NOTE_BODY_BYTES, NOTE_FORMAT_TEXT, Note, NotesData, new_note_id};
use super::session::NoteView;
use super::test_support::TempDir;
use crate::tools::vault::passphrase::normalize_passphrase;

fn note_view(id: &str, title: &str, body: &str) -> NoteView {
    NoteView {
        id: id.to_string(),
        title: title.to_string(),
        body: body.to_string(),
        styles: vec![],
        created: 1_700_000_000,
        modified: 1_700_000_100,
    }
}

const VALID_ID: &str = "0123456789abcdef0123456789abcdef";
const OTHER_ID: &str = "fedcba9876543210fedcba9876543210";

#[test]
fn oversized_combined_import_preserves_the_existing_notebook() {
    // JSON represents each NUL with six bytes. Two notes fit, three do not.
    let body = "\0".repeat(MAX_NOTE_BODY_BYTES);
    let mut target = NotesData::new_empty();
    target.add_note("first", &body, 1).unwrap();
    target.add_note("second", &body, 1).unwrap();
    let original_ids: Vec<_> = target.notes.iter().map(|note| note.id.clone()).collect();
    let incoming = vec![target.notes[0].clone()];
    assert_eq!(
        super::export::append_notes(&mut target, incoming),
        Err(NotesError::NotesTooLarge)
    );
    assert_eq!(target.notes.len(), 2);
    assert!(
        target
            .notes
            .iter()
            .zip(original_ids)
            .all(|(note, id)| note.id == id && note.body == body)
    );
}

#[test]
fn e1_note_to_plain_txt() {
    let note = note_view(VALID_ID, "Title", "Body");
    assert_eq!(note_to_plain(&note, "txt").unwrap(), "Title\n\nBody");
}

#[test]
fn e2_note_to_plain_md() {
    let note = note_view(VALID_ID, "Title", "Body");
    assert_eq!(note_to_plain(&note, "md").unwrap(), "# Title\n\nBody");
}

#[test]
fn e3_note_to_plain_invalid_format() {
    let note = note_view(VALID_ID, "Title", "Body");
    assert_eq!(
        note_to_plain(&note, "pdf").unwrap_err(),
        NotesError::DataInvalid
    );
}

#[test]
fn e4_export_payload_all_roundtrips() {
    let mut source = NotesData::new_empty();
    source.add_note("first", "body one", 10).unwrap();
    source.add_note("second", "body two", 20).unwrap();

    let bytes = export_payload_all(&source).unwrap();
    let mut target = NotesData::new_empty();
    assert_eq!(import_payload(&bytes, &mut target).unwrap(), 2);
    assert_eq!(target.notes.len(), 2);
    for index in 0..2 {
        assert_eq!(target.notes[index].id, source.notes[index].id);
        assert_eq!(target.notes[index].title, source.notes[index].title);
        assert_eq!(target.notes[index].body, source.notes[index].body);
        assert_eq!(target.notes[index].created, source.notes[index].created);
        assert_eq!(target.notes[index].modified, source.notes[index].modified);
    }
}

#[test]
fn e5_export_payload_single_roundtrips() {
    let note = note_view(VALID_ID, "Only", "The body");
    let bytes = export_payload_single(&note).unwrap();

    let mut target = NotesData::new_empty();
    assert_eq!(import_payload(&bytes, &mut target).unwrap(), 1);
    assert_eq!(target.notes.len(), 1);
    assert_eq!(target.notes[0].id, VALID_ID);
    assert_eq!(target.notes[0].title, "Only");
    assert_eq!(target.notes[0].body, "The body");
    assert_eq!(target.notes[0].created, 1_700_000_000);
    assert_eq!(target.notes[0].modified, 1_700_000_100);
}

#[test]
fn e6_import_regenerates_duplicate_id() {
    let mut target = NotesData::new_empty();
    target.add_note("first", "body one", 10).unwrap();
    let existing_id = target.notes[0].id.clone();

    let note = note_view(&existing_id, "second", "body two");
    let bytes = export_payload_single(&note).unwrap();
    assert_eq!(import_payload(&bytes, &mut target).unwrap(), 1);

    assert_eq!(target.notes.len(), 2);
    assert_ne!(target.notes[1].id, existing_id);
    assert_eq!(target.notes[1].id.len(), 32);
    assert_eq!(target.notes[1].title, "second");
    assert_eq!(target.notes[1].body, "body two");
    assert_eq!(target.notes[1].created, 1_700_000_000);
    assert_eq!(target.notes[1].modified, 1_700_000_100);
}

#[test]
fn e7_is_encrypted_container() {
    assert!(is_encrypted_container(b"ERXNOTES"));
    assert!(is_encrypted_container(b"ERXNOTES and more"));
    assert!(!is_encrypted_container(b"plain text"));
    assert!(!is_encrypted_container(b"ERXNOTE"));
    assert!(!is_encrypted_container(b""));
}

#[test]
fn e8_import_single_note_with_other_id_keeps_it() {
    let mut target = NotesData::new_empty();
    target.add_note("first", "body one", 10).unwrap();
    assert_ne!(target.notes[0].id, OTHER_ID);

    let note = note_view(OTHER_ID, "second", "body two");
    let bytes = export_payload_single(&note).unwrap();
    assert_eq!(import_payload(&bytes, &mut target).unwrap(), 1);
    assert_eq!(target.notes[1].id, OTHER_ID);
}

const R1_WORDS: &str = "alpha bravo charlie delta echo foxtrot";
const R1_OTHER: &str = "golf hotel india juliet kilo lima";

fn r1_data() -> NotesData {
    let mut data = NotesData::new_empty();
    data.notes.push(Note {
        id: new_note_id().unwrap(),
        title: "t".to_string(),
        body: "b".to_string(),
        format: NOTE_FORMAT_TEXT.to_string(),
        created: 1,
        modified: 1,
        pinned: false,
        styles: vec![],
    });
    data
}

#[test]
fn encrypted_pins_round_trip_with_colliding_ids() {
    let mut data = r1_data();
    data.version = 2;
    data.notes[0].pinned = true;
    data.add_note("second", "body", 2).unwrap();
    data.notes[1].pinned = true;
    let bytes = export_bytes(
        ExportKind::All(&data),
        R1_WORDS,
        &CreateSettings::for_tests(),
    )
    .unwrap();
    assert!(matches!(
        open_export_typed(&bytes, "wrong words").unwrap(),
        ImportOutcome::WrongPassphrase
    ));
    let ImportOutcome::Opened(notes) = open_export_typed(&bytes, R1_WORDS).unwrap() else {
        panic!("expected a readable backup");
    };
    assert_eq!(notes, data.notes);
    let mut target = data.clone();
    super::export::append_notes(&mut target, notes).unwrap();
    target.validate().unwrap();
    assert_ne!(target.notes[2].id, data.notes[0].id);
    assert!(target.notes.iter().all(|note| note.pinned));
    assert_eq!(target.notes[3].title, "second");
}

fn r1_new_export() -> Vec<u8> {
    let data = r1_data();
    export_bytes(
        ExportKind::All(&data),
        R1_WORDS,
        &CreateSettings::for_tests(),
    )
    .unwrap()
}

fn r1_legacy_file() -> Vec<u8> {
    let payload = export_payload_all(&r1_data()).unwrap();
    let words = normalize_passphrase(LEGACY_EXPORT_PASSPHRASE);
    let (file, _keys) = create(
        words.as_str(),
        &CreateSettings::for_tests(),
        payload.as_slice(),
    )
    .unwrap();
    file
}

#[test]
fn r1_user_passphrase_round_trip() {
    let file = r1_new_export();
    assert_eq!(&file[10..12], &[1u8, 0u8]);
    match open_export_candidates(&file, &[R1_WORDS]).unwrap() {
        ImportOutcome::Opened(notes) => assert_eq!(notes.len(), 1),
        other => panic!("unexpected outcome: {other:?}"),
    }
    match open_export_typed(&file, R1_WORDS).unwrap() {
        ImportOutcome::Opened(notes) => assert_eq!(notes.len(), 1),
        other => panic!("unexpected outcome: {other:?}"),
    }
}

#[test]
fn r1_wrong_passphrase_opens_nothing() {
    let file = r1_new_export();
    assert!(matches!(
        open_export_candidates(&file, &[R1_OTHER]).unwrap(),
        ImportOutcome::NeedsPassphrase
    ));
    assert!(matches!(
        open_export_typed(&file, R1_OTHER).unwrap(),
        ImportOutcome::WrongPassphrase
    ));
}

#[test]
fn r1_legacy_file_opens_via_legacy_constant() {
    let file = r1_legacy_file();
    assert_eq!(&file[10..12], &[0u8, 0u8]);
    match open_export_candidates(&file, &[]).unwrap() {
        ImportOutcome::LegacyOpened(notes) => assert_eq!(notes.len(), 1),
        other => panic!("unexpected outcome: {other:?}"),
    }
}

#[test]
fn r1_new_export_does_not_open_with_legacy_constant() {
    let file = r1_new_export();
    let legacy = normalize_passphrase(LEGACY_EXPORT_PASSPHRASE);
    assert!(open(&file, legacy.as_str()).is_err());
    assert!(matches!(
        open_export_candidates(&file, &[]).unwrap(),
        ImportOutcome::NeedsPassphrase
    ));
    assert!(matches!(
        open_export_typed(&file, legacy.as_str()).unwrap(),
        ImportOutcome::WrongPassphrase
    ));
}

#[test]
fn r1_flipping_the_flag_never_opens_a_file() {
    // New export with the flag cleared: commitment fails for every passphrase.
    let mut cleared = r1_new_export();
    cleared[10] = 0;
    assert!(matches!(
        open_export_candidates(&cleared, &[R1_WORDS]).unwrap(),
        ImportOutcome::NeedsPassphrase
    ));
    // Legacy file with the flag set: legacy words must not open it either.
    let mut flagged = r1_legacy_file();
    flagged[10] = 1;
    assert!(matches!(
        open_export_candidates(&flagged, &[]).unwrap(),
        ImportOutcome::NeedsPassphrase
    ));
    let legacy = normalize_passphrase(LEGACY_EXPORT_PASSPHRASE);
    assert!(matches!(
        open_export_typed(&flagged, legacy.as_str()).unwrap(),
        ImportOutcome::WrongPassphrase
    ));
}

#[test]
fn r1_unknown_flag_and_short_files_are_errors() {
    let mut file = r1_new_export();
    file[10] = 2;
    assert_eq!(
        open_export_candidates(&file, &[R1_WORDS]).unwrap_err(),
        NotesError::UnsupportedVersion
    );
    assert_eq!(
        open_export_candidates(&file[..100], &[]).unwrap_err(),
        NotesError::DamagedFile
    );
}

fn erxtmp_leftovers(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".erxtmp"))
        .collect()
}

#[test]
fn r3_render_plain_formats() {
    let note = note_view(VALID_ID, "Title", "Body");
    for format in ["txt", "md"] {
        let rendered = render_note_export(&note, format, None).unwrap();
        let expected = note_to_plain(&note, format).unwrap().into_bytes();
        assert_eq!(rendered.as_slice(), expected.as_slice());
    }
}

#[test]
fn r3_render_plain_rejects_crypto() {
    let note = note_view(VALID_ID, "Title", "Body");
    let settings = CreateSettings::for_tests();
    let crypto = ExportCrypto {
        words: R1_WORDS,
        settings: &settings,
    };
    assert_eq!(
        render_note_export(&note, "txt", Some(&crypto)).unwrap_err(),
        NotesError::DataInvalid
    );
}

#[test]
fn r3_render_erxnote_needs_crypto() {
    let note = note_view(VALID_ID, "Title", "Body");
    assert_eq!(
        render_note_export(&note, "erxnote", None).unwrap_err(),
        NotesError::DataInvalid
    );
}

#[test]
fn r3_render_unknown_format() {
    let note = note_view(VALID_ID, "Title", "Body");
    let settings = CreateSettings::for_tests();
    let crypto = ExportCrypto {
        words: R1_WORDS,
        settings: &settings,
    };
    assert_eq!(
        render_note_export(&note, "pdf", None).unwrap_err(),
        NotesError::DataInvalid
    );
    assert_eq!(
        render_note_export(&note, "pdf", Some(&crypto)).unwrap_err(),
        NotesError::DataInvalid
    );
}

#[test]
fn r3_render_erxnote_round_trip() {
    let note = note_view(VALID_ID, "Title", "Body");
    let settings = CreateSettings::for_tests();
    let crypto = ExportCrypto {
        words: R1_WORDS,
        settings: &settings,
    };
    let bytes = render_note_export(&note, "erxnote", Some(&crypto)).unwrap();

    match open_export_typed(bytes.as_slice(), R1_WORDS).unwrap() {
        ImportOutcome::Opened(notes) => {
            assert_eq!(notes.len(), 1);
            assert_eq!(notes[0].title, "Title");
            assert_eq!(notes[0].body, "Body");
        }
        other => panic!("unexpected outcome: {other:?}"),
    }
    assert!(matches!(
        open_export_candidates(bytes.as_slice(), &[]).unwrap(),
        ImportOutcome::NeedsPassphrase
    ));
    assert!(matches!(
        open_export_typed(bytes.as_slice(), R1_OTHER).unwrap(),
        ImportOutcome::WrongPassphrase
    ));

    let legacy = normalize_passphrase(LEGACY_EXPORT_PASSPHRASE);
    assert!(open(bytes.as_slice(), legacy.as_str()).is_err());
    assert!(matches!(
        open_export_typed(bytes.as_slice(), legacy.as_str()).unwrap(),
        ImportOutcome::WrongPassphrase
    ));
}

#[test]
fn r3_render_all_round_trip() {
    let mut data = NotesData::new_empty();
    data.add_note("first", "body one", 10).unwrap();
    data.add_note("second", "body two", 20).unwrap();
    let settings = CreateSettings::for_tests();
    let crypto = ExportCrypto {
        words: R1_WORDS,
        settings: &settings,
    };
    let bytes = render_all_export(&data, &crypto).unwrap();

    match open_export_typed(&bytes, R1_WORDS).unwrap() {
        ImportOutcome::Opened(notes) => assert_eq!(notes.len(), 2),
        other => panic!("unexpected outcome: {other:?}"),
    }
}

#[test]
fn r3_write_new_file() {
    let guard = TempDir::new();
    let path = guard.path.join("note.erxnote");
    let bytes = b"encoded bytes";

    write_export_file(&path, bytes).unwrap();
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert!(erxtmp_leftovers(&guard.path).is_empty());
}

#[test]
fn r3_write_replaces_existing() {
    let guard = TempDir::new();
    let path = guard.path.join("note.erxnote");
    fs::write(&path, b"old bytes").unwrap();
    let bytes = b"new bytes";

    write_export_file(&path, bytes).unwrap();
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert!(erxtmp_leftovers(&guard.path).is_empty());
}

#[test]
fn r3_write_target_is_directory() {
    let guard = TempDir::new();
    let target = guard.path.join("folder");
    fs::create_dir(&target).unwrap();

    assert_eq!(
        write_export_file(&target, b"bytes").unwrap_err(),
        NotesError::Io
    );
    assert!(erxtmp_leftovers(&guard.path).is_empty());
    assert!(target.is_dir());
}

#[test]
fn r3_write_missing_parent() {
    let guard = TempDir::new();
    let folder = guard.path.join("missing");
    let target = folder.join("note.erxnote");

    assert_eq!(
        write_export_file(&target, b"bytes").unwrap_err(),
        NotesError::Io
    );
    assert!(!folder.exists());
}

#[test]
fn r3_write_empty_path() {
    assert_eq!(
        write_export_file(Path::new(""), b"bytes").unwrap_err(),
        NotesError::Io
    );
}

#[test]
fn r4_read_limited_ok() {
    let guard = TempDir::new();
    let path = guard.path.join("ten.bin");
    fs::write(&path, b"0123456789").unwrap();
    assert_eq!(read_file_limited(&path, 10).unwrap(), b"0123456789");

    let empty = guard.path.join("empty.bin");
    fs::write(&empty, b"").unwrap();
    assert_eq!(read_file_limited(&empty, 10).unwrap(), Vec::<u8>::new());
}

#[test]
fn r4_read_limited_too_large() {
    let guard = TempDir::new();
    let path = guard.path.join("eleven.bin");
    fs::write(&path, b"0123456789a").unwrap();
    assert_eq!(
        read_file_limited(&path, 10).unwrap_err(),
        NotesError::FileTooLarge
    );
}

#[test]
fn r4_read_limited_not_a_file() {
    let guard = TempDir::new();
    let folder = guard.path.join("folder");
    fs::create_dir(&folder).unwrap();
    assert_eq!(read_file_limited(&folder, 10).unwrap_err(), NotesError::Io);

    let missing = guard.path.join("missing.bin");
    assert_eq!(read_file_limited(&missing, 10).unwrap_err(), NotesError::Io);
}

#[test]
fn r4_prepare_legacy_file() {
    let mut data = NotesData::new_empty();
    data.add_note("first", "body one", 10).unwrap();
    data.add_note("second", "body two", 20).unwrap();
    let payload = export_payload_all(&data).unwrap();
    let words = normalize_passphrase(LEGACY_EXPORT_PASSPHRASE);
    let (file, _keys) = create(
        words.as_str(),
        &CreateSettings::for_tests(),
        payload.as_slice(),
    )
    .unwrap();

    match prepare_import(file, "picked", 0, MAX_FILE_BYTES, MAX_NOTE_BODY_BYTES).unwrap() {
        ImportPrep::Ready { notes, legacy } => {
            assert!(legacy);
            assert_eq!(notes.len(), 2);
            assert_eq!(notes[0].title, "first");
            assert_eq!(notes[1].title, "second");
        }
        other => panic!("unexpected prep: {other:?}"),
    }
}

#[test]
fn r4_prepare_user_file_needs_passphrase() {
    let file = r1_new_export();
    let returned = match prepare_import(
        file.clone(),
        "picked",
        0,
        MAX_FILE_BYTES,
        MAX_NOTE_BODY_BYTES,
    )
    .unwrap()
    {
        ImportPrep::NeedsPassphrase(bytes) => bytes,
        other => panic!("unexpected prep: {other:?}"),
    };
    assert_eq!(returned, file);
}

#[test]
fn r4_prepare_plain_text() {
    match prepare_import(
        b"hello".to_vec(),
        "My title",
        1234,
        MAX_FILE_BYTES,
        MAX_NOTE_BODY_BYTES,
    )
    .unwrap()
    {
        ImportPrep::Ready { notes, legacy } => {
            assert!(!legacy);
            assert_eq!(notes.len(), 1);
            assert_eq!(notes[0].title, "My title");
            assert_eq!(notes[0].body, "hello");
            assert_eq!(notes[0].format, NOTE_FORMAT_TEXT);
            assert_eq!(notes[0].created, 1234);
            assert_eq!(notes[0].modified, 1234);
            assert!(!notes[0].id.is_empty());
        }
        other => panic!("unexpected prep: {other:?}"),
    }

    match prepare_import(
        b"hello".to_vec(),
        "",
        1234,
        MAX_FILE_BYTES,
        MAX_NOTE_BODY_BYTES,
    )
    .unwrap()
    {
        ImportPrep::Ready { notes, legacy } => {
            assert!(!legacy);
            assert_eq!(notes.len(), 1);
            assert_eq!(notes[0].title, "Imported note");
        }
        other => panic!("unexpected prep: {other:?}"),
    }
}

#[test]
fn r4_prepare_text_limit() {
    assert!(prepare_import(b"0123456789".to_vec(), "title", 0, MAX_FILE_BYTES, 10,).is_ok());
    assert_eq!(
        prepare_import(b"0123456789a".to_vec(), "title", 0, MAX_FILE_BYTES, 10).unwrap_err(),
        NotesError::NoteTooLarge
    );
}

#[test]
fn r4_prepare_encrypted_limit() {
    let file = r1_legacy_file();
    let length = file.len();
    assert!(prepare_import(file.clone(), "picked", 0, length, MAX_NOTE_BODY_BYTES,).is_ok());
    assert_eq!(
        prepare_import(file, "picked", 0, length - 1, MAX_NOTE_BODY_BYTES).unwrap_err(),
        NotesError::FileTooLarge
    );
}

#[test]
fn r4_prepare_invalid_utf8() {
    assert_eq!(
        prepare_import(
            vec![0xff, 0xfe, 0xfd],
            "title",
            0,
            MAX_FILE_BYTES,
            MAX_NOTE_BODY_BYTES,
        )
        .unwrap_err(),
        NotesError::DataInvalid
    );
}

#[test]
fn r4_prepare_damaged_container() {
    let file = r1_legacy_file();
    assert!(is_encrypted_container(&file[..100]));
    let expected = open_export_candidates(&file[..100], &[]).unwrap_err();
    assert_eq!(
        prepare_import(
            file[..100].to_vec(),
            "picked",
            0,
            MAX_FILE_BYTES,
            MAX_NOTE_BODY_BYTES,
        )
        .unwrap_err(),
        expected
    );
    assert_eq!(expected, NotesError::DamagedFile);
}

#[test]
fn r4_prepare_wrong_flag_file_needs_passphrase() {
    let file = r1_new_export();
    let bytes =
        match prepare_import(file, "picked", 0, MAX_FILE_BYTES, MAX_NOTE_BODY_BYTES).unwrap() {
            ImportPrep::NeedsPassphrase(bytes) => bytes,
            other => panic!("unexpected prep: {other:?}"),
        };
    match open_export_typed(&bytes, R1_WORDS).unwrap() {
        ImportOutcome::Opened(notes) => assert_eq!(notes.len(), 1),
        other => panic!("unexpected outcome: {other:?}"),
    }
    assert!(matches!(
        open_export_typed(&bytes, R1_OTHER).unwrap(),
        ImportOutcome::WrongPassphrase
    ));
}

#[test]
fn r4_prepare_no_secret_in_debug() {
    let printed = format!("{:?}", ImportPrep::NeedsPassphrase(vec![1, 2, 3]));
    for word in R1_WORDS.split(' ') {
        assert!(!printed.contains(word));
    }
}

#[test]
fn rich_text_round_trips_in_single_and_full_encrypted_exports() {
    let mut view = note_view(VALID_ID, "Example", "سلام 🙂\nitem");
    view.styles = serde_json::from_str(
        r##"[
        {"line":0,"kind":"heading","align":"right","runs":[
            {"from":0,"to":4,"bold":true,"italic":true,"color":"violet","size":20},
            {"from":5,"to":7,"underline":true,"strike":true,"highlight":"green"}]},
        {"line":1,"kind":"bullet","align":"auto","runs":[
            {"from":0,"to":4,"color":"#124Abc","highlight":"#44efdc"}]}
    ]"##,
    )
    .unwrap();
    let mut data = NotesData::new_empty();
    import_payload(&export_payload_single(&view).unwrap(), &mut data).unwrap();
    assert_eq!(data.version, 3);
    for kind in [ExportKind::Single(&view), ExportKind::All(&data)] {
        let bytes = export_bytes(kind, R1_WORDS, &CreateSettings::for_tests()).unwrap();
        let ImportOutcome::Opened(notes) = open_export_typed(&bytes, R1_WORDS).unwrap() else {
            panic!("expected a rich-text note");
        };
        assert_eq!(notes[0].styles, view.styles);
        assert_eq!(notes[0].body, view.body);
    }
    view.styles[1].runs[0].color = Some("#12345z".into());
    assert!(import_payload(&export_payload_single(&view).unwrap(), &mut data).is_err());
    view.styles[1].runs[0].color = None;
    for (from, to) in [(5, 6), (3, 7), (5, 8), (7, 7)] {
        let run = &mut view.styles[0].runs[1];
        run.from = from;
        run.to = to;
        assert!(import_payload(&export_payload_single(&view).unwrap(), &mut data).is_err());
    }
    assert_eq!(data.notes.len(), 1);
}

#[test]
fn formatted_lines_survive_encrypted_exports_and_render_as_text() {
    use super::model::{Alignment, LineKind, LineStyle};
    let mut view = note_view(VALID_ID, "Example", "one\ntwo\nthree\nfour\nend");
    view.styles = [
        LineKind::Check,
        LineKind::Done,
        LineKind::Number,
        LineKind::Number,
    ]
    .into_iter()
    .enumerate()
    .map(|(line, kind)| LineStyle {
        runs: vec![],
        line,
        kind,
        align: if line == 0 {
            Alignment::Right
        } else {
            Alignment::Left
        },
    })
    .collect();
    for format in ["txt", "md"] {
        assert!(
            note_to_plain(&view, format)
                .unwrap()
                .ends_with("- [ ] one\n- [x] two\n1. three\n2. four\nend")
        );
    }
    let mut data = NotesData::new_empty();
    import_payload(&export_payload_single(&view).unwrap(), &mut data).unwrap();
    assert_eq!(data.version, 2);
    for kind in [ExportKind::Single(&view), ExportKind::All(&data)] {
        let bytes = export_bytes(kind, R1_WORDS, &CreateSettings::for_tests()).unwrap();
        assert!(matches!(
            open_export_typed(&bytes, "incorrect").unwrap(),
            ImportOutcome::WrongPassphrase
        ));
        let ImportOutcome::Opened(notes) = open_export_typed(&bytes, R1_WORDS).unwrap() else {
            panic!("expected a formatted note");
        };
        assert_eq!(notes[0].styles, view.styles);
        assert_eq!(notes[0].body, view.body);
    }
    view.styles[1].line = 0;
    assert!(import_payload(&export_payload_single(&view).unwrap(), &mut data).is_err());
    assert_eq!(data.notes.len(), 1);
}
