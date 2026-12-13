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

## Round 2 — F6 keeps the picture, keys hold, the row reads like a layer

User, 2026-12-13 evening, in the real app: "I pressed F6 and shadows vanished.
Also when I pressed, no previous frames were made and it looked like tween."

**Found** on a copy of their file, saved at 20:08:

- The key at frame 49 holds all three characters with `on: false`.
- F6 on the pre-key copy at frame 49, with their workspace, gives `on: true`
  for all three, and a second F6 says "already has a keyframe". So F6 did not
  write the off entries; something they tried afterwards did (All off, a
  checkbox, or F7).
- What F6 does do is swap the built-in grey shadow for
  `ObjectShadow::default()`: angle 70, length 0.35, softness 4, darkness
  0.45. That is much shorter and fainter than the grey one (frame 21 render:
  the long diagonal grey shadow became a faint short one). So pressing F6
  visibly takes the shadows away.
- Keys **blend** to the next key (`ShadowLayer::state_at_in` lerps with
  `before.ease`). The row tints the run between keys as a tween
  (`shadow_row`, `blending`).
- Frames before the first key draw as `Empty`: no blank keyframe at frame 1
  and no span up to the key, unlike a layer.

### SR1 — F6 keys what is shown (Animate: a new keyframe copies the picture)

1. `buzz-scene` shadow_layer.rs:
   `pub fn ObjectShadow::from_light(light: &buzz_light::Light) -> Option<ObjectShadow>`
   - It uses `buzz_light::shadow_throw(light, 0.0)`. For
     `ShadowThrow::Ground { away: Some(a), stretch: Some(s), lamp: None, adjustment }`
     it returns:
     - `angle = atan2(a.y, a.x)` in degrees, 0..360;
     - `length = s`;
     - `offset = adjustment.offset`, `scale_x/scale_y` from the adjustment,
       `skew = adjustment.skew_x` in degrees;
     - `softness 0`, `darkness = light.shadow_strength`, `color` BLACK,
       `on: true`.
   - Anything else (a lamp, a wall fall, no shadows) gives `None`.
   - This is how the renderer draws the grey shadow: black, a hard edge, an
     alpha group at `shadow_strength`, thrown by `shadow_throw` (document.rs
     about line 4894, `Caster::draw`).
2. editor.rs `key_shadows_as_inserted`:
   - When none is on, each character gets the shadow the frame's light
     throws, not `ObjectShadow::default()`.
   - That light is the renderer's choice (document.rs about line 3696):
     `scene.lights().resolved_at_rate(frame, fps)`, then
     `.with_character_shadows().unwrap_or(rig)` on the main timeline, then
     `rig.key()` and `ObjectShadow::from_light`.
   - Fall back to `ObjectShadow::default()` only when that gives `None`, for
     example when character shadows are switched off and nothing is lit.
   - Pass the seed in from `shadow_frame_op`, worked out once per frame like
     `characters`.
3. Update the status text: "Shadow keyframe at frame N: shadows for A, B —
   as the light throws them; change them in Properties ▸ Object Shadows".

### SR2 — Keys hold, like a layer's; a tween only when asked for

1. `ShadowKey` gets `#[serde(default)] pub tween: bool`. Keys in existing
   files load as `false`, so they hold.
2. `state_at_in`: blend from `before` to `after` only when `before.tween`.
   Otherwise return `before.shadows` as they are.
3. Rewrite the module doc ("Keys") to say so.
4. editor.rs `set_tween` (`shadow_selected` branch, about line 11433):
   - Create Classic or Motion Tween sets `tween = true` on the key governing
     the playhead, with `ease` Linear or `camera_track::SMOOTH` as now. It
     needs a later key to go to; otherwise say "Tween: a later Shadow keyframe
     is needed".
   - Remove Tween (and a tween request that `!is_active()`) sets
     `tween = false`.
   - Route `Command::RemoveTween` while `shadow_selected` here if it is not
     already.
   - Replace `ShadowLayer::set_ease_at` with
     `set_tween_at(frame, Option<Easing>)` (None = remove), or extend it.
5. New keys (F6 `key_as_shown`, F7, paste, copy-drag) start with
   `tween: false`. F7 stops copying the governing key's `ease`; that copy
   belongs to the tween, not to the key.
6. The Shadow row menu (timeline_panel.rs about line 3584) also offers
   **Remove Tween** (`TweenRequest::Remove`) when the playhead's governing key
   is tweened.

### SR3 — The row draws like a layer (timeline_panel.rs `shadow_cell`, `shadow_row`)

- **With at least one key, and the first key after frame 1:** frame 1 is
  `BlankKeyframe` (the built-in shadows hold there), frames up to the first
  key are `Span`, and the frame just before the first key is `SpanEnd`. This
  is drawing only: it is not a stored key.
- **With no keys:** frame 1 is `BlankKeyframe` and the rest is `Empty`, as
  in a new empty layer.
- **A key:** `Keyframe` when any entry is on, `BlankKeyframe` otherwise, as
  now.
- **Between keys:** `Span`, with `SpanEnd` on the frame before each later
  key and on `end`.
- **The tween wash** (`TweenCell`, `arrow: true`) only on the run after a
  key whose `tween` is true. No wash on a plain hold.
