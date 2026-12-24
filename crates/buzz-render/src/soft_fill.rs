//! **A blurred picture or gradient**, as Animate blurs one.
//!
//! A blur is drawn as a soft stack of the shape's outline, in one colour. For a
//! flat fill that is the whole of it. A photograph has no one colour: blurred,
//! it came out as a flat patch of its average, and so did every gradient
//! (2026-12-24, found against Animate's picture of the same chart). Those are
//! painted small on the CPU, blurred there, and drawn as a picture.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use buzz_fx::Quality;
use buzz_geom::{Affine, BezPath, FillMode, PathEl, Point, Rect, Shape as _};
use rayon::prelude::*;

use buzz_scene::{FillSpec, GradientKind, GradientSpread, ImageAsset, ImageFill, Paint, ShapeData};

/// Longest side and most pixels of a blurred copy.
const MAX_SIDE: f64 = 2048.0;
const MAX_PIXELS: f64 = 3_000_000.0;
/// Copies are forgotten, all together, past this many bytes.
const MAX_CACHE_BYTES: usize = 256 * 1024 * 1024;

/// `path` filled with `fill` and blurred by `radius`, all in the path's own
/// space, as a picture in a frame. `None` when there is nothing to see.
pub fn blurred(path: &BezPath, fill: &FillSpec, radius: (f64, f64), quality: Quality) -> Option<ShapeData> {
    let shape = path.bounding_box();
    let sound = |v: f64| v.is_finite() && v.abs() < 1e7;
    if !(sound(shape.x0) && sound(shape.y0) && sound(shape.x1) && sound(shape.y1)) || shape.width() <= 0.0 || shape.height() <= 0.0 {
        return None;
    }
    let key = key_of(path, fill, radius, quality);
    type Kept = Mutex<(HashMap<u64, (Rect, Arc<ImageAsset>)>, usize)>;
    static KEPT: OnceLock<Kept> = OnceLock::new();
    let kept = KEPT.get_or_init(Kept::default);
    let lock = || kept.lock().unwrap_or_else(|broken| broken.into_inner());
    let hit = lock().0.get(&key).cloned();
    let (frame, asset) = hit.unwrap_or_else(|| {
        let made = make(path, shape, fill, radius, quality);
        let mut held = lock();
        let bytes = made.1.pixels.len();
        if held.1 + bytes > MAX_CACHE_BYTES {
            *held = Default::default();
        }
        held.1 += bytes;
        held.0.insert(key, made.clone());
        made
    });
    Some(ShapeData {
        path: frame.to_path(1e-9),
        fill: Some(FillSpec { paint: Paint::Image(Box::new(ImageFill::new(asset, frame))), ..fill.clone() }),
        stroke: None,
        blend: Default::default(),
    })
}

fn make(path: &BezPath, shape: Rect, fill: &FillSpec, radius: (f64, f64), quality: Quality) -> (Rect, Arc<ImageAsset>) {
    let (rx, ry) = (radius.0.max(0.0), radius.1.max(0.0));
    let frame = shape.inflate(rx * quality.reach(), ry * quality.reach());
    // Fine enough for the blur, and no finer than the picture is.
    let grain = match &fill.paint {
        Paint::Image(i) => {
            let [a, b, c, d, ..] = i.transform.as_coeffs();
            (a.hypot(b) / f64::from(i.asset.width.max(1)), c.hypot(d) / f64::from(i.asset.height.max(1)))
        }
        _ => (0.0, 0.0),
    };
    let texel = |r: f64, side: f64, grain: f64| {
        let wanted = if r > 0.0 { (r / 6.0).min(side / 24.0) } else { side / 1024.0 };
        wanted.max(grain).max(side / MAX_SIDE).max(1e-6)
    };
    let mut tx = texel(rx, frame.width(), grain.0);
    let mut ty = texel(ry, frame.height(), grain.1);
    let many = frame.width() / tx * (frame.height() / ty);
    if many > MAX_PIXELS {
        let by = (many / MAX_PIXELS).sqrt();
        (tx, ty) = (tx * by, ty * by);
    }
    let w = (frame.width() / tx).ceil().clamp(1.0, MAX_SIDE) as usize;
    let h = (frame.height() / ty).ceil().clamp(1.0, MAX_SIDE) as usize;
    let (tx, ty) = (frame.width() / w as f64, frame.height() / h as f64);

    let to_cells = Affine::scale_non_uniform(1.0 / tx, 1.0 / ty) * Affine::translate(-frame.origin().to_vec2());
    let cover = coverage(&(to_cells * path.clone()), w, h, fill.rule);
    let mut px = vec![[0.0f32; 4]; w * h];
    let painter = Painter::new(&fill.paint, (tx, ty));
    px.par_chunks_exact_mut(w).enumerate().for_each(|(y, row)| {
        for (x, cell) in row.iter_mut().enumerate() {
            let share = cover[y * w + x];
            if share > 0.0 {
                let c = painter.at(Point::new(frame.x0 + (x as f64 + 0.5) * tx, frame.y0 + (y as f64 + 0.5) * ty));
                *cell = c.map(|v| v * share);
            }
        }
    });
    let passes = match quality {
        Quality::Low => 1,
        Quality::Medium => 2,
        Quality::High => 3,
    };
    for _ in 0..passes {
        average(&mut px, w, rx / tx);
        px = turned(&px, w, h);
        average(&mut px, h, ry / ty);
        px = turned(&px, h, w);
    }
    let byte = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    let pixels: Vec<[u8; 4]> = px
        .par_iter()
        .map(|[r, g, b, a]| {
            let undo = if *a > 1e-4 { 1.0 / a } else { 0.0 };
            [byte(r * undo), byte(g * undo), byte(b * undo), byte(a * 255.0)]
        })
        .collect();
    let made = ImageAsset::from_pixels(buzz_scene::ImageId(0), "blurred", w as u32, h as u32, Arc::new(pixels.concat()));
    (frame, Arc::new(made))
}

