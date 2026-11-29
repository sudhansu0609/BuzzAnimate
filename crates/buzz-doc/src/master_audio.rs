//! **Master Audio mode: Enforce.**
//!
//! Makes the master clip the only sound in the document: every scene gets its
//! slice of the master on one stage layer, every other sound is removed, and
//! every character and head symbol gets a silent guide layer carrying the
//! master so its waveform shows while animating inside it. See
//! `docs/MASTER_AUDIO_AND_PROTECT_PLAN.md` Part M (step M2).

use std::collections::BTreeSet;
use std::sync::Arc;

use buzz_scene::{
    Layer, LayerId, LayerKind, LayerStack, LayerTimeline, Scene, SoundAsset, SoundId, SoundRef,
    SoundSync, Symbol, SymbolId,
};

use crate::{Document, SceneRole};

/// The undo label every scene's Enforce step is recorded under.
pub const MASTER_AUDIO_LABEL: &str = "Master Audio mode";

/// Name of the stage layer (non-shot scenes) and of the guide layer inside
/// character and head symbols.
pub const MASTER_AUDIO_LAYER: &str = "Master Audio";

/// A scene's own cut is accepted as a piece of the master only at or above
/// this normalised envelope correlation.
const MIN_CORRELATION: f64 = 0.8;

/// Envelope rate for alignment, in values per second.
const ENVELOPE_HZ: u32 = 100;

/// What Enforce did (or, from [`Document::master_audio_preview`], would do).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MasterAudioReport {
    /// Keyframe sounds cleared, on stage layers and inside symbols.
    pub sounds_removed: usize,
    /// Layers deleted because removing their sound left them empty, plus
    /// duplicate guide layers.
    pub layers_removed: usize,
    /// Scenes that changed.
    pub scenes_touched: usize,
    /// Character/head symbols whose Master Audio guide layer was added or
    /// brought up to date.
    pub symbols_given_guide: usize,
    /// Per-scene notes (alignment results, unused library sounds removed).
    pub notes: Vec<String>,
}

/// The master clip and where it lives.
struct MasterContext {
    asset: Arc<SoundAsset>,
    scene_index: usize,
    layer: LayerId,
    /// Frame rate of the master's own scene: what shot `audio_in`/`audio_out`
    /// are counted in.
    fps: f64,
}

/// Which stage layer carries the master in a scene, and how it is found.
enum Target {
    /// A shot: its Dialogue layer, made if missing.
    Shot {
        dialogue: Option<LayerId>,
        audio_in: u32,
        audio_out: u32,
    },
    /// The master's own scene: the master layer itself.
    Master(LayerId),
    /// Any other scene: a "Master Audio" layer, made if missing.
    Other,
}

/// The part of the master a scene plays, in seconds into the master.
struct Slice {
    start: f64,
    end: Option<f64>,
    /// Frames the stage layer spans, at least 1.
    frames: u32,
}

/// One scene's planned result.
struct PlannedScene {
    work: Scene,
    sounds_removed: usize,
    layers_removed: usize,
    symbols_given_guide: usize,
    notes: Vec<String>,
}

/// The master clip's envelope, decoded at most once per Enforce.
#[derive(Default)]
struct Aligner {
    master_envelope: Option<Option<Vec<f32>>>,
}

impl Aligner {
    fn master_envelope(&mut self, master: &SoundAsset) -> Option<&[f32]> {
        if self.master_envelope.is_none() {
            self.master_envelope = Some(decode_envelope(master));
        }
        self.master_envelope.as_ref().unwrap().as_deref()
    }
}

/// Is `asset` the master clip (the same bytes, shared or copied)?
fn is_master_clip(asset: &SoundAsset, master: &SoundAsset) -> bool {
    Arc::ptr_eq(&asset.data, &master.data)
        || (asset.data.len() == master.data.len()
            && asset.sample_rate == master.sample_rate
            && asset.channels == master.channels
            && asset.length == master.length
            && asset.data == master.data)
}

fn scene_fps(scene: &Scene) -> f64 {
    let fps = scene.stage().frame_rate;
    if fps.is_finite() && fps > 0.0 { fps } else { 24.0 }
}

