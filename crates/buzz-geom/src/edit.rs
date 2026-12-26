//! Path-editing operations that map to Animate menu commands.
//!
//! | BuzzAnimate | Adobe Animate |
//! |---|---|
//! | [`outline_stroke`] | Modify ▸ Shape ▸ Convert Lines to Fills |
//! | [`expand_fill`] | Modify ▸ Shape ▸ Expand Fill |
//! | [`smooth`] | Modify ▸ Shape ▸ Smooth (and the Selection tool's Smooth) |
//! | [`straighten`] | Modify ▸ Shape ▸ Straighten |
//! | [`curvier`] | — (Animate bends a line by dragging it) |
//!
//! These are **document edits at authoring scale**, like [`crate::boolean`] and
//! unlike [`crate::clip`]. They are never applied to render-space geometry.

use kurbo::{
    BezPath, Cap, Join, Line, ParamCurve, ParamCurveArclen, PathEl, PathSeg, Point, Shape, Stroke, Vec2,
    StrokeOpts,
};

use crate::boolean::{BoolOp, BooleanOptions, boolean};

/// How the ends and corners of an outlined stroke are shaped.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrokeStyle {
    pub width: f64,
    pub join: Join,
    pub start_cap: Cap,
    pub end_cap: Cap,
    pub miter_limit: f64,
}

impl Default for StrokeStyle {
    fn default() -> Self {
        // Animate's defaults for a new stroke.
        Self {
            width: 1.0,
            join: Join::Round,
            start_cap: Cap::Round,
            end_cap: Cap::Round,
            miter_limit: 3.0,
        }
    }
}

impl StrokeStyle {
    pub fn new(width: f64) -> Self {
        Self {
            width,
            ..Default::default()
        }
    }

    pub fn to_kurbo(self) -> Stroke {
        Stroke::new(self.width.max(0.0))
            .with_join(self.join)
            .with_start_cap(self.start_cap)
            .with_end_cap(self.end_cap)
            .with_miter_limit(self.miter_limit)
    }
}

/// A repeating pattern a stroked path can be cut into before it is drawn,
/// outlined or cast as a shadow. See [`dash_path`].
///
/// Its own small enum rather than reusing a type from `buzz-scene` or
/// `buzz-ui`: this crate sits under both of them, and the whole point of the
/// pattern being described here, in document-unit lengths, is that neither
/// of those crates has to be visible from `buzz-geom` for it to work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DashPattern {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

/// However many dash/gap pieces [`dash_path`] will ever produce in one call.
/// Past this, the pattern is widened — not the path shortened — so a very
/// long, very thin stroke at a heavy zoom cannot stall a frame drawing
/// hundreds of thousands of tiny pieces.
const MAX_DASH_PIECES: f64 = 20_000.0;

/// Dash or dot `path` for drawing, in the path's own space, the pattern
/// scaled to `width` — pass the stroke's own width, or `1.0` for a hairline
/// (hairline strokes have no width of their own before the device pixel is
/// known, and this runs before any transform).
///
/// All of BuzzAnimate's strokes are drawn with round caps
/// ([`kurbo::Stroke::new`]'s default), so the *piece* lengths here read as
/// longer once drawn: dashed pieces are `3w` long with `4w` gaps between them
/// — which round caps extend into the `4w` on / `3w` off most dash pickers
/// show; dotted pieces are a sliver, `0.01w` long, every `2w` — which a round
/// cap turns into a dot `w` wide.
///
/// `Solid`, a non-finite or non-positive `width`, and an empty `path` all
/// return `path` cloned, unchanged. A path shorter than one dash piece is not
/// lost: [`kurbo::dash`] starts "on", so the whole thing draws as the first
/// piece. Callers that must not even clone `path` for `Solid` should go
/// through `buzz_scene::StrokeSpec::dashed` instead, which never calls this
/// at all in that case.
pub fn dash_path(path: &BezPath, pattern: DashPattern, width: f64) -> BezPath {
    if pattern == DashPattern::Solid || !width.is_finite() || width <= 0.0 || path.elements().is_empty() {
        return path.clone();
    }
    let (on, off) = match pattern {
        DashPattern::Solid => unreachable!("returned above"),
        DashPattern::Dashed => (3.0 * width, 4.0 * width),
        DashPattern::Dotted => (0.01 * width, 2.0 * width - 0.01 * width),
    };
    dash_lengths(path, on, off)
}

/// `path` in pieces `on` long with `off` between them, in its own units.
pub fn dash_lengths(path: &BezPath, mut on: f64, mut off: f64) -> BezPath {
    let period = on + off;
    if period > 0.0 {
        let length = path_length(path, period / 1000.0);
        let pieces = length / period;
        if pieces > MAX_DASH_PIECES {
            let factor = pieces / MAX_DASH_PIECES;
            on *= factor;
            off *= factor;
        }
    }
    kurbo::dash(path.iter(), 0.0, &[on, off]).collect()
}

/// Convert a stroked path into the filled outline of that stroke.
///
/// Animate: **Convert Lines to Fills**. Once converted the outline can be
/// edited as a shape, which is how strokes get tapered or unevenly styled.
pub fn outline_stroke(path: &BezPath, style: StrokeStyle, tolerance: f64) -> BezPath {
    if path.elements().is_empty() || style.width <= 0.0 {
        return BezPath::new();
    }
    let tolerance = sane_tolerance(tolerance, path);
    kurbo::stroke(
        path.iter(),
        &style.to_kurbo(),
        &StrokeOpts::default(),
        tolerance,
    )
}

/// Grow (positive) or shrink (negative) a filled region by `amount`.
///
/// Animate: **Expand Fill**.
///
/// # Why this is built from stroking rather than curve offsetting
///
/// Offsetting a path directly means handling joins, caps, cusps and the
/// self-intersections that appear when the offset exceeds a local radius of
/// curvature — a well-known source of subtly broken geometry. Stroking the
/// boundary with width `2·|amount|` produces a band extending `|amount|` to
/// each side; unioning that band with the original grows the shape, and
/// subtracting it shrinks the shape. Both steps are already well tested here,
/// so this reuses correctness rather than re-deriving it.
pub fn expand_fill(path: &BezPath, amount: f64, opts: BooleanOptions) -> BezPath {
    if path.elements().is_empty() || !amount.is_finite() || amount == 0.0 {
        return path.clone();
    }

    let band = outline_stroke(
        path,
        StrokeStyle {
            width: 2.0 * amount.abs(),
            join: Join::Round,
            // Butt caps: a cap would bulge past the ends of an open subpath.
            start_cap: Cap::Butt,
            end_cap: Cap::Butt,
            ..Default::default()
        },
        opts.tolerance,
    );

    if band.elements().is_empty() {
        return path.clone();
    }

    let op = if amount > 0.0 {
        BoolOp::Union
    } else {
        BoolOp::Difference
    };
    boolean(path, &band, op, opts)
}

/// Smooth a path, removing small irregularities.
///
/// Animate: **Smooth**. Repeated application smooths further, as it does there.
///
/// `strength` is in document units — roughly the size of detail to remove.
pub fn smooth(path: &BezPath, strength: f64) -> BezPath {
    if path.elements().is_empty() {
        return path.clone();
    }
    let accuracy = sane_tolerance(strength, path);
    // A generous corner threshold: smoothing is explicitly meant to soften
    // joins, so only sharp corners should be preserved. The result is still
    // verified — smoothing may reshape a path, but it must never make it
    // diverge wildly. A looser area allowance than boolean refitting, because
    // changing the shape is the whole point here.
    crate::boolean::refit_checked(path, accuracy, 0.6, 0.10)
}

/// **Optimize**: the same shape in fewer curve segments, within `accuracy`
/// document units (Animate: Modify > Shape > Optimize).
///
/// The outline is flattened finely, thinned with Douglas-Peucker (a tolerance
/// of `accuracy`, so a corner survives by itself) and rebuilt as cubics that
/// run smoothly through the surviving points, with a hard corner wherever the
/// outline turns by more than about 35 degrees. (Not `kurbo`'s simplifier:
/// it does not come back from the pixel staircase of a traced edge.) The fit
/// is refused, returning the path as it was, if it moves the outline's bounds
/// or drifts the area by more than 1 %.
pub fn optimize_path(path: &BezPath, accuracy: f64) -> BezPath {
    if path.elements().is_empty() {
        return path.clone();
    }
    let accuracy = sane_tolerance(accuracy, path);
    let mut subs: Vec<(Vec<Point>, bool)> = Vec::new();
    let mut cur: Vec<Point> = Vec::new();
    let flush = |cur: &mut Vec<Point>, closed: bool, subs: &mut Vec<(Vec<Point>, bool)>| {
        if cur.len() > 1 {
            subs.push((std::mem::take(cur), closed));
        } else {
            cur.clear();
        }
    };
    kurbo::flatten(path.iter(), accuracy * 0.2, |el| match el {
        PathEl::MoveTo(p) => {
            flush(&mut cur, false, &mut subs);
            cur.push(p);
        }
        PathEl::LineTo(p) => {
            if cur.last() != Some(&p) {
                cur.push(p);
            }
        }
        PathEl::ClosePath => flush(&mut cur, true, &mut subs),
        _ => {}
    });
    flush(&mut cur, false, &mut subs);
    for ring in &mut subs {
        if ring.1 && ring.0.len() > 1 && ring.0.first() == ring.0.last() {
            ring.0.pop();
        }
    }
    let source_bb = path.bounding_box();
    let source_area = path.area().abs();
    // The coarsest tolerance that keeps the outline (a small shape refuses
    // the full one): `accuracy`, then half, then a quarter.
    for eps in [accuracy, accuracy * 0.5, accuracy * 0.25] {
        let mut out = BezPath::new();
        for (points, closed) in &subs {
            let kept = douglas_peucker(points, *closed, eps);
            rebuild_smooth(&mut out, &kept, *closed);
        }
        if out.elements().is_empty() {
            return path.clone();
        }
        let slack = (eps * 4.0).max(source_bb.width().hypot(source_bb.height()) * 1e-4);
        let in_bounds = source_bb.inflate(slack, slack).contains_rect(out.bounding_box());
        let area_ok = source_area <= 0.0 || (out.area().abs() - source_area).abs() / source_area <= 0.01;
        if in_bounds && area_ok {
            return out;
        }
    }
    path.clone()
}

