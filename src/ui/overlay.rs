//! The capture overlay: one fullscreen window per monitor, drawn over a frozen
//! frame of the screen (GNOME 46 shows nothing behind a fullscreen window, so a
//! see-through overlay isn't possible). It owns the selection and turns input
//! into model updates or `UiCommand`s; the decisions themselves live in
//! `SelectionModel` and `map_key`.

use super::canvas::SelectionCanvas;
use super::panel::{Panel, PanelActions};
use crate::controller::Mode;
use crate::geometry::{Layout, Monitor, Point, Rect};
use crate::image::RgbaImage;
use crate::keys::{map_key, Command, Source};
use crate::record::audio::{AudioChoice, MicChoice};
use crate::selection::{DragKind, Handle, SavedSelection, SelectionModel};
use gtk::prelude::*;
use gtk::{gdk, glib};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Debug, Clone, PartialEq)]
pub enum CaptureTarget {
    /// `rect` is in the monitor's local logical coordinates.
    Region {
        monitor: usize,
        rect: Rect,
    },
    Screen {
        monitor: usize,
    },
}

/// The frozen frame the overlay is drawn over; it covers the whole `Layout`.
pub struct Frozen {
    pub image: Rc<RgbaImage>,
    pub texture: gdk::Texture,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UiCommand {
    /// `pointer` and `audio` only matter in record mode.
    Capture {
        target: CaptureTarget,
        mode: Mode,
        pointer: bool,
        audio: AudioChoice,
    },
    Cancel,
}

/// The monitor that carries the panel. Proper primary-monitor detection comes in Phase 5.
const PANEL_MONITOR: usize = 0;

/// Overlay shortcuts run before any focused panel button sees the key, so
/// Enter and Space always capture, as in GNOME.
const KEY_PHASE: gtk::PropagationPhase = gtk::PropagationPhase::Capture;

/// A close request from outside Flick (Alt+F4, the overview) cancels the
/// capture; either way the window is allowed to close.
fn on_close_request(closing: bool, cancel: impl FnOnce()) -> glib::Propagation {
    if !closing {
        cancel();
    }
    glib::Propagation::Proceed
}

/// Cancel once focus has left all of Flick's overlay windows (another app,
/// the overview), but not before the overlay was first focused or while Flick
/// is closing it itself. GNOME's own UI is modal, so it never lingers.
fn should_cancel_on_focus_loss(any_active: bool, closing: bool, was_active: bool) -> bool {
    was_active && !any_active && !closing
}

pub(crate) struct OverlayState {
    pub layout: Layout,
    pub source: Source,
    /// The monitor the selection is on.
    pub sel_monitor: usize,
    /// The monitor picked in Screen mode.
    pub screen_monitor: usize,
    pub model: SelectionModel,
    pub frozen: Rc<Frozen>,
    /// Set by `Overlay::close` so window close requests are let through.
    pub closing: bool,
    /// One of the overlay windows has had keyboard focus.
    pub has_been_active: bool,
    pub canvases: Vec<SelectionCanvas>,
    pub mode: Mode,
    /// Show Pointer, used in record mode.
    pub pointer: bool,
    /// Sound for recordings: desktop sound, mic on, and which mic.
    pub desktop_audio: bool,
    pub mic: bool,
    pub mic_device: MicChoice,
    /// The panel, so key presses can keep its toggles in step.
    pub panel: Option<Rc<Panel>>,
}

impl OverlayState {
    fn local_bounds(&self, monitor: usize) -> Rect {
        let m = &self.layout.monitors[monitor].logical;
        Rect::new(0.0, 0.0, m.w, m.h)
    }

    fn target(&self) -> CaptureTarget {
        match self.source {
            Source::Screen => CaptureTarget::Screen {
                monitor: self.screen_monitor,
            },
            _ => CaptureTarget::Region {
                monitor: self.sel_monitor,
                rect: self.model.rect(),
            },
        }
    }

    fn capture(&self) -> UiCommand {
        UiCommand::Capture {
            target: self.target(),
            mode: self.mode,
            pointer: self.pointer,
            audio: AudioChoice {
                desktop: self.desktop_audio,
                mic: self.mic.then(|| self.mic_device.clone()),
            },
        }
    }

