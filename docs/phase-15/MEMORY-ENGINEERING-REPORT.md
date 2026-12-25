# Báo cáo Kỹ thuật Tối ưu Bộ nhớ (`MEMORY-ENGINEERING-REPORT`) — Helix Browser Phase 15

**Phạm vi:** Work Package A (`memory-eng`) — kiểm toán `engine.rs::build_servo_preferences`, đối chiếu trực tiếp mã nguồn **Servo `0.9.0`** trong Cargo registry (`servo-config-0.9.0`, `servo-script-0.9.0`, `servo-paint-0.9.0`, `servo-0.9.0`), và đề xuất tối ưu dựa trên bằng chứng thật.  
**Nguyên tắc:** Không bịa tên preference, không tắt SpiderMonkey JIT, không nới lỏng sandbox, và tách rõ `IMPLEMENTED / PROPOSED / TESTED / NOT_TESTED / BLOCKED_BY_UPSTREAM`.

---

## 1. Bảng trạng thái công việc

| Hạng mục | Trạng thái | Tệp liên quan |
|---|---|---|
| Kiểm toán `build_servo_preferences` so với `servo-config-0.9.0/prefs.rs` | **COMPLETED (Read-Only Audit)** | `crates/helix-servo-shell/src/engine.rs:545-581` |
| Kiểm toán consumer của `js_mem_gc_*` và `WebRenderOptions` | **COMPLETED (Read-Only Audit)** | `servo-script-0.9.0/runtime/script_runtime.rs:789-856`, `servo-paint-0.9.0/painter.rs:215-266` |
| Kiểm toán API `Servo::create_memory_report` & `NetworkManager::clear_cache` | **COMPLETED (Read-Only Audit)** | `servo-0.9.0/servo.rs:1193`, `servo-0.9.0/network_manager.rs:82` |
| Đề xuất patch preference tối ưu an toàn cho `engine.rs` | **PROPOSED** | Gửi Coordinator áp dụng tập trung (ngoài quyền ghi của `memory-eng`) |
| Nâng cấp công cụ đo & báo cáo phân bổ (`memory_profiler.rs`, `memory_benchmark.rs`) | **IMPLEMENTED** | Đã ghi nhận tại `MEMORY-ATTRIBUTION-REPORT.md` |
| Đo kiểm A/B trước–sau khi áp dụng preference mới | **NOT_TESTED** | Chờ Coordinator tích hợp và `qa-release` chạy benchmark Release |

---

## 2. Hiện trạng `build_servo_preferences` vs mặc định thực của Servo `0.9.0`

Nguồn đối chiếu: `servo-config-0.9.0/prefs.rs` (dòng 447–645) và `crates/helix-servo-shell/src/engine.rs` (dòng 545–581).

### 2.1. Các preference bộ nhớ & thread pool đang được Helix ghi đè