/// Douglas-Peucker over `points` (an open run, or a closed ring split at its
/// farthest point from the first).
pub(crate) fn douglas_peucker(points: &[Point], closed: bool, eps: f64) -> Vec<Point> {
    let n = points.len();
    if n < 3 {
        return points.to_vec();
    }
    let mut keep = vec![false; n];
    let mut stack: Vec<(usize, usize)> = Vec::new();
    if closed {
        let far = (1..n)
            .max_by(|&a, &b| points[a].distance(points[0]).total_cmp(&points[b].distance(points[0])))
            .unwrap_or(1);
        keep[0] = true;
        keep[far] = true;
        stack.push((0, far));
        stack.push((far, n));
    } else {
        keep[0] = true;
        keep[n - 1] = true;
        stack.push((0, n - 1));
    }
    while let Some((lo, hi)) = stack.pop() {
        let a = points[lo];
        let b = points[hi % n];
        let (mut worst, mut at) = (0.0, lo);
        for i in lo + 1..hi {
            let d = dist_to_segment(points[i], a, b);
            if d > worst {
                worst = d;
                at = i;
            }
        }
        if worst > eps && at > lo {
            keep[at] = true;
            stack.push((lo, at));
            stack.push((at, hi));
        }
    }
    points.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

pub(crate) fn dist_to_segment(p: Point, a: Point, b: Point) -> f64 {
    let ab = b - a;
    let len2 = ab.hypot2();
    if len2 < 1e-18 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Cubics through `pts`, smooth at every point but where the outline turns
/// sharply (and at the ends of an open run).
pub(crate) fn rebuild_smooth(out: &mut BezPath, pts: &[Point], closed: bool) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    let at = |i: isize| pts[i.rem_euclid(n as isize) as usize];
    let tangent = |i: usize| -> Vec2 {
        if !closed && (i == 0 || i == n - 1) {
            return Vec2::ZERO;
        }
        let (prev, here, next) = (at(i as isize - 1), pts[i], at(i as isize + 1));
        let (d0, d1) = (here - prev, next - here);
        let (l0, l1) = (d0.hypot(), d1.hypot());
        if l0 < 1e-12 || l1 < 1e-12 {
            return Vec2::ZERO;
        }
        let turn = (d0.dot(d1) / (l0 * l1)).clamp(-1.0, 1.0).acos();
        if turn > 0.6 {
            return Vec2::ZERO;
        }
        // The chord's direction, as long as the shorter side (no overshoot).
        let dir = (d0 / l0 + d1 / l1).normalize();
        dir * l0.min(l1)
    };
    out.move_to(pts[0]);
    let segments = if closed { n } else { n - 1 };
    for i in 0..segments {
        let j = (i + 1) % n;
        let (ti, tj) = (tangent(i), tangent(j));
        if ti == Vec2::ZERO && tj == Vec2::ZERO {
            out.line_to(pts[j]);
        } else {
            out.curve_to(pts[i] + ti / 3.0, pts[j] - tj / 3.0, pts[j]);
        }
    }
    if closed {
        out.close_path();
    }
}

/// Replace curves that are already nearly straight with actual line segments.
///
/// Animate: **Straighten**. `tolerance` is the greatest deviation from the
/// chord that still counts as straight.
pub fn straighten(path: &BezPath, tolerance: f64) -> BezPath {
    if path.elements().is_empty() {
        return path.clone();
    }
    let tolerance = sane_tolerance(tolerance, path);

    let mut out = BezPath::new();
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => out.move_to(p),
            PathEl::LineTo(p) => out.line_to(p),
            PathEl::ClosePath => out.close_path(),
            PathEl::QuadTo(c, p) => {
                let start = current_point(&out).unwrap_or(c);
                if quad_is_straight(start, c, p, tolerance) {
                    out.line_to(p);
                } else {
                    out.quad_to(c, p);
                }
            }
            PathEl::CurveTo(c1, c2, p) => {
                let start = current_point(&out).unwrap_or(c1);
                if cubic_is_straight(start, c1, c2, p, tolerance) {
                    out.line_to(p);
                } else {
                    out.curve_to(c1, c2, p);
                }
            }
        }
    }
    out
}

/// **Smoother**, by `strength` (`0`–`1`) — Animate's Smooth, for an outline
/// that is not a brush stroke (a long thin fill is reshaped down its middle
/// instead: see [`crate::FillSpine`]). **Every press goes further**: each
/// line and each outline is averaged along its length over a stretch a
/// fortieth of an open line's length, or a two-hundred-and-fiftieth of an
/// outline's, so bumps go a size bigger every time. An outline shrinks a
/// little, as a fill does under Animate's Smooth; one smaller than the
/// stretch is left alone rather than shrunk away.
pub fn smoother(path: &BezPath, strength: f64) -> BezPath {
    let mut out = BezPath::new();
    let subs = flat_subpaths(path);
    let width = shape_width(path, &subs);
    // **Strokes drawn over each other are one thin shape** with many tips.
    // Its sides are lines, smoothed as lines are: averaged as an outline it
    // had to be held to a quarter of its width, which on a thin brush was
    // nothing at all.
    if let Some(lines) = lines_reshaped(&subs, width, |side, scale| {
        crate::brush::smooth_along(side, crate::brush::smooth_sigma(scale, strength))
    }) {
        return lines;
    }
    for (points, closed) in subs {
        let length = run_length(&points, closed);
        let sigma = if closed {
            // No more than a quarter of the shape's width, or a thin part
            // of it — the rim round a hole — is averaged away to nothing.
            crate::brush::smooth_sigma((length / 250.0).clamp(0.25, 20.0), strength).min(width / 4.0)
        } else {
            crate::brush::smooth_sigma((length / 40.0).clamp(1.0, 60.0), strength)
        };
        if !(length > 6.0 * sigma) {
            push_run(&mut out, &points, closed);
            continue;
        }
        let even = resample_run(&points, closed, (sigma / 4.0).max(length / 4000.0));
        let smooth = if closed {
            crate::brush::gaussian_ring(&even, sigma)
        } else {
            crate::brush::smooth_along(&even, sigma)
        };
        let kept = douglas_peucker(&smooth, closed, (sigma * 0.02).max(length / 20_000.0));
        rebuild_smooth(&mut out, &kept, closed);
    }
    out
}

/// **Straighter**, by `strength` (`0`–`1`) — Animate's Straighten, for an
/// outline that is not a brush stroke. **Every press goes further.** Each
/// line and each outline has its wobble pulled part of the way onto the
/// straight runs between its corners (see
/// [`crate::brush::straighten_points`]), so curves turn into straight
/// segments a share at a time, as they do there.
///
/// What counts as wobble on an outline is held under a quarter of the
/// shape's width (see [`shape_width`]), so the two sides of a thin part are
/// never mistaken for one wobbly line and pulled together.
pub fn straighter(path: &BezPath, strength: f64) -> BezPath {
    let mut out = BezPath::new();
    let subs = flat_subpaths(path);
    let width = shape_width(path, &subs);
    if let Some(lines) = lines_reshaped(&subs, width, |side, scale| {
        let (size, pull) = crate::brush::straighten_step(scale, strength);
        crate::brush::straighten_points(side, size, pull)
    }) {
        return lines;
    }
    for (points, closed) in subs {
        let length = run_length(&points, closed);
        let even = resample_run(&points, closed, (length / 400.0).max(1e-3));
        if even.len() < 4 {
            push_run(&mut out, &points, closed);
            continue;
        }
        let straight = if closed {
            let scale = (length / 80.0).min(width / 4.0).max(1e-3);
            let (size, pull) = crate::brush::straighten_step(scale, strength);
            // Walked from the point farthest from the middle, which is a
            // corner if the outline has one, and back to it.
            let middle = even.iter().fold(Vec2::ZERO, |sum, p| sum + p.to_vec2()) / even.len() as f64;
            let start = (0..even.len())
                .max_by(|&a, &b| {
                    (even[a].to_vec2() - middle).hypot2().total_cmp(&(even[b].to_vec2() - middle).hypot2())
                })
                .unwrap_or(0);
            let mut walk: Vec<Point> = (0..=even.len()).map(|i| even[(start + i) % even.len()]).collect();
            walk = crate::brush::straighten_points(&walk, size, pull);
            walk.pop();
            walk
        } else {
            let (size, pull) = crate::brush::straighten_step((length / 40.0).clamp(1.0, 60.0), strength);
            crate::brush::straighten_points(&even, size, pull)
        };
        let kept = douglas_peucker(&straight, closed, (length / 4000.0).max(1e-3));
        rebuild_smooth(&mut out, &kept, closed);
    }
    out
}

/// **Whether `path`, filled, is ink lines** — brush strokes, on their own or
/// run together — and not an area of colour: thin for how long it is.
pub fn is_ink_lines(path: &BezPath) -> bool {
    thin_lines(&flat_subpaths(path)).is_some_and(|(width, longest)| width < longest / 30.0 && path.area().abs() > 0.0)
}

/// The width and the longest outline of `subs`, if every one of them is
/// closed.
fn thin_lines(subs: &[(Vec<Point>, bool)]) -> Option<(f64, f64)> {
    let longest = subs.iter().map(|(points, _)| run_length(points, true)).fold(0.0, f64::max);
    let perimeter: f64 = subs.iter().map(|(points, _)| run_length(points, true)).sum();
    let area: f64 = subs.iter().map(|(points, _)| ring_area(points)).sum();
    (perimeter > 0.0 && subs.iter().all(|(_, closed)| *closed)).then(|| (2.0 * area.abs() / perimeter, longest))
}

fn ring_area(ring: &[Point]) -> f64 {
    let n = ring.len();
    0.5 * (0..n).map(|i| ring[i].to_vec2().cross(ring[(i + 1) % n].to_vec2())).sum::<f64>()
}

