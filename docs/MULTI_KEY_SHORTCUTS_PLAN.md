# Several keys per action — newest key wins

User, 2026-12-12: "make sure i can have more than one keyboard shortcut for an
action if that shortcut is not taken. if taken, the latest will be having
priority".

## What is there now

- `Workspace` (crates/buzz-ui/src/workspace.rs) already stores several keys:
  `keymap[id]` is the main key override (`None` = unbound), `extra_keys[id]`
  holds more keys, `script_keys[name]` holds the JSFL shelf keys.
  `shortcuts_for(cmd)` returns every key that raises a command, and
  `keyboard_commands` (crates/buzz-app/src/app.rs) dispatches all of them.
- The **Keyboard Shortcuts** window (crates/buzz-ui/src/shortcut_editor.rs) can
  only *replace* the one main key (`rebind`), never add one. It shows only
  `shortcut_for` (the first key).
- Nothing checks whether a key is already used. Pressing a key that another
  action holds leaves both holding it. Dispatch then picks whichever comes
  first in its list, which is not the newest.
- While the editor waits for a key, it reads the key but does not consume it.
  The same press also runs whatever command that key already does (Ctrl+S
  saves while you bind Ctrl+S).

## The rule

- One action can have any number of keys.
- Adding a key that nobody holds just adds it.
- Adding a key that another action (command, tool, panel toggle or shelf
  script) holds **moves** it: the other action loses that one key and keeps its
  others. The newest assignment wins, and no key is left on two actions.
- "Reset" on one action brings back its default keys, and takes them from
  anyone holding them now (the reset is the newest assignment).
- Keys compare as exact chords: `R` and `Shift+R` are different keys. On
  Windows/Linux, Ctrl and Command are the same key.

## Steps

### K1 — Workspace: set, add, remove, take away (crates/buzz-ui/src/workspace.rs, command.rs)

1. `command.rs`: `pub fn bindable_commands() -> Vec<Command>` = `palette_commands()`,
   then `TogglePanel(p)` for each `PanelId::ALL`, then `SelectTool(t)` for each
   `tools::all_tools()`, with duplicates removed (keep first).
2. `KeyChord::same_keys(&self, other: &KeyChord) -> bool`: compare after
   normalising. On non-mac, `command || ctrl` is one flag (ctrl folded in). On
   mac, `command` and `ctrl` are separate. `alt`, `shift` and `key` must match.
3. `pub enum KeyHolder { Command(Command), Script(String) }` with
   `label(&self) -> String`. A command uses `command_label(cmd)` (below); a
   script uses `"<name> (Commands shelf)"`.
4. `pub fn command_label(c: Command) -> String` in command.rs:
   `SelectTool(t)` → `"<t.name()> Tool"` (no doubled "Tool" if the name already
   ends with it); `TogglePanel(p)` → `"Window ▸ <p.title()>"`; anything else →
   `c.label()`.
5. `Workspace::keys_of(&self, cmd) -> Vec<KeyChord>`: `shortcuts_for(cmd)`
   mapped through `KeyChord::from_shortcut`.
6. `Workspace::set_keys(&mut self, cmd, keys: Vec<KeyChord>)`: the command's
   complete key list, in order.
   - Remove `keymap[id]` and `extra_keys[id]`.
   - If `keys` equals the default list (`keys_of` now) as a set under
     `same_keys`, stop: the command is back at its default, no override.
   - Otherwise write `keymap[id] = None` and, if `keys` is not empty,
     `extra_keys[id] = keys`. This works with today's `shortcuts_for`: no main
     key, built-in extras dropped, `extra_keys` added.
   - Drop duplicate chords from `keys` (by `same_keys`) before storing.
7. `shortcut_for(cmd)` becomes `self.shortcuts_for(cmd).first().copied()`, so
   menus show the first key of a list stored this way. Update its doc comment.
8. `Workspace::key_holders(&self, chord: &KeyChord) -> Vec<KeyHolder>`: every
   command in `bindable_commands()` whose `keys_of` contains the chord
   (`same_keys`), and every `script_keys` entry that has it.
9. `Workspace::add_key(&mut self, cmd, chord) -> Vec<KeyHolder>`:
   - For each holder other than `cmd`:
     - a command loses the chord: `set_keys(other, keys_of(other) minus chord)`;
     - a script loses the chord from its list, and its entry is removed if the
       list ends up empty.
   - Then, if `cmd` does not already have the chord, `set_keys(cmd, keys_of(cmd) + [chord])`.
   - Return the holders that lost the chord (empty if it was free).
10. `Workspace::remove_key(&mut self, cmd, chord)`: `set_keys(cmd, keys_of(cmd) minus chord)`.
11. `Workspace::restore_default_keys(&mut self, cmd) -> Vec<KeyHolder>`:
    `reset_shortcut(cmd)`, then `add_key(cmd, k)` for each of its default keys
    (taking them back). Returns everyone who lost a key.
