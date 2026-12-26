//! The BuzzAnimate document model.
//!
//! # Copy-on-write, and why the whole architecture rests on it
//!
//! A [`Scene`] is an immutable snapshot built from `Arc`s. Cloning one copies
//! pointers, not artwork, and editing a clone touches only the objects that
//! actually changed — [`Arc::make_mut`] clones a node just when another
//! snapshot still shares it.
//!
//! Three properties fall out of that, and they are the reason for the design:
//!
//! 1. **The renderer never locks.** It holds a snapshot and reads it freely
//!    while the document thread builds the next one. No mutex sits between
//!    editing and drawing, so an edit cannot stall a frame and a frame cannot
//!    stall an edit.
//! 2. **Undo is nearly free.** Old snapshots *are* the history. Undo is
//!    swapping back to a previous `Scene`, not replaying inverse operations —
//!    which is where undo systems usually accumulate bugs.
//! 3. **Background work is safe by construction.** Autosave, thumbnails and
//!    index rebuilds take a snapshot and work from it with no coordination.
//!
//! # Revisions
//!
//! Every edit bumps [`Scene::revision`]. Derived data such as
//! [`SpatialIndex`] records the revision it was built from, so a consumer can
//! tell whether what it holds is current instead of trusting it blindly.

pub mod arrange;
pub mod background_specks;
pub mod art;
pub mod bucket;
pub mod camera_track;
pub mod shadow_layer;
pub mod cleanup;
pub mod effect_brush;
pub mod even_lines;
pub mod gradient;
mod group_empty;
pub mod image;
mod seen;
pub mod index;
pub mod layer;
pub mod lineup;
pub mod looping;
pub mod merge;
pub mod modifier;
mod motion_guide;
pub mod mood;
pub mod object;
pub mod post;
pub mod raster;
pub mod retime;
pub mod rig;
pub mod sound;
pub mod stamp;
pub mod swatch;
pub mod secondary;
pub mod symbol;
pub mod texture;
pub mod time;
pub mod timeline;
pub mod trace;
pub mod trace_bold;
mod trace_colour;
mod trace_even;
mod trace_ink;
mod trace_lines;
mod trace_soft;
pub mod trace_metrics;
pub mod trace_tuning;
pub mod tween;
pub mod wand;
pub mod wave;

use std::sync::Arc;

/// A symbol's resolved extent, keyed by symbol id — every symbol's, built in
/// one pass by [`Scene::symbol_bounds_table`].
pub type BoundsTable = std::collections::HashMap<SymbolId, Rect>;

/// [`Scene::cached_bounds_table`]'s entry: the symbol map it was built from
/// (held, so its address cannot be reused by another while this lives) and
/// the table.
type BoundsEntry = (Arc<std::collections::BTreeMap<SymbolId, Arc<Symbol>>>, Arc<BoundsTable>);

use buzz_geom::{Affine, Point, Rect, Size};
use peniko::Color;
use serde::{Deserialize, Serialize};

pub use arrange::{ArrangeOptions, ArrangeReport, LayerGroup};
pub use art::ArtPiece;
pub use bucket::{Boundary, GapSize, colour_in_gaps, colour_under_lines, fill_region};
pub use buzz_fx::{BevelKind, Blend, ColorAdjust, Filter, FilterKind, GradientMap, Quality};
pub use buzz_light::{
    DEFAULT_GLINT, EdgeMode, Light, LightId, LightKey, LightKind, LightRig, LightTrack,
    SHADOW_LENGTH_RANGE, ShadeModel, ShadowAdjustment, ShadowFall,
};
pub use cleanup::{CleanupOptions, CleanupPlan, CleanupReport, CleanupScope};
pub use shadow_layer::{KeySpan, ObjectShadow, ShadowCasters, ShadowKey, ShadowLayer};
pub use camera_track::{
    CameraKey, CameraMove, CameraTrack, DEFAULT_FOCAL_DISTANCE, FocusKey, MAX_TILT, MIN_CAMERA_ZOOM, NamedAngle,
    camera_zoom,
};
pub use effect_brush::{EffectKind, EffectStroke, effect_artwork};
pub use gradient::{
    Gradient, GradientHandles, GradientKind, GradientSpread, GradientStop, MAX_STOPS, lerp_color,
};
pub use image::{ImageAsset, ImageFill, ImageId, ImageLibrary};
pub use index::{IndexEntry, SpatialIndex};
pub use layer::{Layer, LayerHeight, LayerId, LayerKind, LayerStack, MaskGroup};
pub use looping::{LoopRegion, MAX_REPEATS};
pub use merge::{ImportTarget, MergeReport};
pub use modifier::{Breath, Deform, Modifier, OuterDeform};
pub use secondary::{ChainBend, PinSide};
pub use object::{
    FillSpec, Object, ObjectId, ObjectKind, Paint, PaintBlend, ShapeData, Spatial, StrokeCap, StrokeDash, StrokeEnds, StrokeJoin, StrokeSpec,
    TextData, TextRun, Turnaround, TurnaroundView, partition_text_runs, restyle_runs, shift_runs_for_edit,
};
pub use post::{
    BloomSettings, GradeSettings, GrainSettings, HalftoneSettings, HatchingSettings, PostSettings,
    PosteriseSettings, VignetteSettings,
};
pub use stamp::{BrushStamp, StampedArt};
pub use texture::{SEAMLESS_SHARE, TextureKind, TextureRecipe, seamless_tile};
pub use time::AtTime;
// A text object records which cut of a family it is set in and how its lines
// line up. The types belong to `buzz-text`, which is what honours them; they are
// re-exported here so a document can name them without depending on the font
// machinery itself.
pub use buzz_text::{FontStyle, TextAlign};
pub use raster::{Canvas, MergedPaint, SoftBrush, merge_over, painted_ink};
pub use rig::{ArmatureData, NamedPose, RigBinding, RigPart, WarpData};
pub use sound::{SoundAsset, SoundCue, SoundId, SoundLibrary, SoundRef, SoundSync};
pub use swatch::{Swatch, SwatchId, Swatches, default_palette, default_swatches};
pub use symbol::{
    ColorEffect, ColorTransform, Library, LoopMode, POSE_HISTORY, Symbol, SymbolId, SymbolInstance, SymbolKind,
};
pub use timeline::{Existing, FrameKind, FrameSegment, GeneratedStamp, Keyframe, LayerTimeline, ResolvedFrame, TweenSpan, is_user_key, merge_user_keys};
pub use trace::{LineStyle, TraceMode, TraceOptions, TraceReport, adopt_texture_images, is_trace_texture, quantise, trace};
pub use trace_tuning::{ColourTuning, InkTuning, TraceTuning};
pub use trace_lines::is_ink_drawing;
pub use tween::{EaseForm, Easing, EasingSet, Tween, TweenKind, eval_bezier_ease};
pub use wand::{WandOptions, region_at as wand_region};
pub use wave::{WaveKind, WaveSettings, WaveStroke, wave_artwork, wave_bounds, wave_loop};

/// Stage setup, matching Animate's Document Properties dialog.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StageProperties {
    /// Stage size in document units. Animate's default is 550×400.
    pub size: Size,
    pub background: Color,
    pub frame_rate: f64,
    /// The full-frame look: bloom, grade, vignette and grain. Off by default,
    /// so a stage that never opens the Effects panel behaves exactly as one did
    /// before the compositor existed. See [`crate::PostSettings`].
    pub post: PostSettings,
    /// Draw layers ordered by their depth rather than by the timeline.
    ///
    /// **Off by default, and byte-identical to the timeline order when every
    /// depth is equal.** Existing films rely on paint order being the timeline's,
    /// so reordering them silently would change work already finished. When on,
    /// layers that cross in space resolve by which is nearer the camera instead
    /// of one always drawing wholly in front. A mask and the layers it clips move
    /// together, or the mask would stop meaning anything.
    pub sort_by_depth: bool,
    /// **Auto Depth**: every stage layer's depth is set from its name and its
    /// place in the timeline ([`Scene::auto_depths`]) after every edit, until
    /// it is turned off. Off by default; it changes no paint order.
    pub auto_depth: bool,
}

/// The bands [`Scene::auto_depths`] puts a layer in, by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepthBand {
    /// Foreground: in front of the stage, a little larger.
    Near,
    /// On the stage, at its natural size: characters, and every name not
    /// recognised.
    Stage,
    /// Midground: trees, buildings, hills.
    Mid,
    /// Sky and background.
    Far,
}

impl DepthBand {
    /// The band's span, front to back, in focal distances.
    fn range(self) -> (f64, f64) {
        match self {
            Self::Near => (-0.12, -0.05),
            Self::Stage => (0.0, 0.0),
            Self::Mid => (0.1, 0.2),
            Self::Far => (0.25, 0.35),
        }
    }
}

/// The band a layer called `name` belongs in, if its name says: any word of
/// it (case and trailing numbers aside — `BG2`, `fg_1`, `Sky Day`) naming
/// one. `None` for a name that says nothing about depth.
pub fn depth_band_of(name: &str) -> Option<DepthBand> {
    const FAR: &[&str] = &[
        "sky", "bg", "bkg", "bgd", "background", "backgrounds", "backdrop", "cloud", "clouds", "mountain", "mountains", "horizon",
        "distance", "far", "scenery",
    ];
    const MID: &[&str] = &["mid", "midground", "middle", "mg", "tree", "trees", "building", "buildings", "house", "houses", "hill", "hills"];
    const NEAR: &[&str] = &["fg", "foreground", "foregrounds", "near", "overlay"];
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .map(|w| w.trim_end_matches(|c: char| c.is_ascii_digit()))
        .filter(|w| !w.is_empty())
        .collect();
    let says = |list: &[&str]| words.iter().any(|w| list.contains(w));
    if says(NEAR) {
        Some(DepthBand::Near)
    } else if says(FAR) {
        Some(DepthBand::Far)
    } else if says(MID) {
        Some(DepthBand::Mid)
    } else {
        None
    }
}

impl Default for StageProperties {
    fn default() -> Self {
        Self {
            size: Size::new(550.0, 400.0),
            background: Color::WHITE,
            frame_rate: 24.0,
            post: PostSettings::default(),
            sort_by_depth: false,
            auto_depth: false,
        }
    }
}

impl StageProperties {
    /// The stage rectangle, with its origin at the top left as in Animate.
    pub fn stage_rect(&self) -> Rect {
        Rect::new(0.0, 0.0, self.size.width, self.size.height)
    }
}

/// Hands out identifiers that stay unique for the life of a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdAllocator {
    next: u64,
}

impl Default for IdAllocator {
    fn default() -> Self {
        // Start at 1 so 0 can mean "none" in file formats.
        Self { next: 1 }
    }
}

impl IdAllocator {
    fn take(&mut self) -> u64 {
        let id = self.next;
        self.next += 1;
        id
    }

    /// Ensure future ids do not collide with one already in use.
    ///
    /// Importers assign ids from the source file, so the allocator has to be
    /// told about them or the next new object would reuse an existing id.
    pub fn reserve_above(&mut self, used: u64) {
        self.next = self.next.max(used + 1);
    }
}

/// Where an edit lands: the frame, and whether Auto Keyframe applies to it.
///
/// Carried as one value rather than two arguments so that the mode did not
/// have to be threaded through every editing path as a bare `bool`, where it
/// would eventually be passed in the wrong order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditAt {
    /// The frame the playhead is on.
    pub frame: u32,
    /// Make a keyframe of that frame first, if it has none.
    pub auto_key: bool,
    /// **Edit Multiple Frames.** When set, every keyframe *beginning* inside
    /// this inclusive range is edited, not only the one under the playhead —
    /// which is how a whole scene is shifted across without touching each
    /// drawing in turn.
    pub span: Option<(u32, u32)>,
}

impl EditAt {
    /// This frame, with no keyframe made — for edits that are on a keyframe by
    /// construction, or that create the artwork they are editing.
    pub fn exact(frame: u32) -> Self {
        Self {
            frame,
            auto_key: false,
            span: None,
        }
    }
}

/// Which frame of the newly picked symbol an instance starts on when it is
/// switched to another member of its set ([`Scene::pick_from_set`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SetStart {
    /// Carry on from the inner frame the instance was showing — frame 7 of
    /// `Raju_idle` becomes frame 7 of `Raju_wave`, fitted into its length.
    #[default]
    SameFrame,
    /// Start the new symbol from its own first frame.
    FromStart,
}

/// An immutable snapshot of the document.
#[derive(Debug)]
pub struct Scene {
    /// Private so every change goes through [`Scene::stage_mut`] and bumps the
    /// revision. As a public field it was possible to resize the stage without
    /// invalidating derived data or recording an undo step — a silent bug that
    /// only shows up later as a stale index.
    stage: StageProperties,
    /// The animated camera. Off until the user enables it. Private for the
    /// same reason as `stage`.
    camera: CameraTrack,
    /// The Shadow layer: each stage object's own shadow, keyed on its row
    /// under the camera's. See [`crate::shadow_layer`]. Private for the same
    /// reason as `stage`.
    shadows: ShadowLayer,
    /// Reusable symbols, organised into folders. Private for the same reason.
    library: Library,
    /// Imported sounds. Private for the same reason as the library.
    sounds: SoundLibrary,
    /// Bitmaps the document holds. See [`crate::image`].
    images: ImageLibrary,
    /// The lights. Private for the same reason: changing one has to bump the
    /// revision, or the renderer would keep drawing yesterday's shadows.
    lights: LightRig,
    /// The looping section, if there is one. Private for the same reason.
    looping: LoopRegion,
    /// The document's named colours. Private for the same reason.
    swatches: Swatches,
    layers: LayerStack,
    /// **The prose this scene was built from**, when it was built from prose.
    ///
    /// The director reads a paragraph and lays out a whole shot from it, and
    /// until this existed that paragraph was thrown away the moment the scene
    /// appeared: the animator was left with sixty layers and no record of the
    /// sentence that made them, and no way to change a word and try again
    /// without retyping the lot.
    ///
    /// Kept on the *scene* rather than beside it, so it travels wherever the
    /// scene does -- into a saved document, into a script's film, into an
    /// asset. Empty for every scene made by hand, which is most of them.
    brief: String,
    ids: IdAllocator,
    revision: u64,
    /// Symbols currently open for editing, outermost first.
    ///
    /// # Why this lives on the scene
    ///
    /// Animate's symbol editing mode redirects the *whole* authoring surface:
    /// the stage draws the symbol's contents, the timeline shows its frames,
    /// F6 inserts a keyframe on its layers, and selection addresses its
    /// objects. [`Scene::layers`] answering "the timeline the user is looking
    /// at" makes every panel and tool follow along at once. Threading a
    /// context parameter through seventy call sites would be the same
    /// behaviour with seventy more places to forget it.
    ///
    /// # Why it is not document state
    ///
    /// It is never serialised, never bumps the revision, and is not part of
    /// [`PartialEq`] — which symbol you happen to have open is not an edit,
    /// so it must not mark the document dirty or land in the undo history.
    /// [`Scene::stage_layers`] reaches the document's own timeline regardless
    /// of context, and that is what saving uses.
    editing: Vec<SymbolId>,
    /// Where each open symbol sits, one per entry in `editing`.
    ///
    /// Identity for a symbol opened from the Library — Animate's *Edit
    /// Symbol* — and the instance's own transform for one opened from the
    /// stage, which is *Edit in Place*. View state exactly as `editing` is.
    edit_places: Vec<Affine>,
    /// The frame the enclosing timeline was on when each open symbol was
    /// entered, one per entry in `editing`, so the levels around the open
    /// symbol (a head around its eye) are drawn as they stood. View state.
    edit_frames: Vec<u32>,
    /// Which instance each open symbol was opened from, one per entry in
    /// `editing`: the instance clicked in the parent timeline for *Edit in
    /// Place*, `None` for a symbol opened from the Library. Copy-on-write
    /// symbol edits ([`Scene::fork_edit_path`]) repoint exactly these. View
    /// state exactly as `editing` is.
    edit_origins: Vec<Option<EditOrigin>>,
    /// The document frame and layer depth the outermost symbol was opened
    /// in place at — the shot it was seen through. Inside, the playhead moves
    /// to the symbol's own frames, and reading an animated camera there put
    /// the artwork somewhere else the moment it was opened. View state
    /// exactly as `editing` is.
    edit_shot: Option<(u32, f64)>,
    /// Memoised resolved-bounds table, tagged with the symbol map it was built
    /// from. Rebuilding it is linear in the library, but resolving bounds is a
    /// per-object, per-frame operation on every selection, so even a linear
    /// rebuild every call is enough to lag a big import. Cached here so a
    /// steady document pays for it once. Interior-mutable and never part of the
    /// document's identity — not serialised, not compared, not undone.
    ///
    /// **Keyed by the library, not the revision**, and **shared with every
    /// clone**: the table describes only the symbols, so moving or resizing
    /// artwork on the stage — a new revision every pointer move — leaves it
    /// standing, and the stage's per-frame snapshot finds the table its
    /// document built (or builds it for both). Keyed by revision and empty in
    /// every clone, it was rebuilt on every frame the stage was drawn — three
    /// quarters of a frame's encode on a film with a big library, and why
    /// moving and resizing felt heavy. Sharing is safe because an entry only
    /// ever answers for the very symbol map it measured.
    bounds_cache: Arc<std::sync::RwLock<Option<BoundsEntry>>>,
    /// Memoised live-spring pose sequences, tagged with the revision they were
    /// built for. A spring modifier must be integrated forward across the whole
    /// span, which is too costly to redo for every ghost and scrub; computed
    /// once per `(object, chain root)` and held here. Interior-mutable and never
    /// part of the document's identity — same rules as [`Self::bounds_cache`].
    modifier_cache: std::sync::RwLock<Option<(u64, crate::modifier::SpringTable)>>,
}

impl Clone for Scene {
    fn clone(&self) -> Self {
        Self {
            stage: self.stage,
            camera: self.camera.clone(),
            shadows: self.shadows.clone(),
            library: self.library.clone(),
            sounds: self.sounds.clone(),
            images: self.images.clone(),
            lights: self.lights.clone(),
            looping: self.looping,
            swatches: self.swatches.clone(),
            layers: self.layers.clone(),
            brief: self.brief.clone(),
            ids: self.ids,
            revision: self.revision,
            editing: self.editing.clone(),
            edit_places: self.edit_places.clone(),
            edit_frames: self.edit_frames.clone(),
            edit_origins: self.edit_origins.clone(),
            edit_shot: self.edit_shot,
            // Shared: see `bounds_cache`.
            bounds_cache: Arc::clone(&self.bounds_cache),
            modifier_cache: std::sync::RwLock::new(None),
        }
    }
}

/// Invert an affine, or `None` when it has collapsed and cannot be undone.
fn invert(t: Affine) -> Option<Affine> {
    invert_affine(t)
}

/// Invert an affine, or `None` when it has collapsed and cannot be undone.
///
/// Public because the shell has to undo the same transforms the renderer
/// applies — a click inside a symbol opened in place is carried back through
/// exactly this.
pub fn invert_affine(t: Affine) -> Option<Affine> {
    let c = t.as_coeffs();
    let determinant = c[0] * c[3] - c[1] * c[2];
    (determinant.abs() > 1e-12).then(|| t.inverse())
}

/// Every symbol an object refers to, however deeply it is wrapped.
fn collect_symbols(object: &Object, out: &mut Vec<SymbolId>) {
    match &object.kind {
        ObjectKind::Instance(i) => out.push(i.symbol),
        ObjectKind::Group(children) => {
            for child in children {
                collect_symbols(child, out);
            }
        }
        ObjectKind::Armature(rig) => {
            for part in &rig.parts {
                collect_symbols(&part.artwork, out);
            }
        }
        ObjectKind::Shape(_) | ObjectKind::Warp(_) => {}
    }
}

/// Which pose [`Scene::clear_symbol_keyframes`] keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeepPose {
    /// What every layer shows on its first frame.
    First,
    /// What every layer shows at this frame of the symbol's timeline (clamped
    /// to each layer's last frame).
    Frame(u32),
}

/// What [`Scene::clear_symbol_keyframes`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClearReport {
    /// Keyframes turned back into normal frames.
    pub keyframes_cleared: usize,
    /// Layers that changed.
    pub layers: usize,
    /// Nested symbols visited besides the one asked for.
    pub symbols: usize,
}

/// What [`Scene::start_fresh`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FreshReport {
    /// Symbols visited (roots and nested), picker symbols excluded.
    pub symbols: usize,
    /// Keyframes turned back into normal frames inside symbols.
    pub keyframes_cleared: usize,
    /// Symbol layers that changed.
    pub layers: usize,
    /// Stage layers cut to one frame.
    pub stage_layers: usize,
    /// Stage keyframes dropped.
    pub stage_keyframes_cleared: usize,
    /// Audio guide layers removed from the stage.
    pub guides_removed: usize,
    /// Frame-picker symbols left alone.
    pub skipped: usize,
}

/// A place in the document: the symbols open, and how each was opened
/// ([`Scene::edit_view`]).
#[derive(Debug, Clone, Default)]
pub struct EditView {
    editing: Vec<SymbolId>,
    places: Vec<Affine>,
    frames: Vec<u32>,
    origins: Vec<Option<EditOrigin>>,
    shot: Option<(u32, f64)>,
}

/// **The instance a symbol on the edit path was opened from**: the object
/// clicked for *Edit in Place*, on its layer, in the keyframe showing at the
/// playhead, all in the parent timeline (the stage for the outermost symbol).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditOrigin {
    pub layer: LayerId,
    /// Start frame of the keyframe holding `object` when it was clicked.
    pub keyframe_start: u32,
    pub object: ObjectId,
}

/// How far *Protect Other Keyframes* lets an edit inside a shared symbol reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProtectScope {
    /// Only the clicked keyframe's instance gets the change.
    #[default]
    ThisKeyframe,
    /// The clicked keyframe and every later stage keyframe showing the symbol.
    FromHere,
}

/// What [`Scene::fork_edit_path`] copied: `(original, copy)` symbol ids,
/// outermost first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ForkReport {
    pub copied: Vec<(SymbolId, SymbolId)>,
}

/// Point the top-level instance `origin.object` in keyframe
/// `origin.keyframe_start` of layer `origin.layer` at `to`.
fn repoint_origin(layers: &mut LayerStack, origin: &EditOrigin, to: SymbolId) -> bool {
    let mut done = false;
    layers.update(origin.layer, |layer| {
        let Some(keyframe) = layer
            .frames
            .keyframes_mut()
            .iter_mut()
            .find(|k| k.start == origin.keyframe_start)
        else {
            return;
        };
        let Some(index) = keyframe
            .objects
            .iter()
            .position(|o| o.id == origin.object && o.instance().is_some())
        else {
            return;
        };
        let objects = Arc::make_mut(&mut keyframe.objects);
        if let ObjectKind::Instance(i) = &mut Arc::make_mut(&mut objects[index]).kind {
            i.symbol = to;
            done = true;
        }
    });
    done
}

/// Is `origin` a top-level instance of `symbol` in `layers`?
fn origin_points_at(layers: &LayerStack, origin: &EditOrigin, symbol: SymbolId) -> bool {
    layers
        .get(origin.layer)
        .and_then(|l| l.frames.keyframes().iter().find(|k| k.start == origin.keyframe_start))
        .is_some_and(|k| {
            k.objects.iter().any(|o| {
                o.id == origin.object && o.instance().is_some_and(|i| i.symbol == symbol)
            })
        })
}

/// The same thing: shared, or equal when looked at.
pub(crate) fn shared_or_equal<T: PartialEq>(a: &Arc<T>, b: &Arc<T>) -> bool {
    Arc::ptr_eq(a, b) || **a == **b
}

impl Scene {
    /// **Is this film, and what is open in it, exactly `other`?** Whatever the
    /// revision says: an edit can touch a thing and leave it as it was, and
    /// then there is nothing to undo.
    ///
    /// Parts still shared are the same without looking. Every field is named
    /// here, with no `..`: one added to [`Scene`] does not build until it is
    /// compared, because an edit to a field left out would be thrown away as
    /// no change at all.
    pub fn is_the_same_film_as(&self, other: &Self) -> bool {
        let Self {
            stage,
            camera,
            shadows,
            library,
            sounds,
            images,
            lights,
            looping,
            swatches,
            layers,
            brief,
            // Numbers handed out and never used, and the count of edits.
            ids: _,
            revision: _,
            editing,
            edit_places,
            edit_frames,
            edit_origins,
            edit_shot,
            // Worked out from the rest.
            bounds_cache: _,
            modifier_cache: _,
        } = self;
        layers.is_the_same_as(&other.layers)
            && library.is_the_same_as(&other.library)
            && *stage == other.stage
            && *camera == other.camera
            && *shadows == other.shadows
            && sounds.is_shared_with(&other.sounds)
            && images.is_shared_with(&other.images)
            && *lights == other.lights
            && *looping == other.looping
            && *swatches == other.swatches
            && *brief == other.brief
            && *editing == other.editing
            && *edit_places == other.edit_places
            && *edit_frames == other.edit_frames
            && *edit_origins == other.edit_origins
            && *edit_shot == other.edit_shot
    }
}

impl PartialEq for Scene {
    fn eq(&self, other: &Self) -> bool {
        self.stage == other.stage
            && self.camera == other.camera
            && self.shadows == other.shadows
            && self.library == other.library
            && self.sounds == other.sounds
            && self.lights == other.lights
            && self.looping == other.looping
            && self.swatches == other.swatches
            && self.layers == other.layers
            && self.brief == other.brief
            && self.ids == other.ids
            && self.revision == other.revision
    }
}

impl Default for Scene {
    fn default() -> Self {
        let mut scene = Self {
            stage: StageProperties::default(),
            camera: CameraTrack::new(),
            shadows: ShadowLayer::default(),
            library: Library::new(),
            sounds: SoundLibrary::default(),
            images: ImageLibrary::default(),
            lights: LightRig::default(),
            looping: LoopRegion::default(),
            // A new document opens with Animate's default palette, named.
            swatches: swatch::default_swatches(),
            layers: LayerStack::new(),
            brief: String::new(),
            ids: IdAllocator::default(),
            revision: 0,
            editing: Vec::new(),
            edit_places: Vec::new(),
            edit_frames: Vec::new(),
            edit_origins: Vec::new(),
            edit_shot: None,
            bounds_cache: Arc::default(),
            modifier_cache: std::sync::RwLock::new(None),
        };
        // Animate starts every document with one layer named "Layer_1".
        scene.add_layer("Layer_1", LayerKind::Normal);
        scene
    }
}

impl Scene {
    /// **The prose this scene was directed from**, or empty.
    ///
    /// See [`Self::brief`]. Shown in the Story panel, where it can be edited
    /// and re-directed.
    pub fn brief(&self) -> &str {
        &self.brief
    }

    /// Record the prose a scene was built from.
    ///
    /// Bumps the revision like any other edit: it is part of the document and
    /// a document that changed it is a document to save.
    pub fn set_brief(&mut self, brief: impl Into<String>) {
        self.brief = brief.into();
        self.bump();
    }

    /// An empty document with no layers at all.
    ///
    /// Importers want this; the editor wants [`Scene::default`].
    pub fn empty() -> Self {
        Self {
            stage: StageProperties::default(),
            camera: CameraTrack::new(),
            shadows: ShadowLayer::default(),
            library: Library::new(),
            sounds: SoundLibrary::default(),
            images: ImageLibrary::default(),
            lights: LightRig::default(),
            looping: LoopRegion::default(),
            // No palette: an importer builds the document, and whatever
            // palette it carries comes from the file rather than from here.
            swatches: Swatches::default(),
            layers: LayerStack::new(),
            brief: String::new(),
            ids: IdAllocator::default(),
            revision: 0,
            editing: Vec::new(),
            edit_places: Vec::new(),
            edit_frames: Vec::new(),
            edit_origins: Vec::new(),
            edit_shot: None,
            bounds_cache: Arc::default(),
            modifier_cache: std::sync::RwLock::new(None),
        }
    }

    /// Which edit this snapshot represents.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The timeline the user is currently authoring.
    ///
    /// In symbol editing mode this is the open symbol's own layer stack, so
    /// the stage, the timeline and every tool address the symbol's contents
    /// without knowing that they are doing so. Use [`Scene::stage_layers`]
    /// when you specifically mean the document's main timeline.
    pub fn layers(&self) -> &LayerStack {
        match self.editing.last() {
            // A symbol deleted while open falls back to the main timeline
            // rather than showing nothing.
            Some(id) => self.library.get(*id).map_or(&self.layers, |s| &s.layers),
            None => &self.layers,
        }
    }

    /// The document's own timeline, whatever is open for editing.
    ///
    /// Saving, and anything that has to see the whole document rather than the
    /// current view, comes here.
    pub fn stage_layers(&self) -> &LayerStack {
        &self.layers
    }

