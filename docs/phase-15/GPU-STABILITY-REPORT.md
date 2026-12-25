# Báo cáo Ổn định GPU (`GPU-STABILITY-REPORT`) — Helix Phase 15

**Nhánh:** `feature/phase-15-browser-productization`  
**Phạm vi:** Work Package C (`media-gpu`) — Kiểm toán `crates/helix-servo-shell/src/gpu_media.rs` (`try_recv_timeout`) và `crates/helix-media/src/wmf/wgl_interop.rs` (`WGL_NV_DX_interop`, vòng đời handle/texture, xử lý lỗi & fallback).  
**Ghi chú kiểm chứng:** Theo quy định serialize MSVC trên máy `8 GB RAM`, Worker C **chưa chạy `cargo build`/`cargo test`**; mã nguồn đã được rà soát tĩnh thủ công (`#![forbid(unsafe_code)]`, `0` `transmute`, `0` runtime `.unwrap()`).

---

## 1. Phân loại trạng thái trung thực

| Hạng mục | Trạng thái | Ghi chú |
|---|---|---|
| Siết `GLPLAYER_LOCK_TIMEOUT` & `KEYED_MUTEX_TIMEOUT_MS` từ `50 ms` → `16 ms` (`gpu_media.rs`) | **IMPLEMENTED** | Chờ Coordinator build & kiểm thử GUI live |
| Xả reply cũ (`self.lock_rx.try_recv()`) tránh lẫn `gpu_token` giữa nhiều player (`gpu_media.rs`) | **IMPLEMENTED** | Vá race tiềm ẩn khi timeout |
| Chặn panic `gen_textures(1)[0]` khi GL trả vec rỗng (`gpu_media.rs`) | **IMPLEMENTED** | Thay bằng `.into_iter().next()` |
| Sửa bug xóa `last_converted` khi tái tạo `local_bgra` lúc resize/rebind (`wgl_interop.rs`) | **IMPLEMENTED** | Ngăn chớp frame đen/chưa khởi tạo khi repaint cùng `frame_sig` |
| Giữ `#![forbid(unsafe_code)]` ở `gpu_media.rs`, `0` `transmute`, `0` runtime `.unwrap()` | **IMPLEMENTED** | Xác minh tĩnh bằng đọc mã |
| Mô phỏng TDR `DXGI_ERROR_DEVICE_REMOVED` thực ở kernel/driver | **NOT_TESTED** | Chỉ đã kiểm chứng đường code `check_device_removed()` & `recreate_if_removed()` ở Phase 14.3 |
| Soak GPU GUI liên tục 30 phút wall-clock | **NOT_TESTED** | Đã có số liệu `5 s` GUI & `300 s` soak Media Utility ở Phase 14.3 |

---

## 2. Đánh giá `try_recv_timeout(50 ms)` & 3 lỗi thực tế đã vá trong `gpu_media.rs`

### 2.1. Vấn đề chặn UI/WebRender thread (`50 ms + 50 ms = 100 ms`)
- `HelixMediaExternalImages::lock()` chạy trực tiếp trên **luồng UI / WebRender**.
- Trước Phase 15:
  - `GLPLAYER_LOCK_TIMEOUT = 50 ms` (chờ `GLPlayerMsg::Lock` từ renderer)
  - `KEYED_MUTEX_TIMEOUT_MS = 50 ms` (chờ `IDXGIKeyedMutex::AcquireSync(1, ...)`)
- Ở tần số quét `60 Hz` (`16.67 ms/frame`), trường hợp xấu nhất khi cả hai chờ hết timeout có thể **đóng băng cửa sổ browser tới `100 ms` cho mỗi phần tử `<video>`** (`6` frame display liên tiếp bị rớt, ảnh hưởng cả cuộn trang, chrome hover và tab khác).
- Trong thực tế (bằng chứng Phase 14.3 `GPU-SYNCHRONIZATION-REPORT.md`):
  - `1.000` lượt handoff `AcquireSync`/`ReleaseSync` chỉ mất `81.3 ms` (**`~0.081 ms`/lượt**).
  - `GLPlayerMsg::Lock` chỉ là truy vấn token/kích thước đã cache.
- **Thay đổi:** Siết cả `GLPLAYER_LOCK_TIMEOUT` và `KEYED_MUTEX_TIMEOUT_MS` từ `50 ms` xuống **`16 ms`** (1 ngân sách frame `60 Hz`, vẫn lớn hơn `~200×` so với độ trễ handoff đo được!). Khi timeout, fallback vẫn trung thực 100% (`release_after_present(..., false)`, tăng `cpu_fallback_frames`, log stderr lần đầu, trả `NativeTexture(0)`).

### 2.2. Race cross-player khi `GLPlayerMsg::Lock` timeout
- Trước Phase 15, `query_renderer_token()` dùng chung một cặp `(self.lock_tx, self.lock_rx)` cho mọi `glplayer_id`.
- Nếu frame `N` của player A bị timeout, nhưng `glplayer_thread` vẫn kịp gửi phản hồi muộn vào `lock_tx`, thì ở frame `N+1` của player B, `try_recv_timeout()` sẽ đọc nhầm phản hồi của A gán cho B!
- **Thay đổi:** Xả sạch phản hồi trễ tồn đọng bằng `while self.lock_rx.try_recv().is_ok() {}` ngay trước khi gửi `GLPlayerMsg::Lock(glplayer_id, self.lock_tx.clone())`.

