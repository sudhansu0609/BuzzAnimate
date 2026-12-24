//! Symbols and the library.
//!
//! # What a symbol is
//!
//! A symbol is reusable artwork with **its own timeline**, stored once in the
//! library and placed on the stage as any number of *instances*. Editing the
//! symbol updates every instance — that is the whole point, and it is what
//! makes an Animate document a fraction of the size of its rendered output.
//!
//! Animate has three kinds, and the difference is entirely about how their
//! timelines behave:
//!
//! | Kind | Timeline behaviour |
//! |---|---|
//! | [`SymbolKind::Graphic`] | Locked to the parent's. Scrubbing the parent scrubs it. |
//! | [`SymbolKind::MovieClip`] | Independent. On the authoring stage it shows only its first frame. |
//! | [`SymbolKind::Button`] | Four fixed frames: Up, Over, Down, Hit. |
//!
//! Getting the Graphic/MovieClip distinction wrong is immediately obvious to a
//! user: scrubbing the timeline would either animate nothing or animate
//! everything.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use buzz_geom::Rect;
use peniko::Color;
use serde::{Deserialize, Serialize};

use crate::layer::LayerStack;
use crate::object::Object;

/// Stable identity for a library symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SymbolId(pub u64);

/// The three symbol kinds Animate offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SymbolKind {
    /// Timeline locked to the parent's.
    #[default]
    Graphic,
    /// Independent timeline; shows its first frame while authoring.
    MovieClip,
    /// Up / Over / Down / Hit.
    Button,
}

impl SymbolKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Graphic => "Graphic",
            Self::MovieClip => "Movie Clip",
            Self::Button => "Button",
        }
    }

    /// Does this symbol's timeline advance with the parent's playhead?
    ///
    /// Only graphics do. A movie clip runs independently, and Animate shows
    /// just its first frame while you author.
    pub fn follows_parent_timeline(self) -> bool {
        matches!(self, Self::Graphic)
    }

    /// Button frame names, in order.
    pub const BUTTON_FRAMES: [&'static str; 4] = ["Up", "Over", "Down", "Hit"];
}

/// How a graphic instance plays its timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LoopMode {
    /// Repeat from the start. Animate's default.
    #[default]
    Loop,
    /// Play once and hold the last frame.
    PlayOnce,
    /// Freeze on a single frame.
    SingleFrame,
    /// Play backwards from the first frame once and hold frame 1. Animate's
    /// "Play Graphic in Reverse Once".
    PlayOnceReverse,
    /// Play backwards from the first frame, wrapping round to the last.
    /// Animate's "Loop Reverse".
    LoopReverse,
    /// **Keep looping while shown** (user 2026-12-11): plays round and round
    /// from the moment the frame holding it is shown, even when what holds it
    /// is frozen on that one frame. A shape of a mouth chart made of several
    /// frames (a scared mouth growing and shrinking) loops for as long as the
    /// lip sync holds that shape. Not one of Animate's: it saves as `loop`.
    LoopWhileShown,
}

impl LoopMode {
    /// Every mode, in the order Animate's Looping section lists them.
    pub const ALL: [Self; 6] = [
        Self::Loop,
        Self::PlayOnce,
        Self::SingleFrame,
        Self::PlayOnceReverse,
        Self::LoopReverse,
        Self::LoopWhileShown,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Loop => "Loop",
            Self::PlayOnce => "Play Once",
            Self::SingleFrame => "Single Frame",
            Self::PlayOnceReverse => "Play Once Reverse",
            Self::LoopReverse => "Loop Reverse",
            Self::LoopWhileShown => "Loop While Shown",
        }
    }

    /// The name Animate writes in XFL (`loop="play once reverse"`) and JSFL's
    /// `symbolInstance.loop` reads and sets.
    pub fn animate_name(self) -> &'static str {
        match self {
            Self::Loop => "loop",
            Self::PlayOnce => "play once",
            Self::SingleFrame => "single frame",
            Self::PlayOnceReverse => "play once reverse",
            Self::LoopReverse => "loop reverse",
            Self::LoopWhileShown => "loop",
        }
    }

    /// The mode Animate's name stands for; `None` for a name it does not use.
    pub fn from_animate_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.animate_name() == name)
    }
}

/// Animate's per-instance colour effect.
///
/// Stored as multiply-then-add per channel, which is exactly what Animate's
/// Advanced colour effect exposes and what Tint, Alpha and Brightness reduce
/// to. Keeping one representation means tweening a colour effect is just
/// interpolating six numbers.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ColorTransform {
    pub multiply: [f32; 4],
    /// Added afterwards, in 0..1 units.
    pub add: [f32; 4],
}

impl Default for ColorTransform {
    fn default() -> Self {
        Self {
            multiply: [1.0; 4],
            add: [0.0; 4],
        }
    }
}

impl ColorTransform {
    pub fn is_identity(&self) -> bool {
        self.multiply == [1.0; 4] && self.add == [0.0; 4]
    }

    /// Animate's Alpha effect.
    pub fn alpha(amount: f32) -> Self {
        Self {
            multiply: [1.0, 1.0, 1.0, amount.clamp(0.0, 1.0)],
            add: [0.0; 4],
        }
    }

    /// Animate's Tint: blend towards `color` by `amount`.
    pub fn tint(color: Color, amount: f32) -> Self {
        let a = amount.clamp(0.0, 1.0);
        let [r, g, b, _] = color.to_rgba8().to_u8_array();
        Self {
            multiply: [1.0 - a, 1.0 - a, 1.0 - a, 1.0],
            add: [
                r as f32 / 255.0 * a,
                g as f32 / 255.0 * a,
                b as f32 / 255.0 * a,
                0.0,
            ],
        }
    }

    /// Animate's Brightness, from -1 (black) to 1 (white).
    pub fn brightness(amount: f32) -> Self {
        let a = amount.clamp(-1.0, 1.0);
        if a >= 0.0 {
            Self {
                multiply: [1.0 - a, 1.0 - a, 1.0 - a, 1.0],
                add: [a, a, a, 0.0],
            }
        } else {
            Self {
                multiply: [1.0 + a, 1.0 + a, 1.0 + a, 1.0],
                add: [0.0; 4],
            }
        }
    }

    /// This transform with its colour part replaced by Brightness `amount`,
    /// its alpha kept — so a layer's brightness and opacity can be set
    /// separately on the same keyframe.
    pub fn with_brightness(&self, amount: f32) -> Self {
        let mut out = Self::brightness(amount);
        out.multiply[3] = self.multiply[3];
        out.add[3] = self.add[3];
        out
    }

    /// The Brightness this transform's colour part amounts to, -1..=1; 0 for a
    /// colour part that is not a brightness.
    pub fn brightness_part(&self) -> f32 {
        if self.add[0] > 0.0 && self.add[0] == self.add[1] && self.add[1] == self.add[2] {
            self.add[0]
        } else if self.add[..3] == [0.0; 3] {
            self.multiply[0] - 1.0
        } else {
            0.0
        }
    }

    /// Apply to a colour.
    pub fn apply(&self, color: Color) -> Color {
        let [r, g, b, a] = color.to_rgba8().to_u8_array();
        let ch =
            |v: u8, i: usize| ((v as f32 / 255.0) * self.multiply[i] + self.add[i]).clamp(0.0, 1.0);
        Color::from_rgba8(
            (ch(r, 0) * 255.0).round() as u8,
            (ch(g, 1) * 255.0).round() as u8,
            (ch(b, 2) * 255.0).round() as u8,
            (ch(a, 3) * 255.0).round() as u8,
        )
    }

    /// Apply `self` first, then `outer`, as a single transform.
    ///
    /// Nested symbols each carry an effect, so a tinted symbol inside a faded
    /// one needs both. Composing into one transform keeps the renderer's
    /// recursion carrying a value rather than a chain of closures.
    pub fn compose(&self, outer: &Self) -> Self {
        let mut multiply = [0.0; 4];
        let mut add = [0.0; 4];
        for i in 0..4 {
            multiply[i] = self.multiply[i] * outer.multiply[i];
            add[i] = self.add[i] * outer.multiply[i] + outer.add[i];
        }
        Self { multiply, add }
    }

    /// Interpolate, for tweening a colour effect.
    pub fn lerp(&self, other: &Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        let mut multiply = [0.0; 4];
        let mut add = [0.0; 4];
        for i in 0..4 {
            multiply[i] = mix(self.multiply[i], other.multiply[i]);
            add[i] = mix(self.add[i], other.add[i]);
        }
        Self { multiply, add }
    }
}

