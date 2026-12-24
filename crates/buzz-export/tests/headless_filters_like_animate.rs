//! **Filters look as they do in Animate.** The numbers are read off Adobe
//! Animate 2023's own picture (2026-12-24) of a 60-unit square, #C05030 on
//! white, under one filter each. Until then a glow was a solid band, a bevel
//! was lit from the wrong side, and a knocked-out glow filled its own hole.

use buzz_export::{ExportSettings, Exporter, Frame, xfl};
use buzz_geom::{Affine, Rect, Shape as _};
use buzz_render::GpuPreference;
use buzz_scene::{
    Blend, ColorTransform, FillSpec, Filter, FilterKind, Gradient, GradientKind, GradientStop, ImageAsset, ImageFill, ImageId, LayerKind, Object,
    ObjectKind, Paint, Quality, Scene, ShapeData, SymbolKind,
};
use peniko::Color;

const AT: usize = 100;

fn scene_with(filters: Vec<Filter>) -> Scene {
    let mut scene = Scene::default();
    scene.stage_mut().background = Color::WHITE;
    let layer = scene.add_layer("Art", LayerKind::Normal);
    let id = scene.next_object_id();
    let square = Rect::new(AT as f64, AT as f64, AT as f64 + 60.0, AT as f64 + 60.0).to_path(1e-9);
    let mut o = Object::shape(id, ShapeData::filled(square, Color::from_rgb8(0xC0, 0x50, 0x30)));
    o.filters = filters;
    scene.add_object(layer, o);
    scene
}

fn pixel(f: &Frame, x: usize, y: usize) -> [i32; 3] {
    let at = (y * f.width as usize + x) * 4;
    [0, 1, 2].map(|c| i32::from(f.pixels[at + c]))
}

#[test]
fn every_filter_is_drawn_as_animate_draws_it() {
    let mut exporter = match Exporter::new(&GpuPreference::Automatic) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("skipping: no usable GPU ({e})");
            return;
        }
    };
    let mut wrong = Vec::new();
    // Each: the filter, and pixels (from the square's corner) with their colour.
    let mut check = |name: &str, kind: FilterKind, within: i32, wanted: &[((i32, i32), [i32; 3])]| {
        let scene = scene_with(vec![Filter::new(kind)]);
        let settings = ExportSettings::scaled(&scene, 1.0);
        let frame = exporter.render(&scene, 0, &settings).expect("renders");
        for ((x, y), want) in wanted {
            let got = pixel(&frame, (AT as i32 + x) as usize, (AT as i32 + y) as usize);
            if (0..3).any(|c| (got[c] - want[c]).abs() > within) {
                wrong.push(format!("{name} at {x},{y}: {got:?}, Animate {want:?}"));
            }
        }
    };
    let blue = Color::from_rgb8(0, 0x33, 0xCC);
    let glow = |strength: f64, inner: bool, knockout: bool, color: Color, quality: Quality| FilterKind::Glow { x: 20.0, y: 20.0, strength, color, inner, knockout, quality };
    let lay = |share: f64, c: [f64; 3]| c.map(|v| (255.0 + (v - 255.0) * share).round() as i32);
    let of_blue = |share: f64| lay(share, [0.0, 51.0, 204.0]);
    let art = [192, 80, 48];

    check("blur", FilterKind::Blur { x: 20.0, y: 20.0, quality: Quality::High }, 12, &[
        ((-1, 30), lay(0.48, [192.0, 80.0, 48.0])),
        ((-10, 30), lay(0.17, [192.0, 80.0, 48.0])),
        ((5, 30), lay(0.70, [192.0, 80.0, 48.0])),
        ((30, 30), art),
        ((-26, 30), [255, 255, 255]),
    ]);
    check("glow", glow(1.0, false, false, blue, Quality::High), 12, &[
        ((-2, 30), of_blue(0.43)),
        ((-6, 30), of_blue(0.29)),
        ((-15, 30), of_blue(0.07)),
        ((30, 30), art),
    ]);
    check("glow, twice as strong", glow(2.0, false, false, blue, Quality::Low), 14, &[((-3, 30), of_blue(0.74)), ((-6, 30), of_blue(0.43)), ((-12, 30), [255, 255, 255])]);
    check("glow, knocked out", glow(1.0, false, true, blue, Quality::Medium), 12, &[((30, 30), [255, 255, 255]), ((4, 4), [255, 255, 255]), ((-2, 30), of_blue(0.43))]);
    check("inner glow", glow(1.0, true, false, Color::from_rgb8(255, 0, 0), Quality::Medium), 14, &[((0, 30), [222, 42, 25]), ((6, 30), [206, 62, 37]), ((30, 30), art), ((-3, 30), [255, 255, 255])]);
    let shadow = |blur: f64, distance: f64, angle: f64, strength: f64, inner: bool, hide_object: bool, quality: Quality| FilterKind::DropShadow {
        x: blur, y: blur, strength, angle, distance, color: Color::BLACK, inner, knockout: false, hide_object, quality,
    };
    let grey = |v: i32| [v; 3];
    let corner = std::f64::consts::FRAC_PI_4;
    check("shadow", shadow(8.0, 12.0, corner, 1.0, false, false, Quality::High), 16, &[((60, 45), grey(7)), ((66, 45), grey(84)), ((69, 45), grey(153)), ((76, 45), grey(251)), ((30, 30), art)]);
    check("shadow alone", shadow(5.0, 10.0, corner * 2.0, 0.6, false, true, Quality::Low), 4, &[((30, 40), grey(102)), ((30, 30), grey(102)), ((30, 2), [255, 255, 255])]);
    check("inner shadow", shadow(8.0, 12.0, corner, 1.0, true, false, Quality::Low), 16, &[((0, 30), [0, 0, 0]), ((8, 30), [97, 40, 24]), ((30, 30), art)]);
    check("bevel", FilterKind::Bevel {
        x: 10.0, y: 10.0, strength: 1.0, angle: corner, distance: 5.0,
        highlight: Color::WHITE, shadow: Color::BLACK, kind: buzz_scene::BevelKind::Inner, knockout: false, quality: Quality::High,
    }, 20, &[((0, 30), [224, 169, 153]), ((9, 30), [199, 101, 73]), ((30, 30), art), ((51, 30), [160, 66, 40]), ((57, 30), [102, 42, 25]), ((-3, 30), [255, 255, 255])]);
    assert!(wrong.is_empty(), "{} differ:\n{}", wrong.len(), wrong.join("\n"));
}

