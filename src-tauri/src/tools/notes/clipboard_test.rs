//! Tests of the clipboard module. The pure logic runs against a fake
//! clipboard. Run the ignored Win32 tests sequentially with disposable data.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW,
};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;

use super::clipboard::{
    CLEAR_AFTER, ClearDecision, ClearPlan, ClearResult, ClipboardApi, ClipboardCore,
    ClipboardError, CopyId, CopySource, MARKER_FORMAT_NAMES, MAX_TEXT_BYTES, OPEN_ATTEMPTS,
    OPEN_DELAY, POLL_INTERVAL, PollOutcome, WinClipboard, decide, encode_text,
    error_to_command_error,
};
use super::commands::NotesCommandError;
use super::webprofile::random_hex;

/// One call the fake clipboard saw.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Call {
    Write(Vec<u16>),
    Sequence,
    Clear,
}

/// What the fake clipboard returns and what it saw.
#[derive(Default)]
struct FakeState {
    calls: Vec<Call>,
    sequence: u32,
    write_error: Option<ClipboardError>,
    clear_error: Option<ClipboardError>,
}

/// A clipboard that records calls instead of touching Windows.
struct FakeApi {
    state: Arc<Mutex<FakeState>>,
}

impl ClipboardApi for FakeApi {
    fn write_text(&mut self, utf16: &[u16]) -> Result<u32, ClipboardError> {
        let mut state = self.state.lock().unwrap();
        state.calls.push(Call::Write(utf16.to_vec()));
        match state.write_error {
            Some(error) => Err(error),
            None => Ok(state.sequence),
        }
    }

    fn current_sequence(&mut self) -> u32 {
        let mut state = self.state.lock().unwrap();
        state.calls.push(Call::Sequence);
        state.sequence
    }

    fn clear(&mut self, sequence: u32) -> Result<ClearResult, ClipboardError> {
        let mut state = self.state.lock().unwrap();
        if sequence != state.sequence {
            return Ok(ClearResult::Replaced);
        }
        state.calls.push(Call::Clear);
        match state.clear_error {
            Some(error) => Err(error),
            None => Ok(ClearResult::Cleared),
        }
    }
}

/// Builds a core with a fake clipboard that reports `sequence`.
fn fake(sequence: u32) -> (Arc<Mutex<FakeState>>, ClipboardCore) {
    let state = Arc::new(Mutex::new(FakeState {
        sequence,
        ..FakeState::default()
    }));
    let api = FakeApi {
        state: Arc::clone(&state),
    };
    (state, ClipboardCore::new(Box::new(api)))
}

/// Counts the writes the fake saw.
fn writes(state: &Arc<Mutex<FakeState>>) -> Vec<Vec<u16>> {
    state
        .lock()
        .unwrap()
        .calls
        .iter()
        .filter_map(|call| match call {
            Call::Write(units) => Some(units.clone()),
            _ => None,
        })
        .collect()
}

/// Counts the clears the fake saw.
fn clears(state: &Arc<Mutex<FakeState>>) -> usize {
    state
        .lock()
        .unwrap()
        .calls
        .iter()
        .filter(|call| matches!(call, Call::Clear))
        .count()
}

/// Sets the sequence number the fake reports next.
fn set_sequence(state: &Arc<Mutex<FakeState>>, sequence: u32) {
    state.lock().unwrap().sequence = sequence;
}

#[test]
fn c1_encode_basic() {
    assert_eq!(&*encode_text("abc").unwrap(), &[97, 98, 99, 0]);

    let persian = "می‌خواهم";
    let mut expected: Vec<u16> = persian.encode_utf16().collect();
    expected.push(0);
    assert_eq!(&*encode_text(persian).unwrap(), expected.as_slice());

    assert_eq!(&*encode_text("😀").unwrap(), &[0xD83D, 0xDE00, 0]);
}

