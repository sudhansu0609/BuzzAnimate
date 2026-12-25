//! Tool behaviour.
//!
//! [`buzz_ui::tools`] is the catalogue — names, glyphs, shortcuts. This is what
//! the tools actually *do*.
//!
//! # Shape of the design
//!
//! A gesture is three events: press, drag, release. [`ToolAction`] is what a
//! tool asks for, and the editor carries it out — tools never touch the
//! document directly. That keeps undo labelling, layer locking and the
//! merge-shape rules in one place instead of repeated in every tool, where one
//! of them would inevitably be forgotten.

use buzz_geom::{Affine, BezPath, Point, Rect, Shape as _, Vec2};
use buzz_scene::ShapeData;
use buzz_ui::{DrawStyle, ToolId};
use kurbo::{Circle, Ellipse, Line};
use peniko::Color;

/// Keyboard modifiers during a gesture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

/// What a tool wants the editor to do.
#[derive(Debug, Clone, PartialEq)]
pub enum ToolAction {
    /// Nothing yet; the gesture is still in progress.
    None,
    /// Add this shape to the active layer, honouring the drawing mode.
    AddShape {
        shape: ShapeData,
        label: &'static str,
    },
    /// Replace the selection with whatever is under the point.
    PickAt { point: Point, additive: bool },
    /// Select everything intersecting the rectangle.
    PickInRect { rect: Rect, additive: bool },
    /// Select everything inside a freehand region — and, where that region cuts
    /// across artwork, cut the artwork along it and select the part inside.
    ///
    /// The cutting is what makes this the Lasso rather than a bendy marquee,
    /// and it is what Animate's Lasso does to a shape.
    PickInRegion { region: BezPath, additive: bool },
    /// Take everything the colour of what is under the point — the Magic Wand.
    ///
    /// The region cannot be worked out here, because it depends on the pixels
    /// of whatever was hit, and this module cannot see the scene. So the
    /// editor is handed the click and does the flood fill itself.
    WandAt { point: Point, additive: bool },
    /// Move the current selection.
    MoveSelection { delta: Vec2 },
    /// Scale the selection about a fixed corner.
    TransformSelection { transform: Affine },
    /// Drag one anchor of the selected path — Animate's Subselection tool.
    MoveAnchor { element: usize, delta: Vec2 },
    /// Drag several of the selected path's anchors together, each carrying its
    /// handles. Sent step by step as the pointer travels, so the path is
    /// reshaped under it and the release has nothing left to commit.
    MoveAnchors { elements: Vec<usize>, delta: Vec2 },
    /// Change which of the selected path's anchors are selected.
    SelectAnchors {
        elements: Vec<usize>,
        mode: AnchorSelect,
    },
    /// Put one tangent handle of an anchor at `to` (document space).
    ///
    /// **Absolute, not a delta**, so the drag lands where the pointer is
    /// however many steps it took. `mirror` says whether the opposite handle
    /// turns with it — decided by the tool from whether the anchor was smooth
    /// when the press landed and whether Alt is down.
    MoveHandle {
        element: usize,
        side: buzz_geom::HandleSide,
        to: Point,
        mirror: bool,
    },
    /// Alt-drag on a corner anchor: pull symmetric handles out of it, the
    /// outgoing one at `to` (document space).
    PullHandles { element: usize, to: Point },
    /// Place a painted stroke: a bitmap, and the rectangle it fills.
    ///
    /// The tool cannot make this artwork itself, because a bitmap needs an id
    /// from the document's library and this module cannot see the document.
    PaintRaster {
        canvas: buzz_scene::Canvas,
        brush: buzz_scene::SoftBrush,
    },
    /// Place an effect stroke's artwork: vector shapes and painted bitmaps
    /// together, in order, as one undo step and one selectable thing.
    ///
    /// Handed over as pieces rather than finished shapes for the same reason
    /// [`Self::PaintRaster`] is: the bitmaps in it need ids from the
    /// document's library, and this module cannot see the document.
    AddArtwork {
        pieces: Vec<buzz_scene::ArtPiece>,
        label: &'static str,
    },
    /// Place **one drawing per frame**: an animation, from a single stroke.
    ///
    /// The Wave brush is the one brush whose stroke is not a drawing but a
    /// cycle — see [`buzz_scene::wave`]. Handing over a list of frames rather
    /// than asking the editor to re-run the generator keeps the promise every
    /// other brush here keeps, that what was previewed is what is committed:
    /// `frames[0]` *is* the artwork that was on screen.
    ///
    /// One entry per frame, laid down from the current frame onwards, as one
    /// undo step.
    AddArtworkFrames {
        frames: Vec<Vec<buzz_scene::ArtPiece>>,
        label: &'static str,
    },
    /// Lay down a brush stroke **by the brush's paint mode** — Animate's Paint
    /// Normal, Fills, Behind, Selection and Inside.
    ///
    /// Not an [`Self::AddShape`]: every mode but Normal clips the stroke
    /// against what is already drawn, which only the editor can see, and Paint
    /// Inside needs where the stroke *began*. The spine rides along so the
    /// stroke can be re-widthed and re-smoothed once it is down.
    PaintStroke {
        shape: ShapeData,
        label: &'static str,
        spine: Option<std::sync::Arc<buzz_geom::BrushSpine>>,
        start: Point,
        mode: buzz_ui::PaintMode,
    },
    /// Erase within a stroked path.
    Erase { path: BezPath, width: f64 },
    /// The Eraser's Faucet: take away the piece of line, or the fill, here.
    Faucet { point: Point },
    /// Fill whatever is under the point with the current fill colour.
    BucketFill { point: Point },
    /// Apply the current stroke to whatever is under the point.
    ApplyStroke { point: Point },
    /// Adopt the colour under the point.
    SampleColor { point: Point },
    /// **Copy what is seen in a box as a texture to paint with**: the
    /// Eyedropper dragged rather than clicked. In edit space, like the rest.
    CopyTexture { area: Rect },
    /// Pan the view.
    PanView { delta_screen: Vec2 },
    /// Move the document camera. Unlike `PanView` this changes the animation.
    ///
    /// In **screen pixels**, like [`Self::PanView`], and for two reasons that
    /// both showed up as a shot that shook while it was being aimed.
    ///
    /// The pointer's document position is *snapped* — pulled to nearby artwork
    /// edges — which is right for drawing and nonsense for a camera: the shot
    /// jumped from edge to edge as the pointer crossed the stage. And the
    /// document position is measured *through the camera*, so moving the camera
    /// moves the frame the measurement is made in; each step was measured
    /// against a ruler the previous step had already shifted. Screen pixels are
    /// what the hand actually did, and neither problem can reach them.
    MoveCamera { delta_screen: Vec2 },
    /// Zoom about a screen point.
    ZoomView { factor: f64, at_screen: Point },
    /// **Zoom so a dragged box fills the stage** (Animate's Zoom tool dragged),
    /// the box in edit space like every other action.
    ZoomBox { rect: Rect },
    /// Clear the selection.
    Deselect,
    /// Put the transformation point here — Animate's white circle, dragged.
    SetTransformPoint { at: Point },
    /// Put it back at the centre of the selection.
    ResetTransformPoint,
    /// Drag one grip of the selected shape's gradient — Animate's Gradient
    /// Transform tool.
    DragGradient { grip: GradientGrip, to: Point },
    /// A drawn motion path, to bind the selected object to.
    ///
    /// Like [`Self::AddArtwork`] the tool cannot finish the job itself: which
    /// object travels, over which frames, with what timing, is a decision the
    /// editor takes with the selection and a dialog in front of it. The tool's
    /// part is only the curve.
    DrawMotionPath { path: BezPath },
    /// Place a text object here. The editor shapes the glyphs (it holds the
    /// font), so the tool only says where.
    PlaceText { at: Point },
}

/// How a [`ToolAction::SelectAnchors`] changes the set of selected anchors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorSelect {
    /// Only these.
    Replace,
    /// These as well as what is selected.
    Add,
    /// Each of these flips: out if it was in, in otherwise — Shift-click.
    Toggle,
}

/// Which handle of a gradient is being dragged.
///
/// # Why these four, and why the end grip does two things
///
/// Animate draws four grips on a gradient and gives *scale* and *rotate* one
/// each, on the same line. Here the end of the ramp does both at once: dragging
/// it puts the ramp's end where the pointer is. It is one grip instead of two
/// adjacent ones a few pixels apart, and there is never a question of which was
/// grabbed. Recorded as a deviation in PROGRESS.md §7.
///
/// The grips are the matrix's own parts, which is what makes this exact rather
/// than a decomposition: the centre is its translation, the end is its first
/// column and the width is its second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GradientGrip {
    /// Move the whole gradient.
    Center,
    /// The end of the ramp: its direction and its length together.
    End,
    /// How thick the ramp is across its own axis. For a radial gradient this
    /// is what makes it an ellipse.
    Width,
    /// Radial only: the hot spot, sliding along the ramp's axis.
    Focus,
}

/// Live feedback while a gesture is in progress.
#[derive(Debug, Clone, PartialEq)]
pub enum Preview {
    None,
    /// Outline of the shape being drawn.
    Shape(BezPath),
    /// Rubber-band selection rectangle.
    Marquee(Rect),
    /// Freehand stroke so far.
    Stroke {
        path: BezPath,
        width: f64,
    },
    /// Brush artwork **exactly as the release will commit it** — same
    /// geometry, same paint, same blend, built by the same function under the
    /// same budget.
    ///
    /// Drawn by the artwork renderer rather than the chrome, because for a
    /// brush the preview is the result — and it has to be *the* result: a
    /// preview that differs from the commit, even slightly, is the stroke
    /// visibly changing the moment the pointer lifts, which breaks the feel
    /// of drawing more than any lag does.
    Artwork(Vec<ShapeData>),
    /// Artwork as it will be painted, in its real paint.
    ///
    /// For the soft brush, whose result is a bitmap rather than an outline:
    /// what it lays down cannot be described by a silhouette, so the preview
    /// is the bitmap itself, filling the rectangle it will occupy.
    Painted {
        area: Rect,
        paint: buzz_scene::Paint,
    },
    /// **The selection as the transform in progress would leave it.**
    ///
    /// A rotate, scale or skew used to be applied on release, so the artwork
    /// sat still while the handles moved and you found out what you had done
    /// only afterwards. The maths was never the missing part: this carries the
    /// *same* affine the release will commit, built by the same functions, and
    /// the stage draws the selected outlines through it.
    ///
    /// Nothing is edited until the pointer comes up, so a drag is still one
    /// undo step rather than one per pixel.
    Transform(Affine),
    /// The transformation point being dragged, where the pointer has it.
    ///
    /// The point only *moves* when the drag ends — it is one edit, not one per
    /// pixel — so without this the circle sat still under a moving pointer and
    /// the gesture looked as though it had not taken.
    /// **The Pen's path so far**, laid down in its real stroke as the release of
    /// a finishing click would commit it, with what the stage draws over it:
    /// the rubber-band segment to the pointer, the anchors, the handles of the
    /// last anchor and a ring on the first when a press would close the path.
    Pen {
        shape: ShapeData,
        rubber: Option<BezPath>,
        anchors: Vec<Point>,
        /// (anchor, handle end) pairs of the last anchor's handles.
        handles: Vec<(Point, Point)>,
        ring: Option<Point>,
    },
    Pivot(Point),
}

/// The selection's transform box: a rectangle **in its own space**, and where
/// that space sits on the focal plane the pointer works in.
///
/// # Why it is not just a `Rect`
///
/// The box used to be the axis-aligned rectangle round the selection's drawn
/// corners. Turn a rectangle 30 degrees and its handles jumped to the box
/// *around* it, and a side handle then stretched along world x — which is not
/// along the rectangle's own width, so the rectangle sheared into a rhombus. In
/// Animate the box turns with the object, and a side handle stretches only
/// along the object's own width or height. Keeping the box's own axes next to
/// its rectangle is what lets the gizmo do the same: the handles sit on the
/// object's corners and every scale or skew is worked out in those axes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransformBox {
    /// The box in its own (unrotated) space.
    pub local: Rect,
    /// Its own space → the focal plane the pointer works in (the same space
    /// `Editor::selection_bounds_drawn` returns).
    pub to_doc: Affine,
}

impl TransformBox {
    /// A box that is not turned: its own space *is* the focal plane. What the
    /// selection had before the box could follow a rotation, and still what an
    /// unrotated or mixed selection has.
    pub fn axis_aligned(local: Rect) -> Self {
        Self {
            local,
            to_doc: Affine::IDENTITY,
        }
    }

    /// The four corners on the focal plane: top-left, top-right, bottom-right,
    /// bottom-left **of the box's own space** — they keep those names however
    /// far the box has turned.
    pub fn corners(&self) -> [Point; 4] {
        let r = self.local;
        [
            Point::new(r.x0, r.y0),
            Point::new(r.x1, r.y0),
            Point::new(r.x1, r.y1),
            Point::new(r.x0, r.y1),
        ]
        .map(|p| self.to_doc * p)
    }

    /// The middle of each edge on the focal plane: top, bottom, left, right —
    /// again the box's own top and bottom, not the screen's.
    pub fn mid_edges(&self) -> [Point; 4] {
        let r = self.local;
        let mid = r.center();
        [
            Point::new(mid.x, r.y0),
            Point::new(mid.x, r.y1),
            Point::new(r.x0, mid.y),
            Point::new(r.x1, mid.y),
        ]
        .map(|p| self.to_doc * p)
    }

    /// The centre of the box on the focal plane.
    pub fn center(&self) -> Point {
        self.to_doc * self.local.center()
    }

    /// Is `p`, on the focal plane, inside the box?
    ///
    /// Asked in the box's own space, so the empty corner of the rectangle
    /// *around* a turned object is outside it. A singular box contains nothing:
    /// it has no inverse to ask in.
    pub fn contains(&self, p: Point) -> bool {
        let c = self.to_doc.as_coeffs();
        let det = c[0] * c[3] - c[1] * c[2];
        if !(det.abs() > 0.0 && det.is_finite()) {
            return false;
        }
        contains(self.local, self.to_doc.inverse() * p)
    }

    /// The axis-aligned rectangle round the box's corners — what the box was
    /// before it could turn.
    pub fn aabb(&self) -> Rect {
        let corners = self.corners();
        corners[1..]
            .iter()
            .fold(Rect::from_points(corners[0], corners[0]), |r, p| {
                r.union_pt(*p)
            })
    }
}

/// State shared with a tool for the duration of a gesture.
pub struct ToolContext<'a> {
    pub style: &'a DrawStyle,
    /// Document units per screen pixel, for size-independent thresholds.
    pub zoom: f64,
    pub selection_bounds: Option<Rect>,
    /// The selection's transform box — turned with the selection when the
    /// selection is turned, and the axis-aligned `selection_bounds` otherwise.
    ///
    /// What the gizmo's zones, the "did this press land on the selection?" test
    /// and every scale or skew are measured against.
    pub selection_box: Option<TransformBox>,
    /// Anchors of the single selected shape, in document space.
    ///
    /// Supplied by the editor because only it can see the scene; empty unless
    /// exactly one shape is selected.
    pub anchors: &'a [buzz_geom::Anchor],
    /// Which of those anchors (by element) the user has selected. Empty
    /// unless exactly one shape is sub-selected.
    pub selected_anchors: &'a [usize],
    /// The tangent handles of the selected anchors, in document space — and of
    /// the anchor under the pointer, so a press can tell a corner from a
    /// smooth point before it is selected.
    pub handles: &'a [buzz_geom::Handle],
    /// The selection's transformation point, in document space — what a
    /// rotation or a skew turns about. `None` when nothing is selected.
    pub pivot: Option<Point>,
    /// The grips of the selected shape's gradient fill, in document space.
    ///
    /// `None` unless exactly one shape is selected and its fill is a gradient,
    /// which is precisely when the Gradient Transform tool has something to do.
    /// Supplied by the editor for the same reason the anchors are: only it can
    /// see the scene.
    pub gradient: Option<(buzz_scene::GradientHandles, buzz_scene::GradientKind)>,
}

/// A gesture in progress.
#[derive(Debug, Clone, PartialEq)]
enum Gesture {
    Idle,
    /// Captured before selection picking; preview only until release.
    Pivot {
        origin: Point,
        origin_screen: Point,
        pivot: Point,
        current: Point,
        /// Where it snaps: the box's corners, the middles of its edges and its
        /// centre, as Animate's transformation point catches on its handles.
        snaps: Vec<Point>,
        /// How near, in document units, it must come to catch.
        reach: f64,
    },
    /// Press-drag-release from a fixed origin.
    Dragging {
        origin: Point,
        current: Point,
        mods: Mods,
        /// This drag is **moving the selection**, decided when it began.
        ///
        /// Recorded rather than re-derived on every move because the artwork
        /// travels *as the pointer does*, so the selection's bounds are no
        /// longer where they were when the press landed — asking "did this
        /// start inside the selection?" at release would be asking about a
        /// selection that has since moved out from under the question. What the
        /// drag began on decides what it does, which is the rule the rest of
        /// this file already follows.
        moving: bool,
        /// This drag is **transforming the selection** — turning it, scaling
        /// it from a corner, or skewing it from an edge — and from where.
        ///
        /// Recorded for the same reason `moving` is, and needed for the same
        /// reason: the transform is applied as the pointer travels, so by the
        /// second step the selection is no longer where it was when the
        /// question could have been asked.
        transforming: Option<Transforming>,
        /// How far a move has carried the selection so far: Shift holds the
        /// whole move to a 45-degree line through where it began, as Animate
        /// does, so each step is the held move less what was already applied.
        moved: Vec2,
    },
    /// Accumulating freehand samples.
    ///
    /// Samples rather than bare points because a brush needs *when* as well as
    /// where: the width of a fluid stroke follows how fast it was drawn.
    Freehand {
        samples: Vec<buzz_geom::StrokeSample>,
        /// What was held when the gesture began.
        ///
        /// Only the Lasso reads it — Shift adds to the selection there, as it
        /// does for a marquee — but it costs nothing to record for all of them
        /// and saves a second gesture variant that differs in one field.
        mods: Mods,
        /// **Shift-drag with the Brush or Pencil holds the stroke level or
        /// upright**, as in Animate: `Some(true)` horizontal, `Some(false)`
        /// vertical, chosen by the first few units of travel; `None` until then
        /// or when Shift was not held.
        axis: Option<bool>,
    },
    /// Dragging the selected anchors of a path, by one of them.
    Anchor {
        /// The anchor that was grabbed.
        element: usize,
        origin: Point,
        origin_screen: Point,
        /// Where the anchors have been carried to so far — each move applies
        /// the step since.
        current: Point,
        /// Every anchor the drag carries: the whole selection, or the grabbed
        /// one alone when it was not selected.
        moving: Vec<usize>,
        /// What a click that never became a drag does — the press already
        /// selected what it could, but a click on one of several selected
        /// anchors means "just this one", and Shift-click on a selected one
        /// means "not this one".
        on_click: Option<AnchorSelect>,
        /// The pointer has gone far enough for this to be a drag.
        dragged: bool,
    },
    /// Dragging a tangent handle.
    Handle {
        element: usize,
        side: buzz_geom::HandleSide,
        /// Was the anchor smooth when the press landed? Decided once, here,
        /// because dragging the handle is what stops it being smooth.
        smooth: bool,
        /// Whether the last step turned the opposite handle too, so a release
        /// — which does not know what Alt is doing — finishes the same way.
        mirror: bool,
        /// Where the handle was, so it is carried by how far the pointer
        /// went rather than snapping to it.
        handle_at: Point,
        origin: Point,
        origin_screen: Point,
        current: Point,
        dragged: bool,
    },
    /// A Pen press: placing an anchor, or closing or reshaping the open path.
    Pen {
        origin: Point,
        origin_screen: Point,
        what: PenPress,
        mods: Mods,
        dragged: bool,
    },
    /// Alt-dragging out of a corner anchor: pulling its handles out.
    Pull {
        element: usize,
        anchor_at: Point,
        origin: Point,
        origin_screen: Point,
        current: Point,
        dragged: bool,
    },
}

/// What a Pen press is doing to the open path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PenPress {
    /// A new anchor was placed; dragging pulls its handles out.
    New,
    /// The press is on the first anchor: it closes the path on release.
    Close,
    /// The press is on the last anchor: it lost its outgoing handle, and
    /// dragging pulls a new one.
    Last,
}

/// One anchor of the Pen's path, in edit space, with the handles on either
/// side of it (a handle is the point itself, not an offset).
#[derive(Debug, Clone, Copy, PartialEq)]
struct PenAnchor {
    at: Point,
    incoming: Option<Point>,
    outgoing: Option<Point>,
}

/// The path the Pen is laying down, kept **between** gestures: a click adds
/// an anchor and the path stays open until it is finished.
#[derive(Debug, Clone, PartialEq, Default)]
struct PenPath {
    anchors: Vec<PenAnchor>,
    /// Where the pointer is, for the rubber-band segment.
    hover: Option<Point>,
}

/// A rotation in progress: the point it turns about, and how far it has gone.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Transforming {
    /// Which part of the gizmo the drag began on, decided once.
    zone: TransformZone,
    /// The point a rotation or an Alt-scale turns about.
    pivot: Point,
    /// The selection's box **as it was when the drag began**, turned as it was
    /// turned.
    ///
    /// Held rather than re-read, because the artwork is transformed as the
    /// pointer travels: by the second step the box is no longer the one the
    /// scale is a proportion of, and reading it again would compound the
    /// gesture against itself.
    frame: TransformBox,
    /// Everything committed to the document so far, so each move can commit
    /// the *difference*. Applying the whole transform each time would apply it
    /// on top of itself once per frame.
    applied: Affine,
}

/// Where stroke timing comes from.
///
/// Wall time in the running application. A test needs the other arm: a brush
/// whose width follows *speed* cannot be tested against a clock that runs at
/// whatever pace the machine happens to manage, so a test supplies the times
/// itself and gets the same answer every run.
#[derive(Debug, Clone, Copy)]
enum Clock {
    Wall(std::time::Instant),
    Manual(f64),
}

impl Clock {
    fn now(&self) -> f64 {
        match self {
            Self::Wall(start) => start.elapsed().as_secs_f64(),
            Self::Manual(t) => *t,
        }
    }
}

/// Drives one tool through a gesture.
#[derive(Debug, Clone)]
pub struct ToolMachine {
    tool: ToolId,
    gesture: Gesture,
    /// Screen-space position, for the navigation tools.
    last_screen: Point,
    clock: Clock,
    /// **Rotate Mode** (Shift+Q): Free Transform only turns.
    ///
    /// Every part of the gizmo — corner, side handle, edge, ring, and the
    /// artwork inside the box — becomes a grip that rotates about the
    /// transformation point, and nothing scales, skews or moves. Posing a
    /// limb is a long run of turns about its joint, and one grab that lands a
    /// few pixels onto a corner and stretches the forearm undoes the pose.
    /// The transformation point itself can still be dragged, because placing
    /// it on the joint is what makes the turns right.
    rotate_only: bool,
    /// **The next press moves what it lands on** — set by the editor when that
    /// press has just picked an unselected object up with Free Transform, so
    /// the drag carries it rather than grabbing the transformation point or a
    /// handle of the box that has only now appeared under the pointer (Animate
    /// moves an object dragged with Free Transform from anywhere on it).
    /// Spent by the press.
    press_moves: bool,
    /// When and where the transformation point was last clicked, for
    /// Animate's double-click that puts it back in the middle; a single click
    /// leaves it where it is.
    last_pivot_click: Option<(f64, Point)>,
    /// The transformation point catches on its box's handles while dragged.
    snap_pivot: bool,
    /// Where the last Brush or Pencil stroke ended, for Shift-click to draw a
    /// straight stroke on from. Forgotten when the tool changes.
    last_stroke_end: Option<Point>,
    /// The Pen's open path, if one is being laid down.
    pen: Option<PenPath>,
}

/// A drag shorter than this is a click, not a drag.
///
/// In *screen* pixels, converted using the zoom, so the threshold feels the
/// same at every magnification.
pub(crate) const CLICK_SLOP_PX: f64 = 3.0;

/// How close, in screen pixels, a click must come to grab an anchor.
pub(crate) const ANCHOR_GRAB_PX: f64 = 7.0;

impl ToolMachine {
    pub fn new(tool: ToolId) -> Self {
        Self {
            tool,
            gesture: Gesture::Idle,
            last_screen: Point::ORIGIN,
            clock: Clock::Wall(std::time::Instant::now()),
            rotate_only: false,
            press_moves: false,
            last_pivot_click: None,
            snap_pivot: true,
            last_stroke_end: None,
            pen: None,
        }
    }

    /// The next press moves the selection it lands in, whatever part of the
    /// box that is. See `press_moves`.
    pub fn press_moves(&mut self) {
        self.press_moves = true;
    }

    /// **Animate's double-click on the transformation point**: the second of
    /// two clicks on it within a double-click's time and a few pixels resets
    /// it; the first, alone, changes nothing.
    fn pivot_double_click(&mut self, now: f64, screen: Point) -> bool {
        let double = self
            .last_pivot_click
            .is_some_and(|(t, at)| now - t <= DOUBLE_CLICK_SECS && (at - screen).hypot() <= CLICK_SLOP_PX * 2.0);
        self.last_pivot_click = if double { None } else { Some((now, screen)) };
        double
    }

    /// Turn Rotate Mode on or off. See [`Self::rotate_only`].
    ///
    /// Kept across tool changes: it is a way of working, and putting Free
    /// Transform down to pick something with the arrow must not drop it.
    pub fn set_rotate_only(&mut self, on: bool) {
        self.rotate_only = on;
    }

    /// Is Rotate Mode switched on, whichever tool is in hand?
    pub fn rotate_mode(&self) -> bool {
        self.rotate_only
    }

    /// Is Free Transform restricted to rotation? Only means anything while
    /// Free Transform is the tool in hand.
    pub fn rotate_only(&self) -> bool {
        self.rotate_only && self.tool == ToolId::FreeTransform
    }

    /// The gizmo zone a press at `at` lands in, **as this machine will act on
    /// it** — Rotate Mode folded in. Every Free Transform decision goes through
    /// here so the press, the preview and the release agree.
    fn zone_at(&self, frame: TransformBox, pivot: Point, at: Point, grab: f64) -> TransformZone {
        effective_zone(self.rotate_only(), frame, pivot, at, grab)
    }

    /// Drive stroke timing from a supplied clock instead of wall time.
    ///
    /// For tests of speed-dependent behaviour, which cannot use a real clock
    /// and stay reproducible.
    pub fn set_time(&mut self, seconds: f64) {
        self.clock = Clock::Manual(seconds);
    }

    pub fn tool(&self) -> ToolId {
        self.tool
    }

    /// Switch tools, abandoning any gesture in progress.
    pub fn set_tool(&mut self, tool: ToolId) {
        if tool != self.tool {
            self.last_stroke_end = None;
            // The editor has put the open path down before it changes tools.
            self.pen = None;
        }
        self.tool = tool;
        self.gesture = Gesture::Idle;
    }

    pub fn is_active(&self) -> bool {
        !matches!(self.gesture, Gesture::Idle)
    }

    /// Abandon the current gesture, as Escape does. An open Pen path is not
    /// lost with it: Escape finishes that (`Editor::finish_pen`).
    pub fn cancel(&mut self) {
        self.gesture = Gesture::Idle;
    }

    /// Is there an open Pen path (one anchor or more)?
    pub(crate) fn pen_open(&self) -> bool {
        self.pen.as_ref().is_some_and(|p| !p.anchors.is_empty())
    }

    /// The pointer is over the stage with no button down: where the rubber
    /// band ends.
    pub(crate) fn pen_hover(&mut self, doc: Point) {
        if let Some(pen) = &mut self.pen {
            pen.hover = Some(doc);
        }
    }

    /// **Take the last anchor back** (Undo, Delete, Backspace while a path is
    /// open). Nothing left puts the pen down. Returns whether there was a
    /// path to take it from.
    pub(crate) fn pen_pop(&mut self) -> bool {
        let Some(pen) = &mut self.pen else {
            return false;
        };
        pen.anchors.pop();
        if pen.anchors.is_empty() {
            self.pen = None;
        }
        if matches!(self.gesture, Gesture::Pen { .. }) {
            self.gesture = Gesture::Idle;
        }
        true
    }

    /// **Finish the open path** — as Enter, Escape, a double-click, another
    /// tool or any command does: an open path of two anchors or more is
    /// handed over to be added, one with fewer is dropped.
    pub(crate) fn pen_finish(&mut self, style: &DrawStyle) -> ToolAction {
        if matches!(self.gesture, Gesture::Pen { .. }) {
            self.gesture = Gesture::Idle;
        }
        match self.pen.take() {
            Some(pen) => pen_commit(pen.anchors, false, style),
            None => ToolAction::None,
        }
    }

    pub(crate) fn begin_pivot_drag(&mut self, doc: Point, screen: Point, pivot: Point) {
        self.begin_pivot_drag_in(doc, screen, pivot, None, 0.0);
    }

    /// A transformation point drag that **snaps onto the handles of `frame`
    /// and its centre** within `reach` document units, when snapping is on —
    /// Animate's point catches on them as it is dragged past.
    pub(crate) fn begin_pivot_drag_in(&mut self, doc: Point, screen: Point, pivot: Point, frame: Option<TransformBox>, reach: f64) {
        self.last_screen = screen;
        let snaps = match frame.filter(|_| self.snap_pivot) {
            Some(frame) => {
                let mut points = frame.corners().to_vec();
                points.extend(frame.mid_edges());
                points.push(frame.center());
                points
            }
            None => Vec::new(),
        };
        self.gesture = Gesture::Pivot {
            origin: doc,
            origin_screen: screen,
            pivot,
            current: pivot,
            snaps,
            reach,
        };
    }

    /// Whether the transformation point catches on its box's handles (the
    /// stage's snapping switch).
    pub fn set_pivot_snapping(&mut self, on: bool) {
        self.snap_pivot = on;
    }

    pub(crate) fn dragging_pivot(&self) -> bool {
        matches!(self.gesture, Gesture::Pivot { .. })
    }

    /// **The corner a box being dragged out began at, and the one the pointer
    /// holds.** A `Rect` cannot say which of its diagonals was dragged, and on
    /// a turned view the box on screen hangs on that.
    pub(crate) fn drag_ends(&self) -> Option<(Point, Point)> {
        match &self.gesture {
            Gesture::Dragging { origin, current, moving: false, .. } => Some((*origin, *current)),
            _ => None,
        }
    }

    /// No gesture under way: the next pointer event is a press.
    pub(crate) fn idle(&self) -> bool {
        matches!(self.gesture, Gesture::Idle)
    }

    /// Did the press begin a **move of the selection**?
    ///
    /// The editor asks right after the press, to know whether an Alt-drag is a
    /// drag of a copy: only a press that moves artwork has anything to copy. A
    /// press on a Free Transform handle transforms instead (Alt there keeps its
    /// own meaning), and one off the selection marquees.
    pub(crate) fn is_moving(&self) -> bool {
        matches!(self.gesture, Gesture::Dragging { moving: true, .. })
    }

    pub fn pointer_down(
        &mut self,
        doc: Point,
        screen: Point,
        mods: Mods,
        ctx: &ToolContext<'_>,
    ) -> ToolAction {
        self.pointer_down_at(doc, screen, mods, ctx, None, None)
    }