/// What a paint is at a point: colour by how solid it is, in 255ths, and how
/// solid that is.
enum Painter<'a> {
    Ramp { colours: Vec<[f32; 4]>, inverse: Affine, kind: GradientKind, spread: GradientSpread, focal: f64 },
    Picture { fill: &'a ImageFill, inverse: Affine, samples: Vec<(f64, f64)> },
    Flat([f32; 4]),
}

fn weighed(c: peniko::Color) -> [f32; 4] {
    let [r, g, b, a] = c.components;
    [r * a * 255.0, g * a * 255.0, b * a * 255.0, a]
}

impl<'a> Painter<'a> {
    fn new(paint: &'a Paint, (tx, ty): (f64, f64)) -> Self {
        match paint {
            Paint::Solid(c) => Self::Flat(weighed(*c)),
            Paint::Gradient(g) if g.transform.determinant().abs() > 1e-12 => Self::Ramp {
                colours: (0..=255).map(|i| weighed(g.sample(f64::from(i) / 255.0))).collect(),
                inverse: g.transform.inverse(),
                kind: g.kind,
                spread: g.spread,
                focal: g.focal.clamp(-0.98, 0.98),
            },
            Paint::Image(i) if i.transform.determinant().abs() > 1e-12 && i.asset.width > 0 && i.asset.height > 0 => {
                let inverse = Affine::scale_non_uniform(f64::from(i.asset.width), f64::from(i.asset.height)) * i.transform.inverse();
                // Every pixel under a cell has its say, up to a point.
                let [a, b, c, d, ..] = inverse.as_coeffs();
                let across = |v: f64| v.ceil().clamp(1.0, 4.0) as usize;
                let (nx, ny) = (across(a.hypot(b) * tx - 0.01), across(c.hypot(d) * ty - 0.01));
                let samples = (0..nx * ny)
                    .map(|k| (((k % nx) as f64 + 0.5) / nx as f64 - 0.5, ((k / nx) as f64 + 0.5) / ny as f64 - 0.5))
                    .map(|(x, y)| (x * tx, y * ty))
                    .collect();
                Self::Picture { fill: i, inverse, samples }
            }
            _ => Self::Flat(weighed(paint.color())),
        }
    }

