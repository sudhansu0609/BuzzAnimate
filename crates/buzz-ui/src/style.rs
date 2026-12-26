//! The current drawing style, and Animate's two drawing models.
//!
//! # Merge Shape versus Object Drawing
//!
//! This is the Animate behaviour newcomers find strangest and long-time users
//! rely on constantly, so it is modelled explicitly rather than left implicit.
//!
//! * **Merge Shape** (the default). Raw shapes on the same layer interact
//!   destructively. Draw a red circle over a red square and they fuse into one
//!   shape. Draw a *blue* circle over the red square and it cuts a
//!   circle-shaped hole out of the red. This is why `buzz-geom`'s boolean
//!   operations exist.
//! * **Object Drawing** (the `J` toggle). Each shape stays a separate object
//!   and simply overlaps.
//!
//! Getting this wrong would make the drawing tools feel like a different
//! program.

use buzz_geom::Rect;
use buzz_scene::{Gradient, GradientKind, GradientStop, Paint};
use peniko::Color;
use serde::{Deserialize, Serialize};

/// How new shapes interact with what is already on the layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DrawingMode {
    /// Shapes merge and cut destructively. Animate's default.
    #[default]
    MergeShape,
    /// Every shape stays its own object.
    ObjectDrawing,
}

impl DrawingMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::MergeShape => "Merge Shape",
            Self::ObjectDrawing => "Object Drawing",
        }
    }

    pub fn toggled(self) -> Self {
        match self {
            Self::MergeShape => Self::ObjectDrawing,
            Self::ObjectDrawing => Self::MergeShape,
        }
    }
}

/// **Merge or Object Drawing, remembered per tool and per brush** — as
/// Animate remembers Object Drawing per tool.
///
/// `None` follows [`DrawStyle::drawing_mode`], so code (and tests) that set
/// the global still decide every slot nobody has chosen for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolDrawingModes {
    pub fluid: Option<DrawingMode>,
    pub normal: Option<DrawingMode>,
    pub raster: Option<DrawingMode>,
    pub pattern: Option<DrawingMode>,
    pub art: Option<DrawingMode>,
    pub effect: Option<DrawingMode>,
    pub wave: Option<DrawingMode>,
    pub pencil: Option<DrawingMode>,
    pub line: Option<DrawingMode>,
    pub pen: Option<DrawingMode>,
    pub rectangle: Option<DrawingMode>,
    pub oval: Option<DrawingMode>,
    pub polystar: Option<DrawingMode>,
}

impl Default for ToolDrawingModes {
    /// Effect and Wave start separate: that is how they always behaved.
    fn default() -> Self {
        Self {
            fluid: None,
            normal: None,
            raster: None,
            pattern: None,
            art: None,
            effect: Some(DrawingMode::ObjectDrawing),
            wave: Some(DrawingMode::ObjectDrawing),
            pencil: None,
            line: None,
            pen: None,
            rectangle: None,
            oval: None,
            polystar: None,
        }
    }
}

impl ToolDrawingModes {
    /// The slot for `tool` (and, for the Brush, its kind); `None` for tools
    /// that do not draw.
    pub fn slot_mut(
        &mut self,
        tool: crate::tools::ToolId,
        kind: crate::brush::BrushKind,
    ) -> Option<&mut Option<DrawingMode>> {
        use crate::brush::BrushKind as K;
        use crate::tools::ToolId as T;
        Some(match tool {
            T::Brush => match kind {
                K::Fluid => &mut self.fluid,
                K::Normal => &mut self.normal,
                K::Raster => &mut self.raster,
                K::Pattern => &mut self.pattern,
                K::Art => &mut self.art,
                K::Effect => &mut self.effect,
                K::Wave => &mut self.wave,
            },
            T::Pencil => &mut self.pencil,
            T::Line => &mut self.line,
            T::Pen => &mut self.pen,
            T::Rectangle => &mut self.rectangle,
            T::Oval => &mut self.oval,
            T::PolyStar => &mut self.polystar,
            _ => return None,
        })
    }

    pub fn get(
        &self,
        tool: crate::tools::ToolId,
        kind: crate::brush::BrushKind,
    ) -> Option<DrawingMode> {
        let mut copy = *self;
        copy.slot_mut(tool, kind).and_then(|slot| *slot)
    }
}

/// **Where a brush stroke is allowed to land** — Animate's brush modes.
///
/// A mode changed as often as the eraser's, and for the same reason: colouring
/// line art with a brush that paints over the lines means every slip costs a
/// line. Each mode is a clip applied to the finished stroke, so the preview is
/// the stroke as drawn and the commit is that stroke with the forbidden parts
/// taken away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PaintMode {
    /// Over everything: lines and fills alike.
    #[default]
    Normal,
    /// Over fills and empty stage, never over a line.
    Fills,
    /// Only where nothing is drawn yet: the stroke goes behind everything on
    /// the layer.
    Behind,
    /// Only inside the fills that are selected.
    Selection,
    /// Only inside the fill the stroke began on — colour inside the lines.
    Inside,
    /// **Colour between the lines, open or closed** (user 2026-11-22): under
    /// every line it crosses, replacing the colour it paints over — whole,
    /// where it covers most of a piece — and filling the small gaps it leaves
    /// beside the lines. For traced line art with many inner lines.
    ColourIn,
}

