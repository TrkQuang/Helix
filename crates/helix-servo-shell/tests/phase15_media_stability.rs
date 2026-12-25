//! Phase 15 — Bộ kiểm thử ổn định Media, A/V Sync, Codec Matrix & EOF Underrun accounting.
//!
//! Chạy thuần bằng API thật của `helix-media` (không dùng mock giả, không treo CI khi thiếu
//! audio endpoint và không cần khởi động trình duyệt Servo).
#![cfg(all(feature = "servo-engine", windows))]

use std::time::Duration;

use helix_media::clock::{EARLY_WAIT_THRESHOLD_MS, LATE_DROP_THRESHOLD_MS, MAX_WAIT_SLICE_MS};
use helix_media::wasapi::{should_count_underrun, WasapiAudioOutput};
use helix_media::{
    AvSyncClock, CodecCapability, CodecSupportLevel, MediaCapabilities, SyncDecision,
};

fn cap(name: &str, support: CodecSupportLevel, hw: bool, detail: &str) -> CodecCapability {
    CodecCapability {
        name: String::from(name),
        support,
        hardware_accelerated: hw,
        detail: String::from(detail),
    }
}

fn host_like_caps() -> MediaCapabilities {
    // Phản ánh trung thực kết quả MFTEnumEx thực tế trên Windows 11 25H2 (Phase 14.1 Stage D):
    // MP4/H.264/AAC/MP3/PCM có sẵn và đã xác minh; WebM ở mức Maybe (chưa xác minh bitstream);
    // Ogg/Opus/Vorbis có SW MFT nhưng container chỉ xác minh một phần; AV1 chưa cài MFT.
    MediaCapabilities {
        sandboxed_probe: true,
        codecs: vec![
            cap("mp4", CodecSupportLevel::Probably, false, "WMF MP4 handler"),
            cap("h264", CodecSupportLevel::Probably, true, "H.264 MFT/DXVA"),
            cap("aac", CodecSupportLevel::Probably, false, "AAC MFT"),
            cap("mp3", CodecSupportLevel::Probably, false, "MP3 MFT"),
            cap("pcm", CodecSupportLevel::Probably, false, "Native PCM/WAV"),
            cap("vp8", CodecSupportLevel::Probably, false, "VP8 SW MFT"),
            cap("vp9", CodecSupportLevel::Probably, false, "VP9 SW MFT"),
            cap("opus", CodecSupportLevel::Probably, false, "Opus SW MFT"),
            cap(
                "vorbis",
                CodecSupportLevel::Probably,
                false,
                "Vorbis SW MFT",
            ),
            cap(
                "webm",
                CodecSupportLevel::Maybe,
                false,
                "Requires WebM bitstream verification",
            ),
            cap(
                "av1",
                CodecSupportLevel::Unsupported,
                false,
                "No AV1 MFT registered on host",
            ),
        ],
    }
}

#[test]
fn av_sync_clock_post_seek_discontinuity_and_generation_invariants() {
    let mut clock = AvSyncClock::new();
    clock.start();

    // Seek âm hoặc NaN phải được kẹp an toàn về 0.0 ms.
    clock.begin_seek(-250.0, 1);
    assert_eq!(clock.seek_generation(), 1);
    assert!(clock.is_discontinuity());
    assert!(clock.monotonic_ms() >= 0.0);

    clock.begin_seek(f64::NAN, 2);
    assert_eq!(clock.seek_generation(), 2);
    assert!(clock.is_discontinuity());
    assert!(clock.monotonic_ms().is_finite());

    clock.begin_seek(1_500.0, 5);
    assert_eq!(clock.seek_generation(), 5);
    assert!(clock.is_discontinuity());

    // Frame từ generation cũ phải bị DropStaleGeneration và không làm bẩn thống kê drift/drop.
    assert_eq!(
        clock.evaluate_video_frame_gen(1_000.0, 4, Some(1_500.0)),
        SyncDecision::DropStaleGeneration
    );
    assert_eq!(
        clock.evaluate_video_frame_gen(0.0, 0, Some(1_500.0)),
        SyncDecision::DropStaleGeneration
    );
    assert_eq!(clock.stale_frames_dropped(), 2);
    assert_eq!(clock.dropped_frames(), 0);
    assert!(clock.max_abs_drift_ms() < f64::EPSILON);
    assert!(clock.is_discontinuity());

    // Frame đầu tiên đúng generation xóa cờ discontinuity.
    assert_eq!(
        clock.evaluate_video_frame_gen(1_500.0, 5, Some(1_500.0)),
        SyncDecision::PresentNow
    );
    assert!(!clock.is_discontinuity());
    assert_eq!(clock.dropped_frames(), 0);
}

