//! **Even lines on a colour trace** (`docs/TRACE_PICTURE_PLAN.md` T10): the
//! cartoon's ink drawn as strokes of one width over the flat colour, as if
//! drawn with the Line tool, instead of ragged dark fill regions.
//!
//! The ink is found by **local contrast** (a black-hat: the grey picture
//! closed at the widest line, minus itself), so a thin dark ridge is ink but a
//! dark doorway or a night sky, which no small closing fills, is not. The ink
//! pixels are painted over from their neighbours before the colours are
//! quantised, so no dark fill is left under the lines; the ink mask goes
//! through the line tracer's own centreline pipeline ([`crate::trace_lines`]),
//! and every stroke gets one width.

use rayon::prelude::*;
use crate::object::{Paint, ShapeData};
use crate::trace::{LineStyle, TraceMode, TraceOptions, TraceReport, delta_e, srgb_to_lab};
use crate::trace_lines::{Straighten, trace_core_with};
use buzz_geom::Point;
use peniko::Color;

/// Ink is at least this much darker (0-255 luma) than the picture closed over it.
const MIN_CONTRAST: f32 = 24.0;
/// ... and under this fraction of it.
const MAX_RATIO: f32 = 0.8;
/// ... and dark in itself: ink is never brighter than this (0-255 luma), so a lit
/// marigold garland between two lamps is not drawn over.
const MAX_INK_LUMA: f32 = 100.0;
/// No ink within this many pixels (at 1920 px) of bright or coloured detail.
const DETAIL_ZONE_PX: f64 = 5.0;
/// A stroke is at least this many widths long.
const MIN_LENGTH_PER_WIDTH: f64 = 4.0;
/// Dark places (closed luma below this) also take faint ridges of this contrast ...
const DARK_PLACE: f32 = 80.0;
const FAINT_CONTRAST: f32 = 7.0;
/// ... when they are at least this long (pixels at 1920 px).
const FAINT_MIN_LENGTH_PX: f64 = 24.0;
/// The widest line, in pixels at a 1920 px picture (scaled with the picture).
const LINE_MAX_PX: f64 = 8.0;
/// A stroke whose own colour is further than this (ΔE) from the picture's ink keeps its own.
const OWN_COLOUR_DE: f64 = 18.0;

/// Max (or min) over a square window of radius `r`, separably.
fn morph(src: &[f32], w: usize, h: usize, r: usize, max: bool) -> Vec<f32> {
    let pick = |a: f32, b: f32| if max { a.max(b) } else { a.min(b) };
    let mut tmp = src.to_vec();
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        for x in 0..w {
            let (lo, hi) = (x.saturating_sub(r), (x + r).min(w - 1));
            tmp[y * w + x] = row[lo..=hi].iter().copied().reduce(pick).unwrap_or(row[x]);
        }
    }
    let mut out = tmp.clone();
    for x in 0..w {
        for y in 0..h {
            let (lo, hi) = (y.saturating_sub(r), (y + r).min(h - 1));
            let mut v = tmp[lo * w + x];
            for yy in lo + 1..=hi {
                v = pick(v, tmp[yy * w + x]);
            }
            out[y * w + x] = v;
        }
    }
    out
}

/// The thin dark ridges of the picture: `true` is ink; and the faint ones found only
/// in dark places (a window divider), drawn in their own colour.
fn ink_ridges(w: usize, h: usize, pixels: &[u8]) -> (Vec<bool>, Vec<bool>) {
    ink_ridges_with(w, h, pixels, true)
}

