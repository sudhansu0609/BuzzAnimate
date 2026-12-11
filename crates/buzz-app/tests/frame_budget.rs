//! **Frame budgets, measured on a quiet machine.**
//!
//! A test that times real work reads the wall clock, and the wall clock is
//! shared with every test running beside it. In the library's own tests a
//! thousand others run at once on every core, and the lamp drag below — about
//! 9 ms a frame on its own — measured 29 ms there and failed for nothing it
//! did (2026-12-11). Cargo runs one test program at a time, so a test here
//! has the machine to itself: what it measures is the work.
//!
//! Keep this file to timing tests, few and short; anything that only checks
//! behaviour belongs with the rest.

use buzz_app::editor::Editor;
use buzz_geom::{Affine, Point, Shape as _, Size};
use buzz_scene::{Object, ShapeData};
use buzz_ui::DrawingMode;
use peniko::Color;

/// An editor that never touches the running user's saved layout, at a known
/// view (as the library tests' `editor()` is).
fn editor() -> Editor {
    let path = std::env::temp_dir().join(format!("buzzanimate-test-workspace-{}.json", std::process::id()));
    // SAFETY: set before any editor exists, and only read while loading or
    // saving the workspace; this program's tests do not run in parallel
    // with anything that reads it differently.
    unsafe { std::env::set_var("BUZZANIMATE_WORKSPACE", path) };
    let mut e = Editor::default();
    e.workspace = buzz_ui::Workspace::animate();
    e.camera.viewport = Size::new(1000.0, 800.0);
    e.camera.set_zoom_percent(100.0);
    e.camera.center = Point::new(275.0, 200.0);
    e
}