/// **Ink lines, each side of them reshaped as a line of its own**, their tips
/// and the crotches where strokes meet left where they are. `reshape` is
/// given a side and how big a bump on it is wobble. `None` for a shape that
/// is not lines, or has no sides to tell apart.
///
/// **All the outlines together.** Lines that close round an area have an
/// outer edge and an inner one that are outlines of their own; reshaped one
/// outline at a time, the edges of one line went their own ways and it
/// swelled and pinched (user 2026-12-25, a windscreen).
fn lines_reshaped(subs: &[(Vec<Point>, bool)], width: f64, reshape: impl Fn(&[Point], f64) -> Vec<Point>) -> Option<BezPath> {
    let (_, longest) = thin_lines(subs)?;
    if !(width > 0.0) || width >= longest / 30.0 {
        return None;
    }
    let step = (width / 6.0).max(longest / 6000.0).max(1e-4);
    // Every outline's points one after another, and where each starts.
    let mut rings: Vec<Ring> = Vec::new();
    let mut even: Vec<Point> = Vec::new();
    for (points, _) in subs {
        let ring = resample_run(points, true, step.min(run_length(points, true) / 8.0).max(1e-6));
        rings.push(Ring { first: even.len(), count: ring.len() });
        even.extend(ring);
    }
    let mut calm: Vec<Point> = Vec::with_capacity(even.len());
    let mut moved = vec![Vec2::ZERO; even.len()];
    let mut ends = 0;
    for ring in &rings {
        let (n, own) = (ring.count, &even[ring.first..ring.first + ring.count]);
        // How far the outline turns over a stroke's width, on a calmed copy:
        // a trembling side turns this way and that and comes out near
        // nothing.
        let quiet = crate::brush::gaussian_ring(own, width * 0.35);
        if n < 16 {
            calm.extend(quiet);
            continue;
        }
        let reach = ((width * 0.9 / step).round() as usize).clamp(2, n / 8);
        let turn: Vec<f64> = (0..n)
            .map(|i| {
                let (a, b) = (quiet[i] - quiet[(i + n - reach) % n], quiet[(i + reach) % n] - quiet[i]);
                a.cross(b).atan2(a.dot(b)).abs()
            })
            .collect();
        let mut corners: Vec<usize> = (0..n)
            .filter(|&i| turn[i] > 0.75 && (1..=reach).all(|k| turn[i] > turn[(i + n - k) % n] && turn[i] >= turn[(i + k) % n]))
            .collect();
        ends += corners.len();
        if corners.is_empty() {
            // All one side, walked from its farthest point round to it again.
            let middle = own.iter().fold(Vec2::ZERO, |sum, p| sum + p.to_vec2()) / n as f64;
            corners.extend((0..n).max_by(|&a, &b| (own[a].to_vec2() - middle).hypot2().total_cmp(&(own[b].to_vec2() - middle).hypot2())));
        }
        // Where each side would go by itself.
        for (k, &from) in corners.iter().enumerate() {
            let to = corners[(k + 1) % corners.len()];
            let count = if corners.len() == 1 { n } else { (to + n - from) % n };
            if count < 6 {
                continue;
            }
            let side: Vec<Point> = (0..=count).map(|j| own[(from + j) % n]).collect();
            let length = run_length(&side, false);
            let bump = width.max(length / 80.0).clamp(1e-3, 60.0).min(length / 12.0);
            for (j, (new, old)) in reshape(&side, bump).iter().zip(&side).enumerate().skip(1).take(count - 1) {
                // Sideways only: ink sliding along its own edge folds it over.
                let i = (from + j) % n;
                let way = (quiet[(i + 1) % n] - quiet[(i + n - 1) % n]).normalize();
                let go = *new - *old;
                moved[ring.first + i] = if way.is_finite() { go - way * go.dot(way) } else { go };
            }
        }
        calm.extend(quiet);
    }
    if ends < 2 {
        return None;
    }
    // **The two edges of a stroke go together**, each by the middle of the
    // two moves, so the ink keeps its weight.
    let apart = ((width * 1.5 / step) as usize).max(2);
    let across = facing(&rings, &calm, width * 3.5, apart, true);
    let mut together: Vec<Vec2> = (0..even.len()).map(|i| across[i].map_or(moved[i], |j| (moved[i] + moved[j]) * 0.5)).collect();
    // **Two lines side by side never meet**: where they would close more than
    // half of the paper between them, both go only as far as that.
    let farthest = together.iter().map(|m| m.hypot()).fold(0.0, f64::max);
    let beside = facing(&rings, &calm, (2.0 * farthest + width).min(width * 10.0), apart, false);
    let mut share = vec![1.0f64; even.len()];
    for (i, j) in beside.iter().enumerate().filter_map(|(i, j)| j.map(|j| (i, j))) {
        let gap = calm[j] - calm[i];
        let closing = (together[i] - together[j]).dot(gap) / gap.hypot().max(1e-9);
        if closing > 0.5 * gap.hypot() {
            let most = 0.5 * gap.hypot() / closing;
            for k in [Some(i), Some(j), across[i], across[j]].into_iter().flatten() {
                share[k] = share[k].min(most);
            }
        }
    }
    if share.iter().any(|s| *s < 1.0) {
        for ring in &rings {
            let n = ring.count;
            let near = ((width * 2.0 / step) as usize).min(n / 2);
            let own = share[ring.first..ring.first + n].to_vec();
            for i in (0..n).filter(|i| own[*i] < 1.0) {
                for k in 0..=2 * near {
                    let at = &mut share[ring.first + (i + n + k - near) % n];
                    *at = at.min(own[i]);
                }
            }
        }
        for (m, s) in together.iter_mut().zip(&share) {
            *m *= *s;
        }
    }
    let mut out = BezPath::new();
    for ring in &rings {
        // Evened along the edge: which point faces which changes in steps.
        let n = ring.count;
        let span = ((width / step).round() as usize).clamp(1, (n / 8).max(1));
        let fade: Vec<f64> = (0..=span).map(|k| 1.0 - k as f64 / (span + 1) as f64).collect();
        let at = |i: usize| together[ring.first + i % n];
        let points: Vec<Point> = (0..n)
            .map(|i| {
                let (mut sum, mut weight) = (at(i), 1.0);
                for (k, w) in fade.iter().enumerate().skip(1) {
                    sum += (at(i + k) + at(i + n * (1 + k / n) - k)) * *w;
                    weight += 2.0 * w;
                }
                even[ring.first + i] + sum / weight
            })
            .collect();
        let kept = douglas_peucker(&points, true, (width * 0.01).max(longest / 20_000.0));
        rebuild_smooth(&mut out, &kept, true);
    }
    Some(out)
}

/// One outline's share of a list of points.
struct Ring {
    first: usize,
    count: usize,
}

/// For each point of the outlines, the nearest one on the other edge of the
/// stroke they outline: within `reach`, across the ink — or, without
/// `through_ink`, the nearest edge across the paper beside it — running the
/// other way, and more than `apart` points off along the outline if it is the
/// same one.
fn facing(rings: &[Ring], points: &[Point], reach: f64, apart: usize, through_ink: bool) -> Vec<Option<usize>> {
    let mut own = vec![0usize; points.len()];
    let mut way = vec![Vec2::ZERO; points.len()];
    // Towards the ink, from each point: left or right of the way it runs.
    let mut inward = vec![1.0; points.len()];
    let boxes: Vec<kurbo::Rect> = rings
        .iter()
        .map(|r| points[r.first..r.first + r.count].iter().fold(kurbo::Rect::from_points(points[r.first], points[r.first]), |b, p| b.union_pt(*p)))
        .collect();
    let aside_by = reach.min(apart as f64 * points[rings[0].first].distance(points[rings[0].first + 1])) * 0.15;
    // How many times the outlines go round a point.
    let ink = |p: Point| -> i32 {
        let round = |(ring, bounds): (&Ring, &kurbo::Rect)| {
            if !bounds.contains(p) {
                return 0;
            }
            let own = &points[ring.first..ring.first + ring.count];
            let mut turns = 0;
            let mut a = own[own.len() - 1];
            for &b in own {
                if (a.y > p.y) != (b.y > p.y) && a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) > p.x {
                    turns += if b.y > a.y { 1 } else { -1 };
                }
                a = b;
            }
            turns
        };
        rings.iter().zip(&boxes).map(round).sum()
    };
    for (r, ring) in rings.iter().enumerate() {
        let n = ring.count;
        let at = |i: usize| points[ring.first + i % n];
        for i in 0..n {
            own[ring.first + i] = r;
            let along = at(i + 1) - at(i + n - 1);
            way[ring.first + i] = if along.hypot() > 1e-12 { along.normalize() } else { Vec2::ZERO };
        }
        let mut left: i32 = 0;
        for k in 0..9 {
            if left.abs() > 1 {
                break;
            }
            let i = k * n / 9;
            let aside = way[ring.first + i].turn_90() * aside_by;
            let (a, b) = (ink(at(i) + aside), ink(at(i) - aside));
            left += match (a != 0, b != 0) {
                (true, false) => 1,
                (false, true) => -1,
                (true, true) => (a.rem_euclid(2) - b.rem_euclid(2)).signum(),
                _ => 0,
            };
        }
        if left < 0 {
            inward[ring.first..ring.first + n].fill(-1.0);
        }
    }
    let cell = |p: Point| ((p.x / reach).floor() as i64, (p.y / reach).floor() as i64);
    let mut grid: std::collections::HashMap<(i64, i64), Vec<usize>> = Default::default();
    for (i, p) in points.iter().enumerate() {
        grid.entry(cell(*p)).or_default().push(i);
    }
    (0..points.len())
        .map(|i| {
            let (x, y) = cell(points[i]);
            let into = way[i].turn_90() * if through_ink { inward[i] } else { -inward[i] };
            let mut best = (reach, None);
            for key in (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (x + dx, y + dy))) {
                for &j in grid.get(&key).into_iter().flatten() {
                    let off = i.abs_diff(j);
                    if own[i] == own[j] && off.min(rings[own[i]].count - off) <= apart {
                        continue;
                    }
                    let to = points[j] - points[i];
                    let far = to.hypot();
                    if far < best.0 && way[i].dot(way[j]) * inward[i] * inward[j] < -0.7 && to.dot(into) >= 0.5 * far {
                        best = (far, Some(j));
                    }
                }
            }
            best.1
        })
        .collect()
}

/// Every subpath of `path` flattened finely, with whether it is closed. A
/// closed one does not repeat its first point at the end.
pub(crate) fn flat_subpaths(path: &BezPath) -> Vec<(Vec<Point>, bool)> {
    let bb = path.bounding_box();
    let accuracy = (bb.width().hypot(bb.height()) / 4000.0).clamp(1e-3, 0.25);
    let mut subs: Vec<(Vec<Point>, bool)> = Vec::new();
    kurbo::flatten(path.iter(), accuracy, |el| match el {
        PathEl::MoveTo(p) => subs.push((vec![p], false)),
        PathEl::LineTo(p) => {
            if let Some((points, _)) = subs.last_mut()
                && points.last() != Some(&p)
            {
                points.push(p);
            }
        }
        PathEl::ClosePath => {
            if let Some((points, closed)) = subs.last_mut() {
                *closed = true;
                if points.len() > 1 && points.first() == points.last() {
                    points.pop();
                }
            }
        }
        _ => {}
    });
    subs.retain(|(points, _)| points.len() > 1);
    subs
}

/// **How wide a shape is** where it is thin: twice its area over its whole
/// perimeter, holes and all — a disc's radius, a stroke's width, the rim of a
/// ring rather than the size of its hole.
fn shape_width(path: &BezPath, subs: &[(Vec<Point>, bool)]) -> f64 {
    let perimeter: f64 = subs.iter().map(|(points, closed)| run_length(points, *closed)).sum();
    if perimeter > 0.0 { 2.0 * path.area().abs() / perimeter } else { 0.0 }
}

fn run_length(points: &[Point], closed: bool) -> f64 {
    let open: f64 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    match (closed, points.first(), points.last()) {
        (true, Some(a), Some(b)) => open + a.distance(*b),
        _ => open,
    }
}

/// Points every `step` along a run, its ends kept; a closed run goes round.
fn resample_run(points: &[Point], closed: bool, step: f64) -> Vec<Point> {
    let mut walk = points.to_vec();
    if closed && let Some(&first) = points.first() {
        walk.push(first);
    }
    let mut out = vec![walk[0]];
    let mut carried = 0.0;
    for w in walk.windows(2) {
        let length = w[0].distance(w[1]);
        let mut along = step - carried;
        while along < length {
            out.push(w[0].lerp(w[1], along / length));
            along += step;
        }
        carried = length - (along - step);
    }
    let end = *walk.last().unwrap_or(&walk[0]);
    if closed {
        if out.len() > 1 && out[out.len() - 1].distance(end) < step * 0.5 {
            out.pop();
        }
    } else if out.last() != Some(&end) {
        out.push(end);
    }
    out
}

fn push_run(out: &mut BezPath, points: &[Point], closed: bool) {
    out.move_to(points[0]);
    for p in &points[1..] {
        out.line_to(*p);
    }
    if closed {
        out.close_path();
    }
}

/// **Curvier**: the open lines of a path bowed further from the chord between
/// their ends.
///
/// Animate has no such command — a line is curved there by dragging it with
/// the Selection tool. This is that bend done to a whole line at once, and
/// repeatable: every point goes `amount` more of the way it already is from
/// the straight line between the line's ends (`0.4` is 40 % further), so an
/// arc rounds out and an S deepens. The ends stay put and a straight line
/// stays straight. The opposite of [`straighten`].
///
/// A closed outline — the edge of a fill — and a line that loops back to
/// where it began are left as they are: neither has a chord to bow away from.
pub fn curvier(path: &BezPath, amount: f64) -> BezPath {
    let mut out = BezPath::new();
    let mut run: Vec<PathEl> = Vec::new();
    let flush = |run: &mut Vec<PathEl>, out: &mut BezPath| {
        for el in bow_subpath(run, amount.max(0.0)).unwrap_or_else(|| run.clone()) {
            out.push(el);
        }
        run.clear();
    };
    for el in path.elements() {
        if matches!(el, PathEl::MoveTo(_)) && !run.is_empty() {
            flush(&mut run, &mut out);
        }
        run.push(*el);
    }
    flush(&mut run, &mut out);
    out
}

