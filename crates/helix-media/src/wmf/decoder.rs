//! Real WMF `IMFSourceReader` decoder reading exclusively from an in-memory `IMFByteStream`.

use std::sync::Arc;

use windows::Win32::Media::MediaFoundation::{
    IMFDXGIBuffer, IMFMediaType, IMFSample, IMFSourceReader, MFAudioFormat_Float,
    MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromByteStream, MFMediaType_Audio,
    MFMediaType_Video, MFVideoFormat_NV12, MFVideoFormat_RGB32, MF_MT_AUDIO_NUM_CHANNELS,
    MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE,
    MF_MT_SUBTYPE, MF_MT_VIDEO_NOMINAL_RANGE, MF_MT_YUV_MATRIX, MF_PD_DURATION,
    MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READER_D3D_MANAGER, MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READER_MEDIASOURCE,
};
use windows::Win32::Graphics::Direct3D11::{ID3D11Texture2D, D3D11_BOX};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows_core::{GUID, Interface};

use crate::error::MediaError;
use crate::limits::{FrameBufferPool, MediaLimits, MAX_AUDIO_CHANNELS, MAX_AUDIO_SAMPLE_RATE};
use crate::protocol::MediaMetadata;
use crate::wmf::d3d11::{D3d11VideoContext, DxgiMemoryUsage};
use crate::wmf::memory_stream::MemoryStreamHandle;
use crate::wmf::shared_texture::{SharedGpuSurface, VideoColorSpace, VideoNominalRange};

/// Decoded video frame emitted by [`WmfSourceDecoder`].
pub struct DecodedVideoFrame {
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Presentation timestamp in milliseconds.
    pub pts_ms: u64,
    /// Exact `width * height * 4` BGRA8 pixel buffer (alpha forced to `0xFF`).
    pub bgra: Vec<u8>,
}

/// Result of decoding one video frame with optional A/V deadline awareness.
pub enum PacedVideoFrame {
    /// Frame decoded and copied into a reusable BGRA8 buffer.
    Frame(DecodedVideoFrame),
    /// Frame arrived later than the drop threshold; skipped the 8.29 MiB BGRA8 copy + alpha pass.
    DroppedLate {
        /// Presentation timestamp in milliseconds for honest sync telemetry.
        pts_ms: u64,
    },
}

/// Decoded interleaved 32-bit float PCM audio chunk emitted by [`WmfSourceDecoder`].
pub struct DecodedAudioChunk {
    /// Presentation timestamp in milliseconds.
    pub pts_ms: u64,
    /// Interleaved IEEE float32 samples (`[-1.0, 1.0]`).
    pub samples: Vec<f32>,
}

/// WMF `IMFSourceReader` wrapper with bounded frame pooling and optional shared DXVA/D3D11 acceleration.
pub struct WmfSourceDecoder {
    reader: IMFSourceReader,
    d3d: Option<Arc<D3d11VideoContext>>,
    limits: MediaLimits,
    metadata: MediaMetadata,
    video_stride: i32,
    hardware_decode: bool,
    nv12_mode: bool,
    color_space: VideoColorSpace,
    nominal_range: VideoNominalRange,
    pool: FrameBufferPool,
}

impl WmfSourceDecoder {
    /// Opens a media stream from an in-memory [`MemoryStreamHandle`].
    ///
    /// Configures video output to `MFVideoFormat_RGB32` (native `BGRA8`) and audio output to
    /// `MFAudioFormat_Float` (32-bit float PCM).
    pub fn open(
        stream: &MemoryStreamHandle,
        limits: MediaLimits,
        try_hardware: bool,
    ) -> Result<Self, MediaError> {
        let d3d = if try_hardware {
            D3d11VideoContext::try_create().ok().map(Arc::new)
        } else {
            None
        };
        Self::open_with_d3d(stream, limits, d3d)
    }

