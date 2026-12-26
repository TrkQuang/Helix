# Ma trận Tương thích Web 12 Trang thực tế (`WEB_COMPATIBILITY_MATRIX`) — Phase 16.2

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Mốc mã nguồn:** `9139e46` (`helix-servo.exe = 123,288,064 B`, `thin-LTO`)
- **Thời điểm chạy:** `2026-12-26T16:57:52Z`
- **Chế độ chạy:** `--headless --private --user-data-dir <temp> --width 1280 --height 800 --timeout-ms 25000 --auto-close-ms 3500`
- **Bảo mật:** Không vượt cổng đăng nhập, CAPTCHA hoặc anti-bot. `COMPAT_BOTTLES_LEAKED_SITES=0` (`bottles/` trước/sau: `7/7`).
- **Tệp nguồn bằng chứng:**
  - [compat_12sites.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/compat_12sites.txt)
  - [compat_12sites.json](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/compat_12sites.json)
  - Thư mục ảnh: `docs/phase-16.2/screenshots/compat/*.png` (`12/12` tệp hợp lệ, `60,985 B – 753,368 B`)

---

## 1. Lưu ý minh bạch về nhãn tự động vs phân loại trực quan

> [!IMPORTANT]
> Trong tệp raw [compat_12sites.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/compat_12sites.txt), **cả 12/12 dòng** đều bị script harness gắn nhãn `class=FAIL reason=incomplete_status_unknown` (`status=unknown`, `scroll=NOT_TESTED`, `console_err=0`, `exit=0`). Nguyên nhân là tham số `--auto-close-ms 3500` đóng tiến trình **trước khi** bộ parse trạng thái của runner khớp dòng log `status=complete`. Vì vậy, bảng dưới đây trình bày **song song** cả nhãn raw log của runner lẫn kết quả phân loại trực quan thực tế từ ảnh chụp màn hình `1280×800` đã kiểm tra độ phân giải cao.

---

## 2. Kết quả chi tiết 12 trang web thực tế

| # | Trang | Nhóm | Raw Runner Log | `exit` | `elapsed_ms` | `png_bytes` | Nguồn ảnh | Phân loại trực quan | Nhận xét trực quan thực tế |
|---:|---|---|---|---:|---:|---:|---|---|---|
| 1 | `google` (`https://www.google.com/`) | search | `FAIL (incomplete_status_unknown)` | `0` | `4086.64` | `77,452` | `servo_take_screenshot` | **`PARTIAL`** | Giao diện tiếng Việt (`Đăng nhập`, `Chế độ AI`, `Việt Nam`, `Quyền riêng tư`) và emoji sắc nét; ảnh logo Google chưa xuất hiện ở mốc `4.0s`. |
| 2 | `youtube` (`https://www.youtube.com/`) | video | `FAIL (incomplete_status_unknown)` | `0` | `5865.07` | `60,985` | `servo_take_screenshot` | **`BLOCKED_BY_UPSTREAM`** | Khung trang chủ (`Search`, `Sign in`, `Try searching to get started`) hiển thị; phát video thích ứng bị chặn do Servo `0.9.0` thiếu `MSE`/`EME`. |
| 3 | `github` (`https://github.com/`) | dev | `FAIL (incomplete_status_unknown)` | `0` | `4249.56` | `130,826` | `servo_take_screenshot` | **`PARTIAL`** | Header và cookie banner hiển thị; vùng hero chính trống (khoảng trống JS/CSS/animation hiện đại — `Animation` skeleton trong Servo `0.9.0`). |
| 4 | `discord` (`https://discord.com/`) | chat | `FAIL (incomplete_status_unknown)` | `0` | `10803.6` | `638,435` | `servo_take_screenshot` | **`PASS`** | Hero, web fonts, hình minh họa 3D và các nút bấm hiển thị đầy đủ, sắc nét. |
| 5 | `reddit` (`https://www.reddit.com/`) | forum | `FAIL (incomplete_status_unknown)` | `0` | `25200.7` | `144,512` | `screenshot_saved` | **`PARTIAL`** | Feed, sidebar và danh sách communities sạch sẽ; khung bài video màu đen (khoảng trống MSE/video). |
| 6 | `wikipedia` (`https://en.wikipedia.org/wiki/Rust_(programming_language)`) | knowledge | `FAIL (incomplete_status_unknown)` | `0` | `24079.24` | `416,157` | `screenshot_saved` | **`PASS`** | Bài viết gần như hoàn hảo, logo Rust, tiêu đề serif, sidebar, bảng Appearance hiển thị đúng (chỉ có vài ô vuông icon tối rất nhỏ). |
| 7 | `bbc` (`https://www.bbc.com/news`) | news | `FAIL (incomplete_status_unknown)` | `0` | `4657.68` | `365,886` | `servo_take_screenshot` | **`PASS`** | Thanh điều hướng, tiêu đề tin, ảnh báo chí gọn gàng; Shields giữ vùng quảng cáo phía trên sạch sẽ. |
| 8 | `microsoft` (`https://www.microsoft.com/`) | enterprise | `FAIL (incomplete_status_unknown)` | `0` | `5673.89` | `467,602` | `servo_take_screenshot` | **`PASS`** | Hero tiếng Việt sắc nét (`Được thiết kế cho cuộc sống hôm nay và mai sau`, `Hỗ trợ`), hình ảnh và nút CTA đầy đủ. |
| 9 | `mdn` (`https://developer.mozilla.org/en-US/`) | documentation | `FAIL (incomplete_status_unknown)` | `0` | `4072.38` | `270,640` | `servo_take_screenshot` | **`PARTIAL`** | Hero tối và nội dung sắc nét; **khuyết tật CSS `mask-image`/SVG:** xuất hiện các ô vuông trắng cạnh mục nav (`HTML`, `CSS`, `JavaScript`, `Search`, `Theme`, `English (US)`). |
| 10 | `amazon` (`https://www.amazon.com/`) | ecommerce | `FAIL (incomplete_status_unknown)` | `0` | `24117.66` | `733,330` | `screenshot_saved` | **`PARTIAL`** | Thẻ sản phẩm, hình ảnh và carousel phong phú; có lỗi nhẹ chồng lấp popover lên các tiêu đề phía trên. |
| 11 | `gmail` (`https://mail.google.com/`) | email | `FAIL (incomplete_status_unknown)` | `0` | `9880.13` | `72,403` | `servo_take_screenshot` | **`BLOCKED_BY_AUTH`** | Trang cổng Sign-in hiển thị sắc nét; hộp thư yêu cầu xác thực. |
| 12 | `facebook` (`https://www.facebook.com/`) | social | `FAIL (incomplete_status_unknown)` | `0` | `4401.81` | `753,368` | `servo_take_screenshot` | **`BLOCKED_BY_AUTH`** | Trang cổng Log-in hiển thị sắc nét; news feed yêu cầu xác thực. |

