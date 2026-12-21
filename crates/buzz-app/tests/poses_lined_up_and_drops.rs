//! **Every pose lined up; drops land where they are let go**
//! (`docs/POSES_LINED_UP_AND_DROPS_PLAN.md` P1 and P2, user 2026-12-21).
//!
//! P1: a symbol dragged from the Library, or an asset from Assets, lands with
//! the middle of its artwork under the pointer as the stage shows it.
//! P2: the poses of a set stand at the owner's height on the owner's feet, and
//! no frame already animated changes (compared by PSNR: renders are not
//! bit-stable).

use std::sync::Arc;

use buzz_app::editor::Editor;
use buzz_export::{ExportSettings, Exporter, Frame};
use buzz_geom::{Affine, Point, Projection, Rect, Shape as _, Size};
use buzz_render::GpuPreference;
use buzz_scene::{LayerId, LayerKind, Object, ObjectId, Scene, ShapeData, SymbolId, SymbolKind};
use buzz_ui::Command;
use peniko::Color;

fn block(scene: &mut Scene, name: &str, rect: Rect, rgb: (u8, u8, u8)) -> SymbolId {
    let id = scene.add_symbol(name, SymbolKind::Graphic, None);
    let layers = scene.library_mut().layers_mut(id).unwrap();
    let first = layers.iter().next().map(|l| l.id).unwrap();
    let shape = ShapeData::filled(rect.to_path(1e-9), Color::from_rgb8(rgb.0, rgb.1, rgb.2));
    let object = Object::shape(ObjectId(70_000 + id.0 as u64), shape);
    layers.update(first, |l| {
        l.push_object_at(0, Arc::new(object));
    });
    id
}

fn editor_on(scene: Scene) -> Editor {
    let mut e = Editor::new(buzz_doc::Document::new(scene));
    e.camera.viewport = Size::new(1600.0, 900.0);
    e.camera.set_zoom_percent(100.0);
    e.camera.center = Point::new(400.0, 300.0);
    e
}

/// Where `id` is seen on the stage (the middle of its box), by the projection
/// the renderer uses, not by the editor's own helpers.
fn seen_box(s: &Scene, layer: LayerId, id: ObjectId, frame: u32) -> Rect {
    let l = s.layers().get(layer).unwrap();
    let o = l.objects_at(frame).iter().find(|o| o.id == id).expect("object");
    let b = s.resolved_bounds(o);
    let inherited = s.layers().inherited_transform(layer, frame);
    let shot = s.camera_projection_at_depth(frame, l.depth).unwrap();
    let back = Projection::from_affine(s.camera_transform(frame)).inverse().unwrap();
    let corners = [(b.x0, b.y0), (b.x1, b.y0), (b.x1, b.y1), (b.x0, b.y1)].map(|(x, y)| {
        let p = shot.map_point(inherited * Point::new(x, y)).unwrap();
        back.map_point(p).unwrap()
    });
    corners[1..].iter().fold(Rect::from_points(corners[0], corners[0]), |r, p| r.union_pt(*p))
}

// -- P1 -----------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
enum Moved {
    Nothing,
    ByParent,
    ByDepth,
    ByBoth,
}

