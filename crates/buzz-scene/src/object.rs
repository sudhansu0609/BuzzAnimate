//! Drawable objects on the stage.
//!
//! Objects are **immutable once shared**. Editing goes through
//! [`Arc::make_mut`], which clones an object only if another snapshot still
//! references it — so an edit touches the changed object and nothing else.

use std::sync::Arc;

use buzz_geom::{Affine, BezPath, FillMode, Point, Rect, Shape as _};
use peniko::Color;
use serde::{Deserialize, Serialize};

use crate::gradient::Gradient;
use crate::image::ImageFill;

/// Stable identity for an object, preserved across edits and undo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ObjectId(pub u64);

/// What a fill or a stroke is painted with.
///
/// # Why the gradient is behind an `Arc`
///
/// A gradient carries a list of stops, so it is not `Copy`, and a fill is read
/// on every shape of every frame. Sharing it means a `Paint` is a tag and a
/// pointer however many stops it has, and — because artwork is immutable once
/// shared (see the module header) — copying a shape shares its gradient rather
/// than duplicating it. Editing one goes through [`Arc::make_mut`], exactly as
/// editing an object does.
/// **Not `Serialize`.** A paint can now hold a bitmap, and deriving the format
/// off the runtime type would embed a decoded photograph — tens of megabytes of
/// pixels — inside `document.json`. The `.buzz` format is written by the DTO
/// layer in `buzz-doc`, which stores the image once in `media/` and refers to
/// it by id; see the module header there for why that separation exists at all.
#[derive(Debug, Clone, PartialEq)]
pub enum Paint {
    Solid(Color),
    Gradient(Arc<Gradient>),
    /// A bitmap. See [`crate::image`] for why an image is a fill rather than
    /// a kind of object — in short, because that is what Animate's Break Apart
    /// produces, and it makes every vector tool work on a photograph.
    Image(Box<ImageFill>),
}

impl Paint {
    /// One colour standing in for this paint.
    ///
    /// Everything that can only work in one colour goes through here: the
    /// lighting model, outline view, the Swatches panel, the colour wells. For
    /// a gradient it is the ramp's weighted mean — see
    /// [`Gradient::average_color`].
    pub fn color(&self) -> Color {
        match self {
            Self::Solid(c) => *c,
            Self::Gradient(g) => g.average_color(),
            Self::Image(i) => i.average_color(),
        }
    }

    pub fn gradient(&self) -> Option<&Gradient> {
        match self {
            Self::Gradient(g) => Some(g),
            _ => None,
        }
    }

    pub fn is_gradient(&self) -> bool {
        matches!(self, Self::Gradient(_))
    }

    /// The bitmap this paint draws, if it is one.
    pub fn image(&self) -> Option<&ImageFill> {
        match self {
            Self::Image(i) => Some(i),
            _ => None,
        }
    }

    pub fn is_image(&self) -> bool {
        matches!(self, Self::Image(_))
    }

    /// The same paint with every colour in it passed through `f`.
    ///
    /// A colour effect, an Adjust Color filter and an onion-skin ghost are all
    /// defined as functions of one colour; this is how they reach a gradient,
    /// which is a list of them.
    pub fn map_colors(&self, f: impl Fn(Color) -> Color) -> Self {
        match self {
            Self::Solid(c) => Self::Solid(f(*c)),
            Self::Gradient(g) => Self::Gradient(Arc::new(g.map_colors(f))),
            // A bitmap's colours are its pixels, and rewriting thirty million
            // of them for a tint would cost more than the frame it is drawn
            // in. The renderer lays the effect **over** the picture instead, as
            // a blend; recorded in PROGRESS.md §7.
            //
            // **Callers must know that.** Returning the image untouched is the
            // right answer here and a silent no-op to anything that assumes
            // this recolours what it is given — which is how the lights came to
            // do nothing at all to imported artwork for a whole phase. See
            // `buzz_render::document::draw_lit_composited` for what lighting does
            // instead, and `buzz_light::Illumination::as_filter` for the
            // arithmetic that makes the two agree.
            Self::Image(i) => Self::Image(i.clone()),
        }
    }

    /// The same paint carried through a transform, so a gradient stays where it
    /// was painted when the artwork moves.
    ///
    /// A solid colour is unaffected, which is why this can be applied blindly.
    pub fn transformed(&self, t: Affine) -> Self {
        match self {
            Self::Solid(c) => Self::Solid(*c),
            Self::Gradient(g) => Self::Gradient(Arc::new(g.transformed(t))),
            Self::Image(i) => Self::Image(Box::new(i.transformed(t))),
        }
    }

    /// Interpolate towards `other`, for a tween.
    pub fn lerp(&self, other: &Self, t: f64) -> Self {
        match (self, other) {
            (Self::Solid(a), Self::Solid(b)) => Self::Solid(crate::gradient::lerp_color(*a, *b, t)),
            (Self::Gradient(a), Self::Gradient(b)) => Self::Gradient(Arc::new(a.lerp(b, t))),
            // A flat colour is a ramp of that one colour, so it grows into the
            // other's ramp, as in Animate, rather than jumping halfway.
            (Self::Solid(a), Self::Gradient(b)) => Self::Gradient(Arc::new(b.all_one(*a).lerp(b, t))),
            (Self::Gradient(a), Self::Solid(b)) => Self::Gradient(Arc::new(a.lerp(&a.all_one(*b), t))),
            // A picture has nothing in between: it switches halfway.
            (a, b) => {
                if t < 0.5 {
                    a.clone()
                } else {
                    b.clone()
                }
            }
        }
    }
}

impl From<Color> for Paint {
    fn from(c: Color) -> Self {
        Self::Solid(c)
    }
}

impl From<Gradient> for Paint {
    fn from(g: Gradient) -> Self {
        Self::Gradient(Arc::new(g))
    }
}

/// How a shape is painted inside.
#[derive(Debug, Clone, PartialEq)]
pub struct FillSpec {
    pub paint: Paint,
    pub rule: FillMode,
    /// **The palette colour this fill came from**, when it came from one.
    ///
    /// # Why the link is here and not inside [`Paint`]
    ///
    /// A paint is a *value* — the renderer, the lighting model and every filter
    /// take it and ask what colour it is. Putting a palette reference inside it
    /// would mean every one of those needed the document's palette in hand to
    /// answer, which is a scene lookup in the middle of the draw walk. So the
    /// paint keeps the resolved colour, exactly as it always did, and the link
    /// sits on the *fill* — the place a colour was chosen, which is the only
    /// place that needs to know where it came from.
    ///
    /// `None` for every fill painted with a colour picked freehand, which is
    /// what every fill in every older document is.
    ///
    /// See [`crate::Scene::recolour_swatch`] for what the link buys: change the
    /// swatch and every fill wearing it changes, everywhere in the document, in
    /// one step.
    pub swatch: Option<crate::SwatchId>,
}

impl FillSpec {
    pub fn solid(color: Color) -> Self {
        Self {
            paint: Paint::Solid(color),
            rule: FillMode::NonZero,
            swatch: None,
        }
    }

    /// A fill taking its colour from a palette swatch, and keeping the link.
    pub fn from_swatch(swatch: crate::SwatchId, color: Color) -> Self {
        Self {
            paint: Paint::Solid(color),
            rule: FillMode::NonZero,
            swatch: Some(swatch),
        }
    }

    pub fn gradient(gradient: Gradient) -> Self {
        Self {
            paint: Paint::Gradient(Arc::new(gradient)),
            rule: FillMode::NonZero,
            swatch: None,
        }
    }

    /// A shape filled with a bitmap — what Break Apart produces.
    pub fn image(image: ImageFill) -> Self {
        Self {
            paint: Paint::Image(Box::new(image)),
            rule: FillMode::NonZero,
            swatch: None,
        }
    }

    /// The one colour this fill stands for. See [`Paint::color`].
    pub fn color(&self) -> Color {
        self.paint.color()
    }
}

/// How a stroke is cut up as it is drawn, outlined or cast as a shadow —
/// Animate's Style list on the Stroke panel (Solid, Dashed, Dotted; Ragged,
/// Stipple and Hatched are not offered here). See [`StrokeSpec::dashed`] for
/// where this actually does anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StrokeDash {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