### 2.3. Rủi ro panic ở `self.gl.gen_textures(1)[0]`
- Trước Phase 15, nếu context GL bị lỗi và `gen_textures(1)` trả về `Vec` rỗng, chỉ mục `[0]` sẽ panic trên luồng UI.
- **Thay đổi:** Dùng `let Some(tex) = self.gl.gen_textures(1).into_iter().next() else { return 0; };` và kiểm tra `tex == 0` trước khi tạo slot trong `self.players`.

---

## 3. Kiểm toán `crates/helix-media/src/wmf/wgl_interop.rs`

### 3.1. Bất biến an toàn & dọn dẹp tài nguyên đã xác minh
- **Không `std::mem::transmute`:** Toàn bộ hàm `WGL_NV_DX_interop` đi qua C shim `wgl_dx_interop_shim.c`.
- **Ownership COM & thứ tự giải phóng:**
  - `WglInteropTexture` giữ `_d3d_texture: ID3D11Texture2D` (strong COM ref) đảm bảo D3D11 texture luôn sống lâu hơn `interop_obj`.
  - `WglInteropTexture::unregister()` luôn gọi `self.unlock()` trước `helix_wgl_dx_unregister_object()`, rồi đặt `interop_obj = 0` để tránh double-unregister.
  - `WglD3d11VideoPresenter::release()` và `Drop` đều giải phóng `wgl_tex` trước khi thả `local_bgra`, `converter`, và `imported_cache`.
- **Không nuốt lỗi `HRESULT` / không kẹt `IDXGIKeyedMutex`:**
  - `imp.acquire_sync(1, timeout_ms)?` trả `Err` ngay khi `WAIT_TIMEOUT`/`WAIT_ABANDONED`.
  - `let rel_res = imp.release_sync(0);` luôn chạy dù `conv.convert_into(...)` trả lỗi (`conv_res?; rel_res?;`).
- **Bộ đệm giới hạn bộ nhớ:** `imported_cache` giới hạn tối đa `4` slot mỗi presenter để không rò VRAM qua nhiều thế hệ seek.
- **Chặn sai GPU adapter:** kiểm tra `frame.metadata.adapter_luid == self.d3d.adapter_luid()` trước khi `OpenSharedResource1`.

### 3.2. Lỗi thực tế phát hiện & đã sửa: stale `last_converted` khi resize / rebind
- Trong `WglD3d11VideoPresenter::update_and_lock()` (`wgl_interop.rs:369-378`), khi `self.current_key != target_key || self.wgl_tex.is_none()` (khi đổi kích thước hoặc gán `gl_texture_id` mới), presenter hủy `wgl_tex` cũ và cấp phát một `local_bgra` mới hoàn toàn trống.
- Trước Phase 15, **`self.last_converted` không được reset**, nên nếu WebRender repaint đúng cùng `frame_sig = (player_id, slot_index, generation, pts_ms)`, nhánh tối ưu bỏ qua `VideoProcessorBlt` và khóa thẳng texture mới chưa có pixel!
- **Thay đổi:** Thêm `self.last_converted = None;` ngay trong nhánh tái tạo `local_bgra`/`wgl_tex`.

### 3.3. Chú thích `// SAFETY:` & kiểm tra runtime
- Toàn bộ các khối `unsafe` trong `wgl_interop.rs` đều có `#[allow(unsafe_code)]` và chú thích `// SAFETY:` đầy đủ (kiểm tra null trước FFI, thread safety với WGL context current, balanced lock/unlock).
- Zero `.unwrap()` / zero `transmute`.

---

## 4. Giới hạn còn tồn tại & bước kiểm chứng tiếp theo
- Cần Coordinator chạy:
  1. `cargo clippy --no-deps --all-targets --features servo-engine -- -D warnings`
  2. `cargo test --features servo-engine --test media_gpu_sync_and_recovery_p14_3`
  3. `cargo test --features servo-engine --test phase15_media_stability`
  4. Chạy lại trình diễn GUI live (`480p`, `720p`, `1080p`) để xác nhận timeout `16 ms` không tạo fallback giả trên máy `8 GB RAM` dưới tải cao (`cpu_fallback_frames == 0`, `cpu_readback_frames == 0`).
- **TDR thực tế ở kernel** (`DXGI_ERROR_DEVICE_REMOVED`) và **soak GUI 30 phút** vẫn là **`NOT_TESTED`**.
- **Lưu ý tiềm ẩn:** Trong `gpu_media.rs`, khi `GLPlayerMsg::Lock` bị timeout ở `16 ms`, phản hồi trễ có thể tới sau; đã được chặn lỗi gán chéo bằng drain `try_recv()`. Nếu trên máy yếu hơn xảy ra timeout thường xuyên khi tải nặng, có thể cân nhắc chuyển sang bộ đệm `HashMap` theo `glplayer_id` hoặc nâng ngưỡng thích ứng thay vì `16 ms` cố định.
