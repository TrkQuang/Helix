//! Phase 16 media pipeline regression tests covering:
//! - 360p / 480p / 720p / 1080p frame bounds, buffer pooling, and pacing cadence
//! - Seek flush, discontinuity clearing, and stale-generation frame rejection
//! - 36-loop 1080p seek-loop A/V drift bounds (matching the 180s soak workload)
//! - Audio high-water guard preventing head-of-line blocking on clips > 2s
//! - Bounded broker shutdown invariants

use helix_media::clock::LATE_DROP_THRESHOLD_MS;
use helix_media::limits::MAX_FRAME_POOL_SLOTS;
use helix_media::{AvSyncClock, FrameBufferPool, FrameSlotRing, MediaLimits, SyncDecision};

#[test]
fn resolutions_360p_through_1080p_validate_and_pool_bounded() {
    let limits = MediaLimits::default();
    let cases = [
        ("360p", 640_u32, 360_u32),
        ("480p", 854_u32, 480_u32),
        ("720p", 1280_u32, 720_u32),
        ("1080p", 1920_u32, 1080_u32),
    ];

    let mut pool = FrameBufferPool::new(MAX_FRAME_POOL_SLOTS);
    for (label, w, h) in cases {
        let bytes = limits
            .validate_video_dimensions(w, h)
            .unwrap_or_else(|| panic!("{label} ({w}x{h}) should be within media limits"));
        assert_eq!(bytes, (w as usize) * (h as usize) * 4);

        let b1 = pool.acquire(bytes);
        let b2 = pool.acquire(bytes);
        let b3 = pool.acquire(bytes);
        pool.release(b1);
        pool.release(b2);
        pool.release(b3);
        assert!(
            pool.pooled_count() <= MAX_FRAME_POOL_SLOTS,
            "{label} pool exceeded MAX_FRAME_POOL_SLOTS"
        );
    }
    pool.clear();
    assert_eq!(pool.pooled_count(), 0);
    assert_eq!(pool.pooled_capacity_bytes(), 0);
}

#[test]
fn realtime_pacing_30fps_and_60fps_never_false_drops() {
    for fps in [30_u64, 60_u64] {
        let mut clock = AvSyncClock::new();
        clock.start();
        let frame_step_ms = 1000.0 / (fps as f64);
        for frame in 0..(fps * 5) {
            let pts_ms = (frame as f64) * frame_step_ms;
            let decision = clock.evaluate_video_frame_gen(pts_ms, 0, Some(pts_ms));
            assert_eq!(
                decision,
                SyncDecision::PresentNow,
                "fps={fps} frame={frame} should present immediately when on time"
            );
        }
        assert_eq!(clock.dropped_frames(), 0);
        assert!(clock.max_abs_drift_ms() < 0.001);
        assert!(clock.drift_slope_ms_per_s().abs() < 0.001);
    }
}

#[test]
fn seek_loop_36_iterations_resets_discontinuity_and_bounds_drift() {
    let mut clock = AvSyncClock::new();
    let mut ring = FrameSlotRing::new(3);
    clock.start();

    let mut generation = 0_u64;
    for loop_idx in 0..36_u64 {
        // Simulate 5-second 1080p @ 30fps loop (150 frames).
        for frame in 0..150_u64 {
            let pts_ms = (frame as f64) * (1000.0 / 30.0);
            let ref_ms = pts_ms + 4.0;
            let decision = clock.evaluate_video_frame_gen(pts_ms, generation, Some(ref_ms));
            assert_ne!(
                decision,
                SyncDecision::DropLate,
                "loop={loop_idx} frame={frame} must not drop within normal jitter"
            );
            assert!(!clock.is_discontinuity());
        }

        // Simulate EOS -> Seek(0.0) flushing old-generation slots and stale frames.
        let old_slot = ring
            .acquire_for_decode(5000)
            .expect("ring should provide a free slot");
        assert!(ring.mark_ready(old_slot));
        assert!(ring.mark_in_use(old_slot));

        let stale_gen = generation;
        generation += 1;
        ring.advance_generation(generation);
        clock.begin_seek(0.0, generation);
        assert!(clock.is_discontinuity());
        assert_eq!(clock.seek_generation(), generation);

        // Stale frame arriving late from previous generation must not pollute drift or drops.
        let stale_dec = clock.evaluate_video_frame_gen(4966.0, stale_gen, Some(0.0));
        assert_eq!(stale_dec, SyncDecision::DropStaleGeneration);
        assert!(clock.is_discontinuity());

        ring.release_retired(old_slot);
        assert_eq!(ring.busy_count(), 0);
    }

    assert_eq!(clock.stale_frames_dropped(), 36);
    assert_eq!(clock.dropped_frames(), 0);
    assert!(
        clock.p95_abs_drift_ms() <= 10.0,
        "p95 drift exceeded bound: {}",
        clock.p95_abs_drift_ms()
    );
    assert!(
        clock.max_abs_drift_ms() <= 10.0,
        "max drift exceeded bound: {}",
        clock.max_abs_drift_ms()
    );
    assert!(
        clock.drift_slope_ms_per_s().abs() < 1.0,
        "drift slope runaway across 36 seek loops: {}",
        clock.drift_slope_ms_per_s()
    );
}

#[test]
fn late_frame_threshold_triggers_drop_without_blocking_early_wait() {
    let mut clock = AvSyncClock::new();
    clock.start();

    let late_pts = 1000.0 + LATE_DROP_THRESHOLD_MS - 1.0;
    assert_eq!(
        clock.evaluate_video_frame_gen(late_pts, 0, Some(1000.0)),
        SyncDecision::DropLate
    );
    assert_eq!(clock.dropped_frames(), 1);

    match clock.evaluate_video_frame_gen(1200.0, 0, Some(1000.0)) {
        SyncDecision::Wait(dur) => assert!(
            dur.as_millis() <= 50,
            "wait slice must remain bounded to 50ms for responsive pause/seek/stop"
        ),
        other => panic!("expected bounded Wait for early frame, got {other:?}"),
    }
}

#[cfg(windows)]
#[test]
fn audio_high_water_guard_prevents_blocking_above_target() {
    use helix_media::wasapi::{should_read_more_audio, AUDIO_HIGH_WATER_MS};

    assert!(should_read_more_audio(0.0, AUDIO_HIGH_WATER_MS));
    assert!(should_read_more_audio(170.0, AUDIO_HIGH_WATER_MS));
    assert!(should_read_more_audio(
        AUDIO_HIGH_WATER_MS - 1.0,
        AUDIO_HIGH_WATER_MS
    ));
    assert!(!should_read_more_audio(
        AUDIO_HIGH_WATER_MS,
        AUDIO_HIGH_WATER_MS
    ));
    assert!(!should_read_more_audio(1950.0, AUDIO_HIGH_WATER_MS));
    assert!(!should_read_more_audio(f64::NAN, AUDIO_HIGH_WATER_MS));
    assert!(!should_read_more_audio(f64::INFINITY, AUDIO_HIGH_WATER_MS));
}

#[cfg(windows)]
#[test]
fn broker_shutdown_when_idle_completes_immediately() {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use helix_media::MediaBroker;

    let broker = MediaBroker::new(PathBuf::from("helix-servo-nonexistent.exe"));
    let start = Instant::now();
    broker.shutdown();
    assert!(!broker.stats().running);
    assert!(start.elapsed() < Duration::from_millis(200));
}
