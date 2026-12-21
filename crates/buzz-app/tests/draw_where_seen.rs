//! **Ink lands where it is drawn, whatever has moved the layer.**
//!
//! Characters are rigged by parenting layers: the hand's layer follows the
//! arm's. Drawing on a layer its parent had moved, or one set at a depth, put
//! the stroke down where the geometry would be with nothing moved — tens of
//! pixels off — the eraser cut somewhere else, and the Subselection tool showed
//! its points beside the artwork.

use buzz_app::editor::Editor;
use buzz_app::tools::Mods;
use buzz_geom::{Affine, Point, Projection, Rect, Shape};
use buzz_scene::{LayerId, LayerKind, ObjectKind, Scene, ShapeData};
use buzz_ui::{BrushKind, DrawingMode, ToolId};
use peniko::Color;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Moved {
    Nothing,
    ByParent,
    ByDepth,
    ByBoth,
}
const ALL: [Moved; 4] = [Moved::Nothing, Moved::ByParent, Moved::ByDepth, Moved::ByBoth];

fn square(r: Rect, c: Color) -> ShapeData {
    ShapeData::filled(r.to_path(1e-9), c)
}

/// An editor whose active layer is moved as asked, holding `seed` if given.
fn editor(moved: Moved, seed: Option<ShapeData>) -> (Editor, LayerId) {
    let mut e = Editor::new(buzz_doc::Document::new(Scene::default()));
    e.camera.viewport = buzz_geom::Size::new(1600.0, 900.0);
    e.camera.set_zoom_percent(100.0);
    e.camera.center = Point::new(400.0, 300.0);
    e.style.drawing_mode = DrawingMode::ObjectDrawing;
    e.style.brush.kind = BrushKind::Normal;
    e.style.brush.smoothing = 0.0;
    e.style.brush.taper = 0.0;
    e.style.brush.size = 6.0;
    e.style.stroke_width = 4.0;
    let mut child = LayerId(0);
    e.doc.edit("Seed", |s| {
        let parent = s.layers().iter().next().unwrap().id;
        s.add_shape_at(parent, 0, square(Rect::new(0.0, 0.0, 50.0, 50.0), Color::WHITE));
        child = s.add_layer("child", LayerKind::Normal);
        if let Some(seed) = seed {
            s.add_shape_at(child, 0, seed);
        }
        if matches!(moved, Moved::ByParent | Moved::ByBoth) {
            s.set_follows(child, Some(parent), 0);
            let id = s.layers().get(parent).unwrap().objects_at(0)[0].id;
            let turn = Affine::translate((120.0, -60.0)) * Affine::rotate(0.4) * Affine::scale(1.3);
            s.update_object_at(0, id, |o| o.transform = turn * o.transform);
        }
        if matches!(moved, Moved::ByDepth | Moved::ByBoth) {
            s.edit_layers().update(child, |l| l.depth = 600.0);
        }
    });
    e.selection.set_active_layer(Some(child));
    (e, child)
}

/// The boxes of everything on `layer`, **as drawn**, in the pointer's space.
fn drawn(e: &Editor, layer: LayerId) -> Vec<Rect> {
    let (s, f) = (e.scene(), e.current_frame);
    let l = s.layers().get(layer).unwrap();
    let follows = s.layers().inherited_transform(layer, f);
    let shot = s.camera_projection_at_depth(f, l.depth).unwrap();
    let back = Projection::from_affine(s.camera_transform(f)).inverse().unwrap();
    let mut out = Vec::new();
    fn walk(o: &buzz_scene::Object, at: Affine, out: &mut Vec<buzz_geom::BezPath>) {
        match &o.kind {
            ObjectKind::Shape(s) => out.push(at * o.transform * s.path.clone()),
            ObjectKind::Group(children) => children.iter().for_each(|c| walk(c, at * o.transform, out)),
            _ => {}
        }
    }
    for o in l.frames.resolved_at(f).iter() {
        let mut paths = Vec::new();
        walk(o, follows, &mut paths);
        out.extend(paths.iter().map(|p| back.map_path(&shot.map_path(p, 1e-3), 1e-3).bounding_box()));
    }
    out
}