/// One subpath of [`curvier`]: `None` when it is closed, loops back, or has
/// nothing to bend. Each point is placed by its share of the length — an
/// anchor at the length up to it, a control a third and two thirds of the
/// way along its segment — which is exact for a segment walked at an even
/// pace and close for any other.
fn bow_subpath(elements: &[PathEl], amount: f64) -> Option<Vec<PathEl>> {
    if elements.iter().any(|el| matches!(el, PathEl::ClosePath)) {
        return None;
    }
    let PathEl::MoveTo(start) = *elements.first()? else {
        return None;
    };
    // The length to the end of each element, the move counting none.
    let mut at = start;
    let mut lengths = vec![0.0];
    for el in &elements[1..] {
        let segment = match *el {
            PathEl::LineTo(p) => PathSeg::Line(Line::new(at, p)),
            PathEl::QuadTo(c, p) => PathSeg::Quad(kurbo::QuadBez::new(at, c, p)),
            PathEl::CurveTo(c1, c2, p) => PathSeg::Cubic(kurbo::CubicBez::new(at, c1, c2, p)),
            PathEl::MoveTo(_) | PathEl::ClosePath => return None,
        };
        lengths.push(lengths.last().copied().unwrap_or(0.0) + segment.arclen(1e-3));
        at = segment.end();
    }
    let (end, total) = (at, *lengths.last()?);
    if lengths.len() < 2 || total <= 0.0 || (end - start).hypot() < total * 0.15 {
        return None;
    }
    let bow = |q: kurbo::Point, length: f64| q + (q - start.lerp(end, length / total)) * amount;
    let mut out = vec![PathEl::MoveTo(start)];
    for (i, el) in elements.iter().enumerate().skip(1) {
        let (from, to) = (lengths[i - 1], lengths[i]);
        let part = |f: f64| from + (to - from) * f;
        out.push(match *el {
            PathEl::LineTo(p) => PathEl::LineTo(bow(p, to)),
            PathEl::QuadTo(c, p) => PathEl::QuadTo(bow(c, part(0.5)), bow(p, to)),
            PathEl::CurveTo(c1, c2, p) => {
                PathEl::CurveTo(bow(c1, part(1.0 / 3.0)), bow(c2, part(2.0 / 3.0)), bow(p, to))
            }
            PathEl::MoveTo(_) | PathEl::ClosePath => return None,
        });
    }
    Some(out)
}

/// Greatest distance from the control points to the chord, which bounds how
/// far the curve itself can stray.
fn cubic_is_straight(
    p0: kurbo::Point,
    p1: kurbo::Point,
    p2: kurbo::Point,
    p3: kurbo::Point,
    tolerance: f64,
) -> bool {
    let chord = Line::new(p0, p3);
    distance_to_line(chord, p1).max(distance_to_line(chord, p2)) <= tolerance
}

fn quad_is_straight(p0: kurbo::Point, c: kurbo::Point, p1: kurbo::Point, tolerance: f64) -> bool {
    distance_to_line(Line::new(p0, p1), c) <= tolerance
}

fn distance_to_line(line: Line, p: kurbo::Point) -> f64 {
    let d = line.p1 - line.p0;
    let len = d.hypot();
    if len < f64::EPSILON {
        return (p - line.p0).hypot();
    }
    // Perpendicular distance via the 2D cross product.
    ((p - line.p0).cross(d) / len).abs()
}

/// Last point emitted so far, for operations that rebuild a path element by
/// element.
fn current_point(path: &BezPath) -> Option<kurbo::Point> {
    path.elements().last().and_then(|el| match el {
        PathEl::MoveTo(p) | PathEl::LineTo(p) | PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => {
            Some(*p)
        }
        PathEl::ClosePath => None,
    })
}

/// Guard against a caller passing a zero, negative or non-finite tolerance.
///
/// Falls back to something scaled to the path rather than a fixed constant, so
/// the result is sensible for both a glyph and a background.
fn sane_tolerance(tolerance: f64, path: &BezPath) -> f64 {
    if tolerance.is_finite() && tolerance > 0.0 {
        return tolerance;
    }
    let bb = path.bounding_box();
    let diagonal = bb.width().hypot(bb.height());
    if diagonal.is_finite() && diagonal > 0.0 {
        (diagonal / 10_000.0).clamp(1e-9, 1.0)
    } else {
        0.05
    }
}

/// Total arc length, useful for motion-path work in Phase 4.
pub fn path_length(path: &BezPath, accuracy: f64) -> f64 {
    let accuracy = sane_tolerance(accuracy, path);
    path.segments().map(|s| s.arclen(accuracy)).sum()
}

/// Point at a fraction along the path, for distributing objects on a motion
/// path.
pub fn point_at_fraction(path: &BezPath, fraction: f64, accuracy: f64) -> Option<kurbo::Point> {
    let segments: Vec<PathSeg> = path.segments().collect();
    if segments.is_empty() {
        return None;
    }
    let accuracy = sane_tolerance(accuracy, path);
    let total: f64 = segments.iter().map(|s| s.arclen(accuracy)).sum();
    if total <= 0.0 {
        return Some(segments[0].eval(0.0));
    }

    let target = (fraction.clamp(0.0, 1.0)) * total;
    let mut walked = 0.0;
    for seg in &segments {
        let len = seg.arclen(accuracy);
        if walked + len >= target {
            let t = seg.inv_arclen(target - walked, accuracy);
            return Some(seg.eval(t));
        }
        walked += len;
    }
    Some(segments[segments.len() - 1].eval(1.0))
}

/// Point **and unit tangent** at a fraction along the path, by arc length.
///
/// The position half is exactly [`point_at_fraction`]; the tangent is the
/// direction of travel there, which motion-path work uses to face an object
/// along its route. Returns `None` only for an empty path. At a cusp or a
/// degenerate control net where the derivative vanishes the tangent falls back
/// to `+x` rather than a zero vector, so a caller can always take `atan2`.
pub fn frame_at_fraction(
    path: &BezPath,
    fraction: f64,
    accuracy: f64,
) -> Option<(Point, kurbo::Vec2)> {
    let segments: Vec<PathSeg> = path.segments().collect();
    if segments.is_empty() {
        return None;
    }
    let accuracy = sane_tolerance(accuracy, path);
    let total: f64 = segments.iter().map(|s| s.arclen(accuracy)).sum();
    if total <= 0.0 {
        return Some((segments[0].eval(0.0), kurbo::Vec2::new(1.0, 0.0)));
    }

    let target = fraction.clamp(0.0, 1.0) * total;
    let mut walked = 0.0;
    for seg in &segments {
        let len = seg.arclen(accuracy);
        if walked + len >= target {
            let t = seg.inv_arclen(target - walked, accuracy);
            return Some((seg.eval(t), seg_tangent(seg, t)));
        }
        walked += len;
    }
    let last = &segments[segments.len() - 1];
    Some((last.eval(1.0), seg_tangent(last, 1.0)))
}

