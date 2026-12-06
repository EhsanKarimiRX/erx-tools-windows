//! File-level encrypt / decrypt: opens the files, runs the engine, writes
//! under temporary names and only renames when everything succeeded.
//!
//! Rules implemented here:
//! - the source file is only ever read, never changed or deleted;
//! - nothing existing is overwritten unless `overwrite` is true, and the
//!   source itself is never overwritten;
//! - on ANY error or cancel every temporary file is removed;
//! - the final rename happens only after all parts are complete;
//! - the output name of an encrypted file hides the file type; the original
//!   name is stored inside the encryption and restored when decrypting,
//!   after it passed `names::safe_file_name`.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::engine::{self, EncryptSettings};
use super::error::VaultError;
use super::names::{numbered_name, safe_file_name};
use super::parts::{
    MAX_PARTS, PartPaths, SplitReader, SplitWriter, part_path, random_token, temp_path,
};
use super::space;

/// Buffer between the zstd decoder and the output file.
const WRITE_BUFFER: usize = 1 << 20;
/// Windows antivirus can briefly lock a freshly written file.
const RENAME_ATTEMPTS: u32 = 5;
const RENAME_WAIT: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptFileSummary {
    /// Final paths of all parts, in order.
    pub parts: Vec<PathBuf>,
    /// Size of the source file.
    pub input_bytes: u64,
    /// Total size of all written files.
    pub output_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecryptFileSummary {
    pub output_path: PathBuf,
    pub output_bytes: u64,
}

/// `<out_dir>/<source file name>.erx` (keeps the original extension; the
/// app itself uses `hidden_output_path`).
pub fn default_output_path(source: &Path, out_dir: &Path) -> Option<PathBuf> {
    let mut name = source.file_name()?.to_os_string();
    name.push(".erx");
    Some(out_dir.join(name))
}

/// `<out_dir>/<source file name without its last extension>.erx`, so the
/// file type is not visible in the name of the encrypted file.
pub fn hidden_output_path(source: &Path, out_dir: &Path) -> Option<PathBuf> {
    let mut name = source.file_stem()?.to_os_string();
    name.push(".erx");
    Some(out_dir.join(name))
}

/// Suggested name of the restored file: a trailing `.erx` and then one
/// trailing three-digit part number are removed; if neither was there,
/// `.restored` is added.
pub fn default_restore_path(first_part: &Path, out_dir: &Path) -> Option<PathBuf> {
    let mut name = first_part.file_name()?.to_string_lossy().into_owned();
    let mut changed = false;
    if name.len() > 4 && name.to_ascii_lowercase().ends_with(".erx") {
        for _ in 0..4 {
            name.pop();
        }
        changed = true;
    }
    if let Some((stem, digits)) = name.rsplit_once('.')
        && digits.len() == 3
        && digits.bytes().all(|byte| byte.is_ascii_digit())
    {
        name = stem.to_owned();
        changed = true;
    }
    if !changed {
        name.push_str(".restored");
    }
    Some(out_dir.join(safe_file_name(&name).unwrap_or_else(|| "restored".to_owned())))
}

/// Every existing file that a new output with this base path would be in
/// the way of. Without splitting that is only `name.erx`; with splitting it
/// is the existing part names `name.001.erx` ... `name.999.erx` (never the
/// base itself). An unsplit output must not be blocked by unrelated files
/// that merely look like numbered parts, and a split output must not be
/// blocked by an unrelated `name.erx`.
pub fn find_conflicts(base: &Path, split: bool) -> Vec<PathBuf> {
    if !split {
        return if fs::symlink_metadata(base).is_ok() {
            vec![base.to_path_buf()]
        } else {
            Vec::new()
        };
    }
    let mut found = Vec::new();
    for index in 1..=MAX_PARTS {
        let path = part_path(base, true, index);
        if fs::symlink_metadata(&path).is_ok() {
            found.push(path);
        }
    }
    found
}

fn same_file(first: &Path, second: &Path) -> bool {
    match (fs::canonicalize(first), fs::canonicalize(second)) {
        (Ok(a), Ok(b)) => a == b,
        _ => first == second,
    }
}

#[cfg(windows)]
fn rename_without_replacement(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;

    // These paths have already been used with the filesystem or are assembled
    // from validated names. Absolute paths retain support for long paths.
    let wide_path = |path: &Path| -> io::Result<Vec<u16>> {
        let absolute = fs::canonicalize(
            path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new(".")),
        )?;
        let name = path
            .file_name()
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(absolute
            .join(name)
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect())
    };
    let from = wide_path(from)?;
    let to = wide_path(to)?;
    // SAFETY: both buffers are live NUL-terminated Windows paths.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
fn rename_without_replacement(from: &Path, to: &Path) -> io::Result<()> {
    if fs::symlink_metadata(to).is_ok() {
        return Err(io::Error::from(io::ErrorKind::AlreadyExists));
    }
    fs::rename(from, to)
}

pub(super) fn rename_with_retry(from: &Path, to: &Path, overwrite: bool) -> io::Result<()> {
    let mut attempt = 0;
    loop {
        let result = if overwrite {
            fs::rename(from, to)
        } else {
            rename_without_replacement(from, to)
        };
        match result {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Err(error),
            Err(error) => {
                attempt += 1;
                if attempt >= RENAME_ATTEMPTS {
                    return Err(error);
                }
                std::thread::sleep(RENAME_WAIT);
            }
        }
    }
}

pub(super) struct StagedEncryption {
    pub parts: Vec<PartPaths>,
    input_bytes: u64,
}

impl StagedEncryption {
    pub fn new(parts: Vec<PartPaths>, input_bytes: u64) -> Self {
        Self { parts, input_bytes }
    }

    /// Publish the finished set, keeping the previous outputs until every
    /// new part is in place. Roll back in reverse order on failure.
    pub fn commit(
        &self,
        base: &Path,
        split: bool,
        overwrite: bool,
    ) -> Result<EncryptFileSummary, VaultError> {
        let mut output_bytes = 0u64;
        for part in &self.parts {
            output_bytes = output_bytes.saturating_add(fs::metadata(&part.temp)?.len());
        }
        let conflicts = find_conflicts(base, split);
        if !overwrite && !conflicts.is_empty() {
            return Err(VaultError::OutputExists);
        }
        for path in &conflicts {
            if !fs::symlink_metadata(path)?.is_file() {
                return Err(VaultError::OutputExists);
            }
        }
        if !split {
            let part = self.parts.first().ok_or(VaultError::Internal)?;
            rename_with_retry(&part.temp, &part.final_path, overwrite).map_err(publish_error)?;
        } else {
            let token = random_token()?;
            let mut previous = Vec::new();
            let mut published = Vec::new();
            let result = (|| -> io::Result<()> {
                for path in &conflicts {
                    let mut backup = path.as_os_str().to_owned();
                    backup.push(format!(".{token}.erxrollback"));
                    let backup = PathBuf::from(backup);
                    rename_with_retry(path, &backup, false)?;
                    previous.push((path, backup));
                }
                for part in self.parts.iter().rev() {
                    rename_with_retry(&part.temp, &part.final_path, false)?;
                    published.push(part);
                }
                Ok(())
            })();
            if let Err(error) = result {
                for part in published.into_iter().rev() {
                    let _ = rename_with_retry(&part.final_path, &part.temp, false);
                }
                for (path, backup) in previous.into_iter().rev() {
                    let _ = rename_with_retry(&backup, path, false);
                }
                return Err(publish_error(error));
            }
            for (_, backup) in previous {
                let _ = fs::remove_file(backup);
            }
        }
        Ok(EncryptFileSummary {
            parts: self
                .parts
                .iter()
                .map(|part| part.final_path.clone())
                .collect(),
            input_bytes: self.input_bytes,
            output_bytes,
        })
    }
}

impl Drop for StagedEncryption {
    fn drop(&mut self) {
        for part in &self.parts {
            let _ = fs::remove_file(&part.temp);
        }
    }
}

pub(super) fn publish_error(error: io::Error) -> VaultError {
    if error.kind() == io::ErrorKind::AlreadyExists {
        VaultError::OutputExists
    } else {
        VaultError::Io
    }
}

#[cfg(test)]
pub fn encrypt_file(
    source: &Path,
    base: &Path,
    part_limit: Option<u64>,
    passphrase: &str,
    settings: &EncryptSettings,
    overwrite: bool,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<EncryptFileSummary, VaultError> {
    stage_file(
        source, base, part_limit, passphrase, settings, overwrite, progress,
    )?
    .commit(base, part_limit.is_some(), overwrite)
}

/// Encrypts `source` into `base` (`name.erx`, or `name.001.erx`... when
/// `part_limit` is set). The original file name is stored inside the
/// encryption.
///
/// `progress(done, total)` counts source bytes; returning false cancels.
/// The caller decides about compression through `settings`.
pub(super) fn stage_file(
    source: &Path,
    base: &Path,
    part_limit: Option<u64>,
    passphrase: &str,
    settings: &EncryptSettings,
    overwrite: bool,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<StagedEncryption, VaultError> {
    let mut input = File::open(source).map_err(|_| VaultError::CannotOpenFile)?;
    let metadata = input.metadata().map_err(|_| VaultError::CannotOpenFile)?;
    if !metadata.is_file() {
        return Err(VaultError::CannotOpenFile);
    }
    let total = metadata.len();
    let original_name = source
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();

    let dir = match base.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    space::check_space_for_encrypt(dir, total, part_limit)?;

    let conflicts = find_conflicts(base, part_limit.is_some());
    if conflicts.iter().any(|path| same_file(path, source)) {
        return Err(VaultError::OutputIsSource);
    }
    if !overwrite && !conflicts.is_empty() {
        return Err(VaultError::OutputExists);
    }

    // Dropping the writer on any early return deletes the temporary files.
    let mut writer = SplitWriter::new(base, part_limit, random_token()?)?;
    engine::encrypt_stream_named(
        &mut input,
        &mut writer,
        passphrase,
        settings,
        &original_name,
        &mut |done: u64| progress(done, total),
    )?;
    Ok(StagedEncryption::new(writer.finish()?, total))
}

/// Deletes the temporary output file unless `keep` was set.
struct TempFile {
    path: PathBuf,
    keep: bool,
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Where a decrypted file goes.
#[derive(Clone, Copy)]
enum Target<'a> {
    /// Exactly this path; an existing file needs `overwrite`. Only the
    /// test helper `decrypt_file` builds it.
    #[cfg_attr(not(test), allow(dead_code))]
    Exact(&'a Path),
    /// The original name stored inside the file, in the folder of
    /// `fallback`. `fallback` itself is used when the stored name is empty
    /// or unsafe.
    Restore { fallback: &'a Path },
}

/// The final path for a restored file. An existing file is only replaced
/// when `overwrite` is true; otherwise a number is added to the name.
fn restored_path(
    fallback: &Path,
    stored_name: &str,
    first_part: &Path,
    reader: &SplitReader,
    overwrite: bool,
) -> Result<(PathBuf, bool), VaultError> {
    let dir = match fallback.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let wanted = match safe_file_name(stored_name) {
        Some(name) => dir.join(name),
        None => fallback.to_path_buf(),
    };
    if overwrite && !same_file(&wanted, first_part) && !reader.is_consumed_part(&wanted) {
        return Ok((wanted, true));
    }
    if fs::symlink_metadata(&wanted).is_err() {
        return Ok((wanted, false));
    }
    let base_name = wanted
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    for number in 1..1000u32 {
        let candidate = dir.join(numbered_name(&base_name, number));
        if fs::symlink_metadata(&candidate).is_err() {
            return Ok((candidate, false));
        }
    }
    Err(VaultError::OutputExists)
}

fn decrypt_inner<'a>(
    first_part: &Path,
    target: Target<'_>,
    typed_passphrase: impl Into<engine::DecryptWords<'a>>,
    overwrite: bool,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<DecryptFileSummary, VaultError> {
    let mut reader = SplitReader::open(first_part)?;
    let total = reader.logical_total();
    let base_path = match target {
        Target::Exact(path) => path,
        Target::Restore { fallback } => fallback,
    };
    if same_file(base_path, first_part) {
        return Err(VaultError::OutputIsSource);
    }
    if let Target::Exact(path) = target
        && path.exists()
        && !overwrite
    {
        return Err(VaultError::OutputExists);
    }

    let temp = temp_path(base_path, &random_token()?);
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(VaultError::from)?;
    // Declared before the writer, so the file handle is closed first and
    // the temporary file can then be deleted.
    let mut guard = TempFile {
        path: temp,
        keep: false,
    };
    let mut writer = BufWriter::with_capacity(WRITE_BUFFER, file);
    let summary = engine::decrypt_stream(
        &mut reader,
        &mut writer,
        typed_passphrase,
        &mut |done: u64| progress(done, total),
    )?;
    writer.flush().map_err(VaultError::from)?;
    let file = writer.into_inner().map_err(|_| VaultError::Io)?;
    file.sync_all().map_err(VaultError::from)?;
    drop(file);

    let (final_path, replace) = match target {
        Target::Exact(path) => {
            if same_file(path, first_part) || reader.is_consumed_part(path) {
                return Err(VaultError::OutputIsSource);
            }
            (path.to_path_buf(), overwrite)
        }
        Target::Restore { fallback } => {
            restored_path(fallback, &summary.meta.name, first_part, &reader, overwrite)?
        }
    };
    rename_with_retry(&guard.path, &final_path, replace).map_err(publish_error)?;
    guard.keep = true;
    Ok(DecryptFileSummary {
        output_path: final_path,
        output_bytes: summary.output_bytes,
    })
}

/// Decrypts the file set starting at `first_part` into exactly `out_path`.
///
/// `progress(done, total)` counts encrypted input bytes; returning false
/// cancels. The output is written under a temporary name and only
/// renamed once the integrity check passed.
#[cfg(test)]
pub fn decrypt_file(
    first_part: &Path,
    out_path: &Path,
    typed_passphrase: &str,
    overwrite: bool,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<DecryptFileSummary, VaultError> {
    decrypt_inner(
        first_part,
        Target::Exact(out_path),
        typed_passphrase,
        overwrite,
        progress,
    )
}

/// Decrypts the file set and gives the result its ORIGINAL name (stored
/// inside the encryption) in the folder of `fallback_path`. Unsafe or
/// missing names fall back to `fallback_path`. An existing file is never
/// replaced unless `overwrite` is true; a number is added instead.
pub fn decrypt_file_restoring_name<'a>(
    first_part: &Path,
    fallback_path: &Path,
    typed_passphrase: impl Into<engine::DecryptWords<'a>>,
    overwrite: bool,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<DecryptFileSummary, VaultError> {
    decrypt_inner(
        first_part,
        Target::Restore {
            fallback: fallback_path,
        },
        typed_passphrase,
        overwrite,
        progress,
    )
}
