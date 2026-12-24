//! Frames and keyframes on a layer.
//!
//! # Animate's frame model, which this reproduces exactly
//!
//! A layer is a row of frames. A **keyframe** holds artwork and occupies every
//! frame up to the next keyframe, so the timeline is a sequence of spans rather
//! than a value per frame. A **blank keyframe** is a keyframe holding nothing —
//! distinct from "no frame at all", because it actively clears what the
//! previous keyframe was showing.
//!
//! Three states a frame can be in, and they are genuinely different:
//!
//! | State | Meaning |
//! |---|---|
//! | Beyond the span | The layer does not exist here; nothing is drawn |
//! | Inside a span | Shows the keyframe that started the span |
//! | A keyframe | Starts a new span, with its own artwork |
//!
//! Getting this wrong is not cosmetic: a `.fla` importer maps directly onto it,
//! and "empty" versus "absent" changes what a mask reveals.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::object::{Object, ObjectId};

/// A keyframe: artwork plus the frame it starts on.
#[derive(Debug, Clone, PartialEq)]
pub struct Keyframe {
    /// Zero-based frame this keyframe begins at.
    pub start: u32,
    /// Artwork, in paint order. Empty means a blank keyframe.
    pub objects: Arc<Vec<Arc<Object>>>,
    /// Optional frame label, shown in the timeline and used by scripts.
    pub label: Option<String>,
    /// A tween running from here to the next keyframe.
    pub tween: crate::tween::Tween,
    /// Per-property custom ease curves for that tween — Animate's Motion
    /// Editor, imported from `<tweens><CustomEase>`/`<Ease>`. `None` for the
    /// ordinary case, a plain `tween.easing` preset with nothing drawn by
    /// hand. Kept off `Tween` itself: see [`crate::tween::EasingSet`] for why.
    pub ease_curve: Option<crate::tween::EasingSet>,
    /// A sound starting here — Animate attaches sound to a keyframe rather
    /// than to a layer, so one layer can carry a whole scene's effects.
    pub sound: Option<crate::sound::SoundRef>,
    /// **This keyframe's colour effect** — alpha, brightness, tint or an
    /// advanced mix — over everything on it, on the stage and in the film. Its
    /// own, so dimming the fog on one keyframe leaves the keyframes before it
    /// as they were; with a tween to the next keyframe it blends across the
    /// span (see [`LayerTimeline::color_at`]). Identity for nearly every
    /// keyframe. Unlike the layer's alpha, which the export ignores.
    pub color: crate::ColorTransform,
    /// Written by the automation (breathing from Add Life, casting, a mood),
    /// not by hand; a move of the character carries across it.
    pub generated: bool,
    /// **Proof this keyframe is still exactly what the automation wrote**
    /// (KEEP_EDITS_AND_ACTING_PLAN A1): a fingerprint of the artwork and tween
    /// as written, so a later re-run can tell an untouched generated key from
    /// one the user has since moved, rotated, retimed or redrawn — without any
    /// edit route having to clear anything itself. `None` on every keyframe a
    /// person's own edit made or touched (copy, duplicate, insert-keyframe,
    /// and anything that is not automation).
    pub stamp: Option<GeneratedStamp>,
}

impl Keyframe {
    pub fn new(start: u32) -> Self {
        Self {
            start,
            objects: Arc::new(Vec::new()),
            label: None,
            tween: crate::tween::Tween::default(),
            ease_curve: None,
            sound: None,
            color: crate::ColorTransform::default(),
            generated: false,
            stamp: None,
        }
    }

    /// A keyframe that deliberately shows nothing.
    pub fn is_blank(&self) -> bool {
        self.objects.is_empty()
    }

    /// **A fingerprint of this keyframe's own artwork and tween**, stable
    /// across runs and platforms: two documents built the same way hash the
    /// same, and a save/load round trip hashes the same (`-0.0` reads as
    /// `0.0`). Per object: id, transform (rounded to 1e-3), pivot, visibility,
    /// locked, filters, blend, spatial, modifiers, text, turnaround (each
    /// only when not default), an instance's colour effect, symbol, first
    /// frame, loop mode and `sync_to_root`; a non-instance's shape proxy
    /// (kind, element count, bounds rounded to 1e-2) plus its real content —
    /// path points (rounded 1e-2, word by word rather than byte by byte),
    /// fill, stroke and blend for a shape, each child recursed into for a
    /// group, the pose for an armature, the handles for a warp. Plus the
    /// tween's kind, easing, extra rotations and orient-to-path, any custom
    /// ease curve, and the keyframe's own colour effect. Does not look at
    /// `start`, `label`, `sound`, `generated` or `stamp` itself — none of
    /// them are "the artwork" (KEEP_EDITS_AND_ACTING_PLAN R2).
    pub fn fingerprint(&self) -> u64 {
        let mut h = Fnv1a::new();
        h.u64(self.objects.len() as u64);
        for o in self.objects.iter() {
            fingerprint_object(&mut h, o);
        }
        h.u8(self.tween.kind as u8);
        fingerprint_easing(&mut h, self.tween.easing);
        h.i64(i64::from(self.tween.extra_rotations));
        h.bool(self.tween.orient_to_path);
        match &self.ease_curve {
            Some(set) => {
                h.u8(1);
                fingerprint_easing_set(&mut h, set);
            }
            None => h.u8(0),
        }
        fingerprint_color(&mut h, &self.color);
        h.finish()
    }

    /// Has nothing changed since the automation wrote this keyframe? `false`
    /// with no stamp at all — a keyframe a person's own edit ever touched.
    pub fn is_untouched(&self) -> bool {
        self.stamp.is_some_and(|s| s.hash == self.fingerprint())
    }
}

/// A keyframe's proof that it is still exactly what the automation wrote it
/// as (see [`Keyframe::fingerprint`] and [`Keyframe::is_untouched`]).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GeneratedStamp {
    /// The keyframe's [`Keyframe::fingerprint`] at the moment it was written.
    pub hash: u64,
    /// Where the character stood when this keyframe was written — the root
    /// layer's own [`crate::Affine`] coefficients, body/root layer only;
    /// `None` on every other keyframe, which has no placement of its own.
    pub placed: Option<[f64; 6]>,
    /// **The body object's own transform, exactly as written** (root/body
    /// key only; `None` everywhere else) — KEEP_EDITS_AND_ACTING_PLAN R4.
    /// Measured against the key's *current* own transform, this is what lets
    /// a later edit's real move be told apart from one that only turns the
    /// character about its own pivot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrote: Option<[f64; 6]>,
}

/// A small, explicit FNV-1a: stable across runs and platforms, unlike
/// `DefaultHasher` (randomised per process) or a native-endian `Hasher`.
struct Fnv1a(u64);

impl Fnv1a {
    fn new() -> Self {
        Self(0xcbf29ce484222325)
    }

    fn byte(&mut self, b: u8) {
        self.0 ^= u64::from(b);
        self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
    }

    fn bytes(&mut self, bs: &[u8]) {
        for &b in bs {
            self.byte(b);
        }
    }

    fn u8(&mut self, v: u8) {
        self.byte(v);
    }

    fn bool(&mut self, v: bool) {
        self.byte(u8::from(v));
    }

    fn u64(&mut self, v: u64) {
        self.bytes(&v.to_le_bytes());
    }

    fn i64(&mut self, v: i64) {
        self.u64(v as u64);
    }

    /// A float rounded onto a grid of `step` before hashing, so save/load and
    /// tiny arithmetic noise never change the hash, and `-0.0` hashes as `0.0`.
    fn rounded(&mut self, v: f64, step: f64) {
        let q = if v.is_finite() { (v / step).round() } else { 0.0 };
        self.i64(q as i64);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

fn fingerprint_color(h: &mut Fnv1a, c: &crate::ColorTransform) {
    for v in c.multiply {
        h.rounded(f64::from(v), 1e-3);
    }
    for v in c.add {
        h.rounded(f64::from(v), 1e-3);
    }
}

fn fingerprint_easing(h: &mut Fnv1a, easing: crate::tween::Easing) {
    use crate::tween::{EaseForm, Easing};
    let form = |f: EaseForm| f as u8;
    match easing {
        Easing::Linear => h.u8(0),
        Easing::Strength(a) => {
            h.u8(1);
            h.rounded(a, 1e-3);
        }
        Easing::CubicBezier { x1, y1, x2, y2 } => {
            h.u8(2);
            for v in [x1, y1, x2, y2] {
                h.rounded(v, 1e-3);
            }
        }
        Easing::Elastic { form: f, oscillations } => {
            h.u8(3);
            h.u8(form(f));
            h.rounded(oscillations, 1e-3);
        }
        Easing::Bounce { form: f, bounces } => {
            h.u8(4);
            h.u8(form(f));
            h.u64(u64::from(bounces));
        }
    }
}

/// The curve lists of an [`crate::tween::EasingSet`], each only when set.
fn fingerprint_easing_set(h: &mut Fnv1a, set: &crate::tween::EasingSet) {
    let curve = |h: &mut Fnv1a, c: &Option<std::sync::Arc<[buzz_geom::Point]>>| match c {
        Some(points) => {
            h.u8(1);
            h.u64(points.len() as u64);
            for p in points.iter() {
                h.rounded(p.x, 1e-3);
                h.rounded(p.y, 1e-3);
            }
        }
        None => h.u8(0),
    };
    curve(h, &set.all);
    curve(h, &set.position);
    curve(h, &set.rotation);
    curve(h, &set.scale);
}

/// Per-object part of [`Keyframe::fingerprint`] (KEEP_EDITS_AND_ACTING_PLAN R2).
fn fingerprint_object(h: &mut Fnv1a, o: &Object) {
    h.u64(o.id.0);
    for v in o.transform.as_coeffs() {
        h.rounded(v, 1e-3);
    }
    match o.pivot {
        Some(p) => {
            h.u8(1);
            h.rounded(p.x, 1e-3);
            h.rounded(p.y, 1e-3);
        }
        None => h.u8(0),
    }
    h.bool(o.visible);
    h.bool(o.locked);
    if o.filters.is_empty() {
        h.u8(0);
    } else {
        h.u8(1);
        for f in &o.filters {
            h.bytes(format!("{f:?}").as_bytes());
        }
    }
    if o.blend == buzz_fx::Blend::default() {
        h.u8(0);
    } else {
        h.u8(1);
        h.u8(o.blend as u8);
    }
    if o.spatial.is_flat() {
        h.u8(0);
    } else {
        h.u8(1);
        h.rounded(o.spatial.rotation_x, 1e-3);
        h.rounded(o.spatial.rotation_y, 1e-3);
        h.rounded(o.spatial.rotation_z, 1e-3);
        h.rounded(o.spatial.z, 1e-3);
    }
    if o.modifiers.is_empty() {
        h.u8(0);
    } else {
        h.u8(1);
        for m in &o.modifiers {
            h.bytes(format!("{m:?}").as_bytes());
        }
    }
    match &o.text {
        Some(t) => {
            h.u8(1);
            h.bytes(format!("{t:?}").as_bytes());
        }
        None => h.u8(0),
    }
    if o.turnaround.is_empty() {
        h.u8(0);
    } else {
        h.u8(1);
        h.bytes(format!("{:?}", o.turnaround.views()).as_bytes());
    }
    match o.instance() {
        Some(i) => {
            h.u8(1);
            h.u64(i.symbol.0);
            h.u64(u64::from(i.first_frame));
            h.u64(i.last_frame.map_or(0, |f| 1 + u64::from(f)));
            h.u8(i.loop_mode as u8);
            h.bool(i.sync_to_root);
            h.u8(i.placed_as.map_or(0, |k| 1 + k as u8));
            fingerprint_color(h, &i.color);
        }
        None => {
            h.u8(0);
            let (kind, elements) = shape_proxy_tag(&o.kind);
            h.u8(kind);
            h.u64(elements);
            let b = o.local_bounds();
            for v in [b.x0, b.y0, b.x1, b.y1] {
                h.rounded(v, 1e-2);
            }
            fingerprint_shape_kind(h, &o.kind);
        }
    }
}

/// `(kind tag, a cheap count of how much is on it)` for a non-instance
/// object, the shape proxy [`Keyframe::fingerprint`] uses in place of reading
/// its geometry in full.
fn shape_proxy_tag(kind: &crate::object::ObjectKind) -> (u8, u64) {
    use crate::object::ObjectKind;
    match kind {
        ObjectKind::Shape(s) => (0, s.path.elements().len() as u64),
        ObjectKind::Group(children) => (1, children.len() as u64),
        ObjectKind::Instance(_) => (2, 0),
        ObjectKind::Armature(a) => (3, a.armature.bones.len() as u64),
        ObjectKind::Warp(w) => (4, w.handles.len() as u64),
    }
}

/// **The real content** behind [`shape_proxy_tag`]'s cheap count
/// (KEEP_EDITS_AND_ACTING_PLAN R2): a shape's own path, fill, stroke and
/// blend; each child of a group, recursed into whole; an armature's pose (its
/// bones' own angles); a warp's handles, where the user has moved them.
fn fingerprint_shape_kind(h: &mut Fnv1a, kind: &crate::object::ObjectKind) {
    use crate::object::ObjectKind;
    match kind {
        ObjectKind::Shape(s) => fingerprint_shape_data(h, s),
        ObjectKind::Group(children) => {
            for c in children.iter() {
                fingerprint_object(h, c);
            }
        }
        ObjectKind::Armature(a) => {
            for b in &a.armature.bones {
                h.rounded(b.angle, 1e-3);
            }
        }
        ObjectKind::Warp(w) => {
            for handle in &w.handles {
                h.rounded(handle.current.x, 1e-2);
                h.rounded(handle.current.y, 1e-2);
            }
        }
        ObjectKind::Instance(_) => {}
    }
}

/// A shape's path (word by word, not byte by byte — a traced part can hold
/// thousands of points), fill, stroke and blend.
fn fingerprint_shape_data(h: &mut Fnv1a, s: &crate::object::ShapeData) {
    for el in s.path.elements() {
        fingerprint_path_el(h, *el);
    }
    h.u8(s.blend as u8);
    match &s.fill {
        Some(f) => {
            h.u8(1);
            h.u8(f.rule as u8);
            fingerprint_paint(h, &f.paint);
        }
        None => h.u8(0),
    }
    match &s.stroke {
        Some(st) => {
            h.u8(1);
            h.rounded(st.width, 1e-3);
            h.bool(st.hairline);
            h.u8(st.dash as u8);
            fingerprint_paint(h, &st.paint);
        }
        None => h.u8(0),
    }
}

fn fingerprint_path_el(h: &mut Fnv1a, el: buzz_geom::PathEl) {
    let pt = |h: &mut Fnv1a, p: buzz_geom::Point| {
        h.rounded(p.x, 1e-2);
        h.rounded(p.y, 1e-2);
    };
    match el {
        buzz_geom::PathEl::MoveTo(p) => {
            h.u8(0);
            pt(h, p);
        }
        buzz_geom::PathEl::LineTo(p) => {
            h.u8(1);
            pt(h, p);
        }
        buzz_geom::PathEl::QuadTo(a, b) => {
            h.u8(2);
            pt(h, a);
            pt(h, b);
        }
        buzz_geom::PathEl::CurveTo(a, b, c) => {
            h.u8(3);
            pt(h, a);
            pt(h, b);
            pt(h, c);
        }
        buzz_geom::PathEl::ClosePath => h.u8(4),
    }
}

/// A paint, reduced to the one colour it stands for — cheap, and enough to
/// catch a fill or stroke that visibly changed.
fn fingerprint_paint(h: &mut Fnv1a, p: &crate::object::Paint) {
    for v in p.color().components {
        h.rounded(f64::from(v), 1e-3);
    }
}

/// **Whether a scope with no stamp at all already counts as the user's own**
/// (A3/R1, KEEP_EDITS_AND_ACTING_PLAN): a character's body layers with not one
/// stamp between them, or a chart layer with none, were either hand-animated
/// or written by an older version, and the two cannot be told apart from the
/// keys alone. `Keep`: every one of them is the user's. `Replace`: today's
/// result (before A2) — none of them are, so the automation's own output
/// stands untouched. Does not affect a scope that holds even one stamp: there,
/// an unstamped or changed key is always the user's, whatever this says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Existing {
    Keep,
    Replace,
}

/// **A2's merge** (KEEP_EDITS_AND_ACTING_PLAN, R1 for `has_stamp`/`existing`):
/// `after` is one layer's keyframes once the automation has cleared and
/// rewritten `from..to`; `before` is the same layer exactly as it was before
/// any of that — the snapshot taken once, at the outermost call. Returns
/// `after` with the user's own keys put back, each exactly as it was,
/// replacing whatever the automation wrote on its frame.
///
/// `has_stamp` says whether the *scope* this layer belongs to holds even one
/// stamp after frame 0 — decided per character across every part layer for a
/// body layer, per chart layer for a mouth or lid, not from this one layer's
/// `before` alone (R1): a part layer with none of its own, in a character that
/// has some elsewhere, is still judged as if it did.
///
/// A **user key** is one of `before`'s own: `start > 0`, inside `from..to`,
/// not blank (a pose-switch blank keeps today's behaviour), and, with
/// `has_stamp`, not [`Keyframe::is_untouched`] (an unstamped key always
/// counts, whatever `existing` says — it must be the user's, since the
/// automation stamps everything it writes); without it, every key when
/// `existing` is [`Existing::Keep`], none when [`Existing::Replace`]. Shared
/// with [`merge_user_keys`]'s own predicate so a caller (A3's status line)
/// can count how many of `before`'s keys will be kept without redoing the
/// merge.
pub fn is_user_key(k: &Keyframe, from: u32, to: u32, has_stamp: bool, existing: Existing) -> bool {
    k.start > 0 && k.start >= from && k.start < to && !k.is_blank() && if has_stamp { !k.is_untouched() } else { existing == Existing::Keep }
}

/// Between two neighbouring user keys with nothing untouched in `before` between
/// them, the whole span is the user's: none of `after`'s keys there survive
/// either — only ever keys the automation itself just wrote, since `after` is
/// the result of a clear and a rewrite. A user key's own tween travels with
/// it; the key before it, in `after`, already tweens into whatever key
/// follows, so it keeps tweening into this one unmodified.
pub fn merge_user_keys(before: &[Keyframe], after: Vec<Keyframe>, from: u32, to: u32, has_stamp: bool, existing: Existing) -> Vec<Keyframe> {
    let user: Vec<&Keyframe> = before.iter().filter(|k| is_user_key(k, from, to, has_stamp, existing)).collect();
    if user.is_empty() {
        return after;
    }
    let cleared_spans: Vec<(u32, u32)> = user
        .windows(2)
        .filter(|w| !before.iter().any(|k| k.start > w[0].start && k.start < w[1].start && k.is_untouched()))
        .map(|w| (w[0].start, w[1].start))
        .collect();
    let mut out: Vec<Keyframe> = after
        .into_iter()
        .filter(|k| !cleared_spans.iter().any(|&(a, b)| k.start > a && k.start < b))
        .collect();
    for uk in &user {
        out.retain(|k| k.start != uk.start);
        out.push((*uk).clone());
    }
    out.sort_by_key(|k| k.start);
    out
}

/// What occupies a particular frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameKind {
    /// Past the end of the layer's span.
    Empty,
    /// A keyframe with artwork. Animate draws a filled circle.
    Keyframe,
    /// A keyframe with no artwork. Animate draws a hollow circle.
    BlankKeyframe,
    /// Continues the keyframe before it.
    Span,
    /// The last frame of a span. Animate draws a hollow rectangle.
    SpanEnd,
}

