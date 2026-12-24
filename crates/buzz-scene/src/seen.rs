//! **What can be seen of a picture**: the outline of the pixels that are there.
//!
//! A picture is a fill poured into a rectangle, so its outline is the
//! rectangle. For a cut-out — a tree, a pot, a person with nothing round them —
//! that is not what anybody means by its shape: a glow, a filter's shadow and a
//! lamp's shadow all came out as a box (2026-12-24, found against Animate's own
//! picture of the same chart). They ask here instead.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use buzz_geom::{Affine, BezPath, BoolOp, BooleanOptions, PathEl, Point, Rect, Shape as _};

use crate::{ImageAsset, ImageFill, Paint, ShapeData};

/// The visible part of one picture.
#[derive(Debug)]
struct Seen {
    /// In the unit square a fill's transform starts from. Holes turn the other
    /// way.
    outline: BezPath,
    /// How solid it is inside, `0.0` to `1.0`.
    solid: f64,
}

/// Cells along the longer side a picture is read at. Enough for a shadow's
/// edge; the pixels themselves are drawn from the picture.
const CELLS: u32 = 320;

/// `None` for a picture with nothing see-through in it.
fn seen(asset: &ImageAsset) -> Option<Arc<Seen>> {
    type Kept = Mutex<HashMap<u64, Option<Arc<Seen>>>>;
    static KEPT: OnceLock<Kept> = OnceLock::new();
    let kept = KEPT.get_or_init(Kept::default);
    let lock = || kept.lock().unwrap_or_else(|broken| broken.into_inner());
    if let Some(found) = lock().get(&asset.blob_id()) {
        return found.clone();
    }
    let read = read(asset).map(Arc::new);
    let mut held = lock();
    // Painting on a picture makes a new one at every stroke.
    if held.len() >= 512 {
        held.clear();
    }
    held.insert(asset.blob_id(), read.clone());
    read
}

fn read(asset: &ImageAsset) -> Option<Seen> {
    let (width, height) = (asset.width as usize, asset.height as usize);
    if width == 0 || height == 0 || asset.pixels.len() < width * height * 4 {
        return None;
    }
    let across = |side: u32| (side.min((side * CELLS).div_ceil(asset.width.max(asset.height)).max(1))) as usize;
    let (w, h) = (across(asset.width), across(asset.height));
    // One cell of nothing all round, so an outline always closes.
    let (gw, gh) = (w + 2, h + 2);
    let mut grid = vec![0.0f32; gw * gh];
    let alpha = |x: usize, y: usize| f32::from(asset.pixels[(y * width + x) * 4 + 3]);
    let (mut most, mut least) = (0.0f32, 255.0f32);
    for cy in 0..h {
        for cx in 0..w {
            let (x0, x1) = (cx * width / w, ((cx + 1) * width / w).max(cx * width / w + 1));
            let (y0, y1) = (cy * height / h, ((cy + 1) * height / h).max(cy * height / h + 1));
            let (sx, sy) = (((x1 - x0) / 4).max(1), ((y1 - y0) / 4).max(1));
            let (mut sum, mut n) = (0.0f32, 0.0f32);
            for y in (y0..y1).step_by(sy) {
                for x in (x0..x1).step_by(sx) {
                    let a = alpha(x, y);
                    least = least.min(a);
                    sum += a;
                    n += 1.0;
                }
            }
            let mean = sum / n;
            most = most.max(mean);
            grid[(cy + 1) * gw + cx + 1] = mean;
        }
    }
    if least >= 250.0 {
        return None;
    }
    if most < 1.0 {
        return Some(Seen { outline: BezPath::new(), solid: 0.0 });
    }
    let level = most * 0.5;
    let (mut inside, mut count) = (0.0f64, 0.0f64);
    for &v in grid.iter().filter(|v| **v >= level) {
        inside += f64::from(v);
        count += 1.0;
    }
    let mut outline = BezPath::new();
    let unit = |p: Point| Point::new((p.x - 0.5) / w as f64, (p.y - 0.5) / h as f64);
    for line in outlines(&grid, gw, gh, level) {
        let line = thin(&line, 0.2);
        if line.len() < 3 {
            continue;
        }
        outline.move_to(unit(line[0]));
        for p in &line[1..] {
            outline.line_to(unit(*p));
        }
        outline.close_path();
    }
    Some(Seen { outline, solid: (inside / count.max(1.0) / 255.0).min(1.0) })
}

