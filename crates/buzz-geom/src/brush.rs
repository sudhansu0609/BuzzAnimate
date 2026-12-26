//! Brushes: turning a dragged pointer into artwork.
//!
//! Three things live here, in the order a stroke passes through them.
//!
//! 1. **Conditioning.** Raw pointer samples are noisy, unevenly spaced, and
//!    arrive far faster than the artwork needs. [`condition`] decimates and
//!    smooths them into something a curve can be built on.
//! 2. **The fluid brush.** [`fluid_outline`] builds a filled outline whose
//!    width varies along the stroke — with pressure when the device reports
//!    it, and with speed when it does not. This is what makes a stroke look
//!    drawn rather than extruded.
//! 3. **Pattern and art brushes.** [`stamp_along`] repeats a source shape
//!    along the stroke, oriented to its tangent, or stretches one copy over
//!    the whole length.
//!
//! # Why a Catmull-Rom centreline, not a curve fit
//!
//! Curves here are built by converting the sample points to cubic Béziers with
//! the Catmull-Rom construction: a local, closed-form formula that passes
//! exactly through every input point. It is not a *fit*, so it cannot diverge
//! from its input — which matters, because CP-1.1c found kurbo's fitter
//! turning a correct polygon spanning `-5..105` into a curve spanning
//! `-5..1071` when handed a path that was not smooth. Freehand input is never
//! smooth. A construction that cannot overshoot is worth more here than one
//! that produces fewer segments.
//!
//! # Budgets are not optional
//!
//! Every entry point takes a [`BrushBudget`] and respects it. A stroke dragged
//! across the pasteboard at a spacing of 0.1 units asks for a million stamps;
//! generating them would freeze the window, and drawing them every frame after
//! that would keep it frozen. So the budget *widens the spacing* rather than
//! refusing or truncating — the user gets the whole stroke, at the density the
//! machine can carry, and [`BrushOutput`] says what was changed so the caller
//! can tell them.

use kurbo::{BezPath, ParamCurve, ParamCurveArclen, PathSeg, Point, Shape as _, Vec2};

/// One sample from the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrokeSample {
    pub point: Point,
    /// `0.0..=1.0`. Devices without a pressure sensor report `1.0`.
    pub pressure: f64,
    /// Seconds since the stroke began. Used for speed, so it must be real
    /// elapsed time rather than a frame count — a stroke drawn during a stall
    /// is not a fast stroke.
    pub time: f64,
}

impl StrokeSample {
    /// A sample from a device with no pressure sensor.
    pub fn new(point: Point, time: f64) -> Self {
        Self {
            point,
            pressure: 1.0,
            time,
        }
    }

    pub fn with_pressure(point: Point, pressure: f64, time: f64) -> Self {
        Self {
            point,
            pressure: pressure.clamp(0.0, 1.0),
            time,
        }
    }
}

/// What drives the width along a stroke.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum WidthResponse {
    /// Constant width, which is what Animate's plain Brush does.
    Uniform,
    /// Follow the device's pressure, read across the range `low`–`high`: a
    /// press at or under `low` paints the thinnest line, one at or over `high`
    /// the full width, and the pressures between are spread evenly over the
    /// widths between. A light hand narrows `high` so it reaches full width
    /// without bearing down; a heavy one raises `low` so resting the pen does
    /// not already lay down a line.
    Pressure { low: f64, high: f64 },
    /// Follow speed: fast strokes thin out, slow ones stay fat. This is the
    /// fallback on a mouse, which has no pressure to report, and it is what
    /// makes a mouse-drawn line look drawn rather than extruded.
    ///
    /// `reference_speed` is the speed, in document units per second, at which
    /// the stroke reaches its narrowest.
    Speed { reference_speed: f64 },
}

impl WidthResponse {
    /// Pressure over the device's whole range.
    pub const PRESSURE: Self = Self::Pressure { low: 0.0, high: 1.0 };
}

/// Which ends of a stroke narrow to a point.
///
/// A brush that tapers **one** end is the ordinary calligraphic mark: it
/// starts where the nib was put down, full width, and lifts away to nothing.
/// Tapering both is a leaf, and tapering neither is a marker pen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum TaperEnds {
    /// Neither end tapers: both get a round cap.
    Neither,
    /// Both ends narrow to a point.
    #[default]
    Both,
    /// The stroke starts fine and reaches full width — a pen being pressed
    /// down. The end keeps its cap.
    Start,
    /// The stroke starts full and lifts away to nothing.
    End,
}

impl TaperEnds {
    pub const ALL: [TaperEnds; 4] = [Self::Both, Self::End, Self::Start, Self::Neither];

    pub fn label(self) -> &'static str {
        match self {
            Self::Neither => "Neither end",
            Self::Both => "Both ends",
            Self::Start => "Start only",
            Self::End => "End only",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Neither => "A round cap at each end, like a marker pen",
            Self::Both => "Narrows to a point at both ends, like a leaf",
            Self::Start => "Starts fine and opens out — a pen being pressed down",
            Self::End => "Starts full and lifts away to nothing, as a brush does",
        }
    }

    fn tapers_start(self) -> bool {
        matches!(self, Self::Both | Self::Start)
    }

    fn tapers_end(self) -> bool {
        matches!(self, Self::Both | Self::End)
    }
}

/// The shape of the nib a brush paints with, swept along the stroke.
///
/// `Round` and `Square` have no orientation of their own: a round nib is a
/// round nib from every direction, and a square one turns to keep its flat
/// end across the direction of travel (see [`append_square_cap`]). `Chisel`
/// and `Ellipse` are real nibs, held at a fixed `angle` regardless of which
/// way the stroke goes — a chisel-point pen goes thin and thick as it turns,
/// exactly as a real one does.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum TipShape {
    #[default]
    Round,
    /// A flat-ended nib whose sides run with the stroke.
    Square,
    /// A flat nib held at a fixed angle, like a calligraphy pen: thin along
    /// its edge, wide across its face.
    Chisel {
        /// The nib's long axis, in degrees from +x.
        angle: f64,
        /// The short axis, as a fraction of the long one, `0.05..=1`.
        thickness: f64,
    },
    /// The same idea as [`Self::Chisel`], with a rounded rather than a
    /// squared-off edge.
    Ellipse {
        /// The nib's long axis, in degrees from +x.
        angle: f64,
        /// The short axis, as a fraction of the long one, `0.05..=1`.
        thickness: f64,
    },
}

impl TipShape {
    /// One of each shape, for a combo box. `Chisel` and `Ellipse` are seeded
    /// with a usable angle and thickness rather than a degenerate one.
    pub const KINDS: [TipShape; 4] = [
        TipShape::Round,
        TipShape::Square,
        TipShape::Chisel {
            angle: 45.0,
            thickness: 0.25,
        },
        TipShape::Ellipse {
            angle: 45.0,
            thickness: 0.25,
        },
    ];

    pub fn label(self) -> &'static str {
        match self {
            TipShape::Round => "Round",
            TipShape::Square => "Square",
            TipShape::Chisel { .. } => "Chisel",
            TipShape::Ellipse { .. } => "Ellipse",
        }
    }

    /// The width this tip sweeps perpendicular to travel, for a nib of
    /// [`BrushProfile::width`] `width` moving along `tangent`.
    ///
    /// With the nib's long axis `a = (cos θ, sin θ)`, short axis
    /// `b = (-sin θ, cos θ)`, and unit normal `n` to `tangent`:
    /// `Round`/`Square` are `width` regardless of direction; `Chisel` is
    /// `width·|a·n| + (width·thickness)·|b·n|`; `Ellipse` is the same two
    /// terms combined as the axes of an ellipse,
    /// `sqrt((width·a·n)² + (width·thickness·b·n)²)`.
    pub fn across(self, width: f64, tangent: Vec2) -> f64 {
        let (angle, thickness) = match self {
            TipShape::Round | TipShape::Square => return width,
            TipShape::Chisel { angle, thickness } | TipShape::Ellipse { angle, thickness } => {
                (angle, thickness)
            }
        };
        let theta = angle.to_radians();
        let a = Vec2::new(theta.cos(), theta.sin());
        let b = Vec2::new(-theta.sin(), theta.cos());
        let length = tangent.hypot();
        let unit_tangent = if length > 1e-9 {
            tangent / length
        } else {
            Vec2::new(1.0, 0.0)
        };
        let n = Vec2::new(-unit_tangent.y, unit_tangent.x);
        let long = width;
        let short = width * thickness.clamp(0.05, 1.0);
        let a_n = (a.x * n.x + a.y * n.y).abs();
        let b_n = (b.x * n.x + b.y * n.y).abs();
        match self {
            TipShape::Chisel { .. } => long * a_n + short * b_n,
            TipShape::Ellipse { .. } => ((long * a_n).powi(2) + (short * b_n).powi(2)).sqrt(),
            TipShape::Round | TipShape::Square => unreachable!("returned above"),
        }
    }
}

/// How fast the pointer must move, in document units per second, before paint
/// stops pooling entirely. See [`BrushProfile::viscosity`].
const POOL_SPEED: f64 = 400.0;

/// The most a lingering stroke can bulge its width by, as a fraction of the
/// drawn width. See [`BrushProfile::viscosity`].
const MAX_POOL: f64 = 0.6;

/// How many brush widths long a point would be at a [`BrushProfile::taper`] of
/// `1.0`: the default `0.12` is about two and a half widths, the most, `0.5`,
/// ten.
const TAPER_WIDTHS: f64 = 20.0;

/// A tapered stroke that never went further than this from where it began, in
/// document units, is a tap by a hand that trembled, and paints the tap's dot.
const TREMBLE: f64 = 2.0;

/// How a brush turns a stroke into artwork.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BrushProfile {
    /// Width at full pressure, in document units.
    pub width: f64,
    /// Narrowest width as a fraction of [`Self::width`].
    pub min_ratio: f64,
    pub response: WidthResponse,
    /// `0.0` follows the pointer exactly; `1.0` smooths hard. Animate's
    /// Smoothing setting is the same idea.
    pub smoothing: f64,
    /// How far the ink is dragged behind the pointer. See
    /// [`Conditioning::stabiliser`].
    pub stabiliser: f64,
    /// How long the points at the ends are, `0.0`–`0.5`, against the brush's own
    /// width. `0.0` gives round caps instead. See [`Self::taper_length`].
    pub taper: f64,
    /// Which ends [`Self::taper`] applies to.
    pub taper_ends: TaperEnds,
    /// **How much the paint resists spreading**, `0.0`–`1.0`.
    ///
    /// The outline of a stroke is a curve through the offset points either
    /// side of its centreline, and a curve through points *bulges between
    /// them* — outwards on the outside of every bend, and worst exactly where
    /// a hand wobbles. That is what makes a finished stroke look as though it
    /// flowed outwards a little after it was drawn: thin paint spreading.
    ///
    /// Viscosity also decides **how much paint pools where the brush
    /// lingers**: runny paint (low viscosity) spreads out and bulges wider
    /// wherever the stroke slows down or sits still, exactly as thin paint
    /// pools on paper; thick paint (high viscosity) keeps the width it was
    /// drawn at, regardless of speed.
    ///
    /// Viscosity is how far the outline curve is allowed to bulge, and how far
    /// the width is allowed to pool. At `0.0` the curve is the free
    /// Catmull-Rom construction, the loosest and runniest, and the width pools
    /// up to [`MAX_POOL`] wherever the brush lingers; at `1.0` the outline is
    /// pulled almost straight between its points, there is no pooling, and the
    /// stroke keeps exactly the width it was drawn at. It never changes where
    /// the stroke goes.
    pub viscosity: f64,
    /// The shape of the nib swept along the stroke. See [`TipShape`].
    pub tip: TipShape,
    /// The size of a screen pixel when it was drawn. See [`Conditioning::unit`].
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unit: f64,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

impl Default for BrushProfile {
    fn default() -> Self {
        Self {
            width: 10.0,
            min_ratio: 0.35,
            response: WidthResponse::Speed {
                reference_speed: 900.0,
            },
            smoothing: 0.5,
            // Off by default: the lag is a deliberate feel, and a brush that
            // trailed behind the pointer without being asked would read as
            // the application being slow.
            stabiliser: 0.0,
            taper: 0.12,
            taper_ends: TaperEnds::default(),
            // Thick enough to hold its edge. Nought would be the free curve,
            // which reads as paint that ran after it was put down.
            viscosity: 0.65,
            tip: TipShape::default(),
            unit: 0.0,
        }
    }
}

impl BrushProfile {
    /// The width this brush paints for a given pressure and speed.
    fn width_at(&self, pressure: f64, speed: f64) -> f64 {
        let min = self.min_ratio.clamp(0.0, 1.0);
        let factor = match self.response {
            WidthResponse::Uniform => 1.0,
            WidthResponse::Pressure { low, high } => {
                let (low, high) = (low.clamp(0.0, 1.0), high.clamp(0.0, 1.0));
                if high - low > 1e-6 {
                    ((pressure - low) / (high - low)).clamp(0.0, 1.0)
                } else if pressure >= high {
                    1.0
                } else {
                    0.0
                }
            }
            WidthResponse::Speed { reference_speed } => {
                let reference = reference_speed.max(1e-6);
                // Fast is thin. Clamped so an implausible speed spike — the
                // first sample after a stall — cannot invert the width.
                1.0 - (speed / reference).clamp(0.0, 1.0)
            }
        };
        self.width * (min + (1.0 - min) * factor)
    }

    /// How this brush wants its samples cleaned up.
    pub fn conditioning(&self) -> Conditioning {
        Conditioning {
            smoothing: self.smoothing,
            stabiliser: self.stabiliser,
            finished: true,
            unit: self.unit,
        }
    }

    /// How long the point at a tapered end is, in document units: a multiple of
    /// the brush's own width, set by [`Self::taper`].
    ///
    /// **Never a share of the stroke's length**, which it was until 2026-12-24.
    /// A stroke still being drawn has no length yet, so every pixel added to it
    /// stretched the point at its *start*, and ink already on the paper went
    /// slimmer while the hand moved on.
    pub fn taper_length(&self) -> f64 {
        self.taper.clamp(0.0, 0.5) * TAPER_WIDTHS * self.width.max(0.0)
    }

    fn tapers_start(&self) -> bool {
        self.taper > 0.0 && self.taper_ends.tapers_start()
    }

    fn tapers_end(&self) -> bool {
        self.taper > 0.0 && self.taper_ends.tapers_end()
    }

    /// How tightly the outline is drawn between its points. See
    /// [`Self::viscosity`].
    fn outline_tension(&self) -> f64 {
        // Steadied ink has no wobble for the curve to swing wide of, so it is
        // drawn free: pulled straight between its points it showed facets.
        if self.unit > 0.0 {
            return 1.0;
        }
        // Never quite zero: a completely slack tension is a polyline, and the
        // facets show on a big soft stroke.
        1.0 - self.viscosity.clamp(0.0, 1.0) * 0.9
    }

    /// How runny the paint is: `0.0` at full viscosity, `1.0` at none. Drives
    /// how much the width pools where the brush lingers. See
    /// [`Self::viscosity`].
    fn spread(&self) -> f64 {
        1.0 - self.viscosity.clamp(0.0, 1.0)
    }
}

/// Limits that keep a brush from generating more work than the machine can do.
///
/// These are not tuning knobs to be raised when something looks sparse. They
/// are the difference between a slow stroke and a frozen window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrushBudget {
    /// Samples kept after decimation.
    pub max_samples: usize,
    /// Stamps a pattern brush may place along one stroke.
    pub max_stamps: usize,
    /// Path elements one stroke may produce.
    pub max_elements: usize,
    /// Samples closer together than this are dropped, in document units.
    pub min_spacing: f64,
}

impl Default for BrushBudget {
    fn default() -> Self {
        Self {
            // A stroke across a 4K stage at one sample per unit is ~4000; ten
            // times that is generous and still bounded.
            max_samples: 40_000,
            max_stamps: 4_000,
            max_elements: 200_000,
            min_spacing: 0.75,
        }
    }
}

impl BrushBudget {
    /// The budget for a live preview, which is redrawn every frame while the
    /// user is still dragging and so must be much cheaper than the real thing.
    pub fn preview() -> Self {
        Self {
            max_samples: 4_000,
            max_stamps: 120,
            max_elements: 8_000,
            min_spacing: 1.5,
        }
    }
}

/// What a brush produced, and what the budget had to change to get it.
#[derive(Debug, Clone, PartialEq)]
pub struct BrushOutput {
    pub path: BezPath,
    /// Stamps actually placed. Zero for the fluid brush.
    pub stamps: usize,
    /// Set when the requested spacing was too fine for the budget and had to
    /// be widened. The stroke still covers its whole length.
    pub spacing_widened: bool,
    /// Set when output was cut short at [`BrushBudget::max_elements`]. Unlike
    /// widened spacing this *does* lose part of the stroke, so a caller that
    /// reports anything should report this.
    pub truncated: bool,
}

impl BrushOutput {
    fn plain(path: BezPath) -> Self {
        Self {
            path,
            stamps: 0,
            spacing_widened: false,
            truncated: false,
        }
    }

    /// Did the budget change what the user asked for?
    pub fn is_exact(&self) -> bool {
        !self.spacing_widened && !self.truncated
    }
}

// ---------------------------------------------------------------------------
// The spine of a drawn stroke
// ---------------------------------------------------------------------------

/// **What a brush stroke was drawn from**: the pointer samples and the profile
/// that turned them into an outline.
///
/// A committed brush stroke is a filled outline, and an outline has no
/// centreline or width left in it — smoothing it refits both edges separately
/// and rounds off the tapers, and there is no width to change. Keeping the
/// spine beside the outline is what lets a drawn stroke be made thicker, thinner
/// or smoother afterwards: change the samples or the profile and build it
/// again, with the very function that built it the first time.
#[derive(Debug, Clone, PartialEq)]
pub struct BrushSpine {
    pub samples: Vec<StrokeSample>,
    pub profile: BrushProfile,
    /// [`path_fingerprint`] of the outline this spine last produced. Anything
    /// that edits the outline some other way — an eraser, a lasso cut, an
    /// anchor drag — leaves the two disagreeing, and the spine is then simply
    /// not used: see [`Self::describes`].
    pub fingerprint: u64,
}

impl BrushSpine {
    /// A spine, fingerprinted against the outline it builds.
    pub fn new(samples: Vec<StrokeSample>, profile: BrushProfile) -> Self {
        let mut spine = Self {
            samples,
            profile,
            fingerprint: 0,
        };
        spine.fingerprint = path_fingerprint(&spine.outline());
        spine
    }

    /// The outline these samples and this profile build — exactly what
    /// [`fluid_outline`] gives for a finished stroke.
    pub fn outline(&self) -> BezPath {
        fluid_outline(&self.samples, &self.profile, &BrushBudget::default()).path
    }

    /// Is `path` still the outline this spine built?
    pub fn describes(&self, path: &BezPath) -> bool {
        path_fingerprint(path) == self.fingerprint
    }

    /// The same stroke with new samples or a new profile, re-fingerprinted.
    pub fn rebuilt(samples: Vec<StrokeSample>, profile: BrushProfile) -> (Self, BezPath) {
        let spine = Self::new(samples, profile);
        let path = spine.outline();
        (spine, path)
    }

    /// The samples thinned to about one per `width / 2` of travel — dense
    /// enough to keep the stroke's shape, sparse enough that a neighbour
    /// average actually moves something. A pointer at 1000 Hz lays samples
    /// a fraction of a unit apart, and smoothing those is smoothing noise.
    ///
    /// **The ink as it lies on the paper**, not the pointer's own path: the
    /// brush's Smoothing and Stabiliser are already in it, and the profile
    /// that comes with it has them off. They used to be run over the stroke
    /// again on every press, so with a steadied brush Smooth and Straighten
    /// shrank its bends instead (user 2026-12-25: "not working").
    fn laid(&self) -> (Vec<StrokeSample>, BrushProfile) {
        let unit = self.profile.unit;
        let least = if unit > 0.0 { unit } else { 1.5 };
        let budget = BrushBudget {
            min_spacing: (self.profile.width * 0.5).clamp(least, least.max(12.0)),
            ..BrushBudget::default()
        };
        let ink = condition(&self.samples, self.profile.conditioning(), &BrushBudget::default());
        let profile = BrushProfile { smoothing: 0.0, stabiliser: 0.0, unit: if unit > 0.0 { unit } else { 0.5 }, ..self.profile };
        (decimate(&ink, &budget), profile)
    }

