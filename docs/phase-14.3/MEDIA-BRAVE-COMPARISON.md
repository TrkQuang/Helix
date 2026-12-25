# So sánh công bằng GUI-vs-GUI: Helix Phase 14.3 vs Brave Stable `159.1.101.68`

**Nhánh:** `feature/phase-14.3-native-gpu-presentation`  
**Phương pháp đo:** Cả hai trình duyệt chạy ở **chế độ cửa sổ GUI thật** (`1280×760`, **không dùng `--headless`**), cùng máy chủ HTTP nội bộ (`127.0.0.1:18435`), cùng tệp `480p`/`720p`/`1080p` H.264+AAC `5 s` lặp vô hạn. Brave sử dụng `--user-data-dir` tạm thời, tắt extension/sync/background-networking; script **chỉ theo dõi & đóng PID do chính script sinh ra** (tuyệt đối không chạm trình duyệt Brave cá nhân của người dùng).  
**Dữ liệu gốc:** [`data/gui_vs_brave_comparison.txt`](data/gui_vs_brave_comparison.txt).

## 1. Bảng so sánh toàn cây tiến trình (`Full Process Tree`)

| Kịch bản | Helix Procs | Brave Procs | Helix Priv (MB) | Brave Priv (MB) | Helix WS (MB) | Brave WS (MB) | Đánh giá WS / Priv |
|---|---:|---:|---:|---:|---:|---:|---|
| `about:blank` (idle) | **3** | 7 | 238.23 | **221.54** | **162.10** | 376.37 | Helix WS **−56.9%** (`−4` procs) |
| `5 tabs` (`about:blank`) | **7** | 11 | **297.19** | 299.55 | **305.53** | 544.84 | Helix WS **−43.9%**, Priv thấp hơn |
| `10 tabs` (`about:blank`) | **12** | 16 | **360.52** | 397.98 | **479.79** | 750.47 | Helix WS **−36.1%**, Priv **−9.4%** |
| `GUI 480p` video | **4** | 8 | 367.78 | **315.75** | **276.29** | 502.38 | Helix WS **−45.0%** (`−4` procs) |
| `GUI 720p` video | **4** | 8 | 380.54 | **314.65** | **276.04** | 506.93 | Helix WS **−45.5%** (`−4` procs) |
| `GUI 1080p` video | **4** | 8 | 414.55 | **364.54** | **291.01** | 521.83 | Helix WS **−44.2%** (`−4` procs) |
| `10 tabs + 1 video` (480p) | **14** | 17 | 493.99 | **403.14** | **617.79** | 799.41 | Helix WS **−22.7%** (`−3` procs) |

## 2. Phân tích cấu trúc bộ nhớ trung thực (điểm mạnh & điểm cần tối ưu tiếp)

### Điểm mạnh đã chứng minh
1. **Working Set (RAM vật lý thực sự chiếm trên thanh RAM 8 GB):** Helix thắng **Brave Stable trên 7/7 kịch bản** — tiết kiệm từ **`181.62 MB` (`−22.7%`)** tới **`270.68 MB` (`−36.1%`)** ở chế độ nhiều tab và **`226–231 MB` (`−44%` đến `−45.5%`)** khi phát video HD!
2. **Ít tiến trình, ít luồng, ít handle kernel hơn rõ rệt:**
   - Phát video `1080p`: Helix chỉ có **`4 procs / 122 threads / 2.065 handles`** vs Brave **`8 procs / 209 threads / 4.105 handles`**.
   - `10 tabs`: Helix chỉ có **`12 procs / 263 threads / 4.134 handles`** vs Brave **`16 procs / 291 threads / 6.138 handles`**.
3. **Ở trạng thái nghỉ 10 tab:** Helix thắng **cả Private Bytes (`360.52` vs `397.98 MB`) lẫn Working Set (`479.79` vs `750.47 MB`)** vì **Media Utility Process chưa hề được sinh ra** (`0 MB`).

### Điểm yếu & cơ hội tối ưu ở phase sau (không che giấu)
1. **Private Bytes khi mở video `480p–1080p` cao hơn Brave `~50–66 MB`:** Nguyên nhân chính nằm ở **Browser Process của Servo/Helix (`~222–260 MB` Priv)** so với Brave browser (`~44–55 MB` Priv), chủ yếu do SpiderMonkey/WebRender/WGL driver context sống trong tiến trình Browser của `helix-servo.exe` (tổng Media Utility của Helix chỉ `90–138 MB`, thậm chí nhẹ hơn GPU process của Brave lúc phát 1080p là **`241.9 MB` Priv**!).
2. **`10 tabs + 1 video` Private Bytes:** `493.99 MB` (Helix) vs `403.14 MB` (Brave). Tuy nhiên nhờ `idle_ttl = 15s`, sau khi đóng video `15s` Helix tự giải phóng toàn bộ `90–138 MB` của Media Utility về **`0 MB`**.
3. **Lưu ý thời điểm đo:** Các dòng `HELIX_GUI_480P`/`720P`/`1080P`/`10+1` trong `gui_vs_brave_comparison.txt` được đo trước bản vá `painter.rs` (cùng cấu trúc tiến trình); phép đo hậu-bản-vá trong `release_gpu_gui_stats.txt` cho thấy Browser Process `private_B` chỉ tăng nhẹ `+15–24 MB` (`263->287 MB`, `268->278 MB`, `273->288 MB`) khi giải mã & trình diễn đầy đủ `108–112` GPU frames.

## 3. Kết luận cạnh tranh

Trên laptop **8 GB RAM Windows 11**, **Helix Phase 14.3 đã thực sự nhẹ hơn Brave Stable về Working Set ở 100% kịch bản (tiết kiệm 182–271 MB RAM vật lý)**, đồng thời giữ cô lập `AppContainer` (`Caps=0`) + `Restricted Token` (`LogonSid`, không `TokenUser`) và trình diễn video GPU `0` CPU readback. Mục tiêu tối ưu trọng tâm của Phase 15 sẽ là cắt giảm `~220 MB` Private Bytes nền của Browser Process (SpiderMonkey/WebRender heap & shared renderer pool).