impl PaintMode {
    pub const ALL: [PaintMode; 6] = [
        Self::Normal,
        Self::Fills,
        Self::Behind,
        Self::Selection,
        Self::Inside,
        Self::ColourIn,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Paint normal",
            Self::Fills => "Paint fills",
            Self::Behind => "Paint behind",
            Self::Selection => "Paint selection",
            Self::Inside => "Paint inside",
            Self::ColourIn => "Colour in",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Normal => "Paint over lines and fills alike.",
            Self::Fills => "Paint over fills and empty areas, leaving the lines on top.",
            Self::Behind => "Paint only where nothing is drawn: the stroke goes behind the artwork.",
            Self::Selection => "Paint only inside the selected fills.",
            Self::Inside => {
                "Paint only inside the fill the stroke starts on \u{2014} never over its lines. \
                 Starting on empty stage paints behind."
            }
            Self::ColourIn => {
                "Colour between the lines, closed or open: the paint goes under every line, \
                 replaces the colour it paints over (a piece it mostly covers turns whole) and \
                 fills the little gaps left beside the lines."
            }
        }
    }
}

/// Stroke style options offered in the Properties panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StrokeKind {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

impl StrokeKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Solid => "Solid",
            Self::Dashed => "Dashed",
            Self::Dotted => "Dotted",
        }
    }
}

/// `buzz-ui` sees both the panel's own [`StrokeKind`] and `buzz-scene`'s
/// [`buzz_scene::StrokeDash`] (the object model's copy of the same three
/// choices, kept apart so neither crate depends on the other for it) — so the
/// conversion between them lives here.
impl From<StrokeKind> for buzz_scene::StrokeDash {
    fn from(kind: StrokeKind) -> Self {
        match kind {
            StrokeKind::Solid => Self::Solid,
            StrokeKind::Dashed => Self::Dashed,
            StrokeKind::Dotted => Self::Dotted,
        }
    }
}

impl From<buzz_scene::StrokeDash> for StrokeKind {
    fn from(dash: buzz_scene::StrokeDash) -> Self {
        match dash {
            buzz_scene::StrokeDash::Solid => Self::Solid,
            buzz_scene::StrokeDash::Dashed => Self::Dashed,
            buzz_scene::StrokeDash::Dotted => Self::Dotted,
        }
    }
}

/// Animate's Color panel "type": what a new fill is painted with.
///
/// Animate's list also has None and Bitmap fill. None is the `fill_enabled`
/// flag this already had; Bitmap is [`FillKind::Texture`], which paints a new
/// shape with a procedural tile instead of a colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FillKind {
    #[default]
    Solid,
    Linear,
    Radial,
    /// A procedural texture, tiled across whatever is drawn.
    ///
    /// The recipe is [`DrawStyle::fill_texture`]; the tile it has been baked
    /// into is [`DrawStyle::fill_texture_asset`], which the editor keeps in step
    /// because only the document can hold an image.
    Texture,
}

impl FillKind {
    /// Every fill kind, in menu order.
    pub const ALL: [FillKind; 4] = [
        FillKind::Solid,
        FillKind::Linear,
        FillKind::Radial,
        FillKind::Texture,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Solid => "Solid",
            Self::Linear => "Linear gradient",
            Self::Radial => "Radial gradient",
            Self::Texture => "Texture",
        }
    }

    pub fn gradient_kind(self) -> Option<GradientKind> {
        match self {
            Self::Solid | Self::Texture => None,
            Self::Linear => Some(GradientKind::Linear),
            Self::Radial => Some(GradientKind::Radial),
        }
    }
}

/// **A patch of the stage to paint with** (user 2026-12-09: "copy texture of
/// shirt and then use paint bucket tool or brush tool to paint in that
/// texture and design").
///
/// The Eyedropper, dragged over any artwork, renders what is seen in that box;
/// the patch is kept here as it was cut, so turning [`Self::seamless`] off or
/// on again rebuilds the tile from it rather than from a tile already blended.
/// The editor bakes the tile into the document (an image has to live there to
/// be saved) and keeps [`DrawStyle::fill_texture_asset`] in step.
#[derive(Debug, Clone, PartialEq)]
pub struct CopiedTexture {
    /// The patch as rendered, straight RGBA, `width * height * 4` long.
    pub pixels: std::sync::Arc<Vec<u8>>,
    pub width: u32,
    pub height: u32,
    /// How large the patch was on the stage, in document units: painted
    /// with, the texture keeps the size it had there.
    pub size: buzz_geom::Size,
    /// Cross-fade the edges so the tile repeats without a seam
    /// ([`buzz_scene::seamless_tile`]). On by default.
    pub seamless: bool,
    /// What the tile in the style was baked with: `Some(seamless)`, `None`
    /// until it is baked. The editor rebakes when it differs.
    pub baked: Option<bool>,
    /// The pattern recipe the style held when this was copied: a different
    /// one chosen in the panel since means a pattern is wanted again.
    pub recipe_then: buzz_scene::TextureRecipe,
}

impl CopiedTexture {
    /// The copied tile's pixels, made seamless if asked: `(width, height, rgba)`.
    pub fn tile(&self) -> (u32, u32, Vec<u8>) {
        if self.seamless {
            buzz_scene::seamless_tile(self.width, self.height, &self.pixels, buzz_scene::SEAMLESS_SHARE)
        } else {
            (self.width, self.height, self.pixels.as_ref().clone())
        }
    }

