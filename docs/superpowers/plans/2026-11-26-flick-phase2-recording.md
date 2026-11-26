# Flick Phase 2 — Recording (video): Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Shift+Ctrl+Alt+R (or V in the capture panel) records a region or a whole screen to `~/Videos/Screencasts/Screencast from … .mp4`. It uses the Intel GPU encoder, with the pointer drawn by GNOME, and stops with the same key or GNOME's "Stop sharing".

**Architecture:**
- **Selection:** record mode reuses Phase 1's frozen overlay. On Enter, the overlay closes, and 50 ms later Flick starts a new screen share and records it.
- **Frames:** they come from `pipewiresrc` as linear DMA-BUFs. A small appsink→appsrc **bridge** passes the same buffers on, labelled as system-memory BGRx, and adds a crop meta for the region.
- **Encoding:** `vapostproc` uploads and converts on the GPU, `videorate` makes it 30 fps, then `vah264lpenc` → `h264parse` → `matroskamux` writes the `.mkv`.
- **On stop:** EOS is sent, and the `.mkv` is remuxed into the `.mp4`.
- **Controller:** gains record states. All decisions stay in pure, unit-tested modules.

**Tech stack:** Phase 1's stack plus `gstreamer-video` 0.23 (crop meta). There's no PipeWire crate yet; Flick's own PipeWire reader comes in Phase 4.

**Spec:** `PLAN.md`: §5.4 (recording flow, frozen record overlay), §6.2 including "Phase 2 (as built on this stack)", §6.7, §6.8, §7, §9 Phase 2. Measured basis: `docs/spikes/phase1.md` and the S2 notes in §6.2.

## Global constraints

- **Target:** Ubuntu 24.04, GNOME 46 Wayland, PipeWire 1.0.5, GStreamer 1.24, Intel Iris Xe. Nothing else.
- **Files:**
  - while recording: `~/Videos/Screencasts/Screencast from YYYY-MM-DD HH-MM-SS.mkv` (XDG Videos dir, else `~/Screencasts`)
  - after stop: the same name with `.mp4`
  - collisions: `-1`, `-2`, … before the extension, like screenshots
- **Video:**
  - 30 fps constant frame rate; H.264; output size = the selection in physical pixels, **rounded down to even** width and height
  - Encoder order: `vah264lpenc` (`rate-control=cqp qpi=24 qpp=26 b-frames=0 key-int-max=60`), then `vah264enc` (same properties), then `x264enc` (`speed-preset=veryfast tune=zerolatency key-int-max=60`)
  - The encoder is probed once per run of Flick
- **Pointer:** GNOME draws it: `CursorMode::Embedded` when Show Pointer is on, `Hidden` when off. Show Pointer is visible only in record mode. It's **on by default** and remembered in `UiState.record_pointer`.
- **Notification text, exact:**
  - title `Screencast recorded`
  - body `Click here to view the video.`
  - button `Show in Files`
  - error title `Screencast failed`
- **Record hotkey:** `<Ctrl><Shift><Alt>R`, taking over GNOME's `show-screen-recording-ui`, and running `flick --record`. While recording, the same command **stops**.
- **Print during a recording** is ignored silently (spec §6.7).
- **Performance (spec §7, Phase 2 share):**
  - confirm → first frame recorded ≤ 150 ms
  - Flick ≤ 15% of one core while recording 1080p30 with changing content; GNOME Shell's increase is reported separately
  - memory while recording ≤ 200 MB
  - stop → MP4 ready ≤ 2 s for 10 minutes
  - idle stays 0% CPU
