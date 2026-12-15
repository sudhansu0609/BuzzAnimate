# Infinite camera zoom — plan

User, 2026-12-15: "as of now the camera can only zoom to 800 percent, I want
infinite zoom with camera as well."

## What limits it today

The **view** zoom is already unbounded (`buzz-geom/src/camera.rs`,
`zoom_is_not_clamped_at_animates_ceiling`). The **document camera** is held to
10 %–800 % only by the controls that write its key:

| Where | Limit |
|---|---|
| `crates/buzz-ui/src/camera_panel.rs:90` Camera panel slider | `0.1..=8.0` |
| `crates/buzz-ui/src/camera_panel.rs:335,356` on-stage strip −/+ | `.clamp(0.1, 8.0)` |
| `crates/buzz-ui/src/camera_panel.rs:345` on-stage strip % field | `.range(10.0..=800.0)` |
| `crates/buzz-app/src/agent/props.rs:72,844` AI `camera.zoom` | `0.1..8` |
| `crates/buzz-scene/src/camera_track.rs:172-183` named moves (Push In…) | `.clamp(0.01, 1000.0)` |
| `crates/buzz-app/src/editor.rs:16875` `zoom_camera` (no callers) | `.clamp(0.01, 1000.0)` |

Zoom between keys already interpolates geometrically (`lerp_zoom`), so a
1 → 1e6 move reads as a steady push, not a jump.

## Measured: the renderer needs no change

Probe `crates/buzz-export/examples/zz_camera_deep_zoom.rs` renders the same
circle two ways: (A) camera keyed at zoom Z, (B) camera off with an export
region shrunk by Z, which is the view-zoom path built for unbounded zoom.
Filled artwork only:

| Z | PSNR A vs B |
|---|---|
| 1, 8, 1e2, 1e4, 1e6 | ∞ (pixel-identical) |
| 1e8 | 94.6 dB, clean picture |

Strokes are different on purpose: camera zoom never widens the pen (S13a in
`buzz-render/src/document.rs`). That is existing behaviour, out of scope here.

## Change

**Z1 — one rule in `buzz-scene`.** In `camera_track.rs` next to `MAX_TILT`:
`pub const MIN_CAMERA_ZOOM: f64 = 1e-6;` (0.0001 %, a floor so the maths
never meets zero) and no ceiling. `pub fn camera_zoom(z: f64) -> Option<f64>`
returns `None` for NaN / ≤ 0 / infinite, else `Some(z.clamp(MIN_CAMERA_ZOOM, f64::MAX))`.
Re-export both from `lib.rs`. `CameraKey::clamped()` also brings zoom into
range (an unusable zoom becomes 1.0). Named moves and `zoom_camera` use it
instead of `clamp(0.01, 1000.0)`.

**Z2 — the controls.** One shared helper in `camera_panel.rs`,
`zoom_control(ui, &mut zoom) -> bool`: `−` button (÷1.1), a percent
`DragValue` with drag speed proportional to the value (1 % of it per pixel,
so a drag feels the same at 50 % and at 5,000,000 %), no upper range, and `+`
(×1.1). Every write goes through `camera_zoom`. The % text shows whole numbers
at 10 % and over, and up to 4 significant digits below that (so 0.05 % does
not read "0 %"). Both the Camera panel (in place of the 0.1–8 slider) and the
on-stage strip use it. The `Edited` guard stays.

**Z3 — AI.** `props.rs` zoom: bounds `MIN_CAMERA_ZOOM..f64::MAX`, help
text "number > 0 (1 = 100 %), no upper limit, at the playhead".

## Verify

- `cargo test -p buzz-scene camera`, `cargo test -p buzz-ui`, `cargo test -p buzz-app agent`.
- Re-run the probe; still ∞ up to 1e6.
- Headless: the strip's `+` from 8.0 goes past 8.0.

## Status

| Step | State |
|---|---|
| Measure renderer at deep camera zoom | done (table above) |
| Z1 scene rule | done |
| Z2 controls | done |
| Z3 AI | done |
| Verify | done: buzz-scene + buzz-ui suites green (721 + 445 passed), agent::props 17 passed, probe still ∞ to 1e6 / 94.6 dB at 1e8. The `+` past 800 % checked by reading the code (no ceiling left), not by a clicked test. |

