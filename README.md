<p align="center">
  <img src="data/icons/io.github.khandakar227.Flick.svg" width="128" height="128" alt="Flick logo: a selection being dragged out around a record button">
</p>

<h1 align="center">Flick</h1>

<p align="center">
  Screenshots and screen recordings for GNOME, started from the Print key.<br>
  It works like Ubuntu's built-in screenshot tool, and also records your microphone and desktop sound.<br>
  Written in Rust, and light enough to leave running all day.
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#using-flick">Using Flick</a> ·
  <a href="#resource-usage">Resource usage</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#roadmap">Roadmap</a>
</p>

---

## Why I built this

I record my screen a lot on Ubuntu, and none of the options I tried did the job.

- **Ubuntu's built-in recorder** feels great to use, but it can't record a microphone or desktop sound, and it can't do anything with the mouse, like highlighting clicks.
- **OBS** can do everything, but it's heavy on a laptop, and it dropped one of my recordings halfway through.
- **Kooha** records sound, but picking an area is painful. You can't select precisely, and the whole flow feels clumsy.

So this one's written in Rust. It keeps the part GNOME gets right, the Print key and its screenshot UI, and adds the features I was missing.

## What it does today

**Screenshots**
- Press <kbd>Print</kbd> and the screen freezes. Drag out a region or pick the whole screen, using the same panel and the same keys as GNOME's tool.
- The screenshot is copied to the clipboard and saved as a PNG in `~/Pictures/Screenshots`. A notification opens it or shows it in Files, and you hear GNOME's shutter sound.
- Your last selection is remembered, so capturing the same area again is just <kbd>Print</kbd>, <kbd>Enter</kbd>.

**Screen recording**
- Press <kbd>V</kbd> in the panel to switch to recording, then <kbd>Enter</kbd>. Record a region or the whole screen.
- **Microphone and desktop sound,** separately or together, mixed into one track. Pick which microphone from the ▾ menu. Desktop sound follows your default output, so plugging in headphones mid-recording just works.
- **Show Pointer** on or off.
- Press <kbd>Print</kbd> again to stop, or use the stop button in GNOME's top-bar indicator. You get an MP4 (H.264 and AAC) in `~/Videos/Screencasts`.
- **Hardware encoding** on Intel graphics through VA-API, at up to 30 fps. Like GNOME's recorder, Flick keeps each frame at the moment it appeared on screen, so nothing is dropped or doubled to fit a fixed rate. Without VA-API, Flick falls back to x264.
- **Crash-safe files:** Flick records into Matroska and turns it into an MP4 when you stop, which takes about a second and doesn't re-encode. If Flick crashes or is killed mid-recording, the `.mkv` stays playable.
- **It doesn't lose your recording.** If a microphone is missing, Flick records without it and tells you. If you log out or the app is told to quit, the recording is finished first.

**Everything in one small app.** Flick is a single process that waits in the background at about 0% CPU, so <kbd>Print</kbd> opens the panel in a fraction of a second.

## Resource usage

Measured on the laptop Flick is built for: a 12th-gen Intel Core i7-1255U with Iris Xe graphics and 16 GB of RAM, running Ubuntu 24.04 with GNOME 46 on Wayland. The screen is 1920×1080 at 144 Hz. Other heavy work was running in the background during every run, so the numbers are on the pessimistic side.

### Compared with GNOME's built-in recorder

The two recorders took turns, twice each, recording the same thing: a 1080p test video playing full screen, with the pointer shown and no sound. GNOME's recorder was started through the same service its <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Alt</kbd>+<kbd>R</kbd> recorder uses, with its default settings. Each figure is the average over the steady part of each 70-second recording. Other work kept the load average at 11–16, the same for both.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/cpu-vs-gnome-dark.svg">
  <img src="docs/images/cpu-vs-gnome-light.svg" alt="CPU used while recording the full screen with a 1080p video playing: Flick 9.6% of one core in total (4.8% its own process, 4.8% extra for GNOME Shell); GNOME's recorder 95.9% (85.2% its own process, 10.7% extra for GNOME Shell)." width="720">
