mod app;
mod config;
mod controller;
mod geometry;
mod image;
mod keys;
mod output;
mod selection;
mod shortcuts;

fn main() -> gtk::glib::ExitCode {
    app::run()
}
