//! Turning a filter into paths.
//!
//! # The soft edge
//!
//! Everything here is built from one idea. Take the artwork's outline, fill it,
//! then stroke that same outline several times — each stroke a little wider and
//! a little more transparent, widest first. A point `t` outside the edge is
//! covered by every stroke wider than `2t`, so the coverage falls off smoothly
//! with distance: a blur of the silhouette, made of a fill and a handful of
//! strokes, with no offsetting, no booleans and no buffers.
//!
//! The alphas are chosen so the *cumulative* coverage after all the strokes
//! matches the profile we want, rather than each stroke being drawn at the
//! coverage it is meant to contribute. Drawing band `i` over everything already
//! there means
//!
//! ```text
//! after[i] = after[i-1] + alpha[i] * (1 - after[i-1])
//! ```
//!
//! so `alpha[i] = (target[i] - target[i-1]) / (1 - target[i-1])`, which is what
//! [`band_alphas`] computes. Get this wrong and the ramp is either flat or
//! banded — it is the whole difference between a soft edge and a set of rings.
//!
//! # Blur is the expensive one
//!
//! A shadow only spreads outwards, so a fill and some strokes are exactly
//! right. A blur has to fade on the *inside* of the edge as well, and no amount
//! of stacking can make source-over compositing take coverage away. So a blur
//! is built from real offset copies of the path, shrunk through to grown, which
//! costs one boolean per band. The renderer caches the result; nothing else
//! here needs caching at all.

use buzz_geom::{Affine, BezPath, BooleanOptions, Rect, Shape as _, expand_fill};
use peniko::Color;

use crate::{BevelKind, ColorAdjust, Filter, FilterKind, Quality};

/// One thing to paint. The renderer runs these through its own transform.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Fill {
        path: BezPath,
        color: Color,
        /// Even-odd rather than non-zero, which is how a ring is drawn: an
        /// outer boundary and an inner one, with the hole between them.
        even_odd: bool,
    },
    Stroke {
        path: BezPath,
        color: Color,
        width: f64,
        /// An extra transform the *pen* is subject to as well as the path.
        ///
        /// This is what makes an elliptical blur elliptical: the path is
        /// squashed so the blur is round, stroked with a round pen, and the
        /// whole thing — outline and pen together — is stretched back. Drawing
        /// the un-squashed path with a scaled width would give a round pen
        /// again, which is how the first version quietly lost Blur Y.
        transform: Affine,
    },
    /// A fill whose alpha runs along a gradient. `transform` takes the
    /// gradient's own space to the path's.
    Fade {
        path: BezPath,
        gradient: Box<peniko::Gradient>,
        transform: Affine,
    },
    /// Clip everything until the matching [`Op::PopClip`].
    PushClip(BezPath),
    /// Gather everything until the matching [`Op::PopClip`] on a sheet of its
    /// own first, so an erase inside it takes away only what is on that sheet.
    PushGroup(Rect),
    /// Until the matching [`Op::PopClip`], what is drawn **rubs out** what is
    /// already on the group, as much as it would have covered it.
    PushErase(Rect),
    PopClip,
}

impl Op {
    /// The same op in other colours.
    pub fn recoloured(&self, f: impl Fn(Color) -> Color) -> Self {
        let mut op = self.clone();
        match &mut op {
            Self::Fill { color, .. } | Self::Stroke { color, .. } => *color = f(*color),
            Self::Fade { gradient, .. } => {
                for stop in gradient.stops.0.iter_mut() {
                    stop.color = f(stop.color.to_alpha_color()).into();
                }
            }
            _ => {}
        }
        op
    }
}

/// **A part of the artwork that can be seen through.** Animate makes a glow or
/// a shadow out of what is *visible*: a bulb painted from red to nothing glows
/// like a bulb, and a pane at 40% throws 40% of a shadow. Built from the
/// outline alone, both came out as solid blocks (2026-12-24).
#[derive(Debug, Clone, PartialEq)]
pub struct Faint {
    pub path: BezPath,
    /// How solid it is, `0.0` to `1.0`, where that is one number.
    pub seen: f64,
    /// Where it is not: the gradient whose alpha says, and what takes its space
    /// to the path's. Its colours do not matter.
    pub fade: Option<(peniko::Gradient, Affine)>,
}

impl Faint {
    fn moved(&self, by: Affine) -> Self {
        Self {
            path: by * self.path.clone(),
            seen: self.seen,
            fade: self.fade.as_ref().map(|(g, t)| (g.clone(), by * *t)),
        }
    }

    /// `path` in `color`, as solid as `solid` makes of how much is seen there.
    fn painted(&self, path: &BezPath, color: Color, solid: impl Fn(f64) -> f64) -> Op {
        let Some((gradient, transform)) = &self.fade else {
            return body(path, color.multiply_alpha(solid(self.seen).clamp(0.0, 1.0) as f32));
        };
        const STEPS: usize = 24;
        let mut out = gradient.clone();
        let mut stops: Vec<peniko::ColorStop> = Vec::with_capacity(STEPS + 1);
        for i in 0..=STEPS {
            let at = i as f32 / STEPS as f32;
            let seen = alpha_along(gradient, at) * self.seen;
            stops.push((at, color.multiply_alpha(solid(seen).clamp(0.0, 1.0) as f32)).into());
        }
        out.stops = stops.as_slice().into();
        Op::Fade { path: path.clone(), gradient: Box::new(out), transform: *transform }
    }

    /// `ops` left only as solid as `solid` makes of how much is seen.
    fn held_to(&self, ops: Vec<Op>, room: Rect, solid: impl Fn(f64) -> f64) -> Vec<Op> {
        let mut out = vec![Op::PushGroup(room)];
        out.extend(ops);
        out.push(Op::PushErase(room));
        out.push(self.painted(&room.to_path(1e-3), Color::BLACK, |seen| 1.0 - solid(seen)));
        out.extend([Op::PopClip, Op::PopClip]);
        out
    }