/// [`ink_ridges`], with or without the bright-detail zone (see [`solid_ink`]).
fn ink_ridges_with(w: usize, h: usize, pixels: &[u8], detail_zone: bool) -> (Vec<bool>, Vec<bool>) {
    let luma: Vec<f32> = (0..w * h)
        .map(|i| {
            let p = &pixels[i * 4..i * 4 + 4];
            let l = 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
            let a = p[3] as f32 / 255.0;
            l * a + 255.0 * (1.0 - a)
        })
        .collect();
    let scale = w.max(h) as f64 / 1920.0;
    let r = ((LINE_MAX_PX * scale / 2.0).round() as usize).clamp(2, 8);
    let closed = morph(&morph(&luma, w, h, r, true), w, h, r, false);
    // Small bright or coloured detail (garland flowers, bulbs, crackers): no ink
    // within two line widths of it, so the colour trace keeps its shapes.
    let bright: Vec<f32> = (0..w * h)
        .map(|i| {
            let p = &pixels[i * 4..i * 4 + 4];
            let (hi, lo) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
            if p[3] >= 128 && ((hi >= 140 && hi - lo >= 70) || luma[i] >= 170.0) { 1.0 } else { 0.0 }
        })
        .collect();
    let zr = ((DETAIL_ZONE_PX * scale).round() as usize).clamp(2, 12);
    let zone = if detail_zone { morph(&morph(&bright, w, h, zr, true), w, h, 1, true) } else { vec![0.0; w * h] };

    // The luma's brightest in `r` pixels each side, across the line: a line is a
    // ridge when it is darker than **both** sides, in either direction.
    let side_strength = |i: usize| -> f32 {
        let (x, y) = (i % w, i / w);
        let mut best = f32::MIN;
        for (dx, dy) in [(1i64, 0i64), (0, 1)] {
            let (mut a, mut b) = (f32::MIN, f32::MIN);
            for k in 1..=r as i64 {
                let (ax, ay) = (x as i64 - dx * k, y as i64 - dy * k);
                let (bx, by) = (x as i64 + dx * k, y as i64 + dy * k);
                if ax >= 0 && ay >= 0 {
                    a = a.max(luma[ay as usize * w + ax as usize]);
                }
                if (bx as usize) < w && (by as usize) < h {
                    b = b.max(luma[by as usize * w + bx as usize]);
                }
            }
            if a > f32::MIN && b > f32::MIN {
                best = best.max(a.min(b) - luma[i]);
            }
        }
        best
    };
    // Candidates: strong ridges, and faint ones in dark places (a window divider).
    let strong: Vec<bool> = (0..w * h)
        .map(|i| closed[i] - luma[i] >= MIN_CONTRAST && luma[i] < MAX_RATIO * closed[i] && luma[i] < MAX_INK_LUMA && pixels[i * 4 + 3] >= 128 && zone[i] < 0.5)
        .collect();
    let faint: Vec<bool> = (0..w * h)
        .map(|i| {
            !strong[i]
                && closed[i] < DARK_PLACE
                && luma[i] < MAX_INK_LUMA
                && zone[i] < 0.5
                && pixels[i * 4 + 3] >= 128
                && closed[i] - luma[i] >= FAINT_CONTRAST
                && luma[i] < MAX_RATIO * closed[i]
                && side_strength(i) >= FAINT_CONTRAST
        })
        .collect();

    // Keep long thin components only: dots and short dashes stay colour regions.
    let mut ink = vec![false; w * h];
    let mut faint_ink = vec![false; w * h];
    for (cand, faint_pass) in [(&strong, false), (&faint, true)] {
        let mut seen = vec![false; w * h];
        let mut stack: Vec<usize> = Vec::new();
        for start in 0..w * h {
            if !cand[start] || seen[start] {
                continue;
            }
            let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0usize, 0usize);
            let mut comp: Vec<usize> = Vec::new();
            seen[start] = true;
            stack.push(start);
            while let Some(at) = stack.pop() {
                comp.push(at);
                let (x, y) = (at % w, at / w);
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
                for dy in -1i64..=1 {
                    for dx in -1i64..=1 {
                        let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                        if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                            continue;
                        }
                        let n = ny as usize * w + nx as usize;
                        if cand[n] && !seen[n] {
                            seen[n] = true;
                            stack.push(n);
                        }
                    }
                }
            }
            let diag = ((x1 - x0) as f64).hypot((y1 - y0) as f64) + 1.0;
            let width = (comp.len() as f64 / diag).max(2.0);
            let long = diag >= MIN_LENGTH_PER_WIDTH * width && (!faint_pass || diag >= FAINT_MIN_LENGTH_PX * scale.max(1.0));
            if comp.len() >= 10 && long {
                for p in comp {
                    if faint_pass {
                        faint_ink[p] = true;
                    } else {
                        ink[p] = true;
                    }
                }
            }
        }
    }
    (ink, faint_ink)
}

/// `pixels` with every ink pixel (and the antialiasing round it) painted over
/// from the nearest pixels that are not ink.
fn inpaint(w: usize, h: usize, pixels: &[u8], ink: &[bool]) -> Vec<u8> {
    let mut hole = ink.to_vec();
    for y in 0..h {
        for x in 0..w {
            if ink[y * w + x] {
                for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        hole[ny * w + nx] = true;
                    }
                }
            }
        }
    }
    let mut out = pixels.to_vec();
    let mut done: Vec<bool> = hole.iter().map(|&h| !h).collect();
    let mut frontier: Vec<usize> = (0..w * h).filter(|&i| hole[i]).collect();
    while !frontier.is_empty() {
        let mut filled: Vec<(usize, [u8; 4])> = Vec::new();
        let mut rest: Vec<usize> = Vec::new();
        for &at in &frontier {
            let (x, y) = (at % w, at / w);
            let mut sum = [0u32; 4];
            let mut n = 0u32;
            for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = ny * w + nx;
                    if done[j] {
                        for c in 0..4 {
                            sum[c] += out[j * 4 + c] as u32;
                        }
                        n += 1;
                    }
                }
            }
            if n > 0 {
                filled.push((at, [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8, (sum[3] / n) as u8]));
            } else {
                rest.push(at);
            }
        }
        if filled.is_empty() {
            break;
        }
        for (at, c) in filled {
            out[at * 4..at * 4 + 4].copy_from_slice(&c);
            done[at] = true;
        }
        frontier = rest;
    }
    out
}

