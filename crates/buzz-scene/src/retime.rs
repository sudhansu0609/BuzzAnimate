//! **I3 — Retime and Spacing.** Pure functions over a [`Scene`]: no UI, no
//! commands, no agent verb — those wrap these.
//!
//! **Retime** rescales a frame range to a new length, about its first frame:
//! `docs/IMPROVEMENTS_PLAN.md` § I3. **Spacing** writes an easing (or, for
//! [`Spacing::HoldEnds`], two extra holding keys) onto every tween that starts
//! inside a selection.

use crate::{Easing, Keyframe, LayerId, LayerTimeline, Scene};

/// What [`retime`] did, layer by layer.
#[derive(Debug, Clone, PartialEq)]
pub struct RetimeReport {
    /// Layers actually touched (a layer shorter than `from` is skipped).
    pub layers: Vec<LayerId>,
    /// The selected range's frame count before retiming (`to - from + 1`).
    pub old_length: u32,
    /// The range's frame count afterwards: `new_len`.
    pub new_length: u32,
    /// `new_length - old_length`: how far every frame after the range moved.
    pub delta: i64,
}

/// **Retime**: scale the frame range `from..=to` (inclusive at both ends) to
/// `new_len` frames total, about `from`.
///
/// A key's distance from the anchor, `start - from`, is scaled by
/// `k = (new_len - 1) / (to - from)`, so `from` itself never moves and the
/// key that was at `to` lands exactly on the range's new last frame,
/// `from + new_len - 1`. Every keyframe moves to `round(from + (start -
/// from) * k)`; two keys landing on the same frame keep the later one (the
/// one with the higher original `start`). Tweens and their easing travel
/// with their keyframe unchanged. Frames after `to` shift by
/// `new_len - (to - from + 1)`, on every layer in `layers` — the same rule
/// [`LayerTimeline::insert_frame`]/[`LayerTimeline::remove_frame`] follow.
///
/// A layer shorter than `from` has nothing in the range and is left alone,
/// silently; one that reaches into the range but not all the way to `to` is
/// retimed only as far as it goes. Errors, changing nothing, when `layers` is
/// empty, the range is empty (`to <= from`) or `new_len` is zero.
pub fn retime(scene: &mut Scene, layers: &[LayerId], from: u32, to: u32, new_len: u32) -> Result<RetimeReport, String> {
    if layers.is_empty() {
        return Err("no layers selected to retime".to_string());
    }
    if to <= from {
        return Err("the retimed range must be at least one frame".to_string());
    }
    if new_len == 0 {
        return Err("the new length must be at least one frame".to_string());
    }
    let old_gap = to - from;
    let old_len = old_gap + 1;
    let k = f64::from(new_len - 1) / f64::from(old_gap);
    let delta = i64::from(new_len) - i64::from(old_len);
    let last_in_range = from + new_len - 1;

    let mut touched = Vec::new();
    for &layer in layers {
        let Some(layer_ref) = scene.layers().get(layer) else {
            continue;
        };
        if from >= layer_ref.frames.length() {
            // Nothing of this layer's own span falls inside the range.
            continue;
        }
        touched.push(layer);

        scene.update_layer(layer, |l| {
            // A range starting part-way through a span needs a keyframe of
            // its own first, so there is something to anchor and move.
            l.frames.insert_keyframe(from);

            let length = l.frames.length();
            let to_eff = to.min(length - 1);

            let before: Vec<Keyframe> = l.frames.keyframes().iter().filter(|k| k.start < from).cloned().collect();
            let after: Vec<Keyframe> = l
                .frames
                .keyframes()
                .iter()
                .filter(|k| k.start > to_eff)
                .cloned()
                .map(|mut k| {
                    k.start = (i64::from(k.start) + delta).max(0) as u32;
                    k
                })
                .collect();

            // In-range keys, mapped and deduplicated by destination frame —
            // later original keys (processed last, in ascending `start`
            // order) overwrite earlier ones landing on the same frame.
            let mut mapped: std::collections::BTreeMap<u32, Keyframe> = std::collections::BTreeMap::new();
            for mut moved in l.frames.keyframes().iter().filter(|k| k.start >= from && k.start <= to_eff).cloned() {
                let new_start = map_start(moved.start, from, k).min(last_in_range);
                moved.start = new_start;
                mapped.insert(moved.start, moved);
            }

            let mut all: Vec<Keyframe> = before;
            all.extend(mapped.into_values());
            all.extend(after);
            // A layer that ends inside the range ends at the same place in it.
            let new_total = if length > to {
                (i64::from(length) + delta).max(1) as u32
            } else {
                map_start(length - 1, from, k).min(last_in_range) + 1
            };
            l.frames = LayerTimeline::from_parts(all, new_total);
        });
    }

    if touched.is_empty() {
        return Err("none of the selected layers reach the retimed range".to_string());
    }

    Ok(RetimeReport {
        layers: touched,
        old_length: old_len,
        new_length: new_len,
        delta,
    })
}

