# The same shortcuts as the user's Animate 2023

User, 2026-12-13: "now make sure i have same shortcuts in buzzanimate as in my
adobe animate 2023".

## What is there

- **Active set:** the user's Animate 2023 keymap is
  `%APPDATA%\Adobe\Animate\2023\Shortcuts\Shortcuts.xml`. Animate's
  `Settings.xml` names it as `currentShortcutSet` = "Shortcuts". It holds 263
  bindings, not counting hold duplicates:
  - 43 JSFL `Commands.*`, all of them on BuzzAnimate's shelf
    (`%APPDATA%\BuzzAnimate\commands\Commands`);
  - 78 that the importer's `TABLE` (crates/buzz-ui/src/animate_keys.rs)
    already maps;
  - 141 unmapped.
- **The importer** (`animate_keys::parse` + `apply`, run from Commands ▸ Import
  Animate Shortcuts) already does the work, but:
  - it was **never run** for this user: their workspace has no `script_keys`;
  - `keymap_files` looks only in the shelf's own folder, never in Animate's
    `%APPDATA%\Adobe\Animate\<version>\Shortcuts`;
  - `TABLE` misses commands BuzzAnimate does have.
- **Dry run** (examples/keymap_report): 70 command and tool keys and 36 shelf
  scripts are given keys. Ten defaults are switched off because the keymap
  gives their key away. Seven keys (1–4 and 6–8) are each on two scripts in
  the user's set; the first one listed keeps the key.

## Steps

### A1 — Map what BuzzAnimate has (crates/buzz-ui/src/animate_keys.rs `TABLE`)

Add these, each beside its neighbours in the table:

| Animate | BuzzAnimate |
|---|---|
| Edit.PasteInPlace | PasteInPlace |
| Timeline.SelectAllFrames | SelectAllFrames |
| Timeline.DistributeToLayers | DistributeToLayers |
| Timeline.DistributeToKeyFrames | DistributeToKeyframes |
| Export.ExportMovie | ExportVideo |
| Shape.AdvancedSmooth | SmoothSelection |
| Shape.AdvancedStraighten | StraightenSelection |
| Shape.Optimize | OptimizeShapes |
| Magnification.CenterStage | ZoomFitInWindow |
| Goto.NextTab | NextDocument |
| Goto.PrevTab | PreviousDocument |
| Window.Timeline | TogglePanel(Timeline) |
| Window.Tools | TogglePanel(Tools) |
| Window.Properties | TogglePanel(Properties) |
| Window.Library | TogglePanel(Library) |
| Window.Color | TogglePanel(Color) |
| Window.Swatches | TogglePanel(Swatches) |
| Tool.Pencil | SelectTool(Pencil) |
| Tool.PaintBrush | SelectTool(Brush) |
| Tool.GPUBrushRound | SelectTool(Brush) |
| Tool.OvalPrimitive | SelectTool(Oval) |
| Tool.LassoPoly | SelectTool(Lasso) |

- Each right-hand id must equal `command_id(..)` of a real command (the `Debug`
  form). Check every one against `Command` / `ToolId` / `PanelId`.
- A key on an id that `keyboard_commands` (crates/buzz-app/src/app.rs) does
  not dispatch would do nothing. Check each id is in `KEYBOARD_COMMANDS`, is
  reached through `bindable_command` (the palette plus `TogglePanel`), or is a
  tool.
- Note in a comment why `CenterStage` goes to Fit in Window: it is the nearest
  BuzzAnimate has. The Brush takes both the Paint Brush's and the Fluid Brush's
  keys because BuzzAnimate has one brush with modes.

### A2 — Find Animate's own keymaps (animate_keys.rs, commands_panel.rs)

1. `pub fn animate_keymap_files() -> Vec<PathBuf>`:
   - Look in `<Adobe Animate prefs>/<version>/Shortcuts/*.xml`. That is
     `%APPDATA%\Adobe\Animate` on Windows and
     `~/Library/Application Support/Adobe/Animate` on a Mac.
   - Newest version first (folder names like `2024`, `2023`, compared as
     numbers).
   - Within a version, put first the set named by that version's
     `Settings.xml`: the `<ustring>` after `<key>currentShortcutSet</key>`.
   - Missing folders give an empty list, never an error.
