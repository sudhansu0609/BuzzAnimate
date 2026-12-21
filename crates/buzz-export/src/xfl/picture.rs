//! Pictures on their way into a `.fla`: a background photograph, a texture
//! poured into a shape.
//!
//! A picture is a `DOMBitmapItem` in the library whose pixels are a file in
//! `bin/`, in one of the two layouts Animate 2024 writes itself (read out of
//! `alaxmi1.fla`, which it saved; docs/FLA_EXPORT_PLAN.md X4):
//!
//! * a **JPEG** exactly as imported, then the picture's frame in twips;
//! * anything else **lossless**: a 24-byte header, then premultiplied ARGB as
//!   one zlib stream cut into 2048-byte chunks, ending at a zero length.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash as _, Hasher as _};
use std::io::Write as _;
use std::sync::Arc;

use buzz_geom::Affine;
use buzz_scene::{ImageAsset, ImageFill};

/// One picture in the library.
pub(super) struct Picture {
    pub name: String,
    pub asset: Arc<ImageAsset>,
    pub smooth: bool,
}

impl Picture {
    /// The file under `bin/` holding its pixels.
    pub fn data_href(&self, index: usize) -> String {
        format!("M {} 1.dat", index + 1)
    }

    pub fn is_jpeg(&self) -> bool {
        !self.asset.painted && plain_jpeg_size(&self.asset.source) == Some((self.asset.width, self.asset.height))
    }

    /// The file itself.
    pub fn data(&self) -> std::io::Result<Vec<u8>> {
        let frame = [0, self.asset.width * 20, 0, self.asset.height * 20];
        if self.is_jpeg() {
            let mut out = self.asset.source.as_ref().clone();
            out.extend(frame.iter().flat_map(|v| v.to_le_bytes()));
            return Ok(out);
        }
        lossless(&self.asset, frame)
    }
}

/// **The pictures the artwork uses**, each named the first time something is
/// drawn with it. Two copies of one picture are one library item.
#[derive(Default)]
pub(super) struct Pictures(RefCell<Book>);

#[derive(Default)]
struct Book {
    /// Library names spoken for, in lower case.
    taken: BTreeSet<String>,
    list: Vec<Picture>,
    by_pixels: BTreeMap<(u32, u32, u64), usize>,
    by_blob: BTreeMap<u64, usize>,
}

impl Pictures {
    pub fn new(taken: BTreeSet<String>) -> Self {
        Self(RefCell::new(Book { taken, ..Book::default() }))
    }

    /// The library name of the picture `fill` draws with, `None` for one
    /// Animate's format has no room for.
    pub fn name(&self, fill: &ImageFill) -> Option<String> {
        let asset = &fill.asset;
        let whole = asset.width as usize * asset.height as usize * 4;
        // The row's length in bytes is a 16-bit number in the file.
        if asset.width == 0 || asset.height == 0 || asset.width * 4 > 0xFFFF || asset.pixels.len() != whole {
            return None;
        }
        let book = &mut *self.0.borrow_mut();
        let index = match book.by_blob.get(&asset.blob_id()) {
            Some(index) => *index,
            None => {
                let mut hash = std::collections::hash_map::DefaultHasher::new();
                asset.pixels.hash(&mut hash);
                let key = (asset.width, asset.height, hash.finish());
                let index = match book.by_pixels.get(&key) {
                    Some(index) => *index,
                    None => {
                        let base = super::file_name(&asset.name);
                        let mut name = base.clone();
                        let mut n = 2;
                        while !book.taken.insert(name.to_lowercase()) {
                            name = format!("{base} ({n})");
                            n += 1;
                        }
                        book.list.push(Picture { name, asset: Arc::clone(asset), smooth: false });
                        book.by_pixels.insert(key, book.list.len() - 1);
                        book.list.len() - 1
                    }
                };
                book.by_blob.insert(asset.blob_id(), index);
                index
            }
        };
        let picture = &mut book.list[index];
        picture.smooth |= fill.smooth;
        Some(picture.name.clone())
    }

    /// Every picture named so far, in order.
    pub fn with<R>(&self, f: impl FnOnce(&[Picture]) -> R) -> R {
        f(&self.0.borrow().list)
    }
}

/// Where the picture's own pixels land once `placed` has placed the fill.
pub(super) fn pixels_to(placed: Affine, fill: &ImageFill) -> Affine {
    placed
        * fill.transform
        * Affine::scale_non_uniform(1.0 / f64::from(fill.asset.width), 1.0 / f64::from(fill.asset.height))
}

/// The `<BitmapFill>` drawing `fill` on a shape placed by `placed`. Its matrix
/// is in twips per pixel (`a="20"` is 1:1), its offset in pixels.
pub(super) fn fill_xml(name: &str, fill: &ImageFill, placed: Affine, pad: &str) -> String {
    let [a, b, c, d, e, f] = pixels_to(placed, fill).as_coeffs();
    let matrix = Affine::new([a * 20.0, b * 20.0, c * 20.0, d * 20.0, e, f]);
    // Clipped is one copy, its edge pixels carried outwards; otherwise the
    // picture repeats.
    let clipped = if fill.tile { "" } else { " bitmapIsClipped=\"true\"" };
    format!(
        "{pad}<BitmapFill bitmapPath=\"{}\"{clipped}>\n{}{pad}</BitmapFill>\n",
        super::escape(name),
        super::matrix_xml(matrix, pad.len() + 2),
    )
}

/// The size of a JPEG Animate can be handed as it is: baseline or extended,
/// 8 bits, grey or three colours. `None` for any other (progressive, CMYK),
/// which goes in lossless.
fn plain_jpeg_size(data: &[u8]) -> Option<(u32, u32)> {
    if !data.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut at = 2;
    loop {
        while *data.get(at)? != 0xFF {
            at += 1;
        }
        while *data.get(at)? == 0xFF {
            at += 1;
        }
        let marker = *data.get(at)?;
        at += 1;
        let length = usize::from(u16::from_be_bytes([*data.get(at)?, *data.get(at + 1)?]));
        match marker {
            0xC0 | 0xC1 => {
                let two = |o: usize| Some(u32::from(u16::from_be_bytes([*data.get(o)?, *data.get(o + 1)?])));
                let (bits, parts) = (*data.get(at + 2)?, *data.get(at + 7)?);
                return (bits == 8 && (parts == 1 || parts == 3)).then_some((two(at + 5)?, two(at + 3)?));
            }
            0xC2 | 0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF | 0xDA | 0xD9 => return None,
            _ => at += length.max(2),
        }
    }
}

fn lossless(asset: &ImageAsset, frame: [u32; 4]) -> std::io::Result<Vec<u8>> {
    let see_through = asset.pixels.chunks_exact(4).any(|p| p[3] != 255);
    let mut argb = Vec::with_capacity(asset.pixels.len());
    for p in asset.pixels.chunks_exact(4) {
        let a = u16::from(p[3]);
        let times = |c: u8| ((u16::from(c) * a + 127) / 255) as u8;
        argb.extend_from_slice(&[p[3], times(p[0]), times(p[1]), times(p[2])]);
    }
    let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    zlib.write_all(&argb)?;
    let zipped = zlib.finish()?;

    let mut out = Vec::with_capacity(zipped.len() + zipped.len() / 1000 + 64);
    for v in [0x0503, (asset.width * 4) as u16, asset.width as u16, asset.height as u16] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend(frame.iter().flat_map(|v| v.to_le_bytes()));
    out.extend_from_slice(&[u8::from(see_through), 1]);
    for chunk in zipped.chunks(2048) {
        out.extend_from_slice(&(chunk.len() as u16).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}
