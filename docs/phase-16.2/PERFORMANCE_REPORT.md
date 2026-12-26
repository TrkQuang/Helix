# Báo cáo Hiệu năng & So sánh Công bằng với Brave Stable (`PERFORMANCE_REPORT`) — Phase 16.2

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Mốc mã nguồn:** `9139e46` (`helix-servo.exe = 123,288,064 B`, `thin-LTO`, `media_benchmark.exe = 725,504 B`)
- **Đối thủ so sánh:** `Brave Stable` (`C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe`, hồ sơ tạm cô lập riêng — **không** chạm hồ sơ cá nhân)
- **Thời điểm đo:** `2026-12-26T16:57:52Z`
- **Bằng chứng nguồn:**
  - [bench_a_to_m.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/bench_a_to_m.txt) & [bench_a_to_m.json](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/bench_a_to_m.json)
  - [media_1080p_after.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/media_1080p_after.txt)
  - [release_build_dumpbin.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/release_build_dumpbin.txt)

---

## 1. Kích thước Binary & Chi phí Bản dựng Release (`thin-LTO`)

| Thành phần | Phase 16 Shields | Phase 16.1 (`e8b34d0`) | Phase 16.2 (`9139e46`) | Chênh lệch vs Shields |
|---|---:|---:|---:|---:|
| **`helix-servo.exe`** | `118,417,408 B` | `119,005,696 B` | **`123,288,064 B`** | **`+4,870,656 B` (`+4.65 MiB`)** |
| **`media_benchmark.exe`** | — | — | **`725,504 B`** | — |
| **Thời gian build release** | — | — | `14m 39s` (+ `25.55s` bin) | `RELEASE_BUILD_EXIT=0` |
| **DLL cấm (`FORBIDDEN_DLL_HITS`)** | `0` | `0` | **`0`** | Chỉ `imm32.dll` + DLL hệ thống |

*(So với Phase 16.1 `119,005,696 B`, Phase 16.2 tăng `+4,282,368 B` / `+4.08 MiB`, chủ yếu từ `servo-devtools`, `jiff`, `devtools.rs`, `downloads.rs`, `scrollbar.rs`, `ime.rs`.)*

---

## 2. Ma trận So sánh Helix vs Brave Stable (Kịch bản `A–M`)

*Lưu ý minh bạch:* Trong [bench_a_to_m.json](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/bench_a_to_m.json), cả Helix và Brave đều có `exit_code: 1` do harness đóng tiến trình cưỡng bức sau cửa sổ lấy mẫu; các chỉ số `frame_pacing_ms`, `dropped_frames`, `input_latency_ms` ghi nhận `null` trong kịch bản `A–K`. `LEFTOVER_HELIX=0`, `BOTTLES_BEFORE=7`, `BOTTLES_AFTER=7`, `BOTTLES_LEAKED=0`.

