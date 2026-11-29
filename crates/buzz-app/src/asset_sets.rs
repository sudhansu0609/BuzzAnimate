//! **Sets from the user's own assets** (AS3): the placing half. The plan —
//! which pieces, where, why — is `buzz_ai::asset_sets::plan_set`; this loads
//! each chosen record (the whole asset, or only one symbol or one part inside
//! it: AS4), places it with the same merge the Assets panel uses, scales it
//! onto its line (or over the stage, for a sky or a room), gives its layers
//! their depth and puts them in the stack behind everything already staged.
//!
//! Used by the episode builder (`episode::build_scene`, when the casting gives
//! no `background`/`scenery` or says `"scenery": "assets"`), the Story panel's
//! Set the scene and Direct (with **Use my assets** on), and the agent's
//! `dress_set_from_assets`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use buzz_ai::asset_index::{self as ai_index, AssetIndex, AssetKind, IndexRecord};
use buzz_ai::asset_sets::{self as sets, SetPiece, SetPlan, SetQuery, SetRole};
use buzz_doc::AssetLibrary;
use buzz_geom::Rect;
use buzz_scene::{LayerId, Scene, SymbolId};

use crate::episode::{cover, place_scene, stand_on, transform_layers};

/// A record's colour for the planner's colour gate (AS5): measured from its
/// cached thumbnail (no re-render), once per thumbnail per run, kept in
/// memory only — the index file is never written here.
fn record_swatch(root: &Path, record: &IndexRecord) -> Option<sets::Swatch> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static MEMO: OnceLock<Mutex<HashMap<PathBuf, Option<sets::Swatch>>>> = OnceLock::new();
    if record.thumb.is_empty() {
        return None;
    }
    let path = root.join(&record.thumb);
    let memo = MEMO.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(known) = memo.lock().ok().and_then(|m| m.get(&path).copied()) {
        return known;
    }
    let swatch = image::open(&path).ok().and_then(|img| sets::thumb_swatch(&img.to_rgba8()));
    if let Ok(mut m) = memo.lock() {
        m.insert(path, swatch);
    }
    swatch
}

/// Whether the library has an asset index (the Assets panel's Arrange by type
/// & style… builds it).
pub fn has_index(library: &AssetLibrary) -> bool {
    library
        .root()
        .is_some_and(|root| AssetIndex::path_in(root).is_file())
}

/// The library's own index, ready for planning (see [`ready`]); `None` when
/// there is none or it holds no records.
pub fn index_for(library: &AssetLibrary) -> Option<AssetIndex> {
    let root = library.root()?;
    load_index_file(&AssetIndex::path_in(root))
}

/// An index read from any file — the library's, or a copy elsewhere (its
/// thumbnails are read from beside it, as `.buzz-index/thumbs/`).
pub fn load_index_file(path: &Path) -> Option<AssetIndex> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut index: AssetIndex = serde_json::from_str(&text).ok()?;
    if index.version != ai_index::INDEX_VERSION || index.records.is_empty() {
        return None;
    }
    let dir: PathBuf = path.parent().map(Path::to_path_buf).unwrap_or_default();
    ready(&mut index, &dir);
    Some(index)
}

/// Measure, from the cached thumbnails under `dir`, the fill of every record
/// the planner might use that an older index has not measured.
pub fn ready(index: &mut AssetIndex, dir: &Path) {
    for r in index.records.iter_mut() {
        let used = matches!(
            r.kind,
            AssetKind::Sky | AssetKind::Interior | AssetKind::House | AssetKind::Shop | AssetKind::Tree | AssetKind::Bush
        );
        if used
            && (r.fill.is_none() || r.tone.is_none())
            && let Some(t) = crate::asset_index::load_thumb(dir, &r.thumb)
        {
            r.fill.get_or_insert_with(|| ai_index::thumb_fill(&t));
            r.tone.get_or_insert_with(|| ai_index::thumb_tone(&t));
        }
    }
}

/// Where the set goes in the stack.
#[derive(Debug, Clone, Copy, Default)]
pub struct SetFrame {
    /// The procedural sky (`staging::build`'s backdrop): a sky piece goes
    /// directly in front of it.
    pub backdrop: Option<LayerId>,
    /// The procedural ground: every other piece goes in front of it (and so
    /// behind anything staged after it).
    pub ground: Option<LayerId>,
}