    /// Symbols open for editing, outermost first. Empty on the main timeline.
    ///
    /// The breadcrumb above the stage is built from this.
    pub fn edit_path(&self) -> &[SymbolId] {
        &self.editing
    }

    /// Which symbol is being edited, if any.
    pub fn editing_symbol(&self) -> Option<SymbolId> {
        self.editing.last().copied()
    }

    /// Open a symbol for editing, at the origin.
    ///
    /// Animate's **Edit Symbol**: the symbol is shown in its own space, in the
    /// middle of the stage, wherever its instances happen to be. Use
    /// [`Self::enter_symbol_in_place`] for the other one.
    ///
    /// Does not bump the revision: opening a symbol is navigation, not an
    /// edit, and marking the document dirty for it would be wrong.
    pub fn enter_symbol(&mut self, id: SymbolId) -> bool {
        self.enter_symbol_in_place(id, Affine::IDENTITY)
    }

    /// Open a symbol **where the instance that was clicked sits**.
    ///
    /// Animate's *Edit in Place*, and the difference is not cosmetic: a head
    /// drawn at the origin while its body is half a stage away cannot be
    /// judged against anything, and every nudge has to be imagined. `place` is
    /// the transform from this symbol's own space to the space of whatever is
    /// open now — the instance's matrix, and its layer's parenting with it.
    ///
    /// The places compose down the path, so opening a hand inside an arm
    /// inside a character lands the hand on the character's wrist.
    pub fn enter_symbol_in_place(&mut self, id: SymbolId, place: Affine) -> bool {
        self.enter_symbol_in_place_from(id, place, None)
    }

    /// [`Self::enter_symbol_in_place`], recording which instance was clicked
    /// (`origin`), so a protected edit can fork the path for that keyframe
    /// alone. `None` behaves exactly like opening from the Library.
    pub fn enter_symbol_in_place_from(
        &mut self,
        id: SymbolId,
        place: Affine,
        origin: Option<EditOrigin>,
    ) -> bool {
        if self.library.get(id).is_none() {
            return false;
        }
        // Re-entering a symbol already on the path would let a user walk a
        // cycle forever; jump back to that level instead.
        if let Some(index) = self.editing.iter().position(|s| *s == id) {
            self.editing.truncate(index + 1);
            self.edit_places.truncate(index + 1);
            self.edit_frames.truncate(index + 1);
            self.edit_origins.truncate(index + 1);
        } else {
            self.editing.push(id);
            self.edit_places.push(place);
            self.edit_frames.push(0);
            self.edit_origins.push(origin);
        }
        true
    }

    /// Which instance each open symbol was opened from, one per entry in
    /// [`Self::edit_path`]; `None` where it was opened from the Library.
    pub fn edit_origins(&self) -> &[Option<EditOrigin>] {
        &self.edit_origins
    }

    /// **The levels around the open symbol**, outermost first: each
    /// enclosing symbol opened in place, with where it sits in the document's
    /// space and the frame it was on when the next level was entered. Editing
    /// an eye inside a head inside a character gives the character and the
    /// head, so the head's other parts can be drawn pale around the eye, as
    /// Animate does. A level is left out when anything inside it was opened
    /// from the Library: it does not stand around the open symbol then.
    pub fn enclosing_levels(&self) -> Vec<(SymbolId, Affine, u32)> {
        let n = self.editing.len();
        let mut levels = Vec::new();
        let mut place = Affine::IDENTITY;
        for k in 0..n.saturating_sub(1) {
            place = place * self.edit_places.get(k).copied().unwrap_or(Affine::IDENTITY);
            let inner_in_place = (k + 1..n).all(|i| self.edit_origins.get(i).is_some_and(Option::is_some));
            if inner_in_place {
                let frame = self.edit_frames.get(k + 1).copied().unwrap_or(0);
                levels.push((self.editing[k], place, frame));
            }
        }
        levels
    }

    /// Where the symbol being edited sits, in the document's own space.
    ///
    /// Identity on the main timeline, and identity for a symbol opened from
    /// the Library rather than from the stage.
    pub fn edit_place(&self) -> Affine {
        self.edit_places
            .iter()
            .fold(Affine::IDENTITY, |acc, place| acc * *place)
    }

    /// Record the shot a symbol opened in place from the main timeline was
    /// seen through: the document `frame` it was clicked on and the `depth`
    /// of the layer it sat on. Ignored deeper in, where the outermost shot
    /// still frames everything.
    pub fn set_edit_shot(&mut self, frame: u32, depth: f64) {
        if let Some(last) = self.edit_frames.last_mut() {
            *last = frame;
        }
        if self.editing.len() == 1 {
            self.edit_shot = Some((frame, depth));
        }
    }

    /// The layer depth the shot around an open symbol is seen at: the depth of
    /// the layer it was opened from, while it is open in place; `depth`
    /// otherwise. The partner of [`Self::context_frame`].
    pub fn context_depth(&self, depth: f64) -> f64 {
        match self.edit_shot {
            Some((_, at)) if !self.editing.is_empty() => at,
            _ => depth,
        }
    }

    /// The document frame the stage around an open symbol shows: the one it
    /// was opened on, not the symbol's own playhead. `frame` on the main
    /// timeline, and for a symbol opened from the Library.
    pub fn context_frame(&self, frame: u32) -> u32 {
        match self.edit_shot {
            Some((at, _)) if !self.editing.is_empty() => at,
            _ => frame,
        }
    }

    /// **The camera the open symbol is drawn through**, so opening a symbol
    /// leaves it exactly where it stood on the stage — camera on or off.
    ///
    /// On the main timeline this is [`Self::camera_transform`]. Inside a
    /// symbol opened in place it is the camera at the document frame and
    /// layer depth it was opened from ([`Self::set_edit_shot`]): the symbol's
    /// own frames are not the document's, and an animated camera read at
    /// them, or a parallax layer read at depth zero, moved the artwork.
    pub fn edit_camera(&self, frame: u32) -> Affine {
        match self.edit_shot {
            Some((at, depth)) if !self.editing.is_empty() => self
                .camera_transform_at_depth(at, depth)
                .unwrap_or_else(|| self.camera_transform(at)),
            _ => self.camera_transform(frame),
        }
    }

    /// [`Self::edit_camera`] as the editor's pointer mapping takes it: the
    /// depth-zero shot on the main timeline (tilt included), the shot the
    /// open symbol was entered through inside one. `None` when the shot
    /// cannot be drawn at all.
    pub fn edit_projection(&self, frame: u32) -> Option<buzz_geom::Projection> {
        match self.edit_shot {
            Some(_) if !self.editing.is_empty() => Some(buzz_geom::Projection::from_affine(self.edit_camera(frame))),
            _ => self.camera_projection_at_depth(frame, 0.0),
        }
    }

    /// Step out one level, towards the main timeline.
    pub fn exit_symbol(&mut self) -> bool {
        self.edit_places.pop();
        self.edit_frames.pop();
        self.edit_origins.pop();
        let left = self.editing.pop().is_some();
        if self.editing.is_empty() {
            self.edit_shot = None;
        }
        left
    }

    /// Where the user is: the symbols open and how each was opened, to come
    /// back to with [`Self::restore_edit_view`].
    pub fn edit_view(&self) -> EditView {
        EditView {
            editing: self.editing.clone(),
            places: self.edit_places.clone(),
            frames: self.edit_frames.clone(),
            origins: self.edit_origins.clone(),
            shot: self.edit_shot,
        }
    }

    /// Go back to a place noted by [`Self::edit_view`]. Navigation, not an
    /// edit. A symbol deleted since is where it stops.
    pub fn restore_edit_view(&mut self, view: &EditView) {
        let keep = view.editing.iter().take_while(|id| self.library.get(**id).is_some()).count();
        self.editing = view.editing[..keep].to_vec();
        self.edit_places = view.places[..keep].to_vec();
        self.edit_frames = view.frames[..keep].to_vec();
        self.edit_origins = view.origins[..keep].to_vec();
        self.edit_shot = if keep == 0 { None } else { view.shot };
    }

    /// Run `f` with `symbol` open, then leave the user where they were.
    /// `None` when there is no such symbol.
    pub fn with_symbol_open<R>(&mut self, symbol: SymbolId, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        self.library.get(symbol)?;
        let view = self.edit_view();
        self.edit_document();
        self.enter_symbol(symbol);
        let out = f(self);
        self.restore_edit_view(&view);
        Some(out)
    }

    /// Return all the way to the main timeline.
    pub fn edit_document(&mut self) {
        self.editing.clear();
        self.edit_places.clear();
        self.edit_frames.clear();
        self.edit_origins.clear();
        self.edit_shot = None;
    }

    /// **Copy-on-write for a symbol edited in place** (*Protect Other
    /// Keyframes*).
    ///
    /// Called after an edit, with the scene as it stood `before` it. When a
    /// symbol on the open path that is used more than once was changed, the
    /// path from the first shared symbol inwards is forked: each copy takes the
    /// edited content, each original goes back to `before`'s, and the clicked
    /// instances are repointed at the copies, so only the clicked keyframe
    /// changes ([`ProtectScope::FromHere`] also takes later stage keyframes).
    /// The edit path is rewritten to the copies. `None` when nothing needed
    /// forking or any symbol on the path was opened from the Library.
    pub fn fork_edit_path(&mut self, before: &Scene, scope: ProtectScope) -> Option<ForkReport> {
        let path = self.editing.clone();
        if path.is_empty() || self.edit_origins.len() != path.len() {
            return None;
        }
        let origins: Vec<EditOrigin> = self.edit_origins.iter().copied().collect::<Option<_>>()?;
        let usage = before.symbol_usage();
        let k = path
            .iter()
            .position(|id| usage.get(id).copied().unwrap_or(0) > 1)?;
        // Only a change at or inside the first shared symbol reaches other
        // keyframes; every symbol from there in must exist on both sides.
        let mut changed = false;
        for id in &path[k..] {
            let (Some(old), Some(new)) = (before.library.get(*id), self.library.get(*id)) else {
                return None;
            };
            if !Arc::ptr_eq(old, new) && old != new {
                changed = true;
            }
        }
        if !changed {
            return None;
        }
        // Every instance to repoint has to be where the origins say, or the
        // copy would be left unreferenced and the edit would vanish.
        for i in k..path.len() {
            let found = if i == 0 {
                origin_points_at(&self.layers, &origins[0], path[0])
            } else {
                self.library
                    .get(path[i - 1])
                    .is_some_and(|s| origin_points_at(&s.layers, &origins[i], path[i]))
            };
            if !found {
                return None;
            }
        }

        let suffix = format!(" (f{})", origins[0].keyframe_start + 1);
        let mut copied = Vec::new();
        for &old in &path[k..] {
            let mut copy = (**self.library.get(old)?).clone();
            let original = (**before.library.get(old)?).clone();
            let new_id = SymbolId(self.ids.take());
            copy.id = new_id;
            copy.name = self.library.unique_name(&format!("{}{suffix}", copy.name));
            copy.set = Vec::new();
            self.library.insert(copy);
            self.library.update(old, |s| *s = original);
            copied.push((old, new_id));
        }

        // The first shared symbol's instance lives in the stage or in a
        // private parent; each deeper one inside the previous copy.
        let (old_k, new_k) = copied[0];
        if k == 0 {
            repoint_origin(&mut self.layers, &origins[0], new_k);
            if scope == ProtectScope::FromHere {
                let from = origins[0].keyframe_start;
                let ids: Vec<LayerId> = self.layers.iter().map(|l| l.id).collect();
                for layer in ids {
                    self.layers.update(layer, |layer| {
                        for keyframe in layer.frames.keyframes_mut() {
                            if keyframe.start < from
                                || !keyframe
                                    .objects
                                    .iter()
                                    .any(|o| o.instance().is_some_and(|i| i.symbol == old_k))
                            {
                                continue;
                            }
                            for object in Arc::make_mut(&mut keyframe.objects) {
                                if object.instance().is_some_and(|i| i.symbol == old_k)
                                    && let ObjectKind::Instance(i) = &mut Arc::make_mut(object).kind
                                {
                                    i.symbol = new_k;
                                }
                            }
                        }
                    });
                }
            }
        } else {
            let parent = path[k - 1];
            let origin = origins[k];
            self.library.update(parent, |s| {
                repoint_origin(&mut s.layers, &origin, new_k);
            });
        }
        for i in 1..copied.len() {
            let parent = copied[i - 1].1;
            let origin = origins[k + i];
            let to = copied[i].1;
            self.library.update(parent, |s| {
                repoint_origin(&mut s.layers, &origin, to);
            });
        }
        for (i, (_, new)) in copied.iter().enumerate() {
            self.editing[k + i] = *new;
        }
        self.bump();
        Some(ForkReport { copied })
    }

    /// **Deep-fork a stage instance's character** (*Protect Other Keyframes*,
    /// K3): every symbol reachable from the instance `origin` names (on the
    /// main timeline) is copied once, cycle-safe, as name + `" (f<keyframe
    /// start + 1>)"` with an empty `set`. Instances inside the copies point at
    /// the copies, and `origin`'s instance is repointed at the top copy, so a
    /// whole-character command applied to the copies changes only that
    /// keyframe. `None` when `origin` is not an instance on the stage.
    pub fn fork_instance_subtree(&mut self, origin: EditOrigin) -> Option<ForkReport> {
        let top = self
            .layers
            .get(origin.layer)?
            .frames
            .keyframes()
            .iter()
            .find(|k| k.start == origin.keyframe_start)?
            .objects
            .iter()
            .find(|o| o.id == origin.object)?
            .instance()?
            .symbol;
        // Breadth-first, outermost first, each symbol once.
        let mut order: Vec<SymbolId> = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        let mut queue = std::collections::VecDeque::from([top]);
        while let Some(id) = queue.pop_front() {
            if !seen.insert(id) {
                continue;
            }
            let Some(symbol) = self.library.get(id) else {
                continue;
            };
            order.push(id);
            let mut reached = Vec::new();
            for layer in symbol.layers.iter() {
                for object in layer.all_objects() {
                    collect_symbols(object, &mut reached);
                    for view in object.turnaround.views() {
                        collect_symbols(&view.drawing, &mut reached);
                    }
                }
            }
            queue.extend(reached.into_iter().filter(|s| !seen.contains(s)));
        }
        if order.is_empty() {
            return None;
        }

        let map: std::collections::BTreeMap<SymbolId, SymbolId> = order
            .iter()
            .map(|&old| (old, SymbolId(self.ids.take())))
            .collect();
        let repoint = |object: &mut Object, n: &mut usize| {
            if let ObjectKind::Instance(i) = &mut object.kind
                && let Some(&to) = map.get(&i.symbol)
            {
                i.symbol = to;
                *n += 1;
            }
        };
        let suffix = format!(" (f{})", origin.keyframe_start + 1);
        let mut copied = Vec::new();
        for &old in &order {
            let mut copy = (**self.library.get(old)?).clone();
            copy.id = map[&old];
            copy.name = self.library.unique_name(&format!("{}{suffix}", copy.name));
            copy.set = Vec::new();
            let layer_ids: Vec<LayerId> = copy.layers.iter().map(|l| l.id).collect();
            for layer in layer_ids {
                copy.layers.update(layer, |l| {
                    for keyframe in l.frames.keyframes_mut() {
                        for object in Arc::make_mut(&mut keyframe.objects).iter_mut() {
                            let mut n = 0;
                            walk_objects(Arc::make_mut(object), &repoint, &mut n);
                        }
                    }
                });
            }
            self.library.insert(copy);
            copied.push((old, map[&old]));
        }
        repoint_origin(&mut self.layers, &origin, map[&top]);
        self.bump();
        Some(ForkReport { copied })
    }

    pub fn stage(&self) -> &StageProperties {
        &self.stage
    }

    /// Mutable stage properties. Bumps the revision.
    pub fn stage_mut(&mut self) -> &mut StageProperties {
        self.revision += 1;
        &mut self.stage
    }

    pub fn camera(&self) -> &CameraTrack {
        &self.camera
    }

    /// Mutable camera track. Bumps the revision, so camera moves are undoable.
    pub fn camera_mut(&mut self) -> &mut CameraTrack {
        self.revision += 1;
        &mut self.camera
    }

    /// The Shadow layer. See [`crate::shadow_layer`].
    pub fn shadow_layer(&self) -> &ShadowLayer {
        &self.shadows
    }

    /// Mutable Shadow layer. Bumps the revision, so every change is undoable.
    pub fn shadow_layer_mut(&mut self) -> &mut ShadowLayer {
        self.revision += 1;
        &mut self.shadows
    }

    /// **The run of frames an object's own keyframe covers at `frame`**, on
    /// the main timeline: from the keyframe it stands on to the next one, a
    /// tween carrying on through. `None` when it is not on the stage there.
    /// See [`ShadowLayer::state_at_in`].
    pub fn object_key_span(&self, frame: u32, id: ObjectId) -> Option<shadow_layer::KeySpan> {
        let layer = self
            .stage_layers()
            .iter()
            .find(|l| l.frames.objects_at(frame).iter().any(|o| o.id == id))?;
        let keys = layer.frames.keyframes();
        let here = keys.iter().rposition(|k| k.start <= frame)?;
        let mut first = here;
        while first > 0 && keys[first - 1].tween.is_active() {
            first -= 1;
        }
        let mut last = here;
        while keys[last].tween.is_active() && last + 1 < keys.len() {
            last += 1;
        }
        let end = keys.get(last + 1).map(|k| k.start);
        Some(shadow_layer::KeySpan { start: keys[first].start, end })
    }

    /// **Every object's shadow at `frame`, as drawn**: the Shadow row's keys,
    /// each object's kept to its own keyframe ([`ShadowLayer::state_at_in`]).
    pub fn shadow_state_at(&self, frame: u32) -> std::collections::BTreeMap<ObjectId, ObjectShadow> {
        self.shadows.state_at_in(frame, |id| self.object_key_span(frame, id))
    }

    /// **Move the camera nearer or further, carrying the layers with it.**
    ///
    /// A layer's depth is measured from the focal plane, so what counts as in
    /// front of the lens moves when the lens does. Setting the focal distance
    /// through the field alone left every layer where it was: pull a 6000-unit
    /// camera in to 200 and a layer parked at −5700 is suddenly four thousand
    /// units *behind* it, `CameraTrack::depth_scale` answers `None`, and the
    /// layer stops being drawn — artwork vanishing off the stage with nothing
    /// on screen having touched it.
    ///
    /// So this is the way to set it. Any layer nearer than
    /// [`CameraTrack::nearest_depth`] is carried forward to that bound — the
    /// same one every control that moves a layer already respects. Only the
    /// near side: a layer behind the stage merely gets smaller, and clamping it
    /// would throw away staging that was never in danger. A layer already in
    /// front of the new bound does not move at all, which is almost all of them
    /// almost always, and every layer on the stage.
    pub fn set_focal_distance(&mut self, distance: f64) {
        // A distance that is not a distance would put `nearest_depth` on top of
        // the stage and flatten every layer against it — a destructive edit
        // from a value no control can produce but a script can. `from_parts`
        // refuses the same values when reading a file, for the same reason.
        if !distance.is_finite() || distance <= 0.0 {
            return;
        }
        self.camera_mut().focal_distance = distance;
        let nearest = self.camera.nearest_depth();
        let squeezed: Vec<LayerId> = self
            .layers()
            .iter()
            .filter(|l| l.depth < nearest)
            .map(|l| l.id)
            .collect();
        for id in squeezed {
            self.update_layer(id, |l| l.depth = nearest);
        }
    }

    /// **Auto Depth** (user 2026-11-17: "an auto layer depth feature based on
    /// the layers"): the depth every stage layer would be given.
    ///
    /// The name decides the band — sky and background far back, midground
    /// (trees, buildings, hills) between, foreground in front of the stage,
    /// and everything else, characters among them, on the stage itself, where
    /// artwork keeps its size — and the timeline's order spaces the layers
    /// out inside their band, the higher one nearer. A folder (a character, a
    /// puppet) is one layer here: everything filed in it takes its depth, so
    /// a character never comes apart. A mask and the layers it clips, and a
    /// guide and the layers following it, go together. The bands are kept
    /// shallow, so a background shrinks by a quarter at most.
    pub fn auto_depths(&self) -> Vec<(LayerId, f64)> {
        let layers = self.stage_layers();
        let focal = self.camera().focal_distance;
        let nearest = self.camera().nearest_depth();
        // Units front first: the layers of each, and the band its lead's name gives.
        let mut units: Vec<(Vec<LayerId>, DepthBand)> = Vec::new();
        for layer in layers.iter().filter(|l| l.parent.is_none()) {
            let follows = matches!(layer.kind, LayerKind::Masked | LayerKind::Guided);
            match units.last_mut() {
                Some((unit, _)) if follows => unit.push(layer.id),
                _ => {
                    let band = if layer.cast_source.is_some() || layer.puppet {
                        DepthBand::Stage
                    } else {
                        depth_band_of(&layer.name).unwrap_or(DepthBand::Stage)
                    };
                    units.push((vec![layer.id], band));
                }
            }
        }
        let mut depth_of: std::collections::HashMap<LayerId, f64> = std::collections::HashMap::new();
        for band in [DepthBand::Near, DepthBand::Stage, DepthBand::Mid, DepthBand::Far] {
            let (front, back) = band.range();
            let members: Vec<&Vec<LayerId>> = units.iter().filter(|(_, b)| *b == band).map(|(u, _)| u).collect();
            let n = members.len();
            for (i, unit) in members.into_iter().enumerate() {
                let t = if n == 1 { 0.5 } else { i as f64 / (n - 1) as f64 };
                let depth = ((front + (back - front) * t) * focal).max(nearest * 0.5);
                for id in unit {
                    depth_of.insert(*id, depth);
                }
            }
        }
        // Filed layers take their top folder's depth.
        let root = |mut id: LayerId| {
            for _ in 0..64 {
                match layers.get(id).and_then(|l| l.parent) {
                    Some(p) => id = p,
                    None => break,
                }
            }
            id
        };
        layers
            .iter()
            .filter_map(|l| Some((l.id, *depth_of.get(&root(l.id))?)))
            .collect()
    }

    /// Give every stage layer its [`Self::auto_depths`] depth. Whether any
    /// moved; a layer already there is not touched, so this is free to run
    /// after every edit. Nothing happens while a symbol is open for editing.
    pub fn apply_auto_depth(&mut self) -> bool {
        if !self.edit_path().is_empty() {
            return false;
        }
        let mut changed = false;
        for (id, depth) in self.auto_depths() {
            if self.stage_layers().get(id).is_some_and(|l| (l.depth - depth).abs() > 1e-9) {
                changed |= self.update_layer(id, |l| l.depth = depth);
            }
        }
        changed
    }

    pub fn library(&self) -> &Library {
        &self.library
    }

    /// Mutable library. Bumps the revision, so library edits are undoable.
    pub fn library_mut(&mut self) -> &mut Library {
        self.revision += 1;
        &mut self.library
    }

    /// Change a symbol's type — Movie Clip, Graphic or Button — as Animate's
    /// Symbol Properties does. Every instance of it follows: a graphic plays
    /// on its parent's timeline (and takes Loop, Play Once or Single Frame),
    /// a movie clip holds its first frame while authoring. The instances keep
    /// their first frame and looping, so switching back loses nothing. False
    /// when there is no such symbol or it is already that type.
    pub fn set_symbol_kind(&mut self, id: SymbolId, kind: SymbolKind) -> bool {
        if self.library.get(id).is_none_or(|s| s.kind == kind) {
            return false;
        }
        self.library_mut().update(id, |s| s.kind = kind)
    }

    // -- lighting ------------------------------------------------------------

    /// The document's named colours.
    pub fn swatches(&self) -> &Swatches {
        &self.swatches
    }

    /// Mutable palette. Bumps the revision, so naming a colour is undoable and
    /// marks the document dirty — it is part of the file, not a preference.
    pub fn swatches_mut(&mut self) -> &mut Swatches {
        self.revision += 1;
        &mut self.swatches
    }

    /// Add a colour to the palette.
    pub fn add_swatch(&mut self, name: &str, color: Color, folder: Option<String>) -> SwatchId {
        self.revision += 1;
        self.swatches.add(name, color, folder)
    }

    /// The section of the timeline that repeats, if any.
    pub fn looping(&self) -> &LoopRegion {
        &self.looping
    }

    /// Mutable loop region. Bumps the revision, so setting one is undoable.
    pub fn looping_mut(&mut self) -> &mut LoopRegion {
        self.revision += 1;
        &mut self.looping
    }

    /// The document frame to draw for each frame of the **finished film**.
    ///
    /// Without a loop region this is every frame once, and every caller that
    /// walks it behaves exactly as it did before there was such a thing.
    pub fn playlist(&self) -> Vec<u32> {
        self.looping.playlist(self.frame_count())
    }

    /// How long the finished film is, in frames — which is longer than the
    /// timeline when a section repeats.
    pub fn rendered_frame_count(&self) -> u32 {
        self.looping.rendered_length(self.frame_count())
    }

    /// The document's lights.
    pub fn lights(&self) -> &LightRig {
        &self.lights
    }

    /// Mutable lights. Bumps the revision, so moving a light is undoable and
    /// invalidates whatever the renderer had cached.
    pub fn lights_mut(&mut self) -> &mut LightRig {
        self.revision += 1;
        &mut self.lights
    }

    /// **Where a light sits in the layer stack**: the stage layer it is
    /// directly above, or `None` for the top of the stack. An anchor naming a
    /// layer that no longer exists reads as the top, which is how the
    /// renderer reads it too. See [`buzz_light::Light::above`].
    pub fn light_slot(&self, id: LightId) -> Option<LayerId> {
        let above = LayerId(self.lights.get(id)?.above?);
        self.stage_layer_index(above).map(|_| above)
    }

    /// Put a light directly above `above` in the stage's layer stack — it then
    /// lights that layer and those below it — or at the top with `None`.
    /// Returns whether anything changed.
    pub fn place_light(&mut self, id: LightId, above: Option<LayerId>) -> bool {
        let above = above.filter(|l| self.stage_layer_index(*l).is_some());
        if self.lights.get(id).is_none() || self.light_slot(id) == above {
            return false;
        }
        if let Some(light) = self.lights_mut().get_mut(id) {
            light.above = above.map(|l| l.0);
        }
        true
    }

    /// Add a light, with a fresh id and a name that is not taken.
    pub fn add_light(&mut self, kind: LightKind) -> LightId {
        let id = LightId(self.ids.take());
        let base = kind.label();
        let mut name = base.to_string();
        for n in 2..10_000 {
            if !self.lights.lights.iter().any(|l| l.name == name) {
                break;
            }
            name = format!("{base} {n}");
        }

        let light = Light::new(id, name, kind);
        let rig = self.lights_mut();
        rig.lights.push(light);
        // Adding the first light switches the rig on: an animator who asks for
        // a sun means to see one, and a light that does nothing until a second
        // switch is found is a bug report waiting to happen.
        rig.enabled = true;
        id
    }

    /// How far artwork on `layer` stands above the surface its shadow falls
    /// on, for a given light.
    ///
    /// Flat artwork has no thickness, so the light's standing height is the
    /// base; a layer pushed towards the camera really is further in front of
    /// the background, and its shadow lengthens by exactly that much.
    pub fn shadow_height(&self, layer_depth: f64, light: &Light) -> f64 {
        let receiver = self.receiving_depth();
        (light.standing_height + (receiver - layer_depth)).max(0.0)
    }

    /// The depth of the surface shadows fall on: the furthest layer back.
    pub fn receiving_depth(&self) -> f64 {
        self.stage_layers()
            .iter()
            .map(|l| l.depth)
            .fold(0.0f64, f64::max)
    }

    // -- sound ---------------------------------------------------------------

    /// Imported sounds.
    pub fn sounds(&self) -> &SoundLibrary {
        &self.sounds
    }

    /// The document's bitmaps.
    pub fn images(&self) -> &ImageLibrary {
        &self.images
    }

    /// Mutable bitmap library. Bumps the revision, so importing is undoable.
    pub fn images_mut(&mut self) -> &mut ImageLibrary {
        self.revision += 1;
        &mut self.images
    }

    /// Allocate a bitmap id without putting anything in the library yet.
    ///
    /// For paint, which builds its own pixels rather than decoding a file.
    pub fn next_image_id(&mut self) -> ImageId {
        ImageId(self.ids.take())
    }

    /// Decode a bitmap file into the library, giving it a fresh id and a name
    /// no other bitmap has.
    ///
    /// Decoding here rather than in the caller means a file that cannot be read
    /// fails *before* the document is touched — the same rule sound import
    /// follows, and for the same reason: a library entry that shows nothing is
    /// worse than a refused import.
    pub fn add_image(
        &mut self,
        name: &str,
        bytes: &[u8],
    ) -> Result<std::sync::Arc<ImageAsset>, crate::image::ImageError> {
        let id = ImageId(self.ids.take());
        let name = self.images.unique_name(name);
        let asset = ImageAsset::decode(id, name, bytes)?;
        Ok(self.images_mut().insert(asset))
    }

