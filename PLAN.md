# Flick — Design Plan

Flick is a screenshot and screen-recording tool for Ubuntu's GNOME desktop. It looks and behaves like GNOME's built-in Print-key tool and adds what that tool lacks:

- **Audio:** microphone and desktop sound.
- **Cursor effects:** smooth cursor, zoom that follows the mouse, click highlights.

It has to stay light. It's one small app that costs nothing while idle, and its video path stays on the GPU the whole way through.

**Why it exists:**
- GNOME's tool has the right UX, but it records no audio and encodes in software.
- OBS has the features but is heavy.
- Kooha's region selection and overall flow feel bad.

Flick should feel like GNOME's tool and record like a lean OBS.

---

## 1. Decisions

### Made by you

- **GUI first.** The first thing built is the app you use day to day, not a CLI.
- **UX:** it feels like Ubuntu's built-in screenshot and screencast tool (the Print key).
- **Additions to that UX:** mic, desktop audio, smooth cursor, zoom that follows the mouse, click highlights.
- **Effects are drawn live while recording, with a short look-ahead.** The file is ready the moment you stop, and there's no second encode.
- **Approach A:** the Flick app plus a small GNOME Shell add-on, so click highlights work.
- **One application.** The add-on ships inside Flick, and Flick sets it up. There are no separate apps, helpers or daemons for you to install or manage.
- **Simple, fast, efficient.**
- **V1 targets your laptop only:** Ubuntu 24.04, GNOME 46, Intel graphics. The design stays open to more systems later (§11).
- **Licence: decided later.** Until then, GNOME Shell's code is a reference only and nothing is copied from it.

### Made by me (change any of these)

| Call | Reason |
|---|---|
| GTK4 via gtk4-rs. The overlay and panel are custom-styled to match GNOME Shell; libadwaita is only for the settings and first-run windows | Native on GNOME, handles Wayland and fractional scaling, has Rust bindings |
| Flick stays running in the background with no window | The panel appears instantly, and copied screenshots stay pasteable (on Wayland the copying app must stay alive) |
| Shortcuts: offer to take over **Print** on first run (the user dropped Shift+Ctrl+Alt+R on 2026-11-26: Print, then V, records, and Print stops a recording). GNOME's own bindings come back when you switch this off in Settings; if Flick is uninstalled, the first Print press resets them (§5.6) | Same muscle memory as GNOME. GNOME 46 has no shortcuts portal |
| Recording is written as MKV, then turned into MP4 the moment you stop (remux, no re-encode) | A crash or power loss never loses the recording |
| GStreamer for the recording pipeline | See Approaches |
| Flick reads the PipeWire stream itself instead of using GStreamer's `pipewiresrc` | `pipewiresrc` drops cursor metadata (checked on your machine), and the effects need it in sync with every frame |
| One pipeline whether effects are on or off; "off" just means plain pointer, no zoom, no rings, no look-ahead | One code path to build, test and tune |
| The output always has a constant frame rate | GNOME only sends frames when the screen changes. The zoom and cursor animations need frames anyway, and editors handle constant rate best |
| Mic and desktop sound mixed into **one** AAC track | Many players and websites only play the first audio track |
| 30 fps by default, 60 as an option | Lightest default. 60 makes the smooth cursor look better |
| Default zoom 1.5× (options 1.25×, 1.5×, 2×) | Your screen is 1920×1080 at 100% scale, so 2× looks soft |
| The add-on also shows the recording timer and stop button in the top bar | It matches GNOME's own recording indicator, works on stock GNOME without a tray, and needs no extra dependency |
| Mic, desktop-audio and effects toggles appear only in record mode | They mean nothing for screenshots |
| A selection stays on one monitor | Simpler capture; GNOME's tool behaves the same way |
| No window recording; Window mode is greyed out in record mode | Same as GNOME's tool |
| Flick remembers the last selection across restarts (GNOME forgets it at logout) | Small improvement, same feel |
| A size readout ("1280 × 720") next to the selection | Small, useful addition that doesn't change the feel |
| Packaging: a `.deb` first; Flatpak later | Simplest way to ship the app and its add-on together on Ubuntu |
| The add-on is on by default as part of Flick; first run turns it on, and you can skip it | You chose the add-on. It carries click highlights, the top-bar timer and Window screenshots |
| Print is ignored while recording | GNOME's tool allows mid-recording screenshots, but Flick's overlay or a notice banner would end up in the video |

---

## 2. Goals, non-goals, anti-goals