/// Unit tangent of a single segment at parameter `t`.
///
/// Computed from the segment's own derivative rather than a finite difference,
/// so it is exact at the ends. A vanishing derivative (a cusp, or coincident
/// control points) has no direction; we return `+x` there so the result is
/// always a usable unit vector.
fn seg_tangent(seg: &PathSeg, t: f64) -> kurbo::Vec2 {
    let derivative = match seg {
        PathSeg::Line(l) => l.p1 - l.p0,
        PathSeg::Quad(q) => (q.p1 - q.p0) * (2.0 * (1.0 - t)) + (q.p2 - q.p1) * (2.0 * t),
        PathSeg::Cubic(c) => {
            let u = 1.0 - t;
            (c.p1 - c.p0) * (3.0 * u * u)
                + (c.p2 - c.p1) * (6.0 * u * t)
                + (c.p3 - c.p2) * (3.0 * t * t)
        }
    };
    let length = derivative.hypot();
    if length > 1e-12 {
        derivative / length
    } else {
        kurbo::Vec2::new(1.0, 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::{Circle, Point, Rect};

    fn area(p: &BezPath) -> f64 {
        p.area().abs()
    }

    #[test]
    fn outlining_a_stroke_produces_a_fill_of_the_right_area() {
        // A 100-long horizontal line stroked at width 10 encloses ~1000 plus
        // the two round caps (a full circle of radius 5, ~78.5).
        let mut line = BezPath::new();
        line.move_to(Point::new(0.0, 0.0));
        line.line_to(Point::new(100.0, 0.0));

        let outline = outline_stroke(&line, StrokeStyle::new(10.0), 0.01);
        let expected = 1000.0 + std::f64::consts::PI * 25.0;
        assert!(
            (area(&outline) - expected).abs() < 15.0,
            "outline area {} should be near {expected}",
            area(&outline)
        );
    }

    #[test]
    fn outlining_degenerate_input_yields_nothing() {
        assert!(
            outline_stroke(&BezPath::new(), StrokeStyle::new(4.0), 0.01)
                .elements()
                .is_empty()
        );

        let mut line = BezPath::new();
        line.move_to(Point::new(0.0, 0.0));
        line.line_to(Point::new(10.0, 0.0));
        assert!(
            outline_stroke(&line, StrokeStyle::new(0.0), 0.01)
                .elements()
                .is_empty()
        );
    }

    #[test]
    fn dash_path_solid_or_bad_width_returns_the_path_unchanged() {
        let mut line = BezPath::new();
        line.move_to(Point::new(0.0, 0.0));
        line.line_to(Point::new(100.0, 0.0));

        assert_eq!(dash_path(&line, DashPattern::Solid, 4.0), line);
        assert_eq!(dash_path(&line, DashPattern::Dashed, 0.0), line);
        assert_eq!(dash_path(&line, DashPattern::Dashed, -1.0), line);
        assert_eq!(dash_path(&line, DashPattern::Dashed, f64::NAN), line);
        assert!(dash_path(&BezPath::new(), DashPattern::Dashed, 4.0).elements().is_empty());
    }

    /// A 100-long line at width 1: dashed pieces are 3 on / 4 off, a period
    /// of 7, so roughly 100 / 7 ≈ 14.3 "on" pieces of length 3 — the total
    /// drawn length should land near `100 * 3/7`.
    #[test]
    fn dash_path_counts_and_lengths_land_near_the_pattern() {
        let mut line = BezPath::new();
        line.move_to(Point::new(0.0, 0.0));
        line.line_to(Point::new(100.0, 0.0));

        let dashed = dash_path(&line, DashPattern::Dashed, 1.0);
        let drawn = path_length(&dashed, 1e-6);
        let expected = 100.0 * 3.0 / 7.0;
        assert!(
            (drawn - expected).abs() < 2.0,
            "drawn length {drawn} should be near {expected}"
        );

        let pieces = dashed.segments().count();
        assert!(pieces > 10 && pieces < 20, "expected ~14 on-pieces, got {pieces}");
    }

    /// A path shorter than one "on" piece must still show — not vanish into
    /// its own first gap.
    #[test]
    fn dash_path_shows_a_path_shorter_than_one_dash() {
        let mut line = BezPath::new();
        line.move_to(Point::new(0.0, 0.0));
        line.line_to(Point::new(0.5, 0.0));

        let dashed = dash_path(&line, DashPattern::Dashed, 10.0);
        assert!(!dashed.elements().is_empty(), "a short path must still draw something");
        assert!((path_length(&dashed, 1e-6) - 0.5).abs() < 1e-6);
    }

    /// A pathological zoom or a very long thin stroke must not ask for an
    /// unbounded number of pieces: past the cap the pattern widens instead.
    #[test]
    fn dash_path_caps_the_piece_count_on_a_very_long_path() {
        let mut line = BezPath::new();
        line.move_to(Point::new(0.0, 0.0));
        line.line_to(Point::new(1_000_000.0, 0.0));

        let dashed = dash_path(&line, DashPattern::Dotted, 0.01);
        let period = 2.0 * 0.01;
        let pieces_if_uncapped = 1_000_000.0 / period;
        assert!(pieces_if_uncapped > MAX_DASH_PIECES, "the test should need the cap");
        let actual_pieces = dashed.segments().count();
        // Each dot is a moveto+lineto pair collapsed to one or two elements;
        // bound generously rather than pin an exact count.
        assert!(
            (actual_pieces as f64) < MAX_DASH_PIECES * 1.5,
            "piece count {actual_pieces} should have been capped near {MAX_DASH_PIECES}"
        );
    }

    #[test]
    fn frame_along_a_straight_line_marches_evenly_with_a_fixed_tangent() {
        // A 100-long horizontal line: the point at fraction f sits at x = 100f,
        // and the tangent is +x everywhere.
        let mut line = BezPath::new();
        line.move_to(Point::new(0.0, 0.0));
        line.line_to(Point::new(100.0, 0.0));

        for f in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let (p, tan) = frame_at_fraction(&line, f, 1e-6).unwrap();
            assert!((p.x - 100.0 * f).abs() < 1e-6, "x at {f} was {}", p.x);
            assert!(p.y.abs() < 1e-6, "y at {f} was {}", p.y);
            assert!(
                (tan.x - 1.0).abs() < 1e-9 && tan.y.abs() < 1e-9,
                "tangent {tan:?}"
            );
        }
    }

    #[test]
    fn frame_on_a_quarter_circle_stays_tangent_to_the_arc() {
        // A quarter arc of a unit circle centred at the origin, from (1,0) up to
        // (0,1). At any point the tangent is perpendicular to the radius, so
        // tangent · position ~= 0, and the endpoints land where they should.
        let arc = Circle::new(Point::ORIGIN, 1.0)
            .to_path(1e-9)
            .segments()
            .next()
            .map(|s| {
                let mut p = BezPath::new();
                p.move_to(s.eval(0.0));
                if let PathSeg::Cubic(c) = s {
                    p.curve_to(c.p1, c.p2, c.p3);
                }
                p
            })
            .unwrap();

        for f in [0.0, 0.3, 0.6, 1.0] {
            let (p, tan) = frame_at_fraction(&arc, f, 1e-7).unwrap();
            let radial = p.to_vec2().normalize();
            assert!(
                tan.dot(radial).abs() < 1e-3,
                "tangent {tan:?} should be perpendicular to radius {radial:?} at {f}"
            );
        }
        // Endpoints sit on the unit circle, whichever way kurbo wound the arc.
        for f in [0.0, 1.0] {
            let (p, _) = frame_at_fraction(&arc, f, 1e-7).unwrap();
            assert!(
                (p.to_vec2().hypot() - 1.0).abs() < 1e-4,
                "endpoint {p:?} off circle"
            );
        }
    }

    #[test]
    fn frame_on_an_empty_path_is_none() {
        assert!(frame_at_fraction(&BezPath::new(), 0.5, 1e-6).is_none());
    }

    /// Isolates the stroking stage of `expand_fill`, so a bad band is not
    /// mistaken for a bad boolean or a bad refit.
    #[test]
    fn stroking_a_square_boundary_produces_a_sane_band() {
        let sq = Rect::new(0.0, 0.0, 100.0, 100.0).to_path(1e-9);
        let band = outline_stroke(
            &sq,
            StrokeStyle {
                width: 10.0,
                join: Join::Round,
                start_cap: Cap::Butt,
                end_cap: Cap::Butt,
                ..Default::default()
            },
            0.015,
        );
        let bb = band.bounding_box();
        assert!(
            (bb.width() - 110.0).abs() < 0.5 && (bb.height() - 110.0).abs() < 0.5,
            "band around a 100x100 square should be 110x110, got {}x{}",
            bb.width(),
            bb.height()
        );
    }

    /// Regression test for a real failure: refitting a correct `-5..105`
    /// polygon produced a path spanning `-5..1071`. The guard in
    /// `refit_checked` must reject a fit that diverges like that, whatever the
    /// fitter does internally.
    #[test]
    fn refitting_never_makes_a_shape_larger_than_it_was() {
        let sq = Rect::new(0.0, 0.0, 100.0, 100.0).to_path(1e-9);
        let opts = BooleanOptions::for_shape_size(150.0);

        let plain = expand_fill(&sq, 5.0, opts.fast());
        let refitted = expand_fill(&sq, 5.0, opts);

        let a = plain.bounding_box();
        let b = refitted.bounding_box();
        assert!(
            (a.width() - b.width()).abs() < 1.0 && (a.height() - b.height()).abs() < 1.0,
            "refit changed the bounds from {a:?} to {b:?}"
        );
    }

    #[test]
    fn expanding_a_square_grows_it_by_the_right_amount() {
        let sq = Rect::new(0.0, 0.0, 100.0, 100.0).to_path(1e-9);
        let opts = BooleanOptions::for_shape_size(150.0);

        let grown = expand_fill(&sq, 5.0, opts);

        // 110x110 with rounded corners: between the inscribed square and the
        // full square.
        assert!(
            area(&grown) > 100.0 * 100.0,
            "expanding should grow the area, got {}",
            area(&grown)
        );
        assert!(
            area(&grown) > 11_500.0 && area(&grown) < 12_100.0,
            "expected ~12100 minus corner rounding, got {}",
            area(&grown)
        );

        let bb = grown.bounding_box();
        assert!(
            (bb.width() - 110.0).abs() < 0.5,
            "expanded width was {}",
            bb.width()
        );
    }

    #[test]
    fn contracting_a_square_shrinks_it() {
        let sq = Rect::new(0.0, 0.0, 100.0, 100.0).to_path(1e-9);
        let opts = BooleanOptions::for_shape_size(150.0);

        let shrunk = expand_fill(&sq, -5.0, opts);

        assert!(
            area(&shrunk) < 100.0 * 100.0,
            "contracting should reduce the area, got {}",
            area(&shrunk)
        );
        assert!(
            (area(&shrunk) - 8100.0).abs() < 400.0,
            "expected ~8100 (90x90), got {}",
            area(&shrunk)
        );
    }

    #[test]
    fn expanding_by_zero_or_nonsense_leaves_the_path_alone() {
        let sq = Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9);
        let opts = BooleanOptions::default();
        for amount in [0.0, f64::NAN, f64::INFINITY] {
            let r = expand_fill(&sq, amount, opts);
            assert_eq!(
                r.elements(),
                sq.elements(),
                "amount {amount} should be a no-op"
            );
        }
    }

    #[test]
    fn straighten_replaces_nearly_flat_curves_with_lines() {
        let mut path = BezPath::new();
        path.move_to(Point::new(0.0, 0.0));
        // Control points sit almost exactly on the chord.
        path.curve_to(
            Point::new(33.0, 0.01),
            Point::new(66.0, -0.01),
            Point::new(100.0, 0.0),
        );

        let out = straighten(&path, 0.1);
        assert!(
            out.elements()
                .iter()
                .all(|e| !matches!(e, PathEl::CurveTo(..))),
            "a nearly-straight curve should become a line"
        );
    }

    #[test]
    fn straighten_leaves_genuinely_curved_paths_alone() {
        let circle = Circle::new(Point::new(0.0, 0.0), 50.0).to_path(1e-6);
        let out = straighten(&circle, 0.1);
        assert!(
            out.elements()
                .iter()
                .any(|e| matches!(e, PathEl::CurveTo(..))),
            "a circle must not be straightened away"
        );
        assert!(
            (area(&out) - area(&circle)).abs() < 1.0,
            "straightening changed the area of a curved shape"
        );
    }

    #[test]
    fn smoothing_preserves_the_broad_shape() {
        let circle = Circle::new(Point::new(0.0, 0.0), 100.0).to_path(1e-6);
        let smoothed = smooth(&circle, 0.5);
        assert!(
            (area(&smoothed) - area(&circle)).abs() / area(&circle) < 0.05,
            "smoothing changed the area by more than 5%: {} vs {}",
            area(&smoothed),
            area(&circle)
        );
    }

    /// A blob with a wobbly edge, and a thin ring round a hole.
    fn wobbly_blob() -> BezPath {
        let mut blob = BezPath::new();
        for i in 0..=180 {
            let a = f64::from(i) / 180.0 * std::f64::consts::TAU;
            let r = 60.0 + 4.0 * (a * 9.0).sin() + 1.5 * (a * 31.0).sin();
            let p = Point::new(r * a.cos(), r * a.sin());
            if i == 0 { blob.move_to(p) } else { blob.line_to(p) }
        }
        blob.close_path();
        blob
    }

    /// **Every press of Smooth and Straighten does something** to an
    /// outline, as Animate's do, and three of them leave the shape its size.
    #[test]
    fn smoother_and_straighter_go_further_each_press() {
        for (name, op) in [
            ("smoother", smoother as fn(&BezPath, f64) -> BezPath),
            ("straighter", straighter as fn(&BezPath, f64) -> BezPath),
        ] {
            let mut path = wobbly_blob();
            for press in 1..=3 {
                let next = op(&path, 0.5);
                assert!(next != path, "{name}: press {press} changed nothing");
                path = next;
            }
            let ratio = area(&path) / area(&wobbly_blob());
            assert!((0.9..1.05).contains(&ratio), "{name}: area {ratio} of what it was");

            // A ring 6 wide round a hole 100 across is not pulled to nothing.
            let mut ring = Circle::new((0.0, 0.0), 56.0).to_path(0.05);
            ring.extend(Circle::new((0.0, 0.0), 50.0).to_path(0.05).reverse_subpaths());
            let before = ring.area().abs();
            for _ in 0..3 {
                ring = op(&ring, 1.0);
            }
            assert!(ring.area().abs() > before * 0.8, "{name}: the rim went from {before} to {}", ring.area().abs());
        }
    }

    /// **Curvier deepens an arc and keeps its ends**; a straight line has no
    /// bend to grow, and a closed outline is no line at all.
    #[test]
    fn curvier_bows_open_lines_and_leaves_the_rest() {
        let mut arc = BezPath::new();
        arc.move_to(Point::new(0.0, 0.0));
        arc.curve_to(Point::new(30.0, -40.0), Point::new(70.0, -40.0), Point::new(100.0, 0.0));
        let sag = |p: &BezPath| -p.bounding_box().y0;
        let out = curvier(&arc, 0.4);
        assert!(
            (sag(&out) / sag(&arc) - 1.4).abs() < 0.05,
            "40% further from the chord: {} against {}",
            sag(&out),
            sag(&arc)
        );
        let ends = |p: &BezPath| (p.segments().next().unwrap().start(), p.segments().last().unwrap().end());
        assert_eq!(ends(&out), ends(&arc), "the ends stay where they were drawn");

        let mut line = BezPath::new();
        line.move_to(Point::new(0.0, 0.0));
        line.line_to(Point::new(100.0, 50.0));
        assert_eq!(curvier(&line, 0.4), line);

        let circle = Circle::new(Point::new(0.0, 0.0), 20.0).to_path(1e-6);
        assert_eq!(curvier(&circle, 0.4), circle);
        assert!(curvier(&BezPath::new(), 0.4).elements().is_empty());
    }

    #[test]
    fn operations_tolerate_degenerate_tolerances() {
        let circle = Circle::new(Point::new(0.0, 0.0), 20.0).to_path(1e-6);
        for bad in [0.0, -3.0, f64::NAN, f64::INFINITY] {
            assert!(!smooth(&circle, bad).elements().is_empty());
            assert!(!straighten(&circle, bad).elements().is_empty());
            assert!(
                !outline_stroke(&circle, StrokeStyle::new(2.0), bad)
                    .elements()
                    .is_empty()
            );
        }
    }

    #[test]
    fn empty_paths_pass_through_every_operation() {
        let empty = BezPath::new();
        assert!(smooth(&empty, 1.0).elements().is_empty());
        assert!(straighten(&empty, 1.0).elements().is_empty());
        assert!(
            expand_fill(&empty, 5.0, BooleanOptions::default())
                .elements()
                .is_empty()
        );
        assert_eq!(path_length(&empty, 0.01), 0.0);
        assert!(point_at_fraction(&empty, 0.5, 0.01).is_none());
    }

    #[test]
    fn path_length_matches_a_known_perimeter() {
        let sq = Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9);
        assert!(
            (path_length(&sq, 1e-6) - 40.0).abs() < 0.01,
            "square perimeter was {}",
            path_length(&sq, 1e-6)
        );

        let circle = Circle::new(Point::new(0.0, 0.0), 10.0).to_path(1e-9);
        let expected = 2.0 * std::f64::consts::PI * 10.0;
        assert!(
            (path_length(&circle, 1e-6) - expected).abs() < 0.05,
            "circumference was {}",
            path_length(&circle, 1e-6)
        );
    }

    #[test]
    fn point_at_fraction_walks_the_path_evenly() {
        let mut line = BezPath::new();
        line.move_to(Point::new(0.0, 0.0));
        line.line_to(Point::new(100.0, 0.0));

        let quarter = point_at_fraction(&line, 0.25, 1e-6).unwrap();
        assert!((quarter.x - 25.0).abs() < 0.01, "got {quarter:?}");

        // Out-of-range fractions clamp rather than panicking.
        assert!((point_at_fraction(&line, -1.0, 1e-6).unwrap().x - 0.0).abs() < 0.01);
        assert!((point_at_fraction(&line, 5.0, 1e-6).unwrap().x - 100.0).abs() < 0.01);
    }
}

