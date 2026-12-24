//! **Shadows picked and moved on the stage** (V3 of
//! `docs/SHADOW_LAYER_V2_PLAN.md`), headless: an [`Editor`], the stage encoded
//! into a `DrawCache` (which records every shadow it draws), and pointer events
//! fed to the editor as the window would feed them.

use super::*;
use buzz_render::document::DrawCache;
use buzz_scene::ObjectShadow;
use kurbo::Rect as KRect;

fn square(x: f64, y: f64, size: f64) -> BezPath {
    KRect::new(x, y, x + size, y + size).to_path(1e-9)
}

fn editor() -> Editor {
    static ISOLATED: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    let path = ISOLATED.get_or_init(|| {
        std::env::temp_dir().join(format!("buzzanimate-test-workspace-{}.json", std::process::id()))
    });
    // SAFETY: set once, to a constant, before any thread reads it.
    unsafe { std::env::set_var("BUZZANIMATE_WORKSPACE", path) };
    let mut e = Editor { workspace: buzz_ui::Workspace::animate(), ..Editor::default() };
    e.camera.viewport = Size::new(1000.0, 800.0);
    e.camera.set_zoom_percent(100.0);
    e.camera.center = Point::new(275.0, 200.0);
    e.view.snap =
        buzz_ui::SnapSettings { to_guides: false, to_grid: false, to_objects: false, to_pixels: false };
    e
}

/// The stage encoded once, and the shadows it drew handed to the editor.
fn render(e: &mut Editor, cache: &mut DrawCache) {
    let mut vs = buzz_render::vello::Scene::new();
    crate::stage::build_scene(&mut vs, e, buzz_geom::Rect::new(0.0, 0.0, 1000.0, 800.0), 1.0, cache);
    e.set_shadow_outlines(cache.shadow_outlines(), cache.shadow_outlines_frame());
}

fn outline(e: &Editor, id: ObjectId) -> buzz_render::document::ShadowOutline {
    *e.shadow_outlines.iter().find(|o| o.object == id).expect("the shadow was drawn")
}

fn centre(o: &buzz_render::document::ShadowOutline) -> Point {
    let q = o.quad;
    Point::new((q[0].x + q[1].x + q[2].x + q[3].x) / 4.0, (q[0].y + q[1].y + q[2].y + q[3].y) / 4.0)
}

fn on_screen(e: &Editor, p: Point) -> Point {
    e.camera.doc_to_screen(p)
}

/// A square at (100, 100) 100 across, with the Shadow row added and selected,
/// the Selection tool in hand and the stage drawn once.
fn with_shadow() -> (Editor, ObjectId, DrawCache) {
    let mut e = editor();
    e.style.fill_color = Color::WHITE;
    e.style.stroke_enabled = false;
    e.apply(ToolAction::AddShape { shape: ShapeData::filled(square(100.0, 100.0, 100.0), Color::WHITE), label: "Draw" });
    let id = e.scene().layers().iter().flat_map(|l| l.objects_at(0).iter()).map(|o| o.id).next().expect("a square");
    e.auto_keyframe = true;
    e.current_frame = 0;
    e.run(Command::ToggleShadowLayer);
    assert!(e.shadow_selected && e.scene().shadow_layer().enabled);
    e.set_object_shadow(id, ObjectShadow { follow_light: false, ..ObjectShadow::default() });
    e.doc.end_gesture();
    e.set_tool(ToolId::Selection);
    let mut cache = DrawCache::new();
    render(&mut e, &mut cache);
    (e, id, cache)
}

fn shadow_of(e: &Editor, id: ObjectId) -> ObjectShadow {
    e.scene().shadow_state_at(e.current_frame).get(&id).copied().expect("an entry")
}

fn drag(e: &mut Editor, from: Point, to: Point, mods: Mods) {
    e.pointer_down_at(from, mods, None, None);
    // Several moves, as a real drag makes.
    for step in 1..=4 {
        let t = f64::from(step) / 4.0;
        e.pointer_move(Point::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t), mods);
    }
    e.pointer_up(to);
}

