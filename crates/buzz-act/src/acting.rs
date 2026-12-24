//! **The acting plan** (KEEP_EDITS_AND_ACTING_PLAN B1): deterministic, pure,
//! no scene access. [`plan`] turns the lines of a scene into, for every
//! character, the moves their own talk and words ask for and the small
//! reactions everyone else gives while they are not the one speaking (B3's
//! *decisions* — not the drawing of them, which stays with whoever performs
//! the track onto a rig). [`overlay`] turns one character's track, at one
//! frame, into the small additive numbers a performer adds on top of its
//! ordinary Idle or Talk.
//!
//! # Why pure
//!
//! Nothing here opens a document, measures a rig or asks what frame rate a
//! scene is running at beyond the `fps` it is given. That is what makes it
//! testable with a handful of numbers and a loudness curve instead of a
//! built document, and it is also the honest shape of the feature: *which*
//! gesture a line gets, and *when* a listener leans or nods, are questions
//! about the script and the soundtrack, not about any particular rig.
//!
//! # The word logic moved here
//!
//! [`gesture_for`], [`talk_amount`] and the pieces behind them
//! ([`action_cue`], [`dialogue_cue`], [`cue_for`], [`stem_word`], [`Cue`])
//! used to live in the Producer's `episode.rs`. They are exactly as they
//! were — moved, not changed, so the episode build's own output does not
//! move a pixel — and `episode.rs` now calls them from here.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::perform::Action;

// ---------------------------------------------------------------------------
// The word logic (moved from `buzz-app/src/episode.rs`, unchanged).
// ---------------------------------------------------------------------------

/// A gesture chosen for a line, and the word that chose it.
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    pub action: Action,
    pub amount: f64,
    pub why: String,
    /// An action line asked for it, rather than the words suggesting it. Only
    /// these may land on two of a speaker's lines in a row.
    pub asked: bool,
}

/// The first word that starts with one of `stems` — the director's rule
/// (`buzz_act::direct`), a prefix of a whole word, so "walks" answers to
/// "walk" and a name with "walk" inside it does not.
pub fn stem_word(words: &[String], stems: &[&str]) -> Option<String> {
    words
        .iter()
        .find(|w| stems.iter().any(|s| w.starts_with(s)))
        .cloned()
}

/// **What an action line has its subject do with their body**, if it is one
/// of the gestures. The stems are the director's own (`buzz_act::direct`), so
/// the two read *sits*, *gets up* and *flinches* the same way; *wave* and
/// *beckon* are a wave here rather than the director's point, and a bang on
/// something is a small reaction.
pub fn action_cue(action_text: &str) -> Option<Cue> {
    let lower = action_text.to_lowercase();
    let words = crate::direct::words_of(&lower);
    if words.is_empty() {
        return None;
    }
    let cue = |action: Action, amount: f64, why: String| Cue {
        action,
        amount,
        why,
        asked: true,
    };
    let up = lower.contains(" up");
    // Getting up before sitting down: "stands up" has nothing to do with a
    // chair, and "sits up" is not sitting down either.
    let getting_up = stem_word(&words, &["rise", "rose", "risen"]).or_else(|| {
        up.then(|| stem_word(&words, &["stand", "get", "got", "clamber", "haul"]))
            .flatten()
    });
    if let Some(w) = getting_up {
        return Some(cue(Action::Stand, 1.0, w));
    }
    if let Some(w) = stem_word(&words, &["sit", "sat", "seat", "perch", "slump"]) {
        return Some(cue(Action::Sit, 1.0, w));
    }
    if let Some(w) = stem_word(
        &words,
        &["react", "recoil", "flinch", "startl", "jump", "gasp", "wince", "jolt", "shrink"],
    ) {
        return Some(cue(Action::React, 1.0, w));
    }
    // A blow on something: the body jolts with it, by less than a fright.
    if let Some(w) = stem_word(&words, &["bang", "slam", "thump"]) {
        return Some(cue(Action::React, 0.6, w));
    }
    let reaching = stem_word(&words, &["reach", "grab", "grasp", "seiz", "snatch", "lift", "pluck"])
        .or_else(|| up.then(|| stem_word(&words, &["pick", "take", "took"])).flatten());
    if let Some(w) = reaching {
        return Some(cue(Action::Reach, 1.0, w));
    }
    if let Some(w) = stem_word(&words, &["wave", "waving", "beckon"]) {
        return Some(cue(Action::Wave, 1.0, w));
    }
    if let Some(w) = stem_word(&words, &["point", "gestur", "indicat"]) {
        return Some(cue(Action::Point, 1.0, w));
    }
    if let Some(w) = stem_word(&words, &["nod"]) {
        return Some(cue(Action::Nod, 1.0, w));
    }
    if let Some(w) = stem_word(&words, &["shrug"]) {
        return Some(cue(Action::Shrug, 1.0, w));
    }
    None
}

/// **What the words themselves suggest**, Romanised Hindi and English: a
/// leading *haan* nods, a leading *nahi* shakes the head, a greeting anywhere
/// is a namaste, a call for attention at the start is a small wave, and a
/// question with nothing else to go on shrugs.
pub fn dialogue_cue(line: &str) -> Option<Cue> {
    let lower = line.to_lowercase();
    let words = crate::direct::words_of(&lower);
    let cue = |action: Action, amount: f64, why: &str| Cue {
        action,
        amount,
        why: why.to_string(),
        asked: false,
    };
    if let Some(w) = words
        .iter()
        .find(|w| matches!(w.as_str(), "namaste" | "namaskar" | "pranam"))
    {
        return Some(cue(Action::Namaste, 1.0, w));
    }
    if words.windows(2).any(|p| p[0] == "ram" && p[1] == "ram") {
        return Some(cue(Action::Namaste, 1.0, "ram ram"));
    }
    if let Some(first) = words.first().map(String::as_str) {
        match first {
            "haan" | "ha" | "ji" | "theek" | "accha" => return Some(cue(Action::Nod, 1.0, first)),
            "nahi" | "nahin" | "na" | "no" => return Some(cue(Action::HeadShake, 1.0, first)),
            "arre" | "oye" | "suno" | "hey" => return Some(cue(Action::Wave, 0.6, first)),
            _ => {}
        }
    }
    if line.trim_end().ends_with('?') {
        return Some(cue(Action::Shrug, 0.5, "?"));
    }
    None
}

