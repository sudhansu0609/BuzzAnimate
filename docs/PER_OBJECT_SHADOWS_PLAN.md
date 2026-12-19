# Every object's own shadow: on by default, ground or wall

User, 2026-12-16: "in buzzanimate can we control each objects or characters
shadow separately? make it happen. like position on off darkness wall or ground
etc" — then: "all objects will have shadow on by default."

## What is there already

The Shadow row (`crates/buzz-scene/src/shadow_layer.rs`) and Properties ▸
Object Shadows (`crates/buzz-ui/src/shadow_panel.rs`, wired in
`crates/buzz-app/src/app.rs` `fn shadow_panel`) already give each object its
own shadow, keyed on the row: on/off, direction, length, offset, scale, skew,
softness, darkness, colour. Missing:

1. **Ground or wall.** `ObjectShadow` always lies on the ground
   (`throw()` → `ShadowThrow::Ground`).
2. **On by default.** An object with no entry in the Shadow state draws no
   Shadow-layer shadow; only characters get the built-in grey one, and only
   when nothing lights the picture. The panel lists such objects as off.
   `ShadowLayer::draws()` also needs at least one key.

## The rule this plan sets

- While the Shadow layer is on (`enabled && !hidden`, keys or not), **every
  object on the stage casts the default shadow unless an entry says otherwise**.
  An entry (on or off) wins, as now. `ObjectShadow::default()` gives the numbers.
- **Not by default:** objects on a layer with **Cast shadow** off
  (`layer.casts_shadow == false`, the set-piece switch), mask and guide layers,
  audio guides, and **backgrounds**. A layer counts as background when its name,
  split into alphanumeric words and lower-cased, has a word `bg`, `background`,
  `backdrop`, `plate` or `sky`, or starts with `bg`. An object also counts as
  background when its drawn bounds cover at least 90 % of the stage's width
  **and** 70 % of its height. These objects can still be switched on by hand
  (an explicit entry).
- The built-in grey character shadow steps aside for every caster the Shadow
  layer draws a shadow for, or has an off entry for. While the layer is on,
  that is every eligible character, so a character never throws two shadows.
- **New documents start with the Shadow layer on.** Old files load as saved:
  a film whose Shadow row was never added does not change its look. Do NOT
  change `ShadowLayer::default()` (`enabled: false`), because loading uses it.
  Set `enabled = true` where File ▸ New builds a scene.
- **Wall:** `ObjectShadow.surface: buzz_light::ShadowFall` (`Ground` default,
  `Wall`). The silhouette stays upright and is moved along `angle` by
  `length × caster height`. Offset, scale and skew then apply about the feet,
  exactly as for ground. It is drawn where the ground shadow is drawn (just
  under its object). Known limit: a wall shadow over an object drawn below its
  caster covers that object.

## Steps

| Step | What | Status |
|---|---|---|
| D1 | `surface` field, `affine_at`, file format | built |
| D2 | Default-on in the renderer + grey step-aside | built |
| D3 | Editor: panel shows default-on, F7 offs everything, new docs on | built |
| D4 | Panel: Ground/Wall picker | built |
| S1 | Soft edge without booleans (it was 3–7 s per object per frame) | built |
| V | Opus verification | done (below); buzz-app lib 1313 pass / 0 fail after 3 tests updated to the new defaults and layout |

### D1 — `surface` (buzz-scene, buzz-doc)

- `ObjectShadow { surface: buzz_light::ShadowFall, .. }`, default `Ground`.
  `lerp` holds `surface` from `self`, as `on` does. `from_light` sets `Ground`.
- `pub fn affine_at(&self, caster: buzz_geom::Rect) -> Affine`:
  - Ground: `self.throw().at(caster)` (unchanged).
  - Wall: `feet * adjustment.affine() * feet.inverse() * translate(dir * length.max(0) * caster.height())`,
    where `feet` is `translate(((x0+x1)/2, y1))`, `dir = (cos angle, sin angle)`,
    and `adjustment` is the one `throw()` builds. Reuse it, don't duplicate it.
- `crates/buzz-doc/src/serial.rs` `ObjectShadowDto`: add
  `#[serde(default, skip_serializing_if = ...is ground...)] surface: buzz_light::ShadowFall`.
  Old files read as Ground; Ground is not written.
- Fix every `ObjectShadow { .. }` literal that no longer compiles.

### D2 — Renderer (`crates/buzz-render/src/document.rs`)

- New `pub fn casts_shadow_by_default(scene: &Scene, layer: &buzz_scene::Layer, object: &Object, frame: u32) -> bool`
  holds the rule above. Export it from the crate root next to `is_character_layer`.
  Measure an object's bounds with the same memoised resolved bounds the renderer
  already uses (`Scene::resolved_bounds` / `caster_bounds`), not the placeholder
  `object.bounds`. Compare against `scene.stage()` width/height.
- `ShadowLayer::draws()` (buzz-scene): `enabled && !hidden` (drop the keys test).
- `draw_layer`, "The Shadow layer's own shadows" block (around line 5014):
  stop skipping when `state.is_empty()`. For `ShadowRole::Own`, each object's
  settings are `state.get(id)`, else `ObjectShadow::default()` when
  `casts_shadow_by_default`. `draw_rig_object_shadow`: when no part (nor the
  cast-folder fallback) has an entry, use the default if the rig's root layer
  passes the rule (`casts_shadow`, not background). Bounds: the rig box.
