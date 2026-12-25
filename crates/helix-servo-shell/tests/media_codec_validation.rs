//! Stage D real codec decode validation and malformed-container resilience tests.
//!
//! Feeds real encoded bytes through the isolated Low-IL `MediaBroker` -> `WmfSourceDecoder`
//! instead of trusting `canPlayType()` alone.
#![cfg(all(feature = "servo-engine", windows))]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use helix_media::{
    generate_test_mp4, generate_test_wav, MediaBroker, MediaEvent, MediaMetadata,
    MediaPlayerMetrics,
};

fn exe_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"))
}

fn temp_asset(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("helix-phase14-1-codecs");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(name)
}

/// Builds legal minimal MPEG-1 Layer III (MP3) frames: 128 kbps, 44.1 kHz, Stereo, no CRC.
/// Frame size = `floor(144 * 128000 / 44100) + 0 = 417` bytes (4-byte header + 413 payload bytes).
fn build_minimal_mp3_frames(frame_count: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(frame_count * 417);
    for _ in 0..frame_count {
        out.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        out.resize(out.len() + 413, 0x00);
    }
    out
}

/// Builds a minimal standards-compliant EBML header declaring `DocType = "webm"` (no video track).
fn build_minimal_webm_header() -> Vec<u8> {
    vec![
        0x1A, 0x45, 0xDF, 0xA3, // EBML element ID
        0x9F, // size = 31 bytes
        0x42, 0x86, 0x81, 0x01, // EBMLVersion = 1
        0x42, 0xF7, 0x81, 0x01, // EBMLReadVersion = 1
        0x42, 0xF2, 0x81, 0x04, // EBMLMaxIDLength = 4
        0x42, 0xF3, 0x81, 0x08, // EBMLMaxSizeLength = 8
        0x42, 0x82, 0x84, b'w', b'e', b'b', b'm', // DocType = "webm"
        0x42, 0x87, 0x81, 0x04, // DocTypeVersion = 4
        0x42, 0x85, 0x81, 0x02, // DocTypeReadVersion = 2
    ]
}

fn run_decode_probe(
    broker: &MediaBroker,
    bytes: &[u8],
    timeout: Duration,
) -> (
    Option<MediaMetadata>,
    MediaPlayerMetrics,
    bool,
    Option<String>,
) {
    let player = broker
        .create_player(true, false)
        .expect("create probe player");
    if !bytes.is_empty() {
        player.push_data(bytes).expect("push probe bytes");
    }
    player.end_of_stream().expect("eof");
    player.play().expect("play");

    let mut meta = None;
    let mut metrics = MediaPlayerMetrics::default();
    let mut eos = false;
    let mut err_msg = None;
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let Some(ev) = player.recv_timeout(Duration::from_millis(250)) else {
            continue;
        };
        match ev {
            MediaEvent::Metadata { metadata, .. } => meta = Some(metadata),
            MediaEvent::Metrics(m) => metrics = m,
            MediaEvent::EndOfStream { .. } => {
                eos = true;
                break;
            }
            MediaEvent::Error { message, .. } => {
                err_msg = Some(message);
                break;
            }
            _ => {}
        }
    }
    let _ = player.stop();
    drop(player);
    (meta, metrics, eos, err_msg)
}

