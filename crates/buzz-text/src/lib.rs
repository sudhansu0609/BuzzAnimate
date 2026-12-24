//! Turning a string into vector glyph outlines.
//!
//! Everything in BuzzAnimate is `kurbo::BezPath`, text included: the Text tool
//! does not rasterise glyphs, it lays their *outlines* down as ordinary filled
//! artwork, so text scales, restyles and exports like anything else drawn. This
//! module is the one piece that reads a font and produces those outlines.
//!
//! # Fonts
//!
//! [`available_fonts`] enumerates the faces installed on the system (plus any
//! dropped into an `assets/fonts` folder next to the app), so the Text tool can
//! offer a real picker — English, calligraphy, and Hindi/Devanagari faces all
//! appear by family name. [`outline`] takes an optional family name and renders
//! with it; `None` falls back to a common system default so text works before a
//! font is chosen.
//!
//! # Shaping
//!
//! Latin text is a straight glyph-per-character run, but Devanagari is not:
//! matras reorder, consonants form conjuncts, marks stack. So the outline path
//! runs the string through [`harfrust`] shaping first — it returns positioned
//! glyphs (id + advance + offset) that [`skrifa`] then outlines. The two crates
//! share the exact same `read_fonts::FontRef`, so one font loaded once drives
//! both.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

use buzz_geom::BezPath;
use harfrust::{ShaperData, UnicodeBuffer};
use skrifa::{
    FontRef, GlyphId, MetadataProvider,
    instance::{LocationRef, Size},
    outline::{DrawSettings, OutlinePen},
    raw::FileRef,
    string::StringId,
};

/// Line advance as a multiple of the em size, used to stack lines of text.
const LINE_SPACING: f64 = 1.25;

/// **Bold, italic, both, or neither** — which cut of a family a face is.
///
/// A pair of flags rather than a list of names because that is what a picker
/// offers and what a document should record: "Bold Italic", "Heavy Oblique" and
/// "Black Italic" are three spellings of the same two questions, and a file that
/// stored the spelling would not find the face again on another machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct FontStyle {
    pub bold: bool,
    pub italic: bool,
}

impl FontStyle {
    pub const REGULAR: FontStyle = FontStyle {
        bold: false,
        italic: false,
    };

    pub fn new(bold: bool, italic: bool) -> Self {
        Self { bold, italic }
    }

    /// What to call this cut, in a menu.
    pub fn label(self) -> &'static str {
        match (self.bold, self.italic) {
            (false, false) => "Regular",
            (true, false) => "Bold",
            (false, true) => "Italic",
            (true, true) => "Bold Italic",
        }
    }

    /// Read the two flags out of a face's subfamily name.
    ///
    /// Names are matched case-insensitively and by *word*, so "Semibold" counts
    /// as bold and "Oblique" as italic, while a family called "Bolder" does not
    /// accidentally become one — the check is on the style name, which is a
    /// short controlled vocabulary, not on the family.
    fn from_subfamily(name: &str) -> Self {
        let lower = name.to_ascii_lowercase();
        let bold = lower.contains("bold") || lower.contains("black") || lower.contains("heavy");
        let italic = lower.contains("italic") || lower.contains("oblique");
        Self { bold, italic }
    }
}

/// One font face the Text tool can draw with: a family name, which cut of that
/// family it is, and privately where its bytes live. `devanagari` flags faces
/// that cover Hindi, so the UI can surface them for users who want them.
#[derive(Debug, Clone)]
pub struct FontFace {
    /// The family name shown in the picker, e.g. "Nirmala UI" or "Segoe Script".
    pub family: String,
    /// Which cut of the family this face is.
    pub style: FontStyle,
    /// True if the face has a glyph for अ (U+0905) — i.e. it can render Hindi.
    pub devanagari: bool,
    path: PathBuf,
    index: u32,
}

/// **How lines of text line up with each other.**
///
/// Only visible on text of more than one line — a single line is the same
/// picture whichever edge it is measured from — which is why the whole layout
/// is done relative to the *widest* line rather than to a box: text here has no
/// box, it has words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum TextAlign {
    #[default]
    Left,
    Centre,
    Right,
}

impl TextAlign {
    pub const ALL: [TextAlign; 3] = [TextAlign::Left, TextAlign::Centre, TextAlign::Right];

    pub fn label(self) -> &'static str {
        match self {
            TextAlign::Left => "Left",
            TextAlign::Centre => "Centre",
            TextAlign::Right => "Right",
        }
    }

    /// Where a line `width` wide starts, when the widest line is `widest`.
    fn offset(self, width: f64, widest: f64) -> f64 {
        match self {
            TextAlign::Left => 0.0,
            TextAlign::Centre => (widest - width) / 2.0,
            TextAlign::Right => widest - width,
        }
    }
}

/// **Every face** installed on the system (and under `assets/fonts`), sorted by
/// family and then by cut. Enumerated once and cached, because it reads the name
/// table of every font file on disk.
///
/// Several entries share a family — that is the point: the bold and the italic
/// of one family are separate files, and picking "Bold" means drawing with a
/// different face rather than thickening the regular one.
pub fn available_fonts() -> &'static [FontFace] {
    static FONTS: OnceLock<Vec<FontFace>> = OnceLock::new();
    FONTS.get_or_init(enumerate_fonts)
}

/// One entry per family, for the picker: the family's name, whether it can set
/// Hindi, and which cuts of it are installed.
pub fn font_families() -> &'static [FontFamily] {
    static FAMILIES: OnceLock<Vec<FontFamily>> = OnceLock::new();
    FAMILIES.get_or_init(|| {
        let mut out: Vec<FontFamily> = Vec::new();
        for face in available_fonts() {
            match out.last_mut() {
                Some(family) if family.name.eq_ignore_ascii_case(&face.family) => {
                    family.styles.push(face.style);
                    family.devanagari |= face.devanagari;
                }
                _ => out.push(FontFamily {
                    name: face.family.clone(),
                    devanagari: face.devanagari,
                    styles: vec![face.style],
                }),
            }
        }
        out
    })
}

