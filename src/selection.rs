//! The area selection: create, move, resize and nudge a rectangle on one monitor.
//! Coordinates are monitor-local logical pixels.

use crate::geometry::{Layout, Point, Rect};
use serde::{Deserialize, Serialize};

/// How close (logical px) the pointer must be to a corner to grab its handle.
pub const HANDLE_HIT_RADIUS: f64 = 16.0;
/// A create-drag shorter than this is a click and keeps the current selection.
pub const CLICK_THRESHOLD: f64 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragKind {
    Create,
    Move,
    Resize(Handle),
}

/// The last selection, remembered across restarts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedSelection {
    pub connector: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone, Copy)]
struct Drag {
    kind: DragKind,
    start: Point,
    rect_at_start: Rect,
}

#[derive(Debug, Clone)]
pub struct SelectionModel {
    bounds: Rect,
    rect: Rect,
    drag: Option<Drag>,
}

impl SelectionModel {
    /// `bounds` is the monitor; `initial` is clamped onto it. Without one, the
    /// selection is GNOME's default box spanning 3/8 to 5/8 of the monitor.
    pub fn new(bounds: Rect, initial: Option<Rect>) -> Self {
        let rect = match initial {
            Some(r) => r.clamp_within(&bounds),
            None => {
                let x0 = (bounds.w * 3.0 / 8.0).floor();
                let y0 = (bounds.h * 3.0 / 8.0).floor();
                let x1 = (bounds.w * 5.0 / 8.0).floor();
                let y1 = (bounds.h * 5.0 / 8.0).floor();
                Rect::new(bounds.x + x0, bounds.y + y0, x1 - x0, y1 - y0)
            }
        };
        Self {
            bounds,
            rect,
            drag: None,
        }
    }