impl SetFrame {
    /// The layers `Set the Scene` makes, found by name.
    pub fn by_name(scene: &Scene) -> Self {
        let find = |name: &str| scene.stage_layers().iter().find(|l| l.name == name).map(|l| l.id);
        Self { backdrop: find("Sky"), ground: find("Ground") }
    }
}

/// What a dressing did.
#[derive(Debug, Clone, Default)]
pub struct Dressed {
    pub plan: SetPlan,
    /// One line per piece placed: role, name, record, why.
    pub placed: Vec<String>,
    /// Pieces that could not be placed, with why.
    pub failed: Vec<String>,
    /// Every layer the set brought.
    pub layers: Vec<LayerId>,
    /// The front layer of the sky that was placed: procedural scenery laid
    /// as well goes in front of it.
    pub sky_front: Option<LayerId>,
}

impl Dressed {
    /// Nothing from the index was placed except perhaps a sky.
    pub fn needs_procedural(&self) -> bool {
        self.plan.procedural || !self.placed.iter().any(|l| !l.starts_with("sky "))
    }

    /// A one-paragraph summary for a status line or a report.
    pub fn summary(&self) -> String {
        let mut by_role: Vec<(SetRole, Vec<&str>)> = Vec::new();
        for p in &self.plan.pieces {
            if self.failed.iter().any(|f| f.starts_with(&p.id)) {
                continue;
            }
            match by_role.iter_mut().find(|(r, _)| *r == p.role) {
                Some((_, v)) => v.push(&p.name),
                None => by_role.push((p.role, vec![&p.name])),
            }
        }
        let mut s = by_role
            .iter()
            .map(|(r, v)| format!("{}: {}", r.label(), v.join(", ")))
            .collect::<Vec<_>>()
            .join("; ");
        for n in &self.plan.notes {
            s.push_str(&format!(" ({n})"));
        }
        s
    }
}

/// The asset file a record lives in.
fn asset_of<'a>(library: &'a AssetLibrary, rel: &str) -> Option<&'a buzz_doc::Asset> {
    let root = library.root()?;
    library.assets().iter().find(|a| ai_index::relative(root, &a.path) == rel)
}

/// **Load what an index record stands for** (AS4): the whole asset, or only
/// one symbol inside it (with the symbols it needs), or only one part of an
/// asset of loose shapes.
pub fn record_scene(library: &AssetLibrary, record: &IndexRecord) -> Result<Scene, String> {
    let asset = asset_of(library, &record.path).ok_or_else(|| format!("{}: not in the library", record.path))?;
    let scene = library.load(asset).map_err(|e| format!("{}: {e}", record.path))?;
    if let Some(sym) = record.symbol {
        return crate::asset_index::symbol_scene(&scene, SymbolId(sym), &record.name)
            .ok_or_else(|| format!("{}: symbol {sym} is not in it any more", record.path));
    }
    if record.part.is_some() {
        let b = record.bounds;
        return crate::asset_index::part_scene(&scene, Rect::new(b[0], b[1], b[2], b[3]), &record.name)
            .ok_or_else(|| format!("{}: nothing left where part {:?} was", record.path, record.part));
    }
    Ok(scene)
}

/// **What an object draws on the frame it shows**: a symbol is measured by
/// the artwork of the frame its instance shows, not (as `resolved_bounds`
/// does, for hit testing) over every frame — an animated figure that stands
/// up later measured as tall as its standing pose, and a sitting one placed
/// at a height came out a third of the size.
fn drawn_at(scene: &Scene, o: &buzz_scene::Object, elapsed: u32, depth: u32) -> Option<Rect> {
    use buzz_scene::object::transform_rect;
    if !o.visible || depth > 24 {
        return None;
    }
    let usable = |b: Rect| b.width().is_finite() && b.height().is_finite() && (b.width() > 0.0 || b.height() > 0.0);
    match &o.kind {
        buzz_scene::ObjectKind::Instance(i) => {
            let sym = scene.library().get(i.symbol)?;
            let f = i.resolve_frame(sym.kind, elapsed, sym.length().max(1));
            let mut acc: Option<Rect> = None;
            for layer in sym.layers.iter() {
                if !layer.visible || matches!(layer.kind, buzz_scene::LayerKind::Folder | buzz_scene::LayerKind::Mask) {
                    continue;
                }
                let follows = sym.layers.inherited_transform(layer.id, f);
                for c in layer.objects_at(f) {
                    if let Some(b) = drawn_at(scene, c, f, depth + 1) {
                        let b = transform_rect(follows, b);
                        acc = Some(acc.map_or(b, |a| a.union(b)));
                    }
                }
            }
            acc.map(|a| transform_rect(o.transform, a)).filter(|b| usable(*b))
        }
        buzz_scene::ObjectKind::Group(children) => children
            .iter()
            .filter_map(|c| drawn_at(scene, c, elapsed, depth + 1))
            .map(|b| transform_rect(o.transform, b))
            .reduce(|a, b| a.union(b)),
        _ => Some(scene.resolved_bounds(o)).filter(|b| usable(*b)),
    }
}

