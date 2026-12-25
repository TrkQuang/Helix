# So sánh Công bằng Helix Release (`thin-LTO`) vs Brave Stable `159.1.101.68` — Phase 14.2

- **Ngày thực thi:** 2026-12-25
- **Nhánh:** `feature/phase-14.2-zero-copy-media`
- **Môi trường:** Windows 11 25H2 Pro x64 · Intel Core i5-12500H · 8 GB DDR4-3200 (single-channel) · NVIDIA GeForce RTX 3050 Laptop 4 GB / Intel UHD Graphics · NVMe SSD
- **Nguồn dữ liệu thô:** `docs/phase-14.2/data/helix_vs_brave_tree.txt`

---

## 1. Phương pháp So sánh Công bằng (Fair Methodology)
- **Phiên bản đối chiếu:** **Brave Stable `159.1.101.68`** (`C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe`).
- **Profile Brave cô lập hoàn toàn:** tạo thư mục tạm mới (`--user-data-dir`), `--no-first-run`, `--disable-extensions`, `--disable-sync`, `--disable-background-networking`, `--autoplay-policy=no-user-gesture-required`. Chỉ dừng đúng cây PID do benchmark khởi chạy; **không** tác động tới trình duyệt Brave đang mở của người dùng.
- **Cùng fixture hợp pháp qua HTTP nội bộ (`127.0.0.1:18422`):** `sample_480p.mp4` (`854×480`, `H.264+AAC`, `2.5 s`, `<video autoplay muted loop playsinline>`).
- **Cùng phép đo toàn cây tiến trình (`Get-FullTree`):** ép kiểu `[int]` khi duyệt `ParentProcessId` (loại bỏ lỗi `UInt32`/`Int32`), cộng toàn bộ `Browser + GPU + Renderer + Utility/Media`.
- **Dọn dẹp sau đo:** `LEFTOVER_HELIX = 0`.

---

## 2. Kết quả So sánh Trực tiếp (Release `thin-LTO` vs Brave Stable)

| Kịch bản | Trình duyệt | Số process | Private Bytes (MB) | Working Set (MB) | Threads | Handles | Chênh lệch Priv so với Brave | Chênh lệch WS so với Brave |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| **`about:blank` (idle)** | **Helix 14.2** *(Media=0 MB)* | **`3`** | **`132.39`** | **`146.58`** | **`78`** | **`1,249`** | **`-91.00 MB (-40.7%)`** | **`-229.19 MB (-61.0%)`** |
| **`about:blank` (idle)** | Brave `159.1.101.68` | `7` | `223.39` | `375.77` | `179` | `3,551` | baseline | baseline |
| **`1 tab 480p` HTTP** | **Helix 14.2** *(media=`104.7 MB`)* | **`4`** | **`301.45`** | **`268.48`** | **`117`** | **`2,229`** | **`-26.92 MB (-8.2%)`** | **`-222.22 MB (-45.3%)`** |
| **`1 tab 480p` HTTP** | Brave `159.1.101.68` | `8` | `328.37` | `490.70` | `202` | `4,080` | baseline | baseline |
| **`10 tab` idle (tham chiếu)** | Helix 14.2 *(Media=0 MB)* | `12` | `309.60` | `460.93` | `258` | `4,048` | — | — |
| **`10 idle + 1 video 480p`** | Helix 14.2 *(media=`104.4 MB`)* | `14` | `432.29` | `613.17` | `317` | `5,338` | — | — |

### So sánh Tiến bộ Nội bộ: Phase 14.1 → Phase 14.2 (Helix Release)
| Kịch bản | Phase 14.1 Priv / WS (MB) | Phase 14.2 Priv / WS (MB) | Ghi chú |
|---|---:|---:|---|
| `about:blank` (idle) | `190.52` / `152.17` | **`132.39` / `146.58`** | Nhẹ hơn `58.13 MB Priv` (Browser idle ổn định hơn trong lượt đo `t=4s`) |
| `1 tab 480p` HTTP | `297.54` / `266.89` | `301.45` / `268.48` | Gần tương đương (`+3.91 MB Priv`, cùng ~`104.7 MB` utility Low-IL) |
| `10 tab` idle | `308.62` / `460.79` | `309.60` / `460.93` | Gần tương đương (`Media = 0 MB` nhờ lazy spawn) |
| `10 idle + 1 video` | `431.29` / `609.69` | `432.29` / `613.17` | Gần tương đương (`media = 104.4 MB`) |

