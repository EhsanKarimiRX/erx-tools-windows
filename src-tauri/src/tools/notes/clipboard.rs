//! Copying note text to the Windows clipboard from Rust.
//!
//! The notes page used to copy with `navigator.clipboard`, which Windows
//! clipboard history may keep. Here Rust writes the text itself together with
//! three marker formats: Windows clipboard history, the cloud clipboard and
//! clipboard monitors are asked to skip the text. The text is removed again
//! after 30 seconds, but only while the clipboard still holds our own write
//! (the clipboard sequence number has not changed). It is also removed when
//! the app exits.
//!
//! Honest limits: any program can read the clipboard while the text is on it.
//! The marker formats are a Windows convention, not a guarantee. Whether
//! history really skips the text is proven by hand (Win+V), not by unit
//! tests. The Win32 layer `WinClipboard` has no automatic test either, except
//! the ignored test c14, which uses the real clipboard once.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager, State};
use windows_sys::Win32::Foundation::{GlobalFree, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE};
use zeroize::Zeroizing;

use super::commands::{NotesCommandError, NotesState, check_window_label, with_session};
use super::error::NotesError;

/// How long our text stays on the clipboard when nobody else copies.
pub const CLEAR_AFTER: Duration = Duration::from_secs(30);
/// How often opening the clipboard is tried before it counts as busy.
pub const OPEN_ATTEMPTS: u32 = 10;
/// The pause between two attempts to open the clipboard.
pub const OPEN_DELAY: Duration = Duration::from_millis(20);
/// How often the background thread looks at the clipboard.
pub const POLL_INTERVAL: Duration = Duration::from_secs(1);
/// The largest text we accept, the same size as the largest note.
pub const MAX_TEXT_BYTES: usize = 4 * 1024 * 1024;
/// Marker formats (Windows clipboard history / cloud / monitor exclusion); each is written as a 4-byte value 0.
pub const MARKER_FORMAT_NAMES: [&str; 3] = [
    "CanIncludeInClipboardHistory",
    "CanUploadToCloudClipboard",
    "ExcludeClipboardContentFromMonitorProcessing",
];
const OWNER_FORMAT_NAME: &str = "ERXTools Clipboard Owner";

/// Why a clipboard operation failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardError {
    /// The text is empty, too large or contains a NUL.
    InvalidText,
    /// Another program holds the clipboard.
    Busy,
    /// Windows refused the operation.
    Failed,
}

/// What the background thread has to do with our text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClearPlan {
    /// The clipboard sequence number right after our write.
    pub sequence: u32,
    /// The moment the text should be removed.
    pub deadline: Instant,
}

/// What `decide` says about a plan at a given moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClearDecision {
    /// Not due yet.
    Wait,
    /// Due and still ours.
    Clear,
    /// The clipboard belongs to someone else now.
    Forget,
}

/// The result of one look at the clipboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollOutcome {
    /// There is nothing to clear.
    Idle,
    /// The plan is not due yet.
    Waiting,
    /// Our text was removed.
    Cleared,
    /// The clipboard changed, the plan was dropped.
    Forgot,
    /// The removal failed; it is retried.
    ClearFailed,
}

/// Turns the text into UTF-16 with a closing 0.
pub fn encode_text(text: &str) -> Result<Zeroizing<Vec<u16>>, ClipboardError> {
    if text.is_empty() || text.len() > MAX_TEXT_BYTES || text.contains('\0') {
        return Err(ClipboardError::InvalidText);
    }
    let mut units: Vec<u16> = text.encode_utf16().collect();
    units.push(0);
    Ok(Zeroizing::new(units))
}

/// Says what to do with the plan now.
pub fn decide(plan: &ClearPlan, now: Instant, current_sequence: u32) -> ClearDecision {
    if current_sequence != plan.sequence {
        ClearDecision::Forget
    } else if now >= plan.deadline {
        ClearDecision::Clear
    } else {
        ClearDecision::Wait
    }
}

/// Maps a clipboard error to the error the frontend sees.
pub fn error_to_command_error(error: ClipboardError) -> NotesCommandError {
    let (code, message) = match error {
        ClipboardError::InvalidText => {
            ("clipboard_invalid_text", "There is no valid text to copy.")
        }
        ClipboardError::Busy => (
            "clipboard_busy",
            "The clipboard is in use by another program. Try again.",
        ),
        ClipboardError::Failed => ("clipboard_failed", "Could not copy to the clipboard."),
    };
    NotesCommandError {
        code: code.to_string(),
        message: message.to_string(),
    }
}