#[test]
fn av_sync_clock_thresholds_and_bounded_window() {
    let mut clock = AvSyncClock::new();
    clock.start();

    // Đúng ngưỡng muộn (< -45 ms) phải drop; sát ngưỡng trong vùng (-45..=10) phải PresentNow.
    assert_eq!(
        clock.evaluate_video_frame_gen(1_000.0 + LATE_DROP_THRESHOLD_MS - 1.0, 0, Some(1_000.0)),
        SyncDecision::DropLate
    );
    assert_eq!(clock.dropped_frames(), 1);

    assert_eq!(
        clock.evaluate_video_frame_gen(1_000.0 + LATE_DROP_THRESHOLD_MS + 1.0, 0, Some(1_000.0)),
        SyncDecision::PresentNow
    );
    assert_eq!(clock.dropped_frames(), 1);

    // Frame sớm (> 10 ms) phải ngủ có giới hạn MAX_WAIT_SLICE_MS.
    assert_eq!(
        clock.evaluate_video_frame_gen(1_000.0 + EARLY_WAIT_THRESHOLD_MS + 500.0, 0, Some(1_000.0)),
        SyncDecision::Wait(Duration::from_millis(MAX_WAIT_SLICE_MS))
    );

    // PTS NaN/Inf bị loại bỏ sạch, không panic và không đẩy NaN vào cửa sổ trượt.
    assert_eq!(
        clock.evaluate_video_frame_gen(f64::INFINITY, 0, Some(1_000.0)),
        SyncDecision::DropLate
    );
    assert!(clock.median_abs_drift_ms().is_finite());
    assert!(clock.p95_abs_drift_ms().is_finite());

    // Bơm > 2048 mẫu để xác minh thống kê hội tụ trên cửa sổ trượt bounded.
    for i in 0_u64..2_200 {
        let pts = (i as f64) * 33.3;
        let _ = clock.evaluate_video_frame_gen(pts + 10.0, 0, Some(pts));
    }
    assert!((clock.median_abs_drift_ms() - 10.0).abs() < 1e-6);
    assert!((clock.p95_abs_drift_ms() - 10.0).abs() < 1e-6);
    assert!(clock.drift_slope_ms_per_s().abs() < 1e-3);
}

