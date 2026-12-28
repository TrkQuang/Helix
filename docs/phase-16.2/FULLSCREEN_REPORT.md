# Báo cáo Chế độ Toàn màn hình `F11` (`FULLSCREEN_REPORT`) — Phase 16.2

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Mốc mã nguồn:** `9139e46`
- **Ngày lập:** `2026-12-26`
- **Bằng chứng nguồn:**
  - [window.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/window.rs) (`is_fullscreen`)
  - [interactive_qa.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/interactive_qa.txt) & [interactive_qa.json](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/interactive_qa.json)
  - [fullscreen_f11.png](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/screenshots/interactive/fullscreen_f11.png) (`775,175 B`)

---

## 1. Cải tiến Phase 16.2

Trước Phase 16.2 (`e8b34d0`), nhấn `F11` chỉ chuyển `Fullscreen::Borderless(None)` nhưng **vẫn giữ nguyên thanh tab/địa chỉ** trên đỉnh cửa sổ. Trong Phase 16.2 (`9139e46`):
- Khi bật `is_fullscreen`, chiều cao dải chrome (`chrome_h_px`) được đưa về **`0 px`** và DevTools dùng `0.0` cho offset chrome phía trên (`window.rs:1635-1639`).
- Khi nhấn `F11` lần thứ hai, cửa sổ thoát toàn màn hình và khôi phục nguyên vẹn kích thước, vị trí cửa sổ và thanh chrome.

---

## 2. Kết quả kiểm thử HWND & Xác minh trực quan (`PASS`)

Từ [interactive_qa.json](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/interactive_qa.json) (màn hình `1920×1080` ở `DPR=1.25` → vùng logical `1536×864`):

| Trạng thái | `rect` (logical px) | `innerH` (CSS px) | Chrome strip | `exit_code` | `private_B` |
|---|---|---:|---:|---:|---:|
| Ban đầu (windowed) | `[179, 179, 1200, 760]` | `677` | Hiển thị | `0` | — |
| Sau **`F11` lần 1** (`fullscreen_f11.png`) | **`[0, 0, 1536, 864]`** | **`864`** (`1080 / 1.25`) | **`0 px`** | `0` | `348,925,952` (`frames=54`, `init_ms=475.86`, `elapsed_ms=2550.50`) |
| Sau **`F11` lần 2** (`fullscreen_restored`) | **`[77, 77, 1200, 760]`** (khôi phục đúng `[77, 77, 1200, 760]` ban đầu của phiên đó) | **`677`** | Hiển thị lại | `0` | `368,775,168` (`frames=80`, `init_ms=502.32`, `elapsed_ms=3025.65`) |

- **Xác minh trực quan độ phân giải cao [fullscreen_f11.png](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/screenshots/interactive/fullscreen_f11.png) (`775,175 B`):** Toàn màn hình **THỰC SỰ** (`0 px` dải chrome, `innerH=864` phủ trọn chiều cao `1080 / 1.25`).
- **Lưu ý dữ liệu:** Ca `fullscreen_restored.png` trong `interactive_qa.txt` ghi `SHOT=0B` (`screenshot_exists: false`), nhưng title/rect trước và sau trong JSON xác nhận `F11` lần 2 khôi phục chính xác `innerH=677` và rect `[77, 77, 1200, 760]`.
- **HTML Fullscreen API (`element.requestFullscreen()`):** Chưa kiểm thử tương tác video fullscreen từ trang web trong lượt QA này (`NOT_TESTED`).