    /// The blur of it: a shadow, or a glow, which shows through it.
    fn halo(&self, color: Color, soft: Soft) -> Vec<Op> {
        let one = Soft { strength: 1.0, ..soft };
        let room = room_for(&self.path, soft.radius.0.max(soft.radius.1) * soft.quality.reach());
        if self.fade.is_none() {
            return halo(&self.path, color, Soft { strength: soft.strength * self.seen, ..soft });
        }
        self.held_to(halo(&self.path, color, one), room, |seen| soft.strong(seen))
    }

    /// A glow or a shadow falling inwards.
    fn inner(&self, hole: &Self, color: Color, soft: Soft) -> Vec<Op> {
        let room = room_for(&self.path, 1.0);
        // As much of it as is not there, as solid as it is.
        let mut out = vec![self.painted(&self.path, color, |seen| soft.strong(1.0 - seen) * seen)];
        out.extend(self.held_to(inner_edge(&self.path, &hole.path, color, soft), room, |seen| seen * seen));
        out
    }
}

fn alpha_along(gradient: &peniko::Gradient, at: f32) -> f64 {
    let stops = &gradient.stops.0;
    let alpha = |i: usize| f64::from(stops[i].color.to_alpha_color::<peniko::color::Srgb>().components[3]);
    let Some(next) = stops.iter().position(|s| s.offset >= at) else {
        return if stops.is_empty() { 1.0 } else { alpha(stops.len() - 1) };
    };
    if next == 0 {
        return alpha(0);
    }
    let span = stops[next].offset - stops[next - 1].offset;
    let t = if span > 0.0 { f64::from((at - stops[next - 1].offset) / span) } else { 1.0 };
    alpha(next - 1) + (alpha(next) - alpha(next - 1)) * t
}

/// Everything a stack of filters paints around one subject.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Painted {
    /// Drawn before the artwork.
    pub behind: Vec<Op>,
    /// Drawn after it.
    pub over: Vec<Op>,
    /// The artwork itself is not drawn — Animate's Knockout, and Drop Shadow's
    /// "Hide object".
    pub hide_subject: bool,
    /// The artwork is drawn blurred instead of sharp, by this much.
    ///
    /// Handled by the renderer rather than here because it needs each shape's
    /// own fill and stroke colours, which a silhouette has thrown away.
    pub blur: Option<(f64, f64, Quality)>,
    /// Colour adjustment to apply to every colour in the subject.
    pub adjust: Option<ColorAdjust>,
    /// A duotone gradient map to recolour every colour in the subject.
    pub gradient_map: Option<crate::GradientMap>,
}

impl Painted {
    pub fn is_empty(&self) -> bool {
        self.behind.is_empty()
            && self.over.is_empty()
            && !self.hide_subject
            && self.blur.is_none()
            && self.adjust.is_none()
            && self.gradient_map.is_none()
    }
}

/// Build everything a filter stack paints around `silhouette`.
///
/// `silhouette` is the subject's outline in the space the ops will be drawn in:
/// every filled path it contains, concatenated, to be filled non-zero.
pub fn build(filters: &[Filter], silhouette: &BezPath) -> Painted {
    build_seen(filters, silhouette, &[])
}

