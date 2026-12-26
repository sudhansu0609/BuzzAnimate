//! The paint bucket's flood fill: colouring the enclosed region under the
//! pointer, the way Animate's bucket fills the area between lines.
//!
//! # Why raster, not vector
//!
//! Finding "the region bounded by these strokes and fills, containing this
//! point" is a planar-subdivision problem that is miserable to do exactly on
//! arbitrary overlapping Béziers. The honest, robust way — and the way paint
//! tools have always done it — is to rasterise the boundaries into a grid,
//! flood the empty pixels from the seed, and trace the result back to a path.
//! It runs on the CPU in a few milliseconds and has no pathological cases.
//!
//! # Gap closing
//!
//! Hand-drawn line art rarely closes perfectly: two strokes almost meet, and a
//! naïve flood leaks out through the gap and fills the whole canvas. Animate's
//! **Gap Size** dilates the walls before flooding so a small gap is bridged; we
//! do the same, then grow the fill back to the real lines so the colour still
//! meets the ink rather than stopping short of it.

use crate::object::ShapeData;
use rayon::prelude::*;
use buzz_geom::{Affine, BezPath, FillMode, Point, Rect, Shape as _, StrokeStyle, outline_stroke};
use serde::{Deserialize, Serialize};

/// How large a gap in the outline the bucket will bridge before flooding.
///
/// Animate's Gap Size, with two more stops at each end so line art of any
/// weight has a setting that closes it without swallowing detail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub enum GapSize {
    /// Fill only a perfectly closed region — leak out of any gap. Animate's
    /// "Don't Close Gaps".
    None,
    ExtraSmall,
    #[default]
    Small,
    Medium,
    Large,
    ExtraLarge,
}

impl GapSize {
    /// The bridging distance, in **document units**. A gap up to twice this is
    /// closed, because both of its sides grow inward by this much.
    pub fn document_units(self) -> f64 {
        match self {
            GapSize::None => 0.0,
            GapSize::ExtraSmall => 2.0,
            GapSize::Small => 4.0,
            GapSize::Medium => 8.0,
            GapSize::Large => 16.0,
            GapSize::ExtraLarge => 32.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            GapSize::None => "Don't close gaps",
            GapSize::ExtraSmall => "Extra small",
            GapSize::Small => "Small",
            GapSize::Medium => "Medium",
            GapSize::Large => "Large",
            GapSize::ExtraLarge => "Extra large",
        }
    }

    /// Every setting, for a menu.
    pub const ALL: [GapSize; 6] = [
        GapSize::None,
        GapSize::ExtraSmall,
        GapSize::Small,
        GapSize::Medium,
        GapSize::Large,
        GapSize::ExtraLarge,
    ];
}

/// One boundary the fill must respect: a shape's filled area, its stroke, or
/// both, in document space.
pub struct Boundary {
    pub path: BezPath,
    /// The shape has a fill, so its whole interior blocks the flood.
    pub filled: bool,
    /// The shape has a stroke of this width, whose ink blocks the flood.
    pub stroke_width: Option<f64>,
    /// The fill is even-odd: where its contours overlap is a hole (traced
    /// line art often marks its holes so), not more ink.
    pub even_odd: bool,
}

impl Boundary {
    /// The boundaries a layer's shapes present to the bucket. Instances, groups
    /// and rigs are left out: the bucket fills flat drawing, which is where the
    /// question even makes sense.
    pub fn from_shape(shape: &ShapeData, transform: Affine) -> Self {
        Self {
            path: transform * shape.path.clone(),
            filled: shape.fill.is_some(),
            stroke_width: shape.stroke.as_ref().map(|s| s.width.max(0.75)),
            even_odd: shape.fill.as_ref().is_some_and(|f| f.rule == FillMode::EvenOdd),
        }
    }
}

/// Cap on the working grid's larger dimension, so a huge canvas still floods in
/// bounded time and memory.
const MAX_GRID: f64 = 2048.0;
/// The resolution the bucket works at wherever the grid allows: eight pixels
/// a document unit, so a hole two units wide (a door handle's slot in the
/// user's traced line art, 2026-11-17) is sixteen pixels across.
const MAX_PPU: f64 = 8.0;
/// Half the first window's side, in document units: most fills (an eye, a
/// sleeve) are enclosed well inside it, at full resolution.
const FIRST_WINDOW: f64 = 96.0;
/// How thick, in grid pixels, the thinnest wall is drawn. At a pixel and a
/// half every row and column a line crosses holds a pixel centre of it, so the
/// line is an unbroken wall to a flood that steps between edge neighbours.
const MIN_WALL_PX: f64 = 1.5;

/// Flood-fill the region containing `seed`, bounded by `boundaries`.
///
/// Returns the filled region as a path in **document space**, or `None` when
/// the seed sits on a boundary, or the region is not enclosed (the flood
/// reached the edge of the artwork) — which is Animate's behaviour: it refuses
/// to fill what is not closed rather than flooding the stage.
///
/// **Worked out where the click is, at full detail** (user 2026-11-17: the
/// bucket "only worked for close large gaps"). It used to rasterise every line
/// on the layer into one grid at most 900 pixels across: on a whole scene that
/// is two or three document units a pixel, so thin lines and the narrow ends
/// of brush strokes fell between pixel centres, the flood ran out through the
/// holes, and only a gap setting large enough to thicken every wall over them
/// filled anything. Now the flood starts in a window around the click at four
/// pixels a unit, and only a flood that reaches the window's edge tries again
/// in one four times the size, until the window holds all the artwork. Every
/// wall is drawn at least [`MIN_WALL_PX`] thick, so no line breaks up at any
/// resolution.
pub fn fill_region(boundaries: &[Boundary], seed: Point, gap: GapSize) -> Option<BezPath> {
    // Everything the boundaries cover, plus the seed, with a margin so a fill
    // can reach the outermost lines and reaching the edge means "leaked past
    // the artwork".
    let mut all = Rect::from_points(seed, seed);
    for b in boundaries {
        all = all.union(b.path.bounding_box());
    }
    if all.width() <= 0.0 || all.height() <= 0.0 {
        return None;
    }
    // Wide enough, too, for the gap closing to see open space round the
    // drawing: with none, the fill of a small one took the strip outside its
    // own outline (user 2026-12-25: Large "is not working properly").
    let margin = (all.width().max(all.height()) * 0.05).max(8.0).max(gap.document_units() * 1.5 + 4.0);
    let all = all.inflate(margin, margin);

    // **Don't Close Gaps fills up to the nearest closed space** (user
    // 2026-11-22). A flood that runs out of a window carries on from where
    // it crossed the edge in the next, bigger one — whose coarser grid may
    // be too coarse to see a small gap it leaked through, and would else
    // have filled only the small area as if closed, or nothing.
    let windows = |first: f64| -> Vec<(Rect, Drawn)> {
        let mut out = Vec::new();
        let mut half = first;
        loop {
            let window = Rect::new(seed.x - half, seed.y - half, seed.x + half, seed.y + half).intersect(all);
            out.push((window, Drawn::default()));
            // The last is all the artwork: a flood out of that is open.
            if window.x0 <= all.x0 && window.y0 <= all.y0 && window.x1 >= all.x1 && window.y1 >= all.y1 {
                return out;
            }
            half *= 4.0;
        }
    };
    let run = |windows, carry: Vec<Point>| flood_windows(boundaries, seed, Closing::None, windows, carry, false);
    let gap = gap.document_units();
    let plain = windows(FIRST_WINDOW);
    if gap <= 0.0 {
        return run(&plain, Vec::new())?.path(boundaries);
    }
    // The gap closing needs room around the region to grow its walls in.
    let first = FIRST_WINDOW.max(gap * 8.0);
    let same = first == FIRST_WINDOW;
    let wider = if same { Vec::new() } else { windows(first) };
    // **A closed area fills whole, at any Gap Size** (user 2026-11-22: with
    // a Gap Size set, "the smaller areas which are closed are also not fully
    // filled"). The gap closing takes any narrow passage near the end of a
    // line for a gap — beside a fold line that stops short of the outline —
    // and an area bigger than the first window went to it before it was
    // seen to be closed, so only the piece on the click's side was filled.
    // So the area is looked for closed first, at every size; the gap-closed
    // fill is used only when the closed one is far larger — the fill run out
    // through a gap into all the space around the drawing — or there is none.
    //
    // **At once, and nothing twice** (user 2026-12-25: a fill must be
    // instant). What the first window closes with no help the gap closing
    // finds there too, so that is the answer; past it the two looks share the
    // walls they have drawn and run side by side.
    //
    // **A gap in a line is closed first by the line itself** ([`Flood`] with
    // [`Closing::Lines`]; user 2026-12-25: "fill small and large gaps is not
    // working properly"), in a closed area too: a headlight with a gap in a
    // closed car body filled the body with it, at every size.
    let lines_in = |windows, open| flood_windows(boundaries, seed, Closing::Lines(gap), windows, Vec::new(), open);
    // The part of a closed area on this side of a gap in the lines inside it.
    let apart = |closed: &Found, lines: Option<Found>| -> Option<BezPath> {
        lines.filter(|l| l.size() <= closed.size() * 0.99)?.path(boundaries)
    };
    let mut carry = Vec::new();
    if same {
        match flood_window(boundaries, seed, Closing::None, plain[0].0, &[], &plain[0].1, false) {
            Flood::Nothing => return None,
            Flood::Filled(found) => return apart(&found, lines_in(&plain[..1], true)).or_else(|| found.path(boundaries)),
            Flood::Escaped(out) => carry = out,
        }
    }
    let (left, all) = if same { (&plain[1..], &plain) } else { (&plain[..], &wider) };
    let look = |how: Closing| flood_windows(boundaries, seed, how, all, Vec::new(), same);
    let (closed, lines) = rayon::join(|| run(left, carry), || lines_in(all, same));
    if let Some(closed) = &closed
        && let Some(path) = apart(closed, lines)
    {
        return Some(path);
    }
    // An open area, or one far larger that the fill ran out into through a
    // gap: a line's end carried on to the line it was heading for closes it,
    // or, where the lines show no gap, the walls grown near their ends.
    let grown = look(Closing::Meeting(gap)).or_else(|| look(Closing::Grown(gap)));
    let (closed, grown) = match (closed, grown) {
        // Far from the line between the two on their pixels alone: only the
        // one that is used is cut.
        (Some(closed), Some(grown)) if closed.size() <= grown.size() * WHOLE_AREA_OVER_BRIDGED / 2.0 => {
            return closed.path(boundaries).or_else(|| grown.path(boundaries));
        }
        (closed, grown) => rayon::join(|| closed?.path(boundaries), || grown?.path(boundaries)),
    };
    match (closed, grown) {
        (Some(closed), Some(grown)) => {
            let (c, b) = (closed.area().abs(), grown.area().abs());
            Some(if c <= b * WHOLE_AREA_OVER_BRIDGED { closed } else { grown })
        }
        (closed, None) => closed,
        (None, grown) => grown,
    }
}

/// How gaps in the lines are closed for a flood, with the Gap Size's distance
/// in document units: gaps up to twice it.
#[derive(Clone, Copy, PartialEq)]
enum Closing {
    None,
    /// Where two line ends face each other, or one all but touches a line
    /// ([`bridged`]).
    Lines(f64),
    /// As `Lines`, and from an end on to whatever line it was heading for.
    Meeting(f64),
    /// By growing the walls near every line's end: sketches whose lines do
    /// not face each other.
    Grown(f64),
}

/// A window's walls and what is read off them, each worked out once, by
/// whichever look wants it first.
///
/// **Two looks at once must not both want `ends`.** They are found with rayon,
/// and a thread waiting for its share takes up other work: the second look,
/// which then waits for the ends that same thread is in the middle of
/// finding, for ever. The walls and the spine are worked out on one thread
/// and may be wanted by any number at once.
#[derive(Default)]
struct Drawn {
    walls: std::sync::OnceLock<Grid>,
    spine: std::sync::OnceLock<Grid>,
    ends: std::sync::OnceLock<Vec<LineEnd>>,
}

impl Drawn {
    /// The walls, once drawn, thinned to their centrelines.
    fn spine(&self) -> &Grid {
        self.spine.get_or_init(|| self.walls.get().map_or_else(|| Grid::new(0, 0), thin))
    }

    fn ends(&self) -> &[LineEnd] {
        self.ends.get_or_init(|| self.walls.get().map_or_else(Vec::new, |walls| line_ends(walls, self.spine())))
    }
}

/// [`flood_window`] in each window in turn, until one holds the flood.
///
/// With gaps closed no window needs anything of the one before it, so they are
/// all looked at side by side and the first that held the flood is taken.
fn flood_windows<'a>(
    boundaries: &[Boundary],
    seed: Point,
    how: Closing,
    windows: &'a [(Rect, Drawn)],
    mut carry: Vec<Point>,
    known_open: bool,
) -> Option<Found<'a>> {
    let look = |k: usize, carry: &[Point]| flood_window(boundaries, seed, how, windows[k].0, carry, &windows[k].1, known_open && k == 0);
    if how != Closing::None {
        let floods: Vec<Flood> = (0..windows.len()).into_par_iter().map(|k| look(k, &[])).collect();
        return match floods.into_iter().find(|f| !matches!(f, Flood::Escaped(_)))? {
            Flood::Filled(found) => Some(found),
            _ => None,
        };
    }
    for k in 0..windows.len() {
        match look(k, &carry) {
            Flood::Filled(found) => return Some(found),
            Flood::Nothing => return None,
            // Out through the window's edge: look further.
            Flood::Escaped(out) => carry.extend(out),
        }
    }
    None
}

/// How much bigger than the gap-closed fill a closed area may be and still
/// be the same area (its folds and narrow parts) rather than the space the
/// fill ran out into through a gap.
const WHOLE_AREA_OVER_BRIDGED: f64 = 8.0;

/// The nearest pixel to `from` that the grown walls leave open, reached
/// through no real wall and no further than `reach` pixels: the click moved
/// off the grown edge of a line it was next to.
fn open_space_near(walls: &Grid, blocked: &dyn Fn(usize, usize) -> bool, from: (usize, usize), reach: f64) -> Option<(usize, usize)> {
    let (w, h) = (walls.w, walls.h);
    let mut seen = Grid::new(w, h);
    let mut queue = std::collections::VecDeque::from([from]);
    seen.set(from.0, from.1);
    while let Some((x, y)) = queue.pop_front() {
        if !blocked(x, y) {
            return Some((x, y));
        }
        let near = [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)];
        for (nx, ny) in near {
            if nx >= w || ny >= h || seen.get(nx, ny) || walls.get(nx, ny) {
                continue;
            }
            let (dx, dy) = (nx as f64 - from.0 as f64, ny as f64 - from.1 as f64);
            if dx * dx + dy * dy > reach * reach {
                continue;
            }
            seen.set(nx, ny);
            queue.push_back((nx, ny));
        }
    }
    None
}

enum Flood<'a> {
    Filled(Found<'a>),
    /// The seed is on a wall, or nothing could be traced.
    Nothing,
    /// The flood reached the window's edge — with no gap closing, where it
    /// crossed it, so the next window's flood carries on from there.
    Escaped(Vec<Point>),
}

/// An area a flood found closed: its pixels, not yet cut to the lines
/// ([`Found::path`]), which is most of the work and only wanted for the one
/// that is used.
struct Found<'a> {
    walls: &'a Grid,
    area: Rect,
    ppu: f64,
    /// The click, or the open pixel it was moved to.
    seed_at: Point,
    reached: Grid,
    /// With gaps closed, how far each pixel is from a wall and how far the
    /// walls were grown: `reached` stops that short of them.
    grown: Option<(Vec<f32>, f64)>,
}