- **No new long-lived processes;** everything stays inside `flick`.
- **Every commit ends with** `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Revision (2026-11-26, during Task 8's hands-on check — supersedes conflicting text below)

The user dropped the Shift+Ctrl+Alt+R takeover: "Print does the same thing".
- Flick takes **Print only** (`shortcuts::TAKEN = [SCREENSHOT]`).
- Print, then V, records. **Print while recording stops it** (controller: `Recording + ScreenshotRequested → Stopping [StopRecording]`; Print while starting or stopping is ignored).
- `RECORD` stays only so `drop_record_key` can give the key back to GNOME at startup, on installs from the short-lived build that took it.
- `--record` remains for anyone who wants their own shortcut.
- The welcome window is back to "Use Print for Flick?", mentioning V and Print-to-stop.

## Review focus

Failure modes the spec implies but ordinary tests won't hit. Each one has a test in the owning task.

1. **The overlay (or GNOME's screen picker) shows up in the first recorded frames.** Expected: the recording's first frame is the real screen. Covered by Task 7 (the 50 ms delay is pinned in `RECORD_START_DELAY`, test `record_start_waits_for_overlay_to_close`) and the hands-on check in Task 9.
2. **The recording ends without the user stopping it** (GNOME's "Stop sharing", the screen locks, the source errors, the disk fills). Expected: whatever was recorded becomes an MP4 (or the MKV is kept) and a clear notification appears. Covered by Task 1 (`gnome_stop_finishes_recording`, `failure_while_recording_notifies`) and Task 4 (`source_end_finalizes_file`).
3. **Flick is killed or crashes mid-recording.** Expected: the `.mkv` plays up to that moment. Covered by Task 4 (`abrupt_stop_leaves_decodable_mkv`).
4. **Odd or fractional region sizes, or a region at the screen's edge.** Expected: even dimensions, never larger than the stream, never empty. Covered by Task 2 (`crop_*`).
5. **Hotkeys pressed at the wrong moment** (record key during selection or while starting or stopping; Print while recording; two quick presses). Expected: never two recordings or two sessions. Covered by Task 1 (`*_is_ignored`).

---

## File structure

```
src/record/mod.rs        pub mod region; pub mod encoder; pub mod pipeline; pub mod recorder; pub mod finalize;
src/record/region.rs     Crop, crop_for, rescale_crop                                   (pure)
src/record/encoder.rs    Encoder, pick                                                  (pure)
src/record/pipeline.rs   source/encode/remux pipeline descriptions                      (pure)
src/record/recorder.rs   Recorder: bridge + encode pipeline, stop/EOS, events           (GStreamer)
src/record/finalize.rs   remux .mkv → .mp4, delete .mkv on success                      (GStreamer)
src/controller.rs        + record states/events/effects
src/portal.rs            + ScreenShare (kept-open session) used by grab and recording
src/output.rs            + screencasts_dir, screencast_stem, unique_pair
src/keys.rs              + V (toggle mode), P (toggle pointer)
src/ui/panel.rs          record toggle live, pointer toggle, record-style capture button
src/ui/overlay.rs        mode + pointer state; UiCommand::Capture carries them
src/shortcuts.rs         + RECORD spec
src/notify.rs            + notify_recorded
src/app.rs               --record; record effects; GNOME stop; extend old installs
src/config.rs            UiState.record_pointer
```

---

### Task 0: Spike S2b, GPU crop and sustained cost (throwaway; gates Task 4)

**Files:** throwaway `examples/spike_s2b.rs` (never committed); committed `docs/spikes/phase2.md`.

- [ ] **Step 1: Add the dependency.** Add `gstreamer-video = "0.23"` to `[dependencies]`.
- [ ] **Step 2: Write the spike,** using the bridge from `PLAN.md` §6.2.
  - It reuses the restore token in `state.toml` and writes the new token back.
  - In the appsink callback, add a `gstreamer_video::VideoCropMeta` with `(480, 270, 960, 540)` to each buffer before pushing it to the appsrc.
  - The encode pipeline's `vapostproc` output caps are `video/x-raw(memory:VAMemory),format=NV12,width=960,height=540`.
  - Record 30 s while the user plays a video full-screen.
  - Print the frame count and the CPU time used by Flick's process (`getrusage`). Sample `gnome-shell`'s CPU with `top -b -d 5 -n 6 -p $(pgrep -x gnome-shell)`, with and without recording.
- [ ] **Step 3: Check the result.** Extract a frame with `ffmpeg -i … -vf select=eq(n\,30) -frames:v 1`. Expected: the **middle** quarter of the screen at 960×540, not the whole screen squeezed.
- [ ] **Step 4: Record the findings** in `docs/spikes/phase2.md`: whether the crop meta is honoured; ms of CPU per frame; GNOME Shell's increase; the file plays.
  - **Gate:** if the crop meta is ignored, the fallback is `videocrop` before `vapostproc`, on system memory. Rerun Step 2 with it and record the CPU.
  - If Flick's CPU at 30 fps is above 15% of one core with either crop method, stop and bring the numbers to the user.
- [ ] **Step 5: Delete the spike and commit the findings.** `rm -r examples && git add Cargo.toml Cargo.lock docs/spikes/phase2.md && git commit -m "docs: phase 2 spike S2b (GPU crop, sustained cost)"`

---

### Task 1: Controller with record states

**Files:** modify `src/controller.rs` (tests in its `mod tests`).

**Interfaces:**
- Produces:
  - `enum Mode { Screenshot, Record }`, deriving `Debug, Clone, Copy, PartialEq, Eq`.
  - `enum State { Idle, Grabbing(Mode), Selecting, Saving, Starting, Recording, Stopping }`.
  - `enum Event { ScreenshotRequested, RecordRequested, GrabFinished(Result<(), String>), Capture(Mode), Cancel, SaveFinished(Result<Option<PathBuf>, String>), RecordingStarted, RecordingFailed(String), StopRequested, RecordingFinished(Result<PathBuf, String>) }`. `StopRequested` means GNOME ended the screen share.
  - `enum Effect { StartGrab, ShowOverlay(Mode), StartSave, HideOverlay, StartRecording, StopRecording, NotifySaved(Option<PathBuf>), NotifyRecorded(PathBuf), NotifyError(String), ReleaseMemory }`.
- **Transitions.** Any pair not listed returns `vec![]` and leaves the state unchanged. All of Phase 1's rows stay, with `Capture` becoming `Capture(Mode::Screenshot)` and `ShowOverlay` becoming `ShowOverlay(mode)`.

| From | Event | To | Effects |
|---|---|---|---|
| Idle | ScreenshotRequested | Grabbing(Screenshot) | `[StartGrab]` |
| Idle | RecordRequested | Grabbing(Record) | `[StartGrab]` |
| Grabbing(m) | GrabFinished(Ok) | Selecting | `[ShowOverlay(m)]` |
| Grabbing(_) | GrabFinished(Err(e)) | Idle | `[NotifyError(e), ReleaseMemory]` |
| Selecting | Capture(Screenshot) | Saving | `[StartSave, HideOverlay]` |
| Selecting | Capture(Record) | Starting | `[HideOverlay, StartRecording]` |
| Selecting | Cancel | Idle | `[HideOverlay, ReleaseMemory]` |
| Saving | SaveFinished(Ok(p)) / (Err(e)) | Idle | `[NotifySaved(p), ReleaseMemory]` / `[NotifyError(e), ReleaseMemory]` |
| Starting | RecordingStarted | Recording | `[]` |
| Starting | RecordingFailed(e) | Idle | `[NotifyError(e), ReleaseMemory]` |
| Recording | RecordRequested | Stopping | `[StopRecording]` |
| Recording | StopRequested | Stopping | `[StopRecording]` |
| Recording | RecordingFailed(e) | Stopping | `[StopRecording]` (the recorder finalizes what it has, then reports `RecordingFinished`) |
| Stopping | RecordingFinished(Ok(p)) | Idle | `[NotifyRecorded(p), ReleaseMemory]` |
| Stopping | RecordingFinished(Err(e)) | Idle | `[NotifyError(e), ReleaseMemory]` |

- [ ] **Step 1: Update the existing tests and write the failing new ones.**
  - Existing tests are updated for `Capture(Mode::Screenshot)` and `ShowOverlay(Mode::Screenshot)`.
  - New tests:
    - `record_hotkey_starts_record_grab`
    - `grab_ok_shows_overlay_in_record_mode`
    - `record_capture_hides_overlay_then_starts`: exactly `[HideOverlay, StartRecording]`
    - `recording_started_enters_recording`
    - `record_hotkey_while_recording_stops`
    - `gnome_stop_finishes_recording`: Recording + StopRequested → Stopping `[StopRecording]`, then RecordingFinished(Ok) → Idle `[NotifyRecorded, ReleaseMemory]`
    - `failure_while_recording_notifies`: Recording + RecordingFailed → Stopping → RecordingFinished(Err) → `[NotifyError, ReleaseMemory]`
    - `start_failure_notifies`
    - `print_while_recording_is_ignored`
    - `record_key_while_selecting_starting_or_stopping_is_ignored`
- [ ] **Step 2: Run and confirm they fail.** Run: `cargo test controller`. Expected: compile errors (the new variants are missing).
- [ ] **Step 3: Implement** the table as one `match (state, event)`. Update the uses in `app.rs` just enough to compile: `Capture(Mode::Screenshot)` from the overlay, and `ShowOverlay(_)` → `show_overlay`.
- [ ] **Step 4: Run and confirm they pass.** Run: `cargo test`. Expected: all pass.
- [ ] **Step 5: Commit.** `feat: controller record states`

---

### Task 2: Recording crop geometry

**Files:** create `src/record/mod.rs` and `src/record/region.rs`.

**Interfaces:**
- Consumes: `geometry::{Layout, Rect, to_image_px, image_scale}` and `ui::CaptureTarget`.
- Produces:
  - `struct Crop { x: u32, y: u32, w: u32, h: u32 }` (stream pixels), deriving `Debug, Clone, Copy, PartialEq, Eq`.
  - `crop_for(t: &CaptureTarget, layout: &Layout, stream_w: u32, stream_h: u32) -> Crop`. It maps through `capture::target_px` with the stream's measured scale, then:
    - floors x and y to even
    - floors w and h to even, at least 2
    - clamps so `x + w ≤ stream_w` and `y + h ≤ stream_h`
  - `rescale_crop(c: Crop, from: (u32, u32), to: (u32, u32)) -> Crop`: scales proportionally, then applies the same even and clamp rules.
- [ ] **Step 1: Write the failing tests.**
  - `crop_full_screen_is_whole_stream`: Screen on `one_1080p` with a 1920×1080 stream → `Crop{0,0,1920,1080}`.
  - `crop_rounds_odd_region_down_to_even`: Region `Rect(101.,51.,301.,201.)` on `one_1080p` → `Crop{x:100,y:50,w:300,h:200}`. The image rect is (101,51,301,201); each value then floors to even.
  - `crop_tiny_region_is_at_least_2x2`
  - `crop_at_right_edge_is_clamped`: Region `Rect(1915.,1075.,5.,5.)` → `Crop{x:1914,y:1074,w:4,h:4}`, which fits inside 1920×1080.
  - `crop_fractional_scale`: `Layout` 1536×864 logical with a 1920×1080 stream; Region `Rect(0.,0.,100.,100.)` → `Crop{0,0,124,124}`. The image rect is 125×125 at scale 1.25, floored to even.
  - `rescale_crop_halves`: `{100,50,300,200}` from (1920,1080) to (960,540) → `{50,24,150,100}`. 25 floors to 24.
- [ ] **Step 2: Run and confirm they fail.** Run: `cargo test record::region`. Expected: compile errors.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run and confirm they pass.** Run: `cargo test record::region`.
- [ ] **Step 5: Commit.** `feat: recording crop geometry (even, clamped)`

---

### Task 3: Encoder choice and pipeline descriptions

**Files:** create `src/record/encoder.rs` and `src/record/pipeline.rs`.

**Interfaces:**
- Produces from `encoder`:
  - `enum Encoder { VaLowPower, Va, X264 }`, with `element(&self) -> &'static str` (`vah264lpenc`, `vah264enc`, `x264enc`) and `properties(&self) -> &'static str` (exact strings from Global constraints).
  - `pick(has: &dyn Fn(&str) -> bool) -> Option<Encoder>`, in that order.
  - `pick_installed() -> Option<Encoder>` uses `gst::ElementFactory::find(name).is_some()`.
- Produces from `pipeline` (pure strings, parsed with `gst::parse::launch`):
  - `source_description(fd: i32, node: u32) -> String` = `pipewiresrc fd={fd} path={node} always-copy=false ! video/x-raw(memory:DMABuf),max-framerate=30/1 ! appsink name=sink sync=false max-buffers=2 drop=true`
  - `test_source_description(w: u32, h: u32) -> String` = `videotestsrc is-live=true pattern=ball ! video/x-raw,format=BGRx,width={w},height={h},framerate=30/1 ! appsink name=sink sync=false max-buffers=2 drop=true`
  - `encode_description(enc: Encoder, stream: (u32, u32), crop: Crop, out: &Path) -> String`
    - **VA encoders:** `appsrc name=src is-live=true format=time do-timestamp=true caps="video/x-raw,format=BGRx,width={sw},height={sh},framerate=0/1" ! vapostproc ! video/x-raw(memory:VAMemory),format=NV12,width={cw},height={ch} ! videorate ! video/x-raw(memory:VAMemory),framerate=30/1 ! {element} {properties} ! h264parse ! matroskamux ! filesink location="{out}"`
    - **x264:** the same, but `videoconvert ! video/x-raw,format=NV12 ! videorate ! video/x-raw,framerate=30/1` in place of the VA part
    - If Task 0 found the crop meta isn't honoured, insert `videocrop left=… top=… right=… bottom=…` right after `appsrc` (Task 0's ruling decides)
    - `out` is quoted; refuse paths containing `"` (return `Err`)
  - `remux_description(input: &Path, output: &Path) -> String` = `filesrc location="{in}" ! matroskademux ! h264parse ! mp4mux faststart=true ! filesink location="{out}"`
