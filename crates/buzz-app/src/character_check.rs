//! **I7 — Character check** (`docs/IMPROVEMENTS_PLAN.md` I7).
//!
//! Pure engine: no UI, no agent verb. Compares every Cast character placed in
//! a shot against its Cast file for four things — Colours, Parts, Lines,
//! Size — and reports them as [`crate::shot_checks::Flag`]s, the same type
//! I6 reports in, so a Render Report panel can list both together.
//!
//! # Known simplifications
//! - Only flat `Shape` objects directly on a part layer are read (and
//!   repaired); a fill painted inside a `Group`, or a gradient rather than a
//!   solid colour, is not checked.
//! - **Lines**' "scale aside" is approximated as the layer stack's own
//!   `inherited_transform` determinant at the character's folder, not a
//!   rig-aware measurement.
//! - **Size** compares a character's height to the *other* characters in the
//!   same shot, frame by frame; it does not try to tell a deliberate staging
//!   choice from a mistake beyond the 15% the plan gives it.

use std::collections::{BTreeMap, HashMap};

use buzz_doc::AssetLibrary;
use buzz_scene::trace::{delta_e, srgb_to_lab};
use buzz_scene::{Layer, LayerId, LayerKind, Object, ObjectId, ObjectKind, Paint, Scene};
use peniko::Color;

use crate::scene_life::stage_characters;
use crate::shot_checks::{Flag, FlagKind};

const COLOUR_DELTA_E: f64 = 6.0;
const LINE_WIDTH_TOLERANCE: f64 = 0.25;
const SIZE_JUMP_TOLERANCE: f64 = 0.15;

/// One shot to check: a scene number, a shot number within it (for Size,
/// which compares shots of the same scene), the frame to read (0-based), and
/// the document as it stands there.
pub struct Shot {
    pub scene: u32,
    pub shot: u32,
    pub frame: u32,
    pub document: Scene,
}

fn top_level_roots(scene: &Scene) -> Vec<LayerId> {
    scene.layers().iter().filter(|l| l.parent.is_none()).map(|l| l.id).collect()
}

/// Every non-folder layer under `roots`, by name, found by walking folders.
fn leaf_layers(scene: &Scene, roots: &[LayerId]) -> Vec<(String, LayerId)> {
    let mut out = Vec::new();
    let mut stack = roots.to_vec();
    while let Some(id) = stack.pop() {
        let Some(layer) = scene.layers().get(id) else { continue };
        if layer.kind == LayerKind::Folder {
            stack.extend(scene.layers().children_of(id));
        } else {
            out.push((layer.name.clone(), id));
        }
    }
    out
}

fn shape_objects(layer: &Layer) -> Vec<(ObjectId, &buzz_scene::ShapeData)> {
    layer
        .all_objects()
        .filter_map(|o| match &o.kind {
            ObjectKind::Shape(s) => Some((o.id, s)),
            _ => None,
        })
        .collect()
}

/// Every distinct solid fill colour used anywhere on the layer.
fn fill_colours(layer: &Layer) -> Vec<[u8; 3]> {
    let mut out = Vec::new();
    for (_, s) in shape_objects(layer) {
        if let Some(fill) = &s.fill
            && let Paint::Solid(c) = fill.paint
        {
            let [r, g, b, _] = c.to_rgba8().to_u8_array();
            let rgb = [r, g, b];
            if !out.contains(&rgb) {
                out.push(rgb);
            }
        }
    }
    out
}

fn stroke_widths(layer: &Layer) -> Vec<f64> {
    shape_objects(layer).into_iter().filter_map(|(_, s)| s.stroke.as_ref().map(|st| st.width)).collect()
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    Some(v[v.len() / 2])
}

