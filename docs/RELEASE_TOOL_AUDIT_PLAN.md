# Release tool audit (2026-12-20 night, release 2026-12-21 morning)

User: "check the app and make sure the tools work fine as they are supposed to
... the drawing tools shall be smooth and exactly how they work for Animate and
also for painting tools with additional features ... add tests and run all tests
to make sure no regression ... rebuild and restart."

Safety copy of the uncommitted tree before any edit:
`F:\BuzzAnimate-backups\2026-12-20-before-release`.

## What the audit found (read in code, each with its place)

| # | Finding | Where |
|---|---|---|
| T1 | **Pen is not a pen**: a drag lays one straight line, a click does nothing. No anchors, no curves, no closing. | `tools.rs` `build_shape_path`, `finish_drag` |
| T2 | **Strokes start late.** The stage tells the tool about the press only once egui calls it a drag (6 px moved, or 0.8 s held). The first 6 px become one straight segment, a stroke shorter than 6 px becomes a dot, pressing and holding shows nothing. | `app.rs` `handle_stage_input` |
| T3 | **Double-click with any tool opens/leaves a symbol.** Two quick Brush dots on empty stage inside a character leave it. Animate: arrow tools only. | `app.rs` double_clicked → `Editor::enter_or_leave_at` |
| T4 | **Zoom drag draws a box and does nothing.** Animate zooms the box to fill the stage. | `tools.rs` `finish_drag` |
| T5 | **PolyStar has no options**: always one five-pointed star, upright, drawn corner to corner. Animate: polygon/star, 3–32 sides, star point size; drawn from its centre, turning with the pointer. | `build_shape_path`, `star_path` |
| T6 | **No Alt (draw from centre)** for Rectangle, Oval, Line; Rectangle has **no corner radius**. | `build_shape_path` |
| T7 | **Dashed / Dotted does nothing**: the Style box is never read by any renderer. | `DrawStyle::stroke_kind` |
| T8 | **Pencil has no Straighten / Smooth / Ink**; it silently follows the Brush's smoothing and nothing in its options says so. | `pencil_shape`, `tool_options_panel` |
| T9 | **On a layer moved by its parent, or at a depth, drawn artwork landed 56-73 px from the pointer**; the Eraser missed; Subselection points, Free Transform corners and the arrow's edge bending were off. | `Editor::add_shape` and its relatives |
| T10 | On a later keyframe, Subselection and Gradient Transform showed the first keyframe's points. | `subselected_shape` |
| T11 | Symbols and assets dropped from the Library ignored the open symbol's place and the camera. | `place_symbol_at` etc. |
| T12 | **Bone and Asset Warp ignored layer parenting and depth**: bones built, found, posed and drawn off the artwork on a carried layer. | `rigging.rs` |
| T13 | Magic Wand, cutting, brush-from-selection, trace and others read the **first keyframe's** copy of an object. | `find_object` callers |
| T14 | **Snapping**: clicks (Bucket, Ink Bottle, Wand, Eyedropper, Zoom) were pulled onto nearby edges; snap targets ignored parenting; a Subselection point snapped to its own shape and stuck. | `snap_for_tool`, `snap` |
| T15 | **Marquee on a turned view** (character at a tilt, rotated canvas) was drawn between the wrong corners and picked by different edges. | `objects_in_frame`, stage `Preview::Marquee` |
| T16 | **First Eyedropper use froze the window 2-6 s** (its renderer was made on the spot). | `SeenSampler` |
| T17 | `J` picked Motion Path though the Pencil/Brush options say J toggles Object Drawing (Animate). | `keyboard_commands` |
| T18 | **Art brush laid its art straight**, not along the stroke. | `stamp_transforms` Stretch |
| T19 | **Pencil Straighten barely straightened** (only near-straight curve pieces). | `pencil_shape` |

## Decisions

- Keep everything the painting tools do beyond Animate.
- Defaults reproduce today's look: corner radius 0, star with 5 points, solid
  strokes, Pencil = Smooth. New saved fields are `serde(default)` and skipped
  when default, so old files open and files without dashes are unchanged.
- Preview is always built by the function that commits.
- One press-to-release gesture (or one whole pen path) = one undo step.
- Not changed: the Eyedropper does not switch tools after a pick (Animate
  does); the user's picker flow was built around it staying.