/// A family and the cuts of it that are actually installed.
#[derive(Debug, Clone)]
pub struct FontFamily {
    pub name: String,
    pub devanagari: bool,
    /// Every cut found, in the order the faces enumerated.
    pub styles: Vec<FontStyle>,
}

impl FontFamily {
    /// Is this cut of the family installed?
    ///
    /// The picker asks before offering it. A family with no italic must not
    /// offer one: there is nothing to draw it with, and a button that changes
    /// nothing is worse than a button that is not there.
    pub fn has(&self, style: FontStyle) -> bool {
        self.styles.contains(&style)
    }

    /// Does the family have any bold cut at all?
    pub fn has_bold(&self) -> bool {
        self.styles.iter().any(|s| s.bold)
    }

    /// Does the family have any italic cut at all?
    pub fn has_italic(&self) -> bool {
        self.styles.iter().any(|s| s.italic)
    }
}

/// The family of this name, if it is installed.
pub fn family(name: &str) -> Option<&'static FontFamily> {
    font_families()
        .iter()
        .find(|f| f.name.eq_ignore_ascii_case(name))
}

/// The outlines of `content` at `size_px` in the named `font` (or a system
/// default when `None`), as one `BezPath` with its first baseline at the origin
/// and text running to the right. Newlines start a new line below. `None` if
/// there is no usable font or the string has no drawable glyphs.
///
/// The winding matches the fill rule glyphs need (`NonZero`), so counters — the
/// holes in "o" and "a" — come out as holes when the path is filled.
pub fn outline(content: &str, size_px: f64, font: Option<&str>) -> Option<BezPath> {
    outline_styled(content, size_px, font, FontStyle::REGULAR, TextAlign::Left)
}

/// The same, in a chosen cut of the family and with the lines lined up.
///
/// A cut the family does not have falls back to the nearest one it does — the
/// regular — rather than refusing to draw: a document written on a machine with
/// the bold installed must still open on one without it.
pub fn outline_styled(
    content: &str,
    size_px: f64,
    font: Option<&str>,
    style: FontStyle,
    align: TextAlign,
) -> Option<BezPath> {
    if content.is_empty() {
        return None;
    }
    let data = resolve_font_for(font, style, content)?;
    let font_ref = FontRef::from_index(data.bytes(), data.index).ok()?;
    let size = Size::new(size_px as f32);
    let location = LocationRef::default();
    let glyphs = font_ref.outline_glyphs();

    let shaper_data = ShaperData::new(&font_ref);
    let shaper = shaper_data.shaper(&font_ref).build();
    let scale = size_px / shaper.units_per_em() as f64;
    let line_height = size_px * LINE_SPACING;

    // Every line is measured before any is drawn, because where a line starts
    // depends on how wide the *widest* one is. Left-aligned text skips the
    // arithmetic entirely and comes out byte-for-byte as it always did.
    let lines: Vec<&str> = content.split('\n').collect();
    let widths: Vec<f64> = if align == TextAlign::Left {
        vec![0.0; lines.len()]
    } else {
        lines
            .iter()
            .map(|line| {
                shape_line(&shaper, line)
                    .glyph_positions()
                    .iter()
                    .map(|pos| pos.x_advance as f64 * scale)
                    .sum::<f64>()
            })
            .collect()
    };
    let widest = widths.iter().copied().fold(0.0f64, f64::max);

    let mut pen = OutlineToPath {
        path: BezPath::new(),
        origin_x: 0.0,
        origin_y: 0.0,
    };
    for (line_index, line) in lines.iter().enumerate() {
        let baseline = line_index as f64 * line_height;
        let mut cursor_x = align.offset(widths[line_index], widest);
        let shaped = shape_line(&shaper, line);
        for (info, pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            pen.origin_x = cursor_x + pos.x_offset as f64 * scale;
            pen.origin_y = baseline - pos.y_offset as f64 * scale;
            if let Some(glyph) = glyphs.get(GlyphId::new(info.glyph_id)) {
                let _ = glyph.draw(DrawSettings::unhinted(size, location), &mut pen);
            }
            cursor_x += pos.x_advance as f64 * scale;
        }
    }

    (!pen.path.elements().is_empty()).then_some(pen.path)
}

/// **One shaped cluster** of a line: the smallest piece of text that can be
/// drawn on its own without breaking the script — a Latin letter, or a whole
/// Devanagari syllable with its conjuncts and matras. See [`outline_clusters`].
#[derive(Debug, Clone)]
pub struct GlyphCluster {
    /// Byte range of the cluster in the `content` passed in.
    pub range: std::ops::Range<usize>,
    /// Which line (split on `\n`) it sits on.
    pub line: usize,
    /// Its outlines, placed exactly where [`outline_styled`] draws them. Empty
    /// for a space.
    pub path: BezPath,
    /// Where the pen stood when the cluster began, and how far it moved.
    pub x: f64,
    pub advance: f64,
}

impl GlyphCluster {
    /// The text the cluster draws.
    pub fn text<'a>(&self, content: &'a str) -> &'a str {
        &content[self.range.clone()]
    }

    /// Whether this cluster is blank space.
    pub fn is_space(&self, content: &str) -> bool {
        self.text(content).chars().all(char::is_whitespace)
    }
}

/// A Devanagari combining sign (matra, nukta, candrabindu, anusvara, visarga,
/// virama, stress marks): never the start of a unit of its own.
fn is_devanagari_mark(c: char) -> bool {
    matches!(c as u32,
        0x0900..=0x0903 | 0x093A..=0x093C | 0x093E..=0x094F | 0x0951..=0x0957 | 0x0962..=0x0963)
}

