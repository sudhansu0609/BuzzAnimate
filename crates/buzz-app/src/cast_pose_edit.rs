//! **Editing a Cast character's poses** (CAST_POSES_PLAN C2 e1-e3): add a pose
//! from a Library symbol, a picture or an FLA symbol, remove or rename one, write
//! a character edited on the stage back over its asset, and keep a symbol set
//! with the character when it is added to the Cast.
//!
//! Every write backs the asset up first (a copy under
//! `<root>/_cast_backup/<stamp>_<what>/<rel path>`); nothing is erased.

use std::path::{Path, PathBuf};

use buzz_doc::{Asset, AssetLibrary};
use buzz_scene::{ImportTarget, LayerId, ObjectId, Scene, SymbolId};

use crate::cast_combine::{main_symbol, pose_scene};

/// Where a new pose's artwork comes from.
pub enum PoseInput<'a> {
    /// A symbol of this document's Library, by name.
    LibrarySymbol(&'a Scene, &'a str),
    /// A rig already built (a picture or an FLA symbol): its stage is the pose.
    Rig(Scene),
}

fn root_of(library: &AssetLibrary) -> Result<PathBuf, String> {
    library.root().map(Path::to_path_buf).ok_or_else(|| "there is no assets folder on this machine".to_string())
}

/// Copy `asset`'s file to `<root>/_cast_backup/<stamp>_<tag>/<rel path>`.
pub fn backup_asset(root: &Path, asset: &Asset, stamp: &str, tag: &str) -> Result<PathBuf, String> {
    let base = root.join(crate::cast_fresh::BACKUP_FOLDER).join(format!("{stamp}_{tag}"));
    let rel = asset
        .path
        .strip_prefix(root)
        .map(Path::to_path_buf)
        .unwrap_or_else(|_| PathBuf::from(&asset.folder).join(asset.path.file_name().unwrap_or_default()));
    let to = base.join(rel);
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("could not make the backup folder: {e}"))?;
    }
    std::fs::copy(&asset.path, &to).map_err(|e| format!("could not back up {}: {e}", asset.name))?;
    Ok(base)
}

/// The asset's scene as a combined character: its own when it is one, else the
/// single pose wrapped in a main symbol named after the asset.
fn combined_of(library: &AssetLibrary, asset: &Asset) -> Result<(Scene, SymbolId), String> {
    let scene = library.load(asset).map_err(|e| format!("could not read {}: {e}", asset.name))?;
    match main_symbol(&scene) {
        Some(main) => Ok((scene, main)),
        None => pose_scene(&scene, &asset.name),
    }
}

fn name_of(scene: &Scene, id: SymbolId) -> String {
    scene.library().get(id).map(|s| s.name.clone()).unwrap_or_default()
}

fn write_back(library: &mut AssetLibrary, asset: &Asset, scene: &Scene, stamp: &str, tag: &str) -> Result<PathBuf, String> {
    let root = root_of(library)?;
    let backup = backup_asset(&root, asset, stamp, tag)?;
    buzz_doc::format::save(scene, &asset.path).map_err(|e| format!("could not save {}: {e}", asset.name))?;
    library.rescan();
    Ok(backup)
}

/// The poses of a scene's combined character, main first (empty when it is one pose).
pub fn pose_names(scene: &Scene) -> Vec<String> {
    match main_symbol(scene) {
        Some(main) => scene.library().symbol_set(main).into_iter().map(|id| name_of(scene, id)).collect(),
        None => Vec::new(),
    }
}

/// **Add a pose** `<Character> <label>` to `asset`. A character that is a single
/// pose becomes a combined one with the new pose in its set. Returns the pose's
/// full name.
pub fn add_pose(library: &mut AssetLibrary, asset: &Asset, label: &str, input: PoseInput<'_>, stamp: &str) -> Result<String, String> {
    let label = label.trim();
    if label.is_empty() {
        return Err("the pose needs a name".into());
    }
    let (mut combined, main) = combined_of(library, asset)?;
    let full = format!("{} {label}", name_of(&combined, main));
    if combined
        .library()
        .symbol_set(main)
        .iter()
        .any(|id| name_of(&combined, *id).eq_ignore_ascii_case(&full))
    {
        return Err(format!("{} already has a pose called {full}", asset.name));
    }
    let before: Vec<SymbolId> = combined.library().iter().map(|s| s.id).collect();
    let (wanted, held) = match input {
        PoseInput::LibrarySymbol(doc, name) => {
            let id = doc.library().find_by_name(name).map(|s| s.id).ok_or_else(|| format!("no symbol called {name} in the Library"))?;
            let held = doc.extract_symbol(id).ok_or_else(|| format!("could not take {name} from the Library"))?;
            (name.to_string(), held)
        }
        PoseInput::Rig(rig) => {
            let (held, _) = pose_scene(&rig, &full)?;
            (full.clone(), held)
        }
    };
    let report = combined.merge(&held, ImportTarget::Library);
    let given = report.renamed.iter().find(|(w, _)| *w == wanted).map(|(_, g)| g.clone()).unwrap_or(wanted);
    let new_id = combined
        .library()
        .iter()
        .filter(|s| !before.contains(&s.id))
        .find(|s| s.name == given)
        .map(|s| s.id)
        .ok_or_else(|| format!("{label}: not found after the merge"))?;
    // Named `<Character> <label>` so the Pose dropdown reads well.
    let unique = if combined.library().find_by_name(&full).is_none() { full.clone() } else { combined.library().unique_name(&full) };
    combined.library_mut().update(new_id, |s| s.name = unique.clone());
    if !combined.library_mut().include_in_set(main, new_id) {
        return Err(format!("{label}: could not join {}'s set", asset.name));
    }
    write_back(library, asset, &combined, stamp, "pose")?;
    Ok(unique)
}

/// **Remove a pose** (its full name). The main pose cannot be removed.
pub fn remove_pose(library: &mut AssetLibrary, asset: &Asset, pose: &str, stamp: &str) -> Result<(), String> {
    let scene = library.load(asset).map_err(|e| format!("could not read {}: {e}", asset.name))?;
    let main = main_symbol(&scene).ok_or_else(|| format!("{} has only one pose", asset.name))?;
    let id = scene
        .library()
        .symbol_set(main)
        .into_iter()
        .find(|id| name_of(&scene, *id) == pose)
        .ok_or_else(|| format!("{} has no pose called {pose}", asset.name))?;
    if id == main {
        return Err("the main pose cannot be removed".into());
    }
    let mut scene = scene;
    scene.library_mut().remove_from_set(main, id);
    scene.library_mut().remove(id);
    // Whatever only that pose used goes with it.
    let layer = scene.stage_layers().iter().next().map(|l| l.name.clone()).unwrap_or_else(|| asset.name.clone());
    let kept = crate::asset_index::symbol_scene(&scene, main, &layer).ok_or("could not rebuild the character")?;
    write_back(library, asset, &kept, stamp, "remove_pose")?;
    Ok(())
}

/// **Put a pose saved on the stage back into its Cast character** (right-click
/// ▸ Pose ▸ Save Changes to Pose): each part of the Cast's pose `pose` takes
/// the place `master` (the shot's pose symbol's layers) gives it, so every shot
/// that casts the character has the pose as saved. Matched part for part, the
/// master audio guide left out of both; a pose named with a copy number in the
/// shot (`Raju Side 2`, renamed on the way in) is the Cast's `Raju Side`.
/// Backed up first, like every change to a Cast asset. The parts changed: 0
/// when the Cast already had the pose this way, and nothing is written.
pub fn save_pose_to_cast(library: &mut AssetLibrary, asset: &Asset, pose: &str, master: &buzz_scene::LayerStack, stamp: &str) -> Result<usize, String> {
    let mut scene = library.load(asset).map_err(|e| format!("could not read {}: {e}", asset.name))?;
    let main = main_symbol(&scene).ok_or_else(|| format!("{} has no poses", asset.name))?;
    let set = scene.library().symbol_set(main);
    let base = crate::cast_combine::without_copy_number(pose).to_string();
    let id = set
        .iter()
        .copied()
        .find(|id| name_of(&scene, *id) == pose)
        .or_else(|| set.iter().copied().find(|id| name_of(&scene, *id) == base))
        .ok_or_else(|| format!("{} has no pose called {base}", asset.name))?;
    let theirs: Vec<buzz_scene::LayerId> = scene
        .library()
        .get(id)
        .map(|s| s.layers.iter().filter(|l| !l.audio_guide).map(|l| l.id).collect())
        .unwrap_or_default();
    let ours: Vec<Vec<buzz_geom::Affine>> = master
        .iter()
        .filter(|l| !l.audio_guide)
        .map(|l| l.frames.objects_at(0).iter().map(|o| o.transform).collect())
        .collect();
    if theirs.len() != ours.len() {
        return Err(format!("{base} in the Cast has different parts from the one here"));
    }
    let mut changed = 0;
    if let Some(layers) = scene.library_mut().layers_mut(id) {
        for (layer, to) in theirs.iter().zip(&ours) {
            layers.update(*layer, |l| {
                let objects = l.frames.objects_at(0);
                if objects.len() == to.len() && objects.iter().zip(to).any(|(o, t)| o.transform != *t) {
                    let moved = objects
                        .iter()
                        .zip(to)
                        .map(|(o, t)| {
                            let mut copy = (**o).clone();
                            copy.transform = *t;
                            std::sync::Arc::new(copy)
                        })
                        .collect();
                    l.frames.set_objects(0, moved);
                    changed += 1;
                }
            });
        }
    }
    if changed > 0 {
        write_back(library, asset, &scene, stamp, "save_pose")?;
    }
    Ok(changed)
}

/// **Rename a pose** (full name) to `<Character> <label>`.
pub fn rename_pose(library: &mut AssetLibrary, asset: &Asset, pose: &str, label: &str, stamp: &str) -> Result<String, String> {
    let label = label.trim();
    if label.is_empty() {
        return Err("the pose needs a name".into());
    }
    let mut scene = library.load(asset).map_err(|e| format!("could not read {}: {e}", asset.name))?;
    let main = main_symbol(&scene).ok_or_else(|| format!("{} has only one pose", asset.name))?;
    let full = format!("{} {label}", name_of(&scene, main));
    let set = scene.library().symbol_set(main);
    let id = set
        .iter()
        .copied()
        .find(|id| name_of(&scene, *id) == pose)
        .ok_or_else(|| format!("{} has no pose called {pose}", asset.name))?;
    if id == main {
        return Err("the main pose is named after the character; rename the character instead".into());
    }
    if set.iter().any(|other| *other != id && name_of(&scene, *other).eq_ignore_ascii_case(&full)) {
        return Err(format!("{} already has a pose called {full}", asset.name));
    }
    scene.library_mut().update(id, |s| s.name = full.clone());
    write_back(library, asset, &scene, stamp, "rename_pose")?;
    Ok(full)
}

/// Whether `scene` has the Cast character `<folder>/<name>` placed in it,
/// unpacked onto the stage as a folder of layers.
pub fn is_placed(scene: &Scene, folder: &str, name: &str) -> bool {
    let link = format!("{folder}/{name}");
    let pose_link = format!("{link}|");
    scene
        .layers()
        .iter()
        .chain(scene.stage_layers().iter())
        .any(|l| l.cast_source.as_deref().is_some_and(|s| s == link || s.starts_with(&pose_link)))
}

