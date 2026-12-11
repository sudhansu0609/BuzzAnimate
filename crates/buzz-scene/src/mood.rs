//! **Moods and character traits** (user 2026-12-11): what a character's lip
//! sync, blinks and head movement are set to.
//!
//! These are the facts a document keeps: a character's layer folder holds its
//! [`CharacterTraits`] (its own way of moving, the baseline every mood works
//! from) and the [`MoodSpan`]s set on stretches of its frames. Turning them
//! into keys is `buzz_act::mood`'s job.

use serde::{Deserialize, Serialize};

/// A mood set on a stretch of a character's frames.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MoodSpan {
    /// The first frame the mood covers.
    pub from: u32,
    /// The frame after the last one it covers.
    pub to: u32,
    /// The mood's name (`buzz_act::mood::Mood::name`).
    pub mood: String,
    /// **The mouth as it was before any mood**: `(frame, chart frame)` at each
    /// change over `from..to`, starting with the one shown at `from`. Kept so a
    /// mood can be changed, or taken off, without losing the lip sync it reshaped.
    #[serde(default)]
    pub base_mouth: Vec<(u32, u32)>,
}

impl MoodSpan {
    pub fn covers(&self, frame: u32) -> bool {
        (self.from..self.to).contains(&frame)
    }
}

/// **A character's own way of moving**: the baseline every mood works from.
/// "Blinks a lot", "big mouth", "lively head" are set here once, kept with the
/// character, and a Sad or an Angry stretch changes things on top of them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CharacterTraits {
    /// How wide the mouth opens: 0.5 small and tight, 1 as drawn, 1.5 big.
    pub mouth_size: f64,
    /// The fewest frames a mouth shape is held: 1 snappy, 4 lazy.
    pub mouth_hold: u32,
    /// Seconds between blinks, on average.
    pub blink_every: f64,
    /// Frames each step of a blink takes: 1 quick, 2 normal, 3 slow.
    pub blink_speed: u32,
    /// The lids rest half shut: sleepy, droopy.
    pub droopy_lids: bool,
    /// How much the head and body move while talking: 0 still, 1 normal, 2 lively.
    pub head_moves: f64,
    /// The head's resting tilt to one side, in degrees.
    pub head_tilt: f64,
    /// How deep the breathing is: 0 none, 1 normal, 2 heavy.
    pub breath: f64,
    /// How fast the body moves: 0.5 slow, 1 normal, 2 fast.
    pub tempo: f64,
}

impl Default for CharacterTraits {
    fn default() -> Self {
        Self {
            mouth_size: 1.0,
            mouth_hold: 2,
            blink_every: 4.0,
            blink_speed: 2,
            droopy_lids: false,
            head_moves: 1.0,
            head_tilt: 0.0,
            breath: 1.0,
            tempo: 1.0,
        }
    }
}

impl CharacterTraits {
    /// Every value pulled into its sensible range.
    pub fn clamped(self) -> Self {
        Self {
            mouth_size: self.mouth_size.clamp(0.3, 2.0),
            mouth_hold: self.mouth_hold.clamp(1, 6),
            blink_every: self.blink_every.clamp(0.8, 20.0),
            blink_speed: self.blink_speed.clamp(1, 4),
            droopy_lids: self.droopy_lids,
            head_moves: self.head_moves.clamp(0.0, 3.0),
            head_tilt: self.head_tilt.clamp(-30.0, 30.0),
            breath: self.breath.clamp(0.0, 3.0),
            tempo: self.tempo.clamp(0.3, 3.0),
        }
    }
}

/// The spans after setting `mood` over `from..to`: what was there is cut back
/// or split round it, so no frame has two moods. A `None` mood only clears.
/// The new span's `base_mouth` is left empty for the caller to fill.
pub fn set_span(spans: &[MoodSpan], from: u32, to: u32, mood: Option<&str>) -> Vec<MoodSpan> {
    let mut out: Vec<MoodSpan> = Vec::new();
    for s in spans {
        if s.to <= from || s.from >= to {
            out.push(s.clone());
            continue;
        }
        if s.from < from {
            out.push(MoodSpan { from: s.from, to: from, mood: s.mood.clone(), base_mouth: cut(&s.base_mouth, s.from, from) });
        }
        if s.to > to {
            out.push(MoodSpan { from: to, to: s.to, mood: s.mood.clone(), base_mouth: cut(&s.base_mouth, to, s.to) });
        }
    }
    if let Some(mood) = mood
        && to > from
    {
        out.push(MoodSpan { from, to, mood: mood.to_string(), base_mouth: Vec::new() });
    }
    out.sort_by_key(|s| s.from);
    out
}

/// A track of `(frame, value)` changes cut to `from..to`: what shows at `from`
/// first, then the changes inside.
pub fn cut(track: &[(u32, u32)], from: u32, to: u32) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    if let Some(&(_, v)) = track.iter().rev().find(|(f, _)| *f <= from) {
        out.push((from, v));
    }
    out.extend(track.iter().copied().filter(|(f, _)| *f > from && *f < to));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_mood_cuts_the_old_ones_back() {
        let old = vec![MoodSpan { from: 0, to: 100, mood: "Sad".into(), base_mouth: vec![(0, 0), (10, 3), (60, 5)] }];
        let spans = set_span(&old, 40, 70, Some("Angry"));
        let moods: Vec<(u32, u32, &str)> = spans.iter().map(|s| (s.from, s.to, s.mood.as_str())).collect();
        assert_eq!(moods, vec![(0, 40, "Sad"), (40, 70, "Angry"), (70, 100, "Sad")]);
        assert_eq!(spans[0].base_mouth, vec![(0, 0), (10, 3)]);
        assert_eq!(spans[2].base_mouth, vec![(70, 5)], "the shape showing at the cut carries on");
        assert_eq!(set_span(&spans, 0, 100, None), Vec::new(), "Normal clears");
    }

    #[test]
    fn traits_round_trip_and_fill_in_missing_values() {
        let t: CharacterTraits = serde_json::from_str(r#"{"mouth_size":1.4}"#).unwrap();
        assert_eq!(t.mouth_size, 1.4);
        assert_eq!(t.blink_every, CharacterTraits::default().blink_every);
    }
}