</picture>

GNOME's recorder encodes H.264 on the CPU (openh264) and needs most of a core to keep up with a 1080p video. Flick does the colour conversion and encoding on the GPU through VA-API, so recording the same screen costs **about a tenth as much: 10% of one core against 96%**. Half of Flick's share is GNOME Shell's work handing over the frames. An earlier session gave 12% against 95%.

| | Flick | GNOME's recorder |
|---|---|---|
| CPU, the recorder's own process | 4.8% of one core (95th percentile 6.4%) | 85% (95th percentile 102%) |
| Extra CPU for GNOME Shell | 4.8% | 10.7% |
| H.264 encoder | Intel GPU (VA-API), High profile | CPU (openh264), Constrained Baseline profile |
| File size, 1080p video | 37–40 MB per minute | 52–55 MB per minute |
| Memory while recording | 197 MB (the whole app, which stays running) | 166 MB (a helper that exits after recording) |
| Video frames missed | 9% and 16% | 8% and 13% |
| Frames that repeat the one before | 3.7% | 4–6% |

Flick's files were about 30% smaller, with no visible difference on the test pattern.

**Smoothness.** Both recorders keep each frame at the moment it appeared, up to 30 a second. In this session both missed 8–16% of the video's frames because of the load. Round by round, Flick missed 1–2 points more than GNOME, which is less than GNOME's own variation between sessions: it missed 6% in a quieter one.

Flick used to write a constant 30 fps. When two frames landed in the same 1/30 s slot, one was dropped and the next slot repeated a frame, so 9–13% of frames were doubled and the same number lost, against GNOME's 6% in that session. That's fixed: Flick now repeats a frame as rarely as GNOME.

In an earlier, busier pair of runs (load average 16–23, before that fix), GNOME's recorder used 96% of a core, and Flick used 14% while recording an area with the microphone on. Both lost a lot of frames under that load: Flick 14% and 53% in its two runs, GNOME 15% and 29%.

### Flick on its own

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/memory-dark.svg">
  <img src="docs/images/memory-light.svg" alt="Flick's resident memory while idle, after each step, now and before the memory fixes: fresh start 49 MB and 49 MB; after 3 screenshots 78 MB and 183 MB; after a recording 113 MB and 211 MB; after 3 more screenshots 113 MB and 249 MB." width="720">
</picture>

Flick now draws its panel with GTK's software renderer, so it never loads the GPU drawing libraries (Mesa) that GTK's default renderer brings in and keeps. It also stops the system allocator from keeping the memory of freed screen images. Idle after screenshots and a recording, it holds **113 MB, of which 34 MB is its own**. The rest is shared libraries (other apps use them too), and the system can reclaim those pages when it needs them. The panel also opens a little faster than before.

| | Measured |
|---|---|
| Idle in the background | 0% CPU, 49 MB resident (29 MB proportional) |
| Idle after screenshots and a recording | 113 MB resident, 34 MB of it Flick's own (was 183–249 MB) |
| <kbd>Print</kbd> → frozen screen with the panel | 160–340 ms in everyday use, 410–570 ms during a busy run |
| Capture → image on the clipboard | 11–33 ms |
| Capture → PNG saved | 34–90 ms |
| CPU while recording 1080p30 with the mic, during a big C++ build | 12.3% of one core for Flick (95th percentile 14.9%), plus 6% for GNOME Shell and PipeWire |
| Memory while recording, before the memory fixes | 200–250 MB resident |
| <kbd>Enter</kbd> → recording starts | 0.4–0.9 s, and up to 2.3 s on a very busy machine |
| Killed with `kill -9` after a minute of recording | the `.mkv` left behind decodes completely: 1,741 frames plus stereo AAC |

