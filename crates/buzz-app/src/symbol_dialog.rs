//! **Animate's Convert to Symbol / Create New Symbol dialog**: a name and a
//! type, asked as part of the gesture.
//!
//! F8 used to convert straight away, call the result "Symbol", and offer the
//! name for typing in the Library — which did nothing at all when the Library
//! was not on screen, and left the type to a sticky setting at the foot of
//! that panel. Here both are asked up front, as in Animate: the name field is
//! focused with the default selected, so typing replaces it and Enter accepts.
//!
//! Only the menu and keyboard come through here. `Editor::run` still converts
//! without asking, so scripts, the agent and tests are never stopped by a
//! modal.

use buzz_scene::{Scene, SymbolKind};

/// Which of the two commands raised the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// F8: the selection becomes an instance of the new symbol.
    Convert,
    /// Ctrl+F8: an empty symbol, opened for editing.
    New,
    /// **Duplicate Symbol** (user 2026-11-28: "when I duplicate a symbol I
    /// shall be able to write a new name for it"): Animate's own dialog —
    /// the copy's name, its type and its folder — so the name is typed as
    /// part of the command, wherever the Library is.
    Duplicate {
        /// The instance on the stage it came from, which then shows the copy.
        instance: Option<buzz_scene::ObjectId>,
        source: buzz_scene::SymbolId,
    },
}

impl Purpose {
    fn title(self) -> &'static str {
        match self {
            Self::Convert => "Convert to Symbol",
            Self::New => "Create New Symbol",
            Self::Duplicate { .. } => "Duplicate Symbol",
        }
    }
}

/// The dialog while it is up.
#[derive(Debug, Clone)]
pub struct SymbolDialog {
    pub purpose: Purpose,
    pub name: String,
    pub kind: SymbolKind,
    /// The library folder the symbol will land in, shown so it is no surprise.
    pub folder: Option<String>,
    focused: bool,
}

/// What the person chose this frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Open,
    Cancelled,
    Accepted { name: String, kind: SymbolKind },
}

impl SymbolDialog {
    /// Open with Animate's default name: the first free "Symbol N".
    pub fn new(purpose: Purpose, scene: &Scene, kind: SymbolKind, folder: Option<String>) -> Self {
        let library = scene.library();
        let name = (1..)
            .map(|n| format!("Symbol {n}"))
            .find(|candidate| library.find_by_name(candidate).is_none())
            .unwrap_or_else(|| "Symbol".into());
        Self {
            purpose,
            name,
            kind,
            folder,
            focused: false,
        }
    }

    /// **Duplicate Symbol**, opened with Animate's suggested name selected
    /// (`name`: "<original> copy"), the original's type and folder.
    pub fn duplicate(
        scene: &Scene,
        instance: Option<buzz_scene::ObjectId>,
        source: buzz_scene::SymbolId,
        name: String,
    ) -> Option<Self> {
        let symbol = scene.library().get(source)?;
        Some(Self {
            purpose: Purpose::Duplicate { instance, source },
            name,
            kind: symbol.kind,
            folder: symbol.folder.clone(),
            focused: false,
        })
    }