/// Does this symbol get a Master Audio guide layer: a character (tag, or
/// filed under `Cast`) or a head (tag, or "head" in its name)?
///
/// **Every part of a character a dialogue is animated in**, found by what is
/// in it too, since imported characters are named anything: a head (a
/// `mouth` layer, or "head" / "face" in its name — `rajuFaceFront`) and a body
/// (two or more limb layers: arm, wrist, palm, thigh, shin…).
fn wants_guide(symbol: &Symbol) -> bool {
    let name = symbol.name.to_lowercase();
    let layer_names: Vec<String> = symbol.layers.iter().filter(|l| !l.audio_guide).map(|l| l.name.to_lowercase()).collect();
    let limbs = ["arm", "wrist", "palm", "plam", "hand", "thigh", "shin", "leg", "feet", "foot"];
    let face_parts = ["mouth", "eye", "brow", "lip"];
    // **The character's working levels only**: the body (its limbs are
    // layers here) and the head (its eyes and mouth are layers here). A
    // part drawn as a symbol of its own — a head's base, a single eye, a
    // sleeve — has one or two layers and gets none, however it is named.
    let is_body = layer_names.iter().filter(|n| limbs.iter().any(|w| n.contains(w))).count() >= 2;
    let is_head = layer_names.iter().filter(|n| face_parts.iter().any(|w| n.contains(w))).count() >= 2
        || ((name.contains("head") || name.contains("face")) && layer_names.len() >= 3);
    symbol
        .tags
        .iter()
        .any(|t| t.eq_ignore_ascii_case("character") || t.eq_ignore_ascii_case("head"))
        || symbol
            .folder
            .as_deref()
            .is_some_and(|f| f == "Cast" || f.starts_with("Cast/"))
        || is_body
        || is_head
}

/// **Does `symbol` get a Master Audio guide?** A character or a head
/// ([`wants_guide`]) — or any pose of one, wherever in the Library it is
/// filed. The rule Enforce and Re-apply use, for anything that wants to know
/// before running them.
pub fn wants_master_guide(scene: &Scene, symbol: SymbolId) -> bool {
    let library = scene.library();
    let set = library.symbol_set(symbol);
    let members = if set.is_empty() { vec![symbol] } else { set };
    members.iter().any(|m| library.get(*m).is_some_and(|s| wants_guide(s)))
}

/// ~100 Hz RMS envelope of a clip's mono mix, or `None` if it can't be decoded.
fn decode_envelope(asset: &SoundAsset) -> Option<Vec<f32>> {
    let clip = buzz_audio::Clip::decode(&asset.data, &asset.name).ok()?;
    let mono = clip.mono();
    let window = (clip.sample_rate / ENVELOPE_HZ).max(1) as usize;
    Some(
        mono.chunks(window)
            .map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt())
            .collect(),
    )
}

/// Where `cut` sits inside `master`, by normalised cross-correlation of their
/// envelopes: the best lag (in envelope steps) and its correlation.
fn best_offset(master: &[f32], cut: &[f32]) -> Option<(usize, f64)> {
    let m = cut.len();
    if m < 10 || master.len() < m {
        return None;
    }
    let mean_c = cut.iter().map(|&x| x as f64).sum::<f64>() / m as f64;
    let centred: Vec<f64> = cut.iter().map(|&x| x as f64 - mean_c).collect();
    let norm_c = centred.iter().map(|x| x * x).sum::<f64>().sqrt();
    if norm_c < 1e-9 {
        return None;
    }
    let mut prefix = vec![0.0f64; master.len() + 1];
    let mut prefix_sq = vec![0.0f64; master.len() + 1];
    for (i, &x) in master.iter().enumerate() {
        let x = x as f64;
        prefix[i + 1] = prefix[i] + x;
        prefix_sq[i + 1] = prefix_sq[i] + x * x;
    }
    let mut best: Option<(usize, f64)> = None;
    for lag in 0..=master.len() - m {
        let sum = prefix[lag + m] - prefix[lag];
        let sq = prefix_sq[lag + m] - prefix_sq[lag];
        let var = sq - sum * sum / m as f64;
        if var <= 1e-12 {
            continue;
        }
        // `centred` sums to zero, so its dot with the window equals its dot
        // with the window minus the window's mean.
        let dot: f64 = centred
            .iter()
            .zip(&master[lag..lag + m])
            .map(|(c, &x)| c * x as f64)
            .sum();
        let r = dot / (norm_c * var.sqrt());
        if best.is_none_or(|(_, b)| r > b) {
            best = Some((lag, r));
        }
    }
    best
}

fn format_time(seconds: f64) -> String {
    let s = seconds.max(0.0);
    let minutes = (s / 60.0).floor() as u64;
    format!("{minutes}:{:04.1}", s - minutes as f64 * 60.0)
}

/// Set a layer's span to exactly `frames` (at least 1).
fn set_length(layer: &mut Layer, frames: u32) {
    let frames = frames.max(1);
    if layer.frames.length() < frames {
        layer.frames.insert_frame(frames - 1);
    }
    while layer.frames.length() > frames {
        if !layer.frames.remove_frame(frames) {
            break;
        }
    }
}

