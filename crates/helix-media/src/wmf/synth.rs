//! Legal deterministic test media asset generator (WMF `IMFSinkWriter` H.264+AAC MP4 & PCM WAV).

use std::f32::consts::PI;
use std::path::Path;

use windows::Win32::Media::MediaFoundation::{
    IMFSample, IMFSinkWriter, MFAudioFormat_AAC, MFAudioFormat_PCM, MFCreateAttributes,
    MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL,
    MFMediaType_Audio, MFMediaType_Video, MFVideoFormat_H264, MFVideoFormat_RGB32,
    MFVideoInterlace_Progressive, MF_MT_ALL_SAMPLES_INDEPENDENT, MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
    MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
    MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
    MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE,
    MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
};
use windows_core::HSTRING;

use crate::error::MediaError;
use crate::wmf::MfGuard;

/// Generates a legal deterministic animated color-bar + moving-bar MP4 (`H.264` + `AAC`)
/// using Windows Media Foundation `IMFSinkWriter`.
pub fn generate_test_mp4(
    out_path: &Path,
    width: u32,
    height: u32,
    fps: u32,
    duration_secs: f32,
) -> Result<(), MediaError> {
    if width == 0 || height == 0 || !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return Err(MediaError::Decoder(String::from(
            "H.264 test MP4 dimensions must be positive even integers",
        )));
    }
    let _mf = MfGuard::new()?;
    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let url = HSTRING::from(out_path.as_os_str());
    // SAFETY: Creating WMF IMFSinkWriter for caller-supplied local fixture path.
    #[allow(unsafe_code)]
    let writer: IMFSinkWriter = unsafe {
        let mut attrs = None;
        MFCreateAttributes(&raw mut attrs, 1)
            .map_err(|e| MediaError::Decoder(format!("MFCreateAttributes: {e}")))?;
        let attrs = attrs.ok_or_else(|| MediaError::Decoder(String::from("null attrs")))?;
        let _ = attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 0);
        MFCreateSinkWriterFromURL(&url, None, &attrs)
            .map_err(|e| MediaError::Decoder(format!("MFCreateSinkWriterFromURL: {e}")))?
    };

    let video_stream = configure_video_stream(&writer, width, height, fps)?;
    let sample_rate = 48_000_u32;
    let channels = 2_u32;
    let audio_stream = configure_audio_stream(&writer, sample_rate, channels)?;

    // SAFETY: Both streams are fully configured above.
    #[allow(unsafe_code)]
    unsafe { writer.BeginWriting() }
        .map_err(|e| MediaError::Decoder(format!("BeginWriting: {e}")))?;

    let total_frames = ((fps as f32) * duration_secs).round().max(1.0) as u32;
    let frame_dur_100ns = 10_000_000_i64 / i64::from(fps.max(1));
    let mut frame_buf = vec![0_u8; (width as usize) * (height as usize) * 4];

    for f in 0..total_frames {
        render_animated_bgra(&mut frame_buf, width, height, f);
        let pts = i64::from(f) * frame_dur_100ns;
        write_sample(&writer, video_stream, &frame_buf, pts, frame_dur_100ns)?;
    }

    // Write matching 440Hz stereo 16-bit PCM audio frames (AAC encoder consumes PCM).
    let total_audio_samples = ((sample_rate as f32) * duration_secs).round() as usize;
    let chunk_samples = 1024_usize;
    let mut written = 0_usize;
    let mut pcm_bytes = Vec::with_capacity(chunk_samples * channels as usize * 2);
    while written < total_audio_samples {
        let count = (total_audio_samples - written).min(chunk_samples);
        pcm_bytes.clear();
        for s in 0..count {
            let t = ((written + s) as f32) / (sample_rate as f32);
            let sample_val = ((2.0 * PI * 440.0 * t).sin() * 0.25 * 32_767.0) as i16;
            let le = sample_val.to_le_bytes();
            pcm_bytes.extend_from_slice(&le);
            pcm_bytes.extend_from_slice(&le);
        }
        let pts = ((written as i128) * 10_000_000_i128 / i128::from(sample_rate)) as i64;
        let dur = ((count as i128) * 10_000_000_i128 / i128::from(sample_rate)) as i64;
        write_sample(&writer, audio_stream, &pcm_bytes, pts, dur)?;
        written += count;
    }

    // SAFETY: Finalizes MP4 moov atom and closes writer cleanly.
    #[allow(unsafe_code)]
    unsafe { writer.Finalize() }.map_err(|e| MediaError::Decoder(format!("Finalize: {e}")))?;
    Ok(())
}

