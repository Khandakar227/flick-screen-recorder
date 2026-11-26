mod app;
mod capture;
mod config;
mod controller;
mod geometry;
mod image;
mod keys;
mod mem;
mod notify;
mod output;
mod portal;
mod record;
mod selection;
mod shortcuts;
mod sound;
mod timing;
mod ui;

fn main() -> gtk::glib::ExitCode {
    // The requesting process's start time, forwarded to the running instance
    // for latency marks (see `timing`).
    if std::env::var_os("FLICK_T0").is_none() {
        std::env::set_var("FLICK_T0", gtk::glib::monotonic_time().to_string());
    }
    app::run()
}
