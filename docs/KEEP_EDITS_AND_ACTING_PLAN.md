# Keep hand edits + better automatic acting (2026-12-22)

User, 2026-12-22: "yes do it but make sure no regression occurs. the whole suite should
run to confirm it broke nothing. write tests for all new things."
(This replaces the "no new tests" rule for this work.)

Goal: less hand work per dialogue scene.
- **A**: Lip Sync All Characters / Add Life / moods can be run again without wiping keys
  the user made or changed.
- **B**: characters act while they talk (gestures on the words and the loud beats, no two
  lines moving the same way), and listeners react.

Scope: Cast characters (layer rigs) written by `crates/buzz-app/src/scene_life.rs`.
Character symbols performed by the user's own talking command, and the Producer's episode
build (`episode.rs`), are NOT changed: their output must stay as it is.

## Status

| Step | State | Evidence |
|---|---|---|
| A0 Multilingual speech model installed (4 files, SHA-256 match) | done 2026-12-22 | `%APPDATA%/BuzzAnimate/models/whisper-small_*` |
| Baseline whole suite before any change | done 2026-12-22 | 178 programs build (`-j 6`; more runs out of memory while ComfyUI runs). Every test passes except 8 in `draw_inside_character` (test setup changes the scene inside `edit_view`, a debug-only assertion; failed before this work). With the GPU full (another job), `buzz-app --lib` loses 9 eyedropper/API tests or crashes on exit after 1395 passes: rerun alone |
| A1 Stamp on generated keys | done 2026-12-23 | `Keyframe::stamp`/`fingerprint`/`is_untouched` + `GeneratedStamp` in buzz-scene/src/timeline.rs; every construction site updated; round-trips in buzz-doc/src/serial.rs (`a_keyframes_stamp_round_trips`). `cargo test -p buzz-scene -p buzz-doc -p buzz-act` all green (187+13+4+4+5+14+6+4+262+733 passed, 0 failed, 4 ignored unrelated) |
| A2 Generate, then put the user's keys back | done 2026-12-23 | `merge_user_keys` (buzz-scene), `placement_of`/`placement_track`/`rebuild_root_placement`/`set_placement` (buzz-act layer_rig.rs), `rewrite_chart_keys` (buzz-act face.rs), keep-user-keys snapshot wiring in scene_life.rs (`begin_/end_keep_user_keys`, `life_and_moods`, `mark_generated` now stamps). 5 new integration tests added to `buzz-app/src/scene_life.rs` (re-run with no edits, chest-only edit survives + doesn't shift later keys, dragged character stays put, mood-inside-Lip-Sync-All keeps a user key, edited mouth key survives Lip Sync All): all pass, each confirmed to fail when the mechanism it covers was briefly broken. `cargo test -p buzz-app --lib scene_life`: 14/14 green |
| A1/A2 review | **accepted** 2026-12-23 after R1-R7 and three fixes by Opus (track built once per run, a moved key keeps its old stamp, mood end key takes its neighbour's `placed`) | `buzz-app --lib` 1404 passed before those fixes with nothing lost against the baseline; after them scene_life 20 passed incl. exact 150 px drag; 3-minute scene redone in 0.04 s |
| R1-R7 Review fixes | done 2026-12-23 | R1: `Existing::{Keep,Replace}` through `merge_user_keys`/`lip_sync_all_except`/`add_life`/`apply_mood`/`reapply_moods`/`rewrite_chart_keys`, public entries still pass `Replace` (buzz-scene/src/timeline.rs, buzz-act/src/face.rs, buzz-app/src/scene_life.rs). R2: fingerprint now covers `ease_curve`, `tween.extra_rotations`/`orient_to_path`, instance `sync_to_root`, `filters`/`blend`/`spatial`/`modifiers`/`text`/`turnaround`/`locked` (gated non-default), shape path/fill/stroke/blend recursing into groups, armature pose, warp handles — word-wise FNV (timeline.rs). R3: a mood's own `ensure_keyframe(to)` boundary key is stamped when newly made and the key governing `to` was itself untouched (`apply_mood_inner`, scene_life.rs:405-430). R4: `GeneratedStamp.wrote` added (buzz-scene/src/timeline.rs, buzz-doc/src/serial.rs); `placement_track`/`rebuild_root_placement` (buzz-act/src/layer_rig.rs) use it to classify pose-only (<0.5px pivot move) vs moved. R5: untouched keys trust their own `placed` directly (no `edited` flag); tween-interpolated between known keys, held after; `carry_across_generated` (buzz-app/src/editor.rs, now `pub(crate)`) carries `wrote` alongside `placed`; new `layer_rig::stand` (layer_rig.rs) makes frame 0 trust its own stamped `placed` too, fixing the re-run drift at frame 0. R6: `UserKeySnapshot` thread-local removed, passed as an explicit `Option<&UserKeySnapshot>` (`outer` param) through `apply_mood_inner`/`reapply_moods_in`. R7 tests (all in buzz-app/src/scene_life.rs unless noted): `a_drag_through_the_editors_own_move_carries_into_later_generated_keys` (<0.5px, exact in practice), `a_drag_without_carrying_leaves_later_keys_where_they_were` (no `carry_across_generated`: later keys bit-for-bit unmoved), `a_chest_turn_about_a_distant_pivot_does_not_shift_later_keys` (0.3 rad, 500px pivot, during a breath bob) plus its matching case in buzz-act/src/layer_rig.rs (`a_chest_turn_about_a_pivot_500px_away_does_not_move_a_later_breathing_key`), `a_mood_boundary_key_does_not_survive_as_the_users_into_lip_sync_all` (R3), `carry_across_generated_re_stamps_wrote_alongside_placed` (carry re-stamping), `a_re_run_with_no_user_keys_matches_the_first_run` tightened to include frame 0, plus 6 R2 field-group tests and 3 R1 existing-vs-stamp tests in buzz-scene/src/timeline.rs. Every new/tightened test confirmed to fail when the mechanism it covers was briefly broken, then restored. `cargo test -p buzz-scene -p buzz-doc -p buzz-act`: 188+13+4+4+5+14+6+4+262+742 passed, 0 failed (4 ignored, unrelated). `cargo test -p buzz-app --lib scene_life`: 18/18 green |
| A3 Unmarked keys: ask once | done 2026-12-23 | New `scene_life::unmarked_characters(scene, skip, only)` (a character the built-in writer would touch, with a non-blank body key after frame 0 and no stamp at all). `end_keep_user_keys` now returns the count of user keys it kept (`LipSyncAllReport.user_keys_kept`), appended to Lip Sync All's status line. App-level: `PendingExisting` + `unmarked_existing_dialog` ("Already animated" window, styled after `who_is_who_dialog`; Keep/Replace buttons, Enter = Keep; closing without choosing writes nothing) wired into `lip_sync_all_finish`, which is skipped entirely (not asked) when `forced_existing` is given (headless/agent runs: default Keep). Test `scene_life::tests::keep_or_replace_on_unmarked_keys` (Keep puts the hand key back byte-exact and reports `user_keys_kept > 0`; Replace writes over it), confirmed to fail when `existing` was briefly hardcoded to Replace, then restored |
| A4 Redo for the selection only | done 2026-12-23 | `lip_sync_all_except` gained `only: Option<&HashSet<LayerId>>` (character scope) and `range: Option<(u32,u32)>` (frame scope); every writer inside it (talk, blinks, mouth chart, moods, keep-user-keys) now reads `lo`/`hi` instead of `0`/the whole scene, and a scoped call never writes past its own `hi` (the unscoped path is unchanged bit-for-bit). New `Editor::redo_lip_sync_apply` writes only the in-range captions (clearing just that layer's own keys inside the range) then calls the scoped engine write, as one undo step ("Redo Lip Sync for Selection"). New command `Command::RedoLipSyncForSelection` on Sequence ▸ Redo Lip Sync for Selection, enabled only with a Cast character or character symbol selected (`scene_life::selected_talkers`); with more than one frame selected it scopes to that range, else the whole scene. App-level `redo_lip_sync_run` reuses the last hearing (`App.last_hearing`, keyed by `scene_life::hearing_key` — sound samples + script + fps + character names) or hears it again off the UI thread. Headless: new agent tool `redo_lip_sync {characters?, from?, to?, existing?}` (`agent::jobs::redo_lip_sync` + `App::agent_redo_lip_sync`, `Route::Excluded` for the plain command since it reads the user's own selection) never opens the ask-once window. Tests in `scene_life.rs`: `a_redo_scoped_to_one_character_leaves_the_other_untouched` and `a_redo_scoped_to_a_range_leaves_outside_untouched`, each built so a full re-run *would* change the untouched side (a changed hearing moving a line), both confirmed to fail when the scope check was briefly removed, then restored. Known gap: no dedicated editor/app-level test for "one undo step" on `redo_lip_sync_apply` itself or for the caption-layer range-clipping; the general agent-run undo harness (`agent_bridge::tests::a_run_is_one_undo_step_and_one_undo_restores_the_document`) covers the same `doc.edit`/`collapse_run` mechanism this reuses |
| A3/A4 review | accepted once S1-S5 are done | see Review fixes S |
| B1 Acting plan (pure) | done 2026-12-23 | New `buzz-act/src/acting.rs`: `ActingLine`/`ActingTrack`/`Move`/`Accent`/`Nod`/`Lean`/`Overlay`, `plan()` and `overlay()`; the word logic (`Cue`, `stem_word`, `action_cue`, `dialogue_cue`, `cue_for`, `gesture_for`, `talk_amount`) moved from `episode.rs` unchanged and re-exported so `episode::gesture_for` (used by `storyboard.rs`) still resolves; `Action` gained a stable lowercase `Serialize`/`Deserialize` name. Includes B3's listener plan data (lean/nod), not its drawing (eye tracking left for B3 itself). 17 new tests in `acting.rs`, each confirmed to fail when the mechanism it covers was briefly broken, then restored. `cargo test -p buzz-act`: 205+13+4+4+5+14+6+4 passed, 0 failed. `cargo test -p buzz-app --test episode_build`: 22/22 green; `cargo test -p buzz-app --lib episode::`: 18/18 green (unchanged) |
| B1 review | **accepted** 2026-12-23 after fixes by Opus: lean was 0.5 deg (now ~5), moves could overlap on back-to-back lines, quiet takes lost accents, strongest beat wins, no accent inside a gesture, lean held across short pauses | buzz-act lib 211 passed, 6 new tests |
| Review fixes S1-S5 | **partly done** 2026-12-23 (S1, S3, S4, and S2's mouth/lid-chart half) | See "Review fixes S1-S5" section below for what's done, what's deliberately not wired this round, and why |
| B2 Acting performed, kept with moods | **partly done** 2026-12-23 (order step 1 only) | `perform::apply_from_with(scene, object, performance, placed, extra: &dyn Fn(u32) -> Extra)` added, `Extra { amount, head, chest }` (neutral = `Extra::default()`, amount 1.0 / head 0.0 / chest 0.0); `apply_from` is now `apply_from_with(..., \|_\| Extra::default())`; `apply_layers` likewise folded into `apply_layers_with`, dispatched from `apply_from_with` for a layer rig. `amount` multiplies `Performance::amount` before `pose_on`; `head`/`chest` are added onto those two joints after, before `tilted`'s own head-tilt. 2 new tests in `perform.rs`: `neutral_extra_gives_the_same_keys_as_apply_from_on_an_armature_and_a_layer_rig`, `a_non_neutral_extra_changes_the_pose_by_exactly_itself`; both confirmed to fail when briefly broken (a non-neutral default in `apply_from`; the head/chest `beat.set` calls removed), then restored. `cargo test -p buzz-act`: 231 passed (lib) + the usual integration suites, 0 failed. Steps 2-7 (data structs in `buzz_scene::acting`, levels through the hearing, one performer function for lip sync + moods, Act While Talking setting, listeners, S2 body layers, S5 tests) not started — see note below |
| B2 order steps 2-7 | todo | Not started this round, for lack of time, not because of a blocker. Step 2 (`Layer::acting: Option<ActingTrack>`) needs `ActingTrack`/`Move`/`Accent`/`Nod`/`Lean` moved into `buzz_scene::acting`; `buzz-scene` cannot depend on `buzz-act`, so `Move`'s `action: Action` field cannot keep that type as-is in the moved struct — the reviewer's text ("the action as its stable name") reads as storing the stable lowercase name, not the `buzz_act::perform::Action` enum, which means every one of `acting.rs`'s ~20 tests and its literal `Move`/`Accent`/`Nod`/`Lean` construction sites touch this representation change. That is real, test-covered work, not a design question, but it did not fit in the time available alongside step 1 and this plan's own "aim to be done within 60 minutes, stop after a finished step" instruction. Steps 3-7 depend on step 2's shape and were not started either |
| B3 Listeners react | todo | |
| Review: whole suite after, compared with baseline | todo | |

## Rules

- Work on top of the user's uncommitted changes. Never `git checkout/restore/stash/reset`.
  No commits. No `cargo fmt`. Files keep their line endings.
- Export `BUZZANIMATE_RECOVERY` to a scratch folder for every test run.
- One undo step per command. Each command has a menu item and an agent verb.
- Never change or weaken an existing test to make it pass. If one fails, the code is wrong
  or the case comes back to the reviewer.
- Update the Status table after each step.

## A1 — Stamp

`Keyframe` (buzz-scene/src/timeline.rs) has `generated: bool`, but few edit routes clear
it, so it cannot prove a key is untouched. Add `stamp: Option<GeneratedStamp>`:

    pub struct GeneratedStamp { pub hash: u64, pub placed: Option<[f64; 6]> }

- `hash`: fingerprint of the key as written. Per object: id, transform (coefficients
  rounded to 1e-3), pivot, visibility/colour effect if on the object, instance symbol +
  first_frame + loop mode; for non-instances a cheap shape proxy (kind, path element count,
  bounds rounded to 1e-2). Plus the key's tween kind/easing and `color`. Use a hash that is
  stable across runs and platforms (write a small FNV-1a; not `DefaultHasher`). Round so
  that a save/load gives the same hash (-0.0 == 0.0).
- `placed`: where the character stood when the key was written (body/root layer only).
- `Keyframe::is_untouched()`: stamp present and equal to a fresh fingerprint.
- Route-independent: no edit code has to clear anything; any change shows by itself.
- `carry_across_generated` (editor.rs) legitimately moves generated keys: for keys that were
  untouched before the shift, re-stamp after it and move `placed` by the same delta. The key
  the user moved is not re-stamped.
- Saved in the file (serial.rs) as an optional field, skipped when `None`; default on load.
  FORMAT_VERSION stays 55 and a document without stamps saves byte-identically to today.
- Copy/duplicate/insert-keyframe paths that set `generated: false` set `stamp: None`.

## A2 — Generate, then put the user's keys back

Do not teach the generators about hand keys (parts' own transforms are solved against
generated parents). Instead, for each character and range:

1. Snapshot the rig part layers and mouth/lid chart layers.
2. Run the existing writers exactly as now (clear, write).
3. Stamp what was written.
4. Merge the user's keys from the snapshot, per layer:
   - **User key** = `start > 0`, in range, and not untouched. Blank pose-switch keys keep
     today's behaviour.
   - Each user key goes back exactly as it was, replacing a generated key on that frame.
   - Between two neighbouring user keys with no untouched generated key between them in the
     snapshot, the span is the user's: remove generated keys written there.
   - A user key keeps its own tween; the generated key before it keeps tweening into it.
5. Root/body layer: rebuild where the character stood. Placement track from the snapshot =
   `placed` of untouched keys, and at user keys the placement read from the key; after the last
   one it holds. New generated root keys are multiplied by P(f)·P(0)⁻¹ and stamped with P(f).
   So a character walked or dragged across the stage stays there while the talk is redone.
   A user key that only turns the chest (a pose, translation of the pivot unchanged within
   0.5 px) must not shift the keys after it.

Applies to: `lip_sync_all_except`, `life_of`, `apply_mood`, `reapply_moods`. Nested calls
(moods inside lip sync all) snapshot ONCE at the outermost call, or generated output of the
first pass would be mistaken for user keys.
Mouth/lid charts: when a chart layer has no stamp at all, it is replaced as today.
With no user keys, the resulting drawing is identical to today's (test this).

## Review fixes R1-R7 (2026-12-23), before A3

- **R1 Unstamped layers.** `merge_user_keys` counts every unstamped key as the user's, so an older
  scene or a mouth from Lip Sync This Mouth would block a re-run. Add
  `Existing::{Keep, Replace}` through `lip_sync_all_except`, `add_life`, `apply_mood`,
  `reapply_moods`, `rewrite_chart_keys`. Public entry points of today pass Replace.
  Rule: decided per CHARACTER for body layers (does any part layer hold a stamp after frame 0?)
  and per chart layer for mouth/lid. No stamp: Replace = nothing is the user's (today's result);
  Keep = every key is. Some stamp: unstamped and changed keys are the user's, whatever the argument.
  Chart layers with no stamp are always replaced.
- **R2 Fingerprint gaps.** Also cover: `ease_curve`, `tween.extra_rotations`,
  `tween.orient_to_path`; instance `sync_to_root`; object `filters`, `blend`, `spatial`,
  `modifiers`, `text`, `turnaround`, `locked` (each only when not default); for shapes the path points
  (rounded 1e-2), fill, stroke and `blend`, recursing into groups; armature pose; warp handles.
  Hash word by word, not byte by byte: a traced part can hold thousands of points.
- **R3 The key a mood makes at its end.** `apply_mood_inner` calls `ensure_keyframe(layer, to)`;
  that key is unstamped, so later it passes for the user's. When it is newly made and the key
  governing `to` before was untouched, stamp it (with `placed` on the root). Same check for any
  other key the writers make outside `from..to`.
- **R4 Placement measured exactly.** Add `wrote: Option<[f64; 6]>` to `GeneratedStamp` (root/body
  key only): the body object's own transform as written. For a changed key with a stamp,
  `D = U * inverse(wrote)`; move of the pivot = `U*pivot - wrote*pivot`. Under 0.5 px it is a pose
  only and the track is unchanged; otherwise `P = D * placed`. Without a stamp, compare the pivot
  point under the key's placement with the same point under the track.
- **R5 Track.** An untouched key always gives its own `placed` (`carry_across_generated` has already
  moved it, `placed` and `wrote` alike), no `edited` flag. Between two known keys joined by a tween
  the placement is interpolated (`tween::lerp_affine`), else held. After the last it holds.
  P(0): when frame 0's root key is untouched use its stamped `placed`, not a fresh `placement()`:
  today each re-run reads the last run's breathing as part of the stand and drifts a little.
- **R6 No thread-local.** Pass the snapshot explicitly (an `Option<&Snapshot>`/context argument); a
  stale thread-local after a panic or early return would silently switch the feature off.
- **R7 Tests.** Tighten the drag test to 0.5 px, dragging through the editor's own move (so
  `carry_across_generated` runs), and to a drag made without it (later untouched keys stay where they
  were). Re-run twice = once INCLUDING frame 0. Chest turn of 0.3 rad on a body whose pivot is 500 px
  from the origin and during a breath bob: later keys unmoved. One test per R1 case, per R2 field
  group, R3 (mood 0..60, then lip sync all: no leftover key at 60), and carry re-stamping.