/// Animate's named colour effects.
///
/// # Why this is derived rather than stored
///
/// The document keeps only the multiply/add pair, because that is what a tween
/// interpolates and what nesting composes — a stored *name* would have to be
/// kept in step with a transform that tweening changes every frame, and the
/// two would eventually disagree. The Properties panel needs the name back, so
/// the mapping is inverted here, next to the constructors it inverts, and
/// tested against them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColorEffect {
    None,
    /// -1 is black, 1 is white.
    Brightness(f32),
    Tint {
        color: Color,
        amount: f32,
    },
    Alpha(f32),
    /// A transform none of the named effects produces — the result of nesting,
    /// of a tween part way through, or of an imported file.
    Advanced,
}

impl ColorEffect {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Brightness(_) => "Brightness",
            Self::Tint { .. } => "Tint",
            Self::Alpha(_) => "Alpha",
            Self::Advanced => "Advanced",
        }
    }

    /// Name the effect a transform represents.
    ///
    /// Positive brightness and a white tint are the *same* transform, so they
    /// cannot be told apart; this reports Brightness, being the simpler of the
    /// two. Applying either gives an identical picture, so nothing is lost.
    pub fn from_transform(t: &ColorTransform) -> Self {
        if t.is_identity() {
            return Self::None;
        }
        let [mr, mg, mb, ma] = t.multiply;
        let [ar, ag, ab, aa] = t.add;
        // Generous, because these values arrive from f32 interpolation.
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        let rgb_add_is = |v: f32| near(ar, v) && near(ag, v) && near(ab, v);

        // Alpha leaves the colour alone and scales only opacity.
        if near(mr, 1.0) && near(mg, 1.0) && near(mb, 1.0) && rgb_add_is(0.0) && near(aa, 0.0) {
            return Self::Alpha(ma);
        }

        // The three colour effects all leave alpha untouched and scale the
        // three colour channels by the same factor.
        if !near(ma, 1.0) || !near(aa, 0.0) || !near(mr, mg) || !near(mg, mb) {
            return Self::Advanced;
        }
        let amount = 1.0 - mr;
        if near(amount, 0.0) {
            // No scaling, but a non-zero addition: not a named effect.
            return Self::Advanced;
        }

        if rgb_add_is(0.0) {
            return Self::Brightness(-amount);
        }
        if rgb_add_is(amount) {
            return Self::Brightness(amount);
        }

        // What is left is a blend towards some colour; recovering it is the
        // addition divided back out by the blend amount.
        let channel = |v: f32| ((v / amount).clamp(0.0, 1.0) * 255.0).round() as u8;
        Self::Tint {
            color: Color::from_rgba8(channel(ar), channel(ag), channel(ab), 255),
            amount,
        }
    }

    /// The transform this effect produces.
    ///
    /// `None` for [`ColorEffect::Advanced`], which by definition cannot be
    /// rebuilt from a name — the caller keeps whatever is already stored.
    pub fn to_transform(self) -> Option<ColorTransform> {
        match self {
            Self::None => Some(ColorTransform::default()),
            Self::Brightness(a) => Some(ColorTransform::brightness(a)),
            Self::Tint { color, amount } => Some(ColorTransform::tint(color, amount)),
            Self::Alpha(a) => Some(ColorTransform::alpha(a)),
            Self::Advanced => None,
        }
    }
}

/// A placed instance of a library symbol.
#[derive(Debug, Clone, PartialEq)]
pub struct SymbolInstance {
    pub symbol: SymbolId,
    /// Which frame of the symbol's timeline the instance starts on.
    pub first_frame: u32,
    /// **The frame it plays to**, Animate's Last under Looping: playing stops
    /// or starts again there instead of at the symbol's end. Before the first
    /// frame, it plays round past the end to it. `None`, or a frame the symbol
    /// has not got, plays the whole symbol.
    pub last_frame: Option<u32>,
    pub loop_mode: LoopMode,
    pub color: ColorTransform,
    /// **Lock this instance's playhead to the root timeline's frame number.**
    ///
    /// Off (the default), the instance plays as Animate's do — a graphic runs
    /// from where it was placed, a movie clip on its own timeline. On, it and
    /// everything nested inside it show the *root* frame the stage is on, so a
    /// character placed on the root reads frame 42 when the stage is on frame
    /// 42, and so does the head symbol inside it, and the mouth inside that.
    /// That is what makes a lip sync generated against the root dialogue line
    /// up wherever the mouth actually lives. Toggle it off to key the character
    /// by hand instead.
    pub sync_to_root: bool,
    /// **What this copy is placed as**, when that is not what its symbol is in
    /// the library: Animate keeps Graphic / Movie Clip / Button on every
    /// instance (2026-12-24: a movie clip symbol placed as a graphic stood
    /// frozen here and walked there). `None` is the ordinary case, the
    /// symbol's own type. Read through [`Self::kind_in`].
    pub placed_as: Option<SymbolKind>,
}

impl SymbolInstance {
    /// How this copy behaves, given the symbol it shows.
    pub fn kind_in(&self, symbol: &Symbol) -> SymbolKind {
        self.placed_as.unwrap_or(symbol.kind)
    }

    /// Place this copy as `kind`, whatever its symbol is in the library.
    pub fn place_as(&mut self, kind: SymbolKind, symbol_kind: SymbolKind) {
        self.placed_as = (kind != symbol_kind).then_some(kind);
    }

    pub fn new(symbol: SymbolId) -> Self {
        Self {
            symbol,
            first_frame: 0,
            last_frame: None,
            loop_mode: LoopMode::Loop,
            color: ColorTransform::default(),
            sync_to_root: false,
            placed_as: None,
        }
    }

    /// Which frame of the symbol to show, given the parent's frame.
    ///
    /// `kind` is the symbol's own; what this copy is placed as wins over it.
    /// `elapsed` is how many frames the instance has been on stage.
    pub fn resolve_frame(&self, kind: SymbolKind, elapsed: u32, symbol_length: u32) -> u32 {
        let kind = self.placed_as.unwrap_or(kind);
        let length = symbol_length.max(1);

        if !kind.follows_parent_timeline() {
            // A movie clip runs on its own timeline, so while authoring
            // Animate shows its first frame and nothing else.
            return self.first_frame.min(length - 1);
        }

        if let Some(step) = self.step_in_range(elapsed, length) {
            let first = self.first_frame % length;
            return if self.plays_backwards() { (first + length - step) % length } else { (first + step) % length };
        }

        match self.loop_mode {
            LoopMode::SingleFrame => self.first_frame.min(length - 1),
            LoopMode::Loop | LoopMode::LoopWhileShown => (self.first_frame + elapsed) % length,
            LoopMode::PlayOnce => (self.first_frame + elapsed).min(length - 1),
            LoopMode::PlayOnceReverse => self.first_frame.min(length - 1).saturating_sub(elapsed),
            LoopMode::LoopReverse => (self.first_frame % length + length - elapsed % length) % length,
        }
    }

    fn plays_backwards(&self) -> bool {
        matches!(self.loop_mode, LoopMode::LoopReverse | LoopMode::PlayOnceReverse)
    }

    /// How many frames past its first it is after `elapsed`, when it plays to
    /// a last frame of its own (measured in Animate 2023, 2026-12-24).
    fn step_in_range(&self, elapsed: u32, length: u32) -> Option<u32> {
        let last = self.last_frame.filter(|&l| l < length && self.loop_mode != LoopMode::SingleFrame)?;
        let first = self.first_frame % length;
        let (from, to) = if self.plays_backwards() { (last, first) } else { (first, last) };
        let frames = (to + length - from) % length + 1;
        Some(match self.loop_mode {
            LoopMode::PlayOnce | LoopMode::PlayOnceReverse => elapsed.min(frames - 1),
            _ => elapsed % frames,
        })
    }

    /// Is it locked to the root's frame? Not a loop that plays while shown,
    /// which keeps its own clock whatever the stage does.
    pub fn follows_root(&self, kind: SymbolKind) -> bool {
        let kind = self.placed_as.unwrap_or(kind);
        self.sync_to_root && !(self.loop_mode == LoopMode::LoopWhileShown && kind.follows_parent_timeline())
    }

    /// **The frame this instance is showing**, as the stage draws it: the
    /// root's when it is synced to the root, else counted from where it was
    /// placed. What every tool that asks "which frame is it on" must use;
    /// [`Self::resolve_frame`] alone leaves the sync out, so a character synced
    /// to the root opened on frame 1 (user 2026-12-20).
    pub fn frame_shown(&self, kind: SymbolKind, stage_frame: u32, elapsed: u32, symbol_length: u32) -> u32 {
        if self.follows_root(kind) {
            self.resolve_to_root(stage_frame, symbol_length)
        } else {
            self.resolve_frame(kind, elapsed, symbol_length)
        }
    }

