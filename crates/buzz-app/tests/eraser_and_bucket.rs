//! **The Eraser and the Paint Bucket, as Animate has them** (user 2026-12-24:
//! "make sure the paint bucket works well, cross verify; also make sure the
//! eraser works well, exactly like Animate CC"), driven through the editor with
//! the user's own brush: thin, tapered, the stabiliser all the way up.

use buzz_app::editor::Editor;
use buzz_app::tools::Mods;
use buzz_geom::{Affine, BezPath, Point, Rect, Shape, Size};
use buzz_scene::{LayerId, LayerKind, Object, ObjectId, ObjectKind, Scene, ShapeData, StrokeSpec};
use buzz_ui::{BrushKind, Command, DrawingMode, EraserMode, ToolId};
use peniko::Color;

const M: Mods = Mods { shift: false, alt: false, ctrl: false };
const RED: Color = Color::from_rgb8(220, 30, 30);
const BLUE: Color = Color::from_rgb8(30, 60, 220);

/// An editor with the user's settings, and its one layer.
fn editor() -> (Editor, LayerId) {
    let mut e = Editor::new(buzz_doc::Document::new(Scene::default()));
    e.camera.viewport = Size::new(1600.0, 900.0);
    e.camera.set_zoom_percent(100.0);
    e.camera.center = Point::new(400.0, 300.0);
    e.view.snap = buzz_ui::SnapSettings { to_guides: false, to_grid: false, to_objects: false, to_pixels: false };
    e.style.drawing_mode = DrawingMode::MergeShape;
    e.style.brush.kind = BrushKind::Normal;
    e.style.brush.size = 2.5;
    e.style.brush.smoothing = 0.5;
    e.style.brush.stabiliser = 1.0;
    e.style.brush.taper = 0.12;
    e.style.stroke_width = 1.0;
    e.style.eraser_size = 16.0;
    let layer = e.scene().layers().iter().next().unwrap().id;
    e.selection.set_active_layer(Some(layer));
    (e, layer)
}

/// Draw through `points` in document space, moving a few pixels at a time.
fn draw(e: &mut Editor, tool: ToolId, points: &[Point]) {
    e.set_tool(tool);
    let mut time = 0.0;
    e.pointer_down_at(e.camera.doc_to_screen(points[0]), M, Some(0.0), None);
    for pair in points.windows(2) {
        let steps = ((pair[1] - pair[0]).hypot() / 4.0).ceil().max(1.0) as usize;
        for i in 1..=steps {
            time += 0.008;
            let at = pair[0].lerp(pair[1], i as f64 / steps as f64);
            e.pointer_move_at(e.camera.doc_to_screen(at), M, Some(time), None);
        }
    }
    e.pointer_up_at(e.camera.doc_to_screen(*points.last().unwrap()), Some(time + 0.008), None);
}

fn click(e: &mut Editor, tool: ToolId, at: Point) {
    draw(e, tool, &[at]);
}

fn objects(e: &Editor, layer: LayerId) -> Vec<Object> {
    e.scene().layers().get(layer).unwrap().objects_at(e.current_frame).iter().map(|o| (**o).clone()).collect()
}

/// The colours filled at `p`, bottom first.
fn paints_at(e: &Editor, layer: LayerId, p: Point) -> Vec<Color> {
    paints_in(&objects(e, layer), p)
}

fn paints_in(all: &[Object], p: Point) -> Vec<Color> {
    all.iter()
        .filter_map(|o| match &o.kind {
            ObjectKind::Shape(s) => {
                let fill = s.fill.as_ref()?;
                let path = o.transform * s.path.clone();
                let inside = match fill.rule {
                    buzz_geom::FillMode::EvenOdd => path.winding(p) % 2 != 0,
                    _ => path.winding(p) != 0,
                };
                inside.then(|| fill.color())
            }
            _ => None,
        })
        .collect()
}

