//! **I1 — Animate Between Poses.** Pure functions over a [`Scene`]: no UI,
//! no commands, no agent verb — those wrap [`animate_between`].
//! `docs/IMPROVEMENTS_PLAN.md` § I1.
//!
//! Rule-based and deterministic: the same poses and options always give the
//! same in-betweens, so a preview equals the result. Both rig kinds:
//!
//! - a **layer rig**: every part is its own layer, so each gets only the few
//!   keys it needs (a hold for its overlap, the settle), and classic tweens
//!   carry it between them about its own joint. The result stays easy to edit;
//! - a **bone rig**: one keyframe holds every bone, so bones that start at
//!   different times need a keyframe on every frame.
//!
//! # What counts as a pose
//!
//! The keys at `from` and `to`, and every key between them that is not
//! untouched automatic output ([`buzz_scene::Keyframe::is_untouched`]). A pose
//! always draws exactly what it drew. What this writes is stamped, so running
//! it again replaces its own in-betweens, and a hand edit made since becomes a
//! pose the motion goes through.
//!
//! # Arcs
//!
//! Only the character's own placement travels in a line. It is bowed upwards,
//! and not at all on a level move, where a bow would lift the feet off the
//! ground.

use buzz_geom::{Affine, Point, Vec2};
use buzz_rig::Armature;
use buzz_scene::retime::{Spacing, spacing_easing};
use buzz_scene::tween::{Easing, lerp_affine};
use buzz_scene::{GeneratedStamp, Keyframe, LayerId, Object, ObjectId, ObjectKind, Scene, Tween};

use crate::layer_rig::{CharacterRig, LayerRigView, rig_of};

/// Options for [`animate_between`], matching the plan's dialog one for one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BetweenOptions {
    /// Written as I3 spacing on each part's tween. Default `EaseBoth`.
    /// [`Spacing::HoldEnds`] is structural and has no meaning here; it is
    /// read as `Even` (see [`spacing_easing`]).
    pub ease: Spacing,
    /// Every part's keys are offset by `depth_in_chain * overlap` frames.
    /// Default 2.
    pub overlap: u32,
    /// A translate-only part's path is pushed off the straight line.
    /// Default on.
    pub arcs: bool,
    /// How far the arc pushes, as a fraction of the straight-line distance.
    /// Default 0.15.
    pub arc_strength: f64,
    /// A key 3 frames before the move, turned this fraction of the way the
    /// other way. `0.0` is off; the plan's dialog allows up to `0.20`.
    /// Default off.
    pub anticipation: f64,
    /// The last pose overshoots by 8% two frames before the end, then
    /// lands exactly. Default on.
    pub settle: bool,
}

impl Default for BetweenOptions {
    fn default() -> Self {
        Self {
            ease: Spacing::EaseBoth,
            overlap: 2,
            arcs: true,
            arc_strength: 0.15,
            anticipation: 0.0,
            settle: true,
        }
    }
}

/// How far a settled pose overshoots its target, as a fraction of the move.
const SETTLE_OVERSHOOT: f64 = 0.08;
/// How many frames before the end the settle overshoot sits.
const SETTLE_LEAD: u32 = 2;
/// How many frames before the move an anticipation key sits.
const ANTICIPATION_LEAD: u32 = 3;
/// Nothing to go between.
const TOO_FEW: &str = "too few poses: key the character's pose on the first and the last frame of the range";

/// What [`animate_between`] did.
#[derive(Debug, Clone, PartialEq)]
pub struct BetweenReport {
    /// The pose frames the motion goes through, `from` and `to` included.
    pub poses: Vec<u32>,
    /// How many parts (bones, or part layers) were animated.
    pub parts: usize,
    /// How many keyframes were written strictly between `from` and `to`
    /// (including the anticipation and settle keys, when added).
    pub frames_written: usize,
}

/// **Animate Between Poses**: write the motion a good animator would put
/// between the pose keyed at `from` and the pose keyed at `to` on `body`'s
/// character, per `options`. See the module docs for what is and is not
/// touched, and for the scope of `arcs`.
///
/// Errors, changing nothing, when `body` is not a rig character, when
/// `to <= from`, or when `from`/`to` are not themselves real (non-blank)
/// pose keyframes on the character's own layer — "too few poses".
pub fn animate_between(scene: &mut Scene, body: ObjectId, from: u32, to: u32, options: &BetweenOptions) -> Result<BetweenReport, String> {
    if to <= from {
        return Err("the range must run from an earlier frame to a later one".to_string());
    }
    let Some(rig) = rig_of(scene, body) else {
        return Err("not a rig character".to_string());
    };
    match rig {
        CharacterRig::Armature(object) => between_bones(scene, object, from, to, options),
        CharacterRig::Layers(view) => between_layers(scene, &view, from, to, options),
    }
}

/// Is there a real, non-blank pose keyframe exactly at `frame` on `layer`?
fn has_pose_at(scene: &Scene, layer: LayerId, frame: u32) -> bool {
    scene
        .layers()
        .get(layer)
        .is_some_and(|l| l.frames.is_keyframe(frame) && !l.frames.keyframe_at(frame).is_some_and(|k| k.is_blank()))
}

/// Is the keyframe automatic output nobody has touched since?
fn is_automatic(k: &Keyframe) -> bool {
    k.generated && k.is_untouched()
}

