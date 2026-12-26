//! Serialisable mirror of [`buzz_scene::Scene`].
//!
//! # Why a separate set of types
//!
//! Deriving `Serialize` directly on the runtime model would weld the file
//! format to internal struct layout: renaming a field or reordering an enum
//! would silently change the format and break every saved document. These DTOs
//! are a deliberate seam. The runtime model is free to evolve; the format
//! changes only when [`FORMAT_VERSION`] says so.
//!
//! # Two representation choices worth stating
//!
//! * **Paths are SVG strings.** Serialising `PathEl` as JSON enums is verbose —
//!   a 200-segment path becomes a wall of objects. `to_svg`/`from_svg` is
//!   compact, diff-friendly, and matches what SVG and XFL already do. It is
//!   also *lossless*: kurbo formats coordinates with Rust's `Display` for
//!   `f64`, which emits the shortest string that round-trips exactly. A test
//!   pins that down for extreme values.
//! * **Colours are `#RRGGBBAA` strings.** peniko can serialise `Color` itself,
//!   but that ties the format to peniko's internal representation across
//!   versions. Hex is stable, readable, and what every other vector format
//!   uses.

use std::sync::Arc;

use buzz_geom::{Affine, BezPath, FillMode, Size};
use buzz_scene::{
    ColorTransform, FillSpec, Gradient, GradientKind, GradientSpread, Layer, LayerHeight, LayerId,
    LayerKind, LoopMode, Object, ObjectId, ObjectKind, Paint, PaintBlend, Scene, ShapeData,
    StageProperties, StrokeSpec, Symbol, SymbolId, SymbolInstance, SymbolKind, Tween,
};
use peniko::Color;
use serde::{Deserialize, Serialize};

/// Bumped only for a breaking change to the on-disk layout.
///
/// * **1** — layers held a flat object list.
/// * **2** — layers hold keyframes, and the document has a camera track.
/// * **3** — a library of symbols, instance objects, and tweens on keyframes.
/// * **4** — shapes carry a paint blend, so build-up strokes survive a save.
/// * **5** — layers carry a depth, and the camera a focal distance.
/// * **6** — armatures and warped artwork: rigging, in Phase 7.
/// * **7** — sound: a library of clips, and sounds attached to keyframes.
/// * **8** — lights: a sun, a sky and lamps, and the shading they imply.
/// * **12** — a looping section: a range of frames the export repeats.
/// * **13** — named swatches, in folders: the document's palette.
/// * **14** — a transformation point per object.
/// * **15** — the inverse mask: a layer kind that hides what it covers.
/// * **16** — gradients: a fill or a stroke can be a ramp rather than a colour.
/// * **17** — bitmaps: a fill can be an image. The pictures live in `media/`
///   beside the sounds, one entry each, and a fill refers to one by id — so a
///   photograph placed forty times is stored once and `document.json` stays a
///   text file. A document with no bitmap is written exactly as version 16
///   wrote it.
///
/// Version 16 makes `color` optional on a fill and a stroke, and adds a
/// `gradient` beside it, of which exactly one is ever written. Older files
/// always carry `color` and never carry `gradient`, which is exactly what a
/// solid paint deserialises to — so every one of them still loads, and a
/// document that uses no gradient is written byte-identically to what version
/// 15 wrote.
///
/// Version 15 is a new *value*, not a new field: a document that has no
/// inverse mask is byte-identical to the one version 14 wrote. The bump is
/// still right, because a version 14 build reading a file that uses one would
/// fail on the unknown layer kind, and the version number is how it says so.
///
/// Every older version still loads. Version 1's flat list becomes a single
/// keyframe at frame 0, which is exactly what it meant; version 2 simply has
/// no library and no tweens, and both default to empty. Keeping those paths is
/// cheap and it exercises the version check for real rather than in theory.
///
/// * **20** — the compositor: the stage carries a `PostSettings` (bloom, grade,
///   vignette, grain). Absent in every older file and in any document with the
///   look left at its default, so a document with no effects is written exactly
///   as version 19 wrote it.
/// * **21** — 2.5D: lights carry a `LightTrack` so a sun can swing through a
///   shot; the stage carries `sort_by_depth`; the camera carries a keyable
///   aperture; and the camera carries named angles. Every one is absent in older
///   files and in any document that does not use it, so a document that keyframes
///   nothing is written exactly as version 20 wrote it.
/// * **22** — a lamp carries a `glow`: how much of its light is drawn as a pool
///   over the frame, which is what makes a lamp read as a lamp rather than as a
///   flat tint. Absent in older files, where it reads as full strength — the
///   honest reading of a lamp saved when there was no other kind.
/// * **23** — the `gloom`: a wall of darkness with a bearing, a throw and a
///   width, which is a new *kind* of light rather than a new field on the old
///   ones. It reuses `position` for where the wall stands and `azimuth` for
///   which way it faces, because those are the same two questions a lamp and a
///   sun already answer, and adds `throw` and `width`. A version 22 build
///   reading a file that uses one would load it as a sky — the fallback every
///   unknown kind takes — so the bump is how the file says not to.
/// * **24** — a light carries a `flicker`: how much it gutters, which is what
///   turns a lamp into a fire. Absent in older files and in every steady light,
///   so a document with no fire in it is written exactly as version 23 wrote it.
/// * **25** — a light carries a `rim`: how brightly it glows the outside edge of
///   the artwork it reaches. Absent in older files and in every light that does
///   not rim, which is the default, so a document that never asks for one is
///   written exactly as version 24 wrote it.
/// * **26** — an armature carries the name of the rig `pattern` it was
///   assembled from, so the Rigging panel can show a character's slots again a
///   week later and take a redrawn arm back into the one it belongs in. Absent
///   in older files and in every rig built a bone at a time with the Bone tool,
///   which is what a rig from version 25 is — those load with no pattern and
///   are written exactly as version 25 wrote them.
/// * **27** — an object carries a stack of live `modifiers` (a spring for
///   follow-through, a wiggle for idle motion), evaluated at draw time rather
///   than baked to keyframes. Absent in older files and in every object without
///   one, which is almost all of them, so an unchanged document is written
///   exactly as version 26 wrote it.
/// * **28** — a text object carries the `text` it was typed as (the string and
///   its size), so the words stay editable; the glyph outlines themselves are an
///   ordinary shape path. Absent in older files and in every non-text object, so
///   an unchanged document is written exactly as version 27 wrote it.
/// * **29** — an object may carry a `reverse` drawing (a whole nested object),
///   shown when it is turned to face away — a real turnaround rather than the
///   front mirrored. Absent in older files and in every object without a back,
///   so an unchanged document is written exactly as version 28 wrote it.
/// * **30** — a text object records the `font` family it was rendered with, so a
///   Hindi or calligraphy face survives a round-trip. Absent in older files and
///   in default-font text, so an unchanged document is written exactly as
///   version 29 wrote it.
/// * **31** — an image fill may `tile` (repeat seamlessly across its shape),
///   which is how procedural and bundled textures are drawn. Absent (and off)
///   for imported photos, so an unchanged document is written exactly as version
///   30 wrote it.
/// * **32** — a new `gradientmap` filter kind (a duotone recolour by
///   brightness), reusing the shadow/highlight colour keys. Files without one
///   are unchanged from version 31.
/// * **33** — the compositor gains posterise, halftone and hatching passes,
///   written flat on the post settings and defaulted off, so files without them
///   are unchanged from version 32.
/// * **34** — the camera carries a **focus pull**: `focus_keys`, each a focus
///   depth and an aperture at a frame, so focus can travel during a shot. The
///   static `aperture`/`focus_depth` stay and are what an empty list means, so a
///   document that never pulls focus is written exactly as version 33 wrote it.
/// * **35** — the camera carries a **shutter**: how long it stays open, as a
///   fraction of a frame, and how many instants across it an export adds up.
///   Zero — absent — is the infinitely fast shutter every older file has, so a
///   document without motion blur is written exactly as version 34 wrote it.
/// * **40** — a fill or a stroke may record **which palette swatch** its colour
///   came from. That link is what lets one change to a swatch repaint every
///   piece of artwork wearing it, everywhere in the document, instead of the
///   animator finding them by eye. Absent for every colour picked freehand,
///   which is every colour in every older file, so a document that uses no
///   linked colour is written exactly as version 39 wrote it.
/// * **39** — a bitmap records whether it was **painted** with the brush. That
///   is what lets a stroke fuse into the paint under it after the document has
///   been reopened; an imported picture is not paint and merges with nothing.
///   Absent for every image in every older file, which is the honest reading —
///   nothing before this could fuse.
/// * **38** — an object may carry a whole **turnaround**: drawings of itself
///   seen from other angles, each against the yaw it is the view of. A plain
///   back view still writes as `reverse`, exactly as version 29 introduced it,
///   so every document that has only a back is unchanged from version 37; the
///   new `views` list appears only once there is a third angle.
/// * **37** — a text object records **which cut** of its family it is set in
///   (bold, italic) and **how its lines line up**. Absent for regular,
///   left-aligned text, which is all text written before this, so an unchanged
///   document is written exactly as version 36 wrote it.
/// * **36** — a procedural texture is stored as its **recipe** rather than as a
///   baked tile: the image entry carries the kind, its two colours, how coarse
///   it is and how hard, and the container writes no media file for it. Absent
///   for every imported bitmap, which still travels as its own bytes, so a
///   document with no procedural texture in it is written exactly as version 35
///   wrote it. A file written *with* one and opened by an older build loses that
///   image, which is what the bump is for.
/// * **41** — the **blink** and **turn** modifiers, and an **ease on every
///   camera key**. All
///   are additive and both degrade quietly in an older build: an unknown
///   modifier kind is dropped on load, and a camera key with no ease reads as
///   the linear one every camera had before this. A document that uses neither
///   is written exactly as version 40 wrote it.
/// * **42** — a keyframe's tween can carry **per-property custom ease
///   curves** (`EasingSet`: `all`, `position`, `rotation`, `scale`), imported
///   from Animate's Motion Editor. Absent for every keyframe that does not
///   use one — which is nearly all of them — so a document with none in it is
///   written exactly as version 41 wrote it, and an older build simply never
///   sees the field.
/// * **43** — a bone carries an `offset`: where its head sits away from its
///   parent's tip, for a joint a chain's ordinary head-at-parent's-tip rule
///   does not reach. Zero for every bone the Bone tool ever dragged out,
///   which is exactly the old behaviour, so a document with no offset bone in
///   it is written exactly as version 42 wrote it.
/// * **44** — a layer carries a `highlight`: a colour picked to make it easy
///   to find in the timeline, independent of its automatic `color`. Absent
///   for every layer, which is every layer of every older document and most
///   layers of a newer one, so a document with no highlighted layer is
///   written exactly as version 43 wrote it.
/// * **45** — a text object carries `runs`: per-character styling — bold,
///   italic, size, colour or font on a chosen range, overriding the text's
///   own base wherever a run names something. Empty (and absent) for every
///   text object with no per-character styling, which is every text object
///   in every older document and most text in a newer one, so a document
///   with no styled run in it is written exactly as version 44 wrote it.
/// * **46** — a rig's artwork is written **once**, in the document's
///   `rig_parts` table, and each armature lists the table slots of its parts
///   (`part_refs`) instead of carrying the parts. A performance keys the rig
///   every other frame and every key holds the whole rig; written in full that
///   was megabytes per key (a 144-frame scene with five performing rigs came to
///   254 MB). Only the pose differs between keys, so the pose stays in the key
///   and the artwork is shared. A part is told apart from another by its
///   content, so the table holds exactly the distinct parts and nothing is
///   lost. Every older file still reads: `parts` is still understood inline,
///   and a file with no `rig_parts` has no refs to resolve.
/// * **47** — a library symbol carries a `set`: the ids of the sibling symbols
///   included in its set, which an instance of any of them can switch between
///   from Properties. Absent for every symbol with no set, which is every
///   symbol of every older document and most of a newer one, so a document
///   with no set in it is written exactly as version 46 wrote it.
/// * **48** — a layer carries `unlit`: **Ignore lights**, so the scene's
///   lights neither shade it nor make it cast a shadow (captions, title
///   cards). Absent for every lit layer, which is every layer of every older
///   document, so a document with no unlit layer is written exactly as
///   version 47 wrote it.
/// * **49** — a layer carries `casts_shadow: false`: **Cast shadow** off, so
///   the layer is still shaded and tinted by the scene's lights but throws
///   no cast shadow (set pieces dressed from the user's assets). Absent for
///   every layer that casts, which is every layer of every older document,
///   so a document with every layer casting is written exactly as version 48
///   wrote it.
/// * **50** — a brush stroke carries `brush`: the samples and profile it was
///   drawn from, so it can be re-widthed and re-smoothed later. Absent for
///   everything else, which is every object of every older document.
/// * **51** — the stage carries `auto_depth`: **Auto Depth**, every layer's
///   depth set from its name and its place in the timeline. Absent when off,
///   which is every older document, so a document without it is written
///   exactly as version 50 wrote it.
/// * **52** — a layer carries `edit_hidden`: hidden while its symbol is
///   edited, and drawn wherever the symbol is shown. Absent for every other
///   layer, which is every layer of every older document.
/// * **53** — a puppet folder lifted onto the main timeline carries
///   `puppet_instance`: the character instance it was lifted from. Absent on
///   every other layer, which is every layer of every older document.
/// * **54** — the document carries a **Shadow layer** (`shadow_layer`): each
///   stage object's own ground shadow, keyed on its row under the camera's.
///   Absent in every older file and in any document that never added it.
/// * **55** — a stroke's `dash` (Solid, Dashed, Dotted). Absent means Solid,
///   which is every stroke in every older file.
/// * **56** — an instance's `placed_as`: Graphic, Movie Clip or Button, where
///   the copy is placed as something its symbol is not. Absent means as the
///   symbol is, which is every instance in every older file. Its `last_frame`,
///   and a stroke's `ends`, likewise only where they are not the default.
///   From here a filter's numbers mean what Animate means by them; an older
///   film's are turned into those that draw it as before (`drawn_as_before`).
/// * **57** — the Shadow layer's `casters`: whether single strokes and loose
///   shapes cast too. Written only when they do; absent, which is every older
///   file, means symbols and objects only.
pub const FORMAT_VERSION: u32 = 57;

/// Anything that can go wrong converting to or from the document model.
#[derive(Debug, thiserror::Error)]
pub enum SerialError {
    #[error("unsupported document version {found}; this build reads up to {supported}")]
    UnsupportedVersion { found: u32, supported: u32 },
    #[error("could not parse path data: {0}")]
    BadPath(String),
    #[error("could not parse colour {0:?}; expected #RRGGBB or #RRGGBBAA")]
    BadColor(String),
    /// A value this build does not recognise, in a file whose version says it
    /// should. Refused rather than dropped: silently losing a filter would be
    /// worse than saying so.
    #[error("{0}")]
    Unsupported(String),
}

// ---------------------------------------------------------------------------
// Colour
// ---------------------------------------------------------------------------

fn color_to_hex(c: Color) -> String {
    let [r, g, b, a] = c.to_rgba8().to_u8_array();
    if a == 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

/// A shadow as long as the light's height says: what every file written before
/// the setting existed meant, and what it must keep meaning.
fn full_shadow_length() -> f32 {
    1.0
}

fn color_from_hex(s: &str) -> Result<Color, SerialError> {
    let hex = s.strip_prefix('#').unwrap_or(s);
    let byte = |i: usize| {
        u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| SerialError::BadColor(s.to_string()))
    };
    match hex.len() {
        6 => Ok(Color::from_rgba8(byte(0)?, byte(2)?, byte(4)?, 255)),
        8 => Ok(Color::from_rgba8(byte(0)?, byte(2)?, byte(4)?, byte(6)?)),
        _ => Err(SerialError::BadColor(s.to_string())),
    }
}

// ---------------------------------------------------------------------------
// DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentDto {
    pub format_version: u32,
    pub stage: StageDto,
    /// Front to back, as in the timeline.
    pub layers: Vec<LayerDto>,
    /// Highest id in use, so the allocator can resume safely.
    ///
    /// Symbols, layers and objects all draw from one allocator, so one figure
    /// covers all three — but it must be taken across the library as well as
    /// the stage, or a reopened document could hand out a symbol's id again.
    pub max_id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<CameraDto>,
    /// Version 3. Absent in older files, which had no symbols.
    #[serde(default, skip_serializing_if = "LibraryDto::is_empty")]
    pub library: LibraryDto,
    /// Imported sounds. Version 7. The audio itself lives in `media/`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sounds: Vec<SoundAssetDto>,
    /// The lights. Version 8. Absent in every older file, and absent again in
    /// any document that has none — which is most of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lights: Option<LightRigDto>,
    /// The looping section. Version 12. Absent in older files and in any
    /// document that does not loop, which is most of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub looping: Option<LoopDto>,
    /// The palette. Version 13. Absent in older files, which get the default
    /// palette on the way in — which is what they effectively had.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub swatches: Vec<SwatchDto>,
    /// Palette folders, including empty ones. Version 13.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub swatch_folders: Vec<String>,
    /// Imported bitmaps. Version 17. The files live in `media/`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageAssetDto>,
    /// **The prose the scene was directed from.** Absent in every older file
    /// and in every scene built by hand, which is most of them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub brief: String,
    /// Every distinct rig part in the document, each written once. Version 46.
    ///
    /// An armature names its parts by slot number (`part_refs`), so a rig keyed
    /// a hundred times costs its artwork once. A part may refer to a slot only
    /// *before* its own, which is what lets the table be read in one pass and
    /// makes a cycle impossible to write.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rig_parts: Vec<RigPartDto>,
    /// The Shadow layer. Version 54. Absent when it was never added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow_layer: Option<ShadowLayerDto>,
}

/// **The Shadow layer**, as written: its switches and its keys. See
/// [`buzz_scene::shadow_layer`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShadowLayerDto {
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    #[serde(default, skip_serializing_if = "casts_as_usual")]
    pub casters: buzz_scene::ShadowCasters,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<ShadowKeyDto>,
}

/// One key on the Shadow row: every object's shadow at its frame.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShadowKeyDto {
    pub frame: u32,
    #[serde(default)]
    pub ease: buzz_scene::Easing,
    /// The frames after this key blend to the next key (a tween was asked for).
    /// Files from before keys held load as `false`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub tween: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shadows: Vec<ObjectShadowDto>,
}

/// One object's shadow at one key.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObjectShadowDto {
    /// The object casting it.
    pub object: u64,
    pub on: bool,
    /// Ground (the default, not written) or wall.
    #[serde(default, skip_serializing_if = "is_ground")]
    pub surface: buzz_light::ShadowFall,
    pub angle: f64,
    pub length: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset_x: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset_y: f64,
    pub scale_x: f64,
    pub scale_y: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub skew: f64,
    pub softness: f64,
    pub darkness: f32,
    /// `#RRGGBB` or `#RRGGBBAA`.
    pub color: String,
    /// Follows the light (user 2026-12-17). Always written, so "absent" means a
    /// file from before it existed (see the softness migration in `to_layer`).
    #[serde(default)]
    pub follow_light: Option<bool>,
    #[serde(default = "one_f32")]
    pub light_strength: f32,
}

fn casts_as_usual(casters: &buzz_scene::ShadowCasters) -> bool {
    *casters == buzz_scene::ShadowCasters::default()
}

impl ShadowLayerDto {
    fn from_layer(layer: &buzz_scene::ShadowLayer) -> Option<Self> {
        (!layer.is_unused()).then(|| Self {
            enabled: layer.enabled,
            hidden: layer.hidden,
            locked: layer.locked,
            casters: layer.casters,
            keys: layer
                .keys()
                .iter()
                .map(|k| ShadowKeyDto {
                    frame: k.frame,
                    ease: k.ease,
                    tween: k.tween,
                    shadows: k
                        .shadows
                        .iter()
                        .map(|(id, s)| ObjectShadowDto {
                            object: id.0,
                            on: s.on,
                            surface: s.surface,
                            angle: s.angle,
                            length: s.length,
                            offset_x: s.offset.x,
                            offset_y: s.offset.y,
                            scale_x: s.scale_x,
                            scale_y: s.scale_y,
                            skew: s.skew,
                            softness: s.softness,
                            darkness: s.darkness,
                            color: color_to_hex(s.color),
                            follow_light: Some(s.follow_light),
                            light_strength: s.light_strength,
                        })
                        .collect(),
                })
                .collect(),
        })
    }

    fn to_layer(&self) -> Result<buzz_scene::ShadowLayer, SerialError> {
        let finite = |v: f64, or: f64| if v.is_finite() { v } else { or };
        let mut keys = Vec::with_capacity(self.keys.len());
        for k in &self.keys {
            let mut key = buzz_scene::ShadowKey::new(k.frame);
            key.ease = k.ease;
            key.tween = k.tween;
            for s in &k.shadows {
                key.shadows.insert(
                    buzz_scene::ObjectId(s.object),
                    buzz_scene::ObjectShadow {
                        on: s.on,
                        surface: s.surface,
                        angle: finite(s.angle, 70.0),
                        length: finite(s.length, 0.35).max(0.0),
                        offset: buzz_geom::Vec2::new(finite(s.offset_x, 0.0), finite(s.offset_y, 0.0)),
                        scale_x: finite(s.scale_x, 1.0),
                        scale_y: finite(s.scale_y, 1.0),
                        skew: finite(s.skew, 0.0),
                        // An old file (no `follow_light`) follows the light, and
                        // its untouched default softness 4.0 becomes the new 0
                        // (user 2026-12-17: one sharp shadow like the lamp's).
                        softness: {
                            let v = finite(s.softness, 0.0).max(0.0);
                            if s.follow_light.is_none() && v == 4.0 { 0.0 } else { v }
                        },
                        darkness: if s.darkness.is_finite() { s.darkness.clamp(0.0, 1.0) } else { 0.45 },
                        color: color_from_hex(&s.color)?,
                        follow_light: s.follow_light.unwrap_or(true),
                        light_strength: if s.light_strength.is_finite() { s.light_strength.clamp(0.0, 2.0) } else { 1.0 },
                    },
                );
            }
            keys.push(key);
        }
        let mut layer = buzz_scene::ShadowLayer::from_keys(self.enabled, self.hidden, self.locked, keys);
        layer.casters = self.casters;
        Ok(layer)
    }
}

/// A named colour.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwatchDto {
    pub id: u64,
    pub name: String,
    /// `#RRGGBB` or `#RRGGBBAA`, as every other colour in this format.
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

/// A range of frames that repeats, in playback and in the finished film.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoopDto {
    pub start: u32,
    pub end: u32,
    pub repeats: u32,
}

/// The document's lights.
///
/// Written as its own small DTO rather than by deriving `Serialize` on the
/// runtime type: `LightRig` is free to gain fields without the format moving
/// underneath it, which is the whole reason this layer exists.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightRigDto {
    pub enabled: bool,
    pub base: String,
    pub modelling: f32,
    /// What the rig draws its crescents around: "off", "shapes" or "figure".
    /// An absent field — every file written before the choice existed — loads
    /// as the default, which is by figure. See [`buzz_scene::EdgeMode`].
    #[serde(default)]
    pub edges: buzz_scene::EdgeMode,
    /// Where the terminator comes from: "crescent" or "form". An absent
    /// field — every file written before Stage A of
    /// `docs/HARD_LIGHT_PLAN.md` — loads as `Crescent`, which is what it
    /// always meant: nothing here is entitled to change the look of a
    /// document that never asked for the better model. See
    /// [`buzz_scene::ShadeModel`].
    #[serde(default)]
    pub model: buzz_scene::ShadeModel,
    /// Cast shadows without the light's shading and tint. Absent → off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shadows_only: bool,
    /// Lit artwork keeps its painted colours. Absent → off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub painted_colours: bool,
    /// The built-in character shadows turned off. Absent → on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_character_shadows: bool,
    pub lights: Vec<LightDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightDto {
    pub id: u64,
    pub name: String,
    /// "sun", "sky" or "lamp".
    pub kind: String,
    pub color: String,
    pub intensity: f32,
    pub enabled: bool,
    pub shadows: bool,
    /// What this light's shadows land on: "ground" or "wall". An absent field —
    /// every file written before the choice existed — loads as the default,
    /// which is the ground. See [`buzz_scene::ShadowFall`].
    #[serde(default)]
    pub fall: buzz_scene::ShadowFall,
    pub shadow_strength: f32,
    /// How long this light's shadows run, against what its height says they
    /// should. An absent field — every file written before the setting existed —
    /// loads as 1.0, which is exactly what those files drew.
    #[serde(default = "full_shadow_length")]
    pub shadow_length: f32,
    #[serde(default, skip_serializing_if = "is_identity_shadow")]
    pub shadow_adjustment: buzz_scene::ShadowAdjustment,
    pub standing_height: f64,
    pub softness: f64,
    /// How much of a lamp's light is drawn as a pool. Version 22. Absent in
    /// older files, which is read as a lamp at full strength — that is what a
    /// lamp saved before the pool existed was meant to be.
    #[serde(default = "full_glow")]
    pub glow: f32,
    /// How much this light gutters. Version 24. Absent in older files and in
    /// every steady light, which is nearly all of them.
    #[serde(default, skip_serializing_if = "is_steady")]
    pub flicker: f32,
    /// How brightly this light rims what it reaches. Version 25. Absent in
    /// older files and in every light that does not rim, which is the default.
    #[serde(default, skip_serializing_if = "is_unrimmed")]
    pub rim: f32,
    /// How hard this light catches an edge. Version 26.
    ///
    /// Absent in older files, which read as the **default** rather than as the
    /// full glint they were rendered with. Deliberate: what those files carry
    /// is "a highlight", and the hard one they got is the thing this control
    /// exists to fix. See `buzz_light::Light::glint`.
    #[serde(default = "soft_glint")]
    pub glint: f32,
    /// How hard and how often this light strikes. Version 26. Absent in older
    /// files and in every light that is not a storm, which is nearly all.
    #[serde(default, skip_serializing_if = "is_calm")]
    pub storm: f32,
    /// The layer this light sits directly above, lighting it and everything
    /// below. Absent in older files and in every light at the top of the
    /// stack, which lights the whole picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub above: Option<u64>,
    /// Locked on its timeline row. Absent in older files and on every
    /// unlocked light.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// Sun: the compass bearing and how high it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub azimuth: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elevation: Option<f64>,
    /// Sky: the colour at the horizon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizon: Option<String>,
    /// Lamp: where it is, how high, and how far it reaches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    /// Gloom: how far the darkness is thrown and how wide the wall is.
    /// Version 23. It stands at `position` and faces along `azimuth`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub throw: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    /// The light's animation. Version 21. Absent in older files and in any
    /// static light, which is nearly all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<LightTrackDto>,
}

/// A light's keyframes. Version 21.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightTrackDto {
    pub enabled: bool,
    pub keys: Vec<LightKeyDto>,
}

/// One light keyframe. Carries the same flat kind fields as [`LightDto`], for
/// the same reason: the format must not be welded to a Rust enum.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightKeyDto {
    pub frame: u32,
    pub color: String,
    pub intensity: f32,
    pub softness: f64,
    pub standing_height: f64,
    pub shadow_strength: f32,
    #[serde(default, skip_serializing_if = "is_identity_shadow")]
    pub shadow_adjustment: buzz_scene::ShadowAdjustment,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub azimuth: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elevation: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub throw: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    /// The light on from this key (absent: on, as every key of an older file).
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
    /// Blend into the next key (absent: blend, as every key of an older file);
    /// `false` holds.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub tween: bool,
}

/// The flat serialised form of a [`buzz_scene::LightKind`]: a kind string plus
/// whichever numbers that kind needs. Shared by [`LightDto`] and [`LightKeyDto`]
/// so the two can never disagree on how a kind is written.
struct FlatKind {
    kind: String,
    azimuth: Option<f64>,
    elevation: Option<f64>,
    horizon: Option<String>,
    position: Option<[f64; 2]>,
    height: Option<f64>,
    radius: Option<f64>,
    throw: Option<f64>,
    width: Option<f64>,
}

/// A light that does not gutter writes no `flicker`, so an ordinary document is
/// byte-identical to what the version before this wrote.
fn is_steady(flicker: &f32) -> bool {
    *flicker == 0.0
}

/// A light that lays no rim writes no `rim`, for the same reason.
fn is_calm(storm: &f32) -> bool {
    *storm <= 0.0
}

fn is_unrimmed(rim: &f32) -> bool {
    *rim == 0.0
}

fn is_identity_shadow(adjustment: &buzz_scene::ShadowAdjustment) -> bool {
    adjustment.is_identity()
}

fn kind_to_flat(kind: buzz_scene::LightKind) -> FlatKind {
    let mut flat = FlatKind {
        kind: kind.label().to_ascii_lowercase(),
        azimuth: None,
        elevation: None,
        horizon: None,
        position: None,
        height: None,
        radius: None,
        throw: None,
        width: None,
    };
    match kind {
        buzz_scene::LightKind::Sun { azimuth, elevation } => {
            flat.azimuth = Some(azimuth);
            flat.elevation = Some(elevation);
        }
        buzz_scene::LightKind::Sky { horizon } => {
            flat.horizon = Some(color_to_hex(horizon));
        }
        buzz_scene::LightKind::Lamp {
            position,
            height,
            radius,
        } => {
            flat.position = Some([position.x, position.y]);
            flat.height = Some(height);
            flat.radius = Some(radius);
        }
        // A gloom's bearing is written as an azimuth and its wall as a
        // position, because those are the same two questions a sun and a lamp
        // already answer and a second name for either would be a second thing
        // to keep in step.
        buzz_scene::LightKind::Gloom {
            edge,
            facing,
            throw,
            width,
        } => {
            flat.position = Some([edge.x, edge.y]);
            flat.azimuth = Some(facing);
            flat.throw = Some(throw);
            flat.width = Some(width);
        }
    }
    flat
}

#[allow(clippy::too_many_arguments)]
fn flat_to_kind(
    kind: &str,
    azimuth: Option<f64>,
    elevation: Option<f64>,
    horizon: Option<&str>,
    position: Option<[f64; 2]>,
    height: Option<f64>,
    radius: Option<f64>,
    throw: Option<f64>,
    width: Option<f64>,
) -> Result<buzz_scene::LightKind, SerialError> {
    Ok(match kind {
        "gloom" => buzz_scene::LightKind::Gloom {
            edge: position
                .map(|p| buzz_geom::Point::new(p[0], p[1]))
                .unwrap_or_default(),
            facing: azimuth.unwrap_or(0.0),
            throw: throw.unwrap_or(900.0),
            width: width.unwrap_or(2400.0),
        },
        "sun" => buzz_scene::LightKind::Sun {
            azimuth: azimuth.unwrap_or(-0.6),
            elevation: elevation.unwrap_or(0.9),
        },
        "lamp" => buzz_scene::LightKind::Lamp {
            position: position
                .map(|p| buzz_geom::Point::new(p[0], p[1]))
                .unwrap_or(buzz_geom::Point::new(275.0, 200.0)),
            height: height.unwrap_or(160.0),
            radius: radius.unwrap_or(320.0),
        },
        _ => buzz_scene::LightKind::Sky {
            horizon: horizon
                .map(color_from_hex)
                .transpose()?
                .unwrap_or(Color::from_rgb8(0x9A, 0x8C, 0x78)),
        },
    })
}

impl LightKeyDto {
    fn from_key(key: &buzz_scene::LightKey) -> Self {
        let flat = kind_to_flat(key.kind);
        Self {
            frame: key.frame,
            color: color_to_hex(key.color),
            intensity: key.intensity,
            softness: key.softness,
            standing_height: key.standing_height,
            shadow_strength: key.shadow_strength,
            shadow_adjustment: key.shadow_adjustment,
            kind: flat.kind,
            azimuth: flat.azimuth,
            elevation: flat.elevation,
            horizon: flat.horizon,
            position: flat.position,
            height: flat.height,
            radius: flat.radius,
            throw: flat.throw,
            width: flat.width,
            enabled: key.enabled,
            tween: key.tween,
        }
    }

    fn to_key(&self) -> Result<buzz_scene::LightKey, SerialError> {
        Ok(buzz_scene::LightKey {
            frame: self.frame,
            color: color_from_hex(&self.color)?,
            intensity: self.intensity,
            softness: self.softness,
            standing_height: self.standing_height,
            shadow_strength: self.shadow_strength,
            shadow_adjustment: self.shadow_adjustment,
            kind: flat_to_kind(
                &self.kind,
                self.azimuth,
                self.elevation,
                self.horizon.as_deref(),
                self.position,
                self.height,
                self.radius,
                self.throw,
                self.width,
            )?,
            enabled: self.enabled,
            tween: self.tween,
        })
    }
}

impl LightTrackDto {
    fn from_track(track: &buzz_scene::LightTrack) -> Self {
        Self {
            enabled: track.enabled,
            keys: track.keys().iter().map(LightKeyDto::from_key).collect(),
        }
    }

