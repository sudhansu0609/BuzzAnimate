//! **Moods** (user 2026-12-11): "for the lip sync and head and eye movements I
//! can select different moods, and the mood selected, the lip sync or eye
//! movements are done accordingly. I can set some specific characteristics."
//!
//! A mood changes how a character's performance is made, not what was said:
//!
//! * **the mouth**: each shape opened wider or narrower ([`resize`]), and no
//!   shape held for less than the mood's hold, so a tired mouth is lazy and an
//!   angry one snaps; and the chart's own drawings for the mood when it has
//!   them ([`MoodMouths`], frames labelled `scared`, `scared talk`, `happy ai`);
//! * **the eyes**: how often the character blinks, how fast, and whether the
//!   lids rest half shut ([`blink_keys`]);
//! * **the head and body**: how much they move while talking, how deep the
//!   breathing is, how fast, and the head's lean ([`performance`]).
//!
//! Every mood works from the character's own [`CharacterTraits`] ([`style`]),
//! so a character who blinks a lot blinks even more when scared.

use buzz_audio::Viseme;
use buzz_scene::mood::CharacterTraits;
use buzz_scene::{Scene, SymbolId};

use crate::face::VisemeMap;
use crate::perform::{Action, Performance};

/// The moods a stretch of a character's frames can be set to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mood {
    Normal,
    Happy,
    Sad,
    Angry,
    Scared,
    Excited,
    Tired,
    Thinking,
    Whisper,
}

impl Mood {
    /// Every mood, in the order the menu lists them.
    pub const ALL: [Mood; 9] = [
        Mood::Normal,
        Mood::Happy,
        Mood::Sad,
        Mood::Angry,
        Mood::Scared,
        Mood::Excited,
        Mood::Tired,
        Mood::Thinking,
        Mood::Whisper,
    ];

    /// The name shown and stored.
    pub fn name(self) -> &'static str {
        match self {
            Mood::Normal => "Normal",
            Mood::Happy => "Happy",
            Mood::Sad => "Sad",
            Mood::Angry => "Angry",
            Mood::Scared => "Scared",
            Mood::Excited => "Excited",
            Mood::Tired => "Tired",
            Mood::Thinking => "Thinking",
            Mood::Whisper => "Whisper",
        }
    }

    /// The mood a stored name stands for (any case).
    pub fn from_name(name: &str) -> Option<Mood> {
        Mood::ALL.into_iter().find(|m| m.name().eq_ignore_ascii_case(name.trim()))
    }

    /// One line on what the mood does, for the menu.
    pub fn hint(self) -> &'static str {
        match self {
            Mood::Normal => "The character as it is: its own traits, no mood",
            Mood::Happy => "A bigger mouth, a livelier head with a slight lean, a little quicker",
            Mood::Sad => "A smaller, lazy mouth, slow blinks, droopy lids, a hanging head that hardly moves",
            Mood::Angry => "A big snapping mouth, staring eyes that seldom blink, a forceful head, heavy breathing",
            Mood::Scared => "A tight quick mouth, rapid blinks, fast shallow breathing and a jittery head",
            Mood::Excited => "A wide quick mouth, a bouncing head, fast breathing",
            Mood::Tired => "A small, very lazy mouth, slow heavy blinks, droopy lids, a slow drooping head",
            Mood::Thinking => "A smaller mouth, a head cocked to one side, slow and still",
            Mood::Whisper => "A very small mouth, a quiet head, soft breathing",
        }
    }
}

/// **Everything a performance in one mood is made with**: a character's
/// traits, changed by the mood.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoodStyle {
    pub mood: Mood,
    /// How wide the mouth opens (1 as drawn).
    pub mouth_size: f64,
    /// The fewest frames a mouth shape is held.
    pub mouth_hold: u32,
    /// Seconds between blinks, on average.
    pub blink_every: f64,
    /// Frames each step of a blink takes.
    pub blink_speed: u32,
    /// The lids rest half shut.
    pub droopy_lids: bool,
    /// How much the head and body move while talking.
    pub head_moves: f64,
    /// The head's lean, radians.
    pub head_tilt: f64,
    /// How deep the breathing is.
    pub breath: f64,
    /// How fast the body moves.
    pub tempo: f64,
}

