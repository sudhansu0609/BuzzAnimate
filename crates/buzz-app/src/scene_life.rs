//! **Life and speech for the characters on the stage**
//! (SIMPLE_EPISODE_FLOW_PLAN E2 and E3).
//!
//! * E2: a Cast character put into the shot gets breath (the `Idle` chest rise on its layer rig) and
//!   blinks (the head's own `Eyelid` chart, keyed inside the head) from the playhead to the scene's
//!   end ([`add_life`]); Character > Add Life to All Characters runs it again on what is already there.
//!   Both write ordinary keys, so they can be edited, and running either again replaces them.
//! * E3: Sequence > Lip Sync All Characters ([`lip_sync_all`]) reads the lines of a dialogue recording
//!   (who says what, and when) and writes, for each character on the stage, the mouth and the `Talk`
//!   movement on their own lines and the breath in between. A narrator, and a speaker with no character
//!   on the stage, move nobody; they are listed in the report.

use std::collections::HashSet;

use buzz_act::acting::{self, ActingLine, ActingTrack};
use buzz_act::audio_align::{self, AudioLine, Heard};
use buzz_act::layer_rig::{self, LayerRigView};
use buzz_act::mood::{self, Mood};
use buzz_act::perform::{self, Action, Performance};
use buzz_act::screenplay::{Item, ScriptScene, Voice};
use buzz_audio::{Clip, Viseme, VisemeTrack};
use buzz_doc::{Asset, AssetLibrary};
use buzz_geom::Affine;
use buzz_scene::{LayerId, LayerKind, ObjectId, Scene};

/// A Cast character on the stage: its folder (named like the character) and where it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct StageCharacter {
    pub folder: LayerId,
    pub name: String,
    /// `Cast/<Series>/<Name>`.
    pub source: String,
}

/// Every Cast character lifted onto the stage, in layer order.
pub fn stage_characters(scene: &Scene) -> Vec<StageCharacter> {
    scene
        .layers()
        .iter()
        .filter(|l| l.kind == LayerKind::Folder)
        .filter_map(|l| {
            let source = l.cast_source.clone().filter(|s| !s.contains('|'))?;
            Some(StageCharacter { folder: l.id, name: l.name.clone(), source })
        })
        .collect()
}

impl StageCharacter {
    /// The names this character answers to: its folder's and the asset's.
    fn names(&self) -> Vec<String> {
        let asset = self.source.rsplit('/').next().unwrap_or("").to_string();
        vec![self.name.clone(), asset]
    }

    /// Does a script speaker (`DEEPAK`, `Mishra ji`) mean this character?
    pub fn is_speaker(&self, speaker: &str) -> bool {
        let want = normal(speaker);
        if want.is_empty() {
            return false;
        }
        // User 2026-12-17: Cast names carry the pose ("DeepakFront", "radhe Walk Front"), the script
        // says "DEEPAK"; so a speaker also matches a character's core name (pose/view words dropped).
        let first = want.split(' ').next().unwrap_or("");
        self.names().iter().any(|n| {
            if normal(n) == want {
                return true;
            }
            let core = core_name(n);
            !core.is_empty() && (core == want || (!core.contains(' ') && core == first))
        })
    }
}

/// A name with camelCase split into words, then pose/view words and numbers dropped
/// ("DeepakFront" -> "deepak", "radhe Walk Front" -> "radhe"). Empty when nothing is left.
fn core_name(name: &str) -> String {
    let mut spaced = String::new();
    let mut prev_lower = false;
    for c in name.chars() {
        if c.is_uppercase() && prev_lower {
            spaced.push(' ');
        }
        prev_lower = c.is_lowercase();
        spaced.push(c);
    }
    const DROP: [&str; 16] = [
        "front", "back", "side", "left", "right", "walk", "walking", "run", "sit", "sitting", "stand", "standing", "pose",
        "view", "three", "quarter",
    ];
    normal(&spaced)
        .split(' ')
        .filter(|w| !w.is_empty() && !DROP.contains(w) && !w.chars().all(|c| c.is_ascii_digit()))
        .collect::<Vec<_>>()
        .join(" ")
}

fn normal(name: &str) -> String {
    name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").to_lowercase()
}

/// The character's current rig (the pose showing at `frame`, else at frame 0).
fn rig_of(scene: &Scene, ch: &StageCharacter, frame: u32) -> Option<LayerRigView> {
    buzz_act::pose::rig_shown(scene, ch.folder, frame).or_else(|| buzz_act::pose::rig_shown(scene, ch.folder, 0))
}

/// Remove the keys a performance wrote over `from..to` on a rig's part layers (never frame 0, never a
/// blank key: a pose switch's blank is not ours), so a run again replaces rather than mixes.
fn clear_keys(scene: &mut Scene, view: &LayerRigView, from: u32, to: u32) {
    let layers: Vec<LayerId> = view.layers().collect();
    for layer in layers {
        let starts: Vec<u32> = scene
            .layers()
            .get(layer)
            .map(|l| l.frames.keyframes().iter().filter(|k| k.start > 0 && k.start >= from && k.start < to && !k.objects.is_empty()).map(|k| k.start).collect())
            .unwrap_or_default();
        scene.update_layer(layer, |l| {
            for s in starts {
                l.frames.clear_keyframe(s);
            }
        });
    }
}

/// Write `action` over `frames` on the rig (placement taken once, by the caller).
fn perform_on(scene: &mut Scene, body: ObjectId, placed: Affine, action: Action, frames: std::ops::Range<u32>, step: u32) -> bool {
    if frames.end <= frames.start + 2 {
        return false;
    }
    let performance = Performance { action, frames, amount: if action == Action::Idle { 0.9 } else { 1.0 }, tempo: 1.0, distance: 0.0, step, head_tilt: 0.0 };
    perform::apply_from(scene, body, &performance, placed).is_ok()
}

/// **Blink keys** for the head's `Eyelid` chart over `from..to`: half, shut, half, open for each blink,
/// on the blink times of this character (seeded by name), eyes open at `from`. Returns the keys written.
/// `hold_end` (KEEP_EDITS_AND_ACTING_PLAN S2) is `true` only for a scoped
/// redo (A4): without it, a chart key just inside `to` would otherwise be
/// held forward past `to`, changing what the frames after it show even
/// though they are outside the redo's own range. What the chart shows at
/// `to` is read before any of this writes, and a hold only goes down there
/// afterwards if the write actually left something else showing — so a redo
/// that happens to leave `to`'s own governing key unchanged gains no key of
/// its own there either.
fn write_blinks(scene: &mut Scene, view: &LayerRigView, seed: &str, from: u32, to: u32, fps: f64, existing: buzz_scene::Existing, hold_end: bool) -> usize {
    let Some(face) = buzz_act::face::face_of(scene, view) else { return 0 };
    let Some((spot, frames)) = face.lid else { return 0 };
    let before_at_to = hold_end.then(|| buzz_act::face::chart_track(scene, spot, to, to + 1).first().map(|k| k.1)).flatten();
    let starts: Vec<u32> = crate::episode::blink_starts(seed, to, fps).into_iter().filter(|s| *s >= from).collect();
    let mut keys: Vec<(u32, u32)> = vec![(from, frames[0])];
    for b in &starts {
        for step in [0u32, 2, 4, 6] {
            if b + step < to {
                keys.push((b + step, frames[crate::episode::eye_state(&starts, b + step)]));
            }
        }
    }
    keys.sort_by_key(|k| k.0);
    keys.dedup_by_key(|k| k.0);
    buzz_act::face::rewrite_chart_keys(scene, &face, spot, from, to, &keys, existing);
    if let Some(before) = before_at_to
        && buzz_act::face::chart_track(scene, spot, to, to + 1).first().map(|k| k.1) != Some(before)
    {
        buzz_act::face::put_chart_keys(scene, &face, spot, &[(to, before)]);
    }
    keys.len()
}

// -- moods (user 2026-12-11) -----------------------------------------------------------------------

/// What [`apply_mood`] did.
#[derive(Debug, Clone, PartialEq)]
pub struct MoodReport {
    pub character: String,
    pub mood: Mood,
    /// Mouth keys written (0 when the character has no mouth chart).
    pub mouth_keys: usize,
    /// Blink keys written (0 when it has no eyelid chart).
    pub blink_keys: usize,
    /// The head and body were moved in the mood.
    pub moved: bool,
    /// The mouth chart has drawings of its own for this mood, and they were used.
    pub mood_drawings: bool,
}

/// The Cast character on the stage that `layer` belongs to: its own folder,
/// or the folder it sits in.
pub fn character_of(scene: &Scene, layer: LayerId) -> Option<LayerId> {
    let mut at = Some(layer);
    let mut guard = 0;
    while let Some(id) = at {
        let l = scene.layers().get(id)?;
        if l.kind == LayerKind::Folder && l.cast_source.as_deref().is_some_and(|s| !s.contains('|')) {
            return Some(id);
        }
        at = l.parent;
        guard += 1;
        if guard > 64 {
            return None;
        }
    }
    None
}

/// **Set a character's mood over `from..to`**: its lip sync there reshaped in
/// the mood (the chart's own drawings for the mood used where it has them),
/// its blinks and its head and body movement made again in it, and the mood
/// kept on its folder so it is remembered, and redone when Lip Sync All runs.
/// [`Mood::Normal`] takes a mood off, bringing back the lip sync it reshaped.
/// Everything is made from the character's own traits ([`buzz_scene::mood::CharacterTraits`]).
pub fn apply_mood(scene: &mut Scene, folder: LayerId, from: u32, to: u32, mood: Mood) -> Result<MoodReport, String> {
    // Today's public entry point: no scene has told it the character already
    // carries hand-animated, unstamped keys (A3, still to do), so it passes
    // `Replace` — today's result — and is never nested in another call's own
    // keep-user-keys snapshot (KEEP_EDITS_AND_ACTING_PLAN R1/R6).
    apply_mood_inner(scene, folder, from, to, mood, buzz_scene::Existing::Replace, None)
}

/// Run `write` and mark as generated every keyframe starting in `from..to` that it made or whose
/// artwork it changed, so a later move of the character can carry across them; also stamps it
/// (KEEP_EDITS_AND_ACTING_PLAN A1), so a re-run can tell it apart from a hand edit. Keys it left
/// alone keep their flag and their stamp.
fn mark_generated<R>(scene: &mut Scene, from: u32, to: u32, write: impl FnOnce(&mut Scene) -> R) -> R {
    use std::collections::HashMap;
    use std::sync::Arc;
    let mut before: HashMap<(LayerId, u32), Arc<Vec<Arc<buzz_scene::Object>>>> = HashMap::new();
    for l in scene.layers().iter() {
        for k in l.frames.keyframes() {
            before.insert((l.id, k.start), k.objects.clone());
        }
    }
    let out = write(scene);
    let mut touched: Vec<(LayerId, u32)> = Vec::new();
    for l in scene.layers().iter() {
        for k in l.frames.keyframes() {
            if k.start < from || k.start >= to {
                continue;
            }
            if before.get(&(l.id, k.start)).is_none_or(|o| !Arc::ptr_eq(o, &k.objects)) {
                touched.push((l.id, k.start));
            }
        }
    }
    for (id, start) in touched {
        scene.update_layer(id, |l| {
            if let Some(k) = l.frames.keyframes_mut().iter_mut().find(|k| k.start == start) {
                k.generated = true;
                // `wrote` (KEEP_EDITS_AND_ACTING_PLAN R4) is root/body only, and
                // only ever meaningful once `rebuild_root_placement` has worked
                // out what it should be; it re-stamps every root key it touches
                // itself, overriding this `None`.
                k.stamp = Some(buzz_scene::GeneratedStamp { hash: k.fingerprint(), placed: None, wrote: None });
            }
        });
    }
    out
}

// -- KEEP_EDITS_AND_ACTING_PLAN A2: keep the user's own keys through a re-run --------------------

/// The keep-user-keys snapshot for one character's run, taken once by
/// whichever of `lip_sync_all_except` / `life_and_moods` / `apply_mood_inner`
/// is the outermost call for it; a call nested inside one already running (a
/// mood inside Lip Sync All, or inside Add Life) is passed it explicitly
/// instead of taking its own, and leaves the merge to the outer call — or the
/// first pass's own freshly-generated output would be mistaken for the
/// user's keys.
///
/// **R6**: carried as an ordinary value through the call chain
/// (`Option<&UserKeySnapshot>` — `None` says "begin your own"), not a
/// thread-local: a panic or an early return partway through an outer call
/// could leave a thread-local one sitting there, silently switching every
/// later, unrelated call's own keep-user-keys off (or on, against a
/// character it has nothing to do with) for the rest of the thread's life. A
/// plain value cannot go stale like that — it lives only as long as the
/// stack frames actually passing it.
struct UserKeySnapshot {
    before: std::collections::HashMap<LayerId, Vec<buzz_scene::Keyframe>>,
    root: LayerId,
    placed0: Affine,
}

/// Snapshot `view`'s rig part layers exactly as they are now. Called only by
/// whoever is about to become the outermost keep-user-keys call for this run
/// (i.e. when it was itself passed no outer snapshot).
fn begin_keep_user_keys(scene: &Scene, view: &LayerRigView, placed: Affine) -> UserKeySnapshot {
    let before = view.layers().filter_map(|id| scene.layers().get(id).map(|l| (id, l.frames.keyframes().to_vec()))).collect();
    UserKeySnapshot { before, root: view.root, placed0: placed }
}

/// Put the user's own keys back over `from..to` on every one of `view`'s rig part layers, and
/// rebuild the root/body layer's placement track. Called only by whoever began `snap` itself
/// (never on a snapshot passed down from an outer call — that call will do it once, at its own
/// end).
///
/// `has_stamp` (R1) is decided per character, once, across every one of `snap.before`'s part
/// layers — not from any single layer's own keys — so a part layer with no stamp of its own, in a
/// character that has one elsewhere, is still judged as if it did.
/// Returns how many of `snap.before`'s own keys counted as the user's and
/// were put back (A3: "the status line says how many of the user's keys
/// were kept").
fn end_keep_user_keys(scene: &mut Scene, view: &LayerRigView, from: u32, to: u32, snap: &UserKeySnapshot, existing: buzz_scene::Existing) -> usize {
    let has_stamp = snap.before.values().any(|ks| ks.iter().any(|k| k.start > 0 && k.stamp.is_some()));
    let mut kept = 0usize;
    for layer in view.layers() {
        let Some(before) = snap.before.get(&layer) else { continue };
        kept += before.iter().filter(|k| buzz_scene::is_user_key(k, from, to, has_stamp, existing)).count();
        scene.update_layer(layer, |l| {
            let merged = buzz_scene::merge_user_keys(before, l.frames.keyframes().to_vec(), from, to, has_stamp, existing);
            let length = l.frames.length();
            l.frames = buzz_scene::LayerTimeline::from_parts(merged, length);
        });
    }
    if let Some(root_before) = snap.before.get(&snap.root) {
        layer_rig::rebuild_root_placement(scene, view, root_before, from, to, snap.placed0);
    }
    kept
}

/// Key every part of the rig on `to` as it is drawn there, before the frames up
/// to it are written again, so nothing from `to` on moves.
fn pin_boundary(scene: &mut Scene, view: &LayerRigView, to: u32) {
    for layer in view.layers() {
        if !scene.layers().get(layer).is_some_and(|l| to < l.frames.length()) {
            continue;
        }
        // **R3**: `ensure_keyframe` here, below, makes an ordinary,
        // unstamped key — ordinarily indistinguishable from the user's
        // own. When the key it duplicates was untouched, this one is
        // just as much the automation's, and a later merge must be able
        // to tell so: stamp it, with `placed` worked out on the root.
        let governing = scene.layers().get(layer).and_then(|l| l.frames.keyframe_at(to)).filter(|k| k.is_untouched()).and_then(|k| k.stamp);
        let was_untouched = governing.is_some();
        if !scene.ensure_keyframe(layer, to) || !was_untouched {
            continue;
        }
        let (placed_at_to, wrote_at_to) = if layer == view.root {
            let transform = scene.layers().get(layer).and_then(|l| l.frames.keyframe_at(to)).and_then(|k| k.objects.iter().find(|o| o.id == view.body)).map(|o| o.transform);
            // Where the key it was made from stood, not a fresh reading: that has the breathing in it.
            (governing.and_then(|s| s.placed), transform.map(|t| t.as_coeffs()))
        } else {
            (None, None)
        };
        scene.update_layer(layer, |l| {
            let Some(k) = l.frames.keyframe_at_mut(to) else { return };
            k.stamp = Some(buzz_scene::GeneratedStamp { hash: k.fingerprint(), placed: placed_at_to, wrote: wrote_at_to });
        });
    }
}

// -- acting (KEEP_EDITS_AND_ACTING_PLAN B2, B3) ---------------------------------------------------

