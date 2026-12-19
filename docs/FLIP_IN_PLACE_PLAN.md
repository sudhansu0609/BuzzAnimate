# Flip Horizontal / Vertical flips exactly in place, camera on or off

User, 2026-12-16: "make sure if I do a flip horizontal on any object it flips
on exact place, does not matter if camera is on or off".

## Found (copy of alaxmi6, frames 20 and 300, probe deleted afterwards)

- Camera on and off give the same numbers on every object. The camera is
  not the cause.
- **Cause 1, the axis.** `mirror_selection` (`crates/buzz-app/src/editor.rs`
  ~17948) flips about `self.pivot()`, the **transformation point**. When that
  point has been moved off the middle, the object shifts by twice the
  distance: DeepakFront 6.4 units, palmTree2 11.7.
- **Cause 2, mid-tween.** `pivot()` and the selection measures read the
  keyframe's **stored** copy (`find_object_at`), not the instance as drawn. On
  "Layer_1" (LayerId 3651; tween 245→354), frame 300 draws the character at
  (239, 253), while the key stores (249, 662). The flip axis therefore comes
  from the tween's start pose, about 400 units away. The edit keys frame 300
  with the drawn pose, then mirrors it about the wrong x, shifting it about
  18 units sideways. The further the tween has travelled sideways, the bigger
  the shift.

## Change

| Step | What | Status |
|---|---|---|
| F1 | Flip about the middle of what is drawn at the playhead; key a mid-tween playhead first | built |
| FV | Opus: probe, drawn box before = after on every object, camera on and off, mid-tween included | done: alaxmi6 copy, frames 20 and 300, 7 objects + pairs, H and V, camera on/off, drawn centre moved 0.000 and size 0.000 everywhere (mid-tween Layer_1 included); every flip really mirrors (det +1 → −1) and one undo restores it; two quick flips are two undo steps (`end_gesture` before and after, added by Opus); buzz-app lib 1313 pass / 0 fail |

In `mirror_selection` (Flip Horizontal and Flip Vertical):

1. **Mid-tween first.** For each selected object whose layer is inside an
   active tween at the playhead (stored ≠ drawn), call
   `scene.ensure_keyframe(layer, frame)` in one `doc.edit`. Inserting a key
   inside a tween already splits it and keeps the tweened state. Then the
   object on the playhead's key is exactly what is drawn.
2. **The axis** is the centre of the selection's drawn bounds in document
   space (the same space `transform_selection` takes). For each object:
   `inherited_transform(layer, frame)` × the instance as drawn
   (`resolved_at_rigged(layer, frame)`, same id) measured with
   `scene.resolved_bounds`. Union those boxes and take the centre. This
   replaces `self.pivot()` here. Flip mirrors about the middle of what you
   see, as Animate's does. The transformation point is still used by Rotate
   and Free Transform; leave those alone.
3. Then `transform_selection(translate(c) * scale(-1,1 | 1,-1) * translate(-c), label)`
   as now. Steps 1–3 must be **one undo step**. If the key and the flip land in
   two `doc.edit`s, fold them, e.g. with the same label inside
   `doc.begin_gesture`/`end_gesture` or however the editor groups edits
   elsewhere.
4. Comment the why: user 2026-12-16; the two causes above.

Write no new tests. Leave the general selection-box measure alone.
`selection_bounds_drawn` still reads the stored copy mid-tween; that is a
separate fix, to be offered to the user.
