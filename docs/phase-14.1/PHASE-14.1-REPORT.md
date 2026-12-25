# Báo cáo Tổng kết Phase 14.1 — Media Security Hardening, Release Performance & Codec Validation

- **Dự án:** Helix Browser (`https://github.com/TrkQuang/Helix`)
- **Ngày hoàn tất:** 2026-12-25
- **Nhánh:** `feature/phase-14.1-media-hardening` (tách trực tiếp từ `feature/phase-14.0-media-foundation` @ `3db8e9e`)
- **An toàn Git:** Chỉ commit cục bộ trên nhánh Phase 14.1. **KHÔNG** push, **KHÔNG** merge `main` (`91a7a5e`), **KHÔNG** tạo PR, **KHÔNG** sửa đổi 19 crate gốc.
- **Kết luận tổng thể:** **`CONDITIONAL GO`** *(vượt hoàn toàn cổng bảo mật Low-IL Restricted Token, IPC fuzzing, giải mã H.264/AAC/WAV/MP3, Release benchmark và độ ổn định RAM soak 5 phút; còn điều kiện ở `BUG-14.1-SYNC-01` khi loop bằng `Seek(0.0)`, thiếu encoder VP8/VP9/Opus/Vorbis trên host, thiếu AV1 extension, giới hạn 5 luồng `512 MiB` và chưa có zero-copy).*

---

## 1. Tóm tắt Kết quả Cốt lõi
1. **Bảo mật Sandbox (`F-01`, `F-07`):** Media Utility Process (`--media-process`) đã hạ từ Medium IL xuống **Restricted Token (`DISABLE_MAX_PRIVILEGE | LUA_TOKEN`, `RestrictedSids = [S-1-5-12, S-1-1-0, S-1-5-32-545, TokenUser]`, `TokenIsRestricted=true`) + Low IL (`S-1-16-4096`) + `WindowsJobObject` (`512 MiB`, `ACTIVE_PROCESS_LIMIT=1`) + `bInheritHandles=FALSE` + fail-closed**. Tất cả 4 probe tự cô lập trong tiến trình sống (`C:\Windows\Temp`, `%USERPROFILE%`, `OpenProcess(PROCESS_ALL_ACCESS)`, `cmd.exe`) đều bị chặn.
2. **Bảo mật IPC (`F-02`–`F-05`):** Gắn `S:(ML;;NW;;;LW)`, xác minh `GetNamedPipeServerProcessId` trên cả 2 pipe, ngắt ngay replay `AuthHello`, từ chối `player_id==0` & duplicate `CreatePlayer`, giới hạn `MAX_PENDING_READS=64`, fuzzing xác định **2.500 input (0 panic)**.
3. **Giải mã Thực tế:** `480p`/`720p`/`1080p` `H.264+AAC MP4` (`hw=true`, `0` drop), `WAV/PCM 48kHz`, `MP3` ISO 11172-3, nhận diện container WebM/Ogg, `AV1` trung thực `NOT INSTALLED`, `5/5` container lỗi an toàn.
4. **Release `thin-LTO` & So sánh Brave `159.1.101.68`:** Build thành công (`794.7 s`, `helix-servo.exe = 109.73 MiB`, **0** GStreamer/FFmpeg/OpenSSL 1.1.x). Phát 480p một lượt: `15.6% CPU`, `106.63 MB Priv`, `0` drop, `Med Drift 24.8 ms`. Tổng cây tiến trình `1 tab 480p HTTP`: **Helix `297.54 MB Priv / 266.89 MB WS (4 procs)` vs Brave `305.86 MB Priv / 510.78 MB WS (8 procs)`**.
5. **Phát hiện Thực nghiệm Đáng giá (Soak 300 s & 5 Mixed):**
   - Soak 5 phút (`31 loops`): RAM phẳng tuyệt đối **`123.80 → 126.08 MB (+2.28 MB)`**, `CPU 6.8–9.2%`.
   - **Bắt được bug thật `BUG-14.1-SYNC-01`:** `WasapiAudioOutput` không reset bộ đếm thời gian khi loop bằng `Seek(0.0)` → drift `-986.6 ms/s` từ loop 2 trở đi.
   - `WORKLOAD_5_MIXED` chạm đúng trần cứng **`512 MiB` Job Object** (`511.75 MB`) và tự respawn sạch dưới Low IL (`83.68 MB`).

