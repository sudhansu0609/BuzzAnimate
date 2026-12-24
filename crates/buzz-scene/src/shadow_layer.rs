//! **The Shadow layer**: a row of its own on the main timeline, fixed just
//! under the Camera's, that gives each object on the stage a shadow of its own
//! (user 2026-11-28: "like camera layer let's have a shadow layer, which will
//! show only shadow option like features for all individual objects on stage
//! and can be added keyframe and other such features like camera layer. Also
//! it sits below camera fixed").
//!
//! # What a shadow is here
//!
//! The object's silhouette laid on the ground from its feet — the bottom of
//! the artwork it draws, at its middle across — the way a light's ground
//! shadow is ([`buzz_light::ShadowThrow::Ground`]), but set by hand for each
//! object, with no light needed: which way it falls, how long it is, then an
//! offset, a scale and a skew about the feet, how soft its edge is, how dark,
//! and what colour.
//!
//! # Keys
//!
//! A key on the Shadow row is the state of every object's shadow at that
//! frame, and **it holds**, like a layer's keyframe, until the next key
//! (user 2026-12-13: "no previous frames were made and it looked like tween").
//! The frames after a key blend to the next only when the key was made a
//! tween from the row's menu ([`ShadowKey::tween`]): then the numbers ease
//! (whether a shadow is on still holds until the next key). After the last key
//! the shadows hold. A key's **entries** decide (user
//! 2026-12-13): an object with an entry, on or off, takes its shadow from this
//! row and the built-in grey character shadow steps aside for it; an object
//! with no entry keeps the grey shadow. Insert Keyframe on the row gives every
//! character a default shadow when none is on; Insert Blank Keyframe writes an
//! explicit off entry for each, so "no shadows from here" holds the grey ones
//! back too.

use std::collections::BTreeMap;

use buzz_geom::Vec2;
use peniko::Color;

use crate::ObjectId;
use crate::tween::Easing;

/// One object's shadow, at one key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObjectShadow {
    /// Drawn at all.
    pub on: bool,
    /// **What it falls on** (user 2026-12-16): the ground, laid down from the
    /// feet, or a wall behind, upright and moved along `angle`.
    pub surface: buzz_light::ShadowFall,
    /// **Which way it falls**, in degrees on the screen: 0 to the right, 90
    /// straight down towards the viewer, 180 to the left.
    pub angle: f64,
    /// **How long it is**, as a fraction of the object's own height.
    pub length: f64,
    /// Moved by this much, in document units, after it is laid down.
    pub offset: Vec2,
    /// Stretched across and along, about the object's feet.
    pub scale_x: f64,
    pub scale_y: f64,
    /// Sheared across, in degrees, about the feet.
    pub skew: f64,
    /// **How soft its edge is**: the blur's radius, in document units.
    pub softness: f64,
    /// **How dark**: `0.0` none, `1.0` solid.
    pub darkness: f32,
    pub color: Color,
    /// **Follows the light** (user 2026-12-17: "the shadow on the shadow layer
    /// ... shall look the same as the lamp layer's shadow and have the same
    /// movements"). When the frame's real light throws a shadow, this one takes
    /// its geometry and strength from it; `angle`/`length`/`surface`/`darkness`
    /// then apply only when no light throws one.
    pub follow_light: bool,
    /// How dark, as a multiple of the light's `shadow_strength`, while
    /// `follow_light` holds a light's shadow: 1.0 is as dark as the lamp's.
    pub light_strength: f32,
}

impl Default for ObjectShadow {
    /// A soft shadow falling down and a little to the right, a third of the
    /// object's height, at not quite half strength — what reads as a figure
    /// standing on the ground under an ordinary light.
    fn default() -> Self {
        Self {
            on: true,
            surface: buzz_light::ShadowFall::Ground,
            angle: 70.0,
            length: 0.35,
            offset: Vec2::ZERO,
            scale_x: 1.0,
            scale_y: 1.0,
            skew: 0.0,
            // Sharp by default (user 2026-12-17): a hard edge like the lamp's.
            softness: 0.0,
            darkness: 0.45,
            color: Color::BLACK,
            follow_light: true,
            light_strength: 1.0,
        }
    }
}

