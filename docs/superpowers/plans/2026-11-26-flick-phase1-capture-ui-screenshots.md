# Flick Phase 1 — Capture UI and Screenshots: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Pressing Print opens Flick's GNOME-style capture overlay over the live screen; the screen is grabbed when you confirm. You pick a region or a whole screen, and the result is saved to `~/Pictures/Screenshots` and copied to the clipboard, with a notification.

**Architecture:**
- **One Rust binary, `flick`.** It's a GTK4 `GApplication` that stays running in the background with no window. `flick --screenshot`, the command the Print shortcut runs, forwards to the running instance.
- **Pure-logic modules hold all the behaviour and are unit-tested:** geometry, selection, image, output, config, shortcuts, controller, keys.
- **Thin GTK modules** draw the overlay and panel and call the Screenshot portal.

**Tech stack:** Rust (stable); `gtk4` 0.9 (feature `v4_14`); `libadwaita` 0.7 (`v1_5`); `ashpd` 0.9 (Screenshot portal); `png` 0.17; `serde` + `toml`; `tempfile` (tests).

**Spec:** `PLAN.md`, sections 1, 3, 5.1–5.3, 5.6, 6.1, 6.5, 7, 9 (Phase 1), 10 (S4, S5). Read it before starting. Phases 2–5 get their own plans.

## Global constraints

- **Target:** Ubuntu 24.04, GNOME 46 on Wayland, GTK 4.14, libadwaita 1.5, GLib 2.80. No other systems.
- **App ID:** `io.github.flick.Flick`, one constant `APP_ID` in `src/app.rs`. It's a placeholder; renaming it later must be a one-line change.
- **One application.** A single binary `flick`, single instance via `GApplication`. Flick starts no other processes of its own.
- **Licence undecided.** Nothing is copied from GNOME Shell's source, CSS or icons. Reading it as a reference is fine.
- **Icons come from the installed Adwaita theme, exactly these names:**

  | Control | Icon name |
  |---|---|
  | Selection | `selection-mode-symbolic` |
  | Screen | `video-display-symbolic` |
  | Window | `focus-windows-symbolic` |
  | Screenshot mode | `camera-photo-symbolic` |
  | Record mode | `camera-video-symbolic` |
  | Close | `window-close-symbolic` |

- **File names:** `Screenshot from YYYY-MM-DD HH-MM-SS.png` in `<XDG Pictures>/Screenshots`. If the name is taken, add `-1`, `-2` and so on before `.png`.
- **Notification text, exact:**
  - title `Screenshot captured`
  - body `You can paste the image from the clipboard.`
  - button `Show in Files`
  - error title `Screenshot failed`
- **Idle:** no timers or polling while no overlay is open. No GStreamer in Phase 1.
- **Phase 1 scope on the panel:**
  - Record mode, Window mode and Show Pointer are present but greyed out (Show Pointer is hidden).
  - ⚙ Settings isn't shown.
  - Window's tooltip: `Window screenshots need Flick's GNOME add-on`. Record's tooltip: `Recording arrives in a later version`.
- **Performance (spec §7):**
  - hotkey → overlay visible ≤ 150 ms
  - capture → clipboard set and file saved ≤ 1.5 s (GNOME's portal grab is about 1 s of this)
  - idle: 0% CPU and ≤ 60 MB memory
- **Every commit message ends with** `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review focus

Failure modes the spec implies but no ordinary test would hit, most likely first. Each one has a test in the task that owns the code.

