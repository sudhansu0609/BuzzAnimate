//! **Visemes are set once for a mouth, and kept** (user 2026-12-24: "when I am
//! setting visemes it is not getting saved, I have to set it again; it shall be
//! done only once and saved").
//!
//! Set Visemes stores its frames on the mouth symbol. A character put into a
//! film brings its mouth as a new copy (`man3MouthFront`, `man3MouthFront 1`,
//! `man3MouthFront 2`...), so each copy, and each new film, asked for them
//! again. They are kept here as well, in `visemes.json` beside the workspace,
//! by the mouth's *drawings*: a copy is the same mouth whatever it is called
//! and whatever colour it wears.
//!
//! What a mouth uses, first that applies ([`crate::app::App`]'s `visemes_for`):
//! its own; those set by hand on the same drawings; those found on the same
//! drawings in a film; the same two for a mouth of the same name and length.

use buzz_act::face::{AnimateChart, ChartPrint};
use buzz_scene::{Scene, SymbolId};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// One mouth's visemes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KnownMouth {
    /// Its name without copy numbers, lower case.
    pub name: String,
    pub print: ChartPrint,
    pub visemes: AnimateChart,
    /// Set in the Lip Sync window; else found on a mouth in a film.
    pub by_hand: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct VisemeStore {
    mouths: Vec<KnownMouth>,
    #[serde(skip)]
    path: Option<PathBuf>,
    /// Changed since it was last written.
    #[serde(skip)]
    unsaved: Vec<KnownMouth>,
}

/// A mouth's name without the numbers and "copy" its copies gain.
pub fn base_name(name: &str) -> String {
    let mut n = name.trim().to_lowercase();
    loop {
        let cut = n.trim_end_matches(|c: char| c.is_ascii_digit());
        let shorter = if cut.len() < n.len() && cut.ends_with(' ') { cut.trim_end() } else { n.strip_suffix(" copy").unwrap_or(&n) };
        if shorter.is_empty() || shorter.len() == n.len() {
            return n;
        }
        n = shorter.to_string();
    }
}

/// Names any character's mouth may have: they say nothing about the drawings.
fn says_nothing(name: &str) -> bool {
    matches!(name, "mouth" | "mouths" | "lip" | "lips") || name.starts_with("symbol")
}

impl VisemeStore {
    pub fn settings_path() -> PathBuf {
        buzz_ui::workspace::workspace_path().with_file_name("visemes.json")
    }

    /// The store kept at `path`; empty when there is none yet.
    pub fn open(path: &Path) -> Self {
        let mut store = Self::read(path);
        store.path = Some(path.to_path_buf());
        store
    }