#[test]
fn c2_encode_rejects() {
    assert_eq!(encode_text(""), Err(ClipboardError::InvalidText));
    assert_eq!(encode_text("a\0b"), Err(ClipboardError::InvalidText));

    let biggest = "a".repeat(MAX_TEXT_BYTES);
    let encoded = encode_text(&biggest).unwrap();
    assert_eq!(encoded.len(), MAX_TEXT_BYTES + 1);
    assert_eq!(*encoded.last().unwrap(), 0);

    let too_big = "a".repeat(MAX_TEXT_BYTES + 1);
    assert_eq!(encode_text(&too_big), Err(ClipboardError::InvalidText));
}

#[test]
fn c3_decide_table() {
    let t0 = Instant::now();
    let plan = ClearPlan {
        id: CopyId {
            source: CopySource::NotesText,
            serial: 1,
        },
        sequence: 7,
        deadline: t0 + CLEAR_AFTER,
    };

    assert_eq!(
        decide(&plan, t0 + Duration::from_secs(29), 7),
        ClearDecision::Wait
    );
    assert_eq!(decide(&plan, t0 + CLEAR_AFTER, 7), ClearDecision::Clear);
    assert_eq!(
        decide(&plan, t0 + Duration::from_secs(31), 7),
        ClearDecision::Clear
    );
    assert_eq!(
        decide(&plan, t0 + Duration::from_secs(29), 8),
        ClearDecision::Forget
    );
    assert_eq!(
        decide(&plan, t0 + Duration::from_secs(31), 8),
        ClearDecision::Forget
    );
}

#[test]
fn c4_copy_sets_plan() {
    let t0 = Instant::now();
    let (state, mut core) = fake(7);

    core.copy_from(CopySource::NotesText, "abc", t0).unwrap();
    assert_eq!(writes(&state), vec![vec![97, 98, 99, 0]]);

    assert_eq!(
        core.poll(t0 + Duration::from_secs(29)),
        PollOutcome::Waiting
    );
    assert_eq!(clears(&state), 0);

    assert_eq!(core.poll(t0 + CLEAR_AFTER), PollOutcome::Cleared);
    assert_eq!(clears(&state), 1);
}

#[test]
fn c5_poll_flow() {
    let t0 = Instant::now();

    let (state, mut core) = fake(7);
    assert_eq!(core.poll(t0), PollOutcome::Idle);
    assert!(state.lock().unwrap().calls.is_empty());

    core.copy_from(CopySource::NotesText, "abc", t0).unwrap();
    assert_eq!(core.poll(t0 + CLEAR_AFTER), PollOutcome::Cleared);
    let calls_after_clear = state.lock().unwrap().calls.len();
    assert_eq!(
        core.poll(t0 + CLEAR_AFTER + POLL_INTERVAL),
        PollOutcome::Idle
    );
    assert_eq!(state.lock().unwrap().calls.len(), calls_after_clear);
    assert_eq!(clears(&state), 1);

    let (state, mut core) = fake(7);
    core.copy_from(CopySource::NotesText, "abc", t0).unwrap();
    set_sequence(&state, 8);
    assert_eq!(core.poll(t0 + Duration::from_secs(5)), PollOutcome::Forgot);
    assert_eq!(clears(&state), 0);
    assert_eq!(core.poll(t0 + Duration::from_secs(6)), PollOutcome::Idle);
}

#[test]
fn c6_second_copy_replaces_plan() {
    let t0 = Instant::now();
    let (state, mut core) = fake(7);

    core.copy_from(CopySource::NotesText, "abc", t0).unwrap();
    set_sequence(&state, 9);
    core.copy_from(CopySource::NotesText, "xyz", t0 + Duration::from_secs(20))
        .unwrap();

    assert_eq!(
        core.poll(t0 + Duration::from_secs(30)),
        PollOutcome::Waiting
    );
    assert_eq!(clears(&state), 0);
    assert_eq!(
        core.poll(t0 + Duration::from_secs(50)),
        PollOutcome::Cleared
    );
}

