//! **Every command on a real film** (user 2026-12-24: the app must be stable
//! for the release). The menu walk in `app.rs` runs each command on a small
//! made-up page; this runs each on a film named by `BUZZ_SWEEP`, in the four
//! places a person works — on the stage, inside a character, inside its head,
//! and with frames selected on several layers — and writes down what it did:
//! how long it took, whether undo puts everything back, and which layers and
//! frames it changed away from the selection.
//!
//! `BUZZ_SWEEP=film.buzz|stage layer|frame|report.tsv`, and `BUZZ_SWEEP_PART=i/n`
//! to run a share of the commands. The film is only read.

use super::*;
use buzz_scene::{Layer, LayerId, LayerStack, Object, ObjectKind, Scene};
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

type Hasher64 = std::collections::hash_map::DefaultHasher;

/// `start`: the keyframe it stands on, so that a playing graphic counts by the
/// frame it shows and splitting its span is no change.
fn hash_object(o: &Object, start: u32, h: &mut Hasher64) {
    o.id.0.hash(h);
    for c in o.transform.as_coeffs() {
        ((c * 1000.0).round() as i64).hash(h);
    }
    (o.visible, o.locked, o.filters.len(), o.modifiers.len()).hash(h);
    match &o.kind {
        ObjectKind::Instance(i) => {
            let phase = match i.loop_mode {
                buzz_scene::LoopMode::SingleFrame => i.first_frame as i64,
                _ => i.first_frame as i64 - start as i64,
            };
            (1u8, i.symbol.0, phase, format!("{:?}", i.loop_mode)).hash(h);
        }
        ObjectKind::Group(children) => {
            2u8.hash(h);
            for c in children {
                hash_object(c, start, h);
            }
        }
        ObjectKind::Shape(_) => {
            3u8.hash(h);
            let b = o.bounds();
            for v in [b.x0, b.y0, b.x1, b.y1] {
                ((v * 100.0).round() as i64).hash(h);
            }
        }
        other => format!("{other:?}").len().hash(h),
    }
}

/// What each layer shows on each keyframe: `(start, hash)` in order, and the
/// layer's own settings.
struct Sig {
    layers: BTreeMap<u64, (String, u64, u32, Vec<(u32, u64)>)>,
}

fn layer_sig(l: &Layer) -> (String, u64, u32, Vec<(u32, u64)>) {
    let mut h = Hasher64::new();
    (l.visible, l.locked, l.outline, l.name.as_str(), format!("{:?}", l.follows)).hash(&mut h);
    let keys = l
        .frames
        .keyframes()
        .iter()
        .map(|k| {
            let mut h = Hasher64::new();
            for o in k.objects.iter() {
                hash_object(o, k.start, &mut h);
            }
            (format!("{:?}", k.tween), &k.label, k.sound.is_some()).hash(&mut h);
            (k.start, h.finish())
        })
        .collect();
    (l.name.clone(), h.finish(), l.frames.length(), keys)
}

fn sig(stack: &LayerStack) -> Sig {
    Sig { layers: stack.iter().map(|l| (l.id.0, layer_sig(l))).collect() }
}

/// The whole film in one number: the stage, every symbol, camera, lights.
fn whole(scene: &Scene) -> u64 {
    let mut h = Hasher64::new();
    for l in scene.stage_layers().iter() {
        (l.id.0, layer_sig(l)).hash(&mut h);
    }
    for s in scene.library().iter() {
        (s.id.0, s.name.as_str()).hash(&mut h);
        for l in s.layers.iter() {
            (l.id.0, layer_sig(l)).hash(&mut h);
        }
    }
    format!("{:?}", scene.camera().keys()).hash(&mut h);
    format!("{:?}", scene.lights()).hash(&mut h);
    h.finish()
}

fn shown(keys: &[(u32, u64)], f: u32) -> Option<u64> {
    keys.iter().rev().find(|k| k.0 <= f).map(|k| k.1)
}