/// The box round what `layers` draw on frame 0.
fn drawn_box(scene: &Scene, layers: &[LayerId]) -> Option<Rect> {
    let mut acc: Option<Rect> = None;
    for id in layers {
        let Some(layer) = scene.stage_layers().get(*id) else { continue };
        let follows = scene.stage_layers().inherited_transform(*id, 0);
        for o in layer.objects_at(0) {
            if let Some(b) = drawn_at(scene, o, 0, 0) {
                let b = buzz_scene::object::transform_rect(follows, b);
                acc = Some(acc.map_or(b, |a| a.union(b)));
            }
        }
    }
    acc
}

/// Move `layer` to directly in front of `anchor` in the stage stack.
fn put_in_front_of(scene: &mut Scene, layer: LayerId, anchor: LayerId) {
    let (Some(l), Some(a)) = (scene.stage_layer_index(layer), scene.stage_layer_index(anchor)) else {
        return;
    };
    let to = if l < a { a - 1 } else { a };
    scene.reorder_stage_layer(layer, to);
}

/// The set roles whose pieces keep their cast shadow; every other piece is
/// placed with **Cast shadow** off (still lit and tinted).
const SET_PIECES_CAST: &[SetRole] = &[SetRole::Ground];

/// **Place one planned piece.** Returns the layers it brought (front first).
pub fn place_piece(
    scene: &mut Scene,
    library: &AssetLibrary,
    record: &IndexRecord,
    piece: &SetPiece,
    horizon_y: f64,
) -> Result<Vec<LayerId>, String> {
    let incoming = record_scene(library, record)?;
    let placed = place_scene(scene, &incoming);
    let Some(bounds) = drawn_box(scene, &placed.all)
        .or(placed.bounds)
        .filter(|b| b.width() > 0.0 && b.height() > 0.0)
    else {
        for id in &placed.all {
            scene.remove_layer(*id);
        }
        return Err(format!("{}: nothing to draw on its first frame", record.id));
    };
    let stage = scene.stage().stage_rect();
    let t = match piece.role {
        // Over the stage above the horizon (a little past it, under the
        // ground's edge), and a little wider than the stage.
        SetRole::Sky => cover(
            bounds,
            Rect::new(
                stage.x0 - stage.width() * 0.05,
                stage.y0,
                stage.x1 + stage.width() * 0.05,
                horizon_y + stage.height() * 0.04,
            ),
        ),
        SetRole::Room => cover(bounds, stage),
        _ => {
            stand_on(
                bounds,
                stage.height() * piece.height,
                stage.x0 + stage.width() * piece.x,
                stage.y0 + stage.height() * piece.base,
            )
            .0
        }
    };
    transform_layers(scene, &placed.top, t);
    let unlit = piece.role.covers();
    // Set pieces stay lit and tinted but throw no cast shadow (AS5): a hut or
    // a tree far behind the cast laid long dark streaks across the foreground
    // grass.
    let casts_shadow = SET_PIECES_CAST.contains(&piece.role);
    for id in &placed.all {
        scene.update_stage_layer(*id, |l| {
            l.depth = piece.depth;
            if unlit {
                l.unlit = true;
            }
            if !casts_shadow {
                l.casts_shadow = false;
            }
        });
    }
    for (k, id) in placed.top.iter().enumerate() {
        let name = if placed.top.len() == 1 {
            format!("Set {} \u{2014} {}", piece.role.label(), record.name)
        } else {
            format!("Set {} \u{2014} {} {}", piece.role.label(), record.name, k + 1)
        };
        scene.update_stage_layer(*id, |l| l.name = name);
    }
    Ok(placed.all)
}

