//! Bounded, thread-safe in-memory COM `IMFByteStream` fed strictly from IPC chunks.
//!
//! Ensures the isolated Media Utility Process never opens untrusted files on disk.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};

use windows::Win32::Foundation::{E_ABORT, E_INVALIDARG, E_NOTIMPL, E_POINTER};
use windows::Win32::Media::MediaFoundation::{
    IMFAsyncCallback, IMFAsyncResult, IMFByteStream, IMFByteStream_Impl, MFCreateAsyncResult,
    MFInvokeCallback, MFBYTESTREAM_IS_READABLE, MFBYTESTREAM_IS_SEEKABLE, MFBYTESTREAM_SEEK_ORIGIN,
};

const MSO_BEGIN: MFBYTESTREAM_SEEK_ORIGIN = MFBYTESTREAM_SEEK_ORIGIN(0);
const MSO_CURRENT: MFBYTESTREAM_SEEK_ORIGIN = MFBYTESTREAM_SEEK_ORIGIN(1);
use windows_core::{implement, IUnknown, Interface, Ref, Result as WinResult, BOOL};

use crate::error::MediaError;

const MAX_PENDING_READS: usize = 64;

/// Shared bounded backing buffer for [`MemoryByteStream`].
#[derive(Debug)]
struct StreamBufferState {
    bytes: Vec<u8>,
    pos: u64,
    declared_length: Option<u64>,
    eof: bool,
    aborted: bool,
    max_bytes: usize,
}

/// Safe handle allowing the utility session to push compressed chunks and close cleanly.
#[derive(Clone, Debug)]
pub struct MemoryStreamHandle {
    inner: Arc<(Mutex<StreamBufferState>, Condvar)>,
}

impl MemoryStreamHandle {
    /// Creates a new bounded in-memory byte stream holding at most `max_bytes`.
    pub fn new(max_bytes: usize) -> Self {
        Self {
            inner: Arc::new((
                Mutex::new(StreamBufferState {
                    bytes: Vec::new(),
                    pos: 0,
                    declared_length: None,
                    eof: false,
                    aborted: false,
                    max_bytes,
                }),
                Condvar::new(),
            )),
        }
    }

    /// Sets the expected total byte length (e.g. from HTTP `Content-Length`).
    pub fn set_declared_length(&self, len: u64) {
        if let Ok(mut st) = self.inner.0.lock() {
            st.declared_length = Some(len);
        }
    }

    /// Appends compressed bytes, returning `Err(LimitExceeded)` if the cap would be breached.
    pub fn push(&self, chunk: &[u8]) -> Result<usize, MediaError> {
        let mut st = self
            .inner
            .0
            .lock()
            .map_err(|_| MediaError::Decoder(String::from("stream mutex poisoned")))?;
        if st.aborted {
            return Err(MediaError::Decoder(String::from("stream closed")));
        }
        let next = st.bytes.len().saturating_add(chunk.len());
        if next > st.max_bytes {
            return Err(MediaError::LimitExceeded {
                resource: "media_stream_buffer_bytes",
                actual: next,
                limit: st.max_bytes,
            });
        }
        st.bytes.extend_from_slice(chunk);
        self.inner.1.notify_all();
        Ok(st.bytes.len())
    }

    /// Marks end of stream and wakes any blocked `IMFByteStream::Read`.
    pub fn mark_eof(&self) {
        if let Ok(mut st) = self.inner.0.lock() {
            st.eof = true;
            if st.declared_length.is_none() {
                st.declared_length = Some(st.bytes.len() as u64);
            }
            self.inner.1.notify_all();
        }
    }

    /// Aborts any waiting read immediately and frees retained bytes.
    pub fn abort(&self) {
        if let Ok(mut st) = self.inner.0.lock() {
            st.aborted = true;
            st.eof = true;
            st.bytes.clear();
            st.bytes.shrink_to_fit();
            self.inner.1.notify_all();
        }
    }

    /// Current buffered byte count.
    pub fn buffered_len(&self) -> usize {
        self.inner.0.lock().map_or(0, |s| s.bytes.len())
    }

    /// Instantiates the COM `IMFByteStream` backed by this buffer.
    pub fn as_com_stream(&self) -> IMFByteStream {
        com_impl::new_stream(Arc::clone(&self.inner))
    }
}

// SAFETY: `windows_core::implement` generates COM vtable glue backed solely by safe
// `Arc<(Mutex<StreamBufferState>, Condvar)>` state.
#[allow(unsafe_code)]
mod com_impl {
    use super::*;

    pub(super) fn new_stream(inner: Arc<(Mutex<StreamBufferState>, Condvar)>) -> IMFByteStream {
        MemoryByteStream {
            inner,
            pending_reads: Mutex::new(HashMap::new()),
        }
        .into()
    }

    #[implement(IMFByteStream)]
    struct MemoryByteStream {
        inner: Arc<(Mutex<StreamBufferState>, Condvar)>,
        pending_reads: Mutex<HashMap<usize, u32>>,
    }

    impl IMFByteStream_Impl for MemoryByteStream_Impl {
        fn GetCapabilities(&self) -> WinResult<u32> {
            Ok(MFBYTESTREAM_IS_READABLE | MFBYTESTREAM_IS_SEEKABLE)
        }

        fn GetLength(&self) -> WinResult<u64> {
            let st = self.inner.0.lock().map_err(|_| E_ABORT)?;
            Ok(st.declared_length.unwrap_or(st.bytes.len() as u64))
        }

        fn SetLength(&self, _qwlength: u64) -> WinResult<()> {
            Err(E_NOTIMPL.into())
        }

