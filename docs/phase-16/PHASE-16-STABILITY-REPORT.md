# Báo cáo Độ ổn định & Soak Tests 180 giây Phase 16 (`PHASE-16-STABILITY-REPORT`) — Helix Browser

- **Nhánh:** `feature/phase-16-compatibility-release` (gốc `279c9b2`)
- **Ngày tổng hợp:** `2026-12-26`
- **Chính sách soak Phase 16:** **Tất cả 3 bài kiểm thử độ bền (idle, media, mixed) đều chạy đúng `180 giây` (`T=0/60/120/180s`).**
- **Nguồn dữ liệu gốc:**
  - [soak_idle_180s.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/soak_idle_180s.txt) *(Run 2 sạch `--private`)*
  - [soak_idle_180s_run1_evidence.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/soak_idle_180s_run1_evidence.txt) *(bằng chứng pháp y Run 1)*
  - [soak_media_1080p_180s.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/soak_media_1080p_180s.txt)
  - [soak_mixed_180s.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/soak_mixed_180s.txt)

> **CẢNH BÁO PHẠM VI BẰNG CHỨNG:** **Độ ổn định dài hạn (>180 giây, ví dụ 30 phút / 1 giờ / 8 giờ / qua đêm) là `NOT_TESTED`.** Tài liệu này chỉ khẳng định hành vi đo được trong giới hạn `180 giây` trên Windows 11 `8 GB RAM` + RTX 3050 Laptop.

---

## 1. Bảng tổng hợp 3 bài Soak `180 giây`

| Bài Soak | Thời lượng | Procs | Private Bytes (đầu → cuối) | Delta / Slope | WS Total (đầu → cuối) | Peak WS Priv | Peak GPU Ded | Threads | Handles | `EXIT_CODE` | Đánh giá trung thực |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| **1. Idle Multi-Origin (Run 2 sạch, `--private`)** | `180.8s` | `6 → 6` | `358.85 → 321.34 MB` | **`-37.51 MB`** (`-12.5 MB/min`) | `322.57 → 223.89 MB` (`-98.68 MB`) | `111.73 MB` | `146.39 → 129.39 MB` | `161 → 137` | `2,463 → 2,444` | `0` | **`PASS` — Thu hồi RAM rõ rệt, 0 rò rỉ.** |
| **1b. Idle Multi-Origin (Run 1 — nhiễm thao tác tay)** | `180.5s` | `6 → 10` | `377.25 → 1,360.37 MB` | `+983.12 MB` (`+327.71 MB/min`) | `330.52 → 1,426.22 MB` | `910.57 MB` | `291.21 MB` | `161 → 254` | `2,471 → 5,736` | `0` | **LOẠI KHỎI BASELINE (giữ bằng chứng pháp y)** — xem Mục 2. |
| **2. Media `1080p` Rapid Seek-Loop (36 vòng)** | `180.1s` | `1 util (pid=8608)` | `4.02* → 223.73 MB` *(sau nạp `T=30s`: `229.44 → 223.73 MB`)* | **`-5.71 MB` từ `T=30s→180s`** (`peak=230.64 MB`) | `150.36 → 97.09 MB` (`T=30→180s`) | `110.12 MB` | `72.97 MB` (phẳng) | `33 → 30` | `718 → 716` | `0` | **Tài nguyên phẳng, `errors=0`, `underruns=8` phẳng** — nhưng **nút thắt readback CPU: `dropped=3369/5250 (64.2%)`, `p95_drift=956.1ms`**. |
| **3. Mixed Workload (Multi-Origin + Video + 33 `PostMessage`)** | `180.3s` | `7 → 8`\* | `418.70 → 539.80 MB` | `+121.10 MB` (`+40.37 MB/min`) | `430.20 → 396.98 MB` (`-33.22 MB`) | `158.59 MB` | `160.90 MB` (`152.94 MB` cuối) | `199 → 194` | `3,221 → 3,684` | `0` | **`PARTIAL / CÓ GIẢI THÍCH`** — nhiễm tab `youtube.com` từ `session.cfg` do Run 1 để lại. |

*\*Ghi chú:* `start_priv_mb=4.02 MB` ở `soak_media_1080p_180s.txt` là trước khi nạp bộ giải mã WMF; trong suốt `T=30s..180s` (30 vòng seek-loop) bộ nhớ hoàn toàn phẳng (`223.22–230.64 MB`).

---

## 2. Phân tích pháp y Run 1 (`soak_idle_180s_run1_evidence.txt`)

- **Hiện tượng:** Trong Run 1 (không bật `--private`), `priv` tăng từ `377.25 → 1,360.37 MB` (`procs 6 → 10`, xuất hiện thêm `media(pid=15000)` và 2 renderer nặng `404.3 MB` + `216.6 MB`).
- **Nguyên nhân gốc đã xác minh:** Cửa sổ hiển thị đã nhận thao tác duyệt web tương tác thật trong lúc chạy — tệp `%LOCALAPPDATA%\HelixBrowser\Default\history.tsv` ghi nhận tìm kiếm DuckDuckGo `"son tung mtp"`, DuckDuckGo Images, ảnh JPEG, và `youtube.com`, đồng thời lưu `youtube.com` vào `session.cfg`.
- **Xử lý minh bạch:**
  1. Giữ nguyên tệp [soak_idle_180s_run1_evidence.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/soak_idle_180s_run1_evidence.txt) làm bằng chứng (không xóa bỏ dữ liệu bất thường).
  2. Chạy lại **Run 2 sạch với `--private`** ([soak_idle_180s.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/soak_idle_180s.txt)): kết quả **`358.85 → 321.34 MB (-37.51 MB)`**, **`WS 322.57 → 223.89 MB (-98.68 MB)`**, **`WS Priv 111.73 → 13.04 MB`**, `BOTTLES_COUNT=7` (không phát sinh mới).
  3. Giải thích thêm ảnh hưởng dây chuyền sang **Soak 3 (Mixed)**: tại `T=180s` xuất hiện renderer thứ 6 (`pid=2164`, `25.3 MB`) và tăng `browser priv 260.6 → 353.1 MB` do `session.cfg` còn lưu `youtube.com` từ Run 1 (chưa cô lập `--private` khi chạy mixed).

