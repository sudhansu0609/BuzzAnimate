//! Merging one document into another.
//!
//! Every importer produces a whole [`Scene`], and every import lands in a
//! document that already exists. Those two documents were built independently,
//! so both allocated ids from zero and their id spaces overlap completely:
//! symbol 1 in the incoming file is a different symbol from symbol 1 in the
//! open one. Copying anything across without renumbering would silently
//! repoint instances at the wrong artwork.
//!
//! So this module renumbers. Every [`SymbolId`], [`LayerId`] and [`ObjectId`]
//! coming in is reallocated from the destination's own [`IdAllocator`], and
//! every reference between them is rewritten to match — including instances
//! nested inside other symbols, and layer `parent` links.
//!
//! # Names, unlike ids, are the user's
//!
//! Ids are renumbered silently because nobody sees them. A *name* collision is
//! different: the user chose both names and is entitled to know that one of
//! them moved. Incoming symbols are renamed only when the name is genuinely
//! taken, and every rename is recorded in the [`MergeReport`].

use std::collections::HashMap;

use crate::layer::{Layer, LayerId, LayerStack};
use crate::object::{Object, ObjectId, ObjectKind};
use crate::symbol::{Symbol, SymbolId};
use crate::timeline::{Keyframe, LayerTimeline};
use crate::{IdAllocator, Scene};

/// Where an imported document should land.
///
/// `PartialEq` but not `Eq`: a paste carries a distance, and a distance is
/// floating point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ImportTarget {
    /// Animate's *Import to Library*: bring the symbols, leave the stage alone.
    Library,
    /// Animate's *Import to Stage*: bring the symbols **and** place the
    /// document's own timeline as new layers on top of the current one.
    Stage,
    /// **Paste.** Bring the symbols, and put the incoming artwork on a layer
    /// that already exists, at one frame.
    ///
    /// Distinct from [`Self::Stage`] because pasting must not invent layers.
    /// An import arrives as a document and keeps its own structure; a paste is
    /// artwork arriving in the middle of the drawing you are already making,
    /// and Animate puts it on the current layer at the current frame. Three
    /// copies of a character would otherwise be three new layers each.
    Onto {
        layer: LayerId,
        frame: u32,
        /// Moved by this much on the way in, so a paste over its own original
        /// is visibly a second copy rather than an invisible one exactly on
        /// top. Animate offsets a plain paste and not a Paste in Place.
        offset: buzz_geom::Vec2,
    },
}

/// What a merge brought across.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct MergeReport {
    pub symbols: usize,
    pub layers: usize,
    pub objects: usize,
    /// Symbols renamed because the name was already taken: (wanted, given).
    pub renamed: Vec<(String, String)>,
    /// Pictures added to the image library for the artwork that came in.
    pub images: usize,
}

impl MergeReport {
    /// A sentence for the status bar.
    pub fn summary(&self) -> String {
        let mut s = format!(
            "{} symbols, {} layers, {} objects",
            self.symbols, self.layers, self.objects
        );
        if !self.renamed.is_empty() {
            s.push_str(&format!(
                "; {} renamed to avoid a clash",
                self.renamed.len()
            ));
        }
        s
    }
}

/// Renumbers everything on the way in, and remembers what became what.
struct Remapper<'a> {
    ids: &'a mut IdAllocator,
    /// Old symbol id to new. Built before any artwork is copied, because an
    /// instance may refer to a symbol defined later in the file.
    symbols: HashMap<SymbolId, SymbolId>,
    /// Old sound id to new, for the same reason: a keyframe's sound reference
    /// is a number, and two documents both numbering from one would collide.
    sounds: HashMap<crate::sound::SoundId, crate::sound::SoundId>,
    objects: usize,
}

