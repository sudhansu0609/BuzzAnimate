//! **The writer against the reader.**
//!
//! A `.fla` this program cannot open again is a `.fla` nobody should trust
//! Animate with, so every test here writes a document and reads it back
//! through `buzz_import_xfl` — the same parser that reads Adobe's own files,
//! which has been tested against them. It is the strongest check available
//! without Animate itself, and it catches the failure that matters most: a
//! file that opens *empty*.

use super::*;
use buzz_geom::{Point, Rect, Shape as _};
use buzz_scene::{LayerKind, ShapeData};

fn square(x: f64, y: f64, size: f64) -> buzz_geom::BezPath {
    Rect::new(x, y, x + size, y + size).to_path(1e-9)
}

/// Write, then read back with the importer.
fn round_trip(scene: &Scene) -> (Scene, FlaReport) {
    let (bytes, report) = fla_bytes(scene).expect("the document should write");
    let (back, import) =
        buzz_import_xfl::import_fla_bytes(&bytes).expect("and read back as a .fla");
    assert!(
        // A hidden layer is mentioned on the way in, and nothing is lost.
        import.unsupported.iter().all(|note| note.starts_with("hidden layer")),
        "the importer had trouble with our own file: {:?}",
        import.unsupported
    );
    (back, report)
}

#[test]
fn an_empty_document_writes_a_file_that_opens() {
    let scene = Scene::default();
    let (back, _) = round_trip(&scene);
    assert_eq!(
        back.stage().size.width,
        scene.stage().size.width,
        "the stage should come back the size it went out"
    );
}

/// The stage's own properties, which everything else is drawn against.
#[test]
fn the_stage_survives() {
    let mut scene = Scene::default();
    scene.stage_mut().size = buzz_geom::Size::new(1280.0, 720.0);
    scene.stage_mut().frame_rate = 30.0;
    scene.stage_mut().background = Color::from_rgba8(0x20, 0x30, 0x40, 0xFF);

    let (back, _) = round_trip(&scene);
    assert_eq!(back.stage().size.width, 1280.0);
    assert_eq!(back.stage().size.height, 720.0);
    assert_eq!(back.stage().frame_rate, 30.0);
    assert_eq!(
        back.stage().background.to_rgba8().to_u8_array()[..3],
        [0x20, 0x30, 0x40]
    );
}

/// Artwork has to arrive **where it was** and **the colour it was**. A file
/// that opens with the drawing in the wrong place is the failure this whole
/// module exists to avoid.
#[test]
fn a_shape_keeps_its_place_and_its_colour() {
    let mut scene = Scene::default();
    let layer = scene.add_layer("Art", LayerKind::Normal);
    scene.add_shape(
        layer,
        ShapeData::filled(
            square(120.0, 80.0, 60.0),
            Color::from_rgba8(0xE0, 0x40, 0x60, 0xFF),
        ),
    );

    let (back, _) = round_trip(&scene);
    let objects: Vec<_> = back
        .layers()
        .iter()
        .flat_map(|l| l.objects_at(0).iter().cloned())
        .collect();
    assert_eq!(objects.len(), 1, "one shape out, one shape back");

    let bounds = objects[0].bounds();
    assert!(
        (bounds.x0 - 120.0).abs() < 0.1
            && (bounds.y0 - 80.0).abs() < 0.1
            && (bounds.width() - 60.0).abs() < 0.1,
        "the square came back at {bounds:?}"
    );
}

/// A stroke's dash/dot style survives the round trip — written as
/// `DashedStroke`/`DottedStroke` and read back as the same kind — and a Solid
/// stroke still comes back Solid.
#[test]
fn a_strokes_dash_survives_the_round_trip() {
    for kind in [
        buzz_scene::StrokeDash::Solid,
        buzz_scene::StrokeDash::Dashed,
        buzz_scene::StrokeDash::Dotted,
    ] {
        let mut scene = Scene::default();
        let layer = scene.add_layer("Art", LayerKind::Normal);
        let mut shape = ShapeData::stroked(square(0.0, 0.0, 60.0), Color::BLACK, 2.0);
        shape.stroke.as_mut().unwrap().dash = kind;
        scene.add_shape(layer, shape);

        let (back, _) = round_trip(&scene);
        let stroke = back
            .layers()
            .iter()
            .flat_map(|l| l.objects_at(0).iter())
            .find_map(|o| match &o.kind {
                buzz_scene::ObjectKind::Shape(s) => s.stroke.clone(),
                _ => None,
            })
            .expect("a stroke should have come back");
        assert_eq!(stroke.dash, kind, "{kind:?} should round-trip through the fla");
    }
}