/// **Dress the set** in `scene` from `index` for `query`: plan it, place every
/// piece, sky in front of `frame.backdrop`, the rest back to front in front
/// of `frame.ground` (behind anything staged after it), every layer as long
/// as the scene.
pub fn dress_set(
    scene: &mut Scene,
    library: &AssetLibrary,
    index: &AssetIndex,
    query: &SetQuery,
    frame: &SetFrame,
) -> Dressed {
    let stage = scene.stage().stage_rect();
    let root = library.root().map(Path::to_path_buf);
    let colour = |r: &IndexRecord| root.as_deref().and_then(|root| record_swatch(root, r));
    let plan = sets::plan_set_coloured(index, query, stage.width() / stage.height().max(1e-6), &colour);
    let horizon_y = stage.y0 + stage.height() * query.horizon;
    let mut out = Dressed { plan: plan.clone(), ..Default::default() };
    let mut rows_anchor = frame.ground.or(frame.backdrop);
    // Each piece's layers (front first), in the order placed (back first).
    let mut blocks: Vec<Vec<LayerId>> = Vec::new();
    for piece in &plan.pieces {
        let Some(record) = index.records.iter().find(|r| r.id == piece.id) else {
            out.failed.push(format!("{}: not in the index", piece.id));
            continue;
        };
        match place_piece(scene, library, record, piece, horizon_y) {
            Ok(layers) => {
                // Back-most first, each in front of the last: the block keeps
                // its own order and lands directly in front of the anchor.
                let anchor = if piece.role == SetRole::Sky { frame.backdrop } else { rows_anchor };
                if let Some(mut a) = anchor {
                    for id in layers.iter().rev() {
                        put_in_front_of(scene, *id, a);
                        a = *id;
                    }
                    if piece.role == SetRole::Sky {
                        out.sky_front = Some(a);
                    } else {
                        rows_anchor = Some(a);
                    }
                }
                out.placed.push(format!(
                    "{} \u{2014} {} ({}) \u{2014} {}",
                    piece.role.label(),
                    piece.name,
                    piece.id,
                    piece.why
                ));
                out.layers.extend(layers.iter().copied());
                blocks.push(layers);
            }
            Err(e) => out.failed.push(format!("{}: {e}", piece.id)),
        }
    }
    // No staged sky or ground to stand in front of: the whole set goes to
    // the very back, behind everything already there, in its own order.
    if frame.ground.is_none() && frame.backdrop.is_none() {
        for block in blocks.iter().rev() {
            for id in block {
                let last = scene.stage_layers().len().saturating_sub(1);
                scene.reorder_stage_layer(*id, last);
            }
        }
    }
    // As long as the scene, so nothing vanishes after frame one.
    let last = scene.frame_count().saturating_sub(1);
    let ours: HashSet<LayerId> = out.layers.iter().copied().collect();
    for id in ours {
        scene.update_stage_layer(id, |l| {
            if l.frames.length() <= last {
                l.frames.insert_frame(last);
            }
        });
    }
    out
}

/// A word's plain singular form, lower case: `glasses` → `glass`.
fn prop_stem(w: &str) -> String {
    let w = w.to_lowercase();
    if w.len() > 4 && ["sses", "shes", "ches", "xes"].iter().any(|e| w.ends_with(e)) {
        w[..w.len() - 2].to_string()
    } else if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") {
        w[..w.len() - 1].to_string()
    } else {
        w
    }
}

fn prop_words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !matches!(w.to_lowercase().as_str(), "a" | "an" | "the" | "of" | "and" | "with"))
        .map(prop_stem)
        .collect()
}

/// About how tall a prop stands next to a person (1.0), by its head word.
fn prop_height(head: &str, kind: AssetKind) -> f64 {
    let m = match head {
        "glass" | "cup" | "watch" | "wristwatch" | "bowl" | "lota" => 0.12,
        "kettle" | "pot" | "newspaper" | "book" | "bottle" | "lantern" | "lamp" => 0.2,
        "bag" | "jhola" | "sack" | "basket" | "bucket" | "box" | "stool" => 0.3,
        "bench" | "table" | "charpai" | "khatiya" | "machan" => 0.32,
        "chair" | "cart" | "drum" => 0.55,
        "cycle" | "bicycle" | "door" => 0.65,
        _ => match kind {
            AssetKind::Furniture => 0.4,
            AssetKind::Vehicle => 0.8,
            AssetKind::Animal => 0.5,
            _ => 0.25,
        },
    };
    m
}

