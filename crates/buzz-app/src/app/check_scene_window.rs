//! **Sequence ▸ Check Scene…** (`docs/IMPROVEMENTS_PLAN.md` I6): the window
//! round [`crate::check_scene`]. It renders small pictures of the scene on a
//! thread of its own, then lists what looks wrong, each with a button that
//! goes to its frame.

use super::App;
use crate::check_scene::{self, CheckSceneResult};
use crate::shot_checks::{FlagKind, SpokenSpan};
use crate::tasks::{TaskId, TaskKind, TaskOutcome};
use crossbeam_channel::Receiver;

/// Where Check Scene stands.
#[derive(Default)]
pub(crate) struct CheckScene {
    open: bool,
    running: Option<Running>,
    done: Option<Done>,
    /// What went wrong, when the last check did not finish.
    note: String,
}

struct Running {
    task: TaskId,
    result: Receiver<Option<CheckSceneResult>>,
    asked: Asked,
}

/// Which scene was checked, as it was then, and what was known of who speaks.
#[derive(Clone, PartialEq)]
struct Asked {
    scene: Option<buzz_doc::SceneKey>,
    number: u32,
    revision: u64,
    knows_speakers: bool,
}

struct Done {
    asked: Asked,
    result: CheckSceneResult,
}

/// The heading of one kind of problem, for a person.
fn heading(kind: FlagKind) -> &'static str {
    match kind {
        FlagKind::EmptyFrame => "Empty",
        FlagKind::SilentMouth => "Mouth not moving",
        FlagKind::OffFrame => "Out of view",
        FlagKind::Frozen => "Frozen",
        FlagKind::RenderFailed => "Did not render",
        FlagKind::Colours => "Colour",
        FlagKind::Parts => "Parts",
        FlagKind::Lines => "Line width",
        FlagKind::Size => "Size",
    }
}

impl App {
    /// Who speaks when: the last hearing of this scene's sound when it still
    /// applies, else the captions Lip Sync All Characters wrote.
    fn spoken_for_check(&self) -> Vec<SpokenSpan> {
        let scene = self.editor.doc.scene();
        let captions = scene.layers().iter().find(|l| l.name == crate::editor::Editor::LIP_SYNC_ALL_LAYER).map(|l| check_scene::spoken_spans_from_captions_layer(l)).unwrap_or_default();
        if !captions.is_empty() {
            return captions;
        }
        // The captions say what is on this scene; a hearing may be another scene's.
        let start = self.editor.sound.stage_track_trimmed(scene).map(|(_, start, _)| start);
        match (&self.last_hearing, start) {
            (Some((_, heard)), Some(start)) if heard.start == start => check_scene::spoken_spans_from_lines(&heard.lines, heard.start, scene.stage().frame_rate.max(1.0)),
            _ => Vec::new(),
        }
    }

    fn asked_now(&self) -> Asked {
        let doc = &self.editor.doc;
        Asked { scene: doc.scene_key(doc.active_scene()), number: doc.active_scene() as u32 + 1, revision: doc.scene().revision(), knows_speakers: false }
    }

    /// Is the last result about the scene as it is now?
    fn check_is_current(&self, asked: &Asked) -> bool {
        let now = self.asked_now();
        now.scene == asked.scene && now.revision == asked.revision
    }

    /// Start checking the scene that is open. Does nothing while a check runs.
    pub(crate) fn check_scene_start(&mut self) {
        self.check_scene.open = true;
        if self.check_scene.running.is_some() {
            return;
        }
        let spoken = self.spoken_for_check();
        let asked = Asked { knows_speakers: !spoken.is_empty(), ..self.asked_now() };
        let scene = self.editor.doc.scene().clone();
        let number = asked.number;
        let (send, result) = crossbeam_channel::bounded(1);
        let task = self.tasks.spawn_thread(TaskKind::Export, "Check Scene", move |ctx| {
            let out = check_scene::check_scene_frames(&scene, number, &spoken, &buzz_render::GpuPreference::Automatic, &ctx.progress, &ctx.cancel);
            let cancelled = out.is_none();
            let _ = send.send(out);
            if cancelled { TaskOutcome::Cancelled } else { TaskOutcome::Finished(String::new()) }
        });
        self.check_scene.note.clear();
        self.check_scene.done = None;
        self.check_scene.running = Some(Running { task, result, asked });
    }