impl Remapper<'_> {
    /// Copy a layer stack, renumbering layers, their parents and their
    /// artwork.
    fn layer_stack(&mut self, source: &LayerStack) -> LayerStack {
        // Layer ids are allocated up front: `parent` points at another layer in
        // the same stack, and a folder can appear after its children.
        let mut layer_ids: HashMap<LayerId, LayerId> = HashMap::new();
        for layer in source.iter() {
            layer_ids.insert(layer.id, LayerId(self.ids.take()));
        }

        let mut out = LayerStack::new();
        for (index, layer) in source.iter().enumerate() {
            let mut copy = Layer::new(layer_ids[&layer.id], layer.name.clone(), layer.kind);
            // A parent outside this stack cannot be honoured, so the layer
            // becomes top-level rather than pointing at a foreign document.
            copy.parent = layer.parent.and_then(|p| layer_ids.get(&p).copied());
            // **Layer Parenting comes across too**, renumbered the same way.
            //
            // It did not, and every rigged character placed from the asset
            // library arrived as a pile of parts that had forgotten which
            // followed which: the importer read Animate's parent links and
            // baked the rest poses, the file kept them, and this copy — the
            // one step between the library and the stage — dropped them on
            // the floor. The rest pose is what the link measures motion
            // from, so it travels with the link.
            copy.follows = layer.follows.and_then(|f| layer_ids.get(&f).copied());
            copy.follows_bone = copy.follows.and(layer.follows_bone);
            copy.rest_pose = layer.rest_pose;
            copy.visible = layer.visible;
            copy.locked = layer.locked;
            copy.outline = layer.outline;
            copy.unlit = layer.unlit;
            copy.edit_hidden = layer.edit_hidden;
            copy.casts_shadow = layer.casts_shadow;
            copy.alpha = layer.alpha;
            copy.color = layer.color;
            copy.height = layer.height;
            copy.depth = layer.depth;
            copy.collapsed = layer.collapsed;
            copy.cast_source = layer.cast_source.clone();
            copy.filters = layer.filters.clone();
            copy.frames = self.timeline(&layer.frames);
            out.insert(index, copy);
        }
        out
    }

    fn timeline(&mut self, source: &LayerTimeline) -> LayerTimeline {
        let keyframes: Vec<Keyframe> = source
            .keyframes()
            .iter()
            .map(|k| Keyframe {
                start: k.start,
                objects: std::sync::Arc::new(
                    k.objects
                        .iter()
                        .map(|o| std::sync::Arc::new(self.object(o)))
                        .collect(),
                ),
                label: k.label.clone(),
                tween: k.tween,
                ease_curve: k.ease_curve.clone(),
                color: k.color,
                generated: k.generated,
                stamp: k.stamp,
                // Sound ids are remapped by the caller alongside symbol ids;
                // a merge that kept the source's id would point at whichever
                // local sound happened to share the number.
                sound: k.sound.map(|mut reference| {
                    if let Some(new) = self.sounds.get(&reference.sound) {
                        reference.sound = *new;
                    }
                    reference
                }),
            })
            .collect();
        LayerTimeline::from_parts(keyframes, source.length())
    }

    fn object(&mut self, source: &Object) -> Object {
        self.objects += 1;
        Object {
            id: ObjectId(self.ids.take()),
            name: source.name.clone(),
            transform: source.transform,
            kind: match &source.kind {
                ObjectKind::Shape(s) => ObjectKind::Shape(s.clone()),
                ObjectKind::Group(children) => ObjectKind::Group(
                    children
                        .iter()
                        .map(|c| std::sync::Arc::new(self.object(c)))
                        .collect(),
                ),
                ObjectKind::Instance(i) => {
                    let mut copy = i.clone();
                    // The whole point of the exercise. A symbol that did not
                    // come across leaves the reference as it was, where it
                    // will draw nothing — rather than silently pointing at
                    // whichever local symbol happens to hold that number.
                    if let Some(new) = self.symbols.get(&i.symbol) {
                        copy.symbol = *new;
                    }
                    ObjectKind::Instance(copy)
                }
                // A rig's parts are objects in their own right, so they are
                // renumbered too — otherwise an imported armature would hold
                // artwork whose ids collide with the document's own.
                ObjectKind::Armature(rig) => {
                    let mut copy = rig.clone();
                    for part in &mut copy.parts {
                        part.artwork = std::sync::Arc::new(self.object(&part.artwork));
                    }
                    ObjectKind::Armature(copy)
                }
                ObjectKind::Warp(warp) => ObjectKind::Warp(warp.clone()),
            },
            locked: source.locked,
            visible: source.visible,
            filters: source.filters.clone(),
            blend: source.blend,
            spatial: source.spatial,
            pivot: source.pivot,
            modifiers: source.modifiers.clone(),
            text: source.text.clone(),
            turnaround: source.turnaround.clone(),
            drawing_object: source.drawing_object,
            brush: source.brush.clone(),
        }
    }
}

