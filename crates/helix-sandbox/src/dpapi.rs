//! Windows DPAPI encryption/decryption wrapper with strict bounds and memory zeroing.
//!
//! All `unsafe` Win32 FFI calls are isolated in this module with explicit `// SAFETY:` comments
//! (ADR-0040). Non-Windows targets return an explicit unsupported error.

/// Maximum plaintext or ciphertext payload size accepted by DPAPI helpers (4 MiB).
pub const MAX_DPAPI_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;

/// Encrypts `plaintext` using Windows DPAPI (`CryptProtectData`) bound to the current user and
/// optional domain `entropy`.
///
/// Uses `CRYPTPROTECT_UI_FORBIDDEN` so no interactive prompt is ever displayed, and frees the
/// DPAPI-allocated output buffer with `LocalFree` after copying it into a Rust `Vec<u8>`.
///
/// # Errors
/// Returns an error string if the input exceeds [`MAX_DPAPI_PAYLOAD_BYTES`], DPAPI is unavailable
/// on this platform, or `CryptProtectData` fails.
#[cfg(windows)]
pub fn dpapi_protect(plaintext: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
    use std::ptr;
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    validate_payload_bounds(plaintext.len(), "plaintext")?;
    validate_payload_bounds(entropy.len(), "entropy")?;

    let in_blob = make_input_blob(plaintext);
    let entropy_blob = make_input_blob(entropy);
    let entropy_ptr = if entropy.is_empty() {
        ptr::null()
    } else {
        &raw const entropy_blob
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };

    // SAFETY: `in_blob` and optional `entropy_blob` reference valid slices for the duration of
    // this synchronous call (or NULL/0 when empty). `CryptProtectData` only reads input blobs and
    // populates `out_blob` with a `LocalAlloc`-backed buffer owned by the caller.
    #[allow(unsafe_code)]
    let ok = unsafe {
        CryptProtectData(
            &raw const in_blob,
            ptr::null(),
            entropy_ptr,
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &raw mut out_blob,
        )
    };
    if ok == 0 {
        // SAFETY: `GetLastError` is thread-local and takes no pointers.
        #[allow(unsafe_code)]
        let err = unsafe { GetLastError() };
        return Err(format!("CryptProtectData failed (Win32 error {err})"));
    }

    let _guard = DpapiBlobGuard {
        ptr: out_blob.pbData,
        len: usize::try_from(out_blob.cbData).unwrap_or(0),
        zero_on_drop: false,
    };
    copy_output_blob(&out_blob, "CryptProtectData")
}

/// Decrypts `ciphertext` using Windows DPAPI (`CryptUnprotectData`) bound to the current user and
/// optional domain `entropy`.
///
/// Uses `CRYPTPROTECT_UI_FORBIDDEN` and securely zeroes the decrypted `pbData` buffer with
/// `std::ptr::write_bytes` before releasing it via `LocalFree`.
///
/// # Errors
/// Returns an error string if `ciphertext` is empty or oversized, `entropy` is oversized, DPAPI is
/// unavailable on this platform, or decryption/integrity verification fails.
#[cfg(windows)]
pub fn dpapi_unprotect(ciphertext: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
    use std::ptr;
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    if ciphertext.is_empty() {
        return Err(String::from("DPAPI ciphertext must not be empty"));
    }
    validate_payload_bounds(ciphertext.len(), "ciphertext")?;
    validate_payload_bounds(entropy.len(), "entropy")?;

    let in_blob = make_input_blob(ciphertext);
    let entropy_blob = make_input_blob(entropy);
    let entropy_ptr = if entropy.is_empty() {
        ptr::null()
    } else {
        &raw const entropy_blob
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };

    // SAFETY: `in_blob` and optional `entropy_blob` reference valid slices for the duration of
    // this synchronous call. `CryptUnprotectData` only reads input blobs and writes a
    // `LocalAlloc`-backed buffer into `out_blob`.
    #[allow(unsafe_code)]
    let ok = unsafe {
        CryptUnprotectData(
            &raw const in_blob,
            ptr::null_mut(),
            entropy_ptr,
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &raw mut out_blob,
        )
    };
    if ok == 0 {
        // SAFETY: `GetLastError` is thread-local and takes no pointers.
        #[allow(unsafe_code)]
        let err = unsafe { GetLastError() };
        return Err(format!("CryptUnprotectData failed (Win32 error {err})"));
    }

    let _guard = DpapiBlobGuard {
        ptr: out_blob.pbData,
        len: usize::try_from(out_blob.cbData).unwrap_or(0),
        zero_on_drop: true,
    };
    copy_output_blob(&out_blob, "CryptUnprotectData")
}

/// Non-Windows fallback returning an explicit unsupported error.
///
/// # Errors
/// Always returns an unsupported-platform error on non-Windows hosts.
#[cfg(not(windows))]
pub fn dpapi_protect(_plaintext: &[u8], _entropy: &[u8]) -> Result<Vec<u8>, String> {
    Err(String::from("DPAPI is not supported on this platform"))
}

/// Non-Windows fallback returning an explicit unsupported error.
///
/// # Errors
/// Always returns an unsupported-platform error on non-Windows hosts.
#[cfg(not(windows))]
pub fn dpapi_unprotect(_ciphertext: &[u8], _entropy: &[u8]) -> Result<Vec<u8>, String> {
    Err(String::from("DPAPI is not supported on this platform"))
}

