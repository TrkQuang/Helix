# Hệ thống thiết kế Helix Purple · Phase 16

Hệ thống này áp dụng cho giao diện do Helix vẽ trên Windows, từ thanh tab đến các bảng cài đặt. [Ảnh GUI trước khi thiết kế lại](screenshots/gui_p16_1080p.png) cho thấy chữ bitmap cỡ nhỏ, tiêu đề viết hoa và nút điều hướng dạng ký tự. Phiên bản mới lấy chữ từ phông hệ thống, dùng một bộ biểu tượng vector và giữ nguyên hai thanh chính cao tổng cộng **82 px logic**.

## 1. Ranh giới thành phần

Mã nguồn nằm trong [crates/helix-servo-shell/src](../../crates/helix-servo-shell/src/). Các thành phần dùng chung hình chữ nhật `UiRect` cho việc bố trí, vẽ và xác định vị trí nhấp chuột.

| Thành phần | Trách nhiệm |
|---|---|
| [chrome.rs](../../crates/helix-servo-shell/src/chrome.rs) | Quản lý trạng thái giao diện, đích tương tác `ChromeHitTarget`, hành động `ChromeAction` và lớp nổi `ActiveOverlay`. |
| [design.rs](../../crates/helix-servo-shell/src/chrome/design.rs) | Định nghĩa hai bảng màu, kích thước, phông, phép đo, lược chữ và biểu tượng. `Canvas` ghi vào bộ đệm RGBA mà bên gọi cung cấp. |
| [strip.rs](../../crates/helix-servo-shell/src/chrome/strip.rs) | Bố trí tab thường, tab ghim, vùng kéo cửa sổ, điều hướng khi tràn, chỉ báo riêng tư và nút cửa sổ. |
| [nav.rs](../../crates/helix-servo-shell/src/chrome/nav.rs) | Vẽ thanh điều hướng, quản lý điểm chèn và vùng chọn, phân tích URL, tìm gợi ý cục bộ. |
| [panels.rs](../../crates/helix-servo-shell/src/chrome/panels.rs) | Dựng các hàng menu, danh sách hồ sơ và các mục cài đặt. Mỗi hàng có hành động tùy chọn, phím tắt hoặc mô tả. |
| [shields.rs](../../crates/helix-servo-shell/src/chrome/shields.rs) | Hiển thị trạng thái lọc của trang, bộ đếm theo tab và phiên, danh sách lọc cùng kết quả làm mới. |
| [surface.rs](../../crates/helix-servo-shell/src/chrome/surface.rs) | Ghép các thành phần, vẽ trang tab mới, thanh dấu trang, tìm trong trang, nhãn trợ giúp và chỉ báo tiêu điểm. |
| [user_data.rs](../../crates/helix-servo-shell/src/user_data.rs) và [window_ui.rs](../../crates/helix-servo-shell/src/window_ui.rs) | Quản lý hồ sơ, áp dụng tùy chọn và chuyển lệnh giao diện đến trình duyệt. |
| [window.rs](../../crates/helix-servo-shell/src/window.rs) | Điều phối sự kiện cửa sổ, chuyển đổi DPI và trình bày khung hình. |

Giao diện sử dụng đường trình bày Winit và Surfman hiện có. Trình vẽ nhận kích thước vật lý và hệ số DPI, rồi tính bố cục bằng px logic. Chiều cao hai thanh chính ở 100%, 125% và 150% lần lượt là **82, 103 và 123 px vật lý** sau khi làm tròn. Thanh dấu trang và thanh tìm kiếm chiếm thêm 26 và 34 px logic khi mở. Menu và gợi ý phủ lên nội dung, không chiếm thêm chiều cao cố định.

Trang tab mới thuộc Helix. Phông và màu trong tài liệu này chỉ đi vào lớp giao diện, không được đưa vào CSS hay DOM của website. Chức năng lọc quảng cáo của Shields có cơ chế riêng, xem [báo cáo Shields](PHASE-16-SHIELDS-REPORT.md).

## 2. Phông và cách đo chữ

Trên Windows, thứ tự ưu tiên là **Segoe UI Variable** (`SegUIVar.ttf`), **Segoe UI** (`segoeui.ttf`, `seguisb.ttf`), rồi **Arial** (`arial.ttf`, `arialbd.ttf`). Helix đọc tệp trong thư mục Fonts của Windows và dùng chung dữ liệu phông giữa các cỡ chữ. Với phông biến thiên, trục `wght` nhận độ đậm và `opsz` nhận cỡ chữ logic.

