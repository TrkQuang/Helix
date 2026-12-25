//! Stage D, E, F & I — Kiểm thử `PoC` **`D3D11 Shared Texture` (`SHARED_NTHANDLE` + `IDXGIKeyedMutex`)**,
//! giải mã phần cứng **`WMF NV12` thẳng trong VRAM** (`0` CPU readback), chuyển đổi màu
//! **`NV12 → BGRA8` 100% trên GPU**, chuyển handle liên tiến trình **Low-IL Utility → Browser**,
//! kiểm tra đa adapter (**RTX 3050 / Intel UHD**), `invalid_handle`, timeout mutex và stress 1.000 vòng.
#![cfg(all(feature = "servo-engine", windows))]

use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;

use helix_media::wmf::memory_stream::MemoryStreamHandle;
use helix_media::wmf::MfGuard;
use helix_media::{
    duplicate_shared_handle_from_self, enumerate_dxgi_adapters, generate_test_mp4,
    readback_bgra_for_verification, D3d11Nv12Converter, D3d11VideoContext, ImportedSharedTexture,
    MediaBroker, MediaLimits, SharedFrameMetadata, SharedGpuSurface, SharedPixelFormat,
    VideoColorSpace, VideoNominalRange, WmfNv12GpuDecoder,
};

fn exe_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"))
}

#[test]
fn shared_texture_create_and_import_bgra8_and_nv12() {
    let prod = D3d11VideoContext::try_create().expect("producer D3D11 device");
    let cons = D3d11VideoContext::try_create_for_luid(Some(prod.adapter_luid()))
        .expect("consumer D3D11 device same LUID");
    println!(
        "D3D11_DEVICES adapter=\"{}\" luid=0x{:x}",
        prod.adapter_description(),
        prod.adapter_luid()
    );

    for fmt in [SharedPixelFormat::Bgra8, SharedPixelFormat::Nv12] {
        let mut s = SharedGpuSurface::create(
            &prod,
            320,
            180,
            fmt,
            VideoColorSpace::Bt709,
            VideoNominalRange::Limited,
            1,
        )
        .expect("create shared surface");
        s.write_test_pattern(&prod, 180, 128, 128, 500)
            .expect("write pattern");
        s.set_frame_timing(33, 1);

        let imported =
            ImportedSharedTexture::open(&cons, s.as_handle(), s.metadata()).expect("import");
        imported.acquire_sync(1, 500).expect("consumer acquire");
        let meta = imported.metadata();
        assert_eq!((meta.width, meta.height, meta.format), (320, 180, fmt));
        assert_eq!(meta.pts_ms, 33);
        imported.release_sync(0).expect("consumer release");
        println!(
            "SHARED_TEX_OK format={fmt:?} {}x{}",
            meta.width, meta.height
        );
    }
}