- `draw_object_shadow`: use `settings.affine_at(caster)` instead of
  `settings.throw().at(caster)`.
- `shadow_layer_takes_over`: also true when the caster would get a default
  shadow (Own: any object of the layer passes `casts_shadow_by_default`; Rig: the
  root passes the rule).
- Keep the per-pass cost down: work out `shadow_state_at(frame)` once per layer
  as now, and the default test only for objects with no entry.

### D3 — Editor (`crates/buzz-app/src/editor.rs`, `app.rs`)

- `ShadowEntry` gets `default_on: bool`, set from
  `buzz_render::casts_shadow_by_default`. The panel shows a missing shadow as
  `ObjectShadow { on: entry.default_on, ..default }`. "All on" and "All off"
  write entries as now.
- Insert Blank Keyframe (F7) writes off entries for every object shown, every
  character, **and every object that would cast by default** at that frame.
  "No shadows from here" must still mean none.
- Insert Keyframe (F6) and `toggle_shadow_layer` keep keying "as shown". The
  "no shadow on → seed every character" path now applies only when no object
  on stage is on, counting the default-on ones. Update the status texts to match.
- File ▸ New: the new scene's Shadow layer has `enabled = true`.

### D4 — Panel (`crates/buzz-ui/src/shadow_panel.rs`)

- First row of `shadow_controls`: **Falls on** with two selectable buttons,
  Ground / Wall. Hover text: "Ground: laid on the floor from the feet. Wall:
  upright, moved along Direction by Length × height."
- Update the existing unit test `missing_shadow_reads_as_off_with_default_numbers`
  to the new rule. Write no other new tests (user, 2026-10-11).

## Verification (Opus)

- `cargo test -p buzz-scene -p buzz-ui -p buzz-doc -p buzz-render` green
  (passing tests reported as passing; any failure quoted).
- Headless render of a copy of a real film with the Shadow layer on: every
  prop and character has a shadow, backgrounds do not, one shadow per
  character, Wall puts the upright silhouette beside the figure. Frame time
  before and after reported.

### S1 — A soft edge that costs nothing (found in verification)

Measured on a copy of alaxmi6, frame 20, 960×540: the frame alone takes
0.02 s. Each object's shadow at the default softness (4) adds **3–7 s**
(DeepakFront 3.0 s, palmTree2 4.5 s, Layer_13 6.9 s); at softness 0 it adds
under 0.01 s. The cost is `draw_object_shadow`: `outline_stroke` on every
line, then `buzz_fx::blur_ops`, which runs a boolean offset (`expand_fill`) per
band on the whole silhouette, rebuilt and never cached. With every object on
by default, this made the Shadow layer unusable.

Change `draw_object_shadow` (`crates/buzz-render/src/document.rs`):

- Gather the silhouette as now (`Caster` fills, strokes, hairlines). Drop
  `outline_stroke` and `blur_ops`.
- Hard edge (`radius <= 0.25`): inside the darkness alpha group, draw the
  gathered caster opaque **in the shadow's colour** (give `Caster::draw` a
  colour, or add a `draw_in(builder, colour, offset: Vec2)`).
- Soft edge: inside the darkness alpha group, draw K = 15 copies of the caster.
  Use offsets of 0, 6 evenly spaced at `radius/2`, and 8 evenly spaced at
  `radius`, in screen units (the silhouette is already projected). Draw each
  copy inside its own `push_alpha_group(area, w)`, opaque, so a copy's fills
  and lines union, then `pop_isolation`. Set `w = 1 − 0.005^(1/K)`, so where
  every copy covers, the core reaches about 99.5 %. Offsetting a copy
  translates its fills, its strokes and its hairlines. Use the transform
  variants `SceneBuilder` already has (`stroke_transformed`, or a
  translated clone of the fill path).
- `area` grows by `radius` plus a little, as now.
- Nothing else changes. Light shadows and layer blur filters keep their own
  paths.

## Verification results (Opus, 2026-12-16)

Copy of alaxmi6, frames 20 and 300, 960×540. The Shadow layer was switched on
in memory.

- **Who casts.** The characters, the palm tree, the props and the small coins
  layer cast shadows. The full-stage plates `treeNew3Simplified` (2113×1180)
  and `fog2` (2053×1155) and both `mask` layers do not.
- **One shadow per character.** At frame 300, off shows the grey built-in
  shadow. On shows only the Shadow-layer one, below the hanging figure's feet.
- **Wall** (20°, 30 %): an upright silhouette on the brick wall, to the
  right of the figure.
- **Speed.** Before S1, the frame took 0.02 s off and 12.8 s on; each object
  added 3.0–6.9 s, nearly all of it blur. After S1, on takes 0.071 s, wall
  0.070 s and softness 40 0.074 s; frame 300 takes 0.020 s on.
- **Look.** S1's silhouette is a little fuller than the boolean one, which
  dropped thin parts. Softness 40 shows faint banding on the large rock; the
  default softness of 4 shows none.
- **Tests.** buzz-scene, buzz-ui, buzz-doc, buzz-light and the buzz-render lib
  all pass.
- **Not checked:** the Properties panel in the real app (headless only), and
  a document made with File ▸ New on screen. Also, the layer-stamp cache
  (`BUZZ_LAYER_CACHE`, off by default) does not key on shadow settings, so a
  stamped layer could show an old shadow while that cache is turned on.