fn drag(e: &mut Editor, from: Point, to: Point) {
    let (a, b) = (e.camera.doc_to_screen(from), e.camera.doc_to_screen(to));
    let m = Mods::default();
    e.pointer_down_at(a, m, Some(0.0), Some(1.0));
    for i in 1..=12 {
        let t = i as f64 / 12.0;
        e.pointer_move_at(a + (b - a) * t, m, Some(t), Some(1.0));
    }
    e.pointer_up_at(b, Some(1.1), Some(1.0));
}

fn near(a: Rect, b: Rect, slack: f64, what: &str) {
    let worst = [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1].into_iter().map(f64::abs).fold(0.0, f64::max);
    assert!(worst <= slack, "{what}: drawn at {a:?}, wanted {b:?}");
}

#[test]
fn every_drawing_tool_lands_under_the_pointer() {
    let (from, to) = (Point::new(320.0, 260.0), Point::new(460.0, 330.0));
    let want = Rect::from_points(from, to);
    for moved in ALL {
        for tool in [ToolId::Pencil, ToolId::Rectangle, ToolId::Oval, ToolId::Line] {
            for mode in [DrawingMode::ObjectDrawing, DrawingMode::MergeShape] {
                let (mut e, layer) = editor(moved, None);
                e.style.drawing_mode = mode;
                e.set_tool(tool);
                drag(&mut e, from, to);
                let all = drawn(&e, layer).into_iter().reduce(|a, b| a.union(b)).expect("something was drawn");
                near(all, want, 0.5, &format!("{tool:?} {mode:?}, layer moved {moved:?}"));
            }
        }
        for kind in BrushKind::ALL {
            let (mut e, layer) = editor(moved, None);
            e.style.brush.kind = kind;
            e.set_tool(ToolId::Brush);
            drag(&mut e, from, to);
            let all = drawn(&e, layer).into_iter().reduce(|a, b| a.union(b)).expect("something was painted");
            let (mut plain, plain_layer) = editor(Moved::Nothing, None);
            plain.style.brush.kind = kind;
            plain.set_tool(ToolId::Brush);
            drag(&mut plain, from, to);
            let same = drawn(&plain, plain_layer).into_iter().reduce(|a, b| a.union(b)).unwrap();
            if moved == Moved::Nothing || moved == Moved::ByDepth {
                near(all, same, 1.0, &format!("{kind:?} brush, layer moved {moved:?}"));
            } else {
                // A bitmap turned with its layer has a larger box; its middle holds.
                let off = (all.center() - same.center()).hypot();
                assert!(off < 2.0, "{kind:?} brush, layer moved {moved:?}: off by {off}");
            }
        }
    }
}

/// A line is as thick on screen as it was drawn, however the layer is scaled.
#[test]
fn a_line_keeps_the_width_it_was_drawn_at() {
    for moved in ALL {
        let (mut e, layer) = editor(moved, None);
        e.set_tool(ToolId::Pencil);
        drag(&mut e, Point::new(320.0, 260.0), Point::new(460.0, 330.0));
        let s = e.scene();
        let l = s.layers().get(layer).unwrap();
        let o = l.objects_at(0).last().unwrap();
        let ObjectKind::Shape(shape) = &o.kind else { panic!("not a line") };
        let shot = s.camera_projection_at_depth(0, l.depth).unwrap().as_affine().unwrap();
        let scale = (shot * s.layers().inherited_transform(layer, 0) * o.transform).determinant().abs().sqrt()
            / s.camera_transform(0).determinant().abs().sqrt();
        let width = shape.stroke.as_ref().unwrap().width * scale;
        assert!((width - 4.0).abs() < 1e-3, "{moved:?}: drawn {width} wide");
    }
}

#[test]
fn the_eraser_cuts_where_it_rubs() {
    for moved in ALL {
        let (mut e, layer) = editor(moved, Some(square(Rect::new(300.0, 200.0, 500.0, 400.0), Color::BLACK)));
        let b = drawn(&e, layer)[0];
        e.set_tool(ToolId::Eraser);
        e.style.eraser_size = 12.0;
        let x = b.center().x;
        drag(&mut e, Point::new(x, b.y0 - 30.0), Point::new(x, b.y1 + 30.0));
        let after = drawn(&e, layer);
        assert_eq!(after.len(), 2, "{moved:?}: the rub did not part the square");
        if matches!(moved, Moved::Nothing | Moved::ByDepth) {
            let gap = after[0].x1.min(after[1].x1)..after[0].x0.max(after[1].x0);
            assert!((gap.start - (x - 6.0)).abs() < 0.5 && (gap.end - (x + 6.0)).abs() < 0.5, "{moved:?}: cut {gap:?}");
        }
    }
}