/// The closed lines along which `grid` passes `level`, in cells, with what is
/// above it always on the same hand. The border must be below.
fn outlines(grid: &[f32], w: usize, h: usize, level: f32) -> Vec<Vec<Point>> {
    let at = |x: usize, y: usize| grid[y * w + x];
    // Each crossing sits on one side of the squares between cell middles: a
    // level one from (x, y) to the right, or an upright one downwards.
    let key = |x: usize, y: usize, upright: bool| (y * w + x) * 2 + usize::from(upright);
    let place = |k: usize| {
        let (x, y) = ((k / 2) % w, (k / 2) / w);
        let (a, b) = if k % 2 == 0 { (at(x, y), at(x + 1, y)) } else { (at(x, y), at(x, y + 1)) };
        let t = f64::from(((level - a) / (b - a)).clamp(0.0, 1.0));
        if k % 2 == 0 { Point::new(x as f64 + t, y as f64) } else { Point::new(x as f64, y as f64 + t) }
    };
    let mut next: HashMap<usize, usize> = HashMap::new();
    for y in 0..h - 1 {
        for x in 0..w - 1 {
            let corners = [at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)];
            let bits = corners.iter().enumerate().fold(0u8, |b, (i, v)| b | (u8::from(*v >= level) << i));
            let (top, right, bottom, left) = (key(x, y, false), key(x + 1, y, true), key(x, y + 1, false), key(x, y, true));
            let mut go = |from: usize, to: usize| {
                next.insert(from, to);
            };
            // Above the level on the right of the way it goes.
            match bits {
                0b0001 => go(top, left),
                0b0010 => go(right, top),
                0b0011 => go(right, left),
                0b0100 => go(bottom, right),
                0b0101 => {
                    go(top, left);
                    go(bottom, right);
                }
                0b0110 => go(bottom, top),
                0b0111 => go(bottom, left),
                0b1000 => go(left, bottom),
                0b1001 => go(top, bottom),
                0b1010 => {
                    go(right, top);
                    go(left, bottom);
                }
                0b1011 => go(right, bottom),
                0b1100 => go(left, right),
                0b1101 => go(top, right),
                0b1110 => go(left, top),
                _ => {}
            }
        }
    }
    let mut starts: Vec<usize> = next.keys().copied().collect();
    starts.sort_unstable();
    let mut out = Vec::new();
    for start in starts {
        let mut line = Vec::new();
        let mut here = start;
        while let Some(to) = next.remove(&here) {
            line.push(place(here));
            here = to;
        }
        if line.len() >= 3 {
            out.push(line);
        }
    }
    out
}

/// A closed line without the points that say nothing: none kept is further
/// than `off` from what it was.
fn thin(line: &[Point], off: f64) -> Vec<Point> {
    if line.len() < 4 {
        return line.to_vec();
    }
    // Two far corners split the ring into two open lines.
    let far = (0..line.len())
        .max_by(|a, b| line[*a].distance_squared(line[0]).total_cmp(&line[*b].distance_squared(line[0])))
        .unwrap_or(0);
    let mut keep = vec![false; line.len() + 1];
    (keep[0], keep[far], keep[line.len()]) = (true, true, true);
    let p = |i: usize| line[i % line.len()];
    let mut todo = vec![(0, far), (far, line.len())];
    while let Some((a, b)) = todo.pop() {
        let (pa, along) = (p(a), p(b) - p(a));
        let long = along.hypot();
        let worst = (a + 1..b)
            .map(|i| {
                let d = p(i) - pa;
                (i, if long < 1e-9 { d.hypot() } else { (d.cross(along) / long).abs() })
            })
            .max_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((i, d)) = worst
            && d > off
        {
            keep[i] = true;
            todo.extend([(a, i), (i, b)]);
        }
    }
    (0..line.len()).filter(|i| keep[*i]).map(p).collect()
}

