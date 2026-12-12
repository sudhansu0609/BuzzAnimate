# Tween on a cast character, camera controls, shadow at the feet — fix plan (2026-12-12)

User 2026-12-12: "when I do a classic tween on a character moving on screen, when I press play I
don't see the tween"; "the camera controls are no more available and seen"; "the shadow is not
close to the character's feet". The running app (`target/release`, built 11 Dec 23:34) has every
source change; these are bugs in the current code.

## What was measured (scratch examples `zz_tween_repro`, `zz_shadow_repro`, user's own Cast)

**Tween.** RADHE cast with life (Cast panel default): `body` (the root the head and arms follow)
gets a breathing key every 4 frames, all classic: `0c 4c 8c … 24c 28c`. Moving the character at
frame 24 changes only key 24. Body x by frame 0, 6, 12, 18, 23, 24: `236 235 234 234 460 536` —
it stands still and lurches in the last 4 frames, then key 28 pulls it back. The legs
(`leftThigh`, `rightThigh`, own roots, no breathing) tween smoothly `249 → 549`, so mid-tween
the legs slide away from the body. Pressing C on those spans (all classic already) *removes*
the tweens (toggle, user 2026-11-28).

**Explode.** With every part selected (what Cast-into-Shot leaves selected, or a marquee), a
move moves each object once for itself and once more per ancestor in the follow chain
(`transform_selection`, editor.rs ~4734): ALAKSHMI wrist moves 1500 for a 300 drag, RADHE head
600 and palm 1200.

**Shadow.** RADHE's rig has three roots (`body`, `leftThigh`, `rightThigh`).
`rig_shadow_groups` (buzz-render document.rs ~4416) groups by follow root, so the shadow set on
`body` is thrown from the body's bottom (the hips), not the feet.

**Camera.** The on-stage camera strip shows only with the Camera tool or the camera row
selected. The user's tool strip is 40 pt wide (one tool per line); `TOOL_ROWS`' last line
`[Hand, Zoom, Camera]` collapses to one button showing Hand, so Camera is only behind a
right-click / press-and-hold.

## Steps

| # | Step | Status |
|---|------|--------|
| T1 | Move of parent + child together moves the child once | done |
| T2 | `Keyframe::generated` flag, saved; set on keys Add Life / cast breathing / moods write | done |
| T3 | A move at a key carries across the generated keys around it | done |
| T4 | C ignores generated spans when deciding "all classic already" | done |
| T5 | One shadow per Cast character, from all its roots' feet | done |
| T6 | Camera tool on a line of its own in the tool strip | done |
| T7 | Test (user OK'd 2026-12-12 after asking why it wasn't caught): `the_camera_is_one_click_away_on_the_slimmest_tool_strip` in app.rs `slim_tools_and_flyout_tests` | done: passes; fails with the old TOOL_ROWS (checked by reverting tools.rs) |
| V  | Verify: RADHE all parts x 236→310→384→459→523→536 (0..24), holds 536±1 to 47, legs with body; ALAKSHMI wrist moves 300 not 1500; shadow (red, and the light's grey) starts at the feet; frame sheet moves evenly. Full suite (--no-fail-fast): 4946 passed, 4 failed = wgpu Out of Memory under parallel load, all pass alone (buzz-render 168/0); drag-drop 12 ms timing test flaked once (13.04 ms), passes alone 3/3. Release build 2026-12-12 19:50 | done |

### T1 — no double move through layer parenting
`Editor::transform_selection` (crates/buzz-app/src/editor.rs): drop from `moves` every object
whose layer has, up its `follows` chain (bounded by the layer count), a layer holding another
selected object in `moves`. That object inherits the move. Applies to the puppet path too.

### T2 — generated keys
- `buzz_scene::Keyframe` gains `pub generated: bool` (doc: written by the automation, such as
  breathing from Add Life, casting, or a mood, not by hand; a move of the character carries
  across it, see T3). `Keyframe::new` sets false; every `Keyframe { … }` literal in the
  workspace gets `generated: false`, except `merge.rs`, which carries the source's.
  `insert_keyframe` (F6 / auto-key) makes `false`.
- buzz-doc `KeyframeDto`: `#[serde(default, skip_serializing_if = "is_false")] generated: bool`,
  both directions, so old files load unchanged and plain keys save as before.
- Marking: in crates/buzz-app/src/scene_life.rs, a helper that snapshots every layer's
  `(start → Arc ptr of objects)`, runs the writer, then sets `generated = true` on keys with
  `start` in `from..to` that are new or whose objects `Arc` changed. Wrap the writes in `life_of`
  (perform_on + write_blinks) and in `apply_mood`. Keys the call did not write keep their flag.

### T3 — a move carries across generated keys
In `transform_selection`, inside the same `doc.edit`, after `update_object`: for each moved
object (`id`, local `Δ`) on layer `L`, let `E` = the start of the key that was edited (the key
governing `at.frame` after the edit). Then on `L`:
- the edited key's `generated = false` (it is now the user's key);
- `P` = start of the last non-generated key before `E`, else the first key's start. For every
  generated key `k` with `P < k.start < E`, only when `L`'s key at `P` has an active tween:
  `w = (k.start − P) / (E − P)`, and the object with the same id gets
  `o.transform = lerp_affine(IDENTITY, Δ, w, 0) * o.transform`
  (`buzz_scene::tween::lerp_affine`; for a translation this is `translate(w·d)`);