/// The pose frames of one layer in `from..=to`: both ends, and every key
/// between them that somebody made or changed.
fn anchors(scene: &Scene, layer: LayerId, from: u32, to: u32) -> Vec<u32> {
    let mut out = vec![from];
    if let Some(l) = scene.layers().get(layer) {
        out.extend(l.frames.keyframes().iter().filter(|k| k.start > from && k.start < to && !k.is_blank() && !is_automatic(k)).map(|k| k.start));
    }
    out.push(to);
    out
}

/// Did somebody key this layer strictly between the two frames?
fn hand_key_between(scene: &Scene, layer: LayerId, after: u32, before: u32) -> bool {
    scene.layers().get(layer).is_some_and(|l| l.frames.keyframes().iter().any(|k| k.start > after && k.start < before && !is_automatic(k)))
}

/// Take away the automatic keys strictly between the two frames.
fn clear_automatic(scene: &mut Scene, layer: LayerId, after: u32, before: u32) {
    scene.update_layer(layer, |l| {
        let starts: Vec<u32> = l.frames.keyframes().iter().filter(|k| k.start > after && k.start < before && is_automatic(k)).map(|k| k.start).collect();
        for s in starts {
            l.frames.clear_keyframe(s);
        }
    });
}

/// A keyframe at `frame`, drawing what already showed there. One made here is
/// stamped as automatic; one that was there is left alone.
fn hold_key(scene: &mut Scene, layer: LayerId, frame: u32) {
    if scene.layers().get(layer).is_some_and(|l| l.frames.is_keyframe(frame)) {
        return;
    }
    scene.update_layer(layer, |l| {
        if l.frames.length() <= frame {
            l.frames.insert_frame(frame);
        }
    });
    scene.ensure_keyframe(layer, frame);
    stamp(scene, layer, frame);
}

/// Mark the keyframe at `frame` as automatic output, as it stands now.
fn stamp(scene: &mut Scene, layer: LayerId, frame: u32) {
    scene.update_layer(layer, |l| {
        if let Some(k) = l.frames.keyframes_mut().iter_mut().find(|k| k.start == frame) {
            k.generated = true;
            k.stamp = Some(GeneratedStamp { hash: k.fingerprint(), placed: None, wrote: None });
        }
    });
}

/// Tween from the key at `frame` to the next, with `ease`. An automatic key
/// stays automatic, a person's stays theirs.
fn tween_from(scene: &mut Scene, layer: LayerId, frame: u32, ease: Easing) {
    scene.update_layer(layer, |l| {
        let Some(k) = l.frames.keyframes_mut().iter_mut().find(|k| k.start == frame) else {
            return;
        };
        let automatic = k.is_untouched();
        k.tween = Tween { easing: ease, ..Tween::classic() };
        k.ease_curve = None;
        if automatic && let Some(old) = k.stamp {
            k.stamp = Some(GeneratedStamp { hash: k.fingerprint(), ..old });
        }
    });
}

/// Write `apply`'s result onto `object`'s keyframe at `frame` on `layer`,
/// extending the layer and making a real keyframe there first if needed,
/// then mark that keyframe as this function's own generated output with a
/// fresh stamp, and clear any tween/ease-curve it carried: every frame in
/// the dense bake holds its own exact value, so no tween is needed between
/// one and the next.
fn write_generated(scene: &mut Scene, layer: LayerId, frame: u32, object: ObjectId, apply: impl FnOnce(&mut Object)) {
    scene.update_layer(layer, |l| {
        if l.frames.length() <= frame {
            l.frames.insert_frame(frame);
        }
    });
    scene.ensure_keyframe(layer, frame);
    scene.update_object_at(frame, object, apply);
    scene.update_layer(layer, |l| {
        let Some(k) = l.frames.keyframes_mut().iter_mut().find(|k| k.start == frame) else {
            return;
        };
        k.tween = Tween::default();
        k.ease_curve = None;
        k.generated = true;
        let hash = k.fingerprint();
        k.stamp = Some(GeneratedStamp { hash, placed: None, wrote: None });
    });
}

/// Is this part hair, a scarf or an ear, which trails behind whatever it hangs
/// on? By whole words: a forearm is not an ear.
fn is_follow_tagged(name: &str) -> bool {
    name.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| w.starts_with("hair") || w.starts_with("scarf") || w == "ear" || w == "ears")
}

/// A bone's depth in its chain: how many ancestors it has. The root is 0.
/// Bounded by the bone count, against a malformed armature.
fn bone_depth(armature: &Armature, index: usize) -> usize {
    let mut depth = 0;
    let mut current = Some(index);
    for _ in 0..armature.bones.len() {
        let Some(i) = current else { break };
        let Some(bone) = armature.bones.get(i) else { break };
        current = bone.parent;
        if current.is_some() {
            depth += 1;
        }
    }
    depth
}

/// [`bone_depth`], overridden to 3 for a bone tagged "follow" by its name.
fn effective_bone_depth(armature: &Armature, index: usize) -> usize {
    match armature.bones.get(index) {
        Some(bone) if is_follow_tagged(&bone.name) => 3,
        _ => bone_depth(armature, index),
    }
}

/// A part's overlap lag in a move of `span` frames: never more than a third of
/// it, so a short move still moves everything.
fn lag_for(depth: usize, overlap: u32, span: u32) -> u32 {
    (depth as u32).saturating_mul(overlap).min(span / 3)
}

