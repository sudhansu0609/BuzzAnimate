//! **Every tool works where the pointer is, inside an opened character too.**
//!
//! A character is drawn at a third of its size, turned, and opened on the
//! stage by a double-click. Its parts are drawn and posed there, on layers that
//! may follow other layers.

use buzz_app::editor::Editor;
use buzz_app::tools::Mods;
use buzz_geom::{Affine, Point, Rect, Shape, Size};
use buzz_scene::{LayerId, LayerKind, ObjectKind, Scene, ShapeData};
use buzz_ui::{BrushKind, DrawingMode, ToolId};
use peniko::Color;

const M: Mods = Mods { shift: false, alt: false, ctrl: false };

/// An editor inside a symbol drawn at 0.3 and turned, on a layer carried by
/// another, holding a 300-unit square whose corner is the part's own origin.
fn inside(follow: bool) -> (Editor, LayerId) {
    let mut e = Editor::new(buzz_doc::Document::new(Scene::default()));
    e.camera.viewport = Size::new(1600.0, 900.0);
    e.camera.set_zoom_percent(150.0);
    e.camera.center = Point::new(400.0, 300.0);
    e.style.drawing_mode = DrawingMode::ObjectDrawing;
    e.style.brush.kind = BrushKind::Normal;
    e.style.brush.smoothing = 0.0;
    e.style.brush.taper = 0.0;
    e.style.brush.size = 12.0;
    e.style.stroke_width = 4.0;
    let mut child = LayerId(0);
    e.doc.edit("Fixture", |s| {
        let id = s.add_symbol("Character", buzz_scene::SymbolKind::Graphic, None);
        let place = Affine::translate((330.0, 220.0)) * Affine::rotate(0.35) * Affine::scale(0.3);
        assert!(s.enter_symbol_in_place(id, place));
        let parent = s.layers().iter().next().expect("a layer").id;
        child = s.add_layer("part", LayerKind::Normal);
        s.add_shape_at(parent, 0, ShapeData::filled(Rect::new(0.0, 0.0, 40.0, 40.0).to_path(1e-9), Color::WHITE));
        s.add_shape_at(child, 0, ShapeData::filled(Rect::new(0.0, 0.0, 300.0, 300.0).to_path(1e-9), Color::from_rgb8(40, 90, 200)));
        if follow {
            s.set_follows(child, Some(parent), 0);
            let id = s.layers().get(parent).expect("it").objects_at(0)[0].id;
            s.update_object_at(0, id, |o| o.transform = Affine::translate((90.0, 40.0)) * Affine::rotate(0.5) * Affine::scale(1.2));
        }
    });
    e.selection.set_active_layer(Some(child));
    (e, child)
}

/// The part's own space to the screen.
fn to_screen(e: &Editor, layer: LayerId, p: Point) -> Point {
    let follows = e.scene().layers().inherited_transform(layer, e.current_frame);
    e.camera.doc_to_screen(e.edit_to_stage().map_point(follows * p).expect("seen"))
}

/// Everything on the layer, as boxes on the screen.
fn on_screen(e: &Editor, layer: LayerId) -> Vec<Rect> {
    let l = e.scene().layers().get(layer).expect("layer");
    l.objects_at(e.current_frame)
        .iter()
        .filter_map(|o| match &o.kind {
            ObjectKind::Shape(s) => {
                let mut b: Option<Rect> = None;
                kurbo::flatten(&(o.transform * s.path.clone()), 0.01, |el| {
                    if let buzz_geom::PathEl::MoveTo(p) | buzz_geom::PathEl::LineTo(p) = el {
                        let p = to_screen(e, layer, p);
                        b = Some(b.map_or(Rect::from_points(p, p), |b| b.union_pt(p)));
                    }
                });
                b
            }
            _ => None,
        })
        .collect()
}

fn drag(e: &mut Editor, a: Point, b: Point) {
    e.pointer_down(a, M);
    for i in 1..=12 {
        e.pointer_move(a + (b - a) * (i as f64 / 12.0), M);
    }
    e.pointer_up(b);
}

fn click(e: &mut Editor, at: Point) {
    e.pointer_down(at, M);
    e.pointer_up(at);
}

