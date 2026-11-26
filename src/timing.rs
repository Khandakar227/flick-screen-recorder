//! Latency marks for checking Flick's speed targets. With `FLICK_TIMING=1` in
//! the running instance's environment, `mark` prints
//! `timing: <label> <ms since FLICK_T0>`; otherwise it does nothing.

use gtk::glib;
use std::cell::Cell;

thread_local! {
    static T0: Cell<i64> = Cell::new(glib::monotonic_time());
}

/// Sets the reference time, in µs of the monotonic clock (the requesting
/// process's start time, passed as `FLICK_T0`).
pub fn set_t0(t0_us: i64) {
    T0.with(|t| t.set(t0_us));
}

pub fn mark(label: &str) {
    if std::env::var("FLICK_TIMING").as_deref() == Ok("1") {
        let ms = (glib::monotonic_time() - T0.with(Cell::get)) / 1000;
        eprintln!("timing: {label} {ms}");
    }
}