    fn redraw(&self) {
        for c in &self.canvases {
            c.queue_draw();
        }
    }
}

pub fn layout_from_display(d: &gdk::Display) -> Layout {
    let monitors = d.monitors();
    let monitors = (0..monitors.n_items())
        .filter_map(|i| monitors.item(i).and_downcast::<gdk::Monitor>())
        .enumerate()
        .map(|(i, m)| {
            let g = m.geometry();
            Monitor {
                connector: m
                    .connector()
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| format!("monitor-{i}")),
                logical: Rect::new(
                    f64::from(g.x()),
                    f64::from(g.y()),
                    f64::from(g.width()),
                    f64::from(g.height()),
                ),
                scale: m.scale(),
            }
        })
        .collect();
    Layout { monitors }
}

pub struct Overlay {
    state: Rc<RefCell<OverlayState>>,
    windows: Vec<gtk::Window>,
    /// Widgets drawn on top of the canvases (the panel).
    decorations: Vec<gtk::Widget>,
}

impl Overlay {
    // The overlay's whole starting state; grouping it would only add a struct.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        app: &adw::Application,
        frozen: Rc<Frozen>,
        layout: Layout,
        initial: Option<(usize, Rect)>,
        activation_token: Option<String>,
        mode: Mode,
        pointer: bool,
        audio: AudioChoice,
        mic_device: MicChoice,
        on_command: Rc<dyn Fn(UiCommand)>,
    ) -> Overlay {
        let (sel_monitor, initial_rect) = match initial {
            Some((i, r)) if i < layout.monitors.len() => (i, Some(r)),
            _ => (PANEL_MONITOR, None),
        };
        let bounds = {
            let m = &layout.monitors[sel_monitor].logical;
            Rect::new(0.0, 0.0, m.w, m.h)
        };
        let state = Rc::new(RefCell::new(OverlayState {
            layout,
            source: Source::Selection,
            sel_monitor,
            screen_monitor: sel_monitor,
            model: SelectionModel::new(bounds, initial_rect),
            frozen,
            closing: false,
            has_been_active: false,
            canvases: Vec::new(),
            mode,
            pointer,
            desktop_audio: audio.desktop,
            mic: audio.mic.is_some(),
            mic_device: audio.mic.clone().unwrap_or(mic_device),
            panel: None,
        }));

        let display = gdk::Display::default().expect("a display");
        let gdk_monitors: Vec<gdk::Monitor> = {
            let list = display.monitors();
            (0..list.n_items())
                .filter_map(|i| list.item(i).and_downcast::<gdk::Monitor>())
                .collect()
        };
        let connectors: Vec<String> = state
            .borrow()
            .layout
            .monitors
            .iter()
            .map(|m| m.connector.clone())
            .collect();
        let mut windows = Vec::new();
        for (i, connector) in connectors.iter().enumerate() {
            let Some(gdk_monitor) = gdk_monitors
                .iter()
                .find(|m| m.connector().as_deref() == Some(connector.as_str()))
                .or(gdk_monitors.get(i))
            else {
                continue;
            };
            let canvas = SelectionCanvas::new(&state, i);
            let stack = gtk::Overlay::new();
            stack.set_child(Some(&canvas));
            let window = gtk::Window::builder()
                .application(app)
                .decorated(false)
                .child(&stack)
                .build();
            window.add_css_class("flick-overlay");
            attach_input(&state, &canvas, &window, &on_command);
            window.fullscreen_on_monitor(gdk_monitor);
            state.borrow_mut().canvases.push(canvas);
            windows.push(window);
        }

        let mut overlay = Overlay {
            state,
            windows,
            decorations: Vec::new(),
        };

        let panel = build_panel(&overlay.state, &on_command);
        overlay.add_decoration(&panel.widget());
        // Present the panel window last so it ends up with keyboard focus.
        for (i, w) in overlay.windows.iter().enumerate() {
            if i != PANEL_MONITOR {
                w.present();
            }
        }
        if let Some(w) = overlay.panel_window() {
            if let Some(token) = activation_token.as_deref() {
                w.set_startup_id(token);
            }
            w.present();
        }
        overlay
    }

    /// The window on the panel's monitor (for timing hooks and the panel itself).
    pub fn panel_window(&self) -> Option<&gtk::Window> {
        self.windows.get(PANEL_MONITOR).or(self.windows.first())
    }

    /// The `gtk::Overlay` inside the panel window, where decorations go.
    pub(crate) fn panel_stack(&self) -> Option<gtk::Overlay> {
        self.panel_window()?.child().and_downcast::<gtk::Overlay>()
    }

    pub(crate) fn add_decoration(&mut self, widget: &impl IsA<gtk::Widget>) {
        if let Some(stack) = self.panel_stack() {
            stack.add_overlay(widget);
            self.decorations.push(widget.clone().upcast());
        }
    }

    pub fn saved_selection(&self) -> Option<SavedSelection> {
        let s = self.state.borrow();
        let m = s.layout.monitors.get(s.sel_monitor)?;
        let r = s.model.rect();
        Some(SavedSelection {
            connector: m.connector.clone(),
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
        })
    }

    pub fn close(self) {
        {
            let mut s = self.state.borrow_mut();
            s.closing = true;
            s.panel = None;
        }
        for w in &self.windows {
            w.close();
        }
        self.state.borrow_mut().canvases.clear();
    }
}