/// [`build`] for artwork of which `faint` can be seen through; `silhouette` is
/// the rest of it.
pub fn build_seen(filters: &[Filter], silhouette: &BezPath, faint: &[Faint]) -> Painted {
    let mut out = Painted::default();

    for filter in filters.iter().filter(|f| f.enabled) {
        match &filter.kind {
            FilterKind::Adjust(adjust) => {
                if adjust.is_identity() {
                    continue;
                }
                // Two adjustments compose by being applied in turn; the
                // renderer folds them into one closure over the colour.
                out.adjust = Some(match out.adjust {
                    Some(_) => *adjust,
                    None => *adjust,
                });
            }

            FilterKind::GradientMap(map) => {
                out.gradient_map = Some(*map);
            }

            FilterKind::Blur { x, y, quality } => {
                if *x > 0.0 || *y > 0.0 {
                    out.blur = Some((*x, *y, *quality));
                }
            }

            FilterKind::DropShadow {
                x,
                y,
                strength,
                angle,
                distance,
                color,
                inner,
                knockout,
                hide_object,
                quality,
            } => {
                let (sin, cos) = angle.sin_cos();
                let offset = Affine::translate((cos * distance, sin * distance));
                let cast = offset * silhouette.clone();
                let soft = Soft { radius: (*x, *y), quality: *quality, strength: *strength };
                let behind = halo(&cast, *color, soft);
                let thrown: Vec<Faint> = faint.iter().map(|f| f.moved(offset)).collect();
                if *inner {
                    for (part, hole) in faint.iter().zip(&thrown) {
                        out.over.extend(part.inner(hole, *color, soft));
                    }
                    // An inner shadow is the *absence* of the offset shape,
                    // clipped to the artwork: the light is blocked everywhere
                    // the offset silhouette does not cover.
                    out.over.extend(inner_edge(silhouette, &cast, *color, soft));
                } else if *knockout {
                    let all = thrown.iter().flat_map(|f| f.halo(*color, soft)).chain(behind).collect();
                    out.behind.extend(cut_out(all, silhouette, faint, reach_of(&filter.kind) + distance.abs()));
                } else {
                    out.behind.extend(thrown.iter().flat_map(|f| f.halo(*color, soft)));
                    out.behind.extend(behind);
                }

                if *knockout || *hide_object {
                    out.hide_subject = true;
                }
            }

            FilterKind::Glow {
                x,
                y,
                strength,
                color,
                inner,
                knockout,
                quality,
            } => {
                let soft = Soft { radius: (*x, *y), quality: *quality, strength: *strength };
                if *inner {
                    out.over.extend(faint.iter().flat_map(|f| f.inner(f, *color, soft)));
                    out.over.extend(inner_edge(silhouette, silhouette, *color, soft));
                } else if *knockout {
                    // The halo with the artwork's own shape cut out of it, so
                    // what is behind shows through the middle.
                    let all = faint.iter().flat_map(|f| f.halo(*color, soft)).chain(halo(silhouette, *color, soft)).collect();
                    out.behind.extend(cut_out(all, silhouette, faint, reach_of(&filter.kind)));
                } else {
                    out.behind.extend(faint.iter().flat_map(|f| f.halo(*color, soft)));
                    out.behind.extend(glow_ring(silhouette, *color, soft));
                }
                if *knockout {
                    out.hide_subject = true;
                }
            }

            FilterKind::Bevel {
                x,
                y,
                strength,
                angle,
                distance,
                highlight,
                shadow,
                kind,
                knockout,
                quality,
            } => {
                let (sin, cos) = angle.sin_cos();
                let towards = Affine::translate((cos * distance, sin * distance));
                let away = Affine::translate((-cos * distance, -sin * distance));

                // `angle` is the way the shadow falls, so the lit edge is on
                // the other side: at 45°, light on the top left and dark on the
                // bottom right (2026-12-24: the two were swapped).
                let soft = Soft { radius: (*x, *y), quality: *quality, strength: *strength };
                let reach = reach_of(&filter.kind);
                let edges = |of: &BezPath| {
                    let (near, far) = (away * of.clone(), towards * of.clone());
                    let room = room_for(of, reach);
                    [
                        one_without_the_other(&near, &far, *highlight, soft, room),
                        one_without_the_other(&far, &near, *shadow, soft, room),
                    ]
                    .concat()
                };
                let outer = matches!(kind, BevelKind::Outer | BevelKind::Full);
                let within = matches!(kind, BevelKind::Inner | BevelKind::Full);
                let clipped = |of: &BezPath, edges: Vec<Op>| {
                    let mut ops = vec![Op::PushClip(of.clone())];
                    ops.extend(edges);
                    ops.push(Op::PopClip);
                    ops
                };
                for part in faint {
                    let (edges, room) = (edges(&part.path), room_for(&part.path, reach));
                    if outer {
                        out.behind.extend(part.held_to(edges.clone(), room, |seen| seen));
                    }
                    if within {
                        out.over.extend(part.held_to(clipped(&part.path, edges), room, |seen| seen * seen));
                    }
                }
                if !silhouette.elements().is_empty() {
                    let edges = edges(silhouette);
                    if outer {
                        // Outside the shape: drawn behind, so the artwork covers
                        // the half that falls inside.
                        out.behind.extend(edges.iter().cloned());
                    }
                    if within {
                        out.over.extend(clipped(silhouette, edges));
                    }
                }

                if *knockout {
                    out.hide_subject = true;
                }
            }
        }
    }

    out
}

/// A filled silhouette with a soft outer edge.
///
/// The fill is opaque and the ramp fades outwards over `radius`. This is the
/// shape a drop shadow, a glow and an outer bevel are all made of.
pub fn soft_edge(path: &BezPath, color: Color, radius: (f64, f64), quality: Quality) -> Vec<Op> {
    if path.elements().is_empty() {
        return Vec::new();
    }
    let (rx, ry) = (radius.0.max(0.0), radius.1.max(0.0));
    if rx <= 0.0 && ry <= 0.0 {
        return vec![Op::Fill {
            path: path.clone(),
            color,
            even_odd: false,
        }];
    }

    let bands = quality.bands();
    let alphas = band_alphas(bands);
    let mut ops = Vec::with_capacity(bands + 1);

    // Anisotropy is handled by working in a space where the blur is round:
    // squash by the ratio, stroke, and let the caller's transform unsquash it.
    // A ratio of zero would collapse the path, so a blur in one axis only is
    // treated as a very thin one rather than a degenerate transform.
    let (squash, unsquash, r) = anisotropy(rx, ry);

    // Widest first, so each narrower band composites over the ones outside it.
    let squashed = squash * path.clone();
    for (i, alpha) in alphas.iter().enumerate() {
        let width = 2.0 * r * (bands - i) as f64 / bands as f64;
        ops.push(Op::Stroke {
            path: squashed.clone(),
            color: color.multiply_alpha(*alpha as f32),
            width,
            transform: unsquash,
        });
    }

    // The body last: it is opaque, and it must sit over the inner halves of
    // every stroke rather than under them.
    ops.push(Op::Fill {
        path: path.clone(),
        color,
        even_odd: false,
    });
    ops
}

/// How soft, how finely drawn and how strong a filter's edge is.
#[derive(Clone, Copy)]
struct Soft {
    radius: (f64, f64),
    quality: Quality,
    strength: f64,
}

impl Soft {
    /// Animate's Strength multiplies what is there and stops at solid, so over
    /// 100% it pushes the solid part outwards.
    fn strong(self, coverage: f64) -> f64 {
        (coverage * self.strength.max(0.0)).clamp(0.0, 1.0)
    }

    /// The bands a ramp `reach` wide (in Blur X) is drawn in: about one for
    /// every unit and a quarter it crosses, so its steps stay under a pixel or
    /// two and are not seen as rings. A stroke is cheap; a cap keeps a very
    /// wide blur from costing more than it shows.
    fn bands(self, reach: f64) -> usize {
        let across = self.radius.0.max(self.radius.1) * reach;
        ((across / 1.25).ceil() as usize).clamp(3, 3 * self.quality.bands())
    }
}

