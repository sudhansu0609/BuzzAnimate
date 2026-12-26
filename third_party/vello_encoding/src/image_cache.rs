// Copyright 2022 the Vello Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use guillotiere::{AllocId, AtlasAllocator, size2};
use peniko::ImageData;
use std::collections::HashMap;
use std::collections::hash_map::Entry;

const DEFAULT_ATLAS_SIZE: i32 = 1024;
const MAX_ATLAS_SIZE: i32 = 8192;
const EVICT_AFTER_GENERATIONS: u64 = 2;

#[derive(Default)]
pub struct Images<'a> {
    /// Width of the square image atlas texture.
    pub width: u32,
    /// Height of the square image atlas texture.
    pub height: u32,
    /// Number of resident images evicted during the current resolve pass.
    ///
    /// This is only used for renderer-side debug logging.
    pub evicted: usize,
    /// Images that must be uploaded in the current resolve pass, with atlas locations.
    pub images: &'a [(ImageData, u32, u32)],
}

#[derive(Clone)]
struct ResidentImage {
    image: ImageData,
    alloc_id: AllocId,
    x: u32,
    y: u32,
    dirty: bool,
    last_used_generation: u64,
}

pub(crate) struct ImageCache {
    atlas: AtlasAllocator,
    /// Maximum side length for the square image atlas texture.
    max_size: i32,
    /// Monotonic counter for resolve passes, used to track when resident images were last used.
    generation: u64,
    /// Number of resident images evicted during the current resolve pass.
    ///
    /// This is exposed through [`Images::evicted`] for renderer-side debug logging, and also
    /// prevents repeated stale-eviction scans during the same resolve pass.
    evicted_in_resolve: usize,
    /// Map from image blob id to atlas residency.
    map: HashMap<u64, ResidentImage>,
    /// Images that must be uploaded in the current resolve pass, with atlas locations.
    images: Vec<(ImageData, u32, u32)>,
    /// The images [`Self::pack_afresh`] was last asked to lay out, so a set that
    /// cannot fit is not laid out and uploaded again on every frame.
    packed_afresh: Vec<u64>,
    /// Smaller copies made for frames whose images do not all fit, by image and
    /// how many times smaller, with the resolve pass that last used each.
    smaller: HashMap<(u64, u32), (ImageData, u64)>,
}

/// An image a frame wants, for [`ImageCache::times_smaller`].
pub(crate) struct Wanted {
    pub(crate) image: ImageData,
    /// The most device pixels one of its texels covers anywhere in the frame.
    pub(crate) magnified: f32,
    /// Whether every use of it can be drawn from a smaller copy.
    pub(crate) can_shrink: bool,
}

/// What the smaller copies may hold before those out of use are let go.
const MAX_SMALLER_BYTES: usize = 256 * 1024 * 1024;

impl Default for ImageCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ImageCache {
    pub(crate) fn new() -> Self {
        Self::new_with_sizes(DEFAULT_ATLAS_SIZE, MAX_ATLAS_SIZE)
    }

    fn new_with_sizes(initial_size: i32, max_size: i32) -> Self {
        Self {
            atlas: AtlasAllocator::new(size2(initial_size, initial_size)),
            max_size,
            generation: 0,
            evicted_in_resolve: 0,
            map: HashMap::default(),
            images: Vec::default(),
            packed_afresh: Vec::new(),
            smaller: HashMap::default(),
        }
    }

    /// **How many times smaller each image must be for all of them to fit the
    /// atlas together**, and whether they then do.
    ///
    /// An image without a slot is not drawn at all, so a shot of three
    /// 5120x2880 pictures lost one of them: a car being drawn over vanished
    /// under the brush (user 2026-12-25). The big image with the most texels to
    /// a device pixel, which has the least to lose, is halved until they fit.
    pub(crate) fn times_smaller(&self, wanted: &[Wanted]) -> (Vec<u32>, bool) {
        let mut times = vec![1; wanted.len()];
        let side = self.max_size as u64;
        let area: u64 = wanted.iter().map(|w| u64::from(w.image.width) * u64::from(w.image.height)).sum();
        let long = wanted.iter().any(|w| u64::from(w.image.width.max(w.image.height)) * 2 > side);
        if area * 8 <= side * side && !long {
            return (times, true);
        }
        loop {
            let sizes: Vec<(u32, u32)> = wanted.iter().zip(&times).map(|(w, t)| smaller_size(&w.image, *t)).collect();
            if self.fits_together(&sizes) {
                return (times, true);
            }
            let of = |i: usize| u64::from(sizes[i].0) * u64::from(sizes[i].1);
            let biggest = (0..sizes.len()).filter(|i| wanted[*i].can_shrink).map(of).max().unwrap_or(0);
            // Texels to a device pixel as it now is.
            let spare = |i: usize| 1.0 / (wanted[i].magnified.max(1e-6) * times[i] as f32);
            let next = (0..sizes.len())
                .filter(|i| wanted[*i].can_shrink && of(*i) > 1 && of(*i) * 4 >= biggest)
                .max_by(|a, b| {
                    spare(*a)
                        .total_cmp(&spare(*b))
                        .then(of(*a).cmp(&of(*b)))
                        .then(wanted[*b].image.data.id().cmp(&wanted[*a].image.data.id()))
                });
            let Some(i) = next else {
                return (times, false);
            };
            times[i] *= 2;
        }
    }

