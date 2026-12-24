//! **A blend mode changes how a thing is mixed, never where it is or how much
//! of it is drawn** (found 2026-12-24): the group a blend is drawn in was cut
//! to a box that took every symbol for a speck and counted the object's own
//! place twice, so anything moved or any character set to Multiply lost most
//! of itself. On white, Multiply is the artwork as it is: the two pictures
//! must agree.

use buzz_export::{ExportSettings, Exporter, Frame};
use buzz_geom::{Affine, Rect, Shape as _};
use buzz_render::GpuPreference;
use buzz_scene::{Blend, LayerKind, Object, Scene, ShapeData, SymbolKind};
use peniko::Color;

fn ink(f: &Frame) -> usize {
    f.pixels.chunks_exact(4).filter(|p| p[0] < 128).count()
}

fn square(scene: &mut Scene) -> Object {
    let id = scene.next_object_id();
    Object::shape(id, ShapeData::filled(Rect::new(0.0, 0.0, 80.0, 60.0).to_path(1e-9), Color::from_rgb8(20, 20, 20)))
}

/// The camera pushed in and off to the side, as most shots have it.
fn film(scene: &mut Scene) {
    scene.camera_mut().enabled = true;
    let mut key = buzz_scene::CameraKey::new(0, buzz_geom::Point::new(330.0, 230.0));
    key.zoom = 1.4;
    scene.camera_mut().set_key(key);
}

/// The artwork on a white page, drawn as it is and then multiplied.
fn both(exporter: &mut Exporter, filmed: bool, make: impl Fn(&mut Scene) -> Object) -> (usize, usize) {
    let shot = |exporter: &mut Exporter, blend: Blend| {
        let mut scene = Scene::default();
        scene.stage_mut().background = Color::WHITE;
        let layer = scene.add_layer("Art", LayerKind::Normal);
        let mut o = make(&mut scene);
        o.blend = blend;
        scene.add_object(layer, o);
        if filmed {
            film(&mut scene);
        }
        let settings = ExportSettings::scaled(&scene, 1.0);
        ink(&exporter.render(&scene, 0, &settings).expect("renders"))
    };
    (shot(exporter, Blend::Normal), shot(exporter, Blend::Multiply))
}

#[test]
fn a_blended_object_is_drawn_whole_wherever_it_stands() {
    let mut exporter = match Exporter::new(&GpuPreference::Automatic) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("skipping: no usable GPU ({e})");
            return;
        }
    };
    let mut wrong = Vec::new();
    let mut check = |what: &str, (plain, blended): (usize, usize)| {
        assert!(plain > 1000, "{what}: nothing drawn to compare ({plain})");
        if (plain as f64 - blended as f64).abs() > plain as f64 * 0.01 {
            wrong.push(format!("{what}: {plain} pixels plain, {blended} multiplied"));
        }
    };
    check("a shape at the corner", both(&mut exporter, false, square));
    check("a shape moved", both(&mut exporter, false, |s| square(s).with_transform(Affine::translate((300.0, 200.0)))));
    check("a shape scaled and turned", both(&mut exporter, false, |s| {
        square(s).with_transform(Affine::translate((300.0, 150.0)) * Affine::rotate(0.7) * Affine::scale(2.0))
    }));
    let symbol = |s: &mut Scene| {
        let art = square(s);
        let id = s.add_symbol("Prop", SymbolKind::Graphic, None);
        s.library_mut().update(id, |sym| {
            let first = sym.layers.iter().next().unwrap().id;
            sym.layers.update(first, |l| {
                l.frames.set_objects(0, vec![std::sync::Arc::new(art)]);
            });
        });
        let oid = s.next_object_id();
        Object::instance_of(oid, id).with_transform(Affine::translate((250.0, 180.0)) * Affine::scale(1.5))
    };
    check("a symbol", both(&mut exporter, false, symbol));
    check("a group of a symbol", both(&mut exporter, false, |s| {
        let inner = symbol(s);
        let id = s.next_object_id();
        Object::group(id, vec![std::sync::Arc::new(inner)]).with_transform(Affine::translate((40.0, 20.0)))
    }));
    check("a symbol under the camera", both(&mut exporter, true, symbol));
    // An inverted mask is a group cut to what it covers in the same way: the
    // symbol under it shows everywhere but the hole.
    let punched = |exporter: &mut Exporter, kind: LayerKind, filmed: bool| {
        let mut scene = Scene::default();
        scene.stage_mut().background = Color::WHITE;
        let art = scene.add_layer("Art", LayerKind::Masked);
        let o = symbol(&mut scene);
        scene.add_object(art, o);
        let mask = scene.add_layer("Mask", kind);
        let id = scene.next_object_id();
        scene.add_object(mask, Object::shape(id, ShapeData::filled(Rect::new(250.0, 180.0, 290.0, 270.0).to_path(1e-9), Color::BLACK)));
        if filmed {
            film(&mut scene);
        }
        let settings = ExportSettings::scaled(&scene, 1.0);
        ink(&exporter.render(&scene, 0, &settings).expect("renders"))
    };
    // The mask covers a third of it, 3,600 of 10,800 pixels; under the camera
    // both are drawn 1.4 times as large.
    for (filmed, k) in [(false, 1.0f64), (true, 1.96)] {
        let (inside, outside) = (punched(&mut exporter, LayerKind::Mask, filmed), punched(&mut exporter, LayerKind::InverseMask, filmed));
        if (inside as f64 - 3600.0 * k).abs() > 90.0 * k || (outside as f64 - 7200.0 * k).abs() > 140.0 * k {
            wrong.push(format!("masks (filmed: {filmed}): {inside} shown inside, {outside} outside; {} and {} expected", 3600.0 * k, 7200.0 * k));
        }
    }
    assert!(wrong.is_empty(), "blending cut the artwork:\n{}", wrong.join("\n"));
}