#[test]
fn wmf_nv12_real_decode_to_shared_texture_and_gpu_color_conversion() {
    let _mf = MfGuard::new().expect("MFGuard");
    let prod = D3d11VideoContext::try_create().expect("producer D3D11");
    let cons =
        D3d11VideoContext::try_create_for_luid(Some(prod.adapter_luid())).expect("consumer D3D11");

    let dir = std::env::temp_dir().join("helix-phase14-2-d3d11");
    let _ = std::fs::create_dir_all(&dir);

    for (label, w, h) in [
        ("480p", 854_u32, 480_u32),
        ("720p", 1280, 720),
        ("1080p", 1920, 1080),
    ] {
        let p = dir.join(format!("nv12_{label}.mp4"));
        generate_test_mp4(&p, w, h, 30, 0.5).expect("generate mp4");
        let bytes = std::fs::read(&p).expect("read mp4");
        let _ = std::fs::remove_file(&p);

        let stream = MemoryStreamHandle::new(MediaLimits::default().max_stream_buffer_bytes);
        stream.push(&bytes).expect("push");
        stream.mark_eof();

        let decoder = WmfNv12GpuDecoder::open(&stream, &prod, MediaLimits::default())
            .expect("open WmfNv12GpuDecoder");
        let (dw, dh) = decoder.dimensions();
        assert_eq!((dw, dh), (w, h));

        let mut shared = SharedGpuSurface::create(
            &prod,
            dw,
            dh,
            SharedPixelFormat::Nv12,
            decoder.color_space(),
            decoder.nominal_range(),
            1,
        )
        .expect("create NV12 shared surface");
        let mut gpu_frames = 0_u32;
        let mut total_frames = 0_u32;
        let imported = ImportedSharedTexture::open(&cons, shared.as_handle(), shared.metadata())
            .expect("open");
        let converter = D3d11Nv12Converter::new(&cons, dw, dh).expect("D3d11Nv12Converter");

        let mut first_sample_ok = false;
        while let Some((pts_ms, via_dxgi_vram)) = decoder
            .decode_next_into_shared(&prod, &mut shared, 1, 500)
            .expect("decode_next_into_shared")
        {
            total_frames += 1;
            if via_dxgi_vram {
                gpu_frames += 1;
            }
            imported.acquire_sync(1, 500).expect("consumer acquire");
            if total_frames == 1 {
                let bgra_tex = converter
                    .convert_to_bgra(&cons, imported.texture(), shared.metadata())
                    .expect("GPU NV12->BGRA8 VideoProcessorBlt");
                let px = readback_bgra_for_verification(&cons, &bgra_tex, dw, dh)
                    .expect("staging readback");
                // Xác nhận khung hình không bị đen toàn bộ / không lỗi alpha sau chuyển màu GPU.
                let non_black = px
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .take(20_000)
                    .filter(|p| p[0] > 15 || p[1] > 15 || p[2] > 15)
                    .count();
                first_sample_ok = non_black > 5000 && pts_ms == 0;
            }
            imported.release_sync(0).expect("consumer release");
            if total_frames >= 5 {
                break;
            }
        }
        assert!(total_frames >= 5, "{label} frames={total_frames}");
        assert!(
            first_sample_ok,
            "{label} GPU NV12->BGRA8 conversion produced blank/wrong frame"
        );
        println!(
            "WMF_NV12_SHARED_OK {label}: {dw}x{dh} frames={total_frames} via_dxgi_vram={gpu_frames}/{total_frames} cs={:?} range={:?} y_stride={}",
            decoder.color_space(),
            decoder.nominal_range(),
            decoder.y_stride(),
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cross_process_low_il_utility_to_browser_shared_nt_handle_transfer() {
    let broker = MediaBroker::new(exe_path());
    let _caps = broker.query_capabilities().expect("spawn Low-IL utility");
    let insp = broker.utility_inspection().expect("inspection");
    assert_eq!(insp.integrity_level_rid, 0x1000);
    assert!(insp.is_restricted_token);

    let consumer = D3d11VideoContext::try_create().expect("browser D3D11 device");
    let (dup_handle, meta) = broker
        .request_and_duplicate_shared_test_frame(
            320,
            180,
            SharedPixelFormat::Nv12,
            VideoColorSpace::Bt709,
            VideoNominalRange::Limited,
            7,
            180, // luma sáng rõ (~#B4)
            128, // neutral U
            128, // neutral V
            consumer.adapter_luid(),
        )
        .expect("cross-process DuplicateHandle from Low-IL utility");

    let imported =
        ImportedSharedTexture::open(&consumer, &dup_handle, meta).expect("OpenSharedResource1");
    imported.acquire_sync(1, 500).expect("acquire key=1");
    let conv = D3d11Nv12Converter::new(&consumer, meta.width, meta.height).expect("converter");
    let bgra_tex = conv
        .convert_to_bgra(&consumer, imported.texture(), meta)
        .expect("GPU NV12->BGRA8");
    let px = readback_bgra_for_verification(&consumer, &bgra_tex, meta.width, meta.height)
        .expect("readback");
    imported.release_sync(0).expect("release key=0");

    // Kiểm tra màu xám sáng trung tính BT.709 limited (Y=180, U=128, V=128 -> R≈G≈B≈191).
    let sample = &px[(90 * 320 + 160) * 4..(90 * 320 + 160) * 4 + 4];
    let (b, g, r) = (sample[0], sample[1], sample[2]);
    println!(
        "CROSS_PROC_LOW_IL_SHARED_OK util_pid={} il=0x{:x} luid=0x{:x} gen={} pixel_rgb=({r},{g},{b})",
        insp.pid, insp.integrity_level_rid, meta.adapter_luid, meta.generation
    );
    assert!(
        r > 140 && g > 140 && b > 140 && (i32::from(r) - i32::from(g)).abs() < 20,
        "unexpected BT.709 converted RGB: ({r},{g},{b})"
    );

    // Đảm bảo metadata sai kích thước bị từ chối rõ ràng.
    let mut forged = meta;
    forged.width = 640;
    assert!(
        ImportedSharedTexture::open(&consumer, &dup_handle, forged).is_err(),
        "forged width metadata must be rejected"
    );

    drop(imported);
    drop(dup_handle);
    broker.shutdown();
}

#[test]
fn invalid_handle_rejection() {
    let ctx = D3d11VideoContext::try_create().expect("D3D11");
    let meta = SharedFrameMetadata {
        width: 64,
        height: 64,
        pts_ms: 0,
        generation: 1,
        format: SharedPixelFormat::Bgra8,
        color_space: VideoColorSpace::Bt709,
        nominal_range: VideoNominalRange::Full,
        adapter_luid: ctx.adapter_luid(),
        y_stride: 256,
        uv_stride: 0,
    };
    for bad in [0_u64, u64::MAX, 0xDEAD_BEEF_u64] {
        assert!(
            duplicate_shared_handle_from_self(bad, ctx.adapter_luid(), &meta).is_err(),
            "expected rejection for forged handle 0x{bad:x}"
        );
    }
    println!("INVALID_HANDLE_REJECTION_OK");
}

#[test]
fn adapter_mismatch_and_multi_adapter_rtx3050_intel_uhd() {
    let adapters = enumerate_dxgi_adapters();
    assert!(!adapters.is_empty(), "expected at least 1 DXGI adapter");
    for a in &adapters {
        println!(
            "DXGI_ADAPTER [{}] \"{}\" luid=0x{:x} vram={}MB sw={}",
            a.index,
            a.description,
            a.luid,
            a.dedicated_vram_bytes / (1024 * 1024),
            a.is_software
        );
    }

    let hw: Vec<_> = adapters.iter().filter(|a| !a.is_software).collect();
    if hw.len() >= 2 {
        let a0 = D3d11VideoContext::try_create_for_luid(Some(hw[0].luid)).expect("adapter 0");
        let a1 = D3d11VideoContext::try_create_for_luid(Some(hw[1].luid)).expect("adapter 1");
        let s = SharedGpuSurface::create(
            &a0,
            128,
            128,
            SharedPixelFormat::Nv12,
            VideoColorSpace::Bt709,
            VideoNominalRange::Limited,
            1,
        )
        .expect("surface on adapter 0");
        // Khác LUID phải bị chặn sớm trước khi gọi OpenSharedResource1!
        let err = ImportedSharedTexture::open(&a1, s.as_handle(), s.metadata());
        assert!(err.is_err(), "cross-adapter LUID mismatch must be rejected");
        println!(
            "ADAPTER_MISMATCH_REJECTED_OK \"{}\" (0x{:x}) != \"{}\" (0x{:x})",
            a0.adapter_description(),
            a0.adapter_luid(),
            a1.adapter_description(),
            a1.adapter_luid()
        );
    } else {
        let a0 = D3d11VideoContext::try_create().expect("single adapter");
        let s = SharedGpuSurface::create(
            &a0,
            128,
            128,
            SharedPixelFormat::Nv12,
            VideoColorSpace::Bt709,
            VideoNominalRange::Limited,
            1,
        )
        .expect("surface");
        let mut bad_meta = s.metadata();
        bad_meta.adapter_luid = bad_meta.adapter_luid.wrapping_add(1);
        assert!(ImportedSharedTexture::open(&a0, s.as_handle(), bad_meta).is_err());
        println!("ADAPTER_MISMATCH_SYNTHETIC_OK");
    }
    // LUID không tồn tại phải trả lỗi sạch (fallback CPU an toàn).
    assert!(D3d11VideoContext::try_create_for_luid(Some(0x7FFF_0000_1234)).is_err());
}

#[test]
fn device_removed_check_and_keyed_mutex_timeout() {
    let ctx = D3d11VideoContext::try_create().expect("D3D11");
    ctx.check_device_removed()
        .expect("fresh device must be healthy");

    let s = SharedGpuSurface::create(
        &ctx,
        128,
        128,
        SharedPixelFormat::Bgra8,
        VideoColorSpace::Bt709,
        VideoNominalRange::Full,
        1,
    )
    .expect("surface");
    // Chưa ai ReleaseSync(1) nên chờ key=1 phải timeout sạch (không deadlock).
    let timed_out = s.acquire_sync(1, 30);
    assert!(timed_out.is_err(), "expected KeyedMutex timeout on key=1");
    println!(
        "KEYED_MUTEX_TIMEOUT_AND_DEVICE_CHECK_OK err={}",
        timed_out.unwrap_err()
    );
}

#[test]
fn nv12_bt601_vs_bt709_and_limited_vs_full_color_matrix() {
    let ctx = D3d11VideoContext::try_create().expect("D3D11");
    let conv = D3d11Nv12Converter::new(&ctx, 64, 64).expect("converter");

    let mut samples = Vec::new();
    for (label, cs, range) in [
        (
            "bt601_limited",
            VideoColorSpace::Bt601,
            VideoNominalRange::Limited,
        ),
        (
            "bt709_limited",
            VideoColorSpace::Bt709,
            VideoNominalRange::Limited,
        ),
        (
            "bt709_full",
            VideoColorSpace::Bt709,
            VideoNominalRange::Full,
        ),
    ] {
        let s = SharedGpuSurface::create(&ctx, 64, 64, SharedPixelFormat::Nv12, cs, range, 1)
            .expect("create nv12");
        // Chromatic Y=128, U=64, V=200 (vùng đỏ-cam nhạy cảm với sự khác biệt ma trận BT.601 vs BT.709).
        s.write_test_pattern(&ctx, 128, 64, 200, 500)
            .expect("write chromatic nv12");
        s.acquire_sync(1, 500).expect("acquire");
        let out = conv
            .convert_to_bgra(&ctx, s.texture(), s.metadata())
            .expect("convert");
        let px = readback_bgra_for_verification(&ctx, &out, 64, 64).expect("readback");
        s.release_sync(0).expect("release");
        let p = &px[(32 * 64 + 32) * 4..(32 * 64 + 32) * 4 + 4];
        println!(
            "NV12_COLOR_MATRIX {label}: rgb=({},{},{})",
            p[2], p[1], p[0]
        );
        samples.push((label, p[2], p[1], p[0]));
    }
    // BT.601 vs BT.709 và Limited vs Full đều phải cho đầu ra RGB đỏ chiếm ưu thế và hợp lệ.
    for (label, r, g, b) in &samples {
        assert!(
            *r > *b && *r > 180,
            "{label} chromatic red channel unexpected: ({r},{g},{b})"
        );
    }
    // Xác nhận ít nhất 1 cặp ma trận/range tạo khác biệt pixel thực (chứng tỏ driver áp dụng ColorSpace1).
    let bt601 = (samples[0].1, samples[0].2, samples[0].3);
    let bt709_lim = (samples[1].1, samples[1].2, samples[1].3);
    let bt709_full = (samples[2].1, samples[2].2, samples[2].3);
    assert!(
        bt601 != bt709_lim || bt709_lim != bt709_full,
        "expected VideoProcessorSetStreamColorSpace1 to differentiate BT.601/BT.709/range"
    );
}

#[test]
fn producer_consumer_stress_and_texture_lifecycle_1000() {
    let prod = D3d11VideoContext::try_create().expect("prod");
    let cons = D3d11VideoContext::try_create_for_luid(Some(prod.adapter_luid())).expect("cons");
    let vram_before = prod.query_memory_usage().dedicated_bytes;

    for i in 0..1000_u64 {
        let mut s = SharedGpuSurface::create(
            &prod,
            128,
            128,
            SharedPixelFormat::Nv12,
            VideoColorSpace::Bt709,
            VideoNominalRange::Limited,
            i,
        )
        .expect("create");
        s.acquire_sync(0, 200).expect("prod acq");
        s.set_frame_timing(i * 16, i);
        s.release_sync(1).expect("prod rel");

        let imp = ImportedSharedTexture::open(&cons, s.as_handle(), s.metadata()).expect("imp");
        imp.acquire_sync(1, 200).expect("cons acq");
        imp.release_sync(0).expect("cons rel");
        // Đảm bảo handle hợp lệ rồi tự đóng qua OwnedHandle khi hết vòng lặp.
        assert!(s.as_handle().as_raw_handle() as usize != 0);
    }

    let vram_after = prod.query_memory_usage().dedicated_bytes;
    let delta_mb = ((i128::from(vram_after) - i128::from(vram_before)) as f64) / (1024.0 * 1024.0);
    println!("TEXTURE_LIFECYCLE_1000_OK vram_delta={delta_mb:+.2}MB");
    assert!(
        delta_mb < 64.0,
        "unexpected VRAM growth after 1000 cycles: {delta_mb:.2}MB"
    );
}

#[test]
fn resource_release_after_utility_crash() {
    let broker = MediaBroker::new(exe_path());
    let consumer = D3d11VideoContext::try_create().expect("consumer");
    let (dup, meta) = broker
        .request_and_duplicate_shared_test_frame(
            128,
            128,
            SharedPixelFormat::Nv12,
            VideoColorSpace::Bt709,
            VideoNominalRange::Limited,
            9,
            120,
            128,
            128,
            consumer.adapter_luid(),
        )
        .expect("dup");
    let dead_pid = broker.terminate_utility_for_test().expect("kill utility");
    std::thread::sleep(std::time::Duration::from_millis(250));

    // Consumer vẫn có thể hủy handle/resource an toàn sau khi utility process crash.
    let imp = ImportedSharedTexture::open(&consumer, &dup, meta);
    if let Ok(tex) = imp {
        drop(tex);
    }
    drop(dup);
    broker.shutdown();
    println!("RESOURCE_RELEASE_AFTER_CRASH_OK dead_pid={dead_pid}");
}