/// `round(from + (start - from) * k)`.
fn map_start(start: u32, from: u32, k: f64) -> u32 {
    let mapped = f64::from(from) + f64::from(start - from) * k;
    mapped.round().max(f64::from(from)) as u32
}

/// Spacing presets written onto a tween's easing (`docs/IMPROVEMENTS_PLAN.md`
/// § I3). "Favour" is a strong custom-ease bezier towards that key — most of
/// the span's drawn positions sit close to it — and is therefore distinct
/// from the plain `EaseIn`/`EaseOut` slider presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Spacing {
    Even,
    EaseIn,
    EaseOut,
    EaseBoth,
    FavourFirst,
    FavourLast,
    HoldEnds,
}

/// The [`Easing`] a non-structural [`Spacing`] preset writes.
/// [`Spacing::HoldEnds`] is structural — it adds keyframes rather than
/// setting an easing — and has no `Easing` of its own; this answers
/// [`Easing::Linear`] for it, which is what the untouched middle of a held
/// tween travels on.
pub fn spacing_easing(spacing: Spacing) -> Easing {
    match spacing {
        Spacing::Even => Easing::Linear,
        Spacing::EaseIn => Easing::Strength(-100.0),
        Spacing::EaseOut => Easing::Strength(100.0),
        Spacing::EaseBoth => Easing::CubicBezier { x1: 0.42, y1: 0.0, x2: 0.58, y2: 1.0 },
        Spacing::FavourFirst => Easing::CubicBezier { x1: 0.9, y1: 0.0, x2: 1.0, y2: 0.3 },
        Spacing::FavourLast => Easing::CubicBezier { x1: 0.0, y1: 0.7, x2: 0.1, y2: 1.0 },
        Spacing::HoldEnds => Easing::Linear,
    }
}

/// **Spacing**: write `spacing` onto every tween that starts inside
/// `from..to` (half-open), on every layer in `layers`. Returns how many
/// tweens were changed.
///
/// [`Spacing::HoldEnds`] is different in kind: instead of an easing, it
/// inserts two extra keyframes per qualifying tween — a copy of the start
/// pose two frames in, and a copy of the end pose two frames before the
/// end — so the first and last two frames of the span hold rather than
/// travel. It does nothing to a span of four frames or fewer, where the two
/// holds would overlap.
pub fn spacing(scene: &mut Scene, layers: &[LayerId], from: u32, to: u32, spacing: Spacing) -> usize {
    let mut count = 0;
    for &layer in layers {
        if spacing == Spacing::HoldEnds {
            count += hold_ends(scene, layer, from, to);
            continue;
        }
        let easing = spacing_easing(spacing);
        scene.update_layer(layer, |l| {
            for k in l.frames.keyframes_mut() {
                if k.start >= from && k.start < to && k.tween.is_active() {
                    k.tween.easing = easing;
                    k.ease_curve = None;
                    count += 1;
                }
            }
        });
    }
    count
}