/// The end of a line: Animate's Cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StrokeCap {
    #[default]
    Round,
    /// Cut off where the line ends.
    None,
    /// Cut off half a line's width past it.
    Square,
}

/// A corner of a line: Animate's Join.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StrokeJoin {
    #[default]
    Round,
    Miter,
    Bevel,
}

/// **How a line ends, turns and breaks up** (2026-12-24). Every line was
/// round-ended and round-cornered, with one dash for each width; Animate's
/// Cap, Join, Miter and dash lengths came in from a FLA and were dropped.
/// The default is what every line was.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StrokeEnds {
    pub cap: StrokeCap,
    pub join: StrokeJoin,
    /// How many times the line's width a miter may reach before it is cut off.
    pub miter: f64,
    /// Dash and gap, or for dots the second alone, the space between them. In
    /// the shape's own units; zero for a pattern that goes with the width.
    pub dash: [f64; 2],
}

impl Default for StrokeEnds {
    fn default() -> Self {
        Self { cap: StrokeCap::Round, join: StrokeJoin::Round, miter: 3.0, dash: [0.0; 2] }
    }
}

impl StrokeEnds {
    /// A pen of this `width`, for [`buzz_geom::outline_stroke`].
    pub fn pen(&self, width: f64) -> buzz_geom::StrokeStyle {
        let pen = buzz_geom::StrokeStyle::new(width);
        if *self == Self::default() {
            return pen;
        }
        let cap = match self.cap {
            StrokeCap::Round => kurbo::Cap::Round,
            StrokeCap::None => kurbo::Cap::Butt,
            StrokeCap::Square => kurbo::Cap::Square,
        };
        let join = match self.join {
            StrokeJoin::Round => kurbo::Join::Round,
            StrokeJoin::Miter => kurbo::Join::Miter,
            StrokeJoin::Bevel => kurbo::Join::Bevel,
        };
        buzz_geom::StrokeStyle { join, start_cap: cap, end_cap: cap, miter_limit: self.miter.clamp(1.0, 60.0), ..pen }
    }
}

/// How a shape's outline is painted.
#[derive(Debug, Clone, PartialEq)]
pub struct StrokeSpec {
    pub paint: Paint,
    /// Width in document units.
    pub width: f64,
    /// Animate's "hairline": always one pixel regardless of zoom.
    pub hairline: bool,
    /// The palette colour this stroke came from. See [`FillSpec::swatch`].
    pub swatch: Option<crate::SwatchId>,
    /// Solid, dashed or dotted. See [`Self::dashed`].
    pub dash: StrokeDash,
    /// Its caps, corners and dash lengths.
    pub ends: StrokeEnds,
}

impl StrokeSpec {
    pub fn new(color: Color, width: f64) -> Self {
        Self {
            paint: Paint::Solid(color),
            width,
            hairline: false,
            swatch: None,
            dash: StrokeDash::default(),
            ends: StrokeEnds::default(),
        }
    }

    /// A stroke taking its colour from a palette swatch, and keeping the link.
    pub fn from_swatch(swatch: crate::SwatchId, color: Color, width: f64) -> Self {
        Self {
            paint: Paint::Solid(color),
            width,
            hairline: false,
            swatch: Some(swatch),
            dash: StrokeDash::default(),
            ends: StrokeEnds::default(),
        }
    }

    pub fn gradient(gradient: Gradient, width: f64) -> Self {
        Self {
            paint: Paint::Gradient(Arc::new(gradient)),
            width,
            hairline: false,
            swatch: None,
            dash: StrokeDash::default(),
            ends: StrokeEnds::default(),
        }
    }

    pub fn hairline(color: Color) -> Self {
        Self {
            paint: Paint::Solid(color),
            width: 0.0,
            hairline: true,
            swatch: None,
            dash: StrokeDash::default(),
            ends: StrokeEnds::default(),
        }
    }

    /// The one colour this stroke stands for. See [`Paint::color`].
    pub fn color(&self) -> Color {
        self.paint.color()
    }

    /// `path`, cut into dashes or dots if [`Self::dash`] asks for one, scaled
    /// to `width` — the caller's own width (pass `1.0` for a hairline, which
    /// has no width of its own before the device pixel is known). Everywhere
    /// a stroke is drawn, outlined or cast as a shadow should dash through
    /// here, in the shape's own space, before any transform.
    ///
    /// `Solid` borrows `path` unchanged — nothing clones or changes for the
    /// common case, which is every stroke before this existed.
    pub fn dashed<'a>(&self, path: &'a BezPath, width: f64) -> std::borrow::Cow<'a, BezPath> {
        let [on, off] = self.ends.dash.map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 });
        match self.dash {
            StrokeDash::Dashed if on + off > 0.0 => {
                std::borrow::Cow::Owned(buzz_geom::dash_lengths(path, on.max(0.01), off.max(0.01)))
            }
            // Animate's Dot Spacing is the clear space between two dots.
            StrokeDash::Dotted if off > 0.0 => {
                std::borrow::Cow::Owned(buzz_geom::dash_lengths(path, 0.01 * width.max(1e-6), width + off))
            }
            StrokeDash::Solid => std::borrow::Cow::Borrowed(path),
            StrokeDash::Dashed => {
                std::borrow::Cow::Owned(buzz_geom::dash_path(path, buzz_geom::DashPattern::Dashed, width))
            }
            StrokeDash::Dotted => {
                std::borrow::Cow::Owned(buzz_geom::dash_path(path, buzz_geom::DashPattern::Dotted, width))
            }
        }
    }
}

/// How a shape combines with the paint already on its layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PaintBlend {
    /// Ordinary source-over compositing. Two translucent shapes at alpha 0.2
    /// and 0.3 overlap to `0.2 + 0.3 x (1 - 0.2) = 0.44`, because the second
    /// only paints on what the first left showing. This is what Animate does
    /// and what every other shape in the document uses.
    #[default]
    Normal,
    /// **Build-up.** Opacities *add* where shapes overlap, so alpha 0.2 over
    /// alpha 0.3 gives exactly 0.5, and paint deepens as you work over it —
    /// the way ink or airbrush does.
    ///
    /// # Why this needs an isolation group
    ///
    /// Additive compositing sums the source and destination outright. Applied
    /// straight to the canvas it would sum with the *stage* as well: a black
    /// stroke at alpha 0.2 over a white background gives `white + a little
    /// black`, which clamps back to white and the stroke disappears. So a
    /// layer holding additive paint is rendered into its own transparent
    /// group, where the sum starts from nothing and means what it should, and
    /// that group is then composited over the stage normally.
    ///
    /// The layer is therefore the accumulation surface: additive strokes build
    /// up with everything on their own layer and composite normally onto the
    /// layers below, which is how a paint program's layer behaves.
    Additive,
}

impl PaintBlend {
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Additive => "Build Up",
        }
    }

    pub fn is_additive(self) -> bool {
        matches!(self, Self::Additive)
    }

    /// The alpha two overlapping shapes produce under this mode.
    ///
    /// Exposed and tested because it is the whole observable point of the
    /// mode, and because it is far easier to reason about here than by reading
    /// pixels back off a GPU — though a headless test does that too.
    pub fn combine_alpha(self, under: f64, over: f64) -> f64 {
        let (under, over) = (under.clamp(0.0, 1.0), over.clamp(0.0, 1.0));
        match self {
            Self::Normal => under + over * (1.0 - under),
            Self::Additive => (under + over).min(1.0),
        }
    }
}

/// A filled and/or stroked path.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeData {
    pub path: BezPath,
    pub fill: Option<FillSpec>,
    pub stroke: Option<StrokeSpec>,
    /// How this shape combines with the paint under it.
    pub blend: PaintBlend,
}

impl ShapeData {
    pub fn filled(path: BezPath, color: Color) -> Self {
        Self {
            path,
            fill: Some(FillSpec::solid(color)),
            stroke: None,
            blend: PaintBlend::Normal,
        }
    }