- for every generated key after `E`, up to (not including) the next non-generated key: the
  object with the same id gets the full `Δ`.
Objects not found by id in a key are skipped. A drag is many small `Δ`s; the weights do not
change during it, so the sum is the same as one move.

### T4 — C with generated keys
`Editor::toggle_classic_tween`: compute `all_classic` only over spans whose start key is not
generated. If none are left, create (Tween::classic). `set_tween` is unchanged.

### T5 — one shadow per Cast character
`rig_shadow_groups` (crates/buzz-render/src/document.rs): after `follow_roots`, roots that share
a `cast_character_folder` are merged into one group. Its root is the root with the most layers
following it (ties: earlier in stack order). Every member layer of the merged roots maps to it
in the returned roots map. Layers in the same cast folder that are in no follow chain
(`casts_with_rig`, not empty) join that group too. The existing test
`a_characters_parts_throw_one_shadow_from_its_feet_and_keep_it_across_poses` must still pass.

### T6 — Camera on its own line
crates/buzz-ui/src/tools.rs `TOOL_ROWS` last section: `&[&[Hand, Zoom], &[Camera]]`. Keep the
tools.rs tests green.

### V — verification (Opus)
- `zz_tween_repro RADHE` (all parts, and `ROOT_ONLY=1`), ALAKSHMI: positions rise evenly from
  frame 0 to 24 on every part, body and legs together, and stay at frame 28+. No part moves more
  than the drag.
- `zz_shadow_repro RADHE ALAKSHMI MISHRA JI`: red shadow starts at the feet row.
- `cargo test --profile fasttest` on buzz-scene, buzz-doc, buzz-ui, buzz-render, and the buzz-app
  tween, shadow, camera and life tests, then the workspace suite.
- Release build, so the user's next app start has the fixes.

## Round 2 — playback shows a frozen picture on heavy scenes (user 2026-12-12, after the release)

User: "not at all fixed. when I click play the tween is not seen, nor the character animations
like lip sync". Their document: `Khayal3Baje/stories/alaxmi/Animate/alaxmi5.buzz` (10 layers,
`DeepakFront` character symbol with classic tweens 0–228, 233–445, 446–768).

**Measured.** The document animates: the export and `stage::build_scene` (the window's own stage
path) both change about 500 px a frame, cache on and off identical. The user's app log while
playing: every frame's 'encode' section ran 45–55 ms, which is the window's wait in
`Pipeline::take` (one frame interval, 41.7 ms) plus overhead. A real-time play of the document
through the pipeline (temporary ignored test `zz_scratch_real_time_play`, app.rs
`encode_ahead_tests`) gave **ready 0, not ready 57, normal 13 in 4 s**: the screen changed only
when the pipeline was restarted, every 8–10 frames.

**Why.** A frame of this scene takes ~50 ms to encode, longer than a frame at 24 fps. The thread
draws the playhead's frame (`encode_one`: behind → `frame = job.head`), and it is behind again by
the time it is done. `take` keeps only the exact frame or ones ahead, and discards the rest. So no
frame is ever shown (`NotReady` leaves the old picture up), and lip sync and tweens look frozen.

