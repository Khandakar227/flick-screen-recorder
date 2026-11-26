//! Turning a grab and a capture target into a clipboard image and a saved file.

use crate::geometry::{to_image_px, Layout, PxRect, Rect};
use crate::image::{crop, encode_png_fast, RgbaImage};
use crate::output::{save_screenshot, screenshot_stem};
use crate::ui::CaptureTarget;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::path::PathBuf;

/// The image pixels covered by `t`, for a grab of the whole layout (`bounds`).
pub fn target_px(
    t: &CaptureTarget,
    layout: &Layout,
    bounds: &Rect,
    scale: f64,
    image_w: u32,
    image_h: u32,
) -> PxRect {
    let global = match t {
        CaptureTarget::Region { monitor, rect } => layout.local_to_global(*monitor, rect),
        CaptureTarget::Screen { monitor } => layout.monitors[*monitor].logical,
    };
    to_image_px(&global, bounds, scale, image_w, image_h)
}

pub fn to_texture(img: &RgbaImage) -> gdk::Texture {
    gdk::MemoryTexture::new(
        img.width as i32,
        img.height as i32,
        gdk::MemoryFormat::R8g8b8a8,
        &glib::Bytes::from(&img.data[..]),
        img.width as usize * 4,
    )
    .upcast()
}

/// Crops the frozen frame, puts the crop on the clipboard right away (the
/// overlay must still have focus), then saves it in the background. `dir` is
/// `None` when GNOME's lockdown setting disables saving. `done` always runs
/// later, on the main loop, never inside this call.
pub fn store(
    frame: &RgbaImage,
    px: PxRect,
    dir: Option<PathBuf>,
    done: impl FnOnce(Result<Option<PathBuf>, String>) + 'static,
) {
    let cropped = crop(frame, px);
    if let Ok(img) = &cropped {
        if let Some(display) = gdk::Display::default() {
            display.clipboard().set_texture(&to_texture(img));
        }
        crate::timing::mark("clipboard-set");
    }
    let stem = glib::DateTime::now_local()
        .map(|t| screenshot_stem(&t))
        .unwrap_or_else(|_| "Screenshot".into());
    glib::MainContext::default().spawn_local(async move {
        let img = match cropped {
            Ok(img) => img,
            Err(e) => return done(Err(e.to_string())),
        };
        let Some(dir) = dir else {
            return done(Ok(None));
        };
        let result = gio::spawn_blocking(move || {
            let bytes = encode_png_fast(&img).map_err(|e| e.to_string())?;
            save_screenshot(&dir, &stem, &bytes)
                .map_err(|e| format!("Couldn't save the screenshot: {e}"))
        })
        .await
        .unwrap_or_else(|_| Err("Saving the screenshot failed unexpectedly.".into()));
        if let Ok(path) = &result {
            gtk::RecentManager::default().add_item(&gio::File::for_path(path).uri());
        }
        done(result.map(Some));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{PxRect, Rect};
    use crate::ui::CaptureTarget;

    #[test]
    fn region_on_second_monitor_maps_to_image() {
        let l = crate::geometry::fixtures::two_side_by_side();
        let px = target_px(
            &CaptureTarget::Region {
                monitor: 1,
                rect: Rect::new(100., 100., 200., 100.),
            },
            &l,
            &l.bounds(),
            1.0,
            3200,
            1080,
        );
        assert_eq!(
            px,
            PxRect {
                x: 2020,
                y: 100,
                w: 200,
                h: 100
            }
        );
    }

    #[test]
    fn screen_target_is_whole_monitor() {
        let l = crate::geometry::fixtures::two_side_by_side();
        assert_eq!(
            target_px(
                &CaptureTarget::Screen { monitor: 1 },
                &l,
                &l.bounds(),
                1.0,
                3200,
                1080
            ),
            PxRect {
                x: 1920,
                y: 0,
                w: 1280,
                h: 1024
            }
        );
    }
}