    /// **Smoother**: the centreline evened out by `strength` (`0`–`1`), and
    /// the width along it with it, tapers kept. **Every press goes further**,
    /// as Animate's Smooth does: the first takes out the hand's wobble, the
    /// next the bumps a size up, and the swelling and thinning a fast or slow
    /// hand gave the width evens out a little more each time.
    ///
    /// A Gaussian along the stroke rather than a neighbour average: the
    /// neighbour average works in samples, so it barely touched a wobble a
    /// few samples long. This one works in distance — see [`smooth_sigma`].
    pub fn smoothed(&self, strength: f64) -> (Self, BezPath) {
        let (before, profile) = self.laid();
        let points: Vec<Point> = before.iter().map(|s| s.point).collect();
        let sigma = smooth_sigma(reshape_scale(self.profile.width, &points), strength);
        let mut after = moved_samples(&before, &smooth_along(&points, sigma));
        even_out_width(&mut after, sigma);
        Self::rebuilt(after, profile)
    }

    /// **Curvier**: the stroke bowed further from the straight line between
    /// its ends — every point moved `amount` more of the way it already is
    /// from that line (`0.4` is 40 % further), so a gentle arc becomes a
    /// rounder one and an S deepens both its turns. The ends stay where they
    /// were drawn, and a straight stroke stays straight: there is no bend in
    /// it to grow. The opposite of [`Self::straightened`].
    ///
    /// The hand's wobble is evened out a little first, so it is the bend that
    /// grows and not the jitter.
    ///
    /// A stroke that comes back on itself — a loop, a circle — has no line
    /// between its ends to bow away from, and comes back unchanged.
    pub fn curvier(&self, amount: f64) -> (Self, BezPath) {
        let (before, profile) = self.laid();
        let points: Vec<Point> = before.iter().map(|s| s.point).collect();
        let calm = gaussian_along(&points, reshape_scale(self.profile.width, &points) * 0.5);
        let Some(bent) = bend_from_chord(&calm, amount.max(0.0)) else {
            return Self::rebuilt(self.samples.clone(), self.profile);
        };
        Self::rebuilt(moved_samples(&before, &bent), profile)
    }

    /// **Straighter**, by `strength` (`0`–`1`): the wobble between the
    /// stroke's corners pulled part of the way onto straight runs — see
    /// [`straighten_points`]. **Every press goes further**, as Animate's
    /// Straighten does, until the runs are straight; the width along them is
    /// kept as drawn.
    pub fn straightened(&self, strength: f64) -> (Self, BezPath) {
        let (before, profile) = self.laid();
        let points: Vec<Point> = before.iter().map(|s| s.point).collect();
        let (size, pull) = straighten_step(reshape_scale(self.profile.width, &points), strength);
        Self::rebuilt(moved_samples(&before, &straighten_points(&points, size, pull)), profile)
    }

    /// The stroke following `path` instead — a recognised circle or line, say
    /// — drawn at an even pace over the time the original took.
    pub fn retraced(&self, path: &BezPath) -> (Self, BezPath) {
        let mut points = Vec::new();
        kurbo::flatten(path.iter(), 0.25, |el| match el {
            kurbo::PathEl::MoveTo(p) | kurbo::PathEl::LineTo(p) => points.push(p),
            _ => {}
        });
        let (t0, t1) = (
            self.samples.first().map_or(0.0, |s| s.time),
            self.samples.last().map_or(0.0, |s| s.time),
        );
        let pressure = if self.samples.is_empty() {
            1.0
        } else {
            self.samples.iter().map(|s| s.pressure).sum::<f64>() / self.samples.len() as f64
        };
        let n = points.len().max(2) - 1;
        let samples: Vec<StrokeSample> = points
            .iter()
            .enumerate()
            .map(|(i, p)| StrokeSample {
                point: *p,
                pressure,
                time: t0 + (t1 - t0) * i as f64 / n as f64,
            })
            .collect();
        let step = (self.profile.width * 0.5).clamp(1.5, 12.0);
        Self::rebuilt(resample_samples(&samples, step), self.laid().1)
    }

    /// The same stroke `width` across at full pressure.
    pub fn with_width(&self, width: f64) -> (Self, BezPath) {
        let profile = BrushProfile {
            width: width.max(0.1),
            ..self.profile
        };
        Self::rebuilt(self.samples.clone(), profile)
    }

    /// The same samples under another profile — smoothing, taper, tip.
    pub fn with_profile(&self, profile: BrushProfile) -> (Self, BezPath) {
        Self::rebuilt(self.samples.clone(), profile)
    }

    /// The centreline the stroke is built along, for hit-testing and display.
    pub fn centreline(&self) -> BezPath {
        centreline(&condition(
            &self.samples,
            self.profile.conditioning(),
            &BrushBudget::default(),
        ))
    }
}

/// Distance along `points` to each of them, the first at `0`.
pub(crate) fn arc_lengths(points: &[Point]) -> Vec<f64> {
    let mut total = 0.0;
    let mut out = Vec::with_capacity(points.len());
    for (i, p) in points.iter().enumerate() {
        if i > 0 {
            total += (*p - points[i - 1]).hypot();
        }
        out.push(total);
    }
    out
}

/// How long a wobble is, on a line `points` drawn `width` wide, for one
/// press at middle strength to even it out: the width, or a fortieth of the
/// length for a long thin line, whichever is more. A fixed size would be
/// nothing on a long sweep and everything on a short flick.
pub(crate) fn reshape_scale(width: f64, points: &[Point]) -> f64 {
    let length = arc_lengths(points).last().copied().unwrap_or(0.0);
    width.max(length / 40.0).clamp(1.0, 60.0)
}

/// **One press of Smooth at `strength`**: how far along the line each point
/// is averaged over. Pressing twice is one press `√2` as far, so each press
/// reaches bumps a size bigger than the last.
pub(crate) fn smooth_sigma(scale: f64, strength: f64) -> f64 {
    scale * (0.4 + 2.0 * strength.clamp(0.0, 1.0))
}

/// **One press of Straighten at `strength`**: how big a bump is wobble to be
/// taken out rather than a corner of the drawing, and how much of the way to
/// straight one press goes: at middle strength a shaky line is a straight one
/// in a press, as in Animate.
pub(crate) fn straighten_step(scale: f64, strength: f64) -> (f64, f64) {
    let strength = strength.clamp(0.0, 1.0);
    (scale * (0.5 + strength), (0.6 + 0.6 * strength).min(1.0))
}

/// **A Gaussian along the line**, `sigma` long, measured in distance rather
/// than in samples, so a stroke sampled densely and one sampled sparsely are
/// smoothed alike.
///
/// The ends are held. Past each end the line is mirrored *through* it — a
/// point reflection, not a mirror image — so an end is its own average, the
/// direction the line was heading in carries on, and the last stretch is
/// evened out like the rest instead of being left as drawn.
pub fn gaussian_along(points: &[Point], sigma: f64) -> Vec<Point> {
    let values: Vec<Vec2> = points.iter().map(|p| p.to_vec2()).collect();
    gaussian_at(&values, &arc_lengths(points), sigma)
        .into_iter()
        .map(Vec2::to_point)
        .collect()
}

/// [`gaussian_along`] for any values laid out at the distances `at` — the
/// offsets of a stroke's edges from its middle, say. The ends are held the
/// same way, so a taper that comes to a point still does.
pub(crate) fn gaussian_at(values: &[Vec2], at: &[f64], sigma: f64) -> Vec<Vec2> {
    let n = values.len().min(at.len());
    if n < 3 || !(sigma > 0.0) {
        return values.to_vec();
    }
    let s = &at[..n];
    let total = s[n - 1] - s[0];
    if !(total > 0.0) {
        return values.to_vec();
    }
    // Each value stands for half the gap on either side of it, which is what
    // keeps an unevenly spaced line from leaning towards its dense parts.
    let share: Vec<f64> = (0..n)
        .map(|i| {
            let before = if i > 0 { s[i] - s[i - 1] } else { 0.0 };
            let after = if i + 1 < n { s[i + 1] - s[i] } else { 0.0 };
            0.5 * (before + after)
        })
        .collect();
    let (first, last) = (values[0], values[n - 1]);
    let (s0, s1) = (s[0], s[n - 1]);
    let reach = 3.0 * sigma;
    let mut out = values[..n].to_vec();
    for i in 1..n - 1 {
        let mut sum = Vec2::ZERO;
        let mut weight = 0.0;
        let mut take = |pos: f64, v: Vec2, share: f64| {
            let d = pos - s[i];
            if d.abs() <= reach {
                let w = (-(d * d) / (2.0 * sigma * sigma)).exp() * share;
                sum += v * w;
                weight += w;
            }
        };
        let lo = s.partition_point(|&x| x < s[i] - reach);
        let hi = s.partition_point(|&x| x <= s[i] + reach);
        for j in lo..hi {
            take(s[j], values[j], share[j]);
        }
        // The stretch mirrored through the start, at 2·s0 − s[j], and through
        // the end, at 2·s1 − s[j]. The ends themselves are not mirrored: they
        // are already counted, and counting them twice would pin them harder.
        for j in 1..s.partition_point(|&x| x <= 2.0 * s0 - s[i] + reach) {
            take(2.0 * s0 - s[j], first * 2.0 - values[j], share[j]);
        }
        for j in s.partition_point(|&x| x < 2.0 * s1 - s[i] - reach)..n - 1 {
            take(2.0 * s1 - s[j], last * 2.0 - values[j], share[j]);
        }
        if weight > 0.0 {
            out[i] = sum / weight;
        }
    }
    out
}

/// [`gaussian_along`] **that keeps the bends**: what one pass took off is
/// evened out as well and given back, so wobble goes and the line stays as
/// tall as it was drawn, as under Animate's Smooth, press after press. A plain
/// average flattens every bend a little more each time.
pub fn smooth_along(points: &[Point], sigma: f64) -> Vec<Point> {
    let once = gaussian_along(points, sigma);
    let lost: Vec<Vec2> = points.iter().zip(&once).map(|(p, o)| *p - *o).collect();
    let back = gaussian_at(&lost, &arc_lengths(points), sigma);
    once.iter().zip(back).map(|(o, b)| *o + b).collect()
}

/// **A Gaussian round a closed outline**, `sigma` long: [`gaussian_along`]
/// for a ring, which has no ends to hold. An outline shrinks a little under
/// it, as a fill does under Animate's Smooth.
pub fn gaussian_ring(points: &[Point], sigma: f64) -> Vec<Point> {
    let n = points.len();
    if n < 4 || !(sigma > 0.0) {
        return points.to_vec();
    }
    let gaps: Vec<f64> = (0..n).map(|i| (points[(i + 1) % n] - points[i]).hypot()).collect();
    let perimeter: f64 = gaps.iter().sum();
    if !(perimeter > 0.0) {
        return points.to_vec();
    }
    let reach = (3.0 * sigma).min(perimeter / 2.0);
    let share = |i: usize| 0.5 * (gaps[(i + n - 1) % n] + gaps[i]);
    let weigh = |d: f64| (-(d * d) / (2.0 * sigma * sigma)).exp();
    (0..n)
        .map(|i| {
            let mut sum = points[i].to_vec2() * share(i);
            let mut weight = share(i);
            for forward in [true, false] {
                let (mut j, mut d) = (i, 0.0);
                for _ in 0..n / 2 {
                    d += if forward { gaps[j] } else { gaps[(j + n - 1) % n] };
                    j = if forward { (j + 1) % n } else { (j + n - 1) % n };
                    if d > reach {
                        break;
                    }
                    let w = weigh(d) * share(j);
                    sum += points[j].to_vec2() * w;
                    weight += w;
                }
            }
            (sum / weight).to_point()
        })
        .collect()
}

/// **Straighten a line part of the way**, as Animate does (measured in
/// Animate 2024, 2026-12-25): its corners are found with Douglas–Peucker at
/// `size`, and the runs between them that were meant to be straight — that
/// stray from their chord by little for their length — are moved `pull`
/// (`0`–`1`) of the way onto it. **A curve stays a curve**: a run with a bend
/// in it only has its wobble evened out. Pressed again it goes further. The
/// ends stay put, and so do the corners a straight run ends at.
pub fn straighten_points(points: &[Point], size: f64, pull: f64) -> Vec<Point> {
    let n = points.len();
    if n < 3 || !(size > 0.0) {
        return points.to_vec();
    }
    let keep = douglas_peucker_open(points, size);
    let s = arc_lengths(points);
    let pull = pull.clamp(0.0, 1.0);
    let calm = smooth_along(points, size * 0.4 * pull);
    let mut out = calm.clone();
    let mut a = 0;
    for b in 1..n {
        if !keep[b] {
            continue;
        }
        let (from, to) = (points[a], points[b]);
        let chord = (to - from).hypot();
        let strays = calm[a..=b]
            .iter()
            .map(|p| if chord > 1e-9 { ((to - from).cross(*p - from) / chord).abs() } else { f64::INFINITY })
            .fold(0.0, f64::max);
        // All of it under a fortieth of the length, none over a sixteenth.
        let straight = ((0.0625 - strays / chord.max(1e-9)) / 0.0375).clamp(0.0, 1.0);
        if straight > 0.0 {
            let span = s[b] - s[a];
            for i in a..=b {
                let f = if span > 0.0 { (s[i] - s[a]) / span } else { 0.5 };
                // A corner two straight runs share is where it was drawn.
                let near = ((s[i] - s[a]).min(s[b] - s[i]) / (size * 1.5)).clamp(0.0, 1.0);
                let onto = pull * straight * if a == 0 && b == n - 1 { 1.0 } else { near.max(straight) };
                let aim = from.lerp(to, f);
                if i > a || a == 0 || onto > 0.5 {
                    out[i] = calm[i].lerp(aim, onto);
                }
            }
        }
        a = b;
    }
    out[0] = points[0];
    out[n - 1] = points[n - 1];
    out
}

/// Which of `points` Douglas–Peucker keeps at `tolerance`, the ends always.
fn douglas_peucker_open(points: &[Point], tolerance: f64) -> Vec<bool> {
    let n = points.len();
    let mut keep = vec![false; n];
    if n == 0 {
        return keep;
    }
    keep[0] = true;
    keep[n - 1] = true;
    let mut stack = vec![(0usize, n - 1)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let (pa, pb) = (points[a], points[b]);
        let chord = pb - pa;
        let length = chord.hypot();
        let mut worst = (0.0, a);
        for (i, p) in points.iter().enumerate().take(b).skip(a + 1) {
            let d = if length > 1e-12 {
                (chord.cross(*p - pa) / length).abs()
            } else {
                (*p - pa).hypot()
            };
            if d > worst.0 {
                worst = (d, i);
            }
        }
        if worst.0 > tolerance {
            keep[worst.1] = true;
            stack.push((a, worst.1));
            stack.push((worst.1, b));
        }
    }
    keep
}

/// **The width evened out too**, over `sigma` of the stroke: the pressure,
/// and the pace each stretch was drawn at, which is what a fluid brush's
/// width follows. A hand that sped up and slowed down left the stroke
/// swelling and thinning; this is what smooths the edges, not only the line.
fn even_out_width(samples: &mut [StrokeSample], sigma: f64) {
    let n = samples.len();
    if n < 3 {
        return;
    }
    let points: Vec<Point> = samples.iter().map(|s| s.point).collect();
    let at = arc_lengths(&points);
    let pressure: Vec<Vec2> = samples.iter().map(|s| Vec2::new(s.pressure, 0.0)).collect();
    for (s, p) in samples.iter_mut().zip(gaussian_at(&pressure, &at, sigma)) {
        s.pressure = p.x.clamp(0.0, 1.0);
    }
    // Seconds per unit of length, one for each stretch, at its middle. A
    // stretch with no length has no pace and keeps its own time.
    let mut middles = Vec::with_capacity(n - 1);
    let mut paces = Vec::with_capacity(n - 1);
    for i in 1..n {
        let length = at[i] - at[i - 1];
        if length > 1e-9 {
            middles.push(0.5 * (at[i] + at[i - 1]));
            paces.push(Vec2::new((samples[i].time - samples[i - 1].time) / length, 0.0));
        }
    }
    if paces.len() < 3 {
        return;
    }
    let even = gaussian_at(&paces, &middles, sigma);
    let mut k = 0;
    let mut time = samples[0].time;
    for i in 1..n {
        let length = at[i] - at[i - 1];
        let dt = if length > 1e-9 {
            let pace = even[k].x.max(0.0);
            k += 1;
            pace * length
        } else {
            samples[i].time - samples[i - 1].time
        };
        time += dt;
        samples[i].time = time;
    }
}

/// **Bow a line further from the chord between its ends**: each point moved
/// `amount` more of the way it already is from where the chord would put it
/// at the same fraction of the length. `None` for a line that comes back on
/// itself, which has no chord worth bowing away from — growing one would
/// only swell the loop.
pub fn bend_from_chord(points: &[Point], amount: f64) -> Option<Vec<Point>> {
    let s = arc_lengths(points);
    let total = *s.last()?;
    let (start, end) = (*points.first()?, *points.last()?);
    if points.len() < 3 || total <= 0.0 || (end - start).hypot() < total * 0.15 {
        return None;
    }
    Some(
        points
            .iter()
            .zip(&s)
            .map(|(p, at)| {
                let on_chord = start.lerp(end, at / total);
                *p + (*p - on_chord) * amount
            })
            .collect(),
    )
}

/// `before` moved to `points`, **each piece still crossed at the speed it was
/// drawn at**. The width of a fluid stroke answers to speed, and moved points
/// with their old times would be a stroke that thickens wherever it got
/// shorter and thins wherever it got longer — smoothing that also re-weighs
/// the line.
fn moved_samples(before: &[StrokeSample], points: &[Point]) -> Vec<StrokeSample> {
    let mut out = before.to_vec();
    for i in 0..out.len().min(points.len()) {
        out[i].point = points[i];
        if i > 0 {
            let dt = before[i].time - before[i - 1].time;
            let was = (before[i].point - before[i - 1].point).hypot();
            let now = (points[i] - points[i - 1]).hypot();
            let dt = if was > 1e-9 { dt * now / was } else { dt };
            out[i].time = out[i - 1].time + dt;
        }
    }
    out
}

/// Samples laid every `step` along the polyline through `samples`, with
/// pressure and time carried linearly between the originals.
pub fn resample_samples(samples: &[StrokeSample], step: f64) -> Vec<StrokeSample> {
    if samples.len() < 2 || step <= 0.0 {
        return samples.to_vec();
    }
    let mut out = vec![samples[0]];
    for pair in samples.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let length = (b.point - a.point).hypot();
        let pieces = (length / step).ceil().max(1.0) as usize;
        for k in 1..=pieces {
            let t = k as f64 / pieces as f64;
            out.push(StrokeSample {
                point: a.point.lerp(b.point, t),
                pressure: a.pressure + (b.pressure - a.pressure) * t,
                time: a.time + (b.time - a.time) * t,
            });
        }
    }
    out
}

/// A cheap identity for a path's exact geometry: equal paths give equal
/// fingerprints, and any edit to an element almost certainly changes it.
pub fn path_fingerprint(path: &BezPath) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for el in path.elements() {
        let points: &[Point] = match el {
            kurbo::PathEl::MoveTo(p) => {
                0u8.hash(&mut h);
                std::slice::from_ref(p)
            }
            kurbo::PathEl::LineTo(p) => {
                1u8.hash(&mut h);
                std::slice::from_ref(p)
            }
            kurbo::PathEl::QuadTo(a, b) => {
                2u8.hash(&mut h);
                a.x.to_bits().hash(&mut h);
                a.y.to_bits().hash(&mut h);
                std::slice::from_ref(b)
            }
            kurbo::PathEl::CurveTo(a, b, c) => {
                3u8.hash(&mut h);
                for q in [a, b] {
                    q.x.to_bits().hash(&mut h);
                    q.y.to_bits().hash(&mut h);
                }
                std::slice::from_ref(c)
            }
            kurbo::PathEl::ClosePath => {
                4u8.hash(&mut h);
                &[]
            }
        };
        for p in points {
            p.x.to_bits().hash(&mut h);
            p.y.to_bits().hash(&mut h);
        }
    }
    h.finish()
}