| Vị trí | Cỡ chữ logic | Độ đậm | Cách trình bày |
|---|---:|---:|---|
| Tab | 13 | 400, tab hiện hành 600 | Giữ nguyên hoa thường, lược cuối bằng dấu … khi thiếu chỗ. |
| Thanh địa chỉ | 14 | 400, tên máy chủ 600 | Ưu tiên tên máy chủ và cổng khi thu hẹp cửa sổ. Khi chỉnh sửa, giữ chuỗi nhập và vị trí con trỏ. |
| Menu và phím tắt | 13 | 400 | Căn nhãn bên trái và phím tắt bên phải. |
| Tiêu đề cài đặt | 22 | 600 | Dòng mô tả 13 px nằm dưới tiêu đề. |
| Mục cài đặt | 14 | 400 | Dùng trạng thái và dấu chọn để nhận biết giá trị đang áp dụng. |
| Nhãn trợ giúp | 12 | 500 | Dùng tên điều khiển và phím tắt nếu có. |

`skrifa 0.49` đọc đường viền glyph và áp dụng chỉ dẫn căn lưới điểm ảnh của phông. `tiny-skia 0.12` tạo mặt nạ khử răng cưa. Phép đo giữ độ rộng tuyến tính nhằm tránh thay đổi điểm ngắt chữ khi đổi DPI. Tọa độ ngang của glyph được lượng tử hóa theo bước ¼ pixel vật lý. Đường cơ sở được căn theo chiều cao chữ hoa. Khoảng cách chữ theo độ rộng ký tự của phông, không ép các ký tự vào ô bằng nhau.

Khi thiếu glyph, trình vẽ có thể nạp thêm Segoe UI Symbol, Microsoft YaHei hoặc Yu Gothic và Malgun Gothic theo nhóm ký tự. **Giới hạn** gồm thiếu dàn chữ hai chiều hoàn chỉnh, ghép chữ cho một số hệ chữ phức tạp, ngắt theo cụm ký tự và emoji màu. Bản này dùng bộ vẽ Rust với phông Windows, chưa tích hợp DirectWrite.

## 3. Màu và trạng thái

`BrowserSettings.theme` nhận `System`, `Dark` hoặc `Light`. Hồ sơ thường lưu lựa chọn trong `settings.cfg`. Thiếu khóa hoặc giá trị khác hai tên chế độ cố định sẽ dùng `System`. Hồ sơ riêng tư khởi tạo từ mặc định và bỏ qua thao tác lưu tệp cài đặt. Tên biến trong bảng dưới khớp với `Palette`.

| Vai trò | Biến | Tối | Sáng |
|---|---|---|---|
| Nền thanh tab, tab mới | `bg` | `#15141B` | `#EBEAF2` |
| Nền phụ | `surface` | `#1E1D26` | `#F8F8FB` |
| Menu và bảng nổi | `elevated` | `#2C2B36` | `#FFFFFF` |
| Thanh công cụ, tab hiện hành | `bar` | `#25242D` | `#FFFFFF` |
| Ô nhập | `field` | `#17161E` | `#F2F1F7` |
| Viền và phân cách | `border` | `#413F50` | `#DCDBE6` |
| Chữ chính | `text` | `#F6F5FB` | `#211E30` |
| Chữ phụ | `secondary` | `#C1BFCE` | `#534F64` |
| Điều khiển tắt | `muted` | `#908DA1` | `#656275` |
| Tiêu điểm, bảo vệ đang bật, dấu trang đã lưu | `accent` | `#B194FF` | `#6535CD` |
| Con trỏ đang ở trên điều khiển | `hover` | `#383643` | `#E6E4EE` |
| Nhấn hoặc chọn | `selected` | `#40315F` | `#E9E0FF` |
| Lỗi | `error` | `#FF8B92` | `#B22C42` |
| Thành công | `success` | `#73D9AC` | `#096D4A` |
| Cảnh báo | `warning` | `#F7C378` | `#905309` |

Tỷ lệ tương phản tính từ độ chói tương đối sRGB của hai màu đặc, làm tròn hai chữ số. Đây là các cặp màu được kiểm tra, chưa phải kết quả kiểm định toàn bộ ứng dụng với trình đọc màn hình.

| Cặp màu | Tối | Sáng |
|---|---:|---:|
| `text` trên `bar` | 14,15 | 16,24 |
| `secondary` trên `bar` | 8,48 | 7,86 |
| `muted` trên `bar` | 4,76 | 5,90 |
| `accent` trên `bar` | 6,25 | 7,13 |
| `accent` trên `selected` | 4,69 | 5,63 |

Logo chữ H dùng hai dải tím gấp khúc dựa trên biểu tượng có sẵn của Helix. Thanh tab dùng một vạch tím ở cạnh trên của tab hiện hành. Trạng thái tải thay biểu tượng và thêm một vạch mảnh dưới ô địa chỉ, không gán tỷ lệ phần trăm giả. Biểu tượng trong ô địa chỉ phản ánh loại URL hoặc lỗi. Việc nhận biết chuỗi `https` chưa đủ để công bố đã xác minh danh tính website.

## 4. Bố cục và tương tác