impl Found<'_> {
    /// About how big it is, in document units (at least, with gaps closed).
    fn size(&self) -> f64 {
        self.reached.bits.par_iter().filter(|b| **b).count() as f64 / (self.ppu * self.ppu)
    }

    /// The fill, out to its lines. `None` when nothing could be traced.
    fn path(&self, boundaries: &[Boundary]) -> Option<BezPath> {
        let (walls, area, ppu) = (self.walls, self.area, self.ppu);
        let claimed = self.grown.as_ref().map(|(to_walls, grow)| claim(walls, to_walls, *grow, &self.reached, true));
        let fill = claimed.as_ref().unwrap_or(&self.reached);
        let (w, h) = (fill.w, fill.h);
        // **Exact**, cut from the lines themselves (`exact_fill`); the traced
        // pixels only where that cannot be done.
        if let Some(exact) = exact_fill(&grid_path(&into_ink(fill, walls), area, ppu), boundaries, self.seed_at, ppu) {
            return Some(exact);
        }

        // One pixel more, **into the ink only**: the bucket's fill lies behind the
        // lines, so tucked under them no seam of paper shows between the two —
        // and it never crosses a line into the next area.
        let mut tucked = fill.clone();
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                if walls.get(x, y) && (fill.get(x - 1, y) || fill.get(x + 1, y) || fill.get(x, y - 1) || fill.get(x, y + 1)) {
                    tucked.set(x, y);
                }
            }
        }
        let path = grid_path(&tucked, area, ppu);
        (!path.elements().is_empty()).then_some(path)
    }
}

/// Whether `p` is on the ink of any boundary: inside a fill (by its rule),
/// or within half a stroke of its line.
fn on_ink(boundaries: &[Boundary], p: Point) -> bool {
    boundaries.iter().any(|b| {
        let near = b.path.bounding_box().inflate(b.stroke_width.unwrap_or(0.0), b.stroke_width.unwrap_or(0.0));
        if !near.contains(p) {
            return false;
        }
        if b.filled {
            let w = b.path.winding(p);
            if if b.even_odd { w % 2 != 0 } else { w != 0 } {
                return true;
            }
        }
        b.stroke_width.is_some_and(|width| {
            let half = width / 2.0;
            subpaths(&b.path).iter().any(|sub| {
                let band = outline_stroke(sub, StrokeStyle::new(width), half.min(0.05));
                band.bounding_box().contains(p) && band.winding(p) != 0
            })
        })
    })
}

/// The nearest pixel to `from` that is no wall, at most `reach` pixels away.
fn nearest_open(walls: &Grid, from: (usize, usize), reach: usize) -> Option<(usize, usize)> {
    let (x0, y0) = (from.0 as isize, from.1 as isize);
    let mut best: Option<((usize, usize), isize)> = None;
    let r = reach as isize;
    for dy in -r..=r {
        for dx in -r..=r {
            let (x, y) = (x0 + dx, y0 + dy);
            if x < 0 || y < 0 || x as usize >= walls.w || y as usize >= walls.h || walls.get(x as usize, y as usize) {
                continue;
            }
            let d = dx * dx + dy * dy;
            if d <= r * r && best.is_none_or(|(_, b)| d < b) {
                best = Some(((x as usize, y as usize), d));
            }
        }
    }
    best.map(|(p, _)| p)
}

/// The empty pixels reached from `start` through pixels `blocked` leaves
/// open, stepping between edge neighbours; `None` when the flood reaches the
/// grid's edge.
fn flood(walls: &Grid, blocked: impl Fn(usize, usize) -> bool, start: (usize, usize)) -> Option<Grid> {
    let (w, h) = (walls.w, walls.h);
    let mut fill = Grid::new(w, h);
    // A run of open pixels at a time: along its row both ways, then one
    // start for each run it touches in the rows above and below.
    let mut stack = vec![start];
    while let Some((x, y)) = stack.pop() {
        if fill.get(x, y) {
            continue;
        }
        let open = |fill: &Grid, x: usize, y: usize| !fill.get(x, y) && !blocked(x, y);
        let (mut from, mut to) = (x, x);
        while from > 0 && open(&fill, from - 1, y) {
            from -= 1;
        }
        while to + 1 < w && open(&fill, to + 1, y) {
            to += 1;
        }
        if from == 0 || to + 1 == w || y == 0 || y + 1 == h {
            return None;
        }
        fill.bits[y * w + from..=y * w + to].fill(true);
        for near in [y - 1, y + 1] {
            let mut inside = false;
            for x in from..=to {
                let here = open(&fill, x, near);
                if here && !inside {
                    stack.push((x, near));
                }
                inside = here;
            }
        }
    }
    Some(fill)
}

/// [`flood`] from several pixels at once, run to the end: the pixels it
/// reaches, and those of them on the grid's edge (none: it is enclosed).
fn flood_from(walls: &Grid, blocked: impl Fn(usize, usize) -> bool, starts: &[(usize, usize)]) -> (Grid, Vec<(usize, usize)>) {
    let (w, h) = (walls.w, walls.h);
    let mut fill = Grid::new(w, h);
    let mut edges = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for &(x, y) in starts {
        if x < w && y < h && !fill.get(x, y) && !blocked(x, y) {
            fill.set(x, y);
            stack.push(y * w + x);
        }
    }
    while let Some(i) = stack.pop() {
        let (x, y) = (i % w, i / w);
        if x == 0 || y == 0 || x == w - 1 || y == h - 1 {
            edges.push((x, y));
            continue;
        }
        for (j, nx, ny) in [(i - 1, x - 1, y), (i + 1, x + 1, y), (i - w, x, y - 1), (i + w, x, y + 1)] {
            if !fill.bits[j] && !blocked(nx, ny) {
                fill.bits[j] = true;
                stack.push(j);
            }
        }
    }
    (fill, edges)
}

/// **The area a gap-closed flood `core` stands for, out to its lines.**
///
/// The core stops `grow` short of every line. Growing it back by that much
/// rounds off every corner and loses every part narrower than the gap
/// setting (the round spots the user saw), so instead it flows back out
/// through the real empty space, sharing it with the cores of the
/// neighbouring areas: every empty pixel goes to whichever core reaches it
/// first. Corners are reached only from this one, so they fill; a gap is
/// reached from both sides, so the fill stops at its middle — where Animate
/// closes it. A pixel no further core claims is taken at most three times the
/// gap setting away (a sharp corner's tip), so a run of empty space with no
/// core of its own is not followed off round the drawing.
fn claim(walls: &Grid, to_walls: &[f32], grow: f64, core: &Grid, beyond_gaps_outside: bool) -> Grid {
    let (w, h) = (walls.w, walls.h);
    // 0 unclaimed, 1 this core, 2 another; and the steps it took.
    let mut owner = vec![0u8; w * h];
    let mut steps = vec![0u32; w * h];
    let mut queue = std::collections::VecDeque::new();
    owner.par_iter_mut().zip(&mut steps).enumerate().for_each(|(i, (who, n))| {
        if core.bits[i] {
            (*who, *n) = (1, 0);
        } else if f64::from(to_walls[i]) > grow || (beyond_gaps_outside && !walls.bits[i] && (i % w == 0 || i % w == w - 1 || i < w || i >= w * (h - 1))) {
            // The window's own edge is outside as well: the space round a
            // drawing may be narrower than the closing.
            (*who, *n) = (2, 0);
        }
    });
    // Only a pixel with an unclaimed one beside it has anything to spread to:
    // the middle of an area is most of it, and waits in no queue.
    let spreads = |owner: &[u8], i: usize| {
        let (x, y) = (i % w, i / w);
        let (x0, x1) = (x.saturating_sub(1), (x + 1).min(w - 1));
        (y.saturating_sub(1)..=(y + 1).min(h - 1)).any(|y| (y * w + x0..=y * w + x1).any(|j| owner[j] == 0 && !walls.bits[j]))
    };
    for who in [1, 2] {
        queue.extend(pixels(w, h, |i| owner[i] == who && spreads(&owner, i)));
    }
    // **Beyond a closed gap is outside** (user 2026-11-22: "the gaps are
    // not closed properly"). Only space a full `grow` clear of every line
    // started as somebody else's, so the band along the outside of an
    // outline, and any narrow space past a gap, was left for this core to
    // take: the fill poured out through every gap it closed, an arrowhead
    // past the gap and a strip along the next lines. So, closing ever
    // narrower gaps — half the width each time, down to a pixel — open space
    // that joins somebody else's without passing through this core's own
    // area at that width is theirs from the start, and the area the core
    // spreads to at that width is its own. A corner's tip, or a narrow part
    // of this area, joins nothing else and stays this core's.
    // Colour In wants the strips beside its stroke, which this would hand
    // away, and passes `false`.
    let mut g = if beyond_gaps_outside { grow / 2.0 } else { 0.0 };
    // This core's area at each width, which holds the one at the width before.
    let mut own = if g >= 1.0 { core.bits.clone() } else { Vec::new() };
    let beside = |i: usize| {
        let (x, y) = (i % w, i / w);
        [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)]
    };
    while g >= 1.0 {
        let open = |i: usize| f64::from(to_walls[i]) > g;
        let mut stack = pixels(w, h, |i| own[i] && beside(i).into_iter().flatten().any(|j| !own[j] && open(j)));
        while let Some((x, y)) = stack.pop() {
            let near = [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)];
            for (nx, ny) in near {
                if nx >= w || ny >= h {
                    continue;
                }
                let j = ny * w + nx;
                if !own[j] && open(j) {
                    own[j] = true;
                    stack.push((nx, ny));
                }
            }
        }
        // At this width the core has reached somebody else's space: the gap
        // is wider than this, and the race below splits it down its middle.
        if own.par_iter().zip(&owner).any(|(mine, who)| *mine && *who == 2) {
            break;
        }
        // Its own area is its own from the start, as theirs is theirs, so
        // the two meet in the middle of a gap rather than wherever the one
        // starting nearer it gets to first.
        for (x, y) in pixels(w, h, |i| own[i] && owner[i] == 0) {
            owner[y * w + x] = 1;
            steps[y * w + x] = 0;
            queue.push_back((x, y));
        }
        // Everyone else's, spread through the rest of the open space.
        let mut stack = pixels(w, h, |i| owner[i] == 2 && !own[i] && beside(i).into_iter().flatten().any(|j| owner[j] == 0 && !own[j] && open(j)));
        while let Some((x, y)) = stack.pop() {
            let near = [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)];
            for (nx, ny) in near {
                if nx >= w || ny >= h {
                    continue;
                }
                let j = ny * w + nx;
                if owner[j] == 0 && !own[j] && open(j) {
                    owner[j] = 2;
                    steps[j] = 0;
                    queue.push_back((nx, ny));
                    stack.push((nx, ny));
                }
            }
        }
        g /= 2.0;
    }
    let cap = (grow * 3.0).ceil() as u32 + 2;
    while let Some((x, y)) = queue.pop_front() {
        let i = y * w + x;
        let (who, n) = (owner[i], steps[i]);
        if who == 1 && n >= cap {
            continue;
        }
        // Edge steps, and diagonal ones every other step: fronts that grow
        // as octagons rather than diamonds, nearly round, so the one pushing
        // straight through a gap does not outrun the one coming at it from
        // the side and poke an arrowhead out of it. Never diagonally between
        // two wall pixels.
        let diagonal = n % 2 == 0;
        for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)] {
            if dx != 0 && dy != 0 && !diagonal {
                continue;
            }
            let (nx, ny) = ((x as isize + dx) as usize, (y as isize + dy) as usize);
            if nx >= w || ny >= h || walls.get(nx, ny) {
                continue;
            }
            if dx != 0 && dy != 0 && walls.get(nx, y) && walls.get(x, ny) {
                continue;
            }
            let j = ny * w + nx;
            if owner[j] == 0 {
                owner[j] = who;
                steps[j] = n + 1;
                queue.push_back((nx, ny));
            }
        }
    }
    Grid { w, h, bits: owner.into_par_iter().map(|who| who == 1).collect() }
}

/// Every line and fill of `boundaries` drawn as walls into a grid over `area`.
fn draw_walls(boundaries: &[Boundary], area: Rect, ppu: f64, size: (usize, usize)) -> Grid {
    let hairline = MIN_WALL_PX / ppu;
    let reach = area.inflate(hairline, hairline);
    let mut walls = Grid::new(size.0, size.1);
    for b in boundaries {
        let bounds = b.path.bounding_box().inflate(b.stroke_width.unwrap_or(0.0), b.stroke_width.unwrap_or(0.0));
        if !bounds.overlaps(reach) {
            continue;
        }
        if b.filled {
            rasterise_fill_rule(&b.path, &mut walls, area, ppu, b.even_odd);
        }
        // **Each contour is stroked and rasterised on its own.**
        //
        // Stroking a whole path at once returns one outline holding the two
        // ring loops of every closed contour and the band of every open one.
        // Rasterising all of that together under the non-zero rule lets a
        // line's band *cancel* against a ring loop where the two cross — the
        // winding sums back to zero right at the junction and opens a
        // one-pixel gap the flood pours straight through. A contour is an
        // independent wall; stroked on its own and OR-ed into the grid, walls
        // only ever add and never rub each other out.
        //
        // A filled shape's edge is a wall too, a hairline thick: a brush
        // stroke is a filled outline, and where it tapers thinner than a pixel
        // its fill alone leaves holes.
        let width = match (b.stroke_width, b.filled) {
            (Some(width), _) => Some(width.max(hairline)),
            (None, true) => Some(hairline),
            (None, false) => None,
        };
        if let Some(width) = width {
            for sub in subpaths(&b.path) {
                let outline = outline_stroke(&sub, StrokeStyle::new(width), 0.25 / ppu);
                rasterise_fill(&outline, &mut walls, area, ppu);
            }
        }
    }
    walls
}