/// How one character acts, as its folder keeps it ([`buzz_scene::Layer::acting`]).
/// A lean's `toward` is its own place in `sides`, which says which way that is
/// for this character: -1 its left on screen, 1 its right, 0 unknown.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct SavedActing {
    track: ActingTrack,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sides: Vec<f64>,
}

impl SavedActing {
    fn of(scene: &Scene, folder: LayerId) -> Option<Self> {
        let saved: Self = serde_json::from_str(scene.layers().get(folder)?.acting.as_deref()?).ok()?;
        (!saved.track.is_empty()).then_some(saved)
    }

    fn keep(&self, scene: &mut Scene, folder: LayerId) {
        let text = if self.track.is_empty() { None } else { serde_json::to_string(self).ok() };
        scene.update_layer(folder, |l| l.acting = text);
    }

    /// This acting inside `lo..hi`, and `old` outside it.
    fn over(self, old: Option<Self>, lo: u32, hi: u32) -> Self {
        let mut out = Self::default();
        let mut take = |from: &Self, a: u32, b: u32| {
            if a >= b {
                return;
            }
            out.track.moves.extend(from.track.moves.iter().filter_map(|m| clipped(m, a, b)));
            out.track.accents.extend(from.track.accents.iter().filter(|x| x.at >= a && x.at < b));
            out.track.nods.extend(from.track.nods.iter().filter(|x| x.at >= a && x.at < b));
            for l in &from.track.leans {
                let (s, e) = (l.from.max(a), l.to.min(b));
                if s < e {
                    out.track.leans.push(acting::Lean { from: s, to: e, toward: out.sides.len(), ..*l });
                    out.sides.push(from.sides.get(l.toward).copied().unwrap_or(0.0));
                }
            }
        };
        let old = old.unwrap_or_default();
        take(&old, 0, lo);
        take(&self, lo, hi);
        take(&old, hi, u32::MAX);
        out
    }
}

/// A move inside `a..b`. A gesture cut short would be squeezed into what is
/// left of it, so that piece is plain talk.
fn clipped(m: &acting::Move, a: u32, b: u32) -> Option<acting::Move> {
    let (from, to) = (m.from.max(a), m.to.min(b));
    if from >= to {
        return None;
    }
    let whole = from == m.from && to == m.to;
    Some(if whole || m.action == Action::Talk { acting::Move { from, to, ..*m } } else { acting::Move { from, to, action: Action::Talk, amount: 1.0, tempo: 1.0 } })
}

/// The character's kept acting for `from..to`, unless its mouth has since moved
/// away from it (frames inserted, the lines shifted): then it is out of date.
fn acting_for(scene: &Scene, folder: LayerId, talking: &[std::ops::Range<u32>], from: u32, to: u32) -> Option<SavedActing> {
    let saved = SavedActing::of(scene, folder)?;
    let spoken: u32 = talking.iter().map(|t| t.end.min(to).saturating_sub(t.start.max(from))).sum();
    let shared: u32 = talking
        .iter()
        .flat_map(|t| saved.track.moves.iter().map(move |m| m.to.min(t.end).min(to).saturating_sub(m.from.max(t.start).max(from))))
        .sum();
    (f64::from(shared) >= 0.6 * f64::from(spoken)).then_some(saved)
}

/// **Perform the acting over `from..to`**: its moves, breathing between them,
/// its beats and its reactions on top; in the character's mood when it has one.
fn act_over(scene: &mut Scene, view: &LayerRigView, placed: Affine, act: &SavedActing, style: Option<&mood::MoodStyle>, from: u32, to: u32) -> bool {
    let fps = scene.stage().frame_rate.max(1.0);
    let has_head = view.has_slot(buzz_act::figure::Joint::Head.index());
    let side = |i: usize| act.sides.get(i).copied().unwrap_or(0.0);
    let reacts = |a: u32, b: u32| {
        let near = (fps * 0.5) as u32;
        act.track.nods.iter().any(|n| n.at + near >= a && n.at < b + near) || act.track.leans.iter().any(|l| l.from < b && l.to > a)
    };
    let mut moved = false;
    let mut run = |scene: &mut Scene, m: Option<&acting::Move>, frames: std::ops::Range<u32>| {
        if frames.end <= frames.start + 2 {
            return;
        }
        let talks = m.is_some();
        let mut p = match style {
            Some(style) => mood::performance(style, talks, frames.clone()),
            None => Performance { action: Action::Idle, frames: frames.clone(), amount: if talks { 1.0 } else { 0.9 }, tempo: 1.0, distance: 0.0, step: if talks { 2 } else { 4 }, head_tilt: 0.0 },
        };
        if let Some(m) = m {
            p.action = if m.action.needs_head() && !has_head { Action::Talk } else { m.action };
            // A gesture is the same gesture in any mood, only smaller or larger.
            let by_mood = if p.action == Action::Talk { p.amount } else { p.amount.clamp(0.7, 1.2) };
            p.amount = m.amount * by_mood;
            p.tempo *= m.tempo;
        } else if reacts(frames.start, frames.end) {
            p.step = 2;
        }
        let talk = p.action == Action::Talk;
        let extra = |frame: u32| {
            let o = acting::overlay(&act.track, frame, fps, side);
            perform::Extra { amount: if talk { 1.0 + HANDS_ON_A_BEAT * o.lift_hands } else { 1.0 }, head: o.head, chest: o.chest }
        };
        moved |= perform::apply_from_with(scene, view.body, &p, placed, &extra).is_ok();
    };
    let mut moves: Vec<acting::Move> = act.track.moves.iter().filter_map(|m| clipped(m, from, to)).collect();
    moves.sort_by_key(|m| m.from);
    let mut cursor = from;
    for m in &moves {
        let start = m.from.max(cursor);
        run(scene, None, cursor..start);
        run(scene, Some(m), start..m.to);
        cursor = cursor.max(m.to);
    }
    run(scene, None, cursor..to);
    moved
}

/// How much bigger the talking hands get on a beat, for the planner's hand lift.
const HANDS_ON_A_BEAT: f64 = 4.0;

/// **Plan everybody's acting** from all the lines: one [`SavedActing`] for each
/// of `chars`, in their order. Character symbols count as speakers to look at.
fn plan_acting(scene: &Scene, chars: &[StageCharacter], lines: &[SpokenLine], levels: &[f32], sound_start: u32, fps: f64) -> Vec<SavedActing> {
    let mut names: Vec<String> = chars.iter().map(|c| c.name.clone()).collect();
    let mut place: Vec<Vec<LayerId>> = chars.iter().map(|c| vec![c.folder]).collect();
    let others: Vec<Talker> = talkers(scene).into_iter().filter(|t| t.folder.is_none()).collect();
    let planned: Vec<ActingLine> = lines
        .iter()
        .map(|l| {
            let who = l.speaker.clone().unwrap_or_default();
            let on_stage = chars.iter().position(|c| c.is_speaker(&who));
            let speaker = on_stage.unwrap_or_else(|| {
                names.iter().skip(chars.len()).position(|n| normal(n) == normal(&who)).map(|i| i + chars.len()).unwrap_or_else(|| {
                    names.push(who.clone());
                    place.push(others.iter().find(|t| t.names.iter().any(|n| normal(n) == normal(&who))).map(|t| t.layers.clone()).unwrap_or_default());
                    names.len() - 1
                })
            });
            ActingLine { speaker, narrator: l.narrator || (on_stage.is_none() && who.trim().is_empty()), text: l.text.clone(), frames: span_of(l, sound_start, fps) }
        })
        .collect();
    let x_of = |who: usize, frame: u32| -> Option<f64> {
        let boxes: Vec<buzz_geom::Rect> = place.get(who)?.iter().filter_map(|&l| crate::shot_checks::character_box(scene, l, frame)).collect();
        boxes.into_iter().reduce(|a, b| a.union(b)).map(|b| b.center().x)
    };
    let mut tracks = acting::plan(&planned, levels, sound_start, fps, &names);
    tracks.truncate(chars.len());
    tracks
        .into_iter()
        .enumerate()
        .map(|(i, mut track)| {
            let mut sides = Vec::with_capacity(track.leans.len());
            for lean in &mut track.leans {
                let towards = match (x_of(i, lean.from), x_of(lean.toward, lean.from)) {
                    (Some(me), Some(them)) if (them - me).abs() > 1.0 => (them - me).signum(),
                    _ => 0.0,
                };
                let mirrored = rig_of(scene, &chars[i], lean.from).and_then(|v| layer_rig::stand(scene, &v)).is_some_and(|p| p.determinant() < 0.0);
                lean.toward = sides.len();
                sides.push(if mirrored { -towards } else { towards });
            }
            SavedActing { track, sides }
        })
        .collect()
}

/// [`apply_mood`]'s real body (KEEP_EDITS_AND_ACTING_PLAN R1/R6). `existing`
/// is what an unstamped character's keys count as — only when the character
/// turns out to hold no stamp at all; `outer` is the keep-user-keys snapshot
/// an ancestor call already began, when this call is nested inside one
/// (a mood inside Lip Sync All or inside Add Life): `None` to begin its own.
fn apply_mood_inner(scene: &mut Scene, folder: LayerId, from: u32, to: u32, mood: Mood, existing: buzz_scene::Existing, outer: Option<&UserKeySnapshot>) -> Result<MoodReport, String> {
    let ch = stage_characters(scene).into_iter().find(|c| c.folder == folder).ok_or("Not a Cast character on the stage")?;
    let to = to.max(from + 1);
    let fps = scene.stage().frame_rate.max(1.0);
    let (traits, spans) = scene.layers().get(folder).map(|l| (l.traits.unwrap_or_default(), l.moods.clone())).unwrap_or_default();
    let style = mood::style(&traits, mood);
    let plain = mood == Mood::Normal && traits == buzz_scene::mood::CharacterTraits::default();
    let mut report = MoodReport { character: ch.name.clone(), mood, mouth_keys: 0, blink_keys: 0, moved: false, mood_drawings: false };
    let view = rig_of(scene, &ch, from).ok_or_else(|| format!("{}: no rig showing", ch.name))?;
    let face = buzz_act::face::face_of(scene, &view);

    // The mouth as it was before any mood: the moods' own record where one is
    // set, what the chart shows everywhere else.
    let mut base: Vec<(u32, u32)> = Vec::new();
    if let Some(spot) = face.as_ref().and_then(|f| f.mouth) {
        let shown = buzz_act::face::chart_track(scene, spot, from, to);
        let mut frames: Vec<u32> = Vec::with_capacity((to - from) as usize);
        let mut current = shown.first().map_or(0, |k| k.1);
        let mut keys = shown.iter().peekable();
        for f in from..to {
            while let Some(&&(at, v)) = keys.peek() {
                if at > f {
                    break;
                }
                current = v;
                keys.next();
            }
            frames.push(current);
        }
        for span in &spans {
            let mut v = None;
            let mut keys = span.base_mouth.iter().peekable();
            for f in span.from.max(from)..span.to.min(to) {
                while let Some(&&(at, shape)) = keys.peek() {
                    if at > f {
                        break;
                    }
                    v = Some(shape);
                    keys.next();
                }
                if v.is_none() {
                    v = span.base_mouth.iter().rev().find(|k| k.0 <= f).map(|k| k.1);
                }
                if let Some(v) = v {
                    frames[(f - from) as usize] = v;
                }
            }
        }
        for (i, v) in frames.iter().enumerate() {
            if base.last().is_none_or(|k| k.1 != *v) {
                base.push((from + i as u32, *v));
            }
        }
    }

    // Remember the mood, and the mouth it reshaped. Normal for a character
    // with no traits of its own remembers nothing: it is the character as it
    // is. Every frame whose mouth was reshaped is covered by a span holding
    // the mouth it had before, so nothing is ever reshaped twice.
    let kept = if plain { None } else { Some(mood.name()) };
    let mut next = buzz_scene::mood::set_span(&spans, from, to, kept);
    if let Some(span) = next.iter_mut().find(|s| s.from == from && s.to == to && kept.is_some_and(|k| s.mood == k)) {
        span.base_mouth = base.clone();
    }
    scene.update_layer(folder, |l| l.moods = next);

    // The mouth.
    let mut visemes: Vec<(u32, Viseme)> = Vec::new();
    if let (Some(face), Some(spot)) = (face.as_ref(), face.as_ref().and_then(|f| f.mouth)) {
        let chart = buzz_act::face::mouth_chart(scene, face);
        let map = chart.map(|c| buzz_act::face::viseme_map_of(scene, c)).unwrap_or(std::array::from_fn(|i| i as u32));
        visemes = base.iter().map(|&(f, c)| (f, buzz_act::face::viseme_of_frame(&map, c))).collect();
        let after = buzz_act::face::chart_track(scene, spot, to, to + 1).first().map(|k| k.1);
        let mut keys: Vec<(u32, u32)> = if plain {
            base.clone()
        } else {
            let mouths = chart.map(|c| mood::mood_mouths(scene, c, mood)).unwrap_or_default();
            report.mood_drawings = !mouths.is_empty();
            mood::reshape(&visemes, to, &style).into_iter().map(|(f, v)| (f, mood::chart_frame(&map, &mouths, v))).collect()
        };
        if let Some(after) = after {
            keys.push((to, after));
        }
        if !keys.is_empty() {
            buzz_act::face::rewrite_chart_keys(scene, face, spot, from, to, &keys, existing);
            report.mouth_keys = keys.len();
        }
    }

    // The eyes.
    if let Some((spot, lids)) = face.as_ref().and_then(|f| f.lid) {
        let after = buzz_act::face::chart_track(scene, spot, to, to + 1).first().map(|k| k.1);
        let mut keys = mood::blink_keys(&ch.name, from, to, fps, &style, lids);
        if let Some(after) = after {
            keys.push((to, after));
        }
        if let Some(face) = face.as_ref() {
            buzz_act::face::rewrite_chart_keys(scene, face, spot, from, to, &keys, existing);
        }
        report.blink_keys = keys.len();
    }

    // The head and body: talking where the mouth is, breathing between.
    if let Some(placed) = layer_rig::stand(scene, &view) {
        pin_boundary(scene, &view, to);
        let owned = outer.is_none().then(|| begin_keep_user_keys(scene, &view, placed));
        mark_generated(scene, from, to, |scene| {
            clear_keys(scene, &view, from, to);
            let talking = if visemes.is_empty() { Vec::new() } else { mood::talking_spans(&visemes, from, to) };
            if let Some(act) = acting_for(scene, folder, &talking, from, to) {
                report.moved |= act_over(scene, &view, placed, &act, Some(&style), from, to);
                return;
            }
            let mut cursor = from;
            let mut run = |scene: &mut Scene, talk: bool, frames: std::ops::Range<u32>| {
                if frames.end > frames.start + 2 {
                    let p = mood::performance(&style, talk, frames);
                    report.moved |= perform::apply_from(scene, view.body, &p, placed).is_ok();
                }
            };
            for t in &talking {
                if t.start > cursor {
                    run(scene, false, cursor..t.start);
                }
                run(scene, true, t.clone());
                cursor = t.end;
            }
            if cursor < to {
                run(scene, false, cursor..to);
            }
        });
        if let Some(snap) = &owned {
            end_keep_user_keys(scene, &view, from, to, snap, existing);
        }
    }
    Ok(report)
}

/// Where a Cast character's traits are kept: beside its Cast file
/// (`<name>.traits.json`), so every shot that casts it has them.
pub fn traits_path(asset: &Asset) -> std::path::PathBuf {
    let stem = asset.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| asset.name.clone());
    asset.path.with_file_name(format!("{stem}.traits.json"))
}