#[test]
fn drawing_tools_land_under_the_pointer() {
    let (a, b) = (Point::new(1000.0, 500.0), Point::new(1240.0, 620.0));
    for follow in [false, true] {
        for tool in [ToolId::Pencil, ToolId::Line, ToolId::Brush] {
            let (mut e, layer) = inside(follow);
            e.set_tool(tool);
            drag(&mut e, a, b);
            let got = *on_screen(&e, layer).last().expect("drawn");
            let off = (got.center() - a.midpoint(b)).hypot();
            assert!(off < 2.0, "{tool:?} follow {follow}: {off} px off, {got:?}");
        }
        // Boxes are square to the symbol, so it is their corners that hold.
        for tool in [ToolId::Rectangle, ToolId::Oval] {
            let (mut e, layer) = inside(follow);
            e.set_tool(tool);
            drag(&mut e, a, b);
            let got = *on_screen(&e, layer).last().expect("drawn");
            assert!((got.center() - a.midpoint(b)).hypot() < 1.0, "{tool:?} follow {follow}: {got:?}");
        }
    }
}

#[test]
fn text_is_put_where_it_is_clicked() {
    for follow in [false, true] {
        let (mut e, layer) = inside(follow);
        e.set_tool(ToolId::Text);
        let at = Point::new(1100.0, 600.0);
        click(&mut e, at);
        let l = e.scene().layers().get(layer).expect("it");
        let text = l.objects_at(0).iter().find(|o| o.text.is_some()).expect("a text");
        let origin = to_screen(&e, layer, text.transform * Point::ORIGIN);
        assert!((origin - at).hypot() < 1.0, "follow {follow}: {origin:?}");
    }
}

#[test]
fn the_eraser_the_bucket_and_the_wand_take_what_is_under_the_pointer() {
    for follow in [false, true] {
        let (mut e, layer) = inside(follow);
        let (left, right) = (to_screen(&e, layer, Point::new(-60.0, 150.0)), to_screen(&e, layer, Point::new(360.0, 150.0)));
        let middle = to_screen(&e, layer, Point::new(150.0, 60.0));
        e.set_tool(ToolId::MagicWand);
        click(&mut e, middle);
        assert_eq!(e.selection.len(), 1, "follow {follow}: the wand");
        e.selection.clear();
        e.set_tool(ToolId::PaintBucket);
        e.style.bucket_colour_in = false;
        e.style.fill_color = Color::from_rgb8(200, 30, 30);
        click(&mut e, middle);
        match &e.scene().layers().get(layer).expect("it").objects_at(0)[0].kind {
            ObjectKind::Shape(s) => assert_eq!(s.fill.as_ref().expect("a fill").paint.color(), Color::from_rgb8(200, 30, 30)),
            _ => panic!(),
        }
        e.set_tool(ToolId::Eraser);
        drag(&mut e, left, right);
        let pieces: usize = e.scene().layers().get(layer).expect("it").objects_at(0).iter().map(|o| match &o.kind {
            ObjectKind::Shape(s) => s.path.elements().iter().filter(|el| matches!(el, buzz_geom::PathEl::MoveTo(_))).count(),
            _ => 0,
        }).sum();
        assert_eq!(pieces, 2, "follow {follow}: cut in two");
    }
}

#[test]
fn the_zoom_box_fills_the_window() {
    let (mut e, layer) = inside(true);
    let (a, b) = (Point::new(700.0, 300.0), Point::new(900.0, 400.0));
    // What was in the middle of the box is in the middle of the window.
    let follows = e.scene().layers().inherited_transform(layer, 0);
    let held = follows.inverse() * e.screen_to_edit(a.midpoint(b));
    let before = e.camera.zoom;
    e.set_tool(ToolId::Zoom);
    drag(&mut e, a, b);
    assert!((to_screen(&e, layer, held) - Point::new(800.0, 450.0)).hypot() < 1.0);
    assert!(e.camera.zoom > before * 3.0, "{} from {before}", e.camera.zoom);
}