/// What `path` and `outline` share, worked out once for the two of them.
fn cut(path: &BezPath, outline: &BezPath) -> BezPath {
    use std::hash::{Hash, Hasher};
    static KEPT: OnceLock<Mutex<HashMap<u64, Arc<BezPath>>>> = OnceLock::new();
    let mut key = std::collections::hash_map::DefaultHasher::new();
    for el in path.elements().iter().chain(outline.elements()) {
        let (kind, points) = match el {
            PathEl::MoveTo(p) => (0u8, [Some(*p), None, None]),
            PathEl::LineTo(p) => (1, [Some(*p), None, None]),
            PathEl::QuadTo(a, p) => (2, [Some(*a), Some(*p), None]),
            PathEl::CurveTo(a, b, p) => (3, [Some(*a), Some(*b), Some(*p)]),
            PathEl::ClosePath => (4, [None; 3]),
        };
        kind.hash(&mut key);
        for p in points.into_iter().flatten() {
            (p.x.to_bits(), p.y.to_bits()).hash(&mut key);
        }
    }
    let key = key.finish();
    let kept = KEPT.get_or_init(Mutex::default);
    let lock = || kept.lock().unwrap_or_else(|broken| broken.into_inner());
    if let Some(found) = lock().get(&key) {
        return (**found).clone();
    }
    let both = buzz_geom::boolean(path, outline, BoolOp::Intersect, BooleanOptions::default());
    let mut held = lock();
    if held.len() >= 512 {
        held.clear();
    }
    held.insert(key, Arc::new(both.clone()));
    both
}

impl ImageFill {
    /// The outline of what can be seen of the picture, in the space the fill is
    /// in, and how solid it is inside. `None` when all of it can be seen, or it
    /// is a texture repeated over a shape.
    pub fn visible_outline(&self) -> Option<(BezPath, f64)> {
        if self.tile {
            return None;
        }
        let seen = seen(&self.asset)?;
        Some((self.transform * seen.outline.clone(), seen.solid))
    }
}

impl ShapeData {
    /// **The shape its fill makes to the eye**: its own path, unless it is
    /// filled with a cut-out picture, which is the shape of what is in it.
    pub fn seen_path(&self) -> Cow<'_, BezPath> {
        let Some(Paint::Image(fill)) = self.fill.as_ref().map(|f| &f.paint) else {
            return Cow::Borrowed(&self.path);
        };
        let Some((outline, _)) = fill.visible_outline() else {
            return Cow::Borrowed(&self.path);
        };
        if outline.elements().is_empty() || holds_all(&self.path, &outline) {
            return Cow::Owned(outline);
        }
        // A picture cut to a shape of its own. One of many points was cut round
        // what is in the picture already, and is ten milliseconds to cut again.
        if self.path.elements().len() > 160 {
            return Cow::Borrowed(&self.path);
        }
        Cow::Owned(cut(&self.path, &outline))
    }
}