2. Commands panel (around commands_panel.rs:378): list these after the shelf's
   own `keymap_files(config)`, labelled `Animate <version>: <file stem>`, with
   ` (active)` on the active set. Clicking one imports it, through the same
   `CommandsAction::ImportKeymap(path)`.
3. Update the module doc comment of animate_keys.rs to say where keymaps are
   found. Write **no new tests**.

### A4 — Number-pad keys are keys of their own (user's set needs them)

**Why:** in the user's set, `<ext/>` marks a number-pad key. The eye scripts
are on number-pad 1–9 (eyeLeft = Num 4) and the hand scripts on the top-row
1–9 (Animate_HandBodyEyeMovement = 4). The reverse eyes are on Ctrl+Alt+Num 1–9
and the brows on Num + / Num - / Num * / Num / (and Shift+Num + / Shift+Num -).
egui reports Num 4 and 4 as the same `Key::Num4`, and Num * not at all. So
today seven hand scripts lose their keys and Num * becomes Shift+8.

1. **`KeyChord.numpad: bool`** (crates/buzz-ui/src/workspace.rs):
   - serde default, and skipped when false, exactly like `shift`.
   - Number-pad key names: `"0"`–`"9"`, `"+"`, `"-"`, `"*"`, `"/"`, `"."`,
     `"="`.
   - `to_shortcut()` returns `None` for a numpad chord, so nothing that matches
     through egui can take one.
   - `same_keys` also compares `numpad`.
   - `label()` puts `Num ` before the key: "Num 4", "Ctrl+Alt+Num 1",
     "Shift+Num +".
   - Add `numpad: false` to every existing `KeyChord { .. }` literal (13 of
     them).
2. **The press, seen before egui merges it** (new module
   `crates/buzz-ui/src/numpad.rs`, `pub mod numpad` in lib.rs):
   - `pub struct NumpadPress { pub key: &'static str, pub modifiers: egui::Modifiers, pub egui_key: Option<egui::Key> }`.
     `egui_key` is the key egui-winit sent for the same press: digits →
     `Num0`–`Num9`, `+` → `Plus`, `-` → `Minus`, `/` → `Slash`, `.` →
     `Period`; `*` and `=` → `None`.
   - `pub fn set_frame(ctx, Vec<NumpadPress>)` keeps them in
     `ctx.data_mut` temp under a fixed id for this frame.
   - `pub fn take(ctx, |&NumpadPress| -> bool) -> Option<NumpadPress>` removes
     the first press the closure accepts. When that press has an `egui_key`,
     it also removes that key's first pressed `Event::Key` from `i.events`, so
     the top-row binding does not fire as well.
   - `pub fn chord(&NumpadPress) -> KeyChord` gives `numpad: true` and the
     modifiers held.
3. **Capture** (crates/buzz-app/src/app.rs `window_event`, beside
   `restore_clipboard_key`, about line 23438):
   - On a `WindowEvent::KeyboardInput` press whose `physical_key` is
     `Numpad0`–`Numpad9`, `NumpadAdd`, `NumpadSubtract`, `NumpadMultiply`,
     `NumpadDivide`, `NumpadDecimal` or `NumpadEqual`, **and** whose
     `logical_key` is a `Character` (Num Lock on), push a `NumpadPress` onto a
     new `App` field. Repeats count too, as egui's do. The modifiers come from
     `egui_state.egui_input().modifiers`.
   - Number-pad Enter stays plain Enter: not captured.
   - In the frame function, right after `take_egui_input` (about line 22294),
     hand the queue to `buzz_ui::numpad::set_frame(&egui_ctx, ..)` with
     `std::mem::take`. Do this every frame, even when the queue is empty.
4. **Dispatch** (`keyboard_commands`, after the typing check and before the
   egui loop):
   - For each press, look for a numpad chord that `same_keys` the press's
     chord. Look in `script_keys` first, then in the commands and tools the
     egui loop gathers (use `workspace.keys_of(command)`).
   - If one matches, `numpad::take` it and push that command or script.
   - If none matches, leave the press alone. Its egui key then fires the
     top-row binding as before, so a person with no numpad keys loses nothing.