    fn to_track(&self) -> Result<buzz_scene::LightTrack, SerialError> {
        let mut track = buzz_scene::LightTrack::new();
        track.enabled = self.enabled;
        for key in &self.keys {
            track.set_key(key.to_key()?);
        }
        Ok(track)
    }
}

/// One filter on an object or a layer. Version 9.
///
/// Flat and hand-written, like [`LightDto`] and for the same reason: the file
/// format is a contract with every document ever saved, and deriving it
/// straight from the internal type would tie that contract to a Rust enum
/// somebody will one day want to rearrange.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilterDto {
    /// "blur", "dropshadow", "glow", "bevel" or "adjust".
    pub kind: String,
    #[serde(default = "yes")]
    pub enabled: bool,

    /// Blur radius across and down. Every filter but Adjust Color has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strength: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inner: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub knockout: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_object: bool,
    /// "low", "medium" or "high".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<String>,
    /// Bevel only: "inner", "outer" or "full".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bevel: Option<String>,

    /// Adjust Color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brightness: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saturation: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hue: Option<f64>,
}

fn quality_name(q: buzz_scene::Quality) -> String {
    match q {
        buzz_scene::Quality::Low => "low",
        buzz_scene::Quality::Medium => "medium",
        buzz_scene::Quality::High => "high",
    }
    .to_string()
}

fn quality_from(name: &Option<String>) -> buzz_scene::Quality {
    match name.as_deref() {
        Some("low") => buzz_scene::Quality::Low,
        Some("high") => buzz_scene::Quality::High,
        // Anything unrecognised takes the default rather than refusing the
        // file: a quality setting is not worth losing a document over.
        _ => buzz_scene::Quality::Medium,
    }
}

fn blend_name(blend: buzz_scene::Blend) -> &'static str {
    use buzz_scene::Blend::*;
    match blend {
        Normal => "normal",
        Layer => "layer",
        Darken => "darken",
        Multiply => "multiply",
        Lighten => "lighten",
        Screen => "screen",
        Overlay => "overlay",
        HardLight => "hardlight",
        Add => "add",
        Difference => "difference",
    }
}

fn blend_from(name: &str) -> buzz_scene::Blend {
    use buzz_scene::Blend::*;
    match name {
        "layer" => Layer,
        "darken" => Darken,
        "multiply" => Multiply,
        "lighten" => Lighten,
        "screen" => Screen,
        "overlay" => Overlay,
        "hardlight" => HardLight,
        "add" => Add,
        "difference" => Difference,
        _ => Normal,
    }
}

fn is_normal_object_blend(blend: &buzz_scene::Blend) -> bool {
    *blend == buzz_scene::Blend::Normal
}

impl FilterDto {
    fn from_filter(filter: &buzz_scene::Filter) -> Self {
        use buzz_scene::FilterKind::*;
        let mut dto = Self {
            kind: String::new(),
            enabled: filter.enabled,
            x: None,
            y: None,
            strength: None,
            angle: None,
            distance: None,
            color: None,
            highlight: None,
            shadow: None,
            inner: false,
            knockout: false,
            hide_object: false,
            quality: None,
            bevel: None,
            brightness: None,
            contrast: None,
            saturation: None,
            hue: None,
        };

        match &filter.kind {
            Blur { x, y, quality } => {
                dto.kind = "blur".into();
                dto.x = Some(*x);
                dto.y = Some(*y);
                dto.quality = Some(quality_name(*quality));
            }
            DropShadow {
                x,
                y,
                strength,
                angle,
                distance,
                color,
                inner,
                knockout,
                hide_object,
                quality,
            } => {
                dto.kind = "dropshadow".into();
                dto.x = Some(*x);
                dto.y = Some(*y);
                dto.strength = Some(*strength);
                dto.angle = Some(*angle);
                dto.distance = Some(*distance);
                dto.color = Some(color_to_hex(*color));
                dto.inner = *inner;
                dto.knockout = *knockout;
                dto.hide_object = *hide_object;
                dto.quality = Some(quality_name(*quality));
            }
            Glow {
                x,
                y,
                strength,
                color,
                inner,
                knockout,
                quality,
            } => {
                dto.kind = "glow".into();
                dto.x = Some(*x);
                dto.y = Some(*y);
                dto.strength = Some(*strength);
                dto.color = Some(color_to_hex(*color));
                dto.inner = *inner;
                dto.knockout = *knockout;
                dto.quality = Some(quality_name(*quality));
            }
            Bevel {
                x,
                y,
                strength,
                angle,
                distance,
                highlight,
                shadow,
                kind,
                knockout,
                quality,
            } => {
                dto.kind = "bevel".into();
                dto.x = Some(*x);
                dto.y = Some(*y);
                dto.strength = Some(*strength);
                dto.angle = Some(*angle);
                dto.distance = Some(*distance);
                dto.highlight = Some(color_to_hex(*highlight));
                dto.shadow = Some(color_to_hex(*shadow));
                dto.knockout = *knockout;
                dto.quality = Some(quality_name(*quality));
                dto.bevel = Some(
                    match kind {
                        buzz_scene::BevelKind::Inner => "inner",
                        buzz_scene::BevelKind::Outer => "outer",
                        buzz_scene::BevelKind::Full => "full",
                    }
                    .to_string(),
                );
            }
            Adjust(adjust) => {
                dto.kind = "adjust".into();
                dto.brightness = Some(adjust.brightness);
                dto.contrast = Some(adjust.contrast);
                dto.saturation = Some(adjust.saturation);
                dto.hue = Some(adjust.hue);
            }
            GradientMap(map) => {
                // A duotone: the two ends reuse the shadow/highlight fields the
                // Bevel already carries, so no new keys are needed.
                dto.kind = "gradientmap".into();
                dto.shadow = Some(color_to_hex(map.shadow));
                dto.highlight = Some(color_to_hex(map.highlight));
            }
        }
        dto
    }

    fn to_filter(&self) -> Result<buzz_scene::Filter, SerialError> {
        use buzz_scene::FilterKind;

        let colour = |value: &Option<String>, fallback: Color| -> Result<Color, SerialError> {
            match value {
                Some(hex) => color_from_hex(hex),
                None => Ok(fallback),
            }
        };

        let kind = match self.kind.as_str() {
            "blur" => FilterKind::Blur {
                x: self.x.unwrap_or(5.0),
                y: self.y.unwrap_or(5.0),
                quality: quality_from(&self.quality),
            },
            "dropshadow" => FilterKind::DropShadow {
                x: self.x.unwrap_or(5.0),
                y: self.y.unwrap_or(5.0),
                strength: self.strength.unwrap_or(1.0),
                angle: self.angle.unwrap_or(std::f64::consts::FRAC_PI_4),
                distance: self.distance.unwrap_or(5.0),
                color: colour(&self.color, Color::BLACK)?,
                inner: self.inner,
                knockout: self.knockout,
                hide_object: self.hide_object,
                quality: quality_from(&self.quality),
            },
            "glow" => FilterKind::Glow {
                x: self.x.unwrap_or(5.0),
                y: self.y.unwrap_or(5.0),
                strength: self.strength.unwrap_or(1.0),
                color: colour(&self.color, Color::WHITE)?,
                inner: self.inner,
                knockout: self.knockout,
                quality: quality_from(&self.quality),
            },
            "bevel" => FilterKind::Bevel {
                x: self.x.unwrap_or(5.0),
                y: self.y.unwrap_or(5.0),
                strength: self.strength.unwrap_or(1.0),
                angle: self.angle.unwrap_or(std::f64::consts::FRAC_PI_4),
                distance: self.distance.unwrap_or(5.0),
                highlight: colour(&self.highlight, Color::WHITE)?,
                shadow: colour(&self.shadow, Color::BLACK)?,
                kind: match self.bevel.as_deref() {
                    Some("outer") => buzz_scene::BevelKind::Outer,
                    Some("full") => buzz_scene::BevelKind::Full,
                    _ => buzz_scene::BevelKind::Inner,
                },
                knockout: self.knockout,
                quality: quality_from(&self.quality),
            },
            "adjust" => FilterKind::Adjust(buzz_scene::ColorAdjust {
                brightness: self.brightness.unwrap_or_default(),
                contrast: self.contrast.unwrap_or_default(),
                saturation: self.saturation.unwrap_or_default(),
                hue: self.hue.unwrap_or_default(),
            }),
            "gradientmap" => FilterKind::GradientMap(buzz_scene::GradientMap {
                shadow: colour(&self.shadow, Color::from_rgb8(0x2B, 0x1D, 0x10))?,
                highlight: colour(&self.highlight, Color::from_rgb8(0xF2, 0xE6, 0xCF))?,
            }),
            other => {
                return Err(SerialError::Unsupported(format!(
                    "unknown filter kind {other:?}"
                )));
            }
        };

        Ok(buzz_scene::Filter {
            kind: if OLD_FILTERS.get() { drawn_as_before(kind) } else { kind },
            enabled: self.enabled,
        })
    }
}

thread_local! {
    /// Is the file being read from before version 56? See [`drawn_as_before`].
    static OLD_FILTERS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Marks the file being read as old or not, and puts back what was marked.
struct ReadingOldFilters(bool);

impl ReadingOldFilters {
    fn while_reading(version: u32) -> Self {
        Self(OLD_FILTERS.replace(version < 56))
    }
}

impl Drop for ReadingOldFilters {
    fn drop(&mut self) {
        OLD_FILTERS.set(self.0);
    }
}

/// **A filter from a file before version 56, in the numbers that draw it as it
/// was drawn then.** From 56 a filter's numbers mean what Animate means by
/// them; films made before were looked at and adjusted with the old meaning,
/// and must not change by being opened.
///
/// Then, a blur always reached Blur X past the edge, whatever its quality; a
/// glow was full at the edge, not half; a bevel's sides were swapped; and
/// Brightness was a percentage.
fn drawn_as_before(kind: buzz_scene::FilterKind) -> buzz_scene::FilterKind {
    use buzz_scene::FilterKind::*;
    let mut kind = kind;
    // Full at the edge is twice Animate's half, and never more than its colour.
    let full = |strength: &mut f64, color: &mut Color| {
        *color = color.multiply_alpha(strength.clamp(0.0, 1.0) as f32);
        *strength = 2.0;
    };
    match &mut kind {
        Blur { x, y, quality } => {
            *x /= quality.reach();
            *y /= quality.reach();
        }
        Glow { x, y, strength, color, inner, quality, .. } | DropShadow { x, y, strength, color, inner, quality, .. } => {
            *x /= quality.reach();
            *y /= quality.reach();
            if !*inner {
                full(strength, color);
            }
        }
        Bevel { x, y, angle, quality, .. } => {
            *x /= quality.reach();
            *y /= quality.reach();
            *angle += std::f64::consts::PI;
        }
        Adjust(adjust) => {
            adjust.brightness = (adjust.brightness * 2.55).clamp(-100.0, 100.0);
            if adjust.saturation > 0.0 {
                adjust.saturation /= 3.0;
            }
        }
        GradientMap(_) => {}
    }
    kind
}

/// An object's facing in space. Version 11.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct SpatialDto {
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rotation_x: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rotation_y: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rotation_z: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub z: f64,
}

/// The document library: symbols plus the folder tree they sit in.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibraryDto {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub symbols: Vec<SymbolDto>,
    /// Folder paths, including empty ones.
    ///
    /// Written separately from the symbols' own `folder` fields because
    /// Animate lets you create a folder before putting anything in it, and
    /// silently losing it on save would be surprising.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<String>,
}

impl LibraryDto {
    fn is_empty(&self) -> bool {
        self.symbols.is_empty() && self.folders.is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolDto {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub kind: SymbolKind,
    /// Slash-separated library folder, or absent for the library root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Registration point — the origin an instance's transform is about.
    #[serde(default)]
    pub registration: [f64; 2],
    /// A symbol has its own timeline, with the same shape as the stage's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<LayerDto>,
    /// Semantic tags describing this symbol.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Ids of the sibling symbols included in this symbol's set (it is the
    /// set's owner). Absent for a symbol with no set.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub set: Vec<u64>,
    /// A pose's layers as it first came, kept when it is first saved over.
    /// Absent until then, which is every older file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pose_default: Option<Vec<LayerDto>>,
    /// The pose's layers before each of its last few saves, most recent first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pose_history: Vec<Vec<LayerDto>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StageDto {
    pub width: f64,
    pub height: f64,
    pub background: String,
    pub frame_rate: f64,
    /// The full-frame look. Version 20. Absent in older files and in any
    /// document whose effects are at their default, which is most of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post: Option<PostDto>,
    /// Draw layers by depth rather than the timeline. Version 21. Absent when
    /// off, which is every older file and most documents.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sort_by_depth: bool,
    /// **Auto Depth** on. Version 51. Absent when off, which is every older
    /// file and most documents.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_depth: bool,
}

/// The compositor settings. Written flat, like [`LightDto`], so the runtime
/// [`buzz_scene::PostSettings`] can gain fields without moving the format.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostDto {
    pub enabled: bool,
    pub bloom: BloomDto,
    pub grade: GradeDto,
    pub vignette: VignetteDto,
    pub grain: GrainDto,
    /// Posterise and halftone, flat and defaulted so older files (which have
    /// neither) load with both off. Version 33.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub posterise: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posterise_levels: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub halftone: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub halftone_scale: Option<f32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hatching: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hatching_scale: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BloomDto {
    pub enabled: bool,
    pub threshold: f32,
    pub intensity: f32,
    pub radius: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GradeDto {
    pub enabled: bool,
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub temperature: f32,
    pub tint: f32,
    pub lift: f32,
    pub gamma: f32,
    pub gain: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VignetteDto {
    pub enabled: bool,
    pub amount: f32,
    pub softness: f32,
    /// `#RRGGBB` or `#RRGGBBAA`, as every other colour in this format.
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GrainDto {
    pub enabled: bool,
    pub amount: f32,
    pub size: f32,
}

impl PostDto {
    /// Written only when the look is not the default, so an unmodified document
    /// is byte-identical to what version 19 wrote.
    fn from_settings(p: &buzz_scene::PostSettings) -> Option<Self> {
        if *p == buzz_scene::PostSettings::default() {
            return None;
        }
        Some(Self {
            enabled: p.enabled,
            bloom: BloomDto {
                enabled: p.bloom.enabled,
                threshold: p.bloom.threshold,
                intensity: p.bloom.intensity,
                radius: p.bloom.radius,
            },
            grade: GradeDto {
                enabled: p.grade.enabled,
                exposure: p.grade.exposure,
                contrast: p.grade.contrast,
                saturation: p.grade.saturation,
                temperature: p.grade.temperature,
                tint: p.grade.tint,
                lift: p.grade.lift,
                gamma: p.grade.gamma,
                gain: p.grade.gain,
            },
            vignette: VignetteDto {
                enabled: p.vignette.enabled,
                amount: p.vignette.amount,
                softness: p.vignette.softness,
                color: color_to_hex(p.vignette.color),
            },
            grain: GrainDto {
                enabled: p.grain.enabled,
                amount: p.grain.amount,
                size: p.grain.size,
            },
            posterise: p.posterise.enabled,
            posterise_levels: Some(p.posterise.levels),
            halftone: p.halftone.enabled,
            halftone_scale: Some(p.halftone.scale),
            hatching: p.hatching.enabled,
            hatching_scale: Some(p.hatching.scale),
        })
    }

    fn to_settings(&self) -> Result<buzz_scene::PostSettings, SerialError> {
        Ok(buzz_scene::PostSettings {
            enabled: self.enabled,
            bloom: buzz_scene::BloomSettings {
                enabled: self.bloom.enabled,
                threshold: self.bloom.threshold,
                intensity: self.bloom.intensity,
                radius: self.bloom.radius,
            },
            grade: buzz_scene::GradeSettings {
                enabled: self.grade.enabled,
                exposure: self.grade.exposure,
                contrast: self.grade.contrast,
                saturation: self.grade.saturation,
                temperature: self.grade.temperature,
                tint: self.grade.tint,
                lift: self.grade.lift,
                gamma: self.grade.gamma,
                gain: self.grade.gain,
            },
            vignette: buzz_scene::VignetteSettings {
                enabled: self.vignette.enabled,
                amount: self.vignette.amount,
                softness: self.vignette.softness,
                color: color_from_hex(&self.vignette.color)?,
            },
            grain: buzz_scene::GrainSettings {
                enabled: self.grain.enabled,
                amount: self.grain.amount,
                size: self.grain.size,
            },
            posterise: buzz_scene::PosteriseSettings {
                enabled: self.posterise,
                levels: self.posterise_levels.unwrap_or(6),
            },
            halftone: buzz_scene::HalftoneSettings {
                enabled: self.halftone,
                scale: self.halftone_scale.unwrap_or(6.0),
            },
            hatching: buzz_scene::HatchingSettings {
                enabled: self.hatching,
                scale: self.hatching_scale.unwrap_or(6.0),
            },
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayerDto {
    pub id: u64,
    pub name: String,
    pub kind: LayerKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u64>,
    /// The layer this one follows — Animate's Layer Parenting. Version 9;
    /// absent means it follows nothing, which is every older document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<u64>,
    /// Which bone of the followed layer's rig this one follows, when it follows
    /// a bone rather than the whole drawing — a face parented to a head. Absent
    /// means the plain link, which is every older document and almost every
    /// layer of a newer one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows_bone: Option<usize>,
    /// The pose a rig parent was linked at. Version 10; absent on older
    /// documents, which fall back to their first keyframe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rest_pose: Option<[f64; 6]>,
    pub visible: bool,
    pub locked: bool,
    #[serde(default)]
    pub outline: bool,
    /// Animate's Highlight Layer. Version 44; absent means no highlight,
    /// which is every layer of every older document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<String>,
    /// Ignore lights. Version 48; absent means lit, which is every layer of
    /// every older document.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unlit: bool,
    /// Hidden only while its symbol is edited. Version 52; absent means not,
    /// which is every layer of every older document.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub edit_hidden: bool,
    /// Cast shadow. Version 49; absent means the layer casts, which is every
    /// layer of every older document.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub casts_shadow: bool,
    /// Working transparency. Version 18; absent means fully solid, which is
    /// every layer of every older document.
    #[serde(default = "full", skip_serializing_if = "is_one")]
    pub alpha: f64,
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub brightness: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub tint_amount: f32,
    #[serde(default, skip_serializing_if = "is_normal_object_blend")]
    pub blend: buzz_scene::Blend,
    pub color: String,
    #[serde(default)]
    pub height: LayerHeight,
    /// Distance from the camera. Version 5; absent means the focal plane.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub depth: f64,
    #[serde(default)]
    pub collapsed: bool,
    /// Master Audio guide layer (never heard, never exported). Absent means
    /// an ordinary layer, which is every layer of every older document.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub audio_guide: bool,
    /// A puppet folder (see `Layer::puppet`). Absent means not.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub puppet: bool,
    /// The instance a lifted puppet came from (see `Layer::puppet_instance`).
    /// Version 53; absent on every other layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub puppet_instance: Option<u64>,
    /// The main sound layer of its timeline (see `Layer::main_sound`). Absent
    /// means not, which is every layer of every older document.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub main_sound: bool,
    /// Where a lifted Cast character came from (see `Layer::cast_source`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cast_source: Option<String>,
    /// The moods set on a character (see `Layer::moods`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moods: Vec<buzz_scene::mood::MoodSpan>,
    /// How a character acts its lines (see `Layer::acting`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acting: Option<String>,
    /// A character's own traits (see `Layer::traits`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub traits: Option<buzz_scene::mood::CharacterTraits>,
    /// Filters applied to the whole layer. Version 9.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<FilterDto>,
    /// Frames the layer occupies. At least 1.
    #[serde(default = "one")]
    pub length: u32,
    /// Keyframes, sorted by start frame.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyframes: Vec<KeyframeDto>,
    /// Version 1's flat object list. Read, never written.
    #[serde(default, skip_serializing)]
    pub objects: Vec<ObjectDto>,
}

fn one() -> u32 {
    1
}

fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

fn is_zero_f32(value: &f32) -> bool {
    *value == 0.0
}

fn is_zero_offset(value: &[f64; 2]) -> bool {
    value[0] == 0.0 && value[1] == 0.0
}

/// The default for a fraction whose absence means "all of it".
fn full() -> f64 {
    1.0
}

fn is_one(value: &f64) -> bool {
    *value == 1.0
}

/// An angle from a file, made safe. A corrupt one must not turn an object into
/// a NaN and take the whole frame with it.
fn sane_angle(value: f64) -> f64 {
    if value.is_finite() { value } else { 0.0 }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyframeDto {
    pub start: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<ObjectDto>,
    /// The tween running from here to the next keyframe. Version 3.
    ///
    /// Stored as the runtime type: `Tween` is a small closed value like
    /// `LayerKind`, already part of the format's vocabulary rather than an
    /// internal layout detail.
    #[serde(default, skip_serializing_if = "tween_is_absent")]
    pub tween: Tween,
    /// Per-property custom ease curves for that tween, if Animate's Motion
    /// Editor set any. Version 42. Stored as the runtime type, the same
    /// judgement `tween` above makes: `EasingSet` is a small closed value —
    /// four optional point lists — not an internal layout detail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease_curve: Option<buzz_scene::EasingSet>,
    /// A sound starting on this keyframe. Version 7.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<SoundDto>,
    /// The keyframe's own colour effect. Defaulted and skipped when plain,
    /// so a file with no such keyframe saves exactly as it did before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<buzz_scene::ColorTransform>,
    /// Read only: the alpha-only form a build of the same day wrote before
    /// `color` replaced it. Never written.
    #[serde(default = "one_f32", skip_serializing)]
    pub alpha: f32,
    /// Written by the automation (breathing, a mood), not by hand.
    #[serde(default, skip_serializing_if = "is_false")]
    pub generated: bool,
    /// Proof this keyframe is still exactly what the automation wrote
    /// (KEEP_EDITS_AND_ACTING_PLAN A1). Stored as the runtime type, the same
    /// judgement `tween`/`ease_curve` above make. `None`, and skipped, for
    /// every keyframe a person's own edit ever touched — which is every
    /// keyframe in a document saved before this existed, so such a document
    /// saves byte-identically to today.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stamp: Option<buzz_scene::GeneratedStamp>,
}

fn one_f32() -> f32 {
    1.0
}


/// A sound placed on a keyframe.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SoundDto {
    pub sound: u64,
    #[serde(default)]
    pub sync: buzz_scene::SoundSync,
    pub volume: f32,
    #[serde(default = "one")]
    pub loops: u32,
    /// In-point in seconds. Version 33; defaulted and skipped at zero, so an
    /// untrimmed clip saves exactly as it did before.
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub trim_start: f32,
    /// Out-point in seconds, `None` for the clip's end. Version 33.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim_end: Option<f32>,
}

/// An imported sound. The audio itself lives in the container's `media/`
/// directory rather than in this JSON: base64 in a document is four bytes on
/// disk for every three of audio, and unreadable in a diff either way.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoundAssetDto {
    pub id: u64,
    pub name: String,
    /// File extension, which is also how the media entry is named.
    pub format: String,
    pub sample_rate: u32,
    pub channels: u16,
    /// Length in sample frames, so duration is known without decoding.
    pub length: u64,
}

fn tween_is_absent(tween: &Tween) -> bool {
    !tween.is_active()
}

fn is_normal_blend(blend: &PaintBlend) -> bool {
    *blend == PaintBlend::Normal
}

fn are_plain_ends(ends: &buzz_scene::StrokeEnds) -> bool {
    *ends == buzz_scene::StrokeEnds::default()
}

fn is_solid_dash(dash: &buzz_scene::StrokeDash) -> bool {
    *dash == buzz_scene::StrokeDash::Solid
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CameraDto {
    pub enabled: bool,
    /// The camera row's own padlock. Absent (false) is an unlocked camera,
    /// which is every file written before this existed.
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// Outlines grow with camera zoom. Absent (false) draws them as before.
    #[serde(default, skip_serializing_if = "is_false")]
    pub lines_follow_zoom: bool,
    /// Distance to the depth-zero plane. Version 5; older files take the
    /// default, which leaves a document with no depth looking identical.
    #[serde(default = "default_focal_distance")]
    pub focal_distance: f64,
    /// Depth-of-field strength. Version 21; absent (0) is a pinhole camera.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub aperture: f64,
    /// The layer depth in focus. Version 21.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub focus_depth: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<CameraKeyDto>,
    /// Named camera angles — Wave 10b. Version 21. Absent for any document that
    /// saves none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub angles: Vec<NamedAngleDto>,
    /// The focus pull. Version 34. Absent in every document whose focus never
    /// moves, which then reads as the static `aperture` and `focus_depth`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub focus_keys: Vec<FocusKeyDto>,
    /// How long the shutter is open, in frames. Version 35; absent (0) is the
    /// instantaneous shutter, and no motion blur.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub shutter: f64,
    /// Instants sampled across the open shutter. Version 35. Written only
    /// alongside a shutter that is actually open — on its own it says nothing.
    #[serde(default = "default_blur_samples")]
    pub blur_samples: u32,
}

fn default_blur_samples() -> u32 {
    buzz_scene::camera_track::DEFAULT_BLUR_SAMPLES
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NamedAngleDto {
    pub name: String,
    pub state: CameraKeyDto,
}

fn camera_key_to_dto(k: &buzz_scene::CameraKey) -> CameraKeyDto {
    CameraKeyDto {
        frame: k.frame,
        x: k.center.x,
        y: k.center.y,
        zoom: k.zoom,
        rotation: k.rotation,
        pitch: k.pitch,
        yaw: k.yaw,
        ease: k.ease,
        tween: Some(k.tween),
    }
}

fn camera_key_from_dto(dto: &CameraKeyDto) -> buzz_scene::CameraKey {
    buzz_scene::CameraKey {
        frame: dto.frame,
        center: buzz_geom::Point::new(dto.x, dto.y),
        zoom: dto.zoom,
        rotation: dto.rotation,
        pitch: dto.pitch,
        yaw: dto.yaw,
        ease: dto.ease,
        tween: dto.tween.unwrap_or(true),
    }
}

fn default_focal_distance() -> f64 {
    buzz_scene::camera_track::DEFAULT_FOCAL_DISTANCE
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct CameraKeyDto {
    pub frame: u32,
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
    pub rotation: f64,
    /// Tilt up and down, in radians. Version 10; absent means looking straight
    /// at the stage, which is every camera written before this.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pitch: f64,
    /// Turn left and right, in radians. Version 10.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub yaw: f64,
    /// How the move *leaving* this key is paced. Version 41; absent is linear,
    /// which is what every camera written before this one did.
    #[serde(default, skip_serializing_if = "is_linear")]
    pub ease: buzz_scene::Easing,
    /// Whether the camera moves on to the next key (user 2026-12-21: the
    /// camera tweens only when tweened). Absent in older files: they moved
    /// between every pair of keys, so absent reads as tweened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tween: Option<bool>,
}

fn is_linear(easing: &buzz_scene::Easing) -> bool {
    *easing == buzz_scene::Easing::Linear
}

/// One focus keyframe — the lens at a frame. Version 34.
///
/// `focus_depth` and `aperture` are both skipped when zero, so a key that
/// focuses on the stage plane with the lens shut costs two fields' worth of
/// nothing; the frame is always written because it is what orders the pull.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct FocusKeyDto {
    pub frame: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub focus_depth: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub aperture: f64,
}

/// One live modifier on an object — a spring or a wiggle. Version 27.
///
/// Flat and hand-written like [`FilterDto`], for the same contract reason: the
/// stored form must not be chained to the shape of an internal Rust enum.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModifierDto {
    /// "wiggle" or "spring".
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amplitude: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frequency: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stiffness: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damping: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coupling: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<f64>,
    /// Pendulum: natural period in seconds. Absent in files written before
    /// the pendulum existed, which cannot contain one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period: Option<f64>,
    /// Pendulum: how much of the object's own motion shakes the pivot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reaction: Option<f64>,
    /// Pendulum: starting angle in degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<f64>,
    /// Pendulum: idle sway in degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sway: Option<f64>,
    /// Pendulum: hard stop in degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_angle: Option<f64>,
    /// Hair / cloth: how many links the chain is divided into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segments: Option<u64>,
    /// Hair / cloth: the pinned side, 0 top, 1 left, 2 right, 3 bottom.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<u64>,
    /// Hair Flow: wave length as a fraction of the hair. Its wind (direction
    /// in degrees) and lag (follow-through time constant in seconds) share the
    /// fields below; `amount` carries the strength, `frequency` the rate and
    /// `root` the pinned end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wavelength: Option<f64>,
    /// Hair / cloth: wind strength. Hair Flow: wind direction in degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind: Option<f64>,
    /// Hair / cloth: how much the tip lags the motion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lag: Option<f64>,
}

impl ModifierDto {
    fn from_modifier(m: &buzz_scene::Modifier) -> Self {
        use buzz_scene::Modifier;
        // Every field starts absent; each arm fills only the ones it uses, so an
        // unused field is skipped rather than written as null.
        let base = Self {
            kind: String::new(),
            amplitude: None,
            frequency: None,
            root: None,
            stiffness: None,
            damping: None,
            coupling: None,
            x: None,
            y: None,
            amount: None,
            period: None,
            reaction: None,
            angle: None,
            sway: None,
            max_angle: None,
            segments: None,
            side: None,
            wavelength: None,
            wind: None,
            lag: None,
        };
        match *m {
            Modifier::Wiggle {
                amplitude,
                frequency,
            } => Self {
                kind: "wiggle".to_string(),
                amplitude: Some(amplitude),
                frequency: Some(frequency),
                ..base
            },
            Modifier::Spring {
                root,
                stiffness,
                damping,
                coupling,
            } => Self {
                kind: "spring".to_string(),
                root: Some(root as u64),
                stiffness: Some(stiffness),
                damping: Some(damping),
                coupling: Some(coupling),
                ..base
            },
            Modifier::LookAt { x, y } => Self {
                kind: "lookat".to_string(),
                x: Some(x),
                y: Some(y),
                ..base
            },
            Modifier::AutoSquashStretch { amount } => Self {
                kind: "squashstretch".to_string(),
                amount: Some(amount),
                ..base
            },
            // Version 26. `frequency` carries the rate for both — breaths per
            // minute for one, gusts per second for the other — rather than
            // adding a field the older kinds would never write.
            Modifier::Breathe { rate, depth } => Self {
                kind: "breathe".to_string(),
                frequency: Some(rate),
                amount: Some(depth),
                ..base
            },
            Modifier::Sway { amount, rate } => Self {
                kind: "sway".to_string(),
                frequency: Some(rate),
                amount: Some(amount),
                ..base
            },
            // The same two fields again: `frequency` is blinks per minute and
            // `amount` how long one takes in seconds. An older reader drops the
            // kind it does not know, which is the right outcome — a document
            // that loses its blinks still opens.
            Modifier::Blink { rate, duration } => Self {
                kind: "blink".to_string(),
                frequency: Some(rate),
                amount: Some(duration),
                ..base
            },
            // The turn's *angle* is not here: it lives on the object's own
            // spatial yaw, which the format already carries and the tween
            // already interpolates. Only the roundness is the modifier's.
            Modifier::Turn { round } => Self {
                kind: "turn".to_string(),
                amount: Some(round),
                ..base
            },
            Modifier::HairFlow {
                strength,
                rate,
                wavelength,
                wind,
                lag,
                root,
            } => Self {
                kind: "hairflow".to_string(),
                amount: Some(strength),
                frequency: Some(rate),
                wavelength: Some(wavelength),
                wind: Some(wind),
                lag: Some(lag),
                root: Some(root.max(0.0) as u64),
                ..base
            },
            // `x`/`y` are the velocity and `amount` the wrap distance — the
            // same three fields the older kinds already carry, used for what
            // they say rather than a new pair nothing else would ever write.
            Modifier::Drift {
                dx,
                dy,
                span,
                phase,
            } => Self {
                kind: "drift".to_string(),
                x: Some(dx),
                y: Some(dy),
                amount: Some(span),
                frequency: Some(phase),
                ..base
            },
            // The height on `amount`, the bobs a second on `frequency`.
            Modifier::Bob { amplitude, frequency } => Self {
                kind: "bob".to_string(),
                amount: Some(amplitude),
                frequency: Some(frequency),
                ..base
            },
            // The pivot offset rides on the `x`/`y` the look-at already uses.
            Modifier::Pendulum {
                period,
                damping,
                reaction,
                initial_angle,
                sway,
                max_angle,
                pivot_dx,
                pivot_dy,
            } => Self {
                kind: "pendulum".to_string(),
                period: Some(period),
                damping: Some(damping),
                reaction: Some(reaction),
                angle: Some(initial_angle),
                sway: Some(sway),
                max_angle: Some(max_angle),
                x: Some(pivot_dx),
                y: Some(pivot_dy),
                ..base
            },
            // `stiffness`/`damping` are the link spring, `frequency` the wind's
            // gusts per second.
            Modifier::Hair {
                side,
                segments,
                stiffness,
                damping,
                wind,
                wind_rate,
                lag,
            } => Self {
                kind: "hair".to_string(),
                side: Some(side.index() as u64),
                segments: Some(segments as u64),
                stiffness: Some(stiffness),
                damping: Some(damping),
                wind: Some(wind),
                frequency: Some(wind_rate),
                lag: Some(lag),
                ..base
            },
        }
    }

    /// The model modifier, or `None` for a kind this version does not know —
    /// a modifier from a newer file is dropped rather than failing the load.
    fn to_modifier(&self) -> Option<buzz_scene::Modifier> {
        use buzz_scene::Modifier;
        match self.kind.as_str() {
            "wiggle" => Some(Modifier::Wiggle {
                amplitude: self.amplitude.unwrap_or(0.0),
                frequency: self.frequency.unwrap_or(1.0),
            }),
            "spring" => Some(Modifier::Spring {
                root: self.root.unwrap_or(0) as usize,
                stiffness: self.stiffness.unwrap_or(120.0),
                damping: self.damping.unwrap_or(12.0),
                coupling: self.coupling.unwrap_or(0.0),
            }),
            "lookat" => Some(Modifier::LookAt {
                x: self.x.unwrap_or(0.0),
                y: self.y.unwrap_or(0.0),
            }),
            "squashstretch" => Some(Modifier::AutoSquashStretch {
                amount: self.amount.unwrap_or(0.0),
            }),
            "breathe" => Some(Modifier::Breathe {
                rate: self.frequency.unwrap_or(14.0),
                depth: self.amount.unwrap_or(1.0),
            }),
            "sway" => Some(Modifier::Sway {
                amount: self.amount.unwrap_or(0.12),
                rate: self.frequency.unwrap_or(0.2),
            }),
            "blink" => Some(Modifier::Blink {
                rate: self.frequency.unwrap_or(12.0),
                duration: self.amount.unwrap_or(0.16),
            }),
            "turn" => Some(Modifier::Turn {
                round: self.amount.unwrap_or(1.0),
            }),
            "hairflow" => Some(Modifier::HairFlow {
                strength: self.amount.unwrap_or(0.08),
                rate: self.frequency.unwrap_or(0.2),
                wavelength: self.wavelength.unwrap_or(0.6),
                wind: self.wind.unwrap_or(0.0),
                lag: self.lag.unwrap_or(0.18),
                root: self.root.unwrap_or(0) as f64,
            }),
            "drift" => Some(Modifier::Drift {
                dx: self.x.unwrap_or(0.0),
                dy: self.y.unwrap_or(0.0),
                span: self.amount.unwrap_or(0.0),
                phase: self.frequency.unwrap_or(0.0),
            }),
            "bob" => Some(Modifier::Bob {
                amplitude: self.amount.unwrap_or(10.0),
                frequency: self.frequency.unwrap_or(0.5),
            }),
            "pendulum" => Some(Modifier::Pendulum {
                period: self.period.unwrap_or(1.6),
                damping: self.damping.unwrap_or(0.12),
                reaction: self.reaction.unwrap_or(0.5),
                initial_angle: self.angle.unwrap_or(0.0),
                sway: self.sway.unwrap_or(0.0),
                max_angle: self.max_angle.unwrap_or(80.0),
                pivot_dx: self.x.unwrap_or(0.0),
                pivot_dy: self.y.unwrap_or(0.0),
            }),
            "hair" => Some(Modifier::Hair {
                side: buzz_scene::PinSide::from_index(self.side.unwrap_or(0) as usize),
                segments: self.segments.unwrap_or(6) as usize,
                stiffness: self.stiffness.unwrap_or(120.0),
                damping: self.damping.unwrap_or(10.0),
                wind: self.wind.unwrap_or(0.0),
                wind_rate: self.frequency.unwrap_or(0.6),
                lag: self.lag.unwrap_or(1.0),
            }),
            _ => None,
        }
    }
}

/// The source of a text object. Version 28. The rendered outlines are the
/// Shape's path (serialized like any shape); this keeps the words editable.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextDataDto {
    pub content: String,
    pub size: f64,
    /// The font family the text was rendered with. Version 30; absent (and
    /// meaning "system default") in older files and any default-font text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// Bold. Version 37; absent in every older file, which is regular.
    #[serde(default, skip_serializing_if = "is_false")]
    pub bold: bool,
    /// Italic. Version 37.
    #[serde(default, skip_serializing_if = "is_false")]
    pub italic: bool,
    /// How the lines line up: `"left"` (the default, and absent), `"centre"` or
    /// `"right"`. Version 37.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<String>,
    /// Per-character styling — a character or run of characters overriding
    /// the fields above. Version 45; empty (and absent) for every text object
    /// with no per-character styling, which is every text object in every
    /// older file and most text in a newer one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<TextRunDto>,
}

/// One run of per-character styling on a [`TextDataDto`] — see
/// [`buzz_scene::TextRun`]. Version 45.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextRunDto {
    /// Char range into the text's `content`, half-open.
    pub start: usize,
    pub end: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
}

/// The stable name an alignment is written under.
fn align_name(align: buzz_scene::TextAlign) -> &'static str {
    match align {
        buzz_scene::TextAlign::Left => "left",
        buzz_scene::TextAlign::Centre => "centre",
        buzz_scene::TextAlign::Right => "right",
    }
}

fn align_from_name(name: &str) -> buzz_scene::TextAlign {
    match name {
        "centre" | "center" => buzz_scene::TextAlign::Centre,
        "right" => buzz_scene::TextAlign::Right,
        // Anything unrecognised is left, which is what text with no alignment
        // has always been.
        _ => buzz_scene::TextAlign::Left,
    }
}

/// One drawing of a character seen from a particular way round. Version 38.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnaroundViewDto {
    /// The apparent yaw this drawing is the view at, in radians.
    pub angle: f64,
    pub drawing: Box<ObjectDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObjectDto {
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Affine coefficients `[a, b, c, d, e, f]`.
    #[serde(default = "identity_coeffs")]
    pub transform: [f64; 6],
    #[serde(default = "yes")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
    /// Filters on this object. Version 9.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<FilterDto>,
    /// How it blends with what is behind it. Version 9.
    #[serde(default, skip_serializing_if = "str::is_empty")]
    pub blend: String,
    /// Which way it faces in space — Animate's 3D Rotation and 3D Translation.
    /// Version 11; absent means flat, which is every object written before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spatial: Option<SpatialDto>,
    /// The transformation point, in the object's own coordinates. Version 14;
    /// absent means the centre of the artwork, which is what every object
    /// written before it used and what an untouched one still uses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pivot: Option<[f64; 2]>,
    /// Live modifiers on this object. Version 27; absent means none, which is
    /// every object written before it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifiers: Vec<ModifierDto>,
    /// The text this object was typed as, when it is text. Version 28.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<TextDataDto>,
    /// The back drawing shown when the object faces away. Version 29. `Box`d so
    /// the DTO is not infinitely sized.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reverse: Option<Box<ObjectDto>>,
    /// **The rest of the turnaround** — every view that is not a plain back.
    /// Version 38. Absent for the front-and-back turnarounds every older file
    /// can hold, which keep writing `reverse` as they always did.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<TurnaroundViewDto>,
    /// Drawn in Object Drawing mode, so Merge strokes leave it alone. Absent
    /// means merge paint, which is every object written before it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub drawing_object: bool,
    /// The spine of a brush stroke. Version 50; absent means none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brush: Option<BrushSpineDto>,
    pub kind: ObjectKindDto,
}

/// A brush stroke's spine: its samples as `[x, y, pressure, time]` rows, and
/// the profile that outlines them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrushSpineDto {
    pub samples: Vec<[f64; 4]>,
    pub profile: buzz_geom::BrushProfile,
}

impl BrushSpineDto {
    fn from_spine(spine: &buzz_geom::BrushSpine) -> Self {
        Self {
            samples: spine
                .samples
                .iter()
                .map(|s| [s.point.x, s.point.y, s.pressure, s.time])
                .collect(),
            profile: spine.profile,
        }
    }

    /// The spine, vouching for `path`: it was written only while it still
    /// described the artwork (see `from_object`), so it is trusted to describe
    /// the path read back with it rather than rebuilt to check — which would
    /// cost an outline per stroke on every open.
    fn to_spine(&self, path: &BezPath) -> buzz_geom::BrushSpine {
        buzz_geom::BrushSpine {
            samples: self
                .samples
                .iter()
                .map(|r| buzz_geom::StrokeSample {
                    point: buzz_geom::Point::new(r[0], r[1]),
                    pressure: r[2],
                    time: r[3],
                })
                .collect(),
            profile: self.profile,
            fingerprint: buzz_geom::brush::path_fingerprint(path),
        }
    }
}

fn identity_coeffs() -> [f64; 6] {
    Affine::IDENTITY.as_coeffs()
}

fn yes() -> bool {
    true
}

/// The default for a lamp's glow in a file written before there was one.
fn full_glow() -> f32 {
    1.0
}

/// The default for a light's glint in a file written before there was one.
/// The one constant, so the format and the renderer cannot drift apart on it.
fn soft_glint() -> f32 {
    buzz_scene::DEFAULT_GLINT
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ObjectKindDto {
    Shape {
        /// SVG path data.
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fill: Option<FillDto>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stroke: Option<StrokeDto>,
        /// How the shape combines with the paint under it. Version 4.
        ///
        /// Defaulted and omitted when Normal, so every version-3 document
        /// still loads and every ordinary shape stays as compact as it was.
        #[serde(default, skip_serializing_if = "is_normal_blend")]
        blend: PaintBlend,
    },
    Group {
        children: Vec<ObjectDto>,
    },
    /// A placed instance of a library symbol. Version 3.
    Instance {
        symbol: u64,
        #[serde(default)]
        first_frame: u32,
        #[serde(default)]
        loop_mode: LoopMode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<ColorTransformDto>,
        /// Lock the instance's playhead to the root timeline's frame. Version
        /// 33; defaulted and skipped when off, so older files read back with
        /// the instance playing as it always did.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        sync_to_root: bool,
        /// What this copy is placed as, when that differs from its symbol's
        /// own type. Version 56; absent otherwise.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placed_as: Option<buzz_scene::SymbolKind>,
        /// The frame it plays to, where that is not the symbol's end. Version
        /// 56; absent otherwise.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        last_frame: Option<u32>,
    },
    /// Artwork rigged to a skeleton. Version 6.
    ///
    /// Only the *pose* is stored — the angles — never the deformed artwork it
    /// produces. A saved deformation would be a second copy of something the
    /// document can already work out, and the two would drift apart the first
    /// time a bone was edited without re-saving every frame.
    Armature {
        root: [f64; 2],
        bones: Vec<BoneDto>,
        /// The parts written out in full. Every file before version 46 wrote
        /// them this way; this build writes `part_refs` instead and still
        /// reads these.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        parts: Vec<RigPartDto>,
        /// The parts by slot number in the document's `rig_parts` table, in
        /// the order the rig draws them. Version 46.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        part_refs: Vec<u32>,
        /// Named poses this character owns. Version 19.
        ///
        /// Defaulted and skipped when empty, so a rig with no poses saves
        /// exactly as it did before and a file from version 18 reads back
        /// with none.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        poses: Vec<NamedPoseDto>,
        /// The rig pattern this skeleton was assembled from. Version 26.
        ///
        /// A name, not the pattern: see `ArmatureData::pattern` for why the
        /// bones remain the truth. Absent for a rig built with the Bone tool,
        /// which is every rig written before version 26.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pattern: Option<String>,
    },
    /// Artwork with warp handles on it. Version 6.
    Warp {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fill: Option<FillDto>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stroke: Option<StrokeDto>,
        #[serde(default, skip_serializing_if = "is_normal_blend")]
        blend: PaintBlend,
        handles: Vec<HandleDto>,
        rigidity: f64,
    },
}

/// One bone of an armature.
///
/// Angles are radians relative to the parent, which is what makes a pose
/// portable: the file records how far the elbow is bent, not where the hand
/// happens to be.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoneDto {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<usize>,
    pub length: f64,
    pub rest_angle: f64,
    pub angle: f64,
    /// Joint rotation limits, `[min, max]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub pinned: bool,
    /// Where this bone's head sits away from its parent's tip. Version 43.
    ///
    /// Absent — and defaulted to zero — on every file saved before this
    /// existed, which is exactly the old behaviour: a head glued to the
    /// parent's tip. See `buzz_rig::Bone::offset`.
    #[serde(default, skip_serializing_if = "is_zero_offset")]
    pub offset: [f64; 2],
}

/// Artwork attached to an armature, and how it follows the bones.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NamedPoseDto {
    pub name: String,
    pub angles: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigPartDto {
    pub artwork: ObjectDto,
    /// Per point, the bones that move it: `[bone, weight]` pairs. Empty for a
    /// rigidly attached part.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub weights: Vec<Vec<(usize, f64)>>,
    /// The single bone a rigid part rides on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rigid_bone: Option<usize>,
}

impl RigPartDto {
    /// Build the part. `pool` is the table slots already built, for artwork
    /// that is itself a rig (it may name only those).
    fn to_part(
        &self,
        images: &buzz_scene::ImageLibrary,
        pool: &[buzz_scene::RigPart],
    ) -> Result<buzz_scene::RigPart, SerialError> {
        let artwork = Arc::new(self.artwork.to_object(images, pool)?);
        let binding = match self.rigid_bone {
            Some(bone) => buzz_scene::RigBinding::Rigid(bone),
            None => buzz_scene::RigBinding::Skin(buzz_rig::SkinBinding {
                points: self.weights.clone(),
            }),
        };
        Ok(buzz_scene::RigPart { artwork, binding })
    }
}

/// Build every slot of the document rig-part table, in order.
///
/// A slot can refer only to slots before it, so one pass is enough and a file
/// that makes a slot refer to itself, or to a later one, is refused rather than
/// followed round in circles.
fn rig_parts_from_table(
    table: &[RigPartDto],
    images: &buzz_scene::ImageLibrary,
) -> Result<Vec<buzz_scene::RigPart>, SerialError> {
    let mut built = Vec::with_capacity(table.len());
    for dto in table {
        let part = dto.to_part(images, &built)?;
        built.push(part);
    }
    Ok(built)
}

/// The rig parts of a document being written, each stored once.
///
/// # Why this exists
///
/// A performance keys a rig every other frame, and every key holds the whole
/// rig. The artwork is the same in all of them (only the pose differs), but
/// written per key it was megabytes a time: deflate's window is 32 KB, so it
/// cannot see that a copy a megabyte back is the same. The fix is in the
/// format, not the compressor: the artwork goes in a table once and a key says
/// which slots it uses.
///
/// # Telling parts apart
///
/// Two ways, cheapest first.
///
/// * **By allocation.** Keys made by cloning an object share the artwork's
///   `Arc`, so the same address with an equal binding is the same part, found
///   without converting the artwork again. The pool keeps a handle on each
///   artwork it has seen so an address cannot be reused by a different one
///   while the pool lives.
/// * **By content.** Two separate allocations that write the same bytes (a
///   document reopened from an older file, a rig pasted twice) are still one
///   part. The part is converted and its compact JSON compared exactly. It is
///   the bytes themselves that are compared, not a hash of them, so there is no
///   collision to be unlucky with, and a part that differs in anything at all
///   gets a slot of its own.
#[derive(Default)]
struct PartPool {
    /// The table, in slot order.
    parts: Vec<RigPartDto>,
    by_artwork: std::collections::HashMap<usize, Vec<SeenPart>>,
    by_content: std::collections::HashMap<Vec<u8>, u32>,
}

/// A part the pool has already given a slot to.
struct SeenPart {
    /// Held only so the address it is filed under cannot be reused.
    #[allow(dead_code)]
    artwork: Arc<Object>,
    binding: buzz_scene::RigBinding,
    slot: u32,
}

impl PartPool {
    /// The slot holding `part`, adding it to the table if it is new.
    fn slot_for(&mut self, part: &buzz_scene::RigPart, max_id: &mut u64) -> u32 {
        let address = Arc::as_ptr(&part.artwork) as usize;
        if let Some(seen) = self
            .by_artwork
            .get(&address)
            .and_then(|seen| seen.iter().find(|s| s.binding == part.binding))
        {
            return seen.slot;
        }

        // Converted before it is stored, so any rig *inside* this artwork gets
        // its slots first: a slot only ever refers backwards.
        let dto = RigPartDto {
            artwork: ObjectDto::from_object(&part.artwork, max_id, self),
            weights: match &part.binding {
                buzz_scene::RigBinding::Skin(skin) => skin.points.clone(),
                buzz_scene::RigBinding::Rigid(_) => Vec::new(),
            },
            rigid_bone: match &part.binding {
                buzz_scene::RigBinding::Rigid(bone) => Some(*bone),
                buzz_scene::RigBinding::Skin(_) => None,
            },
        };
        let slot = match serde_json::to_vec(&dto) {
            Ok(bytes) => match self.by_content.get(&bytes) {
                Some(&slot) => slot,
                None => {
                    let slot = self.parts.len() as u32;
                    self.parts.push(dto);
                    self.by_content.insert(bytes, slot);
                    slot
                }
            },
            // Plain data does not fail to write; if it somehow did, the part
            // still gets a slot, just without being matched against others.
            Err(_) => {
                let slot = self.parts.len() as u32;
                self.parts.push(dto);
                slot
            }
        };
        self.by_artwork.entry(address).or_default().push(SeenPart {
            artwork: part.artwork.clone(),
            binding: part.binding.clone(),
            slot,
        });
        slot
    }
}

/// A warp handle: where it was placed, and where it has been dragged.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct HandleDto {
    pub rest: [f64; 2],
    pub current: [f64; 2],
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_ground(value: &buzz_light::ShadowFall) -> bool {
    *value == buzz_light::ShadowFall::Ground
}

fn is_true(value: &bool) -> bool {
    *value
}

/// An instance's colour effect.
///
/// Written as two arrays rather than as Animate's Advanced-panel percentages
/// so the stored value is exactly what the renderer multiplies by; the panel's
/// percentages are a view of it, not the truth.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ColorTransformDto {
    /// Per-channel multiplier, RGBA.
    pub multiply: [f32; 4],
    /// Per-channel offset in 0..=1 units, RGBA.
    pub add: [f32; 4],
}

/// One colour at one place along a gradient's ramp.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GradientStopDto {
    pub offset: f64,
    /// `#RRGGBB` or `#RRGGBBAA`, as every other colour in this format.
    pub color: String,
}

/// A gradient, in the unit space the model defines, plus where it goes.
///
/// The transform is stored as the six affine coefficients rather than as a
/// centre, an angle and a size. It is what the model holds, what SWF and XFL
/// hold, and what Animate's Gradient Transform tool edits — decomposing it into
/// named parts on the way out and recomposing on the way in would lose a skewed
/// gradient and gain nothing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GradientDto {
    /// "linear" or "radial".
    pub kind: String,
    pub stops: Vec<GradientStopDto>,
    /// Unit space to the object's own space: `[a, b, c, d, e, f]`.
    pub transform: [f64; 6],
    /// "pad", "reflect" or "repeat". Absent means "pad", which is Animate's
    /// default and the only one that cannot show a seam.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spread: Option<String>,
    /// Radial only: where the hot spot sits along the unit x axis.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub focal: f64,
}

/// A fill. **Exactly one of `color` and `gradient` is written.**
///
/// `color` is an `Option` so that a gradient fill does not also carry a flat
/// colour that means nothing and could disagree with the ramp. Older files
/// always have it, so they still load: a missing `gradient` and a present
/// `color` is precisely what every file before version 16 contains.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FillDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Version 16.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gradient: Option<GradientDto>,
    /// Version 17.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageFillDto>,
    #[serde(default)]
    pub rule: FillMode,
    /// **The palette swatch this colour came from.** Version 40; absent for
    /// every colour picked freehand, which is every colour in every older file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swatch: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StrokeDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Version 16.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gradient: Option<GradientDto>,
    /// Version 17.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageFillDto>,
    pub width: f64,
    #[serde(default)]
    pub hairline: bool,
    /// **The palette swatch this colour came from.** Version 40; absent for
    /// every colour picked freehand, which is every colour in every older file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swatch: Option<u64>,
    /// Solid, dashed or dotted. Version 55; absent means Solid, which is
    /// every stroke in every older file, and a Solid stroke writes nothing
    /// here so an old file round-trips byte-identical.
    #[serde(default, skip_serializing_if = "is_solid_dash")]
    pub dash: buzz_scene::StrokeDash,
    /// Caps, corners and dash lengths; absent for a plain round line, which
    /// is every line in every older file.
    #[serde(default, skip_serializing_if = "are_plain_ends")]
    pub ends: buzz_scene::StrokeEnds,
}