/// **Moving a lamp over a scene has to stay interactive.**
///
/// Every shading crescent is a boolean difference — the most expensive
/// thing the renderer does — and a lamp's geometry depends on where the
/// lamp is, so dragging one invalidates all of it on every pointer move.
/// Whether that is affordable is the whole question, and it is the one
/// that decides whether the lighting tools can be used at all.
#[test]
fn dragging_a_lamp_over_a_scene_stays_interactive() {
    let mut e = editor();
    e.style.drawing_mode = DrawingMode::ObjectDrawing;

    // A street's worth of artwork for the lamp to fall on.
    // Curved outlines, not squares: a boolean's cost follows the segment
    // count, and real artwork is curves.
    const SHAPES: usize = 400;
    e.doc.edit("Street", |scene| {
        let layer = scene.layers().iter().next().map(|l| l.id).expect("a layer");
        let art: Vec<std::sync::Arc<Object>> = (0..SHAPES)
            .map(|i| {
                let x = (i % 20) as f64 * 60.0;
                let y = (i / 20) as f64 * 60.0;
                let id = scene.next_object_id();
                let path =
                    kurbo::Circle::new(Point::new(x + 24.0, y + 24.0), 22.0).to_path(0.05);
                std::sync::Arc::new(Object::shape(id, ShapeData::filled(path, Color::WHITE)))
            })
            .collect();
        scene.edit_layers().update(layer, |l| {
            l.frames.set_objects(0, art);
        });
    });

    // The lamp, casting shadows, as one placed from the Lights panel is.
    e.doc.edit("Light", |scene| {
        let rig = scene.lights_mut();
        rig.enabled = true;
        let mut lamp = buzz_scene::Light::new(
            buzz_scene::LightId(1),
            "Lamp",
            buzz_scene::LightKind::Lamp {
                position: Point::new(400.0, 300.0),
                height: 220.0,
                radius: 900.0,
            },
        );
        lamp.shadows = true;
        rig.lights.push(lamp);
    });
    assert!(e.scene().lights().is_active(), "the rig should be on");

    let mut vello = buzz_render::vello::Scene::new();
    let mut cache = buzz_render::document::DrawCache::default();
    let area = buzz_geom::Rect::new(0.0, 0.0, 1600.0, 1000.0);

    // Warm it once, as the window does on the frame the light appears.
    buzz_app::stage::build_scene(&mut vello, &e, area, 1.0, &mut cache);

    // **As the window does while a gesture is running.** A lamp's geometry
    // depends on where the lamp is, so every entry it owns misses on every
    // pointer move; built inline those misses are one boolean difference
    // per shape, on the frame thread. Deferred, they are handed off and the
    // frame draws with the shading it had.
    cache.lights.set_defer(true);

    // Now walk the lamp across the stage, re-encoding after each move
    // exactly as the window does.
    //
    // The best of three walks: the quickest is the cost of the work, the
    // rest whatever else the machine was doing.
    const MOVES: usize = 12;
    let mut per_move = f64::INFINITY;
    for walk in 0..3 {
        let began = std::time::Instant::now();
        for step in 1..=MOVES {
            let at = Point::new(400.0 + (walk * MOVES + step) as f64 * 20.0, 300.0);
            e.doc.edit("Move Light", |scene| {
                if let Some(light) = scene.lights_mut().get_mut(buzz_scene::LightId(1))
                    && let buzz_scene::LightKind::Lamp { position, .. } = &mut light.kind
                {
                    *position = at;
                }
            });
            buzz_app::stage::build_scene(&mut vello, &e, area, 1.0, &mut cache);
            // The window hands these to a worker; here they are simply not
            // built on this thread, which is the point being measured.
            let _ = cache.lights.take_misses();
        }
        per_move = per_move.min(began.elapsed().as_secs_f64() * 1000.0 / MOVES as f64);
    }

    eprintln!("LAMP DRAG: {per_move:.2} ms a frame over {SHAPES} shapes");
    let max_drag = if cfg!(debug_assertions) { 65.0 } else { 16.0 };
    assert!(
        per_move < max_drag,
        "moving a lamp cost {per_move:.1} ms a frame; the window cannot \
         draw at that and the tool is unusable"
    );

    // **And the frame the drag ends on.**
    //
    // This is where the freeze went when deferring during the gesture was
    // added: the pointer comes up, nothing is deferring any more, every
    // crescent in the document is stale, and the frame built all of them
    // inline. Measured at 170 ms over three hundred shapes — a freeze that
    // had been moved rather than removed, and worse than the one before it,
    // because it landed at the moment the user expected to be finished.
    //
    // The window draws this frame with an inline budget, so what it may
    // build is a fixed handful whatever it finds stale.
    cache
        .lights
        .set_inline_budget(buzz_render::lighting::INLINE_BUDGET);
    cache.lights.set_queue(true);
    let began = std::time::Instant::now();
    buzz_app::stage::build_scene(&mut vello, &e, area, 1.0, &mut cache);
    let ending = began.elapsed().as_secs_f64() * 1000.0;

    eprintln!("LAMP DROP: {ending:.2} ms on the frame the drag ends");
    // **Fourteen, not ten.** A lamp is drawn per pixel now — its falloff is a
    // gradient laid over the artwork rather than one tint per shape — so a
    // shape a lamp varies across goes through the composited path, which is
    // a few passes rather than one fill. On this scene that is every one of
    // the four hundred, because the lamp's reach is 900 over a 1600-wide
    // stage: the worst case there is, which is what a guard should measure.
    // It moved the frame from about 8 ms to about 9.5. What this exists to
    // catch is a *freeze* — it was written against 170 ms — and the budget
    // still sits inside a single 60 Hz frame, so it still catches one.
    let max_drop = if cfg!(debug_assertions) { 75.0 } else { 14.0 };
    assert!(
        ending < max_drop,
        "the frame the drag ended on cost {ending:.1} ms; the freeze was \
         moved to the end of the gesture rather than removed"
    );
    assert!(
        !cache.lights.take_misses().is_empty(),
        "what it could not build must still be queued, or the shading \
         never becomes exact"
    );
}

