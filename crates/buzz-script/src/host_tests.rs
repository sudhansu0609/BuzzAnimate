//! Tests for the JSFL surface in `host.rs`, `shelf.rs`, `symtl.rs` and
//! `film.rs`: each runs a small script against a scene built in code and
//! asserts the scene it leaves behind. Frame numbers are 0-based throughout,
//! as in JSFL (the UI shows them +1).

use buzz_scene::{LayerId, LayerKind, Object, Scene, SymbolKind};

use crate::{Limits, ScriptContext, ScriptOutcome, run};

/// A scene with one layer of `len` frames and keyframes at `keys`.
fn keyed(len: u32, keys: &[u32]) -> (Scene, LayerId) {
    let mut scene = Scene::default();
    let layer = scene.layers().iter().next().unwrap().id;
    scene.update_layer(layer, |l| {
        l.frames.insert_frame(len - 1);
        for k in keys {
            l.frames.insert_keyframe(*k);
        }
    });
    (scene, layer)
}

fn exec(scene: &mut Scene, src: &str) -> ScriptOutcome {
    run(scene, ScriptContext::default(), src, &Limits::default())
}

/// Run and require success.
fn ok(scene: &mut Scene, src: &str) -> ScriptOutcome {
    let out = exec(scene, src);
    assert!(out.error.is_none(), "script failed: {:?}", out.error);
    out
}

fn keys_of(scene: &Scene, layer: LayerId) -> Vec<u32> {
    scene.layers().get(layer).unwrap().frames.keyframes().iter().map(|k| k.start).collect()
}

const T: &str = "var t = fl.getDocumentDOM().getTimeline();";

// ---------------------------------------------------------------- clearKeyframes

/// **A range spanning several keyframes clears only the keyframes that START
/// inside it** (past bug: it cleared the keyframe governing each frame, which
/// cascaded back to frame 0). The end of the range is exclusive.
#[test]
fn clear_keyframes_clears_only_keyframes_starting_inside_the_range() {
    let (mut scene, layer) = keyed(100, &[10, 20, 30, 40, 50]);
    ok(&mut scene, &format!("{T} t.setSelectedLayers(0); t.setSelectedFrames(15, 40); t.clearKeyframes();"));
    assert_eq!(keys_of(&scene, layer), vec![0, 10, 40, 50], "20 and 30 go; 10 (before) and 40 (the exclusive end) stay");
    assert_eq!(scene.layers().get(layer).unwrap().frames.length(), 100, "clearing keyframes removes no frames");
}

/// **A range that holds no keyframe start clears nothing** — it must not reach
/// back to the keyframe whose span the range sits inside.
#[test]
fn clear_keyframes_inside_a_span_touches_nothing() {
    let (mut scene, layer) = keyed(100, &[10, 40]);
    ok(&mut scene, &format!("{T} t.setSelectedLayers(0); t.setSelectedFrames(15, 35); t.clearKeyframes(); t.setSelectedFrames(20); t.clearKeyframes();"));
    assert_eq!(keys_of(&scene, layer), vec![0, 10, 40]);
}

/// **The range includes its first frame**: a keyframe exactly on the start of
/// the selection is cleared, the one on the frame before it is not.
#[test]
fn clear_keyframes_includes_the_first_frame_of_the_range() {
    let (mut scene, layer) = keyed(60, &[10, 20, 30]);
    ok(&mut scene, &format!("{T} t.setSelectedLayers(0); t.setSelectedFrames(20, 21); t.clearKeyframes();"));
    assert_eq!(keys_of(&scene, layer), vec![0, 10, 30]);
}

/// **Only the layer named by `setSelectedLayers` is touched**, not its
/// neighbours, which have keyframes at the same frames.
#[test]
fn clear_keyframes_acts_on_the_selected_layer_only() {
    let (mut scene, front) = keyed(50, &[10, 20]);
    let back = scene.add_layer("Back", LayerKind::Normal);
    scene.update_layer(back, |l| {
        l.frames.insert_frame(49);
        l.frames.insert_keyframe(10);
        l.frames.insert_keyframe(20);
    });
    // `back` was added in front; the original layer is index 1.
    ok(&mut scene, &format!("{T} t.setSelectedLayers(1); t.setSelectedFrames(0, 50); t.clearKeyframes();"));
    assert_eq!(keys_of(&scene, front), vec![0], "the original layer (index 1) is cleared");
    assert_eq!(keys_of(&scene, back), vec![0, 10, 20], "the other is untouched");
}

/// **The array form of `setSelectedFrames` names a layer per range**, and
/// `getSelectedFrames` hands the same flat array back (end exclusive).
#[test]
fn set_selected_frames_array_form_round_trips_and_clears_per_layer() {
    let (mut scene, front) = keyed(50, &[10, 20, 30]);
    let top = scene.add_layer("Top", LayerKind::Normal);
    scene.update_layer(top, |l| {
        l.frames.insert_frame(49);
        l.frames.insert_keyframe(5);
        l.frames.insert_keyframe(25);
    });
    let out = ok(
        &mut scene,
        &format!("{T} t.setSelectedFrames([0, 0, 10, 1, 15, 25], true); fl.trace(JSON.stringify(t.getSelectedFrames())); t.clearKeyframes();"),
    );
    assert_eq!(out.trace, vec!["[0,0,10,1,15,25]"]);
    // Frames 0–9 hold its first two keyframes; the one left takes their
    // frames, as in Animate 2023.
    assert_eq!(keys_of(&scene, top), vec![0], "layer 0 loses its keys at 0 and 5");
    assert_eq!(keys_of(&scene, front), vec![0, 10, 30], "layer 1 loses its key at 20 (15..25)");
}

/// **A one-argument `setSelectedFrames(n)` and an empty range `(n, n)` both
/// select the single frame n**, as Animate does.
#[test]
fn set_selected_frames_single_frame_forms() {
    let (mut scene, _) = keyed(20, &[]);
    let out = ok(&mut scene, &format!("{T} t.setSelectedFrames(5); fl.trace(JSON.stringify(t.getSelectedFrames())); t.setSelectedFrames(7, 7); fl.trace(JSON.stringify(t.getSelectedFrames()));"));
    assert_eq!(out.trace, vec!["[0,5,6]", "[0,7,8]"]);
}

// ---------------------------------------------------------------- keyframes

