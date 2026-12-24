//! Scripting: BuzzAnimate's equivalent of Animate's JSFL.
//!
//! A script is JavaScript that drives the document the way a person would —
//! `fl.getDocumentDOM()`, `document.addNewRectangle(...)`, `fl.trace(...)`.
//! Animate's own vocabulary is used throughout, so somebody with a shelf of
//! JSFL commands recognises what they are reading.
//!
//! # Two properties that are not optional
//!
//! **A script cannot hang the application.** QuickJS is given an interrupt
//! handler and a deadline, so `while (true) {}` stops with an error instead of
//! wedging the window. It also gets a memory ceiling and a stack limit, so a
//! runaway allocation or an infinite recursion fails the script rather than
//! the process. Scripting is the one feature where the user runs arbitrary
//! code inside the editor; it has to be the feature least able to break it.
//!
//! **A script is one undo step.** The whole run happens against a single
//! [`Scene`], and the caller commits that scene in one edit — so a script that
//! draws four hundred rectangles is one Ctrl+Z, not four hundred.
//!
//! # How the API is built
//!
//! Rust exposes a flat set of primitives on a hidden `__host` object, and a
//! JavaScript prelude shapes those into the `fl` and `document` objects the
//! user actually calls. That split is deliberate: the Rust side stays plain
//! functions with no lifetime gymnastics, and the *shape* of the API — the
//! part that has to match Animate — is written in readable JavaScript that can
//! be diffed against Animate's documentation.
//!
//! # Deviation from the plan
//!
//! PROGRESS.md's CP-8.1 said scripts would "submit through the same command
//! queue". They do not: they mutate a working copy of the scene directly. A
//! queue cannot answer a read *after* a write — `doc.addNewRectangle(); doc.
//! selection.length` would be wrong — and read-after-write is most of what a
//! script does. One undo step, which is what the queue was for, is achieved by
//! committing the working copy in a single edit.

mod film;
mod host;
mod samples;
mod shelf;
mod symtl;
pub mod tunables;
pub mod xmlui;

pub use samples::{Sample, samples};

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use buzz_scene::{CameraKey, LayerId, LayerKind, ObjectId, Scene};

/// The JavaScript the prelude runs to build `fl` and `document`.
const PRELUDE: &str = include_str!("prelude.js");

/// What the script is allowed to consume.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Wall-clock budget. A script that exceeds it is interrupted.
    pub time: Duration,
    /// Bytes the engine may allocate.
    pub memory: usize,
    /// Stack bytes, which is what bounds runaway recursion.
    pub stack: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            // Long enough for a script that builds a few thousand shapes,
            // short enough that a mistake is an annoyance rather than a
            // reason to kill the application.
            time: Duration::from_secs(5),
            memory: 64 * 1024 * 1024,
            stack: 1024 * 1024,
        }
    }
}

/// Editor state a script can read and change, beyond the document itself.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScriptContext {
    pub current_frame: u32,
    pub selection: Vec<ObjectId>,
    pub active_layer: Option<LayerId>,
    /// The layers selected on the timeline when the script started, for
    /// `timeline.getSelectedLayers()` (user 2026-11-29: Alt+X "shall only
    /// clear the selected layers").
    pub selected_layers: Vec<LayerId>,
    /// The Configuration folder `fl.configURI` points at, and the only place
    /// `fl.runScript` will read from.
    ///
    /// A shelf of JSFL commands is not 71 separate programs: they open by
    /// pulling in a shared file of settings —
    /// `fl.runScript(fl.configURI + "Commands/commonVariables.jsfl")` — and
    /// everything after that line depends on the variables it defines. Without
    /// somewhere to read that from, a script either fails on its first line or,
    /// worse, swallows the error and runs on with every setting undefined.
    ///
    /// **This is also the sandbox boundary.** Reading files is a capability a
    /// script otherwise does not have, so it is confined to this one directory:
    /// a script may read the scripts that live beside it and nothing else.
    /// `None` disables reading altogether.
    pub config_dir: Option<std::path::PathBuf>,

    /// **Where the asset library lives**, and the only place a script may
    /// write to.
    ///
    /// The same reasoning as `config_dir` above, one door further: assets are a
    /// cast and a set that outlive the document, so an unattended film that
    /// builds a cast has to be able to file it and a later one has to be able
    /// to fetch it. Confined to this directory, and `None` turns it off.
    pub asset_root: Option<std::path::PathBuf>,

    /// **Answers for `prompt()`, in the order the script asks.**
    ///
    /// A script runs with nobody watching, so the first pass through it can
    /// only answer its own `prompt()` calls with the default it offered —
    /// which is exactly what happens when this is empty, and is today's
    /// unattended behaviour unchanged. A caller that wants to *ask* first
    /// (the Actions panel does) runs the script once to collect the
    /// questions, shows them to a person with their defaults, and runs it a
    /// second time with their answers here — discarding the first run's
    /// document changes rather than committing them, since that run was only
    /// ever a rehearsal to find out what to ask.
    pub prompt_answers: Vec<String>,

    /// **Settings the user changed for a command** (J5): `(file stem, name,
    /// literal)`. When the script pulls in `commonVariables.jsfl` through
    /// `fl.runScript`, the overrides filed under that stem are written into the
    /// text it loads, so a value edited once applies to every command that
    /// includes the file. The command's own overrides are applied to its text
    /// by the caller, with [`tunables::apply`]. Never written to disk.
    pub overrides: Vec<(String, String, String)>,

    /// **What the host does for the script that a script cannot do for itself**
    /// (J6): ask a person a question, trace a bitmap. Empty, a run is
    /// unattended -- `prompt` answers its default, `confirm` says yes, a
    /// file picker is cancelled, and `traceBitmap` says it is unavailable.
    pub hooks: Hooks,

    /// **The dialogue under the open timeline**, for a script that times itself
    /// to speech (`fl.buzzAnimate.lineEnd`). `None`: there is none, or the
    /// host did not measure it.
    pub dialogue: Option<Dialogue>,

    /// **Which way the selected character's eyes turn to meet the one it is
    /// talking to** — the nearest other character on the stage — as a unit
    /// vector in its head's own space, x right and y down
    /// (`fl.buzzAnimate.listener()`). `None`: nobody else is there, or the
    /// host did not look.
    pub listener: Option<(f64, f64)>,

    /// **A lip sync the script asked for** (`fl.buzzAnimate.lipSync(start,
    /// end)`), in frames of the timeline it left open: the host runs it on
    /// the selected mouth once the run is committed. Animate has no way for a
    /// script to do this; its own commands stop and ask for the Lip Syncing
    /// button instead.
    pub lip_sync: Option<(u32, u32)>,

    /// **The master audio layer on the scene the script starts on**, when the
    /// sequence has one (Sequence ▸ Set Master Audio): a layer no script may
    /// rename or key. The dialogue is the timeline every shot is cut against,
    /// so a command that keys every layer at the playhead, or renames the
    /// lot, passes it by — with a line in the trace — and carries on with the
    /// rest. A Master Audio guide inside a symbol (`Layer::audio_guide`) is
    /// kept the same way without being named here. `None`: no master audio,
    /// or it lives on another scene.
    pub master_audio: Option<LayerId>,
}

/// A question a script puts to a person (JSFL's `prompt`, `confirm`,
/// `fl.xmlPanel`, `fl.browseForFileURL`).
#[derive(Debug, Clone, PartialEq)]
pub enum Question {
    Prompt { message: String, default: String },
    Confirm { message: String },
    /// An XMLUI dialog, already read into its controls.
    Form(xmlui::Form),
    PickFile { title: String, save: bool },
}

/// What the person answered.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Text(String),
    Yes(bool),
    /// `(control id, value)` of every control, for an accepted XMLUI dialog.
    Form(Vec<(String, String)>),
    File(std::path::PathBuf),
    /// Closed without answering (Cancel, Esc, or the script was stopped).
    Cancelled,
}

/// Asks a person. Called on the script's thread and **blocks until answered**;
/// the time spent waiting does not count against the script's time limit.
pub type AskFn = Arc<dyn Fn(Question) -> Answer + Send + Sync>;

/// Trace the bitmaps `ids` on `layer` at `frame` of the open timeline into
/// shapes (Trace Bitmap, the Bold trace); returns the new shapes' ids.
pub type TraceFn = Arc<
    dyn Fn(&mut Scene, LayerId, u32, &[ObjectId]) -> Result<Vec<ObjectId>, String> + Send + Sync,
>;

/// The host's side of the J6 dialogs and Trace Bitmap. See
/// [`ScriptContext::hooks`].
#[derive(Clone, Default)]
pub struct Hooks {
    pub ask: Option<AskFn>,
    pub trace: Option<TraceFn>,
}

impl std::fmt::Debug for Hooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hooks")
            .field("ask", &self.ask.is_some())
            .field("trace", &self.trace.is_some())
            .finish()
    }
}

