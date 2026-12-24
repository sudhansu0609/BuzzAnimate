//! Stage H of `docs/AI_AGENT_PLAN.md`: the Assistant's view of the AI jobs it
//! starts, and the two tools that ride on them.
//!
//! The AI commands (`ai_rig_vector_character`, `ai_direct_story`,
//! `ai_character_from_image`, Scene from Image, and `transcribe`) all run off
//! the UI thread on the app's own task registry, so a person sees the same
//! progress in the Tasks panel. Each used to answer `{started:true}` and leave
//! the model blind; now each answers with a `job` id, and **`wait_for_jobs`**
//! reports how they ended.
//!
//! *Waiting* is not done here. `execute` runs on the UI thread and must never
//! block, so `wait_for_jobs` through the executor is a snapshot; the Assistant's
//! worker thread (`agent_bridge`) does the waiting by polling that snapshot
//! between sleeps, so Stop interrupts it and the window never stops painting.

use std::path::PathBuf;

use serde_json::{Value, json};

use super::AgentResult;
use crate::app::{App, TranscribeSource};
use crate::tasks::TaskId;

/// How a job stands.
#[derive(Debug, Clone, PartialEq)]
pub enum JobState {
    Running,
    Done(Value),
    Failed(String),
}

/// One AI job the Assistant started in this run.
#[derive(Debug, Clone)]
pub struct AgentJob {
    /// What the model sees: the task's own id.
    pub id: u64,
    /// The tool that started it.
    pub kind: String,
    pub task: TaskId,
    pub state: JobState,
    /// The finished result has been handed to the model once. It is not
    /// repeated: a transcript is long, and the model already has it.
    pub delivered: bool,
}

/// Added to every `{started:true}` so a model that has forgotten is reminded.
pub const WAIT_NOTE: &str = "runs in the background; call wait_for_jobs to get its result";

/// The default wait, and the longest one a call may ask for.
pub const DEFAULT_WAIT_S: u64 = 120;
pub const MAX_WAIT_S: u64 = 300;

/// `{jobs:[{id, kind, status, result?, error?}], running}`. With `deliver`, a
/// finished job's result is marked as handed over, so later calls say
/// `result_delivered` instead of repeating it.
pub fn snapshot(jobs: &mut [AgentJob], deliver: bool) -> Value {
    let running = jobs.iter().filter(|j| j.state == JobState::Running).count();
    let list: Vec<Value> = jobs
        .iter_mut()
        .map(|j| {
            let mut v = json!({"id": j.id, "kind": j.kind});
            let finished = j.state != JobState::Running;
            match &j.state {
                JobState::Running => v["status"] = json!("running"),
                JobState::Done(result) => {
                    v["status"] = json!("done");
                    if j.delivered {
                        v["result_delivered"] = json!(true);
                    } else {
                        v["result"] = result.clone();
                    }
                }
                JobState::Failed(why) => {
                    v["status"] = json!("failed");
                    v["error"] = json!(why);
                }
            }
            if deliver && finished {
                j.delivered = true;
            }
            v
        })
        .collect();
    let mut out = json!({"jobs": list, "running": running});
    if jobs.is_empty() {
        out["note"] = json!("no AI jobs have been started in this run");
    }
    out
}

/// `{timeout_s?: 1..300}` -> seconds. Unknown keys are refused, as in the dialogs.
pub fn parse_timeout(args: &Value) -> Result<u64, String> {
    if let Some(map) = args.as_object() {
        for key in map.keys() {
            if key != "timeout_s" {
                return Err(format!("unknown arg '{key}'; valid: timeout_s"));
            }
        }
    }
    match args.get("timeout_s").filter(|v| !v.is_null()) {
        None => Ok(DEFAULT_WAIT_S),
        Some(v) => {
            let n = v.as_f64().filter(|n| n.is_finite()).ok_or("'timeout_s' needs a number")?;
            if n.fract() != 0.0 || !(1.0..=MAX_WAIT_S as f64).contains(&n) {
                return Err(format!("'timeout_s' must be a whole number from 1 to {MAX_WAIT_S}"));
            }
            Ok(n as u64)
        }
    }
}

