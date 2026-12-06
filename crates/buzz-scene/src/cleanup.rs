//! **Clean Up Layers** (L2 of `docs/LAYER_MANAGEMENT_PLAN.md`): delete empty
//! layers, trim trailing blank keyframes, remove empty folders.
//!
//! One rule for preview and apply: [`LayerStack::cleanup_plan`] says what
//! would change, [`LayerStack::apply_cleanup`] does exactly that, and
//! [`Scene::cleanup_preview`] / [`Scene::cleanup_layers`] run the same plans
//! over the chosen scope.

use std::collections::HashSet;

use crate::layer::{Layer, LayerId, LayerKind, LayerStack};
use crate::symbol::SymbolId;
use crate::timeline::LayerTimeline;
use crate::Scene;

/// Which passes run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CleanupOptions {
    /// Delete layers with no artwork and no sound in any keyframe.
    pub empty_layers: bool,
    /// Trim the run of blank keyframes after a layer's last content.
    pub trim: bool,
    /// Remove folders with no children.
    pub folders: bool,
}

impl Default for CleanupOptions {
    fn default() -> Self {
        Self {
            empty_layers: true,
            trim: true,
            folders: true,
        }
    }
}

/// Which timelines a cleanup covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CleanupScope {
    /// The timeline being edited (the open symbol, or the stage).
    #[default]
    Timeline,
    /// The stage plus every library symbol.
    WholeScene,
}

/// What a cleanup would do to one layer stack.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CleanupPlan {
    /// Non-folder layers to delete, front to back.
    pub empty_layers: Vec<LayerId>,
    /// Layers to shorten, with their new length in frames.
    pub trims: Vec<(LayerId, u32)>,
    /// Folders to delete (empty, or emptied by this plan), front to back.
    pub empty_folders: Vec<LayerId>,
}

impl CleanupPlan {
    /// Nothing to do.
    pub fn is_empty(&self) -> bool {
        self.empty_layers.is_empty() && self.trims.is_empty() && self.empty_folders.is_empty()
    }

    /// Frames the trims remove from `stack` (the stack the plan was made for).
    pub fn frames_trimmed(&self, stack: &LayerStack) -> usize {
        self.trims
            .iter()
            .filter_map(|(id, len)| stack.get(*id).map(|l| l.length().saturating_sub(*len) as usize))
            .sum()
    }
}

/// What [`Scene::cleanup_layers`] did (or [`Scene::cleanup_preview`] would do).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CleanupReport {
    pub layers_deleted: usize,
    pub frames_trimmed: usize,
    pub folders_removed: usize,
    /// Library symbols changed.
    pub symbols_touched: usize,
}

impl CleanupReport {
    /// Nothing to do.
    pub fn is_empty(&self) -> bool {
        self.layers_deleted == 0 && self.frames_trimmed == 0 && self.folders_removed == 0
    }
}

/// Does this keyframe hold anything worth keeping? Sound counts, and so does
/// a frame label (scripts and the timeline read labels off blank keyframes).
fn keyframe_has_content(k: &crate::timeline::Keyframe) -> bool {
    !k.objects.is_empty() || k.sound.is_some() || k.label.is_some()
}

/// Empty for cleanup purposes: [`Layer::is_empty_layer`] and no labels.
fn cleanup_empty(layer: &Layer) -> bool {
    layer.is_empty_layer() && layer.frames.keyframes().iter().all(|k| k.label.is_none())
}

/// Where a layer's content ends: the start of the blank run after its last
/// content keyframe, or its length when it has no such run. `None` with no
/// content at all.
fn content_end(layer: &Layer) -> Option<u32> {
    let keys = layer.frames.keyframes();
    let last = keys.iter().rposition(keyframe_has_content)?;
    Some(keys.get(last + 1).map_or(layer.length(), |k| k.start))
}

/// Mask/guide runs are positional, so these kinds belong to the run below a
/// mask or guide.
fn is_run_member(kind: LayerKind) -> bool {
    matches!(kind, LayerKind::Masked | LayerKind::Guided)
}

impl LayerStack {
    /// The full cleanup (every pass on) for this stack.
    pub fn cleanup_plan(&self) -> CleanupPlan {
        self.cleanup_plan_with(CleanupOptions::default(), &HashSet::new())
    }