    /// Would images of these sizes fit an atlas of their own, laid out as
    /// [`Self::pack_afresh`] does?
    fn fits_together(&self, sizes: &[(u32, u32)]) -> bool {
        let mut sizes = sizes.to_vec();
        sizes.sort_by_key(|(w, h)| std::cmp::Reverse((*h.max(w), *h, *w)));
        let mut atlas = AtlasAllocator::new(size2(self.max_size, self.max_size));
        sizes.iter().all(|(w, h)| atlas.allocate(size2(*w as _, *h as _)).is_some())
    }

    /// The copy of `image` that is `times` smaller, made once.
    pub(crate) fn smaller_copy(&mut self, image: &ImageData, times: u32) -> ImageData {
        if times <= 1 {
            return image.clone();
        }
        let key = (image.data.id(), times);
        if !self.smaller.contains_key(&key) {
            let mut held: usize = self.smaller.values().map(|(i, _)| i.data.data().len()).sum();
            while held > MAX_SMALLER_BYTES {
                let oldest = self
                    .smaller
                    .iter()
                    .filter(|(_, (_, used))| *used != self.generation)
                    .min_by_key(|(_, (_, used))| *used)
                    .map(|(k, _)| *k);
                let Some((gone, _)) = oldest.and_then(|k| self.smaller.remove(&k)) else { break };
                held -= gone.data.data().len();
            }
            self.smaller.insert(key, (shrunk(image, times), self.generation));
        }
        let (copy, used) = self.smaller.get_mut(&key).expect("just made");
        *used = self.generation;
        copy.clone()
    }

    pub(crate) fn begin_resolve(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.evicted_in_resolve = 0;
        self.images.clear();
    }

    pub(crate) fn restart_resolve_pass(&mut self) {
        self.images.clear();
        let previous_generation = self.generation.wrapping_sub(1);
        for resident in self.map.values_mut() {
            if resident.last_used_generation == self.generation {
                resident.last_used_generation = previous_generation;
            }
        }
    }