    /// Import a bitmap and place it as a shape filled with it.
    ///
    /// **This is Animate's Import *and* its Break Apart in one step**, and
    /// deliberately so. A placed bitmap that is not yet artwork can only be
    /// moved and scaled; every other thing an animator wants to do to it —
    /// cut the sky out, rub away an edge, keep the tree — needs it broken
    /// apart first. Arriving already broken apart skips a step nobody ever
    /// wants to skip, and costs nothing, because the shape it makes is an
    /// ordinary rectangle that behaves exactly as a drawn one does.
    pub fn place_image(
        &mut self,
        layer: LayerId,
        frame: u32,
        asset: std::sync::Arc<ImageAsset>,
        at: Point,
    ) -> Option<ObjectId> {
        let natural = crate::image::ImageFill::natural_rect(&asset);
        let rect = Rect::new(at.x, at.y, at.x + natural.width(), at.y + natural.height());
        self.place_image_in(layer, frame, asset, rect)
    }

    /// Place a bitmap filling an exact rectangle, as [`Scene::place_image`]
    /// does at its natural size.
    pub fn place_image_in(
        &mut self,
        layer: LayerId,
        frame: u32,
        asset: std::sync::Arc<ImageAsset>,
        rect: Rect,
    ) -> Option<ObjectId> {
        let fill = crate::image::ImageFill::new(asset, rect);
        let shape = ShapeData {
            path: buzz_geom::Shape::to_path(&rect, 1e-9),
            fill: Some(FillSpec::image(fill)),
            stroke: None,
            blend: PaintBlend::Normal,
        };
        self.add_shape_at(layer, frame, shape)
    }

    /// Mutable sound library. Bumps the revision, so importing is undoable.
    pub fn sounds_mut(&mut self) -> &mut SoundLibrary {
        self.revision += 1;
        &mut self.sounds
    }

    /// Import a sound, giving it a unique name and a fresh id.
    pub fn add_sound(
        &mut self,
        name: &str,
        data: std::sync::Arc<Vec<u8>>,
        format: &str,
        sample_rate: u32,
        channels: u16,
        length: u64,
    ) -> SoundId {
        let id = SoundId(self.ids.take());
        let name = self.sounds.unique_name(name);
        self.sounds_mut().insert(SoundAsset {
            id,
            name,
            data,
            format: format.to_ascii_lowercase(),
            sample_rate,
            channels,
            length,
        });
        id
    }

    /// Attach a sound to the keyframe governing `frame` on `layer`.
    ///
    /// Animate attaches sound to a *keyframe*, not to a layer, so one layer
    /// can carry a whole scene's effects. Returns whether there was a keyframe
    /// to attach it to.
    pub fn set_frame_sound(&mut self, layer: LayerId, frame: u32, sound: Option<SoundRef>) -> bool {
        let mut attached = false;
        self.update_layer(layer, |l| {
            if let Some(keyframe) = l.frames.keyframe_at_mut(frame) {
                keyframe.sound = sound;
                attached = true;
            }
        });
        attached
    }

    /// The sound on the keyframe governing `frame`.
    pub fn frame_sound(&self, layer: LayerId, frame: u32) -> Option<SoundRef> {
        self.layers()
            .get(layer)?
            .frames
            .keyframe_at(frame)
            .and_then(|k| k.sound)
    }

    /// Every sound on the **document's own timeline**, with the frame it
    /// starts on.
    ///
    /// # Why this reads the stage timeline, always
    ///
    /// This is what plays. It deliberately ignores which symbol is open for
    /// editing, so the dialogue on the root timeline keeps sounding when you
    /// step into a character to animate its walk — and when you step from
    /// there into its head to animate the mouth. The sound belongs to the
    /// document; the symbol you are inside is a view of it.
    ///
    /// It is the same distinction saving makes, for the same reason.
    pub fn stage_cues(&self) -> Vec<SoundCue> {
        cues_on(self.stage_layers())
    }

    /// Every sound on the timeline of the **symbol open for editing**: its own
    /// dialogue or effects, heard while it is open, on top of the document's
    /// soundtrack ([`Self::stage_cues`]) which keeps playing too. Empty on the
    /// main timeline. Nothing inside a symbol plays from the main timeline, as
    /// in Animate, where a graphic symbol's sounds are not heard.
    pub fn open_symbol_cues(&self) -> Vec<SoundCue> {
        if self.editing.is_empty() {
            return Vec::new();
        }
        cues_on(self.layers())
    }

    /// **The main sound** of the timeline being edited (the open symbol's, else
    /// the main timeline's): the first cue (a streamed one first) on its layer
    /// marked [`Layer::main_sound`]. `None` when no layer of it is marked.
    pub fn main_sound_cue(&self) -> Option<SoundCue> {
        main_cue_on(self.layers())
    }

    /// **Every layer as long as the longest**, on the timeline being edited:
    /// a layer shorter than the longest is extended (held on its last
    /// keyframe), none is shortened. What Equal Layer Lengths runs after each
    /// edit, so a drawing put on a layer is seen for the whole timeline.
    pub fn equalize_layer_lengths(&mut self) {
        let longest = self.layers().iter().filter(|l| l.kind != LayerKind::Folder).map(|l| l.frames.length()).max().unwrap_or(0);
        let short: Vec<LayerId> = self
            .layers()
            .iter()
            .filter(|l| l.kind != LayerKind::Folder && l.frames.length() < longest)
            .map(|l| l.id)
            .collect();
        for id in short {
            self.update_layer(id, |l| {
                l.frames.insert_frame(longest - 1);
            });
        }
    }

    /// [`Self::main_sound_cue`] of the main timeline, whatever is open.
    pub fn stage_main_sound_cue(&self) -> Option<SoundCue> {
        main_cue_on(self.stage_layers())
    }

    /// Make `layer` the **main sound layer** of the timeline being edited, and
    /// no other layer of it. See [`Layer::main_sound`].
    pub fn set_main_sound_layer(&mut self, layer: LayerId) {
        let ids: Vec<LayerId> = self.layers().iter().map(|l| l.id).collect();
        for id in ids {
            self.update_layer(id, |l| l.main_sound = id == layer);
        }
    }

    /// Bitmaps drawn anywhere — the stage, symbols, groups, rigs — counted as
    /// the shapes whose fill or stroke is the bitmap. What Delete in the
    /// Library checks before it lets a picture go.
    pub fn image_usage(&self) -> std::collections::BTreeMap<ImageId, usize> {
        let mut counts = std::collections::BTreeMap::new();

        fn shape(data: &ShapeData, counts: &mut std::collections::BTreeMap<ImageId, usize>) {
            let fill = data.fill.as_ref().map(|f| &f.paint);
            let stroke = data.stroke.as_ref().map(|s| &s.paint);
            for paint in fill.into_iter().chain(stroke) {
                if let Some(image) = paint.image() {
                    *counts.entry(image.asset.id).or_insert(0) += 1;
                }
            }
        }

        fn walk(object: &Object, counts: &mut std::collections::BTreeMap<ImageId, usize>) {
            match &object.kind {
                ObjectKind::Shape(data) => shape(data, counts),
                ObjectKind::Warp(warp) => shape(&warp.shape, counts),
                ObjectKind::Group(children) => {
                    for c in children {
                        walk(c, counts);
                    }
                }
                ObjectKind::Armature(rig) => {
                    for part in &rig.parts {
                        walk(&part.artwork, counts);
                    }
                }
                ObjectKind::Instance(_) => {}
            }
        }

        let stage = self.stage_layers().iter();
        let nested = self.library.iter().flat_map(|s| s.layers.iter());
        for layer in stage.chain(nested) {
            for object in layer.all_objects() {
                walk(object, &mut counts);
            }
        }
        counts
    }

    /// **Delete a picture and every use of it**, as Animate deletes a bitmap
    /// from the Library together with its instances.
    ///
    /// The picture's paint is taken off every shape that uses it — on the
    /// main timeline and inside every symbol, on every keyframe, through
    /// groups, warps and rig parts. A shape left with neither fill nor stroke
    /// (a placed picture is exactly that: a rectangle filled with it) goes
    /// too; one that also had a stroke keeps the stroke. Rig parts are kept,
    /// paint removed, so the rig's bones still have their parts. Returns how
    /// many uses were taken off.
    pub fn remove_image_everywhere(&mut self, image: ImageId) -> usize {
        use crate::object::Paint;
        use std::sync::Arc;

        fn is(paint: &Paint, image: ImageId) -> bool {
            paint.image().is_some_and(|i| i.asset.id == image)
        }
        fn shape_uses(data: &ShapeData, image: ImageId) -> bool {
            data.fill.as_ref().is_some_and(|f| is(&f.paint, image))
                || data.stroke.as_ref().is_some_and(|s| is(&s.paint, image))
        }
        fn uses(object: &Object, image: ImageId) -> bool {
            match &object.kind {
                ObjectKind::Shape(data) => shape_uses(data, image),
                ObjectKind::Warp(warp) => shape_uses(&warp.shape, image),
                ObjectKind::Group(children) => children.iter().any(|c| uses(c, image)),
                ObjectKind::Armature(rig) => rig.parts.iter().any(|p| uses(&p.artwork, image)),
                ObjectKind::Instance(_) => false,
            }
        }
        /// Take the paint off; `true` when nothing is left to draw.
        fn strip_shape(data: &mut ShapeData, image: ImageId, removed: &mut usize) -> bool {
            if data.fill.as_ref().is_some_and(|f| is(&f.paint, image)) {
                data.fill = None;
                *removed += 1;
            }
            if data.stroke.as_ref().is_some_and(|s| is(&s.paint, image)) {
                data.stroke = None;
                *removed += 1;
            }
            data.fill.is_none() && data.stroke.is_none()
        }
        /// The object without the picture, or `None` when it should go.
        fn strip(
            object: &Arc<Object>,
            image: ImageId,
            removed: &mut usize,
            drop_empty: bool,
        ) -> Option<Arc<Object>> {
            if !uses(object, image) {
                return Some(Arc::clone(object));
            }
            let mut copy = (**object).clone();
            let empty = match &mut copy.kind {
                ObjectKind::Shape(data) => strip_shape(data, image, removed),
                ObjectKind::Warp(warp) => strip_shape(&mut warp.shape, image, removed),
                ObjectKind::Group(children) => {
                    *children = children
                        .iter()
                        .filter_map(|c| strip(c, image, removed, true))
                        .collect();
                    children.is_empty()
                }
                ObjectKind::Armature(rig) => {
                    for part in &mut rig.parts {
                        if let Some(artwork) = strip(&part.artwork, image, removed, false) {
                            part.artwork = artwork;
                        }
                    }
                    false
                }
                ObjectKind::Instance(_) => false,
            };
            (!(empty && drop_empty)).then(|| Arc::new(copy))
        }
        fn strip_stack(stack: &mut LayerStack, image: ImageId, removed: &mut usize) {
            let affected: Vec<LayerId> = stack
                .iter()
                .filter(|l| l.all_objects().any(|o| uses(o, image)))
                .map(|l| l.id)
                .collect();
            for id in affected {
                stack.update(id, |layer| {
                    for keyframe in layer.frames.keyframes_mut() {
                        if keyframe.objects.iter().any(|o| uses(o, image)) {
                            keyframe.objects = Arc::new(
                                keyframe
                                    .objects
                                    .iter()
                                    .filter_map(|o| strip(o, image, removed, true))
                                    .collect(),
                            );
                        }
                    }
                });
            }
        }

        let mut removed = 0;
        strip_stack(&mut self.layers, image, &mut removed);
        let symbols: Vec<SymbolId> = self
            .library
            .iter()
            .filter(|s| s.layers.iter().any(|l| l.all_objects().any(|o| uses(o, image))))
            .map(|s| s.id)
            .collect();
        for id in symbols {
            self.library.update(id, |symbol| strip_stack(&mut symbol.layers, image, &mut removed));
        }
        self.images_mut().remove(image);
        self.bump();
        removed
    }

    /// Sounds placed anywhere, including inside symbols, for the Library
    /// panel's use count.
    pub fn sound_usage(&self) -> std::collections::BTreeMap<SoundId, usize> {
        let mut counts = std::collections::BTreeMap::new();
        let stage = self.stage_layers().iter();
        let nested = self.library.iter().flat_map(|s| s.layers.iter());
        for layer in stage.chain(nested) {
            for keyframe in layer.frames.keyframes() {
                if let Some(sound) = keyframe.sound {
                    *counts.entry(sound.sound).or_insert(0) += 1;
                }
            }
        }
        counts
    }

    /// **What the Library holds that the film never shows**: every symbol,
    /// picture and sound the main timeline does not reach — through instances,
    /// groups, rigs and warps, into the symbols it places and theirs, and into
    /// the other members of a reached symbol's set (which it switches to).
    /// A symbol used only inside an unused one is unused too.
    pub fn unused_library(&self) -> UnusedLibrary {
        use std::collections::BTreeSet;

        fn walk(object: &Object, symbols: &mut Vec<SymbolId>, images: &mut BTreeSet<ImageId>) {
            let mut shape = |data: &ShapeData| {
                let fill = data.fill.as_ref().map(|f| &f.paint);
                let stroke = data.stroke.as_ref().map(|s| &s.paint);
                for paint in fill.into_iter().chain(stroke) {
                    if let Some(image) = paint.image() {
                        images.insert(image.asset.id);
                    }
                }
            };
            match &object.kind {
                ObjectKind::Instance(i) => symbols.push(i.symbol),
                ObjectKind::Shape(data) => shape(data),
                ObjectKind::Warp(warp) => shape(&warp.shape),
                ObjectKind::Group(children) => {
                    for c in children {
                        walk(c, symbols, images);
                    }
                }
                ObjectKind::Armature(rig) => {
                    for part in &rig.parts {
                        walk(&part.artwork, symbols, images);
                    }
                }
            }
        }

        let mut reached: BTreeSet<SymbolId> = BTreeSet::new();
        let mut images: BTreeSet<ImageId> = BTreeSet::new();
        let mut sounds: BTreeSet<SoundId> = BTreeSet::new();
        let mut stacks: Vec<&LayerStack> = vec![self.stage_layers()];
        let mut found: Vec<SymbolId> = Vec::new();
        while let Some(stack) = stacks.pop() {
            for layer in stack.iter() {
                for keyframe in layer.frames.keyframes() {
                    if let Some(sound) = keyframe.sound {
                        sounds.insert(sound.sound);
                    }
                }
                for object in layer.all_objects() {
                    walk(object, &mut found, &mut images);
                }
            }
            while let Some(id) = found.pop() {
                if reached.insert(id)
                    && let Some(symbol) = self.library.get(id)
                {
                    stacks.push(&symbol.layers);
                    found.extend(symbol.set.iter().copied());
                }
            }
        }
        UnusedLibrary {
            symbols: self.library.iter().map(|s| s.id).filter(|id| !reached.contains(id)).collect(),
            images: self.images().iter().map(|i| i.id).filter(|id| !images.contains(id)).collect(),
            sounds: self.sounds().iter().map(|s| s.id).filter(|id| !sounds.contains(id)).collect(),
        }
    }

    /// Delete everything [`Self::unused_library`] finds, leaving symbol
    /// editing first. What was deleted.
    pub fn remove_unused_library(&mut self) -> UnusedLibrary {
        let unused = self.unused_library();
        if unused.is_empty() {
            return unused;
        }
        self.edit_document();
        for id in &unused.symbols {
            self.library.remove(*id);
        }
        for id in &unused.images {
            self.images_mut().remove(*id);
        }
        for id in &unused.sounds {
            self.sounds_mut().remove(*id);
        }
        self.bump();
        unused
    }

    /// Add a symbol, giving it a unique name and a fresh id.
    pub fn add_symbol(
        &mut self,
        name: impl Into<String>,
        kind: SymbolKind,
        folder: Option<&str>,
    ) -> SymbolId {
        let id = SymbolId(self.ids.take());
        let name = self.library.unique_name(&name.into());
        let mut symbol = Symbol::new(id, name, kind);
        symbol.folder = folder.map(|f| f.trim_matches('/').to_string());
        // A symbol always needs one layer, or there is nowhere to draw.
        symbol
            .layers
            .push_front(Layer::normal(LayerId(self.ids.take()), "Layer_1"));
        self.library.insert(symbol);
        self.bump();
        id
    }

    /// Place an instance of `symbol` on a layer at `frame`.
    pub fn add_instance_at(
        &mut self,
        layer: LayerId,
        frame: u32,
        symbol: SymbolId,
        transform: Affine,
    ) -> Option<ObjectId> {
        // An instance of a symbol that is not in the library would draw
        // nothing and save as a dangling reference.
        self.library.get(symbol)?;
        let id = ObjectId(self.ids.take());
        let object = Object::instance_of(id, symbol).with_transform(transform);
        self.add_object_at(layer, frame, object)
    }

    /// Bounds of a placed instance, resolved through the library.
    ///
    /// [`Object::bounds`] cannot do this because an object has no way to reach
    /// the library, so it returns a placeholder; anything that needs real
    /// extents for an instance comes here.
    pub fn instance_bounds(&self, object: &Object) -> Option<Rect> {
        let instance = object.instance()?;
        // Through the memoised table, not a recursion measured afresh per call.
        //
        // Measuring an instance used to walk its whole subtree from scratch,
        // and because a symbol referenced more than once was re-measured once
        // per reference, the cost was **exponential in the nesting depth**.
        // Opening a deeply nested character — or drawing its Library thumbnail,
        // which measures the symbol to frame it — then walked millions of
        // instances and the window froze. The table is linear in the library
        // and cached for a revision, so this is a lookup. See
        // [`Self::symbol_bounds_table`].
        let table = self.cached_bounds_table();
        let local = table
            .get(&instance.symbol)
            .copied()
            .filter(|r| *r != Rect::ZERO)?;
        Some(object::transform_rect(object.transform, local))
    }

    /// What a symbol's artwork actually covers, resolved through the library.
    ///
    /// # Why this cannot be `Symbol::bounds`
    ///
    /// [`Symbol::bounds`] measures its layers with [`Object::bounds`], and an
    /// object has no way to reach the library — so a nested instance measures
    /// as its placeholder, a two-unit box about the origin.
    ///
    /// **That is every Animate character.** A rig is a symbol whose layers hold
    /// one part-symbol each: a head, a hand, a body. Measured without the
    /// library, the whole character came out two units across, which made it
    /// clickable only at a dot on its own origin — so it could not be selected,
    /// could not be double-clicked into, drew its transform handles in a
    /// pinpoint, and put its transformation point in the wrong place. The
    /// symptom is "I cannot get inside my character", and the cause is here.
    pub fn symbol_bounds(&self, symbol: SymbolId) -> Option<Rect> {
        // Through the memoised, cycle-safe table rather than a recursion run
        // afresh per call. The recursion re-measured a symbol once per place it
        // was used, so a deeply nested import was exponential to measure and the
        // window froze on opening it or drawing its thumbnail — see
        // [`Self::instance_bounds`]. The table measures each symbol across every
        // keyframe and through its own layer parenting (below), so a rig's real
        // extent — not its parts at rest — still comes back.
        let table = self.cached_bounds_table();
        table.get(&symbol).copied().filter(|r| *r != Rect::ZERO)
    }

    /// Bounds of an object, resolving instances through the library.
    /// The transformation point of an object, in the space it is placed in.
    ///
    /// The stored point when there is one; otherwise the centre of what the
    /// object actually covers — which for an instance means asking the
    /// library, and is why this lives on the scene rather than on the object.
    pub fn pivot_of(&self, object: &Object) -> Point {
        match object.pivot {
            Some(local) => object.transform * local,
            None => self.resolved_bounds(object).center(),
        }
    }

    /// The same point in the object's **own** coordinates, which is how it is
    /// stored: put on the artwork, so it travels with it.
    pub fn pivot_local_of(&self, object: &Object) -> Point {
        match object.pivot {
            Some(local) => local,
            None => match invert(object.transform) {
                Some(back) => back * self.resolved_bounds(object).center(),
                // A collapsed transform has no inverse and no visible artwork
                // to turn about; the object's own origin is as good as
                // anything and cannot produce a NaN.
                None => Point::ORIGIN,
            },
        }
    }

    /// Put the transformation point at a document-space position.
    ///
    /// Stored in the object's own space, so it stays on the artwork.
    pub fn set_pivot_at(&mut self, frame: u32, id: ObjectId, at: Point) -> bool {
        // Measured on the copy `frame` shows: another keyframe's copy of the
        // same part can stand somewhere else.
        let Some((_, object)) = self.find_object_at(frame, id).or_else(|| self.find_object(id)) else {
            return false;
        };
        let local = match invert(object.transform) {
            Some(back) => back * at,
            None => return false,
        };
        self.update_object_at(frame, id, |o| o.pivot = Some(local))
    }

    pub fn resolved_bounds(&self, object: &Object) -> Rect {
        // Through the memoised table, never a per-object recursion into the
        // library: an instance nested N deep, measured afresh, costs time
        // exponential in N, because each level re-measures every level under it
        // and a symbol used more than once is measured once per use. Selecting
        // an imported character (rigs inside rigs) then re-measured the whole
        // tree every frame the selection chrome was drawn, and the stage froze.
        // The table is linear in the library, and cached across calls at one
        // revision, so a steady document resolves any object with a walk of the
        // object plus a lookup per instance.
        let table = self.cached_bounds_table();
        self.resolved_bounds_with(object, &table)
    }

    /// The resolved-bounds table for the current symbols, built once and
    /// reused until a symbol changes. See [`Self::bounds_cache`].
    pub fn cached_bounds_table(&self) -> Arc<BoundsTable> {
        let symbols = self.library.symbol_map();
        // A read lock for the common case: the table is present and current.
        if let Ok(guard) = self.bounds_cache.read()
            && let Some((built_from, table)) = guard.as_ref()
            && Arc::ptr_eq(built_from, symbols)
        {
            return Arc::clone(table);
        }
        // Stale or missing: build it with the read lock released, then store
        // under a write lock.
        //
        // **Only what changed is measured again.** Editing inside a symbol (a
        // part of a character opened in place) gives the library a new symbol
        // map on every pointer move, and measuring every shape of every symbol
        // again — 668 of them in a real film — made each step of a Free
        // Transform scale or skew there take milliseconds (user 2026-11-25:
        // "scale and rotation, skew, squash shall all work smooth"). The
        // previous table is kept for every symbol that is the same `Arc` as
        // before and contains nothing that changed.
        let previous = self.bounds_cache.read().ok().and_then(|guard| guard.clone());
        let table = Arc::new(match previous {
            Some((old_symbols, old_table)) => self.symbol_bounds_table_from(&old_symbols, &old_table),
            None => self.symbol_bounds_table(),
        });
        if let Ok(mut guard) = self.bounds_cache.write() {
            *guard = Some((Arc::clone(symbols), Arc::clone(&table)));
        }
        table
    }

    /// Every symbol's resolved extent, computed in **one memoised pass** — linear
    /// in the library, not exponential in its nesting.
    ///
    /// Measuring an instance's real extent means reaching through the library,
    /// and doing that per object per frame re-measures the same rigs over and
    /// over. Build this table once per document revision and resolve objects
    /// against it with [`Self::resolved_bounds_with`], and the per-object cost
    /// becomes a lookup. It is the single source of truth for every "how big is
    /// this symbol, resolved" question — hit testing, the selection chrome,
    /// [`Self::symbol_bounds`] and [`Self::instance_bounds`] all read it.
    pub fn symbol_bounds_table(&self) -> std::collections::HashMap<SymbolId, Rect> {
        let mut table = std::collections::HashMap::new();
        let mut visiting = std::collections::HashSet::new();
        for symbol in self.library.iter() {
            self.symbol_bounds_memo(symbol.id, &mut table, &mut visiting);
        }
        table
    }

    /// [`Self::symbol_bounds_table`], reusing `old_table` (measured from
    /// `old_symbols`) for every symbol that has not changed and holds nothing
    /// that has — directly or through symbols nested in it.
    fn symbol_bounds_table_from(
        &self,
        old_symbols: &std::collections::BTreeMap<SymbolId, Arc<Symbol>>,
        old_table: &BoundsTable,
    ) -> BoundsTable {
        let symbols = self.library.symbol_map();
        // What changed: replaced, added or removed.
        let mut dirty: std::collections::HashSet<SymbolId> = symbols
            .iter()
            .filter(|(id, symbol)| old_symbols.get(id).is_none_or(|old| !Arc::ptr_eq(old, symbol)))
            .map(|(id, _)| *id)
            .chain(old_symbols.keys().filter(|id| !symbols.contains_key(id)).copied())
            .collect();
        if dirty.is_empty() {
            return old_table.clone();
        }
        // Who contains whom, to carry a change out to every symbol it is in. A
        // symbol holding an armature is measured through its posed parts and
        // is simply measured again.
        let mut users: std::collections::HashMap<SymbolId, Vec<SymbolId>> = std::collections::HashMap::new();
        let mut always = Vec::new();
        fn children(object: &Object, out: &mut Vec<SymbolId>, armature: &mut bool) {
            match &object.kind {
                ObjectKind::Instance(instance) => out.push(instance.symbol),
                ObjectKind::Group(children_of) => children_of.iter().for_each(|c| children(c, out, armature)),
                ObjectKind::Armature(_) => *armature = true,
                ObjectKind::Shape(_) | ObjectKind::Warp(_) => {}
            }
        }
        for (id, symbol) in symbols.iter() {
            let mut inner = Vec::new();
            let mut armature = false;
            for layer in symbol.layers.iter() {
                for key in layer.frames.keyframes() {
                    key.objects.iter().for_each(|o| children(o, &mut inner, &mut armature));
                }
            }
            if armature {
                always.push(*id);
            }
            inner.sort_unstable();
            inner.dedup();
            for child in inner {
                users.entry(child).or_default().push(*id);
            }
        }
        let mut queue: Vec<SymbolId> = dirty.iter().copied().collect();
        while let Some(id) = queue.pop() {
            for user in users.get(&id).into_iter().flatten() {
                if dirty.insert(*user) {
                    queue.push(*user);
                }
            }
        }
        dirty.extend(always);
        let mut table: BoundsTable = old_table
            .iter()
            .filter(|(id, _)| !dirty.contains(id) && symbols.contains_key(id))
            .map(|(id, rect)| (*id, *rect))
            .collect();
        let mut visiting = std::collections::HashSet::new();
        for symbol in self.library.iter() {
            self.symbol_bounds_memo(symbol.id, &mut table, &mut visiting);
        }
        table
    }

    /// One symbol's resolved extent, memoised into `table`. Cycle-safe: a
    /// back-edge to a symbol still being measured contributes nothing, exactly
    /// as the depth limit does for the recursive measure.
    fn symbol_bounds_memo(
        &self,
        id: SymbolId,
        table: &mut std::collections::HashMap<SymbolId, Rect>,
        visiting: &mut std::collections::HashSet<SymbolId>,
    ) -> Rect {
        if let Some(&bounds) = table.get(&id) {
            return bounds;
        }
        let Some(symbol) = self.library.get(id) else {
            return Rect::ZERO;
        };
        if !visiting.insert(id) {
            return Rect::ZERO;
        }
        // Across every keyframe, and **through the symbol's own layer
        // parenting** — a character symbol is rigged inside itself, so a part
        // carried by a parent layer is drawn far from where its geometry sits.
        // Measuring the part at rest gives a box smaller than the character on
        // screen, and the cheap rejection in hit testing then throws away
        // clicks that land on a limb the rig has carried outside it. Where the
        // parent has taken a part depends on the frame, hence per keyframe.
        let mut bounds: Option<Rect> = None;
        for layer in symbol.layers.iter() {
            for key in layer.frames.keyframes() {
                let follows = symbol.layers.inherited_transform(layer.id, key.start);
                for object in key.objects.iter() {
                    let child = self.object_bounds_memo(object, table, visiting);
                    if child != Rect::ZERO {
                        let b = object::transform_rect(follows, child);
                        bounds = Some(bounds.map_or(b, |acc| acc.union(b)));
                    }
                }
            }
        }
        visiting.remove(&id);
        let resolved = bounds.unwrap_or(Rect::ZERO);
        table.insert(id, resolved);
        resolved
    }