1. **Clipboard empty after the overlay closes.** On Wayland the clipboard can only be set while one of Flick's windows has keyboard focus. Expected: pasting into another app after the overlay is gone works. Covered by Task 8 (`grab_ok_saves_before_hiding`), the veil in Task 11, and a manual paste check in Task 13.
2. **Screenshot pixels and selection coordinates disagree** (HiDPI or fractional scaling, monitors left of or above the primary). Expected: the saved image is exactly the selected area. Covered by Task 2 (`image_scale_*`, `to_image_px_*`, `negative_origin_*`).
3. **The path to `flick` contains spaces or shell characters.** Expected: spaces work; quotes, `$`, backslash, backtick or newline are refused with an error, never a broken Print key. Covered by Task 7 (`command_quotes_path_with_spaces`, `command_rejects_shell_characters`).
4. **Saving fails or collides** (folder missing, folder read-only, two screenshots in the same second). Expected: the folder is created, a `-1` suffix is added, and on failure the image is still on the clipboard and the error notification says why. Covered by Task 5 (`save_*`) and Task 8 (`save_error_notifies`).
5. **Stale or corrupt saved state** (garbage in config, a saved selection on a monitor that's gone or off-screen). Expected: defaults, or the selection clamped onto the monitor; never a crash. Covered by Task 6 (`load_corrupt_returns_default`) and Task 3 (`initial_outside_bounds_is_clamped`, `restore_ignores_unknown_monitor`).

---

## Revision (2026-11-26, after spikes S5b and S7 — supersedes conflicting text below)

The live overlay is impossible on GNOME 46 (it draws nothing behind a fullscreen window). The user chose a **frozen overlay from one ScreenCast frame, keeping GNOME's sharing pill**. Changes to the tasks below:

- **Task 8 (controller):** grab first.

  | From | Event | To | Effects |
  |---|---|---|---|
  | Idle | ScreenshotRequested | Grabbing | `[StartGrab]` |
  | Grabbing | GrabFinished(Ok) | Selecting | `[ShowOverlay]` |
  | Grabbing | GrabFinished(Err(m)) | Idle | `[NotifyError(m)]` |
  | Selecting | Capture | Saving | `[StartSave, HideOverlay]` |
  | Selecting | Cancel | Idle | `[HideOverlay]` |
  | Saving | SaveFinished(…) | Idle | `[NotifySaved]` / `[NotifyError]` |

  `VeilOverlay` is removed. The tests become `print_starts_grab`, `grab_ok_shows_overlay`, `grab_error_notifies`, `capture_saves_before_hiding` (asserts exactly `[StartSave, HideOverlay]`), `cancel_hides`, `save_ok_notifies`, `save_error_notifies`, `print_while_busy_is_ignored`, `stray_events_are_ignored`.
- **Task 10 (grab):** `portal::grab_screen(token: Option<String>) -> Result<Grab, String>`. It uses a ScreenCast session:
  - monitor source, `CursorMode::Hidden`, `PersistMode::ExplicitlyRevoked`, the saved restore token
  - one frame through `pipewiresrc fd=… path=… always-copy=true ! videoconvert ! video/x-raw,format=RGBA ! appsink max-buffers=1 drop=true sync=false`
  - then the session is closed

  `Grab { image: RgbaImage, token: Option<String>, stream_origin: Option<(i32, i32)> }`. The pure helper `pack_rgba(w, h, stride, data) -> RgbaImage` drops row padding (test `pack_rgba_drops_row_padding`). `uri_to_path` and the Screenshot portal are removed. `gstreamer` and `gstreamer-app` 0.23 become dependencies.
- **Task 11 (overlay):**
  - `Overlay::show(app, frozen: Rc<Frozen>, layout, initial, token, on_command)`, with `Frozen { image: Rc<RgbaImage>, texture: gdk::Texture }`.
  - The canvas first draws the frozen texture over the whole window with `append_scaled_texture` (Nearest).
  - Windows are matched to GDK monitors **by connector**, and the layout holds only the streamed monitor.
  - `veil` is removed.
- **Task 13 (wiring):**
  - `StartGrab` runs `grab_screen` with the token from `UiState.screencast_token` (a new `Option<String>` field), saving any new token. The streamed monitor is the GDK monitor whose origin equals `stream_origin` (default: the first monitor).
  - `capture::store(image: &RgbaImage, px, dir, done)` always encodes; there's no PNG to reuse.
  - Targets: hotkey → frozen overlay visible ≤ 200 ms; capture → clipboard set and file saved ≤ 150 ms.
- **Global constraint "No GStreamer in Phase 1"** no longer applies. GStreamer is initialised once at startup; idle must still be 0% CPU.

## File structure

```
Cargo.toml
src/
  main.rs          entry; records FLICK_T0; runs app
  app.rs           APP_ID, GApplication setup, command line, app actions, effect dispatch
  timing.rs        FLICK_TIMING latency marks
  geometry.rs      Point, Rect, PxRect, Monitor, Layout, logical↔image mapping      (pure)
  selection.rs     SelectionModel: create/move/resize/nudge/clamp, saved-selection restore (pure)
  image.rs         RgbaImage, PNG decode, crop, fast PNG encode                     (pure)
  output.rs        screenshot folder, file stem, unique save                         (pure + fs)
  config.rs        Config, UiState, load/save TOML                                   (pure + fs)
  shortcuts.rs     GNOME custom-shortcut install/restore behind a KeySettings trait
  controller.rs    Phase 1 state machine                                             (pure)
  keys.rs          key → Command mapping                                             (pure)
  capture.rs       CaptureTarget → PxRect; crop + clipboard + background save
  portal.rs        Screenshot portal grab (ashpd), uri → path
  notify.rs        saved/error notifications, open-file / show-in-files actions
  ui/mod.rs
  ui/overlay.rs    one fullscreen window per monitor; owns SelectionModel; input
  ui/canvas.rs     SelectionCanvas widget: dim over the live screen, handles, size readout
  ui/panel.rs      the bottom panel
  ui/first_run.rs  welcome window
  ui/style.css
data/io.github.flick.Flick.desktop.in
scripts/dev-install.sh
docs/spikes/phase1.md
```

---

### Task 0: Toolchain and app skeleton

**Files:**
- Create: `Cargo.toml`, `.gitignore`, `src/main.rs`, `src/app.rs`, `data/io.github.flick.Flick.desktop.in`, `scripts/dev-install.sh`

**Interfaces:**
- Produces:
  - `app::APP_ID: &str = "io.github.flick.Flick"`
  - `app::run() -> glib::ExitCode`
  - Command-line options `--screenshot`, `--restore-shortcuts`, `--background`, `--quit`. Handled in the primary instance via `ApplicationFlags::HANDLES_COMMAND_LINE`, through `fn handle_command_line(app: &adw::Application, cmd: &gio::ApplicationCommandLine) -> glib::ExitCode`.

- [ ] **Step 1: Install prerequisites.** The user runs these, because they need sudo and network access:

```bash
sudo apt install libgtk-4-dev libadwaita-1-dev pkg-config
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --component clippy,rustfmt
```

  Expected: `pkg-config --modversion gtk4` prints `4.14.x` and `cargo --version` works in a new shell.

- [ ] **Step 2: Initialise the repo.** Run `git init`. In `.gitignore`, ignore `/target`. Commit `PLAN.md` and `docs/` as they are: `git add PLAN.md docs && git commit -m "docs: design and phase 1 plan"`.

- [ ] **Step 3: Write `Cargo.toml`.**
  - Package `flick`, edition 2021.
  - Dependencies: `gtk = { package = "gtk4", version = "0.9", features = ["v4_14"] }`, `adw = { package = "libadwaita", version = "0.7", features = ["v1_5"] }`, `ashpd = "0.9"`, `png = "0.17"`, `serde = { version = "1", features = ["derive"] }`, `toml = "0.8"`.
  - Dev-dependency: `tempfile = "3"`.
  - If `ashpd`'s default runtime turns out to be tokio, switch it to the async-io/async-std feature. It must run under `glib::MainContext::spawn_local`.

- [ ] **Step 4: Implement the skeleton in `src/main.rs` and `src/app.rs`.**
  - `run()` builds an `adw::Application` with `APP_ID` and `HANDLES_COMMAND_LINE`, and registers the four options with `add_main_option`.
  - On `startup`, call `app.hold()` once and load `ui/style.css`; for now `style.css` is an empty file under `src/ui/`.
  - On `command-line`:
    - `--quit` → `app.quit()`
    - `--screenshot` → `eprintln!("flick: screenshot requested")`
    - `--background` → nothing
    - `--restore-shortcuts` → `eprintln!("flick: restore requested")`
    - no option → the same as `--screenshot`

    Later tasks replace these placeholders.
  - Return `ExitCode::SUCCESS`.

- [ ] **Step 5: Write the desktop file and install script.**
  - `data/io.github.flick.Flick.desktop.in` contains: `Name=Flick`, `Comment=Take screenshots and record your screen`, `Exec=@BIN@`, `Icon=camera-photo`, `Type=Application`, `Categories=Utility;GTK;`, `StartupNotify=true`.
  - `scripts/dev-install.sh` does this:
    1. runs `cargo build --release`
    2. copies `target/release/flick` to `~/.local/bin/flick`
    3. writes the desktop file to `~/.local/share/applications/io.github.flick.Flick.desktop`, replacing `@BIN@` with `$HOME/.local/bin/flick`
    4. writes an autostart copy to `~/.config/autostart/io.github.flick.Flick.desktop`, with `Exec=$HOME/.local/bin/flick --background` and `X-GNOME-Autostart-enabled=true`

- [ ] **Step 6: Verify single-instance forwarding.**

Run: `./scripts/dev-install.sh && (~/.local/bin/flick --background &) && sleep 1 && ~/.local/bin/flick --screenshot; echo "client exit=$?"`
Expected: the first process prints `flick: screenshot requested`; the client prints `client exit=0` and exits. `~/.local/bin/flick --quit` stops the primary.

- [ ] **Step 7: Commit.** `git add -A && git commit -m "feat: app skeleton with single-instance command line"`

---

### Task 1: Spikes S4 and S5 (throwaway; this task gates Task 11)

**Files:**
- Create (throwaway, never committed): `examples/spike_s4.rs`, `examples/spike_s5.rs`
- Create (committed): `docs/spikes/phase1.md`

**Interfaces:**
- Produces: the findings in `docs/spikes/phase1.md`. Tasks 10, 11 and 13 read them.

- [ ] **Step 1: S4, the Screenshot portal.** In `examples/spike_s4.rs`, call `ashpd::desktop::screenshot::Screenshot::request().interactive(false).modal(false).send().await?.response()?` ten times, five seconds apart. Print each call's latency in ms, the returned URI, and the decoded PNG size. Record in `docs/spikes/phase1.md`:
  - (a) whether the first call shows a permission dialog, and what it names the app
  - (b) whether GNOME flashes the screen or plays a shutter sound
  - (c) whether the mouse pointer is in the image
  - (d) where the file is written, and whether GNOME deletes it later
  - (e) the median and worst latency
  - (f) image size compared with the 1920×1080 logical layout

- [ ] **Step 2: S5, the overlay window.** `examples/spike_s5.rs` is a `GApplication` with `HANDLES_COMMAND_LINE`:
  - On `--show`, it creates a `gtk::Window` with no decorations, filled with a solid dark colour, calls `fullscreen_on_monitor` on the first monitor, then `present()`. If the forwarded command line has an activation token, call `set_startup_id(token)` first, where the token is `XDG_ACTIVATION_TOKEN` or `DESKTOP_STARTUP_ID`.
  - Esc closes the window.
  - Print a latency: the client passes `glib::monotonic_time()` in the env var `FLICK_T0`; read it with `cmd.getenv`, and print `after-paint − FLICK_T0` from the window's frame clock on the first `after-paint`.
  - Bind a temporary GNOME custom shortcut, `<Super>F12` → `/abs/path/target/debug/examples/spike_s5 --show`. With Text Editor focused, press it 10 times.
  - Record:
    - (a) whether the window appears on top and covers the top bar
    - (b) whether it has keyboard focus (Esc works without clicking)
    - (c) whether GNOME animates it in
    - (d) which activation env vars the forwarded command line carried
    - (e) the median and worst latency
  - Remove the temporary shortcut afterwards.

- [ ] **Step 3: Decide and record.** In `docs/spikes/phase1.md`, write one line per decision:
  - Show Pointer: hide it in screenshot mode, the default unless S4 found a way to control the pointer.
  - Portal file: delete after reading, the default unless S4(d) says GNOME already does.
  - Overlay technique: confirmed, or blocked.

  **Gate:** if S5 (a) or (b) fails, stop and bring the findings to the user before Task 11. The spec's add-on fallback only covers animation, not focus or stacking.

- [ ] **Step 4: Delete the examples and commit the findings.** `rm examples/spike_s4.rs examples/spike_s5.rs && git add docs/spikes/phase1.md && git commit -m "docs: phase 1 spike findings (S4, S5)"`

---

### Task 2: Geometry

**Files:**
- Create: `src/geometry.rs` (tests in a `#[cfg(test)] mod tests` at the bottom, as in every pure module)

**Interfaces:**
- Produces:
  - `Point { x: f64, y: f64 }` with `Point::new`.
  - `Rect { x, y, w, h: f64 }`, with `Rect::new`, `Rect::from_points(a: Point, b: Point) -> Rect` (normalised), `contains(&self, p: Point) -> bool`, `clamp_within(&self, bounds: &Rect) -> Rect` (moves the rect inside; if it's larger than `bounds` it becomes `bounds`), and `offset(&self, dx: f64, dy: f64) -> Rect`.
  - `PxRect { x, y, w, h: u32 }`.
  - `Monitor { connector: String, logical: Rect, scale: f64 }`.
  - `Layout { monitors: Vec<Monitor> }`, with `bounds() -> Rect` (the union), `monitor_at(p: Point) -> Option<usize>`, `local_to_global(idx: usize, r: &Rect) -> Rect`, and `neighbor(idx: usize, dir: Direction) -> Option<usize>`. `neighbor` picks the nearest monitor whose centre lies strictly in that direction.
  - `enum Direction { Left, Right, Up, Down }`.
  - `image_scale(bounds: &Rect, image_w: u32, image_h: u32) -> Result<f64, GeometryError>`: image pixels per logical pixel. `Err(GeometryError::AspectMismatch)` if the horizontal and vertical ratios differ by more than 1%.
  - `to_image_px(global: &Rect, bounds: &Rect, scale: f64, image_w: u32, image_h: u32) -> PxRect`. It rounds outward: `x0 = floor((x − bounds.x)·s)`, `x1 = ceil((x + w − bounds.x)·s)`, and the same for y. The result is clamped to the image, with w and h at least 1.

- [ ] **Step 1: Write the failing tests.** Put the two layouts below in `#[cfg(test)] pub(crate) mod fixtures` inside `geometry.rs`, so Tasks 3 and 13 reuse them.

```rust
pub(crate) fn one_1080p() -> Layout { Layout { monitors: vec![Monitor { connector: "eDP-1".into(), logical: Rect::new(0., 0., 1920., 1080.), scale: 1.0 }] } }
pub(crate) fn two_side_by_side() -> Layout { Layout { monitors: vec![
    Monitor { connector: "A".into(), logical: Rect::new(0., 0., 1920., 1080.), scale: 1.0 },
    Monitor { connector: "B".into(), logical: Rect::new(1920., 0., 1280., 1024.), scale: 1.0 }] } }

#[test] fn from_points_normalizes() { assert_eq!(Rect::from_points(Point::new(10., 20.), Point::new(4., 6.)), Rect::new(4., 6., 6., 14.)); }
#[test] fn clamp_within_moves_inside() { let b = Rect::new(0., 0., 1920., 1080.); assert_eq!(Rect::new(1900., 1070., 100., 50.).clamp_within(&b), Rect::new(1820., 1030., 100., 50.)); }
#[test] fn clamp_within_shrinks_oversized() { let b = Rect::new(0., 0., 1920., 1080.); assert_eq!(Rect::new(-10., -10., 3000., 2000.).clamp_within(&b), b); }
#[test] fn image_scale_1x() { assert_eq!(image_scale(&one_1080p().bounds(), 1920, 1080).unwrap(), 1.0); }
#[test] fn image_scale_2x() { assert_eq!(image_scale(&Rect::new(0., 0., 1280., 800.), 2560, 1600).unwrap(), 2.0); }
#[test] fn image_scale_fractional_125() { assert_eq!(image_scale(&Rect::new(0., 0., 1536., 864.), 1920, 1080).unwrap(), 1.25); }
#[test] fn image_scale_rejects_aspect_mismatch() { assert!(image_scale(&Rect::new(0., 0., 1920., 1080.), 1920, 1200).is_err()); }
#[test] fn to_image_px_second_monitor() {
    let l = two_side_by_side(); let g = l.local_to_global(1, &Rect::new(100., 100., 200., 100.));
    assert_eq!(to_image_px(&g, &l.bounds(), 1.0, 3200, 1080), PxRect { x: 2020, y: 100, w: 200, h: 100 }); }
#[test] fn to_image_px_rounds_outward() { assert_eq!(to_image_px(&Rect::new(0.5, 0.5, 10.3, 10.3), &Rect::new(0., 0., 1536., 864.), 1.25, 1920, 1080), PxRect { x: 0, y: 0, w: 14, h: 14 }); }
#[test] fn negative_origin_monitor_left_of_primary() {
    let l = Layout { monitors: vec![
        Monitor { connector: "L".into(), logical: Rect::new(-1280., 0., 1280., 1024.), scale: 1.0 },
        Monitor { connector: "P".into(), logical: Rect::new(0., 0., 1920., 1080.), scale: 1.0 }] };
    let g = l.local_to_global(1, &Rect::new(0., 0., 10., 10.));
    assert_eq!(to_image_px(&g, &l.bounds(), 1.0, 3200, 1080), PxRect { x: 1280, y: 0, w: 10, h: 10 }); }
#[test] fn monitor_at_and_neighbor() {
    let l = two_side_by_side();
    assert_eq!(l.monitor_at(Point::new(2000., 10.)), Some(1)); assert_eq!(l.monitor_at(Point::new(2000., 1050.)), None);
    assert_eq!(l.neighbor(0, Direction::Right), Some(1)); assert_eq!(l.neighbor(0, Direction::Left), None); }
```

- [ ] **Step 2: Run the tests and confirm they fail.** Run: `cargo test geometry`. Expected: compile errors (the types don't exist yet).
- [ ] **Step 3: Implement `src/geometry.rs`** to the Interfaces above, and add `mod geometry;` to `main.rs`. Derive `Debug, Clone, Copy, PartialEq` on `Point`, `Rect` and `PxRect`.
- [ ] **Step 4: Run the tests and confirm they pass.** Run: `cargo test geometry`. Expected: 11 passed.
- [ ] **Step 5: Commit.** `git add src && git commit -m "feat: geometry and logical-to-image mapping"`

---

### Task 3: Selection model

**Files:**
- Create: `src/selection.rs`

**Interfaces:**
- Consumes: `geometry::{Point, Rect, Layout}`; `geometry::fixtures::one_1080p` (tests).
- Produces:
  - `SavedSelection { connector: String, x: f64, y: f64, w: f64, h: f64 }`, deriving `Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize`.
  - `const HANDLE_HIT_RADIUS: f64 = 16.0` and `const CLICK_THRESHOLD: f64 = 4.0` (logical px).
  - `enum Handle { TopLeft, TopRight, BottomLeft, BottomRight }` and `enum DragKind { Create, Move, Resize(Handle) }`.
  - `SelectionModel` methods:
    - `new(bounds: Rect, initial: Option<Rect>) -> Self`. `bounds` is the monitor in monitor-local logical coordinates. `initial` is clamped into bounds. `None` gives GNOME's default: x and y from 3/8 to 5/8 of the bounds.
    - `rect() -> Rect`
    - `hit_test(p: Point) -> DragKind`: a handle within `HANDLE_HIT_RADIUS` of a corner wins, then the inside of the rect is `Move`, and anything else is `Create`.
    - `begin_drag(p: Point)` and `begin_create(p: Point)`, which forces `Create`.
    - `update_drag(p: Point)` and `end_drag(p: Point)`.
    - `nudge(dx: f64, dy: f64)`.
    - `is_dragging() -> bool`.
  - **Create and resize** clamp the pointer into bounds and normalise. Resize uses the opposite corner as the anchor.
  - **Move** clamps the whole rect into bounds.
  - **A Create drag whose total travel is under `CLICK_THRESHOLD`** leaves the previous rect unchanged.
  - `restore(saved: &SavedSelection, layout: &Layout) -> Option<(usize, Rect)>`: the monitor index with that connector, plus the rect. `None` if the connector is gone.

- [ ] **Step 1: Write the failing tests.**

```rust
fn p(x: f64, y: f64) -> Point { Point::new(x, y) }
fn model() -> SelectionModel { SelectionModel::new(Rect::new(0., 0., 1920., 1080.), None) }
fn drag(m: &mut SelectionModel, a: Point, b: Point) { m.begin_drag(a); m.update_drag(b); m.end_drag(b); }

#[test] fn default_is_gnome_middle_box() { assert_eq!(model().rect(), Rect::new(720., 405., 480., 270.)); }
#[test] fn drag_on_empty_space_creates() { let mut m = model(); drag(&mut m, p(100., 100.), p(300., 250.)); assert_eq!(m.rect(), Rect::new(100., 100., 200., 150.)); }
#[test] fn drag_backwards_normalizes() { let mut m = model(); drag(&mut m, p(300., 250.), p(100., 100.)); assert_eq!(m.rect(), Rect::new(100., 100., 200., 150.)); }
#[test] fn tiny_drag_keeps_selection() { let mut m = model(); drag(&mut m, p(100., 100.), p(102., 101.)); assert_eq!(m.rect(), Rect::new(720., 405., 480., 270.)); }
#[test] fn drag_inside_moves() { let mut m = model(); drag(&mut m, p(800., 500.), p(900., 550.)); assert_eq!(m.rect(), Rect::new(820., 455., 480., 270.)); }
#[test] fn move_is_clamped() { let mut m = model(); drag(&mut m, p(800., 500.), p(3000., 3000.)); assert_eq!(m.rect(), Rect::new(1440., 810., 480., 270.)); }
#[test] fn corner_handle_resizes() { let mut m = model(); assert_eq!(m.hit_test(p(735., 405.)), DragKind::Resize(Handle::TopLeft));
    drag(&mut m, p(720., 405.), p(620., 305.)); assert_eq!(m.rect(), Rect::new(620., 305., 580., 370.)); }
#[test] fn outside_handle_radius_inside_rect_is_move() { assert_eq!(model().hit_test(p(737., 422.)), DragKind::Move); }
#[test] fn resize_past_opposite_corner_flips() { let mut m = model(); drag(&mut m, p(720., 405.), p(1300., 700.)); assert_eq!(m.rect(), Rect::new(1200., 675., 100., 25.)); }
#[test] fn create_is_clamped() { let mut m = model(); drag(&mut m, p(1800., 1000.), p(2500., 1500.)); assert_eq!(m.rect(), Rect::new(1800., 1000., 120., 80.)); }
#[test] fn begin_create_inside_rect_still_creates() { let mut m = model(); m.begin_create(p(800., 500.)); m.update_drag(p(850., 540.)); m.end_drag(p(850., 540.)); assert_eq!(m.rect(), Rect::new(800., 500., 50., 40.)); }
#[test] fn initial_outside_bounds_is_clamped() { let m = SelectionModel::new(Rect::new(0., 0., 1920., 1080.), Some(Rect::new(1800., 1000., 400., 300.))); assert_eq!(m.rect(), Rect::new(1520., 780., 400., 300.)); }
#[test] fn nudge_moves_and_clamps() { let mut m = model(); m.nudge(10., 0.); assert_eq!(m.rect().x, 730.); m.nudge(5000., 0.); assert_eq!(m.rect().x, 1440.); }
#[test] fn restore_ignores_unknown_monitor() {
    let layout = crate::geometry::fixtures::one_1080p();
    let s = SavedSelection { connector: "HDMI-1".into(), x: 1., y: 2., w: 3., h: 4. };
    assert_eq!(restore(&s, &layout), None);
    let s2 = SavedSelection { connector: "eDP-1".into(), ..s }; assert_eq!(restore(&s2, &layout), Some((0, Rect::new(1., 2., 3., 4.)))); }
```

- [ ] **Step 2: Run the tests and confirm they fail.** Run: `cargo test selection`. Expected: compile errors.
- [ ] **Step 3: Implement `src/selection.rs`** to the Interfaces.
- [ ] **Step 4: Run the tests and confirm they pass.** Run: `cargo test selection`. Expected: 14 passed.
- [ ] **Step 5: Commit.** `git add src && git commit -m "feat: selection model with create, move, resize, clamp"`

---

### Task 4: Image decode, crop, fast encode

**Files:**
- Create: `src/image.rs`

**Interfaces:**
- Consumes: `geometry::PxRect`.
- Produces:
  - `RgbaImage { width: u32, height: u32, data: Vec<u8> }`: tightly packed RGBA8 with stride `width*4`. Derives `Debug, Clone, PartialEq`.
  - `decode_png(bytes: &[u8]) -> Result<RgbaImage, ImageError>`. Uses `Transformations::EXPAND | STRIP_16`; RGB is converted to RGBA with alpha 255.
  - `crop(img: &RgbaImage, r: PxRect) -> Result<RgbaImage, ImageError>`. `Err(ImageError::OutOfBounds)` unless `r` lies fully inside.
  - `encode_png_fast(img: &RgbaImage) -> Result<Vec<u8>, ImageError>`, with `png::Compression::Fast`.

- [ ] **Step 1: Write the failing tests.**

```rust
fn checker(w: u32, h: u32) -> RgbaImage { let mut d = Vec::new(); for y in 0..h { for x in 0..w { d.extend_from_slice(&[x as u8, y as u8, 0, 255]); } } RgbaImage { width: w, height: h, data: d } }

#[test] fn png_roundtrip() { let img = checker(64, 32); assert_eq!(decode_png(&encode_png_fast(&img).unwrap()).unwrap(), img); }
#[test] fn crop_copies_the_right_pixels() {
    let c = crop(&checker(64, 32), PxRect { x: 10, y: 5, w: 3, h: 2 }).unwrap();
    assert_eq!((c.width, c.height), (3, 2)); assert_eq!(&c.data[0..4], &[10, 5, 0, 255]); assert_eq!(&c.data[20..24], &[12, 6, 0, 255]); }
#[test] fn crop_outside_is_error() { assert!(crop(&checker(64, 32), PxRect { x: 60, y: 0, w: 10, h: 1 }).is_err()); }
#[test] fn decode_rgb_expands_to_rgba() {
    let mut out = Vec::new(); { let mut e = png::Encoder::new(&mut out, 2, 1); e.set_color(png::ColorType::Rgb); e.set_depth(png::BitDepth::Eight);
      e.write_header().unwrap().write_image_data(&[1, 2, 3, 4, 5, 6]).unwrap(); }
    assert_eq!(decode_png(&out).unwrap().data, vec![1, 2, 3, 255, 4, 5, 6, 255]); }
#[test] #[ignore] fn encode_1080p_under_100ms() {
    let img = checker(1920, 1080); let t = std::time::Instant::now(); encode_png_fast(&img).unwrap();
    assert!(t.elapsed().as_millis() < 100, "took {:?}", t.elapsed()); }
```

- [ ] **Step 2: Run the tests and confirm they fail.** Run: `cargo test image::`. Expected: compile errors.
- [ ] **Step 3: Implement `src/image.rs`** to the Interfaces.
- [ ] **Step 4: Run the tests and confirm they pass.** Run: `cargo test image:: && cargo test --release -- --ignored encode_1080p_under_100ms`. Expected: 4 passed, then 1 passed.
- [ ] **Step 5: Commit.** `git add src && git commit -m "feat: png decode, crop and fast encode"`

---

### Task 5: Output naming and saving

**Files:**
- Create: `src/output.rs`

**Interfaces:**
- Produces:
  - `screenshots_dir(pictures: Option<&Path>, home: &Path) -> PathBuf`: `pictures.unwrap_or(home).join("Screenshots")`.
  - `screenshot_stem(t: &glib::DateTime) -> String`: `Screenshot from %Y-%m-%d %H-%M-%S`.
  - `save_screenshot(dir: &Path, stem: &str, png: &[u8]) -> io::Result<PathBuf>`. It creates `dir` with parents, then tries `stem.png`, `stem-1.png`, `stem-2.png`… using `OpenOptions::create_new`, so nothing is ever overwritten.

- [ ] **Step 1: Write the failing tests.**

```rust
#[test] fn stem_format() { let t = glib::DateTime::from_local(2026, 11, 26, 14, 3, 22.0).unwrap(); assert_eq!(screenshot_stem(&t), "Screenshot from 2026-11-26 14-03-22"); }
#[test] fn dir_uses_pictures_or_home() {
    assert_eq!(screenshots_dir(Some(Path::new("/p")), Path::new("/h")), PathBuf::from("/p/Screenshots"));
    assert_eq!(screenshots_dir(None, Path::new("/h")), PathBuf::from("/h/Screenshots")); }
#[test] fn save_creates_missing_dir() { let t = tempfile::tempdir().unwrap(); let p = save_screenshot(&t.path().join("a/b"), "S", b"x").unwrap();
    assert_eq!(p, t.path().join("a/b/S.png")); assert_eq!(std::fs::read(p).unwrap(), b"x"); }
#[test] fn save_adds_suffix_on_collision() { let t = tempfile::tempdir().unwrap(); let d = t.path();
    assert_eq!(save_screenshot(d, "S", b"1").unwrap(), d.join("S.png")); assert_eq!(save_screenshot(d, "S", b"2").unwrap(), d.join("S-1.png"));
    assert_eq!(save_screenshot(d, "S", b"3").unwrap(), d.join("S-2.png")); assert_eq!(std::fs::read(d.join("S.png")).unwrap(), b"1"); }
#[test] fn save_reports_unwritable_dir() { use std::os::unix::fs::PermissionsExt; let t = tempfile::tempdir().unwrap();
    std::fs::set_permissions(t.path(), std::fs::Permissions::from_mode(0o500)).unwrap(); assert!(save_screenshot(t.path(), "S", b"x").is_err()); }
```

- [ ] **Step 2: Run the tests and confirm they fail.** Run: `cargo test output`. Expected: compile errors.
- [ ] **Step 3: Implement `src/output.rs`** to the Interfaces.
- [ ] **Step 4: Run the tests and confirm they pass.** Run: `cargo test output`. Expected: 5 passed. Not when run as root, where `save_reports_unwritable_dir` can't fail.
- [ ] **Step 5: Commit.** `git add src && git commit -m "feat: screenshot naming and collision-safe save"`

---

### Task 6: Config and UI state

**Files:**
- Create: `src/config.rs`

**Interfaces:**
- Produces:
  - `Config { first_run_done: bool, screenshot_dir: Option<PathBuf>, shortcuts: Option<SavedShortcuts> }`.
  - `SavedShortcuts { originals: BTreeMap<String, Vec<String>> }`, keyed by GNOME key name.
  - `UiState { last_selection: Option<selection::SavedSelection> }`.
  - These three derive `Debug, Clone, Default, PartialEq, Serialize, Deserialize` with `#[serde(default)]`.
  - `load<T: DeserializeOwned + Default>(path: &Path) -> T`: a missing file gives `T::default()`. An unparsable file gives `T::default()` plus one `eprintln!` warning.
  - `save<T: Serialize>(path: &Path, v: &T) -> io::Result<()>`: creates the parents, writes `path.tmp`, then renames.
  - `config_path() -> PathBuf`: `glib::user_config_dir()/flick/config.toml`.
  - `state_path() -> PathBuf`: `$XDG_STATE_HOME/flick/state.toml`, falling back to `glib::home_dir()/.local/state/flick/state.toml`. This avoids needing a GLib version feature.

- [ ] **Step 1: Write the failing tests.**

```rust
#[test] fn load_missing_returns_default() { let t = tempfile::tempdir().unwrap(); assert_eq!(load::<Config>(&t.path().join("none.toml")), Config::default()); }
#[test] fn load_corrupt_returns_default() { let t = tempfile::tempdir().unwrap(); let p = t.path().join("c.toml"); std::fs::write(&p, "first_run_done = [").unwrap(); assert_eq!(load::<Config>(&p), Config::default()); }
#[test] fn save_then_load_roundtrip() { let t = tempfile::tempdir().unwrap(); let p = t.path().join("x/y/state.toml");
    let s = UiState { last_selection: Some(SavedSelection { connector: "eDP-1".into(), x: 1., y: 2., w: 3., h: 4. }) };
    save(&p, &s).unwrap(); assert_eq!(load::<UiState>(&p), s); }
#[test] fn unknown_fields_are_ignored() { let t = tempfile::tempdir().unwrap(); let p = t.path().join("c.toml"); std::fs::write(&p, "first_run_done = true\nfuture = 1\n").unwrap(); assert!(load::<Config>(&p).first_run_done); }
```

- [ ] **Step 2: Run the tests and confirm they fail.** Run: `cargo test config`. Expected: compile errors.
- [ ] **Step 3: Implement `src/config.rs`** to the Interfaces.
- [ ] **Step 4: Run the tests and confirm they pass.** Run: `cargo test config`. Expected: 4 passed.
- [ ] **Step 5: Commit.** `git add src && git commit -m "feat: config and ui state persistence"`

---

### Task 7: GNOME shortcut takeover and restore

**Files:**
- Create: `src/shortcuts.rs`

**Interfaces:**
- Consumes: `config::SavedShortcuts`.
- Produces constants:
  - `SHELL_KEYS = "org.gnome.shell.keybindings"`
  - `MEDIA_KEYS = "org.gnome.settings-daemon.plugins.media-keys"`, with key `custom-keybindings`
  - `CUSTOM_SCHEMA = "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding"`
  - `CUSTOM_BASE = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/"`
- Produces types and functions:
  - `struct ShortcutSpec { id: &'static str, name: &'static str, arg: &'static str, binding: &'static str, gnome_key: &'static str }`, with `pub const SCREENSHOT: ShortcutSpec = ShortcutSpec { id: "flick-screenshot", name: "Flick: Screenshot", arg: "--screenshot", binding: "Print", gnome_key: "show-screenshot-ui" }`. Phase 2 adds `RECORD`.
  - `trait KeySettings { fn get_strv(&self, schema: &str, path: Option<&str>, key: &str) -> Vec<String>; fn set_strv(&self, schema: &str, path: Option<&str>, key: &str, v: &[String]); fn set_string(&self, schema: &str, path: Option<&str>, key: &str, v: &str); }`
  - `struct GioKeySettings;`, implemented with `gio::Settings::new` or `gio::Settings::with_path`, then `gio::Settings::sync()` after each write.
  - `command_for(exe: &Path, spec: &ShortcutSpec, all: &[ShortcutSpec]) -> Result<String, ShortcutError>`. Returns `Err(ShortcutError::UnsafePath)` if the path contains `'`, `"`, `$`, `` ` ``, `\` or a newline.
  - `install(s: &dyn KeySettings, exe: &Path, specs: &[ShortcutSpec], previous: Option<&SavedShortcuts>) -> Result<SavedShortcuts, ShortcutError>`. For each spec:
    1. save the GNOME key's current value (or keep `previous`'s value if there is one)
    2. set the GNOME key to `[]`
    3. append `CUSTOM_BASE + id + "/"` to `custom-keybindings` if it's missing, without touching other entries
    4. set `name`, `command` and `binding` on that path
  - `restore(s: &dyn KeySettings, saved: &SavedShortcuts, specs: &[ShortcutSpec])`. For each spec:
    1. set the GNOME key back to the saved value (`["Print"]` if none was saved)
    2. set our `binding` to `""`
    3. remove our path from `custom-keybindings`
- **Exact command for `SCREENSHOT`** with exe `/home/u/.local/bin/flick`:

```
sh -c '[ -x "/home/u/.local/bin/flick" ] && exec "/home/u/.local/bin/flick" --screenshot; gsettings reset org.gnome.shell.keybindings show-screenshot-ui; gsettings set org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/flick-screenshot/ binding ""'
```

  The fallback after `;` contains one `gsettings reset` per spec in `all`, then one `gsettings set … binding ""` per spec in `all`, in that order. If Flick is gone, the first press gives Print back to GNOME.

- [ ] **Step 1: Write the failing tests.** Use a `FakeKeySettings` (`RefCell<HashMap<(String, Option<String>, String), Vec<String>>>` and the same for strings), seeded with `show-screenshot-ui = ["Print"]` and `custom-keybindings = ["/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/custom0/"]`.

```rust
const EXE: &str = "/home/u/.local/bin/flick";
const OURS: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/flick-screenshot/";
const THEIRS: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/custom0/";

#[test] fn install_takes_over_print_and_saves_original() {
    let s = fake(); let saved = install(&s, Path::new(EXE), &[SCREENSHOT], None).unwrap();
    assert_eq!(s.get_strv(SHELL_KEYS, None, "show-screenshot-ui"), Vec::<String>::new());
    assert_eq!(saved.originals["show-screenshot-ui"], vec!["Print".to_string()]);
    assert_eq!(s.get_strv(MEDIA_KEYS, None, "custom-keybindings"), vec![THEIRS.to_string(), OURS.to_string()]);
    assert_eq!(s.string(CUSTOM_SCHEMA, Some(OURS), "binding"), "Print");
    assert_eq!(s.string(CUSTOM_SCHEMA, Some(OURS), "name"), "Flick: Screenshot"); }
#[test] fn install_twice_keeps_original_and_no_duplicate() {
    let s = fake(); let first = install(&s, Path::new(EXE), &[SCREENSHOT], None).unwrap();
    let second = install(&s, Path::new(EXE), &[SCREENSHOT], Some(&first)).unwrap();
    assert_eq!(second.originals["show-screenshot-ui"], vec!["Print".to_string()]);
    assert_eq!(s.get_strv(MEDIA_KEYS, None, "custom-keybindings").iter().filter(|p| *p == OURS).count(), 1); }
#[test] fn restore_gives_print_back_and_removes_ours() {
    let s = fake(); let saved = install(&s, Path::new(EXE), &[SCREENSHOT], None).unwrap(); restore(&s, &saved, &[SCREENSHOT]);
    assert_eq!(s.get_strv(SHELL_KEYS, None, "show-screenshot-ui"), vec!["Print".to_string()]);
    assert_eq!(s.get_strv(MEDIA_KEYS, None, "custom-keybindings"), vec![THEIRS.to_string()]);
    assert_eq!(s.string(CUSTOM_SCHEMA, Some(OURS), "binding"), ""); }