/// The traits kept for a Cast character, if any were set.
pub fn load_traits(asset: &Asset) -> Option<buzz_scene::mood::CharacterTraits> {
    let text = std::fs::read_to_string(traits_path(asset)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Keep a Cast character's traits for every shot that casts it; ordinary
/// traits remove the file.
pub fn save_traits(asset: &Asset, traits: &buzz_scene::mood::CharacterTraits) -> std::io::Result<()> {
    let path = traits_path(asset);
    if *traits == buzz_scene::mood::CharacterTraits::default() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    std::fs::write(path, serde_json::to_string_pretty(traits).map_err(std::io::Error::other)?)
}

/// **Make a character's moods again** over `from..to`: each mood set on it
/// there, and its own traits where no mood is set. `fresh_mouth` when Lip Sync
/// All has just written its mouth anew: the moods then reshape the new lip
/// sync. Otherwise (Add Life redoing breath and blinks) each mood reshapes the
/// mouth it kept, so nothing is reshaped twice. Returns the stretches made.
///
/// Today's public entry: always `Existing::Replace` and never nested
/// (KEEP_EDITS_AND_ACTING_PLAN R1/R6) — see [`reapply_moods_in`] for a caller
/// already inside its own keep-user-keys run.
pub fn reapply_moods(scene: &mut Scene, folder: LayerId, from: u32, to: u32, fresh_mouth: bool) -> usize {
    reapply_moods_in(scene, folder, from, to, fresh_mouth, buzz_scene::Existing::Replace, None)
}

fn reapply_moods_in(scene: &mut Scene, folder: LayerId, from: u32, to: u32, fresh_mouth: bool, existing: buzz_scene::Existing, outer: Option<&UserKeySnapshot>) -> usize {
    let (traits, spans) = scene.layers().get(folder).map(|l| (l.traits.unwrap_or_default(), l.moods.clone())).unwrap_or_default();
    if fresh_mouth {
        scene.update_layer(folder, |l| l.moods.clear());
    }
    let mut jobs: Vec<(u32, u32, Mood)> = spans
        .iter()
        .filter(|s| s.from < to && s.to > from)
        .filter_map(|s| Mood::from_name(&s.mood).map(|m| (s.from, s.to, m)))
        .collect();
    if traits != buzz_scene::mood::CharacterTraits::default() {
        let mut cursor = from;
        let mut covered: Vec<(u32, u32)> = spans.iter().map(|s| (s.from, s.to)).collect();
        covered.sort();
        for (a, b) in covered {
            if a > cursor {
                jobs.push((cursor, a.min(to), Mood::Normal));
            }
            cursor = cursor.max(b);
        }
        if cursor < to {
            jobs.push((cursor, to, Mood::Normal));
        }
    }
    jobs.retain(|j| j.1 > j.0);
    jobs.sort_by_key(|j| j.0);
    jobs.into_iter().filter(|&(a, b, m)| apply_mood_inner(scene, folder, a, b, m, existing, outer).is_ok()).count()
}

/// What [`add_life`] did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LifeReport {
    /// The characters given life.
    pub characters: Vec<String>,
    pub breath_keys: usize,
    pub blink_keys: usize,
}

/// **Breath and blinks for every Cast character on the stage** from `from` to `to`.
pub fn add_life(scene: &mut Scene, from: u32, to: u32) -> LifeReport {
    let mut report = LifeReport::default();
    let fps = scene.stage().frame_rate.max(1.0);
    let to = to.max(from + 8);
    for ch in stage_characters(scene) {
        if life_and_moods(scene, &ch, from, to, fps, &mut report, buzz_scene::Existing::Replace) {
            report.characters.push(ch.name.clone());
        }
    }
    report
}

/// [`life_of`] then [`reapply_moods_in`] (breath and blinks in the character's own moods and
/// traits), kept to one keep-user-keys snapshot (KEEP_EDITS_AND_ACTING_PLAN A2): taken once,
/// before either runs, so the moods applied right after do not mistake Add Life's own fresh
/// breath for the user's keys. Never itself nested inside another call's own snapshot — both of
/// its callers ([`add_life`], [`cast_into_shot`]) are top-level.
fn life_and_moods(scene: &mut Scene, ch: &StageCharacter, from: u32, to: u32, fps: f64, report: &mut LifeReport, existing: buzz_scene::Existing) -> bool {
    let view = rig_of(scene, ch, from);
    let placed = view.as_ref().and_then(|v| layer_rig::stand(scene, v));
    let snap = match (&view, placed) {
        (Some(view), Some(placed)) => Some(begin_keep_user_keys(scene, view, placed)),
        _ => None,
    };
    let any = life_of(scene, ch, from, to, fps, report, existing);
    reapply_moods_in(scene, ch.folder, from, to, false, existing, snap.as_ref());
    if let (Some(view), Some(snap)) = (&view, &snap) {
        end_keep_user_keys(scene, view, from, to, snap, existing);
    }
    any
}

/// When the character's mouth is open, off its mouth chart.
fn shown_talking(scene: &Scene, view: &LayerRigView, from: u32, to: u32) -> Vec<std::ops::Range<u32>> {
    let Some(face) = buzz_act::face::face_of(scene, view) else { return Vec::new() };
    let Some(spot) = face.mouth else { return Vec::new() };
    let map = buzz_act::face::mouth_chart(scene, &face).map(|c| buzz_act::face::viseme_map_of(scene, c)).unwrap_or(std::array::from_fn(|i| i as u32));
    let track: Vec<(u32, Viseme)> = buzz_act::face::chart_track(scene, spot, from, to).into_iter().map(|(f, c)| (f, buzz_act::face::viseme_of_frame(&map, c))).collect();
    mood::talking_spans(&track, from, to)
}

fn life_of(scene: &mut Scene, ch: &StageCharacter, from: u32, to: u32, fps: f64, report: &mut LifeReport, existing: buzz_scene::Existing) -> bool {
    mark_generated(scene, from, to, |scene| life_of_inner(scene, ch, from, to, fps, report, existing))
}

fn life_of_inner(scene: &mut Scene, ch: &StageCharacter, from: u32, to: u32, fps: f64, report: &mut LifeReport, existing: buzz_scene::Existing) -> bool {
    let Some(view) = rig_of(scene, ch, from) else { return false };
    let body = view.body;
    let mut any = false;
    if let Some(placed) = layer_rig::stand(scene, &view) {
        clear_keys(scene, &view, from, to);
        // Life given to a character that acts its lines keeps the acting.
        let talking = shown_talking(scene, &view, from, to);
        let act = acting_for(scene, ch.folder, &talking, from, to);
        if act.is_some_and(|act| act_over(scene, &view, placed, &act, None, from, to)) || perform_on(scene, body, placed, Action::Idle, from..to, 4) {
            report.breath_keys += ((to - from) / 4) as usize;
            any = true;
        }
    }
    let n = write_blinks(scene, &view, &ch.name, from, to, fps, existing, false);
    report.blink_keys += n;
    any || n > 0
}

/// What [`cast_into_shot`] put on the stage.
#[derive(Debug, Clone, PartialEq)]
pub struct Cast {
    /// The character's folder (a combined Cast asset unpacked as a layer rig), `None` for a plain asset.
    pub folder: Option<LayerId>,
    /// The layers that arrived.
    pub layers: Vec<LayerId>,
    pub life: LifeReport,
}

/// Where the n-th character stands across the stage (fraction of its width).
const SLOTS: [f64; 5] = [0.5, 0.3, 0.7, 0.15, 0.85];

/// **Put a Cast character into the shot**: a combined asset is unpacked as a layer rig (its Front pose, a
/// folder named after it, a head of its own), stood on the ground in the next free place across the
/// stage, and, with `life`, given breath and blinks from frame `from` to the scene's end.
pub fn cast_into_shot(scene: &mut Scene, assets: &AssetLibrary, asset: &Asset, life: bool, from: u32) -> Result<Cast, String> {
    let already = stage_characters(scene).len();
    let (placed, folder) = crate::episode::place_cast(scene, assets, asset)?;
    let Some(bounds) = placed.bounds else {
        return Err(format!("{:?} has nothing to draw", asset.name));
    };
    let stage = scene.stage().stage_rect();
    let height = stage.height() * 0.62;
    let x = stage.x0 + stage.width() * SLOTS[already % SLOTS.len()];
    let feet = stage.y1 - stage.height() * 0.08;
    let (t, _) = crate::episode::stand_on(bounds, height, x, feet);
    crate::episode::transform_layers(scene, &placed.top, t);
    // On its own new layers **from the playhead**, empty before it, and lasting to the scene's
    // end (a placed layer is as long as its symbol).
    let to = scene.frame_count().max(from + 24);
    for id in placed.all.iter().copied().chain(folder) {
        scene.update_layer(id, |l| {
            if from > 0 {
                l.frames.delay(from);
            }
            if l.frames.length() < to {
                l.frames.insert_frame(to - 1);
            }
        });
    }
    // The parts stand on frame `from`, so they show their own frame `from` (user 2026-12-19).
    let standing: Vec<_> = placed.all.iter().copied().chain(folder).filter_map(|id| scene.layers().get(id)).flat_map(|l| l.objects_at(from).iter().map(|o| o.id)).collect();
    crate::editor::sync_placed(scene, from, &standing);
    // The character's own traits, as kept in the Cast.
    if let (Some(folder), Some(traits)) = (folder, load_traits(asset)) {
        scene.update_layer(folder, |l| l.traits = Some(traits));
    }
    let mut report = LifeReport::default();
    if life && let Some(folder) = folder {
        let ch = StageCharacter { folder, name: scene.layers().get(folder).map(|l| l.name.clone()).unwrap_or_default(), source: String::new() };
        let fps = scene.stage().frame_rate.max(1.0);
        if life_and_moods(scene, &ch, from, to, fps, &mut report, buzz_scene::Existing::Replace) {
            report.characters.push(ch.name);
        }
    }
    Ok(Cast { folder, layers: placed.all, life: report })
}

// -- E3: lip sync all ----------------------------------------------------------------------

/// One spoken line found in the recording: who says it, what and when (seconds in the clip).
#[derive(Debug, Clone, PartialEq)]
pub struct SpokenLine {
    /// `None` when the speaker is not known.
    pub speaker: Option<String>,
    /// A voice over the picture (a narrator): nobody's mouth moves.
    pub narrator: bool,
    pub text: String,
    pub start: f64,
    pub end: f64,
}

/// **Find the script's lines in the recording**: its utterances are matched to the script's lines in order
/// (with the transcript when there is one), and each matched line carries its speaker.
pub fn find_lines(clip: &Clip, heard: &[Heard], scenes: &[&ScriptScene], path: &std::path::Path) -> (Vec<SpokenLine>, Vec<String>) {
    let plan = audio_align::plan(scenes, path, clip, if heard.is_empty() { None } else { Some(heard) });
    let mut lines = Vec::new();
    for AudioLine { scene, item, start, end } in &plan.lines {
        let Some(src) = scenes.iter().find(|s| s.number == *scene) else { continue };
        let Some(Item::Dialogue(d)) = src.items.get(*item) else { continue };
        let narrator = d.voice == Voice::VoiceOver || normal(&d.speaker) == "narrator";
        lines.push(SpokenLine { speaker: Some(d.speaker.clone()), narrator, text: d.text.clone(), start: *start, end: *end });
    }
    (lines, plan.notes)
}

/// What hearing the dialogue found.
#[derive(Debug, Clone)]
pub struct Hearing {
    pub lines: Vec<SpokenLine>,
    /// The mouth shapes in the recording, from its first frame.
    pub visemes: VisemeTrack,
    /// How loud the recording is, frame by frame from its start.
    pub levels: Vec<f32>,
    pub notes: Vec<String>,
    /// Rhubarb's keys over the whole recording, `(frame from its start,
    /// mouth chart slot)`, when Rhubarb ran: what a talking command's lip sync
    /// is cut from.
    pub rhubarb: Option<Vec<(u32, usize)>>,
    /// Seconds the hearing took.
    pub secs: f64,
    pub model: String,
}

/// **Hear the dialogue**: transcribe the recording locally (Whisper, when it is installed), find the
/// script's lines in it ([`find_lines`]) or, with no script, take what was heard as the lines and give each
/// to the character whose name it mentions; read the mouth shapes. Blocks: run it off the UI thread.
pub fn hear_dialogue(
    clip: &Clip,
    script: &buzz_act::screenplay::Screenplay,
    characters: &[String],
    fps: f64,
    progress: &mut dyn FnMut(usize, usize),
    cancel: &dyn Fn() -> bool,
) -> Result<Hearing, String> {
    let started = std::time::Instant::now();
    let mut notes = Vec::new();
    let mut model = "no transcript".to_string();
    let mut transcript: Vec<Heard> = Vec::new();
    let multi = buzz_ai::transcribe::multi_ready();
    if multi || buzz_ai::transcribe::installed_whisper().is_ok() {
        // **The multilingual model first**: it hears Hindi and Hinglish, where
        // base.en hears English-looking nonsense.
        let heard = if multi {
            buzz_ai::transcribe::transcribe_clip_multi(clip, progress, cancel).map(|(t, langs)| (t, format!("Whisper small multilingual ({langs})")))
        } else {
            buzz_ai::transcribe::transcribe_clip(clip, progress, cancel).map(|t| (t, "Whisper base.en".to_string()))
        };
        match heard {
            Ok((t, name)) => {
                model = format!("{name}, {}", t.provider);
                transcript = t.segments.into_iter().map(|s| Heard { start: s.start, end: s.end, text: s.text }).collect();
            }
            Err(e) => {
                if cancel() {
                    return Err("cancelled".into());
                }
                notes.push(format!("no transcript ({e}); the lines are found by their lengths"));
            }
        }
    } else {
        notes.push("no speech model is installed (AI > Models > Whisper small multilingual hears Hindi); the lines are found by the pauses in the recording".to_string());
    }
    let scenes: Vec<&ScriptScene> = script.scenes.iter().collect();
    let mut lines: Vec<SpokenLine>;
    if scenes.is_empty() {
        // No script: what was heard is the line, spoken by the character it names.
        lines = transcript
            .iter()
            .map(|h| {
                let speaker = characters.iter().find(|c| normal(&h.text).split(' ').any(|w| normal(c).split(' ').next() == Some(w))).cloned();
                SpokenLine { narrator: speaker.is_none(), speaker, text: h.text.trim().to_string(), start: h.start, end: h.end }
            })
            .collect();
        notes.push("no script loaded in the Episode window: lines that do not name a character count as narration".to_string());
    } else {
        let (found, n) = find_lines(clip, &transcript, &scenes, std::path::Path::new(""));
        lines = found;
        notes.extend(n);
    }
    lines.sort_by(|a, b| a.start.total_cmp(&b.start));
    // **Rhubarb's mouths when it is installed**, the same ones Lip Sync and
    // Shift+A write; the built-in reader otherwise.
    // The speech-sound model when it is installed (`crate::mouths`).
    let rhubarb = if crate::mouths::available() {
        match crate::mouths::heard_keys(clip, fps, cancel) {
            Ok(keys) => Some(keys),
            Err(e) => {
                notes.push(format!("{} did not run ({e}); the built-in mouth reader was used", crate::mouths::ear()));
                None
            }
        }
    } else {
        notes.push("neither the speech-sound model nor Rhubarb is installed; the built-in mouth reader was used".to_string());
        None
    };
    let visemes = match &rhubarb {
        Some(keys) => track_from_rhubarb(keys, clip.duration_frames(fps), fps),
        None => buzz_audio::analyse_visemes(clip, fps, &buzz_audio::LipSyncOptions::default()),
    };
    Ok(Hearing { levels: clip.frame_levels(fps), lines, visemes, rhubarb, notes, secs: started.elapsed().as_secs_f64(), model })
}

/// What Lip Sync All Characters did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LipSyncAllReport {
    pub lines: usize,
    /// Lines given to a character on the stage.
    pub matched: usize,
    pub narrator_lines: usize,
    /// Lines whose speaker has no character on the stage: `SPEAKER: first words`.
    pub unmatched: Vec<String>,
    pub characters: Vec<String>,
    /// Characters with a mouth (a `Mouth` layer in the head, or a mouth part) that were written.
    pub mouths: Vec<String>,
    pub warnings: Vec<String>,
    /// How many of the user's own keys (A2/A3) were put back, across every
    /// character this run touched.
    pub user_keys_kept: usize,
}

/// The frames a line covers on the scene's timeline.
fn span_of(l: &SpokenLine, sound_start: u32, fps: f64) -> std::ops::Range<u32> {
    let a = sound_start + (l.start * fps).round() as u32;
    let b = sound_start + (l.end * fps).round() as u32;
    a..b.max(a + 2)
}

fn even(frame: u32) -> u32 {
    frame & !1
}

/// **Lip sync every character from the lines**: for each character on the stage the mouth over their own
/// lines (closed everywhere else), `Talk` over those lines and breath in between, blinks throughout.
/// `track` is the shapes heard in the recording from its first frame at `sound_start`. One scene edit:
/// the caller wraps it in one undo step. Writing again replaces what was written.
pub fn lip_sync_all(scene: &mut Scene, track: &VisemeTrack, sound_start: u32, lines: &[SpokenLine]) -> LipSyncAllReport {
    lip_sync_all_except(scene, track, sound_start, lines, &HashSet::new(), buzz_scene::Existing::Replace, None, None, None)
}