| # | Step | Status |
|---|------|--------|
| P1 | `take`: when the exact frame does not come in time, show the newest late frame | done |
| P2 | Encode thread: when behind, aim `lead` frames ahead of the playhead | done |
| P3 | App: a late frame records its own frame in the stage stamp | done |
| PV | Verified: real-time play of alaxmi5 through the pipeline at the real app's limits (scale 2, max 8, Full detail): before 0 frames shown in 4 s (screen stuck on frame 100, 80 misses, 43 late frames discarded); after 43 shown (13 on time, 30 late), 0 restarts, screen 1-2 frames behind the playhead. (A first measurement at max scale 1 was over budget every frame; that was the headless cache, not the app.) buzz-app lib 1313 passed. | done |

### P1 — late frame fallback (crates/buzz-app/src/encode_ahead.rs, `Pipeline::take`)
Keep a `late: Option<Prepared>` candidate: a prepared frame of the current epoch that is **behind**
the playhead by at most `LATE_LIMIT` (new const, 12) steps, using the existing
`steps_between(scene, play, from, to, limit)`, and **after** the frame last shown
(`running.shown`, when set). Of several, keep the newest (fewest steps behind) and recycle the
other. Both the stash purge at the top (it now discards everything not ahead) and the receive loop
feed it. On the exact frame: return it and recycle `late`. At the deadline with no exact frame:
if `late` is set, `running.shown = Some(late.frame)`, count it (`stats.late`, new field next to
`not_ready`) and return `Taken::Ready(late)`. Else `NotReady` as now.

### P2 — aim ahead when behind (same file, `encode_one`)
Where the thread finds `frame` behind the playhead and sets `frame = job.head`, step `lead` frames
past the head with `step_frame` (stop early at `None`). `lead = ceil(last_encode_ms /
interval_ms)` clamped to `0..=LOOKAHEAD - 1`. `interval_ms = 1000 / frame_rate` of
`job.inputs.scene`, and `last_encode_ms` is the thread's own last `encode_ms` (keep it on the
job or the worker). So the frame is ready when the playhead reaches it, and `take` finds it in
the stash (`is_ahead` allows `LOOKAHEAD` steps).

### P3 — honest stamp (crates/buzz-app/src/app.rs, `PipeSource::Ready` arm in `render`, ~22646)
After `self.stage_stamp = pending_stamp.take();` set that stamp's `frame` to `prepared.frame`.
On a late frame the stamp then says which frame is on screen, so a pause on the playhead's frame
redraws it rather than reusing the late picture. Exact frames are unchanged.

## Round 3 — smooth playback on heavy scenes (user 2026-12-12: "works but slight lag and jitter… or take 2–5 s at the beginning and then play smooth")

**Measured** (alaxmi5, frames 100–148, stage 1400×788, scale 2, Full detail, release-like `fasttest`):
- One thread, warm cache: **95 ms a frame** (10.5 fps). The same frame again, with every stamp cached,
  still costs **52 ms**: most of the time goes into putting the picture together, not rebuilding
  stamps. Encoding about 18 MB a frame; stamp cache 60 MB.
- Several threads, each with its own fresh `DrawCache`, on interleaved frames: 1 → 10.4 fps,
  **4 → 33 fps**, 8 → 46 fps.
- In the user's app (release, their window size), the window still waits 45–55 ms on every frame
  (`frame section 'encode'`), so one thread delivers about 20 fps against 24. Round 2's late
  frames fill the gaps, so the screen shows frames 1–2 behind at an uneven rate. That is the jitter.

**Decision.** A wait alone cannot fix it: at 10–20 fps a buffer drains within seconds. So, when a
scene is heavy, encode on several threads (throughput above the frame rate), and before playing,
hold the playhead briefly until a buffer of frames is ready. That buffer covers the cold start
and the uneven frame times. Light scenes and lit scenes keep the single thread as now. `LightCache`
is not `Clone`, and a cold light cache on a second thread would draw provisional shading.