    /// One tile's size on a shape, in document units, for a tile `tile_w` by
    /// `tile_h` pixels baked from this patch: the patch's own scale, so the
    /// shirt's checks come out the size they were on the shirt.
    pub fn cell(&self, tile_w: u32, tile_h: u32) -> buzz_geom::Size {
        buzz_geom::Size::new(
            self.size.width * f64::from(tile_w) / f64::from(self.width.max(1)),
            self.size.height * f64::from(tile_h) / f64::from(self.height.max(1)),
        )
    }
}

/// The stroke and fill new shapes are drawn with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DrawStyle {
    pub stroke_color: Color,
    pub fill_color: Color,
    /// What a new fill is painted with.
    pub fill_kind: FillKind,
    /// The ramp a new gradient fill is given.
    ///
    /// Held **without a placement**: a gradient in the panel has no shape to
    /// sit on yet, so only the colours, their offsets and the spread mean
    /// anything. The transform is set when the gradient reaches a shape, by
    /// fitting it to that shape's bounds — which is what makes "draw a
    /// rectangle" produce a ramp across the rectangle rather than a ramp
    /// somewhere near the origin.
    pub fill_gradient: Gradient,
    /// The texture a new shape is filled with when [`FillKind::Texture`] is
    /// chosen.
    pub fill_texture: buzz_scene::TextureRecipe,
    /// **The tile that recipe has been baked into**, once the document holds it.
    ///
    /// Held here rather than made on the spot because an image has to live in
    /// the document's library to survive being saved, and a style has no
    /// document — so the editor bakes it, puts it in the library, and hands the
    /// result back. `None` until then, and a shape drawn in that gap simply
    /// takes the texture's average colour rather than refusing to be drawn.
    #[serde(skip)]
    pub fill_texture_asset: Option<std::sync::Arc<buzz_scene::ImageAsset>>,
    /// **A texture copied off the stage** (the Eyedropper dragged over a
    /// shirt), painted in place of [`Self::fill_texture`] while it is set.
    /// Choosing a pattern in the panel puts it away.
    #[serde(skip)]
    pub fill_texture_copy: Option<CopiedTexture>,
    /// **How large the texture is laid**, a multiple of its own size (user
    /// 2026-12-10: "increase and decrease size of the texture"): 1 is the
    /// size it was copied at, or the pattern's own. Changing it also resizes
    /// the texture on the selected shapes, or on the last ones the bucket
    /// filled ([`texture_turn`](Self::texture_turn)).
    pub fill_texture_scale: f64,
    /// **Which way the texture is turned**, in degrees clockwise on the
    /// stage, as Animate's rotation turns (user 2026-12-10: "rotate the
    /// texture").
    pub fill_texture_rotation: f64,
    /// `None` means the "no stroke" swatch.
    pub stroke_enabled: bool,
    /// `None` means the "no fill" swatch.
    pub fill_enabled: bool,
    pub stroke_width: f64,
    /// **How wide the eraser rubs**, in document units.
    ///
    /// Its own setting, because it used to be four times the *stroke width*
    /// slider — a number about outlines, defaulting to one, so the eraser was
    /// four units across however large the brush was and nothing in the tool
    /// options said so.
    pub eraser_size: f64,
    /// **Animate's "Zoom size with stage".** On (the default): the eraser's
    /// size is in document units, so the rub grows on screen as the stage is
    /// zoomed in — today's behaviour. Off: the size is fixed in screen
    /// pixels, so the rub stays the same size on screen at any zoom. The
    /// conversion between the two lives on `Editor::tool_style`, not here —
    /// this field is only the switch.
    pub eraser_zoom_size: bool,
    /// **What the eraser is allowed to take** — Animate's Erase Normal, Erase
    /// Fills, Erase Lines, Erase Selected Fills and Erase Inside.
    pub eraser_mode: EraserMode,
    /// **Animate's Faucet**: a click takes away the whole piece of line, or the
    /// whole fill, it lands on, instead of rubbing.
    pub eraser_faucet: bool,
    /// Animate's hairline: always one pixel, whatever the zoom.
    pub hairline: bool,
    pub stroke_kind: StrokeKind,
    /// Cap, corner and dash lengths of a new line.
    pub stroke_ends: buzz_scene::StrokeEnds,
    /// **How round the Rectangle tool's corners are**, in document units
    /// (Animate's Rectangle corner radius). 0 is the sharp rectangle; a radius
    /// larger than half the short side is held to half of it.
    pub rect_corner_radius: f64,
    /// What the PolyStar tool draws: a polygon or a star, and how many sides.
    pub polystar: PolyStarStyle,
    /// How the Pencil cleans up the line: Straighten, Smooth or Ink.
    pub pencil_mode: PencilMode,
    /// How much the Pencil smooths in Straighten and Smooth modes (0 to 1).
    /// Its own setting: the Pencil used to follow the Brush's smoothing.
    pub pencil_smoothing: f64,
    pub drawing_mode: DrawingMode,
    /// **Per-tool and per-brush overrides** of [`Self::drawing_mode`]; read
    /// them through [`Self::drawing_mode_for`].
    pub drawing_modes: ToolDrawingModes,
    /// Brush tool settings. Kept here rather than on the tool so that
    /// switching tools and coming back does not reset them.
    pub brush: crate::brush::BrushSettings,
    /// **Animate's "Zoom size with stage", for the brush.** Same switch as
    /// [`Self::eraser_zoom_size`], for `brush.size` instead of `eraser_size`.
    pub brush_zoom_size: bool,
    /// Magic Wand settings — tolerance and whether it spreads.
    ///
    /// Beside the brush settings and for the same reason: they belong to the
    /// user's way of working, not to a moment, so switching tools and coming
    /// back does not reset them.
    pub wand: buzz_scene::WandOptions,
    /// Paint Bucket gap closing — how large a gap in the outline the bucket
    /// bridges before filling. Animate's Gap Size.
    pub gap_size: buzz_scene::GapSize,
    /// **The Paint Bucket colours in** (user 2026-11-22: "was it not
    /// supposed to be in the paint bucket tool? I use that to colour"): a
    /// click fills the area the *lines* close — traced colour pieces inside
    /// do not stop it — replaces the colours in it, closes the little gaps
    /// beside the lines, and goes under the lines, as the Colour In brush
    /// does. Off, the bucket fills between whatever shapes are there, as
    /// Animate's does. On by default.
    pub bucket_colour_in: bool,
    /// **The next bucket click clears instead of filling** (user 2026-12-10:
    /// "clear the fill of any shape even if there is a small opening in it by
    /// the click of a button"): set by the Clear Fill button, spent by the
    /// click, so the click after pours again.
    #[serde(skip)]
    pub bucket_clear_once: bool,
    /// Symmetry drawing — every stroke mirrored across the stage centre.
    pub symmetry: SymmetrySettings,
    /// Recently used colours, most recent first.
    pub swatches: Vec<Color>,
}

