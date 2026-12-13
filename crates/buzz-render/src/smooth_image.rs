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
