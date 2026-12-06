//! Mutations that a panel's button and the AI agent's `edit_list` / dialog
//! commands both make, so there is one copy of each (docs/AI_AGENT_PLAN.md, D2).
//!
//! Each was inline in `App`'s panel code (Filters, Live Motion, Rigging, the
//! Trace Bitmap dialog) and is lifted here unchanged: same undo label, same
//! gesture handling, same status line. The panels call these; so does
//! `crate::agent`.

use buzz_scene::{Filter, LayerId, Modifier, ObjectId, ObjectKind};

use crate::editor::Editor;

impl Editor {
    // -- Filters panel ---------------------------------------------------------

    /// Apply `change` to the filter list of the selected object or the active
    /// layer, as one `doc.edit` carrying `label`. Both targets write the same
    /// `Vec`, so the whole panel is one code path with one place that decides
    /// where an edit lands.
    pub fn edit_filter_list(
        &mut self,
        target: buzz_ui::FilterTarget,
        object: Option<ObjectId>,
        layer: Option<LayerId>,
        label: &'static str,
        change: &dyn Fn(&mut Vec<Filter>),
    ) {
        match target {
            buzz_ui::FilterTarget::Object => {
                let Some(id) = object else { return };
                self.doc.edit(label, |scene| {
                    scene.update_object(id, |o| change(&mut o.filters));
                });
            }
            buzz_ui::FilterTarget::Layer => {
                let Some(id) = layer else { return };
                self.doc.edit(label, |scene| {
                    scene.update_layer(id, |l| change(&mut l.filters));
                });
            }
        }
    }

    // -- Live Motion (modifiers) -------------------------------------------------

    /// Attach a live modifier. It lives on every keyframe copy of the object
    /// (Edit-Multiple-Frames style) so it never flickers.
    pub fn add_modifier(&mut self, id: ObjectId, modifier: Modifier) {
        self.doc.edit("Add Modifier", |scene| {
            scene.update_object_across(0, u32::MAX, id, |o| o.modifiers.push(modifier));
        });
        self.doc.end_gesture();
        self.status = Some(format!("Added {}", modifier.label()));
    }

    pub fn remove_modifier(&mut self, id: ObjectId, index: usize) {
        self.doc.edit("Remove Modifier", |scene| {
            scene.update_object_across(0, u32::MAX, id, |o| {
                if index < o.modifiers.len() {
                    o.modifiers.remove(index);
                }
            });
        });
        self.doc.end_gesture();
    }

    /// Replace a modifier's parameters. No `end_gesture`: consecutive drags
    /// coalesce into one undo step; a caller that wants a step of its own ends
    /// the gesture itself.
    pub fn set_modifier(&mut self, id: ObjectId, index: usize, modifier: Modifier) {
        self.doc.edit("Edit Modifier", |scene| {
            scene.update_object_across(0, u32::MAX, id, |o| {
                if let Some(slot) = o.modifiers.get_mut(index) {
                    *slot = modifier;
                }
            });
        });
    }

    // -- Rigging panel -------------------------------------------------------------

    pub fn rig_reset_pose(&mut self, object: ObjectId) {
        self.doc.edit("Reset Pose", |scene| {
            scene.update_object(object, |target| {
                if let ObjectKind::Armature(rig) = &mut target.kind {
                    let rest = rig.armature.at_rest().pose();
                    rig.armature.set_pose(&rest);
                }
            });
        });
    }

    /// Adopting a new rest pose changes what the weights were bound against, so
    /// the artwork has to be re-bound — otherwise it would keep bending about
    /// the old skeleton.
    pub fn rig_set_rest_pose(&mut self, object: ObjectId) {
        self.doc.edit("Set Rest Pose", |scene| {
            scene.update_object(object, |target| {
                if let ObjectKind::Armature(rig) = &mut target.kind {
                    rig.armature.set_rest_here();
                    rig.rebind();
                }
            });
        });
    }

    pub fn rig_save_pose(&mut self, object: ObjectId, name: String) {
        self.doc.edit("Save Pose", |scene| {
            scene.update_object(object, |target| {
                if let ObjectKind::Armature(rig) = &mut target.kind {
                    let angles = rig.armature.pose();
                    // Saving over a name replaces it, which is what somebody
                    // typing the same name again means. A second "reach" that
                    // does not replace the first is a list that fills with
                    // near-duplicates.
                    match rig.poses.iter_mut().find(|p| p.name == name) {
                        Some(existing) => existing.angles = angles,
                        None => rig.poses.push(buzz_scene::NamedPose { name, angles }),
                    }
                }
            });
        });
    }