- [ ] **Step 1: Write the failing tests.**
  - `pick_prefers_low_power`
  - `pick_falls_back_to_x264`
  - `pick_none_when_nothing_installed`
  - `encode_description_va_exact`: assert the exact string for `VaLowPower`, stream (1920,1080), crop {0,0,1280,720}, out `/v/a b.mkv`
  - `encode_description_rejects_quote_in_path`
  - `remux_description_exact`
  - `descriptions_parse`: `gst::init()`, then `gst::parse::launch` succeeds for `encode_description(X264, …)`, `remux_description` and `test_source_description`
- [ ] **Step 2: Run and confirm they fail.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run and confirm they pass.** Run: `cargo test record::`.
- [ ] **Step 5: Commit.** `feat: encoder choice and recording pipeline descriptions`

---

### Task 4: Recorder (bridge, encode, stop)

**Files:** create `src/record/recorder.rs`; integration tests in its `mod tests` using the test source.

**Interfaces:**
- Consumes: Tasks 2 and 3.
- Produces:
  - `enum Source { ScreenShare { fd: OwnedFd, node: u32 }, Test { width: u32, height: u32 } }`
  - `enum RecorderEvent { Started, SourceEnded, Finished(Result<PathBuf, String>) }`. `Finished` carries the `.mkv` path.
  - `Recorder::start(source: Source, stream: (u32, u32), crop: Crop, encoder: Encoder, out_mkv: PathBuf, on_event: Rc<dyn Fn(RecorderEvent)>) -> Result<Recorder, String>`
  - `Recorder::stop(&self)`: idempotent.
