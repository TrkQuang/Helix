# Helix Browser · Giao diện Windows trong Phase 16

**CONDITIONAL PASS** cho đánh giá nội bộ trên nhánh `feature/phase-16-compatibility-release` tại nền `88f7506`. Rà soát thị giác độc lập đạt PASS cho 15 trạng thái yêu cầu. Đã đối chiếu SHA-256 của 45 ảnh mới và 11 ảnh nền. Mã ứng dụng nằm trong [helix-servo-shell](../../crates/helix-servo-shell/). Bản thực thi để kiểm tra là `target/release/helix-servo.exe` trong workspace này. [Thông tin build](data/ui/build.txt) ghi nhận SHA-256 và thư viện liên kết.

[Mở bộ ảnh và thanh trượt so sánh](screenshots/ui/index.html) · [Hệ thống thiết kế](PHASE-16-DESIGN-SYSTEM.md) · [Kết quả kiểm thử](PHASE-16-TEST-RESULTS.md) · [Số đo](PHASE-16-MEMORY-BENCHMARK.md)

## Giao diện và hành vi

![Thanh tab và trang mẫu trên Windows](screenshots/ui/five.png)

- **Thiết kế và cửa sổ** — Nhóm A xây dựng bảng màu và phông dùng chung. Nhóm B dùng cùng một hình học để vẽ, kiểm tra vị trí trỏ và kéo tab. Nút thu nhỏ, phóng to, đóng và vùng kéo chuyển lệnh đến Winit. Tab ghim tồn tại trong phiên. Nhân đôi mở URL trong WebView mới, không sao chép biểu mẫu hay lịch sử Back.
- **Điều hướng** — Nhóm C triển khai vùng chọn, con trỏ, clipboard Windows và gợi ý cục bộ sau 85 ms. Nguồn gồm địa chỉ nhập, hành động tìm kiếm, dấu trang và lịch sử URL. Truy vấn trước đây có thể xuất hiện qua URL trong lịch sử. Không gửi từng phím đến dịch vụ gợi ý. Biểu tượng trang và giao thức tránh khẳng định chứng chỉ đã được xác minh khi shell thiếu thông tin đó.
- **Menu và cài đặt** — Nhóm D nối hàng menu với bộ xử lý lệnh. General có bốn công cụ tìm kiếm, khôi phục phiên và trang khởi động. Appearance đổi chủ đề và thanh dấu trang. Privacy cho phép mở cửa sổ riêng tư và xóa lịch sử sau xác nhận. Performance yêu cầu giải phóng bộ nhớ đệm mạng. About hiển thị phiên bản và nền tảng.
- **Shields** — Nhóm E nối bảng điều khiển với bộ lọc adblock-rust hiện có, trạng thái từng trang, bộ đếm và thông tin danh sách. [Phạm vi bộ lọc và cập nhật](PHASE-16-SHIELDS-REPORT.md) vẫn áp dụng.
- **Tích hợp** — Bộ điều phối nối các thành phần vào Winit, Surfman và Servo. Nhóm F rà soát độc lập giao diện và tình huống tương tác. Chi tiết cách sửa kích thước viewport nằm trong [kiến trúc](PHASE-16-ARCHITECTURE.md).

## Ảnh ứng dụng

| Trạng thái | Trạng thái | Trạng thái |
|---|---|---|
| [Tab mới](screenshots/ui/empty.png) | [Một trang](screenshots/ui/website.png) | [Năm tab](screenshots/ui/five.png) |
| [Mười tab](screenshots/ui/ten.png) | [Chọn địa chỉ](screenshots/ui/focused.png) | [Gợi ý](screenshots/ui/autocomplete.png) |
| [Menu chính](screenshots/ui/menu.png) | [Shields](screenshots/ui/shields.png) | [Tải xuống](screenshots/ui/downloads.png) |
| [Dấu trang](screenshots/ui/bookmarks.png) | [Cài đặt](screenshots/ui/settings.png) | [Sáng sau khi mở lại](screenshots/ui/light.png) |
| [Tối](screenshots/ui/dark.png) | [Riêng tư](screenshots/ui/private.png) | [Điều hướng ở 125%](screenshots/ui/dpi.png) |


## Cách kiểm chứng

[Chương trình QA](../../tools/phase16_ui_qa.py) mở từng tiến trình với hồ sơ tạm, lấy DPI từ cửa sổ của đúng PID và gửi sự kiện tới HWND đó. Ảnh lấy qua `--screenshot` trên bề mặt ứng dụng lúc thoát. Mỗi tên ảnh có hai tệp cùng tên trong [data/ui](data/ui/) gồm JSON số đo và TXT nhật ký. Các tệp `before_*` lấy từ bản Release có sẵn đã sao lưu, có SHA-256 riêng trong thông tin build. Không thể suy ra chính xác commit của tệp cũ chỉ từ hash.