/// One flood of the window `area` at the finest resolution its size allows,
/// with gaps closed as `how` says. The walls are drawn
/// into `drawn` the first time the window is looked at; `known_open` says a
/// flood of it with no gap closing has already run out.
fn flood_window<'a>(
    boundaries: &[Boundary],
    seed: Point,
    how: Closing,
    area: Rect,
    carry: &[Point],
    drawn: &'a Drawn,
    known_open: bool,
) -> Flood<'a> {
    let extent = area.width().max(area.height());
    if extent <= 0.0 {
        return Flood::Nothing;
    }
    let ppu = (MAX_GRID / extent).min(MAX_PPU);
    let w = (area.width() * ppu).ceil() as usize + 1;
    let h = (area.height() * ppu).ceil() as usize + 1;
    if w < 3 || h < 3 {
        return Flood::Nothing;
    }
    let to_px = |p: Point| (((p.x - area.x0) * ppu) as isize, ((p.y - area.y0) * ppu) as isize);

    // ---- the walls ------------------------------------------------------------
    let walls = drawn.walls.get_or_init(|| draw_walls(boundaries, area, ppu, (w, h)));

    // ---- flood the empty space ------------------------------------------------
    let (sx, sy) = to_px(seed);
    if sx < 0 || sy < 0 || sx as usize >= w || sy as usize >= h {
        return Flood::Nothing;
    }
    let (mut sx, mut sy) = (sx as usize, sy as usize);
    if walls.get(sx, sy) {
        // A click beside a line, not on its ink, lands on the pixel or two
        // every wall is thickened by (or on a pixel the line only grazes):
        // the flood starts from the open pixel nearest it. On the ink
        // itself, there is nothing to fill.
        if on_ink(boundaries, seed) {
            return Flood::Nothing;
        }
        match nearest_open(walls, (sx, sy), 4) {
            Some((x, y)) => (sx, sy) = (x, y),
            None => return Flood::Nothing,
        }
    }

    // **A closed area is filled exactly, whatever the gap setting** (user
    // 2026-11-17: small areas came out as round spots). Gap closing is for
    // an outline that leaks; one that does not is filled to its lines, into
    // every corner and every narrow part.
    // From the click and, with no gap closing, from where a finer window's
    // flood ran out (`carry`): it follows a leak on even where this coarser
    // grid is too coarse to see the gap it went through.
    let mut starts = vec![(sx, sy)];
    for p in carry {
        let (x, y) = to_px(*p);
        if x < 0 || y < 0 || x as usize >= w || y as usize >= h {
            continue;
        }
        let (x, y) = (x as usize, y as usize);
        if !walls.get(x, y) {
            starts.push((x, y));
        } else if let Some(open) = nearest_open(walls, (x, y), 2) {
            starts.push(open);
        }
    }
    let mut ran_out: Vec<(usize, usize)> = Vec::new();
    // Closing the gaps by the lines looks at a closed area too: what matters
    // there is a gap inside it.
    let exact = if known_open || matches!(how, Closing::Lines(_) | Closing::Meeting(_)) {
        None
    } else if how != Closing::None {
        flood(walls, |x, y| walls.get(x, y), (sx, sy))
    } else {
        // Run to the end, for where it ran out: the flood is carried on from
        // there in a bigger window.
        let (fill, edges) = flood_from(walls, |x, y| walls.get(x, y), &starts);
        ran_out = edges;
        ran_out.is_empty().then_some(fill)
    };
    let (reached, grown) = match exact {
        Some(fill) => (fill, None),
        None if how == Closing::None => {
            let step = (ran_out.len() / 512).max(1);
            return Flood::Escaped(
                ran_out.iter().step_by(step).map(|&(x, y)| Point::new(area.x0 + (x as f64 + 0.5) / ppu, area.y0 + (y as f64 + 0.5) / ppu)).collect(),
            );
        }
        None if let Closing::Lines(gap) | Closing::Meeting(gap) = how => {
            let widest = 2.0 * gap * ppu;
            let on_to = if matches!(how, Closing::Meeting(_)) { widest } else { 0.0 };
            match bridged(walls, drawn.ends(), (sx, sy), widest, on_to) {
                Some(reached) => (reached, None),
                None => return Flood::Escaped(Vec::new()),
            }
        }
        None => {
            let Closing::Grown(gap) = how else { return Flood::Escaped(Vec::new()) };
            // Leaked: close the gaps. Walls grown by `grow` hold the flood
            // back from every gap up to twice that wide.
            let grow = gap * ppu;
            // **Gaps are where lines end** (user 2026-11-22: with a Gap Size
            // set, closed areas came out "not fully filled"). Every wall grown
            // by `grow` also sealed the narrow parts of an area — a fold in a
            // sleeve, a strip between two lines that carry on past each other
            // — and the fill stopped there. A gap is where a line stops short:
            // the walls grow only near the ends of lines, so a gap between two
            // ends, or an end and another line, closes and a narrow passage
            // between lines that go on stays open.
            let (to_walls, near_end) = rayon::join(|| walls.distances(grow), || line_end_zone(drawn.spine(), 2.0 * grow + 2.0));
            let blocked = |x: usize, y: usize| {
                let i = y * w + x;
                walls.get(x, y) || (f64::from(to_walls[i]) <= grow && near_end[i])
            };
            let (mut sx, mut sy) = (sx, sy);
            if blocked(sx, sy) {
                // **The gap closing never swallows the click.** Grown walls
                // cover a click near a line, and all of an area narrower than
                // the gap setting. Open space within reach, through no line,
                // means the first: the flood starts there. None means the
                // second: the area is closed with the largest gap it has
                // room for.
                match open_space_near(walls, &blocked, (sx, sy), grow) {
                    Some((x, y)) => (sx, sy) = (x, y),
                    None => {
                        let room = f64::from(to_walls[sy * w + sx]) / ppu * 0.9;
                        if room * ppu < 1.0 {
                            return Flood::Escaped(Vec::new());
                        }
                        return flood_window(boundaries, seed, Closing::Grown(room), area, &[], drawn, true);
                    }
                }
            }
            let Some(core) = flood(walls, blocked, (sx, sy)) else {
                return Flood::Escaped(Vec::new());
            };
            (core, Some((to_walls, grow)))
        }
    };

    // Cut from the lines themselves where the click was, or the open pixel it
    // was moved to when it was on ink.
    let seed_at = Point::new(area.x0 + (sx as f64 + 0.5) / ppu, area.y0 + (sy as f64 + 0.5) / ppu);
    let seed_at = if on_ink(boundaries, seed) { seed_at } else { seed };
    Flood::Filled(Found { walls, area, ppu, seed_at, reached, grown })
}

/// **The empty gaps a Colour In stroke walls in, to paint too** (user
/// 2026-11-22: on a traced character "when there are too many internal lines
/// it's difficult to fill colours … a mode in which when I paint it fills all
/// the empty gaps … regardless of closed or open lines").
///
/// `paint` is what the stroke already covers (with any colour it took
/// whole), `lines` the linework around it, `colour` the other fills there,
/// and `gap` the widest gap closed, in document units. Empty space — no line,
/// no colour, no paint — is painted where it is **walled in** by the lines,
/// the colour and the paint together and touches the paint: the space a
/// stroke curved round, the strip it left beside a line, a hole in the
/// traced colour. A line need not close: with the walls grown by `gap`, as
/// the bucket's Gap Size grows them, a gap up to twice that wide holds, and
/// the stroke itself is a wall. Space reaching the edge of the window — the
/// world outside the drawing — is never painted, nor a walled-in space
/// bigger than the stroke itself.
///
/// The result is tucked a pixel under what it meets, so no seam of paper
/// shows, and is empty when there is nothing to add.
pub fn colour_in_gaps(paint: &BezPath, lines: &[Boundary], colour: &[BezPath], gap: f64) -> BezPath {
    let painted = paint.bounding_box();
    if !(painted.width() > 0.0 && painted.height() > 0.0) || !(gap > 0.0) {
        return BezPath::new();
    }
    let margin = 3.0 * gap + 2.0;
    let area = painted.inflate(margin, margin);
    let extent = area.width().max(area.height());
    let ppu = (MAX_GRID / extent).min(MAX_PPU);
    let (w, h) = ((area.width() * ppu).ceil() as usize + 1, (area.height() * ppu).ceil() as usize + 1);
    if w < 3 || h < 3 {
        return BezPath::new();
    }

    // Everything that is not empty: the lines, at least a hairline thick (as
    // the bucket draws them), the colour, and the paint.
    let hairline = MIN_WALL_PX / ppu;
    let mut solid = Grid::new(w, h);
    draw_lines(lines.iter().filter(|b| near(b, area)), &mut solid, area, ppu, hairline, true);
    let line = solid.clone();
    let colours: Vec<&BezPath> = colour.iter().filter(|c| c.bounding_box().overlaps(area)).collect();
    draw_fills(&colours, &mut solid, area, ppu, false);

    let mut covered = Grid::new(w, h);
    rasterise_fill(paint, &mut covered, area, ppu);
    solid.bits.par_iter_mut().zip(&covered.bits).for_each(|(s, c)| *s |= *c);

    // The walls grown by the gap; the open space they leave, in pieces.
    let grow = gap * ppu;
    let (to_solid, to_paint) = rayon::join(|| solid.distances(grow), || covered.distances(2.0 * grow + 2.0));
    let blocked = |i: usize| f64::from(to_solid[i]) <= grow;
    let stroke_px = covered.bits.par_iter().filter(|b| **b).count();
    let mut core = Grid::new(w, h);
    // Reaching the paint's grown edge is touching the paint: a piece that
    // does not is no use, so each is looked for from there. One that runs to
    // the window's edge, or is bigger than the stroke, is dropped as soon as
    // that shows, and so is any that runs into it.
    let mut seen = vec![0u8; w * h];
    const DROPPED: u8 = 2;
    let mut stack: Vec<usize> = Vec::new();
    let mut members: Vec<usize> = Vec::new();
    for (x, y) in pixels(w, h, |i| f64::from(to_paint[i]) <= grow + 1.5 && !blocked(i)) {
        let start = y * w + x;
        if seen[start] != 0 {
            continue;
        }
        members.clear();
        stack.clear();
        stack.push(start);
        seen[start] = 1;
        let mut dropped = false;
        while let Some(i) = stack.pop() {
            members.push(i);
            let (x, y) = (i % w, i / w);
            if x == 0 || y == 0 || x + 1 == w || y + 1 == h || members.len() > stroke_px {
                dropped = true;
                break;
            }
            for j in [i - 1, i + 1, i - w, i + w] {
                if seen[j] == DROPPED {
                    dropped = true;
                } else if seen[j] == 0 && !blocked(j) {
                    seen[j] = 1;
                    stack.push(j);
                }
            }
            if dropped {
                break;
            }
        }
        if dropped {
            members.iter().chain(&stack).for_each(|&i| seen[i] = DROPPED);
        } else {
            members.iter().for_each(|&i| core.bits[i] = true);
        }
    }

    // Each walled-in piece flows back out to its real walls — the lines, the
    // colour and the paint — through the empty space (`claim`), sharing
    // every gap with the open space beyond, as the bucket's fill does.
    // And the paint flows out too, for the strip a stroke left beside a line
    // that no walled-in piece holds: kept only where it lies in a gap at most
    // twice the gap setting across between the paint and a line or colour,
    // never as a halo round the stroke out in the open.
    let mut walls = solid.clone();
    let mut seeds = core.clone();
    walls.bits.par_iter_mut().zip(&mut seeds.bits).zip(&covered.bits).filter(|(_, c)| **c).for_each(|((wall, seed), _)| (*wall, *seed) = (false, true));
    // **Never across a line the paint already lies on**: a line thinner than a
    // pixel is all covered by the paint tucked under it, and the paint flowed
    // out the other side in bumps along the outline.
    let mut barred = walls.clone();
    barred.bits.par_iter_mut().zip(&mut seeds.bits).enumerate().filter(|(i, _)| line.bits[*i]).for_each(|(i, (bar, seed))| {
        *bar = true;
        *seed &= core.bits[i];
    });
    let none = !core.bits.par_iter().any(|b| *b);
    let (mut extra, (to_walls, reached)) = rayon::join(
        || if none { Grid::new(w, h) } else { claim(&solid, &to_solid, grow, &core, false) },
        || rayon::join(|| walls.distances(2.0 * grow + 2.0), || claim(&barred, &to_solid, grow, &seeds, false)),
    );
    extra.bits.par_iter_mut().enumerate().for_each(|(i, e)| *e |= reached.bits[i] && !covered.bits[i] && f64::from(to_walls[i]) + f64::from(to_paint[i]) <= 2.0 * grow + 2.0);
    if !extra.bits.par_iter().any(|b| *b) {
        return BezPath::new();
    }

    // Tucked a pixel under what it meets, so no seam of paper shows.
    let tucked = spread(&extra, |i| solid.bits[i]);
    grid_path(&tucked, area, ppu)
}

/// Whether any of `b`'s ink may lie in `area`.
fn near(b: &Boundary, area: Rect) -> bool {
    let half = b.stroke_width.unwrap_or(0.0);
    b.path.bounding_box().inflate(half, half).overlaps(area)
}

/// `grid` and the pixels that `onto` takes with one of it above, below or
/// beside them.
fn spread(grid: &Grid, onto: impl Fn(usize) -> bool + Sync) -> Grid {
    let (w, h, was) = (grid.w, grid.h, &grid.bits);
    let mut out = grid.clone();
    out.bits.par_chunks_mut(w).enumerate().filter(|(y, _)| (1..h - 1).contains(y)).for_each(|(y, row)| {
        for x in 1..w - 1 {
            let i = y * w + x;
            row[x] |= onto(i) && (was[i - 1] || was[i + 1] || was[i - w] || was[i + w]);
        }
    });
    out
}

/// How far under the lines a colour runs, in document units.
const UNDER_LINES: f64 = 6.0;
/// The biggest speck of paper, in square units, shut in by the lines beside a
/// colour that takes the colour: the pinholes where strokes cross.
const PINHOLE: f64 = 0.5;
/// A longer one takes it too when no part of it is further than this from the
/// colour, in units: the slit left where a line thins away to nothing.
const SLIT: f64 = 1.0;

/// **The colour carried on under the lines beside it** (user 2026-12-25: "I
/// see some spots are left when I use the paint bucket"). Cut off exactly
/// where the ink begins, a fill showed a strip of paper as soon as a line was
/// straightened, smoothed or nudged.
///
/// Returns what lies under `lines` within [`UNDER_LINES`] of `paint` and
/// nearer to it than to anything else: all of a line inside the paint, half
/// of one with something else on its other side — so two colours either side
/// of a line stop just short of each other in the middle of it — and the
/// pinholes ([`PINHOLE`]) in the ink there. Never under or over `colour`, the
/// other colours of the drawing. Every one of `lines` should be opaque.
pub fn colour_under_lines(paint: &[&BezPath], lines: &[Boundary], colour: &[BezPath]) -> BezPath {
    let Some(painted) = paint.iter().filter(|p| !p.elements().is_empty()).map(|p| p.bounding_box()).reduce(|a, b| a.union(b)) else {
        return BezPath::new();
    };
    if !(painted.width() > 0.0 && painted.height() > 0.0) {
        return BezPath::new();
    }
    let area = painted.inflate(UNDER_LINES * 2.0, UNDER_LINES * 2.0);
    let ppu = (MAX_GRID / area.width().max(area.height())).min(MAX_PPU);
    let (w, h) = ((area.width() * ppu).ceil() as usize + 1, (area.height() * ppu).ceil() as usize + 1);
    if w < 3 || h < 3 {
        return BezPath::new();
    }
    let (mut ink, mut covered, mut others) = (Grid::new(w, h), Grid::new(w, h), Grid::new(w, h));
    draw_lines(lines.iter().filter(|b| near(b, area)), &mut ink, area, ppu, 0.0, false);
    draw_fills(paint, &mut covered, area, ppu, FILL_RULE == FillMode::EvenOdd);
    let colours: Vec<&BezPath> = colour.iter().filter(|c| c.bounding_box().overlaps(area)).collect();
    draw_fills(&colours, &mut others, area, ppu, false);


    // Everything else there is: bare paper, but for the pinholes, and colour.
    let reach = UNDER_LINES * ppu;
    let to_paint = covered.distances(reach);
    let paper = |i: usize| !ink.bits[i] && !covered.bits[i] && !others.bits[i];
    let most = ((PINHOLE * ppu * ppu) as usize).max(1);
    let mut pinhole = Grid::new(w, h);
    // A stretch of paper that is no pinhole is left as soon as that shows, and
    // so is any that runs into it.
    let mut seen = vec![0u8; w * h];
    const DROPPED: u8 = 2;
    let (mut stack, mut members): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
    for (x, y) in pixels(w, h, |i| f64::from(to_paint[i]) <= reach && paper(i)) {
        let start = y * w + x;
        if seen[start] != 0 {
            continue;
        }
        members.clear();
        stack.clear();
        stack.push(start);
        seen[start] = 1;
        let (mut open, mut slit) = (false, true);
        while let Some(i) = stack.pop() {
            members.push(i);
            slit &= f64::from(to_paint[i]) <= SLIT * ppu;
            let (x, y) = (i % w, i / w);
            if x == 0 || y == 0 || x + 1 == w || y + 1 == h || (!slit && members.len() > most) {
                open = true;
                break;
            }
            for j in [i - 1, i + 1, i - w, i + w] {
                // Shut in by ink alone: a speck of paper beside a colour is
                // that colour's.
                open |= others.bits[j] || seen[j] == DROPPED;
                if seen[j] == 0 && paper(j) {
                    seen[j] = 1;
                    stack.push(j);
                }
            }
            if open {
                break;
            }
        }
        if open {
            members.iter().chain(&stack).for_each(|&i| seen[i] = DROPPED);
        } else {
            members.iter().for_each(|&i| pinhole.bits[i] = true);
        }
    }
    let mut elsewhere
 = Grid::new(w, h);
    elsewhere.bits.par_iter_mut().enumerate().for_each(|(i, e)| *e = !covered.bits[i] && !pinhole.bits[i] && !ink.bits[i]);
    // Half way to the line's far side, and up to a colour already under it.
    let (to_other, to_colour) = rayon::join(|| elsewhere.distances(reach + 2.0), || others.distances(4.0));
    // A colour lying under the line already is met, with no seam between.
    let meets = |i: usize| f64::from(to_colour[i]) <= 4.0 && f64::from(to_other[i]) >= f64::from(to_colour[i]) + 2.0;
    let mut under = Grid::new(w, h);
    under.bits.par_iter_mut().enumerate().for_each(|(i, u)| {
        *u = pinhole.bits[i] || (ink.bits[i] && f64::from(to_paint[i]) <= reach && f64::from(to_colour[i]) >= 1.0 && (f64::from(to_paint[i]) + 1.5 <= f64::from(to_other[i]) || meets(i)));
    });
    // A pinhole fills whole, whatever is nearest, and tucks under the ink
    // that shuts it in.
    for (x, y) in pixels(w, h, |i| pinhole.bits[i]) {
        let i = y * w + x;
        for j in [i - 1, i + 1, i - w, i + w] {
            under.bits[j] |= ink.bits[j] && !others.bits[j];
        }
    }
    if !under.bits.par_iter().any(|b| *b) {
        return BezPath::new();
    }
    // Joined to the paint: a pixel back into it.
    let joined = spread(&under, |i| covered.bits[i]);
    grid_path(&joined, area, ppu)
}