/// The Win32 clipboard, behind a trait so the logic can be tested.
pub trait ClipboardApi: Send {
    /// Replaces the clipboard with the text (UTF-16 with a closing 0) plus the marker formats; returns the clipboard sequence number AFTER the write.
    fn write_text(&mut self, utf16: &[u16]) -> Result<u32, ClipboardError>;
    /// The current clipboard sequence number.
    fn current_sequence(&mut self) -> u32;
    /// Empties the clipboard.
    fn clear(&mut self) -> Result<(), ClipboardError>;
}

/// The state of our text on the clipboard.
struct Inner {
    api: Box<dyn ClipboardApi>,
    plan: Option<ClearPlan>,
}

/// The copy / clear logic. One lock for both, held for the whole operation, so
/// a copy and a poll never race.
pub struct ClipboardCore {
    inner: Mutex<Inner>,
}

impl ClipboardCore {
    /// Builds the logic around a clipboard.
    pub fn new(api: Box<dyn ClipboardApi>) -> ClipboardCore {
        ClipboardCore {
            inner: Mutex::new(Inner { api, plan: None }),
        }
    }

    /// Writes the text and remembers when to remove it.
    pub fn copy(&self, text: &str, now: Instant) -> Result<(), ClipboardError> {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let utf16 = encode_text(text)?;
        let sequence = inner.api.write_text(&utf16)?;
        inner.plan = Some(ClearPlan {
            sequence,
            deadline: now + CLEAR_AFTER,
        });
        Ok(())
    }

    /// Looks at the clipboard once.
    pub fn poll(&self, now: Instant) -> PollOutcome {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(plan) = inner.plan else {
            return PollOutcome::Idle;
        };
        let current_sequence = inner.api.current_sequence();
        match decide(&plan, now, current_sequence) {
            ClearDecision::Wait => PollOutcome::Waiting,
            ClearDecision::Forget => {
                inner.plan = None;
                PollOutcome::Forgot
            }
            ClearDecision::Clear => {
                if inner.api.clear().is_ok() {
                    inner.plan = None;
                    PollOutcome::Cleared
                } else {
                    PollOutcome::ClearFailed
                }
            }
        }
    }

    /// Removes our text now. True only when it really cleared.
    pub fn clear_now(&self) -> bool {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(plan) = inner.plan.take() else {
            return false;
        };
        inner.api.current_sequence() == plan.sequence && inner.api.clear().is_ok()
    }
}

impl Default for ClipboardCore {
    fn default() -> ClipboardCore {
        ClipboardCore::new(Box::new(WinClipboard::default()))
    }
}

/// The real Windows clipboard.
#[derive(Default)]
pub struct WinClipboard {
    owner: Option<(u32, [u8; 16])>,
}

struct ClipboardWindow(HWND);

impl ClipboardWindow {
    fn new() -> Result<Self, ClipboardError> {
        let null = std::ptr::null_mut();
        // SAFETY: STATIC is a predefined class. The message-only window and
        // its handle stay on this thread.
        let window = unsafe {
            CreateWindowExW(
                0,
                windows_sys::w!("STATIC"),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null,
                null,
                std::ptr::null(),
            )
        };
        if window.is_null() {
            return Err(ClipboardError::Failed);
        }
        Ok(Self(window))
    }
}

impl Drop for ClipboardWindow {
    fn drop(&mut self) {
        // SAFETY: the current thread created and owns the window.
        unsafe { DestroyWindow(self.0) };
    }
}

impl WinClipboard {
    /// Opens the clipboard, retrying while another program holds it.
    fn open(owner: HWND) -> Result<(), ClipboardError> {
        for attempt in 0..OPEN_ATTEMPTS {
            // SAFETY: owner is null or a live window on this thread.
            if unsafe { OpenClipboard(owner) } != 0 {
                return Ok(());
            }
            if attempt + 1 < OPEN_ATTEMPTS {
                std::thread::sleep(OPEN_DELAY);
            }
        }
        Err(ClipboardError::Busy)
    }

    /// Best effort after a failure: leave nothing of ours on the clipboard.
    fn fail() -> Result<u32, ClipboardError> {
        // SAFETY: both calls only touch the clipboard of this thread; a failure
        // here is ignored because we are already reporting an error.
        unsafe {
            EmptyClipboard();
            CloseClipboard();
        }
        Err(ClipboardError::Failed)
    }

