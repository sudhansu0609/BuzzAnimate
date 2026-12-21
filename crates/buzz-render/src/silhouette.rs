//! **A cast shadow's outline, kept in the drawing's own coordinates.**
//! `docs/RIG_SCENE_LAG_PLAN.md`, step L9.
//!
//! A shadow is its casters' outlines under one affine (the light's throw), so
//! while the artwork and the light hold still the outline does not change,
//! whatever the camera does. It used to be carried through the camera point by
//! point and encoded again on every frame of a camera move: a street of fog is
//! 400,000 points, and that was 60 ms a frame (user 2026-12-20: "why did the
//! latency become so high"). Here the points are encoded once, before the
//! camera, and the camera is the transform they are drawn under.
//!
//! Each filled shape is a slice of the encoding, so a frame copies only the
//! shapes it can see. They are still **one path**: see `Caster` in
//! [`crate::document`] for why a silhouette must be.

use buzz_geom::{Affine, BezPath, Point, Rect, Shape as _, Vec2};
use kurbo::PathEl;
use peniko::{Color, Fill};
use vello_encoding::{Encoding, PathTag, Transform};

use crate::{FLATTEN_TOLERANCE_PX, SceneBuilder, max_stretch, probe, quad_to_cubic};

/// The furthest from the window's corner, in device pixels, a silhouette may
/// reach and still be drawn from its kept points: they are `f32` on the GPU, and
/// past this they would land more than about a hundredth of a pixel out.
const FURTHEST_PX: f64 = 131_072.0;

/// One filled shape's slice of the encoding.
struct Piece {
    bounds: Rect,
    tags: std::ops::Range<usize>,
    data: std::ops::Range<usize>,
    curves: std::ops::Range<usize>,
    straights: u64,
    segments: u32,
}

/// Everything one caster blocks the light with, thrown but not yet seen
/// through the camera (the *plane*).
pub(crate) struct Silhouette {
    /// What the encoded points are relative to, so they stay small.
    origin: Point,
    tags: Vec<PathTag>,
    data: Vec<u32>,
    pieces: Vec<Piece>,
    /// `sqrt(0.75 m / tolerance)` of every curve at scale 1: Wang's line count
    /// before the ceiling, which grows with the square root of the scale.
    curves: Vec<f32>,
    /// Outlines with the pen each is drawn with, and hairlines, with their boxes.
    strokes: Vec<(BezPath, f64, Rect)>,
    hairlines: Vec<(BezPath, Rect)>,
}

impl Silhouette {
    pub(crate) fn new(origin: Point) -> Self {
        Self {
            origin,
            tags: Vec::new(),
            data: Vec::new(),
            pieces: Vec::new(),
            curves: Vec::new(),
            strokes: Vec::new(),
            hairlines: Vec::new(),
        }
    }

    /// Add a filled outline, already wound forward.
    pub(crate) fn fill(&mut self, path: &BezPath) {
        let (tags, data, curves) = (self.tags.len(), self.data.len(), self.curves.len());
        let (mut segments, mut unused) = (0u32, 0u32);
        let back = Affine::translate(-self.origin.to_vec2());
        let mut encoder = vello_encoding::PathEncoder::new(
            &mut self.tags,
            &mut self.data,
            &mut segments,
            &mut unused,
            true,
        );
        encoder.path_elements(path.elements().iter().map(|el| back * *el));
        if encoder.finish(false) == 0 {
            self.tags.truncate(tags);
            self.data.truncate(data);
            return;
        }
        let mut straights = 0u64;
        let mut at = Point::ORIGIN;
        for el in path.elements() {
            match *el {
                PathEl::MoveTo(p) => at = p,
                PathEl::LineTo(p) => {
                    straights += 1;
                    at = p;
                }
                PathEl::QuadTo(a, b) => {
                    let (c0, c1, c2, c3) = quad_to_cubic(at, a, b);
                    self.curves.push(curve_weight(c0, c1, c2, c3));
                    at = b;
                }
                PathEl::CurveTo(a, b, c) => {
                    self.curves.push(curve_weight(at, a, b, c));
                    at = c;
                }
                PathEl::ClosePath => straights += 1,
            }
        }
        self.pieces.push(Piece {
            bounds: path.bounding_box(),
            tags: tags..self.tags.len(),
            data: data..self.data.len(),
            curves: curves..self.curves.len(),
            straights,
            segments,
        });
    }

    pub(crate) fn stroke(&mut self, path: BezPath, width: f64) {
        let bounds = path.bounding_box();
        self.strokes.push((path, width, bounds));
    }

    pub(crate) fn hairline(&mut self, path: BezPath) {
        let bounds = path.bounding_box();
        self.hairlines.push((path, bounds));
    }

