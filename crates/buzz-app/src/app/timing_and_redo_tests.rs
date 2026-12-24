//! Retime, Spacing and Animate Between Poses through the editor and the agent
//! (`docs/IMPROVEMENTS_PLAN.md` I1, I3), and Redo Lip Sync for Selection
//! through the app (`docs/KEEP_EDITS_AND_ACTING_PLAN.md` S5).

use super::*;
use crate::agent::{AgentCall, AgentResult, execute};
use crate::scene_life::SpokenLine;
use crate::scene_life::tests::{drawn, mina_standing, raju_talking};
use buzz_scene::{Existing, LayerId, Scene};
use std::collections::HashSet;

/// The app with Raju lip-synced over frames 10-32 on its stage.
fn raju_app() -> (App, LayerId) {
    let (scene, raju) = raju_talking();
    (app_with(scene), raju)
}

fn app_with(scene: Scene) -> App {
    let mut app = App::new(GpuPreference::Automatic);
    app.recovery.found.clear();
    app.editor.doc.edit("Stage", |s| *s = scene);
    app.editor.doc.end_gesture();
    app
}

fn ask(app: &mut App, tool: &str, args: serde_json::Value) -> AgentResult {
    execute(app, &AgentCall { tool: tool.into(), args })
}

/// Raju's rig layers, the root first, and the object on each.
fn rig(app: &App, folder: LayerId) -> buzz_act::layer_rig::LayerRigView {
    buzz_act::pose::rig_shown(app.editor.doc.scene(), folder, 0).expect("a rig")
}

/// Raju posed by hand on frames 0 and 40, with a tween between.
fn posed() -> (App, LayerId) {
    let (mut app, raju) = raju_app();
    let view = rig(&app, raju);
    app.editor.doc.edit("Pose", |s| {
        for &(_, layer, object) in &view.parts {
            s.ensure_keyframe(layer, 40);
            s.update_object_at(40, object, |o| o.transform = o.transform * buzz_geom::Affine::rotate(0.5));
            s.update_layer(layer, |l| {
                l.frames.set_tween(0, buzz_scene::Tween::classic());
            });
        }
    });
    app.editor.doc.end_gesture();
    (app, raju)
}

fn keys(app: &App, layer: LayerId) -> Vec<u32> {
    app.editor.doc.scene().layers().get(layer).unwrap().frames.keyframes().iter().map(|k| k.start).collect()
}

fn select(app: &mut App, layer: LayerId, first: u32, last: u32) {
    app.editor.selection.set_timeline(buzz_ui::TimelineSelection::new(vec![layer], first, last, layer, first));
}

#[test]
fn retiming_one_part_retimes_the_whole_character_as_one_undo_step() {
    let (mut app, raju) = posed();
    let view = rig(&app, raju);
    let before = app.editor.doc.scene().layers().clone();
    let head = view.parts[1].1;
    select(&mut app, head, 0, 40);
    app.editor.retime_selection(21).expect("retimed");
    for layer in view.layers() {
        assert!(keys(&app, layer).contains(&20) && !keys(&app, layer).contains(&40), "{:?}", keys(&app, layer));
    }
    app.editor.doc.undo();
    assert!(*app.editor.doc.scene().layers() == before, "one undo puts it all back");
}

#[test]
fn spacing_is_one_undo_step_and_nothing_to_change_leaves_none() {
    let (mut app, raju) = posed();
    let view = rig(&app, raju);
    let before = app.editor.doc.scene().layers().clone();
    select(&mut app, view.root, 0, 40);
    let changed = app.editor.spacing_selection(buzz_scene::retime::Spacing::EaseOut);
    assert_eq!(changed, view.parts.len(), "every part of the character");
    app.editor.doc.undo();
    assert!(*app.editor.doc.scene().layers() == before);
    let revision = app.editor.doc.scene().revision();
    select(&mut app, view.root, 50, 55);
    assert_eq!(app.editor.spacing_selection(buzz_scene::retime::Spacing::EaseOut), 0);
    assert_eq!(app.editor.doc.scene().revision(), revision);
}

