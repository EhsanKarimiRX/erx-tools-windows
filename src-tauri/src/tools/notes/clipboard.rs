//! Protected Windows clipboard writes for Secure Notes and Vault.
//!
//! The notes page used to copy with `navigator.clipboard`, which Windows
//! clipboard history may keep. Here Rust writes the text itself together with
//! three marker formats: Windows clipboard history, the cloud clipboard and
//! clipboard monitors are asked to skip the text. The text is removed again
//! after 30 seconds, but only while the clipboard still holds our own write
//! (the clipboard sequence number has not changed). Normal exit attempts bounded cleanup.
//!
//! Honest limits: any program can read the clipboard while the text is on it.
//! The marker formats are a Windows convention, not a guarantee. Whether
//! history really skips the text is proven by hand (Win+V), not by unit
//! tests. Real clipboard tests require disposable data and explicit selection.

use std::process::ChildStdin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, State};
use windows_sys::Win32::Foundation::{GlobalFree, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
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
    Unavailable,
    /// Another program holds the clipboard.
    Busy,
    /// Windows refused the operation.
    Failed,
}

/// The variant identifies both the authorized window and its copy command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CopySource {
    VaultPassphrase,
    VaultInput,
    NotesInput,
    ImportInput,
    NotesText,
    NotesPassphrase,
    NotesExportOrBackup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CopyId {
    pub(super) source: CopySource,
    pub(super) serial: u64,
}

/// What the background thread has to do with our text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClearPlan {
    pub(crate) id: CopyId,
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
        ClipboardError::Unavailable => (
            "clipboard_unavailable",
            "Automatic clipboard cleanup is unavailable. Restart the app and try again.",
        ),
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
    /// Keep the plan for retries even if the guard disappeared during publication.
    fn guard_ready(&self) -> bool {
        true
    }
    fn forget(&mut self) {}
    /// The current clipboard sequence number.
    fn current_sequence(&mut self) -> u32;
    /// Recheck ownership while the clipboard is open.
    fn clear(&mut self, sequence: u32) -> Result<ClearResult, ClipboardError>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum ClearResult {
    Cleared,
    Replaced,
}

// UI snapshots contain no text, source, Windows sequence or ownership marker.
// An expired deadline alone is never evidence that EmptyClipboard succeeded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum ClipboardStatus {
    Active { seconds: u64 },
    Clearing,
    Retrying,
    Cleared,
    Replaced,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Snapshot {
    serial: u64,
    deadline: Option<Instant>,
    outcome: PollOutcome,
}

impl Snapshot {
    fn status(self, serial: u64, now: Instant) -> ClipboardStatus {
        use ClipboardStatus::*;
        if serial == 0 || serial > self.serial {
            return Unavailable;
        }
        if serial < self.serial {
            return Replaced;
        }
        match self.outcome {
            PollOutcome::Cleared => Cleared,
            PollOutcome::Forgot => Replaced,
            PollOutcome::ClearFailed => Retrying,
            PollOutcome::Waiting => match self.deadline {
                Some(end) if end > now => Active {
                    seconds: (end - now).as_secs_f64().ceil() as u64,
                },
                _ => Clearing,
            },
            PollOutcome::Idle => Unavailable,
        }
    }
}

/// Only the worker owns this state. No plaintext is kept in the plan.
pub struct ClipboardCore {
    api: Box<dyn ClipboardApi>,
    outcome: PollOutcome,
    plan: Option<ClearPlan>,
    serial: u64,
}

impl ClipboardCore {
    pub fn new(api: Box<dyn ClipboardApi>) -> Self {
        Self {
            api,
            outcome: PollOutcome::Idle,
            plan: None,
            serial: 0,
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            serial: self.serial,
            deadline: self.plan.map(|plan| plan.deadline),
            outcome: self.outcome,
        }
    }