    /// Draw the dialog and say what, if anything, was chosen.
    pub fn show(&mut self, ctx: &egui::Context) -> Outcome {
        let mut outcome = Outcome::Open;
        egui::Modal::new(egui::Id::new("symbol-dialog")).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.heading(self.purpose.title());
            ui.add_space(8.0);

            let mut enter = false;
            egui::Grid::new("symbol-dialog-grid")
                .num_columns(2)
                .spacing([10.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Name:");
                    let edit = egui::TextEdit::singleline(&mut self.name)
                        .desired_width(f32::INFINITY)
                        .show(ui);
                    if !self.focused {
                        // Selected, so typing replaces the default outright.
                        edit.response.request_focus();
                        let all = egui::text::CCursorRange::two(
                            egui::text::CCursor::new(0),
                            egui::text::CCursor::new(self.name.chars().count()),
                        );
                        let mut state = edit.state;
                        state.cursor.set_char_range(Some(all));
                        state.store(ui.ctx(), edit.response.id);
                        self.focused = true;
                    }
                    enter = edit.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.end_row();

                    ui.label("Type:");
                    egui::ComboBox::from_id_salt("symbol-dialog-type")
                        .selected_text(self.kind.label())
                        .show_ui(ui, |ui| {
                            for kind in [SymbolKind::MovieClip, SymbolKind::Graphic, SymbolKind::Button] {
                                ui.selectable_value(&mut self.kind, kind, kind.label());
                            }
                        });
                    ui.end_row();

                    ui.label("Folder:");
                    ui.label(
                        egui::RichText::new(self.folder.as_deref().unwrap_or("Library root")).weak(),
                    );
                    ui.end_row();
                });

            ui.add_space(12.0);
            let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
            let named = !self.name.trim().is_empty();
            ui.horizontal(|ui| {
                let ok = ui.add_enabled(named, egui::Button::new("OK"));
                if named && (ok.clicked() || enter) {
                    outcome = Outcome::Accepted {
                        name: self.name.trim().to_string(),
                        kind: self.kind,
                    };
                } else if enter {
                    // An empty name: keep the dialog, and the field, up.
                    self.focused = false;
                }
                if ui.button("Cancel").clicked() || escape {
                    outcome = Outcome::Cancelled;
                }
            });
        });
        // The keys that closed the dialog are its own, not the stage's: Enter
        // must not also start playback, nor Escape leave a symbol.
        if outcome != Outcome::Open {
            ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
                i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
            });
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new symbol is offered the first free "Symbol N", as in Animate, so
    /// typing Enter straight away never makes a name clash.
    #[test]
    fn default_name_is_the_first_free_symbol_number() {
        let mut scene = Scene::default();
        let d = SymbolDialog::new(Purpose::Convert, &scene, SymbolKind::Graphic, None);
        assert_eq!(d.name, "Symbol 1");
        scene.add_symbol("Symbol 1", SymbolKind::Graphic, None);
        scene.add_symbol("Symbol 3", SymbolKind::Graphic, None);
        let d = SymbolDialog::new(Purpose::New, &scene, SymbolKind::MovieClip, None);
        assert_eq!(d.name, "Symbol 2", "the gap is filled, not skipped past");
        assert_eq!(d.kind, SymbolKind::MovieClip);
    }

    /// The dialog remembers the library folder it will land in, so the person
    /// is not surprised where the symbol went.
    #[test]
    fn the_folder_is_kept() {
        let scene = Scene::default();
        let d = SymbolDialog::new(Purpose::Convert, &scene, SymbolKind::Button, Some("Props".into()));
        assert_eq!(d.folder.as_deref(), Some("Props"));
        assert_eq!(d.kind, SymbolKind::Button);
    }

    /// Duplicate starts from the original's type and folder with the suggested
    /// name, and remembers which instance and symbol it is copying.
    #[test]
    fn duplicate_inherits_type_and_folder_of_the_original() {
        let mut scene = Scene::default();
        let id = scene.add_symbol("Hero", SymbolKind::MovieClip, Some("Cast"));
        let d = SymbolDialog::duplicate(&scene, None, id, "Hero copy".into()).expect("the symbol exists");
        assert_eq!(d.name, "Hero copy");
        assert_eq!(d.kind, SymbolKind::MovieClip);
        assert_eq!(d.folder.as_deref(), Some("Cast"));
        assert_eq!(d.purpose, Purpose::Duplicate { instance: None, source: id });
    }

    /// Duplicating a symbol that has been deleted opens nothing.
    #[test]
    fn duplicate_of_a_missing_symbol_is_none() {
        let scene = Scene::default();
        assert!(SymbolDialog::duplicate(&scene, None, buzz_scene::SymbolId(42), "x".into()).is_none());
    }

    /// Each purpose has its own title, matching Animate's wording.
    #[test]
    fn titles_match_the_command() {
        assert_eq!(Purpose::Convert.title(), "Convert to Symbol");
        assert_eq!(Purpose::New.title(), "Create New Symbol");
        let dup = Purpose::Duplicate { instance: None, source: buzz_scene::SymbolId(1) };
        assert_eq!(dup.title(), "Duplicate Symbol");
    }
}
