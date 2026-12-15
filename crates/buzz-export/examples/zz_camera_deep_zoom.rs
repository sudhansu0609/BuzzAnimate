//! Probe: does the *document camera* render deep zoom as well as the view zoom?
//!
//! cargo run --release -p buzz-export --example zz_camera_deep_zoom -- out_dir
//!
//! For each zoom Z a circle of radius 200/Z (stroke 6/Z) sits at an awkward
//! document point. A = camera on, keyed at zoom Z on the circle's centre.
//! B = camera off, export region = the stage rectangle shrunk by Z about the
//! same point (the view-zoom path, engineered for unbounded zoom). They frame
//! the same thing, so they should match. Prints PSNR(A,B) per zoom.

use buzz_geom::{Point, Rect, Shape as _};
use buzz_scene::{CameraKey, LayerKind, Scene, ShapeData};
use peniko::Color;

fn psnr(a: &[u8], b: &[u8]) -> f64 {
    let mse: f64 = a.iter().zip(b).map(|(x, y)| (*x as f64 - *y as f64).powi(2)).sum::<f64>() / a.len() as f64;
    if mse == 0.0 { f64::INFINITY } else { 10.0 * (255.0f64 * 255.0 / mse).log10() }
}

fn main() -> anyhow::Result<()> {
    let out = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&out)?;
    let mut exporter = buzz_export::Exporter::new(&buzz_render::GpuPreference::default())?;
    let c = Point::new(612.345678, 341.987654);
    for z in [1.0, 8.0, 100.0, 1e4, 1e6, 1e8] {
        let mut scene = Scene::empty();
        let stage = scene.stage().stage_rect();
        let layer = scene.add_layer("L", LayerKind::Normal);
        // A big shape that runs far off-frame at deep zoom.
        let big = Rect::new(-2000.0, -2000.0, 4000.0, 4000.0).to_path(0.1);
        scene.add_shape(layer, ShapeData::filled(big, Color::from_rgba8(40, 90, 160, 255)));
        let r = 200.0 / z;
        let disc = buzz_geom::Circle::new(c, r).to_path(0.1 / z);
        scene.add_shape(layer, ShapeData::filled(disc.clone(), Color::from_rgba8(230, 60, 40, 255)));
        let _ = disc;
        let tau = std::f64::consts::TAU;
        let rim = kurbo::CircleSegment::new(c, r + 3.0 / z, r - 3.0 / z, 0.0, tau).to_path(0.1 / z);
        scene.add_shape(layer, ShapeData::filled(rim, Color::from_rgba8(10, 10, 10, 255)));
        let rc = c + buzz_geom::Vec2::new(r * 0.4, 0.0);
        let ring = kurbo::CircleSegment::new(rc, r * 0.25 + 1.0 / z, r * 0.25 - 1.0 / z, 0.0, tau).to_path(0.1 / z);
        scene.add_shape(layer, ShapeData::filled(ring, Color::from_rgba8(250, 250, 250, 255)));
        // `PROBE_LINES=1`: real strokes, and the camera's "lines grow with
        // zoom" on. A stroke of 4/z units is 4 px in the view path; with the
        // setting on the camera path must widen it by z to match.
        let lines = std::env::var("PROBE_LINES").is_ok();
        if lines {
            let s = buzz_geom::Circle::new(c - buzz_geom::Vec2::new(r * 0.4, 0.0), r * 0.2).to_path(0.1 / z);
            scene.add_shape(layer, ShapeData::stroked(s, Color::from_rgba8(10, 200, 10, 255), 4.0 / z));
            // The same circle inside a symbol, placed scaled: the stamp path.
            let sym = scene.add_symbol("ring", buzz_scene::SymbolKind::Graphic, None);
            scene.enter_symbol(sym);
            let inner = scene.add_layer("in", LayerKind::Normal);
            let unit = buzz_geom::Circle::new(Point::ORIGIN, 1.0).to_path(1e-4);
            scene.add_shape(inner, ShapeData::stroked(unit, Color::from_rgba8(250, 220, 0, 255), 0.05));
            scene.exit_symbol();
            let place = buzz_geom::Affine::translate((c + buzz_geom::Vec2::new(0.0, r * 0.55)).to_vec2())
                * buzz_geom::Affine::scale(r * 0.2);
            let obj = buzz_scene::Object::instance_of(buzz_scene::ObjectId(9000), sym).with_transform(place);
            scene.add_object_at(layer, 0, obj).expect("placed");
        }

        let mut settings = buzz_export::ExportSettings::for_stage(&scene);

        let mut a_scene = scene.clone();
        a_scene.camera_mut().enabled = true;
        let mut key = CameraKey::new(0, c);
        key.zoom = z;
        a_scene.camera_mut().set_key(key);
        a_scene.camera_mut().lines_follow_zoom = lines;
        let a = exporter.render(&a_scene, 0, &settings)?;
        // Again: a symbol seen twice may now come from its stamp.
        let a2 = exporter.render(&a_scene, 0, &settings)?;

        let (w, h) = (stage.width() / z, stage.height() / z);
        settings.region = Some(Rect::new(c.x - w / 2.0, c.y - h / 2.0, c.x + w / 2.0, c.y + h / 2.0));
        let b = exporter.render(&scene, 0, &settings)?;

        a.write_png(&out.join(format!("z{z:e}_camera.png")))?;
        b.write_png(&out.join(format!("z{z:e}_view.png")))?;
        println!(
            "zoom {z:e}: PSNR camera-vs-view {:.2} dB, 2nd render vs view {:.2} dB ({}x{}) symbol cache (builds, stamps) {:?}",
            psnr(&a.pixels, &b.pixels),
            psnr(&a2.pixels, &b.pixels),
            a.width,
            a.height,
            exporter.symbol_cache_stats()
        );
    }
    Ok(())
}
