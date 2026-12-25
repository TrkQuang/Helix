//! Stage E (Phase 14.3): Kiểm thử stress đồng bộ GPU, phục hồi lỗi & cô lập handle.

#![cfg(all(feature = "servo-engine", windows))]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use helix_media::pipe::connect_dual_pipe;
use helix_media::protocol::{decode_token_hex, read_event, write_command, PROTOCOL_VERSION};
use helix_media::{
    duplicate_shared_handle_from_self, enumerate_dxgi_adapters, generate_test_mp4,
    D3d11Nv12Converter, D3d11VideoContext, FrameLifecycleState, FrameSlotRing, GpuFrameRegistry,
    ImportedSharedTexture, MediaBroker, MediaCommand, MediaEvent, MediaLimits, SharedFrameMetadata,
    SharedGpuSurface, SharedPixelFormat, VideoColorSpace, VideoNominalRange,
};

fn helix_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"))
}

#[test]
fn gpu_keyed_mutex_raw_hresult_timeout_and_stale_generation() {
    let prod = D3d11VideoContext::try_create().expect("prod d3d11");
    let cons =
        D3d11VideoContext::try_create_for_luid(Some(prod.adapter_luid())).expect("cons d3d11");

    let surf = SharedGpuSurface::create(
        &prod,
        320,
        180,
        SharedPixelFormat::Nv12,
        VideoColorSpace::Bt709,
        VideoNominalRange::Limited,
        1,
    )
    .expect("create shared surface");
    let meta = surf.metadata();
    let dup = duplicate_shared_handle_from_self(
        surf.raw_handle_in_owner_process(),
        cons.adapter_luid(),
        &meta,
    )
    .expect("dup handle");
    let imp = ImportedSharedTexture::open(&cons, &dup, surf.metadata()).expect("import");

    // Producer has NOT released key=1 -> must return WAIT_TIMEOUT (0x102), NOT Ok(())!
    let err = imp
        .acquire_sync(1, 25)
        .expect_err("must detect WAIT_TIMEOUT");
    assert!(
        err.to_string().contains("WAIT_TIMEOUT"),
        "expected WAIT_TIMEOUT, got: {err}"
    );

    // Verify FrameSlotRing stale-generation retirement invariant.
    let mut ring = FrameSlotRing::new(3);
    let s0 = ring.acquire_for_decode(0).expect("s0");
    assert!(ring.mark_ready(s0));
    assert!(ring.mark_in_use(s0));
    let s1 = ring.acquire_for_decode(33).expect("s1");
    assert!(ring.mark_ready(s1));
    ring.advance_generation(2);
    assert_eq!(ring.state_of(s0), Some(FrameLifecycleState::Retired));
    assert_eq!(ring.state_of(s1), Some(FrameLifecycleState::Free));
    ring.release_retired(s0);
    assert_eq!(ring.busy_count(), 0);
}

#[test]
fn gpu_handoffs_1000_and_resize_50_cycles() {
    let prod = D3d11VideoContext::try_create().expect("prod d3d11");
    let cons =
        D3d11VideoContext::try_create_for_luid(Some(prod.adapter_luid())).expect("cons d3d11");
    let vram_before = prod.query_memory_usage().dedicated_bytes;

    let mut surf = SharedGpuSurface::create(
        &prod,
        640,
        360,
        SharedPixelFormat::Nv12,
        VideoColorSpace::Bt709,
        VideoNominalRange::Limited,
        1,
    )
    .expect("create shared surface");
    let meta = surf.metadata();
    let dup = duplicate_shared_handle_from_self(
        surf.raw_handle_in_owner_process(),
        cons.adapter_luid(),
        &meta,
    )
    .expect("dup");
    let imp = ImportedSharedTexture::open(&cons, &dup, meta).expect("import");

    // 1,000 real producer -> consumer acquire/release handoffs.
    let reg = GpuFrameRegistry::new();
    let d2 = duplicate_shared_handle_from_self(
        surf.raw_handle_in_owner_process(),
        cons.adapter_luid(),
        &meta,
    )
    .expect("dup2");
    reg.register_pool(1, surf.metadata(), vec![d2]);

    let t0 = Instant::now();
    for i in 0_u64..1000 {
        surf.acquire_sync(0, 200).expect("prod acquire");
        surf.set_frame_timing(i * 33, 1);
        surf.release_sync(1).expect("prod release");

        let tok = reg.mark_frame_ready(1, 0, 1, 640, 360, i * 33);
        let frame = reg.acquire_latest_by_token(tok).expect("registry acquire");
        imp.acquire_sync(1, 200).expect("cons acquire");
        imp.release_sync(0).expect("cons release");
        reg.release_after_present(frame.player_id, frame.slot_index, true);
    }
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let snap = reg.snapshot();
    assert_eq!(snap.gpu_frames_presented, 1000);
    assert_eq!(snap.in_use_slots, 0);

    // 50 resize cycles recreating SharedGpuSurface + D3d11Nv12Converter.
    let sizes = [(320_u32, 180_u32), (640, 360), (854, 480), (1280, 720)];
    for i in 0..50_usize {
        let (w, h) = sizes[i % sizes.len()];
        let rs = SharedGpuSurface::create(
            &prod,
            w,
            h,
            SharedPixelFormat::Nv12,
            VideoColorSpace::Bt709,
            VideoNominalRange::Limited,
            (i + 1) as u64,
        )
        .expect("resize shared surface");
        let converter = D3d11Nv12Converter::new(&cons, w, h).expect("resize converter");
        let rmeta = rs.metadata();
        let rdup = duplicate_shared_handle_from_self(
            rs.raw_handle_in_owner_process(),
            cons.adapter_luid(),
            &rmeta,
        )
        .expect("resize dup");
        let rimp = ImportedSharedTexture::open(&cons, &rdup, rmeta).expect("resize import");
        let _ = converter.convert_to_bgra(&cons, rimp.texture(), rs.metadata());
    }
    let vram_after = prod.query_memory_usage().dedicated_bytes;
    let delta_mb = (vram_after as f64 - vram_before as f64) / (1024.0 * 1024.0);
    println!(
        "STAGE_E_HANDOFF_1000_RESIZE_50_OK elapsed_ms={elapsed_ms:.1} vram_delta_mb={delta_mb:.2}"
    );
}