#[test]
fn c7_failed_write_keeps_old_plan() {
    let t0 = Instant::now();
    let (state, mut core) = fake(7);

    core.copy_from(CopySource::NotesText, "abc", t0).unwrap();
    state.lock().unwrap().write_error = Some(ClipboardError::Busy);
    assert_eq!(
        core.copy_from(CopySource::NotesText, "xyz", t0 + Duration::from_secs(1)),
        Err(ClipboardError::Busy)
    );
    assert_eq!(core.poll(t0 + CLEAR_AFTER), PollOutcome::Cleared);

    let (state, mut core) = fake(7);
    assert_eq!(
        core.copy_from(CopySource::NotesText, "", t0),
        Err(ClipboardError::InvalidText)
    );
    assert!(state.lock().unwrap().calls.is_empty());
}

#[test]
fn c8_clear_failure_keeps_plan() {
    let t0 = Instant::now();
    let (state, mut core) = fake(7);

    core.copy_from(CopySource::NotesText, "abc", t0).unwrap();
    state.lock().unwrap().clear_error = Some(ClipboardError::Failed);
    assert_eq!(core.poll(t0 + CLEAR_AFTER), PollOutcome::ClearFailed);
    assert_eq!(clears(&state), 1);

    state.lock().unwrap().clear_error = None;
    assert_eq!(
        core.poll(t0 + CLEAR_AFTER + POLL_INTERVAL),
        PollOutcome::Cleared
    );
    assert_eq!(clears(&state), 2);
}

#[test]
fn c9_clear_now() {
    let t0 = Instant::now();
    let (state, mut core) = fake(7);
    let old = core
        .copy_from(CopySource::VaultPassphrase, "abc", t0)
        .unwrap();
    let current = core.copy_from(CopySource::NotesText, "xyz", t0).unwrap();
    assert_eq!(core.clear_now(old), PollOutcome::Forgot);
    assert_eq!(clears(&state), 0);
    state.lock().unwrap().clear_error = Some(ClipboardError::Busy);
    assert_eq!(core.clear_now(current), PollOutcome::ClearFailed);
    state.lock().unwrap().clear_error = None;
    assert_eq!(
        core.poll(Instant::now() + POLL_INTERVAL),
        PollOutcome::Cleared
    );
    assert_eq!(clears(&state), 2);
    assert_eq!(core.clear_now(current), PollOutcome::Idle);
}

#[test]
fn shutdown_is_bounded_and_rechecks_ownership() {
    let (state, mut core) = fake(7);
    core.copy_from(CopySource::NotesText, "abc", Instant::now())
        .unwrap();
    state.lock().unwrap().clear_error = Some(ClipboardError::Busy);
    assert_eq!(core.shutdown(), PollOutcome::ClearFailed);
    assert_eq!(clears(&state), 3);
    set_sequence(&state, 9);
    assert_eq!(core.shutdown(), PollOutcome::Forgot);
    assert_eq!(clears(&state), 3);
}

#[test]
fn c10_constants() {
    assert_eq!(CLEAR_AFTER, Duration::from_secs(30));
    assert_eq!(OPEN_ATTEMPTS, 10);
    assert_eq!(OPEN_DELAY, Duration::from_millis(20));
    assert_eq!(POLL_INTERVAL, Duration::from_secs(1));
    assert_eq!(MAX_TEXT_BYTES, 4_194_304);
    assert_eq!(
        MARKER_FORMAT_NAMES,
        [
            "CanIncludeInClipboardHistory",
            "CanUploadToCloudClipboard",
            "ExcludeClipboardContentFromMonitorProcessing",
        ]
    );
}