    /// Mở `IMFSourceReader` dùng chung một [`Arc<D3d11VideoContext>`] trên toàn tiến trình
    /// (tránh tạo N thiết bị D3D11/driver heap riêng biệt khi chạy đồng thời nhiều player).
    pub fn open_with_d3d(
        stream: &MemoryStreamHandle,
        limits: MediaLimits,
        d3d: Option<Arc<D3d11VideoContext>>,
    ) -> Result<Self, MediaError> {
        let hardware_decode = d3d.is_some();
        let com_stream = stream.as_com_stream();

        let reader = create_reader(&com_stream, d3d.as_deref())?;

        // Probe and configure video stream (optional — audio-only files succeed without video).
        let (has_video, width, height, video_stride) = configure_video(&reader, &limits)?;
        // Probe and configure audio stream (optional — video-only files succeed without audio).
        let (has_audio, audio_sample_rate, audio_channels) = configure_audio(&reader)?;

        if !has_video && !has_audio {
            return Err(MediaError::Decoder(String::from(
                "media stream contains neither supported video nor audio track",
            )));
        }

        let duration_ms = query_duration_ms(&reader);
        let format = if has_video {
            String::from("wmf-video")
        } else {
            String::from("wmf-audio")
        };

        Ok(Self {
            reader,
            d3d,
            limits,
            metadata: MediaMetadata {
                duration_ms,
                width,
                height,
                is_seekable: true,
                has_video,
                has_audio,
                audio_sample_rate,
                audio_channels,
                format,
            },
            video_stride,
            hardware_decode,
            nv12_mode: false,
            color_space: VideoColorSpace::Bt709,
            nominal_range: VideoNominalRange::Limited,
            pool: FrameBufferPool::new(limits.max_frame_pool_slots),
        })
    }

    /// Mở `IMFSourceReader` ở chế độ **`MFVideoFormat_NV12` VRAM** dùng chung `D3d11VideoContext`
    /// kèm đầy đủ audio float32 và seek (phục vụ zero-copy GPU presentation).
    pub fn open_nv12_with_d3d(
        stream: &MemoryStreamHandle,
        limits: MediaLimits,
        d3d: Arc<D3d11VideoContext>,
    ) -> Result<Self, MediaError> {
        let com_stream = stream.as_com_stream();
        let reader = create_reader(&com_stream, Some(&d3d))?;
        let (has_video, width, height, video_stride, color_space, nominal_range) =
            configure_video_nv12(&reader, &limits)?;
        let (has_audio, audio_sample_rate, audio_channels) = configure_audio(&reader)?;
        if !has_video && !has_audio {
            return Err(MediaError::Decoder(String::from(
                "media stream contains neither supported video nor audio track",
            )));
        }
        let duration_ms = query_duration_ms(&reader);
        Ok(Self {
            reader,
            d3d: Some(d3d),
            limits,
            metadata: MediaMetadata {
                duration_ms,
                width,
                height,
                is_seekable: true,
                has_video,
                has_audio,
                audio_sample_rate,
                audio_channels,
                format: if has_video {
                    String::from("wmf-nv12-gpu")
                } else {
                    String::from("wmf-audio")
                },
            },
            video_stride,
            hardware_decode: true,
            nv12_mode: true,
            color_space,
            nominal_range,
            pool: FrameBufferPool::new(0),
        })
    }

    /// Không gian màu YCbCr được thương lượng từ WMF (chỉ có ý nghĩa ở chế độ NV12).
    pub const fn color_space(&self) -> VideoColorSpace {
        self.color_space
    }

    /// Dải màu nominal range được thương lượng từ WMF.
    pub const fn nominal_range(&self) -> VideoNominalRange {
        self.nominal_range
    }

    /// True nếu decoder đang ở chế độ `MFVideoFormat_NV12` GPU zero-readback.
    pub const fn is_nv12_mode(&self) -> bool {
        self.nv12_mode
    }