**Goals**
- Pressing Print feels like GNOME's tool, but faster to use, with audio and cursor effects.
- Screenshots: Selection, Screen and Window modes; saved to a file **and** copied to the clipboard, like GNOME.
- Recording: a region or a full screen, with optional mic and desktop sound, optional live cursor effects, saved as MP4.
- Uses close to zero resources while idle, and the video stays on the GPU while recording.

**Non-goals for V1**
- Timeline or video editor, a review screen after recording, screenshot annotations.
- Streaming, scenes, webcam overlay, GIF export, pause/resume.
- Any system other than this laptop: other Ubuntu or GNOME versions, AMD or NVIDIA graphics, X11 sessions, desktops other than GNOME.
- AV1 and HEVC.
- Recording a single window.
- Cloud uploads, AI features.

**Anti-goals.** Any of these makes Flick a failure even if it technically works:
- It feels like OBS: setup before the first capture, an always-on preview, scene concepts.
- Any part of Flick's own overlay or panel shows up in a screenshot or recording.
- A crash, kill or full disk loses a recording.
- It uses noticeable CPU, or wakes up periodically, while idle.
- Click data or screen data reaches anything other than Flick (see §6.6).

---

## 3. Constraints (checked on the target machine, 2026-11-26)

| Fact | Consequence for Flick |
|---|---|
| Ubuntu 24.04, GNOME 46, Wayland, single monitor `eDP-1` 1920×1080 @ 144 Hz, scale 1.0 | All capture goes through portals. Still design for multiple monitors and fractional scaling |
| ScreenCast portal v5: restore tokens supported; cursor modes hidden, embedded and metadata all available | GNOME's picker appears only once. Use metadata mode to draw the cursor ourselves |
| Screenshot portal v2: one-time permission dialog; then **~1 s per grab, with a flash and shutter sound**; leaves `~/Pictures/Screenshot*.png` behind (spike S4) | Not used for screenshots |
| GNOME 46 draws nothing behind a fullscreen window (spike S5b) | No see-through overlays: screenshot mode shows a frozen frame. Record mode's live overlay (Phase 2) needs a different technique |
| One ScreenCast frame takes 49–88 ms with a restore token, no flash or sound; GNOME's sharing pill is in the frame (spike S7) | Screenshots freeze from a ScreenCast frame. The pill shows in shots of the top bar's right side |
| A fullscreen window opened from a custom shortcut is on top, covers the top bar and gets focus, in 43–64 ms; GNOME passes no activation token (spike S5) | The overlay approach works |
| **No GlobalShortcuts portal** on GNOME 46 | Hotkeys are GNOME custom shortcuts that run `flick --screenshot` and `flick --record` |
| `pipewiresrc` (PipeWire 1.0.5) passes no cursor metadata | Flick reads PipeWire itself with `pipewire-rs` |
| GNOME's own recorder uses `pipewiresrc` with DMA-BUF caps, encoding with software `openh264enc` or `vp8enc` | A zero-copy capture path exists on this stack, and hardware encoding is a real gain over GNOME |
| Intel Iris Xe: `vapostproc`, `vacompositor`, `vah264lpenc`, `vah265lpenc`; no AV1 encoding | H.264 through VA-API. No AV1 |
| Measured, 1080p30 live: frames already on the GPU → `vah264lpenc` ≈ **11%** of one core; frames uploaded from RAM ≈ **25%**; encoder startup ≈ 0.1 s | Frames must never pass through the CPU |
| Touchpad tap-to-click is on | Clicks must come from the compositor (the add-on), not from reading the device |
| Apps can't see other windows, place their own windows, or keep them on top | The overlay is fullscreen windows. Recording controls live in the top bar via the add-on |
| `Clutter.Event.add_filter` is exposed to GNOME 46 add-ons | The add-on can see all pointer events (still to confirm, spike S1) |
| GNOME Shell's add-on interface offers `EnableExtension` and `InstallRemoteExtension` | Flick can enable its own add-on. A locally installed add-on loads after one logout and login |
| GNOME Shell is GPL-2.0-or-later | Copying GNOME's icons or CSS would force a GPL-compatible licence. Until the licence is decided, the look is recreated by eye and nothing is copied |
| Rust isn't installed | `rustup` comes first |

---

## 4. Approaches considered

### How Flick fits into GNOME: **A chosen**

| | Approach | Trade-off |
|---|---|---|
| **A ✔** | The Flick app does everything; a tiny bundled GNOME add-on reports clicks and shows the top-bar timer | Close to GNOME's tool but not pixel-identical. The panel is an app window, and Window screenshots use window outlines rather than GNOME's window spread. The add-on needs a version bump for each GNOME release. It keeps the heavy work in Flick and can't crash your session |
| B | Patch GNOME's own tool with an add-on (add buttons to GNOME's real panel) | Truly identical, but it patches GNOME internals that change every 6 months. On Wayland a GNOME Shell crash ends your whole session. Recording and effects would run inside GNOME's recorder, outside Flick's control |
| C | Flick app only, reading clicks from the mouse device | Works on any desktop, but needs a one-time admin setup, and touchpad taps aren't clicks at the device level, so highlights would be missed or wrong |

