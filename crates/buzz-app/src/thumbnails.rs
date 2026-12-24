//! Pictures of symbols, for the Library and the Assets panel.
//!
//! # Why this exists
//!
//! Both panels identified a character by its **name**. Choosing one meant
//! opening symbols to find out what they were, which is the slowest possible
//! way to answer "which of these is the hero's left arm", and it is the thing
//! that made assembling a scene from parts you already own take so long. A
//! picture is the whole answer.
//!
//! # Why it renders on the UI thread, and why that is not a hang
//!
//! The obvious design is the one an export uses: a second GPU device on a
//! worker thread, rendering to a buffer and reading it back. It is wrong here
//! twice over. Creating a `GpuContext` costs a few hundred milliseconds, so
//! either every thumbnail pays it or a whole device is kept alive for pictures
//! the size of a postage stamp; and reading back from the GPU means blocking
//! on `device.poll`, which is the one thing that must not happen near a frame.
//!
//! So there is no readback at all. Vello draws the symbol into a small texture
//! on the device the window already owns, and that texture is handed to egui
//! as one it can sample — `egui_wgpu` calls this a *native* texture, and it is
//! how a program shows something it rendered itself. The cost is a GPU pass
//! over a 96-pixel square, and **the CPU never waits for it**.
//!
//! What keeps that honest is the budget: at most [`PER_FRAME`] new pictures
//! are drawn in any one frame, however many the panel asked for. A library of
//! three hundred symbols fills in over a few frames instead of stalling one,
//! and scrolling never costs more than scrolling.
//!
//! # Why the key is a pointer
//!
//! A thumbnail is stale when its symbol changes, and the document's own
//! revision is no use: it moves when *anything* changes, so every picture in
//! the library would be redrawn every time a line was drawn on the stage.
//!
//! The library holds `Arc<Symbol>`, and every edit goes through
//! `Arc::make_mut`, so an edited symbol is a **different allocation**. Its
//! address is therefore an identity that changes exactly when the symbol does.
//! The cache holds the `Arc` alongside the picture so the address it is keyed
//! on cannot be reused by something else while the entry lives. This is the
//! same trick `buzz_render::lighting::LightCache` plays on objects, and it is
//! sound for the same reason.

use std::collections::{HashMap, HashSet};

use buzz_geom::{Camera, Rect, Size};
use buzz_scene::{Scene, SymbolId};

/// Edge of a thumbnail, in physical pixels.
///
/// Big enough to tell two characters apart at a glance, small enough that a
/// hundred of them are a few megabytes of texture.
pub const SIZE: u32 = 96;
/// The big picture the Library shows while a thumbnail is hovered. Drawn at
/// [`buzz_ui::library_panel::PREVIEW`] points, sharp on a 2x screen.
pub const PREVIEW_SIZE: u32 = 640;
/// An asset's picture, in pixels: the Assets panel draws them up to
/// [`buzz_ui::assets_panel::MAX_EDGE`] points across, which this keeps sharp
/// on a Retina screen down to 1.4x.
pub const ASSET_SIZE: u32 = 192;

/// How many new pictures may be drawn in one frame.
///
/// The whole no-hang argument in one number. Four 96-pixel passes are nothing;
/// three hundred would be a stutter.
const PER_FRAME: usize = 4;

/// Most pictures kept at once. A library can hold tens of thousands of symbols,
/// but only a screen's worth is ever on show; past this the least-recently-asked
/// pictures are dropped and their textures freed, so a huge library does not sit
/// on hundreds of megabytes of VRAM and descriptors for symbols nobody is
/// looking at. Redrawing one that scrolls back into view is a single cheap pass.
const MAX_ENTRIES: usize = 512;

/// Margin around the artwork, as the multiplier `Camera::fit_to_rect` takes.
/// A little air, so shapes that run to their own edge do not touch the frame.
const MARGIN: f64 = 1.15;

struct Entry {
    /// Held so the address this entry is keyed on stays valid and unreused.
    symbol: std::sync::Arc<buzz_scene::Symbol>,
    /// **Held, not read.** egui samples this texture every frame through the
    /// id below; dropping it here would leave that id pointing at nothing.
    /// Owning them is the whole job of this struct.
    #[allow(dead_code, reason = "kept alive for egui to sample")]
    texture: buzz_render::wgpu::Texture,
    #[allow(dead_code, reason = "kept alive for egui to sample")]
    view: buzz_render::wgpu::TextureView,
    id: egui::TextureId,
    /// The tick this picture was last asked for, for least-recently-used
    /// eviction once the cache is full.
    used: u64,
}

