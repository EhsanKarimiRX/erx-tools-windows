//! Windows Hello key operations. Only the Windows provider sees the PIN.
use super::error::NotesError::{self, HelloUnavailable};
use std::ptr::null_mut;
use windows_sys::Win32::System::TpmBaseServices::{
    TPM_DEVICE_INFO, TPM_VERSION_12, TPM_VERSION_20, Tbsi_GetDeviceInfo,
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::{
        Authorization::ConvertSidToStringSidW, Cryptography::*, GetTokenInformation, TOKEN_USER,
        TokenUser,
    },
};
use windows_sys::core::w;
use zeroize::Zeroizing;

fn detected_tpm(result: u32, version: u32) -> bool {
    result == 0 && matches!(version, TPM_VERSION_12 | TPM_VERSION_20)
}

/// Query TBS without creating a key or displaying a verification prompt.
pub fn has_tpm() -> bool {
    let mut info = TPM_DEVICE_INFO::default();
    // SAFETY: the writable buffer is exactly the size passed to TBS.
    let result = unsafe { Tbsi_GetDeviceInfo(size_of_val(&info) as u32, (&raw mut info).cast()) };
    detected_tpm(result, info.tpmVersion)
}

#[test]
#[ignore = "Requires a Windows device with an available TPM"]
fn detect_local_tpm() {
    assert!(has_tpm());
}

#[test]
fn tpm_detection_requires_a_successful_query_and_known_version() {
    use windows_sys::Win32::Foundation::TBS_E_TPM_NOT_FOUND;
    assert!(!detected_tpm(TBS_E_TPM_NOT_FOUND as u32, 0));
    assert!(!detected_tpm(1, TPM_VERSION_20));
    assert!(!detected_tpm(0, 0));
    assert!(detected_tpm(0, TPM_VERSION_12));
    assert!(detected_tpm(0, TPM_VERSION_20));
}

const BLOCK: usize = 256;
pub const WRAPPED: usize = BLOCK * 2;

#[derive(Clone, Copy, PartialEq)]
enum Provider {
    Hello,
    Platform,
}
pub const MAGIC: &[u8; 8] = b"ERXHEL01";
pub type Secret = Zeroizing<[u8; 32]>;

#[track_caller]
fn check(status: i32) -> Result<(), NotesError> {
    if status == 0 {
        Ok(())
    } else {
        #[cfg(test)]
        eprintln!(
            "Windows Hello provider error {status:#x} at {}",
            std::panic::Location::caller()
        );
        if matches!(status as u32, 0x80090036 | 0x800704c7) {
            return Err(NotesError::HelloCancelled);
        }
        Err(HelloUnavailable)
    }
}

struct Handle(usize);
impl Drop for Handle {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe {
                NCryptFreeObject(self.0);
            }
        }
    }
}

fn key_name(id: &[u8; 16]) -> Result<Vec<u16>, NotesError> {
    // TOKEN_USER and the largest supported SID fit in this aligned buffer.
    let mut buffer = [0usize; 64];
    let mut size = 0;
    let mut raw = null_mut();
    unsafe {
        // GetCurrentProcessToken() pseudo-handle from processthreadsapi.h.
        if GetTokenInformation(
            -4isize as *mut _,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
            &mut size,
        ) == 0
        {
            return Err(HelloUnavailable);
        }
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        if ConvertSidToStringSidW(user.User.Sid, &mut raw) == 0 {
            return Err(HelloUnavailable);
        }
        let mut len = 0;
        while *raw.add(len) != 0 {
            len += 1;
        }
        let sid = String::from_utf16(std::slice::from_raw_parts(raw, len));
        LocalFree(raw.cast());
        let name = format!(
            "{}//ERXTools//Notes-{:032x}",
            sid.map_err(|_| HelloUnavailable)?,
            u128::from_le_bytes(*id)
        );
        Ok(name.encode_utf16().chain([0]).collect())
    }
}