/// **Split a path into its separate pieces**, keeping every hole with the
/// piece it belongs to.
///
/// A boolean difference — an eraser stroke through the middle of a shape —
/// returns *one* path holding two disconnected contours. That is one object as
/// far as everything downstream is concerned, so the two halves stay welded
/// together: click either and you select both, drag one and the other follows.
/// Animate splits them, and so should we.
///
/// # Why it is not simply "one subpath, one piece"
///
/// A ring is two contours: its outside and the hole inside it. Splitting by
/// subpath would turn the hole into a solid disc sitting on top of its own
/// ring. So a contour is a *hole* when it lies inside an odd number of others,
/// and it belongs to the smallest contour containing it — which is exactly the
/// even-odd nesting rule a filled path is drawn with, applied to the question
/// of what belongs with what.
pub fn split_disjoint(path: &BezPath) -> Vec<BezPath> {
    let contours = subpaths(path);
    if contours.len() < 2 {
        return if contours.is_empty() {
            Vec::new()
        } else {
            vec![path.clone()]
        };
    }

    // A point actually on each contour, to ask what contains it. The start
    // point is on the boundary of its own contour, which a winding test is
    // ambiguous about, so a point just inside is used instead: the midpoint of
    // the contour's own bounding box is inside it for every shape a brush or
    // an eraser makes, and where it is not the contour simply keeps its own
    // nesting depth of zero and stands alone — which is the safe answer.
    let probes: Vec<Point> = contours
        .iter()
        .map(|c| interior_point(c).unwrap_or_else(|| c.bounding_box().center()))
        .collect();

    // How many *other* contours contain each one.
    let depth: Vec<usize> = probes
        .iter()
        .enumerate()
        .map(|(i, probe)| {
            contours
                .iter()
                .enumerate()
                .filter(|(j, other)| *j != i && other.winding(*probe) != 0)
                .count()
        })
        .collect();

    // Each hole joins the smallest contour that contains it.
    let mut pieces: Vec<BezPath> = Vec::new();
    let mut owner: Vec<Option<usize>> = vec![None; contours.len()];
    let mut outers: Vec<usize> = Vec::new();
    for i in 0..contours.len() {
        if depth[i] % 2 == 0 {
            owner[i] = Some(outers.len());
            outers.push(i);
        }
    }
    for i in 0..contours.len() {
        if depth[i] % 2 == 0 {
            continue;
        }
        let smallest = outers
            .iter()
            .filter(|o| contours[**o].winding(probes[i]) != 0)
            .min_by(|a, b| {
                area_of(&contours[**a])
                    .partial_cmp(&area_of(&contours[**b]))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .copied();
        // A hole with nothing around it cannot be a hole; it stands alone
        // rather than being thrown away.
        owner[i] = match smallest {
            Some(o) => owner[o],
            None => {
                let slot = outers.len();
                outers.push(i);
                Some(slot)
            }
        };
    }

    pieces.resize(outers.len(), BezPath::new());
    for (i, contour) in contours.iter().enumerate() {
        if let Some(slot) = owner[i]
            && let Some(piece) = pieces.get_mut(slot)
        {
            piece.extend(contour.iter());
        }
    }
    pieces.retain(|p| !p.elements().is_empty());
    pieces
}

/// A region's outline in straight edges, and those edges with their boxes.
///
/// Fine enough for the region's own width (twice its area over its perimeter,
/// for a rub) rather than by a fixed distance: a rub made zoomed far in, or
/// brought into a shape drawn at a large scale, can be a hundredth of a unit
/// across.
fn straight_outline(region: &BezPath) -> (BezPath, Vec<(Line, kurbo::Rect)>) {
    let bounds = region.bounding_box();
    let size = bounds.width().hypot(bounds.height());
    let perimeter = path_length(region, (size * 1e-3).max(1e-12));
    let width = if perimeter > 0.0 { 2.0 * region.area().abs() / perimeter } else { 0.0 };
    let tolerance = (width * 0.01).clamp((size * 1e-7).max(1e-12), (size * 1e-2).max(1e-12));
    let mut flat = BezPath::new();
    kurbo::flatten(region.iter(), tolerance, |el| flat.push(el));
    let edges = flat
        .segments()
        .filter_map(|s| match s {
            PathSeg::Line(l) => Some((l, kurbo::Rect::from_points(l.p0, l.p1))),
            _ => None,
        })
        .collect();
    (flat, edges)
}

fn boxes_overlap(a: kurbo::Rect, b: kurbo::Rect) -> bool {
    a.x0 <= b.x1 && b.x0 <= a.x1 && a.y0 <= b.y1 && b.y0 <= a.y1
}

/// One stretch of a line between two crossings.
struct LineSpan {
    seg: usize,
    t0: f64,
    t1: f64,
    in_region: bool,
    in_reach: bool,
}

/// **A line, cut where a region covers it.**
///
/// None when `region` does not cover any of the line; else what is left of it,
/// one open path per run (empty when all of it was covered).
///
/// `region` is the rub. `reach` is the rub grown by half the line's width: the
/// line is drawn with round ends, so it stops at `reach` and its round end meets
/// the edge of the rub. Only a stretch of `reach` that also meets `region` cuts,
/// so a rub that grazes the side of a thick line does not cut it through.
pub fn cut_line(path: &BezPath, region: &BezPath, reach: &BezPath) -> Option<Vec<BezPath>> {
    let region_box = region.bounding_box();
    let reach_box = reach.bounding_box();
    let (region, region_lines) = straight_outline(region);
    let (reach, reach_lines) = straight_outline(reach);

    let mut out: Vec<BezPath> = Vec::new();
    let mut any_cut = false;
    for sub in subpaths(path) {
        let segs: Vec<PathSeg> = sub.segments().collect();
        if segs.is_empty() {
            continue;
        }
        let first = match sub.elements().first() {
            Some(PathEl::MoveTo(p)) => *p,
            _ => segs[0].start(),
        };
        let closed = sub.elements().iter().any(|e| matches!(e, PathEl::ClosePath))
            || segs.last().is_some_and(|s| (s.end() - first).hypot() < 1e-9);

        // Split every segment at its crossings with the two outlines.
        let mut spans: Vec<LineSpan> = Vec::new();
        for (si, seg) in segs.iter().enumerate() {
            let seg_box = kurbo::ParamCurveExtrema::bounding_box(seg);
            let mut ts: Vec<f64> = vec![0.0, 1.0];
            for (line, lbox) in region_lines.iter().chain(reach_lines.iter()) {
                if !boxes_overlap(seg_box, *lbox) {
                    continue;
                }
                for hit in seg.intersect_line(*line) {
                    ts.push(hit.segment_t.clamp(0.0, 1.0));
                }
            }
            ts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            for pair in ts.windows(2) {
                let (t0, t1) = (pair[0], pair[1]);
                if t1 - t0 < 1e-9 {
                    continue;
                }
                let mid = seg.eval((t0 + t1) * 0.5);
                let in_region = region_box.contains(mid) && region.winding(mid) != 0;
                let in_reach =
                    in_region || (reach_box.contains(mid) && reach.winding(mid) != 0);
                spans.push(LineSpan { seg: si, t0, t1, in_region, in_reach });
            }
        }
        let n = spans.len();
        if n == 0 {
            out.push(sub);
            continue;
        }

        // Stretches of reach; one that meets the rub itself is cut.
        let mut group: Vec<Option<usize>> = vec![None; n];
        let mut groups = 0usize;
        for i in 0..n {
            if spans[i].in_reach {
                if i > 0 && spans[i - 1].in_reach {
                    group[i] = group[i - 1];
                } else {
                    group[i] = Some(groups);
                    groups += 1;
                }
            }
        }
        if closed && n > 1 && spans[0].in_reach && spans[n - 1].in_reach && group[0] != group[n - 1] {
            let last = group[n - 1];
            let first_group = group[0];
            for g in group.iter_mut() {
                if *g == last {
                    *g = first_group;
                }
            }
        }
        let mut group_cut = vec![false; groups];
        for i in 0..n {
            if let (Some(g), true) = (group[i], spans[i].in_region) {
                group_cut[g] = true;
            }
        }
        let kept: Vec<bool> = (0..n)
            .map(|i| !group[i].is_some_and(|g| group_cut[g]))
            .collect();
        if kept.iter().all(|k| *k) {
            out.push(sub);
            continue;
        }
        any_cut = true;

        // Runs of kept spans; in a closed line the end and the start are one run.
        let mut runs: Vec<Vec<usize>> = Vec::new();
        for i in 0..n {
            if !kept[i] {
                continue;
            }
            if i > 0 && kept[i - 1] {
                if let Some(run) = runs.last_mut() {
                    run.push(i);
                }
            } else {
                runs.push(vec![i]);
            }
        }
        if closed && runs.len() > 1 && kept[0] && kept[n - 1] {
            let head = runs.remove(0);
            if let Some(tail) = runs.last_mut() {
                tail.extend(head);
            }
        }
        for run in runs {
            // Spans of one segment that follow on are not worth a node.
            let mut parts: Vec<(usize, f64, f64)> = Vec::new();
            for &i in &run {
                let span = &spans[i];
                match parts.last_mut() {
                    Some(last) if last.0 == span.seg && last.2 == span.t0 => last.2 = span.t1,
                    _ => parts.push((span.seg, span.t0, span.t1)),
                }
            }
            let mut piece = BezPath::new();
            for (k, (si, t0, t1)) in parts.into_iter().enumerate() {
                let seg = &segs[si];
                if k == 0 {
                    piece.move_to(seg.eval(t0));
                }
                let part = if t0 == 0.0 && t1 == 1.0 { *seg } else { seg.subsegment(t0..t1) };
                push_seg(&mut piece, part);
            }
            out.push(piece);
        }
    }
    if any_cut { Some(out) } else { None }
}

/// **A line without the piece of it at `at`** — what Animate's Faucet takes
/// with one click. A piece runs from one corner, crossing or end of the line to
/// the next, so one side of a rectangle goes and the other three stay, and a
/// line drawn across another goes as far as the crossing.
///
/// `others` are lines of other objects that divide this one where they cross or
/// touch it; `reach` is how near counts as touching. `None` when `path` has no
/// line in it; empty when the piece was all there was.
pub fn without_piece_at(path: &BezPath, at: Point, others: &[BezPath], reach: f64) -> Option<BezPath> {
    /// A turn sharper than this, between two segments, is a corner.
    const CORNER_DEGREES: f64 = 20.0;
    let subs: Vec<Vec<PathSeg>> = subpaths(path).iter().map(|s| s.segments().collect()).collect();
    let mut nearest: Option<(f64, usize, f64)> = None;
    for (k, segs) in subs.iter().enumerate() {
        for (i, seg) in segs.iter().enumerate() {
            let hit = kurbo::ParamCurveNearest::nearest(seg, at, 1e-6);
            if nearest.is_none_or(|(d, _, _)| hit.distance_sq < d) {
                nearest = Some((hit.distance_sq, k, i as f64 + hit.t));
            }
        }
    }
    let (_, which, clicked) = nearest?;
    let segs = &subs[which];
    let n = segs.len();
    let closed = (segs[n - 1].end() - segs[0].start()).hypot() < 1e-9;

    // Where the line is divided, as segment number plus how far along it.
    let mut breaks: Vec<f64> = Vec::new();
    let turns = |a: &PathSeg, b: &PathSeg| {
        let (a, b) = (a.eval(1.0) - a.eval(0.98), b.eval(0.02) - b.eval(0.0));
        a.hypot() > 1e-12 && b.hypot() > 1e-12 && a.cross(b).atan2(a.dot(b)).abs().to_degrees() > CORNER_DEGREES
    };
    for i in 1..n {
        if turns(&segs[i - 1], &segs[i]) {
            breaks.push(i as f64);
        }
    }
    if closed && turns(&segs[n - 1], &segs[0]) {
        breaks.push(0.0);
    }
    let mut divide = |other: &PathSeg, neighbour: Option<usize>| {
        let mut lines = Vec::new();
        let mut from = other.start();
        kurbo::flatten(kurbo::Shape::path_elements(other, 0.05), 0.05, |el| {
            if let PathEl::LineTo(p) = el {
                lines.push(Line::new(from, p));
                from = p;
            }
        });
        let own_box = kurbo::ParamCurveExtrema::bounding_box(other).inflate(reach, reach);
        for (i, seg) in segs.iter().enumerate() {
            // The segments either side of it meet it at their shared end, which
            // is a corner or nothing.
            if let Some(j) = neighbour
                && (i == j || i + 1 == j || j + 1 == i || (closed && i.abs_diff(j) == n - 1))
            {
                continue;
            }
            if !boxes_overlap(kurbo::ParamCurveExtrema::bounding_box(seg), own_box) {
                continue;
            }
            for line in &lines {
                breaks.extend(seg.intersect_line(*line).iter().map(|h| i as f64 + h.segment_t.clamp(0.0, 1.0)));
            }
            for end in [other.start(), other.end()] {
                let hit = kurbo::ParamCurveNearest::nearest(seg, end, 1e-6);
                if neighbour.is_none() && hit.distance_sq <= reach * reach {
                    breaks.push(i as f64 + hit.t);
                }
            }
        }
    };
    for (k, other) in subs.iter().enumerate() {
        for (j, seg) in other.iter().enumerate() {
            divide(seg, (k == which).then_some(j));
        }
    }
    for other in others {
        for seg in other.segments() {
            divide(&seg, None);
        }
    }

    // The clicked piece runs `from`..`to`; what is kept of this subpath is the
    // stretch after it and the one before it, which in a closed line are one.
    let end = n as f64;
    let before = breaks.iter().copied().filter(|b| *b <= clicked).fold(f64::NAN, f64::max);
    let after = breaks.iter().copied().filter(|b| *b > clicked).fold(f64::NAN, f64::min);
    let kept: Vec<Vec<(f64, f64)>> = if closed {
        if breaks.is_empty() {
            Vec::new()
        } else {
            let last = breaks.iter().copied().fold(f64::NAN, f64::max);
            let first = breaks.iter().copied().fold(f64::NAN, f64::min);
            match (before.is_nan(), after.is_nan()) {
                // The piece runs over the join.
                (true, _) => vec![vec![(first, last)]],
                (_, true) => vec![vec![(first, last)]],
                _ => vec![vec![(after, end), (0.0, before)]],
            }
        }
    } else {
        let from = if before.is_nan() { 0.0 } else { before };
        let to = if after.is_nan() { end } else { after };
        vec![vec![(0.0, from)], vec![(to, end)]]
    };

    let mut out = BezPath::new();
    for (k, sub) in subpaths(path).iter().enumerate() {
        if k != which {
            out.extend(sub.iter());
            continue;
        }
        for run in &kept {
            let mut started = false;
            for &(from, to) in run {
                for (i, seg) in segs.iter().enumerate() {
                    let (t0, t1) = ((from - i as f64).clamp(0.0, 1.0), (to - i as f64).clamp(0.0, 1.0));
                    // A sliver left by a crossing found twice is nothing.
                    if t1 - t0 < 1e-6 {
                        continue;
                    }
                    let part = if t0 == 0.0 && t1 == 1.0 { *seg } else { seg.subsegment(t0..t1) };
                    if !started {
                        out.move_to(part.start());
                        started = true;
                    }
                    push_seg(&mut out, part);
                }
            }
        }
    }
    Some(out)
}

fn push_seg(path: &mut BezPath, seg: PathSeg) {
    match seg {
        PathSeg::Line(l) => path.line_to(l.p1),
        PathSeg::Quad(q) => path.quad_to(q.p1, q.p2),
        PathSeg::Cubic(c) => path.curve_to(c.p1, c.p2, c.p3),
    }
}

/// **Does this path run the wrong way round?**
///
/// # The bug this exists for
///
/// A silhouette here is built by *concatenating* the paths that were drawn and
/// filling the result non-zero. That merges overlapping paths for a fraction of
/// the cost of a real union — but only while they all turn the same way. Two
/// wound in opposite directions cancel where they overlap under the non-zero
/// rule, and the union comes out with a **hole punched in it exactly at the
/// intersection**.
///
/// Drawn artwork is full of opposite windings: nothing about a path says which
/// way round it should go, and an importer emits whatever the source file had.
/// A character with a limb per layer therefore lit up along every joint — the
/// shading had a gap at each overlap, and a gap in the shading is a highlight.
///
/// # Why this is asked of a whole path and not of each contour
///
/// A hole is a contour deliberately wound *against* the one that contains it —
/// the inside of a letter O, the gap between an arm and a body. Turning every
/// contour the same way would seal every one of those. The sign of the path's
/// **total** area follows its outer contour, so reversing the whole path when
/// it is negative — with [`BezPath::reverse_subpaths`], which flips all of them
/// together — leaves the holes exactly as deep as they were and only changes
/// which way the outside runs. Ask this per drawn path, then concatenate.
///
/// Costs a walk over the segments and nothing else; a path that is already the
/// right way round is never copied.
pub fn turns_backwards(path: &BezPath) -> bool {
    use kurbo::ParamCurveArea as _;
    let area: f64 = kurbo::segments(path.elements().iter().copied())
        .map(|segment| segment.signed_area())
        .sum();
    area < 0.0
}

/// The path, wound so it merges with anything else [`turns_backwards`] has been
/// asked about. Holes kept. See that function for why this exists.
pub fn wound_forward(path: &BezPath) -> std::borrow::Cow<'_, BezPath> {
    if turns_backwards(path) {
        std::borrow::Cow::Owned(path.reverse_subpaths())
    } else {
        std::borrow::Cow::Borrowed(path)
    }
}

/// The subpaths of a path, each as a path of its own.
fn subpaths(path: &BezPath) -> Vec<BezPath> {
    let mut out: Vec<BezPath> = Vec::new();
    for element in path.elements() {
        if matches!(element, PathEl::MoveTo(_)) {
            out.push(BezPath::new());
        }
        if let Some(current) = out.last_mut() {
            current.push(*element);
        }
    }
    out.retain(|c| c.segments().count() > 0);
    out
}

fn area_of(contour: &BezPath) -> f64 {
    contour.area().abs()
}

/// A point inside a closed contour.
///
/// Cast a horizontal ray across the middle of the contour's box and take the
/// midpoint of the first span that is actually inside it. Sampling rather than
/// solving: a handful of probes settles it for the shapes this is used on, and
/// a contour it cannot find a point in falls back to its own centre.
fn interior_point(contour: &BezPath) -> Option<Point> {
    let bounds = contour.bounding_box();
    if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
        return None;
    }
    // Several heights, so a crescent whose middle row misses the shape is
    // still found.
    for row in [0.5, 0.35, 0.65, 0.2, 0.8] {
        let y = bounds.y0 + bounds.height() * row;
        let mut previous: Option<f64> = None;
        for step in 0..=64 {
            let x = bounds.x0 + bounds.width() * (step as f64 / 64.0);
            let inside = contour.winding(Point::new(x, y)) != 0;
            match (inside, previous) {
                (true, Some(start)) => return Some(Point::new((start + x) / 2.0, y)),
                (true, None) => previous = Some(x),
                (false, _) => previous = None,
            }
        }
    }
    None
}