## A3 — Unmarked body keys: ask once

A character that has body keys after frame 0 and not one stamp was either hand-animated or
written by an older version; that cannot be told apart. Lip Sync All Characters then asks in
a small window (same style as Who's who): "These characters already have movement: <names>.
Keep it / Replace it", default **Keep it**. Keep = all their body keys count as the user's.
Engine API takes an explicit `Existing::{Keep, Replace}`; the agent verb gets
`existing: "keep"|"replace"` (default keep). Existing callers/tests that re-run on unstamped
scenes pass `Replace`, which is today's behaviour.
The status line says how many of the user's keys were kept.

## A4 — Redo for the selection only

Sequence ▸ **Redo Lip Sync for Selection**: the selected Cast characters only, inside the
selected frame range when more than one frame is selected, else the whole scene. Characters
and frames outside are untouched, bit for bit. The last hearing (lines, shapes, levels) is
kept in memory, keyed by sound content + script + fps, so a redo does not listen again.
Agent verb `redo_lip_sync {characters?, from?, to?, existing?}`.

## B1 — Acting plan (pure, `buzz-act/src/acting.rs`)

`plan(lines, levels, fps, seed) -> ActingTrack`, deterministic, no scene access.
Input per line: speaker, text, frame span; `levels` = `Clip::frame_levels(fps)` (add to
`Hearing`). Output per character: moves over frame ranges.

- **Gesture from the words**: reuse `episode::gesture_for` + `talk_amount` (move the word
  tables to buzz-act and re-export, so episode.rs output is unchanged). At most one per line,
  placed on the strongest beat of the line that leaves room for the whole move.
- **Accents**: the strong beats inside a line (`beats_from_levels`, relative to that line's own
  loudness), at least 0.6 s apart: a small head dip, chest and hand lift, peak ON the beat,
  0.12 s in and 0.25 s out.
- **Variation**: amount 0.85–1.15 and tempo 0.9–1.1 per line, seeded by character + line; the
  same word gesture not twice in a row for one character (second becomes accents only).
- Lines under 0.6 s: talk only. No levels (silence, no sound): words only, no accents.
- **Listeners** (B3): for every other character on stage and not speaking.

## B2 — Performed, and kept with moods

- `perform::apply_from` gains a sibling taking `&dyn Fn(u32, &mut Beat)` applied to each beat;
  `apply_from` calls it with a no-op, so every existing caller is unchanged.
- The track is kept on the character's folder layer (`acting`, optional, serde-skipped when
  empty; next to `moods`), because `apply_mood`/`reapply_moods` rewrite the body: they perform
  from the track, scaled by the mood style, instead of plain Talk/Idle. Without a track they do
  exactly what they do today.
