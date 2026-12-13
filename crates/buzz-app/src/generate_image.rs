//! **AI ▸ Generate Image…**: the window over [`crate::prompt_image`].
//!
//! Positive and negative prompt, a strength slider for every LoRA the chosen
//! workflow loads, seed and size; the job runs on its own thread so the stage
//! keeps drawing while ComfyUI works, and the picture lands in the Library or
//! on the stage. What was typed is remembered between sessions.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::editor::Editor;
use crate::angle_image::{self, AngleRequest};
use crate::comfy_profile::{self, AngleChoice};
use crate::prompt_image::{self, Generated, LoraSlot, Request};

/// Where a finished picture goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Destination {
    /// Into the Library only, to place later.
    #[default]
    Library,
    /// Into the Library and onto the active layer at the playhead.
    Stage,
}

/// What the window makes: a picture from a prompt, or a new angle of one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Mode {
    #[default]
    Prompt,
    Angle,
}

/// Which angle(s) the New angle mode makes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AnglePick {
    /// One of the dropdown's angles, by label; empty is the first.
    Label(String),
    /// Every angle of the dropdown, one after the other.
    All,
    /// A prompt typed by hand.
    Custom,
}

/// What the New angle mode remembers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AngleSettings {
    pub workflow: String,
    pub picture: String,
    pub pick: AnglePick,
    pub custom_prompt: String,
    /// The workflow's own 1 MP, rather than the sizes below.
    pub auto_input: bool,
    pub input_w: u32,
    pub input_h: u32,
    pub same_output: bool,
    pub output_w: u32,
    pub output_h: u32,
}

impl Default for AngleSettings {
    fn default() -> Self {
        Self {
            workflow: String::new(),
            picture: String::new(),
            pick: AnglePick::Label(String::new()),
            custom_prompt: String::new(),
            auto_input: true,
            input_w: 1024,
            input_h: 576,
            same_output: true,
            output_w: 2048,
            output_h: 1152,
        }
    }
}

/// What is remembered between sessions.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub mode: Mode,
    pub angle: AngleSettings,
    pub workflow: String,
    pub url: String,
    pub positive: String,
    pub negative: String,
    pub seed: u64,
    pub random_seed: bool,
    pub width: u32,
    pub height: u32,
    pub skip_upscale: bool,
    /// Start the local ComfyUI (Comfy Desktop's install) when none answers.
    pub start_comfy: bool,
    /// Open ComfyUI's page on the workflow while it runs, to watch it there.
    pub show_in_comfy: bool,
    pub destination: Destination,
    /// Strengths by LoRA file name, so a slider survives reopening.
    pub lora_strengths: std::collections::BTreeMap<String, f32>,
    /// Keep ComfyUI's models loaded between pictures, so only the first one
    /// waits for them. Off: they are unloaded after every picture.
    pub keep_models_loaded: bool,
    /// Unload ComfyUI's models before a trace, Split Picture or Remove
    /// Object, which need the same memory.
    pub free_before_tasks: bool,
    /// Load GGUF (Q8) copies of the workflow's models when they are
    /// installed: about 11 GB instead of 19 GB, so nothing swaps.
    pub small_models: bool,
    /// Place it on the stage at its own pixel size rather than fitted to the
    /// stage, so an upscaled picture comes in as large as it was made.
    pub full_size: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Prompt,
            angle: AngleSettings::default(),
            workflow: String::new(),
            url: String::new(),
            positive: String::new(),
            negative: String::new(),
            seed: 1,
            random_seed: true,
            width: 1280,
            height: 720,
            // The workflow's 4\u{d7} upscaler runs unless switched off: a
            // generated set is a backdrop the camera moves across, and wants
            // the pixels.
            skip_upscale: false,
            start_comfy: true,
            show_in_comfy: true,
            destination: Destination::Library,
            lora_strengths: Default::default(),
            keep_models_loaded: true,
            free_before_tasks: true,
            small_models: true,
            full_size: true,
        }
    }
}

impl Settings {
    /// Hand the memory choices to the ComfyUI client, which acts on them
    /// when it starts ComfyUI and before a heavy task.
    fn apply_memory(&self) {
        crate::comfy::set_keep_models_loaded(self.keep_models_loaded);
        crate::comfy::set_free_before_tasks(self.free_before_tasks);
    }
}

/// What the running ComfyUI does with its models, as far as it is known.
#[derive(Debug, Clone, PartialEq)]
enum ComfyMemory {
    Unknown,
    Asking,
    NotRunning,
    /// It keeps them loaded.
    Keeps,
    /// Started with these of [`crate::comfy::OFFLOAD_FLAGS`], at this URL.
    Drops(Vec<String>, String),
    Restarting,
    Freed,
    Failed(String),
}

/// `~/.config/BuzzAnimate/generate_image.json`, beside the workspace.
fn settings_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("BuzzAnimate").join("generate_image.json")
}

/// Where finished pictures are kept as files, beside the settings.
fn output_dir() -> PathBuf {
    settings_path().with_file_name("generated")
}

enum JobState {
    /// What the job is doing, and how far through the picture it is.
    Running(String, Option<f32>),
    Done(Result<(Vec<Generated>, Vec<String>), String>),
}

