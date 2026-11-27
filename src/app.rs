use crate::capture;
use crate::config::{self, Config, UiState};
use crate::controller::{Controller, Effect, Event, Mode, State};
use crate::geometry::{image_scale, Layout};
use crate::notify;
use crate::output::{reserve_pair, screencast_stem, screencasts_dir, screenshots_dir};
use crate::portal::{self, ScreenShare};
use crate::record::audio::{self, AudioChoice, MicChoice};
use crate::record::encoder::{pick_installed, Encoder};
use crate::record::finalize::remux;
use crate::record::recorder::{Finished, Recorder, RecorderEvent, Source as RecordSource};
use crate::record::region::crop_for;
use crate::selection;
use crate::shortcuts::{self, GioKeySettings, TAKEN};
use crate::timing;
use crate::ui::{layout_from_display, CaptureTarget, Frozen, Overlay, UiCommand};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

pub // Linux signal numbers (glib takes plain integers).
const SIGHUP: i32 = 1;
const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;
const APP_ID: &str = "io.github.khandakar227.Flick";

/// How long after the overlay closes the recording's screen share starts.
/// GNOME fades a closing window out over 150 ms; the first frame must come
/// after that.
pub const RECORD_START_DELAY: Duration = Duration::from_millis(200);

/// If starting the screen share took this long, GNOME's picker was shown.
const PICKER_SHOWN_AFTER: Duration = Duration::from_millis(300);
/// How long the closing picker stays visible (GNOME's 150 ms fade, with margin).
const PICKER_FADE: Duration = Duration::from_millis(250);