- Sequence ▸ **Act While Talking** (checkbox, default on, saved with the tool settings). Off =
  today's plain talk.
- Hands never cross the face; amounts stay inside what G4 accepted.

## B3 — Listeners react

While someone else speaks: head leans a little towards the speaker (sign from where they
stand and from a flipped/mirrored placement), a small nod at some phrase ends (seeded, at
least 1.5 s apart, not everybody on the same frame), one short lean back on a shouted line.
Built on Idle, so breathing goes on. A narrator's line gets no reaction. Alone on stage: none.
If the forked head has an eyeball layer (check the 6 FLA roles), eyes rest on the speaker
within the eye white; if not, head only — say which in the Status table.

## Review fixes S1-S5 (2026-12-23), done together with B2/B3

- **S1 Redo leaves captions alone.** `redo_lip_sync_apply` rewrites every speaker's captions in the
  range, so redoing one character loses caption edits. Remove its caption code entirely.
- **S2 Drawing after a redone range.** With a range, a mouth or lid key inside it is held past its
  end. Before writing, when the chart shows something at `hi` with no key there, add a stamped key at
  `hi` holding what was drawn (as `apply_mood_inner` does with `after`). Body layers the same way
  (`layer_rig::key_at`, stamped as in R3). Drawn mouth and lids outside the range are identical.
