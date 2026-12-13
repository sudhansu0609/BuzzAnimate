//! The keyboard-shortcut editor.
//!
//! Every command already carries a default shortcut; this lets the user change
//! them. An override lives on the [`Workspace`] keymap, so it belongs to the
//! person and survives restarts — the same place the theme and layout live. The
//! editor writes straight into that keymap; the caller saves the workspace when
//! this reports a change.
//!
//! A command can have any number of keys. Press **Add** on a row, then the next
//! key combination is added to that command; the **✕** on a key removes just
//! that key. If another action already held the key it moves here — the newest
//! assignment wins, and a line under the filter says what moved. It is
//! deliberately live rather than a text field — nobody knows how to *spell*
//! their own keyboard, and typing "Ctrl+K" into a box is a different thing from
//! pressing it.

use egui::{Event, Key, RichText};

use crate::command::{Command, bindable_commands, command_label};
use crate::workspace::{KeyChord, KeyHolder, Workspace};

/// The editor's open state and what it is doing.
#[derive(Debug, Default)]
pub struct ShortcutEditorState {
    pub open: bool,
    filter: String,
    /// The command whose next keypress is being captured, if any.
    capturing: Option<Command>,
    /// What the last change did, shown under the filter until the next one.
    note: Option<String>,
}

impl ShortcutEditorState {
    pub fn open(&mut self) {
        self.open = true;
        self.filter.clear();
        self.capturing = None;
        self.note = None;
    }

    /// Whether a row is waiting for a key. The app holds its own key shortcuts
    /// back while this is true, so the key being bound does not also run.
    pub fn is_capturing(&self) -> bool {
        self.capturing.is_some()
    }
}

/// The line that says where a key went, e.g. "Ctrl+K added to Zoom In — taken
/// from Show All".
fn moved_note(keys: &str, target: &str, lost: &[KeyHolder]) -> String {
    if lost.is_empty() {
        format!("{keys} added to {target}")
    } else {
        let from: Vec<String> = lost.iter().map(KeyHolder::label).collect();
        format!("{keys} added to {target} — taken from {}", from.join(", "))
    }
}