    pub fn rig_mirror_pose(&mut self, object: ObjectId) {
        self.doc.edit("Mirror Pose", |scene| {
            scene.update_object(object, |target| {
                if let ObjectKind::Armature(rig) = &mut target.kind {
                    let flipped = rig.armature.mirrored_pose();
                    rig.armature.set_pose(&flipped);
                }
            });
        });
    }

    /// Put a rig into one of its saved poses, optionally keying it first.
    pub fn apply_named_pose(&mut self, object: ObjectId, index: usize, key: bool) {
        if key {
            // A keyframe first, so the pose lands *on* one and the span before
            // it can tween into it. Without this, applying two poses on one
            // keyframe would simply overwrite the first.
            self.run(buzz_ui::Command::InsertKeyframe);
        }
        let label = if key { "Key Pose" } else { "Apply Pose" };
        self.doc.edit(label, |scene| {
            scene.update_object(object, |target| {
                if let ObjectKind::Armature(rig) = &mut target.kind
                    && let Some(pose) = rig.poses.get(index)
                {
                    let angles = pose.angles.clone();
                    rig.armature.set_pose(&angles);
                }
            });
        });
    }

    pub fn rig_delete_pose(&mut self, object: ObjectId, index: usize) {
        self.doc.edit("Delete Pose", |scene| {
            scene.update_object(object, |target| {
                if let ObjectKind::Armature(rig) = &mut target.kind
                    && index < rig.poses.len()
                {
                    rig.poses.remove(index);
                }
            });
        });
    }

    /// Weights were computed against a skeleton that no longer exists, so the
    /// artwork is re-bound — otherwise it would keep bending about a bone that
    /// has gone.
    pub fn rig_delete_bone(&mut self, object: ObjectId, bone: usize) {
        self.doc.edit("Delete Bone", |scene| {
            scene.update_object(object, |target| {
                if let ObjectKind::Armature(rig) = &mut target.kind
                    && rig.armature.remove_bone(bone)
                {
                    rig.rebind();
                }
            });
        });
    }

    /// Point a bone at a different parent (`None` makes it a root). Returns
    /// `false` when it was refused — the only reason is a cycle — having said so
    /// on the status line.
    pub fn rig_reparent_bone(&mut self, object: ObjectId, bone: usize, parent: Option<usize>) -> bool {
        let mut refused = false;
        self.doc.edit("Reparent Bone", |scene| {
            scene.update_object(object, |target| {
                if let ObjectKind::Armature(rig) = &mut target.kind {
                    if rig.armature.reparent_bone(bone, parent) {
                        rig.rebind();
                    } else {
                        refused = true;
                    }
                }
            });
        });
        if refused {
            // Said rather than silently ignored: the only reason to refuse is a
            // cycle, and "nothing happened" is indistinguishable from a broken
            // control.
            self.status = Some("A bone cannot hang off itself or off one of its own children".into());
        }
        !refused
    }

    // -- Trace Bitmap dialog -------------------------------------------------------