// ---------------------------------------------------------------------------
// Paint <-> DTO
// ---------------------------------------------------------------------------

fn gradient_to_dto(g: &Gradient) -> GradientDto {
    GradientDto {
        kind: match g.kind {
            GradientKind::Linear => "linear",
            GradientKind::Radial => "radial",
        }
        .to_string(),
        stops: g
            .stops()
            .iter()
            .map(|s| GradientStopDto {
                offset: s.offset,
                color: color_to_hex(s.color),
            })
            .collect(),
        transform: g.transform.as_coeffs(),
        spread: match g.spread {
            GradientSpread::Pad => None,
            GradientSpread::Reflect => Some("reflect".to_string()),
            GradientSpread::Repeat => Some("repeat".to_string()),
        },
        focal: g.focal,
    }
}

fn gradient_from_dto(dto: &GradientDto) -> Result<Gradient, SerialError> {
    let kind = match dto.kind.as_str() {
        "linear" => GradientKind::Linear,
        "radial" => GradientKind::Radial,
        other => {
            return Err(SerialError::Unsupported(format!(
                "unknown gradient kind {other:?}"
            )));
        }
    };
    let spread = match dto.spread.as_deref() {
        None | Some("pad") => GradientSpread::Pad,
        Some("reflect") => GradientSpread::Reflect,
        Some("repeat") => GradientSpread::Repeat,
        Some(other) => {
            return Err(SerialError::Unsupported(format!(
                "unknown gradient spread {other:?}"
            )));
        }
    };
    let stops = dto
        .stops
        .iter()
        .map(|s| {
            Ok(buzz_scene::GradientStop {
                offset: s.offset,
                color: color_from_hex(&s.color)?,
            })
        })
        .collect::<Result<Vec<_>, SerialError>>()?;

    let mut g = Gradient::new(kind, stops);
    g.transform = Affine::new(dto.transform);
    g.spread = spread;
    g.focal = dto.focal;
    Ok(g)
}

/// A bitmap fill: which image, and where it sits.
///
/// **The pixels are not here.** The image is written once into the container's
/// `media/` directory, byte for byte as it was imported, and referred to by id
/// — the same arrangement sounds have used since version 7, and for the same
/// reason: a document with one photograph placed forty times must not hold
/// forty copies of it, and `document.json` must stay a text file a person can
/// read.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageFillDto {
    pub image: u64,
    /// Unit square to the object's own space: `[a, b, c, d, e, f]`.
    pub transform: [f64; 6],
    /// Absent means smoothed, which is what a photograph wants and what the
    /// overwhelming majority of images are.
    #[serde(default = "smoothing_on", skip_serializing_if = "is_smoothing_on")]
    pub smooth: bool,
    /// Repeat the image across the shape (a seamless texture) rather than
    /// stretching one copy. Version 31; absent (and off) for imported photos.
    #[serde(default, skip_serializing_if = "is_false")]
    pub tile: bool,
}

fn smoothing_on() -> bool {
    true
}

fn is_smoothing_on(v: &bool) -> bool {
    *v
}

/// An imported bitmap. The file itself lives in `media/`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageAssetDto {
    pub id: u64,
    pub name: String,
    /// File extension, which is also how the media entry is named.
    pub format: String,
    pub width: u32,
    pub height: u32,
    /// Painted with the brush rather than imported. Version 39; absent for
    /// every imported picture, which is what an older file's images all are.
    #[serde(default, skip_serializing_if = "is_false")]
    pub painted: bool,
    /// **How to make this image, rather than the image.** Version 36.
    ///
    /// Present only for a procedural texture, and when it is present the
    /// container writes no media file at all: the tile is baked again on load
    /// from a handful of numbers. A wall of brick costs about ninety bytes
    /// instead of a quarter of a megabyte, and — the point of it — the texture
    /// is still a texture when the file comes back, not a picture of one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<TextureRecipeDto>,
}

/// A procedural texture's recipe. Version 36.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextureRecipeDto {
    pub kind: String,
    /// The two colours, as the same hex strings every other colour in the
    /// format uses.
    pub fg: String,
    pub bg: String,
    pub detail: u32,
    pub contrast: f64,
}

impl TextureRecipeDto {
    pub fn from_recipe(r: &buzz_scene::TextureRecipe) -> Self {
        Self {
            kind: texture_kind_name(r.kind).to_string(),
            fg: color_to_hex(r.fg),
            bg: color_to_hex(r.bg),
            detail: r.detail,
            contrast: r.contrast,
        }
    }

    pub fn to_recipe(&self) -> Option<buzz_scene::TextureRecipe> {
        Some(buzz_scene::TextureRecipe {
            kind: texture_kind_from_name(&self.kind)?,
            // A colour that will not parse is not worth losing the texture
            // over: the recipe keeps its shape and takes plain black or white.
            fg: color_from_hex(&self.fg).unwrap_or(Color::BLACK),
            bg: color_from_hex(&self.bg).unwrap_or(Color::WHITE),
            detail: self.detail,
            contrast: self.contrast,
        })
    }
}

/// The stable name a texture kind is written under.
///
/// Its own spelling rather than the enum's, because the label on a button is
/// free to change and this is in people's files.
fn texture_kind_name(kind: buzz_scene::TextureKind) -> &'static str {
    use buzz_scene::TextureKind as K;
    match kind {
        K::Paper => "paper",
        K::Canvas => "canvas",
        K::Noise => "noise",
        K::Checker => "checker",
        K::Dots => "dots",
        K::Stripes => "stripes",
        K::Bricks => "bricks",
        K::Wood => "wood",
        K::Hatch => "hatch",
        // Ground cover. Version 26. Prefixed by family, so the name says what
        // it is without the button beside it: "lawn" alone could be anything.
        K::GrassLawn => "grass-lawn",
        K::GrassBlades => "grass-blades",
        K::GrassMeadow => "grass-meadow",
        K::GrassDry => "grass-dry",
        K::GrassMoss => "grass-moss",
        K::GrassClover => "grass-clover",
        K::DirtSoil => "dirt-soil",
        K::DirtGravel => "dirt-gravel",
        K::DirtSand => "dirt-sand",
        K::DirtCracked => "dirt-cracked",
        K::DirtPebbles => "dirt-pebbles",
        K::DirtMud => "dirt-mud",
    }
}

fn texture_kind_from_name(name: &str) -> Option<buzz_scene::TextureKind> {
    buzz_scene::TextureKind::ALL
        .into_iter()
        .find(|k| texture_kind_name(*k) == name)
}

/// Write a paint out as the fields the DTOs carry.
fn paint_to_dto(paint: &Paint) -> (Option<String>, Option<GradientDto>, Option<ImageFillDto>) {
    match paint {
        Paint::Solid(c) => (Some(color_to_hex(*c)), None, None),
        Paint::Gradient(g) => (None, Some(gradient_to_dto(g)), None),
        Paint::Image(i) => (
            None,
            None,
            Some(ImageFillDto {
                image: i.asset.id.0,
                transform: i.transform.as_coeffs(),
                smooth: i.smooth,
                tile: i.tile,
            }),
        ),
    }
}

/// Read a paint back.
///
/// A file with neither field is not an error: it is a shape whose colour is
/// missing, and refusing to open the whole document over one absent fill would
/// lose everything else in it. Black is what an unpainted fill has always
/// meant.
fn paint_from_dto(
    color: Option<&String>,
    gradient: Option<&GradientDto>,
    image: Option<&ImageFillDto>,
    images: &buzz_scene::ImageLibrary,
) -> Result<Paint, SerialError> {
    // **A bitmap whose file is missing falls back to a colour rather than
    // refusing the document.** A `.buzz` that lost its `media/` entry — copied
    // out of a zip by hand, or truncated — should still open with everything
    // else intact; the shape is there, its outline is there, and only the
    // picture inside it is gone.
    if let Some(fill) = image {
        match images.get(buzz_scene::ImageId(fill.image)) {
            Some(asset) => {
                return Ok(Paint::Image(Box::new(buzz_scene::ImageFill {
                    asset: std::sync::Arc::clone(asset),
                    transform: Affine::new(fill.transform),
                    smooth: fill.smooth,
                    tile: fill.tile,
                    fade: 1.0,
                })));
            }
            None => return Ok(Paint::Solid(Color::from_rgb8(0x80, 0x80, 0x80))),
        }
    }
    match (gradient, color) {
        (Some(g), _) => Ok(Paint::Gradient(std::sync::Arc::new(gradient_from_dto(g)?))),
        (None, Some(c)) => Ok(Paint::Solid(color_from_hex(c)?)),
        (None, None) => Ok(Paint::Solid(Color::BLACK)),
    }
}

fn fill_to_dto(f: &FillSpec) -> FillDto {
    let (color, gradient, image) = paint_to_dto(&f.paint);
    FillDto {
        color,
        gradient,
        image,
        rule: f.rule,
        swatch: f.swatch.map(|id| id.0),
    }
}

fn fill_from_dto(f: &FillDto, images: &buzz_scene::ImageLibrary) -> Result<FillSpec, SerialError> {
    Ok(FillSpec {
        paint: paint_from_dto(
            f.color.as_ref(),
            f.gradient.as_ref(),
            f.image.as_ref(),
            images,
        )?,
        rule: f.rule,
        swatch: f.swatch.map(buzz_scene::SwatchId),
    })
}

fn stroke_to_dto(s: &StrokeSpec) -> StrokeDto {
    let (color, gradient, image) = paint_to_dto(&s.paint);
    StrokeDto {
        color,
        gradient,
        image,
        width: s.width,
        hairline: s.hairline,
        swatch: s.swatch.map(|id| id.0),
        dash: s.dash,
        ends: s.ends,
    }
}

fn stroke_from_dto(
    s: &StrokeDto,
    images: &buzz_scene::ImageLibrary,
) -> Result<StrokeSpec, SerialError> {
    Ok(StrokeSpec {
        paint: paint_from_dto(
            s.color.as_ref(),
            s.gradient.as_ref(),
            s.image.as_ref(),
            images,
        )?,
        width: s.width,
        hairline: s.hairline,
        swatch: s.swatch.map(buzz_scene::SwatchId),
        dash: s.dash,
        ends: s.ends,
    })
}

// ---------------------------------------------------------------------------
// Scene -> DTO
// ---------------------------------------------------------------------------

impl LayerDto {
    fn from_layer(layer: &Layer, max_id: &mut u64, pool: &mut PartPool) -> Self {
        *max_id = (*max_id).max(layer.id.0);
        Self {
            id: layer.id.0,
            name: layer.name.clone(),
            kind: layer.kind,
            parent: layer.parent.map(|p| p.0),
            follows: layer.follows.map(|p| p.0),
            follows_bone: layer.follows_bone,
            rest_pose: layer.rest_pose.map(|m| m.as_coeffs()),
            visible: layer.visible,
            locked: layer.locked,
            outline: layer.outline,
            highlight: layer.highlight.map(color_to_hex),
            unlit: layer.unlit,
            edit_hidden: layer.edit_hidden,
            casts_shadow: layer.casts_shadow,
            alpha: layer.alpha,
            brightness: layer.brightness,
            tint: (layer.tint_amount > 0.0).then(|| color_to_hex(layer.tint)),
            tint_amount: layer.tint_amount,
            blend: layer.blend,
            color: color_to_hex(layer.color),
            height: layer.height,
            depth: layer.depth,
            collapsed: layer.collapsed,
            audio_guide: layer.audio_guide,
            puppet: layer.puppet,
            puppet_instance: layer.puppet_instance.map(|id| id.0),
            main_sound: layer.main_sound,
            cast_source: layer.cast_source.clone(),
            moods: layer.moods.clone(),
            acting: layer.acting.clone(),
            traits: layer.traits,
            filters: layer.filters.iter().map(FilterDto::from_filter).collect(),
            length: layer.frames.length(),
            keyframes: layer
                .frames
                .keyframes()
                .iter()
                .map(|k| KeyframeDto {
                    start: k.start,
                    label: k.label.clone(),
                    objects: k
                        .objects
                        .iter()
                        .map(|o| ObjectDto::from_object(o, max_id, pool))
                        .collect(),
                    tween: k.tween,
                    ease_curve: k.ease_curve.clone(),
                    color: (!k.color.is_identity()).then_some(k.color),
                    alpha: 1.0,
                    generated: k.generated,
                    stamp: k.stamp,
                    sound: k.sound.map(|s| SoundDto {
                        sound: s.sound.0,
                        sync: s.sync,
                        volume: s.volume,
                        loops: s.loops,
                        trim_start: s.trim_start,
                        trim_end: s.trim_end,
                    }),
                })
                .collect(),
            objects: Vec::new(),
        }
    }