#[test] fn command_exact_for_screenshot() { assert_eq!(command_for(Path::new(EXE), &SCREENSHOT, &[SCREENSHOT]).unwrap(),
    r#"sh -c '[ -x "/home/u/.local/bin/flick" ] && exec "/home/u/.local/bin/flick" --screenshot; gsettings reset org.gnome.shell.keybindings show-screenshot-ui; gsettings set org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/flick-screenshot/ binding ""'"#); }
#[test] fn command_quotes_path_with_spaces() { assert!(command_for(Path::new("/home/u/my apps/flick"), &SCREENSHOT, &[SCREENSHOT]).unwrap().contains("[ -x \"/home/u/my apps/flick\" ] && exec \"/home/u/my apps/flick\" --screenshot;")); }
#[test] fn command_rejects_shell_characters() { for bad in ["/h/it's/flick", "/h/a\"b/flick", "/h/$x/flick", "/h/a`b/flick", "/h/a\\b/flick", "/h/a\nb/flick"] {
    assert!(matches!(command_for(Path::new(bad), &SCREENSHOT, &[SCREENSHOT]), Err(ShortcutError::UnsafePath)), "{bad}"); } }
```

- [ ] **Step 2: Run the tests and confirm they fail.** Run: `cargo test shortcuts`. Expected: compile errors.
- [ ] **Step 3: Implement `src/shortcuts.rs`** to the Interfaces.
- [ ] **Step 4: Run the tests and confirm they pass.** Run: `cargo test shortcuts`. Expected: 6 passed.
- [ ] **Step 5: Commit.** `git add src && git commit -m "feat: GNOME shortcut takeover with self-healing restore"`

---

### Task 8: Controller (state machine)

**Files:**
- Create: `src/controller.rs`

**Interfaces:**
- Produces:
  - `enum State { Idle, Grabbing, Selecting, Saving }`
  - `enum Event { ScreenshotRequested, GrabFinished(Result<(), String>), Capture, Cancel, SaveFinished(Result<Option<PathBuf>, String>) }`. `Ok(None)` means GNOME's lockdown setting disabled saving, so the image is on the clipboard only.
  - `enum Effect { ShowOverlay, VeilOverlay, StartGrab, StartSave, HideOverlay, NotifySaved(Option<PathBuf>), NotifyError(String) }`
  - All three derive `Debug, Clone, PartialEq`.
  - `Controller::new() -> Self`, `state(&self) -> State`, `handle(&mut self, e: Event) -> Vec<Effect>`.
- **Transitions** (live overlay, grab on confirm; see `docs/spikes/phase1.md`). Any pair not listed returns `vec![]` and leaves the state unchanged.

| From | Event | To | Effects |
|---|---|---|---|
| Idle | ScreenshotRequested | Selecting | `[ShowOverlay]` |
| Selecting | Capture | Grabbing | `[VeilOverlay, StartGrab]` (StartGrab waits until the veiled frame is on screen) |
| Selecting | Cancel | Idle | `[HideOverlay]` |
| Grabbing | GrabFinished(Ok) | Saving | `[StartSave, HideOverlay]` (StartSave sets the clipboard while the veiled overlay still has focus) |
| Grabbing | GrabFinished(Err(m)) | Idle | `[HideOverlay, NotifyError(m)]` |
| Saving | SaveFinished(Ok(p)) | Idle | `[NotifySaved(p)]` |
| Saving | SaveFinished(Err(m)) | Idle | `[NotifyError(m)]` |

- [ ] **Step 1: Write the failing tests.** One test per row of the table:
  - `print_opens_overlay`
  - `capture_veils_then_grabs`, which asserts exactly `vec![Effect::VeilOverlay, Effect::StartGrab]`
  - `cancel_hides`
  - `grab_ok_saves_before_hiding`, which asserts exactly `vec![Effect::StartSave, Effect::HideOverlay]`
  - `grab_error_hides_and_notifies`
  - `save_ok_notifies`
  - `save_error_notifies`

  Each drives the controller to the start state through the real events, then asserts the effects and `state()`. Add these too:

```rust
#[test] fn print_while_busy_is_ignored() {
    let mut c = Controller::new(); c.handle(Event::ScreenshotRequested); assert_eq!(c.handle(Event::ScreenshotRequested), vec![]); assert_eq!(c.state(), State::Selecting);
    c.handle(Event::Capture); assert_eq!(c.handle(Event::ScreenshotRequested), vec![]); assert_eq!(c.state(), State::Grabbing);
    c.handle(Event::GrabFinished(Ok(()))); assert_eq!(c.handle(Event::ScreenshotRequested), vec![]); assert_eq!(c.state(), State::Saving); }