/// The most lines the exact pass cuts the fill from. Past this (a fill
/// across a whole background of thousands of traced strokes) the traced
/// fill is kept: the booleans would take seconds, and at that size the
/// pixel edge does not show.
const MAX_EXACT_INK: usize = 3000;

/// `grid`'s set pixels as closed loops in document space, the staircase
/// smoothed.
/// **Where lines end**: whether each pixel is within `reach` of the end of a
/// line, given the walls thinned to their centrelines ([`thin`]); an end is a
/// centreline pixel with one neighbour on it, or none (a dot).
fn line_end_zone(spine: &Grid, reach: f64) -> Vec<bool> {
    let mut ends = Grid::new(spine.w, spine.h);
    for i in spine_ends(spine) {
        ends.bits[i] = true;
    }
    ends.distances(reach).into_par_iter().map(|d| f64::from(d) <= reach).collect()
}

/// The thickest wall, in pixels from its middle to its edge, whose ends are
/// followed.
const DEEPEST_PX: f64 = 256.0;

/// How deep in the ink the pixel (`x`, `y`) is, in steps of 1 and √2 to the
/// nearest pixel off it, up to [`DEEPEST_PX`]; `least` is known to be no more
/// than that.
///
/// Looked for ring by ring round the one pixel (user 2026-12-26: "the color
/// fill still has some delay"): only the pixels along the last stretch of a
/// line are asked about, and every pixel of the grid used to be measured.
fn depth_at(walls: &Grid, x: isize, y: isize, least: f64) -> f64 {
    const DIAG: f64 = std::f64::consts::SQRT_2;
    let (w, h) = (walls.w as isize, walls.h as isize);
    let off = |x: isize, y: isize| x >= 0 && y >= 0 && x < w && y < h && !walls.bits[(y * w + x) as usize];
    if off(x, y) {
        return 0.0;
    }
    let mut best = DEEPEST_PX;
    // A pixel on ring `r` is between `r` and `r`·√2 away.
    let mut r = ((least / DIAG).floor() as isize).max(1);
    while (r as f64) < best {
        for k in 0..=r {
            let away = (r - k) as f64 + k as f64 * DIAG;
            if away >= best {
                break;
            }
            let ring = [(r, k), (r, -k), (-r, k), (-r, -k), (k, r), (-k, r), (k, -r), (-k, -r)];
            if ring.into_iter().any(|(dx, dy)| off(x + dx, y + dy)) {
                best = away;
                break;
            }
        }
        r += 1;
    }
    best
}


/// The eight steps round a pixel, clockwise from north.
const ROUND: [(isize, isize); 8] = [(0, -1), (1, -1), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1)];

/// The pixels of a thinned grid with one neighbour, or none.
fn spine_ends(spine: &Grid) -> Vec<usize> {
    let (w, h) = (spine.w, spine.h);
    pixels(w, h, |i| {
        let (x, y) = (i % w, i / w);
        spine.bits[i]
            && x > 0
            && y > 0
            && x + 1 < w
            && y + 1 < h
            && ROUND.iter().filter(|(dx, dy)| spine.get((x as isize + dx) as usize, (y as isize + dy) as usize)).count() <= 1
    })
    .into_iter()
    .map(|(x, y)| y * w + x)
    .collect()
}

/// Where a drawn line stops: its last centreline pixel, the point its ink
/// ends, the way it was going, and half its width there, in pixels.
struct LineEnd {
    at: Point,
    tip: Point,
    way: buzz_geom::Vec2,
    half: f64,
}

/// The ends of the lines in `walls`, followed back along each centreline to
/// see that it is a line: far longer than it is wide. The corner of a thick
/// outline, or of a solid piece of ink, has a centreline running into it too,
/// and is no end.
fn line_ends(walls: &Grid, spine: &Grid) -> Vec<LineEnd> {
    let (w, h) = (walls.w as isize, walls.h as isize);
    let on = |g: &Grid, x: isize, y: isize| x >= 0 && y >= 0 && x < w && y < h && g.get(x as usize, y as usize);
    spine_ends(spine)
        .into_par_iter()
        .filter_map(|start| {
            let (mut x, mut y) = (start as isize % w, start as isize / w);
            let at = Point::new(x as f64 + 0.5, y as f64 + 0.5);
            let mut walked = vec![(x, y)];
            let mut deep = 0.0f64;
            let base = loop {
                let here = Point::new(x as f64 + 0.5, y as f64 + 0.5);
                // One step on is at most a step nearer the edge of the ink.
                deep = depth_at(walls, x, y, (deep - 1.5).max(0.0));
                let gone = here.distance(at);
                if gone >= 6.0 && gone >= deep * 2.4 + 3.0 {
                    break (here, deep);
                }
                // On along it: straight on before slantwise, never back.
                let back = &walked[walked.len().saturating_sub(4)..];
                let next = [0, 2, 4, 6, 1, 3, 5, 7]
                    .into_iter()
                    .map(|k: usize| (x + ROUND[k].0, y + ROUND[k].1))
                    .find(|&(nx, ny)| on(spine, nx, ny) && !back.contains(&(nx, ny)))?;
                // Where lines join, it is a spur and not an end.
                let set = ROUND.map(|(dx, dy)| on(spine, x + dx, y + dy));
                if (0..8).filter(|&k| !set[k] && set[(k + 1) % 8]).count() > 2 || walked.len() > 2048 {
                    return None;
                }
                (x, y) = next;
                walked.push(next);
            };
            let (base, half) = base;
            let way = (at - base).normalize();
            let mut tip = at;
            for _ in 0..(DEEPEST_PX * 4.0) as usize {
                if !on(walls, tip.x.floor() as isize, tip.y.floor() as isize) {
                    break;
                }
                tip += way * 0.5;
            }
            Some(LineEnd { at, tip, way, half })
        })
        .collect()
}

/// **The area round `start` with the gaps in its lines bridged** (user
/// 2026-12-25: "fill small and large gaps is not working properly"), `None`
/// when it is still open.
///
/// Growing every wall near a line's end takes each passage beside one for a
/// gap: a fold that stops short of the outline (user 2026-11-22: closed areas
/// "not fully filled"), a mark drawn inside. A gap in a line shows by the line
/// itself: **two ends that face each other**, up to the Gap Size apart
/// (`widest`, in pixels). An end that all but touches the line it was heading
/// for, by little more than its own width, was meant to meet it; `on_to` is
/// how much further than that an end may go on to one.
///
/// An outline is made of lines, with a few gaps in it. Loose strokes, bridged
/// one to the next, cut the space round them in pieces instead: an area shut
/// in by many bridges ([`MOST_BRIDGES`]) is none.
fn bridged(walls: &Grid, ends: &[LineEnd], start: (usize, usize), widest: f64, on_to: f64) -> Option<Grid> {
    let (w, h) = (walls.w, walls.h);
    let holds = |g: &Grid, p: Point| p.x >= 0.0 && p.y >= 0.0 && (p.x as usize) < w && (p.y as usize) < h && g.get(p.x as usize, p.y as usize);
    let bridges: Vec<(Point, Point)> = ends
        .par_iter()
        .enumerate()
        .filter_map(|(k, e)| {
            let facing = ends
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != k)
                .filter_map(|(_, o)| {
                    let across = o.tip - e.tip;
                    let gap = across.hypot();
                    if gap > widest {
                        return None;
                    }
                    let towards = gap < 2.0 || (e.way.dot(across) >= gap * 0.5 && o.way.dot(-across) >= gap * 0.5);
                    (towards || e.way.dot(o.way) < -0.5).then_some((gap, o))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, o)) = facing {
                return Some((e.at, o.at));
            }
            let reach = (e.half * 3.0).max(on_to).min(widest);
            (2..=(reach * 2.0) as usize).map(|n| e.tip + e.way * (n as f64 * 0.5)).find(|p| holds(walls, *p)).map(|p| (e.at, p + e.way))
        })
        .collect();
    if bridges.is_empty() {
        return None;
    }
    let mut closed = walls.clone();
    for &(a, b) in &bridges {
        let steps = (a.distance(b) * 2.0).ceil().max(1.0) as usize;
        for k in 0..=steps {
            let p = a.lerp(b, k as f64 / steps as f64);
            let (x, y) = (p.x as usize, p.y as usize);
            for (x, y) in [(x, y), (x + 1, y), (x, y + 1)] {
                if x < w && y < h {
                    closed.set(x, y);
                }
            }
        }
    }
    let start = if closed.get(start.0, start.1) { nearest_open(&closed, start, 6)? } else { start };
    let reached = flood(&closed, |x, y| closed.get(x, y), start)?;
    // The bridges it stops at, the two ends of a gap having made the same one.
    let beside = |p: Point| (-3..=3).any(|dx| (-3..=3).any(|dy| holds(&reached, p + buzz_geom::Vec2::new(f64::from(dx), f64::from(dy)))));
    let mut used: Vec<(Point, Point)> = Vec::new();
    for &(a, b) in &bridges {
        let steps = (a.distance(b) / 2.0).ceil().max(1.0) as usize;
        let stops = (0..=steps).map(|k| a.lerp(b, k as f64 / steps as f64)).any(|p| !holds(walls, p) && beside(p));
        if stops && !used.contains(&(b, a)) {
            used.push((a, b));
        }
    }
    (used.len() <= MOST_BRIDGES).then_some(reached)
}

/// The most gaps an outline may have closed for one fill.
const MOST_BRIDGES: usize = 6;

/// **Zhang–Suen thinning**: the set pixels of `grid` worn down to lines one
/// pixel wide down their middles, keeping every line's ends and joins.
///
/// **Sixty-four pixels at a time, and only where something can still go**
/// (user 2026-12-25: a fill took a second, nearly all of it here). It used to
/// read the whole grid, three million pixels, twice for every pixel of the
/// thickest wall's half width. Now a row is held as words of 64 pixels, the
/// rule is worked out for a word at once, and a word is looked at again only
/// when one beside it has changed. What is left is the same, pixel for pixel.
fn thin(grid: &Grid) -> Grid {
    let (w, h) = (grid.w, grid.h);
    if w < 3 || h < 3 {
        return grid.clone();
    }
    // A word of nothing on every side, so every word has eight round it.
    let across = w.div_ceil(64) + 2;
    let mut words = vec![0u64; across * (h + 2)];
    for (y, row) in grid.bits.chunks_exact(w).enumerate() {
        for (k, bits) in row.chunks(64).enumerate() {
            words[(y + 1) * across + k + 1] = bits.iter().enumerate().fold(0, |m, (b, set)| m | (u64::from(*set) << b));
        }
    }
    // The grid's own edge is never worn away.
    let inside: Vec<u64> = (0..across)
        .map(|k| (0..64).filter(|b| (k * 64 + b).checked_sub(64).is_some_and(|x| x >= 1 && x + 1 < w)).fold(0, |m, b| m | (1 << b)))
        .collect();
    let looked_at = |i: usize| (2..h).contains(&(i / across)) && inside[i % across] != 0;

    let mut look: [Vec<usize>; 2] = [Vec::new(), Vec::new()];
    let mut waiting = vec![0u8; words.len()];
    for i in (0..words.len()).filter(|&i| looked_at(i) && words[i] != 0) {
        look[0].push(i);
        look[1].push(i);
        waiting[i] = 3;
    }
    let mut remove: Vec<(usize, u64)> = Vec::new();
    while !(look[0].is_empty() && look[1].is_empty()) {
        for pass in 0..2 {
            remove.clear();
            let here = std::mem::take(&mut look[pass]);
            for i in here {
                waiting[i] &= !(1 << pass);
                let c = words[i];
                if c == 0 {
                    continue;
                }
                let west = |i: usize| (words[i] << 1) | (words[i - 1] >> 63);
                let east = |i: usize| (words[i] >> 1) | (words[i + 1] << 63);
                let (up, down) = (i - across, i + across);
                // P2..P9 clockwise from north.
                let p = [words[up], east(up), east(i), east(down), words[down], west(down), west(i), west(up)];
                // Two to six of them set, and one step from unset to set
                // going round.
                let (mut set, mut two_set) = (0u64, 0u64);
                let (mut unset, mut two_unset) = (0u64, 0u64);
                let (mut step, mut two_steps) = (0u64, 0u64);
                for k in 0..8 {
                    two_set |= set & p[k];
                    set |= p[k];
                    two_unset |= unset & !p[k];
                    unset |= !p[k];
                    let t = !p[k] & p[(k + 1) % 8];
                    two_steps |= step & t;
                    step |= t;
                }
                let (n, e, s, wst) = (p[0], p[2], p[4], p[6]);
                let ok = if pass == 0 { !(n & e & s) & !(e & s & wst) } else { !(n & e & wst) & !(n & s & wst) };
                let go = c & two_set & two_unset & step & !two_steps & ok & inside[i % across];
                if go != 0 {
                    remove.push((i, go));
                }
            }
            for &(i, go) in &remove {
                words[i] &= !go;
            }
            for &(i, _) in &remove {
                for j in [i - across - 1, i - across, i - across + 1, i - 1, i, i + 1, i + across - 1, i + across, i + across + 1] {
                    if waiting[j] == 3 || words[j] == 0 || !looked_at(j) {
                        continue;
                    }
                    for (p, list) in look.iter_mut().enumerate() {
                        if waiting[j] & (1 << p) == 0 {
                            list.push(j);
                        }
                    }
                    waiting[j] = 3;
                }
            }
        }
    }
    let mut out = Grid::new(w, h);
    for (y, row) in out.bits.chunks_exact_mut(w).enumerate() {
        for (k, bits) in row.chunks_mut(64).enumerate() {
            let word = words[(y + 1) * across + k + 1];
            if word != 0 {
                bits.iter_mut().enumerate().for_each(|(b, set)| *set = word >> b & 1 == 1);
            }
        }
    }
    out
}

