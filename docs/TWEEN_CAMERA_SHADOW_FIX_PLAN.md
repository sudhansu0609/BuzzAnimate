# Tween on a cast character, camera controls, shadow at the feet — fix plan (2026-12-12)

User 2026-12-12: "when I do a classic tween on a character moving on screen, when I press play I
don't see the tween"; "the camera controls are no more available and seen"; "the shadow is not
close to the character's feet". The running app (`target/release`, built 11 Dec 23:34) has every
source change; these are bugs in the current code.

## What was measured (scratch examples `zz_tween_repro`, `zz_shadow_repro`, user's own Cast)

**Tween.** RADHE cast with life (Cast panel default): `body` (the root the head and arms follow)
gets a breathing key every 4 frames, all classic: `0c 4c 8c … 24c 28c`. Moving the character at
frame 24 changes only key 24. Body x by frame 0, 6, 12, 18, 23, 24: `236 235 234 234 460 536` —
it stands still and lurches in the last 4 frames, then key 28 pulls it back. The legs
(`leftThigh`, `rightThigh`, own roots, no breathing) tween smoothly `249 → 549`, so mid-tween
the legs slide away from the body. Pressing C on those spans (all classic already) *removes*
the tweens (toggle, user 2026-11-28).

**Explode.** With every part selected (what Cast-into-Shot leaves selected, or a marquee), a
move moves each object once for itself and once more per ancestor in the follow chain
(`transform_selection`, editor.rs ~4734): ALAKSHMI wrist moves 1500 for a 300 drag, RADHE head
600 and palm 1200.

**Shadow.** RADHE's rig has three roots (`body`, `leftThigh`, `rightThigh`).
`rig_shadow_groups` (buzz-render document.rs ~4416) groups by follow root, so the shadow set on
`body` is thrown from the body's bottom (the hips), not the feet.

**Camera.** The on-stage camera strip shows only with the Camera tool or the camera row
selected. The user's tool strip is 40 pt wide (one tool per line); `TOOL_ROWS`' last line
`[Hand, Zoom, Camera]` collapses to one button showing Hand, so Camera is only behind a
right-click / press-and-hold.

## Steps

| # | Step | Status |
|---|------|--------|
| T1 | Move of parent + child together moves the child once | done |
| T2 | `Keyframe::generated` flag, saved; set on keys Add Life / cast breathing / moods write | done |
| T3 | A move at a key carries across the generated keys around it | done |
| T4 | C ignores generated spans when deciding "all classic already" | done |
| T5 | One shadow per Cast character, from all its roots' feet | done |
| T6 | Camera tool on a line of its own in the tool strip | done |
| T7 | Test (user OK'd 2026-12-12 after asking why it wasn't caught): `the_camera_is_one_click_away_on_the_slimmest_tool_strip` in app.rs `slim_tools_and_flyout_tests` | done: passes; fails with the old TOOL_ROWS (checked by reverting tools.rs) |
| V  | Verify: RADHE all parts x 236→310→384→459→523→536 (0..24), holds 536±1 to 47, legs with body; ALAKSHMI wrist moves 300 not 1500; shadow (red, and the light's grey) starts at the feet; frame sheet moves evenly. Full suite (--no-fail-fast): 4946 passed, 4 failed = wgpu Out of Memory under parallel load, all pass alone (buzz-render 168/0); drag-drop 12 ms timing test flaked once (13.04 ms), passes alone 3/3. Release build 2026-12-12 19:50 | done |

### T1 — no double move through layer parenting
`Editor::transform_selection` (crates/buzz-app/src/editor.rs): drop from `moves` every object
whose layer has, up its `follows` chain (bounded by the layer count), a layer holding another
selected object in `moves`. That object inherits the move. Applies to the puppet path too.

### T2 — generated keys
- `buzz_scene::Keyframe` gains `pub generated: bool` (doc: written by the automation, such as
  breathing from Add Life, casting, or a mood, not by hand; a move of the character carries
  across it, see T3). `Keyframe::new` sets false; every `Keyframe { … }` literal in the
  workspace gets `generated: false`, except `merge.rs`, which carries the source's.
  `insert_keyframe` (F6 / auto-key) makes `false`.
- buzz-doc `KeyframeDto`: `#[serde(default, skip_serializing_if = "is_false")] generated: bool`,
  both directions, so old files load unchanged and plain keys save as before.
- Marking: in crates/buzz-app/src/scene_life.rs, a helper that snapshots every layer's
  `(start → Arc ptr of objects)`, runs the writer, then sets `generated = true` on keys with
  `start` in `from..to` that are new or whose objects `Arc` changed. Wrap the writes in `life_of`
  (perform_on + write_blinks) and in `apply_mood`. Keys the call did not write keep their flag.

### T3 — a move carries across generated keys
In `transform_selection`, inside the same `doc.edit`, after `update_object`: for each moved
object (`id`, local `Δ`) on layer `L`, let `E` = the start of the key that was edited (the key
governing `at.frame` after the edit). Then on `L`:
- the edited key's `generated = false` (it is now the user's key);
- `P` = start of the last non-generated key before `E`, else the first key's start. For every
  generated key `k` with `P < k.start < E`, only when `L`'s key at `P` has an active tween:
  `w = (k.start − P) / (E − P)`, and the object with the same id gets
  `o.transform = lerp_affine(IDENTITY, Δ, w, 0) * o.transform`
  (`buzz_scene::tween::lerp_affine`; for a translation this is `translate(w·d)`);
- for every generated key after `E`, up to (not including) the next non-generated key: the
  object with the same id gets the full `Δ`.
Objects not found by id in a key are skipped. A drag is many small `Δ`s; the weights do not
change during it, so the sum is the same as one move.

### T4 — C with generated keys
`Editor::toggle_classic_tween`: compute `all_classic` only over spans whose start key is not
generated. If none are left, create (Tween::classic). `set_tween` is unchanged.

### T5 — one shadow per Cast character
`rig_shadow_groups` (crates/buzz-render/src/document.rs): after `follow_roots`, roots that share
a `cast_character_folder` are merged into one group. Its root is the root with the most layers
following it (ties: earlier in stack order). Every member layer of the merged roots maps to it
in the returned roots map. Layers in the same cast folder that are in no follow chain
(`casts_with_rig`, not empty) join that group too. The existing test
`a_characters_parts_throw_one_shadow_from_its_feet_and_keep_it_across_poses` must still pass.

### T6 — Camera on its own line
crates/buzz-ui/src/tools.rs `TOOL_ROWS` last section: `&[&[Hand, Zoom], &[Camera]]`. Keep the
tools.rs tests green.

### V — verification (Opus)
- `zz_tween_repro RADHE` (all parts, and `ROOT_ONLY=1`), ALAKSHMI: positions rise evenly from
  frame 0 to 24 on every part, body and legs together, and stay at frame 28+. No part moves more
  than the drag.
- `zz_shadow_repro RADHE ALAKSHMI MISHRA JI`: red shadow starts at the feet row.
- `cargo test --profile fasttest` on buzz-scene, buzz-doc, buzz-ui, buzz-render, and the buzz-app
  tween, shadow, camera and life tests, then the workspace suite.
- Release build, so the user's next app start has the fixes.