/// [`drag`] between two document points.
fn drag_doc(e: &mut Editor, from: Point, to: Point, mods: Mods) {
    let (a, b) = (on_screen(e, from), on_screen(e, to));
    drag(e, a, b, mods);
}

#[test]
fn pick_and_drag_moves_the_offset_by_the_drag_in_one_undo_step() {
    let (mut e, id, mut cache) = with_shadow();
    let before = shadow_of(&e, id);
    assert_eq!(before.offset, Vec2::ZERO);
    let start = on_screen(&e, centre(&outline(&e, id)));
    drag(&mut e, start, start + Vec2::new(30.0, 12.0), Mods::default());
    assert_eq!(e.picked_shadow(), Some(id), "the press picked the shadow");
    let after = shadow_of(&e, id);
    assert!((after.offset.x - 30.0).abs() < 1e-6 && (after.offset.y - 12.0).abs() < 1e-6, "{:?}", after.offset);
    // The picture follows: the next stage frame draws it where it was moved to.
    let drawn_before = centre(&outline(&e, id));
    render(&mut e, &mut cache);
    let moved = centre(&outline(&e, id));
    assert!((moved.x - drawn_before.x - 30.0).abs() < 1e-6 && (moved.y - drawn_before.y - 12.0).abs() < 1e-6, "{moved:?} vs {drawn_before:?}");
    // One drag, one undo step.
    assert!(e.doc.undo());
    assert_eq!(shadow_of(&e, id).offset, Vec2::ZERO, "a single Ctrl+Z puts the whole drag back");
}

#[test]
fn a_click_outside_every_shadow_lets_go_and_does_nothing_else() {
    let (mut e, id, _cache) = with_shadow();
    let at = on_screen(&e, centre(&outline(&e, id)));
    e.pointer_down(at, Mods::default());
    e.pointer_up(at);
    assert_eq!(e.picked_shadow(), Some(id));
    let selection_before = e.selection.ids().to_vec();
    let away = Point::new(900.0, 700.0);
    let revision = e.scene().revision();
    drag(&mut e, away, away + Vec2::new(40.0, 40.0), Mods::default());
    assert_eq!(e.picked_shadow(), None);
    assert_eq!(e.scene().revision(), revision, "nothing was changed, no marquee either");
    assert_eq!(e.selection.ids().to_vec(), selection_before);
}

#[test]
fn free_transform_corner_scales_and_the_handle_follows_the_pointer() {
    let (mut e, id, mut cache) = with_shadow();
    e.set_tool(ToolId::FreeTransform);
    let o = outline(&e, id);
    // Pick it first (a press inside, no drag).
    let inside = on_screen(&e, centre(&o));
    e.pointer_down(inside, Mods::default());
    e.pointer_up(inside);
    assert_eq!(e.picked_shadow(), Some(id));
    let feet = o.feet;
    // A far corner: twice as far from the feet.
    let corner = o.quad[1];
    let want = Point::new(feet.x + (corner.x - feet.x) * 2.0, feet.y + (corner.y - feet.y) * 2.0);
    drag_doc(&mut e, corner, want, Mods::default());
    let s = shadow_of(&e, id);
    assert!((s.scale_x - 2.0).abs() < 1e-6 && (s.scale_y - 2.0).abs() < 1e-6, "scale ({}, {})", s.scale_x, s.scale_y);
    render(&mut e, &mut cache);
    let now = outline(&e, id).quad[1];
    assert!((now.x - want.x).abs() < 1e-6 && (now.y - want.y).abs() < 1e-6, "the corner is under the pointer: {now:?} vs {want:?}");
    assert!(e.doc.undo());
    assert_eq!(shadow_of(&e, id).scale_x, 1.0, "one undo step");
}

