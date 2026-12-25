# So sánh Công bằng Helix Release vs Brave Stable `159.1.101.68` — Phase 14.1

- **Ngày thực thi:** 2026-12-25
- **Môi trường:** Windows 11 25H2 Pro x64 · i5-12500H · 8 GB DDR4-3200 · RTX 3050 Laptop 4 GB / Intel UHD
- **Nguồn dữ liệu thô:** `docs/phase-14.1/data/helix_vs_brave_tree.txt` (`task-6025`)

---

## 1. Điều kiện So sánh Công bằng (Fair Methodology)
- **Phiên bản đối chiếu:** **Brave Stable `159.1.101.68`** (`C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe`).
- **Profile Brave cô lập hoàn toàn:** `--user-data-dir=<temp>` mới tinh, `--no-first-run`, `--disable-extensions`, `--disable-sync`, `--disable-background-networking`, `--autoplay-policy=no-user-gesture-required`. Chỉ tắt đúng PID cây tiến trình do script tạo ra (không đụng trình duyệt Brave của người dùng `pid=10216`).
- **Cùng fixture hợp pháp qua HTTP cục bộ (`127.0.0.1`):** `web_480p.mp4` (`60,865 B`, `854×480`, `H.264+AAC`, `2.0 s` `<video autoplay muted loop>`).
- **Cùng phép đếm cây tiến trình (`Get-FullTree`):** cộng toàn bộ Browser + GPU + Renderer + Utility/Network/Storage/Media của từng trình duyệt.

---

## 2. Kết quả So sánh Trực tiếp (Release `thin-LTO` vs Brave Stable)

| Kịch bản | Trình duyệt | Số process | Private Bytes (MB) | Working Set (MB) | Threads | Handles | Chênh lệch Priv so với Brave | Chênh lệch WS so với Brave |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| **`about:blank` (idle)** | **Helix** *(Media=0 MB)* | **`3`** | **`190.52`** | **`152.17`** | **`78`** | **`1,249`** | **`-29.14 MB (-13.3%)`** | **`-220.74 MB (-59.2%)`** |
| **`about:blank` (idle)** | Brave `159.1.101.68` | `7` | `219.66` | `372.91` | `178` | `3,538` | baseline | baseline |
| **`1 tab 480p` HTTP** | **Helix** *(media=`102.2 MB`)* | **`4`** | **`297.54`** | **`266.89`** | **`117`** | **`2,182`** | **`-8.32 MB (-2.7%)`** | **`-243.89 MB (-47.7%)`** |
| **`1 tab 480p` HTTP** | Brave `159.1.101.68` | `8` | `305.86` | `510.78` | `203` | `4,103` | baseline | baseline |
| **`10 tab` idle (tham chiếu)** | Helix *(Media=0 MB)* | `12` | `308.62` | `460.79` | `258` | `4,048` | — | — |
| **`10 idle + 1 video 480p`** | Helix *(media=`102.8 MB`)* | `14` | `431.29` | `609.69` | `318` | `5,294` | — | — |

### Phân rã chi tiết từng tiến trình (`1 tab 480p HTTP`)
- **Helix (`4 procs`):**
  - `browser(pid=19940)`: `177.7 MB Priv / 111.5 MB WS`
  - `browser-helper(pid=20204)`: `2.8 MB Priv / 14.6 MB WS`
  - `renderer AppContainer(pid=20744)`: `14.8 MB Priv / 37.3 MB WS`
  - `media Low-IL(pid=19076)`: `102.2 MB Priv / 103.5 MB WS`
- **Brave `159.1.101.68` (`8 procs`):**
  - `browser(pid=11844)`: `45.6 MB Priv / 146.2 MB WS`
  - `crashpad(pid=22076)`: `3.3 MB Priv / 11.9 MB WS`
  - `gpu-process(pid=17212)`: `186.0 MB Priv / 173.6 MB WS` *(tăng từ `119.5 MB` ở idle → **`+66.5 MB`** cho video)*
  - `network utility(pid=13356)`: `12.9 MB Priv / 42.9 MB WS`
  - `storage utility(pid=12088)`: `9.1 MB Priv / 22.9 MB WS`
  - `audio/other utility(pid=21428)`: `8.9 MB Priv / 23.5 MB WS`
  - `renderer x2(pid=20968,8708)`: `18.3 + 21.6 = 39.9 MB Priv / 89.8 MB WS`

---

## 3. Phân tích Công bằng (Điểm mạnh & Điểm yếu Thực tế)

### Điểm mạnh đã chứng minh của Helix
- Nhẹ hơn Brave Stable ở cả Private Bytes (`-13.3%` idle, `-2.7%` phát 480p) lẫn Working Set (`-59.2%` idle, `-47.7%` phát 480p).
- Số process, thread (`-42%` đến `-56%`) và handle (`-47%` đến `-65%`) thấp hơn rõ rệt.
- Lazy spawn giữ Media Utility = **`0 MB`** khi không phát media (`about:blank`, `10 tab`).

### Hạn chế / Chênh lệch điều kiện (Bắt buộc ghi nhận)
1. **Helix chạy `--headless`**, còn Brave mở cửa sổ GUI đầy đủ (tốn thêm bộ nhớ GPU/swapchain compositor của Brave).
2. **Chi phí tăng thêm khi phát 480p (delta từ idle):**
   - **Helix:** `+107.02 MB Priv` (`190.52 → 297.54 MB`), chủ yếu vì tiến trình WMF Media Utility mới tốn `102.2 MB Priv` (nhiều buffer CPU RGB32 + runtime COM/DXVA riêng).
   - **Brave:** `+86.20 MB Priv` (`219.66 → 305.86 MB`), do GPU process có sẵn được tái sử dụng (`+66.5 MB`).
3. **Tương thích web:** Brave có sẵn MSE/EME/AV1/zero-copy/wide codec support và sandbox hoàn thiện hơn; Helix hiện mới xác minh `H.264+AAC MP4`, `WAV`, `MP3` và chưa có zero-copy.
4. **Hành động Phase 14.2:** Giảm delta media `+107 MB` bằng zero-copy `NV12` DXGI shared handle và tái sử dụng GPU surfaces.
