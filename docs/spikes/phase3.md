# Phase 3 verification (2026-11-26)

Laptop: Intel Core i7-1255U (Iris Xe), 16 GB, Ubuntu 24.04, GNOME 46 Wayland, one 1920×1080 screen at 144 Hz.

## Run 1: busy machine (preliminary)

**How it was driven.** Flick's overlay was operated through the accessibility bus (AT-SPI `do_action` on the panel's buttons), because Wayland offers no way to fake key presses. A sampler read `/proc` once a second for Flick, GNOME Shell and PipeWire. A 1080p30 test pattern with a white flash and a 1 kHz beep every 2 s played full screen in `ffplay`.

**Conditions:**
- A KiCad C++ build in a container was using about six cores, and `ffplay` about three more.
- The load average was 9–14, so every number here is pessimistic.
- The 10-minute recording was stopped by hand after 2.5 minutes, so there is no drift measurement yet.
- The planned "desktop sound on" setting didn't apply, because of a bug in the test driver: AT-SPI cached the button states, so it never noticed its own click. That recording had the mic on and desktop sound off.

### CPU (% of one core; GNOME Shell and PipeWire as the increase over the baseline with the video playing)

| | Flick | GNOME Shell | PipeWire |
|---|---|---|---|
| Idle (Flick) | 0.00 | – | – |
| Recording 1080p30 full screen, mic on (130 s) | **12.3** mean, 14.9 p95, 7.6–18.1 range | +5.6 | +0.4 |
| Recording 1852×1024, desktop sound and mic on (60 s, `ffplay` gone) | 7.8 mean, 9.5 p95 | – | – |

Target (§7): Flick ≤ 15% of one core. **Met** under load, at the mean and the 95th percentile.

### Memory (RSS; PSS in brackets)

| Moment | Flick |
|---|---|
| Fresh start, idle | **49 MB** (29) |
| After 10 screenshots, idle | 183 MB (132) |
| While recording | 252 MB (192) |
| After the recording, idle | 217 MB (186) |
| Restarted after the kill test | 49 MB (32) |

Targets (§7): idle ≤ 60 MB and recording ≤ 200 MB. Idle is **met only before the first capture**. After use it is missed (183–217 MB), and while recording it is missed at 252 MB.

Where the memory goes while recording (`/proc/PID/smaps`):
- 107 MB heap and anonymous memory
- 42 MB `libLLVM` and 11 MB `libgallium`: Mesa, loaded by GTK's GL renderer
- 7 MB Intel's VA driver
- FFmpeg libraries (`avenc_aac`), which also pull in `libflite`

Fixed on 2026-11-28; see "Memory after use" below.

### Latency (ms, from Flick's `FLICK_TIMING` log)

| Step | 10 screenshots |
|---|---|
| Print → frame grabbed | 197–309 |
| Print → overlay visible | 411–570 (median 432) |
| Capture → clipboard set | 11–33 |
| Capture → PNG saved | 34–90 |

Earlier, outside this run: Print → overlay took 162–341 ms warm and 483 ms for the first capture after a fresh start. Target ≤ 200 ms: **missed** under load and often missed in everyday use.

Recording start (Enter → first frame): **1035 ms** in this run, and 732 and 1234 ms in hands-on use. The target is ≤ 150 ms, relaxed to about 250 ms by the overlay-fade delay: **missed**. Timing marks for each step (`record-begin`, `share-started`, `recorder-started`) have been added for the next run.

### Crash safety (Task 6 Step 5)

Flick was killed with `kill -9` 60 s into a recording with desktop sound and the mic on. The leftover `.mkv` (6.9 MB) probes as H.264 1852×1024 plus AAC 48 kHz stereo, with no duration (no cues, as expected). It decodes completely: **1,741 video frames** (58 s) and the whole audio track. **Passed.**

### GNOME's "Stop sharing"

Stopping the share from GNOME's indicator during a recording produced a finished MP4 and a notification. Flick logs "couldn't close the screen-share session", because GNOME had already closed it, which is harmless.

## Run 2: side by side with GNOME's recorder (2026-11-27)