/// One picture: a symbol at one of its frames, at one size in pixels. The
/// Library shows frame 0 (and a bigger one on hover); the Frame Picker asks
/// for every frame it has on screen.
type Key = (SymbolId, u32, u32);

/// Pictures of symbols, drawn once and kept until the symbol changes.
#[derive(Default)]
pub struct Thumbnails {
    entries: HashMap<Key, Entry>,
    /// What the panels asked for while the frame was being built, in the order
    /// they asked. The front [`PER_FRAME`] are drawn each frame; the rest stay
    /// queued rather than being thrown away and re-asked, which on a large
    /// library was pure churn proportional to its size.
    wanted: Vec<Key>,
    /// The set of everything in `wanted`, so [`Self::get`] can dedupe a request
    /// in O(1) rather than scanning the queue — the difference between O(n) and
    /// O(n²) per frame across a library's worth of rows.
    requested: HashSet<Key>,
    /// egui texture ids of dropped pictures, freed in [`Self::fulfil`] where the
    /// renderer is reachable.
    retired: Vec<egui::TextureId>,
    /// A monotonic frame counter, for the LRU stamp.
    tick: u64,
}

impl Thumbnails {
    /// Throw away pictures whose symbols have changed.
    ///
    /// Called once a frame, **before** the panels are built. Staleness is
    /// checked here rather than inside [`Self::get`] so that asking for a
    /// picture needs no borrow of the document: the panel that wants one is
    /// already holding the scene mutably, and two borrows of it would not
    /// compile.
    pub fn invalidate_stale(&mut self, scene: &Scene) {
        let retired = &mut self.retired;
        self.entries.retain(|(id, _, _), entry| {
            let fresh = scene
                .library()
                .get(*id)
                // Still the same allocation, so still the same artwork.
                .is_some_and(|current| std::sync::Arc::ptr_eq(current, &entry.symbol));
            if !fresh {
                // Free the texture egui was sampling for the stale picture.
                retired.push(entry.id);
            }
            fresh
        });
    }

    /// The picture for a symbol, if there is one, and a note that it was asked
    /// for if there is not.
    ///
    /// Called from panel code, which has no GPU: asking is all it can do.
    pub fn get(&mut self, symbol: SymbolId) -> Option<egui::TextureId> {
        self.get_frame(symbol, 0)
    }

    /// The picture of one frame of a symbol — what the Frame Picker shows.
    /// Every frame is framed on the symbol's whole extent, so a row of them
    /// lines up and only what moves changes from one to the next.
    pub fn get_frame(&mut self, symbol: SymbolId, frame: u32) -> Option<egui::TextureId> {
        self.get_sized(symbol, frame, SIZE)
    }

    /// The big picture of a symbol, for the Library's hover preview. Kept
    /// apart from the small one, so hovering does not redraw the row's.
    pub fn get_preview(&mut self, symbol: SymbolId) -> Option<egui::TextureId> {
        self.get_sized(symbol, 0, PREVIEW_SIZE)
    }