    fn to_layer(
        &self,
        images: &buzz_scene::ImageLibrary,
        pool: &[buzz_scene::RigPart],
    ) -> Result<Layer, SerialError> {
        let mut layer = Layer::new(LayerId(self.id), self.name.clone(), self.kind);
        layer.parent = self.parent.map(LayerId);
        layer.follows = self.follows.map(LayerId);
        layer.follows_bone = self.follows_bone;
        layer.rest_pose = self.rest_pose.map(buzz_geom::Affine::new);
        layer.visible = self.visible;
        layer.locked = self.locked;
        layer.outline = self.outline;
        layer.unlit = self.unlit;
        layer.edit_hidden = self.edit_hidden;
        layer.casts_shadow = self.casts_shadow;
        layer.highlight = match &self.highlight {
            Some(h) => Some(color_from_hex(h)?),
            None => None,
        };
        // Clamped on the way in: a document written by hand, or by a build
        // that meant something else by this number, must not make a layer
        // invisible or brighter than it can be.
        layer.alpha = if self.alpha.is_finite() {
            self.alpha.clamp(0.0, 1.0)
        } else {
            1.0
        };
        layer.color = color_from_hex(&self.color)?;
        layer.height = self.height;
        // A corrupt value must not put a layer behind the camera for good.
        layer.depth = if self.depth.is_finite() {
            self.depth
        } else {
            0.0
        };
        layer.collapsed = self.collapsed;
        layer.audio_guide = self.audio_guide;
        layer.puppet = self.puppet;
        layer.puppet_instance = self.puppet_instance.map(buzz_scene::ObjectId);
        layer.main_sound = self.main_sound;
        layer.cast_source = self.cast_source.clone();
        layer.moods = self.moods.clone();
        layer.acting = self.acting.clone();
        layer.traits = self.traits;
        layer.brightness = self.brightness;
        if let Some(t) = &self.tint {
            layer.tint = color_from_hex(t).unwrap_or(peniko::Color::WHITE);
        }
        layer.tint_amount = self.tint_amount;
        layer.blend = self.blend;
        for filter in &self.filters {
            layer.filters.push(filter.to_filter()?);
        }

        // Version 1 stored a flat object list, which meant exactly "one
        // keyframe at frame 0". Translate rather than reject.
        let source: Vec<KeyframeDto> = if self.keyframes.is_empty() && !self.objects.is_empty() {
            vec![KeyframeDto {
                start: 0,
                label: None,
                objects: self.objects.clone(),
                tween: Tween::default(),
                ease_curve: None,
                sound: None,
                color: None,
                alpha: 1.0,
                generated: false,
                stamp: None,
            }]
        } else {
            self.keyframes.clone()
        };

        let mut keyframes = Vec::with_capacity(source.len());
        for k in &source {
            let mut objects = Vec::with_capacity(k.objects.len());
            for object in &k.objects {
                objects.push(Arc::new(object.to_object(images, pool)?));
            }
            keyframes.push(buzz_scene::Keyframe {
                start: k.start,
                objects: Arc::new(objects),
                label: k.label.clone(),
                tween: k.tween,
                ease_curve: k.ease_curve.clone(),
                color: k.color.unwrap_or_else(|| buzz_scene::ColorTransform::alpha(k.alpha)),
                generated: k.generated,
                stamp: k.stamp,
                sound: k.sound.map(|s| buzz_scene::SoundRef {
                    sound: buzz_scene::SoundId(s.sound),
                    sync: s.sync,
                    volume: s.volume,
                    loops: s.loops,
                    trim_start: s.trim_start,
                    trim_end: s.trim_end,
                }),
            });
        }
        layer.frames = buzz_scene::LayerTimeline::from_parts(keyframes, self.length.max(1));
        Ok(layer)
    }
}

impl SymbolDto {
    fn from_symbol(symbol: &Symbol, max_id: &mut u64, pool: &mut PartPool) -> Self {
        *max_id = (*max_id).max(symbol.id.0);
        Self {
            id: symbol.id.0,
            name: symbol.name.clone(),
            kind: symbol.kind,
            folder: symbol.folder.clone(),
            registration: [symbol.registration.x, symbol.registration.y],
            layers: symbol
                .layers
                .iter()
                .map(|l| LayerDto::from_layer(l, max_id, pool))
                .collect(),
            tags: symbol.tags.clone(),
            set: symbol.set.iter().map(|id| id.0).collect(),
            pose_default: symbol
                .pose_default
                .as_ref()
                .map(|layers| layers.iter().map(|l| LayerDto::from_layer(l, max_id, pool)).collect()),
            pose_history: symbol
                .pose_history
                .iter()
                .map(|layers| layers.iter().map(|l| LayerDto::from_layer(l, max_id, pool)).collect())
                .collect(),
        }
    }

    fn to_symbol(
        &self,
        images: &buzz_scene::ImageLibrary,
        pool: &[buzz_scene::RigPart],
    ) -> Result<Symbol, SerialError> {
        let mut symbol = Symbol::new(SymbolId(self.id), self.name.clone(), self.kind);
        symbol.folder = self.folder.clone();
        symbol.registration = buzz_geom::Point::new(self.registration[0], self.registration[1]);
        symbol.tags = self.tags.clone();
        symbol.set = self.set.iter().map(|id| SymbolId(*id)).collect();
        for (index, dto) in self.layers.iter().enumerate() {
            symbol.layers.insert(index, dto.to_layer(images, pool)?);
        }
        let stack = |dtos: &[LayerDto]| -> Result<buzz_scene::LayerStack, SerialError> {
            let mut layers = buzz_scene::LayerStack::new();
            for (index, dto) in dtos.iter().enumerate() {
                layers.insert(index, dto.to_layer(images, pool)?);
            }
            Ok(layers)
        };
        if let Some(dtos) = &self.pose_default {
            symbol.pose_default = Some(stack(dtos)?);
        }
        for dtos in &self.pose_history {
            symbol.pose_history.push(stack(dtos)?);
        }
        Ok(symbol)
    }
}

impl DocumentDto {
    pub fn from_scene(scene: &Scene) -> Self {
        let mut max_id = 0u64;
        // Every rig part in the document, each stored once however many
        // keyframes hold it. Filled as the layers and symbols are walked.
        let mut pool = PartPool::default();
        // `stage_layers`, not `layers`: with a symbol open for editing the
        // latter is the symbol's timeline, and saving it as the document's
        // would quietly replace the main timeline with the symbol's contents.
        let layers: Vec<LayerDto> = scene
            .stage_layers()
            .iter()
            .map(|layer| LayerDto::from_layer(layer, &mut max_id, &mut pool))
            .collect();

        // Symbols share the id allocator with stage layers and objects, so
        // their ids have to raise `max_id` too.
        let library = LibraryDto {
            symbols: scene
                .library()
                .iter()
                .map(|s| SymbolDto::from_symbol(s, &mut max_id, &mut pool))
                .collect(),
            folders: scene.library().folders().cloned().collect(),
        };

        let mut dto = Self {
            brief: scene.brief().to_string(),
            format_version: FORMAT_VERSION,
            stage: StageDto {
                width: scene.stage().size.width,
                height: scene.stage().size.height,
                background: color_to_hex(scene.stage().background),
                frame_rate: scene.stage().frame_rate,
                post: PostDto::from_settings(&scene.stage().post),
                sort_by_depth: scene.stage().sort_by_depth,
                auto_depth: scene.stage().auto_depth,
            },
            layers,
            max_id,
            camera: {
                let cam = scene.camera();
                let has_content = !cam.is_empty()
                    || cam.enabled
                    || cam.aperture != 0.0
                    || cam.shutter != 0.0
                    || cam.lines_follow_zoom
                    || !cam.angles.is_empty()
                    // A shot whose only camera work is a focus pull still has a
                    // camera worth writing.
                    || !cam.focus_keys().is_empty();
                has_content.then(|| CameraDto {
                    enabled: cam.enabled,
                    locked: cam.locked,
                    lines_follow_zoom: cam.lines_follow_zoom,
                    focal_distance: cam.focal_distance,
                    aperture: cam.aperture,
                    focus_depth: cam.focus_depth,
                    keys: cam.keys().iter().map(camera_key_to_dto).collect(),
                    angles: cam
                        .angles
                        .iter()
                        .map(|a| NamedAngleDto {
                            name: a.name.clone(),
                            state: camera_key_to_dto(&a.state),
                        })
                        .collect(),
                    shutter: cam.shutter,
                    blur_samples: cam.blur_samples,
                    focus_keys: cam
                        .focus_keys()
                        .iter()
                        .map(|k| FocusKeyDto {
                            frame: k.frame,
                            focus_depth: k.focus_depth,
                            aperture: k.aperture,
                        })
                        .collect(),
                })
            },
            library,
            sounds: scene
                .sounds()
                .iter()
                .map(|sound| {
                    max_id = max_id.max(sound.id.0);
                    SoundAssetDto {
                        id: sound.id.0,
                        name: sound.name.clone(),
                        format: sound.format.clone(),
                        sample_rate: sound.sample_rate,
                        channels: sound.channels,
                        length: sound.length,
                    }
                })
                .collect(),
            swatches: scene
                .swatches()
                .iter()
                .map(|s| SwatchDto {
                    id: s.id.0,
                    name: s.name.clone(),
                    color: color_to_hex(s.color),
                    folder: s.folder.clone(),
                })
                .collect(),
            swatch_folders: scene.swatches().folders().cloned().collect(),
            images: scene
                .images()
                .iter()
                .map(|image| {
                    max_id = max_id.max(image.id.0);
                    ImageAssetDto {
                        id: image.id.0,
                        name: image.name.clone(),
                        format: image.format.clone(),
                        width: image.width,
                        height: image.height,
                        painted: image.painted,
                        recipe: image.recipe.as_ref().map(TextureRecipeDto::from_recipe),
                    }
                })
                .collect(),
            looping: scene.looping().enabled.then(|| LoopDto {
                start: scene.looping().start,
                end: scene.looping().end,
                repeats: scene.looping().repeats,
            }),
            lights: (!scene.lights().lights.is_empty() || scene.lights().no_character_shadows).then(|| LightRigDto {
                enabled: scene.lights().enabled,
                base: color_to_hex(scene.lights().base),
                modelling: scene.lights().modelling,
                edges: scene.lights().edges,
                model: scene.lights().model,
                shadows_only: scene.lights().shadows_only,
                painted_colours: scene.lights().painted_colours,
                no_character_shadows: scene.lights().no_character_shadows,
                lights: scene
                    .lights()
                    .lights
                    .iter()
                    .map(|light| {
                        max_id = max_id.max(light.id.0);
                        let mut dto = LightDto {
                            id: light.id.0,
                            name: light.name.clone(),
                            kind: light.kind.label().to_ascii_lowercase(),
                            color: color_to_hex(light.color),
                            intensity: light.intensity,
                            enabled: light.enabled,
                            shadows: light.shadows,
                            fall: light.fall,
                            shadow_strength: light.shadow_strength,
                            shadow_length: light.shadow_length,
                            shadow_adjustment: light.shadow_adjustment,
                            standing_height: light.standing_height,
                            softness: light.softness,
                            glow: light.glow,
                            flicker: light.flicker,
                            rim: light.rim,
                            glint: light.glint,
                            storm: light.storm,
                            above: light.above,
                            locked: light.locked,
                            azimuth: None,
                            elevation: None,
                            horizon: None,
                            position: None,
                            height: None,
                            radius: None,
                            throw: None,
                            width: None,
                            track: light
                                .track
                                .as_ref()
                                .filter(|t| !t.is_empty())
                                .map(LightTrackDto::from_track),
                        };
                        match light.kind {
                            buzz_scene::LightKind::Sun { azimuth, elevation } => {
                                dto.azimuth = Some(azimuth);
                                dto.elevation = Some(elevation);
                            }
                            buzz_scene::LightKind::Sky { horizon } => {
                                dto.horizon = Some(color_to_hex(horizon));
                            }
                            buzz_scene::LightKind::Lamp {
                                position,
                                height,
                                radius,
                            } => {
                                dto.position = Some([position.x, position.y]);
                                dto.height = Some(height);
                                dto.radius = Some(radius);
                            }
                            buzz_scene::LightKind::Gloom {
                                edge,
                                facing,
                                throw,
                                width,
                            } => {
                                dto.position = Some([edge.x, edge.y]);
                                dto.azimuth = Some(facing);
                                dto.throw = Some(throw);
                                dto.width = Some(width);
                            }
                        }
                        dto
                    })
                    .collect(),
            }),
            rig_parts: Vec::new(),
            shadow_layer: ShadowLayerDto::from_layer(scene.shadow_layer()),
        };
        dto.rig_parts = pool.parts;
        dto
    }

    /// Rebuild a scene. Fails only on genuinely malformed data.
    /// Rebuild the document, with no bitmaps.
    ///
    /// The container supplies them — they live in `media/` — so anything that
    /// reads a `.buzz` goes through [`Self::to_scene_with_images`]. This is for
    /// callers that have only the JSON, chiefly the tests.
    pub fn to_scene(&self) -> Result<Scene, SerialError> {
        self.to_scene_with_images(buzz_scene::ImageLibrary::default())
    }

    /// Rebuild the document with its bitmaps already decoded.
    ///
    /// The library is built **before** any layer is converted, because a fill
    /// refers to an image by id and resolves against it as it is read — the
    /// same ordering the symbol library needs, and for the same reason.
    pub fn to_scene_with_images(
        &self,
        images: buzz_scene::ImageLibrary,
    ) -> Result<Scene, SerialError> {
        if self.format_version > FORMAT_VERSION {
            return Err(SerialError::UnsupportedVersion {
                found: self.format_version,
                supported: FORMAT_VERSION,
            });
        }

        let _filters = ReadingOldFilters::while_reading(self.format_version);
        let mut scene = Scene::empty();
        // Installed before anything is converted, so a fill can resolve
        // against it as the layers are read.
        let mut images = images;
        // **A procedural texture is baked from its recipe, here.** It has no
        // media file for the container to have read — the recipe *is* the file —
        // so it is rebuilt from the document alone, which also means the plain
        // DTO round-trip reconstructs it without an archive.
        for entry in &self.images {
            if let Some(recipe) = entry.recipe.as_ref().and_then(|r| r.to_recipe()) {
                images.insert(buzz_scene::ImageAsset::from_recipe(
                    buzz_scene::ImageId(entry.id),
                    entry.name.clone(),
                    recipe,
                    entry.width.max(16),
                ));
            }
        }
        *scene.images_mut() = images.clone();
        if !self.brief.is_empty() {
            scene.set_brief(self.brief.clone());
        }
        let images = &images;
        *scene.stage_mut() = StageProperties {
            size: Size::new(self.stage.width, self.stage.height),
            background: color_from_hex(&self.stage.background)?,
            frame_rate: self.stage.frame_rate,
            post: match &self.stage.post {
                Some(dto) => dto.to_settings()?,
                None => buzz_scene::PostSettings::default(),
            },
            sort_by_depth: self.stage.sort_by_depth,
            auto_depth: self.stage.auto_depth,
        };

        // The rig-part table is resolved before anything that refers to it. A
        // slot is built once, so every keyframe naming it shares one set of
        // artwork instead of each reading its own copy.
        let rig_parts = rig_parts_from_table(&self.rig_parts, images)?;

        for (index, dto) in self.layers.iter().enumerate() {
            scene
                .edit_stage_layers()
                .insert(index, dto.to_layer(images, &rig_parts)?);
        }

        // The library loads before anything can reference it, so an instance
        // never resolves against a half-built one.
        for folder in &self.library.folders {
            scene.library_mut().add_folder(folder);
        }
        for dto in &self.library.symbols {
            let symbol = dto.to_symbol(images, &rig_parts)?;
            scene.library_mut().insert(symbol);
        }

        if let Some(camera) = &self.camera {
            let mut track = buzz_scene::CameraTrack::from_parts(
                camera
                    .keys
                    .iter()
                    // Clamped on the way in: a corrupt or hand-edited tilt must
                    // not produce a camera looking through the back of the scene.
                    .map(|k| camera_key_from_dto(k).clamped())
                    .collect(),
                camera.enabled,
                camera.focal_distance,
            );
            track.locked = camera.locked;
            track.lines_follow_zoom = camera.lines_follow_zoom;
            track.aperture = camera.aperture.max(0.0);
            track.focus_depth = camera.focus_depth;
            // A negative or nonsense shutter is simply a shut one; the sample
            // count is bounded where it is used, so a silly number here costs
            // nothing but is not carried around either.
            track.shutter = if camera.shutter.is_finite() {
                camera.shutter.max(0.0)
            } else {
                0.0
            };
            track.blur_samples = camera
                .blur_samples
                .clamp(1, buzz_scene::camera_track::MAX_BLUR_SAMPLES);
            // Sorted and clamped on the way in, for the same reason the camera's
            // own keys are: nothing about a file guarantees their order.
            track.set_focus_keys(
                camera
                    .focus_keys
                    .iter()
                    .map(|k| buzz_scene::FocusKey {
                        frame: k.frame,
                        focus_depth: k.focus_depth,
                        aperture: k.aperture,
                    })
                    .collect(),
            );
            track.angles = camera
                .angles
                .iter()
                .map(|a| buzz_scene::NamedAngle {
                    name: a.name.clone(),
                    state: camera_key_from_dto(&a.state).clamped(),
                })
                .collect();
            *scene.camera_mut() = track;
        }

        // Sounds come back without their audio: the bytes live in the
        // container's `media/` directory and are reattached by the loader,
        // which is the only place that has the archive open.
        for sound in &self.sounds {
            scene.sounds_mut().insert(buzz_scene::SoundAsset {
                id: buzz_scene::SoundId(sound.id),
                name: sound.name.clone(),
                data: Arc::new(Vec::new()),
                format: sound.format.clone(),
                sample_rate: sound.sample_rate,
                channels: sound.channels,
                length: sound.length,
            });
        }

        // The palette. A file written before version 13 has none, and gets
        // the default one — the ten colours the Color panel always offered,
        // which is what such a document effectively had.
        if self.swatches.is_empty() && self.swatch_folders.is_empty() {
            *scene.swatches_mut() = buzz_scene::default_swatches();
        } else {
            let palette = scene.swatches_mut();
            for folder in &self.swatch_folders {
                palette.add_folder(folder);
            }
            for dto in &self.swatches {
                let mut swatch = buzz_scene::Swatch::new(
                    buzz_scene::SwatchId(dto.id),
                    dto.name.clone(),
                    color_from_hex(&dto.color)?,
                );
                swatch.folder = dto.folder.clone();
                palette.insert(swatch);
            }
        }

        if let Some(region) = &self.looping {
            // Clamped on the way in: a file hand-edited to loop frames that no
            // longer exist must not make the exporter read past the end.
            let frames = scene.frame_count();
            *scene.looping_mut() = buzz_scene::LoopRegion {
                enabled: true,
                start: region.start,
                end: region.end,
                repeats: region.repeats,
            }
            .clamped(frames);
        }

        if let Some(rig) = &self.lights {
            let lights = scene.lights_mut();
            lights.enabled = rig.enabled;
            lights.base = color_from_hex(&rig.base)?;
            lights.modelling = rig.modelling;
            lights.edges = rig.edges;
            lights.model = rig.model;
            lights.shadows_only = rig.shadows_only;
            lights.painted_colours = rig.painted_colours;
            lights.no_character_shadows = rig.no_character_shadows;

            for dto in &rig.lights {
                // An unknown kind loads as a sky rather than being dropped: a
                // light that vanishes takes the shot's look with it, and a
                // fill light is the one kind that cannot look wrong.
                let kind = match dto.kind.as_str() {
                    "gloom" => buzz_scene::LightKind::Gloom {
                        edge: dto
                            .position
                            .map(|[x, y]| buzz_geom::Point::new(x, y))
                            .unwrap_or_default(),
                        facing: dto.azimuth.unwrap_or(0.0),
                        throw: dto.throw.unwrap_or(900.0),
                        width: dto.width.unwrap_or(2400.0),
                    },
                    "sun" => buzz_scene::LightKind::Sun {
                        azimuth: dto.azimuth.unwrap_or(0.0),
                        elevation: dto.elevation.unwrap_or(0.8),
                    },
                    "lamp" => buzz_scene::LightKind::Lamp {
                        position: dto
                            .position
                            .map(|[x, y]| buzz_geom::Point::new(x, y))
                            .unwrap_or_default(),
                        height: dto.height.unwrap_or(160.0),
                        radius: dto.radius.unwrap_or(320.0),
                    },
                    _ => buzz_scene::LightKind::Sky {
                        horizon: dto
                            .horizon
                            .as_deref()
                            .map(color_from_hex)
                            .transpose()?
                            .unwrap_or(Color::from_rgb8(0x9A, 0x8C, 0x78)),
                    },
                };

                lights.lights.push(buzz_scene::Light {
                    id: buzz_scene::LightId(dto.id),
                    name: dto.name.clone(),
                    kind,
                    color: color_from_hex(&dto.color)?,
                    intensity: dto.intensity,
                    enabled: dto.enabled,
                    shadows: dto.shadows,
                    fall: dto.fall,
                    shadow_strength: dto.shadow_strength,
                    shadow_length: dto.shadow_length,
                    shadow_adjustment: dto.shadow_adjustment,
                    standing_height: dto.standing_height,
                    softness: dto.softness,
                    glow: dto.glow,
                    flicker: dto.flicker,
                    rim: dto.rim,
                    glint: dto.glint,
                    storm: dto.storm,
                    above: dto.above,
                    locked: dto.locked,
                    track: dto
                        .track
                        .as_ref()
                        .map(LightTrackDto::to_track)
                        .transpose()?,
                });
            }
        }

        if let Some(shadows) = &self.shadow_layer {
            *scene.shadow_layer_mut() = shadows.to_layer()?;
        }

        // Raise the allocator past everything the file already uses, so a new
        // object cannot collide with a loaded one.
        scene.reserve_ids_above(self.max_id);
        Ok(scene)
    }
}

impl ObjectDto {
    fn from_object(object: &Object, max_id: &mut u64, pool: &mut PartPool) -> Self {
        *max_id = (*max_id).max(object.id.0);
        let kind = match &object.kind {
            ObjectKind::Shape(s) => ObjectKindDto::Shape {
                path: s.path.to_svg(),
                fill: s.fill.as_ref().map(fill_to_dto),
                stroke: s.stroke.as_ref().map(stroke_to_dto),
                blend: s.blend,
            },
            ObjectKind::Group(children) => ObjectKindDto::Group {
                children: children
                    .iter()
                    .map(|c| Self::from_object(c, max_id, pool))
                    .collect(),
            },
            ObjectKind::Instance(i) => ObjectKindDto::Instance {
                symbol: i.symbol.0,
                first_frame: i.first_frame,
                loop_mode: i.loop_mode,
                sync_to_root: i.sync_to_root,
                placed_as: i.placed_as,
                last_frame: i.last_frame,
                // The identity is the common case; leaving it out keeps a
                // document full of plain instances readable.
                color: (!i.color.is_identity()).then_some(ColorTransformDto {
                    multiply: i.color.multiply,
                    add: i.color.add,
                }),
            },
            ObjectKind::Armature(rig) => ObjectKindDto::Armature {
                root: [rig.armature.root.x, rig.armature.root.y],
                bones: rig
                    .armature
                    .bones
                    .iter()
                    .map(|b| BoneDto {
                        name: b.name.clone(),
                        parent: b.parent,
                        length: b.length,
                        rest_angle: b.rest_angle,
                        angle: b.angle,
                        limits: b.limits.map(|l| [l.min, l.max]),
                        pinned: b.pinned,
                        offset: [b.offset.x, b.offset.y],
                    })
                    .collect(),
                parts: Vec::new(),
                part_refs: rig
                    .parts
                    .iter()
                    .map(|part| pool.slot_for(part, max_id))
                    .collect(),
                poses: rig
                    .poses
                    .iter()
                    .map(|p| NamedPoseDto {
                        name: p.name.clone(),
                        angles: p.angles.clone(),
                    })
                    .collect(),
                pattern: rig.pattern.clone(),
            },
            ObjectKind::Warp(warp) => ObjectKindDto::Warp {
                path: warp.shape.path.to_svg(),
                fill: warp.shape.fill.as_ref().map(fill_to_dto),
                stroke: warp.shape.stroke.as_ref().map(stroke_to_dto),
                blend: warp.shape.blend,
                handles: warp
                    .handles
                    .iter()
                    .map(|h| HandleDto {
                        rest: [h.rest.x, h.rest.y],
                        current: [h.current.x, h.current.y],
                    })
                    .collect(),
                rigidity: warp.rigidity,
            },
        };

        Self {
            id: object.id.0,
            name: object.name.clone(),
            transform: object.transform.as_coeffs(),
            visible: object.visible,
            locked: object.locked,
            filters: object.filters.iter().map(FilterDto::from_filter).collect(),
            blend: if is_normal_object_blend(&object.blend) {
                String::new()
            } else {
                blend_name(object.blend).to_string()
            },
            // Omitted entirely when the object is flat, so a document that
            // does not use 3D is not a byte larger than it was.
            spatial: (!object.spatial.is_flat()).then_some(SpatialDto {
                rotation_x: object.spatial.rotation_x,
                rotation_y: object.spatial.rotation_y,
                rotation_z: object.spatial.rotation_z,
                z: object.spatial.z,
            }),
            // Likewise omitted when it is the centre, which is every object
            // nobody has moved a transformation point on.
            pivot: object.pivot.map(|p| [p.x, p.y]),
            modifiers: object
                .modifiers
                .iter()
                .map(ModifierDto::from_modifier)
                .collect(),
            text: object.text.as_ref().map(|t| TextDataDto {
                content: t.content.clone(),
                size: t.size,
                font: t.font.clone(),
                bold: t.style.bold,
                italic: t.style.italic,
                // Left is what text has always been, so it is written as
                // nothing: a document that does not align stays byte-identical.
                align: (t.align != buzz_scene::TextAlign::Left)
                    .then(|| align_name(t.align).to_string()),
                runs: t
                    .runs
                    .iter()
                    .map(|r| TextRunDto {
                        start: r.start,
                        end: r.end,
                        bold: r.bold,
                        italic: r.italic,
                        size: r.size,
                        color: r.color.map(color_to_hex),
                        font: r.font.clone(),
                    })
                    .collect(),
            }),
            // **A plain back view still writes as `reverse`.** That is what a
            // turnaround of one drawing at a hundred and eighty degrees has
            // always been, and writing it any other way would change every
            // document that has one for no gain. Anything richer — a profile, a
            // three-quarter — goes in `views`.
            reverse: plain_back(&object.turnaround).map(|r| Box::new(Self::from_object(r, max_id, pool))),
            views: extra_views(&object.turnaround)
                .map(|v| TurnaroundViewDto {
                    angle: v.angle,
                    drawing: Box::new(Self::from_object(&v.drawing, max_id, pool)),
                })
                .collect(),
            drawing_object: object.drawing_object,
            // Only a spine that still describes the artwork is worth keeping.
            brush: object.brush_spine().map(BrushSpineDto::from_spine),
            kind,
        }
    }