    pub fn stroked(path: BezPath, color: Color, width: f64) -> Self {
        Self {
            path,
            fill: None,
            stroke: Some(StrokeSpec::new(color, width)),
            blend: PaintBlend::Normal,
        }
    }

    /// The same shape, painting additively.
    pub fn with_blend(mut self, blend: PaintBlend) -> Self {
        self.blend = blend;
        self
    }
}

/// What an object actually is.
#[derive(Debug, Clone, PartialEq)]
pub enum ObjectKind {
    Shape(ShapeData),
    /// Animate's Group: children move together but stay individually editable
    /// once you enter the group.
    Group(Vec<Arc<Object>>),
    /// A placed instance of a library symbol.
    ///
    /// Instances carry no artwork of their own — that lives in the library —
    /// so editing the symbol updates every instance at once.
    Instance(crate::symbol::SymbolInstance),
    /// Artwork rigged to a skeleton — Animate's Bone tool.
    ///
    /// The deformed artwork is derived from the pose rather than stored, so a
    /// keyframe holds a handful of angles and there is only ever one answer to
    /// what the rig looks like. See [`crate::rig`].
    Armature(crate::rig::ArmatureData),
    /// Artwork with warp handles on it — Animate's Asset Warp tool.
    Warp(crate::rig::WarpData),
}

/// Where an object sits and faces **in space** — Animate's 3D Rotation and 3D
/// Translation, on one object.
///
/// # What this is for
///
/// Layer depth arranges whole layers in space, and the camera can now tilt; but
/// every object still lies flat in its layer's plane, so a camera move slides
/// the layers past each other without ever turning anything. That reads as
/// cards sliding, which is what it is.
///
/// Giving an object its own angles makes it a plane of its own. Build a tree
/// out of three cards at slightly different angles and the camera passing it
/// turns them past each other; do the same with the walls of a house and it
/// has corners. It is still flat artwork — but flat artwork that faces
/// somewhere.
///
/// # Deliberately on every object
///
/// Animate allows 3D only on movie clip instances, because its 3D is a
/// property of a display object with a cached surface. Here it is a plane in a
/// projection, which costs nothing extra, so any object may have it: a shape, a
/// group, a symbol, a rigged character. Recorded as a deviation in §7.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Spatial {
    /// Tip about the horizontal axis, in radians. Animate's rotationX.
    pub rotation_x: f64,
    /// Turn about the vertical axis. Animate's rotationY.
    pub rotation_y: f64,
    /// Spin in the object's own plane. Animate's rotationZ.
    ///
    /// This one is a plain rotation and stays affine, but it belongs here
    /// rather than in [`Object::transform`] because it happens *after* the
    /// other two: spinning a card and then tipping it is not the same as
    /// tipping it and then spinning it.
    pub rotation_z: f64,
    /// How far in front of or behind its layer the object sits, in document
    /// units. Animate's translationZ. Negative is towards the camera.
    pub z: f64,
}

impl Spatial {
    /// Does this leave the object flat in its layer, exactly as it was before
    /// there was any such thing?
    ///
    /// The render path, the hit test and the format all take the old route when
    /// this is true — which is every object in every document that does not use
    /// it.
    pub fn is_flat(&self) -> bool {
        self.rotation_x == 0.0 && self.rotation_y == 0.0 && self.rotation_z == 0.0 && self.z == 0.0
    }

    /// The object's plane, as two basis vectors.
    pub fn basis(&self) -> ([f64; 3], [f64; 3]) {
        buzz_geom::Projection::rotated_basis(self.rotation_x, self.rotation_y, self.rotation_z)
    }

    /// Interpolate, so a motion tween can turn an object as it moves.
    pub fn lerp(&self, other: &Self, t: f64) -> Self {
        // Angles take the short way round, as every other angle here does.
        let turn = |a: f64, b: f64| {
            let full = std::f64::consts::TAU;
            let mut delta = (b - a) % full;
            if delta > full / 2.0 {
                delta -= full;
            } else if delta < -full / 2.0 {
                delta += full;
            }
            a + delta * t
        };
        Self {
            rotation_x: turn(self.rotation_x, other.rotation_x),
            rotation_y: turn(self.rotation_y, other.rotation_y),
            rotation_z: turn(self.rotation_z, other.rotation_z),
            z: self.z + (other.z - self.z) * t,
        }
    }
}

/// An object placed on a layer.
#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    pub id: ObjectId,
    /// Optional instance name, as shown in the Properties panel.
    pub name: Option<String>,
    /// Placement on the stage, relative to the layer.
    pub transform: Affine,
    pub kind: ObjectKind,
    /// Animate lets you lock individual objects as well as layers.
    pub locked: bool,
    pub visible: bool,

    /// Filters on this object — blur, drop shadow, glow, bevel, adjust colour.
    ///
    /// Animate allows these on movie clips, buttons and text only, because a
    /// raster filter needs a cached surface to work on. These are geometry
    /// (see `buzz-fx`), so there is nothing to cache and no reason to refuse
    /// them on a plain shape. Recorded as a deviation rather than an oversight.
    ///
    /// Empty for almost every object ever made, and an empty `Vec` allocates
    /// nothing.
    pub filters: Vec<buzz_fx::Filter>,

    /// How this object combines with what is painted behind it — Animate's
    /// Blend list. Distinct from [`ShapeData::blend`], which is about how one
    /// brush stroke accumulates with the next.
    pub blend: buzz_fx::Blend,

    /// Which way this object faces in space. Flat by default.
    pub spatial: Spatial,

    /// **The transformation point** — what this object rotates, skews and
    /// turns in space about. Animate's white circle on the Free Transform
    /// gizmo.
    ///
    /// In the object's **own** coordinates, before [`Object::transform`], so
    /// it stays where it was put on the artwork however the object is then
    /// moved, scaled or rotated. `None` means the centre of what the object
    /// actually covers, which is where Animate starts one and what everything
    /// here did before there was such a field — so a document that never
    /// touches it behaves exactly as it always did.
    ///
    /// Resolving `None` needs the library for an instance, so ask the scene:
    /// [`crate::Scene::pivot_of`].
    pub pivot: Option<Point>,

    /// **Live modifiers** — spring follow-through, wiggle — evaluated when the
    /// object is drawn rather than baked to keyframes (see [`crate::Modifier`]).
    /// Empty for almost every object, and an empty `Vec` allocates nothing, so
    /// this costs those objects nothing.
    pub modifiers: Vec<crate::Modifier>,

    /// **The text this object was typed as**, when it is text. The glyph
    /// outlines themselves live in the object's [`ShapeData`] — this is only
    /// what they were made from, kept so the words stay editable. `None` for
    /// everything that is not text, which is almost everything.
    pub text: Option<TextData>,

    /// **The other ways round this object can be seen** — a real turnaround.
    ///
    /// Empty for everything that has only one view, which is almost everything.
    /// See [`Turnaround`].
    pub turnaround: Turnaround,

    /// Drawn in Object Drawing mode (Animate's drawing object): Merge strokes
    /// never fuse with it or cut it. Only meaningful on a raw shape.
    pub drawing_object: bool,
    /// **The spine a brush stroke was drawn from**, so it can be re-widthed and
    /// re-smoothed after it is drawn. `None` for everything that is not an
    /// unedited brush stroke; trusted only while
    /// [`buzz_geom::BrushSpine::describes`] the shape's path. See
    /// [`Self::brush_spine`].
    pub brush: Option<Arc<buzz_geom::BrushSpine>>,
}

/// One drawing of an object, seen from a particular way round.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnaroundView {
    /// The apparent yaw this drawing *is* the view at, in radians, normalised
    /// to `(-PI, PI]`. Zero is the object itself and is never stored here.
    pub angle: f64,
    pub drawing: Arc<Object>,
}

/// **A character drawn from more than one side.**
///
/// An animator does not turn a drawing in space to show its other side; they
/// draw the other side. This holds those drawings against the angle each one is
/// the view at — a back at 180 degrees, a profile at 90 — and the renderer swaps
/// to whichever is nearest to how the object is actually facing.
///
/// The **front is implicit**: it is the object itself, at angle zero, and is
/// never one of these. That is what makes an object with an empty turnaround
/// exactly the object it always was.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Turnaround {
    /// Sorted by angle, one drawing per angle, never any at zero.
    views: Vec<TurnaroundView>,
}