    /// A pointer press the window has timed. See [`Self::pointer_move_at`].
    ///
    /// **A stroke's samples must all be on one clock.** The first one is taken
    /// here and the rest as the pointer moves, so if the press read a wall
    /// clock while the moves were stamped by the window the two would have
    /// different origins entirely — and the very first segment of every
    /// stroke would be measured against a gap of seconds or a negative one.
    pub fn pointer_down_at(
        &mut self,
        doc: Point,
        screen: Point,
        mods: Mods,
        ctx: &ToolContext<'_>,
        time: Option<f64>,
        pressure: Option<f64>,
    ) -> ToolAction {
        let now = match self.clock {
            Clock::Manual(t) => t,
            Clock::Wall(_) => time.unwrap_or_else(|| self.clock.now()),
        };
        self.last_screen = screen;
        // A press that has just picked an object up moves it (`press_moves`).
        if std::mem::take(&mut self.press_moves)
            && matches!(self.tool, ToolId::FreeTransform | ToolId::Selection)
            && ctx.selection_box.is_some()
        {
            self.gesture = Gesture::Dragging {
                origin: doc,
                current: doc,
                mods,
                moving: true,
                transforming: None,
                moved: Vec2::ZERO,
            };
            return ToolAction::None;
        }
        // **The transformation point belongs to Free Transform alone.** The
        // Selection tool is Animate's arrow: it picks and it moves, and has no
        // white circle to grab.
        if self.tool == ToolId::FreeTransform
            && let Some(frame) = ctx.selection_box
        {
            let pivot = ctx.pivot.unwrap_or_else(|| frame.center());
            let grab = TRANSFORM_GRAB_PX / ctx.zoom.max(f64::MIN_POSITIVE);
            if self.zone_at(frame, pivot, doc, grab) == TransformZone::Pivot {
                self.begin_pivot_drag_in(doc, screen, pivot, Some(frame), grab);
                return ToolAction::None;
            }
        }
        if self.tool == ToolId::Pen {
            self.pen_press(doc, screen, mods, ctx);
            return ToolAction::None;
        }
        match self.tool {
            ToolId::Pencil
            | ToolId::Brush
            | ToolId::Eraser
            | ToolId::Lasso
            | ToolId::MotionPath => {
                self.gesture = Gesture::Freehand {
                    samples: vec![sample_at(doc, now, pressure)],
                    mods,
                    axis: None,
                };
            }
            // Subselection grabs an anchor if one is close enough; otherwise it
            // falls through to ordinary selection behaviour.
            ToolId::Subselection => {
                let tolerance = ANCHOR_GRAB_PX / ctx.zoom.max(f64::MIN_POSITIVE);
                let selected = |element: usize| ctx.selected_anchors.contains(&element);

                // **A tangent handle first.** Only a selected anchor shows
                // its handles, so only those can be grabbed; and they are
                // tried before the anchors because a handle pulled in close
                // to its anchor would otherwise be unreachable.
                let handle = ctx
                    .handles
                    .iter()
                    .filter(|h| selected(h.element))
                    .map(|h| (h, (h.point - doc).hypot()))
                    .filter(|(_, d)| *d <= tolerance)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(h, _)| *h);
                if let Some(h) = handle {
                    self.gesture = Gesture::Handle {
                        element: h.element,
                        side: h.side,
                        smooth: h.smooth,
                        mirror: h.smooth && !mods.alt,
                        handle_at: h.point,
                        origin: doc,
                        origin_screen: screen,
                        current: doc,
                        dragged: false,
                    };
                    return ToolAction::None;
                }

                let grabbed = ctx
                    .anchors
                    .iter()
                    .map(|a| (a, (a.point - doc).hypot()))
                    .filter(|(_, d)| *d <= tolerance)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(a, _)| *a);

                if let Some(anchor) = grabbed {
                    let element = anchor.element;
                    // **Alt on a corner pulls handles out of it** — an anchor
                    // with none, which is a corner by definition.
                    if mods.alt && !ctx.handles.iter().any(|h| h.element == element) {
                        self.gesture = Gesture::Pull {
                            element,
                            anchor_at: anchor.point,
                            origin: doc,
                            origin_screen: screen,
                            current: doc,
                            dragged: false,
                        };
                        return ToolAction::SelectAnchors {
                            elements: vec![element],
                            mode: AnchorSelect::Replace,
                        };
                    }

                    // **What the press selects, and what the drag carries.**
                    // Pressing an unselected anchor selects it (alone, or
                    // added with Shift) and carries it; pressing a selected
                    // one keeps the selection, so the whole set moves.
                    // Whether a *click* then narrows it is left to the
                    // release, when it is known to have been one.
                    let was = selected(element);
                    let everything = || ctx.selected_anchors.to_vec();
                    let (moving, on_press, on_click) = match (mods.shift, was) {
                        (true, true) => (everything(), None, Some(AnchorSelect::Toggle)),
                        (true, false) => {
                            let mut all = everything();
                            all.push(element);
                            (all, Some(AnchorSelect::Add), None)
                        }
                        (false, true) => (
                            everything(),
                            None,
                            (ctx.selected_anchors.len() > 1).then_some(AnchorSelect::Replace),
                        ),
                        (false, false) => (vec![element], Some(AnchorSelect::Replace), None),
                    };
                    self.gesture = Gesture::Anchor {
                        element,
                        origin: doc,
                        origin_screen: screen,
                        current: doc,
                        moving,
                        on_click,
                        dragged: false,
                    };
                    return match on_press {
                        Some(mode) => ToolAction::SelectAnchors {
                            elements: vec![element],
                            mode,
                        },
                        None => ToolAction::None,
                    };
                }

                self.gesture = Gesture::Dragging {
                    origin: doc,
                    current: doc,
                    mods,
                    moving: self.begins_a_move(doc, ctx),
                    transforming: self.begins_a_transform(doc, ctx),
                    moved: Vec2::ZERO,
                };
            }
            _ => {
                self.gesture = Gesture::Dragging {
                    origin: doc,
                    current: doc,
                    mods,
                    moving: self.begins_a_move(doc, ctx),
                    transforming: self.begins_a_transform(doc, ctx),
                    moved: Vec2::ZERO,
                };
            }
        }
        ToolAction::None
    }

    /// **A Pen press** — Animate's pen: on empty stage it places an anchor
    /// (Shift holds it to 45 degrees from the last); on the first anchor of a
    /// path of two or more it closes the path; on the last anchor it takes
    /// that anchor's outgoing handle away. A drag from any of them then pulls
    /// handles out (`pen_drag`).
    fn pen_press(&mut self, doc: Point, screen: Point, mods: Mods, ctx: &ToolContext<'_>) {
        let grab = ANCHOR_GRAB_PX / ctx.zoom.max(f64::MIN_POSITIVE);
        let pen = self.pen.get_or_insert_with(PenPath::default);
        let count = pen.anchors.len();
        let near = |p: Point| (p - doc).hypot() <= grab;
        let (at, what) = if count >= 2 && near(pen.anchors[0].at) {
            (pen.anchors[0].at, PenPress::Close)
        } else if count >= 1 && near(pen.anchors[count - 1].at) {
            let last = &mut pen.anchors[count - 1];
            last.outgoing = None;
            (last.at, PenPress::Last)
        } else {
            let at = match pen.anchors.last() {
                Some(prev) if mods.shift => prev.at + along_45(doc - prev.at),
                _ => doc,
            };
            pen.anchors.push(PenAnchor { at, incoming: None, outgoing: None });
            (at, PenPress::New)
        };
        pen.hover = Some(at);
        self.gesture = Gesture::Pen {
            origin: at,
            origin_screen: screen,
            what,
            mods,
            dragged: false,
        };
    }

    /// **Pull the handles of the anchor a Pen press is on** to the pointer: a
    /// new anchor gets the outgoing handle there and the incoming one at its
    /// mirror (Alt: the outgoing one alone); the last anchor gets a new
    /// outgoing handle; the closing press shapes the closing curve, as the
    /// incoming handle of the first anchor. Shift holds the handle to 45
    /// degrees from its anchor.
    fn pen_drag(&mut self, origin: Point, what: PenPress, doc: Point, mods: Mods) {
        let Some(pen) = &mut self.pen else {
            return;
        };
        let handle = if mods.shift { origin + along_45(doc - origin) } else { doc };
        let mirror = Point::new(2.0 * origin.x - handle.x, 2.0 * origin.y - handle.y);
        let index = match what {
            PenPress::Close => 0,
            _ => pen.anchors.len().saturating_sub(1),
        };
        let Some(anchor) = pen.anchors.get_mut(index) else {
            return;
        };
        match what {
            PenPress::New => {
                anchor.outgoing = Some(handle);
                anchor.incoming = (!mods.alt).then_some(mirror);
            }
            PenPress::Last => anchor.outgoing = Some(handle),
            PenPress::Close => anchor.incoming = Some(mirror),
        }
    }

    /// Does a press at `at` begin a move of the selection?
    ///
    /// The same question `finish_drag` used to ask on release, asked once at
    /// the start where the answer is still true. Only the tools that can move
    /// artwork by dragging it answer yes.
    fn begins_a_move(&self, at: Point, ctx: &ToolContext<'_>) -> bool {
        if !matches!(
            self.tool,
            ToolId::Selection | ToolId::Subselection | ToolId::FreeTransform
        ) {
            return false;
        }
        let Some(frame) = ctx.selection_box else {
            return false;
        };
        // Only Free Transform has a transformation point and handles; it
        // always draws the point, falling back to the centre.
        //
        // **The Selection and Subselection tools have no point and no
        // handles**: they are Animate's arrows, and a press that lands in the
        // box moves what is in it, whatever part of the box that is. (The editor only hands it a box
        // when the press is on a selected object — see `Editor::pointer_down_at`.)
        let pivot = match (self.tool, ctx.pivot) {
            (ToolId::Selection | ToolId::Subselection, _) => return frame.contains(at),
            (ToolId::FreeTransform, p) => p.unwrap_or_else(|| frame.center()),
            _ => return false,
        };
        let grab = TRANSFORM_GRAB_PX / ctx.zoom.max(f64::MIN_POSITIVE);
        // In Rotate Mode the inside of the box turns rather than moves, so the
        // zone is never `Inside` there and this answers no.
        if !matches!(
            self.zone_at(frame, pivot, at, grab),
            TransformZone::Inside
        ) {
            return false;
        }
        // `Inside` means "on none of the handles", which is also true of empty
        // stage far from the selection. The box check distinguishes an
        // artwork move from an exterior marquee — and it is the *turned* box,
        // so the empty corner of the rectangle round a rotated object is
        // outside the selection, as it is in Animate.
        frame.contains(at)
    }

    /// Which part of the gizmo a press at `at` grabbed, if any.
    ///
    /// **The whole gizmo, and only Free Transform has it.** Corners scale, the
    /// mid-edge handles squeeze one dimension, the edges either side of them
    /// skew and the ring outside a corner turns.
    ///
    /// The Selection tool used to share it, which is not what Animate's arrow
    /// does: it draws no handles, and a drag anywhere on a selection but inside
    /// it is a marquee. Handles that are not drawn must not be there to grab.
    ///
    /// Asked once at the press, where the answer is still true: the artwork
    /// moves under the pointer from the next step onwards.
    fn begins_a_transform(&self, at: Point, ctx: &ToolContext<'_>) -> Option<Transforming> {
        // Subselection's visible chrome is the path anchors.  It deliberately
        // has no transform box, so do not let an invisible box steal a press
        // from anchor editing (or turn an inside drag into a scale).
        if self.tool != ToolId::FreeTransform {
            return None;
        }
        let frame = ctx.selection_box?;
        // A fresh selection may not have a stored pivot yet, but its visible
        // corner handles must still work; Animate uses the box centre until
        // the pivot is explicitly moved.
        let pivot = ctx.pivot.unwrap_or_else(|| frame.center());
        let grab = TRANSFORM_GRAB_PX / ctx.zoom.max(f64::MIN_POSITIVE);
        let zone = self.zone_at(frame, pivot, at, grab);
        matches!(
            zone,
            TransformZone::Rotate
                | TransformZone::Corner
                | TransformZone::Edge(_)
                | TransformZone::Side(_)
        )
        .then_some(Transforming {
            zone,
            pivot,
            frame,
            applied: Affine::IDENTITY,
        })
    }

    /// Would a press at `at` take hold of the selection's transform gizmo — a
    /// corner, an edge, a side handle or the rotate ring?
    ///
    /// The editor asks before its click-to-grab selects what is under the
    /// point: the gizmo is drawn *outside* the artwork, so a handle can sit over
    /// another object, and reaching for the handle to resize must not pick that
    /// object up instead. A press that grabs the gizmo is left for the gizmo.
    /// Only Free Transform has one.
    ///
    /// **The drawn gizmo, whatever Rotate Mode does with it.** In Rotate Mode
    /// the artwork inside the box turns too, but a press on another part
    /// inside the box must still be able to pick that part up — so only the
    /// handles, ring, edges and point count here, as they always have.
    pub fn press_on_gizmo(&self, at: Point, ctx: &ToolContext<'_>) -> bool {
        if self.tool != ToolId::FreeTransform {
            return false;
        }
        let Some(frame) = ctx.selection_box else {
            return false;
        };
        let pivot = ctx.pivot.unwrap_or_else(|| frame.center());
        let grab = TRANSFORM_GRAB_PX / ctx.zoom.max(f64::MIN_POSITIVE);
        !matches!(transform_zone(frame, pivot, at, grab), TransformZone::Inside)
    }

    pub fn pointer_move(&mut self, doc: Point, screen: Point, mods: Mods) -> ToolAction {
        self.pointer_move_at(doc, screen, mods, None, None)
    }

    /// A pointer move that already knows *when* it happened.
    ///
    /// **Several pointer moves arrive per frame and they are not simultaneous.**
    /// A pen reports at 200 Hz or more, so a frame carries three or four of
    /// them; read off a wall clock in the loop that dispatches them they come
    /// out microseconds apart, and a fluid brush divides distance by that to
    /// get its width. Every stroke would be drawn at the minimum. The window
    /// knows the interval those moves were spread over, so it says.
    ///
    /// `None` keeps the old behaviour — read the clock — which is what a
    /// single move a frame wants and what every test does.
    pub fn pointer_move_at(
        &mut self,
        doc: Point,
        screen: Point,
        mods: Mods,
        time: Option<f64>,
        pressure: Option<f64>,
    ) -> ToolAction {
        // A manual clock is a test driving the brush deliberately; nothing the
        // window says about timing may override it.
        let now = match self.clock {
            Clock::Manual(t) => t,
            Clock::Wall(_) => time.unwrap_or_else(|| self.clock.now()),
        };
        let delta_screen = screen - self.last_screen;
        self.last_screen = screen;

        match &mut self.gesture {
            Gesture::Idle => ToolAction::None,
            Gesture::Pivot { origin, pivot, current, snaps, reach, .. } => {
                let free = *pivot + (doc - *origin);
                *current = snaps
                    .iter()
                    .map(|p| (*p, (*p - free).hypot()))
                    .filter(|(_, d)| *d <= *reach)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map_or(free, |(p, _)| p);
                ToolAction::None
            }
            // **The path is reshaped under the pointer.** An anchor drag used
            // to be committed on release, with nothing on screen to say what
            // it would do. Applied by the step since the last move, as a
            // selection move is, and folded into one undo step by
            // `end_gesture`. Nothing happens until the pointer has gone far
            // enough to be a drag, so a click does not nudge the anchor.
            Gesture::Anchor {
                origin_screen,
                current,
                moving,
                dragged,
                ..
            } => {
                if !*dragged && (screen - *origin_screen).hypot() <= CLICK_SLOP_PX {
                    return ToolAction::None;
                }
                *dragged = true;
                let delta = doc - *current;
                *current = doc;
                if delta.hypot() > 0.0 {
                    ToolAction::MoveAnchors {
                        elements: moving.clone(),
                        delta,
                    }
                } else {
                    ToolAction::None
                }
            }
            Gesture::Handle {
                element,
                side,
                smooth,
                mirror,
                handle_at,
                origin,
                origin_screen,
                current,
                dragged,
            } => {
                if !*dragged && (screen - *origin_screen).hypot() <= CLICK_SLOP_PX {
                    return ToolAction::None;
                }
                *dragged = true;
                // Alt breaks the point: this handle goes alone.
                let wants = *smooth && !mods.alt;
                // Absolute, so repeating the last step is harmless — but it
                // need not be sent.
                if doc == *current && wants == *mirror {
                    return ToolAction::None;
                }
                *current = doc;
                *mirror = wants;
                ToolAction::MoveHandle {
                    element: *element,
                    side: *side,
                    to: *handle_at + (doc - *origin),
                    mirror: wants,
                }
            }
            Gesture::Pull {
                element,
                anchor_at,
                origin,
                origin_screen,
                current,
                dragged,
            } => {
                if !*dragged && (screen - *origin_screen).hypot() <= CLICK_SLOP_PX {
                    return ToolAction::None;
                }
                *dragged = true;
                if doc == *current {
                    return ToolAction::None;
                }
                *current = doc;
                ToolAction::PullHandles {
                    element: *element,
                    to: *anchor_at + (doc - *origin),
                }
            }
            Gesture::Pen {
                origin,
                origin_screen,
                what,
                mods: held,
                dragged,
            } => {
                if !*dragged && (screen - *origin_screen).hypot() <= CLICK_SLOP_PX {
                    return ToolAction::None;
                }
                *dragged = true;
                *held = mods;
                let (origin, what) = (*origin, *what);
                self.pen_drag(origin, what, doc, mods);
                ToolAction::None
            }
            Gesture::Freehand {
                samples,
                mods: pressed,
                axis,
            } => {
                let doc = if pressed.shift && matches!(self.tool, ToolId::Brush | ToolId::Pencil) {
                    constrain_to_axis(samples[0].point, doc, axis)
                } else {
                    doc
                };
                // Drop samples that add nothing, so a slow drag does not build
                // a path with thousands of coincident vertices. The brush
                // decimates properly later; this is only to stop the list
                // growing without bound while the pointer sits still.
                if samples
                    .last()
                    .is_none_or(|s| (doc - s.point).hypot() > f64::EPSILON)
                {
                    samples.push(sample_at(doc, now, pressure));
                }
                ToolAction::None
            }
            Gesture::Dragging {
                origin,
                current,
                mods: m,
                moving,
                transforming,
                moved,
            } => {
                let previous = *current;
                let moving = *moving;
                let origin = *origin;
                *current = doc;
                *m = mods;

                // **The artwork transforms under the pointer.**
                //
                // A turn, a scale or a skew used to be drawn as an outline and
                // committed on release, so the drawing sat still while a
                // wireframe moved around it and you found out what you had
                // done afterwards.
                //
                // Committed as the *difference* from what has already been
                // applied rather than as the whole transform each time — that
                // one would land on top of itself once per frame. Taking the
                // difference against the target also keeps Shift's snaps
                // exact: the target is computed fresh from the pointer, so a
                // 45-degree turn is 45 degrees and not the sum of a hundred
                // roundings.
                if let Some(t) = transforming {
                    let target = transform_for(t, origin, doc, mods);
                    // A transform collapsed to nothing cannot be undone —
                    // a scale dragged through zero — and a step measured
                    // against it would be infinite. Waiting for the pointer to
                    // come back out is the only sane answer.
                    let c = t.applied.as_coeffs();
                    if (c[0] * c[3] - c[1] * c[2]).abs() < 1e-12 {
                        return ToolAction::None;
                    }
                    let step = target * t.applied.inverse();
                    t.applied = target;
                    return if step.as_coeffs() == Affine::IDENTITY.as_coeffs() {
                        ToolAction::None
                    } else {
                        ToolAction::TransformSelection { transform: step }
                    };
                }
                // **The artwork travels with the pointer.**
                //
                // A move used to be committed only on release, so the drag
                // showed a marquee stretched across the artwork and then the
                // artwork teleported — the gesture gave no feedback at all
                // about the thing it was doing. Applied by the step since the
                // last move, exactly as the camera already is, and collapsed
                // into a single undo step by `end_gesture` on release.
                if moving {
                    let _ = previous;
                    let whole = doc - origin;
                    let held = if mods.shift { along_45(whole) } else { whole };
                    let delta = held - *moved;
                    *moved = held;
                    return if delta.hypot() > 0.0 {
                        ToolAction::MoveSelection { delta }
                    } else {
                        ToolAction::None
                    };
                }
                match self.tool {
                    ToolId::Hand => ToolAction::PanView { delta_screen },
                    // The camera moves live so the user can see the framing
                    // they are choosing, rather than only on release.
                    ToolId::Camera => ToolAction::MoveCamera { delta_screen },
                    _ => ToolAction::None,
                }
            }
        }
    }

    pub fn pointer_up(&mut self, doc: Point, screen: Point, ctx: &ToolContext<'_>) -> ToolAction {
        self.pointer_up_at(doc, screen, ctx, None, None)
    }

    /// A pointer release the window has timed. See [`Self::pointer_down_at`].
    pub fn pointer_up_at(
        &mut self,
        doc: Point,
        screen: Point,
        ctx: &ToolContext<'_>,
        time: Option<f64>,
        pressure: Option<f64>,
    ) -> ToolAction {
        let now = match self.clock {
            Clock::Manual(t) => t,
            Clock::Wall(_) => time.unwrap_or_else(|| self.clock.now()),
        };
        let gesture = std::mem::replace(&mut self.gesture, Gesture::Idle);
        self.last_screen = screen;

        match gesture {
            Gesture::Idle => ToolAction::None,
            Gesture::Pivot { origin_screen, current, .. } => {
                if (screen - origin_screen).hypot() <= CLICK_SLOP_PX {
                    if self.tool == ToolId::FreeTransform && self.pivot_double_click(now, screen) {
                        ToolAction::ResetTransformPoint
                    } else {
                        ToolAction::None
                    }
                } else {
                    // Where the drag left it, caught on a handle or not.
                    let _ = doc;
                    ToolAction::SetTransformPoint { at: current }
                }
            }
            Gesture::Anchor {
                element,
                origin_screen,
                current,
                moving,
                on_click,
                dragged,
                ..
            } => {
                if !dragged && (screen - origin_screen).hypot() <= CLICK_SLOP_PX {
                    // A click: it may narrow or toggle the selection.
                    return match on_click {
                        Some(mode) => ToolAction::SelectAnchors {
                            elements: vec![element],
                            mode,
                        },
                        None => ToolAction::None,
                    };
                }
                // The last step, if the release came with no move after it.
                let delta = doc - current;
                if delta.hypot() <= f64::EPSILON {
                    ToolAction::None
                } else {
                    ToolAction::MoveAnchors {
                        elements: moving,
                        delta,
                    }
                }
            }
            Gesture::Handle {
                element,
                side,
                mirror,
                handle_at,
                origin,
                origin_screen,
                current,
                dragged,
                ..
            } => {
                if (!dragged && (screen - origin_screen).hypot() <= CLICK_SLOP_PX)
                    || doc == current
                {
                    ToolAction::None
                } else {
                    ToolAction::MoveHandle {
                        element,
                        side,
                        to: handle_at + (doc - origin),
                        mirror,
                    }
                }
            }
            Gesture::Pull {
                element,
                anchor_at,
                origin,
                origin_screen,
                current,
                dragged,
            } => {
                if (!dragged && (screen - origin_screen).hypot() <= CLICK_SLOP_PX)
                    || doc == current
                {
                    ToolAction::None
                } else {
                    ToolAction::PullHandles {
                        element,
                        to: anchor_at + (doc - origin),
                    }
                }
            }
            Gesture::Pen {
                origin,
                what,
                mods,
                dragged,
                ..
            } => {
                // Where the pointer let go is the last step of a drag.
                if dragged {
                    self.pen_drag(origin, what, doc, mods);
                }
                // Only the closing press ends the path on release; the others
                // leave it open for the next click.
                if what != PenPress::Close {
                    return ToolAction::None;
                }
                match self.pen.take() {
                    Some(pen) => pen_commit(pen.anchors, true, ctx.style),
                    None => ToolAction::None,
                }
            }
            Gesture::Freehand {
                mut samples,
                mods,
                mut axis,
            } => {
                let joins = matches!(self.tool, ToolId::Brush | ToolId::Pencil) && mods.shift;
                let doc = if joins {
                    constrain_to_axis(samples[0].point, doc, &mut axis)
                } else {
                    doc
                };
                if samples.last().is_none_or(|s| s.point != doc) {
                    samples.push(sample_at(doc, now, pressure));
                }
                // **Shift-click joins the dots**: a click with Shift held, after
                // a stroke, draws a straight one from where that stroke ended.
                let slop = CLICK_SLOP_PX / ctx.zoom.max(f64::MIN_POSITIVE);
                let clicked = samples.iter().all(|s| (s.point - samples[0].point).hypot() <= slop);
                if joins
                    && clicked
                    && let Some(from) = self.last_stroke_end
                {
                    samples = straight_samples(from, samples[0].point, samples[0].time, samples[0].pressure);
                }
                if matches!(self.tool, ToolId::Brush | ToolId::Pencil) {
                    self.last_stroke_end = samples.last().map(|s| s.point);
                }
                self.finish_freehand(samples, mods, ctx)
            }
            Gesture::Dragging {
                origin,
                mods,
                moving,
                transforming,
                ..
            } => self.finish_drag(origin, doc, mods, moving || transforming.is_some(), ctx, now, screen),
        }
    }

    /// Does the current gesture preview as painted artwork
    /// ([`Preview::Artwork`] or [`Preview::Painted`]) rather than as chrome?
    ///
    /// The cheap form of asking [`Self::preview`] and matching, for callers
    /// that only need the yes or no: building a brush preview costs real work
    /// per call, and it is already built once a frame to be drawn.
    pub fn painting_preview(&self) -> bool {
        match self.gesture {
            Gesture::Freehand { .. } => matches!(self.tool, ToolId::Brush | ToolId::Pencil),
            // A shape tool's drag previews the shape itself; see `preview`.
            Gesture::Dragging {
                moving: false,
                transforming: None,
                ..
            } => self.is_shape_tool(),
            _ => false,
        }
    }

    /// The tools that drag out a shape from a fixed origin.
    fn is_shape_tool(&self) -> bool {
        matches!(
            self.tool,
            ToolId::Rectangle | ToolId::Oval | ToolId::PolyStar | ToolId::Line
        )
    }

    /// The current preview, for drawing feedback on the stage.
    pub fn preview(&self, ctx: &ToolContext<'_>) -> Preview {
        match &self.gesture {
            Gesture::Idle if self.tool == ToolId::Pen => self.pen_preview(ctx),
            Gesture::Pen { .. } => self.pen_preview(ctx),
            Gesture::Idle => Preview::None,
            Gesture::Pivot { current, .. } => Preview::Pivot(*current),
            // The path itself is reshaped as the pointer moves and the stage
            // draws its anchors and handles, so there is no outline to add.
            Gesture::Anchor { .. } | Gesture::Handle { .. } | Gesture::Pull { .. } => {
                Preview::None
            }
            Gesture::Freehand { samples, .. } => match self.tool {
                // The lasso previews the region it is enclosing, closed, so the
                // user can see what is about to be caught rather than only the
                // line they have drawn so far.
                ToolId::Lasso => match lasso_region(samples) {
                    Some(path) => Preview::Shape(path),
                    None => Preview::None,
                },
                ToolId::Eraser if ctx.style.eraser_faucet => Preview::None,
                ToolId::Eraser => Preview::Stroke {
                    path: centreline_of(samples, eraser_conditioning()),
                    width: ctx.style.eraser_size.max(0.5),
                },
                // A soft brush previews its own pixels, because the pixels are
                // the point: an outline of where the paint would go says
                // nothing about how it fades.
                ToolId::Brush if ctx.style.brush.kind == buzz_ui::BrushKind::Raster => {
                    match paint_soft_stroke(samples, ctx.style) {
                        Some((canvas, brush)) => {
                            let area = canvas.area();
                            // A fresh identity every move, because every move
                            // really is new pixels — which `to_asset` gives
                            // without being asked, since a bitmap's identity is
                            // issued at construction rather than worked out.
                            let asset = std::sync::Arc::new(canvas.to_asset(
                                buzz_scene::ImageId(0),
                                "preview",
                                &brush,
                            ));
                            let mut fill = buzz_scene::ImageFill::new(asset, area);
                            fill.smooth = false;
                            Preview::Painted {
                                area,
                                paint: buzz_scene::Paint::Image(Box::new(fill)),
                            }
                        }
                        None => Preview::None,
                    }
                }
                // An effect brush previews the exact artwork the release will
                // commit: same pieces, same seed, same everything. Bitmap
                // pieces are given a throwaway identity, exactly as the soft
                // brush's preview is.
                ToolId::Brush if ctx.style.brush.kind == buzz_ui::BrushKind::Effect => {
                    let pieces = build_effect_pieces(samples, ctx.style);
                    if pieces.is_empty() {
                        Preview::None
                    } else {
                        Preview::Artwork(art_pieces_as_shapes(&pieces))
                    }
                }
                // A wave previews its **first frame**, which is the frame the
                // release commits first. Previewing the whole cycle at once
                // would show a smear nobody is going to draw.
                ToolId::Brush if ctx.style.brush.kind == buzz_ui::BrushKind::Wave => {
                    let pieces = build_wave_pieces(samples, ctx.style, 0.0);
                    if pieces.is_empty() {
                        Preview::None
                    } else {
                        Preview::Artwork(art_pieces_as_shapes(&pieces))
                    }
                }
                // A brush captured from artwork, stamping that artwork's own
                // colours and textures. Same builder and budget as the commit,
                // so what is on screen while drawing is what lands.
                ToolId::Brush if ctx.style.brush.stamps_its_own_paint() => {
                    let budget = buzz_geom::BrushBudget::default();
                    let shapes = build_stamped_artwork(samples, ctx.style, &budget);
                    if shapes.is_empty() {
                        Preview::None
                    } else {
                        Preview::Artwork(shapes)
                    }
                }
                // **The brush previews the committed stroke itself.** Same
                // builder, same budget as the release — smoothing, taper and
                // width response all happen *while drawing*, and nothing
                // changes when the pointer lifts. The budgets already bound
                // the cost of one stroke; a preview that took a cheaper path
                // here would buy a little speed by re-shaping the artwork on
                // release, which is the wrong trade for a drawing tool.
                ToolId::Brush => {
                    let budget = buzz_geom::BrushBudget::default();
                    match vector_brush_shape(samples, ctx.style, ctx.zoom, &budget, false) {
                        Some(shape) => Preview::Artwork(vec![shape]),
                        None => Preview::Stroke {
                            path: centreline_of(samples, ctx.style.brush.conditioning()),
                            width: ctx.style.brush.size.max(1.0),
                        },
                    }
                }
                // **The pencil previews its own ink**, in its colour and at its
                // width — the line the release will commit, not a hairline
                // that turns into something thicker when the pointer lifts.
                ToolId::Pencil => match pencil_shape(samples, ctx.style, false) {
                    Some(shape) => Preview::Artwork(vec![shape]),
                    None => Preview::None,
                },
                _ => Preview::Stroke {
                    path: centreline_of(samples, ctx.style.brush.conditioning()),
                    width: brush_width(self.tool, ctx.style),
                },
            },
            // **A move previews nothing.** The artwork is already travelling
            // with the pointer (see `pointer_move`), and an outline over the
            // top of it would be a second, redundant answer to "where is this
            // going?" — drawn in the place the artwork already is.
            Gesture::Dragging { moving: true, .. } => Preview::None,
            // A live transform shows itself, for the same reason a move does.
            Gesture::Dragging {
                transforming: Some(_),
                ..
            } => Preview::None,
            Gesture::Dragging {
                origin,
                current,
                mods,
                ..
            } => match self.tool {
                ToolId::Rectangle
                | ToolId::Oval
                | ToolId::PolyStar
                | ToolId::Line => match build_shape_path(self.tool, *origin, *current, *mods, ctx.style) {
                    // **The shape previews as itself** — its fill, its stroke
                    // colour and its real stroke width — built by the same
                    // function the release commits, so nothing changes when
                    // the pointer lifts. A shape that would paint nothing (no
                    // fill or stroke enabled) still shows its outline, or the
                    // drag would be invisible.
                    Some(path) => {
                        let shape = new_shape_data(self.tool, path, ctx.style);
                        if shape_paints(&shape) {
                            Preview::Artwork(vec![shape])
                        } else {
                            Preview::Shape(shape.path)
                        }
                    }
                    None => Preview::None,
                },
                ToolId::Zoom => Preview::Marquee(Rect::from_points(*origin, *current)),
                ToolId::Eyedropper if copies_texture(*origin, *current, ctx.zoom) => {
                    Preview::Marquee(Rect::from_points(*origin, *current))
                }

                // What the drag *began* on decides what it previews, exactly
                // as it decides what the release commits — the pointer's shape
                // there is the promise, and the preview has to keep it.
                ToolId::FreeTransform | ToolId::Selection | ToolId::Subselection => {
                    // Only Free Transform has a gizmo. The Selection and
                    // Subselection tools — Animate's arrows — have no handles,
                    // ring or transformation point, so their drags are always
                    // the rubber band.
                    let zone = match (ctx.pivot, ctx.selection_box) {
                        (Some(pivot), Some(frame)) if self.tool == ToolId::FreeTransform => {
                            let grab = TRANSFORM_GRAB_PX / ctx.zoom.max(f64::MIN_POSITIVE);
                            Some((pivot, frame, self.zone_at(frame, pivot, *origin, grab)))
                        }
                        _ => None,
                    };
                    // A marquee everywhere the tools do not transform —
                    // Free Transform included, so its drags preview the
                    // same rubber band as Selection's.
                    let marquee = || Preview::Marquee(Rect::from_points(*origin, *current));
                    match zone {
                        Some((_, _, TransformZone::Pivot)) => Preview::Pivot(*current),

                        // **The live preview.** The affine is built by the same
                        // functions the release calls, so what is drawn is what
                        // will happen rather than a second approximation of it.
                        // Nothing is edited until the pointer comes up, so the
                        // whole drag is still one undo step.
                        //
                        // A rotation goes through `transform_in_frame` as well,
                        // since Alt turns it about a corner of the box rather
                        // than about the transformation point.
                        Some((pivot, frame, zone @ TransformZone::Rotate)) => {
                            Preview::Transform(transform_in_frame(
                                zone, pivot, frame, *origin, *current, *mods,
                            ))
                        }
                        //
                        // Corner, side and edge all go through
                        // `transform_in_frame`, so they are worked out in the
                        // box's own axes here exactly as on the move that
                        // commits them.
                        Some((pivot, frame, zone @ TransformZone::Corner))
                        | Some((pivot, frame, zone @ TransformZone::Side(_)))
                        | Some((pivot, frame, zone @ TransformZone::Edge(_)))
                            if self.tool == ToolId::FreeTransform =>
                        {
                            Preview::Transform(transform_in_frame(
                                zone, pivot, frame, *origin, *current, *mods,
                            ))
                        }

                        _ => marquee(),
                    }
                }
                _ => Preview::None,
            },
        }
    }

    /// **The Pen's path so far**, built by the function that commits it, with
    /// the rubber band to the pointer and the marks the stage draws over it.
    fn pen_preview(&self, ctx: &ToolContext<'_>) -> Preview {
        let Some(pen) = self.pen.as_ref().filter(|p| !p.anchors.is_empty()) else {
            return Preview::None;
        };
        let Some(shape) = pen_shape(&pen.anchors, false, ctx.style) else {
            return Preview::None;
        };
        let last = pen.anchors[pen.anchors.len() - 1];
        let resting = matches!(self.gesture, Gesture::Idle);
        let rubber = pen.hover.filter(|_| resting).and_then(|to| {
            let next = PenAnchor { at: to, incoming: None, outgoing: None };
            let mut path = BezPath::new();
            path.move_to(last.at);
            pen_segment(&mut path, &last, &next);
            Some(path)
        });
        let grab = ANCHOR_GRAB_PX / ctx.zoom.max(f64::MIN_POSITIVE);
        let ring = (pen.anchors.len() >= 2)
            .then(|| pen.anchors[0].at)
            .filter(|first| resting && pen.hover.is_some_and(|h| (h - *first).hypot() <= grab));
        let handles = [last.incoming, last.outgoing]
            .into_iter()
            .flatten()
            .map(|h| (last.at, h))
            .collect();
        Preview::Pen {
            shape,
            rubber,
            anchors: pen.anchors.iter().map(|a| a.at).collect(),
            handles,
            ring,
        }
    }

    fn finish_freehand(
        &self,
        samples: Vec<buzz_geom::StrokeSample>,
        mods: Mods,
        ctx: &ToolContext<'_>,
    ) -> ToolAction {
        // A brush tap paints a dot and an eraser's rubs one out, so one sample
        // is enough for them; every other freehand tool needs a real drag.
        let is_brush = self.tool == ToolId::Brush;
        if samples.len() < 2 && !is_brush && self.tool != ToolId::Eraser {
            return ToolAction::None;
        }

        // **Hold Control to flip merge and build-up for the stroke in hand.**
        //
        // The Build-up toggle in the tool options sets the usual behaviour;
        // Control overrides it for this one stroke — down to build up over a
        // merging default, up to merge over a build-up default — the same way a
        // modifier flips other tools without disturbing their setting. Only the
        // brush honours build-up, so this is the only tool it changes; the
        // flipped copy is made only when it is actually needed.
        let flipped_style;
        let style: &DrawStyle = if is_brush && mods.ctrl {
            flipped_style = {
                let mut s = ctx.style.clone();
                s.brush.build_up = !s.brush.build_up;
                s
            };
            &flipped_style
        } else {
            ctx.style
        };

        match self.tool {
            ToolId::Lasso => match lasso_region(&samples) {
                Some(region) => ToolAction::PickInRegion {
                    region,
                    additive: mods.shift,
                },
                None => ToolAction::None,
            },
            ToolId::Eraser if ctx.style.eraser_faucet => match samples.last() {
                Some(at) => ToolAction::Faucet { point: at.point },
                None => ToolAction::None,
            },
            ToolId::Eraser => ToolAction::Erase {
                path: centreline_of(&samples, eraser_conditioning()),
                width: ctx.style.eraser_size.max(0.5),
            },
            ToolId::Brush if ctx.style.brush.kind == buzz_ui::BrushKind::Raster => {
                match paint_soft_stroke(&samples, style) {
                    Some((canvas, brush)) => ToolAction::PaintRaster { canvas, brush },
                    None => ToolAction::None,
                }
            }
            ToolId::Brush if ctx.style.brush.kind == buzz_ui::BrushKind::Effect => {
                let pieces = build_effect_pieces(&samples, ctx.style);
                if pieces.is_empty() {
                    return ToolAction::None;
                }
                ToolAction::AddArtwork {
                    pieces,
                    label: ctx.style.brush.effect.label(),
                }
            }
            // A wave commits a *cycle*: one drawing per frame, seamlessly
            // looping, starting with the frame that was previewed. At one
            // frame it is an ordinary still, and goes down the ordinary path
            // so it costs no extra keyframe.
            ToolId::Brush if ctx.style.brush.kind == buzz_ui::BrushKind::Wave => {
                let label = ctx.style.brush.wave.label();
                if !ctx.style.brush.wave_settings.is_animated() {
                    let pieces = build_wave_pieces(&samples, ctx.style, 0.0);
                    if pieces.is_empty() {
                        return ToolAction::None;
                    }
                    return ToolAction::AddArtwork { pieces, label };
                }
                let frames =
                    buzz_scene::wave_loop(ctx.style.brush.wave, &wave_stroke(&samples, ctx.style));
                if frames.iter().all(Vec::is_empty) {
                    return ToolAction::None;
                }
                ToolAction::AddArtworkFrames { frames, label }
            }
            ToolId::Brush if ctx.style.brush.stamps_its_own_paint() => {
                let budget = buzz_geom::BrushBudget::default();
                let shapes = build_stamped_artwork(&samples, ctx.style, &budget);
                if shapes.is_empty() {
                    return ToolAction::None;
                }
                ToolAction::AddArtwork {
                    pieces: shapes
                        .into_iter()
                        .map(buzz_scene::ArtPiece::Shape)
                        .collect(),
                    label: "Brush",
                }
            }
            ToolId::Brush => {
                // The same builder, budget and paint the preview used on every
                // pointer move, so what was on screen while drawing is what is
                // committed — see `Preview::Artwork`.
                let budget = buzz_geom::BrushBudget::default();
                let Some(shape) = vector_brush_shape(&samples, style, ctx.zoom, &budget, true) else {
                    return ToolAction::None;
                };
                // The outlined brushes keep what they were built from, checked
                // against the very outline committed — see `BrushSpine`.
                let spine = style.brush.kind.is_outlined().then(|| {
                    let profile = brush_profile_for(&samples, &style.brush, ctx.zoom);
                    std::sync::Arc::new(buzz_geom::BrushSpine {
                        fingerprint: buzz_geom::brush::path_fingerprint(&shape.path),
                        samples: samples.clone(),
                        profile,
                    })
                });
                ToolAction::PaintStroke {
                    shape,
                    label: "Brush",
                    spine,
                    start: samples[0].point,
                    mode: style.brush.paint_mode,
                }
            }
            // The motion-path tool hands over the drawn curve, smoothed the same
            // way the pencil's is. A tap with no length is not a path.
            ToolId::MotionPath => {
                let path = centreline_of(&samples, ctx.style.brush.conditioning());
                if path.segments().next().is_none() {
                    return ToolAction::None;
                }
                ToolAction::DrawMotionPath { path }
            }
            _ => match pencil_shape(&samples, ctx.style, true) {
                Some(shape) => ToolAction::AddShape {
                    shape,
                    label: "Pencil",
                },
                None => ToolAction::None,
            },
        }
    }

    fn finish_drag(
        &mut self,
        origin: Point,
        end: Point,
        mods: Mods,
        moving: bool,
        ctx: &ToolContext<'_>,
        now: f64,
        screen: Point,
    ) -> ToolAction {
        let slop = CLICK_SLOP_PX / ctx.zoom.max(f64::MIN_POSITIVE);
        let was_click = (end - origin).hypot() <= slop;

        // **A move is already done.** `pointer_move` applied it step by step,
        // so the release has nothing left to commit — re-applying the whole
        // delta here would move the artwork twice as far as the pointer went.
        // `end_gesture` still collapses the run into one undo step.
        //
        // Taken before the transformation-point branch below, which asks how
        // close the press was to the pivot: the pivot has travelled with the
        // selection, so on a long move it can end up under the point the drag
        // started from and claim a gesture that was never about it.
        if moving && !was_click {
            return ToolAction::None;
        }

        match self.tool {
            // Animate's Gradient Transform: grab a grip and the ramp follows.
            // With nothing gradient-filled selected it selects, so picking the
            // shape you meant to adjust does not need a trip back to the
            // Selection tool.
            ToolId::GradientTransform => {
                let grab = TRANSFORM_GRAB_PX / ctx.zoom.max(f64::MIN_POSITIVE);
                match ctx
                    .gradient
                    .and_then(|(h, kind)| grip_at(h, kind, origin, grab))
                {
                    Some(grip) => ToolAction::DragGradient { grip, to: end },
                    None => ToolAction::PickAt {
                        point: end,
                        additive: mods.shift,
                    },
                }
            }
            ToolId::Selection | ToolId::Subselection => {
                if was_click {
                    return ToolAction::PickAt {
                        point: end,
                        additive: mods.shift,
                    };
                }

                // **A marquee over a sub-selected path selects its anchors.**
                //
                // Only when it catches some: one that sweeps none is still a
                // marquee over *objects*, so choosing another shape does not
                // need a trip back to the Selection tool. Shift adds to the
                // anchors already selected, as it does for objects.
                if self.tool == ToolId::Subselection {
                    let rect = Rect::from_points(origin, end);
                    let inside: Vec<usize> = ctx
                        .anchors
                        .iter()
                        .filter(|a| rect.contains(a.point))
                        .map(|a| a.element)
                        .collect();
                    if !inside.is_empty() {
                        return ToolAction::SelectAnchors {
                            elements: inside,
                            mode: if mods.shift {
                                AnchorSelect::Add
                            } else {
                                AnchorSelect::Replace
                            },
                        };
                    }
                }

                // A drag that began inside the selection has already returned
                // above; anything left is a marquee.
                ToolAction::PickInRect {
                    rect: Rect::from_points(origin, end),
                    additive: mods.shift,
                }
            }

            ToolId::FreeTransform => {
                let Some(frame) = ctx.selection_box else {
                    // No selection under the drag: a *click* picks one object,
                    // but a drag is a marquee — Animate's Free Transform
                    // rubber-bands the same way the Selection tool does, so
                    // the box the user drew is the box that selects.
                    if was_click {
                        return ToolAction::PickAt {
                            point: end,
                            additive: false,
                        };
                    }
                    return ToolAction::PickInRect {
                        rect: Rect::from_points(origin, end),
                        additive: mods.shift,
                    };
                };
                let pivot = ctx.pivot.unwrap_or_else(|| frame.center());
                let grab = TRANSFORM_GRAB_PX / ctx.zoom.max(f64::MIN_POSITIVE);

                // Which part of the gizmo the drag *started* on decides what
                // it does, exactly as in Animate: the pointer's shape there is
                // the promise, and changing the answer half way through a drag
                // would break it.
                let zone = self.zone_at(frame, pivot, origin, grab);
                match zone {
                    TransformZone::Pivot => {
                        if was_click {
                            // Animate's double-click on the circle puts it
                            // back in the middle; one click leaves it.
                            if self.pivot_double_click(now, screen) {
                                ToolAction::ResetTransformPoint
                            } else {
                                ToolAction::None
                            }
                        } else {
                            ToolAction::SetTransformPoint { at: end }
                        }
                    }
                    // **A click on a handle is a mis-grab of the gizmo**, not a
                    // selection. The handles are furniture drawn over the
                    // artwork, and picking whatever happens to lie under a
                    // corner would take the selection away from the very thing
                    // the user was lining up to transform.
                    // In Rotate Mode the artwork inside the box is a rotate
                    // grip too, but a click on it is still how another object
                    // inside the box gets chosen.
                    TransformZone::Rotate
                        if was_click && self.rotate_only() && frame.contains(origin) =>
                    {
                        ToolAction::PickAt {
                            point: end,
                            additive: mods.shift,
                        }
                    }
                    TransformZone::Corner
                    | TransformZone::Rotate
                    | TransformZone::Edge(_)
                    | TransformZone::Side(_)
                        if was_click =>
                    {
                        ToolAction::None
                    }

                    // **A click anywhere else selects.**
                    //
                    // Every click used to answer `None` once anything was
                    // selected, so Free Transform locked onto the first object
                    // you picked: you could transform it forever and never
                    // reach another one without changing tools and back. A
                    // click is how you choose what to work on, and that has to
                    // keep working while a gizmo is on screen.
                    TransformZone::Inside if was_click => ToolAction::PickAt {
                        point: end,
                        additive: mods.shift,
                    },
                    // Rotate, corner, side and edge are the one function the
                    // preview and every live move call, so a release cannot
                    // disagree with them about the box's own axes.
                    TransformZone::Corner
                    | TransformZone::Rotate
                    | TransformZone::Side(_)
                    | TransformZone::Edge(_) => ToolAction::TransformSelection {
                        transform: transform_in_frame(zone, pivot, frame, origin, end, mods),
                    },
                    // A move is already applied move by move; see the early
                    // return above. Anything that still reads "drag began
                    // inside the selection" is a marquee, so the box selects
                    // rather than the release being a no-op.
                    TransformZone::Inside => ToolAction::PickInRect {
                        rect: Rect::from_points(origin, end),
                        additive: mods.shift,
                    },
                }
            }

            // Text places where you click — the editor shapes the glyphs.
            ToolId::Text => ToolAction::PlaceText { at: end },
            ToolId::Rectangle | ToolId::Oval | ToolId::PolyStar | ToolId::Line => {
                if was_click {
                    return ToolAction::None;
                }
                let Some(path) = build_shape_path(self.tool, origin, end, mods, ctx.style) else {
                    return ToolAction::None;
                };
                ToolAction::AddShape {
                    shape: new_shape_data(self.tool, path, ctx.style),
                    label: shape_label(self.tool),
                }
            }

            // A wand click, wherever the pointer let go. There is nothing
            // useful a *drag* could mean for it, and treating a small
            // accidental drag as a miss would be a tool that ignores you.
            ToolId::MagicWand => ToolAction::WandAt {
                point: end,
                additive: mods.shift,
            },

            ToolId::PaintBucket => ToolAction::BucketFill { point: end },
            ToolId::InkBottle => ToolAction::ApplyStroke { point: end },
            // A drag copies the box as a texture (user 2026-12-09); one
            // under `COPY_TEXTURE_MIN_PX` on a side was a click that slipped.
            ToolId::Eyedropper if copies_texture(origin, end, ctx.zoom) => ToolAction::CopyTexture {
                area: Rect::from_points(origin, end),
            },
            ToolId::Eyedropper => ToolAction::SampleColor { point: end },

            ToolId::Zoom => {
                if was_click {
                    // Alt-click zooms out, as in Animate.
                    let factor = if mods.alt { 0.5 } else { 2.0 };
                    ToolAction::ZoomView {
                        factor,
                        at_screen: self.last_screen,
                    }
                } else {
                    // A drag zooms so its box fills the stage; Alt makes no
                    // difference, as in Animate.
                    ToolAction::ZoomBox {
                        rect: Rect::from_points(origin, end),
                    }
                }
            }

            // Both act during the drag; there is nothing left to do on release.
            ToolId::Hand | ToolId::Camera => ToolAction::None,
            _ => ToolAction::None,
        }
    }
}