| # | Step | Status |
|---|------|--------|
| M1 | Several encode threads sharing one frame ticket (heavy, unlit scenes) | done |
| M2 | Deeper buffer: `PRIME` frames, run id on `Prepared` | done |
| M3 | Pre-roll: hold the playhead (and sound) until the buffer is primed, ≤ 5 s, with a label | done |
| MR | Review fixes: (1) "heavy" judged by the last whole-frame encode (`App::last_stage_build_ms`), since pressing play on the frame showing reuses it and encodes nothing; (2) an extra thread frees its spare scenes on Stop, so a later one-thread run is never starved of scenes; (3) **no pinning**: `DrawCache::reconsider` returns early while a detail is pinned, so a pin also froze the buffer scale, and the busier frame 446 went over budget and ended the run. Unlit, every detail level draws the same picture; scale sizes GPU buffers only. Extras start at the home cache's scale, max scale and detail, unpinned. `pinned_detail` and the restore field were removed. | done |
| MV | Verified 2026-12-12. Real-time headless play of alaxmi5, 1400×788: frames 100–243, 4 threads, pre-roll 0.42 s, **143/143 frames exact**; frames 300–659 (15 s, across the 446 keyframe), pre-roll 0.25 s, **359/359 exact**, 0 late, 0 stops. One thread for comparison: 61 exact, 43 late, 37 missed of 141. Warm-cache vs fresh-cache encodings of 5 frames: 3 byte-identical, 2 with identical path data and 47 more path tags (the existing warm/fresh difference, not new). **Real app** (release, BUZZ_AUTOPLAY=8, BUZZ_FRAME_LOG=1, copy of alaxmi5): pre-roll 0.46 s, frames 0→392 in 16.3 s = 24.0 fps, window wait (`encode_ms`) max 0.1 ms (was 45–55), render call median 5 ms, 2 double steps in 977 window frames. Tests: buzz-app all 67 binaries 1743 passed, 0 failed. One earlier lib run had 11 failures that did not come back in 4 reruns; names not caught. | done |

### M1 — worker threads (crates/buzz-app/src/encode_ahead.rs)
- `pub fn max_workers() -> usize`: `BUZZ_ENCODE_WORKERS` (≥1) if set, else
  `(available_parallelism / 4).clamp(1, 4)`. Read once.
- `Pipeline` spawns `max_workers()` worker threads lazily (as `spawn` does now). **Each worker has
  its own `cmd` channel and its own abort flag.** They share one `prepared_tx`, which stays bounded
  and multi-producer, and one recycle channel (crossbeam MPMC).
  - Only worker 0 has `back_tx`, the `Prebuild` pool and the real `StopTrace`. Extra workers get
    `prebuild: None` and their own `StopTrace`.
- `Pipeline::start(cache, extras: Vec<DrawCache>, epoch, inputs, play, first, shown)`.
  - Worker 0 gets `cache`, as now. Worker i gets `extras[i-1]`, so `extras.len() + 1` workers run;
    0 extras is today's behaviour.
  - `extras.len()` must be at most `max_workers() - 1`; drop the surplus.
  - Workers that get no Start stay idle.
- **One frame ticket for the run:** `Arc<Mutex<Ticket { head: u32, next: Option<u32> }>>`, made
  at start and passed to every started worker.
  - `encode_one` locks it, picks the frame, sets `next = step_frame(frame)`, unlocks, then encodes.
    The pick keeps Round 2's rule: behind the head, jump to the head plus `lead`.
  - A worker is busy while `ticket.next.is_some()`.
  - `Pipeline::playhead` writes `ticket.head` directly, and still sends `Cmd::Playhead` to each
    worker, so a worker waiting in `deliver`/`scene()` wakes.
  - `Job.head` and `Job.next` go away, in favour of the ticket.
- **`Pipeline::stop`:** raise every started worker's abort flag, then send `Stop` to each.
  - Wait **only** for worker 0's cache on `back_rx`, as now.
  - Extra workers drop their job, and with it their cache, on their own thread. No waiting, so
    stop latency is unchanged.
- App (`Ahead::start`, app.rs ~2971) gets a new argument `last_encode_ms`: at the call site
  (~22747), `encode_started.elapsed()` in ms, read before the call.
  - Extras: `max_workers() - 1` when `!scene.lights().is_active()` and `last_encode_ms > 0.5 ×
    frame interval`. Else none.
  - Each extra is built like the stand-in: `fresh_light_cache()`, `set_scale(home.scale())`,
    `set_max_scale(home.scale())` (no growth mid-run), `pin_detail(Some(home.detail()))`.