    /// Giải mã frame video tiếp theo thẳng vào `dst_shared` (`NV12` VRAM, **`0` CPU readback** khi đi qua `IMFDXGIBuffer`).
    pub fn read_next_video_into_shared(
        &self,
        d3d: &D3d11VideoContext,
        dst_shared: &mut SharedGpuSurface,
        generation: u64,
        timeout_ms: u32,
    ) -> Result<Option<(u64, bool)>, MediaError> {
        if !self.metadata.has_video {
            return Ok(None);
        }
        loop {
            let mut flags: u32 = 0;
            let mut ts_100ns: i64 = 0;
            let mut sample: Option<IMFSample> = None;
            // SAFETY: Valid output pointers; synchronous IMFSourceReader::ReadSample.
            #[allow(unsafe_code)]
            unsafe {
                self.reader.ReadSample(
                    MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                    0,
                    None,
                    Some(&raw mut flags),
                    Some(&raw mut ts_100ns),
                    Some(&raw mut sample),
                )
            }
            .map_err(|e| MediaError::Decoder(format!("ReadSample(nv12) failed: {e}")))?;

            if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                return Ok(None);
            }
            let Some(sample) = sample else {
                continue;
            };
            let pts_ms = (ts_100ns.max(0) / 10_000) as u64;

            // SAFETY: Direct VRAM copy from IMFDXGIBuffer -> SharedGpuSurface under KeyedMutex.
            #[allow(unsafe_code)]
            let copied_gpu = unsafe {
                if let Ok(buf) = sample.GetBufferByIndex(0) {
                    if let Ok(dxgi_buf) = buf.cast::<IMFDXGIBuffer>() {
                        let mut raw_tex: *mut std::ffi::c_void = std::ptr::null_mut();
                        if dxgi_buf
                            .GetResource(&ID3D11Texture2D::IID, &raw mut raw_tex)
                            .is_ok()
                            && !raw_tex.is_null()
                        {
                            let src_tex: ID3D11Texture2D = Interface::from_raw(raw_tex);
                            let subidx = dxgi_buf.GetSubresourceIndex().unwrap_or(0);
                            dst_shared.acquire_sync(0, timeout_ms)?;
                            let bx = D3D11_BOX {
                                left: 0,
                                top: 0,
                                front: 0,
                                right: self.metadata.width,
                                bottom: self.metadata.height,
                                back: 1,
                            };
                            d3d.context().CopySubresourceRegion(
                                dst_shared.texture(),
                                0,
                                0,
                                0,
                                0,
                                &src_tex,
                                subidx,
                                Some(&raw const bx),
                            );
                            dst_shared.set_frame_timing(pts_ms, generation);
                            dst_shared.release_sync(1)?;
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    false
                }
            };
            if copied_gpu {
                return Ok(Some((pts_ms, true)));
            }

            // Explicit software-buffer upload fallback when driver returns CPU NV12 sample.
            // SAFETY: Balanced Lock/Unlock on contiguous buffer.
            #[allow(unsafe_code)]
            unsafe {
                let mb = sample
                    .ConvertToContiguousBuffer()
                    .map_err(|e| MediaError::Decoder(format!("NV12 ContiguousBuffer: {e}")))?;
                let mut ptr = std::ptr::null_mut();
                let mut cur_len = 0_u32;
                mb.Lock(&raw mut ptr, None, Some(&raw mut cur_len))
                    .map_err(|e| MediaError::Decoder(format!("NV12 Lock: {e}")))?;
                let needed = (self.metadata.width as usize)
                    .saturating_mul(self.metadata.height as usize)
                    * 3
                    / 2;
                if (cur_len as usize) >= needed && !ptr.is_null() {
                    let row_pitch = if self.video_stride > 0 {
                        self.video_stride as u32
                    } else {
                        self.metadata.width
                    };
                    dst_shared.acquire_sync(0, timeout_ms)?;
                    d3d.context().UpdateSubresource(
                        dst_shared.texture(),
                        0,
                        None,
                        ptr.cast::<std::ffi::c_void>(),
                        row_pitch,
                        0,
                    );
                    dst_shared.set_frame_timing(pts_ms, generation);
                    let _ = dst_shared.release_sync(1);
                }
                let _ = mb.Unlock();
            }
            return Ok(Some((pts_ms, false)));
        }
    }

    /// Parsed stream metadata.
    pub fn metadata(&self) -> &MediaMetadata {
        &self.metadata
    }

    /// True if a D3D11/DXVA device manager was attached to `IMFSourceReader`.
    pub fn is_hardware_decode(&self) -> bool {
        self.hardware_decode
    }

    /// Returns a pooled BGRA8 buffer to avoid repeated 3–8 MiB allocations.
    pub fn recycle_frame_buffer(&mut self, buf: Vec<u8>) {
        self.pool.release(buf);
    }

    /// Releases pooled buffers immediately (pause/stop reclamation).
    pub fn reclaim_idle_buffers(&mut self) {
        self.pool.clear();
    }

    /// Giảm số slot pool giữ lại khi có nhiều player chạy đồng thời (ví dụ `5 mixed`).
    pub fn trim_pool_to(&mut self, keep: usize) {
        self.pool.trim_to(keep);
    }

    /// Queries process-local DXGI dedicated & shared GPU memory (if D3D11 is active).
    pub fn query_gpu_memory(&self) -> DxgiMemoryUsage {
        self.d3d.as_deref().map_or_else(
            DxgiMemoryUsage::default,
            D3d11VideoContext::query_memory_usage,
        )
    }

    /// Seeks both video and audio streams to `position_secs`.
    pub fn seek_to(&self, position_secs: f64) -> Result<(), MediaError> {
        let clamped = position_secs.max(0.0);
        let target_100ns = (clamped * 10_000_000.0) as i64;
        let prop = PROPVARIANT::from(target_100ns);
        // SAFETY: `GUID::zeroed()` denotes `GUID_NULL` (100ns reference-time units).
        #[allow(unsafe_code)]
        unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &prop) }
            .map_err(|e| MediaError::Decoder(format!("SetCurrentPosition failed: {e}")))
    }

    /// Decodes the next video frame, returning `Ok(None)` at end-of-stream.
    pub fn read_next_video_frame(&mut self) -> Result<Option<DecodedVideoFrame>, MediaError> {
        match self.read_next_video_frame_paced(None, f64::NEG_INFINITY)? {
            Some(PacedVideoFrame::Frame(frame)) => Ok(Some(frame)),
            Some(PacedVideoFrame::DroppedLate { .. }) | None => Ok(None),
        }
    }

    /// Decodes the next video frame, skipping the contiguous BGRA8 copy and alpha-fill pass
    /// when `ref_clock_ms` is known and the sample is already past `late_drop_threshold_ms`.
    pub fn read_next_video_frame_paced(
        &mut self,
        ref_clock_ms: Option<f64>,
        late_drop_threshold_ms: f64,
    ) -> Result<Option<PacedVideoFrame>, MediaError> {
        if !self.metadata.has_video {
            return Ok(None);
        }
        loop {
            let mut flags: u32 = 0;
            let mut ts_100ns: i64 = 0;
            let mut sample: Option<IMFSample> = None;
            // SAFETY: Valid output pointers; standard synchronous `IMFSourceReader::ReadSample`.
            #[allow(unsafe_code)]
            unsafe {
                self.reader.ReadSample(
                    MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                    0,
                    None,
                    Some(&raw mut flags),
                    Some(&raw mut ts_100ns),
                    Some(&raw mut sample),
                )
            }
            .map_err(|e| MediaError::Decoder(format!("ReadSample(video) failed: {e}")))?;

            if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                return Ok(None);
            }
            let Some(sample) = sample else {
                continue;
            };
            let pts_ms = (ts_100ns.max(0) / 10_000) as u64;
            if let Some(clk_ms) = ref_clock_ms {
                let drift_ms = (pts_ms as f64) - clk_ms;
                if drift_ms.is_finite() && drift_ms < late_drop_threshold_ms {
                    return Ok(Some(PacedVideoFrame::DroppedLate { pts_ms }));
                }
            }
            let bgra = self.extract_bgra_frame(&sample)?;
            return Ok(Some(PacedVideoFrame::Frame(DecodedVideoFrame {
                width: self.metadata.width,
                height: self.metadata.height,
                pts_ms,
                bgra,
            })));
        }
    }

    /// Decodes the next interleaved float32 PCM audio chunk, returning `Ok(None)` at EOF.
    pub fn read_next_audio_chunk(&self) -> Result<Option<DecodedAudioChunk>, MediaError> {
        if !self.metadata.has_audio {
            return Ok(None);
        }
        loop {
            let mut flags: u32 = 0;
            let mut ts_100ns: i64 = 0;
            let mut sample: Option<IMFSample> = None;
            // SAFETY: Valid output pointers; standard synchronous `IMFSourceReader::ReadSample`.
            #[allow(unsafe_code)]
            unsafe {
                self.reader.ReadSample(
                    MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32,
                    0,
                    None,
                    Some(&raw mut flags),
                    Some(&raw mut ts_100ns),
                    Some(&raw mut sample),
                )
            }
            .map_err(|e| MediaError::Decoder(format!("ReadSample(audio) failed: {e}")))?;

            if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                return Ok(None);
            }
            let Some(sample) = sample else {
                continue;
            };
            let pts_ms = (ts_100ns.max(0) / 10_000) as u64;
            let samples = extract_float_pcm(&sample)?;
            return Ok(Some(DecodedAudioChunk { pts_ms, samples }));
        }
    }

    fn extract_bgra_frame(&mut self, sample: &IMFSample) -> Result<Vec<u8>, MediaError> {
        let w = self.metadata.width as usize;
        let h = self.metadata.height as usize;
        let row_bytes = w
            .checked_mul(4)
            .ok_or_else(|| MediaError::Decoder(String::from("row overflow")))?;
        let total = self
            .limits
            .validate_video_dimensions(self.metadata.width, self.metadata.height)
            .ok_or_else(|| MediaError::LimitExceeded {
                resource: "decoded_frame_bytes",
                actual: row_bytes.saturating_mul(h),
                limit: self.limits.max_frame_bytes,
            })?;
        let mut out = self.pool.acquire(total);

        // SAFETY: Converting sample into contiguous IMFMediaBuffer and locking read-only.
        // Guaranteed balanced Unlock() before returning.
        #[allow(unsafe_code)]
        unsafe {
            let mb = sample
                .ConvertToContiguousBuffer()
                .map_err(|e| MediaError::Decoder(format!("ConvertToContiguousBuffer: {e}")))?;
            let mut ptr = std::ptr::null_mut();
            let mut cur_len: u32 = 0;
            mb.Lock(&raw mut ptr, None, Some(&raw mut cur_len))
                .map_err(|e| MediaError::Decoder(format!("IMFMediaBuffer::Lock: {e}")))?;

            let stride = self.video_stride;
            let abs_stride = if stride == 0 {
                row_bytes
            } else {
                stride.unsigned_abs() as usize
            };
            let required = abs_stride.saturating_mul(h);
            let copy_res = if cur_len as usize >= required && !ptr.is_null() {
                let src = std::slice::from_raw_parts(ptr, cur_len as usize);
                for y in 0..h {
                    let src_row = if stride < 0 { h - 1 - y } else { y };
                    let s_off = src_row * abs_stride;
                    let d_off = y * row_bytes;
                    out[d_off..d_off + row_bytes].copy_from_slice(&src[s_off..s_off + row_bytes]);
                    // Force opaque alpha so WebRender does not composite transparent RGB32 video.
                    for px in out[d_off..d_off + row_bytes].as_chunks_mut::<4>().0 {
                        px[3] = 255;
                    }
                }
                Ok(())
            } else {
                Err(MediaError::Decoder(format!(
                    "short video buffer: got {cur_len}, expected >= {required}"
                )))
            };
            let _ = mb.Unlock();
            copy_res?;
        }
        Ok(out)
    }
}

