//! **The timeline commands do what Animate's do.** `tests/animate/frames.json`
//! is what Adobe Animate 2023 answered (2026-12-24) to `frames.jsfl`: a layer
//! with keyframes on frames 0, 10 and 20, a selection, one command, and what
//! every frame shows afterwards (`*` a keyframe, `_` blank, `~` tweened; the
//! number is where the square on it stands). The same selections are made here
//! and the same menu commands pressed.

use super::*;
use buzz_scene::{LayerId, Object, ShapeData};

/// Animate's answers: the frames alone, without the selection noted after them.
fn answers() -> serde_json::Map<String, serde_json::Value> {
    serde_json::from_str(include_str!("../../tests/animate/frames.json")).expect("Animate's answers")
}

fn stage() -> (App, LayerId) {
    let mut scene = buzz_scene::Scene::default();
    let layer = scene.layers().iter().next().unwrap().id;
    let ids: Vec<_> = (0..3).map(|_| scene.next_object_id()).collect();
    scene.update_layer(layer, |l| {
        l.frames.insert_frame(30);
        for (i, id) in ids.into_iter().enumerate() {
            let (at, x) = (i as u32 * 10, i as f64 * 100.0);
            l.frames.insert_blank_keyframe(at);
            let square = buzz_geom::Shape::to_path(&buzz_geom::Rect::new(x, 0.0, x + 10.0, 10.0), 1e-9);
            l.frames.set_objects(at, vec![Arc::new(Object::shape(id, ShapeData::filled(square, Color::BLACK)))]);
        }
    });
    let mut app = App::new(GpuPreference::Automatic).with_document(Document::new(scene));
    app.editor.workspace = buzz_ui::Workspace::default();
    (app, layer)
}