Trang Fieldwork được phục vụ qua HTTP loopback. Trang chứa CSS, phông, liên kết và văn bản cố định để kiểm tra Servo qua nhiều lần chạy. Dấu trang và lịch sử thử được nạp vào hồ sơ tạm qua định dạng lưu trữ hiện có. Ảnh gợi ý lấy từ kết quả truy vấn thật trên các mục đó. Không dùng dữ liệu cá nhân.

| Đối chiếu | Kết quả trên máy thử |
|---|---|
| [Trang cũ](screenshots/ui/before_website.png) và [trang mới](screenshots/ui/website.png) | Cùng kích thước 1.400 × 850. Các hàng ảnh RGBA sau 103 px của giao diện có cùng SHA-256 bắt đầu bằng `f66af2f3`. Phép so sánh dùng các hàng PNG độc lập với bộ lọc Sub. |
| [Trước khi sửa resize](screenshots/ui/before_resize.png) và [sau khi sửa](screenshots/ui/resize.png) | Ở 1.050 × 725, lề trái chuyển từ 200 về 40 px theo CSS trang. Ba liên kết đầu trang hiển thị đủ. |
| [Chuyển tab](screenshots/ui/switch.png) và [nhấp liên kết](screenshots/ui/dpi.png) | Cùng mở Field notes. Hash phần nội dung bắt đầu bằng `570e47ba` giống bản nền. |
| [Menu tab](screenshots/ui/context.png) và [nhiều tab](screenshots/ui/overflow.png) | Vòng rà soát đầu phát hiện nút menu chính sáng nhầm và tiêu đề tab hiện hành thiếu chỗ. Bản dựng sau tách trạng thái menu và ưu tiên chiều rộng cho tab hiện hành. |
| [HTTPS trước](screenshots/ui/before_https.png) và [HTTPS sau](screenshots/ui/https.png) | example.org tải xong ở cả hai lượt. Một phần văn bản cao hơn khoảng 5 px ở bản mới. Hai vùng ảnh không khớp tuyệt đối. |
| [Viewport trước](data/ui/before_viewport.json) và [sau](data/ui/viewport.json) | Trang đo cục bộ báo 1.120 × 614 CSS px ở bản cũ cả trước và sau khi thu nhỏ. Bản mới báo 1.120 × 597, sau đó 840 × 497 ở cùng devicePixelRatio 1,25. |
| [Toàn màn hình](screenshots/ui/fullscreen.png) và [khôi phục](data/ui/f11.json) | Cửa sổ 1.920 × 1.080 khi bật F11 và 1.400 × 850 sau lần nhấn thứ hai. |

Trước đây shell tính lần đầu khi chưa gắn cửa sổ nên dùng hệ số mặc định, trừ 82 px vật lý thay vì 103 px ở mức 125%. Bản mới gắn cửa sổ trước khi tính kích thước, còn 747 px vật lý theo chiều dọc. Các trang định vị theo chiều cao có thể thay đổi vị trí. Không áp dụng phông hay CSS Helix lên trang. Phép đo riêng xác nhận sai khác viewport, chưa cô lập nguyên nhân của toàn bộ khác biệt trên trang HTTPS.

Nhóm F duyệt lại và xác nhận [mục Appearance được chọn bằng phím](screenshots/ui/settings_focus.png), ảnh toàn màn hình, vùng nội dung ban đầu thấp hơn 17 CSS px ở 125% và [bản ghi tải xuống mẫu](screenshots/ui/records.png). Hai bản ghi có sẵn trong TSV thử, không chứng minh đã tải tệp qua mạng.


## Tiêu chí nghiệm thu

