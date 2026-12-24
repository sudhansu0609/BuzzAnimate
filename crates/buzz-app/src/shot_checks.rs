//! **I6 — Render Episode, contact sheet, shot checks** (`docs/IMPROVEMENTS_PLAN.md` I6).
//!
//! Pure engine: no UI, no agent verb, no wiring into the export queue. This
//! module takes what a render already produced — a handful of sampled frames,
//! the document that was rendered, and where the dialogue falls — and answers
//! two questions cheaply, without re-rendering anything:
//!
//! * [`check`] — which frames are worth a human's attention (an empty hold, a
//!   mouth that never moves while a line plays, a speaker who has wandered off
//!   camera, a freeze, a frame the exporter itself failed on).
//! * [`contact_sheet`] and [`write_report`] — the human-facing artefacts: a
//!   tiled sheet of the sampled frames, and `report.json` / `report.html`
//!   beside the exports.
//!
//! # Known simplifications
//! - `EmptyFrame` and `Frozen` read only the sampled frames handed in, at
//!   whatever spacing the caller chose (the plan says "every 6 frames").
//! - `OffFrame` and `SilentMouth` are read from the document directly (the
//!   character's own geometry and its mouth chart), not from pixels, and are
//!   looked at through the scene's camera at five moments of each line.

use std::collections::HashMap;
use std::path::Path;

use buzz_geom::Rect;
use buzz_scene::Scene;
use serde::{Deserialize, Serialize};

use crate::scene_life::stage_characters;

