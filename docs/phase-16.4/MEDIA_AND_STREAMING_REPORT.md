# Báo cáo Media & Streaming — Helix Browser Phase 16.4

**Phạm vi:** `crates/helix-media`, `crates/helix-servo-shell` (kết nối Mute Tab / DOM Fullscreen), và `patches/servo-constellation-0.9.0`.  
**Nhánh:** `feature/phase-16-compatibility-release` (nền `58ccaf7`).  
**Nguyên tắc:** 0 FFmpeg / 0 GStreamer / 0 Chromium, 0 shim giả (`window.MediaSource` **không** được fake), cô lập `unsafe` nghiêm ngặt (`#![forbid(unsafe_code)]` trên `fmp4.rs` và toàn bộ `helix-servo-shell`).

---

## 1. Real per-tab / per-PID WASAPI Mute Tab

### 1.1 Kiến trúc backend (`crates/helix-media`)

Trong [broker.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-media/src/broker.rs), bổ sung `MuteRegistry` được bảo vệ bởi `Arc<Mutex<MuteRegistry>>` bên trong `BrokerInner`:

- `pid_players: HashMap<u32, HashSet<u64>>`: ánh xạ OS PID của tiến trình client sang tập `broker_id` đang hoạt động.
- `player_to_pid: HashMap<u64, u32>`: chỉ mục ngược phục vụ giải phóng O(1) khi hủy player.
- `pid_mute_state: HashMap<u32, bool>`: trạng thái mute tường minh theo PID (ưu tiên cao hơn `global_muted`).
- `global_muted: bool`: trạng thái mute mặc định toàn cục (khi gọi `set_all_mute`).

Luồng vòng đời & đồng bộ trạng thái:

1. **Xác thực PID thật từ kernel:** `run_renderer_bridge_session` lấy `client_pid` trực tiếp từ `DualPipeServer::accept()` (đã xác minh cả hai pipe `-cmd` và `-evt` cùng thuộc một PID khác 0). Đường trực tiếp trên Browser (`MediaBroker::create_player`) dùng `std::process::id()`.
2. **Lan truyền ngay lập tức (`init_mute`):** Khi `CreatePlayer` thành công, `register_player_and_sync_mute` ghi nhận `(owner_pid, player_id)` và kiểm tra `is_pid_muted(owner_pid)`. Nếu PID (hoặc global) đang bị mute, Broker lập tức gửi `MediaCommand::SetMute { player_id, muted: true }` ngay sau `CreatePlayer` — không có cửa sổ đua (race) vì `CreatePlayer` đã được ghi ra pipe trước khi đăng ký. Phía Utility (`src/utility.rs`), `UtilityPlayer.muted` lưu cờ ngay cả trước khi thread decode khởi động và truyền thành `init_mute` cho `WasapiAudioOutput::start`.
3. **Không rò rỉ tài nguyên:** `destroy_player` gỡ `player_id` khỏi cả hai map và xóa entry PID khi set rỗng; `shutdown` gọi `clear_active_players()`; khi phiên bridge ngắt kết nối, `clear_pid_mute_if_idle(client_pid)` dọn trạng thái override nếu PID không còn player sống.
4. **Không spawn sớm khi rảnh:** Gọi `set_session_mute_by_pid` / `set_all_mute` khi Media Utility chưa chạy chỉ lưu trạng thái vào `MuteRegistry` và trả `Ok(0)`.

Public API đã bổ sung trên `MediaBroker`:

- `set_session_mute_by_pid(&self, pid: u32, muted: bool) -> Result<usize, MediaError>`
- `set_all_mute(&self, muted: bool) -> Result<usize, MediaError>`
- `active_players_for_pid(&self, pid: u32) -> usize`
- `is_pid_muted(&self, pid: u32) -> bool`
- `is_global_muted(&self) -> bool`
- `active_player_pids(&self) -> Vec<u32>`
- `clear_pid_mute(&self, pid: u32)`