A was chosen because it gets real clicks reliably, keeps Flick lean and in control, and can't take your session down. C can be added later as the fallback for other desktops.

### When effects are drawn: **live with look-ahead chosen**

| | Approach | Trade-off |
|---|---|---|
| **Live + look-ahead ✔** | Hold about 0.5 s of frames on the GPU and draw effects just before encoding | File ready instantly, one encode, and the zoom can start before a click. Costs about 50 MB of memory at 30 fps; effect settings are fixed once you press record |
| After stop | Record raw footage, then render the effects when you stop | Could re-render with new settings, but everything is encoded twice and you wait after stop |
| Live, no look-ahead | Draw effects on each frame as it arrives | Lightest, but the zoom can only react after a click, and the cursor smoothing lags |

### Recording engine: **GStreamer chosen**

| | Approach | Trade-off |
|---|---|---|
| **GStreamer ✔** | VA-API conversion, encoding, compositing, audio mixing and muxing in one pipeline with one clock | Every piece is already installed here, audio/video sync comes from the shared clock, and the Rust bindings are maintained by the GStreamer developers |
| FFmpeg libraries | Hand-written pipeline over FFmpeg | Thin unsafe Rust bindings, and sync and GPU-buffer handling are all yours to write |
| External FFmpeg process | Pipe raw frames to `ffmpeg` | About 250 MB/s of copies at 1080p30. Exactly what the measurements above rule out |

---

## 5. User experience

### 5.1 The capture panel

Pressing Print dims the screen and shows the panel at the bottom of the primary monitor:

```
                        (dimmed screen)
            ●━━━━━━━━━━━━━━━━━━━━━━━━━━━━●
            ┃       selected region      ┃  1280 × 720
            ●━━━━━━━━━━━━━━━━━━━━━━━━━━━━●

   ╭──────────────────────────────────────────────────────╮
   │  ⚙      [▭ Selection]  [🖵 Screen]  [▢ Window]      ✕ │
   │  [📷|🎥]              ( ◉ )        🎤▾  🔊▾  ✨▾   ➚   │
   ╰──────────────────────────────────────────────────────╯
     🎤 🔊 ✨ appear only in record mode.  ➚ = Show Pointer
```

- Match GNOME Shell's layout, sizes, colours, animation and behaviour by observation. Its `js/ui/screenshot.js` can be extracted from the installed `libshell-14.so` resource and read as a **reference only**; nothing is copied until the licence is decided.
- **⚙** opens Settings. **🎤▾**: the toggle turns the mic on or off, and ▾ picks which mic ("Default microphone" follows GNOME's default input). **🔊** turns desktop sound on or off; it always follows the default output, so it has no menu (my call, 2026-11-26). First-time defaults: desktop sound on, mic off; both remembered.
- **✨▾** has Effects on/off, Zoom (Off / 1.25× / 1.5× / 2×), Cursor size (1× / 1.5× / 2×) and Click highlights on/off. If the add-on isn't active, it shows a one-line hint.

**Keys**

| Key | Action | Source |
|---|---|---|
| Enter, Space, Ctrl+C | Capture | GNOME |
| S, C, W | Selection, Screen, Window | GNOME |
| V | Switch between screenshot and record | GNOME |
| P | Show Pointer | GNOME |
| Arrow keys | Move between screens and windows (GNOME); move the selection by 1 px, or 10 px with Shift (my call) | GNOME + my call |
| Esc | Close | GNOME |
| M, A, E | Mic, desktop audio, effects | My call; free in GNOME's map |

### 5.2 Selection

- It opens with the last selection, remembered across restarts. The very first time, it's a centred box covering the middle quarter of the screen (GNOME's default).
- Drag on empty space to draw a new box. Drag inside the box to move it. Drag a corner handle to resize. The size readout follows the box.
- Click Screen, or press C, to pick a whole monitor. With several monitors, hover to choose one, like GNOME.
- In record mode the box is rounded to even pixel sizes, which H.264 requires.
- Coordinates are in logical pixels and are converted with each monitor's scale factor before cropping the stream, which is in physical pixels.

### 5.3 Screenshot flow