/// [`lip_sync_all`], leaving alone the characters in `skip` (by folder):
/// the ones the person's own talking command performs instead. `existing`
/// (KEEP_EDITS_AND_ACTING_PLAN R1) is what an unstamped character's keys
/// count as.
///
/// **A4**: `only` (`None` = every character on the stage) and `range`
/// (`None` = the whole scene) are Redo Lip Sync for Selection's scope.
/// Outside `range` no keyframe of any layer changes — not even by a frame —
/// and a character not in `only` is left exactly as it stood, same as one in
/// `skip`. A line that only partly falls in `range` is written on the frames
/// inside it alone.
///
/// `acting` (B2): how loud the recording is, frame by frame from `sound_start`,
/// to act the lines with (gestures, beats, listeners reacting); `None` is plain
/// talk and breath, and forgets the acting a character had.
pub fn lip_sync_all_except(
    scene: &mut Scene,
    track: &VisemeTrack,
    sound_start: u32,
    lines: &[SpokenLine],
    skip: &HashSet<LayerId>,
    existing: buzz_scene::Existing,
    only: Option<&HashSet<LayerId>>,
    range: Option<(u32, u32)>,
    acting: Option<&[f32]>,
) -> LipSyncAllReport {
    let fps = scene.stage().frame_rate.max(1.0);
    let mut report = LipSyncAllReport { lines: lines.len(), ..Default::default() };
    let chars = stage_characters(scene);
    let natural_end = scene.frame_count().max(lines.iter().map(|l| span_of(l, sound_start, fps).end).max().unwrap_or(0) + 12);
    let (lo, hi) = range.unwrap_or((0, natural_end));
    // Only the unscoped (whole-scene) call pads the mouth chart a frame past
    // `natural_end`, exactly as it always has; a scoped redo never writes
    // past its own `hi`.
    let mouth_hi = if range.is_none() { natural_end + 1 } else { hi };
    let mut claimed: HashSet<usize> = HashSet::new();
    let mut spans: Vec<Vec<std::ops::Range<u32>>> = vec![Vec::new(); chars.len()];
    for l in lines {
        if l.narrator {
            report.narrator_lines += 1;
            continue;
        }
        let who = l.speaker.clone().unwrap_or_default();
        let words: Vec<&str> = l.text.split_whitespace().take(5).collect();
        if chars.iter().any(|c| skip.contains(&c.folder) && c.is_speaker(&who)) {
            report.matched += 1;
            continue;
        }
        match chars.iter().position(|c| c.is_speaker(&who)) {
            Some(i) => {
                let span = span_of(l, sound_start, fps);
                let clipped = span.start.max(lo)..span.end.min(hi);
                if clipped.start < clipped.end {
                    spans[i].push(clipped);
                }
                claimed.insert(i);
                report.matched += 1;
            }
            None => report.unmatched.push(format!("{}: {}", if who.is_empty() { "?" } else { &who }, words.join(" "))),
        }
    }
    let mut planned = acting.map(|levels| plan_acting(scene, &chars, lines, levels, sound_start, fps));
    for (i, ch) in chars.iter().enumerate() {
        if skip.contains(&ch.folder) || only.is_some_and(|o| !o.contains(&ch.folder)) {
            continue;
        }
        let Some(view) = rig_of(scene, ch, 0) else {
            if !spans[i].is_empty() {
                report.warnings.push(format!("{}: not a rig, so it does not perform", ch.name));
            }
            continue;
        };
        let body = view.body;
        let Some(placed) = layer_rig::stand(scene, &view) else { continue };
        if range.is_some() {
            pin_boundary(scene, &view, hi);
        }
        // The acting is worked out from every line and kept for the frames written.
        let fresh = planned.as_mut().map(|p| std::mem::take(&mut p[i])).unwrap_or_default();
        let act = match range {
            Some(_) => fresh.over(SavedActing::of(scene, ch.folder), lo, hi),
            None => fresh,
        };
        act.keep(scene, ch.folder);
        // One keep-user-keys snapshot for this character's whole run
        // (KEEP_EDITS_AND_ACTING_PLAN A2): taken here, before any of it, so the
        // mood reapplied below does not mistake this pass's own fresh talk for
        // the user's keys.
        let snap = begin_keep_user_keys(scene, &view, placed);
        mark_generated(scene, lo, hi, |scene| {
            clear_keys(scene, &view, lo, hi);
            if acting.is_some() {
                act_over(scene, &view, placed, &act, None, lo, hi);
                return;
            }
            // Talk over the character's lines (merging lines a breath apart), breath in the gaps.
            let mut talks: Vec<std::ops::Range<u32>> = Vec::new();
            for s in &spans[i] {
                let s = even(s.start.saturating_sub(2)).max(lo)..(s.end + 2).min(hi);
                match talks.last_mut() {
                    Some(last) if s.start <= last.end + 8 => last.end = last.end.max(s.end),
                    _ => talks.push(s),
                }
            }
            talks.sort_by_key(|t| t.start);
            let mut cursor = lo;
            for t in &talks {
                if t.start > cursor + 3 {
                    perform_on(scene, body, placed, Action::Idle, cursor..t.start, 4);
                }
                perform_on(scene, body, placed, Action::Talk, t.clone(), 2);
                cursor = t.end;
            }
            if cursor + 3 < hi {
                perform_on(scene, body, placed, Action::Idle, cursor..hi, 4);
            }
        });
        write_blinks(scene, &view, &ch.name, lo, hi, fps, existing, range.is_some());
        let mouthed = write_mouth(scene, &view, track, sound_start, &spans[i], lo, mouth_hi, existing, range.is_some());
        // Its moods and traits, made again over the new lip sync.
        reapply_moods_in(scene, ch.folder, lo, hi, true, existing, Some(&snap));
        report.user_keys_kept += end_keep_user_keys(scene, &view, lo, hi, &snap, existing);
        if mouthed {
            report.mouths.push(ch.name.clone());
        } else if !spans[i].is_empty() {
            report.warnings.push(format!("{}: no mouth found on the rig, so its lines are not lip-synced", ch.name));
        }
        report.characters.push(ch.name.clone());
    }
    report
}

/// **A3**: characters on the stage the built-in writer would touch (not in
/// `skip`, and — for a redo scoped by A4 — in `only` when it is `Some`) with
/// a body key after frame 0 and not one stamp anywhere on their rig —
/// hand-animated, or written by an older version; the two cannot be told
/// apart from the keys alone, so Lip Sync All Characters asks once instead
/// of guessing. Named for the window, in stage order.
pub fn unmarked_characters(scene: &Scene, skip: &HashSet<LayerId>, only: Option<&HashSet<LayerId>>) -> Vec<String> {
    stage_characters(scene)
        .into_iter()
        .filter(|c| !skip.contains(&c.folder) && !only.is_some_and(|o| !o.contains(&c.folder)))
        .filter_map(|c| {
            let view = rig_of(scene, &c, 0)?;
            let keys: Vec<buzz_scene::Keyframe> = view.layers().filter_map(|id| scene.layers().get(id)).flat_map(|l| l.frames.keyframes().iter().cloned()).collect();
            let has_stamp = keys.iter().any(|k| k.start > 0 && k.stamp.is_some());
            let has_body_key = keys.iter().any(|k| k.start > 0 && !k.is_blank());
            (!has_stamp && has_body_key).then_some(c.name)
        })
        .collect()
}

/// Which of `talkers` the current selection means (A4, Redo Lip Sync for
/// Selection): a Cast character or character symbol counts as selected
/// when one of the objects selected on the stage sits on one of its
/// layers, or one of its own layers is itself among the selected layers
/// (picked in the layers list).
pub fn selected_talkers(scene: &Scene, talkers: &[Talker], objects: &[ObjectId], layers: &[LayerId]) -> HashSet<usize> {
    talkers
        .iter()
        .enumerate()
        .filter(|(_, t)| t.layers.iter().any(|l| layers.contains(l)) || objects.iter().any(|&o| scene.find_object(o).is_some_and(|(layer, _)| t.layers.contains(&layer))))
        .map(|(i, _)| i)
        .collect()
}

/// **A4's hearing cache key**: a hash of the sound's own sample count, rate
/// and channels, every 97th sample (S3 — this runs wherever the Sequence
/// menu is drawn; walking millions of samples every frame is not "fast
/// enough to tell whether the last hearing still applies"), the script
/// text, the fps and the character names. In memory only: unlike a
/// [`buzz_scene::GeneratedStamp`] this never has to be stable across a
/// save/load or a platform, so the standard hasher is fine here.
pub fn hearing_key(clip: &buzz_audio::Clip, script_text: &str, fps: f64, names: &[String]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    clip.sample_rate.hash(&mut h);
    clip.channels.hash(&mut h);
    clip.samples.len().hash(&mut h);
    for s in clip.samples.iter().step_by(97) {
        s.to_bits().hash(&mut h);
    }
    script_text.hash(&mut h);
    fps.to_bits().hash(&mut h);
    names.hash(&mut h);
    h.finish()
}

/// The mouth of one character over `lo..hi`: the shapes heard over its own
/// lines there, Rest everywhere else in that window — never outside it, so a
/// scoped redo (A4) never touches a mouth key past its own `hi`. The
/// unscoped caller still pads `hi` a frame past the scene's own end, exactly
/// as it always has. `hold_end` is S2's own hold, for a scoped redo only:
/// read before the write, in case what the write leaves showing at `hi`
/// turns out to differ (the key that used to hold it there was itself
/// rewritten) — a hold only goes down then, so a redo that happens to leave
/// `hi`'s own key unchanged gains no key of its own there either.
fn write_mouth(scene: &mut Scene, view: &LayerRigView, track: &VisemeTrack, sound_start: u32, spans: &[std::ops::Range<u32>], lo: u32, hi: u32, existing: buzz_scene::Existing, hold_end: bool) -> bool {
    let mut frames = vec![Viseme::Rest; hi.saturating_sub(lo) as usize];
    for s in spans {
        for f in s.clone() {
            let Some(offset) = f.checked_sub(sound_start) else { continue };
            let Some(idx) = f.checked_sub(lo) else { continue };
            if let Some(slot) = frames.get_mut(idx as usize) {
                *slot = track.at(offset);
            }
        }
    }
    let mine = VisemeTrack { frames, fps: track.fps };
    if let Some(face) = buzz_act::face::face_of(scene, view)
        && let Some(spot) = face.mouth
    {
        let before_at_hi = hold_end.then(|| buzz_act::face::chart_track(scene, spot, hi, hi + 1).first().map(|k| k.1)).flatten();
        let keys: Vec<(u32, u32)> = buzz_act::face::mouth_keys(scene, &face, &mine.runs()).into_iter().map(|(f, c)| (f + lo, c)).collect();
        buzz_act::face::rewrite_chart_keys(scene, &face, spot, lo, hi, &keys, existing);
        if let Some(before) = before_at_hi
            && buzz_act::face::chart_track(scene, spot, hi, hi + 1).first().map(|k| k.1) != Some(before)
        {
            buzz_act::face::put_chart_keys(scene, &face, spot, &[(hi, before)]);
        }
        return true;
    }
    if let Some(mouth) = buzz_act::textsync::find_layer_rig_mouth(scene, view) {
        return buzz_act::textsync::write_layer_rig_mouth(scene, mouth, &mine, lo).is_ok();
    }
    false
}

/// The mouth shapes Rhubarb's keys stand for, frame by frame over `length`
/// frames: the slots of `rhubarb::animate_slot` read back as visemes, so the
/// character writer can put them on any mouth chart.
pub fn track_from_rhubarb(keys: &[(u32, usize)], length: u32, fps: f64) -> VisemeTrack {
    let viseme = |slot: usize| match slot {
        6 => Viseme::MBP,
        9 => Viseme::Etc,
        10 => Viseme::E,
        1 => Viseme::Ai,
        7 => Viseme::O,
        11 => Viseme::U,
        4 => Viseme::FV,
        5 => Viseme::L,
        _ => Viseme::Rest,
    };
    let mut frames = vec![Viseme::Rest; length.max(1) as usize];
    let mut k = 0;
    for (f, slot) in frames.iter_mut().enumerate() {
        while k + 1 < keys.len() && keys[k + 1].0 as usize <= f {
            k += 1;
        }
        if let Some(&(at, s)) = keys.get(k)
            && at as usize <= f
        {
            *slot = viseme(s);
        }
    }
    VisemeTrack { frames, fps }
}

/// The Rhubarb keys over `from..to` (timeline frames), re-based to `from`, for
/// a recording that starts on `sound_start`: what Lip Sync writes on one line.
/// Opens on the shape showing at `from`.
pub fn rhubarb_slice(keys: &[(u32, usize)], sound_start: u32, from: u32, to: u32) -> Vec<(u32, usize)> {
    let (a, b) = (from.saturating_sub(sound_start), to.saturating_sub(sound_start));
    let mut out = Vec::new();
    let opening = keys.iter().take_while(|(f, _)| *f <= a).last().map(|(_, s)| *s).unwrap_or(0);
    out.push((0, opening));
    for &(f, s) in keys.iter().filter(|(f, _)| *f > a && *f < b) {
        out.push((f - a, s));
    }
    out
}

/// **Somebody on the stage who can talk**, for Lip Sync All Characters: a
/// character from the Cast, or a character symbol straight from Animate (a
/// symbol with `head`, `body` or arm layers inside, or one holding such a
/// symbol) on a layer of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct Talker {
    /// What the Who's who window calls it.
    pub name: String,
    /// Every name a script might use for it.
    pub names: Vec<String>,
    /// The Cast folder, for a Cast character.
    pub folder: Option<LayerId>,
    /// The layers it stands on: the folder's, or its own one.
    pub layers: Vec<LayerId>,
}

fn standard_part(name: &str) -> bool {
    matches!(normal(name).replace(' ', "").as_str(), "head" | "body" | "rightarm" | "leftarm")
}

/// Is `symbol` a character the talking commands can drive: it has the
/// standard part layers, or holds a symbol that has them (a container).
pub fn is_character_symbol(scene: &Scene, symbol: buzz_scene::SymbolId, depth: usize) -> bool {
    let Some(def) = scene.library().get(symbol) else { return false };
    if def.layers.iter().any(|l| standard_part(&l.name)) {
        return true;
    }
    depth < 2
        && def.layers.iter().any(|l| {
            l.all_objects().any(|o| o.instance().is_some_and(|i| i.symbol != symbol && is_character_symbol(scene, i.symbol, depth + 1)))
        })
}

/// The character instance standing on `talker`'s layers at `frame`, for a
/// talking command to be run on.
pub fn character_instance_at(scene: &Scene, talker: &Talker, frame: u32) -> Option<ObjectId> {
    talker.layers.iter().find_map(|l| {
        scene.layers().get(*l)?.objects_at(frame).iter().find_map(|o| {
            let i = o.instance()?;
            is_character_symbol(scene, i.symbol, 0).then_some(o.id)
        })
    })
}

/// **The one of `talkers` standing on the stage at `frame` for `who`**:
/// `who` itself when it is there, else another placing of the same
/// character there: "DeepakFront" picked for a range where only
/// "DeepakFront (2)" stands (user 2026-11-29: Shift+A over a talk range
/// "no movement was made"; it said "not on the stage" and ran nothing).
/// Which talker, and the character's instance.
pub fn talker_at<'a>(scene: &Scene, talkers: &'a [Talker], who: &str, frame: u32) -> Option<(&'a Talker, ObjectId)> {
    let named = talkers.iter().find(|t| t.name == who)?;
    if let Some(id) = character_instance_at(scene, named, frame) {
        return Some((named, id));
    }
    let base = |name: &str| -> String {
        let trimmed = match name.rsplit_once(" (") {
            Some((head, tail)) if tail.ends_with(')') && tail[..tail.len() - 1].chars().all(|c| c.is_ascii_digit()) => head,
            _ => name,
        };
        normal(trimmed)
    };
    let wanted = base(who);
    talkers
        .iter()
        .filter(|t| t.name != who && base(&t.name) == wanted)
        .find_map(|t| character_instance_at(scene, t, frame).map(|id| (t, id)))
}

/// **Everybody on the stage who can talk**: the Cast characters, then the
/// character symbols on other stage layers, in stack order.
pub fn talkers(scene: &Scene) -> Vec<Talker> {
    let mut out = Vec::new();
    let mut taken: HashSet<LayerId> = HashSet::new();
    for ch in stage_characters(scene) {
        let layers: Vec<LayerId> = scene.layers().iter().filter(|l| in_folder(scene, l.id, ch.folder)).map(|l| l.id).collect();
        taken.extend(layers.iter().copied());
        taken.insert(ch.folder);
        out.push(Talker { name: ch.name.clone(), names: ch.names(), folder: Some(ch.folder), layers });
    }
    for l in scene.layers().iter() {
        if taken.contains(&l.id) || l.kind == LayerKind::Folder || l.audio_guide {
            continue;
        }
        let found = l.all_objects().find_map(|o| {
            let i = o.instance()?;
            is_character_symbol(scene, i.symbol, 0).then(|| scene.library().get(i.symbol).map(|d| d.name.clone()).unwrap_or_default())
        });
        if let Some(symbol) = found {
            // By its symbol: a layer is often called whatever it first held
            // (a character on a layer named \u{201c}tree\u{201d}).
            let name = if symbol.is_empty() { l.name.clone() } else { symbol.clone() };
            let mut names = vec![l.name.clone(), symbol];
            names.retain(|n| !n.is_empty());
            out.push(Talker { name, names, folder: None, layers: vec![l.id] });
        }
    }
    // Two with the same name are told apart by where they stand.
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for t in &mut out {
        let n = seen.entry(normal(&t.name)).or_insert(0);
        *n += 1;
        if *n > 1 {
            t.name = format!("{} ({})", t.name, n);
        }
    }
    out
}

fn in_folder(scene: &Scene, layer: LayerId, folder: LayerId) -> bool {
    let layers = scene.layers();
    let mut at = layers.get(layer).and_then(|l| l.parent);
    for _ in 0..layers.len() + 1 {
        match at {
            Some(p) if p == folder => return true,
            Some(p) => at = layers.get(p).and_then(|l| l.parent),
            None => return false,
        }
    }
    false
}