---

## 2. Đánh giá Cổng Chất lượng (`G1`–`G12`)

### G1 — Cô lập Sandbox Media Utility Process (Restricted Token + Low IL)
- **Trạng thái:** **`GO`**
- **Bằng chứng:** `docs/phase-14.1/MEDIA-SANDBOX-REPORT.md`, `tests/media_hardening_security.rs`, `tests/media_lifecycle_stress.rs`.
- **Chỉ số chính:** `il=0x1000`, `restricted=true`, `in_job=true`, `enabled_privs=["SeChangeNotifyPrivilege"]`, `win_temp/user_profile/parent_open/child_spawn = blocked`, `strict=true`, `no_child=true`, crash recovery giữ nguyên Low IL.
- **Rủi ro còn lại:** `TokenUser` nằm trong `RestrictedSids` để phục vụ pipe owner-only và DXVA/WASAPI (quyền đọc chưa cô lập mạnh bằng `AppContainer`).
- **Tác động:** Giảm mạnh bề mặt leo thang đặc quyền từ parser/codec lỗi.
- **Phase tiếp theo:** Phase 14.2/15 nghiên cứu tách audio/GPU broker để tiến tới `AppContainer`.

### G2 — Bảo toàn Sandbox `AppContainer` của Renderer
- **Trạng thái:** **`GO`**
- **Bằng chứng:** `tests/media_servo_web.rs`, `tests/origin_isolation_sop.rs` (`4/4` rerun), `tests/sandbox_crash_recovery.rs` (`1/1`), `tests/wpt_compat.rs` (`4/4`).
- **Chỉ số chính:** Zero-capability `AppContainer` (`Caps=0`, `Low 0x1000`) không bị suy yếu; `<video>` phát thực trong `-M --headless`.
- **Rủi ro còn lại:** 1 lần flake timing thoáng qua ở `sop_dom_postmessage_storage_cookie_and_opaque_iframes` (`xhostCookie` chưa kịp load).
- **Tác động:** Bảo toàn ranh giới cách ly nội dung web không tin cậy.
- **Phase tiếp theo:** Ổn định đồng bộ chờ iframe trong test `origin_isolation_sop`.

### G3 — Bảo mật IPC & Fuzz Testing
- **Trạng thái:** **`GO`**
- **Bằng chứng:** `docs/phase-14.1/MEDIA-IPC-SECURITY-REPORT.md`, `tests/media_hardening_security.rs`, `tests/media_poc_integration.rs`.
- **Chỉ số chính:** `GetNamedPipeServerProcessId` trên 2 pipe, `S:(ML;;NW;;;LW)`, chặn replay `AuthHello`, `player_id==0`, duplicate `CreatePlayer`, `MAX_PENDING_READS=64`, **2.500 fuzz input (`0` panic)**.
- **Rủi ro còn lại:** Chưa chạy `libFuzzer`/`cargo-fuzz` dài hạn ngoài tiến trình.
- **Tác động:** Ngăn pipe squatting, replay và crash/OOM từ message IPC dị dạng.
- **Phase tiếp theo:** Bổ sung harness fuzzing liên tục ở Phase 14.2+.

### G4 — Xác minh Codec Thực tế & Chống lỗi Container
- **Trạng thái:** **`CONDITIONAL GO`**
- **Bằng chứng:** `docs/phase-14.1/MEDIA-CODEC-VALIDATION.md`, `tests/media_codec_validation.rs`.
- **Chỉ số chính:** `480p`/`720p`/`1080p` H.264+AAC (`hw=true`, `0` drop), `WAV 48kHz`, `MP3` ISO 11172-3, WebM/Ogg header recognized, `5/5` malformed safe (`pid=15568`).
- **Rủi ro còn lại:** `VP8`/`VP9`/`Opus`/`Vorbis` là `NOT TESTED` (không có `ffmpeg` tạo bitstream hợp pháp); `AV1` là `NOT INSTALLED`; thiếu MSE/EME.
- **Tác động:** Chưa đảm bảo tương thích đầy đủ với mọi trang video hiện đại (YouTube/WebM/AV1).
- **Phase tiếp theo:** Phase 14.2 bổ sung bộ fixture VP8/VP9/Opus/Vorbis hợp pháp và đánh giá `dav1d`/`rav1d` cho AV1.