1. Print opens Flick, which is already running. Flick grabs one frame through its remembered screen share (about 60 ms, no flash or sound, pointer hidden) and shows it **frozen** under the overlay. Menus and tooltips stay captured, as in GNOME.
2. Choose Selection, Screen or Window, then press Enter.
3. Flick crops the frozen frame and copies it to the clipboard while the overlay still has focus, then the overlay closes.
4. Flick saves the PNG to `~/Pictures/Screenshots/Screenshot from YYYY-MM-DD HH-MM-SS.png` and shows a notification with a preview and **Show in Files**.

**Why this design** (decided 2026-11-26 after spikes S4, S5b and S7):
- GNOME's Screenshot portal takes about 1 s and flashes and clicks on every grab.
- GNOME 46 draws nothing behind a fullscreen window, so a see-through live overlay shows black.
- A single screen-share frame takes about 60 ms. The cost: GNOME's orange "sharing" pill appears in the top bar's right side of every frozen frame, so full-screen shots and shots of that corner include it. The user accepted this.
- The first Print shows GNOME's screen picker once; the choice is remembered with a restore token.

**Window mode (screenshots only):** the add-on gives Flick the outlines of visible windows in stacking order. Flick highlights the window under the pointer on the frozen image, and a click crops to it. It captures what's visible: a window covered by another is captured as you see it.

### 5.4 Recording flow

1. Print, then V in the panel, switches the overlay to record mode (`flick --record` opens it there directly; there's no record hotkey, the user's choice on 2026-11-26). Like screenshot mode, it's drawn over a **frozen** frame grabbed through the remembered screen share (~60 ms). GNOME 46 draws nothing behind a fullscreen window, so a live see-through overlay isn't possible (spike S5b).
2. Adjust the selection and toggles (Show Pointer now; mic, desktop audio and effects in later phases), then press Enter.
3. The overlay closes. After 50 ms, so the overlay is gone from the screen, Flick starts a new screen share (~30 ms with the restore token) and records from its first frame. GNOME's orange sharing pill is in the top bar for as long as the recording runs.
4. Any of these stops the recording:
   - pressing Print
   - using GNOME's own "Stop sharing" in that pill
   - clicking the top-bar indicator (from the add-on, Phase 4)
5. On stop, Flick closes the MKV and remuxes it into `~/Videos/Screencasts/Screencast from YYYY-MM-DD HH-MM-SS.mp4`. A notification "Screencast recorded" offers **Show in Files**, and clicking it opens the video.
6. Pressing Esc during selection saves nothing.

### 5.5 Effects (record mode, ✨ on)

- **Smooth cursor**
  - The pointer is drawn from the real cursor image (arrow, I-beam, hand), along a smoothed path using a critically damped spring and the look-ahead.
  - Shape changes switch instantly. Clicks snap the cursor to its true position, so a highlight never appears off the pointer.
- **Zoom follow**
  - A click starts an eased zoom to the chosen level around the click. The zoom begins about 0.3 s **before** the click, thanks to the look-ahead.
  - While zoomed, the view follows the pointer with a dead zone, so small movements don't shake it.
  - It eases back out after about 2 s with no clicks or large movement, and never shows anything outside the selection.
- **Click highlights:** an expanding ring at the click point, about 300 ms. Left and right clicks get different colours.
- **Without the add-on:**
  - no click rings
  - the zoom triggers when the pointer comes to rest after moving
  - stopping works through the hotkey or GNOME's sharing indicator
- **Effects off:** the pointer is drawn as-is (or hidden if Show Pointer is off), with no zoom, no rings and no look-ahead.
- Screenshots never get effects.

### 5.6 First run

One welcome window with two choices, then done:
1. "Use **Print** for Flick?" Recommended: yes. GNOME's own bindings come back when you switch this off in Settings. Removing a `.deb` can't change per-user settings, so the shortcut's command handles it: if Flick is gone, the first Print press resets GNOME's bindings and the next press opens GNOME's tool.
2. Flick turns on its GNOME add-on, which brings click highlights, the top-bar timer and Window screenshots. It takes effect after the next logout and login. You can skip it; §6.6 lists what changes.

After that, GNOME shows its screen picker once, on the first screenshot or recording. The choice is remembered. The mic needs no permission dialog outside Flatpak.

### 5.7 Settings (⚙)

