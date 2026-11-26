//! The capture panel at the bottom of the screen, laid out like GNOME's
//! screenshot UI (recreated by eye; nothing is copied from GNOME Shell).

use crate::controller::Mode;
use crate::keys::Source;
use crate::record::audio::{list_inputs, MicChoice};
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

/// What the panel's controls do.
pub struct PanelActions {
    pub source: Rc<dyn Fn(Source)>,
    pub capture: Rc<dyn Fn()>,
    pub close: Rc<dyn Fn()>,
    pub mode: Rc<dyn Fn(Mode)>,
    pub pointer: Rc<dyn Fn(bool)>,
    pub desktop_audio: Rc<dyn Fn(bool)>,
    pub mic: Rc<dyn Fn(bool)>,
    /// Picking a mic in the ▾ menu (this also turns the mic on).
    pub mic_device: Rc<dyn Fn(MicChoice)>,
}

pub struct Panel {
    root: gtk::Box,
    selection: gtk::ToggleButton,
    screen: gtk::ToggleButton,
    photo: gtk::ToggleButton,
    video: gtk::ToggleButton,
    capture: gtk::Button,
    pointer: gtk::ToggleButton,
    /// Record-mode extras: desktop sound, mic and its menu, Show Pointer.
    record_extras: gtk::Box,
    desktop_audio: gtk::ToggleButton,
    mic: gtk::ToggleButton,
    mic_menu: gtk::MenuButton,
    mic_device: Rc<RefCell<MicChoice>>,
}

fn source_button(icon: &str, label: &str) -> gtk::ToggleButton {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let image = gtk::Image::from_icon_name(icon);
    image.set_pixel_size(24);
    content.append(&image);
    content.append(&gtk::Label::new(Some(label)));
    let button = gtk::ToggleButton::builder().child(&content).build();
    button.add_css_class("flick-source");
    button
}

impl Panel {
    pub fn new(actions: PanelActions) -> Panel {
        let PanelActions {
            source: on_source,
            capture: on_capture,
            close: on_close,
            mode: on_mode,
            pointer: on_pointer,
            desktop_audio: on_desktop_audio,
            mic: on_mic,
            mic_device: on_mic_device,
        } = actions;
        let selection = source_button("selection-mode-symbolic", "Selection");
        let screen = source_button("video-display-symbolic", "Screen");
        let window = source_button("focus-windows-symbolic", "Window");
        screen.set_group(Some(&selection));
        window.set_group(Some(&selection));
        window.set_sensitive(false);
        window.set_tooltip_text(Some("Window screenshots need Flick's GNOME add-on"));
        selection.set_active(true);
        for (button, source) in [(&selection, Source::Selection), (&screen, Source::Screen)] {
            let f = on_source.clone();
            button.connect_toggled(move |b| {
                if b.is_active() {
                    f(source);
                }
            });
        }

        let sources = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        sources.append(&selection);
        sources.append(&screen);
        sources.append(&window);

        let close = gtk::Button::from_icon_name("window-close-symbolic");
        close.add_css_class("flick-close");
        close.set_valign(gtk::Align::Start);
        close.set_tooltip_text(Some("Close"));
        close.connect_clicked(move |_| on_close());

        let top = gtk::CenterBox::new();
        top.set_center_widget(Some(&sources));
        top.set_end_widget(Some(&close));

        let photo = gtk::ToggleButton::builder()
            .icon_name("camera-photo-symbolic")
            .active(true)
            .build();
        photo.set_tooltip_text(Some("Take Screenshot"));
        photo.set_can_focus(false);
        let video = gtk::ToggleButton::builder()
            .icon_name("camera-video-symbolic")
            .build();
        video.set_group(Some(&photo));
        video.set_tooltip_text(Some("Record Screen"));
        video.set_can_focus(false);
        for (button, m) in [(&photo, Mode::Screenshot), (&video, Mode::Record)] {
            let f = on_mode.clone();
            button.connect_toggled(move |b| {
                if b.is_active() {
                    f(m);
                }
            });
        }
        let mode = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        mode.add_css_class("flick-mode");
        mode.set_valign(gtk::Align::Center);
        mode.append(&photo);
        mode.append(&video);

        let ring = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        ring.add_css_class("flick-capture-inner");
        let capture = gtk::Button::builder().child(&ring).build();
        capture.add_css_class("flick-capture");
        capture.set_tooltip_text(Some("Capture"));
        capture.connect_clicked(move |_| on_capture());

        let pointer = gtk::ToggleButton::builder()
            .icon_name("input-mouse-symbolic")
            .build();
        pointer.add_css_class("flick-pointer");
        pointer.set_tooltip_text(Some("Show Pointer"));
        pointer.set_can_focus(false);
        pointer.set_valign(gtk::Align::Center);
        pointer.connect_toggled(move |b| on_pointer(b.is_active()));

        let desktop_audio = gtk::ToggleButton::builder()
            .icon_name("audio-volume-high-symbolic")
            .build();
        desktop_audio.add_css_class("flick-pointer");
        desktop_audio.set_tooltip_text(Some("Record Desktop Sound"));
        desktop_audio.set_can_focus(false);
        desktop_audio.set_valign(gtk::Align::Center);
        desktop_audio.connect_toggled(move |b| on_desktop_audio(b.is_active()));

        let mic = gtk::ToggleButton::builder()
            .icon_name("audio-input-microphone-symbolic")
            .build();
        mic.add_css_class("flick-pointer");
        mic.set_tooltip_text(Some("Record Microphone"));
        mic.set_can_focus(false);
        mic.connect_toggled(move |b| on_mic(b.is_active()));
        let mic_device = Rc::new(RefCell::new(MicChoice::Default));
        let mic_menu = mic_menu_button(mic_device.clone(), on_mic_device);
        let mic_group = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        mic_group.add_css_class("flick-mic");
        mic_group.set_valign(gtk::Align::Center);
        mic_group.append(&mic);
        mic_group.append(&mic_menu);

        let record_extras = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        record_extras.set_valign(gtk::Align::Center);
        record_extras.append(&desktop_audio);
        record_extras.append(&mic_group);
        record_extras.append(&pointer);

        let bottom = gtk::CenterBox::new();
        bottom.set_start_widget(Some(&mode));
        bottom.set_center_widget(Some(&capture));
        // The right side keeps the capture button centred; the sound and
        // pointer toggles live there in record mode.
        let end = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        end.set_size_request(mode.preferred_size().1.width(), -1);
        end.set_halign(gtk::Align::End);
        end.append(&record_extras);
        bottom.set_end_widget(Some(&end));

        let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
        root.add_css_class("flick-panel");
        root.set_halign(gtk::Align::Center);
        root.set_valign(gtk::Align::End);
        root.set_margin_bottom(24);
        root.append(&top);
        root.append(&bottom);

        let panel = Panel {
            root,
            selection,
            screen,
            photo,
            video,
            capture,
            pointer,
            record_extras,
            desktop_audio,
            mic,
            mic_menu,
            mic_device,
        };
        panel.set_mode(Mode::Screenshot);
        panel
    }