/// Clear every keyframe sound in `stack` that `keep` refuses, returning how
/// many were cleared and which layers lost one.
fn clear_sounds(
    stack: &mut LayerStack,
    mut keep: impl FnMut(&Layer, u32, &SoundRef) -> bool,
) -> (usize, Vec<LayerId>) {
    let mut removed = 0;
    let mut touched = Vec::new();
    let plan: Vec<(LayerId, Vec<u32>)> = stack
        .iter()
        .map(|layer| {
            let starts = layer
                .frames
                .keyframes()
                .iter()
                .filter(|k| k.sound.as_ref().is_some_and(|s| !keep(layer, k.start, s)))
                .map(|k| k.start)
                .collect::<Vec<_>>();
            (layer.id, starts)
        })
        .filter(|(_, starts)| !starts.is_empty())
        .collect();
    for (id, starts) in plan {
        removed += starts.len();
        touched.push(id);
        stack.update(id, |l| {
            for keyframe in l.frames.keyframes_mut() {
                if starts.contains(&keyframe.start) {
                    keyframe.sound = None;
                }
            }
        });
    }
    (removed, touched)
}

/// Do two scenes differ in anything Enforce touches?
fn scenes_differ(a: &Scene, b: &Scene) -> bool {
    fn arcs_differ<'a, T: PartialEq + 'a>(
        a: impl Iterator<Item = &'a Arc<T>>,
        b: impl Iterator<Item = &'a Arc<T>>,
    ) -> bool {
        let a: Vec<&Arc<T>> = a.collect();
        let b: Vec<&Arc<T>> = b.collect();
        a.len() != b.len()
            || a
                .iter()
                .zip(&b)
                .any(|(x, y)| !Arc::ptr_eq(x, y) && ***x != ***y)
    }
    arcs_differ(a.stage_layers().iter(), b.stage_layers().iter())
        || arcs_differ(a.library().iter(), b.library().iter())
        || arcs_differ(a.sounds().iter(), b.sounds().iter())
}

impl Document {
    /// The master clip, read straight from the master scene's stage.
    fn master_context(&self) -> Option<MasterContext> {
        let (scene_key, layer) = self.master_audio?;
        let scene_index = self.index_of_key(scene_key)?;
        let scene = &self.scenes[scene_index].scene;
        let reference = scene
            .stage_layers()
            .get(layer)?
            .frames
            .keyframe_at(0)?
            .sound?;
        let asset = scene.sounds().get(reference.sound)?.clone();
        Some(MasterContext {
            asset,
            scene_index,
            layer,
            fps: scene_fps(scene),
        })
    }

    fn master_target(&self, index: usize, ctx: &MasterContext) -> Target {
        // The master's own scene keeps the master whole, even if it is a shot:
        // trimming it would cut the very clip every other scene is sliced from.
        if index == ctx.scene_index {
            return Target::Master(ctx.layer);
        }
        if let SceneRole::Shot(info) = &self.scenes[index].role {
            return Target::Shot {
                dialogue: info.dialogue_layer,
                audio_in: info.audio_in,
                audio_out: info.audio_out,
            };
        }
        Target::Other
    }

    /// **What Master Audio mode would do**, without changing anything — the
    /// counts for the confirm dialog.
    pub fn master_audio_preview(&self) -> MasterAudioReport {
        let mut report = MasterAudioReport::default();
        let Some(ctx) = self.master_context() else {
            report
                .notes
                .push("No master audio is set (Sequence ▸ Set Master Audio…)".to_string());
            return report;
        };
        let mut aligner = Aligner::default();
        for index in 0..self.scenes.len() {
            let target = self.master_target(index, &ctx);
            let source = &self.scenes[index].scene;
            let planned = plan_scene(index, source, &ctx, target, &mut aligner, false);
            if scenes_differ(&planned.work, source) {
                report.scenes_touched += 1;
            }
            report.sounds_removed += planned.sounds_removed;
            report.layers_removed += planned.layers_removed;
            report.symbols_given_guide += planned.symbols_given_guide;
            report.notes.extend(planned.notes);
        }
        report
    }

    /// **The master's guide layers only**, in the active scene: every character
    /// and head symbol (every pose of a character) without one gets the silent
    /// guide carrying its slice of the master. Nothing is removed and the
    /// stage's sound is left alone — what casting a character does when a
    /// master audio is set but Master Audio mode is off. One undo step.
    pub fn add_master_audio_guides(&mut self) -> Result<MasterAudioReport, String> {
        let ctx = self
            .master_context()
            .ok_or_else(|| "No master audio is set (Sequence ▸ Set Master Audio…)".to_string())?;
        let index = self.active_scene();
        let target = self.master_target(index, &ctx);
        let mut aligner = Aligner::default();
        let planned = plan_scene(index, &self.scenes[index].scene, &ctx, target, &mut aligner, true);
        let mut report = MasterAudioReport { symbols_given_guide: planned.symbols_given_guide, notes: planned.notes, ..Default::default() };
        if scenes_differ(&planned.work, &self.scenes[index].scene) {
            report.scenes_touched = 1;
            let work = planned.work;
            self.edit_scene_at(index, MASTER_AUDIO_LABEL, move |scene| *scene = work);
        }
        Ok(report)
    }

