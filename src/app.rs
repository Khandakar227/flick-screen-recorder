use crate::capture;
use crate::config::{self, Config, UiState};
use crate::controller::{Controller, Effect, Event, Mode};
use crate::geometry::{image_scale, Layout};
use crate::notify;
use crate::output::screenshots_dir;
use crate::portal;
use crate::selection;
use crate::shortcuts::{self, GioKeySettings, SCREENSHOT};
use crate::timing;
use crate::ui::{layout_from_display, CaptureTarget, Frozen, Overlay, UiCommand};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

pub const APP_ID: &str = "io.github.flick.Flick";

/// Everything the running instance knows between events.
#[derive(Default)]
struct AppState {
    controller: Controller,
    config: Config,
    overlay: Option<Overlay>,
    /// The frozen frame being selected from, and the monitor(s) it covers.
    frozen: Option<Rc<Frozen>>,
    layout: Option<Layout>,
    /// What the user chose when pressing capture.
    target: Option<CaptureTarget>,
    activation_token: Option<String>,
    /// Show Pointer as chosen for the recording being started.
    record_pointer: bool,
    /// The welcome window is open.
    first_run_open: bool,
}

type Shared = Rc<RefCell<AppState>>;

pub fn run() -> glib::ExitCode {
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(
            gio::ApplicationFlags::HANDLES_COMMAND_LINE | gio::ApplicationFlags::SEND_ENVIRONMENT,
        )
        .build();

    add_flag(&app, "screenshot", "Open the screenshot overlay");
    add_flag(
        &app,
        "restore-shortcuts",
        "Give the Print key back to GNOME",
    );
    add_flag(&app, "background", "Start Flick in the background");
    add_flag(&app, "quit", "Quit the running Flick");

    let state: Shared = Rc::new(RefCell::new(AppState::default()));
    let st = state.clone();
    app.connect_startup(move |app| on_startup(app, &st));
    let st = state.clone();
    app.connect_command_line(move |app, cmd| handle_command_line(app, cmd, &st));
    app.run()
}

fn add_flag(app: &adw::Application, name: &str, description: &str) {
    app.add_main_option(
        name,
        glib::Char::from(0),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        description,
        None,
    );
}