/// **The PolyStar tool's options** — Animate's Polygon / Star style, number of
/// sides and star point size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PolyStarStyle {
    /// A star (alternating outer and inner points) rather than a polygon.
    pub star: bool,
    /// How many sides, or star points: 3 to 32.
    pub sides: usize,
    /// The inner radius of a star as a share of the outer one, 0 to 1.
    pub point_size: f64,
}

impl PolyStarStyle {
    pub const MIN_SIDES: usize = 3;
    pub const MAX_SIDES: usize = 32;

    /// The sides held to what can be drawn.
    pub fn sides_clamped(&self) -> usize {
        self.sides.clamp(Self::MIN_SIDES, Self::MAX_SIDES)
    }

    /// The point size held to 0..=1 (a number that is not one counts as the
    /// default).
    pub fn point_size_clamped(&self) -> f64 {
        if self.point_size.is_finite() {
            self.point_size.clamp(0.0, 1.0)
        } else {
            Self::default().point_size
        }
    }
}

impl Default for PolyStarStyle {
    fn default() -> Self {
        // The five-pointed star the tool has always drawn; 0.382 is the
        // golden-ratio inner radius of a pentagram.
        Self { star: true, sides: 5, point_size: 0.382 }
    }
}

/// **What the Pencil does to the line you draw.**
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PencilMode {
    /// Turns near-straight stretches into straight lines, as Animate's
    /// Straighten pencil does.
    Straighten,
    /// Smooths the line into curves (the Pencil's way until now).
    #[default]
    Smooth,
    /// Keeps the line exactly as drawn: no smoothing, no stabiliser.
    Ink,
}

impl PencilMode {
    pub const ALL: [PencilMode; 3] = [Self::Straighten, Self::Smooth, Self::Ink];

    pub fn label(self) -> &'static str {
        match self {
            Self::Straighten => "Straighten",
            Self::Smooth => "Smooth",
            Self::Ink => "Ink",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Straighten => "Straighten near-straight stretches of the line into straight segments.",
            Self::Smooth => "Smooth the line into curves; the slider says how much.",
            Self::Ink => "Keep the line exactly as drawn: no smoothing and no stabiliser.",
        }
    }
}

/// **What the eraser is allowed to take.**
///
/// Animate's eraser modes. The eraser cuts through everything on the layer,
/// which is right most of the time and exactly wrong when you are tidying line
/// art over a flat colour: one slip takes the colour with the line. Restricting
/// it is how that is worked around, and it is a mode changed several times a
/// minute, so it belongs in the tool's own options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum EraserMode {
    /// Everything under the rub, lines and colour alike.
    #[default]
    Normal,
    /// Only shapes that carry a fill — the flat colour, leaving the linework.
    Fills,
    /// Only shapes that are a line and nothing else, leaving the colour.
    Lines,
    /// Only the fills of shapes that are **selected**, so the rub cannot stray
    /// onto the drawing beside the one being worked on.
    SelectedFills,
    /// Only the fill the rub **began on**. Begun on empty stage, nothing.
    Inside,
}

impl EraserMode {
    pub const ALL: [EraserMode; 5] = [Self::Normal, Self::Fills, Self::Lines, Self::SelectedFills, Self::Inside];

    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Fills => "Fills",
            Self::Lines => "Lines",
            Self::SelectedFills => "Selected fills",
            Self::Inside => "Inside",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Normal => "Rub through everything on the layer.",
            Self::Fills => "Rub through filled shapes only, leaving the linework alone.",
            Self::Lines => "Rub through lines only \u{2014} shapes with a stroke and no fill.",
            Self::SelectedFills => {
                "Rub through the fills of selected shapes only, so the rub cannot \
                 stray onto the drawing beside the one being worked on."
            }
            Self::Inside => {
                "Rub only the fill the drag starts on. Started on an empty part of \
                 the stage, nothing is rubbed out."
            }
        }
    }

    /// Does a shape with this fill and stroke fall to this eraser? `begun_on`:
    /// the rub began on it.
    ///
    /// The one place the rule lives, so the tool options and the eraser itself
    /// cannot describe two different behaviours.
    pub fn takes(self, has_fill: bool, has_stroke: bool, selected: bool, begun_on: bool) -> bool {
        match self {
            Self::Normal => true,
            Self::Fills => has_fill,
            Self::Lines => has_stroke && !has_fill,
            Self::SelectedFills => selected && has_fill,
            Self::Inside => begun_on && has_fill,
        }
    }
}