    /// An object's resolved bounds in its parent's space, reading nested symbols
    /// from the memo rather than the library.
    fn object_bounds_memo(
        &self,
        object: &Object,
        table: &mut std::collections::HashMap<SymbolId, Rect>,
        visiting: &mut std::collections::HashSet<SymbolId>,
    ) -> Rect {
        match &object.kind {
            ObjectKind::Instance(instance) => {
                let child = self.symbol_bounds_memo(instance.symbol, table, visiting);
                if child == Rect::ZERO {
                    object.bounds()
                } else {
                    object::transform_rect(object.transform, child)
                }
            }
            ObjectKind::Group(children) => children
                .iter()
                .map(|c| {
                    object::transform_rect(
                        object.transform,
                        self.object_bounds_memo(c, table, visiting),
                    )
                })
                .reduce(|a, b| a.union(b))
                .unwrap_or_else(|| object.bounds()),
            // **An armature's parts are often instances** (a character's
            // clothing drawn once and reused), whose own `bounds()` is a
            // placeholder: measured that way, a rig built from a real
            // character came out a fraction of its drawn size, so a caller
            // that framed it by these bounds zoomed in on one shoulder and
            // left the rest off-stage (F7.6, `docs/LOCAL_AI_PLAN.md`). Each
            // posed part is resolved through the table like any instance.
            ObjectKind::Armature(rig) => armature_resolved_bounds(object, rig, |part| {
                self.object_bounds_memo(part, table, visiting)
            }),
            ObjectKind::Shape(_) | ObjectKind::Warp(_) => object.bounds(),
        }
    }

    /// An object's resolved bounds, reading nested symbols from a table built by
    /// [`Self::symbol_bounds_table`] instead of re-walking the library.
    pub fn resolved_bounds_with(
        &self,
        object: &Object,
        table: &std::collections::HashMap<SymbolId, Rect>,
    ) -> Rect {
        match &object.kind {
            ObjectKind::Instance(instance) => match table.get(&instance.symbol) {
                Some(&local) if local != Rect::ZERO => {
                    object::transform_rect(object.transform, local)
                }
                _ => object.bounds(),
            },
            ObjectKind::Group(children) => children
                .iter()
                .map(|c| {
                    object::transform_rect(object.transform, self.resolved_bounds_with(c, table))
                })
                .reduce(|a, b| a.union(b))
                .unwrap_or_else(|| object.bounds()),
            ObjectKind::Armature(rig) => {
                armature_resolved_bounds(object, rig, |part| self.resolved_bounds_with(part, table))
            }
            ObjectKind::Shape(_) | ObjectKind::Warp(_) => object.bounds(),
        }
    }

    /// The object's transformation point, resolving an instance's centre from a
    /// bounds table rather than by re-walking the library. See [`Self::pivot_of`].
    pub fn pivot_of_with(
        &self,
        object: &Object,
        table: &std::collections::HashMap<SymbolId, Rect>,
    ) -> Point {
        match object.pivot {
            Some(local) => object.transform * local,
            None => self.resolved_bounds_with(object, table).center(),
        }
    }

    /// How many times each symbol is used, for the Library panel.
    ///
    /// Counts instances on the stage *and* inside other symbols, because a
    /// symbol used only inside another is still in use — deleting it would
    /// break that one.
    pub fn symbol_usage(&self) -> std::collections::BTreeMap<SymbolId, usize> {
        let mut counts = std::collections::BTreeMap::new();

        fn walk(object: &Object, counts: &mut std::collections::BTreeMap<SymbolId, usize>) {
            match &object.kind {
                ObjectKind::Instance(i) => *counts.entry(i.symbol).or_insert(0) += 1,
                ObjectKind::Group(children) => {
                    for c in children {
                        walk(c, counts);
                    }
                }
                // A symbol rigged to an armature is still in use, and deleting
                // it would leave the rig drawing nothing.
                ObjectKind::Armature(rig) => {
                    for part in &rig.parts {
                        walk(&part.artwork, counts);
                    }
                }
                ObjectKind::Shape(_) | ObjectKind::Warp(_) => {}
            }
        }

        // The document's own timeline, not the one being authored: a use count
        // has to cover the whole file however you are navigating it.
        let stage = self.stage_layers().iter();
        let nested = self.library.iter().flat_map(|s| s.layers.iter());
        for layer in stage.chain(nested) {
            for object in layer.all_objects() {
                walk(object, &mut counts);
            }
        }
        counts
    }

    /// **Clear All Keyframes** in a symbol: every layer keeps one keyframe at
    /// frame 0 holding what it showed at `keep`, and every other keyframe
    /// becomes a normal frame. Layer lengths are unchanged, tweens and ease
    /// curves on the remaining keyframe are dropped, frame 0's label and sound
    /// are kept, and `audio_guide` layers are left alone.
    ///
    /// With `nested`, every symbol reachable through instances in the kept
    /// pose gets the same treatment from its first frame, each once.
    pub fn clear_symbol_keyframes(&mut self, id: SymbolId, keep: KeepPose, nested: bool) -> ClearReport {
        self.clear_symbol_keyframes_skipping(id, keep, nested, &std::collections::BTreeSet::new())
    }

    /// [`Self::clear_symbol_keyframes`], leaving the symbols in `skip` (and
    /// whatever is only reachable through them) exactly as they are.
    pub fn clear_symbol_keyframes_skipping(
        &mut self,
        id: SymbolId,
        keep: KeepPose,
        nested: bool,
        skip: &std::collections::BTreeSet<SymbolId>,
    ) -> ClearReport {
        let mut report = ClearReport::default();
        let mut seen = std::collections::BTreeSet::new();
        let mut queue = vec![(id, keep)];
        while let Some((sid, pose)) = queue.pop() {
            if skip.contains(&sid) || !seen.insert(sid) {
                continue;
            }
            let Some(symbol) = self.library.get(sid) else {
                continue;
            };
            if sid != id {
                report.symbols += 1;
            }
            let mut changes: Vec<(LayerId, LayerTimeline)> = Vec::new();
            let mut reached: Vec<SymbolId> = Vec::new();
            for layer in symbol.layers.iter() {
                if layer.audio_guide {
                    continue;
                }
                let length = layer.frames.length();
                let frame = match pose {
                    KeepPose::First => 0,
                    KeepPose::Frame(f) => f.min(length.saturating_sub(1)),
                };
                let keyframes = layer.frames.keyframes();
                let first = &keyframes[0];
                let objects = layer
                    .frames
                    .keyframe_at(frame)
                    .map(|k| k.objects.clone())
                    .unwrap_or_else(|| first.objects.clone());
                if nested {
                    for object in objects.iter() {
                        collect_symbols(object, &mut reached);
                    }
                }
                let unchanged = keyframes.len() == 1
                    && first.tween == crate::tween::Tween::default()
                    && first.ease_curve.is_none();
                if unchanged {
                    continue;
                }
                let mut kept = Keyframe::new(0);
                kept.objects = objects;
                kept.label = first.label.clone();
                kept.sound = first.sound.clone();
                report.keyframes_cleared += keyframes.len() - 1;
                report.layers += 1;
                changes.push((layer.id, LayerTimeline::from_parts(vec![kept], length)));
            }
            if !changes.is_empty() {
                if let Some(stack) = self.library_mut().layers_mut(sid) {
                    for (layer, timeline) in changes {
                        stack.update(layer, |l| l.frames = timeline);
                    }
                }
            }
            for next in reached {
                if !seen.contains(&next) {
                    queue.push((next, KeepPose::First));
                }
            }
        }
        report
    }

    /// **Frame pickers**: symbols whose own timeline is a set of drawings that
    /// instances choose between (a mouth chart, an eyelid, a hand set) rather
    /// than an animation. Start Fresh leaves them alone. A symbol is one when
    /// any instance in the document shows it as a single frame or from a frame
    /// other than the first, or when it is a multi-frame symbol named for a
    /// mouth, lid, hand or viseme.
    pub fn picker_symbols(&self) -> std::collections::BTreeSet<SymbolId> {
        fn visit(object: &Object, out: &mut std::collections::BTreeSet<SymbolId>) {
            match &object.kind {
                ObjectKind::Instance(i) => {
                    if i.loop_mode == LoopMode::SingleFrame || i.first_frame != 0 {
                        out.insert(i.symbol);
                    }
                }
                ObjectKind::Group(children) => {
                    for child in children {
                        visit(child, out);
                    }
                }
                ObjectKind::Armature(rig) => {
                    for part in &rig.parts {
                        visit(&part.artwork, out);
                    }
                }
                ObjectKind::Shape(_) | ObjectKind::Warp(_) => {}
            }
        }
        let mut out = std::collections::BTreeSet::new();
        let stage = self.layers.iter();
        let nested = self.library.iter().flat_map(|s| s.layers.iter());
        for layer in stage.chain(nested) {
            for object in layer.all_objects() {
                visit(object, &mut out);
            }
        }
        for symbol in self.library.iter() {
            let name = symbol.name.to_lowercase();
            if symbol.length() >= 2 && ["mouth", "lid", "hand", "viseme"].iter().any(|w| name.contains(w)) {
                out.insert(symbol.id);
            }
        }
        out
    }

    /// **Start Fresh** for a saved character: every symbol reachable from the
    /// stage in the kept pose is cleared ([`Self::clear_symbol_keyframes_skipping`],
    /// nested, leaving [`Self::picker_symbols`]), every stage layer is cut to one
    /// keyframe at frame 0 holding the kept pose and one frame long, and audio
    /// guide layers are removed.
    pub fn start_fresh(&mut self, keep: KeepPose) -> FreshReport {
        let mut report = FreshReport::default();
        let skip = self.picker_symbols();
        report.skipped = skip.len();

        // Stage layers first, remembering which symbols the kept pose shows.
        let mut roots: Vec<SymbolId> = Vec::new();
        let mut guides: Vec<LayerId> = Vec::new();
        let mut changes: Vec<(LayerId, LayerTimeline)> = Vec::new();
        for layer in self.layers.iter() {
            if layer.audio_guide {
                guides.push(layer.id);
                continue;
            }
            let length = layer.frames.length();
            let frame = match keep {
                KeepPose::First => 0,
                KeepPose::Frame(f) => f.min(length.saturating_sub(1)),
            };
            let keyframes = layer.frames.keyframes();
            let first = &keyframes[0];
            let objects = layer
                .frames
                .keyframe_at(frame)
                .map(|k| k.objects.clone())
                .unwrap_or_else(|| first.objects.clone());
            for object in objects.iter() {
                collect_symbols(object, &mut roots);
            }
            let unchanged = keyframes.len() == 1
                && length == 1
                && first.tween == crate::tween::Tween::default()
                && first.ease_curve.is_none();
            if unchanged {
                continue;
            }
            let mut kept = Keyframe::new(0);
            kept.objects = objects;
            kept.label = first.label.clone();
            kept.sound = first.sound.clone();
            report.stage_keyframes_cleared += keyframes.len().saturating_sub(1);
            report.stage_layers += 1;
            changes.push((layer.id, LayerTimeline::from_parts(vec![kept], 1)));
        }
        if !changes.is_empty() || !guides.is_empty() {
            let stack = self.edit_stage_layers();
            for (layer, timeline) in changes {
                stack.update(layer, |l| l.frames = timeline);
            }
            for guide in guides {
                if stack.remove(guide).is_some() {
                    report.guides_removed += 1;
                }
            }
        }

        let mut seen = std::collections::BTreeSet::new();
        for root in roots {
            if !seen.insert(root) {
                continue;
            }
            let cleared = self.clear_symbol_keyframes_skipping(root, KeepPose::First, true, &skip);
            report.keyframes_cleared += cleared.keyframes_cleared;
            report.layers += cleared.layers;
            report.symbols += cleared.symbols + 1;
        }
        self.bump();
        report
    }

    /// Mutable access that bumps the revision.
    ///
    /// All edits go through here so no path can change the document without
    /// invalidating derived data.
    pub fn edit_layers(&mut self) -> &mut LayerStack {
        self.revision += 1;
        self.active_layers_mut()
    }

    /// The document's own timeline, mutably, whatever is open for editing.
    ///
    /// Loading a file comes here: it is rebuilding the document, not editing
    /// whatever the previous document happened to have open.
    pub fn edit_stage_layers(&mut self) -> &mut LayerStack {
        self.revision += 1;
        &mut self.layers
    }

    /// **Change the timeline being authored** as a whole — file layers into a
    /// folder, take one out — with the revision bumped, so everything derived
    /// from the document sees the change. For edits [`Self::update_layer`]
    /// cannot express, being one layer at a time.
    pub fn edit_open_layers<R>(&mut self, f: impl FnOnce(&mut LayerStack) -> R) -> R {
        self.bump();
        f(self.active_layers_mut())
    }

    /// Mutable access to the timeline being authored, without bumping.
    ///
    /// Private because callers that skip the bump would leave derived data
    /// stale; every public path either bumps first or calls [`Scene::bump`].
    fn active_layers_mut(&mut self) -> &mut LayerStack {
        if let Some(id) = self.editing.last().copied()
            && self.library.get(id).is_some()
        {
            return self
                .library
                .layers_mut(id)
                .expect("the symbol was just confirmed to exist");
        }
        &mut self.layers
    }

    fn bump(&mut self) {
        self.revision += 1;
    }

    /// Add a layer at the top, as Animate does.
    pub fn add_layer(&mut self, name: impl Into<String>, kind: LayerKind) -> LayerId {
        let id = LayerId(self.ids.take());
        let mut layer = Layer::new(id, name, kind);
        // By position rather than by id: see `layer::default_color`.
        layer.color = crate::layer::default_color(self.layers().len());
        self.active_layers_mut().push_front(layer);
        self.bump();
        id
    }

    /// Add a layer to the **document's own** timeline, whatever is open for
    /// editing.
    ///
    /// [`Self::add_layer`] adds to whichever timeline is being edited, which is
    /// right for artwork: a layer made while a character symbol is open belongs
    /// inside that character. Sound is the exception. What plays and what is
    /// exported is [`Self::stage_cues`], which reads the document's timeline and
    /// nothing else, so a sound layer made inside a symbol would be neither
    /// heard nor written.
    pub fn add_stage_layer(&mut self, name: impl Into<String>, kind: LayerKind) -> LayerId {
        let id = LayerId(self.ids.take());
        let mut layer = Layer::new(id, name, kind);
        layer.color = crate::layer::default_color(self.stage_layers().len());
        self.layers.push_front(layer);
        self.bump();
        id
    }

    /// **Move a stage layer to another row**, as dragging it in the timeline
    /// would.
    ///
    /// [`Self::add_stage_layer`] always adds at the *front*, which is right for
    /// something the animator just made and wrong for something being placed
    /// into an arrangement that already exists — a treeline belongs behind the
    /// cast, and adding it in front and leaving it there paints a forest over
    /// the actors. The layer stack has always been able to do this; nothing
    /// had needed it.
    pub fn reorder_stage_layer(&mut self, id: LayerId, to_index: usize) -> bool {
        let moved = self.layers.reorder(id, to_index);
        if moved {
            self.bump();
        }
        moved
    }

    /// Move a layer to a new row on the active timeline (stage or open symbol).
    pub fn reorder_layer(&mut self, id: LayerId, to_index: usize) -> bool {
        let moved = self.active_layers_mut().reorder(id, to_index);
        if moved {
            self.bump();
        }
        moved
    }

    /// Move a layer — and everything filed under it — to a new row and
    /// parent folder on the active timeline, as the timeline's drag does.
    /// See [`crate::layer::LayerStack::move_to`].
    pub fn move_layer_to(&mut self, id: LayerId, to_index: usize, parent: Option<LayerId>) -> bool {
        let moved = self.active_layers_mut().move_to(id, to_index, parent);
        if moved {
            self.bump();
        }
        moved
    }

    /// **[`Self::move_layer_to`] for several layers at once**: they land
    /// together, in the order they have now. One filed under another of them
    /// goes with it; a folder the drop is inside is left where it is.
    pub fn move_layers_to(&mut self, ids: &[LayerId], to_index: usize, parent: Option<LayerId>) -> bool {
        let layers = self.layers();
        let moving: Vec<LayerId> = layers
            .iter()
            .map(|l| l.id)
            .filter(|id| ids.contains(id))
            .filter(|id| !ids.iter().any(|other| other != id && layers.is_inside(*id, *other)))
            .filter(|id| parent.is_none_or(|p| p != *id && !layers.is_inside(p, *id)))
            .collect();
        let mut at = to_index;
        let mut moved = false;
        for id in moving {
            if self.move_layer_to(id, at, parent) {
                moved = true;
                let layers = self.layers();
                let block = layers.iter().filter(|l| l.id == id || layers.is_inside(l.id, id)).count();
                at = self.layer_index(id).unwrap_or(at) + block;
            }
        }
        moved
    }

    /// Where a layer sits in paint order on the active timeline, front first.
    pub fn layer_index(&self, id: LayerId) -> Option<usize> {
        self.layers().iter().position(|l| l.id == id)
    }

    /// Where a stage layer sits in paint order, front first.
    pub fn stage_layer_index(&self, id: LayerId) -> Option<usize> {
        self.stage_layers().iter().position(|l| l.id == id)
    }

    /// Edit a layer on the document's own timeline, whatever is open for
    /// editing. The companion to [`Self::add_stage_layer`], and there for the
    /// same reason.
    pub fn update_stage_layer(&mut self, id: LayerId, f: impl FnOnce(&mut Layer)) -> bool {
        let changed = self.layers.update(id, f);
        if changed {
            self.bump();
        }
        changed
    }

    /// Remove a layer from the document's own timeline, whatever is open for
    /// editing. The companion to [`Self::add_stage_layer`]; anything that
    /// followed it is released, as [`Self::remove_layer`] does.
    pub fn remove_stage_layer(&mut self, id: LayerId) -> Option<Arc<Layer>> {
        let removed = self.layers.remove(id);
        if removed.is_some() {
            let orphans = self.layers.followers_of(id);
            for orphan in orphans {
                self.layers.update(orphan, |l| l.follows = None);
            }
            self.bump();
        }
        removed
    }

    pub fn remove_layer(&mut self, id: LayerId) -> Option<Arc<Layer>> {
        let removed = self.active_layers_mut().remove(id);
        if removed.is_some() {
            // Anything that followed it is released rather than left pointing
            // at a layer that is gone: a dangling link resolves to identity, so
            // the artwork would be right, but the Parent column would show a
            // name for a layer the user cannot find.
            let orphans = self.layers().followers_of(id);
            for orphan in orphans {
                self.active_layers_mut()
                    .update(orphan, |l| l.follows = None);
            }
            self.bump();
        }
        removed
    }

    /// Edit a layer in place. Returns false if it does not exist.
    /// **Make `child` follow `parent`** — Animate's Layer Parenting — recording
    /// the pose the link was made at, and leaving the artwork where it was.
    ///
    /// The recording is the part that matters. Parenting propagates a parent's
    /// motion away from its rest pose, so without a rest to measure from, a
    /// character with a single keyframe has no motion to propagate and moving
    /// a wrist leaves its palm behind. See [`Layer::rest_pose`].
    ///
    /// Linking, changing the parent and unlinking all keep the child and what
    /// follows it where they were drawn at `frame` (and at the child's other
    /// keyframes); see [`LayerStack::set_follows`].
    ///
    /// `parent` of `None` detaches. Refuses a link that would make a cycle,
    /// because a layer that follows itself has nothing sensible to draw.
    pub fn set_follows(&mut self, child: LayerId, parent: Option<LayerId>, frame: u32) -> bool {
        let ok = self.active_layers_mut().set_follows(child, parent, frame);
        if ok {
            self.bump();
        }
        ok
    }

    pub fn update_layer(&mut self, id: LayerId, f: impl FnOnce(&mut Layer)) -> bool {
        let ok = self.active_layers_mut().update(id, f);
        if ok {
            self.bump();
        }
        ok
    }

    /// **Frame ▸ Alpha** over a frame selection on one layer: the keyframe
    /// owning `first` — made a keyframe of its own first when `own` is set, so
    /// the frames before keep their alpha — and every keyframe starting
    /// after it up to `last`. A locked layer is left alone. False when
    /// nothing changed.
    pub fn set_keyframe_alpha(
        &mut self,
        layer: LayerId,
        first: u32,
        last: u32,
        alpha: f32,
        own: bool,
    ) -> bool {
        self.edit_keyframes(layer, first, last, own, |frames, at, own| {
            frames.set_alpha(at, alpha, own)
        })
    }

    /// **Frame ▸ Color Effect** — alpha, brightness, tint — over a frame
    /// selection on one layer, by the same rule as
    /// [`Self::set_keyframe_alpha`]: the keyframe owning `first` (made its own
    /// first when `own` is set, so the frames before are untouched) and every
    /// keyframe starting after it up to `last`.
    pub fn set_keyframe_color(
        &mut self,
        layer: LayerId,
        first: u32,
        last: u32,
        color: ColorTransform,
        own: bool,
    ) -> bool {
        self.edit_keyframes(layer, first, last, own, |frames, at, own| {
            frames.set_color(at, color, own)
        })
    }

    /// **A layer's opacity, from this frame on.** Changing a layer's alpha at
    /// the playhead makes `frame` a keyframe and sets it there and on every
    /// later keyframe of the layer; the frames before keep what they had. In
    /// the film as well as on the stage.
    pub fn set_layer_alpha_from(&mut self, layer: LayerId, frame: u32, alpha: f32) -> bool {
        self.edit_keyframes(layer, frame, u32::MAX, true, |frames, at, own| {
            frames.set_alpha(at, alpha, own)
        })
    }

    /// **A layer's brightness, from this frame on** — by the same rule as
    /// [`Self::set_layer_alpha_from`], keeping each keyframe's alpha.
    pub fn set_layer_brightness_from(&mut self, layer: LayerId, frame: u32, amount: f32) -> bool {
        self.edit_keyframes(layer, frame, u32::MAX, true, |frames, at, own| {
            frames.set_brightness(at, amount, own)
        })
    }

    fn edit_keyframes(
        &mut self,
        layer: LayerId,
        first: u32,
        last: u32,
        own: bool,
        mut edit: impl FnMut(&mut LayerTimeline, u32, bool) -> bool,
    ) -> bool {
        if self.layers().is_effectively_locked(layer) {
            return false;
        }
        let mut changed = false;
        let found = self.active_layers_mut().update(layer, |l| {
            changed |= edit(&mut l.frames, first, own);
            let later: Vec<u32> = l
                .frames
                .keyframes()
                .iter()
                .map(|k| k.start)
                .filter(|start| *start > first && *start <= last)
                .collect();
            for start in later {
                changed |= edit(&mut l.frames, start, false);
            }
        });
        if found && changed {
            self.bump();
        }
        changed
    }

    /// Place a shape on a layer at `frame`.
    ///
    /// The artwork lands on the keyframe governing that frame, so drawing on
    /// frame 7 of a span beginning at frame 5 edits frame 5 — Animate's
    /// behaviour.
    pub fn add_shape_at(
        &mut self,
        layer: LayerId,
        frame: u32,
        shape: ShapeData,
    ) -> Option<ObjectId> {
        let id = ObjectId(self.ids.take());
        let object = Arc::new(Object::shape(id, shape));
        let mut placed = false;
        self.active_layers_mut()
            .update(layer, |l| placed = l.push_object_at(frame, object));
        placed.then(|| {
            self.bump();
            id
        })
    }

    /// Place a shape on frame 0. Convenience for tests and importers.
    pub fn add_shape(&mut self, layer: LayerId, shape: ShapeData) -> Option<ObjectId> {
        self.add_shape_at(layer, 0, shape)
    }

    /// Place a shape **behind** everything else on the frame — for a paint-bucket
    /// fill, which belongs under the lines it was poured between.
    pub fn add_shape_behind_at(
        &mut self,
        layer: LayerId,
        frame: u32,
        shape: ShapeData,
    ) -> Option<ObjectId> {
        let id = ObjectId(self.ids.take());
        let object = Arc::new(Object::shape(id, shape));
        let mut placed = false;
        self.active_layers_mut().update(layer, |l| {
            placed = l.frames.insert_object_behind(frame, object)
        });
        placed.then(|| {
            self.bump();
            id
        })
    }

    /// Place a shape at `index` in the stacking order of the keyframe
    /// governing `frame` (0 is the back, past the end the top) — for paint
    /// laid under the lines it colours between, above the colour below them.
    pub fn add_shape_at_index(
        &mut self,
        layer: LayerId,
        frame: u32,
        index: usize,
        shape: ShapeData,
    ) -> Option<ObjectId> {
        let id = ObjectId(self.ids.take());
        let object = Arc::new(Object::shape(id, shape));
        let mut placed = false;
        self.active_layers_mut().update(layer, |l| {
            placed = l.frames.insert_object_at_index(frame, index, object)
        });
        placed.then(|| {
            self.bump();
            id
        })
    }

    /// Place an already-built object on a layer at `frame`.
    pub fn add_object_at(
        &mut self,
        layer: LayerId,
        frame: u32,
        object: Object,
    ) -> Option<ObjectId> {
        let id = object.id;
        self.ids.reserve_above(id.0);
        let mut placed = false;
        self.active_layers_mut().update(layer, |l| {
            placed = l.push_object_at(frame, Arc::new(object))
        });
        placed.then(|| {
            self.bump();
            id
        })
    }

    /// Place an already-built object on frame 0.
    pub fn add_object(&mut self, layer: LayerId, object: Object) -> Option<ObjectId> {
        self.add_object_at(layer, 0, object)
    }

    // -- the library ----------------------------------------------------------

    /// **Point every instance of one symbol at another.**
    ///
    /// # What this is for
    ///
    /// A prop, a costume, a character drawn a second way: the animation is
    /// already right and only the drawing is to change. Without this, that means
    /// finding every instance across every frame and every symbol that contains
    /// one, and replacing each by hand — and the instances are the *placements*,
    /// so each one carries a position, a scale and a colour effect that would
    /// have to be typed back in.
    ///
    /// Swapping keeps all of that. Only what the instance *points at* changes,
    /// so a character swapped for their second costume stands where they stood,
    /// at the size they were, with the same tint.
    ///
    /// Returns how many instances were repointed. Swapping a symbol for itself
    /// changes nothing and says so by returning zero.
    pub fn swap_symbol(&mut self, from: SymbolId, to: SymbolId) -> usize {
        if from == to || self.library().get(to).is_none() {
            return 0;
        }
        let mut swapped = 0;

        let repoint = |object: &mut Object, swapped: &mut usize| {
            if let ObjectKind::Instance(instance) = &mut object.kind
                && instance.symbol == from
            {
                instance.symbol = to;
                *swapped += 1;
            }
        };

        let layers: Vec<LayerId> = self.layers().iter().map(|l| l.id).collect();
        for layer in layers {
            let frames: Vec<u32> = self
                .layers()
                .get(layer)
                .map(|l| l.frames.keyframes().iter().map(|k| k.start).collect())
                .unwrap_or_default();
            for frame in frames {
                let ids: Vec<ObjectId> = self
                    .layers()
                    .get(layer)
                    .map(|l| l.frames.objects_at(frame).iter().map(|o| o.id).collect())
                    .unwrap_or_default();
                for id in ids {
                    self.update_object_at(frame, id, |object| {
                        walk_objects(object, &repoint, &mut swapped);
                    });
                }
            }
        }

        // And inside every symbol — a costume worn by a character inside another
        // symbol is exactly the case this exists for. The symbol being swapped
        // *to* is skipped: pointing it at itself would be a loop.
        let symbols: Vec<SymbolId> = self.library().iter().map(|s| s.id).collect();
        for id in symbols {
            if id == to {
                continue;
            }
            let layer_ids: Vec<LayerId> = self
                .library()
                .get(id)
                .map(|s| s.layers.iter().map(|l| l.id).collect())
                .unwrap_or_default();
            self.library_mut().update(id, |symbol| {
                for layer in layer_ids {
                    symbol.layers.update(layer, |l| {
                        for keyframe in l.frames.keyframes_mut() {
                            for object in std::sync::Arc::make_mut(&mut keyframe.objects).iter_mut()
                            {
                                walk_objects(
                                    std::sync::Arc::make_mut(object),
                                    &repoint,
                                    &mut swapped,
                                );
                            }
                        }
                    });
                }
            });
        }

        if swapped > 0 {
            self.bump();
        }
        swapped
    }