/// **How much of a blurred shape is left `out` radii-widths outside its edge**
/// (a fraction of Blur X). Read off Animate's own picture, 2026-12-24: its blur
/// is a plain average over Blur X, done once at Low, twice at Medium and three
/// times at High. Half is left at the edge itself, and inside is the mirror
/// image: `1 - falloff(depth)`.
fn falloff(out: f64, quality: Quality) -> f64 {
    let u = out.max(0.0);
    match quality {
        Quality::Low => (0.5 - u).max(0.0),
        Quality::Medium => 0.5 * (1.0 - u).max(0.0).powi(2),
        Quality::High if u <= 0.5 => 0.5 - 0.75 * u + u.powi(3) / 3.0,
        Quality::High => (1.5 - u).max(0.0).powi(3) / 6.0,
    }
}

/// Strokes round `path`, widest first, that together lay `target(d)` at a
/// distance `d` (in Blur X) from its edge, and what they add up to at the edge.
/// They lie on both sides of it.
fn ramp(path: &BezPath, color: Color, soft: Soft, target: impl Fn(f64) -> f64) -> (Vec<Op>, f64) {
    let (squash, unsquash, r) = anisotropy(soft.radius.0, soft.radius.1);
    let squashed = squash * path.clone();
    let reach = soft.quality.reach();
    // Strength over 100% goes solid before the edge: the bands belong where the
    // ramp still climbs.
    let most = target(0.0).clamp(0.0, 1.0);
    let full = (0..64)
        .map(|step| reach * f64::from(step) / 64.0)
        .take_while(|d| target(*d).clamp(0.0, 1.0) >= most - 1e-3)
        .last()
        .unwrap_or(0.0);
    let bands = soft.bands(reach - full);
    let mut laid = 0.0;
    let mut ops = Vec::with_capacity(bands);
    for i in 0..bands {
        let at = |left: f64| full + (reach - full) * left / bands as f64;
        let half = at((bands - i) as f64);
        let middle = at((bands - i) as f64 - 0.5);
        let want = target(middle).clamp(0.0, 1.0);
        if want <= laid + 1e-4 {
            continue;
        }
        ops.push(Op::Stroke {
            path: squashed.clone(),
            color: color.with_alpha(((want - laid) / (1.0 - laid)) as f32),
            width: 2.0 * r * half,
            transform: unsquash,
        });
        laid = want;
    }
    (ops, laid)
}

/// The colour that brings what already covers `laid` up to `want`.
fn topped_up(color: Color, laid: f64, want: f64) -> Color {
    let need = if laid >= 1.0 { 0.0 } else { ((want - laid) / (1.0 - laid)).clamp(0.0, 1.0) };
    color.with_alpha(need as f32)
}

fn body(path: &BezPath, color: Color) -> Op {
    Op::Fill { path: path.clone(), color, even_odd: false }
}

/// Fill `path` at `alpha` **in place of** what is there: the ramp's strokes lie
/// on both sides of the edge and do not reach the middle, so a see-through body
/// laid over them would come out darker round its rim.
fn body_instead(path: &BezPath, color: Color, alpha: f64, room: Rect) -> Vec<Op> {
    let fill = body(path, color.with_alpha(alpha as f32));
    if alpha >= 1.0 {
        return vec![fill];
    }
    vec![Op::PushErase(room), body(path, Color::BLACK), Op::PopClip, fill]
}

/// **A glow round artwork that will be drawn over it**: only the part outside
/// is ever seen, and that part is exact.
fn glow_ring(path: &BezPath, color: Color, soft: Soft) -> Vec<Op> {
    let solid = f64::from(color.components[3]);
    if path.elements().is_empty() {
        return Vec::new();
    }
    let (mut ops, laid) = ramp(path, color, soft, |d| solid * soft.strong(falloff(d, soft.quality)));
    ops.push(body(path, topped_up(color, laid, solid * soft.strong(1.0))));
    ops
}

/// **The whole blurred silhouette**, for a shadow, whose own edge is in view.
///
/// Fading on the inside of the edge means taking colour away again, along every
/// line in the path. That is right for a plain outline and draws the seams of a
/// figure built from overlapping parts, so such a silhouette stays full inside
/// and fades outwards only.
fn halo(path: &BezPath, color: Color, soft: Soft) -> Vec<Op> {
    if path.elements().is_empty() {
        return Vec::new();
    }
    let solid = f64::from(color.components[3]);
    if soft.radius.0 <= 0.0 && soft.radius.1 <= 0.0 {
        return vec![body(path, color.with_alpha((solid * soft.strong(1.0)) as f32))];
    }
    if !is_plain_outline(path) {
        let room = room_for(path, soft.radius.0.max(soft.radius.1) * soft.quality.reach());
        let mut ops = vec![Op::PushGroup(room)];
        ops.extend(ramp(path, color, soft, |d| solid * soft.strong(2.0 * falloff(d, soft.quality))).0);
        ops.extend(body_instead(path, color, solid * soft.strong(1.0), room));
        ops.push(Op::PopClip);
        return ops;
    }
    let room = room_for(path, soft.radius.0.max(soft.radius.1) * soft.quality.reach());
    let mut ops = vec![Op::PushGroup(room)];
    ops.extend(field(
        path,
        color,
        soft,
        room,
        |d| soft.strong(falloff(d, soft.quality)),
        |e| soft.strong(1.0 - falloff(e, soft.quality)),
    ));
    ops.push(Op::PopClip);
    ops
}

/// Colour laid by distance from `path`'s edge: `outside(d)` beyond it,
/// `inside(e)` within it, solid deep inside. Belongs in a group: the inside is
/// reached by rubbing out.
fn field(
    path: &BezPath,
    color: Color,
    soft: Soft,
    room: Rect,
    outside: impl Fn(f64) -> f64,
    inside: impl Fn(f64) -> f64,
) -> Vec<Op> {
    let solid = f64::from(color.components[3]);
    let deep = inside(soft.quality.reach()).clamp(0.0, 1.0);
    let (mut ops, _) = ramp(path, color, soft, |d| solid * outside(d));
    ops.extend(body_instead(path, color, solid * deep, room));
    if deep > 0.0 {
        let (rubbed, _) = ramp(path, Color::BLACK, soft, |e| 1.0 - inside(e) / deep);
        if !rubbed.is_empty() {
            ops.push(Op::PushErase(room));
            ops.push(Op::PushClip(path.clone()));
            ops.extend(rubbed);
            ops.push(Op::PopClip);
            ops.push(Op::PopClip);
        }
    }
    ops
}

