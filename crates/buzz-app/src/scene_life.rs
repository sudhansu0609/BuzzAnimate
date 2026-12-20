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
fn write_blinks(scene: &mut Scene, view: &LayerRigView, seed: &str, from: u32, to: u32, fps: f64) -> usize {
    let Some(face) = buzz_act::face::face_of(scene, view) else { return 0 };
    let Some((spot, frames)) = face.lid else { return 0 };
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
    buzz_act::face::clear_chart_keys(scene, spot, from, to);
    buzz_act::face::put_chart_keys(scene, &face, spot, &keys);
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
    let range_to = to.max(from + 1);
    mark_generated(scene, from, range_to, |scene| apply_mood_inner(scene, folder, from, to, mood))
}

/// Run `write` and mark as generated every keyframe starting in `from..to` that it made or whose
/// artwork it changed, so a later move of the character can carry across them. Keys it left alone
/// keep their flag.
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
            if k.generated || k.start < from || k.start >= to {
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
            }
        });
    }
    out
}

fn apply_mood_inner(scene: &mut Scene, folder: LayerId, from: u32, to: u32, mood: Mood) -> Result<MoodReport, String> {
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
            buzz_act::face::clear_chart_keys(scene, spot, from, to);
            buzz_act::face::put_chart_keys(scene, face, spot, &keys);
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
        buzz_act::face::clear_chart_keys(scene, spot, from, to);
        if let Some(face) = face.as_ref() {
            buzz_act::face::put_chart_keys(scene, face, spot, &keys);
        }
        report.blink_keys = keys.len();
    }

    // The head and body: talking where the mouth is, breathing between.
    if let Some(placed) = layer_rig::placement(scene, view.body) {
        let layers: Vec<LayerId> = view.layers().collect();
        for layer in &layers {
            if scene.layers().get(*layer).is_some_and(|l| to < l.frames.length()) {
                scene.ensure_keyframe(*layer, to);
            }
        }
        clear_keys(scene, &view, from, to);
        let talking = if visemes.is_empty() { Vec::new() } else { mood::talking_spans(&visemes, from, to) };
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
pub fn reapply_moods(scene: &mut Scene, folder: LayerId, from: u32, to: u32, fresh_mouth: bool) -> usize {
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
    jobs.into_iter().filter(|&(a, b, m)| apply_mood(scene, folder, a, b, m).is_ok()).count()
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
        if life_of(scene, &ch, from, to, fps, &mut report) {
            report.characters.push(ch.name.clone());
        }
        // Breath and blinks in the character's moods and traits, where it has them.
        reapply_moods(scene, ch.folder, from, to, false);
    }
    report
}

fn life_of(scene: &mut Scene, ch: &StageCharacter, from: u32, to: u32, fps: f64, report: &mut LifeReport) -> bool {
    mark_generated(scene, from, to, |scene| life_of_inner(scene, ch, from, to, fps, report))
}

fn life_of_inner(scene: &mut Scene, ch: &StageCharacter, from: u32, to: u32, fps: f64, report: &mut LifeReport) -> bool {
    let Some(view) = rig_of(scene, ch, from) else { return false };
    let body = view.body;
    let mut any = false;
    if let Some(placed) = layer_rig::placement(scene, body) {
        clear_keys(scene, &view, from, to);
        if perform_on(scene, body, placed, Action::Idle, from..to, 4) {
            report.breath_keys += ((to - from) / 4) as usize;
            any = true;
        }
    }
    let n = write_blinks(scene, &view, &ch.name, from, to, fps);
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
        if life_of(scene, &ch, from, to, fps, &mut report) {
            report.characters.push(ch.name);
        }
        reapply_moods(scene, folder, from, to, false);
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
    Ok(Hearing { lines, visemes, rhubarb, notes, secs: started.elapsed().as_secs_f64(), model })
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
    lip_sync_all_except(scene, track, sound_start, lines, &HashSet::new())
}