**Still being worked on:**
- After the first recording, the FFmpeg libraries behind the AAC sound encoder stay loaded (24 MB resident, 5.5 MB of it Flick's own). A lighter encoder would avoid that.
- Recording starts 0.4–0.9 s after <kbd>Enter</kbd>, where the goal is under 0.25 s.
- Under load, Flick may still miss slightly more of a video's frames than GNOME's recorder (1–2 points in the last session); a quieter comparison will tell.
- Each frame is stamped when it reaches Flick, not when GNOME captured it, so frame timing is a little less even than GNOME's. Using GNOME's own capture times is next.

This section will be updated with new numbers as these are fixed.

The raw measurements and how they were taken are in [`docs/spikes/`](docs/spikes/).

## Install

Flick is tested on **Ubuntu 24.04 with GNOME 46 on Wayland**. Hardware encoding is tested on Intel graphics. Other GPUs should fall back to software encoding, but that's untested. X11 sessions and other desktops aren't supported yet.

**1. Install the build tools and libraries**

```sh
sudo apt install build-essential pkg-config \
  libgtk-4-dev libadwaita-1-dev \
  libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
  gstreamer1.0-pipewire gstreamer1.0-plugins-good gstreamer1.0-plugins-bad \
  gstreamer1.0-plugins-ugly gstreamer1.0-libav intel-media-va-driver
```

You also need Rust. If you don't have it, install it with [rustup](https://rustup.rs).

**2. Build and install it for your user**

```sh
git clone https://github.com/Khandakar227/flick-screen-recorder.git
cd flick-screen-recorder
./scripts/dev-install.sh
```

This builds a release binary and installs it to `~/.local/bin/flick`. It also adds Flick to your app grid and to autostart, so it's running in the background after you log in.

**3. Start it once**

Run `flick` or open it from the app grid. It asks **"Use Print for Flick?"** Choose *Use Print* and the Print key opens Flick instead of GNOME's tool. The first time you capture, GNOME asks which screen Flick may record. Flick remembers your answer, so you won't see that again.

### Going back to GNOME's tool, or uninstalling

```sh
flick --restore-shortcuts   # Print opens GNOME's screenshot tool again
flick --quit
rm ~/.local/bin/flick \
   ~/.local/share/applications/io.github.khandakar227.Flick.desktop \
   ~/.config/autostart/io.github.khandakar227.Flick.desktop \
   ~/.local/share/icons/hicolor/scalable/apps/io.github.khandakar227.Flick.svg
rm -r ~/.config/flick ~/.local/state/flick   # settings and remembered choices
```

## Using Flick

Press <kbd>Print</kbd>, then:

| Key | Action |
|---|---|
| <kbd>Enter</kbd>, <kbd>Space</kbd>, <kbd>Ctrl</kbd>+<kbd>C</kbd> | Take the screenshot, or start recording |
| <kbd>S</kbd> / <kbd>C</kbd> | Select an area / capture the whole screen |
| <kbd>V</kbd> | Switch between screenshot and recording |
| <kbd>P</kbd> | Show the pointer in the recording |
| <kbd>M</kbd> / <kbd>A</kbd> | Microphone on or off / desktop sound on or off |
| Arrow keys | Move the selection by 1 px, or 10 px with <kbd>Shift</kbd>; in screen mode, pick a monitor |
| <kbd>Esc</kbd> | Close |
| <kbd>Print</kbd> while recording | Stop and save |

Drag inside the selection to move it, and drag its corners to resize it. A small readout shows its size in pixels. The sound buttons appear in recording mode. Your choices for sound and pointer are remembered.

**Command line**

| Command | What it does |
|---|---|
| `flick --screenshot` | Open the capture panel (this is what Print runs) |
| `flick --record` | Open the panel in recording mode, or stop a recording |
| `flick --restore-shortcuts` | Give the Print key back to GNOME |
| `flick --background` | Start Flick without opening anything |
| `flick --quit` | Quit Flick, finishing a recording first |

**Where files go:** screenshots go to `~/Pictures/Screenshots` and recordings to `~/Videos/Screencasts`. Both use GNOME's own naming, such as `Screenshot from 2026-11-26 21-01-34.png`. If your administrator turned off saving to disk (GNOME's lockdown setting), screenshots only go to the clipboard.