/// **Drop samples the stroke's shape does not need** — Douglas–Peucker on the
/// sample points, keeping each survivor's pressure and time so the width it
/// rebuilds with still answers to how the stroke was drawn.
pub fn simplify_samples(samples: &[StrokeSample], tolerance: f64) -> Vec<StrokeSample> {
    if samples.len() < 3 || tolerance <= 0.0 {
        return samples.to_vec();
    }
    let mut keep = vec![false; samples.len()];
    keep[0] = true;
    keep[samples.len() - 1] = true;
    let mut stack = vec![(0usize, samples.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let (pa, pb) = (samples[a].point, samples[b].point);
        let chord = pb - pa;
        let length = chord.hypot();
        let mut worst = (0.0, a);
        for (i, s) in samples.iter().enumerate().take(b).skip(a + 1) {
            let d = if length > 1e-12 {
                (chord.cross(s.point - pa) / length).abs()
            } else {
                (s.point - pa).hypot()
            };
            if d > worst.0 {
                worst = (d, i);
            }
        }
        if worst.0 > tolerance {
            keep[worst.1] = true;
            stack.push((a, worst.1));
            stack.push((worst.1, b));
        }
    }
    samples
        .iter()
        .zip(keep)
        .filter_map(|(s, k)| k.then_some(*s))
        .collect()
}

// ---------------------------------------------------------------------------
// Conditioning
// ---------------------------------------------------------------------------

/// How a stroke's raw samples are cleaned up before anything is built from
/// them.
///
/// Two dials, and they are **not** the same dial twice.
///
/// [`Self::smoothing`] is a symmetric filter over the finished run: it pulls
/// each sample towards the line between its neighbours. It cannot lag, because
/// it can see both sides, and it evens out a shaky line without changing where
/// that line went.
///
/// [`Self::stabiliser`] is what a heavy hand-rest does: the hand's shake never
/// reaches the paper, and every movement bigger than a shake does. For a stroke
/// drawn by hand ([`Self::unit`] set) see [`steady`]; for the older per-sample
/// filter, which drags the ink along behind the pointer, [`stabilise`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Conditioning {
    /// `0.0` follows the samples exactly; `1.0` smooths hard.
    pub smoothing: f64,
    /// `0.0` is off; higher takes out a bigger shake.
    pub stabiliser: f64,
    /// **Has the pointer lifted?** Only a finished stroke has the stretch from
    /// its stabilised ink to the pointer added — see [`stabilise`]. While the stroke
    /// is still being drawn the ink stays behind the pen, so what is already
    /// on the paper does not crawl back towards the jitter on every move.
    pub finished: bool,
    /// **The size of a screen pixel in the stroke's own units**, for a stroke
    /// drawn by hand: both dials then work along the path in pixels
    /// ([`steady`]), the same at every zoom, pen speed and event rate. `0.0`
    /// is the older per-sample filter, kept for strokes already drawn.
    pub unit: f64,
}

impl Default for Conditioning {
    fn default() -> Self {
        Self {
            smoothing: 0.5,
            stabiliser: 0.0,
            finished: true,
            unit: 0.0,
        }
    }
}

impl Conditioning {
    /// Smoothing alone, with no stabiliser — what every caller that has no
    /// opinion about lag wants.
    pub fn smoothing(smoothing: f64) -> Self {
        Self {
            smoothing,
            stabiliser: 0.0,
            finished: true,
            unit: 0.0,
        }
    }
}

/// Steady, decimate and smooth raw pointer samples.
///
/// Three jobs, in this order for a reason.
///
/// The stabiliser runs **first**, on the raw stream, because it is a filter
/// over *time* and wants every sample the device reported: run after
/// decimation it would be pulling against a signal that had already been
/// thinned, and its lag would depend on how fast the stroke was drawn.
///
/// Decimation comes next, because a pointer reporting at 1000 Hz produces runs
/// of near-identical samples whose tangents are numerical noise; smoothing
/// that noise averages it into the result instead of removing it.
///
/// Smoothing comes last, once the samples are spaced and there is real motion
/// to work on.
pub fn condition(
    samples: &[StrokeSample],
    how: Conditioning,
    budget: &BrushBudget,
) -> Vec<StrokeSample> {
    if how.unit > 0.0 {
        return steady(samples, how, budget);
    }
    let steadied = stabilise_live(samples, how.stabiliser, how.finished);
    let decimated = decimate(&steadied, budget);
    smooth_samples(&decimated, how.smoothing)
}

/// How far along the line, in screen pixels, Smoothing at full evens it out
/// (one sigma), and how much further the Stabiliser at full looks to tell the
/// hand's shake from the line.
const SMOOTH_PX: f64 = 8.0;
const STEADY_PX: f64 = 8.0;
/// The biggest shake, in screen pixels either way, that the Stabiliser at full
/// takes out whole. Twice this is drawn on purpose and left alone.
const SHAKE_PX: f64 = 1.8;
/// How far either side of a point, in sigmas, a movement drawn on purpose keeps
/// the Stabiliser off.
const NEARBY: f64 = 1.5;
/// How many sigmas either side of a point count towards it.
const REACH: f64 = 2.5;
/// How fast the averaging builds up behind the pen. Measured with a hand that
/// shakes by 2.8 px: 10 px and more behind the pen the ink still settles by
/// 0.4 px (typical) at 0.4, by 0.2 at 0.6 to 2.0; higher only cuts bends.
const SETTLE: f64 = 0.88;

/// **Even out a stroke drawn by hand**, along its path and in screen pixels
/// (user 2026-12-25: "the paint brush is very jittery; make it very smooth and
/// easy to draw").
///
/// The filters this replaces worked per sample. Zoomed in, a wobble was many
/// samples long and passed through; at a low frame rate a fast stroke was a
/// few samples long and had its corners cut; and what the stabiliser did
/// depended on how often the pen happened to report.
///
/// - The reported points are joined by a curve, not by straight lines, so a
///   fast stroke is round between them.
/// - Each point of ink is the average of the path either side of it. Looking
///   both ways keeps the ink *on* the path; a filter that only looks back cuts
///   every bend.
/// - **The ink is under the pen at every moment** (user 2026-12-25: "make sure
///   the brush feels very, very responsive"). It is averaged less and less
///   towards the pen, so the last stretch settles by a pixel or so as the pen
///   goes on and nothing behind that moves.
///   Lifting the pen changes nothing.
/// - Near the start less is averaged too: a stroke as short as an eyelash
///   keeps its shape and starts under the pen.
/// - **The two dials do two things** (user 2026-12-25: "the stabiliser is not
///   allowing me to draw small zig zag lines; that is smoothing's job; it shall
///   work exactly like Animate"). Smoothing rounds the line, corners and all.
///   The Stabiliser is Animate's, which avoids "minor fluctuations": a shake of
///   a pixel or two is averaged away, and wherever the pen moved further than
///   that ([`SHAKE_PX`]) the line is left as Smoothing has it.
fn steady(samples: &[StrokeSample], how: Conditioning, budget: &BrushBudget) -> Vec<StrokeSample> {
    let unit = how.unit;
    let (smoothing, stabiliser) = (how.smoothing.clamp(0.0, 1.0), how.stabiliser.clamp(0.0, 1.0));
    let light = SMOOTH_PX * smoothing * unit;
    let steadied = STEADY_PX * stabiliser.sqrt() * unit;
    let heavy = light.hypot(steadied);
    let spacing = BrushBudget { min_spacing: budget.min_spacing.min(unit * 0.5), ..*budget };
    if samples.len() < 2 || heavy < unit * 0.1 {
        return decimate(samples, &spacing);
    }
    let path = Drawn::new(samples, unit * 0.5);
    if path.points.len() < 2 {
        return vec![samples[0]];
    }
    // The path about `s`, averaged as far as `most` allows there; and the same
    // true to the bends longer than that stretch, what the average takes off
    // them put back (twice a Gaussian less the Gaussian of it).
    let average = |s: f64, most: f64| -> (StrokeSample, Point) {
        let sigma = most.min(unit + s * 0.3).min(unit + (path.length - s) * SETTLE);
        if sigma < unit * 0.1 {
            let at = path.at(s);
            return (at, at.point);
        }
        let reach = sigma * REACH * std::f64::consts::SQRT_2;
        let taps = (reach / unit.min(sigma * 0.25)).ceil().max(1.0) as i32;
        let (mut point, mut bent, mut across) = (Vec2::ZERO, Vec2::ZERO, 0.0);
        let (mut pressure, mut time, mut weight) = (0.0, 0.0, 0.0);
        for k in -taps..=taps {
            let d = reach * f64::from(k) / f64::from(taps);
            let w = (-(d * d) / (2.0 * sigma * sigma)).exp();
            let at = path.at(s + d);
            let bends = 2.0 * w - w.sqrt() * std::f64::consts::FRAC_1_SQRT_2;
            point += at.point.to_vec2() * w;
            bent += at.point.to_vec2() * bends;
            across += bends;
            pressure += at.pressure * w;
            time += at.time * w;
            weight += w;
        }
        let even = StrokeSample { point: (point / weight).to_point(), pressure: pressure / weight, time: time / weight };
        (even, (bent / across).to_point())
    };
    let mut out = Vec::with_capacity((path.length / unit) as usize + 2);
    let step = 1.5 * unit;
    let mut s = 0.0;
    while s <= path.length {
        out.push(average(s, light).0);
        // A scribble without end gets coarser rather than slower.
        s += if out.len() < budget.max_samples { step } else { step * 8.0 };
    }
    if stabiliser > 0.0 {
        // As Smoothing alone has it, then steadied over longer and longer
        // stretches wherever that moves it by no more than a shake: the sides
        // of a zig-zag come out clean and its corners stay.
        let plain: Vec<Point> = out.iter().map(|o| o.point).collect();
        let about = |i: usize, by: usize| i.saturating_sub(by)..(i + by + 1).min(plain.len());
        for (part, much) in [(0.25, 0.4), (0.5, 0.5), (1.0, 1.0)] {
            let shake = SHAKE_PX * much * stabiliser.sqrt() * unit;
            let sigma = light.hypot(steadied * part);
            let mut s = 0.0;
            let mut steadier = Vec::with_capacity(plain.len());
            for i in 0..plain.len() {
                steadier.push(average(s, sigma));
                s += if i + 1 < budget.max_samples { step } else { step * 8.0 };
            }
            let moved: Vec<f64> = steadier.iter().zip(&plain).map(|((even, _), p)| (even.point - *p).hypot()).collect();
            let near = (NEARBY * sigma / step).ceil() as usize;
            let shaky: Vec<f64> = (0..plain.len())
                .map(|i| {
                    let most = moved[about(i, near)].iter().copied().fold(0.0, f64::max);
                    let t = ((most - shake) / shake).clamp(0.0, 1.0);
                    1.0 - t * t * (3.0 - 2.0 * t)
                })
                .collect();
            for (i, (even, bent)) in steadier.into_iter().enumerate() {
                // Eased in and out along the line, so it never steps.
                let nearby = &shaky[about(i, near / 2)];
                let much = nearby.iter().sum::<f64>() / nearby.len() as f64;
                out[i] = StrokeSample { point: out[i].point.lerp(bent, much), ..even };
            }
        }
    }
    // Held in place exactly, not to the last rounding of an average.
    out[0].point = samples[0].point;
    // Where the pointer is, exactly.
    let end = path.at(path.length);
    if out.len() > 1 && out.last().is_some_and(|last| (last.point - end.point).hypot() < unit * 0.5) {
        out.pop();
    }
    out.push(end);
    out
}

/// The path a hand drew: a curve through the reported points, laid out in
/// steps of equal length so any distance along it is found at once.
struct Drawn {
    points: Vec<StrokeSample>,
    step: f64,
    length: f64,
    /// Where the stroke ends, short of a whole step.
    end: StrokeSample,
}

impl Drawn {
    fn new(samples: &[StrokeSample], step: f64) -> Self {
        let mut raw: Vec<StrokeSample> = Vec::with_capacity(samples.len());
        for s in samples {
            if raw.last().is_none_or(|last| (s.point - last.point).hypot() > step * 1e-3) {
                raw.push(*s);
            }
        }
        let n = raw.len();
        let mut points = vec![raw[0]];
        let mut last = raw[0];
        let mut carried = 0.0;
        for i in 0..n.saturating_sub(1) {
            let (a, b) = (raw[i], raw[i + 1]);
            let before = if i > 0 { raw[i - 1].point } else { a.point + (a.point - b.point) };
            let after = if i + 2 < n { raw[i + 2].point } else { b.point + (b.point - a.point) };
            let pieces = ((b.point - a.point).hypot() / step).ceil().clamp(1.0, 2000.0) as usize;
            for k in 1..=pieces {
                let t = k as f64 / pieces as f64;
                let next = StrokeSample {
                    point: between(before, a.point, b.point, after, t),
                    pressure: a.pressure + (b.pressure - a.pressure) * t,
                    time: a.time + (b.time - a.time) * t,
                };
                let length = (next.point - last.point).hypot();
                let mut along = step - carried;
                while along <= length {
                    points.push(mix(last, next, along / length));
                    along += step;
                }
                carried = length - (along - step);
                last = next;
            }
        }
        let whole = (points.len() - 1) as f64 * step;
        Self { points, step, length: whole + carried, end: last }
    }

    /// The path `s` along it. Past an end it carries on as it was going: the
    /// path turned about that end, which is what holds the ends in place.
    fn at(&self, s: f64) -> StrokeSample {
        let about = |end: StrokeSample, s: f64| {
            let p = self.inside(s);
            StrokeSample {
                point: end.point + (end.point - p.point),
                pressure: p.pressure,
                time: 2.0 * end.time - p.time,
            }
        };
        if s < 0.0 {
            about(self.points[0], -s)
        } else if s > self.length {
            about(self.inside(self.length), 2.0 * self.length - s)
        } else {
            self.inside(s)
        }
    }

    fn inside(&self, s: f64) -> StrokeSample {
        let s = s.clamp(0.0, self.length);
        let i = ((s / self.step) as usize).min(self.points.len() - 1);
        let from = i as f64 * self.step;
        let (next, gap) = match self.points.get(i + 1) {
            Some(p) => (*p, self.step),
            None => (self.end, self.length - from),
        };
        if gap > 1e-12 { mix(self.points[i], next, ((s - from) / gap).clamp(0.0, 1.0)) } else { self.points[i] }
    }
}

fn mix(a: StrokeSample, b: StrokeSample, t: f64) -> StrokeSample {
    StrokeSample {
        point: a.point.lerp(b.point, t),
        pressure: a.pressure + (b.pressure - a.pressure) * t,
        time: a.time + (b.time - a.time) * t,
    }
}

/// The curve from `b` to `c`, coming from `a` and going on to `d`: a
/// centripetal Catmull-Rom, which never loops or overshoots between points
/// that are unevenly spaced.
fn between(a: Point, b: Point, c: Point, d: Point, t: f64) -> Point {
    let gap = |p: Point, q: Point| (q - p).hypot().sqrt().max(1e-6);
    let (ab, bc, cd) = (gap(a, b), gap(b, c), gap(c, d));
    let into = (b - a) / ab - (c - a) / (ab + bc) + (c - b) / bc;
    let out = (c - b) / bc - (d - b) / (bc + cd) + (d - c) / cd;
    let (m1, m2) = (into * bc, out * bc);
    let (t2, t3) = (t * t, t * t * t);
    b + (c - b) * (3.0 * t2 - 2.0 * t3) + m1 * (t3 - 2.0 * t2 + t) + m2 * (t3 - t2)
}

/// **Drag the ink along behind the pointer.**
///
/// Each sample is pulled from the previous *stabilised* position towards the
/// one the device reported, rather than jumping to it. That is a one-pole
/// filter, and it is what every drawing application calls a stabiliser: the
/// hand's jitter is a fast wiggle, the stroke is a slow sweep, and lagging
/// behind removes the first while following the second.
///
/// # It only ever looks backwards
///
/// A stabilised sample depends on the samples before it and on nothing after,
/// which is what makes it usable live: as the stroke grows, everything already
/// drawn stays exactly where it was and only the new end moves. A filter that
/// looked ahead would redraw the whole stroke on every pointer move, and the
/// line would crawl about under the hand.
///
/// # Catching up
///
/// Lag means the ink is behind the pointer when the button comes up, so a
/// stabilised stroke would stop short of where it was released — by more the
/// heavier the setting. The stretch still missing is therefore **added** when
/// the pointer lifts ([`catch_up`]), so the ink arrives exactly where the
/// pointer let go. What was already drawn is not touched: the catch-up used to
/// bend the last quarter of the stroke onto the raw samples instead, and the
/// line changed shape as the pen came up (user 2026-12-24).
pub fn stabilise(samples: &[StrokeSample], strength: f64) -> Vec<StrokeSample> {
    stabilise_live(samples, strength, true)
}

/// [`stabilise`], for a stroke that may still be in progress.
///
/// With `finished` false the catch-up is left out: ink would otherwise reach for
/// the raw pointer on every move and be taken back by the next one, so the end
/// of a live stroke wriggled with exactly the jitter the stabiliser exists to
/// hide. The catch-up belongs to the moment the pen lifts.
pub fn stabilise_live(samples: &[StrokeSample], strength: f64, finished: bool) -> Vec<StrokeSample> {
    let strength = strength.clamp(0.0, 1.0);
    if strength <= 0.0 || samples.len() < 3 {
        return samples.to_vec();
    }

    // How far towards the pointer each step travels. Never zero, or the ink
    // would never move at all; 0.08 at full strength is heavy and still
    // plainly following.
    let follow = (1.0 - strength).max(0.08);

    let mut out = samples.to_vec();
    let mut position = samples[0].point.to_vec2();
    for i in 1..samples.len() {
        position = position.lerp(samples[i].point.to_vec2(), follow);
        out[i].point = position.to_point();
    }
    if !finished {
        return out;
    }

    catch_up(&mut out, samples);
    out
}

/// **Add the ink from where the stabiliser had got to, to the pointer.** One
/// curve that leaves the way the ink was going and arrives at the pointer,
/// drawn at the pace of the stroke's last stretch, so a width that answers to
/// speed carries straight on. See [`stabilise`].
fn catch_up(ink: &mut Vec<StrokeSample>, samples: &[StrokeSample]) {
    let (Some(&from), Some(&to)) = (ink.last(), samples.last()) else {
        return;
    };
    let gap = to.point - from.point;
    let reach = gap.hypot();
    if reach < 1e-9 {
        return;
    }

    // The last stretch drawn: which way the ink was heading, and how fast.
    let back = ink[ink.len().saturating_sub(12)..].to_vec();
    let travelled: f64 = back.windows(2).map(|w| (w[1].point - w[0].point).hypot()).sum();
    let took = from.time - back[0].time;
    let heading = from.point - ink[ink.len().saturating_sub(4)].point;
    let heading = if heading.hypot() > 1e-9 { heading / heading.hypot() } else { gap / reach };

    let steps = ((back.len() - 1) as f64 * reach / travelled.max(1e-9)).ceil().clamp(4.0, 32.0) as usize;
    // At the stroke's own pace, and never so slowly that the added stretch
    // reads as a hand that stopped there and let the paint pool.
    let seconds = if travelled > 1e-9 && took > 0.0 { (reach * took / travelled).min(0.25) } else { 0.1 };

    for k in 1..=steps {
        let t = k as f64 / steps as f64;
        let (t2, t3) = (t * t, t * t * t);
        // Hermite: out along the ink's own heading, in along the straight way
        // to the pointer.
        let at = from.point + gap * (3.0 * t2 - 2.0 * t3) + heading * (reach * (t3 - 2.0 * t2 + t)) + gap * (t3 - t2);
        ink.push(StrokeSample {
            point: if k == steps { to.point } else { at },
            pressure: to.pressure,
            time: from.time + seconds * t,
        });
    }
}