/// **The outlines of `content`, one piece per shaped cluster.**
///
/// The same layout as [`outline_styled`] (same shaping, same pen, same line
/// stacking and alignment), so drawing every cluster's path at the origin
/// gives exactly the whole string's picture. The clusters come from the
/// **shaping**: glyphs are grouped by the cluster the shaper assigned them,
/// which keeps a reordered matra (ि) with the consonant it is drawn before
/// and a ligated conjunct (क्ष) whole. On top of that, a cluster that ends in
/// a virama or a joiner is merged with the next, and one that begins with a
/// combining sign is merged into the one before — so a half-form conjunct
/// whose glyphs the font left in separate clusters is never split either.
///
/// Empty if there is no font or no text.
pub fn outline_clusters(
    content: &str,
    size_px: f64,
    font: Option<&str>,
    style: FontStyle,
    align: TextAlign,
) -> Vec<GlyphCluster> {
    if content.is_empty() {
        return Vec::new();
    }
    let Some(data) = resolve_font_for(font, style, content) else {
        return Vec::new();
    };
    let Ok(font_ref) = FontRef::from_index(data.bytes(), data.index) else {
        return Vec::new();
    };
    let size = Size::new(size_px as f32);
    let location = LocationRef::default();
    let glyphs = font_ref.outline_glyphs();
    let shaper_data = ShaperData::new(&font_ref);
    let shaper = shaper_data.shaper(&font_ref).build();
    let scale = size_px / shaper.units_per_em() as f64;
    let line_height = size_px * LINE_SPACING;

    let lines: Vec<&str> = content.split('\n').collect();
    let widths: Vec<f64> = lines
        .iter()
        .map(|line| {
            shape_line(&shaper, line)
                .glyph_positions()
                .iter()
                .map(|pos| pos.x_advance as f64 * scale)
                .sum::<f64>()
        })
        .collect();
    let widest = widths.iter().copied().fold(0.0f64, f64::max);

    let mut out: Vec<GlyphCluster> = Vec::new();
    let mut line_start = 0usize;
    for (line_index, line) in lines.iter().enumerate() {
        let baseline = line_index as f64 * line_height;
        let mut cursor_x = align.offset(widths[line_index], widest);
        let shaped = shape_line(&shaper, line);

        // Every cluster start the shaper reported, in text order, and the
        // glyphs drawn for each.
        let mut starts: Vec<usize> = shaped
            .glyph_infos()
            .iter()
            .map(|i| i.cluster as usize)
            .filter(|&c| c < line.len())
            .collect();
        starts.sort_unstable();
        starts.dedup();
        if starts.first() != Some(&0) && !line.is_empty() {
            starts.insert(0, 0);
        }
        let mut pieces: Vec<GlyphCluster> = starts
            .iter()
            .enumerate()
            .map(|(k, &s)| GlyphCluster {
                range: s..starts.get(k + 1).copied().unwrap_or(line.len()),
                line: line_index,
                path: BezPath::new(),
                x: f64::INFINITY,
                advance: 0.0,
            })
            .collect();
        for (info, pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            let at = starts
                .partition_point(|&s| s <= info.cluster as usize)
                .saturating_sub(1);
            if let Some(piece) = pieces.get_mut(at) {
                let mut pen = OutlineToPath {
                    path: std::mem::take(&mut piece.path),
                    origin_x: cursor_x + pos.x_offset as f64 * scale,
                    origin_y: baseline - pos.y_offset as f64 * scale,
                };
                if let Some(glyph) = glyphs.get(GlyphId::new(info.glyph_id)) {
                    let _ = glyph.draw(DrawSettings::unhinted(size, location), &mut pen);
                }
                piece.path = pen.path;
                piece.x = piece.x.min(cursor_x);
                piece.advance += pos.x_advance as f64 * scale;
            }
            cursor_x += pos.x_advance as f64 * scale;
        }

        // Never split a conjunct or a matra, whatever the font did.
        let mut merged: Vec<GlyphCluster> = Vec::new();
        for piece in pieces {
            let text = &line[piece.range.clone()];
            let joins_back = text.chars().next().is_some_and(|c| {
                is_devanagari_mark(c) || c == '\u{200D}' || c == '\u{200C}'
            });
            let joins_on = merged.last().is_some_and(|prev: &GlyphCluster| {
                line[prev.range.clone()]
                    .chars()
                    .last()
                    .is_some_and(|c| c == '\u{094D}' || c == '\u{200D}')
            });
            match merged.last_mut() {
                Some(prev) if (joins_back || joins_on) && !text.starts_with(char::is_whitespace) => {
                    prev.range.end = piece.range.end;
                    prev.path.extend(piece.path.elements().iter().copied());
                    prev.x = prev.x.min(piece.x);
                    prev.advance += piece.advance;
                }
                _ => merged.push(piece),
            }
        }
        for mut piece in merged {
            if !piece.x.is_finite() {
                piece.x = cursor_x;
            }
            piece.range = piece.range.start + line_start..piece.range.end + line_start;
            out.push(piece);
        }
        line_start += line.len() + 1;
    }
    out
}

/// **One contiguous, single-style piece of text** for [`outline_runs`] to lay
/// out — already resolved against whatever base a caller is filling gaps
/// from. Char-indexed into the text's `content` (`chars()` indices,
/// half-open), the same convention as `buzz_scene::TextData::runs`.
///
/// This is a *view* the caller builds, not a run itself: a run only records
/// where it differs from the base, while a span here already knows the face
/// and size it draws in.
#[derive(Debug, Clone, PartialEq)]
pub struct TextSpan {
    pub start: usize,
    pub end: usize,
    pub size: f64,
    pub font: Option<String>,
    pub style: FontStyle,
}