### G5 — Release Build (`thin-LTO`) & PE Dependencies
- **Trạng thái:** **`GO`**
- **Bằng chứng:** `docs/phase-14.1/MEDIA-RELEASE-BENCHMARK.md`, `dumpbin /dependents`.
- **Chỉ số chính:** Build `794.7 s` (`exit=0`), `helix-servo.exe = 109.73 MiB`, `media_benchmark.exe = 0.45 MiB`, **0** GStreamer/FFmpeg/OpenSSL 1.1.x.
- **Rủi ro còn lại:** Kích thước binary còn ~110 MiB (do `Servo 0.9.0` + SpiderMonkey JIT).
- **Tác động:** Phân phối sạch, không kéo runtime codec ngoài hay GPL DLL.
- **Phase tiếp theo:** Theo dõi kích thước binary ở Phase 14.2.

### G6 — Hiệu năng Giải mã Release & Tải Phần cứng
- **Trạng thái:** **`CONDITIONAL GO`**
- **Bằng chứng:** `docs/phase-14.1/data/media_benchmark_release.txt`.
- **Chỉ số chính:** `480p` (`15.6% CPU`, `106.63 MB`), `720p` (`21.8%`, `138.18 MB`), `1080p` (`36.6%`, `201.34 MB`), `3×480p` (`261.64 MB`, `45.0%`), `pause_cmd=0.03ms`, `seek_ack=3.2ms`.
- **Rủi ro còn lại:** `5 mixed` (`1×1080p+2×720p+2×480p`) chạm trần cứng `512 MiB` Job Object do copy CPU RGB32.
- **Tác động:** Phù hợp 1–3 luồng video phổ thông; hạn chế khi mở đồng thời 5 luồng HD.
- **Phase tiếp theo:** Phase 14.2 triển khai zero-copy `NV12` để giảm đỉnh bộ nhớ và CPU.

### G7 — So sánh Công bằng với Brave Stable `159.1.101.68`
- **Trạng thái:** **`GO`**
- **Bằng chứng:** `docs/phase-14.1/MEDIA-BRAVE-COMPARISON.md`, `docs/phase-14.1/data/helix_vs_brave_tree.txt`.
- **Chỉ số chính:** Idle: Helix `190.52 MB Priv / 152.17 MB WS (3 procs)` vs Brave `219.66 MB / 372.91 MB (7 procs)`. Video 480p HTTP: Helix `297.54 MB / 266.89 MB (4 procs)` vs Brave `305.86 MB / 510.78 MB (8 procs)`.
- **Rủi ro còn lại:** Helix chạy `--headless` và thiếu MSE/EME/AV1; delta media của Helix (`+107 MB`) cao hơn Brave (`+86 MB`).
- **Tác động:** Chứng minh kiến trúc Helix + lazy spawn cạnh tranh tốt trên laptop 8 GB RAM.
- **Phase tiếp theo:** Đo lại GUI đầy đủ sau khi có zero-copy ở Phase 14.2.

### G8 — Độ ổn định Vòng đời 100 Chu kỳ & Soak 5 Phút
- **Trạng thái:** **`CONDITIONAL GO`**
- **Bằng chứng:** `docs/phase-14.1/MEDIA-LIFECYCLE-STRESS-REPORT.md`, `docs/phase-14.1/data/media_soak_300s_release.txt`.
- **Chỉ số chính:** Soak 300 s (`31 loops`): **`123.80 → 126.08 MB (+2.28 MB)`**, 0 crash. 100 chu kỳ Debug: `85.98 → 136.22 MB` (dao động `peak=169.28 MB`, `+50.24 MB`), 0 crash.
- **Rủi ro còn lại:** Dao động `+50.24 MB` khi tạo/hủy `IMFSourceReader` 100 lần liên tiếp (pool driver D3D11/MFT).
- **Tác động:** Phát liên tục lâu dài rất ổn định; đóng/mở hàng trăm player nên có cơ chế idle recycle.
- **Phase tiếp theo:** Thêm chính sách idle TTL recycle ở Phase 14.2.

