# New angle of any picture, in Generate Image

User, 2026-12-13: "I have a workflow in BuzzAnimate's workflows folder,
multiple_scene_…; use it and add it in the image generation. This creates a
different angle for any image. Make changes to generate different angles; the
angles can be selected from a dropdown and the input and output size can be
set."

## What is there

- **The workflow:** `workflows/multiple_scene_angles-v1.0.json`, in ComfyUI UI
  format with subgraphs, saved 2026-12-13 20:20.
  - **Models:** Qwen Image Edit 2509 fp8 (`qwen_image_edit_2509_fp8_e4m3fn`),
    the `qwen_image_vae` VAE and the `qwen_2.5_vl_7b_fp8_scaled` CLIP. Two
    LoRAs at 1: `Qwen-Edit-2509-Multiple-angles` and
    `Qwen-Image-Edit-2509-Lightning-4steps-V1.0-bf16`.
  - **Eight angle prompts,** in `PrimitiveStringMultiline` nodes titled
    "Prompt …":
    - "Turn the camera to a close-up."
    - "Turn the camera to a wide-angle lens."
    - "Turn the camera to an aerial view."
    - "Turn the camera to a low-angle view."
    - "Rotate the camera 45 degrees to the left." and "… to the right."
    - "Rotate the camera 90 degrees to the left." and "… to the right."
  - **Each "Generate …" subgraph:** ImageScaleToTotalPixels (nearest-exact,
    1 MP), ModelSamplingAuraFlow 3, CFGNorm 1, TextEncodeQwenImageEditPlus
    (prompt; the negative is empty), VAEEncode, KSampler (4 steps, cfg 1,
    euler/simple), VAEDecode.
  - **Top level:** a RealESRGAN_x4plus upscale, then ImageScaleBy 0.5
    (2× out), and saving.
- **Already in the code:**
  - `comfy_profile::qwen_angle_graph(image, prompt, seed, prefix)` is that
    same graph, built in code from those settings.
  - The producer (`produce.rs`), copilot and backdrops use it through
    `backdrop::generate_angle`, which uploads, queues, waits and saves.
  - `angle_prompt()` maps shot cameras to four of the prompts.
- **AI ▸ Generate Image…** (`generate_image.rs` over `prompt_image.rs`) is
  prompt → picture only. It has no picture-in, angle or size-in/out.

## Steps

### G1 — The graph takes sizes and the workflow's own models (comfy_profile.rs)

1. `pub struct QwenAngleModels { unet, vae, clip, loras: Vec<(String, f32)> }`
   with `Default` = the constants in use now, Lightning then angles.
2. `pub struct AngleChoice { label: String, prompt: String }`.
   `pub fn angle_choices(workflow: Option<&Value>) -> Vec<AngleChoice>`
   returns the eight, in this order, with these labels:
   - Close-up, Wide angle, Aerial view, Low angle, 45° left, 45° right,
     90° left, 90° right.
   - The prompt text is read from the workflow's `PrimitiveStringMultiline`
     nodes, matched by what the text says (close-up / wide-angle / aerial /
     low-angle / 45 … left / right, 90 … left / right), trimmed.
   - A known label missing from the file keeps today's text, so the eight
     always come back.
   - A prompt node in the file that matches none of them is added after the
     eight, labelled by its title without "Prompt ".
3. `pub fn qwen_models_from_workflow(workflow: &Value) -> QwenAngleModels`:
   - read UNETLoader, VAELoader, CLIPLoader and every LoraLoaderModelOnly
     (name, strength) from the nodes **and** from
     `definitions.subgraphs[*].nodes`;
   - default anything missing.
4. `pub fn qwen_angle_graph_sized(models, image, prompt, seed, prefix, input: Option<(u32, u32)>, output: Option<(u32, u32)>, upscaler: Option<&str>) -> Value`:
   - **`input`:**
     - `None` means ImageScaleToTotalPixels 1 MP, as now.
     - `Some((w, h))` means `ImageScale { upscale_method: "lanczos", width, height, crop: "center" }`,
       with w and h rounded to multiples of 16, minimum 256.
   - **`output`:**
     - `None`, or the same as the input, adds nothing.
     - Larger, with `upscaler: Some(model)`: `UpscaleModelLoader(model)`,
       then `ImageUpscaleWithModel`, then `ImageScale` lanczos to the exact
       size with crop "center".
     - Otherwise: `ImageScale` lanczos to it, crop "center".
   - SaveImage reads the last image.
   - `qwen_angle_graph` becomes `qwen_angle_graph_sized(&Default::default(), …, None, None, None)`.
     It must produce the same graph as before, so the producer and backdrops
     are unchanged. The existing test at comfy_profile.rs:796 must still pass.

### G2 — The job (new `crates/buzz-app/src/angle_image.rs`)

1. **The request:**
   `pub struct AngleRequest { picture: PathBuf, workflow: Option<PathBuf>, angles: Vec<AngleChoice>, input: Option<(u32, u32)>, output: Option<(u32, u32)>, seed: u64, url: String, start_comfy: bool }`.
