# Shadow layer, round 2: a layer like any other, and shadows moved on the stage

User, 2026-12-21: "the shadow layer shall look same as other layers with
keyframes, blank keyframes and normal frames and shall support all actions like
other layers. fix it. and I shall be able to manipulate shadows of individual
objects."

Earlier rounds: docs/SHADOW_ROW_LIKE_A_LAYER_PLAN.md (SH1–SH3, SR1–SR4: keys,
picking, moving, copy/paste, tween on request). That round drew the row in its
own violet and left shadows editable only as numbers in Properties ▸ Object
Shadows.

## What is different from a layer today (read in code)

| # | Where | Today | A layer |
|---|---|---|---|
| D1 | `timeline_panel.rs` `shadow_row` → `draw_frame_cell(.., blank=false, .., Some(shadow_fill()), ..)` | occupied cells in violet `shadow_fill()`; blank stretches drawn as if they held art | paper colour (`None`), a blank key's span drawn with `blank = true` |
| D2 | `shadow_row` name column | violet wash over the name, `FontId::proportional(11.0)` text | the layer row's own name drawing |
| D3 | `shadow_cell` | with no keys: a blank key at frame 1, every other frame `Empty` | a new layer: blank key at frame 1 held to the end of the film |
| D4 | `shadow_row` tween wash | `shadow_tween_tint()` violet-grey | `tween_cell`: `TweenKind::timeline_tint()` through `crate::theme::tween_tint` |
| D5 | row menu | 5 frame actions, Cut/Copy/Paste/Clear Frames, Classic/Motion/Remove Tween | `frame_context_menu`: also Reverse Frames, Select All Frames … |
| D6 | `editor.rs` `shadow_frame_op` | `ReverseFrames` falls through to the layers (wrong rows) | reverses the picked run |

No stage interaction exists for a shadow at all (D7).

## Steps

### V1 — the row is drawn as a layer (buzz-ui `timeline_panel.rs`)

- `draw_frame_cell` for the Shadow row with `occupied_fill = None`, and
  `blank = true` on every cell governed by a blank key (a key whose entries are
  all off, and the drawn blank key at frame 1 before the first real key).
  Keyframe cells (a key with any shadow on) and their span: not blank.
- No keys: the drawn blank key at frame 1 holds to `end` (the film's last frame)
  with a `SpanEnd` there, as a fresh layer's does. Keep `end` as now.
- Tween wash: the same tint a layer's Classic tween gets
  (`TweenKind::Classic.timeline_tint()` via `crate::theme::tween_tint`), the
  arrow on the last tweened frame as now.
- Name column: no violet wash. The selected row uses `Palette::row_selected()`
  as now. The name is drawn with the same font, colour and inset a layer
  row's name uses (find it in the layer row drawing and reuse it; factor a small
  helper if needed). Eye and lock stay where they are.
- Remove `shadow_fill()` and `shadow_tween_tint()` if nothing else uses them.
- Do not change the Camera row or light rows.

### V2 — every layer action on the row (buzz-ui menu, buzz-app editor)

- Row menu: the same order and items as `frame_context_menu` where they mean
  something for shadow keys: Cut/Copy/Paste Frames (with shortcuts), separator,
  Insert Frame, Remove Frame, Insert Keyframe, Insert Blank Keyframe, Clear
  Keyframe (`frame_action_items`), Clear Frames, Reverse Frames, Select All
  Frames (picks the whole row 1..end), separator, Classic Tween, Motion Tween,
  Remove Tween (Remove only when the governing key is tweened, as now). Leave
  out Mood, "Select All Layers at This Frame" and Shape Tween.
- `Editor::shadow_frame_op`: handle `FrameOp::ReverseFrames` — within the picked
  run `(a, b)`, a key at `f` goes to `a + b - f`; one undo step labelled
  "Reverse Frames"; locked row refuses with `SHADOWS_LOCKED`.
- `Command::SelectAllFrames` while `shadow_selected`: picks the row's whole run
  (`shadow_frames` / however the picked run is stored) instead of every layer.
- Check, with headless tests through `App::build_ui` or `Editor::run`, that F5,
  Shift+F5, F6, F7, Shift+F6, X (Clear Keyframe only on the selected frames),
  Delete, Ctrl+X/C/V, Reverse and Select All act on the Shadow row's keys and
  nothing on the layers changes.

### V3 — a shadow is picked and moved on the stage (buzz-render, buzz-app)

**Outline, from the drawing code.** In buzz-render, factor the geometry out of
the drawing: for frame `f`, every shadow the Shadow layer draws, as
`ShadowOutline { object: ObjectId /* the id whose ObjectShadow settings it uses */, caster: Rect, thrown: Affine }`
in stage (document) coordinates — the same `caster` and `thrown`
`draw_object_shadow`/`draw_rig_object_shadow` use (follow-light throw with the
adjustment on top, else `ObjectShadow::affine_at`). One function computes
`thrown` and both the drawing and `pub fn shadow_outlines(scene, frame, …)`
call it, so the outline can never disagree with the picture. If the drawing's
`drawn_bounds(builder, …)` cannot be had outside a render, use the scene's own
bounds for the caster and test that the result equals the drawn landing rect
for a plain symbol, a layer rig (Cast folder) and a following-light shadow.