impl PartialEq for Hooks {
    fn eq(&self, other: &Self) -> bool {
        match (&self.ask, &other.ask) {
            (None, None) => {}
            (Some(a), Some(b)) if Arc::ptr_eq(a, b) => {}
            _ => return false,
        }
        match (&self.trace, &other.trace) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// Where a shelf of JSFL commands lives on this machine.
///
/// BuzzAnimate's own Configuration folder first, then its saved-commands
/// folder, then Animate's (Windows and Mac) — because somebody with a shelf of
/// commands built up over years has it in Animate's Configuration directory,
/// and asking them to move it to use it here would be the whole cost of
/// switching for no benefit. Newest Animate first, since a script shelf
/// follows the version it was written against. Whichever holds a `Commands`
/// folder of `.jsfl` files wins ([`pick_config_dir`]).
///
/// `None` when neither exists, which turns `fl.runScript` off rather than
/// pointing it somewhere arbitrary.
pub fn default_config_dir() -> Option<std::path::PathBuf> {
    pick_config_dir(config_dir_candidates())
}

/// Every place a shelf may live, in order of preference.
pub fn config_dir_candidates() -> Vec<std::path::PathBuf> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();

    // `<config>/BuzzAnimate/Configuration`, laid out exactly as Animate's
    // Configuration folder is — a `Commands/` folder beneath it — so a shelf
    // copied over from Animate works unchanged, `fl.configURI + "Commands/…"`
    // and all. On Windows that is `%APPDATA%`, on a Mac `~/.config`.
    if let Some(dir) = dirs_next_config() {
        candidates.push(dir);
    }

    // The folder saved commands already live in
    // (`buzz_doc::commands::commands_root`). It holds nothing but scripts, so
    // `fl.configURI` points straight at it and a command written for it drops
    // the `"Commands/"` segment.
    candidates.push(buzz_doc::commands::commands_root());

    // Animate's, newest first: Windows keeps them under `%LOCALAPPDATA%`, a
    // Mac under `~/Library/Application Support`.
    let mut adobe_roots: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        adobe_roots.push(std::path::Path::new(&local).join("Adobe"));
    }
    if cfg!(target_os = "macos")
        && let Some(home) = std::env::var_os("HOME")
    {
        adobe_roots.push(std::path::PathBuf::from(home).join("Library/Application Support/Adobe"));
    }
    for adobe in adobe_roots {
        let mut versions: Vec<std::path::PathBuf> = std::fs::read_dir(&adobe)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("Animate"))
            })
            .collect();
        versions.sort();
        for version in versions.into_iter().rev() {
            candidates.push(version.join("en_US").join("Configuration"));
        }
    }
    candidates
}

/// Does `dir` hold a shelf — a `Commands` folder with at least one `.jsfl`?
pub fn has_jsfl_shelf(dir: &std::path::Path) -> bool {
    std::fs::read_dir(dir.join("Commands")).into_iter().flatten().flatten().any(|e| {
        e.path()
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| x.eq_ignore_ascii_case("jsfl"))
    })
}

/// The first candidate that holds a shelf of JSFL commands; failing that, the
/// first that exists at all.
///
/// A folder of saved Actions scripts must not shadow a real shelf further down
/// the list: that is how a Mac — where only BuzzAnimate's own folder used to be
/// looked at — ended up with `fl.configURI` pointing somewhere without
/// `Commands/commonVariables.jsfl`, and every command that opens by reading it
/// running with its settings undefined.
fn pick_config_dir(candidates: Vec<std::path::PathBuf>) -> Option<std::path::PathBuf> {
    candidates
        .iter()
        .find(|path| has_jsfl_shelf(path))
        .or_else(|| candidates.iter().find(|path| path.is_dir()))
        .cloned()
}

/// `<config>/BuzzAnimate/Configuration`: `%APPDATA%` on Windows, otherwise
/// `$XDG_CONFIG_HOME` or `~/.config` — the same base the workspace and saved
/// commands use, so everything BuzzAnimate keeps for a person is in one place.
pub fn dirs_next_config() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))?;
    Some(base.join("BuzzAnimate").join("Configuration"))
}

/// A way for the host to stop a script that is already running.
///
/// Shared and `'static` because it ends up inside QuickJS's interrupt handler,
/// which the engine owns; `Send + Sync` because the script may be running on a
/// thread while the Stop button is pressed on another.
pub type StopSignal = Arc<dyn Fn() -> bool + Send + Sync>;

/// **The loudness of the dialogue, frame by frame**, from the timeline frame
/// it starts on (`buzz_audio::Clip::frame_levels`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Dialogue {
    pub start: u32,
    pub levels: std::sync::Arc<Vec<f32>>,
}

/// **Where the line spoken at `from` stops**, in timeline frames: speech is
/// looked for from `from` on (a playhead parked just before a line finds that
/// line), and the line runs until the first pause of `pause` frames. A short
/// breath inside a sentence is not a pause. `None` when nothing is spoken
/// from `from` on.
pub fn line_end(dialogue: &Dialogue, from: u32, pause: usize) -> Option<u32> {
    let levels = &dialogue.levels;
    let mut audible: Vec<f32> = levels.iter().copied().filter(|l| *l > 1e-4).collect();
    if audible.is_empty() {
        return None;
    }
    audible.sort_by(|a, b| a.total_cmp(b));
    let speaking = audible[(audible.len() - 1) * 9 / 10];
    let quiet = speaking * 0.1;
    let begin = from.saturating_sub(dialogue.start) as usize;
    let first = (begin..levels.len()).find(|f| levels[*f] > quiet)?;
    let mut last_loud = first;
    for (f, level) in levels.iter().enumerate().skip(first) {
        if *level > quiet {
            last_loud = f;
        } else if f - last_loud >= pause {
            break;
        }
    }
    Some(dialogue.start + last_loud as u32 + 1)
}

/// What a run produced.
#[derive(Debug, Clone, Default)]
pub struct ScriptOutcome {
    /// Everything the script passed to `fl.trace`, in order.
    pub trace: Vec<String>,
    /// Everything the script raised through `alert`, `prompt` or `confirm`.
    ///
    /// A script runs without a person watching it, so a modal question has
    /// nobody to answer it. Rather than fail — which is what an undefined
    /// `alert` did, and it stopped twenty of the commands on a real shelf at
    /// their first line of error handling — the question is recorded and
    /// answered with its own default, and the host shows the list afterwards.
    pub alerts: Vec<String>,
    /// Every `prompt()` question the script asked, with the default it
    /// offered — in the order it asked them.
    ///
    /// Separate from [`Self::alerts`], which still gets a "question -
    /// answered ..." line for each one so the trace log reads exactly as it
    /// always has. This is for a caller that wants to *ask* rather than
    /// silently answer: show each question with its default, editable, and
    /// run the script again with the answers in
    /// [`ScriptContext::prompt_answers`].
    pub prompts: Vec<(String, String)>,
    /// The failure, already formatted for a person, or `None` on success.
    pub error: Option<String>,
    /// Editor state as the script left it.
    pub context: ScriptContext,
    /// Did the document actually change?
    pub changed: bool,
    /// True when the host asked it to stop, rather than it finishing or
    /// failing on its own.
    pub stopped: bool,
    /// The script called `document.save()` (or `fl.saveDocumentAs`). A script
    /// works on a copy of the scene, so the save is the host's to do, after it
    /// has committed the run.
    pub save_requested: bool,
    pub elapsed: Duration,
}

impl ScriptOutcome {
    pub fn succeeded(&self) -> bool {
        self.error.is_none()
    }

    /// A line for the status bar.
    pub fn summary(&self) -> String {
        if self.stopped {
            return "Script stopped".to_string();
        }
        match &self.error {
            Some(_) => "Script failed".to_string(),
            None if self.changed => format!(
                "Script finished in {:.0} ms",
                self.elapsed.as_secs_f64() * 1000.0
            ),
            None => "Script finished; the document is unchanged".to_string(),
        }
    }
}

/// Everything the host functions read and write during a run.
///
/// # Why this holds the whole film rather than one scene
///
/// A script used to be handed a single [`Scene`], which is right for the thing
/// scripting was first for — a repetitive edit inside the shot you are looking
/// at. It is the wrong shape for the thing scripting turned out to be needed
/// for: a **film** is several scenes, and a script that can build one shot and
/// then has no way to reach the second is a script that cannot make a film.
///
/// So the state carries every scene and an index saying which one the calls
/// operate on, exactly as the editor carries a scene list and a current scene.
/// A one-scene run is the same thing with a list of one, which is why
/// [`run`] is unchanged for every caller that had one.
pub(crate) struct State {
    /// Every scene in the document, in the order they play.
    pub scenes: Vec<Scene>,
    /// Their names, one per scene. A name belongs to the *document*, not to the
    /// scene -- which is where `buzz_doc` keeps it -- so it is carried
    /// alongside rather than fetched from the scene, and the two lists are kept
    /// the same length by every call that adds to either.
    pub names: Vec<String>,
    /// Which one the document calls act on.
    pub current: usize,
    pub context: ScriptContext,
    pub trace: Vec<String>,
    pub alerts: Vec<String>,
    /// Every `prompt()` question asked so far, with its default — see
    /// [`ScriptOutcome::prompts`].
    pub prompts: Vec<(String, String)>,
    /// How many of `context.prompt_answers` have been consumed so far. A
    /// script that asks the same question twice gets its own two answers, in
    /// order, rather than the same one both times.
    pub prompt_index: usize,
    /// Sounds the host decoded before the run, offered to the script by index.
    ///
    /// A script cannot open a file — that is the sandbox, and it stays. What
    /// the *host* opened on its way in is a different thing, and a dialogue
    /// track a script can attach and lip-sync against is most of what an
    /// unattended film needs that a scene alone does not carry.
    pub sounds: Vec<buzz_audio::Clip>,