#[test] fn stray_events_are_ignored() { let mut c = Controller::new(); assert_eq!(c.handle(Event::Capture), vec![]); assert_eq!(c.handle(Event::Cancel), vec![]); assert_eq!(c.state(), State::Idle); }
```

- [ ] **Step 2: Run the tests and confirm they fail.** Run: `cargo test controller`. Expected: compile errors.
- [ ] **Step 3: Implement `src/controller.rs`** as a `match (state, event)`.
- [ ] **Step 4: Run the tests and confirm they pass.** Run: `cargo test controller`. Expected: 9 passed.
- [ ] **Step 5: Commit.** `git add src && git commit -m "feat: phase 1 controller state machine"`

---

### Task 9: Key map

**Files:**
- Create: `src/keys.rs`

**Interfaces:**
- Consumes: `geometry::Direction`.
- Produces:
  - `enum Source { Selection, Screen, Window }`
  - `enum Command { Capture, Cancel, SetSource(Source), Nudge { dx: f64, dy: f64 }, PickMonitor(Direction) }`
  - `map_key(key: gdk::Key, mods: gdk::ModifierType, source: Source) -> Option<Command>`
- **The mapping:**

  | Key | Result |
  |---|---|
  | `Return`, `KP_Enter`, `ISO_Enter`, `space`, or `c`/`C` with Ctrl | `Capture` |
  | `Escape` | `Cancel` |
  | `s`/`S` | `SetSource(Selection)` |
  | `c`/`C` without Ctrl | `SetSource(Screen)` |
  | Arrows, in `Selection` | `Nudge` of ±1, or ±10 with Shift |
  | Arrows, in `Screen` | `PickMonitor(dir)` |
  | `w`, `v`, `p` (Phase 1) and anything else | `None` |

- [ ] **Step 1: Write the failing tests.**
  - `capture_keys`: all five capture keys.
  - `ctrl_c_captures_plain_c_picks_screen`
  - `escape_cancels`
  - `s_picks_selection`
  - `arrows_nudge_in_selection`: Left → `Nudge{dx:-1.,dy:0.}`; Shift+Down → `Nudge{dx:0.,dy:10.}`.
  - `arrows_pick_monitor_in_screen`: Right → `PickMonitor(Direction::Right)`.
  - `w_v_p_do_nothing_in_phase1`

  Use `gdk::Key::Return`, `gdk::ModifierType::CONTROL_MASK`, `SHIFT_MASK` and `empty()`.
- [ ] **Step 2: Run the tests and confirm they fail.** Run: `cargo test keys`. Expected: compile errors.
- [ ] **Step 3: Implement `src/keys.rs`.**
- [ ] **Step 4: Run the tests and confirm they pass.** Run: `cargo test keys`. Expected: 7 passed.
- [ ] **Step 5: Commit.** `git add src && git commit -m "feat: overlay key map"`

---

### Task 10: Portal grab and notifications

**Files:**
- Create: `src/portal.rs`, `src/notify.rs`

**Interfaces:**
- Produces from `portal`:
  - `async fn grab_screen() -> Result<Grab, String>`, where `Grab { png: glib::Bytes, image: RgbaImage }`. It does a non-interactive, non-modal ashpd Screenshot request, converts the URI to a path, reads the bytes, decodes them with `image::decode_png`, and deletes the portal's file (per the S4 decision).
  - On error, the string is user-facing. A cancelled or denied request gives `GNOME didn't allow the screenshot.`
  - `uri_to_path(uri: &str) -> Result<PathBuf, String>`, via `gio::File::for_uri(uri).path()`. Only `file://` is accepted.
