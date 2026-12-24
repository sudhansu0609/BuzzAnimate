//! Several frames of several documents to PNGs, with how long each took: what
//! two builds are compared with.
//!
//! ```text
//! cargo run --release -p buzz-export --example shots -- out_dir how_many film.buzz...
//! ```

use anyhow::{Context, Result};
use buzz_export::{ExportSettings, Exporter};
use buzz_render::GpuPreference;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let out = std::path::PathBuf::from(args.next().context("out dir")?);
    let count: u32 = args.next().context("how many frames")?.parse()?;
    std::fs::create_dir_all(&out)?;
    let mut exporter = Exporter::new(&GpuPreference::Automatic)?;
    for (n, path) in args.enumerate() {
        let doc = match buzz_doc::Document::open(&path) {
            Ok(d) => d,
            Err(e) => {
                println!("{n}\t-\tcannot open {path}: {e}");
                continue;
            }
        };
        let scene = doc.scene();
        let total = scene.frame_count().max(1);
        let settings = ExportSettings::scaled(scene, 1.0);
        for i in 0..count {
            let frame = (u64::from(total) * u64::from(2 * i + 1) / u64::from(2 * count)) as u32;
            let started = std::time::Instant::now();
            match exporter.render(scene, frame, &settings) {
                Ok(f) => {
                    println!("{n}\t{frame}\t{:.0}\t{path}", started.elapsed().as_secs_f64() * 1e3);
                    std::fs::write(out.join(format!("{n}_{frame}.png")), f.to_png()?)?;
                }
                Err(e) => println!("{n}\t{frame}\tfailed: {e}\t{path}"),
            }
        }
    }
    Ok(())
}