/// [`lip_sync_all`], leaving alone the characters in `skip` (by folder):
/// the ones the person's own talking command performs instead.
pub fn lip_sync_all_except(scene: &mut Scene, track: &VisemeTrack, sound_start: u32, lines: &[SpokenLine], skip: &HashSet<LayerId>) -> LipSyncAllReport {
    let fps = scene.stage().frame_rate.max(1.0);
    let mut report = LipSyncAllReport { lines: lines.len(), ..Default::default() };
    let chars = stage_characters(scene);
    let end = scene.frame_count().max(lines.iter().map(|l| span_of(l, sound_start, fps).end).max().unwrap_or(0) + 12);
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
                spans[i].push(span_of(l, sound_start, fps));
                claimed.insert(i);
                report.matched += 1;
            }
            None => report.unmatched.push(format!("{}: {}", if who.is_empty() { "?" } else { &who }, words.join(" "))),
        }
    }
    for (i, ch) in chars.iter().enumerate() {
        if skip.contains(&ch.folder) {
            continue;
        }
        let Some(view) = rig_of(scene, ch, 0) else {
            if !spans[i].is_empty() {
                report.warnings.push(format!("{}: not a rig, so it does not perform", ch.name));
            }
            continue;
        };
        let body = view.body;
        let Some(placed) = layer_rig::placement(scene, body) else { continue };
        clear_keys(scene, &view, 0, end);
        // Talk over the character's lines (merging lines a breath apart), breath in the gaps.
        let mut talks: Vec<std::ops::Range<u32>> = Vec::new();
        for s in &spans[i] {
            let s = even(s.start.saturating_sub(2))..(s.end + 2).min(end);
            match talks.last_mut() {
                Some(last) if s.start <= last.end + 8 => last.end = last.end.max(s.end),
                _ => talks.push(s),
            }
        }
        talks.sort_by_key(|t| t.start);
        let mut cursor = 0u32;
        for t in &talks {
            if t.start > cursor + 3 {
                perform_on(scene, body, placed, Action::Idle, cursor..t.start, 4);
            }
            perform_on(scene, body, placed, Action::Talk, t.clone(), 2);
            cursor = t.end;
        }
        if cursor + 3 < end {
            perform_on(scene, body, placed, Action::Idle, cursor..end, 4);
        }
        write_blinks(scene, &view, &ch.name, 0, end, fps);
        let mouthed = write_mouth(scene, &view, track, sound_start, &spans[i], end);
        // Its moods and traits, made again over the new lip sync.
        reapply_moods(scene, ch.folder, 0, end, true);
        if mouthed {
            report.mouths.push(ch.name.clone());
        } else if !spans[i].is_empty() {
            report.warnings.push(format!("{}: no mouth found on the rig, so its lines are not lip-synced", ch.name));
        }
        report.characters.push(ch.name.clone());
    }
    report
}

/// The mouth of one character: the shapes heard over its own lines, Rest everywhere else.
fn write_mouth(scene: &mut Scene, view: &LayerRigView, track: &VisemeTrack, sound_start: u32, spans: &[std::ops::Range<u32>], end: u32) -> bool {
    let mut frames = vec![Viseme::Rest; end as usize + 1];
    for s in spans {
        for f in s.clone() {
            let Some(offset) = f.checked_sub(sound_start) else { continue };
            if let Some(slot) = frames.get_mut(f as usize) {
                *slot = track.at(offset);
            }
        }
    }
    let mine = VisemeTrack { frames, fps: track.fps };
    if let Some(face) = buzz_act::face::face_of(scene, view)
        && let Some(spot) = face.mouth
    {
        let keys = buzz_act::face::mouth_keys(scene, &face, &mine.runs());
        buzz_act::face::clear_chart_keys(scene, spot, 0, end + 1);
        buzz_act::face::put_chart_keys(scene, &face, spot, &keys);
        return true;
    }
    if let Some(mouth) = buzz_act::textsync::find_layer_rig_mouth(scene, view) {
        return buzz_act::textsync::write_layer_rig_mouth(scene, mouth, &mine, 0).is_ok();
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
mod tests {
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
    fn raju_talking() -> (Scene, LayerId) {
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
}