    fn at(&self, p: Point) -> [f32; 4] {
        match self {
            Self::Flat(c) => *c,
            Self::Ramp { colours, inverse, kind, spread, focal } => {
                let u = *inverse * p;
                let t = match kind {
                    GradientKind::Linear => (u.x + 1.0) * 0.5,
                    // From the hot spot through the point to the rim.
                    GradientKind::Radial => {
                        let (dx, dy) = (u.x - focal, u.y);
                        let long = dx * dx + dy * dy;
                        if long < 1e-18 {
                            0.0
                        } else {
                            let half = dx * focal;
                            let rim = (-half + (half * half + long * (1.0 - focal * focal)).sqrt()) / long;
                            1.0 / rim.max(1e-9)
                        }
                    }
                };
                let t = match spread {
                    GradientSpread::Pad => t,
                    GradientSpread::Repeat => t.rem_euclid(1.0),
                    GradientSpread::Reflect => 1.0 - (t.rem_euclid(2.0) - 1.0).abs(),
                };
                colours[(t.clamp(0.0, 1.0) * 255.0).round() as usize]
            }
            Self::Picture { fill, inverse, samples } => {
                let asset = &fill.asset;
                let (w, h) = (i64::from(asset.width), i64::from(asset.height));
                let mut sum = [0.0f32; 4];
                for (dx, dy) in samples {
                    let q = *inverse * Point::new(p.x + dx, p.y + dy);
                    let (x, y) = (q.x.floor() as i64, q.y.floor() as i64);
                    let (x, y) = if fill.tile { (x.rem_euclid(w), y.rem_euclid(h)) } else { (x.clamp(0, w - 1), y.clamp(0, h - 1)) };
                    let [r, g, b, a] = asset.pixel(x, y);
                    let a = f32::from(a) / 255.0;
                    for (s, v) in sum.iter_mut().zip([f32::from(r) * a, f32::from(g) * a, f32::from(b) * a, a]) {
                        *s += v;
                    }
                }
                sum.map(|v| v / samples.len() as f32)
            }
        }
    }
}

/// How much of each cell `path` covers.
fn coverage(path: &BezPath, w: usize, h: usize, rule: FillMode) -> Vec<f32> {
    const LINES: usize = 4;
    let rows = h * LINES;
    let mut crossings: Vec<Vec<(f64, i32)>> = vec![Vec::new(); rows];
    let mut edge = |a: Point, b: Point| {
        let (top, bottom, way) = if a.y <= b.y { (a, b, 1) } else { (b, a, -1) };
        let row = |y: f64| (y * LINES as f64 - 0.5).ceil().clamp(0.0, rows as f64) as usize;
        for r in row(top.y)..row(bottom.y) {
            let y = (r as f64 + 0.5) / LINES as f64;
            crossings[r].push((top.x + (bottom.x - top.x) * (y - top.y) / (bottom.y - top.y), way));
        }
    };
    let (mut start, mut here) = (Point::ORIGIN, Point::ORIGIN);
    kurbo::flatten(path.elements().iter().copied(), 0.1, |el| match el {
        PathEl::MoveTo(p) => {
            edge(here, start);
            (start, here) = (p, p);
        }
        PathEl::LineTo(p) => {
            edge(here, p);
            here = p;
        }
        PathEl::ClosePath => {
            edge(here, start);
            here = start;
        }
        _ => {}
    });
    edge(here, start);
    let mut out = vec![0.0f32; w * h];
    for (r, line) in crossings.iter_mut().enumerate() {
        line.sort_by(|a, b| a.0.total_cmp(&b.0));
        let row = &mut out[(r / LINES) * w..][..w];
        let mut wound = 0;
        for pair in 0..line.len().saturating_sub(1) {
            wound += line[pair].1;
            let within = match rule {
                FillMode::NonZero => wound != 0,
                FillMode::EvenOdd => pair % 2 == 0,
            };
            if !within {
                continue;
            }
            let (x0, x1) = (line[pair].0.clamp(0.0, w as f64), line[pair + 1].0.clamp(0.0, w as f64));
            for x in x0.floor() as usize..(x1.ceil() as usize).min(w) {
                let share = x1.min(x as f64 + 1.0) - x0.max(x as f64);
                row[x] += share.max(0.0) as f32 / LINES as f32;
            }
        }
    }
    out.iter_mut().for_each(|v| *v = v.min(1.0));
    out
}

/// Each cell the plain average of the `wide` cells about it, along each row,
/// with nothing beyond the ends.
fn average(px: &mut [[f32; 4]], w: usize, wide: f64) {
    if wide < 1e-3 {
        return;
    }
    px.par_chunks_exact_mut(w).for_each_init(|| vec![[0.0f64; 4]; w + 1], |upto, row| {
        for x in 0..w {
            for c in 0..4 {
                upto[x + 1][c] = upto[x][c] + f64::from(row[x][c]);
            }
        }
        let sum = |at: f64, c: usize| {
            let at = at.clamp(0.0, w as f64);
            let i = (at as usize).min(w - 1);
            upto[i][c] + (upto[i + 1][c] - upto[i][c]) * (at - i as f64)
        };
        for (x, cell) in row.iter_mut().enumerate() {
            let middle = x as f64 + 0.5;
            for (c, v) in cell.iter_mut().enumerate() {
                *v = ((sum(middle + wide * 0.5, c) - sum(middle - wide * 0.5, c)) / wide) as f32;
            }
        }
    });
}