/// Both, the action line first: a writer who says what the body does has
/// said more than the words imply.
pub fn cue_for(line: &str, action_text: &str) -> Option<Cue> {
    action_cue(action_text).or_else(|| dialogue_cue(line))
}

/// **The gesture for a line**, and how big: from `action_text` (the action
/// line next to it that names the speaker, or `""`) and then from the line's
/// own words. At most one; `None` for a line that is just talk.
pub fn gesture_for(line: &str, action_text: &str) -> Option<(Action, f64)> {
    cue_for(line, action_text).map(|c| (c.action, c.amount))
}

/// **How big the talking is.** A shout — a `!`, or a line in capitals — is
/// talked bigger, with no gesture of its own for it.
pub fn talk_amount(line: &str) -> f64 {
    let letters: Vec<char> = line.chars().filter(|c| c.is_alphabetic()).collect();
    let capitals = letters.len() >= 2 && letters.iter().all(|c| c.is_uppercase());
    if line.contains('!') || capitals { 1.3 } else { 1.0 }
}

// ---------------------------------------------------------------------------
// The acting plan itself.
// ---------------------------------------------------------------------------

/// One line as acting sees it: not sound, not the scene — who said it, to
/// whom it does not matter, when, and whether it is a narrator's (which gets
/// no gesture, no accent, and draws no reaction from anyone).
#[derive(Debug, Clone, PartialEq)]
pub struct ActingLine {
    /// The index into [`plan`]'s own `names`, not any scene identifier.
    pub speaker: usize,
    pub narrator: bool,
    pub text: String,
    /// Half-open, in the same absolute frames as `sound_start` and the scene.
    pub frames: Range<u32>,
}

/// A move over the talk or a word gesture. Gaps between moves — before the
/// first, between two, after the last — are idle; nothing here says so
/// because nothing here needs to.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Move {
    pub from: u32,
    pub to: u32,
    pub action: Action,
    pub amount: f64,
    pub tempo: f64,
}

/// A strong beat inside a line of talk: a small head dip, chest and hand
/// lift, peaking on the beat.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Accent {
    pub at: u32,
    pub strength: f64,
}

/// A listener's small nod at a phrase end.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Nod {
    pub at: u32,
    pub amount: f64,
}

/// A listener's head leaning toward (or, on a shout, briefly away from)
/// another character — `toward` is that character's index into [`plan`]'s
/// `names`, the same indexing as [`ActingLine::speaker`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Lean {
    pub from: u32,
    pub to: u32,
    pub toward: usize,
    pub amount: f64,
    pub back: bool,
}

/// **One character's acting**, over a scene: its own moves while it talks,
/// and the small things it does while someone else does (B3). Empty for a
/// character who never speaks and is never spoken to while on its own.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ActingTrack {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<Move>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accents: Vec<Accent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nods: Vec<Nod>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leans: Vec<Lean>,
}

impl ActingTrack {
    pub fn is_empty(&self) -> bool {
        self.moves.is_empty() && self.accents.is_empty() && self.nods.is_empty() && self.leans.is_empty()
    }
}

/// What [`overlay`] adds on top of a character's ordinary Idle or Talk at one
/// frame: a share of the head and chest turn (radians) and of a hand lift
/// (a share of the rig's height, as [`crate::perform::Beat::lift`]). Zero at
/// a frame no event reaches.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Overlay {
    pub head: f64,
    pub chest: f64,
    pub lift_hands: f64,
}

// -- tuning -------------------------------------------------------------------------------------

/// Lines shorter than this are talk only: no gesture has room to read, and
/// the chest-and-hand lift of an accent would be a buzz rather than a beat.
const SHORT_LINE_SECONDS: f64 = 0.6;
/// Accents inside one line are at least this far apart.
const ACCENT_GAP_SECONDS: f64 = 0.6;
/// One listener's own nods are at least this far apart.
const NOD_GAP_SECONDS: f64 = 1.5;
/// How much a listener leans toward whoever is speaking: a share of
/// [`LEAN_HEAD`] and [`LEAN_CHEST`], which are the lean itself.
const LISTEN_LEAN: f64 = 1.0;
/// The short recoil a shout gets instead-of — on top of — the ordinary lean.
const SHOUT_LEAN_BACK: f64 = 1.7;
const SHOUT_LEAN_BACK_SECONDS: f64 = 0.4;
/// A listener's nod.
const NOD_AMOUNT: f64 = 0.12;
const NOD_IN_SECONDS: f64 = 0.10;
const NOD_OUT_SECONDS: f64 = 0.40;
/// An accent's own small head dip, chest and hand lift.
const ACCENT_HEAD: f64 = 0.10;
const ACCENT_CHEST: f64 = 0.05;
const ACCENT_LIFT: f64 = 0.08;
const ACCENT_IN_SECONDS: f64 = 0.12;
const ACCENT_OUT_SECONDS: f64 = 0.25;
/// A lean's own edges, eased rather than switched on.
const LEAN_HEAD: f64 = 0.09;
const LEAN_CHEST: f64 = 0.04;
const LEAN_RAMP_SECONDS: f64 = 0.35;
/// Leans toward the same speaker this close together are held as one, so a
/// listener does not straighten up at every pause.
const LEAN_JOIN_SECONDS: f64 = 1.0;
/// How often a listener nods where a phrase ends.
const NOD_CHANCE: f64 = 0.6;
/// A line whose loudest frame is under this is silence, whatever its shape.
const SILENT_LEVEL: f32 = 0.01;