#[test]
fn the_points_of_a_path_sit_on_the_artwork_and_follow_the_pointer() {
    for moved in ALL {
        let (mut e, layer) = editor(moved, Some(square(Rect::new(300.0, 200.0, 500.0, 400.0), Color::BLACK)));
        let id = e.scene().layers().get(layer).unwrap().objects_at(0)[0].id;
        e.set_tool(ToolId::Subselection);
        e.selection.select_one(id);
        let points = e.selected_anchors();
        let around = points.iter().fold(Rect::from_points(points[0].point, points[0].point), |r, p| r.union_pt(p.point));
        near(around, drawn(&e, layer)[0], 1e-6, &format!("points, layer moved {moved:?}"));
        let (from, to) = (points[0].point, points[0].point + buzz_geom::Vec2::new(-40.0, -25.0));
        drag(&mut e, from, to);
        let moved_to = e.selected_anchors()[0].point;
        assert!((moved_to - to).hypot() < 1e-6, "{moved:?}: the point went to {moved_to:?}, not {to:?}");
    }
}

/// F6 carries a shape on with its id: the points shown are those of the
/// keyframe on screen, not of the first one.
#[test]
fn the_points_are_those_of_the_keyframe_on_screen() {
    let (mut e, layer) = editor(Moved::Nothing, Some(square(Rect::new(300.0, 200.0, 500.0, 400.0), Color::BLACK)));
    let id = e.scene().layers().get(layer).unwrap().objects_at(0)[0].id;
    e.doc.edit("Second drawing", |s| {
        s.edit_layers().update(layer, |l| {
            l.frames.insert_keyframe(10);
        });
        s.update_object_at(10, id, |o| o.transform = Affine::translate((90.0, 0.0)));
    });
    e.set_frame(10);
    e.set_tool(ToolId::Subselection);
    e.selection.select_one(id);
    let points = e.selected_anchors();
    let around = points.iter().fold(Rect::from_points(points[0].point, points[0].point), |r, p| r.union_pt(p.point));
    near(around, Rect::new(390.0, 200.0, 590.0, 400.0), 1e-6, "points on frame 11");
}

/// Dropped from the Library inside a symbol opened on the stage, and on a layer
/// its parent has moved, a symbol lands under the pointer.
#[test]
fn a_symbol_dropped_from_the_library_lands_under_the_pointer() {
    for moved in ALL {
        let (mut e, layer) = editor(moved, None);
        let mut symbol = None;
        e.doc.edit("Symbol", |s| symbol = Some(s.add_symbol("ball", buzz_scene::SymbolKind::Graphic, None)));
        let at = Point::new(350.0, 280.0);
        let screen = e.camera.doc_to_screen(at);
        e.place_symbol_at(symbol.unwrap(), screen);
        let s = e.scene();
        let l = s.layers().get(layer).unwrap();
        let o = l.objects_at(0).last().expect("the symbol was placed");
        let shot = s.camera_projection_at_depth(0, l.depth).unwrap();
        let back = Projection::from_affine(s.camera_transform(0)).inverse().unwrap();
        let p = s.layers().inherited_transform(layer, 0) * o.transform * Point::ORIGIN;
        let seen = back.map_point(shot.map_point(p).unwrap()).unwrap();
        assert!((seen - at).hypot() < 1e-6, "{moved:?}: landed at {seen:?}");
    }
}

fn seeded(moved: Moved) -> (Editor, LayerId, Rect) {
    let (e, layer) = editor(moved, Some(square(Rect::new(300.0, 200.0, 500.0, 400.0), Color::BLACK)));
    let b = drawn(&e, layer)[0];
    (e, layer, b)
}