**Decided (Opus, after reading `draw_object_shadow`):** record, don't
recompute. `caster` and `thrown` live in the plane of `ctx` and
`ctx.projection` carries that plane to the render surface. So the renderer
keeps a list, cleared when a frame's render starts, and
`draw_object_shadow` (both the `Own` and the `Rig` routes) pushes one
`ShadowOutline { object, quad: [Point; 4] /* caster corners through thrown,
then through ctx.projection: surface pixels */, plane_to_surface:
Option<Affine> /* ctx.projection.as_affine() */, feet: Point /* surface */ }`
per shadow it draws, the memo route included. `object` is the id whose
`ObjectShadow` settings were used (the object for `Own`; for a rig, the part
the settings came from — the root's, else the one found). The app reads the
list after the stage render and maps surface pixels to egui points the way the
stage maps its picture. A screen drag becomes a plane offset through the
inverse of `plane_to_surface`'s linear part.

**Interaction**, only while the Shadow row is the selected row
(`shadow_selected`) and it is not locked:

- The stage outlines each shadow's quad (`thrown` applied to `caster`'s four
  corners) with a thin dashed line in the selection colour; the picked one solid
  with handles.
- **Selection tool (V)**: a press inside a quad picks that object's shadow
  (`Editor::picked_shadow: Option<ObjectId>`); Properties ▸ Object Shadows opens
  that object's section. Dragging moves it: `offset += delta` (stage units). A
  press outside every quad clears the pick and does nothing else (no marquee of
  objects while the Shadow row is selected).
- **Free Transform (Q)**: handles on the picked quad. Corner handles scale
  (`scale_x`, `scale_y`, Shift keeps the ratio) about the feet; side handles
  skew (`skew`); the rotate zone outside a corner turns `angle` (the fall
  direction) about the feet — refused with a status line when the shadow is
  following a light that throws one ("This shadow follows the light: turn off
  Follow light in Properties to turn it").
- Arrow keys nudge the offset 1 unit, Shift 10. Delete turns the picked shadow
  off (`on = false`), not the key and not the object.
- Every change goes through `Editor::set_object_shadow` (keys exactly as the
  Properties fields do). A drag is one undo step: the doc edit label "Shadow"
  already coalesces consecutive edits — confirm, else make it so. The preview
  during a drag is the real shadow (the same edit), so preview == commit.
- Leaving the Shadow row (clicking a layer) clears `picked_shadow` and restores
  the normal tools.
- Speed: outlines computed once per frame/revision and cached; a drag move must
  stay well under a frame (measure on a scene with 20 casters: < 4 ms a move).

## Tests (headless only; no real mouse, no ui-snapshot renders)

- V1: the cell kinds and fills the row draws (expose what is needed for a test,
  e.g. a `pub(crate)` fn returning `(FrameKind, blank, fill)` per frame), for:
  no keys; one shadow key; a blank key after a shadow key; a tweened key.
- V2: each command above through `Editor::run`, checking shadow keys and that
  layers are untouched.
- V3: `shadow_outlines` equals the drawn landing rect (three cases above);
  pick + drag moves the offset by the drag; Free Transform corner doubles
  scale; skew; rotate refused while following a light; Delete turns it off;
  locked row refuses; one undo step per drag; drag in a parented/depth
  context lands under the pointer (see `seen_to_layer` / `layer_to_seen`).

## Status

| Step | State | Notes |
|---|---|---|
| Plan | written 2026-12-21 (Opus) | |
| V1 row drawn as a layer | done 2026-12-21 | `shadow_blank`, `shadow_tween_cell`, `shadow_cell_look`; paper fill, Classic tint, layer-style name, no-keys blank key held to end; test `the_shadow_row_is_drawn_like_a_layer`; buzz-ui lib 446 passed 0 failed |
| V2 every action | done 2026-12-21 | full row menu, `shadow_frame_op` ReverseFrames, SelectAllFrames on the row; test `every_layer_frame_action_works_on_the_shadow_row_keys`; buzz-app lib 1381 passed 0 failed |
| V1/V2 review (Opus) | done | Reverse Frames moved keys to first+last-f, which does not turn round what a *holding* key shows; rewritten: a key governing [k,e) lands at first+last+1-e, the held-in state counts as a key at `first`, the frame after the run is pinned. Test asserts what frames 0-6 show. Shadow tests 6/6 |
| V3 shadows on stage | done 2026-12-21 (Sonnet), awaiting Opus review | Renderer records each drawn shadow (`ShadowOutline`, `DrawCache::shadow_outlines()`, points in builder document space; also `caster`, `thrown`, `following_light`). Stage: dashed outlines, picked solid + handles (`stage::draw_shadow_outlines`); Properties section opens on pick. Selection: pick + drag = offset; Free Transform: corner scale (Shift keeps ratio), top/bottom sides skew, left/right stretch across, rotate zone turns angle (refused while following a light); arrows nudge, Delete switches off; all via `set_object_shadow`, one undo step per drag (`editor/shadow_stage.rs`). Tests: buzz-render `the_recorded_outline_*` (3, real GPU pixel diff), buzz-app `editor::shadow_stage_tests` (12; drag move 20 casters ~0.001 ms) |
| Review (Opus) | done | Renderer change records only (pixels unchanged). Fixed: the window took outlines from whatever the renderer drew last, so a background encode's stand-in (none) or a frame encoded ahead (the next frame) could blank or shift the outline; now `DrawCache::shadow_outlines_frame` says which frame, and the editor keeps the last outlines of the frame on screen (test `outlines_drawn_for_another_frame_leave_the_ones_on_screen`). The speed test now checks the shadow moved before release. Shadow tests 19/19 |
| Full test run, build, install | tests done 12:30: 5,059 pass; 8 fail only with GPU programs side by side (Out of Memory / timing), all pass alone (face_rig 2/2, headless_video, encode_ahead, frame_budget). Built + installed 12:33, app reopened and responding |