// -- a small explicit hash, for seeding this module's variation -----------------------------
//
// Never `DefaultHasher`: it is randomised per process, and the same scene
// would then plan differently every time it was built (KEEP_EDITS_AND_ACTING_PLAN
// B1 asks for the opposite — the same input always gives the same plan).

/// FNV-1a over a character's name and a line's index: the seed for every
/// piece of this module's variation that is "per character, per line".
fn seed_of(name: &str, line_index: usize) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut byte = |b: u8| {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for b in name.bytes() {
        byte(b);
    }
    for b in (line_index as u64).to_le_bytes() {
        byte(b);
    }
    h
}

/// A pseudo-random fraction in `0.0..1.0`, one of several independent draws
/// from `seed` picked out by `salt` (splitmix64's own mixer).
fn frac(seed: u64, salt: u64) -> f64 {
    let mut z = seed.wrapping_add(salt.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (z ^ (z >> 31)) as f64 / u64::MAX as f64
}

/// Variation: amount `0.85..=1.15`, seeded by character and line.
fn variation_amount(seed: u64) -> f64 {
    0.85 + 0.30 * frac(seed, 1)
}

/// Variation: tempo `0.9..=1.1`, seeded by character and line.
fn variation_tempo(seed: u64) -> f64 {
    0.9 + 0.20 * frac(seed, 2)
}

// -- small arithmetic helpers ----------------------------------------------------------------

/// Snapped down to an even frame, as the Producer's own talk spans are
/// (`scene_life::lip_sync_all_except`).
fn even(frame: u32) -> u32 {
    frame & !1
}

/// `levels`, restricted to one line's own frames — "relative to that line's
/// own loudness" rather than the whole clip's.
fn levels_for<'a>(levels: &'a [f32], sound_start: u32, frames: &Range<u32>) -> &'a [f32] {
    let start = frames.start.saturating_sub(sound_start) as usize;
    let end = frames.end.saturating_sub(sound_start) as usize;
    if start >= levels.len() || end <= start {
        return &[];
    }
    &levels[start..end.min(levels.len())]
}

/// [`levels_for`], scaled so the line's own loudest frame is 1: a quiet take has
/// its beats too. Empty for a silent line.
fn line_loudness(levels: &[f32], sound_start: u32, frames: &Range<u32>) -> Vec<f32> {
    let slice = levels_for(levels, sound_start, frames);
    let top = slice.iter().copied().fold(0.0f32, f32::max);
    if top < SILENT_LEVEL { Vec::new() } else { slice.iter().map(|v| v / top).collect() }
}

/// **Where a word gesture goes**: the strongest beat inside the line
/// (`buzz_audio::beats_from_levels`, relative to the line's own loudness)
/// that leaves room for the whole move; with no beat that does — no sound,
/// or none that fits — a moment into the line, same as the Producer's own
/// gestures, if that fits instead.
fn place_gesture(frames: &Range<u32>, action: Action, fps: f64, levels: &[f32], sound_start: u32) -> Option<Range<u32>> {
    let line_len = frames.end.saturating_sub(frames.start);
    let dur = ((action.cycle_seconds().clamp(0.9, 1.4)) * fps).round().max(1.0) as u32;
    if dur > line_len {
        return None;
    }
    let slice = line_loudness(levels, sound_start, frames);
    let beats = buzz_audio::beats_from_levels(&slice, fps);
    let flux = |i: u32| -> f32 {
        let i = i as usize;
        if i == 0 || i >= slice.len() { 0.0 } else { (slice[i] - slice[i - 1]).max(0.0) }
    };
    let best = beats
        .iter()
        .copied()
        .filter(|&b| b + dur <= line_len)
        .max_by(|&a, &b| flux(a).partial_cmp(&flux(b)).unwrap_or(std::cmp::Ordering::Equal));
    let start_local = match best {
        Some(b) => b,
        None => ((0.15 * fps).round() as u32).min(line_len - dur),
    };
    Some((frames.start + start_local)..(frames.start + start_local + dur))
}

/// The strong beats inside a line, at least [`ACCENT_GAP_SECONDS`] apart.
fn accents_for_line(frames: &Range<u32>, levels: &[f32], sound_start: u32, fps: f64, seed: u64) -> Vec<Accent> {
    let slice = line_loudness(levels, sound_start, frames);
    let rise = |i: u32| if i == 0 { 0.0 } else { slice[i as usize] - slice[i as usize - 1] };
    let mut beats = buzz_audio::beats_from_levels(&slice, fps);
    // The strongest first, so a weak beat never takes the place of the one after it.
    beats.sort_by(|&a, &b| rise(b).total_cmp(&rise(a)).then(a.cmp(&b)));
    let min_gap = ((ACCENT_GAP_SECONDS * fps).round() as u32).max(1);
    let strength = variation_amount(seed);
    let mut kept: Vec<u32> = Vec::new();
    for b in beats {
        if kept.iter().all(|k| k.abs_diff(b) >= min_gap) {
            kept.push(b);
        }
    }
    kept.sort_unstable();
    kept.into_iter().map(|b| Accent { at: frames.start + b, strength }).collect()
}