/// How new strokes are mirrored as they are drawn — a mandala/character-symmetry
/// aid. The axes pass through the centre of the stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SymmetryMode {
    /// Draw once, no mirroring.
    Off,
    /// Mirror left↔right across the vertical centre line.
    MirrorX,
    /// Mirror top↔bottom across the horizontal centre line.
    MirrorY,
    /// Mirror across both axes at once — four-fold.
    Both,
    /// Rotate the stroke into `n` copies around the centre.
    Radial,
}

impl SymmetryMode {
    pub const ALL: [SymmetryMode; 5] = [
        SymmetryMode::Off,
        SymmetryMode::MirrorX,
        SymmetryMode::MirrorY,
        SymmetryMode::Both,
        SymmetryMode::Radial,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SymmetryMode::Off => "Off",
            SymmetryMode::MirrorX => "Mirror ↔",
            SymmetryMode::MirrorY => "Mirror ↕",
            SymmetryMode::Both => "Mirror ✛",
            SymmetryMode::Radial => "Radial",
        }
    }

    /// What the mode does, for the tooltip on its button.
    pub fn description(self) -> &'static str {
        match self {
            SymmetryMode::Off => "Draw once. No mirroring.",
            SymmetryMode::MirrorX => {
                "Mirror left to right, across the vertical centre line. \
                 For faces, and anything with a left and a right."
            }
            SymmetryMode::MirrorY => {
                "Mirror top to bottom, across the horizontal centre line. \
                 For reflections in water, and for wings seen edge on."
            }
            SymmetryMode::Both => {
                "Mirror across both axes at once \u{2014} four copies of every stroke."
            }
            SymmetryMode::Radial => {
                "Repeat the stroke around the centre, evenly spaced. \
                 For mandalas, snowflakes and flowers."
            }
        }
    }
}

/// Symmetry mode plus how many copies a radial symmetry makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SymmetrySettings {
    pub mode: SymmetryMode,
    /// Number of copies for [`SymmetryMode::Radial`], 2..=24.
    pub radial_count: u32,
}

impl Default for SymmetrySettings {
    fn default() -> Self {
        Self {
            mode: SymmetryMode::Off,
            radial_count: 6,
        }
    }
}

impl SymmetrySettings {
    /// Whether any mirroring is active.
    pub fn is_on(self) -> bool {
        self.mode != SymmetryMode::Off
    }
}

/// Animate's default swatch row.
fn default_swatches() -> Vec<Color> {
    vec![
        Color::BLACK,
        Color::WHITE,
        Color::from_rgb8(0xFF, 0x00, 0x00),
        Color::from_rgb8(0x00, 0xFF, 0x00),
        Color::from_rgb8(0x00, 0x00, 0xFF),
        Color::from_rgb8(0xFF, 0xFF, 0x00),
        Color::from_rgb8(0x00, 0xFF, 0xFF),
        Color::from_rgb8(0xFF, 0x00, 0xFF),
        Color::from_rgb8(0x99, 0x99, 0x99),
        Color::from_rgb8(0xFF, 0x99, 0x00),
    ]
}

impl Default for DrawStyle {
    fn default() -> Self {
        Self {
            stroke_color: Color::BLACK,
            fill_color: Color::from_rgb8(0x00, 0x66, 0xCC),
            fill_kind: FillKind::Solid,
            fill_texture: buzz_scene::TextureRecipe::new(
                buzz_scene::TextureKind::Paper,
                Color::from_rgb8(0x33, 0x33, 0x33),
                Color::WHITE,
            ),
            fill_texture_asset: None,
            fill_texture_copy: None,
            fill_texture_scale: 1.0,
            fill_texture_rotation: 0.0,
            // The fill colour fading to nothing: switching to a gradient then
            // shows the colour that was already chosen, rather than replacing
            // it with two arbitrary ones.
            fill_gradient: Gradient::new(
                GradientKind::Linear,
                vec![
                    GradientStop::new(0.0, Color::from_rgb8(0x00, 0x66, 0xCC)),
                    GradientStop::new(1.0, Color::WHITE),
                ],
            ),
            stroke_enabled: true,
            fill_enabled: true,
            stroke_width: 1.0,
            // A little wider than the default brush, as a rubber is.
            eraser_size: 16.0,
            eraser_zoom_size: true,
            eraser_mode: EraserMode::default(),
            eraser_faucet: false,
            hairline: false,
            stroke_kind: StrokeKind::Solid,
            stroke_ends: Default::default(),
            rect_corner_radius: 0.0,
            polystar: PolyStarStyle::default(),
            pencil_mode: PencilMode::default(),
            pencil_smoothing: 0.5,
            drawing_mode: DrawingMode::default(),
            drawing_modes: ToolDrawingModes::default(),
            brush: crate::brush::BrushSettings::default(),
            brush_zoom_size: true,
            wand: buzz_scene::WandOptions::default(),
            gap_size: buzz_scene::GapSize::default(),
            bucket_colour_in: true,
            bucket_clear_once: false,
            symmetry: SymmetrySettings::default(),
            swatches: default_swatches(),
        }
    }
}

impl DrawStyle {
    /// Where the saved tool settings live: `tool_settings.json` beside the
    /// workspace file.
    pub fn settings_path() -> std::path::PathBuf {
        crate::workspace::workspace_path().with_file_name("tool_settings.json")
    }