## T1 — Pen

State on `ToolMachine`, living **between** gestures: `pen: Option<PenPath>`,
with anchors `{ at, incoming: Option<Point>, outgoing: Option<Point> }` in edit
space, and a hover point for the rubber band.

- Press on empty stage: adds an anchor. Release without dragging (≤
  `CLICK_SLOP_PX`, measured in screen pixels): a corner. Dragging pulls the
  outgoing handle to the pointer and the incoming one to its mirror. Alt while
  dragging moves the outgoing handle only.
- Shift: a new anchor is held to 45° from the previous anchor; while dragging,
  the handle is held to 45° from its anchor.
- Press on the **first** anchor (within `ANCHOR_GRAB_PX`, two or more anchors
  placed): closes the path (a drag shapes the closing curve) and commits it.
- Press on the **last** anchor: takes its outgoing handle away (smooth→corner);
  dragging from there pulls a new outgoing handle only.
- Double-click, Enter, Escape, another tool, a frame/scene/symbol/document
  change, or any command except Undo / Delete / view zoom and pan: finishes an
  open path. Fewer than two anchors: nothing is added.
- Undo, Delete or Backspace while a path is open: removes the last anchor
  (nothing left → the pen is put down), and touches nothing else.
- Committed as one `AddShape`: stroke as set; **closed paths also get the fill**,
  open ones never do. If no stroke and no fill is on, an open path uses the
  stroke anyway (as Pencil does), so work is never lost silently.
- Preview: the path so far in its real stroke, a segment from the last anchor to
  the pointer, anchors as small squares and the last anchor's handles; a small
  ring on the first anchor when a press would close.
- With **no** path open, on the selected raw shape (the Subselection tool's
  shape): a click on a segment adds an anchor there without changing the curve;
  a click on an anchor removes it. Elsewhere starts a new path.

## T4 — Zoom
A drag bigger than the click slop zooms so the box fills the stage (centred,
aspect kept, existing zoom limits honoured). Alt-drag is the same as a drag. A
click is unchanged.

## T5 / T6 — Shapes
`DrawStyle` gains `rect_corner_radius: f64` (0) and `polystar: PolyStarStyle
{ star: bool (true), sides: usize (5, 3..=32), point_size: f64 (0.382, 0..=1) }`.
- Rectangle: rounded corners, radius clamped to half the short side. Up / Down
  arrow keys while dragging change the radius (Animate).
- Alt: Rectangle, Oval, Line grow from the press point as centre; with Shift too.
- PolyStar: press = centre, pointer = a vertex: distance is the radius, angle is
  the turn; Shift holds the turn to 45° steps.
- Options in `tool_options_panel`: "Corner radius" for Rectangle; Style
  Polygon/Star, Sides, Point size (star only) for PolyStar.

## T7 — Dashes
`StrokeSpec.dash: StrokeDash { Solid, Dashed, Dotted }` (in buzz-scene, serde
default, skipped when Solid). Pattern scales with width: dashed = 4w on / 3w
off with butt caps; dotted = round dots of diameter w every 2w. One function
`buzz_geom::dash_path(path, kind, width) -> BezPath` used everywhere a stroke is
drawn, outlined, cast as shadow or exported. Solid takes today's code path
untouched. Hairline: pattern as for a 1 px line at zoom 1. Selecting a shape and
changing Style in Properties restyles it, as width does. Very long paths: cap
the number of dashes (widen the pattern) so a frame never stalls.
FLA: write `DashedStroke` / `DottedStroke`; import maps them back.

## T8 — Pencil
`DrawStyle.pencil_mode: PencilMode { Straighten, Smooth, Ink }` (Smooth
default) and `pencil_smoothing: f64` (0.5). Straighten runs `buzz_geom::straighten`
on the curve; Ink uses no smoothing and no stabiliser. Shown in the Pencil's
options. Pencil stops reading the Brush's smoothing.

## T2 / T3 — Stage input (Opus, directly; small and delicate)
- Freehand and shape-drawing tools and the Pen get the press on the frame the
  button goes down, and every move after it, through the same code as today.
  Arrow tools keep the present path.
