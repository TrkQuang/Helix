# So sánh công bằng GUI-vs-GUI: Helix Browser vs Brave Stable (`BRAVE-COMPARISON`) — Phase 15

**Nhánh:** `feature/phase-15-browser-productization`  
**Đối thủ đối chiếu:** **Brave Stable `159.1.101.68`** (chạy profile tạm `--user-data-dir`, `--no-first-run`, `--no-default-browser-check`, `--disable-extensions`, `--disable-sync`, `--disable-background-networking`, `--autoplay-policy=no-user-gesture-required`, `--window-size=1280,760`)  
**Cấu hình Helix:** Release `thin-LTO`, chế độ cửa sổ GPU gốc (`1280×760`, **không** `--headless`, `-M`, `gpu-wgl-d3d11`, RTX 3050 `luid=0xfee3`, `AppContainer` + `Low IL` media process)  
**Dữ liệu thô:** `docs/phase-15/data/gui_vs_brave_p15.txt`, `docs/phase-15/data/release_gpu_gui_p15.txt`  
**An toàn người dùng:** Tuyệt đối **không chạm hay đóng** trình duyệt Brave cá nhân của người dùng; script chỉ theo dõi và dừng đúng PID do chính script khởi tạo bằng `taskkill /PID $bp.Id /T /F` (`LEFTOVER_HELIX=0`).

---

## 1. Bảng so sánh toàn bộ kịch bản GUI (`1280×760`)

| Kịch bản | Helix Procs | Helix Priv (MB) | Helix WS (MB) | Helix Threads / Handles | Brave Procs | Brave Priv (MB) | Brave WS (MB) | Brave Threads / Handles | Chênh Priv (Helix − Brave) | Chênh WS (Helix − Brave) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `ABOUT_BLANK` | `3` | `237.48` | **`162.72`** | `83 / 1317` | `7` | **`214.27`** | `372.03` | `179 / 3530` | `+23.21 MB` (`+10.8%`) | **`-209.31 MB` (`-56.3%`)** |
| `1_BLANK_TAB` | `3` | `238.97` | **`162.88`** | `83 / 1317` | `7` | **`224.20`** | `380.54` | `179 / 3527` | `+14.77 MB` (`+6.6%`) | **`-217.66 MB` (`-57.2%`)** |
| `5_BLANK_TABS` | `7` | `296.75` | **`306.72`** | `163 / 2569` | `11` | **`287.84`** | `535.34` | `227 / 4696` | `+8.91 MB` (`+3.1%`) | **`-228.62 MB` (`-42.7%`)** |
| `10_BLANK_TABS` | `12` | **`360.25`** | **`480.55`** | `263 / 4134` | `16` | `391.03` | `756.86` | `290 / 6154` | **`-30.78 MB` (`-7.9%`)** | **`-276.31 MB` (`-36.5%`)** |
| `5_LOCAL_SITES` | `3` | `313.36` | **`181.34`** | `85 / 1443` | `11` | **`307.72`** | `589.36` | `230 / 4822` | `+5.64 MB` (`+1.8%`) | **`-408.02 MB` (`-69.2%`)** |
| `JS_HEAVY` | `3` | `279.90` | **`195.48`** | `85 / 1355` | `7` | **`246.23`** | `410.37` | `192 / 3624` | `+33.67 MB` (`+13.7%`) | **`-214.89 MB` (`-52.4%`)** |
| `GUI_1080P` (video) | `4` | `458.39` | **`337.06`** | `122 / 2074` | `8` | **`330.95`** | `512.63` | `202 / 4092` | **`+127.44 MB` (`+38.5%`)** | **`-175.57 MB` (`-34.2%`)** |
| `10_PLUS_1_VIDEO` | `14` | `493.49` | **`628.68`** | `323 / 5203` | `17` | **`438.20`** | `827.80` | `305 / 6451` | `+55.29 MB` (`+12.6%`) | **`-199.12 MB` (`-24.1%`)** |

*Ghi chú bổ sung về phân bổ tiến trình:*
- Trên `HELIX_GUI_1080P`, `browser=272.0 MB`, `media=169.8 MB`, `renderer=13.8 MB` (tổng `458.39 MB`); trên `BRAVE_GUI_1080P`, `gpu=213.9 MB`, `browser=44.6 MB`, `renderer=21.0 MB`, các `utility/child` còn lại ~`51 MB` (tổng `330.95 MB`).
- Trên `HELIX_5_LOCAL_SITES`, Helix tái dùng 1 tiến trình renderer (`procs=3`, `renderer=14.9 MB`) vì cả 5 trang cùng `127.0.0.1:18515`, trong khi Brave tách 5 renderer riêng (`procs=11`). Đây là khác biệt mô hình site-isolation/process-per-tab cần lưu ý khi diễn giải số liệu `5_LOCAL_SITES`.
- `HELIX_LIFECYCLE_CHURN` (chỉ chạy trên Helix với `--lifecycle-test`): `procs=3`, `priv=313.52 MB`, `ws=184.32 MB`, `threads=85`, `handles=1443` (chưa có đối chứng Brave tự động tương đương → `NOT_TESTED` trên Brave).

---

## 2. Đường cong bộ nhớ Idle 3 phút (`5_LOCAL_SITES`, `t = 5s → 180s`)

