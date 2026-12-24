//! **I2 — Motion library** (`docs/IMPROVEMENTS_PLAN.md` I2).
//!
//! Pure engine: no UI, no agent verb, no panel. A [`MotionFile`] is a
//! reusable performance — per-slot joint angles and the rig's own body
//! travel — saved as its own versioned JSON under `<library>/Motions`, by a
//! name turned safe for a Windows file and never let overwrite another
//! motion by accident.
//!
//! Deliberately its own, small data shape: a [`MotionFile`] does not borrow
//! `editor::PerformanceClip` or any of its private types, so this module (and
//! the format on disk) do not depend on the editor at all. Something that
//! already holds a performance — a `PerformanceClip`, a built-in from
//! `perform.rs` — is turned into a [`MotionFile`] by the caller, one field at
//! a time; this module only ever sees the result.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const MOTION_FILE_VERSION: u32 = 1;

/// One written angle, `frame` counting from 0 at the motion's own first frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MotionSlotKey {
    pub frame: u32,
    /// Radians, relative to the slot's nearest copied ancestor — the same
    /// convention `editor::PoseSlot::angle` uses, so retargeting by slot name
    /// (C3) needs no conversion.
    pub angle: f64,
}

/// One rig slot's angle over the motion ("Shoulder R", "Elbow R", ...).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct MotionSlot {
    pub slot: String,
    pub keys: Vec<MotionSlotKey>,
}

/// The rig's own root travel at one frame (its placement, not a joint).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct MotionTravelKey {
    pub frame: u32,
    pub x: f64,
    pub y: f64,
}

/// A saved, reusable performance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionFile {
    /// Bumped if the shape on disk ever has to change; a file this module
    /// cannot make sense of is a damaged/unknown file, not a panic.
    pub version: u32,
    pub name: String,
    /// walk, run, talk, gesture, idle, turn, sit, custom, ...
    pub tags: Vec<String>,
    pub loops: bool,
    /// Frames the motion covers.
    pub length: u32,
    pub slots: Vec<MotionSlot>,
    pub travel: Vec<MotionTravelKey>,
}

impl MotionFile {
    pub fn new(name: impl Into<String>, length: u32) -> Self {
        Self {
            version: MOTION_FILE_VERSION,
            name: name.into(),
            tags: Vec::new(),
            loops: false,
            length,
            slots: Vec::new(),
            travel: Vec::new(),
        }
    }
}

const EXTENSION: &str = ".motion.json";

/// `<library>/Motions`, the folder every function here reads and writes.
pub fn motions_dir(library_root: &Path) -> PathBuf {
    library_root.join("Motions")
}

/// One file `list` found, read if it could be.
#[derive(Debug)]
pub struct MotionEntry {
    pub path: PathBuf,
    /// `None` when the file could not be read back as a [`MotionFile`] —
    /// `error` says why. `list` never panics on a damaged file; it is just
    /// skipped (by the caller, which sees `motion: None`) and reported.
    pub motion: Option<MotionFile>,
    pub error: Option<String>,
}

/// **Save Motion…** (I2): write `motion` under `<library_root>/Motions`,
/// named for `motion.name` made safe for a Windows file. If that name is
/// already taken by a *different* file, a " (2)", " (3)", ... is added until
/// one is free — this never overwrites another motion silently, saving the
/// same name twice always produces two files. Returns where it landed and
/// the [`MotionFile`] actually written (its `name` may have been
/// disambiguated to match the chosen file).
pub fn save(library_root: &Path, motion: &MotionFile) -> io::Result<(PathBuf, MotionFile)> {
    let dir = motions_dir(library_root);
    std::fs::create_dir_all(&dir)?;

    let base = buzz_doc::assets::sanitise(&motion.name);
    let mut candidate = base.clone();
    let mut n = 2u32;
    loop {
        let path = dir.join(format!("{candidate}{EXTENSION}"));
        if !path.exists() {
            let mut written = motion.clone();
            written.name = candidate;
            written.version = MOTION_FILE_VERSION;
            let json = serde_json::to_string_pretty(&written).map_err(io::Error::other)?;
            std::fs::write(&path, json)?;
            return Ok((path, written));
        }
        candidate = format!("{base} ({n})");
        n += 1;
    }
}

/// Read one motion file back. `Err` names what went wrong (missing, not
/// JSON, not shaped like a `MotionFile`) rather than panicking.
pub fn load(path: &Path) -> Result<MotionFile, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

