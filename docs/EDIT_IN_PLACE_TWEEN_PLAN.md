# A symbol opened in place sits where it is drawn, mid-tween too

User, 2026-12-16: "if i am tilting a head and then going inside the
eyetemplates symbol in the head, the eyetemplates seem off place and it does
not tilt with the head. fix it"

## Found (copy of alaxmi6, probe deleted afterwards)

- The heads (`rajuFaceSide`, …) sit inside character symbols ("DeepakFront
  deepkaSideRun 1", "… deepkaSideWalk", …), and they tilt by **classic tween**
  between keyframes. Example: frame 5 stores 163.4° but draws 167.9°; frame
  24 stores −179.6° but draws 176.2°. The eye templates inside the heads are
  not tweened (stored = drawn).
- `Editor::enter_instance_in_place` (`crates/buzz-app/src/editor.rs`, ~10806)
  builds `place = inherited_transform(layer, frame) * object.transform` from
  `find_object_at(frame, id)`, which is **the keyframe's stored copy**. The
  renderer draws the same instance from `layers.resolved_at_rigged(layer,
  time)` (tween and rig applied). Mid-tween, the opened symbol, and everything
  opened inside it, lands at the keyframe's angle and place, not the drawn ones.
- The pose-rig path (~16066) already uses `l.frames.resolved_at(frame)`, but
  not the rigged variant the renderer uses.

## Change

| Step | What | Status |
|---|---|---|
| T1 | Place from the resolved (drawn) instance | built |
| TV | Opus: headless check, mid-tween place = drawn | done — alaxmi6 copy, frames 0/5/22/24: opened = drawn (e.g. 161.77° vs old 157.27°); eyes turn with the head |

- In `enter_instance_in_place`, keep `find_object_at` to find the layer and the
  instance (symbol, first frame, origin), but take the **transform** from the
  object of the same id in `scene.layers().resolved_at_rigged(layer, frame)`
  (`iter_owned().find(|(o, _)| o.id == id)`). Fall back to the stored copy when
  it is not there. Use the resolved instance for `resolve_frame` too, so the
  inner frame is the one drawn.
- In the pose-rig path (~16066), use `scene.layers().resolved_at_rigged(layer,
  frame)` instead of `l.frames.resolved_at(frame)`, for the same reason.
- Comment both: user 2026-12-16, a head tilted by tween opened untilted.
- Write no new tests.
