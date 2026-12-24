# Strokes keep their shape, shadows for objects, Eraser as in Animate (2026-12-24)

User: "in Normal and Fluid brush the strokes change shape half a second after I
draw... they become slightly slimmer... it shall be exactly the same"; "the
shadow layer shall not show shadows for single strokes... a toggle, by default
symbols and objects"; "make sure the paint bucket works well, cross verify...
the eraser exactly like Animate CC".

## Found

- **Taper was a share of the stroke's length** (12 %). A growing stroke has no
  length yet, so each new pixel stretched the point at its start: ink already
  drawn went slimmer. With the user's brush (2.5 wide, stabiliser 1.0) the edge
  moved by up to 0.74 units.
- **The stabiliser's catch-up bent the last quarter of the stroke** onto the raw
  samples on release.
- **The Eraser used the Brush's smoothing and stabiliser**, so the rub trailed
  the pointer; and a click without a drag did nothing.

## Rules set

- A taper is `taper x 20 x width` long (`BrushProfile::taper_length`), never a
  share of the length. Nothing behind the brush tip may change.
- The catch-up is **added** after the ink (`catch_up`); drawn samples stay.
- A tapered stroke that never left 2 units (or half the width) is a tap: a dot.
- The Shadow row has `casters`: `SymbolsAndObjects` (default) or `Everything`
  (file format 57, written only for Everything). `Object::is_loose_artwork` is
  the rule. Parts on linked layers or in a Cast character count as objects. A
  stroke left out gets no lamp shadow instead. An entry set by hand wins.
- Eraser: exact pointer path; Inside mode; Faucet (`without_piece_at`);
  double-click on the tool clears the stage (`Command::EraseEverything`).

## Status

| Step | Status | Evidence |
|---|---|---|
| Brush geometry | built | `ink_already_drawn_never_changes` (37 brushes; failed before), `catching_up_only_adds_to_a_stabilised_stroke` |
| On screen | built | `tests/brush_keeps_its_shape.rs`: column widths equal while drawing and after release |
| Shadow setting | built | `single_strokes_cast_only_when_the_row_is_set_to_everything` |
| Eraser, Bucket | built | `tests/eraser_and_bucket.rs` (10), `a_double_click_on_the_eraser_clears_the_stage` |
| Whole suite, install | done | 5,319 tests: 5,317 in the full run; the other 2 only needed the new command and setting listed in the tests, and pass; installed 12:46, Setup repacked |

## Not the same as Animate yet

- The Eraser is round only, and pen pressure does not change its size.
- A shape drawn in Object Drawing mode with fill **and** outline: the outline
  follows the rub (in Merge mode, the user's, it does not).
