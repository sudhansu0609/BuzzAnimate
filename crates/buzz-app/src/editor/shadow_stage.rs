//! **Shadows picked and moved on the stage** (V3 of
//! `docs/SHADOW_LAYER_V2_PLAN.md`).
//!
//! While the Shadow row is the selected row, every shadow the renderer drew is
//! outlined on the stage (the renderer records each one as it draws it — see
//! [`buzz_render::document::ShadowOutline`] — so what is outlined is what is
//! drawn). With the Selection tool a press inside an outline picks that
//! object's shadow and a drag moves it; with Free Transform the picked outline
//! has handles: corners scale, sides skew, outside a corner turns the fall.
//! Every change is a real [`Editor::set_object_shadow`] — the same edit the
//! Properties panel makes, coalesced by its "Shadow" label into one undo step
//! per drag — so what is seen while dragging is what is kept.
//!
//! All the arithmetic is in the **plane of the object's layer**, where the
//! shadow's offset, scale and skew are set (about the caster's feet), and the
//! pointer is carried into it through the inverse of the outline's
//! `plane_to_doc`. That is what keeps a shadow under the pointer on a parented
//! layer or one pushed back in depth.

use buzz_geom::{Point, Vec2};
use buzz_render::document::ShadowOutline;
use buzz_scene::{ObjectId, ObjectShadow};
use buzz_ui::ToolId;

use super::{Editor, SHADOWS_LOCKED};
use crate::tools::{Mods, TRANSFORM_GRAB_PX};

/// Said when the fall direction is turned while a light sets it.
pub const SHADOW_FOLLOWS_LIGHT: &str =
    "This shadow follows the light: turn off Follow light in Properties to turn it";

/// What a press took hold of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ShadowGrab {
    /// Nothing: a press that picked nothing, or on a locked row.
    Nothing,
    /// The shadow itself: a drag moves it.
    Move,
    /// A corner of the outline (0..4, left-top clockwise): scales.
    Corner(usize),
    /// A side of the outline: 0 top, 1 right, 2 bottom, 3 left. Top and bottom
    /// skew, left and right stretch across.
    Side(usize),
    /// Outside a corner: turns the fall direction about the feet.
    Rotate,
}

/// A press, its drags and its release on a shadow.
#[derive(Debug, Clone, Copy)]
pub(super) struct ShadowGesture {
    object: ObjectId,
    grab: ShadowGrab,
    /// Where the press was, in the outline's plane.
    start_plane: Point,
    /// The outline as it was when the press landed: every move is worked out
    /// from this and `start`, never from what the last move left behind.
    outline: ShadowOutline,
    start: ObjectShadow,
    /// An edit has been made (so the release closes an undo step).
    edited: bool,
    last: ObjectShadow,
}

/// The sides of the outline as pairs of corners: top, right, bottom, left.
const SIDES: [(usize, usize); 4] = [(0, 1), (1, 2), (3, 2), (0, 3)];

/// How far outside a corner the turning zone reaches, in grab radii.
const ROTATE_REACH: f64 = 2.5;

/// The handle at `grab`, in the outline's plane.
fn plane_handle(outline: &ShadowOutline, grab: ShadowGrab) -> Option<Point> {
    let q = outline.plane_corners();
    match grab {
        ShadowGrab::Corner(i) => q.get(i).copied(),
        ShadowGrab::Side(i) => {
            let (a, b) = *SIDES.get(i)?;
            Some(q[a].midpoint(q[b]))
        }
        _ => None,
    }
}

/// The nine places on an outline a handle is drawn at, in document space:
/// four corners, then four side middles (top, right, bottom, left).
pub fn shadow_handle_points(outline: &ShadowOutline) -> [Point; 8] {
    let q = outline.quad;
    let mid = |i: usize| q[SIDES[i].0].midpoint(q[SIDES[i].1]);
    [q[0], q[1], q[2], q[3], mid(0), mid(1), mid(2), mid(3)]
}

fn inside(quad: &[Point; 4], p: Point) -> bool {
    let mut sign = 0.0_f64;
    for i in 0..4 {
        let (a, b) = (quad[i], quad[(i + 1) % 4]);
        let cross = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        if cross.abs() < 1e-12 {
            continue;
        }
        if sign == 0.0 {
            sign = cross.signum();
        } else if cross.signum() != sign {
            return false;
        }
    }
    sign != 0.0
}