    /// **The first frame that makes this instance show `target`** after it has
    /// been on stage `elapsed` frames — [`Self::resolve_frame`] run backwards,
    /// for each looping mode. What "match the frame number" sets, so a head
    /// inside a body shows the body's frame 240 on the body's frame 240.
    pub fn first_frame_showing(&self, target: u32, elapsed: u32, symbol_length: u32) -> u32 {
        let length = symbol_length.max(1);
        let target = target.min(length - 1);
        match self.loop_mode {
            LoopMode::SingleFrame => target,
            LoopMode::Loop | LoopMode::LoopWhileShown if elapsed <= target => target - elapsed,
            LoopMode::Loop | LoopMode::LoopWhileShown => (target + length - elapsed % length) % length,
            LoopMode::PlayOnce => target.saturating_sub(elapsed),
            LoopMode::PlayOnceReverse => (target + elapsed).min(length - 1),
            LoopMode::LoopReverse => (target + elapsed) % length,
        }
    }

    /// The frame to show when locked to the root timeline — the root's own
    /// frame number, clamped or looped into the symbol's own length. This is
    /// what [`Self::sync_to_root`] resolves to, at every level: a character and
    /// everything inside it read the frame the stage is on, ignoring where the
    /// instance was placed (`first_frame` and `elapsed` do not enter into it).
    /// `SingleFrame` still holds one frame, for a symbol used as a still.
    pub fn resolve_to_root(&self, root_frame: u32, symbol_length: u32) -> u32 {
        let length = symbol_length.max(1);
        match self.loop_mode {
            LoopMode::SingleFrame => self.first_frame.min(length - 1),
            LoopMode::Loop | LoopMode::LoopWhileShown => root_frame % length,
            LoopMode::PlayOnce => root_frame.min(length - 1),
            // Backwards from the symbol's last frame as the stage moves on.
            LoopMode::PlayOnceReverse => (length - 1).saturating_sub(root_frame),
            LoopMode::LoopReverse => length - 1 - root_frame % length,
        }
    }
}

/// A library symbol.
#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    pub id: SymbolId,
    pub name: String,
    pub kind: SymbolKind,
    /// Library folder, `/`-separated. `None` means the library root.
    pub folder: Option<String>,
    /// The symbol's own layers and frames.
    pub layers: LayerStack,
    /// Registration point, which instance transforms are relative to.
    pub registration: buzz_geom::Point,
    /// Semantic tags describing this symbol (character, prop, view, etc.).
    pub tags: Vec<String>,
    /// **The other symbols included in this symbol's set.**
    ///
    /// A set is a group of sibling library symbols — `Raju_idle`, `Raju_wave`,
    /// `Raju_sit` — that an instance of any one of them can switch between
    /// from Properties, keyed at the playhead. The symbol holding this list is
    /// the set's *owner*; the listed ones are its *members*. Each keeps its own
    /// timeline from frame 0; nothing is nested. Empty for a symbol with no
    /// set. See [`Library::symbol_set`].
    pub set: Vec<SymbolId>,
    /// **A pose's own first drawing, kept when it is first changed** (user
    /// 2026-12-11: "an option to reset it to default or make the changes new
    /// normal with some memory of past 2-3 poses"). `None` until the pose is
    /// saved over; then the layers as the pose first came, which Reset puts
    /// back. Never dropped by later saves.
    pub pose_default: Option<LayerStack>,
    /// The pose's layers before each of its last few saves, the most recent
    /// first, at most [`POSE_HISTORY`] of them.
    pub pose_history: Vec<LayerStack>,
}

/// How many earlier versions of a pose are kept besides its default.
pub const POSE_HISTORY: usize = 3;

impl Symbol {
    pub fn new(id: SymbolId, name: impl Into<String>, kind: SymbolKind) -> Self {
        Self {
            id,
            name: name.into(),
            kind,
            folder: None,
            layers: LayerStack::new(),
            registration: buzz_geom::Point::ORIGIN,
            tags: Vec::new(),
            set: Vec::new(),
            pose_default: None,
            pose_history: Vec::new(),
        }
    }

    /// Frames in this symbol's timeline.
    pub fn length(&self) -> u32 {
        self.layers.frame_count()
    }

    /// Does this symbol hold animation, rather than a single still drawing?
    ///
    /// A movie clip runs a timeline of its own, so it counts as animated
    /// whatever it holds. Any other symbol is animated when one of its layers
    /// carries more than one keyframe — a second drawing, or the two ends of a
    /// tween. A single keyframe held for a hundred frames is still a still.
    pub fn is_animated(&self) -> bool {
        self.kind == SymbolKind::MovieClip || self.layers.iter().any(|l| l.keyframe_count() > 1)
    }

    /// Artwork shown at `frame`, in paint order.
    pub fn objects_at(&self, frame: u32) -> Vec<&Arc<Object>> {
        self.layers
            .drawable_at(frame)
            .flat_map(|l| l.objects_at(frame).iter())
            .collect()
    }

    /// Bounds of everything in the symbol, across all frames.
    pub fn bounds(&self) -> Option<Rect> {
        self.layers
            .iter()
            .filter_map(|l| l.bounds())
            .reduce(|a, b| a.union(b))
    }

    /// Full library path, e.g. `characters/hero`.
    pub fn path(&self) -> String {
        match &self.folder {
            Some(f) if !f.is_empty() => format!("{f}/{}", self.name),
            _ => self.name.clone(),
        }
    }
}

/// The **name stem** Swap… compares ([`Library::similar_symbols`]): the name
/// lowercased, with trailing digits, " copy N", " (fN)" and the separators
/// `_ - .` (and spaces) stripped off the end, repeatedly. "Head_02 copy 3" and
/// "head (f12)" both give "head".
pub fn name_stem(name: &str) -> String {
    let mut s = name.to_lowercase();
    loop {
        let before = s.len();
        let trimmed = s
            .trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '_' | '-' | '.' | ' '))
            .len();
        s.truncate(trimmed);
        // " (fN)" — after the digits, a "(f" … ")" tail.
        if let Some(open) = s.rfind("(f") {
            let tail = &s[open + 2..];
            if tail.ends_with(')') && tail[..tail.len() - 1].chars().all(|c| c.is_ascii_digit()) {
                s.truncate(open);
            }
        }
        if s.ends_with(" copy") {
            let cut = s.len() - "copy".len();
            s.truncate(cut);
        }
        if s.len() == before {
            return s;
        }
    }
}

/// Name tokens that say what part a symbol is. Swap… ranks these above
/// character names, and two role-named symbols must share one to match.
pub const ROLE_TOKENS: &[&str] = &[
    "head", "face", "hand", "arm", "leg", "foot", "body", "torso", "eye", "mouth", "hair",
    "back", "palm",
];

/// A symbol name's **tokens**, as Swap… compares them
/// ([`Library::similar_symbols`]): split on `_ - .` and spaces, at camelCase
/// boundaries and at letter/digit boundaries, lowercased, with pure numbers
/// and "copy" dropped. "Police3Head34th1 copy 2" gives police, head, th.
pub fn name_tokens(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut pieces: Vec<String> = Vec::new();
    let mut current = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if matches!(c, '_' | '-' | '.') || c.is_whitespace() || !c.is_alphanumeric() {
            if !current.is_empty() {
                pieces.push(std::mem::take(&mut current));
            }
            continue;
        }
        if let Some(prev) = current.chars().last() {
            let next = chars.get(i + 1).copied();
            let boundary = (prev.is_ascii_digit() != c.is_ascii_digit())
                || (prev.is_lowercase() && c.is_uppercase())
                || (prev.is_uppercase()
                    && c.is_uppercase()
                    && next.is_some_and(|n| n.is_lowercase()));
            if boundary {
                pieces.push(std::mem::take(&mut current));
            }
        }
        current.push(c);
    }
    if !current.is_empty() {
        pieces.push(current);
    }
    let mut out: Vec<String> = Vec::new();
    for p in pieces {
        let p = p.to_lowercase();
        if p.chars().all(|c| c.is_ascii_digit()) || p == "copy" || out.contains(&p) {
            continue;
        }
        out.push(p);
    }
    out
}