/// What the window asks the shell to do, which it cannot do itself.
pub enum Action {
    /// Open a file dialog for the workflow.
    BrowseWorkflow,
    /// Open a file dialog for the New angle mode's workflow.
    BrowseAngleWorkflow,
    /// Open a file dialog for the picture to re-angle.
    BrowseAnglePicture,
}

pub struct GenerateImage {
    pub open: bool,
    settings: Settings,
    /// The workflow's LoRAs, read from the file named in `settings`.
    loras: Vec<LoraSlot>,
    /// Which file `loras` was read from, so editing the path rereads it.
    read_from: Option<String>,
    workflow_note: Option<String>,
    job: Option<Arc<Mutex<JobState>>>,
    status: Option<String>,
    /// The last picture: its texture, its file, and where it is in the
    /// Library, so the preview can be dragged onto the stage.
    preview: Option<(egui::TextureHandle, String, Option<buzz_scene::ImageId>)>,
    /// When the running job began: the window shows the seconds, so a cold
    /// model load that is quiet for minutes reads as working, not hung.
    job_began: Option<std::time::Instant>,
    /// What the running ComfyUI does with its models; asked when the window
    /// opens and after each picture, off the UI thread.
    memory: Arc<Mutex<ComfyMemory>>,
    /// The window was open last frame — so opening it is noticed.
    was_open: bool,
    /// New angle mode: the angles the workflow offers, and which file they
    /// were read from, so editing the path rereads it.
    angle_choices: Vec<AngleChoice>,
    angle_read_from: Option<String>,
    angle_note: String,
    /// The picture's thumbnail, for the path it was made from, and its size.
    angle_thumb: Option<(String, egui::TextureHandle, (u32, u32))>,
}

impl Default for GenerateImage {
    fn default() -> Self {
        let settings: Settings = std::fs::read_to_string(settings_path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        settings.apply_memory();
        Self {
            open: false,
            settings,
            loras: Vec::new(),
            read_from: None,
            workflow_note: None,
            job: None,
            status: None,
            preview: None,
            job_began: None,
            memory: Arc::new(Mutex::new(ComfyMemory::Unknown)),
            was_open: false,
            angle_choices: comfy_profile::angle_choices(None),
            angle_read_from: None,
            angle_note: String::new(),
            angle_thumb: None,
        }
    }
}

impl GenerateImage {
    /// A workflow chosen in the file dialog.
    pub fn set_workflow(&mut self, path: PathBuf) {
        self.settings.workflow = path.display().to_string();
        self.read_from = None;
        self.save();
    }

    /// A workflow chosen in the file dialog, for the New angle mode.
    pub fn set_angle_workflow(&mut self, path: PathBuf) {
        self.settings.angle.workflow = path.display().to_string();
        self.save();
    }

    /// A picture chosen in the file dialog, for the New angle mode.
    pub fn set_angle_picture(&mut self, path: PathBuf) {
        self.settings.angle.picture = path.display().to_string();
        self.save();
    }

    /// Read the angle workflow's prompts and model names when its path changes.
    fn refresh_angle_workflow(&mut self) {
        if self.settings.angle.workflow.trim().is_empty() {
            self.settings.angle.workflow = default_angle_workflow().map(|p| p.display().to_string()).unwrap_or_default();
        }
        if self.angle_read_from.as_deref() == Some(self.settings.angle.workflow.as_str()) {
            return;
        }
        self.angle_read_from = Some(self.settings.angle.workflow.clone());
        let parsed = std::fs::read_to_string(self.settings.angle.workflow.trim())
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok());
        self.angle_choices = comfy_profile::angle_choices(parsed.as_ref());
        self.angle_note = match &parsed {
            Some(v) => {
                let m = comfy_profile::qwen_models_from_workflow(v);
                let loras: Vec<&str> = m.loras.iter().map(|(n, _)| n.as_str()).collect();
                format!("Loads {} + {} + {}; LoRAs: {}", m.unet, m.vae, m.clip, loras.join(", "))
            }
            None => "Built-in settings (Qwen Image Edit 2509 + Multiple-angles LoRA)".into(),
        };
    }

    /// The picture's thumbnail, made again when the path changes.
    fn refresh_angle_thumb(&mut self, ctx: &egui::Context) {
        let path = self.settings.angle.picture.trim().to_string();
        if self.angle_thumb.as_ref().map(|t| t.0.as_str()) == Some(path.as_str()) {
            return;
        }
        self.angle_thumb = None;
        if path.is_empty() {
            return;
        }
        if let Ok(img) = image::open(&path) {
            let size = (img.width(), img.height());
            let rgba = img.thumbnail(160, 160).to_rgba8();
            let dims = [rgba.width() as usize, rgba.height() as usize];
            let colour = egui::ColorImage::from_rgba_unmultiplied(dims, rgba.as_raw());
            let tex = ctx.load_texture("generate-image-angle-thumb", colour, egui::TextureOptions::LINEAR);
            self.angle_thumb = Some((path, tex, size));
        }
    }

    /// The angles the settings ask for.
    fn chosen_angles(&self) -> Vec<AngleChoice> {
        match &self.settings.angle.pick {
            AnglePick::All => self.angle_choices.clone(),
            AnglePick::Custom => vec![AngleChoice { label: "Custom".into(), prompt: self.settings.angle.custom_prompt.trim().to_string() }],
            AnglePick::Label(l) => self
                .angle_choices
                .iter()
                .find(|c| &c.label == l)
                .or(self.angle_choices.first())
                .cloned()
                .into_iter()
                .collect(),
        }
    }