/// Layers changed, and how many frames look different inside and outside
/// `range` (a frame counts once per layer).
fn changes(a: &Sig, b: &Sig, picked: &[LayerId], range: (u32, u32)) -> String {
    let mut out = Vec::new();
    for (id, now) in &b.layers {
        let Some(was) = a.layers.get(id) else {
            out.push(format!("+{}", now.0));
            continue;
        };
        if was == now {
            continue;
        }
        let len = was.2.max(now.2);
        let (mut inside, mut outside, mut first_out) = (0, 0, None);
        for f in 0..len {
            let gone = |s: &(String, u64, u32, Vec<(u32, u64)>)| if f < s.2 { shown(&s.3, f) } else { None };
            if gone(was) != gone(now) {
                if (range.0..=range.1).contains(&f) {
                    inside += 1;
                } else {
                    outside += 1;
                    first_out.get_or_insert(f);
                }
            }
        }
        let mark = if picked.contains(&LayerId(*id)) { "" } else { "OTHER:" };
        let keys = now.3.len() as i64 - was.3.len() as i64;
        let set = if was.1 != now.1 { " set" } else { "" };
        let cut = if was.2 != now.2 { format!(" len{:+}", now.2 as i64 - was.2 as i64) } else { String::new() };
        let away = first_out.map(|f| format!(" OUT{outside}@{f}")).unwrap_or_default();
        out.push(format!("{mark}{}[k{keys:+} in{inside}{away}{cut}{set}]", now.0));
    }
    for (id, was) in &a.layers {
        if !b.layers.contains_key(id) {
            out.push(format!("-{}", was.0));
        }
    }
    let n = out.len();
    let mut text = out.into_iter().take(7).collect::<Vec<_>>().join(" ");
    if n > 7 {
        text.push_str(&format!(" …{n} layers"));
    }
    text
}

/// Reaches the network, a paid service, another program or a long GPU job.
fn skipped(command: &Command) -> bool {
    let name = format!("{command:?}");
    name.starts_with("Ai") || name.starts_with("Export") || name.starts_with("Voice") || name.starts_with("Storyboard")
        || ["Quit", "Produce", "NewEpisode", "Story", "Casting", "SymbolToAsset", "SaveWorkspace", "Trace", "RunScript"].iter().any(|s| name.starts_with(s))
        || super::every_menu_command_tests::REACHES_OUTSIDE.contains(command)
}

const PLACES: [&str; 4] = ["stage", "character", "head", "frames"];

/// The editor standing in one of [`PLACES`]; the layers and frames picked.
fn stand(base: &Scene, place: &str, layer: &str, frame: u32) -> Option<(Editor, Vec<LayerId>, (u32, u32))> {
    let mut editor = Editor::new(buzz_doc::Document::new(base.clone()));
    // As a new user has it, whatever the command before switched.
    editor.workspace = buzz_ui::Workspace::default();
    // Auto-keyframe off, as Animate has it (and the user works), unless asked.
    let auto = std::env::var("BUZZ_SWEEP_AUTOKEY").is_ok();
    editor.workspace.protect_keyframes = auto;
    editor.workspace.auto_keyframe = auto;
    editor.auto_keyframe = auto;
    editor.auto_keyframe_before_protect = None;
    editor.sync_protect_keyframes();
    editor.set_frame(frame);
    let (on, who) = editor
        .scene()
        .layers()
        .iter()
        .filter(|l| l.name == layer || layer == "*")
        .find_map(|l| l.objects_at(frame).iter().find(|o| o.instance().is_some()).map(|o| (l.id, o.id)))?;
    editor.selection.set([who]);
    editor.selection.set_active_layer(Some(on));
    let named = |e: &Editor, name: &str| {
        let f = e.current_frame;
        e.scene().layers().iter().filter(|l| l.name == name).find_map(|l| l.objects_at(f).iter().find(|o| o.instance().is_some()).map(|o| (l.id, o.id)))
    };
    let mut picked = vec![on];
    if place == "character" || place == "head" {
        editor.enter_instance_in_place(who).then_some(())?;
        // Whatever this film calls them: the named part, else its first symbol.
        let first = |e: &Editor| {
            let f = e.current_frame;
            e.scene().layers().iter().find_map(|l| l.objects_at(f).iter().find(|o| o.instance().is_some()).map(|o| (l.id, o.id)))
        };
        let (l, o) = named(&editor, if place == "head" { "head" } else { "leftArm" }).or_else(|| first(&editor))?;
        editor.selection.set([o]);
        editor.selection.set_active_layer(Some(l));
        picked = vec![l];
        if place == "head" {
            editor.enter_instance_in_place(o).then_some(())?;
            let (l, o) = named(&editor, "mouth").or_else(|| first(&editor))?;
            editor.selection.set([o]);
            editor.selection.set_active_layer(Some(l));
            picked = vec![l];
        }
    }
    let at = editor.current_frame;
    let mut range = (at, at);
    if place == "frames" {
        // Three neighbouring layers, twenty frames.
        let all: Vec<LayerId> = editor.scene().layers().iter().map(|l| l.id).collect();
        let i = all.iter().position(|l| *l == on)?;
        picked = all[i..(i + 3).min(all.len())].to_vec();
        range = (at, at + 19);
        editor.selection.set_timeline(buzz_ui::TimelineSelection::new(picked.clone(), range.0, range.1, on, at));
    }
    Some((editor, picked, range))
}