5. **Shortcut editor** (crates/buzz-ui/src/shortcut_editor.rs capture):
   - While capturing, first try `numpad::take(ctx, |_| true)`.
   - If it gives a press, bind `numpad::chord(&press)` and remove that press's
     egui key, which `take` already does.
6. **Importer** (animate_keys.rs):
   - `parse` reads `<ext/>` into `AnimateBinding.numpad`.
   - `chords()` gives exactly one chord with `numpad: true`, keeping the
     modifiers as written, when `numpad` is set and the character is one of
     the number-pad names above.
   - A numpad flag on a `<key>` code (for example number-pad Enter) is ignored:
     that is the plain key.
   - Write **no new tests**.

### A5 — Align, Distribute, Match Size and Edit Document take Animate's keys

**Why:** the user's set puts Animate's Align menu on Ctrl+Alt+1–9 and
Ctrl+Alt+Shift+7/9, and Document… on Ctrl+J. BuzzAnimate has all of these
(`Command::Align { op, to_stage }`, `Distribute`, `MatchSize`,
`EditDocument`). But Align, Distribute and Match Size are not bindable: they
are in neither `palette_commands()` nor `bindable_commands()`. And the app's
`bindable_command` (app.rs about line 3879) builds its table from
`palette_commands()`, not `bindable_commands()`.

1. `bindable_commands()` (crates/buzz-ui/src/command.rs about line 2171):
   - add `Align { op, to_stage: false }` for each `align::Align::ALL`,
     `Distribute` for each `Distribute::ALL`, and `MatchSize` for each
     `MatchSize::ALL`;
   - use `to_stage: false` only: that is what the Align panel does
     (panels.rs about line 933).
2. `command_label` gives these readable names for the shortcut editor:
   "Align Left Edges", "Distribute <label>", "Match Size: <label>". Leave
   `Command::label` alone.
3. app.rs `bindable_command`: build the table from
   `buzz_ui::command::bindable_commands()` (keep the existing filters), so
   the new ids dispatch.
4. `TABLE` rows (animate_keys.rs). The ids must be exactly `command_id(..)`,
   the `Debug` form:

   | Animate | BuzzAnimate id |
   |---|---|
   | Align.Left | `Align { op: LeftEdges, to_stage: false }` |
   | Align.HorizontalCenter | `Align { op: HorizontalCentres, to_stage: false }` |
   | Align.Right | `Align { op: RightEdges, to_stage: false }` |
   | Align.Top | `Align { op: TopEdges, to_stage: false }` |
   | Align.VerticalCenter | `Align { op: VerticalCentres, to_stage: false }` |
   | Align.Bottom | `Align { op: BottomEdges, to_stage: false }` |
   | Align.DistributeWidths | `Distribute(HorizontalSpacing)` |
   | Align.DistributeHeights | `Distribute(VerticalSpacing)` |
   | Align.MakeSameWidth | `MatchSize(Width)` |
   | Align.MakeSameHeight | `MatchSize(Height)` |
   | Modify.Document | `EditDocument` |

   Check each against `command_id`, for example with a quick throwaway
   `println!` that you then delete. Align.AlignToStage stays unmapped:
   BuzzAnimate has no to-stage toggle.
5. Write **no new tests**.

### A6 — A key with an extra modifier no longer runs the plainer command

**Found in AV (2026-12-13).** Every mapped key fires correctly: 167 of 167.
But egui's `consume_shortcut` matches *logically*: an extra Shift or Alt is
ignored. So an Animate key whose command BuzzAnimate lacks falls through to
the plainer binding, which Animate never does. Examples from the user's set:

| Key | Animate command | Runs in BuzzAnimate (the plainer binding) |
|---|---|---|
| Ctrl+Shift+E | Hide Edges | copyExtendFrames, a shelf script that edits the timeline |
| Ctrl+Alt+B | Toggle Breakpoint | Break Apart |
| Ctrl+Alt+G | Edit Grid | Group |
| Alt+F6 | Step In | Insert Keyframe |
| Alt+F8 | Step Out | Convert to Symbol |
| Shift+C | Pen Convert Anchor | Classic Tween |
| Shift+D | Global 3D | Duplicate Symbol |
| Shift+W | 3D Rotate | Play |

Animate matches modifiers exactly.