#[test]
fn a_dragged_object_travels_exactly_with_the_pointer() {
    for moved in ALL {
        for tool in [ToolId::Selection, ToolId::FreeTransform] {
            for alt in [false, true] {
                let (mut e, layer, b) = seeded(moved);
                e.set_tool(tool);
                e.selection.clear();
                // Off the middle, where Free Transform's point is.
                let from = b.center() + buzz_geom::Vec2::new(b.width() * 0.2, 0.0);
                let by = buzz_geom::Vec2::new(70.0, -35.0);
                let m = Mods { alt, ..Mods::default() };
                let (p, q) = (e.camera.doc_to_screen(from), e.camera.doc_to_screen(from + by));
                e.pointer_down(p, m);
                for i in 1..=10 {
                    e.pointer_move(p + (q - p) * (i as f64 / 10.0), m);
                }
                e.pointer_up(q);
                let after = drawn(&e, layer);
                assert_eq!(after.len(), if alt { 2 } else { 1 }, "{tool:?} alt {alt}, {moved:?}");
                let want = b + by;
                assert!(after.iter().any(|r| (r.center() - want.center()).hypot() < 1e-3), "{tool:?} alt {alt}, {moved:?}: {after:?}, wanted {want:?}");
                if alt {
                    assert!(after.iter().any(|r| (r.center() - b.center()).hypot() < 1e-3), "{tool:?}, {moved:?}: the original moved");
                }
                e.run(buzz_ui::Command::Undo);
                let back = drawn(&e, layer);
                assert!(back.len() == 1 && (back[0].center() - b.center()).hypot() < 1e-6, "{tool:?} alt {alt}, {moved:?}: one undo");
            }
        }
    }
}

#[test]
fn a_free_transform_corner_stays_under_the_pointer() {
    for moved in ALL {
        let (mut e, layer, _) = seeded(moved);
        let id = e.scene().layers().get(layer).unwrap().objects_at(0)[0].id;
        e.set_tool(ToolId::FreeTransform);
        e.selection.select_one(id);
        let frame = e.selection_box().expect("a box");
        let c = frame.corners();
        // Out along the box's own diagonal, so any shape of box may answer.
        let (held, grabbed) = (c[0], c[2]);
        let to = grabbed + (grabbed - held) * 0.4;
        drag(&mut e, grabbed, to);
        let c = e.selection_box().expect("a box").corners();
        let nearest = |p: Point| c.iter().map(|q| (*q - p).hypot()).fold(f64::INFINITY, f64::min);
        assert!(nearest(to) < 0.5, "{moved:?}: the corner is {} from the pointer", nearest(to));
        assert!(nearest(held) < 0.5, "{moved:?}: the far corner moved by {}", nearest(held));
    }
}

#[test]
fn the_arrow_bends_an_edge_and_moves_a_corner_under_the_pointer() {
    for moved in ALL {
        let (mut e, layer, _) = seeded(moved);
        let id = e.scene().layers().get(layer).unwrap().objects_at(0)[0].id;
        e.set_tool(ToolId::Subselection);
        e.selection.select_one(id);
        let p: Vec<Point> = e.selected_anchors().iter().map(|a| a.point).collect();
        // Raw shapes only: not a drawing object.
        e.set_tool(ToolId::Selection);
        e.selection.clear();
        let to = p[0] + (p[0] - p[2]) * 0.2;
        drag(&mut e, p[0], to);
        e.set_tool(ToolId::Subselection);
        e.selection.select_one(id);
        let now: Vec<Point> = e.selected_anchors().iter().map(|a| a.point).collect();
        let near = now.iter().map(|q| (*q - to).hypot()).fold(f64::INFINITY, f64::min);
        assert!(near < 0.5, "{moved:?}: the corner is {near} from the pointer ({now:?}, wanted {to:?})");
        let far = now.iter().map(|q| (*q - p[2]).hypot()).fold(f64::INFINITY, f64::min);
        assert!(far < 1e-6, "{moved:?}: the far corner moved");

        // An edge, pulled from its middle.
        e.set_tool(ToolId::Selection);
        e.selection.clear();
        let mid = p[1].midpoint(p[2]);
        let out = mid + (mid - p[0].midpoint(p[3])) * 0.15;
        drag(&mut e, mid, out);
        let edge = drawn_paths(&e, layer)[0].clone();
        use kurbo::ParamCurveNearest as _;
        let miss = edge.segments().map(|s| s.nearest(out, 1e-4).distance_sq).fold(f64::INFINITY, f64::min).sqrt();
        assert!(miss < 1.0, "{moved:?}: the bent edge passes {miss} from the pointer");
    }
}