- **S3 No work per UI frame.** `sequence_menu_info` runs every frame: `redo_lip_sync_enabled` is only
  "something is selected"; the command itself says why it cannot run. `hearing_key` hashes sample
  count, rate, channels and every 97th sample, not all of them.
- **S4 Wording.** The status says "kept 3 of your keys", not "the user's own key(s)".
- **S5 Missing tests.** Redo is one undo step and undo restores the document; redo leaves an edited
  caption alone; agent `redo_lip_sync` with nothing heard yet starts the job and applies its scope
  when the result arrives; cache hit starts no job; drawing after the range unchanged (S2).

### S1-S5 implementation status (2026-12-23, this round)

- **S1 done, verified.** `editor.rs::redo_lip_sync_apply` no longer touches the caption layer at
  all; the whole caption-redraw block (fps/clo/chi, stage/size/baseline/colour, the `drawn` loop,
  the clearing+writing `doc.edit`) is removed.
- **S3 done, verified.** `editor.rs::sequence_menu_info`'s `redo_lip_sync_enabled` is now
  `!self.selection.ids().is_empty() || !self.selection.selected_layers().is_empty()` (no
  `talkers()`/`selected_talkers()` walk on every frame); `redo_lip_sync_start` already reports
  "select a Cast character or a character symbol first" when the deeper check fails, so the command
  itself still says why it cannot run. `scene_life::hearing_key` now hashes sample count, rate,
  channels and every 97th sample instead of every sample.