A small preferences window:
- save folders
- frame rate (30/60)
- quality (Standard/High)
- effects on by default
- zoom level, cursor size, click highlights
- shortcuts (change, restore GNOME's)
- keep running in the background (on)

Device choices live in the panel's ▾ menus, not in Settings.

---

## 6. Architecture

### 6.1 One app

```
flick  (one binary; runs in the background with no window when idle)
 ├─ ui/          overlay windows (one per monitor) + panel, settings, first run
 ├─ controller   state machine; the only thing that changes state
 ├─ capture/     portal sessions (ashpd) + PipeWire reader (pipewire-rs)
 ├─ record/      GStreamer pipeline: video, audio, timeline, effects, encode, mux, finalize
 ├─ screenshot   portal grab, crop, PNG, clipboard
 ├─ addon        D-Bus client for the bundled GNOME add-on
 └─ shortcuts    GNOME custom-shortcut setup and restore

addon/  (shipped inside the flick package, runs inside GNOME Shell, ~200 lines of JS)
 ├─ clicks → Flick, only while Flick is recording
 ├─ top-bar recording indicator: red dot, elapsed time, click to stop
 └─ visible window outlines → Flick, only while Flick's screenshot overlay is open
```

- `flick --screenshot` and `flick --record`, which the shortcuts run, hand the command to the running instance through GApplication's single-instance handling, then exit. If Flick isn't running, the same command starts it.
- **Idle cost must be about zero:**
  - no timers or polling
  - no GStreamer pipeline, PipeWire connection or GPU context until the overlay opens
  - GStreamer is initialised once at startup so its plugin registry is warm

### 6.2 Recording pipeline

```
GNOME (mutter) ── PipeWire stream: DMA-BUF frames + cursor metadata
        │
        ▼
PipeWire reader (Rust) ──── cursor position + shape ───────────────┐
        │ frames (DMA-BUF, BGRx)                                  │
        ▼                                                         │
appsrc → vapostproc: BGRx→NV12, crop to the selection             │
         (GPU; copies into Flick-owned GPU surfaces,              ▼
          so PipeWire's buffer goes back to GNOME at once)     TIMELINE ◀── clicks (add-on, D-Bus)
        │                                                         │
        ▼                                                         │
videorate (constant fps; repeats the last frame without copying)  │
        │                                                         │
        ▼                                                         │
queue (look-ahead 0.5 s; 0 when effects are off)                  │
        │                                                         │
        ▼                                                         │
effects: zoom crop/scale + cursor + click rings (GPU) ◀───────────┘ reads events up to 0.5 s ahead
        │
        ▼
vah264lpenc → (fallback vah264enc → x264enc) → h264parse ──┐
                                                           ├─▶ matroskamux → .mkv ──(on stop: remux)──▶ .mp4
mic: pipewiresrc ─┐                                        │
desktop: pipewiresrc (stream.capture.sink=true) ─┴─▶ audiomixer → AAC ─┘
```

**Phase 2 (as built on this stack, spike S2, 2026-11-26).** The diagram above is the end state. Phase 2 records without effects:

```
pipewiresrc (DMA-BUF, linear BGRx, GNOME draws the pointer)
  → appsink ─(same buffers, labelled as system-memory BGRx)─▶ appsrc
  → vapostproc (upload, BGRx→NV12, crop, GPU) → videorate (30 fps)
  → vah264lpenc → h264parse → matroskamux → .mkv ──(on stop: remux)──▶ .mp4
```

- **Why:** on PipeWire 1.0.5, `pipewiresrc` offers DMA-BUFs only in GStreamer's old caps, and GNOME hands over **linear** buffers (modifier 0). GStreamer 1.24's `vapostproc` imports RGB DMA-BUFs only in Intel's Y-tiled layout, so it can't take them directly.
- **Measured cost of the bridge:** about **2.4 ms of CPU per frame** (~7% of one core at 30 fps). The plain CPU path costs 15.6 ms per frame. GNOME still renders straight into GPU buffers, which is cheap for GNOME Shell.
- **True zero-copy** needs Flick's own PipeWire reader asking GNOME for Y-tiled buffers. That reader also brings the cursor metadata Phase 4 needs, so it's deferred to Phase 4.

**Rules**
- **Frames should never touch the CPU.** That's the end state; Phase 2 makes one upload copy (above). PipeWire DMA-BUFs are imported into VA; the first `vapostproc` copies them, on the GPU, into Flick's own surfaces. Holding PipeWire's own buffers for the look-ahead would stall GNOME.
- **The encoder is chosen once.** Try `vah264lpenc`, then `vah264enc`, then `x264enc` (software; Settings says so). Probe once and cache the result.
- **Keyframe every 2 s**, so seeking works across idle stretches.
- **Desktop sound follows the default output** (`stream.capture.sink=true`), so plugging in headphones mid-recording just works.

**Gotchas**
- **Cursor-only buffers.** When only the pointer moves, GNOME sends buffers with cursor metadata and no image. Update the timeline and don't push a frame.
- **Resolution changes mid-stream.** Re-derive the crop; the output size stays fixed.
- **The overlay must not be recorded.** The recording's screen share starts only after the overlay has closed (§5.4), so its first frame is already clean.

### 6.3 Timeline and timestamps

- The timeline holds:
  - cursor samples: time, x, y, shape id
  - cursor shapes: id → RGBA image + hotspot
  - clicks: time, x, y, button, press or release
- **Clock.** Every timestamp is CLOCK_MONOTONIC. PipeWire buffer times already are, and the pipeline uses GStreamer's monotonic system clock, so a stream time is "monotonic time minus the pipeline's base time". Whether the add-on's Clutter event times use the same clock is confirmed in spike S1; if not, the add-on stamps events with `GLib.get_monotonic_time()`.
- The effects stage draws frame *t* using every event up to *t* + look-ahead. Events arrive in real time and frames are delayed, so no event buffering is needed.

### 6.4 Effects stage

- **One GPU pass per output frame:**
  - crop and scale for the zoom
  - draw the cursor image at the smoothed position, scaled with the zoom so it stays sharp
  - draw the click rings
- **Preferred build, VA-only:**
  - `vapostproc` with a per-frame crop for the zoom
  - `vacompositor` overlays a small RGBA layer: cursor plus ring drawn on the CPU, about 128×128 px, negligible cost
  - this keeps every frame in the encoder's memory
- **Fallback:** a GL shader element (`gstreamer-gl`), if the VA build can't change its crop per frame smoothly. Spike S3 decides.
- **Camera model.** The zoom target and centre come from the timeline (clicks, or rest points without the add-on). The camera and cursor both use critically damped springs, a dead zone, and are clamped to the selection.

### 6.5 Screenshot path

- **Grab and save:** one frame from a ScreenCast session (restore token, monitor source, cursor hidden), read with `pipewiresrc ! videoconvert ! appsink`, then the session is closed. Flick crops the frozen frame, puts the crop on the `GdkClipboard` while the overlay is still focused, closes the overlay, then saves a PNG with fast compression.
- **GNOME's sharing pill** is in every frozen frame (top bar, right side); the user accepted this (spike S7).
- **Show Pointer:** hidden in screenshot mode (the grab hides the pointer). In record mode it picks GNOME's cursor mode: embedded or hidden.

### 6.6 The add-on

**Scope** (nothing more):
1. clicks while Flick is recording
2. the top-bar recording indicator with timer and stop
3. visible window outlines while Flick's screenshot overlay is open

It never handles keystrokes or screenshots. One allowed extension, only if spike S5 needs it: skipping GNOME's open animation for Flick's overlay windows.

**D-Bus interface**, exported on GNOME Shell's session-bus connection under Flick's app ID. The ID below is a placeholder; pick your own reverse-DNS ID.

```
io.github.flick.Flick.Shell   (object /io/github/flick/Flick/Shell)
  StartClicks()   StopClicks()
  signal Click(u button, b pressed, d x, d y, t time_us)      ← unicast to Flick only
  ShowRecording(t started_us)   HideRecording()
  signal StopRequested()
  GetWindows() → a(dddd)  visible window rects, top first      ← only while overlay is open
  property Version u
```

**Security rules** (the anti-goal in §2):
- The add-on only answers the Flick binary: it checks the caller's PID → `/proc/<pid>/exe` against the installed path.
- It sends clicks only while GNOME is actively screen-sharing (the shell already tracks remote-access sessions) and only to the caller. Clicks stop when Flick disconnects.
- No key events, ever.

**Install**
- The `.deb` puts the add-on in `/usr/share/gnome-shell/extensions/<uuid>/`.
- First run enables it through `org.gnome.Shell.Extensions.EnableExtension`. On Wayland it loads after the next login.
- Each GNOME release needs `shell-version` updated in `metadata.json`.

**If the add-on is missing, disabled or too old,** Flick still works fully:
- there are no click rings
- the zoom triggers when the pointer comes to rest
- you stop with the hotkey or GNOME's sharing indicator
- Window mode is greyed out, with a one-line hint
- the ✨ menu says so

### 6.7 State machine

```
Idle ──Print / record hotkey──▶ Grabbing(mode) ──frame──▶ Selecting
Selecting ──capture (screenshot)──▶ Saving ──▶ Idle
Selecting ──capture (record)──▶ Starting ──stream──▶ Recording ──stop──▶ Stopping ──▶ Idle
   Stopping = close MKV → remux → notify
Selecting ──Esc──▶ Idle
any ──error──▶ Idle + notification
```

- **Events:**
  - hotkey and panel actions
  - Esc
  - GNOME ends the stream
  - the add-on's `StopRequested`
  - encoder error
  - disk full
  - device unplugged
- The UI only sends requests; the controller owns every transition.
- Print while recording stops the recording (no separate record hotkey).

### 6.8 Failure handling

| Situation | Behaviour |
|---|---|
| User clicks GNOME's "Stop sharing" | Normal stop |
| Crash, kill or power loss | The `.mkv` plays up to the moment of failure. On next start, Flick finds leftovers and finishes them into MP4 |
| Disk full | Stop, keep what was written, notify |
| Restore token rejected (monitor changed) | Show GNOME's picker once more and store the new token |
| No hardware encoder | Software fallback; Settings shows a note |
| Mic or output device removed mid-recording | Keep recording; that source goes silent |
| Remux fails | Keep the `.mkv`, notify |

---

## 7. Performance budget

These are targets for this laptop, measured **system-wide**: report the change in `gnome-shell`'s CPU separately from Flick's.

| Metric | Target |
|---|---|
| Idle in the background | 0% CPU, no periodic wakeups, ≤ 60 MB memory |
| Hotkey → frozen screenshot overlay visible | ≤ 200 ms (spikes: grab 49–88 ms, window 43–64 ms) |
| Hotkey → record-mode overlay visible | ≤ 150 ms |
| Screenshot confirm → clipboard set + file saved | ≤ 150 ms |
| Confirm → recording started | ≤ 100 ms (pre-warmed) |
| Recording 1080p30, effects on, mic + desktop | Flick ≤ 15% of one core (baseline: 11% for GPU-resident encode) |
| Memory while recording | ≤ 200 MB including the look-ahead |
| Stop → MP4 ready, 10-minute recording | ≤ 2 s |
| Audio/video sync | A clap lines up within one frame over 30 minutes |

**Tools:** `pidstat` or `/proc` for CPU; `intel_gpu_top` for GPU; `powertop` or RAPL for power; timestamps in Flick's debug log for latencies.

---

## 8. Tech stack

- **Rust** (stable), one crate.
- **UI:** `gtk4` (GTK 4.14 on Ubuntu 24.04), and `libadwaita` for the settings and first-run windows only.
- **Capture and control:**
  - `ashpd` for the portals; it brings `zbus`, which also serves the add-on client
  - `pipewire` (pipewire-rs) for the PipeWire reader
  - `gstreamer`, `gstreamer-app`, `gstreamer-video` and `gstreamer-allocators` for the DMA-BUF import
- **Config:** `serde` + `toml`, in `~/.config/flick/config.toml`.
- **Add-on:** GJS, ES-module format (GNOME 45+).
- **Packaging:** a `.deb` containing the binary, the `.desktop` file, icons and the add-on.

### Layout

```
flick/
├── Cargo.toml
├── src/
│   ├── main.rs            GApplication, --screenshot / --record
│   ├── controller.rs      state machine
│   ├── config.rs
│   ├── shortcuts.rs       GNOME custom shortcuts
│   ├── addon.rs           D-Bus client for the add-on
│   ├── screenshot.rs
│   ├── ui/                overlay.rs, panel.rs, selection.rs, settings.rs, first_run.rs, style.css
│   ├── capture/           portal.rs, pipewire.rs
│   └── record/            pipeline.rs, encoder.rs, audio.rs, timeline.rs, effects.rs, finalize.rs
├── addon/                 metadata.json, extension.js
├── data/                  flick.desktop, icons
└── debian/
```

Split into more crates only if a real boundary appears.

---

## 9. Phases (GUI first)

**Phase 1: Capture UI and screenshots**
- Background app with `--screenshot` forwarding; overlay windows (one per monitor); panel matching GNOME's; selection (handles, move, keys, remembered, size readout); Screen mode.
- Frozen screenshot via one ScreenCast frame; save, clipboard and notification; first-run shortcut setup.
- *Done when* Print on your laptop opens Flick, you can't tell it apart from GNOME's tool except for Flick's extras, and the screenshot targets in §7 are met.

**Phase 2: Recording (video)**
- Spike S2 done (§6.2 "Phase 2 as built").
- Record mode on the frozen overlay; a new screen share starts after the overlay closes; GNOME draws the pointer (Show Pointer picks embedded or hidden). Flick drawing it from metadata moves to Phase 4 with the effects.
- Constant frame rate; MKV → MP4; stop by Print or GNOME's indicator; the failure cases in §6.8; record-mode panel. No separate record hotkey (user, 2026-11-26).
- *Done when* a 10-minute 1080p30 recording meets §7, plays in Firefox, Chrome and VLC, and killing Flick mid-recording leaves a playable file.

**Phase 3: Audio**
- Mic and desktop sound mixed into one track; ▾ device menus; desktop sound follows the default output.
- *Done when* the clap test in §7 passes and unplugging headphones mid-recording keeps sound recording.

**Phase 4: Add-on and effects**
- Starts with spikes S1 and S3, and Flick's own PipeWire reader: it asks GNOME for Y-tiled DMA-BUFs so frames go to VA with no CPU copy, and it reads the cursor metadata the effects need.
- Add-on: clicks plus the top-bar timer and stop; enabled from first run.
- Timeline, look-ahead, smooth cursor, zoom follow, click rings, ✨ menu, no-add-on fallback.
- *Done when* an effects-on recording meets §7, zooms visibly start before clicks, and nothing jitters while the pointer is still.

**Phase 5: Polish and packaging**
- Settings window, Window screenshot mode, `.deb`, leftover recovery.
- Multi-monitor and fractional-scaling tests (use a virtual monitor if no second screen is available); re-check every §7 number.

---

## 10. Spikes and builder's choices

**Spikes:** throwaway code, an hour to a day each, run at the start of the phase that needs them.

| # | Question | Decides |
|---|---|---|
| S1 | Does a `Clutter.Event.add_filter` in a GNOME 46 add-on see clicks on other apps' windows (and touchpad taps)? What clock do Clutter event times use? | Whether add-on clicks work as designed; the timestamp mapping |
| S2 | ~~Can our PipeWire reader hand DMA-BUFs to `vapostproc`?~~ **Done 2026-11-26.** `pipewiresrc` gives linear DMA-BUFs that `vapostproc` won't import; bridging them as system memory costs 2.4 ms per frame (§6.2) | Phase 2 uses the bridge; the own reader (Y-tiled, zero-copy, cursor metadata) moves to Phase 4 |
| S3 | Can `vapostproc` change its crop every frame smoothly, with `vacompositor` overlaying the cursor layer? | VA-only effects, or the GL fallback |
| S4 | GNOME 46 Screenshot portal: does it flash, play a sound or include the pointer? How fast is it? | Show Pointer in screenshot mode; masking the flash |
| S5 | How fast does a fullscreen transparent GTK window appear on GNOME 46, and is it animated? Does it cover the top bar? | Meeting the ≤ 150 ms panel target; the overlay technique |
| S6 | With several monitors, should Flick keep one restore token per monitor or one session covering all of them? | Multi-monitor capture setup |

**If a spike fails:**
- **S1** (the add-on can't see clicks): stop and decide with the project owner. Either drop click highlights from V1 or bring back Approach C.
- **S4** (the portal flashes or is slow): accept it and adjust the target. Screenshots never move into the add-on.
- **S5** (the overlay is slow or animated): use the add-on's one allowed extension (§6.6). If it's still slow, adjust the target.

**Left to the builder:**
- smoothing and spring constants, dead-zone size, zoom timing
- encoder rate-control settings for Standard and High
- exact D-Bus naming
- crate versions and the internal module APIs
- icon artwork: draw your own in GNOME's style, or use icons from the installed Adwaita icon theme (never GNOME Shell's own until the licence is decided)

---

## 11. Later (not V1)

- Ubuntu 26.04 / GNOME 50:
  - use the GlobalShortcuts portal instead of custom shortcuts
  - bump and re-test the add-on
  - re-check whether `pipewiresrc` now passes cursor metadata
- AMD graphics, which needs a different encoder choice.
- Flatpak (add-on installed via extensions.gnome.org and `InstallRemoteExtension`).
- KDE and other desktops (GlobalShortcuts portal; clicks via device access with a one-time admin setup).
- A review screen after recording. It needs raw footage, which means an optional "also keep raw" mode.
- Screenshot annotations, pause/resume, GIF export.
- NVIDIA encoding; HEVC and AV1 on GPUs that support them.

---

## 12. References

- **GNOME Shell `js/ui/screenshot.js` and `js/dbusServices/screencast/`:** the UX and pipelines to match. Extract them from `/usr/lib/gnome-shell/libshell-14.so` and `/usr/share/gnome-shell/org.gnome.Shell.Screencast.src.gresource` with `gresource`.
- **OBS `plugins/linux-pipewire`:** reading PipeWire DMA-BUFs and cursor metadata.
- **gpu-screen-recorder:** the efficiency bar to beat.
- **Kooha:** a GStreamer and portal code reference only; its UX is what Flick avoids.
- **XDG Desktop Portal specs** (ScreenCast, Screenshot); **ashpd**, **pipewire-rs** and **gstreamer-rs** docs.