1. **`fn consume_exact(i: &mut egui::InputState, shortcut: &egui::KeyboardShortcut) -> bool`**
   in crates/buzz-app/src/app.rs, beside `modifier_count` (about line 3899):
   - Remove the first `Event::Key { pressed: true, .. }` whose `key ==
     shortcut.logical_key` and whose modifiers match the shortcut's exactly,
     and return true.
   - Alt must be equal.
   - Ctrl/Command use `pressed.cmd_ctrl_matches(pattern)`.
   - Shift must be equal, with one exception. When the pattern has no Shift
     and the key is *not* a letter A–Z, an F-key, or a named key (arrows,
     Enter, Escape, Tab, Backspace, Delete, Insert, Home, End, PageUp,
     PageDown, Space), a held Shift is allowed. Symbols such as `+` are typed
     with Shift on some layouts, and egui's logical key already says which
     symbol was typed.
2. Use it instead of `consume_shortcut`:
   - in `keyboard_commands`: the `bound` loop and the Ctrl+Y / mac Ctrl+Y redo
     checks;
   - in `script_shortcuts`.
   - Keep the most-specific-first sort, which does no harm.
   - Rewrite the comment there that says egui ignores an extra Shift or Alt:
     say why matching is exact now (Animate parity, the fall-throughs above).
3. Change no other `consume_shortcut` call.
4. Write **no new tests**. If an existing test expected a fall-through, list
   it with what it expected. Do not change it until Opus has looked.

### A3 — Import for the user (Opus, with the app closed)

- Back up `%APPDATA%\BuzzAnimate\workspace.json`.
- Run the importer on the active `Shortcuts.xml` with `KEYBOARD_COMMANDS`,
  exactly as `import_animate_keymap` does. Use a throwaway example that calls
  `Workspace::load()`, `parse`, `apply` and `save()`, then delete it.

### AV — Verify (Opus)

- For every binding in the active set whose target got its key:
  - press that chord through `keyboard_commands` (or `script_shortcuts` for
    Actions, Run Script and Test Movie) on the imported workspace;
  - check that it raises that command, tool, panel or script, and nothing
    else.
- List what does not, and why (no BuzzAnimate equivalent, a hard-wired key, or
  a clash inside the user's own set).
- Full workspace suite.

## Status

| Step | State | Notes |
|---|---|---|
| A1 table | done | 22 rows added to TABLE, all ids checked against Command/PanelId/ToolId and dispatch; none left out |
| A2 find Animate's keymaps | done | animate_keymap_files + animate_keymap_is_active; Commands panel lists "Animate <ver>: <stem> (active)"; build ok, ui 445 and app 1313 tests pass |
| A4 number-pad keys | built (parts 1-6), not tried by hand | KeyChord.numpad, numpad.rs, window capture, dispatch, editor capture, importer; keys_of also lists numpad chords |
| A5 align + document keys | done | bindable_commands + command_label + app bindable_command use Align/Distribute/MatchSize; 11 TABLE rows; build ok, ui 445 and app 1313 tests pass |
| A6 exact modifier match | done | consume_exact in app.rs used by keyboard_commands (bound, Ctrl+Y) and script_shortcuts; build ok, app lib 1314 pass / 0 fail; no fall-through test failed |
| A3 import for the user | done | 2026-12-13 10:32: app closed, workspace.json backed up (workspace.json.bak-2026-12-13-animate2023), active Shortcuts.xml imported: 99 command and tool keys, 43 shelf scripts, no conflicts; only keymap/extra_keys/script_keys changed; release rebuilt, alaxmi5 reopened |
| AV verify | partial | throwaway press test (deleted; copy in scratchpad): 167/167 mapped keys fire exactly their command or script, before and after A6; JSON round trip keeps numpad keys. After A6 the destructive fall-throughs are gone; left are BuzzAnimate commands on keys Animate gives to commands BuzzAnimate lacks (Ctrl+Shift+Z Redo, J Motion Path, G Magic Wand, [ ] Thin/Thicken Lines, Ctrl+Alt+I AI panel, Ctrl+Alt+L Layout Lock, Ctrl+Shift+B/L/R, Shift+M Bone Mode, Ctrl+Alt+Up Move Layer Up), kept. Workspace suite: stopped by Claude Code for low memory before any result; buzz-ui lib 445 and buzz-app lib 1314 pass (after A6) |