/// Generates a legal pure-Rust stereo 16-bit PCM `.wav` file with a 440Hz sine tone.
pub fn generate_test_wav(
    out_path: &Path,
    sample_rate: u32,
    duration_secs: f32,
) -> Result<(), MediaError> {
    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let channels: u16 = 2;
    let bits: u16 = 16;
    let num_samples = ((sample_rate as f32) * duration_secs).round().max(1.0) as u32;
    let data_bytes = num_samples * u32::from(channels) * u32::from(bits / 8);
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&channels.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    let byte_rate = sample_rate * u32::from(channels) * u32::from(bits / 8);
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    let block_align = channels * (bits / 8);
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&bits.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for i in 0..num_samples {
        let t = (i as f32) / (sample_rate as f32);
        let v = ((2.0 * PI * 440.0 * t).sin() * 0.25 * 32_767.0) as i16;
        wav.extend_from_slice(&v.to_le_bytes());
        wav.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(out_path, wav).map_err(|e| MediaError::Decoder(format!("write wav: {e}")))
}

fn configure_video_stream(
    writer: &IMFSinkWriter,
    width: u32,
    height: u32,
    fps: u32,
) -> Result<u32, MediaError> {
    let frame_size = (u64::from(width) << 32) | u64::from(height);
    let fps_ratio = (u64::from(fps) << 32) | 1;
    let par = (1_u64 << 32) | 1;
    let bitrate = match width {
        0..=900 => 800_000,
        901..=1400 => 2_000_000,
        _ => 4_000_000,
    };

    // SAFETY: Standard WMF IMFMediaType attribute setup for H.264 output and RGB32 input.
    #[allow(unsafe_code)]
    unsafe {
        let out_type = MFCreateMediaType()
            .map_err(|e| MediaError::Decoder(format!("MFCreateMediaType(out): {e}")))?;
        out_type
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(err_s)?;
        out_type
            .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
            .map_err(err_s)?;
        out_type
            .SetUINT32(&MF_MT_AVG_BITRATE, bitrate)
            .map_err(err_s)?;
        out_type
            .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
            .map_err(err_s)?;
        out_type
            .SetUINT64(&MF_MT_FRAME_SIZE, frame_size)
            .map_err(err_s)?;
        out_type
            .SetUINT64(&MF_MT_FRAME_RATE, fps_ratio)
            .map_err(err_s)?;
        out_type
            .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, par)
            .map_err(err_s)?;
        let stream_idx = writer.AddStream(&out_type).map_err(err_s)?;

        let in_type = MFCreateMediaType()
            .map_err(|e| MediaError::Decoder(format!("MFCreateMediaType(in): {e}")))?;
        in_type
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(err_s)?;
        in_type
            .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
            .map_err(err_s)?;
        in_type
            .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
            .map_err(err_s)?;
        in_type
            .SetUINT64(&MF_MT_FRAME_SIZE, frame_size)
            .map_err(err_s)?;
        in_type
            .SetUINT64(&MF_MT_FRAME_RATE, fps_ratio)
            .map_err(err_s)?;
        in_type
            .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, par)
            .map_err(err_s)?;
        in_type
            .SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)
            .map_err(err_s)?;
        in_type
            .SetUINT32(&MF_MT_DEFAULT_STRIDE, width * 4)
            .map_err(err_s)?;
        writer
            .SetInputMediaType(stream_idx, &in_type, None)
            .map_err(err_s)?;
        Ok(stream_idx)
    }
}

