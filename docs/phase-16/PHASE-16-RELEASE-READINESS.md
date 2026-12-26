# Đánh giá Sẵn sàng Phát hành Phase 16 (`PHASE-16-RELEASE-READINESS`) — Helix Browser

## Gói bổ sung giao diện Windows

**Chỉ dùng đánh giá nội bộ.** Bản dựng giao diện nằm ở `crates/helix-servo-shell/target/release/helix-servo.exe`. Các số đo, ảnh và giới hạn kiểm thử có trong [báo cáo UI/UX](PHASE-16-UI-UX-REPORT.md). Kho lưu trữ portable trong `dist/` và bảng hash đóng gói bên dưới thuộc lần phát hành thử trước, không đại diện cho giao diện mới. Chưa đóng gói lại, ký số hoặc xác minh trên máy sạch.

Cần kiểm tra trình đọc màn hình, chuyển màn hình khác DPI và các hệ chữ phức tạp trước khi mở rộng phạm vi sử dụng. Phải rà lại thông báo bên thứ ba cho hai gói mới trong lockfile là `clipboard-win` và `error-code` khi đóng gói. Năm mục MEDIUM của phần lõi và Shields vẫn thuộc danh sách tồn đọng. Kết luận Public Beta/GA vẫn là **NO-GO**.