#[test]
#[ignore = "runs every command on a real film, named by BUZZ_SWEEP"]
fn real_film_sweep() {
    let Ok(spec) = std::env::var("BUZZ_SWEEP") else { return };
    let v: Vec<&str> = spec.split('|').collect();
    let frame: u32 = v[2].parse().unwrap();
    let (part, parts) = std::env::var("BUZZ_SWEEP_PART")
        .ok()
        .and_then(|s| s.split_once('/').map(|(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap())))
        .unwrap_or((0, 1));
    let only = std::env::var("BUZZ_SWEEP_ONLY").ok();
    let doc = buzz_doc::Document::open(std::path::Path::new(v[0])).expect("opens");
    let base = doc.scene().clone();
    let mut commands = super::every_menu_command_tests::every_command();
    commands.retain(|c| !skipped(c));
    let mut report = std::fs::File::create(v[3]).unwrap();
    use std::io::Write as _;
    writeln!(report, "place\tcommand\tms\tdraw_ms\tresult\tundo\tmoved\tchanges\tstatus").unwrap();

    let new_window = || {
        let ctx = egui::Context::default();
        buzz_ui::theme::apply(&ctx);
        let mut app = App::new(GpuPreference::Automatic);
        app.recovery.found.clear();
        (ctx, app)
    };
    let (mut ctx, mut app) = new_window();
    let draw = |ctx: &egui::Context, app: &mut App| {
        let t = Instant::now();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1600.0, 900.0))),
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ui| { app.build_ui(ui); });
        t.elapsed().as_secs_f64() * 1e3
    };
    for place in PLACES {
        let Some((editor, _, _)) = stand(&base, place, v[1], frame) else {
            writeln!(report, "{place}\t-\t\t\tCOULD NOT STAND HERE").unwrap();
            continue;
        };
        app.editor = editor;
        draw(&ctx, &mut app);
        let before_whole = whole(app.editor.scene());
        for (i, command) in commands.iter().enumerate() {
            if i % parts != part || only.as_ref().is_some_and(|o| !o.split(',').any(|o| format!("{command:?}") == o)) {
                continue;
            }
            buzz_doc::autosave::forget_crash_snapshot();
            let (editor, picked, range) = stand(&base, place, v[1], frame).unwrap();
            app.editor = editor;
            let name = format!("{command:?}");
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                draw(&ctx, &mut app);
                let was = sig(app.editor.scene().layers());
                let at = (app.editor.scene().edit_path().len(), app.editor.current_frame, app.editor.selection.ids().len());
                let depth = app.editor.doc.undo_depth();
                let t = Instant::now();
                app.dispatch(*command);
                let ms = t.elapsed().as_secs_f64() * 1e3;
                buzz_doc::autosave::forget_crash_snapshot();
                let drew = draw(&ctx, &mut app);
                let now_at = (app.editor.scene().edit_path().len(), app.editor.current_frame, app.editor.selection.ids().len());
                let what = if now_at.0 == at.0 { changes(&was, &sig(app.editor.scene().layers()), &picked, range) } else { "(another timeline)".into() };
                let steps = app.editor.doc.undo_depth().saturating_sub(depth);
                let changed = whole(app.editor.scene()) != before_whole;
                let status = app.editor.status.clone().unwrap_or_default().replace(['\n', '\t'], " ");
                let mut undo = format!("{steps} step");
                if changed || steps > 0 {
                    for _ in 0..steps {
                        app.editor.doc.undo();
                    }
                    if whole(app.editor.scene()) != before_whole {
                        undo.push_str(" NOT RESTORED");
                    }
                    if changed && steps == 0 {
                        undo.push_str(" NO UNDO STEP");
                    }
                    if !changed && steps > 0 {
                        undo.push_str(" EMPTY STEP");
                    }
                }
                let moved = if now_at == at { String::new() } else { format!("{at:?}->{now_at:?}") };
                format!("{ms:.0}\t{drew:.0}\tok\t{undo}\t{moved}\t{what}\t{status}")
            }));
            let line = match ran {
                Ok(line) => line,
                Err(p) => {
                    (ctx, app) = new_window();
                    let why = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                    format!("\t\tPANIC\t\t\t\t{}", why.replace(['\n', '\t'], " "))
                }
            };
            writeln!(report, "{place}\t{name}\t{line}").unwrap();
        }
    }
    buzz_doc::autosave::forget_crash_snapshot();
}