#[cfg(windows)]
fn validate_payload_bounds(len: usize, label: &str) -> Result<(), String> {
    if len > MAX_DPAPI_PAYLOAD_BYTES {
        return Err(format!(
            "DPAPI {label} exceeds maximum size ({len} > {MAX_DPAPI_PAYLOAD_BYTES} bytes)"
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn make_input_blob(data: &[u8]) -> windows_sys::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB {
    let cb_data = u32::try_from(data.len()).unwrap_or(u32::MAX);
    // Rust slices always yield a non-null pointer; Windows DPAPI requires non-null `pbData`
    // even when `cbData == 0` on some builds (otherwise fails with ERROR_INVALID_PARAMETER).
    // DPAPI treats input `CRYPT_INTEGER_BLOB` buffers as read-only.
    let pb_data = data.as_ptr().cast_mut();
    windows_sys::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB {
        cbData: cb_data,
        pbData: pb_data,
    }
}

#[cfg(windows)]
fn copy_output_blob(
    blob: &windows_sys::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB,
    api_name: &str,
) -> Result<Vec<u8>, String> {
    let len = usize::try_from(blob.cbData)
        .map_err(|_| format!("{api_name} output size does not fit in usize"))?;
    if len == 0 {
        return Ok(Vec::new());
    }
    if blob.pbData.is_null() {
        return Err(format!(
            "{api_name} returned NULL pbData for non-empty output ({len} bytes)"
        ));
    }
    // SAFETY: `blob.pbData` is non-null and valid for reading `len` bytes until `_guard` drops.
    #[allow(unsafe_code)]
    let slice = unsafe { std::slice::from_raw_parts(blob.pbData, len) };
    Ok(slice.to_vec())
}

#[cfg(windows)]
struct DpapiBlobGuard {
    ptr: *mut u8,
    len: usize,
    zero_on_drop: bool,
}

#[cfg(windows)]
impl Drop for DpapiBlobGuard {
    fn drop(&mut self) {
        if self.ptr.is_null() {
            return;
        }
        if self.zero_on_drop && self.len > 0 {
            // SAFETY: `self.ptr` is an exclusively owned `LocalAlloc` buffer of at least
            // `self.len` bytes returned by `CryptUnprotectData`.
            #[allow(unsafe_code)]
            unsafe {
                std::ptr::write_bytes(self.ptr, 0, self.len);
            }
            std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
        }
        // SAFETY: `self.ptr` was allocated by Windows DPAPI via `LocalAlloc` and is freed once.
        #[allow(unsafe_code)]
        unsafe {
            let _ = windows_sys::Win32::Foundation::LocalFree(self.ptr.cast());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn dpapi_round_trip_hides_plaintext() {
        let secret = b"helix-super-secret-password-9f8e7d6c";
        let entropy = b"helix-browser:vault:v1:default";

        let ciphertext = dpapi_protect(secret, entropy).expect("dpapi_protect should succeed");
        assert_ne!(ciphertext.len(), 0);
        assert!(
            !ciphertext.windows(secret.len()).any(|w| w == secret),
            "DPAPI ciphertext must never contain raw plaintext bytes"
        );

        let recovered = dpapi_unprotect(&ciphertext, entropy).expect("dpapi_unprotect succeeds");
        assert_eq!(recovered.as_slice(), secret);
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_wrong_entropy_fails() {
        let secret = b"correct-horse-battery-staple";
        let ciphertext = dpapi_protect(secret, b"profile-alpha").expect("protect ok");
        assert!(dpapi_unprotect(&ciphertext, b"profile-beta").is_err());
        assert!(dpapi_unprotect(&ciphertext, b"").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_tampered_ciphertext_fails() {
        let secret = b"integrity-protected-payload";
        let entropy = b"helix-browser:vault:v1:test";
        let mut ciphertext = dpapi_protect(secret, entropy).expect("protect ok");
        let mid = ciphertext.len() / 2;
        ciphertext[mid] ^= 0xFF;
        assert!(dpapi_unprotect(&ciphertext, entropy).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_empty_and_oversized_handling() {
        let entropy = b"helix-browser:vault:v1:empty";
        let encrypted_empty = dpapi_protect(b"", entropy).expect("empty plaintext encrypts");
        assert_ne!(encrypted_empty.len(), 0);
        let decrypted_empty =
            dpapi_unprotect(&encrypted_empty, entropy).expect("empty plaintext decrypts");
        assert_eq!(decrypted_empty, [] as [u8; 0]);

        assert!(dpapi_unprotect(b"", entropy).is_err());

        let oversized = vec![0x41_u8; MAX_DPAPI_PAYLOAD_BYTES + 1];
        assert!(dpapi_protect(&oversized, entropy).is_err());
        assert!(dpapi_unprotect(&oversized, entropy).is_err());
        assert!(dpapi_protect(b"ok", &oversized).is_err());
        assert!(dpapi_unprotect(&encrypted_empty, &oversized).is_err());
    }

    #[cfg(not(windows))]
    #[test]
    fn dpapi_non_windows_returns_unsupported() {
        assert!(dpapi_protect(b"secret", b"entropy").is_err());
        assert!(dpapi_unprotect(b"cipher", b"entropy").is_err());
    }
}
