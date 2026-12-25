//! Isolated Windows Media Foundation (WMF) subsystem (`#[allow(unsafe_code)]` scoped strictly
//! to audited COM boundaries).

pub mod d3d11;
pub mod decoder;
pub mod memory_stream;
pub mod probe;
pub mod shared_texture;
pub mod synth;
pub mod wgl_interop;

use windows::Win32::Media::MediaFoundation::{
    MFShutdown, MFStartup, MFSTARTUP_NOSOCKET, MF_VERSION,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use crate::error::MediaError;

/// RAII guard for COM multithreaded apartment + Media Foundation startup with `MFSTARTUP_NOSOCKET`.
///
/// Passing `MFSTARTUP_NOSOCKET` guarantees WMF never initializes Winsock inside the
/// sandboxed Media Utility Process.
pub struct MfGuard {
    com_initialized: bool,
    mf_started: bool,
}

impl MfGuard {
    /// Initializes COM (MTA) and Media Foundation with `MFSTARTUP_NOSOCKET`.
    pub fn new() -> Result<Self, MediaError> {
        // SAFETY: Called once per worker thread/session; paired with CoUninitialize on drop
        // only if this guard actually succeeded in initializing COM (S_OK or S_FALSE).
        #[allow(unsafe_code)]
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let com_initialized = hr.is_ok();
        // RPC_E_CHANGED_MODE (0x80010106) means the caller already initialized COM as STA;
        // WMF can still run without calling CoUninitialize for a foreign apartment.
        if !com_initialized && hr.0 != -2_147_417_850 {
            return Err(MediaError::Decoder(format!(
                "CoInitializeEx failed: 0x{:08x}",
                hr.0
            )));
        }
        // SAFETY: MFStartup with MFSTARTUP_NOSOCKET disables WMF socket init and is paired
        // with MFShutdown in Drop.
        #[allow(unsafe_code)]
        let mf_res = unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) };
        if let Err(err) = mf_res {
            if com_initialized {
                // SAFETY: Balanced with successful CoInitializeEx above.
                #[allow(unsafe_code)]
                unsafe {
                    CoUninitialize();
                }
            }
            return Err(MediaError::Decoder(format!("MFStartup failed: {err}")));
        }
        Ok(Self {
            com_initialized,
            mf_started: true,
        })
    }
}

impl Drop for MfGuard {
    fn drop(&mut self) {
        if self.mf_started {
            // SAFETY: Balanced with successful MFStartup in MfGuard::new.
            #[allow(unsafe_code)]
            let _ = unsafe { MFShutdown() };
        }
        if self.com_initialized {
            // SAFETY: Balanced with successful CoInitializeEx in MfGuard::new.
            #[allow(unsafe_code)]
            unsafe {
                CoUninitialize();
            }
        }
    }
}
