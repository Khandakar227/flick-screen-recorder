mod app;
mod config;
mod controller;
mod geometry;
mod image;
mod keys;
mod notify;
mod output;
mod portal;
mod selection;
mod shortcuts;

fn main() -> gtk::glib::ExitCode {
    app::run()
}