impl Scene {
    /// `id` and every symbol its artwork reaches — nested instances, groups
    /// and rig parts, to any depth. What has to come along when a symbol is
    /// copied into another document, or it would draw nothing there.
    pub fn symbol_closure(&self, id: SymbolId) -> std::collections::BTreeSet<SymbolId> {
        fn walk(object: &Object, out: &mut Vec<SymbolId>) {
            match &object.kind {
                ObjectKind::Instance(i) => out.push(i.symbol),
                ObjectKind::Group(children) => children.iter().for_each(|c| walk(c, out)),
                ObjectKind::Armature(rig) => rig.parts.iter().for_each(|p| walk(&p.artwork, out)),
                ObjectKind::Shape(_) | ObjectKind::Warp(_) => {}
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut todo = vec![id];
        while let Some(next) = todo.pop() {
            if !seen.insert(next) {
                continue;
            }
            let Some(symbol) = self.library.get(next) else {
                continue;
            };
            let mut found = Vec::new();
            for layer in symbol.layers.iter() {
                for object in layer.all_objects() {
                    walk(object, &mut found);
                }
            }
            todo.extend(found.into_iter().filter(|s| !seen.contains(s)));
        }
        seen
    }

    /// **Use a symbol from another open document** — Animate's Library
    /// dropdown. `id` is copied into this library from `other`, with every
    /// symbol it uses and the sounds its keyframes play, and nothing else of
    /// `other`'s. Names already taken here are renamed, as an import renames
    /// them. Returns the copy's id here; `None` if `other` has no such symbol.
    pub fn import_symbol(&mut self, other: &Scene, id: SymbolId) -> Option<(SymbolId, MergeReport)> {
        let wanted = other.library.get(id)?.name.clone();
        let keep = other.symbol_closure(id);
        let mut source = other.clone();
        let unused: Vec<SymbolId> = source.library.iter().map(|s| s.id).filter(|s| !keep.contains(s)).collect();
        for s in unused {
            source.library.remove(s);
        }
        let played: std::collections::HashSet<crate::sound::SoundId> = keep
            .iter()
            .filter_map(|s| other.library.get(*s))
            .flat_map(|s| s.layers.iter())
            .flat_map(|l| l.frames.keyframes().iter().filter_map(|k| k.sound.as_ref().map(|r| r.sound)))
            .collect();
        let silent: Vec<crate::sound::SoundId> =
            source.sounds.iter().map(|s| s.id).filter(|s| !played.contains(s)).collect();
        for s in silent {
            source.sounds.remove(s);
        }
        let before: std::collections::HashSet<SymbolId> = self.library.iter().map(|s| s.id).collect();
        let report = self.merge(&source, ImportTarget::Library);
        let name = report
            .renamed
            .iter()
            .find(|(asked, _)| *asked == wanted)
            .map(|(_, given)| given.clone())
            .unwrap_or(wanted);
        let copy = self
            .library
            .iter()
            .find(|s| !before.contains(&s.id) && s.name == name)
            .map(|s| s.id)?;
        Some((copy, report))
    }

    /// Merge another document into this one.
    ///
    /// The other scene is left untouched, so an importer can hand over a
    /// borrowed result and a failed merge cannot corrupt it.
    ///
    /// Bumps the revision once, at the end, so the whole import is a single
    /// undo step rather than one per symbol.
    pub fn merge(&mut self, other: &Scene, target: ImportTarget) -> MergeReport {
        let mut report = MergeReport::default();

        // 1. Allocate a new id for every incoming symbol, before copying any
        //    artwork — an instance inside symbol A may refer to symbol B.
        let mut symbols = HashMap::new();
        for symbol in other.library.iter() {
            symbols.insert(symbol.id, SymbolId(self.ids.take()));
        }

        // Sounds are renumbered the same way, and copied across: a document
        // whose keyframes referred to sounds that did not come with them would
        // play silence and give no clue why.
        let mut sounds = HashMap::new();
        let mut incoming_sounds = Vec::new();
        for sound in other.sounds.iter() {
            let id = crate::sound::SoundId(self.ids.take());
            sounds.insert(sound.id, id);
            let mut copy = (**sound).clone();
            copy.id = id;
            copy.name = self.sounds.unique_name(&copy.name);
            incoming_sounds.push(copy);
        }
        for sound in incoming_sounds {
            self.sounds.insert(sound);
        }

        let mut remap = Remapper {
            ids: &mut self.ids,
            symbols,
            sounds,
            objects: 0,
        };

        // 2. Copy the symbols themselves.
        let mut incoming: Vec<Symbol> = Vec::new();
        for symbol in other.library.iter() {
            incoming.push(Symbol {
                id: remap.symbols[&symbol.id],
                name: symbol.name.clone(),
                kind: symbol.kind,
                folder: symbol.folder.clone(),
                layers: remap.layer_stack(&symbol.layers),
                registration: symbol.registration,
                tags: symbol.tags.clone(),
                // The set lists sibling symbols by id, so it follows them
                // through the same renumbering; an id that was not copied
                // across has nothing to point at here and is dropped.
                set: symbol
                    .set
                    .iter()
                    .filter_map(|member| remap.symbols.get(member).copied())
                    .collect(),
                pose_default: symbol.pose_default.as_ref().map(|layers| remap.layer_stack(layers)),
                pose_history: symbol.pose_history.iter().map(|layers| remap.layer_stack(layers)).collect(),
            });
        }

        // 3. The document's own timeline, if this is an Import to Stage — or
        //    just its artwork, if this is a paste.
        let mut stage_layers = None;
        let mut pasted: Vec<Object> = Vec::new();
        match target {
            ImportTarget::Stage => stage_layers = Some(remap.layer_stack(other.stage_layers())),
            ImportTarget::Library => {}
            ImportTarget::Onto { frame, offset, .. } => {
                // Everything the source shows on its own first frame. A
                // clipboard scene built by `extract` is one layer at frame 0,
                // but taking `objects_at` of every layer means a whole
                // imported document can be pasted too, flattened onto one
                // layer, which is what "paste this artwork here" means.
                let _ = frame;
                for layer in other.stage_layers().iter() {
                    for object in layer.objects_at(0).iter() {
                        let mut copy = remap.object(object);
                        copy.transform = buzz_geom::Affine::translate(offset) * copy.transform;
                        pasted.push(copy);
                    }
                }
            }
        }
        report.objects = remap.objects;

        // 4. Names are resolved against the destination one at a time, so two
        //    incoming symbols that would both become "Hero" cannot collide
        //    with each other either.
        for mut symbol in incoming {
            let wanted = symbol.name.clone();
            let given = self.library.unique_name(&wanted);
            if given != wanted {
                report.renamed.push((wanted, given.clone()));
            }
            symbol.name = given;
            self.library.insert(symbol);
            report.symbols += 1;
        }

        // Empty folders are part of how the user organised their library, so
        // they come across too.
        for folder in other.library.folders() {
            self.library.add_folder(folder);
        }

        // 5. Incoming layers go on top, which is where Animate puts them and
        //    where the user will look for what they just imported.
        //
        //    **Into the timeline being edited, not always the root.** A user
        //    who opens a symbol and places an asset means "put it in here"; the
        //    same is true of Import to Stage. Sending it to the root stage
        //    instead dropped it where it could be seen faded behind the symbol
        //    but never selected — it was on a timeline that was not the one open
        //    for editing. `add_layer` already files new layers this way.
        if let Some(layers) = stage_layers {
            let arriving: Vec<_> = layers.iter().cloned().collect();
            report.layers = arriving.len();
            let dest = self.active_layers_mut();
            for (index, layer) in arriving.into_iter().enumerate() {
                dest.insert(index, (*layer).clone());
            }
        }

        // 6. Or, for a paste, onto the layer that is already there.
        if let ImportTarget::Onto { layer, frame, .. } = target {
            for object in pasted {
                self.add_object_at(layer, frame, object);
            }
        }

        // 7. The pictures it is painted with, kept in this document's own
        //    library, or a save writes them nowhere.
        report.images = self.adopt_images();

        self.bump();
        report
    }

    /// **Every picture the artwork is painted with is kept in this document's
    /// image library** (user 2026-11-20: "all the colour vanished from the
    /// image"). A bitmap fill carries its picture with it, so artwork brought
    /// from another file looks right at once — but a save writes only the
    /// library's pictures into `media/`, and on opening a fill whose picture is
    /// not there is painted flat grey: a shop pasted from one film into
    /// another lost its walls, its shelves and its books that way.
    ///
    /// Each picture painted somewhere — the stage and every symbol, nested
    /// groups, rigged parts and turnaround views included — that the library
    /// does not hold is added: under its own id where that is free, else under
    /// a new one, the fills that use it pointed at the copy. One the library
    /// already holds (the same pixels) is used as it is. Artwork is touched
    /// only where a picture's id changes. How many pictures were added.
    pub fn adopt_images(&mut self) -> usize {
        use crate::image::ImageAsset;
        use crate::object::Paint;
        use std::sync::Arc;

        fn paints(object: &Object, out: &mut Vec<Arc<ImageAsset>>) {
            let mut take = |paint: &Paint| {
                if let Paint::Image(fill) = paint
                    && !out.iter().any(|a| Arc::ptr_eq(a, &fill.asset))
                {
                    out.push(Arc::clone(&fill.asset));
                }
            };
            match &object.kind {
                ObjectKind::Shape(shape) => {
                    if let Some(fill) = &shape.fill {
                        take(&fill.paint);
                    }
                    if let Some(stroke) = &shape.stroke {
                        take(&stroke.paint);
                    }
                }
                ObjectKind::Group(children) => children.iter().for_each(|c| paints(c, out)),
                ObjectKind::Armature(rig) => rig.parts.iter().for_each(|p| paints(&p.artwork, out)),
                ObjectKind::Instance(_) | ObjectKind::Warp(_) => {}
            }
            for view in object.turnaround.views() {
                paints(&view.drawing, out);
            }
        }
        let same = |a: &ImageAsset, b: &ImageAsset| {
            a.blob_id() == b.blob_id() || Arc::ptr_eq(&a.pixels, &b.pixels) || (!a.source.is_empty() && Arc::ptr_eq(&a.source, &b.source))
        };

        let mut used: Vec<Arc<ImageAsset>> = Vec::new();
        let stacks: Vec<LayerStack> = std::iter::once(self.layers.clone())
            .chain(self.library.iter().map(|s| s.layers.clone()))
            .collect();
        for stack in &stacks {
            for layer in stack.iter() {
                for keyframe in layer.frames.keyframes() {
                    for object in keyframe.objects.iter() {
                        paints(object, &mut used);
                    }
                }
            }
        }

        let mut added = 0;
        let mut moved: Vec<(Arc<ImageAsset>, Arc<ImageAsset>)> = Vec::new();
        for asset in used {
            if self.images.get(asset.id).is_some_and(|mine| same(mine, &asset)) {
                continue;
            }
            if let Some(mine) = self.images.iter().find(|mine| same(mine, &asset)).cloned() {
                moved.push((asset, mine));
                continue;
            }
            let mut copy = (*asset).clone();
            if self.images.get(asset.id).is_some() {
                copy.id = crate::ImageId(self.ids.take());
                copy.name = self.images.unique_name(&copy.name);
            } else {
                self.ids.reserve_above(asset.id.0);
            }
            let kept = self.images.insert(copy);
            added += 1;
            if kept.id != asset.id {
                moved.push((asset, kept));
            }
        }

        if !moved.is_empty() {
            fn repoint(object: &mut Object, moved: &[(Arc<ImageAsset>, Arc<ImageAsset>)]) {
                let swap = |paint: &mut Paint| {
                    if let Paint::Image(fill) = paint
                        && let Some((_, to)) = moved.iter().find(|(from, _)| Arc::ptr_eq(from, &fill.asset))
                    {
                        fill.asset = Arc::clone(to);
                    }
                };
                match &mut object.kind {
                    ObjectKind::Shape(shape) => {
                        if let Some(fill) = &mut shape.fill {
                            swap(&mut fill.paint);
                        }
                        if let Some(stroke) = &mut shape.stroke {
                            swap(&mut stroke.paint);
                        }
                    }
                    ObjectKind::Group(children) => children.iter_mut().for_each(|c| repoint(Arc::make_mut(c), moved)),
                    ObjectKind::Armature(rig) => rig.parts.iter_mut().for_each(|p| repoint(Arc::make_mut(&mut p.artwork), moved)),
                    ObjectKind::Instance(_) | ObjectKind::Warp(_) => {}
                }
                if !object.turnaround.views().is_empty() {
                    let mut views = object.turnaround.clone();
                    for (angle, drawing) in object.turnaround.views().iter().map(|v| (v.angle, Arc::clone(&v.drawing))).collect::<Vec<_>>() {
                        let mut drawing = (*drawing).clone();
                        repoint(&mut drawing, moved);
                        views.set(angle, Arc::new(drawing));
                    }
                    object.turnaround = views;
                }
            }
            // Only the objects painted with a moved picture are touched.
            let wants = |object: &Object| {
                let mut found = Vec::new();
                paints(object, &mut found);
                found.iter().any(|a| moved.iter().any(|(from, _)| Arc::ptr_eq(from, a)))
            };
            let fix = |stack: &mut LayerStack| {
                let ids: Vec<LayerId> = stack.iter().map(|l| l.id).collect();
                for id in ids {
                    let touches = stack.get(id).is_some_and(|l| l.frames.keyframes().iter().any(|k| k.objects.iter().any(|o| wants(o))));
                    if !touches {
                        continue;
                    }
                    stack.update(id, |layer| {
                        for keyframe in layer.frames.keyframes_mut() {
                            if !keyframe.objects.iter().any(|o| wants(o)) {
                                continue;
                            }
                            for object in Arc::make_mut(&mut keyframe.objects).iter_mut() {
                                if wants(object) {
                                    repoint(Arc::make_mut(object), &moved);
                                }
                            }
                        }
                    });
                }
            };
            fix(&mut self.layers);
            let symbols: Vec<SymbolId> = self.library.iter().map(|s| s.id).collect();
            for id in symbols {
                let touches = self.library.get(id).is_some_and(|s| {
                    s.layers.iter().any(|l| l.frames.keyframes().iter().any(|k| k.objects.iter().any(|o| wants(o))))
                });
                if touches {
                    self.library.update(id, |s| fix(&mut s.layers));
                }
            }
        }
        added
    }

    /// **Unpack a symbol's own layers onto the stage** (CAST_POSES_PLAN C2): copies
    /// of `symbol`'s layers, with fresh layer, object and parent/follow ids,
    /// inserted into the timeline being edited at row `at`. Instances inside them
    /// keep pointing at the same library symbols (nothing is duplicated there).
    /// Returns the new layers in stack order; empty when `symbol` is unknown.
    pub fn unpack_symbol_layers(&mut self, symbol: SymbolId, at: usize) -> Vec<LayerId> {
        let Some(sym) = self.library.get(symbol).cloned() else {
            return Vec::new();
        };
        let symbols: HashMap<SymbolId, SymbolId> = self.library.iter().map(|s| (s.id, s.id)).collect();
        let sounds: HashMap<crate::sound::SoundId, crate::sound::SoundId> = self.sounds.iter().map(|s| (s.id, s.id)).collect();
        let mut remap = Remapper {
            ids: &mut self.ids,
            symbols,
            sounds,
            objects: 0,
        };
        let stack = remap.layer_stack(&sym.layers);
        let arriving: Vec<_> = stack.iter().cloned().collect();
        let ids: Vec<LayerId> = arriving.iter().map(|l| l.id).collect();
        let dest = self.active_layers_mut();
        let at = at.min(dest.len());
        for (index, layer) in arriving.into_iter().enumerate() {
            dest.insert(at + index, (*layer).clone());
        }
        self.bump();
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::ShapeData;
    use crate::symbol::SymbolKind;
    use buzz_geom::{Affine, Shape as _};

    /// **A picture painted on artwork from another file comes into this
    /// file's image library** — under its own id where that is free, under a
    /// new one where another picture has it, the fill pointed at the copy — so
    /// a save keeps it. It used to come only as far as the fill: saved and
    /// opened again, the shop's walls were flat grey.
    #[test]
    fn a_pasted_picture_is_kept_in_the_image_library() {
        use crate::image::{ImageAsset, ImageFill, ImageId};
        use crate::object::Paint;
        let painted = |asset: std::sync::Arc<ImageAsset>| {
            let mut shape = ShapeData::filled(buzz_geom::Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9), peniko::Color::WHITE);
            if let Some(fill) = &mut shape.fill {
                fill.paint = Paint::Image(Box::new(ImageFill::new(asset, buzz_geom::Rect::new(0.0, 0.0, 10.0, 10.0))));
            }
            shape
        };
        // The source: a wall painted with picture 7, which only the fill holds.
        let wall = std::sync::Arc::new(ImageAsset::blank(ImageId(7), "wall", 4, 4));
        let mut source = Scene::empty();
        let layer = source.add_layer("walls", crate::layer::LayerKind::Normal);
        source.add_shape(layer, painted(std::sync::Arc::clone(&wall)));

        let mut here = Scene::default();
        let report = here.merge(&source, ImportTarget::Stage);
        assert_eq!(report.images, 1);
        assert!(here.images().get(ImageId(7)).is_some(), "kept under its own id");

        // A file whose picture 7 is something else: the wall gets a new id.
        let mut there = Scene::default();
        there.images_mut().insert(ImageAsset::blank(ImageId(7), "sky", 2, 2));
        there.merge(&source, ImportTarget::Stage);
        assert_eq!(there.images().len(), 2, "the sky stays, the wall comes");
        let fill_id = there
            .layers()
            .iter()
            .flat_map(|l| l.objects_at(0).to_vec())
            .find_map(|o| match &o.kind {
                ObjectKind::Shape(s) => match &s.fill.as_ref()?.paint {
                    Paint::Image(f) => Some(f.asset.id),
                    _ => None,
                },
                _ => None,
            })
            .expect("the wall is painted");
        assert_ne!(fill_id, ImageId(7), "not the sky's id");
        assert_eq!(there.images().get(fill_id).map(|a| a.name.as_str()), Some("wall"), "the fill names the wall's copy");
        assert_eq!(there.images().get(ImageId(7)).map(|a| a.name.as_str()), Some("sky"));

        // Merged again: nothing new.
        assert_eq!(there.merge(&source, ImportTarget::Stage).images, 0, "the same picture is not added twice");
    }
    use kurbo::Rect;
    use peniko::Color;

    fn shape(size: f64) -> ShapeData {
        ShapeData::filled(Rect::new(0.0, 0.0, size, size).to_path(1e-9), Color::WHITE)
    }

    /// A document with one symbol, one instance of it on the stage, and a
    /// second symbol nested inside the first.
    fn document(name: &str, size: f64) -> Scene {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().unwrap().id;

        let inner = scene.add_symbol(format!("{name} Inner"), SymbolKind::Graphic, None);
        let outer = scene.add_symbol(format!("{name} Outer"), SymbolKind::Graphic, None);

        // Artwork in the inner symbol.
        let inner_layer = scene
            .library()
            .get(inner)
            .unwrap()
            .layers
            .iter()
            .next()
            .unwrap()
            .id;
        let art = Object::shape(scene.next_object_id(), shape(size));
        scene.library_mut().update(inner, |s| {
            s.layers.update(inner_layer, |l| {
                l.frames.set_objects(0, vec![std::sync::Arc::new(art)]);
            });
        });

        // An instance of the inner symbol, inside the outer one.
        let outer_layer = scene
            .library()
            .get(outer)
            .unwrap()
            .layers
            .iter()
            .next()
            .unwrap()
            .id;
        let nested = Object::instance_of(scene.next_object_id(), inner);
        scene.library_mut().update(outer, |s| {
            s.layers.update(outer_layer, |l| {
                l.frames.set_objects(0, vec![std::sync::Arc::new(nested)]);
            });
        });

        scene.add_instance_at(layer, 0, outer, Affine::IDENTITY);
        scene
    }

    /// **A symbol from another open document** comes across with what it
    /// uses — the symbol nested inside it — and nothing it does not: an
    /// unrelated symbol of the other document stays where it is.
    #[test]
    fn importing_a_symbol_brings_what_it_uses_and_nothing_else() {
        let mut other = document("Other", 5.0);
        other.add_symbol("Unrelated", SymbolKind::Graphic, None);
        let outer = other.library().iter().find(|s| s.name == "Other Outer").unwrap().id;
        assert_eq!(other.symbol_closure(outer).len(), 2, "outer and the inner it holds");

        let mut here = Scene::default();
        let (copy, _) = here.import_symbol(&other, outer).expect("imported");
        let names: Vec<String> = here.library().iter().map(|s| s.name.clone()).collect();
        assert_eq!(here.library().len(), 2, "{names:?}");
        assert!(!names.iter().any(|n| n == "Unrelated"), "{names:?}");
        assert_eq!(here.library().get(copy).unwrap().name, "Other Outer");
        // The copy's nested instance points at the copied inner symbol here.
        let nested = here.library().get(copy).unwrap().layers.iter().next().unwrap().objects_at(0)[0].clone();
        let inner = nested.instance().unwrap().symbol;
        assert_eq!(here.library().get(inner).map(|s| s.name.as_str()), Some("Other Inner"));

        // Again: names already taken here are renamed, and the id returned is
        // the new copy's.
        let (again, report) = here.import_symbol(&other, outer).expect("imported twice");
        assert_ne!(again, copy);
        assert!(!report.renamed.is_empty());
        assert_eq!(here.library().len(), 4);
    }

    /// **Layer Parenting survives a merge**, renumbered along with the layers.
    ///
    /// Every rigged character in the asset library is a symbol whose layers
    /// follow each other — head follows body, wrist follows arm — and placing
    /// one goes through here. The links, the bone each follows, and the rest
    /// pose the motion is measured from were all being dropped, so a character
    /// arrived on the stage as parts that no longer moved together.
    #[test]
    fn layer_parenting_comes_across_renumbered() {
        let mut guest = document("Guest", 5.0);
        let rest = Affine::translate((7.0, 11.0));
        // On the stage: a head that follows a body.
        let body = guest.add_layer("Body", crate::layer::LayerKind::Normal);
        let head = guest.add_layer("Head", crate::layer::LayerKind::Normal);
        guest.edit_layers().update(head, |l| {
            l.follows = Some(body);
            l.follows_bone = Some(2);
        });
        guest
            .edit_layers()
            .update(body, |l| l.rest_pose = Some(rest));
        // And inside a symbol, which is where a character keeps its rig.
        let outer = guest
            .library()
            .iter()
            .find(|s| s.name == "Guest Outer")
            .unwrap()
            .id;
        guest.library_mut().update(outer, |s| {
            let torso = s.layers.iter().next().unwrap().id;
            let mut arm = Layer::normal(LayerId(9_999), "Arm");
            arm.follows = Some(torso);
            s.layers.insert(0, arm);
        });

        let mut host = document("Host", 10.0);
        host.merge(&guest, ImportTarget::Stage);

        let find = |name: &str| {
            host.stage_layers()
                .iter()
                .find(|l| l.name == name)
                .unwrap_or_else(|| panic!("no layer {name}"))
                .clone()
        };
        let (body, head) = (find("Body"), find("Head"));
        assert_eq!(
            head.follows,
            Some(body.id),
            "the head no longer follows the body"
        );
        assert_eq!(
            head.follows_bone,
            Some(2),
            "and lost which bone it followed"
        );
        assert_eq!(body.rest_pose, Some(rest), "the rest pose was dropped");
        assert_ne!(body.id, LayerId(9_999), "ids were not renumbered");

        let outer = host
            .library()
            .iter()
            .find(|s| s.name == "Guest Outer")
            .expect("the guest's outer symbol");
        let arm = outer
            .layers
            .iter()
            .find(|l| l.name == "Arm")
            .expect("the arm");
        let torso = outer
            .layers
            .iter()
            .find(|l| l.name != "Arm")
            .expect("the torso");
        assert_eq!(
            arm.follows,
            Some(torso.id),
            "inside the symbol, the arm let go"
        );
    }

    /// A link to a layer that did not come across cannot be honoured, and a
    /// stale bone index on a layer that follows nothing is a lie.
    #[test]
    fn a_link_to_a_missing_layer_is_dropped_whole() {
        let mut guest = document("Guest", 5.0);
        let head = guest.add_layer("Head", crate::layer::LayerKind::Normal);
        guest.edit_layers().update(head, |l| {
            l.follows = Some(LayerId(424_242));
            l.follows_bone = Some(1);
        });
        let mut host = document("Host", 10.0);
        host.merge(&guest, ImportTarget::Stage);
        let head = host
            .stage_layers()
            .iter()
            .find(|l| l.name == "Head")
            .unwrap()
            .clone();
        assert_eq!(head.follows, None);
        assert_eq!(head.follows_bone, None);
    }

    /// The defect the whole module exists to prevent: both documents number
    /// their symbols from one, so a naive copy would repoint instances at
    /// whatever local symbol happened to share the number.
    #[test]
    fn a_nested_instance_still_points_at_its_own_symbol_after_merging() {
        let mut host = document("Host", 10.0);
        let guest = document("Guest", 99.0);

        // The two documents genuinely do collide before merging.
        let host_ids: Vec<u64> = host.library().iter().map(|s| s.id.0).collect();
        let guest_ids: Vec<u64> = guest.library().iter().map(|s| s.id.0).collect();
        assert_eq!(
            host_ids, guest_ids,
            "the id spaces must overlap for this test to mean anything"
        );

        host.merge(&guest, ImportTarget::Stage);

        // Find the guest's outer symbol by name and follow its nested instance
        // back to a symbol; it must be the *guest's* inner symbol, whose
        // artwork is 99 wide, not the host's 10-wide one.
        let outer = host
            .library()
            .find_by_name("Guest Outer")
            .expect("the guest symbol came across");
        let nested = outer
            .layers
            .iter()
            .flat_map(|l| l.all_objects())
            .find_map(|o| o.instance().map(|i| i.symbol))
            .expect("the nested instance came across");

        let target = host
            .library()
            .get(nested)
            .expect("it points at a real symbol");
        assert_eq!(
            target.name, "Guest Inner",
            "the nested instance was repointed"
        );

        let bounds = target.bounds().expect("the inner symbol has artwork");
        assert_eq!(
            bounds.width(),
            99.0,
            "and at the guest's artwork, not the host's"
        );
    }

    /// The host's own artwork must be exactly as it was.
    #[test]
    fn merging_leaves_the_host_documents_own_symbols_alone() {
        let mut host = document("Host", 10.0);
        let guest = document("Guest", 99.0);

        let before: Vec<(String, u64)> = host
            .library()
            .iter()
            .map(|s| (s.name.clone(), s.id.0))
            .collect();

        host.merge(&guest, ImportTarget::Stage);

        for (name, id) in before {
            let still = host.library().get(SymbolId(id)).expect("still present");
            assert_eq!(still.name, name, "a host symbol was renamed or replaced");
        }
        let inner = host.library().find_by_name("Host Inner").unwrap();
        assert_eq!(inner.bounds().unwrap().width(), 10.0);
    }

    /// A symbol set comes across pointing at the *copied* symbols, and an id
    /// that was not copied (it had already gone from the guest) is dropped.
    #[test]
    fn a_symbol_set_is_remapped_through_a_merge() {
        let mut host = document("Host", 10.0);
        let mut guest = document("Guest", 99.0);
        let inner = guest.library().find_by_name("Guest Inner").unwrap().id;
        let outer = guest.library().find_by_name("Guest Outer").unwrap().id;
        guest
            .library_mut()
            .update(outer, |s| s.set = vec![inner, SymbolId(987_654)]);

        host.merge(&guest, ImportTarget::Library);

        let new_outer = host.library().find_by_name("Guest Outer").unwrap();
        let new_inner = host.library().find_by_name("Guest Inner").unwrap().id;
        assert_ne!(new_inner, inner, "the copy was renumbered");
        assert_eq!(new_outer.set, vec![new_inner]);
    }

    #[test]
    fn the_source_document_is_not_modified() {
        let mut host = document("Host", 10.0);
        let guest = document("Guest", 99.0);
        let untouched = guest.clone();

        host.merge(&guest, ImportTarget::Stage);

        assert_eq!(guest, untouched, "merging must not disturb what it read");
    }

    /// Importing to the library brings symbols but must not touch the stage.
    #[test]
    fn importing_to_the_library_leaves_the_timeline_alone() {
        let mut host = document("Host", 10.0);
        let guest = document("Guest", 99.0);

        let layers_before = host.stage_layers().len();
        let symbols_before = host.library().len();

        let report = host.merge(&guest, ImportTarget::Library);

        assert_eq!(
            host.stage_layers().len(),
            layers_before,
            "the stage must not change"
        );
        assert_eq!(report.layers, 0);
        assert_eq!(host.library().len(), symbols_before + report.symbols);
    }

    #[test]
    fn importing_to_the_stage_puts_the_new_layers_on_top() {
        let mut host = document("Host", 10.0);
        let guest = document("Guest", 99.0);
        let host_layer = host.layers().iter().next().unwrap().id;
        host.update_layer(host_layer, |l| l.name = "Host Layer".into());

        let report = host.merge(&guest, ImportTarget::Stage);
        assert!(report.layers > 0);

        let top = host.stage_layers().iter().next().unwrap();
        assert_ne!(
            top.name, "Host Layer",
            "the imported layer goes above the existing one"
        );
    }

    /// A name the user already used is theirs; the incoming one moves aside,
    /// and the move is reported rather than done quietly.
    #[test]
    fn a_colliding_symbol_name_is_changed_and_reported() {
        let mut host = Scene::default();
        host.add_symbol("Hero", SymbolKind::Graphic, None);

        let mut guest = Scene::default();
        guest.add_symbol("Hero", SymbolKind::MovieClip, None);

        let report = host.merge(&guest, ImportTarget::Library);

        assert_eq!(report.renamed.len(), 1, "exactly one clash");
        assert_eq!(report.renamed[0].0, "Hero");
        assert_ne!(report.renamed[0].1, "Hero");
        assert_eq!(host.library().len(), 2, "both symbols survive");

        // The host's original is still the graphic it always was.
        let original = host.library().find_by_name("Hero").unwrap();
        assert_eq!(original.kind, SymbolKind::Graphic);
    }

    /// Two incoming symbols wanting the same name must not collide with each
    /// other either — names are resolved one at a time against the growing
    /// library, not all at once against the original.
    #[test]
    fn two_incoming_symbols_wanting_one_name_both_survive() {
        let mut host = Scene::default();
        host.add_symbol("Hero", SymbolKind::Graphic, None);

        let mut first = Scene::default();
        first.add_symbol("Hero", SymbolKind::Graphic, None);
        let mut second = Scene::default();
        second.add_symbol("Hero", SymbolKind::Graphic, None);

        host.merge(&first, ImportTarget::Library);
        host.merge(&second, ImportTarget::Library);

        assert_eq!(host.library().len(), 3);
        let names: std::collections::BTreeSet<&str> =
            host.library().iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names.len(), 3, "all three names are distinct: {names:?}");
    }

    /// Ids handed out after a merge must not repeat ones the merge just used.
    #[test]
    fn later_edits_do_not_reuse_an_imported_id() {
        let mut host = document("Host", 10.0);
        let guest = document("Guest", 99.0);
        host.merge(&guest, ImportTarget::Stage);

        let existing: std::collections::BTreeSet<u64> =
            host.library().iter().map(|s| s.id.0).collect();

        let fresh = host.add_symbol("Afterwards", SymbolKind::Graphic, None);
        assert!(!existing.contains(&fresh.0), "the allocator reissued an id");
    }

    /// Every object across the whole document must still have a unique id,
    /// including artwork nested inside symbols.
    #[test]
    fn every_object_id_is_still_unique_after_a_merge() {
        let mut host = document("Host", 10.0);
        let guest = document("Guest", 99.0);
        host.merge(&guest, ImportTarget::Stage);

        let mut seen = std::collections::BTreeSet::new();
        let stage = host.stage_layers().iter().flat_map(|l| l.all_objects());
        let nested = host
            .library()
            .iter()
            .flat_map(|s| s.layers.iter().flat_map(|l| l.all_objects()));
        for object in stage.chain(nested) {
            assert!(
                seen.insert(object.id.0),
                "object id {} appears twice",
                object.id.0
            );
        }
    }

    /// Layer folders must survive the renumbering, pointing at the *copied*
    /// folder rather than at the original document's layer.
    #[test]
    fn a_layer_folder_still_holds_its_children_after_merging() {
        let mut guest = Scene::default();
        let folder = guest.add_layer("Folder", crate::layer::LayerKind::Folder);
        let child = guest.add_layer("Child", crate::layer::LayerKind::Normal);
        guest.update_layer(child, |l| l.parent = Some(folder));

        let mut host = Scene::default();
        host.merge(&guest, ImportTarget::Stage);

        let copied_folder = host
            .stage_layers()
            .iter()
            .find(|l| l.name == "Folder")
            .expect("the folder came across");
        let copied_child = host
            .stage_layers()
            .iter()
            .find(|l| l.name == "Child")
            .expect("the child came across");

        assert_eq!(
            copied_child.parent,
            Some(copied_folder.id),
            "the child must point at the copied folder"
        );
        assert_ne!(
            copied_folder.id, folder,
            "and the folder must have been renumbered"
        );
    }

    /// An instance whose symbol is not in the file cannot be repaired, and
    /// must not be repointed at an unrelated local symbol that happens to
    /// share the number.
    #[test]
    fn a_dangling_instance_is_left_dangling_rather_than_mispointed() {
        let mut host = Scene::default();
        let decoy = host.add_symbol("Decoy", SymbolKind::Graphic, None);

        // A guest whose instance refers to a symbol it does not contain, using
        // the same number the host gave its decoy.
        let mut guest = Scene::default();
        let layer = guest.layers().iter().next().unwrap().id;
        let orphan = Object::instance_of(guest.next_object_id(), decoy);
        guest.add_object_at(layer, 0, orphan);

        host.merge(&guest, ImportTarget::Stage);

        let imported = host
            .stage_layers()
            .iter()
            .flat_map(|l| l.all_objects())
            .filter_map(|o| o.instance())
            .find(|i| i.symbol == decoy);

        assert!(
            imported.is_some(),
            "the reference is left as it was, drawing nothing, rather than \
             being silently repointed at a different symbol"
        );
    }
}
