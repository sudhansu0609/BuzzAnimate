//! Smoothly enlarged copies of small pictures.
//!
//! Why this exists: measured with a bare Vello 0.9 scene (no BuzzAnimate code)
//! on the development GPU, a 2x1 black/white picture stretched to 200 px did
//! not interpolate. `Medium` stepped 0 -> 255 at 150 px and `High` gave flat
//! 0 / 127 / 255 runs, so a small smoothed bitmap (the fog gradient-mesh
//! pictures, 24x18 px drawn at ~30x) showed as translucent blocks. Animate
//! draws them bilinearly. We cannot rely on GPU filtering, so when a picture is
//! enlarged a lot we enlarge it ourselves, once, on the CPU, and let the GPU
//! draw the already-smooth copy at about one texel per device pixel.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use buzz_scene::ImageAsset;

/// Above this many device pixels per source pixel the picture is enlarged.
const MAGNIFICATION_THRESHOLD: f64 = 1.5;
/// Longest side, and total pixels, of an enlarged copy.
const MAX_SIDE: u64 = 4096;
const MAX_PIXELS: u64 = 8_388_608;
/// The cache is cleared when the copies it holds pass this many bytes.
const MAX_CACHE_BYTES: usize = 512 * 1024 * 1024;

/// The longest side the renderer can draw: every picture of a frame shares one
/// sheet this size (`MAX_ATLAS_SIZE` in `vello_encoding`), and one that does
/// not fit on it is left out without a word.
const SHEET_SIDE: u32 = 8192;

/// **`asset` at a size that can be drawn**, or `None` when it already is: a
/// picture longer than [`SHEET_SIDE`] a whole number of times smaller, built
/// once. An 8,334 pixel room behind a sofa was simply not there, on the stage,
/// in exports and in the Assets panel (2026-12-24).
pub fn within_the_sheet(asset: &ImageAsset) -> Option<Arc<ImageAsset>> {
    static MADE: OnceLock<Mutex<HashMap<u64, Arc<ImageAsset>>>> = OnceLock::new();
    let times = asset.width.max(asset.height).div_ceil(SHEET_SIDE);
    if times < 2 {
        return None;
    }
    let made = MADE.get_or_init(Default::default);
    if let Some(hit) = made.lock().ok().and_then(|m| m.get(&asset.blob_id()).cloned()) {
        return Some(hit);
    }
    let (w, h) = ((asset.width / times).max(1), (asset.height / times).max(1));
    let small = Arc::new(ImageAsset::from_pixels(asset.id, asset.name.clone(), w, h, Arc::new(shrink(asset, w, h))));
    if let Ok(mut m) = made.lock() {
        if m.values().map(|a| a.pixels.len()).sum::<usize>() + small.pixels.len() > MAX_CACHE_BYTES {
            m.clear();
        }
        m.insert(asset.blob_id(), Arc::clone(&small));
    }
    Some(small)
}

/// Each pixel the mean of those it stands for, weighted by how solid they are.
fn shrink(asset: &ImageAsset, w: u32, h: u32) -> Vec<u8> {
    let (sw, sh, w, h) = (asset.width as usize, asset.height as usize, w as usize, h as usize);
    let src = asset.pixels.as_slice();
    let mut out = vec![0u8; w * h * 4];
    for (y, row) in out.chunks_exact_mut(w * 4).enumerate() {
        let (y0, y1) = (y * sh / h, (y + 1) * sh / h);
        for (x, to) in row.chunks_exact_mut(4).enumerate() {
            let (x0, x1) = (x * sw / w, (x + 1) * sw / w);
            let (mut colour, mut solid) = ([0u32; 3], 0u32);
            for from in (y0..y1).flat_map(|sy| src[(sy * sw + x0) * 4..(sy * sw + x1) * 4].chunks_exact(4)) {
                let a = u32::from(from[3]);
                solid += a;
                for c in 0..3 {
                    colour[c] += u32::from(from[c]) * a;
                }
            }
            if solid > 0 {
                for c in 0..3 {
                    to[c] = ((colour[c] + solid / 2) / solid) as u8;
                }
                let n = ((y1 - y0) * (x1 - x0)) as u32;
                to[3] = ((solid + n / 2) / n) as u8;
            }
        }
    }
    out
}