- Produces from `notify`:
  - `notify_saved(app: &adw::Application, path: Option<&Path>)`: notification id `screenshot`, with the exact title and body text. With a path:
    - the icon is a `gio::FileIcon` of the file
    - the default action is `app.open-file(path)`
    - the button is `Show in Files` → `app.show-in-files(path)`
  - `notify_error(app: &adw::Application, body: &str)`: title `Screenshot failed`.
  - `register_actions(app: &adw::Application)`:
    - `open-file(s)` → `gio::AppInfo::launch_default_for_uri`
    - `show-in-files(s)` → a D-Bus call to `org.freedesktop.FileManager1`, path `/org/freedesktop/FileManager1`, method `ShowItems(as uris, s "")`

- [ ] **Step 1: Write the failing tests.**

```rust
#[test] fn uri_to_path_decodes_spaces() { assert_eq!(uri_to_path("file:///home/u/Pictures/Screenshot%20from%20x.png").unwrap(), PathBuf::from("/home/u/Pictures/Screenshot from x.png")); }
#[test] fn uri_to_path_rejects_non_file() { assert!(uri_to_path("https://example.com/a.png").is_err()); }
```

- [ ] **Step 2: Run the tests and confirm they fail.** Run: `cargo test portal`. Expected: compile errors.
- [ ] **Step 3: Implement `src/portal.rs` and `src/notify.rs`** to the Interfaces. Call `register_actions` from `app.rs` on `startup`.
- [ ] **Step 4: Run the tests and confirm they pass.** Run: `cargo test portal`. Expected: 2 passed.
- [ ] **Step 5: Check manually.** Add a temporary `--screenshot` path in `app.rs` that runs `grab_screen()` and calls `notify_saved(None)`. Run `~/.local/bin/flick --screenshot` (after `dev-install.sh`). Expected: the notification `Screenshot captured` appears. Remove the temporary path afterwards.
- [ ] **Step 6: Commit.** `git add src && git commit -m "feat: screenshot portal grab and notifications"`