/// **Every tool on a real film**: each pressed, dragged, Shift-dragged and
/// Alt-dragged on the picked character, limb and mouth, and dragged over
/// empty stage. `BUZZ_SWEEP` as above; the same report.
#[test]
#[ignore = "runs every tool on a real film, named by BUZZ_SWEEP"]
fn real_film_tools() {
    use crate::tools::Mods;
    use std::io::Write as _;
    let Ok(spec) = std::env::var("BUZZ_SWEEP") else { return };
    let v: Vec<&str> = spec.split('|').collect();
    let frame: u32 = v[2].parse().unwrap();
    let only = std::env::var("BUZZ_SWEEP_ONLY").ok();
    let base = buzz_doc::Document::open(std::path::Path::new(v[0])).expect("opens").scene().clone();
    let mut report = std::fs::File::create(v[3]).unwrap();
    writeln!(report, "place\ttool\tms\tworst\tresult\tundo\tmoved\tchanges\tstatus").unwrap();
    for place in ["stage", "character", "head"] {
        for tool in buzz_ui::tools::all_tools() {
            for gesture in ["click", "drag", "shift-drag", "alt-drag", "empty-drag"] {
                let name = format!("{tool:?} {gesture}");
                if only.as_ref().is_some_and(|o| !o.split(',').any(|o| name.starts_with(o))) {
                    continue;
                }
                let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let (mut e, picked, range) = stand(&base, place, v[1], frame).expect("stands");
                    e.camera.viewport = buzz_geom::Size::new(1600.0, 900.0);
                    let f = e.current_frame;
                    // Where the picked thing is drawn: through its layer's
                    // parent, the symbols it is inside and the camera.
                    let shot = e.scene().edit_projection(f).expect("a shot");
                    let seen = e.selection.bounds_at(e.scene(), f).expect("something picked");
                    let place_of = e.scene().edit_place();
                    let whole_box = shot.map_path(&(place_of * buzz_geom::Shape::to_path(&seen, 1e-3)), 0.1);
                    let b = buzz_geom::Shape::bounding_box(&whole_box);
                    e.camera.fit_to_rect(b.inflate(b.width().max(20.0) * 0.8, b.height().max(20.0) * 0.8), 1.0);
                    let at = |p: Point, e: &Editor| e.camera.doc_to_screen(p);
                    let middle = at(b.center(), &e);
                    let from = if gesture == "empty-drag" { Point::new(12.0, 12.0) } else { middle };
                    let was = sig(e.scene().layers());
                    let before = whole(e.scene());
                    let stood = (e.scene().edit_path().len(), e.current_frame, e.selection.ids());
                    let depth = e.doc.undo_depth();
                    e.set_tool(tool);
                    let mods = Mods { shift: gesture == "shift-drag", alt: gesture == "alt-drag", ..Default::default() };
                    let began = Instant::now();
                    let mut worst = 0.0f64;
                    let mut step = |e: &mut Editor, run: &dyn Fn(&mut Editor)| {
                        let t = Instant::now();
                        run(e);
                        worst = worst.max(t.elapsed().as_secs_f64() * 1e3);
                    };
                    step(&mut e, &|e| e.pointer_down_at(from, mods, Some(0.0), Some(1.0)));
                    if gesture != "click" {
                        for i in 1..=12 {
                            let t = i as f64 / 12.0;
                            let p = Point::new(from.x + 90.0 * t, from.y + 50.0 * t);
                            step(&mut e, &|e| e.pointer_move_at(p, mods, Some(t), Some(1.0)));
                        }
                    }
                    let end = if gesture == "click" { from } else { Point::new(from.x + 90.0, from.y + 50.0) };
                    step(&mut e, &|e| e.pointer_up_at(end, Some(1.1), Some(1.0)));
                    e.doc.end_gesture();
                    let ms = began.elapsed().as_secs_f64() * 1e3;
                    let what = changes(&was, &sig(e.scene().layers()), &picked, range);
                    let now = (e.scene().edit_path().len(), e.current_frame, e.selection.ids());
                    let changed = whole(e.scene()) != before;
                    let steps = e.doc.undo_depth().saturating_sub(depth);
                    for _ in 0..steps {
                        e.doc.undo();
                    }
                    let mut undo = format!("{steps} step");
                    if whole(e.scene()) != before {
                        undo.push_str(" NOT RESTORED");
                    } else if changed && steps == 0 {
                        undo.push_str(" NO UNDO STEP");
                    } else if !changed && steps > 0 {
                        undo.push_str(" EMPTY STEP");
                    }
                    let moved = if now == stood { "same pick".to_string() } else { format!("picked {} -> {} (same {})", stood.2.len(), now.2.len(), stood.2 == now.2) };
                    format!("{ms:.0}\t{worst:.0}\tok\t{undo}\t{moved}\t{what}\t{}", e.status.clone().unwrap_or_default().replace(['\n', '\t'], " "))
                }));
                let line = ran.unwrap_or_else(|p| {
                    let why = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                    format!("\t\tPANIC\t\t\t\t{}", why.replace(['\n', '\t'], " "))
                });
                writeln!(report, "{place}\t{name}\t{line}").unwrap();
            }
        }
    }
}