#[test]
fn free_transform_shift_corner_keeps_the_ratio() {
    let (mut e, id, _cache) = with_shadow();
    e.set_shadow_for_test(id, ObjectShadow { scale_x: 1.0, scale_y: 2.0, follow_light: false, ..ObjectShadow::default() });
    e.set_tool(ToolId::FreeTransform);
    let mut cache = DrawCache::new();
    render(&mut e, &mut cache);
    let o = outline(&e, id);
    let inside = on_screen(&e, centre(&o));
    e.pointer_down(inside, Mods::default());
    e.pointer_up(inside);
    let corner = o.quad[1];
    let want = Point::new(o.feet.x + (corner.x - o.feet.x) * 1.5, o.feet.y + (corner.y - o.feet.y) * 3.0);
    drag_doc(&mut e, corner, want, Mods { shift: true, ..Mods::default() });
    let s = shadow_of(&e, id);
    assert!((s.scale_y / s.scale_x - 2.0).abs() < 1e-6, "the ratio held: ({}, {})", s.scale_x, s.scale_y);
    assert!(s.scale_x > 1.2, "and it grew");
}

#[test]
fn free_transform_side_skews() {
    let (mut e, id, mut cache) = with_shadow();
    e.set_tool(ToolId::FreeTransform);
    let o = outline(&e, id);
    let inside = on_screen(&e, centre(&o));
    e.pointer_down(inside, Mods::default());
    e.pointer_up(inside);
    // The top side's middle (the far edge of the shadow), pulled sideways.
    let top = o.quad[0].midpoint(o.quad[1]);
    let want = Point::new(top.x + 25.0, top.y);
    drag_doc(&mut e, top, want, Mods::default());
    let s = shadow_of(&e, id);
    assert!(s.skew.abs() > 1.0, "skewed: {}", s.skew);
    assert_eq!((s.scale_x, s.scale_y), (1.0, 1.0), "only the skew changed");
    render(&mut e, &mut cache);
    let q = outline(&e, id).quad;
    let top_now = q[0].midpoint(q[1]);
    assert!((top_now.x - want.x).abs() < 1e-4 && (top_now.y - want.y).abs() < 1e-4, "{top_now:?} vs {want:?}");
}

#[test]
fn free_transform_outside_a_corner_turns_the_fall_unless_a_light_sets_it() {
    let (mut e, id, mut cache) = with_shadow();
    e.set_tool(ToolId::FreeTransform);
    let o = outline(&e, id);
    let inside = on_screen(&e, centre(&o));
    e.pointer_down(inside, Mods::default());
    e.pointer_up(inside);
    let feet = o.feet;
    // Just outside the far-right corner, then swung a quarter turn about the feet.
    let corner = o.quad[1];
    let out = Vec2::new(corner.x - feet.x, corner.y - feet.y);
    let len = out.hypot();
    let grip = Point::new(corner.x + out.x / len * 14.0, corner.y + out.y / len * 14.0);
    let angle = ((grip.y - feet.y).atan2(grip.x - feet.x) + std::f64::consts::FRAC_PI_4).to_degrees();
    let r = (grip - feet).hypot();
    let swung = Point::new(feet.x + r * angle.to_radians().cos(), feet.y + r * angle.to_radians().sin());
    let was = shadow_of(&e, id).angle;
    drag_doc(&mut e, grip, swung, Mods::default());
    let turned = shadow_of(&e, id).angle;
    assert!(((turned - was).rem_euclid(360.0) - 45.0).abs() < 0.5, "turned {was} to {turned}");

    // The same turn on a shadow that follows a light: refused, said so.
    let (mut e, id, mut cache2) = with_shadow();
    e.doc.edit("Light", |s| {
        s.add_light(buzz_scene::LightKind::Sun { azimuth: 0.0, elevation: 0.7 });
    });
    e.set_shadow_for_test(id, ObjectShadow { follow_light: true, ..ObjectShadow::default() });
    e.set_tool(ToolId::FreeTransform);
    render(&mut e, &mut cache2);
    let o = outline(&e, id);
    assert!(o.following_light, "the light throws this shadow");
    let inside = on_screen(&e, centre(&o));
    e.pointer_down(inside, Mods::default());
    e.pointer_up(inside);
    let corner = o.quad[1];
    let out = Vec2::new(corner.x - o.feet.x, corner.y - o.feet.y);
    let len = out.hypot().max(1e-6);
    let grip = Point::new(corner.x + out.x / len * 14.0, corner.y + out.y / len * 14.0);
    let was = shadow_of(&e, id);
    let revision = e.scene().revision();
    drag_doc(&mut e, grip, grip + Vec2::new(0.0, 30.0), Mods::default());
    assert_eq!(e.scene().revision(), revision, "refused: nothing changed");
    assert_eq!(shadow_of(&e, id).angle, was.angle);
    assert_eq!(e.status.as_deref(), Some(SHADOW_FOLLOWS_LIGHT));
    let _ = (&mut cache, &mut cache2);
}