impl Turnaround {
    pub fn is_empty(&self) -> bool {
        self.views.is_empty()
    }

    pub fn views(&self) -> &[TurnaroundView] {
        &self.views
    }

    /// Add or replace the drawing seen at `angle`.
    ///
    /// An angle within a degree of straight ahead is refused: that view is the
    /// object itself, and a second drawing claiming it would make which one gets
    /// drawn a matter of floating-point luck.
    pub fn set(&mut self, angle: f64, drawing: Arc<Object>) -> bool {
        let angle = normalise_angle(angle);
        if !angle.is_finite() || angle.abs() < 0.02 {
            return false;
        }
        let view = TurnaroundView { angle, drawing };
        match self
            .views
            .iter()
            .position(|v| (v.angle - angle).abs() < 0.02)
        {
            Some(index) => self.views[index] = view,
            None => {
                let at = self.views.partition_point(|v| v.angle < angle);
                self.views.insert(at, view);
            }
        }
        true
    }

    /// Forget the view nearest to `angle`, if there is one.
    pub fn remove_nearest(&mut self, angle: f64) -> bool {
        let angle = normalise_angle(angle);
        let Some(index) = self
            .views
            .iter()
            .enumerate()
            .min_by(|a, b| {
                angle_gap(a.1.angle, angle)
                    .partial_cmp(&angle_gap(b.1.angle, angle))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
        else {
            return false;
        };
        self.views.remove(index);
        true
    }

    /// The view at 180 degrees — the back — if there is one.
    pub fn back(&self) -> Option<&Arc<Object>> {
        self.views
            .iter()
            .find(|v| angle_gap(v.angle, std::f64::consts::PI) < 0.02)
            .map(|v| &v.drawing)
    }

    /// **Which drawing to show at this apparent yaw**, and how much of the turn
    /// is left over once it has been chosen.
    ///
    /// `None` means the object's own front is the nearest view — which is the
    /// answer for every object with no turnaround, and for any object turned
    /// less than half way to its first other view.
    ///
    /// The leftover angle is what the drawing is still turned by: a back view
    /// on an object facing exactly backwards has none, and is drawn square to
    /// the camera, while one caught part way round is foreshortened by the
    /// difference. That is what lets a profile drawing exist at all — at ninety
    /// degrees the object's own plane is edge-on and has no width to draw in.
    pub fn view_at(&self, yaw: f64) -> Option<(&Arc<Object>, f64)> {
        let yaw = normalise_angle(yaw);
        let front_gap = yaw.abs();
        let nearest = self.views.iter().min_by(|a, b| {
            angle_gap(a.angle, yaw)
                .partial_cmp(&angle_gap(b.angle, yaw))
                .unwrap_or(std::cmp::Ordering::Equal)
        })?;
        (angle_gap(nearest.angle, yaw) < front_gap)
            .then(|| (&nearest.drawing, normalise_angle(yaw - nearest.angle)))
    }
}

/// An angle brought into `(-PI, PI]`.
fn normalise_angle(angle: f64) -> f64 {
    if !angle.is_finite() {
        return 0.0;
    }
    let tau = std::f64::consts::TAU;
    let mut a = angle % tau;
    if a > std::f64::consts::PI {
        a -= tau;
    } else if a <= -std::f64::consts::PI {
        a += tau;
    }
    a
}

/// How far apart two angles are, the short way round.
fn angle_gap(a: f64, b: f64) -> f64 {
    normalise_angle(a - b).abs()
}

/// The source of a text object: the string and its size. The rendered outlines
/// are the object's `ShapeData`; regenerating them from this is how editing the
/// words works. See [`crate::Object::text`].
#[derive(Debug, Clone, PartialEq)]
pub struct TextData {
    pub content: String,
    /// Nominal glyph height, in document units.
    pub size: f64,
    /// Font family to render with, e.g. "Nirmala UI" for Hindi. `None` uses a
    /// system default, so old documents and the default Text tool still work.
    pub font: Option<String>,
    /// **Which cut of the family** — bold, italic, both or neither.
    ///
    /// A choice, not a face: a document that named the face would not find it
    /// again on a machine that spells the same weight differently. Regular for
    /// every document written before there was a choice.
    pub style: buzz_text::FontStyle,
    /// How the lines line up with each other. Only visible on more than one.
    pub align: buzz_text::TextAlign,
    /// **Per-character styling** — a character or run of characters set apart
    /// from the rest, overriding whichever of bold, italic, size, colour or
    /// font it names. Sorted by `start`, non-overlapping, and present only
    /// where a run actually differs from the base above.
    ///
    /// Empty for every text object as it always was — today's uniform text —
    /// which is exactly what makes an old document open unchanged. See
    /// [`crate::Object::text`] for how a text object with runs is represented.
    pub runs: Vec<TextRun>,
}

impl TextData {
    /// Plain text: the words, a size, and a family to set them in.
    pub fn new(content: impl Into<String>, size: f64, font: Option<String>) -> Self {
        Self {
            content: content.into(),
            size,
            font,
            style: buzz_text::FontStyle::REGULAR,
            align: buzz_text::TextAlign::Left,
            runs: Vec::new(),
        }
    }
}

/// **One run of per-character styling on a [`TextData`]**, overriding the
/// base wherever it names something — see [`TextData::runs`].
///
/// Only the fields a selection was actually given are set: bolding a
/// selection that was already italic must not silently un-italicise it, so
/// each choice is recorded (or not) on its own rather than as one baked-in
/// style.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextRun {
    /// Char range into `TextData::content` (`chars()` indices), half-open.
    pub start: usize,
    pub end: usize,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub size: Option<f64>,
    pub color: Option<Color>,
    pub font: Option<String>,
}

/// **Apply one style change to `[start, end)` of `runs`**, splitting and
/// merging so the result stays sorted, non-overlapping and records only what
/// actually differs from the base — see [`TextData::runs`].
///
/// `mutate` sets the one field a UI button or picker is asking for (bold,
/// italic, size, colour or font); everything else on each affected run is
/// left exactly as it was. A cell the edit does not reach keeps whatever run
/// already covered it (or none); a cell inside `[start, end)` that ends up
/// with every field unset — because `mutate` cleared the one thing that made
/// it a run — is dropped, since a run recording nothing is not a run.
pub fn restyle_runs(
    runs: &[TextRun],
    content_len: usize,
    start: usize,
    end: usize,
    mutate: impl Fn(&mut TextRun),
) -> Vec<TextRun> {
    let start = start.min(content_len);
    let end = end.min(content_len);
    if start >= end {
        return runs.to_vec();
    }

    // Every boundary already in play — the edit's own, and every existing
    // run's — so no cell this walks straddles one of them.
    let mut points: Vec<usize> = vec![0, content_len, start, end];
    for r in runs {
        points.push(r.start.min(content_len));
        points.push(r.end.min(content_len));
    }
    points.sort_unstable();
    points.dedup();

    let mut out: Vec<TextRun> = Vec::new();
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        if a >= b {
            continue;
        }
        let mut run = runs
            .iter()
            .find(|r| r.start <= a && r.end >= b)
            .cloned()
            .unwrap_or_default();
        run.start = a;
        run.end = b;
        if a >= start && b <= end {
            mutate(&mut run);
        }
        out.push(run);
    }
    prune_and_merge_runs(out)
}