    /// The box of everything gathered as `place` shows it, lines grown by half
    /// their pen (a pen's width is not carried by the camera).
    pub(crate) fn bounds(&self, place: Affine) -> Option<Rect> {
        let fills = self.pieces.iter().map(|p| place.transform_rect_bbox(p.bounds));
        let strokes = self.strokes.iter().map(|(_, width, b)| {
            let g = width.max(0.5) / 2.0 + 1.0;
            place.transform_rect_bbox(*b).inflate(g, g)
        });
        let hairlines = self
            .hairlines
            .iter()
            .map(|(_, b)| place.transform_rect_bbox(*b).inflate(1.0, 1.0));
        fills.chain(strokes).chain(hairlines).reduce(|a, b| a.union(b))
    }

    /// Can what fills `area` of the plane be drawn from kept points through this
    /// view? See [`FURTHEST_PX`].
    pub(crate) fn fits(builder: &SceneBuilder<'_>, place: Affine, area: Rect) -> bool {
        let seen = (builder.split.gpu_view * builder.doc_to_render() * place).transform_rect_bbox(area);
        [seen.x0, seen.y0, seen.x1, seen.y1].iter().all(|c| c.abs() <= FURTHEST_PX)
    }

    /// Draw it in `colour` as `place` shows it, moved by `offset`, leaving out
    /// the shapes that miss `keep` (both in what the builder calls document
    /// space: past the camera).
    pub(crate) fn draw(
        &self,
        builder: &mut SceneBuilder<'_>,
        place: Affine,
        colour: Color,
        offset: Vec2,
        keep: Rect,
    ) {
        let place = Affine::translate(offset) * place;
        // A couple of pixels, for the soft edge of what lies just outside.
        let px = 2.0 / builder.pixels_per_unit().max(f64::MIN_POSITIVE);
        let keep = keep.inflate(px, px);
        let sees = |b: Rect, grow: f64| {
            let b = place.transform_rect_bbox(b).inflate(grow, grow);
            b.x1 >= keep.x0 && b.x0 <= keep.x1 && b.y1 >= keep.y0 && b.y0 <= keep.y1
        };

        let view = builder.split.gpu_view
            * builder.doc_to_render()
            * place
            * Affine::translate(self.origin.to_vec2());
        let grow = (max_stretch(place) * builder.pixels_per_unit()).sqrt() as f32;
        let mut lines = 0u64;
        let encoding: &mut Encoding = builder.target_scene().encoding_mut();
        let mut open = false;
        let mut at = 0;
        while at < self.pieces.len() {
            // A run of shapes that are all seen is one copy.
            let first = at;
            while at < self.pieces.len() && sees(self.pieces[at].bounds, 0.0) {
                at += 1;
            }
            let run = &self.pieces[first..at];
            at += 1;
            let (Some(from), Some(to)) = (run.first(), run.last()) else {
                continue;
            };
            if !open {
                encoding.encode_transform(Transform::from_kurbo(&view));
                encoding.encode_fill_style(Fill::NonZero);
                open = true;
            }
            encoding.path_tags.extend_from_slice(&self.tags[from.tags.start..to.tags.end]);
            encoding.path_data.extend_from_slice(&self.data[from.data.start..to.data.end]);
            for piece in run {
                encoding.n_path_segments += piece.segments;
                lines += piece.straights;
            }
            for weight in &self.curves[from.curves.start..to.curves.end] {
                lines += u64::from((weight * grow).ceil().clamp(1.0, 100.0) as u32);
            }
        }
        if open {
            encoding.path_tags.push(PathTag::PATH);
            encoding.n_paths += 1;
            encoding.encode_brush(colour, 1.0);
            builder.lines += lines;
            if probe::enabled() {
                probe::push(probe::Kind::Fill, lines, 0.0); // probe only (S12)
            }
        }

        for (path, width, bounds) in &self.strokes {
            if sees(*bounds, *width) {
                builder.stroke_transformed(&(place * path.clone()), colour, *width, Affine::IDENTITY);
            }
        }
        for (path, bounds) in &self.hairlines {
            if sees(*bounds, px) {
                builder.stroke_hairline(&(place * path.clone()), colour, 1.0);
            }
        }
    }
}

/// Wang's bound for one cubic at scale 1, before the ceiling. See
/// `wang_cubic_lines`.
fn curve_weight(p0: Point, p1: Point, p2: Point, p3: Point) -> f32 {
    let m1 = (p0.to_vec2() - p1.to_vec2() * 2.0 + p2.to_vec2()).hypot();
    let m2 = (p1.to_vec2() - p2.to_vec2() * 2.0 + p3.to_vec2()).hypot();
    (0.75 * m1.max(m2) / FLATTEN_TOLERANCE_PX).sqrt() as f32
}