    pub fn rect(&self) -> Rect {
        self.rect
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// What a drag starting at `p` would do: a nearby corner handle wins, then
    /// the inside of the selection moves it, and anywhere else draws a new one.
    pub fn hit_test(&self, p: Point) -> DragKind {
        let r = self.rect;
        let corners = [
            (Handle::TopLeft, Point::new(r.x, r.y)),
            (Handle::TopRight, Point::new(r.x + r.w, r.y)),
            (Handle::BottomLeft, Point::new(r.x, r.y + r.h)),
            (Handle::BottomRight, Point::new(r.x + r.w, r.y + r.h)),
        ];
        let nearest = corners
            .iter()
            .map(|(h, c)| (*h, distance(*c, p)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        match nearest {
            Some((h, d)) if d <= HANDLE_HIT_RADIUS => DragKind::Resize(h),
            _ if r.contains(p) => DragKind::Move,
            _ => DragKind::Create,
        }
    }

    pub fn begin_drag(&mut self, p: Point) {
        let kind = self.hit_test(p);
        self.start(kind, p);
    }

    /// Starts drawing a new selection even if `p` is inside the current one.
    pub fn begin_create(&mut self, p: Point) {
        self.start(DragKind::Create, p);
    }

    fn start(&mut self, kind: DragKind, p: Point) {
        self.drag = Some(Drag {
            kind,
            start: p,
            rect_at_start: self.rect,
        });
    }

    pub fn update_drag(&mut self, p: Point) {
        let Some(d) = self.drag else { return };
        let (dx, dy) = (p.x - d.start.x, p.y - d.start.y);
        self.rect = match d.kind {
            DragKind::Create if distance(d.start, p) < CLICK_THRESHOLD => d.rect_at_start,
            DragKind::Create => Rect::from_points(self.clamp_point(d.start), self.clamp_point(p)),
            DragKind::Move => d.rect_at_start.offset(dx, dy).clamp_within(&self.bounds),
            DragKind::Resize(h) => {
                let r = d.rect_at_start;
                let (corner, anchor) = match h {
                    Handle::TopLeft => (Point::new(r.x, r.y), Point::new(r.x + r.w, r.y + r.h)),
                    Handle::TopRight => (Point::new(r.x + r.w, r.y), Point::new(r.x, r.y + r.h)),
                    Handle::BottomLeft => (Point::new(r.x, r.y + r.h), Point::new(r.x + r.w, r.y)),
                    Handle::BottomRight => (Point::new(r.x + r.w, r.y + r.h), Point::new(r.x, r.y)),
                };
                let moved = self.clamp_point(Point::new(corner.x + dx, corner.y + dy));
                Rect::from_points(anchor, moved)
            }
        };
    }

    pub fn end_drag(&mut self, p: Point) {
        self.update_drag(p);
        self.drag = None;
    }

    pub fn nudge(&mut self, dx: f64, dy: f64) {
        self.rect = self.rect.offset(dx, dy).clamp_within(&self.bounds);
    }

    fn clamp_point(&self, p: Point) -> Point {
        let b = self.bounds;
        Point::new(p.x.clamp(b.x, b.x + b.w), p.y.clamp(b.y, b.y + b.h))
    }
}

/// The monitor and rectangle of a saved selection, if that monitor still exists.
pub fn restore(saved: &SavedSelection, layout: &Layout) -> Option<(usize, Rect)> {
    let idx = layout
        .monitors
        .iter()
        .position(|m| m.connector == saved.connector)?;
    Some((idx, Rect::new(saved.x, saved.y, saved.w, saved.h)))
}

fn distance(a: Point, b: Point) -> f64 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{Point, Rect};

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    fn model() -> SelectionModel {
        SelectionModel::new(Rect::new(0., 0., 1920., 1080.), None)
    }

    fn drag(m: &mut SelectionModel, a: Point, b: Point) {
        m.begin_drag(a);
        m.update_drag(b);
        m.end_drag(b);
    }

    #[test]
    fn default_is_gnome_middle_box() {
        assert_eq!(model().rect(), Rect::new(720., 405., 480., 270.));
    }

    #[test]
    fn drag_on_empty_space_creates() {
        let mut m = model();
        drag(&mut m, p(100., 100.), p(300., 250.));
        assert_eq!(m.rect(), Rect::new(100., 100., 200., 150.));
    }

    #[test]
    fn drag_backwards_normalizes() {
        let mut m = model();
        drag(&mut m, p(300., 250.), p(100., 100.));
        assert_eq!(m.rect(), Rect::new(100., 100., 200., 150.));
    }

    #[test]
    fn tiny_drag_keeps_selection() {
        let mut m = model();
        drag(&mut m, p(100., 100.), p(102., 101.));
        assert_eq!(m.rect(), Rect::new(720., 405., 480., 270.));
    }

    #[test]
    fn drag_inside_moves() {
        let mut m = model();
        drag(&mut m, p(800., 500.), p(900., 550.));
        assert_eq!(m.rect(), Rect::new(820., 455., 480., 270.));
    }

    #[test]
    fn move_is_clamped() {
        let mut m = model();
        drag(&mut m, p(800., 500.), p(3000., 3000.));
        assert_eq!(m.rect(), Rect::new(1440., 810., 480., 270.));
    }

    #[test]
    fn corner_handle_resizes() {
        let mut m = model();
        assert_eq!(m.hit_test(p(735., 405.)), DragKind::Resize(Handle::TopLeft));
        drag(&mut m, p(720., 405.), p(620., 305.));
        assert_eq!(m.rect(), Rect::new(620., 305., 580., 370.));
    }

    #[test]
    fn outside_handle_radius_inside_rect_is_move() {
        assert_eq!(model().hit_test(p(737., 422.)), DragKind::Move);
    }

    #[test]
    fn resize_past_opposite_corner_flips() {
        let mut m = model();
        drag(&mut m, p(720., 405.), p(1300., 700.));
        assert_eq!(m.rect(), Rect::new(1200., 675., 100., 25.));
    }

    #[test]
    fn create_is_clamped() {
        let mut m = model();
        drag(&mut m, p(1800., 1000.), p(2500., 1500.));
        assert_eq!(m.rect(), Rect::new(1800., 1000., 120., 80.));
    }

    #[test]
    fn begin_create_inside_rect_still_creates() {
        let mut m = model();
        m.begin_create(p(800., 500.));
        m.update_drag(p(850., 540.));
        m.end_drag(p(850., 540.));
        assert_eq!(m.rect(), Rect::new(800., 500., 50., 40.));
    }

    #[test]
    fn initial_outside_bounds_is_clamped() {
        let m = SelectionModel::new(
            Rect::new(0., 0., 1920., 1080.),
            Some(Rect::new(1800., 1000., 400., 300.)),
        );
        assert_eq!(m.rect(), Rect::new(1520., 780., 400., 300.));
    }

    #[test]
    fn nudge_moves_and_clamps() {
        let mut m = model();
        m.nudge(10., 0.);
        assert_eq!(m.rect().x, 730.);
        m.nudge(5000., 0.);
        assert_eq!(m.rect().x, 1440.);
    }

    #[test]
    fn restore_ignores_unknown_monitor() {
        let layout = crate::geometry::fixtures::one_1080p();
        let s = SavedSelection {
            connector: "HDMI-1".into(),
            x: 1.,
            y: 2.,
            w: 3.,
            h: 4.,
        };
        assert_eq!(restore(&s, &layout), None);
        let s2 = SavedSelection {
            connector: "eDP-1".into(),
            ..s
        };
        assert_eq!(restore(&s2, &layout), Some((0, Rect::new(1., 2., 3., 4.))));
    }
}