    // -- the JSFL command-shelf subset (Impl J) -----------------------------
    //
    // Animate's own timeline selection: which layer `setSelectedLayers` last
    // named, and the frame ranges `setSelectedFrames` last named for it —
    // `removeFrames`, `clearKeyframes`, `copyFrames`, `pasteFrames` and
    // `createMotionTween` all act on this rather than on an argument, exactly
    // as their JSFL originals do. It lives only for this one run: Animate's
    // own timeline selection does not survive between separate script runs
    // either.
    /// The layer index `setSelectedLayers` last named.
    pub selected_layer: Option<i32>,
    /// `(layerIndex, start, end)` triples, `end` exclusive — Animate's own
    /// convention for `getSelectedFrames`, kept here so a value it returned
    /// can be fed straight back into `setSelectedFrames`.
    pub selected_ranges: Vec<(i32, u32, u32)>,
    /// What `copyFrames` last copied, for `pasteFrames` to lay back down: one
    /// entry per copied range.
    pub frame_clip: Vec<(LayerId, buzz_scene::timeline::FrameSegment)>,
    /// `selected_ranges` came from picking layers, not frames: every frame.
    pub whole_layers: bool,
    /// Set by `document.save()`; see [`ScriptOutcome::save_requested`].
    pub save_requested: bool,
    /// Which layer an element id was last seen on (filled by `frame.elements`),
    /// so reading a property of one of thousands of elements does not search
    /// the whole document for it every time.
    pub layer_hint: RefCell<std::collections::HashMap<u64, LayerId>>,
    /// Files the person picked in a file dialog during this run (J6): the only
    /// paths outside the script folders that `document.importFile` may read.
    pub granted_files: Vec<std::path::PathBuf>,
    /// The playhead of each timeline the script left to enter a symbol, so
    /// leaving it puts the outer timeline's playhead back (Animate keeps one per
    /// timeline).
    pub frame_stack: Vec<u32>,
    /// The colour an instance had before a layer colour transform was set on it,
    /// by `(object id, keyframe start)`, so setting the transform twice replaces
    /// it instead of stacking (J6).
    pub layer_fx_base: std::collections::HashMap<(u64, u32), buzz_scene::ColorTransform>,
    /// Nanoseconds the script spent waiting for a person, which the time limit
    /// does not count.
    pub waited: Arc<std::sync::atomic::AtomicU64>,
    /// Which scene (by index here) and layer the master audio is
    /// (`ScriptContext::master_audio`), so a script that switches scenes is
    /// not stopped on another scene's layer of the same id.
    pub master_audio: Option<(usize, LayerId)>,
    /// Every `insertKeyframe` the script asked for — scene, layer, frame —
    /// refused or not, so a key on every layer can reach the camera too
    /// (see [`key_the_camera_with_the_layers`]).
    pub keyed: Vec<(usize, LayerId, u32)>,
}

impl State {
    /// The scene the script is working on.
    ///
    /// Clamped rather than panicking: `current` is only ever set through
    /// `setSceneIndex`, which range-checks, but a scene removed underneath it
    /// must not take the run down.
    pub(crate) fn scene(&self) -> &Scene {
        let i = self.current.min(self.scenes.len().saturating_sub(1));
        &self.scenes[i]
    }

    pub(crate) fn scene_mut(&mut self) -> &mut Scene {
        let i = self.current.min(self.scenes.len().saturating_sub(1));
        &mut self.scenes[i]
    }
}

/// Run `source` against `scene`.
///
/// The scene is modified in place, so the caller can commit it in one edit.
/// A failing script leaves whatever it managed to do before the error —
/// exactly as Animate does, and far more useful than silently discarding an
/// hour of generated artwork because the last line had a typo.
pub fn run(
    scene: &mut Scene,
    context: ScriptContext,
    source: &str,
    limits: &Limits,
) -> ScriptOutcome {
    run_until(scene, context, source, limits, None)
}

/// Run `source`, with a way to stop it.
///
/// `stop` is consulted from inside QuickJS's interrupt handler, so it is asked
/// the same way the time limit is — often, and between bytecodes rather than
/// between statements. That is what makes Stop take effect on the spot instead
/// of at the end of whatever loop the script is in.
pub fn run_until(
    scene: &mut Scene,
    context: ScriptContext,
    source: &str,
    limits: &Limits,
    stop: Option<StopSignal>,
) -> ScriptOutcome {
    let mut film = Film {
        scenes: vec![scene.clone()],
        names: vec!["Scene 1".to_string()],
        current: 0,
        sounds: Vec::new(),
    };
    let outcome = run_film(&mut film, context, source, limits, stop);
    // A one-scene caller gets its one scene back. If the script added scenes it
    // had nowhere to put them, which is why `run_film` exists and this does not
    // silently drop them without saying so — see `Film::scenes`.
    if let Some(first) = film.scenes.into_iter().next() {
        *scene = first;
    }
    outcome
}

/// **Every scene a script can reach, and the sounds it was handed.**
///
/// The unit a film-making script operates on. A caller that has only one scene
/// keeps using [`run`]; a caller that has a document uses this, and the script
/// can then add shots, switch between them and lip-sync a track across them.
#[derive(Default)]
pub struct Film {
    /// The scenes, in the order they play.
    pub scenes: Vec<Scene>,
    /// Their names, in the same order.
    pub names: Vec<String>,
    /// Which one the script starts on.
    pub current: usize,
    /// Tracks the host decoded before the run. A script attaches these by
    /// index; it still cannot open a file of its own.
    pub sounds: Vec<buzz_audio::Clip>,
}

/// **Run `source` against a whole film.**
///
/// The scenes are modified in place — added to, reordered, switched between —
/// so the caller commits the lot in one edit exactly as it committed one scene.
pub fn run_film(
    film: &mut Film,
    context: ScriptContext,
    source: &str,
    limits: &Limits,
    stop: Option<StopSignal>,
) -> ScriptOutcome {
    let started = Instant::now();
    if film.scenes.is_empty() {
        film.scenes.push(Scene::default());
    }
    while film.names.len() < film.scenes.len() {
        film.names.push(format!("Scene {}", film.names.len() + 1));
    }
    let before: Vec<u64> = film.scenes.iter().map(|s| s.revision()).collect();

    let current = film.current.min(film.scenes.len() - 1);
    let master_audio = context.master_audio.map(|layer| (current, layer));
    let state = Rc::new(RefCell::new(State {
        // Cheap: a scene is copy-on-write, so this shares its artwork until
        // the script actually changes something.
        scenes: film.scenes.clone(),
        names: film.names.clone(),
        current,
        context,
        trace: Vec::new(),
        alerts: Vec::new(),
        prompts: Vec::new(),
        prompt_index: 0,
        sounds: film.sounds.clone(),
        selected_layer: None,
        selected_ranges: Vec::new(),
        frame_clip: Vec::new(),
        whole_layers: false,
        save_requested: false,
        layer_hint: RefCell::new(std::collections::HashMap::new()),
        granted_files: Vec::new(),
        frame_stack: Vec::new(),
        layer_fx_base: std::collections::HashMap::new(),
        waited: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        master_audio,
        keyed: Vec::new(),
    }));

    let (error, stopped) = evaluate(&state, source, limits, stop);

    // Take the work back out, whether or not the script finished. A partial
    // result is still the user's work.
    let mut finished = Rc::try_unwrap(state)
        .unwrap_or_else(|rc| RefCell::new(rc.borrow().clone_state()))
        .into_inner();
    key_the_camera_with_the_layers(&mut finished);

    let after: Vec<u64> = finished.scenes.iter().map(|s| s.revision()).collect();
    let changed = after != before;
    film.scenes = finished.scenes;
    film.names = finished.names;
    film.current = finished.current.min(film.scenes.len().saturating_sub(1));

    ScriptOutcome {
        trace: finished.trace,
        alerts: finished.alerts,
        prompts: finished.prompts,
        error,
        context: finished.context,
        changed,
        stopped,
        save_requested: finished.save_requested,
        elapsed: started.elapsed(),
    }
}