    fn get_sized(&mut self, symbol: SymbolId, frame: u32, px: u32) -> Option<egui::TextureId> {
        let key = (symbol, frame, px);
        let tick = self.tick;
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.used = tick;
            return Some(entry.id);
        }
        // `insert` returns false when already queued, so a symbol asked for by a
        // dozen rows this frame is enqueued once — O(1), not a queue scan.
        if self.requested.insert(key) {
            self.wanted.push(key);
        }
        None
    }

    /// Is anything waiting to be drawn? The caller repaints while there is, so
    /// a library fills in without the pointer having to move.
    pub fn pending(&self) -> bool {
        !self.wanted.is_empty()
    }

    /// Draw up to [`PER_FRAME`] of the pictures that were asked for.
    ///
    /// Called once a frame from the render path, which is the only place the
    /// device, the Vello renderer and egui's renderer are all reachable.
    pub fn fulfil(
        &mut self,
        gpu: &mut buzz_render::GpuContext,
        egui_renderer: &mut egui_wgpu::Renderer,
        vello: &mut vello::Scene,
        scene: &Scene,
        cache: &mut buzz_render::document::DrawCache,
    ) {
        self.tick += 1;

        // Free the textures of pictures dropped since last frame (stale ones,
        // and any the LRU evicted), now that the renderer is reachable.
        for id in self.retired.drain(..) {
            egui_renderer.free_texture(&id);
        }

        // Take the front of the queue only; the rest stay queued for the next
        // frame rather than being dropped and re-asked.
        let count = PER_FRAME.min(self.wanted.len());
        let batch: Vec<Key> = self.wanted.drain(..count).collect();
        for key in &batch {
            self.requested.remove(key);
        }
        for key in batch {
            let (symbol, frame, px) = key;
            // Gone since it was asked for — a symbol deleted while the panel
            // was being drawn is not an error, it is just nothing to draw.
            let Some(arc) = scene.library().get(symbol).cloned() else {
                if let Some(entry) = self.entries.remove(&key) {
                    egui_renderer.free_texture(&entry.id);
                }
                continue;
            };
            if let Some(entry) = self.draw(gpu, egui_renderer, vello, scene, symbol, frame, px, arc, cache) {
                self.entries.insert(key, entry);
            }
        }

        // Cap the cache: drop the least-recently-asked-for pictures past the
        // limit and queue their textures to be freed next frame.
        self.evict_over_cap();
    }

    /// Drop the least-recently-used pictures once the cache exceeds
    /// [`MAX_ENTRIES`], retiring their textures.
    fn evict_over_cap(&mut self) {
        if self.entries.len() <= MAX_ENTRIES {
            return;
        }
        let mut by_use: Vec<(Key, u64)> =
            self.entries.iter().map(|(id, e)| (*id, e.used)).collect();
        // Oldest first.
        by_use.sort_by_key(|(_, used)| *used);
        let excess = self.entries.len() - MAX_ENTRIES;
        for (id, _) in by_use.into_iter().take(excess) {
            if let Some(entry) = self.entries.remove(&id) {
                self.retired.push(entry.id);
            }
        }
    }

    /// Forget everything. Used when the document is replaced, so pictures from
    /// the last film cannot be shown for symbols in this one that happen to
    /// have been given the same ids.
    pub fn clear(&mut self) {
        // Queue every live texture to be freed next frame, so replacing the
        // document does not leak the last one's pictures.
        for entry in self.entries.values() {
            self.retired.push(entry.id);
        }
        self.entries.clear();
        self.wanted.clear();
        self.requested.clear();
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one call site, in the render path"
    )]
    fn draw(
        &mut self,
        gpu: &mut buzz_render::GpuContext,
        egui_renderer: &mut egui_wgpu::Renderer,
        vello: &mut vello::Scene,
        scene: &Scene,
        symbol: SymbolId,
        frame: u32,
        px: u32,
        arc: std::sync::Arc<buzz_scene::Symbol>,
        cache: &mut buzz_render::document::DrawCache,
    ) -> Option<Entry> {
        // An empty symbol has no bounds and needs no picture; the panel shows
        // its name, as it did before.
        let bounds = scene.symbol_bounds(symbol)?;
        if !(bounds.width().is_finite() && bounds.height().is_finite()) {
            return None;
        }

        let camera = fit(bounds, px);
        vello.reset();
        let mut builder = buzz_render::SceneBuilder::new(vello, &camera);
        buzz_render::document::draw_symbol(
            &mut builder,
            scene,
            symbol,
            frame,
            buzz_geom::Affine::IDENTITY,
            &buzz_render::document::FrameOptions::default(),
            cache,
        );

        let texture = gpu
            .device
            .create_texture(&buzz_render::wgpu::TextureDescriptor {
                label: Some("thumbnail"),
                size: buzz_render::wgpu::Extent3d {
                    width: px,
                    height: px,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: buzz_render::wgpu::TextureDimension::D2,
                format: buzz_render::RENDER_FORMAT,
                usage: buzz_render::wgpu::TextureUsages::STORAGE_BINDING
                    | buzz_render::wgpu::TextureUsages::TEXTURE_BINDING
                    | buzz_render::wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
        let view = texture.create_view(&buzz_render::wgpu::TextureViewDescriptor::default());

        // Transparent, so a thumbnail sits on the panel's own colour and works
        // in both themes without being told which one is on.
        gpu.render(vello, &view, px, px, peniko::Color::TRANSPARENT)
            .ok()?;

        let id = egui_renderer.register_native_texture(
            &gpu.device,
            &view,
            buzz_render::wgpu::FilterMode::Linear,
        );
        Some(Entry {
            symbol: arc,
            texture,
            view,
            id,
            used: self.tick,
        })
    }
}

/// One asset's picture. Keyed by the file it was drawn from.
struct AssetEntry {
    #[allow(dead_code, reason = "kept alive for egui to sample")]
    texture: buzz_render::wgpu::Texture,
    #[allow(dead_code, reason = "kept alive for egui to sample")]
    view: buzz_render::wgpu::TextureView,
    id: egui::TextureId,
    used: u64,
}

/// Pictures of **assets** — the reusable artwork kept on disk, which the
/// Assets panel listed by name alone.
///
/// The same budget, cache and no-readback argument as [`Thumbnails`]; see this
/// module's header. What differs is where the artwork comes from: an asset is a
/// whole `Scene` in a file, so drawing one means reading and parsing it first.
/// That is why the per-frame budget matters even more here than it does for
/// symbols, and why a file that fails to load is remembered as failed rather
/// than retried on every frame for as long as the panel is open.
///
/// Keyed by path rather than by pointer, because an asset has no `Arc` to
/// watch: it changes when somebody writes the file, which is what
/// [`Self::forget`] is for — the panel's Rescan already knows when that has
/// happened.
///
/// **Files are read off the main thread.** Parsing an asset (often most of a
/// megabyte) took tens of milliseconds, four a frame, on the thread that draws
/// the window — and with a library larger than the cache, pictures evicted
/// and asked for again kept it at that forever, so the playhead stuttered
/// whenever the panel was open. A reader thread parses; [`Self::fulfil`]
/// only draws what has arrived.
#[derive(Default)]
pub struct AssetThumbnails {
    entries: HashMap<std::path::PathBuf, AssetEntry>,
    wanted: Vec<std::path::PathBuf>,
    /// Asked for and not yet drawn (or failed): waiting in `wanted`, or with
    /// the reader.
    requested: HashSet<std::path::PathBuf>,
    reader: Option<AssetReader>,
    /// Files that could not be read or drawn. Held so a broken asset costs one
    /// attempt rather than one per frame forever.
    failed: HashSet<std::path::PathBuf>,
    retired: Vec<egui::TextureId>,
    tick: u64,
}

impl AssetThumbnails {
    /// The picture for an asset, if there is one, and a note that it was asked
    /// for if there is not.
    pub fn get(&mut self, path: &std::path::Path) -> Option<egui::TextureId> {
        let tick = self.tick;
        if let Some(entry) = self.entries.get_mut(path) {
            entry.used = tick;
            return Some(entry.id);
        }
        if self.failed.contains(path) {
            return None;
        }
        if self.requested.insert(path.to_path_buf()) {
            self.wanted.push(path.to_path_buf());
        }
        None
    }

    /// Is anything waiting to be drawn? The caller repaints while there is, so
    /// the panel fills in without the pointer having to move.
    pub fn pending(&self) -> bool {
        !self.requested.is_empty()
    }

    /// Throw everything away — after a rescan, when the files on disk may no
    /// longer be the ones these pictures were drawn from.
    pub fn forget(&mut self) {
        for entry in self.entries.values() {
            self.retired.push(entry.id);
        }
        self.entries.clear();
        self.wanted.clear();
        self.requested.clear();
        // Failures are forgotten too: a rescan is exactly when a file that was
        // unreadable may have been fixed or replaced.
        self.failed.clear();
    }

    /// Draw up to [`PER_FRAME`] of the pictures that were asked for.
    ///
    /// Called once a frame from the render path, which is the only place the
    /// device, the Vello renderer and egui's renderer are all reachable.
    pub fn fulfil(
        &mut self,
        gpu: &mut buzz_render::GpuContext,
        egui_renderer: &mut egui_wgpu::Renderer,
        vello: &mut vello::Scene,
        library: &buzz_doc::AssetLibrary,
        cache: &mut buzz_render::document::DrawCache,
    ) {
        self.tick += 1;

        for id in self.retired.drain(..) {
            egui_renderer.free_texture(&id);
        }

        // Hand what was asked for to the reader...
        let reader = self.reader.get_or_insert_with(AssetReader::start);
        for path in self.wanted.drain(..) {
            if !library.assets().iter().any(|a| a.path == path) {
                // Gone since it was asked for: deleted while the panel was
                // being drawn is not an error, it is just nothing to draw.
                self.requested.remove(&path);
                continue;
            }
            if reader.ask.send(path.clone()).is_err() {
                self.requested.remove(&path);
            }
        }
        // ...and draw what it has read, a few a frame.
        let read: Vec<_> = reader.answers.try_iter().take(PER_FRAME).collect();
        for (path, loaded) in read {
            self.requested.remove(&path);
            match loaded {
                Ok((scene, frame)) => match self.draw(gpu, egui_renderer, vello, &scene, frame, cache) {
                    Some(entry) => {
                        self.entries.insert(path, entry);
                    }
                    // Nothing in it to draw. An empty asset keeps its name, as
                    // it did before there were pictures at all.
                    None => {
                        self.failed.insert(path);
                    }
                },
                Err(error) => {
                    tracing::debug!(?path, %error, "asset thumbnail could not be read");
                    self.failed.insert(path);
                }
            }
        }

        self.evict_over_cap();
    }

    fn evict_over_cap(&mut self) {
        if self.entries.len() <= MAX_ENTRIES {
            return;
        }
        let mut by_use: Vec<(std::path::PathBuf, u64)> = self
            .entries
            .iter()
            .map(|(path, e)| (path.clone(), e.used))
            .collect();
        by_use.sort_by_key(|(_, used)| *used);
        let excess = self.entries.len() - MAX_ENTRIES;
        for (path, _) in by_use.into_iter().take(excess) {
            if let Some(entry) = self.entries.remove(&path) {
                self.retired.push(entry.id);
            }
        }
    }

    fn draw(
        &mut self,
        gpu: &mut buzz_render::GpuContext,
        egui_renderer: &mut egui_wgpu::Renderer,
        vello: &mut vello::Scene,
        scene: &Scene,
        frame: u32,
        cache: &mut buzz_render::document::DrawCache,
    ) -> Option<AssetEntry> {
        let bounds = scene_bounds_at(scene, frame)?;
        if !(bounds.width().is_finite() && bounds.height().is_finite()) {
            return None;
        }

        let camera = fit(bounds, ASSET_SIZE);
        vello.reset();
        let mut builder = buzz_render::SceneBuilder::new(vello, &camera);
        // **Not through the asset's own camera.** An asset is a fragment — a
        // tree, a lamp-post, a mouth chart — and any shot saved beside it
        // framed the film it was cut from rather than the thing itself. The
        // picture wanted here is of the artwork.
        buzz_render::document::draw_frame_within(
            &mut builder,
            scene,
            frame,
            buzz_geom::Affine::IDENTITY,
            &buzz_render::document::FrameOptions::default(),
            cache,
        );

        let texture = gpu
            .device
            .create_texture(&buzz_render::wgpu::TextureDescriptor {
                label: Some("asset thumbnail"),
                size: buzz_render::wgpu::Extent3d {
                    width: ASSET_SIZE,
                    height: ASSET_SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: buzz_render::wgpu::TextureDimension::D2,
                format: buzz_render::RENDER_FORMAT,
                usage: buzz_render::wgpu::TextureUsages::STORAGE_BINDING
                    | buzz_render::wgpu::TextureUsages::TEXTURE_BINDING
                    | buzz_render::wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
        let view = texture.create_view(&buzz_render::wgpu::TextureViewDescriptor::default());

        gpu.render(vello, &view, ASSET_SIZE, ASSET_SIZE, peniko::Color::TRANSPARENT)
            .ok()?;

        let id = egui_renderer.register_native_texture(
            &gpu.device,
            &view,
            buzz_render::wgpu::FilterMode::Linear,
        );
        Some(AssetEntry {
            texture,
            view,
            id,
            used: self.tick,
        })
    }
}

/// The thread that reads asset files for [`AssetThumbnails`]: paths in, parsed
/// scenes and the frame to picture them at out, one at a time. It ends when the
/// thumbnails are dropped.
struct AssetReader {
    ask: std::sync::mpsc::Sender<std::path::PathBuf>,
    answers: std::sync::mpsc::Receiver<(std::path::PathBuf, Result<(Scene, u32), buzz_doc::DocError>)>,
}

impl AssetReader {
    fn start() -> Self {
        let (ask, asked) = std::sync::mpsc::channel::<std::path::PathBuf>();
        let (answer, answers) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new().name("asset-thumbnails".into()).spawn(move || {
            for path in asked {
                let loaded = buzz_doc::format::load(&path).map(showing_something);
                if answer.send((path, loaded)).is_err() {
                    break;
                }
            }
        });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start the asset thumbnail reader");
        }
        Self { ask, answers }
    }
}

/// **An asset and the frame to picture it at**: the first, or, for one that
/// fades in or starts on a blank keyframe, the first keyframe with something to
/// see. A river that faded in was an empty square in the panel (2026-12-24).
pub fn showing_something(mut scene: Scene) -> (Scene, u32) {
    if shows_at(&scene, 0) {
        return (scene, 0);
    }
    let mut starts: Vec<u32> = scene
        .layers()
        .iter()
        .chain(scene.library().iter().flat_map(|s| s.layers.iter()))
        .flat_map(|l| l.frames.keyframes().iter().map(|k| k.start))
        .filter(|&f| f > 0)
        .collect();
    starts.sort_unstable();
    starts.dedup();
    let Some(&last) = starts.last() else { return (scene, 0) };
    // An asset is mostly one stage frame holding a symbol: held for as long as
    // the symbol plays, it plays.
    let still = scene.clone();
    for id in scene.layers().iter().map(|l| l.id).collect::<Vec<_>>() {
        scene.update_layer(id, |l| {
            if l.frames.length() <= last {
                l.frames.insert_frame(last);
            }
        });
    }
    match starts.into_iter().find(|&f| shows_at(&scene, f)) {
        Some(frame) => (scene, frame),
        None => (still, 0),
    }
}

/// Is there anything to see on `frame`: artwork that is there, shown, and not
/// faded to nothing?
fn shows_at(scene: &Scene, frame: u32) -> bool {
    layers_show(scene, scene.layers(), frame, 0)
}

fn layers_show(scene: &Scene, layers: &buzz_scene::LayerStack, frame: u32, depth: u32) -> bool {
    layers.drawable_at(frame).any(|layer| {
        let since = layer.frames.keyframe_at(frame).map_or(0, |k| k.start);
        layer.objects_at(frame).iter().any(|o| object_shows(scene, o, frame, frame.saturating_sub(since), depth))
    })
}

fn object_shows(scene: &Scene, object: &buzz_scene::Object, frame: u32, elapsed: u32, depth: u32) -> bool {
    use buzz_scene::ObjectKind;
    if !object.visible {
        return false;
    }
    match &object.kind {
        ObjectKind::Group(children) => children.iter().any(|c| object_shows(scene, c, frame, elapsed, depth)),
        ObjectKind::Instance(copy) => {
            if copy.color.multiply[3] <= 0.0 && copy.color.add[3] <= 0.0 {
                return false;
            }
            let Some(symbol) = scene.library().get(copy.symbol) else { return false };
            // Past any real nesting, take it that there is something.
            depth > 32
                || layers_show(
                    scene,
                    &symbol.layers,
                    copy.frame_shown(symbol.kind, frame, elapsed, symbol.length()),
                    depth + 1,
                )
        }
        ObjectKind::Shape(shape) => {
            shape.fill.as_ref().is_some_and(|f| paint_shows(&f.paint)) || shape.stroke.as_ref().is_some_and(|s| paint_shows(&s.paint))
        }
        _ => true,
    }
}

/// Not a colour that is wholly clear, as a shape that fades in starts with.
fn paint_shows(paint: &buzz_scene::Paint) -> bool {
    let solid = |c: peniko::Color| c.components[3] > 0.0;
    match paint {
        buzz_scene::Paint::Solid(c) => solid(*c),
        buzz_scene::Paint::Gradient(g) => g.stops().iter().any(|s| solid(s.color)),
        buzz_scene::Paint::Image(_) => true,
    }
}

/// Everything an asset's first frame covers, resolved through its own library.
///
/// `None` when there is nothing on it — no picture to draw, rather than an
/// error.
pub(crate) fn scene_bounds(scene: &Scene) -> Option<Rect> {
    scene_bounds_at(scene, 0)
}

fn scene_bounds_at(scene: &Scene, frame: u32) -> Option<Rect> {
    let table = scene.symbol_bounds_table();
    let layers: Vec<_> = scene.layers().drawable_at(frame).collect();
    layers
        .into_iter()
        .flat_map(|layer| {
            let follows = scene.layers().inherited_transform(layer.id, frame);
            layer
                .objects_at(frame)
                .iter()
                .filter(|o| o.visible)
                .map(move |o| (follows, o))
        })
        .map(|(follows, object)| {
            buzz_scene::object::transform_rect(follows, scene.resolved_bounds_with(object, &table))
        })
        .filter(|r| r.width() > 0.0 || r.height() > 0.0)
        .reduce(|a, b| a.union(b))
}

/// A camera that fits `bounds` into a square of `size` pixels, centred.
///
/// `Camera::fit_to_rect` is what Zoom ▸ Show All already uses, so a thumbnail
/// frames its symbol by the same rule the stage frames the artwork — including
/// taking the smaller of the two scales, which is what stops a tall character
/// being squashed into a square box.
fn fit(bounds: Rect, size: u32) -> Camera {
    let size = f64::from(size);
    let mut camera = Camera::new(bounds.center(), 1.0, Size::new(size, size));
    // A symbol with no extent in either axis cannot be framed; leaving the
    // camera at its default is harmless, because there is nothing to draw.
    camera.fit_to_rect(bounds, MARGIN);
    camera
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
        Rect::new(x0, y0, x1, y1)
    }

    /// A symbol asked for many times a frame — as a dozen rows referencing the
    /// same instance would — is queued exactly once, in O(1). This is the fix
    /// for the O(n²)-per-frame `Vec::contains` (plan 1.7).
    #[test]
    fn a_repeated_request_is_queued_once() {
        let mut thumbs = Thumbnails::default();
        assert!(!thumbs.pending());

        assert!(thumbs.get(SymbolId(1)).is_none());
        assert!(thumbs.get(SymbolId(1)).is_none());
        assert!(thumbs.get(SymbolId(1)).is_none());
        assert_eq!(thumbs.wanted, vec![(SymbolId(1), 0, SIZE)], "queued once, not thrice");

        assert!(thumbs.get(SymbolId(2)).is_none());
        assert_eq!(thumbs.wanted, vec![(SymbolId(1), 0, SIZE), (SymbolId(2), 0, SIZE)]);
        assert!(thumbs.pending());
    }

    /// The Frame Picker's pictures are one per frame: frame 3 is its own
    /// request, and frame 0 is the Library's picture, asked for once.
    #[test]
    fn each_frame_of_a_symbol_is_its_own_picture() {
        let mut thumbs = Thumbnails::default();
        assert!(thumbs.get(SymbolId(1)).is_none());
        assert!(thumbs.get_frame(SymbolId(1), 0).is_none());
        assert!(thumbs.get_frame(SymbolId(1), 3).is_none());
        assert_eq!(thumbs.wanted, vec![(SymbolId(1), 0, SIZE), (SymbolId(1), 3, SIZE)]);
    }

    /// The hover preview is its own, bigger picture: asking for it leaves the
    /// row's small one alone.
    #[test]
    fn the_preview_is_a_separate_bigger_picture() {
        let mut thumbs = Thumbnails::default();
        assert!(thumbs.get(SymbolId(1)).is_none());
        assert!(thumbs.get_preview(SymbolId(1)).is_none());
        assert_eq!(
            thumbs.wanted,
            vec![(SymbolId(1), 0, SIZE), (SymbolId(1), 0, PREVIEW_SIZE)]
        );
    }

    /// Clearing queues every live picture's texture to be freed, and empties the
    /// request state — so replacing the document leaks nothing.
    #[test]
    fn clearing_retires_textures_and_empties_the_queue() {
        let mut thumbs = Thumbnails::default();
        thumbs.get(SymbolId(1));
        thumbs.get(SymbolId(2));
        thumbs.clear();
        assert!(thumbs.wanted.is_empty());
        assert!(thumbs.requested.is_empty());
        assert!(!thumbs.pending());
    }

    /// An asset that fades in is pictured where it can be seen; one that shows
    /// from the start at its first frame, untouched; an empty one stays empty.
    #[test]
    fn an_asset_that_fades_in_is_pictured_once_it_shows() {
        use buzz_scene::symbol::ColorTransform;
        let asset = |alphas: &[(u32, f32)]| {
            let mut scene = Scene::default();
            let art = scene.add_symbol("art", buzz_scene::SymbolKind::Graphic, None);
            let river = scene.add_symbol("river", buzz_scene::SymbolKind::Graphic, None);
            let shape = buzz_scene::ShapeData::filled(
                buzz_geom::Shape::to_path(&rect(0.0, 0.0, 50.0, 20.0), 0.1),
                peniko::Color::BLACK,
            );
            let (a, b, c) = (scene.next_object_id(), scene.next_object_id(), scene.next_object_id());
            scene.library_mut().update(art, |s| {
                let layer = s.layers.iter().next().map(|l| l.id).expect("a new symbol has a layer");
                s.layers.update(layer, |l| {
                    l.frames.objects_at_mut(0).expect("frame 1").push(std::sync::Arc::new(buzz_scene::Object::shape(a, shape)));
                });
            });
            scene.library_mut().update(river, |s| {
                let layer = s.layers.iter().next().map(|l| l.id).expect("a new symbol has a layer");
                s.layers.update(layer, |l| {
                    for &(frame, alpha) in alphas {
                        if frame > 0 {
                            l.frames.insert_blank_keyframe(frame);
                        }
                        let mut o = buzz_scene::Object::instance_of(b, art);
                        if let buzz_scene::ObjectKind::Instance(i) = &mut o.kind {
                            i.color = ColorTransform::alpha(alpha);
                        }
                        l.frames.objects_at_mut(frame).expect("the keyframe").push(std::sync::Arc::new(o));
                    }
                });
            });
            let layer = scene.add_layer("Layer_1", buzz_scene::LayerKind::Normal);
            scene.add_object(layer, buzz_scene::Object::instance_of(c, river));
            scene
        };
        let (scene, frame) = showing_something(asset(&[(0, 0.0), (11, 0.6), (40, 1.0)]));
        assert_eq!(frame, 11);
        assert!(scene_bounds_at(&scene, frame).is_some(), "still on the stage at frame 12");

        let (scene, frame) = showing_something(asset(&[(0, 0.5), (11, 1.0)]));
        assert_eq!((frame, scene.frame_count()), (0, asset(&[(0, 0.5)]).frame_count()));
        assert_eq!(showing_something(asset(&[(0, 0.0)])).1, 0);
    }

    /// The same for a drawing whose own colour fades in, as a river's did: its
    /// first keyframe is filled with a wholly clear white.
    #[test]
    fn a_shape_that_fades_in_is_pictured_once_it_shows() {
        let mut scene = Scene::default();
        let layer = scene.add_layer("Layer_1", buzz_scene::LayerKind::Normal);
        let ids = [scene.next_object_id(), scene.next_object_id()];
        scene.update_layer(layer, |l| {
            l.frames.insert_blank_keyframe(11);
            for ((frame, alpha), id) in [(0, 0), (11, 255)].into_iter().zip(ids) {
                let path = buzz_geom::Shape::to_path(&rect(0.0, 0.0, 50.0, 20.0), 0.1);
                let shape = buzz_scene::ShapeData::filled(path, peniko::Color::from_rgba8(255, 255, 255, alpha));
                l.frames.objects_at_mut(frame).expect("the keyframe").push(std::sync::Arc::new(buzz_scene::Object::shape(id, shape)));
            }
        });
        assert_eq!(showing_something(scene).1, 11);
    }

    /// Whatever the artwork's shape, the whole of it lands inside the box.
    #[test]
    fn fitting_keeps_the_artwork_inside_the_box() {
        let size = f64::from(SIZE);
        for bounds in [
            rect(0.0, 0.0, 100.0, 100.0),
            rect(-500.0, -20.0, 500.0, 20.0),     // very wide
            rect(10.0, -400.0, 30.0, 400.0),      // very tall
            rect(1000.0, 1000.0, 1002.0, 1002.0), // tiny, far from the origin
        ] {
            let camera = fit(bounds, SIZE);
            let visible = camera.visible_doc_rect();
            assert!(
                visible.x0 <= bounds.x0 + 1e-6
                    && visible.x1 >= bounds.x1 - 1e-6
                    && visible.y0 <= bounds.y0 + 1e-6
                    && visible.y1 >= bounds.y1 - 1e-6,
                "{bounds:?} is not wholly inside {visible:?}"
            );
            assert!(camera.zoom.is_finite() && camera.zoom > 0.0);
            let _ = size;
        }
    }

    /// The artwork ends up centred, wherever in the document it was drawn.
    #[test]
    fn fitting_centres_whatever_it_is_given() {
        for bounds in [
            rect(0.0, 0.0, 10.0, 10.0),
            rect(-9000.0, -9000.0, -8990.0, -8990.0),
        ] {
            let camera = fit(bounds, SIZE);
            assert!((camera.center.x - bounds.center().x).abs() < 1e-9);
            assert!((camera.center.y - bounds.center().y).abs() < 1e-9);
        }
    }

    /// A wide symbol and a tall one of the same extent get the same zoom —
    /// the box is square, so the longer side is what has to fit.
    #[test]
    fn fitting_uses_the_longer_side() {
        let wide = fit(rect(0.0, 0.0, 400.0, 100.0), SIZE);
        let tall = fit(rect(0.0, 0.0, 100.0, 400.0), SIZE);
        assert!((wide.zoom - tall.zoom).abs() < 1e-9);
    }

    /// A symbol with no extent must not produce an infinite zoom.
    #[test]
    fn fitting_survives_a_degenerate_symbol() {
        let camera = fit(rect(5.0, 5.0, 5.0, 5.0), SIZE);
        assert!(camera.zoom.is_finite() && camera.zoom > 0.0);
    }
}