impl ObjectShadow {
    /// **The shadow a light throws, as the renderer draws it**: black, a hard
    /// edge, at the light's `shadow_strength`, laid by [`buzz_light::shadow_throw`]
    /// (document.rs, `Caster::draw`). A new keyframe copies what is shown, as
    /// Animate's does, so F6 keeps the picture. `None` for a lamp, a wall
    /// fall or a light that casts none — those cannot be said in these numbers.
    pub fn from_light(light: &buzz_light::Light) -> Option<Self> {
        match buzz_light::shadow_throw(light, 0.0)? {
            buzz_light::ShadowThrow::Ground { away: Some(a), stretch: Some(s), lamp: None, adjustment } => Some(Self {
                on: true,
                surface: buzz_light::ShadowFall::Ground,
                angle: a.y.atan2(a.x).to_degrees().rem_euclid(360.0),
                length: s,
                offset: adjustment.offset,
                scale_x: adjustment.scale_x,
                scale_y: adjustment.scale_y,
                skew: adjustment.skew_x.to_degrees(),
                softness: 0.0,
                darkness: light.shadow_strength,
                color: Color::BLACK,
                follow_light: true,
                light_strength: 1.0,
            }),
            _ => None,
        }
    }

    /// Whether `light` throws a shadow at all (user 2026-12-17: the panel names
    /// the light a following shadow takes from).
    pub fn light_throws(light: &buzz_light::Light) -> bool {
        buzz_light::shadow_throw(light, 0.0).is_some()
    }

    /// The shadow `t` of the way from `self` to `to`: every number blended,
    /// the colour mixed, and on or off held from `self` (a shadow does not
    /// fade in by switching on half way).
    pub fn lerp(&self, to: &Self, t: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * t;
        Self {
            on: self.on,
            surface: self.surface,
            angle: mix(self.angle, to.angle),
            length: mix(self.length, to.length),
            offset: Vec2::new(mix(self.offset.x, to.offset.x), mix(self.offset.y, to.offset.y)),
            scale_x: mix(self.scale_x, to.scale_x),
            scale_y: mix(self.scale_y, to.scale_y),
            skew: mix(self.skew, to.skew),
            softness: mix(self.softness, to.softness),
            darkness: mix(self.darkness as f64, to.darkness as f64) as f32,
            color: crate::lerp_color(self.color, to.color, t),
            // Held from `self`, like `on`; the strength multiple blends.
            follow_light: self.follow_light,
            light_strength: mix(self.light_strength as f64, to.light_strength as f64) as f32,
        }
    }

    /// The throw a ground shadow of these settings makes: the bearing it
    /// falls along, its length per unit of height, and the adjustment about
    /// the feet. See [`buzz_light::ShadowThrow::Ground`].
    pub fn throw(&self) -> buzz_light::ShadowThrow {
        let (sin, cos) = self.angle.to_radians().sin_cos();
        buzz_light::ShadowThrow::Ground {
            away: Some(Vec2::new(cos, sin)),
            stretch: Some(self.length.max(0.0)),
            lamp: None,
            adjustment: self.adjustment(),
        }
    }

    /// The offset, scale and skew about the feet, as the light code names them.
    pub fn adjustment(&self) -> buzz_light::ShadowAdjustment {
        buzz_light::ShadowAdjustment {
            offset: self.offset,
            scale_x: self.scale_x,
            scale_y: self.scale_y,
            rotation: 0.0,
            skew_x: self.skew.to_radians(),
            skew_y: 0.0,
            pivot: buzz_geom::Point::ZERO,
        }
    }