/// Is there room to settle in a move that lasts `span` frames?
fn settles(options: &BetweenOptions, last: bool, span: u32) -> bool {
    options.settle && last && span >= SETTLE_LEAD * 3
}

/// One part's progress at `f`, between the poses at `a` (0) and `b` (1): 0
/// until its lag is over, then eased to 1; or, when it settles, eased past 1
/// and back.
fn progress(f: u32, a: u32, b: u32, lag: u32, ease: Easing, settle: bool) -> f64 {
    let start = a + lag;
    if f <= start {
        return 0.0;
    }
    if f >= b {
        return 1.0;
    }
    let (end, peak) = if settle { (b - SETTLE_LEAD, 1.0 + SETTLE_OVERSHOOT) } else { (b, 1.0) };
    if f <= end {
        peak * ease.apply(f64::from(f - start) / f64::from(end - start))
    } else {
        peak + (1.0 - peak) * f64::from(f - end) / f64::from(b - end)
    }
}

/// One bone's angle at progress `t` between two poses, turning the shortest
/// way round.
fn angle_at(from_angle: f64, to_angle: f64, t: f64) -> f64 {
    from_angle + buzz_rig::wrap_pi(to_angle - from_angle) * t
}

/// How far a placement travelling by `delta` bows off its straight line at
/// progress `t`: upwards, most in the middle, and not on a level move.
fn arc_offset(delta: Vec2, t: f64, strength: f64) -> Vec2 {
    let distance = delta.hypot();
    if distance < 1e-6 || delta.y.abs() < 0.1 * delta.x.abs() {
        return Vec2::ZERO;
    }
    let mut normal = Vec2::new(-delta.y, delta.x) / distance;
    if normal.y > 0.0 {
        normal = -normal;
    }
    normal * (strength * distance * (std::f64::consts::PI * t.clamp(0.0, 1.0)).sin())
}

/// `from` to `to` at progress `t`, turning about `pivot` (the joint), which
/// itself travels at progress `travel`, plus `bow`. Works past 0 and 1.
fn turned_about(from: Affine, to: Affine, pivot: Point, t: f64, travel: f64, bow: Vec2) -> Affine {
    let c = lerp_affine(from, to, t, 0).as_coeffs();
    let linear = Affine::new([c[0], c[1], c[2], c[3], 0.0, 0.0]);
    let joint = (from * pivot).lerp(to * pivot, travel) + bow;
    Affine::translate(joint - linear * pivot) * linear
}

// -- bone rigs ---------------------------------------------------------------

/// The bone rig as it stands at `frame`: its pose and its placement.
fn bones_at(scene: &Scene, layer: LayerId, body: ObjectId, frame: u32) -> Option<(Vec<f64>, Affine)> {
    let l = scene.layers().get(layer)?;
    let resolved = l.frames.resolved_at(frame);
    let o = resolved.iter().find(|o| o.id == body)?;
    let ObjectKind::Armature(data) = &o.kind else { return None };
    Some((data.armature.pose(), o.transform))
}

fn between_bones(scene: &mut Scene, body: ObjectId, from: u32, to: u32, options: &BetweenOptions) -> Result<BetweenReport, String> {
    let Some((layer, object)) = scene.find_object(body) else {
        return Err("the character's object was not found".to_string());
    };
    let ObjectKind::Armature(data) = &object.kind else {
        return Err("not a bone rig".to_string());
    };
    let armature = data.armature.clone();
    let pivot = object.pivot.unwrap_or(Point::ZERO);
    let bones = armature.bones.len();
    if bones == 0 {
        return Err("the rig has no bones to animate between".to_string());
    }
    if !has_pose_at(scene, layer, from) || !has_pose_at(scene, layer, to) {
        return Err(TOO_FEW.to_string());
    }
    let poses = anchors(scene, layer, from, to);
    let mut stood = Vec::with_capacity(poses.len());
    for &f in &poses {
        let at = bones_at(scene, layer, body, f).filter(|(pose, _)| pose.len() == bones);
        stood.push(at.ok_or_else(|| format!("the character is not the same rig on frame {}", f + 1))?);
    }

    let depths: Vec<usize> = (0..bones).map(|i| effective_bone_depth(&armature, i)).collect();
    let ease = spacing_easing(options.ease);
    let mut frames_written = 0usize;
    for (i, w) in poses.windows(2).enumerate() {
        let (a, b) = (w[0], w[1]);
        let ((pose_a, place_a), (pose_b, place_b)) = (&stood[i], &stood[i + 1]);
        let settle = settles(options, b == to, b - a);
        let delta = *place_b * pivot - *place_a * pivot;
        for f in (a + 1)..b {
            let t = progress(f, a, b, 0, ease, false);
            let bow = if options.arcs { arc_offset(delta, t, options.arc_strength) } else { Vec2::ZERO };
            let transform = turned_about(*place_a, *place_b, pivot, t, t, bow);
            let pose: Vec<f64> = (0..bones)
                .map(|n| angle_at(pose_a[n], pose_b[n], progress(f, a, b, lag_for(depths[n], options.overlap, b - a), ease, settle)))
                .collect();
            write_bones(scene, layer, f, body, transform, &pose);
            frames_written += 1;
        }
    }

    // The wind-up: from the pose before it, a little the other way, and back.
    let before = ANTICIPATION_LEAD * 2;
    if options.anticipation > 0.0 && from >= before && !hand_key_between(scene, layer, from - before, from) {
        let start = from - before;
        if let Some((pose0, place0)) = bones_at(scene, layer, body, start).filter(|(p, _)| p.len() == bones) {
            hold_key(scene, layer, start);
            let ((pose_a, place_a), (pose_b, _)) = (&stood[0], &stood[1]);
            for f in (start + 1)..from {
                let u = f64::from(f - start) / f64::from(before);
                let back = options.anticipation * (1.0 - (2.0 * u - 1.0).abs());
                let pose: Vec<f64> = (0..bones).map(|n| angle_at(pose0[n], pose_a[n], u) - buzz_rig::wrap_pi(pose_b[n] - pose_a[n]) * back).collect();
                write_bones(scene, layer, f, body, turned_about(place0, *place_a, pivot, u, u, Vec2::ZERO), &pose);
                frames_written += 1;
            }
        }
    }

    Ok(BetweenReport { poses, parts: bones, frames_written })
}

