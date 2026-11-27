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

Under investigation.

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
| GNOME, round 1 | 5.7% | 5.2% |
| GNOME, round 2 | 5.6% | 4.5% |

Flick's repeats and skips are equal in number, which is the signature of `videorate` forcing a constant rate. A frame that arrives early shares a 1/30 s slot with its neighbour; one of the two is dropped, and the empty slot repeats a frame. GNOME writes each frame with its own timestamp. GNOME's 5% is most likely the 30 fps cap meeting 144 Hz presentation, and Flick pays that as well.

**Candidate fixes:**
- Keep the capture timestamps and write a variable frame rate, as GNOME does. This needs a check that `vah264lpenc` and the MP4 are happy with `framerate=0/1`, and that seeking still works when a still screen sends few frames, since `key-int-max` counts frames.
- Or capture at up to 60 fps and let `videorate` choose the nearest frame for each slot.

### Start

- Flick, from <kbd>Enter</kbd> to the first frame: 423 ms and 901 ms.
  - Round 1: fade wait 219 ms, screen share 40 ms, pipeline 145 ms, first frame 19 ms.
  - Round 2: 230, 118, 275 and 278 ms.
- GNOME's service: 380 ms from the D-Bus call until it reported the recording started. This doesn't include GNOME's own UI, so it isn't directly comparable.

### The busier pair (run 2a, load average 16–23)

The first attempt at run 2 had a driver bug: the Screen button was found by its label's box, which has no action. Flick therefore recorded its remembered 1852×1024 area, with the mic on.

- **Flick (area, mic): 14.16% own CPU** (p95 17.48), +2.4% GNOME Shell, +0.7% PipeWire.
- **GNOME (full screen, no sound): 96.1% own CPU** (p95 107.4), +13.6% GNOME Shell.
- **Frames skipped:** Flick 52.8% and 14.1%; GNOME 14.8% and 32.5%. Under this load both fall far behind. Some of that may be `ffplay` itself dropping frames, which this method can't separate out.
- **Flick's start:** 2,258 ms and 773 ms. The overlay took 1,880 ms to appear in the first round.

## Still to do

- **Frame pacing:** keep every captured frame (see the candidate fixes above), then re-run `framematch.py`.
- **Frame loss under heavy load:** find out whether Flick or the player falls behind, for example by playing the video with hardware decoding.
- **Desktop-sound A/V sync:** flash-vs-beep offsets over 10 minutes; the analysis script is ready.
- **10-minute run on a quieter machine.**
- **Playback check** in Firefox, Chrome and VLC.
- **Live checks** of SIGTERM during a recording, and of the start-latency and memory fixes.