/// The gradient's grips sit on the artwork and follow the pointer.
#[test]
fn gradient_transform_follows_the_pointer() {
    for follow in [false, true] {
        let (mut e, layer) = inside(follow);
        let id = e.scene().layers().get(layer).expect("it").objects_at(0)[0].id;
        e.selection.set([id]);
        e.style.fill_kind = buzz_ui::FillKind::Linear;
        e.set_tool(ToolId::PaintBucket);
        e.style.bucket_colour_in = false;
        let middle = to_screen(&e, layer, Point::new(150.0, 150.0));
        click(&mut e, middle);
        e.set_tool(ToolId::GradientTransform);
        let grip = |e: &Editor| {
            let (h, _) = e.selected_gradient_handles().expect("a gradient");
            e.camera.doc_to_screen(e.edit_to_stage().map_point(h.center).expect("seen"))
        };
        let at = grip(&e);
        assert!((at - middle).hypot() < 1.0, "follow {follow}: the centre grip at {at:?}, not {middle:?}");
        let to = at + buzz_geom::Vec2::new(40.0, -25.0);
        drag(&mut e, at, to);
        assert!((grip(&e) - to).hypot() < 1.5, "follow {follow}");
    }
}

/// Bones and warp handles are drawn on the artwork, found there, and follow
/// the pointer.
#[test]
fn bones_and_warp_handles_follow_the_pointer() {
    for follow in [false, true] {
        let screen = |e: &Editor, p: Point| e.camera.doc_to_screen(e.edit_to_stage().map_point(p).expect("seen"));
        let (mut e, layer) = inside(follow);
        let (a, b) = (to_screen(&e, layer, Point::new(20.0, 150.0)), to_screen(&e, layer, Point::new(280.0, 150.0)));
        e.workspace.rig.show_bones = true;
        e.workspace.rig.mode = buzz_ui::BoneMode::Create;
        e.set_tool(ToolId::Bone);
        drag(&mut e, a, b);
        let bones = buzz_app::rigging::stage_segments(e.scene(), 0);
        assert_eq!(bones.len(), 1, "follow {follow}: rigged ({:?})", e.status);
        let (head, tip) = bones[0].1[0];
        assert!((screen(&e, head) - a).hypot() < 1.0 && (screen(&e, tip) - b).hypot() < 1.0, "follow {follow}: the bone is where it was dragged");

        // Posed: the tip goes after the pointer, round the head.
        e.workspace.rig.mode = buzz_ui::BoneMode::Move;
        let quarter = a + buzz_geom::Vec2::new(-(b - a).y, (b - a).x);
        drag(&mut e, b, quarter);
        let (_, tip) = buzz_app::rigging::stage_segments(e.scene(), 0)[0].1[0];
        let off = (screen(&e, tip) - quarter).hypot();
        assert!(off < 2.0, "follow {follow}: the tip is {off} px from the pointer");

        let (mut e, layer) = inside(follow);
        e.set_tool(ToolId::AssetWarp);
        let inside_it = to_screen(&e, layer, Point::new(70.0, 70.0));
        click(&mut e, inside_it);
        let handles = |e: &Editor| buzz_app::rigging::stage_handles(e.scene(), 0)[0].1.iter().map(|(p, _)| screen(e, *p)).collect::<Vec<_>>();
        let corner = to_screen(&e, layer, Point::new(0.0, 0.0));
        let (i, at) = handles(&e).into_iter().enumerate().min_by(|x, y| (x.1 - corner).hypot().total_cmp(&(y.1 - corner).hypot())).expect("handles");
        assert!((at - corner).hypot() < 1.0, "follow {follow}: a handle on the corner");
        let to = at + buzz_geom::Vec2::new(-30.0, -20.0);
        drag(&mut e, at, to);
        assert!((handles(&e)[i] - to).hypot() < 1.0, "follow {follow}: the handle follows");
    }
}