    /// **Switch one instance to another symbol of its set, from `frame` on.**
    ///
    /// # What this is for
    ///
    /// A character drawn as `Raju_idle`, `Raju_wave` and `Raju_sit`, each its
    /// own symbol with its own timeline from 0: the animator wants the wave to
    /// start at frame 40 without opening any symbol or typing frame numbers.
    /// This is that one step. Unlike [`Self::swap_symbol`], which repoints
    /// every instance everywhere, this touches one instance and only from the
    /// playhead on.
    ///
    /// The instance's layer is **always** keyed at `frame` first, whatever
    /// Auto Keyframe says, so the frames before it keep the old symbol. When
    /// the playhead is already on that keyframe, nothing is inserted and the
    /// whole keyframe changes.
    ///
    /// The new symbol starts on the inner frame the instance was showing
    /// ([`SetStart::SameFrame`], fitted into the new symbol's length) or on its
    /// first ([`SetStart::FromStart`]). Transform, loop mode, colour effect,
    /// `sync_to_root` and the object id are kept; nothing else in the document
    /// moves — playhead, sound and other layers are untouched.
    ///
    /// Refused (`false`) when the object is not an instance on the current
    /// timeline, or `to` is not in its set, or is the symbol already shown.
    pub fn pick_from_set(
        &mut self,
        frame: u32,
        id: ObjectId,
        to: SymbolId,
        start: SetStart,
    ) -> bool {
        // The instance as shown at `frame` — on the keyframe owning it when it
        // is there, else wherever the layer holds it.
        let Some((layer_id, fallback)) = self.find_object(id) else {
            return false;
        };
        let Some(layer) = self.layers().get(layer_id) else {
            return false;
        };
        let object = layer
            .frames
            .objects_at(frame)
            .iter()
            .find(|o| o.id == id)
            .unwrap_or(fallback);
        let ObjectKind::Instance(instance) = &object.kind else {
            return false;
        };
        let instance = instance.clone();
        if instance.symbol == to || !self.library().symbol_set(instance.symbol).contains(&to) {
            return false;
        }
        let Some(target) = self.library().get(to) else {
            return false;
        };
        let target_kind = target.kind;
        let new_length = target.length().max(1);

        let first_frame = match start {
            SetStart::FromStart => 0,
            SetStart::SameFrame => {
                // What it shows now, counted the way the renderer counts it:
                // from the start of the keyframe that owns `frame`.
                let (kind, length) = self
                    .library()
                    .get(instance.symbol)
                    .map(|s| (s.kind, s.length()))
                    .unwrap_or((SymbolKind::Graphic, 1));
                let owner = layer.frames.keyframe_start(frame).unwrap_or(0).min(frame);
                let shown = instance.frame_shown(kind, frame, frame - owner, length);
                // Fitted to the new symbol: a loop wraps, anything that holds
                // its last frame clamps.
                let loops = instance.placed_as.unwrap_or(target_kind).follows_parent_timeline()
                    && instance.loop_mode == LoopMode::Loop;
                if loops {
                    shown % new_length
                } else {
                    shown.min(new_length - 1)
                }
            }
        };

        // The transformation point it turned about on the pose it leaves: with
        // none stored it is the centre of what is shown, which another pose
        // would move. Kept in the instance's own space, which lined-up poses
        // share (user 2026-12-21).
        let keep_pivot = (object.pivot.is_none() && self.resolved_bounds(object) != Rect::ZERO).then(|| self.pivot_local_of(object));

        self.ensure_keyframe_for(frame, id);
        self.update_object_at(frame, id, |object| {
            if let ObjectKind::Instance(instance) = &mut object.kind {
                instance.symbol = to;
                instance.first_frame = first_frame;
            }
            if keep_pivot.is_some() {
                object.pivot = keep_pivot;
            }
        })
    }

    // -- the palette ---------------------------------------------------------

    /// **Change a swatch, and everything painted with it changes.**
    ///
    /// # What this is for
    ///
    /// Until now a palette was a picker: it handed you a colour and forgot. So
    /// "make the coat green" meant finding every shape wearing that colour, on
    /// every frame, inside every symbol, and repainting each one by hand — and
    /// getting it wrong somewhere, which is how a character ends up with two
    /// slightly different coats in one film. A fill that remembers *which
    /// swatch* it came from turns that afternoon into one edit.
    ///
    /// Returns how many fills and strokes were repainted, so the caller can say
    /// so rather than leaving the user wondering whether it worked.
    ///
    /// Reaches the whole document: every layer, every keyframe, and every
    /// symbol in the library, because a character is usually a symbol and
    /// recolouring one that stopped at the stage would be worse than useless.
    pub fn recolour_swatch(&mut self, swatch: SwatchId, color: Color) -> usize {
        self.swatches_mut().update(swatch, |s| s.color = color);
        self.repaint_links(&|id| (id == swatch).then_some(color))
    }

    /// **Swap one palette for another** — the same drawing in a second set of
    /// colours.
    ///
    /// `mapping` answers, for each swatch a fill is linked to, what colour it
    /// should now be; `None` leaves that fill alone. A night version of a scene
    /// is this with a mapping built from two palettes, and it is one undo step.
    pub fn recolour_by(&mut self, mapping: &dyn Fn(SwatchId) -> Option<Color>) -> usize {
        self.repaint_links(mapping)
    }

    /// **Recolour by matching a colour** — every fill or stroke painted
    /// exactly `from` becomes `to`, on every frame, in every symbol, across the
    /// whole document.
    ///
    /// This is the palette for artwork that was never linked to a swatch: a
    /// character drawn or imported with plain colours can still be re-skinned in
    /// one edit — change the skin, and every part on every pose changes with it.
    /// Matching is exact on the 8-bit colour, the same test [`Self::colours_used`]
    /// groups by, so a colour the palette offered finds every part wearing it.
    /// Returns how many fills and strokes were repainted.
    pub fn recolour_matching(&mut self, from: Color, to: Color) -> usize {
        if colours_equal(from, to) {
            return 0;
        }
        let repaint = |shape: &mut crate::ShapeData, changed: &mut usize| {
            if let Some(fill) = &mut shape.fill
                && colours_equal(fill.paint.color(), from)
            {
                fill.paint = Paint::Solid(to);
                *changed += 1;
            }
            if let Some(stroke) = &mut shape.stroke
                && colours_equal(stroke.paint.color(), from)
            {
                stroke.paint = Paint::Solid(to);
                *changed += 1;
            }
        };
        self.repaint_shapes(&repaint)
    }

    /// **Every colour the artwork is painted with, most-used first.**
    ///
    /// Walks the same reach [`Self::recolour_matching`] repaints — the stage and
    /// every symbol, on every keyframe — so what a palette view shows is exactly
    /// what a recolour would find. Fills and strokes are counted together; the
    /// count is how many parts wear the colour, which is what makes a
    /// character's few real colours stand out from one-off details.
    pub fn colours_used(&self) -> Vec<(Color, usize)> {
        let mut counts: Vec<(Color, usize)> = Vec::new();
        let mut tally = |c: Color| match counts.iter_mut().find(|(k, _)| colours_equal(*k, c)) {
            Some(slot) => slot.1 += 1,
            None => counts.push((c, 1)),
        };

        // Every object on the stage, and everything nested inside it.
        let layers: Vec<LayerId> = self.layers().iter().map(|l| l.id).collect();
        for layer in layers {
            let frames: Vec<u32> = self
                .layers()
                .get(layer)
                .map(|l| l.frames.keyframes().iter().map(|k| k.start).collect())
                .unwrap_or_default();
            for frame in frames {
                let objects: Vec<std::sync::Arc<Object>> = self
                    .layers()
                    .get(layer)
                    .map(|l| l.frames.objects_at(frame).to_vec())
                    .unwrap_or_default();
                for object in &objects {
                    visit_shapes(object, &mut tally);
                }
            }
        }

        // And every symbol in the library, because a character is usually one.
        for symbol in self.library().iter() {
            for layer in symbol.layers.iter() {
                for keyframe in layer.frames.keyframes() {
                    for object in keyframe.objects.iter() {
                        visit_shapes(object, &mut tally);
                    }
                }
            }
        }

        counts.sort_by(|a, b| b.1.cmp(&a.1));
        counts
    }

    /// **Change a swatch, and everything painted with it changes** — the linked
    /// walk. Every fill and stroke in the document that carries a swatch link
    /// the mapping answers for.
    fn repaint_links(&mut self, mapping: &dyn Fn(SwatchId) -> Option<Color>) -> usize {
        let repaint = |shape: &mut crate::ShapeData, changed: &mut usize| {
            if let Some(fill) = &mut shape.fill
                && let Some(swatch) = fill.swatch
                && let Some(color) = mapping(swatch)
                && fill.paint.color() != color
            {
                fill.paint = Paint::Solid(color);
                *changed += 1;
            }
            if let Some(stroke) = &mut shape.stroke
                && let Some(swatch) = stroke.swatch
                && let Some(color) = mapping(swatch)
                && stroke.paint.color() != color
            {
                stroke.paint = Paint::Solid(color);
                *changed += 1;
            }
        };
        self.repaint_shapes(&repaint)
    }

    /// Apply `repaint` to every shape on the stage and in every symbol, on
    /// every keyframe, and bump the revision if anything changed. The reach
    /// linked and matched recolouring share, so both touch the whole film.
    fn repaint_shapes(&mut self, repaint: &dyn Fn(&mut crate::ShapeData, &mut usize)) -> usize {
        let mut changed = 0;

        // Every object on the stage, and everything nested inside it.
        let layers: Vec<LayerId> = self.layers().iter().map(|l| l.id).collect();
        for layer in layers {
            let frames: Vec<u32> = self
                .layers()
                .get(layer)
                .map(|l| l.frames.keyframes().iter().map(|k| k.start).collect())
                .unwrap_or_default();
            for frame in frames {
                let ids: Vec<ObjectId> = self
                    .layers()
                    .get(layer)
                    .map(|l| l.frames.objects_at(frame).iter().map(|o| o.id).collect())
                    .unwrap_or_default();
                for id in ids {
                    self.update_object_at(frame, id, |object| {
                        repaint_object(object, repaint, &mut changed);
                    });
                }
            }
        }

        // And every symbol in the library, because a character is usually one.
        let symbols: Vec<crate::SymbolId> = self.library().iter().map(|s| s.id).collect();
        for id in symbols {
            let layer_ids: Vec<LayerId> = self
                .library()
                .get(id)
                .map(|s| s.layers.iter().map(|l| l.id).collect())
                .unwrap_or_default();
            self.library_mut().update(id, |symbol| {
                for layer in layer_ids {
                    symbol.layers.update(layer, |l| {
                        for keyframe in l.frames.keyframes_mut() {
                            for object in std::sync::Arc::make_mut(&mut keyframe.objects).iter_mut()
                            {
                                repaint_object(
                                    std::sync::Arc::make_mut(object),
                                    repaint,
                                    &mut changed,
                                );
                            }
                        }
                    });
                }
            });
        }

        if changed > 0 {
            self.bump();
        }
        changed
    }

    /// Frames in the document: the longest layer, and at least one.
    pub fn frame_count(&self) -> u32 {
        self.layers()
            .frame_count()
            .max(self.camera().last_frame() + 1)
            // A shot whose only animation is a focus pull is still as long as
            // the pull: without this the film ended before the focus arrived.
            .max(self.camera().focus_last_frame() + 1)
            .max(1)
    }

    /// Does this document hold animation, rather than a single still frame?
    ///
    /// True when the main timeline moves — some layer carries a second keyframe
    /// — when the camera moves, or when any library symbol is animated. A still
    /// held for a length of frames is not animation. Lets the Assets and Library
    /// panels separate animated work from static artwork; see
    /// [`Symbol::is_animated`](crate::Symbol::is_animated).
    pub fn is_animated(&self) -> bool {
        self.stage_layers().iter().any(|l| l.keyframe_count() > 1)
            || self.camera().last_frame() > 0
            || self.library().iter().any(|s| s.is_animated())
    }

    /// Duration in seconds at the document's frame rate.
    pub fn duration_seconds(&self) -> f64 {
        let fps = if self.stage().frame_rate > 0.0 {
            self.stage().frame_rate
        } else {
            24.0
        };
        self.frame_count() as f64 / fps
    }

    /// The camera transform for `frame`, or identity when the camera is off.
    pub fn camera_transform(&self, at: impl crate::time::AtTime) -> Affine {
        self.camera().transform_at(at, self.stage().size)
    }

    /// The camera transform for artwork on a layer at `depth`.
    ///
    /// `None` when the layer sits at or behind the camera and should not be
    /// drawn at all.
    pub fn camera_transform_at_depth(
        &self,
        at: impl crate::time::AtTime,
        depth: f64,
    ) -> Option<Affine> {
        self.camera()
            .transform_at_depth(at, self.stage().size, depth)
    }

    /// How a layer at `depth` is projected onto the frame.
    ///
    /// A homography rather than an affine, because a tilted camera turns a
    /// layer's rectangle into a trapezoid. With no tilt it *is* an affine —
    /// exactly [`Self::camera_transform_at_depth`] — so the render path takes
    /// the same route it always did for the documents that do not use this.
    ///
    /// `None` when the layer is at or behind the camera.
    pub fn camera_projection_at_depth(
        &self,
        at: impl crate::time::AtTime,
        depth: f64,
    ) -> Option<buzz_geom::Projection> {
        self.camera()
            .projection_at_depth(at, self.stage().size, depth)
    }

    /// Does the shot tilt at all?
    ///
    /// Lets the renderer and the editor take the flat path when nothing in the
    /// document has ever asked for perspective.
    pub fn camera_has_tilt(&self) -> bool {
        self.camera().has_tilt()
    }

    /// Move a point from where the user sees it into a layer's own
    /// coordinates.
    ///
    /// Depth draws a layer's artwork somewhere other than where its geometry
    /// says it is, so a click has to be moved the same way in reverse before it
    /// can be tested against that geometry. Without this, clicking a layer
    /// pushed into the distance selects nothing — the artwork is on screen but
    /// the hit test is looking where it used to be.
    ///
    /// Returns the point unchanged for a layer on the focal plane, which is
    /// every layer in a document that does not use depth.
    pub fn view_to_layer(&self, frame: u32, depth: f64, point: Point) -> Option<Point> {
        if depth == 0.0 && !self.camera_has_tilt() {
            return Some(point);
        }

        // Through the projection, not the affine: with the camera tilted, the
        // artwork is not merely scaled but foreshortened, and a click has to be
        // carried back through the same perspective it was drawn with — or
        // tilted artwork is visible and unclickable.
        let with_depth = self.camera_projection_at_depth(frame, depth)?;
        // **Out through the depth-zero shot, then back in through this
        // layer's.**
        //
        // `point` arrives in the space the editor works in: the focal plane,
        // with the document camera already taken off it by
        // `Editor::screen_to_edit`. So it goes forward through the depth-zero
        // shot to reach the view, and back through this layer's own shot to
        // reach its geometry.
        //
        // The order matters and was the other way round, which composed to the
        // identity whenever the camera was — every document without one — and
        // to a displacement the moment a shot was framed off centre.
        let base = buzz_geom::Projection::from_affine(self.camera_transform(frame));
        let combined = base.then(&with_depth.inverse()?);
        combined.map_point(point)
    }

    /// Move a point from a layer's own coordinates back out to the space the
    /// editor works in — the exact inverse of [`Self::view_to_layer`].
    ///
    /// Needed wherever the editor has geometry and wants to know where the user
    /// will see it: the selection's handle box, and the test for whether a drag
    /// began inside the selection.
    ///
    /// Returns the point unchanged for a layer on the focal plane, which is
    /// every layer in a document that does not use depth.
    pub fn layer_to_view(&self, frame: u32, depth: f64, point: Point) -> Option<Point> {
        if depth == 0.0 && !self.camera_has_tilt() {
            return Some(point);
        }
        let with_depth = self.camera_projection_at_depth(frame, depth)?;
        let base = buzz_geom::Projection::from_affine(self.camera_transform(frame));
        let combined = with_depth.then(&base.inverse()?);
        combined.map_point(point)
    }

    /// Allocate an id without attaching anything to the document yet.
    pub fn next_object_id(&mut self) -> ObjectId {
        ObjectId(self.ids.take())
    }

    /// A fresh layer id, for a layer made inside a symbol (`add_layer` adds to the open timeline).
    pub fn next_layer_id(&mut self) -> LayerId {
        LayerId(self.ids.take())
    }

    /// Guarantee future ids exceed `used`.
    ///
    /// Loading a document and importing a `.fla` both bring their own ids. The
    /// allocator has to be raised past them or the next new object would
    /// silently collide with something already in the file.
    pub fn reserve_ids_above(&mut self, used: u64) {
        self.ids.reserve_above(used);
    }

    /// Find an object and the layer holding it.
    /// A document holding just these objects — a selection lifted out.
    ///
    /// # Why a whole `Scene`
    ///
    /// This is how a selection becomes a reusable asset, and an asset is a
    /// `.buzz` document so that it can be opened, edited and saved back with
    /// no second format to maintain. It also means placing one is
    /// [`Scene::merge`], which already renumbers every id it brings across.
    ///
    /// **Symbols come too, recursively.** An instance whose symbol was left
    /// behind draws nothing, so the definitions the selection depends on — and
    /// the ones *those* depend on — are copied with it. Ids are kept as they
    /// are; `merge` reassigns them on the way in.
    ///
    /// The artwork is stacked as it is on the stage, whatever order `ids` come in.
    pub fn extract(&self, frame: u32, ids: &[ObjectId]) -> Scene {
        let ids = &self.in_stacking_order(frame, ids)[..];
        let mut out = Scene::empty();
        let layer = out.add_layer("Asset", LayerKind::Normal);

        let mut wanted: Vec<SymbolId> = Vec::new();
        for id in ids {
            // As the artwork is **on this frame**. The same id appears on
            // several keyframes with different transforms, and an asset kept
            // while looking at frame 12 should be what frame 12 shows.
            let object = self
                .layers()
                .iter()
                .find_map(|l| l.objects_at(frame).iter().find(|o| o.id == *id))
                .or_else(|| self.find_object(*id).map(|(_, o)| o));
            let Some(object) = object else {
                continue;
            };
            collect_symbols(object, &mut wanted);
            out.add_object_at(layer, 0, (**object).clone());
        }

        // Depth-first through nested symbols, without revisiting one — two
        // instances of the same symbol, or a symbol containing itself through
        // an import, must not send this round for ever.
        let mut seen: Vec<SymbolId> = Vec::new();
        while let Some(id) = wanted.pop() {
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            let Some(symbol) = self.library.get(id) else {
                continue;
            };
            for inner in symbol.layers.iter().flat_map(|l| l.frames.keyframes()) {
                for object in inner.objects.iter() {
                    collect_symbols(object, &mut wanted);
                }
            }
            out.library.insert((**symbol).clone());
            out.ids.reserve_above(id.0);
        }

        for id in ids {
            out.ids.reserve_above(id.0);
        }
        out
    }

    /// **Frames of several layers, as a document of their own** — what Copy
    /// Frames carries when it is pasted somewhere other than where it was
    /// copied (another symbol, the main timeline, another document).
    ///
    /// `spans` are `(layer, first, last)` on the timeline being edited, top
    /// layer first. Each becomes a layer of the result, named and kinded like
    /// its source (a mask stays a mask over what it masks), holding from its
    /// own offset after the earliest span what its frames held: the drawing at
    /// its first frame and every keyframe starting inside it, for as long. The
    /// result's library is every symbol those drawings use, nested ones
    /// included, as [`extract`](Self::extract) takes it.
    pub fn extract_frames(&self, spans: &[(LayerId, u32, u32)]) -> Scene {
        let mut out = Scene::empty();
        let Some(first) = spans.iter().map(|(_, a, _)| *a).min() else {
            return out;
        };
        let mut wanted: Vec<SymbolId> = Vec::new();
        // Bottom layer first: `add_layer` puts each new layer on top.
        for &(id, a, b) in spans.iter().rev() {
            let Some(source) = self.layers().get(id) else { continue };
            let frames = &source.frames;
            let drawings: Vec<(u32, Vec<Arc<Object>>)> = (a..=b)
                .filter(|&f| f == a || frames.is_keyframe(f))
                .filter_map(|f| Some((f - first, frames.frame_contents(f)?)))
                .collect();
            let layer = out.add_layer(source.name.clone(), source.kind);
            out.update_layer(layer, |l| {
                l.frames.insert_frame(b - first);
                for (at, objects) in &drawings {
                    if *at > 0 {
                        l.frames.insert_blank_keyframe(*at);
                    }
                    l.frames.set_objects(*at, objects.clone());
                }
            });
            for (_, objects) in &drawings {
                for object in objects {
                    collect_symbols(object, &mut wanted);
                    out.ids.reserve_above(object.id.0);
                }
            }
        }
        let mut seen: Vec<SymbolId> = Vec::new();
        while let Some(id) = wanted.pop() {
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            let Some(symbol) = self.library.get(id) else {
                continue;
            };
            for inner in symbol.layers.iter().flat_map(|l| l.frames.keyframes()) {
                for object in inner.objects.iter() {
                    collect_symbols(object, &mut wanted);
                }
            }
            out.library.insert((**symbol).clone());
            out.ids.reserve_above(id.0);
        }
        out
    }

    /// **One symbol, as a document of its own** — the Library's counterpart of
    /// [`extract`](Self::extract).
    ///
    /// A symbol could be kept as an asset only by placing an instance of it on
    /// the stage, selecting that, keeping it, and deleting the instance again.
    /// The Library is where symbols are, and it is where "keep this one" should
    /// be asked.
    ///
    /// The asset holds one instance of the symbol at the origin, and the symbol
    /// itself along with everything it uses — the same closure `extract` takes,
    /// for the same reason: an asset that references a symbol the receiving
    /// document has never heard of is an asset that cannot be placed.
    ///
    /// `None` if there is no such symbol.
    pub fn extract_symbol(&self, symbol: SymbolId) -> Option<Scene> {
        let source = self.library.get(symbol)?;
        let mut out = Scene::empty();
        let layer = out.add_layer("Asset", LayerKind::Normal);

        // Everything the symbol needs, itself included, depth-first and never
        // twice — a symbol that contains an instance of itself through an
        // import must not send this round for ever.
        let mut wanted = vec![symbol];
        let mut seen: Vec<SymbolId> = Vec::new();
        while let Some(id) = wanted.pop() {
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            let Some(symbol) = self.library.get(id) else {
                continue;
            };
            for inner in symbol.layers.iter().flat_map(|l| l.frames.keyframes()) {
                for object in inner.objects.iter() {
                    collect_symbols(object, &mut wanted);
                }
            }
            out.library.insert((**symbol).clone());
            out.ids.reserve_above(id.0);
        }

        // And an instance of it to be placed, named for the symbol so the
        // asset arrives saying what it is.
        let id = out.next_object_id();
        let mut object = Object {
            kind: ObjectKind::Instance(crate::symbol::SymbolInstance::new(symbol)),
            ..Object::shape(
                id,
                ShapeData::filled(buzz_geom::BezPath::new(), Color::WHITE),
            )
        };
        object.name = Some(source.name.clone());
        out.add_object_at(layer, 0, object);
        Some(out)
    }

    pub fn find_object(&self, id: ObjectId) -> Option<(LayerId, &Arc<Object>)> {
        self.layers()
            .iter()
            .find_map(|l| l.find_object(id).map(|o| (l.id, o)))
    }

    /// The object **as it stands on the keyframe that owns `frame`** — the
    /// reading half of [`Self::update_object_at`]. F6 and a new keyframe leave
    /// the same id on several keyframes, and [`Self::find_object`] meets the
    /// earliest: a head keyed at frame 2252 with First Frame 2252 would read as
    /// its frame-0 copy with First Frame 0. Falls back to that earliest copy
    /// when the object is not on the keyframe at `frame`.
    pub fn find_object_at(&self, frame: u32, id: ObjectId) -> Option<(LayerId, &Arc<Object>)> {
        let (layer, earliest) = self.find_object(id)?;
        let at = self
            .layers()
            .get(layer)
            .and_then(|l| l.frames.objects_at(frame).iter().find(|o| o.id == id));
        Some((layer, at.unwrap_or(earliest)))
    }

    /// Edit an object in place, wherever on the current timeline it lives.
    ///
    /// Searches every keyframe rather than only the one under the playhead:
    /// panels address an object by id, and an object selected on frame 5 is
    /// still that object when the playhead has moved on. Returns false if no
    /// such object exists, and bumps the revision only when one was found.
    pub fn update_object(&mut self, id: ObjectId, f: impl FnOnce(&mut Object)) -> bool {
        let Some((layer_id, _)) = self.find_object(id) else {
            return false;
        };
        let mut f = Some(f);
        let mut changed = false;
        self.active_layers_mut().update(layer_id, |layer| {
            for keyframe in layer.frames.keyframes_mut() {
                let objects = Arc::make_mut(&mut keyframe.objects);
                if let Some(object) = objects.iter_mut().find(|o| o.id == id) {
                    // `make_mut` here is the copy-on-write step: the object is
                    // only cloned if a snapshot elsewhere still holds it.
                    if let Some(f) = f.take() {
                        f(Arc::make_mut(object));
                        changed = true;
                    }
                    break;
                }
            }
        });
        if changed {
            self.bump();
        }
        changed
    }

    /// **Delete an object where the playhead is** — from the keyframe the
    /// playhead's frame belongs to, and under Edit Multiple Frames from every
    /// keyframe beginning in the range.
    ///
    /// Partway into a keyframe's span it is deleted from that keyframe, the
    /// nearest on the left — the whole span loses it, as in Animate — and only
    /// with Auto Keyframe on is the frame made a keyframe first. Never from an
    /// earlier keyframe than that: [`Self::remove_object`] takes the *first*
    /// keyframe holding the id, and F6 copies share ids, so deleting on frame
    /// 1915 once emptied frame 537.
    pub fn remove_object_where(&mut self, at: EditAt, id: ObjectId) -> bool {
        let Some((layer_id, _)) = self.find_object(id) else {
            return false;
        };
        let mut changed = false;
        let graphics = if at.auto_key { self.graphic_lengths() } else { Default::default() };
        let remove = |keyframe: &mut Keyframe| {
            match keyframe.objects.iter().position(|o| o.id == id) {
                Some(index) => {
                    Arc::make_mut(&mut keyframe.objects).remove(index);
                    true
                }
                None => false,
            }
        };
        self.active_layers_mut().update(layer_id, |layer| {
            let frames = &mut layer.frames;
            if let Some((first, last)) = at.span {
                for keyframe in frames.keyframes_mut() {
                    if (first..=last).contains(&keyframe.start) {
                        changed |= remove(keyframe);
                    }
                }
                return;
            }
            let here = frames.keyframe_at(at.frame).is_some_and(|k| k.objects.iter().any(|o| o.id == id));
            if !here {
                return;
            }
            // From the keyframe the frame belongs to — the nearest one on its
            // left — as Animate deletes. Only Auto Keyframe makes the frame a
            // keyframe first, so the frames before it keep the object; it
            // used to do so always, leaving a new, emptied keyframe behind
            // every Delete partway into a span.
            if at.auto_key && !frames.is_keyframe(at.frame) {
                frames.insert_keyframe_carrying_on(at.frame, &graphics);
            }
            if let Some(keyframe) = frames.keyframe_at_mut(at.frame) {
                changed |= remove(keyframe);
            }
        });
        if changed {
            self.bump();
        }
        changed
    }

    /// Edit an object where the playhead is: making a keyframe first when Auto
    /// Keyframe is on, and across every keyframe in range under Edit Multiple
    /// Frames.
    pub fn update_object_where(
        &mut self,
        at: EditAt,
        id: ObjectId,
        mut f: impl FnMut(&mut Object),
    ) -> bool {
        if let Some((first, last)) = at.span {
            return self.update_object_across(first, last, id, f);
        }
        if at.auto_key {
            self.ensure_keyframe_for(at.frame, id);
        }
        self.update_object_at(at.frame, id, |o| f(o))
    }

    /// **Edit Multiple Frames** — change an object on every keyframe beginning
    /// in `first..=last`.
    ///
    /// The same object id legitimately appears on several keyframes, because
    /// F6 duplicates a keyframe by cloning the `Arc` around its objects. This
    /// changes *each* of those copies: moving a character that was drawn on
    /// twelve keyframes moves all twelve, which is the whole point of the mode.
    /// Keyframes outside the range are left exactly as they are.
    pub fn update_object_across(
        &mut self,
        first: u32,
        last: u32,
        id: ObjectId,
        mut f: impl FnMut(&mut Object),
    ) -> bool {
        let Some((layer_id, _)) = self.find_object(id) else {
            return false;
        };
        let mut changed = false;
        self.active_layers_mut().update(layer_id, |layer| {
            for keyframe in layer.frames.keyframes_mut() {
                if keyframe.start < first || keyframe.start > last {
                    continue;
                }
                let objects = Arc::make_mut(&mut keyframe.objects);
                if let Some(object) = objects.iter_mut().find(|o| o.id == id) {
                    f(Arc::make_mut(object));
                    changed = true;
                }
            }
        });
        if changed {
            self.bump();
        }
        changed
    }

    /// Every object visible in `first..=last`, as `(frame, id)` pairs.
    ///
    /// The frame is the keyframe's own start, which is where an edit to that
    /// object has to land. Used by Edit Multiple Frames for hit testing and
    /// for Select All, both of which have to reach artwork the playhead is not
    /// standing on.
    pub fn objects_across(&self, first: u32, last: u32) -> Vec<(u32, ObjectId)> {
        let mut out = Vec::new();
        for layer in self.layers().selectable() {
            for keyframe in layer.frames.keyframes() {
                if keyframe.start < first || keyframe.start > last {
                    continue;
                }
                for object in keyframe.objects.iter() {
                    if object.visible && !object.locked {
                        out.push((keyframe.start, object.id));
                    }
                }
            }
        }
        out
    }

