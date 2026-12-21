# Whatever is put on frame N shows its own frame N, however it got there

User, 2026-12-19: "if I copy paste or any how if I put a character or an
object to a particular frame number it shall automatically sync its frame
number to the root frame number. Then if I want I can change the frame, but
initially it shall itself sync. Fix it properly." (Asked before on 2026-11-19,
2026-11-22 and 2026-12-16; each time only the route reported was fixed.)

## Found (80-frame Body holding a Head, probe through the real commands; frame 40)

| Route | Showed | Cause |
|---|---|---|
| Paste, Paste in Place, Paste Frames, Alt-drag frames, Stage, Bring | 40 | right |
| Library drag / Place, onto a keyframe | 40 | right (the symbols inside are not matched) |
| Library drag / Place, partway through a span | **0** | `start_at_playhead` sets First Frame = playhead but the object joins the span's keyframe, so the frames since it are added on top |
| **Cast / Assets panel dragged onto the stage** | **7** (as saved) | `place_asset_at` never sets it; only the Place button does |
| Place button at frame 1 | as saved | `start_at_playhead` returns at frame 0 |
| Cast as layers (Cast into the Shot) | **7** | never set |
| Duplicate, Alt-drag on the stage | **7** | copied as it is |
| **Pose switch** (right-click Pose, Option+] / [) | **0** | `pick_pose` always restarts at 0. alaxmi6, frame 1952: "radhe Back" (4440 frames) reads First Frame 1 |
| Properties: set pick or Symbol swap from a short symbol to a long one | old short number | never set |

Also: pasting the same character twice in one film makes "Body 1", "Body 2"…
in the Library. The first paste keys the symbols inside it, so it is no longer
equal to the copy and the next paste brings the copy in as a new symbol.

## The rule, in one place

`sync_placed(scene, frame, ids)` in `editor.rs`, replacing `start_at_playhead`.
For each id on the open timeline at `frame`: an instance of a symbol that
follows its parent's timeline, not `sync_to_root`, with `frame < length`, is set
to show `frame` (`first_frame_showing(frame, elapsed, length)`), then
`match_frames_inside` for its symbol. `show_this_frame` becomes: the ids on the
layer not in `before`, through `sync_placed`, so there is one copy of the rule.
A symbol too short to have the frame (mouth chart, walk cycle, flame, prop)
keeps its number, as always. Returns how many were set.

It is applied **once, when the thing is put there**. Nothing re-syncs it later:
a number changed by hand stays.

## Steps