fn create_reader(
    com_stream: &windows::Win32::Media::MediaFoundation::IMFByteStream,
    d3d: Option<&D3d11VideoContext>,
) -> Result<IMFSourceReader, MediaError> {
    // SAFETY: Standard WMF attribute bag + MFCreateSourceReaderFromByteStream.
    #[allow(unsafe_code)]
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&raw mut attrs, 4)
            .map_err(|e| MediaError::Decoder(format!("MFCreateAttributes: {e}")))?;
        let attrs = attrs.ok_or_else(|| MediaError::Decoder(String::from("null attrs")))?;
        if let Some(d3d_ctx) = d3d {
            let _ = attrs.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, d3d_ctx.manager());
            let _ = attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1);
            let _ = attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1);
        } else {
            let _ = attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
        }
        match MFCreateSourceReaderFromByteStream(com_stream, &attrs) {
            Ok(r) => Ok(r),
            Err(first_err) if d3d.is_some() => {
                // Clean CPU fallback if D3D11 manager attribute fails on a given codec/driver.
                let mut sw_attrs = None;
                MFCreateAttributes(&raw mut sw_attrs, 1)
                    .map_err(|e| MediaError::Decoder(format!("MFCreateAttributes(sw): {e}")))?;
                let sw_attrs =
                    sw_attrs.ok_or_else(|| MediaError::Decoder(String::from("null sw attrs")))?;
                let _ = sw_attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
                MFCreateSourceReaderFromByteStream(com_stream, &sw_attrs).map_err(|e| {
                    MediaError::Decoder(format!("SourceReader hw={first_err}, sw={e}"))
                })
            }
            Err(e) => Err(MediaError::Decoder(format!(
                "MFCreateSourceReaderFromByteStream failed: {e}"
            ))),
        }
    }
}