#[cfg(test)]
mod split_tests {
    use super::*;
    use crate::boolean::{BoolOp, BooleanOptions, boolean};
    use kurbo::Rect;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> BezPath {
        Rect::new(x0, y0, x1, y1).to_path(1e-9)
    }

    /// **The eraser's case.** A bar cut through the middle leaves two pieces,
    /// and they must be two shapes — one object holding both means clicking
    /// either selects both and dragging one drags the other.
    #[test]
    fn a_shape_cut_in_two_splits_into_two_pieces() {
        let bar = rect(0.0, 0.0, 100.0, 20.0);
        let cutter = rect(45.0, -10.0, 55.0, 30.0);
        let cut = boolean(&bar, &cutter, BoolOp::Difference, BooleanOptions::default());

        let pieces = split_disjoint(&cut);
        assert_eq!(pieces.len(), 2, "a bar cut through the middle is two bars");
        let mut widths: Vec<f64> = pieces.iter().map(|p| p.bounding_box().width()).collect();
        widths.sort_by(f64::total_cmp);
        for width in widths {
            assert!(
                width > 40.0 && width < 50.0,
                "each piece should be one side of the cut, got {width}"
            );
        }
    }

    /// **A hole stays with its ring.** Splitting by subpath alone would turn
    /// the hole into a solid disc sitting on top of the ring it was cut from.
    #[test]
    fn a_ring_stays_one_piece_with_its_hole() {
        let ring = boolean(
            &rect(0.0, 0.0, 100.0, 100.0),
            &rect(30.0, 30.0, 70.0, 70.0),
            BoolOp::Difference,
            BooleanOptions::default(),
        );
        let pieces = split_disjoint(&ring);
        assert_eq!(pieces.len(), 1, "a ring is one piece: {}", pieces.len());

        // And it is still a ring — the middle is still empty.
        assert_eq!(
            pieces[0].winding(Point::new(50.0, 50.0)),
            0,
            "the hole was filled in"
        );
        assert_ne!(pieces[0].winding(Point::new(10.0, 50.0)), 0);
    }