#[test]
fn c11_error_mapping() {
    let cases = [
        (
            ClipboardError::Unavailable,
            "clipboard_unavailable",
            "Automatic clipboard cleanup is unavailable. Restart the app and try again.",
        ),
        (
            ClipboardError::InvalidText,
            "clipboard_invalid_text",
            "There is no valid text to copy.",
        ),
        (
            ClipboardError::Busy,
            "clipboard_busy",
            "The clipboard is in use by another program. Try again.",
        ),
        (
            ClipboardError::Failed,
            "clipboard_failed",
            "Could not copy to the clipboard.",
        ),
    ];

    for (error, code, message) in cases {
        let mapped = error_to_command_error(error);
        assert_eq!(
            mapped,
            NotesCommandError {
                code: code.to_string(),
                message: message.to_string(),
            }
        );
        assert!(mapped.code.starts_with("clipboard_"));
        assert!(!mapped.code.is_empty());
        assert!(
            mapped
                .code
                .chars()
                .all(|c| c.is_ascii_lowercase() || c == '_')
        );
    }

    assert_ne!(
        error_to_command_error(ClipboardError::InvalidText).code,
        error_to_command_error(ClipboardError::Busy).code
    );
    assert_ne!(
        error_to_command_error(ClipboardError::Busy).code,
        error_to_command_error(ClipboardError::Failed).code
    );
    assert_ne!(
        error_to_command_error(ClipboardError::InvalidText).code,
        error_to_command_error(ClipboardError::Failed).code
    );
}

fn body_of(source: &str, signature: &str, closing: &str) -> String {
    // Sources may be checked out with CRLF (git core.autocrlf=true on Windows).
    let source = source.replace("\r\n", "\n");
    let start = source
        .find(signature)
        .unwrap_or_else(|| panic!("signature not found: {signature}"));
    let rest = &source[start..];
    let end = rest
        .find(closing)
        .unwrap_or_else(|| panic!("closing not found for signature: {signature}"));
    rest[..end + closing.len()].to_string()
}

#[test]
fn input_copy_is_scoped_to_the_calling_window() {
    use super::clipboard::input_source;
    assert_eq!(input_source("main"), Some(CopySource::VaultInput));
    assert_eq!(input_source("notes"), Some(CopySource::NotesInput));
    assert_eq!(input_source("other"), None);
    assert_eq!(input_source(""), None);
}

#[test]
fn c12_source_scan_clipboard() {
    let source = include_str!("clipboard.rs");
    assert_eq!(source.matches("#[tauri::command").count(), 6);
    assert_eq!(source.matches("pub async fn notes_copy_text(").count(), 1);
    assert_eq!(source.matches("pub async fn notes_copy_words(").count(), 1);
    assert_eq!(
        source
            .matches("pub async fn notes_export_copy_words(")
            .count(),
        1
    );
    assert_eq!(source.matches("export_words_for_copy()").count(), 1);
    assert_eq!(
        source.matches("check_window_label(window.label())").count(),
        3
    );
    assert_eq!(source.matches("status().unlocked").count(), 1);
    assert_eq!(source.matches("words_text()").count(), 1);
    assert_eq!(source.matches(".copy_protected(").count(), 4);
    assert!(source.matches("EmptyClipboard()").count() >= 3);
    for name in MARKER_FORMAT_NAMES {
        assert_eq!(source.matches(name).count(), 1);
    }
    assert!(source.matches("CF_UNICODETEXT").count() >= 1);
    assert!(source.matches("CloseClipboard()").count() >= 3);
}

#[test]
fn c13_source_scan_lib_and_commands() {
    let lib = include_str!("../../lib.rs");
    assert_eq!(
        lib.matches("tools::notes::clipboard::copy_passphrase_selection,")
            .count(),
        1
    );
    assert_eq!(
        lib.matches("tools::notes::clipboard::notes_copy_text,")
            .count(),
        1
    );
    assert_eq!(
        lib.matches("tools::notes::clipboard::notes_copy_words,")
            .count(),
        1
    );
    assert_eq!(
        lib.matches("tools::notes::clipboard::notes_export_copy_words,")
            .count(),
        1
    );
    assert_eq!(
        lib.matches(".manage(tools::notes::clipboard::NotesClipboardState::default())")
            .count(),
        1
    );
    assert_eq!(lib.matches("tools::notes::clipboard::init(").count(), 1);
    assert_eq!(lib.matches("tools::notes::clipboard::on_exit(").count(), 1);

    let commands = include_str!("commands.rs");
    assert_eq!(
        commands
            .matches("pub(crate) fn shared(&self) -> Arc<NotesShared>")
            .count(),
        1
    );
    assert_eq!(commands.matches("#[tauri::command").count(), 33);
}

