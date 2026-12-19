# Paste Frames always lands on the selected frames

User, 2026-12-18: "I copied and pasted frames of a character to the same
character's another pose but the frames did not get pasted on the selected
frames, they got pasted on new layers. Make sure this does not happen again."

## Found

- `paste_frames` (editor.rs) uses the selected cells only when the timeline
  open is the one copied from (`clip.source == here`). Another pose is another
  symbol, so the paste goes to `paste_frames_as_layers`: always new layers.
  `copied_frames_paste_into_another_timeline_as_new_layers` locks that in.
- Poses stack their layers differently (alaxmi6: `Leftpalm1` is under the
  thighs in "deepakSide 6", near the top in "deepkaSideWalk"; 17 against 18
  layers), so by position alone a palm would land on a thigh's layer.
- `paste_frames_as_layers` brings a second copy of a symbol edited since the
  copy, even in the same document. Pasting itself edits symbols
  (`match_frames_inside`), so a second paste would duplicate them.

## Rule

1. If the open timeline has any layer that holds frames, Paste Frames lands on
   the selected cells, whatever timeline, scene or document they came from.
   `paste_frames_as_layers` is only for a timeline with no such layer.
2. Default row of copied layer `i` of `n`: when exactly `n` frame rows are
   selected, the `i`-th selected one; otherwise `rows[first + clipped.row]`,
   as now.
3. Pasted in **another** timeline, by name when at least three quarters of
   the copied layers with a drawing find their name (capitals ignored) among
   the selected and default rows, each row once. One without a namesake takes
   its default row if free, else the first free one. Otherwise (front to back
   view: 8 of 15 names in common, the shirt ended on the row "sound") by
   order, rule 2, which keeps the stacking as copied. In the same timeline
   only rule 2 applies (as Animate).
4. A copied layer with no row left gets a new layer, just below the row the
   copied layer before it went to and in the same folder (above the topmost
   pool row when there is none before it). It is named like the copied layer
   when pasted elsewhere, `Layer_n` as now in the same timeline. Elsewhere, one
   with nothing drawn and no row (by name: no namesake) is skipped.
5. Same document: a symbol whose id is in the library is used as it is, edited
   or not. Another document: only an identical one is shared, as now; the rest
   come along with their pictures.
6. Nothing is brought in and no undo step is made when every row is locked.
7. One frame or a range selected, the paste is on those frames (user
   2026-12-18): it starts at the first selected frame, and on a selected row
   the old keyframes through the **end of the selected range** are replaced
   too, the last pasted drawing holding to the range's end. Copied frames
   longer than the range run on past it. No keyframe is added after it.

## Steps

| Step | What | Status |
|---|---|---|
| O1 | Rules 1–6 in `paste_frames` / `copy_frames` | built |
| O2 | Rewrite the test that locked in the old rule: pose to pose, reordered layers, then another document | built |
| O3 | Rule 7: a range longer than the copy is replaced whole | built |
| OV | Opus: probe on an alaxmi6 copy between real poses; existing suites | done: deepakSide 6 <-> deepkaSideWalk, 15 parts each on its own layer, no layer or symbol added, also a second time; DeepakFront -> DeepakBack by order, stacking kept; radhe Walk Back -> radhe Back adds one layer (Layer_1 has a drawing and Back has one row fewer); one cell; range 50-60 filled, key 65 kept; undo; the file opened again as another document. buzz-app lib 1319 pass / 0 fail, 63 integration programs 423 pass / 0 fail. Not yet tried by hand in the app |

# Round 2: pasted parts stay where they were copied

User, 2026-12-18: "when pasted the positions and pivot points changed, fix it.
Also on right click I don't have copy or paste frame options."

## Found (copy of alaxmi6, drawn place = `inherited_transform` x `resolved_at_rigged`)

- A layer that follows another is drawn at
  `lead drawn x lead rest^-1 x stored`. Each pose has its own rest poses
  (and some other leads), so the same stored transform draws elsewhere, the
  pivot with it. deepakSide 6 -> deepkaSideWalk: 11 of 15 parts moved, worst
  743 px; DeepakFront -> DeepakBack 1532 px.
- `copy_frames` keeps only the drawings: a keyframe's tween, ease and colour
  effect are lost, the in-betweens freeze, a copy starting inside a tween
  takes the tween's start pose, and each key's object gets its own id (a tween
  pairs objects by id).
- The frame right-click menu never had Cut / Copy / Paste Frames.

## Rule

P1. **What is copied is what the frames showed.** A copied layer is a
    `FrameSegment` made by a new `LayerTimeline` function
    (`copied_span(first, last, reference, graphics)`): `segment`, but
    - a key made at `first` inside a span holds what that frame drew (tweened
      with `reference`, the lead's rest pose, as `resolved_at_rigged` does)
      and its graphics carry on (`insert_keyframe_carrying_on`);
    - when the last key tweens on to a key past `last`, a key at `last` holds
      what that frame drew, graphics carrying on;
    - the last key has no tween out of it: it must not tween on to whatever key
      follows where it lands;
    - labels, sounds and `generated` are left out, as before.
P2. **Pasting writes the segment whole**: tween, ease and colour with it, fresh
    object ids, the same id for the same object on every key of a layer. The
    key replaced at the landing frame keeps its own label and sound. Frames
    after it are not keyed (round 1, rules 4 and 7 stand).
P3. **Pasted in another timeline, each part is drawn where it was copied.** At
    copy time each layer also keeps: the layer it follows, its `follows_bone`,
    the lead's effective rest (`rest_pose`, else the first keyframe's pose, as
    `motion_of_bone` works it out), and `inherited_transform` at each key. After
    every segment is written, leads before followers, per pasted layer:
    - its lead there is the row its copied lead was pasted onto (same
      `follows_bone`): every object's transform becomes
      `rest_there x rest_copied^-1 x stored`, which is exact on every frame,
      tweens too;
    - otherwise, per key:
      `inherited_there(key)^-1 x inherited_copied(key) x stored`.
    A matrix with no inverse leaves the stored transform. Pivots are in the
    object's own coordinates and are not touched. In the same timeline nothing
    is converted: the part stays on its own lead, as Animate.
P4. A lead there with followers and no `rest_pose` gets its present effective
    rest recorded before a paste replaces its first keyframe; otherwise its
    followers would shift on every other frame.
P5. The frame right-click menu has Cut Frames, Copy Frames and Paste Frames
    with their shortcuts.

## Steps

| Step | What | Status |
|---|---|---|
| P1 | `copied_span` (an eased tween the range cuts is baked, one key per frame, so it draws the same) | built |
| P2 | Paste writes segments | built |
| P3 | Drawn place kept across timelines, P4 with it | built |
| P5 | Right-click menu | built |
| PV | Opus: drawn place and pivot on every copied frame, alaxmi6 copy; existing suites | done: 6 pose pairs x 3 ranges, 0 of 14-15 parts moved, 0.00 px (was up to 1532); some parts only and another file: 0.00 px on the landing frame, no other part changed; simulated right-click: Cut/Copy/Paste Frames run and keep the range. An eased tween cut by the copied range is keyed on every copied frame, since half an ease curve can't draw the same. Workspace 4955 pass, 1 timing test (frame_budget) failed under parallel load and passes 5 of 5 alone (9.4 ms). Not yet tried by hand in the app |