/// [`Spacing::HoldEnds`] on one layer: see [`spacing`].
fn hold_ends(scene: &mut Scene, layer: LayerId, from: u32, to: u32) -> usize {
    let mut count = 0;
    scene.update_layer(layer, |l| {
        let keyframes = l.frames.keyframes().to_vec();
        let length = l.frames.length();
        let spans: Vec<(usize, u32, u32)> = keyframes
            .iter()
            .enumerate()
            .filter(|(_, k)| k.start >= from && k.start < to && k.tween.is_active())
            .filter_map(|(i, k)| keyframes.get(i + 1).map(|next| (i, k.start, next.start)))
            .filter(|&(_, start, end)| end.saturating_sub(start) > 4)
            .collect();
        if spans.is_empty() {
            return;
        }
        let mut out = keyframes.clone();
        for (i, start, end) in spans {
            let start_key = keyframes[i].clone();
            let end_key = keyframes[i + 1].clone();
            let mut hold_start = start_key;
            hold_start.start = start + 2;
            hold_start.label = None;
            hold_start.sound = None;
            let mut hold_end = end_key;
            hold_end.start = end - 2;
            hold_end.label = None;
            hold_end.sound = None;
            out.push(hold_start);
            out.push(hold_end);
            count += 1;
        }
        l.frames = LayerTimeline::from_parts(out, length);
    });
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::ShapeData;
    use buzz_geom::{Affine, Shape as _};
    use kurbo::Rect;
    use peniko::Color;

    fn scene_with_moves(starts_and_x: &[(u32, f64)]) -> (Scene, LayerId, crate::ObjectId) {
        let mut scene = Scene::default();
        let layer = scene.add_layer("A", crate::LayerKind::Normal);
        let id = scene
            .add_shape(layer, ShapeData::filled(Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9), Color::WHITE))
            .expect("a shape");
        let (first_start, first_x) = starts_and_x[0];
        assert_eq!(first_start, 0, "test helper always starts at frame 0");
        scene.update_object(id, |o| o.transform = Affine::translate((first_x, 0.0)));
        for &(start, x) in &starts_and_x[1..] {
            scene.update_layer(layer, |l| {
                l.frames.insert_frame(start);
                l.frames.insert_keyframe(start);
            });
            scene.update_object_at(start, id, |o| o.transform = Affine::translate((x, 0.0)));
        }
        (scene, layer, id)
    }

    fn starts(scene: &Scene, layer: LayerId) -> Vec<u32> {
        scene.layers().get(layer).unwrap().frames.keyframes().iter().map(|k| k.start).collect()
    }

    fn x_at(scene: &Scene, layer: LayerId, id: crate::ObjectId, frame: u32) -> f64 {
        scene.layers().get(layer).unwrap().frames.objects_at(frame).iter().find(|o| o.id == id).unwrap().transform.translation().x
    }

    /// 50% retime (ep1-probe style): a 0/10/20 walk retimed to a 10-frame
    /// range keeps the anchor at 0, halves the ratio of every other key's
    /// distance from it (`k = 9/20`), and shifts a trailing key after `to`.
    #[test]
    fn retiming_to_half_length_scales_every_keys_distance_from_the_first() {
        let (mut scene, layer, id) = scene_with_moves(&[(0, 0.0), (10, 1.0), (20, 2.0), (25, 4.0)]);
        let report = retime(&mut scene, &[layer], 0, 20, 10).expect("retime should succeed");
        assert_eq!(report.old_length, 21);
        assert_eq!(report.new_length, 10);
        assert_eq!(report.delta, -11);
        // 0 stays at 0 (anchor); 10 -> 5; 20 -> 9 (the range's new last frame);
        // the trailing key at 25 shifts by delta (-11) to 14.
        assert_eq!(starts(&scene, layer), vec![0, 5, 9, 14]);
        assert_eq!(x_at(&scene, layer, id, 0), 0.0);
        assert_eq!(x_at(&scene, layer, id, 5), 1.0);
        assert_eq!(x_at(&scene, layer, id, 9), 2.0);
        assert_eq!(x_at(&scene, layer, id, 14), 4.0);
    }

    /// 150% retime: the same walk stretched instead of squeezed.
    #[test]
    fn retiming_to_one_and_a_half_times_stretches_and_shifts_what_follows() {
        let (mut scene, layer, id) = scene_with_moves(&[(0, 0.0), (10, 1.0), (20, 2.0), (25, 4.0)]);
        let report = retime(&mut scene, &[layer], 0, 20, 30).expect("retime should succeed");
        assert_eq!(report.delta, 9);
        assert_eq!(starts(&scene, layer), vec![0, 15, 29, 34]);
        assert_eq!(x_at(&scene, layer, id, 15), 1.0);
        assert_eq!(x_at(&scene, layer, id, 29), 2.0);
        assert_eq!(x_at(&scene, layer, id, 34), 4.0);
    }

    /// Rounding two keys onto the same destination frame keeps the later one.
    #[test]
    fn two_keys_landing_on_one_frame_keep_the_later() {
        let (mut scene, layer, _id) = scene_with_moves(&[(0, 0.0), (3, 1.0), (4, 2.0), (20, 3.0)]);
        // k = 4/20 = 0.2: frame 3 -> round(0.6) = 1, frame 4 -> round(0.8) = 1.
        retime(&mut scene, &[layer], 0, 20, 5).unwrap();
        let kept = scene.layers().get(layer).unwrap().frames.keyframe_at(1).unwrap();
        // The later of the colliding originals (start 4, x=2.0) should have won.
        assert_eq!(kept.objects[0].transform.translation().x, 2.0);
    }

    #[test]
    fn a_new_length_of_one_frame_collapses_the_whole_range() {
        let (mut scene, layer, id) = scene_with_moves(&[(0, 0.0), (10, 1.0), (20, 2.0)]);
        retime(&mut scene, &[layer], 0, 20, 1).unwrap();
        assert_eq!(x_at(&scene, layer, id, 0), 2.0, "every in-range key collapses onto frame 0, later wins");
    }

    #[test]
    fn frame_zero_stays_put_when_it_is_the_anchor() {
        let (mut scene, layer, id) = scene_with_moves(&[(0, 0.0), (10, 1.0)]);
        retime(&mut scene, &[layer], 0, 10, 20).unwrap();
        assert_eq!(x_at(&scene, layer, id, 0), 0.0);
    }

    #[test]
    fn bad_input_is_refused_without_changing_anything() {
        let (mut scene, layer, _id) = scene_with_moves(&[(0, 0.0), (10, 1.0)]);
        let before = scene.clone();
        assert!(retime(&mut scene, &[], 0, 10, 5).is_err());
        assert!(retime(&mut scene, &[layer], 10, 10, 5).is_err());
        assert!(retime(&mut scene, &[layer], 0, 10, 0).is_err());
        assert_eq!(scene, before);
    }

    #[test]
    fn tweens_keep_their_easing_across_a_retime() {
        let (mut scene, layer, _id) = scene_with_moves(&[(0, 0.0), (10, 1.0)]);
        scene.update_layer(layer, |l| {
            let k = l.frames.keyframe_at_mut(0).unwrap();
            k.tween = crate::Tween::classic();
            k.tween.easing = Easing::Strength(42.0);
        });
        retime(&mut scene, &[layer], 0, 10, 20).unwrap();
        let k = scene.layers().get(layer).unwrap().frames.keyframe_at(0).unwrap();
        assert_eq!(k.tween.easing, Easing::Strength(42.0));
        assert!(k.tween.is_active());
    }

    fn scene_with_tween(span: u32) -> (Scene, LayerId, crate::ObjectId) {
        let mut scene = Scene::default();
        let layer = scene.add_layer("A", crate::LayerKind::Normal);
        let id = scene
            .add_shape(layer, ShapeData::filled(Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9), Color::WHITE))
            .expect("a shape");
        scene.update_layer(layer, |l| {
            l.frames.insert_frame(span);
            l.frames.insert_keyframe(span);
            l.frames.set_tween(0, crate::Tween::classic());
        });
        scene.update_object_at(span, id, |o| o.transform = Affine::translate((100.0, 0.0)));
        (scene, layer, id)
    }

    #[test]
    fn spacing_writes_easing_on_every_tween_starting_in_the_selection() {
        let (mut scene, layer, _) = scene_with_tween(10);
        let changed = spacing(&mut scene, &[layer], 0, 10, Spacing::EaseOut);
        assert_eq!(changed, 1);
        let k = scene.layers().get(layer).unwrap().frames.keyframe_at(0).unwrap();
        assert_eq!(k.tween.easing, Easing::Strength(100.0));
    }

    #[test]
    fn spacing_leaves_tweens_outside_the_selection_alone() {
        let (mut scene, layer, _) = scene_with_tween(10);
        let changed = spacing(&mut scene, &[layer], 10, 20, Spacing::EaseOut);
        assert_eq!(changed, 0);
        let k = scene.layers().get(layer).unwrap().frames.keyframe_at(0).unwrap();
        assert_eq!(k.tween.easing, Easing::Linear);
    }

    #[test]
    fn favour_first_and_favour_last_are_distinct_strong_curves() {
        let a = spacing_easing(Spacing::FavourFirst);
        let b = spacing_easing(Spacing::FavourLast);
        assert_ne!(a, b);
        assert!(a.apply(0.5) < 0.3, "favour first should still be near the first pose at the midpoint");
        assert!(b.apply(0.5) > 0.7, "favour last should already be near the last pose at the midpoint");
    }

    #[test]
    fn hold_ends_adds_two_holding_keys_and_leaves_a_short_span_alone() {
        let (mut scene, layer, id) = scene_with_tween(10);
        let changed = spacing(&mut scene, &[layer], 0, 10, Spacing::HoldEnds);
        assert_eq!(changed, 1);
        assert_eq!(starts(&scene, layer), vec![0, 2, 8, 10]);
        assert_eq!(x_at(&scene, layer, id, 2), 0.0, "the first two frames hold the start pose");
        assert_eq!(x_at(&scene, layer, id, 8), 100.0, "the last two frames already hold the end pose");

        // Too short for two 2-frame holds: nothing added.
        let (mut short, short_layer, _) = scene_with_tween(4);
        let changed = spacing(&mut short, &[short_layer], 0, 4, Spacing::HoldEnds);
        assert_eq!(changed, 0);
        assert_eq!(starts(&short, short_layer), vec![0, 4]);
    }

    #[test]
    fn a_layer_that_ends_inside_the_range_is_scaled_with_it() {
        for (new_len, want) in [(11, 6), (41, 21), (1, 1)] {
            let mut scene = Scene::default();
            let layer = scene.add_layer("Short", crate::LayerKind::Normal);
            scene.update_layer(layer, |l| {
                l.frames.insert_frame(10);
            });
            assert_eq!(scene.layers().get(layer).unwrap().frames.length(), 11);
            retime(&mut scene, &[layer], 0, 20, new_len).unwrap();
            assert_eq!(scene.layers().get(layer).unwrap().frames.length(), want, "to {new_len}");
        }
    }
}