| Tên field chính xác trong `servo::Preferences` | Mặc định Servo `0.9.0` | Giá trị Helix hiện tại | Ghi chú tiêu thụ trong Servo `0.9.0` |
|---|---:|---:|---|
| `layout_threads` | `3` | **`2`** | Giảm 1 worker layout mỗi content process / tab |
| `thread_pool_workers_max` | `4` | **`2`** | Giới hạn thread pool chính (tiết kiệm stack + allocator arena) |
| `thread_pool_async_runtime_workers_max` | `6` | **`3`** | Giới hạn worker async networking |
| `thread_pool_webrender_workers_max` | `4` | **`2`** | Truyền trực tiếp vào `rayon::ThreadPoolBuilder::num_threads` tại `servo-paint-0.9.0/painter.rs:218` |
| `thread_pool_canvas_workers` | `3` | **`1`** | Worker rasterize `vello_cpu` (tránh tạo pool 3 luồng trên máy 8 GB) |
| `js_mem_gc_empty_chunk_count_min` | `1` | **`0`** | `JSGC_MIN_EMPTY_CHUNK_COUNT` (`script_runtime.rs:845`): cho phép trả hết chunk trống về OS |
| `js_mem_gc_malloc_threshold_base_mb` | `38` | **`16`** | `JSGC_MALLOC_THRESHOLD_BASE` (`script_runtime.rs:848`) |
| `js_mem_gc_high_frequency_low_limit_mb` | `100` | **`32`** | `JSGC_SMALL_HEAP_SIZE_MAX` (`script_runtime.rs:840`) |
| `js_mem_gc_high_frequency_high_limit_mb` | `500` | **`128`** | `JSGC_LARGE_HEAP_SIZE_MIN` (`script_runtime.rs:843`) |
| `js_mem_gc_high_frequency_heap_growth_max` | `300` | **`150`** | `JSGC_HIGH_FREQUENCY_SMALL_HEAP_GROWTH` (`script_runtime.rs:836`) |
| `js_mem_gc_low_frequency_heap_growth` | `150` | **`125`** | `JSGC_LOW_FREQUENCY_HEAP_GROWTH` (`script_runtime.rs:822`) |
| `js_mem_gc_urgent_threshold_mb` | `16` | **`8`** | `JSGC_URGENT_THRESHOLD_MB` (`script_runtime.rs:851`) |
| `js_mem_gc_incremental_enabled` | `false` | **`true`** *(Cảnh báo! Xem §3.1)* | `JSGC_INCREMENTAL_GC_ENABLED` (`script_runtime.rs:800`) |
| `js_mem_gc_per_zone_enabled` | `false` | **`true`** | `JSGC_PER_ZONE_GC_ENABLED` (`script_runtime.rs:806`) |
| `js_mem_gc_compacting_enabled` | `false` | **`false`** (mặc định) | Giữ `false` theo **Servo upstream #47577** (lỗi tương thích layout) |
| `network_http_cache_size` | `5000` | **`500`** | Trọng số HTTP memory cache (không phải số URL); giảm 10× |
| `session_history_max_length` | `20` | **`10`** | Giới hạn bfcache / session history mỗi `WebView` |
| `dom_webxr_*` (4 cờ) | `true` (3 cờ) | **`false`** | Đã tắt WebXR (`enabled`, `glwindow`, `hands`, `openxr`) |

### 2.2. Các giới hạn thực tế trong Servo `0.9.0` (không có preference tương ứng!)

Qua kiểm tra trực tiếp `servo-paint-0.9.0/painter.rs:235-266` và `servo-config-0.9.0/prefs.rs`:
- **WebRender `TextureCacheConfig` / `clear_caches` / GPU cache limits:** **KHÔNG** được Servo `0.9.0` phơi qua `servo::Preferences` (`painter.rs` dùng `..Default::default()` cho `webrender::WebRenderOptions`). Muốn chỉnh kích thước texture cache hoặc thêm hook `clear_caches_for_memory_pressure`, cần patch `servo-paint` (trạng thái: `BLOCKED_BY_UPSTREAM` nếu chỉ dùng public prefs).
- **SpiderMonkey Nursery min/max size:** Không có field nursery trong `servo::Preferences` của Servo `0.9.0`. Chỉ có các field `js_mem_gc_*` và `js_mem_max` liệt kê ở trên.
- **Tắt JIT (`js_disable_jit`, `js_baseline_jit_enabled`, `js_ion_enabled`):** **Không khuyến nghị** theo yêu cầu giữ hiệu năng JS web thực tế.

---

## 3. Phát hiện quan trọng & Rủi ro từ mã nguồn Servo `0.9.0`

### 3.1. Cảnh báo nghiêm trọng về `js_mem_gc_incremental_enabled: true`
Tại `servo-config-0.9.0/prefs.rs:301-304` và `servo-script-0.9.0/runtime/script_runtime.rs:797-802`, chính Servo `0.9.0` ghi rõ:
> *"Whether or not incremental garbage collection is turned on. This is currently turned off by default as pre-barriers are not implemented yet. If turned on, it will likely lead to memory corruption. See <https://github.com/servo/servo/issues/7621>."*

Helix đang bật `js_mem_gc_incremental_enabled: true` kế thừa từ Phase 13.3 Opt-B. Trong Phase 15 **không được tự ý tắt mà không đo**, nhưng **bắt buộc đánh dấu là rủi ro ổn định bộ nhớ cao** để Coordinator kiểm chứng bằng bài soak JS nặng (`G_js_heavy_local` + `L_open_close_100_tabs`) và cân nhắc đưa về `false` nếu phát sinh crash GC.