#[test]
fn gpu_device_recreation_10_and_adapter_mismatch() {
    let adapters = enumerate_dxgi_adapters();
    let primary_luid = adapters
        .first()
        .expect("expected at least one DXGI adapter")
        .luid;
    for i in 0..10 {
        let mut ctx = D3d11VideoContext::try_create_for_luid(Some(primary_luid))
            .expect("create d3d11 context");
        assert!(!ctx.recreate_if_removed().expect("check removed"));
        assert_eq!(ctx.adapter_luid(), primary_luid, "cycle {i}");
    }

    // Reject invalid shared handles and mismatched adapter LUID.
    let ctx = D3d11VideoContext::try_create_for_luid(Some(primary_luid)).expect("d3d11");
    let surf = SharedGpuSurface::create(
        &ctx,
        160,
        90,
        SharedPixelFormat::Nv12,
        VideoColorSpace::Bt709,
        VideoNominalRange::Limited,
        1,
    )
    .expect("surf");
    let good_meta = surf.metadata();
    let mut bad_meta: SharedFrameMetadata = good_meta;
    bad_meta.adapter_luid = primary_luid ^ 0x55AA_55AA;
    let dup = duplicate_shared_handle_from_self(
        surf.raw_handle_in_owner_process(),
        ctx.adapter_luid(),
        &good_meta,
    )
    .expect("dup");
    assert!(ImportedSharedTexture::open(&ctx, &dup, bad_meta).is_err());
    println!("STAGE_E_DEVICE_RECREATION_10_OK luid=0x{primary_luid:x}");
}

#[test]
fn gpu_utility_crash_recovery_20_and_bridge_isolation() {
    let exe = helix_exe();
    assert!(exe.is_file(), "missing {}", exe.display());
    let broker = MediaBroker::new(exe);
    let adapters = enumerate_dxgi_adapters();
    broker.configure_gpu_target(adapters[0].luid, true);

    // 1. Verify AppContainer bridge rejects privileged ConfigureGpuTarget command on the wire.
    let sid = helix_media::query_current_logon_sid_string().expect("logon sid");
    let (pipe, tok) = broker.open_renderer_bridge(&sid).expect("open bridge");
    let token_bytes = decode_token_hex(&tok).expect("decode token");
    let (mut bw, mut br) = connect_dual_pipe(&pipe, Duration::from_secs(5)).expect("connect pipe");
    let limits = MediaLimits::default();
    write_command(
        &mut bw,
        &MediaCommand::AuthHello {
            version: PROTOCOL_VERSION,
            token: token_bytes,
        },
    )
    .expect("auth hello");
    assert!(matches!(
        read_event(&mut br, &limits),
        Ok(MediaEvent::AuthAck { ok: true, .. })
    ));
    write_command(
        &mut bw,
        &MediaCommand::ConfigureGpuTarget {
            adapter_luid: 0xDEAD,
            enabled: false,
        },
    )
    .expect("send forbidden cmd");
    let ev = read_event(&mut br, &limits).expect("read rejection event");
    let rejected = matches!(
        ev,
        MediaEvent::Error { player_id: 0, ref message } if message.contains("unauthorized")
    );
    drop(bw);
    drop(br);
    assert!(
        rejected,
        "bridge MUST reject ConfigureGpuTarget, got: {ev:?}"
    );

    // 2. 20 forced Media Utility crash recoveries verifying clean pool cleanup and respawn.
    let dir = std::env::temp_dir().join("helix-p14-3-stagee");
    let _ = std::fs::create_dir_all(&dir);
    let mp4 = dir.join("tiny.mp4");
    generate_test_mp4(&mp4, 320, 180, 30, 0.5).expect("gen mp4");
    let bytes = std::fs::read(&mp4).expect("read mp4");
    let _ = std::fs::remove_dir_all(&dir);

    for cycle in 0..20 {
        let prev_crashes = broker.stats().crash_count;
        let p = broker.create_player(true, false).expect("create");
        p.push_data(&bytes).expect("push");
        p.end_of_stream().expect("eof");
        p.play().expect("play");
        let _ = p.recv_timeout(Duration::from_millis(400));
        let killed = broker.terminate_utility_for_test();
        assert!(killed.is_some(), "cycle {cycle}: expected running utility");
        let clr_dl = Instant::now() + Duration::from_secs(3);
        while (broker.gpu_registry().active_pool_count() > 0
            || broker.stats().crash_count <= prev_crashes)
            && Instant::now() < clr_dl
        {
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(p);
        assert!(
            broker.stats().crash_count > prev_crashes,
            "cycle {cycle}: broker must detect utility crash"
        );
        assert_eq!(
            broker.gpu_registry().active_pool_count(),
            0,
            "cycle {cycle}: pools must clear on utility crash"
        );
    }

    broker.shutdown();
    assert!(!broker.stats().running);
    println!("STAGE_E_CRASH_RECOVERY_20_OK bridge_rejected={rejected}");
}
