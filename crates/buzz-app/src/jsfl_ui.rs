//! The Commands menu's state and the **Command Settings** window
//! (JSFL_COMMANDS_PLAN J1, J5).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use buzz_script::tunables::{Kind, Tunable};
use buzz_ui::jsfl_menu::{JsflMenu, JsflMenuEntry};
use buzz_ui::workspace::KeyChord;

use crate::jsfl_commands::{
    self as core, ImportReport, JsflStore, SHARED_STEM, ScriptEntry, ShortcutImport,
};

/// Everything the app keeps about the user's Animate commands.
pub struct JsflState {
    pub store: JsflStore,
    pub store_path: PathBuf,
    pub entries: Vec<ScriptEntry>,
    scanned: Option<Instant>,
    pub window_open: bool,
    /// The script whose settings are showing (`SHARED_STEM` for the shared file).
    pub selected: Option<String>,
    /// The last thing an import said, for the window and the status bar.
    pub note: Option<String>,
    pub last_import: Option<ImportReport>,
    pub last_shortcuts: Option<ShortcutImport>,
    /// The displaced BuzzAnimate shortcuts have been unbound this session.
    pub precedence_applied: bool,
    /// Text being typed into a text/list field, by `scope/name`.
    typing: std::collections::BTreeMap<String, String>,
    /// The tunables of `selected`, read once when it is picked.
    shown: Option<(String, Vec<Tunable>, Vec<Tunable>)>,
}

impl Default for JsflState {
    fn default() -> Self {
        Self::at(core::store_path())
    }
}

impl JsflState {
    pub fn at(store_path: PathBuf) -> Self {
        let store = JsflStore::load(&store_path);
        let mut s = Self {
            store,
            store_path,
            entries: Vec::new(),
            scanned: None,
            window_open: false,
            selected: None,
            note: None,
            last_import: None,
            last_shortcuts: None,
            precedence_applied: false,
            typing: Default::default(),
            shown: None,
        };
        s.rescan();
        s
    }

    pub fn rescan(&mut self) {
        self.entries = core::scan(&self.store.dirs());
        self.scanned = Some(Instant::now());
    }

    /// Rescan if the folder may have changed since the last look (the menu was
    /// just opened).
    pub fn rescan_if_stale(&mut self) {
        if self.scanned.is_none_or(|t| t.elapsed() > Duration::from_millis(500)) {
            self.rescan();
        }
    }

    pub fn entry(&self, name: &str) -> Option<&ScriptEntry> {
        self.entries.iter().find(|e| e.name.eq_ignore_ascii_case(name))
    }

    pub fn save(&mut self) {
        if let Err(e) = self.store.save(&self.store_path) {
            self.note = Some(format!("Could not save command settings: {e}"));
        }
    }

    /// **The keys of this older list that still count**: those of a script the
    /// Keyboard Shortcuts (`Workspace::script_keys`) say nothing about, on a
    /// key no script has there. The list was written before number-pad keys
    /// were told from the top row, so `1` was both an eye's and a hand's; the
    /// eye's came first and took the key from the hand script the person has on
    /// it now (user 2026-12-20).
    pub fn live_keys<'a>(&'a self, workspace: &'a buzz_ui::Workspace) -> impl Iterator<Item = &'a core::KeyBinding> {
        self.store.keys.iter().filter(move |b| {
            !workspace.script_keys.iter().any(|(script, chords)| {
                script.eq_ignore_ascii_case(&b.script)
                    || chords.iter().any(|c| !c.numpad && core::same_chord(c, &b.chord))
            })
        })
    }

    /// The list the Commands menu draws.
    pub fn menu(&self, workspace: &buzz_ui::Workspace) -> JsflMenu {
        JsflMenu {
            entries: self
                .entries
                .iter()
                .map(|e| {
                    let keys: Vec<String> = workspace
                        .script_keys
                        .iter()
                        .filter(|(script, _)| script.eq_ignore_ascii_case(&e.name))
                        .flat_map(|(_, chords)| chords)
                        .chain(
                            self.live_keys(workspace)
                                .filter(|k| k.script.eq_ignore_ascii_case(&e.name))
                                .map(|k| &k.chord),
                        )
                        .map(KeyChord::label)
                        .collect();
                    JsflMenuEntry {
                        name: e.name.clone(),
                        label: e.label.clone(),
                        shortcut: keys.join(", "),
                        enabled: !e.internal,
                        hint: if e.internal {
                            "An Animate built-in command: it needs Animate's own scripts".into()
                        } else {
                            e.path.display().to_string()
                        },
                    }
                })
                .collect(),
        }
    }

