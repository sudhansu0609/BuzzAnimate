# Every pose lined up; drops land where they are let go

User, 2026-12-21: "make sure all the poses inside a cast character are of same
size, and at the same place and same pivot point. And also if I drag an object
from library or asset it shall be placed at same place where I drag and leave
it."

## What was found (Opus, measured on the user's files, read only)

Throwaway `examples/zz_pose_audit.rs` (delete when done) over
`%APPDATA%/BuzzAnimate/assets/Cast` and `alaxmi6.buzz`, each symbol set's
poses at frame 0 (`cast_combine::pose_box`) against the set's owner:

- Lined up already: mishra, frontBody, man1, man2, radhe, bhushan.
- **Cast `Character.buzz` (Deepak)**: owner `DeepakFront` 394 tall, feet
  (619,407); four poses ~6x as tall (2306–2408) with feet thousands of units
  away (e.g. `deepkaSideWalk` feet (−2151,2387)).
- **Cast `Character 2.buzz` (alaxmi)**: sizes within 4 %, feet 1221 units apart.
- **alaxmi6.buzz**: four Deepak sets (copies `… 1`, `… 2`), the same 5–6x and
  ~3400-unit spread. In the film the user has scaled each instance by hand to
  hide it.

Why: `cast_combine::normalise_poses` (same height as the owner, feet on the
owner's feet) runs only on combine, on cast placement (`line_up_placed_poses`)
and in pose editing. A set made by hand — Properties ▸ Include…, Duplicate
Symbol (`editor.rs` ~12019), the agent's `include_in_set`
(`agent/props.rs` ~1665) — is never lined up.

**Pivot**: an instance with `pivot: None` turns about the centre of what it
shows (`Scene::pivot_of`), so a switch to a pose with another box moves the
pivot; nothing keeps it.

**Library drop**: `Editor::place_symbol` puts the symbol's *registration
point* under the pointer (`Affine::translate(at)`); a symbol drawn away from
its origin (every FLA character) lands off to one side. Animate puts the
artwork's middle under the pointer. Asset drops (`place_asset_at`) already
centre on `resolved_bounds` — but in each layer's own space, ignoring layer
parenting/depth of the arrived layers.

## Steps

### P1 — drops land under the pointer (editor.rs)

- `place_symbol`: after `add_instance_at`, measure the placed instance as the
  stage shows it (its `resolved_bounds` at the frame, carried to edit space the
  way the selection box is — `layer_to_seen`) and move it so that box's centre
  is exactly `at` (edit space). One undo step, as now.
- `place_asset_at`: measure each arrived object in edit space (`layer_to_seen`
  of its layer at the frame) before the union, and convert the delta back into
  each object's layer (`seen_to_layer`) when moving it, so parented/depth
  layers and an open symbol land right too.
- Tests (headless): a symbol whose artwork sits at (+500,+300) from its
  registration lands centred under the drop — with the camera on and zoomed, on
  a depth layer, inside an open turned symbol; an asset (a Cast character with
  layer parenting) dropped likewise, its on-screen box centre within 1 px of the
  drop.

### P2 — every set is kept lined up (cast_combine.rs, editor.rs, scene)

- `cast_combine::line_up_set(scene, owner) -> Vec<(String, f64)>`: like
  `normalise_poses` (members to the owner's height, feet on the owner's feet,
  registration = the owner's) **and keeps the picture**: for every instance of a
  moved pose — on every stage layer and inside every library symbol, on every
  keyframe — `transform = transform * m.inverse()` and a stored `pivot` mapped
  by `m` (`pivot = m * pivot`), so every frame already animated looks exactly
  the same. `normalise_poses` callers keep their behaviour (they line up
  freshly-made sets); make `normalise_poses` call the shared core.
- Run `line_up_set` whenever a set gains a member: Properties ▸ Include…, the
  agent's `include_in_set`, Duplicate Symbol (no-op: same artwork), Add Pose.
- A command **Modify ▸ Symbol ▸ Line Up Poses** (and in the instance's
  right-click ▸ Pose menu): lines up the set of the selected instance (or every
  set in the document with none selected), one undo step, status says how many
  poses moved.
- **Pivot kept on a switch**: `pick_pose` / `Scene::pick_from_set` — when the
  object has `pivot: None`, store the pivot it had before the switch
  (`pivot_local_of` of the shown pose) on the switched keyframe, so the
  transformation point does not jump. Placing a Cast character with poses sets
  `pivot` to the main pose's box centre (local), so all its poses share it.
- Tests: a hand-made set with a 6x pose 3000 units away is lined up (height
  ±0.5 %, feet within 0.5 unit) and **the stage pixels of every frame are
  unchanged** (render before/after, PSNR, not hashes — the renderer is not
  bit-stable); a pose inside another symbol is compensated too; Include… lines
  up; Undo restores; a switch keeps the pivot point on the stage; running it
  twice changes nothing.

### P3 — the user's Cast characters (data, after P2 passes)

- Back up `%APPDATA%/BuzzAnimate/assets/Cast` to
  `F:\BuzzAnimate-backups\2026-12-21-cast-before-lineup` (whole folder copy,
  verify file count and bytes).
- Line up every set in every Cast asset with `line_up_set`, save, and re-run
  the audit: every set within 1 % and 1 unit.
- **alaxmi6.buzz is not touched** (the user's film); the report offers Line Up
  Poses there (picture-keeping, so safe).

## Status

| Step | State | Notes |
|---|---|---|
| Audit | done (Opus) | numbers above |
| P1 drops | done (Sonnet) | `land_under` in editor.rs used by `place_symbol` and `place_asset_at` (measured with `resolved_bounds` + `layer_to_seen`, turned back with `seen_to_layer`, up to 3 passes). Tests in `tests/poses_lined_up_and_drops.rs`: a_dropped_symbol_lands_with_its_artwork_under_the_pointer (4 moved variants, zoomed), ..._inside_an_open_turned_symbol, a_dropped_asset_with_layer_parenting_lands_under_the_pointer (all 3 pass); editor test dropping_a_symbol_places_it_under_the_pointer updated to the artwork's middle |
| P2 sets lined up, pivot | done (Sonnet), Include… UI route untested | Core moved to `buzz-scene/src/lineup.rs` (`line_up_set`, `line_up_all_sets`, `normalise_poses`, `pose_box`; `cast_combine` re-exports). Run on Properties Include…, agent include_in_set, Duplicate Symbol; command `LineUpPoses` (Modify ▸ Symbol, instance right-click). `pick_from_set` stores the pivot; cast placement stores the main pose's pivot. Tests: line_up_set_lines_up_and_keeps_every_frame_looking_the_same (GPU, PSNR > 40, nested symbol, idempotent), the_line_up_poses_command_is_one_undo_step_and_runs_once, a_pose_switch_keeps_the_transformation_point. Suites: scene 724, ui 446, app lib 1394, draw tests 8+11 pass |
| P3 Cast assets | done 2026-12-21 (Opus) | Backup F:\BuzzAnimate-backups\2026-12-21-cast-before-lineup (11 files, 30,961,499 bytes, verified). Lined up: Character.buzz (Deepak, 6 poses, x0.16-x1.02), Character 2.buzz (alaxmi, 3 poses, x1.01-x1.04); the other 6 already were. Re-audit: all 8 sets 0 % size, 0.0 feet. alaxmi6.buzz untouched — Modify > Symbol > Line Up Poses does it there, picture kept |
| Review (Opus) | done | Added to the tests: a classic tween between a held key and a turned key (frames 3/5/7 mid-tween PSNR > 40, real GPU, not skipped); a dropped layer-parented asset arrives in one piece (arm 100 across from the body, level). 6/6 |
| Full tests, build, install | done 13:17: 5,069 pass; 4 fail only under load (part_masks, 3 timing), all pass alone; installed and reopened |