    /// Two rings side by side are two pieces, each keeping its own hole —
    /// the case that catches a splitter that hands every hole to the first
    /// outer contour it finds.
    #[test]
    fn two_rings_keep_one_hole_each() {
        let opts = BooleanOptions::default();
        let left = boolean(
            &rect(0.0, 0.0, 100.0, 100.0),
            &rect(30.0, 30.0, 70.0, 70.0),
            BoolOp::Difference,
            opts,
        );
        let right = boolean(
            &rect(200.0, 0.0, 300.0, 100.0),
            &rect(230.0, 30.0, 270.0, 70.0),
            BoolOp::Difference,
            opts,
        );
        let mut both = left.clone();
        both.extend(right.iter());

        let pieces = split_disjoint(&both);
        assert_eq!(pieces.len(), 2);
        for piece in &pieces {
            let centre = piece.bounding_box().center();
            assert_eq!(
                piece.winding(centre),
                0,
                "each ring should keep its own hole"
            );
        }
    }

    /// An undivided shape comes back as itself, and nothing comes back as
    /// nothing — the two cases the eraser hits most often.
    #[test]
    fn a_whole_shape_and_an_empty_one_survive_splitting() {
        let solid = rect(0.0, 0.0, 10.0, 10.0);
        let pieces = split_disjoint(&solid);
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].bounding_box(), solid.bounding_box());

        assert!(split_disjoint(&BezPath::new()).is_empty());
    }
}

#[cfg(test)]
mod winding_tests {
    use super::*;
    use kurbo::Shape as _;

    fn box_path(x0: f64, y0: f64, x1: f64, y1: f64, forward: bool) -> BezPath {
        let pts = if forward {
            [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
        } else {
            [(x0, y0), (x0, y1), (x1, y1), (x1, y0)]
        };
        let mut path = BezPath::new();
        path.move_to(pts[0]);
        for p in &pts[1..] {
            path.line_to(*p);
        }
        path.close_path();
        path
    }

    /// Concatenating two paths of the same winding is a union; concatenating
    /// two of opposite winding is a union with a hole in the overlap.
    fn concatenated(a: &BezPath, b: &BezPath) -> BezPath {
        let mut out = BezPath::new();
        for path in [a, b] {
            for element in wound_forward(path).elements() {
                out.push(*element);
            }
        }
        out
    }

    /// **The bug, as a winding number.** Two overlapping paths wound opposite
    /// ways cancel under the non-zero rule, so the point in the middle of the
    /// overlap is *outside* the concatenation — a hole exactly where they meet.
    /// That hole is the gap in a figure's shading at its joints.
    #[test]
    fn opposed_paths_cancel_where_they_overlap() {
        let (left, right) = (
            box_path(0.0, 0.0, 100.0, 100.0, true),
            box_path(50.0, 0.0, 150.0, 100.0, false),
        );
        let overlap = Point::new(75.0, 50.0);

        let mut naive = left.clone();
        naive.extend(right.iter());
        assert_eq!(
            naive.winding(overlap),
            0,
            "this no longer cancels, so the test has nothing to catch"
        );

        let wound = concatenated(&left, &right);
        assert_ne!(wound.winding(overlap), 0, "the overlap is still a hole");
        for point in [Point::new(25.0, 50.0), Point::new(125.0, 50.0)] {
            assert_ne!(wound.winding(point), 0, "{point:?} fell out of the union");
        }
        assert_eq!(wound.winding(Point::new(-10.0, 50.0)), 0, "grew outwards");
    }

    /// **A path's own holes are not touched.**
    ///
    /// A hole is a contour deliberately wound against the one containing it —
    /// the inside of a letter O, the gap between an arm and a body. Winding
    /// every *contour* the same way would seal every one of them, which is why
    /// this is asked of a whole path: reversing it flips all its contours
    /// together and leaves their relative winding alone.
    #[test]
    fn a_hole_survives_being_wound_forward() {
        for outer_forward in [true, false] {
            let mut ring = box_path(0.0, 0.0, 100.0, 100.0, outer_forward);
            ring.extend(box_path(25.0, 25.0, 75.0, 75.0, !outer_forward).iter());
            assert_eq!(ring.winding(Point::new(50.0, 50.0)), 0, "no hole to keep");

            let wound = wound_forward(&ring);
            assert_eq!(
                wound.winding(Point::new(50.0, 50.0)),
                0,
                "the hole was filled in"
            );
            assert_ne!(wound.winding(Point::new(10.0, 50.0)), 0, "the ring went");
            assert!(!turns_backwards(&wound), "it still runs the wrong way");
        }
    }

    /// A path already the right way round is handed straight back, uncopied.
    #[test]
    fn a_path_that_already_agrees_is_left_alone() {
        let path = box_path(0.0, 0.0, 100.0, 100.0, true);
        assert!(!turns_backwards(&path));
        assert!(matches!(
            wound_forward(&path),
            std::borrow::Cow::Borrowed(_)
        ));
    }

    /// An empty path has no direction and must not be called backwards.
    #[test]
    fn an_empty_path_is_not_backwards() {
        assert!(!turns_backwards(&BezPath::new()));
    }

    /// **Strokes drawn across each other, fused into one thin shape**, as
    /// most of a film's ink is: Smooth and Straighten work on its sides and
    /// leave every tip where it was (user 2026-12-25: "Smooth, Straighten or
    /// Curvier is not working"). They were held to a quarter of the ink's
    /// width, which on a thin brush changed nothing to be seen.
    #[test]
    fn fused_thin_strokes_smooth_and_straighten() {
        let shaky = |from: Point, to: Point| {
            let samples: Vec<crate::StrokeSample> = (0..=200)
                .map(|i| {
                    let t = f64::from(i) / 200.0;
                    let across = (to - from).turn_90() / (to - from).hypot();
                    let p = from.lerp(to, t) + across * (1.5 * (t * 50.0).sin());
                    crate::StrokeSample::new(p, t * 0.5)
                })
                .collect();
            let profile = crate::BrushProfile { width: 2.5, response: crate::WidthResponse::Uniform, smoothing: 0.0, ..Default::default() };
            crate::BrushSpine::new(samples, profile).outline()
        };
        let cross = crate::boolean(&shaky(Point::new(0.0, 0.0), Point::new(300.0, 120.0)), &shaky(Point::new(40.0, 150.0), Point::new(260.0, -30.0)), crate::BoolOp::Union, Default::default());
        assert!(crate::FillSpine::from_outline(&cross).is_none(), "not one stroke any more");
        // The ink's wobble: how much further its outline runs than it need.
        let round = |p: &BezPath| p.perimeter(0.01);
        let (length, area) = (round(&cross), cross.area().abs());
        let clean = 2.0 * (Point::new(300.0, 120.0).to_vec2().hypot() + (Point::new(260.0, -30.0) - Point::new(40.0, 150.0)).hypot());
        for (what, press) in [("Smooth", smoother as fn(&BezPath, f64) -> BezPath), ("Straighten", straighter)] {
            let mut now = cross.clone();
            for _ in 0..3 {
                now = press(&now, 0.5);
            }
            assert!(round(&now) - clean < (length - clean) * 0.5, "{what}: {:.1} from {length:.1}, clean {clean:.1}", round(&now));
            assert!((now.area().abs() / area - 1.0).abs() < 0.1, "{what} keeps the ink's weight");
            let (a, b) = (cross.bounding_box(), now.bounding_box());
            for (was, is) in [(a.x0, b.x0), (a.y0, b.y0), (a.x1, b.x1), (a.y1, b.y1)] {
                assert!((was - is).abs() < 3.0, "{what} keeps the tips: {a:?} and {b:?}");
            }
        }
    }

    /// A shaky hand-drawn line through `corners`, `width` wide.
    fn shaky_ink(corners: &[(f64, f64)], width: f64) -> BezPath {
        let mut samples = Vec::new();
        let mut far = 0.0;
        for pair in corners.windows(2) {
            let (a, b) = (Point::from(pair[0]), Point::from(pair[1]));
            let steps = (a.distance(b) / 2.0).ceil() as usize;
            let aside = (b - a).normalize().turn_90();
            for i in 0..=steps {
                let p = a.lerp(b, i as f64 / steps as f64);
                let shake = 0.8 * (far / 17.0_f64).sin() + 0.5 * (far / 7.0_f64).cos();
                samples.push(crate::StrokeSample::new(p + aside * shake, far * 0.002));
                far += a.distance(b) / steps as f64;
            }
        }
        crate::BrushSpine::new(samples, crate::BrushProfile { width, ..Default::default() }).outline()
    }

    /// How much of `a` or `b` lies farther than `reach` from the other.
    fn farthest_from(now: &BezPath, was: &BezPath) -> f64 {
        let was: Vec<Point> = flat_subpaths(was).into_iter().flat_map(|(p, c)| resample_run(&p, c, 0.5)).collect();
        flat_subpaths(now)
            .into_iter()
            .flat_map(|(p, c)| resample_run(&p, c, 0.5))
            .map(|p| was.iter().map(|q| p.distance(*q)).fold(f64::MAX, f64::min))
            .fold(0.0, f64::max)
    }

    /// **Lines run together keep their ink when straightened or smoothed**
    /// (user 2026-12-25: Straighten on a car's windscreen left torn black
    /// spikes). A closed frame drawn in one go whose end runs past its start,
    /// a frame with another line from side to side, and a long line with a
    /// tail near one end: press after press there is as much ink as before,
    /// and none of it anywhere near no line.
    #[test]
    fn lines_run_together_keep_their_ink() {
        let join = |a: &BezPath, b: &BezPath| crate::boolean(a, b, crate::BoolOp::Union, BooleanOptions::default());
        let frame = shaky_ink(&[(0.0, 0.0), (320.0, 6.0), (380.0, 140.0), (-50.0, 136.0), (1.0, -8.0)], 2.2);
        let crossed = join(&frame, &shaky_ink(&[(-30.0, 70.0), (356.0, 74.0)], 2.2));
        let long = shaky_ink(&[(60.0, 0.0), (0.0, 130.0), (390.0, 134.0), (330.0, 10.0)], 2.2);
        let tail = join(&long, &shaky_ink(&[(389.0, 132.0), (366.0, 139.0)], 2.2));
        for (name, drawn) in [("frame", frame), ("crossed", crossed), ("tail", tail)] {
            assert!(is_ink_lines(&drawn), "{name}");
            for straight in [true, false] {
                let mut now = drawn.clone();
                for press in 1..=5 {
                    now = match (straight, crate::FillSpine::from_outline(&now)) {
                        (true, Some(f)) => f.straighter(0.5),
                        (true, None) => straighter(&now, 0.5),
                        (false, Some(f)) => f.smoother(0.5),
                        (false, None) => smoother(&now, 0.5),
                    };
                    let (ink, far) = (now.area().abs() / drawn.area().abs(), farthest_from(&now, &drawn));
                    assert!((if straight { 0.93 } else { 0.8 }..1.07).contains(&ink), "{name} straight {straight} press {press}: {ink:.2} of the ink");
                    assert!(far < if straight { 5.0 } else { 8.0 + 4.0 * f64::from(press) }, "{name} straight {straight} press {press}: ink {far:.1} from any line");
                }
                assert!(now != drawn, "{name} straight {straight}");
            }
        }
        assert!(!is_ink_lines(&kurbo::Circle::new((0.0, 0.0), 50.0).to_path(0.1)));
    }
}