/// Two parts of one figure lying over each other: no lines where they meet.
#[test]
fn a_shadow_of_overlapping_parts_shows_no_seams() {
    let Ok(mut exporter) = Exporter::new(&GpuPreference::Automatic) else { return };
    let mut scene = scene_with(Vec::new());
    let layer = scene.layers().iter().find(|l| !l.objects_at(0).is_empty()).unwrap().id;
    let part = |scene: &mut Scene, x: f64| {
        let id = scene.next_object_id();
        std::sync::Arc::new(Object::shape(id, ShapeData::filled(Rect::new(x, 100.0, x + 60.0, 160.0).to_path(1e-9), Color::BLACK)))
    };
    let parts = vec![part(&mut scene, 100.0), part(&mut scene, 140.0)];
    let id = scene.next_object_id();
    let mut figure = Object::group(id, parts);
    figure.filters = vec![Filter::new(FilterKind::DropShadow {
        x: 12.0, y: 12.0, strength: 0.5, angle: 0.0, distance: 0.0, color: Color::BLACK, inner: false, knockout: false, hide_object: true, quality: Quality::Medium,
    })];
    scene.update_layer(layer, |l| { l.frames.set_objects(0, vec![std::sync::Arc::new(figure)]); });
    let settings = ExportSettings::scaled(&scene, 1.0);
    let frame = exporter.render(&scene, 0, &settings).expect("renders");
    let row: Vec<i32> = (115..185).map(|x| pixel(&frame, x, 130)[0]).collect();
    assert!(row.iter().all(|v| (v - row[0]).abs() <= 2), "{row:?}");
}