/// So do its caps, corners and dash lengths, as Animate writes them; and a
/// layer under a motion guide comes back following it, whether the file says
/// so on the layer or, as Animate does, only by whom it points at.
#[test]
fn a_strokes_ends_and_a_guided_layer_survive_the_round_trip() {
    use buzz_scene::{StrokeCap, StrokeDash, StrokeEnds, StrokeJoin};
    let looks = [
        (StrokeDash::Solid, StrokeEnds { cap: StrokeCap::None, join: StrokeJoin::Miter, miter: 10.0, dash: [0.0; 2] }),
        (StrokeDash::Solid, StrokeEnds { cap: StrokeCap::Square, join: StrokeJoin::Bevel, ..Default::default() }),
        (StrokeDash::Dashed, StrokeEnds { dash: [12.0, 8.0], ..Default::default() }),
        (StrokeDash::Dotted, StrokeEnds { dash: [0.0, 6.0], ..Default::default() }),
    ];
    for (dash, ends) in looks {
        let mut scene = Scene::default();
        let guided = scene.add_layer("Rider", LayerKind::Guided);
        scene.add_shape(guided, ShapeData::filled(square(0.0, 0.0, 20.0), Color::BLACK));
        let guide = scene.add_layer("Track", LayerKind::Guide);
        let mut shape = ShapeData::stroked(square(0.0, 0.0, 60.0), Color::BLACK, 2.0);
        let stroke = shape.stroke.as_mut().unwrap();
        (stroke.dash, stroke.ends) = (dash, ends);
        scene.add_shape(guide, shape);
        let (back, _) = round_trip(&scene);
        let kinds: Vec<LayerKind> = back.layers().iter().map(|l| l.kind).filter(|k| *k != LayerKind::Normal).collect();
        assert!(kinds.contains(&LayerKind::Guided) && kinds.contains(&LayerKind::Guide), "{kinds:?}");
        let stroke = back
            .layers()
            .iter()
            .flat_map(|l| l.objects_at(0).iter())
            .find_map(|o| match &o.kind {
                buzz_scene::ObjectKind::Shape(s) => s.stroke.clone(),
                _ => None,
            })
            .expect("a stroke should have come back");
        assert_eq!((stroke.dash, stroke.ends.cap, stroke.ends.join, stroke.ends.dash), (dash, ends.cap, ends.join, ends.dash));
        if ends.join == StrokeJoin::Miter {
            assert_eq!(stroke.ends.miter, ends.miter);
        }
    }
}

/// Layer names, order and switches.
#[test]
fn layers_keep_their_names_and_switches() {
    let mut scene = Scene::default();
    let top = scene.add_layer("Top", LayerKind::Normal);
    let bottom = scene.add_layer("Bottom", LayerKind::Normal);
    scene.update_layer(bottom, |l| l.locked = true);
    scene.update_layer(top, |l| l.visible = false);
    for id in [top, bottom] {
        scene.add_shape(id, ShapeData::filled(square(0.0, 0.0, 10.0), Color::WHITE));
    }

    let (back, _) = round_trip(&scene);
    let names: Vec<String> = back.layers().iter().map(|l| l.name.clone()).collect();
    assert!(
        names.contains(&"Top".to_string()) && names.contains(&"Bottom".to_string()),
        "got {names:?}"
    );
    let by_name = |want: &str| {
        back.layers()
            .iter()
            .find(|l| l.name == want)
            .expect("the layer")
            .clone()
    };
    assert!(!by_name("Top").visible, "a hidden layer stays hidden");
    assert!(by_name("Bottom").locked, "a locked layer stays locked");
}

/// **A rigged character stays rigged.** This is the round trip that matters
/// for the work: parenting comes in from Animate, and it has to go back.
#[test]
fn layer_parenting_goes_back_out() {
    let mut scene = Scene::default();
    let body = scene.add_layer("body", LayerKind::Normal);
    let arm = scene.add_layer("arm", LayerKind::Normal);
    scene.add_shape(
        body,
        ShapeData::filled(square(0.0, 0.0, 40.0), Color::WHITE),
    );
    scene.add_shape(
        arm,
        ShapeData::filled(square(50.0, 0.0, 20.0), Color::WHITE),
    );
    scene.update_layer(arm, |l| l.follows = Some(body));

    let (back, _) = round_trip(&scene);
    let find = |want: &str| {
        back.layers()
            .iter()
            .find(|l| l.name == want)
            .expect("the layer")
            .clone()
    };
    let (body, arm) = (find("body"), find("arm"));
    assert_eq!(
        arm.follows,
        Some(body.id),
        "the arm should still follow the body"
    );
}

/// Symbols and the instances that place them.
#[test]
fn a_symbol_and_its_instance_survive() {
    let mut scene = Scene::default();
    let layer = scene.add_layer("Cast", LayerKind::Normal);
    let symbol = scene.add_symbol("Hero", SymbolKind::Graphic, None);
    let inner = scene
        .library()
        .get(symbol)
        .and_then(|s| s.layers.iter().next())
        .map(|l| l.id)
        .expect("a layer inside the symbol");
    let art = scene.next_object_id();
    let art = Object::shape(
        art,
        ShapeData::filled(
            square(0.0, 0.0, 30.0),
            Color::from_rgba8(0x30, 0xC0, 0x60, 0xFF),
        ),
    );
    scene.library_mut().update(symbol, |s| {
        s.layers.update(inner, |l| {
            l.frames.set_objects(0, vec![std::sync::Arc::new(art)]);
        });
    });
    scene.add_instance_at(layer, 0, symbol, Affine::translate((200.0, 140.0)));

    let (back, report) = round_trip(&scene);
    assert_eq!(report.symbols, 1, "one symbol written");
    assert!(
        back.library().find_by_name("Hero").is_some(),
        "the symbol should be in the library that comes back"
    );

    // And the instance is placed where it was put.
    let placed: Vec<_> = back
        .layers()
        .iter()
        .flat_map(|l| l.objects_at(0).iter().cloned())
        .filter(|o| o.instance().is_some())
        .collect();
    assert_eq!(placed.len(), 1, "one instance out, one back");
    let c = placed[0].transform.as_coeffs();
    assert!(
        (c[4] - 200.0).abs() < 0.1 && (c[5] - 140.0).abs() < 0.1,
        "the instance came back at {:?}",
        (c[4], c[5])
    );
}