/// **A character's traits in a mood.**
pub fn style(traits: &CharacterTraits, mood: Mood) -> MoodStyle {
    let t = traits.clamped();
    // (mouth size ×, hold +, blink interval ×, blink speed +, droopy, head ×, tilt + degrees, breath ×, tempo ×)
    let (size, hold, blink, blink_speed, droopy, head, tilt, breath, tempo): (f64, i32, f64, i32, bool, f64, f64, f64, f64) = match mood {
        Mood::Normal => (1.0, 0, 1.0, 0, false, 1.0, 0.0, 1.0, 1.0),
        Mood::Happy => (1.15, 0, 1.0, 0, false, 1.3, 6.0, 1.0, 1.1),
        Mood::Sad => (0.7, 1, 1.5, 1, true, 0.5, -8.0, 0.7, 0.7),
        Mood::Angry => (1.2, -1, 2.2, -1, false, 1.4, 0.0, 1.5, 1.3),
        Mood::Scared => (0.85, -1, 0.35, -1, false, 0.8, -3.0, 1.6, 1.8),
        Mood::Excited => (1.35, -1, 0.8, 0, false, 1.7, 4.0, 1.3, 1.5),
        Mood::Tired => (0.6, 2, 0.8, 2, true, 0.4, -5.0, 1.2, 0.5),
        Mood::Thinking => (0.85, 1, 1.3, 0, false, 0.6, 12.0, 0.8, 0.7),
        Mood::Whisper => (0.5, 0, 1.0, 0, false, 0.5, -3.0, 0.6, 0.9),
    };
    MoodStyle {
        mood,
        mouth_size: (t.mouth_size * size).clamp(0.3, 2.0),
        mouth_hold: (t.mouth_hold as i32 + hold).clamp(1, 6) as u32,
        blink_every: (t.blink_every * blink).clamp(0.5, 30.0),
        blink_speed: (t.blink_speed as i32 + blink_speed).clamp(1, 5) as u32,
        droopy_lids: t.droopy_lids || droopy,
        head_moves: (t.head_moves * head).clamp(0.0, 4.0),
        head_tilt: (t.head_tilt + tilt).clamp(-40.0, 40.0).to_radians(),
        breath: (t.breath * breath).clamp(0.0, 4.0),
        tempo: (t.tempo * tempo).clamp(0.2, 4.0),
    }
}

// -- the mouth ---------------------------------------------------------------------------------

/// **A mouth shape opened wider or narrower.** The closed shapes (rest, the
/// lips pressed for p/b/m, the lip under the teeth for f/v) stay as they are:
/// they are what makes speech readable. The open ones move one step along
/// small (U, WQ) < middling (Etc, L) < open (E, O) < wide (Ai) for every 0.25
/// the size is off 1, at most two steps.
pub fn resize(shape: Viseme, size: f64) -> Viseme {
    let steps = ((size - 1.0) / 0.25).trunc().clamp(-2.0, 2.0) as i32;
    let mut shape = shape;
    for _ in 0..steps.unsigned_abs() {
        shape = if steps > 0 { wider(shape) } else { narrower(shape) };
    }
    shape
}

fn wider(shape: Viseme) -> Viseme {
    match shape {
        Viseme::U => Viseme::O,
        Viseme::WQ => Viseme::U,
        Viseme::Etc => Viseme::E,
        Viseme::L => Viseme::E,
        Viseme::E => Viseme::Ai,
        Viseme::O => Viseme::Ai,
        other => other,
    }
}

fn narrower(shape: Viseme) -> Viseme {
    match shape {
        Viseme::Ai => Viseme::E,
        Viseme::E => Viseme::Etc,
        Viseme::O => Viseme::U,
        Viseme::L => Viseme::Etc,
        Viseme::U => Viseme::WQ,
        other => other,
    }
}

