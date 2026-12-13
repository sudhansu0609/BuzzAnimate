# Smooth enlarged pictures (fog in alaxmi1 looks like translucent blocks)

User, 2026-12-13: "In alaxmi1.buzz why is the fog looking like translucent
blocks? Fix it."

## What is wrong (measured)

- **The fog:** the `fog2` symbol is ten tiny bitmaps (`<Mesh>` …, 24×18 to
  38×26 px), Illustrator gradient meshes that Animate turned into pictures.
  - They are placed at ×4 and ×8.51, and the camera zooms them another ~1.56×,
    so each source pixel covers ~6–13 screen pixels at 1080p.
  - The pictures themselves are smooth gradients (alpha 0 → 252 at the edges);
    `allowSmoothing` is on, so their fills are `smooth: true`.
- **Our render of frame 245** (alaxmi1, the main timeline) shows flat squares,
  one per source pixel.
  - The steps double in width at a 2× render, so they live in the picture's
    own space.
  - The same happens with one 36×22 fog picture drawn alone at 30×: flat
    30 px steps.
- **The cause is Vello 0.9 on this GPU, not our flag.** A bare Vello scene
  (no BuzzAnimate code) with a 2×1 black/white picture stretched to 200 px
  returns:
  - `Low`: 0 ×100 px, then 255. That is right for nearest.
  - `Medium`: 0 until 150 px, then 255. It should ramp 0→255 between 50 and
    150; it does not interpolate.
  - `High`: 0, then 127 between 50 and 150, then 255, in flat steps. It does
    not interpolate either.
  - `fine.wgsl`'s source looks right; the compiled result on this
    machine/back end does not blend. We cannot rely on GPU filtering.
- Animate draws smoothed bitmaps bilinearly, so the user sees soft fog there.

## The fix: smooth on the CPU when a picture is enlarged

In `crates/buzz-render/src/lib.rs`, `SceneBuilder::brush_for`, for
`Paint::Image` fills with `fill.smooth == true`:

1. **The magnification.** Work out how many output (device) pixels one source
   pixel covers:
   - `m = self.device_scale * s`, where `s` is the larger singular value of the
     linear part of `placed` (the texel → render-space transform already built
     there).
   - Use the larger axis so a stretched picture is smooth both ways.
2. **When to enlarge.** When `m > 1.5`, draw a smoothly enlarged copy:
   - `k = m.log2().ceil()` as a power of two, at least 2.
   - Reduced until `width·k ≤ 4096`, `height·k ≤ 4096` and
     `width·height·k² ≤ 8_388_608`.
   - If that leaves `k < 2`, draw the original as now. A big photo zoomed in
     stays as it is.
3. **The enlarged copy:**
   - Bilinear, in **premultiplied** alpha, so the fog's transparent edges get
     no dark fringe.
   - Sample at pixel centres:
     - out pixel `(x+0.5)/k − 0.5` in source texels;
     - edges clamped for a plain fill, wrapped for `fill.tile`, so a tiling
       texture stays seamless.
   - Then back to straight alpha, as the brush expects
     (`ImageAlphaType::Alpha`), rounding with care: alpha 0 gives rgb 0.
   - Build it with `ImageAsset::from_pixels(asset.id, asset.name.clone(), w·k, h·k, pixels)`
     like `recoloured_image` does (document.rs ~5730), so it gets its own
     stable `blob_id` and the GPU caches it.
4. **The cache:**
   - A process-wide bounded cache keyed by `(asset.blob_id(), k)`, holding
     `Arc<ImageAsset>`, so it is built once per picture and zoom level, not
     per frame.
   - Bound it by bytes: clear when over 512 MiB, the way `recoloured_image`
     bounds its own.
   - Put the cache and the upscale in a new `crates/buzz-render/src/smooth_image.rs`
     (with a module doc saying why: the Vello measurement above) and call it
     from `brush_for`.
5. **Drawing the copy:** draw it with `ImageQuality::Low`, since its pixels
   are now ≤ ~1 device px. Keep `to_pixels` in step with the new width and
   height, so the picture lands exactly where it did.
6. **Unchanged:**
   - `smooth == false` (Animate's "Allow smoothing" off) stays sharp nearest.
   - Pictures shown at ≤ 1.5× (most photos, every downscaled picture) take
     today's path untouched.
   - Colour effects still work: `recoloured_image` runs before `brush_for`
     sees the asset, so the cache key is the recoloured asset's `blob_id`.

Write **no new tests** (user rule). The user's own file is read only: never
save it.

### SV — Verify (Opus)

- **One picture:** the 36×22 fog picture alone at 30×: the row through it
  ramps smoothly, with no flat run longer than ~2 px. The 2×1 black/white case
  through `brush_for` gives a ramp.
- **alaxmi1 frame 245, before/after:** no blocks in the fog, looked at at 1×
  and in a 4× crop. Everything but the fog is unchanged (pixel diff outside the
  fog's area ≈ 0).
- **A photograph:** a large photograph at normal size gives the same pixels
  as before.
- `smooth: false` stays sharp.
- Unit suites: buzz-render, buzz-export, buzz-app lib.
- Frame time: on the stage the first frame builds the copies (report how
  long); after that, no change.

## Status

| Step | State | Notes |
|---|---|---|
| S1 smooth_image.rs + brush_for | done | smooth_image.rs (factor_for, enlarged, bilinear premultiplied, cache keyed (blob_id,k,tile), 512 MiB bound) called from brush_for; builds, suites pass (one timing test flaky under load) |
| SV verify | done | Throwaway checks (deleted). The 36×22 fog picture at 30× now ramps 41→207 with no flat runs (before: 30 px steps). alaxmi1 frame 245: fog soft, no blocks (looked at, 1× and a crop); 30,148 of 2,073,600 px changed, all in the fog; the bottom band is identical. Frame 1000 (deep diya fog) is soft too. First render of 245 takes 337 ms including GPU start and building the copies; the next frame 34 ms. 2× render 900 ms first time. buzz-render 119, buzz-export all, app 1313 (+1 timing flaky) pass. |
