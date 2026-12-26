//! **Artwork keeps its stacking when a command rebuilds it** (user 2026-12-26:
//! "when I am creating the side car to symbol the lines vanish"). The Paint
//! Bucket lays a fill *under* the lines, so the fill is newer than the line
//! above it; Convert to Symbol put the artwork back in the order it was made,
//! which laid every fill over the lines.

use buzz_app::editor::Editor;
use buzz_geom::{Rect, Shape, Size};
use buzz_scene::{FillSpec, LayerId, LayerKind, Object, ObjectId, ObjectKind, Paint, Scene, ShapeData};
use buzz_ui::Command;
use peniko::Color;

const INK: [u8; 3] = [10, 10, 10];
const GREY: [u8; 3] = [90, 90, 90];
const GLASS: [u8; 3] = [140, 160, 220];

fn square(size: f64, c: [u8; 3]) -> ShapeData {
    ShapeData {
        path: Rect::new(0.0, 0.0, size, size).to_path(0.1),
        fill: Some(FillSpec { paint: Paint::Solid(Color::from_rgb8(c[0], c[1], c[2])), rule: buzz_geom::FillMode::NonZero, swatch: None }),
        stroke: None,
        blend: Default::default(),
    }
}

fn colours<'a>(objects: impl IntoIterator<Item = &'a Object>) -> Vec<[u8; 3]> {
    objects
        .into_iter()
        .filter_map(|o| match &o.kind {
            ObjectKind::Shape(s) => s.fill.as_ref().map(|f| {
                let c = f.paint.color().to_rgba8();
                [c.r, c.g, c.b]
            }),
            _ => None,
        })
        .collect()
}

/// Line art drawn first, two colours poured under it since: back to front,
/// glass, grey, ink — the newest object at the back.
fn coloured_car() -> (Editor, LayerId, Vec<ObjectId>) {
    let mut scene = Scene::default();
    let layer = scene.layers().iter().next().unwrap().id;
    let ink = scene.add_shape_at(layer, 0, square(100.0, INK)).unwrap();
    let grey = scene.add_shape_behind_at(layer, 0, square(60.0, GREY)).unwrap();
    let glass = scene.add_shape_behind_at(layer, 0, square(40.0, GLASS)).unwrap();
    assert!(ink < grey && grey < glass, "the fills are newer than the lines over them");
    let mut e = Editor::new(buzz_doc::Document::new(scene));
    e.camera.viewport = Size::new(1600.0, 900.0);
    e.selection.set_active_layer(Some(layer));
    e.selection.set([ink, grey, glass]);
    (e, layer, vec![ink, grey, glass])
}

fn on_layer(e: &Editor, layer: LayerId) -> Vec<Object> {
    e.scene().layers().get(layer).unwrap().objects_at(0).iter().map(|o| (**o).clone()).collect()
}

fn inside_the_symbol(e: &Editor, layer: LayerId) -> Vec<[u8; 3]> {
    let placed = on_layer(e, layer).into_iter().find_map(|o| o.instance().map(|i| i.symbol)).expect("an instance in its place");
    let symbol = e.scene().library().get(placed).unwrap().clone();
    let inner = symbol.layers.iter().next().unwrap();
    colours(inner.objects_at(0).iter().map(|o| &**o))
}

const BACK_TO_FRONT: [[u8; 3]; 3] = [GLASS, GREY, INK];

#[test]
fn convert_to_symbol_keeps_the_lines_over_the_fills() {
    let (mut e, layer, _) = coloured_car();
    e.convert_selection_to_symbol_as(Some("carSide"), buzz_scene::SymbolKind::Graphic);
    assert_eq!(on_layer(&e, layer).len(), 1, "the artwork moved into the symbol");
    assert_eq!(inside_the_symbol(&e, layer), BACK_TO_FRONT);
}

/// Artwork picked off several layers lands in one, the lower layer's behind.
#[test]
fn convert_to_symbol_keeps_the_layers_order() {
    let mut scene = Scene::default();
    let top = scene.layers().iter().next().unwrap().id;
    let ink = scene.add_shape_at(top, 0, square(100.0, INK)).unwrap();
    let bottom = scene.add_layer("colour", LayerKind::Normal);
    scene.move_layer_to(bottom, scene.layers().len(), None);
    assert_eq!(scene.layer_index(bottom), Some(1), "the colour's layer is the bottom row");
    let grey = scene.add_shape_at(bottom, 0, square(60.0, GREY)).unwrap();
    let mut e = Editor::new(buzz_doc::Document::new(scene));
    e.selection.set_active_layer(Some(top));
    e.selection.set([ink, grey]);
    e.convert_selection_to_symbol_as(Some("carSide"), buzz_scene::SymbolKind::Graphic);
    assert_eq!(inside_the_symbol(&e, top), [GREY, INK]);
}

#[test]
fn group_keeps_the_lines_over_the_fills() {
    let (mut e, layer, _) = coloured_car();
    e.run(Command::GroupSelection);
    let objects = on_layer(&e, layer);
    let [Object { kind: ObjectKind::Group(children), .. }] = objects.as_slice() else { panic!("one group") };
    assert_eq!(colours(children.iter().map(|c| &**c)), BACK_TO_FRONT);
}

#[test]
fn copies_keep_the_lines_over_the_fills() {
    let (mut e, layer, _) = coloured_car();
    e.run(Command::Copy);
    e.run(Command::PasteInPlace);
    assert_eq!(colours(&on_layer(&e, layer)[3..]), BACK_TO_FRONT, "Copy and Paste");

    let (mut e, layer, _) = coloured_car();
    e.run(Command::DuplicateSelection);
    assert_eq!(colours(&on_layer(&e, layer)[3..]), BACK_TO_FRONT, "Duplicate");
}

/// Several objects sent forward or back together stay in order among
/// themselves, as in Animate.
#[test]
fn arrange_moves_a_selection_as_one() {
    const RED: [u8; 3] = [200, 0, 0];
    for (command, picked, want) in [
        (Command::BringToFront, [GLASS, GREY], [INK, RED, GLASS, GREY]),
        (Command::SendToBack, [INK, RED], [INK, RED, GLASS, GREY]),
        (Command::BringForward, [GLASS, GREY], [INK, GLASS, GREY, RED]),
        (Command::SendBackward, [INK, RED], [GLASS, INK, RED, GREY]),
        // Already there: nothing changes places.
        (Command::BringForward, [INK, RED], [GLASS, GREY, INK, RED]),
        (Command::SendBackward, [GLASS, GREY], [GLASS, GREY, INK, RED]),
    ] {
        let (mut e, layer, ids) = coloured_car();
        let mut red = None;
        e.doc.edit("Red", |scene| red = scene.add_shape_at(layer, 0, square(20.0, RED)));
        let id_of = |c: [u8; 3]| if c == INK { ids[0] } else if c == GREY { ids[1] } else if c == GLASS { ids[2] } else { red.unwrap() };
        assert_eq!(colours(&on_layer(&e, layer)), [GLASS, GREY, INK, RED]);
        e.selection.set(picked.map(id_of));
        e.run(command.clone());
        assert_eq!(colours(&on_layer(&e, layer)), want, "{command:?} on {picked:?}");
    }
}