    /// **Enforce Master Audio mode**: give every scene its slice of the master
    /// on one stage layer, remove every other sound (and the layers and
    /// library entries left with nothing), and give every character and head
    /// symbol a silent Master Audio guide layer. One undo step per scene,
    /// labelled [`MASTER_AUDIO_LABEL`]. Running it again changes nothing.
    pub fn enforce_master_audio(&mut self) -> Result<MasterAudioReport, String> {
        let ctx = self
            .master_context()
            .ok_or_else(|| "No master audio is set (Sequence ▸ Set Master Audio…)".to_string())?;
        let mut report = MasterAudioReport::default();
        let mut aligner = Aligner::default();
        for index in 0..self.scenes.len() {
            // A shot's Dialogue layer is brought in line by `retrim_shot`
            // first; its result is folded into this scene's one undo step.
            let mut retrimmed = None;
            if index != ctx.scene_index && matches!(self.scenes[index].role, SceneRole::Shot(_)) {
                let key = self.scenes[index].key;
                let before = self.scenes[index].scene.clone();
                self.retrim_shot(key);
                retrimmed = Some(std::mem::replace(&mut self.scenes[index].scene, before));
            }
            let target = self.master_target(index, &ctx);
            let planned = {
                let source = retrimmed.as_ref().unwrap_or(&self.scenes[index].scene);
                plan_scene(index, source, &ctx, target, &mut aligner, false)
            };
            report.sounds_removed += planned.sounds_removed;
            report.layers_removed += planned.layers_removed;
            report.symbols_given_guide += planned.symbols_given_guide;
            report.notes.extend(planned.notes);
            if scenes_differ(&planned.work, &self.scenes[index].scene) {
                report.scenes_touched += 1;
                let work = planned.work;
                self.edit_scene_at(index, MASTER_AUDIO_LABEL, move |scene| *scene = work);
            }
        }
        Ok(report)
    }
}

/// Work out one scene's slice of the master.
fn find_slice(
    index: usize,
    scene: &Scene,
    ctx: &MasterContext,
    target: &Target,
    aligner: &mut Aligner,
    notes: &mut Vec<String>,
) -> Slice {
    let fps = scene_fps(scene);
    let master = &ctx.asset;
    let master_seconds = master.duration_seconds();
    match target {
        Target::Shot {
            audio_in,
            audio_out,
            ..
        } => Slice {
            start: *audio_in as f64 / ctx.fps,
            end: Some(*audio_out as f64 / ctx.fps),
            frames: audio_out.saturating_sub(*audio_in).max(1),
        },
        Target::Master(_) => Slice {
            start: 0.0,
            end: None,
            frames: master.duration_frames(fps).max(1),
        },
        Target::Other => {
            let stage = scene.stage_layers();
            let sound_on = |layer: &Layer| {
                layer
                    .frames
                    .keyframes()
                    .iter()
                    .filter_map(|k| k.sound.map(|s| (k.start, s)))
                    .collect::<Vec<_>>()
            };
            // Already carrying the master (a previous Enforce, or placed by
            // hand): its trim is the slice. The "Master Audio" layer first.
            let mut layers: Vec<&Arc<Layer>> = stage.iter().filter(|l| !l.audio_guide).collect();
            layers.sort_by_key(|l| l.name != MASTER_AUDIO_LAYER);
            for layer in &layers {
                for (start, sound) in sound_on(layer) {
                    let Some(asset) = scene.sounds().get(sound.sound) else {
                        continue;
                    };
                    if sound.sync == SoundSync::Stop || !is_master_clip(asset, master) {
                        continue;
                    }
                    // The stored trims are reused as they are, so a second
                    // Enforce writes back exactly what the first one did.
                    let begin = (sound.trim_start as f64 - start as f64 / fps).max(0.0);
                    let end = sound.trim_end.map_or(master_seconds, |e| e as f64);
                    let frames = ((end - begin) * fps).round().max(1.0) as u32;
                    return Slice {
                        start: begin,
                        end: Some(end),
                        frames,
                    };
                }
            }
            // A cut of the master: find where it sits by envelope correlation.
            let mut best: Option<(f64, Slice)> = None;
            for layer in &layers {
                for (start, sound) in sound_on(layer) {
                    if sound.sync == SoundSync::Stop {
                        continue;
                    }
                    let Some(asset) = scene.sounds().get(sound.sound) else {
                        continue;
                    };
                    let Some(cut) = decode_envelope(asset) else {
                        continue;
                    };
                    let Some(master_env) = aligner.master_envelope(master) else {
                        continue;
                    };
                    let Some((lag, r)) = best_offset(master_env, &cut) else {
                        continue;
                    };
                    if r < MIN_CORRELATION || best.as_ref().is_some_and(|(b, _)| *b >= r) {
                        continue;
                    }
                    let lag_s = lag as f64 / ENVELOPE_HZ as f64;
                    let cut_end = sound
                        .trim_end
                        .map_or(asset.duration_seconds(), |e| e as f64);
                    let begin = (lag_s + sound.trim_start as f64 - start as f64 / fps).max(0.0);
                    let end = (lag_s + cut_end).min(master_seconds.max(begin));
                    let frames = ((end - begin) * fps).round().max(1.0) as u32;
                    best = Some((
                        r,
                        Slice {
                            start: begin,
                            end: Some(begin + frames as f64 / fps),
                            frames,
                        },
                    ));
                }
            }
            if let Some((r, slice)) = best {
                notes.push(format!(
                    "Scene {}: aligned to the master at {} (match {:.2})",
                    index + 1,
                    format_time(slice.start),
                    r
                ));
                return slice;
            }
            notes.push(format!(
                "Scene {}: no audio to align — master placed from 0:00",
                index + 1
            ));
            let frames = stage.frame_count().max(1);
            Slice {
                start: 0.0,
                end: Some(frames as f64 / fps),
                frames,
            }
        }
    }
}