fn grid_path(grid: &Grid, area: Rect, ppu: f64) -> BezPath {
    let px_to_doc = |gx: usize, gy: usize| Point::new(area.x0 + gx as f64 / ppu, area.y0 + gy as f64 / ppu);
    let mut path = BezPath::new();
    for loop_pts in trace_contours(grid) {
        let simplified = simplify(&loop_pts, 0.75);
        if simplified.len() < 3 {
            continue;
        }
        let mut points = simplified.into_iter().map(|(gx, gy)| px_to_doc(gx, gy));
        if let Some(first) = points.next() {
            path.move_to(first);
            for p in points {
                path.line_to(p);
            }
            path.close_path();
        }
    }
    path
}

/// `fill` grown a few pixels **into the walls only**, and never to the far
/// side of one: grown the same all round, it stood out past a line thinner
/// than that, as bumps along the outline (user's car roof, 2026-12-25).
fn into_ink(fill: &Grid, walls: &Grid) -> Grid {
    let (w, h) = (fill.w, fill.h);
    let around = |i: usize| [i - w - 1, i - w, i - w + 1, i - 1, i + 1, i + w - 1, i + w, i + w + 1];
    let inside = |i: usize| i % w > 0 && i % w + 1 < w && i / w > 0 && i / w + 1 < h;
    let mut grown = fill.clone();
    // Only the rim has ink beside it.
    let mut edge = pixels(w, h, |i| fill.bits[i] && inside(i) && around(i).iter().any(|&j| !fill.bits[j]));
    for step in 0..3 {
        let mut next = Vec::new();
        for (x, y) in edge {
            let i = y * w + x;
            if !inside(i) {
                continue;
            }
            for j in around(i) {
                if !walls.bits[j] || grown.bits[j] || !inside(j) {
                    continue;
                }
                // The first pixel is where the line's edge runs; the ones
                // after it stop before the space on the line's other side.
                if step == 0 || around(j).iter().all(|&k| walls.bits[k] || fill.bits[k]) {
                    grown.bits[j] = true;
                    next.push((j % w, j / w));
                }
            }
        }
        edge = next;
    }
    grown
}

/// **The fill cut from the lines themselves, as Animate fills** (user
/// 2026-11-17: "use the way Animate works"). The pixel flood says which area
/// was clicked and where gaps close; its edge is a staircase a pixel off the
/// ink, which in a small area is most of the area. So the flooded area,
/// grown a few pixels over the ink it stopped short of, has the exact
/// ink — every fill by its own rule, every line at its width — taken out of
/// it, and the piece holding `seed` is the fill: it meets the lines exactly,
/// into every corner, and no further. A hair of it is then tucked under the
/// ink (only where there is ink), so no seam of paper shows between fill
/// and line. `None` when there is too much ink near to cut exactly, or the
/// cut leaves nothing at the click: the traced fill is used.
///
/// `raster` is the flooded area already grown over that ink ([`into_ink`]).
fn exact_fill(raster: &BezPath, boundaries: &[Boundary], seed: Point, ppu: f64) -> Option<BezPath> {
    use buzz_geom::{BoolOp, BooleanOptions, FillMode, boolean, boolean_parts, union_all};
    let px = 1.0 / ppu;
    let tol = (0.2 * px).clamp(0.005, 0.05);
    let opts = BooleanOptions { tolerance: tol, fill: FillMode::NonZero, refit_curves: false, ..BooleanOptions::default() };
    let even_odd = BooleanOptions { fill: FillMode::EvenOdd, ..opts };

    let reach = 2.0 * px;
    let grown = boolean(raster, raster, BoolOp::Union, even_odd);
    let near = grown.bounding_box().inflate(reach, reach);

    // The ink near it, exactly.
    let mut ink: Vec<BezPath> = Vec::new();
    for b in boundaries {
        let half = b.stroke_width.unwrap_or(0.0);
        if !b.path.bounding_box().inflate(half, half).overlaps(near) {
            continue;
        }
        if b.filled {
            ink.push(if b.even_odd { boolean(&b.path, &b.path, BoolOp::Union, even_odd) } else { b.path.clone() });
        }
        if let Some(width) = b.stroke_width {
            for sub in subpaths(&b.path) {
                ink.push(outline_stroke(&sub, StrokeStyle::new(width), tol));
            }
        }
        if ink.len() > MAX_EXACT_INK {
            return None;
        }
    }
    if ink.is_empty() {
        return None;
    }
    let ink = union_all(&ink, opts);

    // The piece the click is in.
    let parts = boolean_parts(&grown, &ink, BoolOp::Difference, opts);
    let part = parts.into_iter().find(|p| p.winding(seed) != 0)?;

    // Tucked under the ink, never past it.
    let tuck = (0.75 * px).clamp(0.02, 0.25);
    let band: Vec<BezPath> = subpaths(&part).iter().map(|s| outline_stroke(s, StrokeStyle::new(2.0 * tuck), tol)).collect();
    let band = union_all(&band, opts);
    let under = boolean(&band, &ink, BoolOp::Intersect, opts);
    let filled = if under.elements().is_empty() { part } else { boolean(&part, &under, BoolOp::Union, opts) };
    (!filled.elements().is_empty()).then_some(filled)
}

/// The default fill rule for a bucket result: even-odd, so a traced hole reads
/// as a hole rather than being filled over.
pub const FILL_RULE: FillMode = FillMode::EvenOdd;

// ---------------------------------------------------------------------------
// A 1-bit grid
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(crate) struct Grid {
    pub(crate) w: usize,
    pub(crate) h: usize,
    bits: Vec<bool>,
}

impl Grid {
    pub(crate) fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            bits: vec![false; w * h],
        }
    }

    #[inline]
    pub(crate) fn get(&self, x: usize, y: usize) -> bool {
        self.bits[y * self.w + x]
    }

    #[inline]
    pub(crate) fn set(&mut self, x: usize, y: usize) {
        self.bits[y * self.w + x] = true;
    }

    /// Set runs of pixels, `(row, from, to)`.
    fn set_spans(&mut self, spans: &[(usize, usize, usize)]) {
        for &(y, from, to) in spans {
            self.bits[y * self.w + from..y * self.w + to].fill(true);
        }
    }

    /// Unset one pixel, so a scratch grid can be reused across many regions
    /// without reallocating one the size of the picture for each.
    #[inline]
    pub(crate) fn unset(&mut self, x: usize, y: usize) {
        self.bits[y * self.w + x] = false;
    }

    /// **How far each pixel is from the nearest set one**, in pixels: a
    /// two-pass chamfer distance (steps of 1 and √2), within a few per cent of
    /// the true distance and linear in the grid's size whatever the reach.
    /// Zero on a set pixel, and right up to `reach`: past that it says only
    /// that the pixel is further.
    ///
    /// Worked out in bands of rows side by side, each with `reach` rows more
    /// above and below it, which is as far as anything that matters to it
    /// can be.
    fn distances(&self, reach: f64) -> Vec<f32> {
        self.distances_from(reach, |i| if self.bits[i] { 0.0 } else { f32::INFINITY })
    }

    /// [`Self::distances`] with each pixel's own distance to begin with.
    fn distances_from(&self, reach: f64, begin: impl Fn(usize) -> f32 + Sync) -> Vec<f32> {
        let (w, h) = (self.w, self.h);
        // Every one is written below; zeros cost nothing to ask for, where
        // filling eight megabytes first was half the work.
        let mut d = vec![0.0f32; w * h];
        if d.is_empty() {
            return d;
        }
        let more = if reach.is_finite() { (reach.max(0.0).ceil() as usize + 1).min(h) } else { h };
        let band = h.div_ceil(rayon::current_num_threads().max(1)).max(more);
        d.par_chunks_mut(band * w).enumerate().for_each(|(k, out)| {
            let (first, rows) = (k * band, out.len() / w);
            let (top, end) = (first.saturating_sub(more), (first + rows + more).min(h));
            let mut near: Vec<f32> = (top * w..end * w).map(&begin).collect();
            chamfer(&mut near, w);
            out.copy_from_slice(&near[(first - top) * w..(first - top + rows) * w]);
        });
        d
    }
}

/// The two passes of [`Grid::distances`] over rows of `w`, zero where a pixel
/// is set and infinite elsewhere.
fn chamfer(d: &mut [f32], w: usize) {
    const DIAG: f32 = std::f32::consts::SQRT_2;
    let h = d.len() / w;
    // A row from the one before it.
    let down = |now: &mut [f32], before: &[f32]| {
        for (v, b) in now.iter_mut().zip(before) {
            *v = v.min(b + 1.0);
        }
        for (v, b) in now[1..].iter_mut().zip(before) {
            *v = v.min(b + DIAG);
        }
        for (v, b) in now.iter_mut().zip(&before[1..]) {
            *v = v.min(b + DIAG);
        }
    };
    let along = |v: &mut f32, last: &mut f32| {
        *v = v.min(*last + 1.0);
        *last = *v;
    };
    for y in 0..h {
        let (above, here) = d.split_at_mut(y * w);
        if y > 0 {
            down(&mut here[..w], &above[(y - 1) * w..]);
        }
        let mut last = f32::INFINITY;
        here[..w].iter_mut().for_each(|v| along(v, &mut last));
    }
    for y in (0..h).rev() {
        let (here, below) = d.split_at_mut((y + 1) * w);
        if y + 1 < h {
            down(&mut here[y * w..], &below[..w]);
        }
        let mut last = f32::INFINITY;
        here[y * w..].iter_mut().rev().for_each(|v| along(v, &mut last));
    }
}

/// The pixels of a grid of `w` by `h` that `pick` takes, in order, looked for
/// in every row at once.
fn pixels(w: usize, h: usize, pick: impl Fn(usize) -> bool + Sync) -> Vec<(usize, usize)> {
    (0..h).into_par_iter().flat_map_iter(|y| (0..w).filter(|x| pick(y * w + x)).map(|x| (x, y)).collect::<Vec<_>>()).collect()
}

/// Split a path into its subpaths, one per `MoveTo`, so each contour can be
/// stroked and rasterised as the independent wall it is.
fn subpaths(path: &BezPath) -> Vec<BezPath> {
    let mut out: Vec<BezPath> = Vec::new();
    let mut current = BezPath::new();
    for el in path.elements() {
        if matches!(el, buzz_geom::PathEl::MoveTo(_)) && !current.elements().is_empty() {
            out.push(std::mem::take(&mut current));
        }
        current.push(*el);
    }
    if !current.elements().is_empty() {
        out.push(current);
    }
    out
}

/// Scan-convert a filled path into the grid with the non-zero rule.
pub(crate) fn rasterise_fill(path: &BezPath, grid: &mut Grid, area: Rect, ppu: f64) {
    rasterise_fill_rule(path, grid, area, ppu, false);
}

/// [`rasterise_fill`] under the even-odd rule when `even_odd`.
pub(crate) fn rasterise_fill_rule(path: &BezPath, grid: &mut Grid, area: Rect, ppu: f64, even_odd: bool) {
    let spans = fill_spans(path, (grid.w, grid.h), area, ppu, even_odd);
    grid.set_spans(&spans);
}

