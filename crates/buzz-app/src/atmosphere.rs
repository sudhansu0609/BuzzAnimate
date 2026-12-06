//! **Fog and smoke onto layers of their own** (user 2026-11-30: "the fog and
//! smoke is not getting split").
//!
//! An object is opaque: its shapes are lifted out and the hole behind it is
//! painted in. Fog and smoke are not: the wall shows through them. So the
//! split asks SAM 3 for them by name, and for each region found works out what
//! is behind and how much of it shows:
//!
//! - **Pale fog or steam** over a darker scene follows the haze model
//!   `seen = a * fog + (1 - a) * behind`. Somewhere in every small patch the
//!   scene behind is close to black (a brick's mortar, a shadow), so the least
//!   any channel rises above black there, against the fog's own colour, says
//!   how thick the fog is (the dark-channel prior). Solving for `behind` gives
//!   the wall with the fog taken off.
//! - **Dark smoke** cannot be read that way (dark on dark). What is behind it
//!   is painted in by LaMa, and how much darker the picture is than that says
//!   how thick the smoke is.
//!
//! The fog itself becomes a picture of its colour with that thickness as its
//! alpha, which the split puts on its own layer above the room and under the
//! objects; the picture with the fog taken off is what the room's patch and
//! the objects' hole fillers are traced from, so hiding the fog shows a clear
//! room and moving an object shows no fog twice.

use image::{GrayImage, RgbaImage};

/// The phrases SAM 3 is asked, and whether a region found by each reads as
/// fog (pale, wide) or smoke (a plume).
const PHRASES: [(&str, Kind); 5] = [("fog", Kind::Fog), ("mist", Kind::Fog), ("haze", Kind::Fog), ("smoke", Kind::Smoke), ("steam", Kind::Smoke)];

/// A SAM 3 instance scoring under this is not taken as fog or smoke.
const MIN_SCORE: f32 = 0.4;

/// A region smaller than this share of the picture is not worth a layer.
const MIN_AREA: f64 = 0.004;

/// Two instances overlapping this much (intersection over the smaller) are one region.
const SAME_REGION: f64 = 0.6;

/// How far (px at the picture's size) the edge of a region is feathered: fog has no hard edge.
const FEATHER: usize = 14;

/// The patch (px) the dark-channel prior looks for something black in.
/// Wide enough that a narrow pale thing standing in the fog (a pipe, a post) has dark wall beside
/// it in its patch and is not taken for thick fog; fog itself changes slowly across that width.
const DARK_PATCH: usize = 12;

/// How much of the haze the dark channel takes off (just under all, so a little stays and the
/// wall does not go flat black where nothing in the patch was).
const OMEGA: f32 = 0.95;

/// The thickest fog or smoke allowed (fully opaque would leave nothing to solve for behind it).
const MAX_ALPHA: f32 = 0.92;

/// Alpha under this (0..1) is dropped from the layer's picture.
const MIN_ALPHA: f32 = 0.02;
/// The fog's colour is read off the fog away from the floor when that holds this share of it.
const FOG_COLOUR_MIN: f64 = 0.2;
/// A floor's clear colour is read from the surface within `longer side / SURFACE_REACH` px.
const SURFACE_REACH: usize = 16;
/// A floor counts as pale (read against its own brightness) when its clear brightness is within
/// this much luma of the fog's.
const PALE_FLOOR_GAP: f32 = 25.0;
/// Under fog the picture's detail is magnified at most this much when the fog is taken off.
const DETAIL_GAIN: f32 = 2.0;

/// What a region is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Fog,
    Smoke,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Fog => "Fog",
            Kind::Smoke => "Smoke",
        }
    }
}

/// One fog or smoke layer: its colour with its thickness as alpha, picture-sized (straight alpha).
pub struct Layer {
    pub kind: Kind,
    pub rgba: RgbaImage,
    /// `[x0, y0, x1, y1]` of the pixels with any alpha.
    pub bbox: [u32; 4],
}

/// The fog and smoke found in `picture`, and the picture with them taken off.
pub struct Separated {
    pub layers: Vec<Layer>,
    /// `picture` with every layer taken off (the same picture when there are none).
    pub clear: RgbaImage,
    /// 255 where any layer has alpha (where `clear` differs from the picture).
    pub region: GrayImage,
}

/// Find fog and smoke with SAM 3 and take them off `picture`. Without SAM 3, or with nothing found,
/// there are no layers and `clear` is `picture` itself. Notes say what happened.
///
/// `objects` (255 = an opaque object the split lifts out) is where the fog cannot be read (the
/// object stands in front of it): there the fog's thickness is carried in from round it, so the
/// fog goes on behind the object and moving the object leaves no hole in the fog.
///
/// `surface` (255 = a floor or the ground SAM 3 found) is where the picture is a surface under
/// the fog: there only what is brighter than the surface round it is fog, so a pale floor does not
/// come out as solid fog.
pub fn separate(picture: &RgbaImage, objects: &GrayImage, surface: &GrayImage, notes: &mut Vec<String>) -> Separated {
    let (w, h) = picture.dimensions();
    let none = |picture: &RgbaImage| Separated { layers: Vec::new(), clear: picture.clone(), region: GrayImage::new(w, h) };
    let image = match buzz_ai::sam3::sam3_encode(picture) {
        Ok(Some(image)) => image,
        Ok(None) => {
            notes.push("fog and smoke: SAM 3 is not installed; not split".into());
            return none(picture);
        }
        Err(e) => {
            notes.push(format!("fog and smoke: SAM 3 failed ({e}); not split"));
            return none(picture);
        }
    };
    let mut found: Vec<(Kind, f32, GrayImage)> = Vec::new();
    for (phrase, kind) in PHRASES {
        match buzz_ai::sam3::sam3_find(&image, phrase, MIN_SCORE, 4) {
            Ok(Some(list)) => found.extend(list.into_iter().map(|i| (kind, i.score, i.mask))),
            Ok(None) => {
                notes.push("fog and smoke: the SAM 3 text model is not installed; not split".into());
                return none(picture);
            }
            Err(e) => {
                notes.push(format!("fog and smoke: SAM 3 failed on \"{phrase}\" ({e})"));
            }
        }
    }
    let regions = merge_regions(found, (w, h));
    separate_regions(picture, regions, objects, surface, notes)
}