/// `wait_for_jobs` through the executor: what the jobs are doing right now.
/// The Assistant's worker thread turns this into a wait (see `agent_bridge`);
/// a caller with no worker (a test, a script) polls it itself.
pub fn wait_for_jobs(app: &mut App, args: &Value) -> AgentResult {
    if let Err(e) = parse_timeout(args) {
        return AgentResult::err(e);
    }
    app.agent_poll_tasks();
    AgentResult::ok(snapshot(&mut app.agent_jobs, true))
}

/// `transcribe {sound?, path?}`: start Whisper on a library sound or a file.
pub fn transcribe(app: &mut App, args: &Value) -> AgentResult {
    if let Some(map) = args.as_object() {
        for key in map.keys() {
            if key != "sound" && key != "path" {
                return AgentResult::err(format!("unknown arg '{key}'; valid: sound, path"));
            }
        }
    }
    let given = |key: &str| args.get(key).filter(|v| !v.is_null());
    let text = |key: &str| -> Result<Option<String>, String> {
        match given(key) {
            None => Ok(None),
            Some(v) => match v.as_str().map(str::trim) {
                Some(s) if !s.is_empty() => Ok(Some(s.to_string())),
                _ => Err(format!("'{key}' needs text")),
            },
        }
    };
    let (sound, path) = match (text("sound"), text("path")) {
        (Err(e), _) | (_, Err(e)) => return AgentResult::err(e),
        (Ok(s), Ok(p)) => (s, p),
    };
    let source = match (sound, path) {
        (Some(s), None) => TranscribeSource::Sound(s),
        (None, Some(p)) => TranscribeSource::File(PathBuf::from(p)),
        (None, None) => return AgentResult::err("missing required args: sound | path (exactly one)"),
        (Some(_), Some(_)) => return AgentResult::err("pass exactly one of 'sound' and 'path', not both"),
    };
    match app.agent_transcribe_async(source) {
        Ok(started) => AgentResult::ok(started),
        Err(e) => AgentResult::err(e),
    }
}

/// `redo_lip_sync {characters?, from?, to?, existing?}` (A4): Redo Lip Sync
/// for Selection with the scope given directly — a headless run has no
/// selection of its own.
pub fn redo_lip_sync(app: &mut App, args: &Value) -> AgentResult {
    if let Some(map) = args.as_object() {
        for key in map.keys() {
            if !["characters", "from", "to", "existing"].contains(&key.as_str()) {
                return AgentResult::err(format!("unknown arg '{key}'; valid: characters, from, to, existing"));
            }
        }
    }
    let given = |key: &str| args.get(key).filter(|v| !v.is_null());
    let characters = match given("characters") {
        None => None,
        Some(v) => match v.as_array() {
            Some(a) => {
                let mut names = Vec::with_capacity(a.len());
                for item in a {
                    match item.as_str() {
                        Some(s) => names.push(s.to_string()),
                        None => return AgentResult::err("'characters' needs a list of names"),
                    }
                }
                Some(names)
            }
            None => return AgentResult::err("'characters' needs a list of names"),
        },
    };
    let frame = |key: &str| -> Result<Option<u32>, String> {
        match given(key) {
            None => Ok(None),
            Some(v) => {
                let n = v.as_f64().filter(|n| n.is_finite() && n.fract() == 0.0 && *n >= 1.0).ok_or(format!("'{key}' needs a whole number, counted from 1"))?;
                Ok(Some(n as u32))
            }
        }
    };
    let (from, to) = match (frame("from"), frame("to")) {
        (Err(e), _) | (_, Err(e)) => return AgentResult::err(e),
        (Ok(a), Ok(b)) => (a, b),
    };
    if from.is_some() != to.is_some() {
        return AgentResult::err("'from' and 'to' are given together, or not at all");
    }
    let existing = match given("existing").and_then(|v| v.as_str()) {
        None => buzz_scene::Existing::Keep,
        Some("keep") => buzz_scene::Existing::Keep,
        Some("replace") => buzz_scene::Existing::Replace,
        Some(_) => return AgentResult::err("'existing' must be \"keep\" or \"replace\""),
    };
    match app.agent_redo_lip_sync(characters, from, to, existing) {
        Ok(value) => AgentResult::ok(value),
        Err(e) => AgentResult::err(e),
    }
}

