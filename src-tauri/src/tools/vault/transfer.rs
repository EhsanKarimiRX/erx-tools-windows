use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use zeroize::Zeroizing;

#[derive(Default)]
pub(super) struct Transfer {
    available: bool,
    generation: u64,
    pending: Option<PendingWords>,
}

struct PendingWords {
    first_part: String,
    words: Zeroizing<String>,
}

pub(super) fn lock(transfer: &Mutex<Transfer>) -> MutexGuard<'_, Transfer> {
    transfer.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Transfer {
    pub(super) fn set_available(&mut self, available: bool) {
        self.clear();
        self.available = available;
    }

    pub(super) fn clear(&mut self) {
        self.pending = None;
        self.generation = self.generation.wrapping_add(1);
    }

    pub(super) fn begin(&mut self, opted_in: bool) -> Option<u64> {
        self.clear();
        (opted_in && self.available).then_some(self.generation)
    }

    pub(super) fn keep_after_success(
        &mut self,
        generation: u64,
        first_part: String,
        words: Zeroizing<String>,
    ) -> Option<String> {
        if self.available && self.generation == generation {
            self.pending = Some(PendingWords { first_part, words });
            Some(generation.to_string())
        } else {
            None
        }
    }

    pub(super) fn take(&mut self, id: &str, first_part: &str) -> Option<Zeroizing<String>> {
        if id.parse::<u64>().ok() == Some(self.generation)
            && self.pending.as_ref()?.first_part == first_part
        {
            let words = self.pending.take()?.words;
            self.clear();
            Some(words)
        } else {
            None
        }
    }

    pub(super) fn discard(&mut self, id: &str) {
        if id.parse::<u64>().ok() == Some(self.generation) {
            self.clear();
        }
    }
}

/// Register on the main window's UI thread. Without reliable lock events,
/// direct transfer stays unavailable.
#[cfg(windows)]
pub(super) fn watch_session_lock(window: &tauri::WebviewWindow, transfer: &Arc<Mutex<Transfer>>) {
    use windows_sys::Win32::System::RemoteDesktop::{
        NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
    };
    use windows_sys::Win32::UI::Shell::SetWindowSubclass;
    let Ok(handle) = window.hwnd() else {
        return;
    };
    let hwnd = handle.0;
    // Safety: the live HWND belongs to the calling UI thread. The subclass
    // owns one Arc until WM_NCDESTROY, or we reclaim it on installation error.
    unsafe {
        if WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) == 0 {
            return;
        }
        let context = Arc::into_raw(Arc::clone(transfer));
        if SetWindowSubclass(hwnd, Some(session_proc), 0, context as usize) == 0 {
            drop(Arc::from_raw(context));
            WTSUnRegisterSessionNotification(hwnd);
            return;
        }
    }
    lock(transfer).set_available(true);
}

#[cfg(windows)]
unsafe extern "system" fn session_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: usize,
    lparam: isize,
    subclass: usize,
    context: usize,
) -> isize {
    use windows_sys::Win32::System::RemoteDesktop::WTSUnRegisterSessionNotification;
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        WM_DESTROY, WM_NCDESTROY, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
    };

    let ptr = context as *const Mutex<Transfer>;
    // Safety: the UI thread installed this callback with a live Arc pointer.
    // Destroy unregisters WTS notifications. Non-client destroy removes the
    // subclass and releases its Arc before forwarding the final message.
    unsafe {
        match msg {
            WM_WTSSESSION_CHANGE => match wparam as u32 {
                WTS_SESSION_LOCK => lock(&*ptr).set_available(false),
                WTS_SESSION_UNLOCK => lock(&*ptr).set_available(true),
                _ => {}
            },
            WM_DESTROY => {
                lock(&*ptr).set_available(false);
                WTSUnRegisterSessionNotification(hwnd);
            }
            WM_NCDESTROY => {
                RemoveWindowSubclass(hwnd, Some(session_proc), subclass);
                drop(Arc::from_raw(ptr));
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words() -> Zeroizing<String> {
        Zeroizing::new("disposable test value".into())
    }

    #[test]
    fn transfer_is_opt_in_and_only_available_after_success() {
        let mut transfer = Transfer::default();
        assert!(transfer.begin(true).is_none());
        transfer.set_available(true);
        assert!(transfer.begin(false).is_none());
        let id = transfer.begin(true).expect("enabled transfer");
        assert!(transfer.take(&id.to_string(), "file.erx").is_none());
        transfer
            .keep_after_success(id, "file.erx".into(), words())
            .expect("offer after success");
        assert!(transfer.take(&id.to_string(), "file.erx").is_some());
        assert!(transfer.take(&id.to_string(), "file.erx").is_none());
    }

    #[test]
    fn a_transfer_is_bound_to_its_output_and_stale_ids_cannot_discard_it() {
        let mut transfer = Transfer::default();
        transfer.set_available(true);
        let old = transfer.begin(true).expect("old transfer");
        let current = transfer.begin(true).expect("current transfer");
        let id = transfer
            .keep_after_success(current, "file.erx.001".into(), words())
            .expect("offer after success");
        transfer.discard(&old.to_string());
        assert!(transfer.take(&id, "different.erx").is_none());
        assert!(transfer.take(&id, "file.erx.001").is_some());
    }

    #[test]
    fn locking_or_leaving_clears_and_blocks_in_flight_transfers() {
        let mut transfer = Transfer::default();
        transfer.set_available(true);
        let id = transfer.begin(true).expect("pending encryption");
        transfer.set_available(false);
        transfer.set_available(true);
        assert!(
            transfer
                .keep_after_success(id, "file.erx".into(), words())
                .is_none()
        );

        let id = transfer.begin(true).expect("new encryption");
        let id = transfer
            .keep_after_success(id, "file.erx".into(), words())
            .expect("offer after success");
        transfer.clear();
        assert!(transfer.take(&id, "file.erx").is_none());
    }

    #[test]
    fn discarding_or_starting_another_encryption_removes_pending_words() {
        let mut transfer = Transfer::default();
        transfer.set_available(true);
        let generation = transfer.begin(true).expect("encryption");
        let id = transfer
            .keep_after_success(generation, "file.erx".into(), words())
            .expect("offer after success");
        transfer.discard(&id);
        assert!(transfer.take(&id, "file.erx").is_none());

        let generation = transfer.begin(true).expect("second encryption");
        let id = transfer
            .keep_after_success(generation, "file.erx".into(), words())
            .expect("offer after success");
        assert!(transfer.begin(false).is_none());
        assert!(transfer.take(&id, "file.erx").is_none());
    }
}
