# Clear Keyframe removes only the keyframes selected

User, 2026-12-17: "on pressing X all the keyframes are removed, even the
non-selected ones. Fix it, and make sure there are tests so that this does
not happen again."

The user's X key is bound to Clear Keyframe (`workspace.json` extra_keys).
Alt+X and Shift+X are the user's own scripts clearAllKeyFrames and
clearAllNornalFrames; they are not touched.

## Found

`Editor::frame_op` (`crates/buzz-app/src/editor.rs` ~14388) runs
`l.frames.clear_keyframe(frame)` for **every selected cell**, last frame
first. `LayerTimeline::clear_keyframe(frame)` removes the keyframe that
**owns** `frame`, which is deliberate: Shift+F6 from anywhere inside a span
(test `shift_f6_works_from_anywhere_inside_the_span`).

Across a frame selection this cascades. Take selected frames 10–20 with
keys at 0, 5 and 15:

- frames 20–15 remove 15;
- frames 14–10 are now owned by 5, so 5 is removed too, although it is not
  selected;
- frame 0 is refused.

A long selection walks back through every earlier keyframe.

## Rule

Per layer, decided **once, from the timeline as it was** before anything is
removed:

1. The keyframes whose **start** is a selected frame of that layer are
   removed, and nothing else.
2. A layer with no keyframe starting in the selected frames is left alone
   (C3, user 2026-12-20: "it shall only clear the selected keyframes").
   Only when a **single cell** is picked, or the playhead alone on one
   layer, and no keyframe starts there, is the keyframe of the span it is in
   removed: Shift+F6 from anywhere inside the span, kept.
3. Frame 0's keyframe is never removed (as now).
4. Unselected layers are untouched.

All of this is one undo step.

`LayerTimeline::clear_keyframe` keeps its meaning; the fix is in how
`frame_op` picks what to clear. The camera, shadow and light rows already
remove only at exact frames, so they stay as they are.

## Steps

| Step | What | Status |
|---|---|---|
| C1 | `frame_op` ClearKeyframe per the rule | built |
| C2 | **Tests** (asked for by the user; an exception to "no new tests"), in editor.rs tests, through `e.run(Command::ClearKeyframe)` with a timeline frame selection: (a) keys 0,5,15,25; frames 10–20 selected → only 15 gone; (b) frames 3–16 → 5 and 15 gone, 0 and 25 kept; (c) frames 7–9 (inside the span of 5) → 5 gone only; (d) playhead at 17, no frame selection → 15 gone only; (e) two layers keyed alike, selection on one → the other unchanged; (f) one undo brings all back | built |
| CV | Opus: run the tests, then the suite | done: the 6 clear_keyframe tests pass; with the fix switched off, clear_keyframe_removes_only_the_selected_keys_in_the_middle_of_a_selection fails (the bug reproduced), so the tests guard it; buzz-scene shift_f6 tests pass; buzz-app lib 1319 pass / 0 fail |
| C3 | Several frames picked with no keyframe among them (on one layer, or on one layer of several) removed the keyframe before them. Now they remove nothing there; test (c) changed to match, plus tests for several layers and for a single frame | done; buzz-app lib 1321 pass / 0 fail, all buzz-app integration tests pass; built and installed 2026-12-20 23:15, not yet tried by hand in the app |