fn configure_video_nv12(
    reader: &IMFSourceReader,
    limits: &MediaLimits,
) -> Result<(bool, u32, u32, i32, VideoColorSpace, VideoNominalRange), MediaError> {
    // SAFETY: Standard WMF NV12 stream negotiation reading color metadata.
    #[allow(unsafe_code)]
    unsafe {
        if reader
            .SetStreamSelection(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, true)
            .is_err()
        {
            return Ok((
                false,
                0,
                0,
                0,
                VideoColorSpace::Bt709,
                VideoNominalRange::Limited,
            ));
        }
        let target: IMFMediaType = MFCreateMediaType()
            .map_err(|e| MediaError::Decoder(format!("MFCreateMediaType(nv12): {e}")))?;
        target
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(err_s)?;
        target
            .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)
            .map_err(err_s)?;
        reader
            .SetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, None, &target)
            .map_err(|e| MediaError::Decoder(format!("SetCurrentMediaType(nv12): {e}")))?;

        let actual = reader
            .GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)
            .map_err(|e| MediaError::Decoder(format!("GetCurrentMediaType(nv12): {e}")))?;
        let packed = actual
            .GetUINT64(&MF_MT_FRAME_SIZE)
            .map_err(|e| MediaError::Decoder(format!("MF_MT_FRAME_SIZE: {e}")))?;
        let width = (packed >> 32) as u32;
        let height = (packed & 0xFFFF_FFFF) as u32;
        if limits.validate_video_dimensions(width, height).is_none() {
            return Err(MediaError::LimitExceeded {
                resource: "nv12_dimensions",
                actual: (width as usize).saturating_mul(height as usize),
                limit: limits.max_frame_bytes,
            });
        }
        let stride = actual.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(width) as i32;
        let yuv_matrix = actual.GetUINT32(&MF_MT_YUV_MATRIX).unwrap_or(1);
        let color_space = match yuv_matrix {
            2 => VideoColorSpace::Bt601,
            4 | 5 => VideoColorSpace::Bt2020,
            _ => VideoColorSpace::Bt709,
        };
        let nom = actual.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE).unwrap_or(2);
        let nominal_range = if nom == 1 {
            VideoNominalRange::Full
        } else {
            VideoNominalRange::Limited
        };
        Ok((true, width, height, stride, color_space, nominal_range))
    }
}