/// Words a script puts round a name that are not the name: `Sharma ji`,
/// `Raju bhaiya`, `Mr. Verma` are Sharma, Raju and Verma.
const HONORIFICS: &[&str] = &[
    "ji", "jee", "babu", "bhai", "bhaiya", "bhaiyya", "sahab", "saheb", "sahib", "sir", "madam", "mr", "mrs", "ms", "miss", "uncle",
    "aunty", "auntie", "didi", "dada", "dadi", "chacha", "chachi", "mausi", "mama", "mami", "kaka", "kaki", "seth", "pandit",
    "master", "the", "vo", "os", "v", "o", "s",
];

/// The words of a name with the honorifics left out.
fn name_words(name: &str) -> Vec<String> {
    let all: Vec<String> = normal(name).split(' ').filter(|w| !w.is_empty()).map(str::to_string).collect();
    let kept: Vec<String> = all.iter().filter(|w| !HONORIFICS.contains(&w.as_str())).cloned().collect();
    if kept.is_empty() { all } else { kept }
}

fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut prev = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let here = row[j];
            row[j] = (row[j] + 1).min(row[j - 1] + 1).min(prev + usize::from(a[i - 1] != b[j - 1]));
            prev = here;
        }
    }
    row[b.len()]
}

/// How well a script's speaker name fits one of a character's names: 0 is
/// no fit. Case, punctuation and honorifics do not count, nor a slip of a
/// letter in a longer name.
fn name_fit(speaker: &str, name: &str) -> u32 {
    let (s, n) = (name_words(speaker), name_words(name));
    if s.is_empty() || n.is_empty() {
        return 0;
    }
    let (js, jn) = (s.join(" "), n.join(" "));
    if js == jn {
        return 100;
    }
    if s.join("") == n.join("") {
        return 90;
    }
    if s.iter().all(|w| n.contains(w)) || n.iter().all(|w| s.contains(w)) {
        return 70;
    }
    if s[0] == n[0] {
        return 60;
    }
    let (a, b) = (s.join(""), n.join(""));
    if a.len().min(b.len()) >= 4 && edit_distance(&a, &b) <= 1 + usize::from(a.len().min(b.len()) >= 8) {
        return 50;
    }
    0
}

/// The key a speaker's answer is remembered under.
pub fn speaker_key(speaker: &str) -> String {
    normal(speaker)
}

/// **Who says a script's line**: the answer remembered for that speaker
/// (`cast`, by [`speaker_key`]; an empty answer is nobody), else the one
/// character whose names fit it best. `Ok(None)` is nobody on screen;
/// `Err(())` is that it cannot tell (no fit, or a tie) and has to ask.
pub fn speaker_for(speaker: &str, talkers: &[Talker], cast: &std::collections::BTreeMap<String, String>) -> Result<Option<usize>, ()> {
    if let Some(answer) = cast.get(&speaker_key(speaker)) {
        if answer.is_empty() {
            return Ok(None);
        }
        if let Some(i) = talkers.iter().position(|t| t.name == *answer) {
            return Ok(Some(i));
        }
    }
    let fits: Vec<u32> = talkers.iter().map(|t| t.names.iter().chain(std::iter::once(&t.name)).map(|n| name_fit(speaker, n)).max().unwrap_or(0)).collect();
    let best = fits.iter().copied().max().unwrap_or(0);
    if best == 0 || fits.iter().filter(|f| **f == best).count() > 1 {
        return Err(());
    }
    Ok(fits.iter().position(|f| *f == best))
}