/// Is `path` a plain four-sided frame with all of `inner` in it?
fn holds_all(path: &BezPath, inner: &BezPath) -> bool {
    let corners: Vec<Point> = path
        .elements()
        .iter()
        .filter_map(|el| match el {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => Some(Some(*p)),
            PathEl::ClosePath => None,
            _ => Some(None),
        })
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default();
    if !(4..=5).contains(&corners.len()) || (corners.len() == 5 && corners[0].distance(corners[4]) > 1e-6) {
        return false;
    }
    // A slanted frame is asked in its own two directions.
    let (o, u, v) = (corners[0], corners[1] - corners[0], corners[3] - corners[0]);
    if (corners[2] - (o + u + v)).hypot() > 1e-3 * (u.hypot() + v.hypot()) || u.cross(v).abs() < 1e-9 {
        return false;
    }
    let to_unit = Affine::new([u.x, u.y, v.x, v.y, o.x, o.y]).inverse();
    let b: Rect = (to_unit * inner.clone()).bounding_box();
    b.x0 > -0.01 && b.y0 > -0.01 && b.x1 < 1.01 && b.y1 < 1.01
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FillSpec, ImageId};

    fn picture(w: u32, h: u32, alpha: impl Fn(f64, f64) -> u8) -> Arc<ImageAsset> {
        let mut pixels = Vec::new();
        for y in 0..h {
            for x in 0..w {
                pixels.extend([200, 100, 50, alpha(f64::from(x) + 0.5, f64::from(y) + 0.5)]);
            }
        }
        Arc::new(ImageAsset::from_pixels(ImageId(7), "p", w, h, Arc::new(pixels)))
    }

    fn poured(asset: &Arc<ImageAsset>, rect: Rect, path: BezPath) -> ShapeData {
        let mut shape = ShapeData::filled(path, peniko::Color::BLACK);
        shape.fill = Some(FillSpec { paint: Paint::Image(Box::new(ImageFill::new(Arc::clone(asset), rect))), ..FillSpec::solid(peniko::Color::BLACK) });
        shape
    }

    #[test]
    fn a_whole_picture_is_its_frame() {
        let rect = Rect::new(10.0, 10.0, 110.0, 60.0);
        let shape = poured(&picture(40, 20, |_, _| 255), rect, rect.to_path(0.1));
        assert!(matches!(shape.seen_path(), Cow::Borrowed(_)));
    }

    /// A round thing on nothing is round, wherever and however big it is put.
    #[test]
    fn a_cut_out_is_the_shape_of_what_is_in_it() {
        for size in [64u32, 900] {
            let r = f64::from(size) * 0.3;
            let c = f64::from(size) * 0.5;
            let disc = picture(size, size, |x, y| if (x - c).hypot(y - c) < r { 255 } else { 0 });
            let rect = Rect::new(100.0, 50.0, 300.0, 250.0);
            let shape = poured(&disc, rect, rect.to_path(0.1));
            let seen = shape.seen_path();
            let b = seen.bounding_box();
            assert!((b.x0 - 140.0).abs() < 2.5 && (b.x1 - 260.0).abs() < 2.5, "{size}: {b:?}");
            let area = std::f64::consts::PI * 60.0 * 60.0;
            assert!((seen.area().abs() - area).abs() < area * 0.03, "{size}: {} for {area}", seen.area());
            assert!(seen.elements().len() < 400, "{}", seen.elements().len());
        }
    }

    #[test]
    fn a_hole_in_a_cut_out_is_a_hole() {
        let ring = picture(100, 100, |x, y| if (15.0..40.0).contains(&(x - 50.0).hypot(y - 50.0)) { 255 } else { 0 });
        let rect = Rect::new(0.0, 0.0, 100.0, 100.0);
        let shape = poured(&ring, rect, rect.to_path(0.1));
        let seen = shape.seen_path();
        assert_eq!(seen.winding(Point::new(50.0, 50.0)), 0);
        assert_ne!(seen.winding(Point::new(80.0, 50.0)), 0);
    }

    #[test]
    fn a_picture_cut_to_a_shape_keeps_the_cut() {
        let disc = picture(100, 100, |x, y| if (x - 50.0).hypot(y - 50.0) < 40.0 { 255 } else { 0 });
        let left = Rect::new(0.0, 0.0, 50.0, 100.0);
        let shape = poured(&disc, Rect::new(0.0, 0.0, 100.0, 100.0), left.to_path(0.1));
        let b = shape.seen_path().bounding_box();
        assert!((b.x0 - 10.0).abs() < 1.5 && (b.x1 - 50.0).abs() < 0.5, "{b:?}");
    }

    /// A shape of many points round a cut-out is that cut-out already.
    #[test]
    fn a_detailed_shape_is_taken_as_it_is() {
        let disc = picture(100, 100, |x, y| if (x - 50.0).hypot(y - 50.0) < 40.0 { 255 } else { 0 });
        let mut path = BezPath::new();
        for i in 0..300 {
            let a = f64::from(i) / 300.0 * std::f64::consts::TAU;
            let p = Point::new(50.0 + 41.0 * a.cos(), 50.0 + 41.0 * a.sin());
            if i == 0 { path.move_to(p) } else { path.line_to(p) }
        }
        path.close_path();
        assert!(matches!(poured(&disc, Rect::new(0.0, 0.0, 100.0, 100.0), path).seen_path(), Cow::Borrowed(_)));
    }

    #[test]
    fn an_empty_picture_shows_nothing_and_a_faint_one_says_how_faint() {
        let rect = Rect::new(0.0, 0.0, 10.0, 10.0);
        let nothing = poured(&picture(10, 10, |_, _| 0), rect, rect.to_path(0.1));
        assert!(nothing.seen_path().elements().is_empty());
        let mist = ImageFill::new(picture(10, 10, |_, _| 51), rect);
        let (outline, solid) = mist.visible_outline().unwrap();
        assert!((solid - 0.2).abs() < 0.01 && (outline.area().abs() - 100.0).abs() < 2.0, "{solid} {}", outline.area());
    }
}