    /// Which scripts' keys were pressed this frame. Longer chords are tried
    /// first so Ctrl+Alt+8 is not taken for 8.
    pub fn pressed(&self, ctx: &egui::Context, workspace: &buzz_ui::Workspace) -> Vec<String> {
        if ctx.memory(|m| m.focused().is_some()) {
            return Vec::new();
        }
        let mut bindings: Vec<_> = self
            .live_keys(workspace)
            .filter_map(|b| b.chord.to_shortcut().map(|s| (b.script.clone(), s)))
            .collect();
        bindings.sort_by_key(|(_, s)| {
            std::cmp::Reverse([s.modifiers.command || s.modifiers.ctrl, s.modifiers.alt, s.modifiers.shift]
                .iter()
                .filter(|m| **m)
                .count())
        });
        let mut out = Vec::new();
        for (script, shortcut) in bindings {
            if ctx.input_mut(|i| i.consume_shortcut(&shortcut)) {
                out.push(script);
            }
        }
        out
    }

    fn pick(&mut self, name: Option<String>) {
        self.selected = name;
        self.shown = None;
        self.typing.clear();
    }

    /// Open the window, on a script if one is named.
    pub fn open_settings(&mut self, name: Option<String>) {
        self.window_open = true;
        if name.is_some() {
            self.pick(name);
        }
    }

    fn load_shown(&mut self) {
        let Some(sel) = self.selected.clone() else { return };
        if self.shown.as_ref().is_some_and(|(n, _, _)| *n == sel) {
            return;
        }
        let (own, shared) = if sel == SHARED_STEM {
            let dir = self
                .entries
                .first()
                .map(|e| e.config_dir.clone())
                .or_else(|| self.store.dirs().first().and_then(|d| d.parent().map(|p| p.to_path_buf())));
            (dir.map(|d| core::shared_tunables(&d)).unwrap_or_default(), Vec::new())
        } else if let Some(e) = self.entry(&sel) {
            core::tunables_of(e)
        } else {
            (Vec::new(), Vec::new())
        };
        self.shown = Some((sel, own, shared));
    }

    /// How many scripts have at least one setting, and how many settings there
    /// are in all (each script's own, plus the shared file's once).
    pub fn count_settings(&self) -> (usize, usize) {
        let mut scripts = 0;
        let mut values = 0;
        for e in &self.entries {
            let (own, _) = core::tunables_of(e);
            if !own.is_empty() {
                scripts += 1;
                values += own.len();
            }
        }
        if let Some(e) = self.entries.first() {
            let shared = core::shared_tunables(&e.config_dir);
            values += shared.len();
        }
        (scripts, values)
    }

    /// Draw the Command Settings window.
    pub fn show_window(&mut self, ctx: &egui::Context) {
        if !self.window_open {
            return;
        }
        let mut open = true;
        egui::Window::new("Command Settings")
            .open(&mut open)
            .default_size([760.0, 480.0])
            .show(ctx, |ui| self.window_body(ui));
        self.window_open = open;
    }