2. **`pub fn generate(req, out_dir, progress) -> Result<(Vec<Generated>, Vec<String>), String>`:**
   - Connect with `prompt_image::connect`.
   - Read the workflow, if any, for its models.
   - Check `comfy_profile::missing_models` against `/object_info` for the
     first graph, and fail naming the files.
   - Upload the picture once (`buzzanimate-angle-src-<short_hash>.<ext>`).
   - The upscaler is `RealESRGAN_x4plus.safetensors` when ComfyUI lists it in
     `UpscaleModelLoader`'s choices, else `None`, noted as "plain resize".
   - Then, for each angle in turn:
     - build the graph and queue it;
     - wait with `GENERATE_TIMEOUT`, reporting
       "Angle k of n: <label> — <stage>" through the same live-progress
       reading `prompt_image::generate` uses. Factor that watch/queue/wait
       block into a shared helper rather than copying it.
     - fetch the result and save it to the out dir as
       `<picture stem>_<label slug>_<seed5>.png`, never over an existing file
       (the `_2` rule).
3. Same seed for every angle of one run.

### G3 — The window (generate_image.rs)

1. **A mode at the top:** `[From a prompt] [New angle of a picture]`
   (selectable labels). Remembered in `Settings` as `mode`.
2. **New angle mode** shows instead of workflow, prompts and LoRAs:
   - **Angle workflow:** a path box and Browse… (a new
     `Action::BrowseAngleWorkflow`, `Pick::AngleWorkflow` in app.rs).
     Default: the first `multiple_scene_angles*.json` found in `workflows/`
     beside the running exe's repo (walk up from `current_exe()` to a folder
     holding `workflows/`), else the current directory's `workflows/`. A note
     line names the models it loads; if none is found, "Built-in settings
     (Qwen Image Edit 2509 + Multiple-angles LoRA)".
   - **Picture:** a path box, Browse… (`Action::BrowseAnglePicture`, images:
     png/jpg/jpeg/webp), and **Use selected** (enabled when a bitmap
     instance is selected on the stage, or a bitmap is selected in the
     Library). It writes that image's bytes to
     `<output_dir>/angle_sources/<name>.png` and fills the box. A small
     thumbnail of the picture, with its pixel size.
   - **Angle:** a ComboBox of the `angle_choices`, then **All angles** and
     **Custom…**. Custom shows a one-line prompt box.
   - **Input size:** a checkbox "Auto (the workflow's 1 MP)", on by default.
     Off, it shows W × H DragValues (256..=4096, step 16) and a **From
     picture** button: the picture's aspect at about 1 MP, multiples of 16.
   - **Output size:** a checkbox "Same as input", on by default. Off, it shows
     W × H DragValues (64..=8192) and a **×2** button (twice the input size,
     or the picture's own when Auto). A weak note when the output is larger:
     "upscaled with RealESRGAN ×4, then resized".
   - Seed / New seed each time, ComfyUI URL, Start ComfyUI, and
     Put it in (Library / Stage, full size) are shared with the prompt mode.
3. **Generate** runs `angle_image::generate` on the job thread. Progress,
   Cancel and the memory choices work as in the prompt mode.
4. **Finish:**
   - every picture goes into the Library, named by its file stem;
   - with Stage, the first is placed as now. With several, the rest stay in
     the Library, and the status says "N angles added to the Library; the
     first placed on the stage";
   - the preview shows the first.
5. Everything new is saved in `generate_image.json` (`#[serde(default)]`).

### G4 — Docs

In the user doc that covers AI ▸ Generate Image (find it with
`rg -l "Generate Image" docs`), add a short "New angle of a picture" section:
- what each control does;
- the models it needs;
- that it uses `workflows/multiple_scene_angles-v1.0.json`.

Write **no new tests**.

### GV — Verify (Opus)

- The dropdown lists the eight from the user's file.
- `qwen_angle_graph` is unchanged: the same JSON as before for the
  producer's call.
- The graph for input 1024×576 and output 2048×1152 has
  ImageScale → … → RealESRGAN → ImageScale 2048×1152.
- If ComfyUI is running with the Qwen models: one real 45° left run on one of
  the user's pictures, checking the output size and that the place is the same
  one, looked at by eye.
- Headless: the window in angle mode draws its controls (App::new +
  build_ui).
- Workspace suite.

## Status

| Step | State | Notes |
|---|---|---|
| G1 graph with sizes + workflow models | done | qwen_angle_graph_sized, angle_choices, qwen_models_from_workflow; missing_models reads the COMBO shape too |
| G2 the job | done | angle_image.rs; watch/queue/wait factored into prompt_image::run_watched |
| G3 the window | done | mode switch, angle controls, All angles, Use selected, sizes; Pick::AngleWorkflow/AnglePicture in app.rs; builds clean |
| G4 docs | done | no doc covered Generate Image; new subsection at end of USER_GUIDE.md section 18 |
| GV verify | done | Throwaway checks (deleted). The dropdown reads all 8 prompts from the user's file. Models come from its subgraphs. `qwen_angle_graph` gives the same JSON as HEAD. Input 1024×576 → output 2048×1152 builds ImageScale → … → VAEDecode → RealESRGAN → ImageScale 2048×1152 lanczos. The window, headless with a scratch config dir, draws every control, finds the workflow by itself, and the dropdown has 8 + All + Custom. **Real run** on the user's ComfyUI (8188): 45° left of pandit/pics/ComfyUI_0001.jpeg, 2048×1152 in 44 s with model load; the same house, trees and lamp, the camera turned left (looked at). app lib 1312 + 1 flaky (ports). |
