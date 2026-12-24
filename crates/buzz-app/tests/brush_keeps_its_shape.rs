//! **A brush stroke looks the same while it is drawn, after it is drawn, and
//! once the pointer lifts** (user 2026-12-24: "in Normal and Fluid brush the
//! strokes change shape half a second after I draw; when I draw they seem
//! thicker... make it exactly the same"). Read off the pixels, with the stage
//! drawn as the window draws it. Skips cleanly when no GPU is available.

use buzz_app::editor::Editor;
use buzz_app::tools::{Mods, Preview};
use buzz_geom::{Point, Shape, Size};
use buzz_render::document::DrawCache;
use buzz_render::{GpuContext, GpuPreference, wgpu};
use buzz_ui::{BrushKind, ToolId};
use peniko::Color;
use vello::Scene;

const W: u32 = 256;
const H: u32 = 256;
const BACKGROUND: Color = Color::WHITE;
const M: Mods = Mods { shift: false, alt: false, ctrl: false };

struct Harness {
    gpu: GpuContext,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    readback: wgpu::Buffer,
}

impl Harness {
    fn new() -> Option<Self> {
        let gpu = match GpuContext::new_blocking(&GpuPreference::Automatic) {
            Ok(g) => g,
            Err(e) => {
                eprintln!("skipping brush test: no usable GPU ({e})");
                return None;
            }
        };

        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("brush-target"),
            size: wgpu::Extent3d {
                width: W,
                height: H,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: buzz_render::RENDER_FORMAT,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        // 256 * 4 = 1024, a multiple of COPY_BYTES_PER_ROW_ALIGNMENT.
        let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("brush-readback"),
            size: (W * H * 4) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        Some(Self {
            gpu,
            texture,
            view,
            readback,
        })
    }

    fn render_and_read(&mut self, scene: &Scene) -> Vec<u8> {
        self.gpu
            .render(scene, &self.view, W, H, BACKGROUND)
            .expect("vello render");

        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(W * 4),
                    rows_per_image: Some(H),
                },
            },
            wgpu::Extent3d {
                width: W,
                height: H,
                depth_or_array_layers: 1,
            },
        );
        self.gpu.queue.submit([encoder.finish()]);

        let slice = self.readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("map readback"));
        self.gpu
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(30)),
            })
            .expect("poll device");

        let pixels = {
            let view = slice.get_mapped_range();
            view.to_vec()
        };
        self.readback.unmap();
        pixels
    }
}

/// How dark each column is, as pixels of ink: the line's width there.
fn ink(px: &[u8]) -> Vec<f64> {
    (0..W as usize)
        .map(|x| (0..H as usize).map(|y| 1.0 - f64::from(px[(y * W as usize + x) * 4]) / 255.0).sum())
        .collect()
}

#[test]
fn a_stroke_keeps_its_width_on_screen_while_it_grows_and_when_it_ends() {
    let Some(mut harness) = Harness::new() else { return };
    for (kind, stabiliser, viscosity, size) in [
        // The user's own brush, then thicker, runnier and unsteadied ones.
        (BrushKind::Normal, 1.0, 0.65, 2.5),
        (BrushKind::Fluid, 1.0, 0.65, 2.5),
        (BrushKind::Normal, 0.0, 0.0, 8.0),
        (BrushKind::Fluid, 0.5, 0.0, 8.0),
    ] {
        let what = format!("{kind:?}, stabiliser {stabiliser}, viscosity {viscosity}, size {size}");
        let mut e = Editor::new(buzz_doc::Document::new(buzz_scene::Scene::default()));
        e.camera.viewport = Size::new(f64::from(W), f64::from(H));
        e.camera.set_zoom_percent(100.0);
        e.camera.center = Point::new(200.0, 200.0);
        e.style.fill_color = Color::BLACK;
        e.style.brush.kind = kind;
        e.style.brush.normal_tip = buzz_geom::TipShape::Round;
        e.style.brush.fluid_tip = buzz_geom::TipShape::Round;
        e.style.brush.size = size;
        e.style.brush.smoothing = 0.5;
        e.style.brush.stabiliser = stabiliser;
        e.style.brush.viscosity = viscosity;
        e.style.brush.taper = 0.12;
        e.set_tool(ToolId::Brush);

        let mut cache = DrawCache::new();
        let mut shot = |e: &Editor| {
            let mut scene = Scene::new();
            buzz_app::stage::build_scene(&mut scene, e, kurbo::Rect::new(0.0, 0.0, f64::from(W), f64::from(H)), 1.0, &mut cache);
            ink(&harness.render_and_read(&scene))
        };
        // Left to right at a hand's changing pace.
        let at = |i: usize| {
            let t = i as f64;
            Point::new(30.0 + t * 1.6 + 6.0 * (t * 0.08).sin(), 128.0 + 25.0 * (t * 0.05).sin())
        };
        e.pointer_down_at(at(0), M, Some(0.0), None);
        // Each picture, and the column behind the tip it holds up to.
        let mut drawn: Vec<(usize, Vec<f64>)> = Vec::new();
        for i in 1..=110 {
            e.pointer_move_at(at(i), M, Some(i as f64 * 0.008), None);
            if i % 18 == 0 {
                let Preview::Artwork(shapes) = e.preview() else { panic!("{what}: nothing drawn") };
                let tip = e.camera.doc_to_screen(Point::new(shapes[0].path.bounding_box().x1, 200.0)).x;
                let settled = (tip - size * 4.5 - 12.0).max(0.0) as usize;
                drawn.push((settled, shot(&e)));
            }
        }
        e.pointer_up_at(at(110), Some(0.89), None);
        let end = shot(&e);
        // The stroke is there to be compared at all.
        assert!(end.iter().filter(|w| **w > 0.8).count() > 100, "{what}: hardly drawn");
        for (k, (settled, then)) in drawn.iter().enumerate() {
            for (later, now) in drawn[k + 1..].iter().map(|(_, p)| p).chain([&end]).enumerate() {
                for x in 0..*settled {
                    assert!(
                        (then[x] - now[x]).abs() < 0.06,
                        "{what}: column {x} was {:.2} wide in picture {k} and {:.2} {} later",
                        then[x], now[x], later + 1
                    );
                }
            }
        }
        assert!(drawn.last().unwrap().0 > 80, "{what}: nothing far enough behind the tip to compare");
    }
}