---

### Task 11: Overlay windows and selection canvas

**Files:**
- Create: `src/ui/mod.rs`, `src/ui/overlay.rs`, `src/ui/canvas.rs`; modify `src/ui/style.css`

**Interfaces:**
- Consumes:
  - `geometry::*`, `selection::{SelectionModel, DragKind, Handle, SavedSelection, restore}`, `keys::{map_key, Command, Source}`
  - `config::UiState`
  - Task 1's findings (`docs/spikes/phase1.md`): the overlay is **live** (transparent over the real screen), not frozen
- Produces:
  - `enum CaptureTarget { Region { monitor: usize, rect: Rect }, Screen { monitor: usize } }`. `rect` is monitor-local logical. Derives `Debug, Clone, PartialEq`.
  - `enum UiCommand { Capture(CaptureTarget), Cancel }`
  - `layout_from_display(d: &gdk::Display) -> Layout`: from `d.monitors()`, with `connector()`, `geometry()` and `scale()`.
  - `Overlay::show(app: &adw::Application, layout: Layout, initial: Option<(usize, Rect)>, activation_token: Option<String>, on_command: Rc<dyn Fn(UiCommand)>) -> Overlay`
  - `Overlay::current_target(&self) -> CaptureTarget`
  - `Overlay::saved_selection(&self) -> Option<SavedSelection>`
  - `Overlay::veil(&self, on_veiled: Box<dyn FnOnce()>)`. Stops drawing everything (dim, border, handles, readout, panel) and ignores input, while the windows stay mapped and focused. It calls `on_veiled` after the panel window's frame clock has emitted **two** `after-paint` signals, so the compositor is showing the clear frame.
  - `Overlay::close(self)`