impl Handle {
    fn set(&self, property: *const u16, value: &[u8]) -> Result<(), NotesError> {
        unsafe {
            check(NCryptSetProperty(
                self.0,
                property,
                value.as_ptr(),
                value.len() as u32,
                0,
            ))
        }
    }
    fn get(&self, property: *const u16) -> Result<u32, NotesError> {
        let mut bytes = [0; 4];
        let mut size = 0;
        unsafe {
            check(NCryptGetProperty(
                self.0,
                property,
                bytes.as_mut_ptr(),
                4,
                &mut size,
                0,
            ))?;
        }
        if size != 4 {
            return Err(HelloUnavailable);
        }
        Ok(u32::from_le_bytes(bytes))
    }
    fn open(kind: Provider, id: &[u8; 16], create: bool, hwnd: isize) -> Result<Self, NotesError> {
        let name = match kind {
            Provider::Hello => key_name(id)?,
            Provider::Platform => format!("ERXTools-Notes-{:032x}", u128::from_le_bytes(*id))
                .encode_utf16()
                .chain([0])
                .collect(),
        };
        let mut provider = Handle(0);
        let mut key = Handle(0);
        unsafe {
            check(NCryptOpenStorageProvider(
                &mut provider.0,
                match kind {
                    Provider::Hello => MS_NGC_KEY_STORAGE_PROVIDER,
                    Provider::Platform => MS_PLATFORM_KEY_STORAGE_PROVIDER,
                },
                0,
            ))?;
            if kind == Provider::Platform
                && provider.get(NCRYPT_IMPL_TYPE_PROPERTY)? & NCRYPT_IMPL_HARDWARE_FLAG == 0
            {
                return Err(HelloUnavailable);
            }
            if create {
                check(NCryptCreatePersistedKey(
                    provider.0,
                    &mut key.0,
                    BCRYPT_RSA_ALGORITHM,
                    name.as_ptr(),
                    0,
                    0,
                ))?;
                key.set(NCRYPT_LENGTH_PROPERTY, &2048u32.to_le_bytes())?;
                key.set(NCRYPT_KEY_USAGE_PROPERTY, &1u32.to_le_bytes())?;
                if kind == Provider::Hello {
                    key.set(w!("NgcCacheType"), &1u32.to_le_bytes())?;
                }
                if kind == Provider::Hello && hwnd != 0 {
                    key.set(NCRYPT_WINDOW_HANDLE_PROPERTY, &hwnd.to_le_bytes())?;
                }
                check(NCryptFinalizeKey(key.0, 0))?;
            } else {
                check(NCryptOpenKey(provider.0, &mut key.0, name.as_ptr(), 0, 0))?;
            }
        }
        Ok(key)
    }

    fn verify(&self, kind: Provider, hwnd: isize) -> Result<(), NotesError> {
        // Some TPM providers report both signing and decryption on RSA keys.
        let usage = self.get(NCRYPT_KEY_USAGE_PROPERTY)?;
        if self.get(NCRYPT_EXPORT_POLICY_PROPERTY)? != 0
            || !(usage == 1 || (kind == Provider::Platform && usage == 3))
        {
            return Err(HelloUnavailable);
        }
        if kind == Provider::Platform {
            return Ok(());
        }
        if self.get(w!("NgcCacheType"))? != 1 {
            return Err(HelloUnavailable);
        }
        if hwnd != 0 {
            self.set(NCRYPT_WINDOW_HANDLE_PROPERTY, &hwnd.to_le_bytes())?;
        }
        self.set(w!("PinCacheIsGestureRequired"), &1u32.to_le_bytes())
    }
}

fn padding() -> BCRYPT_OAEP_PADDING_INFO {
    BCRYPT_OAEP_PADDING_INFO {
        pszAlgId: BCRYPT_SHA256_ALGORITHM,
        pbLabel: null_mut(),
        cbLabel: 0,
    }
}

fn delete(kind: Provider, id: &[u8; 16], hwnd: isize) {
    if let Ok(mut key) = Handle::open(kind, id, false, hwnd) {
        unsafe {
            if NCryptDeleteKey(key.0, NCRYPT_SILENT_FLAG) == 0 {
                key.0 = 0;
            }
        }
    }
}

pub fn remove(id: &[u8; 16], hwnd: isize) {
    delete(Provider::Platform, id, hwnd);
    delete(Provider::Hello, id, hwnd);
}

// The Passport KSP rejects OAEP on supported Windows 11 builds.
// Its input is an independent random share. Neither provider receives the body key.
fn padding_args(kind: Provider, info: &BCRYPT_OAEP_PADDING_INFO) -> (*const std::ffi::c_void, u32) {
    match kind {
        Provider::Platform => (std::ptr::from_ref(info).cast(), NCRYPT_PAD_OAEP_FLAG),
        Provider::Hello => (std::ptr::null(), NCRYPT_PAD_PKCS1_FLAG),
    }
}