#[test]
fn animate_between_uses_the_poses_round_the_playhead_and_undoes_in_one() {
    let (mut app, raju) = posed();
    let view = rig(&app, raju);
    let (first, last) = (drawn(app.editor.doc.scene(), raju, 0..1), drawn(app.editor.doc.scene(), raju, 40..41));
    let before = app.editor.doc.scene().layers().clone();
    app.editor.selection.clear();
    app.editor.selection.select_one(view.body);
    app.editor.set_frame(12);
    app.editor.selection.select_one(view.body);
    let report = app.editor.animate_between_selection(&Default::default()).expect("animated");
    assert_eq!(report.poses, [0, 40]);
    assert_eq!(drawn(app.editor.doc.scene(), raju, 0..1), first);
    assert_eq!(drawn(app.editor.doc.scene(), raju, 40..41), last);
    app.editor.doc.undo();
    assert!(*app.editor.doc.scene().layers() == before);
}

#[test]
fn the_agent_can_retime_space_and_animate_and_is_told_what_is_wrong() {
    let (mut app, raju) = posed();
    let view = rig(&app, raju);
    let head = app.editor.doc.scene().layers().get(view.parts[1].1).unwrap().name.clone();
    let before = app.editor.doc.scene().layers().clone();
    for (tool, bad) in [
        ("retime", serde_json::json!({"layers": [head], "from": 1, "to": 41})),
        ("retime", serde_json::json!({"layers": [head], "from": 1, "to": 41, "frames": 4_000_000_000u32})),
        ("retime", serde_json::json!({"layers": [head], "from": 41, "to": 1, "frames": 5})),
        ("retime", serde_json::json!({"layer": head, "from": 1, "to": 41, "frames": 5})),
        ("spacing", serde_json::json!({"from": 1, "to": 41, "preset": "bouncy"})),
        ("animate_between", serde_json::json!({"character": head, "from": 1, "to": 41, "overlap": 99})),
        ("animate_between", serde_json::json!({"character": "nobody", "from": 1, "to": 41})),
    ] {
        let said = ask(&mut app, tool, bad.clone());
        assert!(!said.ok && said.error.is_some(), "{tool} {bad}: {said:?}");
        assert!(*app.editor.doc.scene().layers() == before, "{tool} {bad} changed something");
    }
    let said = ask(&mut app, "spacing", serde_json::json!({"from": 1, "to": 41, "preset": "ease_both"}));
    assert!(said.ok && said.value["tweens_changed"].as_u64() >= Some(2), "{said:?}");
    let said = ask(&mut app, "animate_between", serde_json::json!({"character": head, "from": 1, "to": 41}));
    assert!(said.ok, "{said:?}");
    let said = ask(&mut app, "retime", serde_json::json!({"layers": [head], "from": 1, "to": 41, "frames": 21}));
    assert!(said.ok && said.value["new_length"] == 21, "{said:?}");
    assert!(view.layers().all(|l| keys(&app, l).contains(&20)));
}

// -- Redo Lip Sync for Selection ------------------------------------------------------------------

fn line(who: &str, start: f64, end: f64) -> SpokenLine {
    SpokenLine { speaker: Some(who.into()), narrator: false, text: "Namaste, sab log kaise ho".into(), start, end }
}

fn heard(lines: Vec<SpokenLine>) -> PendingLipSyncAll {
    let frames = (0..60).map(|i| if i % 8 < 4 { buzz_audio::Viseme::Ai } else { buzz_audio::Viseme::MBP }).collect();
    PendingLipSyncAll { lines, visemes: buzz_audio::VisemeTrack { frames, fps: 24.0 }, levels: vec![0.4; 60], rhubarb: None, start: 0, notes: Vec::new(), secs: 0.0, model: String::new(), had_script: true }
}

#[test]
fn a_redo_is_one_undo_step_and_leaves_an_edited_caption_alone() {
    let (mut app, raju) = raju_app();
    let h = heard(vec![line("Raju", 0.2, 1.9)]);
    app.editor.lip_sync_all_apply(&h.lines, &h.visemes, 0, &HashSet::new(), Existing::Replace, Some(&h.levels)).unwrap();
    let captions = app.editor.doc.scene().layers().iter().find(|l| l.name == crate::editor::Editor::LIP_SYNC_ALL_LAYER).expect("captions").id;
    app.editor.doc.edit("My caption", |s| {
        s.update_layer(captions, |l| {
            l.frames.set_label(5, Some("mine".into()));
        });
    });
    app.editor.doc.end_gesture();
    let caption = app.editor.doc.scene().layers().get(captions).unwrap().frames.clone();
    let (layers, symbols) = (app.editor.doc.scene().layers().clone(), app.editor.doc.scene().library().clone());
    let redo = [line("Raju", 0.8, 1.4)];
    app.editor.redo_lip_sync_apply(&redo, &h.visemes, 0, &HashSet::new(), Some(&HashSet::from([raju])), None, Existing::Keep, Some(&h.levels)).unwrap();
    assert!(*app.editor.doc.scene().layers() != layers, "it was redone");
    assert!(app.editor.doc.scene().layers().get(captions).unwrap().frames == caption, "the caption is the person's");
    app.editor.doc.undo();
    assert!(*app.editor.doc.scene().layers() == layers, "one undo");
    assert!(*app.editor.doc.scene().library() == symbols, "the mouth too");
}