    fn to_object(
        &self,
        images: &buzz_scene::ImageLibrary,
        pool: &[buzz_scene::RigPart],
    ) -> Result<Object, SerialError> {
        let kind = match &self.kind {
            ObjectKindDto::Shape {
                path,
                fill,
                stroke,
                blend,
            } => {
                let parsed =
                    BezPath::from_svg(path).map_err(|e| SerialError::BadPath(e.to_string()))?;
                ObjectKind::Shape(ShapeData {
                    path: parsed,
                    fill: fill
                        .as_ref()
                        .map(|f| fill_from_dto(f, images))
                        .transpose()?,
                    stroke: stroke
                        .as_ref()
                        .map(|s| stroke_from_dto(s, images))
                        .transpose()?,
                    blend: *blend,
                })
            }
            ObjectKindDto::Group { children } => ObjectKind::Group(
                children
                    .iter()
                    .map(|c| c.to_object(images, pool).map(Arc::new))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            ObjectKindDto::Instance {
                symbol,
                first_frame,
                loop_mode,
                color,
                sync_to_root,
                placed_as,
                last_frame,
            } => ObjectKind::Instance(SymbolInstance {
                symbol: SymbolId(*symbol),
                first_frame: *first_frame,
                loop_mode: *loop_mode,
                sync_to_root: *sync_to_root,
                placed_as: *placed_as,
                last_frame: *last_frame,
                color: color.map_or_else(ColorTransform::default, |c| ColorTransform {
                    multiply: c.multiply,
                    add: c.add,
                }),
            }),
            ObjectKindDto::Armature {
                root,
                bones,
                parts,
                part_refs,
                poses,
                pattern,
            } => {
                let mut armature = buzz_rig::Armature::new(buzz_geom::Point::new(root[0], root[1]));
                for dto in bones {
                    // Through `push`, which refuses a parent that comes later:
                    // a hand-edited or corrupted file must not be able to
                    // describe a cycle the solver would walk forever.
                    armature.push(buzz_rig::Bone {
                        name: dto.name.clone(),
                        parent: dto.parent,
                        length: dto.length,
                        rest_angle: dto.rest_angle,
                        angle: dto.angle,
                        limits: dto
                            .limits
                            .map(|[min, max]| buzz_rig::JointLimits::new(min, max)),
                        pinned: dto.pinned,
                        offset: buzz_geom::Vec2::new(dto.offset[0], dto.offset[1]),
                    });
                }

                let mut rig = buzz_scene::ArmatureData::new(armature);
                // Parts written out in full (every file before version 46),
                // then parts named by slot (version 46 on). A file written by
                // this build has only the second kind.
                for part in parts {
                    rig.parts.push(part.to_part(images, pool)?);
                }
                for slot in part_refs {
                    let part = pool.get(*slot as usize).ok_or_else(|| {
                        SerialError::Unsupported(format!(
                            "a rig names part {slot}, but the document table holds only {}",
                            pool.len()
                        ))
                    })?;
                    rig.parts.push(part.clone());
                }
                rig.poses = poses
                    .iter()
                    .map(|p| buzz_scene::NamedPose {
                        name: p.name.clone(),
                        angles: p.angles.clone(),
                    })
                    .collect();
                rig.pattern = pattern.clone();
                ObjectKind::Armature(rig)
            }
            ObjectKindDto::Warp {
                path,
                fill,
                stroke,
                blend,
                handles,
                rigidity,
            } => {
                let parsed =
                    BezPath::from_svg(path).map_err(|e| SerialError::BadPath(e.to_string()))?;
                let shape = ShapeData {
                    path: parsed,
                    fill: fill
                        .as_ref()
                        .map(|f| fill_from_dto(f, images))
                        .transpose()?,
                    stroke: stroke
                        .as_ref()
                        .map(|s| stroke_from_dto(s, images))
                        .transpose()?,
                    blend: *blend,
                };
                let mut warp = buzz_scene::WarpData::new(shape);
                warp.rigidity = *rigidity;
                warp.handles = handles
                    .iter()
                    .map(|h| buzz_rig::WarpHandle {
                        rest: buzz_geom::Point::new(h.rest[0], h.rest[1]),
                        current: buzz_geom::Point::new(h.current[0], h.current[1]),
                    })
                    .collect();
                ObjectKind::Warp(warp)
            }
        };

        let mut filters = Vec::with_capacity(self.filters.len());
        for filter in &self.filters {
            filters.push(filter.to_filter()?);
        }
        let brush = match (&self.brush, &kind) {
            (Some(b), ObjectKind::Shape(s)) => Some(std::sync::Arc::new(b.to_spine(&s.path))),
            _ => None,
        };

        Ok(Object {
            id: ObjectId(self.id),
            name: self.name.clone(),
            transform: Affine::new(self.transform),
            kind,
            locked: self.locked,
            visible: self.visible,
            filters,
            blend: blend_from(&self.blend),
            spatial: self
                .spatial
                .map(|s| buzz_scene::Spatial {
                    rotation_x: sane_angle(s.rotation_x),
                    rotation_y: sane_angle(s.rotation_y),
                    rotation_z: sane_angle(s.rotation_z),
                    z: if s.z.is_finite() { s.z } else { 0.0 },
                })
                .unwrap_or_default(),
            // A point that is not a number would put the artwork nowhere the
            // moment it was rotated; treat it as "not set" and use the centre.
            pivot: self
                .pivot
                .filter(|p| p[0].is_finite() && p[1].is_finite())
                .map(|p| buzz_geom::Point::new(p[0], p[1])),
            modifiers: self
                .modifiers
                .iter()
                .filter_map(ModifierDto::to_modifier)
                .collect(),
            text: self
                .text
                .as_ref()
                .map(|t| -> Result<buzz_scene::TextData, SerialError> {
                    Ok(buzz_scene::TextData {
                        content: t.content.clone(),
                        size: t.size,
                        font: t.font.clone(),
                        style: buzz_scene::FontStyle::new(t.bold, t.italic),
                        align: t.align.as_deref().map(align_from_name).unwrap_or_default(),
                        runs: t
                            .runs
                            .iter()
                            .map(|r| -> Result<buzz_scene::TextRun, SerialError> {
                                Ok(buzz_scene::TextRun {
                                    start: r.start,
                                    end: r.end,
                                    bold: r.bold,
                                    italic: r.italic,
                                    size: r.size,
                                    color: r
                                        .color
                                        .as_deref()
                                        .map(color_from_hex)
                                        .transpose()?,
                                    font: r.font.clone(),
                                })
                            })
                            .collect::<Result<Vec<_>, _>>()?,
                    })
                })
                .transpose()?,
            turnaround: {
                let mut turnaround = buzz_scene::Turnaround::default();
                // The old single back view is a view at a hundred and eighty
                // degrees, which is exactly what it always meant.
                if let Some(back) = &self.reverse {
                    turnaround.set(
                        std::f64::consts::PI,
                        std::sync::Arc::new(back.to_object(images, pool)?),
                    );
                }
                for view in &self.views {
                    turnaround.set(
                        view.angle,
                        std::sync::Arc::new(view.drawing.to_object(images, pool)?),
                    );
                }
                turnaround
            },
            drawing_object: self.drawing_object,
            brush,
        })
    }
}

/// The turnaround's back view, when that is the *whole* turnaround.
///
/// A document whose character has only a back is written exactly as it was
/// before there were other angles, so this asks for both conditions at once.
fn plain_back(turnaround: &buzz_scene::Turnaround) -> Option<&std::sync::Arc<buzz_scene::Object>> {
    (turnaround.views().len() == 1)
        .then(|| turnaround.back())
        .flatten()
}

/// Every view that is not that plain back — what `views` carries.
fn extra_views(
    turnaround: &buzz_scene::Turnaround,
) -> impl Iterator<Item = &buzz_scene::TurnaroundView> {
    let plain = plain_back(turnaround).is_some();
    turnaround.views().iter().filter(move |_| !plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A camera key's tween flag survives a save; a key from an older file,
    /// with no flag, reads as tweened (user 2026-12-21).
    #[test]
    fn a_camera_keys_tween_flag_is_saved_and_old_keys_read_tweened() {
        let held = buzz_scene::CameraKey::new(4, buzz_geom::Point::new(1.0, 2.0));
        let moved = buzz_scene::CameraKey { tween: true, ..held };
        for key in [held, moved] {
            let json = serde_json::to_string(&camera_key_to_dto(&key)).unwrap();
            let back = camera_key_from_dto(&serde_json::from_str(&json).unwrap());
            assert_eq!(back, key);
        }
        let old: CameraKeyDto = serde_json::from_str(r#"{"frame":0,"x":1.0,"y":2.0,"zoom":1.0,"rotation":0.0}"#).unwrap();
        assert!(camera_key_from_dto(&old).tween);
    }
    use buzz_geom::{Point, Shape as _};
    use buzz_scene::Tween;
    use kurbo::{Circle, Rect};

    fn sample_scene() -> Scene {
        let mut scene = Scene::empty();
        let base = scene.add_layer("Background", LayerKind::Normal);
        let art = scene.add_layer("Artwork", LayerKind::Normal);

        scene.add_shape(
            base,
            ShapeData::filled(
                Rect::new(0.0, 0.0, 550.0, 400.0).to_path(1e-9),
                Color::from_rgb8(0x22, 0x44, 0x88),
            ),
        );
        scene.add_shape(
            art,
            ShapeData::stroked(
                // A realistic authoring tolerance. kurbo grows a circle's
                // segment count from `radius / tolerance`, so a stress value
                // like 1e-9 would yield ~60 cubics where a drawing tool
                // produces 4.
                Circle::new(Point::new(100.0, 100.0), 40.0).to_path(0.05),
                Color::from_rgb8(0xFF, 0x00, 0x66),
                2.5,
            ),
        );
        scene.update_layer(art, |l| {
            l.locked = true;
            l.outline = true;
            l.alpha = 0.4;
            l.height = LayerHeight::Double;
        });
        scene
    }

    #[test]
    fn colours_round_trip_through_hex() {
        for c in [
            Color::WHITE,
            Color::BLACK,
            Color::from_rgb8(0x12, 0x34, 0x56),
            Color::from_rgba8(0xAB, 0xCD, 0xEF, 0x80),
        ] {
            let hex = color_to_hex(c);
            let back = color_from_hex(&hex).unwrap();
            assert_eq!(
                c.to_rgba8().to_u8_array(),
                back.to_rgba8().to_u8_array(),
                "colour changed through {hex}"
            );
        }
    }

    #[test]
    fn opaque_colours_are_written_without_an_alpha_byte() {
        assert_eq!(color_to_hex(Color::from_rgb8(0x12, 0x34, 0x56)), "#123456");
        assert_eq!(
            color_to_hex(Color::from_rgba8(0x12, 0x34, 0x56, 0x7F)),
            "#1234567F"
        );
    }

    #[test]
    fn malformed_colours_are_rejected_clearly() {
        for bad in ["", "#12", "#12345", "nonsense", "#GGGGGG"] {
            assert!(
                color_from_hex(bad).is_err(),
                "{bad:?} should not have parsed"
            );
        }
        // Both with and without the hash are accepted.
        assert!(color_from_hex("123456").is_ok());
    }

    /// Paths must survive the round trip *exactly*, including the extreme
    /// coordinates the unbounded-zoom design produces.
    #[test]
    fn path_round_trip_is_lossless_even_at_extreme_scales() {
        let mut path = BezPath::new();
        path.move_to(Point::new(1234.5678901234567, -987.6543210987654));
        path.line_to(Point::new(1e-9, 1e9));
        path.curve_to(
            Point::new(0.1, 0.2),
            Point::new(1e-12, 3.0),
            Point::new(1e6 + 1e-7, 2.5),
        );
        path.quad_to(Point::new(5.5, 6.5), Point::new(7.25, 8.125));
        path.close_path();

        let svg = path.to_svg();
        let back = BezPath::from_svg(&svg).expect("our own output must parse");

        assert_eq!(
            path.elements(),
            back.elements(),
            "path changed through SVG round trip:\n{svg}"
        );
    }

    #[test]
    fn a_scene_survives_a_full_round_trip() {
        let scene = sample_scene();
        let dto = DocumentDto::from_scene(&scene);
        let back = dto.to_scene().unwrap();

        assert_eq!(back.stage().size, scene.stage().size);
        assert_eq!(back.stage().frame_rate, scene.stage().frame_rate);
        assert_eq!(back.layers().len(), scene.layers().len());
        assert_eq!(back.shape_count(), scene.shape_count());

        for (a, b) in scene.layers().iter().zip(back.layers().iter()) {
            assert_eq!(a.id, b.id, "layer ids must be preserved");
            assert_eq!(a.name, b.name);
            assert_eq!(a.kind, b.kind);
            assert_eq!(a.locked, b.locked);
            assert_eq!(a.outline, b.outline);
            assert_eq!(a.alpha, b.alpha);
            assert_eq!(a.height, b.height);
            assert_eq!(a.objects_at(0).len(), b.objects_at(0).len());
        }
    }

    /// **The Shadow layer survives save and load** (version 54), and a
    /// document that never added one writes nothing for it.
    #[test]
    fn the_shadow_layer_round_trips() {
        let plain = Scene::empty();
        let plain_json = serde_json::to_string(&DocumentDto::from_scene(&plain)).unwrap();
        assert!(!plain_json.contains("shadow_layer"), "{plain_json}");

        let mut scene = Scene::empty();
        let shadow = buzz_scene::ObjectShadow {
            angle: 120.0,
            length: 0.8,
            offset: buzz_geom::Vec2::new(4.0, -2.0),
            skew: 12.0,
            softness: 6.0,
            darkness: 0.6,
            color: Color::from_rgb8(0x20, 0x10, 0x40),
            ..Default::default()
        };
        {
            let layer = scene.shadow_layer_mut();
            layer.enabled = true;
            layer.set_shadow(0, buzz_scene::ObjectId(42), shadow, true);
            layer.set_shadow(12, buzz_scene::ObjectId(42), buzz_scene::ObjectShadow { on: false, ..shadow }, true);
            layer.locked = true;
        }
        let json = serde_json::to_string(&DocumentDto::from_scene(&scene)).unwrap();
        assert!(!json.contains("casters"), "the usual setting is not written");
        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        assert_eq!(back.shadow_layer(), scene.shadow_layer());
        scene.shadow_layer_mut().casters = buzz_scene::ShadowCasters::Everything;
        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        assert_eq!(back.shadow_layer().casters, buzz_scene::ShadowCasters::Everything);
    }

    /// Caps, corners and dash lengths come back; a plain line writes none.
    #[test]
    fn a_strokes_ends_round_trip_and_a_plain_line_writes_nothing() {
        use buzz_scene::{StrokeCap, StrokeEnds, StrokeJoin};
        let mut scene = Scene::empty();
        let layer = scene.add_layer("Art", LayerKind::Normal);
        let mut shape = ShapeData::stroked(Rect::new(0.0, 0.0, 50.0, 50.0).to_path(1e-9), Color::BLACK, 3.0);
        scene.add_shape(layer, shape.clone());
        assert!(!serde_json::to_string(&DocumentDto::from_scene(&scene)).unwrap().contains("\"ends\""));
        let ends = StrokeEnds { cap: StrokeCap::None, join: StrokeJoin::Miter, miter: 7.5, dash: [12.0, 8.0] };
        shape.stroke.as_mut().unwrap().ends = ends;
        scene.add_shape(layer, shape);
        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        let found: Vec<StrokeEnds> = back
            .layers()
            .iter()
            .flat_map(|l| l.objects_at(0))
            .filter_map(|o| match &o.kind {
                buzz_scene::ObjectKind::Shape(s) => s.stroke.as_ref().map(|s| s.ends),
                _ => None,
            })
            .collect();
        assert_eq!(found, [StrokeEnds::default(), ends]);
    }

    /// A Solid stroke writes no `dash` key at all — old files stay
    /// byte-identical — and Dashed/Dotted round-trip to the same kind.
    #[test]
    fn a_strokes_dash_round_trips_and_solid_writes_nothing() {
        let solid_scene = sample_scene();
        let solid_json = serde_json::to_string(&DocumentDto::from_scene(&solid_scene)).unwrap();
        assert!(!solid_json.contains("\"dash\""), "{solid_json}");
        let back = DocumentDto::from_scene(&solid_scene).to_scene().unwrap();
        let back_stroke = back.layers().iter().find_map(|l| {
            l.objects_at(0).iter().find_map(|o| match &o.kind {
                buzz_scene::ObjectKind::Shape(s) => s.stroke.clone(),
                _ => None,
            })
        });
        assert_eq!(back_stroke.unwrap().dash, buzz_scene::StrokeDash::Solid);

        for kind in [buzz_scene::StrokeDash::Dashed, buzz_scene::StrokeDash::Dotted] {
            let mut scene = Scene::empty();
            let layer = scene.add_layer("Art", LayerKind::Normal);
            let mut shape = ShapeData::stroked(
                Rect::new(0.0, 0.0, 50.0, 50.0).to_path(1e-9),
                Color::BLACK,
                3.0,
            );
            shape.stroke.as_mut().unwrap().dash = kind;
            scene.add_shape(layer, shape);

            let json = serde_json::to_string(&DocumentDto::from_scene(&scene)).unwrap();
            assert!(json.contains("\"dash\""), "{kind:?} should write a dash key: {json}");

            let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
            let back_layer = back.layers().iter().find(|l| l.name == "Art").unwrap();
            let buzz_scene::ObjectKind::Shape(shape) = &back_layer.objects_at(0)[0].kind else {
                panic!("expected a shape");
            };
            assert_eq!(shape.stroke.as_ref().unwrap().dash, kind);
        }
    }

    #[test]
    fn a_layers_highlight_round_trips() {
        let mut plain_scene = Scene::empty();
        plain_scene.add_layer("Plain", LayerKind::Normal);
        let plain_json = serde_json::to_string(&DocumentDto::from_scene(&plain_scene)).unwrap();
        assert!(
            !plain_json.contains("highlight"),
            "a layer with no highlight must not gain a new field: {plain_json}"
        );

        let mut scene = Scene::empty();
        let marked = scene.add_layer("Marked", LayerKind::Normal);
        scene.update_layer(marked, |l| {
            l.highlight = Some(Color::from_rgb8(0xFF, 0xCC, 0x00));
        });

        let dto = DocumentDto::from_scene(&scene);
        let back = dto.to_scene().unwrap();
        let marked_back = back.layers().iter().find(|l| l.id == marked).unwrap();
        assert_eq!(
            marked_back.highlight,
            Some(Color::from_rgb8(0xFF, 0xCC, 0x00))
        );

        // A layer that clears its highlight again must not write the field
        // either — "Remove Highlight" is really back to `None`.
        scene.update_layer(marked, |l| l.highlight = None);
        let cleared_json = serde_json::to_string(&DocumentDto::from_scene(&scene)).unwrap();
        assert!(!cleared_json.contains("highlight"));
    }

    /// A keyframe's alpha survives save and load, and a solid keyframe does
    /// not gain a new field in the file.
    #[test]
    fn a_keyframes_alpha_round_trips() {
        let mut scene = Scene::empty();
        let layer = scene.add_layer("Fog", LayerKind::Normal);
        scene.update_layer(layer, |l| {
            l.frames.insert_frame(19);
        });
        let plain = DocumentDto::from_scene(&scene);
        for key in plain.layers.iter().flat_map(|l| l.keyframes.iter()) {
            let json = serde_json::to_string(key).unwrap();
            assert!(!json.contains("color"), "a plain keyframe writes no colour effect: {json}");
            assert!(!json.contains("alpha"), "nor the old alpha: {json}");
        }

        assert!(scene.set_keyframe_alpha(layer, 10, 10, 0.3, true));
        assert!(scene.set_keyframe_color(
            layer,
            15,
            15,
            buzz_scene::ColorTransform::brightness(-0.5),
            true
        ));
        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        let frames = &back.layers().get(layer).unwrap().frames;
        assert!((frames.alpha_at(12) - 0.3).abs() < 1e-6);
        assert!((frames.alpha_at(5) - 1.0).abs() < 1e-6);
        assert_eq!(frames.color_at(16), buzz_scene::ColorTransform::brightness(-0.5));
    }

    /// **A2's stamp survives save and load** (KEEP_EDITS_AND_ACTING_PLAN A1,
    /// `wrote` added by R4), and a document with no stamped keyframe at all —
    /// every document saved before this existed — writes nothing new for it.
    #[test]
    fn a_keyframes_stamp_round_trips() {
        let mut scene = Scene::empty();
        let layer = scene.add_layer("Arm", LayerKind::Normal);
        scene.update_layer(layer, |l| {
            l.frames.insert_frame(19);
            l.frames.insert_keyframe(10);
        });
        let plain = DocumentDto::from_scene(&scene);
        for key in plain.layers.iter().flat_map(|l| l.keyframes.iter()) {
            let json = serde_json::to_string(key).unwrap();
            assert!(!json.contains("stamp"), "a plain keyframe writes no stamp: {json}");
        }

        let stamp = buzz_scene::GeneratedStamp {
            hash: 0xABCD_1234,
            placed: Some([1.0, 0.0, 0.0, 1.0, 5.0, -2.0]),
            wrote: Some([1.0, 0.0, 0.0, 1.0, 3.0, -1.0]),
        };
        scene.update_layer(layer, |l| {
            let k = l.frames.keyframes_mut().iter_mut().find(|k| k.start == 10).unwrap();
            k.generated = true;
            k.stamp = Some(stamp);
        });
        let dto = DocumentDto::from_scene(&scene);
        let json = serde_json::to_string(&dto).unwrap();
        assert!(json.contains("\"stamp\""), "a stamped keyframe writes one: {json}");
        assert!(json.contains("\"wrote\""), "and its wrote field: {json}");
        let back = dto.to_scene().unwrap();
        let back_key = back.layers().get(layer).unwrap().frames.keyframe_at(10).unwrap();
        assert!(back_key.generated);
        assert_eq!(back_key.stamp, Some(stamp));

        // No `wrote` at all (A1-era stamp, or a non-root/body key) saves
        // without it, same as `placed` already did.
        let no_wrote = buzz_scene::GeneratedStamp { wrote: None, ..stamp };
        scene.update_layer(layer, |l| {
            let k = l.frames.keyframes_mut().iter_mut().find(|k| k.start == 10).unwrap();
            k.stamp = Some(no_wrote);
        });
        let dto = DocumentDto::from_scene(&scene);
        let json = serde_json::to_string(&dto).unwrap();
        assert!(!json.contains("\"wrote\""), "no wrote field when there is none: {json}");
        let back = dto.to_scene().unwrap();
        let back_key = back.layers().get(layer).unwrap().frames.keyframe_at(10).unwrap();
        assert_eq!(back_key.stamp, Some(no_wrote));
    }

    /// A keyframe written by the alpha-only build of the same day opens with
    /// that alpha as its colour effect.
    #[test]
    fn an_alpha_only_keyframe_opens_as_a_colour_effect() {
        let dto: KeyframeDto = serde_json::from_str(r#"{"start":0,"alpha":0.25}"#).unwrap();
        assert!(dto.color.is_none());
        assert!((dto.alpha - 0.25).abs() < 1e-6);
        let plain: KeyframeDto = serde_json::from_str(r#"{"start":0}"#).unwrap();
        assert!((plain.alpha - 1.0).abs() < 1e-6, "an older keyframe is solid");
    }

    /// A symbol's set survives save and load, and a symbol with no set does
    /// not gain a new field in the file.
    #[test]
    fn a_symbol_set_round_trips() {
        let mut scene = Scene::empty();
        let idle = scene.add_symbol("idle", buzz_scene::SymbolKind::Graphic, None);
        let wave = scene.add_symbol("wave", buzz_scene::SymbolKind::Graphic, None);
        let sit = scene.add_symbol("sit", buzz_scene::SymbolKind::Graphic, None);
        let plain_json = serde_json::to_string(&DocumentDto::from_scene(&scene)).unwrap();
        assert!(
            !plain_json.contains("\"set\""),
            "a symbol with no set must not gain a new field: {plain_json}"
        );

        assert!(scene.library_mut().include_in_set(idle, wave));
        assert!(scene.library_mut().include_in_set(idle, sit));
        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        assert_eq!(back.library().get(idle).unwrap().set, vec![wave, sit]);
        assert_eq!(back.library().symbol_set(sit), vec![idle, wave, sit]);
    }

    /// **A pose's memory round-trips**: the first drawing kept and the
    /// earlier versions, in order, each with the place its part had; a symbol
    /// never saved over writes neither key.
    #[test]
    fn a_characters_moods_and_traits_round_trip() {
        let mut scene = Scene::empty();
        let folder = scene.add_layer("Raju", buzz_scene::LayerKind::Folder);
        scene.update_layer(folder, |l| {
            l.moods = vec![buzz_scene::mood::MoodSpan { from: 10, to: 40, mood: "Sad".into(), base_mouth: vec![(10, 0), (14, 3)] }];
            l.traits = Some(buzz_scene::mood::CharacterTraits { mouth_size: 1.3, droopy_lids: true, ..Default::default() });
        });
        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        let layer = back.layers().get(folder).unwrap();
        assert_eq!(layer.moods, scene.layers().get(folder).unwrap().moods);
        assert_eq!(layer.traits, scene.layers().get(folder).unwrap().traits);
    }

    /// Acting is kept with its character, and a document without any says nothing about it.
    #[test]
    fn a_characters_acting_round_trips_and_is_silent_when_absent() {
        let mut scene = Scene::empty();
        let folder = scene.add_layer("Raju", buzz_scene::LayerKind::Folder);
        let plain = serde_json::to_string(&DocumentDto::from_scene(&scene)).unwrap();
        assert!(!plain.contains("acting"), "{plain}");
        scene.update_layer(folder, |l| l.acting = Some("{\"track\":{}}".into()));
        let text = serde_json::to_string(&DocumentDto::from_scene(&scene)).unwrap();
        let back: DocumentDto = serde_json::from_str(&text).unwrap();
        assert_eq!(back.to_scene().unwrap().layers().get(folder).unwrap().acting.as_deref(), Some("{\"track\":{}}"));
    }

    #[test]
    fn a_poses_memory_round_trips() {
        use buzz_geom::Shape as _;
        let mut scene = Scene::empty();
        let pose = scene.add_symbol("Raju Side", buzz_scene::SymbolKind::Graphic, None);
        let plain_json = serde_json::to_string(&DocumentDto::from_scene(&scene)).unwrap();
        assert!(!plain_json.contains("pose_default") && !plain_json.contains("pose_history"), "{plain_json}");
        let layer = scene.library().get(pose).unwrap().layers.iter().next().unwrap().id;
        let at = |x: f64| {
            let mut layers = scene.library().get(pose).unwrap().layers.clone();
            layers.update(layer, |l| {
                let part = buzz_scene::Object::shape(buzz_scene::ObjectId(700), buzz_scene::ShapeData::filled(buzz_geom::Rect::new(0.0, 0.0, 4.0, 4.0).to_path(1e-9), peniko::Color::WHITE));
                l.frames.set_objects(0, vec![std::sync::Arc::new(part.with_transform(buzz_geom::Affine::translate((x, 0.0))))]);
            });
            layers
        };
        let (first, earlier, later) = (at(1.0), at(2.0), at(3.0));
        scene.library_mut().update(pose, |s| {
            s.pose_default = Some(first);
            s.pose_history = vec![later, earlier];
        });
        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        let symbol = back.library().get(pose).unwrap();
        let x = |layers: &buzz_scene::LayerStack| layers.iter().next().unwrap().frames.objects_at(0)[0].transform.translation().x;
        assert_eq!(x(symbol.pose_default.as_ref().expect("the first drawing")), 1.0);
        assert_eq!(symbol.pose_history.iter().map(x).collect::<Vec<_>>(), vec![3.0, 2.0]);
    }

    /// A symbol written before sets existed — no `set` key at all — loads
    /// with an empty set.
    #[test]
    fn a_symbol_from_an_older_file_loads_with_no_set() {
        let dto: SymbolDto = serde_json::from_str(r#"{"id":5,"name":"old"}"#).unwrap();
        let symbol = dto.to_symbol(&buzz_scene::ImageLibrary::default(), &[]).unwrap();
        assert!(symbol.set.is_empty());
    }

    /// I2: a folder's collapsed state round-trips, and an older document with
    /// no `collapsed` key at all — every file saved before this — loads
    /// expanded rather than losing the layer or misreading its absence as
    /// collapsed.
    #[test]
    fn a_folders_collapsed_state_round_trips() {
        let mut scene = Scene::empty();
        let folder = scene.add_layer("Folder", LayerKind::Folder);
        scene.update_layer(folder, |l| l.collapsed = true);

        let dto = DocumentDto::from_scene(&scene);
        let back = dto.to_scene().unwrap();
        let back_layer = back.layers().iter().find(|l| l.id == folder).unwrap();
        assert!(
            back_layer.collapsed,
            "a collapsed folder must stay collapsed across save/load"
        );

        let mut json = serde_json::to_value(&dto).unwrap();
        let layers = json["layers"].as_array_mut().expect("a layers array");
        for layer in layers.iter_mut() {
            layer.as_object_mut().unwrap().remove("collapsed");
        }
        let old: DocumentDto = serde_json::from_value(json).unwrap();
        let old_scene = old.to_scene().unwrap();
        let old_layer = old_scene.layers().iter().find(|l| l.id == folder).unwrap();
        assert!(
            !old_layer.collapsed,
            "an old document with no collapsed key must load expanded"
        );
    }

    #[test]
    fn layer_order_is_preserved() {
        let mut scene = Scene::empty();
        for i in 0..5 {
            scene.add_layer(format!("Layer {i}"), LayerKind::Normal);
        }
        let before: Vec<String> = scene.layers().iter().map(|l| l.name.clone()).collect();

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        let after: Vec<String> = back.layers().iter().map(|l| l.name.clone()).collect();

        assert_eq!(before, after, "front-to-back order must survive");
    }

    #[test]
    fn nested_groups_and_transforms_survive() {
        let mut scene = Scene::empty();
        let layer = scene.add_layer("L", LayerKind::Normal);

        let leaf = Arc::new(
            Object::shape(
                ObjectId(90),
                ShapeData::filled(Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9), Color::WHITE),
            )
            .with_transform(Affine::translate((3.0, 4.0))),
        );
        let inner = Arc::new(Object::group(ObjectId(91), vec![leaf]));
        let outer = Object::group(ObjectId(92), vec![inner])
            .with_transform(Affine::scale(2.0))
            .with_name("nest");
        scene.add_object(layer, outer).unwrap();

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        let (_, restored) = back.find_object(ObjectId(92)).unwrap();

        assert_eq!(restored.name.as_deref(), Some("nest"));
        assert_eq!(restored.shape_count(), 1);
        assert_eq!(
            restored.transform.as_coeffs(),
            Affine::scale(2.0).as_coeffs()
        );
        assert_eq!(
            restored.bounds(),
            scene.find_object(ObjectId(92)).unwrap().1.bounds()
        );
    }

    /// Layer parenting is a link between layers, and a link is exactly the
    /// sort of thing a format loses quietly: the file still opens, the artwork
    /// is all there, and the rig no longer moves together.
    #[test]
    fn layer_parenting_survives_a_round_trip() {
        let mut scene = Scene::empty();
        let body = scene.add_layer("Body", LayerKind::Normal);
        let head = scene.add_layer("Head", LayerKind::Normal);
        let hat = scene.add_layer("Hat", LayerKind::Normal);
        scene.update_layer(head, |l| {
            l.follows = Some(body);
            // And to one *bone* of it, which is what parenting a face to a head
            // means and is its own thing to lose.
            l.follows_bone = Some(2);
        });
        scene.update_layer(hat, |l| l.follows = Some(head));

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        assert_eq!(back.layers().get(head).unwrap().follows, Some(body));
        assert_eq!(back.layers().get(head).unwrap().follows_bone, Some(2));
        assert_eq!(back.layers().get(hat).unwrap().follows, Some(head));
        assert_eq!(
            back.layers().get(hat).unwrap().follows_bone,
            None,
            "a plain link must not gain a bone on the way through"
        );
        assert_eq!(
            back.layers().get(body).unwrap().follows,
            None,
            "the layer at the top of the chain follows nothing"
        );
    }

    /// The transformation point is part of the artwork's description: a hinge
    /// that moved back to the middle when the file was reopened would silently
    /// change every rotation after it.
    #[test]
    fn a_transformation_point_survives_a_round_trip() {
        let mut scene = Scene::empty();
        let layer = scene.add_layer("Art", LayerKind::Normal);
        let id = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 80.0, 20.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a shape");
        scene.set_pivot_at(0, id, buzz_geom::Point::new(0.0, 10.0));

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        let (_, object) = back.find_object(id).expect("the object");
        assert_eq!(object.pivot, Some(buzz_geom::Point::new(0.0, 10.0)));
    }

    /// Live modifiers — a wiggle and a spring, with all their parameters — come
    /// back exactly as they went in.
    #[test]
    fn modifiers_survive_a_round_trip() {
        let mut scene = Scene::empty();
        let layer = scene.add_layer("Art", LayerKind::Normal);
        let id = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a shape");
        scene.update_object_across(0, u32::MAX, id, |o| {
            o.modifiers.push(buzz_scene::Modifier::Wiggle {
                amplitude: 7.5,
                frequency: 2.0,
            });
            o.modifiers.push(buzz_scene::Modifier::Spring {
                root: 3,
                stiffness: 90.0,
                damping: 8.0,
                coupling: 0.02,
            });
            o.modifiers
                .push(buzz_scene::Modifier::LookAt { x: 12.5, y: -30.0 });
            o.modifiers
                .push(buzz_scene::Modifier::AutoSquashStretch { amount: 0.015 });
            o.modifiers.push(buzz_scene::Modifier::Breathe {
                rate: 14.0,
                depth: 1.25,
            });
            o.modifiers.push(buzz_scene::Modifier::Blink {
                rate: 12.0,
                duration: 0.16,
            });
            o.modifiers.push(buzz_scene::Modifier::Turn { round: 0.85 });
            o.modifiers.push(buzz_scene::Modifier::Sway {
                amount: 0.3,
                rate: 0.25,
            });
            o.modifiers.push(buzz_scene::Modifier::Drift {
                dx: 12.0,
                dy: -1.5,
                span: 600.0,
                phase: 0.4,
            });
            o.modifiers.push(buzz_scene::Modifier::Bob { amplitude: 18.0, frequency: 1.25 });
            o.modifiers.push(buzz_scene::Modifier::Pendulum {
                period: 2.2,
                damping: 0.2,
                reaction: 0.7,
                initial_angle: 15.0,
                sway: 2.0,
                max_angle: 60.0,
                pivot_dx: 4.0,
                pivot_dy: -6.0,
            });
            o.modifiers.push(buzz_scene::Modifier::Hair {
                side: buzz_scene::PinSide::Right,
                segments: 8,
                stiffness: 90.0,
                damping: 7.0,
                wind: 0.4,
                wind_rate: 0.8,
                lag: 1.5,
            });
        });

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        let (_, object) = back.find_object(id).expect("the object");
        assert_eq!(
            object.modifiers,
            vec![
                buzz_scene::Modifier::Wiggle {
                    amplitude: 7.5,
                    frequency: 2.0
                },
                buzz_scene::Modifier::Spring {
                    root: 3,
                    stiffness: 90.0,
                    damping: 8.0,
                    coupling: 0.02
                },
                buzz_scene::Modifier::LookAt { x: 12.5, y: -30.0 },
                buzz_scene::Modifier::AutoSquashStretch { amount: 0.015 },
                buzz_scene::Modifier::Breathe {
                    rate: 14.0,
                    depth: 1.25
                },
                buzz_scene::Modifier::Blink {
                    rate: 12.0,
                    duration: 0.16
                },
                buzz_scene::Modifier::Turn { round: 0.85 },
                buzz_scene::Modifier::Sway {
                    amount: 0.3,
                    rate: 0.25
                },
                buzz_scene::Modifier::Drift {
                    dx: 12.0,
                    dy: -1.5,
                    span: 600.0,
                    phase: 0.4
                },
                buzz_scene::Modifier::Bob { amplitude: 18.0, frequency: 1.25 },
                buzz_scene::Modifier::Pendulum {
                    period: 2.2,
                    damping: 0.2,
                    reaction: 0.7,
                    initial_angle: 15.0,
                    sway: 2.0,
                    max_angle: 60.0,
                    pivot_dx: 4.0,
                    pivot_dy: -6.0,
                },
                buzz_scene::Modifier::Hair {
                    side: buzz_scene::PinSide::Right,
                    segments: 8,
                    stiffness: 90.0,
                    damping: 7.0,
                    wind: 0.4,
                    wind_rate: 0.8,
                    lag: 1.5,
                },
            ]
        );
    }

    /// A text object's string and size survive a round trip (the outlines are an
    /// ordinary shape path and serialise separately).
    #[test]
    fn text_metadata_survives_a_round_trip() {
        let mut scene = Scene::empty();
        let layer = scene.add_layer("Art", LayerKind::Normal);
        let id = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 40.0, 20.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a shape");
        scene.update_object_across(0, u32::MAX, id, |o| {
            o.text = Some(buzz_scene::TextData::new(
                "Hello",
                36.0,
                Some("Nirmala UI".to_string()),
            ));
        });

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        let (_, object) = back.find_object(id).expect("the object");
        assert_eq!(
            object.text,
            Some(buzz_scene::TextData::new(
                "Hello",
                36.0,
                Some("Nirmala UI".to_string()),
            ))
        );

        // An object without text writes no `text` key.
        let plain = serde_json::to_string(&DocumentDto::from_scene(&Scene::empty())).unwrap();
        assert!(
            !plain.contains("\"text\""),
            "no text object should write the key"
        );
    }

    /// A tiling image fill keeps its `tile` flag through the paint conversion,
    /// and a non-tiling one writes no `tile` key (so old files stay byte-identical
    /// and load as `tile: false`).
    #[test]
    fn image_fill_tile_survives_and_stays_optional() {
        use std::sync::Arc;
        // A library holding one procedural-style asset the fill can resolve to.
        let mut images = buzz_scene::ImageLibrary::default();
        let asset = buzz_scene::ImageAsset::from_pixels(
            buzz_scene::ImageId(7),
            "tex",
            2,
            2,
            Arc::new(vec![0xFFu8; 2 * 2 * 4]),
        );
        let asset = images.insert(asset);

        let tiled = Paint::Image(Box::new(buzz_scene::ImageFill::tiled(asset, 32.0)));
        assert!(
            matches!(&tiled, Paint::Image(i) if i.tile),
            "tiled() sets the flag"
        );

        // to_dto then from_dto (against the library) preserves tile.
        let (_c, _g, dto) = paint_to_dto(&tiled);
        let dto = dto.expect("an image dto");
        assert!(dto.tile, "the dto carries tile");
        let back = paint_from_dto(None, None, Some(&dto), &images).unwrap();
        assert!(matches!(back, Paint::Image(i) if i.tile), "tile came back");

        // A tiling fill writes the key; a non-tiling one omits it.
        assert!(serde_json::to_string(&dto).unwrap().contains("\"tile\""));
        let plain = ImageFillDto {
            image: 7,
            transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            smooth: true,
            tile: false,
        };
        assert!(
            !serde_json::to_string(&plain).unwrap().contains("\"tile\""),
            "a non-tiling fill must not write the key"
        );
        // And a JSON without the key loads as tile: false.
        let loaded: ImageFillDto =
            serde_json::from_str(r#"{"image":7,"transform":[1,0,0,1,0,0]}"#).unwrap();
        assert!(!loaded.tile, "absent tile loads false");
    }

    /// A reverse (back) drawing — a whole nested object — round-trips, and an
    /// object without one writes no `reverse` key.
    #[test]
    fn a_reverse_drawing_survives_a_round_trip() {
        let mut scene = Scene::empty();
        let layer = scene.add_layer("Art", LayerKind::Normal);
        let front = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a front");
        scene.update_object(front, |o| {
            o.turnaround.set(
                std::f64::consts::PI,
                std::sync::Arc::new(buzz_scene::Object::shape(
                    buzz_scene::ObjectId(4242),
                    ShapeData::filled(
                        kurbo::Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9),
                        Color::BLACK,
                    ),
                )),
            );
        });

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        let (_, object) = back.find_object(front).expect("the front object");
        assert!(
            object.turnaround.back().is_some(),
            "the back view came back"
        );

        let plain = serde_json::to_string(&DocumentDto::from_scene(&Scene::empty())).unwrap();
        assert!(!plain.contains("\"reverse\""), "no back → no key");
    }

    /// An object with no modifiers writes no `modifiers` key, so a document that
    /// uses none is byte-identical to what version 26 wrote.
    #[test]
    fn an_object_without_modifiers_writes_no_field() {
        let mut scene = Scene::empty();
        let layer = scene.add_layer("Art", LayerKind::Normal);
        scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a shape");
        let json = serde_json::to_string(&DocumentDto::from_scene(&scene)).unwrap();
        assert!(
            !json.contains("modifiers"),
            "the empty stack should not be written"
        );
    }

    /// A file written before version 27 has no `modifiers` key; it must load with
    /// an empty stack rather than fail.
    #[test]
    fn a_file_from_before_modifiers_still_loads() {
        let mut scene = Scene::empty();
        let layer = scene.add_layer("Art", LayerKind::Normal);
        let id = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a shape");
        scene.update_object_across(0, u32::MAX, id, |o| {
            o.modifiers.push(buzz_scene::Modifier::Wiggle {
                amplitude: 5.0,
                frequency: 1.0,
            });
        });

        let mut json = serde_json::to_value(&DocumentDto::from_scene(&scene)).unwrap();
        fn strip(value: &mut serde_json::Value) {
            match value {
                serde_json::Value::Object(map) => {
                    map.remove("modifiers");
                    for (_, v) in map.iter_mut() {
                        strip(v);
                    }
                }
                serde_json::Value::Array(items) => items.iter_mut().for_each(strip),
                _ => {}
            }
        }
        strip(&mut json);

        let back: DocumentDto = serde_json::from_value(json).expect("deserialise");
        let loaded = back.to_scene().expect("to scene");
        let (_, object) = loaded.find_object(id).expect("the object");
        assert!(
            object.modifiers.is_empty(),
            "an old file must load with no modifiers"
        );
    }

    /// Every part of a gradient comes back: the stops with their offsets, the
    /// placement matrix, the spread and the focal point.
    #[test]
    fn a_gradient_survives_a_round_trip() {
        let mut scene = Scene::empty();
        let layer = scene.add_layer("Art", LayerKind::Normal);

        let mut gradient = buzz_scene::Gradient::new(
            buzz_scene::GradientKind::Radial,
            vec![
                buzz_scene::GradientStop::new(0.0, Color::from_rgb8(0xFF, 0x00, 0x00)),
                buzz_scene::GradientStop::new(0.3, Color::from_rgba8(0x00, 0xFF, 0x00, 0x80)),
                buzz_scene::GradientStop::new(1.0, Color::from_rgb8(0x00, 0x00, 0xFF)),
            ],
        );
        gradient.transform = Affine::new([2.0, 0.5, -0.25, 3.0, 40.0, 60.0]);
        gradient.spread = buzz_scene::GradientSpread::Reflect;
        gradient.focal = -0.4;

        let id = scene
            .add_shape(
                layer,
                ShapeData {
                    path: kurbo::Rect::new(0.0, 0.0, 80.0, 20.0).to_path(1e-9),
                    fill: Some(buzz_scene::FillSpec::gradient(gradient.clone())),
                    stroke: None,
                    blend: PaintBlend::Normal,
                },
            )
            .expect("a shape");

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        let (_, object) = back.find_object(id).expect("the object");
        let ObjectKind::Shape(shape) = &object.kind else {
            panic!("expected a shape")
        };
        let read = shape
            .fill
            .as_ref()
            .expect("filled")
            .paint
            .gradient()
            .expect("it should still be a gradient");

        assert_eq!(read, &gradient);
    }

    /// A gradient fill writes **no** `color`, and a solid fill writes no
    /// `gradient`. Writing both would put two answers in the file for one
    /// question, and the day they disagreed the document would be wrong in a
    /// way nothing could adjudicate.
    #[test]
    fn a_fill_writes_a_colour_or_a_gradient_and_never_both() {
        let mut scene = Scene::empty();
        let layer = scene.add_layer("Art", LayerKind::Normal);
        let square = kurbo::Rect::new(0.0, 0.0, 10.0, 10.0);
        scene
            .add_shape(layer, ShapeData::filled(square.to_path(1e-9), Color::WHITE))
            .expect("a shape");

        let solid = serde_json::to_string(&DocumentDto::from_scene(&scene)).unwrap();
        assert!(
            !solid.contains("gradient"),
            "a document with no gradient should not mention one: {solid}"
        );

        let mut with_ramp = Scene::empty();
        let layer = with_ramp.add_layer("Art", LayerKind::Normal);
        with_ramp
            .add_shape(
                layer,
                ShapeData {
                    path: square.to_path(1e-9),
                    fill: Some(buzz_scene::FillSpec::gradient(
                        buzz_scene::Gradient::linear(Color::BLACK, Color::WHITE, square),
                    )),
                    stroke: None,
                    blend: PaintBlend::Normal,
                },
            )
            .expect("a shape");

        let dto = DocumentDto::from_scene(&with_ramp);
        let json = serde_json::to_string(&dto).unwrap();
        assert!(json.contains("gradient"), "{json}");

        // The fill object itself carries the gradient and no colour.
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        let fill = find_fill(&value).expect("a fill in the document");
        assert!(fill.get("gradient").is_some(), "{fill:?}");
        assert!(
            fill.get("color").is_none(),
            "a gradient fill must not also carry a flat colour: {fill:?}"
        );
    }

    /// Walk the serialised document for the first `fill` object.
    fn find_fill(v: &serde_json::Value) -> Option<&serde_json::Map<String, serde_json::Value>> {
        match v {
            serde_json::Value::Object(map) => {
                if let Some(serde_json::Value::Object(fill)) = map.get("fill") {
                    return Some(fill);
                }
                map.values().find_map(find_fill)
            }
            serde_json::Value::Array(items) => items.iter().find_map(find_fill),
            _ => None,
        }
    }

    /// **Every file written before version 16 still loads.** They carry `color`
    /// and no `gradient`, which is exactly what a solid paint reads back as.
    #[test]
    fn a_pre_gradient_file_still_loads_its_fills() {
        let older = serde_json::json!({
            "color": "#FF8800",
            "rule": "NonZero",
        });
        let dto: FillDto = serde_json::from_value(older).expect("version 15's shape still parses");
        let fill =
            fill_from_dto(&dto, &buzz_scene::ImageLibrary::default()).expect("it should read");
        assert_eq!(
            fill.color().to_rgba8().to_u8_array(),
            [0xFF, 0x88, 0x00, 0xFF]
        );
        assert!(!fill.paint.is_gradient());
    }

    /// A fill with neither field is a damaged file, not a reason to refuse the
    /// whole document — losing every other shape over one missing colour would
    /// be the worse outcome.
    #[test]
    fn a_fill_with_no_paint_at_all_reads_as_black() {
        let dto: FillDto = serde_json::from_value(serde_json::json!({})).expect("parses");
        let fill =
            fill_from_dto(&dto, &buzz_scene::ImageLibrary::default()).expect("it should read");
        assert_eq!(fill.color().to_rgba8().to_u8_array(), [0, 0, 0, 255]);
    }

    /// An object nobody has touched writes no point at all, so a document that
    /// does not use the feature is byte-for-byte what it always was.
    #[test]
    fn an_untouched_object_writes_no_transformation_point() {
        let mut scene = Scene::empty();
        let layer = scene.add_layer("Art", LayerKind::Normal);
        scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 80.0, 20.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a shape");

        let json = serde_json::to_string(&DocumentDto::from_scene(&scene)).unwrap();
        assert!(!json.contains("pivot"), "{json}");

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        assert!(
            back.layers()
                .iter()
                .all(|l| l.objects_at(0).iter().all(|o| o.pivot.is_none()))
        );
    }

    /// The palette is part of the document: names, colours and the folders
    /// they are filed in all have to come back.
    #[test]
    fn the_palette_survives_a_round_trip() {
        let mut scene = Scene::default();
        scene.swatches_mut().add_folder("Hero/Skin");
        let id = scene.add_swatch(
            "Skin Shadow",
            Color::from_rgb8(0xC0, 0x8A, 0x6E),
            Some("Hero/Skin".into()),
        );
        let before = scene.swatches().len();

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();

        assert_eq!(back.swatches().len(), before);
        let swatch = back.swatches().get(id).expect("the named colour");
        assert_eq!(swatch.name, "Skin Shadow");
        assert_eq!(swatch.folder.as_deref(), Some("Hero/Skin"));
        assert_eq!(swatch.color.to_rgba8().to_u8_array()[0], 0xC0);
    }

    /// An empty folder is a decision too — made in advance of the colours that
    /// will go in it — so it must not be dropped by a save.
    #[test]
    fn an_empty_palette_folder_survives() {
        let mut scene = Scene::default();
        scene.swatches_mut().add_folder("Backgrounds");

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        assert!(back.swatches().folders().any(|f| f == "Backgrounds"));
    }

    /// A file written before version 13 has no palette at all, and gets the
    /// default one — which is what such a document effectively had, since the
    /// Color panel always offered those ten colours.
    #[test]
    fn a_document_without_a_palette_gets_the_default_one() {
        let scene = Scene::default();
        let mut json = serde_json::to_value(DocumentDto::from_scene(&scene)).unwrap();
        let object = json.as_object_mut().unwrap();
        object.remove("swatches");
        object.remove("swatch_folders");

        let dto: DocumentDto = serde_json::from_value(json).unwrap();
        let back = dto.to_scene().unwrap();

        assert_eq!(back.swatches().len(), buzz_scene::default_palette().len());
        assert!(back.swatches().find_color(Color::BLACK).is_some());
    }

    /// The looping section is part of the document, so it has to survive being
    /// saved — a loop that only lasts as long as the session would mean the
    /// exported film changes depending on whether the file was reopened.
    #[test]
    fn a_looping_section_survives_a_round_trip() {
        let mut scene = Scene::empty();
        let layer = scene.add_layer("Art", LayerKind::Normal);
        scene.update_layer(layer, |l| {
            l.frames.insert_frame(9);
        });
        *scene.looping_mut() = buzz_scene::LoopRegion {
            enabled: true,
            start: 2,
            end: 5,
            repeats: 4,
        };

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        assert_eq!(*back.looping(), *scene.looping());
        assert_eq!(back.rendered_frame_count(), scene.rendered_frame_count());
    }

    /// Most documents do not loop, and those must be byte-for-byte what they
    /// always were: no key in the JSON, and nothing looping on the way back.
    #[test]
    fn a_document_that_does_not_loop_writes_no_loop() {
        let mut scene = Scene::empty();
        scene.add_layer("Art", LayerKind::Normal);

        let json = serde_json::to_value(DocumentDto::from_scene(&scene)).unwrap();
        assert!(
            json.get("looping").is_none(),
            "a document with no loop should not mention one: {json}"
        );

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        assert!(!back.looping().enabled);
        assert_eq!(back.rendered_frame_count(), back.frame_count());
    }

    /// A file hand-edited (or written by a future build) to loop frames this
    /// document does not have must not make the exporter read past the end.
    #[test]
    fn a_loop_past_the_end_of_the_document_is_brought_back() {
        let mut scene = Scene::empty();
        scene.add_layer("Art", LayerKind::Normal);
        *scene.looping_mut() = buzz_scene::LoopRegion {
            enabled: true,
            start: 400,
            end: 900,
            repeats: 3,
        };

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        let last = back.frame_count().saturating_sub(1);
        assert!(back.looping().end <= last, "{:?}", back.looping());
        assert!(back.playlist().iter().all(|f| *f < back.frame_count()));
    }

    /// A document written before layer parenting existed has no such field,
    /// and must load with every layer following nothing rather than refusing.
    #[test]
    fn a_document_without_the_field_loads_with_no_parenting() {
        let mut scene = Scene::empty();
        scene.add_layer("Body", LayerKind::Normal);

        let mut json = serde_json::to_value(DocumentDto::from_scene(&scene)).unwrap();
        for layer in json["layers"].as_array_mut().unwrap() {
            layer.as_object_mut().unwrap().remove("follows");
        }
        let dto: DocumentDto = serde_json::from_value(json).unwrap();
        let back = dto.to_scene().unwrap();

        assert!(back.layers().iter().all(|l| l.follows.is_none()));
    }

    /// Filters are the sort of thing a format loses quietly: the artwork is
    /// all there and the shot has gone flat.
    #[test]
    fn filters_and_blend_modes_survive_a_round_trip() {
        use buzz_scene::{Blend, ColorAdjust, Filter, FilterKind, Quality};

        let mut scene = Scene::empty();
        let layer = scene.add_layer("Art", LayerKind::Normal);
        let id = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    Rect::new(0.0, 0.0, 40.0, 40.0).to_path(1e-9),
                    Color::from_rgb8(0x40, 0x80, 0xC0),
                ),
            )
            .expect("the shape");

        scene.update_object(id, |o| {
            o.blend = Blend::Multiply;
            o.filters = vec![
                Filter::new(FilterKind::DropShadow {
                    x: 12.0,
                    y: 3.0,
                    strength: 0.6,
                    angle: 1.25,
                    distance: 9.0,
                    color: Color::from_rgb8(0x10, 0x20, 0x30),
                    inner: true,
                    knockout: false,
                    hide_object: true,
                    quality: Quality::High,
                }),
                Filter {
                    kind: FilterKind::Adjust(ColorAdjust {
                        brightness: 12.0,
                        contrast: -4.0,
                        saturation: 30.0,
                        hue: 90.0,
                    }),
                    enabled: false,
                },
            ];
        });
        // A layer filter too — this program has them and Animate does not.
        scene.update_layer(layer, |l| {
            l.filters = vec![Filter::new(FilterKind::blur())];
        });

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        let (_, object) = back.find_object(id).expect("the shape");

        assert_eq!(object.blend, Blend::Multiply);
        assert_eq!(object.filters.len(), 2);
        assert_eq!(
            object.filters[0].kind,
            scene.find_object(id).unwrap().1.filters[0].kind
        );
        assert!(!object.filters[1].enabled, "a disabled filter stays off");
        assert_eq!(back.layers().get(layer).unwrap().filters.len(), 1);
    }

    /// **A film made before filters were Animate's keeps its look**: the same
    /// softness and the same full edge, in the new numbers — once, not again
    /// when it has been saved as a new file.
    #[test]
    fn an_older_films_filters_are_read_as_they_were_drawn() {
        use buzz_scene::{Filter, FilterKind, Quality};
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().unwrap().id;
        scene.update_layer(layer, |l| {
            l.filters = vec![
                Filter::new(FilterKind::Blur { x: 3.0, y: 2.0, quality: Quality::Low }),
                Filter::new(FilterKind::Glow { x: 9.0, y: 9.0, strength: 0.5, color: Color::WHITE, inner: false, knockout: false, quality: Quality::High }),
            ];
        });
        let filters = |s: &Scene| s.layers().get(layer).unwrap().filters.clone();
        let mut dto = DocumentDto::from_scene(&scene);
        assert_eq!(filters(&dto.to_scene().unwrap()), filters(&scene), "a new file is read as it is");
        dto.format_version = 55;
        let old = dto.to_scene().unwrap();
        assert_eq!(filters(&old)[0].kind, FilterKind::Blur { x: 6.0, y: 4.0, quality: Quality::Low });
        assert!((filters(&old)[0].kind.reach() - 3.0).abs() < 1e-9 && (filters(&old)[1].kind.reach() - 9.0).abs() < 1e-9);
        let FilterKind::Glow { strength, color, .. } = &filters(&old)[1].kind else { panic!() };
        assert!(*strength == 2.0 && (color.components[3] - 0.5).abs() < 0.01);
        // Saved as a new file it is written as it now is, and not read twice
        // over. (A colour is kept to a 255th, so it is compared once saved.)
        let saved = DocumentDto::from_scene(&old).to_scene().unwrap();
        assert_eq!(filters(&saved)[0], filters(&old)[0]);
        assert_eq!(filters(&DocumentDto::from_scene(&saved).to_scene().unwrap()), filters(&saved));
        assert!((filters(&saved)[1].kind.reach() - 9.0).abs() < 1e-9);
    }

    /// A document from before filters existed has no such field, and must load
    /// with none rather than refusing.
    #[test]
    fn a_document_without_filters_loads_with_none() {
        let scene = sample_scene();
        let mut json = serde_json::to_value(DocumentDto::from_scene(&scene)).unwrap();
        for layer in json["layers"].as_array_mut().unwrap() {
            let layer = layer.as_object_mut().unwrap();
            layer.remove("filters");
            for keyframe in layer["keyframes"].as_array_mut().unwrap() {
                for object in keyframe.as_object_mut().unwrap()["objects"]
                    .as_array_mut()
                    .unwrap()
                {
                    let object = object.as_object_mut().unwrap();
                    object.remove("filters");
                    object.remove("blend");
                }
            }
        }
        let dto: DocumentDto = serde_json::from_value(json).unwrap();
        let back = dto.to_scene().unwrap();
        assert!(back.layers().iter().all(|l| l.filters.is_empty()));
    }

    /// A document from before Phase B's per-property ease curves (version 42)
    /// has no `ease_curve` key at all on a keyframe that carries a tween —
    /// not even `null` — because older builds never wrote one. It must load
    /// with `None` rather than refusing, the same as every other additive
    /// field this format has grown.
    #[test]
    fn a_document_without_ease_curves_loads_with_none() {
        let mut scene = sample_scene();
        let layer = scene.layers().iter().next().unwrap().id;
        scene.edit_layers().update(layer, |l| {
            l.frames.insert_keyframe(0);
            l.frames.set_tween(0, Tween::classic());
            if let Some(keyframe) = l.frames.keyframe_at_mut(0) {
                keyframe.ease_curve = Some(buzz_scene::EasingSet {
                    all: Some(std::sync::Arc::from(vec![
                        Point::new(0.0, 0.0),
                        Point::new(0.42, 0.0),
                        Point::new(0.58, 1.0),
                        Point::new(1.0, 1.0),
                    ])),
                    ..Default::default()
                });
            }
        });

        let mut json = serde_json::to_value(DocumentDto::from_scene(&scene)).unwrap();
        // The field really is present until it is stripped — proof the test
        // exercises the field it claims to, not a case that was already empty.
        assert!(
            json["layers"][0]["keyframes"][0]["ease_curve"].is_object(),
            "test setup: the sample should have written a curve to strip"
        );
        json["layers"][0]["keyframes"][0]
            .as_object_mut()
            .unwrap()
            .remove("ease_curve");

        let dto: DocumentDto = serde_json::from_value(json).unwrap();
        let back = dto.to_scene().unwrap();
        let restored = back.layers().iter().next().unwrap();
        assert_eq!(
            restored.frames.keyframe_at(0).unwrap().ease_curve,
            None,
            "a stripped field should default to no custom ease, not fail to load"
        );
        // The tween itself — an ordinary field, not an additive one — must
        // still have come across.
        assert_eq!(
            restored.frames.tween_at(0).kind,
            buzz_scene::TweenKind::Classic
        );
    }

    /// A filter kind this build does not know is refused rather than dropped:
    /// losing an effect silently is worse than saying the file is wrong.
    #[test]
    fn an_unknown_filter_kind_is_refused() {
        let dto = FilterDto {
            kind: "kaleidoscope".into(),
            enabled: true,
            x: None,
            y: None,
            strength: None,
            angle: None,
            distance: None,
            color: None,
            highlight: None,
            shadow: None,
            inner: false,
            knockout: false,
            hide_object: false,
            quality: None,
            bevel: None,
            brightness: None,
            contrast: None,
            saturation: None,
            hue: None,
        };
        assert!(dto.to_filter().is_err());
    }

    #[test]
    fn a_gradient_map_filter_round_trips() {
        let filter = buzz_scene::Filter::new(buzz_scene::FilterKind::GradientMap(
            buzz_scene::GradientMap {
                shadow: Color::from_rgb8(0x11, 0x22, 0x33),
                highlight: Color::from_rgb8(0xEE, 0xDD, 0xCC),
            },
        ));
        let dto = FilterDto::from_filter(&filter);
        assert_eq!(dto.kind, "gradientmap");
        assert_eq!(dto.to_filter().unwrap(), filter);
    }

    #[test]
    fn ids_are_reserved_after_loading() {
        let scene = sample_scene();
        let mut back = DocumentDto::from_scene(&scene).to_scene().unwrap();

        let existing: Vec<u64> = back
            .layers()
            .iter()
            .flat_map(|l| l.all_objects().map(|o| o.id.0))
            .chain(back.layers().iter().map(|l| l.id.0))
            .collect();
        let fresh = back.next_object_id();

        assert!(
            !existing.contains(&fresh.0),
            "new id {} collided with one already in the file",
            fresh.0
        );
    }

    /// A library with folders, an instance and a tween must come back intact —
    /// this is the whole of what format 3 added.
    #[test]
    fn symbols_instances_and_tweens_survive_a_round_trip() {
        let mut scene = Scene::empty();
        let layer = scene.add_layer("Stage", LayerKind::Normal);

        // An empty folder, and one holding a symbol.
        scene.library_mut().add_folder("Characters/Hero");
        scene.library_mut().add_folder("Unused");
        let symbol = scene.add_symbol(
            "Ball",
            buzz_scene::SymbolKind::MovieClip,
            Some("Characters/Hero"),
        );

        let inner_layer = scene
            .library()
            .get(symbol)
            .unwrap()
            .layers
            .iter()
            .next()
            .unwrap()
            .id;
        scene.library_mut().update(symbol, |s| {
            s.layers.update(inner_layer, |l| {
                l.push_object_at(
                    0,
                    Arc::new(Object::shape(
                        ObjectId(500),
                        ShapeData::filled(
                            Circle::new(Point::new(0.0, 0.0), 20.0).to_path(0.05),
                            Color::from_rgb8(0xFF, 0x88, 0x00),
                        ),
                    )),
                );
            });
        });

        let instance = scene
            .add_instance_at(layer, 0, symbol, Affine::translate((100.0, 50.0)))
            .expect("symbol exists");

        // A classic tween with a non-default ease and extra rotations, plus
        // the instance overrides the panel would set.
        scene.edit_layers().update(layer, |l| {
            for object in l.frames.objects_at_mut(0).expect("keyframe 0 exists") {
                if let ObjectKind::Instance(i) = &mut Arc::make_mut(object).kind {
                    i.first_frame = 3;
                    i.last_frame = Some(9);
                    i.loop_mode = LoopMode::PlayOnce;
                    i.color = ColorTransform::alpha(0.4);
                }
            }
            l.frames.insert_keyframe(11);
            l.frames.set_tween(
                0,
                Tween {
                    kind: buzz_scene::TweenKind::Classic,
                    easing: buzz_scene::Easing::Strength(-40.0),
                    extra_rotations: 2,
                    orient_to_path: true,
                },
            );
        });

        let dto = DocumentDto::from_scene(&scene);
        assert_eq!(dto.format_version, FORMAT_VERSION);
        let json = serde_json::to_string(&dto).unwrap();
        let back = serde_json::from_str::<DocumentDto>(&json)
            .unwrap()
            .to_scene()
            .unwrap();

        // The library, including the folder nobody put anything in.
        assert_eq!(back.library().len(), 1);
        let restored = back.library().get(symbol).expect("symbol id preserved");
        assert_eq!(restored.name, "Ball");
        assert_eq!(restored.kind, buzz_scene::SymbolKind::MovieClip);
        assert_eq!(restored.folder.as_deref(), Some("Characters/Hero"));
        assert_eq!(
            restored.objects_at(0).len(),
            1,
            "symbol artwork must survive"
        );
        let folders: Vec<&String> = back.library().folders().collect();
        assert!(
            folders.iter().any(|f| f.as_str() == "Unused"),
            "an empty folder must survive; got {folders:?}"
        );

        // The instance, with its overrides.
        let (_, object) = back.find_object(instance).expect("instance preserved");
        let i = object.instance().expect("still an instance");
        assert_eq!(i.symbol, symbol);
        assert_eq!((i.first_frame, i.last_frame), (3, Some(9)));
        assert_eq!(i.loop_mode, LoopMode::PlayOnce);
        assert!(!i.color.is_identity(), "the colour effect was dropped");

        // The tween.
        let tween = back.layers().get(layer).unwrap().frames.tween_at(0);
        assert_eq!(tween.kind, buzz_scene::TweenKind::Classic);
        assert_eq!(tween.easing, buzz_scene::Easing::Strength(-40.0));
        assert_eq!(tween.extra_rotations, 2);
        assert!(tween.orient_to_path);

        // The allocator must clear the symbol's id too, not just the stage's.
        let mut back = back;
        let fresh = back.next_object_id();
        assert!(fresh.0 > symbol.0, "a new id would collide with the symbol");
    }

    /// A version 2 file has no library and no tweens. It must still load.
    #[test]
    fn a_version_two_document_loads_without_a_library() {
        let json = r##"{
            "format_version": 2,
            "stage": { "width": 550, "height": 400, "background": "#FFFFFF", "frame_rate": 24 },
            "layers": [
                { "id": 1, "name": "Layer_1", "kind": "Normal", "visible": true,
                  "locked": false, "color": "#0099FF", "length": 5,
                  "keyframes": [ { "start": 0, "objects": [] } ] }
            ],
            "max_id": 1
        }"##;
        let scene = serde_json::from_str::<DocumentDto>(json)
            .unwrap()
            .to_scene()
            .unwrap();
        assert!(scene.library().is_empty());
        assert_eq!(scene.layers().get(LayerId(1)).unwrap().frames.length(), 5);
        assert!(
            !scene
                .layers()
                .get(LayerId(1))
                .unwrap()
                .frames
                .tween_at(0)
                .is_active()
        );
    }

    #[test]
    fn a_future_format_version_is_refused_rather_than_misread() {
        let mut dto = DocumentDto::from_scene(&sample_scene());
        dto.format_version = FORMAT_VERSION + 5;
        assert!(matches!(
            dto.to_scene(),
            Err(SerialError::UnsupportedVersion { .. })
        ));
    }

    #[test]
    fn corrupt_path_data_produces_an_error_not_a_panic() {
        let mut dto = DocumentDto::from_scene(&sample_scene());
        let corrupted = dto
            .layers
            .iter_mut()
            .flat_map(|l| l.keyframes.iter_mut())
            .flat_map(|k| k.objects.iter_mut())
            .find_map(|o| match &mut o.kind {
                ObjectKindDto::Shape { path, .. } => {
                    *path = "this is not a path".into();
                    Some(())
                }
                _ => None,
            });
        assert!(corrupted.is_some(), "the sample should contain a shape");
        assert!(matches!(dto.to_scene(), Err(SerialError::BadPath(_))));
    }

    #[test]
    fn json_is_stable_and_reasonably_compact() {
        let scene = sample_scene();
        let dto = DocumentDto::from_scene(&scene);

        let a = serde_json::to_string(&dto).unwrap();
        let b = serde_json::to_string(&DocumentDto::from_scene(&scene)).unwrap();
        assert_eq!(a, b, "serialising twice must produce identical bytes");

        // Round-trip through JSON, not just through the DTO.
        let parsed: DocumentDto = serde_json::from_str(&a).unwrap();
        assert_eq!(
            parsed.to_scene().unwrap().shape_count(),
            scene.shape_count()
        );

        // Cost is dominated by path data, so measure per segment rather than
        // in absolute bytes — the latter just tracks how detailed the test
        // artwork happens to be.
        //
        // Coordinates are written at full `f64` precision, which is verbose
        // (`1234.5678901234567` is 18 characters). That is a deliberate
        // trade: losslessness matters more than JSON size, and the container's
        // deflate absorbs most of it. Storing `PathEl` enums as JSON objects
        // would be several times worse *and* no more accurate.
        let segments: usize = scene
            .layers()
            .iter()
            .flat_map(|l| l.all_objects())
            .map(|o| match &o.kind {
                buzz_scene::ObjectKind::Shape(s) => s.path.elements().len(),
                _ => 0,
            })
            .sum();
        let per_segment = a.len() / segments.max(1);
        assert!(
            per_segment < 200,
            "{} bytes for {segments} segments ({per_segment} each) is too verbose",
            a.len()
        );
    }

    #[test]
    fn optional_fields_may_be_absent_from_json() {
        // A minimal hand-written document must load, so the format is
        // hand-editable and tolerant of older files.
        // `r##` rather than `r#`: the JSON contains `"#FFFFFF"`, and the `"#`
        // sequence would close a single-hash raw string early.
        let json = r##"{
            "format_version": 1,
            "stage": { "width": 550, "height": 400, "background": "#FFFFFF", "frame_rate": 24 },
            "layers": [
                { "id": 1, "name": "Layer_1", "kind": "Normal", "visible": true,
                  "locked": false, "color": "#0099FF" }
            ],
            "max_id": 1
        }"##;
        let dto: DocumentDto = serde_json::from_str(json).unwrap();
        let scene = dto.to_scene().unwrap();
        assert_eq!(scene.layers().len(), 1);
        assert_eq!(scene.shape_count(), 0);
    }

    // -- rigging, version 6 --------------------------------------------------

    /// A rigged arm, bent, with a joint limit and a pin — every field the
    /// format gained in version 6.
    fn rigged_scene() -> Scene {
        let mut scene = Scene::empty();
        let layer = scene.add_layer("Character", LayerKind::Normal);

        let mut armature = buzz_rig::Armature::new(Point::new(100.0, 100.0));
        armature.push(buzz_rig::Bone::new("upper", None, 50.0, 0.2));
        let mut fore = buzz_rig::Bone::new("fore", Some(0), 40.0, -0.4).with_limits(-1.2, 0.1);
        // A joint whose real head is not the parent's tip — version 43.
        fore.offset = buzz_geom::Vec2::new(3.5, -2.25);
        armature.push(fore);
        armature.push(buzz_rig::Bone::new("hand", Some(1), 15.0, 0.1).pinned());

        let mut rig = buzz_scene::ArmatureData::new(armature);
        // Two named poses — version 19.
        rig.poses.push(buzz_scene::NamedPose {
            name: "Reach".into(),
            angles: vec![0.4, -0.9, 0.1],
        });
        rig.poses.push(buzz_scene::NamedPose {
            name: "Rest".into(),
            angles: vec![0.0, 0.0, 0.0],
        });
        rig.bind_shape(Arc::new(Object::shape(
            ObjectId(50),
            ShapeData::filled(
                Rect::new(100.0, 92.0, 205.0, 108.0).to_path(1e-9),
                Color::from_rgb8(0x88, 0x44, 0x22),
            ),
        )));
        rig.bind_rigid(
            Arc::new(Object::shape(
                ObjectId(51),
                ShapeData::filled(
                    Rect::new(190.0, 90.0, 210.0, 110.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )),
            2,
        );
        // The pattern it was assembled from — version 26.
        rig.pattern = Some("Prop".into());

        scene.add_object(
            layer,
            Object {
                id: ObjectId(60),
                name: Some("Arm".into()),
                transform: Affine::translate((5.0, 5.0)),
                kind: ObjectKind::Armature(rig),
                locked: false,
                visible: true,
                filters: Vec::new(),
                blend: Default::default(),
                spatial: Default::default(),
                pivot: None,
                modifiers: Vec::new(),
                text: None,
                turnaround: Default::default(),
                drawing_object: false,
                brush: None,
            },
        );
        scene
    }

    #[test]
    fn an_armature_survives_a_round_trip_with_its_pose_intact() {
        let scene = rigged_scene();
        let dto = DocumentDto::from_scene(&scene);
        assert_eq!(dto.format_version, FORMAT_VERSION);

        let json = serde_json::to_string(&dto).expect("serialise");
        let back: DocumentDto = serde_json::from_str(&json).expect("deserialise");
        let loaded = back.to_scene().expect("to scene");

        let object = loaded
            .layers()
            .iter()
            .flat_map(|l| l.objects_at(0).iter())
            .next()
            .expect("the armature")
            .clone();

        let ObjectKind::Armature(rig) = &object.kind else {
            panic!("the armature came back as something else");
        };
        assert_eq!(rig.armature.len(), 3);
        assert_eq!(rig.parts.len(), 2);

        // The pose, which is the thing an animator would lose.
        assert!((rig.armature.bones[0].angle - 0.2).abs() < 1e-12);
        assert!((rig.armature.bones[1].angle - -0.4).abs() < 1e-12);

        // And the rig's own settings.
        let limits = rig.armature.bones[1].limits.expect("limits");
        assert!((limits.min - -1.2).abs() < 1e-12);
        assert!((limits.max - 0.1).abs() < 1e-12);
        assert!(rig.armature.bones[2].pinned, "the pin was lost");
        assert_eq!(rig.armature.bones[1].name, "fore");

        // The offset, version 43: a joint whose real head is not the
        // parent's tip. The other two bones are ordinary and round-trip at
        // zero, which is what a file from before this existed will load as.
        let offset = rig.armature.bones[1].offset;
        assert!((offset.x - 3.5).abs() < 1e-12);
        assert!((offset.y - -2.25).abs() < 1e-12);
        assert_eq!(rig.armature.bones[0].offset, buzz_geom::Vec2::ZERO);
        assert_eq!(rig.armature.bones[2].offset, buzz_geom::Vec2::ZERO);

        // The pose library, version 19. A character's poses are work in their
        // own right; losing them on save would be losing the animation.
        assert_eq!(rig.poses.len(), 2, "the saved poses are gone");
        assert_eq!(rig.poses[0].name, "Reach");
        assert!((rig.poses[0].angles[1] - -0.9).abs() < 1e-12);
        assert_eq!(rig.poses[1].name, "Rest");

        // The pattern, version 26: without it the Rigging panel reopens a
        // character as a plain list of bones and there is nowhere to drop a
        // redrawn arm.
        assert_eq!(rig.pattern.as_deref(), Some("Prop"));
    }

    /// **A rig from before version 26 loads, with no pattern.**
    ///
    /// Which is every rig built with the Bone tool, then and now: the field is
    /// `#[serde(default)]` and absent means "not assembled from a pattern".
    #[test]
    fn a_rig_from_before_patterns_still_loads() {
        let scene = rigged_scene();
        let dto = DocumentDto::from_scene(&scene);
        let mut json = serde_json::to_value(&dto).expect("serialise");

        // Remove the field entirely, exactly as a version-25 file has it.
        fn strip(value: &mut serde_json::Value) {
            match value {
                serde_json::Value::Object(map) => {
                    map.remove("pattern");
                    for (_, v) in map.iter_mut() {
                        strip(v);
                    }
                }
                serde_json::Value::Array(items) => items.iter_mut().for_each(strip),
                _ => {}
            }
        }
        strip(&mut json);

        let back: DocumentDto = serde_json::from_value(json).expect("deserialise");
        let loaded = back.to_scene().expect("to scene");
        let object = loaded
            .layers()
            .iter()
            .flat_map(|l| l.objects_at(0).iter())
            .next()
            .expect("the armature")
            .clone();

        let ObjectKind::Armature(rig) = &object.kind else {
            panic!("expected an armature");
        };
        assert!(rig.pattern.is_none());
        assert_eq!(rig.armature.len(), 3, "the rest of the rig came through");
    }

    /// **A rig from before version 43 loads, every bone's offset zero.**
    ///
    /// Which is every rig ever built before the offset existed: the field is
    /// `#[serde(default)]`, and absent means the ordinary head-at-parent's-tip
    /// rig every one of them already is.
    #[test]
    fn a_rig_from_before_offsets_still_loads_with_every_offset_zero() {
        let scene = rigged_scene();
        let dto = DocumentDto::from_scene(&scene);
        let mut json = serde_json::to_value(&dto).expect("serialise");

        // Remove the field entirely, exactly as a version-42 file has it.
        fn strip(value: &mut serde_json::Value) {
            match value {
                serde_json::Value::Object(map) => {
                    map.remove("offset");
                    for (_, v) in map.iter_mut() {
                        strip(v);
                    }
                }
                serde_json::Value::Array(items) => items.iter_mut().for_each(strip),
                _ => {}
            }
        }
        strip(&mut json);

        let back: DocumentDto = serde_json::from_value(json).expect("deserialise");
        let loaded = back.to_scene().expect("to scene");
        let object = loaded
            .layers()
            .iter()
            .flat_map(|l| l.objects_at(0).iter())
            .next()
            .expect("the armature")
            .clone();

        let ObjectKind::Armature(rig) = &object.kind else {
            panic!("expected an armature");
        };
        assert_eq!(rig.armature.len(), 3, "the rest of the rig came through");
        for (i, bone) in rig.armature.bones.iter().enumerate() {
            assert_eq!(bone.offset, buzz_geom::Vec2::ZERO, "bone {i} kept an offset");
        }
    }

    /// A bone with no offset writes exactly what it wrote before the field
    /// existed — the field is skipped, not written as `[0.0, 0.0]`.
    #[test]
    fn a_bone_with_no_offset_writes_no_offset_field() {
        let scene = rigged_scene();
        let dto = DocumentDto::from_scene(&scene);
        let json = serde_json::to_value(&dto).expect("serialise");

        // Find the "bones" array wherever it landed, rather than pinning the
        // whole DTO's shape down in this test.
        fn find_bones(value: &serde_json::Value) -> Option<&Vec<serde_json::Value>> {
            match value {
                serde_json::Value::Object(map) => {
                    if let Some(serde_json::Value::Array(bones)) = map.get("bones") {
                        return Some(bones);
                    }
                    map.values().find_map(find_bones)
                }
                serde_json::Value::Array(items) => items.iter().find_map(find_bones),
                _ => None,
            }
        }
        let bones = find_bones(&json).expect("a bones array somewhere in the document");

        assert!(
            !bones[0].as_object().expect("bone 0").contains_key("offset"),
            "bone 0 has no offset and should write none"
        );
        assert!(
            bones[1].as_object().expect("bone 1").contains_key("offset"),
            "bone 1 has an offset and should write one"
        );
    }

    /// A rig that was never assembled from a pattern writes exactly what it
    /// wrote in version 25 — the field is skipped, not written as `null`.
    #[test]
    fn a_pattern_less_rig_writes_no_pattern_field() {
        let mut scene = rigged_scene();
        scene.update_object(ObjectId(60), |object| {
            if let ObjectKind::Armature(rig) = &mut object.kind {
                rig.pattern = None;
            }
        });

        let json = serde_json::to_string(&DocumentDto::from_scene(&scene)).expect("serialise");
        assert!(
            !json.contains("\"pattern\""),
            "an unpatterned rig wrote a pattern field"
        );
    }

    /// **A file from before version 19 loads, with no poses.**
    ///
    /// The field is `#[serde(default)]`, and this is what proves it: the same
    /// strip-the-field trick the other back-compat tests use.
    #[test]
    fn a_rig_from_before_poses_still_loads() {
        let scene = rigged_scene();
        let dto = DocumentDto::from_scene(&scene);
        let mut json = serde_json::to_value(&dto).expect("serialise");

        // Remove the field entirely, exactly as a version-18 file has it.
        fn strip(value: &mut serde_json::Value) {
            match value {
                serde_json::Value::Object(map) => {
                    map.remove("poses");
                    for (_, v) in map.iter_mut() {
                        strip(v);
                    }
                }
                serde_json::Value::Array(items) => items.iter_mut().for_each(strip),
                _ => {}
            }
        }
        strip(&mut json);

        let older: DocumentDto = serde_json::from_value(json).expect("read it back");
        let scene = older.to_scene().expect("build the scene");
        let object = scene.layers().iter().next().unwrap().objects_at(0)[0].clone();
        let ObjectKind::Armature(rig) = &object.kind else {
            panic!("the armature came back as something else");
        };
        assert!(rig.poses.is_empty(), "poses appeared from nowhere");
        // And the rest of the rig is untouched.
        assert_eq!(rig.armature.len(), 3);
        assert_eq!(rig.parts.len(), 2);
    }

    /// Weights are what make the artwork bend; losing them would leave a rig
    /// that moves its bones and not its drawing.
    #[test]
    fn skin_weights_and_rigid_attachments_both_survive() {
        let scene = rigged_scene();
        let json = serde_json::to_string(&DocumentDto::from_scene(&scene)).expect("serialise");
        let loaded: DocumentDto = serde_json::from_str(&json).expect("deserialise");
        let loaded = loaded.to_scene().expect("to scene");

        let object = loaded
            .layers()
            .iter()
            .flat_map(|l| l.objects_at(0).iter())
            .next()
            .expect("the armature")
            .clone();
        let ObjectKind::Armature(rig) = &object.kind else {
            panic!("expected an armature");
        };

        match &rig.parts[0].binding {
            buzz_scene::RigBinding::Skin(skin) => {
                assert!(!skin.points.is_empty(), "the weights are gone");
                for weights in &skin.points {
                    let total: f64 = weights.iter().map(|(_, w)| w).sum();
                    assert!((total - 1.0).abs() < 1e-9, "weights no longer sum to one");
                }
            }
            other => panic!("the skinned part came back as {other:?}"),
        }
        assert_eq!(rig.parts[1].binding, buzz_scene::RigBinding::Rigid(2));
    }

    /// The deformed artwork is *derived*. Saving it would be a second copy of
    /// something the file can already work out, and the two would drift apart.
    #[test]
    fn the_deformed_artwork_is_not_stored_only_the_pose() {
        let scene = rigged_scene();
        let json = serde_json::to_string(&DocumentDto::from_scene(&scene)).expect("serialise");

        let value: serde_json::Value = serde_json::from_str(&json).expect("parse");
        let text = value.to_string();
        assert!(text.contains("\"rest_angle\""), "the pose should be there");
        assert!(
            !text.contains("\"posed\"") && !text.contains("\"deformed\""),
            "the file appears to store deformed artwork"
        );
    }

    #[test]
    fn a_warp_survives_a_round_trip_with_its_handles() {
        let mut scene = Scene::empty();
        let layer = scene.add_layer("Cloth", LayerKind::Normal);

        let shape = ShapeData::filled(
            Rect::new(0.0, 0.0, 120.0, 80.0).to_path(1e-9),
            Color::from_rgb8(0x22, 0x88, 0x44),
        );
        let mut warp = buzz_scene::WarpData::new(shape).with_grid(3, 3);
        warp.handles[4].current = Point::new(70.0, 10.0);
        warp.rigidity = 1.5;

        scene.add_object(
            layer,
            Object {
                id: ObjectId(9),
                name: None,
                transform: Affine::IDENTITY,
                kind: ObjectKind::Warp(warp),
                locked: false,
                visible: true,
                filters: Vec::new(),
                blend: Default::default(),
                spatial: Default::default(),
                pivot: None,
                modifiers: Vec::new(),
                text: None,
                turnaround: Default::default(),
                drawing_object: false,
                brush: None,
            },
        );

        let json = serde_json::to_string(&DocumentDto::from_scene(&scene)).expect("serialise");
        let loaded: DocumentDto = serde_json::from_str(&json).expect("deserialise");
        let loaded = loaded.to_scene().expect("to scene");

        let object = loaded
            .layers()
            .iter()
            .flat_map(|l| l.objects_at(0).iter())
            .next()
            .expect("the warp")
            .clone();
        let ObjectKind::Warp(warp) = &object.kind else {
            panic!("expected a warp");
        };

        assert_eq!(warp.handles.len(), 9);
        assert!((warp.rigidity - 1.5).abs() < 1e-12);
        assert!((warp.handles[4].current.x - 70.0).abs() < 1e-12);
        assert_ne!(
            warp.handles[4].current, warp.handles[4].rest,
            "the dragged handle came back where it started"
        );
    }

    /// A file naming a parent bone that comes later would be a cycle, and the
    /// solver would walk it forever. Loading has to neutralise that.
    #[test]
    fn a_file_describing_a_cyclic_skeleton_loads_safely() {
        let json = r##"{
            "format_version": 6,
            "stage": { "width": 550, "height": 400, "background": "#FFFFFF", "frame_rate": 24 },
            "layers": [
                { "id": 1, "name": "Layer_1", "kind": "Normal", "visible": true,
                  "locked": false, "color": "#0099FF",
                  "keyframes": [ { "start": 0, "objects": [
                    { "id": 2, "transform": [1,0,0,1,0,0], "visible": true, "locked": false,
                      "kind": { "type": "armature", "root": [0, 0], "parts": [],
                        "bones": [
                          { "name": "a", "parent": 1, "length": 10, "rest_angle": 0, "angle": 0 },
                          { "name": "b", "parent": 0, "length": 10, "rest_angle": 0, "angle": 0 }
                        ] } }
                  ] } ] }
            ],
            "max_id": 2
        }"##;

        let dto: DocumentDto = serde_json::from_str(json).expect("parse");
        let scene = dto.to_scene().expect("load");
        let object = scene
            .layers()
            .iter()
            .flat_map(|l| l.objects_at(0).iter())
            .next()
            .expect("the armature")
            .clone();
        let ObjectKind::Armature(rig) = &object.kind else {
            panic!("expected an armature");
        };

        assert_eq!(
            rig.armature.bones[0].parent, None,
            "the cycle was not broken"
        );
        // And it resolves rather than hanging.
        assert_eq!(rig.armature.joints().len(), 2);
    }
}

#[cfg(test)]
mod layer_alpha_tests {
    use super::*;
    use buzz_scene::{LayerKind, Scene};

    /// A dimmed layer stays dimmed across a save.
    #[test]
    fn layer_transparency_survives_the_round_trip() {
        let mut scene = Scene::default();
        let layer = scene.add_layer("Reference", LayerKind::Normal);
        scene.update_layer(layer, |l| l.alpha = 0.35);

        let back = DocumentDto::from_scene(&scene)
            .to_scene()
            .expect("round trip");
        let after = back.layers().get(layer).expect("the layer came back");
        assert!(
            (after.alpha - 0.35).abs() < 1e-9,
            "transparency was lost: {}",
            after.alpha
        );
    }

    /// **A document written before this existed opens fully solid.**
    ///
    /// The failure it prevents is silent and total: a missing field defaulting
    /// to zero would open every layer of every older film completely invisible.
    #[test]
    fn a_layer_from_an_older_document_is_fully_solid() {
        let mut scene = Scene::default();
        scene.add_layer("Old", LayerKind::Normal);
        let dto = DocumentDto::from_scene(&scene);

        let mut json = serde_json::to_value(&dto).expect("serialise");
        // Strip the field, exactly as a file from before version 18 has it.
        for layer in json["layers"].as_array_mut().expect("layers") {
            layer.as_object_mut().expect("a layer").remove("alpha");
        }

        let older: DocumentDto = serde_json::from_value(json).expect("read it back");
        let back = older.to_scene().expect("to scene");
        for layer in back.layers().iter() {
            assert_eq!(
                layer.alpha, 1.0,
                "a layer with no transparency recorded must open solid"
            );
        }
    }

    #[test]
    fn the_compositor_look_survives_the_round_trip() {
        let mut scene = Scene::default();
        scene.stage_mut().post = buzz_scene::PostSettings {
            enabled: true,
            bloom: buzz_scene::BloomSettings {
                enabled: true,
                threshold: 0.6,
                intensity: 0.7,
                radius: 0.4,
            },
            grade: buzz_scene::GradeSettings {
                enabled: true,
                exposure: 0.5,
                contrast: 1.2,
                saturation: 0.8,
                temperature: 0.1,
                tint: -0.2,
                lift: 0.05,
                gamma: 0.9,
                gain: 1.1,
            },
            posterise: buzz_scene::PosteriseSettings {
                enabled: true,
                levels: 4,
            },
            halftone: buzz_scene::HalftoneSettings {
                enabled: true,
                scale: 10.0,
            },
            hatching: buzz_scene::HatchingSettings {
                enabled: true,
                scale: 8.0,
            },
            ..Default::default()
        };

        let back = DocumentDto::from_scene(&scene)
            .to_scene()
            .expect("round trip");
        assert_eq!(back.stage().post, scene.stage().post, "the look changed");
    }

    /// **A document written before the compositor opens with effects off.**
    ///
    /// The failure it guards against is a document from version 19 or earlier
    /// suddenly rendering through a bloomed, graded pipeline it never asked for.
    #[test]
    fn a_document_from_before_the_compositor_has_no_effects() {
        let mut scene = Scene::default();
        scene.stage_mut().post.enabled = true;
        scene.stage_mut().post.vignette.enabled = true;
        let dto = DocumentDto::from_scene(&scene);

        let mut json = serde_json::to_value(&dto).expect("serialise");
        // Strip the field, exactly as a file from before version 20 has it.
        json["stage"]
            .as_object_mut()
            .expect("a stage")
            .remove("post");

        let older: DocumentDto = serde_json::from_value(json).expect("read it back");
        let back = older.to_scene().expect("to scene");
        assert_eq!(
            back.stage().post,
            buzz_scene::PostSettings::default(),
            "a document with no post settings recorded must open with effects off"
        );
        assert!(back.stage().post.is_identity());
    }

    /// A document whose look is untouched writes no `post` block at all, so it
    /// stays byte-identical to what version 19 produced.
    #[test]
    fn an_unmodified_look_writes_no_post_block() {
        let scene = Scene::default();
        let json = serde_json::to_value(DocumentDto::from_scene(&scene)).expect("serialise");
        assert!(
            json["stage"]
                .as_object()
                .expect("stage")
                .get("post")
                .is_none(),
            "a default look must not write a post block"
        );
    }

    /// **A fire survives a save.**
    ///
    /// The gutter is one number and it is what makes the light a fire, so a
    /// document that opens without it opens with an ordinary orange lamp — a
    /// failure that looks exactly like the animator having imagined it.
    #[test]
    fn a_fire_survives_the_round_trip() {
        let mut scene = Scene::default();
        let mut lamp = buzz_scene::Light::new(
            buzz_scene::LightId(7),
            "Hearth",
            buzz_scene::LightKind::lamp(buzz_geom::Point::new(100.0, 200.0)),
        );
        lamp.make_fire();
        let expected = lamp.clone();
        scene.lights_mut().enabled = true;
        scene.lights_mut().lights.push(lamp);

        let back = DocumentDto::from_scene(&scene)
            .to_scene()
            .expect("round trip");
        assert_eq!(
            back.lights().lights[0],
            expected,
            "the fire went out on save"
        );
        assert!(back.lights().animates(), "and it must still animate");
    }

    /// A light that does not gutter must not start writing a `flicker`, so a
    /// document with no fire in it is byte-identical to what the version before
    /// this wrote.
    #[test]
    fn a_steady_light_writes_no_flicker() {
        let mut scene = Scene::default();
        scene.add_light(buzz_scene::LightKind::sun());
        let json = serde_json::to_value(DocumentDto::from_scene(&scene)).expect("serialise");
        let light = &json["lights"]["lights"][0];
        assert!(
            light.as_object().expect("a light").get("flicker").is_none(),
            "a steady light wrote a flicker: {light}"
        );
    }

    /// **A gloom survives a save**, wall, bearing, throw and width.
    ///
    /// It is written through the same flat fields a lamp and a sun use, which
    /// is the arrangement that lets an older build read the file at all — and
    /// the arrangement that would silently drop the two numbers that are only
    /// a gloom's if either write path forgot them. There are two write paths,
    /// one for the light and one for its keyframes, so both are checked here.
    #[test]
    fn a_gloom_survives_the_round_trip() {
        let mut scene = Scene::default();
        let kind = buzz_scene::LightKind::Gloom {
            edge: buzz_geom::Point::new(-320.5, 77.25),
            facing: 0.85,
            throw: 1234.0,
            width: 3210.0,
        };
        let mut dark = buzz_scene::Light::new(buzz_scene::LightId(4), "Dark", kind);

        let mut track = buzz_scene::LightTrack::new();
        track.enabled = true;
        track.set_key(buzz_scene::LightKey {
            enabled: true,
            tween: true,
            frame: 0,
            color: peniko::Color::from_rgb8(0x0B, 0x0E, 0x18),
            intensity: 1.0,
            softness: 0.35,
            standing_height: 70.0,
            shadow_strength: 0.45,
            shadow_adjustment: Default::default(),
            kind,
        });
        track.set_key(buzz_scene::LightKey {
            enabled: true,
            tween: true,
            frame: 48,
            color: peniko::Color::from_rgb8(0x0B, 0x0E, 0x18),
            intensity: 0.4,
            softness: 0.35,
            standing_height: 70.0,
            shadow_strength: 0.45,
            shadow_adjustment: Default::default(),
            kind: buzz_scene::LightKind::Gloom {
                edge: buzz_geom::Point::new(120.0, 77.25),
                facing: 0.85,
                throw: 600.0,
                width: 3210.0,
            },
        });
        dark.track = Some(track);

        scene.lights_mut().enabled = true;
        scene.lights_mut().lights.push(dark);

        let back = DocumentDto::from_scene(&scene)
            .to_scene()
            .expect("round trip");
        let restored = &back.lights().lights[0];
        assert_eq!(restored.kind, kind, "the wall moved across a save");
        assert_eq!(
            restored.track,
            scene.lights().lights[0].track,
            "the gloom's keyframes changed across a save"
        );
    }

    #[test]
    fn a_light_track_survives_the_round_trip() {
        let mut scene = Scene::default();
        let mut sun = buzz_scene::Light::new(
            buzz_scene::LightId(1),
            "Key",
            buzz_scene::LightKind::Sun {
                azimuth: 0.2,
                elevation: 0.3,
            },
        );
        let mut track = buzz_scene::LightTrack::new();
        track.enabled = true;
        track.set_key(buzz_scene::LightKey {
            enabled: true,
            tween: true,
            frame: 0,
            color: peniko::Color::WHITE,
            intensity: 1.0,
            softness: 0.35,
            standing_height: 40.0,
            shadow_strength: 0.45,
            shadow_adjustment: Default::default(),
            kind: buzz_scene::LightKind::Sun {
                azimuth: 0.2,
                elevation: 0.3,
            },
        });
        track.set_key(buzz_scene::LightKey {
            enabled: true,
            tween: true,
            frame: 24,
            color: peniko::Color::from_rgb8(0xFF, 0x80, 0x00),
            intensity: 2.0,
            softness: 0.5,
            standing_height: 60.0,
            shadow_strength: 0.6,
            shadow_adjustment: Default::default(),
            kind: buzz_scene::LightKind::Sun {
                azimuth: 1.0,
                elevation: 1.2,
            },
        });
        sun.track = Some(track);
        scene.lights_mut().enabled = true;
        scene.lights_mut().lights.push(sun);

        let back = DocumentDto::from_scene(&scene)
            .to_scene()
            .expect("round trip");
        let restored = &back.lights().lights[0];
        assert_eq!(
            restored.track,
            scene.lights().lights[0].track,
            "the light track changed across a save"
        );
    }

    /// A document from before keyframed lights loads with static lights, so an
    /// older film is not suddenly animated.
    #[test]
    fn a_light_from_before_tracks_is_static() {
        let mut scene = Scene::default();
        let sun =
            buzz_scene::Light::new(buzz_scene::LightId(1), "Key", buzz_scene::LightKind::sun());
        scene.lights_mut().enabled = true;
        scene.lights_mut().lights.push(sun);

        let mut json = serde_json::to_value(DocumentDto::from_scene(&scene)).expect("serialise");
        // A version-20 file simply has no `track` on any light.
        if let Some(lights) = json["lights"]["lights"].as_array_mut() {
            for light in lights {
                light.as_object_mut().expect("a light").remove("track");
            }
        }
        let older: DocumentDto = serde_json::from_value(json).expect("read back");
        let back = older.to_scene().expect("to scene");
        assert!(
            back.lights().lights[0].track.is_none(),
            "a light with no track recorded must open static"
        );
    }

    /// What a light's shadows land on saves too, and a file from before the
    /// choice opens with them on the ground — which is what "the shadow of a
    /// character" has always meant, whatever the renderer used to draw.
    #[test]
    fn where_a_shadow_falls_survives_the_round_trip_and_defaults_to_the_ground() {
        let mut scene = Scene::default();
        scene.lights_mut().enabled = true;
        let mut sun =
            buzz_scene::Light::new(buzz_scene::LightId(1), "Key", buzz_scene::LightKind::sun());
        sun.fall = buzz_scene::ShadowFall::Wall;
        scene.lights_mut().lights.push(sun);

        let back = DocumentDto::from_scene(&scene)
            .to_scene()
            .expect("round trip");
        assert_eq!(back.lights().lights[0].fall, buzz_scene::ShadowFall::Wall);

        let mut json = serde_json::to_value(DocumentDto::from_scene(&scene)).expect("serialise");
        assert_eq!(
            json["lights"]["lights"][0]["fall"],
            serde_json::json!("wall")
        );
        for light in json["lights"]["lights"].as_array_mut().expect("lights") {
            light.as_object_mut().expect("a light").remove("fall");
        }
        let older: DocumentDto = serde_json::from_value(json).expect("read back");
        assert_eq!(
            older.to_scene().expect("to scene").lights().lights[0].fall,
            buzz_scene::ShadowFall::Ground,
            "a file from before the choice must open casting onto the ground"
        );
    }

    /// The edge mode saves, and a file written before it existed opens on the
    /// default — one set of bands round the figure.
    #[test]
    fn the_edge_mode_survives_the_round_trip_and_defaults_to_figure() {
        let mut scene = Scene::default();
        scene.lights_mut().enabled = true;
        scene.lights_mut().lights.push(buzz_scene::Light::new(
            buzz_scene::LightId(1),
            "Key",
            buzz_scene::LightKind::sun(),
        ));
        scene.lights_mut().edges = buzz_scene::EdgeMode::Off;

        let back = DocumentDto::from_scene(&scene)
            .to_scene()
            .expect("round trip");
        assert_eq!(
            back.lights().edges,
            buzz_scene::EdgeMode::Off,
            "the edges came back on across a save"
        );
        assert_eq!(
            back.lights().modelling,
            scene.lights().modelling,
            "the modelling strength changed across a save"
        );

        // Written by name, so the file says what it means and a mode added
        // later cannot renumber the ones already saved.
        let mut json = serde_json::to_value(DocumentDto::from_scene(&scene)).expect("serialise");
        assert_eq!(json["lights"]["edges"], serde_json::json!("off"));

        // A file from before the choice has no `edges` at all.
        json["lights"]
            .as_object_mut()
            .expect("the rig")
            .remove("edges");
        let older: DocumentDto = serde_json::from_value(json).expect("read back");
        assert_eq!(
            older.to_scene().expect("to scene").lights().edges,
            buzz_scene::EdgeMode::Figure,
            "a file from before the choice must open modelling its figures"
        );
    }

    /// **`docs/HARD_LIGHT_PLAN.md`, Stage A.** A file without `model` — every
    /// one of them before this stage — must load `Crescent`, the model those
    /// files were drawn against, and not the new `Form` default a brand-new
    /// document gets.
    #[test]
    fn a_file_without_a_model_loads_as_crescent() {
        let mut scene = Scene::default();
        scene.lights_mut().enabled = true;
        scene.lights_mut().lights.push(buzz_scene::Light::new(
            buzz_scene::LightId(1),
            "Key",
            buzz_scene::LightKind::sun(),
        ));
        scene.lights_mut().model = buzz_scene::ShadeModel::Form;

        let back = DocumentDto::from_scene(&scene)
            .to_scene()
            .expect("round trip");
        assert_eq!(
            back.lights().model,
            buzz_scene::ShadeModel::Form,
            "an explicit model must survive the round trip"
        );

        let mut json = serde_json::to_value(DocumentDto::from_scene(&scene)).expect("serialise");
        assert_eq!(json["lights"]["model"], serde_json::json!("form"));

        // A file from before Stage A has no `model` at all.
        json["lights"]
            .as_object_mut()
            .expect("the rig")
            .remove("model");
        let older: DocumentDto = serde_json::from_value(json).expect("read back");
        assert_eq!(
            older.to_scene().expect("to scene").lights().model,
            buzz_scene::ShadeModel::Crescent,
            "a file from before Stage A must open on the model it was drawn against"
        );
    }

    #[test]
    fn depth_sorting_survives_the_round_trip_and_defaults_off() {
        let scene = Scene::default();
        // Off by default and not written, so an untouched document is unchanged.
        let json = serde_json::to_value(DocumentDto::from_scene(&scene)).expect("serialise");
        assert!(
            json["stage"]
                .as_object()
                .expect("stage")
                .get("sort_by_depth")
                .is_none(),
            "a default document must not write sort_by_depth"
        );

        let mut on = Scene::default();
        on.stage_mut().sort_by_depth = true;
        let back = DocumentDto::from_scene(&on).to_scene().expect("round trip");
        assert!(back.stage().sort_by_depth);
    }

    /// **Hidden for editing** survives a save, and is not written for a layer
    /// that is not.
    #[test]
    fn a_layer_hidden_for_editing_survives_the_round_trip() {
        let mut scene = Scene::default();
        let id = scene.layers().iter().next().expect("a layer").id;
        let json = serde_json::to_string(&DocumentDto::from_scene(&scene)).expect("serialise");
        assert!(!json.contains("edit_hidden"), "not written when off");
        scene.update_layer(id, |l| l.edit_hidden = true);
        let back = DocumentDto::from_scene(&scene).to_scene().expect("round trip");
        assert!(back.layers().get(id).expect("the layer").edit_hidden);
    }

    /// **Auto Depth** is not written while off, and survives a save when on.
    #[test]
    fn auto_depth_survives_the_round_trip_and_defaults_off() {
        let json = serde_json::to_value(DocumentDto::from_scene(&Scene::default())).expect("serialise");
        assert!(json["stage"].as_object().expect("stage").get("auto_depth").is_none(), "a default document must not write auto_depth");
        let mut on = Scene::default();
        on.stage_mut().auto_depth = true;
        let back = DocumentDto::from_scene(&on).to_scene().expect("round trip");
        assert!(back.stage().auto_depth);
    }

    /// A whole turnaround survives, and each drawing stays at its own angle.
    #[test]
    fn a_multi_angle_turnaround_survives_the_round_trip() {
        use buzz_geom::Shape as _;
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().expect("a layer").id;
        let view = |id: u64| {
            std::sync::Arc::new(buzz_scene::Object::shape(
                buzz_scene::ObjectId(id),
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9),
                    Color::BLACK,
                ),
            ))
        };
        let front = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 20.0, 20.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a front");
        scene.update_object(front, |o| {
            o.turnaround.set(std::f64::consts::PI, view(101));
            o.turnaround.set(std::f64::consts::FRAC_PI_2, view(102));
            o.turnaround.set(-std::f64::consts::FRAC_PI_2, view(103));
        });

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        let (_, object) = back.find_object(front).expect("the front object");
        assert_eq!(object.turnaround.views().len(), 3, "all three came back");
        assert!(object.turnaround.back().is_some(), "including the back");

        // And each one is still the view at its own angle.
        let profile = object
            .turnaround
            .view_at(std::f64::consts::FRAC_PI_2)
            .expect("a profile");
        assert!(profile.1.abs() < 1e-9, "matched exactly, no turn left over");
    }

