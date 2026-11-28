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
    /// glibc: change an allocator setting.
    fn mallopt(param: std::ffi::c_int, value: std::ffi::c_int) -> std::ffi::c_int;
}

/// glibc's `M_MMAP_THRESHOLD`: blocks this size or larger get their own mapping.
const M_MMAP_THRESHOLD: std::ffi::c_int = -3;

/// Sets up the allocator so large blocks (screen frames, textures) go
/// straight back to the system when freed. Call once, first thing.
///
/// glibc gives blocks of 128 KiB and up their own mapping, but raises that
/// limit to the size of each big block it frees, up to 32 MiB. After the
/// first screenshot, 8 MB frames land in the shared heap instead, where
/// freeing them rarely shrinks the process. Setting the limit fixes it at
/// 1 MiB and turns off the raising.
pub fn keep_big_blocks_out_of_the_heap() {
    // SAFETY: mallopt takes plain integers and is safe to call at any time.
    unsafe {
        mallopt(M_MMAP_THRESHOLD, 1 << 20);
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// glibc marks a block it mapped straight from the kernel with bit 1 of
    /// the size word just before the block.
    fn is_own_mapping(p: *const u8) -> bool {
        // SAFETY: glibc keeps a size word in front of every block it hands out.
        unsafe { (*(p as *const usize).sub(1) & 2) != 0 }
    }

    #[test]
    fn big_frames_keep_their_own_mapping_after_one_is_freed() {
        // By default glibc raises its "own mapping" size limit each time it
        // frees a big block, so after the first screenshot an 8 MB frame
        // lands in the shared heap, where freeing it rarely gives the memory
        // back (measured: 160 MB after use instead of 112 MB).
        keep_big_blocks_out_of_the_heap();
        for i in 0..3 {
            let frame = vec![1u8; 8 << 20];
            assert!(
                is_own_mapping(frame.as_ptr()),
                "frame {i} landed in the heap"
            );
            drop(frame);
        }
    }
}