/// Draw the editor if open, writing any change into `workspace`. Returns whether
/// the keymap changed this frame, so the caller can persist it.
pub fn shortcut_editor(
    ctx: &egui::Context,
    state: &mut ShortcutEditorState,
    workspace: &mut Workspace,
) -> bool {
    if !state.open {
        return false;
    }
    let mut changed = false;

    // If a row is waiting for a key, take the first real key pressed this frame
    // (Escape cancels the capture rather than binding it). The event is removed
    // so the same press does not also run the command that key already does.
    if let Some(command) = state.capturing {
        // A number-pad press comes first: egui reports it as the top-row key,
        // so `take` also removes that egui key and it is bound as a chord of
        // its own.
        // `Some(None)` is Escape: the capture ends with nothing bound.
        let captured: Option<Option<KeyChord>> =
            if let Some(press) = crate::numpad::take(ctx, |_| true) {
                Some(Some(crate::numpad::chord(&press)))
            } else {
                ctx.input_mut(|i| {
                    let at = i
                        .events
                        .iter()
                        .position(|e| matches!(e, Event::Key { pressed: true, .. }))?;
                    match i.events.remove(at) {
                        Event::Key { key, modifiers, .. } => Some(if key == Key::Escape {
                            None
                        } else {
                            Some(KeyChord::from_shortcut(egui::KeyboardShortcut::new(modifiers, key)))
                        }),
                        _ => None,
                    }
                })
            };
        if let Some(chord) = captured {
            if let Some(chord) = chord {
                let target = command_label(command);
                let keys = chord.label();
                let already = workspace
                    .keys_of(command)
                    .iter()
                    .any(|k| k.same_keys(&chord));
                let lost = workspace.add_key(command, chord);
                state.note = Some(if already {
                    format!("{keys} is already on {target}")
                } else {
                    moved_note(&keys, &target, &lost)
                });
                changed = true;
            }
            state.capturing = None;
        }
    }

    let mut open = true;
    egui::Window::new("Keyboard Shortcuts")
        .collapsible(false)
        .resizable(true)
        .default_width(420.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .open(&mut open)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("Filter");
                ui.text_edit_singleline(&mut state.filter);
                if ui
                    .button("Reset all")
                    .on_hover_text("Return every shortcut to its default")
                    .clicked()
                {
                    workspace.reset_all_shortcuts();
                    state.note = None;
                    changed = true;
                }
            });
            if let Some(note) = &state.note {
                ui.label(RichText::new(note).weak());
            }
            ui.separator();

            let query = state.filter.to_lowercase();
            egui::ScrollArea::vertical()
                .max_height(420.0)
                .show(ui, |ui| {
                    egui::Grid::new("shortcut-grid")
                        .num_columns(3)
                        .striped(true)
                        .spacing([10.0, 4.0])
                        .show(ui, |ui| {
                            for command in bindable_commands() {
                                let label = command_label(command);
                                if !query.is_empty() && !label.to_lowercase().contains(&query) {
                                    continue;
                                }
                                let overridden = workspace.has_shortcut_override(command);
                                let name = RichText::new(label.as_str());
                                ui.label(if overridden { name.strong() } else { name });

                                // Every key as a button that removes it, then a
                                // prompt while a key is being captured.
                                let capturing = state.capturing == Some(command);
                                let keys = workspace.keys_of(command);
                                ui.horizontal_wrapped(|ui| {
                                    if keys.is_empty() && !capturing {
                                        ui.label(RichText::new("—").weak());
                                    }
                                    for chord in &keys {
                                        let text =
                                            RichText::new(format!("{} ✕", chord.label())).monospace();
                                        let text = if overridden { text.strong() } else { text };
                                        if ui
                                            .small_button(text)
                                            .on_hover_text("Remove this key")
                                            .clicked()
                                        {
                                            workspace.remove_key(command, chord);
                                            state.note = None;
                                            changed = true;
                                        }
                                    }
                                    if capturing {
                                        ui.label(RichText::new("press a key…").italics());
                                    }
                                });

                                ui.horizontal(|ui| {
                                    let add = if capturing { "…" } else { "Add" };
                                    if ui
                                        .small_button(add)
                                        .on_hover_text(
                                            "Add another key — a key another action has moves here",
                                        )
                                        .clicked()
                                    {
                                        state.capturing = Some(command);
                                    }
                                    if ui
                                        .add_enabled(overridden, egui::Button::new("Reset").small())
                                        .on_hover_text("Back to the default")
                                        .clicked()
                                    {
                                        let lost = workspace.restore_default_keys(command);
                                        let keys: Vec<String> = workspace
                                            .keys_of(command)
                                            .iter()
                                            .map(KeyChord::label)
                                            .collect();
                                        state.note = if lost.is_empty() {
                                            None
                                        } else {
                                            Some(moved_note(&keys.join(", "), &label, &lost))
                                        };
                                        changed = true;
                                    }
                                });
                                ui.end_row();
                            }
                        });
                });
        });

    if !open {
        state.open = false;
        state.capturing = None;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `open` shows the editor and wipes the previous session's filter text
    /// and any half-finished key capture, so a reopened editor never binds
    /// the next keypress to a stale row.
    #[test]
    fn open_resets_filter_and_capture() {
        let mut state = ShortcutEditorState {
            open: false,
            filter: "save".into(),
            capturing: Some(Command::Save),
            note: None,
        };
        state.open();
        assert!(state.open);
        assert!(state.filter.is_empty());
        assert!(state.capturing.is_none());
        state.open(); // idempotent
        assert!(state.open);
    }

    /// A new state is closed with nothing captured.
    #[test]
    fn default_state_is_closed() {
        let state = ShortcutEditorState::default();
        assert!(!state.open && state.filter.is_empty() && state.capturing.is_none());
    }

    /// A closed editor draws nothing and never reports a keymap change, even
    /// with a capture pending (it cannot see keys while closed).
    #[test]
    fn closed_editor_reports_no_change() {
        let ctx = egui::Context::default();
        let mut state = ShortcutEditorState { capturing: Some(Command::New), ..Default::default() };
        let mut workspace = Workspace::default();
        let before = format!("{:?}", workspace.keymap);
        let changed = shortcut_editor(&ctx, &mut state, &mut workspace);
        assert!(!changed);
        assert!(!state.open);
        assert_eq!(format!("{:?}", workspace.keymap), before);
    }
}