/// The hearing comes back later, from its own thread: the characters and
/// frames asked for then are the ones redone.
#[test]
fn a_hearing_that_comes_back_is_used_for_what_was_asked() {
    let (mut scene, raju) = raju_talking();
    let mina = mina_standing(&mut scene);
    let mut app = app_with(scene);
    let raju_before = drawn(app.editor.doc.scene(), raju, 30..60);
    let mina_before = drawn(app.editor.doc.scene(), mina, 0..60);
    let h = heard(vec![line("Raju", 0.2, 2.2)]);
    let (send, receive) = crossbeam_channel::bounded(1);
    let id = app.tasks.spawn_thread(crate::tasks::TaskKind::Ai, "a hearing", |_| crate::tasks::TaskOutcome::Finished(String::new()));
    app.track_ai(id, receive);
    app.lip_sync_pending_scope = Some((7, Some(HashSet::from([raju])), Some((0, 30)), Some(Existing::Replace)));
    send.send(AiResult::LipSyncAllHeard { lines: h.lines, visemes: h.visemes, levels: h.levels, rhubarb: None, scripted: true, start: 0, notes: Vec::new(), secs: 0.0, model: String::new() }).unwrap();
    app.collect_ai_result(id);
    assert!(app.lip_sync_pending_scope.is_none(), "used once");
    assert_eq!(app.last_hearing.as_ref().map(|h| h.0), Some(7), "and kept for the next redo");
    let scene = app.editor.doc.scene();
    assert!(scene.layers().get(raju).unwrap().acting.is_some(), "Raju was redone: {:?}", app.editor.status);
    let apart = |a: &[Vec<[f64; 6]>], b: &[Vec<[f64; 6]>]| a.iter().flatten().flatten().zip(b.iter().flatten().flatten()).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max);
    assert!(apart(&raju_before, &drawn(scene, raju, 30..60)) < 1e-3, "not after frame 30");
    assert!(apart(&mina_before, &drawn(scene, mina, 0..60)) == 0.0, "and not Mina");
}

#[test]
fn a_redo_does_not_listen_again_when_nothing_it_heard_has_changed() {
    let (mut app, raju) = raju_app();
    let dir = std::env::temp_dir().join(format!("buzz-redo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Two seconds of a tone, as a plain 16-bit WAV.
    let sound: Vec<u8> = (0..16000).flat_map(|i| (((i as f32 * 0.2).sin() * 9000.0) as i16).to_le_bytes()).collect();
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + sound.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1, 0, 1, 0]);
    wav.extend(8000u32.to_le_bytes());
    wav.extend(16000u32.to_le_bytes());
    wav.extend([2, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend((sound.len() as u32).to_le_bytes());
    wav.extend(sound);
    std::fs::write(dir.join("a.wav"), wav).unwrap();
    app.editor.set_master_audio_from_file(&dir.join("a.wav")).unwrap();
    let scene = app.editor.doc.scene().clone();
    app.editor.sound.refresh(&scene);
    let (_, start, clip) = app.editor.sound.stage_track_trimmed(&scene).expect("a sound");
    let names: Vec<String> = crate::scene_life::talkers(&scene).iter().flat_map(|t| t.names.clone()).collect();
    app.episode.screenplay_text = "RAJU: Namaste".into();
    let key = crate::scene_life::hearing_key(&clip, "RAJU: Namaste", scene.stage().frame_rate, &names);
    assert_ne!(key, crate::scene_life::hearing_key(&clip, "RAJU: Alvida", scene.stage().frame_rate, &names), "another script is heard again");
    app.last_hearing = Some((key, PendingLipSyncAll { start, ..heard(vec![line("Raju", 0.2, 1.9)]) }));
    let started = app.redo_lip_sync_run(HashSet::from([raju]), None, Some(Existing::Replace)).unwrap();
    assert!(!started, "no job");
    assert!(app.editor.doc.scene().layers().get(raju).unwrap().acting.is_some(), "but it was redone: {:?}", app.editor.status);
    std::fs::remove_dir_all(&dir).unwrap();
}
