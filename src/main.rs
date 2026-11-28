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

/// The GTK renderer Flick asks for, unless `GSK_RENDERER` is already set.
/// GTK's GL renderer loads Mesa for the first screenshot and keeps it (about
/// 60 MB, plus 30 MB of heap); Flick only draws a still frame and a panel.
fn renderer_to_set(current: Option<&std::ffi::OsStr>) -> Option<&'static str> {
    match current {
        Some(r) if !r.is_empty() => None,
        _ => Some("cairo"),
    }
}

fn main() -> gtk::glib::ExitCode {
    mem::keep_big_blocks_out_of_the_heap();
    // The requesting process's start time, forwarded to the running instance
    // for latency marks (see `timing`).
    if std::env::var_os("FLICK_T0").is_none() {
        std::env::set_var("FLICK_T0", gtk::glib::monotonic_time().to_string());
    }
    // Before GTK starts, while this is the only thread.
    if let Some(r) = renderer_to_set(std::env::var_os("GSK_RENDERER").as_deref()) {
        std::env::set_var("GSK_RENDERER", r);
    }
    app::run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn draws_in_software_unless_told_otherwise() {
        // GTK's GL renderer loads Mesa (about 60 MB) for the first screenshot
        // and keeps it; drawing in software needs none of it, and the panel
        // shows sooner. Someone who sets GSK_RENDERER keeps their choice.
        assert_eq!(renderer_to_set(None), Some("cairo"));
        assert_eq!(renderer_to_set(Some(OsStr::new(""))), Some("cairo"));
        assert_eq!(renderer_to_set(Some(OsStr::new("ngl"))), None);
        assert_eq!(renderer_to_set(Some(OsStr::new("vulkan"))), None);
    }
}