/// [`separate`] on regions already found: each `(kind, mask)`, masks picture-sized, 255 inside.
/// LaMa (for smoke) is used when installed; without it smoke's background is the colour round it.
pub fn separate_regions(picture: &RgbaImage, regions: Vec<(Kind, GrayImage)>, objects: &GrayImage, surface: &GrayImage, notes: &mut Vec<String>) -> Separated {
    let (w, h) = picture.dimensions();
    let mut clear = picture.clone();
    let mut layers = Vec::new();
    let mut region = GrayImage::new(w, h);
    // Fog first, then the smoke over it: smoke's background is read off the picture with the fog
    // already taken off.
    let mut regions = regions;
    regions.sort_by_key(|(k, _)| matches!(k, Kind::Smoke));
    let under: Vec<bool> = if objects.dimensions() == (w, h) { objects.iter().map(|v| *v > 127).collect() } else { vec![false; (w * h) as usize] };
    let on_surface: Vec<bool> = if surface.dimensions() == (w, h) { surface.iter().zip(&under).map(|(v, u)| *v > 127 && !u).collect() } else { vec![false; (w * h) as usize] };
    for (kind, mask) in regions {
        // SAM 3 draws the fog round the objects standing in it; the fog goes on behind them.
        let mask = extend_over_objects(&mask, &under);
        let soft = feather(&mask, FEATHER);
        // Read off the picture as it stands (fog already off, for smoke), written into `clear`.
        let source = clear.clone();
        let pale = is_pale(&source, &mask);
        let alpha_and_colour = if pale { haze(&source, &mask, &soft, &under, &on_surface) } else { plume(&mut source.clone(), &mask, &soft) };
        let Some((mut alpha, colour, behind)) = alpha_and_colour else { continue };
        fill_under(&mut alpha, &under, &soft, w as usize, h as usize);
        // Pale fog: what is behind it, steadied where the fog is thick (see `steady`).
        let steadied = pale.then(|| steady(&source, &alpha, &under, &behind));
        let seen = &source;
        let behind: Behind<'_> = match steadied {
            Some(steady_clear) => Box::new(move |x, y, a| {
                let p = seen.get_pixel(x, y);
                let q = steady_clear.get_pixel(x, y);
                let (mut b, mut f) = ([0u8; 3], [0u8; 3]);
                for c in 0..3 {
                    let o = p[c] as f32;
                    let bc = q[c] as f32;
                    // The fog is whatever makes the pixel over the steadied clear picture.
                    let fc = ((o - (1.0 - a) * bc) / a.max(1e-3)).clamp(0.0, 255.0);
                    f[c] = fc.round() as u8;
                    b[c] = ((o - a * fc) / (1.0 - a)).round().clamp(0.0, 255.0) as u8;
                }
                (b, f)
            }),
            None => behind,
        };
        // Take the layer off the picture: where it was, the picture becomes what is behind.
        let mut rgba = RgbaImage::new(w, h);
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0u32, 0u32);
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                let a = alpha[i];
                if a < MIN_ALPHA {
                    continue;
                }
                if under[i] {
                    // Behind an object: the fog goes on in its own colour; the picture keeps the
                    // object (its hole is painted later, from the clear picture round it).
                    rgba.put_pixel(x, y, image::Rgba([colour[0], colour[1], colour[2], (a * 255.0).round() as u8]));
                } else {
                    let (b, f) = behind(x, y, a);
                    clear.put_pixel(x, y, image::Rgba([b[0], b[1], b[2], 255]));
                    rgba.put_pixel(x, y, image::Rgba([f[0], f[1], f[2], (a * 255.0).round() as u8]));
                }
                region.put_pixel(x, y, image::Luma([255]));
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
        if x1 <= x0 {
            continue;
        }
        let area = alpha.iter().filter(|a| **a >= MIN_ALPHA).count() as f64 / (w as f64 * h as f64);
        notes.push(format!(
            "fog and smoke: {} {}% of the picture, {} (colour #{:02x}{:02x}{:02x})",
            kind.label(),
            (area * 100.0).round(),
            if pale { "pale, taken off by its haze" } else { "dark, the background painted in behind it" },
            colour[0],
            colour[1],
            colour[2]
        ));
        layers.push(Layer { kind, rgba, bbox: [x0, y0, x1, y1] });
    }
    Separated { layers, clear, region }
}

/// SAM 3's instances as regions: weak or tiny ones dropped, overlapping ones merged (the larger
/// kind's label wins: "smoke" and "fog" on one bank is fog), one per kind at most after merging
/// (so the split makes one Fog and one Smoke layer).
fn merge_regions(found: Vec<(Kind, f32, GrayImage)>, (w, h): (u32, u32)) -> Vec<(Kind, GrayImage)> {
    let size = w as f64 * h as f64;
    let area = |m: &GrayImage| m.iter().filter(|v| **v > 127).count() as f64;
    let mut found: Vec<(Kind, f32, GrayImage)> = found.into_iter().filter(|(_, _, m)| m.dimensions() == (w, h) && area(m) >= MIN_AREA * size).collect();
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut regions: Vec<(Kind, f64, GrayImage)> = Vec::new();
    for (kind, _, mask) in found {
        let a = area(&mask);
        let same = regions.iter_mut().find(|(_, ra, rm)| {
            let both = rm.iter().zip(mask.iter()).filter(|(p, q)| **p > 127 && **q > 127).count() as f64;
            both >= SAME_REGION * a.min(*ra)
        });
        match same {
            Some((rk, ra, rm)) => {
                for (p, q) in rm.iter_mut().zip(mask.iter()) {
                    *p = (*p).max(*q);
                }
                if a > *ra && kind != *rk && a > 0.1 * size {
                    *rk = kind;
                }
                *ra = area(rm);
            }
            None => regions.push((kind, a, mask)),
        }
    }
    // A big bank is fog whatever it was asked as; a small plume is smoke.
    for (k, a, _) in &mut regions {
        if *a > 0.15 * size {
            *k = Kind::Fog;
        }
    }
    let mut out: Vec<(Kind, GrayImage)> = Vec::new();
    for (kind, _, mask) in regions {
        match out.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, m)) => {
                for (p, q) in m.iter_mut().zip(mask.iter()) {
                    *p = (*p).max(*q);
                }
            }
            None => out.push((kind, mask)),
        }
    }
    out
}