/// **The outlines of `content`, laid out per-character-styled** rather than
/// uniformly — one [`BezPath`] per piece, tagged with which element of
/// `spans` it came from.
///
/// `spans`, if not empty, must be sorted, non-overlapping and cover the whole
/// of `content` — building that partition from `TextData::runs` and its base
/// look (filling every gap between runs with the base) is the caller's job,
/// because only the caller knows what colour each piece should be painted.  An
/// **empty** `spans` lays out the whole string in `size_px`/`font`/`style`
/// instead, which is what makes a single span covering everything in that
/// same look produce **exactly** the picture [`outline_styled`] would — the
/// parity a plain, unstyled text object relies on to look the same whichever
/// function drew it.
///
/// Spans are laid out sequentially along a shared baseline per line, each
/// shaped in its own face and size (advance = that span's own measured
/// width); a line's height is the tallest span drawn on it. The returned
/// `usize` is the position in `spans` the piece came from (`0` for every
/// piece when `spans` was empty), so the caller can gather the pieces of one
/// span into one shape and paint it in that span's own colour — a span that
/// crosses a line break contributes more than one piece, all tagged with the
/// same index.
pub fn outline_runs(
    content: &str,
    size_px: f64,
    font: Option<&str>,
    style: FontStyle,
    align: TextAlign,
    spans: &[TextSpan],
) -> Vec<(BezPath, usize)> {
    if content.is_empty() {
        return Vec::new();
    }
    let chars: Vec<char> = content.chars().collect();

    // An empty `spans` behaves exactly like `outline_styled`: one span, in
    // the base look, covering everything.
    let fallback = [TextSpan {
        start: 0,
        end: chars.len(),
        size: size_px,
        font: font.map(str::to_string),
        style,
    }];
    let spans: &[TextSpan] = if spans.is_empty() { &fallback } else { spans };

    // Line boundaries in the same char indices as `spans`, excluding the
    // newline itself (it still occupies one slot in the index space, which is
    // what the `+ 1` below accounts for).
    let mut lines: Vec<(usize, usize)> = Vec::new();
    let mut at = 0usize;
    for line in content.split('\n') {
        let len = line.chars().count();
        lines.push((at, at + len));
        at += len + 1;
    }

    // Every drawable piece: which line it is on, its own text, its style, and
    // which span it came from — spans are visited in order, so pieces land in
    // reading order within each line.
    struct Piece<'a> {
        line: usize,
        text: String,
        size: f64,
        font: Option<&'a str>,
        style: FontStyle,
        span: usize,
    }
    let mut pieces: Vec<Piece> = Vec::new();
    for (line_index, &(line_start, line_end)) in lines.iter().enumerate() {
        for (span_index, span) in spans.iter().enumerate() {
            let start = span.start.max(line_start);
            let end = span.end.min(line_end);
            if start >= end {
                continue;
            }
            pieces.push(Piece {
                line: line_index,
                text: chars[start..end].iter().collect(),
                size: span.size,
                font: span.font.as_deref(),
                style: span.style,
                span: span_index,
            });
        }
    }

    // Each line's height is set by its tallest span (falling back to the base
    // size for a line with nothing on it), and lines stack directly under one
    // another exactly as `outline_styled` stacks its own uniform lines.
    let line_height: Vec<f64> = (0..lines.len())
        .map(|i| {
            let tallest = pieces
                .iter()
                .filter(|p| p.line == i)
                .map(|p| p.size)
                .fold(0.0f64, f64::max);
            (if tallest > 0.0 { tallest } else { size_px }) * LINE_SPACING
        })
        .collect();
    let baseline: Vec<f64> = {
        let mut acc = 0.0;
        line_height
            .iter()
            .map(|h| {
                let b = acc;
                acc += h;
                b
            })
            .collect()
    };

    // Each line's width, for alignment — each span measured in its own face
    // and size, the way it will actually be drawn.
    let line_width: Vec<f64> = (0..lines.len())
        .map(|i| {
            pieces
                .iter()
                .filter(|p| p.line == i)
                .map(|p| piece_width(&p.text, p.size, p.font, p.style))
                .sum()
        })
        .collect();
    let widest = line_width.iter().copied().fold(0.0f64, f64::max);

    let mut out: Vec<(BezPath, usize)> = Vec::new();
    let mut current_line = usize::MAX;
    let mut cursor_x = 0.0f64;
    for piece in &pieces {
        if piece.line != current_line {
            current_line = piece.line;
            cursor_x = align.offset(line_width[current_line], widest);
        }
        let Some(data) = resolve_font_for(piece.font, piece.style, &piece.text) else {
            continue;
        };
        let Ok(font_ref) = FontRef::from_index(data.bytes(), data.index) else {
            continue;
        };
        let size = Size::new(piece.size as f32);
        let location = LocationRef::default();
        let glyphs = font_ref.outline_glyphs();
        let shaper_data = ShaperData::new(&font_ref);
        let shaper = shaper_data.shaper(&font_ref).build();
        let scale = piece.size / shaper.units_per_em() as f64;
        let baseline_y = baseline[piece.line];
        let shaped = shape_line(&shaper, &piece.text);

        let mut pen = OutlineToPath {
            path: BezPath::new(),
            origin_x: 0.0,
            origin_y: 0.0,
        };
        for (info, pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            pen.origin_x = cursor_x + pos.x_offset as f64 * scale;
            pen.origin_y = baseline_y - pos.y_offset as f64 * scale;
            if let Some(glyph) = glyphs.get(GlyphId::new(info.glyph_id)) {
                let _ = glyph.draw(DrawSettings::unhinted(size, location), &mut pen);
            }
            cursor_x += pos.x_advance as f64 * scale;
        }
        if !pen.path.elements().is_empty() {
            out.push((pen.path, piece.span));
        }
    }
    out
}

/// How far above the baseline this face reaches, in the units of `size_px` —
/// where the first line of a text box sits below the box's top.
pub fn ascent(size_px: f64, font: Option<&str>, style: FontStyle) -> f64 {
    resolve_font_for(font, style, "")
        .and_then(|data| {
            let face = FontRef::from_index(data.bytes(), data.index).ok()?;
            let size = Size::new(size_px as f32);
            Some(f64::from(face.metrics(size, LocationRef::default()).ascent))
        })
        .unwrap_or(size_px * 0.9)
}

/// The advance width of `text` set in its own face and size — one span's
/// share of a line, measured the same way [`measure_styled`] measures a whole
/// line.
fn piece_width(text: &str, size_px: f64, font: Option<&str>, style: FontStyle) -> f64 {
    let Some(data) = resolve_font_for(font, style, text) else {
        return 0.0;
    };
    let Ok(font_ref) = FontRef::from_index(data.bytes(), data.index) else {
        return 0.0;
    };
    let shaper_data = ShaperData::new(&font_ref);
    let shaper = shaper_data.shaper(&font_ref).build();
    let scale = size_px / shaper.units_per_em() as f64;
    shape_line(&shaper, text)
        .glyph_positions()
        .iter()
        .map(|pos| pos.x_advance as f64 * scale)
        .sum()
}