/// **The shape a drag with `tool` lays down along `path`**, in the current
/// fill and stroke. One function for the preview and the release, so the
/// shape being dragged out is the one that lands.
fn new_shape_data(tool: ToolId, path: BezPath, style: &DrawStyle) -> ShapeData {
    shape_along(path, tool != ToolId::Line, style)
}

/// A shape along `path` in the current stroke, and the current fill when
/// `filled`.
fn shape_along(path: BezPath, filled: bool, style: &DrawStyle) -> ShapeData {
    // The shape's own extent is what a gradient fill is laid
    // across, so it has to be measured before the shape is built.
    let bounds = buzz_geom::Shape::bounding_box(&path);
    ShapeData {
        path,
        fill: filled
            .then(|| style.fill_for_new_shape(bounds))
            .flatten()
            .map(|paint| buzz_scene::FillSpec {
                paint,
                rule: buzz_geom::FillMode::NonZero,
                swatch: None,
            }),
        blend: buzz_scene::PaintBlend::Normal,
        stroke: style
            .stroke_for_new_shape()
            .map(|(color, width, hairline, stroke_kind)| buzz_scene::StrokeSpec {
                paint: buzz_scene::Paint::Solid(color),
                width,
                hairline,
                swatch: None,
                dash: stroke_kind.into(),
                ends: style.stroke_ends,
            }),
    }
}

/// One segment of the Pen's path, from `from` to `to`: straight when neither
/// has a handle on it, a cubic otherwise. The path is already at `from`.
fn pen_segment(path: &mut BezPath, from: &PenAnchor, to: &PenAnchor) {
    if from.outgoing.is_none() && to.incoming.is_none() {
        path.line_to(to.at);
    } else {
        path.curve_to(
            from.outgoing.unwrap_or(from.at),
            to.incoming.unwrap_or(to.at),
            to.at,
        );
    }
}

/// **The Pen's path** through `anchors`, closed back to the first or not. One
/// function for the preview and the commit.
fn pen_path(anchors: &[PenAnchor], closed: bool) -> BezPath {
    let mut path = BezPath::new();
    let Some(first) = anchors.first() else {
        return path;
    };
    path.move_to(first.at);
    for pair in anchors.windows(2) {
        pen_segment(&mut path, &pair[0], &pair[1]);
    }
    if closed {
        let last = &anchors[anchors.len() - 1];
        // A straight closing side is `close_path` alone.
        if last.outgoing.is_some() || first.incoming.is_some() {
            pen_segment(&mut path, last, first);
        }
        path.close_path();
    }
    path
}

/// The shape the Pen lays down along `anchors`: the stroke as set, and **the
/// fill only when it is closed**. With neither stroke nor fill on it strokes
/// anyway, as the Pencil does, so a path is never lost without a word.
fn pen_shape(anchors: &[PenAnchor], closed: bool, style: &DrawStyle) -> Option<ShapeData> {
    if anchors.is_empty() {
        return None;
    }
    let mut shape = shape_along(pen_path(anchors, closed), closed, style);
    if shape.stroke.is_none() && shape.fill.is_none() {
        shape.stroke = Some(buzz_scene::StrokeSpec {
            paint: buzz_scene::Paint::Solid(Color::BLACK),
            width: 1.0,
            hairline: false,
            swatch: None,
            dash: style.stroke_kind.into(),
            ends: style.stroke_ends,
        });
    }
    Some(shape)
}

/// Hand the finished Pen path over to be added — or nothing, when fewer than
/// two anchors are left. A last anchor on top of the one before it (the second
/// click of a double-click) is not an anchor of its own.
fn pen_commit(mut anchors: Vec<PenAnchor>, closed: bool, style: &DrawStyle) -> ToolAction {
    while anchors.len() >= 2 && (anchors[anchors.len() - 1].at - anchors[anchors.len() - 2].at).hypot() < 1e-9 {
        anchors.pop();
    }
    if anchors.len() < 2 {
        return ToolAction::None;
    }
    match pen_shape(&anchors, closed, style) {
        Some(shape) => ToolAction::AddShape { shape, label: PEN_LABEL },
        None => ToolAction::None,
    }
}

/// The undo label of a finished Pen path.
const PEN_LABEL: &str = "Draw Path";

/// Does `shape` put any paint down? A stroke of zero width does not.
fn shape_paints(shape: &ShapeData) -> bool {
    shape.fill.is_some()
        || shape
            .stroke
            .as_ref()
            .is_some_and(|s| s.hairline || s.width > 0.0)
}

fn shape_label(tool: ToolId) -> &'static str {
    match tool {
        ToolId::Rectangle => "Draw Rectangle",
        ToolId::Oval => "Draw Oval",
        ToolId::PolyStar => "Draw PolyStar",
        ToolId::Line => "Draw Line",
        _ => "Draw",
    }
}

fn brush_width(tool: ToolId, style: &DrawStyle) -> f64 {
    match tool {
        // Animate's brush is much fatter than the pencil at the same setting.
        ToolId::Brush => style.brush.size.max(2.0),
        _ => style.stroke_width.max(0.1),
    }
}

/// **The Eraser rubs where the pointer went**: no smoothing, no stabiliser. It
/// used to borrow the Brush's, so with a steadied brush the rub trailed behind
/// the hand and cut its corners, and what was rubbed over stayed (2026-12-24).
fn eraser_conditioning() -> buzz_geom::Conditioning {
    buzz_geom::Conditioning { smoothing: 0.0, stabiliser: 0.0, finished: true, unit: 0.0 }
}

/// **How the Pencil cleans its samples up.** Its own smoothing, not the
/// Brush's: Ink keeps the line as drawn, with no smoothing and no stabiliser.
fn pencil_conditioning(style: &DrawStyle, finished: bool) -> buzz_geom::Conditioning {
    let brush = style.brush.conditioning();
    match style.pencil_mode {
        buzz_ui::PencilMode::Ink => buzz_geom::Conditioning {
            smoothing: 0.0,
            stabiliser: 0.0,
            finished,
            unit: 0.0,
        },
        _ => buzz_geom::Conditioning {
            smoothing: style.pencil_smoothing.clamp(0.0, 1.0),
            stabiliser: brush.stabiliser,
            finished,
            unit: 0.0,
        },
    }
}

/// A smooth curve through the samples, conditioned first.
///
/// Used by the pencil, the eraser and every brush preview that is not painting
/// its own artwork. The samples are steadied and smoothed *before* the curve is
/// fitted, so the pencil gets the same stabiliser and smoothing the brush does —
/// Animate's Pencil has a Smoothing setting for the same reason, and the
/// pull-string stabiliser rides the same dial. Because the preview and the
/// commit call this identically, what is drawn on screen is what lands.
/// The pencil's line: the smoothed centreline, stroked in the current stroke
/// colour and width. Shared by the preview and the commit so they are the same
/// line; `finished` says whether the pointer has lifted (see
/// [`buzz_geom::Conditioning::finished`]).
fn pencil_shape(
    samples: &[buzz_geom::StrokeSample],
    style: &DrawStyle,
    finished: bool,
) -> Option<ShapeData> {
    if samples.len() < 2 {
        return None;
    }
    let (color, width, hairline, stroke_kind) = style
        .stroke_for_new_shape()
        .unwrap_or((Color::BLACK, 1.0, false, style.stroke_kind));
    let conditioning = pencil_conditioning(style, finished);
    let mut path = centreline_of(samples, conditioning);
    // **Put right when the pen lifts**, as in Animate: while it is down the line
    // is the one being drawn. A square or an oval becomes one; otherwise nearly
    // straight runs become lines, meeting at corners. The more it smooths, the
    // more counts as straight.
    if finished && style.pencil_mode == buzz_ui::PencilMode::Straighten {
        path = match buzz_geom::recognise(&path, buzz_geom::recognise::Tolerance::Normal) {
            Some((shape, kind)) if kind != buzz_geom::Recognised::Line => shape,
            _ => buzz_geom::straighten_drawing(&path, 1.0 + 6.0 * style.pencil_smoothing.clamp(0.0, 1.0)),
        };
    }
    Some(ShapeData {
        path,
        fill: None,
        stroke: Some(buzz_scene::StrokeSpec {
            paint: buzz_scene::Paint::Solid(color),
            width,
            hairline,
            swatch: None,
            dash: stroke_kind.into(),
            ends: style.stroke_ends,
        }),
        blend: buzz_scene::PaintBlend::Normal,
    })
}

/// **A move held to the nearest 45-degree line**, as Shift holds a drag in
/// Animate: horizontal, vertical or diagonal, the length along it kept.
fn along_45(d: Vec2) -> Vec2 {
    let length = d.hypot();
    if length == 0.0 {
        return d;
    }
    let step = std::f64::consts::FRAC_PI_4;
    let angle = (d.y.atan2(d.x) / step).round() * step;
    let (sin, cos) = angle.sin_cos();
    // The length projected on that line, so the pointer stays beside it.
    let along = d.x * cos + d.y * sin;
    Vec2::new(along * cos, along * sin)
}

/// `to`, held to the horizontal or vertical through `from` — whichever the
/// stroke set out along. The choice is made once, when the stroke has gone a
/// couple of units, and kept, so the line does not flip between the two as it
/// passes the diagonal.
fn constrain_to_axis(from: Point, to: Point, axis: &mut Option<bool>) -> Point {
    let d = to - from;
    if axis.is_none() && d.hypot() > 2.0 {
        *axis = Some(d.x.abs() >= d.y.abs());
    }
    match axis {
        Some(true) => Point::new(to.x, from.y),
        Some(false) => Point::new(from.x, to.y),
        None => from,
    }
}

/// A straight stroke from `from` to `to`, sampled every couple of units at an
/// even pace, ending at `time` — what Shift-click lays down.
fn straight_samples(
    from: Point,
    to: Point,
    time: f64,
    pressure: f64,
) -> Vec<buzz_geom::StrokeSample> {
    // A steady, unhurried pace: the width a speed brush gives it is its
    // ordinary drawn width rather than the thinnest a flick would make.
    let length = (to - from).hypot();
    let duration = (length / 300.0).max(0.05);
    let steps = ((length / 2.0).ceil() as usize).max(1);
    (0..=steps)
        .map(|i| {
            let t = i as f64 / steps as f64;
            buzz_geom::StrokeSample::with_pressure(
                from.lerp(to, t),
                pressure,
                time - duration * (1.0 - t),
            )
        })
        .collect()
}

fn centreline_of(
    samples: &[buzz_geom::StrokeSample],
    how: buzz_geom::brush::Conditioning,
) -> BezPath {
    let budget = buzz_geom::BrushBudget::default();
    let conditioned = buzz_geom::brush::condition(samples, how, &budget);
    buzz_geom::centreline(&conditioned)
}

/// The soft brush the current style describes.
fn soft_brush(style: &DrawStyle) -> buzz_scene::SoftBrush {
    buzz_scene::SoftBrush {
        // Size is a *width*, as it is for every other brush and as Animate
        // shows it; the raster brush works in radii.
        radius: (style.brush.size.max(0.5)) / 2.0,
        hardness: style.brush.hardness,
        flow: style.brush.flow,
        // The fill swatch, as the vector brush uses — a brush paints a filled
        // stroke, so its colour is the fill's.
        color: style.fill_color_for_preview(),
    }
}

/// Paint a soft-edged stroke, as artwork: a bitmap and the rectangle it fills.
///
/// `None` if the gesture painted nothing at all.
fn paint_soft_stroke(
    samples: &[buzz_geom::StrokeSample],
    style: &DrawStyle,
) -> Option<(buzz_scene::Canvas, buzz_scene::SoftBrush)> {
    let brush = soft_brush(style);
    let points: Vec<Point> = samples.iter().map(|s| s.point).collect();
    let canvas = buzz_scene::Canvas::for_stroke(&points, &brush)?;
    if canvas.is_blank() {
        return None;
    }
    Some((canvas, brush))
}

/// The closed region a lasso gesture has drawn.
///
/// The user is not asked to return to where they began: releasing the button
/// closes the loop with a straight line back to the start, which is what every
/// lasso in every editor does and what makes the tool usable at all.
///
/// `None` for a gesture too small to enclose anything — a stray click with the
/// Lasso selected should deselect, not cut a sliver out of the artwork under
/// the pointer.
fn lasso_region(samples: &[buzz_geom::StrokeSample]) -> Option<BezPath> {
    if samples.len() < 3 {
        return None;
    }
    let mut path = BezPath::new();
    path.move_to(samples[0].point);
    for s in &samples[1..] {
        path.line_to(s.point);
    }
    path.close_path();

    // Twice the enclosed area, by the shoelace formula. A gesture that went out
    // and came straight back encloses nothing, however long it was.
    let mut area = 0.0;
    for pair in samples.windows(2) {
        let (a, b) = (pair[0].point, pair[1].point);
        area += a.x * b.y - b.x * a.y;
    }
    let (first, last) = (samples[0].point, samples[samples.len() - 1].point);
    area += last.x * first.y - first.x * last.y;
    if (area / 2.0).abs() < 1.0 {
        return None;
    }
    Some(path)
}

/// Build what the brush will paint, whichever brush is selected.
///
/// Shared by the preview and the committed geometry so the two cannot drift
/// apart; they differ only in the budget they are given.
///
/// Returns `None` when a pattern brush has no source shape — a custom pattern
/// the user has not made yet — so the caller can fall back to something
/// visible rather than painting nothing.
fn build_brush_path(
    samples: &[buzz_geom::StrokeSample],
    style: &DrawStyle,
    zoom: f64,
    budget: &buzz_geom::BrushBudget,
    finished: bool,
) -> Option<BezPath> {
    let settings = &style.brush;

    match settings.kind {
        // Both outlined brushes are the same construction; what differs is
        // whether the width answers to anything, which the profile says.
        buzz_ui::BrushKind::Fluid | buzz_ui::BrushKind::Normal => Some(
            buzz_geom::brush::fluid_outline_live(
                samples,
                &brush_profile_for(samples, settings, zoom),
                budget,
                finished,
            )
            .path,
        ),
        // Not a single path at all: a soft stroke is pixels, built by
        // `paint_soft_stroke`; an effect stroke is a list of pieces, built by
        // `build_effect_pieces`; and a wave is a bundle of them per frame,
        // built by `build_wave_pieces`. Nothing here can describe them.
        buzz_ui::BrushKind::Raster | buzz_ui::BrushKind::Effect | buzz_ui::BrushKind::Wave => None,
        buzz_ui::BrushKind::Pattern | buzz_ui::BrushKind::Art => {
            let source = settings.pattern_path()?;
            // The stroke is conditioned first, so stamps follow the smoothed
            // curve rather than the jitter of the raw pointer.
            let how = buzz_geom::Conditioning {
                finished,
                ..settings.conditioning()
            };
            let conditioned = buzz_geom::brush::condition(samples, how, budget);
            if conditioned.len() < 2 {
                // A tap with a pattern brush lays down a single stamp, which
                // is what a stamp tool should do.
                let at = conditioned.first()?.point;
                return Some(kurbo::Affine::translate(at.to_vec2()) * source);
            }
            let spine = buzz_geom::centreline(&conditioned);
            Some(buzz_geom::stamp_along(&spine, &source, settings.fit(), budget).path)
        }
    }
}

/// One pointer sample, carrying the device's pressure when it reported any.
///
/// `None` is a device with no pressure sensor — a mouse, a trackpad, or a pen
/// whose driver did not send a force with this event — and reads as full
/// pressure, which is what a mouse is doing when it draws.
fn sample_at(point: Point, time: f64, pressure: Option<f64>) -> buzz_geom::StrokeSample {
    match pressure {
        Some(p) => buzz_geom::StrokeSample::with_pressure(point, p, time),
        None => buzz_geom::StrokeSample::new(point, time),
    }
}