- **With extras, pin the home cache the same way for the run.** Remember its
  `max_scale()` and pin (add `pub fn pinned_detail(&self) -> Option<LightDetail>` on `DrawCache`).
  Set `max_scale = scale` and `pin_detail(Some(detail))` before lending it.
  - Restore both when it comes home (`Ahead::stop`'s `Returned` arm). The value is kept in a new
    `App` field, passed into `Ahead` by `&mut`.
  - This is so every thread draws at the same scale and detail, and no frame looks different from
    its neighbours.

### M2 — deeper buffer (same file)
- `pub const PRIME: usize = 12;`, half a second at 24 fps.
- `prepared` channel `bounded(PRIME)`.
- Scenes: a shared `Arc<AtomicUsize>` count of made scenes. A worker makes a new `vello::Scene`
  while the count is below `PRIME + 2 × workers`, else waits on the recycle channel (as `scene()`
  does now).
- `LOOKAHEAD` becomes per run: `PRIME + 2 × workers`, kept in `Running` and passed to `is_ahead`
  (add a `limit` parameter). `lead` is clamped to it − 1.
- **Run id:** `Pipeline` counts starts. `Prepared` carries `run: u64`, and `take` discards (and
  recycles) any prepared frame whose `run` is not the current one. That covers a frame an extra
  worker finished after Stop, even if the next run has the same epoch.
- `pub fn queued(&self)` stays (channel + stash). Add `pub fn primed(&self, want: usize) -> bool`:
  `queued() >= want`, or the ticket's `next` is `None` (a non-looping run has nothing more to
  encode).

### M3 — pre-roll (crates/buzz-app/src/editor.rs, app.rs)
- `Playback` gets `held: bool`.
  - `Editor::hold_playback()`: `held = true`, `sound.stop()`.
  - `Editor::release_playback()`: if held, `held = false`, `accumulator = 0`, and if playing,
    `sound.play(&scene, current_frame)`, exactly as `toggle_playback` starts it.
  - `pub fn playback_held(&self) -> bool`.
  - `advance_playback` returns at once while held. `toggle_playback` clears `held`.
- App, `render`, just before `advance_playback`: on the **rising edge** of
  `playback.playing` (a new `App` field remembers last frame's value), when
  `encode_ahead::enabled()` and no Test Movie is open, call `hold_playback()` and remember
  `preroll_started = Some(now)`.
- While held, release (`release_playback()`, `preroll_started = None`) as soon as one of these
  holds:
  - (a) the pipeline is running and `primed(want)`, where `want` = `PRIME` capped at the frames
    left to play (count steps with `step_frame` up to `PRIME`);
  - (b) 5 s have passed since the hold began;
  - (c) 300 ms have passed and the pipeline is not running (it could not start: lit and
    unsettled, bands, …).

  On a light scene the buffer fills in a few frames, so the wait is not noticeable.
- While held, paint a small label **"Getting playback ready…"** at the stage's top left (8 px in,
  dark translucent box, white text), in the same pass the stage overlays are painted.
- The timeline's play button shows playing while held. Pressing stop while held cancels
  (`toggle_playback` clears `held`).

### Not now
- Lit scenes stay on one thread. If they are too slow, a later step can show them on twos (every
  second frame on a steady beat), which looks smoother than uneven late frames.

## Round 4 — the shadow does not touch the character (user 2026-12-12: "the shadow still does not touch the character if it sits")

**Measured** (copy of alaxmi5 saved 21:31; scratch `zz_sit_shadow`, render 960 wide, red hard
shadow on the character instance, every other layer hidden):
- The user's file has the Shadow layer on, with one key at frame 3556 that is now empty: they
  tried it and took it off.
- Frame 100, Alakshmi (`Symbol 7 1 1` on layer DeepakFront), standing: her feet end at
  **row 446**. The instance's resolved bounds end at row 464 (doc y 928). The red shadow starts
  at **row 478**, a 32-row gap.

**Why.** Both shadow paths take the ground line from a box that is not what is drawn on this frame:
- `ShadowRole::Own` (document.rs ~5004) uses `caster_bounds`, which is `Scene::resolved_bounds`.
  For an instance that is the symbol's box over all its frames and layers, not this frame's
  drawing. When the character sits, the feet rise inside the symbol and the box stays where the
  standing feet were.
- The rig path (`draw_rig_object_shadow`) unions each part's box rotated into place. A bent leg's
  rotated box reaches below its foot.

The thrown silhouette is a mirrored copy hung from that line, so the gap shows about twice.