impl FrameKind {
    /// Is there a layer here at all?
    pub fn exists(self) -> bool {
        !matches!(self, Self::Empty)
    }

    /// Does a new keyframe start here?
    pub fn starts_keyframe(self) -> bool {
        matches!(self, Self::Keyframe | Self::BlankKeyframe)
    }
}

/// A tween and the stretch of frames it covers.
///
/// Returned by [`LayerTimeline::tween_span_at`], and the basis of the tinted
/// span with an arrow that the timeline draws.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TweenSpan {
    pub tween: crate::tween::Tween,
    /// Frame the tween starts on — always a keyframe.
    pub start: u32,
    /// Keyframe the tween runs to. `None` means there is not one, so the tween
    /// is broken and nothing will move.
    pub end: Option<u32>,
}

impl TweenSpan {
    /// Does this tween have somewhere to go?
    pub fn is_complete(&self) -> bool {
        self.end.is_some()
    }

    /// The last frame the tween covers, which is where the arrowhead goes.
    pub fn last_frame(&self, layer_length: u32) -> u32 {
        match self.end {
            Some(end) => end.saturating_sub(1),
            None => layer_length.saturating_sub(1),
        }
    }
}

/// Each graphic instance of `objects` starts on the frame it was showing
/// `elapsed` frames after the keyframe it was copied from (see
/// [`LayerTimeline::insert_keyframe_carrying_on`]).
fn carry_graphics_on(
    objects: &mut Arc<Vec<Arc<Object>>>,
    elapsed: u32,
    graphics: &std::collections::HashMap<crate::SymbolId, (crate::SymbolKind, u32)>,
) {
    let carried = |object: &Object| -> Option<u32> {
        let instance = object.instance()?;
        let (kind, length) = *graphics.get(&instance.symbol)?;
        if instance.sync_to_root || !instance.placed_as.unwrap_or(kind).follows_parent_timeline() {
            return None;
        }
        let shown = instance.resolve_frame(kind, elapsed, length);
        (shown != instance.first_frame).then_some(shown)
    };
    // One inside a group plays on as a loose one does.
    fn any(object: &Object, carried: &dyn Fn(&Object) -> Option<u32>) -> bool {
        match &object.kind {
            crate::ObjectKind::Group(children) => children.iter().any(|c| any(c, carried)),
            _ => carried(object).is_some(),
        }
    }
    fn carry(object: &mut Arc<Object>, carried: &dyn Fn(&Object) -> Option<u32>) {
        if !any(object, carried) {
            return;
        }
        let shown = carried(object);
        match &mut Arc::make_mut(object).kind {
            crate::ObjectKind::Group(children) => children.iter_mut().for_each(|c| carry(c, carried)),
            crate::ObjectKind::Instance(instance) => {
                if let Some(shown) = shown {
                    instance.first_frame = shown;
                }
            }
            _ => {}
        }
    }
    if objects.iter().any(|o| any(o, &carried)) {
        for object in Arc::make_mut(objects).iter_mut() {
            carry(object, &carried);
        }
    }
}

/// A run of frames lifted off a layer by [`LayerTimeline::segment`], ready to
/// be written somewhere else with [`LayerTimeline::overwrite`].
///
/// Keyframes are kept whole — artwork, label, tween, ease curves and sound —
/// and re-based so the first starts at frame 0. Public so a move between
/// layers can give the artwork fresh object ids on the way.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameSegment {
    /// Sorted by `start`; the first always starts at 0.
    pub keyframes: Vec<Keyframe>,
    /// Frames the segment covers, at least 1.
    pub length: u32,
}

/// What a frame resolves to once tweening is taken into account.
///
/// Borrowed when untweened so the common path costs nothing; owned when a
/// tween had to synthesise the state.
#[derive(Debug)]
pub enum ResolvedFrame<'a> {
    Stored(&'a [Arc<Object>]),
    Tweened(Vec<Object>),
}

impl ResolvedFrame<'_> {
    pub fn len(&self) -> usize {
        match self {
            Self::Stored(objects) => objects.len(),
            Self::Tweened(objects) => objects.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Iterate whichever representation this is.
    pub fn iter(&self) -> Box<dyn Iterator<Item = &Object> + '_> {
        match self {
            Self::Stored(objects) => Box::new(objects.iter().map(|o| &**o)),
            Self::Tweened(objects) => Box::new(objects.iter()),
        }
    }

    /// Iterate, and say whether each object has a **stable identity**.
    ///
    /// Stored artwork is shared behind an `Arc` that survives every snapshot
    /// it is not edited in, so anything derived from it can be cached against
    /// that address. Tweened artwork is built fresh for the frame being drawn
    /// and has no identity to cache against — which is correct, because it is
    /// different geometry on every frame.
    pub fn iter_owned(&self) -> Box<dyn Iterator<Item = (&Object, Option<&Arc<Object>>)> + '_> {
        match self {
            Self::Stored(objects) => Box::new(objects.iter().map(|o| (&**o, Some(o)))),
            Self::Tweened(objects) => Box::new(objects.iter().map(|o| (o, None))),
        }
    }
}

/// A layer's frames.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerTimeline {
    /// Sorted by `start`, always non-empty, always beginning at frame 0.
    keyframes: Vec<Keyframe>,
    /// Number of frames the layer occupies. At least 1.
    length: u32,
}

impl Default for LayerTimeline {
    fn default() -> Self {
        // Animate gives a new layer one blank keyframe at frame 1.
        Self {
            keyframes: vec![Keyframe::new(0)],
            length: 1,
        }
    }
}

impl LayerTimeline {
    pub fn new() -> Self {
        Self::default()
    }

    /// Frames occupied, at least 1.
    pub fn length(&self) -> u32 {
        self.length
    }

    pub fn keyframes(&self) -> &[Keyframe] {
        &self.keyframes
    }

    pub fn keyframe_count(&self) -> usize {
        self.keyframes.len()
    }

    /// Index of the keyframe governing `frame`, if the layer reaches it.
    fn index_at(&self, frame: u32) -> Option<usize> {
        if frame >= self.length {
            return None;
        }
        // `partition_point` finds the first keyframe starting after `frame`.
        let after = self.keyframes.partition_point(|k| k.start <= frame);
        after.checked_sub(1)
    }

    /// The keyframe shown at `frame`.
    pub fn keyframe_at(&self, frame: u32) -> Option<&Keyframe> {
        self.index_at(frame).and_then(|i| self.keyframes.get(i))
    }

    /// Artwork shown at `frame`. Empty beyond the span or on a blank keyframe.
    ///
    /// **Untweened**: this is the keyframe's stored artwork. Use
    /// [`Self::resolved_at`] for what should actually be drawn.
    pub fn objects_at(&self, frame: u32) -> &[Arc<Object>] {
        match self.keyframe_at(frame) {
            Some(k) => &k.objects,
            None => &[],
        }
    }

