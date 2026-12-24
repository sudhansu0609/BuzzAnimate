//! **The Shadow layer's properties** (user 2026-11-28): click the Shadow row
//! in the timeline and the Properties panel lists every object on the stage
//! at the playhead, each with its own shadow — on or off, which way it falls,
//! how long, its offset, scale and skew about the object's feet, how soft,
//! how dark and what colour. A change is keyed the way the camera's is: at
//! the playhead with auto-keyframe on, else on the key before it.

use buzz_scene::{ObjectId, ObjectShadow, ShadowCasters};
use egui::{RichText, Ui};

/// One object on the stage, as the panel lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct ShadowEntry {
    pub object: ObjectId,
    /// What it is called: its symbol's name, else its layer's.
    pub name: String,
    /// Its shadow at the playhead; `None` when it has none.
    pub shadow: Option<ObjectShadow>,
    /// With no entry it still casts the default shadow (user 2026-12-16: "all
    /// objects will have shadow on by default"): the panel shows it as on.
    pub default_on: bool,
}

/// What the panel was asked to do this frame.
#[derive(Debug, Clone, PartialEq)]
pub enum ShadowEdit {
    /// One object's shadow, as it is to be.
    Set(ObjectId, ObjectShadow),
    /// Every listed object's shadow on (those without one get the default),
    /// or every one off.
    All(bool),
    /// What casts a shadow without being switched on by hand.
    Casters(ShadowCasters),
}

/// Draw the panel. `keyed_here`: the Shadow row has a key at the playhead;
/// `auto_key`: a change keys the playhead. `light`: the name of the real light
/// throwing a shadow at the playhead, if one does (user 2026-12-17: the row's
/// shadows follow it). `picked`: the shadow picked on the stage; its section is
/// opened when the pick changes.
pub fn shadow_panel(
    ui: &mut Ui,
    entries: &[ShadowEntry],
    casters: ShadowCasters,
    locked: bool,
    keyed_here: bool,
    auto_key: bool,
    light: Option<&str>,
    picked: Option<ObjectId>,
) -> Option<ShadowEdit> {
    let mut edit = None;
    ui.heading("Object Shadows");
    ui.label(
        RichText::new(if locked {
            "The Shadow row is locked \u{2014} unlock it to change the shadows."
        } else if keyed_here {
            "Changes here edit the shadow keyframe at the playhead."
        } else if auto_key {
            "Changes here add a shadow keyframe at the playhead."
        } else {
            "Auto Keyframe is off: changes edit the shadow keyframe before the playhead."
        })
        .small()
        .weak(),
    );
    ui.add_space(4.0);
    ui.add_enabled_ui(!locked, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label("Shadows for");
            for choice in ShadowCasters::ALL {
                if ui.selectable_label(casters == choice, choice.label()).on_hover_text(choice.description()).clicked()
                    && casters != choice
                {
                    edit = Some(ShadowEdit::Casters(choice));
                }
            }
        });
    });
    ui.add_space(4.0);
    if entries.is_empty() {
        ui.label(RichText::new("Nothing on the stage at this frame.").weak());
        return edit;
    }
    ui.add_enabled_ui(!locked, |ui| {
        ui.horizontal(|ui| {
            if ui.button("All on").clicked() {
                edit = Some(ShadowEdit::All(true));
            }
            if ui.button("All off").clicked() {
                edit = Some(ShadowEdit::All(false));
            }
        });
        ui.separator();
        for entry in entries {
            let mut shadow = entry.shadow.unwrap_or(ObjectShadow { on: entry.default_on, ..ObjectShadow::default() });
            let before = shadow;
            let id = ui.make_persistent_id(("shadow-entry", entry.object.0));
            let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
            if picked == Some(entry.object) {
                // Opened once per pick, so it can still be closed by hand.
                let seen = egui::Id::new("shadow-panel-opened-for");
                if ui.ctx().data(|d| d.get_temp::<ObjectId>(seen)) != picked {
                    state.set_open(true);
                    ui.ctx().data_mut(|d| d.insert_temp(seen, entry.object));
                }
            }
            state
                .show_header(ui, |ui| {
                    ui.checkbox(&mut shadow.on, "").on_hover_text("This object casts its shadow");
                    ui.label(&entry.name);
                })
                .body(|ui| {
                    ui.add_enabled_ui(shadow.on, |ui| shadow_controls(ui, &mut shadow, entry.object, light));
                });
            if shadow != before {
                edit = Some(ShadowEdit::Set(entry.object, shadow));
            }
        }
    });
    edit
}

