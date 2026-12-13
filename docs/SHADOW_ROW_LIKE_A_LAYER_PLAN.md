# The Shadow row works like a layer

User, 2026-12-13: "the shadow layer does nothing, I shall be able to add
keyframes remove keyframes etc". When asked what went wrong, they picked all
four answers:

- F6 did nothing;
- no shadow appears;
- its frames don't act like a layer's;
- the menu does nothing.

## What was found (headless, on a copy of alaxmi5 with the user's own workspace.json)

- **F6:** the user's keymap has `InsertKeyframe: {"key": "S"}`. The old
  one-key-only shortcut window *replaced* F6 with S, so F6 does nothing anywhere
  for them. S, F7, F5, Shift+F6 and the right-click Insert/Clear Keyframe all
  do add and remove Shadow keys.
- **Nothing appears:** a Shadow key holds a shadow only for the objects
  switched on in Properties ▸ Object Shadows. Insert Keyframe keys "as shown",
  so with none switched on it makes a key with no shadows. The stage does not
  change, and the characters keep only the built-in grey character shadow
  (`LightRig::with_character_shadows`). The file's only Shadow key (frame
  3556) has no entries.
- **Two shadows:** when an object does get a Shadow-layer shadow, the built-in
  grey one is still drawn for it. Nothing makes it step aside.
- **Frames:** the row only selects itself and moves the playhead. There is no
  frame pick or run, no highlight, no moving keys, no copy or paste. The light
  rows already pick runs and apply frame commands to them (`light_frame_op`,
  `light_frames`, `select_light_cells`), and are the model here.

## The rule this plan sets

- A Shadow key's **entries** decide. An object with an entry (on or off) at a
  frame gets its shadow from the Shadow layer there, and the built-in grey
  shadow steps aside for it. An object with no entry keeps the built-in grey
  shadow as before. So the existing empty key at 3556 changes nothing in the
  user's film.
- Insert Keyframe on a Shadow row with no shadow on at the playhead gives
  **every character on stage** a shadow (`ObjectShadow::default()`) in that
  key. Something appears at once and is then set in Properties.
- Insert Blank Keyframe writes an **explicit off** entry for each character on
  stage and each object in the state shown there. "No shadows from here" then
  really removes them, the grey ones included.

## Steps

### SH1 — F6 back beside S (Opus, while the app is closed for the restart)

- In `%APPDATA%/BuzzAnimate/workspace.json`, remove `keymap.InsertKeyframe` and
  set `extra_keys.InsertKeyframe = [{"key":"S"}]`, so its keys are F6 then S.
- Back up the file first. Change nothing else.

### SH2 — One shadow per character, and a key that shows one

1. **buzz-render** (`crates/buzz-render/src/document.rs`):
   - Make `is_character_layer(scene, layer, frame)` public and export it from
     the crate root, so the editor uses the same test the grey shadow uses.
   - Where `casts_shadow` is worked out (around line 4645), skip the
     **built-in** shadow when `rig.characters_only` (only the built-in rig has
     it) and the Shadow layer `draws()` and takes this caster over at `frame`:
     - `ShadowRole::Own`: any object of the layer at `frame` has an entry in
       `scene.shadow_state_at(frame)`;
     - `ShadowRole::Rig(group)`: any member layer's object at `frame` has an
       entry, or `draw_rig_object_shadow`'s cast-folder fallback would find
       one.
   - Work the state out once per pass, not once per layer, if it is cheap to
     hoist. A real light's shadows are not affected, since `characters_only` is
     false there.
2. **Editor** (`crates/buzz-app/src/editor.rs`):
   - Add `fn characters_on_stage(&self, frame) -> Vec<(ObjectId, String)>`:
     objects at `frame` on stage layers that hold artwork, are not the master
     audio's or an audio guide's, and pass
     `buzz_render::is_character_layer`. The name is the symbol's name, else
     the layer's, as `shadow_panel` names them (app.rs around line 8900).
   - In `shadow_frame_op`, **InsertKeyframe**: if the state as shown at the
     frame has no entry with `on`, add `ObjectShadow::default()` for each
     character. The status then reads `"Shadow keyframe at frame N: shadows for
     A, B — set them in Properties"`. With no character, it reads `"Shadow
     keyframe at frame N — no character on stage; give objects shadows in
     Properties ▸ Object Shadows"`.
   - **InsertBlankKeyframe**: the key holds `ObjectShadow { on: false, ..
     the shown value or default }` for every object in the state shown there
     and every character on stage. Keep the ease rule as it is now.
   - In `toggle_shadow_layer`, when adding a layer that has no keys, seed the
     first key as InsertKeyframe does, and give the same status.
3. Update the doc comments of `ShadowLayer` (`crates/buzz-scene/src/shadow_layer.rs`
   module doc, the "Keys" section) and `shadow_frame_op` to the rule above.
   Update existing tests whose expectations change: F7 now leaves an off
   entry, so `shadow_at(..)` is `Some` with `on == false`. Write **no new
   tests**.

