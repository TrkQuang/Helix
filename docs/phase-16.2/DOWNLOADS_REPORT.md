# Báo cáo Trình Tải tệp Streaming (`DOWNLOADS_REPORT`) — Phase 16.2

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Mốc mã nguồn:** `9139e46`
- **Ngày lập:** `2026-12-26`
- **Mã nguồn & Bằng chứng:**
  - [downloads.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/downloads.rs) (`1,986` dòng, `71,604 B`, `#![forbid(unsafe_code)]`)
  - [test_results_remaining.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_remaining.txt)
  - [release_build_dumpbin.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/release_build_dumpbin.txt)

---

## 1. Thiết kế kỹ thuật

Trước Phase 16.2, `window.rs` chỉ hiển thị `"Downloads not yet wired in engine"` khi nhận `ServoTabEvent::DownloadUnsupported`, và `user_data.rs` chỉ lưu metadata TSV. Phase 16.2 triển khai trình quản lý tải tệp HTTP/1.1 + HTTPS streaming hoàn chỉnh **không thêm dependency TLS thứ hai**:

- **Tái sử dụng TLS sẵn có:** `rustls 0.23` (`aws-lc-rs`, `tls12`) khi bật `servo-engine`, fallback sang client `helix-network` (`rustls` + `webpki-roots`, giới hạn `128 MiB`) khi tắt feature.
- **Vòng đời `TransferState`:** `Queued` → `Active` → `Paused` / `Completed` / `Cancelled` / `Failed` (ánh xạ sang `DownloadState` trong `downloads.tsv`, bản ghi dở dang khi mở lại giữ ở `Paused`).
- **Tệp tạm nguyên tử & Resume:** Ghi ra `<dest_path>.helixdownload`, chỉ rename nguyên tử khi hoàn tất. Hỗ trợ `Pause`/`Resume` qua HTTP `206 Partial Content` + `Range` / `If-Range`; tự động khởi động lại sạch nếu server trả `200 OK` thay vì `206`.
- **Giới hạn & An toàn tài nguyên:**
  - `MAX_CONCURRENT_DOWNLOADS = 4`, `MAX_REDIRECT_HOPS = 5` (kiểm tra qua `helix_network::validate_redirect`).
  - `MAX_HEADER_BYTES = 64 KiB`, `MAX_HEADERS = 256`, `STREAM_BUF_BYTES = 16 KiB`.
  - `SOCKET_POLL_TIMEOUT = 200 ms`, `CONNECT_TIMEOUT = 10 s`, `IDLE_TIMEOUT = 30 s`.
  - `MAX_CONFLICT_INDEX = 9,999` (`file (1).ext` .. `file (9999).ext`).
  - Chặn scheme nguy hiểm, sanitize tên tệp (chống path traversal, reserved names, ADS, extension spoofing), **chế độ `--private` không ghi bất kỳ tệp TSV nào xuống đĩa**.
- **Cảnh báo biên dịch nhỏ:** `src/downloads.rs:1116` có 1 cảnh báo `dead_code` (`field final_url is never read` trong biến thể `Completed`).

---

## 2. Kết quả kiểm thử tự động (`PASS`)

Từ [test_results_remaining.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_remaining.txt):

| Bộ test | Ca kiểm thử | Kết quả |
|---|---|---|
| `phase16_2_devtools_native` | `filename_sanitization_conflict_numbering_and_scheme_blocking` | **`ok`** |
| `phase16_2_devtools_native` | `private_mode_writes_zero_tsv_files_to_disk` | **`ok`** |
| `phase16_2_devtools_native` | `chunked_transfer_encoding_and_conflict_numbering` | **`ok`** |
| `phase16_2_devtools_native` | `streaming_download_matches_exact_bytes_and_persists_tsv` | **`ok`** |
| `phase16_2_devtools_native` | `resume_restarts_cleanly_when_server_replies_200_instead_of_206` | **`ok`** |
| `phase16_2_devtools_native` | `pause_and_resume_with_206_range_and_if_range` | **`ok`** |
| `phase16_2_devtools_native` | `cancel_removes_temp_file_and_retry_recovers_from_failure` | **`ok`** |
| `phase16_security_regression` | `download_sanitization_blocks_ads_reserved_names_traversal_and_spoofing` | **`ok`** |

---

## 3. Ghi chú còn mở

- **Cảnh báo biên dịch `dead_code`:** `final_url` trong enum `Completed` tại `src/downloads.rs:1116` chưa được đọc (nên dọn hoặc nối vào UI chi tiết tải tệp ở Phase 16.3).
- **Tải tệp lớn thực tế qua HTTPS bên ngoài / UI dialog chọn thư mục thủ công:** Chưa kiểm thử tương tác thủ công ngoài bộ test loopback/integration (`NOT_TESTED`).
