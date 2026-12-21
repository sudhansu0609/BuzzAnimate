//! **Lining up the poses of a symbol set** (user 2026-12-21: "make sure all the
//! poses inside a cast character are of same size, at the same place and same
//! pivot point"). Here, not in the app, so the Properties panel can run it the
//! moment a pose is included.

use std::sync::Arc;

use buzz_geom::{Affine, Point, Rect};

use crate::{Scene, SymbolId};

/// The box a pose symbol's artwork fills at `frame` (followers carrying what
/// they inherit), the one the pose switch measures too.
pub fn pose_box(scene: &Scene, symbol: SymbolId, frame: u32) -> Option<Rect> {
    let sym = scene.library().get(symbol)?;
    let mut out: Option<Rect> = None;
    for l in sym.layers.iter() {
        let inherited = sym.layers.inherited_transform(l.id, frame);
        for o in l.frames.objects_at(frame) {
            if !o.visible {
                continue;
            }
            let r = crate::object::transform_rect(inherited, scene.resolved_bounds(o));
            if r.width() <= 0.0 && r.height() <= 0.0 {
                continue;
            }
            out = Some(out.map_or(r, |u| u.union(r)));
        }
    }
    out
}

/// Move and scale everything a pose symbol holds by `m` (every layer, every
/// key, the recorded rest poses): followers inherit motion, so all of them must
/// be carried, not only the roots.
pub fn transform_pose(scene: &mut Scene, symbol: SymbolId, m: Affine) {
    let Some(layers) = scene.library_mut().layers_mut(symbol) else {
        return;
    };
    let ids: Vec<crate::LayerId> = layers.iter().map(|l| l.id).collect();
    for id in ids {
        layers.update(id, |layer| {
            let keys: Vec<u32> = layer.frames.keyframes().iter().map(|k| k.start).collect();
            for start in keys {
                let moved: Vec<Arc<crate::Object>> = layer
                    .frames
                    .keyframes()
                    .iter()
                    .find(|k| k.start == start)
                    .map(|k| {
                        k.objects
                            .iter()
                            .map(|o| {
                                let mut c = (**o).clone();
                                c.transform = m * c.transform;
                                Arc::new(c)
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                layer.frames.set_objects(start, moved);
            }
            if let Some(rest) = layer.rest_pose {
                layer.rest_pose = Some(m * rest);
            }
        });
    }
}

/// **Make every pose of a combined character as tall as its main pose, standing
/// on the same ground point** (the main pose's feet: bottom centre of its box).
/// Returns `(pose name, scale applied)` for each pose touched; a pose already
/// at that size and place is left alone, so running it again changes nothing.
pub fn normalise_poses(scene: &mut Scene, main: SymbolId) -> Vec<(String, f64)> {
    line_up_core(scene, main, false)
}

/// **Line up the set owned by `owner` without changing any frame already
/// animated** (user 2026-12-21): the same height and feet as
/// [`normalise_poses`], and every instance of a pose that moved, on the stage
/// and inside other symbols, on every key, is carried back by the same move
/// (`transform * m.inverse()`, a stored pivot `m * pivot`), so the picture is
/// the one it was. Idempotent: a set already lined up is not touched.
pub fn line_up_set(scene: &mut Scene, owner: SymbolId) -> Vec<(String, f64)> {
    line_up_core(scene, owner, true)
}

/// [`line_up_set`] for every set in the document (the owners: symbols that hold
/// a set). Returns what moved, across all.
pub fn line_up_all_sets(scene: &mut Scene) -> Vec<(String, f64)> {
    let owners: Vec<SymbolId> = scene.library().iter().filter(|s| !s.set.is_empty()).map(|s| s.id).collect();
    owners.into_iter().flat_map(|o| line_up_set(scene, o)).collect()
}

fn line_up_core(scene: &mut Scene, main: SymbolId, keep_picture: bool) -> Vec<(String, f64)> {
    let Some(target) = pose_box(scene, main, 0) else {
        return Vec::new();
    };
    let feet = Point::new(target.center().x, target.y1);
    let mut done = Vec::new();
    for pose in scene.library().symbol_set(main) {
        if pose == main {
            continue;
        }
        let Some(b) = pose_box(scene, pose, 0) else {
            continue;
        };
        if b.height() < 1e-6 {
            continue;
        }
        let scale = target.height() / b.height();
        let there = Point::new(b.center().x, b.y1);
        if (scale - 1.0).abs() < 0.005 && (there - feet).hypot() < 0.5 {
            continue;
        }
        let m = Affine::translate(feet.to_vec2()) * Affine::scale(scale) * Affine::translate((-there.x, -there.y));
        transform_pose(scene, pose, m);
        if keep_picture {
            carry_instances_back(scene, pose, m);
        }
        done.push((scene.library().get(pose).map(|s| s.name.clone()).unwrap_or_default(), scale));
    }
    done
}

/// Every instance of `pose`, on every stage layer and inside every library
/// symbol, on every key, takes `m` back out: what the pose draws moved by `m`,
/// so the instance moves by its inverse and keeps the same picture.
fn carry_instances_back(scene: &mut Scene, pose: SymbolId, m: Affine) {
    let back = m.inverse();
    let fix = |layer: &mut crate::Layer| {
        let keys: Vec<u32> = layer.frames.keyframes().iter().map(|k| k.start).collect();
        for start in keys {
            let Some(objects) = layer.frames.keyframes().iter().find(|k| k.start == start).map(|k| k.objects.clone()) else {
                continue;
            };
            if !objects.iter().any(|o| o.instance().is_some_and(|i| i.symbol == pose)) {
                continue;
            }
            let moved: Vec<Arc<crate::Object>> = objects
                .iter()
                .map(|o| {
                    if !o.instance().is_some_and(|i| i.symbol == pose) {
                        return Arc::clone(o);
                    }
                    let mut c = (**o).clone();
                    c.transform *= back;
                    c.pivot = c.pivot.map(|p| m * p);
                    Arc::new(c)
                })
                .collect();
            layer.frames.set_objects(start, moved);
        }
    };
    let stage: Vec<crate::LayerId> = scene.layers().iter().map(|l| l.id).collect();
    for id in stage {
        scene.update_layer(id, |l| fix(l));
    }
    let symbols: Vec<SymbolId> = scene.library().iter().map(|s| s.id).collect();
    for sym in symbols {
        let Some(layers) = scene.library_mut().layers_mut(sym) else { continue };
        let ids: Vec<crate::LayerId> = layers.iter().map(|l| l.id).collect();
        for id in ids {
            layers.update(id, |l| fix(l));
        }
    }
}