    /// **The matrix that lays this shadow for a caster whose box is `caster`**
    /// (user 2026-12-16: each object's shadow on the ground or on a wall).
    /// Ground: laid on the floor from the feet, as [`Self::throw`] says. Wall:
    /// the silhouette stays upright and is moved along `angle` by `length` times
    /// the caster's height; offset, scale and skew then apply about the feet.
    pub fn affine_at(&self, caster: buzz_geom::Rect) -> buzz_geom::Affine {
        match self.surface {
            buzz_light::ShadowFall::Ground => self.throw().at(caster),
            buzz_light::ShadowFall::Wall => {
                let base = buzz_geom::Point::new((caster.x0 + caster.x1) * 0.5, caster.y1);
                let feet = buzz_geom::Affine::translate(base.to_vec2());
                let (sin, cos) = self.angle.to_radians().sin_cos();
                let along = Vec2::new(cos, sin) * (self.length.max(0.0) * caster.height());
                feet * self.adjustment().affine() * feet.inverse() * buzz_geom::Affine::translate(along)
            }
        }
    }
}

/// **The frames one of an object's own keyframes covers**: from `start` up to
/// (not including) `end`, the next keyframe of its layer — `None` when it runs
/// on to the end. Keyframes joined by a tween count as one run: the object is
/// moving between them, and its shadow may move with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeySpan {
    pub start: u32,
    pub end: Option<u32>,
}

impl KeySpan {
    pub fn holds(&self, frame: u32) -> bool {
        frame >= self.start && self.end.is_none_or(|end| frame < end)
    }
}

/// A key on the Shadow row: every object's shadow at `frame`.
#[derive(Debug, Clone, PartialEq)]
pub struct ShadowKey {
    pub frame: u32,
    /// The shadows, by the object casting them. An object not here has none.
    pub shadows: BTreeMap<ObjectId, ObjectShadow>,
    /// How the frames after this key, up to the next, move between the two —
    /// when `tween` is set.
    pub ease: Easing,
    /// The frames after this key blend to the next key. Off, the key holds,
    /// as a layer's keyframe does; a tween is asked for from the row's menu.
    pub tween: bool,
}

impl ShadowKey {
    pub fn new(frame: u32) -> Self {
        Self { frame, shadows: BTreeMap::new(), ease: Easing::Linear, tween: false }
    }
}

/// **What the Shadow layer gives a shadow to by itself** — an object switched
/// on or off by hand keeps what it was given either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShadowCasters {
    /// Symbols, groups, rigs, texts, pictures and drawing objects; not single
    /// strokes and loose shapes (user 2026-12-24). See
    /// [`crate::Object::is_loose_artwork`].
    #[default]
    SymbolsAndObjects,
    /// Every stroke and shape too.
    Everything,
}

impl ShadowCasters {
    pub const ALL: [Self; 2] = [Self::SymbolsAndObjects, Self::Everything];

    pub fn label(self) -> &'static str {
        match self {
            Self::SymbolsAndObjects => "Symbols and objects",
            Self::Everything => "Everything",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::SymbolsAndObjects => "Symbols, groups, characters, text, pictures and drawing objects cast a shadow; single strokes and loose shapes do not",
            Self::Everything => "Every stroke and shape casts a shadow too",
        }
    }

    /// Does `object` cast one under this setting?
    pub fn takes(self, object: &crate::Object) -> bool {
        self == Self::Everything || !object.is_loose_artwork()
    }
}

/// The Shadow layer of a scene.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ShadowLayer {
    /// The layer is on the timeline (added with the Shadow button). Off, it
    /// draws nothing and its keys are kept for when it is added back.
    pub enabled: bool,
    /// Its row's eye: shadows drawn or not, the keys untouched.
    pub hidden: bool,
    /// Its row's padlock: no key is added, changed or removed.
    pub locked: bool,
    /// What casts without being switched on by hand.
    pub casters: ShadowCasters,
    keys: Vec<ShadowKey>,
}

impl ShadowLayer {
    /// Nothing to keep: never added, no keys, and nothing set.
    pub fn is_unused(&self) -> bool {
        !self.enabled && self.keys.is_empty() && self.casters == ShadowCasters::default()
    }