- **S4 done, verified.** Both `lip_sync_all_apply` and `redo_lip_sync_apply` say
  `"kept {n} of your key(s)"`.
- **S2 done only for the mouth/lid charts; NOT done for body layers — see below.** A chart holds its
  last key's value forward with no interpolation, so pinning the value at `hi` (read before the
  write, restored after only if the write actually changed it) exactly reproduces every frame after
  `hi`: implemented in `write_mouth`/`write_blinks` (`hold_end: bool` parameter), verified by the
  existing `a_redo_scoped_to_a_range_leaves_outside_untouched` test's own `drawn_mouth` check
  (strengthened to compare `resolved_at` for every frame `hi..58`, not only the keyframe list).
  **Body layers are a different problem, not the same fix**: a body layer's transform is
  continuously tweened between keyframes, so a held key at `hi` alone reproduces the value *at*
  `hi` exactly, but the frames strictly between `hi` and the next untouched keyframe past it tween
  from a different starting point (`hi` itself, a new key) than the original run's tween did (from
  whichever real key used to sit before `hi`) — same two curve endpoints, different fraction at
  every interior frame, so (confirmed by instrumenting the test) at least one interior frame drew
  differently even once the value exactly at `hi` and the tween descriptor carried over at `hi` were
  both correct. That is a structural property of how the tween is evaluated (`(frame-start)/
  (next.start-start)`), not a bug in the attempted fix, and the plan's own text ("Body layers the
  same way") does not anticipate it. A `snapshot_boundary`/`hold_boundary_if_changed` pair
  implementing the single-held-key approach was built, found to leave one interior frame drawing
  differently on the existing test, and removed again rather than leave it wired to an unverified
  result or weaken the test's own content check to hide the gap. **This needs the reviewer's
  decision** (pin more than one point along the tail span, change what "untouched" means for a
  continuously-tweened boundary, or something else) before body layers can be done.