/// **Fill every gap `TextData::runs` leaves against the base**, so the result
/// is a full, gapless, sorted partition of `content` — one entry per
/// contiguous segment, paired with the colour it paints in (a run's own, or
/// `base_color` where nothing overrides it). What
/// [`buzz_text::outline_runs`] lays out and the editor
/// turns into one shape per segment.
pub fn partition_text_runs(
    content: &str,
    base_size: f64,
    base_font: Option<&str>,
    base_style: buzz_text::FontStyle,
    base_color: Color,
    runs: &[TextRun],
) -> Vec<(buzz_text::TextSpan, Color)> {
    let len = content.chars().count();
    if len == 0 {
        return Vec::new();
    }
    let mut sorted: Vec<&TextRun> = runs.iter().collect();
    sorted.sort_by_key(|r| r.start);

    let base_span = |start: usize, end: usize| {
        (
            buzz_text::TextSpan {
                start,
                end,
                size: base_size,
                font: base_font.map(str::to_string),
                style: base_style,
            },
            base_color,
        )
    };

    let mut out = Vec::new();
    let mut at = 0usize;
    for run in sorted {
        let start = run.start.min(len);
        let end = run.end.min(len);
        if start > at {
            out.push(base_span(at, start));
        }
        if end > start {
            out.push((
                buzz_text::TextSpan {
                    start,
                    end,
                    size: run.size.unwrap_or(base_size),
                    font: run.font.clone().or_else(|| base_font.map(str::to_string)),
                    style: buzz_text::FontStyle::new(
                        run.bold.unwrap_or(base_style.bold),
                        run.italic.unwrap_or(base_style.italic),
                    ),
                },
                run.color.unwrap_or(base_color),
            ));
            at = at.max(end);
        }
    }
    if at < len {
        out.push(base_span(at, len));
    }
    out
}

/// Drop a run left recording nothing, then fuse adjacent runs that ended up
/// styled identically — the two ways [`restyle_runs`] can leave the list
/// longer than it needs to be.
fn prune_and_merge_runs(runs: Vec<TextRun>) -> Vec<TextRun> {
    let mut runs: Vec<TextRun> = runs
        .into_iter()
        .filter(|r| {
            r.bold.is_some()
                || r.italic.is_some()
                || r.size.is_some()
                || r.color.is_some()
                || r.font.is_some()
        })
        .collect();
    runs.sort_by_key(|r| r.start);

    let mut merged: Vec<TextRun> = Vec::with_capacity(runs.len());
    for run in runs {
        if let Some(last) = merged.last_mut()
            && last.end == run.start
            && last.bold == run.bold
            && last.italic == run.italic
            && last.size == run.size
            && last.color == run.color
            && last.font == run.font
        {
            last.end = run.end;
            continue;
        }
        merged.push(run);
    }
    merged
}

/// **Carry `runs` across a content edit**, from `old` to `new`, so a run's
/// indices still point at the same letters after a keystroke.
///
/// The edit is found as the longest common prefix and suffix around whatever
/// changed in the middle — a simple diff, not a real edit history, but enough
/// to place the boundary: a run entirely before it is untouched, one entirely
/// after it shifts by however much the middle grew or shrank, and one that
/// overlaps it is pulled back (an end) or pushed forward (a start) to just
/// outside it, so newly typed text defaults to plain rather than inheriting
/// half of whatever run it landed in the middle of. A run left with nothing
/// inside it is dropped.
pub fn shift_runs_for_edit(old: &str, new: &str, runs: &[TextRun]) -> Vec<TextRun> {
    let old_chars: Vec<char> = old.chars().collect();
    let new_chars: Vec<char> = new.chars().collect();

    let max_common = old_chars.len().min(new_chars.len());
    let prefix = old_chars
        .iter()
        .zip(new_chars.iter())
        .take(max_common)
        .take_while(|(a, b)| a == b)
        .count();
    let max_suffix = (old_chars.len() - prefix).min(new_chars.len() - prefix);
    let suffix = old_chars[prefix..]
        .iter()
        .rev()
        .zip(new_chars[prefix..].iter().rev())
        .take(max_suffix)
        .take_while(|(a, b)| a == b)
        .count();

    let old_removed_end = old_chars.len() - suffix;
    let new_removed_end = new_chars.len() - suffix;
    let delta = new_removed_end as i64 - old_removed_end as i64;

    let shift_start = |pos: usize| -> usize {
        if pos <= prefix {
            pos
        } else if pos < old_removed_end {
            new_removed_end
        } else {
            (pos as i64 + delta).max(0) as usize
        }
    };
    let shift_end = |pos: usize| -> usize {
        if pos <= prefix {
            pos
        } else if pos <= old_removed_end {
            prefix
        } else {
            (pos as i64 + delta).max(0) as usize
        }
    };

    let mut out: Vec<TextRun> = runs
        .iter()
        .map(|r| {
            let mut r = r.clone();
            r.start = shift_start(r.start);
            r.end = shift_end(r.end);
            r
        })
        .filter(|r| r.end > r.start)
        .collect();
    out.sort_by_key(|r| r.start);
    out
}

impl Object {
    /// **Loose artwork rather than an object**: a brush stroke, a line, a shape
    /// drawn straight onto the layer. Not loose: a symbol, a group, a rig, a
    /// text, a placed picture, and a shape drawn as a drawing object, which
    /// Animate calls objects too — but a single stroke stays a stroke whichever
    /// mode it was drawn in. What the Shadow layer passes over unless it is set
    /// to [`crate::ShadowCasters::Everything`].
    pub fn is_loose_artwork(&self) -> bool {
        let ObjectKind::Shape(shape) = &self.kind else {
            return false;
        };
        if self.text.is_some() {
            return false;
        }
        if let Some(crate::Paint::Image(image)) = shape.fill.as_ref().map(|f| &f.paint) {
            // A soft brush's stroke is a painted picture; a photo is not.
            return image.asset.painted;
        }
        !self.drawing_object || self.brush.is_some() || shape.fill.is_none()
    }

    /// **The spine this brush stroke was drawn from**, while it still describes
    /// the artwork — `None` once the outline has been edited any other way, or
    /// for anything that was never a brush stroke.
    pub fn brush_spine(&self) -> Option<&buzz_geom::BrushSpine> {
        let spine = self.brush.as_deref()?;
        match &self.kind {
            ObjectKind::Shape(shape) if spine.describes(&shape.path) => Some(spine),
            _ => None,
        }
    }

    /// **Rebuild this brush stroke from its spine**, changed by `f` — wider,
    /// smoother, straighter, another taper. The outline is replaced and the new
    /// spine kept with it, so the stroke can be changed again; a gradient fill
    /// is carried onto the new bounds. Returns `false`, changing nothing, for
    /// anything that is not a brush stroke with a spine that still describes it.
    pub fn rebuild_brush(
        &mut self,
        f: impl FnOnce(&buzz_geom::BrushSpine) -> (buzz_geom::BrushSpine, BezPath),
    ) -> bool {
        let Some((spine, path)) = self.brush_spine().map(f) else {
            return false;
        };
        if path.elements().is_empty() {
            return false;
        }
        let ObjectKind::Shape(shape) = &mut self.kind else {
            return false;
        };
        if let Some(FillSpec {
            paint: Paint::Gradient(g),
            ..
        }) = shape.fill.as_mut()
        {
            let (before, after) = (shape.path.bounding_box(), path.bounding_box());
            if before.width() > 0.0 && before.height() > 0.0 {
                let fit = Affine::translate(after.origin().to_vec2())
                    * Affine::scale_non_uniform(
                        after.width() / before.width(),
                        after.height() / before.height(),
                    )
                    * Affine::translate(-before.origin().to_vec2());
                let g = Arc::make_mut(g);
                g.transform = fit * g.transform;
            }
        }
        shape.path = path;
        self.brush = Some(Arc::new(spine));
        true
    }

    pub fn shape(id: ObjectId, shape: ShapeData) -> Self {
        Self {
            id,
            name: None,
            transform: Affine::IDENTITY,
            kind: ObjectKind::Shape(shape),
            locked: false,
            visible: true,
            filters: Vec::new(),
            blend: buzz_fx::Blend::Normal,
            spatial: Default::default(),
            pivot: None,
            modifiers: Vec::new(),
            text: None,
            turnaround: Turnaround::default(),
            drawing_object: false,
            brush: None,
        }
    }

    pub fn group(id: ObjectId, children: Vec<Arc<Object>>) -> Self {
        Self {
            id,
            name: None,
            transform: Affine::IDENTITY,
            kind: ObjectKind::Group(children),
            locked: false,
            visible: true,
            filters: Vec::new(),
            blend: buzz_fx::Blend::Normal,
            spatial: Default::default(),
            pivot: None,
            modifiers: Vec::new(),
            text: None,
            turnaround: Turnaround::default(),
            drawing_object: false,
            brush: None,
        }
    }