/// Where the line's own phrases end (`buzz_audio::phrases_from_levels`) —
/// candidate moments for a listener's nod.
fn phrase_ends(frames: &Range<u32>, levels: &[f32], sound_start: u32, fps: f64) -> Vec<u32> {
    let slice = levels_for(levels, sound_start, frames);
    if slice.is_empty() {
        return Vec::new();
    }
    buzz_audio::phrases_from_levels(slice, fps, &buzz_audio::PhraseOptions::default())
        .into_iter()
        .map(|p| (frames.start + p.end).min(frames.end))
        .collect()
}

/// `whole`, with every range in `busy` that overlaps it cut out — the frames
/// a listener is free to react in (KEEP_EDITS_AND_ACTING_PLAN: "neither is a
/// listener during the overlap").
fn free_segments(whole: &Range<u32>, busy: &[Range<u32>]) -> Vec<Range<u32>> {
    let mut cuts: Vec<Range<u32>> = busy
        .iter()
        .filter_map(|b| {
            let s = b.start.max(whole.start);
            let e = b.end.min(whole.end);
            (s < e).then_some(s..e)
        })
        .collect();
    cuts.sort_by_key(|r| r.start);
    let mut out = Vec::new();
    let mut cursor = whole.start;
    for c in cuts {
        if c.start > cursor {
            out.push(cursor..c.start);
        }
        cursor = cursor.max(c.end);
    }
    if cursor < whole.end {
        out.push(cursor..whole.end);
    }
    out
}

/// One character's own `Move`s, built up from its own lines, plus the
/// accents a repeated word gesture is demoted to (B1: "the same word gesture
/// not twice in a row ... the second becomes accents only").
fn moves_for_character(
    char_idx: usize,
    name: &str,
    lines: &[ActingLine],
    levels: &[f32],
    sound_start: u32,
    fps: f64,
) -> (Vec<Move>, Vec<Accent>) {
    /// A `Move` still carrying its *un-varied* amount and its line's seed, so
    /// two pieces can be told apart (and merged) before variation is mixed in.
    struct Building {
        from: u32,
        to: u32,
        action: Action,
        base_amount: f64,
        seed: u64,
    }

    let mut own: Vec<(usize, &ActingLine)> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| !l.narrator && l.speaker == char_idx)
        .collect();
    own.sort_by_key(|(_, l)| l.frames.start);

    let mut building: Vec<Building> = Vec::new();
    let mut demoted: Vec<Accent> = Vec::new();
    let mut prev_gesture: Option<Action> = None;

    for (li, line) in own {
        let seed = seed_of(name, li);
        let base_talk = talk_amount(&line.text);
        let padded = even(line.frames.start.saturating_sub(2))..(line.frames.end + 2);
        let dur_secs = line.frames.end.saturating_sub(line.frames.start) as f64 / fps;

        if dur_secs < SHORT_LINE_SECONDS {
            building.push(Building { from: padded.start, to: padded.end, action: Action::Talk, base_amount: base_talk, seed });
            prev_gesture = None;
            continue;
        }

        let raw = gesture_for(&line.text, "");
        let repeat = matches!(raw, Some((a, _)) if prev_gesture == Some(a));
        prev_gesture = raw.map(|(a, _)| a);

        if repeat {
            building.push(Building { from: padded.start, to: padded.end, action: Action::Talk, base_amount: base_talk, seed });
            if let Some((action, _)) = raw
                && let Some(span) = place_gesture(&line.frames, action, fps, levels, sound_start)
            {
                demoted.push(Accent { at: span.start, strength: variation_amount(seed) * 1.2 });
            }
            continue;
        }

        let placed = raw.and_then(|(action, amount)| {
            place_gesture(&line.frames, action, fps, levels, sound_start).map(|span| (action, amount, span))
        });

        match placed {
            Some((action, amount, span)) => {
                if padded.start < span.start {
                    building.push(Building { from: padded.start, to: span.start, action: Action::Talk, base_amount: base_talk, seed });
                }
                building.push(Building { from: span.start, to: span.end, action, base_amount: amount, seed });
                if span.end < padded.end {
                    building.push(Building { from: span.end, to: padded.end, action: Action::Talk, base_amount: base_talk, seed });
                }
            }
            None => building.push(Building { from: padded.start, to: padded.end, action: Action::Talk, base_amount: base_talk, seed }),
        }
    }

    // Lines a breath apart (8 frames) merge, as `scene_life::lip_sync_all_except`
    // merges its own talk spans — but only two Talk pieces of the same size, so a
    // gesture (or a shout) is never swallowed into the ordinary talk either side.
    let mut merged: Vec<Building> = Vec::new();
    for b in building {
        let bridges = b.action == Action::Talk
            && merged
                .last()
                .is_some_and(|last| last.action == Action::Talk && (last.base_amount - b.base_amount).abs() < 1e-9 && b.from <= last.to + 8);
        if bridges {
            let last = merged.last_mut().expect("just checked");
            last.to = last.to.max(b.to);
        } else {
            merged.push(b);
        }
    }

    // Lines on each other's heels: the two-frame padding of one must not run into the next.
    let mut end = 0;
    merged.retain_mut(|b| {
        b.from = b.from.max(end);
        let kept = b.to > b.from;
        if kept {
            end = b.to;
        }
        kept
    });

    let moves = merged
        .into_iter()
        .map(|b| Move {
            from: b.from,
            to: b.to,
            action: b.action,
            amount: b.base_amount * variation_amount(b.seed),
            tempo: variation_tempo(b.seed),
        })
        .collect();
    (moves, demoted)
}