- **Behaviour:**
  - **Bridge:** the appsink callback takes each sample's buffer and adds the crop meta (or relies on `videocrop`, per Task 0). If the sample's size differs from the last, it calls `appsrc.set_caps(...)` with the new size and `rescale_crop`. Then it pushes to the appsrc.
  - **`Started`** is emitted once, after the first buffer has been pushed (marshalled to the main context).
  - **Watches:** bus watches run on the main context.
    - A source pipeline error or EOS → `SourceEnded` (the app treats it like GNOME stopping), then `stop()`.
    - An encode pipeline error → `stop()`, then `Finished(Err(message))`, but only after finalizing what was written.
  - **`stop()`:**
    1. set the source pipeline to Null
    2. `appsrc.end_of_stream()`
    3. wait for EOS on the encode bus (watch), at most 5 s, then Null
    4. emit `Finished(Ok(out_mkv))`
  - **Holding buffers:** a pushed buffer holds PipeWire's buffer only until `vapostproc` has uploaded it. Never queue more than `max-buffers=2`.
- [ ] **Step 1: Write the failing integration tests.** Each test does `gst::init()` and runs on a fresh `glib::MainContext` that it iterates until done, with a 10 s timeout. All use `Source::Test{640,360}`, `Encoder` from `pick_installed()`, and a tempdir.
  - `records_test_source_to_decodable_mkv`: start, run 2 s, `stop()`. Expect `Started` then `Finished(Ok(p))`. The file decodes with `filesrc ! matroskademux ! h264parse ! avdec_h264 ! fakesink`, giving ≥ 45 frames (≥ 1.5 s at 30 fps).
  - `crop_meta_sets_output_size`: crop {160,90,320,180}. Discover the output caps (decode pipeline + `fakesink` with a pad probe) → 320×180.
  - `source_end_finalizes_file`: emit EOS on the source pipeline (`send_event(Eos)`). Expect `SourceEnded`, then `Finished(Ok)` with a decodable file.
  - `abrupt_stop_leaves_decodable_mkv`: run 2 s, then set **both** pipelines to Null without EOS (simulating a kill). The file still decodes ≥ 30 frames.
  - `stop_twice_is_harmless`
