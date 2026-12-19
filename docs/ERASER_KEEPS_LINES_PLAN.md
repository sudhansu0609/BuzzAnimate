# The eraser only rubs what it touches

User, 2026-12-19: "my eraser is deleting all the lines made by line tool or
rectangle even though I am not trying to. Fix it".

## Found (`Editor::erase`, `crates/buzz-app/src/editor.rs` ~5130)

- **Cause 1, lines have no area.** The rub is taken off every shape of the
  active layer with an area `boolean` Difference, wherever the rub is. An open
  line has no area, so the answer is always "empty", and an empty answer
  deletes the object. One rub anywhere deleted every Line-tool line on the
  layer. A pencil curve was closed into a blob or lost. A rectangle's outline
  (a line object of its own in Merge Shape mode) had its inside area cut,
  so an outline followed the rub.
- **Cause 2, the wrong keyframe.** A shape rubbed away whole is removed with
  `scene.remove_object(id)`, which takes the *first* keyframe holding the id:
  F6 copies share ids, so rubbing on frame 20 emptied frame 1. The offcuts also
  took their paint from the first copy (`find_object`).
- **Cause 3, stacking.** Offcuts go on top of the layer. Rubbing through a
  filled rectangle lifts half of its colour over its own outline and the lines
  drawn on it, hiding them.

## Status

| Step | What | Status | Evidence |
|---|---|---|---|
| E1 | `buzz_geom::cut_line`: a line cut where a region covers it | built | buzz-geom --lib 215 pass |
| E2 | `erase`: untouched shapes left alone, lines cut as lines, right keyframe, offcuts stay in place in the stacking | built | eras 6, rub 3, break_apart 8 pass |
| EV | Opus review: throwaway probe + existing suites | done 2026-12-19 | Two fixes in review: Edit Multiple Frames now rubs each keyframe in the range on its own; outline precision follows the rub's width, not a fixed 0.05. Probe with the real tools (deleted): a rub on empty stage changes nothing (Merge and Object Drawing); a line, a rectangle outline and crossing lines are cut only at the rub, gap = eraser width; fill offcuts stay under the outline; other keyframes untouched; undo restores all; mirror, x100 and x10000 scale right. buzz-app lib 1319 pass, buzz-geom 215, break_apart 8, 0 fail |

## E1 — `cut_line` (`crates/buzz-geom/src/edit.rs`, exported in `lib.rs`)

```rust
/// None when `region` does not cover any of the line; else what is left of it,
/// one open path per run (empty when all of it was covered).
pub fn cut_line(path: &BezPath, region: &BezPath, reach: &BezPath) -> Option<Vec<BezPath>>
```

`region` is the rub. `reach` is the rub grown by half the line's width: the
line is drawn with round ends, so it stops at `reach` and its round end meets
the edge of the rub. Only a stretch of `reach` that also meets `region` cuts,
so a rub that grazes the side of a thick line does not cut it through.

Per subpath (use the existing `subpaths`):

1. Segments in order (`.segments()`, which includes the closing one).
   `closed` = the subpath has a `ClosePath`, or its ends coincide.
2. Split each segment at every crossing with the flattened outlines of
   `region` and `reach` (`PathSeg::intersect_line`, `segment_t`; skip a pair
   whose boxes do not overlap). Drop spans shorter than 1e-9 in t.
3. Each span's middle: `in_region` = `region.winding(mid) != 0`;
   `in_reach` = `in_region || reach.winding(mid) != 0`. Test the box first.
4. Consecutive `in_reach` spans form a stretch (round the join too, when
   closed). A stretch is cut when any span of it is `in_region`.
5. Nothing cut: the subpath is returned as it was, `ClosePath` and all.
   Otherwise the kept spans are joined into runs; in a closed subpath the run
   ending at the join and the one starting at it are one run. A whole segment
   is kept exactly; a part is `subsegment(t0..t1)`, so curves stay curves.

Return `None` if no subpath was cut.

## E2 — `erase`

For each object of the layer at `frame` (ids and transforms as now), keep the
`ShapeData` of **this frame's** copy too:

1. `let reach` cutters: the rub outlined at `width + stroke width on stage`
   (`stroke.width * sqrt(|det|)`; a hairline or fill: the same as the rub),
   mirrored like the others, brought into the shape's coordinates like them.
2. **Touched?** A line (`fill` none, `stroke` some): `cut_line` with some
   cutter is `Some`. Any other shape: the boxes overlap and
   `boolean(path, cutter, Intersect, opts)` is not empty. Not touched:
   `continue`, with nothing changed and no keyframe made.
3. **A line**: in the `update_shape` closure, run every cutter over every run
   left so far. Then group the runs: two runs belong together when their ink
   touches (`outline_stroke` both, `Intersect` area > 1e-9, boxes first; the
   test and the hairline width `merge_stroke_into_layer` uses). Crossing lines
   fused into one object stay one object unless the rub parted them. Groups
   with no cut run stay together in the original object; if there is none the
   first group keeps it. The other groups are `pieces`, one path each. No runs
   left: `became_empty`.
4. **Any other shape**: the Difference and `split_disjoint` as now.
5. `became_empty`: `scene.remove_object_where(at, id)` in place of
   `remove_object`.
6. Offcuts: template from `find_object_at(frame, id)`; placed with
   `add_shape_at_index` just above the piece that kept the id
   (`object_index(..) + 1`), as Colour In does.

Groups, instances and rigs: unchanged by the eraser, as now.

## Not changed

A shape drawn in Object Drawing mode with fill and outline in **one** object is
still cut by area, and its outline follows the rub.

The rub is never narrower than 0.01 units (0.5 from the tool), as before: only
noticeable zoomed in thousands of percent.
