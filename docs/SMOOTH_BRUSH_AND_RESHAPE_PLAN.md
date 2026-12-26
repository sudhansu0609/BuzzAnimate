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
| J10 | The Stabiliser takes out shake only (1.8 px either way at full) and lets small zig-zags and loops through; rounding is Smoothing's job (user: "the stabilizer is not allowing me to draw small zig zag lines"). Adobe's own words for it: "avoiding minor fluctuations" while drawing (`steady`) | done; compared by picture, not against Animate's own brush, which a script cannot drive |
| J11 | A faded picture vanished while drawing over it: the graphics card holds two 5120x2880 pictures at a time and the faded copy was a third. Alpha no longer makes a copy (`ImageFill::fade`), and when a frame's pictures do not all fit, the one with the least to lose is drawn from a smaller copy (`fit_pending_images` in `third_party/vello_encoding`) | done; checked on a copy of alaxmi6, in the car symbol |
| J12 | Whole suite (5,337 passed; one time limit missed under load, passed on its own), installed 2026-12-25 10:05 | done |
| J13 | A Paint Bucket click took about a second (user 2026-12-25): thinning the walls read the whole 3-million-pixel grid hundreds of times. Now 64 pixels at a time, only where something can still go; walls, floods and distances shared or run side by side (`buzz-scene/src/bucket.rs`). Car drawing in alaxmi6: 890 ms to about 85 ms; traced bodies in alaxmi5: worst about 230 ms; clicks that fill nothing: 5 s to 0.15-0.3 s. Final version compared with the old one on 248 clicks in 4 films: same fills | done, installed 2026-12-25 21:42; suite 5,342 passed, two time limits missed while the release compiled, bucket and scene tests all pass since |
| J14 | Gap Size (user 2026-12-25: "fill small and large gaps is not working properly"). A gap that opened into another closed area was never closed at any size; Large and Extra Large spilled round the outside of a small drawing; Small missed a gap in a thick line. Now two line ends that face each other, up to the Gap Size apart, are bridged first, in closed areas too; in an open area an end is also carried on to the line it was heading for; the old way (walls grown near line ends) is the fallback. A closed area with a fold still fills whole, and loose strokes do not cut a fill up. Limits: Large on a tiny drawing can take marks inside it for its outline; not compared with Animate itself | done, installed 2026-12-25 21:42; suite 5,342 passed, two time limits missed while the release compiled, bucket and scene tests all pass since |
| J15 | Straighten tore a car windscreen into black spikes (user 2026-12-25). A line with a tail fused to it was taken for one plain stroke and its edges were paired askew (`FillSpine::from_outline` now refuses it); a closed loop's outer and inner edges were reshaped apart. Now all outlines of joined lines are reshaped together, both edges of a line by the same move, and neighbouring lines are never pushed through each other (`lines_reshaped` in `edit.rs`). Joined lines are never recognised as a filled box. Smooth uses the same way. Checked by picture on the whole car; 1,631 line drawings of alaxmi6 keep their ink within 7 % but for about 60, mostly tiny | done, installed 2026-12-25 22:41 |
| J16 | Convert to Symbol hid the lines of the side car (user 2026-12-26: "the lines vanish"). A selection keeps its objects by id, the order they were made in; the bucket lays a new fill under old lines, so re-stacked by id the fills covered them. `Scene::in_stacking_order` now gives them as stacked, used by Convert to Symbol, Group, Copy, Add to Cast, Duplicate and Brush from Selection; Arrange moves several objects as one, in order (`tests/stacking_kept.rs`) | done, suite 5,369 passed (the lamp time limit missed under load, passed alone), installed 2026-12-26 12:24 |
| J17 | "The color fill still has some delay" (user 2026-12-26). The bucket poured when the button came up; it now pours at the press (`draws_from_the_press`, `pointer_down_at`). The ink's depth is measured only along the ends of lines (`depth_at`), outlines are drawn side by side, contours traced over a flat map. A click that fills on the side car of alaxmi6: about 190 ms to about 110. 198 fills on 16 drawings at five Gap Sizes: the same to the last digit. Not checked against Animate: whether its bucket pours at the press too | done, suite 5,369 passed (the lamp time limit missed under load, passed alone), installed 2026-12-26 12:24 |
| J18 | "Some spots are left" (user 2026-12-25): a fill runs on up to 6 units under the lines round it, where the ink hides it (`colour_under_lines`). Installed 2026-12-26 00:11 with `the_bucket_fills_a_small_gap_on_the_layer_whose_lines_enclose_it` failing, which still expected the fill to stop at the ink; the test now checks that only the slot shows | done 2026-12-26 |

Not checked: the feel with the user's own pen, which only they can judge.

## Measured, drawing

- (Before J10) a hand shaking by 2.8 px, Stabiliser full: from 10 px behind the pen the ink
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