/// **A keyframe on every layer keys the camera too.** In Animate the camera
/// is a layer, so a command that F6s every layer at a frame (Shift+S's
/// `addKeyframeOnAllLayersCurrentFrame`) keys it with the rest. Here it is a
/// track of its own that `timeline.layers` never lists, so the run makes up
/// for it: where the script keyed, on the main timeline, every layer that
/// holds frames — folders and sound layers aside, as such a command skips
/// them — the camera gets a key there too, holding the shot it has there.
/// Only a camera that is on and unlocked, and not where it has a key already.
fn key_the_camera_with_the_layers(state: &mut State) {
    let mut frames: Vec<(usize, u32)> = state.keyed.iter().map(|&(scene, _, frame)| (scene, frame)).collect();
    frames.sort_unstable();
    frames.dedup();
    for (index, frame) in frames {
        let Some(scene) = state.scenes.get_mut(index) else {
            continue;
        };
        let camera = scene.camera();
        if scene.editing_symbol().is_some() || !camera.enabled || camera.locked || camera.has_key_at(frame) {
            continue;
        }
        let master = state.master_audio.and_then(|(s, layer)| (s == index).then_some(layer));
        let needed: Vec<LayerId> = scene
            .layers()
            .iter()
            .filter(|l| {
                l.kind != LayerKind::Folder
                    && Some(l.id) != master
                    && !l.audio_guide
                    && !l.name.to_lowercase().contains("sound")
                    && !l.frames.keyframes().iter().any(|k| k.sound.is_some())
            })
            .map(|l| l.id)
            .collect();
        if needed.is_empty() || !needed.iter().all(|&id| state.keyed.contains(&(index, id, frame))) {
            continue;
        }
        let Some(shot) = camera.state_at(frame) else {
            continue;
        };
        scene.camera_mut().set_key(CameraKey { frame, ..shot });
        state.trace.push(format!("Camera keyed at frame {} with the layers", frame + 1));
    }
}

impl State {
    /// Used only if a reference escaped into a closure the engine still holds.
    fn clone_state(&self) -> Self {
        Self {
            scenes: self.scenes.clone(),
            names: self.names.clone(),
            current: self.current,
            sounds: self.sounds.clone(),
            context: self.context.clone(),
            trace: self.trace.clone(),
            alerts: self.alerts.clone(),
            prompts: self.prompts.clone(),
            prompt_index: self.prompt_index,
            selected_layer: self.selected_layer,
            selected_ranges: self.selected_ranges.clone(),
            frame_clip: self.frame_clip.clone(),
            whole_layers: self.whole_layers,
            save_requested: self.save_requested,
            layer_hint: RefCell::new(self.layer_hint.borrow().clone()),
            granted_files: self.granted_files.clone(),
            frame_stack: self.frame_stack.clone(),
            layer_fx_base: self.layer_fx_base.clone(),
            waited: Arc::clone(&self.waited),
            master_audio: self.master_audio,
            keyed: self.keyed.clone(),
        }
    }
}

/// Build the engine, install the API, and evaluate.
///
/// Returns the failure, if any, and whether the host is what stopped it.
fn evaluate(
    state: &Rc<RefCell<State>>,
    source: &str,
    limits: &Limits,
    stop: Option<StopSignal>,
) -> (Option<String>, bool) {
    let runtime = match rquickjs::Runtime::new() {
        Ok(r) => r,
        Err(e) => {
            return (
                Some(format!("could not start the script engine: {e}")),
                false,
            );
        }
    };

    runtime.set_memory_limit(limits.memory);
    runtime.set_max_stack_size(limits.stack);

    // The deadline is what makes `while (true) {}` survivable. QuickJS calls
    // this periodically while executing; returning true aborts.
    //
    // The flag records that the abort *was* ours. QuickJS reports an interrupt
    // as an exception reading only "interrupted", which is indistinguishable
    // from a script that threw that word itself — so the cause is recorded at
    // the point it is known rather than guessed at from the message later.
    let timed_out = Arc::new(AtomicBool::new(false));
    let asked_to_stop = Arc::new(AtomicBool::new(false));
    let fired = Arc::clone(&timed_out);
    let asked = Arc::clone(&asked_to_stop);
    let deadline = Instant::now() + limits.time;
    let waited = Arc::clone(&state.borrow().waited);
    runtime.set_interrupt_handler(Some(Box::new(move || {
        // The host first: a person who pressed Stop is owed an answer sooner
        // than a clock is.
        if let Some(stop) = &stop
            && stop()
        {
            asked.store(true, Ordering::Relaxed);
            return true;
        }
        // The time a person took to answer a dialog is not the script's.
        if Instant::now() >= deadline + Duration::from_nanos(waited.load(Ordering::Relaxed)) {
            fired.store(true, Ordering::Relaxed);
            return true;
        }
        false
    })));

    let context = match rquickjs::Context::full(&runtime) {
        Ok(c) => c,
        Err(e) => {
            return (
                Some(format!("could not start the script context: {e}")),
                false,
            );
        }
    };

    let error = context.with(|ctx| {
        if let Err(e) = host::install(&ctx, state) {
            return Some(format!("could not install the script API: {e}"));
        }

        // The prelude shapes the host primitives into Animate's API. A failure
        // here is our bug, not the user's, so it says so.
        if let Err(e) = ctx.eval::<(), _>(PRELUDE) {
            // Stop can land while the prelude is still running — the user
            // pressed it the moment they pressed Run. Blaming our own prelude
            // for that would be both wrong and alarming.
            if asked_to_stop.load(Ordering::Relaxed) {
                return None;
            }
            return Some(format!(
                "the built-in script prelude failed, which is a defect in \
                 BuzzAnimate rather than in your script: {}",
                describe(&ctx, e)
            ));
        }

        // **Sloppy mode, like Animate's.** rquickjs evaluates strict by default,
        // and a shelf of JSFL written over years assigns to undeclared
        // variables (`startFrame = 0;`) and nobody noticed because Animate's
        // engine lets it. A strict run threw `startFrame is not defined` on a
        // script that works in Animate.
        let mut options = rquickjs::context::EvalOptions::default();
        options.strict = false;
        match ctx.eval_with_options::<rquickjs::Value, _>(source, options) {
            Ok(_) => None,
            Err(e) => {
                // `describe` also clears the pending exception, so it runs
                // either way and its answer is only preferred when the engine
                // stopped for a reason other than our deadline.
                let described = describe(&ctx, e);
                if asked_to_stop.load(Ordering::Relaxed) {
                    // Not a failure. The user asked, and what the script
                    // managed before then is kept, as it is for a timeout.
                    return None;
                }
                Some(if timed_out.load(Ordering::Relaxed) {
                    TIMED_OUT.to_string()
                } else {
                    described
                })
            }
        }
    });

    (error, asked_to_stop.load(Ordering::Relaxed))
}

/// Said whenever the deadline is what stopped the script. QuickJS's own word
/// for it — "interrupted" — does not tell the user what to change.
const TIMED_OUT: &str = "the script was stopped: it ran longer than the time \
                         limit allows, which usually means a loop that never ends";