/// **Dragging a selection on a real document has to stay interactive.**
///
/// The artwork travels with the pointer, which means an edit per pointer
/// move — and everything keyed on the document's revision is thrown away by
/// each one. On a character built the way an imported one is (symbols
/// inside symbols, a library of parts) that adds up to a re-measure of the
/// whole library on every mouse move, which is what a drag that judders
/// feels like.
///
/// Here, in its own test program, so the suite running beside it cannot
/// make it miss (it did, 6.4 ms against 5, with the library tests loading
/// every core). A budget rather than a stopwatch: this is measuring that the work per
/// move is *bounded*, not how fast any particular machine is.
#[test]
fn dragging_a_selection_on_a_heavy_document_stays_interactive() {
    let mut e = editor();
    e.style.drawing_mode = DrawingMode::ObjectDrawing;

    // A library of parts, each a symbol with artwork of its own, and
    // instances of them on the stage — the shape of an imported character.
    const PARTS: usize = 400;
    let mut placed = Vec::new();
    e.doc.edit("Character", |scene| {
        let layer = scene.layers().iter().next().map(|l| l.id).expect("a layer");
        for part in 0..PARTS as i32 {
            let symbol = scene.add_symbol(
                format!("Part {part}"),
                buzz_scene::SymbolKind::Graphic,
                None,
            );
            let inner = scene
                .library()
                .get(symbol)
                .and_then(|s| s.layers.iter().next())
                .map(|l| l.id)
                .expect("a layer inside");
            let art: Vec<std::sync::Arc<Object>> = (0..12)
                .map(|i| {
                    let id = scene.next_object_id();
                    std::sync::Arc::new(Object::shape(
                        id,
                        ShapeData::filled(
                            buzz_geom::Rect::new(i as f64 * 9.0, part as f64 * 3.0, i as f64 * 9.0 + 14.0, part as f64 * 3.0 + 14.0).to_path(1e-9),
                            Color::WHITE,
                        ),
                    ))
                })
                .collect();
            scene.library_mut().update(symbol, |s| {
                s.layers.update(inner, |l| {
                    l.frames.set_objects(0, art);
                });
            });
            if let Some(id) = scene.add_instance_at(
                layer,
                0,
                symbol,
                Affine::translate((part as f64 * 11.0, 40.0)),
            ) {
                placed.push(id);
            }
        }
    });
    assert_eq!(placed.len(), PARTS, "the character was built");

    // One part picked up and dragged across the stage, exactly as the
    // window drives it: press, a run of moves, release.
    let id = placed[20];
    e.selection.select_one(id);
    let camera = e.camera.clone();
    let screen = |p: Point| camera.doc_to_screen(p);
    let start = Point::new(220.0 + 5.0, 45.0);

    const MOVES: usize = 120;
    let began = std::time::Instant::now();
    e.pointer_down(screen(start), buzz_app::tools::Mods::default());
    for step in 1..=MOVES {
        let at = Point::new(start.x + step as f64 * 2.0, start.y);
        e.pointer_move(screen(at), buzz_app::tools::Mods::default());
        // The window asks for these every frame of the drag: the preview
        // for the stage, and the bounds for the transform box.
        let _ = e.preview();
        let _ = e.selection_bounds_drawn();
    }
    e.pointer_up(screen(Point::new(start.x + MOVES as f64 * 2.0, start.y)));
    let elapsed = began.elapsed();

    let per_move = elapsed.as_secs_f64() * 1000.0 / MOVES as f64;
    // A drag has to fit inside a frame with the rest of the window's work
    // still to do. Generous enough not to fail on a loaded CI machine, and
    // far below where a re-measure of the whole library per move lands.
    // The window re-encodes the stage after every one of those moves, and
    // that is what a drag actually waits on. Measured here with a move
    // between each encode, so anything keyed on the document revision is
    // as cold as it is during a real drag.
    let mut vello = buzz_render::vello::Scene::new();
    let mut cache = buzz_render::document::DrawCache::default();
    let area = buzz_geom::Rect::new(0.0, 0.0, 1600.0, 1000.0);
    const ENCODES: usize = 20;
    let encode_began = std::time::Instant::now();
    for step in 0..ENCODES {
        e.doc.edit("Move", |scene| {
            scene.update_object_at(0, id, |o| {
                o.transform = Affine::translate((step as f64 * 0.5, 0.0)) * o.transform;
            });
        });
        buzz_app::stage::build_scene(&mut vello, &e, area, 1.0, &mut cache);
    }
    let per_encode = encode_began.elapsed().as_secs_f64() * 1000.0 / ENCODES as f64;

    assert!(
        per_move < 2.0,
        "a pointer move cost {per_move:.2} ms; a drag cannot afford that"
    );
    // Generous enough not to fail on a loaded machine, and well under where
    // re-walking the whole library per move lands.
    assert!(
        per_encode < 5.0,
        "re-encoding the stage mid-drag cost {per_encode:.2} ms a frame"
    );
}