/// The numbers of one shadow.
fn shadow_controls(ui: &mut Ui, shadow: &mut ObjectShadow, object: ObjectId, light: Option<&str>) {
    ui.checkbox(&mut shadow.follow_light, "Follows the light")
        .on_hover_text("Throws the same shadow the light does, and moves with it; the controls below then adjust it");
    // Only while a light really throws one: the direction, length and fall
    // are the light's (user 2026-12-17).
    let following = shadow.follow_light.then_some(light).flatten();
    egui::Grid::new(("shadow-grid", object.0)).num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
        ui.label("Falls on");
        ui.add_enabled_ui(following.is_none(), |ui| ui.horizontal(|ui| {
            ui.selectable_value(&mut shadow.surface, buzz_light::ShadowFall::Ground, "Ground");
            ui.selectable_value(&mut shadow.surface, buzz_light::ShadowFall::Wall, "Wall");
            if let Some(name) = following {
                ui.label(RichText::new(format!("from {name}")).weak());
            }
        }))
        .response
        .on_hover_text(
            "Ground: laid on the floor from the feet. Wall: upright, moved along Direction by Length \u{d7} height.",
        );
        ui.end_row();

        ui.label("Direction");
        let mut angle = shadow.angle.rem_euclid(360.0);
        if ui
            .add_enabled(following.is_none(), egui::DragValue::new(&mut angle).speed(1.0).range(0.0..=360.0).suffix("\u{b0}"))
            .on_hover_text("Which way it falls: 0\u{b0} right, 90\u{b0} down towards you, 180\u{b0} left")
            .changed()
        {
            shadow.angle = angle;
        }
        ui.end_row();

        ui.label("Length");
        let mut length = shadow.length * 100.0;
        if ui
            .add_enabled(following.is_none(), egui::DragValue::new(&mut length).speed(1.0).range(0.0..=300.0).suffix("%"))
            .on_hover_text("As a share of the object's height")
            .changed()
        {
            shadow.length = length / 100.0;
        }
        ui.end_row();

        ui.label("Offset");
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut shadow.offset.x).speed(0.5).prefix("x "));
            ui.add(egui::DragValue::new(&mut shadow.offset.y).speed(0.5).prefix("y "));
        });
        ui.end_row();

        ui.label("Scale");
        ui.horizontal(|ui| {
            let mut sx = shadow.scale_x * 100.0;
            let mut sy = shadow.scale_y * 100.0;
            if ui.add(egui::DragValue::new(&mut sx).speed(1.0).range(1.0..=1000.0).prefix("w ").suffix("%")).changed() {
                shadow.scale_x = sx / 100.0;
            }
            if ui.add(egui::DragValue::new(&mut sy).speed(1.0).range(1.0..=1000.0).prefix("h ").suffix("%")).changed() {
                shadow.scale_y = sy / 100.0;
            }
        });
        ui.end_row();

        ui.label("Skew");
        ui.add(egui::DragValue::new(&mut shadow.skew).speed(0.5).range(-80.0..=80.0).suffix("\u{b0}"));
        ui.end_row();

        ui.label("Softness");
        ui.add(egui::DragValue::new(&mut shadow.softness).speed(0.25).range(0.0..=100.0))
            .on_hover_text("How soft its edge is: the blur, in stage units");
        ui.end_row();

        ui.label("Darkness");
        if let Some(name) = following {
            // A multiple of the light's own strength: 1 is as dark as it.
            ui.add(egui::DragValue::new(&mut shadow.light_strength).speed(0.01).range(0.0..=2.0).prefix(format!("\u{d7} {name} ")));
        } else {
            let mut dark = shadow.darkness * 100.0;
            if ui.add(egui::DragValue::new(&mut dark).speed(1.0).range(0.0..=100.0).suffix("%")).changed() {
                shadow.darkness = dark / 100.0;
            }
        }
        ui.end_row();

        ui.label("Colour");
        let [r, g, b, _] = shadow.color.to_rgba8().to_u8_array();
        let mut rgb = [r, g, b];
        if ui.color_edit_button_srgb(&mut rgb).changed() {
            shadow.color = peniko::Color::from_rgb8(rgb[0], rgb[1], rgb[2]);
        }
        ui.end_row();
    });
    if ui.small_button("Reset").on_hover_text("Back to the default shadow").clicked() {
        *shadow = ObjectShadow::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(entries: &[ShadowEntry], locked: bool) -> Option<ShadowEdit> {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut out = None;
        let _ = ctx.run_ui(Default::default(), |ui| {
            out = shadow_panel(ui, entries, ShadowCasters::default(), locked, false, true, None, None);
        });
        out
    }

    /// An empty stage (frame with nothing on it) lists nothing and asks for
    /// no edit, locked or not.
    #[test]
    fn empty_stage_asks_for_nothing() {
        assert_eq!(run(&[], false), None);
        assert_eq!(run(&[], true), None);
    }

    /// Merely drawing the panel (no clicks, no typing) never produces an
    /// edit — a change is only reported when a control actually changed the
    /// shadow, so opening the panel cannot dirty the document or key the
    /// Shadow row. Entries with and without a shadow both hold.
    #[test]
    fn drawing_alone_makes_no_edit() {
        let entries = [
            ShadowEntry { object: ObjectId(1), name: "Raju".into(), shadow: Some(ObjectShadow::default()), default_on: true },
            ShadowEntry { object: ObjectId(2), name: "Tree".into(), shadow: None, default_on: false },
        ];
        assert_eq!(run(&entries, false), None);
        assert_eq!(run(&entries, true), None);
    }

    /// An object with no entry is listed as on when it casts by default, off
    /// when it does not (a background), either way with the default numbers.
    #[test]
    fn missing_shadow_reads_as_default_on_with_default_numbers() {
        let entry = ShadowEntry { object: ObjectId(3), name: "x".into(), shadow: None, default_on: true };
        let shown = entry.shadow.unwrap_or(ObjectShadow { on: entry.default_on, ..ObjectShadow::default() });
        assert!(shown.on);
        assert_eq!(shown, ObjectShadow::default());
        let bg = ShadowEntry { default_on: false, ..entry };
        let shown = bg.shadow.unwrap_or(ObjectShadow { on: bg.default_on, ..ObjectShadow::default() });
        assert!(!shown.on);
        assert_eq!(ObjectShadow { on: true, ..shown }, ObjectShadow::default());
    }
}