- **Behaviour:**
  - **Windows:** one undecorated `gtk::Window` per monitor, set with `fullscreen_on_monitor`, with CSS class `flick-overlay` and a `background: transparent` rule. The panel monitor is the first monitor in GDK's list; proper primary-monitor detection comes in Phase 5. Before `present()`, call `set_startup_id(token)` on the panel monitor's window when a token is given; S5 found GNOME passes none, but keep it.
  - **`SelectionCanvas`,** a `gtk::Widget` subclass overriding `snapshot`, draws over the live screen:
    - black at 50% alpha outside the selection (four rects)
    - a 1 px white border on the selection
    - four white corner handles, circles of radius 8 px with a 1 px `rgba(0,0,0,0.4)` outline
    - the size readout `W × H` in **physical pixels**: `to_image_px(&rect, &monitor_local_bounds, monitor.scale, ceil(w·scale), ceil(h·scale))`. White text on a `rgba(0,0,0,0.6)` rounded box, 8 px below the selection's bottom-right, or inside it if there's no room.
  - **Screen mode:** the selected monitor isn't dimmed and gets a 4 px white inset border; other monitors are dimmed.
  - **Input:**
    - `GestureDrag` drives the `SelectionModel`. A drag that starts on a monitor other than the selection's makes a fresh model for that monitor and calls `begin_create`.
    - `EventControllerMotion` sets the cursor from `hit_test`: `crosshair`, `move`, `nwse-resize` or `nesw-resize`.
    - `EventControllerKey` → `map_key`. `Capture` and `Cancel` call `on_command`; `SetSource`, `Nudge` and `PickMonitor` update the model, then `queue_draw()`.
    - In Screen mode, a click selects the monitor under the pointer.
  - **Default state:** opens in Selection mode, with `initial` restored if given, otherwise the model default on the panel monitor.

- [ ] **Step 1: Implement the windows and canvas** to the Interfaces. Keep all decisions in `SelectionModel` and `map_key`; `canvas.rs` only draws and forwards events.
- [ ] **Step 2: Check manually.** Wire a temporary `--screenshot` in `app.rs` to show the `Overlay` and print each `UiCommand`; on `Capture`, call `veil` and print `veiled` from its callback, then close. Run `dev-install.sh`, then `flick --screenshot`. Expected:
  - The live screen dims, with the middle box clear.
  - Dragging creates, moves and resizes the selection, and the cursor changes shape over handles and inside the box.
  - The readout shows `480 × 270` at first.
  - Arrows nudge the selection, and Esc prints `Cancel`.
  - Enter prints `Capture(Region { … })`, the overlay vanishes from view, `veiled` prints, and the window closes.
- [ ] **Step 3: Commit.** `git add src && git commit -m "feat: overlay windows with selection canvas"`

---

### Task 12: Panel

**Files:**
- Create: `src/ui/panel.rs`; modify `src/ui/overlay.rs` (adds the panel to the panel monitor's window in a `gtk::Overlay`) and `src/ui/style.css`

**Interfaces:**
- Consumes: `keys::Source`; Overlay internals from Task 11.
- Produces: `Panel::new(on_source: Rc<dyn Fn(Source)>, on_capture: Rc<dyn Fn()>, on_close: Rc<dyn Fn()>) -> Panel`; `Panel::widget(&self) -> gtk::Widget`; `Panel::set_source(&self, s: Source)`.
- **Layout,** recreated by eye from GNOME's Print UI with no CSS copied. It's a dark rounded box centred at the bottom with a 24 px bottom margin.
  - **Top row:** the toggle group `Selection` / `Screen` / `Window` (icon + label), with `Window` insensitive and carrying its tooltip, and a close button (`window-close-symbolic`) at the right.
  - **Bottom row:**
    - left: the screenshot/record switch (`camera-photo-symbolic` active, `camera-video-symbolic` insensitive, with its tooltip)
    - centre: a round white capture button, 64 px across, with an inner ring
    - right: empty in Phase 1
  - Keyboard source changes from Task 11 call `set_source`, so the toggles stay in sync.

- [ ] **Step 1: Implement `src/ui/panel.rs`** and the CSS, and wire it into `Overlay`. Capture button → `on_command(Capture(current_target))`; close → `Cancel`; toggles → the same path as the S and C keys.
- [ ] **Step 2: Check manually.** Open the overlay as in Task 11. Expected:
  - The panel sits at the bottom of the screen.
  - Clicking Screen highlights the whole monitor, and pressing S switches back with the toggle following.
  - Window and Record are greyed out with their tooltips.
  - The capture button prints `Capture(...)` and ✕ prints `Cancel`.
  - Compared with GNOME's Print UI side by side (open it with GNOME's own shortcut before Task 14 takes it over), the layout and feel match.
- [ ] **Step 3: Commit.** `git add src && git commit -m "feat: GNOME-style capture panel"`

---

### Task 13: End-to-end screenshot flow

**Files:**
- Create: `src/capture.rs`, `src/timing.rs`; modify `src/app.rs`, `src/main.rs`

**Interfaces:**
- Consumes: `Controller`, `portal::grab_screen`, `Overlay`, `image::{crop, encode_png_fast}`, `output::*`, `notify::*`, `config::{load, save, UiState, state_path, config_path, Config}`, `geometry::{to_image_px, image_scale}`, `selection::restore`.
- Produces:
  - `capture::target_px(t: &CaptureTarget, layout: &Layout, bounds: &Rect, scale: f64, image_w: u32, image_h: u32) -> PxRect`. `Region` maps through `local_to_global` and `to_image_px`; `Screen` uses the whole monitor's logical rect.
  - `capture::store(grab: &portal::Grab, px: PxRect, dir: Option<PathBuf>, done: impl FnOnce(Result<Option<PathBuf>, String>) + 'static)`, in this order:
    1. crop
    2. **set the clipboard synchronously** with `gdk::Display::default().clipboard().set_texture(...)`, using a `gdk::MemoryTexture` (`R8g8b8a8`) of the crop; the veiled overlay still has focus at this point
    3. if GNOME's lockdown setting `disable-save-to-disk` is true, call `done(Ok(None))`
    4. otherwise use `gio::spawn_blocking` to encode (or reuse `grab.png` when `px` covers the whole image), call `output::save_screenshot` with `screenshot_stem(now)`, add the URI to `gtk::RecentManager::default()`, and call `done` on the main context
  - `timing::mark(label: &str)`: when `FLICK_TIMING=1`, prints `timing: <label> <ms since FLICK_T0>`. `FLICK_T0` comes from the forwarded command line's environment, or from the process start for local runs.