/// The factor to enlarge by for a magnification of `m` device pixels per
/// source pixel, or `None` when the picture should be drawn as it is.
pub fn factor_for(width: u32, height: u32, m: f64) -> Option<u32> {
    if !(m > MAGNIFICATION_THRESHOLD) || width == 0 || height == 0 {
        return None;
    }
    let mut k = (m.log2().ceil().exp2() as u64).max(2);
    let (w, h) = (u64::from(width), u64::from(height));
    while k >= 2 && (w * k > MAX_SIDE || h * k > MAX_SIDE || w * h * k * k > MAX_PIXELS) {
        k -= 1;
    }
    if k < 2 {
        None
    } else {
        Some(k as u32)
    }
}

/// **How far enlarging this picture still shows**: the biggest step between two
/// neighbouring pixels, in levels of 255. Enlarged that many times each step is
/// one level, the finest a screen can tell, and any further is the same picture
/// in more memory.
///
/// Every picture of a frame shares one sheet of the graphics card's memory, and
/// one that does not fit is not drawn. Ten 30-pixel puffs of fog seen close up
/// were enlarged to eight million pixels each, filled the sheet, and the fog
/// was simply missing (2026-12-24, an imported film against Animate's own
/// picture of it).
pub fn steps_worth_showing(asset: &ImageAsset) -> u32 {
    static KNOWN: OnceLock<Mutex<HashMap<u64, u32>>> = OnceLock::new();
    let known = KNOWN.get_or_init(Default::default);
    if let Some(steps) = known.lock().ok().and_then(|k| k.get(&asset.blob_id()).copied()) {
        return steps;
    }
    let (w, h) = (asset.width as usize, asset.height as usize);
    let px = asset.pixels.as_slice();
    // As laid on the picture beneath it: colour by how solid it is.
    let at = |x: usize, y: usize| {
        let p = &px[(y * w + x) * 4..][..4];
        let a = i32::from(p[3]);
        [i32::from(p[0]) * a / 255, i32::from(p[1]) * a / 255, i32::from(p[2]) * a / 255, a]
    };
    let mut steps = 1;
    'all: for y in 0..h {
        for x in 0..w {
            let here = at(x, y);
            for next in [(x + 1 < w).then(|| at(x + 1, y)), (y + 1 < h).then(|| at(x, y + 1))].into_iter().flatten() {
                steps = (0..4).map(|c| (here[c] - next[c]).abs()).max().unwrap_or(0).max(steps);
            }
            // A crisp picture is enlarged all the way, whatever else is in it.
            if steps >= 128 {
                steps = i32::MAX;
                break 'all;
            }
        }
    }
    let steps = steps as u32;
    if let Ok(mut k) = known.lock() {
        if k.len() > 4096 {
            k.clear();
        }
        k.insert(asset.blob_id(), steps);
    }
    steps
}

/// The enlarged copy of `asset` by `k`, built once per picture and factor.
pub fn enlarged(asset: &ImageAsset, k: u32, tile: bool) -> Arc<ImageAsset> {
    type Key = (u64, u32, bool);
    static CACHE: OnceLock<Mutex<(HashMap<Key, Arc<ImageAsset>>, usize)>> = OnceLock::new();
    let key = (asset.blob_id(), k, tile);
    let cache = CACHE.get_or_init(|| Mutex::new((HashMap::new(), 0)));
    if let Some(hit) = cache.lock().ok().and_then(|c| c.0.get(&key).cloned()) {
        return hit;
    }
    let (w, h) = (asset.width * k, asset.height * k);
    let made = Arc::new(ImageAsset::from_pixels(
        asset.id,
        asset.name.clone(),
        w,
        h,
        Arc::new(upscale(asset, k, tile)),
    ));
    if let Ok(mut c) = cache.lock() {
        let bytes = made.pixels.len();
        if c.1 + bytes > MAX_CACHE_BYTES {
            c.0.clear();
            c.1 = 0;
        }
        c.1 += bytes;
        c.0.insert(key, Arc::clone(&made));
    }
    made
}