/// Every other character's reactions to one line: a lean toward the speaker
/// for as long as they are free to listen, a short lean back on a shout, and
/// a nod at some of the line's own phrase ends — B3's decisions, kept here
/// because they are read off the same lines and the same loudness as
/// everything else in this module; the drawing of them (which way "toward"
/// points on the stage, the eyes) is not.
fn listener_reactions(lines: &[ActingLine], names: &[String], levels: &[f32], sound_start: u32, fps: f64, tracks: &mut [ActingTrack]) {
    if names.len() < 2 {
        return;
    }
    let own_ranges: Vec<Vec<Range<u32>>> = (0..names.len())
        .map(|j| {
            lines
                .iter()
                .filter(|l| !l.narrator && l.speaker == j)
                .map(|l| l.frames.clone())
                .collect()
        })
        .collect();
    let min_nod_gap = ((NOD_GAP_SECONDS * fps).round() as u32).max(1);
    let mut last_nod: Vec<Option<u32>> = vec![None; names.len()];

    for (li, line) in lines.iter().enumerate() {
        if line.narrator || line.speaker >= names.len() {
            continue;
        }
        let speaker = line.speaker;
        let shout = talk_amount(&line.text) > 1.0;
        let ends = phrase_ends(&line.frames, levels, sound_start, fps);

        for (j, name) in names.iter().enumerate() {
            if j == speaker {
                continue;
            }
            let free = free_segments(&line.frames, &own_ranges[j]);
            if free.is_empty() {
                continue;
            }
            let seed = seed_of(name, li);
            let amt = variation_amount(seed);

            for seg in &free {
                if seg.end <= seg.start + 2 {
                    continue;
                }
                let join = (LEAN_JOIN_SECONDS * fps).round() as u32;
                let spoke = own_ranges[j].iter().any(|r| r.start < seg.start && r.end > seg.start.saturating_sub(join));
                match tracks[j].leans.iter_mut().rev().find(|l| !l.back) {
                    Some(l) if !spoke && l.toward == speaker && seg.start <= l.to + join => l.to = l.to.max(seg.end),
                    _ => tracks[j].leans.push(Lean { from: seg.start, to: seg.end, toward: speaker, amount: LISTEN_LEAN * amt, back: false }),
                }
                if shout {
                    let dur = ((SHOUT_LEAN_BACK_SECONDS * fps).round() as u32).min(seg.end - seg.start);
                    tracks[j].leans.push(Lean { from: seg.start, to: seg.start + dur, toward: speaker, amount: SHOUT_LEAN_BACK * amt, back: true });
                }
            }

            for (k, &end) in ends.iter().enumerate() {
                if !free.iter().any(|seg| seg.contains(&end)) {
                    continue;
                }
                if frac(seed, 200 + k as u64) > NOD_CHANCE {
                    continue;
                }
                let jitter = (frac(seed, 100 + k as u64) * 0.3 * fps).round() as u32;
                let at = (end + jitter).min(line.frames.end.saturating_sub(1));
                if last_nod[j].is_some_and(|l| at < l + min_nod_gap) {
                    continue;
                }
                tracks[j].nods.push(Nod { at, amount: NOD_AMOUNT * amt });
                last_nod[j] = Some(at);
            }
        }
    }
}

/// **The acting plan**: one [`ActingTrack`] per name in `names`, indexed the
/// same way as [`ActingLine::speaker`]. `levels` is the scene's own sound,
/// `Clip::frame_levels(fps)`, starting at the absolute frame `sound_start`;
/// an empty or silent `levels` still gives word gestures, just no accents.
pub fn plan(lines: &[ActingLine], levels: &[f32], sound_start: u32, fps: f64, names: &[String]) -> Vec<ActingTrack> {
    let fps = fps.max(1.0);
    let mut tracks = vec![ActingTrack::default(); names.len()];

    for (idx, name) in names.iter().enumerate() {
        let (moves, mut accents) = moves_for_character(idx, name, lines, levels, sound_start, fps);
        for (li, line) in lines.iter().enumerate() {
            if line.narrator || line.speaker != idx {
                continue;
            }
            let dur_secs = line.frames.end.saturating_sub(line.frames.start) as f64 / fps;
            if dur_secs < SHORT_LINE_SECONDS {
                continue;
            }
            let seed = seed_of(name, li);
            accents.extend(accents_for_line(&line.frames, levels, sound_start, fps, seed));
        }
        // A gesture has the hands and head to itself.
        accents.retain(|a| !moves.iter().any(|m| m.action != Action::Talk && a.at >= m.from && a.at < m.to));
        accents.sort_by_key(|a| a.at);
        tracks[idx] = ActingTrack { moves, accents, nods: Vec::new(), leans: Vec::new() };
    }

    listener_reactions(lines, names, levels, sound_start, fps, &mut tracks);
    tracks
}

/// A one-sided envelope: `1.0` at `delta == 0`, easing linearly to `0.0` over
/// `before` frames on the near side and `after` frames on the far side, zero
/// beyond either — the shape every event in this module fades in and out by.
fn pulse(delta: i64, before: f64, after: f64) -> f64 {
    if delta < 0 {
        (1.0 - (-delta as f64) / before.max(1.0)).max(0.0)
    } else {
        (1.0 - (delta as f64) / after.max(1.0)).max(0.0)
    }
}