- [ ] **Step 2: Run and confirm they fail.** Run: `cargo test record::recorder`. Expected: compile errors.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run and confirm they pass.** Run: `cargo test record::recorder`.
- [ ] **Step 5: Commit.** `feat: recorder (dma-buf bridge, GPU encode, clean stop)`

---

### Task 5: Finalize to MP4, and names

**Files:** create `src/record/finalize.rs`; modify `src/output.rs`.

**Interfaces:**
- Produces from `output`:
  - `screencasts_dir(videos: Option<&Path>, home: &Path) -> PathBuf` (`<Videos>/Screencasts`)
  - `screencast_stem(t: &glib::DateTime) -> String` = `Screencast from %Y-%m-%d %H-%M-%S`
  - `reserve_pair(dir: &Path, stem: &str) -> io::Result<(PathBuf, PathBuf)>`. It creates `dir`, then picks the first suffix (`""`, `-1`, …) for which **neither** `stem{s}.mkv` nor `stem{s}.mp4` exists, creating the `.mkv` empty with `create_new`.
- Produces from `finalize`:
  - `remux(mkv: &Path, mp4: &Path) -> Result<(), String>`. It is blocking; run it with `gio::spawn_blocking`. It runs `remux_description` to EOS, deletes the `.mkv` on success, keeps it on error, and removes a partial `.mp4`.