    /// Take a finished check in.
    fn poll_check_scene(&mut self) {
        let Some(running) = &self.check_scene.running else { return };
        let outcome = match running.result.try_recv() {
            Ok(outcome) => outcome,
            Err(crossbeam_channel::TryRecvError::Empty) => return,
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                self.check_scene.note = "The check stopped before it was done.".into();
                self.check_scene.running = None;
                return;
            }
        };
        let asked = running.asked.clone();
        self.check_scene.running = None;
        match outcome {
            Some(result) => {
                self.editor.status = Some(match result.flags.len() {
                    0 => format!("Check Scene: no problems found in {} pictures", result.frames.len()),
                    n => format!("Check Scene: {n} thing(s) to look at"),
                });
                self.check_scene.done = Some(Done { asked, result });
            }
            None => self.check_scene.note = "Cancelled.".into(),
        }
    }

    /// The agent's `check_scene`: the result when there is one for the scene as
    /// it is now, else start the check and say it is running.
    pub(crate) fn agent_check_scene(&mut self, again: bool) -> serde_json::Value {
        self.poll_check_scene();
        if again {
            self.check_scene.done = None;
        }
        if let Some(done) = self.check_scene.done.as_ref().filter(|d| self.check_is_current(&d.asked)) {
            return serde_json::json!({
                "state": "done",
                "pictures": done.result.frames.len(),
                "knows_who_speaks": done.asked.knows_speakers,
                "problems": done.result.flags,
            });
        }
        let was_open = self.check_scene.open;
        self.check_scene_start();
        self.check_scene.open = was_open;
        serde_json::json!({ "state": "running", "note": "call check_scene again in a few seconds for the result" })
    }

    /// Where Save Report… writes: beside the document, named for the scene.
    fn check_report_folder(&self, number: u32) -> Option<std::path::PathBuf> {
        let film = self.editor.doc.path()?;
        let stem = film.file_stem()?.to_string_lossy().into_owned();
        Some(film.with_file_name(format!("{stem} check scene {number}")))
    }

    pub(super) fn check_scene_window(&mut self, ctx: &egui::Context) {
        self.poll_check_scene();
        if !self.check_scene.open {
            return;
        }
        let mut open = true;
        let (mut again, mut cancel, mut go, mut save) = (false, false, None, false);
        let current = self.check_scene.done.as_ref().is_none_or(|d| self.check_is_current(&d.asked));
        let same_scene = self.check_scene.done.as_ref().is_none_or(|d| d.asked.scene == self.asked_now().scene);
        let saved = self.editor.doc.path().is_some();
        egui::Window::new("Check Scene").collapsible(false).default_width(440.0).open(&mut open).show(ctx, |ui| {
            if self.check_scene.running.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Looking at the scene\u{2026}");
                    cancel = ui.button("Cancel").clicked();
                });
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                return;
            }
            if !self.check_scene.note.is_empty() {
                ui.label(&self.check_scene.note);
            }
            if let Some(done) = &self.check_scene.done {
                if !current {
                    ui.colored_label(ui.visuals().warn_fg_color, "The scene has changed since this check.");
                }
                if !done.asked.knows_speakers {
                    ui.label("Nobody's lines are known here, so mouths and speakers out of view were not checked. Lip Sync All Characters finds them.");
                }
                if done.result.flags.is_empty() {
                    ui.label(format!("No problems found in {} pictures of scene {}.", done.result.frames.len(), done.asked.number));
                }
                egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
                    for (i, flag) in done.result.flags.iter().enumerate() {
                        ui.push_id(i, |ui| {
                            ui.horizontal(|ui| {
                                if ui.add_enabled(same_scene, egui::Button::new(format!("Go to {}", flag.frame))).clicked() {
                                    go = Some(flag.frame);
                                }
                                ui.strong(heading(flag.kind));
                                ui.add(egui::Label::new(&flag.message).wrap());
                            });
                        });
                    }
                });
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                again = ui.button("Check Again").clicked();
                let button = ui.add_enabled(saved && self.check_scene.done.is_some(), egui::Button::new("Save Report"));
                save = button.on_hover_text("Writes a page with pictures beside the document").on_disabled_hover_text("Save the document first").clicked();
            });
        });
        if cancel && let Some(running) = &self.check_scene.running {
            self.tasks.cancel(running.task);
        }
        if let Some(frame) = go {
            self.go_to_checked_frame(frame);
        }
        if save {
            self.save_check_report();
        }
        if again {
            self.check_scene_start();
        }
        self.check_scene.open = open;
    }

    /// `frame` counts from 1, as the list shows it.
    fn go_to_checked_frame(&mut self, frame: u32) {
        self.editor.set_frame(frame.saturating_sub(1));
    }

    fn save_check_report(&mut self) {
        let Some(done) = &self.check_scene.done else { return };
        let number = done.asked.number;
        let Some(folder) = self.check_report_folder(number) else { return };
        // Only the pictures the list talks about.
        let thumbs = done
            .result
            .flags
            .iter()
            .filter_map(|f| {
                let near = done.result.frames.iter().min_by_key(|p| p.frame.abs_diff(f.frame))?;
                Some(((f.scene, f.frame), near.clone()))
            })
            .collect();
        self.editor.status = Some(match crate::shot_checks::write_report(&folder, &done.result.flags, &thumbs) {
            Ok(()) => format!("Check Scene: report saved in {}", folder.display()),
            Err(e) => format!("Check Scene: the report could not be saved: {e}"),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shot_checks::{Flag, SampledFrame};

    fn app() -> App {
        let mut app = App::new(buzz_render::GpuPreference::Automatic);
        app.recovery.found.clear();
        app
    }

    fn a_result(app: &App) -> Done {
        let flag = Flag { scene: 1, frame: 7, kind: FlagKind::OffFrame, characters: vec!["Raju".into()], message: "Raju speaks at frame 7 but is off camera".into() };
        let picture = SampledFrame { frame: 7, width: 2, height: 2, pixels: vec![200; 16] };
        Done { asked: app.asked_now(), result: CheckSceneResult { flags: vec![flag], frames: vec![picture], failed_frames: Vec::new() } }
    }

    fn wait(app: &mut App) {
        for _ in 0..600 {
            app.poll_check_scene();
            if app.check_scene.running.is_none() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("the check never ended");
    }

    #[test]
    fn a_check_runs_in_the_background_and_changes_nothing() {
        let mut app = app();
        app.editor.doc.edit("Frames", |s| {
            s.set_frame_count(13);
        });
        app.editor.doc.end_gesture();
        let (before, undo) = (app.editor.doc.scene().revision(), app.editor.doc.can_undo());
        app.check_scene_start();
        assert!(app.check_scene.open && app.check_scene.running.is_some());
        wait(&mut app);
        let done = app.check_scene.done.as_ref().expect("a result");
        assert_eq!(done.result.frames.len() + done.result.failed_frames.len(), 3, "frames 1, 7 and 13");
        assert!(app.check_is_current(&done.asked));
        assert_eq!(app.editor.doc.scene().revision(), before);
        assert_eq!(app.editor.doc.can_undo(), undo);
        app.editor.doc.edit("Frames", |s| {
            s.set_frame_count(20);
        });
        assert!(!app.check_is_current(&app.check_scene.done.as_ref().unwrap().asked), "the window says the scene has changed");
    }

    #[test]
    fn go_to_puts_the_playhead_on_the_frame_the_list_names() {
        let mut app = app();
        app.editor.doc.edit("Frames", |s| {
            s.set_frame_count(30);
        });
        app.go_to_checked_frame(7);
        assert_eq!(app.editor.current_frame, 6);
    }

    #[test]
    fn the_agent_gets_the_problems_once_the_check_is_done() {
        let mut app = app();
        assert_eq!(app.agent_check_scene(false)["state"], "running");
        assert!(!app.check_scene.open, "an agent's check opens no window");
        wait(&mut app);
        app.check_scene.done = Some(a_result(&app));
        let said = app.agent_check_scene(false);
        assert_eq!(said["state"], "done");
        assert_eq!(said["problems"][0]["frame"], 7);
        assert_eq!(said["problems"][0]["kind"], "OffFrame");
        assert_eq!(app.agent_check_scene(true)["state"], "running", "asked to look again");
        wait(&mut app);
    }

    #[test]
    fn a_report_is_saved_beside_the_document() {
        let dir = std::env::temp_dir().join(format!("buzz-check-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = app();
        assert_eq!(app.check_report_folder(1), None, "an unsaved document has nowhere beside it");
        app.editor.doc.save_as(&dir.join("film.buzz")).unwrap();
        app.check_scene.done = Some(a_result(&app));
        app.save_check_report();
        let page = std::fs::read_to_string(dir.join("film check scene 1").join("report.html")).unwrap();
        assert!(page.contains("Raju speaks at frame 7"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