/// The width profile to build this stroke with.
///
/// **Pressure falls back to speed when there was no pressure.** A device with
/// no sensor reports full pressure for every sample, so a pressure-driven
/// brush on a mouse paints a dead constant width — the setting appears to do
/// nothing, which is exactly the complaint. A stroke that never once came in
/// under full pressure did not come from a pen, so it is drawn the way a mouse
/// stroke should be: answering to speed.
///
/// A pen held at maximum for a whole stroke is treated as a mouse by this
/// rule. That is the honest cost of not being able to ask the device directly,
/// and it costs nothing visible: a stroke at one pressure throughout is a
/// stroke of one width, which is what speed gives it at one speed too.
pub(crate) fn brush_profile_for(
    samples: &[buzz_geom::StrokeSample],
    settings: &buzz_ui::BrushSettings,
    zoom: f64,
) -> buzz_geom::BrushProfile {
    let mut profile = settings.profile();
    // The hand works in screen pixels, whatever the zoom.
    profile.unit = if zoom.is_finite() && zoom > 0.0 { 1.0 / zoom } else { 1.0 };
    let saw_pressure = samples.iter().any(|s| s.pressure < 1.0);
    if matches!(profile.response, buzz_geom::WidthResponse::Pressure { .. }) && !saw_pressure {
        profile.response = buzz_geom::WidthResponse::Speed {
            reference_speed: settings.reference_speed.max(1.0),
        };
    }
    profile
}

/// The finished shape a vector brush stroke commits — and previews.
///
/// One function used by both, with the same budget, because they must be the
/// same artwork: the brush paints a filled stroke whose colour comes from the
/// fill swatch (as in Animate), and a gradient fill is laid across the
/// stroke's own bounds as they are *right now*, so the ramp settles into
/// place while the stroke is still being drawn instead of appearing on
/// release.
/// The smallest box, in screen pixels a side, an Eyedropper drag copies as a
/// texture; anything smaller samples a colour, as a click does.
pub const COPY_TEXTURE_MIN_PX: f64 = 8.0;

/// Whether an Eyedropper drag from `origin` to `end` (edit space, at `zoom`)
/// copies a texture.
fn copies_texture(origin: Point, end: Point, zoom: f64) -> bool {
    let z = zoom.max(f64::MIN_POSITIVE);
    (end.x - origin.x).abs() * z >= COPY_TEXTURE_MIN_PX && (end.y - origin.y).abs() * z >= COPY_TEXTURE_MIN_PX
}

fn vector_brush_shape(
    samples: &[buzz_geom::StrokeSample],
    style: &DrawStyle,
    zoom: f64,
    budget: &buzz_geom::BrushBudget,
    finished: bool,
) -> Option<ShapeData> {
    let path = build_brush_path(samples, style, zoom, budget, finished)?;
    if path.elements().is_empty() {
        return None;
    }
    let bounds = buzz_geom::Shape::bounding_box(&path);
    let paint = style
        .fill_for_new_shape(bounds)
        .unwrap_or(buzz_scene::Paint::Solid(Color::BLACK));
    Some(ShapeData {
        path,
        fill: Some(buzz_scene::FillSpec {
            paint,
            rule: buzz_geom::FillMode::NonZero,
            swatch: None,
        }),
        stroke: None,
        blend: style.brush.blend(),
    })
}

/// The artwork an effect stroke lays down, preview and commit alike.
fn build_effect_pieces(
    samples: &[buzz_geom::StrokeSample],
    style: &DrawStyle,
) -> Vec<buzz_scene::ArtPiece> {
    buzz_scene::effect_artwork(
        style.brush.effect,
        &buzz_scene::EffectStroke {
            samples,
            size: style.brush.size.max(1.0),
            color: style.fill_color_for_preview(),
            conditioning: style.brush.conditioning(),
        },
    )
}

/// The gesture a wave is generated from, as the style describes it.
///
/// One place, so the preview, the commit and the tests all ask for the same
/// wave — the same reason `build_effect_pieces` exists.
fn wave_stroke<'a>(
    samples: &'a [buzz_geom::StrokeSample],
    style: &DrawStyle,
) -> buzz_scene::WaveStroke<'a> {
    buzz_scene::WaveStroke {
        samples,
        size: style.brush.size.max(1.0),
        color: style.fill_color_for_preview(),
        conditioning: style.brush.conditioning(),
        settings: style.brush.wave_settings,
    }
}

/// One frame of a wave, at `phase`.
fn build_wave_pieces(
    samples: &[buzz_geom::StrokeSample],
    style: &DrawStyle,
    phase: f64,
) -> Vec<buzz_scene::ArtPiece> {
    buzz_scene::wave_artwork(style.brush.wave, &wave_stroke(samples, style), phase)
}

/// The artwork one stroke of a **captured** brush stamps.
///
/// Shared by the preview and the commit, under the same budget, for the same
/// reason every other brush here shares one: a stroke that changed the moment
/// the pointer lifted would not be the stroke the user drew.
///
/// The placements come from [`buzz_geom::stamp_transforms`] — the very
/// arithmetic an ordinary pattern brush uses — so a captured brush and a
/// built-in one put stamp seven in the same place.
fn build_stamped_artwork(
    samples: &[buzz_geom::StrokeSample],
    style: &DrawStyle,
    budget: &buzz_geom::BrushBudget,
) -> Vec<ShapeData> {
    let Some(stamp) = style.brush.pattern_stamp() else {
        return Vec::new();
    };
    let size = style.brush.size.max(0.01);

    // Conditioned first, so stamps follow the smoothed curve rather than the
    // jitter of the raw pointer — as the outline path does.
    let conditioned = buzz_geom::brush::condition(samples, style.brush.conditioning(), budget);
    if conditioned.len() < 2 {
        // A tap lays down a single stamp, which is what a stamp tool should
        // do — and what the outline path already does.
        return match conditioned.first() {
            Some(sample) => stamp.place_many(&[buzz_scene::stamp::tap_transform(sample.point, size)]).shapes,
            None => Vec::new(),
        };
    }
    stamp.lay_along(&buzz_geom::centreline(&conditioned), size, style.brush.fit(), budget).shapes
}

/// Art pieces as drawable shapes, for the preview.
///
/// Bitmap pieces are developed into throwaway image fills — identity zero,
/// exactly as the soft brush's preview does — because the preview renderer
/// draws paints, not coverage buffers. The committed artwork gets real ids
/// from the document's library instead; see `Editor::add_artwork`.
fn art_pieces_as_shapes(pieces: &[buzz_scene::ArtPiece]) -> Vec<ShapeData> {
    let mut register = |canvas: &buzz_scene::Canvas, brush: &buzz_scene::SoftBrush| {
        std::sync::Arc::new(canvas.to_asset(buzz_scene::ImageId(0), "preview", brush))
    };
    buzz_scene::art::to_shapes(pieces, &mut register)
}

fn contains(rect: Rect, p: Point) -> bool {
    p.x >= rect.x0 && p.x <= rect.x1 && p.y >= rect.y0 && p.y <= rect.y1
}

/// Build the path for a drag-created shape.
///
/// Shift constrains: squares, circles, and lines to 45° steps — all Animate
/// behaviours a user will reach for without thinking. Alt grows the Rectangle,
/// Oval and Line from the press point as their centre. The PolyStar's press is
/// its centre and the pointer one vertex: the distance is the radius and the
/// angle turns the shape (Shift holds it to 45° steps).
///
/// The preview and the release both call this, so the shape dragged out is the
/// shape that lands.
fn build_shape_path(
    tool: ToolId,
    origin: Point,
    end: Point,
    mods: Mods,
    style: &DrawStyle,
) -> Option<BezPath> {
    if tool == ToolId::PolyStar {
        let d = end - origin;
        let radius = d.hypot();
        if !(radius > 0.0) {
            return None;
        }
        let mut angle = d.y.atan2(d.x);
        if mods.shift {
            let step = std::f64::consts::FRAC_PI_4;
            angle = (angle / step).round() * step;
        }
        return Some(polystar_path(origin, radius, angle, &style.polystar));
    }

    let mut origin = origin;
    let mut end = end;

    if mods.shift {
        match tool {
            ToolId::Rectangle | ToolId::Oval => {
                let dx = end.x - origin.x;
                let dy = end.y - origin.y;
                let size = dx.abs().max(dy.abs());
                end = Point::new(origin.x + size * dx.signum(), origin.y + size * dy.signum());
            }
            ToolId::Line => {
                let d = end - origin;
                let angle = d.y.atan2(d.x);
                let step = std::f64::consts::FRAC_PI_4;
                let snapped = (angle / step).round() * step;
                let length = d.hypot();
                end = Point::new(
                    origin.x + length * snapped.cos(),
                    origin.y + length * snapped.sin(),
                );
            }
            _ => {}
        }
    }

    // **Alt draws from the centre**: the press is the middle, so the far
    // corner is the pointer's mirror through it. Done after Shift, so a square
    // or a 45-degree line grows evenly both ways.
    if mods.alt && matches!(tool, ToolId::Rectangle | ToolId::Oval | ToolId::Line) {
        origin = Point::new(2.0 * origin.x - end.x, 2.0 * origin.y - end.y);
    }

    let rect = Rect::from_points(origin, end);
    if rect.width() <= 0.0 && rect.height() <= 0.0 {
        return None;
    }

    Some(match tool {
        ToolId::Rectangle => rounded_rect_path(rect, style.rect_corner_radius),
        ToolId::Oval => {
            if mods.shift {
                Circle::new(rect.center(), rect.width().min(rect.height()) / 2.0).to_path(1e-3)
            } else {
                Ellipse::new(
                    rect.center(),
                    (rect.width() / 2.0, rect.height() / 2.0),
                    0.0,
                )
                .to_path(1e-3)
            }
        }
        ToolId::Line => Line::new(origin, end).to_path(1e-6),
        _ => return None,
    })
}

/// A rectangle with its corners rounded to `radius`, held to half the short
/// side. A radius of nothing is the plain rectangle, path for path.
fn rounded_rect_path(rect: Rect, radius: f64) -> BezPath {
    let radius = radius.min(rect.width().min(rect.height()) / 2.0);
    if radius > 0.0 {
        kurbo::RoundedRect::from_rect(rect, radius).to_path(1e-3)
    } else {
        rect.to_path(1e-6)
    }
}

/// **A polygon or a star**, its first vertex at `angle` from `center` — what
/// the PolyStar tool lays down. A star alternates the outer radius with an
/// inner one of `point_size` times it; a polygon is the outer vertices alone.
fn polystar_path(center: Point, radius: f64, angle: f64, how: &buzz_ui::PolyStarStyle) -> BezPath {
    let sides = how.sides_clamped();
    let inner = radius * how.point_size_clamped();
    let count = if how.star { sides * 2 } else { sides };
    let step = std::f64::consts::TAU / count as f64;
    let mut path = BezPath::new();
    for i in 0..count {
        let r = if how.star && i % 2 == 1 { inner } else { radius };
        let a = angle + step * i as f64;
        let p = Point::new(center.x + r * a.cos(), center.y + r * a.sin());
        if i == 0 {
            path.move_to(p);
        } else {
            path.line_to(p);
        }
    }
    path.close_path();
    path
}

/// Scale the selection by dragging, anchored at the opposite corner.
/// How far from a handle a grab still counts, in screen pixels.
pub(crate) const TRANSFORM_GRAB_PX: f64 = 8.0;
/// The longest gap between the two clicks of a double-click, in seconds.
pub(crate) const DOUBLE_CLICK_SECS: f64 = 0.5;

/// Which part of the Free Transform gizmo a drag started on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TransformZone {
    /// The transformation point itself.
    Pivot,
    /// A corner handle: scale.
    Corner,
    /// Just outside a corner: rotate.
    Rotate,
    /// A mid-edge handle: **squeeze or stretch in one axis**. `true` for a
    /// handle on a horizontal edge — the top or the bottom — which scales in y.
    ///
    /// The square drawn at the middle of each edge, and the answer to "press
    /// it down from the top". Dragging the edge *line* still skews; this is
    /// the handle sitting on it, and it is the only part of the gizmo that
    /// changes one dimension without touching the other.
    Side(bool),
    /// An edge: skew. `true` for a horizontal edge, which shears in x.
    Edge(bool),
    /// Anywhere else within the selection: move it.
    Inside,
}

/// Work out what a drag starting at `at` means.
///
/// The order matters and matches what is drawn: the circle wins over the box
/// it sits inside, a corner wins over the ring around it, and the ring wins
/// over the edges it overlaps at the ends — otherwise the corner of a small
/// selection would be three things at once.
/// Which gradient grip is within `grab` of `at`, if any.
///
/// **The centre is tested last**, deliberately. All four grips sit on the ramp
/// and the focus starts *on top of* the centre when the focal point is zero —
/// which is its default, so it is the usual case. Testing the centre first
/// would make the focus unreachable on every gradient that had not already been
/// adjusted. Nearest-wins would flicker between them when they coincide; an
/// explicit order does not.
pub fn grip_at(
    handles: buzz_scene::GradientHandles,
    kind: buzz_scene::GradientKind,
    at: Point,
    grab: f64,
) -> Option<GradientGrip> {
    let near = |p: Point| (at - p).hypot() <= grab;

    if kind == buzz_scene::GradientKind::Radial && near(handles.focus) {
        return Some(GradientGrip::Focus);
    }
    if near(handles.end) {
        return Some(GradientGrip::End);
    }
    if near(handles.width) {
        return Some(GradientGrip::Width);
    }
    if near(handles.center) {
        return Some(GradientGrip::Center);
    }
    None
}

/// The whole transform a drag from `origin` to `end` asks for.
///
/// Built by the same functions the release used to call, from the bounds as
/// they were when the drag began — so the answer depends only on where the
/// pointer is now, never on how it got there. That is what lets each move
/// commit the difference and still land exactly where a single commit would.
///
/// A free function rather than a method: it needs nothing from the machine,
/// and asking `self` for it while the gesture is mutably borrowed is a borrow
/// the compiler is right to refuse.
fn transform_for(t: &Transforming, origin: Point, end: Point, mods: Mods) -> Affine {
    transform_in_frame(t.zone, t.pivot, t.frame, origin, end, mods)
}

/// The transform a drag on `zone` asks for, **worked out in the box's own
/// axes** and handed back on the focal plane.
///
/// One function for the live preview, every live move and the release, so the
/// three cannot disagree about which way is "along the object's width".
///
/// # Why a scale is not computed on the focal plane
///
/// `scale_about_corner`, `scale_about_side` and `skew_about` all scale or shear
/// along x and y. On a box turned 30 degrees those are not the box's own
/// directions, and a stretch along world x shears the rectangle into a rhombus.
/// So the pointer and the pivot are carried into the box's own space (`Fi`), the
/// existing functions are run there against `box.local`, and the answer is
/// carried back out: `F * T_local * Fi`. Corners then hold the opposite corner
/// of the *turned* box, Shift keeps the proportions along its own axes, and a
/// side handle stretches only the object's own width or height.
///
/// A rotation needs none of that — a turn is the same in any frame — and is
/// worked out on the focal plane as it always was. With a box that is not turned
/// the maths below is skipped altogether, so that case is exactly what it was.
///
/// **Alt turns about the opposite corner**, as in Animate: the corner of the
/// (turned) box furthest from where the drag began stays where it is, and the
/// transformation point is left out of it. Shift still snaps the turn to 45
/// degrees. Alt's other meaning — scale about the point — is unchanged below.
fn transform_in_frame(
    zone: TransformZone,
    pivot: Point,
    frame: TransformBox,
    origin: Point,
    end: Point,
    mods: Mods,
) -> Affine {
    if matches!(zone, TransformZone::Pivot | TransformZone::Inside) {
        return Affine::IDENTITY;
    }
    if zone == TransformZone::Rotate {
        let about = if mods.alt {
            opposite_corner(frame, origin)
        } else {
            pivot
        };
        return rotate_about(about, origin, end, mods.shift);
    }

    let turned = frame.to_doc != Affine::IDENTITY;
    let back = if turned {
        let c = frame.to_doc.as_coeffs();
        let det = c[0] * c[3] - c[1] * c[2];
        // A singular box has no axes to work in, and nothing to scale.
        if !(det.abs() > 0.0 && det.is_finite()) {
            return Affine::IDENTITY;
        }
        frame.to_doc.inverse()
    } else {
        Affine::IDENTITY
    };
    let (origin, end, pivot) = if turned {
        (back * origin, back * end, back * pivot)
    } else {
        (origin, end, pivot)
    };

    let local = frame.local;
    let t = match zone {
        TransformZone::Corner => {
            if mods.alt {
                scale_about(pivot, local, origin, end, mods.shift)
            } else {
                scale_about_corner(local, origin, end, mods.shift)
            }
        }
        TransformZone::Side(horizontal) => {
            scale_about_side(pivot, local, origin, end, horizontal, mods)
        }
        TransformZone::Edge(horizontal) => skew_about(pivot, local, origin, end, horizontal),
        TransformZone::Rotate | TransformZone::Pivot | TransformZone::Inside => Affine::IDENTITY,
    };
    if turned {
        frame.to_doc * t * back
    } else {
        t
    }
}

pub(crate) fn transform_zone(
    frame: TransformBox,
    pivot: Point,
    at: Point,
    grab: f64,
) -> TransformZone {
    // Everything below is measured on the focal plane, against the box's
    // *turned* corners and edges — with a box that is not turned they are the
    // axis-aligned ones, and the answers are the ones this has always given.
    let corners = frame.corners();
    let nearest = corners
        .iter()
        .map(|c| (*c - at).hypot())
        .fold(f64::INFINITY, f64::min);
    let to_pivot = (at - pivot).hypot();

    // A little more forgiving than a handle: the circle is small, it is often
    // parked over artwork you are looking at rather than over a corner, and
    // missing it silently *moves the artwork* instead — which is the one
    // outcome worth spending a few pixels to avoid.
    //
    // **But never at the cost of a corner.** On a small selection the centre
    // sits within a handle's reach of every corner, so a pivot that always won
    // its radius left the corners — and therefore resizing — dead: the pointer
    // showed the resize arrow and the drag moved the artwork instead. The pivot
    // takes its zone only where the press is at least as close to it as to the
    // nearest corner. A point genuinely on a corner scales; a pivot parked *on*
    // a corner still wins there, because the two distances tie.
    if to_pivot <= grab * 1.5 && to_pivot <= nearest {
        return TransformZone::Pivot;
    }
    if nearest <= grab {
        return TransformZone::Corner;
    }

    // **The mid-edge handles**, which are drawn as squares exactly here — see
    // `stage::draw_selection_chrome`. Tested before the edge lines they sit
    // on, so the handle wins over the skew zone it overlaps: a square you can
    // see is a promise that grabbing it does one thing, and the line either
    // side of it is where the other one lives.
    //
    // `true` is the box's own top or bottom, however far it has turned.
    let [top, bottom, left, right] = frame.mid_edges();
    for (p, horizontal) in [(top, true), (bottom, true), (left, false), (right, false)] {
        if (p - at).hypot() <= grab {
            return TransformZone::Side(horizontal);
        }
    }

    // An edge, but not near a corner: skew along it. The distance to the edge
    // *segment*, with `grab` shaved off each end so the corners win — the top
    // and bottom first, as they always were.
    let near_edge = |from: Point, to: Point| {
        let along = to - from;
        let length = along.hypot();
        if length < 1e-12 {
            return false;
        }
        let unit = along / length;
        let rel = at - from;
        let reach = rel.dot(unit);
        let off = rel.cross(unit).abs();
        off <= grab && reach > grab && reach < length - grab
    };
    if near_edge(corners[0], corners[1]) || near_edge(corners[3], corners[2]) {
        return TransformZone::Edge(true);
    }
    if near_edge(corners[0], corners[3]) || near_edge(corners[1], corners[2]) {
        return TransformZone::Edge(false);
    }

    // Animate's rotate ring: just *outside* a corner, where the pointer turns
    // into the rotation cursor.
    //
    // **After the edges, not before** (user 2026-11-25: skew "shall work
    // smooth"). The ring reaches three handles out from each corner, so on a
    // small part — an arm inside a character, a few dozen pixels long — the
    // rings of its two corners met along the whole edge, and a press on the
    // edge turned the part instead of skewing it. The edge line is skew all
    // the way between its handles; the ring is what is left round the corner.
    if nearest <= grab * 3.0 && !frame.contains(at) {
        return TransformZone::Rotate;
    }

    TransformZone::Inside
}

/// [`transform_zone`], with **Rotate Mode** folded in when `rotate_only`.
///
/// The transformation point stays the transformation point, and empty stage
/// outside the box stays `Inside` (a marquee). Everything else — every handle,
/// every edge, the ring and the artwork within the box — turns.
///
/// Public to the crate so the cursor asks the same question the press does.
pub(crate) fn effective_zone(
    rotate_only: bool,
    frame: TransformBox,
    pivot: Point,
    at: Point,
    grab: f64,
) -> TransformZone {
    let zone = transform_zone(frame, pivot, at, grab);
    if !rotate_only {
        return zone;
    }
    match zone {
        TransformZone::Pivot => TransformZone::Pivot,
        TransformZone::Inside if !frame.contains(at) => TransformZone::Inside,
        _ => TransformZone::Rotate,
    }
}

/// The corner of the box opposite the one nearest `at` — what an Alt-rotation
/// holds still. Measured on the focal plane against the box's turned corners, so
/// "opposite" is the box's own opposite however far it has turned.
fn opposite_corner(frame: TransformBox, at: Point) -> Point {
    let corners = frame.corners();
    let nearest = (0..4)
        .min_by(|&a, &b| {
            (corners[a] - at)
                .hypot()
                .total_cmp(&(corners[b] - at).hypot())
        })
        .unwrap_or(0);
    corners[(nearest + 2) % 4]
}

/// The angle a drag has swept about `pivot`, snapped to 45 degrees with Shift.
///
/// Pulled out of `rotate_about` so a live rotation can ask for the angle alone
/// and commit the part of it that is left.
fn angle_of(pivot: Point, origin: Point, end: Point, snap: bool) -> f64 {
    let from = origin - pivot;
    let to = end - pivot;
    // A drag that began on the pivot has no direction to measure from.
    if from.hypot() < 1e-9 || to.hypot() < 1e-9 {
        return 0.0;
    }
    let angle = to.y.atan2(to.x) - from.y.atan2(from.x);
    if snap {
        let step = std::f64::consts::FRAC_PI_4;
        (angle / step).round() * step
    } else {
        angle
    }
}

/// Rotation about a point, by the angle the drag swept.
///
/// With Shift the angle snaps to 45°, as Animate does.
fn rotate_about(pivot: Point, origin: Point, end: Point, snap: bool) -> Affine {
    let angle = angle_of(pivot, origin, end, snap);
    Affine::translate(pivot.to_vec2()) * Affine::rotate(angle) * Affine::translate(-pivot.to_vec2())
}

/// Scale about an arbitrary point rather than the opposite corner.
fn scale_about(pivot: Point, bounds: Rect, origin: Point, end: Point, uniform: bool) -> Affine {
    let before = origin - pivot;
    let after = end - pivot;
    let safe = |a: f64, b: f64, extent: f64| {
        // Dragging a handle that is *on* the pivot's own row or column has no
        // ratio to take; fall back on the selection's size so the drag still
        // does something predictable rather than nothing.
        if b.abs() > 1e-9 {
            a / b
        } else if extent.abs() > 1e-9 {
            1.0 + a / extent
        } else {
            1.0
        }
    };
    let mut sx = safe(after.x, before.x, bounds.width());
    let mut sy = safe(after.y, before.y, bounds.height());
    if uniform {
        let s = (sx.abs() + sy.abs()) / 2.0;
        sx = s * sx.signum();
        sy = s * sy.signum();
    }
    const MIN: f64 = 1e-4;
    if sx.abs() < MIN {
        sx = MIN * if sx < 0.0 { -1.0 } else { 1.0 };
    }
    if sy.abs() < MIN {
        sy = MIN * if sy < 0.0 { -1.0 } else { 1.0 };
    }
    Affine::translate(pivot.to_vec2())
        * Affine::scale_non_uniform(sx, sy)
        * Affine::translate(-pivot.to_vec2())
}

/// **Squeeze or stretch in one axis**, by dragging the handle at the middle of
/// an edge, held at the opposite edge.
///
/// # Why this is not a skew
///
/// Every edge of the gizmo used to skew and nothing else, so the top handle
/// sheared in x and a drag straight *down* it — press this flat — moved
/// nothing at all. The pointer said as much: it turned into the horizontal
/// resize arrow over the top edge, because horizontal was the only thing on
/// offer there. Squashing and stretching one dimension is the most ordinary
/// thing an animator asks of a selection, and it had no gesture.
///
/// So the **handle** scales and the **line either side of it** still skews.
/// Both are reachable, both are drawn, and neither had to be given up: see
/// [`TransformZone::Side`] for the order they are tested in.
///
/// `horizontal` is true for the handle on a horizontal edge — the top or the
/// bottom — which is the one that scales in **y**.
///
/// Shift keeps the proportions, taking the other axis along with the dragged
/// one; Alt holds the transformation point instead of the opposite edge, which
/// is what Alt does at a corner as well.
fn scale_about_side(
    pivot: Point,
    bounds: Rect,
    origin: Point,
    end: Point,
    horizontal: bool,
    mods: Mods,
) -> Affine {
    // What is held still while the grabbed edge moves. The opposite edge, so
    // pressing the top down leaves the bottom on the ground rather than
    // shrinking the artwork towards its middle — which is what "squash it"
    // means and what a corner drag already does.
    //
    // The anchor's *other* coordinate is the pivot's, so the axis that is not
    // being scaled is untouched by where the anchor sits.
    let anchor = if mods.alt {
        pivot
    } else if horizontal {
        let far = if (origin.y - bounds.y0).abs() < (origin.y - bounds.y1).abs() {
            bounds.y1
        } else {
            bounds.y0
        };
        Point::new(pivot.x, far)
    } else {
        let far = if (origin.x - bounds.x0).abs() < (origin.x - bounds.x1).abs() {
            bounds.x1
        } else {
            bounds.x0
        };
        Point::new(far, pivot.y)
    };

    let (before, after, extent) = if horizontal {
        (origin.y - anchor.y, end.y - anchor.y, bounds.height())
    } else {
        (origin.x - anchor.x, end.x - anchor.x, bounds.width())
    };
    // Dragging a handle that is *on* the anchor's own row has no ratio to
    // take; the selection's own size stands in, so the drag still does
    // something predictable rather than nothing. Same fallback as
    // `scale_about`, and for the same reason.
    let s = if before.abs() > 1e-9 {
        after / before
    } else if extent.abs() > 1e-9 {
        1.0 + after / extent
    } else {
        1.0
    };

    let (sx, sy) = if mods.shift {
        (s, s)
    } else if horizontal {
        (1.0, s)
    } else {
        (s, 1.0)
    };

    // A zero scale is a singular matrix: the artwork collapses to a line and
    // no drag back can recover it, because there is nothing left to scale.
    const MIN: f64 = 1e-4;
    let floor = |v: f64| {
        if v.abs() < MIN {
            MIN * if v < 0.0 { -1.0 } else { 1.0 }
        } else {
            v
        }
    };

    Affine::translate(anchor.to_vec2())
        * Affine::scale_non_uniform(floor(sx), floor(sy))
        * Affine::translate(-anchor.to_vec2())
}

/// Skew about a point: dragging a horizontal edge shears in x, a vertical one
/// in y, in proportion to the distance from the transformation point.
fn skew_about(pivot: Point, bounds: Rect, origin: Point, end: Point, horizontal: bool) -> Affine {
    let extent = if horizontal {
        bounds.height()
    } else {
        bounds.width()
    };
    if extent.abs() < 1e-9 {
        return Affine::IDENTITY;
    }
    // The lever is how far the grabbed edge is from the pivot: an edge through
    // the transformation point cannot shear about it, which is the geometry
    // rather than a special case.
    let lever = if horizontal {
        origin.y - pivot.y
    } else {
        origin.x - pivot.x
    };
    if lever.abs() < 1e-9 {
        return Affine::IDENTITY;
    }
    let (shear_x, shear_y) = if horizontal {
        ((end.x - origin.x) / lever, 0.0)
    } else {
        (0.0, (end.y - origin.y) / lever)
    };

    const LIMIT: f64 = 20.0;
    let shear_x = shear_x.clamp(-LIMIT, LIMIT);
    let shear_y = shear_y.clamp(-LIMIT, LIMIT);

    Affine::translate(pivot.to_vec2())
        * Affine::new([1.0, shear_y, shear_x, 1.0, 0.0, 0.0])
        * Affine::translate(-pivot.to_vec2())
}