Trong [wasapi.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-media/src/wasapi.rs), tách hàm thuần `pub fn effective_audio_gain(volume: f32, muted: bool) -> f32` dùng trực tiếp trong `fill_audio_buffer`: trả `0.0` khi `muted == true` hoặc `volume` không hữu hạn, ngược lại clamp `[0.0, 1.0]`.

### 1.2 Kết nối phía shell (`crates/helix-servo-shell` & `servo-constellation-0.9.0`)

- **Theo dõi PID theo `WebViewId`:** `patches/servo-constellation-0.9.0` bổ sung `servo_constellation::webview_content_process_pids(WebViewId) -> Vec<u32>` (không dùng `unsafe`/`unwrap`/`panic`, dùng `std::rc::Weak` khớp `BrowsingContextGroup::event_loops`).
- **Wrapper media:** [media_backend.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-servo-shell/src/media_backend.rs#L87-L108) expose `set_session_mute_by_pid`, `set_all_mute`, và `clear_pid_mute` qua `get_global_broker()`.
- **Chính sách cách ly trung thực:** [engine.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-servo-shell/src/engine.rs#L1246-L1258) và `apply_tab_mute` ([engine.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-servo-shell/src/engine.rs#L3152-L3212)) xử lý rõ 3 trường hợp:
  - `TabMuteOutcome::Applied` (`isolated_pid: true`): gọi `set_session_mute_by_pid` cho PID riêng của tab.
  - `TabMuteOutcome::Applied` (`isolated_pid: false`): chỉ dùng `set_all_mute` khi là **tab duy nhất** đang mở.
  - `TabMuteOutcome::SharedProcess`: khi nhiều tab dùng chung content process (`ProcessSiteKey` hoặc single-process đa tab), **không** âm thầm mute tab khác — trả trạng thái trung thực cho UI.
  - Khi đóng tab (`close_tab`, [engine.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-servo-shell/src/engine.rs#L2032-L2060)), chỉ gọi `clear_pid_mute` cho các PID không còn thuộc tab nào khác.
- **UI & điều hướng:** [window.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-servo-shell/src/window.rs#L1625-L1664) gắn `ContextMenuCmd::TabToggleMute(i)` với thông báo trạng thái rõ ràng và gọi lại `shell.apply_tab_mute(tid)` khi `LoadStatusChanged` (`HeadParsed`/`Complete`) đối với tab đang mute ([window.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-servo-shell/src/window.rs#L2108)).

> **Ghi chú trung thực về WebAudio:** Tính năng Mute Tab hiện chặn **âm thanh HTML5 `<video>`/`<audio>` thật qua WASAPI**. WebAudio API trong `servo = "0.9.0"` upstream vẫn dùng `DummyBackend` nên chưa phát/tắt âm qua đường WASAPI này; thông báo trạng thái trên UI ghi rõ giới hạn đó.

---

## 2. DOM `requestFullscreen()` & `<video controls>`

### 2.1 Hoàn thiện DOM Fullscreen

- Tách rõ `browser_fullscreen` (`F11`) và `dom_fullscreen` (`Element.requestFullscreen()`) trong [window.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-servo-shell/src/window.rs#L829) và [window.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-servo-shell/src/window.rs#L1016).
- Hàm `exit_dom_fullscreen_if_active()` ([window.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-servo-shell/src/window.rs#L1046)) gọi `shell.exit_active_fullscreen()` ([engine.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-servo-shell/src/engine.rs#L3140)) khi nhấn `Esc`, chuyển tab hoặc đóng tab.
- Trong [surface.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-servo-shell/src/chrome/surface.rs#L330-L479), khi `self.is_fullscreen == true`, toàn bộ thanh công cụ Chrome và `sidebar` bị ẩn trên cả đường GPU lẫn CPU. Cả `self.devtools.open` lẫn `self.sidebar.open` đều không bị ghi đè khi vào/thoát fullscreen, nên khi thoát `Esc` bố cục DevTools, sidebar và trạng thái `F11` trước đó được khôi phục nguyên vẹn.
- Bỏ qua sự kiện `FullscreenChanged` phát ra từ tab chạy nền.

### 2.2 Tình trạng `<video controls>` gốc (upstream Servo 0.9.0)

Theo khảo sát mã nguồn tại [engine.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-servo-shell/src/engine.rs#L2332) (đối chiếu `servo-script-0.9.0/dom/html/htmlmediaelement.rs:354-399`):

- Upstream `servo 0.9.0` đang trả `should_mark_as_ua_widget() -> false` khiến thanh điều khiển `<video controls>` gốc chưa kích hoạt tự động dù đã có `media-controls.js:458-469` và `fullscreen_is_supported() -> true` (`document_overlay_handler.rs:189-193`).
- Các trang dùng **custom JS controls** và **DOM `requestFullscreen()`** hoạt động bình thường.

---

## 3. Parser ISO BMFF Fragmented MP4 (`fMP4`) thuần Rust an toàn

Module mới: [fmp4.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-media/src/fmp4.rs) (được export công khai qua [lib.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-media/src/lib.rs#L11-L36)), đặt `#![forbid(unsafe_code)]` ở đầu file.

### 3.1 Cấu trúc box & codec hỗ trợ

- **Init segment (`parse_init_segment`):**
  - `ftyp`: `major_brand`, `minor_version`, `compatible_brands` (giới hạn `max_compatible_brands = 64`).
  - `moov`: `mvhd` (v0/v1), `trak`, `tkhd` (v0/v1: `track_id`, `width`/`height` 16.16 fixed-point), `mdia/mdhd` (v0/v1: `timescale`, `duration`), `hdlr` (`vide`/`soun`/`Other`), `minf/stbl/stsd` (trích FourCC codec `avc1`, `avc3`, `hev1`, `hvc1`, `mp4a`, `opus`, `vp09`, `av01`, kèm `width`/`height` video hoặc `channels`/`sample_rate` audio).
- **Media segment (`parse_media_segment`):**
  - `moof`: `mfhd` (`sequence_number`), `traf`, `tfhd` (đầy đủ flag `base_data_offset`, `sample_description_index`, `default_sample_duration`, `default_sample_size`, `default_sample_flags`, `default_base_is_moof`), `tfdt` (**v0 32-bit** và **v1 64-bit**), `trun` (v0/v1, `sample_count`, `data_offset`, `first_sample_flags`, từng sample với `duration`/`size`/`flags`/`composition_time_offset`).
  - `mdat`: lưu ranh giới byte (`box_offset`, `payload_offset`, `payload_len`), không copy payload thừa khi parse header.
- **Buffer segment giới hạn (`Fmp4SegmentBuffer`):**
  - `append_init(&[u8])`, `append_segment(&[u8])` (từ chối nếu chưa có init), `track_summary()`, `has_init()`, `init_bytes()`, `buffered_ranges()` (tính từ `tfdt` + `trun`/`tfhd` durations chia `timescale` và gộp các dải liên tiếp), `buffered_bytes()`, `queued_segment_count()`, `next_ready_bytes()`, `peek_ready_bytes()`, `reset()` (giữ init, xả media segments & ranges), `clear()` (xả sạch về 0 byte).

### 3.2 Hardening bảo mật & chống DoS

- Giới hạn mặc định `Fmp4Limits::from_media_limits(&MediaLimits::default())`: `max_box_depth = 16`, `max_boxes_per_segment = 4096`, `max_segment_bytes = 16 MiB`, `max_buffer_bytes = 64 MiB`, `max_tracks = 16`, `max_samples_per_trun = 65_536`, `max_queued_segments = 1024`, `max_compatible_brands = 64`, `max_video_width = 4096`, `max_video_height = 2160`.
- Hỗ trợ header chuẩn 32-bit, extended 64-bit (`size == 1`, từ chối `largesize < 16`), open-ended (`size == 0`); từ chối `size < 8` (trừ 0/1) và `box_end > container.len()`. Đảm bảo `total_size >= header_size >= 8` nên vòng lặp luôn tiến tới, **không thể lặp vô hạn**.
- Kiểm tra `sample_count * per_sample_bytes + off <= body.len()` trước khi `Vec::with_capacity` nhằm triệt tiêu bom cấp phát bộ nhớ (OOM bomb).
- Mọi phép cộng/nhân dùng `checked_add`/`checked_mul`; đọc slice qua `.get(...)`; **0 `.unwrap()`** trong code parser.

---

## 4. Kết quả kiểm thử đơn vị (verbatim)

Nguồn: [test_helix_media.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/test_helix_media.txt) (`cargo test --manifest-path crates/helix-media/Cargo.toml --lib`, `CARGO_BUILD_JOBS=2`, `BypassSandbox: true` cho Windows Named Pipe):

- **`test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.09s`**
- **0 warnings** trong `src/fmp4.rs`, `src/broker.rs`, `src/wasapi.rs`, `src/lib.rs` (chỉ còn 3 cảnh báo tồn đọng từ trước ở `src/wmf/wgl_interop.rs`).
- 8 unit test mới đều PASS:
  - `fmp4::tests::parses_valid_init_segment_with_video_and_audio_codecs`
  - `fmp4::tests::parses_media_segment_tfdt_v0_and_v1_and_trun_entries`
  - `fmp4::tests::segment_buffer_tracks_ranges_respects_budget_and_resets`
  - `fmp4::tests::rejects_oversized_deeply_nested_truncated_and_infinite_loop_boxes`
  - `fmp4::tests::deterministic_malformed_fuzz_500_inputs_never_panics` (500 đầu vào hỏng có chủ đích, 0 panic)
  - `wasapi::tests::effective_audio_gain_respects_mute_and_clamps_volume`
  - `broker::tests::mute_registry_tracks_per_pid_global_and_cleanup`
  - `broker::tests::broker_pid_mute_idle_does_not_spawn_and_propagates_init_mute_over_pipe` (kiểm chứng `MediaCommand::SetMute { player_id: 11, muted: true }` phát thật qua `DualPipe` loopback)

---

## 5. Lộ trình MSE / EME (`BLOCKED_BY_UPSTREAM`)

| Thành phần | Trạng thái trong `servo = "0.9.0"` | Hướng xử lý dài hạn |
| --- | --- | --- |
| `window.MediaSource` / `SourceBuffer` | `BLOCKED_BY_UPSTREAM` — không tồn tại WebIDL trong `servo-script-bindings-0.9.0/webidls/`; chỉ có TODO ở `htmlmediaelement.rs:1869`. | Đã xây nền tảng parser & buffer an toàn (`fmp4.rs`) không `unsafe`. Giai đoạn tiếp theo cần triển khai WebIDL + DOM state machine thật nối `Fmp4SegmentBuffer` -> `IMFByteStream` / WMF decoder (tuyệt đối **không** shim giả). |
| YouTube / Netflix DRM (EME) | `BLOCKED_BY_UPSTREAM` — chưa có `navigator.requestMediaKeySystemAccess` / CDM. | Giữ trạng thái trung thực `BLOCKED_BY_UPSTREAM` (DRM thương mại cần CDM được cấp phép riêng). |
| WebM / VP9 / AV1 streaming | `helix-media` ưu tiên WMF/DXVA H.264/AAC có sẵn trên Windows. | Chỉ mở rộng khi cần và có decoder hệ thống an toàn, giữ chính sách 0 FFmpeg / 0 GStreamer. |
| WebAudio mute per-tab | `DummyBackend` trong `servo 0.9.0`. | Kết nối lại sau khi upstream Servo thay thế backend WebAudio trên Windows. |

---

## 6. Benchmark thực tế GTX 1650 (1080p)

Nguồn số liệu gốc (verbatim): [media_1080p60.txt](file:///C:/GiaThuanFile/Helix/helix/docs/phase-16.4/data/media_1080p60.txt).  
> **Ghi chú trung thực:** Không có file MP4 1080p60 sẵn trên máy, nên `media_benchmark.exe` đã sử dụng fixture tổng hợp **1080p@30fps H.264+AAC** (`generate_test_mp4`). Không tự bịa số 60fps; thông lượng thực đo trên đường GPU zero-copy vượt xa ngưỡng 60 fps.

### 6.1 So sánh 5 pipeline D3D11/DXVA trên GTX 1650 (`--d3d11-bench`, `luid=0xfb19`, 3935 MB VRAM)

| Độ phân giải | Pipeline | Frames | Med ms | P95 ms | FPS | Copy BW MiB/s | GPU Ded MB | GPU Shr MB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1080p | A: BGRA8 CPU (HW) | 30 | 47.64 | 68.35 | 20.1 | 237.3 | 147.81 | 81.46 |
| 1080p | E: Software CPU | 30 | 58.61 | 129.15 | 14.9 | 237.3 | 75.03 | 27.20 |
| 1080p | **B: NV12 Shared (`vram=30/30`)** | 30 | **1.75** | **5.71** | **281.2** | 89.0 | 143.12 | 60.57 |
| 1080p | **C: NV12+GPU VP (shared)** | 30 | **3.52** | **11.07** | **154.6** | **0.0** | 187.10 | 69.76 |
| 1080p | D: BGRA8 Shared sync | 30 | 0.41 | 6.90 | 957.8 | 237.3 | 167.84 | 42.20 |

- Đường GPU zero-copy (`C: NV12+GPU VP`) đạt **154.6 FPS**, **0.0 MiB/s CPU copy**, P95 **11.07 ms** (thấp hơn rất nhiều ngân sách 16.67 ms của 60 fps).
- Đường `B: NV12 Shared` đạt **281.2 FPS**, **30/30 frame ở VRAM**, P95 **5.71 ms**.

### 6.2 Soak cô lập ngoài tiến trình (`--seek-loop-secs 15 --soak-res 1080p`, PID `6684`)

- `decoded=360`, `dropped=198`, `underruns=0`, `loops=5`, `hw_decode=true`, `errors=0`.
- `p95_drift_ms=86.4`, `max_drift_ms=102.4`, `peak_priv_mb=231.99`, `peak_ws_mb=131.96`, `peak_gpu_ded_mb=103.32`, `peak_gpu_shr_mb=0.00`, `peak_threads=25`, `peak_handles=777`.
- `SOAK_CLEAN_SHUTDOWN running=false`.

> **Phát hiện quan trọng cho Phase 16.5:** Trong [media_benchmark.rs](file:///C:/GiaThuanFile/Helix/helix/crates/helix-servo-shell/src/bin/media_benchmark.rs#L435-L458), hàm `run_seek_loop_soak` **chưa gọi `broker.configure_gpu_target(...)`**, nên soak đi qua đường **CPU readback `BGRA8` (Pipeline A ~20.1 FPS)** thay vì zero-copy GPU (`NV12 Shared`). Đó là nguyên nhân trực tiếp khiến `dropped=198/360` và `p95_drift_ms=86.4 ms` trên 1080p@30fps (chưa đạt mục tiêu `< 0.5% drop` / `< 30 ms p95 drift` trên harness soak mặc định). Đề xuất Phase 16.5: gọi `broker.configure_gpu_target(luid, true)` trong soak harness và thêm tùy chọn `--fps 60` để đo trực tiếp `cpu_readback_frames=0` + A/V drift ở 1080p60.