#[test]
fn arrow_keys_nudge_the_picked_shadow_and_delete_switches_it_off() {
    let (mut e, id, _cache) = with_shadow();
    // Nothing picked: the arrows are not the shadow's.
    e.run(Command::Nudge { x: 1, y: 0 });
    assert_eq!(shadow_of(&e, id).offset, Vec2::ZERO);

    let at = on_screen(&e, centre(&outline(&e, id)));
    e.pointer_down(at, Mods::default());
    e.pointer_up(at);
    e.run(Command::Nudge { x: 1, y: 0 });
    assert_eq!(shadow_of(&e, id).offset, Vec2::new(1.0, 0.0));
    e.run(Command::Nudge { x: 0, y: 10 });
    assert_eq!(shadow_of(&e, id).offset, Vec2::new(1.0, 10.0));

    e.run(Command::Delete);
    let s = shadow_of(&e, id);
    assert!(!s.on, "switched off");
    assert!(e.scene().shadow_layer().has_key_at(0), "the key is still there");
    assert!(e.scene().layers().iter().any(|l| l.objects_at(0).iter().any(|o| o.id == id)), "and so is the object");
    assert_eq!(e.picked_shadow(), None);
}

#[test]
fn a_locked_shadow_row_refuses_every_change() {
    let (mut e, id, _cache) = with_shadow();
    let at = on_screen(&e, centre(&outline(&e, id)));
    e.pointer_down(at, Mods::default());
    e.pointer_up(at);
    e.doc.edit("lock", |s| s.shadow_layer_mut().locked = true);
    let revision = e.scene().revision();
    e.status = None;
    drag(&mut e, at, at + Vec2::new(40.0, 0.0), Mods::default());
    assert_eq!(e.status.as_deref(), Some(SHADOWS_LOCKED));
    e.run(Command::Nudge { x: 1, y: 0 });
    e.run(Command::Delete);
    assert_eq!(e.scene().revision(), revision, "nothing changed");
}

#[test]
fn leaving_the_shadow_row_lets_go_and_brings_the_normal_tools_back() {
    let (mut e, id, mut cache) = with_shadow();
    let at = on_screen(&e, centre(&outline(&e, id)));
    e.pointer_down(at, Mods::default());
    e.pointer_up(at);
    assert_eq!(e.picked_shadow(), Some(id));
    e.shadow_selected = false;
    assert_eq!(e.picked_shadow(), None);
    render(&mut e, &mut cache);
    assert!(e.shadow_outlines.is_empty());
    assert!(!e.shadow_stage_active());
    // A press on the object now selects it as it always did.
    let object = on_screen(&e, Point::new(150.0, 150.0));
    e.pointer_down(object, Mods::default());
    e.pointer_up(object);
    assert!(!e.selection.is_empty(), "the Selection tool picks the object again");
}