/// **The Cast is where a character's poses are set; a shot follows it.**
///
/// Makes the copy of `<folder>/<name>` already placed in `scene` match its
/// Cast file `cast`: the poses the Cast has, in its order, under its names. A
/// pose added in the Cast arrives here (copied with what it draws); one
/// removed there leaves the Pose menu (its artwork stays on any frame already
/// showing it); and `renamed`, a pose renamed in the Cast as `(old, new)` by
/// full name, is renamed here too, with the layers that show it. Whether
/// anything changed.
pub fn sync_placed_character(scene: &mut Scene, cast: &Scene, folder: &str, name: &str, renamed: Option<(&str, &str)>) -> bool {
    sync_character(scene, cast, folder, name, renamed, false)
}

/// **A film's own copy of a Cast character takes the Cast's poses** (user
/// 2026-11-21: "I have the poses set in the bhushan cast, still when I click
/// Pose I do not see the options"). A character brought into the film some
/// other way than placing it from the Cast — imported with the FLA, pasted
/// from another film — is a symbol of the same name with no poses linked.
/// Its poses are copied in from `cast` (with what they draw, renamed where a
/// name is taken) and linked as its set, the way
/// [`sync_placed_character`] does for one placed from the Cast. Whether
/// anything changed; nothing does when the Cast has no other poses.
pub fn link_cast_poses(scene: &mut Scene, cast: &Scene, name: &str) -> bool {
    link_cast_poses_as(scene, cast, name, StandsFor::Main)
}

/// Which of the Cast's poses the film's own symbol is a copy of, when its
/// poses are linked from the Cast: that one is not copied in again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StandsFor<'a> {
    /// The Cast's main pose (the film's `bhushan` for `Cast/bhushan`).
    Main,
    /// The Cast pose of this full name.
    Pose(&'a str),
    /// None of them: every Cast pose is copied in.
    Nothing,
}

/// [`link_cast_poses`] for a film symbol that is a copy of the Cast pose
/// `stands_for` — named differently from the Cast character (the film's
/// `shirtFront 3` is `Cast/DeepakFront`'s front pose).
pub fn link_cast_poses_as(scene: &mut Scene, cast: &Scene, name: &str, stands_for: StandsFor<'_>) -> bool {
    if pose_names(cast).len() < 2 {
        return false;
    }
    let changed = sync_character_as(scene, cast, "", name, None, true, stands_for);
    // Every pose stands where the main pose stands, as tall as it is: the
    // Cast's own poses are drawn at their own spot and size, and this film's
    // main is its own drawing, so they are lined up on it here, as placing a
    // character from the Cast does (`App::line_up_placed_poses`).
    let lined = line_up_linked_poses(scene, cast, name);
    changed || lined
}

/// **Line up the poses of the film's own copy of a Cast character** on its
/// main pose — the same feet, the same height (`cast_combine::normalise_poses`)
/// — when they are the Cast's poses linked by [`link_cast_poses`]. Whether
/// anything moved.
pub fn line_up_linked_poses(scene: &mut Scene, cast: &Scene, name: &str) -> bool {
    let Some(main) = scene.library().find_by_name(name).map(|s| s.id) else {
        return false;
    };
    let set = scene.library().symbol_set(main);
    let cast_poses = pose_names(cast);
    // The main is the film's own drawing, whatever it is called; a pose
    // copied in under a taken name (`DeepakFront deepakSide 1`) is still the
    // Cast's, and stands where the main does like the rest (user 2026-11-24:
    // "all poses shall be placed in same spot and same size").
    if set.len() < 2 || !set.iter().filter(|id| **id != main).all(|id| is_cast_pose(&name_of(scene, *id), &cast_poses)) {
        return false;
    }
    !crate::cast_combine::normalise_poses(scene, main).is_empty()
}

/// Whether `name` is one of `cast_poses`, under its own name or the one an
/// import gave it when that was taken (` 1`, ` 2`…).
fn is_cast_pose(name: &str, cast_poses: &[String]) -> bool {
    cast_poses.iter().any(|p| p == name) || cast_poses.iter().any(|p| p == crate::cast_combine::without_copy_number(name))
}

/// Whether the poses linked to the film's symbol `name` all come from `cast`
/// (so the Cast can be followed without dropping a pose linked by hand).
pub fn linked_from_cast(scene: &Scene, cast: &Scene, name: &str) -> bool {
    let Some(main) = scene.library().find_by_name(name).map(|s| s.id) else {
        return false;
    };
    let cast_poses = pose_names(cast);
    let set = scene.library().symbol_set(main);
    set.len() >= 2 && set.iter().filter(|id| **id != main).all(|id| is_cast_pose(&name_of(scene, *id), &cast_poses))
}

/// The parts a pose draws: the names of the symbols on its layers, less the
/// copy number a duplicate is given (`armFrontRight 5` is `armFrontRight`).
pub fn part_names(scene: &Scene, id: SymbolId) -> std::collections::BTreeSet<String> {
    let library = scene.library();
    let Some(symbol) = library.get(id) else {
        return Default::default();
    };
    symbol
        .layers
        .iter()
        .flat_map(|l| l.all_objects())
        .filter_map(|o| library.get(o.instance()?.symbol))
        .map(|s| crate::cast_combine::without_copy_number(&s.name).to_string())
        .collect()
}

/// A Cast character by what its poses draw, to recognise the film's own copy
/// of it under another name.
#[derive(Debug, Clone)]
pub struct CastLook {
    pub asset: Asset,
    /// The main pose's full name.
    pub main: String,
    /// Every pose (main first): its full name and [`part_names`].
    pub poses: Vec<(String, std::collections::BTreeSet<String>)>,
}

/// `cast`'s look, or `None` when it has no poses to offer.
pub fn cast_look(asset: &Asset, cast: &Scene) -> Option<CastLook> {
    let main = main_symbol(cast)?;
    let poses: Vec<_> = cast.library().symbol_set(main).into_iter().map(|id| (name_of(cast, id), part_names(cast, id))).collect();
    (poses.len() >= 2).then(|| CastLook { asset: asset.clone(), main: name_of(cast, main), poses })
}

/// The fewest parts two poses share to be taken for the same character.
const SAME_PARTS: usize = 3;
/// How much of the parts they share (of all the parts either draws).
const SAME_SHARE: f64 = 0.6;