/// Refuses any key not in `valid` (matches `redo_lip_sync`'s own check).
fn check_keys(args: &Value, valid: &[&str]) -> Result<(), String> {
    if let Some(map) = args.as_object() {
        for key in map.keys() {
            if !valid.contains(&key.as_str()) {
                return Err(format!("unknown arg '{key}'; valid: {}", valid.join(", ")));
            }
        }
    }
    Ok(())
}

/// A required whole number, counted from 1 (`from`/`to`/`frames`).
fn whole(args: &Value, key: &str) -> Result<u32, String> {
    args.get(key)
        .and_then(|v| v.as_f64())
        .filter(|n| n.is_finite() && n.fract() == 0.0 && *n >= 1.0)
        .map(|n| n as u32)
        .ok_or_else(|| format!("'{key}' needs a whole number, counted from 1"))
}

/// `layers` \u{2014} a list of layer names or indices \u{2014} defaulting to
/// every layer in the active scene when omitted or empty.
fn resolve_layers(scene: &buzz_scene::Scene, args: &Value) -> Result<Vec<buzz_scene::LayerId>, String> {
    let all = || scene.layers().iter().map(|l| l.id).collect();
    match args.get("layers").filter(|v| !v.is_null()) {
        None => Ok(all()),
        Some(v) => {
            let items = v.as_array().ok_or_else(|| "'layers' needs a list of layer names or indices".to_string())?;
            if items.is_empty() {
                return Ok(all());
            }
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let text = item
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| item.as_u64().map(|n| n.to_string()))
                    .ok_or_else(|| "'layers' needs a list of layer names or indices".to_string())?;
                out.push(super::props::layer_by_ref(scene, &text)?);
            }
            Ok(out)
        }
    }
}

/// `preset`, I3's seven [`buzz_scene::retime::Spacing`] presets by name.
fn parse_spacing(s: &str) -> Result<buzz_scene::retime::Spacing, String> {
    use buzz_scene::retime::Spacing as S;
    match s.trim().to_lowercase().replace(['-', ' '], "_").as_str() {
        "even" => Ok(S::Even),
        "ease_in" => Ok(S::EaseIn),
        "ease_out" => Ok(S::EaseOut),
        "ease_both" => Ok(S::EaseBoth),
        "favour_first" | "favor_first" => Ok(S::FavourFirst),
        "favour_last" | "favor_last" => Ok(S::FavourLast),
        "hold_ends" => Ok(S::HoldEnds),
        other => Err(format!(
            "unknown preset '{other}'; valid: even, ease_in, ease_out, ease_both, favour_first, favour_last, hold_ends"
        )),
    }
}

/// `retime {layers?, from, to, frames}` (IMPROVEMENTS_PLAN I3): scales the
/// frame range `from..=to` (counted from 1) to `frames` frames, about
/// `from`, on `layers` (default: every layer in the active scene) \u{2014} a
/// rig character's layer brings every layer of its rig with it.
pub fn retime(app: &mut App, args: &Value) -> AgentResult {
    if let Err(e) = check_keys(args, &["layers", "from", "to", "frames"]) {
        return AgentResult::err(e);
    }
    let layers = match resolve_layers(app.agent_editor().doc.scene(), args) {
        Ok(l) => app.agent_editor().expand_rig_layers(l),
        Err(e) => return AgentResult::err(e),
    };
    let (from, to, frames) = match (whole(args, "from"), whole(args, "to"), whole(args, "frames")) {
        (Ok(f), Ok(t), Ok(n)) => (f - 1, t - 1, n),
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => return AgentResult::err(e),
    };
    match app.agent_editor_mut().retime(&layers, from, to, frames) {
        Ok(r) => AgentResult::ok(json!({
            "id": "retime",
            "status": app.agent_editor().status,
            "layers": r.layers.iter().map(|l| l.0).collect::<Vec<_>>(),
            "old_length": r.old_length,
            "new_length": r.new_length,
            "can_undo": app.agent_editor().doc.can_undo(),
        })),
        Err(e) => AgentResult::err(e),
    }
}

