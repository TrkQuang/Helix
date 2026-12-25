# Báo cáo Mạng & Lưu trữ — Helix Browser Phase 15

**Phạm vi:** Work Package G (`security-net`)  
**Nhánh:** `feature/phase-15-browser-productization`  
**Phương pháp:** Kiểm toán trực tiếp mã nguồn `crates/helix-servo-shell/patches/servo-net-0.9.0/`, `crates/helix-servo-shell/src/engine.rs`, `tests/network_loading.rs`, `tests/wpt_compat.rs` và `tests/origin_isolation_sop.rs`.  
**Lưu ý trung thực:** Agent D không chạy `cargo test` trong turn này (quy tắc Coordinator trên máy 8 GB RAM); trạng thái `TESTED` dưới đây trích dẫn các bài test tích hợp đã có trong repo, phân biệt rõ với mục chỉ `IMPLEMENTED` hoặc `NOT_IMPLEMENTED`.

---

## 1. Bảng ma trận hỗ trợ Mạng (Servo `0.9.0` + bản vá Helix)

| Tính năng | Trạng thái thực tế | Bằng chứng mã nguồn / Test | Ghi chú & Giới hạn |
|---|---|---|---|
| **HTTP/1.1** | `IMPLEMENTED` / `TESTED` | `servo-net-0.9.0/Cargo.toml:136-142` (`hyper 1.10`, `http1`); `connector.rs:676` (`enable_http1()`); `tests/network_loading.rs`. | Bật `http1_title_case_headers(true)` (`connector.rs:680`). |
| **HTTP/2** | `IMPLEMENTED` (hỗ trợ ALPN `h2`) | `servo-net-0.9.0/Cargo.toml:141,148,159`; `connector.rs:44` (`ALPN_H2`), `connector.rs:212` (`negotiated_h2()`), `connector.rs:677` (`enable_http2()`). | `http2_max_header_list_size = 64 KiB` (`connector.rs:46,682`). |
| **HTTP/3 / QUIC** | `NOT_IMPLEMENTED` (`BLOCKED` upstream) | Không có crate `quinn`/`h3`/`http3` trong `servo-net-0.9.0/Cargo.toml` và toàn bộ mã nguồn `servo-net-0.9.0/*.rs`. | Chỉ hỗ trợ HTTP/1.1 và HTTP/2 qua TCP. |
| **TLS (`rustls`)** | `IMPLEMENTED` / `TESTED` | `servo-net-0.9.0/Cargo.toml:245-259` (`rustls 0.23`, `aws-lc-rs`, `tls12`, TLS 1.3 mặc định); `connector.rs:367-420, 525-540`; `tests/network_loading.rs:364-377`. | Dùng `rustls-platform-verifier 0.7.0` làm mặc định; fallback `webpki-roots 1.0` qua `pref!(network_use_webpki_roots)`. Hỗ trợ HSTS + preload FST (`hsts.rs:97-284`). |
| **DNS** | `IMPLEMENTED` (qua OS resolver) | `connector.rs:51-60` (`HyperHttpConnector` dùng `getaddrinfo` hệ điều hành); `hosts.rs:59-73` (thay thế host). | **Chưa** có DoH / DoT / private DNS (`http_loader.rs:431`: `used_private_dns: false`). |
| **IPv4 / IPv6** | `IMPLEMENTED` / `TESTED` | `tests/network_loading.rs:344-362` (bind `[::1]:0` và `127.0.0.1:0`). | Dual-stack phụ thuộc hạ tầng mạng OS. |
| **Happy Eyeballs (RFC 8305)** | `IMPLEMENTED` (bản vá Helix) | `patches/servo-net-0.9.0.diff:15-17` và `connector.rs:56-58`: `set_happy_eyeballs_timeout(Some(Duration::from_millis(300)))`. | Upstream Servo `0.9.0` để `None`; Helix khôi phục độ trễ `300 ms` theo RFC 8305. |
| **Nén (`gzip`, `br`, `deflate`, `zstd`)** | `IMPLEMENTED` / `TESTED` (`gzip`) | `servo-net-0.9.0/Cargo.toml:54-62` (`async-compression 0.4.12`); `http_loader.rs:221-230` gửi `Accept-Encoding: gzip, deflate, br, zstd`; `decoder.rs:24,165-185`. | `tests/network_loading.rs` đã kiểm chứng `gzip`; `br`/`deflate`/`zstd` có mã giải nén nhưng **chưa** có test riêng trong `network_loading.rs` (`NOT_TESTED`). |
| **Redirects** | `IMPLEMENTED` / `TESTED` (`301`, `307`) | `http_loader.rs:1274-1280` (tối đa `20` hop, vượt quá trả `NetworkError::TooManyRedirects`); chặn cross-origin redirect có credentials ở CORS mode (`http_loader.rs:1282-1299`). | Đã test `301`/`307` trong `tests/network_loading.rs`. |
| **Range requests** | `IMPLEMENTED` / `TESTED` (`206`) | `http_loader.rs:1559-1565` (gắn `Accept-Encoding: identity` khi có `Range`); `http_cache.rs:176-191, 714`; `tests/network_loading.rs:208-210`. | Chưa hỗ trợ ghép nhiều response `206` thành full response (`http_cache.rs:188`). |
| **Cache-Control / ETag / Revalidation** | `IMPLEMENTED` (`NOT_TESTED` riêng trong suite) | `http_cache.rs:423, 540-555, 669-680` (`ETag`, `Cache-Control`, `Vary`, `stale-while-revalidate`); `http_loader.rs:1930-1955` (`If-Modified-Since`, `If-None-Match`). | Trong-bộ-nhớ (`quick_cache`) giới hạn `network_http_cache_size = 500` (`engine.rs:565`). |
| **Cookies (`Secure`, `HttpOnly`, `__Secure-`, `__Host-`)** | `IMPLEMENTED` / `TESTED` (cô lập host) | `cookie.rs:80-275, 350-377` (clamping `Max-Age`/`Expires` 400 ngày, `Secure`, `HttpOnly`, tiền tố `__Secure-` / `__Host-`); `cookie_storage.rs:50-195` (giới hạn `150` cookie/host tại `resource_thread.rs:211`). | **Thiếu** `SameSite` (`cookie.rs:219, 379`) và `Partitioning` (`cookie.rs:380`). |
| **Persistent Cache (Disk SQLite)** | `IMPLEMENTED` trong Servo, **TẮT** trong Helix | `disk_cache.rs:103-180` (SQLite `rusqlite 0.38`, `PRAGMA journal_mode = WAL`, chỉ bật cho `HttpCacheAssignment::Public` và khi có `network_http_disk_cache` / `temporary_storage`). | `engine.rs:546-580` không đặt `network_http_disk_cache` và `engine.rs:693-697` không đặt `opts.config_dir` -> cache, cookie jar, HSTS và auth cache đều **chỉ nằm trên RAM**. |
| **Service Workers** | `NOT_IMPLEMENTED` (stub) | `resource_thread.rs:841` (`// todo service worker stuff`); `cookie_storage.rs:110` (`// TODO: 2. For every service worker registration...`); `http_loader.rs:986-988, 1991-1992` ép `ServiceWorkersMode::None`. | Chưa dùng được cho PWA / offline caching. |
| **Offline behavior** | `NOT_IMPLEMENTED` | `http_loader.rs:2197` (`// TODO Step 2. If request’s client is offline, then return a network error.`). | Chưa kiểm tra trạng thái offline trước khi fetch. |
| **Request cancellation (`AbortController`)** | `IMPLEMENTED` / `TESTED` | `resource_thread.rs:365-445` (`CancellationListener`); `http_loader.rs:2367-2422`; `tests/network_loading.rs:224-232` (`AbortError`). | Hỗ trợ huỷ `fetch()` đang chờ và giải phóng stream. |
| **Connection pooling** | `IMPLEMENTED` (giới hạn idle) | `connector.rs:688-692`: `.pool_max_idle_per_host(6)`, `.pool_timer(TokioTimer::new())`. | Chú thích trong `connector.rs:688-691`: `hyper` **chưa** giới hạn tổng số kết nối *đang hoạt động* mỗi host (chỉ giới hạn tối đa 6 kết nối idle keep-alive). |