**How it was driven.**
- The same 1080p30 test pattern played full screen in `ffplay`, muted (`-an`).
- Flick and GNOME's recorder took turns, F G F G: 70 s each, with 15 s gaps and a 20 s baseline before the first.
- Flick was driven over AT-SPI, as in run 1: Screen, pointer on, desktop sound and mic off. The settings were read back before each round to confirm them.
- GNOME's recorder was started by calling its screencast service, `org.gnome.Shell.Screencast.Screencast(file, {draw-cursor: true})`. That is the service the shell's own UI calls, and it used the default pipeline, `swenc-dmabuf-h264-openh264` (GL colour conversion, then openh264 at 30 fps, then MP4). The service watches its caller and stops when the caller goes away, so a small Python client stayed alive for the whole recording.
- A sampler read `/proc` once a second for Flick, GNOME's screencast helper (`gjs … org.gnome.Shell.Screencast`), GNOME Shell, PipeWire, WirePlumber and the portal.
- The windows used for the figures are the steady part of each recording: Flick from 4 s after clicking until 1 s before stopping, and GNOME from 2 s after the call returned until 1 s before stopping. The baseline is the 20 s lead-in plus the gaps, starting 6 s after each recording ended.
- Scripts: `compare.sh`, `gnomerec.py`, `compare_analyze.py` and `framematch.py` (kept outside the repo).

**Conditions.** KiCad jobs under Xvfb, a Python service and `ffplay` (about 4 cores) were all running. The load average was 7–11 during the run used for the figures.

### CPU (% of one core; mean, with the 95th percentile in brackets)

| | Flick | GNOME's recorder |
|---|---|---|
| Recorder's own process | **4.78** (7.04); rounds 4.29 and 5.29 | **82.12** (89.64); rounds 81.24 and 82.99 |
| GNOME Shell (baseline 9.44) | 16.75 → **+7.31** | 22.17 → **+12.73** |
| PipeWire and WirePlumber | +0.00 | +0.00 |
| **Total extra** | **12.1** | **94.8** |

### Output (70 s recordings)

| | Flick | GNOME's recorder |
|---|---|---|
| Video | H.264 High, 1920×1080, constant 30 fps | H.264 Constrained Baseline, 1920×1080, variable rate, 29.7–29.8 fps on average |
| Size | 37.9–40.5 MB/min (5.0–5.4 Mbit/s) | 55.5 MB/min (7.4 Mbit/s) |
| Max RSS while recording | 198 MB (PSS 104) | 167 MB (PSS 86); the helper exits afterwards |

**Picture quality.** A 640×360 crop from the middle of each recording, at the same point, shows no visible difference on this test pattern. That is not a full quality comparison: the pattern is mostly flat colour.

**Frames kept.** `framematch.py` scales every frame to 160×90 grey, matches each recorded frame to the nearest source frame within a few frames of the previous match, and counts how far the source index moves. The median match error was a steady 5.8–6.2/255 (a colour-conversion offset) and the 99th percentile was within 0.1 of it, so the matches are clean.

| | Source frames skipped | Repeats |
|---|---|---|
| Flick, round 1 | 9.2% | 9.2% |
| Flick, round 2 | 13.3% | 13.3% |
| GNOME, round 1 | 5.7% | 4.6% |
| GNOME, round 2 | 5.6% | 4.3% |

*Measurement note (corrected 2026-11-27).* `ffmpeg … -f rawvideo` forces a constant frame rate by default, padding or dropping frames to the stream's nominal rate. That distorts variable-rate files such as GNOME's. `framematch.py` and `compare_analyze.py` now decode with `-fps_mode passthrough`, and every figure in this file comes from that. Flick's run-2 files had a constant rate and were unaffected. GNOME's skip figures didn't change, and its repeats moved from 5.2/4.5% to 4.6/4.3%.

Flick's repeats and skips are equal in number, which is the signature of `videorate` forcing a constant rate. A frame that arrives early shares a 1/30 s slot with its neighbour; one of the two is dropped, and the empty slot repeats a frame. GNOME writes each frame with its own timestamp. GNOME's 5% is most likely the 30 fps cap meeting 144 Hz presentation, and Flick pays that as well.

**Fix (commit e7f8f22):**
- `videorate` is gone. Frames reach the encoder with the time they arrived, which is a variable rate, as GNOME uses.
- GStreamer 1.24's VA encoders ignore incoming timestamps. They stamp their output as `start + n × 1/30 s` (checked with a probe: frames pushed at 0.6, 1.1 and 1.6 s came out 33 ms apart). Pad probes around the encoder (`name=video-enc`) therefore queue each frame's time on the way in and put it back on the way out, keeping the encoder's constant output offset (GstVideoEncoder's 1000 h). There are no B-frames, so frames leave in the order they went in. x264 keeps timestamps by itself, and the probes are harmless there.
- `videorate` also filled from the start of the stream (its default `skip-to-first=false`), so the picture began exactly with the sound. Without it, the picture started 30–500 ms late: later by the first frame's delay, or by the fade-out skip. The first frame is now stamped at 0.
- Tests:
  - A 20 fps source gives exactly one recorded frame per sent frame, plus the one repeated at stop, for both VA and x264. Before the fix it gave 61 for 40.
  - A still screen keeps its 2.5 s length through the MP4 remux.
  - `initial_frames_can_be_skipped` now checks that the video starts at 0. Before the fix it started at 0.508 s.