fn luma(p: &[u8]) -> f32 {
    0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32
}

/// Is the region paler than what is round it (fog, steam), rather than darker (smoke)?
fn is_pale(picture: &RgbaImage, mask: &GrayImage) -> bool {
    let (w, h) = mask.dimensions();
    let grown = buzz_ai::segment::dilate(mask.as_raw(), w, h, 24);
    let (mut inside, mut ni, mut ring, mut nr) = (0f64, 0f64, 0f64, 0f64);
    for (i, p) in picture.pixels().enumerate() {
        let l = luma(&p.0) as f64;
        if mask.as_raw()[i] > 127 {
            inside += l;
            ni += 1.0;
        } else if grown[i] > 0 {
            ring += l;
            nr += 1.0;
        }
    }
    if ni == 0.0 || nr == 0.0 {
        return true;
    }
    inside / ni >= ring / nr
}

/// The colour at a luma percentile of the region's pixels.
fn colour_at(picture: &RgbaImage, mask: &GrayImage, share: f64) -> [u8; 3] {
    let mut px: Vec<[u8; 3]> = picture.pixels().zip(mask.iter()).filter(|(_, m)| **m > 127).map(|(p, _)| [p[0], p[1], p[2]]).collect();
    if px.is_empty() {
        return [128, 128, 128];
    }
    px.sort_by(|a, b| luma(a).total_cmp(&luma(b)));
    px[((px.len() - 1) as f64 * share).round() as usize]
}

/// The brightest colour (by luma) of the region after a box blur of radius `r`.
fn brightest_smoothed(picture: &RgbaImage, mask: &GrayImage, r: usize) -> [u8; 3] {
    let (w, h) = picture.dimensions();
    let chan = |c: usize| box_blur(&picture.pixels().map(|p| p[c] as f32).collect::<Vec<_>>(), w as usize, h as usize, r);
    let (rr, gg, bb) = (chan(0), chan(1), chan(2));
    let mut best = ([128u8; 3], f32::MIN);
    for (i, m) in mask.iter().enumerate() {
        if *m > 127 {
            let px = [rr[i].round() as u8, gg[i].round() as u8, bb[i].round() as u8];
            let l = luma(&px);
            if l > best.1 {
                best = (px, l);
            }
        }
    }
    best.0
}

/// **The region carried over the objects it surrounds**: each object (a connected piece of
/// `under`) whose rim lies mostly (half or more) in the region joins it, so the fog's thickness is
/// carried in behind it and moving it leaves no hole in the fog.
fn extend_over_objects(mask: &GrayImage, under: &[bool]) -> GrayImage {
    let (w, h) = mask.dimensions();
    let (wu, hu) = (w as usize, h as usize);
    let mut out = mask.clone();
    // SAM 3 stops its fog a few px short of what stands in it: the rim is read against the fog
    // grown by that much.
    let near = buzz_ai::segment::dilate(mask.as_raw(), w, h, 10);
    let mut seen = vec![false; wu * hu];
    for s in 0..wu * hu {
        if !under[s] || seen[s] {
            continue;
        }
        let mut piece = Vec::new();
        let mut stack = vec![s];
        seen[s] = true;
        let (mut rim, mut rim_in) = (0usize, 0usize);
        while let Some(i) = stack.pop() {
            piece.push(i);
            let (x, y) = (i % wu, i / wu);
            for (dx, dy) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                if nx < 0 || ny < 0 || nx >= wu as i64 || ny >= hu as i64 {
                    continue;
                }
                let j = ny as usize * wu + nx as usize;
                if under[j] {
                    if !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                } else {
                    rim += 1;
                    rim_in += (near[j] > 0) as usize;
                }
            }
        }
        if rim > 0 && rim_in * 2 >= rim {
            for i in piece {
                out.as_mut()[i] = 255;
            }
        }
    }
    out
}

/// For one pixel at alpha `a`: what is behind the fog, and the fog's own colour there, such that
/// the fog over what is behind gives the pixel back.
type Behind<'a> = Box<dyn Fn(u32, u32, f32) -> ([u8; 3], [u8; 3]) + 'a>;

