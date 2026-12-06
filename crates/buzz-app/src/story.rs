//! The Story panel, on the editor's document.
//!
//! The thinking is all in `buzz-act`, which knows nothing about documents, undo
//! or panels; the panel is all in `buzz-ui`, which knows nothing about staging.
//! This is the strip of wiring between them — the same arrangement
//! [`crate::staging`] has, and for the same reason.

use buzz_act::SceneRecipe;
use buzz_act::scenery::{Scenery, SceneryArt, SceneryPart};
use buzz_scene::SymbolId;

use crate::editor::Editor;

/// The panel's scenery, as the staging crate's.
pub fn scenery_of(choice: buzz_ui::SceneryChoice) -> Scenery {
    match choice {
        buzz_ui::SceneryChoice::Bare => Scenery::Bare,
        buzz_ui::SceneryChoice::Forest => Scenery::Forest,
        buzz_ui::SceneryChoice::Village => Scenery::Village,
        buzz_ui::SceneryChoice::City => Scenery::City,
        buzz_ui::SceneryChoice::Meadow => Scenery::Meadow,
        buzz_ui::SceneryChoice::Waterside => Scenery::Waterside,
    }
}

/// The panel's part, as the staging crate's.
pub fn part_of(choice: buzz_ui::SceneryPartChoice) -> SceneryPart {
    match choice {
        buzz_ui::SceneryPartChoice::Trees => SceneryPart::Trees,
        buzz_ui::SceneryPartChoice::Grass => SceneryPart::Grass,
        buzz_ui::SceneryPartChoice::Buildings => SceneryPart::Buildings,
        buzz_ui::SceneryPartChoice::Lamps => SceneryPart::Lamps,
    }
}

/// What a set from the user's assets came out as, for a status line.
pub(crate) fn set_note(dressed: &crate::asset_sets::Dressed) -> String {
    if dressed.needs_procedural() {
        format!(" \u{2014} nothing in your assets fitted ({})", dressed.plan.notes.join("; "))
    } else {
        format!(" \u{2014} set from your assets: {}", dressed.summary())
    }
}

impl Editor {
    /// The asset index sets are dressed from, when **Use my assets** is on
    /// and the library has one.
    pub(crate) fn set_index(&self, use_my_assets: bool) -> Option<buzz_ai::asset_index::AssetIndex> {
        if use_my_assets && crate::asset_sets::has_index(&self.assets) {
            crate::asset_sets::index_for(&self.assets)
        } else {
            None
        }
    }