#[test]
fn the_shadow_of_a_layer_rig_is_picked_and_moved_under_its_settings_part() {
    let mut e = editor();
    let blue = Color::from_rgb8(0x30, 0x60, 0xC0);
    e.doc.edit("rig", |scene| {
        let folder = scene.add_layer("Ana", buzz_scene::LayerKind::Folder);
        scene.update_layer(folder, |l| l.cast_source = Some("Cast/Show/Ana".into()));
        let body = scene.add_layer("Body", buzz_scene::LayerKind::Normal);
        let head = scene.add_layer("Head", buzz_scene::LayerKind::Normal);
        for (layer, id, rect) in [(body, 801u64, KRect::new(113.0, 90.0, 143.0, 150.0)), (head, 802u64, KRect::new(118.0, 60.0, 138.0, 88.0))] {
            scene.update_layer(layer, |l| {
                l.parent = Some(folder);
                l.cast_source = Some("Cast/Show/Ana|Ana Sit".into());
            });
            scene.add_object_at(layer, 0, Object::shape(ObjectId(id), ShapeData::filled(rect.to_path(1e-9), blue))).expect("placed");
        }
        scene.update_layer(head, |l| l.follows = Some(body));
    });
    e.auto_keyframe = true;
    e.run(Command::ToggleShadowLayer);
    e.set_object_shadow(ObjectId(802), ObjectShadow { follow_light: false, angle: 90.0, length: 1.0, ..ObjectShadow::default() });
    e.doc.end_gesture();
    e.set_tool(ToolId::Selection);
    let mut cache = DrawCache::new();
    render(&mut e, &mut cache);
    let o = outline(&e, ObjectId(802));
    let rig_shadows = e.shadow_outlines.len();
    assert!(rig_shadows >= 1);
    let at = on_screen(&e, centre(&o));
    drag(&mut e, at, at + Vec2::new(0.0, 25.0), Mods::default());
    assert_eq!(e.picked_shadow(), Some(ObjectId(802)));
    assert!((shadow_of(&e, ObjectId(802)).offset.y - 25.0).abs() < 1e-6);
}

#[test]
fn on_a_pushed_back_layer_under_a_zoomed_camera_the_shadow_moves_with_the_pointer() {
    let (mut e, id, mut cache) = with_shadow();
    e.doc.edit("depth and camera", |scene| {
        let layer = scene.layers().iter().next().map(|l| l.id).expect("a layer");
        scene.update_layer(layer, |l| l.depth = 150.0);
        let centre = scene.stage().stage_rect().center();
        scene.camera_mut().enabled = true;
        scene.camera_mut().set_key(buzz_scene::CameraKey { zoom: 1.6, ..buzz_scene::CameraKey::new(0, Point::new(centre.x + 40.0, centre.y)) });
    });
    render(&mut e, &mut cache);
    let o = outline(&e, id);
    assert!(o.plane_to_doc.is_some(), "a flat plane carries to the view with an affine");
    let start = on_screen(&e, centre(&o));
    let to = start + Vec2::new(33.0, 17.0);
    drag(&mut e, start, to, Mods::default());
    render(&mut e, &mut cache);
    let after = centre(&outline(&e, id));
    let seen = on_screen(&e, after);
    assert!(((seen.x - to.x).abs() < 0.01) && ((seen.y - to.y).abs() < 0.01), "the shadow is under the pointer: {seen:?} vs {to:?}");
}