/// The bounding advance width and total height of `content` at `size_px` in the
/// named `font`, for placing a caret or sizing a box. `(0, size_px)` when there
/// is no font. Width is the widest line; height covers every line.
pub fn measure(content: &str, size_px: f64, font: Option<&str>) -> (f64, f64) {
    measure_styled(content, size_px, font, FontStyle::REGULAR)
}

/// The same, in a chosen cut. Alignment does not change the extent — it moves
/// the lines within it — so it is not asked for here.
pub fn measure_styled(
    content: &str,
    size_px: f64,
    font: Option<&str>,
    style: FontStyle,
) -> (f64, f64) {
    let Some(data) = resolve_font_for(font, style, content) else {
        return (0.0, size_px);
    };
    let Ok(font_ref) = FontRef::from_index(data.bytes(), data.index) else {
        return (0.0, size_px);
    };
    let shaper_data = ShaperData::new(&font_ref);
    let shaper = shaper_data.shaper(&font_ref).build();
    let scale = size_px / shaper.units_per_em() as f64;
    let line_height = size_px * LINE_SPACING;

    let lines: Vec<&str> = content.split('\n').collect();
    let width = lines
        .iter()
        .map(|line| {
            let shaped = shape_line(&shaper, line);
            shaped
                .glyph_positions()
                .iter()
                .map(|pos| pos.x_advance as f64 * scale)
                .sum::<f64>()
        })
        .fold(0.0_f64, f64::max);
    let height = (lines.len().max(1) as f64 - 1.0) * line_height + size_px;
    (width, height)
}

/// Shape one line of text: run it through harfrust so complex scripts (Hindi)
/// reorder and combine correctly. `guess_segment_properties` picks the script,
/// direction and language from the characters, so Latin and Devanagari both work
/// without the caller declaring which.
fn shape_line(shaper: &harfrust::Shaper, line: &str) -> harfrust::GlyphBuffer {
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(line);
    buffer.guess_segment_properties();
    shaper.shape(buffer, &[])
}

/// A pen that appends a glyph's contours onto one growing path, offset by the
/// running pen position and flipped in Y (fonts are Y-up, the stage is Y-down).
struct OutlineToPath {
    path: BezPath,
    origin_x: f64,
    origin_y: f64,
}

impl OutlineToPath {
    fn at(&self, x: f32, y: f32) -> (f64, f64) {
        (self.origin_x + x as f64, self.origin_y - y as f64)
    }
}

impl OutlinePen for OutlineToPath {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(self.at(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(self.at(x, y));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let c = self.at(cx, cy);
        let p = self.at(x, y);
        self.path.quad_to(c, p);
    }
    fn curve_to(&mut self, c0x: f32, c0y: f32, c1x: f32, c1y: f32, x: f32, y: f32) {
        let c0 = self.at(c0x, c0y);
        let c1 = self.at(c1x, c1y);
        let p = self.at(x, y);
        self.path.curve_to(c0, c1, p);
    }
    fn close(&mut self) {
        self.path.close_path();
    }
}

/// Font bytes plus the face index within them (0 for a plain `.ttf`, the face
/// number for a `.ttc` collection). Bytes are either a cached system default or
/// a file read on demand and kept alive for the process.
struct ResolvedFont {
    data: FontData,
    index: u32,
}

impl ResolvedFont {
    fn bytes(&self) -> &[u8] {
        self.data.bytes()
    }
}

enum FontData {
    Static(&'static [u8]),
    Shared(Arc<Vec<u8>>),
}

impl FontData {
    fn bytes(&self) -> &[u8] {
        match self {
            FontData::Static(b) => b,
            FontData::Shared(v) => v,
        }
    }
}

/// Pick the bytes to draw with: the named family if it enumerated and its file
/// still reads, otherwise a common system default so text always works.
fn resolve_font(name: Option<&str>, style: FontStyle) -> Option<ResolvedFont> {
    if let Some(name) = name.filter(|n| !n.is_empty()) {
        let of_family = || {
            available_fonts()
                .iter()
                .filter(move |f| f.family.eq_ignore_ascii_case(name))
        };
        // The cut asked for, then the plain one, then whatever the family has:
        // a family installed without its italic still sets the words.
        let face = of_family()
            .find(|f| f.style == style)
            .or_else(|| of_family().find(|f| f.style == FontStyle::REGULAR))
            .or_else(|| of_family().next());
        if let Some(face) = face {
            if let Some(bytes) = load_bytes(&face.path) {
                return Some(ResolvedFont {
                    data: FontData::Shared(bytes),
                    index: face.index,
                });
            }
        }
    }
    default_font().map(|b| ResolvedFont {
        data: FontData::Static(b),
        index: 0,
    })
}

/// **The face to set `content` in**: the one asked for — unless the words
/// hold Devanagari it has no letters for, as the system default (Arial) and
/// most Latin faces have none. Then a Hindi face takes over ([`hindi_family`],
/// in the same cut), so Hindi typed with "Default" chosen comes out as Hindi
/// rather than a row of empty boxes. A Hindi face sets the Latin letters
/// beside it too.
fn resolve_font_for(name: Option<&str>, style: FontStyle, content: &str) -> Option<ResolvedFont> {
    let chosen = resolve_font(name, style)?;
    if !has_devanagari(content) || draws_devanagari(&chosen) {
        return Some(chosen);
    }
    hindi_family()
        .and_then(|family| resolve_font(Some(family), style))
        .filter(draws_devanagari)
        .or(Some(chosen))
}

/// Does `text` hold any Devanagari (the block, and its extension)?
pub fn has_devanagari(text: &str) -> bool {
    text.chars()
        .any(|c| ('\u{0900}'..='\u{097F}').contains(&c) || ('\u{A8E0}'..='\u{A8FF}').contains(&c))
}

fn draws_devanagari(font: &ResolvedFont) -> bool {
    FontRef::from_index(font.bytes(), font.index)
        .ok()
        .is_some_and(|f| f.charmap().map('\u{0915}').is_some())
}

/// **The Hindi face text falls back to**: the first of the well-made ones
/// installed — macOS's Kohinoor Devanagari, Windows's Nirmala UI, Noto on
/// Linux — else any installed family that has Devanagari, never a hidden
/// system one (a name starting with a dot). `None` with no Hindi face at all.
pub fn hindi_family() -> Option<&'static str> {
    static FAMILY: OnceLock<Option<String>> = OnceLock::new();
    FAMILY
        .get_or_init(|| {
            const PREFERRED: &[&str] = &[
                "Kohinoor Devanagari",
                "Devanagari Sangam MN",
                "ITF Devanagari",
                "Devanagari MT",
                "Nirmala UI",
                "Mangal",
                "Noto Sans Devanagari",
                "Lohit Devanagari",
                "Shree Devanagari 714",
                "Arial Unicode MS",
            ];
            let families = font_families();
            PREFERRED
                .iter()
                .find_map(|want| families.iter().find(|f| f.devanagari && f.name.eq_ignore_ascii_case(want)))
                .or_else(|| families.iter().find(|f| f.devanagari && !f.name.starts_with('.')))
                .map(|f| f.name.clone())
        })
        .as_deref()
}

/// **The Hindi face's file**, in its regular cut — its bytes and which face
/// of the file it is (a `.ttc` holds several) — for an interface that wants
/// to show Devanagari in its own text boxes. `None` with no Hindi face.
pub fn hindi_face_bytes() -> Option<(Arc<Vec<u8>>, u32)> {
    let family = hindi_family()?;
    let faces = || available_fonts().iter().filter(move |f| f.family == family);
    let face = faces().find(|f| f.style == FontStyle::REGULAR).or_else(|| faces().next())?;
    Some((load_bytes(&face.path)?, face.index))
}

/// Read a font file once and keep its bytes for the process, so re-editing text
/// in the same face doesn't re-read the file each time.
fn load_bytes(path: &Path) -> Option<Arc<Vec<u8>>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<Vec<u8>>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = cache.lock().ok()?;
    if let Some(bytes) = map.get(path) {
        return Some(bytes.clone());
    }
    let bytes = Arc::new(std::fs::read(path).ok()?);
    map.insert(path.to_path_buf(), bytes.clone());
    Some(bytes)
}