- [ ] **Step 1: Write the failing tests.**
  - `screencast_stem_format`
  - `screencasts_dir_uses_videos_or_home`
  - `reserve_pair_skips_taken_names`: an existing `S.mp4` → returns `S-1.mkv` / `S-1.mp4`
  - `remux_makes_playable_mp4_and_deletes_mkv`: make an mkv with the Task 4 recorder or `videotestsrc num-buffers=60 ! x264enc ! h264parse ! matroskamux`. The mp4 decodes 60 frames, and the mkv is gone.
  - `remux_failure_keeps_mkv`: garbage `.mkv` → `Err`, the file still exists, no `.mp4`
- [ ] **Step 2: Run and confirm they fail.** **Step 3: Implement.** **Step 4: Run and confirm they pass:** `cargo test output record::finalize`.
- [ ] **Step 5: Commit.** `feat: screencast naming and mkv→mp4 finalize`

---

### Task 6: Screen-share session kept open

**Files:** modify `src/portal.rs`.

**Interfaces:**
- Produces:
  - `struct ScreenShare { fd: Option<OwnedFd>, node: u32, size: Option<(u32, u32)>, origin: Option<(i32, i32)>, token: Option<String>, … }`. It keeps the ashpd proxy and session alive.
  - `ScreenShare::start(token: Option<String>, cursor: CursorMode) -> Result<ScreenShare, StartError>` (async), where `struct StartError { message: String, token: Option<String> }`. A token GNOME issued before the failure is still returned, and callers save it.
  - `ScreenShare::take_fd(&mut self) -> OwnedFd`.
  - `ScreenShare::on_closed(&self, f: impl FnOnce() + 'static)`: spawns on the main context; fires when GNOME closes the session ("Stop sharing").
  - `ScreenShare::close(self)` (async).
  - `grab_screen` is re-implemented on top of `ScreenShare` (cursor `Hidden`), with behaviour unchanged. Phase 1's tests still pass.
  - Also fixes deferred Phase 1 minor 3 (a failure after `Start` lost the new token) through `StartError.token`.