    pub fn with_transform(mut self, transform: Affine) -> Self {
        self.transform = transform;
        self
    }

    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Bounds in the object's own space, before [`Self::transform`].
    pub fn local_bounds(&self) -> Rect {
        match &self.kind {
            ObjectKind::Shape(s) => {
                let mut bb = s.path.bounding_box();
                // A stroke extends beyond the path; selection handles and
                // culling both need the painted extent, not the geometric one.
                if let Some(stroke) = &s.stroke
                    && !stroke.hairline
                {
                    let half = stroke.width * 0.5;
                    bb = bb.inflate(half, half);
                }
                bb
            }
            ObjectKind::Group(children) => children
                .iter()
                .map(|c| c.bounds())
                .reduce(|a, b| a.union(b))
                .unwrap_or(Rect::ZERO),
            // An instance's extent depends on the library, which is not
            // reachable from here. Callers that need real bounds resolve them
            // through `Scene::instance_bounds`; this keeps hit-testing and
            // culling from silently treating an instance as empty.
            ObjectKind::Instance(_) => Rect::new(-1.0, -1.0, 1.0, 1.0),
            // Rigged artwork is measured **posed**: the bounds of a bent arm
            // are not the bounds it was drawn at, and selection handles left
            // behind where the artwork used to be are worse than none.
            ObjectKind::Armature(rig) => rig.local_bounds(),
            ObjectKind::Warp(warp) => warp.local_bounds(),
        }
    }

    /// Bounds after this object's own transform.
    /// The transformation point in the object's own space, when it does not
    /// need the library to work out.
    ///
    /// An instance measures nothing on its own — [`Object::local_bounds`]
    /// returns a placeholder for one — so anything holding a scene should use
    /// [`crate::Scene::pivot_local_of`], which resolves it properly.
    pub fn pivot_local(&self) -> Point {
        self.pivot.unwrap_or_else(|| self.local_bounds().center())
    }

    pub fn bounds(&self) -> Rect {
        let local = self.local_bounds();
        if local == Rect::ZERO {
            return local;
        }
        transform_rect(self.transform, local)
    }

    /// Flatten to `(accumulated transform, shape)` pairs in paint order.
    ///
    /// Groups nest arbitrarily, so both rendering and hit-testing need the
    /// resolved world transform of every leaf. Collecting once avoids walking
    /// the tree separately for each.
    pub fn flatten(&self, parent: Affine, out: &mut Vec<(Affine, ShapeData)>) {
        if !self.visible {
            return;
        }
        let world = parent * self.transform;
        match &self.kind {
            ObjectKind::Shape(s) => out.push((world, s.clone())),
            ObjectKind::Group(children) => {
                for child in children {
                    child.flatten(world, out);
                }
            }
            // Instances need the library to resolve, so they are skipped here
            // and expanded by the renderer, which has it.
            ObjectKind::Instance(_) => {}
            // Rigged artwork flattens to what it currently *looks* like, which
            // is what every caller means: the renderer, hit-testing and
            // culling all want the posed artwork, never the drawn one.
            ObjectKind::Armature(rig) => {
                for part in rig.posed() {
                    part.flatten(world, out);
                }
            }
            ObjectKind::Warp(warp) => out.push((world, warp.warped())),
        }
    }

    /// Number of leaf shapes, for diagnostics and progress reporting.
    pub fn shape_count(&self) -> usize {
        match &self.kind {
            ObjectKind::Shape(_) => 1,
            ObjectKind::Group(children) => children.iter().map(|c| c.shape_count()).sum(),
            ObjectKind::Instance(_) => 1,
            ObjectKind::Armature(rig) => rig.parts.iter().map(|p| p.artwork.shape_count()).sum(),
            ObjectKind::Warp(_) => 1,
        }
    }

    /// The symbol this object instantiates, if it is an instance.
    pub fn instance(&self) -> Option<&crate::symbol::SymbolInstance> {
        match &self.kind {
            ObjectKind::Instance(i) => Some(i),
            _ => None,
        }
    }

    /// Place a library symbol.
    pub fn instance_of(id: ObjectId, symbol: crate::symbol::SymbolId) -> Self {
        Self {
            id,
            name: None,
            transform: Affine::IDENTITY,
            kind: ObjectKind::Instance(crate::symbol::SymbolInstance::new(symbol)),
            locked: false,
            visible: true,
            filters: Vec::new(),
            blend: buzz_fx::Blend::Normal,
            spatial: Default::default(),
            pivot: None,
            modifiers: Vec::new(),
            text: None,
            turnaround: Turnaround::default(),
            drawing_object: false,
            brush: None,
        }
    }
}

/// Bounding box of a transformed rectangle.
///
/// Rotation means the transformed corners are not axis-aligned, so this takes
/// the bounds of all four rather than transforming two opposite corners — a
/// classic source of clipped-off geometry.
pub fn transform_rect(t: Affine, r: Rect) -> Rect {
    let corners = [
        t * Point::new(r.x0, r.y0),
        t * Point::new(r.x1, r.y0),
        t * Point::new(r.x1, r.y1),
        t * Point::new(r.x0, r.y1),
    ];
    let mut out = Rect::from_points(corners[0], corners[1]);
    for c in &corners[2..] {
        out = out.union_pt(*c);
    }
    out
}