    /// The dialog's Trace button: remember the options, then trace the selection.
    pub fn confirm_trace_options(&mut self, options: buzz_scene::TraceOptions) {
        self.trace_dialog = None;
        self.workspace.trace = options;
        self.workspace.save();
        self.trace_in_background(options);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use buzz_geom::{Rect, Shape as _};
    use buzz_scene::{FilterKind, Quality, ShapeData};
    use peniko::Color;

    fn blur() -> Filter {
        Filter::new(FilterKind::Blur { x: 4.0, y: 4.0, quality: Quality::Low })
    }

    fn wiggle(amplitude: f64) -> Modifier {
        Modifier::Wiggle { amplitude, frequency: 1.0 }
    }

    /// An editor with one shape on the first layer, held across frames 0..=20.
    fn with_shape() -> (Editor, LayerId, ObjectId) {
        let mut e = Editor::default();
        let layer = e.doc.scene().layers().iter().next().expect("a default layer").id;
        let mut id = None;
        e.doc.edit("Add Shape", |scene| {
            id = scene.add_shape(
                layer,
                ShapeData::filled(Rect::new(-5.0, -5.0, 5.0, 5.0).to_path(1e-9), Color::WHITE),
            );
            scene.update_layer(layer, |l| {
                l.frames.insert_frame(20);
            });
        });
        (e, layer, id.expect("a shape"))
    }

    fn modifiers_at(e: &Editor, layer: LayerId, id: ObjectId, frame: u32) -> Vec<Modifier> {
        e.doc
            .scene()
            .layers()
            .get(layer)
            .unwrap()
            .frames
            .resolved_at(frame)
            .iter()
            .find(|o| o.id == id)
            .map(|o| o.modifiers.clone())
            .unwrap_or_default()
    }

    fn object_filters(e: &Editor, layer: LayerId, id: ObjectId) -> usize {
        e.doc
            .scene()
            .layers()
            .get(layer)
            .unwrap()
            .frames
            .resolved_at(0)
            .iter()
            .find(|o| o.id == id)
            .map(|o| o.filters.len())
            .unwrap()
    }

    /// The Filters panel edits the selected object when its target is Object:
    /// an animator adding a blur to one drawing must not blur the whole layer.
    #[test]
    fn filter_edit_on_object_target_touches_only_the_object() {
        let (mut e, layer, id) = with_shape();
        e.edit_filter_list(buzz_ui::FilterTarget::Object, Some(id), Some(layer), "Add Filter", &|f| f.push(blur()));
        assert_eq!(object_filters(&e, layer, id), 1);
        assert!(e.doc.scene().layers().get(layer).unwrap().filters.is_empty());
    }

    /// With the Layer target the same edit lands on the layer's filter list, not
    /// the object's: one code path, one place that decides where an edit goes.
    #[test]
    fn filter_edit_on_layer_target_touches_only_the_layer() {
        let (mut e, layer, id) = with_shape();
        e.edit_filter_list(buzz_ui::FilterTarget::Layer, Some(id), Some(layer), "Add Filter", &|f| f.push(blur()));
        assert_eq!(e.doc.scene().layers().get(layer).unwrap().filters.len(), 1);
        assert_eq!(object_filters(&e, layer, id), 0);
    }

    /// With nothing selected (no object / no layer) the Filters panel must do
    /// nothing at all, including not leaving an empty undo step behind.
    #[test]
    fn filter_edit_with_no_target_is_a_no_op() {
        let (mut e, _layer, _id) = with_shape();
        let depth = e.doc.can_undo();
        let before = e.doc.scene().clone();
        e.edit_filter_list(buzz_ui::FilterTarget::Object, None, None, "Add Filter", &|f| f.push(blur()));
        e.edit_filter_list(buzz_ui::FilterTarget::Layer, None, None, "Add Filter", &|f| f.push(blur()));
        assert_eq!(e.doc.can_undo(), depth);
        assert_eq!(*e.doc.scene(), before);
    }

    /// A Live Motion modifier lives on every keyframe copy of the object, so an
    /// animator who adds a wiggle never sees it vanish on a later key.
    #[test]
    fn add_modifier_lands_on_every_keyframe_copy() {
        let (mut e, layer, id) = with_shape();
        e.doc.edit("Key", |scene| {
            scene.update_layer(layer, |l| {
                l.frames.insert_keyframe(10);
            });
        });
        e.add_modifier(id, wiggle(3.0));
        assert_eq!(modifiers_at(&e, layer, id, 0), vec![wiggle(3.0)]);
        assert_eq!(modifiers_at(&e, layer, id, 10), vec![wiggle(3.0)]);
        assert_eq!(modifiers_at(&e, layer, id, 20), vec![wiggle(3.0)]);
        assert_eq!(e.status.as_deref(), Some("Added Wiggle"));
    }

    /// Removing by index removes exactly that modifier everywhere, and an index
    /// past the end is ignored rather than panicking.
    #[test]
    fn remove_modifier_by_index_and_out_of_range_is_ignored() {
        let (mut e, layer, id) = with_shape();
        e.add_modifier(id, wiggle(1.0));
        e.add_modifier(id, wiggle(2.0));
        e.remove_modifier(id, 7);
        assert_eq!(modifiers_at(&e, layer, id, 0).len(), 2);
        e.remove_modifier(id, 0);
        assert_eq!(modifiers_at(&e, layer, id, 20), vec![wiggle(2.0)]);
    }

    /// Editing a modifier replaces its parameters in place; a stale index is a
    /// no-op instead of appending or panicking.
    #[test]
    fn set_modifier_replaces_in_place_and_ignores_bad_index() {
        let (mut e, layer, id) = with_shape();
        e.add_modifier(id, wiggle(1.0));
        e.set_modifier(id, 0, wiggle(9.0));
        e.set_modifier(id, 5, wiggle(100.0));
        assert_eq!(modifiers_at(&e, layer, id, 0), vec![wiggle(9.0)]);
    }

    /// Rigging actions on an object that is not a rig leave the document as it
    /// was: a stray click on a non-rig must not corrupt the scene.
    #[test]
    fn rig_actions_on_a_non_rig_change_nothing() {
        let (mut e, _layer, id) = with_shape();
        let before = format!("{:?}", e.doc.scene().layers());
        e.rig_save_pose(id, "reach".into());
        e.rig_delete_pose(id, 0);
        e.rig_delete_bone(id, 0);
        e.rig_mirror_pose(id);
        e.rig_reset_pose(id);
        assert_eq!(format!("{:?}", e.doc.scene().layers()), before);
    }
}