- Only the primary button draws.
- Double-click opens/leaves only for Selection, Subselection, Free Transform.

## Status

| Item | State |
|---|---|
| Baseline full test run | done: 4,956 pass; 2 timing tests failed only under load, pass 3/3 alone |
| T1 Pen | reviewed and merged; fix added: add/remove anchor on a carried layer; finishing on layer change (+1 test); 30+2 tests |
| T2 stroke start | done, 4 tests (3 fail without the fix); right-drag no longer paints |
| T3 double-click | done, 1 test |
| T4 Zoom box | reviewed, merged; box is the one on screen on a turned view |
| T5 PolyStar | reviewed, merged; checked on a rendered sheet |
| T6 Alt / corner radius | reviewed, merged; checked on a rendered sheet |
| T7 Dashes | reviewed (Solid takes the old path untouched), merged; file format 55; checked on a rendered sheet |
| T8 Pencil modes | merged; Straighten rebuilt (T19) |
| T9-T11 placing | done, `tests/draw_where_seen.rs` (11 tests) |
| T12-T18 | done, `tests/draw_inside_character.rs` (8 tests) + 1 app test (J); Art brush and Straighten: 4 buzz-geom tests, 1 buzz-scene test |
| Speed | real file (alaxmi6, inside a character): every tool <1 ms a move, preview <=2 ms, release <=40 ms |
| Full test run after | 2026-12-21 01:55: 5,043 pass; 3 fail only with several GPU programs at once (Out of Memory / timing), each passes alone (3/3) |
| Build, install, restart | done 2026-12-21 01:52 via installer/build_and_install.ps1; app restarted (PID 49400), responding |
| Layout (user 2026-12-21 a.m.) | right column runs to the window's bottom, timeline stops at its left edge (Animate); 1 test; full run 5,046 pass; built + installed 09:48 |
| Final pre-release check (2026-12-21 16:45) | no source changed since the 13:17 build; every test binary rerun: 5,073 pass, 0 fail (10 buzz-ai pose tests need their crate folder as working dir, pass there); installed app (PID 4672) responding |
| Edit in place shows the enclosing symbols (user 2026-12-21 evening) | inside an eye opened in a head, the head (and every level between the stage and the open symbol) is drawn pale where it sits, on the frame it was on; `Scene::enclosing_levels` + stage.rs; 1 test; buzz-scene 725 + buzz-app 1,394 pass; installed 20:42, reopened |
| Camera tweens only when tweened (user 2026-12-21 evening) | `CameraKey.tween` (new keys hold; Create Tween on, Remove Tween off, C toggles a classic tween; named moves, director, producer, scripts, FLA tweens on; files without the flag read tweened; a key added by hand after the last makes the one before hold); 3 new tests, 10 old tests now key a tween; full run: all pass (5 GPU-memory + 3 timing failures under load pass alone); installed 21:32, reopened |
| Opening alaxmi6/alaxmi5 stalled (user 2026-12-21 night) | cause: alaxmi6 f2742, symbol `DeepakFront deepakSide 1` (a whole scene: bamboo, village, 1.2 M path points) breathes, and the symbol cache refused anything breathing, so it was redrawn live every frame (230-805 ms; app log 16:08 UTC). Fix: `Deform::affine_over` (breath exact above shoulders/below hips, affine fit within 0.25 device px in the band) stamps through the fit on append; a breath the fit cannot follow is baked into the entry, keyed by `deform_bits`, built only on a second sighting. Paused f2742: 230 -> 15 ms; first arrival 805 -> 546 ms; playing on 345 -> 155 ms median (scene inside a breathing character; removing its breath would make it fast). 2 tests (pixel parity 6 phases); ignored probe `open_probe`; full run 5,079 pass; installed 22:31 |
| Lip sync had no ear on Windows (user 2026-12-21 late) | wav2vec2 XLSR-53 espeak q4 (Hindi-capable speech sounds) was only on the Mac: downloaded to %APPDATA%/BuzzAnimate/models; Rhubarb lookup now uses rhubarb.exe on Windows. alaxmi1.wav 10 s: 83 Hindi sounds in 1.2 s, 65 mouth keys; mouths/rhubarb/lip tests pass; installed 23:17 |