- [ ] **Step 1: Write the failing test.** Only the pure part is unit-testable: `pack_rgba` stays covered. Add `stream_size_from_portal`: `size_or_caps((Some((1920,1080))), None) == (1920,1080)` and `size_or_caps(None, Some((1280,720))) == (1280,720)`. The helper picks the portal's reported size, else the first sample's caps.
- [ ] **Step 2: Run and confirm it fails.** **Step 3: Implement.** **Step 4: Run** `cargo test` (all pass). **Then check manually:** one screenshot still works exactly as before (Print → overlay → Enter → saved).
- [ ] **Step 5: Commit.** `refactor: keep-open ScreenShare session for grabs and recording`

---

### Task 7: Record mode in the panel, overlay and keys

**Files:** modify `src/keys.rs`, `src/ui/panel.rs`, `src/ui/overlay.rs`, `src/ui/style.css`, `src/config.rs`.

**Interfaces:**
- Produces:
  - `keys::Command` gains `ToggleMode` (key `v`/`V`) and `TogglePointer` (key `p`/`P`). `map_key` keeps its signature.
  - `ui::UiCommand::Capture { target: CaptureTarget, mode: Mode, pointer: bool }`.
  - `Overlay::show(app, frozen, layout, initial, token, mode: Mode, pointer: bool, on_command)`.
  - `Panel::set_mode(&self, Mode)` and `Panel::set_pointer(&self, bool)`.
  - `UiState.record_pointer: Option<bool>`, where `None` means on.
- **Behaviour:**
  - The 🎥 toggle is enabled and switches modes, like V.
  - In record mode:
    - the capture button gets CSS class `record`: a red inner circle (`#e01b24`)
    - the Show Pointer toggle (`input-mouse-symbolic`) appears to the right of the capture button
    - Window stays greyed out
  - The panel's toggle tooltips change: Record `Record Screen`, Screenshot `Take Screenshot`, Show Pointer `Show Pointer`.
- [ ] **Step 1: Write the failing tests** in `keys`.
  - `v_toggles_mode`, `p_toggles_pointer` (any source)
  - Update `w_v_p_do_nothing_in_phase1` → `w_does_nothing`
- [ ] **Step 2: Run and confirm they fail.** **Step 3: Implement** the keys, the panel and the overlay state. The overlay's `on_command` sends `Capture{target, mode, pointer}`.
- [ ] **Step 4: Run** `cargo test` and confirm everything passes. **Check manually:** Print → V switches to record mode (red button, pointer toggle appears); V again → back; P toggles the pointer button.
- [ ] **Step 5: Commit.** `feat: record mode in the capture panel`

---

### Task 8: App wiring for recording, and the record shortcut

**Files:** modify `src/app.rs`, `src/notify.rs`, `src/shortcuts.rs`, `src/ui/first_run.rs`, `src/main.rs`.

**Interfaces:**
- Consumes: everything above.
- Produces:
  - `shortcuts::RECORD = ShortcutSpec { id: "flick-record", name: "Flick: Record Screen", arg: "--record", binding: "<Ctrl><Shift><Alt>R", gnome_key: "show-screen-recording-ui" }`
  - `notify::notify_recorded(app, path: &Path)` and `notify::notify_record_error(app, body)`
  - `app::RECORD_START_DELAY: Duration = 50 ms`