fn configure_video(
    reader: &IMFSourceReader,
    limits: &MediaLimits,
) -> Result<(bool, u32, u32, i32), MediaError> {
    // SAFETY: Standard WMF IMFSourceReader stream selection & output media type negotiation.
    #[allow(unsafe_code)]
    unsafe {
        if reader
            .SetStreamSelection(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, true)
            .is_err()
        {
            return Ok((false, 0, 0, 0));
        }
        let target: IMFMediaType = MFCreateMediaType()
            .map_err(|e| MediaError::Decoder(format!("MFCreateMediaType(video): {e}")))?;
        target
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(err_s)?;
        target
            .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
            .map_err(err_s)?;
        reader
            .SetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, None, &target)
            .map_err(|e| MediaError::Decoder(format!("SetCurrentMediaType(video): {e}")))?;

        let actual = reader
            .GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)
            .map_err(|e| MediaError::Decoder(format!("GetCurrentMediaType(video): {e}")))?;
        let packed = actual
            .GetUINT64(&MF_MT_FRAME_SIZE)
            .map_err(|e| MediaError::Decoder(format!("MF_MT_FRAME_SIZE: {e}")))?;
        let width = (packed >> 32) as u32;
        let height = (packed & 0xFFFF_FFFF) as u32;
        if limits.validate_video_dimensions(width, height).is_none() {
            return Err(MediaError::LimitExceeded {
                resource: "video_dimensions",
                actual: (width as usize).saturating_mul(height as usize),
                limit: limits.max_frame_bytes,
            });
        }
        let stride = actual
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .map(|v| v as i32)
            .unwrap_or((width * 4) as i32);
        Ok((true, width, height, stride))
    }
}