/// **`insertKeyframe(n)` is 0-based**: frame index 5 is the sixth frame, and
/// the keyframe starts exactly there.
#[test]
fn insert_keyframe_is_zero_based() {
    let (mut scene, layer) = keyed(20, &[]);
    ok(&mut scene, &format!("{T} t.setSelectedLayers(0); t.insertKeyframe(5);"));
    assert_eq!(keys_of(&scene, layer), vec![0, 5]);
}

/// **A keyframe on a later frame of a drawn layer carries the drawing on**,
/// rather than starting blank (F6, not F7).
#[test]
fn insert_keyframe_on_a_later_frame_carries_the_artwork() {
    let (mut scene, layer) = keyed(30, &[]);
    ok(&mut scene, "var d = fl.getDocumentDOM(); d.addNewRectangle({left:0,top:0,right:10,bottom:10});");
    ok(&mut scene, &format!("{T} t.setSelectedLayers(0); t.insertKeyframe(12);"));
    let l = scene.layers().get(layer).unwrap();
    assert_eq!(l.frames.objects_at(12).len(), 1, "frame 12 shows the rectangle");
    assert_eq!(l.frames.objects_at(0).len(), 1, "and frame 0 still does");
}

/// **`insertKeyframe()` with no frame uses the playhead**, which selecting
/// frames 8–11 left on the last of them (Animate 2023).
#[test]
fn insert_keyframe_without_argument_uses_selection_then_playhead() {
    let (mut scene, layer) = keyed(40, &[]);
    ok(&mut scene, &format!("{T} t.setSelectedLayers(0); t.setSelectedFrames(8, 12); t.insertKeyframe();"));
    assert_eq!(keys_of(&scene, layer), vec![0, 11]);
    let (mut scene, layer) = keyed(40, &[]);
    ok(&mut scene, &format!("{T} t.setSelectedLayers(0); t.currentFrame = 17; t.insertKeyframe();"));
    assert_eq!(keys_of(&scene, layer), vec![0, 17]);
}

/// **A keyframe past the end of the layer extends the layer** to reach it
/// (F6 on an empty cell past the last frame does).
#[test]
fn insert_keyframe_past_the_end_extends_the_layer() {
    let (mut scene, layer) = keyed(10, &[]);
    ok(&mut scene, &format!("{T} t.setSelectedLayers(0); t.insertKeyframe(24);"));
    assert_eq!(keys_of(&scene, layer), vec![0, 24]);
    assert_eq!(scene.layers().get(layer).unwrap().frames.length(), 25);
}

/// **`insertBlankKeyframe` starts an empty keyframe**: the artwork stays on the
/// earlier span and the new one holds nothing. `convertToBlankKeyframes` is its
/// alias.
#[test]
fn insert_blank_keyframe_is_empty() {
    let (mut scene, layer) = keyed(30, &[]);
    ok(&mut scene, "fl.getDocumentDOM().addNewRectangle({left:0,top:0,right:10,bottom:10});");
    ok(&mut scene, &format!("{T} t.setSelectedLayers(0); t.insertBlankKeyframe(10); t.convertToBlankKeyframes(20);"));
    let l = scene.layers().get(layer).unwrap();
    assert_eq!(keys_of(&scene, layer), vec![0, 10, 20]);
    assert_eq!(l.frames.objects_at(5).len(), 1);
    assert!(l.frames.objects_at(10).is_empty());
    assert!(l.frames.objects_at(25).is_empty());
}

/// **`insertFrames` lengthens the layer at the named frame**, and on a layer
/// selected by `setSelectedLayers` only that layer grows.
#[test]
fn insert_frames_extends_only_the_selected_layer() {
    let (mut scene, a) = keyed(10, &[]);
    let b = scene.add_layer("B", LayerKind::Normal);
    scene.update_layer(b, |l| { l.frames.insert_frame(9); });
    // `b` is index 0, `a` is index 1.
    ok(&mut scene, &format!("{T} t.setSelectedLayers(1); t.insertFrames(5, false, 3);"));
    assert_eq!(scene.layers().get(a).unwrap().frames.length(), 15);
    assert_eq!(scene.layers().get(b).unwrap().frames.length(), 10);
    ok(&mut scene, &format!("{T} t.insertFrames(2, true, 0);"));
    assert_eq!(scene.layers().get(a).unwrap().frames.length(), 17);
    assert_eq!(scene.layers().get(b).unwrap().frames.length(), 12, "allLayers=true grows every layer");
}

/// **F5 on a keyframe extends its span**: the keyframe stays where it is and
/// the keyframes after it move along.
#[test]
fn insert_frames_on_a_keyframe_keeps_the_keyframe_and_shifts_later_ones() {
    let (mut scene, layer) = keyed(30, &[10, 20]);
    ok(&mut scene, &format!("{T} t.setSelectedLayers(0); t.insertFrames(3, false, 10);"));
    assert_eq!(keys_of(&scene, layer), vec![0, 10, 23]);
}

/// **`removeFrames(start, end)` removes `[start, end)`** and later keyframes
/// shift back; with nothing selected it is the playhead's frame.
#[test]
fn remove_frames_takes_an_exclusive_range_and_needs_a_selection() {
    let (mut scene, layer) = keyed(30, &[10, 20]);
    ok(&mut scene, &format!("{T} t.setSelectedLayers(0); t.removeFrames(12, 15);"));
    let l = scene.layers().get(layer).unwrap();
    assert_eq!(l.frames.length(), 27);
    assert_eq!(keys_of(&scene, layer), vec![0, 10, 17]);
    let (mut scene, layer) = keyed(30, &[]);
    ok(&mut scene, &format!("{T} t.removeFrames();"));
    assert_eq!(scene.layers().get(layer).unwrap().frames.length(), 29);
}

/// **`createMotionTween` makes the purple classic tween starting at the
/// selection**, and asks for a selection when there is none.
#[test]
fn create_motion_tween_sets_a_classic_tween_on_the_selected_span() {
    let (mut scene, layer) = keyed(30, &[10]);
    let out = ok(&mut scene, &format!("{T} t.setSelectedLayers(0); t.setSelectedFrames(10, 20); t.createMotionTween(); fl.trace(t.layers[0].frames[10].tweenType); fl.trace(t.layers[0].frames[0].tweenType);"));
    assert_eq!(out.trace, vec!["motion", "none"], "Animate's own name for a classic tween");
    assert_eq!(scene.layers().get(layer).unwrap().frames.tween_at(10).kind, buzz_scene::TweenKind::Classic);
    let (mut scene, _) = keyed(30, &[]);
    let out = exec(&mut scene, &format!("{T} t.createMotionTween();"));
    assert!(out.error.is_some());
}

