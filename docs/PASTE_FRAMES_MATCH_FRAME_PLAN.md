# Frames pasted or dragged elsewhere show the frame they land on

User, 2026-12-16: "make sure if I copy and paste any object from one frame to
any other frame, if it has enough frames, the pasted position frame number
shall automatically match to the frame number at the pasted position."

## Found (copy of alaxmi6, layer palmTree2, a "DeepakFront deepakSide 6 1" instance)

Copied at frame 368, where it shows its own 368 (keyframe starts at 358 with
First Frame 357, 0-based). Pasted or dragged to frame 768:

| How | Shows at 768 | Right? |
|---|---|---|
| Paste (Ctrl+V) | 768, head inside 768 | yes (`show_this_frame`, user 2026-11-22) |
| Paste in Place | 768, head inside 768 | yes |
| Paste Frames | **758** | no: `shifted_first` shifts by `frame − clip.from`, but `copy_frames` stores the keyframe as it is, with its First Frame counted from the keyframe's start (358), not from the copied cell (368) |
| Alt-drag frames (copy) | **358** | no: `move_frames` never renumbers |

## Rule

Whatever lands on frame `F` of a layer through **Paste Frames** (both paths:
`paste_frames` and `paste_frames_as_layers`) or an **Alt-drag copy** of frames
(`move_frames(.., copy: true)`) follows Paste's rule: each instance there
(graphic, so `kind.follows_parent_timeline()`; not `sync_to_root`; symbol
length > `F`) shows `F`. That is `first_frame = first_frame_showing(F,
elapsed, length)`, with `elapsed` counted from the keyframe it lands in.
Then `match_frames_inside(scene, symbol, F, ..)` runs for the symbols inside,
as `show_this_frame` does. A symbol too short to reach `F` keeps its First
Frame.

A **plain drag move** (`copy: false`) renumbers only instances that showed
their own frame number before the move. This is the "matched" rule
`move_stage_frames` already applies. Move that matching logic into
`move_frames`, so a plain drag and Move Stage Frames share it, and
`move_stage_frames` doesn't do it twice. An instance with timing of its own
keeps it when moved.

## Steps

| Step | What | Status |
|---|---|---|
| M1 | Paste Frames (both paths) shows the landing frame; drop `shifted_first` there | built |
| M2 | `move_frames`: copy → landing frame; move → matched only (moved from `move_stage_frames`) | built |
| MV | Opus: probe on the alaxmi6 copy, all four ways show 768 at 768; existing suites | done — Paste, Paste in Place, Paste Frames (was 758), Alt-drag (was 358), plain move all show 768 (head inside 768); a move with its own timing keeps it; buzz-app lib 1313 pass / 0 fail |

- The status line says how many symbols were set, as Paste's does ("; N
  symbols set to frame F").
- Comment the why: user 2026-12-16.
- Write no new tests.
