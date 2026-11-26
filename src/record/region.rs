//! Which part of the screen-share stream to record. H.264 needs even
//! dimensions and Intel's encoder at least 32 px, so the crop is floored to
//! even, grown to 32 px if smaller, and kept inside the stream.

use crate::capture::target_px;
use crate::geometry::{image_scale, Layout};
use crate::ui::CaptureTarget;

/// A rectangle in stream pixels, with even position and size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Crop {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

fn even(v: u32) -> u32 {
    v & !1
}

/// Intel's H.264 encoder needs at least 32 px each way; smaller selections
/// grow to this, centred on what was selected.
pub const MIN_SIDE: u32 = 32;

/// One axis: floor to even, grow to `MIN_SIDE` around the centre if smaller,
/// and keep inside `0..max`.
fn fit_axis(pos: u32, len: u32, max: u32) -> (u32, u32) {
    let max = even(max).max(2);
    let min = MIN_SIDE.min(max);
    if even(len) < min {
        let start = (pos + len / 2).saturating_sub(min / 2);
        (even(start).min(max - min), min)
    } else {
        let len = even(len).min(max);
        (even(pos).min(max - len), len)
    }
}

/// Floors to even, keeps at least `MIN_SIDE`×`MIN_SIDE`, and fits inside a `sw`×`sh` stream.
fn fit(x: u32, y: u32, w: u32, h: u32, sw: u32, sh: u32) -> Crop {
    let (x, w) = fit_axis(x, w, sw);
    let (y, h) = fit_axis(y, h, sh);
    Crop { x, y, w, h }
}

/// The crop for `target` in a `stream_w`×`stream_h` stream of `layout`.
pub fn crop_for(target: &CaptureTarget, layout: &Layout, stream_w: u32, stream_h: u32) -> Crop {
    let bounds = layout.bounds();
    let scale = image_scale(&bounds, stream_w, stream_h).unwrap_or(1.0);
    let px = target_px(target, layout, &bounds, scale, stream_w, stream_h);
    fit(px.x, px.y, px.w, px.h, stream_w, stream_h)
}

/// The same part of the screen after the stream changed size.
pub fn rescale_crop(c: Crop, from: (u32, u32), to: (u32, u32)) -> Crop {
    let sx = f64::from(to.0) / f64::from(from.0.max(1));
    let sy = f64::from(to.1) / f64::from(from.1.max(1));
    let scale = |v: u32, s: f64| (f64::from(v) * s).floor() as u32;
    fit(
        scale(c.x, sx),
        scale(c.y, sy),
        scale(c.w, sx),
        scale(c.h, sy),
        to.0,
        to.1,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::fixtures::one_1080p;
    use crate::geometry::{Layout, Monitor, Rect};
    use crate::ui::CaptureTarget;

    fn region(x: f64, y: f64, w: f64, h: f64) -> CaptureTarget {
        CaptureTarget::Region {
            monitor: 0,
            rect: Rect::new(x, y, w, h),
        }
    }

    #[test]
    fn crop_full_screen_is_whole_stream() {
        assert_eq!(
            crop_for(
                &CaptureTarget::Screen { monitor: 0 },
                &one_1080p(),
                1920,
                1080
            ),
            Crop {
                x: 0,
                y: 0,
                w: 1920,
                h: 1080
            }
        );
    }

    #[test]
    fn crop_rounds_odd_region_down_to_even() {
        assert_eq!(
            crop_for(&region(101., 51., 301., 201.), &one_1080p(), 1920, 1080),
            Crop {
                x: 100,
                y: 50,
                w: 300,
                h: 200
            }
        );
    }

    #[test]
    fn crop_tiny_region_grows_to_32x32() {
        assert_eq!(
            crop_for(&region(10., 10., 0.5, 0.5), &one_1080p(), 1920, 1080),
            Crop {
                x: 0,
                y: 0,
                w: 32,
                h: 32
            }
        );
    }

    #[test]
    fn crop_small_region_grows_around_its_centre() {
        assert_eq!(
            crop_for(&region(500., 300., 10., 6.), &one_1080p(), 1920, 1080),
            Crop {
                x: 488,
                y: 286,
                w: 32,
                h: 32
            }
        );
    }

    #[test]
    fn crop_at_right_edge_is_clamped() {
        assert_eq!(
            crop_for(&region(1915., 1075., 5., 5.), &one_1080p(), 1920, 1080),
            Crop {
                x: 1888,
                y: 1048,
                w: 32,
                h: 32
            }
        );
    }

    #[test]
    fn crop_fractional_scale() {
        let layout = Layout {
            monitors: vec![Monitor {
                connector: "eDP-1".into(),
                logical: Rect::new(0., 0., 1536., 864.),
                scale: 1.25,
            }],
        };
        assert_eq!(
            crop_for(&region(0., 0., 100., 100.), &layout, 1920, 1080),
            Crop {
                x: 0,
                y: 0,
                w: 124,
                h: 124
            }
        );
    }

    #[test]
    fn rescale_crop_halves() {
        assert_eq!(
            rescale_crop(
                Crop {
                    x: 100,
                    y: 50,
                    w: 300,
                    h: 200
                },
                (1920, 1080),
                (960, 540)
            ),
            Crop {
                x: 50,
                y: 24,
                w: 150,
                h: 100
            }
        );
    }
}