    /// Artwork to draw at `frame`, with any tween applied.
    ///
    /// Returns borrowed objects when there is no tween, so the common case
    /// allocates nothing; a tween has to build new objects because the
    /// interpolated state does not exist anywhere in the document.
    pub fn resolved_at(&self, at: impl crate::time::AtTime) -> ResolvedFrame<'_> {
        self.resolved_at_with_reference(at, None)
    }

    /// [`Self::resolved_at`], interpolated in another space and back —
    /// Phase A3, for a layer that follows a rig parent whose rest pose is not
    /// a similarity. `None` is exactly [`Self::resolved_at`]; see
    /// [`crate::tween::interpolate_objects`] for what `frame_of_reference`
    /// does. [`crate::LayerStack::resolved_at_rigged`] is what passes it.
    pub fn resolved_at_with_reference(
        &self,
        at: impl crate::time::AtTime,
        frame_of_reference: Option<buzz_geom::Affine>,
    ) -> ResolvedFrame<'_> {
        let Some(index) = self.index_at(at.frame()) else {
            return ResolvedFrame::Stored(&[]);
        };
        let keyframe = &self.keyframes[index];

        if !keyframe.tween.is_active() {
            return ResolvedFrame::Stored(&keyframe.objects);
        }

        // The tween runs to the next keyframe, or to the end of the span if
        // this is the last one.
        let Some(next) = self.keyframes.get(index + 1) else {
            return ResolvedFrame::Stored(&keyframe.objects);
        };

        let span = next.start.saturating_sub(keyframe.start);
        if span == 0 {
            return ResolvedFrame::Stored(&keyframe.objects);
        }
        // Continuous in time, not in frames: with the shutter open between two
        // frames a tween is *between* them too, which is the motion the smear
        // is made of. On a whole frame this is the same division it always was.
        let progress = (at.as_time() - keyframe.start as f64) / span as f64;
        if progress <= 0.0 {
            return ResolvedFrame::Stored(&keyframe.objects);
        }

        ResolvedFrame::Tweened(crate::tween::interpolate_objects(
            &keyframe.objects,
            &next.objects,
            &keyframe.tween,
            keyframe.ease_curve.as_ref(),
            progress,
            frame_of_reference,
        ))
    }

    /// Set the tween on the keyframe governing `frame`.
    pub fn set_tween(&mut self, frame: u32, tween: crate::tween::Tween) -> bool {
        match self.keyframe_at_mut(frame) {
            Some(k) => {
                k.tween = tween;
                true
            }
            None => false,
        }
    }

    /// The tween on the keyframe governing `frame`.
    pub fn tween_at(&self, frame: u32) -> crate::tween::Tween {
        self.keyframe_at(frame).map(|k| k.tween).unwrap_or_default()
    }

    /// The tween governing `frame`, together with the frames it runs between.
    ///
    /// Returns `None` where no tween is set. The `end` is `None` when the
    /// tween has no following keyframe — it is *broken*, interpolating towards
    /// nothing, and [`Self::resolved_at`] holds the keyframe instead of
    /// animating. That case is worth distinguishing rather than hiding,
    /// because it is the usual reason a tween that was just created does not
    /// appear to do anything; Animate draws it as a dashed line.
    pub fn tween_span_at(&self, frame: u32) -> Option<TweenSpan> {
        let index = self.index_at(frame)?;
        let keyframe = &self.keyframes[index];
        if !keyframe.tween.is_active() {
            return None;
        }
        Some(TweenSpan {
            tween: keyframe.tween,
            start: keyframe.start,
            end: self.keyframes.get(index + 1).map(|k| k.start),
        })
    }

    /// What the timeline draws at `frame`.
    ///
    /// Binary search, not a linear scan: the timeline calls this once **per
    /// cell**, up to thousands of columns times every layer, so a linear walk of
    /// the layer's keyframes here is the difference between a responsive grid and
    /// a frozen one on a long document. Keyframes are sorted by `start`
    /// ([`Self::from_parts`] guarantees it), so an exact-start lookup is a
    /// `binary_search`.
    pub fn frame_kind(&self, frame: u32) -> FrameKind {
        if frame >= self.length {
            return FrameKind::Empty;
        }
        if let Ok(index) = self.keyframes.binary_search_by_key(&frame, |k| k.start) {
            return if self.keyframes[index].is_blank() {
                FrameKind::BlankKeyframe
            } else {
                FrameKind::Keyframe
            };
        }
        if frame + 1 == self.length {
            FrameKind::SpanEnd
        } else {
            FrameKind::Span
        }
    }

    /// Is `frame` the start of a keyframe? Binary search, for the same reason
    /// [`Self::frame_kind`] is.
    pub fn is_keyframe(&self, frame: u32) -> bool {
        self.keyframes
            .binary_search_by_key(&frame, |k| k.start)
            .is_ok()
    }

    /// Frame the keyframe governing `frame` starts on.
    pub fn keyframe_start(&self, frame: u32) -> Option<u32> {
        self.keyframe_at(frame).map(|k| k.start)
    }

    /// Mutable access to the keyframe governing `frame`.
    ///
    /// Edits land on the keyframe that owns the frame, so drawing on frame 7
    /// of a span that began at frame 5 modifies frame 5's artwork — which is
    /// what Animate does.
    pub fn keyframe_at_mut(&mut self, frame: u32) -> Option<&mut Keyframe> {
        let index = self.index_at(frame)?;
        self.keyframes.get_mut(index)
    }

    // -- editing operations, matching Animate's shortcuts -------------------

    /// **F5** — extend the layer so `frame` exists.
    ///
    /// Returns false if it already did.
    pub fn insert_frame(&mut self, frame: u32) -> bool {
        let needed = frame.saturating_add(1);
        if needed <= self.length {
            // Inserting inside the span pushes everything after it along.
            self.shift_keyframes_from(frame, 1);
            self.length += 1;
            return true;
        }
        self.length = needed;
        true
    }

    /// **Shift+F5** — remove `frame`, pulling later frames back.
    pub fn remove_frame(&mut self, frame: u32) -> bool {
        if frame >= self.length || self.length <= 1 {
            return false;
        }
        // A keyframe sitting exactly here goes with the frame.
        self.keyframes.retain(|k| k.start != frame || k.start == 0);
        self.shift_keyframes_from(frame + 1, -1);
        self.length -= 1;
        true
    }

    // -- whole selections, as Animate edits them -----------------------------
    //
    // Each of these is what Adobe Animate 2023 answered for the same layer and
    // the same selection (`buzz-app/tests/animate/*.json`, 2026-12-24). They
    // are not the one-frame edits above repeated over a range: that removed
    // the wrong drawing, or extended the wrong one.

    /// **F5 with `first..=last` selected**: that many frames more in the span
    /// `first` is in. Its keyframe stays put, whatever follows moves along.
    /// Selected past the layer's end, the layer is made to reach `last`.
    pub fn insert_frames_in(&mut self, first: u32, last: u32) -> bool {
        if last < first {
            return false;
        }
        if last >= self.length {
            self.length = last + 1;
            return true;
        }
        self.insert_frames_at(first, last - first + 1)
    }

    /// `count` frames more in the span holding `frame`.
    pub fn insert_frames_at(&mut self, frame: u32, count: u32) -> bool {
        if count == 0 {
            return false;
        }
        if frame >= self.length {
            self.length = frame + count;
            return true;
        }
        for k in &mut self.keyframes {
            if k.start > frame {
                k.start += count;
            }
        }
        self.length += count;
        true
    }

    /// **Shift+F5 with `first..=last` selected**: exactly those frames go. A
    /// keyframe among them whose span goes on after `last` keeps its drawing
    /// for the frames that are left. A layer keeps one frame.
    pub fn remove_frames_in(&mut self, first: u32, last: u32) -> bool {
        if first >= self.length || last < first {
            return false;
        }
        let last = last.min(self.length - 1);
        let count = last - first + 1;
        if count >= self.length {
            if self.length == 1 {
                return false;
            }
            *self = Self::new();
            return true;
        }
        // The keyframe in force just after the range, when it began inside it.
        let survivor = (last + 1 < self.length)
            .then(|| self.keyframe_start(last + 1))
            .flatten()
            .filter(|s| (first..=last).contains(s));
        self.keyframes.retain(|k| !(first..=last).contains(&k.start) || Some(k.start) == survivor);
        for k in &mut self.keyframes {
            if Some(k.start) == survivor {
                k.start = first;
            } else if k.start > last {
                k.start -= count;
            }
        }
        self.length -= count;
        true
    }

    /// **Shift+F6 with `first..=last` selected**: the keyframes starting there
    /// become frames of the drawing before them. With nothing before them (the
    /// layer's first keyframe is among them) the next keyframe left takes
    /// their frames; with none left, the layer is blank.
    pub fn clear_keyframes_in(&mut self, first: u32, last: u32) -> bool {
        let before = self.keyframes.len();
        self.keyframes.retain(|k| !(first..=last).contains(&k.start));
        if self.keyframes.len() == before {
            return false;
        }
        match self.keyframes.first_mut() {
            Some(k) => k.start = 0,
            None => self.keyframes.push(Keyframe::new(0)),
        }
        true
    }

    /// **Clear Frames with `first..=last` selected**: those frames show
    /// nothing, and the frames after them go on showing what they showed.
    pub fn clear_frames_in(&mut self, first: u32, last: u32) -> bool {
        if first >= self.length || last < first {
            return false;
        }
        let last = last.min(self.length - 1);
        if (first..=last).all(|f| self.keyframe_at(f).is_none_or(Keyframe::is_blank)) {
            return false;
        }
        self.blank_range(first, last);
        true
    }

    /// **Reverse Frames with `first..=last` selected**: the drawings the
    /// selection touches play back to front, each for as long as it did, and
    /// a tween between two of them stays between those two. Fewer than two
    /// drawings, and there is nothing to reverse.
    pub fn reverse_frames_in(&mut self, first: u32, last: u32) -> bool {
        let last = last.min(self.length.saturating_sub(1));
        let (Some(a), Some(b)) = (self.index_at(first), self.index_at(last)) else {
            return false;
        };
        if b <= a {
            return false;
        }
        let start = self.keyframes[a].start;
        let end = self.keyframes.get(b + 1).map_or(self.length, |k| k.start);
        let old: Vec<Keyframe> = self.keyframes[a..=b].to_vec();
        let until = |i: usize| old.get(i + 1).map_or(end, |k| k.start);
        let mut at = start;
        let mut new = Vec::with_capacity(old.len());
        for i in (0..old.len()).rev() {
            let mut key = old[i].clone();
            let length = until(i) - old[i].start;
            key.start = at;
            // The tween that led *to* this drawing now leads on from it.
            let (tween, curve) = i.checked_sub(1).map(|p| (old[p].tween, old[p].ease_curve.clone())).unwrap_or_default();
            key.tween = tween;
            key.ease_curve = curve;
            at += length;
            new.push(key);
        }
        self.keyframes.splice(a..=b, new);
        true
    }

    /// **F6** — insert a keyframe at `frame`, carrying the previous artwork.
    ///
    /// Duplicating the content is the point: F6 is how you make a copy to
    /// modify, whereas F7 starts from nothing.
    pub fn insert_keyframe(&mut self, frame: u32) -> bool {
        self.insert_keyframe_in(frame, None)
    }

    /// [`Self::insert_keyframe`] with a rig parent's rest pose as the frame of
    /// reference, so a key put inside a tween holds what the frame drew.
    pub fn insert_keyframe_with_reference(&mut self, frame: u32, reference: Option<buzz_geom::Affine>) -> bool {
        self.insert_keyframe_in(frame, reference)
    }

    /// [`Self::insert_keyframe`], the tweened state worked out in the space of
    /// `reference` (the lead's rest pose, as `resolved_at_rigged` does) so the
    /// new key holds exactly what the frame drew.
    fn insert_keyframe_in(&mut self, frame: u32, reference: Option<buzz_geom::Affine>) -> bool {
        if self.is_keyframe(frame) {
            return false;
        }
        // **Inside a tween, the tween is split, not lost** (user 2026-11-21:
        // "if I have a classic tween between two positions and in that I put
        // keyframes, the classic tween is getting removed; it shall use those
        // as keyframes and do the tween between them"). As Animate's F6
        // does: the new keyframe holds the tweened state at `frame` and
        // carries the tween on to the next keyframe, so both halves still
        // tween and nothing moves until it is changed.
        let split = self.index_at(frame).and_then(|i| {
            let k = &self.keyframes[i];
            // With no later keyframe yet the tween is carried on too, so the
            // next keyframe added tweens from this one (Animate 2023).
            k.tween.is_active().then(|| (k.tween, k.ease_curve.clone()))
        });
        let objects = match (&split, self.resolved_at_with_reference(frame, reference)) {
            (Some(_), ResolvedFrame::Tweened(tweened)) => Arc::new(tweened.into_iter().map(Arc::new).collect()),
            _ => self.keyframe_at(frame).map(|k| Arc::clone(&k.objects)).unwrap_or_default(),
        };
        let (tween, ease_curve) = split.unwrap_or_default();
        // F6 keeps the look of the frame it was pressed on, colour effect
        // included.
        let color = self.color_at(frame);

        self.length = self.length.max(frame + 1);
        self.push_keyframe(Keyframe {
            start: frame,
            objects,
            label: None,
            tween,
            ease_curve,
            // A duplicated keyframe does *not* duplicate its sound: F6 on a
            // dialogue layer would otherwise start the whole take again from
            // the new frame, on top of the one already playing.
            sound: None,
            color,
            generated: false,
            stamp: None,
        });
        true
    }

    /// **F6 with the graphics carrying on**: [`Self::insert_keyframe`], and
    /// then each graphic instance on the new keyframe starts on the frame it
    /// was showing there, so it goes on playing rather than jumping back to
    /// where the keyframe it was copied from started (user 2026-11-20: "on
    /// each frame unless I change it, the frame number of the object shall be
    /// matched to the current frame number"). An instance matched to the
    /// frame number keeps matching; one set to another frame on purpose keeps
    /// its offset. As Animate's F6 does.
    ///
    /// `graphics` is each graphic symbol's length — a movie clip, which shows
    /// its first frame whatever the timeline does, is left alone, as is a
    /// Single Frame instance (it already shows the same frame) and one locked
    /// to the root timeline.
    pub fn insert_keyframe_carrying_on(&mut self, frame: u32, graphics: &std::collections::HashMap<crate::SymbolId, (crate::SymbolKind, u32)>) -> bool {
        self.insert_keyframe_carrying_on_in(frame, graphics, None)
    }

    fn insert_keyframe_carrying_on_in(
        &mut self,
        frame: u32,
        graphics: &std::collections::HashMap<crate::SymbolId, (crate::SymbolKind, u32)>,
        reference: Option<buzz_geom::Affine>,
    ) -> bool {
        let start = self.keyframe_start(frame).filter(|s| *s < frame);
        if !self.insert_keyframe_in(frame, reference) {
            return false;
        }
        let Some(start) = start else {
            return true;
        };
        if let Some(key) = self.keyframes.iter_mut().find(|k| k.start == frame) {
            carry_graphics_on(&mut key.objects, frame - start, graphics);
        }
        true
    }

    /// The keyframe colour effect in force at `frame`: the owning keyframe's
    /// own, or — when that keyframe tweens into the next — the way between the
    /// two, so a tweened fade or brighten is gradual and not a jump at the next
    /// keyframe. Identity where there is no keyframe.
    pub fn color_at(&self, frame: u32) -> crate::ColorTransform {
        let keys = self.keyframes();
        let Some(index) = keys.iter().rposition(|k| k.start <= frame) else {
            return crate::ColorTransform::default();
        };
        let key = &keys[index];
        if key.tween.kind != crate::tween::TweenKind::None
            && let Some(next) = keys.get(index + 1)
            && next.start > key.start
        {
            let t = (frame - key.start) as f32 / (next.start - key.start) as f32;
            return key.color.lerp(&next.color, t.clamp(0.0, 1.0));
        }
        key.color
    }

    /// The alpha part of [`Self::color_at`].
    pub fn alpha_at(&self, frame: u32) -> f32 {
        self.color_at(frame).multiply[3].clamp(0.0, 1.0)
    }

    /// Set the colour effect of the keyframe owning `frame` — making `frame`
    /// a keyframe first when `own` is set and it is not one, so the change
    /// starts there and the frames before keep theirs. False when nothing
    /// changed.
    pub fn set_color(&mut self, frame: u32, color: crate::ColorTransform, own: bool) -> bool {
        if own && !self.is_keyframe(frame) && frame < self.length {
            self.insert_keyframe(frame);
        }
        match self.keyframe_at_mut(frame) {
            Some(key) if key.color != color => {
                key.color = color;
                true
            }
            _ => false,
        }
    }

    /// Set only the alpha of that keyframe's colour effect, keeping the rest.
    pub fn set_alpha(&mut self, frame: u32, alpha: f32, own: bool) -> bool {
        let mut color = self.color_at(frame);
        color.multiply[3] = alpha.clamp(0.0, 1.0);
        self.set_color(frame, color, own)
    }

    /// Set only the brightness of that keyframe's colour effect, keeping its
    /// alpha.
    pub fn set_brightness(&mut self, frame: u32, amount: f32, own: bool) -> bool {
        let color = self.color_at(frame).with_brightness(amount);
        self.set_color(frame, color, own)
    }

    /// **F7** — insert an empty keyframe at `frame`.
    pub fn insert_blank_keyframe(&mut self, frame: u32) -> bool {
        if self.is_keyframe(frame) {
            // Turning an existing keyframe blank is still a useful action.
            if let Some(k) = self.keyframes.iter_mut().find(|k| k.start == frame) {
                k.objects = Arc::new(Vec::new());
                return true;
            }
            return false;
        }
        self.length = self.length.max(frame + 1);
        self.push_keyframe(Keyframe::new(frame));
        true
    }

    /// **Shift+F6** — remove the keyframe **governing** `frame`.
    ///
    /// Its frames merge into the preceding keyframe's span. Frame 0's keyframe
    /// cannot be removed; a layer must always start with one.
    ///
    /// # Governing, not standing exactly on
    ///
    /// This used to require the playhead to be on the keyframe's own first
    /// frame and did nothing otherwise. A keyframe running from 5 to 12 is one
    /// drawing, and the animator standing on frame 8 is standing on it — every
    /// other frame operation here agrees, which is why drawing on frame 8
    /// edits frame 5's artwork (see [`Self::keyframe_at_mut`]). Clear Keyframe
    /// was the one that did not, so pressing Shift+F6 anywhere but the first
    /// frame of a span silently did nothing at all. That is the "clear keyframe
    /// is not working" report.
    pub fn clear_keyframe(&mut self, frame: u32) -> bool {
        let Some(start) = self.keyframe_start(frame) else {
            return false;
        };
        if start == 0 {
            return false;
        }
        self.keyframes.retain(|k| k.start != start);
        true
    }

    /// **Clear Frames** on one frame: see [`Self::clear_frames_in`].
    pub fn clear_frames(&mut self, frame: u32) -> bool {
        self.clear_frames_in(frame, frame)
    }

    /// **Re-expose this layer on `step`s** — animation "on twos", or threes.
    ///
    /// # What it is
    ///
    /// A drawing that changes every frame is animated *on ones*. Most hand-drawn
    /// animation is *on twos*: each drawing is held for two frames, which halves
    /// the drawings and, at twenty-four a second, is what a great deal of
    /// animation people admire actually looks like. Threes are common for slow
    /// or distant action.
    ///
    /// This keeps the keyframe at the start of the range and every `step`th one
    /// after it, and hands the frames in between back to the drawing before them.
    /// **Nothing is deleted that was not a keyframe**, and no artwork is thrown
    /// away by re-exposing a range twice — the drawings that remain are the ones
    /// that were on the kept frames.
    ///
    /// # Why it is destructive at all
    ///
    /// The dropped keyframes' artwork does go. There is no way to hold a drawing
    /// for two frames while also keeping the one it replaced, and pretending
    /// otherwise — a "hidden" copy — would be a second answer to what is on a
    /// frame. Undo is the safety net, as it is for every other frame operation.
    ///
    /// Returns how many keyframes were dropped. `step` below two does nothing:
    /// on ones is what the layer already is.
    pub fn expose_on(&mut self, from: u32, to: u32, step: u32) -> usize {
        if step < 2 || to < from {
            return 0;
        }
        let doomed: Vec<u32> = self
            .keyframes
            .iter()
            .map(|k| k.start)
            .filter(|start| {
                *start > from
                    && *start <= to
                    // Kept: the ones that land on the beat of the step, counted
                    // from the start of the range rather than from frame zero,
                    // so re-exposing a range keeps the drawing it starts with.
                    && (*start - from) % step != 0
            })
            .collect();

        let mut dropped = 0;
        for frame in doomed {
            if self.clear_keyframe(frame) {
                dropped += 1;
            }
        }
        dropped
    }

    /// **Reverse Frames** on the whole layer: see [`Self::reverse_frames_in`].
    pub fn reverse_frames(&mut self) -> bool {
        self.reverse_frames_in(0, self.length.saturating_sub(1))
    }

    /// The artwork on the keyframe governing `frame`, for copying.
    pub fn frame_contents(&self, frame: u32) -> Option<Vec<Arc<Object>>> {
        self.keyframe_at(frame).map(|k| k.objects.as_ref().clone())
    }

    pub fn set_objects(&mut self, frame: u32, objects: Vec<Arc<Object>>) -> bool {
        match self.keyframe_at_mut(frame) {
            Some(k) => {
                k.objects = Arc::new(objects);
                true
            }
            None => false,
        }
    }

    /// Add an object to the keyframe governing `frame`.
    pub fn push_object(&mut self, frame: u32, object: Arc<Object>) -> bool {
        match self.keyframe_at_mut(frame) {
            Some(k) => {
                Arc::make_mut(&mut k.objects).push(object);
                true
            }
            None => false,
        }
    }

    /// Add an object **behind** everything else on the frame — first in the
    /// stored order, so it paints first and lands at the back.
    ///
    /// What a paint-bucket fill wants: the colour goes under the lines it was
    /// poured between, exactly as Animate places a fill behind its strokes.
    pub fn insert_object_behind(&mut self, frame: u32, object: Arc<Object>) -> bool {
        match self.keyframe_at_mut(frame) {
            Some(k) => {
                Arc::make_mut(&mut k.objects).insert(0, object);
                true
            }
            None => false,
        }
    }

    /// Add an object to the keyframe governing `frame` at `index` in its
    /// stacking order (0 is the back); past the end it goes on top.
    pub fn insert_object_at_index(&mut self, frame: u32, index: usize, object: Arc<Object>) -> bool {
        match self.keyframe_at_mut(frame) {
            Some(k) => {
                let objects = Arc::make_mut(&mut k.objects);
                objects.insert(index.min(objects.len()), object);
                true
            }
            None => false,
        }
    }

    /// Remove an object from wherever it appears.
    pub fn remove_object(&mut self, id: ObjectId) -> Option<Arc<Object>> {
        for keyframe in &mut self.keyframes {
            if let Some(index) = keyframe.objects.iter().position(|o| o.id == id) {
                return Some(Arc::make_mut(&mut keyframe.objects).remove(index));
            }
        }
        None
    }

    /// Every object on the layer, across all keyframes.
    pub fn all_objects(&self) -> impl Iterator<Item = &Arc<Object>> {
        self.keyframes.iter().flat_map(|k| k.objects.iter())
    }

    /// Mutable access to every keyframe.
    ///
    /// Used to edit an object wherever it lives without first knowing its
    /// frame. Changing a keyframe's `start` through this would break the sorted
    /// invariant, so don't — use the insert and clear operations instead.
    pub fn keyframes_mut(&mut self) -> &mut [Keyframe] {
        &mut self.keyframes
    }

    /// Mutable artwork of the keyframe governing `frame`.
    pub fn objects_at_mut(&mut self, frame: u32) -> Option<&mut Vec<Arc<Object>>> {
        self.keyframe_at_mut(frame)
            .map(|k| Arc::make_mut(&mut k.objects))
    }

    /// Set the frame label for the keyframe governing `frame`.
    pub fn set_label(&mut self, frame: u32, label: Option<String>) -> bool {
        match self.keyframe_at_mut(frame) {
            Some(k) => {
                k.label = label;
                true
            }
            None => false,
        }
    }

    /// **Move Frames** — drag frames `first..=last` so they start at `to`.
    ///
    /// What Animate does when a frame selection is dragged sideways: the
    /// frames land at `to..=to + (last − first)` with their keyframes whole —
    /// artwork, label, tween, ease curves and sound — overwriting whatever was
    /// there; the place they left becomes **one blank keyframe** (unless
    /// `copy`, which leaves the source alone); and the frames after both the
    /// source and the destination keep showing the drawing they showed
    /// before. Frames after the destination that showed nothing become
    /// **ordinary frames of the moved drawing** rather than a blank keyframe —
    /// see [`Self::overwrite`].
    ///
    /// `last` is clamped to the layer's last frame. Returns `false`, changing
    /// nothing, when `to == first` or `first` is past the end of the layer.
    ///
    /// The composition of [`Self::segment`], [`Self::blank_range`] and
    /// [`Self::overwrite`] on one layer. A move **between** layers uses the
    /// same three calls across several, in the same order, so layers can
    /// trade frames.
    ///
    /// # Order matters
    ///
    /// The segment is taken before either write, and the destination is
    /// written after the source is blanked, so a move that overlaps itself
    /// (one frame to the right, say) keeps every moved frame.
    ///
    /// # Known limitation
    ///
    /// A range starting part-way through a span gets a keyframe synthesised at
    /// `first` the way F6 makes one: the span's stored drawing, no tween, no
    /// sound. Inside a tween that is the tween's start pose, not the
    /// in-between one shown on that frame — the editor's F6 does the same.
    pub fn move_frames(&mut self, first: u32, last: u32, to: u32, copy: bool) -> bool {
        if to == first {
            return false;
        }
        let Some(segment) = self.segment(first, last) else {
            return false;
        };
        if !copy {
            self.blank_range(first, last);
        }
        self.overwrite(to, &segment);
        true
    }

    /// The frames `first..=last`, keyframes whole, re-based to start at 0 —
    /// step one of [`Self::move_frames`], and read-only.
    ///
    /// A keyframe is synthesised at `first` when the range starts part-way
    /// through a span (F6's copy), so the segment always opens with a drawing.
    /// `last` is clamped to the layer's last frame; `None` when `first` is
    /// past the end or `last` is before `first`.
    pub fn segment(&self, first: u32, last: u32) -> Option<FrameSegment> {
        if first >= self.length || last < first {
            return None;
        }
        let last = last.min(self.length - 1);
        let mut source = self.clone();
        source.insert_keyframe(first);
        let keyframes = source
            .keyframes
            .into_iter()
            .filter(|k| k.start >= first && k.start <= last)
            .map(|mut k| {
                k.start -= first;
                k
            })
            .collect();
        Some(FrameSegment {
            keyframes,
            length: last - first + 1,
        })
    }

    /// **What the frames `first..=last` showed, as a segment to paste**
    /// (user 2026-12-18: pasted parts must draw where they were copied).
    ///
    /// [`Self::segment`], but a key made at `first` inside a span holds what
    /// that frame drew (tweened in the space of `reference`, the lead's rest
    /// pose, as `resolved_at_rigged` does) with its graphics carrying on; when
    /// the last key tweens on to a key past `last`, a key at `last` holds what
    /// that frame drew; and the last key has no tween out of it, so it does not
    /// tween on to whatever key follows where it lands. Labels, sounds and
    /// `generated` are left out.
    pub fn copied_span(
        &self,
        first: u32,
        last: u32,
        reference: Option<buzz_geom::Affine>,
        graphics: &std::collections::HashMap<crate::SymbolId, (crate::SymbolKind, u32)>,
    ) -> Option<FrameSegment> {
        if first >= self.length || last < first {
            return None;
        }
        let last = last.min(self.length - 1);
        let mut source = self.clone();
        // A tween that eases (a preset or a curve), turns or follows a path
        // cannot be cut in two and still draw the same frames, so where the
        // range cuts one, every frame of it inside the range becomes a key
        // holding exactly what it drew.
        let eased = |k: &Keyframe| {
            k.tween.is_active()
                && (!matches!(k.tween.easing, crate::tween::Easing::Linear)
                    || k.ease_curve.is_some()
                    || k.tween.extra_rotations != 0
                    || k.tween.orient_to_path)
        };
        let mut baked: Vec<Keyframe> = Vec::new();
        for (i, k) in self.keyframes.iter().enumerate() {
            let Some(next) = self.keyframes.get(i + 1) else { break };
            let (a, b) = (k.start, next.start);
            if !eased(k) || !((a < first && b > first) || (a < last && b > last)) {
                continue;
            }
            for f in (a + 1).max(first)..=(b - 1).min(last) {
                let mut objects = match self.resolved_at_with_reference(f, reference) {
                    ResolvedFrame::Stored(_) => Arc::clone(&k.objects),
                    ResolvedFrame::Tweened(tweened) => Arc::new(tweened.into_iter().map(Arc::new).collect()),
                };
                carry_graphics_on(&mut objects, f - a, graphics);
                baked.push(Keyframe {
                    objects,
                    color: self.color_at(f),
                    ..Keyframe::new(f)
                });
            }
        }
        for key in baked {
            source.push_keyframe(key);
        }
        source.insert_keyframe_carrying_on_in(first, graphics, reference);
        // The key governing `last` tweens on to a key past it: `last` gets a
        // key of its own, holding what it drew.
        let runs_on = source.index_at(last).is_some_and(|i| {
            let k = &source.keyframes[i];
            k.start != last && k.tween.is_active() && source.keyframes.get(i + 1).is_some_and(|n| n.start > last)
        });
        if runs_on {
            source.insert_keyframe_carrying_on_in(last, graphics, reference);
        }
        let mut keyframes: Vec<Keyframe> = source
            .keyframes
            .into_iter()
            .filter(|k| k.start >= first && k.start <= last)
            .map(|mut k| {
                k.start -= first;
                k.label = None;
                k.sound = None;
                k.generated = false;
                k.stamp = None;
                k
            })
            .collect();
        if let Some(end) = keyframes.last_mut() {
            end.tween = crate::tween::Tween::default();
            end.ease_curve = None;
        }
        Some(FrameSegment {
            keyframes,
            length: last - first + 1,
        })
    }

    /// **Write `segment` so it starts at `at`**, replacing the keys in
    /// `at..end` (user 2026-12-18): every key whole — tween, ease, colour —
    /// and the layer lengthened to at least `end`. No key is added after it:
    /// the last pasted drawing holds on. The key that was at `at` gives its
    /// label and sound to the new one. Frames before `at` are only cut at it.
    pub fn put_span(&mut self, at: u32, segment: &FrameSegment, end: u32) {
        let old = self
            .keyframes
            .iter()
            .find(|k| k.start == at)
            .map(|k| (k.label.clone(), k.sound.clone()));
        self.keyframes.retain(|k| k.start < at || k.start >= end);
        for keyframe in &segment.keyframes {
            let mut keyframe = keyframe.clone();
            keyframe.start += at;
            if keyframe.start == at
                && let Some((label, sound)) = &old
            {
                keyframe.label = label.clone();
                keyframe.sound = sound.clone();
            }
            self.push_keyframe(keyframe);
        }
        let length = self.length.max(end);
        *self = Self::from_parts(std::mem::take(&mut self.keyframes), length);
    }

    /// Make frames `first..=last` **one blank keyframe** — what a move leaves
    /// behind. The frame after the range keeps showing the drawing it showed,
    /// by being given a keyframe of its own first; one that showed nothing
    /// needs none, the blank keyframe already reaching it. `last` is clamped
    /// to the layer; nothing happens when `first` is past the end.
    pub fn blank_range(&mut self, first: u32, last: u32) {
        if first >= self.length || last < first {
            return;
        }
        let last = last.min(self.length - 1);
        if last + 1 < self.length && !self.shows_nothing(last + 1) {
            self.insert_keyframe(last + 1);
        }
        self.keyframes.retain(|k| k.start <= first || k.start > last);
        match self.keyframes.iter_mut().find(|k| k.start == first) {
            Some(k) => *k = Keyframe::new(first),
            None => self.push_keyframe(Keyframe::new(first)),
        }
    }

    /// Write `segment` so it starts at `to`, replacing whatever was there.
    ///
    /// What followed the destination keeps showing the drawing it showed (it
    /// is given a keyframe of its own first), frames before `to` are only cut
    /// at `to`, and the layer grows when the segment runs past its end.
    ///
    /// **Frames after it that showed nothing are not given a blank keyframe**
    /// (user 2026-11-17: "after movement the next frame becomes blank
    /// keyframe … let it be normal frame after the moved frames"): they
    /// become ordinary frames of the last moved keyframe, up to the layer's
    /// next keyframe, as frames dragged onto an empty stretch read. A blank
    /// keyframe the layer already had there stays.
    pub fn overwrite(&mut self, to: u32, segment: &FrameSegment) {
        let end = to.saturating_add(segment.length);
        if end < self.length && !self.shows_nothing(end) {
            self.insert_keyframe(end);
        }
        self.keyframes.retain(|k| k.start < to || k.start >= end);
        for keyframe in &segment.keyframes {
            let mut keyframe = keyframe.clone();
            keyframe.start += to;
            self.push_keyframe(keyframe);
        }
        let length = self.length.max(end);
        *self = Self::from_parts(std::mem::take(&mut self.keyframes), length);
    }

    /// **Start everything `frames` later**, with a blank span before it.
    ///
    /// How a placed asset lands on the frame the playhead is on rather than on
    /// frame 1: its keyframes, tweens, labels and sounds all move together, so
    /// it plays exactly as it did, just from here.
    pub fn delay(&mut self, frames: u32) {
        if frames == 0 {
            return;
        }
        for keyframe in &mut self.keyframes {
            keyframe.start += frames;
        }
        let length = self.length + frames;
        *self = Self::from_parts(std::mem::take(&mut self.keyframes), length);
    }

    /// **Start everything `frames` earlier** — [`Self::delay`] undone: what
    /// showed at `frames` shows at frame 0, and what came before it is gone.
    pub fn advance(&mut self, frames: u32) {
        if frames == 0 {
            return;
        }
        let mut kept: Vec<Keyframe> = Vec::new();
        let mut covering: Option<Keyframe> = None;
        for keyframe in &self.keyframes {
            if keyframe.start >= frames {
                let mut keyframe = keyframe.clone();
                keyframe.start -= frames;
                kept.push(keyframe);
            } else {
                covering = Some(keyframe.clone());
            }
        }
        if kept.first().map(|k| k.start) != Some(0)
            && let Some(mut first) = covering
        {
            first.start = 0;
            kept.insert(0, first);
        }
        let length = self.length.saturating_sub(frames).max(1);
        *self = Self::from_parts(kept, length);
    }

    /// Is `frame` an ordinary frame of a blank keyframe — nothing on it, and
    /// no keyframe of its own that a move should keep?
    fn shows_nothing(&self, frame: u32) -> bool {
        !self.is_keyframe(frame) && self.keyframe_at(frame).is_none_or(Keyframe::is_blank)
    }

    /// Rebuild from parts, for the importer and the loader.
    pub fn from_parts(mut keyframes: Vec<Keyframe>, length: u32) -> Self {
        keyframes.sort_by_key(|k| k.start);
        keyframes.dedup_by_key(|k| k.start);
        // A layer must begin with a keyframe at frame 0, or `objects_at` would
        // have nothing to show for the opening frames.
        if keyframes.first().map(|k| k.start) != Some(0) {
            keyframes.insert(0, Keyframe::new(0));
        }
        let highest = keyframes.last().map(|k| k.start).unwrap_or(0);
        Self {
            keyframes,
            length: length.max(highest + 1).max(1),
        }
    }

    fn push_keyframe(&mut self, keyframe: Keyframe) {
        let at = self.keyframes.partition_point(|k| k.start < keyframe.start);
        self.keyframes.insert(at, keyframe);
    }

    /// Move keyframes at or after `from` by `delta` frames.
    fn shift_keyframes_from(&mut self, from: u32, delta: i64) {
        for keyframe in &mut self.keyframes {
            if keyframe.start >= from && keyframe.start > 0 {
                let shifted = keyframe.start as i64 + delta;
                keyframe.start = shifted.max(1) as u32;
            }
        }
        self.keyframes.sort_by_key(|k| k.start);
        self.keyframes.dedup_by_key(|k| k.start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **Frame ▸ Alpha changes only its keyframe.** Set on a frame inside a
    /// span with `own` on, it makes that frame a keyframe and leaves the
    /// frames before at full strength; with a tween into the next keyframe
    /// it fades across the span instead of jumping.
    #[test]
    fn a_keyframes_alpha_is_its_own_and_tweens_to_the_next() {
        let mut timeline = LayerTimeline::default();
        timeline.insert_frame(29);
        assert_eq!(timeline.alpha_at(0), 1.0);

        assert!(timeline.set_alpha(10, 0.2, true));
        assert!(timeline.is_keyframe(10), "frame 10 became a keyframe of its own");
        assert_eq!(timeline.alpha_at(9), 1.0, "the frames before keep their alpha");
        assert!((timeline.alpha_at(10) - 0.2).abs() < 1e-6);
        assert!((timeline.alpha_at(29) - 0.2).abs() < 1e-6);

        // Without `own`, inside a span, it is that span's keyframe that changes.
        assert!(timeline.set_alpha(15, 0.5, false));
        assert!(!timeline.is_keyframe(15));
        assert!((timeline.alpha_at(10) - 0.5).abs() < 1e-6);

        // F6 keeps the alpha of the frame it is pressed on.
        timeline.insert_keyframe(20);
        assert!((timeline.alpha_at(20) - 0.5).abs() < 1e-6);
        assert!(timeline.set_alpha(20, 1.0, false));

        // A tween from 10 to 20 fades 0.5 → 1.0 across the span.
        timeline.keyframe_at_mut(10).unwrap().tween.kind = crate::tween::TweenKind::Classic;
        assert!((timeline.alpha_at(15) - 0.75).abs() < 1e-6, "half way through the fade");
        assert!((timeline.alpha_at(20) - 1.0).abs() < 1e-6);
    }

    /// **Brightness or tint on one keyframe** stays on that keyframe, and
    /// setting it keeps nothing of an alpha the keyframe had before — it is one
    /// colour effect, chosen by style.
    #[test]
    fn a_keyframes_colour_effect_is_its_own() {
        let mut timeline = LayerTimeline::default();
        timeline.insert_frame(29);
        let darker = crate::ColorTransform::brightness(-0.4);
        assert!(timeline.set_color(12, darker, true));
        assert!(timeline.color_at(11).is_identity(), "frames before are untouched");
        assert_eq!(timeline.color_at(12), darker);
        assert_eq!(timeline.color_at(29), darker);

        // Tweened into a plain keyframe at 22, it lightens back across the span.
        timeline.insert_keyframe(22);
        assert!(timeline.set_color(22, crate::ColorTransform::default(), false));
        timeline.keyframe_at_mut(12).unwrap().tween.kind = crate::tween::TweenKind::Classic;
        let half = timeline.color_at(17);
        assert!((half.add[0] - darker.add[0] / 2.0).abs() < 1e-6 || (half.multiply[0] - (1.0 + darker.multiply[0]) / 2.0).abs() < 1e-6);
    }
    use crate::object::ShapeData;
    use buzz_geom::Shape as _;
    use kurbo::Rect;
    use peniko::Color;

    fn object(id: u64) -> Arc<Object> {
        Arc::new(Object::shape(
            ObjectId(id),
            ShapeData::filled(Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9), Color::WHITE),
        ))
    }

    #[test]
    fn a_new_layer_has_one_blank_keyframe_like_animate() {
        let t = LayerTimeline::new();
        assert_eq!(t.length(), 1);
        assert_eq!(t.keyframe_count(), 1);
        assert_eq!(t.frame_kind(0), FrameKind::BlankKeyframe);
        assert_eq!(t.frame_kind(1), FrameKind::Empty);
    }

    /// The binary-search `frame_kind`/`is_keyframe` must agree with a plain
    /// linear scan for every frame, on a track big enough that the linear form
    /// was the timeline's freeze. This is the correctness pin for 1.1.
    #[test]
    fn frame_kind_binary_search_matches_a_linear_scan() {
        // A long track with ~2 000 keyframes at scattered starts, alternating
        // blank and filled so both keyframe kinds are exercised.
        let length = 10_000u32;
        let mut keyframes = Vec::new();
        let mut frame = 0u32;
        let mut i = 0u64;
        while frame < length {
            let mut k = Keyframe::new(frame);
            if i % 2 == 0 {
                k.objects = Arc::new(vec![object(i + 1)]);
            }
            keyframes.push(k);
            // Irregular gaps so spans and span-ends land at varied frames.
            frame += 1 + (i % 5) as u32;
            i += 1;
        }
        let track = LayerTimeline::from_parts(keyframes.clone(), length);

        // Linear reference, exactly the old implementation.
        let starts: std::collections::HashSet<u32> = keyframes.iter().map(|k| k.start).collect();
        let blanks: std::collections::HashSet<u32> = keyframes
            .iter()
            .filter(|k| k.is_blank())
            .map(|k| k.start)
            .collect();

        for f in 0..length + 5 {
            let expected = if f >= length {
                FrameKind::Empty
            } else if starts.contains(&f) {
                if blanks.contains(&f) {
                    FrameKind::BlankKeyframe
                } else {
                    FrameKind::Keyframe
                }
            } else if f + 1 == length {
                FrameKind::SpanEnd
            } else {
                FrameKind::Span
            };
            assert_eq!(track.frame_kind(f), expected, "frame_kind mismatch at {f}");
            assert_eq!(
                track.is_keyframe(f),
                starts.contains(&f),
                "is_keyframe mismatch at {f}"
            );
        }
    }

    #[test]
    fn a_keyframe_governs_every_frame_until_the_next() {
        let mut t = LayerTimeline::new();
        t.push_object(0, object(1));
        t.insert_frame(9);
        // A *blank* keyframe, so the two spans have unmistakably different
        // content. F6 would have copied frame 0's artwork here.
        t.insert_blank_keyframe(5);
        t.push_object(5, object(2));

        // Frames 0..4 show the first keyframe, 5..9 the second.
        assert_eq!(t.objects_at(0).len(), 1);
        assert_eq!(t.objects_at(4)[0].id, ObjectId(1));
        assert_eq!(t.objects_at(5).len(), 1);
        assert_eq!(t.objects_at(5)[0].id, ObjectId(2));
        assert_eq!(t.objects_at(9)[0].id, ObjectId(2));
        assert!(t.objects_at(10).is_empty(), "past the span");
    }

    /// The distinction that matters: nothing there versus deliberately empty.
    #[test]
    fn a_blank_keyframe_is_not_the_same_as_no_frame() {
        let mut t = LayerTimeline::new();
        t.push_object(0, object(1));
        t.insert_frame(9);
        t.insert_blank_keyframe(5);

        assert_eq!(t.frame_kind(5), FrameKind::BlankKeyframe);
        assert!(t.frame_kind(5).exists(), "the frame exists");
        assert!(t.objects_at(5).is_empty(), "but shows nothing");

        assert_eq!(t.frame_kind(20), FrameKind::Empty);
        assert!(!t.frame_kind(20).exists(), "this one does not exist at all");
    }

    #[test]
    fn frame_kinds_match_animates_drawing_conventions() {
        let mut t = LayerTimeline::new();
        t.push_object(0, object(1));
        t.insert_frame(4);

        assert_eq!(t.frame_kind(0), FrameKind::Keyframe, "filled circle");
        assert_eq!(t.frame_kind(1), FrameKind::Span);
        assert_eq!(t.frame_kind(4), FrameKind::SpanEnd, "hollow rectangle");
        assert_eq!(t.frame_kind(5), FrameKind::Empty);
    }

    /// F6 carries the artwork forward; F7 does not.
    #[test]
    fn f6_duplicates_content_and_f7_starts_empty() {
        let mut t = LayerTimeline::new();
        t.push_object(0, object(1));
        t.insert_frame(9);

        assert!(t.insert_keyframe(3));
        assert_eq!(t.objects_at(3).len(), 1, "F6 should carry the artwork");

        assert!(t.insert_blank_keyframe(6));
        assert!(t.objects_at(6).is_empty(), "F7 should start blank");
    }

    #[test]
    fn f6_on_an_existing_keyframe_does_nothing() {
        let mut t = LayerTimeline::new();
        assert!(!t.insert_keyframe(0), "frame 0 is already a keyframe");
        assert_eq!(t.keyframe_count(), 1);
    }

    #[test]
    fn f5_extends_the_span() {
        let mut t = LayerTimeline::new();
        assert_eq!(t.length(), 1);
        t.insert_frame(9);
        assert_eq!(t.length(), 10);
        assert_eq!(t.frame_kind(9), FrameKind::SpanEnd);
    }

    #[test]
    fn inserting_a_frame_inside_a_span_pushes_later_keyframes_along() {
        let mut t = LayerTimeline::new();
        t.insert_frame(9);
        t.insert_keyframe(5);
        assert!(t.is_keyframe(5));

        t.insert_frame(2);
        assert!(!t.is_keyframe(5), "the keyframe should have moved");
        assert!(t.is_keyframe(6));
        assert_eq!(t.length(), 11);
    }

    #[test]
    fn removing_a_frame_pulls_later_frames_back() {
        let mut t = LayerTimeline::new();
        t.insert_frame(9);
        t.insert_keyframe(5);

        assert!(t.remove_frame(2));
        assert_eq!(t.length(), 9);
        assert!(t.is_keyframe(4), "the keyframe should have shifted back");
    }

    #[test]
    fn shift_f6_merges_a_keyframe_into_the_one_before() {
        let mut t = LayerTimeline::new();
        t.push_object(0, object(1));
        t.insert_frame(9);
        t.insert_blank_keyframe(5);
        assert!(t.objects_at(5).is_empty());

        assert!(t.clear_keyframe(5));
        assert_eq!(
            t.objects_at(5).len(),
            1,
            "frame 5 should now show the earlier keyframe"
        );
    }

    /// **The report: Clear Keyframe did nothing.**
    ///
    /// It worked only from the keyframe's own first frame. A keyframe running
    /// from 5 to 12 is one drawing, and an animator standing on frame 8 is
    /// standing on it — every other frame operation here already agrees, which
    /// is why drawing on 8 edits 5's artwork. Shift+F6 was the one that made
    /// you find the start of the span first, and silently did nothing if you
    /// had not.
    #[test]
    fn shift_f6_works_from_anywhere_inside_the_span() {
        for standing_on in [5, 6, 9, 12] {
            let mut t = LayerTimeline::new();
            t.push_object(0, object(1));
            t.insert_frame(15);
            t.insert_blank_keyframe(5);
            assert!(t.is_keyframe(5), "the span under test does not begin at 5");

            assert!(
                t.clear_keyframe(standing_on),
                "Shift+F6 on frame {standing_on} of a span beginning at 5 did nothing"
            );
            assert!(!t.is_keyframe(5), "the keyframe is still there");
            assert_eq!(
                t.objects_at(standing_on).len(),
                1,
                "frame {standing_on} should now show the earlier keyframe"
            );
        }
    }

    /// And it still refuses when there is nothing to clear: the frames past the
    /// end of the layer belong to no keyframe at all.
    #[test]
    fn shift_f6_past_the_end_does_nothing() {
        let mut t = LayerTimeline::new();
        t.push_object(0, object(1));
        t.insert_frame(9);
        assert!(
            !t.clear_keyframe(400),
            "cleared a keyframe that is not there"
        );
    }

    /// A layer must always start with a keyframe, or early frames would have
    /// nothing to display.
    #[test]
    fn the_first_keyframe_cannot_be_removed() {
        let mut t = LayerTimeline::new();
        t.insert_frame(9);
        assert!(!t.clear_keyframe(0));
        assert!(t.is_keyframe(0));

        assert!(!t.remove_frame(0) || t.is_keyframe(0));
    }

    #[test]
    fn a_layer_never_shrinks_below_one_frame() {
        let mut t = LayerTimeline::new();
        assert!(!t.remove_frame(0), "the only frame cannot be removed");
        assert_eq!(t.length(), 1);
    }

    #[test]
    fn drawing_inside_a_span_edits_the_keyframe_that_owns_it() {
        let mut t = LayerTimeline::new();
        t.insert_frame(9);
        // Frame 7 is inside the span starting at 0.
        assert!(t.push_object(7, object(42)));
        assert_eq!(t.objects_at(0).len(), 1, "the edit landed on frame 0");
        assert_eq!(t.objects_at(7)[0].id, ObjectId(42));
    }

    #[test]
    fn objects_can_be_removed_from_any_keyframe() {
        let mut t = LayerTimeline::new();
        t.insert_frame(9);
        t.insert_keyframe(5);
        t.push_object(0, object(1));
        t.push_object(5, object(2));

        assert!(t.remove_object(ObjectId(2)).is_some());
        assert!(t.objects_at(5).is_empty());
        assert_eq!(t.all_objects().count(), 1);
        assert!(t.remove_object(ObjectId(999)).is_none());
    }

    #[test]
    fn frame_labels_round_trip() {
        let mut t = LayerTimeline::new();
        assert!(t.set_label(0, Some("intro".into())));
        assert_eq!(t.keyframe_at(0).unwrap().label.as_deref(), Some("intro"));
    }

    /// A malformed file must not produce a timeline with no opening keyframe.
    #[test]
    fn rebuilding_repairs_a_missing_first_keyframe() {
        let t = LayerTimeline::from_parts(vec![Keyframe::new(5), Keyframe::new(9)], 12);
        assert!(t.is_keyframe(0), "a frame-0 keyframe should be inserted");
        assert_eq!(t.length(), 12);
        assert!(t.objects_at(0).is_empty());
    }

    #[test]
    fn rebuilding_sorts_and_deduplicates() {
        let t = LayerTimeline::from_parts(
            vec![Keyframe::new(7), Keyframe::new(0), Keyframe::new(7)],
            3,
        );
        let starts: Vec<u32> = t.keyframes().iter().map(|k| k.start).collect();
        assert_eq!(starts, vec![0, 7]);
        assert_eq!(t.length(), 8, "length must cover the last keyframe");
    }

    #[test]
    fn lookups_are_fast_on_a_long_timeline() {
        let keys: Vec<Keyframe> = (0..2000).map(|i| Keyframe::new(i * 5)).collect();
        let t = LayerTimeline::from_parts(keys, 10_000);

        let started = std::time::Instant::now();
        for frame in 0..10_000u32 {
            let _ = t.objects_at(frame);
        }
        assert!(
            started.elapsed().as_millis() < 200,
            "10k lookups took {:?}; the search should be binary",
            started.elapsed()
        );
    }

    /// A tween covers every frame its keyframe governs, and stops at the next
    /// keyframe — which is exactly the stretch the timeline tints.
    #[test]
    fn a_tween_span_runs_from_its_keyframe_to_the_next() {
        let mut t = LayerTimeline::new();
        t.push_object(0, object(1));
        t.insert_frame(19);
        t.insert_keyframe(10);
        assert!(t.set_tween(0, crate::tween::Tween::classic()));

        for frame in 0..10 {
            let span = t.tween_span_at(frame).unwrap_or_else(|| {
                panic!("frame {frame} is inside the tweened span");
            });
            assert_eq!(span.start, 0);
            assert_eq!(span.end, Some(10));
            assert!(span.is_complete());
            assert_eq!(span.last_frame(t.length()), 9, "the arrow goes on frame 9");
        }

        assert!(
            t.tween_span_at(10).is_none(),
            "the second keyframe carries no tween of its own"
        );
    }

    /// **A keyframe put inside a classic tween splits it** (user 2026-11-21):
    /// the new keyframe stands where the tween had it on that frame, and the
    /// tween goes on from it to the next keyframe, so both halves still tween
    /// and nothing jumps. Outside a tween F6 still copies the keyframe.
    #[test]
    fn a_keyframe_inside_a_classic_tween_splits_it() {
        let mut t = LayerTimeline::new();
        t.push_object(0, object(1));
        t.insert_frame(19);
        t.insert_keyframe(10);
        let moved = t.objects_at_mut(10).expect("the end keyframe");
        Arc::make_mut(&mut moved[0]).transform = buzz_geom::Affine::translate((100.0, 0.0));
        assert!(t.set_tween(0, crate::tween::Tween::classic()));
        let x_at = |t: &LayerTimeline, frame: u32| t.resolved_at(frame).iter().next().map(|o| o.transform.translation().x).unwrap();
        let before: Vec<f64> = (0..=10).map(|f| x_at(&t, f)).collect();

        assert!(t.insert_keyframe(5));
        assert!(t.tween_span_at(5).is_some_and(|s| s.start == 5 && s.end == Some(10)), "the new keyframe tweens on");
        assert!(t.tween_span_at(2).is_some_and(|s| s.end == Some(5)), "and the first half still tweens");
        assert!((t.objects_at(5)[0].transform.translation().x - 50.0).abs() < 1e-6, "it holds the tweened place");
        let after: Vec<f64> = (0..=10).map(|f| x_at(&t, f)).collect();
        for (f, (a, b)) in before.iter().zip(&after).enumerate() {
            assert!((a - b).abs() < 1e-6, "frame {f} moved: {a} then {b}");
        }

        // Untweened: a plain copy, no tween.
        let mut plain = LayerTimeline::new();
        plain.push_object(0, object(1));
        plain.insert_frame(9);
        assert!(plain.insert_keyframe(4));
        assert!(plain.tween_span_at(4).is_none());
    }

    /// A tween with no following keyframe interpolates towards nothing. The
    /// model has to say so, because that is the difference between a dashed
    /// line and a working animation.
    #[test]
    fn a_tween_with_no_next_keyframe_is_reported_as_broken() {
        let mut t = LayerTimeline::new();
        t.push_object(0, object(1));
        t.insert_frame(9);
        assert!(t.set_tween(0, crate::tween::Tween::motion()));

        let span = t.tween_span_at(4).expect("the tween is set");
        assert_eq!(span.end, None);
        assert!(!span.is_complete());
        assert_eq!(span.last_frame(t.length()), t.length() - 1);

        // And it draws the keyframe unchanged rather than inventing motion.
        assert!(matches!(t.resolved_at(4), ResolvedFrame::Stored(_)));
    }

    #[test]
    fn frames_beyond_the_layer_carry_no_tween() {
        let mut t = LayerTimeline::new();
        t.push_object(0, object(1));
        t.insert_frame(4);
        t.set_tween(0, crate::tween::Tween::shape());

        assert!(t.tween_span_at(4).is_some());
        assert!(
            t.tween_span_at(500).is_none(),
            "a frame the layer does not reach cannot be tweened"
        );
    }

    // -- KEEP_EDITS_AND_ACTING_PLAN A1: the stamp --------------------------------------------

    fn object_at(id: u64, x: f64) -> Arc<Object> {
        let mut o = Object::shape(ObjectId(id), ShapeData::filled(Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9), Color::WHITE));
        o.transform = buzz_geom::Affine::translate((x, 0.0));
        Arc::new(o)
    }

    /// A key stamped at `x`: `generated`, with a fresh fingerprint — what the
    /// automation leaves behind.
    fn stamped(start: u32, x: f64) -> Keyframe {
        let mut k = Keyframe { objects: Arc::new(vec![object_at(1, x)]), ..Keyframe::new(start) };
        k.generated = true;
        k.stamp = Some(GeneratedStamp { hash: k.fingerprint(), placed: None, wrote: None });
        k
    }

    /// The same key, but never stamped — a hand edit, or an older document.
    fn hand_edited(start: u32, x: f64) -> Keyframe {
        Keyframe { objects: Arc::new(vec![object_at(1, x)]), ..Keyframe::new(start) }
    }

    /// Whether any key in `ks`, after frame 0, holds a stamp — the aggregate
    /// `merge_user_keys` expects a caller to have already worked out
    /// (KEEP_EDITS_AND_ACTING_PLAN R1).
    fn has_stamp(ks: &[Keyframe]) -> bool {
        ks.iter().any(|k| k.start > 0 && k.stamp.is_some())
    }

    #[test]
    fn a_stamp_matches_a_fresh_fingerprint_until_something_changes() {
        let k = stamped(10, 5.0);
        assert!(k.is_untouched(), "nothing has touched it since it was written");

        let mut moved = k.clone();
        Arc::make_mut(&mut moved.objects)[0] = Arc::new({
            let mut o = (*moved.objects[0]).clone();
            o.transform = buzz_geom::Affine::translate((6.0, 0.0));
            o
        });
        assert!(!moved.is_untouched(), "moved");

        let mut rotated = k.clone();
        Arc::make_mut(&mut rotated.objects)[0] = Arc::new({
            let mut o = (*rotated.objects[0]).clone();
            o.transform = o.transform * buzz_geom::Affine::rotate(0.2);
            o
        });
        assert!(!rotated.is_untouched(), "rotated");

        let mut tweened = k.clone();
        tweened.tween.kind = crate::tween::TweenKind::Classic;
        assert!(!tweened.is_untouched(), "tween kind changed");

        let mut chart_frame = k.clone();
        Arc::make_mut(&mut chart_frame.objects)[0] = Arc::new({
            let mut o = (*chart_frame.objects[0]).clone();
            o.kind = crate::object::ObjectKind::Instance(crate::symbol::SymbolInstance::new(crate::symbol::SymbolId(99)));
            o
        });
        assert!(!chart_frame.is_untouched(), "a chart's frame (an instance) changed");

        assert!(k.is_untouched(), "the original is unaffected by the clones");
        assert!(!k.clone().is_blank());
        let mut cleared = k;
        cleared.stamp = None;
        assert!(!cleared.is_untouched(), "no stamp at all is never untouched");
    }

    // -- KEEP_EDITS_AND_ACTING_PLAN A2: the merge ---------------------------------------------

    #[test]
    fn merge_with_no_user_keys_is_the_automations_own_output() {
        let before = vec![Keyframe::new(0), stamped(10, 1.0), stamped(20, 2.0)];
        let after = vec![Keyframe::new(0), stamped(10, 10.0), stamped(20, 20.0), stamped(30, 30.0)];
        let merged = merge_user_keys(&before, after.clone(), 0, 40, has_stamp(&before), Existing::Replace);
        assert_eq!(merged, after, "with nothing hand-edited, a re-run changes nothing of the merge");
    }

    #[test]
    fn merge_keeps_one_edited_key_bit_for_bit_and_regenerates_its_neighbours() {
        let before = vec![
            Keyframe::new(0),
            stamped(10, 1.0),      // generated, untouched: a plain neighbour
            hand_edited(20, 2.0),  // the user's own edit
            stamped(30, 3.0),      // generated, untouched: a plain neighbour
        ];
        let after = vec![
            Keyframe::new(0),
            stamped(10, 11.0), // the automation's fresh rewrite
            stamped(20, 12.0), // would have overwritten the user's key
            stamped(30, 13.0),
        ];
        let merged = merge_user_keys(&before, after.clone(), 0, 40, has_stamp(&before), Existing::Replace);
        let at = |f: u32| merged.iter().find(|k| k.start == f).cloned().unwrap();
        assert_eq!(at(20), before[2], "the edited key survives bit for bit");
        assert_eq!(at(10), after[1], "its neighbour is regenerated, not reverted to the old key");
        assert_eq!(at(30), after[3], "its other neighbour is regenerated too");
    }

    #[test]
    fn merge_clears_a_span_owned_by_two_user_keys() {
        let before = vec![Keyframe::new(0), hand_edited(10, 1.0), hand_edited(40, 4.0)];
        let after = vec![
            Keyframe::new(0),
            stamped(10, 11.0),
            stamped(20, 12.0),
            stamped(30, 13.0),
            stamped(40, 14.0),
        ];
        // Neither key in `before` carries a stamp: today's behaviour for an
        // older/hand-animated scene keeps every one of them (A3's `Keep it`),
        // which is what this test (predating R1) already relied on.
        let merged = merge_user_keys(&before, after, 0, 50, has_stamp(&before), Existing::Keep);
        let starts: Vec<u32> = merged.iter().map(|k| k.start).collect();
        assert_eq!(starts, vec![0, 10, 40], "nothing the automation wrote between two user keys survives");
        assert_eq!(merged[1], before[1]);
        assert_eq!(merged[2], before[2]);
    }

    #[test]
    fn merge_keeps_an_untouched_key_between_two_user_keys_and_does_not_clear_that_span() {
        let before = vec![Keyframe::new(0), hand_edited(10, 1.0), stamped(25, 2.5), hand_edited(40, 4.0)];
        let after = vec![
            Keyframe::new(0),
            stamped(10, 11.0),
            stamped(20, 12.0),
            stamped(25, 12.5),
            stamped(30, 13.0),
            stamped(40, 14.0),
        ];
        let merged = merge_user_keys(&before, after.clone(), 0, 50, has_stamp(&before), Existing::Replace);
        let starts: Vec<u32> = merged.iter().map(|k| k.start).collect();
        assert_eq!(starts, vec![0, 10, 20, 25, 30, 40], "an untouched key between the user keys keeps the span");
        assert_eq!(merged.iter().find(|k| k.start == 20).unwrap(), &after[2]);
        assert_eq!(merged.iter().find(|k| k.start == 30).unwrap(), &after[4]);
    }

    #[test]
    fn merge_leaves_a_blank_pose_switch_key_alone() {
        let before = vec![Keyframe::new(0), Keyframe::new(20)]; // frame 20 is a blank keyframe
        let after = vec![Keyframe::new(0), stamped(20, 9.0)];
        let merged = merge_user_keys(&before, after.clone(), 0, 30, has_stamp(&before), Existing::Keep);
        assert_eq!(merged, after, "a blank pose-switch key is not a user key to keep");
    }

    // -- KEEP_EDITS_AND_ACTING_PLAN R1: Existing::{Keep, Replace} ------------------------------

    /// **No stamp at all, `Existing::Replace`**: today's result before A2 — a
    /// hand-animated or older scene's keys are not mistaken for the user's,
    /// and the automation's fresh output stands exactly as it was written.
    #[test]
    fn merge_with_no_stamp_and_replace_keeps_none_of_the_old_scene() {
        let before = vec![Keyframe::new(0), hand_edited(10, 1.0), hand_edited(20, 2.0)];
        let after = vec![Keyframe::new(0), stamped(10, 11.0), stamped(20, 12.0)];
        assert!(!has_stamp(&before));
        let merged = merge_user_keys(&before, after.clone(), 0, 30, false, Existing::Replace);
        assert_eq!(merged, after, "Replace on an unstamped scene keeps nothing of it");
    }

    /// **No stamp at all, `Existing::Keep`**: a hand-animated or older
    /// scene's keys are every one of them the user's own (A3's default).
    #[test]
    fn merge_with_no_stamp_and_keep_treats_every_key_as_the_users() {
        let before = vec![Keyframe::new(0), hand_edited(10, 1.0), hand_edited(20, 2.0)];
        let after = vec![Keyframe::new(0), stamped(10, 11.0), stamped(20, 12.0)];
        let merged = merge_user_keys(&before, after, 0, 30, false, Existing::Keep);
        assert_eq!(merged, before, "Keep on an unstamped scene keeps every one of its keys");
    }

    /// **Some stamp, whatever `existing` says**: once the character is known
    /// to carry automation at all, a key with no stamp of its own is the
    /// user's regardless of the argument — it is never a key the automation
    /// would have left unstamped.
    #[test]
    fn merge_with_some_stamp_keeps_an_unstamped_key_whatever_existing_says() {
        let before = vec![Keyframe::new(0), stamped(10, 1.0), hand_edited(20, 2.0)];
        let after = vec![Keyframe::new(0), stamped(10, 11.0), stamped(20, 12.0)];
        assert!(has_stamp(&before));
        for existing in [Existing::Replace, Existing::Keep] {
            let merged = merge_user_keys(&before, after.clone(), 0, 30, true, existing);
            let at20 = merged.iter().find(|k| k.start == 20).cloned().unwrap();
            assert_eq!(at20, before[2], "the unstamped key is the user's with {existing:?}");
        }
    }

    // -- KEEP_EDITS_AND_ACTING_PLAN R2: fingerprint gaps ----------------------------------------

    /// Two otherwise-identical stamped keyframes, one touched by `edit`: the
    /// fingerprint must tell them apart, proving the field `edit` changes is
    /// actually covered.
    fn touched_by(edit: impl FnOnce(&mut Keyframe)) -> bool {
        let base = stamped(10, 5.0);
        let mut changed = base.clone();
        edit(&mut changed);
        !changed.is_untouched()
    }

    #[test]
    fn fingerprint_covers_ease_curve_and_the_tweens_extra_fields() {
        assert!(touched_by(|k| k.ease_curve = Some(crate::tween::EasingSet { all: Some(std::sync::Arc::from([buzz_geom::Point::new(0.1, 0.2)])), ..Default::default() })), "ease_curve");
        assert!(touched_by(|k| k.tween.extra_rotations = 2), "tween.extra_rotations");
        assert!(touched_by(|k| k.tween.orient_to_path = true), "tween.orient_to_path");
    }

    #[test]
    fn fingerprint_covers_an_instances_sync_to_root() {
        let mut k = stamped(10, 5.0);
        Arc::make_mut(&mut k.objects)[0] = Arc::new(Object::instance_of(ObjectId(1), crate::symbol::SymbolId(7)));
        k.stamp = Some(GeneratedStamp { hash: k.fingerprint(), placed: None, wrote: None });
        assert!(k.is_untouched(), "sanity: this key is freshly stamped");
        let mut touched = k.clone();
        Arc::make_mut(&mut touched.objects)[0] = Arc::new({
            let mut o = (*touched.objects[0]).clone();
            if let crate::object::ObjectKind::Instance(i) = &mut o.kind {
                i.sync_to_root = !i.sync_to_root;
            }
            o
        });
        assert!(!touched.is_untouched(), "sync_to_root");
    }

    #[test]
    fn fingerprint_covers_filters_blend_spatial_modifiers_text_turnaround_and_locked() {
        assert!(touched_by(|k| Arc::make_mut(&mut k.objects)[0] = Arc::new({
            let mut o = (*k.objects[0]).clone();
            o.locked = true;
            o
        })), "locked");
        assert!(touched_by(|k| Arc::make_mut(&mut k.objects)[0] = Arc::new({
            let mut o = (*k.objects[0]).clone();
            o.blend = buzz_fx::Blend::Multiply;
            o
        })), "blend");
        assert!(touched_by(|k| Arc::make_mut(&mut k.objects)[0] = Arc::new({
            let mut o = (*k.objects[0]).clone();
            o.spatial.rotation_y = 0.3;
            o
        })), "spatial");
        assert!(touched_by(|k| Arc::make_mut(&mut k.objects)[0] = Arc::new({
            let mut o = (*k.objects[0]).clone();
            o.filters.push(buzz_fx::Filter::new(buzz_fx::FilterKind::blur()));
            o
        })), "filters");
        assert!(touched_by(|k| Arc::make_mut(&mut k.objects)[0] = Arc::new({
            let mut o = (*k.objects[0]).clone();
            o.modifiers.push(crate::modifier::Modifier::Wiggle { amplitude: 1.0, frequency: 1.0 });
            o
        })), "modifiers");
        assert!(touched_by(|k| Arc::make_mut(&mut k.objects)[0] = Arc::new({
            let mut o = (*k.objects[0]).clone();
            o.text = Some(crate::object::TextData::new("hi", 12.0, None));
            o
        })), "text");
        assert!(touched_by(|k| Arc::make_mut(&mut k.objects)[0] = Arc::new({
            let mut o = (*k.objects[0]).clone();
            o.turnaround.set(0.5, Arc::new(Object::shape(ObjectId(2), ShapeData::filled(Rect::new(0.0, 0.0, 1.0, 1.0).to_path(1e-9), Color::BLACK))));
            o
        })), "turnaround");
    }

    #[test]
    fn fingerprint_covers_a_shapes_path_fill_stroke_and_blend_recursing_into_groups() {
        assert!(touched_by(|k| Arc::make_mut(&mut k.objects)[0] = Arc::new({
            let mut o = (*k.objects[0]).clone();
            if let crate::object::ObjectKind::Shape(s) = &mut o.kind {
                s.path.line_to((20.0, 20.0));
            }
            o
        })), "a shape's own path points");
        assert!(touched_by(|k| Arc::make_mut(&mut k.objects)[0] = Arc::new({
            let mut o = (*k.objects[0]).clone();
            if let crate::object::ObjectKind::Shape(s) = &mut o.kind {
                s.fill = Some(crate::object::FillSpec::solid(Color::BLACK));
            }
            o
        })), "a shape's fill");
        assert!(touched_by(|k| Arc::make_mut(&mut k.objects)[0] = Arc::new({
            let mut o = (*k.objects[0]).clone();
            if let crate::object::ObjectKind::Shape(s) = &mut o.kind {
                s.stroke = Some(crate::object::StrokeSpec::new(Color::BLACK, 2.0));
            }
            o
        })), "a shape's stroke");
        assert!(touched_by(|k| Arc::make_mut(&mut k.objects)[0] = Arc::new({
            let mut o = (*k.objects[0]).clone();
            if let crate::object::ObjectKind::Shape(s) = &mut o.kind {
                s.blend = crate::object::PaintBlend::Additive;
            }
            o
        })), "a shape's own blend");
        // A change inside a group's child is found by recursing, not just by its count.
        let grouped = {
            let mut k = Keyframe::new(10);
            let child = Arc::new(Object::shape(ObjectId(2), ShapeData::filled(Rect::new(0.0, 0.0, 5.0, 5.0).to_path(1e-9), Color::WHITE)));
            let group = Arc::new(Object { kind: crate::object::ObjectKind::Group(vec![child]), ..(*object_at(1, 0.0)).clone() });
            k.objects = Arc::new(vec![group]);
            k.generated = true;
            k.stamp = Some(GeneratedStamp { hash: k.fingerprint(), placed: None, wrote: None });
            k
        };
        assert!(grouped.is_untouched());
        let mut moved_child = grouped.clone();
        Arc::make_mut(&mut moved_child.objects)[0] = Arc::new({
            let mut o = (*moved_child.objects[0]).clone();
            if let crate::object::ObjectKind::Group(children) = &mut o.kind {
                Arc::make_mut(&mut children[0]).transform = buzz_geom::Affine::translate((9.0, 0.0));
            }
            o
        });
        assert!(!moved_child.is_untouched(), "a group's child moved, only found by recursing into it");
    }

    #[test]
    fn fingerprint_covers_an_armatures_pose() {
        let mut k = stamped(10, 5.0);
        let mut armature = buzz_rig::Armature::new(buzz_geom::Point::ZERO);
        armature.bones.push(buzz_rig::Bone::new("a", None, 10.0, 0.1));
        let data = crate::rig::ArmatureData {
            armature,
            parts: Vec::new(),
            poses: Vec::new(),
            pattern: None,
            posed_memo: Default::default(),
        };
        Arc::make_mut(&mut k.objects)[0] = Arc::new(Object { kind: crate::object::ObjectKind::Armature(data), ..(*k.objects[0]).clone() });
        k.stamp = Some(GeneratedStamp { hash: k.fingerprint(), placed: None, wrote: None });
        assert!(k.is_untouched());
        let mut posed = k.clone();
        Arc::make_mut(&mut posed.objects)[0] = Arc::new({
            let mut o = (*posed.objects[0]).clone();
            if let crate::object::ObjectKind::Armature(a) = &mut o.kind {
                a.armature.bones[0].angle += 0.4;
            }
            o
        });
        assert!(!posed.is_untouched(), "the armature's pose (a bone's angle) changed");
    }

    #[test]
    fn fingerprint_covers_a_warps_handles() {
        let mut k = stamped(10, 5.0);
        let shape = ShapeData::filled(Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9), Color::WHITE);
        let mut warp = crate::rig::WarpData::new(shape);
        warp.handles.push(buzz_rig::warp::WarpHandle::new(buzz_geom::Point::new(1.0, 1.0)));
        Arc::make_mut(&mut k.objects)[0] = Arc::new(Object { kind: crate::object::ObjectKind::Warp(warp), ..(*k.objects[0]).clone() });
        k.stamp = Some(GeneratedStamp { hash: k.fingerprint(), placed: None, wrote: None });
        assert!(k.is_untouched());
        let mut dragged = k.clone();
        Arc::make_mut(&mut dragged.objects)[0] = Arc::new({
            let mut o = (*dragged.objects[0]).clone();
            if let crate::object::ObjectKind::Warp(w) = &mut o.kind {
                w.handles[0].current = buzz_geom::Point::new(5.0, 5.0);
            }
            o
        });
        assert!(!dragged.is_untouched(), "the warp handle moved");
    }
}

