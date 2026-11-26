mod app;
mod geometry;
mod image;
mod selection;

fn main() -> gtk::glib::ExitCode {
    app::run()
}