    /// Shadows are drawn: the layer is added and its eye is open.
    pub fn draws(&self) -> bool {
        self.enabled && !self.hidden
    }

    pub fn keys(&self) -> &[ShadowKey] {
        &self.keys
    }

    pub fn has_key_at(&self, frame: u32) -> bool {
        self.keys.iter().any(|k| k.frame == frame)
    }

    pub fn last_frame(&self) -> u32 {
        self.keys.last().map_or(0, |k| k.frame)
    }

    /// The keys, in frame order, one per frame — as a file stores them.
    pub fn from_keys(enabled: bool, hidden: bool, locked: bool, mut keys: Vec<ShadowKey>) -> Self {
        keys.sort_by_key(|k| k.frame);
        keys.dedup_by_key(|k| k.frame);
        Self { enabled, hidden, locked, casters: ShadowCasters::default(), keys }
    }

    /// Put `key` in, replacing any at its frame.
    pub fn set_key(&mut self, key: ShadowKey) {
        match self.keys.binary_search_by_key(&key.frame, |k| k.frame) {
            Ok(i) => self.keys[i] = key,
            Err(i) => self.keys.insert(i, key),
        }
    }

    /// Take the key at `frame` out. `false` when there was none.
    pub fn remove_key(&mut self, frame: u32) -> bool {
        let before = self.keys.len();
        self.keys.retain(|k| k.frame != frame);
        self.keys.len() != before
    }

    /// Every key after `frame` moved by `delta` frames — Insert Frame (`+1`)
    /// and Remove Frame (`-1`) on the row. A key moved onto `frame` or before
    /// it by a removal is dropped. `false` when nothing moved.
    pub fn shift_after(&mut self, frame: u32, delta: i32) -> bool {
        let mut changed = false;
        let mut kept = Vec::with_capacity(self.keys.len());
        for mut key in std::mem::take(&mut self.keys) {
            if key.frame > frame {
                let moved = key.frame as i64 + delta as i64;
                changed = true;
                if moved <= frame as i64 {
                    continue;
                }
                key.frame = moved as u32;
            }
            kept.push(key);
        }
        self.keys = kept;
        changed
    }

    /// **Every object's shadow at `frame`**: the key governing it, held; when
    /// that key is a tween, each object present in it and the next key blended
    /// by its ease, one in only the earlier key held; after the last key, the
    /// last key's; before the first, none.
    pub fn state_at(&self, frame: u32) -> BTreeMap<ObjectId, ObjectShadow> {
        self.state_at_in(frame, |_| None)
    }

    /// **Every object's shadow at `frame`, each kept to its own keyframe**
    /// (user 2026-12-01: "when I change the shadow position on a keyframe it
    /// also changes on other keyframes ... every keyframe has its own
    /// behaviour" — a sitting pose's shadow moved the standing pose's too).
    ///
    /// `span` gives the run of frames the object's own keyframe covers
    /// ([`crate::Scene::object_key_span`]). Two Shadow keys blend for an
    /// object only when both fall in that run; across a keyframe of the
    /// object's own — a new pose — its shadow holds instead, so the sitting
    /// pose does not drift towards the standing pose's shadow. An object with
    /// no span (off the stage) blends as [`Self::state_at`] does.
    pub fn state_at_in(&self, frame: u32, span: impl Fn(ObjectId) -> Option<KeySpan>) -> BTreeMap<ObjectId, ObjectShadow> {
        let at = self.keys.partition_point(|k| k.frame <= frame);
        let Some(before) = at.checked_sub(1).map(|i| &self.keys[i]) else {
            return BTreeMap::new();
        };
        let Some(after) = self.keys.get(at).filter(|_| before.tween) else {
            return before.shadows.clone();
        };
        let t = before.ease.apply(((frame - before.frame) as f64 / (after.frame - before.frame) as f64).clamp(0.0, 1.0));
        before
            .shadows
            .iter()
            .map(|(id, from)| {
                let blends = span(*id).is_none_or(|s| s.holds(before.frame) && s.holds(after.frame));
                let shadow = match after.shadows.get(id) {
                    Some(to) if blends => from.lerp(to, t),
                    _ => *from,
                };
                (*id, shadow)
            })
            .collect()
    }

