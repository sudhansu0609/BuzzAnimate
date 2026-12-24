//! **Every undo step takes something back, and every change can be taken
//! back** (2026-12-24): a command that left the film as it was (Bring to Front
//! on the thing in front) still cost a Ctrl+Z that seemed to do nothing.

use buzz_doc::Document;
use buzz_geom::{Affine, Point, Rect, Shape as _};
use buzz_scene::{LayerKind, Object, Scene, ShapeData, SymbolKind};
use peniko::Color;

fn film() -> (Document, buzz_scene::LayerId, buzz_scene::ObjectId, buzz_scene::SymbolId) {
    let mut scene = Scene::default();
    let layer = scene.layers().iter().next().unwrap().id;
    let id = scene.next_object_id();
    scene.add_object(layer, Object::shape(id, ShapeData::filled(Rect::new(0.0, 0.0, 50.0, 50.0).to_path(1e-9), Color::BLACK)));
    let symbol = scene.add_symbol("Prop", SymbolKind::Graphic, None);
    scene.update_layer(layer, |l| {
        l.frames.insert_frame(20);
        l.frames.insert_keyframe(10);
    });
    (Document::new(scene), layer, id, symbol)
}

#[test]
fn an_edit_that_changes_nothing_is_not_a_step() {
    let (mut doc, layer, id, _) = film();
    let (revision, dirty) = (doc.scene().revision(), doc.is_dirty());
    doc.edit("Touch", |s| {
        s.update_layer(layer, |l| l.name = l.name.clone());
        s.update_object_at(0, id, |o| o.transform = Affine::translate((0.0, 0.0)) * o.transform);
    });
    doc.edit("Take off the tween there is not", |s| {
        s.update_layer(layer, |l| {
            l.frames.set_tween(10, buzz_scene::Tween::default());
        });
    });
    assert!(!doc.can_undo(), "nothing to take back");
    assert_eq!(doc.is_dirty(), dirty, "and nothing new to save");
    assert_eq!(doc.scene().revision(), revision);
}

/// Each kind of thing a film holds, changed by a hair: every one is a step,
/// and undoing it puts it back.
#[test]
fn the_smallest_change_to_anything_is_a_step() {
    type Edit = Box<dyn Fn(&mut Scene)>;
    let (doc, layer, id, symbol) = film();
    let edits: Vec<(&str, Edit)> = vec![
        ("an object moved", Box::new(move |s| {
            s.update_object_at(0, id, |o| o.transform = Affine::translate((1e-6, 0.0)) * o.transform);
        })),
        ("a later keyframe", Box::new(move |s| {
            s.update_object_at(10, id, |o| o.visible = false);
        })),
        ("a layer renamed", Box::new(move |s| {
            s.update_layer(layer, |l| l.name.push('x'));
        })),
        ("a layer locked", Box::new(move |s| {
            s.update_layer(layer, |l| l.locked = true);
        })),
        ("a frame label", Box::new(move |s| {
            s.update_layer(layer, |l| {
                l.frames.set_label(10, Some("here".into()));
            });
        })),
        ("a layer added", Box::new(|s| {
            s.add_layer("New", LayerKind::Normal);
        })),
        ("the stage", Box::new(|s| s.stage_mut().size.width += 1.0)),
        ("the background", Box::new(|s| s.stage_mut().background = Color::from_rgb8(1, 2, 3))),
        ("the camera", Box::new(|s| { let on = s.camera().enabled; s.camera_mut().enabled = !on; })),
        ("a camera key", Box::new(|s| {
            s.camera_mut().set_key(buzz_scene::CameraKey::new(3, Point::new(1.0, 2.0)));
        })),
        ("the lights", Box::new(|s| { let on = s.lights().enabled; s.lights_mut().enabled = !on; })),
        ("a symbol renamed", Box::new(move |s| {
            s.library_mut().update(symbol, |sym| sym.name.push('x'));
        })),
        ("inside a symbol", Box::new(move |s| {
            s.with_symbol_open(symbol, |s| {
                s.add_layer("Inner", LayerKind::Normal);
            });
        })),
        ("a symbol added", Box::new(|s| {
            s.add_symbol("Another", SymbolKind::Graphic, None);
        })),
    ];
    let clean = doc.scene().clone();
    for (what, edit) in edits {
        let mut doc = Document::new(clean.clone());
        doc.edit("Change", |s| edit(s));
        assert!(doc.can_undo(), "{what}: the change is not a step, so it was thrown away");
        assert!(!doc.scene().is_the_same_film_as(&clean), "{what}: not seen as a change");
        doc.undo();
        assert!(doc.scene().is_the_same_film_as(&clean), "{what}: undo did not put it back");
    }
}