/// A seeded fraction `0..1` for `key`.
fn prop_unit(key: &str) -> f64 {
    (sets::seed_of(key) >> 11) as f64 / (1u64 << 53) as f64
}

/// **Props on a set that is a picture** (P8-C1): the breakdown's prop words,
/// each matched to one index record (its head word in the record's name or
/// label; furniture, vehicles or animals only, never the Cast) and stood on
/// a ground line a little behind the cast (`ground` − 0.05 of the stage,
/// sizes × 0.9), placed before the cast so it paints behind them, with the
/// AS3 ground-piece placing ([`place_piece`]).
///
/// **One layout per location**: `key` (the location key) seeds every spot,
/// and the caller passes the words and the cast marks (`0..1` across) of
/// every scene at that location, so each of them gets the same props in the
/// same places. 13 spots are seeded inside x 0.2..0.8 (round the
/// structure); the one whose box covers the least of the figures (the sum
/// over the marks of the fraction of each figure's width covered) wins, ties
/// by seeded order. A prop is never skipped for cover: behind the cast it
/// is only hidden.
///
/// Handheld or counter things (kettle, glasses, a bag: under 0.25 of a
/// figure's height in the size table, or only `other` records match) need a
/// surface we cannot find; they are noted "not placed (needs a surface)".
/// The casting's own `props` with x/y place them. Notes go in `plan.notes`.
#[allow(clippy::too_many_arguments)]
pub fn dress_props(
    scene: &mut Scene,
    library: &AssetLibrary,
    index: &AssetIndex,
    key: &str,
    words: &[String],
    marks: &[f64],
    ground: f64,
    figure_h: f64,
) -> Dressed {
    let stage = scene.stage().stage_rect();
    let aspect = stage.width() / stage.height().max(1e-6);
    let base = (ground - 0.05).clamp(0.2, 1.0);
    let base_y = stage.y0 + stage.height() * base;
    // A figure's width, as a fraction of the stage width.
    let figure_w = figure_h * 0.3 / aspect;
    let mut out = Dressed::default();
    let mut taken: Vec<(f64, f64)> = Vec::new();
    let mut used: HashSet<String> = HashSet::new();
    let words_of = |r: &IndexRecord| prop_words(&format!("{} {}", r.name, r.label.as_deref().unwrap_or("")));
    for (k, word) in words.iter().enumerate() {
        let want = prop_words(word);
        let Some(head) = want.last().cloned() else { continue };
        let surface = || format!("prop {word:?}: not placed (needs a surface)");
        if prop_height(&head, AssetKind::Furniture) < 0.25 {
            out.plan.notes.push(surface());
            continue;
        }
        let best = index
            .records
            .iter()
            .filter(|r| matches!(r.kind, AssetKind::Furniture | AssetKind::Vehicle | AssetKind::Animal))
            .filter(|r| !ai_index::is_cast(&r.folder) && r.blank != Some(true) && !used.contains(&r.path))
            .filter_map(|r| {
                let named = words_of(r);
                let tags: Vec<String> = r.tags.iter().flat_map(|t| prop_words(t)).collect();
                if !named.contains(&head) {
                    return None;
                }
                let score: usize = want
                    .iter()
                    .map(|w| if named.contains(w) { 2 } else if tags.contains(w) { 1 } else { 0 })
                    .sum();
                Some((score, r))
            })
            .max_by(|a, b| {
                a.0.cmp(&b.0)
                    .then(a.1.is_asset().cmp(&b.1.is_asset()))
                    .then(b.1.id.len().cmp(&a.1.id.len()))
                    .then(b.1.id.cmp(&a.1.id))
            })
            .map(|(_, r)| r);
        let Some(record) = best else {
            let other = index.records.iter().any(|r| r.kind == AssetKind::Other && words_of(r).contains(&head));
            out.plan.notes.push(if other { surface() } else { format!("prop {word:?}: nothing in the index") });
            continue;
        };
        let height = (prop_height(&head, record.kind) * figure_h * 0.9).clamp(0.03, 0.6);
        let half_w = height * record.aspect.max(0.05) / aspect / 2.0;
        // How much of the cast it would hide: the sum over the marks of the
        // fraction of each figure's width the prop's box covers. A spot on
        // another prop counts 10 (props never stack while a spot is free).
        let cover = |x: f64| -> f64 {
            let figures: f64 = marks
                .iter()
                .map(|m| {
                    let over = ((x + half_w).min(m + figure_w / 2.0) - (x - half_w).max(m - figure_w / 2.0)).max(0.0);
                    over / figure_w.max(1e-6)
                })
                .sum();
            let on_prop = taken.iter().any(|(t, w)| (t - x).abs() < half_w + w + 0.01);
            figures + if on_prop { 10.0 } else { 0.0 }
        };
        let (lo, hi) = if 0.2 + half_w <= 0.8 - half_w { (0.2 + half_w, 0.8 - half_w) } else { (0.5, 0.5) };
        // 13 seeded spots; the lowest cover wins, ties by seeded order. Never
        // skipped: it paints behind the cast, so a covered prop is only hidden.
        let mut x = 0.5;
        let mut best_cover = f64::INFINITY;
        for j in 0..13 {
            let c = lo + (hi - lo) * prop_unit(&format!("{key} prop {k} {head} spot {j}"));
            let score = cover(c);
            if score < best_cover - 1e-9 {
                best_cover = score;
                x = c;
            }
        }
        let piece = SetPiece {
            id: record.id.clone(),
            path: record.path.clone(),
            symbol: record.symbol,
            part: record.part,
            name: record.name.clone(),
            role: SetRole::Ground,
            x,
            base,
            height,
            depth: SetRole::Ground.depth(),
            why: format!("prop {word:?}"),
        };
        match place_piece(scene, library, record, &piece, base_y) {
            Ok(layers) => {
                for id in &layers {
                    scene.update_stage_layer(*id, |l| l.name = l.name.replacen("Set ground", "Prop", 1));
                }
                taken.push((x, half_w));
                used.insert(record.path.clone());
                out.placed.push(format!(
                    "prop \u{2014} {} ({}) at {:.2}, {:.2} h {:.3}, covers {:.2} figure(s) \u{2014} {:?}",
                    record.name, record.id, x, base, height, best_cover, word
                ));
                out.layers.extend(layers.iter().copied());
                out.plan.pieces.push(piece);
            }
            Err(e) => out.failed.push(format!("{}: {e}", record.id)),
        }
    }
    let last = scene.frame_count().saturating_sub(1);
    for id in out.layers.clone() {
        scene.update_stage_layer(id, |l| {
            if l.frames.length() <= last {
                l.frames.insert_frame(last);
            }
        });
    }
    out
}