    /// The cleanup for this stack with only the chosen passes. `protected`
    /// layers are never deleted (the stage passes the layers lights sit
    /// above).
    ///
    /// Never deleted: a folder with children, a layer something files under
    /// or follows, a mask or guide with its run beneath it, a layer whose
    /// removal would join the run below it to a mask or guide above, an
    /// `audio_guide` layer, a layer with a frame label — and never every
    /// layer (a timeline keeps at least one). Deletions are planned to a
    /// fixpoint, so a folder emptied by this plan counts as empty.
    pub fn cleanup_plan_with(&self, opts: CleanupOptions, protected: &HashSet<LayerId>) -> CleanupPlan {
        let layers: Vec<&std::sync::Arc<Layer>> = self.iter().collect();
        let mut plan = CleanupPlan::default();
        let mut gone: HashSet<LayerId> = HashSet::new();

        if opts.empty_layers || opts.folders {
            // Bounded: each round removes at least one layer or stops.
            for _ in 0..=layers.len() {
                let mut changed = false;
                for (i, layer) in layers.iter().enumerate() {
                    if gone.contains(&layer.id) || protected.contains(&layer.id) || layer.audio_guide {
                        continue;
                    }
                    let folder = layer.kind == LayerKind::Folder;
                    let wanted = if folder {
                        opts.folders
                    } else {
                        opts.empty_layers && cleanup_empty(layer)
                    };
                    if !wanted {
                        continue;
                    }
                    let depended = layers.iter().any(|o| {
                        o.id != layer.id
                            && !gone.contains(&o.id)
                            && (o.parent == Some(layer.id) || o.follows == Some(layer.id))
                    });
                    if depended {
                        continue;
                    }
                    let below = layers[i + 1..].iter().find(|o| !gone.contains(&o.id));
                    if let Some(below) = below
                        && is_run_member(below.kind)
                        && below.kind != layer.kind
                    {
                        continue;
                    }
                    gone.insert(layer.id);
                    changed = true;
                }
                if !changed {
                    break;
                }
            }
            // A timeline keeps at least one layer: spare the first top-level
            // one (preferring a drawing layer over a folder).
            if !layers.is_empty() && gone.len() == layers.len() {
                let spare = layers
                    .iter()
                    .find(|l| l.parent.is_none() && l.kind != LayerKind::Folder)
                    .or_else(|| layers.iter().find(|l| l.parent.is_none()))
                    .unwrap_or(&layers[0]);
                gone.remove(&spare.id);
            }
            for layer in &layers {
                if gone.contains(&layer.id) {
                    if layer.kind == LayerKind::Folder {
                        plan.empty_folders.push(layer.id);
                    } else {
                        plan.empty_layers.push(layer.id);
                    }
                }
            }
        }

        if opts.trim {
            let stack_end = layers
                .iter()
                .filter(|l| !gone.contains(&l.id) && l.kind != LayerKind::Folder)
                .filter_map(|l| content_end(l))
                .max()
                .unwrap_or(0);
            for layer in &layers {
                if gone.contains(&layer.id) || layer.kind == LayerKind::Folder || layer.audio_guide {
                    continue;
                }
                let blank_from = content_end(layer).unwrap_or(0);
                let new_len = blank_from.max(stack_end).max(1);
                if new_len < layer.length() {
                    plan.trims.push((layer.id, new_len));
                }
            }
        }
        plan
    }

    /// Apply a plan made by [`Self::cleanup_plan`] for this stack.
    pub fn apply_cleanup(&mut self, plan: &CleanupPlan) {
        let removed: HashSet<LayerId> =
            plan.empty_layers.iter().chain(&plan.empty_folders).copied().collect();
        for id in &removed {
            self.remove(*id);
        }
        // Nothing is left pointing at a removed layer (the plan never
        // removes a layer that is still depended on, but be safe).
        let dangling: Vec<LayerId> = self
            .iter()
            .filter(|l| {
                l.follows.is_some_and(|f| removed.contains(&f))
                    || l.parent.is_some_and(|p| removed.contains(&p))
            })
            .map(|l| l.id)
            .collect();
        for id in dangling {
            self.update(id, |l| {
                if l.follows.is_some_and(|f| removed.contains(&f)) {
                    l.follows = None;
                    l.follows_bone = None;
                }
                if l.parent.is_some_and(|p| removed.contains(&p)) {
                    l.parent = None;
                }
            });
        }
        for (id, len) in &plan.trims {
            self.update(*id, |l| {
                if *len >= l.length() {
                    return;
                }
                let keys: Vec<_> = l
                    .frames
                    .keyframes()
                    .iter()
                    .filter(|k| k.start < *len)
                    .cloned()
                    .collect();
                l.frames = LayerTimeline::from_parts(keys, *len);
            });
        }
    }
}