    #[cfg(test)]
    pub(crate) fn copy_from(
        &mut self,
        source: CopySource,
        text: &str,
        now: Instant,
    ) -> Result<CopyId, ClipboardError> {
        let serial = self.serial.checked_add(1).ok_or(ClipboardError::Failed)?;
        self.write(source, text, now, serial)
    }

    fn write(
        &mut self,
        source: CopySource,
        text: &str,
        now: Instant,
        serial: u64,
    ) -> Result<CopyId, ClipboardError> {
        let utf16 = encode_text(text)?;
        let sequence = self.api.write_text(&utf16)?;
        self.serial = serial;
        self.outcome = PollOutcome::Waiting;
        let id = CopyId { source, serial };
        self.plan = Some(ClearPlan {
            id,
            sequence,
            deadline: now + CLEAR_AFTER,
        });
        if !self.api.guard_ready() {
            self.clear_now(id);
            return Err(ClipboardError::Unavailable);
        }
        Ok(id)
    }

    pub fn poll(&mut self, now: Instant) -> PollOutcome {
        let Some(plan) = self.plan else {
            return PollOutcome::Idle;
        };
        match decide(&plan, now, self.api.current_sequence()) {
            ClearDecision::Wait => PollOutcome::Waiting,
            ClearDecision::Forget => {
                self.outcome = PollOutcome::Forgot;
                self.api.forget();
                self.plan = None;
                PollOutcome::Forgot
            }
            ClearDecision::Clear => self.clear_now(plan.id),
        }
    }

    pub(crate) fn clear_now(&mut self, id: CopyId) -> PollOutcome {
        let Some(plan) = self.plan.as_mut() else {
            return PollOutcome::Idle;
        };
        if plan.id != id {
            return PollOutcome::Forgot;
        }
        let result = match self.api.clear(plan.sequence) {
            Ok(ClearResult::Cleared) => PollOutcome::Cleared,
            Ok(ClearResult::Replaced) => PollOutcome::Forgot,
            Err(_) => {
                // Retry at the next tick, even for an early cleanup request.
                self.outcome = PollOutcome::ClearFailed;
                plan.deadline = Instant::now();
                return PollOutcome::ClearFailed;
            }
        };
        self.plan = None;
        self.outcome = result;
        result
    }

    pub(crate) fn shutdown(&mut self) -> PollOutcome {
        let Some(plan) = self.plan else {
            return PollOutcome::Idle;
        };
        // Each Win32 open already retries for up to 180 ms.
        for _ in 0..2 {
            let outcome = self.clear_now(plan.id);
            if outcome != PollOutcome::ClearFailed {
                return outcome;
            }
            thread::sleep(OPEN_DELAY);
        }
        self.clear_now(plan.id)
    }
}

impl Default for ClipboardCore {
    fn default() -> ClipboardCore {
        ClipboardCore::new(Box::new(WinClipboard::default()))
    }
}

#[path = "clipboard_exit.rs"]
pub(crate) mod exit_guard;

/// The real Windows clipboard.
#[derive(Default)]
pub struct WinClipboard {
    owner: Option<(u32, [u8; 16])>,
    guard: Option<ChildStdin>,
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