/// The document's library.
///
/// Folders are stored as paths on the symbols themselves plus an explicit
/// folder set, so an empty folder survives — Animate lets you make a folder
/// before putting anything in it, and losing it on save would be surprising.
/// # Why the maps are behind `Arc`
///
/// Cloning a [`crate::Scene`] happens constantly — every `Document::edit`
/// snapshots for undo, and several panels wrap their draw in an `edit` each
/// frame. If `symbols` were an inline `BTreeMap`, each of those clones would
/// allocate one tree node per symbol; on an imported document with thousands of
/// symbols that is a per-frame cost large enough to freeze the window. Behind an
/// `Arc`, cloning the `Library` is a pointer copy, and the tree is forked once —
/// via [`Arc::make_mut`] — only when it is actually mutated, exactly as
/// [`crate::LayerStack`] does. **Editing one symbol still changes only that
/// symbol's `Arc` address** (the inner `Arc<Symbol>` values are pointer-copied
/// when the map forks), so the pointer-identity caches keyed on it — thumbnails,
/// the lighting and filter caches — stay correct.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Library {
    symbols: Arc<BTreeMap<SymbolId, Arc<Symbol>>>,
    folders: Arc<BTreeSet<String>>,
    /// What Swap… compares, built once per symbol map (see
    /// [`Library::similar_symbols`]). Derived; never part of equality.
    similar_memo: SimilarMemo,
}

/// The per-library table [`Library::similar_symbols`] reads: every name's
/// tokens, how many names hold each token, folder sizes, and which symbols are
/// whole characters.
#[derive(Debug, Default)]
struct SimilarIndex {
    tokens: std::collections::HashMap<SymbolId, std::collections::HashSet<String>>,
    frequency: std::collections::HashMap<String, usize>,
    folder_size: std::collections::HashMap<String, usize>,
    characters: std::collections::HashSet<SymbolId>,
}

/// The memo behind [`SimilarIndex`], keyed on the symbol map it was built from.
/// It holds a `Weak` to that map, so the address cannot be reused by a later
/// map while the entry lives, and a library edit (which forks the map) misses.
/// Clones share it (a pointer copy, as the library's own maps are); it never
/// takes part in equality.
type SimilarSlot = Option<(std::sync::Weak<BTreeMap<SymbolId, Arc<Symbol>>>, Arc<SimilarIndex>)>;

#[derive(Clone, Default)]
struct SimilarMemo(Arc<std::sync::Mutex<SimilarSlot>>);

impl PartialEq for SimilarMemo {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for SimilarMemo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SimilarMemo(..)")
    }
}

/// Is `symbol` a whole character: tagged "character", filed under `Cast`
/// (the rule `buzz_doc::master_audio` uses), or — unless its own name names a
/// part (a [`ROLE_TOKENS`] word) — holding, directly on one of its layers, an
/// instance of a symbol whose name has a "head" or "face" token.
fn is_character(library: &Library, symbol: &Symbol) -> bool {
    if symbol.tags.iter().any(|t| t.eq_ignore_ascii_case("character"))
        || symbol
            .folder
            .as_deref()
            .is_some_and(|f| f == "Cast" || f.starts_with("Cast/"))
    {
        return true;
    }
    if name_tokens(&symbol.name).iter().any(|t| ROLE_TOKENS.contains(&t.as_str())) {
        return false;
    }
    let mut seen = std::collections::HashSet::new();
    for layer in symbol.layers.iter() {
        for key in layer.frames.keyframes() {
            for object in key.objects.iter() {
                let Some(instance) = object.instance() else {
                    continue;
                };
                if !seen.insert(instance.symbol) {
                    continue;
                }
                if let Some(child) = library.symbols.get(&instance.symbol)
                    && name_tokens(&child.name).iter().any(|t| t == "head" || t == "face")
                {
                    return true;
                }
            }
        }
    }
    false
}

impl Library {
    /// Equal, without looking into the symbols the two share.
    pub(crate) fn is_the_same_as(&self, other: &Self) -> bool {
        let Self { symbols, folders, similar_memo: _ } = self;
        *folders == other.folders
            && (Arc::ptr_eq(symbols, &other.symbols)
                || (symbols.len() == other.symbols.len()
                    && symbols.iter().zip(other.symbols.iter()).all(|(a, b)| a.0 == b.0 && crate::shared_or_equal(a.1, b.1))))
    }

    /// The symbols as one shared map, changed copy-on-write. A holder of a
    /// clone of this `Arc` sees any change as a different `Arc` — the change
    /// had to copy the map — so the same `Arc` means the same symbols: what
    /// the resolved-bounds cache, which holds one, is keyed by (see
    /// `Scene::cached_bounds_table`).
    pub(crate) fn symbol_map(&self) -> &Arc<BTreeMap<SymbolId, Arc<Symbol>>> {
        &self.symbols
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.symbols.len()
    }

    pub fn is_empty(&self) -> bool {
        self.symbols.is_empty()
    }

    pub fn get(&self, id: SymbolId) -> Option<&Arc<Symbol>> {
        self.symbols.get(&id)
    }

    /// A cheap identity for the shared symbol map: its address, which is stable
    /// across the pointer-copy clones the document makes each frame and changes
    /// exactly when the library is edited (via `Arc::make_mut`). Two different
    /// documents hold different maps, so a render cache keyed partly on this
    /// will not serve one document's symbols for another — the per-scene
    /// `revision` counter alone cannot tell two documents apart. See
    /// [`crate::Scene::revision`].
    pub fn content_id(&self) -> usize {
        Arc::as_ptr(&self.symbols) as *const () as usize
    }

    /// Symbols in insertion-independent order, so listings are stable.
    pub fn iter(&self) -> impl Iterator<Item = &Arc<Symbol>> {
        self.symbols.values()
    }

    pub fn insert(&mut self, symbol: Symbol) -> SymbolId {
        let id = symbol.id;
        if let Some(folder) = &symbol.folder
            && !folder.is_empty()
        {
            self.add_folder(folder);
        }
        Arc::make_mut(&mut self.symbols).insert(id, Arc::new(symbol));
        id
    }

    pub fn remove(&mut self, id: SymbolId) -> Option<Arc<Symbol>> {
        let removed = Arc::make_mut(&mut self.symbols).remove(&id);
        if removed.is_some() {
            // A deleted symbol leaves every set it was in. Only the symbols
            // that actually list it are touched, so the others keep their
            // `Arc` address (and the caches keyed on it).
            let owners: Vec<SymbolId> = self
                .symbols
                .values()
                .filter(|s| s.set.contains(&id))
                .map(|s| s.id)
                .collect();
            for owner in owners {
                self.update(owner, |s| s.set.retain(|m| *m != id));
            }
        }
        removed
    }

    /// The owner of the set `id` belongs to: `id` itself when it owns a set,
    /// else the first symbol whose set lists it, else `None`.
    fn set_owner(&self, id: SymbolId) -> Option<SymbolId> {
        let symbol = self.symbols.get(&id)?;
        if !symbol.set.is_empty() {
            return Some(id);
        }
        self.symbols.values().find(|s| s.set.contains(&id)).map(|s| s.id)
    }

    /// **The symbols an instance of `id` can pick from**, owner first, then
    /// the members in the order they were included.
    ///
    /// `id` may be the owner or any member — either way the whole set comes
    /// back, `id` included. Empty when `id` is in no set (Properties then hides
    /// the Set dropdown). Ids no longer in the library are skipped, and no
    /// symbol is listed twice.
    pub fn symbol_set(&self, id: SymbolId) -> Vec<SymbolId> {
        let Some(owner) = self.set_owner(id) else {
            return Vec::new();
        };
        let Some(owner_symbol) = self.symbols.get(&owner) else {
            return Vec::new();
        };
        let mut out = vec![owner];
        for member in &owner_symbol.set {
            if self.symbols.contains_key(member) && !out.contains(member) {
                out.push(*member);
            }
        }
        if out.len() < 2 {
            // Every member was deleted — no set left to pick from.
            return Vec::new();
        }
        out
    }

    /// The table [`Self::similar_symbols`] reads, built once per symbol map
    /// and memoised until the library is edited.
    fn similar_index(&self) -> Arc<SimilarIndex> {
        if let Ok(slot) = self.similar_memo.0.lock()
            && let Some((built_from, index)) = slot.as_ref()
            && std::ptr::eq(built_from.as_ptr(), Arc::as_ptr(&self.symbols))
        {
            return Arc::clone(index);
        }
        let mut index = SimilarIndex::default();
        for s in self.symbols.values() {
            let tokens: std::collections::HashSet<String> = name_tokens(&s.name).into_iter().collect();
            for t in &tokens {
                *index.frequency.entry(t.clone()).or_default() += 1;
            }
            index.tokens.insert(s.id, tokens);
            if let Some(f) = s.folder.as_deref().filter(|f| !f.is_empty()) {
                *index.folder_size.entry(f.to_string()).or_default() += 1;
            }
            if is_character(self, s) {
                index.characters.insert(s.id);
            }
        }
        let index = Arc::new(index);
        if let Ok(mut slot) = self.similar_memo.0.lock() {
            *slot = Some((Arc::downgrade(&self.symbols), Arc::clone(&index)));
        }
        index
    }