| Mốc thời gian | Helix Procs | Helix Priv (MB) | Helix WS (MB) | Helix Threads / Handles | Brave Procs | Brave Priv (MB) | Brave WS (MB) | Brave Threads / Handles |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `5s` | `3` | `312.74` | `182.55` | `85 / 1443` | `11` | `307.39` | `586.25` | `229 / 4798` |
| `30s` | `3` | `311.74` | `180.75` | `85 / 1443` | `11` | `344.86` | `621.34` | `225 / 4777` |
| `60s` | `3` | `311.64` | `180.75` | `82 / 1442` | `11` | `345.08` | `622.03` | `225 / 4760` |
| `90s` | `3` | `311.45` | `180.64` | `76 / 1439` | `11` | `341.10` | `621.77` | `226 / 4808` |
| `120s` | `3` | `311.45` | `180.64` | `76 / 1439` | `12` | `351.80` | `647.13` | `234 / 5051` |
| `150s` | `3` | `294.34` | `180.70` | `69 / 1429` | `11` | `340.32` | `627.24` | `238 / 4867` |
| **`180s`** | `3` | **`294.34`** | **`180.70`** | **`69 / 1429`** | `12` | **`352.29`** | **`654.04`** | **`243 / 5171`** |
| **Biến thiên `5s→180s`** | `0` | **`-18.40 MB`** (`-5.9%`) | **`-1.85 MB`** | **`-16 thr / -14 hnd`** | `+1` | **`+44.90 MB`** (`+14.6%`) | **`+67.79 MB`** | **`+14 thr / +373 hnd`** |

- Sau 3 phút idle, **Helix giải phóng `-18.40 MB` Private Bytes** (tiến trình browser giảm `294.7 → 276.6 MB`, các worker thread rỗi giảm `85 → 69`), trong khi Brave Stable tăng thêm `+44.90 MB` Private Bytes và `+67.79 MB` Working Set do dịch vụ nền/GC riêng của Chromium (dù đã tắt extensions/sync/background networking).

---

## 3. Phân tích ưu / nhược điểm trung thực (Trade-offs)

### Điểm mạnh của Helix Phase 15
1. **Working Set thấp hơn mạnh ở TẤT CẢ 8 kịch bản (`-24.1%` đến `-69.2%`):** Do ít tiến trình nền hơn (`3–14` procs so với `7–17` procs của Brave) và không có Chromium service processes phụ.
2. **Thắng cả Private Bytes lẫn Working Set ở `10_BLANK_TABS`:** `360.25 MB` vs `391.03 MB` (**`-30.78 MB`**), vì mỗi renderer trống của Helix chỉ ~`12.6–13.0 MB` Private (nhẹ hơn renderer Chromium ~`16.3–20.0 MB`).
3. **Ổn định hơn khi idle 3 phút:** `-18.40 MB` (Helix) so với `+44.90 MB` (Brave); tổng `handles` thấp hơn ~`2–3×` ở hầu hết kịch bản.

### Điểm yếu / hạn chế của Helix Phase 15 so với Brave
1. **Phát video `1080p` tốn Private Bytes hơn (`+127.44 MB`, `+38.5%`):** `458.39 MB` (Helix) vs `330.95 MB` (Brave). Nguyên nhân chính là tiến trình `browser` của Helix giữ ngữ cảnh `WebRender + Surfman` (`272.0 MB`) cộng thêm tiến trình `media` tách biệt (`169.8 MB` cho DXVA + WMF + shared textures).
2. **`browser` process nền nặng hơn Chromium:** Ở `1_BLANK_TAB`, tiến trình browser Helix chiếm `223.4 MB` Private (gồm cả `WebRender`/`GL`), trong khi browser Brave chỉ `43.7 MB` (tách GPU riêng `114.4 MB`).
3. **Tải JS nặng (`JS_HEAVY`) và `10_PLUS_1_VIDEO` cao hơn về Private:** `+33.67 MB` và `+55.29 MB`.
4. **Số `threads` ở `10_PLUS_1_VIDEO` nhỉnh hơn Brave:** `323` vs `305` (mỗi renderer Helix dùng ~`20` thread).
5. **Tính năng chưa ngang bằng Brave:** Helix chưa có `MSE`/`EME` (YouTube), `@container`, `:has()`, `crypto.subtle`, AV1 hardware/software trên host này, hay hệ sinh thái extension/Sync/DevTools hoàn chỉnh.

---

## 4. Hạn chế phương pháp đo (`KNOWN LIMITATIONS` / `NOT_TESTED`)

- **So sánh `5_LOCAL_SITES`:** Tất cả 5 trang cục bộ cùng origin `http://127.0.0.1:18515`, khiến Helix gộp 1 renderer (`procs=3`) còn Brave tạo 5 renderer (`procs=11`). Với 5 domain thực tế khác nhau, mức tiêu thụ Private/WS của Helix sẽ tăng lên theo số renderer.
- **Không đo năng lượng / FPS màn hình thật của Brave:** Chỉ đo cây tiến trình RAM/threads/handles, không can thiệp hook/debugger vào Brave.
- **Chưa chạy soak 30 phút / lặp mở đóng 100 tab GUI trên cả hai trình duyệt:** `NOT_TESTED`.
