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

## Still to do

- **Desktop-sound A/V sync:** flash-vs-beep offsets over 10 minutes; the analysis script is ready.
- **Side by side with GNOME's built-in recorder:** the same content, back to back.
- **10-minute run on a quieter machine.**
- **Playback check** in Firefox, Chrome and VLC.
- **Live checks** of SIGTERM during a recording, and of the start-latency and memory fixes.