/// Keyframes and how long they last.
#[test]
fn keyframes_and_their_spans_survive() {
    let mut scene = Scene::default();
    let layer = scene.add_layer("Art", LayerKind::Normal);
    scene.add_shape(
        layer,
        ShapeData::filled(square(0.0, 0.0, 20.0), Color::WHITE),
    );
    scene.edit_layers().update(layer, |l| {
        l.frames.insert_keyframe(10);
        l.frames.insert_frame(20);
    });

    let (back, _) = round_trip(&scene);
    let art = back
        .layers()
        .iter()
        .find(|l| l.name == "Art")
        .expect("the layer");
    let starts: Vec<u32> = art.frames.keyframes().iter().map(|k| k.start).collect();
    assert!(
        starts.contains(&0) && starts.contains(&10),
        "both keyframes should come back, got {starts:?}"
    );
    assert!(
        art.frames.length() >= 20,
        "the span should reach frame 20, got {}",
        art.frames.length()
    );
}

/// **A gradient arrives as a gradient, where it was**: dropped, it left a hole
/// in every sky painted with one.
#[test]
fn a_gradient_survives() {
    let mut scene = Scene::default();
    let layer = scene.add_layer("Art", LayerKind::Normal);
    let gradient =
        buzz_scene::Gradient::linear(Color::WHITE, Color::BLACK, Rect::new(0.0, 0.0, 50.0, 50.0));
    let expected = gradient.transform;
    scene.add_shape(
        layer,
        ShapeData {
            path: square(0.0, 0.0, 50.0),
            fill: Some(buzz_scene::FillSpec {
                paint: buzz_scene::Paint::Gradient(Box::new(gradient).into()),
                rule: buzz_geom::FillMode::NonZero,
                swatch: None,
            }),
            stroke: None,
            blend: buzz_scene::PaintBlend::Normal,
        },
    );

    let (back, report) = round_trip(&scene);
    assert!(report.skipped.is_empty(), "nothing left behind: {:?}", report.skipped);
    let drawn = back.stage_layers().iter().next().expect("the layer").objects_at(0)[0].clone();
    let ObjectKind::Shape(shape) = &drawn.kind else { panic!("a shape") };
    let buzz_scene::Paint::Gradient(came) = &shape.fill.as_ref().expect("a fill").paint else { panic!("a gradient") };
    assert_eq!(came.stops().len(), 2);
    let (a, b) = (came.transform.as_coeffs(), expected.as_coeffs());
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01), "placed at {a:?}, not {b:?}");
}

/// A symbol whose name would be an illegal file name must not write outside
/// `LIBRARY/`, nor produce a package that will not open.
#[test]
fn an_awkward_symbol_name_is_still_written_safely() {
    let mut scene = Scene::default();
    let layer = scene.add_layer("Cast", LayerKind::Normal);
    let symbol = scene.add_symbol("../../etc/passwd", SymbolKind::Graphic, None);
    scene.add_instance_at(layer, 0, symbol, Affine::IDENTITY);

    let (bytes, _) = fla_bytes(&scene).expect("it should still write");
    let reader = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).expect("a readable package");
    for name in reader.file_names() {
        assert!(
            !name.contains(".."),
            "no entry may escape the package: {name}"
        );
    }
}

/// **Our package against one Adobe actually wrote.**
///
/// The round trips above prove our writer against our own reader, which is a
/// permissive one. Animate's is not. This holds the two files side by side and
/// reports what Adobe puts in a `DOMDocument.xml` that we do not — the
/// difference that decides whether Animate opens the file or rejects it.
///
/// A report rather than an assertion, and ignored by default, because it reads
/// a real `.fla` that only exists on a machine with Animate on it:
///
/// ```text
/// cargo test -p buzz-export --lib compare_against_a_real_fla -- --ignored --nocapture
/// ```
///
/// Point `BUZZ_REAL_FLA` at a file, or let it search the usual Animate folders.
#[test]
#[ignore = "reads a real .fla, which only exists on a machine with Animate"]
fn compare_against_a_real_fla() {
    let path = std::env::var_os("BUZZ_REAL_FLA")
        .map(std::path::PathBuf::from)
        .or_else(find_a_real_fla);
    let Some(path) = path else {
        println!("no .fla found to compare against");
        return;
    };
    println!("comparing against {}", path.display());

    let Ok(bytes) = std::fs::read(&path) else {
        println!("could not read it");
        return;
    };
    let Ok(mut archive) = zip::ZipArchive::new(std::io::Cursor::new(&bytes)) else {
        println!("not a package this zip reader can open");
        return;
    };
    let theirs = {
        use std::io::Read as _;
        let Ok(mut entry) = archive.by_name("DOMDocument.xml") else {
            println!("no DOMDocument.xml inside");
            return;
        };
        let mut text = String::new();
        let _ = entry.read_to_string(&mut text);
        text
    };

    // Ours, written from the same document after importing theirs — so the two
    // describe the same film and any difference is the writer's.
    let (scene, _) = buzz_import_xfl::import_fla_bytes(&bytes).expect("we can read it");
    let (ours_bytes, report) = fla_bytes(&scene).expect("and write it back");
    let mut ours_zip =
        zip::ZipArchive::new(std::io::Cursor::new(&ours_bytes)).expect("our own package");
    let ours = {
        use std::io::Read as _;
        let mut entry = ours_zip.by_name("DOMDocument.xml").expect("ours has one");
        let mut text = String::new();
        let _ = entry.read_to_string(&mut text);
        text
    };

    println!("\n{}", report.summary());
    println!("\ntheirs is {} bytes, ours {}", theirs.len(), ours.len());

    let elements = |xml: &str| -> std::collections::BTreeSet<String> {
        let mut out = std::collections::BTreeSet::new();
        let mut rest = xml;
        while let Some(at) = rest.find('<') {
            rest = &rest[at + 1..];
            if rest.starts_with('/') || rest.starts_with('?') || rest.starts_with('!') {
                continue;
            }
            let end = rest
                .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
                .unwrap_or(0);
            if end > 0 {
                out.insert(rest[..end].to_string());
            }
        }
        out
    };
    let attributes = |xml: &str| -> std::collections::BTreeSet<String> {
        let mut out = std::collections::BTreeSet::new();
        for chunk in xml.split('<').skip(1) {
            let Some(tag_end) = chunk.find('>') else {
                continue;
            };
            for piece in chunk[..tag_end].split_whitespace().skip(1) {
                if let Some(name) = piece.split('=').next()
                    && !name.is_empty()
                    && name.chars().all(|c| c.is_alphanumeric() || c == ':')
                {
                    out.insert(name.to_string());
                }
            }
        }
        out
    };

    let (te, oe) = (elements(&theirs), elements(&ours));
    let (ta, oa) = (attributes(&theirs), attributes(&ours));

    println!("\nelements Adobe writes that we do not:");
    for name in te.difference(&oe) {
        println!("  {name}");
    }
    println!("\nelements we write that Adobe does not:");
    for name in oe.difference(&te) {
        println!("  {name}");
    }
    println!("\nattributes Adobe writes that we do not:");
    for name in ta.difference(&oa) {
        println!("  {name}");
    }
    println!("\nattributes we write that Adobe does not:");
    for name in oa.difference(&ta) {
        println!("  {name}");
    }

    println!("\n--- the head of Adobe's, for reference ---");
    for line in theirs.lines().take(24) {
        println!("{line}");
    }
}

