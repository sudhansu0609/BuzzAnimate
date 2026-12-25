# Smooth brush, and Smooth / Straighten / Curvier like Animate

User, 2026-12-25: "the paint brush tool is very jittery, fix it, make it very
smooth and easy to draw … for both the normal paint brush and the fluid
brush"; "smooth, straighten or curvier is not working, it shall work exactly
like Animate"; "the brush tool was not jittery before today's fix".

## What was wrong

1. **The steadying worked per pen report, not per distance** (since the
   strokes-keep-their-shape change of 2026-12-24). A pen that reports often, a
   slow hand or a zoomed-in stage got far less of it.
2. **Every press of Smooth ran the stabiliser again.** At 400 % three presses
   squashed an S from 132 px tall to 68.
3. **Strokes that had merged hardly changed**: their smoothing was held to a
   quarter of the ink's width.
4. **Merging strokes could leave needle spikes** on the ink: the curve fitter's
   mistakes passed a check of bounds and area only.
5. **The buttons were covered**: picking a stroke brings Properties forward
   (2026-12-24), over the Selection tool's options that hold them.

## Status

| Step | What | State |
|---|---|---|
| J1 | Steadying by distance in screen pixels (`BrushProfile::unit`, `steady` in `buzz-geom/src/brush.rs`): same feel at any zoom, speed and report rate; laid ink never moves | done |
| J2 | With a pen, only the pen's own points are used, not the mouse pointer behind it (`live_stage_gesture`) | done |
| J3 | Smooth / Straighten / Curvier work on the ink as laid (`BrushSpine::laid`), and Smooth keeps the bends (`smooth_along`) | done |
| J4 | Merged thin strokes: both edges move together, tips and crossings stay (`sides_reshaped` in `edit.rs`) | done |
| J5 | No needle spikes after a merge (`follows` in `boolean.rs`) | done |
| J6 | The three buttons in Properties for a picked stroke or shape | done |
| J8 | Responsive ("make sure the brush feels very, very responsive"): the ink reaches the pen in every frame, lifting changes nothing, one frame queued for the screen instead of two | done; real app on a copy of alaxmi6: 60 frames a second with one queued, as with two |
| J9 | Selected lines are dotted from end to end, each dot one whole pixel (`edge_dots` in `hatch.rs`; user: "when I select lines only a portion shows dots … the dots should be much smaller") | done |
| J7 | Whole suite (5,323 passed; the 3 programs that stumbled under load passed on their own), installed 2026-12-25 01:09 | done |

Not checked: the feel with the user's own pen, which only they can judge.

## Measured, drawing

- A hand shaking by 2.8 px, Stabiliser full: from 10 px behind the pen the ink
  settles by about 0.2 px (typical), from 25 px not at all.
- Drawing over alaxmi6: 6 to 10 ms of processor time a frame (16.7 available).
- The smoothing at the start of a stroke is kept low on purpose: more of it
  halved the bend of a short flick (`a_short_flick_keeps_its_shape`).

## Measured against Animate 2024 (its own `smoothSelection` / `straightenSelection`)

- Smooth: a bend keeps its height press after press (Animate 142.3 → 142.3;
  here 142.3 → 139.0, the rest being the shake itself).
- Straighten: a shaky line is a straight one in a press; a rough circle is a
  true circle; an S stays an S.
- **On purpose stronger here**: Animate's Smooth leaves fine shake in a very
  shaky line even after four presses. Here one press takes it out.
- Curvier is ours; Animate has no such command.

Strokes already in a film keep the shape they have.