fn median(v: &mut [u8]) -> u8 {
    if v.is_empty() {
        return 0;
    }
    v.sort_unstable();
    v[v.len() / 2]
}

/// **Each ink line one solid colour**, for an exact trace (user 2026-12-09:
/// "the black outlines are not solid and are zig zag and broken ... they shall
/// be uniform and solid"). Traced as it is, a drawn line is a core and its
/// anti-aliased rim in several dark shades, and the tracer cut it into ragged
/// patches of each. Here every ink pixel of a line (the ridge mask, without
/// the bright-detail zone, which on a light-skinned character held 94 % of
/// the outline) takes its line's own core colour: the 25th-percentile pixel by
/// luma, so the rim does not lighten it. The line then traces as one shape
/// with the drawing's own width and path. `None` when there is no ink.
pub(crate) fn solid_ink(w: usize, h: usize, pixels: &[u8]) -> Option<Vec<u8>> {
    if w < 8 || h < 8 || pixels.len() < w * h * 4 {
        return None;
    }
    let (ink, faint) = ink_ridges_with(w, h, pixels, false);
    let mask: Vec<bool> = ink.iter().zip(&faint).map(|(&a, &b)| a || b).collect();
    if !mask.iter().any(|&v| v) {
        return None;
    }
    let luma = |i: usize| 299 * pixels[i * 4] as u32 + 587 * pixels[i * 4 + 1] as u32 + 114 * pixels[i * 4 + 2] as u32;
    let mut out = pixels.to_vec();
    let mut seen = vec![false; w * h];
    let mut stack: Vec<usize> = Vec::new();
    // Each ink pixel's line colour, for the rim pass below.
    let mut line_of: Vec<Option<[u8; 3]>> = vec![None; w * h];
    for start in 0..w * h {
        if !mask[start] || seen[start] {
            continue;
        }
        let mut comp: Vec<usize> = Vec::new();
        seen[start] = true;
        stack.push(start);
        while let Some(at) = stack.pop() {
            comp.push(at);
            let (x, y) = ((at % w) as i64, (at / w) as i64);
            for dy in -1i64..=1 {
                for dx in -1i64..=1 {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                        continue;
                    }
                    let n = ny as usize * w + nx as usize;
                    if mask[n] && !seen[n] {
                        seen[n] = true;
                        stack.push(n);
                    }
                }
            }
        }
        let mut by_luma = comp.clone();
        by_luma.sort_by_key(|&i| (luma(i), i));
        let core = by_luma[by_luma.len() / 4];
        let colour = [pixels[core * 4], pixels[core * 4 + 1], pixels[core * 4 + 2]];
        for &i in &comp {
            out[i * 4..i * 4 + 3].copy_from_slice(&colour);
            line_of[i] = Some(colour);
        }
    }
    // **The halo, joined to what it borders.** Drawn art often has a thin
    // ring a little off the paper's colour just outside its lines (grey round
    // a cream page, from the artist's or a resampler's edge). Read as its own
    // colour it traced as a broken row of pale slivers along every outline.
    // Within `HALO` pixels of a line, a pixel that is already most of the way
    // from the ink to a neighbour further from it, and within `NEAR` of that
    // neighbour, takes its colour; twice, so a two-pixel ring reaches the
    // paper. Darker detail beside a line (`own` under `HALF_WAY` of the way)
    // is left alone, and the rim pass below then splits the blends between
    // the line and the colour now beside it.
    const HALO: i64 = 3;
    const NEAR: f64 = 60.0;
    const HALF_WAY: f64 = 0.7;
    let mut base = pixels.to_vec();
    for _ in 0..2 {
        let snaps: Vec<(usize, [u8; 3])> = (0..w * h)
            .into_par_iter()
            .filter_map(|i| {
                if mask[i] || base[i * 4 + 3] < 128 {
                    return None;
                }
                let (x, y) = ((i % w) as i64, (i / w) as i64);
                let at = |dx: i64, dy: i64| {
                    let (nx, ny) = (x + dx, y + dy);
                    (nx >= 0 && ny >= 0 && nx < w as i64 && ny < h as i64).then(|| ny as usize * w + nx as usize)
                };
                let line = (-HALO..=HALO).flat_map(|dy| (-HALO..=HALO).map(move |dx| (dx, dy))).find_map(|(dx, dy)| at(dx, dy).and_then(|n| line_of[n]))?;
                let rgb = |n: usize| [base[n * 4] as f64, base[n * 4 + 1] as f64, base[n * 4 + 2] as f64];
                let gap = |a: [f64; 3], b: [f64; 3]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>();
                let (p, ink) = (rgb(i), [line[0] as f64, line[1] as f64, line[2] as f64]);
                let own = gap(p, ink);
                let mut pick: Option<(f64, usize)> = None;
                for (dx, dy) in (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy))) {
                    let Some(n) = at(dx, dy) else { continue };
                    if line_of[n].is_some() || base[n * 4 + 3] < 128 {
                        continue;
                    }
                    let c = rgb(n);
                    let far = gap(c, ink);
                    if far > own && own >= HALF_WAY * HALF_WAY * far && gap(p, c) <= NEAR * NEAR && pick.is_none_or(|(f, _)| far > f) {
                        pick = Some((far, n));
                    }
                }
                pick.map(|(_, n)| (i, [base[n * 4], base[n * 4 + 1], base[n * 4 + 2]]))
            })
            .collect();
        for (i, c) in snaps {
            base[i * 4..i * 4 + 3].copy_from_slice(&c);
            out[i * 4..i * 4 + 3].copy_from_slice(&c);
        }
    }
    // **The rim, resolved.** Within two pixels of a line, a pixel the ink only
    // partly covers is a blend of the line and what is beside it; left as it
    // is, the blends were cut into a fuzz of small patches along every line.
    // Each is read as `t` of the line over a neighbour's colour: of the
    // neighbours that explain it (within `FIT` of the mix), the one furthest
    // from the ink, the pure colour it was drawn over and not another blend
    // (a gold pendant's pixel is explained by gold, not by the brightest
    // highlight near it). Over half becomes the line, the rest that colour,
    // so the line's edge is its half-coverage contour.
    // Outside in: the pixels two from a line first, and only into a colour
    // they are already close to (`FAR_T`; never into the line), so a ramp
    // wider than a pixel does not leave a ring of grey; then the pixels on the
    // line, reading their neighbours as they are now.
    const FAR_T: f64 = 0.4;
    let mut base = base;
    for reach in [2i64, 1] {
        let rim: Vec<(usize, [u8; 3])> = (0..w * h)
            .into_par_iter()
            .filter_map(|i| {
                if mask[i] || base[i * 4 + 3] < 128 {
                    return None;
                }
                let (x, y) = ((i % w) as i64, (i / w) as i64);
                let at = |dx: i64, dy: i64| {
                    let (nx, ny) = (x + dx, y + dy);
                    (nx >= 0 && ny >= 0 && nx < w as i64 && ny < h as i64).then(|| ny as usize * w + nx as usize)
                };
                // The nearest line, by rings: this pass takes the pixels `reach` from one.
                let ring = |r: i64| (-r..=r).flat_map(move |dy| (-r..=r).map(move |dx| (dx, dy))).filter(move |&(dx, dy)| dx.abs().max(dy.abs()) == r);
                let mut line: Option<[u8; 3]> = None;
                for r in 1..=reach {
                    line = ring(r).find_map(|(dx, dy)| at(dx, dy).and_then(|n| line_of[n]));
                    if line.is_some() {
                        if r != reach {
                            return None;
                        }
                        break;
                    }
                }
                let line = line?;
                let mut beside: Vec<[u8; 3]> = Vec::new();
                for (dx, dy) in ring(1) {
                    let Some(n) = at(dx, dy) else { continue };
                    if line_of[n].is_none() && base[n * 4 + 3] >= 128 {
                        beside.push([base[n * 4], base[n * 4 + 1], base[n * 4 + 2]]);
                    }
                }
                let p = [base[i * 4] as f64, base[i * 4 + 1] as f64, base[i * 4 + 2] as f64];
                let ink = [line[0] as f64, line[1] as f64, line[2] as f64];
                // The neighbour c and coverage t with p close to c + t (ink - c).
                const FIT: f64 = 20.0;
                let mut purest: Option<(f64, f64, [u8; 3])> = None; // (|c - ink|², t, c)
                for c in &beside {
                    let cf = [c[0] as f64, c[1] as f64, c[2] as f64];
                    let d: [f64; 3] = std::array::from_fn(|k| ink[k] - cf[k]);
                    let len2 = d.iter().map(|v| v * v).sum::<f64>();
                    if len2 < 60.0 * 60.0 {
                        continue; // too close to the ink to be what it was drawn over
                    }
                    let t = ((0..3).map(|k| (p[k] - cf[k]) * d[k]).sum::<f64>() / len2).clamp(0.0, 1.0);
                    let miss = (0..3).map(|k| (p[k] - cf[k] - t * d[k]).powi(2)).sum::<f64>();
                    if miss <= FIT * FIT && purest.is_none_or(|(far, _, _)| len2 > far) {
                        purest = Some((len2, t, *c));
                    }
                }
                let (far, t, c) = purest?;
                // A pixel nearly as far from the ink as that colour is a colour of
                // its own (the gold of a pendant beside its skin), not a blend.
                let own = (0..3).map(|k| (p[k] - ink[k]).powi(2)).sum::<f64>();
                if t <= 0.02 || own >= 0.85 * 0.85 * far {
                    return None;
                }
                if reach > 1 {
                    return (t <= FAR_T).then_some((i, c));
                }
                Some((i, if t >= 0.5 { line } else { c }))
            })
            .collect();
        for (i, c) in rim {
            base[i * 4..i * 4 + 3].copy_from_slice(&c);
            out[i * 4..i * 4 + 3].copy_from_slice(&c);
        }
    }
    Some(out)
}