- **Behaviour:**
  - `--record`: dispatches `RecordRequested`, after the same first-run check as `--screenshot`.
  - **`ShowOverlay(mode)`:** shows the overlay with `mode` and `pointer = UiState.record_pointer.unwrap_or(true)`.
  - **`UiCommand::Capture{mode, pointer, target}`:** saves `record_pointer` when in record mode, stores the target, then dispatches `Capture(mode)`.
  - **`StartRecording`:** after `RECORD_START_DELAY`:
    1. `ScreenShare::start(token, Embedded or Hidden)`, saving the new token
    2. stream size from `size_or_caps`
    3. `crop_for(target, frozen layout, w, h)`
    4. `reserve_pair(screencasts_dir, stem(now))`
    5. `Recorder::start(Source::ScreenShare{…}, …)`
    6. `ScreenShare::on_closed(→ dispatch StopRequested)`

    Recorder events map as: `Started` → `RecordingStarted` (mark `record-started`); `SourceEnded` → `StopRequested`; `Finished(Ok(mkv))` → `remux` (spawn_blocking) → `RecordingFinished(Ok(mp4))` or `Err`; `Finished(Err(e))` → `RecordingFailed(e)`, and the remux still runs on what was written. Any error before `Started` → `RecordingFailed`.
  - **`StopRecording`:** `recorder.stop()`, then close the `ScreenShare`.
  - **Notifications:** `NotifyRecorded(p)` → `notify_recorded`; for an `Err` the title is `Screencast failed`.
  - **Shortcuts:**
    - The welcome window's title becomes `Use Print and Shift+Ctrl+Alt+R for Flick?`, with the description updated to mention recording. It installs `[SCREENSHOT, RECORD]`.
    - At startup, if `config.shortcuts.is_some()` and RECORD isn't installed (`is_installed(&[RECORD])` is false), run `install(&[SCREENSHOT, RECORD], config.shortcuts)`, save, and send one notification: title `Flick`, body `Shift+Ctrl+Alt+R now records your screen with Flick.`
    - `--restore-shortcuts` restores both.
- [ ] **Step 1: Write the failing tests.**
  - `shortcuts::install_both_takes_over_print_and_record`: both GNOME keys `[]`, both custom paths in the list, both originals saved
  - `shortcuts::command_fallback_resets_both_keys`: the `SCREENSHOT` command with `all = [SCREENSHOT, RECORD]` contains both `gsettings reset` and both `binding ""`, in spec order
  - `app::record_start_waits_for_overlay_to_close`: `assert!(RECORD_START_DELAY >= Duration::from_millis(50))`
- [ ] **Step 2: Run and confirm they fail.** **Step 3: Implement.** **Step 4: Run** `cargo fmt && cargo clippy --all-targets -- -D warnings && cargo test` and confirm it's clean.
- [ ] **Step 5: Check by hand (user).**
  1. Shift+Ctrl+Alt+R: frozen overlay in record mode.
  2. Select a region, press Enter: the overlay closes and the orange pill appears.
  3. Move windows for about 10 s, then press Shift+Ctrl+Alt+R: "Screencast recorded" appears, and the MP4 shows the region with the pointer and **no overlay in its first frame**.
  4. Repeat with Show Pointer off: no pointer in the video.
  5. Start a recording, then click "Stop sharing" in GNOME's pill: the recording still finishes.
  6. Full-screen recording via C.
  7. Esc during selection: nothing recorded.
  8. Print during a recording does nothing.
- [ ] **Step 6: Commit.** `feat: record the screen (hotkey, GNOME stop, mp4 finalize)`

---

### Task 9: Verify Phase 2 against the spec

**Files:** create `docs/spikes/phase2.md` (results section; Task 0 started the file).

- [ ] **Step 1:** `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test && cargo test --release -- --ignored`. Expected: clean.
- [ ] **Step 2: 10-minute recording (user).** Full screen, 1080p30, a video playing. Sample `top -b -d 10 -n 60 -p $(pgrep -x flick),$(pgrep -x gnome-shell)` and `VmRSS`.
  - Expected: Flick median ≤ 15% of one core; RSS ≤ 200 MB; GNOME Shell's increase over idle recorded.
  - `timing: record-started − capture-pressed` ≤ 150 ms; stop → `NotifyRecorded` ≤ 2 s.
- [ ] **Step 3: Playback (user).** The 10-minute MP4 plays and seeks in Firefox, Chrome and VLC.
- [ ] **Step 4: Crash safety.** Start a recording, `kill -9 $(pgrep -x flick)` after 20 s. Then `ffprobe` the leftover `.mkv`: it decodes about 20 s.
- [ ] **Step 5: Record** every number and pass/fail in `docs/spikes/phase2.md`. **Misses are recorded and raised, never loosened.** Commit: `docs: phase 2 verification results`.