/// One small RGBA8 frame sampled from a render.
///
/// `frame` counts from 1, as shown to people. `pixels.len()` must be
/// `width * height * 4`; a frame that does not hold that many bytes is
/// ignored by every check rather than panicking.
#[derive(Debug, Clone, PartialEq)]
pub struct SampledFrame {
    pub frame: u32,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// One character's line, in frames (both ends inclusive, counting from 1).
#[derive(Debug, Clone, PartialEq)]
pub struct SpokenSpan {
    pub character: String,
    pub start_frame: u32,
    pub end_frame: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FlagKind {
    EmptyFrame,
    SilentMouth,
    OffFrame,
    Frozen,
    RenderFailed,
    /// I7 (`character_check`): a fill off the Cast file's palette for that part.
    Colours,
    /// I7: a part symbol missing or added compared to the Cast rig.
    Parts,
    /// I7: a part's line width far off the Cast rig's.
    Lines,
    /// I7: a character's height relative to the scene's others jumped.
    Size,
}

/// One thing in a shot worth a person's look.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Flag {
    pub scene: u32,
    /// Counts from 1, as shown to people.
    pub frame: u32,
    pub kind: FlagKind,
    pub characters: Vec<String>,
    pub message: String,
}

fn dedup(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v.dedup();
    v
}

fn overlaps_range(a0: u32, a1: u32, b0: u32, b1: u32) -> bool {
    a0 <= b1 && b0 <= a1
}

/// Nearly every pixel within `tolerance` of `bg` (a little slack for
/// anti-aliased edges that still read as "empty" to a person).
fn is_background(frame: &SampledFrame, bg: [u8; 3], tolerance: i32) -> bool {
    let n = (frame.width as usize) * (frame.height as usize);
    if n == 0 || frame.pixels.len() < n * 4 {
        return false;
    }
    let mut off = 0usize;
    for i in 0..n {
        let p = &frame.pixels[i * 4..i * 4 + 4];
        let close = (p[0] as i32 - bg[0] as i32).abs() <= tolerance
            && (p[1] as i32 - bg[1] as i32).abs() <= tolerance
            && (p[2] as i32 - bg[2] as i32).abs() <= tolerance;
        if !close {
            off += 1;
        }
    }
    (off as f64) <= (n as f64) * 0.01
}

/// Average per-channel change between two same-sized frames is under one
/// level: close enough to call "no pixel change".
fn pixels_unchanged(a: &SampledFrame, b: &SampledFrame) -> bool {
    if a.width != b.width || a.height != b.height || a.pixels.len() != b.pixels.len() || a.pixels.is_empty() {
        return a.width == b.width && a.height == b.height && a.pixels == b.pixels;
    }
    let mut total: u64 = 0;
    for i in 0..a.pixels.len() {
        total += (a.pixels[i] as i64 - b.pixels[i] as i64).unsigned_abs();
    }
    (total as f64 / a.pixels.len() as f64) < 1.0
}

/// The box round a character's own artwork at `frame` (0-based), in the
/// stage's space. `None` when the character draws nothing there.
///
/// `pub(crate)`: `character_check` (I7) reuses it for the Size check rather
/// than re-walking the layer tree a second way.
pub(crate) fn character_box(scene: &Scene, folder: buzz_scene::LayerId, frame: u32) -> Option<Rect> {
    let mut stack = vec![folder];
    let mut bounds: Option<Rect> = None;
    while let Some(id) = stack.pop() {
        let Some(layer) = scene.layers().get(id) else { continue };
        if !layer.visible {
            continue;
        }
        let inherited = scene.layers().inherited_transform(id, frame);
        for o in layer.objects_at(frame).iter().filter(|o| o.visible) {
            let b = buzz_scene::object::transform_rect(inherited, scene.resolved_bounds(o));
            if b.width() > 0.0 || b.height() > 0.0 {
                bounds = Some(bounds.map_or(b, |u| u.union(b)));
            }
        }
        stack.extend(scene.layers().children_of(id));
    }
    bounds
}

/// **Shot checks** (I6): cheap, pure checks over frames a render already
/// produced, plus the document and who speaks when.
///
/// `failed_frames` are frame numbers (from 1) the export queue itself could
/// not render; each becomes a [`FlagKind::RenderFailed`] with no further
/// analysis (there is nothing to look at).
pub fn check(scene_number: u32, scene: &Scene, frames: &[SampledFrame], spoken: &[SpokenSpan], failed_frames: &[u32]) -> Vec<Flag> {
    let mut flags = Vec::new();
    let fps = scene.stage().frame_rate.max(1.0);

    for &f in failed_frames {
        flags.push(Flag {
            scene: scene_number,
            frame: f,
            kind: FlagKind::RenderFailed,
            characters: Vec::new(),
            message: format!("frame {f} failed to render"),
        });
    }

    let mut sorted: Vec<&SampledFrame> = frames.iter().collect();
    sorted.sort_by_key(|f| f.frame);

    // -- empty frame ---------------------------------------------------
    let bg_rgba = scene.stage().background.to_rgba8().to_u8_array();
    let bg = [bg_rgba[0], bg_rgba[1], bg_rgba[2]];
    let mut i = 0;
    while i < sorted.len() {
        if is_background(sorted[i], bg, 6) {
            let start = i;
            while i + 1 < sorted.len() && is_background(sorted[i + 1], bg, 6) {
                i += 1;
            }
            let span = sorted[i].frame.saturating_sub(sorted[start].frame);
            if span > 12 {
                let characters = dedup(
                    spoken
                        .iter()
                        .filter(|s| overlaps_range(s.start_frame, s.end_frame, sorted[start].frame, sorted[i].frame))
                        .map(|s| s.character.clone())
                        .collect(),
                );
                flags.push(Flag {
                    scene: scene_number,
                    frame: sorted[start].frame,
                    kind: FlagKind::EmptyFrame,
                    characters,
                    message: format!("empty (nothing but the background) for {span} frames from frame {}", sorted[start].frame),
                });
            }
        }
        i += 1;
    }

    // -- frozen: no pixel change for > 2s while a sound plays -----------
    let freeze_threshold = (fps * 2.0).round() as u32;
    let mut i = 0;
    while i + 1 < sorted.len() {
        if pixels_unchanged(sorted[i], sorted[i + 1]) {
            let start = i;
            while i + 1 < sorted.len() && pixels_unchanged(sorted[i], sorted[i + 1]) {
                i += 1;
            }
            let span = sorted[i].frame.saturating_sub(sorted[start].frame);
            let characters = dedup(
                spoken
                    .iter()
                    .filter(|s| overlaps_range(s.start_frame, s.end_frame, sorted[start].frame, sorted[i].frame))
                    .map(|s| s.character.clone())
                    .collect(),
            );
            if span > freeze_threshold && !characters.is_empty() {
                flags.push(Flag {
                    scene: scene_number,
                    frame: sorted[start].frame,
                    kind: FlagKind::Frozen,
                    characters,
                    message: format!("no pixel change for {span} frames while a sound plays, from frame {}", sorted[start].frame),
                });
            }
        } else {
            i += 1;
        }
    }

    // -- silent mouth + off frame, per spoken span -----------------------
    let stage_size = scene.stage().size;
    let stage_rect = Rect::new(0.0, 0.0, stage_size.width, stage_size.height);
    let cast = stage_characters(scene);
    for span in spoken {
        if span.end_frame < span.start_frame || span.start_frame == 0 {
            continue;
        }
        let start0 = span.start_frame - 1;
        let end0 = span.end_frame - 1;
        let Some(ch) = cast.iter().find(|c| c.name == span.character || c.is_speaker(&span.character)) else { continue };

        let seconds = (end0 - start0 + 1) as f64 / fps;
        if seconds > 1.0
            && let Some(rig) = buzz_act::pose::rig_shown(scene, ch.folder, start0)
            && let Some(face) = buzz_act::face::face_of(scene, &rig)
            && let Some(mouth) = face.mouth
        {
            let track = buzz_act::face::chart_track(scene, mouth, start0, end0 + 1);
            if track.len() <= 1 {
                flags.push(Flag {
                    scene: scene_number,
                    frame: span.start_frame,
                    kind: FlagKind::SilentMouth,
                    characters: vec![ch.name.clone()],
                    message: format!("{}'s mouth does not change for {seconds:.1}s while it speaks (from frame {})", ch.name, span.start_frame),
                });
            }
        }

        // Out of view for the whole line: walking in while speaking is fine.
        let moments: Vec<u32> = (0..=4).map(|i| start0 + (end0 - start0) * i / 4).collect();
        let boxes: Vec<Rect> = moments
            .iter()
            .filter_map(|&f| {
                let seen = character_box(scene, ch.folder, f)?;
                Some(buzz_scene::object::transform_rect(scene.camera().transform_at(f, stage_size), seen))
            })
            .collect();
        if !boxes.is_empty() {
            let out = |b: &Rect| {
                let o = b.intersect(stage_rect);
                o.width() <= 0.0 || o.height() <= 0.0
            };
            if boxes.iter().all(out) {
                flags.push(Flag {
                    scene: scene_number,
                    frame: span.start_frame,
                    kind: FlagKind::OffFrame,
                    characters: vec![ch.name.clone()],
                    message: format!("{} speaks at frame {} but is off camera", ch.name, span.start_frame),
                });
            }
        }
    }

    flags
}

// -- contact sheet --------------------------------------------------------

/// One page of a [`contact_sheet`]: the tiled image, and the caption for
/// every cell left to right, top to bottom (empty string for a cell with no
/// frame in it).
#[derive(Debug, Clone, PartialEq)]
pub struct ContactSheetPage {
    pub image: SampledFrame,
    pub captions: Vec<String>,
}

const SHEET_COLS: usize = 3;
const SHEET_ROWS: usize = 4;

/// Tile sampled frames into pages of `SHEET_COLS` × `SHEET_ROWS` cells, in
/// order. `captions[i]` goes with `frames[i]`; a caption list shorter than
/// `frames` leaves the rest blank. Frames of mismatched size to the first one
/// are skipped (never panics, never distorts the sheet).
pub fn contact_sheet(frames: &[SampledFrame], captions: &[String]) -> Vec<ContactSheetPage> {
    let Some(first) = frames.first() else { return Vec::new() };
    let (cw, ch) = (first.width, first.height);
    if cw == 0 || ch == 0 {
        return Vec::new();
    }
    let per_page = SHEET_COLS * SHEET_ROWS;
    let mut pages = Vec::new();
    for page_frames in frames.chunks(per_page) {
        let cells = page_frames.len();
        let rows = cells.div_ceil(SHEET_COLS);
        let mut image = SampledFrame {
            frame: page_frames[0].frame,
            width: cw * SHEET_COLS as u32,
            height: ch * rows as u32,
            pixels: vec![0u8; (cw * SHEET_COLS as u32 * ch * rows as u32 * 4) as usize],
        };
        let mut captions_out = Vec::with_capacity(cells);
        for (i, f) in page_frames.iter().enumerate() {
            let col = (i % SHEET_COLS) as u32;
            let row = (i / SHEET_COLS) as u32;
            if f.width == cw && f.height == ch {
                blit(&mut image, f, col * cw, row * ch);
            }
            let offset = pages.len() * per_page + i;
            captions_out.push(captions.get(offset).cloned().unwrap_or_default());
        }
        pages.push(ContactSheetPage { image, captions: captions_out });
    }
    pages
}

fn blit(into: &mut SampledFrame, from: &SampledFrame, x: u32, y: u32) {
    for row in 0..from.height {
        let dst_y = y + row;
        if dst_y >= into.height {
            break;
        }
        let width = from.width.min(into.width.saturating_sub(x));
        if width == 0 {
            break;
        }
        let src = (row * from.width * 4) as usize;
        let dst = ((dst_y * into.width + x) * 4) as usize;
        let bytes = (width * 4) as usize;
        into.pixels[dst..dst + bytes].copy_from_slice(&from.pixels[src..src + bytes]);
    }
}

// -- report ----------------------------------------------------------------

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn write_png(path: &Path, frame: &SampledFrame) -> std::io::Result<()> {
    let file = std::fs::File::create(path)?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), frame.width, frame.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .map_err(std::io::Error::other)?
        .write_image_data(&frame.pixels)
        .map_err(std::io::Error::other)
}