/// Whose stack a plan is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Stage,
    Symbol(SymbolId),
}

impl Scene {
    /// The layers lights sit above on the stage: deleting one would move the
    /// light's slot, so they are never cleaned up.
    fn light_anchors(&self) -> HashSet<LayerId> {
        self.lights.lights.iter().filter_map(|l| l.above).map(LayerId).collect()
    }

    fn cleanup_plans(&self, scope: CleanupScope, opts: CleanupOptions) -> Vec<(Target, CleanupPlan)> {
        let stage_plan = || (Target::Stage, self.layers.cleanup_plan_with(opts, &self.light_anchors()));
        let symbol_plan = |id: SymbolId| {
            self.library
                .get(id)
                .map(|s| (Target::Symbol(id), s.layers.cleanup_plan_with(opts, &HashSet::new())))
        };
        let mut plans = Vec::new();
        match scope {
            CleanupScope::Timeline => {
                match self.editing_symbol().filter(|id| self.library.get(*id).is_some()) {
                    Some(id) => plans.extend(symbol_plan(id)),
                    None => plans.push(stage_plan()),
                }
            }
            CleanupScope::WholeScene => {
                plans.push(stage_plan());
                let ids: Vec<SymbolId> = self.library.iter().map(|s| s.id).collect();
                plans.extend(ids.into_iter().filter_map(symbol_plan));
            }
        }
        plans.retain(|(_, p)| !p.is_empty());
        plans
    }

    fn stack_of(&self, target: Target) -> Option<&LayerStack> {
        match target {
            Target::Stage => Some(&self.layers),
            Target::Symbol(id) => self.library.get(id).map(|s| &s.layers),
        }
    }

    fn report_for(&self, plans: &[(Target, CleanupPlan)]) -> CleanupReport {
        let mut report = CleanupReport::default();
        for (target, plan) in plans {
            let Some(stack) = self.stack_of(*target) else { continue };
            report.layers_deleted += plan.empty_layers.len();
            report.folders_removed += plan.empty_folders.len();
            report.frames_trimmed += plan.frames_trimmed(stack);
            if matches!(target, Target::Symbol(_)) {
                report.symbols_touched += 1;
            }
        }
        report
    }

    /// What [`Self::cleanup_layers`] would do, without changing anything.
    pub fn cleanup_preview(&self, scope: CleanupScope, opts: CleanupOptions) -> CleanupReport {
        self.report_for(&self.cleanup_plans(scope, opts))
    }