/// Opens the clipboard for reading, with the same retry as the module.
fn open_for_read() -> bool {
    for attempt in 0..OPEN_ATTEMPTS {
        // SAFETY: a null owner window asks for the clipboard without an owner.
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
            return true;
        }
        if attempt + 1 < OPEN_ATTEMPTS {
            std::thread::sleep(OPEN_DELAY);
        }
    }
    false
}

/// Compare only the expected bytes, even if a foreign application replaced the data.
fn clipboard_matches(format: u32, expected: &[u8]) -> bool {
    assert!(open_for_read());
    // SAFETY: the clipboard stays open while we check the size and lock the handle.
    unsafe {
        let handle = GetClipboardData(format);
        let matches = if handle.is_null() || GlobalSize(handle) < expected.len() {
            false
        } else {
            let pointer = GlobalLock(handle);
            if pointer.is_null() {
                false
            } else {
                let equal =
                    std::slice::from_raw_parts(pointer.cast::<u8>(), expected.len()) == expected;
                GlobalUnlock(handle);
                equal
            }
        };
        CloseClipboard();
        matches
    }
}

fn text_matches(text: &str) -> bool {
    let expected: Vec<u8> = text
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    clipboard_matches(CF_UNICODETEXT as u32, &expected)
}

#[test]
#[ignore = "uses the real Windows clipboard"]
fn c14_real_clipboard_roundtrip() {
    let text = format!("ERX-CLIPBOARD-TEST-{}", random_hex(8).unwrap());
    let utf16 = encode_text(&text).unwrap();

    let mut clipboard = WinClipboard::default();
    let sequence = clipboard.write_text(&utf16).unwrap();
    assert_ne!(sequence, 0);
    assert_eq!(clipboard.current_sequence(), sequence);

    assert!(text_matches(&text));

    for name in MARKER_FORMAT_NAMES {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: `wide` is a valid null-terminated UTF-16 string.
        let id = unsafe { RegisterClipboardFormatW(wide.as_ptr()) };
        assert_ne!(id, 0);
        // SAFETY: no pointers, reads the clipboard state.
        assert_ne!(unsafe { IsClipboardFormatAvailable(id) }, 0);
        assert!(clipboard_matches(id, &0u32.to_le_bytes()));
    }

    assert_eq!(
        clipboard.clear(sequence.wrapping_add(1)),
        Ok(ClearResult::Replaced)
    );
    assert!(text_matches(&text));
    let sequence = clipboard.write_text(&utf16).unwrap();
    assert_eq!(clipboard.clear(sequence), Ok(ClearResult::Cleared));
    // SAFETY: no pointers, reads the clipboard state.
    assert_eq!(
        unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT as u32) },
        0
    );

    let mut next_copy = WinClipboard::default();
    clipboard
        .write_text(&encode_text("first clipboard test").unwrap())
        .unwrap();
    let replacement = next_copy
        .write_text(&encode_text("new clipboard test").unwrap())
        .unwrap();
    assert_eq!(clipboard.clear(replacement), Ok(ClearResult::Replaced));
    assert!(text_matches("new clipboard test"));
    assert_eq!(next_copy.clear(replacement), Ok(ClearResult::Cleared));
}

// The number must be read after the close: the real test c14 saw 94 before
// the close and 97 after it, so a number read earlier would never match a
// later read and the 30 s clear would never happen.
#[test]
fn c15_sequence_read_after_close() {
    let body = body_of(
        include_str!("clipboard.rs"),
        "fn write_text(&mut self, utf16: &[u16]) -> Result<u32, ClipboardError> {",
        "\n    }\n",
    );
    let read = body.find("GetClipboardSequenceNumber()").unwrap();
    let close = body.rfind("CloseClipboard()").unwrap();
    assert!(read > close);
    assert_eq!(body.matches("GetClipboardSequenceNumber()").count(), 1);
}

