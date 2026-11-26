//! The capture panel at the bottom of the screen, laid out like GNOME's
//! screenshot UI (recreated by eye; nothing is copied from GNOME Shell).

use crate::controller::Mode;
use crate::keys::Source;
use gtk::prelude::*;
use std::rc::Rc;

pub struct Panel {
    root: gtk::Box,
    selection: gtk::ToggleButton,
    screen: gtk::ToggleButton,
    photo: gtk::ToggleButton,
    video: gtk::ToggleButton,
    capture: gtk::Button,
    pointer: gtk::ToggleButton,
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
    pub fn new(
        on_source: Rc<dyn Fn(Source)>,
        on_capture: Rc<dyn Fn()>,
        on_close: Rc<dyn Fn()>,
        on_mode: Rc<dyn Fn(Mode)>,
        on_pointer: Rc<dyn Fn(bool)>,
    ) -> Panel {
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
        pointer.set_halign(gtk::Align::End);
        pointer.connect_toggled(move |b| on_pointer(b.is_active()));

        let bottom = gtk::CenterBox::new();
        bottom.set_start_widget(Some(&mode));
        bottom.set_center_widget(Some(&capture));
        // The right side keeps the capture button centred; the pointer toggle
        // lives there in record mode.
        let end = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        end.set_size_request(mode.preferred_size().1.width(), -1);
        end.set_halign(gtk::Align::End);
        end.append(&pointer);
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
        self.pointer.set_visible(record);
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
}