/// **Pale fog** by the dark-channel prior: its alpha (0..1, per pixel), its colour, and what is
/// behind it.
fn haze<'a>(picture: &'a RgbaImage, mask: &GrayImage, soft: &[f32], under: &[bool], surface: &[bool]) -> Option<(Vec<f32>, [u8; 3], Behind<'a>)> {
    let (w, h) = picture.dimensions();
    let (wu, hu) = (w as usize, h as usize);
    // The fog at its thickest: its brightest part, smoothed first so a stray highlight is not it.
    // Read off the fog itself, never off an object standing in it (a pipe's highlight is not fog),
    // nor off a pale floor when there is fog enough elsewhere.
    let in_fog = |i: usize, skip_surface: bool| mask.as_raw()[i] > 127 && !under[i] && !(skip_surface && surface[i]);
    let off_surface = (0..wu * hu).filter(|&i| in_fog(i, true)).count();
    let skip_surface = off_surface as f64 >= FOG_COLOUR_MIN * (0..wu * hu).filter(|&i| in_fog(i, false)).count() as f64 && off_surface > 0;
    let fog_only = GrayImage::from_fn(mask.width(), mask.height(), |x, y| {
        let i = (y * mask.width() + x) as usize;
        image::Luma([if in_fog(i, skip_surface) { 255 } else { 0 }])
    });
    let fog = brightest_smoothed(picture, &fog_only, 6);
    let f = [fog[0].max(8) as f32, fog[1].max(8) as f32, fog[2].max(8) as f32];
    // Per pixel, how far its darkest channel has risen towards the fog's colour.
    let rise: Vec<f32> = picture.pixels().map(|p| (0..3).map(|c| p[c] as f32 / f[c]).fold(f32::MAX, f32::min).min(1.0)).collect();
    // An object standing in front of the fog says nothing about it: its pixels are left out of the
    // darkest-in-the-patch search (and of the smoothing), or every dark object would cut a hole in
    // the fog round itself.
    let lifted: Vec<f32> = rise.iter().zip(under).map(|(r, u)| if *u { 1.0 } else { *r }).collect();
    let dark = min_filter(&lifted, wu, hu, DARK_PATCH);
    // Smoothed, so the fog's thickness follows the fog and not every brick edge.
    let known: Vec<f32> = under.iter().map(|u| if *u { 0.0 } else { 1.0 }).collect();
    let (sum, weight) = (box_blur(&dark.iter().zip(&known).map(|(d, k)| d * k).collect::<Vec<_>>(), wu, hu, DARK_PATCH * 3), box_blur(&known, wu, hu, DARK_PATCH * 3));
    let mut thick: Vec<f32> = sum.iter().zip(&weight).map(|(s, k)| if *k > 1e-3 { s / k } else { 0.0 }).collect();
    // The fog's colour per pixel: `f`, but on a surface the colour of the fog seen over it.
    let mut fcol: Vec<[f32; 3]> = vec![f; wu * hu];
    // **The rise above the clear picture round it** over `region`: the clear brightness is the low
    // end nearby (thin lines blurred away first, so a crack, a mortar line or a shadow is not taken
    // for it; a short reach), spread smooth over a long one, so the picture's own light and shade
    // stay picture; the rise from it towards the fog's brightness `yf` is the fog's thickness.
    // Wisp-sharp, where the darkest-in-the-patch rule above is blurred by its patch.
    let y: Vec<f32> = picture.pixels().map(|p| luma(&p.0)).collect();
    let reach = (wu.max(hu) / SURFACE_REACH).max(DARK_PATCH);
    let masked_mean_on = |on: &[f32], v: &[f32], r: usize| -> Vec<f32> {
        let (a, b) = (box_blur(&v.iter().zip(on).map(|(x, k)| x * k).collect::<Vec<_>>(), wu, hu, r), box_blur(on, wu, hu, r));
        a.iter().zip(&b).map(|(a, b)| if *b > 1e-3 { a / b } else { 0.0 }).collect()
    };
    // (smoothed, clear low end) of `v` over `region`.
    // `low`: how far round the low end is looked for: on a floor short (its light falls off
    // across it), on a wall long enough to reach clear brick between dense wisps.
    let envelope = |region: &[bool], v: &[f32], low: usize| -> (Vec<f32>, Vec<f32>) {
        let on: Vec<f32> = region.iter().map(|s| if *s { 1.0 } else { 0.0 }).collect();
        let smooth = masked_mean_on(&on, v, DARK_PATCH / 2);
        // The low end of a smoother copy: a dark mortar line or a shadow is not the clear wall.
        let smoother = masked_mean_on(&on, v, (low / 5).max(DARK_PATCH / 2));
        let lifted: Vec<f32> = smoother.iter().zip(region).map(|(v, s)| if *s { *v } else { 255.0 }).collect();
        let base = masked_mean_on(&on, &min_filter(&lifted, wu, hu, low), reach);
        (smooth, base)
    };
    let rise_above = |region: &[bool], yf: f32, low: usize| -> Vec<f32> {
        let on: Vec<f32> = region.iter().map(|s| if *s { 1.0 } else { 0.0 }).collect();
        let (smooth, base) = envelope(region, &y, low);
        let above: Vec<f32> = smooth.iter().zip(&base).map(|(v, b)| if yf > b + 4.0 { ((v - b) / (yf - b)).clamp(0.0, 1.0) } else { 0.0 }).collect();
        masked_mean_on(&on, &above, DARK_PATCH / 2)
    };
    // Off the floor: the stronger of the two (a broad bank by the patch rule, wisps by the rise).
    let off: Vec<bool> = (0..wu * hu).map(|i| !surface[i] && !under[i]).collect();
    let wall_low = reach / 2;
    let wisps = rise_above(&off, luma(&fog), wall_low);
    // Where the wisps rule, the fog wears their own colour (over red brick a wisp is pink, and a
    // grey fog taken off it left the pink behind): per channel, the clear low end plus the rise
    // above it at that thickness. The picture's own texture stays in what is behind.
    let chans: Vec<(Vec<f32>, Vec<f32>)> = (0..3).map(|c| envelope(&off, &picture.pixels().map(|p| p[c] as f32).collect::<Vec<_>>(), wall_low)).collect();
    // What is behind a wisp: the clear low end plus the picture's own detail as it is (bricks,
    // mortar), never the detail magnified by taking the fog off (that made dark blotches).
    let mut want: Vec<Option<[f32; 3]>> = vec![None; wu * hu];
    for i in 0..wu * hu {
        if !off[i] || wisps[i] <= thick[i] {
            continue;
        }
        let rule = ((wisps[i] - thick[i]) / 0.05).clamp(0.0, 1.0);
        let a = (OMEGA * wisps[i]).clamp(0.05, MAX_ALPHA);
        let p = picture.as_raw();
        let mut clear = [0f32; 3];
        for c in 0..3 {
            let (smooth, base) = (chans[c].0[i], chans[c].1[i]);
            let own = (base + (smooth - base).max(0.0) / a).clamp(8.0, 255.0);
            fcol[i][c] = rule * own + (1.0 - rule) * f[c];
            let o = p[i * 4 + c] as f32;
            clear[c] = (base.min(smooth) + (o - smooth)).clamp(0.0, o);
        }
        if rule >= 0.5 {
            want[i] = Some(clear);
        }
        thick[i] = wisps[i];
    }
    // On a surface (a floor) the patch rule fails: a pale floor's own colour is not fog, and a
    // floor brighter than the fog read off the walls came out as solid fog in the floor's colour.
    // There only the rise counts, towards the brightest of the fog seen over the floor, in its colour.
    let over_floor = GrayImage::from_fn(w, h, |x, y| {
        let i = (y * w + x) as usize;
        image::Luma([if surface[i] && mask.as_raw()[i] > 127 { 255 } else { 0 }])
    });
    // Only a floor about as bright as the fog: a dark floor under pale fog is read by the patch
    // rule like everything else (else the fog lying on it stayed on the floor).
    let pale_floor = over_floor.iter().any(|v| *v > 127) && {
        let (_, base) = envelope(surface, &y, 2 * DARK_PATCH);
        let mut low: Vec<f32> = base.iter().zip(surface).filter(|(_, s)| **s).map(|(b, _)| *b).collect();
        low.sort_by(f32::total_cmp);
        low.get(low.len() / 2).is_some_and(|m| luma(&fog) - m < PALE_FLOOR_GAP)
    };
    if pale_floor {
        let fs = brightest_smoothed(picture, &over_floor, 6);
        let fs_f = [fs[0] as f32, fs[1] as f32, fs[2] as f32];
        let above = rise_above(surface, luma(&fs), 2 * DARK_PATCH);
        let on: Vec<f32> = surface.iter().map(|s| if *s { 1.0 } else { 0.0 }).collect();
        let weight = box_blur(&on, wu, hu, FEATHER);
        for i in 0..wu * hu {
            let k = if surface[i] { 1.0 } else { weight[i] };
            if k > 0.0 {
                thick[i] = k * above[i] + (1.0 - k) * thick[i];
                for c in 0..3 {
                    fcol[i][c] = k * fs_f[c].max(8.0) + (1.0 - k) * f[c];
                }
            }
        }
    }
    // Never thicker than the pixel's own rise allows: thicker would need the scene behind it to
    // be darker than black, and the fog over the clear picture would no longer give the picture.
    let alpha: Vec<f32> = (0..wu * hu)
        .map(|i| {
            let p = picture.as_raw();
            let r = (0..3).map(|c| p[i * 4 + c] as f32 / fcol[i][c]).fold(f32::MAX, f32::min).min(1.0);
            ((OMEGA * thick[i]).clamp(0.0, MAX_ALPHA) * soft[i]).min(r)
        })
        .collect();
    if !alpha.iter().any(|a| *a >= MIN_ALPHA) {
        return None;
    }
    let behind: Behind<'a> = Box::new(move |x, y, a| {
        let p = picture.get_pixel(x, y);
        let i = (y * w + x) as usize;
        if let Some(clear) = want[i] {
            // The clear picture is known; the fog is what makes the pixel over it at this alpha.
            let (mut b, mut fc) = ([0u8; 3], [0u8; 3]);
            for c in 0..3 {
                let o = p[c] as f32;
                let bc = clear[c].min(o);
                let f = ((o - (1.0 - a) * bc) / a.max(1e-3)).clamp(0.0, 255.0);
                fc[c] = f.round() as u8;
                b[c] = ((o - a * f) / (1.0 - a)).round().clamp(0.0, 255.0) as u8;
            }
            return (b, fc);
        }
        let fc_here = fcol[i];
        let (mut b, mut fc) = ([0u8; 3], [0u8; 3]);
        for c in 0..3 {
            // A glow brighter than the fog's colour is fog of its own brightness: the scene
            // behind never comes out brighter than what is seen through the fog.
            let f = fc_here[c].max(p[c] as f32);
            fc[c] = f.round() as u8;
            b[c] = ((p[c] as f32 - a * f) / (1.0 - a)).round().clamp(0.0, 255.0) as u8;
        }
        (b, fc)
    });
    Some((alpha, fog, behind))
}