    /// One object's shadow at `frame`, `None` when it has none there.
    pub fn shadow_at(&self, frame: u32, object: ObjectId) -> Option<ObjectShadow> {
        self.state_at(frame).remove(&object).filter(|s| s.on)
    }

    /// **The key a change at `frame` lands on.** With `make_key` (Animate's
    /// auto-keyframe, and always for a row with no keys yet) a key is made at
    /// `frame` from what the shadows show there; otherwise the key governing
    /// `frame` is changed. `None` while the row is locked.
    pub fn key_for_edit(&mut self, frame: u32, make_key: bool) -> Option<&mut ShadowKey> {
        if self.locked {
            return None;
        }
        let governing = self.keys.iter().rposition(|k| k.frame <= frame);
        if make_key || governing.is_none() {
            if !self.has_key_at(frame) {
                let shadows = self.state_at(frame);
                let ease = governing.map_or(Easing::Linear, |i| self.keys[i].ease);
                self.set_key(ShadowKey { frame, shadows, ease, tween: false });
            }
            return self.keys.iter_mut().find(|k| k.frame == frame);
        }
        governing.map(move |i| &mut self.keys[i])
    }

    /// **Set one object's shadow at `frame`**, through [`Self::key_for_edit`].
    /// `false` while the row is locked.
    pub fn set_shadow(&mut self, frame: u32, object: ObjectId, shadow: ObjectShadow, make_key: bool) -> bool {
        match self.key_for_edit(frame, make_key) {
            Some(key) => {
                key.shadows.insert(object, shadow);
                true
            }
            None => false,
        }
    }

    /// **The key a change to one object's shadow at `frame` lands on**, kept
    /// to the object's own keyframe `span`: the key at `frame` with
    /// `make_key` (auto-keyframe), else the key governing `frame` — but never
    /// a key from before the span. A pose with no Shadow key of its own yet
    /// gets one at its first frame, so the change is the whole pose's and the
    /// pose before keeps what it had. Without a span, as [`Self::key_for_edit`].
    pub fn edit_frame(&self, frame: u32, make_key: bool, span: Option<KeySpan>) -> u32 {
        let governing = self.keys.iter().rev().find(|k| k.frame <= frame).map(|k| k.frame);
        let Some(span) = span else {
            return if make_key { frame } else { governing.unwrap_or(frame) };
        };
        match governing.filter(|g| *g >= span.start) {
            None => span.start,
            Some(g) if !make_key => g,
            Some(_) => frame,
        }
    }

    /// **Where the next pose must be pinned before a change at `target`**:
    /// the end of `span` (the object's next keyframe) when no Shadow key lies
    /// after `target` up to it — that pose would otherwise go on showing the
    /// key being changed. `None` when nothing needs pinning.
    pub fn pin_frame(&self, target: u32, span: KeySpan) -> Option<u32> {
        let end = span.end?;
        (!self.keys.iter().any(|k| k.frame > target && k.frame <= end)).then_some(end)
    }

    /// **A key at `frame` holding `shown`** (what the shadows look like
    /// there), unless one is there already; its ease is the key before's.
    pub fn key_as_shown(&mut self, frame: u32, shown: BTreeMap<ObjectId, ObjectShadow>) {
        if self.has_key_at(frame) {
            return;
        }
        let ease = self.keys.iter().rev().find(|k| k.frame <= frame).map_or(Easing::Linear, |k| k.ease);
        self.set_key(ShadowKey { frame, shadows: shown, ease, tween: false });
    }

    /// One object's shadow set on the key at `frame`, which must exist.
    pub fn put_shadow(&mut self, frame: u32, object: ObjectId, shadow: ObjectShadow) -> bool {
        match self.keys.iter_mut().find(|k| k.frame == frame) {
            Some(key) if !self.locked => {
                key.shadows.insert(object, shadow);
                true
            }
            _ => false,
        }
    }