/// Turn an engine error into something a person can act on.
fn describe(ctx: &rquickjs::Ctx<'_>, error: rquickjs::Error) -> String {
    if error.is_exception() {
        let exception = ctx.catch();
        if let Some(exception) = exception.as_exception() {
            let message = exception.message().unwrap_or_default();
            let stack = exception.stack().unwrap_or_default();

            if message.is_empty() && stack.is_empty() {
                return TIMED_OUT.to_string();
            }

            let mut text = if message.is_empty() {
                "script error".to_string()
            } else {
                message
            };
            // The first stack line carries the line number, which is the only
            // part of a QuickJS stack a user cares about.
            if let Some(first) = stack.lines().find(|l| !l.trim().is_empty()) {
                text.push_str(&format!("\n  {}", first.trim()));
            }
            return text;
        }
        // An exception that is not an Error object: a bare `throw "text"`.
        if let Some(text) = exception.as_string().and_then(|s| s.to_string().ok()) {
            return text;
        }
        return "the script threw a value that is not an error".to_string();
    }

    match error {
        rquickjs::Error::Allocation => {
            "the script ran out of memory, which usually means it built \
             something far larger than it meant to"
                .to_string()
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use buzz_scene::LayerKind;

    fn document() -> Scene {
        let mut scene = Scene::default();
        scene.add_layer("Second", LayerKind::Normal);
        scene
    }

    fn run_source(scene: &mut Scene, source: &str) -> ScriptOutcome {
        run(scene, ScriptContext::default(), source, &Limits::default())
    }

    /// **The master audio layer is never renamed or keyed by a script.** The
    /// sequence names it in the context; a Master Audio guide inside a symbol
    /// says what it is itself. Both are passed over with a line in the trace,
    /// and the command carries on with every other layer.
    #[test]
    fn the_master_audio_layer_is_left_alone_by_scripts() {
        let mut scene = document();
        let audio = scene.add_layer("Dialogue", LayerKind::Normal);
        scene.update_layer(audio, |l| {
            l.frames.insert_frame(29);
        });
        let context = ScriptContext { master_audio: Some(audio), ..Default::default() };
        let out = run(
            &mut scene,
            context,
            r#"
                var t = fl.getDocumentDOM().getTimeline();
                for (var i = 0; i < t.layers.length; i++) {
                    t.layers[i].name = "Part " + i;
                    t.setSelectedLayers(i);
                    t.insertKeyframe(5);
                }
            "#,
            &Limits::default(),
        );
        assert!(out.error.is_none(), "{:?}", out.error);
        let layers: Vec<_> = scene.layers().iter().collect();
        assert_eq!(layers[0].name, "Dialogue", "the master audio layer keeps its name");
        assert_eq!(layers[0].frames.keyframes().len(), 1, "and its one keyframe");
        assert_eq!(layers[1].name, "Part 1", "every other layer is renamed");
        assert!(layers[1].frames.keyframe_at(5).is_some_and(|k| k.start == 5), "and keyed");
        assert_eq!(layers[2].name, "Part 2");
        assert_eq!(out.trace.len(), 2, "a line per thing not done: {:?}", out.trace);
        assert!(out.trace[0].contains("Dialogue") && out.trace[0].contains("not renamed"), "{:?}", out.trace);
        assert!(out.trace[1].contains("not keyed"), "{:?}", out.trace);

        // A guide inside a symbol needs no context: the layer says what it is.
        let mut scene = Scene::default();
        let guide = scene.add_layer("Dialogue", LayerKind::Guide);
        scene.update_layer(guide, |l| l.audio_guide = true);
        let out = run_source(
            &mut scene,
            r#"
                var t = fl.getDocumentDOM().getTimeline();
                t.layers[0].name = "x";
                t.setSelectedLayers(0);
                t.insertBlankKeyframe(3);
            "#,
        );
        assert!(out.error.is_none(), "{:?}", out.error);
        let layer = scene.layers().get(guide).expect("the guide");
        assert_eq!(layer.name, "Dialogue");
        assert_eq!(layer.frames.keyframes().len(), 1);
    }

    /// **A script's insertKeyframe carries a character on** (user 2026-11-20):
    /// Shift+S partway into a span keeps the character on the frame number,
    /// as F6 does, instead of starting it again where its keyframe started.
    #[test]
    fn a_script_keyframe_keeps_a_character_on_the_frame_number() {
        let mut scene = Scene::default();
        let body = scene.add_symbol("body", buzz_scene::SymbolKind::Graphic, None);
        scene.library_mut().update(body, |s| {
            let first = s.layers.iter().next().unwrap().id;
            s.layers.update(first, |l| { l.frames.insert_frame(199); });
        });
        let layer = scene.layers().iter().next().unwrap().id;
        let id = scene.next_object_id();
        scene.update_layer(layer, |l| { l.frames.insert_frame(99); });
        scene.add_object_at(layer, 0, buzz_scene::Object::instance_of(id, body));
        let out = run_source(&mut scene, "var t = fl.getDocumentDOM().getTimeline(); t.setSelectedLayers(0); t.insertKeyframe(12);");
        assert!(out.error.is_none(), "{:?}", out.error);
        let first = scene.layers().get(layer).unwrap().objects_at(12)[0].instance().unwrap().first_frame;
        assert_eq!(first, 12, "frame 12 shows the body's 12");
    }

    /// **Alt+X (`clearAllKeyFrames.jsfl`) clears only from the playhead on**
    /// (user 2026-11-29): `setSelectedFrames(current, end)` then
    /// `clearKeyframes()` turns the keyframes in that range into frames and
    /// leaves every keyframe before the playhead — even the one whose span the
    /// playhead stands in. It used to remove the keyframe governing each
    /// selected frame, one more step back each frame, down to frame 1.
    #[test]
    fn clear_keyframes_leaves_the_keyframes_before_the_selection() {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().unwrap().id;
        scene.update_layer(layer, |l| {
            l.frames.insert_frame(99);
            for k in [10, 20, 30, 40, 50, 60] {
                l.frames.insert_keyframe(k);
            }
        });
        // The playhead on 35, inside the span that starts on 30.
        let out = run_source(
            &mut scene,
            "var t = fl.getDocumentDOM().getTimeline(); t.setSelectedLayers(0); t.setSelectedFrames(35, t.frameCount - 1); t.clearKeyframes();",
        );
        assert!(out.error.is_none(), "{:?}", out.error);
        let keys: Vec<u32> = scene.layers().get(layer).unwrap().frames.keyframes().iter().map(|k| k.start).collect();
        assert_eq!(keys, vec![0, 10, 20, 30], "only 40, 50 and 60 go");
        assert_eq!(scene.layers().get(layer).unwrap().frames.length(), 100, "no frames removed");
    }

    /// **`getSelectedLayers()` answers with the timeline's selected layers**
    /// (user 2026-11-29: Alt+X "shall only clear the selected layers"), as
    /// indices; with none selected, the current layer.
    #[test]
    fn a_script_reads_the_selected_layers() {
        let mut scene = Scene::default();
        let first = scene.layers().iter().next().unwrap().id;
        let second = scene.add_layer("two", buzz_scene::LayerKind::Normal);
        let third = scene.add_layer("three", buzz_scene::LayerKind::Normal);
        let index = |scene: &Scene, id: LayerId| scene.layers().iter().position(|l| l.id == id).unwrap();
        let want = {
            let mut v = vec![index(&scene, first), index(&scene, third)];
            v.sort();
            format!("{v:?}").replace(' ', "")
        };
        let context = ScriptContext { selected_layers: vec![third, first], active_layer: Some(second), ..Default::default() };
        let out = run(&mut scene, context, "fl.trace(JSON.stringify(fl.getDocumentDOM().getTimeline().getSelectedLayers()));", &Limits::default());
        assert!(out.error.is_none(), "{:?}", out.error);
        assert_eq!(out.trace.join(""), want);
        let context = ScriptContext { active_layer: Some(second), ..Default::default() };
        let out = run(&mut scene, context, "fl.trace(JSON.stringify(fl.getDocumentDOM().getTimeline().getSelectedLayers()));", &Limits::default());
        assert_eq!(out.trace.join(""), format!("[{}]", index(&scene, second)));
    }

    /// **Shift+S's "keyframe on all layers" keys the camera too**, as Animate's
    /// camera layer is one of the layers — holding the shot it has there. A
    /// key on only some of the layers, or a locked camera, leaves it alone.
    #[test]
    fn a_keyframe_on_every_layer_keys_the_camera() {
        let all = r#"
            var t = fl.getDocumentDOM().getTimeline();
            for (var i = 0; i < t.layers.length; i++) {
                if (t.layers[i].name.toLowerCase().indexOf("sound") !== -1) continue;
                t.setSelectedLayers(i);
                t.insertKeyframe(12);
            }
        "#;
        let filmed = || {
            let mut scene = document();
            scene.add_layer("sound fx", LayerKind::Normal);
            let camera = scene.camera_mut();
            camera.enabled = true;
            let mut key = CameraKey::new(0, buzz_geom::Point::new(40.0, 30.0));
            key.zoom = 2.0;
            camera.set_key(key);
            scene
        };

        let mut scene = filmed();
        let out = run_source(&mut scene, all);
        assert!(out.error.is_none(), "{:?}", out.error);
        let key = scene.camera().keys().iter().find(|k| k.frame == 12).expect("the camera is keyed at 12");
        assert_eq!((key.center, key.zoom), (buzz_geom::Point::new(40.0, 30.0), 2.0), "holding its shot");

        let mut scene = filmed();
        run_source(&mut scene, "var t = fl.getDocumentDOM().getTimeline(); t.setSelectedLayers(0); t.insertKeyframe(12);");
        assert!(!scene.camera().has_key_at(12), "one layer keyed is not every layer");

        let mut scene = filmed();
        scene.camera_mut().locked = true;
        run_source(&mut scene, all);
        assert!(!scene.camera().has_key_at(12), "a locked camera is not keyed");
    }

    /// Speech from frame 10 to 40 with a 4-frame breath at 25, then quiet
    /// until 70, then another line to 90: the dialogue starts on frame 100.
    fn two_lines() -> Dialogue {
        let mut levels = vec![0.0f32; 100];
        for f in (10..40).chain(70..90) {
            levels[f] = 0.5;
        }
        for level in &mut levels[25..29] {
            *level = 0.01;
        }
        Dialogue { start: 100, levels: std::sync::Arc::new(levels) }
    }

    /// **A line ends at the first real pause**: a breath inside it does not
    /// end it, a playhead parked just before it finds it, and after the last
    /// line there is nothing to find.
    #[test]
    fn a_spoken_line_ends_at_the_first_real_pause() {
        let d = two_lines();
        assert_eq!(line_end(&d, 100, 12), Some(140), "from before the line");
        assert_eq!(line_end(&d, 115, 12), Some(140), "from inside it, over the breath");
        assert_eq!(line_end(&d, 145, 12), Some(190), "the next line");
        assert_eq!(line_end(&d, 195, 12), None, "nothing more is said");
    }

    /// **`fl.buzzAnimate`** reads the line's end and files a lip sync for the
    /// host; a command written for Animate tests for it first.
    #[test]
    fn a_command_can_time_itself_to_the_dialogue_and_ask_for_a_lip_sync() {
        let mut scene = Scene::default();
        let context = ScriptContext { current_frame: 112, dialogue: Some(two_lines()), ..Default::default() };
        let out = run(
            &mut scene,
            context,
            r#"
                var t = fl.getDocumentDOM().getTimeline();
                if (fl.buzzAnimate) {
                    var end = fl.buzzAnimate.lineEnd(t.currentFrame);
                    fl.trace("ends " + end);
                    fl.buzzAnimate.lipSync(t.currentFrame, end);
                }
            "#,
            &Limits::default(),
        );
        assert!(out.error.is_none(), "{:?}", out.error);
        assert_eq!(out.trace, vec!["ends 140".to_string()]);
        assert_eq!(out.context.lip_sync, Some((112, 140)));
    }

    /// **`fl.buzzAnimate.listener()`** hands a talking command the way to
    /// the character being talked to, or null when there is nobody.
    #[test]
    fn a_command_reads_which_way_its_listener_is() {
        let mut scene = Scene::default();
        let context = ScriptContext { listener: Some((-1.0, 0.25)), ..Default::default() };
        let out = run(&mut scene, context, "var l = fl.buzzAnimate.listener(); fl.trace(l.dx + ' ' + l.dy);", &Limits::default());
        assert!(out.error.is_none(), "{:?}", out.error);
        assert_eq!(out.trace, vec!["-1 0.25".to_string()]);
        let out = run(&mut scene, ScriptContext::default(), "fl.trace(String(fl.buzzAnimate.listener()));", &Limits::default());
        assert_eq!(out.trace, vec!["null".to_string()]);
    }

    // -- animation ----------------------------------------------------------
    //
    // The point of these: everything the program learned to do in the last
    // stretch of work was unreachable from a script, so a user could not
    // automate their own repetitive work with the very features built to save
    // them effort. Each of these proves one of them is reachable now, and — the
    // part that matters — that what it leaves behind is ordinary document data
    // the next line of the same script can read.

    #[test]
    fn a_script_can_tween_and_ease() {
        let mut scene = document();
        let outcome = run_source(
            &mut scene,
            r##"
            var doc = fl.getDocumentDOM();
            doc.setFillColor("#3366AA");
            doc.addNewRectangle({left: 0, top: 0, right: 50, bottom: 50});
            doc.setTween(0, 0, "motion");
            doc.setEase(0, 0, 60);
            "##,
        );
        assert!(outcome.error.is_none(), "{:?}", outcome.error);

        let layer = scene.layers().iter().next().expect("a layer").id;
        let tween = scene
            .layers()
            .get(layer)
            .expect("the layer")
            .frames
            .tween_at(0);
        assert!(tween.is_active(), "the script set a tween");
        assert_eq!(tween.easing, buzz_scene::Easing::Strength(60.0));
    }

    #[test]
    fn a_script_that_tweens_an_empty_frame_says_so() {
        let mut scene = document();
        let outcome = run_source(
            &mut scene,
            r#"fl.getDocumentDOM().setTween(0, 40, "motion");"#,
        );
        let error = outcome.error.expect("tweening frame 40 should fail");
        assert!(
            error.contains("keyframe"),
            "the message should name the reason, got {error}"
        );
    }

    #[test]
    fn a_script_can_shoot_the_scene() {
        let mut scene = document();
        let outcome = run_source(
            &mut scene,
            r#"
            var doc = fl.getDocumentDOM();
            doc.camera.setKey(0, {x: 100, y: 100, zoom: 1});
            doc.camera.setKey(24, {x: 400, y: 100, zoom: 2});
            doc.camera.setShutter(0.5, 12);
            doc.camera.setFocusKey(0, 600, 0.04);
            doc.camera.setFocusKey(24, 0, 0.04);
            "#,
        );
        assert!(outcome.error.is_none(), "{:?}", outcome.error);

        let camera = scene.camera();
        assert!(camera.enabled, "keying the camera switches it on");
        assert_eq!(camera.keys().len(), 2);
        assert!((camera.shutter - 0.5).abs() < 1e-9, "the shutter is open");
        assert_eq!(camera.blur_samples, 12);

        // And it is a real focus pull: the same depth is sharp at one end and
        // soft at the other.
        assert_eq!(camera.dof_blur_at(0u32, 600.0), None);
        assert!(camera.dof_blur_at(24u32, 600.0).is_some());
    }

    #[test]
    fn a_script_can_put_a_modifier_on_the_selection() {
        let mut scene = document();
        let outcome = run_source(
            &mut scene,
            r#"
            var doc = fl.getDocumentDOM();
            doc.addNewRectangle({left: 0, top: 0, right: 50, bottom: 50});
            doc.selectAll();
            doc.addWiggle(6, 3);
            "#,
        );
        assert!(outcome.error.is_none(), "{:?}", outcome.error);

        let modifiers: Vec<_> = scene
            .layers()
            .iter()
            .flat_map(|l| {
                l.frames
                    .resolved_at(0u32)
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .flat_map(|o| o.modifiers.clone())
            .collect();
        assert_eq!(modifiers.len(), 1, "one wiggle landed");
        assert!(matches!(modifiers[0], buzz_scene::Modifier::Wiggle { .. }));
    }

    #[test]
    fn a_modifier_with_nothing_selected_says_so() {
        let mut scene = document();
        let outcome = run_source(&mut scene, "fl.getDocumentDOM().addWiggle(4, 2);");
        let error = outcome.error.expect("it should refuse");
        assert!(error.contains("selected"), "got {error}");
    }

    #[test]
    fn a_script_can_set_type() {
        let mut scene = document();
        let outcome = run_source(
            &mut scene,
            r#"fl.getDocumentDOM().addText(20, 60, "Hello", {size: 36});"#,
        );
        // A machine with no font at all cannot draw text; that is a fact about
        // the machine, not a failure of the binding.
        if outcome.error.is_some() {
            eprintln!("skipping: no font on this machine");
            return;
        }
        let text = scene
            .layers()
            .iter()
            .flat_map(|l| {
                l.frames
                    .resolved_at(0u32)
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .find_map(|o| o.text.clone())
            .expect("the text object records what it was typed as");
        assert_eq!(text.content, "Hello");
        assert_eq!(text.size, 36.0);
    }

    /// **The one that changes what a script is for.** A few lines of prose
    /// become a staged scene with a cast animated onto the timeline — and it is
    /// ordinary layers and keyframes afterwards, which the script goes on to
    /// read.
    #[test]
    fn a_script_can_direct_a_whole_scene() {
        let mut scene = Scene::default();
        let outcome = run_source(
            &mut scene,
            r#"
            var doc = fl.getDocumentDOM();
            var frames = doc.direct("Night. Ana walks in from the left.\nAna talks to Ben.");
            fl.trace("frames=" + frames);
            fl.trace("layers=" + doc.getTimeline().layers.length);
            "#,
        );
        assert!(outcome.error.is_none(), "{:?}", outcome.error);

        let traced = outcome.trace.join("\n");
        let frames: u32 = traced
            .lines()
            .find_map(|l| l.strip_prefix("frames=")?.parse().ok())
            .expect("the shot's length came back to the script");
        assert!(frames > 0, "a directed shot has a length");

        // The cast is really there, as layers with artwork on them.
        assert!(
            scene.layers().len() > 2,
            "a set and a cast is more than one layer, got {}",
            scene.layers().len()
        );
    }

    #[test]
    fn a_story_the_director_cannot_read_says_so() {
        let mut scene = Scene::default();
        let outcome = run_source(&mut scene, r#"fl.getDocumentDOM().direct("");"#);
        assert!(
            outcome.error.is_some(),
            "an empty brief is nothing to direct"
        );
    }

    // -- the script shelf ---------------------------------------------------

    /// **The line every command on a shelf opens with.**
    ///
    /// A JSFL shelf shares its settings through one file, pulled in with
    /// `fl.runScript(fl.configURI + "Commands/...")`, and everything after
    /// that line depends on the variables it declares. Those are `var`
    /// declarations, so the file has to be evaluated in *global* scope or the
    /// caller sees none of them.
    #[test]
    fn a_script_can_pull_in_the_settings_file_beside_it() {
        let dir = tempfile::tempdir().expect("temp dir");
        let commands = dir.path().join("Commands");
        std::fs::create_dir_all(&commands).expect("commands dir");
        std::fs::write(
            commands.join("commonVariables.jsfl"),
            "var moveFrames = 6;
var CONFIG = { moveAmount: 5, browFrames: 10 };
",
        )
        .expect("write");

        let context = ScriptContext {
            config_dir: Some(dir.path().to_path_buf()),
            ..ScriptContext::default()
        };
        let mut scene = document();
        let outcome = run(
            &mut scene,
            context,
            r#"
              var file = fl.configURI + "Commands/commonVariables.jsfl";
              fl.runScript(file);
              fl.trace("frames=" + moveFrames);
              fl.trace("amount=" + CONFIG.moveAmount);
              fl.trace("brow=" + CONFIG.browFrames);
            "#,
            &Limits::default(),
        );

        assert_eq!(outcome.error, None, "the include should have run");
        assert_eq!(
            outcome.trace,
            vec!["frames=6", "amount=5", "brow=10"],
            "the settings must land in global scope where the caller can see them"
        );
    }

    /// A shelf may read the scripts beside it and **nothing else**. Reading
    /// files is a capability a script otherwise has none of.
    #[test]
    fn a_script_cannot_read_past_its_own_folder() {
        let dir = tempfile::tempdir().expect("temp dir");
        let commands = dir.path().join("Commands");
        std::fs::create_dir_all(&commands).expect("commands dir");
        let secret = dir
            .path()
            .parent()
            .expect("a parent")
            .join("buzz-secret.txt");
        std::fs::write(&secret, "not for scripts").expect("write");

        let context = ScriptContext {
            config_dir: Some(dir.path().to_path_buf()),
            ..ScriptContext::default()
        };
        let mut scene = document();
        let outcome = run(
            &mut scene,
            context,
            &format!(
                "fl.runScript({:?});",
                secret.display().to_string().replace(char::from(92), "/")
            ),
            &Limits::default(),
        );
        assert!(
            outcome.error.is_some(),
            "reading outside the script folder must fail, not succeed quietly"
        );
        let _ = std::fs::remove_file(&secret);
    }

    /// **A folder with a shelf wins over one without**, wherever it is in
    /// the list — the Mac case, where BuzzAnimate's saved-scripts folder came
    /// first and has no `Commands/commonVariables.jsfl` beneath it.
    #[test]
    fn the_folder_holding_a_shelf_is_preferred() {
        let tmp = std::env::temp_dir().join(format!("buzz-shelf-pick-{}", std::process::id()));
        let saved = tmp.join("commands");
        let config = tmp.join("Configuration");
        std::fs::create_dir_all(&saved).unwrap();
        std::fs::create_dir_all(config.join("Commands")).unwrap();
        std::fs::write(config.join("Commands").join("eyeLeft.jsfl"), "fl.trace(1)").unwrap();

        assert_eq!(pick_config_dir(vec![saved.clone(), config.clone()]), Some(config.clone()));
        // With no shelf anywhere, the first folder that exists.
        std::fs::remove_file(config.join("Commands").join("eyeLeft.jsfl")).unwrap();
        assert_eq!(pick_config_dir(vec![tmp.join("missing"), saved.clone(), config]), Some(saved));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// **What a real shelf of JSFL commands does in this engine.**
    ///
    /// Not a pass/fail test — a *report*. Point it at a Configuration folder
    /// and it runs every command in it against an empty document, then prints
    /// how far each got and what stopped it. That turns "do my scripts work"
    /// from an opinion into a list of missing calls in the order they matter.
    ///
    /// Ignored by default because it reads a folder that only exists on a
    /// machine with a shelf on it. Run it deliberately:
    ///
    /// ```text
    /// cargo test -p buzz-script --lib jsfl_shelf -- --ignored --nocapture
    /// ```
    ///
    /// Set `BUZZ_JSFL_DIR` to point it at a Configuration folder; it falls back
    /// to whatever [`default_config_dir`] finds.
    #[test]
    #[ignore = "reads a JSFL shelf that only exists on a machine that has one"]
    fn jsfl_shelf_compatibility_report() {
        let root = std::env::var_os("BUZZ_JSFL_DIR")
            .map(std::path::PathBuf::from)
            .or_else(default_config_dir);
        let Some(root) = root else {
            println!("no Configuration folder found; nothing to report on");
            return;
        };
        let commands = root.join("Commands");
        let Ok(entries) = std::fs::read_dir(&commands) else {
            println!("no Commands folder under {}", root.display());
            return;
        };

        let mut scripts: Vec<std::path::PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("jsfl"))
            })
            .collect();
        scripts.sort();

        // What stopped each script, tallied, so the most valuable thing to
        // implement next is the one at the top.
        let mut blockers: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        let mut ran = 0usize;

        println!(
            "\n=== {} scripts in {} ===",
            scripts.len(),
            commands.display()
        );
        for path in &scripts {
            let Ok(source) = std::fs::read_to_string(path) else {
                continue;
            };
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let context = ScriptContext {
                config_dir: Some(root.clone()),
                ..ScriptContext::default()
            };
            let mut scene = document();
            let outcome = run(&mut scene, context, &source, &Limits::default());
            match &outcome.error {
                None => {
                    ran += 1;
                    println!("  ok    {name}");
                }
                Some(error) => {
                    let first = error.lines().next().unwrap_or(error).trim().to_string();
                    // "X is not a function" / "cannot read property Y" carry the
                    // missing call; that is the part worth counting.
                    *blockers.entry(first.clone()).or_default() += 1;
                    println!("  stop  {name}: {first}");
                }
            }
        }

        println!("\n{ran} of {} ran to the end", scripts.len());
        let mut ranked: Vec<(&String, &usize)> = blockers.iter().collect();
        ranked.sort_by_key(|(_, count)| std::cmp::Reverse(**count));
        println!("\nwhat stopped the rest, most common first:");
        for (reason, count) in ranked.iter().take(25) {
            println!("  {count:>3}  {reason}");
        }
    }

    // -- stopping -----------------------------------------------------------

    use std::sync::atomic::AtomicUsize;

    /// A script that would run for a minute stops when the host says so, and
    /// does it in far less than the time limit — this is what makes the Stop
    /// button a button rather than a suggestion.
    #[test]
    fn the_host_can_stop_a_running_script() {
        let mut scene = document();
        let asked = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&asked);

        // Say stop the moment the engine first asks.
        let stop: StopSignal = Arc::new(move || {
            flag.store(true, Ordering::Relaxed);
            true
        });

        let started = Instant::now();
        let out = run_until(
            &mut scene,
            ScriptContext::default(),
            "while (true) {}",
            &Limits {
                time: Duration::from_secs(60),
                ..Limits::default()
            },
            Some(stop),
        );
        let elapsed = started.elapsed();

        assert!(out.stopped, "it should say the host stopped it");
        assert!(asked.load(Ordering::Relaxed), "nobody was asked");
        assert!(
            elapsed < Duration::from_secs(5),
            "stopping took {elapsed:?}, which is not stopping"
        );
    }

    /// Stopping is not failing. A script that built four hundred shapes and
    /// was then stopped has still built them, and saying "Script failed" over
    /// the top of that would be a lie.
    #[test]
    fn a_stopped_script_is_not_a_failed_one() {
        let mut scene = document();
        // Let it get going first, so this tests a script that was stopped
        // part-way rather than one that never started.
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        let stop: StopSignal = Arc::new(move || count.fetch_add(1, Ordering::Relaxed) > 200);

        let out = run_until(
            &mut scene,
            ScriptContext::default(),
            "fl.trace('starting'); while (true) {}",
            &Limits::default(),
            Some(stop),
        );

        assert!(out.stopped);
        assert!(out.error.is_none(), "{:?}", out.error);
        assert_eq!(out.summary(), "Script stopped");
        // What it managed before being stopped is kept.
        assert_eq!(out.trace, vec!["starting".to_string()]);
    }

    /// Nobody asking is the ordinary case, and it must not change what the
    /// engine does.
    #[test]
    fn a_signal_that_never_fires_changes_nothing() {
        let mut scene = document();
        let stop: StopSignal = Arc::new(|| false);

        let out = run_until(
            &mut scene,
            ScriptContext::default(),
            "fl.trace('hello');",
            &Limits::default(),
            Some(stop),
        );

        assert!(!out.stopped);
        assert!(out.succeeded(), "{:?}", out.error);
        assert_eq!(out.trace, vec!["hello".to_string()]);
    }

    /// The time limit still applies when a signal is present — the two are not
    /// alternatives, and a runaway script with a signal nobody is watching must
    /// still end.
    #[test]
    fn the_time_limit_still_applies_alongside_a_signal() {
        let mut scene = document();
        let stop: StopSignal = Arc::new(|| false);

        let out = run_until(
            &mut scene,
            ScriptContext::default(),
            "while (true) {}",
            &Limits {
                time: Duration::from_millis(250),
                ..Limits::default()
            },
            Some(stop),
        );

        assert!(!out.stopped, "the clock stopped it, not the host");
        let message = out.error.expect("it should have been interrupted");
        assert!(message.contains("time limit"), "{message}");
    }

    // -- the engine ---------------------------------------------------------

    #[test]
    fn a_script_can_trace_output() {
        let mut scene = document();
        let out = run_source(&mut scene, "fl.trace('hello'); fl.trace(42);");

        assert!(out.succeeded(), "{:?}", out.error);
        assert_eq!(out.trace, vec!["hello".to_string(), "42".to_string()]);
        assert!(!out.changed, "tracing is not a document change");
    }

    /// The property the whole feature rests on: arbitrary user code must not
    /// be able to wedge the editor.
    #[test]
    fn an_endless_loop_is_stopped_rather_than_hanging() {
        let mut scene = document();
        let limits = Limits {
            time: Duration::from_millis(250),
            ..Limits::default()
        };

        let started = Instant::now();
        let out = run(
            &mut scene,
            ScriptContext::default(),
            "while (true) { }",
            &limits,
        );
        let elapsed = started.elapsed();

        assert!(!out.succeeded(), "an endless loop must fail");
        assert!(
            elapsed < Duration::from_secs(3),
            "the interrupt should fire promptly, took {elapsed:?}"
        );
        let message = out.error.unwrap();
        assert!(
            message.contains("time limit") || message.contains("stopped"),
            "the message should name the cause: {message}"
        );
    }

    /// Runaway recursion has to fail the script, not blow the real stack.
    #[test]
    fn runaway_recursion_fails_the_script_and_not_the_process() {
        let mut scene = document();
        let out = run_source(&mut scene, "function f(){ return f(); } f();");
        assert!(!out.succeeded());
    }

    /// QuickJS words an interrupt as an exception reading "interrupted", which
    /// a script can also throw itself. Only the deadline actually firing may
    /// produce the timeout message.
    #[test]
    fn a_script_throwing_the_word_interrupted_is_not_called_a_timeout() {
        let mut scene = document();
        let out = run_source(&mut scene, "throw new Error('interrupted');");

        assert!(!out.succeeded());
        let message = out.error.unwrap();
        assert!(message.contains("interrupted"), "{message}");
        assert!(
            !message.contains("time limit"),
            "a thrown error was reported as a timeout: {message}"
        );
    }

    #[test]
    fn a_syntax_error_is_reported_with_something_useful() {
        let mut scene = document();
        let out = run_source(&mut scene, "this is not javascript(");

        assert!(!out.succeeded());
        let message = out.error.unwrap();
        assert!(!message.is_empty());
        assert!(
            message.to_lowercase().contains("expect")
                || message.to_lowercase().contains("unexpected")
                || message.to_lowercase().contains("syntax"),
            "expected a parse complaint, got: {message}"
        );
    }

    #[test]
    fn a_thrown_error_reports_its_message() {
        let mut scene = document();
        let out = run_source(&mut scene, "throw new Error('deliberate');");

        assert!(!out.succeeded());
        assert!(out.error.unwrap().contains("deliberate"));
    }

    /// Work done before a failure is kept. Discarding an hour of generated
    /// artwork because the last line had a typo would be indefensible.
    #[test]
    fn work_done_before_an_error_survives() {
        let mut scene = document();
        let out = run_source(
            &mut scene,
            "var d = fl.getDocumentDOM();
             d.addNewRectangle({left:0, top:0, right:50, bottom:50});
             throw new Error('too late');",
        );

        assert!(!out.succeeded());
        assert!(out.changed, "the rectangle should still be there");
        assert_eq!(scene.shape_count_at(0), 1);
    }

    /// The engine must not hand scripts a way out of the editor.
    #[test]
    fn a_script_cannot_reach_the_file_system_or_the_network() {
        let mut scene = document();
        for probe in [
            "typeof require",
            "typeof fetch",
            "typeof process",
            "typeof globalThis.open",
            "typeof XMLHttpRequest",
        ] {
            let out = run_source(&mut scene, &format!("fl.trace({probe});"));
            assert!(out.succeeded(), "{probe}: {:?}", out.error);
            assert_eq!(
                out.trace,
                vec!["undefined".to_string()],
                "{probe} should not exist"
            );
        }
    }

    // -- the document API ---------------------------------------------------

    #[test]
    fn a_script_reads_the_documents_dimensions() {
        let mut scene = document();
        let out = run_source(
            &mut scene,
            "var d = fl.getDocumentDOM(); fl.trace(d.width + 'x' + d.height);",
        );

        assert!(out.succeeded(), "{:?}", out.error);
        assert_eq!(out.trace, vec!["550x400".to_string()]);
    }

    #[test]
    fn a_script_can_resize_the_document() {
        let mut scene = document();
        let out = run_source(
            &mut scene,
            "var d = fl.getDocumentDOM(); d.width = 1920; d.height = 1080;",
        );

        assert!(out.succeeded(), "{:?}", out.error);
        assert!(out.changed);
        assert_eq!(scene.stage().size.width, 1920.0);
        assert_eq!(scene.stage().size.height, 1080.0);
    }

    #[test]
    fn a_script_draws_rectangles_and_ovals() {
        let mut scene = document();
        let out = run_source(
            &mut scene,
            "var d = fl.getDocumentDOM();
             d.setFillColor('#FF0000');
             for (var i = 0; i < 5; i++) {
                 d.addNewRectangle({left: i*20, top: 0, right: i*20+15, bottom: 15});
             }
             d.addNewOval({left: 0, top: 40, right: 30, bottom: 70});",
        );

        assert!(out.succeeded(), "{:?}", out.error);
        assert_eq!(scene.shape_count_at(0), 6);
    }

    #[test]
    fn a_script_manages_layers() {
        let mut scene = document();
        let out = run_source(
            &mut scene,
            "var t = fl.getDocumentDOM().getTimeline();
             fl.trace(t.layerCount);
             t.addNewLayer('Scripted');
             fl.trace(t.layerCount);
             t.layers[0].name = 'Renamed';
             t.layers[0].visible = false;
             fl.trace(t.layers[0].name);",
        );

        assert!(out.succeeded(), "{:?}", out.error);
        assert_eq!(out.trace, vec!["2", "3", "Renamed"]);

        let top = scene.layers().iter().next().unwrap();
        assert_eq!(top.name, "Renamed");
        assert!(!top.visible);
    }

    /// Layer depth is ours rather than Animate's, and a script is exactly how
    /// somebody would want to set up a parallax stack.
    #[test]
    fn a_script_can_set_layer_depth() {
        let mut scene = document();
        let out = run_source(
            &mut scene,
            "var t = fl.getDocumentDOM().getTimeline();
             for (var i = 0; i < t.layerCount; i++) {
                 t.layers[i].depth = i * 500;
             }",
        );

        assert!(out.succeeded(), "{:?}", out.error);
        let depths: Vec<f64> = scene.layers().iter().map(|l| l.depth).collect();
        assert_eq!(depths, vec![0.0, 500.0]);
    }

    #[test]
    fn a_script_works_with_frames() {
        let mut scene = document();
        let out = run_source(
            &mut scene,
            "var t = fl.getDocumentDOM().getTimeline();
             t.insertFrames(10);
             fl.trace(t.frameCount);
             t.currentFrame = 5;
             fl.trace(t.currentFrame);",
        );

        assert!(out.succeeded(), "{:?}", out.error);
        assert_eq!(out.trace, vec!["11", "5"]);
        assert_eq!(out.context.current_frame, 5);
    }

    #[test]
    fn a_script_can_select_and_move_artwork() {
        let mut scene = document();
        let out = run_source(
            &mut scene,
            "var d = fl.getDocumentDOM();
             d.addNewRectangle({left:0, top:0, right:10, bottom:10});
             d.selectAll();
             fl.trace(d.selection.length);
             d.moveSelectionBy({x: 100, y: 50});
             d.selectNone();
             fl.trace(d.selection.length);",
        );

        assert!(out.succeeded(), "{:?}", out.error);
        assert_eq!(out.trace, vec!["1", "0"]);

        // The rectangle actually moved.
        let bounds = scene.content_bounds().expect("there is artwork");
        assert!((bounds.x0 - 100.0).abs() < 1e-6, "got {bounds:?}");
    }

    #[test]
    fn a_script_can_make_a_symbol_from_the_selection() {
        let mut scene = document();
        let out = run_source(
            &mut scene,
            "var d = fl.getDocumentDOM();
             d.addNewRectangle({left:0, top:0, right:40, bottom:40});
             d.selectAll();
             d.convertToSymbol('graphic', 'Scripted Symbol');
             fl.trace(d.library.itemCount);
             fl.trace(d.library.items[0].name);",
        );

        assert!(out.succeeded(), "{:?}", out.error);
        assert_eq!(out.trace, vec!["1", "Scripted Symbol"]);
        assert_eq!(scene.library().len(), 1);
    }

    #[test]
    fn a_script_that_changes_nothing_reports_no_change() {
        let mut scene = document();
        let out = run_source(
            &mut scene,
            "var d = fl.getDocumentDOM(); fl.trace(d.width);",
        );

        assert!(out.succeeded());
        assert!(!out.changed, "reading must not mark the document dirty");
    }

    /// Nothing about the API should panic on an empty document, which is what
    /// a script will meet most often.
    #[test]
    fn the_api_copes_with_an_empty_document() {
        let mut scene = Scene::empty();
        let out = run_source(
            &mut scene,
            "var d = fl.getDocumentDOM();
             var t = d.getTimeline();
             fl.trace(t.layerCount);
             fl.trace(d.selection.length);
             fl.trace(d.library.itemCount);
             d.selectAll();
             d.deleteSelection();",
        );

        assert!(out.succeeded(), "{:?}", out.error);
        assert_eq!(out.trace, vec!["0", "0", "0"]);
    }

    /// Out-of-range indices are a scripting mistake, and should say so rather
    /// than panic or silently do the wrong thing.
    #[test]
    fn addressing_a_layer_that_does_not_exist_is_an_error_not_a_crash() {
        let mut scene = document();
        let out = run_source(
            &mut scene,
            "var t = fl.getDocumentDOM().getTimeline(); t.layers[99].name = 'x';",
        );
        assert!(!out.succeeded(), "expected a complaint about the index");
    }

    #[test]
    fn deleting_a_layer_works_and_the_last_one_is_refused() {
        let mut scene = document();
        let out = run_source(
            &mut scene,
            "var t = fl.getDocumentDOM().getTimeline();
             t.deleteLayer(0);
             fl.trace(t.layerCount);
             var refused = false;
             try { t.deleteLayer(0); } catch (e) { refused = true; }
             fl.trace(refused);",
        );

        assert!(out.succeeded(), "{:?}", out.error);
        assert_eq!(out.trace, vec!["1", "true"]);
        assert_eq!(
            scene.layers().len(),
            1,
            "a document keeps at least one layer"
        );
    }
}