/// Any `.fla` on this machine, smallest first so the comparison is readable.
fn find_a_real_fla() -> Option<std::path::PathBuf> {
    let documents = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from)?;
    let root = documents.join("Documents").join("Adobe");
    let mut found: Vec<(u64, std::path::PathBuf)> = Vec::new();
    walk(&root, &mut found, 0);
    found.sort_by_key(|(size, _)| *size);
    found.into_iter().map(|(_, path)| path).next()
}

fn walk(dir: &std::path::Path, out: &mut Vec<(u64, std::path::PathBuf)>, depth: usize) {
    if depth > 6 || out.len() > 400 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, out, depth + 1);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("fla"))
            && let Ok(meta) = entry.metadata()
        {
            out.push((meta.len(), path));
        }
    }
}

/// An instance's colour effect is written as `<color>` and read back.
#[test]
fn an_instances_colour_effect_survives() {
    use buzz_scene::ColorTransform;
    let cases = [
        ColorTransform::brightness(-0.5),
        ColorTransform::brightness(0.5),
        ColorTransform::tint(Color::from_rgba8(255, 0, 0, 255), 0.5),
        ColorTransform::alpha(0.3),
        ColorTransform { multiply: [0.5, 0.8, 1.0, 0.6], add: [0.1, 0.0, -0.2, 0.0] },
    ];
    for fx in cases {
        let mut scene = Scene::default();
        let layer = scene.add_layer("Cast", LayerKind::Normal);
        let symbol = scene.add_symbol("Hero", SymbolKind::Graphic, None);
        let id = scene
            .add_instance_at(layer, 0, symbol, Affine::IDENTITY)
            .unwrap();
        scene.update_object_at(0, id, |o| {
            if let ObjectKind::Instance(i) = &mut o.kind {
                i.color = fx;
            }
        });
        let (bytes, _) = fla_bytes(&scene).expect("writes");
        let (back, _) = buzz_import_xfl::import_fla_bytes(&bytes).expect("reads");
        let got = back
            .layers()
            .iter()
            .flat_map(|l| l.objects_at(0).iter().cloned())
            .find_map(|o| o.instance().map(|i| i.color))
            .expect("an instance came back");
        for k in 0..4 {
            assert!((got.multiply[k] - fx.multiply[k]).abs() < 1e-3, "{fx:?} -> {got:?}");
            assert!((got.add[k] - fx.add[k]).abs() < 1e-2, "{fx:?} -> {got:?}");
        }
    }
}

// ---- XML-level tests: what the writer puts in the files --------------------
//
// The round trip proves the reader agrees with the writer; these pin the
// attribute names and values Animate itself looks for, which a reader that
// shares our own assumptions could not catch.

/// One entry of the package as text.
fn entry(bytes: &[u8], name: &str) -> String {
    use std::io::Read as _;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a zip");
    let mut file = zip.by_name(name).unwrap_or_else(|_| panic!("no {name} in package"));
    let mut text = String::new();
    file.read_to_string(&mut text).expect("utf-8 text");
    text
}

fn entry_names(bytes: &[u8]) -> Vec<String> {
    let zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a zip");
    zip.file_names().map(str::to_string).collect()
}

fn dom(scene: &Scene) -> String {
    let (bytes, _) = fla_bytes(scene).expect("writes");
    entry(&bytes, "DOMDocument.xml")
}

/// A scene with one normal layer holding a square at frame 0.
fn one_layer(name: &str) -> (Scene, buzz_scene::LayerId) {
    let mut scene = Scene::default();
    let layer = scene.add_layer(name, LayerKind::Normal);
    scene.add_shape(layer, ShapeData::filled(square(0.0, 0.0, 10.0), Color::WHITE));
    (scene, layer)
}