/// **What is behind thick fog, steadied** (user 2026-11-30, "the fog separation was not good":
/// blotches on the cleared wall). Taking thick fog off divides by `1 - alpha`, so under thick fog
/// a small error in the alpha becomes a dark or pale blotch and the picture's grain is magnified
/// many times. Here the clear picture's smooth part leans, as the fog thickens, towards the colour
/// of the same surface seen nearby through thin fog or none (an average weighted by how clearly
/// each pixel is seen), and its detail is magnified at most `DETAIL_GAIN` times. The fog layer is
/// then made to fit it, so the fog over the clear picture still gives the picture back.
fn steady(picture: &RgbaImage, alpha: &[f32], under: &[bool], behind: &Behind<'_>) -> RgbaImage {
    let (w, h) = picture.dimensions();
    let (wu, hu) = (w as usize, h as usize);
    let n = wu * hu;
    let mut raw = vec![[0f32; 3]; n];
    let mut weight = vec![0f32; n];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let p = picture.get_pixel(x, y);
            let a = alpha[i];
            raw[i] = if a >= MIN_ALPHA && !under[i] {
                let (b, _) = behind(x, y, a);
                [b[0] as f32, b[1] as f32, b[2] as f32]
            } else {
                [p[0] as f32, p[1] as f32, p[2] as f32]
            };
            weight[i] = if under[i] { 0.0 } else { (1.0 - a).powi(2) };
        }
    }
    let reach = (wu.max(hu) / 16).max(DARK_PATCH);
    let chan = |v: &dyn Fn(usize) -> f32, r: usize| box_blur(&(0..n).map(v).collect::<Vec<_>>(), wu, hu, r);
    let wsum = box_blur(&weight, wu, hu, reach);
    let field: Vec<Vec<f32>> = (0..3).map(|c| chan(&|i| raw[i][c] * weight[i], reach).iter().zip(&wsum).map(|(s, k)| if *k > 1e-4 { s / k } else { 0.0 }).collect()).collect();
    let smooth_raw: Vec<Vec<f32>> = (0..3).map(|c| chan(&|i| raw[i][c], DARK_PATCH / 2)).collect();
    let smooth_pic: Vec<Vec<f32>> = (0..3).map(|c| chan(&|i| picture.as_raw()[i * 4 + c] as f32, DARK_PATCH / 2)).collect();
    let mut out = picture.clone();
    for i in 0..n {
        let a = alpha[i];
        if a < MIN_ALPHA || under[i] {
            continue;
        }
        let lean = a * a;
        let gain = (1.0 / (1.0 - a).max(1e-3)).min(DETAIL_GAIN);
        let px = out.as_mut();
        for c in 0..3 {
            let base = (1.0 - lean) * smooth_raw[c][i] + lean * field[c][i];
            let detail = picture.as_raw()[i * 4 + c] as f32 - smooth_pic[c][i];
            px[i * 4 + c] = (base + detail * gain).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// **Dark smoke**: LaMa paints what is behind it (`scratch` is patched in place), and how much
/// darker the picture is than that is its alpha.
fn plume<'a>(scratch: &mut RgbaImage, mask: &GrayImage, soft: &[f32]) -> Option<(Vec<f32>, [u8; 3], Behind<'a>)> {
    let (w, h) = scratch.dimensions();
    let seen = scratch.clone();
    let smoke = colour_at(&seen, mask, 0.03);
    let grown = GrayImage::from_raw(w, h, buzz_ai::segment::dilate(mask.as_raw(), w, h, 3)).unwrap_or_else(|| mask.clone());
    crate::split_artwork::patch_hole(scratch, &grown, 2);
    let behind_img = scratch.clone();
    let ls = luma(&smoke);
    let alpha: Vec<f32> = seen
        .clone()
        .pixels()
        .zip(behind_img.pixels())
        .zip(soft)
        .map(|((o, b), s)| {
            let (lo, lb) = (luma(&o.0), luma(&b.0));
            let span = (lb - ls).max(8.0);
            (((lb - lo) / span).clamp(0.0, MAX_ALPHA)) * s
        })
        .collect();
    if !alpha.iter().any(|a| *a >= MIN_ALPHA) {
        return None;
    }
    let behind: Behind<'a> = Box::new(move |x, y, a| {
        let (o, b) = (seen.get_pixel(x, y), behind_img.get_pixel(x, y));
        // The smoke's colour that, over the painted background at `a`, gives the pixel back.
        let mut fc = [0u8; 3];
        for c in 0..3 {
            fc[c] = ((o[c] as f32 - (1.0 - a) * b[c] as f32) / a.max(1e-3)).round().clamp(0.0, 255.0) as u8;
        }
        ([b[0], b[1], b[2]], fc)
    });
    Some((alpha, smoke, behind))
}