/// Drop samples that are too close to the one before to carry information.
///
/// The last sample is always kept: it is where the user let go, and a stroke
/// that stops short of the pointer feels broken.
pub fn decimate(samples: &[StrokeSample], budget: &BrushBudget) -> Vec<StrokeSample> {
    if samples.len() < 2 {
        return samples.to_vec();
    }

    let mut out = Vec::with_capacity(samples.len().min(budget.max_samples));
    out.push(samples[0]);

    for sample in &samples[1..] {
        let last = out.last().expect("just pushed");
        if (sample.point - last.point).hypot() >= budget.min_spacing {
            out.push(*sample);
        }
        if out.len() >= budget.max_samples {
            break;
        }
    }

    // Keep the true end point, replacing the last kept sample if it is a
    // near-duplicate rather than appending a zero-length segment.
    let final_sample = *samples.last().expect("checked non-empty");
    match out.last() {
        Some(last) if (final_sample.point - last.point).hypot() < budget.min_spacing => {
            if out.len() > 1 {
                *out.last_mut().expect("non-empty") = final_sample;
            }
        }
        _ => out.push(final_sample),
    }

    out
}

/// Smooth the sample positions, leaving pressure and time alone.
///
/// A symmetric weighted average of each point with its neighbours, applied
/// twice at full strength. Symmetric matters: a one-sided filter lags the
/// pointer, and a brush that lags feels broken in a way that is hard to name
/// but immediately obvious. The endpoints are never moved, so the stroke still
/// starts and ends where the user put it.
pub fn smooth_samples(samples: &[StrokeSample], smoothing: f64) -> Vec<StrokeSample> {
    let strength = smoothing.clamp(0.0, 1.0);
    if samples.len() < 3 || strength <= 0.0 {
        return samples.to_vec();
    }

    let passes = if strength > 0.66 {
        3
    } else if strength > 0.33 {
        2
    } else {
        1
    };
    // Within a pass, strength sets how far each point moves toward the average
    // of its neighbours.
    let alpha = strength.min(1.0);

    let mut current = samples.to_vec();
    for _ in 0..passes {
        let previous = current.clone();
        for i in 1..previous.len() - 1 {
            let neighbour_mean =
                (previous[i - 1].point.to_vec2() + previous[i + 1].point.to_vec2()) / 2.0;
            let moved = previous[i].point.to_vec2().lerp(neighbour_mean, alpha);
            current[i].point = moved.to_point();
        }
    }
    current
}

// ---------------------------------------------------------------------------
// Centreline
// ---------------------------------------------------------------------------

/// A smooth curve through every sample, for previews and for pattern brushes.
///
/// Uses the Catmull-Rom construction, so the curve passes exactly through the
/// input points and cannot overshoot the way a fitted curve can.
pub fn centreline(samples: &[StrokeSample]) -> BezPath {
    let points: Vec<Point> = samples.iter().map(|s| s.point).collect();
    catmull_rom(&points)
}

/// Cubic Béziers through a point sequence.
///
/// The tangent at each point is half the vector between its neighbours; the
/// control points sit a third of the way along those tangents. That is the
/// standard uniform Catmull-Rom-to-Bézier conversion, and it is exact — no
/// iteration, no error metric, no possibility of divergence.
pub fn catmull_rom(points: &[Point]) -> BezPath {
    catmull_rom_tense(points, 1.0)
}

/// [`catmull_rom`], with a hold on how far it may bulge between its points.
///
/// `tension` scales the tangents: `1.0` is the free construction, `0.0` pulls
/// the curve straight between consecutive points. Every value passes through
/// exactly the same points — only the shape *between* them changes.
///
/// This is what a brush's viscosity turns: see [`BrushProfile::viscosity`] for
/// why an outline that bulges reads as paint that ran.
pub fn catmull_rom_tense(points: &[Point], tension: f64) -> BezPath {
    let mut path = BezPath::new();
    match points.len() {
        0 => return path,
        1 => {
            path.move_to(points[0]);
            return path;
        }
        2 => {
            path.move_to(points[0]);
            path.line_to(points[1]);
            return path;
        }
        _ => {}
    }
    let tension = tension.clamp(0.0, 1.0);

    path.move_to(points[0]);
    for i in 0..points.len() - 1 {
        // Neighbours, with the ends duplicated so the first and last segments
        // have a tangent to work with.
        let p0 = points[i.saturating_sub(1)];
        let p1 = points[i];
        let p2 = points[i + 1];
        let p3 = points[(i + 2).min(points.len() - 1)];

        // A handle longer than the segment it belongs to is precisely what
        // makes a curve swing wide of its own points, and freehand input —
        // where one sample can sit far off the line of its neighbours —
        // produces those constantly. Held to a third of the chord, which is
        // the length a handle has when the curve is a straight line.
        let limit = (p2 - p1).hypot() / 3.0;
        let hold = |v: Vec2| {
            let length = v.hypot();
            if length > limit && length > 1e-12 {
                v * (limit / length)
            } else {
                v
            }
        };

        let c1 = p1 + hold((p2 - p0) * (tension / 6.0));
        let c2 = p2 - hold((p3 - p1) * (tension / 6.0));
        path.curve_to(c1, c2, p2);
    }
    path
}

// ---------------------------------------------------------------------------
// The fluid brush
// ---------------------------------------------------------------------------

/// Build a filled outline whose width varies along the stroke.
///
/// The result is a single closed path, filled with the non-zero rule. A stroke
/// that doubles back on itself therefore *merges* with itself rather than
/// cancelling out, which is what paint does and what every drawing application
/// does. No attempt is made to resolve those self-intersections: doing so
/// would cost a boolean operation per stroke and would make no visible
/// difference under a non-zero fill.
pub fn fluid_outline(
    samples: &[StrokeSample],
    profile: &BrushProfile,
    budget: &BrushBudget,
) -> BrushOutput {
    fluid_outline_live(samples, profile, budget, true)
}

/// [`fluid_outline`] for a stroke that may still be in progress — the live
/// preview passes `finished: false`. See [`Conditioning::finished`].
pub fn fluid_outline_live(
    samples: &[StrokeSample],
    profile: &BrushProfile,
    budget: &BrushBudget,
    finished: bool,
) -> BrushOutput {
    let conditioned = condition(
        samples,
        Conditioning {
            finished,
            ..profile.conditioning()
        },
        budget,
    );
    if conditioned.len() < 2 {
        // A tap, not a drag. Animate paints a dot, so we do too — the size of
        // the brush, which is what the cursor ring promised. Pooling it as
        // well made a tap visibly bigger than the brush it came from.
        if let Some(sample) = conditioned.first() {
            let width = profile.width_at(sample.pressure, 0.0);
            if width > 0.0 {
                return BrushOutput::plain(tap_shape(sample.point, width, profile.tip));
            }
        }
        return BrushOutput::plain(BezPath::new());
    }

    // A tap that trembled: between two points it would be a sliver, or nothing.
    if profile.tapers_start() || profile.tapers_end() {
        let first = conditioned[0];
        let reach = conditioned.iter().map(|s| (s.point - first.point).hypot()).fold(0.0, f64::max);
        let tremble = if profile.unit > 0.0 { TREMBLE * profile.unit } else { TREMBLE };
        if reach <= tremble.min(profile.width / 2.0) {
            let pressure = conditioned.iter().map(|s| s.pressure).fold(0.0, f64::max);
            return BrushOutput::plain(tap_shape(first.point, profile.width_at(pressure, 0.0), profile.tip));
        }
    }

    let widths = widths_along(&conditioned, profile);
    let normals = normals_along(&conditioned);

    // Both sides of the stroke, as point sequences.
    let mut left = Vec::with_capacity(conditioned.len());
    let mut right = Vec::with_capacity(conditioned.len());
    for i in 0..conditioned.len() {
        // The tip's own shape decides how wide it sweeps at this angle of
        // travel — a round or square nib the same in every direction, a
        // chisel or ellipse thinner side-on than face-on.
        let n = normals[i];
        let tangent = Vec2::new(n.y, -n.x);
        let half = profile.tip.across(widths[i], tangent) / 2.0;
        let offset = n * half;
        left.push(conditioned[i].point + offset);
        right.push(conditioned[i].point - offset);
    }

    // Down one side and back the other. `right` is reversed so the outline is
    // a single continuous loop rather than two crossing strands.
    right.reverse();

    // Held to the brush's viscosity, so the silhouette does not swing wide of
    // the offsets it was built from. This is the only place it applies: the
    // centreline is where the stroke *is*, and is never moved by it.
    let tension = profile.outline_tension();
    let mut path = catmull_rom_tense(&left, tension);
    let back = catmull_rom_tense(&right, tension);

    // Join the two sides. A tapered end has collapsed to a point and a
    // straight join across it is invisible; an untapered one is where a cap
    // belongs — so a stroke tapered at one end only gets exactly one cap. The
    // cap's own shape follows the tip: round and ellipse nibs get a curved
    // cap, a square nib gets a flat one, and a chisel simply crosses straight
    // over, since its two sides already meet at the corner of the nib.
    if !profile.tapers_end() {
        append_end_cap(
            &mut path,
            conditioned[conditioned.len() - 1].point,
            left[left.len() - 1],
            right[0],
            profile.tip,
        );
    }
    append_without_move(&mut path, &back);
    if !profile.tapers_start() {
        append_end_cap(
            &mut path,
            conditioned[0].point,
            right[right.len() - 1],
            left[0],
            profile.tip,
        );
    }
    path.close_path();

    let truncated = path.elements().len() > budget.max_elements;
    if truncated {
        path = truncate(path, budget.max_elements);
    }

    BrushOutput {
        path,
        stamps: 0,
        spacing_widened: false,
        truncated,
    }
}

/// Width at every sample, including the end tapers.
fn widths_along(samples: &[StrokeSample], profile: &BrushProfile) -> Vec<f64> {
    let n = samples.len();
    let mut widths = Vec::with_capacity(n);

    // Cumulative distance, so the taper is measured in length rather than in
    // sample count — a slow stroke has more samples per unit and would
    // otherwise taper over a different distance.
    let mut distances = Vec::with_capacity(n);
    let mut total = 0.0;
    distances.push(0.0);
    for i in 1..n {
        total += (samples[i].point - samples[i - 1].point).hypot();
        distances.push(total);
    }

    // Speed from the samples either side, so a single late sample does not
    // produce a spike — and then eased from sample to sample, because pointer
    // timestamps are noisy and a raw two-sample speed turns that noise into
    // beads along the stroke. Speed is a hand's momentum, and momentum does
    // not change between two events a few milliseconds apart.
    let mut speeds = Vec::with_capacity(n);
    for i in 0..n {
        let speed = if n < 2 {
            0.0
        } else {
            let (a, b) = (samples[i.saturating_sub(1)], samples[(i + 1).min(n - 1)]);
            let dt = b.time - a.time;
            let dd = (b.point - a.point).hypot();
            if dt > 1e-6 { dd / dt } else { 0.0 }
        };
        let eased = match speeds.last() {
            // Over a dozen pixels, however closely the ink was laid.
            Some(&previous) if profile.unit > 0.0 => {
                let keep = (-(distances[i] - distances[i - 1]) / (12.0 * profile.unit)).exp();
                previous * keep + speed * (1.0 - keep)
            }
            Some(&previous) => previous * 0.7 + speed * 0.3,
            None => speed,
        };
        speeds.push(eased);
    }

    // The width the pressure or speed asks for, averaged over a short stretch
    // of the stroke so it swells and thins rather than flickering.
    let base: Vec<f64> = (0..n)
        .map(|i| profile.width_at(samples[i].pressure, speeds[i]))
        .collect();
    let base = box_average(&base, &distances, profile.width.max(1.0) * 0.75);

    // **Pooling.** Runny paint spreads where the brush lingers: a slow or
    // stopped stroke gets fatter, exactly as thin paint pools on paper. `spread`
    // is zero at full viscosity, so this is a no-op for thick paint.
    let spread = profile.spread();
    let linger: Vec<f64> = if spread > 0.0 {
        let raw: Vec<f64> = speeds
            .iter()
            .map(|&speed| 1.0 - (speed / POOL_SPEED).clamp(0.0, 1.0))
            .collect();
        // Box-average over arc length, not sample count, so the pool spans a
        // constant distance regardless of how densely the stroke was sampled.
        box_average(&raw, &distances, profile.width.max(1.0) / 2.0)
    } else {
        Vec::new()
    };

    for i in 0..n {
        let mut width = base[i];

        // Applied before the taper, so a tapered end still reaches a point
        // instead of pooling into a blob.
        if spread > 0.0 {
            width *= 1.0 + MAX_POOL * spread * linger[i];
        }

        // Taper whichever ends the profile asks for, towards a point.
        if profile.taper > 0.0 && total > 0.0 {
            let taper_length = profile.taper_length();
            if taper_length > 0.0 {
                let from_start = distances[i];
                let from_end = total - distances[i];
                // Only a tapered end pulls the width in; an untapered one is
                // infinitely far away as far as this is concerned, so a stroke
                // tapered at one end keeps its full width at the other.
                let nearest = match (profile.tapers_start(), profile.tapers_end()) {
                    (true, true) => from_start.min(from_end),
                    (true, false) => from_start,
                    (false, true) => from_end,
                    (false, false) => f64::INFINITY,
                };
                if nearest < taper_length {
                    // Square root rather than linear: a linear taper reads as a
                    // wedge, and a brush end is closer to an ellipse.
                    width *= (nearest / taper_length).sqrt();
                }
            }
        }

        widths.push(width.max(0.0));
    }
    widths
}

/// The mean of `values` within `±radius` arc-length of each point, given the
/// matching cumulative `distances` (non-decreasing). O(n): the window bounds
/// only ever move forward.
fn box_average(values: &[f64], distances: &[f64], radius: f64) -> Vec<f64> {
    let n = values.len();
    let mut out = Vec::with_capacity(n);
    let mut lo = 0usize;
    let mut hi = 0usize;
    let mut sum = 0.0;
    let mut count = 0usize;
    for i in 0..n {
        while hi < n && distances[hi] <= distances[i] + radius {
            sum += values[hi];
            count += 1;
            hi += 1;
        }
        while lo < i && distances[i] - distances[lo] > radius {
            sum -= values[lo];
            count -= 1;
            lo += 1;
        }
        out.push(if count > 0 { sum / count as f64 } else { values[i] });
    }
    out
}

/// Unit normals at every sample.
fn normals_along(samples: &[StrokeSample]) -> Vec<Vec2> {
    let n = samples.len();
    let mut normals = Vec::with_capacity(n);
    for i in 0..n {
        // Central difference, which keeps the normal continuous through a
        // corner instead of flipping between the two incident edges.
        let before = samples[i.saturating_sub(1)].point;
        let after = samples[(i + 1).min(n - 1)].point;
        let tangent = after - before;
        let length = tangent.hypot();
        normals.push(if length > 1e-9 {
            // Perpendicular, left-hand side.
            Vec2::new(-tangent.y / length, tangent.x / length)
        } else {
            Vec2::new(0.0, 1.0)
        });
    }
    normals
}

/// A semicircular cap from `from` to `to` around `centre`.
fn append_cap(path: &mut BezPath, centre: Point, from: Point, to: Point) {
    let radius = (from - centre).hypot();
    if radius <= 1e-9 {
        path.line_to(to);
        return;
    }
    // A half circle as two cubics, using the standard 4/3·tan(θ/4) handle
    // length for a quarter turn.
    let k = 0.5522847498307936 * radius;
    let out = (from - centre) / radius;
    let across = Vec2::new(-out.y, out.x);
    let mid = centre + across * radius;

    path.curve_to(from + across * k, mid + out * k, mid);
    path.curve_to(mid - out * k, to + across * k, to);
}

/// A flat, square-cornered cap from `from` to `to` around `centre`, its two
/// short sides running out along the direction of travel rather than curving.
fn append_square_cap(path: &mut BezPath, centre: Point, from: Point, to: Point) {
    let radius = (from - centre).hypot();
    if radius <= 1e-9 {
        path.line_to(to);
        return;
    }
    let out = (from - centre) / radius;
    let across = Vec2::new(-out.y, out.x);
    path.line_to(from + across * radius);
    path.line_to(to + across * radius);
    path.line_to(to);
}

/// The end cap `!profile.tapers_start()`/`!profile.tapers_end()` calls for,
/// shaped to match the brush's tip: round and ellipse nibs curve, square
/// nibs go flat, and a chisel's two sides already meet at its corner so
/// nothing more than the join itself is needed.
fn append_end_cap(path: &mut BezPath, centre: Point, from: Point, to: Point, tip: TipShape) {
    match tip {
        TipShape::Round | TipShape::Ellipse { .. } => append_cap(path, centre, from, to),
        TipShape::Square => append_square_cap(path, centre, from, to),
        TipShape::Chisel { .. } => path.line_to(to),
    }
}

/// The dot a tap paints — Animate's behaviour for a click with no drag —
/// shaped like the brush's own tip rather than always a circle.
fn tap_shape(centre: Point, width: f64, tip: TipShape) -> BezPath {
    let radius = width / 2.0;
    match tip {
        TipShape::Round => kurbo::Circle::new(centre, radius).to_path(1e-3),
        TipShape::Square => {
            kurbo::Rect::new(
                centre.x - radius,
                centre.y - radius,
                centre.x + radius,
                centre.y + radius,
            )
            .to_path(1e-9)
        }
        TipShape::Chisel { angle, thickness } => {
            let theta = angle.to_radians();
            let half_short = width * thickness.clamp(0.05, 1.0) / 2.0;
            let a = Vec2::new(theta.cos(), theta.sin());
            let b = Vec2::new(-theta.sin(), theta.cos());
            let corners = [
                centre + a * radius + b * half_short,
                centre - a * radius + b * half_short,
                centre - a * radius - b * half_short,
                centre + a * radius - b * half_short,
            ];
            let mut path = BezPath::new();
            path.move_to(corners[0]);
            for corner in &corners[1..] {
                path.line_to(*corner);
            }
            path.close_path();
            path
        }
        TipShape::Ellipse { angle, thickness } => {
            let theta = angle.to_radians();
            let half_short = width * thickness.clamp(0.05, 1.0) / 2.0;
            let transform = kurbo::Affine::scale_non_uniform(radius, half_short)
                .then_rotate(theta)
                .then_translate(centre.to_vec2());
            transform * kurbo::Circle::new(Point::ORIGIN, 1.0).to_path(1e-3)
        }
    }
}

/// Append `other`, turning its leading `MoveTo` into a `LineTo` so the result
/// stays one subpath.
fn append_without_move(path: &mut BezPath, other: &BezPath) {
    for (i, element) in other.elements().iter().enumerate() {
        match (i, element) {
            (0, kurbo::PathEl::MoveTo(p)) => path.line_to(*p),
            (_, element) => path.push(*element),
        }
    }
}

/// Cut a path down to a maximum element count, keeping it closed.
fn truncate(path: BezPath, max: usize) -> BezPath {
    let mut out = BezPath::from_vec(path.elements().iter().take(max).copied().collect());
    if !matches!(out.elements().last(), Some(kurbo::PathEl::ClosePath)) {
        out.close_path();
    }
    out
}

// ---------------------------------------------------------------------------
// Pattern and art brushes
// ---------------------------------------------------------------------------

/// How a source shape is laid along a stroke.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PatternFit {
    /// Animate's **pattern brush**: repeat the source at a fixed spacing.
    Repeat {
        /// Distance between stamp origins, in document units.
        spacing: f64,
    },
    /// Animate's **art brush**: one copy, stretched over the whole stroke.
    Stretch,
}