/// The runs of pixels, `(row, from, to)`, a filled path covers in a grid of
/// `size` over `area`.
fn fill_spans(path: &BezPath, size: (usize, usize), area: Rect, ppu: f64, even_odd: bool) -> Vec<(usize, usize, usize)> {
    let (w, h) = size;
    let mut spans = Vec::new();
    // Flatten into polylines, in grid coordinates.
    let tol = 0.2 / ppu;
    let mut subpaths: Vec<Vec<Point>> = Vec::new();
    let mut current: Vec<Point> = Vec::new();
    kurbo::flatten(path.iter(), tol, |el| match el {
        buzz_geom::PathEl::MoveTo(p) => {
            if current.len() > 1 {
                subpaths.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
            current.push(p);
        }
        buzz_geom::PathEl::LineTo(p) => current.push(p),
        buzz_geom::PathEl::ClosePath => {
            if current.len() > 1 {
                subpaths.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        }
        _ => {}
    });
    if current.len() > 1 {
        subpaths.push(current);
    }

    // Edges, in grid space.
    struct Edge {
        y0: f64,
        y1: f64,
        x_at_y0: f64,
        dxdy: f64,
        dir: i32,
    }
    let mut edges: Vec<Edge> = Vec::new();
    let gx = |p: Point| (p.x - area.x0) * ppu;
    let gy = |p: Point| (p.y - area.y0) * ppu;
    for sub in &subpaths {
        for i in 0..sub.len() {
            let a = sub[i];
            let b = sub[(i + 1) % sub.len()];
            let (ax, ay) = (gx(a), gy(a));
            let (bx, by) = (gx(b), gy(b));
            if (ay - by).abs() < f64::EPSILON {
                continue;
            }
            let (top, bot, dir) = if ay < by {
                ((ax, ay), (bx, by), 1)
            } else {
                ((bx, by), (ax, ay), -1)
            };
            edges.push(Edge {
                y0: top.1,
                y1: bot.1,
                x_at_y0: top.0,
                dxdy: (bot.0 - top.0) / (bot.1 - top.1),
                dir,
            });
        }
    }
    if edges.is_empty() {
        return spans;
    }

    // Edges by the first row they cross, so each row looks only at the edges
    // spanning it rather than every edge of the drawing.
    edges.sort_by(|a, b| a.y0.total_cmp(&b.y0));
    let mut next = 0;
    let mut active: Vec<usize> = Vec::new();
    let mut xs: Vec<(f64, i32)> = Vec::new();
    // From the first row it reaches to the last: a drawing is thousands of
    // small outlines, and each used to look at every row of the grid.
    for py in (edges[0].y0 - 0.5).floor().max(0.0) as usize..h {
        let y = py as f64 + 0.5;
        while next < edges.len() && edges[next].y0 <= y {
            active.push(next);
            next += 1;
        }
        active.retain(|&i| edges[i].y1 > y);
        if active.is_empty() && next == edges.len() {
            break;
        }
        // Crossings this scanline, with winding direction.
        xs.clear();
        for &i in &active {
            let e = &edges[i];
            if y >= e.y0 && y < e.y1 {
                xs.push((e.x_at_y0 + (y - e.y0) * e.dxdy, e.dir));
            }
        }
        if xs.len() < 2 {
            continue;
        }
        xs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut winding = 0;
        for pair in xs.windows(2) {
            winding += pair[0].1;
            let inside = if even_odd { winding % 2 != 0 } else { winding != 0 };
            if inside {
                // A pixel is in when its **centre** is, as the rows are
                // sampled. It used to take only pixels the span covered edge
                // to edge, so a line under two pixels thick could miss every
                // pixel of a row and leave a hole the bucket leaked through.
                let x_start = (pair[0].0 - 0.5).max(0.0).ceil() as usize;
                let x_end = (pair[1].0 - 0.5).min(w as f64).ceil().max(0.0) as usize;
                if x_start < x_end.min(w) {
                    spans.push((py, x_start, x_end.min(w)));
                }
            }
        }
    }
    spans
}

/// Lines drawn into a grid, their outlines worked out side by side. Not for
/// [`Drawn`]'s walls: nothing there may wait on rayon.
///
/// `thinnest` is the least width a line is drawn at; with `edged`, a filled
/// line's own edge is drawn that wide too, as [`draw_walls`] draws it.
fn draw_lines<'a>(lines: impl Iterator<Item = &'a Boundary>, grid: &mut Grid, area: Rect, ppu: f64, thinnest: f64, edged: bool) {
    enum Piece<'a> {
        Fill(&'a Boundary),
        Line(BezPath, f64),
    }
    let mut pieces: Vec<Piece> = Vec::new();
    for b in lines {
        if b.filled {
            pieces.push(Piece::Fill(b));
        }
        let width = match b.stroke_width {
            Some(width) => Some(width.max(thinnest)),
            None => (b.filled && edged).then_some(thinnest),
        };
        if let Some(width) = width {
            pieces.extend(subpaths(&b.path).into_iter().map(|sub| Piece::Line(sub, width)));
        }
    }
    let size = (grid.w, grid.h);
    let spans: Vec<Vec<(usize, usize, usize)>> = pieces
        .par_iter()
        .map(|p| match p {
            Piece::Fill(b) => fill_spans(&b.path, size, area, ppu, b.even_odd),
            Piece::Line(sub, width) => fill_spans(&outline_stroke(sub, StrokeStyle::new(*width), 0.25 / ppu), size, area, ppu, false),
        })
        .collect();
    spans.iter().for_each(|s| grid.set_spans(s));
}

/// [`rasterise_fill`] of many shapes, side by side.
fn draw_fills(paths: &[&BezPath], grid: &mut Grid, area: Rect, ppu: f64, even_odd: bool) {
    let size = (grid.w, grid.h);
    let spans: Vec<_> = paths.par_iter().map(|p| fill_spans(p, size, area, ppu, even_odd)).collect();
    spans.iter().for_each(|s| grid.set_spans(s));
}

// ---------------------------------------------------------------------------
// Contour tracing
// ---------------------------------------------------------------------------

/// Trace the boundary of the set pixels into closed loops of grid points.
///
/// Directed boundary edges are collected — each set pixel contributes an edge
/// on every side where its neighbour is unset — and chained end-to-end into
/// loops. Interior holes fall out as their own loops.
///
/// Winding: the fill is always on the walker's right, so an outer loop runs
/// clockwise on screen (positive shoelace area in y-down grid space) and a
/// hole the other way.
///
/// **Corner contacts.** Two set pixels that touch only at a corner leave that
/// grid corner with *two* outgoing edges (and two incoming). A one-edge-per-
/// corner map keeps only the later of them, so the walk loses an edge and
/// closes its loop with a straight chord across the shape. Each corner here
/// holds every outgoing direction, and the walk takes, at a corner, the
/// leftmost way on that is available (left turn, else straight, else right).
/// At a diagonal contact that always crosses from one pixel to the other, so
/// pixels of one region that touch at a corner stay one connected piece (as
/// the fill is 8-connected and the hole 4-connected, which keeps a hole a
/// hole), the choice depends only on the heading in so it cannot vary from run
/// to run, and corners without a contact have one way on and behave exactly
/// as before.
pub(crate) fn trace_contours(grid: &Grid) -> Vec<Vec<(usize, usize)>> {
    // Headings, clockwise on screen: 0 right, 1 down, 2 left, 3 up.
    const DX: [isize; 4] = [1, 0, -1, 0];
    const DY: [isize; 4] = [0, 1, 0, -1];

    // The directed edges leaving each grid corner, as a bit per heading, walking
    // the fill so the interior is on a consistent side.
    // One byte a corner, a row of corners more each way than there are pixels.
    let across = grid.w + 1;
    let mut out = vec![0u8; across * (grid.h + 1)];
    let filled = |x: isize, y: isize| {
        x >= 0
            && y >= 0
            && (x as usize) < grid.w
            && (y as usize) < grid.h
            && grid.get(x as usize, y as usize)
    };
    let row = |y: usize| &grid.bits[y * grid.w..(y + 1) * grid.w];
    let blank = vec![false; grid.w];
    for y in 0..grid.h {
        let here = row(y);
        if !here.contains(&true) {
            continue;
        }
        let (above, below) = (if y > 0 { row(y - 1) } else { &blank }, if y + 1 < grid.h { row(y + 1) } else { &blank });
        for x in 0..grid.w {
            // Nothing there, or nothing but fill round it: no edge.
            if !here[x] || (above[x] && below[x] && x > 0 && here[x - 1] && here.get(x + 1) == Some(&true)) {
                continue;
            }
            let (xi, yi) = (x as isize, y as isize);
            // Corners of this pixel, clockwise: (x,y) (x+1,y) (x+1,y+1) (x,y+1).
            // A side is a boundary when the neighbour across it is unset. Emit
            // it directed so the fill is on the right.
            if !filled(xi, yi - 1) {
                out[y * across + x] |= 1 << 0; // top, left→right
            }
            if !filled(xi + 1, yi) {
                out[y * across + x + 1] |= 1 << 1; // right, top→bottom
            }
            if !filled(xi, yi + 1) {
                out[(y + 1) * across + x + 1] |= 1 << 2; // bottom, right→left
            }
            if !filled(xi - 1, yi) {
                out[(y + 1) * across + x] |= 1 << 3; // left, bottom→top
            }
        }
    }

    // **Loops are started in raster order**, so the same picture always traces
    // the same: a bucket fill, and a trace, has to be reproducible or the same
    // document saved twice is two different documents.
    //
    // Edges already walked are kept beside `out`, which is left whole so the
    // turn choice at a corner never depends on what has been used.
    let mut used = vec![0u8; out.len()];
    let mut loops = Vec::new();
    let starts = (0..out.len()).filter(|&i| out[i] != 0).flat_map(|i| (0..4).filter({ let mask = out[i]; move |d: &usize| mask & (1 << *d) != 0 }).map(move |d| (i, d)));
    for (i, start_d) in starts {
        let start = (i % across, i / across);
        if used[i] & (1 << start_d) != 0 {

            continue;
        }
        let mut loop_pts = Vec::new();
        let (mut p, mut d) = (start, start_d);
        loop {
            used[p.1 * across + p.0] |= 1 << d;
            loop_pts.push(p);
            let n = (
                (p.0 as isize + DX[d]) as usize,
                (p.1 as isize + DY[d]) as usize,
            );
            let mask = out[n.1 * across + n.0];
            // Leftmost way on: left turn, else straight, else right.
            let Some(nd) = [(d + 3) % 4, d, (d + 1) % 4]
                .into_iter()
                .find(|&nd| mask & (1 << nd) != 0)
            else {
                break;
            };
            p = n;
            d = nd;
            // Closed when the next edge is the one the loop began with — not
            // merely when the start *corner* is reached again, which at a
            // corner contact happens mid-loop.
            if (p, d) == (start, start_d) {
                break;
            }
        }
        if loop_pts.len() >= 4 {
            loops.push(loop_pts);
        }
    }
    loops
}

/// Drop collinear points, then Douglas–Peucker to smooth the staircase the
/// pixel grid produces, with `epsilon` in grid pixels.
pub(crate) fn simplify(points: &[(usize, usize)], epsilon: f64) -> Vec<(usize, usize)> {
    if points.len() < 3 {
        return points.to_vec();
    }
    // Collinear removal first — cheap, and it takes long straight runs down to
    // their endpoints before the recursive pass.
    let pts: Vec<(f64, f64)> = points.iter().map(|&(x, y)| (x as f64, y as f64)).collect();
    let kept = douglas_peucker(&pts, epsilon);
    kept.into_iter()
        .map(|(x, y)| (x.round() as usize, y.round() as usize))
        .collect()
}

fn douglas_peucker(points: &[(f64, f64)], epsilon: f64) -> Vec<(f64, f64)> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let (first, last) = (points[0], points[points.len() - 1]);
    let mut index = 0;
    let mut max = 0.0;
    for (i, &p) in points.iter().enumerate().take(points.len() - 1).skip(1) {
        let d = perpendicular_distance(p, first, last);
        if d > max {
            max = d;
            index = i;
        }
    }
    if max > epsilon {
        let mut left = douglas_peucker(&points[..=index], epsilon);
        let right = douglas_peucker(&points[index..], epsilon);
        left.pop();
        left.extend(right);
        left
    } else {
        vec![first, last]
    }
}

fn perpendicular_distance(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt();
    if len < f64::EPSILON {
        return ((p.0 - a.0).powi(2) + (p.1 - a.1).powi(2)).sqrt();
    }
    ((p.0 - a.0) * dy - (p.1 - a.1) * dx).abs() / len
}

#[cfg(test)]
mod tests {
    use super::*;
    use buzz_geom::Shape as _;
    use kurbo::Circle;

    /// Blobs, bars and holes laid at random into a grid of `w` by `h`.
    fn scribble(w: usize, h: usize, seed: u64) -> Grid {
        let mut at = seed;
        let mut next = |n: usize| {
            at = at.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (at >> 33) as usize % n.max(1)
        };
        let mut g = Grid::new(w, h);
        for k in 0..60 {
            let (cx, cy, rx, ry) = (next(w), next(h), 1 + next(w / 5), 1 + next(h / 5));
            for y in cy.saturating_sub(ry)..(cy + ry).min(h) {
                for x in cx.saturating_sub(rx)..(cx + rx).min(w) {
                    let round = k % 3 == 0 || (x.abs_diff(cx) * ry).pow(2) + (y.abs_diff(cy) * rx).pow(2) <= (rx * ry).pow(2);
                    if round {
                        g.bits[y * w + x] = k % 4 != 3;
                    }
                }
            }
        }
        g
    }

    /// **The quick thinning leaves what the plain one does**, pixel for pixel
    /// (user 2026-12-25, fills in an instant): Zhang and Suen's rule read off
    /// the page, on scribbles whose rows end inside, at and past a word.
    #[test]
    fn thinning_by_words_leaves_what_the_plain_rule_does() {
        let plain = |grid: &Grid| {
            let (w, h) = (grid.w, grid.h);
            let mut g = grid.clone();
            loop {
                let mut changed = false;
                for pass in 0..2 {
                    let mut remove = Vec::new();
                    for y in 1..h - 1 {
                        for x in 1..w - 1 {
                            let p = [(x, y - 1), (x + 1, y - 1), (x + 1, y), (x + 1, y + 1), (x, y + 1), (x - 1, y + 1), (x - 1, y), (x - 1, y - 1)]
                                .map(|(x, y)| g.get(x, y));
                            let b = p.iter().filter(|v| **v).count();
                            let a = (0..8).filter(|&i| !p[i] && p[(i + 1) % 8]).count();
                            let (n, e, s, wst) = (p[0], p[2], p[4], p[6]);
                            let ok = if pass == 0 { !(n && e && s) && !(e && s && wst) } else { !(n && e && wst) && !(n && s && wst) };
                            if g.get(x, y) && (2..=6).contains(&b) && a == 1 && ok {
                                remove.push(y * w + x);
                            }
                        }
                    }
                    changed |= !remove.is_empty();
                    remove.into_iter().for_each(|i| g.bits[i] = false);
                }
                if !changed {
                    return g;
                }
            }
        };
        for (k, (w, h)) in [(3, 3), (63, 40), (64, 64), (65, 50), (130, 90), (128, 128), (200, 71)].into_iter().enumerate() {
            let grid = scribble(w, h, 7 + k as u64);
            assert!(thin(&grid).bits == plain(&grid).bits, "{w} by {h}");
        }
    }

    /// **Distances worked out in bands are the ones the whole grid gives**, up
    /// to the reach asked for, and never short of it past that.
    #[test]
    fn distances_in_bands_match_the_whole_grid() {
        for (k, (w, h)) in [(1, 9), (40, 300), (150, 333)].into_iter().enumerate() {
            let mut grid = scribble(w, h, 90 + k as u64);
            for i in 0..w * h {
                grid.bits[i] &= i % 7 == 0;
            }
            let whole = grid.distances(f64::INFINITY);
            for reach in [0.5, 6.0, 25.0] {
                for (a, b) in grid.distances(reach).into_iter().zip(&whole) {
                    assert!(if f64::from(*b) <= reach { a == *b } else { f64::from(a) > reach }, "{w} by {h}, reach {reach}: {a} for {b}");
                }
            }
        }
    }

    /// **How deep in the ink one pixel is, looked for round it alone, is what
    /// measuring the whole grid gives**, whatever is already known of it.
    #[test]
    fn depth_at_one_pixel_matches_the_whole_grid() {
        for (k, (w, h)) in [(90, 70), (150, 333)].into_iter().enumerate() {
            let grid = scribble(w, h, 40 + k as u64);
            let paper = Grid { w, h, bits: grid.bits.iter().map(|b| !b).collect() };
            let whole = paper.distances(f64::INFINITY);
            for (i, want) in whole.iter().enumerate() {
                let (x, y, want) = ((i % w) as isize, (i / w) as isize, f64::from(*want).min(DEEPEST_PX));
                for least in [0.0, want * 0.5, (want - 0.1).max(0.0)] {
                    let got = depth_at(&grid, x, y, least);
                    assert!((got - want).abs() < 1e-3, "{x},{y} of {w} by {h}: {got} for {want}");
                }
            }
        }
    }

    /// **A fill takes no time to speak of** (user 2026-12-25: "the ink bucket
    /// takes approx 1 sec for the colour to fill … it shall be
    /// instantaneous"). A ring with a gap in it, wider than the first window,
    /// beside a car's worth of solid ink, which is what took the time. The
    /// limit leaves room for a test build on a busy computer.
    #[test]
    fn a_fill_beside_solid_ink_is_quick() {
        let c = Point::new(700.0, 400.0);
        let solid = Boundary { path: Circle::new((400.0, 1200.0), 380.0).to_path(0.1), filled: true, stroke_width: None, even_odd: false };
        let walls = [a_whole_scene(), solid, brush_ring(c, 120.0, 1.5, 6.0)];
        let began = std::time::Instant::now();
        let region = fill_region(&walls, c, GapSize::Small).expect("the gap closes");
        let took = began.elapsed();
        assert!(region.bounding_box().width() < 246.0, "leaked: {:?}", region.bounding_box());
        assert!(region.area().abs() > 40_000.0, "fills whole: {}", region.area());
        assert!(took.as_secs_f64() < 8.0, "a fill took {took:?}");
    }

    /// A box `side` across with a gap of `gap` between the ink either side of
    /// it, in the middle of its right edge.
    fn box_with_a_gap(side: f64, gap: f64, width: f64) -> Boundary {
        let (half, mid) = ((gap + width) / 2.0, side / 2.0);
        thin_lines(
            &[(side, mid - half), (side, 0.0), (0.0, 0.0), (0.0, side), (side, side), (side, mid + half)].map(|(x, y)| Point::new(x, y)),
            false,
            width,
        )
    }