/// Frames to drop at the start: only after GNOME's picker, which fades out
/// while the recording begins.
fn skip_after_share_start(start_took: Duration) -> Duration {
    if start_took > PICKER_SHOWN_AFTER {
        PICKER_FADE
    } else {
        Duration::ZERO
    }
}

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
    /// Sound as chosen for the recording being started.
    record_audio: Option<AudioChoice>,
    /// Sound was wanted but no AAC encoder is installed.
    recording_no_sound: bool,
    /// Sound sources that couldn't be recorded (`desktop`, `mic`).
    recording_lost_sound: Vec<String>,
    /// The welcome window is open.
    first_run_open: bool,
    /// A recording is being started, running or finished (for error wording).
    recording_active: bool,
    recorder: Option<Recorder>,
    share: Option<ScreenShare>,
    recording_mkv: Option<PathBuf>,
    recording_mp4: Option<PathBuf>,
    /// The finished `.mkv` is being turned into an `.mp4`.
    finalizing: bool,
    /// The H.264 encoder, probed once.
    encoder: Option<Option<Encoder>>,
    /// GNOME is asked to hold off logout while a recording is open.
    logout_inhibit: Option<u32>,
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
    add_flag(&app, "record", "Record the screen, or stop the recording");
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
    // Logout, `kill`, Ctrl+C: finish a recording (or a save) before quitting.
    for signal in [SIGHUP, SIGINT, SIGTERM] {
        let (app, st) = (app.clone(), st.clone());
        glib::unix_signal_add_local(signal, move || {
            dispatch(&app, &st, Event::QuitRequested);
            glib::ControlFlow::Continue
        });
    }
    if let Err(e) = gstreamer::init() {
        eprintln!("flick: GStreamer failed to start: {e}");
    }
    st.borrow_mut().config = config::load(&config::config_path());
    give_back_record_key(st);
    // The first mic listing takes ~0.3 s (GStreamer meets PipeWire); do it now,
    // off the main thread, so the mic menu opens instantly later.
    std::mem::drop(gio::spawn_blocking(|| {
        let _ = audio::list_inputs();
    }));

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
        // Finishes a recording or a save first.
        dispatch(app, st, Event::QuitRequested);
    } else if opts.contains("background") {
        // Nothing to do: the primary instance is now running.
    } else if opts.contains("restore-shortcuts") {
        restore_shortcuts(cmd, st);
    } else if !st.borrow().config.first_run_done {
        // `--screenshot`, `--record` or plain `flick` before the welcome window was answered.
        show_first_run(app, st);
    } else {
        // `--screenshot`, `--record`, or no option at all.
        if let Some(t0) = cmd.getenv("FLICK_T0").and_then(|v| v.as_str().parse().ok()) {
            timing::set_t0(t0);
        }
        timing::mark("request-received");
        let token = cmd
            .getenv("XDG_ACTIVATION_TOKEN")
            .or_else(|| cmd.getenv("DESKTOP_STARTUP_ID"));
        st.borrow_mut().activation_token = token.map(|t| t.to_string());
        let event = if opts.contains("record") {
            Event::RecordRequested
        } else {
            Event::ScreenshotRequested
        };
        dispatch(app, st, event);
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
            if !use_print && shortcuts::is_installed(&GioKeySettings, &TAKEN) {
                // "Not Now" while an earlier "Use Print" is still in effect
                // (e.g. the config was deleted): give Print back to GNOME.
                let saved = s.config.shortcuts.take().unwrap_or_default();
                shortcuts::restore(&GioKeySettings, &saved, &TAKEN);
            }
            if use_print {
                let exe = std::env::current_exe().unwrap_or_default();
                match shortcuts::install(&GioKeySettings, &exe, &TAKEN, s.config.shortcuts.as_ref())
                {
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

/// A short-lived build also took Shift+Ctrl+Alt+R; give it back to GNOME.
fn give_back_record_key(st: &Shared) {
    let mut s = st.borrow_mut();
    let saved = s.config.shortcuts.clone().unwrap_or_default();
    let exe = std::env::current_exe().unwrap_or_default();
    if let Some(updated) = shortcuts::drop_record_key(&GioKeySettings, &exe, &saved) {
        if s.config.shortcuts.is_some() {
            s.config.shortcuts = Some(updated);
            if let Err(e) = config::save(&config::config_path(), &s.config) {
                eprintln!("flick: can't save settings: {e}");
            }
        }
    }
}

fn restore_shortcuts(cmd: &gio::ApplicationCommandLine, st: &Shared) {
    let mut s = st.borrow_mut();
    let saved = s.config.shortcuts.take();
    // Check GNOME's live settings too: the config may have been deleted.
    if saved.is_none() && !shortcuts::is_installed(&GioKeySettings, &TAKEN) {
        cmd.print_literal("Nothing to restore.\n");
        return;
    }
    shortcuts::restore(&GioKeySettings, &saved.unwrap_or_default(), &TAKEN);
    if let Err(e) = config::save(&config::config_path(), &s.config) {
        cmd.printerr_literal(&format!("flick: can't save settings: {e}\n"));
    }
    cmd.print_literal("Restored GNOME's Print key.\n");
}

/// Whether to hold off logout (`Some(true)`), stop holding it (`Some(false)`),
/// or leave it as it is, after the controller moved from `before` to `after`.
/// A recording holds logout from start to finish, so its file is never lost.
fn logout_hold(before: State, after: State) -> Option<bool> {
    let recording = |s| matches!(s, State::Starting | State::Recording | State::Stopping);
    match (recording(before), recording(after)) {
        (false, true) => Some(true),
        (true, false) => Some(false),
        _ => None,
    }
}

/// Feeds one event to the controller and carries out the resulting effects.
fn dispatch(app: &adw::Application, st: &Shared, event: Event) {
    let (before, after, effects) = {
        let mut s = st.borrow_mut();
        let before = s.controller.state();
        let effects = s.controller.handle(event);
        (before, s.controller.state(), effects)
    };
    match logout_hold(before, after) {
        Some(true) => {
            let cookie = app.inhibit(
                None::<&gtk::Window>,
                gtk::ApplicationInhibitFlags::LOGOUT,
                Some("Recording the screen"),
            );
            st.borrow_mut().logout_inhibit = Some(cookie);
        }
        Some(false) => {
            if let Some(cookie) = st.borrow_mut().logout_inhibit.take() {
                app.uninhibit(cookie);
            }
        }
        None => {}
    }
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
        Effect::NotifyError(message) => {
            if st.borrow().recording_active {
                notify::notify_record_error(app, &message);
            } else {
                notify::notify_error(app, &message);
            }
        }
        Effect::ReleaseMemory => {
            st.borrow_mut().recording_active = false;
            crate::mem::release_soon();
        }
        Effect::StartRecording => start_recording(app, st),
        Effect::StopRecording => stop_recording(app, st),
        Effect::Quit => app.quit(),
        Effect::NotifyRecorded(path) => {
            let (no_sound, lost) = {
                let s = st.borrow();
                (s.recording_no_sound, s.recording_lost_sound.clone())
            };
            notify::notify_recorded(app, &path, no_sound, &lost);
        }
    }
}

/// Stops the running recording. If there's none any more and no file is being
/// finished (it never started, or GNOME never answered), report the end so
/// Flick returns to idle instead of waiting.
fn stop_recording(app: &adw::Application, st: &Shared) {
    let (stopped, finalizing) = {
        let s = st.borrow();
        if let Some(recorder) = s.recorder.as_ref() {
            recorder.stop();
            (true, false)
        } else {
            (false, s.finalizing)
        }
    };
    if stopped || finalizing {
        return;
    }
    if let Some(share) = st.borrow_mut().share.take() {
        glib::MainContext::default().spawn_local(share.close());
    }
    // Stopped before anything started (or GNOME never answered): nothing to report.
    let (app, st) = (app.clone(), st.clone());
    glib::idle_add_local_once(move || dispatch(&app, &st, Event::RecordingCancelled));
}

/// The H.264 encoder, probed once per run.
fn encoder(st: &Shared) -> Option<Encoder> {
    *st.borrow_mut().encoder.get_or_insert_with(pick_installed)
}

fn start_recording(app: &adw::Application, st: &Shared) {
    let (frozen, layout, target, pointer, audio) = {
        let mut s = st.borrow_mut();
        s.recording_active = true;
        (
            s.frozen.take(),
            s.layout.take(),
            s.target.take(),
            s.record_pointer,
            s.record_audio.take(),
        )
    };
    let (app, st) = (app.clone(), st.clone());
    // Let the overlay leave the screen first, so it's never in the recording.
    glib::timeout_add_local_once(RECORD_START_DELAY, move || {
        glib::MainContext::default().spawn_local(async move {
            let stream = frozen.map(|f| (f.image.width, f.image.height));
            if let Err(message) =
                begin_recording(&app, &st, stream, layout, target, pointer, audio).await
            {
                dispatch(&app, &st, Event::RecordingFailed(message));
            }
        });
    });
}

async fn begin_recording(
    app: &adw::Application,
    st: &Shared,
    stream: Option<(u32, u32)>,
    layout: Option<Layout>,
    target: Option<CaptureTarget>,
    pointer: bool,
    audio: Option<AudioChoice>,
) -> Result<(), String> {
    if st.borrow().controller.state() != State::Starting {
        // Stopped during the start delay: don't open a screen share at all.
        return Ok(());
    }
    timing::mark("record-begin");
    let (Some(stream), Some(layout), Some(target)) = (stream, layout, target) else {
        return Err("Nothing to record.".into());
    };
    let encoder = encoder(st).ok_or("No H.264 encoder is installed.")?;
    let choice = audio.unwrap_or(AudioChoice {
        desktop: false,
        mic: None,
    });
    let wants_sound = choice.desktop || choice.mic.is_some();
    let sound = if wants_sound {
        audio::plan(
            &choice,
            &audio::list_inputs(),
            audio::installed_aac_encoder(),
        )
    } else {
        None
    };
    {
        let mut s = st.borrow_mut();
        s.recording_no_sound = wants_sound && sound.is_none();
        s.recording_lost_sound.clear();
    }
    let crop = crop_for(&target, &layout, stream.0, stream.1);
    let videos = glib::user_special_dir(glib::UserDirectory::Videos);
    let dir = screencasts_dir(videos.as_deref(), &glib::home_dir());
    let stem = glib::DateTime::now_local()
        .map(|t| screencast_stem(&t))
        .unwrap_or_else(|_| "Screencast".into());
    let (mkv, mp4) = reserve_pair(&dir, &stem)
        .map_err(|e| format!("Couldn't create the recording file: {e}"))?;

    let token = config::load::<UiState>(&config::state_path()).screencast_token;
    let share_started = std::time::Instant::now();
    let mut share = match ScreenShare::start(token, portal::cursor_mode(pointer)).await {
        Ok(share) => share,
        Err(e) => {
            remember_screen_token(e.token);
            let _ = std::fs::remove_file(&mkv);
            return Err(e.message);
        }
    };
    remember_screen_token(share.token.clone());
    timing::mark("share-started");
    if st.borrow().controller.state() != State::Starting {
        // Stopped (or timed out) while GNOME was still answering: undo quietly.
        share.close().await;
        let _ = std::fs::remove_file(&mkv);
        return Ok(());
    }
    let Some(fd) = share.take_fd() else {
        share.close().await;
        let _ = std::fs::remove_file(&mkv);
        return Err("Couldn't read the screen.".into());
    };

    let weak = Rc::downgrade(st);
    let app_for_events = app.clone();
    let on_event: Rc<dyn Fn(RecorderEvent)> = Rc::new(move |event| {
        if let Some(st) = weak.upgrade() {
            on_recorder_event(&app_for_events, &st, event);
        }
    });
    let source = RecordSource::ScreenShare {
        fd,
        node: share.node,
    };
    let recorder =
        match Recorder::start(source, stream, crop, encoder, sound, mkv.clone(), on_event) {
            Ok(recorder) => recorder,
            Err(e) => {
                share.close().await;
                let _ = std::fs::remove_file(&mkv);
                return Err(e);
            }
        };
    timing::mark("recorder-started");
    let skip = skip_after_share_start(share_started.elapsed());
    if !skip.is_zero() {
        recorder.skip_initial(skip);
    }
    // GNOME's "Stop sharing" ends the recording like the hotkey does.
    let weak = Rc::downgrade(st);
    let app_for_close = app.clone();
    share.on_closed(move || {
        if let Some(st) = weak.upgrade() {
            dispatch(&app_for_close, &st, Event::StopRequested);
        }
    });
    let mut s = st.borrow_mut();
    s.recorder = Some(recorder);
    s.share = Some(share);
    s.recording_mkv = Some(mkv);
    s.recording_mp4 = Some(mp4);
    Ok(())
}

fn on_recorder_event(app: &adw::Application, st: &Shared, event: RecorderEvent) {
    match event {
        RecorderEvent::Started => {
            timing::mark("record-started");
            dispatch(app, st, Event::RecordingStarted);
        }
        RecorderEvent::SourceEnded => dispatch(app, st, Event::StopRequested),
        RecorderEvent::Finished(finished) => finish_recording(app, st, finished),
    }
}

/// The recording is over: end the screen share, turn the `.mkv` into an
/// `.mp4`, and tell the controller.
fn finish_recording(app: &adw::Application, st: &Shared, finished: Finished) {
    let (recorder, share, mp4) = {
        let mut s = st.borrow_mut();
        s.recording_mkv.take();
        (s.recorder.take(), s.share.take(), s.recording_mp4.take())
    };
    // This runs inside the recorder's own bus watch: drop it afterwards.
    glib::idle_add_local_once(move || drop(recorder));
    if let Some(share) = share {
        glib::MainContext::default().spawn_local(share.close());
    }
    let Some(mp4) = mp4 else { return };
    let Finished {
        file,
        has_audio,
        error,
        lost_sound,
    } = finished;
    let Some(mkv) = file else {
        // No picture was recorded, so there's no file: a stop is just a cancel.
        let event = match error {
            Some(message) => Event::RecordingFinished(Err(message)),
            None => Event::RecordingCancelled,
        };
        dispatch(app, st, event);
        return;
    };
    // Save what was written (even after a failure), then report once.
    {
        let mut s = st.borrow_mut();
        s.finalizing = true;
        s.recording_lost_sound = lost_sound;
    }
    let (app, st) = (app.clone(), st.clone());
    glib::MainContext::default().spawn_local(async move {
        let out = mp4.clone();
        let remuxed = gio::spawn_blocking(move || remux(&mkv, &out, has_audio))
            .await
            .unwrap_or_else(|_| Err("Couldn't finish the recording.".into()));
        timing::mark("finalized");
        let finished = match (error, remuxed) {
            (None, Ok(())) => Ok(mp4),
            (None, Err(e)) => Err(format!(
                "{e} The recording was kept as an .mkv file in Screencasts."
            )),
            (Some(e), Ok(())) => Err(format!(
                "{e} What was recorded so far was saved in Screencasts."
            )),
            (Some(e), Err(_)) => Err(format!(
                "{e} The recording was kept as an .mkv file in Screencasts."
            )),
        };
        st.borrow_mut().finalizing = false;
        dispatch(&app, &st, Event::RecordingFinished(finished));
    });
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

/// Remembers Show Pointer and the sound choice for the next recording.
fn remember_record_choices(pointer: bool, audio: &AudioChoice) {
    let path = config::state_path();
    let mut ui_state: UiState = config::load(&path);
    ui_state.record_pointer = Some(pointer);
    ui_state.record_desktop_audio = Some(audio.desktop);
    ui_state.record_mic = Some(audio.mic.is_some());
    if let Some(device) = &audio.mic {
        ui_state.record_mic_device = Some(device.clone());
    }
    if let Err(e) = config::save(&path, &ui_state) {
        eprintln!("flick: can't remember the recording choices: {e}");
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
    let mic_device = ui_state
        .record_mic_device
        .clone()
        .unwrap_or(MicChoice::Default);
    let audio = AudioChoice {
        desktop: ui_state.record_desktop_audio.unwrap_or(true),
        mic: ui_state
            .record_mic
            .unwrap_or(false)
            .then(|| mic_device.clone()),
    };

    let weak = Rc::downgrade(st);
    let app_for_cmd = app.clone();
    let on_command: Rc<dyn Fn(UiCommand)> = Rc::new(move |command| {
        let Some(st) = weak.upgrade() else { return };
        match command {
            UiCommand::Capture {
                target,
                mode,
                pointer,
                audio,
            } => {
                timing::mark("capture-pressed");
                if mode == Mode::Record {
                    remember_record_choices(pointer, &audio);
                }
                {
                    let mut s = st.borrow_mut();
                    s.target = Some(target);
                    s.record_pointer = pointer;
                    s.record_audio = Some(audio);
                }
                dispatch(&app_for_cmd, &st, Event::Capture(mode));
            }
            UiCommand::Cancel => dispatch(&app_for_cmd, &st, Event::Cancel),
        }
    });

    let overlay = Overlay::show(
        app, frozen, layout, initial, token, mode, pointer, audio, mic_device, on_command,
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn desktop_file_and_icon_are_named_after_the_app_id() {
        // GNOME matches the running app, its notifications and its icon to
        // these files by the app ID, so all of them must use the same one.
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let desktop = data.join(format!("{APP_ID}.desktop.in"));
        let text = std::fs::read_to_string(&desktop)
            .unwrap_or_else(|e| panic!("{}: {e}", desktop.display()));
        assert!(
            text.lines().any(|l| l == format!("Icon={APP_ID}")),
            "{} doesn't use the icon {APP_ID}",
            desktop.display()
        );
        let icon = data.join("icons").join(format!("{APP_ID}.svg"));
        assert!(icon.exists(), "no icon at {}", icon.display());
    }

    #[test]
    fn a_recording_holds_logout_until_it_is_finished() {
        use State::*;
        assert_eq!(logout_hold(Selecting, Starting), Some(true));
        assert_eq!(logout_hold(Starting, Recording), None);
        assert_eq!(logout_hold(Recording, Stopping), None);
        assert_eq!(logout_hold(Stopping, Idle), Some(false));
        assert_eq!(logout_hold(Starting, Idle), Some(false));
        assert_eq!(logout_hold(Recording, Idle), Some(false));
        // Screenshots are quick: never held.
        assert_eq!(logout_hold(Idle, Grabbing(Mode::Screenshot)), None);
        assert_eq!(logout_hold(Selecting, Saving), None);
        assert_eq!(logout_hold(Saving, Idle), None);
        assert_eq!(logout_hold(Selecting, Idle), None);
        assert_eq!(logout_hold(Idle, Idle), None);
    }

    #[test]
    fn record_start_waits_for_overlay_close_animation() {
        // GNOME fades a closing window out over 150 ms.
        assert!(RECORD_START_DELAY >= Duration::from_millis(170));
    }

    #[test]
    fn picker_fade_is_skipped_only_after_a_picker() {
        assert_eq!(
            skip_after_share_start(Duration::from_millis(35)),
            Duration::ZERO
        );
        assert_eq!(
            skip_after_share_start(Duration::from_secs(3)),
            Duration::from_millis(250)
        );
    }
}
