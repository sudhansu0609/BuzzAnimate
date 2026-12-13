//! **New angle of a picture**: one picture sent through his Qwen Image Edit
//! 2509 "Multiple angles" flow (`workflows/multiple_scene_angles-v1.0.json`)
//! for one angle, or all of them, at a chosen input and output size.
//!
//! The graph is [`comfy_profile::qwen_angle_graph_sized`], the one the producer
//! and the backdrops already use, with the models read from his workflow file.
//! The job is the window's ([`crate::generate_image`]) second mode.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::comfy_profile::{self, AngleChoice};
use crate::prompt_image::{self, Generated, Progress};

/// The 4x upscaler his flow uses after the edit.
const UPSCALER: &str = "RealESRGAN_x4plus.safetensors";

/// One run: a picture, the angles to make from it, and the sizes.
pub struct AngleRequest {
    pub picture: PathBuf,
    /// His workflow file, for its model names; `None` uses the built-in ones.
    pub workflow: Option<PathBuf>,
    pub angles: Vec<AngleChoice>,
    /// The size the picture is edited at; `None` is the flow's 1 MP.
    pub input: Option<(u32, u32)>,
    /// The size of each saved picture; `None` is as the model makes it.
    pub output: Option<(u32, u32)>,
    pub seed: u64,
    pub url: String,
    pub start_comfy: bool,
}

/// The file names ComfyUI lists for a combo input, in either of the shapes
/// `/object_info` uses (`[["a","b"], {}]` and `["COMBO", {"options": ["a","b"]}]`).
fn combo_choices<'a>(info: &'a Value, class: &str, input: &str) -> Vec<&'a str> {
    let spec = ["required", "optional"].iter().find_map(|g| info.get(class)?.get("input")?.get(*g)?.get(input));
    let list = spec.and_then(|s| s.get(0)).and_then(Value::as_array).or_else(|| spec?.get(1)?.get("options")?.as_array());
    list.map(|l| l.iter().filter_map(Value::as_str).collect()).unwrap_or_default()
}

/// A label as a file-name part: "45° left" -> "45-left".
fn slug(label: &str) -> String {
    let mut out = String::new();
    for c in label.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "angle".into() } else { out }
}

/// Make every requested angle in turn; the pictures are saved into `out_dir`.
/// The same seed is used for all of them. Returns the pictures and the notes
/// worth showing.
pub fn generate(req: &AngleRequest, out_dir: &Path, progress: Progress<'_>) -> Result<(Vec<Generated>, Vec<String>), String> {
    if req.angles.is_empty() {
        return Err("no angle chosen".into());
    }
    progress("Connecting to ComfyUI…", None);
    let client = prompt_image::connect(&req.url, req.start_comfy, progress)?;
    let models = match &req.workflow {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let v: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
            comfy_profile::qwen_models_from_workflow(&v)
        }
        None => comfy_profile::QwenAngleModels::default(),
    };
    let mut notes = Vec::new();
    let info = client.object_info()?;
    let upscaler = combo_choices(&info, "UpscaleModelLoader", "model_name")
        .into_iter()
        .find(|c| c.replace('\\', "/").eq_ignore_ascii_case(UPSCALER))
        .map(str::to_string);
    if upscaler.is_none() && req.output.is_some() {
        notes.push(format!("{UPSCALER} is not installed in ComfyUI, so a larger output is a plain resize"));
    }
    let bytes = std::fs::read(&req.picture).map_err(|e| format!("{}: {e}", req.picture.display()))?;
    let ext = req.picture.extension().and_then(|e| e.to_str()).unwrap_or("png").to_lowercase();
    let name = format!("buzzanimate-angle-src-{}.{ext}", comfy_profile::short_hash(&bytes));
    let graph_for = |uploaded: &str, angle: &AngleChoice| {
        comfy_profile::qwen_angle_graph_sized(
            &models,
            uploaded,
            &angle.prompt,
            req.seed,
            "buzzanimate-angle",
            req.input,
            req.output,
            upscaler.as_deref(),
        )
    };
    let missing = comfy_profile::missing_models(&info, &graph_for("x.png", &req.angles[0]));
    if !missing.is_empty() {
        return Err(format!("ComfyUI is missing model files: {}", missing.join("; ")));
    }
    progress("Sending the picture to ComfyUI…", None);
    let uploaded = client.upload_image(&name, &bytes)?;

    let stem = req.picture.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "picture".into());
    let n = req.angles.len();
    let mut made = Vec::new();
    for (k, angle) in req.angles.iter().enumerate() {
        let each = |text: &str, fraction: Option<f32>| {
            let overall = fraction.map(|f| (k as f32 + f) / n as f32);
            progress(&format!("Angle {} of {n}: {} — {text}", k + 1, angle.label), overall);
        };
        let outputs = prompt_image::run_watched(&client, graph_for(&uploaded, angle), &each)?;
        let pick = prompt_image::best_output(&outputs).ok_or("ComfyUI finished but returned no picture")?;
        let picture = client.view(pick)?;
        std::fs::create_dir_all(out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;
        // Never over an earlier picture.
        let base = format!("{stem}_{}_{:05}", slug(&angle.label), req.seed % 100_000);
        let mut file = out_dir.join(format!("{base}.png"));
        let mut take = 2;
        while file.exists() {
            file = out_dir.join(format!("{base}_{take}.png"));
            take += 1;
        }
        // Always a PNG on disk, whatever ComfyUI's file was.
        let png = match image::load_from_memory(&picture) {
            Ok(img) => {
                let mut buf = std::io::Cursor::new(Vec::new());
                img.write_to(&mut buf, image::ImageFormat::Png).map_err(|e| format!("{}: {e}", pick.filename))?;
                buf.into_inner()
            }
            Err(e) => return Err(format!("{}: {e}", pick.filename)),
        };
        std::fs::write(&file, &png).map_err(|e| format!("{}: {e}", file.display()))?;
        made.push(Generated { bytes: png, file, seed: req.seed });
    }
    Ok((made, notes))
}