### Start

- Flick, from <kbd>Enter</kbd> to the first frame: 423 ms and 901 ms.
  - Round 1: fade wait 219 ms, screen share 40 ms, pipeline 145 ms, first frame 19 ms.
  - Round 2: 230, 118, 275 and 278 ms.
- GNOME's service: 380 ms from the D-Bus call until it reported the recording started. This doesn't include GNOME's own UI, so it isn't directly comparable.

### The busier pair (run 2a, load average 16–23)

The first attempt at run 2 had a driver bug: the Screen button was found by its label's box, which has no action. Flick therefore recorded its remembered 1852×1024 area, with the mic on.

- **Flick (area, mic): 14.16% own CPU** (p95 17.48), +2.4% GNOME Shell, +0.7% PipeWire.
- **GNOME (full screen, no sound): 96.1% own CPU** (p95 107.4), +13.6% GNOME Shell.
- **Frames skipped:** Flick 52.8% and 14.1%; GNOME 14.8% and 29.2%. Under this load both fall far behind. Some of that may be `ffplay` itself dropping frames, which this method can't separate out.
- **Flick's start:** 2,258 ms and 773 ms. The overlay took 1,880 ms to appear in the first round.

## Run 3: after the frame-timing fix (2026-11-27)

The same procedure as run 2, with the fixed build installed. The load average was 11–16, higher than run 2's 7–11.

| | Flick | GNOME's recorder |
|---|---|---|
| Own process CPU, mean (p95) | **4.80** (6.44); rounds 5.34 and 4.30 | **85.25** (102.17); rounds 90.82 and 79.78 |
| GNOME Shell (baseline 12.22) | **+4.78** | **+10.67** |
| Total extra | **9.6** | **95.9** |
| Size | 37.4–40.3 MB/min | 52.0–55.5 MB/min |
| Frames stored in 70 s | 1,823 and 1,976 (variable rate) | 1,901 and 2,075 |
| Max RSS | 197 MB | 166 MB |

| | Source frames skipped | Repeats |
|---|---|---|
| Flick, round 1 | 15.5% | 3.7% |
| Flick, round 2 | 8.9% | 3.7% |
| GNOME, round 1 | 13.1% | 3.8% |
| GNOME, round 2 | 7.9% | 6.1% |

- **Repeats** fell from 9–13% to 3.7%, the same level as GNOME. The doubled frames are gone.
- **Skips:** both recorders skipped more than in run 2 because of the load. Round by round, Flick is 1–2.4 points behind GNOME. That's within the variation between sessions (GNOME skipped 5.6% in run 2 and 13.1% here), so this run can't say whether the gap is real.
- **Frame intervals** (5th–95th percentile): Flick 31–49 ms and 33–41 ms; GNOME 33–50 ms and 33–35 ms. Flick stamps frames when they arrive at its bridge (appsrc `do-timestamp`), while GNOME's come from PipeWire. So Flick's timing jitters a little more.
- **Start** (<kbd>Enter</kbd> to the first frame): 911 ms (overlay 1,039 ms under load) and 371 ms.
- One GNOME round had a higher match error (median 6.96, p99 8.15, and 34 backward steps). Something on screen, probably a notification, covered part of the video.

## Memory after use (2026-11-28)

**How it was measured.**
- `memprobe.sh` and `memprobe2.sh`, with `smaps.py` (kept outside the repo).
- Each pass started a fresh Flick, then took screenshots and a 5 s recording (desktop sound on, mic off) over a full-screen muted test video. After each step it waited 3 s, past the 1 s `malloc_trim`, then grouped `/proc/PID/smaps` by owner.
- "Private dirty" is memory only Flick holds and the kernel can't drop.

### Probe 1: GTK's default renderer vs cairo (build 9f9c85b)

| After… | Default (GL) RSS / private dirty | `GSK_RENDERER=cairo` RSS / private dirty |
|---|---|---|
| Fresh start | 48.7 / 12.5 | 49.0 / 12.5 |
| 3 screenshots | **183.1** / 81.6 (heap 69.2, Mesa 55.8 RSS) | **94.9** / 43.2 (heap 38.7, Mesa 1.1) |
| A 5 s recording | 210.8 / 83.0 (FFmpeg +17 RSS) | 128.3 / 50.0 |
| 3 more screenshots | 248.7 / 120.9 (heap 102.6) | 160.9 / 82.6 (heap 72.2) |