#[cfg(test)]
mod exposure_tests {
    use super::*;

    /// A layer with a drawing on every frame — animation on ones.
    fn on_ones(frames: u32) -> LayerTimeline {
        let mut t = LayerTimeline::default();
        for frame in 0..frames {
            t.insert_frame(frame);
            t.insert_blank_keyframe(frame);
        }
        t
    }

    #[test]
    fn on_twos_keeps_every_other_drawing() {
        let mut t = on_ones(8);
        assert_eq!(t.keyframe_count(), 8, "it starts on ones");

        let dropped = t.expose_on(0, 7, 2);
        assert_eq!(
            dropped, 4,
            "half the drawings fold into the ones they follow"
        );

        let kept: Vec<u32> = t.keyframes().iter().map(|k| k.start).collect();
        assert_eq!(kept, vec![0, 2, 4, 6]);
    }

    #[test]
    fn on_threes_keeps_every_third() {
        let mut t = on_ones(9);
        t.expose_on(0, 8, 3);
        let kept: Vec<u32> = t.keyframes().iter().map(|k| k.start).collect();
        assert_eq!(kept, vec![0, 3, 6]);
    }

    /// The frames in between are still there, holding the drawing before them.
    /// Re-exposing must not shorten the shot.
    #[test]
    fn the_shot_is_the_same_length_afterwards() {
        let mut t = on_ones(8);
        let before = t.length();
        t.expose_on(0, 7, 2);
        assert_eq!(t.length(), before, "no frames were removed, only keyframes");
        assert!(!t.is_keyframe(1), "frame 2 is no longer a keyframe");
        assert!(
            t.keyframe_start(1) == Some(0),
            "and it holds the drawing before it"
        );
    }