/// `start` with the handle at `grab` carried by `delta` (in the plane), so the
/// handle follows the pointer. The offset and skew stay as they were for a
/// corner, the offset and scale for a side: only what the handle means moves.
fn handled(start: &ObjectShadow, outline: &ShadowOutline, grab: ShadowGrab, delta: Vec2, shift: bool) -> ObjectShadow {
    let mut out = *start;
    let Some(handle) = plane_handle(outline, grab) else { return out };
    let feet = outline.plane_feet().to_vec2();
    // The thrown shadow is `feet * A * feet^-1 * base`, with `A` the shadow's
    // own offset/skew/scale. Undo `A` to find where this handle sits before it.
    let a = start.adjustment().affine();
    if !(a.determinant().abs() > 1e-12) {
        return out;
    }
    let c0 = a.inverse() * Point::new(handle.x - feet.x, handle.y - feet.y);
    let want = Point::new(handle.x + delta.x - feet.x, handle.y + delta.y - feet.y);
    let tan = start.skew.clamp(-80.0, 80.0).to_radians().tan();
    let (off, sx0, sy0) = (start.offset, start.scale_x, start.scale_y);
    const EPS: f64 = 1e-6;
    let clamp = |v: f64| v.clamp(0.01, 100.0);
    match grab {
        ShadowGrab::Corner(_) => {
            let sy = if c0.y.abs() > EPS { (want.y - off.y) / c0.y } else { sy0 };
            let sx = if c0.x.abs() > EPS { (want.x - off.x - tan * sy * c0.y) / c0.x } else { sx0 };
            let (sx, sy) = if shift {
                // Keeps the shape: both grow by the same factor.
                let k = ((sx / sx0) * (sy / sy0)).abs().sqrt();
                (sx0 * k, sy0 * k)
            } else {
                (sx, sy)
            };
            out.scale_x = clamp(sx);
            out.scale_y = clamp(sy);
        }
        ShadowGrab::Side(1 | 3) => {
            if c0.x.abs() > EPS {
                out.scale_x = clamp((want.x - off.x - tan * sy0 * c0.y) / c0.x);
            }
        }
        ShadowGrab::Side(_) => {
            if c0.y.abs() > EPS && sy0.abs() > 1e-9 {
                let tan_new = (want.x - off.x - sx0 * c0.x) / (sy0 * c0.y);
                out.skew = tan_new.atan().to_degrees().clamp(-80.0, 80.0);
            }
        }
        _ => {}
    }
    out
}

impl Editor {
    /// Is the stage doing shadow work: the Shadow row is the selected row, it
    /// draws, and a tool that picks or transforms is in hand.
    pub fn shadow_stage_active(&self) -> bool {
        self.shadow_selected
            && self.doc.scene().shadow_layer().draws()
            && matches!(self.tool(), ToolId::Selection | ToolId::FreeTransform)
    }

    /// The shadow picked on the stage, while the Shadow row is the selected
    /// row (leaving the row lets it go).
    pub fn picked_shadow(&self) -> Option<ObjectId> {
        self.picked_shadow.filter(|_| self.shadow_selected)
    }

    /// Take the shadows the renderer drew in the last stage frame
    /// ([`buzz_render::document::DrawCache::shadow_outlines`]). Called once per
    /// frame by the window; a frame with the Shadow row not selected keeps
    /// nothing and lets go of the pick.
    ///
    /// `frame` is the frame they were drawn for. Outlines of another frame (one
    /// encoded ahead) or of none (a background encode's stand-in renderer) are
    /// not taken: the last ones drawn for the frame on screen are kept, so the
    /// outline neither jumps nor blinks out while a frame is encoded elsewhere.
    pub fn set_shadow_outlines(&mut self, outlines: &[ShadowOutline], frame: Option<u32>) {
        if !self.shadow_selected {
            self.shadow_outlines.clear();
            self.shadow_outlines_frame = None;
            self.picked_shadow = None;
            return;
        }
        if frame == Some(self.current_frame) {
            self.shadow_outlines.clear();
            self.shadow_outlines.extend_from_slice(outlines);
            self.shadow_outlines_frame = frame;
        } else if self.shadow_outlines_frame != Some(self.current_frame) {
            self.shadow_outlines.clear();
            self.shadow_outlines_frame = None;
        }
    }

    /// The outline of the picked shadow, if it was drawn.
    pub fn picked_shadow_outline(&self) -> Option<&ShadowOutline> {
        let id = self.picked_shadow()?;
        self.shadow_outlines.iter().find(|o| o.object == id)
    }

    fn shadow_now(&self, object: ObjectId) -> ObjectShadow {
        self.doc.scene().shadow_state_at(self.current_frame).get(&object).copied().unwrap_or_default()
    }