12. `reset_shortcut(cmd)` also removes `extra_keys[id]`. `reset_all_shortcuts()`
    also clears `extra_keys` (not `script_keys`). Update both doc comments.
13. Update the `keymap` / `extra_keys` field docs: "`None` plus an
    `extra_keys` list is a list the person set in the Keyboard Shortcuts
    window".

### K2 — The Keyboard Shortcuts window (crates/buzz-ui/src/shortcut_editor.rs)

1. Rows: `bindable_commands()`, labelled with `command_label`. The filter
   matches that label.
2. Middle column: every key of the command (`keys_of`) as a small button
   showing `chord.label()` + `" ✕"`, with the hover text "Remove this key". A
   click calls `remove_key`. With no keys it shows a weak "—". While capturing,
   it shows "press a key…" (italic) after the existing keys. Make the whole row
   **strong** when `has_shortcut_override`.
3. Buttons: **Add** (starts capturing for this row, hover "Add another key —
   a key another action has moves here") and **Reset** (enabled when
   overridden; calls `restore_default_keys`). Remove the old **Set** and
   **Clear** buttons: Add plus ✕ do both jobs.
4. Capture: on the first key press, **consume that event** so it does not also
   run its current command, using `ctx.input_mut` to remove it from `events`.
   Escape cancels, and is consumed too. Otherwise call `add_key`.
5. A one-line note under the filter row, kept in the state (`note: Option<String>`)
   until the next change:
   - the key was free: `"Ctrl+K added to Zoom In"`;
   - it moved: `"Ctrl+K added to Zoom In — taken from Show All"` (holders
     joined with ", ");
   - it was already there: `"Ctrl+K is already on Zoom In"`.
   Reset uses the same wording when it takes keys back.
6. `ShortcutEditorState::is_capturing(&self) -> bool` (pub).
7. Update the module doc comment (Add, ✕, newest wins). Fix the existing
   tests' struct literals for the new field. Write **no new tests**.

### K3 — Keys go to the newest owner in the app (crates/buzz-app/src/app.rs)

1. `script_shortcuts` (called around line 4720) is skipped while
   `self.shortcut_editor.is_capturing()`. Otherwise Ctrl+Enter or the Actions key
   would run while you bind it.
2. The hard-wired command-palette key (Ctrl+K, around line 5589) opens the
   palette only when no command or script holds Ctrl+K. Check
   `self.editor.workspace.key_holders(..).is_empty()` **only on the frame Ctrl+K
   is pressed**, never every frame. A Ctrl+K the person gave a command then runs
   that command.
3. No change to `keyboard_commands`: once K1 leaves no key on two actions, its
   order no longer decides anything for keys set in the editor.

### KV — Verify (Opus)

- Build: `cargo build --profile fasttest -p buzz-ui -p buzz-app`, and
  `cargo test --profile fasttest -p buzz-ui -p buzz-app`.
- Headless, with throwaway checks that are deleted afterwards:
  - add a free key → both keys work;
  - add a taken key → it moves, and the old action keeps its other keys;
  - add a built-in extra (Ctrl+Space from Play) → Play loses only that key;
  - Reset takes a default key back;
  - the capture consumes the key;
  - a key added in the editor dispatches through `keyboard_commands`;
  - a user's Ctrl+K beats the palette.
- Full workspace suite.

## Status

| Step | State | Notes |
|---|---|---|
| K1 workspace | done | bindable_commands, command_label, same_keys, KeyHolder, keys_of/set_keys/key_holders/add_key/remove_key/restore_default_keys; build ok, buzz-ui tests pass |
| K2 editor window | done | Add/✕/Reset rows over bindable_commands, capture consumes the key, note line, is_capturing; build ok |
| K3 app dispatch | done | script_shortcuts skipped while capturing; Ctrl+K palette only when no holder; build ok, buzz-app lib tests pass |
| K1 review fix (Opus) | done | `add_key` never splits a pair that shares a key by default (Run Script/Test Movie on Ctrl+Enter, Show All/Pasteboard): private `builtin_keys` |
| KV verify | done | Throwaway tests (deleted) all passed. Workspace: a free key is added; a taken key moves (New takes Ctrl+S, Save keeps its other key); Play gives up only Ctrl+Space and keeps Enter; Reset takes Ctrl+S back and clears the override; Ctrl+Enter is not split; a third action takes it from both; B moves off the Brush; F7 moves off a shelf script and Insert Blank Keyframe; removing every key leaves none; the serde round trip keeps keys; no key on two actions afterwards. Editor: capture consumes Ctrl+S and the note reads "Ctrl+S added to New — taken from Save"; Escape cancels and is consumed; "already on"; with no capture the key is left alone. App: `keyboard_commands` runs New on Ctrl+S, Ctrl+Space and B; Ctrl+N still runs New; Enter still plays; Ctrl+K and F11 run Flip Horizontal; Ctrl+K holders seen; all of this survives a save. Workspace suite (--no-fail-fast): 197 binaries, 4950 passed, 0 failed. |