fn hex(rgb: [u8; 3]) -> String {
    format!("{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

/// **Character check** (I7): every Cast character in every shot, against its
/// Cast file.
pub fn check(shots: &[Shot], assets: &AssetLibrary) -> Vec<Flag> {
    let mut flags = Vec::new();

    for shot in shots {
        for ch in stage_characters(&shot.document) {
            let Some(asset) = assets.assets().iter().find(|a| a.label() == ch.source) else { continue };
            let Ok(cast_scene) = assets.load(asset) else { continue };
            let cast_roots = top_level_roots(&cast_scene);
            let cast_parts = leaf_layers(&cast_scene, &cast_roots);
            let placed_parts = leaf_layers(&shot.document, &[ch.folder]);

            for (name, _) in &cast_parts {
                if !placed_parts.iter().any(|(n, _)| n == name) {
                    flags.push(Flag {
                        scene: shot.scene,
                        frame: shot.frame + 1,
                        kind: FlagKind::Parts,
                        characters: vec![ch.name.clone()],
                        message: format!("{} is missing its {name}", ch.name),
                    });
                }
            }
            for (name, _) in &placed_parts {
                if !cast_parts.iter().any(|(n, _)| n == name) {
                    flags.push(Flag {
                        scene: shot.scene,
                        frame: shot.frame + 1,
                        kind: FlagKind::Parts,
                        characters: vec![ch.name.clone()],
                        message: format!("{} has a {name} its Cast file does not", ch.name),
                    });
                }
            }

            let scale = shot.document.layers().inherited_transform(ch.folder, shot.frame).determinant().abs().sqrt().max(1e-6);

            for (name, placed_id) in &placed_parts {
                let Some((_, cast_id)) = cast_parts.iter().find(|(n, _)| n == name) else { continue };
                let Some(placed_layer) = shot.document.layers().get(*placed_id) else { continue };
                let Some(cast_layer) = cast_scene.layers().get(*cast_id) else { continue };

                let cast_rgbs = fill_colours(cast_layer);
                if !cast_rgbs.is_empty() {
                    let cast_lab: Vec<[f64; 3]> = cast_rgbs.iter().map(|&c| srgb_to_lab(c)).collect();
                    for rgb in fill_colours(placed_layer) {
                        let lab = srgb_to_lab(rgb);
                        let (nearest, min_de) = cast_lab
                            .iter()
                            .enumerate()
                            .map(|(i, c)| (i, delta_e(lab, *c)))
                            .min_by(|a, b| a.1.total_cmp(&b.1))
                            .map(|(i, de)| (cast_rgbs[i], de))
                            .unwrap();
                        if min_de > COLOUR_DELTA_E {
                            flags.push(Flag {
                                scene: shot.scene,
                                frame: shot.frame + 1,
                                kind: FlagKind::Colours,
                                characters: vec![ch.name.clone()],
                                message: format!(
                                    "{name}: fill #{} is \u{0394}E {min_de:.1} from {}'s Cast colours (Cast: #{})",
                                    hex(rgb),
                                    ch.name,
                                    hex(nearest)
                                ),
                            });
                        }
                    }
                }

                if let (Some(cast_w), Some(placed_w)) = (median(stroke_widths(cast_layer)), median(stroke_widths(placed_layer)))
                    && cast_w > 0.0
                {
                    let corrected = placed_w / scale;
                    let rel = (corrected - cast_w).abs() / cast_w;
                    if rel > LINE_WIDTH_TOLERANCE {
                        flags.push(Flag {
                            scene: shot.scene,
                            frame: shot.frame + 1,
                            kind: FlagKind::Lines,
                            characters: vec![ch.name.clone()],
                            message: format!("{name}: line width {corrected:.2} is {:.0}% off {}'s Cast width {cast_w:.2}", rel * 100.0, ch.name),
                        });
                    }
                }
            }
        }
    }

    flags.extend(size_flags(shots));
    flags
}

/// Size (I7): a character's height relative to the scene's other characters,
/// compared between consecutive shots of the same scene.
fn size_flags(shots: &[Shot]) -> Vec<Flag> {
    let mut flags = Vec::new();
    let mut by_scene: BTreeMap<u32, Vec<&Shot>> = BTreeMap::new();
    for s in shots {
        by_scene.entry(s.scene).or_default().push(s);
    }
    for (scene_no, mut group) in by_scene {
        group.sort_by_key(|s| s.shot);
        let heights: Vec<HashMap<String, f64>> = group
            .iter()
            .map(|s| {
                stage_characters(&s.document)
                    .into_iter()
                    .filter_map(|ch| crate::shot_checks::character_box(&s.document, ch.folder, s.frame).map(|b| (ch.name, b.height())))
                    .collect()
            })
            .collect();
        for i in 1..group.len() {
            let (prev, cur) = (&heights[i - 1], &heights[i]);
            for (name, &h_cur) in cur {
                let Some(&h_prev) = prev.get(name) else { continue };
                let others_cur: Vec<f64> = cur.iter().filter(|(n, _)| *n != name).map(|(_, h)| *h).collect();
                let others_prev: Vec<f64> = prev.iter().filter(|(n, _)| *n != name).map(|(_, h)| *h).collect();
                if others_cur.is_empty() || others_prev.is_empty() {
                    continue;
                }
                let rel_cur = h_cur / (others_cur.iter().sum::<f64>() / others_cur.len() as f64);
                let rel_prev = h_prev / (others_prev.iter().sum::<f64>() / others_prev.len() as f64);
                if rel_prev <= 0.0 {
                    continue;
                }
                let jump = (rel_cur - rel_prev).abs() / rel_prev;
                if jump > SIZE_JUMP_TOLERANCE {
                    flags.push(Flag {
                        scene: scene_no,
                        frame: group[i].frame + 1,
                        kind: FlagKind::Size,
                        characters: vec![name.clone()],
                        message: format!("{name}'s height relative to the others jumps {:.0}% between shot {} and shot {}", jump * 100.0, group[i - 1].shot, group[i].shot),
                    });
                }
            }
        }
    }
    flags
}

/// `part: fill #rrggbb is ... (Cast: #rrggbb)` → `(part, from, to)`.
fn parse_colour_fix(message: &str) -> Option<(String, [u8; 3], [u8; 3])> {
    let (part, rest) = message.split_once(": fill #")?;
    let from = hex3(rest.get(0..6)?)?;
    let idx = rest.find("(Cast: #")?;
    let to = hex3(rest.get(idx + 8..idx + 14)?)?;
    Some((part.to_string(), from, to))
}

fn hex3(s: &str) -> Option<[u8; 3]> {
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    Some([u8::from_str_radix(&s[0..2], 16).ok()?, u8::from_str_radix(&s[2..4], 16).ok()?, u8::from_str_radix(&s[4..6], 16).ok()?])
}

/// **Fix from Cast** (I7): for a `Colours` flag, repaint the exact fills the
/// flag named (and no others) with the nearest Cast swatch it already found.
/// `false` for any other kind of flag, or when nothing on the document still
/// matches (already fixed, or never there).
pub fn fix_from_cast(scene: &mut Scene, flag: &Flag) -> bool {
    if flag.kind != FlagKind::Colours {
        return false;
    }
    let Some(character) = flag.characters.first() else { return false };
    let Some((part, from, to)) = parse_colour_fix(&flag.message) else { return false };
    let Some(ch) = stage_characters(scene).into_iter().find(|c| &c.name == character) else { return false };
    let leaves = leaf_layers(scene, &[ch.folder]);
    let Some(&(_, layer_id)) = leaves.iter().find(|(name, _)| *name == part) else { return false };
    let Some(layer) = scene.layers().get(layer_id) else { return false };

    let ids: Vec<ObjectId> = shape_objects(layer)
        .into_iter()
        .filter_map(|(id, s)| match s.fill.as_ref().map(|f| &f.paint) {
            Some(Paint::Solid(c)) => {
                let [r, g, b, _] = c.to_rgba8().to_u8_array();
                if [r, g, b] == from { Some(id) } else { None }
            }
            _ => None,
        })
        .collect();

    let mut changed = false;
    for id in ids {
        let did = scene.update_object(id, |o: &mut Object| {
            if let ObjectKind::Shape(s) = &mut o.kind
                && let Some(fill) = &mut s.fill
                && let Paint::Solid(c) = &fill.paint
            {
                let [_, _, _, a] = c.to_rgba8().to_u8_array();
                fill.paint = Paint::Solid(Color::from_rgba8(to[0], to[1], to[2], a));
            }
        });
        changed |= did;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use buzz_geom::Shape as _;
    use buzz_scene::{FillSpec, PaintBlend, ShapeData, StrokeSpec};

    fn temp_lib_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("buzz_character_check_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn shaped(size: f64, fill: Color, stroke_width: f64) -> ShapeData {
        ShapeData {
            path: buzz_geom::Rect::new(0.0, 0.0, size, size).to_path(1e-9),
            fill: Some(FillSpec::solid(fill)),
            stroke: Some(StrokeSpec::new(Color::BLACK, stroke_width)),
            blend: PaintBlend::Normal,
        }
    }

    /// Guddu's Cast file: a red "Body" (4.0 wide lines) and a blue "Hand" (2.0).
    fn cast_asset(dir: &std::path::Path) -> AssetLibrary {
        let mut cast = Scene::default();
        // A fresh `Scene::default()` starts with its own blank "Layer_1";
        // drop it so it does not read back as a part the placed character is
        // missing.
        for id in cast.stage_layers().iter().map(|l| l.id).collect::<Vec<_>>() {
            cast.remove_layer(id);
        }
        let body = cast.add_layer("Body", LayerKind::Normal);
        cast.add_shape(body, shaped(10.0, Color::from_rgba8(200, 40, 40, 255), 4.0));
        let hand = cast.add_layer("Hand", LayerKind::Normal);
        cast.add_shape(hand, shaped(4.0, Color::from_rgba8(40, 60, 200, 255), 2.0));
        let mut library = AssetLibrary::at(dir);
        library.save("Guddu", "Cast/Series", &cast).expect("saves the cast file");
        library
    }

    /// Guddu placed on a stage: a "Body" with the given fill and line width,
    /// and a "Hand" (matching the Cast file) when `with_hand`.
    fn placed_scene(body_fill: Color, body_stroke: f64, with_hand: bool) -> (Scene, LayerId) {
        let mut scene = Scene::default();
        let folder = scene.add_layer("Guddu", LayerKind::Folder);
        scene.update_layer(folder, |l| l.cast_source = Some("Cast/Series/Guddu".into()));
        let body = scene.add_layer("Body", LayerKind::Normal);
        scene.update_layer(body, |l| l.parent = Some(folder));
        scene.add_shape(body, shaped(10.0, body_fill, body_stroke));
        if with_hand {
            let hand = scene.add_layer("Hand", LayerKind::Normal);
            scene.update_layer(hand, |l| l.parent = Some(folder));
            scene.add_shape(hand, shaped(4.0, Color::from_rgba8(40, 60, 200, 255), 2.0));
        }
        (scene, folder)
    }

    const CAST_RED: [u8; 3] = [200, 40, 40];
    const HAND_BLUE: [u8; 3] = [40, 60, 200];

    #[test]
    fn colours_flagged_on_a_recoloured_fill() {
        let dir = temp_lib_dir("colours_flag");
        let assets = cast_asset(&dir);
        let (scene, _) = placed_scene(Color::from_rgba8(30, 200, 30, 255), 4.0, true);
        let shots = vec![Shot { scene: 1, shot: 1, frame: 0, document: scene }];
        let flags = check(&shots, &assets);
        assert!(flags.iter().any(|f| f.kind == FlagKind::Colours), "expected Colours, got {flags:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn colours_silent_on_a_matching_fill() {
        let dir = temp_lib_dir("colours_silent");
        let assets = cast_asset(&dir);
        let (scene, _) = placed_scene(Color::from_rgba8(200, 40, 40, 255), 4.0, true);
        let shots = vec![Shot { scene: 1, shot: 1, frame: 0, document: scene }];
        let flags = check(&shots, &assets);
        assert!(flags.iter().all(|f| f.kind != FlagKind::Colours), "did not expect Colours, got {flags:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parts_flagged_on_a_missing_hand() {
        let dir = temp_lib_dir("parts_flag");
        let assets = cast_asset(&dir);
        let (scene, _) = placed_scene(Color::from_rgba8(200, 40, 40, 255), 4.0, false);
        let shots = vec![Shot { scene: 1, shot: 1, frame: 0, document: scene }];
        let flags = check(&shots, &assets);
        assert!(flags.iter().any(|f| f.kind == FlagKind::Parts && f.message.contains("Hand")), "expected Parts, got {flags:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parts_silent_when_every_part_is_there() {
        let dir = temp_lib_dir("parts_silent");
        let assets = cast_asset(&dir);
        let (scene, _) = placed_scene(Color::from_rgba8(200, 40, 40, 255), 4.0, true);
        let shots = vec![Shot { scene: 1, shot: 1, frame: 0, document: scene }];
        let flags = check(&shots, &assets);
        assert!(flags.iter().all(|f| f.kind != FlagKind::Parts), "did not expect Parts, got {flags:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lines_flagged_on_a_much_thicker_stroke() {
        let dir = temp_lib_dir("lines_flag");
        let assets = cast_asset(&dir);
        let (scene, _) = placed_scene(Color::from_rgba8(200, 40, 40, 255), 10.0, true);
        let shots = vec![Shot { scene: 1, shot: 1, frame: 0, document: scene }];
        let flags = check(&shots, &assets);
        assert!(flags.iter().any(|f| f.kind == FlagKind::Lines), "expected Lines, got {flags:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lines_silent_within_tolerance() {
        let dir = temp_lib_dir("lines_silent");
        let assets = cast_asset(&dir);
        let (scene, _) = placed_scene(Color::from_rgba8(200, 40, 40, 255), 4.2, true);
        let shots = vec![Shot { scene: 1, shot: 1, frame: 0, document: scene }];
        let flags = check(&shots, &assets);
        assert!(flags.iter().all(|f| f.kind != FlagKind::Lines), "did not expect Lines, got {flags:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fix_from_cast_restores_only_the_flagged_colour() {
        let dir = temp_lib_dir("fix");
        let assets = cast_asset(&dir);
        let (scene, _) = placed_scene(Color::from_rgba8(30, 200, 30, 255), 4.0, true);
        let shots = vec![Shot { scene: 1, shot: 1, frame: 0, document: scene }];
        let flags = check(&shots, &assets);
        let colour_flag = flags.iter().find(|f| f.kind == FlagKind::Colours).expect("a Colours flag").clone();
        let mut scene = shots.into_iter().next().unwrap().document;

        assert!(fix_from_cast(&mut scene, &colour_flag));

        let ch = stage_characters(&scene).into_iter().next().unwrap();
        let leaves = leaf_layers(&scene, &[ch.folder]);
        let body_id = leaves.iter().find(|(n, _)| n == "Body").unwrap().1;
        let hand_id = leaves.iter().find(|(n, _)| n == "Hand").unwrap().1;
        let body_fill = fill_colours(scene.layers().get(body_id).unwrap())[0];
        let hand_fill = fill_colours(scene.layers().get(hand_id).unwrap())[0];

        assert_eq!(body_fill, CAST_RED, "Body should now match the Cast colour");
        assert_eq!(hand_fill, HAND_BLUE, "Hand must be untouched");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn two_character_scene(a_height: f64, b_height: f64) -> Scene {
        let mut scene = Scene::default();
        for (name, height) in [("A", a_height), ("B", b_height)] {
            let folder = scene.add_layer(name, LayerKind::Folder);
            scene.update_layer(folder, |l| l.cast_source = Some(format!("Cast/Series/{name}")));
            let body = scene.add_layer("Body", LayerKind::Normal);
            scene.update_layer(body, |l| l.parent = Some(folder));
            scene.add_shape(body, ShapeData::filled(buzz_geom::Rect::new(0.0, 0.0, 10.0, height).to_path(1e-9), Color::WHITE));
        }
        scene
    }

    #[test]
    fn size_flagged_on_a_sudden_jump() {
        let shots = vec![
            Shot { scene: 1, shot: 1, frame: 0, document: two_character_scene(100.0, 100.0) },
            Shot { scene: 1, shot: 2, frame: 0, document: two_character_scene(180.0, 100.0) },
        ];
        let flags = check(&shots, &AssetLibrary::default());
        assert!(flags.iter().any(|f| f.kind == FlagKind::Size && f.characters == vec!["A".to_string()]), "expected Size, got {flags:?}");
    }

    #[test]
    fn size_silent_when_consistent() {
        let shots = vec![
            Shot { scene: 1, shot: 1, frame: 0, document: two_character_scene(100.0, 100.0) },
            Shot { scene: 1, shot: 2, frame: 0, document: two_character_scene(105.0, 100.0) },
        ];
        let flags = check(&shots, &AssetLibrary::default());
        assert!(flags.iter().all(|f| f.kind != FlagKind::Size), "did not expect Size, got {flags:?}");
    }
}