fn on_startup(app: &adw::Application, st: &Shared) {
    // Keep running with no windows; `--quit` ends the process.
    std::mem::forget(app.hold());
    notify::register_actions(app);
    if let Err(e) = gstreamer::init() {
        eprintln!("flick: GStreamer failed to start: {e}");
    }
    st.borrow_mut().config = config::load(&config::config_path());

    let provider = gtk::CssProvider::new();
    provider.load_from_string(include_str!("ui/style.css"));
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

fn handle_command_line(
    app: &adw::Application,
    cmd: &gio::ApplicationCommandLine,
    st: &Shared,
) -> i32 {
    // Re-read settings each time so edits (or a deleted file) apply at once.
    st.borrow_mut().config = config::load(&config::config_path());
    let opts = cmd.options_dict();
    if opts.contains("quit") {
        app.quit();
    } else if opts.contains("background") {
        // Nothing to do: the primary instance is now running.
    } else if opts.contains("restore-shortcuts") {
        restore_shortcuts(cmd, st);
    } else if !st.borrow().config.first_run_done {
        // `--screenshot` or plain `flick` before the welcome window was answered.
        show_first_run(app, st);
    } else {
        // `--screenshot`, or no option at all.
        if let Some(t0) = cmd.getenv("FLICK_T0").and_then(|v| v.as_str().parse().ok()) {
            timing::set_t0(t0);
        }
        timing::mark("request-received");
        let token = cmd
            .getenv("XDG_ACTIVATION_TOKEN")
            .or_else(|| cmd.getenv("DESKTOP_STARTUP_ID"));
        st.borrow_mut().activation_token = token.map(|t| t.to_string());
        dispatch(app, st, Event::ScreenshotRequested);
    }
    0
}

fn show_first_run(app: &adw::Application, st: &Shared) {
    if std::mem::replace(&mut st.borrow_mut().first_run_open, true) {
        return;
    }
    let weak = Rc::downgrade(st);
    let app_for_done = app.clone();
    crate::ui::first_run::show(
        app,
        Rc::new(move |use_print| {
            let Some(st) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.first_run_open = false;
            if !use_print && shortcuts::is_installed(&GioKeySettings, &[SCREENSHOT]) {
                // "Not Now" while an earlier "Use Print" is still in effect
                // (e.g. the config was deleted): give Print back to GNOME.
                let saved = s.config.shortcuts.take().unwrap_or_default();
                shortcuts::restore(&GioKeySettings, &saved, &[SCREENSHOT]);
            }
            if use_print {
                let exe = std::env::current_exe().unwrap_or_default();
                match shortcuts::install(
                    &GioKeySettings,
                    &exe,
                    &[SCREENSHOT],
                    s.config.shortcuts.as_ref(),
                ) {
                    Ok(saved) => s.config.shortcuts = Some(saved),
                    Err(e) => notify::notify_problem(
                        &app_for_done,
                        "Couldn't set up Print",
                        &e.to_string(),
                    ),
                }
            }
            s.config.first_run_done = true;
            if let Err(e) = config::save(&config::config_path(), &s.config) {
                eprintln!("flick: can't save settings: {e}");
            }
        }),
    );
}

fn restore_shortcuts(cmd: &gio::ApplicationCommandLine, st: &Shared) {
    let mut s = st.borrow_mut();
    let saved = s.config.shortcuts.take();
    // Check GNOME's live settings too: the config may have been deleted.
    if saved.is_none() && !shortcuts::is_installed(&GioKeySettings, &[SCREENSHOT]) {
        cmd.print_literal("Nothing to restore.\n");
        return;
    }
    shortcuts::restore(&GioKeySettings, &saved.unwrap_or_default(), &[SCREENSHOT]);
    if let Err(e) = config::save(&config::config_path(), &s.config) {
        cmd.printerr_literal(&format!("flick: can't save settings: {e}\n"));
    }
    cmd.print_literal("Restored GNOME's Print key.\n");
}

/// Feeds one event to the controller and carries out the resulting effects.
fn dispatch(app: &adw::Application, st: &Shared, event: Event) {
    let effects = st.borrow_mut().controller.handle(event);
    for effect in effects {
        run_effect(app, st, effect);
    }
}

fn run_effect(app: &adw::Application, st: &Shared, effect: Effect) {
    match effect {
        Effect::StartGrab => start_grab(app, st),
        Effect::ShowOverlay(mode) => show_overlay(app, st, mode),
        Effect::StartSave => start_save(app, st),
        Effect::HideOverlay => hide_overlay(st),
        Effect::NotifySaved(path) => notify::notify_saved(app, path.as_deref()),
        Effect::NotifyError(message) => notify::notify_error(app, &message),
        Effect::ReleaseMemory => crate::mem::release_soon(),
        // Recording is wired up in a later task; until then a record capture fails cleanly.
        Effect::StartRecording => {
            let (app, st) = (app.clone(), st.clone());
            glib::idle_add_local_once(move || {
                dispatch(
                    &app,
                    &st,
                    Event::RecordingFailed("Recording isn't available yet.".into()),
                )
            });
        }
        Effect::StopRecording | Effect::NotifyRecorded(_) => {}
    }
}

fn start_grab(app: &adw::Application, st: &Shared) {
    let app = app.clone();
    let st = st.clone();
    glib::MainContext::default().spawn_local(async move {
        let token = config::load::<UiState>(&config::state_path()).screencast_token;
        let result = portal::grab_screen(token).await;
        timing::mark("grabbed");
        let event = match result {
            Ok(grab) => {
                remember_screen_token(grab.token.clone());
                match frozen_layout(grab.stream_origin, grab.image.width, grab.image.height) {
                    Some(layout) => {
                        let image = Rc::new(grab.image);
                        let texture = capture::to_texture(&image);
                        let mut s = st.borrow_mut();
                        s.frozen = Some(Rc::new(Frozen { image, texture }));
                        s.layout = Some(layout);
                        Event::GrabFinished(Ok(()))
                    }
                    None => Event::GrabFinished(Err("Screen layout changed; try again.".into())),
                }
            }
            Err(e) => {
                remember_screen_token(e.token);
                Event::GrabFinished(Err(e.message))
            }
        };
        dispatch(&app, &st, event);
    });
}

/// Remembers Show Pointer for the next recording.
fn remember_record_pointer(pointer: bool) {
    let path = config::state_path();
    let mut ui_state: UiState = config::load(&path);
    if ui_state.record_pointer != Some(pointer) {
        ui_state.record_pointer = Some(pointer);
        if let Err(e) = config::save(&path, &ui_state) {
            eprintln!("flick: can't remember Show Pointer: {e}");
        }
    }
}

/// Saves GNOME's new restore token (they're single-use) so the next screen
/// share doesn't show the picker again.
fn remember_screen_token(token: Option<String>) {
    let Some(token) = token else { return };
    let path = config::state_path();
    let mut ui_state: UiState = config::load(&path);
    if ui_state.screencast_token.as_deref() != Some(token.as_str()) {
        ui_state.screencast_token = Some(token);
        if let Err(e) = config::save(&path, &ui_state) {
            eprintln!("flick: can't remember the screen choice: {e}");
        }
    }
}

/// The monitor the frame came from, as a one-monitor layout, if the frame's
/// size fits that monitor.
fn frozen_layout(origin: Option<(i32, i32)>, image_w: u32, image_h: u32) -> Option<Layout> {
    let display = gdk::Display::default()?;
    let all = layout_from_display(&display);
    let monitor = origin
        .and_then(|(x, y)| {
            all.monitors
                .iter()
                .find(|m| m.logical.x == f64::from(x) && m.logical.y == f64::from(y))
        })
        .or(all.monitors.first())?
        .clone();
    let layout = Layout {
        monitors: vec![monitor],
    };
    image_scale(&layout.bounds(), image_w, image_h).ok()?;
    Some(layout)
}

fn show_overlay(app: &adw::Application, st: &Shared, mode: Mode) {
    let (frozen, layout, token) = {
        let mut s = st.borrow_mut();
        let token = s.activation_token.take();
        (s.frozen.clone(), s.layout.clone(), token)
    };
    let (Some(frozen), Some(layout)) = (frozen, layout) else {
        return;
    };
    let ui_state: UiState = config::load(&config::state_path());
    let initial = ui_state
        .last_selection
        .as_ref()
        .and_then(|s| selection::restore(s, &layout));
    let pointer = ui_state.record_pointer.unwrap_or(true);

    let weak = Rc::downgrade(st);
    let app_for_cmd = app.clone();
    let on_command: Rc<dyn Fn(UiCommand)> = Rc::new(move |command| {
        let Some(st) = weak.upgrade() else { return };
        match command {
            UiCommand::Capture {
                target,
                mode,
                pointer,
            } => {
                timing::mark("capture-pressed");
                {
                    let mut s = st.borrow_mut();
                    s.target = Some(target);
                    s.record_pointer = pointer;
                }
                if mode == Mode::Record {
                    remember_record_pointer(pointer);
                }
                dispatch(&app_for_cmd, &st, Event::Capture(mode));
            }
            UiCommand::Cancel => dispatch(&app_for_cmd, &st, Event::Cancel),
        }
    });

    let overlay = Overlay::show(
        app, frozen, layout, initial, token, mode, pointer, on_command,
    );
    if let Some(clock) = overlay.panel_window().and_then(|w| w.frame_clock()) {
        let first = Cell::new(true);
        clock.connect_after_paint(move |_| {
            if first.replace(false) {
                timing::mark("overlay-visible");
            }
        });
    }
    let mut s = st.borrow_mut();
    s.overlay = Some(overlay);
    s.target = None;
}

fn start_save(app: &adw::Application, st: &Shared) {
    let (frozen, layout, target, dir) = {
        let mut s = st.borrow_mut();
        let dir = save_dir(&s.config);
        (s.frozen.take(), s.layout.take(), s.target.take(), dir)
    };
    let weak = Rc::downgrade(st);
    let app = app.clone();
    let done = move |result: Result<Option<PathBuf>, String>| {
        timing::mark("saved");
        if let Some(st) = weak.upgrade() {
            dispatch(&app, &st, Event::SaveFinished(result));
        }
    };
    let (Some(frozen), Some(layout), Some(target)) = (frozen, layout, target) else {
        glib::idle_add_local_once(move || done(Err("Nothing to save.".into())));
        return;
    };
    crate::sound::play_capture_sound();
    let (w, h) = (frozen.image.width, frozen.image.height);
    let bounds = layout.bounds();
    let scale = image_scale(&bounds, w, h).unwrap_or(1.0);
    let px = capture::target_px(&target, &layout, &bounds, scale, w, h);
    capture::store(&frozen.image, px, dir, done);
}

fn hide_overlay(st: &Shared) {
    let overlay = {
        let mut s = st.borrow_mut();
        if s.controller.state() == crate::controller::State::Idle {
            // Cancelled: the frozen frame is no longer needed.
            s.frozen = None;
            s.layout = None;
        }
        s.overlay.take()
    };
    if let Some(overlay) = overlay {
        if let Some(selection) = overlay.saved_selection() {
            let path = config::state_path();
            let mut ui_state: UiState = config::load(&path);
            ui_state.last_selection = Some(selection);
            if let Err(e) = config::save(&path, &ui_state) {
                eprintln!("flick: can't remember the selection: {e}");
            }
        }
        overlay.close();
    }
}

/// Where screenshots go, or `None` if GNOME's lockdown setting disables saving.
fn save_dir(config: &Config) -> Option<PathBuf> {
    let lockdown = gio::Settings::new("org.gnome.desktop.lockdown");
    if lockdown.boolean("disable-save-to-disk") {
        return None;
    }
    Some(config.screenshot_dir.clone().unwrap_or_else(|| {
        let pictures = glib::user_special_dir(glib::UserDirectory::Pictures);
        screenshots_dir(pictures.as_deref(), &glib::home_dir())
    }))
}
