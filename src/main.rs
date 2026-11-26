mod app;
mod config;
mod geometry;
mod image;
mod output;
mod selection;
mod shortcuts;

fn main() -> gtk::glib::ExitCode {
    app::run()
}