- **App flags:** `HANDLES_COMMAND_LINE | SEND_ENVIRONMENT`. Without `SEND_ENVIRONMENT`, `cmd.getenv("FLICK_T0")` sees nothing (spike S5).
- **Wiring in `app.rs`:** one `Rc<RefCell<AppState>>` holds:
  - the `Controller`
  - the optional `Overlay`
  - the `Layout` (snapshotted at `ShowOverlay`)
  - the pending `CaptureTarget` (from `UiCommand::Capture`)
  - the optional `portal::Grab`
  - the `Config`
  - the activation token

  Each effect is carried out like this:
  - **`ShowOverlay`:** `Overlay::show(...)`, with `initial` from `selection::restore(load::<UiState>(state_path()))`. Mark `overlay-visible` on the first `after-paint`.
  - **`VeilOverlay`:** `overlay.veil(...)`. The callback is what lets `StartGrab` proceed.
  - **`StartGrab`:** once the veil callback has fired, spawn `grab_screen()` on `glib::MainContext::default()`, which feeds back `GrabFinished`. Check `image_scale` against the snapshotted `Layout`; a mismatch becomes a `GrabFinished(Err)` with the message `Screen layout changed; try again.`
  - **`StartSave`:** `capture::target_px` + `capture::store(...)`, which feeds `SaveFinished`. Mark `clipboard-set` and `saved`.
  - **`HideOverlay`:** save `UiState` with `overlay.saved_selection()`, then `overlay.close()`. This runs on both capture and cancel.
  - **`NotifySaved` / `NotifyError`:** call `notify_saved` / `notify_error`.
- `main.rs` sets `FLICK_T0` to `glib::monotonic_time()` at the start of `main` if it isn't already set. The env var reaches the primary through the forwarded command line.

- [ ] **Step 1: Write the failing tests** for `capture::target_px`.

```rust
#[test] fn region_on_second_monitor_maps_to_image() {
    let l = crate::geometry::fixtures::two_side_by_side(); let px = target_px(&CaptureTarget::Region { monitor: 1, rect: Rect::new(100., 100., 200., 100.) }, &l, &l.bounds(), 1.0, 3200, 1080);
    assert_eq!(px, PxRect { x: 2020, y: 100, w: 200, h: 100 }); }
#[test] fn screen_target_is_whole_monitor() {
    let l = crate::geometry::fixtures::two_side_by_side(); assert_eq!(target_px(&CaptureTarget::Screen { monitor: 1 }, &l, &l.bounds(), 1.0, 3200, 1080), PxRect { x: 1920, y: 0, w: 1280, h: 1024 }); }
```

- [ ] **Step 2: Run the tests and confirm they fail.** Run: `cargo test capture`. Expected: compile errors.
- [ ] **Step 3: Implement `capture.rs`, `timing.rs` and the wiring,** replacing the temporary `--screenshot` paths from Tasks 10–12.
- [ ] **Step 4: Run the tests and confirm they pass.** Run: `cargo test`. Expected: all tests pass.
- [ ] **Step 5: Check manually,** after `dev-install.sh` and `flick --background`, using `flick --screenshot` from a terminal or a temporary shortcut. Expected:
  1. A region capture creates `~/Pictures/Screenshots/Screenshot from <now>.png` with exactly the selected pixels. Open it to check.
  2. Pasting into Text Editor or LibreOffice **after** the overlay has closed inserts the image (Review focus 1).
  3. The notification shows the thumbnail; clicking it opens the image, and `Show in Files` opens Files with the file selected.
  4. Two captures in the same second give a `-1` file.
  5. Esc cancels, saves nothing, and the next open restores the last box.
  6. With `chmod 500 ~/Pictures/Screenshots`, the capture still lands on the clipboard and `Screenshot failed` explains why (restore the folder's permissions afterwards).
  7. Pressing the hotkey twice quickly opens one overlay.
  8. The saved image shows no trace of the overlay: no dim, border, handles, readout or panel.
  9. Record in `docs/spikes/phase1.md` whether the mouse pointer appears in the saved image (the open S4(c) question), and confirm that no `~/Pictures/Screenshot*.png` files from the portal are left behind.
- [ ] **Step 6: Commit.** `git add src && git commit -m "feat: end-to-end screenshot capture, clipboard, save, notify"`

---

### Task 14: First run and shortcut commands

**Files:**
- Create: `src/ui/first_run.rs`; modify `src/app.rs`

**Interfaces:**
- Consumes:
  - `shortcuts::{install, restore, GioKeySettings, SCREENSHOT}`
  - `config::{Config, load, save, config_path}`
- Produces:
  - `first_run::show(app: &adw::Application, on_done: Rc<dyn Fn(bool)>)`
  - **Window:** `adw::Window`, 420 px wide, with an `adw::StatusPage`:
    - icon `camera-photo-symbolic`
    - title `Use Print for Flick?`
    - description `Print will open Flick instead of GNOME's screenshot tool. You can switch back any time with flick --restore-shortcuts.`
    - buttons `Use Print` (suggested-action) and `Not Now`
- **Behaviour:**
  - Plain `flick`, or `flick --screenshot` while `!config.first_run_done`, shows this window instead of capturing.
  - On either choice: if `Use Print`, run `install(&GioKeySettings, &std::env::current_exe()?, &[SCREENSHOT], config.shortcuts.as_ref())` and store the result in `config.shortcuts`. Then set `first_run_done = true`, save the config, and close the window.
  - Plain `flick` after the first run behaves like `--screenshot`.
  - `--restore-shortcuts`: if `config.shortcuts` is `Some`, run `restore(...)`, set the field to `None`, save, and print `Restored GNOME's Print key.`; otherwise print `Nothing to restore.` Exit 0.
  - An `install` error (unsafe path) shows `notify_error` with `Flick can't set up Print from this install location.`

- [ ] **Step 1: Implement `first_run.rs` and the `app.rs` changes.**
- [ ] **Step 2: Check manually.**
  1. `rm ~/.config/flick/config.toml; flick --quit; flick &` shows the welcome window. `Use Print` makes Print open Flick's overlay at once, with no logout.
  2. `gsettings get org.gnome.shell.keybindings show-screenshot-ui` prints `@as []`.
  3. `flick --restore-shortcuts` makes Print open GNOME's tool again and the custom shortcut disappears from Settings → Keyboard → Custom Shortcuts. Run `Use Print` again afterwards to continue.
  4. **Uninstall check:** `mv ~/.local/bin/flick /tmp/flick.bak`, press Print once (nothing opens), press Print again (GNOME's tool opens), then `mv /tmp/flick.bak ~/.local/bin/flick` and run `Use Print` again via `rm ~/.config/flick/config.toml`.
- [ ] **Step 3: Commit.** `git add src && git commit -m "feat: first-run Print takeover and restore command"`

---

### Task 15: Verify Phase 1 against the spec

**Files:**
- Modify: `docs/spikes/phase1.md` (adds a "Phase 1 results" section)

- [ ] **Step 1: Run the full checks.** Run: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test && cargo test --release -- --ignored`. Expected: no warnings, all tests pass.
- [ ] **Step 2: Measure latency.** Run `dev-install.sh`, log out and in (so autostart runs Flick), then run `FLICK_TIMING=1 journalctl --user -f`. Autostarted stderr goes to the journal; if it doesn't show up, run `flick --quit; FLICK_TIMING=1 flick --background` in a terminal instead. Press Print 10 times, capturing a region each time. Expected:
  - median `overlay-visible` ≤ 150 ms
  - median `saved − capture-pressed` ≤ 1.5 s, where `capture-pressed` is a mark added in `UiCommand::Capture` handling
- [ ] **Step 3: Measure idle.** After 5 minutes with no use, run `top -b -d 5 -n 3 -p "$(pgrep -x flick)" | tail -2` and `grep VmRSS /proc/$(pgrep -x flick)/status`. Expected: 0.0 %CPU, VmRSS ≤ 61440 kB, measured both before the first overlay and after several uses.
- [ ] **Step 4: Run the acceptance check.** It passes when Print on this laptop opens Flick and the flow can't be told apart from GNOME's tool except for Flick's extras: remembered box, size readout, arrow nudge. Compare once more side by side.
- [ ] **Step 5: Record and commit.** Write every number and pass/fail result into `docs/spikes/phase1.md`. **If any target is missed, record it and raise it with the user; don't weaken the target in code.** Run `git add docs && git commit -m "docs: phase 1 verification results"`.
