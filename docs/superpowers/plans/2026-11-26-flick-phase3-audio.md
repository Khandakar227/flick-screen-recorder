# Flick Phase 3 — Mic and Desktop Audio: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Recordings carry sound: the microphone and/or the desktop's own sound, mixed into one AAC track, in sync with the video. Both are chosen in record mode on the panel.

**Architecture:**
- **Audio sources:** they join the existing **encode pipeline**, so audio and video share one clock:
  - desktop: `pipewiresrc` with `stream.capture.sink=true`, which follows the default output
  - mic: `pipewiresrc`, either following the default input or pinned with `target-object=<node.name>`
- **Mixing:** both feed `audiomixer → AAC → matroskamux` next to the video. The remux maps both streams into the MP4.
- **Lost devices:** an audio device that errors mid-recording is ignored. Its branch goes silent, and the video and the other source keep going.
- **Code layout:** decisions in pure, tested modules (pipeline strings, mic choice, controller is unchanged); GStreamer behaviour covered by integration tests using `audiotestsrc`.

**Tech stack:** unchanged. `avenc_aac` (fallback `voaacenc`), `audiomixer`, `gst::DeviceMonitor` for the mic list.

**Spec:** `PLAN.md` §5.1 (the 🎤▾ and 🔊 controls, decided 2026-11-26), §6.2 (audio rows of the diagram, "desktop sound follows the default output"), §6.8 (device removed mid-recording), §7 (A/V sync), §9 Phase 3. Phase 2's deferred Task 9 (10-minute measured recording, playback, kill test) is done in this plan's Task 6.

**Feasibility, 2026-11-26:** `videotestsrc` → VA H.264, plus desktop (`stream.capture.sink=true`) and mic (`target-object=alsa_input.pci-0000_00_1f.3.analog-stereo`) → `audiomixer → avenc_aac` → `matroskamux`. Result: one H.264 and one AAC track; start times 0.005 s / 0.000 s; a bell played through the speakers captured at −10.5 dB peak.

## Global constraints

- **Target:** as before (Ubuntu 24.04, GNOME 46, PipeWire 1.0.5, GStreamer 1.24).
- **Audio:**
  - **one** mixed track, AAC-LC 160 kb/s, 48 kHz, stereo
  - encoder `avenc_aac bitrate=160000`, else `voaacenc bitrate=160000`; none installed → record without sound and say so in the "Screencast recorded" notification
  - no audio at all (both off) → no audio track
- **Controls, record mode only:**
  - **🎤 toggle + ▾ menu.** The menu lists `Default microphone`, then each `Audio/Source` device by its description. Default means no `target-object`, so it follows GNOME's default input.
  - **🔊 toggle,** desktop sound, always following the default output.
  - Keys **M** (mic) and **A** (desktop sound).
  - First-time defaults: desktop **on**, mic **off**. Remembered in `UiState`.