fn worker_copy(
    service: &super::clipboard::NotesClipboardState,
    text: &str,
) -> Result<u64, NotesCommandError> {
    tauri::async_runtime::block_on(service.copy_protected(
        CopySource::NotesText,
        zeroize::Zeroizing::new(text.to_owned()),
    ))
}

#[test]
fn worker_rejects_writes_before_start_and_after_shutdown() {
    let service = super::clipboard::NotesClipboardState::default();
    let (state, core) = fake(7);
    assert_eq!(
        worker_copy(&service, "abc").unwrap_err().code,
        "clipboard_unavailable"
    );
    service.start(core).unwrap();
    worker_copy(&service, "xyz").unwrap();
    assert_eq!(service.stop(), PollOutcome::Cleared);
    assert_eq!(
        worker_copy(&service, "abc").unwrap_err().code,
        "clipboard_unavailable"
    );
    assert_eq!(writes(&state).len(), 1);
    assert_eq!(clears(&state), 1);
}

#[test]
fn delayed_cleanup_cannot_delete_a_newer_copy_from_the_same_source() {
    let (state, mut core) = fake(7);
    let old = core
        .copy_from(CopySource::NotesText, "first", Instant::now())
        .unwrap();
    state.lock().unwrap().clear_error = Some(ClipboardError::Busy);
    assert_eq!(core.clear_now(old), PollOutcome::ClearFailed);
    state.lock().unwrap().clear_error = None;
    let new = core
        .copy_from(CopySource::NotesText, "second", Instant::now())
        .unwrap();
    assert_ne!(old, new);
    assert_eq!(core.clear_now(old), PollOutcome::Forgot);
    assert_eq!(core.poll(Instant::now()), PollOutcome::Waiting);
    assert_eq!(core.clear_now(new), PollOutcome::Cleared);
    assert_eq!(clears(&state), 2);
}

#[test]
#[ignore = "uses the real Windows clipboard for over 30 seconds"]
fn real_worker_expiry() {
    let service = super::clipboard::NotesClipboardState::default();
    service.start(ClipboardCore::default()).unwrap();
    let text = format!("ERX-test-{}", random_hex(8).unwrap());
    worker_copy(&service, &text).unwrap();
    let start = Instant::now();
    assert!(text_matches(&text));
    std::thread::sleep(CLEAR_AFTER - POLL_INTERVAL);
    assert!(text_matches(&text));
    // SAFETY: querying a standard format requires no pointers.
    while unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT as u32) } != 0 {
        assert!(start.elapsed() < CLEAR_AFTER + 3 * POLL_INTERVAL);
        std::thread::sleep(OPEN_DELAY);
    }
    assert_eq!(service.stop(), PollOutcome::Idle);
}

#[test]
fn flow_cleanup_is_scoped_to_the_owning_window_and_operation() {
    use super::clipboard::{NotesClipboardState, Scope};
    use CopySource::*;
    for (scope, source, matches) in [
        (Scope::Vault, VaultInput, true),
        (Scope::Vault, NotesText, false),
        (Scope::Encrypt, VaultPassphrase, true),
        (Scope::Encrypt, VaultInput, false),
        (Scope::Decrypt, VaultInput, true),
        (Scope::Decrypt, VaultPassphrase, false),
        (Scope::Notes, VaultPassphrase, false),
        (Scope::Notes, NotesText, true),
        (Scope::Notes, ImportInput, true),
        (Scope::Notebook, NotesPassphrase, true),
        (Scope::Notebook, NotesInput, true),
        (Scope::Notebook, NotesText, false),
        (Scope::Export, NotesExportOrBackup, true),
        (Scope::Export, NotesPassphrase, false),
        (Scope::Import, ImportInput, true),
        (Scope::Import, NotesExportOrBackup, false),
    ] {
        let service = NotesClipboardState::default();
        let (state, core) = fake(7);
        service.start(core).unwrap();
        let pending = service.copy_protected(source, zeroize::Zeroizing::new("fixture".to_owned()));
        service.clear_through(scope, service.watermark());
        tauri::async_runtime::block_on(pending).unwrap();
        // Shutdown reports Idle only when the early request already cleared the plan.
        assert_eq!(
            service.stop(),
            if matches {
                PollOutcome::Idle
            } else {
                PollOutcome::Cleared
            }
        );
        assert_eq!(clears(&state), 1);
    }
}