/// Rows for columns.
fn turned(px: &[[f32; 4]], w: usize, h: usize) -> Vec<[f32; 4]> {
    let mut out = vec![[0.0; 4]; w * h];
    out.par_chunks_exact_mut(h).enumerate().for_each(|(x, column)| {
        for (y, cell) in column.iter_mut().enumerate() {
            *cell = px[y * w + x];
        }
    });
    out
}

fn key_of(path: &BezPath, fill: &FillSpec, radius: (f64, f64), quality: Quality) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let point = |p: Point, h: &mut std::collections::hash_map::DefaultHasher| (p.x.to_bits(), p.y.to_bits()).hash(h);
    for el in path.elements() {
        std::mem::discriminant(el).hash(&mut h);
        match el {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => point(*p, &mut h),
            PathEl::QuadTo(a, p) => [*a, *p].map(|p| point(p, &mut h)).len().hash(&mut h),
            PathEl::CurveTo(a, b, p) => [*a, *b, *p].map(|p| point(p, &mut h)).len().hash(&mut h),
            PathEl::ClosePath => {}
        }
    }
    // A blur that is being tweened changes by hundredths; that is not seen.
    [radius.0, radius.1].map(|r| (r * 50.0).round() as i64).hash(&mut h);
    (quality.bands(), fill.rule == FillMode::EvenOdd).hash(&mut h);
    let placed = |t: Affine, h: &mut std::collections::hash_map::DefaultHasher| t.as_coeffs().map(f64::to_bits).hash(h);
    match &fill.paint {
        Paint::Image(i) => {
            (i.asset.blob_id(), i.tile).hash(&mut h);
            placed(i.transform, &mut h);
        }
        Paint::Gradient(g) => {
            for s in g.stops() {
                s.offset.to_bits().hash(&mut h);
                s.color.components.map(f32::to_bits).hash(&mut h);
            }
            (g.kind == GradientKind::Linear, g.spread as u8, g.focal.to_bits()).hash(&mut h);
            placed(g.transform, &mut h);
        }
        Paint::Solid(c) => c.components.map(f32::to_bits).hash(&mut h),
    }
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_is_the_share_of_each_cell() {
        let half = Rect::new(1.5, 1.0, 3.0, 2.5).to_path(1e-9);
        let c = coverage(&half, 4, 4, FillMode::NonZero);
        let at = |x: usize, y: usize| c[y * 4 + x];
        assert_eq!((at(0, 1), at(1, 1), at(2, 1), at(3, 1)), (0.0, 0.5, 1.0, 0.0));
        assert_eq!((at(2, 0), at(2, 2), at(2, 3)), (0.0, 0.5, 0.0));
        // A hole wound the same way counts only under the even-odd rule.
        let mut holed = Rect::new(0.0, 0.0, 4.0, 4.0).to_path(1e-9);
        holed.extend(Rect::new(1.0, 1.0, 3.0, 3.0).to_path(1e-9));
        assert_eq!(coverage(&holed, 4, 4, FillMode::NonZero)[5], 1.0);
        assert_eq!(coverage(&holed, 4, 4, FillMode::EvenOdd)[5], 0.0);
    }

    #[test]
    fn an_average_keeps_what_is_there() {
        let mut px = vec![[0.0f32; 4]; 40];
        px[20] = [100.0, 0.0, 0.0, 1.0];
        average(&mut px, 40, 5.5);
        let total: f32 = px.iter().map(|p| p[3]).sum();
        assert!((total - 1.0).abs() < 1e-4, "{total}");
        assert!(px[14][3] == 0.0 && px[18][3] > 0.18 && px[23][3] > 0.0);
    }

    /// `cargo test --release -p buzz-render --lib blurring_a_big_picture -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn blurring_a_big_picture_costs() {
        let pixels: Vec<u8> = (0..1920 * 1080 * 4).map(|i| if i % 4 == 3 { 255 } else { (i / 977 % 251) as u8 }).collect();
        let asset = Arc::new(ImageAsset::from_pixels(buzz_scene::ImageId(1), "big", 1920, 1080, Arc::new(pixels)));
        let frame = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let fill = FillSpec { paint: Paint::Image(Box::new(ImageFill::new(asset, frame))), ..FillSpec::solid(peniko::Color::WHITE) };
        for r in [2.0, 6.0, 12.0, 30.0] {
            let at = std::time::Instant::now();
            assert!(blurred(&frame.to_path(1e-9), &fill, (r, r), Quality::Medium).is_some());
            println!("blur {r}: {:?}", at.elapsed());
        }
    }
}