    /// Everything the Story panel needs to draw: the shot list, with the words
    /// each shot was made from.
    pub fn shot_summaries(&self) -> Vec<buzz_ui::ShotSummary> {
        let names = self.doc.scene_names();
        self.doc
            .film()
            .iter()
            .enumerate()
            .map(|(i, scene)| buzz_ui::ShotSummary {
                name: names
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| format!("Scene {}", i + 1)),
                brief: scene.brief().to_string(),
                frames: scene.frame_count(),
                layers: scene.stage_layers().len(),
            })
            .collect()
    }

    /// The library, as the panel offers it for the scenery parts.
    ///
    /// The document's own timeline, not whatever symbol happens to be open:
    /// choosing a tree is a choice about the film.
    pub fn library_choices(&self) -> Vec<(u64, String)> {
        self.doc
            .scene()
            .library()
            .iter()
            .map(|symbol| (symbol.id.0, symbol.name.clone()))
            .collect()
    }

    /// The drawings chosen for each part, as the staging crate wants them.
    ///
    /// A symbol that has since been deleted is dropped rather than carried as a
    /// dangling id: the part falls back to the brush, which is the honest
    /// answer and is what the panel will show on its next frame.
    pub fn scenery_art(&self, state: &buzz_ui::StoryState) -> SceneryArt {
        let library = self.doc.scene().library();
        let mut art = SceneryArt::default();
        for part in buzz_ui::SceneryPartChoice::ALL {
            let chosen = state
                .art_for(part)
                .map(SymbolId)
                .filter(|id| library.get(*id).is_some());
            art.set(part_of(part), chosen);
        }
        art
    }

    /// **Set the scene from the Story panel.**
    ///
    /// The same call the dialog made, taking the panel's own settings. One
    /// edit, so a set an animator does not like is one press to take back.
    pub fn story_set_scene(&mut self, state: &buzz_ui::StoryState) {
        let index = self.set_index(state.use_my_assets);
        let words = scenery_of(state.scenery);
        let recipe = SceneRecipe {
            setting: crate::staging::setting_of(state.setting),
            cast: state.cast,
            horizon: state.horizon,
            figure_scale: state.figure_scale,
            lit: state.lit,
            frames: state.frames,
            clouds: state.clouds,
            water: state.water,
        };
        let mut message = String::new();
        let assets = &self.assets;
        self.doc.edit("Set the Scene", |scene| {
            let built = buzz_act::stage_scene(scene, &recipe);
            message = built.message.clone();
            // **Use my assets** (AS3): the set dressed from the library.
            if let Some(index) = &index {
                let stage = scene.stage().stage_rect();
                let marks = built
                    .cast
                    .iter()
                    .filter_map(|(_, id)| buzz_act::layer_rig::placement(scene, *id))
                    .map(|p| (p.as_coeffs()[4] - stage.x0) / stage.width().max(1e-6))
                    .collect();
                let request = buzz_act::SetRequest {
                    setting: recipe.setting,
                    scenery: words,
                    text: String::new(),
                    horizon: recipe.horizon,
                    backdrop: built.backdrop,
                    ground: built.ground,
                    marks,
                };
                let dressed = crate::asset_sets::dress_request(scene, assets, index, &request);
                message.push_str(&set_note(&dressed));
            }
        });
        self.doc.end_gesture();
        self.status = Some(message);
    }

    /// **Lay the chosen scenery into the shot that is open.**
    ///
    /// The horizon comes from the panel rather than from the set that is
    /// already there, because the two are set together and a treeline laid at a
    /// different horizon from the ground it stands on is the one mistake worth
    /// designing out.
    ///
    /// The backdrop is found by name, which is what `Set the Scene` calls it.
    /// Without one the scenery still lands, at the front — a shot with no sky
    /// has nothing to go behind.
    pub fn story_lay_scenery(&mut self, state: &buzz_ui::StoryState) -> usize {
        let what = scenery_of(state.scenery);
        if what == Scenery::Bare {
            self.status = Some("Bare scenery has nothing to lay".into());
            return 0;
        }
        let art = self.scenery_art(state);
        let stage = self.doc.scene().stage().stage_rect();
        let horizon_y = stage.y0 + stage.height() * state.horizon.clamp(0.15, 0.95);
        let backdrop = self
            .doc
            .scene()
            .stage_layers()
            .iter()
            .find(|l| l.name == "Sky")
            .map(|l| l.id);

        let mut report = buzz_act::scenery::SceneryReport::default();
        self.doc.edit("Lay Scenery", |scene| {
            report = buzz_act::scenery::lay_with(scene, what, horizon_y, backdrop, &art);
        });
        self.doc.end_gesture();

        let own = art.is_empty();
        self.status = Some(format!(
            "{}: {} piece(s) on {} layer(s){}",
            what.label(),
            report.pieces,
            report.layers.len(),
            if own { "" } else { ", from your own drawings" },
        ));
        report.pieces
    }

    /// **Direct the panel's draft into the shot that is open.**
    ///
    /// Replaces it: directing is how that shot is built, and laying a second
    /// staged scene over the first is never what re-directing means.
    pub fn story_direct(&mut self, state: &mut buzz_ui::StoryState) {
        let story = state.draft.clone();
        let index = self.set_index(state.use_my_assets);
        let assets = &self.assets;
        let mut note = String::new();
        let mut outcome: Option<Result<buzz_act::DirectedScene, buzz_act::DirectError>> = None;
        self.doc.edit("Direct", |scene| {
            *scene = buzz_scene::Scene::default();
            outcome = Some(match &index {
                Some(index) => {
                    let mut dress = |scene: &mut buzz_scene::Scene, request: &buzz_act::SetRequest| {
                        let dressed = crate::asset_sets::dress_request(scene, assets, index, request);
                        note = set_note(&dressed);
                        !dressed.needs_procedural()
                    };
                    buzz_act::direct_dressed(scene, &story, Some(&mut dress))
                }
                None => buzz_act::direct(scene, &story),
            });
        });

        match outcome {
            Some(Ok(mut directed)) => {
                directed.message.push_str(&note);
                // L3 auto-tidy (`Workspace::auto_tidy_layers`), folded into the
                // "Direct" step so one undo still takes the shot back.
                if let Some(tidied) = self.auto_tidy_into_step("Direct") {
                    directed.message.push_str(&tidied);
                }
                self.doc.end_gesture();
                let at = self.doc.active_scene();
                let title = buzz_act::split_shots(&story)
                    .first()
                    .map(|s| s.title.clone())
                    .unwrap_or_else(|| format!("Scene {}", at + 1));
                self.doc.rename_scene(at, title);
                state.ignored = directed.ignored.clone();
                state.report = Some(directed.message.clone());
                state.draft_from = Some(at);
                self.status = Some(directed.message);
                self.after_context_change();
            }
            Some(Err(e)) => {
                // Nothing was built, so nothing is kept — the shot is left
                // exactly as it was rather than as an empty scene.
                self.doc.undo();
                self.doc.end_gesture();
                state.report = Some(format!("{e}"));
                self.status = Some(format!("{e}"));
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use buzz_scene::SymbolKind;
    use buzz_ui::{SceneryChoice, SceneryPartChoice, StoryState};

    fn slot(part: SceneryPartChoice) -> usize {
        SceneryPartChoice::ALL.iter().position(|p| *p == part).unwrap()
    }

    /// Every scenery the panel offers maps to the staging crate's scenery of the
    /// same name: a "Forest" button must never lay a village.
    #[test]
    fn every_panel_scenery_maps_to_the_scenery_of_the_same_label() {
        for choice in SceneryChoice::ALL {
            assert_eq!(scenery_of(choice).label(), choice.label());
        }
    }

    /// Likewise each scenery part (Trees, Grass, Buildings, Lamps) maps to its
    /// namesake, so a chosen drawing for "Lamps" is not used as grass.
    #[test]
    fn every_panel_part_maps_to_the_part_of_the_same_label() {
        for choice in SceneryPartChoice::ALL {
            assert_eq!(part_of(choice).label(), choice.label());
        }
    }

    /// When nothing in the user's assets fitted, the status line says so and
    /// quotes the planner's notes; otherwise it reports what was placed.
    #[test]
    fn set_note_says_when_nothing_fitted() {
        let dressed = crate::asset_sets::Dressed::default();
        assert!(dressed.needs_procedural());
        let note = set_note(&dressed);
        assert!(note.contains("nothing in your assets fitted"), "{note}");
    }

    /// A sky alone is not a dressed set: the procedural scenery must still be
    /// laid, so a sky-only placement still counts as needing procedural scenery.
    #[test]
    fn a_sky_alone_still_needs_procedural_scenery() {
        let dressed = crate::asset_sets::Dressed {
            placed: vec!["sky - Dusk".into()],
            ..Default::default()
        };
        assert!(dressed.needs_procedural());
    }

    /// Choosing a drawing that has since been deleted from the library must
    /// fall back to the brush rather than carry a dangling id into staging.
    #[test]
    fn scenery_art_drops_deleted_symbols_and_keeps_live_ones() {
        let mut e = Editor::default();
        let mut tree = None;
        e.doc.edit("Add", |scene| tree = Some(scene.add_symbol("Tree", SymbolKind::Graphic, None)));
        let tree = tree.unwrap();

        let mut state = StoryState::default();
        state.art[slot(SceneryPartChoice::Trees)] = tree.0;
        state.art[slot(SceneryPartChoice::Lamps)] = 9_999_999; // never existed
        let art = e.scenery_art(&state);
        assert_eq!(art.get(SceneryPart::Trees), Some(tree));
        assert_eq!(art.get(SceneryPart::Lamps), None);
        assert_eq!(art.get(SceneryPart::Grass), None);
        assert!(StoryState::default().art_for(SceneryPartChoice::Trees).is_none());
    }

    /// The panel's drawing pickers list the document's library by id and name.
    #[test]
    fn library_choices_lists_every_symbol() {
        let mut e = Editor::default();
        assert!(e.library_choices().is_empty());
        e.doc.edit("Add", |scene| {
            scene.add_symbol("Oak", SymbolKind::Graphic, None);
            scene.add_symbol("Oak", SymbolKind::MovieClip, None);
        });
        let choices = e.library_choices();
        assert_eq!(choices.len(), 2);
        // Duplicate names are made unique, so the picker never shows two alike.
        assert_ne!(choices[0].1, choices[1].1);
        assert!(choices.iter().all(|(id, name)| *id != 0 && name.starts_with("Oak")));
    }

    /// The shot list reports one row per scene, with its frame count and the
    /// words it was made from; a fresh film is a single shot.
    #[test]
    fn shot_summaries_has_a_row_per_scene() {
        let mut e = Editor::default();
        let rows = e.shot_summaries();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].brief.is_empty());
        e.doc.add_scene();
        assert_eq!(e.shot_summaries().len(), 2);
    }

    /// "Bare" scenery has nothing to lay: nothing is added, nothing is undoable,
    /// and the status line explains why instead of staying silent.
    #[test]
    fn laying_bare_scenery_does_nothing_and_says_so() {
        let mut e = Editor::default();
        let state = StoryState { scenery: SceneryChoice::Bare, ..StoryState::default() };
        let can_undo = e.doc.can_undo();
        assert_eq!(e.story_lay_scenery(&state), 0);
        assert_eq!(e.doc.can_undo(), can_undo);
        assert_eq!(e.status.as_deref(), Some("Bare scenery has nothing to lay"));
    }

    /// Directing a draft the director cannot read must leave the open shot
    /// exactly as it was (not an empty scene) and report the reason.
    #[test]
    fn directing_gibberish_leaves_the_shot_alone() {
        let mut e = Editor::default();
        let layers_before = e.doc.scene().layers().iter().count();
        let mut state = StoryState { draft: "zzz qqq".into(), ..StoryState::default() };
        e.story_direct(&mut state);
        assert!(state.report.is_some());
        assert_eq!(e.doc.scene().layers().iter().count(), layers_before);
    }
}