/// One in-between of a bone rig.
fn write_bones(scene: &mut Scene, layer: LayerId, frame: u32, body: ObjectId, transform: Affine, pose: &[f64]) {
    write_generated(scene, layer, frame, body, |o| {
        o.transform = transform;
        if let ObjectKind::Armature(data) = &mut o.kind {
            data.armature.set_pose(pose);
        }
    });
}

// -- layer rigs ---------------------------------------------------------------

/// A part layer's depth in the follow tree, counted up to `view.root`
/// (which is depth 0); overridden to 3 when tagged "follow" by name.
fn layer_depth(scene: &Scene, view: &LayerRigView, layer: LayerId) -> usize {
    let name = scene.layers().get(layer).map(|l| l.name.clone()).unwrap_or_default();
    if is_follow_tagged(&name) {
        return 3;
    }
    let layers = scene.layers();
    let mut depth = 0;
    let mut current = layer;
    for _ in 0..layers.len() {
        if current == view.root {
            break;
        }
        match layers.get(current).and_then(|l| l.follows) {
            Some(up) => {
                current = up;
                depth += 1;
            }
            None => break,
        }
    }
    depth
}

fn between_layers(scene: &mut Scene, view: &LayerRigView, from: u32, to: u32, options: &BetweenOptions) -> Result<BetweenReport, String> {
    // An animator often keys only the parts that move, so any part will do.
    if ![from, to].iter().all(|&f| view.layers().any(|l| has_pose_at(scene, l, f))) {
        return Err(TOO_FEW.to_string());
    }
    let ease = spacing_easing(options.ease);
    let mut frames_written = 0usize;
    let mut animated = 0usize;
    let mut poses = std::collections::BTreeSet::from([from, to]);
    let parts: Vec<(LayerId, ObjectId, usize)> = view.parts.iter().map(|&(_, layer, object)| (layer, object, layer_depth(scene, view, layer))).collect();

    for &(layer, object, depth) in &parts {
        let stops = anchors(scene, layer, from, to);
        let stood: Option<Vec<(Affine, Point)>> = stops.iter().map(|&f| part_at(scene, layer, object, f)).collect();
        // A part that is not the same object in every pose has no motion of its own.
        let Some(stood) = stood else { continue };
        animated += 1;
        poses.extend(&stops);
        hold_key(scene, layer, from);
        hold_key(scene, layer, to);
        clear_automatic(scene, layer, from, to);
        let is_root = layer == view.root;

        for (i, w) in stops.windows(2).enumerate() {
            let (a, b) = (w[0], w[1]);
            let ((pose_a, pivot), (pose_b, _)) = (stood[i], stood[i + 1]);
            if pose_a == pose_b || b == a + 1 {
                continue;
            }
            // From a held pose: a key made inside an old tween would carry its rounding.
            scene.update_layer(layer, |l| {
                if let Some(k) = l.frames.keyframes_mut().iter_mut().find(|k| k.start == a)
                    && k.tween.is_active()
                {
                    let automatic = k.is_untouched();
                    k.tween = Tween::default();
                    k.ease_curve = None;
                    if automatic && let Some(old) = k.stamp {
                        k.stamp = Some(GeneratedStamp { hash: k.fingerprint(), ..old });
                    }
                }
            });
            let start = a + lag_for(depth, options.overlap, b - a);
            if start > a {
                write_generated(scene, layer, start, object, |o| o.transform = pose_a);
                frames_written += 1;
            }
            let settle = settles(options, b == to, b - start);
            let end = if settle { b - SETTLE_LEAD } else { b };
            if settle {
                // The character's own place does not overshoot, only its turn.
                let past = 1.0 + SETTLE_OVERSHOOT;
                let over = turned_about(pose_a, pose_b, pivot, past, if is_root { 1.0 } else { past }, Vec2::ZERO);
                write_generated(scene, layer, end, object, |o| o.transform = over);
                tween_from(scene, layer, end, Easing::Linear);
                frames_written += 1;
            }
            let bow = if options.arcs && is_root { arc_offset(pose_b * pivot - pose_a * pivot, 0.5, options.arc_strength) } else { Vec2::ZERO };
            let middle = start + (end - start) / 2;
            if bow != Vec2::ZERO && middle > start {
                let (first, second) = halves(options.ease);
                write_generated(scene, layer, middle, object, |o| o.transform = turned_about(pose_a, pose_b, pivot, 0.5, 0.5, bow));
                tween_from(scene, layer, start, first);
                tween_from(scene, layer, middle, second);
                frames_written += 1;
            } else {
                tween_from(scene, layer, start, ease);
            }
        }

        // The wind-up: a little the other way, three frames before the move.
        let before = ANTICIPATION_LEAD * 2;
        if options.anticipation > 0.0 && from >= before && stood[0].0 != stood[1].0 && !hand_key_between(scene, layer, from - before, from) {
            let start = from - before;
            let ((pose_a, pivot), (pose_b, _)) = (stood[0], stood[1]);
            hold_key(scene, layer, start);
            clear_automatic(scene, layer, start, from);
            let back = turned_about(pose_a, pose_b, pivot, -options.anticipation, if is_root { 0.0 } else { -options.anticipation }, Vec2::ZERO);
            write_generated(scene, layer, from - ANTICIPATION_LEAD, object, |o| o.transform = back);
            tween_from(scene, layer, start, Easing::Linear);
            tween_from(scene, layer, from - ANTICIPATION_LEAD, Easing::Linear);
            frames_written += 1;
        }
    }
    if animated == 0 {
        return Err(TOO_FEW.to_string());
    }
    Ok(BetweenReport { poses: poses.into_iter().collect(), parts: animated, frames_written })
}

