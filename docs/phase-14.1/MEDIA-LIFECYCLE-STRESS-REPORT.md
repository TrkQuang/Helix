# Báo cáo Kiểm thử Sức bền Vòng đời 100 Chu kỳ & Crash Recovery (Phase 14.1)

- **Ngày thực thi:** 2026-12-25
- **Nhánh:** `feature/phase-14.1-media-hardening` @ `7e16f37`
- **Tệp kiểm thử:** `crates/helix-servo-shell/tests/media_lifecycle_stress.rs`

---

## 1. Kiểm thử 100 Chu kỳ Đầy đủ (`create → push → EOF → play → frame → pause → seek → play → stop → drop`)

- **Fixture:** `480p H.264+AAC MP4` (`854×480`, `30 fps`, `0.5 s`, sinh hợp pháp bằng `generate_test_mp4`).
- **Warm-up:** 5 chu kỳ trước khi chốt baseline.
- **Chế độ build kiểm thử:** Debug MSVC (lưu ý: bộ nhớ và thời gian thực thi Release `thin-LTO` được ghi tách biệt ở Mục 3 và `MEDIA-RELEASE-BENCHMARK.md`).
- **PID utility ban đầu:** `5652` (Low IL `0x1000`, `TokenIsRestricted=true`, `in_job_object=true`).

| Chu kỳ | Utility PID | Private Bytes (MB) | Working Set (MB) | Thời gian tích lũy (s) |
|---:|---:|---:|---:|---:|
| Baseline *(sau 5 warm-up)* | `5652` | `85.98` | `75.84` | `0.0` |
| `10 / 100` | `5652` | `118.34` | `101.45` | `1.9` |
| `20 / 100` | `5652` | `102.79` | `94.70` | `7.3` |
| `30 / 100` | `5652` | `100.30` | `89.77` | `13.7` |
| `40 / 100` | `5652` | `91.62` | `83.51` | `20.1` |
| `50 / 100` | `5652` | `120.62` | `99.68` | `31.0` |
| `60 / 100` | `5652` | `154.97` | `107.74` | `36.6` |
| `70 / 100` | `5652` | `169.28` | `116.31` | `41.7` |
| `80 / 100` | `5652` | `110.95` | `86.47` | `50.9` |
| `90 / 100` | `5652` | `111.37` | `95.96` | `62.7` |
| `100 / 100` | `5652` | `157.16` | `101.21` | `67.0` |
| **Sau khi dừng 300 ms** | `5652` | **`136.22`** | **`101.05`** | `67.3` |

### Phân tích trung thực về dao động Private Bytes
- Private Bytes **không** tăng tuyến tính vô hạn (dao động xuống `91.62 MB` ở chu kỳ 40, lên `169.28 MB` ở chu kỳ 70, giảm về `110.95 MB` ở chu kỳ 80, kết thúc ở `136.22 MB`, Working Set chỉ `+25.21 MB` từ `75.84 MB → 101.05 MB`).
- Mức tăng cuối cùng **`+50.24 MB`** nằm dưới ngưỡng guard `64 MB`, **nhưng** cần ghi nhận đây là vùng cần tối ưu/theo dõi (giả thuyết: bộ đệm *staging pool* nội bộ của driver D3D11/DXVA và cache MFT do Windows giữ lại sau nhiều lần tạo/hủy `IMFSourceReader`).
- `PID` giữ nguyên `5652` qua đủ 100 chu kỳ (**0 crash, 0 deadlock**).

---

## 2. Crash Recovery Giữa Chừng & Bảo Toàn Sandbox Low-IL
Sau chu kỳ 100, test tạo 1 player đang phát thực tế rồi gọi `terminate_utility_for_test()`:
```text
CRASH_RECOVERY_OK dead_pid=5652 new_pid=3916 il=0x1000 restricted=true in_job=true crashes=1
```
- **PID cũ:** `5652` (bị kill cưỡng bức giữa lúc phát).
- **PID mới tự respawn:** `3916` (kiểm chứng vẫn giữ đủ `il=0x1000`, `restricted=true`, `in_job=true`).
- **Tắt sạch sau test:** `broker.stats().running == false`, `LEFTOVER=0`.

---

## 3. Kết quả Continuous Soak 5 Phút (300 s, Release `thin-LTO`)

Nguồn dữ liệu thô: `docs/phase-14.1/data/media_soak_300s_release.txt` (`480p H.264+AAC MP4`, `pid=15804`, `31 loops`).

| Thời gian (s) | Util Priv (MB) | Util WS (MB) | CPU % | Loops |
|---:|---:|---:|---:|---:|
| `30` | `123.80` | `102.42` | `7.4` | `3` |
| `60` | `124.66` | `104.82` | `6.9` | `6` |
| `90` | `125.16` | `105.36` | `8.6` | `10` |
| `120` | `125.56` | `105.80` | `6.8` | `13` |
| `150` | `125.80` | `106.11` | `8.3` | `16` |
| `180` | `126.14` | `106.50` | `9.2` | `19` |
| `210` | `126.14` | `106.50` | `6.8` | `22` |
| `240` | `126.14` | `106.50` | `7.8` | `25` |
| `270` | `126.02` | `66.41` | `8.7` | `28` |
| `300` | **`126.08`** | **`61.47`** | **`8.1`** | **`31`** |

- **Độ ổn định RAM:** Tuyệt vời — từ giây `30 → 300`, Private Bytes chỉ tăng **`+2.28 MB`** và đi ngang hoàn toàn (`126.14 → 126.14 → 126.14 → 126.02 → 126.08 MB`)!
- **Độ ổn định CPU & PID:** CPU đều **`6.8% – 9.2%`**, `start_pid=15804 end_pid=15804`, tắt sạch `SOAK_CLEAN_SHUTDOWN running=false`.
- **Phát hiện bug A/V sync khi loop bằng `Seek(0.0)`:** Chi tiết đầy đủ tại `MEDIA-AV-SYNC-REPORT.md` (`BUG-14.1-SYNC-01`).

---

## 4. Xác nhận Cưỡng chế Trần Bộ nhớ Job Object `512 MiB` (`WORKLOAD_5_MIXED`)
Trong benchmark Release (`media_benchmark_release.txt`), khi mở đồng thời **5 luồng video hỗn hợp** (`1×1080p + 2×720p + 2×480p`) trên **1** tiến trình Media Utility Low-IL:
- Bộ nhớ chạm đúng trần cứng **`peak_priv = 511.75 MB`**.
- Utility Process báo `memory allocation of 1639680 bytes failed` (không thể vượt trần `512 MiB` để làm treo hệ thống).
- Ngay sau đó, `WORKLOAD_10_CYCLES` **tự động respawn** một tiến trình Low-IL mới và hạ về **`83.68 MB` Private Bytes**, `BENCH_CLEAN_SHUTDOWN running=false`.
