# Báo cáo Công cụ Nhà phát triển Native (`DEVTOOLS_REPORT`) — Phase 16.2

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Mốc mã nguồn:** `9139e46`
- **Ngày lập:** `2026-12-26`
- **Mã nguồn & Bằng chứng:**
  - [devtools.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/chrome/devtools.rs) (`2,426` dòng, `90,112 B`, `#![forbid(unsafe_code)]`)
  - [devtools.js](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/devtools.js) (`271` dòng, `7,868 B`)
  - [Cargo.toml](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/Cargo.toml#L43) (đã bật feature `"devtools"`)
  - [window.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/window.rs#L1626-L1666)
  - [test_results_remaining.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_remaining.txt)
  - [interactive_qa.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/interactive_qa.txt) & [devtools_f12.png](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/screenshots/interactive/devtools_f12.png) (`272,253 B`)

---

## 1. Kiến trúc DevTools hai lớp

1. **Upstream `servo-devtools =0.9.0` (Cargo feature `"devtools"`):**
   - Đã bật trong `crates/helix-servo-shell/Cargo.toml:43`. Toàn bộ phụ thuộc đã nằm trong đồ thị Servo (thêm `jiff`, `servo-devtools`, `servo-devtools-traits`).
   - Bảo mật mặc định: **`devtools_server_enabled = false`** khi khởi động; khi bật chỉ bind loopback **`127.0.0.1`** (tuyệt đối không bind `0.0.0.0`) kèm kiểm soát `request_devtools_connection` / `token`.
2. **Helix Native Docked Drawer (`src/chrome/devtools.rs` + `src/devtools.js`):**
   - Phong cách Helix Purple, kích hoạt bằng phím tắt **`F12`** hoặc **`Ctrl+Shift+I`**.
   - 3 tab: **Console** (log + thực thi JS + lịch sử 100 lệnh), **Elements** (DOM snapshot tối đa `500` node, độ sâu `0..=12`, computed styles, box metrics, inline CSS editor), **Network** (bảng request từ `load_web_resource` kèm trạng thái `ALLOWED` / `BLOCKED` của Helix Shields).
   - Giới hạn bộ nhớ an toàn: `MAX_DEVTOOLS_TABS = 64`, `MAX_DEVTOOLS_CONSOLE_ENTRIES = 500`, `MAX_DEVTOOLS_NETWORK_ENTRIES = 500`, `MAX_DEVTOOLS_DOM_NODES = 500`, `MAX_INPUT_BYTES = 4,096`, `MAX_JSON_BYTES = 128 KiB`, `MAX_JSON_DEPTH = 16`.
   - Hỗ trợ IME tiếng Việt trong ô nhập Console & CSS inline editor (`DevToolsInputState`).
   - Kích thước drawer: mặc định `260.0 CSS px`, tối thiểu `120.0 CSS px`, chừa tối thiểu `80.0 CSS px` cho nội dung trang.

---

## 2. Kết quả kiểm thử & **KHUYẾT TẬT HIỂN THỊ GPU ĐÃ XÁC MINH**

### 2.1. Kiểm thử logic trạng thái (`PASS`)
- `phase16_2_devtools_native`: `devtools_state_isolation_caps_ime_json_and_narrow_layout` — **`ok`** (trong bộ `8/8 PASS` tại [test_results_remaining.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_remaining.txt)).
- Layout reservation thực tế khi nhấn **`F12`** ([interactive_qa.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/interactive_qa.txt) & [interactive_qa.json](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/interactive_qa.json)):
  - `INIT`: `IH=677` (`DPR=1.25`)
  - Sau `F12`: **`IH=417`** — giảm **chính xác `260 CSS px`** (`677 - 260 = 417`), `exit=0`, `frames=81`, `init_ms=471.32`, `elapsed_ms=3382.41`, `private_B=330,018,816`.

### 2.2. Khuyết tật thật trên chế độ GPU (`DEFECT — PARTIAL`)
- **Quan sát trực quan trên [devtools_f12.png](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/screenshots/interactive/devtools_f12.png) (`272,253 B`):**
  - Drawer DevTools **KHÔNG hiển thị** trên màn hình ở chế độ GPU (`gpu-wgl-d3d11`).
  - Nội dung web bị **kéo giãn toàn bộ chiều cao** dù `window.innerHeight` đã co lại còn `417 CSS px`.
- **Nguyên nhân gốc đã xác minh trong mã nguồn ([window.rs:1647-1666](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/window.rs#L1647-L1666)):**
  1. `gpu.present_frame(...)` chỉ nhận `chrome_h_px` (**thiếu `devtools_h_px`**), nên viewport texture web vẫn bị blit trải dài hết phần đáy.
  2. `gpu.present_frame(...)` gọi `self.window_rc.present()` (swap buffer) **TRƯỚC** khi `gpu.blit_chrome_subrect(..., 0, dy, sz.width, devtools_h_px)` vẽ drawer DevTools!
- **Hướng khắc phục bắt buộc (Phase 16.3):** Truyền `devtools_h_px` vào `gpu.present_frame(...)` để giới hạn rect vẽ nội dung web đúng bằng `content_h_px = height - chrome_h_px - devtools_h_px`, và thực hiện `upload_chrome_texture` + `blit_chrome_subrect` cho DevTools **trước** `window_rc.present()`.
- **Benchmark song song Brave (`L:devtools_open`):** **`NOT_TESTED`** trong [bench_a_to_m.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/bench_a_to_m.txt).