### 3.2. `js_mem_max` mặc định `-1` → `u32::MAX` (không giới hạn)
Tại `script_runtime.rs:791-795`:
```rust
JS_SetGCParameter(
    cx,
    JSGCParamKey::JSGC_MAX_BYTES,
    in_range(pref!(js_mem_max), 1, 0x100)
        .map(|val| (val * 1024 * 1024) as u32)
        .unwrap_or(u32::MAX),
);
```
Nếu set `js_mem_max` trong khoảng `1..=256` (MiB), mỗi SpiderMonkey runtime bị trần cứng tối đa **256 MiB**. Giá trị này không nên đặt quá thấp vì sẽ làm OOM các trang web JS nặng (như Discord/Figma/Maps), nhưng `js_mem_max: 256` có thể là phương án chặn rò rỉ runaway đáng cân nhắc thử nghiệm A/B (với `Job Object` đã chặn cứng tổng commit tiến trình con ở `512 MiB`).

### 3.3. `Servo::create_memory_report` đã có sẵn nhưng chưa được nối
Tại `servo-0.9.0/servo.rs:1193`:
```rust
pub fn create_memory_report(&self, snd: GenericCallback<MemoryReportResult>)
```
Hàm này trả về `Vec<MemoryReport>` theo từng `pid` gồm các `Report { path, kind, size }` (`ExplicitJemallocHeapSize`, `ExplicitSystemHeapSize`, `ExplicitNonHeapSize`, ...). Đây là chìa khóa để bóc tách **222.7 MB bên trong Browser Process** (WebRender vs Font vs Network vs SpiderMonkey vs Driver) mà không cần `unsafe`!

---

## 4. Đề xuất tối ưu cụ thể cho `engine.rs` (`PROPOSED` — gửi `@coordinator`)

Tất cả tên field bên dưới đã xác minh tồn tại nguyên văn trong `servo-config-0.9.0/prefs.rs`:

| # | Đề xuất (chỉ dùng field thật của Servo `0.9.0`) | Mặc định Servo | Hiện tại Helix | Đề xuất Phase 15 | Lợi ích kỳ vọng | Đánh đổi / Rủi ro |
|---|---|---|---|---|---|---|
| **P1** | `js_mem_gc_high_frequency_heap_growth_min` | `150` | `150` *(ngầm)* | **`125`** | Khi heap lớn (`>32 MB`), GC kích hoạt sớm hơn, giảm đỉnh RAM trên các tab JS nặng | Tăng nhẹ CPU khi cấp phát JS liên tục (`+1–3%` CPU peak) |
| **P2** | `js_mem_gc_high_frequency_time_limit_ms` | `1000` | `1000` *(ngầm)* | **`500`** | Thoát chế độ GC tần suất cao nhanh hơn nhưng vẫn giữ ngưỡng tăng trưởng thấp hơn | Cần đo A/B trên `G_js_heavy_local` để tránh GC thrashing |
| **P3** | `js_mem_gc_incremental_slice_ms` | `10` | `10` *(ngầm)* | **`8`** *(chỉ khi giữ incremental=true)* | Slice GC ngắn hơn giúp khung hình video/UI ổn định hơn | Giảm tốc độ thu hồi trên tab JS nặng; **xem cảnh báo P4** |
| **P4** | `js_mem_gc_incremental_enabled` | `false` | `true` | **Kiểm chứng A/B → cân nhắc `false`** | Loại bỏ nguy cơ memory corruption theo Servo **#7621** (`script_runtime.rs:797`) | Có thể gây pause GC dài hơn trên JS nặng |
| **P5** | `dom_gamepad_enabled` | `true` | `true` *(ngầm)* | **`false`** *(nếu chưa dùng Gamepad)* | Bỏ khởi tạo subsystem gamepad không dùng tới trong máy bàn/laptop văn phòng | Tắt Web Gamepad API |
| **P6** | `thread_pool_canvas_workers` | `3` | `1` | **Giữ `1`** (hoặc thử `0` cho tab nền) | `prefs.rs:422` ghi rõ: đặt `0` dùng `vello_cpu` đơn luồng, **không tạo threadpool** | Giảm tốc độ rasterize `<canvas>` 2D lớn nếu đặt `0` |
| **P7** | `image_key_batch_size` | `10` | `10` *(ngầm)* | **Giữ `10`** | Không đáng giảm thêm; tác động RAM rất nhỏ | Không cần đổi |
| **P8** | `perf_thread_boost_enabled` | `true` | `true` *(ngầm)* | **Giữ `true`** | Ưu tiên luồng render/WR; không tốn RAM đáng kể | Cần theo dõi trên CPU 12 luồng lai (P/E core) |
| **P9** | Nối `Servo::create_memory_report(...)` trong `engine.rs` | Chưa gọi | Chưa gọi | **Thêm hàm thu thập theo lệnh / CLI** | Tách rõ 222.7 MB của Browser Process thành WebRender/DOM/JS/Font/Network | Chỉ phát sinh overhead khi chủ động gọi |
| **P10** | Gọi `servo.network_manager().clear_cache()` khi idle tab/window > TTL (hiện chỉ gọi khi `self.webviews.is_empty()` tại `engine.rs:951`) | — | Chỉ khi 0 webviews | **Giữ nguyên hoặc mở rộng theo ngưỡng bộ nhớ** | Giảm RAM khi giữ nhiều tab tĩnh lâu dài mà không cần đóng hết tab | Tải lại tài nguyên từ mạng khi quay lại tab cũ |