- **Remembered mic gone:** if the remembered mic isn't connected at recording time, use the default input.
- **Element names:** every audio element's name starts with `audio-`. An error from an `audio-*` element **must not** end the recording.
- **Sync:** audio and video come from one pipeline clock. Target: a clap lines up within one frame (33 ms) at the start and the end of a 30-minute recording.
- **Every commit ends with** `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review focus

1. **Audio drifts against the video over a long recording.** Expected: ≤ 33 ms at 30 minutes. Covered by Task 6's clap test, plus Task 3 `av_start_times_align`.
2. **A device disappears mid-recording** (USB/Bluetooth mic unplugged, headphones unplugged). Expected: the recording continues; the lost source goes silent. Covered by Task 3 `audio_branch_error_keeps_recording` and Task 6's unplug check.
3. **The default output or input changes mid-recording** (headphones plugged in). Expected: desktop sound follows the new output. Covered by Task 6's check.
4. **No sound sources chosen, or no AAC encoder.** Expected: a valid video-only MP4. Covered by Task 2 `encode_description_without_audio_has_no_mixer` and Task 3 `records_without_audio`.
5. **The remembered mic is gone at the next recording.** Expected: the default mic is used, not a failed recording. Covered by Task 1 `missing_remembered_mic_falls_back_to_default`.

---

## File structure

```
src/record/audio.rs      AudioChoice, MicChoice, AudioInput, list_inputs, mic_target, aac_encoder   (pure + DeviceMonitor)
src/record/pipeline.rs   encode_description(..., audio: &AudioPlan) ; remux_description(.., has_audio)
src/record/recorder.rs   ignores errors from audio-* elements; Test audio sources
src/record/finalize.rs   remux(mkv, mp4, has_audio)
src/keys.rs              M → ToggleMic, A → ToggleDesktopAudio
src/ui/panel.rs          🎤 toggle + ▾ menu, 🔊 toggle (record mode)
src/ui/overlay.rs        audio state; UiCommand::Capture gains `audio: AudioChoice`
src/config.rs            UiState.record_desktop_audio, record_mic, record_mic_device
src/app.rs               resolve the mic, pass the AudioPlan, remux with audio, notification note
```

---

### Task 1: Audio choices and the mic list

**Files:** create `src/record/audio.rs`.

**Interfaces:**
- Produces:
  - `struct AudioInput { node_name: String, label: String }` (Debug, Clone, PartialEq)
  - `enum MicChoice { Default, Device(String /* node.name */) }` (Debug, Clone, PartialEq, Serialize, Deserialize)
  - `struct AudioChoice { desktop: bool, mic: Option<MicChoice> }` (Debug, Clone, PartialEq); `mic: None` = mic off
  - `struct AudioPlan { desktop: bool, mic: Option<Option<String>>, encoder: &'static str }`: `mic: Some(None)` = default input, `Some(Some(name))` = pinned, `None` = off. `encoder` is `"avenc_aac"` or `"voaacenc"`.
  - `mic_target(choice: &MicChoice, inputs: &[AudioInput]) -> Option<String>`: `Device(n)` → `Some(n)` if `n` is in `inputs`, else `None` (default)
  - `aac_encoder(has: &dyn Fn(&str) -> bool) -> Option<&'static str>`: `avenc_aac`, then `voaacenc`
  - `plan(choice: &AudioChoice, inputs: &[AudioInput], encoder: Option<&'static str>) -> Option<AudioPlan>`: `None` when both sources are off or no encoder
  - `list_inputs() -> Vec<AudioInput>`: `gst::DeviceMonitor` with filter `Audio/Source`, reading `node.name` and `node.description` from device properties; devices without `node.name` are skipped
- [ ] **Step 1: Write the failing tests.**
  - `mic_target_keeps_present_device`
  - `missing_remembered_mic_falls_back_to_default`: `Device("usb")` with inputs `[builtin]` → `None`
  - `default_mic_has_no_target`
  - `aac_encoder_prefers_avenc`, `aac_encoder_falls_back_to_voaacenc`, `aac_encoder_none`
  - `plan_none_when_both_off`
  - `plan_none_without_encoder`
  - `plan_desktop_only`: `AudioPlan{desktop:true, mic:None, encoder:"avenc_aac"}`
  - `plan_pinned_mic`
- [ ] **Step 2: Run and confirm they fail.** **Step 3: Implement.** **Step 4: Run** `cargo test record::audio`.
- [ ] **Step 5: Commit.** `feat: audio choices, mic list and AAC encoder pick`

---

### Task 2: Pipeline descriptions with audio

**Files:** modify `src/record/pipeline.rs`.

**Interfaces:**
- `encode_description(enc, stream, crop, out, audio: Option<&AudioPlan>) -> Result<String, String>`:
  - The video part ends `… ! h264parse ! queue ! mux.`, and the muxer is `matroskamux name=mux ! filesink location="…"`.
  - With audio, add exact branches. Desktop: `pipewiresrc name=audio-desktop stream-properties="props,stream.capture.sink=true" ! audio/x-raw ! audioconvert name=audio-desktop-convert ! audioresample name=audio-desktop-resample ! queue name=audio-desktop-queue ! audio-mix.` Mic: `pipewiresrc name=audio-mic[ target-object="{name}"] ! audio/x-raw ! audioconvert name=audio-mic-convert ! audioresample name=audio-mic-resample ! queue name=audio-mic-queue ! audio-mix.`
  - The mixer: `audiomixer name=audio-mix ! audio/x-raw,rate=48000,channels=2 ! {encoder} bitrate=160000 ! aacparse name=audio-parse ! queue name=audio-out-queue ! mux.`
  - Refuse a `target-object` containing `"`.
- `remux_description(input, output, has_audio: bool)`. With audio: `filesrc location="{in}" ! matroskademux name=demux demux.video_0 ! h264parse ! queue ! mux. demux.audio_0 ! aacparse ! queue ! mux. mp4mux name=mux faststart=true ! filesink location="{out}"`. Without audio: as before, with `queue ! mux.` added and `mp4mux name=mux`.
- `#[cfg(test)] test_audio_branch(name: &str, freq: u32, error_after: Option<u32>) -> String`: `audiotestsrc name=audio-{name} is-live=true freq={freq} ! audio/x-raw,rate=48000,channels=2[ ! identity name=audio-{name}-fail error-after={n}] ! queue name=audio-{name}-queue ! audio-mix.`
- [ ] **Step 1: Write the failing tests.** Update the Phase 2 exact-string tests to the `queue ! mux.` form. New tests:
  - `encode_description_desktop_and_default_mic_exact`
  - `encode_description_pinned_mic_exact`
  - `encode_description_without_audio_has_no_mixer`
  - `encode_description_rejects_quote_in_target`
  - `remux_with_audio_exact`
  - `descriptions_with_audio_parse`: parse with x264, plus two `test_audio_branch`es in place of the `pipewiresrc` ones
- [ ] **Step 2: Run and confirm they fail.** **Step 3: Implement.** Test-only sources reuse the real mixer string through a shared private builder. **Step 4: Run** `cargo test record::pipeline`.
- [ ] **Step 5: Commit.** `feat: recording pipelines with mixed audio`

---

### Task 3: Recorder with audio, and lost devices

**Files:** modify `src/record/recorder.rs` and `src/record/finalize.rs`.

**Interfaces:**
- `Recorder::start(source, stream, crop, encoder, audio: Option<AudioPlan>, out_mkv, on_event)`. Tests can pass `#[cfg(test)] Source::TestWithAudio { width, height, branches: Vec<(String, u32, Option<u32>)> }`, which uses `test_audio_branch` in place of real devices.
- **Errors:** encode-bus `Error`s whose source element's name starts with `audio-` are **logged and ignored**. The aggregator keeps mixing (live sources time out), so the recording continues.
- `finalize::remux(mkv, mp4, has_audio)`.
- [ ] **Step 1: Write the failing integration tests.** Test video 640×360 for 2 s, decoded with `matroskademux`.
  - `records_with_two_audio_sources`: the MKV has one H.264 and one AAC stream; audio duration ≥ 1.8 s
  - `av_start_times_align`: the first audio PTS and the first video PTS differ by ≤ 50 ms
  - `audio_branch_error_keeps_recording`: branch `mic` with `error_after=Some(20)`. `Finished(Ok)`; video ≥ 45 frames; the audio track still exists.
  - `records_without_audio`: `audio=None` → no AAC stream
  - `remux_with_audio_keeps_both_tracks`: the MP4 has video + audio
- [ ] **Step 2: Run and confirm they fail.** **Step 3: Implement.** **Step 4: Run** `cargo test record::`.
- [ ] **Step 5: Commit.** `feat: record mixed mic and desktop audio`

---

### Task 4: Panel, keys and remembered choices

**Files:** modify `src/keys.rs`, `src/ui/panel.rs`, `src/ui/overlay.rs`, `src/ui/style.css`, `src/config.rs`.

**Interfaces:**
- `keys::Command::{ToggleMic, ToggleDesktopAudio}` for `m`/`M` and `a`/`A`.
- `UiCommand::Capture { target, mode, pointer, audio: AudioChoice }`.
- `Overlay::show(…, mode, pointer, audio: AudioChoice, inputs: Vec<AudioInput>, on_command)`.
- `UiState`: `record_desktop_audio: Option<bool>` (None = on), `record_mic: Option<bool>` (None = off), `record_mic_device: Option<MicChoice>`.
- **Panel (record mode only, left of the pointer toggle):**
  - 🔊 toggle `audio-volume-high-symbolic`, tooltip `Record Desktop Sound`
  - 🎤 toggle `audio-input-microphone-symbolic`, tooltip `Record Microphone`, joined to a `gtk::MenuButton` (▾, `pan-down-symbolic`) whose `gtk::Popover` has a radio-style list: `Default microphone`, then each input's label. Picking an entry also turns the mic on.
  - M and A flip the toggles; the panel follows, like V and P.
- [ ] **Step 1: Write the failing tests.** `m_toggles_mic`, `a_toggles_desktop_audio` (keys). Update `w_does_nothing` (remove `a`).
- [ ] **Step 2: Run and confirm they fail.** **Step 3: Implement.** **Step 4: Run** `cargo test`. **Check by hand:** Print, then V: 🔊 on, 🎤 off; ▾ lists "Default microphone" and "Built-in Audio Analog Stereo"; M and A flip them; the choices are remembered next time.
- [ ] **Step 5: Commit.** `feat: mic and desktop-sound controls in record mode`

---

### Task 5: App wiring

**Files:** modify `src/app.rs` and `src/notify.rs`.

**Behaviour:**
- **`show_overlay`:**
  - reads the remembered audio choice
  - calls `audio::list_inputs()` in record mode only (it's a ~10 ms D-Bus round trip)
  - passes both to the overlay
- **`UiCommand::Capture`:** saves the audio choice to `UiState`, and stores it for `begin_recording`.
- **`begin_recording`:**
  1. `audio::plan(choice, &list_inputs(), aac_encoder(installed))`
  2. passes it to `Recorder::start`
  3. remembers `has_audio` for the remux
- **Notification:** if sound was requested but no AAC encoder is installed, the "Screencast recorded" body becomes `Click here to view the video. Recorded without sound: no AAC encoder is installed.`
- [ ] **Step 1: Write the failing test.** `notify::recorded_body(no_sound: bool) -> &'static str` with test `recorded_body_mentions_missing_encoder`.
- [ ] **Step 2: Run and confirm it fails.** **Step 3: Implement.** **Step 4: Run** `cargo fmt && cargo clippy --all-targets -- -D warnings && cargo test`, clean.
- [ ] **Step 5: Check by hand (user).**
  1. Record 20 s of a video playing with sound (🔊 on): the MP4 has the sound.
  2. Speak with 🎤 on: the voice is there.
  3. Both on: both are heard.
  4. Both off: a silent MP4 with no audio track.
  5. While recording with 🔊, plug or unplug headphones: the recording keeps going and desktop sound follows.
- [ ] **Step 6: Commit.** `feat: recordings with mic and desktop sound`

---

### Task 6: Verify Phases 2 and 3

**Files:** create `docs/spikes/phase3.md`.

- [ ] **Step 1:** `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test && cargo test --release -- --ignored`, clean.
- [ ] **Step 2: Clap test (user).** Record full screen with 🎤 on for 30 minutes, with a stopwatch or a video showing a clock on screen. Clap near the start and near the end. Find each clap's waveform onset (`ffmpeg … -af silencedetect` or the visible spike), and check the video frame where the hands meet. Expected: |offset| ≤ 33 ms at both claps; the end offset is the drift.
- [ ] **Step 3: Phase 2's deferred measurement.** During a 10-minute full-screen 1080p30 recording with a video playing and both audio sources on, sample `top -b -d 10 -n 60` for `flick` and `gnome-shell`, and read `VmRSS`. Expected:
  - Flick ≤ 15% of one core; RSS ≤ 200 MB; GNOME Shell's increase recorded
  - `record-started − capture-pressed` ≤ 150 ms; stop → notification ≤ 2 s
- [ ] **Step 4: Playback (user).** The 10-minute MP4 plays and seeks, with sound, in Firefox, Chrome and VLC.
- [ ] **Step 5: Crash safety.** During a recording with sound, `kill -9 $(pgrep -x flick)`. Then `ffprobe` the leftover `.mkv`: video and audio both decode.
- [ ] **Step 6: Record** all numbers in `docs/spikes/phase3.md`. Misses are recorded and raised, never loosened. Commit: `docs: phase 2 and 3 verification results`.