- **S5 not started.** The underlying mechanisms (cache hit via `last_hearing`, job start, one undo
  step via `doc.edit`/`collapse_run`, `lip_sync_pending_scope`) already exist in `app.rs`; this is
  new tests exercising them, not new logic, and needs a `pub(crate)` character fixture shared between
  `scene_life.rs`'s and `editor.rs`'s test modules (or a self-contained one in `editor.rs`) that
  wasn't built this round.

**Why B2/B3 were not started this round:** partway through S2, `cargo build`/`cargo test` began
reporting "Blocking waiting for file lock on build directory", and
`crates/buzz-act/src/{lib.rs,between.rs,perform.rs,face.rs,layer_rig.rs,direct.rs}` — exactly the
files B2 needs to edit — showed file timestamps seconds old, including a brand-new, still-growing,
untracked `buzz-act/src/between.rs` (28 KB). Something else was actively building and editing this
exact crate, in this exact working tree, while this round ran. Starting B2's own edits to those same
files alongside that is unsafe (risk of overwriting or conflicting with whatever that other process
is doing) and was not done. `buzz-app --lib` also showed non-reproducible test failures across three
consecutive runs with zero overlap between them (motion_store file-system tests one run, eyedropper/
swatch/local-API timing tests another, 0 failures a third) — consistent with the baseline row's own
note about GPU/CPU contention from another job, not with anything this round's edits touched.