    /// **Every Gap Size closes the gaps it says, wherever the drawing is**
    /// (user 2026-12-25: "fill small and large gaps is not working properly"):
    /// on its own, with a closed room beside it that the gap opens into, and
    /// inside a closed outline, with thin lines and thick. The area with the
    /// gap in it fills, whole and alone. It used to fill the other room with
    /// it at every size, to spill round the outside of a small drawing at
    /// Large, and to miss a gap in a thick line at Small. A wider gap is left
    /// open.
    #[test]
    fn every_gap_size_closes_its_gaps_wherever_they_lead() {
        let at = |x: f64, y: f64| Point::new(x, y);
        let side = 120.0;
        let cases: Vec<(f64, f64, GapSize)> =
            [1.3, 16.0].into_iter().flat_map(|w| [2.0, 12.0, 28.0].into_iter().flat_map(move |g| GapSize::ALL.map(|size| (w, g, size)))).collect();
        cases.into_par_iter().for_each(|(width, gap, size)| {
            let inside = (side - width) * (side - width);
            let room = || thin_lines(&[at(side, 0.0), at(2.0 * side, 0.0), at(2.0 * side, side), at(side, side)], false, width);
            let body = || thin_lines(&[at(-60.0, -60.0), at(180.0, -60.0), at(180.0, 180.0), at(-60.0, 180.0)], true, width);
            for (what, others) in [("alone", vec![]), ("a room beside it", vec![room()]), ("in a closed outline", vec![body()])] {
                let mut walls = others;
                walls.push(box_with_a_gap(side, gap, width));
                let area = fill_region(&walls, at(60.0, 60.0), size).map(|r| r.area().abs());
                let what = format!("{what}: gap {gap} in a line {width} wide, {size:?}: {area:?} of {inside}");
                if gap <= 2.0 * size.document_units() {
                    assert!(area.is_some_and(|a| a > inside * 0.95 && a < inside * 1.05), "{what}");
                } else {
                    assert!(area.is_none_or(|a| a > inside * 1.5), "{what}");
                }
            }
        });
    }

    /// **Loose strokes in an area are no outline**: a page of short dashes
    /// near each other, their ends facing, still fills as one page and not as
    /// the scrap between four of them.
    #[test]
    fn loose_strokes_do_not_cut_a_fill_up() {
        let at = |x: f64, y: f64| Point::new(x, y);
        let mut walls = vec![thin_lines(&[at(0.0, 0.0), at(300.0, 0.0), at(300.0, 200.0), at(0.0, 200.0)], true, 1.3)];
        for row in 0..9 {
            for k in 0..13 {
                let (x, y) = (20.0 + 20.0 * f64::from(k), 20.0 + 20.0 * f64::from(row));
                walls.push(thin_lines(&if (row + k) % 2 == 0 { [at(x, y), at(x + 14.0, y)] } else { [at(x + 7.0, y - 7.0), at(x + 7.0, y + 7.0)] }, false, 1.3));
            }
        }
        for size in [GapSize::ExtraSmall, GapSize::Small] {
            let region = fill_region(&walls, at(150.0, 90.0), size).expect("the page fills");
            assert!(region.area().abs() > 300.0 * 200.0 * 0.85, "{size:?}: only {:.0}", region.area().abs());
        }
    }

    /// A ring of ink 3 wide and 50 in radius round `centre`, open on the
    /// right by `gap`.
    fn open_ring(cx: f64, gap: f64) -> Boundary {
        let r: f64 = 50.0;
        let half = (gap / 2.0 / r).asin();
        let mut p = BezPath::new();
        for k in 0..=120 {
            let a = half + (2.0 * std::f64::consts::PI - 2.0 * half) * k as f64 / 120.0;
            let pt = Point::new(cx + r * a.cos(), 70.0 + r * a.sin());
            if k == 0 { p.move_to(pt) } else { p.line_to(pt) }
        }
        Boundary { path: outline_stroke(&p, StrokeStyle::new(3.0), 0.05), filled: true, stroke_width: None, even_odd: false }
    }

    /// **Don't Close Gaps fills up to the nearest closed space** (user
    /// 2026-11-22). A small box with a 1-unit gap inside a big closed outline
    /// 600 units across — far wider than the first window, so the outline is
    /// only seen on a grid too coarse to see the gap: a click in the box
    /// fills out through the gap to the outline, box and all, and nothing
    /// past it. With Small gaps the gap closes and the box alone fills.
    #[test]
    fn dont_close_gaps_fills_up_to_the_nearest_closed_space() {
        let outline = thin_lines(&[Point::new(0.0, 0.0), Point::new(600.0, 0.0), Point::new(600.0, 400.0), Point::new(0.0, 400.0)], true, 1.0);
        let box_ = [Point::new(310.0, 200.0), Point::new(300.0, 200.0), Point::new(300.0, 210.0), Point::new(310.0, 210.0), Point::new(310.0, 205.6)];
        let walls = [outline, thin_lines(&box_, false, 0.4), thin_lines(&[Point::new(310.0, 204.4), Point::new(310.0, 200.0)], false, 0.4)];
        let click = Point::new(305.0, 205.0);
        let region = fill_region(&walls, click, GapSize::None).expect("it fills to the outline");
        let painted = |x: f64, y: f64| region.winding(Point::new(x, y)) != 0;
        assert!(painted(305.0, 205.0), "the box");
        assert!(painted(50.0, 50.0) && painted(550.0, 350.0), "out to the outline");
        let b = region.bounding_box();
        assert!(b.x0 > -1.0 && b.y0 > -1.0 && b.x1 < 601.0 && b.y1 < 401.0, "nothing past it: {b:?}");
        let boxed = fill_region(&walls, click, GapSize::Small).expect("the box fills");
        assert!(boxed.bounding_box().width() < 12.0, "Small closes the gap: {:?}", boxed.bounding_box());
    }

    /// **A closed area fills whole at any Gap Size** (user 2026-11-22: with a
    /// Gap Size set, "the smaller areas which are closed are also not fully
    /// filled"). A closed band longer than the first window, with a fold
    /// line from its top that stops 5 units short of its bottom — a passage
    /// Small closes: every setting fills the whole band, both sides of the
    /// fold, and nothing outside it.
    #[test]
    fn a_closed_area_with_a_fold_fills_whole_at_every_gap_size() {
        let band = thin_lines(&[Point::new(100.0, 100.0), Point::new(600.0, 100.0), Point::new(600.0, 140.0), Point::new(100.0, 140.0)], true, 1.0);
        let fold = thin_lines(&[Point::new(350.0, 100.0), Point::new(350.0, 135.0)], false, 1.0);
        let walls = [band, fold];
        for gap in GapSize::ALL {
            let region = fill_region(&walls, Point::new(150.0, 120.0), gap).unwrap_or_else(|| panic!("{gap:?}: nothing filled"));
            let painted = |x: f64, y: f64| region.winding(Point::new(x, y)) != 0;
            assert!(painted(150.0, 120.0) && painted(550.0, 120.0) && painted(350.5, 138.0), "{gap:?}: not the whole band");
            let b = region.bounding_box();
            assert!(b.x0 > 99.0 && b.x1 < 601.0 && b.y0 > 99.0 && b.y1 < 141.0, "{gap:?}: spilled: {b:?}");
        }
    }

    /// **A closed gap holds the fill at the gap** (user 2026-11-22: "the
    /// gaps are not closed properly"). With the gap closing far wider than
    /// the gap, the fill used to pour out through it — an arrowhead past
    /// the gap and a strip along the narrow space to the next drawing. It
    /// must stop at the line, and fill the ring up to it.
    #[test]
    fn a_closed_gap_holds_the_fill_at_the_gap() {
        for gap in [4.0, 8.0, 14.0, 24.0] {
            // The next ring 27 to the right: narrower than the closing.
            let walls = [open_ring(70.0, gap), open_ring(200.0, 2.0)];
            let fill = fill_region(&walls, Point::new(60.0, 70.0), GapSize::ExtraLarge).expect("the gap closes");
            let b = fill.bounding_box();
            assert!(b.x1 < 70.0 + 51.5 + 4.0, "gap {gap}: the fill reaches {:.1}, out past the ring at 121.5", b.x1);
            let inside = std::f64::consts::PI * 48.5 * 48.5;
            let area = fill.area().abs();
            assert!(area > inside * 0.97 && area < inside * 1.03, "gap {gap}: fill {area:.0} for a ring of {inside:.0}");
        }
    }

    /// A closed square outline: clicking inside fills, and the filled region is
    /// roughly the square's interior.
    #[test]
    fn a_closed_outline_fills_inside() {
        let square = Rect::new(20.0, 20.0, 120.0, 120.0);
        let boundary = Boundary {
            path: square.to_path(0.01),
            filled: false, even_odd: false,
            stroke_width: Some(2.0),
        };
        let region = fill_region(&[boundary], Point::new(70.0, 70.0), GapSize::None)
            .expect("a closed outline should fill");
        let bbox = region.bounding_box();
        // The fill lands inside the square, close to its full extent.
        assert!(bbox.x0 >= 18.0 && bbox.y0 >= 18.0, "{bbox:?}");
        assert!(bbox.x1 <= 122.0 && bbox.y1 <= 122.0, "{bbox:?}");
        assert!(
            bbox.width() > 80.0 && bbox.height() > 80.0,
            "too small: {bbox:?}"
        );
    }

    /// A square with a gap in one side leaks with no gap closing, and fills once
    /// the gap size covers it.
    #[test]
    fn a_gap_leaks_until_it_is_closed() {
        // Three sides and two stubs, leaving a ~10-unit gap in the right edge.
        let mut path = BezPath::new();
        path.move_to(Point::new(20.0, 20.0));
        path.line_to(Point::new(120.0, 20.0));
        path.line_to(Point::new(120.0, 55.0)); // stub down
        path.move_to(Point::new(120.0, 85.0)); // gap from 55 to 85
        path.line_to(Point::new(120.0, 120.0));
        path.line_to(Point::new(20.0, 120.0));
        path.line_to(Point::new(20.0, 20.0));

        let boundary = |p: &BezPath| Boundary {
            path: p.clone(),
            filled: false, even_odd: false,
            stroke_width: Some(2.0),
        };

        // No closing: the flood escapes through the gap.
        assert!(
            fill_region(&[boundary(&path)], Point::new(70.0, 70.0), GapSize::None).is_none(),
            "an open outline must not fill"
        );

        // A large enough gap size bridges the ~30-unit opening.
        let filled = fill_region(
            &[boundary(&path)],
            Point::new(70.0, 70.0),
            GapSize::ExtraLarge,
        );
        assert!(filled.is_some(), "the gap should close at Extra Large");
    }

    /// **A divider welded into the outline still blocks the flood.**
    ///
    /// A boundary whose path holds the closed rectangle *and* an open line
    /// across it — as it does once an outline and a divider have merged into
    /// one shape — must fill only the half the seed is in. Stroking the whole
    /// path at once and rasterising it under the non-zero rule let the line's
    /// band cancel against the rectangle ring where they cross, opening a gap
    /// the flood escaped through into the far half; each contour is now stroked
    /// on its own so the walls only ever add.
    #[test]
    fn a_divider_welded_into_the_outline_still_blocks_the_flood() {
        let mut combined = Rect::new(100.0, 100.0, 300.0, 220.0).to_path(0.01);
        combined.move_to(Point::new(80.0, 160.0)); // a line clean across, past both edges
        combined.line_to(Point::new(320.0, 160.0));
        let boundary = Boundary {
            path: combined,
            filled: false, even_odd: false,
            stroke_width: Some(1.0),
        };
        let region = fill_region(&[boundary], Point::new(200.0, 130.0), GapSize::None)
            .expect("the top half is enclosed and should fill");
        // Only the top half: the divider held the flood back from the bottom.
        assert!(
            region.winding(Point::new(200.0, 130.0)) != 0,
            "the clicked half"
        );
        assert!(
            region.winding(Point::new(200.0, 190.0)) == 0,
            "the flood must not have leaked into the other half"
        );
        let bbox = region.bounding_box();
        assert!(
            bbox.y1 <= 162.0,
            "the fill reached past the divider: {bbox:?}"
        );
    }

    /// Clicking on the line itself fills nothing.
    #[test]
    fn clicking_on_the_boundary_fills_nothing() {
        let square = Rect::new(20.0, 20.0, 120.0, 120.0);
        let boundary = Boundary {
            path: square.to_path(0.01),
            filled: false, even_odd: false,
            stroke_width: Some(4.0),
        };
        assert!(
            fill_region(&[boundary], Point::new(20.0, 70.0), GapSize::None).is_none(),
            "the seed sat on the outline"
        );
    }

    /// The rest of a scene: a frame of line art 2000 units across, so the
    /// layer's artwork is as big as a real shot's.
    fn a_whole_scene() -> Boundary {
        Boundary { path: Rect::new(0.0, 0.0, 2000.0, 1100.0).to_path(0.01), filled: false, even_odd: false, stroke_width: Some(2.0) }
    }

    /// A closed ring of radius `r` at `c`, drawn as a brush stroke would be: a
    /// filled outline `width` thick, no stroke — with a gap of `gap` units cut
    /// out of its right side when `gap > 0`.
    fn brush_ring(c: Point, r: f64, width: f64, gap: f64) -> Boundary {
        let mut spine = BezPath::new();
        let open = if gap > 0.0 { (gap / 2.0 / r).asin() } else { 0.0 };
        let steps = 96;
        for i in 0..=steps {
            let a = open + (std::f64::consts::TAU - 2.0 * open) * i as f64 / steps as f64;
            let p = Point::new(c.x + r * a.cos(), c.y + r * a.sin());
            if i == 0 { spine.move_to(p) } else { spine.line_to(p) }
        }
        if gap <= 0.0 {
            spine.close_path();
        }
        Boundary { path: outline_stroke(&spine, StrokeStyle::new(width), 0.01), filled: true, even_odd: false, stroke_width: None }
    }

    /// **A small region in a whole scene fills at every gap size** (user
    /// 2026-11-17: the bucket "only worked for close large gaps"). An eye 12
    /// units across, ringed by a thin stroke or a brush stroke thinner than
    /// a unit, in a shot 2000 units wide: the old single 900-pixel grid was
    /// two units a pixel there, the ring fell apart and only Large or more
    /// filled. Every setting fills it now, and only inside the ring.
    #[test]
    fn a_small_thin_lined_region_in_a_whole_scene_fills_at_every_gap_size() {
        let eye = Point::new(1000.0, 500.0);
        let mut thin = Circle::new(eye, 6.0).to_path(0.01);
        thin.close_path();
        let rings = [
            ("a stroke half a unit wide", Boundary { path: thin, filled: false, even_odd: false, stroke_width: Some(0.5) }),
            ("a brush stroke 0.4 units thick", brush_ring(eye, 6.0, 0.4, 0.0)),
        ];
        for (what, ring) in rings {
            let walls = [a_whole_scene(), ring];
            for gap in GapSize::ALL {
                let region = fill_region(&walls, eye, gap).unwrap_or_else(|| panic!("{what}, {gap:?}: nothing filled"));
                let bbox = region.bounding_box();
                assert!(bbox.width() < 14.0 && bbox.height() < 14.0, "{what}, {gap:?}: it leaked past the ring: {bbox:?}");
                if gap <= GapSize::Small {
                    assert!(bbox.width() > 10.0, "{what}, {gap:?}: the fill should reach the ring: {bbox:?}");
                }
            }
        }
    }

    /// **The gap settings close what they say, in a whole scene**: a ring
    /// whose ink stops 6 units short (a 7.5-unit cut less its round ends)
    /// leaks with Don't Close Gaps and Extra Small (which bridges 4), and
    /// fills from Small (8) up — staying inside the ring.
    #[test]
    fn each_gap_size_closes_its_gap_in_a_whole_scene() {
        let c = Point::new(700.0, 400.0);
        let walls = [a_whole_scene(), brush_ring(c, 30.0, 1.5, 7.5)];
        for gap in GapSize::ALL {
            let region = fill_region(&walls, c, gap);
            if gap <= GapSize::ExtraSmall {
                // Leaked: out into the whole scene, which is what the frame encloses.
                assert!(region.as_ref().is_none_or(|r| r.bounding_box().width() > 1000.0), "{gap:?} should not close a 6-unit gap");
            } else {
                let bbox = region.unwrap_or_else(|| panic!("{gap:?} should close a 6-unit gap")).bounding_box();
                assert!(bbox.width() < 66.0, "{gap:?}: leaked: {bbox:?}");
            }
        }
    }