    pub fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    pub fn set_source(&self, source: Source) {
        match source {
            Source::Selection => self.selection.set_active(true),
            Source::Screen => self.screen.set_active(true),
            Source::Window => {}
        }
    }

    pub fn set_mode(&self, mode: Mode) {
        let record = mode == Mode::Record;
        self.photo.set_active(!record);
        self.video.set_active(record);
        self.record_extras.set_visible(record);
        if record {
            self.capture.add_css_class("record");
            self.capture.set_tooltip_text(Some("Start Recording"));
        } else {
            self.capture.remove_css_class("record");
            self.capture.set_tooltip_text(Some("Capture"));
        }
    }

    pub fn set_pointer(&self, on: bool) {
        self.pointer.set_active(on);
    }

    /// Shows the current sound choice: desktop sound, mic on, which mic.
    pub fn set_audio(&self, desktop: bool, mic: bool, device: &MicChoice) {
        self.desktop_audio.set_active(desktop);
        self.mic.set_active(mic);
        *self.mic_device.borrow_mut() = device.clone();
    }

    /// The mic menu is open (Esc should close it, not the overlay).
    pub fn menu_open(&self) -> bool {
        self.mic_menu.is_active()
    }

    /// What the panel shows: mode, Show Pointer, desktop sound, mic.
    #[cfg(test)]
    pub fn shown(&self) -> (Mode, bool, bool, bool) {
        let mode = if self.video.is_active() {
            Mode::Record
        } else {
            Mode::Screenshot
        };
        (
            mode,
            self.pointer.is_active(),
            self.desktop_audio.is_active(),
            self.mic.is_active(),
        )
    }
}

/// The ▾ next to the mic: "Default microphone" and each connected mic,
/// listed fresh each time the menu opens.
fn mic_menu_button(
    current: Rc<RefCell<MicChoice>>,
    on_pick: Rc<dyn Fn(MicChoice)>,
) -> gtk::MenuButton {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let popover = gtk::Popover::new();
    popover.set_child(Some(&list));
    let menu = gtk::MenuButton::builder()
        .icon_name("pan-down-symbolic")
        .popover(&popover)
        .build();
    menu.add_css_class("flick-mic-menu");
    menu.set_tooltip_text(Some("Choose Microphone"));
    menu.set_can_focus(false);
    let weak_popover = popover.downgrade();
    popover.connect_show(move |_| {
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }
        let mut entries = vec![("Default microphone".to_string(), MicChoice::Default)];
        entries.extend(
            list_inputs()
                .into_iter()
                .map(|i| (i.label, MicChoice::Device(i.node_name))),
        );
        let mut group: Option<gtk::CheckButton> = None;
        for (label, choice) in entries {
            let button = gtk::CheckButton::with_label(&label);
            match &group {
                Some(g) => button.set_group(Some(g)),
                None => group = Some(button.clone()),
            }
            button.set_active(*current.borrow() == choice);
            let (pick, popover) = (on_pick.clone(), weak_popover.clone());
            button.connect_toggled(move |b| {
                if b.is_active() {
                    pick(choice.clone());
                    if let Some(p) = popover.upgrade() {
                        p.popdown();
                    }
                }
            });
            list.append(&button);
        }
    });
    menu
}
