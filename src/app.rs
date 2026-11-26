use adw::prelude::*;
use gtk::{gdk, gio, glib};

pub const APP_ID: &str = "io.github.flick.Flick";

pub fn run() -> glib::ExitCode {
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();

    add_flag(&app, "screenshot", "Open the screenshot overlay");
    add_flag(&app, "restore-shortcuts", "Give the Print key back to GNOME");
    add_flag(&app, "background", "Start Flick in the background");
    add_flag(&app, "quit", "Quit the running Flick");

    app.connect_startup(on_startup);
    app.connect_command_line(handle_command_line);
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

fn on_startup(app: &adw::Application) {
    // Keep running with no windows; `--quit` ends the process.
    std::mem::forget(app.hold());

    crate::notify::register_actions(app);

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

fn handle_command_line(app: &adw::Application, cmd: &gio::ApplicationCommandLine) -> i32 {
    let opts = cmd.options_dict();
    if opts.contains("quit") {
        app.quit();
    } else if opts.contains("background") {
        // Nothing to do: the primary instance is now running.
    } else if opts.contains("restore-shortcuts") {
        eprintln!("flick: restore requested");
    } else {
        // `--screenshot`, or no option at all.
        eprintln!("flick: screenshot requested");
    }
    0
}