/// Repeat or stretch a source shape along a path.
///
/// The source is interpreted in its own coordinates: its bounding box is
/// mapped so that x runs along the stroke and y across it, which is what makes
/// a source drawn left-to-right come out following the curve.
///
/// # Cost
///
/// This is the expensive brush, and the one most able to hang an application,
/// so the loop is built to avoid the obvious quadratic. Arc lengths for the
/// path's segments are measured **once** into a cumulative table; each stamp
/// then finds its position with a binary search over that table. The naive
/// approach — asking the path for the point at each fraction — re-measures
/// every segment for every stamp, which is `O(stamps x segments)` and is
/// exactly how this kind of feature ends up freezing the window on a long
/// stroke.
pub fn stamp_along(
    path: &BezPath,
    source: &BezPath,
    fit: PatternFit,
    budget: &BrushBudget,
) -> BrushOutput {
    if source.elements().is_empty() {
        return BrushOutput::plain(BezPath::new());
    }
    if fit == PatternFit::Stretch {
        let Some(bend) = StrokeBend::new(path, source.bounding_box()) else {
            return BrushOutput::plain(BezPath::new());
        };
        let bent = bend.bend(source);
        let truncated = bent.elements().len() > budget.max_elements;
        return BrushOutput {
            path: if truncated { truncate(bent, budget.max_elements) } else { bent },
            stamps: 1,
            spacing_widened: false,
            truncated,
        };
    }
    let plan = stamp_transforms(path, source.bounding_box(), fit, budget);
    if plan.transforms.is_empty() {
        return BrushOutput::plain(BezPath::new());
    }

    let mut out = BezPath::new();
    let mut truncated = false;
    for transform in &plan.transforms {
        if out.elements().len() >= budget.max_elements {
            truncated = true;
            break;
        }
        append_all(&mut out, &(*transform * source.clone()));
    }
    // A single stamp is placed whole and then cut, because there is no next
    // stamp to stop before.
    if plan.transforms.len() == 1 && out.elements().len() > budget.max_elements {
        truncated = true;
        out = truncate(out, budget.max_elements);
    }

    BrushOutput {
        path: out,
        stamps: plan.transforms.len(),
        spacing_widened: plan.spacing_widened,
        truncated,
    }
}

/// **Where each stamp goes**, without building any geometry.
///
/// The arithmetic [`stamp_along`] runs, on its own, because a brush that
/// stamps *painted artwork* rather than a bare outline needs the same
/// placements and must not grow a second copy of the spacing rules — a
/// pattern brush and a captured brush that disagreed about where stamp seven
/// went would be two brushes wearing one name.
///
/// `source` is the source's bounding box in its own coordinates. The
/// transforms map that space onto the stroke.
pub fn stamp_transforms(
    path: &BezPath,
    source: kurbo::Rect,
    fit: PatternFit,
    budget: &BrushBudget,
) -> StampPlan {
    let table = ArcTable::build(path);
    if table.total <= 0.0 || source.width() <= 0.0 || source.height() <= 0.0 {
        return StampPlan::default();
    }

    match fit {
        PatternFit::Stretch => {
            // One stamp covering the whole stroke, laid straight from its
            // start. A transform cannot bend; what places the artwork itself
            // along the curve is [`StrokeBend`], and this is only for what has
            // no outline to bend (a gradient's or a picture's placement).
            let start = table.point_at(0.0);
            let end = table.point_at(table.total);
            let direction = end - start;
            let angle = if direction.hypot() > 1e-9 {
                direction.atan2()
            } else {
                0.0
            };

            let scale_x = table.total / source.width();
            StampPlan {
                transforms: vec![
                    kurbo::Affine::translate(start.to_vec2())
                        * kurbo::Affine::rotate(angle)
                        * kurbo::Affine::scale_non_uniform(scale_x, 1.0)
                        * kurbo::Affine::translate(-Vec2::new(source.x0, source.center().y)),
                ],
                spacing_widened: false,
            }
        }

        PatternFit::Repeat { spacing } => {
            let requested = spacing.max(1e-3);

            // The budget widens the spacing rather than dropping the tail, so
            // the stroke still runs its whole length.
            let wanted = (table.total / requested).floor() as usize + 1;
            let (spacing, widened) = if wanted > budget.max_stamps {
                (table.total / budget.max_stamps.max(1) as f64, true)
            } else {
                (requested, false)
            };

            let count = ((table.total / spacing).floor() as usize + 1).min(budget.max_stamps);
            let mut transforms = Vec::with_capacity(count);
            for i in 0..count {
                let distance = i as f64 * spacing;
                let (point, tangent) = table.frame_at(distance);
                let angle = if tangent.hypot() > 1e-9 {
                    tangent.atan2()
                } else {
                    0.0
                };

                // Stamps are centred on the path, which is what makes a
                // pattern read as running *along* the stroke rather than
                // hanging off one side of it.
                transforms.push(
                    kurbo::Affine::translate(point.to_vec2())
                        * kurbo::Affine::rotate(angle)
                        * kurbo::Affine::translate(-source.center().to_vec2()),
                );
            }

            StampPlan {
                transforms,
                spacing_widened: widened,
            }
        }
    }
}

/// **Artwork bent along a stroke**, as Animate's art brush lays it: the
/// source's length runs along the stroke and its middle line lies on it, so a
/// wavy stroke gives wavy artwork. It used to be one stiff copy, scaled to the
/// stroke's length and laid straight from its start.
#[derive(Debug, Clone)]
pub struct StrokeBend {
    /// The stroke's point and the direction across it, evenly spaced along it.
    frames: Vec<(Point, Vec2)>,
    source: kurbo::Rect,
    length: f64,
}

impl StrokeBend {
    const FRAMES: usize = 512;

    /// `None` for a stroke or a source with no length.
    pub fn new(path: &BezPath, source: kurbo::Rect) -> Option<Self> {
        let table = ArcTable::build(path);
        if !(table.total > 0.0 && source.width() > 0.0 && source.height() > 0.0) {
            return None;
        }
        let last = Self::FRAMES - 1;
        let frames = (0..Self::FRAMES)
            .map(|i| {
                let (point, along) = table.frame_at(table.total * i as f64 / last as f64);
                let along = along / along.hypot().max(1e-12);
                (point, Vec2::new(-along.y, along.x))
            })
            .collect();
        Some(Self { frames, source, length: table.total })
    }

    /// Where a point of the source lands.
    fn place(&self, p: Point) -> Point {
        let last = (self.frames.len() - 1) as f64;
        let at = ((p.x - self.source.x0) / self.source.width()).clamp(0.0, 1.0) * last;
        let (i, t) = (at.floor().min(last - 1.0), at - at.floor().min(last - 1.0));
        let ((a, na), (b, nb)) = (self.frames[i as usize], self.frames[i as usize + 1]);
        let across = na * (1.0 - t) + nb * t;
        a.lerp(b, t) + across * (p.y - self.source.center().y)
    }

    /// `path`, in the source's space, laid along the stroke.
    pub fn bend(&self, path: &BezPath) -> BezPath {
        // Cut fine enough to follow the stroke: lengths are measured along it.
        let stretch = self.length / self.source.width();
        let wide = kurbo::Affine::scale_non_uniform(stretch, 1.0);
        let cut = crate::warp::subdivide_longer_than(&(wide * path.clone()), (self.length / 64.0).max(0.5), 64);
        crate::warp::map_points(&cut, |p| self.place(Point::new(p.x / stretch, p.y)))
    }
}

/// **A line drawn with the Pencil's Straighten**, put right as Animate does:
/// between its corners a run that is nearly straight becomes a straight line,
/// lines meet at sharp corners, real curves stay curves with their wobble
/// evened out, and an end that all but meets the start is joined to it.
///
/// `reach` is how far off straight still counts, in the line's own units.
pub fn straighten_drawing(line: &BezPath, reach: f64) -> BezPath {
    let table = ArcTable::build(line);
    let total = table.total;
    if !(total > 0.0) {
        return line.clone();
    }
    // Evenly spaced, so "either side of here" is a count of points.
    const ARM: usize = 6;
    let arm = (total * 0.05).clamp(6.0, 40.0).min(total / 4.0);
    let count = ((total / arm * ARM as f64).ceil() as usize).clamp(2 * ARM, 4000);
    let points: Vec<Point> = (0..=count).map(|i| table.point_at(total * i as f64 / count as f64)).collect();
    let closed = points[0].distance(points[count]) < (arm * 1.5).min(total * 0.1);

    // **Corners**: where it turns hard, and turns there rather than all along —
    // half the distance either side of a corner sees the same turn, of a bend
    // half of it.
    let turn = |i: usize, arm: usize| {
        let (a, b) = (points[i] - points[i - arm], points[i + arm] - points[i]);
        a.cross(b).atan2(a.dot(b)).abs()
    };
    let sharp: Vec<f64> = (0..=count)
        .map(|i| {
            if i < ARM || i + ARM > count {
                return 0.0;
            }
            let whole = turn(i, ARM);
            if whole > 0.75 && turn(i, ARM / 2) > whole * 0.85 { whole } else { 0.0 }
        })
        .collect();
    let mut ends = vec![0];
    for i in ARM..=count.saturating_sub(ARM) {
        let near = &sharp[i - ARM..=i + ARM];
        let best = near.iter().fold(0.0f64, |m, v| m.max(*v));
        if sharp[i] > 0.0 && sharp[i] == best && i - ends[ends.len() - 1] >= ARM {
            ends.push(i);
        }
    }
    ends.push(count);

    // **Each run**: a straight line fitted through its middle, or a curve.
    enum Run {
        Straight(Point, Vec2),
        Bent(Vec<Point>),
    }
    let runs: Vec<Run> = ends
        .windows(2)
        .map(|w| {
            let run = &points[w[0]..=w[1]];
            let (a, b) = (run[0], run[run.len() - 1]);
            let chord = b - a;
            let length = chord.hypot();
            let off = run.iter().map(|p| (chord.cross(*p - a) / length.max(1e-9)).abs()).fold(0.0, f64::max);
            if length > 1e-9 && off <= reach.max(length * 0.05) {
                // Corners are rounded by the hand, so the fit leaves them out.
                let trim = (run.len() / 8).min(ARM / 2);
                let inner = &run[trim..run.len() - trim];
                let middle = inner.iter().map(|p| p.to_vec2()).sum::<Vec2>() / inner.len() as f64;
                let along = chord / length;
                let (mut up, mut over) = (0.0, 0.0);
                for p in inner {
                    let d = p.to_vec2() - middle;
                    up += along.cross(d) * along.dot(d);
                    over += along.dot(d).powi(2);
                }
                let tilt = if over > 0.0 { up / over } else { 0.0 };
                let dir = along + Vec2::new(-along.y, along.x) * tilt;
                Run::Straight(middle.to_point(), dir / dir.hypot())
            } else {
                Run::Bent(gaussian_along(run, arm * 0.6))
            }
        })
        .collect();

    // Where one run hands over to the next: two lines at their crossing, unless
    // they all but agree; otherwise on the line nearest the drawn corner.
    let onto = |p: Point, run: &Run| match run {
        Run::Straight(at, dir) => *at + *dir * dir.dot(p - *at),
        Run::Bent(_) => p,
    };
    let meet = |p: Point, before: &Run, after: &Run| {
        if let (Run::Straight(a, da), Run::Straight(b, db)) = (before, after) {
            let cross = da.cross(*db);
            if cross.abs() > 0.2 {
                let at = *a + *da * ((*b - *a).cross(*db) / cross);
                if at.distance(p) <= arm * 2.0 {
                    return at;
                }
            }
        }
        onto(onto(p, before), after)
    };
    let n = runs.len();
    let mut joints: Vec<Point> = ends.iter().map(|i| points[*i]).collect();
    for i in 1..n {
        joints[i] = meet(points[ends[i]], &runs[i - 1], &runs[i]);
    }
    if closed && n > 1 {
        let at = meet(points[0].midpoint(points[count]), &runs[n - 1], &runs[0]);
        joints[0] = at;
        joints[n] = at;
    } else {
        joints[0] = onto(joints[0], &runs[0]);
        joints[n] = if closed { joints[0] } else { onto(joints[n], &runs[n - 1]) };
    }

    let mut out = BezPath::new();
    out.move_to(joints[0]);
    for (i, run) in runs.iter().enumerate() {
        match run {
            Run::Straight(..) => out.line_to(joints[i + 1]),
            Run::Bent(run) => {
                // Few points, so the curve between them is long and even.
                let step = (ARM / 2).max(1);
                let mut few: Vec<Point> = run.iter().copied().step_by(step).collect();
                if (run.len() - 1) % step != 0 {
                    few.push(run[run.len() - 1]);
                }
                let last = few.len() - 1;
                few[0] = joints[i];
                few[last] = joints[i + 1];
                for el in catmull_rom(&few).elements().iter().skip(1) {
                    out.push(*el);
                }
            }
        }
    }
    if closed {
        out.close_path();
    }
    out
}

/// Where a stroke's stamps go. See [`stamp_transforms`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StampPlan {
    /// One transform per stamp, from the source's own space onto the stroke.
    pub transforms: Vec<kurbo::Affine>,
    /// Set when the requested spacing was too fine for the budget and had to
    /// be widened. The stroke still covers its whole length.
    pub spacing_widened: bool,
}

fn append_all(path: &mut BezPath, other: &BezPath) {
    for element in other.elements() {
        path.push(*element);
    }
}

/// Segment arc lengths, measured once.
///
/// Building this is `O(segments)`; every query afterwards is `O(log segments)`.
struct ArcTable {
    segments: Vec<PathSeg>,
    /// Cumulative length *after* each segment; `cumulative[i]` is the distance
    /// from the start of the path to the end of `segments[i]`.
    cumulative: Vec<f64>,
    total: f64,
    accuracy: f64,
}

impl ArcTable {
    fn build(path: &BezPath) -> Self {
        let segments: Vec<PathSeg> = path.segments().collect();
        // Relative to the path's own size, so a tiny stamp and a stage-sized
        // stroke both measure sensibly.
        let extent = path.bounding_box();
        let accuracy = (extent.width().max(extent.height()) * 1e-4).clamp(1e-6, 0.1);

        let mut cumulative = Vec::with_capacity(segments.len());
        let mut total = 0.0;
        for segment in &segments {
            total += segment.arclen(accuracy);
            cumulative.push(total);
        }

        Self {
            segments,
            cumulative,
            total,
            accuracy,
        }
    }

    /// Which segment contains `distance`, and how far into it.
    fn locate(&self, distance: f64) -> Option<(usize, f64)> {
        if self.segments.is_empty() {
            return None;
        }
        let distance = distance.clamp(0.0, self.total);
        let index = self
            .cumulative
            .partition_point(|end| *end < distance)
            .min(self.segments.len() - 1);
        let before = if index == 0 {
            0.0
        } else {
            self.cumulative[index - 1]
        };
        Some((index, distance - before))
    }

    fn point_at(&self, distance: f64) -> Point {
        match self.locate(distance) {
            Some((index, into)) => {
                let segment = self.segments[index];
                let t = segment.inv_arclen(into, self.accuracy);
                segment.eval(t)
            }
            None => Point::ZERO,
        }
    }