    /// Make the document `frames` long.
    ///
    /// # Why every layer moves together
    ///
    /// A document's length is the length of its longest layer \u2014 there is no
    /// separate number to set, in Animate or here. So "make it 48 frames"
    /// means extending every layer that is shorter and trimming every layer
    /// that is longer, which is what an animator means when they set the
    /// length of a shot.
    ///
    /// Trimming **removes frames from the end**, and with them any keyframe
    /// that started there. Extending carries the last keyframe's artwork
    /// onwards, exactly as F5 does.
    pub fn set_frame_count(&mut self, frames: u32) -> bool {
        let wanted = frames.clamp(1, 16_000);
        if self.frame_count() == wanted {
            return false;
        }

        let ids: Vec<LayerId> = self.layers().iter().map(|l| l.id).collect();
        for id in ids {
            self.update_layer(id, |layer| {
                while layer.frames.length() < wanted {
                    layer.frames.insert_frame(layer.frames.length());
                }
                while layer.frames.length() > wanted {
                    let last = layer.frames.length() - 1;
                    if !layer.frames.remove_frame(last) {
                        break;
                    }
                }
            });
        }
        true
    }

    /// **Auto Keyframe** \u2014 give `frame` a keyframe of its own, if it has none.
    ///
    /// Exactly what F6 does, and it exists as its own operation because
    /// "changing something at frame 12 should change frame 12" is a mode, not
    /// a command: without it, editing inside a span alters the keyframe that
    /// owns the span, and the change reaches back to wherever that keyframe
    /// starts. With it, the artwork is duplicated onto the frame first, so the
    /// change begins where the playhead is.
    ///
    /// Returns whether a keyframe was made. Does nothing past the end of the
    /// layer's span: there would be no artwork to duplicate, and a blank
    /// keyframe is never what an edit meant to produce (§7 item 37).
    pub fn ensure_keyframe(&mut self, layer: LayerId, frame: u32) -> bool {
        let Some(target) = self.layers().get(layer) else {
            return false;
        };
        if target.frames.is_keyframe(frame) || frame >= target.frames.length() {
            return false;
        }
        let graphics = self.graphic_lengths();
        self.insert_keyframe_as_shown(layer, frame, &graphics)
    }

    /// **F6**: [`LayerTimeline::insert_keyframe_carrying_on`] holding exactly
    /// what the frame showed. A layer's own frames do not know what is above
    /// them, so on their own a key put into a tween along a motion guide, or
    /// under a rig parent that is stretched, jumped to where the tween would
    /// have been without it.
    pub fn insert_keyframe_as_shown(&mut self, layer: LayerId, frame: u32, graphics: &std::collections::HashMap<SymbolId, (SymbolKind, u32)>) -> bool {
        let shown: Vec<Affine> = match self.layers().resolved_at_rigged(layer, frame) {
            ResolvedFrame::Tweened(objects) => objects.iter().map(|o| o.transform).collect(),
            ResolvedFrame::Stored(_) => Vec::new(),
        };
        let mut made = false;
        self.update_layer(layer, |layer| {
            made = layer.frames.insert_keyframe_carrying_on(frame, graphics);
            if made
                && let Some(key) = layer.frames.keyframe_at_mut(frame)
                && key.objects.len() == shown.len()
            {
                for (object, transform) in Arc::make_mut(&mut key.objects).iter_mut().zip(shown) {
                    if object.transform != transform {
                        Arc::make_mut(object).transform = transform;
                    }
                }
            }
        });
        made
    }

    /// Every symbol's type and length, for
    /// [`LayerTimeline::insert_keyframe_carrying_on`]: an instance plays along
    /// with the timeline it is on when it is placed as a graphic.
    pub fn graphic_lengths(&self) -> std::collections::HashMap<SymbolId, (SymbolKind, u32)> {
        self.library
            .iter()
            .map(|s| (s.id, (s.kind, s.length())))
            .collect()
    }

    /// Auto Keyframe for the layer an object lives on.
    pub fn ensure_keyframe_for(&mut self, frame: u32, id: ObjectId) -> bool {
        match self.find_object(id) {
            Some((layer, _)) => self.ensure_keyframe(layer, frame),
            None => false,
        }
    }

    /// Edit an object **on the keyframe that owns `frame`**.
    ///
    /// # Why this exists next to [`Self::update_object`]
    ///
    /// Pressing F6 duplicates a keyframe by cloning the `Arc` around its
    /// objects, so the *same object id* legitimately appears on several
    /// keyframes of one layer. `update_object` edits the first one it finds,
    /// which is the earliest — so moving artwork with the playhead on frame 12
    /// would silently change frame 0 instead, and leave frame 12 exactly as it
    /// was. Anything that knows where the playhead is should come here.
    ///
    /// Falls back to searching every keyframe when the object is not on the
    /// one owning `frame`: an object selected on another layer, or held on a
    /// keyframe beyond the span, should still be editable rather than
    /// mysteriously immovable.
    pub fn update_object_at(
        &mut self,
        frame: u32,
        id: ObjectId,
        f: impl FnOnce(&mut Object),
    ) -> bool {
        let Some((layer_id, _)) = self.find_object(id) else {
            return false;
        };
        let mut f = Some(f);
        let mut changed = false;

        self.active_layers_mut().update(layer_id, |layer| {
            if let Some(keyframe) = layer.frames.keyframe_at_mut(frame) {
                let objects = Arc::make_mut(&mut keyframe.objects);
                if let Some(object) = objects.iter_mut().find(|o| o.id == id)
                    && let Some(f) = f.take()
                {
                    f(Arc::make_mut(object));
                    changed = true;
                    return;
                }
            }

            for keyframe in layer.frames.keyframes_mut() {
                let objects = Arc::make_mut(&mut keyframe.objects);
                if let Some(object) = objects.iter_mut().find(|o| o.id == id) {
                    if let Some(f) = f.take() {
                        f(Arc::make_mut(object));
                        changed = true;
                    }
                    break;
                }
            }
        });

        if changed {
            self.bump();
        }
        changed
    }

    /// **`ids` as they are stacked at `frame`**, back to front: layer over
    /// layer as they are painted, and within a layer its own order.
    ///
    /// For every command that takes artwork off the stage and puts it back
    /// together (Convert to Symbol, Group, Copy). A selection comes in the
    /// order of its ids, which is the order things were *made*: the Paint
    /// Bucket lays a new fill under old lines, so put back in that order the
    /// fills hid the lines (user 2026-12-26: "creating the side car to symbol
    /// the lines vanish"). An id not at `frame` goes last, as given.
    pub fn in_stacking_order(&self, frame: u32, ids: &[ObjectId]) -> Vec<ObjectId> {
        let mut left: std::collections::HashSet<ObjectId> = ids.iter().copied().collect();
        let layers = self.layers();
        let rows: Vec<&Arc<Layer>> = if self.stage().sort_by_depth {
            layers.depth_paint_order()
        } else {
            layers.paint_order().collect()
        };
        let mut out: Vec<ObjectId> = Vec::with_capacity(ids.len());
        for layer in rows {
            out.extend(layer.objects_at(frame).iter().map(|o| o.id).filter(|id| left.remove(id)));
        }
        out.extend(ids.iter().copied().filter(|id| left.remove(id)));
        out
    }

    /// **Take an object off the keyframe that owns `frame`** — not off the earliest keyframe that
    /// holds its id, as [`Self::remove_object`] does. F6 copies an object onto the new keyframe
    /// under the same id, so Group, Break Apart or Convert to Symbol on a later keyframe took the
    /// frame-0 copy and left the one being looked at (user 2026-11-30). Falls back to
    /// [`Self::remove_object`] when the object is on no keyframe owning `frame`.
    pub fn take_object_at(&mut self, frame: u32, id: ObjectId) -> Option<(LayerId, Arc<Object>)> {
        let here = self.layers().iter().find(|l| l.frames.objects_at(frame).iter().any(|o| o.id == id)).map(|l| l.id);
        let Some(layer_id) = here else {
            let layer_id = self.find_object(id).map(|(l, _)| l)?;
            return self.remove_object(id).map(|o| (layer_id, o));
        };
        let mut taken = None;
        self.active_layers_mut().update(layer_id, |l| {
            if let Some(objects) = l.frames.objects_at_mut(frame)
                && let Some(i) = objects.iter().position(|o| o.id == id)
            {
                taken = Some(objects.remove(i));
            }
        });
        if taken.is_some() {
            self.bump();
        }
        taken.map(|o| (layer_id, o))
    }

    pub fn remove_object(&mut self, id: ObjectId) -> Option<Arc<Object>> {
        let layer_id = self.find_object(id).map(|(l, _)| l)?;
        let mut removed = None;
        self.active_layers_mut()
            .update(layer_id, |l| removed = l.remove_object(id));
        if removed.is_some() {
            self.bump();
        }
        removed
    }

    /// Total leaf shapes across every layer and every keyframe.
    pub fn shape_count(&self) -> usize {
        self.layers()
            .iter()
            .flat_map(|l| l.all_objects())
            .map(|o| o.shape_count())
            .sum()
    }

    /// Leaf shapes visible at `frame`.
    pub fn shape_count_at(&self, frame: u32) -> usize {
        self.layers()
            .iter()
            .flat_map(|l| l.objects_at(frame).iter())
            .map(|o| o.shape_count())
            .sum()
    }

    /// Bounds of all artwork across every frame, ignoring the stage rectangle.
    ///
    /// Symbols measured by what is in them, and each layer where its parent
    /// carries it: measured by themselves ([`Object::bounds`]) every
    /// character on the stage was a speck, and Show All left them out.
    pub fn content_bounds(&self) -> Option<Rect> {
        let table = self.cached_bounds_table();
        self.layers()
            .iter()
            .flat_map(|l| l.frames.keyframes().iter().map(move |k| (l.id, k)))
            .filter_map(|(layer, key)| {
                let art = key.objects.iter().map(|o| self.resolved_bounds_with(o, &table)).reduce(|a, b| a.union(b))?;
                Some(object::transform_rect(self.layers().inherited_transform(layer, key.start), art))
            })
            .reduce(|a, b| a.union(b))
    }

    /// Bounds of the artwork `layer` shows at `frame`, in the layer's own
    /// space, symbols measured by what is in them.
    pub fn layer_bounds_at(&self, layer: LayerId, frame: u32) -> Option<Rect> {
        let table = self.cached_bounds_table();
        self.layers()
            .get(layer)?
            .objects_at(frame)
            .iter()
            .map(|o| self.resolved_bounds_with(o, &table))
            .reduce(|a, b| a.union(b))
    }

    /// Everything the user could reasonably want framed: the stage plus any
    /// artwork sitting out on the pasteboard.
    pub fn fit_bounds(&self) -> Rect {
        match self.content_bounds() {
            Some(content) => content.union(self.stage().stage_rect()),
            None => self.stage().stage_rect(),
        }
    }

    /// Build the entries for a spatial index, in paint order.
    ///
    /// Depth increases towards the front, matching the convention in
    /// `buzz_geom::hit` where later entries are on top.
    pub fn index_entries_at(&self, frame: u32) -> Vec<IndexEntry> {
        let mut entries = Vec::new();
        let mut depth = 0usize;
        let table = self.cached_bounds_table();
        for layer in self.layers().drawable_at(frame) {
            // A followed layer's artwork is drawn somewhere other than where
            // its geometry says it is, so the index has to agree — otherwise a
            // parented limb is visible but unclickable.
            let follows = self.layers().inherited_transform(layer.id, frame);
            for object in layer.objects_at(frame) {
                if !object.visible {
                    continue;
                }
                entries.push(IndexEntry {
                    object: object.id,
                    layer: layer.id,
                    bounds: crate::object::transform_rect(follows, self.resolved_bounds_with(object, &table)),
                    depth,
                });
                depth += 1;
            }
        }
        entries
    }

    /// Index entries for frame 0.
    pub fn index_entries(&self) -> Vec<IndexEntry> {
        self.index_entries_at(0)
    }

    /// Build a spatial index for `frame`.
    ///
    /// Cheap enough to call directly for small documents; for large ones run it
    /// on the background pool and hand the result over when it is ready.
    pub fn build_index_at(&self, frame: u32) -> SpatialIndex {
        SpatialIndex::build(self.index_entries_at(frame), self.revision)
    }

    pub fn build_index(&self) -> SpatialIndex {
        self.build_index_at(0)
    }

    /// Every shape visible at `frame`, with its resolved world transform.
    ///
    /// The camera transform is *not* applied here: the renderer needs to know
    /// where artwork sits in document space for hit-testing and culling, and
    /// applies the camera separately.
    pub fn flatten_at(&self, frame: u32) -> Vec<(Affine, ShapeData)> {
        let mut out = Vec::new();
        for layer in self.layers().drawable_at(frame) {
            for object in layer.objects_at(frame) {
                object.flatten(Affine::IDENTITY, &mut out);
            }
        }
        out
    }

    pub fn flatten_for_render(&self) -> Vec<(Affine, ShapeData)> {
        self.flatten_at(0)
    }
}

/// Run `f` over one object and everything nested inside it.
///
/// The same walk the recolour does, with the visit left to the caller: a group
/// holds objects, a rig holds artwork per part, and a turnaround holds whole
/// drawings of its other sides. Anything that stops at the top level misses
/// most of a character.
fn walk_objects(object: &mut Object, f: &dyn Fn(&mut Object, &mut usize), count: &mut usize) {
    f(object, count);
    match &mut object.kind {
        ObjectKind::Group(children) => {
            for child in children.iter_mut() {
                walk_objects(std::sync::Arc::make_mut(child), f, count);
            }
        }
        ObjectKind::Armature(rig) => {
            for part in rig.parts.iter_mut() {
                walk_objects(std::sync::Arc::make_mut(&mut part.artwork), f, count);
            }
        }
        ObjectKind::Shape(_) | ObjectKind::Instance(_) | ObjectKind::Warp(_) => {}
    }
    let views: Vec<usize> = (0..object.turnaround.views().len()).collect();
    if !views.is_empty() {
        let mut updated = object.turnaround.clone();
        for view in views {
            let (angle, drawing) = {
                let v = &updated.views()[view];
                (v.angle, std::sync::Arc::clone(&v.drawing))
            };
            let mut drawing = (*drawing).clone();
            walk_objects(&mut drawing, f, count);
            updated.set(angle, std::sync::Arc::new(drawing));
        }
        object.turnaround = updated;
    }
}

/// Repaint one object and everything drawn inside it.
///
/// A group holds shapes, and a rig holds artwork per part; both are drawings
/// with fills of their own, and a recolour that stopped at the top level would
/// leave a character's own pieces untouched.
/// Two colours are the same colour when their 8-bit channels agree — the test
/// `select_same_colour` uses, so what the palette groups is what a recolour
/// finds. f32 colours that differ below a step are one swatch to the eye.
fn colours_equal(a: Color, b: Color) -> bool {
    a.to_rgba8().to_u8_array() == b.to_rgba8().to_u8_array()
}

/// Read-only mirror of [`repaint_object`]: hand every fill and stroke colour in
/// `object`, and everything nested inside it, to `visit`. Kept beside the
/// repaint walk so the two do not drift over which shapes a character owns.
fn visit_shapes(object: &Object, visit: &mut dyn FnMut(Color)) {
    match &object.kind {
        ObjectKind::Shape(shape) => {
            if let Some(fill) = &shape.fill {
                visit(fill.paint.color());
            }
            if let Some(stroke) = &shape.stroke {
                visit(stroke.paint.color());
            }
        }
        ObjectKind::Group(children) => {
            for child in children.iter() {
                visit_shapes(child, visit);
            }
        }
        ObjectKind::Armature(rig) => {
            for part in rig.parts.iter() {
                visit_shapes(&part.artwork, visit);
            }
        }
        // An instance carries no artwork of its own — the symbol it points at
        // is walked in its own right.
        ObjectKind::Instance(_) | ObjectKind::Warp(_) => {}
    }

    // A turnaround's other views are drawings too.
    for view in object.turnaround.views() {
        visit_shapes(&view.drawing, visit);
    }
}

fn repaint_object(
    object: &mut Object,
    repaint: &dyn Fn(&mut crate::ShapeData, &mut usize),
    changed: &mut usize,
) {
    match &mut object.kind {
        ObjectKind::Shape(shape) => repaint(shape, changed),
        ObjectKind::Group(children) => {
            for child in children.iter_mut() {
                repaint_object(std::sync::Arc::make_mut(child), repaint, changed);
            }
        }
        ObjectKind::Armature(rig) => {
            for part in rig.parts.iter_mut() {
                repaint_object(
                    std::sync::Arc::make_mut(&mut part.artwork),
                    repaint,
                    changed,
                );
            }
        }
        // An instance carries no artwork of its own — the symbol it points at
        // is repainted in its own right, once, however many instances there are.
        ObjectKind::Instance(_) | ObjectKind::Warp(_) => {}
    }

    // A turnaround's other views are drawings too.
    let views: Vec<usize> = (0..object.turnaround.views().len()).collect();
    if !views.is_empty() {
        let mut updated = object.turnaround.clone();
        for view in views {
            let (angle, drawing) = {
                let v = &updated.views()[view];
                (v.angle, std::sync::Arc::clone(&v.drawing))
            };
            let mut drawing = (*drawing).clone();
            repaint_object(&mut drawing, repaint, changed);
            updated.set(angle, std::sync::Arc::new(drawing));
        }
        object.turnaround = updated;
    }
}