/// Pins the package layout: Animate recognises an XFL package by its
/// metadata entry and `DOMDocument.xml`; a missing one means "not a .fla".
#[test]
fn the_package_has_the_entries_animate_looks_for() {
    let mut scene = Scene::default();
    scene.add_symbol("Hero", SymbolKind::Graphic, None);
    let (bytes, _) = fla_bytes(&scene).unwrap();
    let names = entry_names(&bytes);
    for want in ["META-INF/metadata.xml", "DOMDocument.xml", "LIBRARY/Hero.xml"] {
        assert!(names.iter().any(|n| n == want), "missing {want} in {names:?}");
    }
}

/// Pins the root element's stage attributes (size, rate, background) and the
/// identifying GUID attributes Animate uses to accept the file.
#[test]
fn the_document_header_carries_stage_and_identity() {
    let mut scene = Scene::default();
    scene.stage_mut().size = buzz_geom::Size::new(640.0, 360.5);
    scene.stage_mut().frame_rate = 12.0;
    scene.stage_mut().background = Color::from_rgba8(0x11, 0x22, 0x33, 0xFF);
    let xml = dom(&scene);
    assert!(xml.contains("xmlns=\"http://ns.adobe.com/xfl/2008/\""));
    assert!(xml.contains("width=\"640\""), "{xml}");
    assert!(xml.contains("height=\"360.5\""));
    assert!(xml.contains("frameRate=\"12\""));
    assert!(xml.contains("backgroundColor=\"#112233\""));
    assert!(xml.contains("filetypeGUID=\""));
    assert!(xml.contains("fileGUID=\""));
}

/// Pins determinism: ids and GUIDs derive from content, so exporting the same
/// scene twice gives identical bytes of XML (diffable, cache-friendly).
#[test]
fn exporting_twice_gives_the_same_xml() {
    let (scene, _) = one_layer("Art");
    assert_eq!(dom(&scene), dom(&scene));
}

/// Pins layer switches and the layer type attributes Animate reads.
#[test]
fn layer_attributes_are_written() {
    let mut scene = Scene::default();
    let hidden = scene.add_layer("Ghost", LayerKind::Normal);
    scene.add_layer("Frame", LayerKind::Mask);
    scene.add_layer("Guide", LayerKind::Guide);
    scene.add_layer("Group", LayerKind::Folder);
    scene.edit_layers().update(hidden, |l| {
        l.visible = false;
        l.locked = true;
    });
    let xml = dom(&scene);
    assert!(xml.contains("name=\"Ghost\""));
    let ghost = xml.lines().find(|l| l.contains("name=\"Ghost\"")).unwrap();
    assert!(ghost.contains("visible=\"false\"") && ghost.contains("locked=\"true\""), "{ghost}");
    let line = |n: &str| xml.lines().find(|l| l.contains(&format!("name=\"{n}\""))).unwrap().to_string();
    assert!(line("Frame").contains("layerType=\"mask\""));
    assert!(line("Guide").contains("layerType=\"guide\""));
    let folder = line("Group");
    assert!(folder.contains("layerType=\"folder\"") && folder.trim_end().ends_with("/>"), "{folder}");
}

/// Pins that a masked layer under a mask names the mask by index rather than
/// carrying `layerType="masked"` (which Animate ignores, opening it unmasked).
#[test]
fn a_masked_layer_points_at_its_mask() {
    let mut scene = Scene::default();
    let masked = scene.add_layer("Under", LayerKind::Masked);
    let mask = scene.add_layer("Hole", LayerKind::Mask);
    let _ = (masked, mask);
    let xml = dom(&scene);
    let under = xml.lines().find(|l| l.contains("name=\"Under\"")).unwrap();
    assert!(!under.contains("layerType"), "{under}");
    assert!(under.contains("parentLayerIndex=\""), "{under}");
}

/// Pins that an inverse mask is downgraded to an ordinary mask and the loss
/// is reported, rather than silently written as something else.
#[test]
fn an_inverse_mask_is_written_as_a_mask_and_reported() {
    let mut scene = Scene::default();
    scene.add_layer("Inv", LayerKind::InverseMask);
    let (bytes, report) = fla_bytes(&scene).unwrap();
    let xml = entry(&bytes, "DOMDocument.xml");
    let line = xml.lines().find(|l| l.contains("name=\"Inv\"")).unwrap();
    assert!(line.contains("layerType=\"mask\""));
    assert!(report.skipped.iter().any(|s| s.contains("inverse mask")), "{:?}", report.skipped);
}

/// Pins that a layer name with XML metacharacters is escaped; an unescaped
/// `"` would produce a file no XML parser accepts.
#[test]
fn layer_names_are_xml_escaped() {
    let (scene, _) = one_layer("A&B <\"x\">");
    let xml = dom(&scene);
    assert!(xml.contains("name=\"A&amp;B &lt;&quot;x&quot;&gt;\""), "{xml}");
}

/// Pins keyframe indices and durations: duration is the span up to the next
/// key (or the layer end), and is omitted when one frame long.
#[test]
fn keyframes_write_index_and_duration() {
    let (mut scene, layer) = one_layer("Art");
    scene.edit_layers().update(layer, |l| {
        l.frames.insert_keyframe(4);
        l.frames.insert_frame(9);
    });
    let xml = dom(&scene);
    let frames: Vec<&str> = xml.lines().filter(|l| l.contains("<DOMFrame ")).collect();
    // The default layer has its own frame; find ours by index.
    assert!(frames.iter().any(|l| l.contains("index=\"0\"") && l.contains("duration=\"4\"")), "{frames:?}");
    assert!(frames.iter().any(|l| l.contains("index=\"4\"") && l.contains("duration=\"6\"")), "{frames:?}");
}

