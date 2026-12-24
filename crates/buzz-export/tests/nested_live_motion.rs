//! **What a character does inside itself, it does on the stage.**
//!
//! User 2026-12-01: "the live motion like hair works in the symbol for the
//! character on stage but it is not seen on main time line … all the effects
//! shall be seen in and out of the characters". Live modifiers, and a layer's
//! own filters and blend, were drawn only on the timeline being drawn — so a
//! character's hair flowed with the character open and stood still on the
//! stage. Each test renders the same frame twice, once from the stage and once
//! with the character opened in place where it stands, and asks for the same
//! picture; and that the motion is really there.

use buzz_export::{ExportSettings, Exporter, Frame};
use buzz_geom::{Affine, Rect, Shape as _};
use buzz_render::GpuPreference;
use buzz_render::document::FrameOptions;
use buzz_scene::{
    Blend, Filter, FilterKind, LayerKind, Modifier, Object, ObjectId, Quality, Scene, ShapeData,
    SymbolId, SymbolKind,
};
use peniko::Color;

const ART: Color = Color::from_rgb8(0x30, 0x60, 0xC0);
/// Frames every timeline here runs for.
const LENGTH: u32 = 24;

fn with_exporter(test: impl FnOnce(&mut Exporter)) {
    static SHARED: std::sync::OnceLock<Option<std::sync::Mutex<Exporter>>> =
        std::sync::OnceLock::new();
    let shared = SHARED.get_or_init(|| match Exporter::new(&GpuPreference::Automatic) {
        Ok(e) => Some(std::sync::Mutex::new(e)),
        Err(e) => {
            eprintln!("skipping: no usable GPU ({e})");
            None
        }
    });
    match shared {
        Some(mutex) => test(&mut mutex.lock().unwrap_or_else(|e| e.into_inner())),
        None => eprintln!("skipping: no usable GPU"),
    }
}

/// A "character": a symbol whose one layer holds a 100-unit square carrying
/// `modifiers`, the layer set up by `layer`; placed on the stage at half size.
fn character(
    modifiers: Vec<Modifier>,
    layer: impl FnOnce(&mut buzz_scene::Layer),
) -> (Scene, SymbolId, Affine) {
    character_over(None, modifiers, layer)
}

/// [`character`], over a full-stage backdrop of `backdrop` when given.
fn character_over(
    backdrop: Option<Color>,
    modifiers: Vec<Modifier>,
    layer: impl FnOnce(&mut buzz_scene::Layer),
) -> (Scene, SymbolId, Affine) {
    let mut scene = Scene::default();
    scene.stage_mut().background = Color::WHITE;
    if let Some(colour) = backdrop {
        let under = scene.add_layer("Under", LayerKind::Normal);
        scene.add_shape(under, ShapeData::filled(Rect::new(0.0, 0.0, 550.0, 400.0).to_path(1e-9), colour));
        scene.update_layer(under, |l| {
            l.frames.insert_frame(LENGTH - 1);
        });
    }
    let sym = scene.add_symbol("character", SymbolKind::Graphic, None);
    let sym_layer = scene.library().get(sym).unwrap().layers.iter().next().unwrap().id;
    scene.library_mut().update(sym, |s| {
        s.layers.update(sym_layer, |l| {
            let mut square = Object::shape(
                ObjectId(100),
                ShapeData::filled(Rect::new(0.0, 0.0, 100.0, 100.0).to_path(1e-9), ART),
            );
            square.modifiers = modifiers;
            l.frames.push_object(0, std::sync::Arc::new(square));
            l.frames.insert_frame(LENGTH - 1);
            layer(l);
        });
    });
    let stage = scene.add_layer("Stage", LayerKind::Normal);
    let place = Affine::translate((200.0, 150.0)) * Affine::scale(0.5);
    scene.add_instance_at(stage, 0, sym, place).expect("placed");
    scene.update_layer(stage, |l| {
        l.frames.insert_frame(LENGTH - 1);
    });
    (scene, sym, place)
}

fn plain() -> FrameOptions {
    FrameOptions { lit: false, guides: false, ..FrameOptions::default() }
}

/// The frame as the main timeline shows it.
fn on_stage(exporter: &mut Exporter, scene: &Scene, frame: u32) -> Frame {
    exporter
        .render_with(scene, frame, &ExportSettings::for_stage(scene), &plain())
        .expect("render")
}