/// Plan one scene's Enforce on a copy of it. Nothing in `source` changes.
fn plan_scene(
    index: usize,
    source: &Scene,
    ctx: &MasterContext,
    target: Target,
    aligner: &mut Aligner,
    guides_only: bool,
) -> PlannedScene {
    let master = ctx.asset.clone();
    let mut notes = Vec::new();
    let slice = find_slice(index, source, ctx, &target, aligner, &mut notes);
    let fps = scene_fps(source);
    let mut work = source.clone();

    // The stage layer that will carry the master, if it exists already.
    let existing_target = match &target {
        Target::Shot { dialogue, .. } => dialogue.filter(|id| work.stage_layers().get(*id).is_some()),
        Target::Master(id) => Some(*id).filter(|id| work.stage_layers().get(*id).is_some()),
        Target::Other => work
            .stage_layers()
            .iter()
            .find(|l| l.name == MASTER_AUDIO_LAYER && !l.audio_guide && l.kind != LayerKind::Folder)
            .map(|l| l.id),
    };

    // -- 2. Remove every other sound. ---------------------------------------
    let master_ids: BTreeSet<SoundId> = work
        .sounds()
        .iter()
        .filter(|a| is_master_clip(a, &master))
        .map(|a| a.id)
        .collect();

    let mut sounds_removed = 0;
    let mut layers_removed = 0;
    let symbol_ids: Vec<SymbolId> = work.library().iter().map(|s| s.id).collect();

    // Guides only (a character cast while Master Audio mode is off): nothing
    // is removed and the stage's own sound is left as it is.
    if !guides_only {
    // Stage: only the target's frame-0 master survives (rewritten below).
    let mut stage = work.stage_layers().clone();
    let (removed, touched) = clear_sounds(&mut stage, |layer, start, sound| {
        Some(layer.id) == existing_target && start == 0 && master_ids.contains(&sound.sound)
    });
    sounds_removed += removed;
    let mut empties = Vec::new();
    for id in touched {
        if Some(id) == existing_target {
            continue;
        }
        if let Some(layer) = stage.get(id)
            && layer.kind != LayerKind::Folder
            && layer.is_empty_layer()
            && !stage.is_depended_on(id)
        {
            empties.push(id);
        }
    }
    // Write the cleared sounds back through the scene so it records a change.
    for layer in stage.iter() {
        let current = work.stage_layers().get(layer.id).cloned();
        if current.as_ref().is_some_and(|c| !Arc::ptr_eq(c, layer)) {
            let replacement = (**layer).clone();
            work.update_stage_layer(layer.id, |l| *l = replacement);
        }
    }
    for id in empties {
        if work.remove_stage_layer(id).is_some() {
            layers_removed += 1;
        }
    }

    // Symbols: only master clips on guide layers survive.
    for id in &symbol_ids {
        let Some(symbol) = work.library().get(*id) else {
            continue;
        };
        let mut stack = symbol.layers.clone();
        let (removed, touched) = clear_sounds(&mut stack, |layer, _, sound| {
            layer.audio_guide && master_ids.contains(&sound.sound)
        });
        if removed == 0 {
            continue;
        }
        sounds_removed += removed;
        for layer_id in touched {
            if stack.len() <= 1 {
                break;
            }
            if let Some(layer) = stack.get(layer_id)
                && layer.kind != LayerKind::Folder
                && layer.is_empty_layer()
                && !stack.is_depended_on(layer_id)
            {
                stack.remove(layer_id);
                layers_removed += 1;
            }
        }
        work.library_mut().update(*id, |s| s.layers = stack);
    }
    }

    // -- 3. One stage layer carrying the master. ---------------------------
    let target_id = match existing_target {
        Some(id) => Some(id),
        None if guides_only => None,
        None => {
            let name = match target {
                Target::Shot { .. } => "Dialogue",
                _ => MASTER_AUDIO_LAYER,
            };
            Some(work.add_stage_layer(name, LayerKind::Normal))
        }
    };
    let current = target_id
        .and_then(|id| work.stage_layers().get(id))
        .and_then(|l| l.frames.keyframe_at(0).and_then(|k| k.sound));
    let sound_id = match current.filter(|s| master_ids.contains(&s.sound)) {
        Some(s) => s.sound,
        None => match master_ids.iter().next() {
            Some(id) => *id,
            None => work.add_sound(
                &master.name,
                master.data.clone(),
                &master.format,
                master.sample_rate,
                master.channels,
                master.length,
            ),
        },
    };
    let volume = current
        .filter(|s| s.sound == sound_id)
        .map_or(1.0, |s| s.volume);
    let reference = SoundRef {
        sound: sound_id,
        sync: SoundSync::Stream,
        volume,
        loops: 1,
        trim_start: slice.start as f32,
        trim_end: slice.end.map(|e| e as f32),
    };
    let frames = slice.frames;
    if let Some(target_id) = target_id.filter(|_| !guides_only) {
        work.update_stage_layer(target_id, |l| {
            set_length(l, frames);
            if let Some(keyframe) = l.frames.keyframe_at_mut(0) {
                keyframe.sound = Some(reference);
            }
        });
    }

    // -- 4. Guide layers inside characters and heads. ----------------------
    // Measured from the trim actually written, so a re-run lands on the same
    // `f32` values.
    let slice_start = reference.trim_start as f64;
    let master_seconds = master.duration_seconds();
    let mut symbols_given_guide = 0;
    // **Every pose of a character**: a symbol in a character's pose set gets
    // the guide too, wherever in the Library it is filed, so every pose shows
    // the dialogue it is animated against.
    let guided: std::collections::HashSet<SymbolId> =
        symbol_ids.iter().copied().filter(|id| wants_master_guide(&work, *id)).collect();
    for id in &symbol_ids {
        let Some(symbol) = work.library().get(*id).cloned() else {
            continue;
        };
        if !guided.contains(id) {
            // A part that is no character level (a head's base drawing, an
            // eye) carries no master: one put there by an earlier, wider
            // rule is taken out again.
            if symbol.layers.iter().any(|l| l.audio_guide) {
                let mut stack = symbol.layers.clone();
                for g in stack.iter().filter(|l| l.audio_guide).map(|l| l.id).collect::<Vec<_>>() {
                    stack.remove(g);
                    layers_removed += 1;
                }
                work.library_mut().update(*id, |s| s.layers = stack);
            }
            continue;
        }
        // **Frame for frame with the stage**: the symbol's frame N hears what
        // the scene's frame N does. Symbols here are set to the frame they
        // are on (F, Paste Stage), so that is the dialogue their frames are
        // animated against. It used to be anchored where the symbol was first
        // seen with its frame 0 — a head placed at 160 s heard only the last
        // 18 s, from its frame 0, and a head placed at 108 s ran out of
        // dialogue 70 s in, the rest of it silent and with no waveform.
        let trim_start = slice_start.clamp(0.0, master_seconds.max(0.0));
        let length = symbol
            .layers
            .iter()
            .filter(|l| !l.audio_guide)
            .map(|l| l.frames.length())
            .max()
            .unwrap_or(1)
            .max(1);
        let trim_end = (trim_start + length as f64 / fps).min(master_seconds.max(trim_start));

        let mut stack = symbol.layers.clone();
        let guides: Vec<LayerId> = stack.iter().filter(|l| l.audio_guide).map(|l| l.id).collect();
        for extra in guides.iter().skip(1) {
            stack.remove(*extra);
            layers_removed += 1;
        }
        let guide_id = match guides.first() {
            Some(id) => *id,
            None => {
                let id = LayerId(work.next_object_id().0);
                let mut layer = Layer::new(id, MASTER_AUDIO_LAYER, LayerKind::Normal);
                layer.color = buzz_scene::layer::default_color(stack.len());
                stack.insert(stack.len(), layer);
                id
            }
        };
        let mut timeline = LayerTimeline::new();
        timeline.insert_frame(length - 1);
        if let Some(keyframe) = timeline.keyframe_at_mut(0) {
            keyframe.sound = Some(SoundRef {
                sound: sound_id,
                sync: SoundSync::Stream,
                volume: 1.0,
                loops: 1,
                trim_start: trim_start as f32,
                trim_end: Some(trim_end as f32),
            });
        }
        stack.update(guide_id, |l| {
            l.name = MASTER_AUDIO_LAYER.to_string();
            l.kind = LayerKind::Normal;
            l.audio_guide = true;
            l.locked = true;
            l.parent = None;
            l.follows = None;
            l.frames = timeline;
        });
        // On top of the timeline, locked: the dialogue is the first thing seen
        // in every part, and nothing drawn lands on it by accident.
        stack.reorder(guide_id, 0);
        if stack != symbol.layers {
            symbols_given_guide += 1;
            work.library_mut().update(*id, |s| s.layers = stack);
        }
    }

    // -- Unreferenced sounds leave the library. -----------------------------
    let mut used: BTreeSet<SoundId> = BTreeSet::new();
    let stacks = std::iter::once(work.stage_layers().clone())
        .chain(work.library().iter().map(|s| s.layers.clone()))
        .collect::<Vec<_>>();
    for stack in &stacks {
        for layer in stack.iter() {
            for keyframe in layer.frames.keyframes() {
                if let Some(sound) = keyframe.sound {
                    used.insert(sound.sound);
                }
            }
        }
    }
    let unused: Vec<SoundId> = work
        .sounds()
        .iter()
        .map(|a| a.id)
        .filter(|id| !used.contains(id))
        .collect();
    if !unused.is_empty() {
        notes.push(format!(
            "Scene {}: {} unused library sound(s) removed",
            index + 1,
            unused.len()
        ));
        let sounds = work.sounds_mut();
        for id in unused {
            sounds.remove(id);
        }
    }

    PlannedScene {
        work,
        sounds_removed,
        layers_removed,
        symbols_given_guide,
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use buzz_scene::SymbolKind;

    fn asset(data: Vec<u8>, rate: u32, length: u64) -> SoundAsset {
        SoundAsset {
            id: SoundId(1),
            name: "m.wav".into(),
            data: Arc::new(data),
            format: "wav".into(),
            sample_rate: rate,
            channels: 1,
            length,
        }
    }

    /// 16-bit mono PCM WAV bytes.
    fn wav(rate: u32, samples: &[i16]) -> Vec<u8> {
        let data_len = (samples.len() * 2) as u32;
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data_len).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * 2).to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&data_len.to_le_bytes());
        for s in samples {
            b.extend_from_slice(&s.to_le_bytes());
        }
        b
    }

    /// Time labels are `m:ss.s`, with negative input clamped to zero so a
    /// bad slice start never prints a minus sign.
    #[test]
    fn format_time_minutes_and_clamp() {
        assert_eq!(format_time(0.0), "0:00.0");
        assert_eq!(format_time(5.25), "0:05.2");
        assert_eq!(format_time(65.5), "1:05.5");
        assert_eq!(format_time(-3.0), "0:00.0");
    }

    /// A cut taken from inside the master is located at exactly its lag with
    /// correlation ~1; this is what places a scene's slice.
    #[test]
    fn best_offset_finds_embedded_cut() {
        let master: Vec<f32> = (0..200).map(|i| ((i * 37 % 23) as f32) / 23.0 + (i % 7) as f32 * 0.1).collect();
        let cut = master[60..100].to_vec();
        let (lag, r) = best_offset(&master, &cut).unwrap();
        assert_eq!(lag, 60);
        assert!(r > 0.999, "r = {r}");
    }

    /// Too-short cuts (< 10 envelope steps), cuts longer than the master,
    /// and constant (zero-variance) cuts cannot be aligned: `None`, not a guess.
    #[test]
    fn best_offset_rejects_degenerate_input() {
        let master = vec![0.5f32; 100];
        assert!(best_offset(&master, &[]).is_none());
        assert!(best_offset(&master, &[1.0; 9]).is_none());
        assert!(best_offset(&[1.0; 5], &[1.0; 20]).is_none());
        // flat cut: zero norm after centring
        assert!(best_offset(&master, &[0.3; 20]).is_none());
        // flat master windows are skipped, so nothing matches
        let varied: Vec<f32> = (0..20).map(|i| i as f32).collect();
        assert!(best_offset(&master, &varied).is_none());
    }

    /// A cut exactly as long as the master has one candidate lag, 0.
    #[test]
    fn best_offset_equal_length_is_lag_zero() {
        let m: Vec<f32> = (0..30).map(|i| (i % 5) as f32 + i as f32 * 0.01).collect();
        let (lag, r) = best_offset(&m, &m).unwrap();
        assert_eq!(lag, 0);
        assert!(r > 0.999);
    }

    /// Master identity: the same Arc, or equal bytes plus equal metadata;
    /// any differing metadata field means a different clip.
    #[test]
    fn is_master_clip_rules() {
        let m = asset(vec![1, 2, 3], 44100, 3);
        let shared = SoundAsset { id: SoundId(2), ..m.clone() };
        assert!(is_master_clip(&shared, &m));
        let copy = asset(vec![1, 2, 3], 44100, 3);
        assert!(is_master_clip(&copy, &m));
        assert!(!is_master_clip(&asset(vec![1, 2, 4], 44100, 3), &m));
        assert!(!is_master_clip(&asset(vec![1, 2, 3], 48000, 3), &m));
        assert!(!is_master_clip(&asset(vec![1, 2, 3], 44100, 4), &m));
    }

    /// The envelope is ~100 values/s of RMS; silence is 0 and a constant
    /// full-scale-half signal gives ~0.5. Undecodable bytes give `None`.
    #[test]
    fn decode_envelope_rate_and_values() {
        let mut s = vec![0i16; 1000];
        s.extend(vec![16384i16; 1000]);
        let a = asset(wav(1000, &s), 1000, 2000);
        let env = decode_envelope(&a).unwrap();
        assert_eq!(env.len(), 200, "window = rate/100 = 10 samples");
        assert!(env[..100].iter().all(|&x| x == 0.0));
        assert!(env[100..].iter().all(|&x| (x - 0.5).abs() < 1e-3));
        assert!(decode_envelope(&asset(vec![0, 1, 2], 1000, 1)).is_none());
    }

    /// Sample rates under 100 Hz must not make a zero-length window (would
    /// panic in `chunks`).
    #[test]
    fn decode_envelope_low_rate_window_is_one() {
        let a = asset(wav(50, &[1000, -1000, 1000, -1000]), 50, 4);
        assert_eq!(decode_envelope(&a).unwrap().len(), 4);
    }

    /// Invalid/zero frame rates fall back to 24 fps.
    #[test]
    fn scene_fps_falls_back() {
        let mut scene = Scene::default();
        let default = scene.stage().frame_rate;
        assert_eq!(scene_fps(&scene), if default.is_finite() && default > 0.0 { default } else { 24.0 });
        scene.stage_mut().frame_rate = 0.0;
        assert_eq!(scene_fps(&scene), 24.0);
        scene.stage_mut().frame_rate = f64::NAN;
        assert_eq!(scene_fps(&scene), 24.0);
        scene.stage_mut().frame_rate = 30.0;
        assert_eq!(scene_fps(&scene), 30.0);
    }

    /// `set_length` grows and shrinks to the exact frame count and never
    /// goes below one frame.
    #[test]
    fn set_length_grows_shrinks_and_floors_at_one() {
        let mut layer = Layer::new(LayerId(1), "L", LayerKind::Normal);
        set_length(&mut layer, 10);
        assert_eq!(layer.length(), 10);
        set_length(&mut layer, 4);
        assert_eq!(layer.length(), 4);
        set_length(&mut layer, 0);
        assert_eq!(layer.length(), 1);
    }

    fn symbol(name: &str, tags: &[&str], folder: Option<&str>, layers: &[&str]) -> Symbol {
        let mut s = Symbol::new(SymbolId(1), name, SymbolKind::Graphic);
        s.tags = tags.iter().map(|t| t.to_string()).collect();
        s.folder = folder.map(|f| f.to_string());
        for (i, n) in layers.iter().enumerate() {
            s.layers.push_front(Layer::new(LayerId(i as u64 + 1), *n, LayerKind::Normal));
        }
        s
    }

    /// Characters are recognised by tag (case-insensitive), `Cast` folder,
    /// two+ limb layers or two+ face layers; plain props are not.
    #[test]
    fn wants_guide_rules() {
        assert!(wants_guide(&symbol("x", &["Character"], None, &[])));
        assert!(wants_guide(&symbol("x", &["HEAD"], None, &[])));
        assert!(wants_guide(&symbol("x", &[], Some("Cast"), &[])));
        assert!(wants_guide(&symbol("x", &[], Some("Cast/Raju"), &[])));
        assert!(!wants_guide(&symbol("x", &[], Some("Castle"), &[])));
        assert!(wants_guide(&symbol("x", &[], None, &["Left Arm", "Right Arm"])));
        assert!(!wants_guide(&symbol("x", &[], None, &["Left Arm"])));
        assert!(wants_guide(&symbol("x", &[], None, &["mouth", "eyes"])));
        assert!(wants_guide(&symbol("rajuFace", &[], None, &["a", "b", "c"])));
        assert!(!wants_guide(&symbol("rajuFace", &[], None, &["a", "b"])));
        assert!(!wants_guide(&symbol("tree", &["prop"], None, &["leaves", "trunk"])));
    }

    /// With no master set, preview only reports a note and Enforce /
    /// add-guides return an error, changing nothing.
    #[test]
    fn no_master_means_note_and_error() {
        let mut doc = Document::default();
        let p = doc.master_audio_preview();
        assert_eq!(p.notes.len(), 1);
        assert_eq!((p.sounds_removed, p.layers_removed, p.scenes_touched, p.symbols_given_guide), (0, 0, 0, 0));
        assert!(doc.enforce_master_audio().is_err());
        assert!(doc.add_master_audio_guides().is_err());
    }
}