    /// **The Shadow row's tween**, on the key governing `frame`: `Some(ease)`
    /// makes the frames after it blend to the next key by `ease`, `None`
    /// removes the tween so the key holds again. `false` when locked or there
    /// is no key.
    pub fn set_tween_at(&mut self, frame: u32, ease: Option<Easing>) -> bool {
        if self.locked {
            return false;
        }
        match self.keys.iter_mut().rev().find(|k| k.frame <= frame) {
            Some(key) => {
                key.tween = ease.is_some();
                if let Some(ease) = ease {
                    key.ease = ease;
                }
                true
            }
            None => false,
        }
    }

    /// Drop the shadows of objects that no longer exist.
    pub fn retain_objects(&mut self, alive: impl Fn(ObjectId) -> bool) {
        for key in &mut self.keys {
            key.shadows.retain(|id, _| alive(*id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer_with(keys: &[(u32, f64)]) -> ShadowLayer {
        let mut layer = ShadowLayer { enabled: true, ..Default::default() };
        for &(frame, length) in keys {
            let mut key = ShadowKey::new(frame);
            key.shadows.insert(ObjectId(7), ObjectShadow { length, ..Default::default() });
            layer.set_key(key);
        }
        layer
    }

    #[test]
    fn shadows_blend_between_keys_and_hold_after_the_last() {
        let mut layer = layer_with(&[(0, 0.2), (10, 1.2)]);
        // Keys hold; the blend is asked for, as the row's Create Tween does.
        layer.set_tween_at(0, Some(Easing::Linear));
        let length = |f| layer.shadow_at(f, ObjectId(7)).map(|s| s.length);
        assert_eq!(length(0), Some(0.2));
        assert!((length(5).unwrap() - 0.7).abs() < 1e-9, "half way: {:?}", length(5));
        assert_eq!(length(10), Some(1.2));
        assert_eq!(length(40), Some(1.2), "held after the last key");
        assert!(layer_with(&[(5, 0.2)]).shadow_at(2, ObjectId(7)).is_none(), "nothing before the first key");
    }

    #[test]
    fn off_holds_and_a_missing_object_has_no_shadow() {
        let mut layer = layer_with(&[(0, 0.5), (10, 0.5)]);
        layer.set_shadow(10, ObjectId(7), ObjectShadow { on: false, ..Default::default() }, true);
        assert!(layer.shadow_at(9, ObjectId(7)).is_some(), "on until the key that turns it off");
        assert!(layer.shadow_at(10, ObjectId(7)).is_none());
        assert!(layer.shadow_at(3, ObjectId(8)).is_none(), "an object never given one");
    }

    #[test]
    fn an_edit_keys_the_playhead_or_changes_the_governing_key() {
        let mut layer = layer_with(&[(0, 0.2), (10, 1.2)]);
        let longer = ObjectShadow { length: 2.0, ..Default::default() };
        layer.set_shadow(5, ObjectId(7), longer, true);
        assert!(layer.has_key_at(5), "auto-keyframe keys the playhead");
        assert_eq!(layer.keys().len(), 3);
        let mut held = layer_with(&[(0, 0.2), (10, 1.2)]);
        held.set_shadow(5, ObjectId(7), longer, false);
        assert!(!held.has_key_at(5));
        assert_eq!(held.shadow_at(0, ObjectId(7)).unwrap().length, 2.0, "the governing key changed");
        held.locked = true;
        assert!(!held.set_shadow(5, ObjectId(7), ObjectShadow::default(), true), "locked");
    }

    #[test]
    fn inserting_and_removing_frames_moves_the_later_keys() {
        let mut layer = layer_with(&[(0, 0.2), (10, 1.2)]);
        assert!(layer.shift_after(4, 3));
        assert!(layer.has_key_at(13));
        assert!(layer.shift_after(4, -3));
        assert!(layer.has_key_at(10));
    }
}