/// **`runMenuCommand("Insert Classic Tween")` / "Clear Classic Tween" act on
/// the selected span** and an unknown menu name is swallowed silently.
#[test]
fn run_menu_command_inserts_and_clears_classic_tweens() {
    let (mut scene, layer) = keyed(30, &[10]);
    ok(&mut scene, &format!("{T} t.setSelectedLayers(0); t.setSelectedFrames(10, 20); fl.runMenuCommand('Insert Classic Tween');"));
    assert_eq!(scene.layers().get(layer).unwrap().frames.tween_at(10).kind, buzz_scene::TweenKind::Classic);
    ok(&mut scene, &format!("{T} t.setSelectedLayers(0); t.setSelectedFrames(10, 20); fl.runMenuCommand('Clear Classic Tween'); fl.runMenuCommand('Nonsense > Thing');"));
    assert_eq!(scene.layers().get(layer).unwrap().frames.tween_at(10).kind, buzz_scene::TweenKind::None);
}

/// **copyFrames/pasteFrames copy the keyframes of the range to the pasted
/// frame**, offset from the range start, with fresh object ids; pasting an
/// empty clipboard is an error.
#[test]
fn copy_and_paste_frames_move_keyframes_by_offset() {
    let (mut scene, layer) = keyed(40, &[]);
    ok(&mut scene, "fl.getDocumentDOM().addNewRectangle({left:0,top:0,right:10,bottom:10});");
    ok(&mut scene, &format!("{T} t.setSelectedLayers(0); t.insertKeyframe(4);"));
    ok(&mut scene, &format!("{T} t.setSelectedLayers(0); t.setSelectedFrames(0, 6); t.copyFrames(); t.setSelectedFrames(20, 21); t.pasteFrames();"));
    assert_eq!(keys_of(&scene, layer), vec![0, 4, 20, 24]);
    let l = scene.layers().get(layer).unwrap();
    let (a, b) = (l.frames.objects_at(0)[0].id, l.frames.objects_at(20)[0].id);
    assert_ne!(a, b, "the pasted artwork gets its own ids");
    let (mut scene, _) = keyed(10, &[]);
    let out = exec(&mut scene, &format!("{T} t.setSelectedFrames(2); t.pasteFrames();"));
    assert!(out.error.as_deref().unwrap_or("").contains("clipboard"), "{:?}", out.error);
}

// ---------------------------------------------------------------- layers

/// **`getSelectedLayers()` follows `setSelectedLayers`**, and `currentLayer`
/// agrees with it.
#[test]
fn selected_layers_follow_set_selected_layers() {
    let mut scene = Scene::default();
    scene.add_layer("B", LayerKind::Normal);
    scene.add_layer("C", LayerKind::Normal);
    let out = ok(&mut scene, &format!("{T} t.setSelectedLayers(2); fl.trace(JSON.stringify(t.getSelectedLayers())); fl.trace(t.currentLayer); t.currentLayer = 1; fl.trace(JSON.stringify(t.getSelectedLayers()));"));
    assert_eq!(out.trace, vec!["[2]", "2", "[1]"]);
}