    /// Position and tangent at `distance`.
    fn frame_at(&self, distance: f64) -> (Point, Vec2) {
        match self.locate(distance) {
            Some((index, into)) => {
                let segment = self.segments[index];
                let t = segment.inv_arclen(into, self.accuracy);
                let point = segment.eval(t);
                // Differentiating a `PathSeg` needs a match per kind, and a
                // short chord is both simpler and stable at the ends where the
                // derivative can vanish.
                let step = 1e-3;
                let ahead = segment.eval((t + step).min(1.0));
                let behind = segment.eval((t - step).max(0.0));
                let tangent = ahead - behind;
                (
                    point,
                    if tangent.hypot() > 1e-12 {
                        tangent
                    } else {
                        Vec2::new(1.0, 0.0)
                    },
                )
            }
            None => (Point::ZERO, Vec2::new(1.0, 0.0)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn drag(from: Point, to: Point, count: usize) -> Vec<StrokeSample> {
        (0..count)
            .map(|i| {
                let t = i as f64 / (count - 1).max(1) as f64;
                StrokeSample::new(from.lerp(to, t), t * 0.5)
            })
            .collect()
    }

    fn unit_square() -> BezPath {
        kurbo::Rect::new(0.0, -5.0, 10.0, 5.0).to_path(1e-9)
    }

    /// The area a filled outline actually covers, by the shoelace formula over
    /// the flattened path.
    fn shoelace_area(path: &BezPath) -> f64 {
        let mut points: Vec<Point> = Vec::new();
        kurbo::flatten(path.iter(), 0.05, |el| match el {
            kurbo::PathEl::MoveTo(p) | kurbo::PathEl::LineTo(p) => points.push(p),
            _ => {}
        });
        let mut area = 0.0;
        for pair in points.windows(2) {
            area += pair[0].x * pair[1].y - pair[1].x * pair[0].y;
        }
        (area / 2.0).abs()
    }

    // -- conditioning ------------------------------------------------------

    #[test]
    fn decimation_drops_crowded_samples_but_keeps_the_ends() {
        // 1000 samples over 10 units: far denser than the 0.75 minimum.
        let samples = drag(Point::ZERO, Point::new(10.0, 0.0), 1000);
        let kept = decimate(&samples, &BrushBudget::default());

        assert!(
            kept.len() < 30,
            "1000 samples over 10 units kept {}",
            kept.len()
        );
        assert_eq!(kept.first().unwrap().point, Point::ZERO);
        assert_eq!(
            kept.last().unwrap().point,
            Point::new(10.0, 0.0),
            "the point the user let go at must survive"
        );
    }

    /// The sample budget is a hard stop, not a suggestion.
    #[test]
    fn decimation_never_exceeds_the_sample_budget() {
        let samples = drag(Point::ZERO, Point::new(100_000.0, 0.0), 100_000);
        let budget = BrushBudget {
            max_samples: 500,
            ..BrushBudget::default()
        };
        let kept = decimate(&samples, &budget);
        assert!(kept.len() <= budget.max_samples + 1, "kept {}", kept.len());
    }

    /// Smoothing must not drag the stroke away from where it was drawn.
    #[test]
    fn smoothing_leaves_the_endpoints_exactly_where_they_were() {
        let mut samples = drag(Point::ZERO, Point::new(50.0, 0.0), 20);
        samples[10].point.y = 30.0; // a spike in the middle

        let smoothed = smooth_samples(&samples, 1.0);
        assert_eq!(
            smoothed.first().unwrap().point,
            samples.first().unwrap().point
        );
        assert_eq!(
            smoothed.last().unwrap().point,
            samples.last().unwrap().point
        );
        assert!(
            smoothed[10].point.y < 30.0,
            "the spike should have been pulled in, got {}",
            smoothed[10].point.y
        );
    }

    /// **A stabiliser keeps jitter off the paper.** A shaky line drawn with
    /// one on is far straighter than the hand that drew it.
    #[test]
    fn a_stabiliser_takes_the_shake_out_of_a_shaky_line() {
        // A straight sweep with a fast wobble on it: the wobble is the hand,
        // the sweep is the stroke.
        let samples: Vec<StrokeSample> = (0..300)
            .map(|i| {
                let t = i as f64;
                StrokeSample::new(Point::new(t * 2.0, (t * 1.7).sin() * 9.0), t * 0.004)
            })
            .collect();

        let wobble_of = |strength: f64| -> f64 {
            stabilise(&samples, strength)
                .iter()
                // The middle of the stroke: past the settling-in at the start
                // and before the catch-up at the end.
                .skip(60)
                .take(150)
                .map(|s| s.point.y.abs())
                .fold(0.0, f64::max)
        };

        let raw = wobble_of(0.0);
        let steadied = wobble_of(0.9);
        assert!(
            steadied < raw * 0.5,
            "a stabiliser should halve the shake at least: {steadied:.2} against {raw:.2}"
        );
    }

    /// **And the stroke still ends where it was let go.** The lag is real, so
    /// without the catch-up a stabilised stroke would stop short of the
    /// pointer — by more, the heavier the setting.
    #[test]
    fn a_stabilised_stroke_still_reaches_the_pointer() {
        let samples = drag(Point::ZERO, Point::new(400.0, 120.0), 200);
        for strength in [0.3, 0.6, 0.9, 1.0] {
            let out = stabilise(&samples, strength);
            let ended = out.last().unwrap().point;
            let asked = samples.last().unwrap().point;
            assert!(
                (ended - asked).hypot() < 1e-9,
                "at {strength} the ink stopped at {ended:?} instead of {asked:?}"
            );
            assert_eq!(
                out.first().unwrap().point,
                samples.first().unwrap().point,
                "and it starts where the pointer went down"
            );
        }
    }

    /// **It only looks backwards.** As a stroke grows, everything already
    /// drawn has to stay exactly where it was, or the line crawls about under
    /// the hand while it is being drawn.
    #[test]
    fn stabilising_never_moves_what_is_already_drawn() {
        let whole = drag(Point::ZERO, Point::new(600.0, 200.0), 300);
        let so_far = &whole[..180];

        let early = stabilise(so_far, 0.8);
        let late = stabilise(&whole, 0.8);

        // Everything before the early stroke's own catch-up tail must be
        // identical in both — the later samples cannot have reached back.
        let settled = early.len() - (early.len() / 4).clamp(2, 24) - 1;
        for i in 0..settled {
            assert!(
                (early[i].point - late[i].point).hypot() < 1e-9,
                "sample {i} moved when the stroke grew: {:?} then {:?}",
                early[i].point,
                late[i].point
            );
        }
    }

    /// A hand-drawn curve at a changing pace, for the tests about a stroke
    /// that is still growing.
    fn by_hand(count: usize) -> Vec<StrokeSample> {
        let (mut x, mut time) = (0.0, 0.0);
        (0..count)
            .map(|i| {
                let t = i as f64;
                x += 2.5 + 2.0 * (t * 0.05).sin();
                time += 0.008;
                StrokeSample::with_pressure(
                    Point::new(x, 60.0 * (x * 0.012).sin() + (t * 1.7).sin()),
                    0.6 + 0.3 * (t * 0.09).sin(),
                    time,
                )
            })
            .collect()
    }

    /// Every setting that shapes an outlined stroke, the user's own first.
    fn brushes_to_try() -> Vec<BrushProfile> {
        let own = BrushProfile {
            width: 2.5,
            response: WidthResponse::Uniform,
            smoothing: 0.5,
            stabiliser: 1.0,
            taper: 0.12,
            viscosity: 0.65,
            ..BrushProfile::default()
        };
        let mut out = vec![own];
        for response in [
            WidthResponse::Uniform,
            WidthResponse::Pressure { low: 0.0, high: 1.0 },
            WidthResponse::Speed { reference_speed: 900.0 },
        ] {
            for (smoothing, stabiliser, viscosity) in
                [(0.0, 0.0, 1.0), (1.0, 0.0, 0.0), (0.5, 0.5, 0.65), (1.0, 1.0, 0.0)]
            {
                for (width, taper) in [(12.0, 0.12), (6.0, 0.5), (12.0, 0.0)] {
                    out.push(BrushProfile { width, response, smoothing, stabiliser, taper, viscosity, ..own });
                }
            }
        }
        out
    }

    /// How far the ink of `early` has moved in `late`, leaving out what is
    /// within `tip` of the end `early` was drawn to: the furthest any point of
    /// its outline now sits from the later outline.
    fn ink_moved(early: &BezPath, late: &BezPath, end: Point, tip: f64) -> f64 {
        let flat = |path: &BezPath| {
            let mut points: Vec<Point> = Vec::new();
            kurbo::flatten(path.iter(), 0.01, |el| match el {
                kurbo::PathEl::MoveTo(p) | kurbo::PathEl::LineTo(p) => points.push(p),
                _ => {}
            });
            points
        };
        let late = flat(late);
        flat(early)
            .into_iter()
            .filter(|p| (*p - end).hypot() > tip)
            .map(|p| {
                late.windows(2)
                    .map(|w| {
                        let along = w[1] - w[0];
                        let t = ((p - w[0]).dot(along) / along.hypot2().max(1e-12)).clamp(0.0, 1.0);
                        (p - (w[0] + along * t)).hypot()
                    })
                    .fold(f64::INFINITY, f64::min)
            })
            .fold(0.0, f64::max)
    }

    /// **A stroke keeps the shape it was drawn with** (user 2026-12-24: "when
    /// I draw they seem thicker but in half a second when I move ahead they
    /// become slightly slimmer"). Behind the tip of the brush, nothing already
    /// drawn may move or change width: not while the stroke grows, and not
    /// when the pointer lifts.
    #[test]
    fn ink_already_drawn_never_changes() {
        let samples = by_hand(400);
        let budget = BrushBudget::default();
        // As kept in older films, as drawn by hand, and the user's own brush
        // zoomed in and out.
        let at = |unit: f64| brushes_to_try().into_iter().map(move |p| BrushProfile { unit, ..p });
        for profile in at(0.0).chain(at(1.0)).chain(at(4.0)).chain(at(0.25).take(1)) {
            // The brush's own tip: its point, and the few samples the
            // smoothing has not seen the far side of yet.
            let how = profile.conditioning();
            let settling = (REACH + NEARBY * 1.5) * (SMOOTH_PX * how.smoothing + STEADY_PX * how.stabiliser.sqrt()) * profile.unit;
            let tip = profile.taper_length() + profile.width * 2.0 + 25.0 + profile.unit * 4.0 + settling;
            let whole = fluid_outline(&samples, &profile, &budget).path;
            for drawn in [60, 120, 200, 320, 400] {
                let so_far = &samples[..drawn];
                let live = fluid_outline_live(so_far, &profile, &budget, false).path;
                let end = condition(so_far, Conditioning { finished: false, ..profile.conditioning() }, &budget)
                    .last()
                    .unwrap()
                    .point;
                let lifted = fluid_outline(so_far, &profile, &budget).path;
                for (what, later) in [("drawing on", &whole), ("lifting", &lifted)] {
                    let moved = ink_moved(&live, later, end, tip);
                    assert!(moved < 0.02, "{what} moved ink drawn by sample {drawn} by {moved:.3}: {profile:?}");
                }
            }
        }
    }

    /// **The ink is under the pen, and hardly stirs as it settles** (user
    /// 2026-12-25: "make sure the brush feels very, very responsive"): with
    /// the Stabiliser at full, at any zoom and speed, every frame's ink ends
    /// where the pen is; a few pixels behind it no ink moves by more than the
    /// hand's own tremble (2.8 px here), and lifting the pen moves none at all.
    #[test]
    fn ink_stays_under_the_pen_and_hardly_stirs() {
        let budget = BrushBudget::default();
        for scale in [0.1, 1.0] {
            for every in [0.8, 2.0, 6.0] {
                let samples = trembling(scale, every);
                let at = |n: usize, finished: bool| {
                    condition(&samples[..n], Conditioning { smoothing: 0.6, stabiliser: 1.0, finished, unit: scale }, &budget)
                };
                let whole = at(samples.len(), true);
                let mut most: f64 = 0.0;
                for n in (8..samples.len()).step_by(3) {
                    let live = at(n, false);
                    let pen = samples[n - 1].point;
                    assert_eq!(live.last().unwrap().point, pen, "the ink ends under the pen");
                    assert_eq!(live, at(n, true), "lifting the pen changes nothing");
                    for ink in &live {
                        if (ink.point - pen).hypot() < 4.0 * scale {
                            continue;
                        }
                        let off = whole
                            .windows(2)
                            .map(|w| crate::edit::dist_to_segment(ink.point, w[0].point, w[1].point))
                            .fold(f64::INFINITY, f64::min);
                        most = most.max(off / scale);
                    }
                }
                assert!(most < 2.4, "{scale} to the pixel, every {every}: ink stirred by {most:.2} px");
            }
        }
    }

    /// Lifting the pointer adds the stretch from the ink to the pointer and
    /// leaves every stabilised point where it was.
    #[test]
    fn catching_up_only_adds_to_a_stabilised_stroke() {
        let samples = by_hand(150);
        for strength in [0.3, 0.6, 1.0] {
            let live = stabilise_live(&samples, strength, false);
            let lifted = stabilise(&samples, strength);
            assert_eq!(&lifted[..live.len()], &live[..], "at {strength}");
            assert_eq!(lifted.last().unwrap().point, samples.last().unwrap().point);
            // No longer a leap than the lag it makes up, and never backwards
            // in time, which a speed-driven width reads.
            assert!(lifted.windows(2).all(|w| w[1].time >= w[0].time));
            let gap = (samples.last().unwrap().point - live.last().unwrap().point).hypot();
            let added: f64 = lifted[live.len() - 1..].windows(2).map(|w| (w[1].point - w[0].point).hypot()).sum();
            assert!(added < gap * 1.6, "{added:.1} of ink to close a gap of {gap:.1}");
        }
    }

    /// The Taper setting still means something at every value: more of it is a
    /// longer point, and it grows with the brush rather than with the stroke.
    #[test]
    fn the_point_is_as_long_as_the_brush_says() {
        let at = |taper: f64, width: f64| BrushProfile { taper, width, ..BrushProfile::default() }.taper_length();
        assert_eq!(at(0.0, 10.0), 0.0);
        assert!(at(0.5, 10.0) > at(0.12, 10.0) && at(0.12, 10.0) > at(0.05, 10.0));
        assert!((at(0.12, 20.0) - 2.0 * at(0.12, 10.0)).abs() < 1e-9);
    }

    /// A pen tap that trembles by a pixel is still a dot the size of the
    /// brush, not a sliver between two tapers.
    #[test]
    fn a_trembling_tap_is_still_a_dot() {
        let samples = drag(Point::ZERO, Point::new(1.0, 0.0), 4);
        let profile = BrushProfile { width: 10.0, response: WidthResponse::Uniform, ..BrushProfile::default() };
        let b = fluid_outline(&samples, &profile, &BrushBudget::default()).path.bounding_box();
        assert!((b.width() - 10.0).abs() < 0.1 && (b.height() - 10.0).abs() < 0.1, "{b:?}");
    }

    /// A slow S by a hand that trembles, `scale` units to the screen pixel,
    /// reported every `every` pixels or so, each report on a whole pixel.
    fn trembling(scale: f64, every: f64) -> Vec<StrokeSample> {
        let count = (320.0 / every) as usize;
        (0..=count)
            .map(|i| {
                let x = i as f64 * every;
                let shake = 1.5 * (x * 0.55).sin() + 0.8 * (x * 0.9 + 1.0).cos();
                let y = 70.0 * (x * 0.0196).sin() + shake;
                StrokeSample::with_pressure(Point::new(x.round() * scale, y.round() * scale), 0.6 + 0.1 * (x * 0.7).sin(), x * 0.004)
            })
            .collect()
    }

    /// How far the ink is from the S the hand meant, in screen pixels, away
    /// from the ends, and how sharply it turns between points a pixel apart.
    fn unsteadiness(ink: &[StrokeSample], scale: f64) -> (f64, f64) {
        let inner: Vec<Point> = ink.iter().map(|s| (s.point.to_vec2() / scale).to_point()).filter(|p| p.x > 30.0 && p.x < 290.0).collect();
        let off = inner.iter().map(|p| (p.y - 70.0 * (p.x * 0.0196).sin()).abs()).fold(0.0, f64::max);
        let turn = inner
            .windows(3)
            .map(|w| {
                let (a, b) = (w[1] - w[0], w[2] - w[1]);
                a.cross(b).atan2(a.dot(b)).abs()
            })
            .fold(0.0, f64::max);
        (off, turn)
    }

    /// **A trembling hand draws a smooth line, at every zoom and however
    /// often the pen reports** (user 2026-12-25: "the paint brush is very
    /// jittery; make it very smooth and easy to draw").
    #[test]
    fn a_trembling_hand_draws_a_smooth_line_at_any_zoom_and_speed() {
        let budget = BrushBudget::default();
        for scale in [0.1, 1.0, 5.0] {
            for every in [0.8, 2.0, 6.0] {
                let samples = trembling(scale, every);
                let how = |stabiliser: f64| Conditioning { smoothing: 0.6, stabiliser, finished: true, unit: scale };
                let (off, turn) = unsteadiness(&condition(&samples, how(1.0), &budget), scale);
                assert!(off < 2.5 && turn < 0.06, "steadied, {scale} to the pixel, every {every}: {off:.2} off, turns {turn:.3}");
                // The Stabiliser needs no help from Smoothing to do it.
                let alone = Conditioning { smoothing: 0.12, ..how(1.0) };
                let (off, turn) = unsteadiness(&condition(&samples, alone, &budget), scale);
                assert!(off < 2.5 && turn < 0.2, "stabiliser alone, {scale} to the pixel, every {every}: {off:.2} off, turns {turn:.3}");
                // Smoothing alone still takes the pixel steps out.
                let (_, turn) = unsteadiness(&condition(&samples, how(0.0), &budget), scale);
                assert!(turn < 0.35, "smoothed, {scale} to the pixel, every {every}: turns {turn:.3}");
            }
        }
        // The same hand at another zoom leaves the same line on the screen.
        let on_screen = |scale: f64| -> Vec<Point> {
            condition(&trembling(scale, 2.0), Conditioning { smoothing: 0.6, stabiliser: 1.0, finished: true, unit: scale }, &budget)
                .iter()
                .map(|s| (s.point.to_vec2() / scale).to_point())
                .collect()
        };
        for (a, b) in on_screen(1.0).iter().zip(&on_screen(0.1)) {
            assert!((*a - *b).hypot() < 0.02, "{a:?} against {b:?}");
        }
    }

    /// How tall the zig-zag of `ink` still is, away from its ends.
    fn zigzag_left(ink: &[StrokeSample], scale: f64) -> f64 {
        let y = ink.iter().filter(|s| (20.0..100.0).contains(&(s.point.x / scale))).map(|s| s.point.y / scale);
        let (low, high) = y.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), y| (a.min(y), b.max(y)));
        high - low
    }

    /// **The Stabiliser lets a small zig-zag through; Smoothing is what rounds
    /// it** (user 2026-12-25: "the stabiliser is not allowing me to draw small
    /// zig zag lines, that is smoothing's job").
    #[test]
    fn a_small_zigzag_survives_the_stabiliser_and_is_rounded_by_smoothing() {
        let budget = BrushBudget::default();
        for scale in [0.1, 1.0, 5.0] {
            for every in [1.0, 2.0] {
                for (tall, across) in [(8.0, 8.0), (12.0, 10.0), (20.0, 12.0)] {
                    // `tall` pixels from peak to peak, `across` from one to the next.
                    let samples: Vec<StrokeSample> = (0..=(120.0 / every) as usize)
                        .map(|i| {
                            let x = i as f64 * every;
                            let up = 1.0 - ((x / across) % 2.0 - 1.0).abs();
                            StrokeSample::new(Point::new(x * scale, up * tall * scale), x * 0.01)
                        })
                        .collect();
                    let left = |smoothing: f64, stabiliser: f64| {
                        zigzag_left(&condition(&samples, Conditioning { smoothing, stabiliser, finished: true, unit: scale }, &budget), scale)
                    };
                    let what = format!("{tall} by {across}, {scale} to the pixel, every {every}");
                    let plain = left(0.12, 0.0);
                    for (stabiliser, least) in [(0.27, 0.9), (0.6, 0.8), (1.0, 0.8)] {
                        let steadied = left(0.12, stabiliser);
                        assert!(steadied > plain * least, "{what}, stabiliser {stabiliser}: {steadied:.1} of {plain:.1}");
                    }
                    assert!(plain > tall * 0.7, "{what}, hardly smoothed: {plain:.1}");
                    assert!(left(1.0, 0.0) < tall * 0.55, "{what}, smoothed: {:.1}", left(1.0, 0.0));
                }
            }
        }
    }

    /// A stroke as short as an eyelash keeps its bend under the heaviest
    /// steadying, both its ends where the hand put them.
    #[test]
    fn a_short_flick_keeps_its_shape() {
        let samples: Vec<StrokeSample> = (0..=14)
            .map(|i| {
                let t = f64::from(i) / 14.0;
                StrokeSample::new(Point::new(24.0 * t, -9.0 * (std::f64::consts::PI * t).sin()), t * 0.1)
            })
            .collect();
        let ink = condition(&samples, Conditioning { smoothing: 0.6, stabiliser: 1.0, finished: true, unit: 1.0 }, &BrushBudget::default());
        assert_eq!(ink[0].point, samples[0].point);
        assert!((ink.last().unwrap().point - samples.last().unwrap().point).hypot() < 1e-6);
        let top = ink.iter().map(|s| -s.point.y).fold(0.0, f64::max);
        assert!(top > 6.5, "the bend went from 9 to {top:.1}");
        assert!(ink.windows(2).all(|w| w[1].time >= w[0].time - 1e-9), "never backwards in time");
    }

    /// The odd inputs: nothing, a tap, a pen that never moved, a jump.
    #[test]
    fn steadying_survives_any_input() {
        let budget = BrushBudget::default();
        for finished in [false, true] {
            let how = Conditioning { smoothing: 1.0, stabiliser: 1.0, finished, unit: 1.0 };
            assert!(condition(&[], how, &budget).is_empty());
            let still = vec![StrokeSample::new(Point::new(2.0, 2.0), 0.0); 30];
            for count in [1, 2, 3, 30] {
                let ink = condition(&still[..count], how, &budget);
                assert!(!ink.is_empty() && ink.iter().all(|s| (s.point - still[0].point).hypot() < 1e-9));
            }
            let jump = [StrokeSample::new(Point::ZERO, 0.0), StrokeSample::new(Point::new(9000.0, 0.0), 0.0), StrokeSample::new(Point::ZERO, 0.0)];
            assert!(condition(&jump, how, &budget).iter().all(|s| s.point.is_finite() && s.time.is_finite()));
        }
    }

    /// **Smooth, Straighten and Curvier on a stroke drawn with a steadied
    /// brush** (user 2026-12-25: "not working"). They ran the stabiliser over
    /// the stroke again with every press, which shrank its bends.
    #[test]
    fn reshaping_a_steadied_stroke_keeps_its_bends() {
        let tall = |s: &BrushSpine| s.outline().bounding_box().height();
        for unit in [0.0, 0.25, 1.0] {
            let scale = if unit > 0.0 { unit } else { 1.0 };
            let profile = BrushProfile {
                width: 4.0 * scale,
                response: WidthResponse::Uniform,
                smoothing: 0.6,
                stabiliser: 1.0,
                unit,
                ..BrushProfile::default()
            };
            let drawn = BrushSpine::new(trembling(scale, 2.0), profile);
            let (mut smooth, mut straight) = (drawn.clone(), drawn.clone());
            for _ in 0..3 {
                smooth = smooth.smoothed(0.5).0;
                straight = straight.straightened(0.5).0;
            }
            assert!(tall(&smooth) > tall(&drawn) * 0.85, "unit {unit}, Smooth: {:.1} from {:.1}", tall(&smooth), tall(&drawn));
            assert!(tall(&straight) > tall(&drawn) * 0.9, "unit {unit}, Straighten: {:.1} from {:.1}", tall(&straight), tall(&drawn));
            let bent = drawn.curvier(0.4).0;
            assert!(tall(&bent) > tall(&drawn) * 1.25, "unit {unit}, Curvier: {:.1} from {:.1}", tall(&bent), tall(&drawn));
            // At no strength to speak of, the stroke stays the stroke drawn.
            let (a, b) = (drawn.outline().bounding_box(), drawn.straightened(0.0).0.outline().bounding_box());
            assert!((a.y0 - b.y0).abs() < 2.0 * scale && (a.x1 - b.x1).abs() < 2.0 * scale, "{a:?} and {b:?}");
        }
    }

    /// Off is off: a stabiliser at zero must hand back exactly what it was
    /// given, or every brush pays for a feature nobody switched on.
    #[test]
    fn a_stabiliser_at_zero_changes_nothing() {
        let samples = drag(Point::ZERO, Point::new(50.0, 20.0), 40);
        assert_eq!(stabilise(&samples, 0.0), samples);

        // And it survives the degenerate inputs every filter here has to.
        assert!(stabilise(&[], 1.0).is_empty());
        assert_eq!(stabilise(&samples[..1], 1.0).len(), 1);
        assert_eq!(stabilise(&samples[..2], 1.0).len(), 2);
        let stacked = vec![StrokeSample::new(Point::new(2.0, 2.0), 0.0); 30];
        assert_eq!(stabilise(&stacked, 1.0).len(), 30);
    }

    /// The two dials are different dials. Smoothing cannot lag — it sees both
    /// sides — and the stabiliser is exactly a lag, so a stroke run through
    /// each comes out differently.
    #[test]
    fn the_stabiliser_and_smoothing_are_not_the_same_filter() {
        let samples: Vec<StrokeSample> = (0..120)
            .map(|i| {
                let t = i as f64;
                StrokeSample::new(Point::new(t * 3.0, (t * 1.3).sin() * 12.0), t * 0.01)
            })
            .collect();
        let budget = BrushBudget::default();

        let smoothed = condition(&samples, Conditioning::smoothing(0.9), &budget);
        let steadied = condition(
            &samples,
            Conditioning {
                smoothing: 0.0,
                stabiliser: 0.9,
                finished: true,
                unit: 0.0,
            },
            &budget,
        );
        assert_ne!(
            smoothed, steadied,
            "the two settings must not be one setting twice"
        );

        // Both still start and end where the stroke did.
        for run in [&smoothed, &steadied] {
            assert_eq!(run.first().unwrap().point, samples.first().unwrap().point);
            assert!(
                (run.last().unwrap().point - samples.last().unwrap().point).hypot() < 1e-9,
                "a conditioned stroke must still end at the pointer"
            );
        }
    }

    #[test]
    fn no_smoothing_changes_nothing() {
        let samples = drag(Point::ZERO, Point::new(50.0, 20.0), 12);
        assert_eq!(smooth_samples(&samples, 0.0), samples);
    }

    // -- centreline ---------------------------------------------------------

    /// The reason for choosing Catmull-Rom over a fit: it cannot overshoot.
    /// CP-1.1c found kurbo's fitter turning a path spanning -5..105 into one
    /// spanning -5..1071 on input that was not smooth, and freehand input
    /// never is.
    #[test]
    fn the_centreline_passes_through_its_points_and_never_overshoots() {
        let points = vec![
            Point::new(0.0, 0.0),
            Point::new(10.0, 40.0),
            Point::new(20.0, 0.0),
            Point::new(30.0, 40.0),
            Point::new(40.0, 0.0),
        ];
        let path = catmull_rom(&points);
        let bounds = path.bounding_box();

        assert!(
            bounds.x0 >= -1.0 && bounds.x1 <= 41.0,
            "x should stay near the input range, got {bounds:?}"
        );
        assert!(
            bounds.y0 >= -12.0 && bounds.y1 <= 52.0,
            "y may overshoot a little at a cusp but not wildly, got {bounds:?}"
        );

        // And it is made of curves, not a polyline.
        assert!(
            path.elements()
                .iter()
                .any(|e| matches!(e, kurbo::PathEl::CurveTo(..))),
            "the centreline should be curved"
        );
    }

    #[test]
    fn a_two_point_centreline_is_a_line_and_a_one_point_one_is_empty_of_segments() {
        let line = catmull_rom(&[Point::ZERO, Point::new(5.0, 5.0)]);
        assert_eq!(line.segments().count(), 1);

        let dot = catmull_rom(&[Point::ZERO]);
        assert_eq!(dot.segments().count(), 0);

        assert!(catmull_rom(&[]).elements().is_empty());
    }

    // -- the fluid brush ----------------------------------------------------

    #[test]
    fn a_fluid_stroke_is_a_closed_filled_outline() {
        let samples = drag(Point::ZERO, Point::new(100.0, 0.0), 60);
        let out = fluid_outline(&samples, &BrushProfile::default(), &BrushBudget::default());

        assert!(out.is_exact());
        assert!(
            out.path
                .elements()
                .iter()
                .any(|e| matches!(e, kurbo::PathEl::ClosePath)),
            "a brush stroke is a filled outline, so it must close"
        );

        let bounds = out.path.bounding_box();
        assert!(
            bounds.width() >= 99.0,
            "it should span the drag: {bounds:?}"
        );
        assert!(bounds.height() > 0.0, "and have width");
    }

    /// The whole point of a *fluid* brush: a fast stroke is thinner than a
    /// slow one drawn over the same distance.
    #[test]
    fn a_fast_stroke_comes_out_thinner_than_a_slow_one() {
        let profile = BrushProfile {
            taper: 0.0,
            smoothing: 0.0,
            response: WidthResponse::Speed {
                reference_speed: 500.0,
            },
            ..BrushProfile::default()
        };

        let make = |seconds: f64| -> f64 {
            let samples: Vec<StrokeSample> = (0..80)
                .map(|i| {
                    let t = i as f64 / 79.0;
                    StrokeSample::new(Point::new(t * 200.0, 0.0), t * seconds)
                })
                .collect();
            fluid_outline(&samples, &profile, &BrushBudget::default())
                .path
                .bounding_box()
                .height()
        };

        let slow = make(4.0); // 50 units/s
        let fast = make(0.2); // 1000 units/s

        assert!(
            fast < slow * 0.75,
            "a fast stroke should be markedly thinner: fast {fast:.2} vs slow {slow:.2}"
        );
        assert!(fast > 0.0, "but never vanish");
    }

    #[test]
    fn pressure_drives_the_width_when_the_device_reports_it() {
        let profile = BrushProfile {
            response: WidthResponse::PRESSURE,
            taper: 0.0,
            smoothing: 0.0,
            width: 20.0,
            min_ratio: 0.1,
            ..BrushProfile::default()
        };

        let at = |pressure: f64| -> f64 {
            let samples: Vec<StrokeSample> = (0..40)
                .map(|i| {
                    let t = i as f64 / 39.0;
                    StrokeSample::with_pressure(Point::new(t * 100.0, 0.0), pressure, t)
                })
                .collect();
            fluid_outline(&samples, &profile, &BrushBudget::default())
                .path
                .bounding_box()
                .height()
        };

        assert!(
            at(1.0) > at(0.5) * 1.5,
            "full pressure must be clearly fatter"
        );
        assert!(at(0.0) > 0.0, "and zero pressure still leaves a mark");
    }

    // -- tip shapes -----------------------------------------------------

    /// The default tip must reproduce exactly what the outline always did
    /// before tip shapes existed: full width, from every direction.
    #[test]
    fn round_tip_is_the_old_stroke() {
        for tangent in [Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0), Vec2::new(3.0, -4.0)] {
            assert_eq!(TipShape::Round.across(20.0, tangent), 20.0);
        }
    }

