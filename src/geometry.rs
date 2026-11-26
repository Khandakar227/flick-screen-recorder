//! Geometry in logical (compositor) pixels, and mapping to screenshot pixels.

/// Float noise allowance when snapping logical coordinates to whole pixels.
const EPS: f64 = 1e-6;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    /// The rectangle spanned by two corner points, in either order.
    pub fn from_points(a: Point, b: Point) -> Self {
        Self::new(
            a.x.min(b.x),
            a.y.min(b.y),
            (a.x - b.x).abs(),
            (a.y - b.y).abs(),
        )
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.x < self.x + self.w && p.y >= self.y && p.y < self.y + self.h
    }

    /// Moves the rectangle inside `bounds`; one larger than `bounds` shrinks to fit.
    pub fn clamp_within(&self, bounds: &Rect) -> Rect {
        let w = self.w.min(bounds.w);
        let h = self.h.min(bounds.h);
        let x = self.x.clamp(bounds.x, bounds.x + bounds.w - w);
        let y = self.y.clamp(bounds.y, bounds.y + bounds.h - h);
        Rect::new(x, y, w, h)
    }

    pub fn offset(&self, dx: f64, dy: f64) -> Rect {
        Rect::new(self.x + dx, self.y + dy, self.w, self.h)
    }

    fn center(&self) -> Point {
        Point::new(self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

/// A rectangle in whole image pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PxRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    pub connector: String,
    /// Position and size in the compositor's logical coordinates.
    pub logical: Rect,
    pub scale: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub monitors: Vec<Monitor>,
}

impl Layout {
    /// The union of all monitors' logical rectangles.
    pub fn bounds(&self) -> Rect {
        let mut it = self.monitors.iter().map(|m| m.logical);
        let Some(first) = it.next() else {
            return Rect::new(0., 0., 0., 0.);
        };
        let (mut x0, mut y0, mut x1, mut y1) =
            (first.x, first.y, first.x + first.w, first.y + first.h);
        for r in it {
            x0 = x0.min(r.x);
            y0 = y0.min(r.y);
            x1 = x1.max(r.x + r.w);
            y1 = y1.max(r.y + r.h);
        }
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }

    /// Converts a monitor-local logical rectangle into global logical coordinates.
    pub fn local_to_global(&self, idx: usize, r: &Rect) -> Rect {
        let m = &self.monitors[idx].logical;
        r.offset(m.x, m.y)
    }

    /// The nearest monitor whose centre lies strictly in `dir` from monitor `idx`.
    pub fn neighbor(&self, idx: usize, dir: Direction) -> Option<usize> {
        let c = self.monitors[idx].logical.center();
        self.monitors
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != idx)
            .map(|(j, m)| (j, m.logical.center()))
            .filter(|(_, o)| match dir {
                Direction::Left => o.x < c.x,
                Direction::Right => o.x > c.x,
                Direction::Up => o.y < c.y,
                Direction::Down => o.y > c.y,
            })
            .min_by(|(_, a), (_, b)| {
                let da = (a.x - c.x).powi(2) + (a.y - c.y).powi(2);
                let db = (b.x - c.x).powi(2) + (b.y - c.y).powi(2);
                da.total_cmp(&db)
            })
            .map(|(j, _)| j)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeometryError {
    EmptyLayout,
    AspectMismatch,
}

/// Image pixels per logical pixel for a screenshot covering `bounds`.
pub fn image_scale(bounds: &Rect, image_w: u32, image_h: u32) -> Result<f64, GeometryError> {
    if bounds.w <= 0.0 || bounds.h <= 0.0 {
        return Err(GeometryError::EmptyLayout);
    }
    let sx = f64::from(image_w) / bounds.w;
    let sy = f64::from(image_h) / bounds.h;
    if ((sx - sy) / sx).abs() > 0.01 {
        return Err(GeometryError::AspectMismatch);
    }
    Ok(sx)
}

/// Maps a global logical rectangle to image pixels, rounding outward so nothing
/// selected is cut off, clamped to the image and at least 1×1.
pub fn to_image_px(global: &Rect, bounds: &Rect, scale: f64, image_w: u32, image_h: u32) -> PxRect {
    let span = |start: f64, len: f64, origin: f64, max: u32| -> (u32, u32) {
        let max = f64::from(max);
        let a = ((start - origin) * scale + EPS)
            .floor()
            .clamp(0.0, (max - 1.0).max(0.0));
        let b = ((start + len - origin) * scale - EPS)
            .ceil()
            .clamp(0.0, max);
        let len = (b - a).max(1.0);
        (a as u32, len as u32)
    };
    let (x, w) = span(global.x, global.w, bounds.x, image_w);
    let (y, h) = span(global.y, global.h, bounds.y, image_h);
    PxRect { x, y, w, h }
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;

    pub(crate) fn one_1080p() -> Layout {
        Layout {
            monitors: vec![Monitor {
                connector: "eDP-1".into(),
                logical: Rect::new(0., 0., 1920., 1080.),
                scale: 1.0,
            }],
        }
    }

    pub(crate) fn two_side_by_side() -> Layout {
        Layout {
            monitors: vec![
                Monitor {
                    connector: "A".into(),
                    logical: Rect::new(0., 0., 1920., 1080.),
                    scale: 1.0,
                },
                Monitor {
                    connector: "B".into(),
                    logical: Rect::new(1920., 0., 1280., 1024.),
                    scale: 1.0,
                },
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    #[test]
    fn from_points_normalizes() {
        assert_eq!(
            Rect::from_points(Point::new(10., 20.), Point::new(4., 6.)),
            Rect::new(4., 6., 6., 14.)
        );
    }

    #[test]
    fn clamp_within_moves_inside() {
        let b = Rect::new(0., 0., 1920., 1080.);
        assert_eq!(
            Rect::new(1900., 1070., 100., 50.).clamp_within(&b),
            Rect::new(1820., 1030., 100., 50.)
        );
    }

    #[test]
    fn clamp_within_shrinks_oversized() {
        let b = Rect::new(0., 0., 1920., 1080.);
        assert_eq!(Rect::new(-10., -10., 3000., 2000.).clamp_within(&b), b);
    }

    #[test]
    fn image_scale_1x() {
        assert_eq!(image_scale(&one_1080p().bounds(), 1920, 1080).unwrap(), 1.0);
    }

    #[test]
    fn image_scale_2x() {
        assert_eq!(
            image_scale(&Rect::new(0., 0., 1280., 800.), 2560, 1600).unwrap(),
            2.0
        );
    }

    #[test]
    fn image_scale_fractional_125() {
        assert_eq!(
            image_scale(&Rect::new(0., 0., 1536., 864.), 1920, 1080).unwrap(),
            1.25
        );
    }

    #[test]
    fn image_scale_rejects_aspect_mismatch() {
        assert!(image_scale(&Rect::new(0., 0., 1920., 1080.), 1920, 1200).is_err());
    }

    #[test]
    fn to_image_px_second_monitor() {
        let l = two_side_by_side();
        let g = l.local_to_global(1, &Rect::new(100., 100., 200., 100.));
        assert_eq!(
            to_image_px(&g, &l.bounds(), 1.0, 3200, 1080),
            PxRect {
                x: 2020,
                y: 100,
                w: 200,
                h: 100
            }
        );
    }

    #[test]
    fn to_image_px_rounds_outward() {
        assert_eq!(
            to_image_px(
                &Rect::new(0.5, 0.5, 10.3, 10.3),
                &Rect::new(0., 0., 1536., 864.),
                1.25,
                1920,
                1080
            ),
            PxRect {
                x: 0,
                y: 0,
                w: 14,
                h: 14
            }
        );
    }

    #[test]
    fn negative_origin_monitor_left_of_primary() {
        let l = Layout {
            monitors: vec![
                Monitor {
                    connector: "L".into(),
                    logical: Rect::new(-1280., 0., 1280., 1024.),
                    scale: 1.0,
                },
                Monitor {
                    connector: "P".into(),
                    logical: Rect::new(0., 0., 1920., 1080.),
                    scale: 1.0,
                },
            ],
        };
        let g = l.local_to_global(1, &Rect::new(0., 0., 10., 10.));
        assert_eq!(
            to_image_px(&g, &l.bounds(), 1.0, 3200, 1080),
            PxRect {
                x: 1280,
                y: 0,
                w: 10,
                h: 10
            }
        );
    }

    #[test]
    fn neighbor_picks_monitor_in_direction() {
        let l = two_side_by_side();
        assert_eq!(l.neighbor(0, Direction::Right), Some(1));
        assert_eq!(l.neighbor(0, Direction::Left), None);
    }
}