#[test]
fn one_drag_move_with_twenty_casters_is_fast() {
    let mut e = editor();
    e.style.stroke_enabled = false;
    for i in 0..20 {
        let (x, y) = (20.0 + f64::from(i % 10) * 60.0, 60.0 + f64::from(i / 10) * 200.0);
        e.apply(ToolAction::AddShape { shape: ShapeData::filled(square(x, y, 40.0), Color::WHITE), label: "Draw" });
    }
    e.auto_keyframe = true;
    e.run(Command::ToggleShadowLayer);
    // Loose squares cast only when the row is set to Everything.
    e.doc.edit("Shadows For", |s| s.shadow_layer_mut().casters = buzz_scene::ShadowCasters::Everything);
    e.set_tool(ToolId::Selection);
    let mut cache = DrawCache::new();
    render(&mut e, &mut cache);
    assert!(e.shadow_outlines.len() >= 20, "{} shadows drawn", e.shadow_outlines.len());
    let o = e.shadow_outlines[0];
    let start = on_screen(&e, centre(&o));
    e.pointer_down(start, Mods::default());
    let t = std::time::Instant::now();
    let moves = 100;
    for i in 1..=moves {
        e.pointer_move(start + Vec2::new(f64::from(i) * 0.5, 0.0), Mods::default());
    }
    let per_move = t.elapsed().as_secs_f64() * 1000.0 / f64::from(moves);
    // Before the release: the drag edits as it goes, it is not held back.
    assert!(shadow_of(&e, o.object).offset.x > 40.0, "the moves really edited the shadow");
    e.pointer_up(start + Vec2::new(50.0, 0.0));
    println!("drag move with 20 casters: {per_move:.3} ms");
    assert!(per_move < 4.0, "{per_move:.3} ms a move");
}

/// **Outlines of another frame are not taken** (Opus review): a background
/// encode's stand-in renderer has none, and a frame encoded ahead has the next
/// frame's. The last outlines of the frame on screen are kept, and a new frame
/// on screen with none of its own drawn yet has none.
#[test]
fn outlines_drawn_for_another_frame_leave_the_ones_on_screen() {
    let (mut e, id, _cache) = with_shadow();
    let kept = outline(&e, id);
    e.set_shadow_outlines(&[], None);
    assert_eq!(outline(&e, id).quad, kept.quad, "a stand-in renderer drew nothing yet");
    let mut ahead = kept;
    ahead.quad = ahead.quad.map(|p| p + Vec2::new(500.0, 0.0));
    e.set_shadow_outlines(&[ahead], Some(e.current_frame + 1));
    assert_eq!(outline(&e, id).quad, kept.quad, "the next frame's, encoded ahead");
    e.current_frame += 1;
    e.set_shadow_outlines(&[], None);
    assert!(e.shadow_outlines.is_empty(), "another frame on screen: the old frame's are gone");
}

impl Editor {
    /// Test only: put an object's shadow as given, as a separate undo step.
    fn set_shadow_for_test(&mut self, object: ObjectId, shadow: ObjectShadow) {
        self.set_object_shadow(object, shadow);
        self.doc.end_gesture();
    }
}