| # | Tiêu chí | Phân loại | Bằng chứng và giới hạn |
|---:|---|---|---|
| 1 | Chữ rõ và nhất quán | PASS | Segoe UI Variable trên máy thử, kiểm tra thứ tự dự phòng, độ rộng và tương phản. |
| 2 | Tab giữ hoa thường và phông tỉ lệ | PASS | So sánh [trước](screenshots/ui/before_website.png) với [sau](screenshots/ui/website.png). |
| 3 | Chất lượng thanh tab | PASS | [Ghim](screenshots/ui/pinned.png), [kéo](data/ui/drag.json), [nhân đôi](data/ui/duplicate.json), [đóng bên phải](data/ui/right.json), [đóng tab khác](data/ui/others.json) và [mở lại](data/ui/restore.json). |
| 4 | Biểu tượng thống nhất | PASS | Mặt nạ vector, nét và căn chỉnh chung ở cả hai chủ đề. |
| 5 | Thanh địa chỉ | PASS | Chọn văn bản, tách máy chủ và đường dẫn, [mở gợi ý bằng phím](data/ui/complete.json), [Escape](data/ui/escape.json). Chưa xác minh clipboard liên ứng dụng. |
| 6 | Menu nhất quán | PASS | [Menu](screenshots/ui/menu.png), [lịch sử](screenshots/ui/history.png), [menu tab](screenshots/ui/context.png) và [Shields hẹp](screenshots/ui/narrow.png). |
| 7 | Điều hướng cài đặt | PASS | Mở bằng chuột và [F10, ↑, ↑, Enter](screenshots/ui/settings_keyboard.png). [Đổi chủ đề](screenshots/ui/appearance.png) qua Appearance. |
| 8 | Sáng và tối | PASS | So sánh thanh công cụ và cùng trang mẫu ở hai chế độ. Có đường xử lý sự kiện đổi chủ đề Windows. |
| 9 | Lưu chủ đề | PASS | [Ghi Light](data/ui/appearance.json), [khởi chạy tiến trình mới](data/ui/light.json) với cùng hồ sơ. [Phiên riêng tư](data/ui/private.json) không tạo settings.cfg. |
| 10 | Bàn phím | CONDITIONAL PASS | [Tiêu điểm menu](screenshots/ui/keyboard.png), F6, F10, F11, mũi tên, Enter và Escape qua HWND. Các tổ hợp như Ctrl+L, Ctrl+K, Alt+S được kiểm tra ở lớp xử lý. Chưa kiểm tra hết với bộ gõ và công nghệ hỗ trợ. |
| 11 | DPI | CONDITIONAL PASS | Windows thật ở 120 DPI. 96 và 144 DPI ở lớp vẽ và kiểm tra vùng nhấp. Chưa thử di chuyển giữa các màn hình. |
| 12 | Tránh cắt chữ và chồng điều khiển | PASS | Trong các kích thước đã chụp, kể cả 462 × 410. Tab thiếu chỗ dùng dấu lược. |
| 13 | Giữ hành vi trình duyệt | CONDITIONAL PASS | [Back](data/ui/back.json), [Forward](data/ui/forward.json), [tìm trong trang](screenshots/ui/find.png), [zoom](screenshots/ui/zoom.png), [cuộn](screenshots/ui/scroll.png), [CPU](screenshots/ui/cpu.png). Giới hạn của Servo và nhiều cửa sổ nêu bên dưới. |
| 14 | Bảo toàn nội dung | CONDITIONAL PASS | Khớp vùng nội dung mẫu tại cùng kích thước. Trang HTTPS có lệch nhỏ theo chiều dọc. Chưa chạy lại toàn bộ tập website của Phase 16. |
| 15 | Hiệu năng | CONDITIONAL PASS | Giảm vẽ tab mới khi rảnh. Dữ liệu máy đơn và số lần thử hữu hạn, xem [benchmark](PHASE-16-MEMORY-BENCHMARK.md). |
| 16 | Duyệt độc lập | PASS | Nhóm F đối chiếu lại nhận diện tab hiện hành, menu ngữ cảnh và reflow của bản e0339832 với bản đầu. Cả ba phát hiện đã được xử lý. |

**Kết luận chung — CONDITIONAL PASS** cho đánh giá nội bộ. Các mục PASS chỉ áp dụng trong phạm vi bằng chứng đi kèm. [Quyết định phát hành](PHASE-16-RELEASE-READINESS.md) vẫn giữ giới hạn của Phase 16.

## Phạm vi còn thiếu

- **NOT_TESTED** cho Narrator, chuyển màn hình vật lý 100% ↔ 125% ↔ 150%, đổi Dark/Light ở cấp Windows trong khi chạy, clipboard với ứng dụng khác và các bộ gõ phức tạp. Có nhãn, tooltip và điều hướng bằng phím. Chưa có cây UI Automation cho các điều khiển tự vẽ. Bộ vẽ chưa xử lý đầy đủ chữ hai chiều, định hình chữ phức tạp và emoji màu.
- F11 đổi chế độ cửa sổ không viền, vẫn giữ thanh điều khiển. Cửa sổ thường mới dùng thư mục hồ sơ riêng để tránh hai tiến trình cùng ghi một phiên. Chưa có đồng bộ tức thì giữa các cửa sổ hoặc quản lý vòng đời các hồ sơ đó. Tùy chọn riêng tư chỉ dùng trong phiên.
- Downloads đọc và dọn các bản ghi hiện có. Chưa nối backend tải tệp của Servo, chọn vị trí tải hoặc in. Chưa có trình quản lý quyền từng site, dọn cookie, tìm kiếm trong cài đặt, cấu hình ngủ tab nền hay đồng bộ hồ sơ. Nút làm mới Shields chịu giới hạn của nguồn danh sách hiện có.
- Tìm trong trang chạy khi có yêu cầu, dùng Selection và cuộn. Giới hạn 20.000 nút, 2 triệu đơn vị UTF-16 và 1.000 kết quả. Không ghép văn bản qua nhiều nút, frame hay shadow root. Bộ lọc Shields sẵn có hoạt động độc lập với giao diện.
- Lựa chọn thiết kế ưu tiên phản hồi tức thì. Không thêm hiệu ứng chuyển động liên tục hay hiệu ứng mờ. Biên ngoài bảng nổi vẫn vuông theo vùng ghép GL.