/// The colour trace of `pixels` with the ink drawn over it as even strokes.
pub(crate) fn trace(width: u32, height: u32, pixels: &[u8], options: &TraceOptions) -> TraceReport {
    let (w, h) = (width as usize, height as usize);
    let want = options.even_lines.unwrap_or(0.0);
    // T15: bold outlines draw the ink and the object edges in one weight and
    // colour ([`crate::trace_bold`]); the colour trace brings its own edges.
    let bold = options.bold_outlines.then(|| {
        let width = if want > 0.0 {
            want
        } else {
            options.uniform_width.filter(|&u| u > 0.0).unwrap_or_else(|| crate::trace_bold::bold_width(w.max(h) as f64) * crate::trace_bold::TRACE_BOLD_SHARE)
        };
        (width, options.line_colour.unwrap_or_else(crate::trace_bold::bold_colour))
    });
    let plain = match bold {
        Some((width, colour)) => TraceOptions {
            even_lines: None,
            mode: TraceMode::ColourLines,
            uniform_width: Some(width),
            line_colour: Some(colour),
            ..*options
        },
        None => TraceOptions { even_lines: None, ..*options },
    };
    if w < 8 || h < 8 || pixels.len() < w * h * 4 {
        return crate::trace::trace_regions_only(width, height, pixels, &plain);
    }
    let (ink, faint) = ink_ridges(w, h, pixels);
    if !ink.iter().any(|&v| v) && !faint.iter().any(|&v| v) {
        return crate::trace::trace_regions_only(width, height, pixels, &plain);
    }

    // The ink's own colour: the median over every ink pixel.
    let (mut rs, mut gs, mut bs) = (Vec::new(), Vec::new(), Vec::new());
    for i in (0..w * h).filter(|&i| ink[i]) {
        rs.push(pixels[i * 4]);
        gs.push(pixels[i * 4 + 1]);
        bs.push(pixels[i * 4 + 2]);
    }
    let global = [median(&mut rs), median(&mut gs), median(&mut bs)];
    let global_lab = srgb_to_lab(global);

    // Colour regions on the picture with the ink painted out.
    let both: Vec<bool> = (0..w * h).map(|i| ink[i] || faint[i]).collect();
    let clean = inpaint(w, h, pixels, &both);
    // The colour regions on the picture with the ink painted out, and the ink
    // as black on white through the centreline pipeline, side by side.
    let mut mask = vec![255u8; w * h * 4];
    for i in (0..w * h).filter(|&i| ink[i] || faint[i]) {
        mask[i * 4..i * 4 + 3].fill(0);
    }
    let mut lo = TraceOptions::line_art();
    lo.mode = TraceMode::LineArt;
    lo.line_style = LineStyle::Stroke;
    lo.uniform_width = None;
    lo.ink_detect = crate::trace::InkDetect::Global(Some(140));
    lo.speckle = 6;
    lo.fill_enclosed = false;
    lo.ink_masses = true;
    lo.min_line_length = options.min_line_length;
    lo.line_smooth = options.line_smooth;
    let (mut report, lines) = rayon::join(
        || crate::trace::trace_regions_only(width, height, &clean, &plain),
        || trace_core_with(w, h, &mask, &lo, Straighten::default()),
    );
    let mut strokes: Vec<ShapeData> = lines.shapes.into_iter().filter(|s| s.stroke.is_some()).collect();
    if strokes.is_empty() {
        return report;
    }

    // One width: the median measured, or what was asked for.
    let width_px = if let Some((width, _)) = bold {
        width
    } else if want > 0.0 {
        want
    } else {
        // The ink's area over the length of the strokes that draw it.
        let mut length = 0.0;
        for shape in &strokes {
            let mut last: Option<Point> = None;
            kurbo::flatten(shape.path.iter(), 0.5, |el| match el {
                kurbo::PathEl::MoveTo(p) => last = Some(p),
                kurbo::PathEl::LineTo(p) => {
                    if let Some(l) = last {
                        length += (p - l).hypot();
                    }
                    last = Some(p);
                }
                _ => {}
            });
        }
        let area = ink.iter().filter(|&&v| v).count() as f64;
        (area / length.max(1.0)).clamp(1.5, 6.0)
    };
    for shape in &mut strokes {
        // Own colour when clearly different (brown against black), else the picture's.
        let mut pts: Vec<Point> = Vec::new();
        kurbo::flatten(shape.path.iter(), 0.5, |el| match el {
            kurbo::PathEl::MoveTo(p) | kurbo::PathEl::LineTo(p) => pts.push(p),
            _ => {}
        });
        let (mut r, mut g, mut b) = (Vec::new(), Vec::new(), Vec::new());
        let mut faint_hits = 0usize;
        for p in &pts {
            let (x, y) = (p.x.floor() as i64, p.y.floor() as i64);
            if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
                continue;
            }
            let i = y as usize * w + x as usize;
            if ink[i] || faint[i] {
                faint_hits += faint[i] as usize;
                r.push(pixels[i * 4]);
                g.push(pixels[i * 4 + 1]);
                b.push(pixels[i * 4 + 2]);
            }
        }
        let own = [median(&mut r), median(&mut g), median(&mut b)];
        // A faint line (dark on dark) always keeps its own colour.
        let faint_line = faint_hits * 2 > r.len();
        let rgb = if r.is_empty() || (!faint_line && delta_e(srgb_to_lab(own), global_lab) <= OWN_COLOUR_DE) { global } else { own };
        if let Some((width, colour)) = bold {
            // A short stroke is detail.
            let length = crate::trace_bold::path_length(&shape.path);
            if let Some(stroke) = shape.stroke.as_mut() {
                stroke.width = crate::trace_bold::edge_width(length, false, width).unwrap_or(crate::trace_bold::detail_width(width));
                stroke.paint = Paint::Solid(colour);
            }
        } else if let Some(stroke) = shape.stroke.as_mut() {
            stroke.width = width_px;
            stroke.paint = Paint::Solid(Color::from_rgb8(rgb[0], rgb[1], rgb[2]));
        }
    }

    let n = strokes.len();
    report.shapes.extend(strokes);
    report.strokes += n;
    report.message = format!("{} (+ {n} even lines, {width_px:.1} px)", report.message);
    report
}