    /// **A plain back is still written the old way.** A document whose
    /// character has only a back view must not gain a `views` list it does not
    /// need — an older build reads it, and the file should not change.
    #[test]
    fn a_back_view_alone_writes_no_views_list() {
        use buzz_geom::Shape as _;
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().expect("a layer").id;
        let front = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 20.0, 20.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a front");
        scene.update_object(front, |o| {
            o.turnaround.set(
                std::f64::consts::PI,
                std::sync::Arc::new(buzz_scene::Object::shape(
                    buzz_scene::ObjectId(4242),
                    ShapeData::filled(
                        kurbo::Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9),
                        Color::BLACK,
                    ),
                )),
            );
        });

        let json = serde_json::to_string(&DocumentDto::from_scene(&scene)).unwrap();
        assert!(json.contains("\"reverse\""), "it still writes `reverse`");
        assert!(!json.contains("\"views\""), "and no `views` list");

        // Add a third angle and the list appears.
        scene.update_object(front, |o| {
            o.turnaround.set(
                std::f64::consts::FRAC_PI_2,
                std::sync::Arc::new(buzz_scene::Object::shape(
                    buzz_scene::ObjectId(4243),
                    ShapeData::filled(
                        kurbo::Rect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9),
                        Color::BLACK,
                    ),
                )),
            );
        });
        let json = serde_json::to_string(&DocumentDto::from_scene(&scene)).unwrap();
        assert!(json.contains("\"views\""), "now there is more than a back");
    }

    /// Text keeps its cut and its alignment; text that has neither writes
    /// neither, so an unchanged document does not grow.
    #[test]
    fn a_text_cut_and_alignment_survive_the_round_trip() {
        use buzz_geom::Shape as _;
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().expect("a layer").id;
        let id = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 20.0, 20.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a shape");
        scene.update_object_across(0, u32::MAX, id, |o| {
            o.text = Some(buzz_scene::TextData {
                style: buzz_scene::FontStyle::new(true, true),
                align: buzz_scene::TextAlign::Centre,
                ..buzz_scene::TextData::new("Hello", 36.0, None)
            });
        });

        let json = serde_json::to_string(&DocumentDto::from_scene(&scene)).unwrap();
        assert!(json.contains("centre"), "the alignment is written");

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        let text = back
            .find_object(id)
            .expect("the object")
            .1
            .text
            .clone()
            .expect("text");
        assert_eq!(text.style, buzz_scene::FontStyle::new(true, true));
        assert_eq!(text.align, buzz_scene::TextAlign::Centre);
    }

    /// Per-character styling runs survive the round trip, and a text object
    /// with none writes no `runs` key — an unchanged document does not grow.
    #[test]
    fn per_character_styling_runs_survive_the_round_trip() {
        use buzz_geom::Shape as _;
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().expect("a layer").id;
        let id = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 20.0, 20.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a shape");
        let run = buzz_scene::TextRun {
            start: 1,
            end: 3,
            bold: Some(true),
            italic: None,
            size: Some(60.0),
            color: Some(Color::from_rgba8(200, 30, 30, 255)),
            font: Some("Nirmala UI".to_string()),
        };
        scene.update_object_across(0, u32::MAX, id, |o| {
            o.text = Some(buzz_scene::TextData {
                runs: vec![run.clone()],
                ..buzz_scene::TextData::new("Hello", 36.0, None)
            });
        });

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        let text = back
            .find_object(id)
            .expect("the object")
            .1
            .text
            .clone()
            .expect("text");
        assert_eq!(text.runs, vec![run]);

        // A second text object with no runs writes no `runs` key for it.
        let plain_id = scene
            .add_shape(
                layer,
                ShapeData::filled(
                    kurbo::Rect::new(0.0, 0.0, 20.0, 20.0).to_path(1e-9),
                    Color::WHITE,
                ),
            )
            .expect("a shape");
        scene.update_object_across(0, u32::MAX, plain_id, |o| {
            o.text = Some(buzz_scene::TextData::new("Plain", 36.0, None));
        });
        let json = serde_json::to_string(&DocumentDto::from_scene(&scene)).unwrap();
        assert!(
            json.contains("\"Plain\"") && json.matches("\"runs\"").count() == 1,
            "only the object with a run should write the key"
        );
    }

    /// A procedural texture is stored as its recipe and baked again on the way
    /// back, so what returns is a texture rather than a picture of one.
    #[test]
    fn a_texture_recipe_survives_the_round_trip() {
        let mut scene = Scene::default();
        let recipe = buzz_scene::TextureRecipe {
            detail: 4,
            contrast: 1.5,
            ..buzz_scene::TextureRecipe::new(
                buzz_scene::TextureKind::Bricks,
                Color::from_rgb8(0x88, 0x33, 0x22),
                Color::from_rgb8(0xDD, 0xDD, 0xD0),
            )
        };
        let id = scene.next_image_id();
        let asset = buzz_scene::ImageAsset::from_recipe(id, "Wall", recipe, 64);
        let before = asset.pixels.clone();
        scene.images_mut().insert(asset);

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        let returned = back.images().get(id).expect("the texture came back");
        assert_eq!(returned.recipe, Some(recipe), "with its recipe");
        assert_eq!(returned.pixels, before, "and the same tile, baked again");
    }

    /// The shutter is what makes an export smear, so a file that lost it would
    /// come back rendering a different film.
    #[test]
    fn a_shutter_survives_the_round_trip() {
        let mut scene = Scene::default();
        {
            let cam = scene.camera_mut();
            cam.shutter = 0.5;
            cam.blur_samples = 24;
        }

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        assert!((back.camera().shutter - 0.5).abs() < 1e-9);
        assert_eq!(back.camera().blur_samples, 24);
        assert_eq!(
            back.camera().shutter_offsets().map(|o| o.len()),
            Some(24),
            "and it still asks for the same instants"
        );
    }

    /// The camera's own padlock (C1) must survive a save/load, the same as a
    /// layer's does, or a locked shot could be nudged the moment a file
    /// reopened.
    #[test]
    fn a_locked_camera_survives_the_round_trip() {
        let mut scene = Scene::default();
        {
            let cam = scene.camera_mut();
            cam.enabled = true;
            cam.locked = true;
        }

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        assert!(back.camera().locked);
    }

    /// Every file written before this existed has no `locked` key at all, and
    /// must load as an unlocked camera rather than failing to parse.
    #[test]
    fn a_camera_with_no_locked_key_loads_unlocked() {
        let mut scene = Scene::default();
        scene.camera_mut().aperture = 0.01; // so a camera is written at all
        let mut json = serde_json::to_value(DocumentDto::from_scene(&scene)).unwrap();
        let camera = json
            .get_mut("camera")
            .and_then(|c| c.as_object_mut())
            .expect("a camera was written");
        camera.remove("locked");

        let dto: DocumentDto = serde_json::from_value(json).unwrap();
        let back = dto.to_scene().unwrap();
        assert!(!back.camera().locked);
    }

    /// Every file written before version 35 has no shutter, and must go on
    /// meaning what it meant: a clean instant per frame.
    #[test]
    fn a_document_without_a_shutter_has_no_motion_blur() {
        let mut scene = Scene::default();
        scene.camera_mut().aperture = 0.01; // so a camera is written at all
        let mut json = serde_json::to_value(DocumentDto::from_scene(&scene)).unwrap();
        let camera = json
            .get_mut("camera")
            .and_then(|c| c.as_object_mut())
            .expect("a camera was written");
        camera.remove("shutter");
        camera.remove("blur_samples");

        let dto: DocumentDto = serde_json::from_value(json).unwrap();
        let back = dto.to_scene().unwrap();

        assert_eq!(back.camera().shutter, 0.0);
        assert!(back.camera().shutter_offsets().is_none());
        assert_eq!(
            back.camera().blur_samples,
            buzz_scene::camera_track::DEFAULT_BLUR_SAMPLES,
            "and gets a sensible count for when one is asked for"
        );
    }

    /// A hand-edited file must not be able to ask for a nonsense exposure.
    #[test]
    fn a_corrupt_shutter_loads_as_a_shut_one() {
        for bad in [-1.0, f64::NAN] {
            let mut scene = Scene::default();
            scene.camera_mut().aperture = 0.01;
            let mut json = serde_json::to_value(DocumentDto::from_scene(&scene)).unwrap();
            let camera = json
                .get_mut("camera")
                .and_then(|c| c.as_object_mut())
                .expect("a camera");
            camera.insert(
                "shutter".into(),
                serde_json::Number::from_f64(bad)
                    .map(serde_json::Value::Number)
                    // NaN has no JSON number, so it arrives as a string and is
                    // refused by serde before it can reach the model at all.
                    .unwrap_or(serde_json::Value::Null),
            );
            let Ok(dto) = serde_json::from_value::<DocumentDto>(json) else {
                continue;
            };
            let back = dto.to_scene().unwrap();
            assert_eq!(back.camera().shutter, 0.0, "for {bad}");
        }
    }

    /// A focus pull is animation: losing it on save would lose the shot's
    /// move, not just a setting.
    #[test]
    fn a_focus_pull_survives_the_round_trip() {
        let mut scene = Scene::default();
        {
            let cam = scene.camera_mut();
            cam.set_focus_key(buzz_scene::FocusKey {
                frame: 0,
                focus_depth: 600.0,
                aperture: 0.05,
            });
            cam.set_focus_key(buzz_scene::FocusKey {
                frame: 24,
                focus_depth: 0.0,
                aperture: 0.05,
            });
        }

        let back = DocumentDto::from_scene(&scene).to_scene().unwrap();
        let keys = back.camera().focus_keys();
        assert_eq!(keys.len(), 2, "both ends of the pull come back");
        assert_eq!(keys[0].frame, 0);
        assert!((keys[0].focus_depth - 600.0).abs() < 1e-9);
        assert_eq!(keys[1].frame, 24);
        assert!((keys[1].aperture - 0.05).abs() < 1e-9);
        // And it still reads as a pull, not as two stored numbers.
        assert_eq!(
            back.camera().dof_blur_at(0, 600.0),
            None,
            "sharp at the start"
        );
        assert!(
            back.camera().dof_blur_at(24, 600.0).is_some(),
            "soft at the end"
        );
    }

    /// Every file written before version 34 has no `focus_keys`, and must go on
    /// meaning exactly what it meant: a focus that never moves.
    #[test]
    fn a_document_without_focus_keys_keeps_its_static_focus() {
        let mut scene = Scene::default();
        {
            let cam = scene.camera_mut();
            cam.aperture = 0.03;
            cam.focus_depth = 250.0;
        }
        let mut json = serde_json::to_value(DocumentDto::from_scene(&scene)).unwrap();
        json.get_mut("camera")
            .and_then(|c| c.as_object_mut())
            .expect("a camera was written")
            .remove("focus_keys");

        let dto: DocumentDto = serde_json::from_value(json).unwrap();
        let back = dto.to_scene().unwrap();

        assert!(back.camera().focus_keys().is_empty(), "no pull");
        for frame in [0, 30, 900] {
            let lens = back.camera().focus_at(frame);
            assert!((lens.aperture - 0.03).abs() < 1e-9, "frame {frame}");
            assert!((lens.focus_depth - 250.0).abs() < 1e-9, "frame {frame}");
        }
    }

    #[test]
    fn camera_aperture_and_angles_survive_the_round_trip() {
        let mut scene = Scene::default();
        {
            let cam = scene.camera_mut();
            cam.enabled = true;
            cam.aperture = 0.03;
            cam.focus_depth = 250.0;
            cam.set_key(buzz_scene::CameraKey::new(
                0,
                buzz_geom::Point::new(10.0, 20.0),
            ));
            cam.save_angle("Wide", 0);
            cam.save_angle("Close", 0);
        }

        let back = DocumentDto::from_scene(&scene)
            .to_scene()
            .expect("round trip");
        assert!((back.camera().aperture - 0.03).abs() < 1e-9);
        assert!((back.camera().focus_depth - 250.0).abs() < 1e-9);
        assert_eq!(back.camera().angles.len(), 2);
        assert_eq!(
            back.camera().angle("Close").map(|a| a.name.as_str()),
            Some("Close")
        );
    }

    /// A nonsense value in a file cannot make a layer invisible.
    #[test]
    fn a_corrupt_transparency_is_clamped_rather_than_believed() {
        let mut scene = Scene::default();
        scene.add_layer("Odd", LayerKind::Normal);
        let dto = DocumentDto::from_scene(&scene);

        for (written, want) in [(-4.0, 0.0), (17.0, 1.0), (f64::NAN, 1.0)] {
            let mut json = serde_json::to_value(&dto).expect("serialise");
            for layer in json["layers"].as_array_mut().expect("layers") {
                let value = serde_json::Number::from_f64(written)
                    .map(serde_json::Value::Number)
                    // NaN has no JSON spelling; a null exercises the default.
                    .unwrap_or(serde_json::Value::Null);
                layer
                    .as_object_mut()
                    .expect("a layer")
                    .insert("alpha".into(), value);
            }
            let Ok(read): Result<DocumentDto, _> = serde_json::from_value(json) else {
                continue;
            };
            let back = read.to_scene().expect("to scene");
            for layer in back.layers().iter() {
                assert_eq!(layer.alpha, want, "{written} should have been clamped");
            }
        }
    }

    #[test]
    fn layer_effects_and_blend_survive_the_round_trip() {
        let mut scene = Scene::default();
        let id = scene.add_layer("EffectLayer", LayerKind::Normal);
        scene.update_layer(id, |l| {
            l.brightness = 0.35;
            l.tint = Color::from_rgb8(0xFF, 0x80, 0x40);
            l.tint_amount = 0.75;
            l.blend = buzz_scene::Blend::Multiply;
        });

        let back = DocumentDto::from_scene(&scene)
            .to_scene()
            .expect("round trip");
        let back_layer = back
            .layers()
            .iter()
            .find(|l| l.name == "EffectLayer")
            .expect("layer exists");
        assert!((back_layer.brightness - 0.35).abs() < 1e-6);
        assert_eq!(back_layer.tint, Color::from_rgb8(0xFF, 0x80, 0x40));
        assert!((back_layer.tint_amount - 0.75).abs() < 1e-6);
        assert_eq!(back_layer.blend, buzz_scene::Blend::Multiply);
    }
}

