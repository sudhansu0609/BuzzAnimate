# ⌨️ BuzzAnimate Keyboard Shortcuts & Quick Reference

> Fast lookup cheatsheet for tools, timeline controls, canvas navigation, editing, and window management.
>
> 🍎 **macOS Note**: On macOS, use **`Cmd (⌘)`** wherever **`Ctrl`** is listed, and **`Option (⌥)`** wherever **`Alt`** is listed (e.g. `Cmd + S` to save, `Cmd + Z` to undo). Both `Cmd + Y` and `Ctrl + Y` are accepted for Redo.

---

## 🎨 Tool Shortcuts (Single Keys)

| Key | Tool | Description |
|:---:|---|---|
| **`V`** | **Selection** | Select fills, strokes, drag curves, move objects |
| **`A`** | **Subselection** | Edit vertices, anchor points, tangent handles |
| **`L`** | **Lasso** | Freehand regional selection; cuts merge shapes |
| **`G`** | **Magic Wand** | Contiguous color selection with tolerance |
| **`Q`** | **Free Transform** | Rotate, scale, skew, move transform pivot |
| **`P`** | **Pen** | Draw precise cubic Bézier paths and curves |
| **`T`** | **Text** | Place text and title boxes *(planned)* |
| **`N`** | **Line** | Draw straight lines (`Shift` for 45° snaps) |
| **`R`** | **Rectangle** | Draw rectangles (`Shift` for square) |
| **`O`** | **Oval** | Draw ellipses (`Shift` for circle) |
| **`Y`** | **Pencil** | Freehand strokes with smoothing modes |
| **`B`** | **Brush** | Fluid, Normal, Soft, Pattern, Art, Effect, Wave |
| **`M`** | **Bone** | Rigging skeletons & FABRIK inverse kinematics |
| **`W`** | **Asset Warp** | Puppet mesh deformation pins (MLS) |
| **`J`** | **Motion Path / Mode** | Draw motion paths / Toggle Object Drawing mode |
| **`K`** | **Paint Bucket** | Fill enclosed vector regions with gap detection |
| **`S`** | **Ink Bottle** | Apply or replace stroke colors and widths |
| **`I`** | **Eyedropper** | Sample colors and styles from stage |
| **`E`** | **Eraser** | Erase fills, strokes, or both |
| **`C`** | **Camera** | Pan, zoom, roll, pitch & yaw 3D camera |
| **`H`** | **Hand** | Pan canvas without deselecting (`Space + Drag`) |
| **`Z`** | **Zoom** | Zoom in (`Alt` click to zoom out) |

---

## ⏱️ Timeline & Animation Controls

| Shortcut | Action |
|---|---|
| **`F5`** | **Insert Frame** (extends the previous drawing) |
| **`Shift + F5`** | **Remove Frame** (deletes span, shortening time) |
| **`F6`** | **Insert Keyframe** (duplicates previous drawing) |
| **`Shift + F6`** | **Clear Keyframe** (turns keyframe into extended span) |
| **`F7`** | **Insert Blank Keyframe** (starts fresh drawing) |
| **`Alt + Backspace`** | **Clear Frames** (empties content within span) |
| **`Ctrl + Alt + X`** | **Cut Frames** |
| **`Ctrl + Alt + C`** | **Copy Frames** |
| **`Ctrl + Alt + V`** | **Paste Frames** |
| **`Enter`** | **Play / Pause** animation playback |
| **`.` (Period)** | Step 1 frame **Forward** |
| **`,` (Comma)** | Step 1 frame **Backward** |
| **`Home`** | Jump to **First Frame** |
| **`End`** | Jump to **Last Frame** |
| **`Alt + Shift + O`** | Toggle **Onion Skinning** |
| **`Ctrl + Alt + N`** | **New Layer** |
| **`Ctrl + Alt + F`** | **New Layer Folder** |

---

## 🔍 Canvas Navigation & Zoom