/// Builds the bottom panel, wired to the overlay state, showing its current
/// mode, pointer and sound choice, and keeps it in the state.
fn build_panel(state: &Rc<RefCell<OverlayState>>, on_command: &Rc<dyn Fn(UiCommand)>) -> Rc<Panel> {
    let weak = Rc::downgrade(state);
    let on_source: Rc<dyn Fn(Source)> = Rc::new(move |s| {
        if let Some(st) = weak.upgrade() {
            apply_source(&st, s);
        }
    });
    let weak = Rc::downgrade(state);
    let cmd = on_command.clone();
    let on_capture: Rc<dyn Fn()> = Rc::new(move || {
        let Some(st) = weak.upgrade() else { return };
        let command = st.borrow().capture();
        cmd(command);
    });
    let cmd = on_command.clone();
    let on_close: Rc<dyn Fn()> = Rc::new(move || cmd(UiCommand::Cancel));
    let weak = Rc::downgrade(state);
    let on_mode: Rc<dyn Fn(Mode)> = Rc::new(move |m| {
        if let Some(st) = weak.upgrade() {
            apply_mode(&st, m);
        }
    });
    let weak = Rc::downgrade(state);
    let on_pointer: Rc<dyn Fn(bool)> = Rc::new(move |p| {
        if let Some(st) = weak.upgrade() {
            apply_pointer(&st, p);
        }
    });
    let weak = Rc::downgrade(state);
    let on_desktop_audio: Rc<dyn Fn(bool)> = Rc::new(move |on| {
        if let Some(st) = weak.upgrade() {
            apply_desktop_audio(&st, on);
        }
    });
    let weak = Rc::downgrade(state);
    let on_mic: Rc<dyn Fn(bool)> = Rc::new(move |on| {
        if let Some(st) = weak.upgrade() {
            apply_mic(&st, on, None);
        }
    });
    let weak = Rc::downgrade(state);
    let on_mic_device: Rc<dyn Fn(MicChoice)> = Rc::new(move |device| {
        if let Some(st) = weak.upgrade() {
            apply_mic(&st, true, Some(device));
        }
    });
    let panel = Rc::new(Panel::new(PanelActions {
        source: on_source,
        capture: on_capture,
        close: on_close,
        mode: on_mode,
        pointer: on_pointer,
        desktop_audio: on_desktop_audio,
        mic: on_mic,
        mic_device: on_mic_device,
    }));
    // Setting a toggle fires its handler, which borrows the state mutably, so
    // no borrow may be held while the panel is updated.
    let (mode, pointer, desktop, mic, device) = {
        let s = state.borrow();
        (
            s.mode,
            s.pointer,
            s.desktop_audio,
            s.mic,
            s.mic_device.clone(),
        )
    };
    panel.set_mode(mode);
    panel.set_pointer(pointer);
    panel.set_audio(desktop, mic, &device);
    state.borrow_mut().panel = Some(panel.clone());
    panel
}