---

# Round 2 — lines grow with camera zoom (toggle)

User, 2026-12-15: make camera zoom thicken lines the way Animate does, and keep
a toggle.

## Today

A live stroke is `width × stroke_placement_scale(doc) × ctx.stroke_scale`
(`buzz-render/src/document.rs` ~8891). The layer's projection (camera zoom,
layer depth, edit-in-place `place`) moves the path only; `ctx.stroke_scale`
starts at `stroke_placement_scale(options.place)` (~4811). A stamped symbol
child gets `stroke_scale / ps` (~7757) because the stamp's transform carries
`ps`. So making the pen follow the lens is one change at the layer level:
`stroke_scale = ps` (the projection's own scale), and the stamp maths stays
right on its own (`ps / ps = 1` in the child, stamp scales by `ps`).

## Change

**L1 — the setting.** `CameraTrack.lines_follow_zoom: bool` (camera_track.rs,
struct ~329, `Default` false). Saved in `buzz-doc/src/serial.rs` `CameraDto`
as `#[serde(default, skip_serializing_if = "is_false")]`, written in the
to-DTO (~3168) and read in the from-DTO (~3428); counts towards the camera's
`has_content`. Old files read false → they render exactly as before.

**L2 — the renderer** (`document.rs`).
- `DrawCtx` gains `lens_pen: f64`: the factor the lens adds to the pen, 1.0
  when the setting is off.
- At ~4811: `place_pen = stroke_placement_scale(options.place)`. If
  `scene.camera().lines_follow_zoom`: `ps = projection_scale(&projection, at)`
  (`at` = camera centre at `time`, else the stage centre); `lens_pen = ps /
  place_pen` if finite and > 0, else 1.0. `stroke_scale = place_pen × lens_pen`.
- Stamped child ctx (~8037): `lens_pen: 1.0`.
- Blurred-stroke outline (~8663) already scales with the lens through its
  geometry, so divide that width by `ctx.lens_pen` to avoid a double scale.
- Hairlines stay one pixel.
- The P2 layer cache (`BUZZ_LAYER_CACHE`, off by default) encodes pre-camera,
  so its child has `lens_pen` 1 and the append scales the pen: right when the
  setting is on. Its existing mismatch when off is unchanged and out of scope.

**L3 — the toggle.** `CameraResponse.set_lines_follow_zoom: Option<bool>`. A
checkbox "Lines grow with zoom" in `camera_panel` (beside Camera depth) and in
`camera_hud` (after the zoom control). Hover: "On: camera zoom and layer depth
thicken and thin outlines, as Animate draws them. Off: outlines keep their
width however far the camera pushes in." The one app handler, `apply_camera`
(`app.rs` ~9149, beside its `set_focal_distance` at ~9167), applies it in a
`doc.edit("Lines Grow With Zoom", …)`. AI: `("camera", "lines_follow_zoom",
"bool", "Camera")` in `props.rs`, handled like `locked`.

## Verify

- Probe with strokes in the comparison (`PROBE_STROKE`) and the setting on:
  camera vs view should match as the fills do. Off: unchanged from round 1.
- A stroked symbol instance on: stamped vs live identical.
- `cargo test -p buzz-scene -p buzz-ui -p buzz-doc`, `cargo test -p buzz-render`,
  `cargo test -p buzz-export`, `cargo test -p buzz-app --lib agent::props`.

## Status (round 2)

| Step | State |
|---|---|
| L1 setting + save/load | done |
| L2 renderer | done |
| L3 toggle (panel, strip, AI) | done |
| Verify | done: probe off = unchanged (∞ to 1e6); on, with strokes and a stroked symbol in the comparison, camera matches view ∞ to 1e6, 91 dB at 1e8; symbol stamps engaged (stamps 2→8) with identical pixels. Suites: buzz-scene/doc/ui/render/export, agent::props, buzz-app camera (30) all pass. |