- Click, pick, drag and the menu on frame 1's drawn blank key behave as on
  any frame: F6 there makes a real key.

### SR4 — Docs

Wherever the Shadow row is described for the person using it:
- what F6 now copies;
- that keys hold;
- that a tween is chosen from the row's menu.

Find those docs with `rg -l "Shadow row|Shadow layer" docs`. Write **no new
tests**. Fix existing tests whose expectation was blending or the default
seed, and list each one.

### SRV — Verify (Opus)

Headless, on the pre-key copy of alaxmi5 with the user's workspace:
- F6 at frame 49 leaves the render as it was (renderer noise only).
- A frame between key 49 and the next key shows key 49's shadows (hold).
- Create Classic Tween on the row blends, and Remove Tween holds again.
- The row's cells, as SR3 says.
- Workspace suite.

## Status

| Step | State | Notes |
|---|---|---|
| SH1 F6 beside S | done | workspace.json backed up (workspace.json.bak-2026-12-13-f6), then keymap InsertKeyframe cleared so F6 is back beside S |
| SH2 one shadow, keys show it | done | built; shadow tests pass; `shadow_layer_takes_over` (render), `characters_on_stage` (editor); full suites run after SH3 |
| SH3 frames like a layer | done | built; lib suites pass (one unrelated flaky ports test); picking/drag-move in `shadow_row`, `shadow_frames`, `move_shadow_keys`, `shadow_clipboard`; not yet exercised headlessly (SHV) |
| SH3 review fixes (Opus) | done | A drag from a picked run with no key in it picks a run instead of doing nothing; the camera row's doc comment moved back onto `camera_frame_op` |
| SHV verify | done | Throwaway tests, since deleted. **Pixels**, for a symbol character and a layer rig (Cast folder) with no lights, counting pixels that differ from no shadow at all, as (red, other): symbol, grey (0, 1320); an empty key, identical to grey (0 px differ); an entry on, red (1800, 0) with no grey left; an entry off, (0, 0). The rig: grey (0, 1764); empty, identical; on (2360, 0); off (0, 0). **Interaction**, on a copy of alaxmi5 with the user's workspace.json and SH1 applied in memory (Insert Keyframe = F6, S): a click picks frame 21; F6 keys it and gives 3 characters shadows (status names them); S keys 41; a drag picks 61–65; F7 on the run gives 5 blank keys with off entries; Shift+F6 clears them; a drag moves the key 41→46; Alt-drag copies 46→51; menu Copy at 51 then Paste at 81; Delete at 81 removes it; menu Insert/Clear Keyframe at 31; menu Cut at 46; F5 on a run of 11 frames shifts later keys by 11; Shift+F5 closes up; Ctrl+Z undoes. Workspace suite (--no-fail-fast): 197 binaries, 4950 passed, 0 failed. **Re-checked 2026-12-13 evening** after the Animate 2023 keymap import and exact modifier matching: a fresh copy of alaxmi5 and the user's imported workspace.json, driven through the real UI (throwaway tests, deleted). F6 at 21 keys 3 characters, and the grey shadow gives way to the layer's (8675 px). S and X at 41 add and clear. F7 at 61 turns all three off (1170 px), and Shift+F6 clears it. Clicking the key and dragging moves it 21→26; Alt-drag copies; menu Copy and Paste Frames work; Delete and Ctrl+Z work. In Properties ▸ Object Shadows, each object's section opens with its arrow, and dragging Darkness 45%→85% darkens the render visibly. |
| SR1 F6 keys what is shown | done | built; `ObjectShadow::from_light`, `Editor::shadow_thrown_at` seeds `key_shadows_as_inserted` (also the Shadow button's first key); lib suites pass (scene 721, ui 445, render 119, app 1313) |
| SR2 keys hold, tween on request | done | built; `ShadowKey::tween` (also in `ShadowKeyDto`, buzz-doc serial.rs), `set_tween_at`, F7 no longer copies ease; row menu Remove Tween comes with SR3; lib suites pass (scene 721, ui 445, render 119, app 1313) |
| SR3 row draws like a layer | done | built; `shadow_cell` (drawn blank key at frame 1, span to first key, SpanEnd before each key), tween wash only after a tweened key (`arrow: true`), menu offers Remove Tween when the key is tweened; lib suites pass (scene 721, ui 445, render 119, app 1313) |
| SR4 docs | done | no doc described the Shadow row; added "The Shadow row" bullet to docs/USER_GUIDE.md §13 (F6 copies, keys hold, tween from menu); module doc in shadow_layer.rs rewritten in SR2 |
| SRV verify | done | Throwaway check (deleted) on the pre-key copy of alaxmi5 with the user's workspace: F6 at 49 keys 3 characters at the light's own shadow (angle 145.6, length 1.187, softness 0, darkness 0.45) and **0 of 518,400 pixels change** in the frame. A key at 101 with darkness 0.9 leaves frame 75 at 0.45 (hold). Row menu Create Classic Tween: 75 goes to 0.67, "Shadow tween set". Remove Tween: back to 0.45. Row cells reviewed in code (blank key at 1, span to the first key, SpanEnd before each key). Unit suites: scene 721, ui 445, render 119, app 1313 pass. |
