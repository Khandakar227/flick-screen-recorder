//! The one-time welcome window: offers to make Print and Shift+Ctrl+Alt+R open Flick.

use adw::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

/// Shows the window; `on_done(true)` if the user chose "Use Flick". Closing
/// the window counts as "Not Now".
pub fn show(app: &adw::Application, on_done: Rc<dyn Fn(bool)>) {
    let use_print = gtk::Button::with_label("Use Flick");
    use_print.add_css_class("suggested-action");
    use_print.add_css_class("pill");
    let not_now = gtk::Button::with_label("Not Now");
    not_now.add_css_class("pill");

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    buttons.set_halign(gtk::Align::Center);
    buttons.append(&not_now);
    buttons.append(&use_print);

    let page = adw::StatusPage::builder()
        .icon_name("camera-photo-symbolic")
        .title("Use Print and Shift+Ctrl+Alt+R for Flick?")
        .description(
            "Print opens Flick's screenshot tool and Shift+Ctrl+Alt+R records your screen, instead of \
             GNOME's. You can switch back any time with <tt>flick --restore-shortcuts</tt>.\n\nThe first time, \
             GNOME asks which screen Flick may capture.",
        )
        .child(&buttons)
        .build();

    let content = adw::ToolbarView::new();
    content.add_top_bar(&adw::HeaderBar::new());
    content.set_content(Some(&page));

    let window = adw::Window::builder()
        .application(app)
        .title("Welcome to Flick")
        .default_width(420)
        .content(&content)
        .build();

    let answered = Rc::new(Cell::new(false));
    for (button, choice) in [(&use_print, true), (&not_now, false)] {
        let (w, done, answered) = (window.clone(), on_done.clone(), answered.clone());
        button.connect_clicked(move |_| {
            if !answered.replace(true) {
                done(choice);
            }
            w.close();
        });
    }
    window.connect_close_request(move |_| {
        if !answered.replace(true) {
            on_done(false);
        }
        gtk::glib::Propagation::Proceed
    });
    window.present();
}