#[test]
fn completion_preserves_newer_internal_and_external_copies() {
    use super::clipboard::{NotesClipboardState, Scope};
    for external in [false, true] {
        let service = NotesClipboardState::default();
        let (state, core) = fake(7);
        service.start(core).unwrap();
        worker_copy(&service, "first").unwrap();
        let through = service.watermark();
        if external {
            state.lock().unwrap().sequence += 1;
        } else {
            worker_copy(&service, "second").unwrap();
        }
        service.clear_through(Scope::Notes, through);
        assert_eq!(
            service.stop(),
            if external {
                PollOutcome::Idle
            } else {
                PollOutcome::Cleared
            }
        );
        assert_eq!(clears(&state), usize::from(!external));
    }
}

#[test]
#[ignore = "uses the real Windows clipboard"]
fn real_worker_session_cleanup() {
    use super::clipboard::{NotesClipboardState, Scope};
    let service = NotesClipboardState::default();
    service.start(ClipboardCore::default()).unwrap();
    let text = format!("ERX-test-{}", random_hex(8).unwrap());
    worker_copy(&service, &text).unwrap();
    let through = service.watermark();
    service.clear_through(Scope::Vault, through);
    assert!(text_matches(&text));
    service.clear_through(Scope::Notes, through);
    let start = Instant::now();
    while unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT as u32) } != 0 {
        assert!(start.elapsed() < 2 * POLL_INTERVAL);
        std::thread::sleep(OPEN_DELAY);
    }
    assert_eq!(service.stop(), PollOutcome::Idle);
}

#[test]
fn paste_requires_exact_current_copy_and_ignores_duplicates() {
    let service = super::clipboard::NotesClipboardState::default();
    let (state, core) = fake(7);
    service.start(core).unwrap();
    worker_copy(&service, "same").unwrap();
    let first = service.watermark();
    worker_copy(&service, "same").unwrap();
    let second = service.watermark();
    service.pasted(first);
    service.pasted(second + 1);
    service.pasted(0);
    assert_eq!(service.stop(), PollOutcome::Cleared);
    assert_eq!(clears(&state), 1);

    let service = super::clipboard::NotesClipboardState::default();
    let (state, core) = fake(8);
    service.start(core).unwrap();
    worker_copy(&service, "fixture").unwrap();
    let serial = service.watermark();
    service.pasted(serial);
    service.pasted(serial);
    assert_eq!(service.stop(), PollOutcome::Idle);
    assert_eq!(clears(&state), 1);
}

#[test]
fn paste_after_external_replacement_preserves_foreign_text() {
    let service = super::clipboard::NotesClipboardState::default();
    let (state, core) = fake(7);
    service.start(core).unwrap();
    worker_copy(&service, "fixture").unwrap();
    state.lock().unwrap().sequence += 1;
    service.pasted(service.watermark());
    assert_eq!(service.stop(), PollOutcome::Idle);
    assert_eq!(clears(&state), 0);
}

#[test]
#[ignore = "uses the real Windows clipboard"]
fn real_worker_paste_acknowledgement() {
    let service = super::clipboard::NotesClipboardState::default();
    service.start(ClipboardCore::default()).unwrap();
    let text = format!("ERX-test-{}", random_hex(8).unwrap());
    worker_copy(&service, &text).unwrap();
    let old = service.watermark();
    worker_copy(&service, &text).unwrap();
    service.pasted(old);
    assert!(text_matches(&text));
    service.pasted(service.watermark());
    assert_eq!(service.stop(), PollOutcome::Idle);
    // SAFETY: querying a standard format requires no pointers.
    assert_eq!(
        unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT as u32) },
        0
    );
}