/// `spacing {layers?, from, to, preset}` (IMPROVEMENTS_PLAN I3): writes
/// `preset` on every tween starting in `from..to` (counted from 1, the
/// range half-open the way the timeline shows it \u{2014} `to` itself is
/// included), on `layers` (default: every layer in the active scene).
pub fn spacing(app: &mut App, args: &Value) -> AgentResult {
    if let Err(e) = check_keys(args, &["layers", "from", "to", "preset"]) {
        return AgentResult::err(e);
    }
    let layers = match resolve_layers(app.agent_editor().doc.scene(), args) {
        Ok(l) => app.agent_editor().expand_rig_layers(l),
        Err(e) => return AgentResult::err(e),
    };
    let (from, to) = match (whole(args, "from"), whole(args, "to")) {
        (Ok(f), Ok(t)) => (f - 1, t - 1),
        (Err(e), _) | (_, Err(e)) => return AgentResult::err(e),
    };
    let preset = match args.get("preset").and_then(|v| v.as_str()) {
        Some(s) => match parse_spacing(s) {
            Ok(p) => p,
            Err(e) => return AgentResult::err(e),
        },
        None => return AgentResult::err("'preset' needs a spacing preset name"),
    };
    let count = app.agent_editor_mut().apply_spacing(&layers, from, to + 1, preset);
    AgentResult::ok(json!({
        "id": "spacing",
        "status": app.agent_editor().status,
        "tweens_changed": count,
        "can_undo": app.agent_editor().doc.can_undo(),
    }))
}

/// The body [`buzz_scene::ObjectId`] of the rig character `layer` belongs to
/// \u{2014} any part of a layer rig, or the layer carrying a bone rig's
/// armature.
fn body_of_layer(scene: &buzz_scene::Scene, layer: buzz_scene::LayerId) -> Result<buzz_scene::ObjectId, String> {
    if let Some(view) = buzz_act::layer_rig::rig_of_layer(scene, layer) {
        return Ok(view.body);
    }
    let l = scene.layers().get(layer).ok_or_else(|| "no such layer".to_string())?;
    l.frames
        .keyframes()
        .iter()
        .find_map(|k| k.objects.iter().find(|o| matches!(o.kind, buzz_scene::ObjectKind::Armature(_))).map(|o| o.id))
        .ok_or_else(|| "that layer is not a rig character (no layer-rig parts, and no armature on it)".to_string())
}