#[test]
#[allow(clippy::too_many_lines)]
fn stage_d_real_codec_decode_and_malformed_containers() {
    let broker = MediaBroker::new(exe_path());

    // 1. Live OS MFT capabilities inside Low-IL sandbox.
    let caps = broker.query_capabilities().expect("query capabilities");
    let utility_pid = broker.stats().utility_pid.expect("utility pid");
    println!(
        "CODEC_CAPS sandboxed_probe={} pid={utility_pid}",
        caps.sandboxed_probe
    );
    for c in &caps.codecs {
        println!(
            "  CAP key={} support={} hw={} detail={}",
            c.name,
            c.support.as_html_str(),
            c.hardware_accelerated,
            c.detail
        );
    }

    // 2. Real H.264 + AAC MP4 decode at 480p, 720p, and 1080p.
    let mut mp4_480p_bytes = Vec::new();
    for (label, w, h) in [
        ("480p", 854_u32, 480_u32),
        ("720p", 1280, 720),
        ("1080p", 1920, 1080),
    ] {
        let p = temp_asset(&format!("val_{label}.mp4"));
        generate_test_mp4(&p, w, h, 30, 1.0).expect("generate test mp4");
        let data = std::fs::read(&p).expect("read mp4");
        let _ = std::fs::remove_file(&p);
        let (meta, metrics, eos, err) = run_decode_probe(&broker, &data, Duration::from_secs(12));
        let meta = meta.unwrap_or_else(|| panic!("{label} missing metadata; err={err:?}"));
        assert!(meta.has_video && meta.has_audio, "{label} missing tracks");
        assert_eq!((meta.width, meta.height), (w, h));
        assert!(eos, "{label} did not reach EOS; err={err:?}");
        assert!(
            metrics.decoded_frames >= 10,
            "{label} decoded={}",
            metrics.decoded_frames
        );
        println!(
            "REAL_DECODE MP4_H264_AAC_{label}: OK size={}B {}x{} dur={:?}ms decoded={} dropped={} hw={} init={:.1}ms first_frame={:.1}ms",
            data.len(),
            meta.width,
            meta.height,
            meta.duration_ms,
            metrics.decoded_frames,
            metrics.dropped_frames,
            metrics.hardware_decode,
            metrics.init_ms,
            metrics.first_frame_ms,
        );
        if label == "480p" {
            mp4_480p_bytes = data;
        }
    }

    // 3. Real WAV / PCM 48kHz stereo decode.
    let wav_path = temp_asset("val_48k.wav");
    generate_test_wav(&wav_path, 48_000, 0.5).expect("generate wav");
    let wav_bytes = std::fs::read(&wav_path).expect("read wav");
    let _ = std::fs::remove_file(&wav_path);
    let (wav_meta, _wav_m, wav_eos, wav_err) =
        run_decode_probe(&broker, &wav_bytes, Duration::from_secs(8));
    let wav_meta = wav_meta.unwrap_or_else(|| panic!("WAV missing metadata; err={wav_err:?}"));
    assert!(wav_meta.has_audio && !wav_meta.has_video);
    assert_eq!(wav_meta.audio_sample_rate, 48_000);
    assert_eq!(wav_meta.audio_channels, 2);
    assert!(wav_eos, "WAV did not reach EOS; err={wav_err:?}");
    println!(
        "REAL_DECODE WAV_PCM_48K: OK size={}B rate={} ch={} dur={:?}ms",
        wav_bytes.len(),
        wav_meta.audio_sample_rate,
        wav_meta.audio_channels,
        wav_meta.duration_ms,
    );

    // 4. Real minimal MP3 (ISO 11172-3 MPEG-1 Layer III) decode probe.
    let mp3_bytes = build_minimal_mp3_frames(30);
    let (mp3_meta, _mp3_m, mp3_eos, mp3_err) =
        run_decode_probe(&broker, &mp3_bytes, Duration::from_secs(8));
    println!(
        "REAL_DECODE MP3_MINIMAL: size={}B meta={} eos={} err={:?}",
        mp3_bytes.len(),
        mp3_meta.as_ref().map_or_else(
            || String::from("none"),
            |m| format!(
                "audio={} rate={} ch={}",
                m.has_audio, m.audio_sample_rate, m.audio_channels
            )
        ),
        mp3_eos,
        mp3_err
    );

    // 5. Minimal WebM & Ogg container handler probes (report honestly without claiming decoded video/audio).
    let webm_hdr = build_minimal_webm_header();
    let (_wm, _wmm, _weos, werr) = run_decode_probe(&broker, &webm_hdr, Duration::from_secs(5));
    println!("CONTAINER_PROBE WEBM_HEADER_ONLY: err={werr:?}");

    let ogg_hdr = b"OggS\x00\x02\x00\x00\x00\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x01\x13OpusHead\x01\x02\x38\x01\x80\xbb\x00\x00\x00\x00\x00";
    let (_om, _omm, _oeos, oerr) = run_decode_probe(&broker, ogg_hdr, Duration::from_secs(5));
    println!("CONTAINER_PROBE OGG_OPUS_HEADER_ONLY: err={oerr:?}");

    // 6. Malformed / truncated / corrupted containers MUST yield Error cleanly without crashing utility.
    let mut corrupt_moov = mp4_480p_bytes.clone();
    if let Some(pos) = corrupt_moov.windows(4).position(|w| w == b"moov") {
        corrupt_moov[pos..pos + 4].copy_from_slice(b"xxxx");
    }
    let bad_cases: [(&str, &[u8]); 5] = [
        ("empty_stream", &[]),
        (
            "truncated_mp4_256b",
            &mp4_480p_bytes[..256.min(mp4_480p_bytes.len())],
        ),
        ("corrupt_moov_mp4", &corrupt_moov),
        ("truncated_wav_20b", &wav_bytes[..20.min(wav_bytes.len())]),
        (
            "random_garbage",
            b"\x00\xFF\xDE\xAD\xBE\xEFftypGARBAGE!@#$%",
        ),
    ];
    for (name, payload) in bad_cases {
        let (_m, _met, eos, err) = run_decode_probe(&broker, payload, Duration::from_secs(5));
        assert!(
            err.is_some(),
            "malformed case {name} must return explicit MediaEvent::Error (eos={eos})"
        );
        assert_eq!(
            broker.stats().utility_pid,
            Some(utility_pid),
            "malformed case {name} must NOT crash the Low-IL utility process"
        );
        println!("MALFORMED_SAFE {name}: err={}", err.unwrap_or_default());
    }

    broker.shutdown();
    assert!(!broker.stats().running);
}