/// Write `report.json` and `report.html` into `dir` (created if it does not
/// exist): one row per flag, with a thumbnail when `thumbs` has one keyed by
/// `(scene, frame)`. All text is HTML-escaped.
pub fn write_report(dir: &Path, flags: &[Flag], thumbs: &HashMap<(u32, u32), SampledFrame>) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;

    let json = serde_json::to_string_pretty(flags).map_err(std::io::Error::other)?;
    std::fs::write(dir.join("report.json"), json)?;

    let mut rows = String::new();
    for (i, flag) in flags.iter().enumerate() {
        let mut thumb_cell = String::from("&nbsp;");
        if let Some(frame) = thumbs.get(&(flag.scene, flag.frame)) {
            let name = format!("thumb_{i}.png");
            write_png(&dir.join(&name), frame)?;
            thumb_cell = format!("<img src=\"{}\" width=\"120\">", escape_html(&name));
        }
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{}/{}</td><td>{:?}</td><td>{}</td><td>{}</td></tr>\n",
            thumb_cell,
            flag.scene,
            flag.frame,
            flag.kind,
            escape_html(&flag.characters.join(", ")),
            escape_html(&flag.message),
        ));
    }
    let html = format!(
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>Render Report</title></head><body>\n\
         <table border=\"1\"><tr><th>thumb</th><th>scene/frame</th><th>kind</th><th>characters</th><th>message</th></tr>\n{rows}</table>\n\
         </body></html>\n"
    );
    std::fs::write(dir.join("report.html"), html)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use buzz_scene::{Layer, LayerKind, LayerId, Object, ShapeData, SymbolId, SymbolKind};
    use buzz_geom::{Affine, Shape as _};
    use peniko::Color;
    use std::sync::Arc;

    fn solid(frame: u32, w: u32, h: u32, rgb: [u8; 3]) -> SampledFrame {
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        for p in pixels.chunks_mut(4) {
            p[0] = rgb[0];
            p[1] = rgb[1];
            p[2] = rgb[2];
            p[3] = 255;
        }
        SampledFrame { frame, width: w, height: h, pixels }
    }

    fn bare_scene() -> Scene {
        let mut scene = Scene::default();
        scene.stage_mut().background = Color::from_rgba8(240, 240, 240, 255);
        scene.stage_mut().frame_rate = 24.0;
        scene.stage_mut().size = buzz_geom::Size::new(200.0, 150.0);
        scene
    }

    /// A chart symbol whose frame `f` draws a bar `heights[f]` tall (copied
    /// from `scene_life`'s own test helper: this module cannot see a private
    /// `fn` in another module).
    fn chart(scene: &mut Scene, name: &str, heights: &[f64]) -> SymbolId {
        let id = scene.add_symbol(name, SymbolKind::Graphic, None);
        let layer = scene.library().get(id).unwrap().layers.iter().next().unwrap().id;
        let objects: Vec<_> = heights
            .iter()
            .map(|h| Arc::new(Object::shape(scene.next_object_id(), ShapeData::filled(buzz_geom::Rect::new(0.0, 0.0, 20.0, h.max(0.5)).to_path(1e-9), Color::WHITE))))
            .collect();
        scene.library_mut().update(id, |s| {
            s.layers.update(layer, |l| {
                for (f, o) in objects.into_iter().enumerate() {
                    l.frames.insert_keyframe(f as u32);
                    l.frames.set_objects(f as u32, vec![o]);
                }
            });
        });
        id
    }

    /// A lifted character with one "Hips" shape at `hips` and nothing else:
    /// enough for [`character_box`] (so `OffFrame`), not enough for a face.
    fn lifted_character(name: &str, hips: buzz_geom::Rect) -> (Scene, LayerId) {
        let mut asset = Scene::default();
        let staged_hips = asset.add_layer("Hips", LayerKind::Normal);
        asset.add_shape(staged_hips, ShapeData::filled(hips.to_path(1e-9), Color::WHITE));
        let layers = asset.stage_layers().clone();
        for id in asset.stage_layers().iter().map(|l| l.id).collect::<Vec<_>>() {
            asset.remove_layer(id);
        }
        let pose = asset.add_symbol(name, SymbolKind::Graphic, None);
        *asset.library_mut().layers_mut(pose).unwrap() = layers;

        let mut scene = Scene::default();
        scene.set_frame_count(60);
        let lifted = buzz_act::pose::lift_character(&mut scene, &asset, pose, pose, &format!("Cast/Series/{name}")).expect("lifts");
        for l in &lifted.layers {
            scene.update_layer(*l, |layer| {
                while layer.frames.length() < 60 {
                    let n = layer.frames.length();
                    layer.frames.insert_frame(n);
                }
            });
        }
        (scene, lifted.folder)
    }

    /// A lifted character with a "Hips" shape at `hips` and a "Head" that
    /// follows it, holding a `Mouth` chart (`mouth_heights.len()` frames).
    fn lifted_character_with_mouth(name: &str, hips: buzz_geom::Rect, mouth_heights: &[f64]) -> (Scene, LayerId) {
        let mut asset = Scene::default();
        let mouth = chart(&mut asset, "mouths", mouth_heights);
        let head = asset.add_symbol("Head", SymbolKind::Graphic, None);
        let mo = Object::instance_of(asset.next_object_id(), mouth);
        let m_id = LayerId(asset.next_object_id().0);
        asset.library_mut().update(head, |s| {
            let mut layer = Layer::new(m_id, "Mouth", LayerKind::Normal);
            layer.push_object_at(0, Arc::new(mo));
            s.layers.push_front(layer);
        });

        let mut staged = asset.clone();
        for id in staged.stage_layers().iter().map(|l| l.id).collect::<Vec<_>>() {
            staged.remove_layer(id);
        }
        let hips_layer = staged.add_layer("Hips", LayerKind::Normal);
        staged.add_shape(hips_layer, ShapeData::filled(hips.to_path(1e-9), Color::WHITE));
        let head_layer = staged.add_layer("Head", LayerKind::Normal);
        staged.add_instance_at(head_layer, 0, head, Affine::IDENTITY);
        staged.set_follows(head_layer, Some(hips_layer), 0);
        let layers = staged.stage_layers().clone();

        let pose = asset.add_symbol(name, SymbolKind::Graphic, None);
        *asset.library_mut().layers_mut(pose).unwrap() = layers;

        let mut scene = Scene::default();
        scene.set_frame_count(60);
        let lifted = buzz_act::pose::lift_character(&mut scene, &asset, pose, pose, &format!("Cast/Series/{name}")).expect("lifts");
        for l in &lifted.layers {
            scene.update_layer(*l, |layer| {
                while layer.frames.length() < 60 {
                    let n = layer.frames.length();
                    layer.frames.insert_frame(n);
                }
            });
        }
        (scene, lifted.folder)
    }

    #[test]
    fn render_failed_flags_every_listed_frame() {
        let scene = bare_scene();
        let flags = check(1, &scene, &[], &[], &[5, 9]);
        assert_eq!(flags.len(), 2);
        assert!(flags.iter().all(|f| f.kind == FlagKind::RenderFailed));
        assert!(flags.iter().any(|f| f.frame == 5));
        assert!(flags.iter().any(|f| f.frame == 9));
    }

    #[test]
    fn empty_frame_flagged_past_twelve_frames_of_background() {
        let scene = bare_scene();
        let bg = [240, 240, 240];
        let frames: Vec<SampledFrame> = (1..=20u32).step_by(6).map(|f| solid(f, 4, 4, bg)).collect();
        let flags = check(1, &scene, &frames, &[], &[]);
        assert!(flags.iter().any(|f| f.kind == FlagKind::EmptyFrame), "expected an EmptyFrame flag, got {flags:?}");
    }

    #[test]
    fn empty_frame_silent_on_a_clean_short_hold() {
        let scene = bare_scene();
        let bg = [240, 240, 240];
        // Only two samples 6 frames apart: span is 6, never past 12.
        let frames = vec![solid(1, 4, 4, bg), solid(7, 4, 4, bg)];
        let flags = check(1, &scene, &frames, &[], &[]);
        assert!(flags.iter().all(|f| f.kind != FlagKind::EmptyFrame));
    }

    #[test]
    fn frozen_flagged_while_a_sound_plays() {
        let scene = bare_scene();
        let same = [10, 20, 30];
        // fps 24 -> freeze threshold just over 48 frames; sample every 6 up to 60.
        let frames: Vec<SampledFrame> = (1..=60u32).step_by(6).map(|f| solid(f, 4, 4, same)).collect();
        let spoken = vec![SpokenSpan { character: "Guddu".into(), start_frame: 1, end_frame: 60 }];
        let flags = check(1, &scene, &frames, &spoken, &[]);
        assert!(flags.iter().any(|f| f.kind == FlagKind::Frozen), "expected Frozen, got {flags:?}");
    }

    #[test]
    fn frozen_silent_with_no_sound_playing() {
        let scene = bare_scene();
        let same = [10, 20, 30];
        let frames: Vec<SampledFrame> = (1..=60u32).step_by(6).map(|f| solid(f, 4, 4, same)).collect();
        let flags = check(1, &scene, &frames, &[], &[]);
        assert!(flags.iter().all(|f| f.kind != FlagKind::Frozen));
    }

    #[test]
    fn off_frame_flagged_when_the_speaker_is_outside_the_stage() {
        let (scene, _folder) = lifted_character("Guddu", buzz_geom::Rect::new(5000.0, 5000.0, 5020.0, 5140.0));
        let spoken = vec![SpokenSpan { character: "Guddu".into(), start_frame: 1, end_frame: 48 }];
        let flags = check(1, &scene, &[], &spoken, &[]);
        assert!(flags.iter().any(|f| f.kind == FlagKind::OffFrame), "expected OffFrame, got {flags:?}");
    }

    #[test]
    fn off_frame_silent_when_the_speaker_is_on_stage() {
        let (scene, _folder) = lifted_character("Guddu", buzz_geom::Rect::new(0.0, 100.0, 20.0, 140.0));
        let spoken = vec![SpokenSpan { character: "Guddu".into(), start_frame: 1, end_frame: 48 }];
        let flags = check(1, &scene, &[], &spoken, &[]);
        assert!(flags.iter().all(|f| f.kind != FlagKind::OffFrame), "did not expect OffFrame, got {flags:?}");
    }

    /// At least `Viseme::COUNT` (10) frames, or `face_of` will not recognise
    /// this as a mouth chart at all.
    const MOUTH_HEIGHTS: [f64; 10] = [1.0, 8.0, 6.0, 10.0, 7.0, 5.0, 4.0, 2.0, 3.0, 6.0];

    #[test]
    fn silent_mouth_flagged_when_the_chart_never_changes() {
        let (scene, folder) = lifted_character_with_mouth("Lalten", buzz_geom::Rect::new(0.0, 100.0, 20.0, 140.0), &MOUTH_HEIGHTS);
        let ch = stage_characters(&scene).into_iter().find(|c| c.folder == folder).unwrap();
        let spoken = vec![SpokenSpan { character: ch.name.clone(), start_frame: 1, end_frame: 48 }];
        let flags = check(1, &scene, &[], &spoken, &[]);
        assert!(flags.iter().any(|f| f.kind == FlagKind::SilentMouth), "expected SilentMouth, got {flags:?}");
    }

    #[test]
    fn silent_mouth_silent_when_the_chart_keeps_changing() {
        let (mut scene, folder) = lifted_character_with_mouth("Lalten", buzz_geom::Rect::new(0.0, 100.0, 20.0, 140.0), &MOUTH_HEIGHTS);
        let ch = stage_characters(&scene).into_iter().find(|c| c.folder == folder).unwrap();
        let view = buzz_act::pose::rig_shown(&scene, ch.folder, 0).unwrap();
        let face = buzz_act::face::face_of(&scene, &view).unwrap();
        buzz_act::face::put_chart_keys(&mut scene, &face, face.mouth.unwrap(), &[(0, 0), (6, 1), (12, 2), (18, 3), (24, 4), (30, 5)]);
        let spoken = vec![SpokenSpan { character: ch.name.clone(), start_frame: 1, end_frame: 48 }];
        let flags = check(1, &scene, &[], &spoken, &[]);
        assert!(flags.iter().all(|f| f.kind != FlagKind::SilentMouth), "did not expect SilentMouth, got {flags:?}");
    }

    #[test]
    fn contact_sheet_builds_one_page_with_captions() {
        let frames: Vec<SampledFrame> = (1..=3u32).map(|f| solid(f, 2, 2, [1, 2, 3])).collect();
        let captions = vec!["first".to_string(), "middle".to_string(), "last".to_string()];
        let pages = contact_sheet(&frames, &captions);
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].captions, captions);
        assert_eq!(pages[0].image.width, 2 * SHEET_COLS as u32);
    }

    #[test]
    fn report_escapes_html_in_messages_and_characters() {
        let dir = std::env::temp_dir().join(format!("buzz_shot_checks_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let flags = vec![Flag {
            scene: 1,
            frame: 1,
            kind: FlagKind::EmptyFrame,
            characters: vec!["<Tom & Jerry>".to_string()],
            message: "<script>alert('x')</script>".to_string(),
        }];
        write_report(&dir, &flags, &HashMap::new()).unwrap();
        let html = std::fs::read_to_string(dir.join("report.html")).unwrap();
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("&amp;"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn off_frame_looks_through_the_camera_and_forgives_walking_in() {
        let off = |scene: &Scene| {
            let spoken = vec![SpokenSpan { character: "Guddu".into(), start_frame: 1, end_frame: 48 }];
            check(1, scene, &[], &spoken, &[]).iter().any(|f| f.kind == FlagKind::OffFrame)
        };
        let key = |frame, x, zoom| {
            let mut k = buzz_scene::CameraKey::new(frame, buzz_geom::Point::new(x, 200.0));
            k.zoom = zoom;
            k
        };
        let (mut scene, _) = lifted_character("Guddu", buzz_geom::Rect::new(0.0, 100.0, 20.0, 140.0));
        // On the stage, but the camera is zoomed in on the other side of it.
        *scene.camera_mut() = buzz_scene::CameraTrack::from_parts(vec![key(0, 500.0, 8.0)], true, 0.0);
        assert!(off(&scene));
        // The camera reaches them while they speak.
        *scene.camera_mut() = buzz_scene::CameraTrack::from_parts(vec![key(0, 500.0, 8.0), key(24, 10.0, 1.0)], true, 0.0);
        assert!(!off(&scene));
        // Off the stage, with the camera pulled back far enough to show them.
        let (mut scene, _) = lifted_character("Guddu", buzz_geom::Rect::new(700.0, 100.0, 720.0, 140.0));
        assert!(off(&scene));
        *scene.camera_mut() = buzz_scene::CameraTrack::from_parts(vec![key(0, 275.0, 0.3)], true, 0.0);
        assert!(!off(&scene));
    }
}