**Tổng hợp phân loại trực quan (12/12 `exit=0`, `0` crash, `0` leak `bottles/`):**
- **`PASS`:** `4` (`discord`, `wikipedia`, `bbc`, `microsoft`)
- **`PARTIAL`:** `5` (`google`, `github`, `reddit`, `mdn`, `amazon`)
- **`BLOCKED_BY_UPSTREAM`:** `1` (`youtube`)
- **`BLOCKED_BY_AUTH`:** `2` (`gmail`, `facebook`)
- **Scroll check tự động:** `NOT_TESTED` trên toàn bộ 12 site trong runner headless này.

---

## 3. Tương thích API Web nền tảng & Servo `0.9.0`

- **Mở khóa mới trong Phase 16.2 (`9139e46`):**
  - `brotli-compression-stream` (`CompressionStream('brotli')` / `DecompressionStream('brotli')`, tái sử dụng `brotli 9.1.6` có sẵn).
  - `dom_composition_event_enabled = true` (`CompositionEvent`).
  - `layout_css_font_variations_enabled = true` (CSS Variable Fonts qua DirectWrite).
  - `devtools` Cargo feature (mặc định tắt lúc khởi động, bind `127.0.0.1`).
- **Kiểm thử API tự động (`test_results_remaining.txt`):**
  - `web_platform_apis`: **`3/3 PASS`** (`5.20s`)
  - `wpt_compat`: **`4/4 PASS`** (`4.80s`)
  - `network_loading`: **`2/2 PASS`** (`3.51s`)
  - `origin_isolation_sop`: `4/4 PASS` khi chạy lại trực tiếp sau 1 lần timing flake dưới tải (xem [TEST_RESULTS.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/TEST_RESULTS.md)).
- **Giới hạn upstream Servo `0.9.0` vẫn còn mở (chi tiết tại [SERVO_UPSTREAM_INTEGRATION.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/SERVO_UPSTREAM_INTEGRATION.md)):**
  - `Cache` (`cacheApi`): chỉ có `keys()` (thiếu `put`/`add`/`match`/`delete`).
  - `Animation` (`webAnimations`): skeleton chưa có `play()`/`cancel()`/`pause()`/`finish()`.
  - `ServiceWorker`: `try_activate_registration` rỗng (`// TODO`).
  - `MSE`/`EME`, `webgl` (tránh kéo `mozangle`), `webgpu` (`wgpu-core = 30` lệch `31.0.1`), `subtlecrypto` (41 crates có pre-release & `hazmat`), CSS `:has()` chưa map trong `prefs.rs`.