/// The time of day a staging setting means, for choosing a sky.
pub fn time_of(setting: buzz_act::Setting) -> sets::TimeOfDay {
    match setting {
        buzz_act::Setting::Night | buzz_act::Setting::Storm => sets::TimeOfDay::Night,
        buzz_act::Setting::Sunset => sets::TimeOfDay::Evening,
        _ => sets::TimeOfDay::Day,
    }
}

/// **Dress a staged or directed shot** (Story panel's Set the scene and
/// Direct with **Use my assets** on): the request's words and setting as a
/// query, the cast standing where the staging put them.
pub fn dress_request(
    scene: &mut Scene,
    library: &AssetLibrary,
    index: &AssetIndex,
    request: &buzz_act::SetRequest,
) -> Dressed {
    let horizon = request.horizon.clamp(0.15, 0.95);
    let query = SetQuery {
        text: format!("{} {}", request.scenery.label(), request.text),
        interior: request.setting == buzz_act::Setting::Interior,
        time: time_of(request.setting),
        style: None,
        seed: sets::seed_of(&format!("{:?} {}", request.setting, request.text)),
        marks: request.marks.clone(),
        horizon,
        // Where `staging::build` stands its nearest figure.
        ground: horizon + (1.0 - horizon) * 0.72,
    };
    dress_set(scene, library, index, &query, &SetFrame { backdrop: request.backdrop, ground: request.ground })
}