/// Switches between Selection and Screen and lets the panel know.
pub(crate) fn apply_source(state: &Rc<RefCell<OverlayState>>, source: Source) {
    let panel = {
        let mut s = state.borrow_mut();
        if source == Source::Window || s.source == source {
            return;
        }
        s.source = source;
        s.redraw();
        s.panel.clone()
    };
    if let Some(p) = panel {
        p.set_source(source);
    }
}

/// Switches between screenshot and record mode and lets the panel know.
pub(crate) fn apply_mode(state: &Rc<RefCell<OverlayState>>, mode: Mode) {
    let panel = {
        let mut s = state.borrow_mut();
        if s.mode == mode {
            return;
        }
        s.mode = mode;
        s.panel.clone()
    };
    if let Some(p) = panel {
        p.set_mode(mode);
    }
}

/// Lets the panel show the current sound choice.
fn sync_audio(state: &Rc<RefCell<OverlayState>>) {
    let (panel, desktop, mic, device) = {
        let s = state.borrow();
        (
            s.panel.clone(),
            s.desktop_audio,
            s.mic,
            s.mic_device.clone(),
        )
    };
    if let Some(p) = panel {
        p.set_audio(desktop, mic, &device);
    }
}

/// Turns desktop sound on or off (record mode only).
pub(crate) fn apply_desktop_audio(state: &Rc<RefCell<OverlayState>>, on: bool) {
    {
        let mut s = state.borrow_mut();
        if s.mode != Mode::Record || s.desktop_audio == on {
            return;
        }
        s.desktop_audio = on;
    }
    sync_audio(state);
}

/// Turns the mic on or off (record mode only); `device` also picks which mic.
pub(crate) fn apply_mic(state: &Rc<RefCell<OverlayState>>, on: bool, device: Option<MicChoice>) {
    {
        let mut s = state.borrow_mut();
        if s.mode != Mode::Record {
            return;
        }
        let device_changed = device.as_ref().is_some_and(|d| *d != s.mic_device);
        if s.mic == on && !device_changed {
            return;
        }
        s.mic = on;
        if let Some(d) = device {
            s.mic_device = d;
        }
    }
    sync_audio(state);
}

/// Turns Show Pointer on or off (record mode only) and lets the panel know.
pub(crate) fn apply_pointer(state: &Rc<RefCell<OverlayState>>, pointer: bool) {
    let panel = {
        let mut s = state.borrow_mut();
        if s.mode != Mode::Record || s.pointer == pointer {
            return;
        }
        s.pointer = pointer;
        s.panel.clone()
    };
    if let Some(p) = panel {
        p.set_pointer(pointer);
    }
}

fn cursor_for(kind: DragKind) -> &'static str {
    match kind {
        DragKind::Create => "crosshair",
        DragKind::Move => "move",
        DragKind::Resize(Handle::TopLeft | Handle::BottomRight) => "nwse-resize",
        DragKind::Resize(Handle::TopRight | Handle::BottomLeft) => "nesw-resize",
    }
}