#[cfg(test)]
mod turnaround_tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, PI};

    fn drawing(id: u64) -> Arc<Object> {
        Arc::new(Object::shape(
            ObjectId(id),
            ShapeData::filled(buzz_geom::BezPath::new(), peniko::Color::BLACK),
        ))
    }

    #[test]
    fn an_object_with_no_turnaround_is_always_its_own_front() {
        let turnaround = Turnaround::default();
        for yaw in [0.0, 1.0, PI, -2.0, 6.0] {
            assert!(turnaround.view_at(yaw).is_none(), "at {yaw}");
        }
    }

    #[test]
    fn the_front_holds_until_another_view_is_nearer() {
        let mut turnaround = Turnaround::default();
        turnaround.set(PI, drawing(2));

        assert!(turnaround.view_at(0.0).is_none(), "facing forwards");
        assert!(turnaround.view_at(1.0).is_none(), "barely turned");
        assert!(
            turnaround.view_at(PI - 0.1).is_some(),
            "nearly backwards is the back"
        );
        assert!(turnaround.view_at(PI).is_some(), "and so is backwards");
    }

    /// The point of the leftover angle: a back view on an object facing exactly
    /// backwards is square to the camera, not foreshortened to nothing.
    #[test]
    fn a_matched_view_has_no_turn_left_over() {
        let mut turnaround = Turnaround::default();
        turnaround.set(PI, drawing(2));
        let (_, residual) = turnaround.view_at(PI).expect("the back");
        assert!(residual.abs() < 1e-9, "no turn left, got {residual}");
    }

    /// And a profile at ninety degrees is visible at all — the object's own
    /// plane is edge-on there.
    #[test]
    fn a_profile_is_drawn_square_when_the_object_is_side_on() {
        let mut turnaround = Turnaround::default();
        turnaround.set(FRAC_PI_2, drawing(3));
        let (_, residual) = turnaround.view_at(FRAC_PI_2).expect("the profile");
        assert!(residual.abs() < 1e-9);

        // Part way to it, the profile is chosen and the rest of the turn
        // foreshortens it.
        let (_, partial) = turnaround
            .view_at(FRAC_PI_2 - 0.3)
            .expect("nearer the profile than the front");
        assert!((partial + 0.3).abs() < 1e-9, "got {partial}");
    }

    #[test]
    fn the_nearest_view_wins_the_short_way_round() {
        let mut turnaround = Turnaround::default();
        turnaround.set(FRAC_PI_2, drawing(3));
        turnaround.set(-FRAC_PI_2, drawing(4));
        turnaround.set(PI, drawing(2));

        let id = |yaw: f64| {
            turnaround
                .view_at(yaw)
                .map(|(d, _)| d.id.0)
                .expect("some view")
        };
        assert_eq!(id(1.4), 3, "just short of the right profile");
        assert_eq!(id(-1.4), 4, "and the left one");
        assert_eq!(id(3.0), 2, "nearly backwards");
        // Past PI it wraps: -3.0 is nearer the back than either profile.
        assert_eq!(id(-3.0), 2, "the short way round");
    }

    #[test]
    fn a_view_at_the_front_is_refused() {
        let mut turnaround = Turnaround::default();
        assert!(!turnaround.set(0.0, drawing(2)), "that view is the object");
        assert!(!turnaround.set(0.001, drawing(2)), "and so is this one");
        assert!(turnaround.is_empty());
    }

    #[test]
    fn setting_the_same_angle_twice_replaces_it() {
        let mut turnaround = Turnaround::default();
        turnaround.set(PI, drawing(2));
        turnaround.set(PI, drawing(5));
        assert_eq!(turnaround.views().len(), 1);
        assert_eq!(turnaround.back().expect("a back").id.0, 5);
    }

    #[test]
    fn an_angle_is_stored_the_short_way_round() {
        let mut turnaround = Turnaround::default();
        // Three full turns plus a half is still a half.
        turnaround.set(PI + std::f64::consts::TAU * 3.0, drawing(2));
        assert!(turnaround.back().is_some(), "it is still the back view");
    }

    #[test]
    fn removing_takes_the_nearest_one() {
        let mut turnaround = Turnaround::default();
        turnaround.set(FRAC_PI_2, drawing(3));
        turnaround.set(PI, drawing(2));
        assert!(turnaround.remove_nearest(1.4));
        assert_eq!(turnaround.views().len(), 1);
        assert!(
            turnaround.back().is_some(),
            "the profile went, not the back"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Rect as KRect;

    fn square(x: f64, y: f64, size: f64) -> BezPath {
        KRect::new(x, y, x + size, y + size).to_path(1e-9)
    }

    fn shape_at(id: u64, x: f64, y: f64) -> Object {
        Object::shape(
            ObjectId(id),
            ShapeData::filled(square(x, y, 10.0), Color::WHITE),
        )
    }

    #[test]
    fn shape_bounds_follow_the_transform() {
        let o = shape_at(1, 0.0, 0.0).with_transform(Affine::translate((100.0, 50.0)));
        let bb = o.bounds();
        assert!(
            (bb.x0 - 100.0).abs() < 1e-9 && (bb.y0 - 50.0).abs() < 1e-9,
            "{bb:?}"
        );
        assert!((bb.width() - 10.0).abs() < 1e-9);
    }

    /// A rotated rectangle's bounds must cover all four corners.
    #[test]
    fn rotation_expands_bounds_correctly() {
        let o = shape_at(1, -5.0, -5.0).with_transform(Affine::rotate(std::f64::consts::FRAC_PI_4));
        let bb = o.bounds();
        let expected = 10.0 * std::f64::consts::SQRT_2;
        assert!(
            (bb.width() - expected).abs() < 1e-6,
            "45-degree rotation should widen 10 to {expected}, got {}",
            bb.width()
        );
    }

    #[test]
    fn stroke_width_is_included_in_bounds() {
        let plain = Object::shape(
            ObjectId(1),
            ShapeData::filled(square(0.0, 0.0, 10.0), Color::WHITE),
        );
        let stroked = Object::shape(
            ObjectId(2),
            ShapeData::stroked(square(0.0, 0.0, 10.0), Color::WHITE, 4.0),
        );
        assert!((plain.bounds().width() - 10.0).abs() < 1e-9);
        assert!(
            (stroked.bounds().width() - 14.0).abs() < 1e-9,
            "a width-4 stroke should add 2 each side, got {}",
            stroked.bounds().width()
        );
    }

    #[test]
    fn solid_dash_borrows_the_path_unchanged() {
        let stroke = StrokeSpec::new(Color::BLACK, 4.0);
        let path = square(0.0, 0.0, 10.0);
        let dashed = stroke.dashed(&path, stroke.width);
        assert!(matches!(dashed, std::borrow::Cow::Borrowed(_)));
        assert_eq!(dashed.as_ref(), &path);
    }

    #[test]
    fn dashed_and_dotted_cut_the_path_up() {
        let path = {
            let mut p = BezPath::new();
            p.move_to(kurbo::Point::new(0.0, 0.0));
            p.line_to(kurbo::Point::new(100.0, 0.0));
            p
        };
        let mut dashed = StrokeSpec::new(Color::BLACK, 1.0);
        dashed.dash = StrokeDash::Dashed;
        let dashed_path = dashed.dashed(&path, dashed.width);
        assert!(matches!(dashed_path, std::borrow::Cow::Owned(_)));
        assert!(dashed_path.segments().count() > 1, "a dashed line should be cut into several pieces");

        let mut dotted = StrokeSpec::new(Color::BLACK, 1.0);
        dotted.dash = StrokeDash::Dotted;
        let dotted_path = dotted.dashed(&path, dotted.width);
        assert!(matches!(dotted_path, std::borrow::Cow::Owned(_)));
        assert!(dotted_path.segments().count() > 1, "a dotted line should be cut into several pieces");
    }

    /// The behaviour build-up exists for: two translucent strokes at 0.2 and
    /// 0.3 overlap at exactly 0.5, not the 0.44 ordinary compositing gives.
    #[test]
    fn build_up_adds_opacities_where_normal_compositing_does_not() {
        let under = 0.2;
        let over = 0.3;

        let additive = PaintBlend::Additive.combine_alpha(under, over);
        assert!(
            (additive - 0.5).abs() < 1e-12,
            "0.2 and 0.3 should build up to 0.5, got {additive}"
        );

        let normal = PaintBlend::Normal.combine_alpha(under, over);
        assert!(
            (normal - 0.44).abs() < 1e-12,
            "ordinary compositing gives 0.2 + 0.3x0.8 = 0.44, got {normal}"
        );
    }

    /// Opacity cannot exceed fully opaque however much paint is laid down.
    #[test]
    fn build_up_saturates_at_opaque_rather_than_overflowing() {
        assert_eq!(PaintBlend::Additive.combine_alpha(0.6, 0.7), 1.0);
        assert_eq!(PaintBlend::Additive.combine_alpha(1.0, 1.0), 1.0);

        // And out-of-range input is clamped rather than believed.
        assert_eq!(PaintBlend::Additive.combine_alpha(-5.0, 0.25), 0.25);
        assert_eq!(PaintBlend::Normal.combine_alpha(2.0, 0.5), 1.0);
    }

    /// Painting onto nothing gives back exactly what was painted, in either
    /// mode — the two only differ where they overlap something.
    #[test]
    fn painting_on_empty_canvas_is_the_same_in_both_modes() {
        for alpha in [0.0, 0.15, 0.5, 1.0] {
            assert_eq!(PaintBlend::Normal.combine_alpha(0.0, alpha), alpha);
            assert_eq!(PaintBlend::Additive.combine_alpha(0.0, alpha), alpha);
        }
    }

    /// Repeated strokes build up linearly, which is what makes working over an
    /// area deepen it predictably.
    #[test]
    fn repeated_build_up_strokes_accumulate_in_equal_steps() {
        let mut alpha = 0.0;
        for expected in [0.2, 0.4, 0.6, 0.8, 1.0] {
            alpha = PaintBlend::Additive.combine_alpha(alpha, 0.2);
            assert!(
                (alpha - expected).abs() < 1e-12,
                "got {alpha}, want {expected}"
            );
        }
        // The sixth stroke can add nothing; it is already opaque.
        assert_eq!(PaintBlend::Additive.combine_alpha(alpha, 0.2), 1.0);
    }

    #[test]
    fn shapes_composite_normally_unless_asked_otherwise() {
        let plain = ShapeData::filled(square(0.0, 0.0, 1.0), Color::BLACK);
        assert_eq!(plain.blend, PaintBlend::Normal);
        assert!(!plain.blend.is_additive());

        let built = plain.with_blend(PaintBlend::Additive);
        assert!(built.blend.is_additive());
        assert_eq!(built.blend.label(), "Build Up");
    }

    #[test]
    fn hairline_strokes_do_not_inflate_bounds() {
        let o = Object::shape(
            ObjectId(1),
            ShapeData {
                path: square(0.0, 0.0, 10.0),
                fill: None,
                stroke: Some(StrokeSpec::hairline(Color::WHITE)),
                blend: PaintBlend::Normal,
            },
        );
        // A hairline is a screen-space width; it has no document-space extent.
        assert!((o.bounds().width() - 10.0).abs() < 1e-9);
    }

    #[test]
    fn group_bounds_enclose_all_children() {
        let g = Object::group(
            ObjectId(10),
            vec![
                Arc::new(shape_at(1, 0.0, 0.0)),
                Arc::new(shape_at(2, 100.0, 100.0)),
            ],
        );
        let bb = g.bounds();
        assert!(
            (bb.x0 - 0.0).abs() < 1e-9 && (bb.x1 - 110.0).abs() < 1e-9,
            "{bb:?}"
        );
    }

    #[test]
    fn nested_transforms_accumulate() {
        let inner = Arc::new(shape_at(1, 0.0, 0.0).with_transform(Affine::translate((10.0, 0.0))));
        let group = Object::group(ObjectId(10), vec![inner])
            .with_transform(Affine::translate((100.0, 0.0)));

        let mut leaves = Vec::new();
        group.flatten(Affine::IDENTITY, &mut leaves);
        assert_eq!(leaves.len(), 1);

        let world = leaves[0].0;
        let origin = world * Point::new(0.0, 0.0);
        assert!(
            (origin.x - 110.0).abs() < 1e-9,
            "transforms should compose to 110, got {}",
            origin.x
        );
    }

    #[test]
    fn invisible_objects_are_skipped_when_flattening() {
        let mut hidden = shape_at(1, 0.0, 0.0);
        hidden.visible = false;
        let g = Object::group(
            ObjectId(10),
            vec![Arc::new(hidden), Arc::new(shape_at(2, 20.0, 0.0))],
        );

        let mut leaves = Vec::new();
        g.flatten(Affine::IDENTITY, &mut leaves);
        assert_eq!(leaves.len(), 1, "the hidden child should not be emitted");
    }

    #[test]
    fn deeply_nested_groups_flatten_and_count() {
        let leaf = Arc::new(shape_at(1, 0.0, 0.0));
        let mut node = Arc::new(Object::group(ObjectId(100), vec![leaf]));
        for i in 0..8 {
            node = Arc::new(Object::group(ObjectId(200 + i), vec![node]));
        }
        assert_eq!(node.shape_count(), 1);

        let mut leaves = Vec::new();
        node.flatten(Affine::IDENTITY, &mut leaves);
        assert_eq!(leaves.len(), 1);
    }

    #[test]
    fn an_empty_group_has_zero_bounds_and_no_leaves() {
        let g = Object::group(ObjectId(1), vec![]);
        assert_eq!(g.bounds(), Rect::ZERO);
        assert_eq!(g.shape_count(), 0);

        let mut leaves = Vec::new();
        g.flatten(Affine::IDENTITY, &mut leaves);
        assert!(leaves.is_empty());
    }

    /// Structural sharing: cloning must not deep-copy children.
    #[test]
    fn cloning_shares_children_rather_than_copying_them() {
        let child = Arc::new(shape_at(1, 0.0, 0.0));
        let group = Object::group(ObjectId(10), vec![Arc::clone(&child)]);

        let before = Arc::strong_count(&child);
        let copy = group.clone();
        let after = Arc::strong_count(&child);

        assert_eq!(
            after,
            before + 1,
            "cloning a group should add one reference, not duplicate the child"
        );
        assert_eq!(group, copy);
    }
}

#[cfg(test)]
mod text_run_tests {
    use super::*;

    /// Bolding a range with no existing runs creates exactly one, covering
    /// only that range and nothing else.
    #[test]
    fn styling_a_plain_range_creates_one_run() {
        let runs = restyle_runs(&[], 10, 2, 5, |r| r.bold = Some(true));
        assert_eq!(
            runs,
            vec![TextRun {
                start: 2,
                end: 5,
                bold: Some(true),
                ..Default::default()
            }]
        );
    }

    /// Bolding a range that sits astride an existing run splits it: the part
    /// outside the new range keeps its old style, the part inside gains bold
    /// alongside whatever it already had.
    #[test]
    fn styling_a_range_splits_and_merges_around_existing_runs() {
        let existing = vec![TextRun {
            start: 0,
            end: 6,
            italic: Some(true),
            ..Default::default()
        }];
        let runs = restyle_runs(&existing, 10, 3, 6, |r| r.bold = Some(true));
        assert_eq!(
            runs,
            vec![
                TextRun {
                    start: 0,
                    end: 3,
                    italic: Some(true),
                    ..Default::default()
                },
                TextRun {
                    start: 3,
                    end: 6,
                    italic: Some(true),
                    bold: Some(true),
                    ..Default::default()
                },
            ]
        );
    }

    /// Un-setting the one field a run recorded drops the run entirely — a run
    /// that records nothing is not a run.
    #[test]
    fn clearing_a_runs_only_field_drops_it() {
        let existing = vec![TextRun {
            start: 0,
            end: 4,
            bold: Some(true),
            ..Default::default()
        }];
        let runs = restyle_runs(&existing, 10, 0, 4, |r| r.bold = Some(false));
        // bold(false) still differs from an unset base in general, so record
        // it — but explicitly clearing it back to "unset" drops the run.
        assert_eq!(runs[0].bold, Some(false));

        let runs = restyle_runs(&runs, 10, 0, 4, |r| r.bold = None);
        assert!(runs.is_empty(), "a run recording nothing must not survive");
    }

    /// Two adjacent runs that end up styled identically fuse into one.
    #[test]
    fn adjacent_identically_styled_runs_merge() {
        let runs = restyle_runs(&[], 10, 0, 5, |r| r.bold = Some(true));
        let runs = restyle_runs(&runs, 10, 5, 10, |r| r.bold = Some(true));
        assert_eq!(
            runs,
            vec![TextRun {
                start: 0,
                end: 10,
                bold: Some(true),
                ..Default::default()
            }]
        );
    }

    /// Typing after every run leaves them exactly where they were.
    #[test]
    fn typing_after_every_run_leaves_them_untouched() {
        let runs = vec![TextRun {
            start: 0,
            end: 3,
            bold: Some(true),
            ..Default::default()
        }];
        let shifted = shift_runs_for_edit("Hi there", "Hi there!", &runs);
        assert_eq!(shifted, runs);
    }

    /// Inserting text before a run shifts it forward by however much was
    /// inserted, without changing its length.
    #[test]
    fn inserting_before_a_run_shifts_it_forward() {
        let runs = vec![TextRun {
            start: 3,
            end: 6,
            bold: Some(true),
            ..Default::default()
        }];
        // "Hi there" -> "Hi, there": one character (",") inserted at index 2,
        // so "the" (old indices 3..6) is now one character further along.
        let shifted = shift_runs_for_edit("Hi there", "Hi, there", &runs);
        assert_eq!(
            shifted,
            vec![TextRun {
                start: 4,
                end: 7,
                bold: Some(true),
                ..Default::default()
            }]
        );
    }

    /// Deleting a whole run along with the edit leaves nothing behind.
    #[test]
    fn deleting_a_runs_own_text_drops_it() {
        let runs = vec![TextRun {
            start: 3,
            end: 8,
            bold: Some(true),
            ..Default::default()
        }];
        // "Hi there!" -> "Hi !": "there" (indices 3..8) removed outright.
        let shifted = shift_runs_for_edit("Hi there!", "Hi !", &runs);
        assert!(shifted.is_empty());
    }

    /// Text typed right after a run does not inherit it — the run stays
    /// exactly where it was, it does not grow to cover what follows.
    #[test]
    fn a_run_does_not_grow_over_text_typed_right_after_it() {
        let runs = vec![TextRun {
            start: 0,
            end: 2,
            bold: Some(true),
            ..Default::default()
        }];
        let shifted = shift_runs_for_edit("Hi", "Hi!!", &runs);
        assert_eq!(shifted, runs, "typing after it must leave it untouched");
    }
}
