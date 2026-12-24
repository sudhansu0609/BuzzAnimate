//! Which assets show nothing in the Assets panel, and why: each file listed is
//! drawn as the panel draws it, and its ink is measured. Reads only.
//!
//! ```text
//! cargo run --release -p buzz-app --example asset_blanks -- list.txt out.tsv pictures_dir [copies_dir]
//! ```
//!
//! With `copies_dir`, what was read is also saved there as `<line number>.buzz`.
//!
//! The list holds one `.buzz` or importable (`.fla`, `.swf`...) path a line.
//! Columns: state, share of the panel's picture with ink, frame the panel pictures,
//! objects in the file, path, what the reader said.

use std::io::Write as _;

use buzz_app::asset_index::render_asset;
use buzz_export::{ExportSettings, Exporter};

fn ink(pixels: &[u8]) -> f64 {
    let n = pixels.len() / 4;
    pixels.chunks_exact(4).filter(|p| p[3] > 8).count() as f64 / n.max(1) as f64
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (list, out, pictures, copies) = match args.as_slice() {
        [list, out, pictures] => (list, out, pictures, None),
        [list, out, pictures, copies] => (list, out, pictures, Some(copies)),
        _ => anyhow::bail!("list.txt out.tsv pictures_dir [copies_dir]"),
    };
    std::fs::create_dir_all(pictures)?;
    let mut out = std::fs::File::create(out)?;
    let mut exporter = Exporter::new(&buzz_render::GpuPreference::Automatic)?;
    for (n, path) in std::fs::read_to_string(list)?.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        let file = std::path::Path::new(path);
        let read = if file.extension().is_some_and(|e| e == "buzz") {
            buzz_doc::format::load(file).map(|s| (s, String::new())).map_err(|e| e.to_string())
        } else {
            buzz_app::import::read(file).map(|r| (r.scene, r.summary.replace(['\n', '\t'], " ")))
        };
        let (scene, said) = match read {
            Ok(r) => r,
            Err(e) => {
                writeln!(out, "unreadable\t0\t-\t0\t{path}\t{}", e.replace(['\n', '\t'], " "))?;
                continue;
            }
        };
        if let Some(copies) = copies {
            buzz_doc::format::save(&scene, &std::path::Path::new(copies).join(format!("{n}.buzz")))?;
        }
        let objects: usize = scene
            .layers()
            .iter()
            .chain(scene.library().iter().flat_map(|s| s.layers.iter()))
            .map(|l| (0..l.frames.length()).map(|f| l.objects_at(f).len()).max().unwrap_or(0))
            .sum();
        let Some((img, bounds, _)) = render_asset(&mut exporter, &scene) else {
            writeln!(out, "nothing\t0\t-\t{objects}\t{path}\t{said}")?;
            continue;
        };
        let (mut flat, at) = buzz_app::thumbnails::showing_something(scene.clone());
        flat.edit_document();
        flat.camera_mut().enabled = false;
        let side = bounds.width().max(bounds.height()) * 1.15;
        let c = bounds.center();
        let mut settings = ExportSettings::for_stage(&flat);
        (settings.width, settings.height, settings.transparent) = (192, 192, true);
        settings.region =
            Some(buzz_geom::Rect::new(c.x - side / 2.0, c.y - side / 2.0, c.x + side / 2.0, c.y + side / 2.0));
        let shown = exporter.render(&flat, at, &settings).map(|f| ink(&f.pixels)).unwrap_or(-1.0);
        let any = ink(img.as_raw());
        let state = if any == 0.0 {
            "blank"
        } else if shown == 0.0 {
            "blank-in-panel"
        } else if shown < 0.004 {
            "speck"
        } else {
            "ok"
        };
        writeln!(out, "{state}\t{shown:.5}\t{at}\t{objects}\t{path}\t{said}")?;
        img.save(std::path::Path::new(pictures).join(format!("{n}.png")))?;
    }
    Ok(())
}