    /// A chisel nib is thin along its own edge and wide across its face —
    /// the whole point of one, and why a calligraphy pen thickens as it
    /// turns.
    #[test]
    fn a_chisel_is_thin_along_its_nib_and_wide_across_it() {
        // Pinned to full viscosity: this test is about the tip's shape, not
        // about pooling, and pooling would blur the exact widths it checks.
        let profile = BrushProfile {
            width: 20.0,
            response: WidthResponse::Uniform,
            smoothing: 0.0,
            taper: 0.0,
            viscosity: 1.0,
            tip: TipShape::Chisel {
                angle: 0.0,
                thickness: 0.2,
            },
            ..BrushProfile::default()
        };

        let horizontal = drag(Point::new(0.0, 0.0), Point::new(200.0, 0.0), 40);
        let height = fluid_outline(&horizontal, &profile, &BrushBudget::default())
            .path
            .bounding_box()
            .height();
        assert!(
            (height - 4.0).abs() <= 1.0,
            "a horizontal stroke should be thin along the nib: {height:.2}"
        );

        let vertical = drag(Point::new(0.0, 0.0), Point::new(0.0, 200.0), 40);
        let width = fluid_outline(&vertical, &profile, &BrushBudget::default())
            .path
            .bounding_box()
            .width();
        assert!(
            (width - 20.0).abs() <= 1.0,
            "a vertical stroke should be wide across the nib: {width:.2}"
        );
    }

    /// A square tip has a straight-sided cap, unlike a round tip's curve —
    /// a genuinely different shape at the corner, not just a different
    /// radius.
    ///
    /// `append_cap`'s existing semicircle (reused here for `Round`, and the
    /// convention `append_square_cap` matches for `Square`) is built from
    /// `centre`, `from` and `to` alone, with no notion of which side of the
    /// chord is "outward" along the stroke — for a straight drag it bulges
    /// toward the body rather than past the end. `append_square_cap` follows
    /// the same `out`/`across` construction so the two caps stay consistent
    /// with one another, which means the straight-sided square cap cuts its
    /// corner *harder* than the round one does, not softer. A point just
    /// inside the round curve's corner, short of where the square tip's
    /// straight side already ends the shape, tells the two apart.
    #[test]
    fn a_square_tip_has_square_ends() {
        // Pinned to full viscosity for the same reason as the chisel test
        // above: this checks the cap's exact shape.
        let width = 20.0;
        let samples = drag(Point::new(0.0, 0.0), Point::new(100.0, 0.0), 40);
        let end = samples.last().expect("at least one sample").point;
        // A quarter width in from the very end, and just short of the full
        // half-width out to the side.
        let probe = Point::new(end.x - 0.25 * width, end.y + 0.49 * width);

        let profile_of = |tip: TipShape| BrushProfile {
            width,
            response: WidthResponse::Uniform,
            smoothing: 0.0,
            taper: 0.0,
            viscosity: 1.0,
            tip,
            ..BrushProfile::default()
        };

        let square =
            fluid_outline(&samples, &profile_of(TipShape::Square), &BrushBudget::default());
        let round = fluid_outline(&samples, &profile_of(TipShape::Round), &BrushBudget::default());

        assert!(
            crate::fill_contains(&round.path, probe, crate::FillMode::NonZero),
            "the round tip's curve should not have pulled in this far yet"
        );
        assert!(
            !crate::fill_contains(&square.path, probe, crate::FillMode::NonZero),
            "the square tip's straight side should already have cut this corner"
        );
    }

    /// A tap with no drag should leave a dot, as Animate does — not nothing.
    #[test]
    fn a_single_tap_paints_a_dot() {
        let samples = vec![StrokeSample::new(Point::new(5.0, 5.0), 0.0)];
        let out = fluid_outline(&samples, &BrushProfile::default(), &BrushBudget::default());

        assert!(
            !out.path.elements().is_empty(),
            "a tap should paint something"
        );
        let bounds = out.path.bounding_box();
        assert!(bounds.width() > 0.0 && bounds.height() > 0.0);
    }

    /// **A viscous brush does not spread.** The complaint this answers: a
    /// finished stroke looked as though the paint had run outwards a little
    /// after it was drawn. That spread is the outline curve bulging past the
    /// offsets it was built from, worst where a hand wobbles — so a wobbly
    /// stroke drawn thick must cover *less* ground than the same stroke drawn
    /// thin, while still being the same stroke down the middle.
    #[test]
    fn a_viscous_brush_spreads_less_than_a_runny_one() {
        // A deliberately shaky stroke, which is what freehand input is.
        let samples: Vec<StrokeSample> = (0..120)
            .map(|i| {
                let t = i as f64;
                StrokeSample::new(
                    Point::new(t * 4.0, (t * 0.9).sin() * 26.0 + (t * 2.3).sin() * 9.0),
                    t * 0.02,
                )
            })
            .collect();

        let area_of = |viscosity: f64| -> f64 {
            let profile = BrushProfile {
                width: 26.0,
                taper: 0.0,
                smoothing: 0.0,
                response: WidthResponse::Uniform,
                viscosity,
                ..BrushProfile::default()
            };
            let out = fluid_outline(&samples, &profile, &BrushBudget::default());
            shoelace_area(&out.path)
        };

        let runny = area_of(0.0);
        let thick = area_of(1.0);
        assert!(
            thick < runny,
            "a viscous stroke should cover less ground: thick {thick:.0} against runny {runny:.0}"
        );
        // And it is still the same stroke, not a shrivelled one.
        assert!(
            thick > runny * 0.75,
            "viscosity must hold the edge, not eat the stroke: {thick:.0} against {runny:.0}"
        );
    }

    /// **Paint pools where the brush lingers.** A slow-moving stroke leaves
    /// more ink behind than the same stroke drawn fast, at low viscosity; full
    /// viscosity holds the drawn width regardless of speed.
    #[test]
    fn viscosity_pools_paint_where_the_brush_lingers() {
        // 150 samples at 2-unit steps along x, timed to move at 60 u/s.
        let samples: Vec<StrokeSample> = (0..150)
            .map(|i| {
                let t = i as f64;
                StrokeSample::new(Point::new(t * 2.0, 0.0), t * (2.0 / 60.0))
            })
            .collect();

        let area_of = |viscosity: f64| -> f64 {
            let profile = BrushProfile {
                width: 20.0,
                response: WidthResponse::Uniform,
                smoothing: 0.0,
                taper: 0.0,
                viscosity,
                ..BrushProfile::default()
            };
            let out = fluid_outline(&samples, &profile, &BrushBudget::default());
            shoelace_area(&out.path)
        };

        let area0 = area_of(0.0);
        let area_half = area_of(0.5);
        let area1 = area_of(1.0);

        assert!(
            area0 >= 1.35 * area1,
            "a lingering stroke should pool visibly: area0 {area0:.1} area1 {area1:.1}"
        );
        assert!(
            area1 < area_half && area_half < area0,
            "pooling should grow monotonically as viscosity drops: area1 {area1:.1} area_half {area_half:.1} area0 {area0:.1}"
        );
    }

    /// A fast stroke has nowhere to linger, so it barely pools even at zero
    /// viscosity.
    #[test]
    fn a_fast_stroke_barely_pools() {
        // The same stroke as `viscosity_pools_paint_where_the_brush_lingers`,
        // but timed to move at 2000 u/s instead of 60 u/s.
        let samples: Vec<StrokeSample> = (0..150)
            .map(|i| {
                let t = i as f64;
                StrokeSample::new(Point::new(t * 2.0, 0.0), t * (2.0 / 2000.0))
            })
            .collect();

        let area_of = |viscosity: f64| -> f64 {
            let profile = BrushProfile {
                width: 20.0,
                response: WidthResponse::Uniform,
                smoothing: 0.0,
                taper: 0.0,
                viscosity,
                ..BrushProfile::default()
            };
            let out = fluid_outline(&samples, &profile, &BrushBudget::default());
            shoelace_area(&out.path)
        };

        let area0 = area_of(0.0);
        let area1 = area_of(1.0);
        assert!(
            (area0 / area1 - 1.0).abs() < 0.03,
            "a fast stroke should barely pool: area0 {area0:.1} area1 {area1:.1}"
        );
    }

    /// At full viscosity, the drawn width is kept exactly — no pooling, even
    /// on a stroke slow enough to pool heavily at low viscosity.
    #[test]
    fn full_viscosity_keeps_the_drawn_width() {
        let samples: Vec<StrokeSample> = (0..150)
            .map(|i| {
                let t = i as f64;
                StrokeSample::new(Point::new(t * 2.0, 0.0), t * (2.0 / 60.0))
            })
            .collect();
        let profile = BrushProfile {
            width: 20.0,
            response: WidthResponse::Uniform,
            smoothing: 0.0,
            taper: 0.0,
            viscosity: 1.0,
            ..BrushProfile::default()
        };
        let out = fluid_outline(&samples, &profile, &BrushBudget::default());
        let height = out.path.bounding_box().height();
        assert!(
            (height - 20.0).abs() <= 0.5,
            "full viscosity should keep exactly the drawn width, got {height:.2}"
        );
    }

    /// Viscosity changes the silhouette and nothing else: the stroke still
    /// runs from where it was started to where it was let go.
    #[test]
    fn viscosity_does_not_move_the_stroke() {
        let samples = drag(Point::new(10.0, 10.0), Point::new(210.0, 90.0), 40);
        let bounds_at = |viscosity: f64| {
            let profile = BrushProfile {
                viscosity,
                taper: 0.0,
                ..BrushProfile::default()
            };
            fluid_outline(&samples, &profile, &BrushBudget::default())
                .path
                .bounding_box()
        };
        let runny = bounds_at(0.0);
        let thick = bounds_at(1.0);

        // The ends are pinned, so the extremes agree to within the cap.
        assert!((runny.x0 - thick.x0).abs() < 2.0, "{runny:?} {thick:?}");
        assert!((runny.x1 - thick.x1).abs() < 2.0, "{runny:?} {thick:?}");
    }

    /// A tension of zero cannot bulge at all: every handle collapses and the
    /// curve is the polyline through its points.
    #[test]
    fn a_slack_tension_is_the_polyline_through_the_points() {
        let points = vec![
            Point::new(0.0, 0.0),
            Point::new(10.0, 40.0),
            Point::new(20.0, 0.0),
            Point::new(30.0, 40.0),
        ];
        let tight = catmull_rom_tense(&points, 0.0).bounding_box();
        assert!(
            tight.y0 >= -1e-9 && tight.y1 <= 40.0 + 1e-9,
            "a slack curve must stay inside its own points: {tight:?}"
        );

        // And the free one is allowed to swing wider, which is the difference
        // viscosity turns.
        let free = catmull_rom_tense(&points, 1.0).bounding_box();
        assert!(free.y0 <= tight.y0 && free.y1 >= tight.y1);
    }

    /// **One end tapered, the other not** — the calligraphic mark the brush
    /// options offer, and the thing a single taper setting could not express.
    #[test]
    fn a_stroke_can_taper_at_one_end_only() {
        let samples = drag(Point::ZERO, Point::new(200.0, 0.0), 100);
        let extent_near = |out: &BrushOutput, x: f64| -> f64 {
            let ys: Vec<f64> = out
                .path
                .elements()
                .iter()
                .filter_map(|e| match e {
                    kurbo::PathEl::MoveTo(p)
                    | kurbo::PathEl::LineTo(p)
                    | kurbo::PathEl::CurveTo(_, _, p) => Some(*p),
                    _ => None,
                })
                .filter(|p| (p.x - x).abs() < 5.0)
                .map(|p| p.y)
                .collect();
            match (
                ys.iter().cloned().fold(f64::INFINITY, f64::min),
                ys.iter().cloned().fold(f64::NEG_INFINITY, f64::max),
            ) {
                (lo, hi) if lo.is_finite() && hi.is_finite() => hi - lo,
                _ => 0.0,
            }
        };
        let build = |ends: TaperEnds| {
            fluid_outline(
                &samples,
                &BrushProfile {
                    taper: 0.3,
                    taper_ends: ends,
                    smoothing: 0.0,
                    response: WidthResponse::Uniform,
                    width: 20.0,
                    ..BrushProfile::default()
                },
                &BrushBudget::default(),
            )
        };

        let end_only = build(TaperEnds::End);
        assert!(
            extent_near(&end_only, 198.0) < extent_near(&end_only, 100.0) * 0.7,
            "tapering the end should narrow it"
        );
        assert!(
            extent_near(&end_only, 2.0) > extent_near(&end_only, 100.0) * 0.8,
            "and must leave the start at full width"
        );

        let start_only = build(TaperEnds::Start);
        assert!(
            extent_near(&start_only, 2.0) < extent_near(&start_only, 100.0) * 0.7,
            "tapering the start should narrow it"
        );
        assert!(
            extent_near(&start_only, 198.0) > extent_near(&start_only, 100.0) * 0.8,
            "and must leave the end at full width"
        );

        let neither = build(TaperEnds::Neither);
        assert!(
            extent_near(&neither, 2.0) > extent_near(&neither, 100.0) * 0.8
                && extent_near(&neither, 198.0) > extent_near(&neither, 100.0) * 0.8,
            "neither end should narrow"
        );
    }

    #[test]
    fn tapered_ends_are_narrower_than_the_middle() {
        let profile = BrushProfile {
            taper: 0.25,
            smoothing: 0.0,
            response: WidthResponse::Uniform,
            width: 20.0,
            ..BrushProfile::default()
        };
        let samples = drag(Point::ZERO, Point::new(200.0, 0.0), 100);
        let out = fluid_outline(&samples, &profile, &BrushBudget::default());

        // Sample the outline's vertical extent near an end and in the middle.
        let extent_near = |x: f64| -> f64 {
            let ys: Vec<f64> = out
                .path
                .elements()
                .iter()
                .filter_map(|e| match e {
                    kurbo::PathEl::MoveTo(p)
                    | kurbo::PathEl::LineTo(p)
                    | kurbo::PathEl::CurveTo(_, _, p) => Some(*p),
                    _ => None,
                })
                .filter(|p| (p.x - x).abs() < 5.0)
                .map(|p| p.y)
                .collect();
            match (
                ys.iter().cloned().fold(f64::INFINITY, f64::min),
                ys.iter().cloned().fold(f64::NEG_INFINITY, f64::max),
            ) {
                (lo, hi) if lo.is_finite() && hi.is_finite() => hi - lo,
                _ => 0.0,
            }
        };

        assert!(
            extent_near(2.0) < extent_near(100.0),
            "the start should be narrower than the middle"
        );
        assert!(
            extent_near(198.0) < extent_near(100.0),
            "and so should the end"
        );
    }

