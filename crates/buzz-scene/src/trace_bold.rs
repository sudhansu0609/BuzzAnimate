//! **Bold outlines** (`docs/TRACE_PICTURE_PLAN.md` T15): thick dark outlines
//! like the FLA files (`ghonsaar2.fla`, `ghonsaar5.fla`; measured in T15a).
//!
//! The FLAs outline object silhouettes and major edges in black, about 3 px
//! at 1920 px wide (1-1.5 px for detail), and leave flat shading bands inside
//! a wall or the ground without a line. A traced picture gets the same: its
//! ink as strokes of that weight, plus a stroke where two neighbouring colour
//! regions differ by more than the outline contrast ([`edge_strokes`], and
//! `trace::build_outline_strokes` for a trace in progress). Small closed
//! loops (beads, bulbs) get none, thin or short lines get the detail weight.

use crate::object::{Paint, ShapeData};
use crate::trace::{TraceOptions, srgb_to_lab};
use buzz_geom::{Affine, Point, Rect};
use peniko::Color;
use std::collections::HashMap;

/// The FLAs' outline weight, in pixels of a picture 1920 px wide (T15a).
pub const BOLD_WEIGHT_PX: f64 = 3.0;
/// ... and the detail weight, as a share of it (the FLAs' p10 of 1 px).
const DETAIL_SHARE: f64 = 0.5;

/// The line colour of the FLAs.
pub fn bold_colour() -> Color {
    Color::from_rgb8(0, 0, 0)
}

/// The bold weight for a picture whose long edge is `long_edge` px.
pub fn bold_width(long_edge: f64) -> f64 {
    BOLD_WEIGHT_PX * long_edge.max(1.0) / 1920.0
}

/// Trace Bold draws its lines at this share of [`bold_width`] (the user, 2026-11-14: the FLA weight
/// was too heavy on traced backgrounds). Even Lines keeps the full weight.
pub const TRACE_BOLD_SHARE: f64 = 0.6;

/// The thin weight for detail.
pub fn detail_width(width: f64) -> f64 {
    width * DETAIL_SHARE
}

/// A line this long (picture px) at weight `width` is worth drawing, and at
/// which weight: `None` for a speck of a loop or a stub, the detail weight for a
/// short one, else `width`.
pub fn edge_width(length: f64, closed: bool, width: f64) -> Option<f64> {
    let (drop_below, detail_below) = if closed { (12.0, 25.0) } else { (3.0, 10.0) };
    if length < drop_below * width {
        None
    } else if length < detail_below * width {
        Some(detail_width(width))
    } else {
        Some(width)
    }
}

/// A region thinner than this (2 x area / perimeter, px) is a thin thing (a
/// garland string, a pole) whose edges get the detail weight.
pub fn is_thin_limit(width: f64) -> f64 {
    4.0 * width
}

/// The length of a path, in its own units.
/// A closed subpath counts its closing edge (back to where it started) too.
pub fn path_length(path: &buzz_geom::BezPath) -> f64 {
    let mut length = 0.0;
    let mut last: Option<Point> = None;
    let mut start: Option<Point> = None;
    kurbo::flatten(path.iter(), 0.5, |el| match el {
        kurbo::PathEl::MoveTo(p) => {
            last = Some(p);
            start = Some(p);
        }
        kurbo::PathEl::LineTo(p) => {
            if let Some(l) = last {
                length += (p - l).hypot();
            }
            last = Some(p);
        }
        kurbo::PathEl::ClosePath => {
            if let (Some(l), Some(s)) = (last, start) {
                length += (s - l).hypot();
            }
            last = start;
        }
        _ => {}
    });
    length
}