        fn GetCurrentPosition(&self) -> WinResult<u64> {
            let st = self.inner.0.lock().map_err(|_| E_ABORT)?;
            Ok(st.pos)
        }

        fn SetCurrentPosition(&self, qwposition: u64) -> WinResult<()> {
            let mut st = self.inner.0.lock().map_err(|_| E_ABORT)?;
            st.pos = qwposition;
            Ok(())
        }

        fn IsEndOfStream(&self) -> WinResult<BOOL> {
            let st = self.inner.0.lock().map_err(|_| E_ABORT)?;
            let eof = st.eof && st.pos >= st.bytes.len() as u64;
            Ok(BOOL::from(eof))
        }

        fn Read(&self, pb: *mut u8, cb: u32, pcbread: *mut u32) -> WinResult<()> {
            if pb.is_null() || pcbread.is_null() {
                return Err(E_POINTER.into());
            }
            let mut st = self.inner.0.lock().map_err(|_| E_ABORT)?;
            while !st.aborted && !st.eof && st.pos >= st.bytes.len() as u64 {
                st = self.inner.1.wait(st).map_err(|_| E_ABORT)?;
            }
            if st.aborted {
                return Err(E_ABORT.into());
            }
            let available = (st.bytes.len() as u64).saturating_sub(st.pos);
            let to_copy = available.min(u64::from(cb)) as usize;
            if to_copy > 0 {
                let start = st.pos as usize;
                // SAFETY: Caller guarantees `pb` is writable for `cb >= to_copy` bytes and
                // `pcbread` is a valid non-null `*mut u32`. We checked both for null above.
                unsafe {
                    std::ptr::copy_nonoverlapping(st.bytes[start..].as_ptr(), pb, to_copy);
                }
                st.pos += to_copy as u64;
            }
            // SAFETY: `pcbread` was verified non-null above.
            unsafe {
                *pcbread = to_copy as u32;
            }
            Ok(())
        }

        fn BeginRead(
            &self,
            pb: *mut u8,
            cb: u32,
            pcallback: Ref<IMFAsyncCallback>,
            punkstate: Ref<IUnknown>,
        ) -> WinResult<()> {
            if pb.is_null() {
                return Err(E_POINTER.into());
            }
            let cb_obj = pcallback.ok()?;
            let mut bytes_read: u32 = 0;
            // Complete the bounded read synchronously before invoking the WMF async callback,
            // ensuring `pb` is populated strictly while WMF guarantees it remains valid.
            let read_res = self.Read(pb, cb, &raw mut bytes_read);
            // SAFETY: Creating standard WMF IMFAsyncResult referencing caller callback & state.
            let async_res: IMFAsyncResult =
                unsafe { MFCreateAsyncResult(None, cb_obj, punkstate.as_ref())? };
            if let Err(ref e) = read_res {
                // SAFETY: Valid newly created IMFAsyncResult.
                unsafe {
                    let _ = async_res.SetStatus(e.code());
                }
            } else if let Ok(mut pending) = self.pending_reads.lock() {
                if pending.len() >= MAX_PENDING_READS {
                    pending.clear();
                }
                pending.insert(async_res.as_raw() as usize, bytes_read);
            }
            // SAFETY: Invokes WMF's callback on its async work queue; matches EndRead.
            unsafe {
                MFInvokeCallback(&async_res)?;
            }
            Ok(())
        }

        fn EndRead(&self, presult: Ref<IMFAsyncResult>) -> WinResult<u32> {
            let res = presult.ok()?;
            let key = res.as_raw() as usize;
            let count = self
                .pending_reads
                .lock()
                .map_err(|_| E_ABORT)?
                .remove(&key)
                .unwrap_or(0);
            // SAFETY: Querying status set in BeginRead on the same IMFAsyncResult.
            unsafe {
                res.GetStatus()?;
            }
            Ok(count)
        }

        fn Write(&self, _pb: *const u8, _cb: u32) -> WinResult<u32> {
            Err(E_NOTIMPL.into())
        }

        fn BeginWrite(
            &self,
            _pb: *const u8,
            _cb: u32,
            _pcallback: Ref<IMFAsyncCallback>,
            _punkstate: Ref<IUnknown>,
        ) -> WinResult<()> {
            Err(E_NOTIMPL.into())
        }

        fn EndWrite(&self, _presult: Ref<IMFAsyncResult>) -> WinResult<u32> {
            Err(E_NOTIMPL.into())
        }

        fn Seek(
            &self,
            seekorigin: MFBYTESTREAM_SEEK_ORIGIN,
            llseekoffset: i64,
            _dwseekflags: u32,
        ) -> WinResult<u64> {
            let mut st = self.inner.0.lock().map_err(|_| E_ABORT)?;
            let base = if seekorigin == MSO_BEGIN {
                0_i128
            } else if seekorigin == MSO_CURRENT {
                i128::from(st.pos)
            } else {
                return Err(E_INVALIDARG.into());
            };
            let target = base + i128::from(llseekoffset);
            if target < 0 {
                return Err(E_INVALIDARG.into());
            }
            let max_len = st.declared_length.unwrap_or(st.bytes.len() as u64);
            st.pos = (target as u64).min(max_len);
            Ok(st.pos)
        }

        fn Flush(&self) -> WinResult<()> {
            Ok(())
        }

        fn Close(&self) -> WinResult<()> {
            if let Ok(mut pending) = self.pending_reads.lock() {
                pending.clear();
            }
            if let Ok(mut st) = self.inner.0.lock() {
                st.aborted = true;
                st.eof = true;
                self.inner.1.notify_all();
            }
            Ok(())
        }
    }
}