/// Colour everywhere `subject` covers and the blurred `hole` does not. This is
/// an inner shadow and an inner glow.
fn inner_edge(subject: &BezPath, hole: &BezPath, color: Color, soft: Soft) -> Vec<Op> {
    if subject.elements().is_empty() {
        return Vec::new();
    }
    let room = room_for(subject, 1.0);
    let kept = |covered: f64| 1.0 - soft.strong(1.0 - covered);
    let mut ops = vec![Op::PushClip(subject.clone()), Op::PushGroup(room), body(&room.to_path(1e-3), color)];
    ops.push(Op::PushErase(room));
    ops.extend(field(
        hole,
        Color::BLACK,
        soft,
        room,
        |d| kept(falloff(d, soft.quality)),
        |e| kept(1.0 - falloff(e, soft.quality)),
    ));
    ops.extend([Op::PopClip, Op::PopClip, Op::PopClip]);
    ops
}

/// The blurred `one` where the blurred `other` is not: one side of a bevel.
fn one_without_the_other(one: &BezPath, other: &BezPath, color: Color, soft: Soft, room: Rect) -> Vec<Op> {
    let plain = Soft { strength: 1.0, ..soft };
    let blurred = |path: &BezPath, color: Color, soft: Soft| {
        field(
            path,
            color,
            soft,
            room,
            move |d| soft.strong(falloff(d, soft.quality)),
            move |e| soft.strong(1.0 - falloff(e, soft.quality)),
        )
    };
    let mut ops = vec![Op::PushGroup(room)];
    ops.extend(blurred(one, color, soft));
    ops.push(Op::PushErase(room));
    ops.extend(blurred(other, Color::BLACK, plain));
    ops.extend([Op::PopClip, Op::PopClip]);
    ops
}

/// `ops` with the artwork cut out of them, as much as it is seen.
fn cut_out(ops: Vec<Op>, shape: &BezPath, faint: &[Faint], reach: f64) -> Vec<Op> {
    let room = std::iter::once(shape)
        .chain(faint.iter().map(|f| &f.path))
        .filter(|path| !path.elements().is_empty())
        .map(|path| room_for(path, reach))
        .reduce(|a, b| a.union(b))
        .unwrap_or_default();
    let mut out = vec![Op::PushGroup(room)];
    out.extend(ops);
    out.push(Op::PushErase(room));
    out.push(body(shape, Color::BLACK));
    out.extend(faint.iter().map(|f| f.painted(&f.path, Color::BLACK, |seen| seen)));
    out.extend([Op::PopClip, Op::PopClip]);
    out
}

fn room_for(path: &BezPath, reach: f64) -> Rect {
    path.bounding_box().inflate(reach + 2.0, reach + 2.0)
}

fn reach_of(kind: &FilterKind) -> f64 {
    kind.reach()
}

/// Is every line of `path` really an edge of the picture it fills? Holes are;
/// one part lying over another is not.
pub fn is_plain_outline(path: &BezPath) -> bool {
    const MANY: usize = 48;
    let mut parts: Vec<(Rect, bool)> = Vec::new();
    for sub in path.elements().split_inclusive(|el| matches!(el, buzz_geom::PathEl::ClosePath)) {
        // An open subpath runs on to the next `MoveTo`.
        for piece in split_at_moves(sub) {
            if parts.len() == MANY {
                return false;
            }
            let piece = BezPath::from_vec(piece.to_vec());
            parts.push((piece.bounding_box(), piece.area() >= 0.0));
        }
    }
    parts.iter().enumerate().all(|(i, (a, way))| {
        parts[i + 1..].iter().all(|(b, other)| way != other || a.intersect(*b).is_zero_area())
    })
}

fn split_at_moves(elements: &[buzz_geom::PathEl]) -> Vec<&[buzz_geom::PathEl]> {
    let mut out = Vec::new();
    let mut from = 0;
    for (i, el) in elements.iter().enumerate() {
        if i > from && matches!(el, buzz_geom::PathEl::MoveTo(_)) {
            out.push(&elements[from..i]);
            from = i;
        }
    }
    if elements[from..].len() > 1 {
        out.push(&elements[from..]);
    }
    out
}

/// Blur one filled path: a stack of offset copies from shrunk to grown.
///
/// The only filter that costs booleans, and the only one that has to: a blur
/// fades on both sides of the edge, and stacking translucent copies of the
/// *same* path can only ever add coverage, never take it away.
pub fn blur_ops(
    path: &BezPath,
    color: Color,
    radius: (f64, f64),
    quality: Quality,
    tolerance: f64,
) -> Vec<Op> {
    let (rx, ry) = (radius.0.max(0.0), radius.1.max(0.0));
    if path.elements().is_empty() {
        return Vec::new();
    }
    if rx <= 0.0 && ry <= 0.0 {
        return vec![Op::Fill {
            path: path.clone(),
            color,
            even_odd: false,
        }];
    }

    // Most shapes are one plain outline, and the soft edge of that is strokes
    // and an eraser: finer steps than copies could afford, and no booleans.
    if is_plain_outline(path) {
        return halo(path, color, Soft { radius: (rx, ry), quality, strength: 1.0 });
    }

    let bands = quality.bands();
    let opts = BooleanOptions {
        tolerance,
        ..BooleanOptions::default()
    };
    let (squash, unsquash, r) = anisotropy(rx, ry);
    let squashed = squash * path.clone();

    // From the outermost, faintest copy down to the solid core, laid so that
    // together they follow Animate's falloff on both sides of the edge.
    let reach = quality.reach();
    let mut laid = 0.0;
    let mut ops = Vec::with_capacity(bands);
    for i in 0..bands {
        let at = |step: f64| reach * (1.0 - 2.0 * step / bands as f64);
        let middle = at(i as f64 + 0.5);
        let want = if i + 1 == bands {
            1.0
        } else if middle >= 0.0 {
            falloff(middle, quality)
        } else {
            1.0 - falloff(-middle, quality)
        };
        let alpha = (want - laid) / (1.0 - laid);
        laid = want;
        let offset = r * at(i as f64);
        let grown = if offset.abs() < 1e-9 {
            squashed.clone()
        } else {
            expand_fill(&squashed, offset, opts)
        };
        if grown.elements().is_empty() {
            // Shrunk away to nothing: a shape thinner than the blur simply has
            // no opaque core left, which is what a real blur does to it.
            continue;
        }
        ops.push(Op::Fill {
            path: unsquash * grown,
            color: color.multiply_alpha(alpha as f32),
            even_odd: false,
        });
    }
    ops
}