## How it works

Flick is one GTK 4 and libadwaita app. It sees the screen only through the standard ScreenCast portal, so it needs no special permissions. The Print key is an ordinary GNOME custom shortcut that Flick sets up, and gives back on request.

**Screenshots.** Print runs `flick --screenshot`, which hands the request to the Flick that's already running. That instance grabs a single frame through the ScreenCast portal, reusing the permission GNOME granted the first time. It shows the frame frozen under the selection overlay, the same way GNOME's own tool does. GNOME 46 doesn't draw anything behind a fullscreen window, so a live, see-through overlay isn't possible. Capturing just crops that frame, so the result is pixel-exact and immediate.

**Recordings.** When you press Enter, the overlay fades away and Flick opens a screen share. Frames arrive from PipeWire as GPU buffers and stay on the GPU all the way to the encoder:

```mermaid
flowchart LR
    S["Screen share<br/>(PipeWire, DMA-BUF)"] --> C["Crop and convert<br/>(VA-API, on the GPU)"]
    C --> R["Constant 30 fps"] --> E["H.264<br/>(Intel low-power encoder)"]
    M["Microphone"] --> X["Mixer"]
    D["Desktop sound"] --> X
    X --> A["AAC, 160 kb/s"]
    E --> K[("Recording.mkv")]
    A --> K
    K -- "Print to stop" --> P[("Recording.mp4<br/>no re-encode")]
```

When nothing on screen changes, GNOME sends no frames, so Flick repeats the last one to keep the video's timing true. Sound comes from PipeWire too: the microphone you picked, plus whatever your default output is playing.

**One decision-maker.** All the flow logic (idle, grabbing, selecting, saving, starting, recording, stopping) lives in one small state machine with no UI code in it. Its tests run every sequence of up to five events, about 1.1 million of them, and check that Flick always gets back to idle, never stops a recording that isn't running, and frees its memory after each capture.

The full design, including the decisions made along the way and why, is in [`PLAN.md`](PLAN.md). Measurements and experiments are in [`docs/spikes/`](docs/spikes/).

## Roadmap

- [x] **Phase 1:** a capture panel that feels like GNOME's, frozen screenshots, Print-key setup
- [x] **Phase 2:** screen recording with hardware H.264, crash-safe files, stopping from GNOME's indicator
- [x] **Phase 3:** microphone and desktop sound, choice of microphone, survives devices coming and going
- [ ] **Phase 4: mouse effects.** A smooth cursor, zoom that follows your clicks, and click highlights, drawn live with a short look-ahead so the zoom starts before you click. This comes with a small GNOME Shell add-on, shipped inside Flick, that reports clicks and puts a timer and stop button in the top bar.
- [ ] **Phase 5:** a settings window, window screenshots, a `.deb` package, recovering recordings after a crash, and testing with multiple monitors and fractional scaling

## Development

```sh
cargo test                                   # unit and pipeline tests
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

The tests need a running Wayland session, because one of them builds the real GTK panel. The recording tests use GStreamer's test sources, so they never capture your screen. Set `FLICK_TIMING=1` in Flick's environment to log how long each step takes, plus its memory use after each capture.

```
src/
  app.rs           wiring: command line, portal calls, effects
  controller.rs    the state machine
  portal.rs        ScreenCast portal: one-frame grab, screen share for recording
  record/          recording pipeline, sound, encoder choice, MKV → MP4
  ui/              overlay, panel, selection canvas, welcome window
  selection.rs     selection geometry, kept free of GTK
  shortcuts.rs     taking over the Print key, and giving it back
```

## License

Flick is free software, released under the [GNU General Public License v3.0 or later](LICENSE).