    /// Puts `bytes` on the clipboard under `format`.
    fn set_global(format: u32, bytes: &[u8]) -> bool {
        // SAFETY: the clipboard is open and owned by this thread; the memory is
        // handed to the clipboard on success and freed on every failure.
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
            if memory.is_null() {
                return false;
            }
            let pointer = GlobalLock(memory);
            if pointer.is_null() {
                GlobalFree(memory);
                return false;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), pointer as *mut u8, bytes.len());
            GlobalUnlock(memory);
            if SetClipboardData(format, memory).is_null() {
                GlobalFree(memory);
                return false;
            }
            true
        }
    }

    fn owner_format() -> u32 {
        let name: Vec<u16> = OWNER_FORMAT_NAME.encode_utf16().chain([0]).collect();
        // SAFETY: name is a live null-terminated buffer.
        unsafe { RegisterClipboardFormatW(name.as_ptr()) }
    }

    fn has_owner_marker(format: u32, expected: &[u8; 16]) -> bool {
        // SAFETY: the clipboard is open. The borrowed global memory remains
        // valid while locked and at least expected.len() bytes are readable.
        unsafe {
            let memory = GetClipboardData(format);
            if memory.is_null() || GlobalSize(memory) < expected.len() {
                return false;
            }
            let pointer = GlobalLock(memory);
            if pointer.is_null() {
                return false;
            }
            let matches =
                std::slice::from_raw_parts(pointer.cast::<u8>(), expected.len()) == expected;
            GlobalUnlock(memory);
            matches
        }
    }
}

impl ClipboardApi for WinClipboard {
    fn write_text(&mut self, utf16: &[u16]) -> Result<u32, ClipboardError> {
        let mut owner = [0u8; 16];
        getrandom::fill(&mut owner).map_err(|_| ClipboardError::Failed)?;
        let owner_format = Self::owner_format();
        if owner_format == 0 {
            return Err(ClipboardError::Failed);
        }
        // EmptyClipboard needs a window owner for the subsequent writes.
        let window = ClipboardWindow::new()?;
        Self::open(window.0)?;
        // SAFETY: the clipboard is open and owned by this thread.
        if unsafe { EmptyClipboard() } == 0 {
            // SAFETY: closing is allowed while we own the clipboard.
            unsafe { CloseClipboard() };
            return Err(ClipboardError::Failed);
        }
        for name in MARKER_FORMAT_NAMES {
            let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
            // SAFETY: `wide` is a valid null-terminated UTF-16 string for the call.
            let format = unsafe { RegisterClipboardFormatW(wide.as_ptr()) };
            if format == 0 {
                return Self::fail();
            }
            if !Self::set_global(format, &0u32.to_le_bytes()) {
                return Self::fail();
            }
        }
        let bytes = Zeroizing::new(
            utf16
                .iter()
                .flat_map(|unit| unit.to_le_bytes())
                .collect::<Vec<_>>(),
        );
        if !Self::set_global(owner_format, &owner)
            || !Self::set_global(CF_UNICODETEXT as u32, &bytes)
        {
            return Self::fail();
        }
        // SAFETY: closing the clipboard we own.
        unsafe { CloseClipboard() };
        drop(window);
        // The number is read AFTER the close on purpose: the real test c14 saw
        // 94 before the close and 97 after it, so a number read earlier would
        // never match a later read and the 30 s clear would never happen. A
        // foreign write between close and this read is distinguished by the
        // owner marker while the clipboard is held open during clear.
        // SAFETY: no pointers; reads the global clipboard counter.
        let sequence = unsafe { GetClipboardSequenceNumber() };
        self.owner = Some((owner_format, owner));
        Ok(sequence)
    }

    fn current_sequence(&mut self) -> u32 {
        // SAFETY: no pointers; reads the global clipboard counter.
        unsafe { GetClipboardSequenceNumber() }
    }

    fn clear(&mut self) -> Result<(), ClipboardError> {
        let Some((format, owner)) = self.owner else {
            return Ok(());
        };
        Self::open(std::ptr::null_mut())?;
        if !Self::has_owner_marker(format, &owner) {
            // SAFETY: we own the clipboard on this thread.
            unsafe { CloseClipboard() };
            self.owner = None;
            return Ok(());
        }
        // SAFETY: the clipboard is open and owned by this thread.
        if unsafe { EmptyClipboard() } == 0 {
            // SAFETY: closing is allowed while we own the clipboard.
            unsafe { CloseClipboard() };
            return Err(ClipboardError::Failed);
        }
        // SAFETY: closing the clipboard we own.
        unsafe { CloseClipboard() };
        self.owner = None;
        Ok(())
    }
}