fn scale_about_corner(bounds: Rect, origin: Point, end: Point, uniform: bool) -> Affine {
    // Whichever corner the drag started nearest stays put... its opposite does.
    let anchor = Point::new(
        if (origin.x - bounds.x0).abs() < (origin.x - bounds.x1).abs() {
            bounds.x1
        } else {
            bounds.x0
        },
        if (origin.y - bounds.y0).abs() < (origin.y - bounds.y1).abs() {
            bounds.y1
        } else {
            bounds.y0
        },
    );

    let before = origin - anchor;
    let after = end - anchor;

    let safe = |a: f64, b: f64| {
        if b.abs() < 1e-9 { 1.0 } else { a / b }
    };
    let mut sx = safe(after.x, before.x);
    let mut sy = safe(after.y, before.y);

    if uniform {
        let s = (sx.abs() + sy.abs()) / 2.0;
        sx = s * sx.signum();
        sy = s * sy.signum();
    }

    // Refuse to collapse geometry to nothing, which would be unrecoverable.
    const MIN: f64 = 1e-4;
    if sx.abs() < MIN {
        sx = MIN * if sx < 0.0 { -1.0 } else { 1.0 };
    }
    if sy.abs() < MIN {
        sy = MIN * if sy < 0.0 { -1.0 } else { 1.0 };
    }

    Affine::translate(anchor.to_vec2())
        * Affine::scale_non_uniform(sx, sy)
        * Affine::translate(-anchor.to_vec2())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(style: &DrawStyle) -> ToolContext<'_> {
        ToolContext {
            style,
            zoom: 1.0,
            selection_bounds: None,
            selection_box: None,
            anchors: &[],
            selected_anchors: &[],
            handles: &[],
            pivot: None,
            gradient: None,
        }
    }

    fn drag(
        machine: &mut ToolMachine,
        from: Point,
        to: Point,
        ctx: &ToolContext<'_>,
    ) -> ToolAction {
        machine.pointer_down(from, from, Mods::default(), ctx);
        machine.pointer_move(to, to, Mods::default());
        machine.pointer_up(to, to, ctx)
    }

    // -- the Free Transform gizmo ------------------------------------------

    fn box_10() -> Rect {
        Rect::new(0.0, 0.0, 100.0, 100.0)
    }

    /// **Rotate Mode turns every grip into a rotation** — corners, side
    /// handles, edges and the inside of the box — but keeps the
    /// transformation point draggable and empty stage a marquee.
    #[test]
    fn rotate_mode_folds_every_grip_into_rotation() {
        let frame = TransformBox::axis_aligned(box_10());
        let pivot = Point::new(50.0, 50.0);
        let zone = |x: f64, y: f64| effective_zone(true, frame, pivot, Point::new(x, y), 8.0);
        assert_eq!(zone(50.0, 50.0), TransformZone::Pivot, "the point");
        for (x, y, what) in [
            (0.0, 0.0, "a corner"),
            (50.0, 0.0, "a side handle"),
            (75.0, 0.0, "an edge"),
            (-15.0, -15.0, "the ring"),
            (30.0, 30.0, "inside"),
        ] {
            assert_eq!(zone(x, y), TransformZone::Rotate, "{what}");
        }
        assert_eq!(zone(300.0, 300.0), TransformZone::Inside, "empty stage");
        // Off, it is exactly the plain zone.
        assert_eq!(
            effective_zone(false, frame, pivot, Point::new(0.0, 0.0), 8.0),
            TransformZone::Corner
        );
    }

    /// Which part of the gizmo a drag lands on. Getting this wrong means a
    /// rotation where the user asked for a scale, which is the sort of thing
    /// that loses work.
    #[test]
    fn the_gizmo_reads_the_zone_a_drag_starts_in() {
        let bounds = box_10();
        let pivot = Point::new(50.0, 50.0);
        let grab = 8.0;
        let zone = |x: f64, y: f64| {
            transform_zone(
                TransformBox::axis_aligned(bounds),
                pivot,
                Point::new(x, y),
                grab,
            )
        };

        assert_eq!(zone(50.0, 50.0), TransformZone::Pivot, "on the circle");
        assert_eq!(zone(0.0, 0.0), TransformZone::Corner, "on a corner");
        assert_eq!(
            zone(-12.0, -12.0),
            TransformZone::Rotate,
            "just outside a corner"
        );
        assert_eq!(
            zone(50.0, 0.0),
            TransformZone::Side(true),
            "the handle on the top edge"
        );
        assert_eq!(
            zone(0.0, 50.0),
            TransformZone::Side(false),
            "the handle on the left edge"
        );
        // The line either side of a handle still skews, which is what keeps
        // both gestures reachable on one edge.
        assert_eq!(zone(75.0, 0.0), TransformZone::Edge(true), "a top edge");
        assert_eq!(zone(0.0, 75.0), TransformZone::Edge(false), "a left edge");
        assert_eq!(zone(30.0, 30.0), TransformZone::Inside, "the middle");
    }

    /// **A small selection can still be resized from its corners.** On a small
    /// box the centre sits within a handle's reach of every corner, and a
    /// transformation point that always won its radius left the corners dead —
    /// the pointer showed the resize arrow and the drag moved the artwork
    /// instead. A corner press now scales; the centre is still the point.
    #[test]
    fn a_small_selection_still_scales_from_its_corners() {
        // A 12-unit box: half its diagonal (~8.5) is inside the pivot's 12-unit
        // reach, so the old rule swallowed the corners.
        let bounds = Rect::new(0.0, 0.0, 12.0, 12.0);
        let pivot = bounds.center();
        let grab = 8.0;
        assert_eq!(
            transform_zone(
                TransformBox::axis_aligned(bounds),
                pivot,
                Point::new(0.0, 0.0),
                grab
            ),
            TransformZone::Corner,
            "the corner of a small box must scale, not be swallowed by the point"
        );
        assert_eq!(
            transform_zone(TransformBox::axis_aligned(bounds), pivot, pivot, grab),
            TransformZone::Pivot,
            "the centre is still the transformation point"
        );
    }

    /// Was `selection_corner_scales_when_the_pivot_has_not_been_stored_yet`,
    /// which asserted it of the Selection tool. The corner handles are Free
    /// Transform's alone now (E1); the Selection tool's side of it is
    /// `the_selection_tool_has_no_handles_and_moves_from_anywhere_in_the_box`.
    #[test]
    fn free_transform_corner_scales_when_the_pivot_has_not_been_stored_yet() {
        let style = DrawStyle::default();
        let context = ToolContext {
            style: &style,
            zoom: 1.0,
            selection_bounds: Some(box_10()),
            selection_box: Some(TransformBox::axis_aligned(box_10())),
            anchors: &[],
            selected_anchors: &[],
            handles: &[],
            pivot: None,
            gradient: None,
        };
        let mut machine = ToolMachine::new(ToolId::FreeTransform);
        machine.pointer_down(
            Point::new(0.0, 0.0),
            Point::new(0.0, 0.0),
            Mods::default(),
            &context,
        );
        let action = machine.pointer_move(
            Point::new(20.0, 20.0),
            Point::new(20.0, 20.0),
            Mods::default(),
        );
        assert!(
            matches!(action, ToolAction::TransformSelection { .. }),
            "a fresh selection must resize from its visible corner: {action:?}"
        );
        assert!(matches!(
            machine.pointer_up(Point::new(20.0, 20.0), Point::new(20.0, 20.0), &context),
            ToolAction::None
        ));
    }

    // -- E1: the Selection tool is Animate's arrow ---------------------------

    /// **No handle, no ring, no skew edge, no transformation point.** Every
    /// part of the box that Free Transform reads as a gizmo is, for the
    /// Selection tool, either part of the selection (a press moves it) or off
    /// it (a drag is a marquee) — and nothing is ever transformed.
    #[test]
    fn the_selection_tool_has_no_handles_and_moves_from_anywhere_in_the_box() {
        let style = DrawStyle::default();
        let bounds = box_10();
        let context = ToolContext {
            style: &style,
            zoom: 1.0,
            selection_bounds: Some(bounds),
            selection_box: Some(TransformBox::axis_aligned(bounds)),
            anchors: &[],
            selected_anchors: &[],
            handles: &[],
            pivot: Some(bounds.center()),
            gradient: None,
        };
        let step = Vec2::new(30.0, 20.0);

        // Corners, mid-edge handles, the skew edges and the transformation
        // point are all just *inside* the box to this tool: a drag moves.
        for (what, at) in [
            ("a corner", Point::new(0.0, 0.0)),
            ("the other corner", Point::new(100.0, 100.0)),
            ("a side handle", Point::new(50.0, 0.0)),
            ("a skew edge", Point::new(75.0, 0.0)),
            ("the transformation point", bounds.center()),
        ] {
            let mut m = ToolMachine::new(ToolId::Selection);
            m.pointer_down(at, at, Mods::default(), &context);
            let moved = m.pointer_move(at + step, at + step, Mods::default());
            assert!(
                matches!(moved, ToolAction::MoveSelection { delta } if delta == step),
                "{what}: the Selection tool must move, not transform or grab the point: {moved:?}"
            );
            assert_eq!(
                m.pointer_up(at + step, at + step, &context),
                ToolAction::None,
                "{what}: the release has nothing left to commit"
            );
        }

        // The ring outside a corner is empty stage: a marquee, not a rotation.
        let ring = Point::new(-12.0, -12.0);
        let mut m = ToolMachine::new(ToolId::Selection);
        m.pointer_down(ring, ring, Mods::default(), &context);
        assert_eq!(
            m.pointer_move(ring + step, ring + step, Mods::default()),
            ToolAction::None,
            "nothing turns under the pointer"
        );
        assert!(
            matches!(m.preview(&context), Preview::Marquee(_)),
            "the drag previews a rubber band, not a rotation"
        );
        assert!(
            matches!(
                m.pointer_up(ring + step, ring + step, &context),
                ToolAction::PickInRect { .. }
            ),
            "and the release is a marquee"
        );
    }

    /// **Animate's Subselection tool has no transformation point and no
    /// rotation either.** It used to keep both, hidden: a drag from the
    /// centre moved an invisible point, and a drag outside a corner turned
    /// the artwork.
    #[test]
    fn the_subselection_tool_has_no_point_and_no_rotation() {
        let style = DrawStyle::default();
        let bounds = box_10();
        let context = ToolContext {
            style: &style,
            zoom: 1.0,
            selection_bounds: Some(bounds),
            selection_box: Some(TransformBox::axis_aligned(bounds)),
            anchors: &[],
            selected_anchors: &[],
            handles: &[],
            pivot: Some(bounds.center()),
            gradient: None,
        };
        let step = Vec2::new(30.0, 20.0);

        let centre = bounds.center();
        let mut m = ToolMachine::new(ToolId::Subselection);
        m.pointer_down(centre, centre, Mods::default(), &context);
        assert!(
            matches!(m.pointer_move(centre + step, centre + step, Mods::default()),
                ToolAction::MoveSelection { delta } if delta == step),
            "a drag from the centre moves the selection"
        );
        assert!(
            !matches!(m.pointer_up(centre + step, centre + step, &context), ToolAction::SetTransformPoint { .. }),
            "and never moves a transformation point"
        );

        let ring = Point::new(-12.0, -12.0);
        let mut m = ToolMachine::new(ToolId::Subselection);
        m.pointer_down(ring, ring, Mods::default(), &context);
        m.pointer_move(ring + step, ring + step, Mods::default());
        assert!(
            matches!(m.preview(&context), Preview::Marquee(_)),
            "outside a corner is a rubber band, not a rotation"
        );
        assert!(
            matches!(m.pointer_up(ring + step, ring + step, &context), ToolAction::PickInRect { .. }),
            "and the release is a marquee, not a turn"
        );
    }

    #[test]
    fn subselection_keeps_anchor_dragging_instead_of_grabbing_an_invisible_box() {
        let style = DrawStyle::default();
        let context = ToolContext {
            style: &style,
            zoom: 1.0,
            selection_bounds: Some(box_10()),
            selection_box: Some(TransformBox::axis_aligned(box_10())),
            anchors: &[],
            selected_anchors: &[],
            handles: &[],
            pivot: None,
            gradient: None,
        };
        let mut machine = ToolMachine::new(ToolId::Subselection);
        machine.pointer_down(
            Point::new(0.0, 0.0),
            Point::new(0.0, 0.0),
            Mods::default(),
            &context,
        );
        assert!(matches!(
            machine.pointer_move(
                Point::new(20.0, 20.0),
                Point::new(20.0, 20.0),
                Mods::default()
            ),
            ToolAction::MoveSelection { .. }
        ));
    }

    /// **Pressing the top handle down squashes the box and holds the bottom.**
    ///
    /// The gesture the gizmo had no answer for: every edge sheared, so a drag
    /// straight down a horizontal edge — which shears in x — moved nothing.
    #[test]
    fn the_side_handle_squeezes_one_axis_and_holds_the_far_edge() {
        let bounds = box_10();
        let pivot = bounds.center();
        let squashed = scale_about_side(
            pivot,
            bounds,
            Point::new(50.0, 0.0),
            Point::new(50.0, 50.0),
            true,
            Mods::default(),
        );

        // Half as tall...
        let top = squashed * Point::new(50.0, 0.0);
        assert!(
            (top - Point::new(50.0, 50.0)).hypot() < 1e-9,
            "the grabbed edge follows the pointer, got {top:?}"
        );
        // ...held at the bottom...
        let bottom = squashed * Point::new(50.0, 100.0);
        assert!(
            (bottom - Point::new(50.0, 100.0)).hypot() < 1e-9,
            "the far edge is the anchor, got {bottom:?}"
        );
        // ...and no narrower.
        let side = squashed * Point::new(0.0, 100.0);
        assert!(
            (side.x - 0.0).abs() < 1e-9,
            "one axis only: x moved to {}",
            side.x
        );

        // A vertical edge is the other way about.
        let pinched = scale_about_side(
            pivot,
            bounds,
            Point::new(0.0, 50.0),
            Point::new(50.0, 50.0),
            false,
            Mods::default(),
        );
        let left = pinched * Point::new(0.0, 50.0);
        assert!((left.x - 50.0).abs() < 1e-9, "got {left:?}");
        assert!((left.y - 50.0).abs() < 1e-9, "y is untouched, got {left:?}");
    }

    /// Alt holds the transformation point instead of the far edge — the same
    /// thing Alt does at a corner, so one modifier means one thing.
    #[test]
    fn alt_squeezes_about_the_transformation_point() {
        let bounds = box_10();
        let pivot = bounds.center();
        let mods = Mods {
            alt: true,
            ..Mods::default()
        };
        let squashed = scale_about_side(
            pivot,
            bounds,
            Point::new(50.0, 0.0),
            Point::new(50.0, 25.0),
            true,
            mods,
        );
        let top = squashed * Point::new(50.0, 0.0);
        let bottom = squashed * Point::new(50.0, 100.0);
        assert!((top.y - 25.0).abs() < 1e-9, "got {top:?}");
        assert!(
            (bottom.y - 75.0).abs() < 1e-9,
            "the far edge comes in by as much, got {bottom:?}"
        );
    }

    /// The circle wins over everything under it: a transformation point parked
    /// on a corner must still be draggable.
    #[test]
    fn the_transformation_point_wins_over_the_handle_it_sits_on() {
        let bounds = box_10();
        let corner = Point::new(0.0, 0.0);
        assert_eq!(
            transform_zone(TransformBox::axis_aligned(bounds), corner, corner, 8.0),
            TransformZone::Pivot
        );
    }

    // -- the oriented transform box ----------------------------------------

    /// A 100 x 50 box turned 30 degrees and put somewhere off the origin, so a
    /// test cannot pass by accident of being at (0, 0).
    fn turned_box() -> TransformBox {
        TransformBox {
            local: Rect::new(0.0, 0.0, 100.0, 50.0),
            to_doc: Affine::translate((200.0, 100.0)) * Affine::rotate(30.0_f64.to_radians()),
        }
    }

    /// The two columns of an affine's linear part — where its x and y axes go.
    fn axes_of(a: Affine) -> (Vec2, Vec2) {
        let c = a.as_coeffs();
        (Vec2::new(c[0], c[1]), Vec2::new(c[2], c[3]))
    }

    /// The zone test as it was written for a rectangle, kept here word for word
    /// so the oriented one can be held to it: with a box that is not turned the
    /// two must agree everywhere.
    fn zone_for_a_rectangle(bounds: Rect, pivot: Point, at: Point, grab: f64) -> TransformZone {
        let corners = [
            Point::new(bounds.x0, bounds.y0),
            Point::new(bounds.x1, bounds.y0),
            Point::new(bounds.x1, bounds.y1),
            Point::new(bounds.x0, bounds.y1),
        ];
        let nearest = corners
            .iter()
            .map(|c| (*c - at).hypot())
            .fold(f64::INFINITY, f64::min);
        let to_pivot = (at - pivot).hypot();
        if to_pivot <= grab * 1.5 && to_pivot <= nearest {
            return TransformZone::Pivot;
        }
        if nearest <= grab {
            return TransformZone::Corner;
        }
        let mid = bounds.center();
        for (p, horizontal) in [
            (Point::new(mid.x, bounds.y0), true),
            (Point::new(mid.x, bounds.y1), true),
            (Point::new(bounds.x0, mid.y), false),
            (Point::new(bounds.x1, mid.y), false),
        ] {
            if (p - at).hypot() <= grab {
                return TransformZone::Side(horizontal);
            }
        }
        let near_vertical_edge = ((at.x - bounds.x0).abs() <= grab
            || (at.x - bounds.x1).abs() <= grab)
            && at.y > bounds.y0 + grab
            && at.y < bounds.y1 - grab;
        let near_horizontal_edge = ((at.y - bounds.y0).abs() <= grab
            || (at.y - bounds.y1).abs() <= grab)
            && at.x > bounds.x0 + grab
            && at.x < bounds.x1 - grab;
        if near_horizontal_edge {
            return TransformZone::Edge(true);
        }
        if near_vertical_edge {
            return TransformZone::Edge(false);
        }
        if nearest <= grab * 3.0 && !contains(bounds, at) {
            return TransformZone::Rotate;
        }
        TransformZone::Inside
    }

    #[test]
    fn oriented_zone_matches_axis_aligned_when_unrotated() {
        let grab = 8.0;
        for bounds in [
            Rect::new(0.0, 0.0, 100.0, 100.0),
            Rect::new(10.0, -20.0, 190.0, 60.0),
            Rect::new(0.0, 0.0, 12.0, 12.0),
        ] {
            for pivot in [bounds.center(), Point::new(bounds.x0, bounds.y0)] {
                let frame = TransformBox::axis_aligned(bounds);
                for ix in -30..=30 {
                    for iy in -30..=30 {
                        let at = Point::new(
                            bounds.x0 + f64::from(ix) * (bounds.width() / 20.0),
                            bounds.y0 + f64::from(iy) * (bounds.height() / 20.0),
                        );
                        assert_eq!(
                            transform_zone(frame, pivot, at, grab),
                            zone_for_a_rectangle(bounds, pivot, at, grab),
                            "{bounds:?} pivot {pivot:?} at {at:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn rotated_box_corner_is_a_corner() {
        let frame = turned_box();
        let grab = 8.0;
        let pivot = frame.center();

        // A press on the turned top-right corner is a corner...
        let tr = frame.corners()[1];
        assert_eq!(transform_zone(frame, pivot, tr, grab), TransformZone::Corner);
        // ...and just outside it, the rotate ring.
        let out = tr + (tr - frame.center()).normalize() * (grab * 2.0);
        assert_eq!(transform_zone(frame, pivot, out, grab), TransformZone::Rotate);

        // The empty corner of the rectangle round the turned box is nowhere near
        // one of its corners: it can be the ring or the middle, never a corner.
        let aabb = frame.aabb();
        for empty in [
            Point::new(aabb.x0, aabb.y0),
            Point::new(aabb.x1, aabb.y0),
            Point::new(aabb.x1, aabb.y1),
            Point::new(aabb.x0, aabb.y1),
        ] {
            let zone = transform_zone(frame, pivot, empty, grab);
            assert!(
                matches!(zone, TransformZone::Rotate | TransformZone::Inside),
                "{empty:?} read as {zone:?}"
            );
            assert!(!frame.contains(empty), "{empty:?} is outside the box");
        }

        // The handles keep the box's own names: its local top edge is `true`.
        let [top, _, left, _] = frame.mid_edges();
        assert_eq!(transform_zone(frame, pivot, top, grab), TransformZone::Side(true));
        assert_eq!(transform_zone(frame, pivot, left, grab), TransformZone::Side(false));
        // An edge line between handles skews along that edge.
        let along_top = frame.corners()[0] + (frame.corners()[1] - frame.corners()[0]) * 0.8;
        assert_eq!(
            transform_zone(frame, pivot, along_top, grab),
            TransformZone::Edge(true)
        );
    }

    /// A press in the empty corner of the rectangle round a turned object does
    /// not move it; one on the object does.
    #[test]
    fn pressing_the_empty_corner_of_a_turned_boxs_aabb_does_not_move_it() {
        let style = DrawStyle::default();
        let frame = turned_box();
        let context = ToolContext {
            style: &style,
            zoom: 1.0,
            selection_bounds: Some(frame.aabb()),
            selection_box: Some(frame),
            anchors: &[],
            selected_anchors: &[],
            handles: &[],
            pivot: Some(frame.center()),
            gradient: None,
        };
        let pivot = frame.center();
        let empty = Point::new(frame.aabb().x0, frame.aabb().y0);
        let on_it = pivot + Vec2::new(25.0, 5.0);
        assert!(frame.contains(on_it) && !frame.contains(empty));

        let mut machine = ToolMachine::new(ToolId::Selection);
        machine.pointer_down(on_it, on_it, Mods::default(), &context);
        assert!(matches!(
            machine.pointer_move(on_it + Vec2::new(30.0, 0.0), on_it, Mods::default()),
            ToolAction::MoveSelection { .. }
        ));
        machine.pointer_up(on_it, on_it, &context);

        machine.pointer_down(empty, empty, Mods::default(), &context);
        assert_eq!(
            machine.pointer_move(empty + Vec2::new(30.0, 0.0), empty, Mods::default()),
            ToolAction::None,
            "the empty corner of the rectangle round it is a marquee, not a move"
        );
    }

    #[test]
    fn side_scale_on_rotated_box_stays_rectangular() {
        let frame = turned_box();
        let pivot = frame.center();
        let (x_before, y_before) = axes_of(frame.to_doc);

        // The right-hand side handle, pulled 50 outward along the box's own x.
        let handle = frame.mid_edges()[3];
        let out = handle + x_before * 50.0;
        let t = transform_in_frame(
            TransformZone::Side(false),
            pivot,
            frame,
            handle,
            out,
            Mods::default(),
        );
        let (x_after, y_after) = axes_of(t * frame.to_doc);

        assert!(
            x_after.dot(y_after).abs() < 1e-9,
            "the box must stay a rectangle, but its axes now lean by {}",
            x_after.dot(y_after)
        );
        // 100 wide with the left side held: dragging the right one 50 out is 1.5x.
        assert!(
            (x_after.hypot() / x_before.hypot() - 1.5).abs() < 1e-9,
            "width ratio {}",
            x_after.hypot() / x_before.hypot()
        );
        assert!(
            (y_after - y_before).hypot() < 1e-9,
            "the box's own y axis is untouched, got {y_after:?} for {y_before:?}"
        );
        // And the far side stayed where it was.
        let left = frame.mid_edges()[2];
        assert!((t * left - left).hypot() < 1e-9, "the held side moved");
    }

    #[test]
    fn corner_scale_on_rotated_box_holds_opposite_corner() {
        let frame = turned_box();
        let pivot = frame.center();
        let (x_axis, y_axis) = axes_of(frame.to_doc);

        let [tl, _, br, _] = frame.corners();
        let end = br + x_axis * 30.0 + y_axis * 10.0;
        let t = transform_in_frame(
            TransformZone::Corner,
            pivot,
            frame,
            br,
            end,
            Mods::default(),
        );
        assert!((t * tl - tl).hypot() < 1e-9, "the opposite corner is held");
        assert!(
            (t * br - end).hypot() < 1e-9,
            "the grabbed corner follows the pointer"
        );
        let (x_after, y_after) = axes_of(t * frame.to_doc);
        assert!(x_after.dot(y_after).abs() < 1e-9, "still a rectangle");
        assert!((x_after.hypot() - 1.3).abs() < 1e-9, "130 of 100 wide");
        assert!((y_after.hypot() - 1.2).abs() < 1e-9, "60 of 50 tall");

        // Shift keeps the proportions along the box's own axes.
        let shift = Mods {
            shift: true,
            ..Mods::default()
        };
        let t = transform_in_frame(TransformZone::Corner, pivot, frame, br, end, shift);
        assert!((t * tl - tl).hypot() < 1e-9, "still held with Shift");
        let (x_after, y_after) = axes_of(t * frame.to_doc);
        assert!(x_after.dot(y_after).abs() < 1e-9, "still a rectangle");
        assert!(
            (x_after.hypot() - y_after.hypot()).abs() < 1e-9,
            "Shift scales both of its own axes alike"
        );

        // Alt scales about the transformation point instead.
        let alt = Mods {
            alt: true,
            ..Mods::default()
        };
        let t = transform_in_frame(TransformZone::Corner, pivot, frame, br, end, alt);
        assert!((t * pivot - pivot).hypot() < 1e-9, "the point is held with Alt");
    }

    #[test]
    fn skew_on_rotated_box_shears_along_its_own_edge() {
        let frame = turned_box();
        // The pivot is at the centre of the box, 25 below the top edge.
        let pivot = frame.center();
        let (x_before, y_before) = axes_of(frame.to_doc);

        let [tl, tr, ..] = frame.corners();
        let grab_at = tl + (tr - tl) * 0.8;
        let end = grab_at + x_before * 20.0;
        let t = transform_in_frame(
            TransformZone::Edge(true),
            pivot,
            frame,
            grab_at,
            end,
            Mods::default(),
        );
        let (x_after, y_after) = axes_of(t * frame.to_doc);

        // The box's x axis is the line it slid along, so it does not move...
        assert!((x_after - x_before).hypot() < 1e-9, "x axis {x_after:?}");
        // ...its y axis leans over by the amount slid, and only along x.
        let lean = y_after - y_before;
        assert!(lean.cross(x_before).abs() < 1e-9, "lean {lean:?} is off the x axis");
        assert!(
            (lean.dot(x_before) + 20.0 / 25.0).abs() < 1e-9,
            "20 along an edge 25 from the point is a shear of 0.8, got {}",
            lean.dot(x_before)
        );
        // The grabbed point went where the pointer did; the point itself held.
        assert!((t * grab_at - end).hypot() < 1e-9);
        assert!((t * pivot - pivot).hypot() < 1e-9);
    }

    /// A box that is not turned must give exactly the answer the rectangle
    /// functions give on their own — no matrix round trip in between.
    #[test]
    fn an_unturned_box_is_scaled_exactly_as_before() {
        let bounds = box_10();
        let frame = TransformBox::axis_aligned(bounds);
        let pivot = bounds.center();
        let (from, to) = (Point::new(100.0, 100.0), Point::new(130.0, 120.0));
        assert_eq!(
            transform_in_frame(TransformZone::Corner, pivot, frame, from, to, Mods::default())
                .as_coeffs(),
            scale_about_corner(bounds, from, to, false).as_coeffs()
        );
        assert_eq!(
            transform_in_frame(
                TransformZone::Side(true),
                pivot,
                frame,
                Point::new(50.0, 100.0),
                Point::new(50.0, 140.0),
                Mods::default()
            )
            .as_coeffs(),
            scale_about_side(
                pivot,
                bounds,
                Point::new(50.0, 100.0),
                Point::new(50.0, 140.0),
                true,
                Mods::default()
            )
            .as_coeffs()
        );
    }

    // -- E5: Alt turns about the opposite corner ----------------------------

    /// `p` swung `degrees` about `about`.
    fn swung(about: Point, p: Point, degrees: f64) -> Point {
        Affine::translate(about.to_vec2())
            * Affine::rotate(degrees.to_radians())
            * Affine::translate(-about.to_vec2())
            * p
    }

    /// **Alt-rotate holds the corner opposite the one the drag began at.** On a
    /// box that is turned, "opposite" is the box's own: the test is made on
    /// every corner of a 30-degree box, and the transformation point is left
    /// wherever it is — which, with Alt up, is what the turn is about instead.
    #[test]
    fn alt_rotate_turns_about_the_opposite_corner() {
        let frame = turned_box();
        let pivot = frame.center();
        let corners = frame.corners();
        let alt = Mods {
            alt: true,
            ..Mods::default()
        };

        for (i, corner) in corners.iter().enumerate() {
            // Just outside the corner, on the way out of the box.
            let start = *corner + (*corner - pivot).normalize() * 20.0;
            // Swung 40 degrees about the corner opposite the grabbed one.
            let held = corners[(i + 2) % 4];
            let end = swung(held, start, 40.0);
            assert!(
                !frame.contains(start)
                    && transform_zone(frame, pivot, start, 8.0) == TransformZone::Rotate,
                "corner {i}: the press is in the rotate ring"
            );

            let t = transform_in_frame(TransformZone::Rotate, pivot, frame, start, end, alt);
            assert!(
                (t * held - held).hypot() < 1e-9,
                "corner {i}: the opposite corner stays put"
            );
            assert!(
                (t * pivot - pivot).hypot() > 1.0,
                "corner {i}: the transformation point is not what it turns about"
            );
            let (x, y) = axes_of(t);
            assert!(
                (x.y.atan2(x.x) - 40.0_f64.to_radians()).abs() < 1e-9 && x.dot(y).abs() < 1e-9,
                "corner {i}: a pure 40 degree turn, got {x:?}"
            );

            // Without Alt the very same drag turns about the point.
            let plain =
                transform_in_frame(TransformZone::Rotate, pivot, frame, start, end, Mods::default());
            assert!(
                (plain * pivot - pivot).hypot() < 1e-9,
                "corner {i}: the plain turn holds the transformation point"
            );
            assert!(
                (plain * held - held).hypot() > 1.0,
                "corner {i}: and does not hold the corner"
            );
        }

        // Shift still snaps the turn to 45 degrees.
        let start = corners[1] + (corners[1] - pivot).normalize() * 20.0;
        let held = corners[3];
        let end = swung(held, start, 40.0);
        let both = Mods {
            alt: true,
            shift: true,
            ..Mods::default()
        };
        let t = transform_in_frame(TransformZone::Rotate, pivot, frame, start, end, both);
        let c = t.as_coeffs();
        assert!(
            (c[1].atan2(c[0]) - std::f64::consts::FRAC_PI_4).abs() < 1e-9,
            "40 degrees snaps to 45, got {}",
            c[1].atan2(c[0]).to_degrees()
        );
        assert!((t * held - held).hypot() < 1e-9, "still about the corner");
    }

    /// The machine turns the live drag about the opposite corner with Alt held —
    /// the step it hands the editor is the one `transform_in_frame` makes, and
    /// letting go of Alt part-way goes back to the transformation point.
    #[test]
    fn a_live_alt_rotation_is_about_the_opposite_corner() {
        let style = DrawStyle::default();
        let frame = turned_box();
        let pivot = frame.center();
        let context = ToolContext {
            style: &style,
            zoom: 1.0,
            selection_bounds: Some(frame.aabb()),
            selection_box: Some(frame),
            anchors: &[],
            selected_anchors: &[],
            handles: &[],
            pivot: Some(pivot),
            gradient: None,
        };
        let alt = Mods {
            alt: true,
            ..Mods::default()
        };
        let [_, tr, _, bl] = frame.corners();
        let start = tr + (tr - pivot).normalize() * 20.0;
        let end = swung(bl, start, 25.0);

        let mut m = ToolMachine::new(ToolId::FreeTransform);
        m.pointer_down(start, start, alt, &context);
        let ToolAction::TransformSelection { transform } = m.pointer_move(end, end, alt) else {
            panic!("a drag on the ring should turn the selection");
        };
        assert!((transform * bl - bl).hypot() < 1e-9, "the far corner is held");

        // Back to the point with Alt up: the target is recomputed from the
        // press, so the step is the difference between the two turns.
        let plain = m.pointer_move(end, end, Mods::default());
        let ToolAction::TransformSelection { transform: step } = plain else {
            panic!("releasing Alt changes the turn: {plain:?}");
        };
        let total = step * transform;
        assert!(
            (total * pivot - pivot).hypot() < 1e-9,
            "without Alt the total turn is about the point"
        );
    }

    /// A quarter turn about a point, and Shift snapping to 45°.
    #[test]
    fn rotation_turns_about_the_transformation_point() {
        let pivot = Point::new(0.0, 0.0);
        let turned = rotate_about(pivot, Point::new(10.0, 0.0), Point::new(0.0, 10.0), false);
        let moved = turned * Point::new(10.0, 0.0);
        assert!(
            (moved - Point::new(0.0, 10.0)).hypot() < 1e-9,
            "expected a quarter turn, got {moved:?}"
        );

        // 30° asked for, 45° snapped to.
        let snapped = rotate_about(
            pivot,
            Point::new(10.0, 0.0),
            Point::new(10.0_f64.to_radians().cos() * 10.0, 5.0),
            true,
        );
        let angle = {
            let p = snapped * Point::new(1.0, 0.0);
            p.y.atan2(p.x)
        };
        assert!(
            (angle - std::f64::consts::FRAC_PI_4).abs() < 1e-9 || angle.abs() < 1e-9,
            "expected a multiple of 45°, got {}",
            angle.to_degrees()
        );
    }

    /// Rotating about a point leaves that point exactly where it was — the one
    /// property the whole feature rests on.
    #[test]
    fn rotation_leaves_the_transformation_point_alone() {
        let pivot = Point::new(37.0, -11.0);
        let turned = rotate_about(pivot, Point::new(50.0, 0.0), Point::new(0.0, 50.0), false);
        assert!((turned * pivot - pivot).hypot() < 1e-9);
    }

    /// Skew shears along the edge that was grabbed, in proportion to the
    /// distance from the transformation point.
    #[test]
    fn skew_shears_about_the_transformation_point() {
        let bounds = box_10();
        let pivot = Point::new(50.0, 100.0);
        // Grab the top edge and pull it 50 to the right: the top leans over,
        // the bottom — which is on the pivot's own line — does not move.
        let sheared = skew_about(
            pivot,
            bounds,
            Point::new(50.0, 0.0),
            Point::new(100.0, 0.0),
            true,
        );

        let top = sheared * Point::new(50.0, 0.0);
        let bottom = sheared * Point::new(50.0, 100.0);
        assert!((top.x - 100.0).abs() < 1e-9, "the top should lean: {top:?}");
        assert!(
            (bottom - Point::new(50.0, 100.0)).hypot() < 1e-9,
            "the pivot's own line should not move: {bottom:?}"
        );
    }

    /// Scaling about the transformation point keeps it fixed, which is what
    /// Alt-dragging a handle is for.
    #[test]
    fn alt_scaling_keeps_the_transformation_point_fixed() {
        let bounds = box_10();
        let pivot = Point::new(50.0, 50.0);
        let scaled = scale_about(
            pivot,
            bounds,
            Point::new(100.0, 100.0),
            Point::new(150.0, 150.0),
            false,
        );
        assert!((scaled * pivot - pivot).hypot() < 1e-9);
        let corner = scaled * Point::new(100.0, 100.0);
        assert!((corner - Point::new(150.0, 150.0)).hypot() < 1e-9);
    }

    #[test]
    fn dragging_the_rectangle_tool_creates_a_rectangle() {
        let style = DrawStyle::default();
        let mut m = ToolMachine::new(ToolId::Rectangle);
        let action = drag(
            &mut m,
            Point::new(10.0, 10.0),
            Point::new(60.0, 40.0),
            &ctx(&style),
        );

        match action {
            ToolAction::AddShape { shape, label } | ToolAction::PaintStroke { shape, label, .. } => {
                assert_eq!(label, "Draw Rectangle");
                let bb = shape.path.bounding_box();
                assert!((bb.width() - 50.0).abs() < 1e-6, "{bb:?}");
                assert!((bb.height() - 30.0).abs() < 1e-6);
                assert!(shape.fill.is_some() && shape.stroke.is_some());
            }
            other => panic!("expected a shape, got {other:?}"),
        }
    }

    #[test]
    fn shift_constrains_a_rectangle_to_a_square() {
        let path = build_shape_path(
            ToolId::Rectangle,
            Point::new(0.0, 0.0),
            Point::new(100.0, 30.0),
            Mods {
                shift: true,
                ..Default::default()
            },
            &DrawStyle::default(),
        )
        .unwrap();
        let bb = path.bounding_box();
        assert!(
            (bb.width() - bb.height()).abs() < 1e-6,
            "shift should give a square, got {bb:?}"
        );
    }

    #[test]
    fn shift_constrains_a_line_to_45_degree_steps() {
        let path = build_shape_path(
            ToolId::Line,
            Point::new(0.0, 0.0),
            // Nearly horizontal, so it should snap flat.
            Point::new(100.0, 12.0),
            Mods {
                shift: true,
                ..Default::default()
            },
            &DrawStyle::default(),
        )
        .unwrap();
        let bb = path.bounding_box();
        assert!(bb.height() < 1e-6, "expected a horizontal line, got {bb:?}");
    }

    #[test]
    fn a_line_has_a_stroke_but_no_fill() {
        let style = DrawStyle::default();
        let mut m = ToolMachine::new(ToolId::Line);
        match drag(
            &mut m,
            Point::new(0.0, 0.0),
            Point::new(50.0, 50.0),
            &ctx(&style),
        ) {
            ToolAction::AddShape { shape, .. } | ToolAction::PaintStroke { shape, .. } => {
                assert!(shape.stroke.is_some());
                assert!(shape.fill.is_none(), "a line must not be filled");
            }
            other => panic!("got {other:?}"),
        }
    }

    /// A click is not a drag; drawing tools must not leave zero-size shapes
    /// behind every time the user clicks the stage.
    #[test]
    fn a_click_does_not_create_a_shape() {
        let style = DrawStyle::default();
        let mut m = ToolMachine::new(ToolId::Rectangle);
        let p = Point::new(20.0, 20.0);
        assert_eq!(drag(&mut m, p, p, &ctx(&style)), ToolAction::None);
    }

    /// The click threshold is in screen pixels, so it must shrink as you zoom.
    #[test]
    fn the_click_threshold_scales_with_zoom() {
        let style = DrawStyle::default();
        let from = Point::new(0.0, 0.0);
        let to = Point::new(2.0, 0.0);

        // At 1x, 2 document units is under the 3 px slop: a click.
        let mut m = ToolMachine::new(ToolId::Rectangle);
        let zoomed_out = ToolContext {
            style: &style,
            zoom: 1.0,
            selection_bounds: None,
            selection_box: None,
            anchors: &[],
            selected_anchors: &[],
            handles: &[],
            pivot: None,
            gradient: None,
        };
        assert_eq!(drag(&mut m, from, to, &zoomed_out), ToolAction::None);

        // At 10x, the same 2 units is 20 px: a real drag.
        let mut m = ToolMachine::new(ToolId::Rectangle);
        let zoomed_in = ToolContext {
            style: &style,
            zoom: 10.0,
            selection_bounds: None,
            selection_box: None,
            anchors: &[],
            selected_anchors: &[],
            handles: &[],
            pivot: None,
            gradient: None,
        };
        assert!(matches!(
            drag(&mut m, from, to, &zoomed_in),
            ToolAction::AddShape { .. }
        ));
    }

    #[test]
    fn clicking_with_the_selection_tool_picks_what_is_under_the_cursor() {
        let style = DrawStyle::default();
        let mut m = ToolMachine::new(ToolId::Selection);
        let p = Point::new(30.0, 30.0);
        match drag(&mut m, p, p, &ctx(&style)) {
            ToolAction::PickAt { point, additive } => {
                assert_eq!(point, p);
                assert!(!additive);
            }
            other => panic!("got {other:?}"),
        }
    }

    #[test]
    fn shift_click_extends_the_selection() {
        let style = DrawStyle::default();
        let mut m = ToolMachine::new(ToolId::Selection);
        let p = Point::new(5.0, 5.0);
        let mods = Mods {
            shift: true,
            ..Default::default()
        };
        m.pointer_down(p, p, mods, &ctx(&style));
        match m.pointer_up(p, p, &ctx(&style)) {
            ToolAction::PickAt { additive, .. } => assert!(additive),
            other => panic!("got {other:?}"),
        }
    }

    #[test]
    fn dragging_empty_space_marquee_selects() {
        let style = DrawStyle::default();
        let mut m = ToolMachine::new(ToolId::Selection);
        match drag(
            &mut m,
            Point::new(0.0, 0.0),
            Point::new(100.0, 80.0),
            &ctx(&style),
        ) {
            ToolAction::PickInRect { rect, .. } => {
                assert!((rect.width() - 100.0).abs() < 1e-9);
            }
            other => panic!("got {other:?}"),
        }
    }

    /// Dragging from *inside* the selection moves it instead of starting a new
    /// marquee — the behaviour that makes the Selection tool feel right.
    ///
    /// The move arrives **while the pointer travels**, a step at a time, so the
    /// artwork is under the pointer the whole way rather than jumping to it on
    /// release. The release itself therefore has nothing left to commit.
    ///
    /// **Not from the box's exact centre.** With no pivot stored yet,
    /// `ctx.pivot` and `TRANSFORM_GRAB_PX` both default to `bounds.center()` —
    /// see `transform_zone`'s own
    /// `the_centre_is_still_the_transformation_point`-style assertion and
    /// `selection_corner_scales_when_the_pivot_has_not_been_stored_yet` — so a
    /// press exactly there is, by design, a pivot grab, not a move: that is
    /// what lets a fresh selection's corner handles and pivot dot work before
    /// the pivot has ever been dragged. `Editor::pivot()` never actually
    /// hands the tool machine a `None` pivot while something is selected, so
    /// this exact coincidence cannot happen live; picking a point merely
    /// *inside* the box, off both the pivot and the corners, is what "from
    /// inside the selection" means here.
    #[test]
    fn dragging_from_inside_the_selection_moves_it() {
        let style = DrawStyle::default();
        let c = ToolContext {
            style: &style,
            zoom: 1.0,
            selection_bounds: Some(Rect::new(0.0, 0.0, 100.0, 100.0)),
            selection_box: Some(TransformBox::axis_aligned(Rect::new(
                0.0, 0.0, 100.0, 100.0,
            ))),
            anchors: &[],
            selected_anchors: &[],
            handles: &[],
            pivot: None,
            gradient: None,
        };
        let mut m = ToolMachine::new(ToolId::Selection);
        m.pointer_down(
            Point::new(30.0, 30.0),
            Point::new(30.0, 30.0),
            Mods::default(),
            &c,
        );

        // Walked in two steps, so the deltas have to add up to the whole move
        // rather than each being measured from the origin.
        let mut total = buzz_geom::Vec2::new(0.0, 0.0);
        for at in [Point::new(40.0, 50.0), Point::new(60.0, 70.0)] {
            match m.pointer_move(at, at, Mods::default()) {
                ToolAction::MoveSelection { delta } => total += delta,
                other => panic!("mid-drag: got {other:?}"),
            }
        }
        assert!(
            (total.x - 30.0).abs() < 1e-9 && (total.y - 40.0).abs() < 1e-9,
            "the steps should sum to the drag, got {total:?}"
        );

        let end = Point::new(60.0, 70.0);
        assert!(
            matches!(m.pointer_up(end, end, &c), ToolAction::None),
            "the release must not move it a second time"
        );
    }

    #[test]
    fn freehand_tools_accumulate_a_path() {
        let style = DrawStyle::default();
        let mut m = ToolMachine::new(ToolId::Pencil);
        m.pointer_down(
            Point::new(0.0, 0.0),
            Point::ORIGIN,
            Mods::default(),
            &ctx(&style),
        );
        for i in 1..20 {
            let p = Point::new(i as f64, (i as f64).sin() * 5.0);
            m.pointer_move(p, p, Mods::default());
        }
        match m.pointer_up(Point::new(20.0, 0.0), Point::ORIGIN, &ctx(&style)) {
            ToolAction::AddShape { shape, label } | ToolAction::PaintStroke { shape, label, .. } => {
                assert_eq!(label, "Pencil");
                assert!(shape.path.elements().len() > 10);
                assert!(shape.stroke.is_some() && shape.fill.is_none());
            }
            other => panic!("got {other:?}"),
        }
    }

    /// The brush paints a filled outline, not a stroke — Animate's behaviour,
    /// and why it uses the fill colour.
    #[test]
    fn the_brush_produces_a_filled_outline() {
        let style = DrawStyle::default();
        let mut m = ToolMachine::new(ToolId::Brush);
        m.pointer_down(
            Point::new(0.0, 0.0),
            Point::ORIGIN,
            Mods::default(),
            &ctx(&style),
        );
        for i in 1..10 {
            let p = Point::new(i as f64 * 5.0, 0.0);
            m.pointer_move(p, p, Mods::default());
        }
        match m.pointer_up(Point::new(50.0, 0.0), Point::ORIGIN, &ctx(&style)) {
            ToolAction::AddShape { shape, label } | ToolAction::PaintStroke { shape, label, .. } => {
                assert_eq!(label, "Brush");
                assert!(shape.fill.is_some(), "the brush fills");
                assert!(shape.stroke.is_none(), "the brush does not stroke");
                assert!(
                    shape.path.area().abs() > 0.0,
                    "the outline should enclose area"
                );
            }
            other => panic!("got {other:?}"),
        }
    }

    /// Holding Control while brushing flips merge and build-up for that stroke,
    /// without changing the persistent toggle.
    #[test]
    fn holding_control_flips_build_up_for_one_stroke() {
        let style = DrawStyle::default();
        assert!(!style.brush.build_up, "the default is merge, not build-up");

        let blend_of = |mods: Mods| -> buzz_scene::PaintBlend {
            let mut m = ToolMachine::new(ToolId::Brush);
            m.pointer_down(Point::new(0.0, 0.0), Point::ORIGIN, mods, &ctx(&style));
            for i in 1..10 {
                let p = Point::new(i as f64 * 5.0, 0.0);
                m.pointer_move(p, p, mods);
            }
            match m.pointer_up(Point::new(50.0, 0.0), Point::ORIGIN, &ctx(&style)) {
                ToolAction::AddShape { shape, .. } | ToolAction::PaintStroke { shape, .. } => shape.blend,
                other => panic!("got {other:?}"),
            }
        };

        assert_eq!(
            blend_of(Mods::default()),
            buzz_scene::PaintBlend::Normal,
            "a plain stroke merges"
        );
        assert_eq!(
            blend_of(Mods {
                ctrl: true,
                ..Default::default()
            }),
            buzz_scene::PaintBlend::Additive,
            "Ctrl flips the merging default into build-up for the stroke"
        );
    }

    /// Drive a whole stroke through the machine, with controlled timing.
    ///
    /// `seconds` is how long the stroke takes, which is what a speed-driven
    /// brush answers to. Real wall time would make these tests depend on how
    /// busy the machine is.
    fn draw_stroke(
        machine: &mut ToolMachine,
        style: &DrawStyle,
        points: &[Point],
        seconds: f64,
    ) -> ToolAction {
        let last = points.len().saturating_sub(1).max(1) as f64;
        machine.set_time(0.0);
        machine.pointer_down(points[0], points[0], Mods::default(), &ctx(style));
        for (i, p) in points.iter().enumerate().skip(1) {
            machine.set_time(i as f64 / last * seconds);
            machine.pointer_move(*p, *p, Mods::default());
        }
        machine.set_time(seconds);
        let end = *points.last().expect("a stroke has points");
        machine.pointer_up(end, end, &ctx(style))
    }

    fn wavy(count: usize, length: f64) -> Vec<Point> {
        (0..count)
            .map(|i| {
                let t = i as f64 / (count - 1).max(1) as f64;
                Point::new(t * length, (t * 12.0).sin() * 40.0)
            })
            .collect()
    }

    /// The fluid brush's whole reason for existing: the same path drawn faster
    /// paints a thinner stroke.
    #[test]
    fn a_fast_brush_stroke_is_thinner_than_a_slow_one() {
        let style = DrawStyle::default();
        let points: Vec<Point> = (0..60).map(|i| Point::new(i as f64 * 10.0, 0.0)).collect();

        let area_for = |seconds: f64| -> f64 {
            let mut m = ToolMachine::new(ToolId::Brush);
            match draw_stroke(&mut m, &style, &points, seconds) {
                ToolAction::AddShape { shape, .. } | ToolAction::PaintStroke { shape, .. } => shape.path.area().abs(),
                other => panic!("got {other:?}"),
            }
        };

        let slow = area_for(6.0);
        let fast = area_for(0.3);
        assert!(
            fast < slow * 0.8,
            "a fast stroke should lay down less ink: fast {fast:.1} vs slow {slow:.1}"
        );
        assert!(fast > 0.0);
    }

    /// A pattern brush must produce many separate stamps, not one blob.
    #[test]
    fn the_pattern_brush_stamps_its_shape_along_the_stroke() {
        let mut style = DrawStyle::default();
        style.brush.kind = buzz_ui::BrushKind::Pattern;
        style.brush.pattern = buzz_ui::PatternShape::Star;
        style.brush.spacing = 20.0;
        style.brush.size = 14.0;

        let mut m = ToolMachine::new(ToolId::Brush);
        match draw_stroke(&mut m, &style, &wavy(60, 400.0), 1.0) {
            ToolAction::AddShape { shape, label } | ToolAction::PaintStroke { shape, label, .. } => {
                assert_eq!(label, "Brush");
                assert!(shape.fill.is_some(), "stamps are filled artwork");

                let stamps = shape
                    .path
                    .elements()
                    .iter()
                    .filter(|e| matches!(e, kurbo::PathEl::MoveTo(_)))
                    .count();
                assert!(
                    stamps > 10,
                    "a 400-unit stroke at 20 apart should stamp many times, got {stamps}"
                );
            }
            other => panic!("got {other:?}"),
        }
    }

    /// The art brush lays down exactly one stretched copy.
    #[test]
    fn the_art_brush_lays_down_a_single_stretched_shape() {
        let mut style = DrawStyle::default();
        style.brush.kind = buzz_ui::BrushKind::Art;
        style.brush.pattern = buzz_ui::PatternShape::Leaf;

        let mut m = ToolMachine::new(ToolId::Brush);
        match draw_stroke(&mut m, &style, &wavy(40, 300.0), 1.0) {
            ToolAction::AddShape { shape, .. } | ToolAction::PaintStroke { shape, .. } => {
                let stamps = shape
                    .path
                    .elements()
                    .iter()
                    .filter(|e| matches!(e, kurbo::PathEl::MoveTo(_)))
                    .count();
                assert_eq!(stamps, 1, "an art brush places one copy");
                assert!(
                    shape.path.bounding_box().width() > 250.0,
                    "stretched to fit"
                );
            }
            other => panic!("got {other:?}"),
        }
    }

    /// A pattern brush with no shape chosen must not paint an empty object
    /// into the document.
    #[test]
    fn a_pattern_brush_with_no_shape_yet_paints_nothing() {
        let mut style = DrawStyle::default();
        style.brush.kind = buzz_ui::BrushKind::Pattern;
        style.brush.pattern = buzz_ui::PatternShape::Custom; // never made

        let mut m = ToolMachine::new(ToolId::Brush);
        assert_eq!(
            draw_stroke(&mut m, &style, &wavy(20, 100.0), 1.0),
            ToolAction::None
        );
    }

    /// Tapping the brush leaves a dot, as Animate does. The other freehand
    /// tools still need a real drag.
    #[test]
    fn tapping_the_brush_paints_a_dot() {
        let style = DrawStyle::default();
        let p = Point::new(4.0, 4.0);

        let mut brush = ToolMachine::new(ToolId::Brush);
        brush.pointer_down(p, p, Mods::default(), &ctx(&style));
        match brush.pointer_up(p, p, &ctx(&style)) {
            ToolAction::AddShape { shape, .. } | ToolAction::PaintStroke { shape, .. } => {
                assert!(shape.path.area().abs() > 0.0, "a tap should leave a mark");
            }
            other => panic!("got {other:?}"),
        }
    }

    /// **What you watch being drawn is what you get.** The preview on the
    /// last pointer move and the shape the release commits are built by the
    /// same function under the same budget, so they must be identical — the
    /// stroke may not change, even slightly, when the pointer lifts. This is
    /// the regression test for the era when the preview ran under a cheaper
    /// budget and every stroke visibly re-smoothed itself on release.
    #[test]
    fn the_stroke_does_not_change_when_the_pointer_lifts() {
        for kind in [
            buzz_ui::BrushKind::Fluid,
            buzz_ui::BrushKind::Normal,
            buzz_ui::BrushKind::Pattern,
            buzz_ui::BrushKind::Art,
        ] {
            let mut style = DrawStyle::default();
            style.brush.kind = kind;
            style.brush.smoothing = 0.8;
            // Stabiliser off: a stabilised stroke catches up to the pointer
            // when it lifts — the one change a release is allowed to make,
            // and only to the tail (see `buzz_geom::Conditioning::finished`).
            style.brush.stabiliser = 0.0;

            let mut m = ToolMachine::new(ToolId::Brush);
            let points = wavy(300, 900.0);

            m.set_time(0.0);
            m.pointer_down(points[0], points[0], Mods::default(), &ctx(&style));
            for (i, p) in points.iter().enumerate().skip(1) {
                m.set_time(i as f64 * 0.004);
                m.pointer_move(*p, *p, Mods::default());
            }

            let previewed = match m.preview(&ctx(&style)) {
                Preview::Artwork(shapes) => shapes,
                other => panic!("{kind:?} previewed {other:?}"),
            };
            let last = *points.last().unwrap();
            let committed = match m.pointer_up(last, last, &ctx(&style)) {
                ToolAction::AddShape { shape, .. } | ToolAction::PaintStroke { shape, .. } => shape,
                other => panic!("{kind:?} committed {other:?}"),
            };

            assert_eq!(
                previewed.len(),
                1,
                "a vector brush previews exactly its one shape"
            );
            assert_eq!(
                previewed[0], committed,
                "{kind:?}: the committed stroke differs from the last preview"
            );
        }
    }

    /// The effect brush keeps the same promise: the pieces previewed on the
    /// last move are the pieces the release hands over.
    #[test]
    fn an_effect_stroke_commits_exactly_what_it_previewed() {
        let mut style = DrawStyle::default();
        style.brush.kind = buzz_ui::BrushKind::Effect;
        style.brush.effect = buzz_scene::EffectKind::Snow;

        let mut m = ToolMachine::new(ToolId::Brush);
        let points = wavy(120, 500.0);

        m.set_time(0.0);
        m.pointer_down(points[0], points[0], Mods::default(), &ctx(&style));
        for (i, p) in points.iter().enumerate().skip(1) {
            m.set_time(i as f64 * 0.004);
            m.pointer_move(*p, *p, Mods::default());
        }

        let previewed = match m.preview(&ctx(&style)) {
            Preview::Artwork(shapes) => shapes,
            other => panic!("previewed {other:?}"),
        };
        assert!(!previewed.is_empty(), "snow should preview its flakes");

        let last = *points.last().unwrap();
        let committed = match m.pointer_up(last, last, &ctx(&style)) {
            ToolAction::AddArtwork { pieces, label } => {
                assert_eq!(label, "Snow");
                pieces
            }
            other => panic!("committed {other:?}"),
        };
        assert_eq!(
            art_pieces_as_shapes(&committed),
            previewed,
            "the committed pieces differ from the last preview"
        );
    }

    /// A wave keeps the promise across an *animation*: the frame previewed on
    /// the last move is the **first frame** the release hands over. The rest of
    /// the cycle follows from it, so what was drawn is where the animation
    /// starts rather than something near it.
    #[test]
    fn a_wave_stroke_commits_a_cycle_that_starts_with_what_it_previewed() {
        let mut style = DrawStyle::default();
        style.brush.kind = buzz_ui::BrushKind::Wave;
        style.brush.set_wave(buzz_scene::WaveKind::Smoke);
        style.brush.wave_settings.frames = 10;

        let mut m = ToolMachine::new(ToolId::Brush);
        let points = wavy(120, 500.0);

        m.set_time(0.0);
        m.pointer_down(points[0], points[0], Mods::default(), &ctx(&style));
        for (i, p) in points.iter().enumerate().skip(1) {
            m.set_time(i as f64 * 0.004);
            m.pointer_move(*p, *p, Mods::default());
        }

        let previewed = match m.preview(&ctx(&style)) {
            Preview::Artwork(shapes) => shapes,
            other => panic!("previewed {other:?}"),
        };
        assert!(!previewed.is_empty(), "smoke should preview its plume");

        let last = *points.last().unwrap();
        let frames = match m.pointer_up(last, last, &ctx(&style)) {
            ToolAction::AddArtworkFrames { frames, label } => {
                assert_eq!(label, "Smoke");
                frames
            }
            other => panic!("committed {other:?}"),
        };
        assert_eq!(frames.len(), 10, "the whole cycle should be handed over");
        assert_eq!(
            art_pieces_as_shapes(&frames[0]),
            previewed,
            "the first committed frame differs from the last preview"
        );
        assert_ne!(
            art_pieces_as_shapes(&frames[5]),
            previewed,
            "the cycle should move rather than repeat one drawing"
        );
    }

    /// At one frame a wave is an ordinary still, and must go down the ordinary
    /// path — otherwise drawing a static ribbon would cost a keyframe.
    #[test]
    fn a_one_frame_wave_commits_as_a_plain_drawing() {
        let mut style = DrawStyle::default();
        style.brush.kind = buzz_ui::BrushKind::Wave;
        style.brush.set_wave(buzz_scene::WaveKind::Ribbon);
        style.brush.wave_settings.frames = 1;

        let mut m = ToolMachine::new(ToolId::Brush);
        let points = wavy(120, 500.0);

        m.set_time(0.0);
        m.pointer_down(points[0], points[0], Mods::default(), &ctx(&style));
        for (i, p) in points.iter().enumerate().skip(1) {
            m.set_time(i as f64 * 0.004);
            m.pointer_move(*p, *p, Mods::default());
        }

        let last = *points.last().unwrap();
        match m.pointer_up(last, last, &ctx(&style)) {
            ToolAction::AddArtwork { pieces, label } => {
                assert_eq!(label, "Ribbon");
                assert!(!pieces.is_empty());
            }
            other => panic!("a still wave committed {other:?}"),
        }
    }

    /// The live preview is what runs on every pointer move, so it is where a
    /// hang would actually show up. It must stay far inside a frame even when
    /// the stroke is already enormous and the spacing is absurd.
    #[test]
    fn the_live_preview_stays_within_a_frame_budget_on_a_huge_stroke() {
        let mut style = DrawStyle::default();
        style.brush.kind = buzz_ui::BrushKind::Pattern;
        style.brush.pattern = buzz_ui::PatternShape::Star;
        style.brush.spacing = 0.5; // asks for thousands of stamps

        let mut m = ToolMachine::new(ToolId::Brush);
        let points = wavy(6_000, 20_000.0);

        m.set_time(0.0);
        m.pointer_down(points[0], points[0], Mods::default(), &ctx(&style));
        for (i, p) in points.iter().enumerate().skip(1) {
            m.set_time(i as f64 * 0.001);
            m.pointer_move(*p, *p, Mods::default());
        }

        // The worst case: the preview for the longest the stroke ever gets.
        let started = std::time::Instant::now();
        let preview = m.preview(&ctx(&style));
        let elapsed = started.elapsed();

        assert!(matches!(preview, Preview::Artwork(_)), "got {preview:?}");
        let max_ms = if cfg!(debug_assertions) { 45 } else { 16 };
        assert!(
            elapsed.as_millis() < max_ms,
            "one preview frame of a 6000-sample pattern stroke took {elapsed:?}; \
             at 60 fps that is a stutter the user would feel"
        );
    }

    /// And the committed geometry, which runs once on release, must also stay
    /// well short of anything a user would call a freeze.
    #[test]
    fn committing_a_huge_pattern_stroke_does_not_hang() {
        let mut style = DrawStyle::default();
        style.brush.kind = buzz_ui::BrushKind::Pattern;
        style.brush.pattern = buzz_ui::PatternShape::Leaf;
        style.brush.spacing = 0.25;

        let mut m = ToolMachine::new(ToolId::Brush);
        let points = wavy(8_000, 40_000.0);

        let started = std::time::Instant::now();
        let action = draw_stroke(&mut m, &style, &points, 4.0);
        let elapsed = started.elapsed();

        match action {
            ToolAction::AddShape { shape, .. } | ToolAction::PaintStroke { shape, .. } => {
                assert!(!shape.path.elements().is_empty());
                // Bounded, so the document does not grow without limit either.
                assert!(
                    shape.path.elements().len() < 250_000,
                    "the committed path has {} elements",
                    shape.path.elements().len()
                );
            }
            other => panic!("got {other:?}"),
        }
        assert!(
            elapsed.as_millis() < 1_500,
            "committing a 40 000-unit pattern stroke took {elapsed:?}"
        );
    }

    /// Drawing a whole picture's worth of pattern strokes, one after another,
    /// with a preview on every move — the realistic worst case.
    #[test]
    fn drawing_many_pattern_strokes_in_a_row_stays_responsive() {
        let mut style = DrawStyle::default();
        style.brush.kind = buzz_ui::BrushKind::Pattern;
        style.brush.pattern = buzz_ui::PatternShape::Dot;
        style.brush.spacing = 6.0;

        let started = std::time::Instant::now();
        let mut painted = 0usize;

        for stroke in 0..120 {
            let mut m = ToolMachine::new(ToolId::Brush);
            let points: Vec<Point> = (0..80)
                .map(|i| {
                    let t = i as f64;
                    Point::new(t * 6.0, stroke as f64 * 4.0 + (t * 0.3).sin() * 25.0)
                })
                .collect();

            m.set_time(0.0);
            m.pointer_down(points[0], points[0], Mods::default(), &ctx(&style));
            for (i, p) in points.iter().enumerate().skip(1) {
                m.set_time(i as f64 * 0.01);
                m.pointer_move(*p, *p, Mods::default());
                // A preview every move, exactly as the window does.
                let _ = m.preview(&ctx(&style));
            }
            let end = *points.last().unwrap();
            m.set_time(1.0);
            if let ToolAction::AddShape { .. } | ToolAction::PaintStroke { .. } = m.pointer_up(end, end, &ctx(&style)) {
                painted += 1;
            }
        }

        let elapsed = started.elapsed();
        assert_eq!(painted, 120, "every stroke should have painted something");
        assert!(
            elapsed.as_secs_f64() < 8.0,
            "120 pattern strokes with live previews took {elapsed:?}"
        );
    }

    #[test]
    fn a_single_point_freehand_gesture_produces_nothing() {
        let style = DrawStyle::default();
        let mut m = ToolMachine::new(ToolId::Pencil);
        let p = Point::new(1.0, 1.0);
        m.pointer_down(p, p, Mods::default(), &ctx(&style));
        assert_eq!(m.pointer_up(p, p, &ctx(&style)), ToolAction::None);
    }

    #[test]
    fn the_hand_tool_pans_while_dragging() {
        let mut m = ToolMachine::new(ToolId::Hand);
        m.pointer_down(
            Point::ORIGIN,
            Point::new(100.0, 100.0),
            Mods::default(),
            &ctx(&DrawStyle::default()),
        );
        match m.pointer_move(Point::ORIGIN, Point::new(120.0, 90.0), Mods::default()) {
            ToolAction::PanView { delta_screen } => {
                assert!((delta_screen.x - 20.0).abs() < 1e-9);
                assert!((delta_screen.y + 10.0).abs() < 1e-9);
            }
            other => panic!("got {other:?}"),
        }
    }

    #[test]
    fn the_zoom_tool_zooms_in_and_alt_zooms_out() {
        let style = DrawStyle::default();
        let p = Point::new(10.0, 10.0);

        let mut m = ToolMachine::new(ToolId::Zoom);
        m.pointer_down(p, p, Mods::default(), &ctx(&style));
        match m.pointer_up(p, p, &ctx(&style)) {
            ToolAction::ZoomView { factor, .. } => assert!(factor > 1.0),
            other => panic!("got {other:?}"),
        }

        let mut m = ToolMachine::new(ToolId::Zoom);
        let alt = Mods {
            alt: true,
            ..Default::default()
        };
        m.pointer_down(p, p, alt, &ctx(&style));
        match m.pointer_up(p, p, &ctx(&style)) {
            ToolAction::ZoomView { factor, .. } => assert!(factor < 1.0),
            other => panic!("got {other:?}"),
        }
    }

    #[test]
    fn previews_appear_while_dragging_and_vanish_after() {
        let style = DrawStyle::default();
        let c = ctx(&style);
        let mut m = ToolMachine::new(ToolId::Oval);
        assert_eq!(m.preview(&c), Preview::None);

        m.pointer_down(
            Point::new(0.0, 0.0),
            Point::ORIGIN,
            Mods::default(),
            &ctx(&style),
        );
        m.pointer_move(Point::new(40.0, 30.0), Point::ORIGIN, Mods::default());
        assert!(matches!(m.preview(&c), Preview::Artwork(_)));

        m.pointer_up(Point::new(40.0, 30.0), Point::ORIGIN, &c);
        assert_eq!(m.preview(&c), Preview::None);
    }

    /// The Eyedropper dragged copies the box as a texture, with a marquee
    /// while dragging; a click, or a drag under `COPY_TEXTURE_MIN_PX` a side
    /// (a slipped click), still samples a colour.
    #[test]
    fn an_eyedropper_drag_copies_a_texture_and_a_click_samples_a_colour() {
        let style = DrawStyle::default();
        let c = ctx(&style);
        let mut m = ToolMachine::new(ToolId::Eyedropper);
        m.pointer_down(Point::new(10.0, 20.0), Point::ORIGIN, Mods::default(), &c);
        m.pointer_move(Point::new(90.0, 70.0), Point::ORIGIN, Mods::default());
        assert_eq!(m.preview(&c), Preview::Marquee(Rect::new(10.0, 20.0, 90.0, 70.0)));
        match m.pointer_up(Point::new(90.0, 70.0), Point::ORIGIN, &c) {
            ToolAction::CopyTexture { area } => assert_eq!(area, Rect::new(10.0, 20.0, 90.0, 70.0)),
            other => panic!("{other:?}"),
        }
        for end in [Point::new(10.0, 20.0), Point::new(40.0, 25.0)] {
            let mut m = ToolMachine::new(ToolId::Eyedropper);
            m.pointer_down(Point::new(10.0, 20.0), Point::ORIGIN, Mods::default(), &c);
            m.pointer_move(end, Point::ORIGIN, Mods::default());
            assert_eq!(m.preview(&c), Preview::None, "a thin box is no texture");
            assert!(matches!(m.pointer_up(end, Point::ORIGIN, &c), ToolAction::SampleColor { .. }), "{end:?}");
        }
    }

    /// A brush stroke with a copied texture chosen is painted with it, one
    /// tile the size the patch was copied at.
    #[test]
    fn the_brush_paints_with_a_copied_texture() {
        let mut style = DrawStyle::default();
        let asset = std::sync::Arc::new(buzz_scene::ImageAsset::from_pixels(buzz_scene::ImageId(7), "Copied texture", 30, 30, std::sync::Arc::new(vec![200; 30 * 30 * 4])));
        style.fill_kind = buzz_ui::FillKind::Texture;
        style.fill_texture_copy = Some(buzz_ui::CopiedTexture {
            pixels: std::sync::Arc::new(vec![200; 40 * 40 * 4]),
            width: 40,
            height: 40,
            size: buzz_geom::Size::new(80.0, 80.0),
            seamless: true,
            baked: Some(true),
            recipe_then: style.fill_texture,
        });
        style.fill_texture_asset = Some(asset);
        let c = ctx(&style);
        let mut m = ToolMachine::new(ToolId::Brush);
        m.pointer_down(Point::new(0.0, 0.0), Point::ORIGIN, Mods::default(), &c);
        for i in 1..=20 {
            m.pointer_move(Point::new(f64::from(i) * 5.0, f64::from(i)), Point::ORIGIN, Mods::default());
        }
        let ToolAction::PaintStroke { shape, .. } = m.pointer_up(Point::new(100.0, 20.0), Point::ORIGIN, &c) else {
            panic!("the brush painted no stroke");
        };
        let buzz_scene::Paint::Image(f) = &shape.fill.as_ref().expect("filled").paint else {
            panic!("not painted with the texture");
        };
        assert_eq!(f.asset.id, buzz_scene::ImageId(7));
        assert!(f.tile);
        assert!((f.cell() - 60.0).abs() < 1e-9, "30 of the patch's 40 pixels at 2 units each: {}", f.cell());
    }

    #[test]
    fn a_shape_previews_its_real_stroke_width_and_commits_it_unchanged() {
        let mut style = DrawStyle::default();
        style.stroke_enabled = true;
        style.stroke_width = 12.0;
        style.hairline = false;
        let c = ctx(&style);
        for tool in [ToolId::Rectangle, ToolId::Oval, ToolId::PolyStar, ToolId::Line] {
            let mut m = ToolMachine::new(tool);
            m.pointer_down(Point::new(0.0, 0.0), Point::ORIGIN, Mods::default(), &c);
            m.pointer_move(Point::new(80.0, 60.0), Point::ORIGIN, Mods::default());
            assert!(m.painting_preview(), "{tool:?}");
            let Preview::Artwork(previewed) = m.preview(&c) else {
                panic!("{tool:?} previewed only an outline");
            };
            assert_eq!(previewed[0].stroke.as_ref().map(|s| s.width), Some(12.0));
            match m.pointer_up(Point::new(80.0, 60.0), Point::ORIGIN, &c) {
                ToolAction::AddShape { shape, .. } => assert_eq!(shape, previewed[0], "{tool:?}"),
                other => panic!("{tool:?}: {other:?}"),
            }
        }
    }

    /// T7: a line drawn with `stroke_kind` Dashed previews *and* commits a
    /// stroke whose `dash` is `Dashed`, and the two are the same shape.
    #[test]
    fn a_dashed_line_previews_and_commits_the_same_dashed_stroke() {
        let mut style = DrawStyle::default();
        style.stroke_enabled = true;
        style.stroke_width = 4.0;
        style.hairline = false;
        style.stroke_kind = buzz_ui::StrokeKind::Dashed;
        let c = ctx(&style);
        let mut m = ToolMachine::new(ToolId::Line);
        m.pointer_down(Point::new(0.0, 0.0), Point::ORIGIN, Mods::default(), &c);
        m.pointer_move(Point::new(80.0, 0.0), Point::ORIGIN, Mods::default());
        let Preview::Artwork(previewed) = m.preview(&c) else {
            panic!("the Line tool previewed only an outline");
        };
        assert_eq!(
            previewed[0].stroke.as_ref().map(|s| s.dash),
            Some(buzz_scene::StrokeDash::Dashed)
        );
        match m.pointer_up(Point::new(80.0, 0.0), Point::ORIGIN, &c) {
            ToolAction::AddShape { shape, .. } => assert_eq!(shape, previewed[0]),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn escape_cancels_a_gesture_without_creating_anything() {
        let style = DrawStyle::default();
        let mut m = ToolMachine::new(ToolId::Rectangle);
        m.pointer_down(
            Point::new(0.0, 0.0),
            Point::ORIGIN,
            Mods::default(),
            &ctx(&style),
        );
        m.pointer_move(Point::new(50.0, 50.0), Point::ORIGIN, Mods::default());
        assert!(m.is_active());

        m.cancel();
        assert!(!m.is_active());
        let style = DrawStyle::default();
        assert_eq!(
            m.pointer_up(Point::new(50.0, 50.0), Point::ORIGIN, &ctx(&style)),
            ToolAction::None
        );
    }

    #[test]
    fn changing_tool_abandons_the_gesture() {
        let mut m = ToolMachine::new(ToolId::Rectangle);
        m.pointer_down(
            Point::ORIGIN,
            Point::ORIGIN,
            Mods::default(),
            &ctx(&DrawStyle::default()),
        );
        m.set_tool(ToolId::Oval);
        assert!(!m.is_active());
        assert_eq!(m.tool(), ToolId::Oval);
    }

    #[test]
    fn a_star_is_closed_and_has_the_right_number_of_points() {
        let star = polystar_path(Point::new(0.0, 0.0), 50.0, -std::f64::consts::FRAC_PI_2, &buzz_ui::PolyStarStyle::default());
        let lines = star
            .elements()
            .iter()
            .filter(|e| matches!(e, kurbo::PathEl::LineTo(_)))
            .count();
        assert_eq!(lines, 9, "five points means ten vertices");
        assert!(
            star.elements()
                .iter()
                .any(|e| matches!(e, kurbo::PathEl::ClosePath))
        );
        assert!(star.area().abs() > 0.0);
    }

    #[test]
    fn scaling_anchors_the_opposite_corner() {
        let bounds = Rect::new(0.0, 0.0, 100.0, 100.0);
        // Drag the bottom-right corner outwards; the top-left must stay put.
        let t = scale_about_corner(
            bounds,
            Point::new(100.0, 100.0),
            Point::new(200.0, 200.0),
            false,
        );

        let top_left = t * Point::new(0.0, 0.0);
        assert!(
            top_left.to_vec2().hypot() < 1e-9,
            "anchor moved to {top_left:?}"
        );

        let bottom_right = t * Point::new(100.0, 100.0);
        assert!(
            (bottom_right.x - 200.0).abs() < 1e-6,
            "got {bottom_right:?}"
        );
    }

    #[test]
    fn uniform_scaling_keeps_the_aspect_ratio() {
        let bounds = Rect::new(0.0, 0.0, 100.0, 50.0);
        let t = scale_about_corner(
            bounds,
            Point::new(100.0, 50.0),
            Point::new(300.0, 60.0),
            true,
        );
        let c = t.as_coeffs();
        assert!(
            (c[0] - c[3]).abs() < 1e-9,
            "uniform scaling should match both axes: {} vs {}",
            c[0],
            c[3]
        );
    }

    /// Collapsing a shape to zero size would be unrecoverable.
    #[test]
    fn scaling_refuses_to_collapse_geometry() {
        let bounds = Rect::new(0.0, 0.0, 100.0, 100.0);
        let t = scale_about_corner(
            bounds,
            Point::new(100.0, 100.0),
            Point::new(0.0, 0.0),
            false,
        );
        let c = t.as_coeffs();
        assert!(c[0].abs() > 0.0 && c[3].abs() > 0.0);
        assert!(c[0].is_finite() && c[3].is_finite());
    }

    /// Subselection grabs a nearby anchor rather than starting a marquee.
    #[test]
    fn subselection_grabs_an_anchor_within_reach() {
        let style = DrawStyle::default();
        let anchors = [
            buzz_geom::Anchor {
                element: 1,
                point: Point::new(100.0, 0.0),
            },
            buzz_geom::Anchor {
                element: 2,
                point: Point::new(50.0, 80.0),
            },
        ];
        let ctx = ToolContext {
            style: &style,
            zoom: 1.0,
            selection_bounds: Some(Rect::new(0.0, 0.0, 100.0, 80.0)),
            selection_box: Some(TransformBox::axis_aligned(Rect::new(
                0.0, 0.0, 100.0, 80.0,
            ))),
            anchors: &anchors,
            selected_anchors: &[],
            handles: &[],
            pivot: None,
            gradient: None,
        };

        let mut m = ToolMachine::new(ToolId::Subselection);
        let start = Point::new(102.0, 2.0);
        let end = Point::new(140.0, 20.0);
        // The press selects the anchor it grabbed.
        assert_eq!(
            m.pointer_down(start, start, Mods::default(), &ctx),
            ToolAction::SelectAnchors {
                elements: vec![1],
                mode: AnchorSelect::Replace
            }
        );

        // The path is reshaped as the pointer moves, so the move carries the
        // drag and the release has nothing left to commit.
        match m.pointer_move(end, end, Mods::default()) {
            ToolAction::MoveAnchors { elements, delta } => {
                assert_eq!(elements, vec![1], "should have grabbed the nearest anchor");
                assert!((delta.x - 38.0).abs() < 1e-9, "delta was {delta:?}");
            }
            other => panic!("expected an anchor drag, got {other:?}"),
        }
        assert_eq!(m.pointer_up(end, end, &ctx), ToolAction::None);
    }

    #[test]
    fn subselection_falls_back_to_selection_away_from_anchors() {
        let style = DrawStyle::default();
        let anchors = [buzz_geom::Anchor {
            element: 1,
            point: Point::new(100.0, 0.0),
        }];
        let ctx = ToolContext {
            style: &style,
            zoom: 1.0,
            selection_bounds: None,
            selection_box: None,
            anchors: &anchors,
            selected_anchors: &[],
            handles: &[],
            pivot: None,
            gradient: None,
        };

        let mut m = ToolMachine::new(ToolId::Subselection);
        let start = Point::new(300.0, 300.0);
        let end = Point::new(400.0, 400.0);
        m.pointer_down(start, start, Mods::default(), &ctx);
        m.pointer_move(end, end, Mods::default());

        assert!(
            matches!(m.pointer_up(end, end, &ctx), ToolAction::PickInRect { .. }),
            "far from any anchor it should marquee-select"
        );
    }

    /// The grab radius is in screen pixels, so it must tighten as you zoom in.
    #[test]
    fn the_anchor_grab_radius_scales_with_zoom() {
        let style = DrawStyle::default();
        let anchors = [buzz_geom::Anchor {
            element: 1,
            point: Point::new(100.0, 0.0),
        }];
        let start = Point::new(105.0, 0.0);
        let end = Point::new(120.0, 0.0);

        // At 1x, 5 document units is within the 7 px grab radius.
        let near = ToolContext {
            style: &style,
            zoom: 1.0,
            selection_bounds: None,
            selection_box: None,
            anchors: &anchors,
            selected_anchors: &[],
            handles: &[],
            pivot: None,
            gradient: None,
        };
        let mut m = ToolMachine::new(ToolId::Subselection);
        m.pointer_down(start, start, Mods::default(), &near);
        assert!(matches!(
            m.pointer_up(end, end, &near),
            ToolAction::MoveAnchors { .. }
        ));

        // At 10x it is 50 px away, far outside the radius.
        let far = ToolContext {
            style: &style,
            zoom: 10.0,
            selection_bounds: None,
            selection_box: None,
            anchors: &anchors,
            selected_anchors: &[],
            handles: &[],
            pivot: None,
            gradient: None,
        };
        let mut m = ToolMachine::new(ToolId::Subselection);
        m.pointer_down(start, start, Mods::default(), &far);
        assert!(!matches!(
            m.pointer_up(end, end, &far),
            ToolAction::MoveAnchors { .. }
        ));
    }

    // -- Subselection: selected anchors, handles ------------------------------

    fn anchor_at(element: usize, x: f64, y: f64) -> buzz_geom::Anchor {
        buzz_geom::Anchor {
            element,
            point: Point::new(x, y),
        }
    }

    /// Three anchors along a line, so presses can be aimed at each one.
    fn three_anchors() -> [buzz_geom::Anchor; 3] {
        [
            anchor_at(0, 0.0, 0.0),
            anchor_at(1, 100.0, 0.0),
            anchor_at(2, 200.0, 0.0),
        ]
    }

    fn sub_ctx<'a>(
        style: &'a DrawStyle,
        anchors: &'a [buzz_geom::Anchor],
        selected: &'a [usize],
        handles: &'a [buzz_geom::Handle],
    ) -> ToolContext<'a> {
        ToolContext {
            style,
            zoom: 1.0,
            selection_bounds: None,
            selection_box: None,
            anchors,
            selected_anchors: selected,
            handles,
            pivot: None,
            gradient: None,
        }
    }

    fn handle(element: usize, side: buzz_geom::HandleSide, at: Point, anchor: Point, smooth: bool) -> buzz_geom::Handle {
        buzz_geom::Handle {
            element,
            side,
            point: at,
            anchor,
            smooth,
        }
    }

    #[test]
    fn clicking_an_anchor_selects_only_it() {
        let style = DrawStyle::default();
        let anchors = three_anchors();
        let ctx = sub_ctx(&style, &anchors, &[], &[]);
        let mut m = ToolMachine::new(ToolId::Subselection);
        let at = Point::new(101.0, 0.0);
        assert_eq!(
            m.pointer_down(at, at, Mods::default(), &ctx),
            ToolAction::SelectAnchors {
                elements: vec![1],
                mode: AnchorSelect::Replace
            }
        );
        assert_eq!(m.pointer_up(at, at, &ctx), ToolAction::None);
    }

    #[test]
    fn shift_adds_an_unselected_anchor_and_a_shift_click_removes_a_selected_one() {
        let style = DrawStyle::default();
        let anchors = three_anchors();
        let shift = Mods {
            shift: true,
            ..Mods::default()
        };

        let ctx = sub_ctx(&style, &anchors, &[0], &[]);
        let mut m = ToolMachine::new(ToolId::Subselection);
        let at = Point::new(100.0, 0.0);
        assert_eq!(
            m.pointer_down(at, at, shift, &ctx),
            ToolAction::SelectAnchors {
                elements: vec![1],
                mode: AnchorSelect::Add
            }
        );
        // Dragging it carries both.
        let to = Point::new(100.0, 30.0);
        assert_eq!(
            m.pointer_move(to, to, shift),
            ToolAction::MoveAnchors {
                elements: vec![0, 1],
                delta: Vec2::new(0.0, 30.0)
            }
        );
        m.pointer_up(to, to, &ctx);

        // Shift-clicking one that is selected toggles it out — on release,
        // when it is known to have been a click.
        let ctx = sub_ctx(&style, &anchors, &[0, 1], &[]);
        assert_eq!(m.pointer_down(at, at, shift, &ctx), ToolAction::None);
        assert_eq!(
            m.pointer_up(at, at, &ctx),
            ToolAction::SelectAnchors {
                elements: vec![1],
                mode: AnchorSelect::Toggle
            }
        );
    }

    #[test]
    fn dragging_a_selected_anchor_moves_every_selected_one() {
        let style = DrawStyle::default();
        let anchors = three_anchors();
        let ctx = sub_ctx(&style, &anchors, &[0, 2], &[]);
        let mut m = ToolMachine::new(ToolId::Subselection);
        let start = Point::new(200.0, 0.0);
        // Already selected: pressing it changes nothing.
        assert_eq!(
            m.pointer_down(start, start, Mods::default(), &ctx),
            ToolAction::None
        );
        let end = Point::new(215.0, 10.0);
        assert_eq!(
            m.pointer_move(end, end, Mods::default()),
            ToolAction::MoveAnchors {
                elements: vec![0, 2],
                delta: Vec2::new(15.0, 10.0)
            }
        );
        // Further moves carry only the step since.
        let more = Point::new(220.0, 10.0);
        assert_eq!(
            m.pointer_move(more, more, Mods::default()),
            ToolAction::MoveAnchors {
                elements: vec![0, 2],
                delta: Vec2::new(5.0, 0.0)
            }
        );
        assert_eq!(m.pointer_up(more, more, &ctx), ToolAction::None);
    }

    #[test]
    fn clicking_one_of_several_selected_anchors_narrows_to_it() {
        let style = DrawStyle::default();
        let anchors = three_anchors();
        let ctx = sub_ctx(&style, &anchors, &[0, 1, 2], &[]);
        let mut m = ToolMachine::new(ToolId::Subselection);
        let at = Point::new(100.0, 0.0);
        m.pointer_down(at, at, Mods::default(), &ctx);
        assert_eq!(
            m.pointer_up(at, at, &ctx),
            ToolAction::SelectAnchors {
                elements: vec![1],
                mode: AnchorSelect::Replace
            }
        );
    }

    #[test]
    fn a_marquee_selects_the_anchors_inside_it() {
        let style = DrawStyle::default();
        let anchors = three_anchors();
        let ctx = sub_ctx(&style, &anchors, &[], &[]);

        let from = Point::new(-20.0, -20.0);
        let to = Point::new(120.0, 20.0);
        let mut m = ToolMachine::new(ToolId::Subselection);
        m.pointer_down(from, from, Mods::default(), &ctx);
        m.pointer_move(to, to, Mods::default());
        assert_eq!(
            m.pointer_up(to, to, &ctx),
            ToolAction::SelectAnchors {
                elements: vec![0, 1],
                mode: AnchorSelect::Replace
            }
        );

        // Shift adds to what is selected.
        let shift = Mods {
            shift: true,
            ..Mods::default()
        };
        m.pointer_down(from, from, shift, &ctx);
        m.pointer_move(to, to, shift);
        assert!(matches!(
            m.pointer_up(to, to, &ctx),
            ToolAction::SelectAnchors {
                mode: AnchorSelect::Add,
                ..
            }
        ));

        // A marquee that catches no anchor is still a marquee over objects.
        let (from, to) = (Point::new(300.0, 300.0), Point::new(400.0, 400.0));
        m.pointer_down(from, from, Mods::default(), &ctx);
        m.pointer_move(to, to, Mods::default());
        assert!(matches!(
            m.pointer_up(to, to, &ctx),
            ToolAction::PickInRect { .. }
        ));
    }

    #[test]
    fn a_selected_anchors_handle_is_grabbed_before_the_anchor() {
        let style = DrawStyle::default();
        let anchors = three_anchors();
        let anchor = Point::new(100.0, 0.0);
        // A handle pulled in so close that its grab radius covers the anchor.
        let handles = [handle(
            1,
            buzz_geom::HandleSide::Out,
            Point::new(103.0, 0.0),
            anchor,
            true,
        )];
        let ctx = sub_ctx(&style, &anchors, &[1], &handles);

        let mut m = ToolMachine::new(ToolId::Subselection);
        let start = Point::new(104.0, 0.0);
        assert_eq!(
            m.pointer_down(start, start, Mods::default(), &ctx),
            ToolAction::None
        );
        let end = Point::new(134.0, 40.0);
        // The handle is carried by how far the pointer went, not snapped to it.
        assert_eq!(
            m.pointer_move(end, end, Mods::default()),
            ToolAction::MoveHandle {
                element: 1,
                side: buzz_geom::HandleSide::Out,
                to: Point::new(133.0, 40.0),
                mirror: true,
            }
        );
    }

    #[test]
    fn handles_of_unselected_anchors_cannot_be_grabbed() {
        let style = DrawStyle::default();
        let anchors = three_anchors();
        let handles = [handle(
            1,
            buzz_geom::HandleSide::Out,
            Point::new(130.0, 0.0),
            Point::new(100.0, 0.0),
            true,
        )];
        let ctx = sub_ctx(&style, &anchors, &[0], &handles);
        let mut m = ToolMachine::new(ToolId::Subselection);
        let at = Point::new(130.0, 0.0);
        m.pointer_down(at, at, Mods::default(), &ctx);
        let end = Point::new(150.0, 0.0);
        assert!(
            !matches!(
                m.pointer_move(end, end, Mods::default()),
                ToolAction::MoveHandle { .. }
            ),
            "the handle is not drawn, so it is not there to grab"
        );
    }

    #[test]
    fn alt_breaks_a_smooth_point_and_a_corner_never_mirrors() {
        let style = DrawStyle::default();
        let anchors = three_anchors();
        let anchor = Point::new(100.0, 0.0);
        let at = Point::new(130.0, 0.0);
        let end = Point::new(130.0, 40.0);
        let alt = Mods {
            alt: true,
            ..Mods::default()
        };

        for (smooth, mods, expected) in [
            (true, Mods::default(), true),
            (true, alt, false),
            (false, Mods::default(), false),
        ] {
            let handles = [handle(1, buzz_geom::HandleSide::Out, at, anchor, smooth)];
            let ctx = sub_ctx(&style, &anchors, &[1], &handles);
            let mut m = ToolMachine::new(ToolId::Subselection);
            m.pointer_down(at, at, mods, &ctx);
            let ToolAction::MoveHandle { mirror, .. } = m.pointer_move(end, end, mods) else {
                panic!("expected a handle drag")
            };
            assert_eq!(mirror, expected, "smooth {smooth}, alt {}", mods.alt);
        }
    }

    /// The same point however many steps the drag took: handle moves are
    /// absolute, which is what keeps the preview equal to the commit.
    #[test]
    fn a_handle_drag_lands_on_the_same_point_in_one_step_or_many() {
        let style = DrawStyle::default();
        let anchors = three_anchors();
        let handles = [handle(
            1,
            buzz_geom::HandleSide::In,
            Point::new(70.0, 0.0),
            Point::new(100.0, 0.0),
            true,
        )];
        let ctx = sub_ctx(&style, &anchors, &[1], &handles);
        let last_target = |steps: &[Point]| {
            let mut m = ToolMachine::new(ToolId::Subselection);
            let start = Point::new(70.0, 0.0);
            m.pointer_down(start, start, Mods::default(), &ctx);
            let mut to = None;
            for p in steps {
                if let ToolAction::MoveHandle { to: t, .. } = m.pointer_move(*p, *p, Mods::default())
                {
                    to = Some(t);
                }
            }
            to
        };
        let one = last_target(&[Point::new(60.0, 50.0)]);
        let many = last_target(&[
            Point::new(65.0, 10.0),
            Point::new(62.0, 30.0),
            Point::new(60.0, 50.0),
        ]);
        assert_eq!(one, many);
        assert_eq!(one, Some(Point::new(60.0, 50.0)));
    }

    #[test]
    fn alt_drag_on_a_corner_pulls_handles_out_and_selects_it() {
        let style = DrawStyle::default();
        let anchors = three_anchors();
        let ctx = sub_ctx(&style, &anchors, &[], &[]);
        let alt = Mods {
            alt: true,
            ..Mods::default()
        };
        let mut m = ToolMachine::new(ToolId::Subselection);
        let start = Point::new(100.0, 0.0);
        assert_eq!(
            m.pointer_down(start, start, alt, &ctx),
            ToolAction::SelectAnchors {
                elements: vec![1],
                mode: AnchorSelect::Replace
            }
        );
        let end = Point::new(130.0, 25.0);
        assert_eq!(
            m.pointer_move(end, end, alt),
            ToolAction::PullHandles {
                element: 1,
                to: Point::new(130.0, 25.0)
            }
        );

        // An anchor that already has handles is not a corner: Alt-pressing it
        // is an ordinary drag.
        let handles = [handle(
            1,
            buzz_geom::HandleSide::Out,
            Point::new(130.0, 0.0),
            Point::new(100.0, 0.0),
            true,
        )];
        let ctx = sub_ctx(&style, &anchors, &[1], &handles);
        let mut m = ToolMachine::new(ToolId::Subselection);
        m.pointer_down(start, start, alt, &ctx);
        assert!(matches!(
            m.pointer_move(end, end, alt),
            ToolAction::MoveAnchors { .. }
        ));
    }

    #[test]
    fn unimplemented_tools_do_nothing_rather_than_misbehave() {
        let style = DrawStyle::default();
        // Text is no longer here — it places vector type now.
        for tool in [ToolId::Bone, ToolId::Camera] {
            let mut m = ToolMachine::new(tool);
            let action = drag(
                &mut m,
                Point::new(0.0, 0.0),
                Point::new(50.0, 50.0),
                &ctx(&style),
            );
            assert_eq!(action, ToolAction::None, "{tool:?} should be inert");
        }
    }

    /// With nothing gradient-filled selected, the Gradient Transform tool
    /// selects — so clicking the shape you meant to adjust does not need a trip
    /// back to the Selection tool and back again.
    #[test]
    fn gradient_transform_selects_when_there_is_no_gradient_to_grab() {
        let style = DrawStyle::default();
        let mut m = ToolMachine::new(ToolId::GradientTransform);
        let action = drag(
            &mut m,
            Point::new(0.0, 0.0),
            Point::new(50.0, 50.0),
            &ctx(&style),
        );
        assert_eq!(
            action,
            ToolAction::PickAt {
                point: Point::new(50.0, 50.0),
                additive: false,
            }
        );
    }

    fn handles(
        centre: Point,
        end: Point,
        width: Point,
        focus: Point,
    ) -> buzz_scene::GradientHandles {
        buzz_scene::GradientHandles {
            center: centre,
            end,
            width,
            focus,
        }
    }

    /// Each grip is grabbed by starting the drag on it, and the drag reports
    /// where it ended.
    #[test]
    fn each_gradient_grip_can_be_grabbed() {
        let style = DrawStyle::default();
        let h = handles(
            Point::new(100.0, 100.0),
            Point::new(200.0, 100.0),
            Point::new(100.0, 200.0),
            Point::new(150.0, 100.0),
        );

        for (start, expected) in [
            (Point::new(100.0, 100.0), GradientGrip::Center),
            (Point::new(200.0, 100.0), GradientGrip::End),
            (Point::new(100.0, 200.0), GradientGrip::Width),
            (Point::new(150.0, 100.0), GradientGrip::Focus),
        ] {
            let mut c = ctx(&style);
            c.gradient = Some((h, buzz_scene::GradientKind::Radial));
            let mut m = ToolMachine::new(ToolId::GradientTransform);
            let action = drag(&mut m, start, Point::new(400.0, 400.0), &c);
            assert_eq!(
                action,
                ToolAction::DragGradient {
                    grip: expected,
                    to: Point::new(400.0, 400.0),
                },
                "starting at {start:?} should grab {expected:?}"
            );
        }
    }

    /// **The focus wins where it coincides with the centre**, which is where it
    /// sits on every gradient nobody has adjusted — its default is zero. Test
    /// the centre first and the focus can never be grabbed at all.
    #[test]
    fn the_focus_is_reachable_when_it_sits_on_the_centre() {
        let style = DrawStyle::default();
        let centre = Point::new(100.0, 100.0);
        let h = handles(
            centre,
            Point::new(200.0, 100.0),
            Point::new(100.0, 200.0),
            centre,
        );

        let mut c = ctx(&style);
        c.gradient = Some((h, buzz_scene::GradientKind::Radial));
        let mut m = ToolMachine::new(ToolId::GradientTransform);
        assert_eq!(
            drag(&mut m, centre, Point::new(160.0, 100.0), &c),
            ToolAction::DragGradient {
                grip: GradientGrip::Focus,
                to: Point::new(160.0, 100.0),
            }
        );

        // A *linear* gradient has no focus, so the same press grabs the centre.
        let mut c = ctx(&style);
        c.gradient = Some((h, buzz_scene::GradientKind::Linear));
        let mut m = ToolMachine::new(ToolId::GradientTransform);
        assert_eq!(
            drag(&mut m, centre, Point::new(160.0, 100.0), &c),
            ToolAction::DragGradient {
                grip: GradientGrip::Center,
                to: Point::new(160.0, 100.0),
            }
        );
    }
}

#[cfg(test)]
mod transform_preview_tests {
    use crate::tools::{Mods, Preview, ToolAction, ToolContext, ToolId, ToolMachine, TransformBox};
    use buzz_geom::{Point, Rect};
    use buzz_ui::DrawStyle;

    const BOX: Rect = Rect {
        x0: 0.0,
        y0: 0.0,
        x1: 100.0,
        y1: 80.0,
    };

    fn context(style: &DrawStyle) -> ToolContext<'_> {
        ToolContext {
            style,
            zoom: 1.0,
            selection_bounds: Some(BOX),
            selection_box: Some(TransformBox::axis_aligned(BOX)),
            anchors: &[],
            selected_anchors: &[],
            handles: &[],
            pivot: Some(BOX.center()),
            gradient: None,
        }
    }

    /// Drag from `from` to `to` and report what was previewed mid-drag and
    /// what was committed on release.
    fn drag(tool: ToolId, from: Point, to: Point, mods: Mods) -> (Preview, ToolAction) {
        let style = DrawStyle::default();
        let ctx = context(&style);
        let mut m = ToolMachine::new(tool);
        m.pointer_down(from, from, mods, &ctx);
        m.pointer_move(to, to, mods);
        let previewed = m.preview(&ctx);
        let committed = m.pointer_up(to, to, &ctx);
        (previewed, committed)
    }

    /// **What is drawn while dragging is what happens when you let go.**
    ///
    /// The preview and the commit are built by the same functions on purpose;
    /// this is what stops them drifting into two answers that disagree, which
    /// would be worse than having no preview at all.
    #[test]
    fn the_preview_matches_what_the_release_commits() {
        // A rotate handle sits outside a corner.
        let cases = [
            (
                ToolId::FreeTransform,
                Point::new(-8.0, -8.0),
                Point::new(60.0, -30.0),
            ),
            (
                ToolId::FreeTransform,
                Point::new(100.0, 80.0),
                Point::new(160.0, 130.0),
            ),
            (
                ToolId::FreeTransform,
                Point::new(50.0, 0.0),
                Point::new(90.0, 0.0),
            ),
        ];

        for (tool, from, to) in cases {
            let (previewed, committed) = drag(tool, from, to, Mods::default());
            match (previewed, committed) {
                (Preview::Transform(shown), ToolAction::TransformSelection { transform }) => {
                    let a = shown.as_coeffs();
                    let b = transform.as_coeffs();
                    for (x, y) in a.iter().zip(b.iter()) {
                        assert!(
                            (x - y).abs() < 1e-9,
                            "dragging {from:?} to {to:?} previewed {a:?} but committed {b:?}"
                        );
                    }
                }
                // Not every grab point is a transform; those that are not must
                // preview no transform either, which is the other half of the
                // same promise.
                (other, ToolAction::TransformSelection { .. }) => {
                    panic!("committed a transform but previewed {other:?}")
                }
                (Preview::Transform(_), other) => {
                    panic!("previewed a transform but committed {other:?}")
                }
                _ => {}
            }
        }
    }

    /// Shift is honoured in the preview too — a constrained rotate that
    /// **Shift snaps the turn to 45 degrees, as it happens.**
    ///
    /// The rotation is applied while the pointer travels rather than drawn as
    /// an outline and committed on release, so this asks the drag itself what
    /// it did rather than asking a preview what it promised.
    #[test]
    fn a_live_rotation_honours_shift() {
        let style = DrawStyle::default();
        let ctx = context(&style);
        let (from, to) = (Point::new(-8.0, -8.0), Point::new(60.0, -30.0));

        let swept = |mods: Mods| -> f64 {
            let mut m = ToolMachine::new(ToolId::FreeTransform);
            m.pointer_down(from, from, mods, &ctx);
            let action = m.pointer_move(to, to, mods);
            let _ = m.pointer_up(to, to, &ctx);
            match action {
                ToolAction::TransformSelection { transform } => {
                    let c = transform.as_coeffs();
                    c[1].atan2(c[0])
                }
                other => panic!("a drag on the ring should turn it, got {other:?}"),
            }
        };

        let plain = swept(Mods::default());
        let shifted = swept(Mods {
            shift: true,
            ..Mods::default()
        });

        assert!(
            (plain - shifted).abs() > 1e-9,
            "Shift changed nothing about the turn"
        );
        // And the snapped one lands on a multiple of 45 degrees.
        let step = std::f64::consts::FRAC_PI_4;
        let off = (shifted / step) - (shifted / step).round();
        assert!(
            off.abs() < 1e-9,
            "with Shift the turn should land on 45 degrees, it swept {}",
            shifted.to_degrees()
        );
    }

    /// **Free Transform can still choose what to work on.**
    ///
    /// Every click answered `None` once anything was selected, so the tool
    /// locked onto the first object picked: you could transform it forever and
    /// never reach another without changing tools and back.
    #[test]
    fn free_transform_can_still_select_another_object() {
        let style = DrawStyle::default();
        let ctx = context(&style);
        let mut m = ToolMachine::new(ToolId::FreeTransform);

        // A click well inside the gizmo but off every handle: pick what is
        // under it, which is how another object is reached.
        let at = Point::new(30.0, 40.0);
        m.pointer_down(at, at, Mods::default(), &ctx);
        let committed = m.pointer_up(at, at, &ctx);
        assert!(
            matches!(committed, ToolAction::PickAt { .. }),
            "a click should select, got {committed:?}"
        );

        // A click on a corner handle is a mis-grab of the gizmo, not a change
        // of selection — it must not throw away what is being transformed.
        let corner = Point::new(0.0, 0.0);
        m.pointer_down(corner, corner, Mods::default(), &ctx);
        let committed = m.pointer_up(corner, corner, &ctx);
        assert!(
            matches!(committed, ToolAction::None),
            "a handle click must leave the selection alone, got {committed:?}"
        );
    }

    /// Dragging inside the selection moves it, and moving previews nothing —
    /// a move is shown by the artwork itself, not by an outline.
    ///
    /// Away from the centre on purpose: the transformation point sits there,
    /// and grabbing *it* is a third thing again.
    #[test]
    fn dragging_inside_still_moves_rather_than_transforming() {
        let style = DrawStyle::default();
        let ctx = context(&style);
        let mut m = ToolMachine::new(ToolId::FreeTransform);
        let (from, to) = (Point::new(25.0, 20.0), Point::new(45.0, 30.0));
        m.pointer_down(from, from, Mods::default(), &ctx);

        let moved = m.pointer_move(to, to, Mods::default());
        assert!(
            matches!(moved, ToolAction::MoveSelection { .. }),
            "the artwork should move as the pointer does, got {moved:?}"
        );
        assert!(
            matches!(m.preview(&ctx), Preview::None),
            "a move should not preview a transform"
        );
        assert!(
            matches!(m.pointer_up(to, to, &ctx), ToolAction::None),
            "the release must not move it a second time"
        );
    }

    #[test]
    fn dragging_outside_free_transform_does_not_move_the_selection() {
        let style = DrawStyle::default();
        let ctx = context(&style);
        let mut m = ToolMachine::new(ToolId::FreeTransform);
        let from = Point::new(150.0, 40.0);
        let to = Point::new(180.0, 60.0);
        m.pointer_down(from, from, Mods::default(), &ctx);

        assert_eq!(m.pointer_move(to, to, Mods::default()), ToolAction::None);
        assert!(matches!(
            m.pointer_up(to, to, &ctx),
            ToolAction::PickInRect { .. }
        ));
    }
}

/// The release tool audit (`docs/RELEASE_TOOL_AUDIT_PLAN.md`): the Zoom box,
/// Alt and corner radius, PolyStar, the Pencil's modes and the Pen.
#[cfg(test)]
mod release_tool_tests {
    use super::*;

    fn ctx(style: &DrawStyle) -> ToolContext<'_> {
        ToolContext {
            style,
            zoom: 1.0,
            selection_bounds: None,
            selection_box: None,
            anchors: &[],
            selected_anchors: &[],
            handles: &[],
            pivot: None,
            gradient: None,
        }
    }

    fn alt() -> Mods {
        Mods { alt: true, ..Mods::default() }
    }

    fn shift() -> Mods {
        Mods { shift: true, ..Mods::default() }
    }

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    /// Press, one move and release, with `mods` held throughout.
    fn drag_with(m: &mut ToolMachine, style: &DrawStyle, from: Point, to: Point, mods: Mods) -> ToolAction {
        m.pointer_down(from, from, mods, &ctx(style));
        m.pointer_move(to, to, mods);
        m.pointer_up(to, to, &ctx(style))
    }

    fn corners(path: &BezPath) -> Vec<Point> {
        path.elements()
            .iter()
            .filter_map(|e| match e {
                kurbo::PathEl::MoveTo(p) | kurbo::PathEl::LineTo(p) => Some(*p),
                _ => None,
            })
            .collect()
    }

    fn added(action: ToolAction) -> ShapeData {
        match action {
            ToolAction::AddShape { shape, .. } => shape,
            other => panic!("expected a shape, got {other:?}"),
        }
    }

    // -- T4: the Zoom box ----------------------------------------------------

    #[test]
    fn a_zoom_drag_hands_over_its_box_and_a_click_still_zooms() {
        let style = DrawStyle::default();
        for mods in [Mods::default(), alt()] {
            let mut m = ToolMachine::new(ToolId::Zoom);
            // Dragged from the lower right to the upper left, to be sure the
            // box is the right way round.
            match drag_with(&mut m, &style, p(300.0, 200.0), p(100.0, 100.0), mods) {
                ToolAction::ZoomBox { rect } => assert_eq!(rect, Rect::new(100.0, 100.0, 300.0, 200.0)),
                other => panic!("a drag should zoom to its box, got {other:?}"),
            }
        }
        // Inside the click slop it is a click: zoom in, Alt zooms out.
        let mut m = ToolMachine::new(ToolId::Zoom);
        assert!(matches!(
            drag_with(&mut m, &style, p(10.0, 10.0), p(11.0, 10.0), Mods::default()),
            ToolAction::ZoomView { factor, .. } if factor > 1.0
        ));
        let mut m = ToolMachine::new(ToolId::Zoom);
        assert!(matches!(
            drag_with(&mut m, &style, p(10.0, 10.0), p(11.0, 10.0), alt()),
            ToolAction::ZoomView { factor, .. } if factor < 1.0
        ));
    }

    // -- T6: Alt from the centre, corner radius -------------------------------

    #[test]
    fn alt_grows_a_rectangle_an_oval_and_a_line_from_the_press_point() {
        let style = DrawStyle::default();
        let (centre, end) = (p(100.0, 100.0), p(130.0, 120.0));
        for tool in [ToolId::Rectangle, ToolId::Oval] {
            let path = build_shape_path(tool, centre, end, alt(), &style).unwrap();
            let bb = path.bounding_box();
            assert_eq!(bb, Rect::new(70.0, 80.0, 130.0, 120.0), "{tool:?}");
            assert!((bb.center() - centre).hypot() < 1e-9);
        }
        let line = build_shape_path(ToolId::Line, centre, end, alt(), &style).unwrap();
        assert_eq!(corners(&line), vec![p(70.0, 80.0), p(130.0, 120.0)]);
        // Without Alt the press is a corner, as it was.
        let plain = build_shape_path(ToolId::Rectangle, centre, end, Mods::default(), &style).unwrap();
        assert_eq!(plain.bounding_box(), Rect::new(100.0, 100.0, 130.0, 120.0));
    }

    #[test]
    fn alt_with_shift_grows_a_square_and_a_45_degree_line_from_the_centre() {
        let style = DrawStyle::default();
        let both = Mods { shift: true, alt: true, ctrl: false };
        let square = build_shape_path(ToolId::Rectangle, p(100.0, 100.0), p(130.0, 110.0), both, &style).unwrap();
        assert_eq!(square.bounding_box(), Rect::new(70.0, 70.0, 130.0, 130.0));
        let circle = build_shape_path(ToolId::Oval, p(100.0, 100.0), p(130.0, 110.0), both, &style).unwrap();
        let bb = circle.bounding_box();
        assert!((bb.width() - 60.0).abs() < 0.1 && (bb.height() - 60.0).abs() < 0.1, "{bb:?}");
        assert!((bb.center() - p(100.0, 100.0)).hypot() < 0.1);
        // Nearly level, so it is held level — and grows both ways.
        let line = build_shape_path(ToolId::Line, p(0.0, 0.0), p(100.0, 12.0), both, &style).unwrap();
        let ends = corners(&line);
        assert!(ends[0].y.abs() < 1e-9 && ends[1].y.abs() < 1e-9, "{ends:?}");
        assert!((ends[0].x + ends[1].x).abs() < 1e-9, "the press is the middle: {ends:?}");
    }

    #[test]
    fn a_rounded_rectangle_is_clamped_and_radius_nothing_is_the_plain_path() {
        let rect = Rect::new(0.0, 0.0, 40.0, 20.0);
        let mut style = DrawStyle::default();
        // Radius 0 (the default) is exactly the path the tool always made.
        let plain = build_shape_path(ToolId::Rectangle, p(0.0, 0.0), p(40.0, 20.0), Mods::default(), &style).unwrap();
        assert_eq!(plain, rect.to_path(1e-6));
        style.rect_corner_radius = -5.0;
        let negative = build_shape_path(ToolId::Rectangle, p(0.0, 0.0), p(40.0, 20.0), Mods::default(), &style).unwrap();
        assert_eq!(negative, plain);

        style.rect_corner_radius = 6.0;
        let round = build_shape_path(ToolId::Rectangle, p(0.0, 0.0), p(40.0, 20.0), Mods::default(), &style).unwrap();
        assert_eq!(round.bounding_box(), rect);
        assert!(round.area().abs() < plain.area().abs(), "the corners are cut");
        assert!(round.elements().iter().any(|e| matches!(e, kurbo::PathEl::CurveTo(..))));

        // A radius past half the short side is held to half of it.
        style.rect_corner_radius = 500.0;
        let huge = build_shape_path(ToolId::Rectangle, p(0.0, 0.0), p(40.0, 20.0), Mods::default(), &style).unwrap();
        style.rect_corner_radius = 10.0;
        let half = build_shape_path(ToolId::Rectangle, p(0.0, 0.0), p(40.0, 20.0), Mods::default(), &style).unwrap();
        assert_eq!(huge, half);
    }

    #[test]
    fn a_rounded_rectangle_previews_what_it_commits() {
        let mut style = DrawStyle::default();
        style.rect_corner_radius = 8.0;
        let mut m = ToolMachine::new(ToolId::Rectangle);
        m.pointer_down(p(50.0, 50.0), p(50.0, 50.0), alt(), &ctx(&style));
        m.pointer_move(p(90.0, 80.0), p(90.0, 80.0), alt());
        let shown = match m.preview(&ctx(&style)) {
            Preview::Artwork(shapes) => shapes,
            other => panic!("{other:?}"),
        };
        let shape = added(m.pointer_up(p(90.0, 80.0), p(90.0, 80.0), &ctx(&style)));
        assert_eq!(shown[0].path, shape.path);
        assert_eq!(shape.path.bounding_box(), Rect::new(10.0, 20.0, 90.0, 80.0));
    }

    // -- T5: PolyStar ----------------------------------------------------------

    fn polystar(sides: usize, star: bool, point_size: f64) -> DrawStyle {
        let mut style = DrawStyle::default();
        style.polystar = buzz_ui::PolyStarStyle { star, sides, point_size };
        style
    }

    #[test]
    fn a_polygon_has_as_many_corners_as_it_has_sides() {
        for sides in 3..=9 {
            let style = polystar(sides, false, 0.5);
            let path = build_shape_path(ToolId::PolyStar, p(0.0, 0.0), p(40.0, 0.0), Mods::default(), &style).unwrap();
            let vertices = corners(&path);
            assert_eq!(vertices.len(), sides);
            for v in &vertices {
                assert!((v.to_vec2().hypot() - 40.0).abs() < 1e-9, "every corner is a radius out");
            }
            assert!(path.elements().iter().any(|e| matches!(e, kurbo::PathEl::ClosePath)));
        }
    }

    #[test]
    fn a_star_alternates_the_outer_radius_with_the_point_size() {
        let style = polystar(6, true, 0.25);
        let path = build_shape_path(ToolId::PolyStar, p(10.0, 10.0), p(10.0, 50.0), Mods::default(), &style).unwrap();
        let vertices = corners(&path);
        assert_eq!(vertices.len(), 12, "six points make twelve vertices");
        for (i, v) in vertices.iter().enumerate() {
            let want = if i % 2 == 0 { 40.0 } else { 10.0 };
            assert!(((*v - p(10.0, 10.0)).hypot() - want).abs() < 1e-9, "vertex {i} is {want} out");
        }
        // The default is the five-pointed star the tool has always drawn.
        let default = build_shape_path(ToolId::PolyStar, p(0.0, 0.0), p(0.0, -50.0), Mods::default(), &DrawStyle::default()).unwrap();
        let v = corners(&default);
        assert_eq!(v.len(), 10);
        assert!((v[1].to_vec2().hypot() - 50.0 * 0.382).abs() < 1e-9);
    }

    #[test]
    fn the_polystar_is_drawn_from_its_centre_and_turns_with_the_pointer() {
        let style = DrawStyle::default();
        let (centre, pointer) = (p(100.0, 100.0), p(100.0 + 30.0, 100.0 + 40.0));
        let path = build_shape_path(ToolId::PolyStar, centre, pointer, Mods::default(), &style).unwrap();
        // The radius is the distance and the first vertex is under the pointer.
        let first = corners(&path)[0];
        assert!((first - pointer).hypot() < 1e-9, "{first:?}");
        // Shift holds the turn to 45 degree steps, the radius kept.
        let held = build_shape_path(ToolId::PolyStar, centre, p(100.0 + 50.0, 100.0 + 8.0), shift(), &style).unwrap();
        let first = corners(&held)[0];
        let radius = (p(50.0, 8.0).to_vec2()).hypot();
        assert!((first - p(100.0 + radius, 100.0)).hypot() < 1e-9, "{first:?}");
        // No distance, no shape.
        assert!(build_shape_path(ToolId::PolyStar, centre, centre, Mods::default(), &style).is_none());
    }

    #[test]
    fn the_polystar_counts_and_point_size_are_clamped() {
        let count = |sides: usize| {
            let style = polystar(sides, false, 0.5);
            corners(&build_shape_path(ToolId::PolyStar, p(0.0, 0.0), p(20.0, 0.0), Mods::default(), &style).unwrap()).len()
        };
        assert_eq!(count(1), 3);
        assert_eq!(count(0), 3);
        assert_eq!(count(100), 32);
        // Point size past the ends is held to them.
        let deep = polystar(5, true, 7.0);
        let v = corners(&build_shape_path(ToolId::PolyStar, p(0.0, 0.0), p(20.0, 0.0), Mods::default(), &deep).unwrap());
        assert!((v[1].to_vec2().hypot() - 20.0).abs() < 1e-9, "one is as deep as the points go");
        let flat = polystar(5, true, -3.0);
        let v = corners(&build_shape_path(ToolId::PolyStar, p(0.0, 0.0), p(20.0, 0.0), Mods::default(), &flat).unwrap());
        assert!(v[1].to_vec2().hypot() < 1e-9);
        let nan = polystar(5, true, f64::NAN);
        assert!(build_shape_path(ToolId::PolyStar, p(0.0, 0.0), p(20.0, 0.0), Mods::default(), &nan).is_some());
    }

    #[test]
    fn a_dragged_polystar_previews_what_it_commits() {
        let style = polystar(4, false, 0.5);
        let mut m = ToolMachine::new(ToolId::PolyStar);
        m.pointer_down(p(60.0, 60.0), p(60.0, 60.0), Mods::default(), &ctx(&style));
        m.pointer_move(p(90.0, 60.0), p(90.0, 60.0), Mods::default());
        let shown = match m.preview(&ctx(&style)) {
            Preview::Artwork(shapes) => shapes,
            other => panic!("{other:?}"),
        };
        let shape = added(m.pointer_up(p(90.0, 60.0), p(90.0, 60.0), &ctx(&style)));
        assert_eq!(shown[0].path, shape.path);
        // A four-sided one with a vertex on the pointer is a diamond round the press.
        assert!((shape.path.bounding_box().center() - p(60.0, 60.0)).hypot() < 1e-9);
    }

    // -- T8: the Pencil's modes ------------------------------------------------

    /// A level line with a little wobble.
    fn wobble() -> Vec<buzz_geom::StrokeSample> {
        (0..40)
            .map(|i| {
                let x = i as f64 * 8.0;
                let y = if i % 2 == 0 { 0.6 } else { -0.6 };
                buzz_geom::StrokeSample::with_pressure(p(x, y), 1.0, i as f64 * 0.01)
            })
            .collect()
    }

    fn pencil_path(style: &DrawStyle) -> BezPath {
        pencil_shape(&wobble(), style, true).expect("a pencil line").path
    }

    fn curves(path: &BezPath) -> usize {
        path.elements()
            .iter()
            .filter(|e| matches!(e, kurbo::PathEl::CurveTo(..) | kurbo::PathEl::QuadTo(..)))
            .count()
    }

    #[test]
    fn the_pencil_modes_straighten_smooth_and_ink() {
        let mut style = DrawStyle::default();
        style.pencil_mode = buzz_ui::PencilMode::Smooth;
        let smooth = pencil_path(&style);
        assert!(curves(&smooth) > 0, "Smooth leaves curves");

        style.pencil_mode = buzz_ui::PencilMode::Straighten;
        let straight = pencil_path(&style);
        assert_eq!(curves(&straight), 0, "Straighten leaves only straight lines");
        assert!(straight.elements().len() >= 2);

        // Ink is the line as drawn: no smoothing and no stabiliser, whatever
        // the Brush has set.
        style.pencil_mode = buzz_ui::PencilMode::Ink;
        style.brush.stabiliser = 0.9;
        style.brush.smoothing = 0.9;
        let ink = pencil_path(&style);
        let mut none = DrawStyle::default();
        none.pencil_smoothing = 0.0;
        assert_eq!(ink, pencil_path(&none), "Ink is Smooth at nothing");
        assert_ne!(ink, smooth);
    }

    #[test]
    fn the_pencil_has_its_own_smoothing_and_ignores_the_brushs() {
        let mut a = DrawStyle::default();
        let mut b = DrawStyle::default();
        a.brush.smoothing = 0.0;
        b.brush.smoothing = 1.0;
        assert_eq!(pencil_path(&a), pencil_path(&b), "the Brush's smoothing does not reach the Pencil");
        a.pencil_smoothing = 0.0;
        b.pencil_smoothing = 1.0;
        assert_ne!(pencil_path(&a), pencil_path(&b), "the Pencil's own does");
    }

    #[test]
    fn the_default_pencil_is_what_it_always_was() {
        let style = DrawStyle::default();
        assert_eq!(style.pencil_mode, buzz_ui::PencilMode::Smooth);
        let was = buzz_geom::Conditioning { finished: true, ..style.brush.conditioning() };
        assert_eq!(pencil_conditioning(&style, true), was);
    }

    // -- T1: the Pen -----------------------------------------------------------

    fn click(m: &mut ToolMachine, style: &DrawStyle, at: Point, mods: Mods) {
        m.pointer_down(at, at, mods, &ctx(style));
        m.pointer_up(at, at, &ctx(style));
    }

    fn finish(m: &mut ToolMachine, style: &DrawStyle) -> ShapeData {
        added(m.pen_finish(style))
    }

    fn pen() -> (ToolMachine, DrawStyle) {
        (ToolMachine::new(ToolId::Pen), DrawStyle::default())
    }

    #[test]
    fn pen_clicks_lay_corners_joined_by_straight_lines() {
        let (mut m, style) = pen();
        for at in [p(0.0, 0.0), p(100.0, 0.0), p(100.0, 100.0)] {
            click(&mut m, &style, at, Mods::default());
        }
        assert!(m.pen_open());
        let shape = finish(&mut m, &style);
        assert_eq!(
            shape.path.elements(),
            &[
                kurbo::PathEl::MoveTo(p(0.0, 0.0)),
                kurbo::PathEl::LineTo(p(100.0, 0.0)),
                kurbo::PathEl::LineTo(p(100.0, 100.0)),
            ]
        );
        assert!(shape.fill.is_none(), "an open path never fills");
        assert!(shape.stroke.is_some());
        assert!(!m.pen_open());
    }

    #[test]
    fn dragging_from_a_pen_click_pulls_symmetric_handles() {
        let (mut m, style) = pen();
        click(&mut m, &style, p(0.0, 0.0), Mods::default());
        drag_with(&mut m, &style, p(100.0, 0.0), p(130.0, 0.0), Mods::default());
        click(&mut m, &style, p(200.0, 50.0), Mods::default());
        let shape = finish(&mut m, &style);
        assert_eq!(
            shape.path.elements(),
            &[
                kurbo::PathEl::MoveTo(p(0.0, 0.0)),
                kurbo::PathEl::CurveTo(p(0.0, 0.0), p(70.0, 0.0), p(100.0, 0.0)),
                kurbo::PathEl::CurveTo(p(130.0, 0.0), p(200.0, 50.0), p(200.0, 50.0)),
            ]
        );
    }

    #[test]
    fn a_pen_click_that_wobbles_a_pixel_or_two_is_still_a_corner() {
        let (mut m, style) = pen();
        click(&mut m, &style, p(0.0, 0.0), Mods::default());
        drag_with(&mut m, &style, p(100.0, 0.0), p(102.0, 1.0), Mods::default());
        let shape = finish(&mut m, &style);
        assert_eq!(shape.path.elements().len(), 2);
        assert!(matches!(shape.path.elements()[1], kurbo::PathEl::LineTo(_)));
    }

    #[test]
    fn alt_while_dragging_moves_the_outgoing_handle_only() {
        let (mut m, style) = pen();
        click(&mut m, &style, p(0.0, 0.0), Mods::default());
        drag_with(&mut m, &style, p(100.0, 0.0), p(130.0, 0.0), alt());
        click(&mut m, &style, p(200.0, 50.0), Mods::default());
        let shape = finish(&mut m, &style);
        assert_eq!(
            shape.path.elements(),
            &[
                kurbo::PathEl::MoveTo(p(0.0, 0.0)),
                kurbo::PathEl::LineTo(p(100.0, 0.0)),
                kurbo::PathEl::CurveTo(p(130.0, 0.0), p(200.0, 50.0), p(200.0, 50.0)),
            ]
        );
    }

    #[test]
    fn shift_holds_a_pen_anchor_and_its_handle_to_45_degrees() {
        let (mut m, style) = pen();
        click(&mut m, &style, p(0.0, 0.0), Mods::default());
        // Nearly level: held level, the length along it kept.
        click(&mut m, &style, p(100.0, 13.0), shift());
        drag_with(&mut m, &style, p(100.0, 100.0), p(140.0, 110.0), shift());
        let shape = finish(&mut m, &style);
        let els = shape.path.elements();
        assert_eq!(els[1], kurbo::PathEl::LineTo(p(100.0, 0.0)));
        // The third anchor is held 45 degrees from the second (straight down),
        // and its handle level from the anchor: out to (140, 100), back to (60, 100).
        assert_eq!(els[2], kurbo::PathEl::CurveTo(p(100.0, 0.0), p(60.0, 100.0), p(100.0, 100.0)));
    }

    #[test]
    fn a_closing_press_on_the_first_anchor_ends_the_path_with_a_fill() {
        let (mut m, style) = pen();
        for at in [p(0.0, 0.0), p(100.0, 0.0), p(100.0, 100.0)] {
            click(&mut m, &style, at, Mods::default());
        }
        let shape = added({
            let at = p(3.0, 2.0);
            m.pointer_down(at, at, Mods::default(), &ctx(&style));
            m.pointer_up(at, at, &ctx(&style))
        });
        assert!(shape.fill.is_some(), "a closed path is filled");
        assert!(shape.stroke.is_some());
        assert_eq!(shape.path.elements().last(), Some(&kurbo::PathEl::ClosePath));
        assert_eq!(shape.path.elements().len(), 4);
        assert!(!m.pen_open());
    }

    #[test]
    fn dragging_from_the_closing_press_shapes_the_closing_curve() {
        let (mut m, style) = pen();
        for at in [p(0.0, 0.0), p(100.0, 0.0), p(100.0, 100.0)] {
            click(&mut m, &style, at, Mods::default());
        }
        let shape = added(drag_with(&mut m, &style, p(0.0, 0.0), p(-30.0, 0.0), Mods::default()));
        let els = shape.path.elements();
        assert_eq!(els[3], kurbo::PathEl::CurveTo(p(100.0, 100.0), p(30.0, 0.0), p(0.0, 0.0)));
        assert_eq!(els[4], kurbo::PathEl::ClosePath);
    }

    #[test]
    fn two_anchors_cannot_be_closed_on_one() {
        // With one anchor placed, a press on it is the last-anchor press, not
        // a close.
        let (mut m, style) = pen();
        click(&mut m, &style, p(0.0, 0.0), Mods::default());
        assert!(matches!(
            {
                m.pointer_down(p(0.0, 0.0), p(0.0, 0.0), Mods::default(), &ctx(&style));
                m.pointer_up(p(0.0, 0.0), p(0.0, 0.0), &ctx(&style))
            },
            ToolAction::None
        ));
        assert!(m.pen_open());
    }

    #[test]
    fn pressing_the_last_anchor_makes_it_a_corner_and_dragging_pulls_a_new_handle() {
        let (mut m, style) = pen();
        click(&mut m, &style, p(0.0, 0.0), Mods::default());
        drag_with(&mut m, &style, p(100.0, 0.0), p(130.0, 0.0), Mods::default());
        // Back on the anchor just made: its outgoing handle goes.
        click(&mut m, &style, p(101.0, 1.0), Mods::default());
        click(&mut m, &style, p(200.0, 50.0), Mods::default());
        let shape = finish(&mut m, &style);
        let els = shape.path.elements();
        assert_eq!(els.len(), 3, "no new anchor was laid on the last one: {els:?}");
        assert_eq!(els[1], kurbo::PathEl::CurveTo(p(0.0, 0.0), p(70.0, 0.0), p(100.0, 0.0)));
        assert_eq!(els[2], kurbo::PathEl::LineTo(p(200.0, 50.0)));

        // And a drag from the last anchor pulls a new outgoing handle only.
        let (mut m, style) = pen();
        click(&mut m, &style, p(0.0, 0.0), Mods::default());
        drag_with(&mut m, &style, p(100.0, 0.0), p(130.0, 0.0), Mods::default());
        drag_with(&mut m, &style, p(100.0, 0.0), p(100.0, 40.0), Mods::default());
        click(&mut m, &style, p(200.0, 50.0), Mods::default());
        let els = finish(&mut m, &style).path.elements().to_vec();
        assert_eq!(els[1], kurbo::PathEl::CurveTo(p(0.0, 0.0), p(70.0, 0.0), p(100.0, 0.0)), "the incoming handle stays");
        assert_eq!(els[2], kurbo::PathEl::CurveTo(p(100.0, 40.0), p(200.0, 50.0), p(200.0, 50.0)));
    }

    #[test]
    fn the_second_click_of_a_double_click_leaves_no_duplicate_anchor() {
        let (mut m, style) = pen();
        click(&mut m, &style, p(0.0, 0.0), Mods::default());
        click(&mut m, &style, p(100.0, 0.0), Mods::default());
        click(&mut m, &style, p(100.0, 0.0), Mods::default());
        let shape = finish(&mut m, &style);
        assert_eq!(shape.path.elements().len(), 2, "two anchors");
    }

    #[test]
    fn fewer_than_two_anchors_leave_nothing() {
        let (mut m, style) = pen();
        assert_eq!(m.pen_finish(&style), ToolAction::None);
        click(&mut m, &style, p(5.0, 5.0), Mods::default());
        assert!(m.pen_open());
        assert_eq!(m.pen_finish(&style), ToolAction::None);
        assert!(!m.pen_open());
    }

    #[test]
    fn taking_anchors_back_one_at_a_time_puts_the_pen_down() {
        let (mut m, style) = pen();
        for at in [p(0.0, 0.0), p(100.0, 0.0), p(100.0, 100.0)] {
            click(&mut m, &style, at, Mods::default());
        }
        assert!(m.pen_pop());
        assert!(m.pen_open());
        assert_eq!(finish_shape_len(&mut m, &style), 2);
        // Nothing left: the pen is down, and there is nothing to take back.
        let (mut m, style) = pen();
        click(&mut m, &style, p(0.0, 0.0), Mods::default());
        assert!(m.pen_pop());
        assert!(!m.pen_open());
        assert!(!m.pen_pop());
    }

    fn finish_shape_len(m: &mut ToolMachine, style: &DrawStyle) -> usize {
        finish(m, style).path.elements().len()
    }

    #[test]
    fn escape_cancelling_a_gesture_does_not_lose_the_open_path() {
        let (mut m, style) = pen();
        click(&mut m, &style, p(0.0, 0.0), Mods::default());
        click(&mut m, &style, p(50.0, 0.0), Mods::default());
        m.cancel();
        assert!(m.pen_open(), "cancel leaves the path to Editor::finish_pen");
        // And leaving the tool is the editor's to commit before it happens;
        // the machine then starts afresh.
        m.set_tool(ToolId::Selection);
        assert!(!m.pen_open());
    }

    #[test]
    fn a_path_with_no_stroke_and_no_fill_still_shows_a_line() {
        let (mut m, mut style) = pen();
        style.stroke_enabled = false;
        style.fill_enabled = false;
        click(&mut m, &style, p(0.0, 0.0), Mods::default());
        click(&mut m, &style, p(50.0, 0.0), Mods::default());
        let shape = finish(&mut m, &style);
        assert!(shape.stroke.is_some() && shape.fill.is_none());
        // With only a fill on, an open path is still stroked, never filled.
        let (mut m, mut style) = pen();
        style.stroke_enabled = false;
        click(&mut m, &style, p(0.0, 0.0), Mods::default());
        click(&mut m, &style, p(50.0, 0.0), Mods::default());
        let shape = finish(&mut m, &style);
        assert!(shape.stroke.is_some() && shape.fill.is_none());
    }

    #[test]
    fn the_pen_preview_is_the_path_that_will_be_committed() {
        let (mut m, style) = pen();
        click(&mut m, &style, p(0.0, 0.0), Mods::default());
        drag_with(&mut m, &style, p(100.0, 0.0), p(130.0, 0.0), Mods::default());
        click(&mut m, &style, p(200.0, 50.0), Mods::default());
        m.pen_hover(p(250.0, 90.0));
        let Preview::Pen { shape, rubber, anchors, handles, ring } = m.preview(&ctx(&style)) else {
            panic!("no pen preview");
        };
        assert_eq!(anchors, vec![p(0.0, 0.0), p(100.0, 0.0), p(200.0, 50.0)]);
        assert!(handles.is_empty(), "the last anchor is a corner");
        assert!(ring.is_none());
        // The rubber band runs from the last anchor to the pointer.
        let rubber = rubber.expect("a rubber band");
        assert_eq!(corners(&rubber), vec![p(200.0, 50.0), p(250.0, 90.0)]);
        // And the path shown is the one finishing now would add.
        assert_eq!(shape.path, finish(&mut m, &style).path);
    }

    #[test]
    fn the_pen_shows_the_last_anchors_handles_and_a_ring_where_a_press_would_close() {
        let (mut m, style) = pen();
        click(&mut m, &style, p(0.0, 0.0), Mods::default());
        click(&mut m, &style, p(100.0, 0.0), Mods::default());
        m.pen_hover(p(3.0, 2.0));
        let Preview::Pen { ring, .. } = m.preview(&ctx(&style)) else { panic!() };
        assert_eq!(ring, Some(p(0.0, 0.0)));
        // A third anchor, pulled out while the button is down: the handles show.
        m.pointer_down(p(100.0, 100.0), p(100.0, 100.0), Mods::default(), &ctx(&style));
        m.pointer_move(p(130.0, 100.0), p(130.0, 100.0), Mods::default());
        let Preview::Pen { handles, rubber, .. } = m.preview(&ctx(&style)) else { panic!() };
        assert_eq!(handles.len(), 2);
        assert!(rubber.is_none(), "no rubber band while a handle is being pulled");
        // A first-anchor ring needs two anchors: with one there is nothing to close.
        let (mut m, style) = pen();
        click(&mut m, &style, p(0.0, 0.0), Mods::default());
        m.pen_hover(p(1.0, 1.0));
        let Preview::Pen { ring, .. } = m.preview(&ctx(&style)) else { panic!() };
        assert!(ring.is_none());
    }

    #[test]
    fn the_pens_reach_for_an_anchor_is_in_screen_pixels() {
        // Zoomed in four times, an anchor 3 units away is 12 pixels away: a new
        // anchor, not a close.
        let (mut m, style) = pen();
        let zoomed = |style| ToolContext { zoom: 4.0, ..ctx(style) };
        for at in [p(0.0, 0.0), p(100.0, 0.0), p(100.0, 100.0)] {
            m.pointer_down(at, at, Mods::default(), &zoomed(&style));
            m.pointer_up(at, at, &zoomed(&style));
        }
        let at = p(3.0, 0.0);
        m.pointer_down(at, at, Mods::default(), &zoomed(&style));
        assert_eq!(m.pointer_up(at, at, &zoomed(&style)), ToolAction::None);
        assert!(m.pen_open());
    }

    #[test]
    fn the_pen_no_longer_draws_a_line_by_dragging_it_out() {
        // The old Pen laid one straight line for a drag; now a drag is the
        // first handle of an anchor and nothing is added until it is finished.
        let (mut m, style) = pen();
        assert_eq!(drag_with(&mut m, &style, p(0.0, 0.0), p(80.0, 0.0), Mods::default()), ToolAction::None);
        assert!(m.pen_open());
        assert!(build_shape_path(ToolId::Pen, p(0.0, 0.0), p(80.0, 0.0), Mods::default(), &style).is_none());
    }
}