    pub(crate) fn images(&self) -> Images<'_> {
        Images {
            width: self.atlas.size().width as u32,
            height: self.atlas.size().height as u32,
            evicted: self.evicted_in_resolve,
            images: &self.images,
        }
    }

    pub(crate) fn bump_size(&mut self) -> bool {
        let mut new_size = self.atlas.size().width * 2;
        while new_size <= self.max_size {
            if self.repack_to_size(new_size) {
                self.images.clear();
                return true;
            }
            new_size *= 2;
        }
        false
    }

    pub(crate) fn get_or_insert(&mut self, image: &ImageData) -> Option<(u32, u32)> {
        match self.map.entry(image.data.id()) {
            Entry::Occupied(mut occupied) => {
                let resident = occupied.get_mut();
                let xy = (resident.x, resident.y);
                if resident.last_used_generation != self.generation {
                    resident.last_used_generation = self.generation;
                    if resident.dirty {
                        self.images
                            .push((resident.image.clone(), resident.x, resident.y));
                    }
                }
                Some(xy)
            }
            Entry::Vacant(vacant) => {
                let alloc = self
                    .atlas
                    .allocate(size2(image.width as _, image.height as _))?;
                let x = alloc.rectangle.min.x as u32;
                let y = alloc.rectangle.min.y as u32;
                let resident = ResidentImage {
                    image: image.clone(),
                    alloc_id: alloc.id,
                    x,
                    y,
                    dirty: true,
                    last_used_generation: self.generation,
                };
                self.images.push((image.clone(), x, y));
                vacant.insert(resident);
                Some((x, y))
            }
        }
    }

    pub(crate) fn finish_resolve(&mut self) {
        for resident in self.map.values_mut() {
            if resident.last_used_generation == self.generation {
                resident.dirty = false;
            }
        }
    }

    pub(crate) fn mark_dirty(&mut self, image: &ImageData) {
        if let Some(resident) = self.map.get_mut(&image.data.id()) {
            resident.dirty = true;
        }
    }

    pub(crate) fn can_fit_image(&self, image: &ImageData) -> bool {
        image.width <= self.atlas.size().width as u32
            && image.height <= self.atlas.size().height as u32
    }

    pub(crate) fn evict_stale_entries(&mut self) -> bool {
        if self.evicted_in_resolve != 0 {
            return false;
        }
        let Some(stale_before) = self.generation.checked_sub(EVICT_AFTER_GENERATIONS) else {
            return false;
        };
        for (_id, resident) in self
            .map
            .extract_if(|_, resident| resident.last_used_generation < stale_before)
        {
            self.atlas.deallocate(resident.alloc_id);
            self.evicted_in_resolve += 1;
        }
        self.evicted_in_resolve != 0
    }

    /// Evict the least recently used resident image that the current resolve pass has not
    /// asked for, so a new image can take its place *now*.
    ///
    /// [`Self::evict_stale_entries`] only frees images unused for
    /// [`EVICT_AFTER_GENERATIONS`] passes. With the atlas already at its maximum size that
    /// leaves a newly needed image unallocated — and so not drawn at all — for that many
    /// frames whenever the previous frame's images fill the atlas: a cut to a new full-frame
    /// background drew the stage's background colour for two frames, a white flash. This is
    /// the fallback for exactly that case. An image already used by this pass is never
    /// evicted, so nothing the frame has placed can lose its slot; returns `false` when every
    /// resident image is in use.
    pub(crate) fn evict_least_recent(&mut self) -> bool {
        let generation = self.generation;
        let Some(id) = self
            .map
            .iter()
            .filter(|(_, resident)| resident.last_used_generation != generation)
            .min_by_key(|(_, resident)| resident.last_used_generation)
            .map(|(id, _)| *id)
        else {
            return false;
        };
        if let Some(resident) = self.map.remove(&id) {
            self.atlas.deallocate(resident.alloc_id);
            self.evicted_in_resolve += 1;
        }
        true
    }

    /// **Lay the atlas out again with `wanted` alone, largest first.** Returns
    /// whether it did, after which the resolve pass must start over.
    ///
    /// Evicting one image at a time leaves holes between those this pass has
    /// already placed, and an image that would fit in an atlas of this frame's
    /// own may fit in none of them: it was then not drawn at all, so what a
    /// frame showed depended on the frames before it (a wall missing from a
    /// shot exported after another film, 2026-12-24).
    ///
    /// `they_fit`: [`Self::times_smaller`] found that they all will, so it is
    /// worth doing however often others scatter the atlas in between.
    pub(crate) fn pack_afresh<'a>(&mut self, wanted: impl Iterator<Item = &'a ImageData>, they_fit: bool) -> bool {
        let mut all: Vec<&ImageData> = wanted.filter(|image| self.can_fit_image(image)).collect();
        all.sort_by_key(|image| (std::cmp::Reverse((image.height.max(image.width), image.height, image.width)), image.data.id()));
        all.dedup_by_key(|image| image.data.id());
        let ids: Vec<u64> = all.iter().map(|image| image.data.id()).collect();
        if ids == self.packed_afresh && !they_fit {
            return false;
        }
        self.packed_afresh = ids;
        self.atlas = AtlasAllocator::new(if they_fit { size2(self.max_size, self.max_size) } else { self.atlas.size() });
        self.evicted_in_resolve += self.map.len();
        self.map.clear();
        self.images.clear();
        for image in all {
            if let Some(alloc) = self.atlas.allocate(size2(image.width as _, image.height as _)) {
                self.map.insert(
                    image.data.id(),
                    ResidentImage {
                        image: image.clone(),
                        alloc_id: alloc.id,
                        x: alloc.rectangle.min.x as u32,
                        y: alloc.rectangle.min.y as u32,
                        dirty: true,
                        last_used_generation: self.generation.wrapping_sub(1),
                    },
                );
            }
        }
        true
    }

    fn repack_to_size(&mut self, size: i32) -> bool {
        let mut atlas = AtlasAllocator::new(size2(size, size));
        let mut entries: Vec<_> = self.map.iter().collect();
        entries.sort_by_key(|(id, _)| *id);
        let mut map = HashMap::with_capacity(self.map.len());
        for (id, resident) in entries {
            let Some(alloc) =
                atlas.allocate(size2(resident.image.width as _, resident.image.height as _))
            else {
                return false;
            };
            let mut resident = resident.clone();
            resident.alloc_id = alloc.id;
            resident.x = alloc.rectangle.min.x as u32;
            resident.y = alloc.rectangle.min.y as u32;
            resident.dirty = true;
            map.insert(*id, resident);
        }
        self.atlas = atlas;
        self.map = map;
        true
    }
}