/// Everything about a film, written out: what must be the same after a save.
fn written(scene: &Scene) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    // Less the two things that are not the film: the number a picture is given
    // each time it is opened, and the seventeenth decimal of a number.
    let mut put = |k: String, v: String| {
        let mut text = String::with_capacity(v.len());
        let mut rest = v.as_str();
        while let Some(at) = rest.find(|c: char| c.is_ascii_digit()) {
            let (word, number) = rest.split_at(at);
            text.push_str(word);
            let end = number.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == 'e' || c == '-')).unwrap_or(number.len());
            let n = &number[..end];
            if word.ends_with("identity: ") {
                text.push('#');
            } else if n.contains('.') {
                match n.parse::<f64>() {
                    Ok(x) if x.abs() < 1e-9 => text.push('0'),
                    Ok(x) => text.push_str(&format!("{x:.9}")),
                    Err(_) => text.push_str(n),
                }
            } else {
                text.push_str(n);
            }
            rest = &number[end..];
        }
        text.push_str(rest);
        out.insert(k, text.replace("-0,", "0,").replace("-0 ", "0 "));
    };
    put("stage".into(), format!("{:?}", scene.stage()));
    put("camera".into(), format!("{:?}", scene.camera()));
    put("lights".into(), format!("{:?}", scene.lights()));
    for l in scene.stage_layers().iter() {
        put(format!("layer {} {}", l.id.0, l.name), format!("{l:?}"));
    }
    for s in scene.library().iter() {
        put(format!("symbol {} {} tags", s.id.0, s.name), format!("{:?} {:?} {:?}", s.tags, s.kind, s.folder));
        for l in s.layers.iter() {
            put(format!("symbol {} {} layer {} {}", s.id.0, s.name, l.id.0, l.name), format!("{l:?}"));
        }
    }
    out
}