/// **Which Cast pose the film's symbol `shown` is a copy of**, and how sure
/// (0..=1): its name (less a copy number) is the character's or a pose's, or
/// it draws the same parts as a pose (user 2026-11-24: `shirtFront 3`, the
/// film's Deepak, draws `armFrontRight 5`, `rajuFaceFront 4`… — the parts of
/// `Cast/DeepakFront`'s front pose — and right-click ▸ Pose showed nothing).
pub fn match_cast_pose(scene: &Scene, shown: SymbolId, look: &CastLook) -> Option<(String, f64)> {
    let name = scene.library().get(shown)?.name.clone();
    let base = crate::cast_combine::without_copy_number(&name);
    if base == look.asset.name || base == look.main {
        return Some((look.main.clone(), 1.0));
    }
    if let Some((pose, _)) = look.poses.iter().find(|(p, _)| p == base) {
        return Some((pose.clone(), 1.0));
    }
    let parts = part_names(scene, shown);
    look.poses
        .iter()
        .filter_map(|(pose, theirs)| {
            let common = parts.intersection(theirs).count();
            let share = common as f64 / parts.union(theirs).count().max(1) as f64;
            (common >= SAME_PARTS && share >= SAME_SHARE).then(|| (pose.clone(), share))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

/// The Cast character the film's symbol `shown` is a copy of, and the pose it
/// stands for: the surest of [`match_cast_pose`].
pub fn cast_match<'a>(scene: &Scene, shown: SymbolId, looks: &'a [CastLook]) -> Option<(&'a CastLook, String)> {
    looks
        .iter()
        .filter_map(|look| match_cast_pose(scene, shown, look).map(|(pose, score)| (look, pose, score)))
        .max_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(look, pose, _)| (look, pose))
}

fn sync_character(scene: &mut Scene, cast: &Scene, folder: &str, name: &str, renamed: Option<(&str, &str)>, linking: bool) -> bool {
    sync_character_as(scene, cast, folder, name, renamed, linking, StandsFor::Main)
}

fn sync_character_as(
    scene: &mut Scene,
    cast: &Scene,
    folder: &str,
    name: &str,
    renamed: Option<(&str, &str)>,
    linking: bool,
    stands_for: StandsFor<'_>,
) -> bool {
    let placed = linking || is_placed(scene, folder, name);
    let Some(main) = scene.library().find_by_name(name).map(|s| s.id) else {
        return false;
    };
    // A symbol that only shares the name, in a shot that never cast this
    // character, is left alone.
    if !placed && scene.library().symbol_set(main).is_empty() {
        return false;
    }
    let mut changed = false;

    if let Some((old, new)) = renamed {
        changed |= rename_placed_pose(scene, folder, name, old, new);
    }

    // The Cast's poses, main first.
    let Some(cast_main) = main_symbol(cast).or_else(|| cast.library().find_by_name(name).map(|s| s.id)) else {
        return changed;
    };
    let wanted: Vec<SymbolId> = cast
        .library()
        .symbol_set(cast_main)
        .into_iter()
        .filter(|id| match stands_for {
            StandsFor::Main => *id != cast_main,
            StandsFor::Pose(pose) => name_of(cast, *id) != pose,
            StandsFor::Nothing => true,
        })
        .collect();
    let mut members: Vec<SymbolId> = Vec::new();
    for id in wanted {
        let pose_name = name_of(cast, id);
        // Linking a film's own copy: a pose it already has, under its name or
        // renamed on import (`DeepakFront deepakSide 1`), is kept; one another
        // copy of the character already holds is copied in afresh, so both
        // copies (`shirtFront 3` and `DeepakFront 2`) get every pose.
        let own = linking
            .then(|| {
                scene.library().get(main).and_then(|s| {
                    s.set.iter().copied().find(|m| {
                        let n = name_of(scene, *m);
                        n == pose_name || crate::cast_combine::without_copy_number(&n) == pose_name
                    })
                })
            })
            .flatten();
        let taken = |scene: &Scene, here: SymbolId| scene.library().iter().any(|s| s.id != main && (s.id == here && !s.set.is_empty() || s.set.contains(&here)));
        let found = own.or_else(|| scene.library().find_by_name(&pose_name).map(|s| s.id).filter(|here| !(linking && taken(scene, *here))));
        let here = match found {
            Some(here) => here,
            None => match scene.import_symbol(cast, id) {
                Some((here, _)) => {
                    changed = true;
                    here
                }
                None => continue,
            },
        };
        // Only a symbol that can be a member: not the character itself, not
        // the owner of a set, not in some other character's set.
        let free = here != main
            && scene.library().get(here).is_some_and(|s| s.set.is_empty())
            && !scene.library().iter().any(|s| s.id != main && s.set.contains(&here));
        if free && !members.contains(&here) {
            members.push(here);
        }
    }
    if scene.library().get(main).is_some_and(|s| s.set != members) {
        changed |= scene.library_mut().update(main, |s| s.set = members);
    }
    changed
}

/// **Rename one pose of the placed `<folder>/<name>`** from `old` to `new`
/// (full names), with the layers that show it. Refused when `new` is taken.
pub fn rename_placed_pose(scene: &mut Scene, folder: &str, name: &str, old: &str, new: &str) -> bool {
    if old == new || scene.library().find_by_name(new).is_some() {
        return false;
    }
    let Some(id) = scene.library().find_by_name(old).map(|s| s.id) else {
        return false;
    };
    let mut changed = scene.library_mut().update(id, |s| s.name = new.to_string());
    let (from, to) = (format!("{folder}/{name}|{old}"), format!("{folder}/{name}|{new}"));
    let relinked: Vec<LayerId> =
        scene.layers().iter().filter(|l| l.cast_source.as_deref() == Some(from.as_str())).map(|l| l.id).collect();
    for id in relinked {
        changed |= scene.update_layer(id, |l| l.cast_source = Some(to.clone()));
    }
    changed
}

/// The pose of `asset` tagged as `label` (`<Character> <label>`, any case),
/// if one is.
pub fn tagged_pose(library: &AssetLibrary, asset: &Asset, label: &str) -> Option<String> {
    let scene = library.load(asset).ok()?;
    let main = main_symbol(&scene)?;
    let full = format!("{} {label}", name_of(&scene, main));
    scene.library().symbol_set(main).into_iter().skip(1).map(|id| name_of(&scene, id)).find(|n| n.eq_ignore_ascii_case(&full))
}

/// **Tag one of `asset`'s poses as `label`** (one of the Cast panel's six):
/// it is renamed `<Character> <label>`. A pose already tagged there is let go
/// as `<Character> <label> old` ([`untag_pose`]), its artwork kept. Returns
/// the full name and the renames to make, in order, in a shot holding the
/// character.
pub fn tag_pose(library: &mut AssetLibrary, asset: &Asset, label: &str, pose: &str, stamp: &str) -> Result<(String, Vec<(String, String)>), String> {
    let mut scene = library.load(asset).map_err(|e| format!("could not read {}: {e}", asset.name))?;
    let main = main_symbol(&scene).ok_or_else(|| format!("{} has only one pose", asset.name))?;
    let full = format!("{} {}", name_of(&scene, main), label.trim());
    let set = scene.library().symbol_set(main);
    let id = set
        .iter()
        .copied()
        .find(|id| name_of(&scene, *id) == pose)
        .ok_or_else(|| format!("{} has no pose called {pose}", asset.name))?;
    if id == main {
        return Err(format!("{pose} is {}'s main pose, its Front", asset.name));
    }
    if pose == full {
        return Ok((full, Vec::new()));
    }
    // The pose in the slot is let go under a name that says what it was —
    // never the tagged pose's old name, which describes other artwork.
    let mut renames = Vec::new();
    if let Some(other) = set.iter().copied().find(|other| *other != id && name_of(&scene, *other).eq_ignore_ascii_case(&full)) {
        let (taken, old) = (name_of(&scene, other), scene.library().unique_name(&format!("{full} old")));
        scene.library_mut().update(other, |s| s.name = old.clone());
        renames.push((taken, old));
    }
    scene.library_mut().update(id, |s| s.name = full.clone());
    renames.push((pose.to_string(), full.clone()));
    write_back(library, asset, &scene, stamp, "tag_pose")?;
    Ok((full, renames))
}

/// How an extra pose tag is kept on the main symbol's `tags`.
const EXTRA_TAG: &str = "pose-tag:";

/// **The extra pose tags** the user gave `scene`'s character beyond the six
/// (user 2026-11-17: "add extra poses to the cast and tag them") — `Sit`,
/// `Run`, `Angry`... — in the order they were added. Kept on the main symbol.
pub fn extra_tags(scene: &Scene) -> Vec<String> {
    let Some(main) = main_symbol(scene) else {
        return Vec::new();
    };
    scene
        .library()
        .get(main)
        .map(|s| s.tags.iter().filter_map(|t| t.strip_prefix(EXTRA_TAG).map(str::to_string)).collect())
        .unwrap_or_default()
}

/// **Add an extra pose tag** `label` to `asset`'s character. Refused when it
/// is empty, one of the six, or already there.
pub fn add_extra_tag(library: &mut AssetLibrary, asset: &Asset, label: &str, six: &[&str], stamp: &str) -> Result<String, String> {
    let label = label.trim().to_string();
    if label.is_empty() {
        return Err("the tag needs a name".into());
    }
    if six.iter().any(|s| s.eq_ignore_ascii_case(&label)) {
        return Err(format!("{label} is already one of the six poses"));
    }
    let mut scene = library.load(asset).map_err(|e| format!("could not read {}: {e}", asset.name))?;
    let main = main_symbol(&scene).ok_or_else(|| format!("give {} a second pose first (Add Pose\u{2026})", asset.name))?;
    if extra_tags(&scene).iter().any(|t| t.eq_ignore_ascii_case(&label)) {
        return Err(format!("{} already has a {label} tag", asset.name));
    }
    scene.library_mut().update(main, |s| s.tags.push(format!("{EXTRA_TAG}{label}")));
    write_back(library, asset, &scene, stamp, "tag")?;
    Ok(label)
}

/// **Take an extra pose tag away**: the slot goes; a pose tagged there keeps
/// its name and stays one of the character's poses.
pub fn remove_extra_tag(library: &mut AssetLibrary, asset: &Asset, label: &str, stamp: &str) -> Result<(), String> {
    let mut scene = library.load(asset).map_err(|e| format!("could not read {}: {e}", asset.name))?;
    let main = main_symbol(&scene).ok_or_else(|| format!("{} has no extra tags", asset.name))?;
    let tag = format!("{EXTRA_TAG}{label}");
    if !scene.library().get(main).is_some_and(|s| s.tags.contains(&tag)) {
        return Err(format!("{} has no {label} tag", asset.name));
    }
    scene.library_mut().update(main, |s| s.tags.retain(|t| *t != tag));
    write_back(library, asset, &scene, stamp, "untag")?;
    Ok(())
}

/// **Let go of the pose tagged as `label`**, keeping it: it is renamed
/// `<Character> <label> old`. Returns `(was, now)`, or `None` when nothing is
/// tagged there.
pub fn untag_pose(library: &mut AssetLibrary, asset: &Asset, label: &str, stamp: &str) -> Result<Option<(String, String)>, String> {
    let Some(was) = tagged_pose(library, asset, label) else {
        return Ok(None);
    };
    let mut scene = library.load(asset).map_err(|e| format!("could not read {}: {e}", asset.name))?;
    let id = scene.library().find_by_name(&was).map(|s| s.id).ok_or_else(|| format!("{} has no pose called {was}", asset.name))?;
    let now = scene.library().unique_name(&format!("{was} old"));
    scene.library_mut().update(id, |s| s.name = now.clone());
    write_back(library, asset, &scene, stamp, "untag_pose")?;
    Ok(Some((was, now)))
}

/// **Rename a character everywhere `scene` keeps its name**: the main symbol
/// named `old` and every pose of it named `<old> <pose>`, a character folder
/// named after it, and the `<folder>/<old>` Cast links of that folder and its
/// lifted layers (`<folder>/<old>|<pose symbol>`). Used on the Cast file and on
/// the open document alike, so a character placed before the rename still
/// finds its poses and its Cast file after it. Whether anything changed.
pub fn rename_character_in(scene: &mut Scene, folder: &str, old: &str, new: &str) -> bool {
    let renamed = |name: &str| -> Option<String> {
        if name == old {
            Some(new.to_string())
        } else {
            name.strip_prefix(old).filter(|rest| rest.starts_with(' ')).map(|rest| format!("{new}{rest}"))
        }
    };
    let mut changed = false;
    // Only the set of the symbol named `old`: another symbol that merely starts
    // with the same words ("Character 22") is not this character.
    if let Some(main) = scene.library().find_by_name(old).map(|s| s.id) {
        for id in scene.library().symbol_set(main) {
            if let Some(to) = scene.library().get(id).and_then(|s| renamed(&s.name)) {
                changed |= scene.library_mut().update(id, |s| s.name = to);
            }
        }
    }
    let link = format!("{folder}/{old}");
    let relink = |source: &str| -> Option<String> {
        if source == link {
            Some(format!("{folder}/{new}"))
        } else {
            let pose = source.strip_prefix(&link)?.strip_prefix('|')?;
            Some(format!("{folder}/{new}|{}", renamed(pose).unwrap_or_else(|| pose.to_string())))
        }
    };
    let linked: Vec<(LayerId, String, bool)> = scene
        .layers()
        .iter()
        .filter_map(|l| {
            let source = relink(l.cast_source.as_deref()?)?;
            Some((l.id, source, l.name == old && l.kind == buzz_scene::LayerKind::Folder))
        })
        .collect();
    for (id, source, is_folder) in linked {
        changed |= scene.update_layer(id, |l| {
            l.cast_source = Some(source);
            if is_folder {
                l.name = new.to_string();
            }
        });
    }
    changed
}

/// **Rename a Cast character** to `name`: the file, and the name inside it
/// (see [`rename_character_in`]), backup first. Refused when another character
/// already has that name — a rename never overwrites one. The new name.
pub fn rename_character(library: &mut AssetLibrary, asset: &Asset, name: &str, stamp: &str) -> Result<String, String> {
    if name.trim().is_empty() {
        return Err("the character needs a name".into());
    }
    let new = buzz_doc::assets::sanitise(name);
    if new == asset.name {
        return Ok(new);
    }
    let target = asset.path.with_file_name(format!("{new}.{}", buzz_doc::format::EXTENSION));
    // A change of case only is this character's own file on a Mac's disk.
    if target.exists() && !new.eq_ignore_ascii_case(&asset.name) {
        return Err(format!("there is already a character called {new}"));
    }
    let root = root_of(library)?;
    let mut scene = library.load(asset).map_err(|e| format!("could not read {}: {e}", asset.name))?;
    rename_character_in(&mut scene, &asset.folder, &asset.name, &new);
    backup_asset(&root, asset, stamp, "rename")?;
    // Written in place, then moved: a move also carries a change of case.
    buzz_doc::format::save(&scene, &asset.path).map_err(|e| format!("could not save {}: {e}", asset.name))?;
    std::fs::rename(&asset.path, &target).map_err(|e| format!("could not rename {}: {e}", asset.name))?;
    library.rescan();
    Ok(new)
}

/// **A rig from a picture** through the cast build's picture route (judge the
/// pose, trace the parts, rig by layers), in a scratch folder.
pub fn rig_from_picture(picture: &Path, scratch: &Path, say: &mut dyn FnMut(&str)) -> Result<Scene, String> {
    let input = scratch.join("in");
    std::fs::create_dir_all(&input).map_err(|e| e.to_string())?;
    std::fs::copy(picture, input.join("Pose picture.png")).map_err(|e| format!("could not read {}: {e}", picture.display()))?;
    let lib_dir = scratch.join("assets");
    std::fs::create_dir_all(&lib_dir).map_err(|e| e.to_string())?;
    let library = AssetLibrary::at(&lib_dir);
    let request = crate::cast_build::CastRequest {
        characters_dir: Some(input),
        wanted: Vec::new(),
        style: crate::backdrop::Style::default(),
        replace: true,
        comfy: None,
        out: scratch.join("out"),
    };
    let report = crate::cast_build::build_cast(&library, &request, say);
    let Some((_, rig, _)) = report.built.first() else {
        let why = report.skipped.first().map(|(_, l)| l.clone()).unwrap_or_else(|| "nothing was built".into());
        return Err(format!("the picture could not be rigged: {why}"));
    };
    let library = AssetLibrary::at(&lib_dir);
    let asset = library.assets().iter().find(|a| a.name == *rig).cloned().ok_or("the built rig is not in the scratch library")?;
    library.load(&asset).map_err(|e| format!("could not read the built rig: {e}"))
}

/// **A rig from one FLA symbol**, the cast FLA importer's way (cut to one frame, layer-rigged).
pub fn rig_from_fla(fla: &Path, symbol: &str) -> Result<Scene, String> {
    let imported = crate::import::read(fla)?;
    let id = imported
        .scene
        .library()
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case(symbol.trim()))
        .map(|s| (s.id, s.name.clone(), s.layers.iter().count()))
        .ok_or_else(|| format!("no symbol called {symbol} in {}", fla.display()))?;
    let piece = crate::cast_fla::Piece {
        symbol: id.0,
        name: id.1,
        view: crate::cast_fla::View::Front,
        walk: false,
        layers: id.2,
    };
    let (scene, _) = crate::cast_fla::build_scene(&imported.scene, &piece, symbol.trim(), true, false)?;
    Ok(scene)
}

