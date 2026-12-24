//! **Sequence \u{25b8} Check Scene\u{2026}**: render small pictures of the current
//! scene in the background, run [`shot_checks::check`] on them, and list the
//! problems. This module is the document-only engine — no UI, no agent verb,
//! no window state. [`crate::app::App`] (`check_scene_start` / `agent_check_scene`)
//! supplies the scene, the spoken spans and a place to report to, and owns the
//! window that lists what came back.
//!
//! Deliberately split so most of it needs no GPU to test: [`sample_frame_numbers`]
//! (which frames are sampled), [`spoken_spans_from_captions_layer`] and
//! [`spoken_spans_from_lines`] (who speaks when), and [`check_rendered_frames`]
//! (what a batch of render attempts — some of which may have failed — turns
//! into). [`check_scene_frames`] is the thin, cancellable loop that actually
//! drives the renderer and hands its attempts to `check_rendered_frames`.

use crate::scene_life::SpokenLine;
use crate::shot_checks::{self, Flag, SampledFrame, SpokenSpan};
use crate::tasks::ProgressSink;
use buzz_export::{ExportSettings, Exporter};
use buzz_jobs::CancelToken;
use buzz_render::GpuPreference;
use buzz_scene::{Layer, Scene};

/// Every how-many-th frame is sampled; the first and last are always in,
/// whatever the spacing lands on.
pub const SAMPLE_STEP: u32 = 6;

/// How wide a sampled frame is rendered, in pixels.
pub const SAMPLE_WIDTH: u32 = 320;

/// **Which frames (counted from 1) of a `total_frames`-long scene are
/// sampled.** Every [`SAMPLE_STEP`]th frame from the first, with the last
/// frame always included even when the spacing does not land on it.
/// `total_frames == 0` samples nothing.
pub fn sample_frame_numbers(total_frames: u32) -> Vec<u32> {
    if total_frames == 0 {
        return Vec::new();
    }
    let mut frames: Vec<u32> = (1..=total_frames).step_by(SAMPLE_STEP as usize).collect();
    if frames.last().copied() != Some(total_frames) {
        frames.push(total_frames);
    }
    frames
}

/// **Spoken spans read off a document's own captions**, when there was no
/// hearing to reuse: `Editor::LIP_SYNC_ALL_LAYER`'s keyframes, each
/// non-blank one labelled with its speaker (see `Editor::lip_sync_all_apply`
/// and `Editor::draw_captions_layer`, which write exactly that).
pub fn spoken_spans_from_captions_layer(layer: &Layer) -> Vec<SpokenSpan> {
    let keys = layer.frames.keyframes();
    let mut spans = Vec::new();
    for (i, k) in keys.iter().enumerate() {
        if k.objects.is_empty() {
            continue;
        }
        let Some(who) = &k.label else { continue };
        let end0 = keys.get(i + 1).map(|n| n.start).unwrap_or(layer.frames.length());
        if end0 <= k.start {
            continue;
        }
        spans.push(SpokenSpan { character: who.clone(), start_frame: k.start + 1, end_frame: end0 });
    }
    spans
}

/// **Spoken spans read off a hearing** (`App::last_hearing`'s lines), with
/// the same frame arithmetic `Editor::lip_sync_all_apply` uses to place its
/// captions (so the two sources agree on where a line falls). A narrator's
/// line, or one with no known speaker, carries no span: nobody's mouth is
/// meant to move for it.
pub fn spoken_spans_from_lines(lines: &[SpokenLine], sound_start: u32, fps: f64) -> Vec<SpokenSpan> {
    lines
        .iter()
        .filter(|l| !l.narrator)
        .filter_map(|l| {
            let who = l.speaker.clone()?;
            let a = sound_start + (l.start * fps).round() as u32;
            let b = (sound_start + (l.end * fps).round() as u32).max(a + 2);
            Some(SpokenSpan { character: who, start_frame: a + 1, end_frame: b })
        })
        .collect()
}

/// What [`check_scene_frames`] (or a test standing in for it) found.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckSceneResult {
    pub flags: Vec<Flag>,
    /// Every sampled frame that rendered, smallest first — also the
    /// thumbnails a report is written with.
    pub frames: Vec<SampledFrame>,
    /// Sampled frame numbers (from 1) the renderer itself could not produce.
    pub failed_frames: Vec<u32>,
}

/// **Result handling, with no GPU in it.** `attempts` is one entry per
/// sampled frame, in the order they were tried: `Ok` the frame that came
/// back, `Err` a frame the renderer failed on. A failure never stops the
/// others from being checked — it becomes a `RenderFailed` flag instead,
/// exactly like a frame the export queue itself could not render.
pub fn check_rendered_frames(scene_number: u32, scene: &Scene, attempts: Vec<(u32, Result<SampledFrame, ()>)>, spoken: &[SpokenSpan]) -> CheckSceneResult {
    let mut frames = Vec::with_capacity(attempts.len());
    let mut failed_frames = Vec::new();
    for (number, attempt) in attempts {
        match attempt {
            Ok(frame) => frames.push(frame),
            Err(()) => failed_frames.push(number),
        }
    }
    let flags = shot_checks::check(scene_number, scene, &frames, spoken, &failed_frames);
    CheckSceneResult { flags, frames, failed_frames }
}