#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // -- moods ---------------------------------------------------------------------------------

    use buzz_scene::{Layer, Object, ShapeData, SymbolId, SymbolKind};
    use std::sync::Arc;

    /// A chart symbol whose frame `f` draws a bar `heights[f]` tall.
    fn chart(scene: &mut Scene, name: &str, heights: &[f64]) -> SymbolId {
        use buzz_geom::Shape as _;
        let id = scene.add_symbol(name, SymbolKind::Graphic, None);
        let layer = scene.library().get(id).unwrap().layers.iter().next().unwrap().id;
        let objects: Vec<_> = heights
            .iter()
            .map(|h| Arc::new(Object::shape(scene.next_object_id(), ShapeData::filled(buzz_geom::Rect::new(0.0, 0.0, 20.0, h.max(0.5)).to_path(1e-9), peniko::Color::WHITE))))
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

    const HELLO: [(u32, Viseme); 7] = [(0, Viseme::Rest), (10, Viseme::Ai), (14, Viseme::E), (18, Viseme::O), (24, Viseme::MBP), (26, Viseme::Ai), (32, Viseme::Rest)];

    /// Raju lifted onto a 60-frame stage: hips and a head whose `Mouth` chart
    /// has the ten shapes on frames 0-9 (in that order) and a scared mouth on
    /// frame 10 labelled `scared`, and whose `Eyelid` chart is open, half and
    /// shut; lip-synced to say something over frames 10-32. `(scene, folder)`.
    pub(crate) fn raju_talking() -> (Scene, LayerId) {
        use buzz_geom::Shape as _;
        let mut asset = Scene::default();
        let mouth = chart(&mut asset, "mouths", &[1.0, 8.0, 6.0, 10.0, 7.0, 5.0, 4.0, 2.0, 3.0, 6.0, 9.5]);
        asset.library_mut().update(mouth, |s| {
            s.tags.push("visemes:0,1,2,3,4,5,6,7,8,9".into());
            let first = s.layers.iter().next().unwrap().id;
            s.layers.update(first, |l| l.frames.keyframe_at_mut(10).unwrap().label = Some("scared".into()));
        });
        let lid = chart(&mut asset, "lids", &[0.5, 5.0, 8.0]);
        let head = asset.add_symbol("Raju head", SymbolKind::Graphic, None);
        let (mo, lo) = (Object::instance_of(asset.next_object_id(), mouth), Object::instance_of(asset.next_object_id(), lid));
        let (m_id, l_id) = (LayerId(asset.next_object_id().0), LayerId(asset.next_object_id().0));
        asset.library_mut().update(head, |s| {
            for (id, name, o) in [(m_id, "Mouth", mo), (l_id, "Eyelid", lo)] {
                let mut layer = Layer::new(id, name, LayerKind::Normal);
                layer.push_object_at(0, Arc::new(o));
                s.layers.push_front(layer);
            }
        });
        let mut staged = asset.clone();
        for id in staged.stage_layers().iter().map(|l| l.id).collect::<Vec<_>>() {
            staged.remove_layer(id);
        }
        let hips = staged.add_layer("Hips", LayerKind::Normal);
        staged.add_shape(hips, ShapeData::filled(buzz_geom::Rect::new(0.0, 100.0, 20.0, 140.0).to_path(1e-9), peniko::Color::WHITE));
        let head_layer = staged.add_layer("Head", LayerKind::Normal);
        staged.add_instance_at(head_layer, 0, head, Affine::translate((0.0, 40.0)));
        staged.set_follows(head_layer, Some(hips), 0);
        let layers = staged.stage_layers().clone();
        let pose = asset.add_symbol("Raju", SymbolKind::Graphic, None);
        *asset.library_mut().layers_mut(pose).unwrap() = layers;

        let mut scene = Scene::default();
        scene.set_frame_count(60);
        let lifted = buzz_act::pose::lift_character(&mut scene, &asset, pose, pose, "Cast/Series/Raju").expect("lifts");
        for l in &lifted.layers {
            scene.update_layer(*l, |layer| {
                while layer.frames.length() < 60 {
                    let n = layer.frames.length();
                    layer.frames.insert_frame(n);
                }
            });
        }
        let ch = stage_characters(&scene).into_iter().next().expect("on the stage");
        let view = rig_of(&scene, &ch, 0).expect("a rig");
        let face = buzz_act::face::face_of(&scene, &view).expect("a face");
        buzz_act::face::put_chart_keys(&mut scene, &face, face.mouth.expect("a mouth"), &HELLO.map(|(f, v)| (f, v.frame())));
        (scene, lifted.folder)
    }

    fn mouth(scene: &Scene, folder: LayerId) -> Vec<(u32, u32)> {
        let ch = stage_characters(scene).into_iter().find(|c| c.folder == folder).unwrap();
        let face = buzz_act::face::face_of(scene, &rig_of(scene, &ch, 0).unwrap()).unwrap();
        buzz_act::face::chart_track(scene, face.mouth.unwrap(), 0, 60)
    }

    fn lids(scene: &Scene, folder: LayerId) -> Vec<(u32, u32)> {
        let ch = stage_characters(scene).into_iter().find(|c| c.folder == folder).unwrap();
        let face = buzz_act::face::face_of(scene, &rig_of(scene, &ch, 0).unwrap()).unwrap();
        buzz_act::face::chart_track(scene, face.lid.unwrap().0, 0, 60)
    }

    /// **Moods** (user 2026-12-11): a stretch set to Sad gets a smaller, lazier
    /// mouth (the wide Ai narrowed to E), droopy lids and its own movement, and
    /// is remembered; set back to Normal, the lip sync it reshaped comes back
    /// exactly. Selecting a layer of the character finds its folder.
    #[test]
    fn a_mood_reshapes_the_lip_sync_and_the_eyes_and_normal_brings_them_back() {
        let (mut scene, folder) = raju_talking();
        let before = mouth(&scene, folder);
        assert_eq!(before, HELLO.map(|(f, v)| (f, v.frame())).to_vec());
        let part = scene.layers().iter().find(|l| l.parent == Some(folder)).expect("a part").id;
        assert_eq!(character_of(&scene, part), Some(folder), "a part's frames mean its character");

        let report = apply_mood(&mut scene, folder, 0, 60, Mood::Sad).expect("set");
        assert!(report.mouth_keys > 0 && report.blink_keys > 0 && report.moved, "{report:?}");
        let sad = mouth(&scene, folder);
        let at = |track: &[(u32, u32)], f: u32| track.iter().rev().find(|k| k.0 <= f).unwrap().1;
        assert_eq!(at(&sad, 11), Viseme::E.frame(), "the wide Ai narrowed: {sad:?}");
        assert_eq!(at(&sad, 25), Viseme::MBP.frame(), "the lips still close on the b");
        assert_eq!(lids(&scene, folder)[0].1, 1, "sad lids rest half shut");
        let spans = scene.layers().get(folder).unwrap().moods.clone();
        assert_eq!(spans.len(), 1);
        assert_eq!((spans[0].from, spans[0].to, spans[0].mood.as_str()), (0, 60, "Sad"));
        assert_eq!(spans[0].base_mouth, before, "the lip sync it reshaped is kept");

        // Made again (as Add Life does), nothing is reshaped twice.
        reapply_moods(&mut scene, folder, 0, 60, false);
        assert_eq!(mouth(&scene, folder), sad);

        apply_mood(&mut scene, folder, 0, 60, Mood::Normal).expect("cleared");
        assert_eq!(mouth(&scene, folder), before, "Normal brings the lip sync back");
        assert!(scene.layers().get(folder).unwrap().moods.is_empty());
        assert_eq!(lids(&scene, folder)[0].1, 0, "and the eyes open");
    }

    /// A mouth chart with a frame labelled for the mood (`scared`) shows it
    /// where the character is silent in that mood, and only there: the rest of
    /// the scene keeps its ordinary mouth.
    #[test]
    fn the_charts_own_drawing_for_a_mood_is_used_in_that_mood() {
        let (mut scene, folder) = raju_talking();
        let report = apply_mood(&mut scene, folder, 30, 60, Mood::Scared).expect("set");
        assert!(report.mood_drawings);
        let track = mouth(&scene, folder);
        let at = |f: u32| track.iter().rev().find(|k| k.0 <= f).unwrap().1;
        assert_eq!(at(40), 10, "the scared mouth while silent: {track:?}");
        assert_eq!(at(5), Viseme::Rest.frame(), "before the mood, the ordinary rest");
        assert_eq!(at(11), Viseme::Ai.frame(), "and the ordinary lip sync");
    }

    /// Traits set on a character are kept beside its Cast file, so every
    /// shot that casts it has them; setting them back to ordinary removes it.
    #[test]
    fn a_characters_traits_are_kept_beside_its_cast_file() {
        let dir = std::env::temp_dir().join(format!("buzz-traits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let asset = Asset { name: "Raju".into(), folder: "Cast/Series".into(), path: dir.join("Raju.buzz"), animated: false, rig_kind: None, tags: Vec::new() };
        assert_eq!(load_traits(&asset), None);
        let traits = buzz_scene::mood::CharacterTraits { blink_every: 2.0, droopy_lids: true, ..Default::default() };
        save_traits(&asset, &traits).unwrap();
        assert_eq!(traits_path(&asset), dir.join("Raju.traits.json"));
        assert_eq!(load_traits(&asset), Some(traits));
        save_traits(&asset, &buzz_scene::mood::CharacterTraits::default()).unwrap();
        assert!(!traits_path(&asset).exists(), "ordinary traits keep no file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **A character's traits** are where its moods start: a small-mouthed
    /// character's lip sync is narrowed with no mood at all, kept as Normal so
    /// it can be made again without narrowing twice.
    #[test]
    fn a_characters_traits_shape_its_lip_sync_without_a_mood() {
        let (mut scene, folder) = raju_talking();
        scene.update_layer(folder, |l| l.traits = Some(buzz_scene::mood::CharacterTraits { mouth_size: 0.7, ..Default::default() }));
        assert_eq!(reapply_moods(&mut scene, folder, 0, 60, true), 1);
        let small = mouth(&scene, folder);
        let at = |f: u32| small.iter().rev().find(|k| k.0 <= f).unwrap().1;
        assert_eq!(at(11), Viseme::E.frame(), "{small:?}");
        reapply_moods(&mut scene, folder, 0, 60, false);
        assert_eq!(mouth(&scene, folder), small, "not narrowed twice");
        // A Sad stretch inside narrows from the drawn lip sync, not the narrowed one.
        apply_mood(&mut scene, folder, 0, 60, Mood::Sad).expect("set");
        let sad = mouth(&scene, folder);
        assert_eq!(sad.iter().rev().find(|k| k.0 <= 11).unwrap().1, Viseme::Etc.frame(), "0.7 × 0.7: two steps from Ai: {sad:?}");
    }

    #[test]
    fn a_script_speaker_is_matched_to_a_character_by_name() {
        let ch = StageCharacter { folder: LayerId(1), name: "MISHRA JI".into(), source: "Cast/Khayal3Baje/MISHRA JI".into() };
        assert!(ch.is_speaker("Mishra ji"));
        assert!(ch.is_speaker("MISHRA-JI"));
        assert!(!ch.is_speaker("MISHRA"));
        assert!(!ch.is_speaker(""));
    }

    fn talker(name: &str, more: &[&str]) -> Talker {
        let mut names = vec![name.to_string()];
        names.extend(more.iter().map(|n| n.to_string()));
        Talker { name: name.into(), names, folder: None, layers: Vec::new() }
    }

    /// **A script rarely writes a character's name the way the Cast does.**
    /// Case, honorifics and a slipped letter do not stop a match; two that
    /// fit equally well, or none, are asked about; an answer given once wins.
    #[test]
    fn script_speakers_are_matched_loosely_and_asked_about_when_unsure() {
        let on_stage = vec![talker("Sharma", &["Character 2"]), talker("Raju", &[]), talker("Mishra Babu", &[])];
        let none = std::collections::BTreeMap::new();
        assert_eq!(speaker_for("SHARMA JI", &on_stage, &none), Ok(Some(0)));
        assert_eq!(speaker_for("Raju bhaiya", &on_stage, &none), Ok(Some(1)));
        assert_eq!(speaker_for("RAAJU", &on_stage, &none), Ok(Some(1)), "a slipped letter");
        assert_eq!(speaker_for("MISHRA", &on_stage, &none), Ok(Some(2)));
        assert_eq!(speaker_for("character 2", &on_stage, &none), Ok(Some(0)), "the Cast's own name");
        assert_eq!(speaker_for("DOODHWALA", &on_stage, &none), Err(()), "nobody fits: ask");
        let twins = vec![talker("Raju", &[]), talker("Raju Sr", &[])];
        assert_eq!(speaker_for("RAJU BHAI", &twins, &none), Ok(Some(0)), "the closer one");
        let twins = vec![talker("Raju Jr", &[]), talker("Raju Sr", &[])];
        assert_eq!(speaker_for("RAJU", &twins, &none), Err(()), "two fit the same: ask");

        let mut cast = std::collections::BTreeMap::new();
        cast.insert(speaker_key("DOODHWALA"), "Raju".to_string());
        cast.insert(speaker_key("NARRATOR"), String::new());
        assert_eq!(speaker_for("Doodhwala", &on_stage, &cast), Ok(Some(1)), "remembered");
        assert_eq!(speaker_for("Narrator", &on_stage, &cast), Ok(None), "remembered as nobody");
    }

    /// **Rhubarb's keys read back as mouths, and cut to one line.**
    #[test]
    fn rhubarb_keys_become_a_track_and_a_slice_per_line() {
        let keys = vec![(0, 0), (5, 6), (8, 1), (12, 0)];
        let track = track_from_rhubarb(&keys, 15, 24.0);
        assert_eq!(track.frames[4], Viseme::Rest);
        assert_eq!(track.frames[5], Viseme::MBP);
        assert_eq!(track.frames[9], Viseme::Ai);
        assert_eq!(track.frames[13], Viseme::Rest);
        // The recording starts on frame 100; a line over 106..111.
        assert_eq!(rhubarb_slice(&keys, 100, 106, 111), vec![(0, 6), (2, 1)]);
    }

    /// **A character symbol straight from Animate talks too**: a symbol with
    /// head and body layers, or one holding such a symbol, on a stage layer.
    #[test]
    fn character_symbols_on_the_stage_are_talkers() {
        let mut scene = Scene::default();
        let body = scene.add_symbol("ramesh body", buzz_scene::SymbolKind::Graphic, None);
        scene.library_mut().update(body, |s| {
            let first = s.layers.iter().next().unwrap().id;
            s.layers.update(first, |l| l.name = "head".into());
        });
        let wrapper = scene.add_symbol("Ramesh", buzz_scene::SymbolKind::Graphic, None);
        let inner = scene.next_object_id();
        scene.library_mut().update(wrapper, |s| {
            let first = s.layers.iter().next().unwrap().id;
            s.layers.update(first, |l| {
                l.frames.push_object(0, std::sync::Arc::new(buzz_scene::Object::instance_of(inner, body)));
            });
        });
        let tree = scene.add_symbol("tree", buzz_scene::SymbolKind::Graphic, None);
        let layer = scene.layers().iter().next().unwrap().id;
        let id = scene.next_object_id();
        scene.add_object_at(layer, 0, buzz_scene::Object::instance_of(id, wrapper));
        let other = scene.add_layer("Trees", LayerKind::Normal);
        let tid = scene.next_object_id();
        scene.add_object_at(other, 0, buzz_scene::Object::instance_of(tid, tree));

        let found = talkers(&scene);
        assert_eq!(found.len(), 1, "the character, not the tree: {found:?}");
        assert!(found[0].names.contains(&"Ramesh".to_string()));
        assert_eq!(character_instance_at(&scene, &found[0], 0), Some(id));
    }

    /// **A character placed twice is found where it stands** (user
    /// 2026-11-29: a talk range ticked for "DeepakFront" when only
    /// "DeepakFront (2)" stood there ran nothing). The name picked is used
    /// where it stands; elsewhere the other placing of it is.
    #[test]
    fn a_character_placed_twice_is_found_where_it_stands() {
        let mut scene = Scene::default();
        let deepak = scene.add_symbol("Deepak", buzz_scene::SymbolKind::Graphic, None);
        scene.library_mut().update(deepak, |s| {
            let first = s.layers.iter().next().unwrap().id;
            s.layers.update(first, |l| l.name = "head".into());
        });
        let early = scene.layers().iter().next().unwrap().id;
        let first_id = scene.add_instance_at(early, 0, deepak, buzz_geom::Affine::IDENTITY).unwrap();
        let late = scene.add_layer("Deepak later", LayerKind::Normal);
        scene.update_layer(late, |l| {
            l.frames.insert_frame(25);
            l.frames.insert_keyframe(20);
        });
        let later_id = scene.add_instance_at(late, 20, deepak, buzz_geom::Affine::IDENTITY).expect("placed at 20");
        assert!(scene.layers().get(late).unwrap().objects_at(0).is_empty() && scene.layers().get(early).unwrap().objects_at(20).is_empty(), "one placing at a time");

        let found = talkers(&scene);
        let mut names: Vec<&str> = found.iter().map(|t| t.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["Deepak", "Deepak (2)"]);
        // Whichever name each placing got, either name finds the one standing there.
        for who in ["Deepak", "Deepak (2)"] {
            assert_eq!(talker_at(&scene, &found, who, 0).map(|(_, id)| id), Some(first_id), "{who} at frame 0");
            assert_eq!(talker_at(&scene, &found, who, 20).map(|(_, id)| id), Some(later_id), "{who} at frame 20");
        }
        assert!(talker_at(&scene, &found, "Ramesh", 0).is_none(), "nobody of that name");
    }

    // -- KEEP_EDITS_AND_ACTING_PLAN A2: keep the user's own keys through a re-run ------------

    fn hips_of(scene: &Scene) -> LayerId {
        scene.layers().iter().find(|l| l.name == "Hips").unwrap().id
    }

    fn generated_starts(scene: &Scene, layer: LayerId) -> Vec<u32> {
        scene.layers().get(layer).unwrap().frames.keyframes().iter().map(|k| k.start).filter(|s| *s > 0).collect()
    }

    /// With nothing hand-edited in between, running the same mood again
    /// changes nothing: its output is the same as a single fresh run.
    #[test]
    fn a_re_run_with_no_user_keys_matches_the_first_run() {
        let (mut once, folder_a) = raju_talking();
        apply_mood(&mut once, folder_a, 0, 60, Mood::Sad).expect("set");

        let (mut twice, folder_b) = raju_talking();
        apply_mood(&mut twice, folder_b, 0, 60, Mood::Sad).expect("set");
        apply_mood(&mut twice, folder_b, 0, 60, Mood::Sad).expect("set again");

        // Compared by fingerprint, not by raw float: two runs of the same
        // deterministic maths can differ in the last bit or two, which the
        // stamp's own rounding (and a real re-run's merge) already treats as
        // "the same drawing". Frame 0 is included (R7, R5's P(0)): an
        // untouched frame 0 now trusts its own stamped `placed` rather than
        // a fresh `placement()`, so it no longer drifts between re-runs
        // either.
        let fp = |k: &buzz_scene::Keyframe| (k.start, k.fingerprint());
        let a: Vec<_> = once.layers().get(hips_of(&once)).unwrap().frames.keyframes().iter().map(fp).collect();
        let b: Vec<_> = twice.layers().get(hips_of(&twice)).unwrap().frames.keyframes().iter().map(fp).collect();
        assert_eq!(a, b);
    }

    /// **A chest-only pose edit survives a mood re-run bit for bit, and does
    /// not shift the keys after it** — the user's edit only turned the chest
    /// (its own placement unchanged), so later generated keys stand exactly
    /// where they would without it.
    #[test]
    fn a_chest_only_pose_edit_survives_and_does_not_shift_later_keys() {
        let (mut baseline, folder_b) = raju_talking();
        apply_mood(&mut baseline, folder_b, 0, 60, Mood::Sad).expect("set");
        let hips_b = hips_of(&baseline);
        let starts = generated_starts(&baseline, hips_b);
        assert!(starts.len() >= 3, "{starts:?}");
        let (edit_frame, later_frame) = (starts[0], *starts.last().unwrap());
        apply_mood(&mut baseline, folder_b, 0, 60, Mood::Sad).expect("set again");
        let later_baseline = baseline.layers().get(hips_b).unwrap().frames.keyframe_at(later_frame).unwrap().clone();

        let (mut scene, folder) = raju_talking();
        apply_mood(&mut scene, folder, 0, 60, Mood::Sad).expect("set");
        let hips = hips_of(&scene);
        let ch = stage_characters(&scene).into_iter().find(|c| c.folder == folder).unwrap();
        let view = rig_of(&scene, &ch, 0).unwrap();
        // Read "where the track says it is" from the key's own stamp, not a
        // fresh `placement_of`: a key's apparent world placement swings with
        // the character's own breathing (the shape sits away from its own
        // pivot), but the track itself holds at `placed0` until something
        // genuinely moves it, so that is what "no real move" must compare to.
        let old_key = scene.layers().get(hips).unwrap().frames.keyframe_at(edit_frame).unwrap().clone();
        let p_old = buzz_geom::Affine::new(old_key.stamp.expect("a stamp").placed.expect("a placement"));
        let p_new = p_old * buzz_geom::Affine::rotate(0.3); // turns the chest; the same translation exactly
        layer_rig::set_placement(&mut scene, view.body, edit_frame, p_new);
        let edited = scene.layers().get(hips).unwrap().frames.keyframe_at(edit_frame).unwrap().clone();
        assert!(!edited.is_untouched(), "the edit must actually change the key's fingerprint");

        apply_mood(&mut scene, folder, 0, 60, Mood::Sad).expect("set again");

        assert_eq!(*scene.layers().get(hips).unwrap().frames.keyframe_at(edit_frame).unwrap(), edited, "the chest-only edit survives bit for bit");
        assert_eq!(*scene.layers().get(hips).unwrap().frames.keyframe_at(later_frame).unwrap(), later_baseline, "a later key is not shifted by a pose-only edit");
    }

    /// **R7**: the same invariant as
    /// [`a_chest_only_pose_edit_survives_and_does_not_shift_later_keys`], but
    /// with the body's own pivot set 500px away from local-space origin —
    /// `placement_points`'s "move of the pivot" test (R4) must still read the
    /// 0.3 rad turn as a pose, not a move, when it is judged about the
    /// object's real pivot rather than (wrongly) about the origin.
    #[test]
    fn a_chest_turn_about_a_distant_pivot_does_not_shift_later_keys() {
        let pivot = buzz_geom::Point::new(500.0, 0.0);
        let (mut baseline, folder_b) = raju_talking();
        let hips_b = hips_of(&baseline);
        let body_b = baseline.layers().get(hips_b).unwrap().frames.keyframe_at(0).unwrap().objects[0].id;
        baseline.update_object(body_b, |o| o.pivot = Some(pivot));
        apply_mood(&mut baseline, folder_b, 0, 60, Mood::Sad).expect("set");
        let starts = generated_starts(&baseline, hips_b);
        assert!(starts.len() >= 3, "{starts:?}");
        let (edit_frame, later_frame) = (starts[0], *starts.last().unwrap());
        apply_mood(&mut baseline, folder_b, 0, 60, Mood::Sad).expect("set again");
        let later_baseline = baseline.layers().get(hips_b).unwrap().frames.keyframe_at(later_frame).unwrap().clone();

        let (mut scene, folder) = raju_talking();
        let hips = hips_of(&scene);
        let body = scene.layers().get(hips).unwrap().frames.keyframe_at(0).unwrap().objects[0].id;
        scene.update_object(body, |o| o.pivot = Some(pivot));
        apply_mood(&mut scene, folder, 0, 60, Mood::Sad).expect("set");
        let ch = stage_characters(&scene).into_iter().find(|c| c.folder == folder).unwrap();
        let view = rig_of(&scene, &ch, 0).unwrap();
        let old_key = scene.layers().get(hips).unwrap().frames.keyframe_at(edit_frame).unwrap().clone();
        let p_old = buzz_geom::Affine::new(old_key.stamp.expect("a stamp").placed.expect("a placement"));
        // Turns the chest about its own pivot, 500px from local origin, not
        // about wherever local origin itself lands in world space.
        let p_new = p_old * buzz_geom::Affine::translate(pivot.to_vec2()) * buzz_geom::Affine::rotate(0.3) * buzz_geom::Affine::translate(-pivot.to_vec2());
        layer_rig::set_placement(&mut scene, view.body, edit_frame, p_new);
        let edited = scene.layers().get(hips).unwrap().frames.keyframe_at(edit_frame).unwrap().clone();
        assert!(!edited.is_untouched(), "the edit must actually change the key's fingerprint");

        apply_mood(&mut scene, folder, 0, 60, Mood::Sad).expect("set again");

        assert_eq!(*scene.layers().get(hips).unwrap().frames.keyframe_at(edit_frame).unwrap(), edited, "the chest-only edit survives bit for bit");
        assert_eq!(
            *scene.layers().get(hips).unwrap().frames.keyframe_at(later_frame).unwrap(),
            later_baseline,
            "a later key is not shifted by a pose-only edit, even about a pivot 500px from the origin"
        );
    }

    /// **R7**: a drag made without `carry_across_generated` (the bare
    /// `layer_rig::set_placement`, not the editor's own move) leaves a
    /// later, untouched key exactly where it was: nothing propagates the
    /// move downstream without that call having run. See
    /// [`a_drag_through_the_editors_own_move_carries_into_later_generated_keys`]
    /// for the same drag made the other way, which does carry.
    #[test]
    fn a_drag_without_carrying_leaves_later_keys_where_they_were() {
        let (mut baseline, folder_b) = raju_talking();
        apply_mood(&mut baseline, folder_b, 0, 60, Mood::Sad).expect("set");
        let hips_b = hips_of(&baseline);
        let starts = generated_starts(&baseline, hips_b);
        assert!(starts.len() >= 3, "{starts:?}");
        let (drag_frame, later_frame) = (starts[starts.len() / 2], *starts.last().unwrap());
        assert!(later_frame > drag_frame);
        apply_mood(&mut baseline, folder_b, 0, 60, Mood::Sad).expect("set again");
        let later_baseline = baseline.layers().get(hips_b).unwrap().frames.keyframe_at(later_frame).unwrap().clone();

        let (mut scene, folder) = raju_talking();
        apply_mood(&mut scene, folder, 0, 60, Mood::Sad).expect("set");
        let hips = hips_of(&scene);
        let ch = stage_characters(&scene).into_iter().find(|c| c.folder == folder).unwrap();
        let view = rig_of(&scene, &ch, 0).unwrap();

        let drag_key = scene.layers().get(hips).unwrap().frames.keyframe_at(drag_frame).unwrap().clone();
        let p_old = buzz_geom::Affine::new(drag_key.stamp.expect("a stamp").placed.expect("a placement"));
        let p_new = buzz_geom::Affine::translate((150.0, 0.0)) * p_old;
        layer_rig::set_placement(&mut scene, view.body, drag_frame, p_new);

        apply_mood(&mut scene, folder, 0, 60, Mood::Sad).expect("set again");

        assert_eq!(
            *scene.layers().get(hips).unwrap().frames.keyframe_at(later_frame).unwrap(),
            later_baseline,
            "a drag made without carry_across_generated does not carry: later untouched keys stay where they were"
        );
    }

    /// **R7**: a drag made through the editor's own move (so
    /// `carry_across_generated` runs) keeps the dragged key exactly, and
    /// carries the drag into the generated keys that follow it, to within
    /// 0.5px.
    #[test]
    fn a_drag_through_the_editors_own_move_carries_into_later_generated_keys() {
        // The baseline: what `later_frame`'s *track* (its stamped `placed`,
        // not `placement_of` — which also carries the breathing's own small
        // local wobble, on top of the track, at every frame) is with no drag
        // at all. The drag's own expected effect on the track is exactly
        // `+150` on top of this.
        let (mut baseline, folder_b) = raju_talking();
        apply_mood(&mut baseline, folder_b, 0, 60, Mood::Sad).expect("set");
        let hips_b = hips_of(&baseline);
        let starts_b = generated_starts(&baseline, hips_b);
        let (drag_frame, later_frame) = (starts_b[starts_b.len() / 2], *starts_b.last().unwrap());
        apply_mood(&mut baseline, folder_b, 0, 60, Mood::Sad).expect("set again");
        let later_baseline_placed = buzz_geom::Affine::new(baseline.layers().get(hips_b).unwrap().frames.keyframe_at(later_frame).unwrap().stamp.expect("a stamp").placed.expect("a placement"));

        let (mut scene, folder) = raju_talking();
        apply_mood(&mut scene, folder, 0, 60, Mood::Sad).expect("set");
        let hips = hips_of(&scene);
        let ch = stage_characters(&scene).into_iter().find(|c| c.folder == folder).unwrap();
        let view = rig_of(&scene, &ch, 0).unwrap();
        let starts = generated_starts(&scene, hips);
        assert!(starts.len() >= 3, "{starts:?}");
        assert_eq!((drag_frame, later_frame), (starts[starts.len() / 2], *starts.last().unwrap()), "the same scene built twice picks the same frames");
        assert!(later_frame > drag_frame);

        let drag_key = scene.layers().get(hips).unwrap().frames.keyframe_at(drag_frame).unwrap().clone();
        let p_old = buzz_geom::Affine::new(drag_key.stamp.expect("a stamp").placed.expect("a placement"));
        let world_delta = buzz_geom::Affine::translate((150.0, 0.0));
        let p_new = world_delta * p_old;
        layer_rig::set_placement(&mut scene, view.body, drag_frame, p_new);
        // The editor's own move (`transform_selection`) carries the drag's
        // *world*-space delta into an object's own local space through
        // whatever it inherits, the same way it moves the object itself —
        // not a delta read back from the object's own (breath-wobbled)
        // transform before and after, which is a different thing (R4: the
        // track and the object's own written pose are not the same).
        let inherited = scene.layers().inherited_transform(hips, drag_frame);
        let delta = inherited.inverse() * world_delta * inherited;
        crate::editor::carry_across_generated(&mut scene, drag_frame, view.body, delta);
        let dragged = scene.layers().get(hips).unwrap().frames.keyframe_at(drag_frame).unwrap().clone();

        apply_mood(&mut scene, folder, 0, 60, Mood::Sad).expect("set");

        assert_eq!(*scene.layers().get(hips).unwrap().frames.keyframe_at(drag_frame).unwrap(), dragged, "the drag survives bit for bit");
        let later_placed = buzz_geom::Affine::new(scene.layers().get(hips).unwrap().frames.keyframe_at(later_frame).unwrap().stamp.expect("a stamp").placed.expect("a placement"));
        let expected_x = later_baseline_placed.as_coeffs()[4] + 150.0;
        assert!(
            (later_placed.as_coeffs()[4] - expected_x).abs() < 0.5,
            "the later frame's track carries the drag along: {:?} vs expected x={}",
            later_placed.as_coeffs(),
            expected_x
        );
    }

    /// **R3**: a mood applied 0..60 on layers reaching past 60 makes its own
    /// boundary key at 60 via `ensure_keyframe`; stamped (R3), it does not
    /// survive a later Lip Sync All Characters as if it were the user's own
    /// — no leftover key at 60.
    #[test]
    fn a_mood_boundary_key_does_not_survive_as_the_users_into_lip_sync_all() {
        let (mut scene, folder) = raju_talking();
        let hips = hips_of(&scene);
        scene.set_frame_count(80);
        for l in scene.layers().iter().map(|l| l.id).collect::<Vec<_>>() {
            scene.update_layer(l, |layer| {
                if layer.frames.length() < 80 {
                    layer.frames.insert_frame(79);
                }
            });
        }
        // Breath already stamped clear across 0..70 (plain: no mood of its
        // own), so the key governing frame 60 — where the *next* mood ends
        // — is itself untouched before `apply_mood`'s own `ensure_keyframe`
        // makes a boundary key there for the first time (R3's own case).
        apply_mood(&mut scene, folder, 0, 70, Mood::Normal).expect("breathe");
        apply_mood(&mut scene, folder, 0, 60, Mood::Sad).expect("set");
        let frozen = scene.layers().get(hips).unwrap().frames.keyframe_at(60).unwrap().clone();
        assert!(frozen.is_untouched(), "R3: the mood's own boundary key is stamped, not a leftover that could pass for the user's");

        let fps = scene.stage().frame_rate;
        let track = VisemeTrack { frames: vec![Viseme::Ai; 60], fps };
        lip_sync_all(&mut scene, &track, 0, &[SpokenLine { speaker: None, narrator: false, text: "hi".into(), start: 0.0, end: 1.0 }]);

        let after = scene.layers().get(hips).unwrap().frames.keyframe_at(60).unwrap().clone();
        assert_ne!(after, frozen, "no leftover key at 60: lip sync all's own fresh performance replaces it, not blocked by a key that only looked like the user's");
    }

    /// **R7 "carry re-stamping"**: `carry_across_generated` re-stamps a
    /// carried key's `wrote`, not only its `placed`, by the exact same
    /// delta — both halves of what R4 needs a later edit at that key to be
    /// judged correctly.
    #[test]
    fn carry_across_generated_re_stamps_wrote_alongside_placed() {
        use buzz_geom::Shape as _;
        let mut scene = Scene::default();
        let layer = scene.add_layer("Arm", LayerKind::Normal);
        let id = scene.add_shape(layer, ShapeData::filled(buzz_geom::Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9), peniko::Color::WHITE)).expect("a shape");
        scene.update_layer(layer, |l| {
            l.frames.insert_frame(19);
            l.frames.insert_keyframe(10);
        });
        let wrote = buzz_geom::Affine::rotate(0.1);
        let placed = buzz_geom::Affine::translate((5.0, 0.0));
        scene.update_layer(layer, |l| {
            if let Some(k) = l.frames.keyframe_at_mut(10) {
                k.generated = true;
                k.stamp = Some(buzz_scene::GeneratedStamp { hash: k.fingerprint(), placed: Some(placed.as_coeffs()), wrote: Some(wrote.as_coeffs()) });
            }
        });

        let delta = buzz_geom::Affine::translate((20.0, -3.0));
        crate::editor::carry_across_generated(&mut scene, 0, id, delta);

        let carried = scene.layers().get(layer).unwrap().frames.keyframe_at(10).unwrap().stamp.expect("still stamped, and still generated");
        assert_eq!(carried.placed.map(buzz_geom::Affine::new), Some(delta * placed), "placed carries by the same delta");
        assert_eq!(carried.wrote.map(buzz_geom::Affine::new), Some(delta * wrote), "wrote carries alongside it");
    }

    /// **A drag is exact**: with the body's own drawing moved 150 px at one key, as the editor moves it,
    /// a re-run draws every generated key after it just where the undragged scene does, 150 px over.
    #[test]
    fn a_true_drag_moves_every_later_drawing_by_exactly_the_drag() {
        let build = || {
            let (mut scene, folder) = raju_talking();
            apply_mood(&mut scene, folder, 0, 60, Mood::Sad).expect("set");
            (scene, folder)
        };
        let (mut still, still_folder) = build();
        let (mut scene, folder) = build();
        let hips = hips_of(&scene);
        let ch = stage_characters(&scene).into_iter().find(|c| c.folder == folder).unwrap();
        let body = rig_of(&scene, &ch, 0).unwrap().body;
        let starts = generated_starts(&scene, hips);
        let drag = starts[starts.len() / 2];
        let delta = buzz_geom::Affine::translate((150.0, 0.0));
        scene.update_object_at(drag, body, |o| o.transform = delta * o.transform);
        crate::editor::carry_across_generated(&mut scene, drag, body, delta);

        apply_mood(&mut scene, folder, 0, 60, Mood::Sad).expect("again");
        apply_mood(&mut still, still_folder, 0, 60, Mood::Sad).expect("again");

        let drawn = |s: &Scene, f: u32| s.layers().get(hips_of(s)).unwrap().frames.keyframe_at(f).unwrap().objects[0].transform.as_coeffs();
        let mut checked = 0;
        for &f in starts.iter().filter(|f| **f >= drag) {
            let (a, b) = (drawn(&scene, f), drawn(&still, f));
            for i in 0..6 {
                let want = if i == 4 { b[i] + 150.0 } else { b[i] };
                assert!((a[i] - want).abs() < 1e-3, "frame {f}: {a:?} against {b:?}");
            }
            checked += 1;
        }
        assert!(checked >= 2, "{starts:?}");
    }

    /// A long scene is redone promptly: the work grows with its length, not with its square.
    #[test]
    fn a_three_minute_scene_is_redone_promptly() {
        let (mut scene, _) = raju_talking();
        let fps = scene.stage().frame_rate;
        let n = (180.0 * fps) as usize;
        let track = VisemeTrack { frames: (0..n).map(|i| if i / 4 % 2 == 0 { Viseme::Ai } else { Viseme::MBP }).collect(), fps };
        let lines: Vec<SpokenLine> = (0..45)
            .map(|i| SpokenLine { speaker: Some("Raju".into()), narrator: false, text: "hello there".into(), start: f64::from(i) * 4.0, end: f64::from(i) * 4.0 + 3.0 })
            .collect();
        lip_sync_all(&mut scene, &track, 0, &lines);
        let started = std::time::Instant::now();
        lip_sync_all(&mut scene, &track, 0, &lines);
        assert!(started.elapsed().as_secs_f64() < 20.0, "took {:?}", started.elapsed());
        eprintln!("redone in {:?}", started.elapsed());
    }

    /// **A mood applied inside Lip Sync All keeps the user's own key**: the
    /// snapshot is taken once, before the talk is written and before the
    /// mood reshapes it again, so the second pass does not mistake the
    /// first's own fresh output for a hand edit, or the user's key for its own.
    #[test]
    fn a_mood_inside_lip_sync_all_keeps_the_users_key() {
        let (mut scene, folder) = raju_talking();
        apply_mood(&mut scene, folder, 0, 60, Mood::Sad).expect("a standing mood");
        let fps = scene.stage().frame_rate;
        let track = VisemeTrack { frames: vec![Viseme::Ai; 60], fps };
        let lines = vec![SpokenLine { speaker: Some("Raju".into()), narrator: false, text: "hello there".into(), start: 0.3, end: 1.2 }];
        lip_sync_all(&mut scene, &track, 0, &lines);

        let hips = hips_of(&scene);
        let ch = stage_characters(&scene).into_iter().find(|c| c.folder == folder).unwrap();
        let view = rig_of(&scene, &ch, 0).unwrap();
        let starts = generated_starts(&scene, hips);
        assert!(!starts.is_empty(), "the mood left generated keys on the body");
        let edit_frame = starts[0];
        let old_transform = scene.layers().get(hips).unwrap().frames.keyframe_at(edit_frame).unwrap().objects.iter().find(|o| o.id == view.body).unwrap().transform;
        let p_old = layer_rig::placement_of(&scene, &view, edit_frame, old_transform).expect("a placement");
        layer_rig::set_placement(&mut scene, view.body, edit_frame, buzz_geom::Affine::translate((40.0, 0.0)) * p_old);
        let edited = scene.layers().get(hips).unwrap().frames.keyframe_at(edit_frame).unwrap().clone();
        assert!(!edited.is_untouched());

        lip_sync_all(&mut scene, &track, 0, &lines);

        assert_eq!(*scene.layers().get(hips).unwrap().frames.keyframe_at(edit_frame).unwrap(), edited, "the user's key survives a second Lip Sync All, mood and all");
    }

    /// An edited mouth key survives Lip Sync All run again.
    #[test]
    fn an_edited_mouth_key_survives_lip_sync_all() {
        let (mut scene, folder) = raju_talking();
        let fps = scene.stage().frame_rate;
        let track = VisemeTrack { frames: vec![Viseme::Ai; 60], fps };
        let lines = vec![SpokenLine { speaker: Some("Raju".into()), narrator: false, text: "hello there".into(), start: 0.3, end: 1.2 }];
        lip_sync_all(&mut scene, &track, 0, &lines);

        let ch = stage_characters(&scene).into_iter().find(|c| c.folder == folder).unwrap();
        let view = rig_of(&scene, &ch, 0).unwrap();
        let face = buzz_act::face::face_of(&scene, &view).unwrap();
        let spot = face.mouth.unwrap();
        let edit_frame = {
            let stack = scene.library_mut().layers_mut(spot.symbol).unwrap();
            let starts: Vec<u32> = stack.get(spot.layer).unwrap().frames.keyframes().iter().map(|k| k.start).filter(|s| *s > 0).collect();
            assert!(!starts.is_empty());
            let frame = starts[0];
            stack.update(spot.layer, |l| {
                let k = l.frames.keyframes_mut().iter_mut().find(|k| k.start == frame).unwrap();
                if let Some(o) = Arc::make_mut(&mut k.objects).first_mut()
                    && let buzz_scene::ObjectKind::Instance(i) = &mut Arc::make_mut(o).kind
                {
                    i.first_frame = 999; // a mouth shape the lip sync would never pick
                }
            });
            frame
        };
        let edited = scene.library().get(spot.symbol).unwrap().layers.get(spot.layer).unwrap().frames.keyframe_at(edit_frame).unwrap().clone();
        assert!(!edited.is_untouched());

        lip_sync_all(&mut scene, &track, 0, &lines);

        let after = scene.library().get(spot.symbol).unwrap().layers.get(spot.layer).unwrap().frames.keyframe_at(edit_frame).unwrap();
        assert_eq!(*after, edited, "the hand-picked mouth shape survives a re-run");
    }

    // -- A3/A4 (KEEP_EDITS_AND_ACTING_PLAN) -----------------------------------------------------

    /// A second character ("Mina") lifted onto `scene` alongside whoever is
    /// already on it: her own `MinaHips`/`Head` rig, but no face (no Mouth
    /// or Eyelid chart) — just enough for a rig to be recognised and for
    /// `Talk`/`Idle` to move her hips. For A4's "redo for one character
    /// leaves the other untouched".
    pub(crate) fn mina_standing(scene: &mut Scene) -> LayerId {
        use buzz_geom::Shape as _;
        let mut asset = Scene::default();
        for id in asset.stage_layers().iter().map(|l| l.id).collect::<Vec<_>>() {
            asset.remove_layer(id);
        }
        let head = asset.add_symbol("Mina head", SymbolKind::Graphic, None);
        let hips = asset.add_layer("MinaHips", LayerKind::Normal);
        asset.add_shape(hips, ShapeData::filled(buzz_geom::Rect::new(0.0, 100.0, 20.0, 140.0).to_path(1e-9), peniko::Color::BLACK));
        let head_layer = asset.add_layer("Head", LayerKind::Normal);
        asset.add_instance_at(head_layer, 0, head, Affine::translate((0.0, 40.0)));
        asset.set_follows(head_layer, Some(hips), 0);
        let layers = asset.stage_layers().clone();
        let pose = asset.add_symbol("Mina", SymbolKind::Graphic, None);
        *asset.library_mut().layers_mut(pose).unwrap() = layers;
        let lifted = buzz_act::pose::lift_character(scene, &asset, pose, pose, "Cast/Series/Mina").expect("lifts");
        for l in &lifted.layers {
            scene.update_layer(*l, |layer| {
                while layer.frames.length() < 60 {
                    let n = layer.frames.length();
                    layer.frames.insert_frame(n);
                }
            });
        }
        lifted.folder
    }

    /// **A3**: a character with a body key after frame 0 and not one stamp
    /// is asked about once; Keep puts it back exactly, Replace writes over
    /// it as today — and the report says how many of the user's keys Keep
    /// put back.
    #[test]
    fn keep_or_replace_on_unmarked_keys() {
        let build = || {
            let (mut scene, folder) = raju_talking();
            let ch = stage_characters(&scene).into_iter().find(|c| c.folder == folder).unwrap();
            let view = rig_of(&scene, &ch, 0).unwrap();
            // A key with no stamp at all: looks exactly like a hand edit, or
            // an older version's own output — the two cannot be told apart.
            scene.update_layer(view.root, |l| {
                l.frames.insert_keyframe(20);
            });
            scene.update_object_at(20, view.body, |o| o.transform = buzz_geom::Affine::translate((77.0, 0.0)) * o.transform);
            (scene, view.root)
        };

        let (scene, root) = build();
        assert!(!scene.layers().get(root).unwrap().frames.keyframe_at(20).unwrap().is_untouched(), "no stamp: looks hand-edited");
        assert_eq!(unmarked_characters(&scene, &HashSet::new(), None), vec!["Raju".to_string()], "asked about once");
        let before = scene.layers().get(root).unwrap().frames.keyframe_at(20).unwrap().clone();

        let fps = scene.stage().frame_rate;
        let track = VisemeTrack { frames: vec![Viseme::Ai; 60], fps };
        let lines = vec![SpokenLine { speaker: Some("Raju".into()), narrator: false, text: "hello there".into(), start: 0.3, end: 1.2 }];

        let (mut kept, kept_root) = build();
        let report = lip_sync_all_except(&mut kept, &track, 0, &lines, &HashSet::new(), buzz_scene::Existing::Keep, None, None, None);
        assert_eq!(*kept.layers().get(kept_root).unwrap().frames.keyframe_at(20).unwrap(), before, "Keep it: the hand key survives exactly");
        assert!(report.user_keys_kept > 0, "the status line can say how many of the user's keys were kept");

        let (mut replaced, replaced_root) = build();
        lip_sync_all_except(&mut replaced, &track, 0, &lines, &HashSet::new(), buzz_scene::Existing::Replace, None, None, None);
        assert_ne!(*replaced.layers().get(replaced_root).unwrap().frames.keyframe_at(20).unwrap(), before, "Replace it: today's result, written over");
    }

    /// **A4**: Redo Lip Sync for Selection limited to one character leaves
    /// every other character's own keyframes exactly as they were — even
    /// when a plain re-run would have written something different for
    /// them (here, Mina's line moves to a different stretch of the sound;
    /// a redo scoped to Raju must not hear it).
    #[test]
    fn a_redo_scoped_to_one_character_leaves_the_other_untouched() {
        let (mut scene, raju_folder) = raju_talking();
        let mina_folder = mina_standing(&mut scene);
        let fps = scene.stage().frame_rate;
        let track = VisemeTrack { frames: vec![Viseme::Ai; 60], fps };
        let first_run = vec![
            SpokenLine { speaker: Some("Raju".into()), narrator: false, text: "hello there".into(), start: 0.3, end: 1.2 },
            SpokenLine { speaker: Some("Mina".into()), narrator: false, text: "hi there".into(), start: 1.5, end: 2.3 },
        ];
        lip_sync_all(&mut scene, &track, 0, &first_run);

        let mina_ch = stage_characters(&scene).into_iter().find(|c| c.folder == mina_folder).unwrap();
        let mina_root = rig_of(&scene, &mina_ch, 0).unwrap().root;
        let before = scene.layers().get(mina_root).unwrap().frames.keyframes().to_vec();
        assert!(before.iter().any(|k| k.start > 0), "Mina got her own talk from the first run");

        // A changed hearing: Mina's line now falls much later. Heard in
        // full, this moves her talk; scoped to Raju, it must not.
        let redo = vec![
            SpokenLine { speaker: Some("Raju".into()), narrator: false, text: "hello there".into(), start: 0.3, end: 1.2 },
            SpokenLine { speaker: Some("Mina".into()), narrator: false, text: "hi there".into(), start: 0.1, end: 0.3 },
        ];
        let full_rerun_moves_her = {
            let mut copy = scene.clone();
            lip_sync_all(&mut copy, &track, 0, &redo);
            copy.layers().get(mina_root).unwrap().frames.keyframes().to_vec() != before
        };
        assert!(full_rerun_moves_her, "the changed hearing would move Mina if it reached her");

        let only: HashSet<LayerId> = [raju_folder].into_iter().collect();
        lip_sync_all_except(&mut scene, &track, 0, &redo, &HashSet::new(), buzz_scene::Existing::Replace, Some(&only), None, None);

        let after = scene.layers().get(mina_root).unwrap().frames.keyframes().to_vec();
        assert_eq!(after, before, "Mina's own keys are untouched by a redo scoped to Raju");
    }

    /// **A4**: Redo Lip Sync for Selection limited to a frame range leaves
    /// every keyframe outside it — on the body and on the mouth chart —
    /// exactly as it was.
    #[test]
    fn a_redo_scoped_to_a_range_leaves_outside_untouched() {
        let (mut scene, folder) = raju_talking();
        let fps = scene.stage().frame_rate;
        let track = VisemeTrack { frames: (0..60).map(|i| if i % 8 < 4 { Viseme::Ai } else { Viseme::MBP }).collect(), fps };
        let first_run = vec![
            SpokenLine { speaker: Some("Raju".into()), narrator: false, text: "hello".into(), start: 0.2, end: 0.8 },
            SpokenLine { speaker: Some("Raju".into()), narrator: false, text: "there".into(), start: 1.6, end: 2.2 },
        ];
        lip_sync_all(&mut scene, &track, 0, &first_run);

        let ch = stage_characters(&scene).into_iter().find(|c| c.folder == folder).unwrap();
        let view = rig_of(&scene, &ch, 0).unwrap();
        let face = buzz_act::face::face_of(&scene, &view).unwrap();
        let mouth_spot = face.mouth.unwrap();

        let hi = 30u32;
        let before_body: Vec<_> = scene.layers().get(view.root).unwrap().frames.keyframes().iter().filter(|k| k.start > hi).cloned().collect();
        let before_drawn = drawn(&scene, folder, hi..60);
        let before_mouth: Vec<_> = scene.library().get(mouth_spot.symbol).unwrap().layers.get(mouth_spot.layer).unwrap().frames.keyframes().iter().filter(|k| k.start >= hi).cloned().collect();
        assert!(!before_body.is_empty() && !before_mouth.is_empty(), "there is something at or after frame 30 to prove untouched");
        // S2 (mouth/lid charts): a chart just holds its last key's value
        // forward, so the drawing itself — not only which frames hold a
        // keyframe of their own — is the real bar for "untouched"; sampled
        // here, before either run touches anything past `hi`.
        let drawn_mouth = |s: &Scene| -> Vec<Vec<buzz_scene::Object>> {
            (hi..58)
                .map(|f| s.library().get(mouth_spot.symbol).unwrap().layers.get(mouth_spot.layer).unwrap().frames.resolved_at(f).iter().cloned().collect())
                .collect()
        };
        let drawn_mouth_before = drawn_mouth(&scene);

        // A changed hearing: the second line now falls later. Heard in
        // full, this moves the tail; scoped to frames before 30, it must
        // not.
        let redo = vec![
            SpokenLine { speaker: Some("Raju".into()), narrator: false, text: "hello".into(), start: 0.2, end: 0.8 },
            SpokenLine { speaker: Some("Raju".into()), narrator: false, text: "there".into(), start: 2.0, end: 2.6 },
        ];
        let full_rerun_moves_the_tail = {
            let mut copy = scene.clone();
            lip_sync_all(&mut copy, &track, 0, &redo);
            let body: Vec<_> = copy.layers().get(view.root).unwrap().frames.keyframes().iter().filter(|k| k.start >= hi).cloned().collect();
            body != before_body
        };
        assert!(full_rerun_moves_the_tail, "the changed hearing would move the tail if it reached past frame 30");

        lip_sync_all_except(&mut scene, &track, 0, &redo, &HashSet::new(), buzz_scene::Existing::Replace, None, Some((0, hi)), None);

        let after_body: Vec<_> = scene.layers().get(view.root).unwrap().frames.keyframes().iter().filter(|k| k.start > hi).cloned().collect();
        let after_mouth: Vec<_> = scene.library().get(mouth_spot.symbol).unwrap().layers.get(mouth_spot.layer).unwrap().frames.keyframes().iter().filter(|k| k.start >= hi).cloned().collect();
        // Frame 30 itself gets a key holding what was drawn there (S2).
        assert_eq!(after_body, before_body, "no key after frame 30 changes on the body");
        assert!(apart(&before_drawn, &drawn(&scene, folder, hi..60)) < 1e-3, "nor does the body draw anything different");
        assert_eq!(after_mouth, before_mouth, "nor on the mouth chart's own keys");
        assert_eq!(drawn_mouth(&scene), drawn_mouth_before, "nor does the mouth chart draw anything different");
    }

    // -- acting (KEEP_EDITS_AND_ACTING_PLAN B2, B3) ----------------------------------------------

    fn says(who: &str, text: &str, start: f64, end: f64) -> SpokenLine {
        SpokenLine { speaker: Some(who.into()), narrator: false, text: text.into(), start, end }
    }

    /// A recording with a strong beat every half second.
    fn beats() -> Vec<f32> {
        (0..60).map(|f| if f % 12 == 6 { 0.9 } else { 0.25 }).collect()
    }

    fn babble(scene: &Scene) -> VisemeTrack {
        VisemeTrack { frames: (0..60).map(|i| if i % 8 < 4 { Viseme::Ai } else { Viseme::MBP }).collect(), fps: scene.stage().frame_rate }
    }

    fn sync(scene: &mut Scene, lines: &[SpokenLine], only: Option<&HashSet<LayerId>>, range: Option<(u32, u32)>, acting: bool) {
        let (track, levels) = (babble(scene), beats());
        lip_sync_all_except(scene, &track, 0, lines, &HashSet::new(), buzz_scene::Existing::Replace, only, range, acting.then_some(levels.as_slice()));
    }

    /// Where each part of a character is drawn on the stage, frame by frame.
    pub(crate) fn drawn(scene: &Scene, folder: LayerId, frames: std::ops::Range<u32>) -> Vec<Vec<[f64; 6]>> {
        let ch = stage_characters(scene).into_iter().find(|c| c.folder == folder).unwrap();
        let view = rig_of(scene, &ch, 0).unwrap();
        frames
            .map(|f| {
                view.parts
                    .iter()
                    .map(|&(_, layer, object)| {
                        let own = scene.layers().get(layer).unwrap().frames.resolved_at(f).iter().find(|o| o.id == object).expect("drawn").transform;
                        (scene.layers().inherited_transform(layer, f) * own).as_coeffs()
                    })
                    .collect()
            })
            .collect()
    }

    fn apart(a: &[Vec<[f64; 6]>], b: &[Vec<[f64; 6]>]) -> f64 {
        a.iter().flatten().flatten().zip(b.iter().flatten().flatten()).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max)
    }

    #[test]
    fn a_line_is_acted_and_the_acting_is_kept_and_repeats() {
        let (mut plain, folder) = raju_talking();
        let mut acted = plain.clone();
        let lines = [says("Raju", "Namaste, sab log kaise ho", 0.2, 2.2)];
        sync(&mut plain, &lines, None, None, false);
        sync(&mut acted, &lines, None, None, true);
        assert!(plain.layers().get(folder).unwrap().acting.is_none());
        let kept = SavedActing::of(&acted, folder).expect("kept on the character");
        assert!(kept.track.moves.iter().any(|m| m.action != Action::Talk), "a gesture: {:?}", kept.track.moves);
        assert!(!kept.track.accents.is_empty(), "beats");
        let (a, b) = (drawn(&plain, folder, 0..60), drawn(&acted, folder, 0..60));
        assert!(apart(&a, &b) > 0.02, "it shows: {}", apart(&a, &b));
        assert_eq!(mouth(&plain, folder), mouth(&acted, folder), "the mouth says the same");
        let once = drawn(&acted, folder, 0..60);
        sync(&mut acted, &lines, None, None, true);
        assert!(apart(&once, &drawn(&acted, folder, 0..60)) < 1e-9, "the same again on a second run");
    }

    #[test]
    fn acting_turned_off_is_plain_lip_sync_key_for_key() {
        let (mut never, folder) = raju_talking();
        let mut was_on = never.clone();
        let lines = [says("Raju", "Namaste, sab log kaise ho", 0.2, 2.2)];
        sync(&mut never, &lines, None, None, false);
        sync(&mut never, &lines, None, None, false);
        sync(&mut was_on, &lines, None, None, true);
        sync(&mut was_on, &lines, None, None, false);
        assert!(was_on.layers().get(folder).unwrap().acting.is_none());
        for (a, b) in was_on.layers().iter().zip(never.layers().iter()) {
            let brief = |l: &Layer| l.frames.keyframes().iter().map(|k| (k.start, k.generated, k.stamp, k.tween, k.objects.iter().map(|o| (o.transform.as_coeffs(), o.pivot)).collect::<Vec<_>>())).collect::<Vec<_>>();
            assert_eq!(brief(a), brief(b), "{}", a.name);
        }
        assert!(was_on.layers() == never.layers());
    }

    #[test]
    fn a_hand_edit_survives_a_run_with_acting() {
        let (mut scene, folder) = raju_talking();
        let lines = [says("Raju", "Namaste, sab log kaise ho", 0.2, 2.2)];
        sync(&mut scene, &lines, None, None, true);
        let ch = stage_characters(&scene).into_iter().find(|c| c.folder == folder).unwrap();
        let view = rig_of(&scene, &ch, 0).unwrap();
        let (_, layer, object) = view.parts[1];
        let at = scene.layers().get(layer).unwrap().frames.keyframes().iter().map(|k| k.start).find(|s| *s >= 20).expect("a key");
        scene.update_object_at(at, object, |o| o.transform = o.transform * Affine::rotate(0.7));
        let mine = scene.layers().get(layer).unwrap().frames.keyframe_at(at).unwrap().objects[0].transform;
        sync(&mut scene, &lines, None, None, true);
        assert_eq!(scene.layers().get(layer).unwrap().frames.keyframe_at(at).unwrap().objects[0].transform, mine);
    }

    #[test]
    fn a_mood_keeps_the_acting_and_normal_brings_it_back() {
        let (mut scene, folder) = raju_talking();
        let mut unacted = scene.clone();
        let lines = [says("Raju", "Namaste, sab log kaise ho", 0.2, 1.9)];
        sync(&mut scene, &lines, None, None, true);
        sync(&mut unacted, &lines, None, None, false);
        let before = drawn(&scene, folder, 0..60);
        apply_mood(&mut scene, folder, 0, 60, Mood::Sad).unwrap();
        apply_mood(&mut unacted, folder, 0, 60, Mood::Sad).unwrap();
        let sad = drawn(&scene, folder, 0..60);
        assert!(apart(&sad, &before) > 0.02, "the mood shows");
        assert!(apart(&sad, &drawn(&unacted, folder, 0..60)) > 0.02, "and so does the acting under it");
        apply_mood(&mut scene, folder, 0, 60, Mood::Normal).unwrap();
        assert!(apart(&drawn(&scene, folder, 0..60), &before) < 1e-6, "{}", apart(&drawn(&scene, folder, 0..60), &before));
    }

    #[test]
    fn a_listener_leans_to_the_side_the_speaker_is_on() {
        for (x, mirrored) in [(400.0, false), (-400.0, false), (400.0, true), (-400.0, true)] {
            let (mut acted, _) = raju_talking();
            let mina = mina_standing(&mut acted);
            let view = {
                let ch = stage_characters(&acted).into_iter().find(|c| c.folder == mina).unwrap();
                rig_of(&acted, &ch, 0).unwrap()
            };
            let flip = if mirrored { Affine::scale_non_uniform(-1.0, 1.0) } else { Affine::IDENTITY };
            acted.update_object_at(0, view.body, |o| o.transform = Affine::translate((x, 0.0)) * flip * o.transform);
            let mut plain = acted.clone();
            let lines = [says("Raju", "main kal bazaar gaya tha", 0.2, 2.2)];
            sync(&mut plain, &lines, None, None, false);
            sync(&mut acted, &lines, None, None, true);
            let head = view.parts[1].1;
            // Which way the top of the head goes on screen, against no reaction.
            let top = |s: &Scene| {
                let (_, layer, object) = view.parts[1];
                let own = s.layers().get(layer).unwrap().frames.resolved_at(24).iter().find(|o| o.id == object).unwrap().transform;
                let m = s.layers().inherited_transform(layer, 24) * own;
                (m * buzz_geom::Point::new(0.0, -100.0) - m * buzz_geom::Point::ZERO).x
            };
            assert!(acted.layers().get(head).is_some());
            let lean = top(&acted) - top(&plain);
            let to_raju = -x.signum();
            assert!(lean * to_raju > 1.0, "mina at {x}, mirrored {mirrored}: her head went {lean}");
        }
    }

    #[test]
    fn a_redo_for_one_character_leaves_the_listener_alone() {
        let (mut scene, raju) = raju_talking();
        let mina = mina_standing(&mut scene);
        sync(&mut scene, &[says("Raju", "main kal bazaar gaya tha", 0.2, 2.2)], None, None, true);
        let before = drawn(&scene, mina, 0..60);
        let kept = scene.layers().get(mina).unwrap().acting.clone();
        assert!(kept.is_some(), "she reacts");
        sync(&mut scene, &[says("Raju", "nahi, kabhi nahi", 0.8, 1.6)], Some(&HashSet::from([raju])), None, true);
        assert!(apart(&before, &drawn(&scene, mina, 0..60)) == 0.0);
        assert_eq!(scene.layers().get(mina).unwrap().acting, kept);
    }

    #[test]
    fn a_redo_of_a_range_leaves_what_is_drawn_after_it() {
        for acting in [false, true] {
            let (mut scene, folder) = raju_talking();
            sync(&mut scene, &[says("Raju", "Namaste, sab log kaise ho", 0.2, 2.2)], None, None, acting);
            for hi in [29, 30, 31] {
                let mut redone = scene.clone();
                let before = drawn(&redone, folder, hi..60);
                let start = drawn(&redone, folder, 0..hi);
                sync(&mut redone, &[says("Raju", "haan", 0.6, 1.0)], None, Some((0, hi)), acting);
                assert!(apart(&before, &drawn(&redone, folder, hi..60)) < 1e-3, "acting {acting}, to {hi}: {}", apart(&before, &drawn(&redone, folder, hi..60)));
                assert!(apart(&start, &drawn(&redone, folder, 0..hi)) > 1e-3, "and the range itself was made again");
            }
        }
    }

    #[test]
    fn acting_out_of_step_with_the_mouth_is_not_performed() {
        let (mut scene, folder) = raju_talking();
        sync(&mut scene, &[says("Raju", "Namaste, sab log kaise ho", 0.2, 1.0)], None, None, true);
        assert!(acting_for(&scene, folder, &[5..24], 0, 60).is_some());
        assert!(acting_for(&scene, folder, &[36..58], 0, 60).is_none(), "the line was moved since");
    }

    #[test]
    fn a_redone_range_of_acting_replaces_only_that_range() {
        let m = |from, to, action| acting::Move { from, to, action, amount: 0.9, tempo: 1.0 };
        let old = SavedActing {
            track: ActingTrack { moves: vec![m(0, 20, Action::Talk), m(20, 40, Action::Point), m(50, 70, Action::Wave)], leans: vec![acting::Lean { from: 30, to: 60, toward: 0, amount: 1.0, back: false }], ..Default::default() },
            sides: vec![-1.0],
        };
        let new = SavedActing { track: ActingTrack { moves: vec![m(0, 100, Action::Talk)], leans: vec![acting::Lean { from: 0, to: 100, toward: 0, amount: 1.0, back: false }], ..Default::default() }, sides: vec![1.0] };
        let out = new.over(Some(old), 10, 45);
        let got: Vec<_> = out.track.moves.iter().map(|m| (m.from, m.to, m.action)).collect();
        assert_eq!(got, [(0, 10, Action::Talk), (10, 45, Action::Talk), (50, 70, Action::Wave)]);
        let leans: Vec<_> = out.track.leans.iter().map(|l| (l.from, l.to, out.sides[l.toward])).collect();
        assert_eq!(leans, [(10, 45, 1.0), (45, 60, -1.0)]);
    }
}