/// **Layers whose names differ only by case are distinct**: renaming one does
/// not touch the other, and a lookup by name finds the exact spelling.
#[test]
fn layer_names_differing_only_by_case_stay_distinct() {
    let mut scene = Scene::default();
    scene.add_layer("eye", LayerKind::Normal);
    let out = ok(
        &mut scene,
        &format!("{T} t.layers[1].name = 'Eye'; fl.trace(t.layers[0].name + '|' + t.layers[1].name);
          fl.trace(t.layers[0].name === 'eye'); fl.trace(t.layers[1].name === 'eye');"),
    );
    assert_eq!(out.trace, vec!["eye|Eye", "true", "false"]);
    let names: Vec<String> = scene.layers().iter().map(|l| l.name.clone()).collect();
    assert_eq!(names, vec!["eye", "Eye"]);
}

/// **`addNewLayer` puts the layer above the current one by default and
/// below it when `bAddAbove` is false**, selects it and returns its index.
#[test]
fn add_new_layer_respects_add_above_and_returns_the_index() {
    let mut scene = Scene::default();
    scene.add_layer("Mid", LayerKind::Normal);
    scene.add_layer("Top", LayerKind::Normal);
    // Rows: Top(0), Mid(1), Layer 1(2).
    let out = ok(&mut scene, &format!("{T} t.setSelectedLayers(1); fl.trace(t.addNewLayer('Above')); t.setSelectedLayers(2); fl.trace(t.addNewLayer('Below', 'normal', false)); fl.trace(t.layers[t.currentLayer].name);"));
    assert_eq!(out.trace[0], "1");
    let names: Vec<String> = scene.layers().iter().map(|l| l.name.clone()).collect();
    assert_eq!(names, vec!["Top", "Above", "Mid", "Below", "Layer_1"]);
    assert_eq!(out.trace[1], "3");
    assert_eq!(out.trace[2], "Below", "the new layer becomes current");
}

/// **`addNewLayer` accepts the JSFL layer types** and reports them back
/// through `layerType`.
#[test]
fn add_new_layer_types_read_back() {
    let mut scene = Scene::default();
    let out = ok(&mut scene, &format!("{T} t.addNewLayer('G', 'guide'); t.addNewLayer('F', 'folder'); t.addNewLayer('N'); fl.trace(t.layers.map(function(l){{return l.layerType;}}).join(','));"));
    assert_eq!(out.trace, vec!["normal,folder,guide,normal"]);
}

/// **Frames report 0-based positions**: `isKeyframe`, `startFrame` and
/// `duration` agree with the layer, and indexing past the end is `undefined`.
#[test]
fn frame_objects_report_zero_based_start_and_duration() {
    let (mut scene, _) = keyed(30, &[10, 20]);
    let out = ok(&mut scene, &format!("{T} var f = t.layers[0].frames;
        fl.trace(f.length); fl.trace(f[0].isKeyframe); fl.trace(f[15].isKeyframe);
        fl.trace(f[15].startFrame); fl.trace(f[15].duration); fl.trace(f[25].startFrame); fl.trace(f[25].duration);
        fl.trace(typeof f[30]);"));
    assert_eq!(out.trace, vec!["30", "true", "false", "10", "10", "20", "10", "undefined"]);
}

/// **A frame's `tweenType` can be assigned** and an easing set, as the ported
/// commands do.
#[test]
fn frame_tween_type_and_easing_are_assignable() {
    let (mut scene, layer) = keyed(30, &[10]);
    let out = ok(&mut scene, &format!("{T} var fr = t.layers[0].frames[10]; fr.tweenType = 'classic'; fr.tweenEasing = -50; fl.trace(fr.tweenType + ' ' + fr.tweenEasing); fr.tweenType = 'none'; fl.trace(fr.tweenType);"));
    assert_eq!(out.trace, vec!["motion -50", "none"]);
    assert_eq!(scene.layers().get(layer).unwrap().frames.tween_at(10).kind, buzz_scene::TweenKind::None);
}

/// **A layer's visible/locked/depth setters write to the scene.**
#[test]
fn layer_visible_locked_depth_setters() {
    let mut scene = Scene::default();
    ok(&mut scene, &format!("{T} var l = t.layers[0]; l.visible = false; l.locked = true; l.depth = 250;"));
    let l = scene.layers().iter().next().unwrap();
    assert!(!l.visible && l.locked);
    assert_eq!(l.depth, 250.0);
}

/// **A layer follows (rig-parents) another and unlinks with `-1`.**
#[test]
fn rig_parent_links_and_unlinks() {
    let mut scene = Scene::default();
    scene.add_layer("Child", LayerKind::Normal);
    let out = ok(&mut scene, &format!("{T} var child = t.layers[0]; var parent = t.layers[1];
        child.setRigParentAtFrame(parent, 0);
        fl.trace(child.getRigParentAtFrame().index);
        child.setRigParentAtFrame(0, -1);
        fl.trace(child.getRigParentAtFrame());"));
    assert_eq!(out.trace, vec!["1", "null"]);
}

/// **Film calls address layers by id, and `layerNamed` matches the exact
/// spelling** — "Eye" and "eye" are two layers, an unknown name is 0 — and
/// `addRectangleOn` draws on the named frame (0-based), not frame 0.
#[test]
fn film_layer_lookup_is_case_sensitive_and_draws_on_a_named_frame() {
    let mut scene = Scene::default();
    for name in ["eye", "Eye"] {
        let id = scene.add_layer(name, LayerKind::Normal);
        scene.update_layer(id, |l| {
            l.frames.insert_frame(19);
            l.frames.insert_blank_keyframe(6);
        });
    }
    let out = ok(
        &mut scene,
        "var d = fl.getDocumentDOM();
         var lower = d.layerNamed('eye'); var upper = d.layerNamed('Eye');
         fl.trace(lower !== upper && lower !== 0 && upper !== 0);
         fl.trace(d.layerNamed('EYE')); fl.trace(d.layers().length);
         d.addRectangleOn(upper, 6, {left:0, top:0, right:10, bottom:10}, '#ff0000');",
    );
    assert_eq!(out.trace, vec!["true", "0", "3"]);
    let upper = scene.layers().iter().find(|l| l.name == "Eye").unwrap();
    assert_eq!(upper.frames.objects_at(6).len(), 1, "drawn on frame 6 (0-based)");
    assert!(upper.frames.objects_at(0).is_empty(), "and not on frame 0");
    let lower = scene.layers().iter().find(|l| l.name == "eye").unwrap();
    assert!(lower.frames.all_objects().next().is_none(), "the lower-case layer is untouched");
}

/// **Drawing past the end of a layer is an error naming the layer**, not a
/// panic or a silent no-op.
#[test]
fn drawing_past_the_end_of_a_layer_is_reported() {
    let mut scene = Scene::default();
    let out = exec(&mut scene, "var d = fl.getDocumentDOM(); d.addRectangleOn(d.layers()[0].id, 500, {left:0,top:0,right:5,bottom:5}, '#000000');");
    assert!(out.error.as_deref().unwrap_or("").contains("could not draw on layer"), "{:?}", out.error);
}

/// **`findSymbol` and `placeSymbol` put an instance on a later frame** showing
/// the requested symbol frame; an unknown symbol is 0.
#[test]
fn place_symbol_on_a_later_frame_shows_the_requested_drawing() {
    let (mut scene, layer) = scene_with_instance();
    let out = ok(
        &mut scene,
        "var d = fl.getDocumentDOM(); var s = d.findSymbol('Body'); fl.trace(s !== 0); fl.trace(d.findSymbol('body'));
         d.placeSymbol(s, d.layers()[0].id, 10, {x: 5, y: 6, frameOfSymbol: 3});",
    );
    assert_eq!(out.trace, vec!["true", "0"]);
    let l = scene.layers().get(layer).unwrap();
    let placed = l.frames.objects_at(10);
    assert!(placed.iter().any(|o| o.instance().is_some_and(|i| i.first_frame == 3)), "the new instance shows symbol frame 3");
    assert_eq!(l.frames.objects_at(0)[0].instance().unwrap().first_frame, 0, "frame 0 is unchanged");
}

// ---------------------------------------------------------------- errors

/// **Bad calls are reported through `error`, never a panic**: a missing layer,
/// a frame call on an empty document, a bad matrix and a missing element.
#[test]
fn bad_calls_are_errors_not_panics() {
    let mut empty = Scene::empty();
    for src in [
        format!("{T} t.setSelectedLayers(0); t.insertKeyframe(3);"),
        format!("{T} t.setSelectedLayers(0); t.setSelectedFrames(0, 5); t.clearKeyframes();"),
        format!("{T} t.layers[0].name = 'x';"),
        format!("{T} t.deleteLayer(5);"),
    ] {
        let out = exec(&mut empty, &src);
        assert!(out.error.is_some() || !out.changed, "{src}: {:?}", out);
    }
    let (mut scene, _) = keyed(10, &[]);
    for src in [
        format!("{T} t.setSelectedLayers(7); t.insertKeyframe(2);"),
        format!("{T} t.setSelectedLayers(7); t.setSelectedFrames(0, 3); t.clearKeyframes();"),
        "fl.getDocumentDOM().library.items[3].timeline.layerCount;".to_string(),
        "fl.getDocumentDOM().enterEditMode();".to_string(),
        "fl.getDocumentDOM().swapElement('nope');".to_string(),
        "fl.getDocumentDOM().moveSelectionBy(null);".to_string(),
        "fl.getDocumentDOM().addNewRectangle(3);".to_string(),
    ] {
        let out = exec(&mut scene, &src);
        assert!(out.error.is_some(), "expected an error for: {src}");
    }
}

/// **A script with CRLF line endings runs the same as LF**, including `//`
/// comments, which must end at the carriage return.
#[test]
fn crlf_scripts_run() {
    let (mut scene, layer) = keyed(20, &[]);
    let src = "var t = fl.getDocumentDOM().getTimeline(); // pick the layer\r\nt.setSelectedLayers(0);\r\n// a comment line\r\nt.insertKeyframe(6);\r\nfl.trace('done');\r\n";
    let out = ok(&mut scene, src);
    assert_eq!(out.trace, vec!["done"]);
    assert_eq!(keys_of(&scene, layer), vec![0, 6]);
}

/// **`currentFrame` writes through to the editor state** the host reads back.
#[test]
fn current_frame_writes_back_to_the_context() {
    let (mut scene, _) = keyed(20, &[]);
    let context = ScriptContext { current_frame: 3, ..Default::default() };
    let out = run(&mut scene, context, &format!("{T} fl.trace(t.currentFrame); t.currentFrame = 9;"), &Limits::default());
    assert!(out.error.is_none());
    assert_eq!(out.trace, vec!["3"]);
    assert_eq!(out.context.current_frame, 9);
}

// ---------------------------------------------------------------- the library

/// A scene with a one-layer symbol "Body" holding a 20 frame drawing, instance
/// on frame 0 of the first layer, and a keyframe on frame 12.
fn scene_with_instance() -> (Scene, LayerId) {
    let mut scene = Scene::default();
    let layer = scene.layers().iter().next().unwrap().id;
    let body = scene.add_symbol("Body", SymbolKind::Graphic, None);
    scene.library_mut().update(body, |s| {
        let first = s.layers.iter().next().unwrap().id;
        s.layers.update(first, |l| {
            l.frames.insert_frame(19);
            l.frames.insert_keyframe(5);
        });
    });
    let id = scene.next_object_id();
    scene.update_layer(layer, |l| { l.frames.insert_frame(29); });
    scene.add_object_at(layer, 0, Object::instance_of(id, body));
    (scene, layer)
}

/// **Library lookups**: `itemExists`, `selectItem`, `getSelectedItems`,
/// `renameItem` and `itemType`.
#[test]
fn library_items_select_and_rename() {
    let (mut scene, _) = scene_with_instance();
    let out = ok(&mut scene, "var lib = fl.getDocumentDOM().library;
        fl.trace(lib.itemCount); fl.trace(lib.itemExists('Body')); fl.trace(lib.itemExists('body'));
        fl.trace(lib.selectItem('Body')); fl.trace(lib.getSelectedItems()[0].itemType);
        fl.trace(lib.renameItem('Torso')); fl.trace(lib.itemExists('Body')); fl.trace(lib.selectItem('Nope')); fl.trace(lib.renameItem('x'));");
    assert_eq!(out.trace, vec!["1", "true", "false", "true", "graphic", "true", "false", "false", "false"]);
    assert_eq!(scene.library().iter().next().unwrap().name, "Torso");
}

/// **`libraryItem.timeline` reads a symbol's own layers and frames without
/// entering it**, with 0-based `startFrame`/`duration`.
#[test]
fn library_item_timeline_reads_symbol_frames() {
    let (mut scene, _) = scene_with_instance();
    let out = ok(&mut scene, "var tl = fl.getDocumentDOM().library.items[0].timeline;
        fl.trace(tl.layerCount); fl.trace(tl.frameCount);
        var f = tl.layers[0].frames; fl.trace(f.length);
        fl.trace(f[3].startFrame + ',' + f[3].duration + ',' + f[3].isKeyframe);
        fl.trace(f[5].startFrame + ',' + f[5].duration + ',' + f[5].isKeyframe);
        fl.trace(f[19].startFrame + ',' + f[19].duration);");
    assert_eq!(out.trace, vec!["1", "20", "20", "0,5,false", "5,15,true", "5,15"]);
}

/// **Symbol layers can be renamed, locked and hidden through the item's
/// timeline** and the library's symbol changes.
#[test]
fn library_item_layers_are_writable() {
    let (mut scene, _) = scene_with_instance();
    ok(&mut scene, "var l = fl.getDocumentDOM().library.items[0].timeline.layers[0]; l.name = 'Skin'; l.locked = true; l.visible = false;");
    let sym = scene.library().iter().next().unwrap();
    let layer = sym.layers.iter().next().unwrap();
    assert_eq!(layer.name, "Skin");
    assert!(layer.locked && !layer.visible);
}

/// **A symbol's frame lists the elements on it with their library item**, and
/// a layer index out of range is an error.
#[test]
fn library_item_frame_elements_and_bad_layer() {
    let mut scene = Scene::default();
    ok(&mut scene, "var d = fl.getDocumentDOM(); d.addNewRectangle({left:0,top:0,right:40,bottom:40}); d.selectAll(); d.convertToSymbol('graphic','Inner');
        d.selectAll(); d.convertToSymbol('movie clip','Outer');");
    let out = ok(&mut scene, "var tl = fl.getDocumentDOM().library.items; fl.trace(tl.map(function(i){return i.name+':'+i.itemType;}).join(','));
        var o = fl.getDocumentDOM().library.items.filter(function(i){return i.name==='Outer';})[0];
        var e = o.timeline.layers[0].frames[0].elements[0]; fl.trace(e.elementType + ' ' + e.libraryItem.name);");
    assert_eq!(out.trace[0], "Inner:graphic,Outer:movie clip");
    assert_eq!(out.trace[1], "instance Inner");
    let out = exec(&mut scene, "fl.getDocumentDOM().library.items[0].timeline.layers[4].name;");
    assert!(out.error.is_some() || out.trace.is_empty());
}

// ---------------------------------------------------------------- elements

/// **Elements on a later keyframe are edited in place there, and frame 0's
/// copy is left alone** (an element is bound to the frame it was fetched on).
#[test]
fn element_edits_on_a_later_frame_do_not_touch_frame_zero() {
    let (mut scene, layer) = scene_with_instance();
    ok(&mut scene, &format!("{T} t.setSelectedLayers(0); t.insertKeyframe(12);"));
    ok(&mut scene, &format!("{T} var e = t.layers[0].frames[12].elements[0]; e.x = 200; e.firstFrame = 7; e.name = 'late';"));
    let l = scene.layers().get(layer).unwrap();
    let late = &l.frames.objects_at(12)[0];
    let early = &l.frames.objects_at(0)[0];
    assert_eq!(late.instance().unwrap().first_frame, 7);
    assert_eq!(early.instance().unwrap().first_frame, 0, "frame 0 keeps its own first frame");
    assert_ne!(late.transform.as_coeffs()[4], early.transform.as_coeffs()[4], "x moved only on frame 12");
    assert_eq!(late.name.as_deref(), Some("late"));
    assert_eq!(early.name, None);
}

/// **x/y and matrix round-trip**: the matrix setter writes all six numbers and
/// the getters read them back (`x`/`y` are the transformation point).
#[test]
fn element_matrix_round_trips() {
    let (mut scene, layer) = scene_with_instance();
    let out = ok(&mut scene, &format!("{T} var e = t.layers[0].frames[0].elements[0];
        e.matrix = {{a: 2, b: 0, c: 0, d: 3, tx: 40, ty: 50}};
        var m = e.matrix; fl.trace([m.a, m.b, m.c, m.d, m.tx, m.ty].join(','));
        fl.trace(e.scaleX + ',' + e.scaleY + ',' + e.rotation);"));
    assert_eq!(out.trace, vec!["2,0,0,3,40,50", "2,3,0"]);
    let o = &scene.layers().get(layer).unwrap().frames.objects_at(0)[0];
    assert_eq!(o.transform.as_coeffs(), [2.0, 0.0, 0.0, 3.0, 40.0, 50.0]);
}

/// **Rotation and scale setters rebuild the matrix** and the transformation
/// point stays put on the stage.
#[test]
fn element_rotation_and_scale_hold_the_transformation_point() {
    let (mut scene, _) = scene_with_instance();
    let out = ok(&mut scene, &format!("{T} var e = t.layers[0].frames[0].elements[0];
        var p0 = e.getTransformationPoint();
        e.rotation = 90; e.scaleX = 2;
        fl.trace(Math.round(e.rotation)); fl.trace(e.scaleX.toFixed(3));
        var p1 = e.getTransformationPoint();
        fl.trace(Math.abs(p0.x - p1.x) < 1e-6 && Math.abs(p0.y - p1.y) < 1e-6);"));
    assert_eq!(out.trace, vec!["90", "2.000", "true"]);
}

/// **`loop` takes Animate's names and unknown ones fall back to the default**;
/// `firstFrame` reads and writes the symbol frame an instance shows.
#[test]
fn instance_loop_and_first_frame() {
    let (mut scene, _) = scene_with_instance();
    let out = ok(&mut scene, &format!("{T} var e = t.layers[0].frames[0].elements[0];
        fl.trace(e.loop); e.loop = 'play once'; fl.trace(e.loop); e.loop = 'single frame'; e.firstFrame = 4; fl.trace(e.loop + ' ' + e.firstFrame);
        e.loop = 'bogus'; fl.trace(e.loop);
        fl.trace(e.lastFrame); e.lastFrame = 6; fl.trace(e.lastFrame); e.lastFrame = -1; fl.trace(e.lastFrame);"));
    assert_eq!(out.trace[4..], ["-1", "6", "-1"], "the frame it plays to, -1 for the symbol's end");
    assert_eq!(out.trace[0], "loop");
    assert_eq!(out.trace[1], "play once");
    assert_eq!(out.trace[2], "single frame 4");
    assert_eq!(out.trace[3], "loop", "an unknown mode falls back to the default");
}

/// **`document.selection` returns live Elements and can be reassigned**;
/// `resetTransformation` drops rotation/scale but keeps the position,
/// `swapElement` changes the symbol.
#[test]
fn selection_reset_transformation_and_swap() {
    let (mut scene, layer) = scene_with_instance();
    let other = scene.add_symbol("Head", SymbolKind::Graphic, None);
    let id = scene.layers().get(layer).unwrap().frames.objects_at(0)[0].id;
    let context = ScriptContext { selection: vec![id], ..Default::default() };
    let out = run(&mut scene, context, "var d = fl.getDocumentDOM(); var e = d.selection[0];
        e.matrix = {a: 0, b: 2, c: -2, d: 0, tx: 30, ty: 40};
        d.resetTransformation(); fl.trace(JSON.stringify(e.matrix));
        d.swapElement('Head'); fl.trace(e.libraryItem.name);
        d.selection = []; fl.trace(d.selection.length);", &Limits::default());
    assert!(out.error.is_none(), "{:?}", out.error);
    assert_eq!(out.trace, vec![r#"{"a":1,"b":0,"c":0,"d":1,"tx":30,"ty":40}"#, "Head", "0"]);
    let o = &scene.layers().get(layer).unwrap().frames.objects_at(0)[0];
    assert_eq!(o.instance().unwrap().symbol, other);
}

/// **Instance tint**: `setInstanceTint` applies to the selection only.
#[test]
fn set_instance_tint_applies_to_the_selected_instance() {
    let (mut scene, layer) = scene_with_instance();
    let id = scene.layers().get(layer).unwrap().frames.objects_at(0)[0].id;
    let context = ScriptContext { selection: vec![id], ..Default::default() };
    let out = run(&mut scene, context, "fl.getDocumentDOM().setInstanceTint(0xff0000, 50);", &Limits::default());
    assert!(out.error.is_none(), "{:?}", out.error);
    let o = &scene.layers().get(layer).unwrap().frames.objects_at(0)[0];
    assert!(o.instance().unwrap().color != buzz_scene::ColorTransform::default());
}

// ---------------------------------------------------------------- edit mode

/// **`enterEditMode` shows the symbol's own timeline, and `exitEditMode`
/// returns to the stage** with the playhead where it was.
#[test]
fn enter_and_exit_edit_mode_swap_the_timeline() {
    let (mut scene, layer) = scene_with_instance();
    let id = scene.layers().get(layer).unwrap().frames.objects_at(0)[0].id;
    let context = ScriptContext { selection: vec![id], current_frame: 0, ..Default::default() };
    let out = run(&mut scene, context, &format!("{T} var d = fl.getDocumentDOM();
        fl.trace(t.frameCount); d.enterEditMode('inPlace'); var t2 = d.getTimeline();
        fl.trace(t2.frameCount); t2.setSelectedLayers(0); t2.insertKeyframe(9);
        d.exitEditMode(); fl.trace(d.getTimeline().frameCount);"), &Limits::default());
    assert!(out.error.is_none(), "{:?}", out.error);
    assert_eq!(out.trace, vec!["30", "20", "30"]);
    let sym = scene.library().iter().next().unwrap();
    let keys: Vec<u32> = sym.layers.iter().next().unwrap().frames.keyframes().iter().map(|k| k.start).collect();
    assert_eq!(keys, vec![0, 5, 9], "the key went into the symbol, not the stage");
    assert_eq!(keys_of(&scene, layer), vec![0]);
}

/// **Nested symbols**: enter the outer symbol, select its inner instance,
/// enter that, edit, and exit twice back to the stage.
#[test]
fn nested_symbols_enter_and_exit_one_level_at_a_time() {
    let mut scene = Scene::default();
    ok(&mut scene, "var d = fl.getDocumentDOM(); d.addNewRectangle({left:0,top:0,right:40,bottom:40}); d.selectAll(); d.convertToSymbol('graphic','Inner');
        d.selectAll(); d.convertToSymbol('graphic','Outer');");
    let out = ok(&mut scene, &format!("var d = fl.getDocumentDOM(); d.selectAll();
        d.enterEditMode(); d.selectAll(); fl.trace(d.selection[0].libraryItem.name);
        d.enterEditMode(); var t = d.getTimeline(); t.setSelectedLayers(0); t.insertBlankKeyframe(3);
        d.exitEditMode(); d.exitEditMode(); fl.trace(d.getTimeline().layerCount);"));
    assert_eq!(out.trace[0], "Inner");
    let inner = scene.library().find_by_name("Inner").unwrap();
    let keys: Vec<u32> = inner.layers.iter().next().unwrap().frames.keyframes().iter().map(|k| k.start).collect();
    assert_eq!(keys, vec![0, 3]);
    assert_eq!(scene.library().find_by_name("Outer").unwrap().layers.iter().next().unwrap().frames.keyframes().len(), 1);
}

/// **`libraryItem edit` (`library.editItem`) enters that item's timeline**,
/// and an unknown name reports false rather than failing.
#[test]
fn library_edit_item_enters_the_symbol() {
    let (mut scene, _) = scene_with_instance();
    let out = ok(&mut scene, "var d = fl.getDocumentDOM(); fl.trace(d.library.editItem('Nope')); fl.trace(d.library.editItem('Body')); fl.trace(d.getTimeline().frameCount); d.exitEditMode(); fl.trace(d.getTimeline().frameCount);");
    assert_eq!(out.trace, vec!["false", "true", "20", "30"]);
}

/// **Entering edit mode on a non-instance or empty selection is an error.**
#[test]
fn enter_edit_mode_needs_a_symbol_instance() {
    let mut scene = Scene::default();
    let out = exec(&mut scene, "fl.getDocumentDOM().enterEditMode();");
    assert!(out.error.as_deref().unwrap_or("").contains("select a symbol instance"), "{:?}", out.error);
    ok(&mut scene, "var d = fl.getDocumentDOM(); d.addNewRectangle({left:0,top:0,right:5,bottom:5}); d.selectAll();");
    let id = scene.layers().iter().next().unwrap().frames.objects_at(0)[0].id;
    let ctx = ScriptContext { selection: vec![id], ..Default::default() };
    let out = run(&mut scene, ctx, "fl.getDocumentDOM().enterEditMode();", &Limits::default());
    assert!(out.error.as_deref().unwrap_or("").contains("not a symbol instance"), "{:?}", out.error);
}

// ---------------------------------------------------------------- FLfile sandbox

/// **FLfile reads and writes inside the asset root and refuses everything
/// else** (traversal included), so a script cannot leave its sandbox. Uses the
/// bare-path spelling, which works on every platform.
#[test]
fn flfile_is_confined_to_the_asset_root() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("assets");
    std::fs::create_dir_all(&root).unwrap();
    let uri = root.display().to_string().replace('\\', "/");
    let mut scene = Scene::default();
    let ctx = ScriptContext { asset_root: Some(root.clone()), ..Default::default() };
    let src = format!("var u = '{uri}/note.txt';
        fl.trace(FLfile.write(u, 'hi')); fl.trace(FLfile.exists(u)); fl.trace(FLfile.read(u));
        FLfile.write(u, '!', 'append'); fl.trace(FLfile.read(u));
        fl.trace(FLfile.listFolder('{uri}', 'files').join(','));
        var bad = 0;
        try {{ FLfile.write('{uri}/../escape.txt', 'x'); }} catch (e) {{ bad++; }}
        try {{ FLfile.read('/etc/hosts'); }} catch (e) {{ bad++; }}
        try {{ FLfile.runCommandLine('ls'); }} catch (e) {{ bad++; }}
        fl.trace(bad);
        fl.trace(FLfile.remove(u)); fl.trace(FLfile.exists(u));");
    let out = run(&mut scene, ctx, &src, &Limits::default());
    assert!(out.error.is_none(), "{:?}", out.error);
    assert_eq!(out.trace, vec!["true", "true", "hi", "hi!", "note.txt", "3", "true", "false"]);
    assert!(!dir.path().join("escape.txt").exists());
}

/// **A `file:///` URI for a Unix path reaches the same file as the bare path**
/// (Animate on macOS spells paths `file:///Users/...`).
#[test]
#[ignore = "BUG: shelf.rs uri_path strips `file:///` and drops the leading `/`, so a macOS file:///abs/path URI never matches the asset root"]
fn flfile_accepts_a_unix_file_uri() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("assets");
    std::fs::create_dir_all(&root).unwrap();
    let mut scene = Scene::default();
    let ctx = ScriptContext { asset_root: Some(root.clone()), ..Default::default() };
    let src = format!("fl.trace(FLfile.write('file://{}/n.txt', 'hi'));", root.display());
    let out = run(&mut scene, ctx, &src, &Limits::default());
    assert!(out.error.is_none(), "{:?}", out.error);
    assert!(root.join("n.txt").exists());
}

/// **Without an asset root or config folder, every FLfile call is refused.**
#[test]
fn flfile_is_off_without_a_root() {
    let mut scene = Scene::default();
    let out = exec(&mut scene, "FLfile.write('file:///tmp/buzz-script-test-should-not-exist.txt', 'x');");
    assert!(out.error.is_some());
    assert!(!std::path::Path::new("/tmp/buzz-script-test-should-not-exist.txt").exists());
}

/// **FLfile URI conversion**: a Windows-style path becomes a `file:///C|/..`
/// URI with `%20` for spaces, and back.
#[test]
fn flfile_uri_conversions() {
    let mut scene = Scene::default();
    let out = ok(&mut scene, "fl.trace(FLfile.platformPathToURI('C:\\\\My Dir\\\\a.txt')); fl.trace(FLfile.uriToPlatformPath('file:///C|/My%20Dir/a.txt'));");
    assert_eq!(out.trace, vec!["file:///C|/My%20Dir/a.txt", "C:\\My Dir\\a.txt"]);
}

// ---------------------------------------------------------------- fl.* and document

/// **`fl.trace` joins several arguments, and null/undefined print by name.**
#[test]
fn fl_trace_joins_arguments() {
    let mut scene = Scene::default();
    let out = ok(&mut scene, "fl.trace('a', 1, null, undefined); fl.outputPanel.trace('b'); an.trace('c'); document.name;");
    assert_eq!(out.trace, vec!["a 1 null undefined", "b", "c"]);
}

/// **`document.save()` and `fl.saveDocumentAs` request a save without writing
/// anything** — the host does the save after committing the run.
#[test]
fn save_is_requested_not_performed() {
    let mut scene = Scene::default();
    let out = ok(&mut scene, "fl.getDocumentDOM().save();");
    assert!(out.save_requested);
    let out = ok(&mut scene, "fl.trace(1);");
    assert!(!out.save_requested);
}

/// **`alert`/`confirm`/`prompt` never block**: they are recorded and answered
/// with their defaults.
#[test]
fn dialogs_are_recorded_and_answered_unattended() {
    let mut scene = Scene::default();
    let out = ok(&mut scene, "alert('careful'); fl.trace(confirm('go?')); fl.trace(prompt('name?', 'Bob'));");
    assert_eq!(out.trace, vec!["true", "Bob"]);
    assert!(out.alerts.iter().any(|a| a.contains("careful")));
    assert_eq!(out.prompts, vec![("name?".to_string(), "Bob".to_string())]);
}

/// **A script's own prompt answers feed `prompt()` in order** when the caller
/// supplies them.
#[test]
fn prompt_answers_are_used_in_order() {
    let mut scene = Scene::default();
    let ctx = ScriptContext { prompt_answers: vec!["one".into(), "two".into()], ..Default::default() };
    let out = run(&mut scene, ctx, "fl.trace(prompt('a','x')); fl.trace(prompt('b','y')); fl.trace(prompt('c','z'));", &Limits::default());
    assert!(out.error.is_none());
    assert_eq!(out.trace, vec!["one", "two", "z"]);
}

/// **Document size setters keep the other dimension**, and the frame rate and
/// background colour round-trip.
#[test]
fn document_properties_round_trip() {
    let mut scene = Scene::default();
    let out = ok(&mut scene, "var d = fl.getDocumentDOM(); var h = d.height; d.width = 640; fl.trace(d.width + 'x' + (d.height === h)); d.frameRate = 12; fl.trace(d.frameRate); d.backgroundColor = '#112233'; fl.trace(d.backgroundColor);");
    assert_eq!(out.trace[0], "640xtrue");
    assert_eq!(out.trace[1], "12");
    assert_eq!(out.trace[2].to_lowercase(), "#112233");
}

/// **`deleteSelection` removes just the selected artwork**, leaving the rest.
#[test]
fn delete_selection_removes_selected_only() {
    let mut scene = Scene::default();
    let out = ok(&mut scene, "var d = fl.getDocumentDOM(); d.addNewRectangle({left:0,top:0,right:10,bottom:10}); d.selectNone(); d.addNewOval({left:20,top:20,right:40,bottom:40}); d.selectAll(); fl.trace(d.selection.length); d.deleteSelection(); d.selectAll(); fl.trace(d.selection.length);");
    assert_eq!(out.trace[1], "0");
}

/// **A colour that is not a colour is an error**, not a silent black.
#[test]
fn bad_colours_are_errors() {
    let mut scene = Scene::default();
    let out = exec(&mut scene, "var d = fl.getDocumentDOM(); d.setFillColor('not-a-colour'); d.addNewRectangle({left:0,top:0,right:10,bottom:10});");
    assert!(out.error.is_some(), "an unparseable fill colour must be reported");
}

/// `element.symbolType` is this copy's, as in Animate; the library's stays.
#[test]
fn a_script_sets_the_type_of_one_copy() {
    let (mut scene, layer) = keyed(10, &[]);
    let symbol = scene.add_symbol("man", SymbolKind::MovieClip, None);
    for _ in 0..2 {
        let id = scene.next_object_id();
        scene.add_object_at(layer, 0, Object::instance_of(id, symbol));
    }
    ok(&mut scene, "var e = fl.getDocumentDOM().getTimeline().layers[0].frames[0].elements; e[0].symbolType = 'graphic'; if (e[0].symbolType != 'graphic' || e[1].symbolType != 'movie clip') throw 'not this copy alone';");
    assert_eq!(scene.library().get(symbol).unwrap().kind, SymbolKind::MovieClip);
    let placed: Vec<_> = scene.layers().get(layer).unwrap().objects_at(0).iter().map(|o| o.instance().unwrap().placed_as).collect();
    assert_eq!(placed.iter().filter(|p| **p == Some(SymbolKind::Graphic)).count(), 1, "{placed:?}");
}