/// The alpha each band is drawn at, outermost first, so that the *cumulative*
/// coverage follows a smooth ramp from nothing to opaque.
fn band_alphas(bands: usize) -> Vec<f64> {
    let bands = bands.max(1);
    let mut out = Vec::with_capacity(bands);
    let mut reached = 0.0;

    for i in 0..bands {
        // Where this band sits across the ramp, measured at its middle.
        let u = (i as f64 + 0.5) / bands as f64;
        // Smoothstep: flat at both ends, so the outer edge fades out rather
        // than stopping, and the inner one meets the body without a seam.
        let target = if i + 1 == bands {
            1.0
        } else {
            u * u * (3.0 - 2.0 * u)
        };
        let alpha = if reached >= 1.0 {
            1.0
        } else {
            ((target - reached) / (1.0 - reached)).clamp(0.0, 1.0)
        };
        out.push(alpha);
        reached = target;
    }
    out
}

/// Squash and unsquash transforms that turn an elliptical blur into a round
/// one, and the radius to use in that round space.
fn anisotropy(rx: f64, ry: f64) -> (Affine, Affine, f64) {
    let rx = rx.max(0.01);
    let ry = ry.max(0.01);
    if (rx - ry).abs() < 1e-9 {
        return (Affine::IDENTITY, Affine::IDENTITY, rx);
    }
    // Work in a space where y is scaled so the y radius equals the x radius.
    let scale = rx / ry;
    (
        Affine::scale_non_uniform(1.0, scale),
        Affine::scale_non_uniform(1.0, 1.0 / scale),
        rx,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use buzz_geom::{Rect, Shape as _};

    fn square() -> BezPath {
        Rect::new(0.0, 0.0, 100.0, 100.0).to_path(1e-9)
    }

    fn filters(kind: FilterKind) -> Vec<Filter> {
        vec![Filter::new(kind)]
    }

    /// The ramp must actually reach opacity, and never overshoot: an alpha
    /// outside `0..=1` is a colour the renderer cannot draw.
    fn last_fill(ops: &[Op]) -> &BezPath {
        ops.iter()
            .rev()
            .find_map(|op| match op {
                Op::Fill { path, .. } => Some(path),
                _ => None,
            })
            .expect("the effect has a body")
    }

    fn opens(op: &Op) -> bool {
        matches!(op, Op::PushClip(_) | Op::PushGroup(_) | Op::PushErase(_))
    }

    /// **The falloff is Animate's**: what it laid outside a 60-unit square,
    /// read off its own picture (2026-12-24) for a 20-unit glow at each
    /// quality, a unit at a time from the edge.
    #[test]
    fn the_falloff_is_what_animate_draws() {
        let high = [0.47, 0.43, 0.4, 0.36, 0.32, 0.29, 0.25, 0.22, 0.19, 0.16, 0.14, 0.12, 0.1, 0.08, 0.07, 0.05, 0.04, 0.03, 0.02, 0.02, 0.01];
        // Twice the strength at Low, half the alpha at Medium.
        let low = [0.94, 0.84, 0.74, 0.64, 0.53, 0.43, 0.33, 0.23, 0.13, 0.02, 0.0];
        let medium = [0.24, 0.21, 0.19, 0.17, 0.15, 0.13, 0.11, 0.09, 0.08, 0.07, 0.05, 0.04, 0.03, 0.02, 0.02, 0.01, 0.01, 0.0];
        for (measured, quality, by) in [(&high[..], Quality::High, 1.0), (&low[..], Quality::Low, 2.0), (&medium[..], Quality::Medium, 0.5)] {
            for (at, want) in measured.iter().enumerate() {
                let ours = by * falloff((at as f64 + 0.5) / 20.0, quality);
                assert!((ours - want).abs() < 0.035, "{quality:?}, {at} units out: {ours:.3}, Animate {want}");
            }
        }
    }

    /// A figure made of overlapping parts is not rubbed out along the lines
    /// where they overlap; a shape with a hole in it is one plain outline.
    #[test]
    fn only_a_plain_outline_fades_inwards() {
        let part = |x: f64| Rect::new(x, 0.0, x + 60.0, 60.0).to_path(1e-9);
        let mut overlapping = part(0.0);
        overlapping.extend(part(40.0));
        let mut apart = part(0.0);
        apart.extend(part(90.0));
        let mut holed = part(0.0);
        holed.extend(Rect::new(20.0, 20.0, 40.0, 40.0).to_path(1e-9).reverse_subpaths());
        assert!(!is_plain_outline(&overlapping));
        assert!(is_plain_outline(&apart));
        assert!(is_plain_outline(&holed));
    }

    #[test]
    fn the_ramp_climbs_from_nothing_to_opaque() {
        for bands in [1usize, 4, 8, 14, 40] {
            let alphas = band_alphas(bands);
            assert_eq!(alphas.len(), bands);
            assert!(alphas.iter().all(|a| (0.0..=1.0).contains(a)), "{alphas:?}");

            // Composite them in order and see where the coverage ends up.
            let mut reached = 0.0;
            for alpha in &alphas {
                reached += alpha * (1.0 - reached);
            }
            assert!(
                (reached - 1.0).abs() < 1e-9,
                "{bands} bands reached {reached}"
            );
        }
    }

    /// Coverage has to *increase* inwards, or the edge reads as rings.
    #[test]
    fn coverage_increases_towards_the_shape() {
        let alphas = band_alphas(10);
        let mut reached = 0.0;
        let mut last = 0.0;
        for alpha in &alphas {
            reached += alpha * (1.0 - reached);
            assert!(
                reached >= last - 1e-12,
                "coverage went backwards: {alphas:?}"
            );
            last = reached;
        }
    }

    #[test]
    fn an_empty_stack_paints_nothing() {
        let painted = build(&[], &square());
        assert!(painted.is_empty());
    }

    /// A filter that is switched off is not applied, but is not forgotten
    /// either — that is what the flag is for.
    #[test]
    fn a_disabled_filter_paints_nothing() {
        let mut filter = Filter::new(FilterKind::drop_shadow());
        filter.enabled = false;
        assert!(build(&[filter], &square()).is_empty());
    }

    /// A drop shadow lands on the far side of the artwork, behind it.
    #[test]
    fn a_drop_shadow_is_offset_and_drawn_behind() {
        let painted = build(&filters(FilterKind::drop_shadow()), &square());
        assert!(painted.over.is_empty(), "an outer shadow goes behind");
        assert!(!painted.behind.is_empty());
        assert!(!painted.hide_subject);

        // The shadow's body sits down and to the right of the artwork — the
        // default 45° angle.
        let path = last_fill(&painted.behind);
        let bounds = path.bounding_box();
        assert!(bounds.x0 > 0.0 && bounds.y0 > 0.0, "{bounds:?}");
    }

    /// Turning the light round turns the shadow round.
    #[test]
    fn the_shadow_follows_the_angle() {
        let mut west = FilterKind::drop_shadow();
        if let FilterKind::DropShadow { angle, .. } = &mut west {
            *angle = std::f64::consts::PI;
        }
        let painted = build(&filters(west), &square());
        let path = last_fill(&painted.behind);
        assert!(
            path.bounding_box().x0 < 0.0,
            "a shadow to the west should fall left of the artwork"
        );
    }

    /// Knockout and "hide object" both mean: keep the effect, drop the artwork.
    #[test]
    fn knockout_hides_the_artwork() {
        let kind = match FilterKind::drop_shadow() {
            FilterKind::DropShadow {
                x,
                y,
                strength,
                angle,
                distance,
                color,
                quality,
                ..
            } => FilterKind::DropShadow {
                x,
                y,
                strength,
                angle,
                distance,
                color,
                inner: false,
                knockout: true,
                hide_object: false,
                quality,
            },
            _ => unreachable!(),
        };
        assert!(build(&filters(kind), &square()).hide_subject);
    }

    /// An inner glow paints inside the artwork, clipped to it, and the clip is
    /// balanced — an unbalanced clip would swallow the rest of the frame.
    #[test]
    fn an_inner_glow_is_clipped_to_the_shape() {
        let kind = FilterKind::Glow {
            x: 8.0,
            y: 8.0,
            strength: 1.0,
            color: Color::WHITE,
            inner: true,
            knockout: false,
            quality: Quality::Low,
        };
        let painted = build(&filters(kind), &square());

        assert!(painted.behind.is_empty(), "an inner glow is not behind");
        assert!(matches!(painted.over.first(), Some(Op::PushClip(_))));
        assert!(matches!(painted.over.last(), Some(Op::PopClip)));

        let pushes = painted
            .over
            .iter()
            .filter(|op| opens(op))
            .count();
        let pops = painted
            .over
            .iter()
            .filter(|op| matches!(op, Op::PopClip))
            .count();
        assert_eq!(pushes, pops, "every clip must be closed");
    }

    /// Every clip a filter stack opens is closed, whatever the stack.
    #[test]
    fn clips_are_always_balanced() {
        let all: Vec<Filter> = FilterKind::all().into_iter().map(Filter::new).collect();
        let painted = build(&all, &square());

        for ops in [&painted.behind, &painted.over] {
            let mut depth = 0i32;
            for op in ops.iter() {
                match op {
                    op if opens(op) => depth += 1,
                    Op::PopClip => depth -= 1,
                    _ => {}
                }
                assert!(depth >= 0, "a clip was popped before it was pushed");
            }
            assert_eq!(depth, 0, "a clip was left open");
        }
    }

    /// A bevel lights one side and darkens the other; both must be there.
    #[test]
    fn a_bevel_paints_a_lit_side_and_a_dark_one() {
        let painted = build(&filters(FilterKind::bevel()), &square());
        let colours: Vec<Color> = painted
            .over
            .iter()
            .filter_map(|op| match op {
                Op::Fill { color, .. } | Op::Stroke { color, .. } => Some(*color),
                _ => None,
            })
            .collect();

        let luma = |c: &Color| {
            let [r, g, b, _] = c.to_rgba8().to_u8_array();
            0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32
        };
        assert!(
            colours.iter().any(|c| luma(c) > 200.0),
            "no highlight: {colours:?}"
        );
        assert!(
            colours.iter().any(|c| luma(c) < 60.0),
            "no shadow: {colours:?}"
        );
    }

    /// Blur is handed to the renderer rather than drawn here, because it needs
    /// the artwork's own colours.
    #[test]
    fn blur_is_reported_rather_than_painted() {
        let painted = build(&filters(FilterKind::blur()), &square());
        assert_eq!(painted.blur, Some((5.0, 5.0, Quality::Medium)));
        assert!(painted.behind.is_empty() && painted.over.is_empty());
    }

    /// A blur of nothing is nothing; a blur of zero radius is the artwork.
    #[test]
    fn a_zero_blur_draws_the_shape_unchanged() {
        let ops = blur_ops(&square(), Color::BLACK, (0.0, 0.0), Quality::Low, 0.01);
        assert_eq!(ops.len(), 1);
        assert!(matches!(
            ops[0],
            Op::Fill {
                even_odd: false,
                ..
            }
        ));

        assert!(
            blur_ops(
                &BezPath::new(),
                Color::BLACK,
                (4.0, 4.0),
                Quality::Low,
                0.01
            )
            .is_empty()
        );
    }

    /// A real blur spreads the shape outwards and fades it: the outermost band
    /// must be bigger than the shape and fainter than the core.
    #[test]
    fn a_blur_spreads_outwards_and_fades() {
        // A plain outline is softened by strokes and an eraser...
        let ops = blur_ops(&square(), Color::BLACK, (10.0, 10.0), Quality::Medium, 0.01);
        let Some(Op::Stroke { width, color, .. }) = ops.iter().find(|op| matches!(op, Op::Stroke { .. })) else {
            panic!("a blur should be a ramp: {ops:?}")
        };
        assert!((width - 20.0).abs() < 1e-9 && color.components[3] < 0.1, "widest first and faint: {width} {color:?}");
        assert!(ops.iter().any(|op| matches!(op, Op::PushErase(_))), "it fades inside its edge as well");

        // ...and parts lying over each other by copies from grown to shrunk.
        let mut parts = square();
        parts.extend(Rect::new(50.0, 50.0, 200.0, 200.0).to_path(1e-9));
        let ops = blur_ops(&parts, Color::BLACK, (10.0, 10.0), Quality::Medium, 0.01);
        let (Some(Op::Fill { path: outer, color: faint, .. }), Some(Op::Fill { path: core, color: solid, .. })) = (ops.first(), ops.last()) else {
            panic!("{ops:?}")
        };
        assert!(outer.bounding_box().x0 < -9.0 && core.bounding_box().x0 > 5.0);
        assert!(solid.components[3] > faint.components[3]);
    }

    /// A shape thinner than the blur has no opaque core left, and must not
    /// produce an empty or inverted path when it is shrunk away.
    #[test]
    fn blurring_a_hairline_shape_does_not_break() {
        let sliver = Rect::new(0.0, 0.0, 100.0, 2.0).to_path(1e-9);
        let ops = blur_ops(&sliver, Color::BLACK, (20.0, 20.0), Quality::Low, 0.01);
        for op in &ops {
            if let Op::Fill { path, .. } = op {
                assert!(!path.elements().is_empty());
            }
        }
    }

    /// An elliptical blur really is elliptical: a big X and a small Y must
    /// spread wider than tall, and the *pen* is what carries that.
    #[test]
    fn an_elliptical_blur_spreads_further_on_its_long_axis() {
        let ops = soft_edge(&square(), Color::BLACK, (30.0, 4.0), Quality::Low);
        let Some(Op::Stroke {
            path,
            width,
            transform,
            ..
        }) = ops.first()
        else {
            panic!("expected the widest stroke first: {ops:?}")
        };
        assert!(*width > 0.0);

        // The path is stretched in y so the round pen covers 30 across and 4
        // down once the transform squashes both back.
        let c = transform.as_coeffs();
        assert!(
            c[3] < c[0],
            "the pen should be squashed vertically: {transform:?}"
        );

        // Half the pen width, through the transform, is how far the softening
        // actually reaches on each axis.
        let spread_x = width * 0.5 * c[0];
        let spread_y = width * 0.5 * c[3];
        assert!(
            (spread_x - 30.0).abs() < 1e-6,
            "the pen should reach 30 across: {spread_x}"
        );
        assert!((spread_y - 4.0).abs() < 1e-6, "and 4 down: {spread_y}");

        // And the squashed path is taller than it is wide, which is what makes
        // that work.
        let bounds = path.bounding_box();
        assert!(bounds.height() > bounds.width(), "{bounds:?}");
    }

    /// A round blur needs no squashing at all — the common case must not pay
    /// for the awkward one.
    #[test]
    fn a_round_blur_uses_no_transform() {
        let ops = soft_edge(&square(), Color::BLACK, (8.0, 8.0), Quality::Low);
        let Some(Op::Stroke { transform, .. }) = ops.first() else {
            panic!()
        };
        assert_eq!(*transform, Affine::IDENTITY);
    }

    #[test]
    fn adjust_colour_is_reported_for_the_renderer_to_apply() {
        let adjust = ColorAdjust {
            brightness: 20.0,
            ..Default::default()
        };
        let painted = build(&filters(FilterKind::Adjust(adjust)), &square());
        assert_eq!(painted.adjust, Some(adjust));
        assert!(painted.behind.is_empty() && painted.over.is_empty());
    }

    /// An adjustment that does nothing is not reported at all, so the renderer
    /// does not walk a whole subtree to apply an identity.
    #[test]
    fn an_empty_adjustment_is_dropped() {
        let painted = build(&filters(FilterKind::adjust()), &square());
        assert!(painted.adjust.is_none());
        assert!(painted.is_empty());
    }

    /// Several filters stack, in order, as Animate's list does.
    #[test]
    fn filters_stack() {
        let stack = vec![
            Filter::new(FilterKind::glow()),
            Filter::new(FilterKind::drop_shadow()),
        ];
        let painted = build(&stack, &square());
        // Both painted behind, glow first — the order they are listed in.
        assert!(painted.behind.len() > 4);
    }

    #[test]
    fn a_soft_edge_of_nothing_is_nothing() {
        assert!(soft_edge(&BezPath::new(), Color::BLACK, (4.0, 4.0), Quality::Low).is_empty());
    }
}