fn encrypt(
    kind: Provider,
    key: &Handle,
    secret: &Secret,
    out: &mut [u8],
) -> Result<(), NotesError> {
    let info = padding();
    let (params, flags) = padding_args(kind, &info);
    let mut size = 0;
    unsafe {
        check(NCryptEncrypt(
            key.0,
            secret.as_ptr(),
            32,
            params,
            out.as_mut_ptr(),
            out.len() as u32,
            &mut size,
            flags,
        ))?;
    }
    if size as usize != BLOCK {
        return Err(HelloUnavailable);
    }
    Ok(())
}

// Two independent 2-of-2 shares. The Passport provider enforces user
// verification and the Platform provider enforces TPM residency.
pub fn enroll(id: &[u8; 16], secret: &Secret, hwnd: isize) -> Result<[u8; WRAPPED], NotesError> {
    let mut mask = Zeroizing::new([0; 32]);
    getrandom::fill(mask.as_mut()).map_err(|_| NotesError::RandomUnavailable)?;
    let mut masked = secret.clone();
    for i in 0..32 {
        masked[i] ^= mask[i];
    }
    let platform = Handle::open(Provider::Platform, id, true, hwnd)?;
    let mut created_hello = false;
    let result = (|| {
        platform.verify(Provider::Platform, hwnd)?;
        let mut wrapped = [0; WRAPPED];
        encrypt(Provider::Platform, &platform, &mask, &mut wrapped[..BLOCK])?;
        let hello = Handle::open(Provider::Hello, id, true, hwnd)?;
        created_hello = true;
        hello.verify(Provider::Hello, hwnd)?;
        encrypt(Provider::Hello, &hello, &masked, &mut wrapped[BLOCK..])?;
        if *unwrap_key(id, &wrapped, hwnd)? != **secret {
            return Err(HelloUnavailable);
        }
        Ok(wrapped)
    })();
    drop(platform);
    if result.is_err() {
        delete(Provider::Platform, id, hwnd);
        if created_hello {
            delete(Provider::Hello, id, hwnd);
        }
    }
    result
}

fn decrypt(kind: Provider, id: &[u8; 16], block: &[u8], hwnd: isize) -> Result<Secret, NotesError> {
    let key = Handle::open(kind, id, false, hwnd)?;
    key.verify(kind, hwnd)?;
    let mut plain = Zeroizing::new([0u8; BLOCK]);
    let mut size = 0;
    let info = padding();
    let (params, flags) = padding_args(kind, &info);
    unsafe {
        check(NCryptDecrypt(
            key.0,
            block.as_ptr(),
            block.len() as u32,
            params,
            plain.as_mut_ptr(),
            BLOCK as u32,
            &mut size,
            flags,
        ))?;
    }
    if size != 32 {
        return Err(HelloUnavailable);
    }
    let mut secret = Zeroizing::new([0; 32]);
    secret.copy_from_slice(&plain[..32]);
    Ok(secret)
}

pub fn unwrap_key(
    id: &[u8; 16],
    wrapped: &[u8; WRAPPED],
    hwnd: isize,
) -> Result<Secret, NotesError> {
    let mask = decrypt(Provider::Platform, id, &wrapped[..BLOCK], hwnd)?;
    let mut secret = decrypt(Provider::Hello, id, &wrapped[BLOCK..], hwnd)?;
    for i in 0..32 {
        secret[i] ^= mask[i];
    }
    Ok(secret)
}

#[cfg(test)]
#[test]
#[ignore = "Creates a disposable Windows Hello key and requires two Windows prompts"]
fn hardware_round_trip() {
    assert!(has_tpm());
    let id = super::crypto::Randomness::random().unwrap().uuid;
    let secret = Zeroizing::new([42; 32]);
    let hwnd = 0;
    let wrapped = enroll(&id, &secret, hwnd).expect("Hello enrollment failed");
    let opened = unwrap_key(&id, &wrapped, hwnd);
    remove(&id, hwnd);
    assert!(opened.is_ok_and(|key| *key == *secret));
}