    /// Counted from the start of the range, so re-exposing part of a shot keeps
    /// the drawing that part starts on.
    #[test]
    fn the_range_keeps_its_own_first_drawing() {
        let mut t = on_ones(8);
        t.expose_on(3, 7, 2);
        let kept: Vec<u32> = t.keyframes().iter().map(|k| k.start).collect();
        assert_eq!(
            kept,
            vec![0, 1, 2, 3, 5, 7],
            "outside the range is untouched"
        );
    }

    #[test]
    fn on_ones_is_what_it_already_is() {
        let mut t = on_ones(6);
        assert_eq!(t.expose_on(0, 5, 1), 0, "a step of one changes nothing");
        assert_eq!(t.expose_on(0, 5, 0), 0);
        assert_eq!(t.keyframe_count(), 6);
    }

    /// Doing it twice is doing it once: the second pass has nothing left to
    /// drop, which is what stops a repeated menu click eating a shot.
    #[test]
    fn re_exposing_the_same_range_is_idempotent() {
        let mut t = on_ones(8);
        t.expose_on(0, 7, 2);
        let after_first: Vec<u32> = t.keyframes().iter().map(|k| k.start).collect();
        assert_eq!(t.expose_on(0, 7, 2), 0, "nothing left to fold");
        let after_second: Vec<u32> = t.keyframes().iter().map(|k| k.start).collect();
        assert_eq!(after_first, after_second);
    }
}