---

## 3. Phân rã Chi tiết Từng Tiến trình (`1 tab 480p HTTP`)

### Helix 14.2 (`4 procs`, `301.45 MB Priv`, `268.48 MB WS`)
- `browser (pid=18356)`: `179.2 MB Priv` / `110.8 MB WS`
- `browser helper (pid=18648)`: `2.7 MB Priv` / `14.6 MB WS`
- `renderer AppContainer (pid=20396)`: `14.8 MB Priv` / `37.4 MB WS`
- `media Low-IL (pid=19916)`: `104.7 MB Priv` / `105.6 MB WS`

### Brave `159.1.101.68` (`8 procs`, `328.37 MB Priv`, `490.70 MB WS`)
- `browser (pid=6680)`: `44.8 MB Priv` / `141.2 MB WS`
- `crashpad (pid=18400)`: `3.2 MB Priv` / `11.6 MB WS`
- `gpu-process (pid=12396)`: `213.4 MB Priv` / `165.7 MB WS` *(tăng từ `120.8 MB` ở idle → **`+92.6 MB`** khi phát video)*
- `network utility (pid=19956)`: `12.4 MB Priv` / `38.2 MB WS`
- `storage utility (pid=11028)`: `9.1 MB Priv` / `23.0 MB WS`
- `audio/media utility (pid=17060)`: `9.3 MB Priv` / `23.9 MB WS`
- `renderer ×2 (pid=6368, 14108)`: `21.5 + 14.6 = 36.1 MB Priv` / `87.1 MB WS`

---

## 4. Đánh giá Khách quan & Giới hạn Điều kiện So sánh

### Điểm mạnh đã chứng minh của Helix
- Thấp hơn Brave Stable ở cả Private Bytes (`-40.7%` idle, `-8.2%` phát `480p`) lẫn Working Set (`-61.0%` idle, `-45.3%` phát `480p`).
- Ít tiến trình hơn một nửa (`3–4` vs `7–8`), giảm `-35%` đến `-56%` threads và `-37%` đến `-65%` handles.
- Khi **không** có video, lazy spawn giữ tiến trình Media Utility ở mức **`0 MB`**.

### Điểm yếu & Khác biệt Điều kiện (Bắt buộc Ghi nhận)
1. **Helix chạy `--headless`**, trong khi Brave mở cửa sổ GUI thực (tốn thêm bộ nhớ swapchain / GPU compositor của Chromium).
2. **Chi phí tăng thêm (delta) khi phát 1 video `480p`:**
   - **Helix:** `+169.06 MB Priv` (`132.39 → 301.45 MB`), bao gồm `browser` ổn định tăng `117.1 → 179.2 MB` và tiến trình Media Utility mới `104.7 MB`.
   - **Brave:** `+104.98 MB Priv` (`223.39 → 328.37 MB`), tận dụng tiến trình GPU có sẵn (`+92.6 MB`).
   - Lý do: Helix **chưa nối zero-copy vào WebRender** (`G6 = BLOCKED`) nên vẫn mang cả `SoftwareRenderingContext` lẫn đường copy CPU `BGRA8`.
3. **Khác biệt tính năng nền tảng web:** Brave đã hỗ trợ đầy đủ MSE/EME/VP9/AV1/zero-copy compositor và cô lập sandbox sâu hơn (`AppContainer` / LPAC cho cả utility). Helix hiện xác minh đầy đủ `H.264+AAC MP4`, `WAV`, `MP3` qua WMF; chưa có WebM/AV1 mặc định hoặc zero-copy WebRender.
4. **Cơ hội tối ưu lớn nhất (Phase 14.3):** Khi chuyển `engine.rs` sang ANGLE D3D11 + nối `HelixMediaExternalImages` (`NV12` NT handle), delta phát video kỳ vọng giảm đáng kể do bỏ bộ đệm CPU `BGRA8` ở cả Utility lẫn Browser.
