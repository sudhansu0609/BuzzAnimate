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
use buzz_geom::{Point, Shape as _, Size};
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