/// Where the rigs on the stage stand, `0..1` across: marks for the planner.
pub fn rig_marks(scene: &Scene, frame: u32) -> Vec<f64> {
    let stage = scene.stage().stage_rect();
    let mut seen: HashSet<buzz_scene::ObjectId> = HashSet::new();
    let mut out = Vec::new();
    for layer in scene.stage_layers().iter() {
        for o in layer.objects_at(frame) {
            if let Some(rig) = buzz_act::layer_rig::rig_of(scene, o.id)
                && seen.insert(rig.body())
            {
                let b = scene.resolved_bounds(o);
                if b.width().is_finite() {
                    out.push((b.center().x - stage.x0) / stage.width().max(1e-6));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use buzz_ai::asset_index::AssetKind;
    use buzz_ai::asset_sets::{SetPiece, SetRole};
    use buzz_scene::LayerKind;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("buzz-asset-sets-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn piece(id: &str, name: &str, role: SetRole) -> SetPiece {
        SetPiece {
            id: id.into(),
            path: format!("{id}.fla"),
            symbol: None,
            part: None,
            name: name.into(),
            role,
            x: 0.5,
            base: 0.7,
            height: 0.3,
            depth: 1.0,
            why: "fits".into(),
        }
    }

    /// Plural and "-es" forms fold to one stem so "glasses", "glass" and
    /// "Glasses" are the same prop word, while "glass" itself (ends in ss)
    /// is not cut.
    #[test]
    fn prop_stem_folds_plurals() {
        assert_eq!(prop_stem("Glasses"), "glass");
        assert_eq!(prop_stem("glass"), "glass");
        assert_eq!(prop_stem("benches"), "bench");
        assert_eq!(prop_stem("boxes"), "box");
        assert_eq!(prop_stem("kettles"), "kettle");
        assert_eq!(prop_stem("bus"), "bus", "short words are left");
        assert_eq!(prop_stem("CHAIR"), "chair");
    }

    /// Prop words drop articles and punctuation and stem the rest, so
    /// "a cup of tea" and "The Cups, tea" share words.
    #[test]
    fn prop_words_skip_filler_and_punctuation() {
        assert_eq!(prop_words("a cup of tea"), vec!["cup", "tea"]);
        assert_eq!(prop_words("The Cups, tea"), vec!["cup", "tea"]);
        assert!(prop_words("  ,, ").is_empty());
        assert_eq!(prop_words("table-and-chairs"), vec!["table", "chair"]);
    }

    /// Prop heights are by head word, then fall back by kind; a chair is taller
    /// than a cup, and an unknown vehicle is taller than an unknown thing.
    #[test]
    fn prop_height_uses_head_word_then_kind() {
        assert!(prop_height("cup", AssetKind::Other) < prop_height("chair", AssetKind::Other));
        assert_eq!(prop_height("zzz", AssetKind::Vehicle), 0.8);
        assert_eq!(prop_height("zzz", AssetKind::Furniture), 0.4);
        assert_eq!(prop_height("zzz", AssetKind::Animal), 0.5);
        assert_eq!(prop_height("zzz", AssetKind::Tree), 0.25);
        assert_eq!(prop_height("bike", AssetKind::Vehicle), 0.8);
    }

    /// The seeded fraction is deterministic per key, within 0..1, and differs
    /// between keys: one location always gets the same layout.
    #[test]
    fn prop_unit_is_deterministic_and_in_range() {
        assert_eq!(prop_unit("village-chair"), prop_unit("village-chair"));
        assert_ne!(prop_unit("village-chair"), prop_unit("village-table"));
        for key in ["a", "b", "tea stall", ""] {
            let u = prop_unit(key);
            assert!((0.0..1.0).contains(&u), "{key}: {u}");
        }
    }

    /// Night and storm choose a night sky, sunset an evening one, everything
    /// else a day one.
    #[test]
    fn time_of_maps_settings_to_a_sky() {
        use buzz_act::Setting as S;
        use buzz_ai::asset_sets::TimeOfDay as T;
        assert_eq!(time_of(S::Night), T::Night);
        assert_eq!(time_of(S::Storm), T::Night);
        assert_eq!(time_of(S::Sunset), T::Evening);
        assert_eq!(time_of(S::Daylight), T::Day);
        assert_eq!(time_of(S::Interior), T::Day);
    }

    /// The staged layers are found by their names, "Sky" and "Ground"; with
    /// neither, nothing is claimed.
    #[test]
    fn set_frame_finds_layers_by_name() {
        let mut scene = Scene::default();
        let none = SetFrame::by_name(&scene);
        assert!(none.backdrop.is_none() && none.ground.is_none());
        let sky = scene.add_stage_layer("Sky", LayerKind::Normal);
        let ground = scene.add_stage_layer("Ground", LayerKind::Normal);
        let frame = SetFrame::by_name(&scene);
        assert_eq!(frame.backdrop, Some(sky));
        assert_eq!(frame.ground, Some(ground));
    }

    /// A sky alone, or a plan marked procedural, still needs the procedural
    /// scenery; a real placed piece does not.
    #[test]
    fn needs_procedural_depends_on_what_was_placed() {
        let mut d = Dressed::default();
        assert!(d.needs_procedural(), "nothing placed");
        d.placed.push("sky - Dusk".into());
        assert!(d.needs_procedural(), "a sky is not a set");
        d.placed.push("far - Trees".into());
        assert!(!d.needs_procedural());
        d.plan.procedural = true;
        assert!(d.needs_procedural(), "the planner asked for brushes");
    }

    /// The summary groups piece names by role, leaves out the ones that failed
    /// and appends the planner's notes.
    #[test]
    fn summary_groups_by_role_skips_failed_and_adds_notes() {
        let mut d = Dressed::default();
        d.plan.pieces = vec![
            piece("a", "Neem", SetRole::Far),
            piece("b", "Banyan", SetRole::Far),
            piece("c", "Hut", SetRole::Mid),
            piece("d", "Broken", SetRole::Near),
        ];
        d.failed.push("d: could not load".into());
        d.plan.notes.push("no sky".into());
        assert_eq!(d.summary(), "far: Neem, Banyan; mid: Hut (no sky)");
    }

    fn write_index(path: &Path, version: u32, records: usize) {
        let mut index = AssetIndex { version, ..AssetIndex::default() };
        for i in 0..records {
            index.records.push(
                serde_json::from_value(serde_json::json!({
                    "id": format!("a{i}.fla"), "path": format!("a{i}.fla"), "name": "A",
                    "folder": "", "thumb": "", "category": "prop", "kind": "tree", "view": "na",
                    "bounds": [0.0, 0.0, 10.0, 10.0], "aspect": 1.0, "mtime": 0, "guessed": true
                }))
                .unwrap(),
            );
        }
        std::fs::write(path, serde_json::to_string(&index).unwrap()).unwrap();
    }

    /// An index file is used only when it parses, matches this version and
    /// holds records; anything else is "no index" (never a half-read one).
    #[test]
    fn load_index_file_rejects_missing_garbage_old_and_empty() {
        let dir = scratch("index");
        let path = dir.join("index.json");
        assert!(load_index_file(&path).is_none(), "missing");
        std::fs::write(&path, "nope").unwrap();
        assert!(load_index_file(&path).is_none(), "garbage");
        write_index(&path, ai_index::INDEX_VERSION + 1, 1);
        assert!(load_index_file(&path).is_none(), "wrong version");
        write_index(&path, ai_index::INDEX_VERSION, 0);
        assert!(load_index_file(&path).is_none(), "no records");
        write_index(&path, ai_index::INDEX_VERSION, 2);
        assert_eq!(load_index_file(&path).expect("good").records.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A library has an index only when the index file exists in its root.
    #[test]
    fn has_index_and_index_for_follow_the_index_file() {
        let dir = scratch("library");
        let library = AssetLibrary::at(&dir);
        assert!(!has_index(&library));
        assert!(index_for(&library).is_none());
        write_index(&AssetIndex::path_in(&dir), ai_index::INDEX_VERSION, 1);
        assert!(has_index(&library));
        assert_eq!(index_for(&library).unwrap().records.len(), 1);
        assert!(!has_index(&AssetLibrary::default()), "no root, no index");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With no rigs on the stage there are no marks for the planner to avoid.
    #[test]
    fn rig_marks_of_an_empty_stage_is_empty() {
        assert!(rig_marks(&Scene::default(), 0).is_empty());
        assert!(rig_marks(&Scene::default(), 40).is_empty());
    }
}