    fn window_body(&mut self, ui: &mut egui::Ui) {
        if let Some(note) = &self.note {
            ui.label(egui::RichText::new(note).small());
        }
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(
                    "Changed values are kept by BuzzAnimate and used the next time the command runs; \
                     your Animate files are never edited.",
                )
                .small()
                .weak(),
            );
        });
        ui.separator();
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(230.0);
                egui::ScrollArea::vertical().id_salt("jsfl-list").max_height(400.0).show(ui, |ui| {
                    let shared_selected = self.selected.as_deref() == Some(SHARED_STEM);
                    let changed = self.store.settings.get(SHARED_STEM).is_some_and(|m| !m.is_empty());
                    let label = format!("Shared settings{}", if changed { " *" } else { "" });
                    if ui.selectable_label(shared_selected, label).clicked() {
                        self.pick(Some(SHARED_STEM.to_string()));
                    }
                    ui.separator();
                    let names: Vec<(String, String, bool)> = self
                        .entries
                        .iter()
                        .map(|e| {
                            (
                                e.name.clone(),
                                e.label.clone(),
                                self.store.settings.get(&e.name).is_some_and(|m| !m.is_empty()),
                            )
                        })
                        .collect();
                    for (name, label, changed) in names {
                        let on = self.selected.as_deref() == Some(name.as_str());
                        let text = format!("{label}{}", if changed { " *" } else { "" });
                        if ui.selectable_label(on, text).clicked() {
                            self.pick(Some(name));
                        }
                    }
                });
            });
            ui.separator();
            ui.vertical(|ui| {
            self.load_shown();
            let Some((name, own, shared)) = self.shown.clone() else {
                ui.label("Pick a command on the left.");
                return;
            };
            ui.horizontal(|ui| {
                ui.heading(if name == SHARED_STEM { "Shared settings (commonVariables)" } else { name.as_str() });
                if self.store.settings.get(&name).is_some_and(|m| !m.is_empty())
                    && ui.button("Reset to script default").clicked()
                {
                    self.store.reset_script(&name);
                    self.typing.clear();
                    self.save();
                }
            });
            egui::ScrollArea::vertical().show(ui, |ui| {
                if own.is_empty() {
                    ui.label(egui::RichText::new("This command has no numbers to set.").weak());
                }
                for t in &own {
                    self.tunable_row(ui, &name, t);
                }
                if !shared.is_empty() {
                    ui.separator();
                    ui.label(
                        egui::RichText::new("From commonVariables.jsfl \u{2014} shared by every command that includes it")
                            .strong(),
                    );
                    for t in &shared {
                        self.tunable_row(ui, SHARED_STEM, t);
                    }
                }
            });
            });
        });
    }

    fn tunable_row(&mut self, ui: &mut egui::Ui, scope: &str, t: &Tunable) {
        let stored = self.store.value(scope, &t.name).cloned();
        let current = stored.clone().unwrap_or_else(|| t.default.clone());
        let mut new_value: Option<String> = None;
        let mut reset = false;
        ui.horizontal(|ui| {
            let label = ui.label(&t.name);
            if !t.label.is_empty() {
                label.on_hover_text(&t.label);
            }
            match t.kind {
                Kind::Number => {
                    let default = t.default_number().unwrap_or(0.0);
                    let mut v: f64 = current.trim().parse().unwrap_or(default);
                    let whole = !t.default.contains('.');
                    let span = (default.abs() * 4.0).max(10.0);
                    let lo = if default < 0.0 { -span } else { 0.0 };
                    let slider = egui::Slider::new(&mut v, lo..=span)
                        .clamping(egui::SliderClamping::Never)
                        .step_by(if whole { 1.0 } else { 0.1 });
                    if ui.add(slider).changed() {
                        new_value = Some(if whole { format!("{}", v.round() as i64) } else { format!("{v:.3}").trim_end_matches('0').trim_end_matches('.').to_string() });
                    }
                }
                Kind::Bool => {
                    let mut on = current.trim() == "true";
                    if ui.checkbox(&mut on, "").changed() {
                        new_value = Some(on.to_string());
                    }
                }
                Kind::Text | Kind::Numbers => {
                    let key = format!("{scope}/{}", t.name);
                    let shown = current.trim_matches(['"', '\'', '[', ']']).to_string();
                    let buf = self.typing.entry(key).or_insert(shown);
                    if ui.text_edit_singleline(buf).lost_focus() {
                        if let Some(l) = core::literal_for(t.kind, buf) {
                            new_value = Some(l);
                        }
                    }
                }
            }
            if stored.is_some() && ui.small_button("Reset").on_hover_text(format!("Back to {}", t.default)).clicked() {
                reset = true;
            }
            if !t.label.is_empty() {
                ui.label(egui::RichText::new(&t.label).small().weak());
            }
        });
        if reset {
            self.store.set(scope, &t.name, None);
            self.typing.remove(&format!("{scope}/{}", t.name));
            self.save();
        } else if let Some(v) = new_value {
            // A value equal to the script's own is no override.
            if v == t.default {
                self.store.set(scope, &t.name, None);
            } else {
                self.store.set(scope, &t.name, Some(v));
            }
            self.save();
        }
    }
}