/// Scenes with a rig keyed many times, shared by the tests that care how much
/// a keyframe costs on disk.
#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use buzz_geom::{Point, Shape as _};

    /// One rig on one layer, keyed every second frame `keys` times.
    ///
    /// The rig has a heavy skinned part (`points` path points, so its weights
    /// are heavy too) and a light rigid one, and every key is made the way
    /// `perform` makes it: the object cloned and re-posed, so the parts are
    /// the very same allocations in every key. Halfway through, the light
    /// part is swapped for a differently coloured one, as a mouth swap would.
    pub(crate) fn keyed_rig_scene(keys: u32, points: usize) -> Scene {
        let mut scene = Scene::empty();
        let layer = scene.add_layer("Character", LayerKind::Normal);

        let mut armature = buzz_rig::Armature::new(Point::new(0.0, 0.0));
        armature.push(buzz_rig::Bone::new("hips", None, 60.0, 0.0));
        armature.push(buzz_rig::Bone::new("arm", Some(0), 40.0, 0.5));
        let mut rig = buzz_scene::ArmatureData::new(armature);

        let mut path = BezPath::new();
        path.move_to(Point::new(0.0, 0.0));
        for i in 0..points {
            path.line_to(Point::new(i as f64 * 1.25, ((i * 37) % 64) as f64 * 0.5));
        }
        path.close_path();
        // Weights set by hand, to numbers that are exact in binary: a skin
        // computed by `bind_shape` holds long fractions that JSON can carry
        // only to the last bit or so, which would make an exact-equality test
        // about the number parser rather than about the format.
        rig.parts.push(buzz_scene::RigPart {
            artwork: Arc::new(Object::shape(
                ObjectId(50),
                ShapeData::filled(path, Color::from_rgb8(0x88, 0x44, 0x22)),
            )),
            binding: buzz_scene::RigBinding::Skin(buzz_rig::SkinBinding {
                points: (0..=points)
                    .map(|i| {
                        let near = 0.25 * (i % 4) as f64;
                        vec![(0, 1.0 - near), (1, near)]
                    })
                    .collect(),
            }),
        });
        rig.bind_rigid(Arc::new(light_part(Color::WHITE)), 1);

        scene.add_object(
            layer,
            Object {
                id: ObjectId(60),
                name: Some("Rig".into()),
                transform: Affine::translate((5.0, 5.0)),
                kind: ObjectKind::Armature(rig),
                locked: false,
                visible: true,
                filters: Vec::new(),
                blend: Default::default(),
                spatial: Default::default(),
                pivot: None,
                modifiers: Vec::new(),
                text: None,
                turnaround: Default::default(),
                drawing_object: false,
                brush: None,
            },
        );

        scene.update_layer(layer, |l| {
            if l.frames.length() <= keys * 2 {
                l.frames.insert_frame(keys * 2);
            }
        });
        for k in 0..keys {
            let frame = k * 2;
            scene.ensure_keyframe(layer, frame);
            scene.update_object_at(frame, ObjectId(60), |object| {
                let ObjectKind::Armature(rig) = &mut object.kind else {
                    return;
                };
                rig.armature.set_pose(&[0.0, 0.125 * k as f64]);
                if k == keys / 2 {
                    rig.parts[1].artwork = Arc::new(light_part(Color::from_rgb8(0xCC, 0x22, 0x22)));
                }
            });
        }
        scene
    }

    /// The document as the version-45 writer wrote it: every armature carries
    /// its parts in full and there is no table. Built from the typed DTO, so
    /// the field order and omissions are exactly the old struct's.
    pub(crate) fn as_version_45(mut dto: DocumentDto) -> DocumentDto {
        fn inline(object: &mut ObjectDto, table: &[RigPartDto]) {
            match &mut object.kind {
                ObjectKindDto::Armature {
                    parts, part_refs, ..
                } => {
                    for slot in std::mem::take(part_refs) {
                        let mut part = table[slot as usize].clone();
                        inline(&mut part.artwork, table);
                        parts.push(part);
                    }
                }
                ObjectKindDto::Group { children } => {
                    children.iter_mut().for_each(|c| inline(c, table))
                }
                _ => {}
            }
        }
        fn layers(layers: &mut [LayerDto], table: &[RigPartDto]) {
            for layer in layers {
                for key in &mut layer.keyframes {
                    key.objects.iter_mut().for_each(|o| inline(o, table));
                }
            }
        }
        let table = std::mem::take(&mut dto.rig_parts);
        layers(&mut dto.layers, &table);
        for symbol in &mut dto.library.symbols {
            layers(&mut symbol.layers, &table);
        }
        dto.format_version = 45;
        dto
    }

    fn light_part(colour: Color) -> Object {
        Object::shape(
            ObjectId(51),
            ShapeData::filled(
                kurbo::Rect::new(190.0, 90.0, 210.0, 110.0).to_path(1e-9),
                colour,
            ),
        )
    }
}