| # | Step | Status |
|---|------|--------|
| S1 | `draw_object_shadow` hangs the shadow from the bottom of what is drawn on this frame | done |
| S2 | The built-in sun's character shadow (the grey one, drawn with no light on) hangs from what is drawn too | done |
| SV | Measured before → after, 960-wide renders, hard shadows. alaxmi5 frame 100 (Alakshmi standing, feet row 446): grey built-in sun shadow top **485 → 450**, red Shadow-layer shadow **478 → 450** (the 4 rows are her broom tip, the lowest drawn point). Frame 1000: 462 both (already touching). Cast characters posed sitting (thighs turned 80°, body lowered), lowest drawn row → shadow top: RADHE 450 → 452 before / 451 after; DEEPAK 413 → 418–419 before / 414 after; MISHRA JI 504 → 505 both. Workspace suite (--no-fail-fast): 197 binaries, 4950 passed, 0 failed. | done |

### S1 — crates/buzz-render/src/document.rs
- `struct Caster` (~10064) gets `measuring: bool` and `drawn: Option<buzz_geom::Rect>`.
  `Caster::add`, first thing when `measuring`:
  - Take `ctx.breathe(doc * shape.path.clone()).bounding_box()`. This is document space: no
    throw, no projection.
  - For a non-hairline stroke, inflate it by `stroke.width × (largest scale of doc) / 2`.
  - Union it into `drawn` and return. Nothing is projected or pushed.
- New `fn drawn_bounds(builder: &SceneBuilder<'_>, casters: &[(&Object, Affine, &DrawCtx<'_>)])
  -> Option<buzz_geom::Rect>`.
  - A measuring `Caster`; for each caster call
    `cast_shadows_within(builder, &mut m, object, doc, Affine::IDENTITY, part_ctx, 0)`.
  - Return `m.drawn` if it has width or height.
  - This is the same walk the silhouette takes: hidden objects, instance frames, rigs and warps
    all exactly as the shadow sees them.
- `draw_object_shadow` (~9485), first line:
  `let caster = drawn_bounds(builder, casters).unwrap_or(caster);`.
  Everything after (the throw, the blur's scale at the feet) uses it. Both callers are unchanged;
  their boxes become the fallback.
- Doc comments: a line on `drawn_bounds` saying why (a symbol's bounds span all its frames; a
  rotated part's box reaches below its foot).
- `a_characters_parts_throw_one_shadow_from_its_feet_and_keep_it_across_poses` and every other
  buzz-render shadow test must still pass.

**S1 measured** (after): Alakshmi frame 100, the red shadow starts at row 450 (feet 446; was 478).
Frame 1000: 461 → 462. Cast characters posed sitting (thighs turned 80°): RADHE 450 → 451,
MISHRA JI 504 → 505, DEEPAK 413 → 414. **But** the plain render (no Shadow layer) still shows a
**grey** shadow starting about row 485, under feet at 446. That one is the built-in sun's character
shadow (`LightRig::with_character_shadows`, on whenever no light is on and
`no_character_shadows` is false), drawn by the lit shadow pass. It is most likely what the user
sees.

### S2 — the lit shadow pass (same file)
Three places take the ground line from `caster_bounds` (the symbol's all-frames box). They must
change together: the group's area is the throw of the same boxes, so changing one alone clips the
shadow.
- `shadow_group_bounds` (~9655): per object, the box is
  `drawn_bounds(builder, &[(object, Affine::IDENTITY, ctx)])`, falling back to `caster_bounds`.
  Use it both for `shadow.at(b)` and for `transform_rect_bbox(b)`.
  - Add a `builder: &SceneBuilder<'_>` parameter. At both call sites (~4938 inside the memo
    branch, ~4965) pass the **outer** `builder`. The measuring walk never draws, so which one is
    passed doesn't matter.
- `run_shadow_pass` (~9711): `shadow.at(<the same per-object box>)`.
- `run_rig_shadow_pass` (~9834): each object's box is
  `drawn_bounds(builder, &[(object, part.follows, ctx)])`, which is already in the rig's plane,
  so no `transform_rect_bbox`. Fall back to `part.follows.transform_rect_bbox(caster_bounds(..))`.
- A small helper (e.g. `fn ground_box(builder, object, owner, doc, ctx, bounds) -> Rect`) keeps
  the three identical. Its doc comment says why, pointing at `drawn_bounds`.
- The memos (`ShadowMemo`, the rig signature) are unchanged. The box comes from the same objects,
  frames and transforms the silhouette does, which the signatures already cover.