/// Pins that a frame label is written as the frame's `name`.
#[test]
fn a_frame_label_becomes_the_frame_name() {
    let (mut scene, layer) = one_layer("Art");
    scene.edit_layers().update(layer, |l| {
        l.frames.keyframes_mut()[0].label = Some("intro".into());
    });
    assert!(dom(&scene).contains("name=\"intro\""));
}

/// Pins the classic tween attributes: `tweenType="motion"` on the starting
/// key, the negated ease slider as `acceleration`, and whole extra turns.
#[test]
fn a_classic_tween_writes_type_ease_and_rotation() {
    let (mut scene, layer) = one_layer("Art");
    scene.edit_layers().update(layer, |l| {
        l.frames.insert_keyframe(10);
        let mut t = buzz_scene::Tween::classic();
        t.easing = buzz_scene::Easing::Strength(50.0);
        t.extra_rotations = -2;
        l.frames.set_tween(0, t);
    });
    let xml = dom(&scene);
    let start = xml
        .lines()
        .find(|l| l.contains("<DOMFrame ") && l.contains("tweenType"))
        .expect("a tweened frame");
    assert!(start.contains("tweenType=\"motion\""), "{start}");
    assert!(start.contains("acceleration=\"-50\""), "ease out 50 is acceleration -50: {start}");
    assert!(start.contains("motionTweenRotate=\"counter-clockwise\""), "{start}");
    assert!(start.contains("motionTweenRotateTimes=\"2\""), "{start}");
    assert!(start.contains("keyMode=\"22017\""), "{start}");
}

/// Pins that a tween on the layer's last key (nothing to tween to) is not
/// written; Animate draws such a tween as broken.
#[test]
fn a_tween_with_no_next_key_is_dropped() {
    let (mut scene, layer) = one_layer("Art");
    scene.edit_layers().update(layer, |l| {
        l.frames.set_tween(0, buzz_scene::Tween::classic());
    });
    let xml = dom(&scene);
    assert!(!xml.contains("tweenType=\"motion\""), "{xml}");
}

/// Pins shape tweens (`tweenType="shape"` with its own keyMode) and that a
/// cubic-Bezier ease goes out as a CustomEase of 1+3n points.
#[test]
fn a_shape_tween_and_a_custom_ease_are_written() {
    let (mut scene, layer) = one_layer("Art");
    scene.edit_layers().update(layer, |l| {
        l.frames.insert_keyframe(6);
        let mut t = buzz_scene::Tween::default();
        t.kind = buzz_scene::TweenKind::Shape;
        t.easing = buzz_scene::Easing::CubicBezier { x1: 0.25, y1: 0.1, x2: 0.25, y2: 1.0 };
        l.frames.set_tween(0, t);
    });
    let xml = dom(&scene);
    assert!(xml.contains("tweenType=\"shape\""));
    assert!(xml.contains("keyMode=\"17922\""));
    assert!(xml.contains("hasCustomEase=\"true\""));
    assert!(xml.contains("<CustomEase target=\"all\">"));
    let points = xml.matches("<Point").count();
    assert_eq!(points, 4, "one cubic segment is four points: {xml}");
    assert!(xml.contains("<Point x=\"0.25\" y=\"0.1\"/>"));
}

/// Pins the easing-curve fit for the slider: 1+3n points from (0,0) to (1,1).
#[test]
fn easing_points_for_the_slider_run_corner_to_corner() {
    let pts = easing_points(buzz_scene::Easing::Strength(80.0));
    assert_eq!(pts.len(), 13);
    assert_eq!((pts[0].x, pts[0].y), (0.0, 0.0));
    let last = pts.last().unwrap();
    assert!((last.x - 1.0).abs() < 1e-9 && (last.y - 1.0).abs() < 1e-6);
}

/// Pins an instance's element: library path, symbol type, graphic playback
/// attributes (loop mode, first frame) and the matrix.
#[test]
fn an_instance_writes_its_symbol_playback_and_matrix() {
    let mut scene = Scene::default();
    let layer = scene.add_layer("Cast", LayerKind::Normal);
    let symbol = scene.add_symbol("Walker", SymbolKind::Graphic, None);
    let id = scene
        .add_instance_at(layer, 0, symbol, Affine::translate((12.5, -3.0)))
        .unwrap();
    scene.update_object_at(0, id, |o| {
        if let ObjectKind::Instance(i) = &mut o.kind {
            i.first_frame = 3;
            i.last_frame = Some(7);
            i.loop_mode = buzz_scene::LoopMode::PlayOnce;
        }
    });
    let xml = dom(&scene);
    let line = xml.lines().find(|l| l.contains("<DOMSymbolInstance")).unwrap();
    assert!(line.contains("libraryItemName=\"Walker\""), "{line}");
    assert!(line.contains("symbolType=\"graphic\""));
    assert!(line.contains("loop=\"play once\""));
    assert!(line.contains("firstFrame=\"3\" lastFrame=\"7\""));
    assert!(xml.contains("tx=\"12.5\"") && xml.contains("ty=\"-3\""), "{xml}");
    let (back, _) = round_trip(&scene);
    let placed = back.layers().iter().next().unwrap().objects_at(0)[0].instance().unwrap().clone();
    assert_eq!((placed.first_frame, placed.last_frame), (3, Some(7)), "and Animate's Last comes back in");
}