| Step | What | Status | Evidence |
|---|---|---|---|
| P1 | `sync_placed`; `show_this_frame` uses it; `start_at_playhead` gone | done | reviewed |
| P2 | Library place: key the layer first when partway through a span, as Paste does | done | at 40 shows 40, Head 40; nothing at 20; auto key on and off |
| P3 | `place_asset_at`, Place button, Cast into the Shot | done | drag at 0 and 40, Cast as layers at 40: right. Place button: by reading (same call) |
| P4 | Duplicate and Alt-drag on the stage | done | copy shows 40, original keeps 7 |
| P5 | Pose switch; Properties set pick and Symbol swap; Swap Symbol under Protect | done | pose: long 30 and 60, walk cycle from 0, frames before unchanged. Properties and Swap Symbol: by reading only |
| P6 | Paste twice in one film uses the one symbol | done | Library stays [Head, Body] over 4 pastes; alaxmi6 597 -> 597 |
| P7 | Added in review: characters inside a **group**. `sync_placed` goes into groups; Paste keys the layer for a group too (it showed on the earlier frames); a new keyframe carries a grouped symbol on (`carry_graphics_on` in `timeline.rs`: it jumped back to its first frame) | done | group pasted at 40: 40, original 47, not at 20 |
| P8 | 2026-12-20, `instance_properties` in `panels.rs`. "radhe Back" on 1952 was never a placing bug: it has **Sync to root** on, so the stage showed 1952 while First frame printed the unused 1. Properties now shows the frame it is on (and "Shows N of L"); a First frame set by hand turns the sync off; turning the sync off stays on the frame shown. Also: an edit of anything in Properties no longer writes the old First Frame over a key Auto Keyframe has just made, which sent the character to an earlier frame | done, installed 2026-12-20 20:08 | alaxmi6 copy through the real panel, old code against new: 1 -> 1952; sync off 1 -> 1952; auto key at 1801 first 1814 -> 1950 |
| P9 | 2026-12-20: going inside a character synced to the root opened it on frame 1. One rule now, `SymbolInstance::frame_shown` (`symbol.rs`): the root's frame when synced, else counted from the key. Used by double-click, Edit Symbol (which also took the earliest key's pose, not the one at the playhead), Clear Keys, Break Apart (and scripts'), set picks, posing from outside, Copy Performance, Extend Part, look-at, Properties; clicking and the eyedropper carry the sync down as the renderer does (`Playing`). Not changed: a mask layer holding a synced symbol (`mask_shapes`), asset measuring | done, installed 2026-12-20 20:41 | alaxmi6 copy at 1952: opens on 1952 both ways, the head inside on 1952, back out on 1952; a synced character is hit exactly where it is drawn (0 of 14400 points off; the old rule 2586). app 1319, ui 445, scene 721, script 107, 0 failed |
| PV | Opus: probe every route, existing suites, alaxmi6 copy | done | app 1319, ui 445, scene 721, act 187, doc 259, script 107, render 119, 0 failed (app run 5 threads at a time: at full width beside the open app the graphics card ran out of memory). A hand-set number stays. alaxmi6 copy: radhe's poses at 1945, pastes at 2500 and 3100 |
| PI | Release build installed | done | build of 2026-12-19 23:54 |

**P2** `place_symbol`: if the symbol follows the parent timeline and
`frame < length`, `scene.ensure_keyframe(layer, frame)` before adding (the
frames before look as they did). A short symbol makes no keyframe, as now.

**P3** `place_asset_at`: `sync_placed` on `arrived`, inside the same
`doc.edit`, before the bounds are measured (a different frame can have a
different box; measure after). Place button (`app.rs` ~14309): `sync_placed` in
place of `start_at_playhead`. `scene_life::cast_into_shot`: after the layers are
delayed and before `life_of`, `sync_placed` on what stands at `from` on the
placed layers (the functions are `pub(crate)`).

**P4** `duplicate_selection_at`: the copies go through the rule, but a copy that
already shows `frame` is left wholly alone, nested symbols included: its symbol
is shared with the original, which must not change. No keyframe is made.

**P5**
- `cast_combine::pick_pose`, both branches: after the switch, `sync_placed` on
  the id. A walk cycle (too short) still starts on its first frame. Not
  `PoseTarget::Lifted`.
- `panels.rs` (no access to `sync_placed`): set pick with "from start" not
  ticked, and the Symbol swap (`new_symbol != instance.symbol`) when First
  Frame was not itself edited: if the new symbol follows the parent timeline and
  has the frame, and **the old one did not have it** (`length <= frame`), set
  `first_frame_showing`. An old symbol long enough already carries a number,
  synced or the user's own: kept.
- `swap_selected_symbol`, the Protect branch (one instance at the playhead):
  the same condition. The whole-film swap is left alone.

**P6** `paste_clipboard`: remember which document the clipboard was copied from
(`doc.uid()`, set where `self.clipboard = Some(..)` is). Within that same
document a symbol whose id is in the Library **under the same name** is used as
it is, edited since or not, as Paste Frames already does (`clip_scene_for_here`)
and as Animate does. From another document: as now (equal, else its own).
Update the comment there.

## Not changed

- A plain drag of frames keeps timing of its own (2026-12-16 rule); Insert /
  Remove Frames do not renumber what they push along.
- Paste Motion, Pose and Performance copy timing on purpose.
- Scripts and the AI that name a frame themselves.
- A group drawn *inside* a symbol: `match_frames_inside` does not look into it.
- Films already saved keep their numbers. In alaxmi6 six keys show a later frame
  than the root: palmTree2 377, 388, 477, 484 (+24) and Layer_1 1294, 1665
  (+149). Moved frames or the user's own timing: not known, so not changed.