fn configure_audio_stream(
    writer: &IMFSinkWriter,
    sample_rate: u32,
    channels: u32,
) -> Result<u32, MediaError> {
    // SAFETY: Standard WMF IMFMediaType attribute setup for AAC output and 16-bit PCM input.
    #[allow(unsafe_code)]
    unsafe {
        let out_type = MFCreateMediaType().map_err(err_s)?;
        out_type
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .map_err(err_s)?;
        out_type
            .SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)
            .map_err(err_s)?;
        out_type
            .SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)
            .map_err(err_s)?;
        out_type
            .SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, sample_rate)
            .map_err(err_s)?;
        out_type
            .SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels)
            .map_err(err_s)?;
        out_type
            .SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 16_000)
            .map_err(err_s)?;
        let stream_idx = writer.AddStream(&out_type).map_err(err_s)?;

        let in_type = MFCreateMediaType().map_err(err_s)?;
        in_type
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .map_err(err_s)?;
        in_type
            .SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)
            .map_err(err_s)?;
        in_type
            .SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)
            .map_err(err_s)?;
        in_type
            .SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, sample_rate)
            .map_err(err_s)?;
        in_type
            .SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels)
            .map_err(err_s)?;
        writer
            .SetInputMediaType(stream_idx, &in_type, None)
            .map_err(err_s)?;
        Ok(stream_idx)
    }
}

fn write_sample(
    writer: &IMFSinkWriter,
    stream_idx: u32,
    bytes: &[u8],
    pts_100ns: i64,
    dur_100ns: i64,
) -> Result<(), MediaError> {
    // SAFETY: Buffer is locked, filled with `bytes.len()` bytes, unlocked, attached to IMFSample,
    // and handed to IMFSinkWriter::WriteSample.
    #[allow(unsafe_code)]
    unsafe {
        let mb = MFCreateMemoryBuffer(bytes.len() as u32).map_err(err_s)?;
        let mut ptr = std::ptr::null_mut();
        mb.Lock(&raw mut ptr, None, None).map_err(err_s)?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        mb.Unlock().map_err(err_s)?;
        mb.SetCurrentLength(bytes.len() as u32).map_err(err_s)?;

        let sample: IMFSample = MFCreateSample().map_err(err_s)?;
        sample.AddBuffer(&mb).map_err(err_s)?;
        sample.SetSampleTime(pts_100ns).map_err(err_s)?;
        sample.SetSampleDuration(dur_100ns).map_err(err_s)?;
        writer.WriteSample(stream_idx, &sample).map_err(err_s)?;
    }
    Ok(())
}

/// Draws unmistakable SMPTE-inspired color bars plus a fast-moving white/violet sweep bar.
fn render_animated_bgra(buf: &mut [u8], width: u32, height: u32, frame_idx: u32) {
    const BARS: [[u8; 3]; 7] = [
        [235, 235, 235], // white
        [0, 220, 235],   // yellow (BGR)
        [235, 220, 0],   // cyan (BGR)
        [40, 210, 40],   // green
        [220, 50, 180],  // violet
        [40, 40, 230],   // red
        [225, 60, 40],   // blue
    ];
    let sweep_x = (frame_idx * 18) % width.max(1);
    let sweep_w = (width / 16).max(16);
    for y in 0..height {
        let row = (y as usize) * (width as usize) * 4;
        for x in 0..width {
            let i = row + (x as usize) * 4;
            let bar_idx = ((x as usize) * BARS.len() / (width as usize)).min(BARS.len() - 1);
            let mut bgr = BARS[bar_idx];
            if y > height * 3 / 4 {
                bgr = [30, 24, 48];
            }
            if x >= sweep_x && x < sweep_x + sweep_w && y > height / 6 && y < height * 5 / 6 {
                bgr = [255, 255, 255];
            }
            buf[i] = bgr[0];
            buf[i + 1] = bgr[1];
            buf[i + 2] = bgr[2];
            buf[i + 3] = 255;
        }
    }
}

fn err_s<E: std::fmt::Display>(e: E) -> MediaError {
    MediaError::Decoder(e.to_string())
}