    fn read(path: &Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    /// Write what changed. Another window may have written since this one
    /// read: its mouths are kept.
    pub fn save(&mut self) {
        if self.unsaved.is_empty() {
            return;
        }
        let changed = std::mem::take(&mut self.unsaved);
        let Some(path) = self.path.clone() else { return };
        let mut now = Self::read(&path);
        for mouth in &changed {
            now.put(mouth.clone());
        }
        let tmp = path.with_extension("json.tmp");
        let written = serde_json::to_string_pretty(&now)
            .map_err(std::io::Error::other)
            .and_then(|text| std::fs::write(&tmp, text))
            .and_then(|()| std::fs::rename(&tmp, &path));
        match written {
            Ok(()) => self.mouths = now.mouths,
            Err(e) => {
                tracing::warn!("visemes not saved to {}: {e}", path.display());
                self.unsaved = changed;
            }
        }
    }

    /// Put `mouth` in, over the one of the same drawings. One found in a film
    /// never replaces one set by hand.
    fn put(&mut self, mouth: KnownMouth) -> bool {
        match self.mouths.iter_mut().find(|m| m.print.same_as(&mouth.print)) {
            Some(old) if *old == mouth || (old.by_hand && !mouth.by_hand) => false,
            Some(old) => {
                *old = mouth;
                true
            }
            None => {
                self.mouths.push(mouth);
                true
            }
        }
    }

    fn keep(&mut self, scene: &Scene, id: SymbolId, visemes: AnimateChart, by_hand: bool) {
        let (Some(symbol), Some(print)) = (scene.library().get(id), ChartPrint::of(scene, id)) else { return };
        let mouth = KnownMouth { name: base_name(&symbol.name), print, visemes, by_hand };
        if self.put(mouth.clone()) {
            self.unsaved.retain(|m| !m.print.same_as(&mouth.print));
            self.unsaved.push(mouth);
        }
    }

    /// The visemes set for `id` in the Lip Sync window.
    pub fn set(&mut self, scene: &Scene, id: SymbolId, visemes: AnimateChart) {
        self.keep(scene, id, visemes, true);
    }

    /// **Take the visemes a film's mouths carry**, for mouths never set here:
    /// films made before this was kept. Not those a lip sync wrote by itself
    /// (`usual`, the animator's mapping for every mouth, or a guess).
    pub fn learn(&mut self, scene: &Scene, usual: Option<AnimateChart>) {
        for (id, set) in carried(scene) {
            if !automatic(scene, id, set, usual) {
                self.keep(scene, id, set, false);
            }
        }
    }

    /// The visemes kept for the drawings of `id` as set by hand.
    pub fn set_by_hand(&self, scene: &Scene, id: SymbolId) -> Option<AnimateChart> {
        let print = ChartPrint::of(scene, id)?;
        self.mouths.iter().find(|m| m.by_hand && m.print.same_as(&print)).map(|m| m.visemes)
    }

    /// The visemes kept for `id`: by its drawings, else by its name.
    pub fn known(&self, scene: &Scene, id: SymbolId) -> Option<AnimateChart> {
        if self.mouths.is_empty() {
            return None;
        }
        let print = ChartPrint::of(scene, id)?;
        if let Some(m) = self.mouths.iter().find(|m| m.print.same_as(&print)) {
            return Some(m.visemes);
        }
        let name = base_name(&scene.library().get(id)?.name);
        if says_nothing(&name) {
            return None;
        }
        let named = |by_hand: bool| self.mouths.iter().rev().find(|m| m.by_hand == by_hand && m.name == name && m.print.frames == print.frames);
        named(true).or_else(|| named(false)).map(|m| m.visemes)
    }

    /// Put the kept visemes on every mouth of `scene` that has none of its own.
    pub fn put_on_mouths(&self, scene: &mut Scene) {
        if self.mouths.is_empty() {
            return;
        }
        let found: Vec<(SymbolId, AnimateChart)> = scene
            .library()
            .iter()
            .filter(|s| s.length() > 1 && buzz_act::face::animate_chart_of(scene, s.id).is_none())
            .filter(|s| {
                let n = s.name.to_lowercase();
                n.contains("mouth") || n.contains("lip") || s.tags.iter().any(|t| buzz_act::face::is_viseme_tag(t))
            })
            .filter_map(|s| Some((s.id, self.known(scene, s.id)?)))
            .collect();
        for (id, visemes) in found {
            buzz_act::face::set_animate_chart(scene, id, visemes);
        }
    }
}

/// The mouths of a film that carry visemes, oldest first.
fn carried(scene: &Scene) -> Vec<(SymbolId, AnimateChart)> {
    let mut found: Vec<_> = scene.library().iter().filter_map(|s| Some((s.id, buzz_act::face::animate_chart_of(scene, s.id)?))).collect();
    found.sort_by_key(|(id, _)| id.0);
    found
}

/// Is `set`, carried by mouth `id`, what a lip sync puts there by itself?
pub fn automatic(scene: &Scene, id: SymbolId, set: AnimateChart, usual: Option<AnimateChart>) -> bool {
    let last = scene.library().get(id).map_or(1, |s| s.length()).saturating_sub(1);
    let fit = |m: AnimateChart| m.map(|f| f.min(last));
    usual.is_some_and(|u| fit(u) == set) || fit(buzz_act::face::animate_from_map(&buzz_act::face::analyse_mouth_chart(scene, id))) == set
}

/// Every other mouth of `scene` with the drawings of `id`.
pub fn copies_of(scene: &Scene, id: SymbolId) -> Vec<SymbolId> {
    let (Some(symbol), Some(print)) = (scene.library().get(id), ChartPrint::of(scene, id)) else { return Vec::new() };
    let (frames, layers) = (symbol.length(), symbol.layers.len());
    scene
        .library()
        .iter()
        .filter(|s| s.id != id && s.length() == frames && s.layers.len() == layers)
        .map(|s| s.id)
        .filter(|other| ChartPrint::of(scene, *other).is_some_and(|p| p.same_as(&print)))
        .collect()
}
