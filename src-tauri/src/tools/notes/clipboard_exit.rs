//! A private pipe closes even when Windows terminates the writer without
//! running destructors. Only a sequence and random owner marker cross it.
use super::{ClipboardApi, WinClipboard};
use std::io::{self, Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{ChildStdin, Command, Stdio};
use std::time::Duration;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

const MODE: &str = "--erx-clipboard-guard";

pub(super) fn start() -> io::Result<ChildStdin> {
    let mut command = Command::new(std::env::current_exe()?);
    #[cfg(not(test))]
    command.arg(MODE);
    #[cfg(test)]
    command
        .args([
            "--exact",
            "tools::notes::clipboard::exit_guard::test_guard_entry",
            "--ignored",
        ])
        .env("ERX_TEST_PIPE", "1");
    let mut child = command
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Windows releases the process handle when Child drops. The pipe alone
    // controls the lifetime of this helper.
    child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("Missing guard pipe"))
}

pub(super) fn publish(pipe: &mut impl Write, sequence: u32, owner: [u8; 16]) -> io::Result<()> {
    let mut record = [0; 20];
    record[..4].copy_from_slice(&sequence.to_le_bytes());
    record[4..].copy_from_slice(&owner);
    pipe.write_all(&record)
}

fn last_record(mut pipe: impl Read) -> Option<(u32, [u8; 16])> {
    let mut last = None;
    let mut record = [0; 20];
    while pipe.read_exact(&mut record).is_ok() {
        let (sequence, owner) = record.split_at(4);
        last = Some((
            u32::from_le_bytes(sequence.try_into().unwrap()),
            owner.try_into().unwrap(),
        ));
    }
    last
}

fn watch() {
    let Some((sequence, owner)) = last_record(io::stdin().lock()) else {
        return;
    };
    let mut clipboard = WinClipboard::default();
    if clipboard.current_sequence() != sequence {
        return;
    }
    let format = WinClipboard::owner_format();
    if format == 0 {
        return;
    }
    clipboard.owner = Some((format, owner));
    // A clipboard reader may still be holding it when the parent dies.
    // clear() rechecks both identifiers under the Windows lock on every try.
    for _ in 0..12 {
        if clipboard.clear(sequence).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(75));
    }
}

pub(crate) fn run_if_requested() -> bool {
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new(MODE)) {
        return false;
    }
    watch();
    true
}

#[cfg(test)]
#[test]
#[ignore = "private child entry for the real clipboard tests"]
fn test_guard_entry() {
    if std::env::var_os("ERX_TEST_PIPE").is_some() {
        watch();
    }
}

#[test]
fn partial_record_cannot_mix_two_owners() {
    let mut data = Vec::new();
    publish(&mut data, 1, [3; 16]).unwrap();
    publish(&mut data, 2, [4; 16]).unwrap();
    assert_eq!(last_record(&data[..19]), None);
    assert_eq!(last_record(&data[..39]), Some((1, [3; 16])));
    assert_eq!(last_record(data.as_slice()), Some((2, [4; 16])));
}