/// The same frame with the character opened in place where it stands.
fn opened(exporter: &mut Exporter, scene: &Scene, sym: SymbolId, place: Affine, frame: u32) -> Frame {
    let mut open = scene.clone();
    assert!(open.enter_symbol_in_place(sym, place));
    open.set_edit_shot(frame, 0.0);
    let options = FrameOptions { place: open.edit_place(), ..plain() };
    exporter
        .render_with(&open, frame, &ExportSettings::for_stage(&open), &options)
        .expect("render")
}

/// Pixels whose colours differ by more than antialiasing does.
fn differing(a: &Frame, b: &Frame) -> usize {
    a.pixels
        .chunks(4)
        .zip(b.pixels.chunks(4))
        .filter(|(p, q)| p.iter().zip(q.iter()).map(|(x, y)| (*x as i32 - *y as i32).abs()).sum::<i32>() > 30)
        .count()
}

/// The topmost row with the square's blue in it, in column `x`.
fn top_of_art(frame: &Frame, x: u32) -> Option<u32> {
    (0..frame.height).find(|y| {
        let p = frame.pixel(x, *y);
        p[2] > 150 && p[0] < 100
    })
}

#[test]
fn a_bob_inside_a_character_moves_it_on_the_stage() {
    with_exporter(|exporter| {
        // One bob a second, 20 units high: a quarter second in (frame 6 at
        // 24 fps) it is at the top, 10 stage units up at half size.
        let (scene, sym, place) =
            character(vec![Modifier::Bob { amplitude: 20.0, frequency: 1.0 }], |_| {});
        let still = on_stage(exporter, &scene, 0);
        let risen = on_stage(exporter, &scene, 6);
        let (before, after) = (top_of_art(&still, 225).unwrap(), top_of_art(&risen, 225).unwrap());
        assert!(
            before as i32 - after as i32 >= 8,
            "the square should have risen about 10 units on the stage: top {before} -> {after}"
        );
        let inside = opened(exporter, &scene, sym, place, 6);
        let off = differing(&risen, &inside);
        assert!(off < 20, "the stage should show what the open character shows; {off} pixels differ");
    });
}

#[test]
fn a_layer_glow_inside_a_character_shows_on_the_stage() {
    with_exporter(|exporter| {
        let (scene, sym, place) = character(Vec::new(), |l| {
            l.filters = vec![Filter::new(FilterKind::Glow {
                x: 16.0,
                y: 16.0,
                strength: 1.0,
                color: Color::from_rgb8(0xFF, 0x00, 0x00),
                inner: false,
                knockout: false,
                quality: Quality::High,
            })];
        });
        let stage = on_stage(exporter, &scene, 0);
        // 2 units right of the square's right edge (x = 250): glowing red,
        // nearly half as strong as the colour itself, as in Animate.
        let p = stage.pixel(252, 175);
        assert!(p[0] > 200 && p[1] < 200, "the layer's glow should show on the stage: {p:?}");
        let inside = opened(exporter, &scene, sym, place, 0);
        // The glow itself, outward from each side of the square (stage
        // 200..250 x 150..200), as the open character draws it. Not the
        // square's own edge pixel, whose seam is sealed beneath the glow on
        // the stage (a symbol drawn small) and over it inside.
        let mut worst = 0i32;
        for d in 2..20u32 {
            for (x, y) in [(250 + d, 175), (200 - d, 175), (225, 150 - d), (225, 200 + d)] {
                let (p, q) = (stage.pixel(x, y), inside.pixel(x, y));
                worst = worst.max((0..3).map(|i| (p[i] as i32 - q[i] as i32).abs()).max().unwrap());
            }
        }
        assert!(worst <= 12, "the stage's glow should be the open character's; worst channel difference {worst}");
    });
}

#[test]
fn a_layer_blend_inside_a_character_shows_on_the_stage() {
    with_exporter(|exporter| {
        let yellow = Some(Color::from_rgb8(0xE0, 0xC0, 0x40));
        let (normal, _, _) = character_over(yellow, Vec::new(), |_| {});
        let (multiplied, _, _) = character_over(yellow, Vec::new(), |l| l.blend = Blend::Multiply);
        let plain = on_stage(exporter, &normal, 0).pixel(225, 175);
        let blended = on_stage(exporter, &multiplied, 0).pixel(225, 175);
        // Blue (0xC0) multiplied by the yellow's 0x40 blue is about 0x30.
        assert!(
            (blended[2] as i32) < plain[2] as i32 - 60,
            "the character's layer should multiply with the yellow under it on the stage: {plain:?} -> {blended:?}"
        );
    });
}