> **Không đề xuất** thay đổi `js_disable_jit`, `js_baseline_jit_enabled`, `js_ion_enabled` (bảo toàn hiệu năng JS) hay `js_mem_gc_compacting_enabled` (giữ `false` theo Servo **#47577**).

### Đề xuất tối ưu Media Utility Process (hướng kiến trúc dài hạn — `PROPOSED`)
- Baseline Phase 14.3 cho thấy riêng `Media Utility Process` chiếm `95.5 MB` (480p) đến `138.0 MB` (1080p) vì mang runtime WMF + D3D11 + WASAPI độc lập để giữ cách ly `AppContainer`.
- Trong ngắn hạn: giữ nguyên cơ chế **lazy spawn** (`MediaBroker` chỉ spawn khi có `<video>`/`<audio>` → `0 MB` overhead ở mọi kịch bản không có media) và **idle TTL shutdown** (Phase 14.3).
- Trung hạn: tái sử dụng pool slot NV12/BGRA chặt chẽ hơn ở `1080p` (`Media Utility` nhảy `+42.5 MB` từ 480p → 1080p trong khi VRAM dedicated là `64.54 MB` ở 1080p).

---

## 5. Ma trận đo kiểm A/B đề xuất cho Wave 2 (`NOT_TESTED`)

Khi Coordinator quyết định áp dụng **P1–P4** vào `engine.rs`, chạy lệnh sau bằng bản Release (`target/release/helix-servo.exe`):

```powershell
.\crates\helix-servo-shell\target\release\memory_benchmark.exe `
  --exe .\crates\helix-servo-shell\target\release\helix-servo.exe `
  --out-prefix docs\phase-15\data\mem_ab_p15 `
  --tag p15_prefs `
  --video-mp4 <sample_480p.mp4>
```

Tiêu chí chấp nhận tối ưu (Acceptance Criteria):
1. Không tăng crash/regression trên `G_js_heavy_local` và `L_open_close_100_tabs`.
2. Private Bytes của `10_tabs_idle` không tăng (mục tiêu `<= 360.52 MB`).
3. `K_close_all_recovery` có `after_close_delta_bytes <= 0` sau 15 giây chờ hồi phục.
4. `I_video_playback_local` và `J_10_tabs_plus_video_local` vẫn giữ `cpu_fallback_frames=0` trên đường GPU native.

---

## 6. Trung thực về phạm vi chưa hoàn thành

- Chưa có số liệu đo A/B sau khi chỉnh `engine.rs` (vì `memory-eng` không được sửa `engine.rs` và không chạy song song build Cargo trên máy 8 GB RAM).
- Chưa xác minh bộ test mới `phase15_memory_attribution.rs` bằng `cargo test` tại bước này; Coordinator sẽ chạy kiểm tra tuần tự sau Wave 1.
- Không có quyền chỉnh `servo-paint` upstream để phơi `WebRenderOptions::texture_cache_config` trong Phase 15.