    /// The saved form of the style, as JSON text (what [`Self::save_to`]
    /// writes); also what the editor compares to see whether anything changed.
    pub fn saved_form(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Read saved settings; a missing or unreadable file is `None`.
    pub fn load_from(path: &std::path::Path) -> Option<DrawStyle> {
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// Write the settings atomically (a temporary file, then a rename).
    pub fn save_to(&self, path: &std::path::Path) -> std::io::Result<()> {
        let tmp = path.with_extension("json.tmp");
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)
    }

    /// Swap stroke and fill, as Animate's swap arrow does.
    pub fn swap_colors(&mut self) {
        std::mem::swap(&mut self.stroke_color, &mut self.fill_color);
        std::mem::swap(&mut self.stroke_enabled, &mut self.fill_enabled);
    }

    /// Reset to black stroke and white fill, Animate's default button.
    pub fn reset_colors(&mut self) {
        self.stroke_color = Color::BLACK;
        self.fill_color = Color::WHITE;
        self.stroke_enabled = true;
        self.fill_enabled = true;
    }

    /// Remember a colour the user picked.
    ///
    /// **The same colour is only ever kept once.** Deduped by RGB, ignoring
    /// opacity: picking a hue again — even at a different alpha — moves that one
    /// chip to the front rather than filling a second slot with a near-identical
    /// colour, so the row keeps making room for genuinely different colours. The
    /// chip carries the alpha of the *latest* pick.
    pub fn remember(&mut self, color: Color) {
        let key = color.to_rgba8().to_u8_array();
        let rgb = [key[0], key[1], key[2]];
        self.swatches.retain(|c| {
            let k = c.to_rgba8().to_u8_array();
            [k[0], k[1], k[2]] != rgb
        });
        self.swatches.insert(0, color);
        self.swatches.truncate(24);
    }

    /// Effective stroke for a new shape, if it has one: colour, width,
    /// hairline and dash/dot style.
    pub fn stroke_for_new_shape(&self) -> Option<(Color, f64, bool, StrokeKind)> {
        self.stroke_enabled.then_some((
            self.stroke_color,
            self.stroke_width.max(0.0),
            self.hairline,
            self.stroke_kind,
        ))
    }

    /// The paint a new shape covering `bounds` should be filled with.
    ///
    /// The bounds are what a gradient needs and a colour does not: a ramp has
    /// to be laid across *something*, and the shape being drawn is the only
    /// sensible thing. Animate does the same — draw a rectangle with a gradient
    /// selected and the ramp spans the rectangle.
    pub fn fill_for_new_shape(&self, bounds: Rect) -> Option<Paint> {
        self.fill_for_new_shape_at(bounds, 1.0)
    }

    /// [`Self::fill_for_new_shape`] for a shape whose own units are `scale`
    /// document units each (a traced picture placed at half size: 0.5), so a
    /// copied texture still comes out the size it was copied at.
    pub fn fill_for_new_shape_at(&self, bounds: Rect, scale: f64) -> Option<Paint> {
        if !self.fill_enabled {
            return None;
        }
        if self.fill_kind == FillKind::Texture
            && let (Some(copy), Some(asset)) = (&self.fill_texture_copy, &self.fill_texture_asset)
            && asset.recipe.is_none()
        {
            let cell = copy.cell(asset.width, asset.height);
            let k = if scale.is_finite() && scale > 1e-9 { scale } else { 1.0 };
            return Some(Paint::Image(Box::new(buzz_scene::ImageFill {
                asset: std::sync::Arc::clone(asset),
                transform: self.texture_turn()
                    * buzz_geom::Affine::scale_non_uniform(
                        (cell.width / k).max(f64::MIN_POSITIVE),
                        (cell.height / k).max(f64::MIN_POSITIVE),
                    ),
                smooth: true,
                tile: true,
                fade: 1.0,
            })));
        }
        if self.fill_kind == FillKind::Texture {
            return Some(match &self.fill_texture_asset {
                Some(asset) => {
                    // A few repeats across the shape, the same rule applying a
                    // texture to an existing shape uses.
                    let cell = (bounds.width().min(bounds.height()) / 5.0).max(16.0);
                    let mut fill = buzz_scene::ImageFill::tiled(std::sync::Arc::clone(asset), cell);
                    fill.transform = self.texture_turn() * fill.transform;
                    Paint::Image(Box::new(fill))
                }
                None => Paint::Solid(self.fill_texture.fg),
            });
        }
        Some(match self.fill_kind.gradient_kind() {
            None => Paint::Solid(self.fill_color),
            Some(kind) => {
                let mut g = self.fill_gradient.clone();
                g.kind = kind;
                g.fit_to(bounds);
                Paint::Gradient(std::sync::Arc::new(g))
            }
        })
    }

    /// **The texture's size and turn** as one transform about the tile's
    /// origin: [`Self::fill_texture_scale`] and
    /// [`Self::fill_texture_rotation`], laid onto a tile's own placement.
    pub fn texture_turn(&self) -> buzz_geom::Affine {
        let k = if self.fill_texture_scale.is_finite() && self.fill_texture_scale > 1e-3 { self.fill_texture_scale } else { 1.0 };
        let turn = if self.fill_texture_rotation.is_finite() { self.fill_texture_rotation.to_radians() } else { 0.0 };
        buzz_geom::Affine::rotate(turn) * buzz_geom::Affine::scale(k)
    }

    /// The colour a new fill would use, ignoring gradients.
    ///
    /// For the places that genuinely want one colour — the tool previews drawn
    /// as chrome, and the "can this fuse with what it overlaps" question.
    pub fn fill_color_for_preview(&self) -> Color {
        match self.fill_kind {
            FillKind::Solid => self.fill_color,
            FillKind::Texture => self.fill_texture.fg,
            _ => self.fill_gradient.average_color(),
        }
    }

    /// A shape with neither stroke nor fill would be invisible and
    /// unselectable, so the tools refuse to create one.
    pub fn can_draw(&self) -> bool {
        self.stroke_enabled || self.fill_enabled
    }

    /// **The mode `tool` draws in**: its own setting, else the global one.
    pub fn drawing_mode_for(
        &self,
        tool: crate::tools::ToolId,
        kind: crate::brush::BrushKind,
    ) -> DrawingMode {
        self.drawing_modes
            .get(tool, kind)
            .unwrap_or(self.drawing_mode)
    }

    /// Set `tool`'s own mode. Does nothing for tools that do not draw.
    pub fn set_drawing_mode_for(
        &mut self,
        tool: crate::tools::ToolId,
        kind: crate::brush::BrushKind,
        mode: DrawingMode,
    ) {
        if let Some(slot) = self.drawing_modes.slot_mut(tool, kind) {
            *slot = Some(mode);
        }
    }

    /// One mode for everything: the global and every per-tool slot.
    pub fn set_all_drawing_modes(&mut self, mode: DrawingMode) {
        self.drawing_mode = mode;
        let m = Some(mode);
        self.drawing_modes = ToolDrawingModes {
            fluid: m,
            normal: m,
            raster: m,
            pattern: m,
            art: m,
            effect: m,
            wave: m,
            pencil: m,
            line: m,
            pen: m,
            rectangle: m,
            oval: m,
            polystar: m,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The texture's Size and Rotate are laid onto a copied texture's tile:
    /// twice the size, a quarter turn clockwise.
    #[test]
    fn a_copied_texture_is_laid_at_the_size_and_turn_set() {
        let pixels = std::sync::Arc::new([90u8, 60, 30, 255].repeat(20 * 10));
        let asset = buzz_scene::ImageAsset::from_pixels(buzz_scene::ImageId(3), "Copied texture", 20, 10, std::sync::Arc::clone(&pixels));
        let mut s = DrawStyle { fill_kind: FillKind::Texture, fill_enabled: true, ..Default::default() };
        s.fill_texture_asset = Some(std::sync::Arc::new(asset));
        s.fill_texture_copy = Some(CopiedTexture {
            pixels,
            width: 20,
            height: 10,
            size: buzz_geom::Size::new(40.0, 20.0),
            seamless: false,
            baked: Some(false),
            recipe_then: s.fill_texture,
        });
        let laid = |s: &DrawStyle| match s.fill_for_new_shape(buzz_geom::Rect::new(0.0, 0.0, 100.0, 100.0)) {
            Some(Paint::Image(img)) => img.transform.as_coeffs(),
            other => panic!("not a texture: {other:?}"),
        };
        let plain = laid(&s);
        assert!((plain[0] - 40.0).abs() < 1e-9 && (plain[3] - 20.0).abs() < 1e-9, "{plain:?}");
        s.fill_texture_scale = 2.0;
        s.fill_texture_rotation = 90.0;
        let turned = laid(&s);
        // The tile's x axis, 80 long, now points down the stage (y down).
        assert!(turned[0].abs() < 1e-9 && (turned[1] - 80.0).abs() < 1e-9, "{turned:?}");
        assert!((turned[2] + 40.0).abs() < 1e-9 && turned[3].abs() < 1e-9, "{turned:?}");
    }

    #[test]
    fn defaults_match_animates_starting_state() {
        let s = DrawStyle::default();
        assert_eq!(s.drawing_mode, DrawingMode::MergeShape);
        assert!(s.stroke_enabled && s.fill_enabled);
        assert_eq!(s.stroke_width, 1.0);
        assert!(!s.swatches.is_empty());
    }

    #[test]
    fn swapping_exchanges_both_colour_and_enabled_state() {
        let mut s = DrawStyle {
            stroke_color: Color::from_rgb8(1, 2, 3),
            fill_color: Color::from_rgb8(9, 8, 7),
            fill_enabled: false,
            ..Default::default()
        };

        s.swap_colors();

        assert_eq!(s.stroke_color.to_rgba8().to_u8_array()[0], 9);
        assert_eq!(s.fill_color.to_rgba8().to_u8_array()[0], 1);
        assert!(!s.stroke_enabled, "the disabled flag must travel too");
        assert!(s.fill_enabled);
    }

    #[test]
    fn recent_colours_move_to_the_front_without_duplicating() {
        let mut s = DrawStyle::default();
        let red = Color::from_rgb8(0xFF, 0x00, 0x00);
        let before = s.swatches.len();

        s.remember(red);
        assert_eq!(
            s.swatches[0].to_rgba8().to_u8_array(),
            red.to_rgba8().to_u8_array()
        );
        assert_eq!(
            s.swatches.len(),
            before,
            "an existing colour should move, not be added again"
        );

        let novel = Color::from_rgb8(0x12, 0x34, 0x56);
        s.remember(novel);
        assert_eq!(s.swatches.len(), before + 1);
    }

    /// The same colour picked at a different opacity is not a second chip: it
    /// deduplicates by RGB and the surviving chip carries the latest alpha.
    #[test]
    fn the_same_colour_at_a_new_opacity_replaces_rather_than_repeats() {
        let mut s = DrawStyle::default();
        let opaque = Color::from_rgba8(0x20, 0x80, 0xC0, 0xFF);
        let faint = Color::from_rgba8(0x20, 0x80, 0xC0, 0x40);

        s.remember(opaque);
        let after_first = s.swatches.len();
        s.remember(faint);

        assert_eq!(
            s.swatches.len(),
            after_first,
            "a second opacity of the same colour must not add a chip"
        );
        assert_eq!(
            s.swatches[0].to_rgba8().to_u8_array(),
            faint.to_rgba8().to_u8_array(),
            "the surviving chip carries the latest opacity"
        );
        assert_eq!(
            s.swatches
                .iter()
                .filter(|c| {
                    let k = c.to_rgba8().to_u8_array();
                    [k[0], k[1], k[2]] == [0x20, 0x80, 0xC0]
                })
                .count(),
            1,
            "only one chip of that colour, at any opacity"
        );
    }

    #[test]
    fn the_swatch_list_is_bounded() {
        let mut s = DrawStyle::default();
        for i in 0..200u8 {
            s.remember(Color::from_rgb8(i, i, i));
        }
        assert!(
            s.swatches.len() <= 24,
            "swatches grew to {}",
            s.swatches.len()
        );
    }

    #[test]
    fn a_shape_with_no_stroke_and_no_fill_is_refused() {
        let mut s = DrawStyle::default();
        assert!(s.can_draw());

        s.stroke_enabled = false;
        assert!(s.can_draw(), "a fill alone is fine");

        s.fill_enabled = false;
        assert!(!s.can_draw(), "neither stroke nor fill would be invisible");
    }

    #[test]
    fn new_shape_style_respects_the_disabled_swatches() {
        let mut s = DrawStyle::default();
        let area = Rect::new(0.0, 0.0, 100.0, 50.0);
        assert!(s.stroke_for_new_shape().is_some());
        assert!(s.fill_for_new_shape(area).is_some());

        s.stroke_enabled = false;
        assert!(s.stroke_for_new_shape().is_none());

        s.fill_enabled = false;
        assert!(s.fill_for_new_shape(area).is_none());
    }

    /// A gradient fill is laid across the shape being drawn, not left at the
    /// origin — which is what makes drawing a rectangle with a gradient
    /// selected produce a ramp across that rectangle.
    #[test]
    fn a_new_gradient_fill_is_fitted_to_the_shape() {
        let s = DrawStyle {
            fill_kind: FillKind::Linear,
            ..Default::default()
        };

        let area = Rect::new(100.0, 200.0, 300.0, 400.0);
        let paint = s.fill_for_new_shape(area).expect("filled");
        let g = paint.gradient().expect("it should be a gradient");
        let h = g.handles();

        assert!((h.center.x - 200.0).abs() < 1e-9, "centre {:?}", h.center);
        assert!((h.center.y - 300.0).abs() < 1e-9, "centre {:?}", h.center);
        assert!(
            (h.end.x - 300.0).abs() < 1e-9,
            "the ramp should reach the right edge"
        );
    }

    /// Switching the type switches the paint, and switching back gets the
    /// solid colour that was there before rather than a colour from the ramp.
    #[test]
    fn the_fill_type_selects_between_a_colour_and_a_ramp() {
        let mut s = DrawStyle::default();
        let area = Rect::new(0.0, 0.0, 10.0, 10.0);
        let solid = s.fill_for_new_shape(area).expect("filled");
        assert!(!solid.is_gradient());

        s.fill_kind = FillKind::Radial;
        let radial = s.fill_for_new_shape(area).expect("filled");
        assert_eq!(
            radial.gradient().map(|g| g.kind),
            Some(GradientKind::Radial),
            "the panel's kind must reach the shape"
        );

        s.fill_kind = FillKind::Solid;
        assert_eq!(s.fill_for_new_shape(area), Some(solid));
    }

    #[test]
    fn drawing_mode_toggles_both_ways() {
        assert_eq!(
            DrawingMode::MergeShape.toggled(),
            DrawingMode::ObjectDrawing
        );
        assert_eq!(
            DrawingMode::ObjectDrawing.toggled(),
            DrawingMode::MergeShape
        );
        assert_eq!(DrawingMode::MergeShape.label(), "Merge Shape");
    }

    #[test]
    fn resetting_restores_black_on_white() {
        let mut s = DrawStyle {
            stroke_enabled: false,
            fill_enabled: false,
            ..Default::default()
        };
        s.reset_colors();

        assert!(s.stroke_enabled && s.fill_enabled);
        assert_eq!(s.stroke_color.to_rgba8().to_u8_array()[0], 0);
        assert_eq!(s.fill_color.to_rgba8().to_u8_array()[0], 255);
    }
}

#[cfg(test)]
mod tool_settings_file_tests {
    use super::*;

    #[test]
    fn saved_settings_round_trip_through_a_scratch_file() {
        let path = std::env::temp_dir().join(format!("buzz-tool-settings-{}.json", std::process::id()));
        let mut style = DrawStyle::default();
        style.brush.size = 33.0;
        style.brush.paint_mode = PaintMode::Behind;
        style.gap_size = buzz_scene::GapSize::Large;
        style.eraser_size = 40.0;
        style.save_to(&path).unwrap();
        let back = DrawStyle::load_from(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(back, style);
        assert!(DrawStyle::load_from(&path).is_none());
    }
}