#[test]
fn codec_can_play_type_honest_matrix() {
    let caps = host_like_caps();

    // MP4 / H.264 / AAC / MP3 / WAV đã xác minh end-to-end.
    assert_eq!(caps.can_play_type("video/mp4"), CodecSupportLevel::Maybe);
    assert_eq!(
        caps.can_play_type("video/mp4; codecs=\"avc1.42E01E, mp4a.40.2\""),
        CodecSupportLevel::Probably
    );
    assert_eq!(
        caps.can_play_type("audio/mp4; codecs=\"mp4a.40.2\""),
        CodecSupportLevel::Probably
    );
    assert_eq!(
        caps.can_play_type("audio/mpeg"),
        CodecSupportLevel::Probably
    );
    assert_eq!(caps.can_play_type("audio/wav"), CodecSupportLevel::Probably);

    // AV1 chưa có MFT trên host -> phải trả "" (Unsupported).
    assert_eq!(
        caps.can_play_type("video/mp4; codecs=\"av01.0.04M.08\""),
        CodecSupportLevel::Unsupported
    );
    assert_eq!(
        caps.can_play_type("video/mp4; codecs=\"av01.0.04M.08\"")
            .as_html_str(),
        ""
    );

    // WebM có container ở mức Maybe -> TUYỆT ĐỐI không được báo "probably" dù VP9/Opus có SW MFT.
    assert_eq!(caps.can_play_type("video/webm"), CodecSupportLevel::Maybe);
    assert_eq!(
        caps.can_play_type("video/webm; codecs=\"vp9, opus\""),
        CodecSupportLevel::Maybe
    );
    assert_eq!(
        caps.can_play_type("video/webm; codecs=\"vp8, vorbis\""),
        CodecSupportLevel::Maybe
    );

    // Ogg/Opus chưa xác minh end-to-end -> giữ trung thực ở mức Maybe (không báo Probably).
    assert_eq!(caps.can_play_type("audio/ogg"), CodecSupportLevel::Maybe);
    assert_eq!(
        caps.can_play_type("audio/ogg; codecs=\"opus\""),
        CodecSupportLevel::Maybe
    );

    // Codec lạ hoặc MIME không hỗ trợ (bao gồm không giả vờ hỗ trợ MSE/HLS).
    assert_eq!(
        caps.can_play_type("video/mp4; codecs=\"unknown99\""),
        CodecSupportLevel::Unsupported
    );
    assert_eq!(
        caps.can_play_type("application/vnd.apple.mpegurl"),
        CodecSupportLevel::Unsupported
    );
    assert_eq!(
        caps.can_play_type("video/x-matroska"),
        CodecSupportLevel::Unsupported
    );

    // Kiểm tra decode byte giao thức CodecSupportLevel.
    assert_eq!(
        CodecSupportLevel::from_u8(0).ok(),
        Some(CodecSupportLevel::Unsupported)
    );
    assert_eq!(
        CodecSupportLevel::from_u8(1).ok(),
        Some(CodecSupportLevel::Maybe)
    );
    assert_eq!(
        CodecSupportLevel::from_u8(2).ok(),
        Some(CodecSupportLevel::Probably)
    );
    assert!(CodecSupportLevel::from_u8(3).is_err());

    // Khi WebM/VP9 vắng mặt hoàn toàn (chưa cài extension), phải trả Unsupported.
    let minimal = MediaCapabilities {
        sandboxed_probe: true,
        codecs: vec![
            cap("mp4", CodecSupportLevel::Probably, false, "MP4"),
            cap("h264", CodecSupportLevel::Probably, true, "H264"),
        ],
    };
    assert_eq!(
        minimal.can_play_type("video/webm; codecs=\"vp9, opus\""),
        CodecSupportLevel::Unsupported
    );
    assert_eq!(
        minimal.can_play_type("audio/ogg"),
        CodecSupportLevel::Unsupported
    );
}

#[test]
fn wasapi_eof_underrun_accounting_truth_table() {
    // Có dữ liệu PCM thực (không đệm im lặng) -> không phải underrun.
    assert!(!should_count_underrun(false, false));
    assert!(!should_count_underrun(false, true));
    // Đệm im lặng GIỮA luồng (chưa EOF) -> BẮT BUỘC tính underrun thật.
    assert!(should_count_underrun(true, false));
    // Đệm im lặng SAU EOF (chờ video_eof) -> KHÔNG tính underrun giả.
    assert!(!should_count_underrun(true, true));
}

#[test]
fn wasapi_eof_flag_semantics_and_reset() {
    let Ok(audio) = WasapiAudioOutput::start(48_000, 2) else {
        println!("WASAPI_UNAVAILABLE: skipping wasapi_eof_flag_semantics_and_reset");
        return;
    };
    audio.pause();
    assert!(!audio.is_eof());

    audio.set_eof(true);
    assert!(audio.is_eof());

    // flush_and_reset_clock khi seek/reopen bắt buộc xóa cờ EOF về false.
    audio.flush_and_reset_clock(0.0, 2);
    assert_eq!(audio.current_generation(), 2);
    assert!(!audio.is_eof());

    audio.set_eof(true);
    assert!(audio.is_eof());
    audio.set_eof(false);
    assert!(!audio.is_eof());
}