/// **The fog's thickness carried in under the objects** (`under`), from the thickness round each:
/// a normalised blur of the known thickness at growing radii until every pixel under an object
/// has a value, kept inside the region (`soft`).
fn fill_under(alpha: &mut [f32], under: &[bool], soft: &[f32], w: usize, h: usize) {
    if !under.iter().any(|u| *u) {
        return;
    }
    let known: Vec<f32> = under.iter().map(|u| if *u { 0.0 } else { 1.0 }).collect();
    let weighted: Vec<f32> = alpha.iter().zip(&known).map(|(a, k)| a * k).collect();
    let mut left: Vec<usize> = (0..alpha.len()).filter(|&i| under[i]).collect();
    let mut r = 8usize;
    while !left.is_empty() && r <= w.max(h) {
        let (sum, weight) = (box_blur(&weighted, w, h, r), box_blur(&known, w, h, r));
        left.retain(|&i| {
            if weight[i] > 1e-3 {
                alpha[i] = if soft[i] > 0.0 { (sum[i] / weight[i]).min(MAX_ALPHA) } else { 0.0 };
                false
            } else {
                true
            }
        });
        r *= 2;
    }
}

/// The mask feathered: 1 well inside, falling to 0 over `r` px past its edge.
fn feather(mask: &GrayImage, r: usize) -> Vec<f32> {
    let (w, h) = mask.dimensions();
    let grown = buzz_ai::segment::dilate(mask.as_raw(), w, h, (r / 2) as i32);
    let v: Vec<f32> = grown.iter().map(|m| if *m > 0 { 1.0 } else { 0.0 }).collect();
    box_blur(&v, w as usize, h as usize, r / 2)
}

/// A box blur of radius `r` (separable, running sums), edges clamped.
fn box_blur(v: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    if r == 0 || w == 0 || h == 0 {
        return v.to_vec();
    }
    let pass = |src: &[f32], len: usize, count: usize, at: &dyn Fn(usize, usize) -> usize| -> Vec<f32> {
        let mut out = vec![0f32; src.len()];
        for line in 0..count {
            // In f64: a running sum in f32 drifts along a 2000-px line and draws stripes.
            let get = |i: isize| src[at(line, i.clamp(0, len as isize - 1) as usize)] as f64;
            let mut sum: f64 = (-(r as isize)..=r as isize).map(get).sum();
            let n = (2 * r + 1) as f64;
            for i in 0..len {
                out[at(line, i)] = (sum / n) as f32;
                sum += get(i as isize + r as isize + 1) - get(i as isize - r as isize);
            }
        }
        out
    };
    let rows = pass(v, w, h, &|line, i| line * w + i);
    pass(&rows, h, w, &|line, i| i * w + line)
}