/// An editor whose active layer is moved as asked (the way `draw_where_seen`
/// does it), with a symbol whose artwork sits at (+500,+300) from its origin.
fn drop_editor(moved: Moved) -> (Editor, LayerId, SymbolId) {
    let mut scene = Scene::default();
    let ball = block(&mut scene, "ball", Rect::new(500.0, 300.0, 560.0, 340.0), (200, 30, 30));
    let mut e = editor_on(scene);
    let mut child = LayerId(0);
    e.doc.edit("Seed", |s| {
        let parent = s.layers().iter().next().unwrap().id;
        s.add_shape_at(parent, 0, ShapeData::filled(Rect::new(0.0, 0.0, 50.0, 50.0).to_path(1e-9), Color::WHITE));
        child = s.add_layer("child", LayerKind::Normal);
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
    (e, child, ball)
}

/// The artwork's middle, not the registration point, is under the pointer.
#[test]
fn a_dropped_symbol_lands_with_its_artwork_under_the_pointer() {
    for moved in [Moved::Nothing, Moved::ByParent, Moved::ByDepth, Moved::ByBoth] {
        let (mut e, layer, ball) = drop_editor(moved);
        // Zoomed and panned, so the screen is not the document.
        e.camera.set_zoom_percent(60.0);
        e.camera.center = Point::new(250.0, 180.0);
        let at = Point::new(350.0, 280.0);
        e.place_symbol_at(ball, e.camera.doc_to_screen(at));
        let id = e.selection.ids()[0];
        let seen = seen_box(e.scene(), layer, id, 0).center();
        assert!((seen - at).hypot() < 1.0, "{moved:?}: the artwork's middle is at {seen:?}, wanted {at:?}");
    }
}

/// Inside a symbol opened in place and turned, the same.
#[test]
fn a_dropped_symbol_lands_under_the_pointer_inside_an_open_turned_symbol() {
    let mut scene = Scene::default();
    let ball = block(&mut scene, "ball", Rect::new(500.0, 300.0, 560.0, 340.0), (200, 30, 30));
    let room = scene.add_symbol("room", SymbolKind::Graphic, None);
    let mut e = editor_on(scene);
    let place = Affine::translate((200.0, 100.0)) * Affine::rotate(0.5) * Affine::scale(1.2);
    e.doc.edit_view(|s| {
        s.enter_symbol_in_place(room, place);
    });
    let at_doc = Point::new(300.0, 240.0);
    e.place_symbol_at(ball, e.camera.doc_to_screen(at_doc));
    let id = e.selection.ids()[0];
    let (_, o) = e.scene().find_object_at(0, id).expect("placed in the open symbol");
    let on_stage = place * e.scene().resolved_bounds(o).center();
    assert!((on_stage - at_doc).hypot() < 1.0, "the artwork's middle is at {on_stage:?}, wanted {at_doc:?}");
}

/// An asset made of two layers, the second following the first (a layer rig),
/// the first moved, dropped on a zoomed view: the box around it is centred on
/// the pointer within a pixel.
#[test]
fn a_dropped_asset_with_layer_parenting_lands_under_the_pointer() {
    let dir = tempfile::tempdir().unwrap();
    let mut assets = buzz_doc::AssetLibrary::at(dir.path());
    let mut rig = Scene::default();
    let parent = rig.layers().iter().next().unwrap().id;
    rig.add_shape_at(parent, 0, ShapeData::filled(Rect::new(500.0, 300.0, 560.0, 360.0).to_path(1e-9), Color::BLACK));
    let child = rig.add_layer("arm", LayerKind::Normal);
    rig.add_shape_at(child, 0, ShapeData::filled(Rect::new(600.0, 300.0, 680.0, 330.0).to_path(1e-9), Color::BLACK));
    rig.set_follows(child, Some(parent), 0);
    let asset = assets.save("Rig", "", &rig).expect("saved");

    let mut e = editor_on(Scene::default());
    e.assets = assets;
    e.camera.set_zoom_percent(70.0);
    e.camera.center = Point::new(300.0, 200.0);
    let at = Point::new(260.0, 190.0);
    let before: Vec<LayerId> = e.scene().layers().iter().map(|l| l.id).collect();
    e.place_asset_at(&asset, e.camera.doc_to_screen(at));

    let s = e.scene();
    let mut union: Option<Rect> = None;
    for l in s.layers().iter().filter(|l| !before.contains(&l.id)) {
        for o in l.objects_at(0) {
            let b = seen_box(s, l.id, o.id, 0);
            union = Some(union.map_or(b, |u| u.union(b)));
        }
    }
    let c = union.expect("the rig arrived").center();
    assert!((c - at).hypot() < 1.0, "the rig is centred at {c:?}, wanted {at:?}");
    // And it arrives in one piece (Opus review): the arm that follows the
    // body keeps its place beside it, as saved (100 across, level).
    let boxes: Vec<Rect> = s
        .layers()
        .iter()
        .filter(|l| !before.contains(&l.id))
        .flat_map(|l| l.objects_at(0).iter().map(move |o| (l.id, o.id)))
        .map(|(l, o)| seen_box(s, l, o, 0))
        .collect();
    assert_eq!(boxes.len(), 2, "{boxes:?}");
    let (body, arm) = if boxes[0].width() < 70.0 { (boxes[0], boxes[1]) } else { (boxes[1], boxes[0]) };
    assert!((arm.x0 - body.x0 - 100.0).abs() < 0.5 && (arm.y0 - body.y0).abs() < 0.5, "pulled apart: body {body:?}, arm {arm:?}");
}

// -- P2 -----------------------------------------------------------------------

/// A hero (50 x 100) with a Side pose six times as tall and 3000 units away,
/// instanced on the stage (keyed again at 10, with a stored pivot) and inside
/// another symbol.
fn hand_made_set() -> (Scene, SymbolId, SymbolId) {
    let mut scene = Scene::default();
    scene.stage_mut().size = Size::new(400.0, 300.0);
    scene.stage_mut().background = Color::WHITE;
    scene.set_frame_count(20);
    let hero = block(&mut scene, "Hero", Rect::new(0.0, 0.0, 50.0, 100.0), (0, 0, 0));
    let side = block(&mut scene, "Hero Side", Rect::new(-3000.0, 2000.0, -2700.0, 2600.0), (200, 30, 30));
    assert!(scene.library_mut().include_in_set(hero, side));

    let wrap = scene.add_symbol("Wrap", SymbolKind::Graphic, None);
    let inner = Object::instance_of(ObjectId(5000), side).with_transform(Affine::translate((570.0, -320.0)) * Affine::scale(0.17));
    let layers = scene.library_mut().layers_mut(wrap).unwrap();
    let first = layers.iter().next().map(|l| l.id).unwrap();
    layers.update(first, |l| {
        l.push_object_at(0, Arc::new(inner));
    });

    let a = scene.add_stage_layer("A", LayerKind::Normal);
    let id = scene
        .add_instance_at(a, 0, side, Affine::translate((760.0, -320.0)) * Affine::scale(0.17))
        .expect("placed");
    scene.ensure_keyframe(a, 10);
    scene.update_object_at(10, id, |o| {
        o.transform = Affine::translate((700.0, -300.0)) * Affine::rotate(0.2) * Affine::scale(0.15);
        o.pivot = Some(Point::new(-2850.0, 2300.0));
    });
    // A classic tween from 0 to the turned key at 10 (Opus review): frame 5
    // is half way, so the line-up must keep a tween's in-betweens too.
    scene.update_layer(a, |l| {
        assert!(l.frames.set_tween(0, buzz_scene::Tween::classic()));
    });
    let b = scene.add_stage_layer("B", LayerKind::Normal);
    scene.add_instance_at(b, 0, wrap, Affine::IDENTITY).expect("placed");
    (scene, hero, side)
}

fn psnr(a: &Frame, b: &Frame) -> f64 {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let sum: f64 = a.pixels.iter().zip(&b.pixels).map(|(x, y)| (*x as f64 - *y as f64).powi(2)).sum();
    let mse = sum / a.pixels.len() as f64;
    if mse == 0.0 { 99.0 } else { 10.0 * (255.0f64 * 255.0 / mse).log10() }
}

fn frames(exporter: &mut Exporter, scene: &Scene) -> Vec<Frame> {
    let settings = ExportSettings::for_stage(scene);
    [0, 3, 5, 7, 10, 15].iter().map(|f| exporter.render(scene, *f, &settings).expect("a frame")).collect()
}

/// The set is lined up (the owner's height, feet on the owner's feet), the
/// stage looks the same on every frame, a pose inside another symbol is
/// carried too, and a second run changes nothing.
#[test]
fn line_up_set_lines_up_and_keeps_every_frame_looking_the_same() {
    let (mut scene, hero, side) = hand_made_set();
    let before = match Exporter::new(&GpuPreference::Automatic) {
        Ok(mut ex) => Some((frames(&mut ex, &scene), ex)),
        Err(e) => {
            eprintln!("skipping the pixel half: no usable GPU ({e})");
            None
        }
    };

    let moved = buzz_app::cast_combine::line_up_set(&mut scene, hero);
    assert_eq!(moved.len(), 1, "{moved:?}");
    let (h, s) = (buzz_app::cast_combine::pose_box(&scene, hero, 0).unwrap(), buzz_app::cast_combine::pose_box(&scene, side, 0).unwrap());
    assert!((s.height() - h.height()).abs() <= h.height() * 0.005, "height {s:?} vs {h:?}");
    assert!((s.y1 - h.y1).abs() < 0.5 && (s.center().x - h.center().x).abs() < 0.5, "feet {s:?} vs {h:?}");

    if let Some((before, mut ex)) = before {
        let after = frames(&mut ex, &scene);
        for (i, (a, b)) in before.iter().zip(&after).enumerate() {
            let p = psnr(a, b);
            assert!(p > 40.0, "frame #{i} changed: PSNR {p:.1} dB");
        }
    }

    let again = buzz_app::cast_combine::line_up_set(&mut scene, hero);
    assert!(again.is_empty(), "already lined up, nothing to do: {again:?}");
}

/// The Line Up Poses command: one undo step brings the old state back, and a
/// second run leaves nothing to undo.
#[test]
fn the_line_up_poses_command_is_one_undo_step_and_runs_once() {
    let (scene, hero, side) = hand_made_set();
    let mut e = editor_on(scene);
    let tall = buzz_app::cast_combine::pose_box(e.scene(), side, 0).unwrap().height();
    e.run(Command::LineUpPoses);
    let h = buzz_app::cast_combine::pose_box(e.scene(), hero, 0).unwrap();
    let s = buzz_app::cast_combine::pose_box(e.scene(), side, 0).unwrap();
    assert!((s.height() - h.height()).abs() <= h.height() * 0.005, "{s:?} vs {h:?}");
    assert!(e.status.as_deref().is_some_and(|t| t.contains("Lined up 1")), "{:?}", e.status);

    e.run(Command::LineUpPoses);
    assert!(e.status.as_deref().is_some_and(|t| t.contains("already")), "{:?}", e.status);

    // The second run left no step: one Undo goes back to before the first.
    e.run(Command::Undo);
    let back = buzz_app::cast_combine::pose_box(e.scene(), side, 0).unwrap().height();
    assert!((back - tall).abs() < 1e-6, "undone: {back} vs {tall}");
}

/// A pose switch keeps the instance's transformation point where it was on
/// the stage, though the other pose's box has another middle.
#[test]
fn a_pose_switch_keeps_the_transformation_point() {
    let mut scene = Scene::default();
    scene.set_frame_count(20);
    let hero = block(&mut scene, "Hero", Rect::new(0.0, 0.0, 50.0, 100.0), (0, 0, 0));
    let side = block(&mut scene, "Hero Side", Rect::new(200.0, 0.0, 300.0, 40.0), (200, 30, 30));
    assert!(scene.library_mut().include_in_set(hero, side));
    let layer = scene.add_stage_layer("A", LayerKind::Normal);
    let id = scene.add_instance_at(layer, 0, hero, Affine::translate((40.0, 30.0))).expect("placed");
    scene.update_layer(layer, |l| {
        l.frames.insert_frame(15);
    });

    let at_before = {
        let (_, o) = scene.find_object_at(5, id).unwrap();
        scene.pivot_of(o)
    };
    assert!(scene.pick_from_set(5, id, side, buzz_scene::SetStart::FromStart));
    let (_, o) = scene.find_object_at(5, id).unwrap();
    assert!(o.pivot.is_some(), "the point is stored on the switched key");
    let at_after = scene.pivot_of(o);
    assert!((at_after - at_before).hypot() < 1e-9, "{at_before:?} -> {at_after:?}");
    // The key before the switch is as it was.
    let (_, first) = scene.find_object_at(0, id).unwrap();
    assert!(first.pivot.is_none());
}