fn drawn_paths(e: &Editor, layer: LayerId) -> Vec<buzz_geom::BezPath> {
    let s = e.scene();
    let l = s.layers().get(layer).unwrap();
    let to = Projection::from_affine(s.layers().inherited_transform(layer, 0))
        .then(&s.camera_projection_at_depth(0, l.depth).unwrap())
        .then(&Projection::from_affine(s.camera_transform(0)).inverse().unwrap());
    l.objects_at(0)
        .iter()
        .filter_map(|o| match &o.kind {
            ObjectKind::Shape(sh) => Some(to.map_path(&(o.transform * sh.path.clone()), 1e-4)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_bucket_ink_bottle_and_lasso_take_what_is_under_the_pointer() {
    for moved in ALL {
        // Bucket: the fill's colour changes.
        let (mut e, layer, b) = seeded(moved);
        e.set_tool(ToolId::PaintBucket);
        e.style.bucket_colour_in = false;
        e.style.fill_color = Color::from_rgb8(200, 30, 30);
        let at = e.camera.doc_to_screen(b.center());
        e.pointer_down(at, Mods::default());
        e.pointer_up(at);
        let fill = |e: &Editor| match &e.scene().layers().get(layer).unwrap().objects_at(0)[0].kind {
            ObjectKind::Shape(s) => (s.fill.as_ref().map(|f| f.paint.color()), s.stroke.is_some()),
            _ => panic!(),
        };
        assert_eq!(fill(&e).0, Some(Color::from_rgb8(200, 30, 30)), "{moved:?}: bucket");
        e.set_tool(ToolId::InkBottle);
        e.pointer_down(at, Mods::default());
        e.pointer_up(at);
        assert!(fill(&e).1, "{moved:?}: ink bottle");

        // Lasso round the left half: the square is cut there.
        let (mut e, layer, b) = seeded(moved);
        e.set_tool(ToolId::Lasso);
        e.selection.clear();
        let c = b.center();
        let ring = [
            Point::new(b.x0 - 20.0, b.y0 - 20.0),
            Point::new(c.x, b.y0 - 20.0),
            Point::new(c.x, b.y1 + 20.0),
            Point::new(b.x0 - 20.0, b.y1 + 20.0),
            Point::new(b.x0 - 20.0, b.y0 - 20.0),
        ];
        let m = Mods::default();
        e.pointer_down(e.camera.doc_to_screen(ring[0]), m);
        for w in ring.windows(2) {
            for i in 1..=20 {
                let p = w[0] + (w[1] - w[0]) * (i as f64 / 20.0);
                e.pointer_move(e.camera.doc_to_screen(p), m);
            }
        }
        e.pointer_up(e.camera.doc_to_screen(ring[4]));
        let parts = drawn(&e, layer);
        assert_eq!(parts.len(), 2, "{moved:?}: lasso");
        assert_eq!(e.selection.len(), 1, "{moved:?}: lasso selects the part inside");
        if matches!(moved, Moved::Nothing | Moved::ByDepth) {
            let left = parts.iter().map(|r| r.x1).fold(f64::INFINITY, f64::min);
            assert!((left - c.x).abs() < 2.0, "{moved:?}: cut at {left}, not {}", c.x);
        }
    }
}

/// The Pen's path, and the anchors it adds to and takes from a selected shape,
/// are where the pointer is.
#[test]
fn the_pen_draws_and_edits_where_it_points() {
    let click = |e: &mut Editor, at: Point| {
        let s = e.camera.doc_to_screen(at);
        e.pointer_down(s, Mods::default());
        e.pointer_up(s);
    };
    for moved in ALL {
        let (mut e, layer) = editor(moved, None);
        e.set_tool(ToolId::Pen);
        for at in [Point::new(300.0, 200.0), Point::new(500.0, 200.0), Point::new(500.0, 360.0)] {
            click(&mut e, at);
        }
        e.finish_pen();
        near(drawn(&e, layer)[0], Rect::new(300.0, 200.0, 500.0, 360.0), 0.5, &format!("{moved:?} Pen"));

        // Selected, a click on its first segment adds an anchor there, and a
        // click on that anchor takes it out again.
        let id = e.scene().layers().get(layer).unwrap().objects_at(0)[0].id;
        e.selection.set([id]);
        let count = |e: &Editor| drawn_paths(e, layer)[0].elements().len();
        assert_eq!(count(&e), 3, "{moved:?}");
        let on = Point::new(400.0, 200.0);
        click(&mut e, on);
        assert_eq!(count(&e), 4, "{moved:?}: an anchor added");
        assert!(!e.pen_open(), "{moved:?}");
        click(&mut e, on);
        assert_eq!(count(&e), 3, "{moved:?}: and taken out");
    }
}