/// **Check Scene's engine**: render [`sample_frame_numbers`]'s frames of
/// `scene` at [`SAMPLE_WIDTH`] through the scene's own camera, and run
/// [`shot_checks::check`] over what came back. Renders from a clone of
/// `scene`, so whatever document it came from is never touched. Reports
/// progress through `progress` and checks `cancel` between frames; `None`
/// means it was cancelled (the caller has nothing worth showing).
pub fn check_scene_frames(scene: &Scene, scene_number: u32, spoken: &[SpokenSpan], gpu: &GpuPreference, progress: &ProgressSink, cancel: &CancelToken) -> Option<CheckSceneResult> {
    let scene = scene.clone();
    let numbers = sample_frame_numbers(scene.frame_count());
    if numbers.is_empty() {
        return Some(check_rendered_frames(scene_number, &scene, Vec::new(), spoken));
    }
    let stage_width = scene.stage().size.width.max(1.0);
    let settings = ExportSettings::scaled(&scene, SAMPLE_WIDTH as f64 / stage_width);

    let mut exporter = match Exporter::new(gpu) {
        Ok(e) => e,
        // No usable GPU: every sampled frame is a render failure, reported
        // the same way one bad frame among many would be.
        Err(_) => {
            let attempts = numbers.iter().map(|&n| (n, Err(()))).collect();
            return Some(check_rendered_frames(scene_number, &scene, attempts, spoken));
        }
    };

    let mut attempts = Vec::with_capacity(numbers.len());
    for (i, &n) in numbers.iter().enumerate() {
        if cancel.is_cancelled() {
            return None;
        }
        progress.set(i as u64, numbers.len() as u64);
        let attempt = exporter
            .render(&scene, n - 1, &settings)
            .map(|f| SampledFrame { frame: n, width: f.width, height: f.height, pixels: f.pixels })
            .map_err(|_| ());
        attempts.push((n, attempt));
    }
    progress.set(numbers.len() as u64, numbers.len() as u64);
    Some(check_rendered_frames(scene_number, &scene, attempts, spoken))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_frame_numbers_always_has_the_first_and_last() {
        assert_eq!(sample_frame_numbers(1), vec![1]);
        assert_eq!(sample_frame_numbers(6), vec![1, 6]);
        assert_eq!(sample_frame_numbers(7), vec![1, 7]);
        let hundred = sample_frame_numbers(100);
        assert_eq!(hundred.first(), Some(&1));
        assert_eq!(hundred.last(), Some(&100));
        // Every sixth frame from 1, until the last one tops it up.
        assert_eq!(hundred, vec![1, 7, 13, 19, 25, 31, 37, 43, 49, 55, 61, 67, 73, 79, 85, 91, 97, 100]);
    }

    #[test]
    fn sample_frame_numbers_of_nothing_is_nothing() {
        assert!(sample_frame_numbers(0).is_empty());
    }

    fn layer_with_captions(entries: &[(u32, Option<&str>, bool)], length: u32) -> Layer {
        use buzz_geom::{Affine, Shape as _};
        use buzz_scene::{LayerKind, Object, ShapeData};
        use peniko::Color;
        use std::sync::Arc;

        let mut layer = Layer::new(buzz_scene::LayerId(1), "Dialogue (Lip Sync All)", LayerKind::Normal);
        while layer.frames.length() < length {
            let n = layer.frames.length();
            layer.frames.insert_frame(n);
        }
        for &(start, label, has_art) in entries {
            layer.frames.insert_blank_keyframe(start);
            if has_art {
                let shape = ShapeData::filled(buzz_geom::Rect::new(0.0, 0.0, 4.0, 4.0).to_path(1e-9), Color::WHITE);
                let obj = Arc::new(Object::shape(buzz_scene::ObjectId(start as u64), shape));
                let _ = Affine::IDENTITY;
                layer.push_object_at(start, obj);
            }
            if let Some(who) = label {
                layer.frames.set_label(start, Some(who.to_string()));
            }
        }
        layer
    }

    #[test]
    fn spoken_spans_from_captions_layer_reads_the_label_up_to_the_next_key() {
        // Guddu speaks frames 0..6 (0-based), then a blank, then Rina 8..12.
        let layer = layer_with_captions(&[(0, Some("Guddu"), true), (6, None, false), (8, Some("Rina"), true), (12, None, false)], 14);
        let spans = spoken_spans_from_captions_layer(&layer);
        assert_eq!(spans, vec![
            SpokenSpan { character: "Guddu".into(), start_frame: 1, end_frame: 6 },
            SpokenSpan { character: "Rina".into(), start_frame: 9, end_frame: 12 },
        ]);
    }

    #[test]
    fn spoken_spans_from_captions_layer_skips_blank_keys_and_unlabelled_ones() {
        let layer = layer_with_captions(&[(0, None, false), (2, None, true)], 10);
        assert!(spoken_spans_from_captions_layer(&layer).is_empty());
    }

    fn line(speaker: Option<&str>, narrator: bool, start: f64, end: f64) -> SpokenLine {
        SpokenLine { speaker: speaker.map(str::to_string), narrator, text: "line".into(), start, end }
    }

    #[test]
    fn spoken_spans_from_lines_matches_the_captions_frame_math() {
        // fps 24, sound starts at frame 10 (0-based): a line from 1.0s to
        // 2.0s is frames 34..58 (0-based), so 1-based start 35, end 58.
        let spans = spoken_spans_from_lines(&[line(Some("Guddu"), false, 1.0, 2.0)], 10, 24.0);
        assert_eq!(spans, vec![SpokenSpan { character: "Guddu".into(), start_frame: 35, end_frame: 58 }]);
    }

    #[test]
    fn spoken_spans_from_lines_skips_narrators_and_unknown_speakers() {
        let lines = [line(None, false, 0.0, 1.0), line(Some("Guddu"), true, 0.0, 1.0)];
        assert!(spoken_spans_from_lines(&lines, 0, 24.0).is_empty());
    }

    fn bare_scene() -> Scene {
        let mut scene = Scene::default();
        scene.stage_mut().background = peniko::Color::from_rgba8(240, 240, 240, 255);
        scene.stage_mut().frame_rate = 24.0;
        scene.stage_mut().size = buzz_geom::Size::new(200.0, 150.0);
        scene
    }

    fn sampled(frame: u32, w: u32, h: u32, rgb: [u8; 3]) -> SampledFrame {
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        for p in pixels.chunks_mut(4) {
            p[0] = rgb[0];
            p[1] = rgb[1];
            p[2] = rgb[2];
            p[3] = 255;
        }
        SampledFrame { frame, width: w, height: h, pixels }
    }

    #[test]
    fn a_failed_frame_is_listed_and_the_rest_still_checked() {
        let scene = bare_scene();
        let bg = [240, 240, 240];
        let attempts = vec![(1, Ok(sampled(1, 4, 4, bg))), (7, Err(())), (13, Ok(sampled(13, 4, 4, bg)))];
        let result = check_rendered_frames(1, &scene, attempts, &[]);
        assert_eq!(result.failed_frames, vec![7]);
        assert_eq!(result.frames.len(), 2);
        assert!(result.flags.iter().any(|f| f.kind == shot_checks::FlagKind::RenderFailed && f.frame == 7), "expected a RenderFailed flag for frame 7, got {:?}", result.flags);
    }

    #[test]
    fn no_failures_means_no_render_failed_flag() {
        let scene = bare_scene();
        let bg = [240, 240, 240];
        let attempts = vec![(1, Ok(sampled(1, 4, 4, bg)))];
        let result = check_rendered_frames(1, &scene, attempts, &[]);
        assert!(result.failed_frames.is_empty());
        assert!(result.flags.iter().all(|f| f.kind != shot_checks::FlagKind::RenderFailed));
    }

    /// The one test that actually renders, through the same `Exporter` the
    /// window will use \u{2014} guarded like `buzz-export`'s own GPU tests
    /// (`headless_motion_blur.rs`'s `with_exporter`): skipped, not failed,
    /// where there is no usable GPU.
    #[test]
    fn check_scene_frames_renders_a_tiny_scene_and_checks_it() {
        let cancel = CancelToken::new();
        let progress = ProgressSink::detached();
        let scene = bare_scene();
        match check_scene_frames(&scene, 1, &[], &GpuPreference::Automatic, &progress, &cancel) {
            Some(result) => {
                assert!(result.failed_frames.is_empty(), "failed frames: {:?}", result.failed_frames);
                assert_eq!(result.frames.len(), sample_frame_numbers(scene.frame_count()).len());
                for f in &result.frames {
                    assert_eq!(f.width, SAMPLE_WIDTH);
                }
            }
            None => panic!("not cancelled, so this should have produced a result"),
        }
    }

    #[test]
    fn check_scene_frames_returns_none_when_cancelled_up_front() {
        let cancel = CancelToken::new();
        cancel.cancel();
        let progress = ProgressSink::detached();
        let scene = bare_scene();
        assert!(check_scene_frames(&scene, 1, &[], &GpuPreference::Automatic, &progress, &cancel).is_none());
    }
}