/// **Symbols and objects cast, single strokes do not**, until the row is set to
/// Everything (user 2026-12-24: "the shadow layer shall not show shadows for
/// single strokes, it shall show shadows for symbols and objects; a toggle to
/// show for all or only symbols and objects, by default symbols and objects").
#[test]
fn single_strokes_cast_only_when_the_row_is_set_to_everything() {
    let mut e = editor();
    e.style.fill_color = Color::BLACK;
    let layer = e.scene().layers().iter().next().unwrap().id;
    let mut ids: Vec<(&str, ObjectId, bool)> = Vec::new();
    e.doc.edit("Stage", |s| {
        s.shadow_layer_mut().enabled = true;
        let add = |s: &mut buzz_scene::Scene, x: f64| s.add_shape_at(layer, 0, ShapeData::filled(square(x, 100.0, 30.0), Color::WHITE)).unwrap();
        ids.push(("a loose shape", add(s, 0.0), false));
        let stroke = add(s, 60.0);
        s.update_object_at(0, stroke, |o| {
            if let ObjectKind::Shape(shape) = &mut o.kind {
                shape.fill = None;
                shape.stroke = Some(StrokeSpec::new(Color::BLACK, 4.0));
            }
            // A line is a stroke in Object Drawing mode too.
            o.drawing_object = true;
        });
        ids.push(("a line", stroke, false));
        let drawn = add(s, 120.0);
        s.update_object_at(0, drawn, |o| o.drawing_object = true);
        ids.push(("a drawing object", drawn, true));
        let symbol = s.add_symbol("Ball", buzz_scene::SymbolKind::Graphic, None);
        s.enter_symbol(symbol);
        let inside = s.layers().iter().next().unwrap().id;
        s.add_shape(inside, ShapeData::filled(square(0.0, 0.0, 30.0), Color::WHITE));
        s.exit_symbol();
        let placed = ObjectId(9000);
        s.add_object_at(layer, 0, buzz_scene::Object::instance_of(placed, symbol).with_transform(Affine::translate((180.0, 100.0)))).unwrap();
        ids.push(("a symbol", placed, true));
        let child = buzz_scene::Object::shape(ObjectId(9002), ShapeData::filled(square(240.0, 100.0, 30.0), Color::WHITE));
        s.add_object_at(layer, 0, buzz_scene::Object { kind: ObjectKind::Group(vec![Arc::new(child.clone())]), id: ObjectId(9001), ..child }).unwrap();
        ids.push(("a group", ObjectId(9001), true));
        // A character drawn as loose shapes on linked layers is a character.
        let arm = s.add_layer("arm", buzz_scene::LayerKind::Normal);
        let hand = s.add_layer("hand", buzz_scene::LayerKind::Normal);
        let part = s.add_shape_at(arm, 0, ShapeData::filled(square(0.0, 300.0, 30.0), Color::WHITE)).unwrap();
        s.add_shape_at(hand, 0, ShapeData::filled(square(0.0, 330.0, 10.0), Color::WHITE)).unwrap();
        s.set_follows(hand, Some(arm), 0);
        ids.push(("a linked character", part, true));
    });
    e.selection.set_active_layer(Some(layer));
    // A stroke of the brush, drawn as one, in either mode.
    e.style.brush.kind = buzz_ui::BrushKind::Normal;
    for mode in [DrawingMode::MergeShape, DrawingMode::ObjectDrawing] {
        let had: Vec<ObjectId> = e.scene().layers().get(layer).unwrap().objects_at(0).iter().map(|o| o.id).collect();
        e.style.drawing_mode = mode;
        e.set_tool(ToolId::Brush);
        let y = if mode == DrawingMode::MergeShape { 200.0 } else { 260.0 };
        drag_doc(&mut e, Point::new(300.0, y), Point::new(380.0, y), Mods::default());
        let new = e.scene().layers().get(layer).unwrap().objects_at(0).iter().map(|o| o.id).find(|id| !had.contains(id)).expect("a stroke");
        ids.push(("a brush stroke", new, false));
    }

    // The stage hands its shadows over while the row is the one in hand.
    e.shadow_selected = true;
    let mut cache = DrawCache::new();
    let check = |e: &mut Editor, cache: &mut DrawCache, everything: bool, when: &str| {
        render(e, cache);
        for (what, id, always) in &ids {
            let drew = e.shadow_outlines.iter().any(|o| o.object == *id);
            assert_eq!(drew, *always || everything, "{when}: {what}");
        }
    };
    assert_eq!(e.scene().shadow_layer().casters, buzz_scene::ShadowCasters::SymbolsAndObjects, "the default");
    check(&mut e, &mut cache, false, "to begin with");
    // Through the same cache, so a switch is on screen at once.
    e.doc.edit("Shadows For", |s| s.shadow_layer_mut().casters = buzz_scene::ShadowCasters::Everything);
    check(&mut e, &mut cache, true, "set to Everything");
    e.doc.edit("Shadows For", |s| s.shadow_layer_mut().casters = buzz_scene::ShadowCasters::SymbolsAndObjects);
    check(&mut e, &mut cache, false, "set back");

    // One switched on by hand keeps its shadow.
    let stroke = ids[1].1;
    e.set_object_shadow(stroke, ObjectShadow::default());
    render(&mut e, &mut cache);
    assert!(e.shadow_outlines.iter().any(|o| o.object == stroke), "switched on by hand");
}
