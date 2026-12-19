# The Shadow row's shadows follow the lamp

User, 2026-12-17: "the shadow on the shadow layer is blurred; it shall look the
same as the lamp layer's shadow and have the same movements."

## Found (copy of alaxmi6.buzz saved 2026-12-17 21:25, frame 460, renders in scratchpad/lampshadow)

- The film has one light, "Lamp" (kind Lamp, shadows on, fall Ground,
  strength ≈0.43, shadow_length 0.2), and the Shadow row is on. The row
  has keys at 460, 1293 and 1441 for ObjectId 3655.
- **Two shadows per character.**
  - The lamp draws its own: hard edge, radiating from the lamp, length from
    the lamp's distance, so it swings and stretches as the character moves.
  - The row draws a second one on top: `ObjectShadow` with softness 4
    (blurred), a fixed `angle`/`length`, and darkness 0.45.
  - `shadow_layer_takes_over` only silences the light's shadow when
    `rig.characters_only` (the built-in sun). With a real lamp both draw.

## Rule

1. **Follows the light** (new `ObjectShadow.follow_light`, default **true**).
   When the frame's real light throws a shadow, an object's row shadow takes
   from it:
   - the geometry: `buzz_light::shadow_throw(key, scene.shadow_height(shadow_depth, key))`,
     then `.at(caster box)`, so the lamp radiates and its fall (Ground/Wall)
     is the light's;
   - the light's `shadow_strength` as darkness;
   - a hard edge, unless the object's own softness says otherwise.

   A real light is one that is not the built-in character sun
   (`!rig.characters_only`), with `lit` as the lamp's own pass has it.

   The object's own settings still apply on top:
   - **on/off**;
   - **offset/scale/skew** about the feet, composed after the light's throw
     (identity by default, so the default is exactly the lamp's);
   - **softness**;
   - **colour**;
   - **darkness**, as a multiplier `light_strength` (new field, default 1.0,
     so 1.0 = as dark as the lamp's).

   With no real light throwing one, or `follow_light` off, the existing
   `angle`/`length`/`surface`/`darkness` are used, as now.
2. **One shadow per object.** Wherever the row takes a caster over
   (`shadow_layer_takes_over`: an entry on or off, or a default caster), the
   light's own shadow for that layer or rig steps aside **for any rig, not
   only `characters_only`**. An entry switched off therefore means no shadow
   at all for that object.
3. **Sharp by default.** `ObjectShadow::default().softness` = 0.0.
   Migration: an entry loaded from a file written before `follow_light`
   existed (the field absent) gets `follow_light = true`, and its softness is
   set to 0 if it is exactly 4.0, the old untouched default. Always write
   `follow_light` explicitly so "absent" means an old file.

## Steps

| Step | What | Status |
|---|---|---|
| L1 | Scene + file: `follow_light`, `light_strength`, softness default 0, lerp (follow held from self, strength mixed), DTO with migration | built |
| L2 | Render: the row shadow follows the light (geometry, strength, adjust after); the light's own shadow steps aside wherever the row takes over, any rig | built |
| L3 | Panel: "Follows the light" checkbox. When it is on and a light throws: Direction/Length/Falls on disabled with "from <light name>", and the Darkness slider is "× <light name>" (0–2) on `light_strength`. Otherwise as now. `ShadowEntry`/`shadow_panel` take the light's name (`Option<String>`); app.rs passes it | built |
| LV | Opus: render alaxmi6 copy frames 20/460, row-only ≈ lamp-only (PSNR), saved = one shadow, timing, suites | done: alaxmi6 copy saved 2026-12-17, frames 20/300/460. PSNR vs Shadow row off (lamp only): saved 87.8/96.7/73.5 and fresh defaults the same, against the floor 88.0/inf/73.7, so one shadow, the lamp's shape and edge. Row entries off → the character's and idol's shadows gone (the lamp does not step back in); ×2 → same shape, darker. Saved entries migrated (follow_light true, softness 0). Frame 0.01–0.04 s. Suites: scene/doc/ui/light 1525, render 119 (Opus rerun clean), app 1313, 0 fail |

## Not doing

- No new tests; existing ones are updated where the rule changes them.
- The lamp's pass and the light rig are not otherwise changed.