fn add(e: &mut Editor, layer: LayerId, shape: ShapeData) -> ObjectId {
    let mut id = None;
    e.doc.edit("Seed", |s| id = s.add_shape_at(layer, 0, shape));
    e.doc.end_gesture();
    id.unwrap()
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> BezPath {
    Rect::new(x0, y0, x1, y1).to_path(1e-9)
}

fn line(path: BezPath, color: Color) -> ShapeData {
    ShapeData { path, fill: None, stroke: Some(StrokeSpec::new(color, 4.0)), blend: Default::default() }
}

// -- the eraser ----------------------------------------------------------------

/// It rubbed with the Brush's stabiliser, so the rub trailed behind the hand
/// and cut the corners.
#[test]
fn the_eraser_rubs_exactly_where_the_pointer_went() {
    let (mut e, layer) = editor();
    add(&mut e, layer, ShapeData::filled(rect(100.0, 100.0, 600.0, 500.0), RED));
    // Out, a sharp corner, back: what a lagging rub gets wrong.
    let route = [Point::new(150.0, 150.0), Point::new(550.0, 150.0), Point::new(550.0, 450.0), Point::new(300.0, 250.0)];
    draw(&mut e, ToolId::Eraser, &route);
    for pair in route.windows(2) {
        let along = (pair[1] - pair[0]) / (pair[1] - pair[0]).hypot();
        let across = buzz_geom::Vec2::new(-along.y, along.x);
        for i in 0..=40 {
            let p = pair[0].lerp(pair[1], f64::from(i) / 40.0);
            for side in [-7.0, 0.0, 7.0] {
                let p = p + across * side;
                assert!(paints_at(&e, layer, p).is_empty(), "left behind at {p:?}");
            }
        }
    }
    // And no wider than it is.
    for p in [Point::new(350.0, 141.0), Point::new(350.0, 159.0), Point::new(559.0, 300.0)] {
        assert_eq!(paints_at(&e, layer, p).len(), 1, "rubbed too far at {p:?}");
    }
}

#[test]
fn a_click_with_the_eraser_rubs_a_dot() {
    let (mut e, layer) = editor();
    add(&mut e, layer, ShapeData::filled(rect(100.0, 100.0, 300.0, 300.0), RED));
    click(&mut e, ToolId::Eraser, Point::new(200.0, 200.0));
    assert!(paints_at(&e, layer, Point::new(200.0, 200.0)).is_empty());
    assert!(paints_at(&e, layer, Point::new(207.0, 200.0)).is_empty());
    assert_eq!(paints_at(&e, layer, Point::new(209.0, 200.0)).len(), 1);
}

/// Erase Inside: the fill the rub starts on and no other; nothing from empty.
#[test]
fn erase_inside_keeps_to_the_fill_it_starts_on() {
    let (mut e, layer) = editor();
    add(&mut e, layer, ShapeData::filled(rect(100.0, 100.0, 200.0, 200.0), RED));
    add(&mut e, layer, ShapeData::filled(rect(200.0, 100.0, 300.0, 200.0), BLUE));
    add(&mut e, layer, line(BezPath::from_vec(vec![buzz_geom::PathEl::MoveTo(Point::new(150.0, 90.0)), buzz_geom::PathEl::LineTo(Point::new(150.0, 210.0))]), Color::BLACK));
    e.style.eraser_mode = EraserMode::Inside;
    draw(&mut e, ToolId::Eraser, &[Point::new(120.0, 150.0), Point::new(290.0, 150.0)]);
    assert!(paints_at(&e, layer, Point::new(180.0, 150.0)).is_empty(), "the fill begun on is rubbed");
    assert_eq!(paints_at(&e, layer, Point::new(250.0, 150.0)), vec![BLUE], "its neighbour is not");
    assert_eq!(objects(&e, layer).iter().filter(|o| matches!(&o.kind, ObjectKind::Shape(s) if s.fill.is_none())).count(), 1, "nor the line");

    let before = e.scene().revision();
    draw(&mut e, ToolId::Eraser, &[Point::new(50.0, 150.0), Point::new(290.0, 150.0)]);
    assert_eq!(e.scene().revision(), before, "begun on nothing, it takes nothing");
    assert!(e.status.as_deref().unwrap_or("").contains("Erase Inside"), "and says why");
}

#[test]
fn the_faucet_takes_one_piece_of_line_or_one_fill() {
    let (mut e, layer) = editor();
    let fill = add(&mut e, layer, ShapeData::filled(rect(100.0, 100.0, 300.0, 300.0), RED));
    let outline = add(&mut e, layer, line(rect(100.0, 100.0, 300.0, 300.0), Color::BLACK));
    e.style.eraser_faucet = true;
    let length = |e: &Editor| -> f64 {
        objects(e, layer)
            .iter()
            .find(|o| o.id == outline)
            .map_or(0.0, |o| match &o.kind {
                ObjectKind::Shape(s) => s.path.perimeter(1e-3),
                _ => 0.0,
            })
    };
    // One side of the outline, and only that side.
    click(&mut e, ToolId::Eraser, Point::new(200.0, 100.0));
    assert!((length(&e) - 600.0).abs() < 0.1, "three sides stay: {}", length(&e));
    assert_eq!(paints_at(&e, layer, Point::new(200.0, 150.0)), vec![RED], "the fill stays");
    // The fill whole, and not the outline.
    click(&mut e, ToolId::Eraser, Point::new(200.0, 200.0));
    assert!(objects(&e, layer).iter().all(|o| o.id != fill));
    assert!((length(&e) - 600.0).abs() < 0.1);
    // The side over the path's own join, and the last pieces.
    for p in [Point::new(100.0, 200.0), Point::new(200.0, 300.0), Point::new(300.0, 200.0)] {
        click(&mut e, ToolId::Eraser, p);
    }
    assert!(objects(&e, layer).is_empty(), "all gone, no empty object left");
    assert!(e.doc.undo(), "each click is a step back");
    assert!((length(&e) - 200.0).abs() < 0.1);
}

/// A line crossed by another goes as far as the crossing, whatever the colour.
#[test]
fn the_faucet_stops_at_a_crossing() {
    let (mut e, layer) = editor();
    let across = |x0: f64, y0: f64, x1: f64, y1: f64| {
        let mut p = BezPath::new();
        p.move_to((x0, y0));
        p.line_to((x1, y1));
        p
    };
    let flat = add(&mut e, layer, line(across(100.0, 200.0, 400.0, 200.0), Color::BLACK));
    add(&mut e, layer, line(across(200.0, 100.0, 200.0, 300.0), RED));
    e.style.eraser_faucet = true;
    click(&mut e, ToolId::Eraser, Point::new(300.0, 200.0));
    let left = objects(&e, layer).into_iter().find(|o| o.id == flat).expect("half of it stays");
    // With the line's own 4 units round it.
    let b = left.local_bounds();
    assert!((b.x0 - 98.0).abs() < 0.1 && (b.x1 - 202.0).abs() < 0.1, "{b:?}");
}

/// Neither the rub nor the Faucet takes a symbol, as in Animate.
#[test]
fn a_symbol_is_not_rubbed_out() {
    let (mut e, layer) = editor();
    e.doc.edit("Symbol", |s| {
        let id = s.add_symbol("Ball", buzz_scene::SymbolKind::Graphic, None);
        s.enter_symbol(id);
        let inside = s.layers().iter().next().unwrap().id;
        s.add_shape(inside, ShapeData::filled(rect(0.0, 0.0, 100.0, 100.0), RED));
        s.exit_symbol();
        s.add_object_at(layer, 0, Object::instance_of(ObjectId(900), id).with_transform(Affine::translate((200.0, 200.0))));
    });
    let before = objects(&e, layer);
    draw(&mut e, ToolId::Eraser, &[Point::new(180.0, 250.0), Point::new(320.0, 250.0)]);
    e.style.eraser_faucet = true;
    click(&mut e, ToolId::Eraser, Point::new(250.0, 250.0));
    assert_eq!(objects(&e, layer), before);
}

/// Double-clicking the Eraser: everything on the frame but what is locked or
/// hidden, and one step back.
#[test]
fn clearing_the_stage_leaves_locked_layers_and_undoes_in_one_step() {
    let (mut e, layer) = editor();
    add(&mut e, layer, ShapeData::filled(rect(0.0, 0.0, 50.0, 50.0), RED));
    add(&mut e, layer, ShapeData::filled(rect(80.0, 0.0, 150.0, 50.0), BLUE));
    let (mut locked, mut hidden) = (LayerId(0), LayerId(0));
    e.doc.edit("Layers", |s| {
        locked = s.add_layer("locked", LayerKind::Normal);
        s.add_shape_at(locked, 0, ShapeData::filled(rect(0.0, 80.0, 50.0, 130.0), RED));
        s.update_layer(locked, |l| l.locked = true);
        hidden = s.add_layer("hidden", LayerKind::Normal);
        s.add_shape_at(hidden, 0, ShapeData::filled(rect(0.0, 80.0, 50.0, 130.0), RED));
        s.update_layer(hidden, |l| l.visible = false);
    });
    e.doc.end_gesture();
    e.run(Command::EraseEverything);
    assert!(objects(&e, layer).is_empty());
    assert_eq!(objects(&e, locked).len(), 1);
    assert_eq!(objects(&e, hidden).len(), 1);
    assert!(e.doc.undo());
    assert_eq!(objects(&e, layer).len(), 2);
}

// -- the bucket ----------------------------------------------------------------

/// A wobbly closed blob, as a hand draws one, round `c`.
fn blob(c: Point, r: f64) -> Vec<Point> {
    (0..=60)
        .map(|i| {
            let a = f64::from(i) / 60.0 * std::f64::consts::TAU;
            let r = r * (1.0 + 0.12 * (3.0 * a).sin() + 0.06 * (5.0 * a).cos());
            c + buzz_geom::Vec2::new(a.cos(), a.sin()) * r
        })
        .collect()
}

/// Out from `c` in every direction: red up to the line with nothing bare beside
/// it, and no red past it. The line is where it was *drawn* — a steadied stroke
/// runs inside the pointer's path — and where its two pointed ends meet it has
/// no width to look for.
fn filled_to_the_line(e: &Editor, layer: LayerId, c: Point, what: &str) {
    let all = objects(e, layer);
    let is_line = |p: Point| {
        all.iter().any(|o| match &o.kind {
            ObjectKind::Shape(s) => match (&s.fill, &s.stroke) {
                (Some(f), _) => f.color() == Color::BLACK && s.path.winding(p) != 0,
                (None, Some(k)) => s
                    .path
                    .segments()
                    .any(|seg| kurbo::ParamCurveNearest::nearest(&seg, p, 1e-6).distance_sq.sqrt() <= k.width / 2.0),
                _ => false,
            },
            _ => false,
        })
    };
    for degrees in (10..350).step_by(10) {
        let a = f64::from(degrees).to_radians();
        let out = buzz_geom::Vec2::new(a.cos(), a.sin());
        let mut met = None;
        for i in 0..560 {
            let r = f64::from(i) * 0.25;
            let p = c + out * r;
            if is_line(p) {
                met = Some(r);
                continue;
            }
            let red = paints_in(&all, p).contains(&RED);
            match met {
                None => assert!(red, "{what}: bare at {p:?}, inside the line; status {:?}", e.status),
                Some(_) => assert!(!red, "{what}: spilled to {p:?}"),
            }
        }
        assert!(met.is_some(), "{what}: no line at {degrees} degrees");
    }
}

/// **A closed shape drawn by hand fills, whole and no further**, with each
/// tool that draws one, whether Colour In is on or off and however far in the
/// view is.
#[test]
fn the_bucket_fills_what_a_hand_drew_closed() {
    for zoom in [60.0, 100.0, 300.0] {
        for (tool, kind) in [
            (ToolId::Brush, BrushKind::Normal),
            (ToolId::Brush, BrushKind::Fluid),
            (ToolId::Pencil, BrushKind::Normal),
        ] {
            for colour_in in [true, false] {
                let what = format!("{tool:?} {kind:?}, colour in {colour_in}, {zoom} %");
                let (mut e, layer) = editor();
                e.camera.set_zoom_percent(zoom);
                e.style.brush.kind = kind;
                e.style.bucket_colour_in = colour_in;
                e.style.fill_color = Color::BLACK;
                e.style.stroke_color = Color::BLACK;
                let c = Point::new(400.0, 300.0);
                draw(&mut e, tool, &blob(c, 90.0));
                e.style.fill_color = RED;
                click(&mut e, ToolId::PaintBucket, c);
                filled_to_the_line(&e, layer, c, &what);
                // Another click with another colour replaces it, not adds to it.
                e.style.fill_color = BLUE;
                click(&mut e, ToolId::PaintBucket, c);
                assert_eq!(paints_at(&e, layer, c), vec![BLUE], "{what}: painted again");
                assert!(e.doc.undo());
                assert_eq!(paints_at(&e, layer, c), vec![RED], "{what}: one step back");
            }
        }
    }
}

/// Two rooms with a wall between: one click, one room. And a line across a
/// filled shape divides it for the bucket.
#[test]
fn the_bucket_keeps_to_the_side_of_the_line_clicked() {
    for colour_in in [true, false] {
        let (mut e, layer) = editor();
        e.style.bucket_colour_in = colour_in;
        e.style.fill_enabled = false;
        draw(&mut e, ToolId::Rectangle, &[Point::new(200.0, 200.0), Point::new(600.0, 400.0)]);
        draw(&mut e, ToolId::Line, &[Point::new(400.0, 200.0), Point::new(400.0, 400.0)]);
        e.style.fill_enabled = true;
        e.style.fill_color = RED;
        click(&mut e, ToolId::PaintBucket, Point::new(300.0, 300.0));
        assert_eq!(paints_at(&e, layer, Point::new(300.0, 300.0)), vec![RED]);
        assert!(paints_at(&e, layer, Point::new(500.0, 300.0)).is_empty(), "colour in {colour_in}: spilled");
        e.style.fill_color = BLUE;
        click(&mut e, ToolId::PaintBucket, Point::new(500.0, 300.0));
        assert_eq!(paints_at(&e, layer, Point::new(300.0, 300.0)), vec![RED]);
        assert_eq!(paints_at(&e, layer, Point::new(500.0, 300.0)), vec![BLUE]);
    }
}

/// An open outline does not fill at Don't Close Gaps, and does once the Gap
/// Size covers the opening.
#[test]
fn the_bucket_closes_a_gap_as_wide_as_its_setting_says() {
    let (mut e, layer) = editor();
    e.style.bucket_colour_in = false;
    let mut open = BezPath::new();
    // A box with five units missing from its top edge.
    open.move_to((400.0, 200.0));
    open.line_to((500.0, 200.0));
    open.line_to((500.0, 300.0));
    open.line_to((300.0, 300.0));
    open.line_to((300.0, 200.0));
    open.line_to((391.0, 200.0));
    add(&mut e, layer, line(open, Color::BLACK));
    e.style.fill_color = RED;
    e.style.gap_size = buzz_scene::GapSize::None;
    click(&mut e, ToolId::PaintBucket, Point::new(400.0, 250.0));
    assert!(paints_at(&e, layer, Point::new(400.0, 250.0)).is_empty(), "leaked");
    e.style.gap_size = buzz_scene::GapSize::Large;
    click(&mut e, ToolId::PaintBucket, Point::new(400.0, 250.0));
    assert_eq!(paints_at(&e, layer, Point::new(400.0, 250.0)), vec![RED]);
    assert!(paints_at(&e, layer, Point::new(400.0, 150.0)).is_empty());
}

/// **A gap that opens into another closed area closes too** (user 2026-12-25:
/// "fill small and large gaps is not working properly"): a car's window drawn
/// by hand with a small opening, inside the car's closed body. The window
/// fills and the body stays empty, with Colour In and without; the body then
/// takes its own colour up to the window.
#[test]
fn a_gap_inside_a_closed_drawing_holds_the_fill() {
    for colour_in in [true, false] {
        for gap_size in [buzz_scene::GapSize::Small, buzz_scene::GapSize::Large] {
            let what = format!("colour in {colour_in}, {gap_size:?}");
            let (mut e, layer) = editor();
            e.style.bucket_colour_in = colour_in;
            e.style.gap_size = gap_size;
            e.style.fill_color = Color::BLACK;
            let at = |x: f64, y: f64| Point::new(x, y);
            draw(&mut e, ToolId::Brush, &[at(200.0, 150.0), at(600.0, 150.0), at(600.0, 450.0), at(200.0, 450.0), at(200.0, 145.0)]);
            draw(&mut e, ToolId::Brush, &[at(480.0, 290.0), at(480.0, 230.0), at(320.0, 230.0), at(320.0, 370.0), at(480.0, 370.0), at(480.0, 296.0)]);
            e.style.fill_color = RED;
            click(&mut e, ToolId::PaintBucket, at(400.0, 300.0));
            for p in [at(400.0, 300.0), at(330.0, 240.0), at(470.0, 360.0)] {
                assert_eq!(paints_at(&e, layer, p), vec![RED], "{what}: the window at {p:?}");
            }
            for p in [at(490.0, 293.0), at(540.0, 300.0), at(260.0, 300.0), at(400.0, 420.0)] {
                assert!(paints_at(&e, layer, p).is_empty(), "{what}: spilled to {p:?}");
            }
            e.style.fill_color = BLUE;
            click(&mut e, ToolId::PaintBucket, at(260.0, 300.0));
            assert_eq!(paints_at(&e, layer, at(540.0, 300.0)), vec![BLUE], "{what}: the body");
            assert_eq!(paints_at(&e, layer, at(400.0, 300.0)), vec![RED], "{what}: the window keeps its colour");
        }
    }
}

// -- no spots left -------------------------------------------------------------

/// The bucket as the user has it: Colour In, Don't Close Gaps.
fn bucket(e: &mut Editor, colour: Color, at: Point) {
    e.style.bucket_colour_in = true;
    e.style.gap_size = buzz_scene::GapSize::None;
    e.style.fill_color = colour;
    click(e, ToolId::PaintBucket, at);
}

/// (user 2026-12-25: "even with don't close gaps on, I still see some spots
/// are left") Cut off where the ink began, a fill showed paper as soon as the
/// line beside it was straightened or nudged. It runs to the line's middle,
/// and two of them meet there without lying over each other.
#[test]
fn a_fill_runs_under_its_lines_to_the_middle() {
    let (mut e, layer) = editor();
    let ink = Color::from_rgb8(0, 0, 0);
    add(&mut e, layer, line(rect(100.0, 100.0, 300.0, 200.0), ink));
    let mut middle = BezPath::new();
    middle.move_to((200.0, 100.0));
    middle.line_to((200.0, 200.0));
    add(&mut e, layer, line(middle, ink));
    bucket(&mut e, RED, Point::new(150.0, 150.0));
    bucket(&mut e, BLUE, Point::new(250.0, 150.0));
    // The lines are 4 wide: 198 to 202, and 98 to 102 at the edge.
    for y in [110.3, 150.3, 190.3] {
        assert_eq!(paints_at(&e, layer, Point::new(199.2, y)), [RED], "under the near half at {y}");
        assert_eq!(paints_at(&e, layer, Point::new(200.8, y)), [BLUE], "under the far half at {y}");
        assert_eq!(paints_at(&e, layer, Point::new(99.8 + 0.6, y)), [RED], "under the outline at {y}");
        assert!(paints_at(&e, layer, Point::new(99.0, y)).is_empty(), "not to its far side at {y}");
        assert!(paints_at(&e, layer, Point::new(97.5, y)).is_empty(), "never past it at {y}");
    }
}

/// A speck of paper where strokes cross is no area anyone would click: the
/// colour beside it takes it.
#[test]
fn a_pinhole_between_crossing_lines_is_filled() {
    let (mut e, layer) = editor();
    let ink = Color::from_rgb8(0, 0, 0);
    add(&mut e, layer, line(rect(100.0, 100.0, 300.0, 200.0), ink));
    // A second line half a unit off the first one's inner edge, for one unit.
    let mut pocket = BezPath::new();
    pocket.move_to((200.0, 100.0));
    pocket.line_to((200.0, 104.5));
    pocket.line_to((204.8, 104.5));
    pocket.line_to((204.8, 100.0));
    add(&mut e, layer, line(pocket, ink));
    bucket(&mut e, RED, Point::new(150.0, 150.0));
    let hole = Point::new(202.4, 102.25);
    assert_eq!(paints_at(&e, layer, hole), [RED], "the pinhole");
}

/// Where a line thins away to a hair the paint stood out on its other side,
/// in bumps along the outline.
#[test]
fn a_fill_never_stands_out_past_a_line_that_thins_away() {
    let (mut e, layer) = editor();
    let ink = Color::from_rgb8(0, 0, 0);
    // A big ink frame, its top line 2 thick at the ends and a hair in the middle.
    let mut frame = BezPath::new();
    frame.move_to((0.0, 0.0));
    frame.line_to((440.0, 0.0));
    frame.line_to((440.0, 300.0));
    frame.line_to((0.0, 300.0));
    frame.close_path();
    frame.move_to((2.0, 2.0));
    frame.line_to((2.0, 298.0));
    frame.line_to((438.0, 298.0));
    frame.line_to((438.0, 2.0));
    frame.line_to((220.0, 0.03));
    frame.close_path();
    add(&mut e, layer, ShapeData::filled(frame, ink));
    bucket(&mut e, RED, Point::new(220.0, 150.0));
    assert_eq!(paints_at(&e, layer, Point::new(220.0, 0.6)), [RED], "up to the line");
    for x in 4..436 {
        let out = Point::new(f64::from(x), -0.25);
        assert!(paints_at(&e, layer, out).is_empty(), "past the line at {x}");
    }
}

/// **The Paint Bucket pours at the press**, not when the button comes up
/// (user 2026-12-26: "the color fill still has some delay"): the colour is
/// there while the button is still held, the release adds nothing, wherever
/// it is, and one Undo takes the fill back.
#[test]
fn the_bucket_pours_at_the_press() {
    let (mut e, layer) = editor();
    draw(&mut e, ToolId::Brush, &[Point::new(300.0, 200.0), Point::new(500.0, 200.0), Point::new(500.0, 400.0), Point::new(300.0, 400.0), Point::new(300.0, 200.0)]);
    let drawn = objects(&e, layer).len();
    e.style.fill_enabled = true;
    e.style.fill_color = RED;
    e.set_tool(ToolId::PaintBucket);
    e.pointer_down_at(e.camera.doc_to_screen(Point::new(400.0, 300.0)), M, Some(1.0), None);
    let poured = objects(&e, layer);
    assert_eq!(poured.len(), drawn + 1, "poured while the button is down");
    let away = e.camera.doc_to_screen(Point::new(700.0, 500.0));
    e.pointer_move_at(away, M, Some(1.1), None);
    e.pointer_up_at(away, Some(1.2), None);
    assert_eq!(objects(&e, layer), poured, "the release adds nothing");
    e.run(Command::Undo);
    assert_eq!(objects(&e, layer).len(), drawn, "one Undo");
}