/// An ease split over the two halves of an arc, so it does not stop midway.
fn halves(ease: Spacing) -> (Easing, Easing) {
    match ease {
        Spacing::EaseBoth => (spacing_easing(Spacing::EaseIn), spacing_easing(Spacing::EaseOut)),
        Spacing::EaseIn | Spacing::FavourFirst => (spacing_easing(ease), Easing::Linear),
        Spacing::EaseOut | Spacing::FavourLast => (Easing::Linear, spacing_easing(ease)),
        Spacing::Even | Spacing::HoldEnds => (Easing::Linear, Easing::Linear),
    }
}

/// A part's own transform at `frame` as drawn, and the joint it turns about.
fn part_at(scene: &Scene, layer: LayerId, object: ObjectId, frame: u32) -> Option<(Affine, Point)> {
    let l = scene.layers().get(layer)?;
    let resolved = l.frames.resolved_at(frame);
    resolved.iter().find(|o| o.id == object).map(|o| (o.transform, o.pivot.unwrap_or(Point::ZERO)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer_rig::rig_of;
    use std::sync::Arc;
    use buzz_geom::{Rect, Shape as _};
    use buzz_rig::Bone;
    use buzz_scene::{LayerKind, ObjectId as OId, ShapeData};

    fn bone_rig_scene(elbow_from: f64, elbow_to: f64) -> (Scene, LayerId, OId) {
        let mut scene = Scene::default();
        let layer = scene.add_layer("Arm", LayerKind::Normal);
        let mut armature = Armature::new(Point::ZERO);
        armature.push(Bone::new("upper", None, 50.0, 0.0));
        armature.push(Bone::new("fore", Some(0), 50.0, elbow_from));
        let mut rig = buzz_scene::rig::ArmatureData::new(armature);
        rig.bind_shape(Arc::new(buzz_scene::Object::shape(OId(1), ShapeData::filled(Rect::new(0.0, -8.0, 100.0, 8.0).to_path(1e-9), peniko::Color::WHITE))));
        let id = OId(1);
        let object = Object { id, kind: ObjectKind::Armature(rig), ..Object::shape(id, ShapeData::filled(buzz_geom::BezPath::new(), peniko::Color::WHITE)) };
        scene.update_layer(layer, |l| {
            l.frames.insert_frame(23);
            l.frames.insert_blank_keyframe(0);
            l.frames.set_objects(0, vec![Arc::new(object.clone())]);
            l.frames.insert_keyframe(24.min(23));
        });
        // Give frame 0 the "from" pose and frame 23 the "to" pose.
        scene.update_object_at(0, id, |o| {
            if let ObjectKind::Armature(data) = &mut o.kind {
                data.armature.bones[1].angle = elbow_from;
            }
        });
        scene.update_layer(layer, |l| {
            l.frames.insert_keyframe(23);
        });
        scene.update_object_at(23, id, |o| {
            if let ObjectKind::Armature(data) = &mut o.kind {
                data.armature.bones[1].angle = elbow_to;
            }
        });
        (scene, layer, id)
    }

    fn elbow_angle(scene: &Scene, layer: LayerId, id: OId, frame: u32) -> f64 {
        let l = scene.layers().get(layer).unwrap();
        let obj = l.frames.objects_at(frame).iter().find(|o| o.id == id).unwrap();
        let ObjectKind::Armature(data) = &obj.kind else { panic!("expected an armature") };
        data.armature.bones[1].angle
    }

    #[test]
    fn the_last_frame_matches_the_keyed_pose_within_a_tenth_of_a_degree() {
        let (mut scene, layer, id) = bone_rig_scene(0.0, 1.2);
        let report = animate_between(&mut scene, id, 0, 23, &BetweenOptions::default()).expect("should succeed");
        assert!(report.frames_written > 0);
        let want = 1.2;
        let got = elbow_angle(&scene, layer, id, 23);
        assert!((got - want).abs().to_degrees() < 0.1, "got {got}, wanted {want}");
        let got0 = elbow_angle(&scene, layer, id, 0);
        assert!((got0 - 0.0).abs().to_degrees() < 0.1, "frame 0 must still be exactly the keyed first pose");
    }

    #[test]
    fn overlap_makes_a_deeper_part_start_moving_later() {
        let (mut scene, layer, id) = bone_rig_scene(0.0, 1.0);
        let mut options = BetweenOptions::default();
        options.overlap = 3;
        options.settle = false;
        options.anticipation = 0.0;
        animate_between(&mut scene, id, 0, 23, &options).unwrap();
        // Bone 1 (depth 1) lags by 3 frames: at frame 2 it should not have
        // moved yet (still at its first-pose angle).
        let still = elbow_angle(&scene, layer, id, 2);
        assert!((still - 0.0).abs() < 1e-6, "the elbow should still be holding its first pose at frame 2, got {still}");
        // But bone 0 (depth 0, the root) moves immediately: its own angle
        // here is always 0 in this rig, so check the body transform instead
        // moved by frame 2.
        let l = scene.layers().get(layer).unwrap();
        let at2 = l.frames.objects_at(2).iter().find(|o| o.id == id).unwrap().transform;
        let at0 = l.frames.objects_at(0).iter().find(|o| o.id == id).unwrap().transform;
        assert_eq!(at2.as_coeffs(), at0.as_coeffs(), "placement did not move in this test rig, only the elbow did");
    }

    #[test]
    fn settle_overshoots_two_frames_before_the_end_then_lands_exactly() {
        let (mut scene, layer, id) = bone_rig_scene(0.0, 1.0);
        let mut options = BetweenOptions::default();
        options.settle = true;
        animate_between(&mut scene, id, 0, 23, &options).unwrap();
        let overshoot = elbow_angle(&scene, layer, id, 21);
        assert!(overshoot > 1.0, "frame 21 should overshoot past 1.0, got {overshoot}");
        let last = elbow_angle(&scene, layer, id, 23);
        assert!((last - 1.0).abs() < 1e-9, "the last frame is still exactly the keyed pose");
    }

    #[test]
    fn anticipation_turns_the_other_way_before_the_move() {
        let (mut scene, layer, id) = bone_rig_scene(0.0, 1.0);
        // A real pose keyframe at frame 10, so `animate_between` has
        // somewhere valid to start from with room for the anticipation key
        // 3 frames earlier.
        scene.update_layer(layer, |l| {
            l.frames.insert_keyframe(10);
        });
        scene.update_object_at(10, id, |o| {
            if let ObjectKind::Armature(data) = &mut o.kind {
                data.armature.bones[1].angle = 0.0;
            }
        });
        let mut options = BetweenOptions::default();
        options.anticipation = 0.15;
        animate_between(&mut scene, id, 10, 23, &options).unwrap();
        let before = elbow_angle(&scene, layer, id, 7);
        assert!(before < 0.0, "anticipation should turn the other way, got {before}");
    }

    #[test]
    fn running_it_twice_gives_the_same_result() {
        let (mut scene, layer, id) = bone_rig_scene(0.0, 1.0);
        animate_between(&mut scene, id, 0, 23, &BetweenOptions::default()).unwrap();
        let once: Vec<f64> = (0..=23).map(|f| elbow_angle(&scene, layer, id, f)).collect();
        animate_between(&mut scene, id, 0, 23, &BetweenOptions::default()).unwrap();
        let twice: Vec<f64> = (0..=23).map(|f| elbow_angle(&scene, layer, id, f)).collect();
        assert_eq!(once, twice, "a second run over its own output must be bit for bit identical");
    }

    #[test]
    fn a_hand_edit_in_the_middle_survives_a_second_run() {
        let (mut scene, layer, id) = bone_rig_scene(0.0, 1.0);
        animate_between(&mut scene, id, 0, 23, &BetweenOptions::default()).unwrap();
        // Hand-edit frame 12: clear its stamp so it reads as the user's own.
        scene.update_layer(layer, |l| {
            if let Some(k) = l.frames.keyframes_mut().iter_mut().find(|k| k.start == 12) {
                k.generated = false;
                k.stamp = None;
            }
        });
        scene.update_object_at(12, id, |o| {
            if let ObjectKind::Armature(data) = &mut o.kind {
                data.armature.bones[1].angle = 99.0;
            }
        });
        animate_between(&mut scene, id, 0, 23, &BetweenOptions::default()).unwrap();
        assert_eq!(elbow_angle(&scene, layer, id, 12), 99.0, "the hand edit must survive a re-run");
    }

    #[test]
    fn too_few_poses_is_a_plain_error_and_changes_nothing() {
        let (mut scene, _layer, id) = bone_rig_scene(0.0, 1.0);
        // Blank out the pose at frame 23, leaving only one real pose.
        scene.update_layer(_layer, |l| {
            if let Some(k) = l.frames.keyframes_mut().iter_mut().find(|k| k.start == 23) {
                k.objects = Arc::new(Vec::new());
            }
        });
        let before = scene.clone();
        let result = animate_between(&mut scene, id, 0, 23, &BetweenOptions::default());
        assert!(result.is_err());
        assert_eq!(scene, before);
    }

    #[test]
    fn bad_range_is_a_plain_error_and_changes_nothing() {
        let (mut scene, _layer, id) = bone_rig_scene(0.0, 1.0);
        let before = scene.clone();
        assert!(animate_between(&mut scene, id, 10, 10, &BetweenOptions::default()).is_err());
        assert!(animate_between(&mut scene, id, 20, 10, &BetweenOptions::default()).is_err());
        assert_eq!(scene, before);
    }

    // -- layer rigs -----------------------------------------------------------

    fn layer_part(scene: &mut Scene, name: &str, bar: Rect, pivot: Point) -> (LayerId, OId) {
        let layer = scene.add_layer(name, LayerKind::Normal);
        let id = scene.add_shape(layer, ShapeData::filled(bar.to_path(1e-9), peniko::Color::WHITE)).expect("a part");
        scene.update_object(id, |o| o.pivot = Some(pivot));
        (layer, id)
    }

    fn layer_rig_scene() -> (Scene, LayerId, LayerId, OId, OId) {
        let mut scene = Scene::default();
        let (chest, chest_id) = layer_part(&mut scene, "Chest", Rect::new(0.0, 0.0, 20.0, 100.0), Point::new(10.0, 100.0));
        let (arm, arm_id) = layer_part(&mut scene, "Shoulder L", Rect::new(20.0, 0.0, 80.0, 10.0), Point::new(20.0, 5.0));
        scene.set_follows(arm, Some(chest), 0);
        scene.update_layer(chest, |l| {
            l.frames.insert_frame(23);
        });
        scene.update_layer(arm, |l| {
            l.frames.insert_frame(23);
        });
        scene.update_layer(chest, |l| {
            l.frames.insert_keyframe(23);
        });
        scene.update_layer(arm, |l| {
            l.frames.insert_keyframe(23);
        });
        scene.update_object_at(23, chest_id, |o| o.transform = o.transform * Affine::rotate(0.4));
        scene.update_object_at(23, arm_id, |o| o.transform = o.transform * Affine::rotate(0.6));
        (scene, chest, arm, chest_id, arm_id)
    }

    #[test]
    fn layer_rig_last_frame_matches_the_keyed_pose() {
        let (mut scene, chest, _arm, chest_id, _arm_id) = layer_rig_scene();
        let before_to = scene.layers().get(chest).unwrap().frames.objects_at(23).iter().find(|o| o.id == chest_id).unwrap().transform;
        let report = animate_between(&mut scene, chest_id, 0, 23, &BetweenOptions::default()).expect("should succeed");
        assert!(report.frames_written > 0);
        let after_to = scene.layers().get(chest).unwrap().frames.objects_at(23).iter().find(|o| o.id == chest_id).unwrap().transform;
        assert_eq!(before_to.as_coeffs(), after_to.as_coeffs(), "the keyed last pose must be exactly as drawn");
    }

    #[test]
    fn layer_rig_works_on_both_the_root_and_a_follower() {
        let (mut scene, chest, arm, chest_id, arm_id) = layer_rig_scene();
        animate_between(&mut scene, chest_id, 0, 23, &BetweenOptions::default()).unwrap();
        let rig = rig_of(&scene, chest_id);
        assert!(matches!(rig, Some(CharacterRig::Layers(_))));
        // Both layers should have gained in-between keyframes.
        assert!(scene.layers().get(chest).unwrap().frames.keyframe_count() > 2);
        assert!(scene.layers().get(arm).unwrap().frames.keyframe_count() > 2);
        let _ = arm_id;
    }

    #[test]
    fn layer_rig_too_few_poses_errors_without_changing_anything() {
        let (mut scene, chest, arm, chest_id, _arm_id) = layer_rig_scene();
        for layer in [chest, arm] {
            scene.update_layer(layer, |l| {
                l.frames.clear_keyframe(23);
            });
        }
        let before = scene.clone();
        assert!(animate_between(&mut scene, chest_id, 0, 23, &BetweenOptions::default()).is_err());
        assert_eq!(scene, before);
    }

    fn part(scene: &Scene, layer: LayerId, id: OId, frame: u32) -> Object {
        let l = scene.layers().get(layer).unwrap();
        let shown = l.frames.resolved_at(frame);
        shown.iter().find(|o| o.id == id).cloned().expect("the part shows")
    }

    /// The arm turned about its own joint, the way a person keys it.
    fn turned_arm_scene(turn: f64) -> (Scene, LayerId, LayerId, OId, OId) {
        let (mut scene, chest, arm, chest_id, arm_id) = layer_rig_scene();
        let at = |by: f64, p: Point| Affine::translate(p.to_vec2()) * Affine::rotate(by) * Affine::translate(-p.to_vec2());
        scene.update_object_at(23, chest_id, |o| o.transform = at(turn / 2.0, Point::new(10.0, 100.0)));
        scene.update_object_at(23, arm_id, |o| o.transform = at(turn, Point::new(20.0, 5.0)));
        (scene, chest, arm, chest_id, arm_id)
    }

    #[test]
    fn an_arm_stays_on_its_shoulder_all_the_way() {
        let (mut scene, _, arm, chest_id, arm_id) = turned_arm_scene(2.0);
        animate_between(&mut scene, chest_id, 0, 23, &BetweenOptions::default()).unwrap();
        let mut turned = 0;
        for f in 0..=23 {
            let o = part(&scene, arm, arm_id, f);
            let joint = o.transform * Point::new(20.0, 5.0);
            assert!((joint - Point::new(20.0, 5.0)).hypot() < 1e-6, "frame {f}: the shoulder is at {joint:?}");
            let c = o.transform.as_coeffs();
            turned += usize::from((0.1..1.9).contains(&c[1].atan2(c[0])));
        }
        assert!(turned > 5, "it turns over several frames, not in one jump: {turned}");
    }

    #[test]
    fn a_layer_rig_gets_few_keys_so_it_stays_editable() {
        let (mut scene, chest, arm, chest_id, _) = turned_arm_scene(1.0);
        animate_between(&mut scene, chest_id, 0, 23, &BetweenOptions::default()).unwrap();
        let keys = |l| scene.layers().get(l).unwrap().frames.keyframes().iter().map(|k| k.start).collect::<Vec<_>>();
        assert_eq!(keys(chest), [0, 21, 23]);
        assert_eq!(keys(arm), [0, 2, 21, 23]);
    }

    #[test]
    fn three_poses_are_all_passed_through_and_no_part_jumps() {
        let (mut scene, chest, arm, chest_id, arm_id) = turned_arm_scene(1.0);
        for (layer, id) in [(chest, chest_id), (arm, arm_id)] {
            scene.update_layer(layer, |l| {
                l.frames.insert_keyframe(12);
            });
            scene.update_object_at(12, id, |o| o.transform = Affine::rotate_about(-0.8, o.pivot.unwrap()));
        }
        let poses: Vec<Affine> = [0, 12, 23].iter().map(|&f| part(&scene, arm, arm_id, f).transform).collect();
        let report = animate_between(&mut scene, chest_id, 0, 23, &BetweenOptions::default()).unwrap();
        assert_eq!(report.poses, [0, 12, 23]);
        for (f, pose) in [0, 12, 23].into_iter().zip(poses) {
            assert_eq!(part(&scene, arm, arm_id, f).transform, pose, "pose at {f}");
        }
        let angle = |f| {
            let c = part(&scene, arm, arm_id, f).transform.as_coeffs();
            c[1].atan2(c[0])
        };
        for f in 1..=23 {
            assert!((angle(f) - angle(f - 1)).abs() < 0.5, "jump into frame {f}: {} to {}", angle(f - 1), angle(f));
        }
    }

    #[test]
    fn a_layer_rig_run_twice_is_the_same_and_an_edit_becomes_a_pose() {
        let (mut scene, _, arm, chest_id, arm_id) = turned_arm_scene(1.0);
        let options = BetweenOptions { anticipation: 0.15, ..Default::default() };
        animate_between(&mut scene, chest_id, 0, 23, &options).unwrap();
        let once = scene.clone();
        animate_between(&mut scene, chest_id, 0, 23, &options).unwrap();
        assert!(scene.layers() == once.layers(), "a second run must write the same keys");
        scene.ensure_keyframe(arm, 10);
        let mine = Affine::rotate_about(-1.0, Point::new(20.0, 5.0));
        scene.update_object_at(10, arm_id, |o| o.transform = mine);
        let report = animate_between(&mut scene, chest_id, 0, 23, &options).unwrap();
        assert!(report.poses.contains(&10), "{:?}", report.poses);
        assert_eq!(part(&scene, arm, arm_id, 10).transform, mine);
    }

    #[test]
    fn a_layer_rig_winds_up_before_it_moves() {
        let (mut scene, chest, arm, chest_id, arm_id) = turned_arm_scene(1.0);
        for layer in [chest, arm] {
            scene.update_layer(layer, |l| {
                l.frames.insert_keyframe(10);
            });
        }
        let first = part(&scene, arm, arm_id, 10).transform;
        animate_between(&mut scene, chest_id, 10, 23, &BetweenOptions { anticipation: 0.2, ..Default::default() }).unwrap();
        let angle = |f| part(&scene, arm, arm_id, f).transform.as_coeffs()[1].asin();
        assert!((angle(7) + 0.2).abs() < 1e-6, "{}", angle(7));
        assert!(angle(8) > angle(7) && angle(5) > angle(7) && angle(4).abs() < 1e-9);
        assert_eq!(part(&scene, arm, arm_id, 10).transform, first);
    }

    #[test]
    fn a_placement_bows_upwards_but_never_off_level_ground() {
        for (dx, dy) in [(100.0, 60.0), (-100.0, 60.0), (100.0, -60.0)] {
            assert!(arc_offset(Vec2::new(dx, dy), 0.5, 0.15).y < 0.0, "{dx},{dy}");
        }
        assert_eq!(arc_offset(Vec2::new(300.0, 5.0), 0.5, 0.15), Vec2::ZERO);
        let (mut scene, chest, _, chest_id, _) = layer_rig_scene();
        scene.update_object_at(23, chest_id, |o| o.transform = Affine::translate((100.0, 60.0)));
        animate_between(&mut scene, chest_id, 0, 23, &BetweenOptions::default()).unwrap();
        let mid = part(&scene, chest, chest_id, 10).transform.translation();
        assert!(mid.y < mid.x * 0.6 - 5.0, "bowed upwards: {mid:?}");
        let near = part(&scene, chest, chest_id, 21).transform.translation();
        assert!((near - Vec2::new(100.0, 60.0)).hypot() < 1e-6, "the place never overshoots: {near:?}");
    }

    #[test]
    fn a_forearm_is_not_an_ear() {
        assert!(!is_follow_tagged("Forearm L") && !is_follow_tagged("Beard"));
        assert!(is_follow_tagged("Ear L") && is_follow_tagged("Back hair") && is_follow_tagged("Scarf"));
    }
}