/// **Nothing is lost or changed by saving**: each film of `BUZZ_FILMS` (one
/// per line) opened, saved elsewhere, opened again, and compared part by part
/// down to every point of every drawing. The films themselves are only read.
#[test]
#[ignore = "opens real films, listed in the file BUZZ_FILMS"]
fn real_films_survive_a_save() {
    let Ok(list) = std::env::var("BUZZ_FILMS") else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut bad = Vec::new();
    for film in std::fs::read_to_string(list).unwrap().lines().filter(|l| !l.trim().is_empty()) {
        let t = Instant::now();
        let mut doc = match buzz_doc::Document::open(std::path::Path::new(film)) {
            Ok(d) => d,
            Err(e) => {
                bad.push(format!("{film}: does not open: {e}"));
                continue;
            }
        };
        let opened = t.elapsed().as_secs_f64();
        let scenes_of = |path: &std::path::Path| buzz_doc::format::load_scenes(path).map(|(s, _)| s).unwrap_or_default();
        let before: Vec<_> = scenes_of(std::path::Path::new(film)).iter().map(|(_, s)| written(s)).collect();
        let scenes = before.len();
        let copy = dir.path().join("copy.buzz");
        let t = Instant::now();
        if let Err(e) = doc.save_as(&copy) {
            bad.push(format!("{film}: does not save: {e}"));
            continue;
        }
        let saved = t.elapsed().as_secs_f64();
        if let Err(e) = buzz_doc::Document::open(&copy) {
            bad.push(format!("{film}: its own save does not open: {e}"));
            continue;
        }
        let again = scenes_of(&copy);
        let mut lost = Vec::new();
        if again.len() != scenes {
            lost.push(format!("{scenes} scenes became {}", again.len()));
        }
        for (i, was) in before.iter().enumerate() {
            let Some((_, scene)) = again.get(i) else { continue };
            let now = written(scene);
            for (k, v) in was {
                match now.get(k) {
                    None => lost.push(format!("scene {i}: {k} is gone")),
                    Some(n) if n != v => {
                        let at = n.bytes().zip(v.bytes()).take_while(|(a, b)| a == b).count();
                        let near = |s: &str| s.get(at.saturating_sub(90)..(at + 60).min(s.len())).unwrap_or("").to_string();
                        lost.push(format!("scene {i}: {k} changed: \u{2026}{} \n        now \u{2026}{}", near(v), near(n)));
                    }
                    _ => {}
                }
            }
            lost.extend(now.keys().filter(|k| !was.contains_key(*k)).map(|k| format!("scene {i}: {k} is new")));
        }
        let parts: usize = before.iter().map(|b| b.len()).sum();
        println!("{}: opened {opened:.1}s saved {saved:.1}s, {scenes} scene(s), {parts} parts, {} different", film.rsplit(['/', '\\']).next().unwrap(), lost.len());
        if !lost.is_empty() {
            bad.push(format!("{film}:\n   {}", lost.iter().take(12).cloned().collect::<Vec<_>>().join("\n   ")));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// **The user's own commands on a real film**: every script on the shelf
/// (`BUZZ_SHELF`, a Commands folder), run where it is meant to be run — with
/// the character picked, inside the character, inside the head — and what it
/// changed. Questions are answered with their own defaults.
#[test]
#[ignore = "runs the shelf's scripts on a real film, named by BUZZ_SWEEP and BUZZ_SHELF"]
fn real_film_scripts() {
    use std::io::Write as _;
    let (Ok(spec), Ok(shelf)) = (std::env::var("BUZZ_SWEEP"), std::env::var("BUZZ_SHELF")) else { return };
    let v: Vec<&str> = spec.split('|').collect();
    let frame: u32 = v[2].parse().unwrap();
    let base = buzz_doc::Document::open(std::path::Path::new(v[0])).expect("opens").scene().clone();
    let mut report = std::fs::File::create(v[3]).unwrap();
    let mut files: Vec<_> = std::fs::read_dir(&shelf).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "jsfl")).collect();
    files.sort();
    for file in files {
        let name = file.file_stem().unwrap().to_string_lossy().to_string();
        let source = std::fs::read_to_string(&file).unwrap_or_default();
        for place in ["stage", "character", "head"] {
            let (mut e, picked, range) = stand(&base, place, v[1], frame).expect("stands");
            let was = sig(e.scene().layers());
            let before = whole(e.scene());
            let inside = e.scene().edit_path().to_vec();
            let t = Instant::now();
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let first = e.run_script_source(&name, &source, Vec::new(), true);
                let out = if first.prompts.is_empty() { first } else {
                    let answers = first.prompts.iter().map(|p| p.1.clone()).collect();
                    e.run_script_source(&name, &source, answers, false)
                };
                let ms = t.elapsed().as_millis();
                let what = if e.scene().edit_path() == inside { changes(&was, &sig(e.scene().layers()), &picked, range) } else { "(left in another timeline)".into() };
                let changed = whole(e.scene()) != before;
                format!("{ms}\t{}\t{}\t{what}\t{}\t{}", if changed { "changed" } else { "-" }, e.current_frame, out.error.unwrap_or_default().replace(['\n', '\t'], " "), out.alerts.first().cloned().unwrap_or_default().replace(['\n', '\t'], " "))
            }));
            let line = ran.unwrap_or_else(|_| "PANIC".into());
            writeln!(report, "{name}\t{place}\t{line}").unwrap();
        }
    }
}