/// **An armature's bounds with each posed part resolved** — its parts are
/// often instances (a character's clothing drawn once and reused), whose own
/// `bounds()` is a placeholder. Measured that way, a rig built from a real
/// character came out the wrong size and place, so a caller that framed it
/// by these bounds showed one shoulder and left the rest off-stage (F7.6,
/// `docs/LOCAL_AI_PLAN.md`). `resolve` measures one posed part, including
/// its own transform; the armature's transform is applied here.
fn armature_resolved_bounds(
    object: &Object,
    rig: &ArmatureData,
    mut resolve: impl FnMut(&Object) -> Rect,
) -> Rect {
    let art = rig
        .posed()
        .iter()
        .map(|part| object::transform_rect(object.transform, resolve(part)))
        .reduce(|a, b| a.union(b));
    let bones = rig
        .armature
        .bounds()
        .map(|b| object::transform_rect(object.transform, b));
    match (art, bones) {
        (Some(a), Some(b)) => a.union(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => object.bounds(),
    }
}


/// The sound cues on `layers`, in start order: what [`Scene::stage_cues`] and
/// [`Scene::open_symbol_cues`] read from their timelines.
fn cues_on(layers: &LayerStack) -> Vec<SoundCue> {
    let mut cues = Vec::new();
    for layer in layers.iter() {
        layer_cues(layer, &mut cues);
    }
    cues.sort_by_key(|c| c.start_frame);
    cues
}

/// The first cue (a streamed one first) on the layer of `layers` marked as the
/// main sound.
fn main_cue_on(layers: &LayerStack) -> Option<SoundCue> {
    let layer = layers.iter().find(|l| l.main_sound && !l.audio_guide)?;
    let mut cues = Vec::new();
    layer_cues(layer, &mut cues);
    cues.iter().find(|c| c.sync.follows_timeline()).or(cues.first()).cloned()
}

/// The sound cues on one layer, added to `cues`.
fn layer_cues(layer: &Layer, cues: &mut Vec<SoundCue>) {
    {
        // A hidden layer is still heard: hiding a layer hides *artwork*,
        // and an animator hides layers constantly while working. Losing
        // the soundtrack because a layer was hidden would be surprising in
        // exactly the way this whole design is trying to avoid.
        // A Master Audio guide layer is never heard.
        if layer.audio_guide {
            return;
        }
        let keyframes = layer.frames.keyframes();
        for (i, keyframe) in keyframes.iter().enumerate() {
            let Some(sound) = keyframe.sound else {
                continue;
            };
            if sound.sync == SoundSync::Stop {
                continue;
            }
            // A stream is tied to the timeline, so it lasts only as long as
            // its frames do: it stops at the next keyframe on this layer —
            // which is how a blank keyframe cuts it short — or at the end of
            // the layer's span. An event or start sound runs on its own
            // clock once triggered and ignores this.
            let end_frame = (sound.sync == SoundSync::Stream).then(|| {
                keyframes
                    .get(i + 1)
                    .map(|next| next.start)
                    .unwrap_or_else(|| layer.frames.length())
            });
            cues.push(SoundCue {
                sound: sound.sound,
                start_frame: keyframe.start,
                end_frame,
                trim_start: sound.trim_start,
                trim_end: sound.trim_end,
                volume: sound.volume,
                sync: sound.sync,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// User 2026-12-21: inside an eye opened in a head opened in a character,
    /// the levels around the eye are the character and the head, each where it
    /// sits and on the frame it was on when the next level was entered.
    #[test]
    fn the_levels_around_an_open_symbol_are_the_ones_it_was_opened_through() {
        let mut scene = Scene::default();
        let character = scene.add_symbol("character", SymbolKind::Graphic, None);
        let head = scene.add_symbol("head", SymbolKind::Graphic, None);
        let eye = scene.add_symbol("eye", SymbolKind::Graphic, None);
        let origin = |n: u64| Some(EditOrigin { layer: LayerId(n), keyframe_start: 0, object: ObjectId(n) });
        assert!(scene.enclosing_levels().is_empty());
        let a = Affine::translate((100.0, 0.0));
        let b = Affine::translate((0.0, 50.0));
        scene.enter_symbol_in_place_from(character, a, origin(1));
        scene.set_edit_shot(12, 0.0);
        assert!(scene.enclosing_levels().is_empty(), "one level open: only the stage is around it");
        scene.enter_symbol_in_place_from(head, b, origin(2));
        scene.set_edit_shot(3, 0.0);
        scene.enter_symbol_in_place_from(eye, Affine::IDENTITY, origin(3));
        scene.set_edit_shot(7, 0.0);
        assert_eq!(scene.enclosing_levels(), vec![(character, a, 3), (head, a * b, 7)]);
        // The stage's shot stays the one the outermost level was opened on.
        assert_eq!(scene.context_frame(0), 12);
        scene.exit_symbol();
        assert_eq!(scene.enclosing_levels(), vec![(character, a, 3)]);
        // Opened from the Library: nothing outside stands around it.
        scene.enter_symbol_in_place_from(eye, Affine::IDENTITY, None);
        assert!(scene.enclosing_levels().is_empty());
        scene.edit_document();
        assert!(scene.enclosing_levels().is_empty());
    }
    use buzz_geom::{BezPath, Point, Shape as _};
    use kurbo::Rect as KRect;

    /// **A layer hidden inside a symbol is hidden only there** (user
    /// 2026-11-17): the eye clicked while the symbol is open hides the layer
    /// from that timeline — not drawn, not selectable — while the symbol's
    /// instances still draw it; one click shows it again, and on the stage
    /// the eye hides a layer everywhere, as before.
    #[test]
    fn a_layer_hidden_in_a_symbol_still_shows_outside_it() {
        let mut layer = crate::Layer::new(LayerId(1), "Box", LayerKind::Normal);
        layer.set_shown(false, true);
        assert!(layer.visible && layer.edit_hidden && !layer.shown(), "hidden for editing only");
        layer.set_shown(true, true);
        assert!(layer.visible && !layer.edit_hidden && layer.shown());
        layer.set_shown(false, false);
        assert!(!layer.visible && !layer.shown(), "on the stage it hides the layer");
        layer.visible = false; // hidden the old way, inside a symbol
        layer.set_shown(true, true);
        assert!(layer.shown(), "one click brings it back");

        let mut stack = crate::LayerStack::new();
        let mut door = crate::Layer::new(LayerId(2), "Door", LayerKind::Normal);
        door.frames.set_objects(0, vec![std::sync::Arc::new(crate::Object::shape(ObjectId(7), crate::ShapeData::filled(KRect::new(0.0, 0.0, 5.0, 5.0).to_path(0.1), peniko::Color::BLACK)))]);
        let mut shelf = door.clone();
        shelf.id = LayerId(3);
        shelf.name = "Shelf".into();
        shelf.set_shown(false, true);
        stack.insert(0, door);
        stack.insert(1, shelf);
        let ids = |v: Vec<&std::sync::Arc<crate::Layer>>| v.iter().map(|l| l.id).collect::<Vec<_>>();
        assert_eq!(ids(stack.drawable_at(0).collect()).len(), 2, "an instance of the symbol draws both");
        assert_eq!(ids(stack.drawable_while_editing(0, false)), vec![LayerId(2)], "the open symbol shows only the door");
        assert_eq!(stack.selectable().map(|l| l.id).collect::<Vec<_>>(), vec![LayerId(2)], "and only the door can be picked");
        assert!(stack.hittable_from_outside().any(|l| l.id == LayerId(3)), "from outside, the shelf is clicked like the rest");
    }

    /// **Auto Depth** (user 2026-11-17): names pick the band, order spaces
    /// the layers inside it (higher nearer), a character's folder moves as
    /// one with what is filed in it, and running it again changes nothing.
    #[test]
    fn auto_depth_bands_layers_by_name_and_spaces_them_by_order() {
        assert_eq!(depth_band_of("BG2"), Some(DepthBand::Far));
        assert_eq!(depth_band_of("Sky Day"), Some(DepthBand::Far));
        assert_eq!(depth_band_of("fg_1"), Some(DepthBand::Near));
        assert_eq!(depth_band_of("Trees"), Some(DepthBand::Mid));
        assert_eq!(depth_band_of("Raju"), None);
        assert_eq!(depth_band_of("Background trees"), Some(DepthBand::Far), "far wins over mid");

        let mut scene = Scene::default(); // "Layer 1": says nothing, so on the stage
        let sky = scene.add_stage_layer("Sky", LayerKind::Normal);
        let bg = scene.add_stage_layer("BG 2", LayerKind::Normal);
        let trees = scene.add_stage_layer("Trees", LayerKind::Normal);
        let raju = scene.add_stage_layer("Raju", LayerKind::Folder);
        scene.update_layer(raju, |l| l.cast_source = Some("Cast/Series/Raju".into()));
        let arm = scene.add_stage_layer("BG arm", LayerKind::Normal);
        scene.update_layer(arm, |l| l.parent = Some(raju));
        let fg = scene.add_stage_layer("FG", LayerKind::Normal);
        let focal = scene.camera().focal_distance;

        assert!(scene.apply_auto_depth());
        let depth = |scene: &Scene, id: LayerId| scene.stage_layers().get(id).unwrap().depth;
        assert!((depth(&scene, bg) - 0.25 * focal).abs() < 1e-6, "the higher background is the nearer of the two");
        assert!((depth(&scene, sky) - 0.35 * focal).abs() < 1e-6);
        assert!((depth(&scene, trees) - 0.15 * focal).abs() < 1e-6, "one midground layer sits mid-band");
        assert_eq!(depth(&scene, raju), 0.0, "a character stays on the stage");
        assert_eq!(depth(&scene, arm), 0.0, "and its parts with it, whatever they are called");
        assert!(depth(&scene, fg) < 0.0 && depth(&scene, fg) >= scene.camera().nearest_depth() * 0.5, "the foreground comes forward");
        let first = scene.stage_layers().iter().last().unwrap().id;
        assert_eq!(depth(&scene, first), 0.0);
        assert!(!scene.apply_auto_depth(), "already there: nothing moves");
    }

    /// F7.6: an armature whose part is an *instance* measures the symbol's
    /// real extent (placed by the part and the armature transforms), not the
    /// instance's placeholder box.
    #[test]
    fn an_armature_with_instance_parts_resolves_their_real_bounds() {
        let mut scene = Scene::default();
        let mut sym = Symbol::new(SymbolId(7), "shirt", SymbolKind::Graphic);
        let mut l = Layer::new(LayerId(70), "art", LayerKind::Normal);
        l.push_object_at(
            0,
            Arc::new(Object::shape(
                ObjectId(71),
                ShapeData::filled(Rect::new(0.0, 0.0, 200.0, 100.0).to_path(1e-9), Color::WHITE),
            )),
        );
        sym.layers.push_front(l);
        scene.library_mut().insert(sym);

        let mut arm = buzz_rig::Armature::new(Point::ZERO);
        arm.push(buzz_rig::Bone::new("spine", None, 10.0, 0.0));
        let mut data = ArmatureData::new(arm);
        let part = Object::instance_of(ObjectId(72), SymbolId(7))
            .with_transform(Affine::translate((50.0, 20.0)));
        data.bind_rigid(Arc::new(part), 0);
        let mut obj = Object::group(ObjectId(73), vec![]);
        obj.kind = ObjectKind::Armature(data);
        obj.transform = Affine::translate((1000.0, 0.0));

        let b = scene.resolved_bounds(&obj);
        assert!((b.x0 - 1000.0).abs() < 1e-6, "{b:?}"); // the bone starts at the origin
        assert!((b.x1 - 1250.0).abs() < 1e-6 && (b.y1 - 120.0).abs() < 1e-6, "{b:?}");
    }

    fn square(x: f64, y: f64, size: f64) -> BezPath {
        KRect::new(x, y, x + size, y + size).to_path(1e-9)
    }

    fn scene_with_shapes(n: u64) -> (Scene, LayerId) {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().unwrap().id;
        for i in 0..n {
            scene.add_shape(
                layer,
                ShapeData::filled(square(i as f64 * 20.0, 0.0, 10.0), Color::WHITE),
            );
        }
        (scene, layer)
    }

    /// The palette a character offers is every colour its parts wear, the most
    /// worn first, so a coat used all over sits above a one-off button.
    #[test]
    fn colours_used_counts_every_part_most_worn_first() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().unwrap().id;
        let coat = Color::from_rgb8(0x2E, 0x7D, 0x32);
        let button = Color::from_rgb8(0xC0, 0x30, 0x30);
        scene.add_shape(layer, ShapeData::filled(square(0.0, 0.0, 10.0), coat));
        scene.add_shape(layer, ShapeData::filled(square(20.0, 0.0, 10.0), coat));
        scene.add_shape(layer, ShapeData::filled(square(40.0, 0.0, 10.0), button));

        let palette = scene.colours_used();
        assert_eq!(
            palette.first().map(|(c, _)| *c),
            Some(coat),
            "most worn first"
        );
        assert_eq!(palette[0].1, 2, "the coat is on two parts");
        assert!(
            palette.iter().any(|(c, n)| *c == button && *n == 1),
            "the button is one part: {palette:?}"
        );
    }

    /// **Re-skin by matching a colour**: change the coat once and every part
    /// wearing it changes, while a different colour is left alone.
    #[test]
    fn recolour_matching_repaints_only_the_matched_colour() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().unwrap().id;
        let coat = Color::from_rgb8(0x2E, 0x7D, 0x32);
        let button = Color::from_rgb8(0xC0, 0x30, 0x30);
        let new_coat = Color::from_rgb8(0x15, 0x3E, 0x8A);
        scene.add_shape(layer, ShapeData::filled(square(0.0, 0.0, 10.0), coat));
        scene.add_shape(layer, ShapeData::filled(square(20.0, 0.0, 10.0), coat));
        scene.add_shape(layer, ShapeData::filled(square(40.0, 0.0, 10.0), button));

        let painted = scene.recolour_matching(coat, new_coat);
        assert_eq!(painted, 2, "both coat parts were repainted");

        let palette = scene.colours_used();
        assert!(
            palette.iter().any(|(c, n)| *c == new_coat && *n == 2),
            "the coat is now the new colour, on both parts: {palette:?}"
        );
        assert!(
            palette.iter().all(|(c, _)| *c != coat),
            "no part still wears the old coat: {palette:?}"
        );
        assert!(
            palette.iter().any(|(c, n)| *c == button && *n == 1),
            "the button was left alone: {palette:?}"
        );
    }

    /// A colour nothing wears changes nothing, and repainting to the same
    /// colour is a no-op — neither should report a phantom repaint.
    #[test]
    fn recolour_matching_a_missing_or_identical_colour_does_nothing() {
        let (mut scene, _) = scene_with_shapes(3);
        let absent = Color::from_rgb8(0x01, 0x02, 0x03);
        assert_eq!(scene.recolour_matching(absent, Color::BLACK), 0);
        assert_eq!(
            scene.recolour_matching(Color::WHITE, Color::WHITE),
            0,
            "repainting white to white is a no-op"
        );
    }

    /// **Pulling the camera in must not push a layer out of the picture.**
    ///
    /// A layer's depth is measured from the focal plane, so what counts as "in
    /// front of the lens" moves when the lens does. Both depth controls bound a
    /// *drag* against the focal distance of the moment — and then the camera
    /// depth is its own slider, from 6000 down to 200, with nothing to say that
    /// the layer parked at −5700 is now four thousand units behind the camera.
    /// `depth_scale` answers `None` there, correctly, and the layer stops being
    /// drawn: artwork vanishing off the stage with nothing on screen having
    /// touched it.
    #[test]
    fn pulling_the_camera_in_keeps_every_layer_in_front_of_it() {
        let mut scene = Scene::default();
        let near = scene.add_layer("Near", LayerKind::Normal);
        let far = scene.add_layer("Far", LayerKind::Normal);

        scene.set_focal_distance(6000.0);
        scene.update_layer(near, |l| l.depth = -5700.0);
        scene.update_layer(far, |l| l.depth = 3000.0);
        assert!(
            scene.camera().depth_scale(-5700.0).is_some(),
            "the fixture must start visible"
        );

        scene.set_focal_distance(200.0);

        for layer in scene.layers().iter() {
            assert!(
                scene.camera().depth_scale(layer.depth).is_some(),
                "{:?} at depth {} fell behind a 200-unit lens",
                layer.name,
                layer.depth
            );
        }
        // The near layer is carried in rather than flattened onto the stage:
        // it was in front, and it stays in front.
        let depth = scene.layers().iter().find(|l| l.id == near).unwrap().depth;
        assert!(depth < 0.0, "it must stay in front of the stage, not on it");
        // The far layer never threatened anything and must not have moved.
        let depth = scene.layers().iter().find(|l| l.id == far).unwrap().depth;
        assert_eq!(depth, 3000.0, "a layer behind the stage is never in danger");
    }

    /// A focal distance that is not a distance must be refused rather than
    /// flattening every layer onto the stage.
    #[test]
    fn a_nonsense_focal_distance_moves_nothing() {
        let mut scene = Scene::default();
        let layer = scene.add_layer("Near", LayerKind::Normal);
        scene.set_focal_distance(4000.0);
        scene.update_layer(layer, |l| l.depth = -3000.0);

        for bad in [f64::NAN, f64::INFINITY, 0.0, -100.0] {
            scene.set_focal_distance(bad);
            assert_eq!(scene.camera().focal_distance, 4000.0, "for {bad}");
            let depth = scene.layers().iter().find(|l| l.id == layer).unwrap().depth;
            assert_eq!(depth, -3000.0, "for {bad}");
        }
    }

    /// Cloning a scene must be a pointer copy of the library, and editing one
    /// **A movie clip switched to a graphic plays.** The flame inside a lamp
    /// was a movie clip and held its first frame; as a graphic the same
    /// instance loops with the timeline it sits in, and switching back holds
    /// it again — the instance's own settings untouched either way.
    #[test]
    fn changing_a_symbols_type_changes_how_its_instances_play() {
        let mut scene = Scene::default();
        let flame = scene.add_symbol("Flame", SymbolKind::MovieClip, None);
        let instance = SymbolInstance::new(flame);
        let kind = |s: &Scene| s.library().get(flame).unwrap().kind;
        assert_eq!(instance.resolve_frame(kind(&scene), 7, 30), 0, "a movie clip holds frame 1");

        let revision = scene.revision();
        assert!(scene.set_symbol_kind(flame, SymbolKind::Graphic));
        assert!(scene.revision() > revision, "an undoable edit");
        assert_eq!(instance.resolve_frame(kind(&scene), 7, 30), 7, "a graphic follows the timeline");
        assert_eq!(instance.resolve_frame(kind(&scene), 37, 30), 7, "and loops");

        assert!(!scene.set_symbol_kind(flame, SymbolKind::Graphic), "already a graphic");
        assert!(scene.set_symbol_kind(flame, SymbolKind::MovieClip));
        assert_eq!(instance.resolve_frame(kind(&scene), 7, 30), 0);
    }

    /// symbol must change **only that symbol's** `Arc` address — the invariant
    /// the thumbnail and lighting caches key on. This is the correctness pin for
    /// the Arc-wrapped library maps (plan item 1.5).
    #[test]
    fn editing_one_symbol_leaves_the_others_pointer_identical() {
        let mut scene = Scene::default();
        let a = scene.add_symbol("a", SymbolKind::Graphic, None);
        let b = scene.add_symbol("b", SymbolKind::Graphic, None);
        let c = scene.add_symbol("c", SymbolKind::Graphic, None);

        // A snapshot, exactly as Document::edit takes for undo.
        let snapshot = scene.clone();
        let ptr = |s: &Scene, id: SymbolId| Arc::as_ptr(s.library().get(id).unwrap());

        // Edit only b.
        scene.library_mut().update(b, |s| s.name = "renamed".into());

        // b's address changed; a and c did not, in either the live scene or the
        // snapshot — the snapshot is entirely untouched.
        assert_ne!(ptr(&scene, b), ptr(&snapshot, b), "b should have forked");
        assert_eq!(ptr(&scene, a), ptr(&snapshot, a), "a must not fork");
        assert_eq!(ptr(&scene, c), ptr(&snapshot, c), "c must not fork");
        assert_eq!(snapshot.library().get(b).unwrap().name, "b", "undo intact");
    }

    /// Cloning a big library is cheap — a handful of pointer copies, not one
    /// allocation per symbol. Guards against a regression to inline maps.
    #[test]
    fn cloning_a_large_library_is_cheap() {
        let mut scene = Scene::default();
        for i in 0..5_000 {
            scene.add_symbol(format!("sym{i}"), SymbolKind::Graphic, None);
        }
        let start = std::time::Instant::now();
        for _ in 0..100 {
            let c = scene.clone();
            std::hint::black_box(&c);
        }
        let per = start.elapsed() / 100;
        // Generous even for a debug build: an inline BTreeMap clone of 5k
        // symbols is milliseconds; a pointer copy is sub-microsecond.
        assert!(
            per < std::time::Duration::from_micros(200),
            "cloning a 5k-symbol scene took {per:?} — the library is not pointer-shared"
        );
    }

    /// **The reported hang: opening a big, deeply nested symbol.**
    ///
    /// Measuring a symbol's extent used to recurse into the library afresh,
    /// re-measuring a shared child once per place it appeared — time
    /// exponential in the nesting depth. A dozen levels that each place a
    /// handful of the level below is millions of measurements, and
    /// [`Scene::symbol_bounds`] (reached on opening a symbol, and when drawing
    /// its Library thumbnail) froze the window. The memoised table measures
    /// each symbol once, so this is linear in the library and returns at once.
    #[test]
    fn measuring_a_deeply_nested_symbol_is_not_exponential() {
        let mut scene = Scene::default();

        let first_layer = |scene: &Scene, sym: SymbolId| {
            scene
                .library()
                .get(sym)
                .unwrap()
                .layers
                .iter()
                .next()
                .unwrap()
                .id
        };

        // A leaf with a real 10-unit shape, so the extent is non-degenerate.
        let leaf = scene.add_symbol("leaf", SymbolKind::Graphic, None);
        let leaf_layer = first_layer(&scene, leaf);
        scene.library_mut().update(leaf, |s| {
            s.layers.update(leaf_layer, |l| {
                l.frames.push_object(
                    0,
                    Arc::new(Object::shape(
                        ObjectId(1),
                        ShapeData::filled(square(0.0, 0.0, 10.0), Color::WHITE),
                    )),
                );
            });
        });

        // Twelve levels, each placing FOUR instances of the level below — the
        // shared child a naive measure would re-walk 4^12 ≈ 16 million times.
        const LEVELS: usize = 12;
        const FANOUT: usize = 4;
        let mut child = leaf;
        let mut oid = 100u64;
        for level in 0..LEVELS {
            let sym = scene.add_symbol(format!("level{level}"), SymbolKind::Graphic, None);
            let layer = first_layer(&scene, sym);
            let placements: Vec<Object> = (0..FANOUT)
                .map(|k| {
                    oid += 1;
                    Object::instance_of(ObjectId(oid), child)
                        .with_transform(Affine::translate((k as f64 * 20.0, 0.0)))
                })
                .collect();
            scene.library_mut().update(sym, |s| {
                s.layers.update(layer, |l| {
                    for object in &placements {
                        l.frames.push_object(0, Arc::new(object.clone()));
                    }
                });
            });
            child = sym;
        }
        let top = child;

        let start = std::time::Instant::now();
        let bounds = scene.symbol_bounds(top);
        let elapsed = start.elapsed();

        let bounds = bounds.expect("a nested symbol has a real extent");
        assert!(
            bounds.width() > 10.0 && bounds.height() >= 10.0,
            "the extent must cover the placed leaves, got {bounds:?}"
        );
        assert!(
            elapsed < std::time::Duration::from_millis(200),
            "measuring a 12-deep, 4-wide symbol took {elapsed:?} — the recursion is exponential again"
        );
    }

    #[test]
    fn a_new_document_matches_animates_defaults() {
        let scene = Scene::default();
        assert_eq!(scene.stage().size, Size::new(550.0, 400.0));
        assert_eq!(scene.stage().frame_rate, 24.0);
        assert_eq!(scene.layers().len(), 1, "Animate starts with one layer");
        assert_eq!(scene.layers().iter().next().unwrap().name, "Layer_1");
    }

    #[test]
    fn every_edit_bumps_the_revision() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().unwrap().id;

        let r0 = scene.revision();
        scene.add_shape(
            layer,
            ShapeData::filled(square(0.0, 0.0, 10.0), Color::WHITE),
        );
        let r1 = scene.revision();
        assert!(r1 > r0);

        scene.update_layer(layer, |l| l.name = "renamed".into());
        assert!(scene.revision() > r1);
    }

    #[test]
    fn a_failed_edit_does_not_bump_the_revision() {
        let mut scene = Scene::default();
        let before = scene.revision();
        assert!(!scene.update_layer(LayerId(9999), |l| l.name = "nope".into()));
        assert_eq!(scene.revision(), before);
        assert!(scene.remove_layer(LayerId(9999)).is_none());
        assert_eq!(scene.revision(), before);
    }

    #[test]
    fn ids_are_unique_across_layers_and_objects() {
        let (mut scene, layer) = scene_with_shapes(5);
        let extra = scene.add_layer("Another", LayerKind::Normal);
        let shape = scene
            .add_shape(
                extra,
                ShapeData::filled(square(0.0, 0.0, 5.0), Color::WHITE),
            )
            .unwrap();

        assert_ne!(layer.0, extra.0);
        assert!(scene.find_object(shape).is_some());
    }

    /// Importers assign their own ids; the allocator must not later reuse them.
    #[test]
    fn imported_ids_are_reserved() {
        let mut scene = Scene::empty();
        let layer = scene.add_layer("L", LayerKind::Normal);

        let imported = Object::shape(
            ObjectId(5000),
            ShapeData::filled(square(0.0, 0.0, 10.0), Color::WHITE),
        );
        scene.add_object(layer, imported).unwrap();

        let fresh = scene.next_object_id();
        assert!(
            fresh.0 > 5000,
            "a new id ({}) must not collide with an imported one",
            fresh.0
        );
    }

    /// The property the whole architecture depends on.
    #[test]
    fn a_snapshot_is_unaffected_by_later_edits() {
        let (mut scene, layer) = scene_with_shapes(10);
        let snapshot = scene.clone();
        let before = snapshot.shape_count();

        scene.add_shape(
            layer,
            ShapeData::filled(square(999.0, 0.0, 10.0), Color::WHITE),
        );
        scene.update_layer(layer, |l| l.name = "changed".into());

        assert_eq!(snapshot.shape_count(), before, "the snapshot changed");
        assert_eq!(scene.shape_count(), before + 1);
        assert_eq!(snapshot.layers().get(layer).unwrap().name, "Layer_1");
        assert!(snapshot.revision() < scene.revision());
    }

    /// Undo as snapshot swapping, which is the point of the design.
    #[test]
    fn undo_is_just_restoring_an_earlier_snapshot() {
        let (mut scene, layer) = scene_with_shapes(3);
        let history: Vec<Scene> = (0..4)
            .map(|i| {
                let snap = scene.clone();
                scene.add_shape(
                    layer,
                    ShapeData::filled(square(i as f64, 100.0, 5.0), Color::WHITE),
                );
                snap
            })
            .collect();

        assert_eq!(scene.shape_count(), 7);
        let restored = history[0].clone();
        assert_eq!(restored.shape_count(), 3, "undo should return to 3 shapes");
        // And the later snapshots are still intact and distinct.
        assert_eq!(history[2].shape_count(), 5);
    }

    /// Snapshotting is `O(1)`, not `O(objects)`.
    ///
    /// Cloning a `Scene` clones the single `Arc` wrapping the layer list, so
    /// nothing per-object happens at all — the individual object refcounts are
    /// untouched. Copy-on-write only descends into a layer, and then into an
    /// object, at the moment one is actually edited.
    #[test]
    fn cloning_a_scene_shares_structure_wholesale() {
        let (scene, layer) = scene_with_shapes(50);
        let object = Arc::clone(
            scene
                .layers()
                .get(layer)
                .unwrap()
                .objects_at(0)
                .first()
                .unwrap(),
        );
        let before = Arc::strong_count(&object);

        let clones: Vec<Scene> = (0..20).map(|_| scene.clone()).collect();

        assert_eq!(
            Arc::strong_count(&object),
            before,
            "snapshotting should not touch per-object refcounts at all"
        );
        assert_eq!(clones.len(), 20);
        assert_eq!(clones[0].shape_count(), 50);
    }

    /// ...and copy-on-write descends only when an edit forces it.
    #[test]
    fn editing_a_snapshot_forks_only_the_touched_layer() {
        let (mut scene, layer) = scene_with_shapes(50);
        let snapshot = scene.clone();

        let layer_before = Arc::as_ptr(snapshot.layers().get(layer).unwrap());
        scene.update_layer(layer, |l| l.name = "edited".into());
        let layer_after = Arc::as_ptr(scene.layers().get(layer).unwrap());

        assert_ne!(
            layer_before, layer_after,
            "the edited layer should have been forked"
        );
        assert_eq!(
            Arc::as_ptr(snapshot.layers().get(layer).unwrap()),
            layer_before,
            "the snapshot must still point at the original layer"
        );
    }

    /// Editing one object must leave its neighbours as the same allocations.
    #[test]
    fn an_edit_touches_only_what_changed() {
        let (mut scene, layer) = scene_with_shapes(20);
        let untouched_before = Arc::as_ptr(
            scene
                .layers()
                .get(layer)
                .unwrap()
                .objects_at(0)
                .last()
                .unwrap(),
        );

        scene.update_layer(layer, |l| {
            let objects = l.frames.objects_at_mut(0).expect("frame 0 exists");
            let first = Arc::make_mut(&mut objects[0]);
            first.transform = Affine::translate((5.0, 5.0));
        });

        let untouched_after = Arc::as_ptr(
            scene
                .layers()
                .get(layer)
                .unwrap()
                .objects_at(0)
                .last()
                .unwrap(),
        );
        assert_eq!(
            untouched_before, untouched_after,
            "an unrelated object was reallocated"
        );
    }

    #[test]
    fn snapshotting_a_large_scene_is_cheap() {
        let (scene, _) = scene_with_shapes(20_000);

        let start = std::time::Instant::now();
        let snapshots: Vec<Scene> = (0..100).map(|_| scene.clone()).collect();
        let elapsed = start.elapsed();

        assert_eq!(snapshots.len(), 100);
        // 100 snapshots of a 20k-object scene. Generous, to catch an accidental
        // deep copy rather than to police small drift.
        assert!(
            elapsed.as_millis() < 500,
            "100 snapshots of 20k objects took {elapsed:?}; \
             cloning is probably deep-copying"
        );
    }

    #[test]
    fn hidden_layers_and_objects_are_excluded_from_rendering() {
        let mut scene = Scene::empty();
        let visible = scene.add_layer("Visible", LayerKind::Normal);
        let hidden = scene.add_layer("Hidden", LayerKind::Normal);

        scene.add_shape(
            visible,
            ShapeData::filled(square(0.0, 0.0, 10.0), Color::WHITE),
        );
        let ghost = scene
            .add_shape(
                hidden,
                ShapeData::filled(square(50.0, 0.0, 10.0), Color::WHITE),
            )
            .unwrap();
        scene.update_layer(hidden, |l| l.visible = false);

        assert_eq!(scene.flatten_for_render().len(), 1);
        assert!(
            !scene.index_entries().iter().any(|e| e.object == ghost),
            "a hidden layer's objects must not be indexed"
        );
    }

    /// Several layers moved at once land together, a folder with all it holds,
    /// and a folder never goes into itself.
    #[test]
    fn several_layers_move_together_and_folders_carry_what_they_hold() {
        let mut scene = Scene::empty();
        let c = scene.add_layer("c", LayerKind::Normal);
        let inner = scene.add_layer("inner", LayerKind::Folder);
        let b = scene.add_layer("b", LayerKind::Normal);
        let a = scene.add_layer("a", LayerKind::Normal);
        let outer = scene.add_layer("outer", LayerKind::Folder);
        let order = |s: &Scene| s.layers().iter().map(|l| l.id).collect::<Vec<_>>();
        let parent = |s: &Scene, id| s.layers().get(id).unwrap().parent;
        assert!(scene.move_layers_to(&[c], scene.layer_index(inner).unwrap() + 1, Some(inner)));
        // Given in any order, with the layer filed in one of them named too.
        let into = scene.layer_index(outer).unwrap() + 1;
        assert!(scene.move_layers_to(&[c, inner, a], into, Some(outer)));
        assert_eq!(order(&scene), [outer, a, inner, c, b]);
        assert_eq!([a, inner, c, b].map(|l| parent(&scene, l)), [Some(outer), Some(outer), Some(inner), None]);
        // The outer folder dropped in the inner one stays; what can go, goes.
        let into = scene.layer_index(inner).unwrap() + 1;
        assert!(scene.move_layers_to(&[outer, b], into, Some(inner)));
        assert_eq!((parent(&scene, outer), parent(&scene, b)), (None, Some(inner)));
        assert_eq!(order(&scene), [outer, a, inner, b, c]);
        assert!(!scene.move_layers_to(&[outer], into, Some(inner)));
    }

    #[test]
    fn folders_contribute_no_artwork_to_the_render() {
        let mut scene = Scene::empty();
        let folder = scene.add_layer("Folder", LayerKind::Folder);
        // Even if something were somehow attached to a folder.
        scene.add_shape(
            folder,
            ShapeData::filled(square(0.0, 0.0, 10.0), Color::WHITE),
        );
        assert!(scene.flatten_for_render().is_empty());
    }

    #[test]
    fn index_depth_increases_towards_the_front() {
        let mut scene = Scene::empty();
        let back = scene.add_layer("Back", LayerKind::Normal);
        let front = scene.add_layer("Front", LayerKind::Normal);

        let back_shape = scene
            .add_shape(
                back,
                ShapeData::filled(square(0.0, 0.0, 10.0), Color::WHITE),
            )
            .unwrap();
        let front_shape = scene
            .add_shape(
                front,
                ShapeData::filled(square(0.0, 0.0, 10.0), Color::WHITE),
            )
            .unwrap();

        let entries = scene.index_entries();
        let depth_of = |id: ObjectId| entries.iter().find(|e| e.object == id).unwrap().depth;
        assert!(
            depth_of(front_shape) > depth_of(back_shape),
            "the layer above must index at a greater depth"
        );
    }

    #[test]
    fn the_index_matches_the_snapshot_revision() {
        let (mut scene, layer) = scene_with_shapes(10);
        let index = scene.build_index();
        assert!(index.is_current_for(scene.revision()));

        scene.add_shape(
            layer,
            ShapeData::filled(square(0.0, 500.0, 10.0), Color::WHITE),
        );
        assert!(
            !index.is_current_for(scene.revision()),
            "the index should now report itself stale"
        );
    }

    /// The index must be buildable off the UI thread from a snapshot, with no
    /// locking and no coordination. That is the whole reason the document model
    /// is immutable.
    #[test]
    fn an_index_can_be_rebuilt_on_another_thread_while_editing_continues() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Scene>();
        assert_send_sync::<SpatialIndex>();

        let (mut scene, layer) = scene_with_shapes(5_000);
        let snapshot = scene.clone();
        let snapshot_revision = snapshot.revision();

        // Hand the snapshot to a worker...
        let worker = std::thread::spawn(move || snapshot.build_index());

        // ...and keep editing the document meanwhile.
        for i in 0..100 {
            scene.add_shape(
                layer,
                ShapeData::filled(square(i as f64, 900.0, 4.0), Color::WHITE),
            );
        }

        let index = worker.join().expect("index build panicked");

        assert_eq!(index.len(), 5_000, "the index describes the snapshot");
        assert!(index.is_current_for(snapshot_revision));
        assert!(
            !index.is_current_for(scene.revision()),
            "concurrent edits should leave the index detectably stale"
        );
        assert_eq!(scene.shape_count(), 5_100);
    }

    #[test]
    fn index_queries_find_the_right_objects() {
        let (scene, _) = scene_with_shapes(200);
        let index = scene.build_index();
        assert_eq!(index.len(), 200);

        let hits = index.query_point(Point::new(45.0, 5.0));
        assert_eq!(hits.len(), 1, "expected exactly one shape at x=45");
    }

    #[test]
    fn removing_an_object_finds_it_on_any_layer() {
        let mut scene = Scene::empty();
        let a = scene.add_layer("A", LayerKind::Normal);
        let b = scene.add_layer("B", LayerKind::Normal);
        scene.add_shape(a, ShapeData::filled(square(0.0, 0.0, 10.0), Color::WHITE));
        let target = scene
            .add_shape(b, ShapeData::filled(square(20.0, 0.0, 10.0), Color::WHITE))
            .unwrap();

        assert!(scene.remove_object(target).is_some());
        assert!(scene.find_object(target).is_none());
        assert_eq!(scene.shape_count(), 1);
        assert!(
            scene.remove_object(target).is_none(),
            "removing twice is a no-op"
        );
    }

    #[test]
    fn fit_bounds_always_includes_the_stage() {
        let scene = Scene::default();
        assert_eq!(scene.fit_bounds(), scene.stage().stage_rect());

        let (mut scene, layer) = scene_with_shapes(0);
        scene.add_shape(
            layer,
            ShapeData::filled(square(-500.0, -500.0, 10.0), Color::WHITE),
        );
        let fit = scene.fit_bounds();
        assert!(fit.x0 <= -500.0, "pasteboard artwork should be included");
        assert!(
            fit.x1 >= scene.stage().size.width,
            "the stage should still be included"
        );
    }

    /// **A document knows whether it moves**, which is how the Assets and
    /// Library panels tell animated work from a still. A single keyframe, however
    /// long it is held, is a still; a second keyframe, a camera move or a movie
    /// clip is animation.
    #[test]
    fn a_document_knows_when_it_moves() {
        // A fresh document is a single still.
        assert!(!Scene::default().is_animated());

        // A second keyframe on the main timeline is movement.
        let mut moved = Scene::default();
        let layer = moved.layers().iter().next().unwrap().id;
        moved.update_layer(layer, |l| {
            l.frames.insert_frame(20);
            l.frames.insert_keyframe(10);
        });
        assert!(moved.is_animated(), "a second keyframe is movement");

        // A movie-clip symbol is animated even with a bare main timeline.
        let mut clip = Scene::default();
        clip.add_symbol("Loop", SymbolKind::MovieClip, None);
        assert!(clip.is_animated(), "a movie clip is animated");
    }

    /// The Properties panel edits an instance by id, so the edit has to reach
    /// the object wherever on the layer it lives — not only under the playhead.
    #[test]
    fn update_object_reaches_an_object_on_any_keyframe() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().unwrap().id;
        let symbol = scene.add_symbol("Hero", SymbolKind::Graphic, None);

        // Put the instance on a later keyframe, away from frame 0.
        scene.update_layer(layer, |l| {
            l.frames.insert_frame(20);
            l.frames.insert_keyframe(10);
        });
        let id = scene
            .add_instance_at(layer, 10, symbol, Affine::IDENTITY)
            .expect("the instance is placed");

        let before = scene.revision();
        assert!(scene.update_object(id, |o| {
            if let ObjectKind::Instance(i) = &mut o.kind {
                i.first_frame = 3;
                i.loop_mode = LoopMode::PlayOnce;
            }
        }));
        assert!(scene.revision() > before, "an edit must bump the revision");

        let (_, object) = scene.find_object(id).expect("still there");
        let instance = object.instance().expect("still an instance");
        assert_eq!(instance.first_frame, 3);
        assert_eq!(instance.loop_mode, LoopMode::PlayOnce);
    }

    /// Layer colours exist to tell layers apart, so two layers in one document
    /// must not share one until the palette genuinely runs out. Indexing by id
    /// broke this: ids are shared with objects, so a document with seven
    /// shapes per layer strode the ids by eight and gave every layer the same
    /// colour.
    #[test]
    fn layers_get_distinct_colours_even_when_objects_consume_ids() {
        let mut scene = Scene::default();

        for _ in 0..5 {
            let layer = scene.layers().iter().next().unwrap().id;
            // Seven shapes, which is what strode the ids by eight.
            for i in 0..7 {
                scene.add_shape(
                    layer,
                    ShapeData::filled(square(i as f64, 0.0, 5.0), Color::WHITE),
                );
            }
            scene.add_layer("Another", LayerKind::Normal);
        }

        let colours: Vec<[u8; 4]> = scene
            .layers()
            .iter()
            .map(|l| l.color.to_rgba8().to_u8_array())
            .collect();
        let distinct: std::collections::BTreeSet<_> = colours.iter().collect();

        assert_eq!(
            distinct.len(),
            colours.len(),
            "every layer should have its own colour, got {colours:?}"
        );
    }

    /// A no-op must stay a no-op: bumping for an object that does not exist
    /// would invalidate the spatial index and mark the document dirty for
    /// nothing.
    #[test]
    fn update_object_on_a_missing_object_changes_nothing() {
        let (mut scene, _) = scene_with_shapes(3);
        let before = scene.revision();

        assert!(!scene.update_object(ObjectId(9999), |o| o.visible = false));
        assert_eq!(scene.revision(), before);
    }

    /// **The defect `update_object_at` exists for.** F6 duplicates a keyframe
    /// by cloning the `Arc` around its objects, so one id appears on several
    /// keyframes. Editing "the object" without saying *when* changed the
    /// earliest keyframe — so posing a rig or dragging a shape on frame 12
    /// silently damaged frame 0 and appeared to do nothing.
    #[test]
    fn editing_an_object_lands_on_the_keyframe_the_playhead_is_in() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().expect("a layer").id;
        let id = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a shape");

        // Extend the span, then duplicate the keyframe at frame 10.
        scene.update_layer(layer, |l| {
            for _ in 0..10 {
                l.frames.insert_frame(0);
            }
            l.frames.insert_keyframe(10);
        });

        assert!(scene.update_object_at(10, id, |o| {
            o.transform = Affine::translate((100.0, 0.0));
        }));

        let at = |frame: u32| {
            scene
                .layers()
                .iter()
                .flat_map(|l| l.objects_at(frame).iter())
                .find(|o| o.id == id)
                .map(|o| o.transform.translation().x)
                .expect("the shape")
        };

        assert_eq!(at(10), 100.0, "the edited frame did not change");
        assert_eq!(at(0), 0.0, "frame 0 was changed instead");
    }

    /// **The length of the shot.** F5 adds a frame to one layer; this is the
    /// document's own length, and every layer follows it.
    #[test]
    fn setting_the_length_extends_every_layer() {
        let mut scene = Scene::default();
        let a = scene.layers().iter().next().expect("a layer").id;
        let b = scene.add_layer("Second", LayerKind::Normal);
        scene.update_layer(b, |l| {
            l.frames.insert_frame(29);
        });
        assert_eq!(scene.frame_count(), 30, "the longest layer decides");

        assert!(scene.set_frame_count(48));

        assert_eq!(scene.frame_count(), 48);
        for id in [a, b] {
            assert_eq!(
                scene.layers().get(id).unwrap().frames.length(),
                48,
                "every layer should run the length of the document"
            );
        }
    }

    /// Trimming takes frames off the end, including of the layers that were
    /// longer than the new length.
    #[test]
    fn setting_a_shorter_length_trims_every_layer() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().expect("a layer").id;
        scene.update_layer(layer, |l| {
            l.frames.insert_frame(99);
        });
        assert_eq!(scene.frame_count(), 100);

        assert!(scene.set_frame_count(24));
        assert_eq!(scene.frame_count(), 24);
        assert_eq!(scene.layers().get(layer).unwrap().frames.length(), 24);
    }

    /// Artwork on frame 0 survives being trimmed to a single frame: a document
    /// always has one frame, and it is the drawing.
    #[test]
    fn trimming_to_one_frame_keeps_the_drawing() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().expect("a layer").id;
        scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a shape");
        scene.update_layer(layer, |l| {
            l.frames.insert_frame(40);
        });

        scene.set_frame_count(1);

        assert_eq!(scene.frame_count(), 1);
        assert_eq!(scene.layers().get(layer).unwrap().objects_at(0).len(), 1);
    }

    /// Asking for the length it already has changes nothing at all \u2014 so a
    /// drag that has not moved does not fill the undo history.
    #[test]
    fn setting_the_length_it_already_has_does_nothing() {
        let mut scene = Scene::default();
        let before = scene.revision();
        assert!(!scene.set_frame_count(scene.frame_count()));
        assert_eq!(scene.revision(), before);
    }

    /// Absurd numbers are brought into range rather than allocating a timeline
    /// nobody asked for.
    #[test]
    fn the_length_is_bounded() {
        let mut scene = Scene::default();
        scene.set_frame_count(0);
        assert_eq!(scene.frame_count(), 1, "a document has at least one frame");

        scene.set_frame_count(u32::MAX);
        assert!(scene.frame_count() <= 16_000, "{}", scene.frame_count());
    }

    /// The transformation point defaults to the centre of the artwork, which
    /// is what everything did before there was one.
    #[test]
    fn an_untouched_object_turns_about_its_centre() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().expect("a layer").id;
        let id = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 100.0, 50.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a shape");

        let (_, object) = scene.find_object(id).expect("the object");
        assert_eq!(scene.pivot_of(object), Point::new(50.0, 25.0));
        assert_eq!(scene.pivot_local_of(object), Point::new(50.0, 25.0));
    }

    /// **Put on the artwork, and it stays there.** Stored in the object's own
    /// coordinates, so moving or scaling the object carries the point with it
    /// rather than leaving it behind in the document.
    #[test]
    fn a_transformation_point_travels_with_the_artwork() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().expect("a layer").id;
        let id = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 100.0, 50.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a shape");

        // On the left-hand edge: a hinge.
        assert!(scene.set_pivot_at(0, id, Point::new(0.0, 25.0)));
        scene.update_object_at(0, id, |o| {
            o.transform = Affine::translate((200.0, 0.0)) * o.transform
        });

        let (_, object) = scene.find_object(id).expect("the object");
        assert_eq!(
            scene.pivot_of(object),
            Point::new(200.0, 25.0),
            "the hinge moved with the door"
        );
        assert_eq!(
            scene.pivot_local_of(object),
            Point::new(0.0, 25.0),
            "and is still stored on the artwork"
        );
    }

    /// A scaled object keeps its hinge on the same part of the drawing.
    #[test]
    fn a_transformation_point_scales_with_the_artwork() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().expect("a layer").id;
        let id = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 100.0, 50.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a shape");
        scene.set_pivot_at(0, id, Point::new(100.0, 50.0));
        scene.update_object_at(0, id, |o| o.transform = Affine::scale(2.0));

        let (_, object) = scene.find_object(id).expect("the object");
        assert_eq!(scene.pivot_of(object), Point::new(200.0, 100.0));
    }

    /// Clearing it goes back to the centre rather than to the origin.
    #[test]
    fn clearing_a_transformation_point_returns_it_to_the_centre() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().expect("a layer").id;
        let id = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 100.0, 50.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a shape");
        scene.set_pivot_at(0, id, Point::new(0.0, 0.0));
        scene.update_object_at(0, id, |o| o.pivot = None);

        let (_, object) = scene.find_object(id).expect("the object");
        assert_eq!(scene.pivot_of(object), Point::new(50.0, 25.0));
    }

    /// Lifting a selection out gives a document that draws the same artwork.
    #[test]
    fn extracting_a_selection_gives_a_document_of_its_own() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().expect("a layer").id;
        let keep = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a shape");
        let leave = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(50.0, 50.0, 60.0, 60.0).to_path(1e-9),
                    Color::BLACK,
                ),
            )
            .expect("another shape");

        let asset = scene.extract(0, &[keep]);

        let ids: Vec<ObjectId> = asset
            .layers()
            .iter()
            .flat_map(|l| l.objects_at(0).iter())
            .map(|o| o.id)
            .collect();
        assert_eq!(ids, vec![keep], "only the selected artwork comes across");
        assert!(!ids.contains(&leave));
    }

    /// **The failure this guards against**: an instance whose symbol was left
    /// behind draws nothing at all, and the asset looks empty when placed.
    #[test]
    fn extracting_an_instance_brings_its_symbol_and_the_nested_ones() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().expect("a layer").id;

        // A head symbol, and a body symbol that contains an instance of it.
        let head = scene.add_symbol("Head", SymbolKind::Graphic, None);
        let body = scene.add_symbol("Body", SymbolKind::MovieClip, None);
        scene.library_mut().update(body, |symbol| {
            let mut inner = Layer::new(LayerId(7_000), "Head", LayerKind::Normal);
            let objects = Arc::make_mut(&mut inner.frames.keyframes_mut()[0].objects);
            objects.push(Arc::new(Object::instance_of(ObjectId(9_000), head)));
            symbol.layers.push_front(inner);
        });

        let instance = scene
            .add_instance_at(layer, 0, body, Affine::IDENTITY)
            .expect("an instance");

        let asset = scene.extract(0, &[instance]);

        assert!(
            asset.library().get(body).is_some(),
            "the symbol placed on the stage must come with it"
        );
        assert!(
            asset.library().get(head).is_some(),
            "and the symbol nested inside that one"
        );
    }

    /// **The selection freeze.** `resolved_bounds` used to re-measure a
    /// symbol's whole subtree on every call, so a chain of instances nested N
    /// deep cost time exponential in N — and it was called for every selected
    /// object, every frame the selection chrome was drawn. Selecting an
    /// imported character (rigs inside rigs) locked the stage up. Through the
    /// memoised table it is linear, so even a deep chain resolves instantly.
    #[test]
    fn resolving_a_deeply_nested_instance_is_not_exponential() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().expect("a layer").id;

        // A chain: sym0 contains sym1 contains sym2 … the deepest holds a
        // shape. A naive recursive measure branches at every level.
        const DEPTH: usize = 24;
        let mut symbols = Vec::new();
        for i in 0..DEPTH {
            symbols.push(scene.add_symbol(format!("s{i}"), SymbolKind::Graphic, None));
        }
        for i in 0..DEPTH {
            let this = symbols[i];
            let child = symbols.get(i + 1).copied();
            scene.library_mut().update(this, |symbol| {
                let mut inner = Layer::new(LayerId(7_000 + i as u64), "L", LayerKind::Normal);
                let objects = Arc::make_mut(&mut inner.frames.keyframes_mut()[0].objects);
                match child {
                    Some(child) => objects.push(Arc::new(Object::instance_of(
                        ObjectId(9_000 + i as u64),
                        child,
                    ))),
                    // The leaf carries real geometry, so the bounds are non-zero.
                    None => objects.push(Arc::new(Object::shape(
                        ObjectId(9_000 + i as u64),
                        ShapeData::filled(square(0.0, 0.0, 10.0), Color::WHITE),
                    ))),
                }
                symbol.layers.push_front(inner);
            });
        }

        let instance = scene
            .add_instance_at(layer, 0, symbols[0], Affine::IDENTITY)
            .expect("an instance");
        let (_, object) = scene.find_object(instance).expect("the placed instance");

        let start = std::time::Instant::now();
        let bounds = scene.resolved_bounds(object);
        let elapsed = start.elapsed();

        assert!(
            bounds.area() > 0.0,
            "the nested shape gives it real extents"
        );
        // Exponential in 24 would never finish; linear is microseconds. The
        // bound is generous for a debug build under test-runner load.
        assert!(
            elapsed < std::time::Duration::from_millis(50),
            "resolving a {DEPTH}-deep instance took {elapsed:?} — the exponential \
             measure is back"
        );

        // And it still agrees with the table it now reads from.
        let table = scene.symbol_bounds_table();
        assert_eq!(bounds, scene.resolved_bounds_with(object, &table));
    }

    /// **The bounds table is brought up to date by re-measuring only what
    /// changed** — the edited symbol and every symbol it is nested in — and
    /// comes out exactly as a full measure does. Editing a part inside a
    /// character is a new symbol map on every pointer move.
    #[test]
    fn the_cached_bounds_table_follows_an_edit_inside_a_nested_symbol() {
        let mut scene = Scene::default();
        let part = scene.add_symbol("Arm", SymbolKind::Graphic, None);
        let body = scene.add_symbol("Body", SymbolKind::Graphic, None);
        let other = scene.add_symbol("Tree", SymbolKind::Graphic, None);
        let put = |scene: &mut Scene, id: SymbolId, layer: u64, object: Object| {
            scene.library_mut().update(id, |symbol| {
                let mut inner = Layer::new(LayerId(layer), "art", LayerKind::Normal);
                Arc::make_mut(&mut inner.frames.keyframes_mut()[0].objects).push(Arc::new(object));
                symbol.layers.push_front(inner);
            });
        };
        put(&mut scene, part, 7_001, Object::shape(ObjectId(9_201), ShapeData::filled(square(0.0, 0.0, 10.0), Color::WHITE)));
        let mut arm = Object::instance_of(ObjectId(9_202), part);
        arm.transform = Affine::translate((100.0, 0.0));
        put(&mut scene, body, 7_002, arm);
        put(&mut scene, other, 7_003, Object::shape(ObjectId(9_203), ShapeData::filled(square(0.0, 0.0, 5.0), Color::WHITE)));
        let before = scene.cached_bounds_table();
        assert_eq!(before.get(&body).map(|r| r.x1), Some(110.0));

        // The arm grows, as a Free Transform step inside the body makes it.
        scene.library_mut().update(part, |symbol| {
            let layer = symbol.layers.iter().next().expect("its layer").id;
            symbol.layers.update(layer, |l| {
                let objects = Arc::make_mut(&mut l.frames.keyframes_mut()[0].objects);
                objects[0] = Arc::new(Object::shape(ObjectId(9_201), ShapeData::filled(square(0.0, 0.0, 30.0), Color::WHITE)));
            });
        });
        let after = scene.cached_bounds_table();
        assert_eq!(*after, scene.symbol_bounds_table(), "the same as measuring everything");
        assert_eq!(after.get(&part).map(|r| r.x1), Some(30.0), "the edited symbol");
        assert_eq!(after.get(&body).map(|r| r.x1), Some(130.0), "the symbol it is in");
        assert_eq!(after.get(&other), before.get(&other), "an unrelated one kept");

        // Removed from the library: gone from the table.
        scene.library_mut().remove(other);
        let removed = scene.cached_bounds_table();
        assert!(!removed.contains_key(&other));
        assert_eq!(*removed, scene.symbol_bounds_table());
    }

    /// A symbol that contains an instance of itself — which an import can
    /// produce — must not send the walk round for ever.
    #[test]
    fn extraction_terminates_on_a_self_referential_symbol() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().expect("a layer").id;
        let loop_symbol = scene.add_symbol("Loop", SymbolKind::Graphic, None);
        scene.library_mut().update(loop_symbol, |symbol| {
            let mut inner = Layer::new(LayerId(7_000), "Itself", LayerKind::Normal);
            let objects = Arc::make_mut(&mut inner.frames.keyframes_mut()[0].objects);
            objects.push(Arc::new(Object::instance_of(ObjectId(9_100), loop_symbol)));
            symbol.layers.push_front(inner);
        });
        let instance = scene
            .add_instance_at(layer, 0, loop_symbol, Affine::IDENTITY)
            .expect("an instance");

        let asset = scene.extract(0, &[instance]);
        assert_eq!(asset.library().len(), 1);
    }

    /// An asset taken while looking at frame 12 is what frame 12 shows.
    #[test]
    fn extraction_takes_the_artwork_as_it_is_on_that_frame() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().expect("a layer").id;
        let id = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a shape");
        scene.update_layer(layer, |l| {
            l.frames.insert_frame(12);
            l.frames.insert_keyframe(12);
        });
        scene.update_object_at(12, id, |o| o.transform = Affine::translate((300.0, 0.0)));

        let asset = scene.extract(12, &[id]);
        let x = asset
            .layers()
            .iter()
            .flat_map(|l| l.objects_at(0).iter())
            .find(|o| o.id == id)
            .map(|o| o.transform.translation().x)
            .expect("the artwork");
        assert_eq!(x, 300.0, "frame 0's copy was taken instead");
    }

    /// Auto Keyframe splits the span at the frame being edited, so the change
    /// starts there instead of reaching back to where the keyframe began.
    #[test]
    fn ensure_keyframe_splits_a_span() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().expect("a layer").id;
        scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a shape");
        scene.update_layer(layer, |l| {
            l.frames.insert_frame(9);
        });

        assert!(scene.ensure_keyframe(layer, 5), "frame 5 should be keyed");
        assert!(scene.layers().get(layer).unwrap().frames.is_keyframe(5));
        assert!(
            !scene.ensure_keyframe(layer, 5),
            "a second call should do nothing"
        );

        // The artwork is duplicated, as F6 does — an empty frame 5 would be an
        // edit that appears to delete the drawing.
        assert_eq!(
            scene.layers().get(layer).unwrap().objects_at(5).len(),
            1,
            "the new keyframe should carry the artwork"
        );
    }

    /// Past the end of the span there is nothing to duplicate, and a blank
    /// keyframe is never what an edit meant to produce (§7 item 37).
    #[test]
    fn ensure_keyframe_does_nothing_past_the_end_of_a_span() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().expect("a layer").id;
        assert!(!scene.ensure_keyframe(layer, 40));
        assert_eq!(scene.layers().get(layer).unwrap().frames.length(), 1);
    }

    /// An object that is not on the keyframe owning the frame — because the
    /// playhead is somewhere else entirely — is still editable rather than
    /// mysteriously immovable.
    #[test]
    fn editing_falls_back_when_the_playhead_is_off_the_object() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().expect("a layer").id;
        let id = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a shape");

        // Frame 500 is far beyond the one-frame span.
        assert!(scene.update_object_at(500, id, |o| o.visible = false));
        assert!(
            scene
                .layers()
                .iter()
                .flat_map(|l| l.objects_at(0).iter())
                .any(|o| o.id == id && !o.visible)
        );
    }

    /// Snapshots must not see later edits — the guarantee the whole
    /// copy-on-write model rests on.
    #[test]
    fn update_object_does_not_reach_into_an_existing_snapshot() {
        let (mut scene, _) = scene_with_shapes(3);
        let id = scene
            .layers()
            .iter()
            .next()
            .unwrap()
            .all_objects()
            .next()
            .unwrap()
            .id;

        let snapshot = scene.clone();
        assert!(scene.update_object(id, |o| o.visible = false));

        let (_, before) = snapshot.find_object(id).expect("in the snapshot");
        let (_, after) = scene.find_object(id).expect("in the scene");
        assert!(before.visible, "the snapshot must be untouched");
        assert!(!after.visible, "the live scene must have changed");
    }

    /// A 30-frame stage with a set `idle` (10 frames) + `wave` (4) + `sit`
    /// (20), a loner `other`, and an instance of `idle` on frame 0 with a
    /// transform, a colour effect and sync to root on.
    fn set_scene() -> (Scene, LayerId, ObjectId, [SymbolId; 4]) {
        let mut scene = Scene::default();
        scene.set_frame_count(30);
        let layer = scene.layers().iter().next().unwrap().id;
        let mut ids = [SymbolId(0); 4];
        for (slot, (name, length)) in
            [("idle", 10), ("wave", 4), ("sit", 20), ("other", 5)].into_iter().enumerate()
        {
            let id = scene.add_symbol(name, SymbolKind::Graphic, None);
            let inner = scene.library().get(id).unwrap().layers.iter().next().unwrap().id;
            scene.library_mut().update(id, |s| {
                s.layers.update(inner, |l| {
                    while l.frames.length() < length {
                        l.frames.insert_frame(l.frames.length());
                    }
                });
            });
            ids[slot] = id;
        }
        let [idle, wave, sit, _] = ids;
        assert!(scene.library_mut().include_in_set(idle, wave));
        assert!(scene.library_mut().include_in_set(idle, sit));
        let id = scene
            .add_instance_at(layer, 0, idle, Affine::translate((40.0, 7.0)))
            .unwrap();
        scene.update_object(id, |o| {
            if let ObjectKind::Instance(i) = &mut o.kind {
                i.color = ColorTransform::brightness(0.3);
                i.sync_to_root = true;
            }
        });
        (scene, layer, id, ids)
    }

    fn instance_on(scene: &Scene, layer: LayerId, frame: u32, id: ObjectId) -> Object {
        let object = scene
            .layers()
            .get(layer)
            .unwrap()
            .frames
            .objects_at(frame)
            .iter()
            .find(|o| o.id == id)
            .expect("the instance is on that frame");
        (**object).clone()
    }

    /// Frames before the playhead keep the old symbol; the playhead and after
    /// show the new one, carrying on from the inner frame (a loop wraps into
    /// the shorter symbol). Everything but the symbol and first frame is kept.
    #[test]
    fn pick_from_set_keys_at_the_playhead_and_continues_the_inner_frame() {
        let (mut scene, layer, id, [idle, wave, _, _]) = set_scene();
        let before = instance_on(&scene, layer, 0, id);

        assert!(scene.pick_from_set(6, id, wave, SetStart::SameFrame));

        assert_eq!(instance_on(&scene, layer, 5, id).instance().unwrap().symbol, idle);
        for frame in [6, 29] {
            let after = instance_on(&scene, layer, frame, id);
            let i = after.instance().unwrap();
            assert_eq!(i.symbol, wave, "frame {frame}");
            // idle was on its frame 6; wave is 4 long, so a loop wraps to 2.
            assert_eq!(i.first_frame, 2);
            assert_eq!(after.id, before.id);
            assert_eq!(after.transform, before.transform);
            let old = before.instance().unwrap();
            assert_eq!(i.color, old.color);
            assert_eq!(i.loop_mode, old.loop_mode);
            assert!(i.sync_to_root);
        }
        assert_eq!(scene.layers().get(layer).unwrap().keyframe_count(), 2);
    }

    /// Play Once holds its last frame, so the carried frame clamps instead.
    #[test]
    fn pick_from_set_clamps_a_play_once_instance() {
        let (mut scene, layer, id, [_, wave, _, _]) = set_scene();
        scene.update_object(id, |o| {
            if let ObjectKind::Instance(i) = &mut o.kind {
                i.loop_mode = LoopMode::PlayOnce;
            }
        });
        assert!(scene.pick_from_set(8, id, wave, SetStart::SameFrame));
        let i = instance_on(&scene, layer, 8, id).instance().unwrap().clone();
        assert_eq!(i.first_frame, 3, "idle frame 8 clamps to wave's last frame");
        assert_eq!(i.loop_mode, LoopMode::PlayOnce);
    }

    /// From Start begins the new symbol at its own frame 0; picking again on
    /// the keyframe just made inserts no further keyframe.
    #[test]
    fn pick_from_set_from_start_and_on_an_existing_keyframe() {
        let (mut scene, layer, id, [idle, wave, sit, _]) = set_scene();
        assert!(scene.pick_from_set(12, id, sit, SetStart::FromStart));
        assert_eq!(instance_on(&scene, layer, 12, id).instance().unwrap().first_frame, 0);

        assert!(scene.pick_from_set(12, id, wave, SetStart::FromStart));
        assert_eq!(scene.layers().get(layer).unwrap().keyframe_count(), 2);
        assert_eq!(instance_on(&scene, layer, 12, id).instance().unwrap().symbol, wave);
        assert_eq!(instance_on(&scene, layer, 11, id).instance().unwrap().symbol, idle);
    }

    /// A symbol outside the set, or the one already shown, is refused and the
    /// document is left alone.
    #[test]
    fn pick_from_set_refuses_a_symbol_outside_the_set() {
        let (mut scene, layer, id, [idle, _, _, other]) = set_scene();
        let revision = scene.revision();
        assert!(!scene.pick_from_set(6, id, other, SetStart::SameFrame));
        assert!(!scene.pick_from_set(6, id, idle, SetStart::SameFrame));
        assert_eq!(scene.revision(), revision);
        assert_eq!(scene.layers().get(layer).unwrap().keyframe_count(), 1);
    }

    /// **Start Fresh** (CAST_FRESH F1): a character's stage layers and the
    /// symbols behind them lose every extra keyframe, a frame-picker symbol
    /// (a mouth chart shown as a single frame) keeps all of its own, and an
    /// audio guide layer is dropped.
    #[test]
    fn start_fresh_clears_keys_but_leaves_frame_pickers_alone() {
        fn widen(layer: &mut Layer, frames: u32) {
            while layer.frames.length() < frames {
                layer.frames.insert_frame(layer.frames.length());
            }
            for f in 1..frames {
                layer.frames.insert_keyframe(f);
            }
        }
        let mut scene = Scene::default();

        // A body symbol with three keys on its layer, and a mouth chart of 6 frames.
        let mut body = Symbol::new(SymbolId(1), "body", SymbolKind::Graphic);
        let mut bl = Layer::new(LayerId(10), "art", LayerKind::Normal);
        widen(&mut bl, 3);
        body.layers.push_front(bl);
        scene.library_mut().insert(body);
        let mut mouth = Symbol::new(SymbolId(2), "mouth chart", SymbolKind::Graphic);
        let mut ml = Layer::new(LayerId(20), "shapes", LayerKind::Normal);
        widen(&mut ml, 6);
        mouth.layers.push_front(ml);
        scene.library_mut().insert(mouth);

        // The stage: one layer keyed 5 times showing both, plus an audio guide.
        let layer = scene.add_stage_layer("Character", LayerKind::Normal);
        scene.update_layer(layer, |l| widen(l, 5));
        let mut single = Object::instance_of(ObjectId(31), SymbolId(2));
        if let ObjectKind::Instance(i) = &mut single.kind {
            i.loop_mode = LoopMode::SingleFrame;
            i.first_frame = 3;
        }
        scene.add_object(layer, Object::instance_of(ObjectId(30), SymbolId(1)));
        scene.add_object(layer, single);
        let guide = scene.add_stage_layer("Voice", LayerKind::Normal);
        scene.update_layer(guide, |l| l.audio_guide = true);

        let report = scene.start_fresh(KeepPose::First);
        assert_eq!(report.stage_layers, 1);
        assert_eq!(report.guides_removed, 1);
        assert!(scene.stage_layers().iter().all(|l| !l.audio_guide));
        let stage = scene.stage_layers().get(layer).expect("the layer stays");
        assert_eq!((stage.keyframe_count(), stage.frames.length()), (1, 1));
        let keys = |id: u64, layer: u64| {
            scene
                .library()
                .get(SymbolId(id))
                .and_then(|s| s.layers.get(LayerId(layer)))
                .map(|l| (l.keyframe_count(), l.frames.length()))
        };
        assert_eq!(keys(1, 10), Some((1, 3)), "the body is one key, same length");
        assert_eq!(keys(2, 20), Some((6, 6)), "the mouth chart is untouched");
        assert!(report.skipped >= 1);
    }
}

