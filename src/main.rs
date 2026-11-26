mod app;
mod geometry;
mod image;
mod output;
mod selection;

fn main() -> gtk::glib::ExitCode {
    app::run()
}