/// A click takes what is under it, not the neighbour whose edge is near; a
/// Rectangle still snaps to artwork, **where that artwork is seen**.
#[test]
fn a_click_is_never_pulled_to_an_edge_and_a_drawn_box_still_is() {
    let (mut e, layer) = inside(true);
    e.view.snap.to_objects = true;
    e.set_tool(ToolId::PaintBucket);
    e.style.bucket_colour_in = false;
    e.style.fill_color = Color::from_rgb8(200, 30, 30);
    // Two units inside the edge.
    let at = to_screen(&e, layer, Point::new(297.0, 150.0));
    click(&mut e, at);
    match &e.scene().layers().get(layer).expect("it").objects_at(0)[0].kind {
        ObjectKind::Shape(s) => assert_eq!(s.fill.as_ref().expect("a fill").paint.color(), Color::from_rgb8(200, 30, 30)),
        _ => panic!(),
    }

    // The part is drawn well away from where its layer's parent found it.
    let follows = e.scene().layers().inherited_transform(layer, 0);
    let seen = follows.transform_rect_bbox(Rect::new(0.0, 0.0, 300.0, 300.0));
    let on = |e: &Editor, p: Point| e.camera.doc_to_screen(e.edit_to_stage().map_point(p).expect("seen"));
    e.set_tool(ToolId::Rectangle);
    let near = on(&e, Point::new(seen.x1 + 3.0, seen.y0 + 40.0));
    let far = on(&e, Point::new(seen.x1 + 400.0, seen.y0 + 400.0));
    drag(&mut e, near, far);
    let l = e.scene().layers().get(layer).expect("it");
    let drawn = l.objects_at(0).last().expect("the box");
    let corner = follows * drawn.transform * match &drawn.kind {
        ObjectKind::Shape(s) => match s.path.elements()[0] {
            buzz_geom::PathEl::MoveTo(p) => p,
            _ => panic!(),
        },
        _ => panic!(),
    };
    assert!((corner.x - seen.x1).abs() < 0.01, "snapped to the edge as seen: {} for {}", corner.x, seen.x1);
}

/// What the box on screen goes round is what it takes, in a character drawn at
/// a tilt and with the canvas turned: objects with the arrow, anchors with the
/// Subselection tool.
#[test]
fn a_selection_box_takes_what_is_inside_it_on_screen() {
    for (follow, canvas) in [(false, 0.0), (true, 0.0), (true, 0.6)] {
        let (mut e, layer) = inside(follow);
        e.camera.rotation = canvas;
        // Nothing else to press on: the carrying layer's own square is locked.
        e.doc.edit("Lock", |s| {
            let other = s.layers().iter().map(|l| l.id).find(|l| *l != layer).expect("the parent");
            s.update_layer(other, |l| l.locked = true);
        });
        let part = on_screen(&e, layer)[0];
        let id = e.scene().layers().get(layer).expect("it").objects_at(0)[0].id;
        e.set_tool(ToolId::Selection);
        // Both diagonals, just round it on screen.
        // (Clear of its corners, which a press near them takes hold of.)
        let round = part.inflate(14.0, 14.0);
        let diagonals = [
            (Point::new(round.x0, round.y0), Point::new(round.x1, round.y1)),
            (Point::new(round.x1, round.y0), Point::new(round.x0, round.y1)),
        ];
        for (a, b) in diagonals {
            e.selection.clear();
            drag(&mut e, a, b);
            assert!(e.selection.contains(id), "follow {follow}, canvas {canvas}: round it");
            // One corner of it outside.
            e.selection.clear();
            drag(&mut e, a, b - (b - a) * 0.25);
            assert!(!e.selection.contains(id), "follow {follow}, canvas {canvas}: not all of it");
        }
        e.selection.set([id]);
        e.set_tool(ToolId::Subselection);
        // Round the one corner that is furthest left on screen.
        let corner = [(0.0, 0.0), (300.0, 0.0), (300.0, 300.0), (0.0, 300.0)]
            .map(|(x, y)| to_screen(&e, layer, Point::new(x, y)))
            .into_iter()
            .min_by(|a, b| a.x.total_cmp(&b.x))
            .expect("four");
        let d = buzz_geom::Vec2::new(-20.0, 18.0);
        drag(&mut e, corner + d, corner - d);
        assert_eq!(e.selected_anchor_elements().len(), 1, "follow {follow}, canvas {canvas}: one corner");
    }
}