/// The chord of a BuzzAnimate command's current shortcut.
pub fn chord_of(shortcut: egui::KeyboardShortcut) -> KeyChord {
    KeyChord::from_shortcut(shortcut)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A state built without scanning the user's real Commands folders: the
    /// tests list their own scripts, in a temp folder.
    fn state(entries: Vec<ScriptEntry>) -> JsflState {
        JsflState {
            store: JsflStore::default(),
            store_path: std::env::temp_dir().join("buzz-jsfl-ui-never-written.json"),
            entries,
            scanned: None,
            window_open: false,
            selected: None,
            note: None,
            last_import: None,
            last_shortcuts: None,
            precedence_applied: false,
            typing: Default::default(),
            shown: None,
        }
    }

    fn entry(name: &str, internal: bool, dir: &std::path::Path) -> ScriptEntry {
        ScriptEntry {
            name: name.into(),
            label: format!("{name} label"),
            path: dir.join("Commands").join(format!("{name}.jsfl")),
            config_dir: dir.to_path_buf(),
            internal,
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("buzz-jsfl-ui-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Commands")).unwrap();
        dir
    }

    fn bind(script: &str, key: &str, ctrl: bool) -> core::KeyBinding {
        core::KeyBinding { script: script.into(), chord: KeyChord { command: false, ctrl, alt: false, shift: false, numpad: false, key: key.into() } }
    }

    /// The script lookup is case-insensitive, like Animate's own command names.
    #[test]
    fn entry_lookup_ignores_case() {
        let s = state(vec![entry("eyeLeft", false, &PathBuf::from("/x"))]);
        assert!(s.entry("EYELEFT").is_some());
        assert!(s.entry("eyeRight").is_none());
    }

    /// The Commands menu lists every script with its keys joined, greys out
    /// Animate's internal stubs, and shows the file path as the hint otherwise.
    #[test]
    fn menu_shows_keys_and_greys_out_internal_commands() {
        let mut s = state(vec![entry("eyeLeft", false, &PathBuf::from("/x")), entry("stub", true, &PathBuf::from("/x"))]);
        s.store.keys.push(bind("eyeleft", "A", true));
        s.store.keys.push(bind("eyeLeft", "B", true));
        let menu = s.menu(&Default::default());
        assert_eq!(menu.entries.len(), 2);
        let eye = &menu.entries[0];
        assert!(eye.enabled);
        assert!(eye.shortcut.contains(", "), "both chords listed: {}", eye.shortcut);
        assert!(eye.hint.ends_with("eyeLeft.jsfl"));
        let stub = &menu.entries[1];
        assert!(!stub.enabled);
        assert!(stub.shortcut.is_empty());
        assert!(stub.hint.contains("Animate"));
    }

    /// Opening the settings window with a script named selects it and drops the
    /// previous script's typed text; opening it bare keeps the selection.
    #[test]
    fn open_settings_selects_the_named_script_only_when_given() {
        let mut s = state(vec![]);
        s.typing.insert("a/b".into(), "5".into());
        s.open_settings(Some("eyeLeft".into()));
        assert!(s.window_open);
        assert_eq!(s.selected.as_deref(), Some("eyeLeft"));
        assert!(s.typing.is_empty());
        s.open_settings(None);
        assert_eq!(s.selected.as_deref(), Some("eyeLeft"));
    }

    /// Counting settings: scripts with at least one literal setting, plus the
    /// shared file's settings once. A script without any is not counted.
    #[test]
    fn count_settings_counts_scripts_with_settings_and_the_shared_file() {
        let dir = scratch("count");
        std::fs::write(dir.join("Commands/a.jsfl"), "var moveAmount = 5; // pixels\nvar speed = 2;\n").unwrap();
        std::fs::write(dir.join("Commands/b.jsfl"), "fl.getDocumentDOM();\n").unwrap();
        std::fs::write(dir.join("Commands/commonVariables.jsfl"), "var shared = 1;\n").unwrap();
        let s = state(vec![entry("a", false, &dir), entry("b", false, &dir)]);
        assert_eq!(s.count_settings(), (1, 3));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With no scripts there is nothing to count.
    #[test]
    fn count_settings_of_no_scripts_is_zero() {
        assert_eq!(state(vec![]).count_settings(), (0, 0));
    }

    /// A failed save is reported on the note instead of being silent: the
    /// animator must know their key binding was not stored.
    #[test]
    fn a_failed_save_leaves_a_note() {
        let dir = scratch("save-fail");
        let blocker = dir.join("file");
        std::fs::write(&blocker, b"x").unwrap();
        let mut s = state(vec![]);
        s.store_path = blocker.join("jsfl.json"); // its parent is a file
        s.save();
        assert!(s.note.as_deref().is_some_and(|n| n.starts_with("Could not save")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A good save round-trips through the store file.
    #[test]
    fn save_round_trips_the_store() {
        let dir = scratch("save-ok");
        let mut s = state(vec![]);
        s.store_path = dir.join("jsfl.json");
        s.store.keys.push(bind("eyeLeft", "A", true));
        s.save();
        assert!(s.note.is_none());
        assert_eq!(JsflStore::load(&s.store_path), s.store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With no keys bound nothing is reported pressed.
    #[test]
    fn nothing_is_pressed_without_bindings() {
        let s = state(vec![]);
        assert!(s.pressed(&egui::Context::default(), &Default::default()).is_empty());
    }

    /// A shortcut's chord keeps its modifiers and key name, and turns back into
    /// the same shortcut.
    #[test]
    fn chord_of_keeps_modifiers_and_round_trips() {
        let shortcut = egui::KeyboardShortcut::new(egui::Modifiers::CTRL | egui::Modifiers::ALT, egui::Key::Num8);
        let chord = chord_of(shortcut);
        assert!(chord.ctrl && chord.alt && !chord.shift);
        assert_eq!(chord.key, egui::Key::Num8.name());
        assert_eq!(chord.to_shortcut(), Some(shortcut));
    }
}