/// **Real Animate files come in whole and promptly**: each `.fla` of
/// `BUZZ_FILMS` imported as File ▸ Open does, a few of its frames drawn,
/// saved, and opened again. Prints how long each took.
#[test]
#[ignore = "imports real .fla files, listed in the file BUZZ_FILMS"]
fn real_flas_import() {
    let Ok(list) = std::env::var("BUZZ_FILMS") else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut exporter = buzz_export::Exporter::new(&GpuPreference::Automatic).expect("a GPU");
    let mut bad = Vec::new();
    for film in std::fs::read_to_string(list).unwrap().lines().filter(|l| !l.trim().is_empty()) {
        let name = film.rsplit(['/', '\\']).next().unwrap().to_string();
        let t = Instant::now();
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| buzz_import_xfl::import(std::path::Path::new(film))));
        let took = t.elapsed().as_secs_f64();
        let report = match done {
            Err(_) => {
                bad.push(format!("{name}: PANIC"));
                continue;
            }
            Ok(Err(e)) => {
                println!("{name}: {took:.1}s REFUSED {e}");
                continue;
            }
            Ok(Ok(r)) => r,
        };
        let scene = &report.0;
        let frames = scene.frame_count();
        let settings = buzz_export::ExportSettings::scaled(scene, 0.25);
        let mut worst = 0.0f64;
        let mut inked = 0;
        for f in [0, frames / 3, frames * 2 / 3, frames.saturating_sub(1)] {
            let t = Instant::now();
            match exporter.render(scene, f, &settings) {
                Ok(p) => {
                    let first = &p.pixels[..4];
                    if p.pixels.chunks_exact(4).any(|q| q != first) {
                        inked += 1;
                    }
                }
                Err(e) => bad.push(format!("{name}: frame {f} does not draw: {e:#}")),
            }
            worst = worst.max(t.elapsed().as_secs_f64());
        }
        let copy = dir.path().join("fla.buzz");
        let mut doc = buzz_doc::Document::new(scene.clone());
        if let Err(e) = doc.save_as(&copy).map(|_| ()).and_then(|_| buzz_doc::Document::open(&copy).map(|_| ())) {
            bad.push(format!("{name}: does not save and reopen: {e}"));
        }
        println!("{name}: import {took:.1}s, {} layers {} symbols {frames} frames, {inked}/4 frames show something, slowest draw {worst:.1}s", scene.layers().len(), scene.library().len());
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Frames of an Animate file as drawn here, to lay beside Animate's own:
/// `BUZZ_FLA_SHOTS=film.fla|folder|211,929,…`.
#[test]
#[ignore = "draws frames of the .fla named by BUZZ_FLA_SHOTS"]
fn fla_frames() {
    let Ok(spec) = std::env::var("BUZZ_FLA_SHOTS") else { return };
    let v: Vec<&str> = spec.split('|').collect();
    let (mut scene, _) = buzz_import_xfl::import(std::path::Path::new(v[0])).expect("imports");
    // `BUZZ_FLA_ONLY=layer,layer` draws those layers alone.
    if let Ok(only) = std::env::var("BUZZ_FLA_ONLY") {
        let ids: Vec<_> = scene.layers().iter().filter(|l| !only.split(',').any(|n| n == l.name)).map(|l| l.id).collect();
        for id in ids {
            scene.edit_layers().update(id, |l| l.visible = false);
        }
    }
    // `save` instead of frames: the film as a `.buzz`, to open in the app.
    if v[2] == "save" {
        buzz_doc::Document::new(scene).save_as(std::path::Path::new(v[1]).join("film.buzz")).unwrap();
        return;
    }
    let mut exporter = buzz_export::Exporter::new(&GpuPreference::Automatic).expect("a GPU");
    let settings = buzz_export::ExportSettings::scaled(&scene, 1.0);
    for f in v[2].split(',').map(|f| f.trim().parse::<u32>().unwrap()) {
        exporter.render(&scene, f, &settings).unwrap().write_png(&std::path::Path::new(v[1]).join(format!("here_{f}.png"))).unwrap();
    }
}

