//! Handing memory back to the system once a screenshot is done.
//!
//! glibc keeps freed memory for reuse, and after a few large frees it stops
//! returning big buffers (like a 1080p frame) to the system at all. Flick
//! idles for long stretches, so it trims explicitly.

use gtk::glib;
use std::time::Duration;

extern "C" {
    /// glibc: release free heap memory back to the system.
    fn malloc_trim(pad: usize) -> std::ffi::c_int;
}

/// Trims the heap a moment from now, after GTK has destroyed the overlay's
/// windows and freed their textures.
pub fn release_soon() {
    glib::timeout_add_local_once(Duration::from_secs(1), || {
        // SAFETY: malloc_trim takes no pointers and is safe to call at any time.
        unsafe {
            malloc_trim(0);
        }
        crate::timing::memory("after-release");
    });
}