/// Fill `shape` (non-zero winding) into `labels` at `scale` from `origin`.
fn fill_shape(labels: &mut [u16], w: usize, h: usize, origin: Point, scale: f64, shape: &ShapeData, label: u16) {
    let to_raster = Affine::scale(scale) * Affine::translate((-origin.x, -origin.y));
    let path = to_raster * shape.path.clone();
    let bbox = kurbo::Shape::bounding_box(&path);
    let (y0, y1) = ((bbox.y0.floor().max(0.0)) as usize, (bbox.y1.ceil().min(h as f64)) as usize);
    if y1 <= y0 {
        return;
    }
    // Crossings per row: (x, winding direction).
    let mut rows: Vec<Vec<(f64, i32)>> = vec![Vec::new(); y1 - y0];
    let mut start = Point::ORIGIN;
    let mut last = Point::ORIGIN;
    let mut edge = |a: Point, b: Point| {
        if (a.y - b.y).abs() < 1e-12 {
            return;
        }
        let (lo, hi, dir) = if a.y < b.y { (a, b, 1) } else { (b, a, -1) };
        let first = ((lo.y - 0.5).ceil().max(y0 as f64)) as usize;
        let mut y = first;
        while (y as f64 + 0.5) < hi.y && y < y1 {
            let t = ((y as f64 + 0.5) - lo.y) / (hi.y - lo.y);
            rows[y - y0].push((lo.x + (hi.x - lo.x) * t, dir));
            y += 1;
        }
    };
    kurbo::flatten(path.iter(), 0.25, |el| match el {
        kurbo::PathEl::MoveTo(p) => {
            if last != start {
                edge(last, start);
            }
            start = p;
            last = p;
        }
        kurbo::PathEl::LineTo(p) => {
            edge(last, p);
            last = p;
        }
        kurbo::PathEl::ClosePath => {
            edge(last, start);
            last = start;
        }
        _ => {}
    });
    if last != start {
        edge(last, start);
    }
    for (i, crossings) in rows.iter_mut().enumerate() {
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut winding = 0;
        for k in 0..crossings.len() {
            winding += crossings[k].1;
            if winding != 0 && k + 1 < crossings.len() {
                let xa = (crossings[k].0 - 0.5).ceil().max(0.0) as usize;
                let xb = ((crossings[k + 1].0 - 0.5).ceil().max(0.0) as usize).min(w);
                for x in xa..xb {
                    labels[(y0 + i) * w + x] = label;
                }
            }
        }
    }
}