fn attach_input(
    state: &Rc<RefCell<OverlayState>>,
    canvas: &SelectionCanvas,
    window: &gtk::Window,
    on_command: &Rc<dyn Fn(UiCommand)>,
) {
    let monitor = canvas.monitor();

    let drag = gtk::GestureDrag::new();
    let st = Rc::downgrade(state);
    drag.connect_drag_begin(move |_, x, y| {
        let Some(st) = st.upgrade() else { return };
        let mut s = st.borrow_mut();
        let p = Point::new(x, y);
        match s.source {
            Source::Screen => s.screen_monitor = monitor,
            _ if s.sel_monitor != monitor => {
                let bounds = s.local_bounds(monitor);
                s.sel_monitor = monitor;
                s.model = SelectionModel::new(bounds, None);
                s.model.begin_create(p);
            }
            _ => s.model.begin_drag(p),
        }
        s.redraw();
    });
    let st = Rc::downgrade(state);
    let follow = move |g: &gtk::GestureDrag, dx: f64, dy: f64, end: bool| {
        let Some(st) = st.upgrade() else { return };
        let Some((x, y)) = g.start_point() else {
            return;
        };
        let mut s = st.borrow_mut();
        if s.source != Source::Selection || s.sel_monitor != monitor {
            return;
        }
        let p = Point::new(x + dx, y + dy);
        if end {
            s.model.end_drag(p);
        } else {
            s.model.update_drag(p);
        }
        s.redraw();
    };
    let f = follow.clone();
    drag.connect_drag_update(move |g, dx, dy| f(g, dx, dy, false));
    drag.connect_drag_end(move |g, dx, dy| follow(g, dx, dy, true));
    canvas.add_controller(drag);

    let motion = gtk::EventControllerMotion::new();
    let st = Rc::downgrade(state);
    let c = canvas.clone();
    motion.connect_motion(move |_, x, y| {
        let Some(st) = st.upgrade() else { return };
        let s = st.borrow();
        let name = match s.source {
            Source::Selection if s.sel_monitor == monitor && !s.model.is_dragging() => {
                cursor_for(s.model.hit_test(Point::new(x, y)))
            }
            Source::Selection if s.model.is_dragging() => return,
            Source::Selection => "crosshair",
            _ => "default",
        };
        c.set_cursor_from_name(Some(name));
    });
    canvas.add_controller(motion);

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(KEY_PHASE);
    let st = Rc::downgrade(state);
    let cmd = on_command.clone();
    keys.connect_key_pressed(move |_, key, _, mods| {
        let Some(st) = st.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let (source, menu_open) = {
            let s = st.borrow();
            (s.source, s.panel.as_ref().is_some_and(|p| p.menu_open()))
        };
        if menu_open {
            // The mic menu handles its own keys (Esc closes just the menu).
            return glib::Propagation::Proceed;
        }
        let Some(command) = map_key(key, mods, source) else {
            return glib::Propagation::Proceed;
        };
        match command {
            Command::Capture => {
                let command = st.borrow().capture();
                cmd(command);
            }
            Command::ToggleMode => {
                let next = match st.borrow().mode {
                    Mode::Screenshot => Mode::Record,
                    Mode::Record => Mode::Screenshot,
                };
                apply_mode(&st, next);
            }
            Command::TogglePointer => {
                let next = !st.borrow().pointer;
                apply_pointer(&st, next);
            }
            Command::ToggleMic => {
                let next = !st.borrow().mic;
                apply_mic(&st, next, None);
            }
            Command::ToggleDesktopAudio => {
                let next = !st.borrow().desktop_audio;
                apply_desktop_audio(&st, next);
            }
            Command::Cancel => cmd(UiCommand::Cancel),
            Command::SetSource(s) => apply_source(&st, s),
            Command::Nudge { dx, dy } => {
                let mut s = st.borrow_mut();
                s.model.nudge(dx, dy);
                s.redraw();
            }
            Command::PickMonitor(dir) => {
                let mut s = st.borrow_mut();
                if let Some(j) = s.layout.neighbor(s.screen_monitor, dir) {
                    s.screen_monitor = j;
                    s.redraw();
                }
            }
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);

    let st = Rc::downgrade(state);
    let cmd = on_command.clone();
    window.connect_close_request(move |_| {
        let closing = st.upgrade().map(|s| s.borrow().closing).unwrap_or(true);
        on_close_request(closing, || cmd(UiCommand::Cancel))
    });

    // Losing focus to another app or the overview cancels, as GNOME's modal UI would.
    let st = Rc::downgrade(state);
    let cmd = on_command.clone();
    window.connect_is_active_notify(move |_| {
        let (st, cmd) = (st.clone(), cmd.clone());
        // Check after GTK has finished moving focus between Flick's own windows.
        glib::idle_add_local_once(move || {
            let Some(st) = st.upgrade() else { return };
            let cancel = {
                let mut s = st.borrow_mut();
                let any_active = s.canvases.iter().any(|c| {
                    c.root()
                        .and_downcast::<gtk::Window>()
                        .is_some_and(|w| w.is_active())
                });
                s.has_been_active |= any_active;
                should_cancel_on_focus_loss(any_active, s.closing, s.has_been_active)
            };
            if cancel {
                cmd(UiCommand::Cancel);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// The overlay's state for one 64×64 monitor, set up as `Overlay::show` does.
    fn test_state(mode: Mode, pointer: bool, audio: AudioChoice) -> Rc<RefCell<OverlayState>> {
        let image = RgbaImage {
            width: 1,
            height: 1,
            data: vec![0; 4],
        };
        let texture = gdk::MemoryTexture::new(
            1,
            1,
            gdk::MemoryFormat::R8g8b8a8,
            &glib::Bytes::from(&image.data[..]),
            4,
        )
        .upcast();
        let bounds = Rect::new(0.0, 0.0, 64.0, 64.0);
        Rc::new(RefCell::new(OverlayState {
            layout: Layout {
                monitors: vec![Monitor {
                    connector: "TEST-1".into(),
                    logical: bounds,
                    scale: 1.0,
                }],
            },
            source: Source::Selection,
            sel_monitor: 0,
            screen_monitor: 0,
            model: SelectionModel::new(bounds, None),
            frozen: Rc::new(Frozen {
                image: Rc::new(image),
                texture,
            }),
            closing: false,
            has_been_active: false,
            canvases: Vec::new(),
            mode,
            pointer,
            desktop_audio: audio.desktop,
            mic: audio.mic.is_some(),
            mic_device: audio.mic.unwrap_or(MicChoice::Default),
            panel: None,
        }))
    }

    /// Opening the overlay with sound on used to abort Flick: the panel's
    /// toggles fired their handlers while the state was still borrowed.
    /// (One test: GTK may only be initialised from one thread.)
    #[test]
    fn panel_shows_the_choices_and_follows_every_control() {
        gtk::init().expect("GTK needs the session's display");
        let on_command: Rc<dyn Fn(UiCommand)> = Rc::new(|_| {});

        // Print: screenshot mode, desktop sound remembered as on.
        let audio = AudioChoice {
            desktop: true,
            mic: None,
        };
        let state = test_state(Mode::Screenshot, false, audio);
        let panel = build_panel(&state, &on_command);
        assert!(state
            .borrow()
            .panel
            .as_ref()
            .is_some_and(|p| Rc::ptr_eq(p, &panel)));
        assert_eq!(panel.shown(), (Mode::Screenshot, false, true, false));
        let s = state.borrow();
        assert_eq!((s.desktop_audio, s.mic), (true, false));
        drop(s);

        // Record mode with the pointer, desktop sound and mic all on.
        let audio = AudioChoice {
            desktop: true,
            mic: Some(MicChoice::Default),
        };
        let state = test_state(Mode::Record, true, audio);
        let panel = build_panel(&state, &on_command);
        assert_eq!(panel.shown(), (Mode::Record, true, true, true));
        let s = state.borrow();
        assert_eq!(
            (s.mode, s.pointer, s.desktop_audio, s.mic),
            (Mode::Record, true, true, true)
        );
        drop(s);

        every_control_keeps_panel_and_state_in_step();
    }

    /// The button whose tooltip, or whose label inside, is `name`.
    fn button(root: &gtk::Widget, name: &str) -> gtk::Button {
        let mut stack = vec![root.clone()];
        while let Some(w) = stack.pop() {
            if let Some(b) = w.downcast_ref::<gtk::Button>() {
                let label = b
                    .child()
                    .and_then(|c| c.last_child())
                    .and_then(|l| l.downcast::<gtk::Label>().ok())
                    .map(|l| l.label().to_string());
                if b.tooltip_text().as_deref() == Some(name) || label.as_deref() == Some(name) {
                    return b.clone();
                }
            }
            let mut child = w.first_child();
            while let Some(c) = child {
                child = c.next_sibling();
                stack.push(c);
            }
        }
        panic!("no {name} button");
    }

    /// Clicks every panel control, and mixes in the key paths, in both modes:
    /// nothing may abort (a borrow held across a GTK signal) and the panel must
    /// always show what the overlay will record.
    fn every_control_keeps_panel_and_state_in_step() {
        let sent: Rc<RefCell<Vec<UiCommand>>> = Rc::default();
        let log = sent.clone();
        let on_command: Rc<dyn Fn(UiCommand)> = Rc::new(move |c| log.borrow_mut().push(c));
        let audio = AudioChoice {
            desktop: true,
            mic: None,
        };
        let state = test_state(Mode::Screenshot, false, audio);
        let panel = build_panel(&state, &on_command);
        let root = panel.widget();
        let in_step = |why: &str| {
            let s = state.borrow();
            assert_eq!(
                panel.shown(),
                (s.mode, s.pointer, s.desktop_audio, s.mic),
                "after {why}"
            );
        };
        let click = |name: &str| {
            button(&root, name).emit_clicked();
            in_step(name);
        };

        click("Record Screen");
        assert_eq!(state.borrow().mode, Mode::Record);
        click("Record Desktop Sound");
        assert!(!state.borrow().desktop_audio);
        click("Record Microphone");
        assert!(state.borrow().mic);
        click("Show Pointer");
        assert!(state.borrow().pointer);
        click("Screen");
        assert_eq!(state.borrow().source, Source::Screen);
        click("Selection");
        assert_eq!(state.borrow().source, Source::Selection);

        // The keys: M, A, P, picking a mic in the menu, C.
        apply_mic(&state, false, None);
        in_step("M");
        apply_desktop_audio(&state, true);
        in_step("A");
        apply_pointer(&state, false);
        in_step("P");
        apply_mic(&state, true, Some(MicChoice::Device("usb-mic".into())));
        in_step("mic menu");
        assert_eq!(
            state.borrow().mic_device,
            MicChoice::Device("usb-mic".into())
        );
        apply_source(&state, Source::Screen);
        in_step("C");

        click("Start Recording");
        assert_eq!(
            sent.borrow().last(),
            Some(&UiCommand::Capture {
                target: CaptureTarget::Screen { monitor: 0 },
                mode: Mode::Record,
                pointer: false,
                audio: AudioChoice {
                    desktop: true,
                    mic: Some(MicChoice::Device("usb-mic".into())),
                },
            })
        );

        // Back to screenshots: the sound and pointer keys do nothing there.
        apply_mode(&state, Mode::Screenshot);
        in_step("V");
        apply_desktop_audio(&state, false);
        apply_mic(&state, false, None);
        apply_pointer(&state, true);
        in_step("A/M/P in screenshot mode");
        assert!(state.borrow().desktop_audio && state.borrow().mic);
        click("Record Screen");
        click("Take Screenshot");
        click("Close");
        assert_eq!(sent.borrow().last(), Some(&UiCommand::Cancel));
    }

    #[test]
    fn outside_close_cancels_and_lets_window_close() {
        let cancelled = Cell::new(false);
        assert_eq!(
            on_close_request(false, || cancelled.set(true)),
            glib::Propagation::Proceed
        );
        assert!(cancelled.get());
    }

    #[test]
    fn our_own_close_proceeds_without_cancel() {
        let cancelled = Cell::new(false);
        assert_eq!(
            on_close_request(true, || cancelled.set(true)),
            glib::Propagation::Proceed
        );
        assert!(!cancelled.get());
    }

    #[test]
    fn overlay_keys_run_before_focused_buttons() {
        assert_eq!(KEY_PHASE, gtk::PropagationPhase::Capture);
    }

    #[test]
    fn focus_moving_to_another_app_cancels() {
        assert!(should_cancel_on_focus_loss(false, false, true));
    }

    #[test]
    fn focus_loss_before_first_focus_or_while_closing_does_not_cancel() {
        assert!(!should_cancel_on_focus_loss(false, false, false));
        assert!(!should_cancel_on_focus_loss(false, true, true));
        assert!(!should_cancel_on_focus_loss(true, false, true));
    }
}
