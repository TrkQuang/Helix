# Đánh giá Sẵn sàng Zero-Copy Video Pipeline cho Phase 14.2 (Stage L)

- **Ngày đánh giá:** 2026-12-25
- **Nhánh:** `feature/phase-14.1-media-hardening`
- **Kết luận trung thực:** **Phase 14.1 CHƯA triển khai zero-copy** (tuyệt đối không tuyên bố zero-copy khi vẫn còn sao chép CPU).

---

## 1. Đường dẫn Dữ liệu Video Hiện tại (Phase 14.0–14.1)

```text
WMF IMFSourceReader (DXVA/D3D11 decode trên GPU)
  └─> Chuyển màu / readback sang IMFMediaBuffer (MFVideoFormat_RGB32)   [Bản sao #1: GPU/driver -> System RAM]
        └─> Vec<u8> BGRA8 trong Media Utility Process (pool tái sử dụng) [Bản sao #2: IMFMediaBuffer -> Vec<u8>]
              └─> Named Pipe IPC (\\.\pipe\LOCAL\helix-media-*-evt)     [Bản sao #3: user -> kernel -> user]
                    └─> Browser / AppContainer bridge pipe              [Bản sao #4 khi chạy -M]
                          └─> Servo VideoFrameRenderer / WebRender      [Bản sao #5: upload CPU -> texture GPU]
```

### Chi phí băng thông đo tính lý thuyết (`BGRA8`, 4 byte/pixel, 30 fps)
| Độ phân giải | Kích thước 1 khung | Băng thông mỗi bản sao |
|---|---:|---:|
| `480p` (`854×480`) | `1.56 MiB` | `46.9 MiB/s` |
| `720p` (`1280×720`) | `3.52 MiB` | `105.5 MiB/s` |
| `1080p` (`1920×1080`) | `7.91 MiB` | `237.3 MiB/s` |

*(Ghi chú: riêng `MAX_FRAME_MSG_BYTES` trong protocol cần được kiểm tra cẩn thận cho 1080p — ở `crates/helix-media/src/limits.rs`, giới hạn frame payload cho video được tách riêng theo `max_frame_bytes` để chấp nhận khung 1080p/4K đầy đủ.)*

---

## 2. Tại sao chưa bật Zero-Copy trong Phase 14.1?
1. **Ràng buộc bảo mật sandbox:** Truyền NT handle DXGI (`IDXGIResource1::CreateSharedHandle`) giữa **Low-IL Media Utility** ↔ **Browser Broker** ↔ **Zero-capability `AppContainer` Renderer** đòi hỏi cơ chế kiểm quyền `DuplicateHandle` nghiêm ngặt và không được rò rỉ handle vượt ranh giới sandbox.
2. **Servo 0.9.0 / WebRender boundary:** `servo_media::player::video::VideoFrameData` hiện đang dùng buffer CPU (không nhận trực tiếp `HANDLE` DXGI NT surface trong public API mà không sửa sâu vào `servo-paint` / WebRender external image handler).
3. **Ưu tiên đúng thứ tự ở Phase 14.1:** Ổn định bảo mật Low-IL Restricted Token, IPC hardening, codec validation thực tế, Release benchmark và soak 5 phút trước khi tối ưu đường texture chia sẻ.

---

## 3. Kiến trúc Zero-Copy Đề xuất cho Phase 14.2

```text
Media Utility (Low IL)                    Browser / GPU Compositor            Renderer (AppContainer)
─────────────────────                     ────────────────────────            ───────────────────────
DXVA decode -> ID3D11Texture2D (NV12)
  └─> D3D11_RESOURCE_MISC_SHARED_NTHANDLE
        + KeyedMutex (IDXGIKeyedMutex)
        └─> Gửi metadata + token --------> Broker DuplicateHandle có giới hạn
                                              └─> Nhập texture qua WebRender
                                                  ExternalImageHandler (ANGLE/EGL/D3D11)
                                                                              <── Chỉ nhận frame_id + pts
```

### Yêu cầu bắt buộc trước khi triển khai Phase 14.2
- Thiết kế ring buffer nhỏ (3–4 surface NV12) tái sử dụng trên GPU để tránh tạo/hủy texture liên tục.
- **Không** cấp thêm capability `AppContainer` chỉ để nhận DXGI handle; Broker phải thực hiện `DuplicateHandle` chỉ với quyền `SYNCHRONIZE | GENERIC_READ` tối thiểu.
- Giữ fallback CPU an toàn cho thiết bị GPU không hỗ trợ `SHARED_NTHANDLE` hoặc khi chạy `--headless` không có swapchain phần cứng.
- Bổ sung kiểm thử rò rỉ DXGI handle và VRAM qua 100 chu kỳ phát/đóng tab.