fn configure_audio(reader: &IMFSourceReader) -> Result<(bool, u32, u32), MediaError> {
    // SAFETY: Standard WMF IMFSourceReader stream selection & float PCM negotiation.
    #[allow(unsafe_code)]
    unsafe {
        if reader
            .SetStreamSelection(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, true)
            .is_err()
        {
            return Ok((false, 0, 0));
        }
        let target: IMFMediaType = MFCreateMediaType()
            .map_err(|e| MediaError::Decoder(format!("MFCreateMediaType(audio): {e}")))?;
        target
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .map_err(err_s)?;
        target
            .SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)
            .map_err(err_s)?;
        if reader
            .SetCurrentMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, None, &target)
            .is_err()
        {
            return Ok((false, 0, 0));
        }
        let actual = reader
            .GetCurrentMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32)
            .map_err(|e| MediaError::Decoder(format!("GetCurrentMediaType(audio): {e}")))?;
        let sr = actual
            .GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)
            .unwrap_or(0);
        let ch = actual.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(0);
        if sr == 0 || sr > MAX_AUDIO_SAMPLE_RATE || ch == 0 || ch > MAX_AUDIO_CHANNELS {
            return Ok((false, 0, 0));
        }
        Ok((true, sr, ch))
    }
}

fn query_duration_ms(reader: &IMFSourceReader) -> Option<u64> {
    // SAFETY: Querying MF_PD_DURATION presentation attribute (100ns units).
    #[allow(unsafe_code)]
    unsafe {
        let var = reader
            .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
            .ok()?;
        let val = i64::try_from(&var).ok()?;
        if val > 0 {
            Some((val / 10_000) as u64)
        } else {
            None
        }
    }
}

fn extract_float_pcm(sample: &IMFSample) -> Result<Vec<f32>, MediaError> {
    // SAFETY: Converts sample to contiguous buffer, locks read-only, copies aligned f32 samples,
    // and unlocks before returning.
    #[allow(unsafe_code)]
    unsafe {
        let mb = sample
            .ConvertToContiguousBuffer()
            .map_err(|e| MediaError::Decoder(format!("audio ConvertToContiguousBuffer: {e}")))?;
        let mut ptr = std::ptr::null_mut();
        let mut cur_len: u32 = 0;
        mb.Lock(&raw mut ptr, None, Some(&raw mut cur_len))
            .map_err(|e| MediaError::Decoder(format!("audio Lock: {e}")))?;
        let count = (cur_len as usize) / 4;
        let mut out = vec![0.0_f32; count];
        if count > 0 && !ptr.is_null() {
            let src = std::slice::from_raw_parts(ptr, count * 4);
            for (dst, chunk) in out.iter_mut().zip(src.as_chunks::<4>().0) {
                *dst = f32::from_le_bytes(*chunk);
            }
        }
        let _ = mb.Unlock();
        Ok(out)
    }
}

fn err_s<E: std::fmt::Display>(e: E) -> MediaError {
    MediaError::Decoder(e.to_string())
}