- **Nhánh:** `feature/phase-16-compatibility-release` (gốc `279c9b2`, 5 commit cục bộ Wave 1: `997c3bf`, `e588da9`, `02c3f6e`, `e1ef184`, `364143f`)
- **Ngày tổng hợp:** `2026-12-26`
- **Kết luận phát hành:** **SẴN SÀNG PHÁT HÀNH THỬ NGHIỆM PORTABLE (`PREVIEW / ALPHA PORTABLE`) — CHƯA SẴN SÀNG `GA` / NGƯỜI DÙNG PHỔ THÔNG**
- **Nguồn dữ liệu gốc:**
  - [packaging_verify.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/packaging_verify.txt)
  - [dumpbin_release.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/dumpbin_release.txt)
  - [tools/phase16_package.ps1](file:///c:/Users/shuut/Documents/HelixEngine/tools/phase16_package.ps1)
  - [.github/workflows/helix-phase16-ci.yml](file:///c:/Users/shuut/Documents/HelixEngine/.github/workflows/helix-phase16-ci.yml)

---

## 1. Kết quả Đóng gói Portable Windows x64 (`OVERALL_STATUS=PASS`)

| Tiêu chí | Giá trị xác minh thực tế |
|---|---|
| Tên gói | `helix-browser-phase16-win64-portable` |
| Tệp nén | `dist/helix-browser-phase16-win64-portable.zip` (`42,683,101 B` / **`40.71 MiB`**) |
| `ZIP_SHA256` | `42ab3053091a017380330c9a0f0f453e033a78127d72a5c98024fb927e6e772c` |
| `helix-servo.exe` | `115,422,208 B` (**`-23,040 B` so với Phase 15** `115,445,248 B`) |
| `EXTRACTED_EXE_SHA256` | `5debc81fa8e91d6f1307fd223bf4cee365d4f2494b80324981f9f13e9af2ab6f` (`HASH_MATCH=True`) |
| Companion DLLs | `0` (`COMPANION_DLLS=none`) |
| Icon ứng dụng | `assets\logo\helix.ico -> helix.ico` (`31,263 B`) |
| Số tệp đóng gói | `6` tệp (`helix-servo.exe`, `helix.ico`, `VERSION.txt`, `README-PORTABLE.md`, `DEPENDENCY-MANIFEST.txt`, `SHA256SUMS.txt`) |
| Quyền quản trị viên | Không yêu cầu (`ADMIN_RIGHTS_REQUIRED=false`) |
| Kiểm tra giải nén `%TEMP%` | `LAUNCH_VERSION_EXIT=0` (`helix-servo 0.1.0 (servo-engine=true)`), `LAUNCH_HELP_EXIT=0` (`624 B`), `TEMP_CLEANUP_OK=True` |
| Kiểm tra DLL cấm (`dumpbin`) | `DUMPBIN_STATUS=CHECKED`, **`FORBIDDEN_DLL_HITS=0`** |
| Chữ ký số Authenticode | **`AUTHENTICODE_STATUS=NotSigned`** (không có chứng chỉ ký số; đã cảnh báo rõ trong `README-PORTABLE.md`) |

**Bảng SHA-256 đầy đủ trong gói portable (`packaging_verify.txt`):**

| Tệp | SHA-256 |
|---|---|
| `DEPENDENCY-MANIFEST.txt` | `520aaa9ce9febc8d9365ed245462b8a3861c05cee1875f069f3018bb40a29c3f` |
| `helix.ico` | `6032f76e91f6919b33a3e8d1932c04ef4c90c6f377e828387c90c8aa499a6fd3` |
| `helix-servo.exe` | `5debc81fa8e91d6f1307fd223bf4cee365d4f2494b80324981f9f13e9af2ab6f` |
| `README-PORTABLE.md` | `3ae2752d193aa771529ee23a1f08bd7b6ec14d853f9910818b60ffaa8ab0f7cc` |
| `VERSION.txt` | `bfff7b42de7b7249f539e952df683e21b8f90fc62d2011436db453d40bd4386a` |
| `SHA256SUMS.txt` | `444662a6872d582fb8a179256c9d6c09a30abd009991b9a1c97b990428b1cd8b` |

*Lưu ý vệ sinh kho mã nguồn:* Thư mục `dist/` hiện **chưa nằm trong `.gitignore`** (`GITIGNORE_HAS_DIST=False`). Cần thêm `/dist/` vào `.gitignore` hoặc tuyệt đối giữ `dist/` untracked trước khi commit/push. Ngoài ra `packaging_verify.txt` ghi `GIT_HEAD=279c9b2` (gốc nhánh lúc chạy kịch bản đóng gói trước khi commit gói Phase 16).

---

## 2. Trạng thái CI/CD (`.github/workflows/helix-phase16-ci.yml`)

| Hạng mục | Trạng thái | Ghi chú |
|---|---|---|
| Kiểm tra cú pháp YAML | **`LOCAL_PASS`** | `YAML_LINES=246`, `YAML_TAB_LINES=0`, `YAML_SAFE_LOAD=OK jobs=validate-release,manual-gpu-soak-180s`. |
| Job `validate-release` (`windows-latest`) | **`NOT_TESTED` (cloud CI)** | Chưa push nhánh lên GitHub nên chưa có lần chạy `CI_PASS` thực tế. Đã tích hợp `rustfmt`, `clippy -D warnings`, static safety audit, non-GPU lib tests, Release build, `dumpbin` forbidden-DLL check, `phase16_package.ps1`, artifact upload. |
| Job `manual-gpu-soak-180s` (`self-hosted, windows, x64, gpu`) | **`NOT_TESTED`** | Chỉ chạy khi kích hoạt `workflow_dispatch` với `run_gpu_soak_180s=true`; cưỡng bức `-SoakSecs 180`. |

---

## 3. Phân định hạng mục `PASS` / `NOT_TESTED` / `BLOCKED` cho phát hành

| Tiêu chí phát hành | Trạng thái | Ghi chú |
|---|---|---|
| Bản Portable Windows x64 (`zip`, `SHA256SUMS.txt`, CLI launch) | **`LOCAL_PASS`** | `packaging_verify.txt`: `OVERALL_STATUS=PASS`. |
| Hướng dẫn người dùng tiếng Việt (`README-PORTABLE.md`) | **`LOCAL_PASS`** | Bao gồm toàn bộ cờ CLI Phase 16 và cảnh báo `NotSigned`. |
| Không chứa DLL engine cấm | **`LOCAL_PASS`** | `FORBIDDEN_DLL_HITS=0`. |
| Trình cài đặt MSI / NSIS | **`NOT_TESTED`** | Chưa xây dựng bộ cài. |
| Ký số EV/OV Code Signing & SmartScreen reputation | **`NOT_TESTED`** | `AUTHENTICODE_STATUS=NotSigned`. |
| Cơ chế tự động cập nhật (Auto-updater) | **`NOT_TESTED`** | Chưa triển khai. |
| Chạy CI thực tế trên GitHub Actions | **`NOT_TESTED`** | Chưa push nhánh (theo ràng buộc không push). |
| Chạy thử trên máy Windows sạch không có MSVC/SDK | **`NOT_TESTED`** | Mới kiểm chứng giải nén `%TEMP%` trên máy dev (đã kiểm `dumpbin`: chỉ dùng DLL hệ thống + VC++ 140 runtime!). Lưu ý cần kiểm tra sự hiện diện của `VCRUNTIME140.dll` / `MSVCP140.dll` trên máy sạch. |
| Độ ổn định dài hạn (>180s) | **`NOT_TESTED`** | Mới chạy soak `180s`. |
| Video DRM / MSE (YouTube adaptive, Netflix...) | **`BLOCKED`** | Thiếu `MSE`/`EME` trong `servo = "=0.9.0"`. |
| Cổng kiểm toán mã độc lập (`G12`) | **`CONDITIONAL PASS`** | `code-auditor-p16` & `shields-auditor` đều **`CONDITIONAL PASS`** (`0` `BLOCKER`/`HIGH`, `0` tuyên bố sai lệch). |

---

## 4. Điều kiện bắt buộc trước khi nâng lên `Beta` / `GA`

1. Đóng các mục `MEDIUM` còn mở trước Public Beta/GA: `broker.rs:1324-1363`, `patches/ipc-channel-0.23.2.diff`, race `apply_validated_list_update` (`engine.rs:742-795`, `lists.rs:340-353`), đóng gói `THIRD-PARTY-LICENSES.md` (`MPL-2.0` / filter-list notices) + hướng dẫn cờ CLI Shields vào `dist/`, và xử lý `youtube_on` timeout `-1`. *(Cổng `G12` đã đạt **`CONDITIONAL PASS`** từ `code-auditor-p16` & `shields-auditor`.)*
2. Thêm `/dist/` vào `.gitignore` (tránh commit binary 40 MiB+ vào git).
3. Chạy xác nhận `CI_PASS` trên GitHub Actions khi được phép push.
4. Sửa các rủi ro mở `MEDIUM` trong `patches/ipc-channel-0.23.2.diff` (`LogonSid` thay `OW`, chặt chẽ validator SID, xử lý `oob_data`, eviction PID map).
5. Chạy lại `soak_mixed_180s` với `--private --user-data-dir <temp>` sạch và bổ sung soak dài hạn (>180s).
6. Có chứng chỉ Code Signing để loại bỏ trạng thái `NotSigned`, kiểm thử trên máy Windows sạch chưa cài VS Build Tools (đóng gói kèm hoặc kiểm tra VC++ Redistributable), và xây dựng trình cài đặt + cơ chế cập nhật.

---

## 5. Cập nhật Đóng gói Portable sau Helix Native Shields (`f300243..edaf1ba`)

> **Trạng thái kiểm toán độc lập `shields-auditor`:** **`CONDITIONAL PASS`** *(Internal Preview: **`CONDITIONAL GO`**; Public Beta/GA: **`NO-GO`**; chi tiết tại [PHASE-16-SHIELDS-REPORT.md](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/PHASE-16-SHIELDS-REPORT.md))*. Các cảnh báo gốc Phase 16 (`broker.rs:1324-1363`, `patches/ipc-channel-0.23.2.diff`, `NotSigned`, `>180s NOT_TESTED`) **vẫn giữ nguyên hiệu lực**.

Nguồn mới nhất: [packaging_verify.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16/data/packaging_verify.txt) (`TIMESTAMP_UTC=2026-12-26T13:55:36Z`, `OVERALL_STATUS=PASS`).

| Tiêu chí | Giá trị sau Shields | So với gói pre-Shields (`d5a809e`) |
|---|---|---|
| Tệp nén (`dist/helix-browser-phase16-win64-portable.zip`) | **`43,552,749 B`** (`41.54 MiB`) | `+869,648 B` (`+0.83 MiB`) |
| `ZIP_SHA256` | **`9c6dea7d2da266a8cd51a6a050a98af81380cf1a66c523b980ae8a718e0ec346`** | — |
| `helix-servo.exe` | **`118,417,408 B`** (`112.93 MiB`) | `+2,995,200 B` (`+2.86 MiB`) |
| `EXTRACTED_EXE_SHA256` | **`850c6e39b87d8b2e14c5a622ba89d39ab6071f60d769951f234c99078e4df62a`** (`MATCH=True`) | — |
| `COMPANION_DLL_COUNT` / `FORBIDDEN_DLL_HITS` | **`0` / `0`** | Không đổi |
| `AUTHENTICODE_STATUS` | **`NotSigned`** | Không đổi |
| `LAUNCH_VERSION` / `LAUNCH_HELP` | `PASS` / `PASS` (`700 B`) | `+76 B` (cờ CLI Shields) |
| `DEPENDENCY-MANIFEST.txt` SHA-256 | `969c1263eb5bef0bf4ef12f3f223a4f30c11b087a26d1f8b20e240ae5d3d0ca1` | — |
| `VERSION.txt` SHA-256 | `8e07aa6f5dee73e8389314b44b4bdd577f72b1ae1c80c58ba9b048443448a563` | — |
| `SHA256SUMS.txt` SHA-256 | `03901c8d884b96360e35a84e793d651d322e15e7155c4a2601bcce7e336ca75e` | — |

*Lưu ý minh bạch:* `packaging_verify.txt` ghi `GIT_HEAD=d5a809e` vì script đóng gói chạy ngay trên binary Release đã tích hợp Shields (`118,417,408 B`, `LAUNCH_HELP_LEN=700`) trước khi 4 commit `f300243..edaf1ba` được tạo. Trước khi phát hành Public Beta/GA cần thêm: (1) khắc phục race `apply_validated_list_update` (`engine.rs:742-795`, `lists.rs:340-353`), (2) khắc phục `youtube_on` timeout `-1` khi thoát, (3) quyết định gắn live HTTPS `ListFetcher` mặc định hoặc giữ bundled/local-only, (4) đóng gói kèm `THIRD-PARTY-LICENSES.md` (`MPL-2.0` / EasyList / EasyPrivacy / StevenBlack attributions) và hướng dẫn cờ CLI Shields vào `dist/`, và (5) hoàn thành toàn bộ các mục bắt buộc ở Mục 4 ở trên.