    fn has_owner_marker(format: u32, expected: &[u8; 16]) -> Result<bool, ClipboardError> {
        // SAFETY: the clipboard is open. The borrowed global memory remains
        // valid while locked and at least expected.len() bytes are readable.
        unsafe {
            if IsClipboardFormatAvailable(format) == 0 {
                return Ok(false);
            }
            let memory = GetClipboardData(format);
            if memory.is_null() || GlobalSize(memory) < expected.len() {
                return Err(ClipboardError::Failed);
            }
            let pointer = GlobalLock(memory);
            if pointer.is_null() {
                return Err(ClipboardError::Failed);
            }
            let matches =
                std::slice::from_raw_parts(pointer.cast::<u8>(), expected.len()) == expected;
            GlobalUnlock(memory);
            Ok(matches)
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
        // Start before touching the clipboard. Keep the previous guard alive
        // on a failed replacement and reuse it across consecutive copies.
        let new_guard = if self.guard.is_none() {
            Some(exit_guard::start().map_err(|_| ClipboardError::Unavailable)?)
        } else {
            None
        };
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
        self.guard = self.guard.take().or(new_guard);
        if let Some(pipe) = self.guard.as_mut()
            && exit_guard::publish(pipe, sequence, owner).is_err()
        {
            self.guard = None;
        }
        Ok(sequence)
    }

    fn guard_ready(&self) -> bool {
        self.guard.is_some()
    }

    fn forget(&mut self) {
        self.owner = None;
        self.guard = None;
    }

    fn current_sequence(&mut self) -> u32 {
        // SAFETY: no pointers; reads the global clipboard counter.
        unsafe { GetClipboardSequenceNumber() }
    }

    fn clear(&mut self, sequence: u32) -> Result<ClearResult, ClipboardError> {
        let Some((format, owner)) = self.owner else {
            return Ok(ClearResult::Replaced);
        };
        Self::open(std::ptr::null_mut())?;
        let outcome = (|| {
            if self.current_sequence() != sequence || !Self::has_owner_marker(format, &owner)? {
                return Ok(ClearResult::Replaced);
            }
            // SAFETY: the clipboard is open and both ownership checks passed.
            if unsafe { EmptyClipboard() } == 0 {
                return Err(ClipboardError::Failed);
            }
            Ok(ClearResult::Cleared)
        })();
        // SAFETY: close on this thread on every result, including marker read errors.
        unsafe { CloseClipboard() };
        if outcome.is_ok() {
            self.forget();
        }
        outcome
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Scope {
    Vault,
    Encrypt,
    Decrypt,
    Notes,
    Notebook,
    Export,
    Import,
}

impl Scope {
    fn includes(self, source: CopySource) -> bool {
        use CopySource::*;
        match self {
            Self::Vault => matches!(source, VaultInput | VaultPassphrase),
            Self::Encrypt => source == VaultPassphrase,
            Self::Decrypt => source == VaultInput,
            Self::Notes => matches!(
                source,
                NotesText | NotesInput | NotesPassphrase | NotesExportOrBackup | ImportInput
            ),
            Self::Notebook => matches!(source, NotesPassphrase | NotesInput),
            Self::Export => source == NotesExportOrBackup,
            Self::Import => source == ImportInput,
        }
    }
}

// Snapshot the queue at operation entry, including writes still in flight.
// A delayed completion must never clear a subsequent copy, even in the same flow.
pub(crate) struct Cleanup {
    app: AppHandle,
    scope: Scope,
    through: u64,
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        self.app
            .state::<NotesClipboardState>()
            .clear_through(self.scope, self.through);
    }
}

pub(crate) fn clear_flow(window: &tauri::Window, scope: Scope) {
    let state = window.state::<NotesClipboardState>();
    state.clear_through(scope, state.watermark());
}

pub(crate) fn cleanup(window: &tauri::Window, scope: Scope) -> Cleanup {
    Cleanup {
        app: window.app_handle().clone(),
        scope,
        through: window.state::<NotesClipboardState>().watermark(),
    }
}

enum Work {
    Copy(CopyRequest),
    Clear(Scope, u64),
    Pasted(u64),
}

struct CopyRequest {
    serial: u64,
    source: CopySource,
    text: Zeroizing<String>,
    reply: mpsc::Sender<Result<CopyId, ClipboardError>>,
}

struct Worker {
    sender: mpsc::SyncSender<Work>,
    submitted: u64,
    snapshot: Arc<Mutex<Snapshot>>,
    handle: JoinHandle<PollOutcome>,
}

#[derive(Default)]
pub struct NotesClipboardState {
    worker: Mutex<Option<Worker>>,
    published: Arc<AtomicU64>,
}

impl NotesClipboardState {
    #[cfg(test)]
    pub(super) fn start(&self, core: ClipboardCore) -> std::io::Result<()> {
        self.start_with(core, |_| {})
    }

    fn start_with(
        &self,
        mut core: ClipboardCore,
        publish: impl Fn(u64) + Send + 'static,
    ) -> std::io::Result<()> {
        let published = Arc::clone(&self.published);
        let mut worker = self.worker.lock().unwrap_or_else(PoisonError::into_inner);
        if worker.is_some() {
            return Ok(());
        }
        let core_serial = core.serial;
        let snapshot = Arc::new(Mutex::new(core.snapshot()));
        let shared = Arc::clone(&snapshot);
        let (sender, receiver) = mpsc::sync_channel::<Work>(1);
        let handle = thread::Builder::new()
            .name("notes-clipboard".into())
            .spawn(move || {
                let sync = |core: &ClipboardCore| {
                    let next = core.snapshot();
                    let mut current = shared.lock().unwrap_or_else(PoisonError::into_inner);
                    if *current != next {
                        *current = next;
                        drop(current);
                        publish(next.serial);
                    }
                };
                let mut next_poll = Instant::now() + POLL_INTERVAL;
                loop {
                    match receiver.recv_timeout(next_poll.saturating_duration_since(Instant::now()))
                    {
                        Ok(Work::Copy(request)) => {
                            let result = core.write(
                                request.source,
                                &request.text,
                                Instant::now(),
                                request.serial,
                            );
                            drop(request.text);
                            if let Ok(id) = &result {
                                published.store(id.serial, Ordering::Release);
                            }
                            sync(&core);
                            let _ = request.reply.send(result);
                        }
                        Ok(Work::Pasted(serial)) => {
                            if let Some(plan) = &core.plan
                                && plan.id.serial == serial
                            {
                                core.clear_now(plan.id);
                            }
                        }
                        Ok(Work::Clear(scope, through)) => {
                            if let Some(plan) = &core.plan
                                && plan.id.serial <= through
                                && scope.includes(plan.id.source)
                            {
                                core.clear_now(plan.id);
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => return core.shutdown(),
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    // A stream of invalid or busy requests must not postpone expiry.
                    if Instant::now() >= next_poll {
                        core.poll(Instant::now());
                        next_poll = Instant::now() + POLL_INTERVAL;
                    }
                    sync(&core);
                }
            })?;
        *worker = Some(Worker {
            sender,
            handle,
            submitted: core_serial,
            snapshot,
        });
        Ok(())
    }

    pub(super) fn status(&self, serial: u64) -> ClipboardStatus {
        let guard = self.worker.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(worker) = guard.as_ref().filter(|w| !w.handle.is_finished()) else {
            return ClipboardStatus::Unavailable;
        };
        let snapshot = *worker
            .snapshot
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        snapshot.status(serial, Instant::now())
    }

    pub(super) fn watermark(&self) -> u64 {
        self.worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map_or(0, |w| w.submitted)
    }

    pub(super) fn clear_through(&self, scope: Scope, through: u64) {
        if through == 0 {
            return;
        }
        let worker = self.worker.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(worker) = worker.as_ref() {
            // Never discard cleanup behind a queued copy. The worker takes no session locks.
            let _ = worker.sender.send(Work::Clear(scope, through));
        }
    }

    fn submit(
        &self,
        source: CopySource,
        text: Zeroizing<String>,
        reply: mpsc::Sender<Result<CopyId, ClipboardError>>,
    ) -> Result<(), ClipboardError> {
        let mut guard = self.worker.lock().unwrap_or_else(PoisonError::into_inner);
        let worker = guard.as_mut().ok_or(ClipboardError::Unavailable)?;
        let serial = worker
            .submitted
            .checked_add(1)
            .ok_or(ClipboardError::Failed)?;
        worker
            .sender
            .try_send(Work::Copy(CopyRequest {
                serial,
                source,
                text,
                reply,
            }))
            .map_err(|err| match err {
                mpsc::TrySendError::Full(_) => ClipboardError::Busy,
                mpsc::TrySendError::Disconnected(_) => ClipboardError::Unavailable,
            })?;
        worker.submitted = serial;
        Ok(())
    }

    // Submit synchronously under the session lock, then await without the lock.
    pub(crate) fn copy_protected(
        &self,
        source: CopySource,
        text: Zeroizing<String>,
    ) -> impl Future<Output = Result<u64, NotesCommandError>> + use<> {
        let (reply, receiver) = mpsc::channel();
        let submitted = self.submit(source, text, reply);
        async move {
            submitted.map_err(error_to_command_error)?;
            tauri::async_runtime::spawn_blocking(move || receiver.recv())
                .await
                .map_err(|_| NotesCommandError::internal())?
                .unwrap_or(Err(ClipboardError::Unavailable))
                .map(|id| id.serial)
                .map_err(error_to_command_error)
        }
    }

    pub(super) fn pasted(&self, serial: u64) {
        // Check again in the worker in case another copy is already queued.
        if serial == 0 || serial != self.published.load(Ordering::Acquire) {
            return;
        }
        let worker = self.worker.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(worker) = worker.as_ref() {
            let _ = worker.sender.send(Work::Pasted(serial));
        }
    }

    pub(super) fn stop(&self) -> PollOutcome {
        let Some(worker) = self
            .worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        else {
            return PollOutcome::Idle;
        };
        drop(worker.sender);
        worker.handle.join().unwrap_or(PollOutcome::ClearFailed)
    }
}

#[tauri::command(async)]
pub fn protected_clipboard_status(
    window: tauri::Window,
    clipboard: State<'_, NotesClipboardState>,
    serial: u64,
) -> Result<ClipboardStatus, NotesCommandError> {
    if input_source(window.label()).is_none() {
        return Err(NotesCommandError {
            code: "wrong_window".into(),
            message: "Clipboard unavailable in this window.".into(),
        });
    }
    Ok(clipboard.status(serial))
}

/// Bootstrap a newly opened window or acknowledge insertion of a particular
/// copy. Only a serial crosses IPC, never the pasted content or Windows marker.
/// The last serial can outlive its plan and is not a clipboard status indicator.
#[tauri::command(async)]
pub fn protected_paste(
    window: tauri::Window,
    clipboard: State<'_, NotesClipboardState>,
    serial: Option<u64>,
) -> Result<u64, NotesCommandError> {
    if input_source(window.label()).is_none() {
        return Err(NotesCommandError {
            code: "wrong_window".into(),
            message: "Clipboard unavailable in this window.".into(),
        });
    }
    if let Some(serial) = serial {
        clipboard.pasted(serial);
    }
    Ok(clipboard.published.load(Ordering::Acquire))
}

pub fn init(app: &AppHandle) {
    let handle = app.clone();
    if app
        .state::<NotesClipboardState>()
        .start_with(ClipboardCore::default(), move |serial| {
            let _ = handle.emit("protected-copy", serial);
        })
        .is_err()
    {
        eprintln!("Protected clipboard unavailable: cleanup worker failed to start.");
    }
}

pub fn on_exit(app: &AppHandle) {
    if let Some(state) = app.try_state::<NotesClipboardState>()
        && state.stop() == PollOutcome::ClearFailed
    {
        eprintln!("Protected clipboard cleanup failed on exit.");
    }
}

/// User-selected input can be copied before unlock. The caller cannot read
/// the clipboard, retrieve stored words, or choose another window's source.
pub(super) fn input_source(label: &str) -> Option<CopySource> {
    if check_window_label(label) {
        Some(CopySource::NotesInput)
    } else if label == "main" {
        Some(CopySource::VaultInput)
    } else {
        None
    }
}

#[tauri::command]
pub async fn copy_passphrase_selection(
    context: Option<String>,
    window: tauri::Window,
    clipboard: State<'_, NotesClipboardState>,
    text: String,
) -> Result<u64, NotesCommandError> {
    let text = Zeroizing::new(text);
    let source = input_source(window.label()).ok_or_else(|| NotesCommandError {
        code: "wrong_window".to_string(),
        message: "This window may not copy passphrases.".to_string(),
    })?;
    let source = match (source, context.as_deref()) {
        (CopySource::NotesInput, Some("import")) => CopySource::ImportInput,
        (CopySource::NotesInput, Some("export")) => CopySource::NotesExportOrBackup,
        _ => source,
    };
    clipboard.copy_protected(source, text).await
}

/// Copies the selected note text to the clipboard.
#[tauri::command]
pub async fn notes_copy_text(
    window: tauri::Window,
    clipboard: State<'_, NotesClipboardState>,
    notes: State<'_, NotesState>,
    text: String,
) -> Result<u64, NotesCommandError> {
    if !check_window_label(window.label()) {
        return Err(NotesCommandError {
            code: "wrong_window".to_string(),
            message: "This window may not use Secure Notes.".to_string(),
        });
    }
    let text = Zeroizing::new(text);
    with_session(&notes.shared(), |session| {
        if session.status().unlocked {
            Ok(clipboard.copy_protected(CopySource::NotesText, text))
        } else {
            Err(NotesError::NotUnlocked)
        }
    })?
    .await
}

/// Copies the passphrase words (kept in Rust) to the clipboard. Needs words, not an unlocked session.
#[tauri::command]
pub async fn notes_copy_words(
    window: tauri::Window,
    clipboard: State<'_, NotesClipboardState>,
    notes: State<'_, NotesState>,
) -> Result<u64, NotesCommandError> {
    if !check_window_label(window.label()) {
        return Err(NotesCommandError {
            code: "wrong_window".to_string(),
            message: "This window may not use Secure Notes.".to_string(),
        });
    }
    with_session(&notes.shared(), |session| {
        Ok(clipboard.copy_protected(CopySource::NotesPassphrase, session.words_text()?))
    })?
    .await
}

/// Copies the export passphrase words (kept in Rust) to the clipboard. Same 30 s auto-clear as `notes_copy_words`.
#[tauri::command]
pub async fn notes_export_copy_words(
    window: tauri::Window,
    clipboard: State<'_, NotesClipboardState>,
    notes: State<'_, NotesState>,
) -> Result<u64, NotesCommandError> {
    if !check_window_label(window.label()) {
        return Err(NotesCommandError {
            code: "wrong_window".to_string(),
            message: "This window may not use Secure Notes.".to_string(),
        });
    }
    with_session(&notes.shared(), |session| {
        Ok(clipboard.copy_protected(
            CopySource::NotesExportOrBackup,
            session.export_words_for_copy()?,
        ))
    })?
    .await
}

#[test]
fn deadline_is_not_a_clear_confirmation() {
    let now = Instant::now();
    let snapshot = Snapshot {
        serial: 1,
        deadline: Some(now + CLEAR_AFTER),
        outcome: PollOutcome::Waiting,
    };
    assert_eq!(
        snapshot.status(1, now),
        ClipboardStatus::Active { seconds: 30 }
    );
    assert_eq!(
        snapshot.status(1, now + CLEAR_AFTER - Duration::from_millis(1)),
        ClipboardStatus::Active { seconds: 1 }
    );
    assert_eq!(
        snapshot.status(1, now + CLEAR_AFTER),
        ClipboardStatus::Clearing
    );
    assert_eq!(
        snapshot.status(1, now + CLEAR_AFTER * 2),
        ClipboardStatus::Clearing
    );
}