/// Every `*.motion.json` directly under `<library_root>/Motions`, each read
/// (or, if damaged, reported rather than skipped silently). Empty, not an
/// error, when the folder does not exist yet (nobody has saved one).
pub fn list(library_root: &Path) -> Vec<MotionEntry> {
    let dir = motions_dir(library_root);
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(&dir) else { return out };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_motion = path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(EXTENSION));
        if !is_motion {
            continue;
        }
        match load(&path) {
            Ok(motion) => out.push(MotionEntry { path, motion: Some(motion), error: None }),
            Err(error) => out.push(MotionEntry { path, motion: None, error: Some(error) }),
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Delete one motion file by its path (as returned by [`save`] or [`list`]).
pub fn delete(path: &Path) -> io::Result<()> {
    std::fs::remove_file(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("buzz_motion_store_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn walk() -> MotionFile {
        let mut m = MotionFile::new("Walk", 24);
        m.tags = vec!["walk".into()];
        m.loops = true;
        m.slots.push(MotionSlot {
            slot: "Hip".into(),
            keys: vec![MotionSlotKey { frame: 0, angle: 0.0 }, MotionSlotKey { frame: 12, angle: 0.2 }, MotionSlotKey { frame: 23, angle: 0.0 }],
        });
        m.travel = vec![MotionTravelKey { frame: 0, x: 0.0, y: 0.0 }, MotionTravelKey { frame: 23, x: 40.0, y: 0.0 }];
        m
    }

    #[test]
    fn round_trip_saves_and_loads_the_same_motion() {
        let root = temp_root("round_trip");
        let (path, written) = save(&root, &walk()).expect("saves");
        assert_eq!(written.name, "Walk");
        let loaded = load(&path).expect("loads");
        assert_eq!(loaded, written);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn name_clash_never_overwrites_and_disambiguates() {
        let root = temp_root("name_clash");
        let mut first = walk();
        first.length = 24;
        let (first_path, first_written) = save(&root, &first).expect("saves first");

        let mut second = walk();
        second.length = 30; // a different motion, same requested name
        let (second_path, second_written) = save(&root, &second).expect("saves second");

        assert_ne!(first_path, second_path, "must not land on the same file");
        assert_eq!(first_written.name, "Walk");
        assert_ne!(second_written.name, "Walk");
        assert!(second_written.name.starts_with("Walk"));

        // The first file is exactly as it was: the second save did not touch it.
        let reloaded_first = load(&first_path).expect("loads");
        assert_eq!(reloaded_first.length, 24);
        let reloaded_second = load(&second_path).expect("loads");
        assert_eq!(reloaded_second.length, 30);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn list_finds_every_saved_motion() {
        let root = temp_root("list");
        save(&root, &walk()).expect("saves");
        let mut run = walk();
        run.name = "Run".into();
        save(&root, &run).expect("saves");

        let entries = list(&root);
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().all(|e| e.motion.is_some() && e.error.is_none()));
        let names: Vec<String> = entries.iter().filter_map(|e| e.motion.as_ref().map(|m| m.name.clone())).collect();
        assert!(names.contains(&"Walk".to_string()));
        assert!(names.contains(&"Run".to_string()));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn damaged_file_is_skipped_with_a_message_not_a_panic() {
        let root = temp_root("damaged");
        save(&root, &walk()).expect("saves a good one");
        std::fs::write(motions_dir(&root).join("Broken.motion.json"), b"{ not json at all").unwrap();

        let entries = list(&root);
        assert_eq!(entries.len(), 2);
        let good = entries.iter().filter(|e| e.motion.is_some()).count();
        let bad = entries.iter().filter(|e| e.motion.is_none() && e.error.is_some()).count();
        assert_eq!(good, 1);
        assert_eq!(bad, 1);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn delete_removes_exactly_that_file() {
        let root = temp_root("delete");
        let (walk_path, _) = save(&root, &walk()).expect("saves");
        let mut run = walk();
        run.name = "Run".into();
        let (run_path, _) = save(&root, &run).expect("saves");

        delete(&walk_path).expect("deletes");
        assert!(!walk_path.exists());
        assert!(run_path.exists(), "deleting one motion must not touch another");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn names_are_made_safe_for_a_windows_file() {
        let root = temp_root("unsafe_name");
        let mut m = walk();
        m.name = "Walk: Guddu / Side?".into();
        let (path, written) = save(&root, &m).expect("saves even an unsafe name");
        assert!(path.exists());
        for c in ['/', '\\', ':', '*', '?', '"', '<', '>', '|'] {
            assert!(!written.name.contains(c), "name {:?} still has {c:?}", written.name);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn list_is_empty_and_not_an_error_when_nothing_was_ever_saved() {
        let root = temp_root("empty");
        assert!(list(&root).is_empty());
    }
}