- Khoảng cách chuẩn gồm 4, 8, 12, 16, 20, 24 và 32 px. Ba bán kính cơ sở là 6, 9 và 12 px. Thành phần có thể hiệu chỉnh theo hình học riêng, như ô địa chỉ cao 34 px, bo 10 px.
- Thanh tab cao 38 px. Tab ghim dùng bước 40 px. Tab thường dùng bước cơ sở 96–228 px. Khi hẹp, tab đang chọn có thể nhận thêm đến 52 px, các tab còn lại giữ bước tối thiểu 83 px khi đủ chỗ. Vùng hiển thị dịch theo tab hiện hành khi tràn. Biểu tượng trang nằm trong ô 16 px, nút đóng có vùng nhấp 24 px. Thiếu favicon sẽ dùng hình địa cầu hoặc dấu ghim.
- Thanh điều hướng cao 44 px. Nút thông thường có vùng nhấp 32 px. Biểu tượng dùng khung thiết kế 20 đơn vị, vẽ tối đa 18 px logic, nét 1,8 đơn vị với đầu và góc tròn. Nhóm nút cửa sổ có nét mảnh hơn. Tiêu điểm bàn phím sử dụng đường viền 2 px.
- Gợi ý dùng dữ liệu vừa nhập, dấu trang và lịch sử cục bộ. Mỗi hàng cao 40 px, tối đa 6 hàng tùy chiều cao còn lại. Độ trễ 85 ms giúp gộp nhiều lần gõ liên tiếp. Chỉ gửi truy vấn đến công cụ tìm kiếm khi người dùng xác nhận.
- Menu chính và menu tab rộng tối đa 288 px. Bảng chức năng rộng tối đa 392 px. Hàng tiêu chuẩn cao 32 px, bỏ qua mục không có hành động khi di chuyển bằng bàn phím. Bảng Shields tối đa 348 × 422 px, rút gọn thống kê khi thiếu chiều cao.
- Phản hồi nhấn, chọn, mở bảng và đổi tab thực hiện trực tiếp khi trạng thái thay đổi. Không có vòng hoạt ảnh liên tục hay làm mờ toàn cửa sổ. Nhãn trợ giúp có ngưỡng chờ 550 ms. Tên điều khiển nội bộ chưa tạo thành cây Windows UI Automation.

## 5. Chi phí và kiểm tra

Ở chế độ GPU, khi hiển thị website và không có lớp nổi, Helix chỉ vẽ và tải lên dải giao diện phía trên. Trang tab mới và giao diện có lớp nổi vẫn sử dụng bộ đệm toàn cửa sổ. Khi xem website có bảng nổi, trình bày GPU chỉ ghép phần thanh trên cùng và vùng bảng. `System` lấy chế độ sáng hoặc tối từ cửa sổ Winit và cập nhật khi nhận sự kiện `ThemeChanged`.

Bộ nhớ đệm lưu mặt nạ glyph theo cỡ, độ đậm, ký tự và vị trí dưới pixel. Ngưỡng xóa là 4.096 mục hoặc 1 MiB dữ liệu mặt nạ trên luồng. Bộ nhớ này tách biệt với dữ liệu phông, bảng độ rộng, vùng đệm khung hình và bộ nhớ của Servo. Khi DPI thay đổi, trình vẽ dựng lại mặt nạ chữ ở tỷ lệ mới. Biểu tượng có bộ nhớ đệm riêng, tối đa 128 cặp hình và kích thước. Đổi màu chỉ cần tô lại mặt nạ. Phông bổ sung cho các hệ chữ khác có thể làm tăng bộ nhớ khi được dùng lần đầu.

Bốn kiểm thử trong `chrome::design::tests` đã chạy độc lập trên Windows x64, bằng `rustc --test` 1.99.1 MSVC với các thư viện debug cục bộ.

| Kiểm thử | Kết quả | Phạm vi |
|---|---|---|
| `windows_ui_font_order_and_advances` | PASS | Nạp phông hệ thống, mô phỏng bỏ qua Segoe để thử Arial, kiểm tra tiếng Việt và khác biệt độ rộng giữa WWW và iii. |
| `labels_are_clipped_and_proportional_at_monitor_scales` | PASS | Độ rộng logic và giới hạn vẽ nhãn dài tại hệ số 1, 1,25 và 1,5. |
| `icon_masks_have_coverage` | PASS | 36 biểu tượng có điểm ảnh hiển thị ở 18, 23 và 27 px vật lý. |
| `chrome_foreground_contrast` | PASS | Tám cặp màu trên mỗi giao diện đạt tỷ lệ tối thiểu 4,5. |

Các phép thử riêng kiểm tra thành phần. Xem [báo cáo UI/UX](PHASE-16-UI-UX-REPORT.md) để đối chiếu ảnh ứng dụng, trạng thái xác minh trên Windows và giới hạn thực tế.