/// **A mouth track in a mood**: `(frame, shape)` at each change, ending at
/// `to`. Each shape resized, and every shape held at least the mood's hold
/// frames: a change that comes sooner waits until then, and is dropped when
/// the next one arrives first, so a lazy mouth skips the flickers and a
/// snappy one keeps them all.
pub fn reshape(track: &[(u32, Viseme)], to: u32, style: &MoodStyle) -> Vec<(u32, Viseme)> {
    let resized: Vec<(u32, Viseme)> = track.iter().map(|&(f, v)| (f, resize(v, style.mouth_size))).collect();
    let mut out: Vec<(u32, Viseme)> = Vec::new();
    for (i, &(f, v)) in resized.iter().enumerate() {
        let next = resized.get(i + 1).map_or(to.max(f + 1), |n| n.0);
        match out.last() {
            None => out.push((f, v)),
            Some(&(_, last)) if last == v => {}
            Some(&(start, _)) => {
                let at = f.max(start + style.mouth_hold);
                if at < next || (i + 1 == resized.len() && at < to.max(at + 1)) {
                    out.push((at, v));
                }
            }
        }
    }
    out
}

/// **The chart's own drawings for a mood**, found by the labels on its
/// frames: `scared` is the mouth at rest in that mood (a trembling scared
/// mouth, a smile), `scared talk` the one for every open shape that has none
/// of its own, and `scared ai`, `happy o`, `sad e`… one shape in that mood.
/// A frame drawn as a shape that keeps looping while shown plays for as long
/// as the mood holds it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MoodMouths {
    pub rest: Option<u32>,
    pub talk: Option<u32>,
    pub shapes: [Option<u32>; Viseme::COUNT as usize],
}

impl MoodMouths {
    pub fn is_empty(&self) -> bool {
        self.rest.is_none() && self.talk.is_none() && self.shapes.iter().all(Option::is_none)
    }
}

const SHAPES: [Viseme; 10] = [
    Viseme::Rest, Viseme::Ai, Viseme::E, Viseme::O, Viseme::U, Viseme::L, Viseme::WQ, Viseme::MBP, Viseme::FV, Viseme::Etc,
];

/// The frames of `chart` labelled for `mood`.
pub fn mood_mouths(scene: &Scene, chart: SymbolId, mood: Mood) -> MoodMouths {
    let mut out = MoodMouths::default();
    if mood == Mood::Normal {
        return out;
    }
    let Some(symbol) = scene.library().get(chart) else { return out };
    let wanted = mood.name().to_ascii_lowercase();
    for layer in symbol.layers.iter() {
        for key in layer.frames.keyframes() {
            let Some(label) = key.label.as_deref() else { continue };
            let words: Vec<String> = label.split_whitespace().map(str::to_ascii_lowercase).collect();
            if words.first() != Some(&wanted) {
                continue;
            }
            match words.get(1).map(String::as_str) {
                None | Some("rest") => out.rest = out.rest.or(Some(key.start)),
                Some("talk") => out.talk = out.talk.or(Some(key.start)),
                Some(shape) => {
                    if let Some(v) = SHAPES.iter().find(|v| v.label().eq_ignore_ascii_case(shape)) {
                        let slot = &mut out.shapes[v.frame() as usize];
                        *slot = slot.or(Some(key.start));
                    }
                }
            }
        }
    }
    out
}

/// The chart frame showing `shape` in a mood: the mood's own drawing when the
/// chart has one, else the chart's ordinary frame for it.
pub fn chart_frame(map: &VisemeMap, mouths: &MoodMouths, shape: Viseme) -> u32 {
    if let Some(own) = mouths.shapes[shape.frame() as usize] {
        return own;
    }
    if shape == Viseme::Rest {
        if let Some(rest) = mouths.rest {
            return rest;
        }
    } else if !matches!(shape, Viseme::MBP | Viseme::FV)
        && let Some(talk) = mouths.talk
    {
        return talk;
    }
    map[shape.frame() as usize]
}