| ID | Kịch bản | Helix Procs | Helix Priv (B / MiB) | Helix WS (B / MiB) | Helix Growth (B) | Helix CPU / GPU | Brave Procs | Brave Priv (B / MiB) | Brave WS (B / MiB) | Brave Growth (B) | Brave CPU / GPU | Chênh lệch Priv (`Helix - Brave`) |
|---|---|---:|---:|---:|---:|---|---:|---:|---:|---:|---|---:|
| **`A`** | `1_blank` | `2` | `245,039,104` (`233.7`) | `160,342,016` (`152.9`) | `0` | `1.56%` / `0%` | `7` | `223,961,088` (`213.6`) | `402,890,752` (`384.2`) | `+3,072,000` | `62.35%` / `0%` | `+20.1 MiB` (WS `-231.3 MiB`) |
| **`B`** | `5_blank` | `6` | `303,288,320` (`289.2`) | `319,819,776` (`305.0`) | `-1,048,576` | `1.04%` / `0%` | `11` | `301,334,528` (`287.4`) | `575,238,144` (`548.6`) | `-1,802,240` | `33.85%` / `0%` | `+1.9 MiB` (WS `-243.6 MiB`) |
| **`C`** | `10_blank` | `11` | `375,644,160` (`358.2`) | `514,543,616` (`490.7`) | `+970,752` | `5.21%` / `2.18%` | `16` | `471,019,520` (`449.2`) | `794,681,344` (`757.9`) | `+70,922,240` | `59.46%` / `4.86%` | **`-91.0 MiB` (WS `-267.2 MiB`)** |
| **`D`** | `5_real_sites` | `8` | **`1,546,608,640` (`1,475.0`)** | `1,579,507,712` (`1,506.3`) | **`+590,934,016`** | `309.37%` / `4.17%` | `13` | `1,162,375,168` (`1,108.5`) | `1,558,577,152` (`1,486.4`) | `+284,278,784` | `320.13%` / `1.12%` | **`+366.4 MiB` (HỒI QUY)** |
| **`E`** | `10_real_sites` | `13` | **`3,291,553,792` (`3,139.1`)** | `2,539,622,400` (`2,422.0`) | **`+1,424,351,232`** | `514.02%` / `11.28%` | `19` | `1,753,665,536` (`1,672.4`) | `2,241,970,176` (`2,138.1`) | `+216,182,784` | `409.45%` / `3.99%` | **`+1,466.6 MiB` (HỒI QUY LỚN)** |
| **`F`** | `js_heavy` | `1` | `177,512,448` (`169.3`) | `120,807,424` (`115.2`) | `+8,404,992` | `6.25%` / `0.16%` | `7` | `234,688,512` (`223.8`) | `417,046,528` (`397.7`) | `-577,536` | `49.95%` / `0.02%` | **`-54.5 MiB` (WS `-282.5 MiB`)** |
| **`G`** | `long_scroll` | `1` | `196,022,272` (`186.9`) | `131,497,984` (`125.4`) | `+26,644,480` | `3.64%` / `0%` | `7` | `254,451,712` (`242.7`) | `430,362,624` (`410.4`) | `+1,499,136` | `36.4%` / `0%` | **`-55.7 MiB` (WS `-285.0 MiB`)** |
| **`H`** | `youtube_720p_local` | `4` | `686,018,560` (`654.2`) | `608,985,088` (`580.8`) | `+38,899,712` | `51.93%` / `2.86%` | `8` | `711,720,960` (`678.8`) | `898,236,416` (`856.6`) | `+226,291,712` | `110.08%` / `1.19%` | **`-24.5 MiB` (WS `-275.8 MiB`)** |
| **`I`** | `youtube_1080p_local` | `4` | `677,564,416` (`646.2`) | `598,061,056` (`570.4`) | `+149,028,864` | `181.25%` / `0.21%` | `10` | `583,024,640` (`556.0`) | `794,673,152` (`757.9`) | `+197,959,680` | `209.17%` / `0%` | `+90.2 MiB` (WS `-187.5 MiB`) |
| **`J`** | `5_tabs_plus_video` | `9` | `729,235,456` (`695.5`) | `786,857,984` (`750.4`) | `-20,291,584` | `81.19%` / `0.19%` | `15` | `690,462,720` (`658.5`) | `1,036,451,840` (`988.4`) | `+138,502,144` | `118.53%` / `0.87%` | `+37.0 MiB` (WS `-238.0 MiB`) |
| **`K`** | `10_tabs_plus_video` | `14` | `830,275,584` (`791.8`) | `1,019,068,416` (`971.9`) | `-17,694,720` | `18.71%` / `0.39%` | `18` | `652,865,536` (`622.6`) | `1,115,082,752` (`1,063.4`) | `+97,153,024` | `67.21%` / `0%` | `+169.2 MiB` (WS `-91.5 MiB`) |
| **`L`** | `devtools_open` | — | `NOT_TESTED` | `NOT_TESTED` | — | — | — | `NOT_TESTED` | `NOT_TESTED` | — | — | Yêu cầu mở F12 thủ công + đối chiếu Brave |
| **`M`** | `vietnamese_ime` | — | `NOT_TESTED` | `NOT_TESTED` | — | — | — | `NOT_TESTED` | `NOT_TESTED` | — | — | Yêu cầu gõ tiếng Việt tương tác thủ công |

---

## 3. Phân tích trung thực điểm mạnh & hồi quy bộ nhớ

### Điểm mạnh đã chứng minh
- **Ít tiến trình hơn & Working Set thấp hơn ở đa số kịch bản:** Helix dùng ít hơn Brave `4–6` tiến trình ở mọi kịch bản `A–K`, và có WS thấp hơn Brave từ `-91.5 MiB` đến `-285.0 MiB` ở `A, B, C, F, G, H, I, J, K`.
- **Thắng rõ về cả Private Bytes lẫn WS:** `C:10_blank` (`-91.0 MiB` Priv / `-267.2 MiB` WS), `F:js_heavy` (`-54.5 MiB` / `-282.5 MiB`), `G:long_scroll` (`-55.7 MiB` / `-285.0 MiB`), `H:youtube_720p_local` (`-24.5 MiB` / `-275.8 MiB`).
- **Tối ưu Media `1080p` (`180s` soak):** `dropped = 0 / 5,220` (`0.00%` vs `64.2%`), `p95_drift_ms = 25.6 ms` (vs `956.1 ms`), `end_priv_mb = 215.23 MB` (vs `223.73 MB`).

### Hồi quy bộ nhớ NGHIÊM TRỌNG trên trang web thực tế đa tab
> [!WARNING]
> **Helix sử dụng nhiều Private Bytes hơn ĐÁNG KỂ so với Brave Stable trên các trang web thực tế:**
> - **`D:5_real_sites`:** `1,546,608,640 B` (`1,475.0 MiB`) vs Brave `1,162,375,168 B` (`1,108.5 MiB`) — cao hơn **`+384,233,472 B` (`+366.4 MiB`)**, tốc độ tăng `growth = +590,934,016 B` (gấp `2.08×` Brave).
> - **`E:10_real_sites`:** `3,291,553,792 B` (`3,139.1 MiB`) vs Brave `1,753,665,536 B` (`1,672.4 MiB`) — cao hơn **`+1,537,888,256 B` (`+1,466.6 MiB`)**, tốc độ tăng `growth = +1,424,351,232 B` (gấp `6.59×` Brave), CPU `514.02%` (vs `409.45%`), GPU `11.28%` (vs `3.99%`).
> - Nguyên nhân khả dĩ cần điều tra trong Phase 16.3: mô hình mỗi origin/site giữ một tiến trình AppContainer riêng + WebRender/SpiderMonkey cache chưa được thu gọn (`js_mem_gc_compacting_enabled = false` theo upstream `#47577`), cùng ảnh decoded/DOM buffers chưa bị giải phóng ở tab nền. *(Chưa bật lại compacting GC vì bug layout upstream `#47577`.)*
> - **Mốc `>180s` soak:** **`NOT_TESTED`**.