/// **Move Frames** — dragging a frame selection to a new place.
#[cfg(test)]
mod move_frames_tests {
    use super::*;
    use crate::object::ShapeData;
    use buzz_geom::Shape as _;
    use kurbo::Rect;
    use peniko::Color;

    /// **F6 carries a graphic on** from the frame it was showing: one matched
    /// to the frame number keeps matching, one offset on purpose keeps its
    /// offset; a Single Frame instance, a movie clip (not in the map) and one
    /// locked to the root are left as they were.
    #[test]
    fn a_new_keyframe_carries_its_graphics_on() {
        use crate::symbol::{LoopMode, SymbolId};
        let instance = |id: u64, symbol: u64, first: u32, mode: LoopMode, root: bool| {
            let mut o = Object::instance_of(ObjectId(id), SymbolId(symbol));
            if let crate::ObjectKind::Instance(i) = &mut o.kind {
                i.first_frame = first;
                i.loop_mode = mode;
                i.sync_to_root = root;
            }
            Arc::new(o)
        };
        let mut t = LayerTimeline::new();
        t.insert_frame(99);
        t.insert_blank_keyframe(10);
        t.set_objects(
            10,
            vec![
                instance(1, 7, 10, LoopMode::Loop, false),       // matched to the frame number
                instance(2, 7, 50, LoopMode::Loop, false),       // offset on purpose
                instance(3, 7, 3, LoopMode::SingleFrame, false), // a held pose
                instance(4, 8, 10, LoopMode::Loop, false),       // a movie clip
                instance(5, 7, 10, LoopMode::Loop, true),        // locked to the root
            ],
        );
        let graphics: std::collections::HashMap<SymbolId, (crate::SymbolKind, u32)> = [(SymbolId(7), (crate::SymbolKind::Graphic, 400))].into_iter().collect();
        assert!(t.insert_keyframe_carrying_on(25, &graphics));
        let firsts: Vec<u32> = t.objects_at(25).iter().map(|o| o.instance().unwrap().first_frame).collect();
        assert_eq!(firsts, vec![25, 65, 3, 10, 10]);
        let before: Vec<u32> = t.objects_at(10).iter().map(|o| o.instance().unwrap().first_frame).collect();
        assert_eq!(before, vec![10, 50, 3, 10, 10], "the keyframe it came from is as it was");
        assert!(!t.insert_keyframe_carrying_on(25, &graphics), "already a keyframe");
    }