/// **What a performer adds on top of its ordinary Idle or Talk**, from this
/// one track, at this one frame: zero everywhere an accent, nod or lean does
/// not reach. `side(toward)` is `-1.0..=1.0` for which way, on the stage
/// (mirrored or not), `toward` is from whoever has this track — this module
/// knows nothing about the stage, so that sign is always the caller's.
pub fn overlay(track: &ActingTrack, frame: u32, fps: f64, side: impl Fn(usize) -> f64) -> Overlay {
    let fps = fps.max(1.0);
    let mut out = Overlay::default();
    let f = frame as i64;

    let in_f = (ACCENT_IN_SECONDS * fps).max(1.0);
    let out_f = (ACCENT_OUT_SECONDS * fps).max(1.0);
    for a in &track.accents {
        let delta = f - a.at as i64;
        if (delta as f64) < -in_f || (delta as f64) > out_f {
            continue;
        }
        let env = pulse(delta, in_f, out_f) * a.strength;
        out.head += ACCENT_HEAD * env;
        out.chest += ACCENT_CHEST * env;
        out.lift_hands += ACCENT_LIFT * env;
    }

    let nod_in = (NOD_IN_SECONDS * fps).max(1.0);
    let nod_out = (NOD_OUT_SECONDS * fps).max(1.0);
    for n in &track.nods {
        let delta = f - n.at as i64;
        if (delta as f64) < -nod_in || (delta as f64) > nod_out {
            continue;
        }
        out.head += n.amount * pulse(delta, nod_in, nod_out);
    }

    let ramp = (LEAN_RAMP_SECONDS * fps).max(1.0);
    for l in &track.leans {
        if frame < l.from || frame >= l.to {
            continue;
        }
        let into = (frame - l.from) as f64;
        let outo = (l.to.saturating_sub(frame).saturating_sub(1)) as f64;
        let env = (into / ramp).min(1.0).min((outo / ramp).min(1.0)).max(0.0);
        let sign = side(l.toward) * if l.back { -1.0 } else { 1.0 };
        out.head += LEAN_HEAD * l.amount * sign * env;
        out.chest += LEAN_CHEST * l.amount * sign * env;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(speaker: usize, text: &str, start: u32, end: u32) -> ActingLine {
        ActingLine { speaker, narrator: false, text: text.to_string(), frames: start..end }
    }

    // -- the moved word logic, spot-checked after the move ----------------------------------

    #[test]
    fn the_moved_gesture_logic_still_reads_hindi_and_hinglish() {
        assert_eq!(gesture_for("Haan.", ""), Some((Action::Nod, 1.0)));
        assert_eq!(gesture_for("Nahi, main nahi jaunga.", ""), Some((Action::HeadShake, 1.0)));
        assert_eq!(gesture_for("Namaste, Sharma ji.", ""), Some((Action::Namaste, 1.0)));
        assert_eq!(cue_for("CHALO!", "The conductor bangs the side of the bus.").map(|c| c.why), Some("bangs".to_string()));
        assert_eq!(talk_amount("CHALO!"), 1.3);
        assert_eq!(talk_amount("Haan."), 1.0);
    }

    // -- Action's own stable name --------------------------------------------------------

    #[test]
    fn an_action_serialises_to_a_stable_lowercase_name() {
        assert_eq!(serde_json::to_string(&Action::Nod).unwrap(), "\"nod\"");
        assert_eq!(serde_json::to_string(&Action::HeadShake).unwrap(), "\"headshake\"");
        let back: Action = serde_json::from_str("\"namaste\"").unwrap();
        assert_eq!(back, Action::Namaste);
    }

    // -- ActingTrack's shape --------------------------------------------------------------

    #[test]
    fn a_fresh_acting_track_is_empty() {
        assert!(ActingTrack::default().is_empty());
        let mut t = ActingTrack::default();
        t.nods.push(Nod { at: 0, amount: 0.1 });
        assert!(!t.is_empty());
    }

    #[test]
    fn an_acting_track_round_trips_through_json() {
        let track = ActingTrack {
            moves: vec![Move { from: 0, to: 10, action: Action::Talk, amount: 1.0, tempo: 1.0 }],
            accents: vec![Accent { at: 5, strength: 1.0 }],
            nods: vec![Nod { at: 20, amount: 0.1 }],
            leans: vec![Lean { from: 0, to: 10, toward: 1, amount: 0.1, back: false }],
        };
        let json = serde_json::to_string(&track).unwrap();
        let back: ActingTrack = serde_json::from_str(&json).unwrap();
        assert_eq!(track, back);
    }

    // -- plan(): determinism ----------------------------------------------------------------

    #[test]
    fn the_same_input_gives_the_same_plan() {
        let names = vec!["Raju".to_string(), "Guddu".to_string()];
        let lines = vec![line(0, "Bus karo yaar.", 0, 96), line(1, "Haan, theek hai.", 120, 220)];
        let mut levels = vec![0.02f32; 220];
        levels[40] = 0.9;
        let a = plan(&lines, &levels, 0, 24.0, &names);
        let b = plan(&lines, &levels, 0, 24.0, &names);
        assert_eq!(a, b);
    }

    // -- plan(): accents ----------------------------------------------------------------------

    #[test]
    fn accents_land_on_synthetic_loud_beats() {
        let names = vec!["Raju".to_string()];
        let mut levels = vec![0.02f32; 120];
        levels[60] = 0.9;
        let lines = vec![line(0, "Bus karo yaar.", 0, 120)];
        let tracks = plan(&lines, &levels, 0, 24.0, &names);
        assert_eq!(tracks[0].accents.len(), 1, "{:?}", tracks[0].accents);
        assert_eq!(tracks[0].accents[0].at, 60);
    }

    #[test]
    fn a_short_line_gets_no_accent_and_only_a_talk_move() {
        let names = vec!["Raju".to_string()];
        let mut levels = vec![0.02f32; 12];
        levels[6] = 0.9;
        let lines = vec![line(0, "Bus karo yaar.", 0, 12)]; // 0.5s at 24fps
        let tracks = plan(&lines, &levels, 0, 24.0, &names);
        assert_eq!(tracks[0].moves.len(), 1);
        assert_eq!(tracks[0].moves[0].action, Action::Talk);
        assert!(tracks[0].accents.is_empty(), "{:?}", tracks[0].accents);
    }

    #[test]
    fn quiet_input_gives_no_accents_but_still_a_word_gesture() {
        let names = vec!["Raju".to_string()];
        let levels = vec![0.0f32; 72];
        let lines = vec![line(0, "Haan.", 0, 72)];
        let tracks = plan(&lines, &levels, 0, 24.0, &names);
        assert!(tracks[0].accents.is_empty());
        assert!(tracks[0].moves.iter().any(|m| m.action == Action::Nod), "{:?}", tracks[0].moves);
    }

    // -- plan(): gestures -----------------------------------------------------------------

    #[test]
    fn a_word_gesture_from_hindi_or_hinglish_surfaces_as_a_move() {
        let names = vec!["Raju".to_string()];
        let levels = vec![0.0f32; 72];
        let lines = vec![line(0, "Namaste, Sharma ji.", 0, 72)];
        let tracks = plan(&lines, &levels, 0, 24.0, &names);
        let found = tracks[0].moves.iter().find(|m| m.action == Action::Namaste);
        let m = found.expect("a namaste gesture");
        assert!((0.8..=1.2).contains(&m.amount), "{m:?}");
    }

    #[test]
    fn the_same_word_gesture_does_not_repeat_in_a_row() {
        let names = vec!["Raju".to_string()];
        let levels = vec![0.0f32; 160];
        let lines = vec![line(0, "Haan.", 0, 48), line(0, "Haan.", 100, 148)];
        let tracks = plan(&lines, &levels, 0, 24.0, &names);
        let nods: Vec<_> = tracks[0].moves.iter().filter(|m| m.action == Action::Nod).collect();
        assert_eq!(nods.len(), 1, "the second Haan should not repeat the gesture: {nods:?}");
        assert!(
            tracks[0].accents.iter().any(|a| a.at >= 100 && a.at < 148),
            "the repeat becomes an accent instead: {:?}",
            tracks[0].accents
        );
    }

    // -- plan(): moves never overlap, and merge a breath apart -----------------------------

    #[test]
    fn talk_moves_merge_across_a_short_breath_and_split_on_a_longer_gap() {
        let names = vec!["Raju".to_string()];
        let lines = vec![
            line(0, "Bus karo yaar.", 0, 48),
            line(0, "Bus karo yaar.", 54, 102),
            line(0, "Bus karo yaar.", 150, 198),
        ];
        let levels = vec![0.0f32; 200];
        let tracks = plan(&lines, &levels, 0, 24.0, &names);
        let talks: Vec<_> = tracks[0].moves.iter().filter(|m| m.action == Action::Talk).collect();
        assert_eq!(talks.len(), 2, "{talks:?}");
        assert_eq!((talks[0].from, talks[0].to), (0, 104));
        assert_eq!((talks[1].from, talks[1].to), (148, 200));
        assert!(talks[0].to <= talks[1].from);
    }

    // -- overlay() --------------------------------------------------------------------------

    #[test]
    fn overlay_leans_toward_the_speaker_and_flips_when_mirrored() {
        let track = ActingTrack { leans: vec![Lean { from: 0, to: 48, toward: 1, amount: 0.2, back: false }], ..Default::default() };
        let normal = overlay(&track, 24, 24.0, |i| if i == 1 { 1.0 } else { 0.0 });
        let mirrored = overlay(&track, 24, 24.0, |i| if i == 1 { -1.0 } else { 0.0 });
        assert!(normal.head > 0.0, "{normal:?}");
        assert!((normal.head + mirrored.head).abs() < 1e-9, "{normal:?} vs {mirrored:?}");
    }

    #[test]
    fn overlay_is_zero_outside_every_event() {
        let track = ActingTrack {
            accents: vec![Accent { at: 100, strength: 1.0 }],
            nods: vec![Nod { at: 200, amount: 0.2 }],
            leans: vec![Lean { from: 300, to: 320, toward: 0, amount: 0.2, back: false }],
            ..Default::default()
        };
        let far = overlay(&track, 5000, 24.0, |_| 1.0);
        assert_eq!(far, Overlay::default());
    }

    // -- listeners (B3's plan data) ----------------------------------------------------------

    #[test]
    fn a_narrator_line_gets_no_reaction() {
        let names = vec!["Raju".to_string(), "Guddu".to_string()];
        let lines = vec![ActingLine { speaker: 0, narrator: true, text: "Once upon a time.".to_string(), frames: 0..480 }];
        let levels = vec![0.3f32; 480];
        let tracks = plan(&lines, &levels, 0, 24.0, &names);
        assert!(tracks[0].is_empty());
        assert!(tracks[1].is_empty());
    }

    #[test]
    fn alone_on_stage_has_no_listener_reactions() {
        let names = vec!["Raju".to_string()];
        let lines = vec![line(0, "Haan.", 0, 72)];
        let levels = vec![0.0f32; 72];
        let tracks = plan(&lines, &levels, 0, 24.0, &names);
        assert!(tracks[0].leans.is_empty());
        assert!(tracks[0].nods.is_empty());
    }

    #[test]
    fn a_speaker_is_never_also_a_listener_during_an_overlap() {
        let names = vec!["Raju".to_string(), "Guddu".to_string()];
        let lines = vec![line(0, "Bus karo yaar.", 0, 100), line(1, "Bus karo yaar.", 50, 150)];
        let levels = vec![0.0f32; 150];
        let tracks = plan(&lines, &levels, 0, 24.0, &names);
        let guddu_to_raju: Vec<_> = tracks[1].leans.iter().filter(|l| l.toward == 0).collect();
        assert!(!guddu_to_raju.is_empty());
        assert!(guddu_to_raju.iter().all(|l| l.to <= 50), "{guddu_to_raju:?}");
        let raju_to_guddu: Vec<_> = tracks[0].leans.iter().filter(|l| l.toward == 1).collect();
        assert!(!raju_to_guddu.is_empty());
        assert!(raju_to_guddu.iter().all(|l| l.from >= 100), "{raju_to_guddu:?}");
    }

    #[test]
    fn listener_nods_are_spaced_and_not_in_unison() {
        let names = vec!["Raju".to_string(), "Bina".to_string(), "Chotu".to_string()];
        let fps = 24.0;
        // Short phrases (20 frames loud, 10 silent) a steady 30 frames apart —
        // closer than the 1.5s (36-frame) minimum a listener's own nods keep,
        // so the spacing rule actually has candidates to thin out.
        let mut levels = vec![0.0f32; 480];
        for (i, v) in levels.iter_mut().enumerate() {
            if i % 30 < 20 {
                *v = 0.5;
            }
        }
        let lines = vec![line(0, "Bus karo yaar.", 0, 480)];
        let tracks = plan(&lines, &levels, 0, fps, &names);
        let min_gap = (1.5 * fps).round() as u32;
        for idx in [1usize, 2] {
            let nods = &tracks[idx].nods;
            assert!(nods.len() >= 2, "listener {idx} nods: {nods:?}");
            for w in nods.windows(2) {
                assert!(w[1].at >= w[0].at + min_gap, "listener {idx} nods too close: {w:?}");
            }
        }
        let a: Vec<u32> = tracks[1].nods.iter().map(|n| n.at).collect();
        let b: Vec<u32> = tracks[2].nods.iter().map(|n| n.at).collect();
        assert_ne!(a, b, "two listeners nodded on exactly the same frames");
    }

    // -- review (2026-12-23) --------------------------------------------------------------------

    fn said(speaker: usize, text: &str, frames: Range<u32>) -> ActingLine {
        ActingLine { speaker, narrator: false, text: text.into(), frames }
    }

    /// Loud rises of `size` at each frame of `at`, over a murmur.
    fn beats(n: usize, at: &[(usize, f32)]) -> Vec<f32> {
        let mut v = vec![0.02; n];
        for &(f, size) in at {
            for i in 0..4 {
                v[f + i] = size;
            }
        }
        v
    }

    #[test]
    fn moves_never_overlap_when_lines_follow_at_once() {
        let names = vec!["A".to_string()];
        let lines = [said(0, "main ja raha hoon abhi", 0..40), said(0, "CHUP RAHO TUM!", 40..80), said(0, "nahi yeh nahi hoga", 81..130)];
        let track = &plan(&lines, &[], 0, 24.0, &names)[0];
        assert!(track.moves.len() >= 3, "{:?}", track.moves);
        for w in track.moves.windows(2) {
            assert!(w[0].to <= w[1].from, "{w:?}");
        }
        assert!(track.moves.iter().all(|m| m.to > m.from));
    }

    #[test]
    fn a_listeners_lean_can_be_seen() {
        let names = vec!["A".to_string(), "B".to_string()];
        let tracks = plan(&[said(0, "main kal gaon jaunga", 0..72)], &[], 0, 24.0, &names);
        let mid = overlay(&tracks[1], 36, 24.0, |_| 1.0);
        assert!(mid.head > 0.06 && mid.head < 0.15, "about 3 to 9 degrees: {mid:?}");
    }

    #[test]
    fn a_quiet_take_has_the_accents_of_a_loud_one() {
        let names = vec!["A".to_string()];
        let line = [said(0, "main kal gaon jaunga", 0..96)];
        let loud = beats(96, &[(20, 0.8), (60, 0.8)]);
        let quiet: Vec<f32> = loud.iter().map(|v| v * 0.1).collect();
        let at = |l: &[f32]| plan(&line, l, 0, 24.0, &names)[0].accents.iter().map(|a| a.at).collect::<Vec<_>>();
        assert_eq!(at(&loud).len(), 2);
        assert_eq!(at(&loud), at(&quiet));
    }

    #[test]
    fn the_stronger_of_two_close_beats_gets_the_accent() {
        let names = vec!["A".to_string()];
        let levels = beats(96, &[(30, 0.3), (38, 0.9)]);
        let got = &plan(&[said(0, "main kal gaon jaunga", 0..96)], &levels, 0, 24.0, &names)[0].accents;
        assert_eq!(got.iter().map(|a| a.at).collect::<Vec<_>>(), vec![38]);
    }

    #[test]
    fn no_accent_falls_inside_a_gesture() {
        let names = vec!["A".to_string()];
        let levels = beats(120, &[(10, 0.9), (22, 0.7), (32, 0.7), (90, 0.7)]);
        let t = &plan(&[said(0, "nahi yeh nahi hoga", 0..120)], &levels, 0, 24.0, &names)[0];
        let g = t.moves.iter().find(|m| m.action == Action::HeadShake).expect("nahi shakes the head");
        assert!(t.accents.iter().all(|a| a.at < g.from || a.at >= g.to), "{t:?}");
        assert!(!t.accents.is_empty());
    }

    #[test]
    fn a_listener_holds_the_lean_across_a_short_pause() {
        let names = vec!["A".to_string(), "B".to_string()];
        let lines = [said(0, "main kal gaon", 0..40), said(0, "phir wapas aaunga", 50..90)];
        let leans = &plan(&lines, &[], 0, 24.0, &names)[1].leans;
        assert_eq!(leans.len(), 1, "{leans:?}");
        assert_eq!((leans[0].from, leans[0].to), (0, 90));
    }
}
