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

/// The resident memory in `/proc/self/status` text, in MB.
fn rss_mb(status: &str) -> Option<u64> {
    let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024)
}

/// With `FLICK_TIMING=1`, prints `memory: <label> <MB resident>`.
pub fn memory(label: &str) {
    if std::env::var("FLICK_TIMING").as_deref() == Ok("1") {
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        if let Some(mb) = rss_mb(&status) {
            eprintln!("memory: {label} {mb}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_resident_memory() {
        let status = "Name:\tflick\nVmPeak:\t 900000 kB\nVmRSS:\t  207452 kB\nRssAnon:\t 1 kB\n";
        assert_eq!(rss_mb(status), Some(202));
        assert_eq!(rss_mb("Name:\tflick\n"), None);
    }
}