/// What one frame of an Animate file is made of, counted leaf by leaf:
/// `BUZZ_FLA_SHOTS=film.fla||2451`.
#[test]
#[ignore = "counts a frame of the .fla named by BUZZ_FLA_SHOTS"]
fn fla_frame_census() {
    use buzz_geom::Affine;
    let Ok(spec) = std::env::var("BUZZ_FLA_SHOTS") else { return };
    let v: Vec<&str> = spec.split('|').collect();
    let (scene, _) = buzz_import_xfl::import(std::path::Path::new(v[0])).expect("imports");
    let frame: u32 = v[2].parse().unwrap();
    #[derive(Default)]
    struct Census {
        by_symbol: BTreeMap<String, (u64, u64)>,
        by_size: BTreeMap<i32, (u64, u64)>,
        strokes: (u64, u64),
        fills: (u64, u64),
        dashed: u64,
    }
    fn walk(scene: &Scene, o: &Object, at: Affine, frame: u32, elapsed: u32, name: &str, c: &mut Census, deep: u32) {
        if !o.visible || deep > 24 {
            return;
        }
        let at = at * o.transform;
        match &o.kind {
            ObjectKind::Shape(s) => {
                let n = s.path.elements().len() as u64;
                let b = buzz_geom::Shape::bounding_box(&(at * s.path.clone()));
                let px = b.width().max(b.height());
                let e = c.by_symbol.entry(name.to_string()).or_default();
                *e = (e.0 + 1, e.1 + n);
                let e = c.by_size.entry(px.max(0.001).log2().floor() as i32).or_default();
                *e = (e.0 + 1, e.1 + n);
                if let Some(st) = &s.stroke {
                    c.strokes = (c.strokes.0 + 1, c.strokes.1 + n);
                    if !matches!(st.dash, buzz_scene::StrokeDash::Solid) {
                        c.dashed += 1;
                    }
                }
                if s.fill.is_some() {
                    c.fills = (c.fills.0 + 1, c.fills.1 + n);
                }
            }
            ObjectKind::Group(g) => g.iter().for_each(|k| walk(scene, k, at, frame, elapsed, name, c, deep + 1)),
            ObjectKind::Instance(i) => {
                let Some(sym) = scene.library().get(i.symbol) else { return };
                let inner = i.frame_shown(sym.kind, frame, elapsed, sym.length());
                for l in sym.layers.drawable_at(inner) {
                    let start = l.frames.keyframe_start(inner).unwrap_or(inner);
                    for k in l.objects_at(inner) {
                        walk(scene, k, at, frame, inner - start, &sym.name, c, deep + 1);
                    }
                }
            }
            _ => {}
        }
    }
    let mut c = Census::default();
    for l in scene.layers().drawable_at(frame) {
        let start = l.frames.keyframe_start(frame).unwrap_or(frame);
        for o in l.objects_at(frame) {
            walk(&scene, o, scene.camera_transform(frame) * scene.layers().inherited_transform(l.id, frame), frame, frame - start, &format!("stage {}", l.name), &mut c, 0);
        }
    }
    println!("fills {:?} strokes {:?} dashed {}", c.fills, c.strokes, c.dashed);
    for (size, (n, seg)) in &c.by_size {
        println!("  up to {:>8.3} px: {n:>8} shapes {seg:>10} points", 2f64.powi(size + 1));
    }
    let mut top: Vec<_> = c.by_symbol.into_iter().collect();
    top.sort_by_key(|(_, (_, s))| std::cmp::Reverse(*s));
    for (name, (n, seg)) in top.into_iter().take(12) {
        println!("  {name}: {n} shapes, {seg} points, {} each", seg / n.max(1));
    }
}

/// What we have on a frame of an Animate file, to lay beside Animate's own
/// list: `BUZZ_FLA_SHOTS=film.fla||211`. `BUZZ_FLA_SYMBOL` lists a symbol's
/// layers and keys too.
#[test]
#[ignore = "lists a frame of the .fla named by BUZZ_FLA_SHOTS"]
fn fla_frame_list() {
    let Ok(spec) = std::env::var("BUZZ_FLA_SHOTS") else { return };
    let v: Vec<&str> = spec.split('|').collect();
    let (scene, _) = buzz_import_xfl::import(std::path::Path::new(v[0])).expect("imports");
    let line = |o: &Object| {
        let m = o.transform.as_coeffs().map(|v| (v * 1000.0).round() / 1000.0);
        match &o.kind {
            ObjectKind::Instance(i) => {
                let s = scene.library().get(i.symbol);
                format!(
                    "{}/{} {:?} {:?} first {} of {} col {:?} root {} {m:?}",
                    s.and_then(|s| s.folder.clone()).unwrap_or_default(),
                    s.map(|s| s.name.clone()).unwrap_or_default(),
                    s.map(|s| s.kind),
                    i.loop_mode,
                    i.first_frame,
                    s.map_or(0, |s| s.length()),
                    i.color,
                    i.sync_to_root,
                )
            }
            ObjectKind::Shape(s) => format!("shape {} {:?} {m:?}", s.path.elements().len(), s.fill.as_ref().map(|f| format!("{:?}", f.paint).chars().take(400).collect::<String>())),
            _ => format!("other {m:?}"),
        }
    };
    for f in v[2].split(',').filter_map(|f| f.parse::<u32>().ok()) {
        println!("FRAME {f} camera {:?}", scene.camera().state_at(f));
        for l in scene.layers().drawable_at(f) {
            let start = l.frames.keyframe_start(f).unwrap_or(f);
            println!(" {} key {start} z {:?}", l.name, l.depth);
            l.objects_at(f).iter().for_each(|o| println!("   {}", line(o)));
        }
    }
    if let Ok(names) = std::env::var("BUZZ_FLA_SYMBOL") {
        for s in scene.library().iter().filter(|s| names.split(',').any(|n| n == s.name)) {
            println!("SYMBOL {:?}/{} {:?} {}", s.folder, s.name, s.kind, s.length());
            for l in s.layers.iter() {
                println!("  {} {:?}", l.name, l.kind);
                for k in l.frames.keyframes().iter().take(8) {
                    println!("    {} tween {:?}", k.start, k.tween);
                    l.objects_at(k.start).iter().take(40).for_each(|o| println!("      {}", line(o)));
                }
            }
        }
    }
}