/// **A glow or a shadow is made of what can be seen**, not of the outline: a
/// bulb fading to nothing had a solid disc behind it, a cut-out picture a box,
/// and a faded copy a glow as strong as ever (2026-12-24). Pixels from
/// Animate's picture of the same things, 60 units each, from the corner.
#[test]
fn filters_go_by_what_can_be_seen() {
    let Ok(mut exporter) = Exporter::new(&GpuPreference::Automatic) else { return };
    let blue = Color::from_rgb8(0, 0x33, 0xCC);
    let red = Color::from_rgb8(0xC0, 0x50, 0x30);
    let square = Rect::new(0.0, 0.0, 60.0, 60.0);
    let glow = FilterKind::Glow { x: 20.0, y: 20.0, strength: 1.0, color: blue, inner: false, knockout: false, quality: Quality::Medium };
    let holed = FilterKind::Glow { x: 20.0, y: 20.0, strength: 1.0, color: blue, inner: false, knockout: true, quality: Quality::Medium };
    let shadow = FilterKind::DropShadow {
        x: 8.0, y: 8.0, strength: 1.0, angle: std::f64::consts::FRAC_PI_4, distance: 12.0, color: Color::BLACK, inner: false, knockout: false, hide_object: false, quality: Quality::Medium,
    };
    let filled = |paint: Paint| {
        let mut shape = ShapeData::filled(square.to_path(1e-9), red);
        shape.fill = Some(FillSpec { paint, ..FillSpec::solid(red) });
        shape
    };
    let pane = filled(Paint::Solid(red.with_alpha(0.4)));
    let mut ramp = Gradient::new(GradientKind::Radial, vec![GradientStop::new(0.0, red), GradientStop::new(1.0, red.with_alpha(0.0))]);
    ramp.transform = Affine::translate((30.0, 30.0)) * Affine::scale(30.0);
    let bulb = filled(Paint::Gradient(std::sync::Arc::new(ramp)));
    // A triangle on nothing.
    let mut pixels = Vec::new();
    for y in 0..240i32 {
        for x in 0..240i32 {
            let inside = (10..=220).contains(&y) && (f64::from(x) - 120.0).abs() * 210.0 <= 110.0 * f64::from(y - 10);
            pixels.extend([40, 140, 60, if inside { 255 } else { 0 }]);
        }
    }
    let picture = std::sync::Arc::new(ImageAsset::from_pixels(ImageId(1), "cut", 240, 240, std::sync::Arc::new(pixels)));
    let cut_out = filled(Paint::Image(Box::new(ImageFill::new(picture, square))));

    let mut wrong = Vec::new();
    let mut check = |name: &str, art: &ShapeData, kind: &FilterKind, copy: Option<ColorTransform>, wanted: &[((i32, i32), [i32; 3])]| {
        let mut scene = scene_with(Vec::new());
        let layer = scene.layers().iter().find(|l| !l.objects_at(0).is_empty()).unwrap().id;
        let at = Affine::translate((AT as f64, AT as f64));
        let id = scene.next_object_id();
        let mut thing = Object::shape(id, art.clone());
        thing.filters = vec![Filter::new(kind.clone())];
        let thing = match copy {
            None => thing.with_transform(at),
            // Inside a symbol, of which this is one copy.
            Some(color) => {
                let symbol = scene.add_symbol("s", SymbolKind::Graphic, None);
                scene.library_mut().update(symbol, |s| {
                    let first = s.layers.iter().next().unwrap().id;
                    s.layers.update(first, |l| { l.frames.set_objects(0, vec![std::sync::Arc::new(thing)]); });
                });
                let id = scene.next_object_id();
                let mut copy = Object::instance_of(id, symbol).with_transform(at);
                if let ObjectKind::Instance(i) = &mut copy.kind {
                    i.color = color;
                }
                copy
            }
        };
        scene.update_layer(layer, |l| { l.frames.set_objects(0, vec![std::sync::Arc::new(thing)]); });
        let settings = ExportSettings::scaled(&scene, 1.0);
        let frame = exporter.render(&scene, 0, &settings).expect("renders");
        for ((x, y), want) in wanted {
            let got = pixel(&frame, (AT as i32 + x) as usize, (AT as i32 + y) as usize);
            if (0..3).any(|c| (got[c] - want[c]).abs() > 14) {
                wrong.push(format!("{name} at {x},{y}: {got:?}, Animate {want:?}"));
            }
        }
    };
    check("a pane glows", &pane, &glow, None, &[((30, 30), [169, 136, 160])]);
    check("a pane's shadow", &pane, &shadow, None, &[((65, 35), [175; 3]), ((40, 40), [169, 124, 111])]);
    check("a pane knocked out", &pane, &holed, None, &[((30, 30), [194, 206, 243])]);
    check("a bulb glows", &bulb, &glow, None, &[((30, 15), [171, 125, 141]), ((52, 30), [195, 173, 191]), ((2, 2), [253, 253, 255])]);
    check("a bulb's shadow", &bulb, &shadow, None, &[((66, 66), [255; 3])]);
    check("a cut-out glows", &cut_out, &glow, None, &[((2, 5), [255; 3]), ((30, 40), [40, 140, 60])]);
    check("a cut-out's shadow", &cut_out, &shadow, None, &[((62, 54), [156; 3]), ((65, 5), [255; 3])]);
    let solid = ShapeData::filled(square.to_path(1e-9), red);
    check("a faded copy", &solid, &glow, Some(ColorTransform::alpha(0.4)), &[((-4, 30), [222, 228, 249]), ((30, 30), [230, 185, 173])]);
    check("a dimmed copy", &solid, &glow, Some(ColorTransform::brightness(-0.5)), &[((-4, 30), [170, 178, 204])]);
    check("a tinted copy", &solid, &glow, Some(ColorTransform::tint(Color::from_rgb8(255, 255, 0), 0.5)), &[((-4, 30), [212, 221, 204])]);
    assert!(wrong.is_empty(), "{} differ:\n{}", wrong.len(), wrong.join("\n"));
}

