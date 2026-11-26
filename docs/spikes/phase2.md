# Phase 2 spike findings (2026-11-26)

Machine and stack as in `phase1.md`. The pipeline is the §6.2 "Phase 2 as built" bridge.

## S2b — GPU crop and sustained cost

**Crop (synthetic frame, green inside the crop rectangle, red outside):** `vapostproc` honours `GstVideoCropMeta`. The 960×540 output was solid green. `videocrop` before `vapostproc` also works, but isn't needed.

**DMA-BUF hand-off:** with `GST_DEBUG=va*:6`, every frame shows `gst_va_dmabuf_memories_setup … setting surface … to dmabuf fd …`. `vapostproc` **imports** `pipewiresrc`'s linear DMA-BUFs as VA surfaces even though the bridge labels them as system memory. Pixels are never copied by the CPU.

**Sustained cost** (user playing a full-screen video; Flick's process CPU from `/proc/self/stat`):

| Variant | Frames in | Flick CPU, one core | Per frame |
|---|---|---|---|
| 30 s, crop 1280×720 + `videorate` 30 fps, `vah264lpenc` CQP 24/26 | 807 (26.8 fps) | **3.8%** | **1.4 ms** |
| plain (no crop, no scale, no videorate), 10 s | 201 | 3.0% | 1.5 ms |
| crop, 10 s | 260 | 3.5% | 1.3 ms |
| scale to 720p, 10 s | 251 | 3.4% | 1.4 ms |
| videorate, 10 s | 251 | 3.6% | 1.4 ms |
| crop + videorate, 10 s | 251 | 3.6% | 1.4 ms |

- GNOME Shell: ~25% of one core with the video playing, ~17% while recording; no recording overhead visible.
- The first report of these runs showed 10× larger numbers. The spike's tick-to-percent conversion was wrong (×10). Per-thread tick totals (largest thread 70 ms over ~10 s) confirmed the correction.

**Decision:** Gate passed (Flick ≤ 15% of one core at 30 fps). Phase 2 uses the bridge with `VideoCropMeta`; no `videocrop`.