fn dump(app: &App, layer: LayerId) -> String {
    let l = app.editor.scene().layers().get(layer).unwrap();
    (0..l.frames.length())
        .map(|f| {
            let k = l.frames.keyframes().iter().rev().find(|k| k.start <= f).unwrap();
            let what = match k.objects.first() {
                None => "_".to_string(),
                Some(o) => format!("{}{}", (o.bounds().x0 / 10.0).round() as i64 * 10, if k.objects.len() > 1 { format!("x{}", k.objects.len()) } else { String::new() }),
            };
            let tween = if k.tween.kind != buzz_scene::TweenKind::None { "~m" } else { "" };
            format!("{}{what}{tween}", if k.start == f { "*" } else { "" })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The app's answer to one question of the table.
fn answer(op: &str, first: u32, last: u32) -> Option<String> {
    let (mut app, layer) = stage();
    let select = |app: &mut App, a: u32, b: u32| {
        app.editor.set_frame(a);
        app.editor.selection.set_active_layer(Some(layer));
        app.editor.selection.set_timeline(buzz_ui::TimelineSelection::new([layer], a, b, layer, a));
    };
    select(&mut app, first, last);
    match op {
        "insertFrames" => app.dispatch(Command::InsertFrame),
        "removeFrames" => app.dispatch(Command::RemoveFrame),
        "convertToKeyframes" => app.dispatch(Command::InsertKeyframe),
        "convertToBlankKeyframes" => app.dispatch(Command::InsertBlankKeyframe),
        "clearKeyframes" => app.dispatch(Command::ClearKeyframe),
        "clearFrames" => app.dispatch(Command::ClearFrames),
        "reverseFrames" => app.dispatch(Command::ReverseFrames),
        "cutFrames" => app.dispatch(Command::CutFrames),
        "classicTween" => app.dispatch(Command::CreateClassicTween),
        "copyPasteAt25" | "copyPasteAt3" | "copyPasteOver3to8" => {
            app.dispatch(Command::CopyFrames);
            match op {
                "copyPasteAt25" => select(&mut app, 25, 25),
                "copyPasteAt3" => select(&mut app, 3, 3),
                // `setSelectedFrames(3, 8)`: Animate's end is the frame after.
                _ => select(&mut app, 3, 7),
            }
            app.dispatch(Command::PasteFrames);
        }
        _ => return None,
    }
    Some(dump(&app, layer))
}

/// Where BuzzAnimate differs on purpose, because the user asked for it.
///
/// - **Paste Frames** stays on the frames picked and adds no keyframe after
///   them (user 2026-12-18); Animate pushes the later frames along to make
///   room, which slides the picture off the dialogue, and closes the range
///   with a keyframe.
/// - **Clear Keyframe** on one frame with no keyframe of its own clears the
///   drawing it is part of ("clear keyframe is not working").
fn differs_on_purpose(question: &str) -> bool {
    question.starts_with("copyPaste") || question == "clearKeyframes 29-29"
}

#[test]
fn the_timeline_commands_match_animate_2023() {
    let mut wrong = Vec::new();
    let mut asked = 0;
    for (question, want) in answers() {
        let Some((op, range)) = question.split_once(' ') else { continue };
        let (a, b) = range.split_once('-').unwrap();
        let Some(got) = answer(op, a.parse().unwrap(), b.parse().unwrap()) else { continue };
        asked += 1;
        let mut want = want.as_str().unwrap().split(" | ").next().unwrap().to_string();
        // Asked of a layer one frame shorter (the question before it left one).
        if question == "removeFrames 29-29" {
            want.push_str(" 200");
        }
        if got != want && !differs_on_purpose(&question) {
            wrong.push(format!("{question}\n   Animate: {want}\n   here:    {got}"));
        }
    }
    assert!(asked >= 70, "only {asked} asked");
    assert!(wrong.is_empty(), "{} of {asked} differ from Animate:\n{}", wrong.len(), wrong.join("\n"));
}

/// The very scripts Animate ran, run here, answer for answer: the user's own
/// commands are written with these calls. Each file is the script and what
/// Animate 2023 wrote.
#[test]
fn scripts_moving_frames_get_animates_answers() {
    let asked = [
        ("frames", include_str!("../../tests/animate/frames.jsfl"), include_str!("../../tests/animate/frames.json")),
        ("edge", include_str!("../../tests/animate/edge.jsfl"), include_str!("../../tests/animate/edge.json")),
        ("args", include_str!("../../tests/animate/args.jsfl"), include_str!("../../tests/animate/args.json")),
        ("layers", include_str!("../../tests/animate/layers.jsfl"), include_str!("../../tests/animate/layers.json")),
    ];
    // Lists of what Animate has; a layer with no frames at all, which a
    // layer here never is; an array for setSelectedLayers, which Animate 2023
    // refuses and is taken here. The rest show the same frames: what a blank
    // stretch is cut into, a tween flag on a blank keyframe, a classic tween
    // between two raw drawings (Animate makes symbols of them), a question
    // that never pasted there, and which row or frame is picked after a call
    // no script reads back.
    let leave = [
        "methods", "has", "removeFrames all", "clearFrames blank span", "tween, F7 in the middle", "tween, F6 in the middle",
        "tween, clearFrames middle", "paste overwrite", "paste past end", "2 layers: addNewLayer selection",
        "2 layers: setFrameProperty range", "2 layers: setSelectedFrames not replacing",
        // On purpose: a frame named that is a keyframe already is left as it is.
        "insertKeyframe(4) on key",
    ];
    let mut wrong = Vec::new();
    let mut asked_n = 0;
    for (file, source, answers) in asked {
        let got = run_here(file, source);
        let answers: serde_json::Map<String, serde_json::Value> = serde_json::from_str(answers).unwrap();
        for (question, want) in &answers {
            let want = want.as_str().unwrap();
            if leave.contains(&question.as_str()) || want.starts_with("ERR") {
                continue;
            }
            asked_n += 1;
            let got = got.get(question).and_then(|v| v.as_str()).unwrap_or("(no answer)");
            if got != want {
                wrong.push(format!("{file}: {question}\n   Animate: {want}\n   here:    {got}"));
            }
        }
    }
    assert!(asked_n > 150, "only {asked_n} asked");
    assert!(wrong.is_empty(), "{} of {asked_n} differ from Animate:\n{}", wrong.len(), wrong.join("\n"));
}

/// Run one of Animate's question scripts here, and read what it wrote.
fn run_here(file: &str, source: &str) -> serde_json::Map<String, serde_json::Value> {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.json");
    let uri = format!("file:///{}", out.display().to_string().replace('\\', "/"));
    let i = source.find("var OUT=").unwrap();
    let j = i + source[i..].find(';').unwrap();
    let source = format!("{}var OUT=\"{uri}\"{}", &source[..i], &source[j..]).replace("fl.createDocument(\"timeline\")", "fl.getDocumentDOM()");
    let mut scene = buzz_scene::Scene::default();
    // Animate's own new document.
    scene.stage_mut().size.width = 550.0;
    scene.stage_mut().size.height = 400.0;
    let ctx = buzz_script::ScriptContext { hooks: crate::jsfl_hooks::hooks(None), asset_root: Some(dir.path().to_path_buf()), ..Default::default() };
    let run = buzz_script::run(&mut scene, ctx, &source, &buzz_script::Limits::default());
    assert!(run.error.is_none(), "{file}: {:?}", run.error);
    serde_json::from_str(&std::fs::read_to_string(&out).expect("the script wrote its answers")).unwrap()
}

/// **F6 and F7 one after another, as they are pressed**: each lands where the
/// playhead is, whether a frame was picked in the timeline or not, and a
/// press after moving the playhead lands there and nowhere else.
#[test]
fn f6_pressed_again_and_after_moving_lands_on_the_playhead() {
    for picked in [true, false] {
        let (mut app, layer) = stage();
        app.editor.selection.set_active_layer(Some(layer));
        app.editor.set_frame(5);
        if picked {
            app.editor.selection.set_timeline(buzz_ui::TimelineSelection::cell(layer, 5));
        }
        let keys = |app: &App| app.editor.scene().layers().get(layer).unwrap().frames.keyframes().iter().map(|k| k.start).collect::<Vec<_>>();
        for _ in 0..3 {
            app.dispatch(Command::InsertKeyframe);
        }
        assert_eq!(keys(&app), vec![0, 5, 6, 7, 10, 20], "picked: {picked}");
        assert_eq!(app.editor.current_frame, 7, "the playhead goes along (picked: {picked})");
        // The arrow keys, then F7.
        for _ in 0..6 {
            app.dispatch(Command::NextFrame);
        }
        app.dispatch(Command::InsertBlankKeyframe);
        assert_eq!(keys(&app), vec![0, 5, 6, 7, 10, 13, 20], "after moving to frame 13 (picked: {picked})");
        assert_eq!(app.editor.current_frame, 13);
        for left in [vec![0, 5, 6, 7, 10, 20], vec![0, 5, 6, 10, 20], vec![0, 5, 10, 20], vec![0, 10, 20]] {
            app.dispatch(Command::Undo);
            assert_eq!(keys(&app), left, "each press is its own step (picked: {picked})");
        }
    }
}

// -- objects -----------------------------------------------------------------

/// `(name, matrix, box)` of each object on every layer, front layer first, as
/// `objects.json` writes them.
type Placed = Vec<(String, [f64; 6], [f64; 4])>;

fn animates(answer: &str) -> Placed {
    let mut out = Vec::new();
    for part in answer.split(" | ").next().unwrap().split(" // ").flat_map(|l| l.split(" ; ")) {
        if part.contains("-107374182") {
            continue; // the empty shape it leaves behind an ungrouped group
        }
        let name = part.split("instance:").nth(1).and_then(|s| s.split(' ').next()).unwrap_or("").to_string();
        let nums = |s: &str| s.split(',').map(|n| n.trim().parse::<f64>().unwrap()).collect::<Vec<_>>();
        let m = nums(part.split('[').nth(1).unwrap().split(']').next().unwrap());
        let b = nums(part.split("box ").nth(1).unwrap().split(" pivot").next().unwrap());
        out.push((name, m.try_into().unwrap(), b.try_into().unwrap()));
    }
    out
}

/// Three symbols as the questions had them: a 40x20 at 100,100; b 30x30 at
/// 200,150; c 20x60 at 300,90, registered at their top left corners.
fn stage_of(names: &[&str]) -> App {
    let mut scene = buzz_scene::Scene::default();
    scene.stage_mut().size.width = 550.0;
    scene.stage_mut().size.height = 400.0;
    let layer = scene.layers().iter().next().unwrap().id;
    let mut ids = Vec::new();
    for (name, x, y, w, h) in [("a", 100.0, 100.0, 40.0, 20.0), ("b", 200.0, 150.0, 30.0, 30.0), ("c", 300.0, 90.0, 20.0, 60.0)] {
        if !names.contains(&name) {
            continue;
        }
        let symbol = scene.add_symbol(name, buzz_scene::SymbolKind::Graphic, None);
        let shape = scene.next_object_id();
        let art = Object::shape(shape, ShapeData::filled(buzz_geom::Shape::to_path(&buzz_geom::Rect::new(0.0, 0.0, w, h), 1e-9), Color::BLACK));
        scene.library_mut().update(symbol, |s| {
            let first = s.layers.iter().next().unwrap().id;
            s.layers.update(first, |l| {
                l.frames.set_objects(0, vec![Arc::new(art)]);
            });
        });
        let id = scene.next_object_id();
        let mut o = Object::instance_of(id, symbol).with_transform(buzz_geom::Affine::translate((x, y)));
        o.name = Some(name.to_string());
        scene.add_object_at(layer, 0, o);
        ids.push(id);
    }
    let mut app = App::new(GpuPreference::Automatic).with_document(Document::new(scene));
    app.editor.workspace = buzz_ui::Workspace::default();
    app.editor.selection.set(ids);
    app
}

fn placed(app: &App) -> Placed {
    let scene = app.editor.scene();
    let mut out = Vec::new();
    for l in scene.layers().iter() {
        for o in l.objects_at(0) {
            let b = scene.resolved_bounds(o);
            out.push((o.name.clone().unwrap_or_default(), o.transform.as_coeffs(), [b.x0, b.y0, b.x1, b.y1]));
        }
    }
    out
}

fn pick(app: &mut App, names: &[&str]) {
    let ids: Vec<_> = app.editor.scene().layers().iter().flat_map(|l| l.objects_at(0).iter()).filter(|o| o.name.as_deref().is_some_and(|n| names.contains(&n))).map(|o| o.id).collect();
    app.editor.selection.set(ids);
}

/// **The object commands put things where Animate's do**: the matrix and the
/// box of every object, to a tenth of a pixel, and their order. (Distribute
/// to Layers stacks the objects on one spot instead, as the user asked on
/// 2026-11-22.)
#[test]
fn the_object_commands_match_animate_2023() {
    use buzz_ui::align::{Align, Distribute, MatchSize};
    let answers: serde_json::Map<String, serde_json::Value> = serde_json::from_str(include_str!("../../tests/animate/objects.json")).unwrap();
    let (one, two, three): (&[&str], &[&str], &[&str]) = (&["a"], &["a", "b"], &["a", "b", "c"]);
    let align = |op, to_stage| Command::Align { op, to_stage };
    // What is on the stage, what is picked, what is pressed, whose answer.
    let mut asked: Vec<(&str, &[&str], &[&str], Vec<Command>)> = vec![
        ("rotate 90", one, one, vec![Command::RotateClockwise]),
        ("rotate two 90", two, two, vec![Command::RotateClockwise]),
        ("scale -1 1", one, one, vec![Command::FlipHorizontal]),
        ("scale two -1 1", two, two, vec![Command::FlipHorizontal]),
        ("group ungroup", two, two, vec![Command::GroupSelection, Command::UngroupSelection]),
        ("group rotate ungroup", two, two, vec![Command::GroupSelection, Command::RotateClockwise, Command::UngroupSelection]),
        ("arrange b back", three, &["b"], vec![Command::SendToBack]),
        ("arrange b front", three, &["b"], vec![Command::BringToFront]),
        ("arrange a+b front", three, two, vec![Command::BringToFront]),
        ("arrange a+c forward", three, &["a", "c"], vec![Command::SendBackward]),
        ("distribute horizontal center", three, three, vec![Command::Distribute(Distribute::HorizontalCentres)]),
        ("distribute vertical center", three, three, vec![Command::Distribute(Distribute::VerticalCentres)]),
        ("space horizontal", three, three, vec![Command::Distribute(Distribute::HorizontalSpacing)]),
        ("space vertical", three, three, vec![Command::Distribute(Distribute::VerticalSpacing)]),
        ("match width", three, three, vec![Command::MatchSize(MatchSize::Width)]),
        ("match height", three, three, vec![Command::MatchSize(MatchSize::Height)]),
    ];
    for (name, op) in [
        ("left", Align::LeftEdges),
        ("right", Align::RightEdges),
        ("top", Align::TopEdges),
        ("bottom", Align::BottomEdges),
        ("vertical center", Align::VerticalCentres),
        ("horizontal center", Align::HorizontalCentres),
    ] {
        asked.push((Box::leak(format!("align {name}").into_boxed_str()), three, three, vec![align(op, false)]));
        asked.push((Box::leak(format!("align stage {name}").into_boxed_str()), three, three, vec![align(op, true)]));
    }
    let mut wrong = Vec::new();
    for (question, there, picked, press) in &asked {
        let mut app = stage_of(there);
        pick(&mut app, picked);
        for command in press {
            app.dispatch(*command);
        }
        let want = animates(answers[*question].as_str().unwrap());
        let got = placed(&app);
        let near = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.1);
        // Animate's one-object questions left it unnamed.
        let same = want.len() == got.len() && want.iter().zip(&got).all(|(w, g)| (w.0.is_empty() || w.0 == g.0) && near(&w.1, &g.1) && near(&w.2, &g.2));
        if !same {
            wrong.push(format!("{question}\n   Animate: {want:?}\n   here:    {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} of {} differ from Animate:\n{}", wrong.len(), asked.len(), wrong.join("\n"));
}

/// Drag with a tool, in document points.
fn drag_tool(app: &mut App, tool: buzz_ui::ToolId, from: Point, to: Point) {
    let e = &mut app.editor;
    e.camera.viewport = Size::new(1600.0, 900.0);
    e.camera.set_zoom_percent(100.0);
    e.camera.center = Point::new(275.0, 200.0);
    e.set_tool(tool);
    let m = crate::tools::Mods::default();
    let (a, b) = (e.camera.doc_to_screen(from), e.camera.doc_to_screen(to));
    e.pointer_down_at(a, m, Some(0.0), Some(1.0));
    for i in 1..=10 {
        e.pointer_move_at(a + (b - a) * (i as f64 / 10.0), m, Some(i as f64 / 10.0), Some(1.0));
    }
    e.pointer_up_at(b, Some(1.1), Some(1.0));
}

fn order(app: &App) -> Vec<String> {
    let l = app.editor.scene().layers().iter().next().unwrap().clone();
    l.objects_at(0)
        .iter()
        .map(|o| match &o.kind {
            buzz_scene::ObjectKind::Shape(_) => "shape".to_string(),
            buzz_scene::ObjectKind::Group(g) => format!("group({})", g.iter().map(|c| c.name.clone().unwrap_or_default()).collect::<Vec<_>>().join("")),
            _ => o.name.clone().unwrap_or_default(),
        })
        .collect()
}

/// **What is in front of what**, as Animate has it: a group stands where its
/// front member stood, and broken apart its members keep their order. (Raw
/// artwork drawn on a layer goes behind the symbols on it in Animate, and in
/// front of them here.)
#[test]
fn artwork_and_groups_stack_as_in_animate() {
    let mut app = stage_of(&["a", "b", "c"]);
    pick(&mut app, &["a", "c"]);
    app.dispatch(Command::GroupSelection);
    assert_eq!(order(&app), vec!["b", "group(ac)"]);
    app.dispatch(Command::BreakApart);
    assert_eq!(order(&app), vec!["b", "a", "c"]);

    let mut app = stage_of(&["a", "b", "c"]);
    pick(&mut app, &["b"]);
    app.dispatch(Command::Delete);
    assert_eq!(order(&app), vec!["a", "c"]);
}

/// **Merge drawing**: a square drawn half over another in another colour cuts
/// it, in the same colour joins it; dragged away with the arrow, the piece
/// leaves the hole behind or takes the whole.
#[test]
fn overlapping_drawings_cut_and_join_as_in_animate() {
    let inks = |app: &App| app.editor.scene().layers().iter().next().unwrap().objects_at(0).iter().map(|o| o.bounds()).collect::<Vec<_>>();
    for (same, name) in [(false, "another colour"), (true, "the same colour")] {
        let mut app = stage_of(&[]);
        app.editor.style.drawing_mode = buzz_ui::DrawingMode::MergeShape;
        app.editor.style.stroke_enabled = false;
        app.editor.style.fill_enabled = true;
        app.editor.style.fill_color = Color::from_rgb8(0, 0, 255);
        drag_tool(&mut app, buzz_ui::ToolId::Rectangle, Point::new(100.0, 100.0), Point::new(200.0, 200.0));
        if !same {
            app.editor.style.fill_color = Color::from_rgb8(255, 0, 0);
        }
        drag_tool(&mut app, buzz_ui::ToolId::Rectangle, Point::new(150.0, 150.0), Point::new(250.0, 250.0));
        app.editor.selection.clear();
        drag_tool(&mut app, buzz_ui::ToolId::Selection, Point::new(220.0, 220.0), Point::new(420.0, 220.0));
        let boxes = inks(&app);
        let right = boxes.iter().filter(|b| (b.x1 - 450.0).abs() < 1.0).count();
        assert_eq!(right, 1, "{name}: the piece dragged went 200 along: {boxes:?}");
        if same {
            assert_eq!(boxes.len(), 1, "{name}: one drawing, moved whole: {boxes:?}");
            assert!((boxes[0].x0 - 300.0).abs() < 1.0, "{boxes:?}");
        } else {
            assert_eq!(boxes.len(), 2, "{name}: the first square stays, with a bite out of it: {boxes:?}");
            assert!(boxes.iter().any(|b| (b.x0 - 100.0).abs() < 1.0 && (b.x1 - 200.0).abs() < 1.0), "{boxes:?}");
        }
    }
}