/// The least value in each `(2r+1)²` window (separable), edges clamped.
fn min_filter(v: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let pass = |src: &[f32], len: usize, count: usize, at: &dyn Fn(usize, usize) -> usize| -> Vec<f32> {
        let mut out = vec![0f32; src.len()];
        for line in 0..count {
            for i in 0..len {
                let (a, b) = (i.saturating_sub(r), (i + r).min(len - 1));
                out[at(line, i)] = (a..=b).map(|k| src[at(line, k)]).fold(f32::MAX, f32::min);
            }
        }
        out
    };
    let rows = pass(v, w, h, &|line, i| line * w + i);
    pass(&rows, h, w, &|line, i| i * w + line)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dark brick-ish wall: dark red with black mortar lines every 8 px.
    fn wall(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| if x % 8 == 0 || y % 8 == 0 { image::Rgba([0, 0, 0, 255]) } else { image::Rgba([60, 20, 18, 255]) })
    }

    fn fogged(wall: &RgbaImage, mask: &GrayImage, fog: [u8; 3], a: f32) -> RgbaImage {
        let mut out = wall.clone();
        for (x, y, p) in out.enumerate_pixels_mut() {
            if mask.get_pixel(x, y)[0] > 127 {
                for c in 0..3 {
                    p[c] = (a * fog[c] as f32 + (1.0 - a) * p[c] as f32).round() as u8;
                }
            }
        }
        out
    }

    /// **Pale fog over a dark wall comes off**: the clear picture is the wall again (within a
    /// few levels, away from the feathered edge), and the fog layer is the fog's colour at about
    /// the thickness it was laid on with.
    /// **A pale floor under the fog stays floor** (user 2026-11-30, "the fog separation was not
    /// good": a grey floor as bright as the fog came out as solid fog, the floor's own colour in the
    /// fog layer). Only a soft blob brighter than the floor round it is fog there.
    #[test]
    fn a_pale_floor_under_fog_is_not_fog() {
        let (w, h) = (320, 200);
        let floor_c = [64u8, 68, 72];
        let wall = wall(w, h);
        // Top: the dark wall with a thin wisp; bottom: a plain pale floor with one bright blob.
        let wisp = GrayImage::from_fn(w, h, |x, y| image::Luma([if (60..260).contains(&x) && (40..80).contains(&y) { 255 } else { 0 }]));
        let fog = [66, 70, 72];
        let walled = fogged(&wall, &wisp, fog, 0.5);
        let blob = |x: u32, y: u32| { let (dx, dy) = (x as f32 - 200.0, y as f32 - 160.0); (1.0 - (dx * dx + dy * dy).sqrt() / 24.0).max(0.0) };
        let picture = RgbaImage::from_fn(w, h, |x, y| {
            if y < 120 {
                *walled.get_pixel(x, y)
            } else {
                let a = 0.6 * blob(x, y);
                image::Rgba([0, 1, 2, 255].map(|c| if c == 255 { 255 } else { (floor_c[c as usize] as f32 * (1.0 - a) + 120.0 * a).round() as u8 }))
            }
        });
        let picture = RgbaImage::from_fn(w, h, |x, y| { let mut p = *picture.get_pixel(x, y); p[3] = 255; p });
        let mask = GrayImage::from_fn(w, h, |x, y| image::Luma([if (40..280).contains(&x) && y >= 30 { 255 } else { 0 }]));
        let floor = GrayImage::from_fn(w, h, |_, y| image::Luma([if y >= 120 { 255 } else { 0 }]));
        let out = separate_regions(&picture, vec![(Kind::Fog, mask)], &GrayImage::new(w, h), &floor, &mut Vec::new());
        let layer = &out.layers[0];
        let alpha = |x: u32, y: u32| layer.rgba.get_pixel(x, y)[3];
        assert!(alpha(100, 170) < 40, "the plain floor is not fog (alpha {})", alpha(100, 170));
        assert!(alpha(200, 160) > alpha(100, 170) + 40, "the blob on it is ({} vs {})", alpha(200, 160), alpha(100, 170));
        let c = out.clear.get_pixel(100, 170);
        assert!((0..3).all(|k| (c[k] as i32 - floor_c[k] as i32).abs() <= 8), "the plain floor keeps its colour: {c:?}");
        // The fog over the clear picture still gives the picture back.
        for (x, y) in [(200u32, 160u32), (150, 60), (100, 170)] {
            let (p, b, f) = (picture.get_pixel(x, y), out.clear.get_pixel(x, y), layer.rgba.get_pixel(x, y));
            let a = f[3] as f32 / 255.0;
            for k in 0..3 {
                let back = a * f[k] as f32 + (1.0 - a) * b[k] as f32;
                assert!((back - p[k] as f32).abs() <= 3.0, "at {x},{y} channel {k}: {back} vs {}", p[k]);
            }
        }
    }

    #[test]
    fn pale_fog_over_a_dark_wall_is_taken_off() {
        let (w, h) = (320, 160);
        let wall = wall(w, h);
        let mask = GrayImage::from_fn(w, h, |x, _| image::Luma([if x >= 64 { 255 } else { 0 }]));
        let fog = [200, 200, 205];
        // Half thick over most of it, and a dense bank at the right (fog has a thickest part).
        let half = fogged(&wall, &mask, fog, 0.5);
        let dense = GrayImage::from_fn(w, h, |x, _| image::Luma([if x >= 270 { 255 } else { 0 }]));
        let thick = fogged(&wall, &dense, fog, 0.92);
        let picture = RgbaImage::from_fn(w, h, |x, y| if x >= 270 { *thick.get_pixel(x, y) } else { *half.get_pixel(x, y) });
        let mut notes = Vec::new();
        let out = separate_regions(&picture, vec![(Kind::Fog, mask)], &GrayImage::new(w, h), &GrayImage::new(w, h), &mut notes);
        assert_eq!(out.layers.len(), 1, "{notes:?}");
        let layer = &out.layers[0];
        assert_eq!(layer.kind, Kind::Fog);
        let (mut worst, mut alpha_sum, mut n) = (0i32, 0f64, 0f64);
        for y in 40..h - 40 {
            for x in 130..200 {
                let (c, o) = (out.clear.get_pixel(x, y), wall.get_pixel(x, y));
                worst = worst.max((0..3).map(|k| (c[k] as i32 - o[k] as i32).abs()).max().unwrap());
                alpha_sum += layer.rgba.get_pixel(x, y)[3] as f64 / 255.0;
                n += 1.0;
            }
        }
        // A little of the fog is left on purpose (OMEGA), so "back" is within a few dozen levels.
        assert!(worst <= 40, "the wall under the fog is back within a few levels (worst {worst})");
        let mean = alpha_sum / n;
        assert!((0.38..=0.55).contains(&mean), "the fog's thickness is about what was laid on (mean alpha {mean:.2})");
        // Far outside the fog nothing changed and the layer is empty.
        assert_eq!(out.clear.get_pixel(4, 4), wall.get_pixel(4, 4));
        assert_eq!(layer.rgba.get_pixel(4, 4)[3], 0);
    }

    /// **Composited back, the fog layer over the clear picture looks like the picture**: what the
    /// split shows before anything is moved is what was traced.
    #[test]
    fn the_fog_layer_over_the_clear_picture_gives_the_picture_back() {
        let (w, h) = (96, 64);
        let wall = wall(w, h);
        let mask = GrayImage::from_fn(w, h, |_, y| image::Luma([if y >= 24 { 255 } else { 0 }]));
        let picture = fogged(&wall, &mask, [180, 185, 190], 0.6);
        let out = separate_regions(&picture, vec![(Kind::Fog, mask)], &GrayImage::new(w, h), &GrayImage::new(w, h), &mut Vec::new());
        let layer = &out.layers[0];
        let mut worst = 0i32;
        for (x, y, p) in picture.enumerate_pixels() {
            let (c, f) = (out.clear.get_pixel(x, y), layer.rgba.get_pixel(x, y));
            let a = f[3] as f32 / 255.0;
            for k in 0..3 {
                let back = (a * f[k] as f32 + (1.0 - a) * c[k] as f32).round() as i32;
                worst = worst.max((back - p[k] as i32).abs());
            }
        }
        assert!(worst <= 3, "fog over clear = the picture (worst {worst})");
    }

    /// **The fog goes on behind an object** (moving the object must leave no hole in the fog):
    /// under the object's mask the fog layer has about the thickness round it, and the picture
    /// keeps the object's own pixels there (its hole is painted later).
    #[test]
    fn the_fog_goes_on_behind_an_object() {
        let (w, h) = (96, 64);
        let mut wall = wall(w, h);
        // A black object in the middle, standing in front of the fog (so not fogged).
        for y in 20..44 {
            for x in 40..56 {
                wall.put_pixel(x, y, image::Rgba([5, 5, 5, 255]));
            }
        }
        let fog_mask = GrayImage::from_fn(w, h, |x, y| image::Luma([if (40..56).contains(&x) && (20..44).contains(&y) { 0 } else { 255 }]));
        let dense = GrayImage::from_fn(w, h, |x, _| image::Luma([if x >= 84 { 255 } else { 0 }]));
        let mut picture = fogged(&wall, &fog_mask, [200, 200, 200], 0.5);
        let thick = fogged(&wall, &dense, [200, 200, 200], 0.92);
        for (x, y, p) in picture.enumerate_pixels_mut() {
            if x >= 84 {
                *p = *thick.get_pixel(x, y);
            }
        }
        let object = GrayImage::from_fn(w, h, |x, y| image::Luma([if (40..56).contains(&x) && (20..44).contains(&y) { 255 } else { 0 }]));
        let all = GrayImage::from_pixel(w, h, image::Luma([255]));
        let out = separate_regions(&picture, vec![(Kind::Fog, all)], &object, &GrayImage::new(w, h), &mut Vec::new());
        let layer = &out.layers[0];
        let (inside, beside) = (layer.rgba.get_pixel(48, 32)[3] as f32 / 255.0, layer.rgba.get_pixel(30, 32)[3] as f32 / 255.0);
        assert!(inside > 0.3, "fog behind the object ({inside:.2})");
        assert!((inside - beside).abs() < 0.15, "about as thick as beside it ({inside:.2} vs {beside:.2})");
        assert_eq!(out.clear.get_pixel(48, 32), picture.get_pixel(48, 32), "the object's pixels are left for the hole painter");
    }

    /// Nothing found, nothing changed.
    #[test]
    fn no_regions_leave_the_picture_as_it_is() {
        let picture = wall(32, 32);
        let out = separate_regions(&picture, Vec::new(), &GrayImage::new(32, 32), &GrayImage::new(32, 32), &mut Vec::new());
        assert!(out.layers.is_empty());
        assert_eq!(out.clear, picture);
        assert!(out.region.iter().all(|v| *v == 0));
    }

    /// **One bank asked as both "fog" and "smoke" is one Fog region**, and a small plume beside
    /// it stays Smoke.
    #[test]
    fn overlapping_instances_merge_and_a_big_bank_is_fog() {
        let (w, h) = (100, 100);
        let bank = GrayImage::from_fn(w, h, |_, y| image::Luma([if y >= 50 { 255 } else { 0 }]));
        let bank2 = GrayImage::from_fn(w, h, |_, y| image::Luma([if y >= 55 { 255 } else { 0 }]));
        let plume = GrayImage::from_fn(w, h, |x, y| image::Luma([if (40..50).contains(&x) && y < 30 { 255 } else { 0 }]));
        let regions = merge_regions(vec![(Kind::Smoke, 0.9, bank2), (Kind::Fog, 0.5, bank), (Kind::Smoke, 0.8, plume)], (w, h));
        assert_eq!(regions.len(), 2);
        assert!(regions.iter().any(|(k, m)| *k == Kind::Fog && m.get_pixel(5, 52)[0] == 255));
        assert!(regions.iter().any(|(k, m)| *k == Kind::Smoke && m.get_pixel(45, 10)[0] == 255 && m.get_pixel(5, 80)[0] == 0));
    }

    /// Tiny or weak instances are dropped.
    #[test]
    fn tiny_instances_are_not_regions() {
        let (w, h) = (200, 200);
        let speck = GrayImage::from_fn(w, h, |x, y| image::Luma([if x < 3 && y < 3 { 255 } else { 0 }]));
        assert!(merge_regions(vec![(Kind::Fog, 0.9, speck)], (w, h)).is_empty());
    }

    /// **Pale or dark** is read against the pixels round the region.
    #[test]
    fn pale_and_dark_regions_are_told_apart() {
        let (w, h) = (64, 64);
        let mask = GrayImage::from_fn(w, h, |x, y| image::Luma([if (20..44).contains(&x) && (20..44).contains(&y) { 255 } else { 0 }]));
        let pale = RgbaImage::from_fn(w, h, |x, y| if mask.get_pixel(x, y)[0] > 0 { image::Rgba([200, 200, 200, 255]) } else { image::Rgba([40, 40, 40, 255]) });
        let dark = RgbaImage::from_fn(w, h, |x, y| if mask.get_pixel(x, y)[0] > 0 { image::Rgba([10, 10, 10, 255]) } else { image::Rgba([120, 120, 120, 255]) });
        assert!(is_pale(&pale, &mask));
        assert!(!is_pale(&dark, &mask));
    }

    #[test]
    fn box_blur_and_min_filter_keep_flat_input_flat() {
        let v = vec![0.5f32; 30 * 20];
        assert!(box_blur(&v, 30, 20, 4).iter().all(|x| (x - 0.5).abs() < 1e-5));
        let mut m = vec![1.0f32; 30 * 20];
        m[10 * 30 + 15] = 0.0;
        let out = min_filter(&m, 30, 20, 2);
        assert_eq!(out[10 * 30 + 13], 0.0);
        assert_eq!(out[10 * 30 + 18], 1.0);
    }
}