- **GTK's GL renderer** loads Mesa (`libLLVM`, `libgallium`) for the first screenshot, adds about 30 MB of heap, and keeps both.
- **The panel was faster with cairo:** Print → visible took 201–344 ms against 245–535 ms. Saving times were the same.
- **Heap grew about 8 MB per screenshot** (Flick's `after-release` log), roughly one 1080p RGBA frame. In the GL pass it grew from the start; in the cairo pass, only after the recording.

### Probe 2: the cairo build (4a9a295), normal allocator vs fixed mmap threshold

| After… | cairo, normal allocator | cairo + `MALLOC_MMAP_THRESHOLD_=1048576` |
|---|---|---|
| 3 screenshots | 125.5 / 73.6 | **78.2** / 26.3 |
| A recording | 167.2 / 88.7 | **112.6** / 34.0 |
| 3 more screenshots | 160.3 / 81.7 | **112.6** / 34.0 |
| 6 more screenshots | 161.1 / 82.5 | **112.7** / 34.1 |

- **`after-release` log:** normal allocator 101, 110, 125, then after the recording 167, 167, 160, 160, 152, 153, 161. With the fixed threshold, 78, 78, 78, then 112 for all seven later steps.
- **Diagnosis:** this is the allocator, not a leak. glibc raises `M_MMAP_THRESHOLD` to the size of each big block it frees, up to 32 MiB. After the first frame is freed, later 8 MB frames come from the heap, and `malloc_trim` only gets some of that back.
- **Fix (eabd94b):** `mallopt(M_MMAP_THRESHOLD, 1 MiB)` first thing in `main`, which also turns off the raising. The test checks that a second 8 MB block, allocated after the first was freed, still has the `IS_MMAPPED` bit. Before the fix it was in the heap.
- **Panel speed was unchanged:** 225–297 ms, against 207–356 ms without the setting.
- **What remains at 112.7 MB:**
  - Heap and anonymous memory: 23.8 MB, all private.
  - FFmpeg: 23.8 MB RSS, 5.5 MB private, loaded by `avenc_aac` on the first recording.
  - GTK, GStreamer and other shared files: about 52 MB RSS, under 5 MB private.
  - Mesa: 8.3 MB, loaded during the recording.

### A regression found on the way: recordings with sound stayed `.mkv`

Your 50 s recording from 2026-11-27 15:12 (area, with sound) was left as an `.mkv`. Converting it to MP4 hung until Flick's 60 s timeout.

- **Cause:** since the frame-timing fix, a still screen gives a video frame only every 0.5–0.75 s. While `mp4mux` waits for the next picture, the demuxer fills the 1 s sound queue and blocks before it reaches that frame, and the two lock up.
- **What isolated it:** video alone and sound alone converted fine. Synthetic 1 and 2 fps video with sound hung too, and unlimited queues fixed both.
- **Fix:** the conversion with sound now uses queues with no size limit. The file is on disk, so they hold only what one track runs ahead of the other.
- **Test:** `remux_with_audio_and_a_mostly_still_screen` converts 2 fps video with 10 s of sound. Before the fix it failed after 60 s; now it finishes in a fraction of a second.

### Logout during a recording

Flick got SIGTERM 4 s into a recording (desktop sound on). It exited, finished the file (`finalized` was logged) and left a playable MP4. **Passed.**

## Still to do

- **Frame timestamps from PipeWire:** use the buffer's capture time, mapped into the encoder's running time, instead of the arrival time, so frame timing is as even as GNOME's.
- **A quieter comparison:** settle whether Flick still skips 1–2 points more than GNOME.
- **A flaky test under load:** `initial_frames_can_be_skipped` calls `skip_initial` after the recording has started, so a frame can slip in first. This was seen once in about 20 suite runs. `av_start_times_align` failed in a few runs during the fix, before the first frame was stamped at 0. It has passed every run since.
- **Frame loss under heavy load:** find out whether Flick or the player falls behind, for example by playing the video with hardware decoding.
- **Desktop-sound A/V sync:** flash-vs-beep offsets over 10 minutes; the analysis script is ready.
- **10-minute run on a quieter machine.**
- **Playback check** in Firefox, Chrome and VLC.
- **Start latency:** <kbd>Enter</kbd> to the first frame is still 0.4–0.9 s (goal under 0.25 s).
- **A lighter AAC encoder** (`voaacenc`) would avoid loading FFmpeg on the first recording.
- **Recording CPU with the fixed mmap threshold:** it should be unchanged, since the VA path passes GPU buffers and doesn't allocate a large block per frame. Confirm it in the next comparison run.