/// **Add to Cast carries the set** (e3): `Scene::extract` of the selection, plus
/// every member of the set of each symbol it holds (with what they use), so a
/// character with poses keeps them.
pub fn extract_with_sets(scene: &Scene, frame: u32, ids: &[ObjectId]) -> Scene {
    let mut out = scene.extract(frame, ids);
    for _ in 0..8 {
        let missing: Vec<SymbolId> = out
            .library()
            .iter()
            .flat_map(|s| s.set.iter().copied())
            .filter(|m| out.library().get(*m).is_none())
            .collect();
        if missing.is_empty() {
            break;
        }
        for m in missing {
            if let Some(held) = scene.extract_symbol(m) {
                for s in held.library().iter() {
                    if out.library().get(s.id).is_none() {
                        out.library_mut().insert((**s).clone());
                    }
                }
            }
        }
    }
    out
}

/// **Save changes to <name>** (e2): the layers of `doc` that came from the Cast
/// asset `key` (`Cast/<Series>/<Name>`) are written back over that asset, with
/// their symbols (a set travels with its owner). Returns how many layers were saved.
pub fn save_changes(library: &mut AssetLibrary, doc: &Scene, asset: &Asset, stamp: &str) -> Result<usize, String> {
    let key = format!("{}/{}", asset.folder, asset.name);
    let layers: Vec<LayerId> = doc
        .stage_layers()
        .iter()
        .filter(|l| l.cast_source.as_deref() == Some(key.as_str()))
        .map(|l| l.id)
        .collect();
    if layers.is_empty() {
        return Err(format!("nothing on the stage came from {}", asset.name));
    }
    let mut scene = crate::asset_index::layers_scene(doc, &layers);
    for id in &layers {
        scene.update_layer(*id, |l| l.cast_source = None);
    }
    write_back(library, asset, &scene, stamp, "save")?;
    Ok(layers.len())
}

/// Every layer filed (at any depth) under `folder`, front first.
fn filed_under(scene: &Scene, folder: LayerId) -> Vec<LayerId> {
    let layers = scene.stage_layers();
    let under = |mut id: LayerId| {
        for _ in 0..64 {
            match layers.get(id).and_then(|l| l.parent) {
                Some(p) if p == folder => return true,
                Some(p) => id = p,
                None => return false,
            }
        }
        false
    };
    layers.iter().map(|l| l.id).filter(|id| under(*id)).collect()
}

/// **A lifted Cast character as a combined Cast asset, everything as it is in
/// the shot**: the pose showing takes the layers under `folder` — their
/// artwork, keys and parenting — moved back to start on frame 1 if the shot
/// cast it later; every other pose and every symbol they use comes from the
/// document. The shot's master-audio guides are left out (each shot gets its
/// own slice), as is the stage's link to the asset. `main_name` renames the
/// main symbol back if the document had to call it something else.
pub fn lifted_character_scene(doc: &Scene, folder: LayerId, main_name: &str) -> Result<Scene, String> {
    let children = filed_under(doc, folder);
    let pose_name = children
        .iter()
        .find_map(|id| doc.stage_layers().get(*id)?.cast_source.as_deref()?.split_once('|').map(|(_, p)| p.to_string()))
        .ok_or("the character's layers do not say which pose they are")?;
    let pose = doc.library().find_by_name(&pose_name).map(|s| s.id).ok_or_else(|| format!("no symbol called {pose_name}"))?;
    let main = doc.library().symbol_set(pose).first().copied().unwrap_or(pose);

    // Where the shot cast it: the first frame any of its layers draws on.
    let lead = children
        .iter()
        .filter_map(|id| doc.stage_layers().get(*id))
        .filter_map(|l| l.frames.keyframes().iter().find(|k| !k.objects.is_empty()).map(|k| k.start))
        .min()
        .unwrap_or(0);
    let mut stack = buzz_scene::LayerStack::new();
    for id in &children {
        let Some(layer) = doc.stage_layers().get(*id) else { continue };
        if layer.audio_guide {
            continue;
        }
        let mut layer = (**layer).clone();
        if layer.parent == Some(folder) {
            layer.parent = None;
        }
        layer.cast_source = None;
        layer.frames.advance(lead);
        stack.insert(stack.len(), layer);
    }
    // **Never an empty pose.** A character whose artwork is all gone in the
    // shot — every frame blank after pose switches, or its parts cleared — has
    // nothing to give its Cast file, and writing that back on ⌘S replaced the
    // pose with an empty layer: the character then could not be cast at all
    // ("has nothing to draw"). Refused, so the print is "unprintable" and the
    // Cast file is never touched.
    if !stack.iter().any(|l| l.frames.keyframes().iter().any(|k| !k.objects.is_empty())) {
        return Err(format!("the character has nothing left to draw in the shot, so {pose_name} in the Cast is left as it was"));
    }

    let mut out = doc.clone();
    out.edit_document();
    for id in out.stage_layers().iter().map(|l| l.id).collect::<Vec<_>>() {
        out.remove_layer(id);
    }
    out.library_mut().update(pose, |s| s.layers = stack);
    let ids: Vec<SymbolId> = out.library().iter().map(|s| s.id).collect();
    for id in ids {
        if out.library().get(id).is_some_and(|s| s.layers.iter().any(|l| l.audio_guide)) {
            out.library_mut().update(id, |s| {
                let mut kept = buzz_scene::LayerStack::new();
                for l in s.layers.iter().filter(|l| !l.audio_guide) {
                    kept.insert(kept.len(), (**l).clone());
                }
                s.layers = kept;
            });
        }
    }
    if !main_name.is_empty() && out.library().get(main).is_some_and(|s| s.name != main_name) {
        out.library_mut().update(main, |s| s.name = main_name.to_string());
    }
    let layer = out.add_stage_layer("Asset", buzz_scene::LayerKind::Normal);
    let id = out.next_object_id();
    out.add_object(layer, buzz_scene::Object::instance_of(id, main));
    crate::asset_index::prune_library(&mut out);
    Ok(out)
}

/// A fingerprint of what [`lifted_character_scene`] would write, to tell
/// whether a shot changed the character since it was opened or cast.
pub fn lifted_character_print(doc: &Scene, folder: LayerId, main_name: &str) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let mut scene = lifted_character_scene(doc, folder, main_name).ok()?;
    // How long the layers run is left out: Equal Layer Lengths stretches every
    // layer as the shot grows, and a shot that only got longer has not changed
    // the character.
    let ids: Vec<SymbolId> = scene.library().iter().map(|s| s.id).collect();
    for id in ids {
        scene.library_mut().update(id, |s| {
            let mut stack = buzz_scene::LayerStack::new();
            for l in s.layers.iter() {
                let mut l = (**l).clone();
                l.frames = buzz_scene::LayerTimeline::from_parts(l.frames.keyframes().to_vec(), 0);
                stack.insert(stack.len(), l);
            }
            s.layers = stack;
        });
    }
    // The symbols alone, in id order: the stage holding the main instance,
    // and the file's id counter, move with every unrelated edit to the shot.
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut symbols: Vec<_> = scene.library().iter().collect();
    symbols.sort_by_key(|s| s.id);
    for symbol in symbols {
        format!("{symbol:?}").hash(&mut hasher);
    }
    Some(hasher.finish())
}

/// **Write a lifted character back over its Cast asset** (backup first).
pub fn save_lifted_character(library: &mut AssetLibrary, doc: &Scene, folder: LayerId, asset: &Asset, stamp: &str) -> Result<(), String> {
    let main_name = library
        .load(asset)
        .ok()
        .and_then(|s| main_symbol(&s).map(|m| name_of(&s, m)))
        .unwrap_or_default();
    let scene = lifted_character_scene(doc, folder, &main_name)?;
    write_back(library, asset, &scene, stamp, "shot")?;
    Ok(())
}

/// The Cast asset the stage selection was placed from (its layer's `cast_source`).
pub fn source_of(doc: &Scene, library: &AssetLibrary, selected: Option<ObjectId>) -> Option<Asset> {
    let (layer, _) = doc.find_object(selected?)?;
    let l = doc.layers().get(layer)?;
    let key = l.cast_source.as_deref().filter(|k| !k.contains('|'))?;
    // A lifted (produced) character is edited through its pose symbols, not saved back.
    if l.kind == buzz_scene::LayerKind::Folder {
        return None;
    }
    library.assets().iter().find(|a| format!("{}/{}", a.folder, a.name) == key).cloned()
}

/// The symbols a character is made of: its main symbol, every pose in its
/// set, and whatever their artwork nests, to any depth.
fn character_symbols(scene: &Scene, main: SymbolId) -> std::collections::BTreeSet<SymbolId> {
    let mut out = std::collections::BTreeSet::new();
    for id in std::iter::once(main).chain(scene.library().symbol_set(main)) {
        out.extend(scene.symbol_closure(id));
    }
    out
}

/// `text` with every `SymbolId(n)` written as that symbol's name and every
/// other `…Id(n)` as `_`: ids differ between a Cast file and a film's copy of
/// the same drawing, names do not.
fn without_ids(scene: &Scene, text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("Id(") {
        let ident_start = rest[..at].rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_').map_or(0, |i| i + 1);
        let digits = rest[at + 3..].chars().take_while(char::is_ascii_digit).count();
        let closes = rest[at + 3 + digits..].starts_with(')');
        if digits == 0 || !closes {
            out.push_str(&rest[..at + 3]);
            rest = &rest[at + 3..];
            continue;
        }
        out.push_str(&rest[..ident_start]);
        let ident = &rest[ident_start..at];
        if ident == "SymbolId" {
            let id = SymbolId(rest[at + 3..at + 3 + digits].parse().unwrap_or(0));
            out.push_str(&format!("S<{}>", name_of(scene, id)));
        } else {
            out.push('_');
        }
        rest = &rest[at + 4 + digits..];
    }
    out.push_str(rest);
    out
}

/// **A fingerprint of a character as it is drawn**: every symbol it is made
/// of, by name, ids left out — so a film's copy and its Cast file print the
/// same when they draw the same, and a copy edited in a film prints
/// differently from the one it was given. Master-audio guides are left out
/// (each film has its own).
pub fn character_print(scene: &Scene, main: SymbolId) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut symbols: Vec<buzz_scene::Symbol> = character_symbols(scene, main)
        .into_iter()
        .filter_map(|id| scene.library().get(id).map(|s| (**s).clone()))
        .collect();
    symbols.sort_by(|a, b| a.name.cmp(&b.name));
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for mut symbol in symbols {
        let mut kept = buzz_scene::LayerStack::new();
        for l in symbol.layers.iter().filter(|l| !l.audio_guide) {
            kept.insert(kept.len(), (**l).clone());
        }
        symbol.layers = kept;
        symbol.folder = None;
        without_ids(scene, &format!("{symbol:?}")).hash(&mut hasher);
    }
    hasher.finish()
}