### G9 — Đồng bộ Âm thanh – Hình ảnh (A/V Sync)
- **Trạng thái:** **`CONDITIONAL GO`** *(đạt 1 lượt, **chưa đạt** khi loop `Seek(0.0)`)*
- **Bằng chứng:** `docs/phase-14.1/MEDIA-AV-SYNC-REPORT.md`.
- **Chỉ số chính:** 1 lượt: `Med Drift 16.2–24.8 ms`, `0` drop, `1–9` underrun. Soak loop `Seek(0.0)`: **`BUG-14.1-SYNC-01`** (`slope = -986.6 ms/s`, `Max Drift 287,461 ms`).
- **Rủi ro còn lại:** `WasapiAudioOutput` chưa reset mốc `audio_master_ms` sau `Seek`/`EndOfStream` loop.
- **Tác động:** Video phát 1 lượt bình thường tốt; `<video loop>` hoặc tua lặp nhiều lần sẽ mất đồng bộ nghiêm trọng.
- **Phase tiếp theo:** **Ưu tiên số 1 Phase 14.2:** `WasapiAudioOutput::reset_position_anchor()`.

### G10 — An toàn Bộ nhớ & Kiểm soát `unsafe` Rust
- **Trạng thái:** **`GO`**
- **Bằng chứng:** `docs/phase-14.1/MEDIA-SECURITY-AUDIT.md`.
- **Chỉ số chính:** `0` `unsafe` trong `helix-servo-shell` (`#![forbid(unsafe_code)]`) và 18 crate gốc untouched; `83` khối `unsafe` cô lập trong 9 file FFI của `helix-media` (`0` `transmute`).
- **Rủi ro còn lại:** Cần duy trì kiểm tra tự động mọi `unsafe` mới ở các phase sau.
- **Tác động:** Giới hạn tối đa phạm vi phải audit bộ nhớ thủ công.
- **Phase tiếp theo:** Duy trì chính sách `#![forbid(unsafe_code)]`.

### G11 — Hồi quy Bộ Kiểm thử & Chất lượng Mã nguồn
- **Trạng thái:** **`GO`**
- **Bằng chứng:** `docs/phase-14.1/PHASE-14.1-TEST-REPORT.md`.
- **Chỉ số chính:** `fmt --check` PASS, `clippy --all-targets -- -D warnings` **0** Helix warnings, **`43/43` test PASS** (có 1 transient flake rerun PASS), `LEFTOVER=0`.
- **Rủi ro còn lại:** 7 warning cũ trong `patches/servo-net-0.9.0`.
- **Tác động:** Không làm gãy tính năng Phase 13.2–14.0.
- **Phase tiếp theo:** Sửa timing wait của `origin_isolation_sop`.

### G12 — Sẵn sàng Zero-Copy cho Phase 14.2
- **Trạng thái:** **`GO`** *(tài liệu sẵn sàng; **chưa** triển khai code zero-copy)*
- **Bằng chứng:** `docs/phase-14.1/MEDIA-ZERO-COPY-READINESS.md`, `ADR-0044-MEDIA-RESOURCE-PIPELINE.md`.
- **Chỉ số chính:** Đã lập bản đồ đầy đủ 5 bản sao CPU hiện tại (`46.9 / 105.5 / 237.3 MiB/s` mỗi copy) và kiến trúc `DXGI SHARED_NTHANDLE` + `NV12` cho Phase 14.2.
- **Rủi ro còn lại:** Cần cầu nối `DuplicateHandle` an toàn và hook external image của WebRender.
- **Tác động:** Định hướng rõ ràng giúp Phase 14.2 giảm đỉnh RAM `5 mixed` và delta `+107 MB`.
- **Phase tiếp theo:** Triển khai PoC zero-copy ở Phase 14.2.

---

## 3. Danh mục 13 Tài liệu Tiếng Việt (`docs/phase-14.1/`)
1. `PHASE-14.1-REPORT.md` *(tài liệu này)*
2. `MEDIA-SECURITY-AUDIT.md`
3. `MEDIA-SANDBOX-REPORT.md`
4. `MEDIA-IPC-SECURITY-REPORT.md`
5. `MEDIA-CODEC-VALIDATION.md`
6. `MEDIA-RELEASE-BENCHMARK.md`
7. `MEDIA-BRAVE-COMPARISON.md`
8. `MEDIA-LIFECYCLE-STRESS-REPORT.md`
9. `MEDIA-AV-SYNC-REPORT.md`
10. `MEDIA-ZERO-COPY-READINESS.md`
11. `PHASE-14.1-TEST-REPORT.md`
12. `ADR-0043-MEDIA-UTILITY-SANDBOX.md`
13. `ADR-0044-MEDIA-RESOURCE-PIPELINE.md`