// -- the eyes ----------------------------------------------------------------------------------

/// **Blink keys over `from..to`** for a lid chart's `[open, half, shut]`
/// frames: about one blink every `blink_every` seconds (seeded by `seed`, so
/// a character blinks the same way every time it is made), each step held
/// `blink_speed` frames. Droopy lids rest half shut and blink from there.
pub fn blink_keys(seed: &str, from: u32, to: u32, fps: f64, style: &MoodStyle, lids: [u32; 3]) -> Vec<(u32, u32)> {
    let rest = if style.droopy_lids { lids[1] } else { lids[0] };
    let mut keys = vec![(from, rest)];
    let mut state: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in seed.bytes().chain(from.to_le_bytes()) {
        state = (state ^ byte as u64).wrapping_mul(0x0100_0000_01b3);
    }
    let mut next = move || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) as f64 / u64::MAX as f64
    };
    let fps = fps.max(1.0);
    let step = style.blink_speed.max(1);
    // Half, shut, half, open: or, from droopy lids, shut and back.
    let steps: &[u32] = if style.droopy_lids { &[lids[2], rest] } else { &[lids[1], lids[2], lids[1], rest] };
    let length = step * steps.len() as u32;
    let mut at = from as f64 + fps * style.blink_every * (0.3 + 0.7 * next());
    while (at as u32) + length < to {
        let start = at as u32;
        for (i, &lid) in steps.iter().enumerate() {
            keys.push((start + step * i as u32, lid));
        }
        at += (fps * style.blink_every * (0.6 + 0.8 * next())).max(length as f64 + 2.0);
    }
    keys.dedup_by_key(|k| k.0);
    keys
}

// -- the head and body -------------------------------------------------------------------------

/// **The body's performance in a mood** over `frames`: talking, or breathing
/// between lines.
pub fn performance(style: &MoodStyle, talking: bool, frames: std::ops::Range<u32>) -> Performance {
    let action = if talking { Action::Talk } else { Action::Idle };
    Performance {
        action,
        frames,
        amount: if talking { style.head_moves } else { 0.9 * style.breath },
        tempo: style.tempo,
        distance: 0.0,
        step: if talking { 2 } else { 4 },
        head_tilt: style.head_tilt,
    }
}