/// The size of the copy of `image` that is `times` smaller.
fn smaller_size(image: &ImageData, times: u32) -> (u32, u32) {
    (image.width.div_ceil(times).max(1), image.height.div_ceil(times).max(1))
}

/// Each pixel the mean of those it stands for, weighted by how solid they are.
fn shrunk(image: &ImageData, times: u32) -> ImageData {
    let (w, h) = smaller_size(image, times);
    let (sw, sh, nw, nh) = (image.width as usize, image.height as usize, w as usize, h as usize);
    let src = image.data.data();
    let straight = matches!(image.alpha_type, peniko::ImageAlphaType::Alpha);
    let mut out = vec![0_u8; nw * nh * 4];
    for (y, row) in out.chunks_exact_mut(nw * 4).enumerate() {
        let (y0, y1) = (y * sh / nh, (y + 1) * sh / nh);
        for (x, to) in row.chunks_exact_mut(4).enumerate() {
            let (x0, x1) = (x * sw / nw, (x + 1) * sw / nw);
            let (mut colour, mut solid) = ([0_u64; 3], 0_u64);
            for from in (y0..y1).flat_map(|sy| src[(sy * sw + x0) * 4..(sy * sw + x1) * 4].chunks_exact(4)) {
                let weight = if straight { u64::from(from[3]) } else { 1 };
                solid += u64::from(from[3]);
                for c in 0..3 {
                    colour[c] += u64::from(from[c]) * weight;
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u64;
            let over = if straight { solid } else { n };
            if over > 0 {
                for c in 0..3 {
                    to[c] = ((colour[c] + over / 2) / over) as u8;
                }
            }
            to[3] = ((solid + n / 2) / n.max(1)) as u8;
        }
    }
    ImageData { data: peniko::Blob::new(std::sync::Arc::new(out)), format: image.format, width: w, height: h, alpha_type: image.alpha_type }
}

#[cfg(test)]
mod tests {
    use super::*;
    use peniko::{Blob, ImageAlphaType, ImageFormat};
    use std::sync::Arc;

    fn image(id_byte: u8, width: u32, height: u32) -> ImageData {
        let len = (width * height * 4) as usize;
        ImageData {
            data: Blob::new(Arc::new(vec![id_byte; len])),
            format: ImageFormat::Rgba8,
            width,
            height,
            alpha_type: ImageAlphaType::Alpha,
        }
    }

    #[test]
    fn atlas_size_persists_after_growth() {
        let mut cache = ImageCache::new_with_sizes(16, 64);
        assert_eq!(cache.atlas.size().width, 16);
        assert!(cache.bump_size());
        assert_eq!(cache.atlas.size().width, 32);
        cache.begin_resolve();
        assert_eq!(cache.atlas.size().width, 32);
    }

    #[test]
    fn resident_entries_are_reused_across_resolves() {
        let mut cache = ImageCache::new_with_sizes(32, 64);
        let image = image(7, 8, 8);

        cache.begin_resolve();
        let first = cache.get_or_insert(&image).unwrap();
        assert_eq!(cache.images.len(), 1);
        cache.finish_resolve();

        cache.begin_resolve();
        let second = cache.get_or_insert(&image).unwrap();
        assert_eq!(first, second);
        assert_eq!(cache.images.len(), 0);
        assert_eq!(cache.map.len(), 1);
    }

    #[test]
    fn marked_dirty_resident_entries_are_uploaded_again() {
        let mut cache = ImageCache::new_with_sizes(32, 64);
        let image = image(7, 8, 8);

        cache.begin_resolve();
        let first = cache.get_or_insert(&image).unwrap();
        cache.finish_resolve();

        cache.mark_dirty(&image);
        cache.begin_resolve();
        let second = cache.get_or_insert(&image).unwrap();
        assert_eq!(first, second);
        assert_eq!(cache.images.len(), 1);
        assert_eq!(cache.images[0].0.data.id(), image.data.id());
        assert_eq!((cache.images[0].1, cache.images[0].2), first);
        cache.finish_resolve();

        cache.begin_resolve();
        assert_eq!(cache.get_or_insert(&image), Some(first));
        assert_eq!(cache.images.len(), 0);
    }

    #[test]
    fn marked_dirty_unused_entries_stay_dirty() {
        let mut cache = ImageCache::new_with_sizes(32, 64);
        let image = image(7, 8, 8);

        cache.begin_resolve();
        let xy = cache.get_or_insert(&image).unwrap();
        cache.finish_resolve();

        cache.mark_dirty(&image);
        cache.begin_resolve();
        cache.finish_resolve();

        cache.begin_resolve();
        assert_eq!(cache.get_or_insert(&image), Some(xy));
        assert_eq!(cache.images.len(), 1);
    }

    #[test]
    fn stale_entries_can_be_evicted_under_pressure() {
        let mut cache = ImageCache::new_with_sizes(16, 16);
        let image_a = image(1, 10, 10);
        let image_b = image(2, 10, 10);

        cache.begin_resolve();
        assert!(cache.get_or_insert(&image_a).is_some());

        cache.begin_resolve();

        cache.begin_resolve();
        cache.begin_resolve();
        assert!(cache.get_or_insert(&image_b).is_none());
        assert!(cache.evict_stale_entries());
        assert!(cache.get_or_insert(&image_b).is_some());
        assert!(!cache.map.contains_key(&image_a.data.id()));
    }

    #[test]
    fn stale_entries_are_evicted_at_most_once_per_resolve() {
        let mut cache = ImageCache::new_with_sizes(32, 32);
        let image_a = image(1, 8, 8);
        let image_b = image(2, 8, 8);

        cache.begin_resolve();
        assert!(cache.get_or_insert(&image_a).is_some());
        cache.finish_resolve();

        cache.begin_resolve();
        assert!(cache.get_or_insert(&image_b).is_some());
        cache.finish_resolve();

        cache.begin_resolve();
        cache.begin_resolve();
        cache.begin_resolve();

        assert!(cache.evict_stale_entries());
        assert!(!cache.evict_stale_entries());
    }

    /// The white flash: the atlas is at its maximum size and full of the previous frame's
    /// images, and the next frame needs a new one. It must fit on *this* frame, by evicting
    /// an image this frame does not use — not two frames later when that image is stale.
    #[test]
    fn a_full_atlas_makes_room_for_a_new_image_at_once() {
        let mut cache = ImageCache::new_with_sizes(16, 16);
        // Two 16x8 images fill a 16x16 atlas, as two 5120x2880 backgrounds fill 8192x8192.
        let a = image(1, 16, 8);
        let b = image(2, 16, 8);
        let c = image(3, 16, 8);

        cache.begin_resolve();
        assert!(cache.get_or_insert(&a).is_some());
        assert!(cache.get_or_insert(&b).is_some());
        cache.finish_resolve();

        // The next frame keeps B and cuts to C.
        cache.begin_resolve();
        assert!(cache.get_or_insert(&b).is_some());
        assert!(cache.get_or_insert(&c).is_none(), "the atlas is full");
        assert!(!cache.evict_stale_entries(), "A was used one frame ago: not stale yet");
        assert!(!cache.bump_size(), "the atlas is at its maximum size");
        assert!(cache.evict_least_recent());
        assert!(cache.get_or_insert(&c).is_some(), "C is drawn on this frame");
        assert!(!cache.map.contains_key(&a.data.id()), "A, unused this frame, made way");
        assert!(cache.map.contains_key(&b.data.id()), "B, used this frame, kept its slot");
        assert_eq!(cache.images.last().map(|i| i.0.data.id()), Some(c.data.id()), "C is uploaded");
    }

    /// The wall missing from a shot: everything the frame wants fits, but not
    /// in the holes left between what was placed first.
    #[test]
    fn a_scattered_atlas_is_laid_out_again_for_the_frame() {
        let mut cache = ImageCache::new_with_sizes(16, 16);
        let small: Vec<_> = (0..4).map(|i| image(i, 8, 4)).collect();
        let stale: Vec<_> = (10..14).map(|i| image(i, 8, 4)).collect();
        cache.begin_resolve();
        for (a, b) in small.iter().zip(&stale) {
            assert!(cache.get_or_insert(a).is_some() && cache.get_or_insert(b).is_some());
        }
        cache.finish_resolve();

        let wall = image(20, 16, 8);
        cache.begin_resolve();
        for a in &small {
            cache.get_or_insert(a);
        }
        while cache.get_or_insert(&wall).is_none() && cache.evict_least_recent() {}
        let wanted = || small.iter().chain([&wall]);
        if cache.get_or_insert(&wall).is_none() {
            assert!(cache.pack_afresh(wanted(), false));
            cache.restart_resolve_pass();
        }
        for image in wanted() {
            assert!(cache.get_or_insert(image).is_some(), "all of it fits");
        }
        assert_eq!(cache.images.len(), 5, "and all of it is uploaded");
        cache.finish_resolve();
        // A set that was laid out once is not laid out again every frame.
        assert!(!cache.pack_afresh(wanted(), false));
    }

    #[test]
    fn the_picture_with_the_least_to_lose_is_made_smaller() {
        let cache = ImageCache::new_with_sizes(16, 64);
        let want = |id, w, h, magnified, can_shrink| Wanted { image: image(id, w, h), magnified, can_shrink };
        // Two fill the atlas; a third has nowhere to go.
        let two = [want(1, 40, 32, 0.3, true), want(2, 40, 32, 1.0, true)];
        assert_eq!(cache.times_smaller(&two), (vec![1, 1], true), "what fits is left alone");
        let mut three = vec![want(1, 40, 32, 1.0, true), want(2, 40, 32, 0.3, true), want(3, 40, 32, 1.0, true)];
        assert_eq!(cache.times_smaller(&three), (vec![1, 2, 1], true), "the one shown smallest");
        three[1].can_shrink = false;
        assert_eq!(cache.times_smaller(&three), (vec![2, 1, 1], true), "or the next that can be");
        three.iter_mut().for_each(|w| w.can_shrink = false);
        assert!(!cache.times_smaller(&three).1);
        let crowd: Vec<_> = (0..20).map(|i| want(i, 40, 32, 0.5, true)).collect();
        assert!(cache.times_smaller(&crowd).1, "any number of them fit in the end");
    }

    #[test]
    fn a_smaller_copy_keeps_its_colours_and_is_made_once() {
        let mut cache = ImageCache::new_with_sizes(16, 64);
        // A red pixel beside a clear blue one: red, half as solid, never purple.
        let two = ImageData { data: Blob::new(Arc::new(vec![255, 0, 0, 255, 0, 0, 255, 0])), format: ImageFormat::Rgba8, width: 2, height: 1, alpha_type: ImageAlphaType::Alpha };
        let one = cache.smaller_copy(&two, 2);
        assert_eq!((one.width, one.height, one.data.data()), (1, 1, &[255, 0, 0, 128][..]));
        assert_eq!(cache.smaller_copy(&two, 2).data.id(), one.data.id());
        assert_eq!(cache.smaller_copy(&two, 1).data.id(), two.data.id());
    }

    #[test]
    fn an_image_used_by_this_frame_is_never_evicted() {
        let mut cache = ImageCache::new_with_sizes(16, 16);
        let (a, b, c) = (image(1, 16, 8), image(2, 16, 8), image(3, 16, 8));
        cache.begin_resolve();
        assert!(cache.get_or_insert(&a).is_some());
        assert!(cache.get_or_insert(&b).is_some());
        // The same frame asks for a third: there is nothing it may take.
        assert!(cache.get_or_insert(&c).is_none());
        assert!(!cache.evict_least_recent());
        assert_eq!(cache.map.len(), 2);
    }

    #[test]
    fn failed_repack_leaves_existing_residency_unchanged() {
        let mut cache = ImageCache::new_with_sizes(16, 16);
        let image = image(1, 12, 12);

        cache.begin_resolve();
        let xy = cache.get_or_insert(&image).unwrap();

        assert!(!cache.repack_to_size(8));
        assert_eq!(cache.atlas.size().width, 16);
        assert_eq!(cache.get_or_insert(&image), Some(xy));
        assert_eq!(cache.map.len(), 1);
    }
}