/// A common system font's bytes, found once and cached, used when no family is
/// named. `None` if no candidate exists.
fn default_font() -> Option<&'static [u8]> {
    static FONT: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    FONT.get_or_init(|| {
        const CANDIDATES: &[&str] = &[
            // Windows
            "C:/Windows/Fonts/segoeui.ttf",
            "C:/Windows/Fonts/arial.ttf",
            "C:/Windows/Fonts/tahoma.ttf",
            "C:/Windows/Fonts/verdana.ttf",
            // macOS
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/Library/Fonts/Arial.ttf",
            "/System/Library/Fonts/SFNSRounded.ttf",
            // Linux
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/dejavu/DejaVuSans.ttf",
        ];
        CANDIDATES.iter().find_map(|path| std::fs::read(path).ok())
    })
    .as_deref()
}

/// Walk the OS font directories (and `assets/fonts`), read each file's family
/// name, and return one entry per family, sorted. A `.ttc` collection yields one
/// entry per face it holds.
fn enumerate_fonts() -> Vec<FontFace> {
    let mut faces = Vec::new();
    for dir in font_dirs() {
        collect_dir(&dir, &mut faces, 0);
    }
    // Sorted by family, and within a family by cut, so `font_families` can
    // group by simply walking the list. The de-duplication is now by *face*:
    // one family may legitimately appear four times, but the same cut of it
    // turning up in two font directories should not.
    faces.sort_by(|a, b| {
        a.family
            .to_lowercase()
            .cmp(&b.family.to_lowercase())
            .then((a.style.bold, a.style.italic).cmp(&(b.style.bold, b.style.italic)))
    });
    faces.dedup_by(|a, b| a.family.eq_ignore_ascii_case(&b.family) && a.style == b.style);
    faces
}

/// The directories to scan for fonts on this OS, plus a project-local
/// `assets/fonts` folder so a user can drop in their own `.ttf` files.
fn font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "windows")]
    {
        dirs.push(PathBuf::from("C:/Windows/Fonts"));
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            dirs.push(PathBuf::from(local).join("Microsoft/Windows/Fonts"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        dirs.push(PathBuf::from("/System/Library/Fonts"));
        dirs.push(PathBuf::from("/Library/Fonts"));
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(PathBuf::from(home).join("Library/Fonts"));
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        dirs.push(PathBuf::from("/usr/share/fonts"));
        dirs.push(PathBuf::from("/usr/local/share/fonts"));
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(PathBuf::from(&home).join(".fonts"));
            dirs.push(PathBuf::from(home).join(".local/share/fonts"));
        }
    }
    dirs.push(PathBuf::from("assets/fonts"));
    dirs
}

/// Recurse a directory (bounded depth), adding every font file's faces. Depth is
/// capped so a stray symlink loop can't spin forever.
fn collect_dir(dir: &Path, out: &mut Vec<FontFace>, depth: usize) {
    if depth > 6 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_dir(&path, out, depth + 1);
        } else if is_font_file(&path) {
            read_faces(&path, out);
        }
    }
}

/// True for `.ttf` / `.otf` / `.ttc` files, case-insensitively.
fn is_font_file(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("ttf" | "otf" | "ttc")
    )
}

/// Read every face in a font file and push a [`FontFace`] for each. A plain font
/// is one face at index 0; a `.ttc` collection is several.
fn read_faces(path: &Path, out: &mut Vec<FontFace>) {
    let Ok(bytes) = std::fs::read(path) else {
        return;
    };
    match FileRef::new(&bytes) {
        Ok(FileRef::Font(font)) => {
            if let Some(face) = face_info(&font, path, 0) {
                out.push(face);
            }
        }
        Ok(FileRef::Collection(collection)) => {
            for index in 0..collection.len() {
                if let Ok(font) = collection.get(index) {
                    if let Some(face) = face_info(&font, path, index) {
                        out.push(face);
                    }
                }
            }
        }
        Err(_) => {}
    }
}