/// **The thin ink of a picture as strokes of one width** (user 2026-11-21:
/// "when I am tracing an image to make my character, let's have smoother
/// lines, more uniform lines"), for `TraceMode::InkAndColour` with
/// [`TraceOptions::even_lines`]: `mask` (native pixels, `true` = ink, the
/// masses already left out) goes through the line tracer's centreline
/// pipeline, as [`trace`]'s even lines do, and every stroke is drawn at one
/// width — `want` pixels, or (`0`) the ink's area over the strokes' length,
/// the median line weight — in the ink's own colour (a stroke clearly another
/// colour, a brown line on black ink, keeps its own). Smooth, round-capped,
/// even, instead of filled outlines that follow every bump of the scan.
pub(crate) fn even_strokes(w: usize, h: usize, pixels: &[u8], mask: &[bool], want: f64, line_smooth: f64, min_line_length: f64) -> Vec<ShapeData> {
    if !mask.iter().any(|&v| v) {
        return Vec::new();
    }
    let (mut rs, mut gs, mut bs) = (Vec::new(), Vec::new(), Vec::new());
    for i in (0..w * h).filter(|&i| mask[i]) {
        rs.push(pixels[i * 4]);
        gs.push(pixels[i * 4 + 1]);
        bs.push(pixels[i * 4 + 2]);
    }
    let global = [median(&mut rs), median(&mut gs), median(&mut bs)];
    let global_lab = srgb_to_lab(global);
    let mut png = vec![255u8; w * h * 4];
    for i in (0..w * h).filter(|&i| mask[i]) {
        png[i * 4..i * 4 + 3].fill(0);
    }
    let mut lo = TraceOptions::line_art();
    lo.mode = TraceMode::LineArt;
    lo.line_style = LineStyle::Stroke;
    lo.uniform_width = None;
    lo.ink_detect = crate::trace::InkDetect::Global(Some(140));
    lo.speckle = 6;
    lo.fill_enclosed = false;
    lo.ink_masses = true;
    lo.min_line_length = min_line_length;
    lo.line_smooth = line_smooth;
    let lines = trace_core_with(w, h, &png, &lo, Straighten::default());
    let mut strokes: Vec<ShapeData> = Vec::new();
    let mut masses: Vec<ShapeData> = Vec::new();
    for shape in lines.shapes {
        if shape.stroke.is_some() {
            strokes.push(shape);
        } else {
            masses.push(shape);
        }
    }
    let width_px = if want > 0.0 {
        want
    } else {
        let length: f64 = strokes.iter().map(|s| crate::trace_bold::path_length(&s.path)).sum();
        let area = mask.iter().filter(|&&v| v).count() as f64;
        (area / length.max(1.0)).clamp(1.2, 6.0)
    };
    let ink = Color::from_rgb8(global[0], global[1], global[2]);
    for shape in &mut strokes {
        let mut pts: Vec<Point> = Vec::new();
        kurbo::flatten(shape.path.iter(), 0.5, |el| match el {
            kurbo::PathEl::MoveTo(p) | kurbo::PathEl::LineTo(p) => pts.push(p),
            _ => {}
        });
        let (mut r, mut g, mut b) = (Vec::new(), Vec::new(), Vec::new());
        for p in &pts {
            let (x, y) = (p.x.floor() as i64, p.y.floor() as i64);
            if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
                continue;
            }
            let i = y as usize * w + x as usize;
            if mask[i] {
                r.push(pixels[i * 4]);
                g.push(pixels[i * 4 + 1]);
                b.push(pixels[i * 4 + 2]);
            }
        }
        let own = [median(&mut r), median(&mut g), median(&mut b)];
        let colour = if r.is_empty() || delta_e(srgb_to_lab(own), global_lab) <= OWN_COLOUR_DE { ink } else { Color::from_rgb8(own[0], own[1], own[2]) };
        if let Some(stroke) = shape.stroke.as_mut() {
            stroke.width = width_px;
            stroke.paint = Paint::Solid(colour);
        }
    }
    // A blob too fat to be a line stays a filled shape, in the ink's colour.
    for shape in &mut masses {
        if let Some(fill) = shape.fill.as_mut() {
            fill.paint = Paint::Solid(ink);
        }
    }
    masses.extend(strokes);
    masses
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas(w: usize, h: usize, rgb: [u8; 3]) -> Vec<u8> {
        let mut v = Vec::with_capacity(w * h * 4);
        for _ in 0..w * h {
            v.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
        v
    }

    fn paint(px: &mut [u8], w: usize, x0: usize, y0: usize, x1: usize, y1: usize, rgb: [u8; 3]) {
        for y in y0..y1 {
            for x in x0..x1 {
                px[(y * w + x) * 4..(y * w + x) * 4 + 3].copy_from_slice(&rgb);
            }
        }
    }

    /// A 3px dark horizontal line on mid-grey paper, 120x120. (Paper must stay
    /// under luma 170, or the whole picture counts as bright detail and no
    /// ink is allowed anywhere.)
    fn line_picture() -> (usize, usize, Vec<u8>) {
        let (w, h) = (120, 120);
        let mut px = canvas(w, h, [140, 140, 140]);
        paint(&mut px, w, 10, 58, 110, 61, [10, 10, 10]);
        (w, h, px)
    }

    /// `morph` max over a radius spreads a lone peak to a (2r+1) square; min
    /// of the result restores a flat field; r = 0 is the identity.
    #[test]
    fn morph_max_min_and_identity() {
        let (w, h) = (9, 9);
        let mut v = vec![0.0f32; w * h];
        v[4 * w + 4] = 1.0;
        let grown = morph(&v, w, h, 1, true);
        assert_eq!(grown.iter().filter(|&&x| x == 1.0).count(), 9);
        assert_eq!(morph(&v, w, h, 0, true), v);
        let flat = vec![5.0f32; w * h];
        assert_eq!(morph(&flat, w, h, 3, false), flat);
        // 1x1 image does not panic.
        assert_eq!(morph(&[2.0], 1, 1, 4, true), vec![2.0]);
    }

    /// Median of empty is 0 (no panic); of odd lists the middle value.
    #[test]
    fn median_cases() {
        assert_eq!(median(&mut []), 0);
        assert_eq!(median(&mut [9, 1, 5]), 5);
        assert_eq!(median(&mut [7]), 7);
    }

    /// A thin dark line is ink; flat paper is not. The line's centre pixels
    /// are marked, and nothing far from the line is.
    #[test]
    fn ink_ridges_finds_thin_line_only() {
        let (w, h, px) = line_picture();
        let (ink, _) = ink_ridges(w, h, &px);
        assert!(ink[59 * w + 60], "line centre should be ink");
        assert!(!ink[20 * w + 60], "paper must not be ink");
        assert!(!ink[100 * w + 5]);
        let flat = canvas(w, h, [140, 140, 140]);
        let (i2, f2) = ink_ridges(w, h, &flat);
        assert!(!i2.iter().any(|&v| v) && !f2.iter().any(|&v| v));
    }

    /// A wide dark mass (a doorway, a night sky) is NOT ink: only thin ridges
    /// are. Its interior stays unmarked.
    #[test]
    fn ink_ridges_ignores_wide_dark_masses() {
        let (w, h) = (120, 120);
        let mut px = canvas(w, h, [140, 140, 140]);
        paint(&mut px, w, 30, 30, 90, 90, [10, 10, 10]);
        let (ink, _) = ink_ridges(w, h, &px);
        assert!(!ink[60 * w + 60]);
    }

    /// Inpainting removes the ink: the line's pixels take the paper colour,
    /// untouched paper is unchanged, and a mask with no ink is the identity.
    #[test]
    fn inpaint_paints_ink_over_from_neighbours() {
        let (w, h, px) = line_picture();
        let (ink, _) = ink_ridges(w, h, &px);
        let out = inpaint(w, h, &px, &ink);
        let c = &out[(59 * w + 60) * 4..(59 * w + 60) * 4 + 3];
        assert!(c.iter().all(|&v| v >= 130), "line pixel painted over: {c:?}");
        assert_eq!(&out[(5 * w + 5) * 4..(5 * w + 5) * 4 + 4], &px[(5 * w + 5) * 4..(5 * w + 5) * 4 + 4]);
        assert_eq!(inpaint(w, h, &px, &vec![false; w * h]), px);
    }

    /// Pictures smaller than 8px (or a short buffer) fall back to the plain
    /// colour trace instead of panicking.
    #[test]
    fn tiny_or_short_input_falls_back() {
        let opts = TraceOptions { even_lines: Some(0.0), ..TraceOptions::default() };
        let px = canvas(4, 4, [10, 10, 10]);
        let r = trace(4, 4, &px, &opts);
        assert_eq!(r.strokes, 0);
        let _ = trace(0, 0, &[], &opts);
        let _ = trace(64, 64, &px, &opts); // buffer shorter than the size claims
    }

    /// A line drawing yields strokes all of ONE width (the point of the
    /// feature): the requested width when given, in the ink colour.
    #[test]
    fn trace_draws_even_strokes_at_requested_width() {
        let (w, h, px) = line_picture();
        let opts = TraceOptions { even_lines: Some(3.0), ..TraceOptions::default() };
        let r = trace(w as u32, h as u32, &px, &opts);
        let strokes: Vec<&ShapeData> = r.shapes.iter().filter(|s| s.stroke.is_some()).collect();
        assert!(!strokes.is_empty(), "the ink line must become a stroke");
        for s in &strokes {
            assert_eq!(s.stroke.as_ref().unwrap().width, 3.0);
        }
    }

    /// With `even_lines: Some(0.0)` the width is measured (clamped 1.2..=6)
    /// and still identical across strokes.
    #[test]
    fn trace_measured_width_is_uniform_and_clamped() {
        let (w, h, mut px) = line_picture();
        paint(&mut px, w, 20, 20, 21, 100, [10, 10, 10]); // a second, thinner line
        let opts = TraceOptions { even_lines: Some(0.0), ..TraceOptions::default() };
        let r = trace(w as u32, h as u32, &px, &opts);
        let widths: Vec<f64> = r.shapes.iter().filter_map(|s| s.stroke.as_ref().map(|k| k.width)).collect();
        assert!(!widths.is_empty());
        assert!(widths.iter().all(|&x| (1.2..=6.0).contains(&x)));
        assert!(widths.windows(2).all(|p| p[0] == p[1]), "{widths:?}");
    }

    /// `even_strokes` with an empty mask draws nothing; with a thin ink mask
    /// it draws strokes at the asked width.
    #[test]
    fn even_strokes_mask_cases() {
        let (w, h, px) = line_picture();
        assert!(even_strokes(w, h, &px, &vec![false; w * h], 2.0, 0.0, 0.0).is_empty());
        let mut mask = vec![false; w * h];
        for y in 58..61 {
            for x in 10..110 {
                mask[y * w + x] = true;
            }
        }
        let s = even_strokes(w, h, &px, &mask, 2.5, 0.0, 0.0);
        assert!(!s.is_empty());
        assert!(s.iter().filter_map(|x| x.stroke.as_ref()).all(|k| k.width == 2.5));
    }
}