## B2/B3 details fixed by the reviewer

- `perform::apply_from_with(scene, object, performance, placed, extra: &dyn Fn(u32) -> Extra)` with
  `Extra { amount: f64 /* multiplies Performance::amount */, head: f64, chest: f64 }`; `apply_from`
  calls it with the neutral `Extra`. Hands lift through `amount` (Talk's hands rise with it), never by
  turning shoulders directly. Accent and nod heads use the sign `Action::Nod` uses on that rig
  (`arms_mirrored` included). With the neutral `Extra` every key is bit-identical to today.
- `Lean` stores `side: f64` (-1/0/+1), filled in when the track is planned for a scene, in place of
  the closure in `overlay`; `toward` indexes a list that does not outlive the run. side = sign of (the
  speaker's x - the listener's x) at the line's first frame, times the sign of the listener's
  placement determinant (mirrored characters).
- `Hearing`, `AiResult::LipSyncAllHeard` and `PendingLipSyncAll` carry `levels`
  (`Clip::frame_levels(fps)`).
- `Layer::acting: Option<ActingTrack>` next to `moods`/`traits` cannot name a buzz-act type from
  buzz-scene: move the plain data structs (ActingTrack, Move, Accent, Nod, Lean) to
  `buzz_scene::acting` with the action as its stable name, and keep `buzz_act::acting` as the planner
  that re-exports them. Serde-skipped when none; a document without one saves byte-identically.
- One function performs a character over `from..to` from its track, its style (mood/traits) and the
  gaps (Idle), used by lip sync all AND `apply_mood_inner`. No track = exactly today's code path.
  Style scales amounts and tempo and adds head tilt on top of the track.
- Gestures that need a head are skipped on a rig without one; one-shots keep `step` 2.
- A redo of a range or one character plans from ALL lines, then performs and stores only the scope,
  so the rest of the track and the variation stay as they were. Listeners outside `only` are untouched.
- Add Life over a character that has a track performs the track, not plain Idle.
- Setting: `workspace.act_while_talking` (default true, saved with the workspace) with the checkbox
  Sequence > Act While Talking, and an agent way to set it. Off = the track is cleared on that run and
  the output is today's, key for key.
- Character symbols performed by the user's own command: unchanged; but they count as speakers that Cast
  listeners look at.
- Eyes: report whether any of the 6 FLA roles' heads has a separate eyeball layer a key could move.
  Do not build eye movement in this step.

## Tests to write (all must be able to fail: check each by breaking the code once)

A: stamp survives save/load; any of move, rotate, tween change, chart frame change makes it
touched; no-stamp document saves as before; re-run with no user keys = first run; one edited
forearm key survives a re-run bit for bit and its neighbours are regenerated; a user-owned
span stays free of generated keys; an edited mouth key survives; a character dragged at frame
N stays there after a re-run; a chest-only pose edit does not shift later keys; moods inside
lip sync all keep user keys; keep/replace on unstamped keys; redo for one character leaves
the other untouched; redo for a range leaves outside untouched; one undo restores everything.
B: same input = same plan; accents land on synthetic loud beats; gesture from Hindi/Hinglish
words; no repeat in a row; quiet input = no accents; short line; mood over acting keeps the
gestures; toggle off = today's output; listener leans to the correct side incl. mirrored;
nods spaced and not in unison; narrator = no reaction; speaker is never also a listener.

## Review gate

Whole suite (`tools/test_all.py`) after, compared by name with the baseline: no new failure,
no missing test. Stills strip of a two-character scene looked at by the reviewer.

## Full suite, 2026-12-23 15:00

- Three whole runs, 178 programs. Last: 5225 passed, 1 failed, 56 ignored. The one is
  `the_live_preview_stays_within_a_frame_budget_on_a_huge_stroke` (16 ms limit): failed in 2 of the 3 whole
  runs, passes in 3 of 3 app-only runs (1467 of 1467), and 25 of 25 on both the morning's build and this
  one under the same load.
- No test removed or newly ignored; S5 tests written (`app/timing_and_redo_tests.rs`); menu code reviewed.
- Installed 2026-12-23 18:20 at the user's request. Stills of a two-character scene still not looked at.
- Same evening, user request: timeline scroll bars drawn as the stage's (no track); the tool strip never scrolls, rows that do not fit are in its "..." menu (`panels::tool_rows_that_fit`).

## Where this stood, 2026-12-23 11:50

- S1-S4, B2 and B3 are built by Opus in `scene_life.rs` (`SavedActing`, `plan_acting`, `act_over`,
  `acting_for`, `pin_boundary`); acting is kept as JSON in `Layer::acting`. Setting: Sequence > Act
  While Talking. Not done: S5 tests (one undo step, edited caption kept, agent background path, cache).
- Heads' eyeball layers were not checked. No picture of the acting has been looked at yet.
- Hindi model tried on Marker 01, 128-178 s: 9 of 9 lines placed.
- `draw_inside_character` fixture fixed: 8 of 8 pass.
- Improvement plan: engines `retime.rs`, `between.rs`, `shot_checks.rs` reviewed. Check Scene window is
  in `app/check_scene_window.rs`. Retime / Spacing / Animate Between menus, windows and agent verbs came
  from a builder stopped before it reported: compiles, since reviewed and tested, see above.
- STILL REQUIRED before install: `command.rs` count test, whole suite against the baseline
  (scratchpad `baseline2.txt`, `lib_base1.txt`), stills of a two-character scene, then build + install.
  Then tell the session "Trained LoRAs for short films" that it can resume.