    /// A press on the stage while [`Self::shadow_stage_active`]. Always
    /// consumed: no marquee of objects while the Shadow row is selected.
    pub(super) fn shadow_pointer_down(&mut self, screen: Point) {
        self.shadow_gesture = None;
        if self.doc.scene().shadow_layer().locked {
            self.status = Some(SHADOWS_LOCKED.into());
            return;
        }
        let doc = self.camera.screen_to_doc(screen);
        let grab_px = TRANSFORM_GRAB_PX;
        let to_screen = |p: Point| self.camera.doc_to_screen(p);
        let near = |a: Point, b: Point| (to_screen(a) - to_screen(b)).hypot();

        // Free Transform: a handle of the picked outline first.
        let mut hit: Option<(ObjectId, ShadowGrab)> = None;
        if self.tool() == ToolId::FreeTransform
            && let Some(o) = self.picked_shadow_outline()
        {
            let handles = shadow_handle_points(o);
            let at = |i: usize| doc_at_screen_distance(&handles, i, doc, &near, grab_px);
            if let Some(i) = (0..4).find(|&i| at(i)) {
                hit = Some((o.object, ShadowGrab::Corner(i)));
            } else if let Some(i) = (4..8).find(|&i| at(i)) {
                hit = Some((o.object, ShadowGrab::Side(i - 4)));
            } else if !inside(&o.quad, doc)
                && o.quad.iter().any(|c| {
                    let d = near(*c, doc);
                    d > grab_px && d <= grab_px * ROTATE_REACH
                })
            {
                hit = Some((o.object, ShadowGrab::Rotate));
            }
        }
        // Otherwise the shadow under the press: the picked one first, then the
        // last drawn (on top).
        if hit.is_none() {
            let picked = self.picked_shadow();
            let under = self
                .shadow_outlines
                .iter()
                .filter(|o| Some(o.object) == picked)
                .chain(self.shadow_outlines.iter().rev())
                .find(|o| inside(&o.quad, doc))
                .map(|o| o.object);
            hit = under.map(|id| (id, ShadowGrab::Move));
        }
        let Some((object, grab)) = hit else {
            self.picked_shadow = None;
            return;
        };
        self.picked_shadow = Some(object);
        let Some(outline) = self.shadow_outlines.iter().find(|o| o.object == object).copied() else {
            return;
        };
        let Some(start_plane) = outline.to_plane(doc) else {
            return;
        };
        let start = self.shadow_now(object);
        self.shadow_gesture = Some(ShadowGesture {
            object,
            grab,
            start_plane,
            outline,
            start,
            edited: false,
            last: start,
        });
    }

    /// A move with the button down on a shadow. `true` when a gesture is going
    /// (so the tool machine is not asked).
    pub(super) fn shadow_pointer_move(&mut self, screen: Point, mods: Mods) {
        let Some(mut g) = self.shadow_gesture else { return };
        if g.grab == ShadowGrab::Nothing {
            return;
        }
        let doc = self.camera.screen_to_doc(screen);
        let Some(now) = g.outline.to_plane(doc) else { return };
        let delta = now - g.start_plane;
        let next = match g.grab {
            ShadowGrab::Move => ObjectShadow { offset: g.start.offset + delta, ..g.start },
            ShadowGrab::Corner(_) | ShadowGrab::Side(_) => handled(&g.start, &g.outline, g.grab, delta, mods.shift),
            ShadowGrab::Rotate => {
                if g.outline.following_light {
                    self.status = Some(SHADOW_FOLLOWS_LIGHT.into());
                    return;
                }
                let feet = g.outline.plane_feet();
                let bearing = |p: Point| (p.y - feet.y).atan2(p.x - feet.x);
                let turned = (bearing(now) - bearing(g.start_plane)).to_degrees();
                ObjectShadow { angle: (g.start.angle + turned).rem_euclid(360.0), ..g.start }
            }
            ShadowGrab::Nothing => return,
        };
        if next == g.last {
            return;
        }
        if !g.edited {
            // A fresh undo step, apart from whatever edit came before.
            self.doc.end_gesture();
        }
        self.set_object_shadow(g.object, next);
        g.edited = true;
        g.last = next;
        self.shadow_gesture = Some(g);
    }

    /// The release. `true` when it ended a shadow gesture.
    pub(super) fn shadow_pointer_up(&mut self) {
        if let Some(g) = self.shadow_gesture.take()
            && g.edited
        {
            self.doc.end_gesture();
        }
    }

    /// An arrow key with a shadow picked: the offset moves by `x`, `y` plane
    /// units. `false` when nothing is picked (the arrows then do their usual).
    pub(super) fn shadow_nudge(&mut self, x: i32, y: i32) -> bool {
        if !self.shadow_stage_active() {
            return false;
        }
        let Some(object) = self.picked_shadow() else { return false };
        if self.doc.scene().shadow_layer().locked {
            self.status = Some(SHADOWS_LOCKED.into());
            return true;
        }
        let now = self.shadow_now(object);
        let offset = now.offset + Vec2::new(f64::from(x), f64::from(y));
        self.set_object_shadow(object, ObjectShadow { offset, ..now });
        true
    }

    /// Delete with a shadow picked: that shadow is switched off — not its key,
    /// not the object. `false` when nothing is picked.
    pub(super) fn shadow_delete_picked(&mut self) -> bool {
        if !self.shadow_stage_active() {
            return false;
        }
        let Some(object) = self.picked_shadow() else { return false };
        if self.doc.scene().shadow_layer().locked {
            self.status = Some(SHADOWS_LOCKED.into());
            return true;
        }
        let now = self.shadow_now(object);
        self.doc.end_gesture();
        self.set_object_shadow(object, ObjectShadow { on: false, ..now });
        self.doc.end_gesture();
        self.picked_shadow = None;
        true
    }
}

/// Is handle `i` within `reach` screen pixels of `doc`?
fn doc_at_screen_distance(
    handles: &[Point; 8],
    i: usize,
    doc: Point,
    near: &impl Fn(Point, Point) -> f64,
    reach: f64,
) -> bool {
    near(handles[i], doc) <= reach
}