/// A rig keyed many times is written once, however many keys hold it.
#[cfg(test)]
mod rig_part_table_tests {
    use super::test_support::keyed_rig_scene;
    use super::*;

    /// Every layer of the scene, stage first and then the symbols, as plain
    /// values to compare.
    fn layers_of(scene: &Scene) -> Vec<Layer> {
        let mut out: Vec<Layer> = scene.stage_layers().iter().map(|l| (**l).clone()).collect();
        for symbol in scene.library().iter() {
            out.extend(symbol.layers.iter().map(|l| (**l).clone()));
        }
        out
    }

    fn json_of(scene: &Scene) -> String {
        serde_json::to_string(&DocumentDto::from_scene(scene)).expect("serialise")
    }

    fn read(json: &str) -> Scene {
        serde_json::from_str::<DocumentDto>(json)
            .expect("deserialise")
            .to_scene()
            .expect("to scene")
    }

    /// Saving the loaded scene writes the same layers, library and part table
    /// as saving the original did: nothing was lost or reordered on the way.
    /// (Not the whole document: a loaded scene gains the default palette.)
    fn assert_same_written_artwork(original: &Scene, loaded: &Scene) {
        let written = |scene: &Scene| {
            let dto = DocumentDto::from_scene(scene);
            (
                serde_json::to_string(&dto.layers).unwrap(),
                serde_json::to_string(&dto.library).unwrap(),
                serde_json::to_string(&dto.rig_parts).unwrap(),
                dto.max_id,
            )
        };
        let (a, b) = (written(original), written(loaded));
        assert_eq!(a.0, b.0, "the layers were written differently");
        assert_eq!(a.1, b.1, "the library was written differently");
        assert_eq!(a.2, b.2, "the part table was written differently");
        assert_eq!(a.3, b.3);
    }

    /// The artwork of one part of the one rig, in every key that holds it.
    fn artworks(scene: &Scene, part: usize) -> Vec<Arc<Object>> {
        let layer = scene.stage_layers().iter().next().expect("the layer");
        layer
            .frames
            .keyframes()
            .iter()
            .flat_map(|k| k.objects.iter())
            .filter_map(|o| match &o.kind {
                ObjectKind::Armature(rig) => Some(rig.parts[part].artwork.clone()),
                _ => None,
            })
            .collect()
    }

    /// **The point of the change.** Forty keys of one rig cost one copy of its
    /// artwork plus forty small poses, not forty copies of the artwork.
    #[test]
    fn a_rig_keyed_forty_times_writes_its_artwork_once() {
        let one = DocumentDto::from_scene(&keyed_rig_scene(1, 2000));
        let forty_scene = keyed_rig_scene(40, 2000);
        let forty = DocumentDto::from_scene(&forty_scene);

        // Three distinct parts: the heavy skinned one, and the light one in
        // its two colours.
        assert_eq!(one.rig_parts.len(), 2);
        assert_eq!(forty.rig_parts.len(), 3);

        let heavy = serde_json::to_string(&one.rig_parts[0]).unwrap().len();
        let json_one = serde_json::to_string(&one).unwrap().len();
        let json_forty = serde_json::to_string(&forty).unwrap().len();
        let per_key = (json_forty - json_one) / 39;
        assert!(heavy > 30_000, "the heavy part should be heavy: {heavy}");
        assert!(
            per_key * 10 < heavy,
            "each extra key costs {per_key} bytes against {heavy} for the artwork"
        );
        // And in absolute terms: the whole forty-key document is a small
        // multiple of one copy of the artwork, where it was forty times it.
        assert!(
            json_forty < heavy * 3,
            "{json_forty} bytes for forty keys of a {heavy} byte rig"
        );

        // No key carries a part in full.
        let value = serde_json::to_value(&forty).unwrap();
        fn count_inline_parts(v: &serde_json::Value) -> usize {
            match v {
                serde_json::Value::Object(map) => {
                    let here = map
                        .get("kind")
                        .and_then(|k| k.as_object())
                        .filter(|k| k.get("type").and_then(|t| t.as_str()) == Some("armature"))
                        .map(|k| k.contains_key("parts") as usize)
                        .unwrap_or(0);
                    here + map.values().map(count_inline_parts).sum::<usize>()
                }
                serde_json::Value::Array(items) => items.iter().map(count_inline_parts).sum(),
                _ => 0,
            }
        }
        assert_eq!(count_inline_parts(&value["layers"]), 0);
    }

    /// Save, load: the scene comes back equal, key for key.
    #[test]
    fn a_rig_keyed_many_times_round_trips_exactly() {
        let scene = keyed_rig_scene(40, 200);
        let json = json_of(&scene);
        let back = read(&json);

        assert_eq!(layers_of(&back), layers_of(&scene), "the layers differ");
        assert_same_written_artwork(&scene, &back);

        // The pose is per key, so it must be per key coming back too.
        let layer = back.stage_layers().iter().next().unwrap();
        let angles: Vec<f64> = layer
            .frames
            .keyframes()
            .iter()
            .filter_map(|k| match &k.objects[0].kind {
                ObjectKind::Armature(rig) => Some(rig.armature.bones[1].angle),
                _ => None,
            })
            .collect();
        assert_eq!(angles.len(), 40);
        for (k, angle) in angles.iter().enumerate() {
            assert_eq!(*angle, 0.125 * k as f64, "key {k} lost its pose");
        }
    }

    /// Keys that read the same slot share the one allocation in memory too, so
    /// opening the file does not bring the duplication back.
    #[test]
    fn keys_reading_one_slot_share_its_artwork_in_memory() {
        let back = read(&json_of(&keyed_rig_scene(40, 200)));
        let heavy = artworks(&back, 0);
        assert_eq!(heavy.len(), 40);
        assert!(heavy.iter().all(|a| Arc::ptr_eq(a, &heavy[0])));
        // The light part has two versions, and each is shared by its keys.
        let light = artworks(&back, 1);
        let mut distinct: Vec<&Arc<Object>> = Vec::new();
        for a in &light {
            if !distinct.iter().any(|d| Arc::ptr_eq(d, a)) {
                distinct.push(a);
            }
        }
        assert_eq!(distinct.len(), 2);
    }

    /// Parts that are equal but were allocated separately (a rig pasted
    /// twice, a document opened from an older file) are still one slot.
    #[test]
    fn equal_parts_in_separate_allocations_share_a_slot() {
        let mut scene = keyed_rig_scene(10, 50);
        let baseline = DocumentDto::from_scene(&scene).rig_parts.len();

        // Replace each key's parts by deep copies, each in its own allocation.
        for k in 0..10u32 {
            scene.update_object_at(k * 2, ObjectId(60), |object| {
                if let ObjectKind::Armature(rig) = &mut object.kind {
                    for part in &mut rig.parts {
                        part.artwork = Arc::new((*part.artwork).clone());
                    }
                }
            });
        }
        let dto = DocumentDto::from_scene(&scene);
        assert_eq!(dto.rig_parts.len(), baseline, "copies got slots of their own");
        assert_eq!(layers_of(&read(&json_of(&scene))), layers_of(&scene));
    }

    /// A part that differs in anything at all gets a slot of its own.
    #[test]
    fn parts_that_differ_do_not_share_a_slot() {
        let mut scene = keyed_rig_scene(6, 20);
        let before = DocumentDto::from_scene(&scene).rig_parts.len();
        scene.update_object_at(0, ObjectId(60), |object| {
            if let ObjectKind::Armature(rig) = &mut object.kind {
                // Same artwork, a different bone: the binding differs.
                rig.parts[1].binding = buzz_scene::RigBinding::Rigid(0);
            }
        });
        let dto = DocumentDto::from_scene(&scene);
        assert_eq!(dto.rig_parts.len(), before + 1);
        assert_eq!(layers_of(&read(&json_of(&scene))), layers_of(&scene));
    }

    /// A rig inside a symbol, and a rig inside a rig, are pooled too.
    #[test]
    fn rigs_in_symbols_and_rigs_inside_rigs_round_trip() {
        let mut scene = keyed_rig_scene(5, 30);
        let inner = scene
            .stage_layers()
            .iter()
            .next()
            .unwrap()
            .frames
            .keyframes()[0]
            .objects[0]
            .clone();

        // The rig again, as the artwork of one part of a second rig.
        let mut outer = buzz_scene::ArmatureData::new({
            let mut a = buzz_rig::Armature::new(buzz_geom::Point::new(0.0, 0.0));
            a.push(buzz_rig::Bone::new("root", None, 10.0, 0.0));
            a
        });
        outer.bind_rigid(inner.clone(), 0);

        let symbol = scene.add_symbol("Holder", buzz_scene::SymbolKind::MovieClip, None);
        let symbol_layer = scene.library().get(symbol).unwrap().layers.iter().next().unwrap().id;
        let outer_object = Object {
            id: ObjectId(900),
            name: None,
            transform: Affine::IDENTITY,
            kind: ObjectKind::Armature(outer),
            locked: false,
            visible: true,
            filters: Vec::new(),
            blend: Default::default(),
            spatial: Default::default(),
            pivot: None,
            modifiers: Vec::new(),
            text: None,
            turnaround: Default::default(),
            drawing_object: false,
            brush: None,
        };
        scene.library_mut().update(symbol, |s| {
            s.layers.update(symbol_layer, |l| {
                l.push_object_at(0, Arc::new(outer_object));
            });
        });

        let json = json_of(&scene);
        let dto: DocumentDto = serde_json::from_str(&json).unwrap();
        // The inner rig's parts come before the part that holds the inner rig.
        let holder = dto
            .rig_parts
            .iter()
            .position(|p| matches!(&p.artwork.kind, ObjectKindDto::Armature { .. }))
            .expect("a part that is itself a rig");
        assert!(holder >= 2, "the inner parts must have earlier slots");
        let back = read(&json);
        assert_eq!(layers_of(&back), layers_of(&scene));
        assert_same_written_artwork(&scene, &back);
    }

    // -- older files ----------------------------------------------------------

    /// Written by the version-45 writer, before the table existed: every key
    /// carries its parts in full. It must still load, and be the same scene.
    ///
    /// The fixture's layout was checked byte for byte against a file the
    /// version-45 writer itself wrote of the same scene (with weights from
    /// `bind_shape`); the weights here are set to exact numbers so that
    /// equality is about the layout and not the last bit of a float parse.
    #[test]
    fn a_version_45_file_with_parts_written_in_every_key_still_loads() {
        let json = include_str!("../tests/fixtures/rig_keyed_v45.json");
        assert!(json.contains("\"parts\""), "the fixture is not the old layout");
        assert!(!json.contains("rig_parts") && !json.contains("part_refs"));

        let loaded = read(json);
        assert_eq!(layers_of(&loaded), layers_of(&keyed_rig_scene(4, 4)));

        // And saving it again moves it to the new layout without changing it.
        let resaved = json_of(&loaded);
        assert!(resaved.contains("rig_parts"));
        assert!(resaved.len() < json.len());
        assert_eq!(layers_of(&read(&resaved)), layers_of(&loaded));
    }

    /// A forty-key file in the old layout loads, and saving it again shrinks
    /// it by the factor the table is for, without changing the scene.
    #[test]
    fn an_old_layout_file_with_many_keys_shrinks_when_it_is_saved_again() {
        let scene = keyed_rig_scene(40, 500);
        let old = serde_json::to_string(&test_support::as_version_45(
            DocumentDto::from_scene(&scene),
        ))
        .unwrap();
        assert!(old.contains("\"parts\"") && !old.contains("part_refs"));

        let loaded = read(&old);
        assert_eq!(layers_of(&loaded), layers_of(&scene));

        let resaved = json_of(&loaded);
        assert!(
            resaved.len() * 8 < old.len(),
            "{} bytes became {} bytes",
            old.len(),
            resaved.len()
        );
        // Matched by content: the copies the old file held in separate
        // allocations came back down to the three distinct parts.
        let table = DocumentDto::from_scene(&loaded).rig_parts.len();
        assert_eq!(table, 3);
        assert_eq!(layers_of(&read(&resaved)), layers_of(&scene));
    }

    /// An older file with parts in full and a table in the same document (a
    /// hand merge, or a later build writing both) loads both kinds.
    #[test]
    fn inline_parts_and_table_parts_can_share_a_document() {
        let scene = keyed_rig_scene(3, 10);
        let mut value = serde_json::to_value(DocumentDto::from_scene(&scene)).unwrap();
        // Turn the first key's refs back into inline parts, leave the rest.
        let table = value["rig_parts"].clone();
        let kind = &mut value["layers"][0]["keyframes"][0]["objects"][0]["kind"];
        let refs: Vec<usize> = kind["part_refs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r.as_u64().unwrap() as usize)
            .collect();
        kind.as_object_mut().unwrap().remove("part_refs");
        kind["parts"] = serde_json::Value::Array(refs.iter().map(|&r| table[r].clone()).collect());

        let back = read(&value.to_string());
        assert_eq!(layers_of(&back), layers_of(&scene));
    }

    /// A slot that is not in the table is refused in words, not a panic.
    #[test]
    fn a_part_ref_outside_the_table_is_refused() {
        let scene = keyed_rig_scene(2, 10);
        let mut value = serde_json::to_value(DocumentDto::from_scene(&scene)).unwrap();
        value["layers"][0]["keyframes"][0]["objects"][0]["kind"]["part_refs"] =
            serde_json::json!([0, 99]);
        let dto: DocumentDto = serde_json::from_value(value).unwrap();
        match dto.to_scene() {
            Err(SerialError::Unsupported(message)) => assert!(message.contains("99"), "{message}"),
            other => panic!("expected a refusal, got {:?}", other.map(|_| "a scene")),
        }
    }

    /// A table slot may refer only backwards, so a file whose slot refers to
    /// itself cannot send the loader round in a circle.
    #[test]
    fn a_table_slot_that_refers_to_itself_is_refused() {
        let scene = keyed_rig_scene(2, 10);
        let mut value = serde_json::to_value(DocumentDto::from_scene(&scene)).unwrap();
        // A part whose artwork is a rig that names slot 0 — itself.
        let mut part = value["rig_parts"][0].clone();
        part["artwork"]["kind"] = serde_json::json!({
            "type": "armature", "root": [0, 0], "bones": [], "part_refs": [0]
        });
        value["rig_parts"] = serde_json::json!([part]);
        let dto: DocumentDto = serde_json::from_value(value).unwrap();
        assert!(matches!(dto.to_scene(), Err(SerialError::Unsupported(_))));
    }

    /// A document with no rig writes no table at all.
    #[test]
    fn a_document_with_no_rig_writes_no_table() {
        let mut scene = Scene::empty();
        scene.add_layer("Plain", LayerKind::Normal);
        let value = serde_json::to_value(DocumentDto::from_scene(&scene)).unwrap();
        assert!(value.get("rig_parts").is_none());
    }
}