/// **Outline strokes for flat colour shapes** (Even Out Lines, bold): `fills`
/// painted in order (opaque solid-ish fills, in one space) are rasterised, the
/// pixels of `ink` (shapes about to become strokes) are painted over from their
/// neighbours, and a stroke of `width` and `colour` is drawn wherever two
/// regions differ by more than `contrast` (CIELAB ΔE). In the shapes' space.
pub fn edge_strokes(fills: &[ShapeData], ink: &[ShapeData], bounds: Rect, width: f64, colour: Color, contrast: f64) -> Vec<ShapeData> {
    let long = bounds.width().max(bounds.height());
    if long < 8.0 || fills.is_empty() {
        return Vec::new();
    }
    // One raster pixel per unit up to 1920 px, no more.
    let scale = (1920.0 / long).min(1.0);
    let (w, h) = ((bounds.width() * scale).ceil() as usize + 1, (bounds.height() * scale).ceil() as usize + 1);
    let origin = Point::new(bounds.x0, bounds.y0);

    // Palette: the fills' own colours (a trace has a few dozen); 5 bits a channel past 250.
    let mut ids: HashMap<[u8; 3], u16> = HashMap::new();
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut crush = false;
    for shape in fills {
        let c = shape.fill.as_ref().map(|f| f.color().to_rgba8()).map(|c| [c.r, c.g, c.b]).unwrap_or([0; 3]);
        if !ids.contains_key(&c) {
            ids.insert(c, palette.len() as u16);
            palette.push(c);
            if palette.len() > 250 {
                crush = true;
                break;
            }
        }
    }
    if crush {
        ids.clear();
        palette.clear();
    }
    let key = |c: [u8; 3]| if crush { [c[0] & 0xf8 | 4, c[1] & 0xf8 | 4, c[2] & 0xf8 | 4] } else { c };
    let none = u16::MAX;
    let mut labels = vec![none; w * h];
    for shape in fills {
        let c = shape.fill.as_ref().map(|f| f.color().to_rgba8()).map(|c| [c.r, c.g, c.b]).unwrap_or([0; 3]);
        let c = key(c);
        let id = *ids.entry(c).or_insert_with(|| {
            palette.push(c);
            (palette.len() - 1) as u16
        });
        if palette.len() > 255 {
            continue;
        }
        fill_shape(&mut labels, w, h, origin, scale, shape, id);
    }

    // The ink's pixels (and a little round them) are not a region of their own:
    // they take the nearest region's label, up to the ink's own reach.
    let mut hole = vec![false; w * h];
    let mut mask = vec![u16::MAX; w * h];
    for shape in ink {
        fill_shape(&mut mask, w, h, origin, scale, shape, 0);
    }
    for i in 0..w * h {
        if mask[i] == 0 {
            hole[i] = true;
            labels[i] = none;
        }
    }
    let reach = ((2.5 * width * scale).ceil() as usize).clamp(2, 24);
    let mut frontier: Vec<usize> = (0..w * h).filter(|&i| hole[i]).collect();
    for _ in 0..reach {
        if frontier.is_empty() {
            break;
        }
        let mut filled: Vec<(usize, u16)> = Vec::new();
        let mut rest: Vec<usize> = Vec::new();
        for &at in &frontier {
            let (x, y) = (at % w, at / w);
            let mut got = none;
            for (dx, dy) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                    continue;
                }
                let l = labels[ny as usize * w + nx as usize];
                if l != none && !hole[ny as usize * w + nx as usize] {
                    got = l;
                    break;
                }
            }
            if got != none {
                filled.push((at, got));
            } else {
                rest.push(at);
            }
        }
        if filled.is_empty() {
            break;
        }
        for (at, l) in filled {
            labels[at] = l;
            hole[at] = false;
        }
        frontier = rest;
    }

    // Connected regions of one label, for `build_outline_strokes`.
    let mut region_list: Vec<(u8, Vec<usize>)> = Vec::new();
    let mut seen = vec![false; w * h];
    let mut stack: Vec<usize> = Vec::new();
    for start in 0..w * h {
        if seen[start] || labels[start] == none {
            continue;
        }
        let label = labels[start];
        let mut cells = Vec::new();
        seen[start] = true;
        stack.push(start);
        while let Some(at) = stack.pop() {
            cells.push(at);
            let (x, y) = (at % w, at / w);
            for (dx, dy) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                    continue;
                }
                let n = ny as usize * w + nx as usize;
                if !seen[n] && labels[n] == label {
                    seen[n] = true;
                    stack.push(n);
                }
            }
        }
        region_list.push((label.min(255) as u8, cells));
    }
    let palette_rgb: Vec<[u8; 3]> = palette.iter().take(256).copied().collect();
    let palette_lab: Vec<[f64; 3]> = palette_rgb.iter().map(|&c| srgb_to_lab(c)).collect();
    let options = TraceOptions {
        bold_outlines: true,
        uniform_width: Some(width * scale),
        line_colour: Some(colour),
        outline_contrast: contrast,
        ..TraceOptions::default()
    };
    let strokes = crate::trace::build_outline_strokes(&region_list, w, h, &palette_rgb, &palette_lab, &options, 1.0);
    let back = Affine::translate((origin.x, origin.y)) * Affine::scale(1.0 / scale);
    strokes
        .into_iter()
        .map(|mut s| {
            s.path = back * s.path;
            if let Some(stroke) = s.stroke.as_mut() {
                stroke.width /= scale;
                if let Paint::Solid(_) = stroke.paint {
                    stroke.paint = Paint::Solid(colour);
                }
            }
            s
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use buzz_geom::BezPath;

    fn rect_path(x0: f64, y0: f64, x1: f64, y1: f64) -> BezPath {
        let mut p = BezPath::new();
        p.move_to((x0, y0));
        p.line_to((x1, y0));
        p.line_to((x1, y1));
        p.line_to((x0, y1));
        p.close_path();
        p
    }

    /// The weight scales linearly with the picture's long edge and is exactly
    /// the FLA's 3 px at 1920; a zero/negative edge is clamped, never 0.
    #[test]
    fn bold_width_scales_and_clamps() {
        assert!((bold_width(1920.0) - BOLD_WEIGHT_PX).abs() < 1e-12);
        assert!((bold_width(960.0) - 1.5).abs() < 1e-12);
        assert!(bold_width(0.0) > 0.0);
        assert_eq!(bold_width(-5.0), bold_width(1.0));
        assert_eq!(detail_width(4.0), 2.0);
        assert_eq!(is_thin_limit(2.0), 8.0);
    }

    /// The three bands of `edge_width`: drop, detail weight, full weight,
    /// with different limits for closed loops and open lines.
    #[test]
    fn edge_width_bands() {
        let w = 2.0;
        assert_eq!(edge_width(11.9 * w, true, w), None);
        assert_eq!(edge_width(12.0 * w, true, w), Some(1.0));
        assert_eq!(edge_width(24.9 * w, true, w), Some(1.0));
        assert_eq!(edge_width(25.0 * w, true, w), Some(2.0));
        assert_eq!(edge_width(2.9 * w, false, w), None);
        assert_eq!(edge_width(3.0 * w, false, w), Some(1.0));
        assert_eq!(edge_width(10.0 * w, false, w), Some(2.0));
        assert_eq!(edge_width(0.0, false, w), None);
    }

    /// Path length of a straight run and a closed square; empty path is 0.
    #[test]
    fn path_length_basic() {
        assert_eq!(path_length(&BezPath::new()), 0.0);
        let mut line = BezPath::new();
        line.move_to((0.0, 0.0));
        line.line_to((3.0, 4.0));
        assert!((path_length(&line) - 5.0).abs() < 1e-9);
    }

    /// A closed square's length is its perimeter, closing edge included.
    #[test]
    fn path_length_counts_closing_edge() {
        assert!((path_length(&rect_path(0.0, 0.0, 10.0, 10.0)) - 40.0).abs() < 1e-9);
    }

    /// Nothing to outline (no fills, or a picture under 8 units) yields no
    /// strokes.
    #[test]
    fn edge_strokes_empty_and_tiny() {
        let b = Rect::new(0.0, 0.0, 100.0, 100.0);
        assert!(edge_strokes(&[], &[], b, 2.0, bold_colour(), 20.0).is_empty());
        let f = ShapeData::filled(rect_path(0.0, 0.0, 4.0, 4.0), Color::from_rgb8(255, 0, 0));
        let tiny = Rect::new(0.0, 0.0, 4.0, 4.0);
        assert!(edge_strokes(&[f], &[], tiny, 1.0, bold_colour(), 20.0).is_empty());
    }

    /// Whatever is returned for a single region stays inside the picture and
    /// uses the requested colour; never panics.
    #[test]
    fn edge_strokes_single_region_stays_in_bounds() {
        let b = Rect::new(0.0, 0.0, 100.0, 100.0);
        let f = ShapeData::filled(rect_path(0.0, 0.0, 100.0, 100.0), Color::from_rgb8(200, 50, 50));
        for s in edge_strokes(&[f], &[], b, 2.0, bold_colour(), 20.0) {
            let bb = kurbo::Shape::bounding_box(&s.path);
            assert!(bb.x0 >= -3.0 && bb.y0 >= -3.0 && bb.x1 <= 103.0 && bb.y1 <= 103.0, "{bb:?}");
            assert!(matches!(s.stroke.as_ref().unwrap().paint, Paint::Solid(c) if c == bold_colour()));
        }
    }

    /// Two contrasting halves get a stroke of the requested colour and width
    /// along the shared border (x = 50), and identical-colour halves get none.
    #[test]
    fn edge_strokes_between_contrasting_regions() {
        let b = Rect::new(0.0, 0.0, 100.0, 100.0);
        let red = ShapeData::filled(rect_path(0.0, 0.0, 50.0, 100.0), Color::from_rgb8(220, 30, 30));
        let blue = ShapeData::filled(rect_path(50.0, 0.0, 100.0, 100.0), Color::from_rgb8(30, 30, 220));
        let out = edge_strokes(&[red.clone(), blue], &[], b, 2.0, bold_colour(), 20.0);
        assert!(!out.is_empty(), "contrasting regions need a border line");
        for s in &out {
            let st = s.stroke.as_ref().expect("stroke");
            assert!(st.width > 0.0 && st.width <= 2.0 + 1e-6);
        }
        // One stroke runs along the shared border (x = 50, full height).
        assert!(
            out.iter().any(|s| {
                let bb = kurbo::Shape::bounding_box(&s.path);
                bb.x0 > 40.0 && bb.x1 < 60.0 && bb.height() > 60.0
            }),
            "no border line found"
        );
        // Same colours on both sides: no border line (silhouette only).
        let red2 = ShapeData::filled(rect_path(50.0, 0.0, 100.0, 100.0), Color::from_rgb8(220, 30, 30));
        let same = edge_strokes(&[red, red2], &[], b, 2.0, bold_colour(), 20.0);
        assert!(same.iter().all(|s| {
            let bb = kurbo::Shape::bounding_box(&s.path);
            !(bb.x0 > 40.0 && bb.x1 < 60.0 && bb.height() > 60.0)
        }));
    }

    /// A zero-area fill (degenerate path) must not panic or invent lines.
    #[test]
    fn edge_strokes_degenerate_fill_is_safe() {
        let b = Rect::new(0.0, 0.0, 100.0, 100.0);
        let mut p = BezPath::new();
        p.move_to((10.0, 10.0));
        p.line_to((90.0, 10.0));
        p.close_path();
        let f = ShapeData::filled(p, Color::from_rgb8(1, 1, 1));
        assert!(edge_strokes(&[f], &[], b, 2.0, bold_colour(), 20.0).is_empty());
    }
}