/// **Bring the copy of `<folder>/<name>` placed in `scene` up to date with its
/// Cast file `cast` — artwork and all** (the Cast panel's Update, user
/// 2026-11-17). [`sync_placed_character`] first, for the poses the Cast has
/// and their names; then every symbol of the character that the Cast also
/// has is redrawn as the Cast draws it, **keeping this film's symbol**: its
/// id, so the instances on every keyframe, the Pose menu and the set still
/// point at it, and the placements (where the character stands, its size,
/// its tint) are left as they are. Symbols the character no longer uses are
/// removed; a pose placed as one symbol is stood on the main pose's feet
/// again, as casting it did. Whether anything changed.
pub fn refresh_placed_character(scene: &mut Scene, cast: &Scene, folder: &str, name: &str) -> bool {
    let before = scene.clone();
    let changed = sync_placed_character(scene, cast, folder, name, None);
    // Only the symbol that owns the character's poses is redrawn: an
    // unrelated `Raju` of the film's own (the cast one then came in as
    // `Raju 2`) is never touched.
    let Some(main) = scene.library().find_by_name(name).filter(|s| !s.set.is_empty()).map(|s| s.id) else {
        return changed;
    };
    let Some(cast_main) = main_symbol(cast).or_else(|| cast.library().find_by_name(name).map(|s| s.id)) else {
        return changed;
    };
    let lifted = scene
        .stage_layers()
        .iter()
        .any(|l| l.kind == buzz_scene::LayerKind::Folder && l.cast_source.as_deref() == Some(format!("{folder}/{name}").as_str()));
    // A film already drawing what the Cast draws — once stood on its feet as
    // casting it did — has nothing to take.
    let mut stood = cast.clone();
    if !lifted {
        crate::cast_combine::normalise_poses(&mut stood, cast_main);
    }
    if character_print(scene, main) == character_print(&stood, cast_main) {
        return changed;
    }

    let mut ours: std::collections::BTreeSet<SymbolId> = character_symbols(scene, main);
    // Parts new to this film's copy, by the Cast's name, so a later pose that
    // uses one too shares it.
    let mut fresh: std::collections::HashMap<String, SymbolId> = std::collections::HashMap::new();
    for cast_id in std::iter::once(cast_main).chain(cast.library().symbol_set(cast_main)) {
        let pose = name_of(cast, cast_id);
        if !scene.library().find_by_name(&pose).is_some_and(|s| ours.contains(&s.id)) {
            continue;
        }
        let had: std::collections::HashSet<SymbolId> = scene.library().iter().map(|s| s.id).collect();
        let Some((_, report)) = scene.import_symbol(cast, cast_id) else { continue };
        // Each symbol that came in, matched to this film's own of that name.
        let mut pairs: Vec<(SymbolId, SymbolId)> = Vec::new();
        let arrived: Vec<SymbolId> = scene.library().iter().map(|s| s.id).filter(|id| !had.contains(id)).collect();
        for copy in arrived {
            let given = name_of(scene, copy);
            let asked = report.renamed.iter().find(|(_, g)| *g == given).map_or(given.clone(), |(a, _)| a.clone());
            let here = fresh
                .get(&asked)
                .copied()
                .or_else(|| scene.library().iter().find(|s| s.name == asked && ours.contains(&s.id)).map(|s| s.id));
            match here {
                Some(here) => pairs.push((copy, here)),
                // New to this film's copy (a part the Cast added): kept.
                None => {
                    ours.insert(copy);
                    fresh.insert(asked, copy);
                }
            }
        }
        for (copy, here) in &pairs {
            let Some(drawn) = scene.library().get(*copy).map(|s| (**s).clone()) else { continue };
            scene.library_mut().update(*here, |s| {
                s.kind = drawn.kind.clone();
                s.layers = drawn.layers.clone();
                s.registration = drawn.registration;
                // A mouth's visemes set in this film stay, unless the Cast
                // has its own (user 2026-11-29: they "reset"): a Cast mouth
                // never set carries none, and taking its tags wiped them.
                let ours: Vec<String> = s.tags.iter().filter(|t| buzz_act::face::is_viseme_tag(t)).cloned().collect();
                s.tags = drawn.tags.clone();
                if !s.tags.iter().any(|t| buzz_act::face::is_viseme_tag(t)) {
                    s.tags.extend(ours);
                }
            });
        }
        for (copy, here) in &pairs {
            scene.swap_symbol(*copy, *here);
        }
        for (copy, _) in &pairs {
            scene.library_mut().remove(*copy);
        }
    }

    // What the character drew with before and no longer does goes, unless
    // something else in the film still uses it.
    let now = character_symbols(scene, main);
    let candidates: std::collections::BTreeSet<SymbolId> = ours.difference(&now).copied().collect();
    if !candidates.is_empty() {
        let mut alive = crate::asset_index::used_symbols(scene);
        for s in scene.library().iter().filter(|s| !candidates.contains(&s.id)) {
            alive.extend(scene.symbol_closure(s.id));
        }
        for id in candidates.into_iter().filter(|id| !alive.contains(id)) {
            scene.library_mut().remove(id);
        }
    }

    // Placed as one symbol, its poses stand where the main pose does.
    if !lifted {
        crate::cast_combine::normalise_poses(scene, main);
    }

    if !changed && character_print(scene, main) == character_print(&before, main) {
        *scene = before;
        return false;
    }
    true
}

/// **A character placed as one symbol, as a Cast asset**: the film's main
/// symbol `main` and its poses, everything as the film draws them, on one
/// stage layer named `layer` — a fresh instance, so where the film moved or
/// scaled it is not written into the Cast. Master-audio guides are left out.
pub fn placed_character_scene(doc: &Scene, main: SymbolId, layer: &str) -> Result<Scene, String> {
    let mut out = crate::asset_index::symbol_scene(doc, main, layer).ok_or("the character's symbol is gone")?;
    let ids: Vec<SymbolId> = out.library().iter().map(|s| s.id).collect();
    for id in ids {
        if out.library().get(id).is_some_and(|s| s.layers.iter().any(|l| l.audio_guide)) {
            out.library_mut().update(id, |s| {
                let mut kept = buzz_scene::LayerStack::new();
                for l in s.layers.iter().filter(|l| !l.audio_guide) {
                    kept.insert(kept.len(), (**l).clone());
                }
                s.layers = kept;
            });
        }
    }
    if out.library().symbol_set(main).is_empty() && main_symbol(&out).is_none() {
        return Err("the character has no poses".into());
    }
    Ok(out)
}

/// **Write the copy of `asset` placed in `doc` as one symbol back over its
/// Cast file** (backup first). The symbol is found by the Cast's main name.
pub fn save_placed_character(library: &mut AssetLibrary, doc: &Scene, asset: &Asset, stamp: &str) -> Result<(), String> {
    let cast = library.load(asset).map_err(|e| format!("could not read {}: {e}", asset.name))?;
    let main_name = main_symbol(&cast).map(|m| name_of(&cast, m)).unwrap_or_else(|| asset.name.clone());
    let main = doc
        .library()
        .find_by_name(&main_name)
        .map(|s| s.id)
        .ok_or_else(|| format!("{} is not in this film", asset.name))?;
    let layer = cast.stage_layers().iter().next().map(|l| l.name.clone()).unwrap_or_else(|| asset.name.clone());
    let mut scene = placed_character_scene(doc, main, &layer)?;
    // The Cast's pose tags are the Cast's: a film cast before a tag was added
    // does not take it away.
    let cast_tags: Vec<String> = cast.library().get(main_symbol(&cast).unwrap_or(main)).map(|s| s.tags.clone()).unwrap_or_default();
    if let Some(here) = scene.library().find_by_name(&main_name).map(|s| s.id) {
        scene.library_mut().update(here, |s| {
            for tag in cast_tags.iter().filter(|t| t.starts_with(EXTRA_TAG)) {
                if !s.tags.contains(tag) {
                    s.tags.push(tag.clone());
                }
            }
        });
    }
    write_back(library, asset, &scene, stamp, "update")?;
    Ok(())
}