/// Pins that movie clips and buttons do not get graphic-only playback
/// attributes, and that their symbol type names are Animate's.
#[test]
fn movie_clips_and_buttons_have_no_loop_attribute() {
    let mut scene = Scene::default();
    let layer = scene.add_layer("Cast", LayerKind::Normal);
    for (name, kind, word) in [("Clip", SymbolKind::MovieClip, "movie clip"), ("Btn", SymbolKind::Button, "button")] {
        let s = scene.add_symbol(name, kind, None);
        scene.add_instance_at(layer, 0, s, Affine::IDENTITY);
        let _ = word;
    }
    let xml = dom(&scene);
    let clip = xml.lines().find(|l| l.contains("libraryItemName=\"Clip\"")).unwrap();
    let btn = xml.lines().find(|l| l.contains("libraryItemName=\"Btn\"")).unwrap();
    assert!(clip.contains("symbolType=\"movie clip\"") && !clip.contains("loop="), "{clip}");
    assert!(btn.contains("symbolType=\"button\"") && !btn.contains("loop="), "{btn}");
}

/// Pins the sync-to-root rewrite: a looping graphic locked to the stage and
/// keyed at frame N starts at `first_frame + N` wrapped into its length, since
/// Animate has no such lock.
#[test]
fn a_synced_looping_instance_starts_on_its_frame_offset() {
    let mut scene = Scene::default();
    let layer = scene.add_layer("Cast", LayerKind::Normal);
    let symbol = scene.add_symbol("Mouth", SymbolKind::Graphic, None);
    let inner = scene.library().get(symbol).unwrap().layers.iter().next().unwrap().id;
    scene.library_mut().update(symbol, |s| {
        s.layers.update(inner, |l| {
            l.frames.insert_frame(4); // length 5
        });
    });
    let length = scene.library().get(symbol).unwrap().length();
    assert!(length >= 2, "symbol length {length}");
    scene.edit_layers().update(layer, |l| {
        l.frames.insert_keyframe(3);
    });
    let id = scene.add_instance_at(layer, 3, symbol, Affine::IDENTITY).unwrap();
    scene.update_object_at(3, id, |o| {
        if let ObjectKind::Instance(i) = &mut o.kind {
            i.sync_to_root = true;
        }
    });
    let xml = dom(&scene);
    let lines = xml.lines().filter(|l| l.contains("<DOMSymbolInstance")).collect::<Vec<_>>();
    assert_eq!(lines.len(), 1, "{xml}");
    let want = 3 % length;
    if want > 0 {
        assert!(lines[0].contains(&format!("firstFrame=\"{want}\"")), "{lines:?}");
    } else {
        assert!(!lines[0].contains("firstFrame"), "{lines:?}");
    }
}

/// Pins colour effects: the named effects use Animate's attribute names.
#[test]
fn colour_effects_use_animates_attribute_names() {
    use buzz_scene::ColorTransform;
    let cases = [
        (ColorTransform::brightness(0.5), "brightness=\"0.5\""),
        (ColorTransform::alpha(0.25), "alphaMultiplier=\"0.25\""),
        (ColorTransform::tint(Color::from_rgba8(255, 0, 0, 255), 0.5), "tintColor=\"#FF0000\""),
    ];
    for (fx, want) in cases {
        let xml = color_xml(&fx, 0);
        assert!(xml.contains("<color>") && xml.contains(want), "{want} not in {xml}");
    }
    assert_eq!(color_xml(&ColorTransform::default(), 0), "", "identity writes nothing");
}

/// Pins that nested symbols are written as separate library entries, with the
/// outer symbol's timeline referencing the inner by library path.
#[test]
fn nested_symbols_reference_each_other_by_library_path() {
    let mut scene = Scene::default();
    let inner = scene.add_symbol("Eye", SymbolKind::Graphic, Some("Face/Parts"));
    let outer = scene.add_symbol("Head", SymbolKind::MovieClip, None);
    let outer_layer = scene.library().get(outer).unwrap().layers.iter().next().unwrap().id;
    let obj = scene.next_object_id();
    scene.library_mut().update(outer, |s| {
        s.layers.update(outer_layer, |l| {
            l.frames.set_objects(0, vec![std::sync::Arc::new(Object::instance_of(obj, inner))]);
        });
    });
    let (bytes, report) = fla_bytes(&scene).unwrap();
    assert_eq!(report.symbols, 2);
    let names = entry_names(&bytes);
    assert!(names.iter().any(|n| n == "LIBRARY/Face/Parts/Eye.xml"), "{names:?}");
    let head = entry(&bytes, "LIBRARY/Head.xml");
    assert!(head.contains("symbolType=\"movie clip\""));
    assert!(head.contains("libraryItemName=\"Face/Parts/Eye\""), "{head}");
    let doc = entry(&bytes, "DOMDocument.xml");
    assert!(doc.contains("<DOMFolderItem name=\"Face\""));
    assert!(doc.contains("<DOMFolderItem name=\"Face/Parts\""));
    assert!(doc.contains("<Include href=\"Face/Parts/Eye.xml\""));

    // And it round-trips: both symbols come back.
    let (back, _) = round_trip(&scene);
    assert!(back.library().find_by_name("Head").is_some());
    assert!(back.library().find_by_name("Eye").is_some());
}