/// **To Animate and back**: blend, filters, and the type of one copy.
#[test]
fn blends_filters_and_types_survive_a_trip_through_an_fla() {
    let mut scene = Scene::default();
    let layer = scene.add_layer("Men", LayerKind::Normal);
    let symbol = scene.add_symbol("Man", SymbolKind::MovieClip, None);
    let art = {
        let id = scene.next_object_id();
        Object::shape(id, ShapeData::filled(Rect::new(0.0, 0.0, 40.0, 60.0).to_path(1e-9), Color::BLACK))
    };
    scene.library_mut().update(symbol, |s| {
        let first = s.layers.iter().next().unwrap().id;
        s.layers.update(first, |l| { l.frames.set_objects(0, vec![std::sync::Arc::new(art)]); });
    });
    let id = scene.next_object_id();
    let mut man = Object::instance_of(id, symbol).with_transform(Affine::translate((50.0, 40.0)));
    man.blend = Blend::Multiply;
    man.filters = FilterKind::all().into_iter().filter(|k| !matches!(k, FilterKind::GradientMap(_))).map(Filter::new).collect();
    man.filters[1].enabled = false;
    if let ObjectKind::Instance(i) = &mut man.kind {
        i.place_as(SymbolKind::Graphic, SymbolKind::MovieClip);
    }
    scene.add_object(layer, man.clone());

    let (bytes, _) = xfl::fla_bytes(&scene).expect("written");
    let (back, report) = buzz_import_xfl::import_fla_bytes(&bytes).expect("read");
    let man_back = back.layers().iter().flat_map(|l| l.objects_at(0).to_vec()).find(|o| o.instance().is_some()).expect("the man");
    assert_eq!(man_back.blend, Blend::Multiply);
    assert_eq!(man_back.instance().unwrap().placed_as, Some(SymbolKind::Graphic));
    assert_eq!(man_back.filters.len(), man.filters.len(), "{:?}", report.unsupported);
    for (a, b) in man.filters.iter().zip(&man_back.filters) {
        assert_eq!(a.enabled, b.enabled);
        assert_eq!(a.label(), b.label());
        // To the digits the file keeps.
        assert!((a.kind.reach() - b.kind.reach()).abs() < 1e-3, "{a:?}\n{b:?}");
    }

    // And through our own file, exactly.
    let doc = buzz_doc::Document::new(scene.clone());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("men.buzz");
    let mut doc = doc;
    doc.save_as(&path).expect("saved");
    let opened = buzz_doc::Document::open(&path).expect("opened");
    let man_again = opened.scene().layers().iter().flat_map(|l| l.objects_at(0).to_vec()).find(|o| o.instance().is_some()).unwrap();
    assert_eq!(man_again.instance(), man.instance());
    assert_eq!(man_again.filters, man.filters);
}