#[test]
#[ignore = "kills only a disposable clipboard writer on Windows"]
fn forced_exit_guard() {
    use std::process::{Command, Stdio};
    const CHILD: &str = "ERX_TEST_CLIPBOARD_WRITER";
    if let Ok(sample) = std::env::var(CHILD) {
        let mut api = WinClipboard::default();
        api.write_text(&encode_text("first fixture").unwrap())
            .unwrap();
        api.write_text(&encode_text(&sample).unwrap()).unwrap();
        println!("writer-ready");
        std::thread::sleep(Duration::from_secs(10));
        return;
    }

    use std::io::{BufRead, BufReader};
    for replace in [false, true] {
        let sample = format!("ERX-test-{}", random_hex(8).unwrap());
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tools::notes::clipboard_test::forced_exit_guard",
                "--ignored",
                "--nocapture",
            ])
            .env(CHILD, &sample)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let ready = BufReader::new(child.stdout.take().unwrap())
            .lines()
            .any(|line| line.is_ok_and(|line| line.contains("writer-ready")));
        assert!(ready);
        assert!(text_matches(&sample));
        let mut other = WinClipboard::default();
        let replacement = if replace {
            Some(
                other
                    .write_text(&encode_text("replacement fixture").unwrap())
                    .unwrap(),
            )
        } else {
            None
        };
        // Hold the clipboard longer than the normal exit retry budget.
        assert!(open_for_read());
        let killed = child.kill();
        std::thread::sleep(Duration::from_millis(750));
        // SAFETY: this thread opened it above.
        unsafe { CloseClipboard() };
        killed.unwrap();
        child.wait().unwrap();
        if let Some(sequence) = replacement {
            std::thread::sleep(Duration::from_millis(400));
            assert!(text_matches("replacement fixture"));
            assert_eq!(other.clear(sequence), Ok(ClearResult::Cleared));
        } else {
            let start = Instant::now();
            // SAFETY: querying a standard format takes no pointers.
            while unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT as u32) } != 0 {
                assert!(start.elapsed() < Duration::from_secs(4));
                std::thread::sleep(OPEN_DELAY);
            }
        }
    }
}

#[test]
fn clipboard_status_tracks_actual_cleanup_and_replacements() {
    use super::clipboard::{ClipboardStatus as S, NotesClipboardState};
    let service = NotesClipboardState::default();
    assert_eq!(service.status(1), S::Unavailable);
    let (state, core) = fake(7);
    service.start(core).unwrap();
    let first = worker_copy(&service, "fixture").unwrap();
    assert!(matches!(
        service.status(first),
        S::Active { seconds: 1..=30 }
    ));
    assert!(worker_copy(&service, "").is_err());
    assert!(matches!(service.status(first), S::Active { .. }));
    let second = worker_copy(&service, "fixture").unwrap();
    assert_eq!(service.status(first), S::Replaced);
    service.pasted(first);
    assert!(matches!(service.status(second), S::Active { .. }));
    state.lock().unwrap().clear_error = Some(ClipboardError::Busy);
    service.pasted(second);
    let wait = |expected| {
        let start = Instant::now();
        while service.status(second) != expected {
            assert!(start.elapsed() < 3 * POLL_INTERVAL);
            std::thread::sleep(OPEN_DELAY);
        }
    };
    wait(S::Retrying);
    state.lock().unwrap().clear_error = None;
    wait(S::Cleared);
    let third = worker_copy(&service, "fixture").unwrap();
    state.lock().unwrap().sequence += 1;
    service.pasted(third);
    let start = Instant::now();
    while service.status(third) != S::Replaced {
        assert!(start.elapsed() < 3 * POLL_INTERVAL);
        std::thread::sleep(OPEN_DELAY);
    }
    assert_eq!(service.stop(), PollOutcome::Idle);
    assert_eq!(service.status(third), S::Unavailable);
}
