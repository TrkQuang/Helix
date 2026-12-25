# Stage H — Báo cáo Tối ưu Bộ nhớ & Khắc phục `5 mixed` Dưới `512 MiB` (Phase 14.2)

- **Ngày kiểm chứng:** 2026-12-25
- **Nhánh:** `feature/phase-14.2-zero-copy-media`
- **Nguyên tắc:** **KHÔNG nâng trần cứng `MEDIA_UTILITY_MEMORY_LIMIT_BYTES = 512 MiB`!**

---

## 1. So sánh Trước và Sau Tối ưu (`5 mixed`: `1×1080p + 2×720p + 2×480p`)

| Chỉ số | Phase 14.1 *(TRƯỚC — Release)* | Phase 14.2 *(SAU — Debug)* | Cải thiện |
|---|---:|---:|---|
| **Trần Job Object** | `512.00 MiB` | **`512.00 MiB` *(giữ nguyên)*** | — |
| **Peak Private Bytes** | **`511.75 MB` → OOM / CRASH** | **`396.15 MB`** | **`-115.60 MB (-22.6%)`** |
| **Peak Working Set** | `324.44 MB` | **`231.88 MB`** | **`-92.56 MB (-28.5%)`** |
| **After close (250 ms)** | `511.74 MB` *(đã OOM)* | **`300.85 MB`** | Ổn định, giữ cùng PID |
| **Số frame giải mã** | Fail giữa chừng | **`[45, 45, 45, 45, 45]`** *(đủ 100%!)* | **0 OOM, 0 crash** |

*(Số liệu **Release `thin-LTO`** của `5 mixed` sẽ được bổ sung độc lập ở Stage K trong `MEDIA-PERFORMANCE-BENCHMARK.md`.)*

---

## 2. Ba Thay đổi Kỹ thuật Mang lại Hiệu quả
1. **Dùng chung 1 `Arc<D3d11VideoContext>` cho toàn bộ player** trong tiến trình Media Utility (thay vì 5 `ID3D11Device` riêng = 5 heap driver D3D11/DXVA độc lập). Tự động hủy `shared_d3d = None` khi player cuối cùng đóng (`0 MB` khi rảnh).
2. **Tái sử dụng buffer tức thì (`write_video_frame_borrowed`):** Ghi trực tiếp slice `&[u8]` sang Named Pipe rồi gọi `decoder.recycle_frame_buffer(frame.bgra)` ngay sau đó — xóa bỏ hoàn toàn vòng đời drop+realloc `3–8 MiB/frame`.
3. **Hạ `MAX_FRAME_POOL_SLOTS` từ `4 → 2`** và tự động gọi `trim_pool_to(1)` khi `active_players > 2`.

---

## 3. Phân tích Tồn dư Sau Đóng (`300.85 MB` sau 250 ms)
Phần Private Bytes `300.85 MB` sau khi dừng 5 player song song (đợi 250 ms) xuất phát từ bộ nhớ staging pool nội bộ của driver NVIDIA/WMF MFT giữ lại trong tiến trình. Khi toàn bộ player đóng và `shared_d3d = None`, nếu vẫn cần ép thu hồi về `~85 MB`, Phase 14.3 nên bổ sung cơ chế **idle TTL recycle** cho tiến trình Media Utility khi không có player nào hoạt động.