    pub fn is_running(&self) -> bool {
        self.job.as_ref().is_some_and(|j| matches!(*j.lock().unwrap(), JobState::Running(..)))
    }

    fn save(&self) {
        let path = settings_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(&self.settings) {
            let _ = std::fs::write(path, text);
        }
    }

    /// Read the workflow's LoRAs and size when the path changes.
    fn refresh_workflow(&mut self) {
        if self.read_from.as_deref() == Some(self.settings.workflow.as_str()) {
            return;
        }
        self.read_from = Some(self.settings.workflow.clone());
        self.loras.clear();
        self.workflow_note = None;
        let path = self.settings.workflow.trim();
        if path.is_empty() {
            self.workflow_note = Some("Choose a ComfyUI workflow (.json, saved from ComfyUI)".into());
            return;
        }
        let parsed = std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string()));
        match parsed {
            Ok(v) => {
                self.loras = prompt_image::lora_slots(&v);
                for l in &mut self.loras {
                    if let Some(s) = self.settings.lora_strengths.get(&l.name) {
                        l.strength = *s;
                    }
                }
                if self.loras.is_empty() {
                    self.workflow_note = Some("This workflow loads no LoRA".into());
                }
            }
            Err(e) => self.workflow_note = Some(format!("Cannot read the workflow: {e}")),
        }
    }

    /// The workflow's own size, into the size boxes.
    fn size_from_workflow(&mut self) {
        let size = std::fs::read_to_string(self.settings.workflow.trim())
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| prompt_image::latent_size(&v));
        if let Some((w, h)) = size {
            self.settings.width = w;
            self.settings.height = h;
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        if self.settings.random_seed {
            self.settings.seed = random_seed();
        }
        self.save();
        enum Job {
            Prompt(Request),
            Angle(AngleRequest),
        }
        let job = if self.settings.mode == Mode::Angle {
            let a = &self.settings.angle;
            let workflow = PathBuf::from(a.workflow.trim());
            Job::Angle(AngleRequest {
                picture: PathBuf::from(a.picture.trim()),
                workflow: workflow.is_file().then_some(workflow),
                angles: self.chosen_angles(),
                input: (!a.auto_input).then_some((a.input_w, a.input_h)),
                output: (!a.same_output).then_some((a.output_w, a.output_h)),
                seed: self.settings.seed,
                url: self.settings.url.clone(),
                start_comfy: self.settings.start_comfy,
            })
        } else {
            Job::Prompt(self.prompt_request())
        };
        let url = self.settings.url.clone();
        let keep = self.settings.keep_models_loaded;
        let shared = Arc::new(Mutex::new(JobState::Running("Starting…".into(), None)));
        self.job = Some(Arc::clone(&shared));
        self.job_began = Some(std::time::Instant::now());
        self.status = None;
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("generate-image".into())
            .spawn(move || {
                let progress = |text: &str, fraction: Option<f32>| {
                    *shared.lock().unwrap() = JobState::Running(text.to_string(), fraction);
                    ctx.request_repaint();
                };
                let result = match &job {
                    Job::Prompt(req) => prompt_image::generate(req, &output_dir(), &progress).map(|(g, n)| (vec![g], n)),
                    Job::Angle(req) => angle_image::generate(req, &output_dir(), &progress),
                };
                // Not kept: unload them now the picture is in, so the memory
                // is free for whatever comes next.
                if !keep
                    && let Ok(client) = prompt_image::connect(&url, false, &|_, _| {})
                {
                    let _ = client.free_memory();
                }
                *shared.lock().unwrap() = JobState::Done(result);
                ctx.request_repaint();
            })
            .expect("spawn generate-image thread");
    }

    fn prompt_request(&self) -> Request {
        Request {
            workflow: PathBuf::from(self.settings.workflow.trim()),
            url: self.settings.url.clone(),
            positive: self.settings.positive.clone(),
            negative: self.settings.negative.clone(),
            loras: self.loras.clone(),
            seed: self.settings.seed,
            size: (self.settings.width.max(64), self.settings.height.max(64)),
            skip_upscale: self.settings.skip_upscale,
            start_comfy: self.settings.start_comfy,
            show_in_comfy: self.settings.show_in_comfy,
            small_models: self.settings.small_models,
        }
    }

    /// A finished job: into the document, and into the preview.
    fn finish(&mut self, ctx: &egui::Context, editor: &mut Editor) {
        let Some(job) = &self.job else { return };
        let done = {
            let mut state = job.lock().unwrap();
            match &mut *state {
                JobState::Running(..) => return,
                JobState::Done(r) => std::mem::replace(r, Err(String::new())),
            }
        };
        self.job = None;
        self.ask_memory(ctx);
        match done {
            Err(e) => self.status = Some(format!("Failed: {e}")),
            Ok((pictures, notes)) => {
                let Some(picture) = pictures.first().cloned() else {
                    self.status = Some("Failed: ComfyUI returned no picture".into());
                    return;
                };
                let stem = picture.file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                // **Into the Library always**, then onto the stage when asked:
                // a picture that could not be placed (a locked layer, say) is
                // still kept, to drag out of the preview or the Library.
                let mut added = Err("not added".to_string());
                editor.doc.edit("Generate Image", |scene| {
                    added = scene
                        .add_image(&stem, &picture.bytes)
                        .map(|a| (a.id, a.name.clone()))
                        .map_err(|e| e.to_string());
                });
                // The other angles of a run: into the Library, not placed.
                let mut rest_added = 0;
                for other in pictures.iter().skip(1) {
                    let name = other.file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    editor.doc.edit("Generate Image", |scene| {
                        if scene.add_image(&name, &other.bytes).is_ok() {
                            rest_added += 1;
                        }
                    });
                }
                editor.doc.end_gesture();
                let mut text = match &added {
                    Ok((id, name)) => match self.settings.destination {
                        Destination::Stage => {
                            if editor.place_library_image_sized(*id, None, !self.settings.full_size) {
                                format!(
                                    "Placed \u{201c}{name}\u{201d} on the stage and in the Library (seed {})",
                                    picture.seed
                                )
                            } else {
                                format!(
                                    "Added \u{201c}{name}\u{201d} to the Library, but could not place it: {} (seed {})",
                                    editor.status.clone().unwrap_or_default(),
                                    picture.seed
                                )
                            }
                        }
                        Destination::Library => format!("Added \u{201c}{name}\u{201d} to the Library (seed {})", picture.seed),
                    },
                    Err(e) => format!("Generated, but could not add it: {e}"),
                };
                if pictures.len() > 1 && added.is_ok() {
                    match self.settings.destination {
                        Destination::Stage if text.starts_with("Placed") => {
                            text = format!("{} angles added to the Library; the first placed on the stage", 1 + rest_added);
                        }
                        Destination::Stage => {}
                        Destination::Library => text = format!("{} angles added to the Library", 1 + rest_added),
                    }
                }
                for n in notes {
                    text.push_str(&format!("\nNote: {n}"));
                }
                editor.status = Some(text.lines().next().unwrap_or("").to_string());
                self.status = Some(text);
                if let Ok(img) = image::load_from_memory(&picture.bytes) {
                    let rgba = img.thumbnail(512, 512).to_rgba8();
                    let size = [rgba.width() as usize, rgba.height() as usize];
                    let colour = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                    let tex = ctx.load_texture("generate-image-preview", colour, egui::TextureOptions::LINEAR);
                    self.preview = Some((tex, picture.file.display().to_string(), added.ok().map(|(id, _)| id)));
                }
            }
        }
    }

    /// Ask the running ComfyUI how it was started, off the UI thread.
    fn ask_memory(&self, ctx: &egui::Context) {
        let memory = Arc::clone(&self.memory);
        if matches!(*memory.lock().unwrap(), ComfyMemory::Asking | ComfyMemory::Restarting) {
            return;
        }
        *memory.lock().unwrap() = ComfyMemory::Asking;
        let url = self.settings.url.clone();
        let ctx = ctx.clone();
        let _ = std::thread::Builder::new().name("comfy-memory".into()).spawn(move || {
            let found = match prompt_image::connect(&url, false, &|_, _| {}) {
                Err(_) => ComfyMemory::NotRunning,
                Ok(client) => match client.offload_flags() {
                    None => ComfyMemory::Unknown,
                    Some(flags) if flags.is_empty() => ComfyMemory::Keeps,
                    Some(flags) => ComfyMemory::Drops(flags, client.base_url.clone()),
                },
            };
            *memory.lock().unwrap() = found;
            ctx.request_repaint();
        });
    }

    /// Stop the running ComfyUI and start it without the offloading flags.
    fn restart_comfy(&self, ctx: &egui::Context, url: String) {
        let memory = Arc::clone(&self.memory);
        *memory.lock().unwrap() = ComfyMemory::Restarting;
        let ctx = ctx.clone();
        let _ = std::thread::Builder::new().name("comfy-restart".into()).spawn(move || {
            let client = crate::comfy::ComfyClient::new(url);
            let outcome = match client.restart_keeping_models(std::time::Duration::from_secs(300)) {
                Ok(fresh) => match fresh.offload_flags() {
                    Some(flags) if flags.is_empty() => ComfyMemory::Keeps,
                    Some(flags) => ComfyMemory::Drops(flags, fresh.base_url.clone()),
                    None => ComfyMemory::Unknown,
                },
                Err(e) => ComfyMemory::Failed(e),
            };
            *memory.lock().unwrap() = outcome;
            ctx.request_repaint();
        });
    }

    /// Unload ComfyUI's models now.
    fn free_now(&self, ctx: &egui::Context) {
        let memory = Arc::clone(&self.memory);
        let url = self.settings.url.clone();
        let ctx = ctx.clone();
        let _ = std::thread::Builder::new().name("comfy-free-now".into()).spawn(move || {
            let outcome = match prompt_image::connect(&url, false, &|_, _| {}) {
                Err(_) => ComfyMemory::NotRunning,
                Ok(client) => match client.free_memory() {
                    Ok(()) => ComfyMemory::Freed,
                    Err(e) => ComfyMemory::Failed(e),
                },
            };
            *memory.lock().unwrap() = outcome;
            ctx.request_repaint();
        });
    }

    /// The New angle mode's controls; returns what the shell must do for them.
    fn angle_ui(&mut self, ui: &mut egui::Ui, selected: Option<&Arc<buzz_scene::ImageAsset>>) -> Option<Action> {
        let mut action = None;
        egui::Grid::new("generate-image-angle-source").num_columns(2).show(ui, |ui| {
            ui.label("Angle workflow");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.settings.angle.workflow).desired_width(300.0))
                    .on_hover_text("workflows/multiple_scene_angles-v1.0.json: the models and the angle prompts are read from it");
                if ui.button("Browse\u{2026}").clicked() {
                    action = Some(Action::BrowseAngleWorkflow);
                }
            });
            ui.end_row();
            ui.label("Picture");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.settings.angle.picture).desired_width(220.0));
                if ui.button("Browse\u{2026}").clicked() {
                    action = Some(Action::BrowseAnglePicture);
                }
                if ui
                    .add_enabled(selected.is_some(), egui::Button::new("Use selected"))
                    .on_hover_text("The bitmap selected on the stage, or in the Library")
                    .clicked()
                    && let Some(asset) = selected
                {
                    match save_source(asset) {
                        Ok(path) => self.settings.angle.picture = path.display().to_string(),
                        Err(e) => self.status = Some(format!("Could not use the selected picture: {e}")),
                    }
                }
            });
            ui.end_row();
            ui.label("ComfyUI");
            ui.add(
                egui::TextEdit::singleline(&mut self.settings.url)
                    .hint_text("found automatically (8188\u{2013}8208, 8000)")
                    .desired_width(300.0),
            )
            .on_hover_text("e.g. http://127.0.0.1:8000 — leave empty to find it");
            ui.end_row();
        });
        ui.label(egui::RichText::new(&self.angle_note).small().weak());
        let picture_size = self.angle_thumb.as_ref().map(|t| t.2);
        if let Some((_, tex, (w, h))) = &self.angle_thumb {
            ui.horizontal(|ui| {
                ui.add(egui::Image::new(tex).fit_to_exact_size(tex.size_vec2()));
                ui.label(egui::RichText::new(format!("{w} \u{d7} {h} px")).small().weak());
            });
        }

        ui.separator();
        egui::Grid::new("generate-image-angle-params").num_columns(2).show(ui, |ui| {
            ui.label("Angle");
            let current = match &self.settings.angle.pick {
                AnglePick::All => "All angles".to_string(),
                AnglePick::Custom => "Custom\u{2026}".to_string(),
                AnglePick::Label(l) => self
                    .angle_choices
                    .iter()
                    .find(|c| &c.label == l)
                    .or(self.angle_choices.first())
                    .map(|c| c.label.clone())
                    .unwrap_or_default(),
            };
            egui::ComboBox::from_id_salt("generate-image-angle-pick").selected_text(current).show_ui(ui, |ui| {
                for c in &self.angle_choices {
                    let on = matches!(&self.settings.angle.pick, AnglePick::Label(l) if *l == c.label);
                    if ui.selectable_label(on, &c.label).on_hover_text(&c.prompt).clicked() {
                        self.settings.angle.pick = AnglePick::Label(c.label.clone());
                    }
                }
                if ui.selectable_label(self.settings.angle.pick == AnglePick::All, "All angles").clicked() {
                    self.settings.angle.pick = AnglePick::All;
                }
                if ui.selectable_label(self.settings.angle.pick == AnglePick::Custom, "Custom\u{2026}").clicked() {
                    self.settings.angle.pick = AnglePick::Custom;
                }
            });
            ui.end_row();
            if self.settings.angle.pick == AnglePick::Custom {
                ui.label("Prompt");
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.angle.custom_prompt)
                        .hint_text("e.g. Rotate the camera 30 degrees to the left.")
                        .desired_width(300.0),
                );
                ui.end_row();
            }
            ui.label("Input size");
            ui.vertical(|ui| {
                ui.checkbox(&mut self.settings.angle.auto_input, "Auto (the workflow's 1 MP)");
                if !self.settings.angle.auto_input {
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut self.settings.angle.input_w).range(256..=4096).speed(16));
                        ui.label("\u{d7}");
                        ui.add(egui::DragValue::new(&mut self.settings.angle.input_h).range(256..=4096).speed(16));
                        if ui
                            .add_enabled(picture_size.is_some(), egui::Button::new("From picture").small())
                            .on_hover_text("The picture's shape at about 1 MP")
                            .clicked()
                            && let Some((w, h)) = picture_size
                        {
                            (self.settings.angle.input_w, self.settings.angle.input_h) = about_one_megapixel(w, h);
                        }
                    });
                }
            });
            ui.end_row();
            ui.label("Output size");
            ui.vertical(|ui| {
                ui.checkbox(&mut self.settings.angle.same_output, "Same as input");
                if !self.settings.angle.same_output {
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut self.settings.angle.output_w).range(64..=8192).speed(16));
                        ui.label("\u{d7}");
                        ui.add(egui::DragValue::new(&mut self.settings.angle.output_h).range(64..=8192).speed(16));
                        if ui.small_button("\u{d7}2").on_hover_text("Twice the input size").clicked() {
                            let a = &mut self.settings.angle;
                            let (w, h) = if a.auto_input { picture_size.unwrap_or((a.input_w, a.input_h)) } else { (a.input_w * 2, a.input_h * 2) };
                            (a.output_w, a.output_h) = (w.clamp(64, 8192), h.clamp(64, 8192));
                        }
                    });
                    let a = &self.settings.angle;
                    let larger = a.auto_input || a.output_w > a.input_w || a.output_h > a.input_h;
                    if larger {
                        ui.label(egui::RichText::new("upscaled with RealESRGAN \u{d7}4, then resized").small().weak());
                    }
                }
            });
            ui.end_row();
        });
        action
    }

    /// Draw the window; returns what the shell must do for it.
    pub fn show(&mut self, ctx: &egui::Context, editor: &mut Editor) -> Option<Action> {
        // A job finishes whether or not the window is still open.
        self.finish(ctx, editor);
        if !self.open {
            self.was_open = false;
            return None;
        }
        if !self.was_open {
            self.was_open = true;
            self.ask_memory(ctx);
        }
        self.refresh_workflow();
        if self.settings.mode == Mode::Angle {
            self.refresh_angle_workflow();
            self.refresh_angle_thumb(ctx);
        }
        let selected = selected_bitmap(editor);
        let mut action = None;
        let mut open = true;
        let running = self.is_running();
        let before = self.settings.clone();
        egui::Window::new("Generate Image")
            .open(&mut open)
            .resizable(true)
            .default_width(460.0)
            // Never taller than the window: with a picture in it the content
            // outgrows the screen, and it scrolls instead.
            .max_height(ctx.content_rect().height() - 60.0)
            .show(ctx, |ui| {
              egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.settings.mode, Mode::Prompt, "From a prompt");
                    ui.selectable_value(&mut self.settings.mode, Mode::Angle, "New angle of a picture");
                });
                ui.separator();
                if self.settings.mode == Mode::Prompt {
                    egui::Grid::new("generate-image-source").num_columns(2).show(ui, |ui| {
                        ui.label("Workflow");
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut self.settings.workflow).desired_width(300.0))
                                .on_hover_text("A workflow saved from ComfyUI (Workflow ▸ Save, or Export API)");
                            if ui.button("Browse\u{2026}").clicked() {
                                action = Some(Action::BrowseWorkflow);
                            }
                        });
                        ui.end_row();
                        ui.label("ComfyUI");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings.url)
                                .hint_text("found automatically (8188\u{2013}8208, 8000)")
                                .desired_width(300.0),
                        )
                        .on_hover_text("e.g. http://127.0.0.1:8000 — leave empty to find it");
                        ui.end_row();
                    });
                    if let Some(note) = &self.workflow_note {
                        ui.label(egui::RichText::new(note).small().weak());
                    }

                    ui.separator();
                    ui.label("Positive prompt");
                    ui.add(
                        egui::TextEdit::multiline(&mut self.settings.positive)
                            .desired_rows(4)
                            .desired_width(f32::INFINITY)
                            .hint_text("What the picture should show"),
                    );
                    ui.label("Negative prompt");
                    ui.add(
                        egui::TextEdit::multiline(&mut self.settings.negative)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY)
                            .hint_text("What it must not show \u{2014} empty keeps the workflow's own"),
                    );

                    if !self.loras.is_empty() {
                        ui.separator();
                        ui.label("LoRA strength");
                        for l in &mut self.loras {
                            ui.horizontal(|ui| {
                                let short: String = l.name.trim_end_matches(".safetensors").chars().take(36).collect();
                                ui.label(short).on_hover_text(&l.name);
                                if ui
                                    .add(egui::Slider::new(&mut l.strength, 0.0..=2.0).step_by(0.01).fixed_decimals(2))
                                    .on_hover_text("0 turns the LoRA off; 1 is its full trained strength")
                                    .changed()
                                {
                                    self.settings.lora_strengths.insert(l.name.clone(), l.strength);
                                }
                            });
                        }
                    }
                } else if let Some(a) = self.angle_ui(ui, selected.as_ref()) {
                    action = Some(a);
                }

                ui.separator();
                egui::Grid::new("generate-image-params").num_columns(2).show(ui, |ui| {
                    ui.label("Seed");
                    ui.horizontal(|ui| {
                        ui.add_enabled(!self.settings.random_seed, egui::DragValue::new(&mut self.settings.seed));
                        ui.checkbox(&mut self.settings.random_seed, "New seed each time");
                    });
                    ui.end_row();
                    if self.settings.mode == Mode::Prompt {
                    ui.label("Size");
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut self.settings.width).range(64..=4096).speed(8));
                        ui.label("\u{d7}");
                        ui.add(egui::DragValue::new(&mut self.settings.height).range(64..=4096).speed(8));
                        if ui.small_button("Workflow's").on_hover_text("The size the workflow itself asks for").clicked() {
                            self.size_from_workflow();
                        }
                    });
                    ui.end_row();
                    ui.label("");
                    ui.checkbox(&mut self.settings.skip_upscale, "Skip the workflow's upscaler")
                        .on_hover_text("A 4\u{d7} upscaler turns 1280\u{d7}720 into 5120\u{d7}2880 — usually far more than the stage needs");
                    ui.end_row();
                    ui.label("");
                    ui.checkbox(&mut self.settings.show_in_comfy, "Show the run in ComfyUI")
                        .on_hover_text("Opens ComfyUI's page on this workflow, with your prompt, seed, size and LoRA strengths in it, and shows each node as it runs");
                    ui.end_row();
                    }
                    ui.label("");
                    ui.checkbox(&mut self.settings.start_comfy, "Start ComfyUI if it isn't running")
                        .on_hover_text("Starts your Comfy Desktop install in the background (log: ~/.config/BuzzAnimate/comfyui.log). It keeps running after BuzzAnimate quits, so the next picture is quick");
                    ui.end_row();
                    ui.label("Put it in");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.settings.destination, Destination::Library, "Library");
                        ui.radio_value(&mut self.settings.destination, Destination::Stage, "Stage (active layer)");
                    });
                    ui.end_row();
                    if self.settings.destination == Destination::Stage {
                        ui.label("");
                        ui.checkbox(&mut self.settings.full_size, "At full size (1 pixel = 1 stage unit)")
                            .on_hover_text(
                                "An upscaled 5120\u{d7}2880 picture comes in 5120\u{d7}2880, larger than the stage, for the \
                                 camera to move across. Off: fitted to the stage.",
                            );
                        ui.end_row();
                    }
                });

                // **Memory**: whether ComfyUI keeps its models between
                // pictures, and gives the memory back for BuzzAnimate's own
                // heavy work. The models are 19 GB on a 24 GB Mac.
                ui.separator();
                ui.label("Memory");
                ui.checkbox(&mut self.settings.keep_models_loaded, "Keep models loaded between pictures")
                    .on_hover_text(
                        "Only the first picture waits for the models to load; the next ones go straight to \
                         drawing. They stay in memory while ComfyUI is idle. Off: they are unloaded after \
                         every picture.",
                    );
                ui.checkbox(&mut self.settings.free_before_tasks, "Unload them before tracing or splitting a picture")
                    .on_hover_text(
                        "Trace Bitmap, Split Picture into Layers and Remove Object need the same memory. \
                         The models load again with the next picture.",
                    );
                ui.checkbox(&mut self.settings.small_models, "Use the smaller models (GGUF Q8) when installed")
                    .on_hover_text(
                        "Loads the GGUF copy of the workflow's picture model and text encoder from ComfyUI's \
                         models folder (needs the ComfyUI-GGUF node): about 11 GB instead of 19 GB, at nearly \
                         the same picture. Off, or no GGUF copy: the workflow's own files.",
                    );
                let memory = self.memory.lock().unwrap().clone();
                let mut restart = None;
                let mut free = false;
                ui.horizontal_wrapped(|ui| {
                    match &memory {
                        ComfyMemory::Drops(flags, url) if self.settings.keep_models_loaded => {
                            ui.label(
                                egui::RichText::new(format!(
                                    "\u{26a0} ComfyUI was started with {}, so it reloads every model for every picture.",
                                    flags.join(" ")
                                ))
                                .small()
                                .color(ui.visuals().warn_fg_color),
                            );
                            if ui
                                .button("Restart ComfyUI to keep them")
                                .on_hover_text("Stops ComfyUI and starts it again without those flags (about a minute)")
                                .clicked()
                            {
                                restart = Some(url.clone());
                            }
                        }
                        ComfyMemory::Drops(..) => {
                            ui.label(egui::RichText::new("ComfyUI unloads its models after every run.").small().weak());
                        }
                        ComfyMemory::Keeps => {
                            ui.label(egui::RichText::new("ComfyUI keeps its models loaded between runs.").small().weak());
                        }
                        ComfyMemory::Asking => {
                            ui.label(egui::RichText::new("Asking ComfyUI\u{2026}").small().weak());
                        }
                        ComfyMemory::Restarting => {
                            ui.spinner();
                            ui.label(egui::RichText::new("Restarting ComfyUI\u{2026}").small().weak());
                        }
                        ComfyMemory::Freed => {
                            ui.label(egui::RichText::new("Models unloaded.").small().weak());
                        }
                        ComfyMemory::NotRunning => {
                            ui.label(egui::RichText::new("ComfyUI is not running; it will start without the unloading flags.").small().weak());
                        }
                        ComfyMemory::Failed(e) => {
                            ui.label(egui::RichText::new(e).small().color(ui.visuals().warn_fg_color));
                        }
                        ComfyMemory::Unknown => {}
                    }
                    if !matches!(memory, ComfyMemory::NotRunning | ComfyMemory::Restarting)
                        && ui.small_button("Unload now").on_hover_text("Give ComfyUI's memory back now").clicked()
                    {
                        free = true;
                    }
                });
                if let Some(url) = restart {
                    self.restart_comfy(ui.ctx(), url);
                }
                if free {
                    self.free_now(ui.ctx());
                }

                ui.separator();
                ui.horizontal(|ui| {
                    let ready = match self.settings.mode {
                        Mode::Prompt => !self.settings.positive.trim().is_empty() && !self.settings.workflow.trim().is_empty(),
                        Mode::Angle => {
                            std::path::Path::new(self.settings.angle.picture.trim()).is_file()
                                && self.chosen_angles().iter().all(|c| !c.prompt.is_empty())
                        }
                    };
                    if running {
                        ui.spinner();
                        if ui.button("Cancel").clicked() {
                            let url = self.settings.url.clone();
                            std::thread::spawn(move || prompt_image::interrupt(&url));
                        }
                    } else if ui.add_enabled(ready, egui::Button::new("Generate")).clicked() {
                        self.start(ui.ctx());
                    }
                    if ui
                        .button("Open ComfyUI")
                        .on_hover_text("ComfyUI's own page, in your browser")
                        .clicked()
                    {
                        let url = self.settings.url.clone();
                        std::thread::spawn(move || {
                            if let Ok(client) = prompt_image::connect(&url, false, &|_, _| {}) {
                                crate::comfy::open_in_browser(&client.base_url);
                            }
                        });
                    }
                });
                // **Where the job is**: ComfyUI's own stage — loading, sampling
                // step by step, decoding — a bar for how far through the
                // picture it is, and the seconds so far.
                if let Some(job) = &self.job
                    && let JobState::Running(text, fraction) = &*job.lock().unwrap()
                {
                    let seconds = self.job_began.map_or(0, |b| b.elapsed().as_secs());
                    ui.label(format!("{text}  ({seconds} s)"));
                    let bar = match fraction {
                        Some(f) => egui::ProgressBar::new(*f).show_percentage(),
                        None => egui::ProgressBar::new(0.0).animate(true),
                    };
                    ui.add(bar.desired_width(ui.available_width()));
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
                }
                if let Some(status) = &self.status {
                    ui.label(egui::RichText::new(status).small());
                }
                if let Some((tex, file, id)) = &self.preview {
                    let size = tex.size_vec2();
                    let scale = (ui.available_width() / size.x).min(1.0);
                    let image = egui::Image::new(tex).fit_to_exact_size(size * scale);
                    // **Drag it onto the stage**, as from the Library: the same
                    // payload, so it lands where it is let go.
                    match id.filter(|id| editor.doc.scene().images().get(*id).is_some()) {
                        Some(id) => {
                            let drag = ui
                                .dnd_drag_source(
                                    egui::Id::new(("generate-image-drag", id.0)),
                                    buzz_ui::library_panel::DraggedMedia(
                                        buzz_ui::library_panel::LibraryMedia::Picture(id),
                                    ),
                                    |ui| ui.add(image),
                                )
                                .response;
                            drag.on_hover_text(format!("Drag onto the stage to place it\n{file}"));
                        }
                        None => {
                            ui.add(image).on_hover_text(file);
                        }
                    }
                }
              });
            });
        if !open {
            self.open = false;
        }
        if self.settings.keep_models_loaded != before.keep_models_loaded
            || self.settings.free_before_tasks != before.free_before_tasks
        {
            self.settings.apply_memory();
            self.save();
        }
        if self.settings.url != before.url
            || self.settings.workflow != before.workflow
            || self.settings.mode != before.mode
            || self.settings.angle != before.angle
        {
            self.save();
        }
        action
    }
}