/// **When the character is talking** in a mouth track: the stretches of
/// open shapes, lines a breath apart (8 frames) run together, padded by two
/// frames each side, inside `from..to`.
pub fn talking_spans(track: &[(u32, Viseme)], from: u32, to: u32) -> Vec<std::ops::Range<u32>> {
    let mut spans: Vec<std::ops::Range<u32>> = Vec::new();
    for (i, &(f, v)) in track.iter().enumerate() {
        if v == Viseme::Rest {
            continue;
        }
        let end = track.get(i + 1).map_or(to, |n| n.0);
        let s = f.saturating_sub(2).max(from)..(end + 2).min(to);
        match spans.last_mut() {
            Some(last) if s.start <= last.end + 8 => last.end = last.end.max(s.end),
            _ => spans.push(s),
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mood_is_found_by_its_name() {
        for m in Mood::ALL {
            assert_eq!(Mood::from_name(m.name()), Some(m));
            assert_eq!(Mood::from_name(&m.name().to_lowercase()), Some(m));
        }
        assert_eq!(Mood::from_name("Grumpy"), None);
    }

    /// The character's traits are where a mood starts from: a character who
    /// blinks a lot blinks more still when scared, and its mood only ever
    /// changes it within the sensible range.
    #[test]
    fn a_mood_works_from_the_characters_traits() {
        let plain = CharacterTraits::default();
        let blinky = CharacterTraits { blink_every: 2.0, ..plain };
        assert_eq!(style(&plain, Mood::Normal).blink_every, plain.blink_every);
        assert!(style(&blinky, Mood::Scared).blink_every < style(&plain, Mood::Scared).blink_every);
        assert!(style(&plain, Mood::Scared).blink_every < style(&plain, Mood::Normal).blink_every, "scared blinks more");
        assert!(style(&plain, Mood::Angry).blink_every > style(&plain, Mood::Normal).blink_every, "angry stares");
        assert!(style(&plain, Mood::Sad).droopy_lids && !style(&plain, Mood::Happy).droopy_lids);
        assert!(style(&plain, Mood::Sad).head_moves < style(&plain, Mood::Excited).head_moves);
        assert!(style(&plain, Mood::Thinking).head_tilt.abs() > 0.1);
    }

    #[test]
    fn a_smaller_mouth_narrows_the_open_shapes_and_keeps_the_closed_ones() {
        assert_eq!(resize(Viseme::Ai, 0.7), Viseme::E);
        assert_eq!(resize(Viseme::Ai, 0.5), Viseme::Etc);
        assert_eq!(resize(Viseme::O, 0.7), Viseme::U);
        assert_eq!(resize(Viseme::U, 1.3), Viseme::O);
        assert_eq!(resize(Viseme::E, 1.3), Viseme::Ai);
        for closed in [Viseme::Rest, Viseme::MBP, Viseme::FV] {
            assert_eq!(resize(closed, 0.5), closed);
            assert_eq!(resize(closed, 1.5), closed);
        }
        assert_eq!(resize(Viseme::Ai, 1.0), Viseme::Ai);
    }

    #[test]
    fn a_lazy_mouth_skips_the_flickers_a_snappy_one_keeps() {
        let track = vec![(0, Viseme::Rest), (10, Viseme::Ai), (11, Viseme::E), (12, Viseme::O), (20, Viseme::Rest)];
        let snappy = MoodStyle { mouth_hold: 1, ..style(&CharacterTraits::default(), Mood::Normal) };
        let lazy = MoodStyle { mouth_hold: 3, ..snappy };
        assert_eq!(reshape(&track, 30, &snappy), track);
        // E comes a frame after Ai and is gone before Ai has been held three:
        // dropped. O waits till Ai has had its three frames.
        assert_eq!(reshape(&track, 30, &lazy), vec![(0, Viseme::Rest), (10, Viseme::Ai), (13, Viseme::O), (20, Viseme::Rest)]);
    }

    #[test]
    fn blinks_follow_the_moods_rate_speed_and_lids() {
        let lids = [0, 1, 2];
        let normal = style(&CharacterTraits::default(), Mood::Normal);
        let scared = style(&CharacterTraits::default(), Mood::Scared);
        let tired = style(&CharacterTraits::default(), Mood::Tired);
        let shut = |keys: &[(u32, u32)]| keys.iter().filter(|k| k.1 == 2).count();
        let n = blink_keys("Raju", 0, 24 * 60, 24.0, &normal, lids);
        let s = blink_keys("Raju", 0, 24 * 60, 24.0, &scared, lids);
        assert!(shut(&s) > shut(&n) * 2, "scared blinks far more often: {} against {}", shut(&s), shut(&n));
        let t = blink_keys("Raju", 0, 24 * 60, 24.0, &tired, lids);
        assert_eq!(t[0], (0, 1), "tired lids rest half shut");
        assert!(t.iter().all(|k| k.1 != 0), "and never open wide");
        // Each blink of a tired character is held longer than a normal one.
        let held = |keys: &[(u32, u32)]| keys.windows(2).find(|w| w[0].1 == 2).map(|w| w[1].0 - w[0].0).unwrap();
        assert!(held(&t) > held(&n));
        assert_eq!(n, blink_keys("Raju", 0, 24 * 60, 24.0, &normal, lids), "the same every time");
    }

    #[test]
    fn talking_runs_over_the_open_shapes_and_bridges_breaths() {
        let track = vec![(0, Viseme::Rest), (10, Viseme::Ai), (20, Viseme::Rest), (24, Viseme::E), (30, Viseme::Rest), (60, Viseme::O), (70, Viseme::Rest)];
        assert_eq!(talking_spans(&track, 0, 100), vec![8..32, 58..72]);
    }
}