    /// **A big region still fills** — the sky of the whole frame, far wider
    /// than the first window — and a click outside all the artwork fills
    /// nothing.
    #[test]
    fn a_region_wider_than_the_first_window_fills_and_open_space_does_not() {
        let walls = [a_whole_scene(), brush_ring(Point::new(1000.0, 500.0), 6.0, 0.4, 0.0)];
        let started = std::time::Instant::now();
        let sky = fill_region(&walls, Point::new(300.0, 300.0), GapSize::Medium).expect("the frame's inside fills");
        let bbox = sky.bounding_box();
        assert!(bbox.width() > 1900.0 && bbox.height() > 1000.0, "{bbox:?}");
        assert!(sky.winding(Point::new(1000.0, 500.0)) == 0, "the eye is a hole in it, not painted over");
        assert!(started.elapsed().as_secs_f64() < 8.0, "took {:?}", started.elapsed());
        assert!(fill_region(&walls, Point::new(-50.0, -50.0), GapSize::None).is_none(), "outside everything");
    }

    /// The area a fill covers, counted on a fine grid inside `within`.
    fn covered(region: &BezPath, within: Rect) -> f64 {
        let step = 0.1;
        let mut n = 0usize;
        let mut y = within.y0 + step / 2.0;
        while y < within.y1 {
            let mut x = within.x0 + step / 2.0;
            while x < within.x1 {
                if region.winding(Point::new(x, y)) != 0 {
                    n += 1;
                }
                x += step;
            }
            y += step;
        }
        n as f64 * step * step
    }

    fn thin_lines(points: &[Point], closed: bool, width: f64) -> Boundary {
        let mut path = BezPath::new();
        path.move_to(points[0]);
        for p in &points[1..] {
            path.line_to(*p);
        }
        if closed {
            path.close_path();
        }
        Boundary { path, filled: false, even_odd: false, stroke_width: Some(width) }
    }

    /// **A tiny area fills right into its corners at every gap size** (user
    /// 2026-11-17: very small areas came out as round spots). A triangle 8
    /// units a side in a whole scene: the gap closing used to shrink it to a
    /// dot and grow that back round.
    #[test]
    fn a_tiny_sharp_cornered_area_fills_into_its_corners() {
        let (a, b, c) = (Point::new(1000.0, 500.0), Point::new(1008.0, 500.0), Point::new(1004.0, 507.0));
        let walls = [a_whole_scene(), thin_lines(&[a, b, c], true, 0.3)];
        let inside = Point::new(1004.0, 502.5);
        // The triangle's own area, less the half line width round it.
        let full = 0.5 * 8.0 * 7.0;
        for gap in GapSize::ALL {
            let region = fill_region(&walls, inside, gap).unwrap_or_else(|| panic!("{gap:?}: nothing filled"));
            let got = covered(&region, Rect::new(999.0, 499.0, 1009.0, 508.0));
            assert!(got > full * 0.85, "{gap:?}: only {got:.1} of {full} filled — corners left out");
            let bbox = region.bounding_box();
            assert!(bbox.x0 > 999.5 && bbox.x1 < 1008.5 && bbox.y0 > 499.5 && bbox.y1 < 507.5, "{gap:?}: spilled: {bbox:?}");
            // Near a corner, not only round the middle.
            assert!(region.winding(Point::new(1001.2, 500.5)) != 0, "{gap:?}: the left corner is empty");
        }
    }

    /// **A tiny area with a tiny gap fills, whole, and spills nowhere**: a
    /// 10-unit box whose side has a 1.5-unit opening, with Small gaps (which
    /// close 8): all of the box, nothing outside it but the gap's own mouth.
    #[test]
    fn a_tiny_area_with_a_gap_fills_whole_without_spilling() {
        let box_ = [Point::new(1010.0, 500.0), Point::new(1000.0, 500.0), Point::new(1000.0, 510.0), Point::new(1010.0, 510.0), Point::new(1010.0, 505.75)];
        let walls = [a_whole_scene(), thin_lines(&box_, false, 0.4), thin_lines(&[Point::new(1010.0, 504.25), Point::new(1010.0, 500.0)], false, 0.4)];
        let region = fill_region(&walls, Point::new(1005.0, 505.0), GapSize::Small).expect("the box fills");
        let got = covered(&region, Rect::new(1000.0, 500.0, 1010.0, 510.0));
        assert!(got > 100.0 * 0.85, "only {got:.1} of 100 filled");
        let bbox = region.bounding_box();
        assert!(bbox.x0 > 999.5 && bbox.y0 > 499.5 && bbox.y1 < 510.5 && bbox.x1 < 1011.0, "spilled out: {bbox:?}");
        assert!(region.winding(Point::new(1000.6, 509.4)) != 0, "a corner is empty");
    }

    /// **A thin line between two tiny cells keeps them apart**: filling one
    /// leaves the other empty, at every gap size.
    #[test]
    fn a_thin_line_keeps_two_tiny_cells_apart() {
        let outline = thin_lines(&[Point::new(1000.0, 500.0), Point::new(1012.0, 500.0), Point::new(1012.0, 506.0), Point::new(1000.0, 506.0)], true, 0.3);
        let divider = thin_lines(&[Point::new(1006.0, 500.0), Point::new(1006.0, 506.0)], false, 0.2);
        let walls = [a_whole_scene(), outline, divider];
        for gap in GapSize::ALL {
            let region = fill_region(&walls, Point::new(1003.0, 503.0), gap).unwrap_or_else(|| panic!("{gap:?}: nothing filled"));
            assert!(region.winding(Point::new(1009.0, 503.0)) == 0, "{gap:?}: spilled into the next cell");
            assert!(region.bounding_box().x1 < 1006.3, "{gap:?}: crossed the line: {:?}", region.bounding_box());
            assert!(covered(&region, Rect::new(1000.0, 500.0, 1006.0, 506.0)) > 36.0 * 0.8, "{gap:?}: the cell is not filled");
        }
    }

    /// **The fill meets the lines exactly** (user 2026-11-17: "use the way
    /// Animate works"): inside a ring drawn 2 units wide, the fill is the
    /// disc out to the ink's inner edge — its area right to within a per
    /// cent, at every gap size — and reaches no further than a hair under the
    /// ink.
    #[test]
    fn the_fill_meets_the_lines_exactly() {
        let c = Point::new(1000.0, 500.0);
        let walls = [a_whole_scene(), Boundary { path: Circle::new(c, 20.0).to_path(0.001), filled: false, even_odd: false, stroke_width: Some(2.0) }];
        let inner = std::f64::consts::PI * 19.0 * 19.0;
        for gap in GapSize::ALL {
            let region = fill_region(&walls, c, gap).unwrap_or_else(|| panic!("{gap:?}: nothing filled"));
            let area = region.area().abs();
            assert!(area > inner * 0.995 && area < inner * 1.04, "{gap:?}: {area:.1} where the inside is {inner:.1}");
            let bbox = region.bounding_box();
            assert!(bbox.width() < 38.6 && bbox.width() > 37.9, "{gap:?}: edge {bbox:?}");
        }
    }

    /// **Traced line art, the way the user's door is drawn**: the lines are
    /// one filled black shape whose holes are the small areas between them.
    /// A click in a hole 1.5 units wide — near its edge too — fills that
    /// hole exactly, at every gap size.
    #[test]
    fn a_small_hole_in_traced_line_art_fills_exactly() {
        let mut art = Rect::new(990.0, 490.0, 1030.0, 530.0).to_path(0.01);
        let hole = Rect::new(1000.0, 500.0, 1001.5, 515.0);
        // The hole wound the other way, as a traced outline's holes are.
        art.move_to(Point::new(hole.x0, hole.y0));
        art.line_to(Point::new(hole.x0, hole.y1));
        art.line_to(Point::new(hole.x1, hole.y1));
        art.line_to(Point::new(hole.x1, hole.y0));
        art.close_path();
        let walls = [a_whole_scene(), Boundary { path: art, filled: true, even_odd: false, stroke_width: None }];
        for gap in GapSize::ALL {
            for x in [1000.75, 1000.15, 1001.35] {
                let region = fill_region(&walls, Point::new(x, 507.0), gap).unwrap_or_else(|| panic!("{gap:?} at {x}: nothing filled"));
                let area = region.area().abs();
                // The hole, and at most a quarter-unit tuck under the ink round its 33-unit edge.
                assert!(area > 22.5 * 0.97 && area < 22.5 + 33.0 * 0.25, "{gap:?} at {x}: {area:.2} for a hole of 22.5");
                let bbox = region.bounding_box();
                assert!(bbox.x0 > 999.7 && bbox.x1 < 1001.8 && bbox.y0 > 499.7 && bbox.y1 < 515.3, "{gap:?} at {x}: {bbox:?}");
            }
        }
    }

    #[test]
    fn gap_sizes_increase() {
        let sizes = GapSize::ALL.map(|g| g.document_units());
        for pair in sizes.windows(2) {
            assert!(pair[1] > pair[0], "gap sizes must increase: {sizes:?}");
        }
    }

    // ---- contour tracing ------------------------------------------------------

    /// A grid from rows of text: `X` is a set pixel, anything else is unset.
    fn grid_from(rows: &[&str]) -> Grid {
        let w = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let mut grid = Grid::new(w, rows.len());
        for (y, row) in rows.iter().enumerate() {
            for (x, c) in row.bytes().enumerate() {
                if c == b'X' {
                    grid.set(x, y);
                }
            }
        }
        grid
    }

    fn is_set(grid: &Grid, x: isize, y: isize) -> bool {
        x >= 0 && y >= 0 && (x as usize) < grid.w && (y as usize) < grid.h && grid.get(x as usize, y as usize)
    }

    /// Twice the signed (shoelace) area of a loop, in y-down grid space, so an
    /// outer loop is positive and a hole negative.
    fn twice_area(points: &[(usize, usize)]) -> i64 {
        let n = points.len();
        (0..n)
            .map(|i| {
                let (x0, y0) = points[i];
                let (x1, y1) = points[(i + 1) % n];
                x0 as i64 * y1 as i64 - x1 as i64 * y0 as i64
            })
            .sum()
    }

    /// Trace `rows` and hold the result to the true pixel boundary: every step
    /// is one unit along a grid line with the set pixel on its right and an
    /// unset one on its left, no edge is used twice, every boundary edge of
    /// every set pixel is used, and so the signed areas add up to exactly the
    /// pixel count.
    fn trace_exact(rows: &[&str]) -> Vec<Vec<(usize, usize)>> {
        let grid = grid_from(rows);
        let loops = trace_contours(&grid);

        let mut seen = std::collections::HashSet::new();
        let mut edges = 0usize;
        let mut twice = 0i64;
        for lp in &loops {
            assert!(lp.len() >= 4, "a loop too short to be a shape: {lp:?}");
            for i in 0..lp.len() {
                let (a, b) = (lp[i], lp[(i + 1) % lp.len()]);
                let (ax, ay) = (a.0 as isize, a.1 as isize);
                let (dx, dy) = (b.0 as isize - ax, b.1 as isize - ay);
                assert_eq!(dx.abs() + dy.abs(), 1, "a chord, not a pixel edge: {a:?} -> {b:?}");
                let (right, left) = match (dx, dy) {
                    (1, 0) => ((ax, ay), (ax, ay - 1)),
                    (0, 1) => ((ax - 1, ay), (ax, ay)),
                    (-1, 0) => ((ax - 1, ay - 1), (ax - 1, ay)),
                    _ => ((ax, ay - 1), (ax - 1, ay - 1)),
                };
                assert!(is_set(&grid, right.0, right.1), "no fill on the right of {a:?} -> {b:?}");
                assert!(!is_set(&grid, left.0, left.1), "fill on the left of {a:?} -> {b:?}");
                assert!(seen.insert((a, b)), "edge {a:?} -> {b:?} used twice");
                edges += 1;
            }
            twice += twice_area(lp);
        }

        let mut boundary = 0usize;
        let mut count = 0i64;
        for y in 0..grid.h as isize {
            for x in 0..grid.w as isize {
                if !is_set(&grid, x, y) {
                    continue;
                }
                count += 1;
                for (nx, ny) in [(x, y - 1), (x + 1, y), (x, y + 1), (x - 1, y)] {
                    if !is_set(&grid, nx, ny) {
                        boundary += 1;
                    }
                }
            }
        }
        assert_eq!(edges, boundary, "a boundary edge was lost: {loops:?}");
        assert_eq!(twice, 2 * count, "area is not the pixel count: {loops:?}");
        loops
    }

    /// Two pixels of one region meeting only at a corner are one piece joined
    /// there, traced as one loop of eight edges — not a loop closed by a chord.
    #[test]
    fn a_diagonal_pair_of_pixels_traces_every_edge() {
        for rows in [["X.", ".X"], [".X", "X."]] {
            let loops = trace_exact(&rows);
            assert_eq!(loops.len(), 1, "{rows:?}: {loops:?}");
            assert_eq!(loops[0].len(), 8, "{rows:?}: {loops:?}");
        }
    }

    #[test]
    fn a_checkerboard_traces_every_edge() {
        trace_exact(&["X.X.", ".X.X", "X.X.", ".X.X"]);
        trace_exact(&[".X.X", "X.X.", ".X.X", "X.X."]);
    }

    /// An L of pixels with another piece touching its outer corner.
    #[test]
    fn an_l_meeting_another_piece_at_a_corner_traces_every_edge() {
        let loops = trace_exact(&["X...", "X...", "XX..", "..XX"]);
        assert_eq!(loops.len(), 1, "{loops:?}");
        // And the other way round, so both diagonals and both turn senses at
        // the pinch are met.
        trace_exact(&["...X", "...X", "..XX", "XX.."]);
        trace_exact(&["XX..", "..XX", "...X", "...X"]);
        trace_exact(&["..XX", "XX..", "X...", "X..."]);
    }

    /// A ring of pixels closed only by corner contacts: the outer boundary and
    /// the hole stay separate loops, the hole winding the other way.
    #[test]
    fn a_ring_touching_itself_at_corners_traces_every_edge() {
        let loops = trace_exact(&[".X.", "X.X", ".X."]);
        let mut areas: Vec<i64> = loops.iter().map(|l| twice_area(l)).collect();
        areas.sort_unstable();
        assert_eq!(areas, vec![-2, 10], "{loops:?}");

        // A thicker ring with one side closed by a corner contact only.
        trace_exact(&["XXXX.", "X..XX", "X..X.", "XXX.."]);
    }

    /// A region with a hole that reaches the outside only through a corner:
    /// the hole is still a hole, and the area is the pixel count.
    #[test]
    fn a_hole_touching_the_outside_at_a_corner_traces_every_edge() {
        let loops = trace_exact(&[".XXX.", ".X.X.", ".XX.."]);
        let mut areas: Vec<i64> = loops.iter().map(|l| twice_area(l)).collect();
        areas.sort_unstable();
        assert_eq!(areas, vec![-2, 16], "{loops:?}");
    }

    /// Without any corner contact the walk is what it always was: loops in
    /// raster order of their first corner, the outer loop clockwise and a hole
    /// the other way.
    #[test]
    fn a_region_without_corner_contacts_traces_as_before() {
        let loops = trace_exact(&["XXX", "X.X", "XXX"]);
        assert_eq!(
            loops,
            vec![
                vec![
                    (0, 0), (1, 0), (2, 0), (3, 0), (3, 1), (3, 2),
                    (3, 3), (2, 3), (1, 3), (0, 3), (0, 2), (0, 1),
                ],
                vec![(1, 1), (1, 2), (2, 2), (2, 1)],
            ]
        );
    }
}