    /// **Clean Up Layers** over `scope`. Bumps the revision only when
    /// something changed.
    pub fn cleanup_layers(&mut self, scope: CleanupScope, opts: CleanupOptions) -> CleanupReport {
        let plans = self.cleanup_plans(scope, opts);
        let report = self.report_for(&plans);
        for (target, plan) in &plans {
            match target {
                Target::Stage => self.edit_stage_layers().apply_cleanup(plan),
                Target::Symbol(id) => {
                    if let Some(stack) = self.library_mut().layers_mut(*id) {
                        stack.apply_cleanup(plan);
                    }
                }
            }
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::ShapeData;
    use buzz_geom::BezPath;
    use peniko::Color;

    fn dot() -> ShapeData {
        let mut p = BezPath::new();
        p.move_to((0.0, 0.0));
        p.line_to((4.0, 0.0));
        p.line_to((4.0, 4.0));
        p.close_path();
        ShapeData::filled(p, Color::from_rgb8(10, 20, 30))
    }

    /// Give `layer` a blank keyframe at `frame` so its length reaches
    /// `frame + 1` without adding content.
    fn extend(s: &mut Scene, layer: LayerId, frame: u32) {
        s.layers.update(layer, |l| {
            l.frames.insert_blank_keyframe(frame);
        });
    }

    fn ids(s: &Scene) -> Vec<LayerId> {
        s.layers.iter().map(|l| l.id).collect()
    }

    /// An empty scene (no layers) has nothing to clean and stays untouched,
    /// revision included.
    #[test]
    fn empty_scene_is_a_no_op() {
        let mut s = Scene::empty();
        let rev = s.revision();
        let r = s.cleanup_layers(CleanupScope::WholeScene, CleanupOptions::default());
        assert!(r.is_empty());
        assert_eq!(s.revision(), rev);
        assert!(s.layers.cleanup_plan().is_empty());
    }

    /// A lone empty layer is never deleted: a timeline keeps at least one.
    #[test]
    fn last_layer_is_never_deleted() {
        let mut s = Scene::empty();
        let a = s.add_layer("a", LayerKind::Normal);
        let r = s.cleanup_layers(CleanupScope::Timeline, CleanupOptions::default());
        assert_eq!(r.layers_deleted, 0);
        assert_eq!(ids(&s), vec![a]);
    }

    /// Empty layers go, layers with artwork stay, and a second run changes
    /// nothing (idempotent, and no revision bump).
    #[test]
    fn deletes_empty_layers_keeps_artwork_and_is_idempotent() {
        let mut s = Scene::empty();
        let keep = s.add_layer("keep", LayerKind::Normal);
        let empty = s.add_layer("empty", LayerKind::Normal);
        s.add_shape(keep, dot()).unwrap();
        let r = s.cleanup_layers(CleanupScope::Timeline, CleanupOptions::default());
        assert_eq!(r.layers_deleted, 1);
        assert_eq!(ids(&s), vec![keep]);
        assert!(!ids(&s).contains(&empty));
        let rev = s.revision();
        let r2 = s.cleanup_layers(CleanupScope::Timeline, CleanupOptions::default());
        assert!(r2.is_empty());
        assert_eq!(s.revision(), rev);
    }

    /// Artwork on a LATER keyframe counts as content: the layer is kept even
    /// though frame 0 is blank.
    #[test]
    fn content_on_later_keyframe_keeps_layer() {
        let mut s = Scene::empty();
        let a = s.add_layer("late", LayerKind::Normal);
        let b = s.add_layer("other", LayerKind::Normal);
        s.add_shape(b, dot()).unwrap();
        s.layers.update(a, |l| {
            l.frames.insert_blank_keyframe(6);
        });
        s.add_shape_at(a, 6, dot()).unwrap();
        let r = s.cleanup_layers(CleanupScope::Timeline, CleanupOptions::default());
        assert_eq!(r.layers_deleted, 0);
        assert_eq!(ids(&s).len(), 2);
    }

    /// Trailing blank frames are trimmed to the longest layer's content end,
    /// not to each layer's own content; the content frame itself survives.
    #[test]
    fn trims_trailing_blank_keyframes_to_stack_content_end() {
        let mut s = Scene::empty();
        let a = s.add_layer("a", LayerKind::Normal);
        let b = s.add_layer("b", LayerKind::Normal);
        s.add_shape(a, dot()).unwrap();
        s.add_shape(b, dot()).unwrap();
        extend(&mut s, a, 19); // a: content 0..19, blank key at 19, length 20
        let before = s.layers.get(a).unwrap().length();
        assert_eq!(before, 20);
        let plan = s.layers.cleanup_plan();
        assert!(plan.empty_layers.is_empty());
        // Content ends at frame 19 for a (the blank run starts there); b is
        // length 1 and would be extended by nothing: only a is trimmed.
        assert_eq!(plan.trims, vec![(a, 19)]);
        assert_eq!(plan.frames_trimmed(&s.layers), 1);
        let r = s.cleanup_layers(CleanupScope::Timeline, CleanupOptions::default());
        assert_eq!(r.frames_trimmed, 1);
        assert_eq!(s.layers.get(a).unwrap().length(), 19);
        assert_eq!(s.layers.get(a).unwrap().frames.keyframe_count(), 1);
        assert!(s.layers.get(a).unwrap().frames.keyframes().iter().all(|k| k.start < 19));
    }

    /// Turning every pass off plans nothing, even with empty layers present.
    #[test]
    fn all_options_off_does_nothing() {
        let mut s = Scene::empty();
        s.add_layer("x", LayerKind::Normal);
        let y = s.add_layer("y", LayerKind::Normal);
        extend(&mut s, y, 9);
        let off = CleanupOptions { empty_layers: false, trim: false, folders: false };
        assert!(s.layers.cleanup_plan_with(off, &HashSet::new()).is_empty());
        assert!(s.cleanup_preview(CleanupScope::Timeline, off).is_empty());
    }

    /// Preview reports exactly what apply then does, without mutating.
    #[test]
    fn preview_matches_apply() {
        let mut s = Scene::empty();
        let keep = s.add_layer("keep", LayerKind::Normal);
        s.add_layer("e1", LayerKind::Normal);
        s.add_layer("e2", LayerKind::Normal);
        s.add_shape(keep, dot()).unwrap();
        let rev = s.revision();
        let preview = s.cleanup_preview(CleanupScope::Timeline, CleanupOptions::default());
        assert_eq!(s.revision(), rev);
        assert_eq!(s.layers.len(), 3);
        let done = s.cleanup_layers(CleanupScope::Timeline, CleanupOptions::default());
        assert_eq!(preview, done);
        assert_eq!(done.layers_deleted, 2);
    }

    /// An empty folder is removed; a folder with a child is kept; a folder
    /// emptied by the same plan goes too (fixpoint).
    #[test]
    fn folders_removed_when_empty_including_cascade() {
        let mut s = Scene::empty();
        let keep = s.add_layer("keep", LayerKind::Normal);
        s.add_shape(keep, dot()).unwrap();
        let outer = s.add_layer("outer", LayerKind::Folder);
        let inner = s.add_layer("inner", LayerKind::Folder);
        let lone = s.add_layer("lone", LayerKind::Folder);
        s.layers.update(inner, |l| l.parent = Some(outer));
        let plan = s.layers.cleanup_plan();
        assert!(plan.empty_folders.contains(&lone));
        assert!(plan.empty_folders.contains(&inner));
        assert!(plan.empty_folders.contains(&outer), "outer is emptied by the plan");
        s.cleanup_layers(CleanupScope::Timeline, CleanupOptions::default());
        assert_eq!(ids(&s), vec![keep]);

        // A folder that still has a child is kept.
        let mut s = Scene::empty();
        let child = s.add_layer("child", LayerKind::Normal);
        s.add_shape(child, dot()).unwrap();
        let folder = s.add_layer("f", LayerKind::Folder);
        s.layers.update(child, |l| l.parent = Some(folder));
        assert!(s.layers.cleanup_plan().is_empty());
    }

    /// A frame label on an otherwise blank keyframe protects the layer.
    #[test]
    fn labelled_blank_layer_is_kept() {
        let mut s = Scene::empty();
        let keep = s.add_layer("keep", LayerKind::Normal);
        s.add_shape(keep, dot()).unwrap();
        let lab = s.add_layer("labelled", LayerKind::Normal);
        s.layers.update(lab, |l| {
            l.frames.set_label(0, Some("intro".into()));
        });
        let plan = s.layers.cleanup_plan();
        assert!(plan.empty_layers.is_empty());
    }

    /// Protected layers (those lights sit above) are never deleted.
    #[test]
    fn protected_layers_survive() {
        let mut s = Scene::empty();
        let keep = s.add_layer("keep", LayerKind::Normal);
        s.add_shape(keep, dot()).unwrap();
        let guarded = s.add_layer("guarded", LayerKind::Normal);
        let mut prot = HashSet::new();
        prot.insert(guarded);
        let plan = s.layers.cleanup_plan_with(CleanupOptions::default(), &prot);
        assert!(plan.empty_layers.is_empty());
        assert_eq!(s.layers.cleanup_plan().empty_layers, vec![guarded]);
    }

    /// Whole-scene scope also cleans library symbols and counts them; the
    /// symbol's own last layer is spared.
    #[test]
    fn whole_scene_cleans_symbols() {
        let mut s = Scene::default();
        let stage_layer = s.layers.iter().next().unwrap().id;
        s.add_shape(stage_layer, dot()).unwrap();
        let sym = s.add_symbol("Sym", crate::symbol::SymbolKind::Graphic, None);
        let sym_layers: Vec<LayerId> = s.library.get(sym).unwrap().layers.iter().map(|l| l.id).collect();
        assert_eq!(sym_layers.len(), 1);
        // Add a second, blank layer inside the symbol.
        assert!(s.enter_symbol(sym));
        let extra = s.add_layer("extra", LayerKind::Normal);
        s.add_shape(extra, dot()).unwrap();
        let blank = s.add_layer("blank", LayerKind::Normal);
        s.exit_symbol();
        let r = s.cleanup_layers(CleanupScope::WholeScene, CleanupOptions::default());
        assert_eq!(r.symbols_touched, 1);
        assert!(r.layers_deleted >= 1);
        let left: Vec<LayerId> = s.library.get(sym).unwrap().layers.iter().map(|l| l.id).collect();
        assert!(!left.contains(&blank));
        assert!(left.contains(&extra));
    }
}