/// Pins library path uniqueness, ignoring case: two symbols with one name
/// must not share a `LIBRARY/` entry (the package would be unwritable).
#[test]
fn symbols_with_colliding_names_get_distinct_entries() {
    let mut scene = Scene::default();
    scene.library_mut().insert(Symbol::new(buzz_scene::SymbolId(9001), "Dup", SymbolKind::Graphic));
    scene.library_mut().insert(Symbol::new(buzz_scene::SymbolId(9002), "dup", SymbolKind::Graphic));
    let (bytes, report) = fla_bytes(&scene).expect("must not fail on a duplicate zip entry");
    assert_eq!(report.symbols, 2);
    let n = entry_names(&bytes).iter().filter(|n| n.to_lowercase().starts_with("library/dup")).count();
    assert_eq!(n, 2);
}

/// Pins sound export: a WAV is stored under LIBRARY/, indexed in `<media>`,
/// and a keyframe's sound sets the sync, loop, trim and volume attributes.
#[test]
fn a_sound_is_stored_indexed_and_attached_to_its_frame() {
    // A minimal valid 16-bit mono PCM WAV with 4 samples.
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36u32 + 8).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&44100u32.to_le_bytes());
    wav.extend_from_slice(&88200u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&8u32.to_le_bytes());
    wav.extend_from_slice(&[0u8; 8]);

    let (mut scene, layer) = one_layer("Sfx");
    let sound = scene.add_sound("Boom", std::sync::Arc::new(wav), "wav", 44100, 1, 4);
    let mut r = buzz_scene::SoundRef::stream(sound);
    r.loops = 0;
    r.volume = 0.5;
    r.trim_start = 0.5;
    assert!(scene.set_frame_sound(layer, 0, Some(r)));

    let (bytes, report) = fla_bytes(&scene).unwrap();
    assert!(!report.skipped.iter().any(|s| s.contains("sound")), "{:?}", report.skipped);
    assert!(entry_names(&bytes).iter().any(|n| n == "LIBRARY/Boom.wav"));
    let xml = entry(&bytes, "DOMDocument.xml");
    assert!(xml.contains("<DOMSoundItem name=\"Boom\"") && xml.contains("href=\"Boom.wav\""), "{xml}");
    assert!(xml.contains("format=\"44kHz 16bit Mono\""), "{xml}");
    let frame = xml.lines().find(|l| l.contains("soundName=")).expect("a sound frame");
    assert!(frame.contains("soundName=\"Boom\""));
    assert!(frame.contains("soundSync=\"stream\""));
    assert!(frame.contains("soundLoopMode=\"loop\" soundLoop=\"32767\""));
    assert!(frame.contains("inPoint44=\"22050\""));
    assert!(frame.contains("soundEffect=\"custom\""));
    assert!(xml.contains("level0=\"16384\""), "half volume is 16384 of 32768");
}

/// Pins that a sound in a format Animate cannot import is reported, not
/// silently written as a broken media item.
#[test]
fn an_unsupported_sound_is_reported_not_written() {
    let (mut scene, _) = one_layer("Sfx");
    scene.add_sound("Odd", std::sync::Arc::new(vec![1, 2, 3, 4]), "ogg", 44100, 2, 1);
    let (bytes, report) = fla_bytes(&scene).unwrap();
    assert!(report.skipped.iter().any(|s| s.contains("neither WAV nor MP3")));
    assert!(!entry_names(&bytes).iter().any(|n| n.contains("Odd")));
    assert!(!entry(&bytes, "DOMDocument.xml").contains("DOMSoundItem"));
}

/// Pins the small formatting helpers the XML depends on.
#[test]
fn number_hex_and_escape_helpers() {
    assert_eq!(number(3.0), "3");
    assert_eq!(number(-0.5), "-0.5");
    assert_eq!(number(1.0 / 3.0), "0.333333");
    assert_eq!(number(f64::NAN), "0");
    assert_eq!(hex(Color::from_rgba8(0, 15, 255, 255)), "#000FFF");
    assert_eq!(escape("a&b<c>\"'"), "a&amp;b&lt;c&gt;&quot;&apos;");
}

/// Pins that symbol names cannot climb out of `LIBRARY/` or contain
/// characters a file system rejects.
#[test]
fn file_names_are_made_safe() {
    assert_eq!(file_name("a/b\\c:d"), "a_b_c_d");
    assert_eq!(file_name("../evil"), "_/evil".replace('/', "_"));
    assert_eq!(file_name("   "), "Symbol");
    assert_eq!(file_name(".hidden"), "hidden");
}

/// Pins the report: counts, summary wording and de-duplicated skips.
#[test]
fn the_report_counts_and_summarises() {
    let mut r = FlaReport { symbols: 1, objects: 1, skipped: vec![] };
    assert_eq!(r.summary(), "Exported 1 object and 1 symbol");
    r.skip("gradients");
    r.skip("gradients");
    r.objects = 3;
    assert_eq!(r.skipped.len(), 1);
    assert!(r.summary().starts_with("Exported 3 objects and 1 symbol"));
    assert!(r.summary().contains("not carried: gradients"));
}

/// Pins the export-to-disk wrapper writing a file the importer opens, using
/// only the system temp dir.
#[test]
fn export_fla_writes_a_file_that_reads_back() {
    let (scene, _) = one_layer("Art");
    let dir = std::env::temp_dir().join(format!("buzz_xfl_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("out.fla");
    let report = export_fla(&scene, &path).unwrap();
    assert!(report.objects >= 1);
    let bytes = std::fs::read(&path).unwrap();
    assert!(buzz_import_xfl::import_fla_bytes(&bytes).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
    // A path in a missing directory is an Io error naming the path.
    let bad = dir.join("nope").join("x.fla");
    assert!(matches!(export_fla(&scene, &bad), Err(FlaError::Io { .. })));
}