---

## 2. Bảng ma trận Lưu trữ Web & Hồ sơ (Storage)

| Cơ chế lưu trữ | Trạng thái thực tế | Bằng chứng mã nguồn / Test | Ghi chú |
|---|---|---|---|
| **`localStorage`** | `IMPLEMENTED` / `TESTED` | `tests/origin_isolation_sop.rs:242-355`, `tests/wpt_compat.rs:425-455`. | Cô lập theo origin (`scheme + host + port`) ngay dưới `AppContainer`. |
| **`sessionStorage`** | `IMPLEMENTED` / `TESTED` | `tests/origin_isolation_sop.rs:242-355`, `tests/wpt_compat.rs:425-455`. | Cô lập theo origin/tab. |
| **`IndexedDB`** | `IMPLEMENTED` / `TESTED` | `engine.rs:570` (`dom_indexeddb_enabled: true`); `tests/wpt_compat.rs:420-462` (`open`, `createObjectStore`, `put`, `get`). | Đã pass dưới `AppContainer` theo suite Phase 13.4. |
| **Cookie persistence (`cookie_jar.json`)** | `IMPLEMENTED` ở Servo, **TẮT** trong Helix | `resource_thread.rs:209-211, 653-660` đọc/ghi khi `self.config_dir` là `Some(...)`. | Do `engine.rs:693-697` không truyền `opts.config_dir`, cookie bị mất khi đóng trình duyệt. |
| **HSTS persistence (`hsts_list.json`) & Auth cache (`auth_cache.json`)** | `IMPLEMENTED` ở Servo, **TẮT** trong Helix | `resource_thread.rs:203-208, 654-660`. | Tương tự trên: chỉ tồn tại trong phiên chạy do `opts.config_dir == None`. HSTS preload list FST vẫn hoạt động sẵn. |
| **SQLite HTTP Disk Cache** | `IMPLEMENTED` ở Servo, **TẮT** trong Helix | `disk_cache.rs:31, 195-215, 277`. | Có 3 điểm cần lưu ý trước khi bật: (1) `DiskCacheMetadata::from` dùng `unwrap()` ở dòng 31–34; (2) `get()` xóa dòng khỏi SQLite khi đọc lên RAM (`disk_cache.rs:195-215`); (3) câu `OnConflict::update_columns` lặp hai lần `DiskCacheTable::Data` tại dòng 277. |

---

## 3. Khuyến nghị kỹ thuật ưu tiên sau Phase 15

1. **Chưa bật `disk_cache.rs` ngay** khi chưa vá 3 lỗi upstream ở dòng 31, 195–215 và 277 (và xác nhận quyền ghi thư mục hồ sơ bên ngoài `AppContainer`).
2. **Thiết lập `opts.config_dir` có kiểm soát trong `engine.rs`** (chỉ khi `!config.private_browsing`) nếu muốn lưu cookie/HSTS/auth cache bền vững qua các phiên.
3. **Bổ sung test `br`, `deflate`, `zstd`, `ETag`/`304 Not Modified`, `stale-while-revalidate`** vào `tests/network_loading.rs`.
4. **Theo dõi upstream Servo** cho 3 khoảng trống lớn nhất của web hiện đại: **HTTP/3 (QUIC)**, **Service Workers**, và **`SameSite` / `Partitioned` cookies**.
5. **Giới hạn kết nối hoạt động mỗi host** (nếu gặp site mở quá nhiều request song song) do `hyper` hiện chỉ giới hạn `pool_max_idle_per_host(6)`.