/// The managed state of the notes clipboard.
#[derive(Default)]
pub struct NotesClipboardState {
    core: Arc<ClipboardCore>,
}

impl NotesClipboardState {
    pub(crate) async fn copy_secret(
        &self,
        words: Zeroizing<String>,
    ) -> Result<(), NotesCommandError> {
        let core = Arc::clone(&self.core);
        tauri::async_runtime::spawn_blocking(move || core.copy(words.as_str(), Instant::now()))
            .await
            .map_err(|_| NotesCommandError::internal())?
            .map_err(error_to_command_error)
    }
}

/// Starts the one background thread that removes our text after 30 seconds.
pub fn init(app: &AppHandle) {
    let handle = app.clone();
    // A failed start is ignored: without the timer the text stays until the
    // next copy or until the exit hook clears it.
    let _ = std::thread::Builder::new()
        .name("notes-clipboard".to_string())
        .spawn(move || {
            loop {
                std::thread::sleep(POLL_INTERVAL);
                handle
                    .state::<NotesClipboardState>()
                    .core
                    .poll(Instant::now());
            }
        });
}

/// Removes our text from the clipboard when the app exits.
pub fn on_exit(app: &AppHandle) {
    let Some(state) = app.try_state::<NotesClipboardState>() else {
        return;
    };
    let _ = state.core.clear_now();
}

/// Copies the selected note text to the clipboard.
#[tauri::command]
pub async fn notes_copy_text(
    window: tauri::Window,
    clipboard: State<'_, NotesClipboardState>,
    notes: State<'_, NotesState>,
    text: String,
) -> Result<(), NotesCommandError> {
    if !check_window_label(window.label()) {
        return Err(NotesCommandError {
            code: "wrong_window".to_string(),
            message: "This window may not use Secure Notes.".to_string(),
        });
    }
    let text = Zeroizing::new(text);
    with_session(&notes.shared(), |session| {
        if session.status().unlocked {
            Ok(())
        } else {
            Err(NotesError::NotUnlocked)
        }
    })?;
    let core = Arc::clone(&clipboard.core);
    tauri::async_runtime::spawn_blocking(move || core.copy(text.as_str(), Instant::now()))
        .await
        .map_err(|_| NotesCommandError::internal())?
        .map_err(error_to_command_error)
}

/// Copies the passphrase words (kept in Rust) to the clipboard. Needs words, not an unlocked session.
#[tauri::command]
pub async fn notes_copy_words(
    window: tauri::Window,
    clipboard: State<'_, NotesClipboardState>,
    notes: State<'_, NotesState>,
) -> Result<(), NotesCommandError> {
    if !check_window_label(window.label()) {
        return Err(NotesCommandError {
            code: "wrong_window".to_string(),
            message: "This window may not use Secure Notes.".to_string(),
        });
    }
    let words = with_session(&notes.shared(), |session| session.words_text())?;
    let core = Arc::clone(&clipboard.core);
    tauri::async_runtime::spawn_blocking(move || core.copy(words.as_str(), Instant::now()))
        .await
        .map_err(|_| NotesCommandError::internal())?
        .map_err(error_to_command_error)
}

/// Copies the export passphrase words (kept in Rust) to the clipboard. Same 30 s auto-clear as `notes_copy_words`.
#[tauri::command]
pub async fn notes_export_copy_words(
    window: tauri::Window,
    clipboard: State<'_, NotesClipboardState>,
    notes: State<'_, NotesState>,
) -> Result<(), NotesCommandError> {
    if !check_window_label(window.label()) {
        return Err(NotesCommandError {
            code: "wrong_window".to_string(),
            message: "This window may not use Secure Notes.".to_string(),
        });
    }
    let words = with_session(&notes.shared(), |session| session.export_words_for_copy())?;
    let core = Arc::clone(&clipboard.core);
    tauri::async_runtime::spawn_blocking(move || core.copy(words.as_str(), Instant::now()))
        .await
        .map_err(|_| NotesCommandError::internal())?
        .map_err(error_to_command_error)
}