### SH3 — The Shadow row's frames, as on a layer

Model: the light row in `crates/buzz-ui/src/timeline_panel.rs` (around lines
3950–4040) and `light_frame_op` / `light_frames_here` in editor.rs.

1. **Picking:**
   - A click on a cell picks that frame; a drag along the row picks the run it
     covers; Shift+click picks from the frame already picked. The playhead goes
     to the first frame picked.
   - Picked cells are drawn selected, as a layer's are.
   - New `TimelineState::shadow_cells: Option<(u32, u32)>` and
     `TimelineResponse::select_shadow_cells`; editor field
     `shadow_frames: Option<(u32, u32)>` with `shadow_frames_here()`, like
     `light_frames_here`.
   - Selecting a layer, a light or the camera clears `shadow_frames`.
2. **Moving keys:**
   - Pressing inside the picked run and dragging moves the keys in it by the
     drag's whole-frame offset when released. With Alt held, it copies them.
   - A moved key replaces a key already at its new frame. No key goes below
     frame 0.
   - While dragging, outline the run where it would land.
   - A drag that starts outside the picked run picks a run, as now.
   - Response: `move_shadow_keys: Option<(u32, u32, i32, bool)>` (first, last,
     delta, copy). One undo step: `"Move Shadow Keyframes"`, or `"Copy Shadow
     Keyframes"` with Alt.
3. **Frame commands over the picked run**, in `shadow_frame_op`, as
   `light_frame_op` does:
   - Insert Keyframe / Insert Blank Keyframe key each frame of the run.
   - Clear Keyframe / Clear Frames remove every key in the run.
   - Insert Frame shifts later keys by the run's length.
   - Remove Frame removes the run's keys and closes up by its length.
   - Status text names `"frames A–B"` when more than one frame is picked.
4. **Cut / Copy / Paste Frames** (the existing `CutFrames` / `CopyFrames` /
   `PasteFrames` commands, `copy_frames` / `paste_frames` in editor.rs):
   - While the Shadow row is selected, they act on its keys.
   - Copy takes the keys in the picked run, kept relative to its first frame,
     in a new editor field `shadow_clipboard`. Cut also removes them.
   - Paste puts them at the playhead, replacing keys in the span they cover.
   - Add **Cut Frames, Copy Frames, Paste Frames, Clear Frames** to the Shadow
     row's right-click menu, after the existing frame items.
5. **Delete / Backspace** while the Shadow row is selected: clears the keys in
   the picked run, like Clear Keyframe. It deletes no stage objects.

### SHV — Verify (Opus)

- Headless, with throwaway tests deleted afterwards, on a copy of alaxmi5 and
  the user's workspace.json:
  - every key and menu item on the Shadow row;
  - runs picked by click, drag and Shift+click;
  - a key moved and copied by dragging;
  - cut, copy and paste;
  - Delete.
- Pixels: render one frame of a character with no lights. Then check:
  - the grey shadow alone is drawn;
  - after F6 on the Shadow row, exactly one shadow is drawn, in a new place;
  - after F7, none;
  - with the existing empty 3556 key, nothing changes.
- Full workspace suite.

## Status

| Step | State | Notes |
|---|---|---|
| SH1 F6 beside S | todo | done by Opus at the restart, with the app closed |
| SH2 one shadow, keys show it | done | built; shadow tests pass; `shadow_layer_takes_over` (render), `characters_on_stage` (editor); full suites run after SH3 |
| SH3 frames like a layer | done | built; lib suites pass (one unrelated flaky ports test); picking/drag-move in `shadow_row`, `shadow_frames`, `move_shadow_keys`, `shadow_clipboard`; not yet exercised headlessly (SHV) |
| SH3 review fixes (Opus) | done | A drag from a picked run with no key in it picks a run instead of doing nothing; the camera row's doc comment moved back onto `camera_frame_op` |
| SHV verify | done | Throwaway tests, since deleted. **Pixels**, for a symbol character and a layer rig (Cast folder) with no lights, counting pixels that differ from no shadow at all, as (red, other): symbol, grey (0, 1320); an empty key, identical to grey (0 px differ); an entry on, red (1800, 0) with no grey left; an entry off, (0, 0). The rig: grey (0, 1764); empty, identical; on (2360, 0); off (0, 0). **Interaction**, on a copy of alaxmi5 with the user's workspace.json and SH1 applied in memory (Insert Keyframe = F6, S): a click picks frame 21; F6 keys it and gives 3 characters shadows (status names them); S keys 41; a drag picks 61–65; F7 on the run gives 5 blank keys with off entries; Shift+F6 clears them; a drag moves the key 41→46; Alt-drag copies 46→51; menu Copy at 51 then Paste at 81; Delete at 81 removes it; menu Insert/Clear Keyframe at 31; menu Cut at 46; F5 on a run of 11 frames shifts later keys by 11; Shift+F5 closes up; Ctrl+Z undoes. Workspace suite (--no-fail-fast): 197 binaries, 4950 passed, 0 failed. |