/// The family name and Devanagari coverage of one loaded face. `None` if it has
/// no readable family name.
fn face_info(font: &FontRef, path: &Path, index: u32) -> Option<FontFace> {
    let family = font
        .localized_strings(StringId::FAMILY_NAME)
        .english_or_first()
        .map(|s| s.to_string())?;
    if family.trim().is_empty() {
        return None;
    }
    let devanagari = font.charmap().map('\u{0905}').is_some();
    // The subfamily is the face's own name for its cut — "Bold Italic",
    // "Semibold", "Oblique". Absent on a few old files, which are regular.
    let subfamily = font
        .localized_strings(StringId::SUBFAMILY_NAME)
        .english_or_first()
        .map(|s| s.to_string())
        .unwrap_or_default();
    Some(FontFace {
        family,
        style: FontStyle::from_subfamily(&subfamily),
        devanagari,
        path: path.to_path_buf(),
        index,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use buzz_geom::Shape as _;

    #[test]
    fn outlining_text_makes_a_path() {
        let Some(path) = outline("Hi", 48.0, None) else {
            eprintln!("skipping: no system font found");
            return;
        };
        assert!(!path.elements().is_empty(), "outline produced no geometry");
        let bb = path.bounding_box();
        assert!(
            bb.width() > 0.0 && bb.height() > 0.0,
            "text has no extent: {bb:?}"
        );
    }

    #[test]
    fn empty_text_has_no_outline() {
        assert!(outline("", 48.0, None).is_none());
    }

    #[test]
    fn wider_strings_advance_further() {
        let (thin, _) = measure("i", 48.0, None);
        let (wide, _) = measure("wwww", 48.0, None);
        if thin == 0.0 && wide == 0.0 {
            eprintln!("skipping: no system font found");
            return;
        }
        assert!(
            wide > thin,
            "'wwww' ({wide}) should be wider than 'i' ({thin})"
        );
    }

    #[test]
    fn extra_lines_add_height() {
        let (_, one) = measure("one", 48.0, None);
        let (_, three) = measure("one\ntwo\nthree", 48.0, None);
        if one == 48.0 && three == 48.0 {
            // No font: measure returned the (0, size_px) fallback for both.
            return;
        }
        assert!(
            three > one,
            "three lines ({three}) should be taller than one ({one})"
        );
    }

    /// **Hindi with "Default" chosen comes out as Hindi** (user 2026-11-17),
    /// not as the row of empty boxes the default Latin face has for it: the
    /// Hindi face takes over, and sets the Latin letters beside it too.
    #[test]
    fn hindi_in_the_default_face_falls_back_to_a_hindi_face() {
        let Some(hindi) = hindi_family() else {
            eprintln!("skipping: no Devanagari font on this system");
            return;
        };
        let words = "Hello नमस्ते";
        assert_eq!(outline(words, 48.0, None), outline(words, 48.0, Some(hindi)));
        // Latin alone keeps the default face; Devanagari takes the Hindi one.
        // (Compared as resolved fonts: some Hindi faces carry the same Latin letters.)
        let same = |a: &ResolvedFont, b: &ResolvedFont| a.bytes() == b.bytes() && a.index == b.index;
        let default = resolve_font(None, FontStyle::REGULAR);
        let latin = resolve_font_for(None, FontStyle::REGULAR, "Hello");
        match (&default, &latin) {
            (Some(d), Some(l)) => assert!(same(d, l), "Latin alone keeps the default face"),
            (None, None) => {}
            _ => panic!("Latin alone should resolve like the default"),
        }
        let hindi_font = resolve_font(Some(hindi), FontStyle::REGULAR);
        let devanagari = resolve_font_for(None, FontStyle::REGULAR, words);
        if let (Some(h), Some(d)) = (&hindi_font, &devanagari) {
            assert!(same(h, d), "Devanagari text resolves to the Hindi family's font");
        }
        assert!(has_devanagari(words) && !has_devanagari("Hello"));
        assert!(hindi_face_bytes().is_some(), "the interface can have it too");
    }

    #[test]
    fn hindi_shapes_into_outlines() {
        let Some(face) = available_fonts().iter().find(|f| f.devanagari) else {
            eprintln!("skipping: no Devanagari font on this system");
            return;
        };
        // "नमस्ते" — has a matra and a conjunct, so it only renders right if the
        // text is actually shaped rather than laid out codepoint by codepoint.
        let path = outline(
            "\u{0928}\u{092E}\u{0938}\u{094D}\u{0924}\u{0947}",
            64.0,
            Some(&face.family),
        );
        let path = path.expect("Hindi produced no outline");
        assert!(
            !path.elements().is_empty(),
            "Hindi outline is empty in {:?}",
            face.family
        );
    }

    #[test]
    fn enumeration_finds_a_family_that_outlines() {
        let fonts = available_fonts();
        if fonts.is_empty() {
            eprintln!("skipping: no fonts enumerated");
            return;
        }
        // Whatever the first family is, drawing with it by name should work.
        let name = fonts[0].family.clone();
        assert!(
            outline("Hi", 48.0, Some(&name)).is_some(),
            "named font {name:?} produced no outline"
        );
    }
}

#[cfg(test)]
mod style_tests {
    use super::*;

    #[test]
    fn a_subfamily_name_says_which_cut_it_is() {
        let cut = |name| FontStyle::from_subfamily(name);
        assert_eq!(cut("Regular"), FontStyle::REGULAR);
        assert_eq!(cut("Bold"), FontStyle::new(true, false));
        assert_eq!(cut("Italic"), FontStyle::new(false, true));
        assert_eq!(cut("Bold Italic"), FontStyle::new(true, true));
        // The spellings real fonts actually ship with.
        assert_eq!(cut("Semibold"), FontStyle::new(true, false));
        assert_eq!(cut("Oblique"), FontStyle::new(false, true));
        assert_eq!(cut("Black Oblique"), FontStyle::new(true, true));
        assert_eq!(cut(""), FontStyle::REGULAR, "unnamed is regular");
    }

    #[test]
    fn a_cut_knows_what_to_call_itself() {
        assert_eq!(FontStyle::REGULAR.label(), "Regular");
        assert_eq!(FontStyle::new(true, true).label(), "Bold Italic");
    }

    /// A family only offers the cuts it actually has, which is what stops the
    /// picker showing an italic button for a font with no italic.
    #[test]
    fn a_family_reports_only_the_cuts_it_has() {
        let family = FontFamily {
            name: "Test".into(),
            devanagari: false,
            styles: vec![FontStyle::REGULAR, FontStyle::new(true, false)],
        };
        assert!(family.has(FontStyle::REGULAR));
        assert!(family.has_bold());
        assert!(!family.has_italic());
        assert!(!family.has(FontStyle::new(false, true)));
    }

    /// Every face enumerated belongs to a family that lists its cut — the two
    /// views of the same list must agree, or the picker offers a cut that
    /// `resolve_font` cannot find.
    #[test]
    fn families_and_faces_agree() {
        for face in available_fonts() {
            let family = family(&face.family).expect("every face has a family");
            assert!(
                family.has(face.style),
                "{} {} is not listed among its family's cuts",
                face.family,
                face.style.label()
            );
        }
    }

    /// Alignment moves the lines within the block, so a single line is the same
    /// picture however it is aligned.
    #[test]
    fn one_line_looks_the_same_however_it_is_aligned() {
        let Some(left) = outline_styled("Hi", 32.0, None, FontStyle::REGULAR, TextAlign::Left)
        else {
            eprintln!("skipping: no font on this machine");
            return;
        };
        let centred =
            outline_styled("Hi", 32.0, None, FontStyle::REGULAR, TextAlign::Centre).expect("set");
        assert_eq!(
            format!("{:?}", left.to_svg()),
            format!("{:?}", centred.to_svg()),
            "one line has nothing to line up against"
        );
    }

    /// Two lines of different lengths do move, and each alignment moves them
    /// its own way.
    #[test]
    fn alignment_moves_the_shorter_line() {
        use buzz_geom::Shape as _;
        let text = "Wide line here\nshort";
        let Some(left) = outline_styled(text, 32.0, None, FontStyle::REGULAR, TextAlign::Left)
        else {
            eprintln!("skipping: no font on this machine");
            return;
        };
        let centred =
            outline_styled(text, 32.0, None, FontStyle::REGULAR, TextAlign::Centre).expect("set");
        let right =
            outline_styled(text, 32.0, None, FontStyle::REGULAR, TextAlign::Right).expect("set");

        // The block is the same width whichever way it is set — alignment moves
        // lines inside it, it does not stretch it. Measured on the ink, which
        // can overhang a glyph's advance by a pixel or so at the end of a line
        // (the "t" of "short", set flush right): lines align by advance, as
        // Animate's do.
        let width = |p: &BezPath| p.bounding_box().width();
        assert!((width(&left) - width(&centred)).abs() < 2.0);
        assert!((width(&left) - width(&right)).abs() < 2.0);

        // But the pictures differ, and centre sits between the two.
        assert_ne!(left.to_svg(), centred.to_svg());
        assert_ne!(centred.to_svg(), right.to_svg());
    }

    /// Asking for a cut a family does not have still sets the words, in
    /// whatever the family does have.
    #[test]
    fn a_missing_cut_still_draws() {
        let drawn = outline_styled(
            "Hi",
            32.0,
            Some("A Font That Is Not Installed"),
            FontStyle::new(true, true),
            TextAlign::Left,
        );
        if default_font().is_some() {
            assert!(drawn.is_some(), "it falls back rather than refusing");
        }
    }

    /// A single, uniform span covering everything in the base look must draw
    /// exactly the picture `outline_styled` would — that parity is what lets a
    /// plain text object look the same whichever function drew it.
    #[test]
    fn a_single_uniform_span_matches_outline_styled() {
        let text = "Wide line here\nshort";
        let Some(plain) = outline_styled(text, 32.0, None, FontStyle::REGULAR, TextAlign::Centre)
        else {
            eprintln!("skipping: no font on this machine");
            return;
        };

        let spans = [TextSpan {
            start: 0,
            end: text.chars().count(),
            size: 32.0,
            font: None,
            style: FontStyle::REGULAR,
        }];
        let pieces = outline_runs(text, 32.0, None, FontStyle::REGULAR, TextAlign::Centre, &spans);
        let mut combined = BezPath::new();
        for (path, index) in &pieces {
            assert_eq!(*index, 0, "there is only the one span");
            combined.extend(path.elements().iter().copied());
        }
        assert_eq!(combined.to_svg(), plain.to_svg());

        // An empty `spans` behaves the same way, using the base look.
        let via_empty = outline_runs(text, 32.0, None, FontStyle::REGULAR, TextAlign::Centre, &[]);
        let mut combined_empty = BezPath::new();
        for (path, _) in &via_empty {
            combined_empty.extend(path.elements().iter().copied());
        }
        assert_eq!(combined_empty.to_svg(), plain.to_svg());
    }

    /// Two spans of different sizes on one line each come back tagged with
    /// their own index, laid side by side rather than overlapping.
    #[test]
    fn two_spans_lay_out_side_by_side_each_tagged_with_its_own_index() {
        use buzz_geom::Shape as _;
        let text = "Hi!";
        let spans = [
            TextSpan {
                start: 0,
                end: 2,
                size: 32.0,
                font: None,
                style: FontStyle::REGULAR,
            },
            TextSpan {
                start: 2,
                end: 3,
                size: 64.0,
                font: None,
                style: FontStyle::new(true, false),
            },
        ];
        let pieces = outline_runs(text, 32.0, None, FontStyle::REGULAR, TextAlign::Left, &spans);
        if pieces.is_empty() {
            eprintln!("skipping: no font on this machine");
            return;
        }
        let indices: Vec<usize> = pieces.iter().map(|(_, i)| *i).collect();
        assert!(indices.contains(&0) && indices.contains(&1));

        // The second span's piece sits to the right of the first's.
        let first_bb = pieces
            .iter()
            .find(|(_, i)| *i == 0)
            .map(|(p, _)| p.bounding_box());
        let second_bb = pieces
            .iter()
            .find(|(_, i)| *i == 1)
            .map(|(p, _)| p.bounding_box());
        if let (Some(a), Some(b)) = (first_bb, second_bb) {
            assert!(b.x0 >= a.x0, "the second span should start no earlier");
        }
    }
}