| Shortcut | Action |
|---|---|
| **`Spacebar + Drag`** | **Pan Stage** smoothly |
| **`Middle-Click Drag`** | **Pan Stage** from any active tool |
| **`Mouse Wheel`** | **Smooth Zoom** centered directly on cursor |
| **`Ctrl + =` / `Ctrl + -`** | Zoom In / Zoom Out in stepped increments |
| **`Ctrl + 1`** | **100% Actual Size** |
| **`Ctrl + 2`** | **Show Frame** (fit canvas stage bounds) |
| **`Ctrl + 3`** | **Fit in Window** (fit all contents to view) |
| **`Ctrl + Shift + W`** | **Show All** objects on stage and pasteboard |

---

## ✂️ Selection, Grouping & Symbols

| Shortcut | Action |
|---|---|
| **`Ctrl + Z`** | **Undo** |
| **`Ctrl + Shift + Z` / `Ctrl + Y`** | **Redo** |
| **`Ctrl + X`** | Cut |
| **`Ctrl + C`** | Copy |
| **`Ctrl + V`** | Paste |
| **`Ctrl + Shift + V`** | Paste in Place |
| **`Ctrl + D`** | Duplicate selection |
| **`Ctrl + A`** | Select All |
| **`Ctrl + Shift + A`** | Deselect All |
| **`Ctrl + G`** | **Group** selection |
| **`Ctrl + Shift + G`** | **Ungroup** selection |
| **`Ctrl + B`** | **Break Apart** (shapes, text, symbols, object drawing) |
| **`F8`** | **Convert Selection to Symbol** |
| **`Ctrl + F8`** | **New Symbol** (blank) |
| **`Ctrl + E`** | **Edit Symbol in Place** |
| **`Ctrl + F4`** | **Exit Symbol** (return to parent document) |
| **`Arrow Keys`** | Nudge selection by 1 px |
| **`Shift + Arrow Keys`** | Nudge selection by 8 px |

---

## 🛠️ View, Snapping & Workspace

| Shortcut | Action |
|---|---|
| **`Ctrl + K`** | **Command Palette** (instant search across all commands) |
| **`Ctrl + Shift + L`** | Toggle Stage **Light Gizmos** |
| **`Ctrl + Alt + L`** | **Lock / Unlock Layout** (prevents dragging docks) |
| **`Shift + M`** *(Bone tool active)* | Toggle the Bone tool between **Create bones** and **Move bones** |
| **`F9`** | Toggle **Actions (Scripting)** panel |
| **`Ctrl + Enter`** *(in Actions)* | **Run JavaScript Script** |
| **`Ctrl + Alt + Shift + R`** | Toggle Rulers |
| **`Ctrl + '`** | Toggle Grid |
| **`Ctrl + ;`** | Toggle Snapping Guides |
| **`Ctrl + Shift + U`** | Toggle Object Snapping |

---

## ⌨️ Your Own Shortcuts

**Window ▸ Keyboard Shortcuts…** lists every command, tool and panel.

- **Add** — press it, then press a key. An action can have as many keys as you like.
- **✕** on a key removes just that key.
- **A key that is already used moves to the action you are editing** — the newest assignment wins. The other action keeps its other keys, and a line at the top says where the key came from. This includes tool letters and Commands-shelf scripts.
- **Reset** brings an action's default keys back (taking them from anyone using them now). **Reset all** returns every command, tool and panel to its defaults.
- Your keys are saved with your workspace and come back on the next launch.
- **Number-pad keys are keys of their own.** Num 4 and the top-row 4 can do different things, as in Animate. Press a number-pad key while adding one and it is saved as "Num 4". This needs Num Lock on. A number-pad key with nothing on it does what the top-row key does.
- **Modifiers must match exactly**, as in Animate. Ctrl+Shift+E does not run what is on Ctrl+E. A symbol such as + may still be typed with Shift.

### Bringing your Animate keys over

**Commands ▸ Import Animate Shortcuts** lists the keymaps in your Adobe Animate settings, newest version first, with **(active)** marking the one Animate uses. Click one to give BuzzAnimate the same keys:

- menu commands, tools and panels;
- your Commands-shelf scripts, number-pad keys included.

The status line says how many keys came over and which BuzzAnimate defaults were moved off keys Animate uses. Keys for Animate commands BuzzAnimate does not have are skipped. A BuzzAnimate command already on such a key keeps it.