/// What [`Scene::unused_library`] found: the Library's symbols, pictures and
/// sounds nothing in the film reaches.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnusedLibrary {
    pub symbols: Vec<SymbolId>,
    pub images: Vec<ImageId>,
    pub sounds: Vec<SoundId>,
}

impl UnusedLibrary {
    pub fn len(&self) -> usize {
        self.symbols.len() + self.images.len() + self.sounds.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod unused_library_tests {
    use super::*;

    /// On the stage, or in a set of something on the stage, is used; only
    /// inside a symbol nothing places is not — and deleting takes all of it.
    #[test]
    fn unused_is_what_the_main_timeline_never_reaches() {
        let mut scene = Scene::default();
        let layer = scene.add_layer("Stage", LayerKind::Normal);
        let used = scene.add_symbol("used", SymbolKind::Graphic, None);
        let pose = scene.add_symbol("used pose", SymbolKind::Graphic, None);
        let inner = scene.add_symbol("inner", SymbolKind::Graphic, None);
        let outer = scene.add_symbol("outer", SymbolKind::Graphic, None);
        let lone = scene.add_symbol("lone", SymbolKind::Graphic, None);
        scene.add_instance_at(layer, 0, used, Affine::IDENTITY).unwrap();
        assert!(scene.library_mut().include_in_set(used, pose));
        scene.enter_symbol(outer);
        let outer_layer = scene.layers().iter().next().unwrap().id;
        scene.add_instance_at(outer_layer, 0, inner, Affine::IDENTITY).unwrap();
        scene.edit_document();

        let mut unused = scene.unused_library().symbols;
        unused.sort();
        let mut want = vec![inner, outer, lone];
        want.sort();
        assert_eq!(unused, want);

        let removed = scene.remove_unused_library();
        assert_eq!(removed.symbols.len(), 3);
        assert!(scene.library().get(used).is_some() && scene.library().get(pose).is_some());
        assert!(scene.library().get(inner).is_none() && scene.library().get(lone).is_none());
        assert!(scene.unused_library().is_empty());
    }
}