    // -- pattern and art brushes -------------------------------------------

    #[test]
    fn a_pattern_brush_repeats_its_source_along_the_stroke() {
        let stroke = catmull_rom(&[
            Point::new(0.0, 0.0),
            Point::new(50.0, 0.0),
            Point::new(100.0, 0.0),
        ]);
        let out = stamp_along(
            &stroke,
            &unit_square(),
            PatternFit::Repeat { spacing: 10.0 },
            &BrushBudget::default(),
        );

        assert!(out.is_exact());
        assert_eq!(
            out.stamps, 11,
            "100 units at 10 apart, inclusive of both ends"
        );

        let bounds = out.path.bounding_box();
        assert!(
            bounds.width() >= 100.0,
            "the stamps should span the stroke: {bounds:?}"
        );
    }

    /// A stamp must turn to follow the stroke, or a pattern brush is just a
    /// row of identical shapes.
    #[test]
    fn stamps_rotate_to_follow_the_tangent() {
        // A stroke going straight down, so a source that is wide in x should
        // come out tall in y.
        let stroke = catmull_rom(&[
            Point::new(0.0, 0.0),
            Point::new(0.0, 50.0),
            Point::new(0.0, 100.0),
        ]);
        let source = kurbo::Rect::new(-10.0, -1.0, 10.0, 1.0).to_path(1e-9);

        let out = stamp_along(
            &stroke,
            &source,
            PatternFit::Repeat { spacing: 25.0 },
            &BrushBudget::default(),
        );
        let bounds = out.path.bounding_box();

        assert!(
            bounds.width() < 5.0,
            "a 20-wide source on a vertical stroke should be narrow in x: {bounds:?}"
        );
        assert!(bounds.height() > 100.0, "and tall in y: {bounds:?}");
    }

    #[test]
    fn an_art_brush_stretches_one_copy_over_the_whole_stroke() {
        let stroke = catmull_rom(&[
            Point::new(0.0, 0.0),
            Point::new(60.0, 0.0),
            Point::new(120.0, 0.0),
        ]);
        let out = stamp_along(
            &stroke,
            &unit_square(),
            PatternFit::Stretch,
            &BrushBudget::default(),
        );

        assert_eq!(out.stamps, 1, "an art brush places exactly one stamp");
        let bounds = out.path.bounding_box();
        assert!(
            bounds.width() >= 118.0,
            "the single copy should be stretched to the stroke: {bounds:?}"
        );
        assert!(
            (bounds.height() - 10.0).abs() < 1.0,
            "and keep its own thickness: {bounds:?}"
        );
    }

    /// On a curved stroke the artwork curves with it, its middle on the line.
    #[test]
    fn an_art_brush_bends_along_the_stroke() {
        let points: Vec<Point> = (0..=60)
            .map(|i| {
                let t = f64::from(i) / 60.0;
                Point::new(300.0 * t, 80.0 * (t * 9.0).sin())
            })
            .collect();
        let stroke = catmull_rom(&points);
        let out = stamp_along(&stroke, &unit_square(), PatternFit::Stretch, &BrushBudget::default());
        // Every edge of it is half the source's height from the stroke.
        let half = unit_square().bounding_box().height() / 2.0;
        let mut seen = 0;
        kurbo::flatten(out.path.iter(), 0.1, |el| {
            if let kurbo::PathEl::MoveTo(p) | kurbo::PathEl::LineTo(p) = el {
                let d = stroke.segments().map(|s| kurbo::ParamCurveNearest::nearest(&s, p, 1e-3).distance_sq).fold(f64::INFINITY, f64::min).sqrt();
                assert!(d <= half + 1.0, "{p:?} is {d} from the stroke");
                seen += 1;
            }
        });
        assert!(seen > 50, "cut finely enough to bend: {seen}");
        let (stroke, art) = (stroke.bounding_box(), out.path.bounding_box());
        assert!((art.height() - stroke.height()).abs() < 2.0 * half + 2.0, "{art:?} for {stroke:?}");
    }

    /// A shaky hand round `corners`, joined by straight runs.
    fn shaky(corners: &[(f64, f64)]) -> BezPath {
        let mut points = Vec::new();
        for w in corners.windows(2) {
            for i in 0..40 {
                let t = f64::from(i) / 40.0;
                let j = points.len() as f64;
                let off = Vec2::new((j * 1.7).sin() * 1.2 + (j * 0.31).sin(), (j * 2.3).cos() * 1.2 + (j * 0.23).cos());
                points.push(Point::new(w[0].0 + (w[1].0 - w[0].0) * t, w[0].1 + (w[1].1 - w[0].1) * t) + off);
            }
        }
        catmull_rom(&points)
    }

    #[test]
    fn straightening_a_drawing_gives_straight_sides_and_sharp_corners() {
        let corners = [(0.0, 0.0), (200.0, 10.0), (150.0, 160.0), (10.0, 90.0), (0.0, 4.0)];
        let out = straighten_drawing(&shaky(&corners), 3.0);
        let lines: Vec<Point> = out
            .elements()
            .iter()
            .filter_map(|el| match el {
                kurbo::PathEl::MoveTo(p) | kurbo::PathEl::LineTo(p) => Some(*p),
                kurbo::PathEl::ClosePath => None,
                other => panic!("a side is still bent: {other:?}"),
            })
            .collect();
        assert_eq!(lines.len(), 5, "four sides: {lines:?}");
        assert!(matches!(out.elements().last(), Some(kurbo::PathEl::ClosePath)), "joined up");
        for (p, c) in lines.iter().zip(&corners[..4]) {
            assert!(p.distance(Point::new(c.0, c.1)) < 6.0, "{p:?} for {c:?}");
        }
    }

    #[test]
    fn straightening_keeps_a_curve_a_curve_and_a_line_one_line() {
        let wave: Vec<Point> = (0..=120)
            .map(|i| {
                let t = f64::from(i) / 120.0;
                Point::new(400.0 * t + (f64::from(i) * 2.1).sin(), 60.0 * (t * 9.0).sin() + (f64::from(i) * 1.3).cos())
            })
            .collect();
        let out = straighten_drawing(&catmull_rom(&wave), 3.0);
        assert!(out.elements().iter().any(|el| matches!(el, kurbo::PathEl::CurveTo(..))));
        for p in &wave {
            let d = out.segments().map(|s| kurbo::ParamCurveNearest::nearest(&s, *p, 1e-3).distance_sq).fold(f64::INFINITY, f64::min).sqrt();
            assert!(d < 12.0, "{p:?} is {d} from the curve drawn");
        }
        // A smooth wave grows no corners, tight at its crests or not, whatever
        // the hand's wobble.
        for (cycles, seed) in [(9.0, 0.0), (12.0, 1.0), (12.0, 2.0), (12.0, 3.0), (9.0, 4.0)] {
            let wave: Vec<Point> = (0..120)
                .map(|i| {
                    let (t, j) = (f64::from(i) / 119.0, f64::from(i) + seed * 37.0);
                    let off = Vec2::new((j * 2.1).sin() + (j * 0.7).sin(), (j * 1.3).cos() + (j * 0.9).sin());
                    Point::new(300.0 * t, 60.0 * (t * cycles).sin()) + off
                })
                .collect();
            let out = straighten_drawing(&catmull_rom(&gaussian_along(&wave, 4.0)), 3.0);
            let pieces: Vec<PathSeg> = out.segments().collect();
            for w in pieces.windows(2) {
                let (a, b) = (w[0].eval(1.0) - w[0].eval(0.9), w[1].eval(0.1) - w[1].eval(0.0));
                let turned = a.cross(b).atan2(a.dot(b)).abs();
                assert!(turned < 0.5, "a corner of {turned} in a wave of {cycles}, seed {seed}");
            }
        }
        assert_eq!(straighten_drawing(&shaky(&[(0.0, 0.0), (300.0, 40.0)]), 3.0).elements().len(), 2);
        // Nothing to straighten is left as it is.
        assert!(straighten_drawing(&BezPath::new(), 3.0).elements().is_empty());
    }

    // -- budgets ------------------------------------------------------------

    /// The requirement that matters: an absurd spacing must not try to place a
    /// million stamps. The spacing widens, the stroke still covers its length,
    /// and the caller is told.
    #[test]
    fn an_absurd_spacing_widens_rather_than_placing_a_million_stamps() {
        let stroke = catmull_rom(&[
            Point::new(0.0, 0.0),
            Point::new(5_000.0, 0.0),
            Point::new(10_000.0, 0.0),
        ]);
        let budget = BrushBudget::default();

        let started = Instant::now();
        let out = stamp_along(
            &stroke,
            &unit_square(),
            PatternFit::Repeat { spacing: 0.01 }, // asks for a million
            &budget,
        );
        let elapsed = started.elapsed();

        assert!(
            out.spacing_widened,
            "the budget should have widened the spacing"
        );
        assert!(
            out.stamps <= budget.max_stamps,
            "placed {} stamps against a budget of {}",
            out.stamps,
            budget.max_stamps
        );
        assert!(
            elapsed.as_millis() < 500,
            "a pathological request took {elapsed:?}; it must stay interactive"
        );

        // The whole stroke is still covered, which is why widening beats
        // truncating.
        let bounds = out.path.bounding_box();
        assert!(bounds.width() >= 9_900.0, "coverage: {bounds:?}");
    }

    /// The preview budget must be far cheaper than the real one, because it
    /// runs on every mouse move while the stroke is still being drawn.
    #[test]
    fn the_preview_budget_is_much_cheaper_than_the_committed_one() {
        let preview = BrushBudget::preview();
        let full = BrushBudget::default();

        assert!(preview.max_stamps * 10 <= full.max_stamps);
        assert!(preview.max_elements < full.max_elements);
        assert!(preview.min_spacing >= full.min_spacing);
    }

    #[test]
    fn an_element_budget_truncates_and_says_so() {
        let stroke = catmull_rom(&[
            Point::new(0.0, 0.0),
            Point::new(500.0, 0.0),
            Point::new(1000.0, 0.0),
        ]);
        let budget = BrushBudget {
            max_elements: 40,
            ..BrushBudget::default()
        };
        let out = stamp_along(
            &stroke,
            &unit_square(),
            PatternFit::Repeat { spacing: 5.0 },
            &budget,
        );

        assert!(out.truncated, "it should admit to cutting the stroke short");
        assert!(!out.is_exact());
        assert!(out.path.elements().len() <= budget.max_elements + 6);
    }

    // -- performance --------------------------------------------------------

    /// The stamping loop must not be quadratic in the stroke's segment count.
    /// A naive implementation asks the path for the point at each fraction,
    /// which re-measures every segment for every stamp; on a long stroke that
    /// is what freezes the window.
    #[test]
    fn stamping_stays_linear_as_the_stroke_gets_longer() {
        let build = |segments: usize| -> BezPath {
            let points: Vec<Point> = (0..segments)
                .map(|i| Point::new(i as f64 * 10.0, ((i % 7) as f64) * 4.0))
                .collect();
            catmull_rom(&points)
        };

        let time_for = |segments: usize| -> f64 {
            let stroke = build(segments);
            let started = Instant::now();
            let out = stamp_along(
                &stroke,
                &unit_square(),
                PatternFit::Repeat { spacing: 12.0 },
                &BrushBudget::default(),
            );
            assert!(out.stamps > 0);
            started.elapsed().as_secs_f64()
        };

        // Warm up, so the first measurement does not pay for lazy allocation.
        let _ = time_for(200);

        let small = time_for(400).max(1e-6);
        let large = time_for(1600).max(1e-6);

        // Four times the input should cost roughly four times as much, not
        // sixteen. A generous factor keeps this from failing on a busy machine
        // while still catching an accidental quadratic.
        assert!(
            large < small * 12.0,
            "4x the stroke took {:.1}x the time ({small:.6}s -> {large:.6}s); \
             the arc-length table is probably being rebuilt per stamp",
            large / small
        );
    }

    /// A whole drawing's worth of pattern strokes has to stay well inside a
    /// frame budget, or the application stops being usable exactly when a
    /// drawing gets interesting.
    #[test]
    fn hundreds_of_pattern_strokes_stay_within_a_frame_budget() {
        let source = unit_square();
        let budget = BrushBudget::default();

        let started = Instant::now();
        let mut total_stamps = 0usize;
        for stroke_index in 0..300 {
            let base = stroke_index as f64;
            let points: Vec<Point> = (0..40)
                .map(|i| {
                    let t = i as f64;
                    Point::new(t * 8.0, base * 3.0 + (t * 0.4).sin() * 20.0)
                })
                .collect();
            let out = stamp_along(
                &catmull_rom(&points),
                &source,
                PatternFit::Repeat { spacing: 8.0 },
                &budget,
            );
            total_stamps += out.stamps;
        }
        let elapsed = started.elapsed();

        assert!(total_stamps > 3_000, "the test should be doing real work");
        assert!(
            elapsed.as_millis() < 2_000,
            "300 pattern strokes ({total_stamps} stamps) took {elapsed:?}"
        );
    }

    /// A single very long stroke — the pasteboard-spanning drag — must also
    /// stay interactive.
    #[test]
    fn one_enormous_stroke_stays_interactive() {
        let samples: Vec<StrokeSample> = (0..50_000)
            .map(|i| {
                let t = i as f64;
                StrokeSample::new(Point::new(t * 0.5, (t * 0.01).sin() * 200.0), t * 0.001)
            })
            .collect();

        let started = Instant::now();
        let out = fluid_outline(&samples, &BrushProfile::default(), &BrushBudget::default());
        let elapsed = started.elapsed();

        assert!(!out.path.elements().is_empty());
        assert!(
            elapsed.as_millis() < 1_000,
            "a 50 000-sample stroke took {elapsed:?}"
        );
    }

    // -- robustness ---------------------------------------------------------

    #[test]
    fn degenerate_input_does_not_panic() {
        let budget = BrushBudget::default();
        let profile = BrushProfile::default();

        assert!(
            fluid_outline(&[], &profile, &budget)
                .path
                .elements()
                .is_empty()
        );

        // Every sample in the same place.
        let stacked = vec![StrokeSample::new(Point::new(1.0, 1.0), 0.0); 50];
        let _ = fluid_outline(&stacked, &profile, &budget);

        // A zero-length stroke, and an empty source.
        let empty = BezPath::new();
        assert!(
            stamp_along(&empty, &unit_square(), PatternFit::Stretch, &budget)
                .path
                .elements()
                .is_empty()
        );
        let dot = catmull_rom(&[Point::ZERO, Point::ZERO]);
        let _ = stamp_along(
            &dot,
            &unit_square(),
            PatternFit::Repeat { spacing: 1.0 },
            &budget,
        );
        let _ = stamp_along(&dot, &empty, PatternFit::Stretch, &budget);

        // Times that go backwards, which a paused clock can produce.
        let backwards: Vec<StrokeSample> = (0..20)
            .map(|i| StrokeSample::new(Point::new(i as f64 * 3.0, 0.0), -(i as f64)))
            .collect();
        let _ = fluid_outline(&backwards, &profile, &budget);
    }

    #[test]
    fn a_zero_width_brush_paints_nothing_rather_than_a_negative_outline() {
        let profile = BrushProfile {
            width: 0.0,
            ..BrushProfile::default()
        };
        let samples = drag(Point::ZERO, Point::new(50.0, 0.0), 20);
        let out = fluid_outline(&samples, &profile, &BrushBudget::default());
        assert!(out.path.bounding_box().height() < 1e-6);
    }

    /// A 400-unit arc sagging 60, drawn with a 4-unit hand wobble every 35
    /// and a finer 1.5 one every 9, sampled the way a pointer is.
    fn wobbly_arc() -> Vec<StrokeSample> {
        use std::f64::consts::{PI, TAU};
        (0..=600)
            .map(|i| {
                let t = f64::from(i) / 600.0;
                let x = 400.0 * t;
                let wobble = 4.0 * (x / 35.0 * TAU).sin() + 1.5 * (x / 9.0 * TAU).sin();
                StrokeSample {
                    point: Point::new(x, -60.0 * (PI * t).sin() + wobble),
                    pressure: 1.0,
                    time: t * 0.6,
                }
            })
            .collect()
    }

    /// How far, on average, a spine strays from the arc it was meant to be.
    fn off_the_arc(spine: &BrushSpine) -> f64 {
        let sum: f64 = spine
            .samples
            .iter()
            .map(|s| (s.point.y + 60.0 * (std::f64::consts::PI * s.point.x / 400.0).sin()).powi(2))
            .sum();
        (sum / spine.samples.len() as f64).sqrt()
    }

    fn sag(spine: &BrushSpine) -> f64 {
        -spine.samples.iter().map(|s| s.point.y).fold(f64::MAX, f64::min)
    }

    /// **One press of Smooth takes the wobble out and leaves the bend**, and
    /// **every press after it still does something**, as Animate's does —
    /// the line rounds out a little more each time, and the arc is still an
    /// arc after five.
    #[test]
    fn smoothing_a_spine_removes_wobble_and_keeps_the_arc() {
        let spine = BrushSpine::new(wobbly_arc(), BrushProfile { width: 8.0, ..Default::default() });
        let raw = off_the_arc(&spine);
        let once = spine.smoothed(0.5).0;
        assert!(off_the_arc(&once) < raw * 0.25, "{} left of {raw}", off_the_arc(&once));
        let mut again = once.clone();
        for press in 2..=5 {
            let next = again.smoothed(1.0).0;
            assert!(next.outline() != again.outline(), "press {press} changed nothing");
            again = next;
        }
        assert!(sag(&again) > 50.0, "the arc sags only {} after five presses", sag(&again));
        assert!(spine.smoothed(0.0).0.samples.len() > 2);
        let (first, last) = (spine.samples[0].point, spine.samples.last().unwrap().point);
        assert_eq!(once.samples[0].point, first);
        assert_eq!(once.samples.last().unwrap().point, last);
        assert!(once.describes(&once.outline()));
    }

    /// **Curvier bows the arc further and keeps the ends**, and the stroke is
    /// as wide as it was: moved points keep the pace they were drawn at.
    #[test]
    fn curvier_deepens_a_spine_and_keeps_its_ends_and_width() {
        let profile = BrushProfile { width: 8.0, ..Default::default() };
        let spine = BrushSpine::new(wobbly_arc(), profile).smoothed(1.0).0;
        let bowed = spine.curvier(0.4).0;
        assert!(
            (sag(&bowed) / sag(&spine) - 1.4).abs() < 0.08,
            "{} from {}",
            sag(&bowed),
            sag(&spine)
        );
        assert_eq!(bowed.samples[0].point, spine.samples[0].point);
        assert_eq!(bowed.samples.last().unwrap().point, spine.samples.last().unwrap().point);
        // Width: the outline's area over the centreline's length.
        let width = |s: &BrushSpine| {
            s.outline().area().abs() / s.centreline().segments().map(|g| g.arclen(0.1)).sum::<f64>()
        };
        assert!(
            (width(&bowed) / width(&spine) - 1.0).abs() < 0.1,
            "{} against {}",
            width(&bowed),
            width(&spine)
        );

        // A loop has no chord to bow away from.
        let circle: Vec<StrokeSample> = (0..=100)
            .map(|i| {
                let a = f64::from(i) / 100.0 * std::f64::consts::TAU;
                StrokeSample { point: Point::new(a.cos() * 50.0, a.sin() * 50.0), pressure: 1.0, time: f64::from(i) * 0.01 }
            })
            .collect();
        let ring = BrushSpine::new(circle, profile);
        assert_eq!(ring.curvier(0.4).0.samples, ring.samples);
    }
}