    /// **The symbols similar to `id`**, ranked, for Properties ▸ Swap… —
    /// `id` itself excluded.
    ///
    /// A candidate qualifies only on a **strong signal**: a member of the same
    /// set, a shared tag, the same non-root folder (only when that folder holds
    /// fewer than 40 symbols), the same name stem ([`name_stem`]), both being
    /// whole characters (`is_character`; "character" also counts as a role,
    /// so a character never matches a single head or hand), or a shared
    /// meaningful name token ([`name_tokens`]: at least 3 letters, in no more
    /// than 25% of the library's names; role tokens such as "head" or "hand"
    /// weigh more than character names, and rarer tokens more than common
    /// ones). When both names carry a role token they must share one — a head
    /// swaps with heads. Similar size (aspect within ×1.5, area within ×3, read
    /// from `bounds`, the scene's memoised table) only adds a bonus point on top
    /// of a strong signal. A candidate must also be the same [`SymbolKind`]
    /// unless it is a set member. Set members come first, then by score
    /// (highest first), then by name.
    pub fn similar_symbols(
        &self,
        id: SymbolId,
        bounds: &std::collections::HashMap<SymbolId, Rect>,
    ) -> Vec<(SymbolId, u32)> {
        use std::collections::HashSet;
        let Some(me) = self.symbols.get(&id) else {
            return Vec::new();
        };
        let set: Vec<SymbolId> = self.symbol_set(id);
        let total = self.symbols.len().max(1);

        // Tokens, token frequencies, folder sizes and character flags: built
        // once per symbol map, not per call.
        let index = self.similar_index();
        let tokens = &index.tokens;
        let frequency = &index.frequency;
        let folder_size = &index.folder_size;
        let meaningful = |t: &str| {
            t.chars().count() >= 3 && frequency.get(t).copied().unwrap_or(0) * 4 <= total
        };
        // A symbol's roles: its role-name tokens, plus "character" for a whole
        // character — so a character never matches a single head or hand.
        let roles_of = |sid: SymbolId, s: &HashSet<String>| -> HashSet<String> {
            let mut roles: HashSet<String> =
                s.iter().filter(|t| ROLE_TOKENS.contains(&t.as_str())).cloned().collect();
            if index.characters.contains(&sid) {
                roles.insert("character".to_string());
            }
            roles
        };
        let me_character = index.characters.contains(&id);
        let folder = me
            .folder
            .as_deref()
            .filter(|f| !f.is_empty() && folder_size.get(*f).copied().unwrap_or(0) < 40);
        let stem = name_stem(&me.name);
        let tags: Vec<String> = me.tags.iter().map(|t| t.to_lowercase()).collect();
        let empty = HashSet::new();
        let my_tokens = tokens.get(&id).unwrap_or(&empty);
        let my_roles = roles_of(id, my_tokens);
        let usable = |r: Option<&Rect>| {
            r.copied().filter(|r| r.width() > 0.0 && r.height() > 0.0)
        };
        let my_bounds = usable(bounds.get(&id));

        let mut out: Vec<(SymbolId, u32, bool, String)> = Vec::new();
        for other in self.symbols.values() {
            if other.id == id {
                continue;
            }
            let in_set = set.contains(&other.id);
            if !in_set && other.kind != me.kind {
                continue;
            }
            let other_tokens = tokens.get(&other.id).unwrap_or(&empty);
            // A head swaps with heads: two role-named parts must share a role.
            let other_roles = roles_of(other.id, other_tokens);
            if !in_set
                && !my_roles.is_empty()
                && !other_roles.is_empty()
                && my_roles.is_disjoint(&other_roles)
            {
                continue;
            }
            let mut score = 0u32;
            if in_set {
                score += 4;
            }
            if !tags.is_empty() && other.tags.iter().any(|t| tags.contains(&t.to_lowercase())) {
                score += 2;
            }
            if folder.is_some() && other.folder.as_deref().filter(|f| !f.is_empty()) == folder {
                score += 2;
            }
            if !stem.is_empty() && name_stem(&other.name) == stem {
                score += 3;
            }
            // Character class: whole characters swap with whole characters.
            if me_character && index.characters.contains(&other.id) {
                score += 3;
            }
            for t in my_tokens.intersection(other_tokens) {
                if !meaningful(t) {
                    continue;
                }
                if ROLE_TOKENS.contains(&t.as_str()) {
                    score += 3;
                } else {
                    // Rarer names say more: within 2% of the library, 2 points.
                    let n = frequency.get(t.as_str()).copied().unwrap_or(0);
                    score += if n * 50 <= total { 2 } else { 1 };
                }
            }
            if score == 0 {
                // No strong signal; size alone never qualifies.
                continue;
            }
            if let (Some(a), Some(b)) = (my_bounds, usable(bounds.get(&other.id))) {
                let ratio = |x: f64, y: f64| if x > y { x / y } else { y / x };
                let aspect = ratio(a.width() / a.height(), b.width() / b.height());
                let area = ratio(a.area(), b.area());
                if aspect <= 1.5 && area <= 3.0 {
                    score += 1;
                }
            }
            out.push((other.id, score, in_set, other.name.to_lowercase()));
        }
        out.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then(b.1.cmp(&a.1))
                .then_with(|| a.3.cmp(&b.3))
                .then(a.0.cmp(&b.0))
        });
        out.into_iter().map(|(sid, score, _, _)| (sid, score)).collect()
    }

    /// **Include `member` in `owner`'s set.**
    ///
    /// When `owner` is itself a member of another symbol's set, `member` goes
    /// into *that* owner's set instead, so the user can include from whichever
    /// member is on stage. Refused (returns `false`) for: the symbol itself,
    /// unknown ids, a symbol already in this set, a symbol that owns a set of
    /// its own, and a symbol already in another owner's set — one set per
    /// symbol keeps [`Self::symbol_set`] unambiguous.
    pub fn include_in_set(&mut self, owner: SymbolId, member: SymbolId) -> bool {
        if !self.symbols.contains_key(&owner) || !self.symbols.contains_key(&member) {
            return false;
        }
        let owner = self.set_owner(owner).unwrap_or(owner);
        if owner == member {
            return false;
        }
        if !self.symbols[&member].set.is_empty() {
            return false;
        }
        if self.symbols.values().any(|s| s.set.contains(&member)) {
            // Already in this set, or in another one.
            return false;
        }
        self.update(owner, |s| s.set.push(member))
    }

    /// Take `member` out of `owner`'s set (`owner` may be any symbol of the
    /// set; the set's real owner is used). `false` when it was not in it.
    pub fn remove_from_set(&mut self, owner: SymbolId, member: SymbolId) -> bool {
        let Some(owner) = self.set_owner(owner) else {
            return false;
        };
        if !self.symbols[&owner].set.contains(&member) {
            return false;
        }
        self.update(owner, |s| s.set.retain(|m| *m != member))
    }

    /// Edit a symbol in place, cloning only if another snapshot shares it.
    pub fn update(&mut self, id: SymbolId, f: impl FnOnce(&mut Symbol)) -> bool {
        match Arc::make_mut(&mut self.symbols).get_mut(&id) {
            Some(slot) => {
                f(Arc::make_mut(slot));
                true
            }
            None => false,
        }
    }

    /// Find a symbol by its name, as scripts and importers do.
    /// Mutable access to a symbol's timeline.
    ///
    /// This is what makes symbol editing mode work: the scene hands the editor
    /// a symbol's layer stack in place of the document's, and every existing
    /// tool edits the symbol without needing to know.
    pub fn layers_mut(&mut self, id: SymbolId) -> Option<&mut LayerStack> {
        Arc::make_mut(&mut self.symbols)
            .get_mut(&id)
            .map(|s| &mut Arc::make_mut(s).layers)
    }

    pub fn find_by_name(&self, name: &str) -> Option<&Arc<Symbol>> {
        self.symbols.values().find(|s| s.name == name)
    }

    /// A name not already used, so duplicates do not collide.
    pub fn unique_name(&self, base: &str) -> String {
        if self.find_by_name(base).is_none() {
            return base.to_string();
        }
        for n in 1..10_000 {
            let candidate = format!("{base} {n}");
            if self.find_by_name(&candidate).is_none() {
                return candidate;
            }
        }
        format!("{base} {}", self.symbols.len() + 1)
    }

    /// Create a folder, including its parents.
    pub fn add_folder(&mut self, path: &str) {
        let path = path.trim_matches('/');
        if path.is_empty() {
            return;
        }
        // Register every ancestor, so `a/b/c` also creates `a` and `a/b`.
        let mut accumulated = String::new();
        for part in path.split('/') {
            if part.is_empty() {
                continue;
            }
            if !accumulated.is_empty() {
                accumulated.push('/');
            }
            accumulated.push_str(part);
            Arc::make_mut(&mut self.folders).insert(accumulated.clone());
        }
    }

    /// Remove a folder, moving anything inside it to the root.
    ///
    /// Deleting artwork because a folder was deleted would be a poor trade;
    /// Animate keeps the contents.
    pub fn remove_folder(&mut self, path: &str) {
        let prefix = format!("{path}/");
        Arc::make_mut(&mut self.folders).retain(|f| f != path && !f.starts_with(&prefix));

        let affected: Vec<SymbolId> = self
            .symbols
            .values()
            .filter(|s| {
                s.folder
                    .as_deref()
                    .is_some_and(|f| f == path || f.starts_with(&prefix))
            })
            .map(|s| s.id)
            .collect();
        for id in affected {
            self.update(id, |s| s.folder = None);
        }
    }

    /// Every folder, sorted, including empty ones.
    pub fn folders(&self) -> impl Iterator<Item = &String> {
        self.folders.iter()
    }

    /// Symbols directly inside `folder` (`None` for the root).
    pub fn symbols_in(&self, folder: Option<&str>) -> Vec<&Arc<Symbol>> {
        self.symbols
            .values()
            .filter(|s| s.folder.as_deref() == folder)
            .collect()
    }

    /// Direct child folders of `parent`.
    pub fn child_folders(&self, parent: Option<&str>) -> Vec<String> {
        self.folders
            .iter()
            .filter_map(|f| match parent {
                None => (!f.contains('/')).then(|| f.clone()),
                Some(p) => {
                    let prefix = format!("{p}/");
                    f.strip_prefix(&prefix)
                        .filter(|rest| !rest.contains('/'))
                        .map(|_| f.clone())
                }
            })
            .collect()
    }

    /// Move a symbol into a folder.
    pub fn move_to_folder(&mut self, id: SymbolId, folder: Option<&str>) -> bool {
        if let Some(f) = folder {
            self.add_folder(f);
        }
        let owned = folder.map(|f| f.trim_matches('/').to_string());
        self.update(id, |s| s.folder = owned)
    }

    /// Highest id in use, so an importer can resume allocation safely.
    pub fn max_id(&self) -> u64 {
        self.symbols.keys().map(|s| s.0).max().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> Library {
        let mut lib = Library::new();
        lib.insert(Symbol::new(SymbolId(1), "hero", SymbolKind::Graphic));
        lib.insert(Symbol::new(SymbolId(2), "villain", SymbolKind::MovieClip));
        lib
    }

    /// **What a copy is placed as wins over its symbol's own type** (79 people
    /// of one film are movie clips placed as graphics, and stood frozen).
    #[test]
    fn a_copy_plays_as_what_it_is_placed_as() {
        let mut copy = SymbolInstance::new(SymbolId(1));
        assert_eq!(copy.resolve_frame(SymbolKind::MovieClip, 7, 20), 0, "a clip waits on the stage");
        copy.place_as(SymbolKind::Graphic, SymbolKind::MovieClip);
        assert_eq!(copy.placed_as, Some(SymbolKind::Graphic));
        assert_eq!(copy.resolve_frame(SymbolKind::MovieClip, 7, 20), 7);
        // Placed as what it is: nothing to remember, and it follows the library.
        copy.place_as(SymbolKind::MovieClip, SymbolKind::MovieClip);
        assert_eq!(copy.placed_as, None);
    }

    #[test]
    fn symbol_kinds_differ_in_timeline_behaviour() {
        assert!(SymbolKind::Graphic.follows_parent_timeline());
        assert!(
            !SymbolKind::MovieClip.follows_parent_timeline(),
            "a movie clip runs independently"
        );
        assert!(!SymbolKind::Button.follows_parent_timeline());
        assert_eq!(SymbolKind::MovieClip.label(), "Movie Clip");
    }

    /// A graphic follows the parent playhead; a movie clip does not.
    #[test]
    fn a_graphic_advances_with_the_parent_but_a_movie_clip_does_not() {
        let instance = SymbolInstance::new(SymbolId(1));

        assert_eq!(instance.resolve_frame(SymbolKind::Graphic, 3, 10), 3);
        assert_eq!(
            instance.resolve_frame(SymbolKind::MovieClip, 3, 10),
            0,
            "a movie clip shows its first frame while authoring"
        );
    }

    #[test]
    fn loop_modes_behave_as_named() {
        let mut instance = SymbolInstance::new(SymbolId(1));

        instance.loop_mode = LoopMode::Loop;
        assert_eq!(instance.resolve_frame(SymbolKind::Graphic, 12, 5), 2);

        instance.loop_mode = LoopMode::PlayOnce;
        assert_eq!(
            instance.resolve_frame(SymbolKind::Graphic, 12, 5),
            4,
            "play once holds the last frame"
        );

        instance.loop_mode = LoopMode::SingleFrame;
        instance.first_frame = 2;
        assert_eq!(instance.resolve_frame(SymbolKind::Graphic, 12, 5), 2);
    }

    /// Animate's two reverse modes count down from the first frame: Play Once
    /// Reverse stops on frame 1, Loop Reverse wraps round to the last frame.
    #[test]
    fn reverse_modes_play_backwards_from_the_first_frame() {
        let mut instance = SymbolInstance { first_frame: 3, ..SymbolInstance::new(SymbolId(1)) };

        instance.loop_mode = LoopMode::PlayOnceReverse;
        let shown: Vec<u32> = (0..6).map(|e| instance.resolve_frame(SymbolKind::Graphic, e, 5)).collect();
        assert_eq!(shown, [3, 2, 1, 0, 0, 0], "holds frame 1 once it gets there");

        instance.loop_mode = LoopMode::LoopReverse;
        let shown: Vec<u32> = (0..7).map(|e| instance.resolve_frame(SymbolKind::Graphic, e, 5)).collect();
        assert_eq!(shown, [3, 2, 1, 0, 4, 3, 2], "wraps from frame 1 to the last");

        for mode in LoopMode::ALL {
            if mode == LoopMode::LoopWhileShown {
                // Not one of Animate's: it goes to an XFL as a plain loop.
                assert_eq!(LoopMode::from_animate_name(mode.animate_name()), Some(LoopMode::Loop));
                continue;
            }
            assert_eq!(LoopMode::from_animate_name(mode.animate_name()), Some(mode));
        }
        assert_eq!(LoopMode::LoopReverse.animate_name(), "loop reverse");
        assert_eq!(LoopMode::PlayOnceReverse.animate_name(), "play once reverse");
    }

    /// **The first frame that shows a given frame**, in every mode — what
    /// "match the frame number" needs to set on a head inside a body.
    /// First and last frame together, every value read off Animate 2023's own
    /// picture of a ten-frame symbol after 1, 3, 5, 8 and 14 frames.
    #[test]
    fn a_last_frame_ends_or_restarts_play_as_in_animate() {
        let table: [(LoopMode, u32, u32, [u32; 5]); 12] = [
            (LoopMode::Loop, 6, 3, [7, 9, 1, 6, 2]),
            (LoopMode::Loop, 3, 6, [4, 6, 4, 3, 5]),
            (LoopMode::Loop, 2, 30, [3, 5, 7, 0, 6]),
            (LoopMode::Loop, 8, 8, [8, 8, 8, 8, 8]),
            (LoopMode::Loop, 5, 0, [6, 8, 0, 7, 7]),
            (LoopMode::PlayOnce, 6, 3, [7, 9, 1, 3, 3]),
            (LoopMode::PlayOnce, 3, 6, [4, 6, 6, 6, 6]),
            (LoopMode::SingleFrame, 6, 3, [6, 6, 6, 6, 6]),
            (LoopMode::LoopReverse, 6, 3, [5, 3, 5, 6, 4]),
            (LoopMode::LoopReverse, 3, 6, [2, 0, 8, 3, 7]),
            (LoopMode::PlayOnceReverse, 6, 3, [5, 3, 3, 3, 3]),
            (LoopMode::PlayOnceReverse, 3, 6, [2, 0, 8, 6, 6]),
        ];
        for (loop_mode, first_frame, last, shown) in table {
            let i = SymbolInstance { first_frame, last_frame: Some(last), loop_mode, ..SymbolInstance::new(SymbolId(1)) };
            let ours = [1, 3, 5, 8, 14].map(|elapsed| i.resolve_frame(SymbolKind::Graphic, elapsed, 10));
            assert_eq!(ours, shown, "{loop_mode:?} {first_frame} to {last}");
        }
    }

    #[test]
    fn first_frame_showing_undoes_resolve_frame() {
        for mode in LoopMode::ALL {
            let instance = SymbolInstance { loop_mode: mode, ..SymbolInstance::new(SymbolId(1)) };
            for (target, elapsed) in [(240, 48), (240, 0), (10, 30), (0, 5), (4440, 7)] {
                let set = SymbolInstance {
                    first_frame: instance.first_frame_showing(target, elapsed, 4441),
                    ..instance.clone()
                };
                let shown = set.resolve_frame(SymbolKind::Graphic, elapsed, 4441);
                // Play Once cannot show a frame before the one it started on
                // once it has played past it, nor Play Once Reverse one after.
                if mode == LoopMode::PlayOnce && elapsed > target {
                    assert_eq!(shown, elapsed, "{mode:?}");
                } else if mode == LoopMode::PlayOnceReverse && target + elapsed > 4440 {
                    assert_eq!(shown, 4440 - elapsed, "{mode:?}");
                } else {
                    assert_eq!(shown, target, "{mode:?} target {target} elapsed {elapsed}");
                }
            }
        }
    }

    #[test]
    fn resolving_a_frame_never_exceeds_the_symbol() {
        let instance = SymbolInstance {
            first_frame: 99,
            ..SymbolInstance::new(SymbolId(1))
        };
        for kind in [SymbolKind::Graphic, SymbolKind::MovieClip] {
            for length in [1, 3, 10] {
                let f = instance.resolve_frame(kind, 500, length);
                assert!(f < length, "{kind:?} gave frame {f} for length {length}");
            }
        }
        // A zero-length symbol must not divide by zero.
        assert_eq!(instance.resolve_frame(SymbolKind::Graphic, 5, 0), 0);
    }

    /// **Locked to the root, an instance reads the stage's own frame.** Where
    /// it was placed and how long it has been on stage do not enter into it —
    /// which is what lets a character and everything inside it agree with the
    /// dialogue on the root timeline.
    #[test]
    fn syncing_to_root_reads_the_stage_frame_regardless_of_placement() {
        let instance = SymbolInstance {
            first_frame: 7, // deliberately not zero, to prove it is ignored
            loop_mode: LoopMode::PlayOnce,
            ..SymbolInstance::new(SymbolId(1))
        };
        // Within the symbol's length, the frame *is* the root frame.
        assert_eq!(instance.resolve_to_root(4, 30), 4);
        assert_eq!(instance.resolve_to_root(29, 30), 29);
        // PlayOnce holds the last frame past the end.
        assert_eq!(instance.resolve_to_root(100, 30), 29);

        // Loop wraps within its own length.
        let looping = SymbolInstance {
            loop_mode: LoopMode::Loop,
            ..SymbolInstance::new(SymbolId(1))
        };
        assert_eq!(looping.resolve_to_root(4, 30), 4);
        assert_eq!(looping.resolve_to_root(33, 30), 3);
        // A zero-length symbol must not divide by zero.
        assert_eq!(looping.resolve_to_root(5, 0), 0);
    }

    #[test]
    fn colour_effects_reduce_to_multiply_and_add() {
        let identity = ColorTransform::default();
        assert!(identity.is_identity());
        assert_eq!(
            identity
                .apply(Color::from_rgb8(10, 20, 30))
                .to_rgba8()
                .to_u8_array(),
            [10, 20, 30, 255]
        );

        // Alpha halves the alpha channel and leaves colour alone.
        let half = ColorTransform::alpha(0.5);
        let out = half
            .apply(Color::from_rgb8(200, 100, 50))
            .to_rgba8()
            .to_u8_array();
        assert_eq!(&out[..3], &[200, 100, 50]);
        assert!((out[3] as i32 - 128).abs() <= 1, "alpha was {}", out[3]);
    }

    #[test]
    fn brightness_moves_towards_white_and_black() {
        let white = ColorTransform::brightness(1.0)
            .apply(Color::from_rgb8(100, 100, 100))
            .to_rgba8()
            .to_u8_array();
        assert_eq!(&white[..3], &[255, 255, 255]);

        let black = ColorTransform::brightness(-1.0)
            .apply(Color::from_rgb8(100, 100, 100))
            .to_rgba8()
            .to_u8_array();
        assert_eq!(&black[..3], &[0, 0, 0]);
    }

    #[test]
    fn tint_blends_towards_the_tint_colour() {
        let full = ColorTransform::tint(Color::from_rgb8(255, 0, 0), 1.0)
            .apply(Color::from_rgb8(0, 0, 255))
            .to_rgba8()
            .to_u8_array();
        assert_eq!(
            &full[..3],
            &[255, 0, 0],
            "full tint should replace the colour"
        );
    }

    /// Composing must equal applying one then the other.
    #[test]
    fn composing_two_effects_matches_applying_them_in_turn() {
        let inner = ColorTransform::tint(Color::from_rgb8(255, 0, 0), 0.5);
        let outer = ColorTransform::alpha(0.5);
        let combined = inner.compose(&outer);

        for probe in [
            Color::from_rgb8(0, 0, 255),
            Color::from_rgb8(200, 130, 60),
            Color::WHITE,
        ] {
            let sequential = outer.apply(inner.apply(probe)).to_rgba8().to_u8_array();
            let composed = combined.apply(probe).to_rgba8().to_u8_array();
            for i in 0..4 {
                assert!(
                    composed[i].abs_diff(sequential[i]) <= 1,
                    "channel {i}: composed {composed:?} vs sequential {sequential:?}"
                );
            }
        }
    }

    #[test]
    fn composing_with_the_identity_changes_nothing() {
        let effect = ColorTransform::brightness(0.3);
        let composed = effect.compose(&ColorTransform::default());
        assert_eq!(composed.multiply, effect.multiply);
        assert_eq!(composed.add, effect.add);
    }

    #[test]
    fn colour_transforms_interpolate_for_tweening() {
        let a = ColorTransform::default();
        let b = ColorTransform::alpha(0.0);
        let mid = a.lerp(&b, 0.5);
        assert!(
            (mid.multiply[3] - 0.5).abs() < 1e-6,
            "got {}",
            mid.multiply[3]
        );
    }

    #[test]
    fn the_library_stores_and_finds_symbols() {
        let lib = library();
        assert_eq!(lib.len(), 2);
        assert_eq!(lib.get(SymbolId(1)).unwrap().name, "hero");
        assert!(lib.find_by_name("villain").is_some());
        assert!(lib.find_by_name("nobody").is_none());
    }

    #[test]
    fn duplicate_names_are_made_unique() {
        let lib = library();
        assert_eq!(lib.unique_name("fresh"), "fresh");
        assert_eq!(lib.unique_name("hero"), "hero 1");
    }

    #[test]
    fn folders_are_created_with_their_parents() {
        let mut lib = Library::new();
        lib.add_folder("characters/heroes/main");

        let all: Vec<&String> = lib.folders().collect();
        assert_eq!(
            all,
            vec!["characters", "characters/heroes", "characters/heroes/main"],
            "every ancestor should exist"
        );
    }

    #[test]
    fn an_empty_folder_survives() {
        let mut lib = Library::new();
        lib.add_folder("empty");
        assert_eq!(lib.folders().count(), 1);
        assert!(lib.symbols_in(Some("empty")).is_empty());
    }

    #[test]
    fn symbols_can_be_moved_between_folders() {
        let mut lib = library();
        assert!(lib.move_to_folder(SymbolId(1), Some("characters")));

        assert_eq!(lib.symbols_in(Some("characters")).len(), 1);
        assert_eq!(lib.symbols_in(None).len(), 1);
        assert_eq!(lib.get(SymbolId(1)).unwrap().path(), "characters/hero");

        assert!(lib.move_to_folder(SymbolId(1), None));
        assert_eq!(lib.symbols_in(None).len(), 2);
    }

    /// Deleting a folder must not delete the artwork inside it.
    #[test]
    fn removing_a_folder_keeps_its_contents() {
        let mut lib = library();
        lib.move_to_folder(SymbolId(1), Some("characters/heroes"));
        lib.move_to_folder(SymbolId(2), Some("characters"));

        lib.remove_folder("characters");

        assert_eq!(lib.len(), 2, "no symbol should have been deleted");
        assert_eq!(lib.symbols_in(None).len(), 2, "both moved to the root");
        assert_eq!(lib.folders().count(), 0);
    }

    #[test]
    fn child_folders_are_listed_one_level_at_a_time() {
        let mut lib = Library::new();
        lib.add_folder("a/b/c");
        lib.add_folder("x");

        let mut roots = lib.child_folders(None);
        roots.sort();
        assert_eq!(roots, vec!["a", "x"]);

        assert_eq!(lib.child_folders(Some("a")), vec!["a/b"]);
        assert_eq!(lib.child_folders(Some("a/b")), vec!["a/b/c"]);
    }

    #[test]
    fn folder_paths_are_normalised() {
        let mut lib = Library::new();
        lib.add_folder("/leading/");
        assert_eq!(lib.folders().next().map(String::as_str), Some("leading"));

        lib.add_folder("");
        lib.add_folder("///");
        assert_eq!(lib.folders().count(), 1, "empty paths should be ignored");
    }

    #[test]
    fn editing_a_symbol_shares_the_rest_of_the_library() {
        let mut lib = library();
        let untouched = Arc::as_ptr(lib.get(SymbolId(2)).unwrap());

        lib.update(SymbolId(1), |s| s.name = "renamed".into());

        assert_eq!(lib.get(SymbolId(1)).unwrap().name, "renamed");
        assert_eq!(
            Arc::as_ptr(lib.get(SymbolId(2)).unwrap()),
            untouched,
            "an unrelated symbol should not be reallocated"
        );
    }

    #[test]
    fn max_id_lets_an_importer_resume_allocation() {
        let mut lib = Library::new();
        assert_eq!(lib.max_id(), 0);
        lib.insert(Symbol::new(SymbolId(500), "imported", SymbolKind::Graphic));
        assert_eq!(lib.max_id(), 500);
    }

    /// The Properties panel reads the effect's name back out of the transform,
    /// so every effect a user can set must survive the round trip. Without
    /// this, choosing Tint and reopening the panel could show Advanced.
    #[test]
    fn every_named_colour_effect_round_trips_through_its_transform() {
        let cases = [
            ColorEffect::None,
            ColorEffect::Brightness(0.4),
            ColorEffect::Brightness(-0.75),
            ColorEffect::Alpha(0.3),
            ColorEffect::Alpha(0.0),
            ColorEffect::Tint {
                color: Color::from_rgba8(0xFF, 0x00, 0x00, 0xFF),
                amount: 0.5,
            },
            ColorEffect::Tint {
                color: Color::from_rgba8(0x20, 0x80, 0xC0, 0xFF),
                amount: 0.8,
            },
        ];

        for case in cases {
            let transform = case.to_transform().expect("named effects have transforms");
            let back = ColorEffect::from_transform(&transform);

            match (case, back) {
                (ColorEffect::None, ColorEffect::None) => {}
                (ColorEffect::Brightness(a), ColorEffect::Brightness(b)) => {
                    assert!((a - b).abs() < 1e-3, "brightness {a} came back as {b}");
                }
                (ColorEffect::Alpha(a), ColorEffect::Alpha(b)) => {
                    assert!((a - b).abs() < 1e-3, "alpha {a} came back as {b}");
                }
                (
                    ColorEffect::Tint {
                        color: c1,
                        amount: a1,
                    },
                    ColorEffect::Tint {
                        color: c2,
                        amount: a2,
                    },
                ) => {
                    assert!((a1 - a2).abs() < 1e-3, "tint amount {a1} came back as {a2}");
                    // The colour survives an 8-bit round trip through the
                    // addition term, so it may be off by a step.
                    let (x, y) = (c1.to_rgba8().to_u8_array(), c2.to_rgba8().to_u8_array());
                    for i in 0..3 {
                        assert!(
                            x[i].abs_diff(y[i]) <= 1,
                            "tint channel {i}: {:?} came back as {:?}",
                            x,
                            y
                        );
                    }
                }
                (a, b) => panic!("{a:?} came back as {b:?}"),
            }
        }
    }

    /// A transform that is not one of the four named effects has to be
    /// reported honestly rather than mislabelled as the nearest one.
    #[test]
    fn a_transform_no_named_effect_produces_is_advanced() {
        // Channels scaled differently — only Advanced can express this.
        let uneven = ColorTransform {
            multiply: [0.5, 0.9, 0.2, 1.0],
            add: [0.0; 4],
        };
        assert_eq!(ColorEffect::from_transform(&uneven), ColorEffect::Advanced);
        assert_eq!(ColorEffect::Advanced.to_transform(), None);

        // Two effects composed generally land outside the named set too.
        let composed = ColorTransform::tint(Color::from_rgba8(0, 0, 255, 255), 0.5)
            .compose(&ColorTransform::alpha(0.5));
        assert_eq!(
            ColorEffect::from_transform(&composed),
            ColorEffect::Advanced,
            "a tint inside a faded symbol is no longer a plain tint"
        );
    }

    /// Positive brightness and a white tint are the same six numbers. The
    /// mapping has to pick one, and it must be the same one every time.
    #[test]
    fn a_white_tint_and_positive_brightness_are_indistinguishable() {
        let white = ColorTransform::tint(Color::WHITE, 0.6);
        let bright = ColorTransform::brightness(0.6);
        assert_eq!(white, bright, "the two effects produce one transform");

        assert!(matches!(
            ColorEffect::from_transform(&white),
            ColorEffect::Brightness(_)
        ));
    }

    /// Four plain graphics: idle (1), wave (2), sit (3), run (4).
    fn set_library() -> Library {
        let mut lib = Library::new();
        for (id, name) in [(1, "idle"), (2, "wave"), (3, "sit"), (4, "run")] {
            lib.insert(Symbol::new(SymbolId(id), name, SymbolKind::Graphic));
        }
        lib
    }

    /// The whole set comes back, owner first, whether asked from the owner or
    /// from a member; a symbol in no set has none.
    #[test]
    fn a_symbol_set_is_found_from_the_owner_and_from_a_member() {
        let mut lib = set_library();
        assert!(lib.symbol_set(SymbolId(1)).is_empty(), "no set yet");
        assert!(lib.include_in_set(SymbolId(1), SymbolId(2)));
        assert!(lib.include_in_set(SymbolId(1), SymbolId(3)));

        let full = vec![SymbolId(1), SymbolId(2), SymbolId(3)];
        assert_eq!(lib.symbol_set(SymbolId(1)), full);
        assert_eq!(lib.symbol_set(SymbolId(3)), full);
        assert!(lib.symbol_set(SymbolId(4)).is_empty());
    }

    /// An id that is no longer in the library is skipped, never listed.
    #[test]
    fn a_symbol_set_skips_missing_ids() {
        let mut lib = set_library();
        lib.update(SymbolId(1), |s| s.set = vec![SymbolId(2), SymbolId(99), SymbolId(2)]);
        assert_eq!(lib.symbol_set(SymbolId(1)), vec![SymbolId(1), SymbolId(2)]);
    }

    /// One set per symbol: everything that would make the lookup ambiguous is
    /// refused.
    #[test]
    fn include_in_set_refuses_self_duplicates_owners_and_other_sets() {
        let mut lib = set_library();
        assert!(!lib.include_in_set(SymbolId(1), SymbolId(1)), "self");
        assert!(!lib.include_in_set(SymbolId(1), SymbolId(99)), "unknown member");
        assert!(!lib.include_in_set(SymbolId(99), SymbolId(1)), "unknown owner");

        assert!(lib.include_in_set(SymbolId(1), SymbolId(2)));
        assert!(!lib.include_in_set(SymbolId(1), SymbolId(2)), "already in this set");

        // 3 owns a set of its own, so it cannot join 1's.
        assert!(lib.include_in_set(SymbolId(3), SymbolId(4)));
        assert!(!lib.include_in_set(SymbolId(1), SymbolId(3)), "owns a set");
        assert!(!lib.include_in_set(SymbolId(1), SymbolId(4)), "in another set");
        assert_eq!(lib.get(SymbolId(1)).unwrap().set, vec![SymbolId(2)]);
    }

    /// Including from a member puts the new symbol in the owner's set.
    #[test]
    fn include_via_a_member_goes_to_the_owner() {
        let mut lib = set_library();
        assert!(lib.include_in_set(SymbolId(1), SymbolId(2)));
        assert!(lib.include_in_set(SymbolId(2), SymbolId(3)));
        assert_eq!(lib.get(SymbolId(1)).unwrap().set, vec![SymbolId(2), SymbolId(3)]);
        assert!(lib.get(SymbolId(2)).unwrap().set.is_empty());

        assert!(lib.remove_from_set(SymbolId(3), SymbolId(2)), "via a member too");
        assert_eq!(lib.get(SymbolId(1)).unwrap().set, vec![SymbolId(3)]);
        assert!(!lib.remove_from_set(SymbolId(1), SymbolId(2)), "no longer in it");
    }

    /// Deleting a symbol strips it from every set.
    #[test]
    fn deleting_a_symbol_strips_it_from_sets() {
        let mut lib = set_library();
        assert!(lib.include_in_set(SymbolId(1), SymbolId(2)));
        assert!(lib.include_in_set(SymbolId(1), SymbolId(3)));
        lib.remove(SymbolId(2));
        assert_eq!(lib.get(SymbolId(1)).unwrap().set, vec![SymbolId(3)]);
        lib.remove(SymbolId(3));
        assert!(lib.get(SymbolId(1)).unwrap().set.is_empty());
        assert!(lib.symbol_set(SymbolId(1)).is_empty());
    }
}