---

## 3. Phân tích chi tiết mốc thời gian `T=0/60/120/180s`

### 3.1. Idle Multi-Origin Run 2 (`--private`, 5 origin)
- `T=0s` (`0.6s`): `priv=358.85 MB`, `ws=322.57 MB`, `ws_priv=111.73 MB`, `gpu=146.39 MB`, `threads=161`, `handles=2463`.
- `T=60s` (`60.8s`): `priv=341.28 MB`, `ws=295.60 MB`, `ws_priv=84.75 MB`, `gpu=146.39 MB`, `threads=143`, `handles=2454`.
- `T=120s` (`120.6s`): `priv=321.33 MB`, `ws=232.21 MB`, `ws_priv=21.37 MB`, `gpu=129.39 MB`, `threads=141`, `handles=2450`.
- `T=180s` (`180.8s`): `priv=321.34 MB`, `ws=223.89 MB`, `ws_priv=13.04 MB`, `gpu=129.39 MB`, `threads=137`, `handles=2444`.
- **Nhận xét:** Trình duyệt đạt trạng thái cân bằng ổn định hoàn toàn sau `T=120s` (`321.33` → `321.34 MB`, lệch `0.01 MB`), số thread giảm `24`, số handle giảm `19`.

### 3.2. Media `1080p` Seek-Loop (`sample_1080p.mp4`, 36 vòng × 5s)
- `T=30s`: `priv=229.44 MB`, `ws=150.36 MB`, `decoded=750`, `dropped=407`, `underruns=8`, `p95=910.1ms`, `loops=6`.
- `T=60s`: `priv=229.86 MB`, `ws=150.80 MB`, `decoded=1650`, `dropped=1003`, `underruns=8`, `p95=937.1ms`, `loops=12`.
- `T=90s`: `priv=230.64 MB`, `ws=151.44 MB`, `decoded=2550`, `dropped=1623`, `underruns=8`, `p95=952.5ms`, `loops=18`.
- `T=120s`: `priv=223.22 MB`, `ws=151.42 MB`, `decoded=3450`, `dropped=2230`, `underruns=8`, `p95=957.1ms`, `loops=24`.
- `T=150s`: `priv=223.67 MB`, `ws=127.14 MB`, `decoded=4350`, `dropped=2767`, `underruns=8`, `p95=955.6ms`, `loops=30`.
- `T=180s`: `priv=223.73 MB`, `ws=97.09 MB`, `decoded=5250`, `dropped=3369`, `underruns=8`, `p95=956.1ms`, `loops=36`.
- **Nhận xét:** Không có crash, không tăng `underruns` (`8` phẳng suốt 150s), không tăng `GPU Ded` (`72.97 MB` phẳng). Tỷ lệ rớt khung hình cao (`64.2%`) phản ánh trung thực giới hạn của **đường đọc CPU BGRA8 qua Named Pipe trong `media_benchmark` khi seek dồn dập mỗi 5s** — trái ngược đường GUI zero-copy (`cpu_readback_frames=0`).

### 3.3. Mixed Workload (`33` `PostMessage` chỉ gửi vào HWND riêng)
- `T=0s`: `procs=7`, `priv=418.70 MB`, `ws=430.20 MB`, `ws_priv=158.59 MB`, `gpu=132.40 MB`, `threads=199`, `handles=3221`.
- `T=60s`: `procs=7`, `priv=407.20 MB`, `ws=435.20 MB`, `ws_priv=157.09 MB`, `gpu=132.40 MB`, `threads=172`, `handles=3193`.
- `T=120s`: `procs=7`, `priv=454.96 MB`, `ws=309.33 MB`, `ws_priv=29.04 MB`, `gpu=160.90 MB`, `threads=170`, `handles=3195`.
- `T=180s`: `procs=8`, `priv=539.80 MB`, `ws=396.98 MB`, `ws_priv=76.76 MB`, `gpu=152.94 MB`, `threads=194`, `handles=3684`.
- **Nhận xét:** Media utility giữ nguyên **`92.1 MB Priv`** suốt `60s..180s` (`ws_priv=2.1–3.0 MB`); 5 renderer cục bộ ổn định tuyệt đối (`13.3–14.5 MB` mỗi renderer). Tăng `priv` cuối kỳ chủ yếu ở browser + renderer thứ 6 (`pid=2164`) do `session.cfg` nhiễm từ Run 1. **Nên chạy lại Soak Mixed ở Phase kế tiếp với `--private --user-data-dir <temp>` sạch để xác lập baseline không nhiễm chéo.**

---

## 4. Độ ổn định >180 giây

- **Trạng thái:** **`NOT_TESTED`**.
- **Lý do:** Chính sách Phase 16 giới hạn toàn bộ 3 soak ở đúng `180 giây` để kiểm chứng lặp lại trên máy chủ `8 GB RAM`. Cần bổ sung bài soak dài (`30 phút` / `2 giờ`) với profile sạch trước khi tuyên bố sẵn sàng phát hành rộng rãi (GA).