    fn object(id: u64) -> Arc<Object> {
        Arc::new(Object::shape(
            ObjectId(id),
            ShapeData::filled(Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9), Color::WHITE),
        ))
    }

    /// A layer `length` frames long with a keyframe at each of `starts`, each
    /// holding one object whose id is its start plus one, so every drawing
    /// can be told apart after a move.
    fn drawn(length: u32, starts: &[u32]) -> LayerTimeline {
        let keyframes = starts
            .iter()
            .map(|&start| {
                let mut k = Keyframe::new(start);
                k.objects = Arc::new(vec![object(start as u64 + 1)]);
                k
            })
            .collect();
        LayerTimeline::from_parts(keyframes, length)
    }

    /// Ids of the drawing shown on `frame`; empty for a blank one.
    fn shown(t: &LayerTimeline, frame: u32) -> Vec<u64> {
        t.objects_at(frame).iter().map(|o| o.id.0).collect()
    }

    fn starts(t: &LayerTimeline) -> Vec<u32> {
        t.keyframes().iter().map(|k| k.start).collect()
    }

    /// Dragging frames into the empty frames past the end grows the layer;
    /// the vacated frames are one blank keyframe, and the frame right after
    /// them still shows the drawing it showed before.
    #[test]
    fn moving_frames_right_into_empty_frames_grows_the_layer() {
        let mut t = drawn(8, &[0, 2]);
        assert!(t.move_frames(2, 3, 10, false));

        assert_eq!(t.length(), 12, "the layer reaches the moved frames");
        assert_eq!(t.frame_kind(2), FrameKind::BlankKeyframe);
        assert!(shown(&t, 3).is_empty(), "one blank keyframe spans the vacated frames");
        assert_eq!(t.frame_kind(4), FrameKind::Keyframe, "cut so what followed is kept");
        assert_eq!(shown(&t, 4), vec![3]);
        assert_eq!(shown(&t, 7), vec![3]);
        assert_eq!(t.frame_kind(10), FrameKind::Keyframe);
        assert_eq!(shown(&t, 10), vec![3]);
        assert_eq!(shown(&t, 11), vec![3]);
        assert_eq!(shown(&t, 0), vec![1], "frames before are untouched");
    }

    /// Dragging left overwrites what was there; what followed the destination
    /// keeps its drawing.
    #[test]
    fn moving_frames_left_overwrites_the_destination() {
        let mut t = drawn(9, &[0, 3, 6]);
        assert!(t.move_frames(6, 8, 1, false));

        assert_eq!(starts(&t), vec![0, 1, 4, 6]);
        assert_eq!(shown(&t, 0), vec![1]);
        assert_eq!(shown(&t, 1), vec![7], "the moved drawing lands at frame 1");
        assert_eq!(shown(&t, 3), vec![7]);
        assert_eq!(shown(&t, 4), vec![4], "frame 4 still shows what it showed");
        assert_eq!(t.frame_kind(6), FrameKind::BlankKeyframe);
        assert_eq!(t.length(), 9);
    }

    /// A move of one frame overlaps itself; every moved frame survives, in
    /// both directions.
    #[test]
    fn an_overlapping_move_by_one_keeps_every_moved_frame() {
        let mut right = drawn(7, &[0, 2, 3, 5]);
        assert!(right.move_frames(2, 3, 3, false));
        assert_eq!(starts(&right), vec![0, 2, 3, 4, 5]);
        assert!(shown(&right, 2).is_empty(), "the vacated frame is blank");
        assert_eq!(shown(&right, 3), vec![3]);
        assert_eq!(shown(&right, 4), vec![4]);
        assert_eq!(shown(&right, 5), vec![6]);

        let mut left = drawn(7, &[0, 2, 3, 5]);
        assert!(left.move_frames(2, 3, 1, false));
        assert_eq!(shown(&left, 0), vec![1]);
        assert_eq!(shown(&left, 1), vec![3]);
        assert_eq!(shown(&left, 2), vec![4]);
        // The vacated frame after the moved ones is an ordinary frame of the
        // last moved drawing, not a blank keyframe flashing between them.
        assert_eq!(left.frame_kind(3), FrameKind::Span);
        assert_eq!(shown(&left, 3), vec![4]);
        assert_eq!(shown(&left, 4), vec![4], "frame 4 still shows what it showed");
        assert_eq!(shown(&left, 5), vec![6]);
    }

    /// **Frames dropped onto an empty stretch carry on** (user 2026-11-17):
    /// the frame after them is an ordinary frame of the moved drawing, not a
    /// blank keyframe — on the same layer and between layers. Frames after
    /// them that showed a drawing still keep it.
    #[test]
    fn frames_dropped_on_an_empty_stretch_carry_on_as_ordinary_frames() {
        // Drawing 1 on frames 0–1, then a blank keyframe to frame 11.
        let mut t = drawn(12, &[0]);
        t.insert_blank_keyframe(2);
        assert!(t.move_frames(0, 1, 5, false));
        assert_eq!(t.frame_kind(5), FrameKind::Keyframe);
        assert_eq!(t.frame_kind(7), FrameKind::Span, "an ordinary frame, not a blank keyframe");
        assert_eq!(shown(&t, 7), vec![1]);
        assert_eq!(shown(&t, 11), vec![1]);
        assert_eq!(starts(&t), vec![0, 2, 5], "no keyframe but the moved one, and the blank one already there");

        // Between layers: lifted off one, written onto another.
        let source = drawn(12, &[0, 4]);
        let mut target = drawn(12, &[0]);
        target.insert_blank_keyframe(1);
        let segment = source.segment(4, 5).unwrap();
        target.overwrite(6, &segment);
        assert_eq!(target.frame_kind(8), FrameKind::Span);
        assert_eq!(shown(&target, 8), vec![5]);

        // Dropped into the middle of a drawing, what follows keeps it.
        let mut held = drawn(12, &[0]);
        held.overwrite(3, &segment);
        assert_eq!(held.frame_kind(5), FrameKind::Keyframe);
        assert_eq!(shown(&held, 5), vec![1]);
    }

    /// A range starting part-way through a span gets a keyframe of its own
    /// (F6's copy); the frames before it keep the old drawing.
    #[test]
    fn a_range_starting_mid_span_synthesises_its_keyframe() {
        let mut t = drawn(10, &[0]);
        assert!(t.move_frames(4, 5, 7, false));

        for frame in 0..4 {
            assert_eq!(shown(&t, frame), vec![1], "frame {frame} keeps the old drawing");
        }
        assert_eq!(t.frame_kind(4), FrameKind::BlankKeyframe);
        assert!(shown(&t, 5).is_empty());
        assert_eq!(shown(&t, 6), vec![1]);
        assert_eq!(t.frame_kind(7), FrameKind::Keyframe);
        assert_eq!(shown(&t, 7), vec![1]);
        assert_eq!(shown(&t, 9), vec![1]);
    }

    /// A keyframe is moved whole: its label, tween and sound go with it, and
    /// the blank keyframe left behind carries none of them.
    #[test]
    fn labels_tweens_and_sounds_travel_with_the_frames() {
        let mut t = drawn(9, &[0, 3, 6]);
        let sound = crate::sound::SoundRef::stream(crate::sound::SoundId(7));
        {
            let k = t.keyframe_at_mut(3).unwrap();
            k.label = Some("hit".into());
            k.tween = crate::tween::Tween::classic();
            k.sound = Some(sound);
        }
        assert!(t.move_frames(3, 5, 10, false));

        let moved = t.keyframe_at(10).unwrap();
        assert_eq!(moved.start, 10);
        assert_eq!(moved.label.as_deref(), Some("hit"));
        assert!(moved.tween.is_active());
        assert_eq!(moved.sound, Some(sound));

        let left = t.keyframe_at(3).unwrap();
        assert_eq!(left.start, 3);
        assert!(left.is_blank());
        assert!(left.label.is_none());
        assert!(!left.tween.is_active());
        assert!(left.sound.is_none());
    }

    /// Copy (Alt-drag) leaves the source exactly as it was.
    #[test]
    fn copying_frames_leaves_the_source_alone() {
        let mut t = drawn(4, &[0, 2]);
        assert!(t.move_frames(2, 3, 6, true));
        assert_eq!(starts(&t), vec![0, 2, 6]);
        assert_eq!(shown(&t, 2), vec![3]);
        assert_eq!(shown(&t, 3), vec![3]);
        assert_eq!(shown(&t, 6), vec![3]);
        assert_eq!(t.length(), 8);
    }

    /// Nowhere to go, or nothing to move: no change.
    #[test]
    fn a_move_to_the_same_place_or_from_past_the_end_is_refused() {
        let mut t = drawn(6, &[0, 2]);
        let before = t.clone();
        assert!(!t.move_frames(2, 3, 2, false));
        assert!(!t.move_frames(6, 8, 1, false));
        assert_eq!(t, before);
    }
}