/// **Duplicate a character** in the Cast: a copy of its file beside it,
/// `<Name> copy` (or `<Name> copy 2`...), its main symbol and poses renamed
/// to match, ready to be renamed and changed on its own. Returns the copy.
pub fn duplicate_character(library: &mut AssetLibrary, asset: &Asset) -> Result<Asset, String> {
    let taken = |name: &str| {
        library.assets().iter().any(|a| a.folder == asset.folder && a.name.eq_ignore_ascii_case(name))
            || asset.path.with_file_name(format!("{name}.{}", buzz_doc::format::EXTENSION)).exists()
    };
    let base = format!("{} copy", asset.name);
    let new = std::iter::once(base.clone()).chain((2..).map(|n| format!("{base} {n}"))).find(|n| !taken(n)).unwrap_or(base);
    let mut scene = library.load(asset).map_err(|e| format!("could not read {}: {e}", asset.name))?;
    rename_character_in(&mut scene, &asset.folder, &asset.name, &new);
    library.save(&new, &asset.folder, &scene).map_err(|e| format!("could not save {new}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Shape as _;
    use buzz_scene::{LayerKind, SymbolKind};

    /// A Cast asset with one layer "Body" holding one shape.
    fn saved(library: &mut AssetLibrary, name: &str) -> Asset {
        let mut scene = Scene::default();
        let layer = scene.add_stage_layer("Body", LayerKind::Normal);
        scene.add_shape(layer, buzz_scene::ShapeData::filled(kurbo::Rect::new(0.0, 0.0, 10.0, 30.0).to_path(1e-9), peniko::Color::WHITE));
        library.save(name, "Cast/Series", &scene).expect("saved")
    }

    /// e1 (library-symbol source): a single-pose character gets a pose from a
    /// symbol of the open document; the asset becomes a combined character whose
    /// set names it `<Character> <label>`; the old file is backed up; rename and
    /// remove work and the main pose cannot be removed.
    #[test]
    fn add_rename_and_remove_a_pose_from_a_library_symbol() {
        let dir = tempfile::tempdir().expect("temp asset folder");
        let mut library = AssetLibrary::at(dir.path());
        let asset = saved(&mut library, "Raju");

        let mut doc = Scene::default();
        let sitting = doc.add_symbol("Sitting rig", SymbolKind::Graphic, None);
        let first = doc.library().get(sitting).unwrap().layers.iter().next().unwrap().id;
        doc.library_mut().update(sitting, |s| {
            s.layers.update(first, |l| {
                let id = buzz_scene::ObjectId(900);
                l.frames.set_objects(0, vec![std::sync::Arc::new(buzz_scene::Object::shape(id, buzz_scene::ShapeData::filled(kurbo::Rect::new(0.0, 0.0, 40.0, 20.0).to_path(1e-9), peniko::Color::BLACK)))]);
            });
        });

        let full = add_pose(&mut library, &asset, "Sitting", PoseInput::LibrarySymbol(&doc, "Sitting rig"), "2026-11-03_010101").expect("added");
        assert_eq!(full, "Raju Sitting");
        let scene = library.load(&library.assets().iter().find(|a| a.name == "Raju").cloned().unwrap()).unwrap();
        assert_eq!(pose_names(&scene), vec!["Raju".to_string(), "Raju Sitting".to_string()]);
        let backup = dir.path().join("_cast_backup").join("2026-11-03_010101_pose").join("Cast").join("Series").join("Raju.buzz");
        assert!(backup.exists(), "the old asset is backed up");

        let asset = library.assets().iter().find(|a| a.name == "Raju").cloned().unwrap();
        assert!(add_pose(&mut library, &asset, "Sitting", PoseInput::LibrarySymbol(&doc, "Sitting rig"), "2026-11-03_010102").is_err(), "no duplicate pose");
        assert_eq!(rename_pose(&mut library, &asset, "Raju Sitting", "Seated", "2026-11-03_010103").unwrap(), "Raju Seated");
        assert!(remove_pose(&mut library, &asset, "Raju", "2026-11-03_010104").is_err(), "the main pose stays");
        remove_pose(&mut library, &asset, "Raju Seated", "2026-11-03_010105").expect("removed");
        let scene = library.load(&library.assets().iter().find(|a| a.name == "Raju").cloned().unwrap()).unwrap();
        assert!(pose_names(&scene).is_empty(), "one pose left: no set");
        assert!(scene.library().iter().all(|s| s.name != "Raju Seated"), "its symbol went with it");
    }

    /// e2 + e3: a Cast character placed on the stage remembers its asset; after
    /// the user adds a pose to its set (Include...) "Save changes" writes it back
    /// over the asset, backup first, and the set comes with it; Add to Cast of a
    /// selection carries the set.
    #[test]
    fn a_cast_character_edited_in_a_shot_goes_back_to_its_cast() {
        let dir = tempfile::tempdir().expect("temp asset folder");
        let mut library = AssetLibrary::at(dir.path());
        let asset = saved(&mut library, "Raju");
        let mut doc = Scene::default();
        doc.add_symbol("Alt", SymbolKind::Graphic, None);
        add_pose(&mut library, &asset, "Alt", PoseInput::LibrarySymbol(&doc, "Alt"), "2026-11-03_030301").expect("added");
        let asset = library.assets().iter().find(|a| a.name == "Raju").cloned().unwrap();

        // Cast into a shot at frame 10, the way the Cast panel does.
        let mut shot = Scene::default();
        let (_, folder) = crate::episode::place_cast(&mut shot, &library, &asset).expect("cast");
        let folder = folder.expect("a combined character is lifted into a folder");
        let parts = filed_under(&shot, folder);
        assert!(!parts.is_empty());
        for id in &parts {
            shot.update_layer(*id, |l| l.frames.delay(10));
        }
        let before = lifted_character_print(&shot, folder, "Raju").expect("a print");
        assert_eq!(lifted_character_print(&shot, folder, "Raju"), Some(before), "the print is stable");

        for id in &parts {
            shot.update_layer(*id, |l| { let n = l.frames.length() + 50; l.frames.insert_frame(n - 1); });
        }
        assert_eq!(lifted_character_print(&shot, folder, "Raju"), Some(before), "a longer shot is not an edit");
        let elsewhere = shot.add_stage_layer("Background", buzz_scene::LayerKind::Normal);
        shot.add_shape(elsewhere, buzz_scene::ShapeData::filled(kurbo::Rect::new(0.0, 0.0, 5.0, 5.0).to_path(1e-9), peniko::Color::WHITE));
        assert_eq!(lifted_character_print(&shot, folder, "Raju"), Some(before), "drawing elsewhere is not an edit of the character");

        // The animator redraws a part in the shot.
        let body = parts[0];
        shot.add_shape_at(body, 10, buzz_scene::ShapeData::filled(kurbo::Rect::new(0.0, 0.0, 99.0, 9.0).to_path(1e-9), peniko::Color::BLACK));
        assert_ne!(lifted_character_print(&shot, folder, "Raju"), Some(before), "an edit changes the print");

        save_lifted_character(&mut library, &shot, folder, &asset, "2026-11-03_030302").expect("saved back");
        let asset = library.assets().iter().find(|a| a.name == "Raju").cloned().unwrap();
        let back = library.load(&asset).expect("reads");
        assert_eq!(pose_names(&back), vec!["Raju".to_string(), "Raju Alt".to_string()], "every pose kept");
        let main = main_symbol(&back).expect("still a combined character");
        let pose = back.library().get(main).expect("the main pose");
        let shapes_at_0: usize = pose.layers.iter().map(|l| l.objects_at(0).len()).sum();
        assert_eq!(shapes_at_0, 2, "the redrawn part is in the cast, from frame 1");
        assert!(pose.layers.iter().all(|l| l.cast_source.is_none() && l.parent.is_none_or(|p| p != folder)));
        assert!(dir.path().join(crate::cast_fresh::BACKUP_FOLDER).exists(), "the old file was kept");
    }

    /// **A pose saved in a shot goes back into the Cast** (user 2026-12-11:
    /// "the same change shall also reflect everywhere in the file and cast").
    /// A two-part character (an arm following the body) is cast into a shot;
    /// the arm is turned there and right-click ▸ Pose ▸ Save Changes to Pose
    /// saves it; the Cast's pose then holds the arm turned, backup first, and
    /// saving again with nothing new writes nothing.
    #[test]
    fn a_pose_saved_in_a_shot_goes_back_into_the_cast() {
        let dir = tempfile::tempdir().expect("temp asset folder");
        let mut library = AssetLibrary::at(dir.path());
        let mut drawn = Scene::default();
        let body = drawn.add_stage_layer("Body", LayerKind::Normal);
        drawn.add_shape(body, buzz_scene::ShapeData::filled(kurbo::Rect::new(0.0, 0.0, 10.0, 30.0).to_path(1e-9), peniko::Color::WHITE));
        let arm = drawn.add_stage_layer("Arm", LayerKind::Normal);
        drawn.add_shape(arm, buzz_scene::ShapeData::filled(kurbo::Rect::new(8.0, 5.0, 20.0, 9.0).to_path(1e-9), peniko::Color::WHITE));
        drawn.set_follows(arm, Some(body), 0);
        let asset = library.save("Raju", "Cast/Series", &drawn).expect("saved");
        let mut doc = Scene::default();
        doc.add_symbol("Alt", SymbolKind::Graphic, None);
        add_pose(&mut library, &asset, "Alt", PoseInput::LibrarySymbol(&doc, "Alt"), "2026-12-11_010101").expect("added");
        let asset = library.assets().iter().find(|a| a.name == "Raju").cloned().unwrap();

        let mut shot = Scene::default();
        let (_, folder) = crate::episode::place_cast(&mut shot, &library, &asset).expect("cast");
        let folder = folder.expect("lifted into a folder");
        let arm = filed_under(&shot, folder)
            .into_iter()
            .find(|l| shot.layers().get(*l).is_some_and(|l| l.name == "Arm"))
            .expect("the arm is on the stage");
        let turned = buzz_geom::Affine::rotate(0.5);
        shot.update_layer(arm, |l| {
            let moved = l.frames.objects_at(0).iter().map(|o| { let mut c = (**o).clone(); c.transform = turned; std::sync::Arc::new(c) }).collect();
            l.frames.set_objects(0, moved);
        });
        let saved = buzz_act::pose::save_pose(&mut shot, folder, 0).expect("saved in the shot");
        assert_eq!(saved.parts, 1, "{saved:?}");
        let master = shot.library().find_by_name(&saved.pose).expect("the pose").layers.clone();

        assert_eq!(save_pose_to_cast(&mut library, &asset, &saved.pose, &master, "2026-12-11_010102"), Ok(1));
        let asset = library.assets().iter().find(|a| a.name == "Raju").cloned().unwrap();
        let back = library.load(&asset).expect("reads");
        let main = main_symbol(&back).expect("still combined");
        let cast_arm = back.library().get(main).unwrap().layers.iter().find(|l| l.name == "Arm").expect("an arm").frames.objects_at(0)[0].transform;
        assert_eq!(cast_arm, turned, "the Cast's pose has the arm turned");
        assert!(dir.path().join(crate::cast_fresh::BACKUP_FOLDER).exists(), "the old file was kept");
        assert_eq!(save_pose_to_cast(&mut library, &asset, &saved.pose, &master, "2026-12-11_010103"), Ok(0), "nothing new: nothing written");
    }

    /// **A shot follows the Cast.** Poses added, renamed and removed in the
    /// Cast panel after the character was placed reach the shot's Pose menu,
    /// in the Cast's order and under the Cast's names.
    #[test]
    fn a_placed_character_follows_its_cast_poses() {
        let dir = tempfile::tempdir().expect("temp asset folder");
        let mut library = AssetLibrary::at(dir.path());
        let asset = saved(&mut library, "Raju");
        let mut doc = Scene::default();
        for name in ["Alt", "Run", "Sit"] {
            doc.add_symbol(name, SymbolKind::Graphic, None);
        }
        add_pose(&mut library, &asset, "Alt", PoseInput::LibrarySymbol(&doc, "Alt"), "2026-11-03_050401").expect("added");
        let asset = library.assets().iter().find(|a| a.name == "Raju").cloned().unwrap();
        let mut shot = Scene::default();
        let (_, folder) = crate::episode::place_cast(&mut shot, &library, &asset).expect("cast");
        let folder = folder.expect("lifted into a folder");
        let names = |shot: &Scene| -> Vec<String> { buzz_act::pose::poses_of(shot, folder).into_iter().map(|(_, n)| n).collect() };
        assert_eq!(names(&shot), vec!["Raju", "Raju Alt"]);

        // In the Cast: two poses added, one renamed.
        add_pose(&mut library, &asset, "Run", PoseInput::LibrarySymbol(&doc, "Run"), "2026-11-03_050402").expect("added");
        add_pose(&mut library, &asset, "Sit", PoseInput::LibrarySymbol(&doc, "Sit"), "2026-11-03_050403").expect("added");
        let full = rename_pose(&mut library, &asset, "Raju Alt", "Walk", "2026-11-03_050404").expect("renamed");
        let cast = library.load(&asset).expect("the cast file");
        assert!(sync_placed_character(&mut shot, &cast, &asset.folder, "Raju", Some(("Raju Alt", &full))));
        assert_eq!(names(&shot), vec!["Raju", "Raju Walk", "Raju Run", "Raju Sit"], "the Cast's poses, its names, its order");
        assert!(!sync_placed_character(&mut shot, &cast, &asset.folder, "Raju", None), "already in line: nothing to do");

        // Removed in the Cast: gone from the menu.
        remove_pose(&mut library, &asset, "Raju Run", "2026-11-03_050405").expect("removed");
        let cast = library.load(&asset).expect("the cast file");
        assert!(sync_placed_character(&mut shot, &cast, &asset.folder, "Raju", None));
        assert_eq!(names(&shot), vec!["Raju", "Raju Walk", "Raju Sit"]);

        // A shot that never cast Raju is left alone.
        let mut other = Scene::default();
        other.add_symbol("Raju", SymbolKind::Graphic, None);
        assert!(!sync_placed_character(&mut other, &cast, &asset.folder, "Raju", None));
    }

    /// **A film's own copy takes the Cast's poses** (user 2026-11-21, the
    /// film's `bhushan` imported with the FLA, posed in the Cast): the poses
    /// come in and are linked as its set, so the Pose menu offers them; a
    /// pose the film already has by name is linked, not copied twice; a
    /// Cast character with one pose links nothing.
    #[test]
    fn a_film_copy_of_a_cast_character_takes_its_poses() {
        let dir = tempfile::tempdir().expect("temp asset folder");
        let mut library = AssetLibrary::at(dir.path());
        let asset = saved(&mut library, "Raju");
        let mut doc = Scene::default();
        for name in ["Back", "Side"] {
            doc.add_symbol(name, SymbolKind::Graphic, None);
        }
        add_pose(&mut library, &asset, "Back", PoseInput::LibrarySymbol(&doc, "Back"), "2026-11-21_010101").expect("added");
        let asset = library.assets().iter().find(|a| a.name == "Raju").cloned().unwrap();
        add_pose(&mut library, &asset, "Side", PoseInput::LibrarySymbol(&doc, "Side"), "2026-11-21_010102").expect("added");
        let cast = library.load(&asset).expect("the cast file");

        let mut film = Scene::default();
        let raju = film.add_symbol("Raju", SymbolKind::Graphic, None);
        let mine = film.add_symbol("Raju Side", SymbolKind::Graphic, None);
        assert!(film.library().symbol_set(raju).is_empty());
        assert!(!sync_placed_character(&mut film, &cast, &asset.folder, "Raju", None), "not placed from the Cast: sync leaves it");
        assert!(link_cast_poses(&mut film, &cast, "Raju"));
        let names: Vec<String> = film.library().symbol_set(raju).into_iter().map(|id| name_of(&film, id)).collect();
        assert_eq!(names.len(), 3, "main and the Cast's two poses: {names:?}");
        assert_eq!(names[..2], ["Raju".to_string(), "Raju Back".to_string()]);
        assert!(film.library().symbol_set(raju).contains(&mine), "a pose the film already has by that name is used, not copied again");
        assert_eq!(film.library().iter().filter(|s| s.name.starts_with("Raju Side")).count(), 1);
        assert!(!link_cast_poses(&mut film, &cast, "Raju"), "already linked");

        let lone = saved(&mut library, "Solo");
        let lone = library.load(&lone).expect("one pose");
        let mut film = Scene::default();
        film.add_symbol("Solo", SymbolKind::Graphic, None);
        assert!(!link_cast_poses(&mut film, &lone, "Solo"));
    }

    /// **A film copy under another name is still the Cast character** (user
    /// 2026-11-24: the film's `shirtFront 3` is `Cast/DeepakFront`'s front
    /// pose, and right-click ▸ Pose showed nothing): it draws the same parts
    /// (less copy numbers), so it matches the Cast's main pose and takes the
    /// Cast's other poses; a prop sharing one part matches nothing; a second
    /// copy of the character gets every pose too; linking again changes nothing.
    #[test]
    fn a_film_copy_named_otherwise_is_known_by_its_parts_and_takes_the_cast_poses() {
        fn drawing(scene: &mut Scene, name: &str, parts: &[&str]) -> SymbolId {
            let ids: Vec<SymbolId> = parts
                .iter()
                .map(|p| scene.library().find_by_name(p).map(|s| s.id).unwrap_or_else(|| scene.add_symbol(*p, SymbolKind::Graphic, None)))
                .collect();
            let id = scene.add_symbol(name, SymbolKind::Graphic, None);
            let layers = scene.library_mut().layers_mut(id).unwrap();
            let first = layers.iter().next().map(|l| l.id).unwrap();
            layers.update(first, |l| {
                for (n, part) in ids.iter().enumerate() {
                    let placed = buzz_scene::Object::instance_of(buzz_scene::ObjectId(70_000 + n as u64 + id.0 as u64 * 100), *part);
                    l.push_object_at(0, std::sync::Arc::new(placed));
                }
            });
            id
        }
        let dir = tempfile::tempdir().expect("temp asset folder");
        let mut library = AssetLibrary::at(dir.path());
        let mut cast = Scene::default();
        let body = cast.add_stage_layer("Body", buzz_scene::LayerKind::Normal);
        let front = drawing(&mut cast, "Deepak", &["armFrontRight", "rajuFaceFront", "shirtFrontbase", "frontLeftThigh"]);
        let back = drawing(&mut cast, "Deepak Back", &["armBack", "headBack", "shirtBack", "thighBack"]);
        let side = drawing(&mut cast, "Deepak Side", &["armSide", "faceSide", "shirtSide", "thighSide"]);
        assert!(cast.library_mut().include_in_set(front, back));
        assert!(cast.library_mut().include_in_set(front, side));
        cast.add_instance_at(body, 0, front, buzz_geom::Affine::IDENTITY).expect("placed");
        library.save("Deepak", "Cast", &cast).expect("saved");
        let asset = library.assets().iter().find(|a| a.name == "Deepak").cloned().unwrap();
        let cast = library.load(&asset).unwrap();
        let looks = vec![cast_look(&asset, &cast).expect("a character with poses")];

        let mut film = Scene::default();
        let shirt = drawing(&mut film, "shirtFront 3", &["armFrontRight 5", "rajuFaceFront 4", "shirtFrontbase 3", "frontLeftThigh 5"]);
        let palm = drawing(&mut film, "palm", &["armFrontRight 5", "leaf", "trunk", "root"]);
        assert!(cast_match(&film, palm, &looks).is_none(), "a prop sharing one part is not Deepak");
        let (look, pose) = cast_match(&film, shirt, &looks).expect("known by its parts");
        assert_eq!((look.asset.name.as_str(), pose.as_str()), ("Deepak", "Deepak"));
        assert!(link_cast_poses_as(&mut film, &cast, "shirtFront 3", StandsFor::Main));
        let names: Vec<String> = film.library().symbol_set(shirt).into_iter().map(|id| name_of(&film, id)).collect();
        assert_eq!(names, ["shirtFront 3", "Deepak Back", "Deepak Side"]);
        assert!(!link_cast_poses_as(&mut film, &cast, "shirtFront 3", StandsFor::Main), "already linked");

        let other = drawing(&mut film, "DeepakFront 2", &["armFrontRight 6", "rajuFaceFront 5", "shirtFrontbase 4", "frontLeftThigh 6"]);
        assert!(link_cast_poses_as(&mut film, &cast, "DeepakFront 2", StandsFor::Main));
        assert_eq!(film.library().symbol_set(other).len(), 3, "the second copy gets every pose too");
        assert_eq!(film.library().symbol_set(shirt).len(), 3, "the first keeps its own");
        assert!(!link_cast_poses_as(&mut film, &cast, "DeepakFront 2", StandsFor::Main), "its renamed poses are kept, not copied again");
    }

    /// **Every pose stands where the main does, as tall — renamed copies
    /// too** (user 2026-11-24: "all poses shall be placed in same spot and
    /// same size, it broke"): a Cast pose copied in under a taken name
    /// (`Deepak Back 1`) was skipped by the line-up and stood off at another
    /// size; it is lined up like the rest, once.
    #[test]
    fn a_renamed_copy_of_a_cast_pose_is_lined_up_on_the_main() {
        fn drawn(scene: &mut Scene, name: &str, rect: buzz_geom::Rect) -> SymbolId {
            let id = scene.add_symbol(name, SymbolKind::Graphic, None);
            let layers = scene.library_mut().layers_mut(id).unwrap();
            let first = layers.iter().next().map(|l| l.id).unwrap();
            let shape = buzz_scene::ShapeData::filled(buzz_geom::Shape::to_path(&rect, 1e-9), peniko::Color::BLACK);
            let object = buzz_scene::Object::shape(buzz_scene::ObjectId(80_000 + id.0 as u64), shape);
            layers.update(first, |l| { l.push_object_at(0, std::sync::Arc::new(object)); });
            id
        }
        let mut cast = Scene::default();
        let body = cast.add_stage_layer("Body", buzz_scene::LayerKind::Normal);
        let front = drawn(&mut cast, "Deepak", buzz_geom::Rect::new(0.0, 0.0, 50.0, 100.0));
        let back = drawn(&mut cast, "Deepak Back", buzz_geom::Rect::new(0.0, 0.0, 50.0, 100.0));
        assert!(cast.library_mut().include_in_set(front, back));
        cast.add_instance_at(body, 0, front, buzz_geom::Affine::IDENTITY).expect("placed");

        let mut film = Scene::default();
        let main = drawn(&mut film, "shirtFront 3", buzz_geom::Rect::new(400.0, 200.0, 500.0, 400.0));
        let copy = drawn(&mut film, "Deepak Back 1", buzz_geom::Rect::new(-900.0, 900.0, -840.0, 1020.0));
        assert!(film.library_mut().include_in_set(main, copy));
        assert!(linked_from_cast(&film, &cast, "shirtFront 3"), "a renamed copy is still the Cast's pose");
        assert!(line_up_linked_poses(&mut film, &cast, "shirtFront 3"), "it is moved");
        let (m, b) = (crate::cast_combine::pose_box(&film, main, 0).unwrap(), crate::cast_combine::pose_box(&film, copy, 0).unwrap());
        assert!((b.center().x - m.center().x).abs() < 0.5 && (b.y1 - m.y1).abs() < 0.5, "same spot: {m:?} {b:?}");
        assert!((b.height() - m.height()).abs() < 0.5, "same size: {m:?} {b:?}");
        assert!(!line_up_linked_poses(&mut film, &cast, "shirtFront 3"), "once");
    }

    /// **Extra pose tags** (user 2026-11-17): a character with poses takes
    /// tags of the user's own beyond the six, kept in its Cast file in order;
    /// empty, repeated or six-pose names are refused; a pose tagged there is
    /// renamed `<Character> <tag>`; taking the tag away keeps the pose.
    #[test]
    fn extra_pose_tags_are_kept_with_the_character_and_take_poses() {
        let dir = tempfile::tempdir().expect("temp asset folder");
        let mut library = AssetLibrary::at(dir.path());
        let asset = saved(&mut library, "Raju");
        let six = ["Front", "Walk Front", "Back"];
        assert!(add_extra_tag(&mut library, &asset, "Sit", &six, "2026-11-17_070700").is_err(), "one pose: a second first");

        let mut doc = Scene::default();
        doc.add_symbol("Sitting", SymbolKind::Graphic, None);
        add_pose(&mut library, &asset, "Sitting", PoseInput::LibrarySymbol(&doc, "Sitting"), "2026-11-17_070701").expect("added");
        let asset = library.assets().iter().find(|a| a.name == "Raju").cloned().unwrap();
        assert_eq!(add_extra_tag(&mut library, &asset, " Sit ", &six, "2026-11-17_070702").unwrap(), "Sit");
        add_extra_tag(&mut library, &asset, "Run", &six, "2026-11-17_070703").expect("a second tag");
        assert!(add_extra_tag(&mut library, &asset, "sit", &six, "2026-11-17_070704").is_err(), "no duplicate, any case");
        assert!(add_extra_tag(&mut library, &asset, "back", &six, "2026-11-17_070705").is_err(), "not one of the six");
        assert!(add_extra_tag(&mut library, &asset, "  ", &six, "2026-11-17_070706").is_err());
        assert_eq!(extra_tags(&library.load(&asset).unwrap()), vec!["Sit", "Run"], "kept in the Cast file, in order");

        let (full, _) = tag_pose(&mut library, &asset, "Sit", "Raju Sitting", "2026-11-17_070707").expect("tagged");
        assert_eq!(full, "Raju Sit");
        assert_eq!(tagged_pose(&library, &asset, "Sit").as_deref(), Some("Raju Sit"));

        remove_extra_tag(&mut library, &asset, "Sit", "2026-11-17_070708").expect("removed");
        let scene = library.load(&asset).unwrap();
        assert_eq!(extra_tags(&scene), vec!["Run"]);
        assert!(pose_names(&scene).contains(&"Raju Sit".to_string()), "its pose stays");
    }

    /// **Tagging the six poses**: a pose tagged Back is renamed `Raju Back`;
    /// another tagged Back after it lets the first go as `Raju Back old`
    /// (untagging does the same, keeping it); the main pose cannot
    /// be tagged; a pose tagged Front is the front view in place of the main
    /// pose; a placed copy follows every rename.
    #[test]
    fn a_pose_tagged_to_a_slot_takes_its_name_and_lets_the_last_go() {
        let dir = tempfile::tempdir().expect("temp asset folder");
        let mut library = AssetLibrary::at(dir.path());
        let asset = saved(&mut library, "Raju");
        let mut doc = Scene::default();
        for name in ["BackStanding", "SideWalking"] {
            doc.add_symbol(name, SymbolKind::Graphic, None);
            add_pose(&mut library, &asset, name, PoseInput::LibrarySymbol(&doc, name), "2026-11-16_060601").expect("added");
        }
        let asset = library.assets().iter().find(|a| a.name == "Raju").cloned().unwrap();
        let mut shot = Scene::default();
        let (_, folder) = crate::episode::place_cast(&mut shot, &library, &asset).expect("cast");
        let folder = folder.expect("lifted into a folder");
        let names = |shot: &Scene| -> Vec<String> { buzz_act::pose::poses_of(shot, folder).into_iter().map(|(_, n)| n).collect() };
        let follow = |shot: &mut Scene, library: &AssetLibrary, renames: &[(String, String)]| {
            for (old, new) in renames {
                rename_placed_pose(shot, &asset.folder, "Raju", old, new);
            }
            sync_placed_character(shot, &library.load(&asset).unwrap(), &asset.folder, "Raju", None);
        };

        let (full, renames) = tag_pose(&mut library, &asset, "Back", "Raju BackStanding", "2026-11-16_060602").expect("tagged");
        assert_eq!(full, "Raju Back");
        follow(&mut shot, &library, &renames);
        assert_eq!(pose_names(&library.load(&asset).unwrap()), vec!["Raju", "Raju Back", "Raju SideWalking"]);
        assert_eq!(names(&shot), vec!["Raju", "Raju Back", "Raju SideWalking"], "the shot follows");
        assert_eq!(tagged_pose(&library, &asset, "Back").as_deref(), Some("Raju Back"));

        let (_, renames) = tag_pose(&mut library, &asset, "Back", "Raju SideWalking", "2026-11-16_060603").expect("tagged");
        follow(&mut shot, &library, &renames);
        assert_eq!(pose_names(&library.load(&asset).unwrap()), vec!["Raju", "Raju Back old", "Raju Back"], "the last Back is let go as Back old");
        assert_eq!(names(&shot), vec!["Raju", "Raju Back old", "Raju Back"], "and in the shot");
        assert_eq!(untag_pose(&mut library, &asset, "Back", "2026-11-16_060606").unwrap(), Some(("Raju Back".into(), "Raju Back old 1".into())));
        assert_eq!(untag_pose(&mut library, &asset, "Side", "2026-11-16_060607").unwrap(), None, "nothing tagged Side");
        let (_, renames) = tag_pose(&mut library, &asset, "Back", "Raju Back old 1", "2026-11-16_060608").expect("tagged");
        follow(&mut shot, &library, &renames);

        assert!(tag_pose(&mut library, &asset, "Walk Front", "Raju", "2026-11-16_060604").is_err(), "the main pose cannot be tagged");

        // Front: the main pose until a pose is tagged Front, then that one.
        let main = buzz_act::pose::poses_of(&shot, folder)[0].0;
        assert_eq!(buzz_act::pose::pose_for_view(&shot, folder, "Front"), Some(main));
        let (_, renames) = tag_pose(&mut library, &asset, "Front", "Raju Back old", "2026-11-16_060605").expect("tagged");
        follow(&mut shot, &library, &renames);
        let front = buzz_act::pose::poses_of(&shot, folder).into_iter().find(|(_, n)| n == "Raju Front").map(|(id, _)| id);
        assert!(front.is_some(), "Raju Front in the shot");
        assert_eq!(buzz_act::pose::pose_for_view(&shot, folder, "front"), front, "the tagged Front is the front view");
    }

    /// **A character emptied in the shot is not written back.** Every part
    /// cleared on the stage (here: all its artwork deleted) used to be saved
    /// on ⌘S over the Cast pose as an empty layer, after which the character
    /// could not be cast at all. Its Cast file stays exactly as it was.
    #[test]
    fn a_character_emptied_in_a_shot_leaves_its_cast_alone() {
        let dir = tempfile::tempdir().expect("temp asset folder");
        let mut library = AssetLibrary::at(dir.path());
        let asset = saved(&mut library, "Raju");
        let mut doc = Scene::default();
        doc.add_symbol("Alt", SymbolKind::Graphic, None);
        add_pose(&mut library, &asset, "Alt", PoseInput::LibrarySymbol(&doc, "Alt"), "2026-11-03_040401").expect("added");
        let asset = library.assets().iter().find(|a| a.name == "Raju").cloned().unwrap();
        let file_before = std::fs::read(&asset.path).expect("the cast file");

        let mut shot = Scene::default();
        let (_, folder) = crate::episode::place_cast(&mut shot, &library, &asset).expect("cast");
        let folder = folder.expect("lifted into a folder");
        assert!(lifted_character_print(&shot, folder, "Raju").is_some(), "printable while it has artwork");
        for id in filed_under(&shot, folder) {
            shot.update_layer(id, |l| {
                let starts: Vec<u32> = l.frames.keyframes().iter().map(|k| k.start).collect();
                for start in starts {
                    l.frames.set_objects(start, Vec::new());
                }
            });
        }

        assert_eq!(lifted_character_print(&shot, folder, "Raju"), None, "nothing to print, so ⌘S never writes it");
        assert!(save_lifted_character(&mut library, &shot, folder, &asset, "2026-11-03_040402").is_err());
        assert_eq!(std::fs::read(&asset.path).expect("still there"), file_before, "the Cast file is untouched");
    }

    /// **Renaming a Cast character** renames it inside too — the main pose and
    /// every `<Character> <pose>` — and in a film it is placed in, so the
    /// placed character keeps its poses and its link; a name already taken is
    /// refused rather than overwriting that character.
    #[test]
    fn renaming_a_cast_character_renames_its_poses_and_where_it_is_placed() {
        let dir = tempfile::tempdir().expect("temp asset folder");
        let mut library = AssetLibrary::at(dir.path());
        let asset = saved(&mut library, "Raju");
        saved(&mut library, "Ravi");
        let mut doc = Scene::default();
        doc.add_symbol("Alt", SymbolKind::Graphic, None);
        add_pose(&mut library, &asset, "Side", PoseInput::LibrarySymbol(&doc, "Alt"), "2026-11-03_050501").expect("added");
        let asset = library.assets().iter().find(|a| a.name == "Raju").cloned().unwrap();
        let mut shot = Scene::default();
        let (_, folder) = crate::episode::place_cast(&mut shot, &library, &asset).expect("cast");
        let folder = folder.expect("lifted into a folder");

        assert!(rename_character(&mut library, &asset, "Ravi", "2026-11-03_050502").is_err(), "Ravi is taken");
        assert_eq!(rename_character(&mut library, &asset, "  Raj/u  ", "2026-11-03_050503").unwrap(), "Raj-u", "cleaned like any asset name");
        let renamed = library.assets().iter().find(|a| a.name == "Raj-u").cloned().expect("listed under the new name");
        assert!(!asset.path.exists(), "the old file is gone");
        assert!(library.assets().iter().any(|a| a.name == "Ravi"), "the other character is untouched");
        let back = library.load(&renamed).unwrap();
        assert_eq!(pose_names(&back), vec!["Raj-u".to_string(), "Raj-u Side".to_string()]);

        assert!(rename_character_in(&mut shot, &asset.folder, "Raju", "Raj-u"));
        let layer = shot.layers().get(folder).unwrap();
        assert_eq!((layer.name.as_str(), layer.cast_source.as_deref()), ("Raj-u", Some("Cast/Series/Raj-u")));
        assert_eq!(
            buzz_act::pose::poses_of(&shot, folder).into_iter().map(|p| p.1).collect::<Vec<_>>(),
            vec!["Raj-u".to_string(), "Raj-u Side".to_string()],
            "the placed character still has its poses"
        );
        assert!(filed_under(&shot, folder).iter().all(|id| shot.layers().get(*id).unwrap().cast_source.as_deref().is_none_or(|s| s.starts_with("Cast/Series/Raj-u|"))));
    }

    #[test]
    fn a_placed_character_saves_back_with_its_set_and_add_to_cast_carries_the_set() {
        let dir = tempfile::tempdir().expect("temp asset folder");
        let mut library = AssetLibrary::at(dir.path());
        let asset = saved(&mut library, "Raju");
        // Make it combined (one extra pose) so it is a set owner.
        let mut doc = Scene::default();
        let alt = doc.add_symbol("Alt", SymbolKind::Graphic, None);
        add_pose(&mut library, &asset, "Alt", PoseInput::LibrarySymbol(&doc, "Alt"), "2026-11-03_020201").expect("added");
        let asset = library.assets().iter().find(|a| a.name == "Raju").cloned().unwrap();
        let _ = alt;

        // Place it the way the Cast panel does, remembering the source.
        let mut stage = Scene::default();
        library.place(&asset, &mut stage).expect("places");
        let key = format!("{}/{}", asset.folder, asset.name);
        let placed: Vec<LayerId> = stage.stage_layers().iter().map(|l| l.id).collect();
        for id in &placed {
            stage.update_layer(*id, |l| l.cast_source = Some(key.clone()));
        }
        let main = main_symbol(&stage).expect("a set owner on the stage");
        let selected = stage.stage_layers().iter().find_map(|l| l.all_objects().next().map(|o| o.id)).unwrap();
        assert_eq!(source_of(&stage, &library, Some(selected)).map(|a| a.name), Some("Raju".to_string()));

        // The user adds a third pose to the set on the stage and saves.
        let third = stage.add_symbol("Raju Third", SymbolKind::Graphic, None);
        assert!(stage.library_mut().include_in_set(main, third));
        let carried = extract_with_sets(&stage, 0, &[selected]);
        assert!(main_symbol(&carried).is_some() && carried.library().symbol_set(main).len() == 3, "Add to Cast keeps the whole set");

        let n = save_changes(&mut library, &stage, &asset, "2026-11-03_020202").expect("saved back");
        assert_eq!(n, placed.len());
        let after = library.load(&library.assets().iter().find(|a| a.name == "Raju").cloned().unwrap()).unwrap();
        assert_eq!(pose_names(&after).len(), 3, "{:?}", pose_names(&after));
        let backup = dir.path().join("_cast_backup").join("2026-11-03_020202_save").join("Cast").join("Series").join("Raju.buzz");
        assert!(backup.exists(), "the asset as it was is backed up");
    }
}