/// `animate_between {character, from, to, ease?, overlap?, arcs?,
/// anticipation?, settle?}` (IMPROVEMENTS_PLAN I1): the motion a good
/// animator would put between the pose keyed at `from` and the one at `to`
/// (counted from 1) on `character`'s rig (any layer of it, by name or
/// index). `ease` excludes `hold_ends`, which is structural and has no
/// meaning here, same as the dialog.
pub fn animate_between(app: &mut App, args: &Value) -> AgentResult {
    if let Err(e) = check_keys(args, &["character", "from", "to", "ease", "overlap", "arcs", "anticipation", "settle"]) {
        return AgentResult::err(e);
    }
    let Some(character) = args.get("character").and_then(|v| v.as_str()) else {
        return AgentResult::err("'character' needs a layer name or index");
    };
    let layer = match super::props::layer_by_ref(app.agent_editor().doc.scene(), character) {
        Ok(l) => l,
        Err(e) => return AgentResult::err(e),
    };
    let body = match body_of_layer(app.agent_editor().doc.scene(), layer) {
        Ok(b) => b,
        Err(e) => return AgentResult::err(e),
    };
    let (from, to) = match (whole(args, "from"), whole(args, "to")) {
        (Ok(f), Ok(t)) => (f - 1, t - 1),
        (Err(e), _) | (_, Err(e)) => return AgentResult::err(e),
    };
    let mut options = buzz_act::between::BetweenOptions::default();
    if let Some(v) = args.get("ease").and_then(|v| v.as_str()) {
        options.ease = match parse_spacing(v) {
            Ok(buzz_scene::retime::Spacing::HoldEnds) => return AgentResult::err("'ease' must not be hold_ends for Animate Between Poses"),
            Ok(p) => p,
            Err(e) => return AgentResult::err(e),
        };
    }
    if let Some(v) = args.get("overlap") {
        match v.as_u64().filter(|n| *n <= 8) {
            Some(n) => options.overlap = n as u32,
            None => return AgentResult::err("'overlap' needs a whole number, 0 to 8"),
        }
    }
    if let Some(v) = args.get("arcs") {
        match v.as_bool() {
            Some(b) => options.arcs = b,
            None => return AgentResult::err("'arcs' needs true or false"),
        }
    }
    if let Some(v) = args.get("anticipation") {
        match v.as_f64().filter(|n| n.is_finite() && (0.0..=0.2).contains(n)) {
            Some(n) => options.anticipation = n,
            None => return AgentResult::err("'anticipation' needs a number, 0.0 to 0.2"),
        }
    }
    if let Some(v) = args.get("settle") {
        match v.as_bool() {
            Some(b) => options.settle = b,
            None => return AgentResult::err("'settle' needs true or false"),
        }
    }
    match app.agent_editor_mut().animate_between(body, from, to, &options) {
        Ok(r) => AgentResult::ok(json!({
            "id": "animate_between",
            "status": app.agent_editor().status,
            "poses": r.poses,
            "parts": r.parts,
            "frames_written": r.frames_written,
            "can_undo": app.agent_editor().doc.can_undo(),
        })),
        Err(e) => AgentResult::err(e),
    }
}

/// The `{started:true, job, note}` every async tool answers with.
pub fn started(id: &str, job: u64, what: &str) -> Value {
    json!({"id": id, "started": true, "job": job, "note": format!("{what}; {WAIT_NOTE}")})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(id: u64, state: JobState) -> AgentJob {
        AgentJob { id, kind: "stub".into(), task: TaskId(id), state, delivered: false }
    }

    #[test]
    fn the_snapshot_lists_running_done_and_failed_and_delivers_a_result_once() {
        let mut jobs = vec![
            job(1, JobState::Running),
            job(2, JobState::Done(json!({"text": "hello"}))),
            job(3, JobState::Failed("no model".into())),
        ];
        let first = snapshot(&mut jobs, true);
        assert_eq!(first["running"], 1);
        let list = first["jobs"].as_array().unwrap();
        assert_eq!(list[0]["status"], "running");
        assert_eq!((list[1]["status"].clone(), list[1]["result"]["text"].clone()), (json!("done"), json!("hello")));
        assert_eq!((list[2]["status"].clone(), list[2]["error"].clone()), (json!("failed"), json!("no model")));
        let again = snapshot(&mut jobs, true);
        let list = again["jobs"].as_array().unwrap();
        assert!(list[1].get("result").is_none() && list[1]["result_delivered"] == true, "{list:?}");
        assert_eq!(list[2]["error"], "no model", "a failure is always repeated");
        // A polling snapshot does not use up the delivery.
        let mut fresh = vec![job(2, JobState::Done(json!(1)))];
        let _ = snapshot(&mut fresh, false);
        assert!(snapshot(&mut fresh, true)["jobs"][0].get("result").is_some());
        assert!(snapshot(&mut [], true)["note"].is_string());
    }

    #[test]
    fn the_timeout_is_validated() {
        assert_eq!(parse_timeout(&json!({})), Ok(DEFAULT_WAIT_S));
        assert_eq!(parse_timeout(&json!({"timeout_s": 5})), Ok(5));
        assert_eq!(parse_timeout(&json!({"timeout_s": 300})), Ok(300));
        for bad in [json!({"timeout_s": 0}), json!({"timeout_s": 301}), json!({"timeout_s": 2.5}), json!({"timeout_s": "5"})] {
            assert!(parse_timeout(&bad).is_err(), "{bad}");
        }
        assert!(parse_timeout(&json!({"seconds": 5})).unwrap_err().contains("unknown arg"));
    }
}
