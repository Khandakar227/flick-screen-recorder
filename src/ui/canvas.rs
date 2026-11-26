//! Draws the overlay for one monitor: the frozen frame, the dim, the selection
//! border, its corner handles and the size readout. It holds no
//! logic of its own; everything comes from the shared `OverlayState`.

use super::overlay::OverlayState;
use crate::geometry::{to_image_px, Rect};
use crate::keys::Source;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

const DIM: gdk::RGBA = gdk::RGBA::new(0.0, 0.0, 0.0, 0.5);
const WHITE: gdk::RGBA = gdk::RGBA::WHITE;
const OUTLINE: gdk::RGBA = gdk::RGBA::new(0.0, 0.0, 0.0, 0.4);
const READOUT_BG: gdk::RGBA = gdk::RGBA::new(0.0, 0.0, 0.0, 0.6);
const HANDLE_RADIUS: f32 = 8.0;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct SelectionCanvas {
        pub(crate) state: RefCell<Weak<RefCell<OverlayState>>>,
        pub(crate) monitor: Cell<usize>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SelectionCanvas {
        const NAME: &'static str = "FlickSelectionCanvas";
        type Type = super::SelectionCanvas;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for SelectionCanvas {}

    impl WidgetImpl for SelectionCanvas {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let Some(state) = self.state.borrow().upgrade() else {
                return;
            };
            let state = state.borrow();
            let widget = self.obj();
            draw(&widget, snapshot, &state, self.monitor.get());
        }
    }
}

glib::wrapper! {
    pub struct SelectionCanvas(ObjectSubclass<imp::SelectionCanvas>) @extends gtk::Widget;
}

impl SelectionCanvas {
    pub(crate) fn new(state: &Rc<RefCell<OverlayState>>, monitor: usize) -> Self {
        let obj: Self = glib::Object::new();
        obj.set_hexpand(true);
        obj.set_vexpand(true);
        obj.set_can_focus(true);
        obj.set_focusable(true);
        *obj.imp().state.borrow_mut() = Rc::downgrade(state);
        obj.imp().monitor.set(monitor);
        obj
    }

    pub fn monitor(&self) -> usize {
        self.imp().monitor.get()
    }
}

fn grect(r: &Rect) -> graphene::Rect {
    graphene::Rect::new(r.x as f32, r.y as f32, r.w as f32, r.h as f32)
}

fn draw(widget: &SelectionCanvas, snapshot: &gtk::Snapshot, state: &OverlayState, monitor: usize) {
    let full = Rect::new(
        0.0,
        0.0,
        f64::from(widget.width()),
        f64::from(widget.height()),
    );
    // The frozen frame covers the whole layout; place this monitor's part.
    let bounds = state.layout.bounds();
    let m = &state.layout.monitors[monitor].logical;
    let frame = Rect::new(bounds.x - m.x, bounds.y - m.y, bounds.w, bounds.h);
    snapshot.append_scaled_texture(
        &state.frozen.texture,
        gsk::ScalingFilter::Nearest,
        &grect(&frame),
    );
    match state.source {
        Source::Screen if state.screen_monitor == monitor => {
            snapshot.append_border(
                &gsk::RoundedRect::from_rect(grect(&full), 0.0),
                &[4.0; 4],
                &[WHITE; 4],
            );
        }
        Source::Selection if state.sel_monitor == monitor => {
            let r = state.model.rect();
            dim_around(snapshot, &full, &r);
            snapshot.append_border(
                &gsk::RoundedRect::from_rect(grect(&r), 0.0),
                &[1.0; 4],
                &[WHITE; 4],
            );
            for (cx, cy) in [
                (r.x, r.y),
                (r.x + r.w, r.y),
                (r.x, r.y + r.h),
                (r.x + r.w, r.y + r.h),
            ] {
                handle(snapshot, cx as f32, cy as f32);
            }
            let m = &state.layout.monitors[monitor];
            let local = Rect::new(0.0, 0.0, m.logical.w, m.logical.h);
            let (pw, ph) = (
                (m.logical.w * m.scale).ceil() as u32,
                (m.logical.h * m.scale).ceil() as u32,
            );
            let px = to_image_px(&r, &local, m.scale, pw, ph);
            readout(widget, snapshot, &full, &r, &format!("{} × {}", px.w, px.h));
        }
        _ => snapshot.append_color(&DIM, &grect(&full)),
    }
}

/// Dims everything on the monitor except `r`.
fn dim_around(snapshot: &gtk::Snapshot, full: &Rect, r: &Rect) {
    let bottom = r.y + r.h;
    let right = r.x + r.w;
    for part in [
        Rect::new(0.0, 0.0, full.w, r.y),
        Rect::new(0.0, bottom, full.w, full.h - bottom),
        Rect::new(0.0, r.y, r.x, r.h),
        Rect::new(right, r.y, full.w - right, r.h),
    ] {
        if part.w > 0.0 && part.h > 0.0 {
            snapshot.append_color(&DIM, &grect(&part));
        }
    }
}

fn handle(snapshot: &gtk::Snapshot, cx: f32, cy: f32) {
    let d = HANDLE_RADIUS * 2.0;
    let circle = gsk::RoundedRect::from_rect(
        graphene::Rect::new(cx - HANDLE_RADIUS, cy - HANDLE_RADIUS, d, d),
        HANDLE_RADIUS,
    );
    snapshot.push_rounded_clip(&circle);
    snapshot.append_color(&WHITE, circle.bounds());
    snapshot.pop();
    snapshot.append_border(&circle, &[1.0; 4], &[OUTLINE; 4]);
}

/// "W × H" in a dark rounded box 8 px below the selection's bottom-right
/// corner, or just inside it when there's no room below.
fn readout(widget: &SelectionCanvas, snapshot: &gtk::Snapshot, full: &Rect, r: &Rect, text: &str) {
    let layout = widget.create_pango_layout(Some(text));
    let (tw, th) = layout.pixel_size();
    let (pad_x, pad_y) = (8.0, 4.0);
    let bw = f64::from(tw) + pad_x * 2.0;
    let bh = f64::from(th) + pad_y * 2.0;
    let x = (r.x + r.w - bw).clamp(0.0, (full.w - bw).max(0.0));
    let below = r.y + r.h + 8.0;
    let y = if below + bh <= full.h {
        below
    } else {
        (r.y + r.h - bh - 8.0).max(0.0)
    };
    let bg = gsk::RoundedRect::from_rect(
        graphene::Rect::new(x as f32, y as f32, bw as f32, bh as f32),
        6.0,
    );
    snapshot.push_rounded_clip(&bg);
    snapshot.append_color(&READOUT_BG, bg.bounds());
    snapshot.pop();
    snapshot.save();
    snapshot.translate(&graphene::Point::new(
        (x + pad_x) as f32,
        (y + pad_y) as f32,
    ));
    snapshot.append_layout(&layout, &WHITE);
    snapshot.restore();
}