/// A blurred picture is a blurred picture, not a patch of its average colour;
/// a blur is as wide as it says on a copy scaled up, squashed or turned; and
/// a line with no fill is blurred too.
#[test]
fn a_blur_keeps_the_picture_and_its_own_width() {
    let Ok(mut exporter) = Exporter::new(&GpuPreference::Automatic) else { return };
    let soft = |x: f64, y: f64| Filter::new(FilterKind::Blur { x, y, quality: Quality::Medium });
    let side = |w: f64| Rect::new(0.0, 0.0, w, w);
    let red = Color::from_rgb8(0xC0, 0x50, 0x30);
    let filled = |paint: Paint| {
        let mut shape = ShapeData::filled(side(100.0).to_path(1e-9), red);
        shape.fill = Some(FillSpec { paint, ..FillSpec::solid(red) });
        shape
    };
    // A landscape: sky, ground, a red house and a sun.
    let mut pixels = Vec::new();
    for y in 0..100i32 {
        for x in 0..100i32 {
            let sun = (f64::from(x) - 72.5).powi(2) + (f64::from(y) - 22.5).powi(2) <= 12.5f64.powi(2);
            let house = (15..=45).contains(&x) && (35..=75).contains(&y);
            pixels.extend(if house { [170, 60, 40, 255] } else if sun { [250, 220, 60, 255] } else if y >= 60 { [60, 130, 50, 255] } else { [60, 120, 190, 255] });
        }
    }
    let photo = std::sync::Arc::new(ImageAsset::from_pixels(ImageId(1), "photo", 100, 100, std::sync::Arc::new(pixels)));
    let photo = filled(Paint::Image(Box::new(ImageFill::new(photo, side(100.0)))));
    let mut sun = Gradient::new(
        GradientKind::Radial,
        vec![GradientStop::new(0.0, Color::from_rgb8(0xFF, 0xEE, 0x44)), GradientStop::new(1.0, Color::from_rgb8(0xAA, 0x22, 0x11))],
    );
    sun.transform = Affine::translate((50.0, 50.0)) * Affine::scale(50.0);
    let sun = filled(Paint::Gradient(std::sync::Arc::new(sun)));
    let square = |w: f64| ShapeData::filled(side(w).to_path(1e-9), red);
    let mut line = square(100.0);
    line.fill = None;
    line.stroke = Some(buzz_scene::StrokeSpec::new(red, 4.0));

    let mut wrong = Vec::new();
    let mut check = |name: &str, art: &ShapeData, place: Affine, filter: Filter, wanted: &[((i32, i32), [i32; 3])]| {
        let mut scene = scene_with(Vec::new());
        let layer = scene.layers().iter().find(|l| !l.objects_at(0).is_empty()).unwrap().id;
        let id = scene.next_object_id();
        let mut thing = Object::shape(id, art.clone()).with_transform(Affine::translate((AT as f64, AT as f64)) * place);
        thing.filters = vec![filter];
        scene.update_layer(layer, |l| { l.frames.set_objects(0, vec![std::sync::Arc::new(thing)]); });
        let settings = ExportSettings::scaled(&scene, 1.0);
        let frame = exporter.render(&scene, 0, &settings).expect("renders");
        for ((x, y), want) in wanted {
            let got = pixel(&frame, (AT as i32 + x) as usize, (AT as i32 + y) as usize);
            if (0..3).any(|c| (got[c] - want[c]).abs() > 14) {
                wrong.push(format!("{name} at {x},{y}: {got:?}, Animate {want:?}"));
            }
        }
    };
    let here = Affine::IDENTITY;
    check("a photo", &photo, here, soft(16.0, 16.0), &[((0, 20), [152, 183, 220]), ((30, 60), [168, 60, 40]), ((72, 22), [222, 204, 76]), ((50, 80), [66, 124, 48])]);
    check("a gradient", &sun, here, soft(16.0, 16.0), &[((0, 50), [213, 146, 130]), ((10, 50), [189, 83, 39]), ((50, 50), [239, 202, 57])]);
    let edge = [((-4, 50), [236, 202, 193]), ((0, 50), [222, 162, 145]), ((6, 50), [203, 110, 84])];
    check("as drawn", &square(100.0), here, soft(16.0, 16.0), &edge);
    check("scaled up", &square(30.0), Affine::scale(100.0 / 30.0), soft(16.0, 16.0), &edge);
    check("squashed", &square(100.0), Affine::scale_non_uniform(1.0, 0.3), soft(16.0, 16.0), &[((50, 0), [222, 162, 145]), ((0, 15), [222, 162, 145])]);
    let turned = Affine::rotate(30f64.to_radians()) * Affine::scale_non_uniform(1.0, 0.3);
    check("turned", &square(100.0), turned, soft(16.0, 16.0), &[((36, 25), [210, 131, 108])]);
    check("sideways", &square(100.0), turned, soft(40.0, 0.0), &[((0, 10), [224, 168, 152]), ((30, 20), [216, 147, 128])]);
    // Not from Animate: a line that is no longer sharp, and no longer all red.
    check("a line", &line, here, soft(16.0, 16.0), &[((0, 50), [239, 210, 203]), ((50, 50), [255; 3])]);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Caps, corners and dashes land where Animate puts them (its own pixels, from
/// the same line 80 long and 6 wide), and writing is as heavy as its font.
#[test]
fn lines_end_and_turn_as_in_animate_and_letters_are_not_thickened() {
    use buzz_scene::{StrokeCap, StrokeDash, StrokeEnds, StrokeJoin, StrokeSpec, TextData};
    let Ok(mut exporter) = Exporter::new(&GpuPreference::Automatic) else { return };
    let mut draw = |object: Object| {
        let mut scene = scene_with(Vec::new());
        let layer = scene.layers().iter().find(|l| !l.objects_at(0).is_empty()).unwrap().id;
        scene.update_layer(layer, |l| { l.frames.set_objects(0, vec![std::sync::Arc::new(object)]); });
        let settings = ExportSettings::scaled(&scene, 1.0);
        exporter.render(&scene, 0, &settings).expect("renders")
    };
    let line = |points: &[(f64, f64)], dash: StrokeDash, ends: StrokeEnds| {
        let mut path = buzz_geom::BezPath::new();
        path.move_to(points[0]);
        points[1..].iter().for_each(|p| path.line_to(*p));
        let mut shape = ShapeData::filled(path, Color::BLACK);
        shape.fill = None;
        shape.stroke = Some(StrokeSpec { dash, ends, ..StrokeSpec::new(Color::BLACK, 6.0) });
        Object::shape(buzz_scene::ObjectId(900), shape)
    };
    let row = |f: &Frame, y: usize| {
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for x in 80..400 {
            if pixel(f, x, y)[1] < 128 {
                match runs.last_mut() {
                    Some(r) if r.1 == x => r.1 = x + 1,
                    _ => runs.push((x, x + 1)),
                }
            }
        }
        runs
    };
    let flat = [(100.0, 200.0), (180.0, 200.0)];
    let ends = StrokeEnds::default();
    assert_eq!(row(&draw(line(&flat, StrokeDash::Solid, StrokeEnds { cap: StrokeCap::None, ..ends })), 200), [(100, 180)]);
    assert_eq!(row(&draw(line(&flat, StrokeDash::Solid, StrokeEnds { cap: StrokeCap::Square, ..ends })), 200), [(97, 183)]);
    assert_eq!(row(&draw(line(&flat, StrokeDash::Dashed, StrokeEnds { dash: [12.0, 8.0], ..ends })), 200), [(97, 115), (117, 135), (137, 155), (157, 175)]);
    let bend = [(100.0, 200.0), (180.0, 220.0), (100.0, 250.0)];
    let tip = |f: &Frame| row(f, 220).last().unwrap().1;
    let round = tip(&draw(line(&bend, StrokeDash::Solid, ends)));
    let miter = tip(&draw(line(&bend, StrokeDash::Solid, StrokeEnds { join: StrokeJoin::Miter, miter: 10.0, ..ends })));
    let bevel = tip(&draw(line(&bend, StrokeDash::Solid, StrokeEnds { join: StrokeJoin::Bevel, ..ends })));
    assert!(miter > round + 3 && bevel < round, "miter {miter}, round {round}, bevel {bevel}");

    // The same letters, as text and as the bare outline of a stencil that has
    // nothing beside it to seal against.
    let bars = {
        let mut path = buzz_geom::BezPath::new();
        (0..10).for_each(|i| path.extend(Rect::new(100.0 + 10.0 * f64::from(i), 200.0, 103.0 + 10.0 * f64::from(i), 260.0).to_path(1e-9)));
        ShapeData::filled(path, Color::BLACK)
    };
    let mut writing = Object::shape(buzz_scene::ObjectId(901), bars);
    writing.text = Some(TextData::new("llllllllll", 60.0, None));
    let f = draw(writing);
    let dark: i32 = (95..205).map(|x| 255 - pixel(&f, x, 230)[1]).sum();
    assert!((dark - 10 * 3 * 255).abs() < 10 * 40, "ten bars of 3 came to {}", f64::from(dark) / 255.0);
}