/// Bilinear in premultiplied alpha, sampled at pixel centres, back to straight
/// alpha. Premultiplying first keeps transparent edges from fringing dark.
fn upscale(asset: &ImageAsset, k: u32, tile: bool) -> Vec<u8> {
    let (sw, sh) = (asset.width as usize, asset.height as usize);
    let (w, h) = (sw * k as usize, sh * k as usize);
    let src = asset.pixels.as_slice();
    let pre = |x: i64, y: i64| -> [f32; 4] {
        let (x, y) = if tile {
            (x.rem_euclid(sw as i64) as usize, y.rem_euclid(sh as i64) as usize)
        } else {
            (x.clamp(0, sw as i64 - 1) as usize, y.clamp(0, sh as i64 - 1) as usize)
        };
        let i = (y * sw + x) * 4;
        let a = f32::from(src[i + 3]) / 255.0;
        [
            f32::from(src[i]) * a,
            f32::from(src[i + 1]) * a,
            f32::from(src[i + 2]) * a,
            a,
        ]
    };
    let mut out = vec![0u8; w * h * 4];
    let kf = k as f32;
    for oy in 0..h {
        let fy = (oy as f32 + 0.5) / kf - 0.5;
        let y0 = fy.floor();
        let ty = fy - y0;
        let y0 = y0 as i64;
        for ox in 0..w {
            let fx = (ox as f32 + 0.5) / kf - 0.5;
            let x0 = fx.floor();
            let tx = fx - x0;
            let x0 = x0 as i64;
            let (p00, p10) = (pre(x0, y0), pre(x0 + 1, y0));
            let (p01, p11) = (pre(x0, y0 + 1), pre(x0 + 1, y0 + 1));
            let mut m = [0f32; 4];
            for c in 0..4 {
                let top = p00[c] + (p10[c] - p00[c]) * tx;
                let bot = p01[c] + (p11[c] - p01[c]) * tx;
                m[c] = top + (bot - top) * ty;
            }
            let o = (oy * w + ox) * 4;
            let a = m[3];
            if a > 0.0 {
                for c in 0..3 {
                    out[o + c] = (m[c] / a).round().clamp(0.0, 255.0) as u8;
                }
                out[o + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod worth_showing {
    use super::*;

    /// A picture too long for the sheet gets a smaller copy, the same picture;
    /// one that fits is left alone.
    #[test]
    fn a_picture_too_big_for_the_sheet_is_made_to_fit() {
        let picture = |w: u32, h: u32| {
            let pixels = (0..w * h).flat_map(|i| if i % w < w / 2 { [200, 20, 40, 255] } else { [0, 0, 0, 0] }).collect();
            ImageAsset::from_pixels(buzz_scene::ImageId(1), "p", w, h, Arc::new(pixels))
        };
        assert!(within_the_sheet(&picture(SHEET_SIDE, 2)).is_none());
        for (w, h) in [(8334, 11), (SHEET_SIDE * 2 + 1, 7), (5, 9001)] {
            let small = within_the_sheet(&picture(w, h)).expect("too big to draw");
            assert!(small.width.max(small.height) <= SHEET_SIDE, "{}x{}", small.width, small.height);
            assert_eq!(small.pixels.len(), (small.width * small.height * 4) as usize);
            assert_eq!(small.pixels[..4], [200, 20, 40, 255], "colour kept");
            assert_eq!(small.pixels[small.pixels.len() - 1], 0, "clear stays clear");
        }
    }

    /// A soft puff is enlarged only as far as its colours have steps to show;
    /// a crisp picture all the way.
    #[test]
    fn a_soft_picture_needs_few_steps_and_a_crisp_one_all() {
        let picture = |at: fn(u32) -> u8| {
            let pixels: Vec<u8> = (0..64 * 64u32).flat_map(|i| [255, 255, 255, at(i % 64)]).collect();
            ImageAsset::from_pixels(buzz_scene::ImageId(1), "p", 64, 64, std::sync::Arc::new(pixels))
        };
        assert!(steps_worth_showing(&picture(|x| (x * 4) as u8)) <= 8);
        assert!(steps_worth_showing(&picture(|x| if x < 32 { 0 } else { 255 })) >= 128);
    }
}