/// The bitmap the user has selected: an instance on the stage, else one in the Library.
fn selected_bitmap(editor: &Editor) -> Option<Arc<buzz_scene::ImageAsset>> {
    let on_stage = editor.selection.ids().into_iter().find_map(|id| {
        let (_, object) = editor.doc.scene().find_object(id)?;
        let buzz_scene::ObjectKind::Shape(shape) = &object.kind else { return None };
        let Some(buzz_scene::Paint::Image(fill)) = shape.fill.as_ref().map(|f| &f.paint) else { return None };
        (fill.asset.width > 0 && fill.asset.height > 0 && !buzz_scene::is_trace_texture(&fill.asset)).then(|| fill.asset.clone())
    });
    on_stage.or_else(|| match editor.library.selected_media {
        Some(buzz_ui::library_panel::LibraryMedia::Picture(id)) => editor.doc.scene().images().get(id).cloned(),
        _ => None,
    })
}

/// The selected bitmap's pixels as a PNG under `angle_sources/`, for the
/// picture box.
fn save_source(asset: &buzz_scene::ImageAsset) -> Result<PathBuf, String> {
    let name: String = asset
        .name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let dir = output_dir().join("angle_sources");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let file = dir.join(format!("{}.png", if name.is_empty() { "picture" } else { &name }));
    let rgba = image::RgbaImage::from_raw(asset.width, asset.height, asset.pixels.as_ref().clone()).ok_or("the bitmap has no pixels")?;
    rgba.save(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(file)
}

/// The first `multiple_scene_angles*.json` in a `workflows/` folder beside the
/// running program's repo (walking up from the exe), else the current
/// directory's `workflows/`.
fn default_angle_workflow() -> Option<PathBuf> {
    let first_in = |dir: &std::path::Path| -> Option<PathBuf> {
        let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
                name.starts_with("multiple_scene_angles") && name.ends_with(".json") && !name.ends_with(".api.json")
            })
            .collect();
        found.sort();
        found.into_iter().next()
    };
    let exe = std::env::current_exe().ok();
    let repo = exe.as_deref().and_then(|e| e.ancestors().skip(1).find(|d| d.join("workflows").is_dir()));
    repo.and_then(|d| first_in(&d.join("workflows"))).or_else(|| first_in(&PathBuf::from("workflows")))
}

/// A size of about 1 MP with the picture's aspect, in multiples of 16.
fn about_one_megapixel(w: u32, h: u32) -> (u32, u32) {
    let aspect = w.max(1) as f64 / h.max(1) as f64;
    let nw = (1_048_576.0 * aspect).sqrt();
    let round = |v: f64| ((((v / 16.0).round() as u32) * 16).max(256)).min(4096);
    (round(nw), round(nw / aspect))
}

fn random_seed() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
    );
    // ComfyUI's seeds are up to 2^64 but its UI shows 15 digits; keep them readable.
    h.finish() % 1_000_000_000_000_000
}
