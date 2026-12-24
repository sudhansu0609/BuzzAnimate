//! The timeline panel.
//!
//! Layer rows on the left, a frame grid on the right, sharing a vertical
//! scroll. The grid uses Animate's drawing conventions exactly, because they
//! are how an animator reads a timeline at a glance:
//!
//! | Drawn | Meaning |
//! |---|---|
//! | Filled circle | Keyframe with artwork |
//! | Hollow circle | Blank keyframe |
//! | Shaded cell | Continues the keyframe before it |
//! | Hollow rectangle | Last frame of a span |
//! | Empty cell | The layer does not reach here |

use buzz_scene::{FrameKind, LayerId, LayerKind, Light, LightId, LoopRegion, MAX_REPEATS, Scene};
use egui::{Align2, Color32, FontId, Sense, Shape, Stroke, StrokeKind, Ui};

use crate::theme::{Metrics, Palette, Tokens};

/// What the user did in the timeline.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct TimelineResponse {
    /// **Right-click ▸ Mood ▸ `<mood>`** on a character's frames: the mood's
    /// name (`buzz_act::mood::Mood::name`), set over the selected frames.
    pub set_mood: Option<String>,
    /// Right-click ▸ Mood ▸ Character Traits…: open the traits of the
    /// character whose frames are selected.
    pub edit_traits: bool,
    /// The playhead was moved here.
    pub scrub_to: Option<u32>,
    /// The camera row was clicked: select the camera, as Animate does when you
    /// click its layer.
    pub select_camera: bool,
    /// The camera row's eye switch was clicked — the same on/off `Command::ToggleCamera`
    /// raises from the layer-tools strip. C1.
    pub toggle_camera: bool,
    /// The camera row's padlock switch was clicked. C1.
    pub toggle_camera_lock: bool,
    /// The Shadow row was clicked: its shadows are what Properties shows and
    /// what the frame commands key (user 2026-11-28).
    pub select_shadow: bool,
    /// Frames picked on the Shadow row — a click, a drag along it, or a
    /// Shift+click from the frame already picked: `(first, last)`.
    pub select_shadow_cells: Option<(u32, u32)>,
    /// The picked run of Shadow keys was dragged sideways: `(first, last,
    /// delta, copy)` — moved by `delta` whole frames, or copied with Alt held.
    pub move_shadow_keys: Option<(u32, u32, i32, bool)>,
    /// The Shadow row's eye: shadows drawn or not.
    pub toggle_shadow_eye: bool,
    /// The Shadow row's padlock.
    pub toggle_shadow_lock: bool,
    /// A layer row was clicked.
    pub select_layer: Option<LayerId>,
    /// Multiple layers were selected (e.g. from vertical drag across frames on a column).
    pub select_layers: Option<Vec<LayerId>>,
    /// I1: the range anchor should move to this layer — a plain click or a
    /// Ctrl/Cmd+click, either of which becomes what the *next* Shift+click
    /// sweeps from. `None` when the click was a Shift+click, which sweeps
    /// from the existing anchor and leaves it where it was.
    pub set_range_anchor: Option<LayerId>,
    /// I2: a folder's disclosure triangle was clicked — collapse it if it was
    /// expanded, expand it if it was collapsed.
    pub toggle_collapsed: Option<LayerId>,
    /// **Rename a layer**: double-click its name (or Rename Layer in its menu),
    /// type, Enter or click away.
    pub rename_layer: Option<(LayerId, String)>,
    /// The exact rectangular region selected in the frame grid.
    pub select_cells: Option<crate::TimelineSelection>,
    /// The frame selection was dragged somewhere new: move it there (or copy
    /// it, with Alt), along its rows and onto other layers. See
    /// `docs/TIMELINE_FRAME_MOVE_PLAN.md` M3 and M6.
    pub move_frames: Option<MoveFrames>,
    /// A layer was dragged to a new position in the layer stack: (layer_to_move, to_index).
    ///
    /// Superseded by [`Self::move_layer`] for the timeline's own name-column
    /// drag (F1), which carries a folder as well as a row; kept for any other
    /// producer that only ever meant a plain reorder.
    pub reorder_layer: Option<(LayerId, usize)>,
    /// A layer — and everything filed under it — was dragged to a new row
    /// and parent folder: `(layer_to_move, to_index, new_parent)`. F1. See
    /// [`buzz_scene::LayerStack::move_to`].
    pub move_layer: Option<(LayerId, usize, Option<LayerId>)>,
    /// A light's channel was clicked: make it the selected light.
    pub select_light: Option<LightId>,
    /// Frames picked on a light's row — a click, a drag along it, or a
    /// Shift+click from the frame already picked: `(light, first, last)`.
    pub select_light_cells: Option<(LightId, u32, u32)>,
    /// A light's row was dragged to a new place in the layer stack: directly
    /// above this layer, or (`None`) at the top. See `Scene::place_light`.
    pub place_light: Option<(LightId, Option<LayerId>)>,
    /// A light row's eye (switch it on or off) or padlock was clicked, or the
    /// same picked from its menu — a layer's switches, for a light.
    pub toggle_light: Option<(LightId, crate::panels::LayerIcon)>,
    /// A light was renamed on its row.
    pub rename_light: Option<(LightId, String)>,
    /// Duplicate Light, from its row's menu.
    pub duplicate_light: Option<LightId>,
    /// Delete Light, from its row's menu.
    pub delete_light: Option<LightId>,
    /// The parenting view was switched on or off.
    pub toggle_parenting: bool,
    /// The depth view was switched on or off.
    pub toggle_depth: bool,
    /// A layer's depth was dragged in the depth view.
    pub set_depth: Option<(LayerId, f64)>,
    /// A parent link was made or broken in the parenting view: the child, and
    /// the layer it should now follow (`None` to detach it).
    pub set_follows: Option<(LayerId, Option<LayerId>)>,
    /// One of the three switches beside a layer's name was clicked.
    ///
    /// The timeline carries Animate's eye, padlock and outline columns beside
    /// its layer names, and they are the same three switches the Layers panel
    /// draws — the same painted icons, the same words, and the same edit. Two
    /// places to reach them, one meaning.
    pub toggle_layer: Option<(LayerId, crate::panels::LayerIcon)>,
    /// A column heading above the layers was clicked: flip that switch on
    /// **every** layer at once — Animate's show/hide-all, lock-all, outline-all.
    pub toggle_all: Option<crate::panels::LayerIcon>,
    /// A highlight colour was set (`Some`) or cleared (`None`, "Remove
    /// Highlight") on every layer named here — Animate's Highlight Layer.
    /// One entry for a single layer's own "Highlight" submenu; every
    /// selected layer for "Highlight Selected Layers". H2.
    pub set_highlight: Option<(Vec<LayerId>, Option<peniko::Color>)>,
    /// Layers whose kind changes, and whether to lock them — Animate's
    /// right-click **Mask**: the layer becomes a mask, the one under it is
    /// masked by it, and both are locked so the mask shows at once.
    pub set_kinds: Option<Vec<(LayerId, buzz_scene::LayerKind, bool)>>,
    /// A frame operation was requested.
    pub action: Option<FrameAction>,
    /// A tween was created or removed from the frame menu.
    pub tween: Option<TweenRequest>,
    pub toggle_play: bool,
    pub toggle_onion: bool,
    pub toggle_auto_keyframe: bool,
    pub toggle_edit_multiple: bool,
    /// The onion markers were changed: frames before, frames after.
    pub set_onion_range: Option<(u32, u32)>,
    pub go_to_start: bool,
    pub go_to_end: bool,
    pub step: i64,
    /// The looping section was changed. Carries the whole region rather than a
    /// delta, so one undo step covers whatever the user just did to it.
    pub set_loop: Option<LoopRegion>,
    /// The document was made longer or shorter, in frames.
    pub set_frame_count: Option<u32>,
    /// A command raised by the timeline's own buttons — the layer tools under
    /// the layer names. Carried as a command so it runs through the same path
    /// as the menu item and the shortcut, undo included.
    pub command: Option<crate::Command>,
    /// The talk range at this index of [`TimelineState::talk_ranges`] was
    /// removed from the ruler's right-click menu.
    pub remove_talk_range: Option<usize>,
    /// The talk range being marked was started over at the playhead
    /// (`Some(true)`, Start Here) or let go of (`Some(false)`, ✕ or a
    /// right-click on End Range).
    pub restart_talk_range: Option<bool>,
    /// The frame cells were made wider or narrower.
    ///
    /// Not undoable, and deliberately: how big the timeline is drawn is not a
    /// change to the film, and having it in the undo history would mean Ctrl+Z
    /// after a zoom undid the zoom rather than the last edit.
    pub set_frame_width: Option<f32>,
    /// The rows were made taller or shorter.
    pub set_row_scale: Option<f32>,
    /// L1: the layer filter was changed (the dropdown, or "N hidden" → All).
    pub set_layer_filter: Option<LayerFilter>,
    /// L1: the layer search text was edited.
    pub set_layer_search: Option<String>,
    /// L1: the Compact toggle was clicked — rows to 60 % and back.
    pub toggle_compact: bool,
    /// L3: the Focus toggle was clicked (`Workspace::focus_folders`).
    pub toggle_focus_folders: bool,
    /// K2: the Protect Other Keyframes lock was clicked.
    pub toggle_protect_keyframes: bool,
    /// The Edit Frames on Locked Layers toggle was clicked.
    pub toggle_frames_on_locked_layers: bool,
    /// K2: a Protect scope was picked from the dropdown beside the lock.
    pub set_protect_scope: Option<buzz_scene::ProtectScope>,
}

/// Frame operations, matching Animate's shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameAction {
    /// F5
    InsertFrame,
    /// Shift+F5
    RemoveFrame,
    /// F6
    InsertKeyframe,
    /// F7
    InsertBlankKeyframe,
    /// Shift+F6
    ClearKeyframe,
}

impl FrameAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::InsertFrame => "Insert Frame",
            Self::RemoveFrame => "Remove Frame",
            Self::InsertKeyframe => "Insert Keyframe",
            Self::InsertBlankKeyframe => "Insert Blank Keyframe",
            Self::ClearKeyframe => "Clear Keyframe",
        }
    }

    pub fn shortcut_text(self) -> &'static str {
        match self {
            Self::InsertFrame => "F5",
            Self::RemoveFrame => "Shift+F5",
            Self::InsertKeyframe => "F6",
            Self::InsertBlankKeyframe => "F7",
            Self::ClearKeyframe => "Shift+F6",
        }
    }
}

/// A tween asked for from the frame menu.
///
/// Kept separate from [`crate::Command`] for the same reason [`FrameAction`]
/// is: the panel describes what the user did to a frame, and the shell decides
/// which command that becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TweenRequest {
    Motion,
    Shape,
    Classic,
    Remove,
}

impl TweenRequest {
    pub fn label(self) -> &'static str {
        match self {
            Self::Motion => "Create Motion Tween",
            Self::Shape => "Create Shape Tween",
            Self::Classic => "Create Classic Tween",
            Self::Remove => "Remove Tween",
        }
    }
}

/// State of an active vertical drag across frames on a column.
#[derive(Clone, Copy, Debug, Default)]
struct FrameVerticalDrag {
    start_y: f32,
    /// Where the press was, in frames from frame 0's left edge (fractional): the drag keeps to
    /// `start_frame`'s column until the pointer is a whole cell away from it, so a drag straight
    /// down that wobbles a pixel or two sideways selects one column, not two.
    start_at: f32,
    start_frame: u32,
    current_frame: u32,
    anchor_layer: Option<LayerId>,
}

/// Where a dragged frame selection should land: [`TimelineResponse::move_frames`].
/// See `docs/TIMELINE_FRAME_MOVE_PLAN.md` M3 and M6.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MoveFrames {
    /// The frame the selection's first frame lands on.
    pub to: u32,
    /// Layer rows down the timeline (negative: up) — onto other layers.
    pub rows: i32,
    /// Alt was held on release: copy, leaving the source as it was.
    pub copy: bool,
}

/// Temp-data key, with a [`LayerId`], of a drawn layer row's geometry:
/// `(row rect, x of frame 0's left edge, cell width)`. Recorded every frame a
/// row is drawn so a headless test can press on a given frame cell.
pub const ROW_GEOMETRY: &str = "timeline-row-geometry";
/// The camera row's rect, stored for tests that drive it with pointer events.
pub(crate) const CAMERA_ROW_RECT: &str = "timeline-camera-row-rect";
/// The Shadow row's rect, stored for tests that drive it with pointer events.
pub(crate) const SHADOW_ROW_RECT: &str = "timeline-shadow-row-rect";
/// The layer rows painted in the current pass, stamped with it. A row's
/// [`ROW_GEOMETRY`] outlives the row being on screen, so whatever asks "which
/// rows are in view now" reads this rather than trusting a stale rectangle.
pub const ROWS_DRAWN: &str = "timeline-rows-drawn";

/// Temp-data key of the [`FrameMoveDrag`] in progress.
const FRAME_MOVE_DRAG: &str = "timeline_frame_move_drag";

/// State of a **frame move drag**: a press inside the frame selection,
/// dragged — Animate's way of moving frames. Kept apart from
/// [`FrameVerticalDrag`], which is the selection rectangle.
#[derive(Clone, Copy, Debug)]
struct FrameMoveDrag {
    /// The frame the button went down on.
    press_frame: u32,
    /// The frame under the pointer now.
    current_frame: u32,
    /// The row the button went down on.
    press_layer: LayerId,
    /// The selection's first frame, which `to` is measured from.
    first_frame: u32,
    /// Layer rows between the press and the row under the pointer, kept
    /// while the pointer crosses a light row or a gap.
    rows: i32,
}

impl FrameMoveDrag {
    /// The frame the selection's first frame would land on: moved by the
    /// pointer's offset, never before frame 0.
    fn destination(&self) -> u32 {
        let offset = self.current_frame as i64 - self.press_frame as i64;
        (self.first_frame as i64 + offset).max(0) as u32
    }
}

/// The timeline's layer rows, in display order — top to bottom, skipping a
/// row folded away inside a collapsed folder or hidden by the layer filter
/// (L1). The rows a frame drag counts.
fn display_rows(scene: &Scene, filter: &RowFilter) -> Vec<LayerId> {
    filter.visible_row_order(scene.layers())
}

// -- L1: the layer filter (`docs/LAYER_MANAGEMENT_PLAN.md`) -------------------

/// Which layer rows the timeline and Layers panel show. A view setting only:
/// it never touches the stage, rendering or export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum LayerFilter {
    /// Every row.
    #[default]
    All,
    /// Hide a layer with no objects and no sound in any keyframe, and a folder
    /// whose children are all hidden.
    HideEmpty,
    /// Only layers with objects (or a sound) at the playhead, plus the folders
    /// they sit in.
    HereOnly,
}

impl LayerFilter {
    pub const EVERY: [LayerFilter; 3] = [
        LayerFilter::All,
        LayerFilter::HideEmpty,
        LayerFilter::HereOnly,
    ];

    pub fn label(self) -> &'static str {
        match self {
            LayerFilter::All => "All layers",
            LayerFilter::HideEmpty => "Hide empty",
            LayerFilter::HereOnly => "Only at playhead",
        }
    }
}

/// What a layer holds, measured once per scene revision: whether any keyframe
/// has objects or a sound, and the frame spans (inclusive) those keyframes
/// cover, merged and in order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LayerContent {
    pub has_content: bool,
    pub spans: Vec<(u32, u32)>,
}

impl LayerContent {
    /// Does content cover `frame`? A binary search over the spans.
    pub fn covers(&self, frame: u32) -> bool {
        let after = self.spans.partition_point(|(start, _)| *start <= frame);
        after
            .checked_sub(1)
            .and_then(|i| self.spans.get(i))
            .is_some_and(|(_, end)| frame <= *end)
    }

    fn measure(layer: &buzz_scene::Layer) -> Self {
        let keys = layer.frames.keyframes();
        let length = layer.frames.length();
        let mut spans: Vec<(u32, u32)> = Vec::new();
        for (i, key) in keys.iter().enumerate() {
            if (key.objects.is_empty() && key.sound.is_none()) || key.start >= length {
                continue;
            }
            let next = keys.get(i + 1).map_or(length, |n| n.start.min(length));
            let end = next.saturating_sub(1).max(key.start);
            match spans.last_mut() {
                Some(last) if last.1.saturating_add(1) >= key.start => last.1 = last.1.max(end),
                _ => spans.push((key.start, end)),
            }
        }
        Self {
            has_content: !spans.is_empty(),
            spans,
        }
    }
}

/// Everything [`row_filter_hidden`] reads besides the scene.
pub struct RowFilterCtx<'a> {
    pub content: &'a std::collections::HashMap<LayerId, LayerContent>,
    /// Folder nesting, parent to children, from the same revision.
    pub children: &'a std::collections::HashMap<LayerId, Vec<LayerId>>,
    /// Lower-case search text; empty for none.
    pub search: &'a str,
    pub frame: u32,
    /// Always shown: the active layer, selected layers, layers holding a
    /// selected object.
    pub pinned: &'a [LayerId],
}

/// **The one rule for which rows the layer filter hides** (L1). Combined with
/// [`buzz_scene::LayerStack::is_row_hidden`] wherever rows are drawn or a
/// Shift+click sweeps a range — never for rendering, export or anything that
/// addresses layers by id.
///
/// A row shows when it is pinned, when it passes the filter and the search on
/// its own, or when any row filed under it shows (so ancestors of a shown row
/// show, and a folder whose children are all hidden hides).
pub fn row_filter_hidden(
    scene: &Scene,
    id: LayerId,
    filter: LayerFilter,
    ctx: &RowFilterCtx,
) -> bool {
    if filter == LayerFilter::All && ctx.search.is_empty() {
        return false;
    }
    let stack = scene.layers();
    if stack.get(id).is_none() {
        return false;
    }
    !row_shown(stack, id, filter, ctx, 0)
}

fn row_shown(
    stack: &buzz_scene::LayerStack,
    id: LayerId,
    filter: LayerFilter,
    ctx: &RowFilterCtx,
    depth: usize,
) -> bool {
    let Some(layer) = stack.get(id) else {
        return false;
    };
    if ctx.pinned.contains(&id) {
        return true;
    }
    let name_ok = ctx.search.is_empty() || layer.name.to_lowercase().contains(ctx.search);
    let own = if layer.kind == LayerKind::Folder {
        // A folder holds nothing itself: it shows for its children, or by
        // name when only the search is narrowing the list.
        filter == LayerFilter::All && !ctx.search.is_empty() && name_ok
    } else {
        name_ok
            && match filter {
                LayerFilter::All => true,
                LayerFilter::HideEmpty => ctx.content.get(&id).is_some_and(|c| c.has_content),
                LayerFilter::HereOnly => ctx.content.get(&id).is_some_and(|c| c.covers(ctx.frame)),
            }
    };
    if own {
        return true;
    }
    // Bounded by the layer count against a corrupt parent cycle.
    if depth > stack.len() {
        return false;
    }
    ctx.children.get(&id).is_some_and(|kids| {
        kids.iter()
            .any(|&k| row_shown(stack, k, filter, ctx, depth + 1))
    })
}

/// The layer filter's answer for one frame of drawing: which rows it hides.
/// Cheap to clone and to ask; built by [`LayerRowCache::view`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RowFilter {
    hidden: Option<std::sync::Arc<std::collections::HashSet<LayerId>>>,
    /// Rows the filter hides that folder collapse alone would have shown —
    /// the timeline's "N hidden".
    pub hidden_count: usize,
}

impl RowFilter {
    /// Does the filter (not folder collapse) hide this row?
    pub fn hides(&self, id: LayerId) -> bool {
        self.hidden.as_ref().is_some_and(|h| h.contains(&id))
    }

    /// Folder collapse and the filter together: is this row left out?
    pub fn row_hidden(&self, stack: &buzz_scene::LayerStack, id: LayerId) -> bool {
        stack.is_row_hidden(id) || self.hides(id)
    }

    /// [`buzz_scene::LayerStack::visible_row_order`], less the rows the filter
    /// hides: what is drawn, and what a Shift+click sweeps across.
    pub fn visible_row_order(&self, stack: &buzz_scene::LayerStack) -> Vec<LayerId> {
        stack
            .iter()
            .map(|l| l.id)
            .filter(|&id| !self.row_hidden(stack, id))
            .collect()
    }
}

/// Identity of the layer stack a [`LayerRowCache`] measured.
#[derive(Debug, Clone, PartialEq)]
struct ContentKey {
    scene: usize,
    revision: u64,
    path: Vec<buzz_scene::SymbolId>,
}

#[derive(Debug, Clone, PartialEq)]
struct ViewKey {
    generation: usize,
    filter: LayerFilter,
    search: String,
    frame: Option<u32>,
    pinned: Vec<LayerId>,
}

/// **The layer filter's cache** (L1): emptiness and content spans per layer,
/// measured once per (scene, revision, editing path), never per frame; and
/// the last [`RowFilter`] built from it, rebuilt only when the filter, the
/// search, the pinned rows or (for Only at playhead) the frame change.
#[derive(Debug, Default)]
pub struct LayerRowCache {
    key: Option<ContentKey>,
    content: std::collections::HashMap<LayerId, LayerContent>,
    children: std::collections::HashMap<LayerId, Vec<LayerId>>,
    builds: usize,
    objects_key: Option<(usize, Vec<buzz_scene::ObjectId>)>,
    object_layers: Vec<LayerId>,
    view_key: Option<ViewKey>,
    view: RowFilter,
}

impl LayerRowCache {
    /// How many times the content map has been measured.
    pub fn builds(&self) -> usize {
        self.builds
    }

    /// What the cache measured for a layer, as of the last refresh.
    pub fn content(&self, id: LayerId) -> Option<&LayerContent> {
        self.content.get(&id)
    }

    /// The last view built — what is on screen now.
    pub fn current(&self) -> RowFilter {
        self.view.clone()
    }

    /// Re-measure if the scene, its revision or the editing path moved on.
    pub fn refresh(&mut self, scene: &Scene) {
        let key = ContentKey {
            scene: scene as *const Scene as usize,
            revision: scene.revision(),
            path: scene.edit_path().to_vec(),
        };
        if self.key.as_ref() == Some(&key) {
            return;
        }
        let stack = scene.layers();
        self.content.clear();
        self.children.clear();
        for layer in stack.iter() {
            self.content.insert(layer.id, LayerContent::measure(layer));
            if let Some(parent) = layer.parent {
                self.children.entry(parent).or_default().push(layer.id);
            }
        }
        self.key = Some(key);
        self.builds += 1;
    }

    /// The rows to hide for this frame. `All` with no search costs nothing.
    pub fn view(
        &mut self,
        scene: &Scene,
        filter: LayerFilter,
        search: &str,
        frame: u32,
        pinned_layers: &[LayerId],
        selected_objects: &[buzz_scene::ObjectId],
    ) -> RowFilter {
        let search = search.trim().to_lowercase();
        if filter == LayerFilter::All && search.is_empty() {
            self.view = RowFilter::default();
            self.view_key = None;
            return self.view.clone();
        }
        self.refresh(scene);

        // Layers holding a selected object: worked out once per revision and
        // selection, not per frame.
        let objects_key = (self.builds, selected_objects.to_vec());
        if self.objects_key.as_ref() != Some(&objects_key) {
            self.object_layers.clear();
            if !selected_objects.is_empty() {
                let wanted: std::collections::HashSet<_> =
                    selected_objects.iter().copied().collect();
                for layer in scene.layers().iter() {
                    if layer.all_objects().any(|o| wanted.contains(&o.id)) {
                        self.object_layers.push(layer.id);
                    }
                }
            }
            self.objects_key = Some(objects_key);
        }
        let mut pinned: Vec<LayerId> = pinned_layers.to_vec();
        pinned.extend(self.object_layers.iter().copied());
        pinned.sort();
        pinned.dedup();

        let key = ViewKey {
            generation: self.builds,
            filter,
            search: search.clone(),
            frame: (filter == LayerFilter::HereOnly).then_some(frame),
            pinned: pinned.clone(),
        };
        if self.view_key.as_ref() == Some(&key) {
            return self.view.clone();
        }
        let ctx = RowFilterCtx {
            content: &self.content,
            children: &self.children,
            search: &search,
            frame,
            pinned: &pinned,
        };
        let stack = scene.layers();
        let hidden: std::collections::HashSet<LayerId> = stack
            .iter()
            .map(|l| l.id)
            .filter(|&id| row_filter_hidden(scene, id, filter, &ctx))
            .collect();
        let hidden_count = hidden
            .iter()
            .filter(|&&id| !stack.is_row_hidden(id))
            .count();
        self.view = RowFilter {
            hidden: Some(std::sync::Arc::new(hidden)),
            hidden_count,
        };
        self.view_key = Some(key);
        self.view.clone()
    }
}

/// **M6**: where each selected layer's frames go when a frame drag moves
/// them `rows` layer rows down (negative: up) — `(source, target)` pairs.
///
/// Sources that cannot move — a folder, a locked layer, one that is gone —
/// are left out, as every frame operation skips them. Along the same rows
/// (`rows == 0`) every source is its own target. Otherwise each target is the
/// display row `rows` away, and it must exist, hold frames and be unlocked:
/// if **any** is not, the whole move is refused with the reason, because a
/// move that lands on some layers and not others is worse than none. The
/// timeline draws its ghost from this and the editor moves by it, so the two
/// cannot disagree.
pub fn frame_move_targets(
    scene: &Scene,
    layers: impl IntoIterator<Item = LayerId>,
    rows: i32,
) -> Result<Vec<(LayerId, LayerId)>, String> {
    frame_move_targets_filtered(scene, &RowFilter::default(), layers, rows, false)
}

/// [`frame_move_targets`], counting rows as the layer filter (L1) shows them,
/// so a drag across a filtered timeline lands where its ghost was drawn.
/// `allow_locked` is Edit Frames on Locked Layers: locked layers move and
/// receive frames like any other.
pub fn frame_move_targets_filtered(
    scene: &Scene,
    filter: &RowFilter,
    layers: impl IntoIterator<Item = LayerId>,
    rows: i32,
    allow_locked: bool,
) -> Result<Vec<(LayerId, LayerId)>, String> {
    let stack = scene.layers();
    let sources: Vec<LayerId> = layers
        .into_iter()
        .filter(|&id| {
            stack.get(id).is_some_and(|l| l.kind.holds_artwork())
                && (allow_locked || !stack.is_effectively_locked(id))
        })
        .collect();
    if rows == 0 {
        return Ok(sources.into_iter().map(|id| (id, id)).collect());
    }
    let display = display_rows(scene, filter);
    let mut pairs = Vec::with_capacity(sources.len());
    for source in sources {
        let Some(index) = display.iter().position(|id| *id == source) else {
            return Err("a selected layer is folded away in a collapsed folder".into());
        };
        let target = index as i64 + rows as i64;
        let Some(&target) = usize::try_from(target).ok().and_then(|i| display.get(i)) else {
            return Err("there is no layer row there".into());
        };
        let Some(layer) = stack.get(target) else {
            return Err("there is no layer row there".into());
        };
        if !layer.kind.holds_artwork() {
            return Err(format!(
                "\u{201C}{}\u{201D} is a folder, which holds no frames",
                layer.name
            ));
        }
        if !allow_locked && stack.is_effectively_locked(target) {
            return Err(format!("\u{201C}{}\u{201D} is locked", layer.name));
        }
        pairs.push((source, target));
    }
    Ok(pairs)
}

/// One layer row's part in a [`FrameMoveDrag`]: follow the pointer, draw the
/// ghost where this row's frames would land, and on release say where the
/// selection goes.
///
/// The ghost is outlined in the accent colour, or in the danger colour when
/// [`frame_move_targets`] refuses the move — the editor then refuses it too,
/// with the reason on the status line.
#[allow(clippy::too_many_arguments)]
fn frame_move_drag(
    ui: &Ui,
    scene: &Scene,
    grid: &egui::Painter,
    layer: LayerId,
    rect: egui::Rect,
    grid_left: f32,
    cell_width: f32,
    columns: u32,
    state: &TimelineState,
    out: &mut TimelineResponse,
) {
    let id = egui::Id::new(FRAME_MOVE_DRAG);
    let Some(mut drag) = ui.ctx().data(|d| d.get_temp::<FrameMoveDrag>(id)) else {
        return;
    };
    let Some(selection) = state.timeline_selection.as_ref() else {
        return;
    };
    let display = display_rows(scene, &state.row_filter);
    let row_of = |id: LayerId| display.iter().position(|l| *l == id);
    if let Some(pos) = ui
        .ctx()
        .input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()))
    {
        drag.current_frame = (((pos.x - grid_left) / cell_width).floor().max(0.0) as u32)
            .min(columns.saturating_sub(1));
        if pos.y >= rect.min.y
            && pos.y < rect.max.y
            && let (Some(here), Some(pressed)) = (row_of(layer), row_of(drag.press_layer))
        {
            drag.rows = here as i32 - pressed as i32;
        }
        ui.ctx().data_mut(|d| d.insert_temp(id, drag));
    }
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);

    let to = drag.destination();
    let moving = to != drag.first_frame || drag.rows != 0;
    // The ghost goes on this row when a selected layer's frames land here.
    let lands_here = row_of(layer)
        .and_then(|here| usize::try_from(here as i64 - drag.rows as i64).ok())
        .and_then(|from| display.get(from))
        .is_some_and(|from| selection.layers.contains(from));
    if moving && lands_here {
        let refused = frame_move_targets_filtered(
            scene,
            &state.row_filter,
            selection.layers.iter().copied(),
            drag.rows,
            state.frames_on_locked_layers,
        )
        .is_err();
        let count = selection.last_frame - selection.first_frame + 1;
        let ghost = egui::Rect::from_min_size(
            egui::pos2(grid_left + to as f32 * cell_width, rect.min.y),
            egui::vec2(cell_width * count as f32, rect.height()),
        );
        let colour = if refused {
            Palette::danger()
        } else {
            Palette::active()
        };
        grid.rect_stroke(ghost, 0.0, Stroke::new(2.0, colour), StrokeKind::Inside);
    }

    if ui.input(|i| i.pointer.any_released()) {
        if moving {
            let copy = ui.input(|i| i.modifiers.alt);
            out.move_frames = Some(MoveFrames {
                to,
                rows: drag.rows,
                copy,
            });
        } else if layer == drag.press_layer {
            // Let go where it started: a plain click on that cell, as before.
            out.select_cells = Some(crate::TimelineSelection::cell(layer, drag.press_frame));
            out.scrub_to = Some(drag.press_frame);
        }
    }
}

/// **M1**: what a layer row's context menu is about, captured the instant it
/// opens (`response.secondary_clicked()`) rather than read from the live
/// pointer inside the menu closure, which egui re-runs every frame the popup
/// stays open — so a pointer travelling toward the popup itself no longer
/// re-picks the frame or the column under it. See
/// `docs/TIMELINE_LIGHTS_FOLDERS_PLAN.md` M1.
#[derive(Clone, Copy, Debug, Default)]
struct MenuTarget {
    /// The frame under the pointer at open, if it was over the frame grid.
    frame: Option<u32>,
    /// The pointer was over the pinned layer-name column, not the grid.
    in_name_column: bool,
}

/// State the panel needs but does not own.
pub struct TimelineState {
    pub current_frame: u32,
    pub active_layer: Option<LayerId>,
    /// All layers currently selected in the timeline.
    pub selected_layers: Vec<LayerId>,
    /// I1: the last plain-clicked layer, which a Shift+click ranges from. See
    /// `crate::selection::Selection::range_anchor`.
    pub range_anchor: Option<LayerId>,
    pub timeline_selection: Option<crate::TimelineSelection>,
    /// The camera row is the selected one, so the camera is what the Camera
    /// menu's keyframe commands act on.
    pub camera_selected: bool,
    /// The Shadow row is the selected one.
    pub shadow_selected: bool,
    /// The layer tools are shown on the header (Options).
    pub show_options: bool,
    /// The layer carrying the film's master audio, on this timeline: its row
    /// is **pinned right under the Camera's**, wherever the layer sits.
    pub master_audio_layer: Option<LayerId>,
    /// **Scroll this layer's row into view**, once: set for the frame after
    /// an object is picked on the stage, so its layer can be found. A row in
    /// a collapsed folder (or filtered out) shows its nearest visible folder
    /// instead; nothing is expanded for it.
    pub reveal_layer: Option<LayerId>,
    /// Which light's channel is highlighted — the one the light keyframe
    /// commands act on, and the one whose row is always shown so it can be keyed.
    pub selected_light: Option<LightId>,
    /// That light's row is the current row: the frame commands key it, so its
    /// name is lit as a selected layer's is.
    pub light_row_selected: bool,
    /// The frames selected on that light's row, `(first, last)`, drawn as a
    /// layer's selected frames are.
    pub light_cells: Option<(u32, u32)>,
    /// The frames picked on the Shadow row, `(first, last)`, drawn as a
    /// layer's selected frames are (user 2026-12-13).
    pub shadow_cells: Option<(u32, u32)>,
    pub playing: bool,
    pub onion_enabled: bool,
    /// Auto Keyframe: changing artwork at a frame with no keyframe of its own
    /// makes one first.
    pub auto_keyframe: bool,
    /// Edit Multiple Frames: every keyframe in the onion range is editable.
    pub edit_multiple: bool,
    /// The onion markers: frames covered before and after the playhead. Shared
    /// by onion skinning and Edit Multiple Frames, as in Animate.
    pub onion_before: u32,
    pub onion_after: u32,
    /// How wide one frame cell is drawn, and how tall a row is relative to the
    /// standard one. Both come from the workspace, so they survive a restart.
    pub frame_width: f32,
    pub row_scale: f32,
    /// L1: the Compact toggle is on (rows at 60 %, the old height remembered).
    pub compact: bool,
    /// L3: Focus selection is on (`Workspace::focus_folders`).
    pub focus_folders: bool,
    /// K2: Protect Other Keyframes, with its scope; `None` when off.
    pub protect_keyframes: Option<buzz_scene::ProtectScope>,
    /// Edit Frames on Locked Layers (`Workspace::frames_on_locked_layers`).
    pub frames_on_locked_layers: bool,
    /// The keys that raise each transport command, as the user's keymap has
    /// them (`"Enter or W"`), for the buttons' tooltips; a command missing from
    /// it has no key.
    pub key_names: std::collections::HashMap<crate::Command, String>,
    /// L1: which rows the layer filter keeps (`Workspace::layer_filter`).
    pub layer_filter: LayerFilter,
    /// L1: the layer search text. Not saved.
    pub layer_search: String,
    /// L1: the rows the filter and search hide this frame, from
    /// [`LayerRowCache::view`]. The default hides nothing.
    pub row_filter: RowFilter,
    /// Show Animate's **parenting view** in the layer column: a node per layer,
    /// wired to the layer it follows.
    pub parenting_view: bool,
    /// Show the **layer depth** in the layer column: how far each layer sits
    /// from the camera, on a scale against the focal distance.
    pub depth_view: bool,
    /// The camera's focal distance, which is what a layer's depth is measured
    /// against. Supplied so the column can draw the scale.
    pub focal_distance: f64,
    /// As near the camera as a layer may be dragged —
    /// [`buzz_scene::CameraTrack::nearest_depth`]. Supplied rather than derived
    /// so the column and the Layer Depth panel cannot disagree about it.
    pub nearest_depth: f64,
    /// Loudness per frame for each layer carrying a sound, so the timeline can
    /// draw the waveform where the sound actually sits.
    ///
    /// Supplied by the editor rather than read from the document, because the
    /// document stores the *file* and the envelope only exists once it has
    /// been decoded — which is view state, and belongs outside the model.
    pub waveforms: std::collections::BTreeMap<LayerId, Waveform>,
    /// Detected beat frames, drawn as ticks on the ruler. Empty until the user
    /// runs Detect Beats.
    pub beats: Vec<u32>,
    /// **The active scene's playing length, if it is a Shot.** `None` for
    /// every other kind of scene, which plays its whole `frame_count`.
    ///
    /// A Shot's frames past this are kept, not deleted — moving a cut or
    /// shortening a shot never throws animation away, see
    /// `docs/SEQUENCE_SETUPS_PLAN.md` "Setups are stamped, never linked" —
    /// so the timeline still shows them, greyed, past an end marker at this
    /// frame, and playback stops or loops here rather than running on.
    pub shot_end: Option<u32>,
    /// **Copy / Paste Stage** is holding the stage copied at this frame, so
    /// its button reads Paste Stage. `None`: the button reads Copy Stage.
    pub stage_copied: Option<u32>,
    /// **Talk ranges** marked on this scene (Mark Talk Range…), drawn as
    /// bands along the ruler with the characters' names on them.
    pub talk_ranges: Vec<TalkRangeBand>,
    /// **A talk range being marked** — Mark Talk Range is open — from its
    /// start to the end it has now. The button reads End Range meanwhile: move
    /// the playhead forward and press it to end the range there.
    pub talk_range_marking: Option<(u32, u32)>,
}

/// One talk range as the ruler draws it: frames `start..=end`, and who it is
/// for.
#[derive(Debug, Clone, PartialEq)]
pub struct TalkRangeBand {
    pub start: u32,
    pub end: u32,
    pub label: String,
}

/// A sound's envelope, positioned on the timeline.
///
/// `levels` is an `Arc` so the editor's waveform cache can hand the same
/// envelope to the panel every frame without re-deriving or copying it — the
/// per-frame cost this timeline used to pay from raw PCM. See
/// `Editor::waveforms`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Waveform {
    /// The frame the sound starts on.
    pub start_frame: u32,
    /// Loudness per frame of the **whole clip**, `0.0..=1.0`. Shared across
    /// layers and memoised, so it is not sliced to the trim — `level_start` and
    /// `level_end` say which part of it to draw instead.
    pub levels: std::sync::Arc<Vec<f32>>,
    /// First level to draw — the in-point, in clip-frames. The strip is laid
    /// out from `start_frame`, reading `levels[level_start..]`.
    pub level_start: usize,
    /// One past the last level to draw — the out-point in clip-frames, or the
    /// clip's end when `None`.
    pub level_end: Option<usize>,
    /// The signal's minimum and maximum in [`WAVE_PEAKS_PER_FRAME`] slices of
    /// every clip-frame, for drawing the wave itself rather than one block of
    /// loudness per frame. Empty draws the loudness envelope instead.
    pub peaks: std::sync::Arc<Vec<(f32, f32)>>,
}

/// How many min/max readings of the sound each frame cell draws.
pub const WAVE_PEAKS_PER_FRAME: usize = 8;

/// Width reserved for the layer-name column.
///
/// Wider than it was by the width of the three switch columns, so that adding
/// them took the room from the window rather than from the layer names.
const LAYER_COLUMN: f32 = 210.0;
/// The ruler's height: the frame numbers on top, the seconds under them.
pub const RULER_HEIGHT: f32 = 28.0;

/// H2: the width of a highlighted layer's left-edge bar, in both the
/// timeline's name column and the Layers panel's rows.
pub(crate) const HIGHLIGHT_BAR_WIDTH: f32 = 8.0;

/// I2: width reserved for the folder disclosure triangle, left of every
/// row's name. Reserved on every row, not only folders', so a folder's name
/// and a plain layer's name still line up.
const DISCLOSURE_WIDTH: f32 = 12.0;

/// I2: the disclosure triangle itself — right-pointing when collapsed, down
/// when expanded, Animate's own convention — painted at `rect`'s centre and
/// sensing the click that toggles it. Returns whether it was clicked this
/// frame; drawn on folder rows only, but `rect` is reserved on every row (see
/// [`DISCLOSURE_WIDTH`]) so the call site can skip drawing without leaving a
/// gap where the name shifts.
fn disclosure_triangle(
    ui: &Ui,
    painter: &egui::Painter,
    rect: egui::Rect,
    id: egui::Id,
    collapsed: bool,
) -> bool {
    let response = ui.interact(rect, id, Sense::click());
    let color = if response.hovered() {
        Palette::text()
    } else {
        Palette::text_dim()
    };
    let c = rect.center();
    let pts = if collapsed {
        // Pointing right: there is more here than the row shows.
        vec![
            egui::pos2(c.x - 3.0, c.y - 4.0),
            egui::pos2(c.x - 3.0, c.y + 4.0),
            egui::pos2(c.x + 4.0, c.y),
        ]
    } else {
        // Pointing down: everything under this folder is already shown.
        vec![
            egui::pos2(c.x - 4.0, c.y - 3.0),
            egui::pos2(c.x + 4.0, c.y - 3.0),
            egui::pos2(c.x, c.y + 4.0),
        ]
    };
    painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
    response.clicked()
}

/// H2: the alpha of a highlighted layer's colour wash — a little under half,
/// so a highlighted row is plain at a glance down a long timeline, as in
/// Animate. At 22% it was easy to miss entirely on the light frame cells.
pub(crate) const HIGHLIGHT_WASH_ALPHA: u8 = 120;
/// The alpha of the selected layer's wash across its frames — fainter than a
/// highlight colour's, so a highlighted *and* selected row still shows both.
const ACTIVE_ROW_WASH_ALPHA: u8 = 34;

/// The height of the New Layer / New Folder / Delete strip under the layer
/// names — see its own `egui::Panel::bottom` call in [`timeline_panel`] for
/// why this is claimed before the frame grid's scroll area rather than after
/// (defects brief item 3b: a footer reserved too late overlapped the last
/// visible layer). Module level, not local to the function, so a test can
/// check the grid never renders into the room this reserves.
const LAYER_TOOLS_HEIGHT: f32 = Tokens::CONTROL_H + 4.0;

/// The layer-names column background — the panel's own colour, so the pinned
/// column reads as chrome that belongs to whichever theme is current rather
/// than a fixed dark block sitting on a light interface. It is opaque so the
/// horizontally scrolling frame grid never shows through the pinned names.
fn names_bg() -> Color32 {
    Palette::panel()
}

/// Gap between the three switch columns, and from the frame grid.
///
/// Five rather than three because the *headings* are what set this: `show` and
/// `lock` at eight points are each about as wide as the fifteen-point column
/// they name, and at a three-point gap they ran together into `showlock`.
const SWITCH_GAP: f32 = 5.0;

/// **Where Animate's three layer columns sit in the timeline's name column.**
///
/// Returned in [`LayerIcon::ALL`] order — eye, padlock, outline — running left
/// to right and ending just short of the frame grid, which is where Animate
/// rules them and where the hand goes looking.
///
/// One function rather than arithmetic repeated in the row, the heading and the
/// hit test: three copies of a layout that has to agree to the pixel is three
/// chances for a switch to be drawn somewhere other than where clicking it
/// works.
fn switch_columns(row: egui::Rect) -> [egui::Rect; 3] {
    let side = crate::panels::LAYER_SWITCH;
    // The rightmost column ends a gap short of the grid.
    let right = row.min.x + LAYER_COLUMN - SWITCH_GAP;
    let top = row.center().y - side * 0.5;
    std::array::from_fn(|i| {
        // `i` counts from the left, and there are three of them.
        let x = right - (3 - i) as f32 * (side + SWITCH_GAP) + SWITCH_GAP;
        egui::Rect::from_min_size(egui::pos2(x, top), egui::vec2(side, side))
    })
}

/// Which switch is under this point, if any.
fn switch_at(row: egui::Rect, pos: egui::Pos2) -> Option<crate::panels::LayerIcon> {
    switch_columns(row)
        .iter()
        .zip(crate::panels::LayerIcon::ALL)
        .find(|(rect, _)| rect.contains(pos))
        .map(|(_, icon)| icon)
}

/// Where the layer's name may be drawn: everything left of the switches.
fn name_area(row: egui::Rect) -> egui::Rect {
    let switches = switch_columns(row);
    egui::Rect::from_min_max(
        row.min,
        egui::pos2(
            switches[0].left() - crate::panels::CHIP_WIDTH - SWITCH_GAP * 2.0,
            row.max.y,
        ),
    )
}

/// How many folders deep a layer is filed — Animate indents each level under
/// its folder by the same amount, so a layer inside a folder inside a folder
/// reads two steps in, not one. Distinct from [`parenting::generation`],
/// which walks [`buzz_scene::Layer::follows`] (the rig) rather than
/// [`buzz_scene::Layer::parent`] (the timeline's own filing) and is used only
/// by the parenting view.
///
/// Cycle-guarded the same way `parenting::generation` is: `parent` is data in
/// the scene file, and a corrupted chain that loops back on itself must stop
/// rather than hang the timeline.
fn folder_depth(scene: &Scene, id: LayerId) -> usize {
    let layers = scene.layers();
    let mut seen = Vec::new();
    let mut current = layers.get(id).and_then(|l| l.parent);
    for _ in 0..layers.len() {
        let Some(next) = current else { break };
        if seen.contains(&next) {
            break;
        }
        seen.push(next);
        current = layers.get(next).and_then(|l| l.parent);
    }
    seen.len()
}

/// **F1: which of a row's three drop bands a dragged layer's pointer is
/// over**, deciding where it lands. See `docs/TIMELINE_LIGHTS_FOLDERS_PLAN.md`
/// F1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DropZone {
    /// Above this row, at its own nesting level.
    Above,
    /// Below this row, at its own nesting level (or, dropped below a
    /// **Folder**, as its first child — see `drop_zone`).
    Below,
    /// Into this row — a **Folder** only.
    Into,
}

/// **F1's drop-zone decision, as a pure fn:** the top and bottom quarters of
/// a row always mean "beside it"; the middle half means "into it" for a
/// folder, and the nearest of above/below for anything else, since a plain
/// layer has nothing to hold a drop.
///
/// `fraction` is how far down the row's own height the pointer sits,
/// `0.0` at the top to `1.0` at the bottom.
fn drop_zone(fraction: f32, is_folder: bool) -> DropZone {
    if fraction < 0.25 {
        DropZone::Above
    } else if fraction >= 0.75 {
        DropZone::Below
    } else if is_folder {
        DropZone::Into
    } else if fraction < 0.5 {
        DropZone::Above
    } else {
        DropZone::Below
    }
}

/// **A layer dragged over `layer`'s row** (`rect`): draws where it would land,
/// and on release gives `(dragged, row, folder)` for
/// [`buzz_scene::Scene::move_layers_to`]. The timeline's rows and the Layers
/// panel's drop the same way.
pub(crate) fn layer_drop(
    ui: &Ui,
    painter: &egui::Painter,
    rect: egui::Rect,
    scene: &Scene,
    layer: &buzz_scene::Layer,
) -> Option<(LayerId, usize, Option<LayerId>)> {
    let dragged = egui::DragAndDrop::payload::<crate::rig_panel::DraggedPart>(ui.ctx())?;
    let crate::rig_panel::DraggedPart::Layer(dragged) = *dragged else { return None };
    let pointer = ui.ctx().input(|i| i.pointer.hover_pos())?;
    if dragged == layer.id || !rect.contains(pointer) {
        return None;
    }
    let fraction = ((pointer.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
    let is_folder = layer.kind == LayerKind::Folder;
    let row = scene.layer_index(layer.id).unwrap_or(0);
    let zone = drop_zone(fraction, is_folder);
    let (index, parent) = match zone {
        DropZone::Above => (row, layer.parent),
        DropZone::Below if !is_folder => (row + 1, layer.parent),
        // Below, or into, a folder: the folder's own first child.
        DropZone::Below | DropZone::Into => (row + 1, Some(layer.id)),
    };
    if zone == DropZone::Into {
        painter.rect_filled(rect, 0.0, Palette::active().gamma_multiply(0.4));
    } else {
        let y = if zone == DropZone::Above { rect.top() } else { rect.bottom() };
        painter.line_segment([egui::pos2(rect.min.x, y), egui::pos2(rect.max.x, y)], egui::Stroke::new(2.0, Palette::active()));
    }
    if !ui.input(|i| i.pointer.any_released()) {
        return None;
    }
    egui::DragAndDrop::clear_payload(ui.ctx());
    Some((dragged, index, parent))
}

/// **Animate's parenting view.**
///
/// The layer column stops being a list of names and becomes a node graph: one
/// node per layer, indented by how deep it sits in its parent chain, with a
/// connector running from each child to the layer it follows. Dragging one node
/// onto another parents it; dropping on empty column detaches it.
///
/// # Why a graph rather than the dropdown
///
/// A rig is a *shape* — a spine with limbs hanging off it — and the question an
/// animator asks of it is "what moves when I move this?". A per-layer dropdown
/// can answer that only one layer at a time, so reading a twelve-layer
/// character means opening twelve menus and holding the answer in your head.
/// The whole point of Animate's view is that the shape is on screen.
mod parenting {
    use super::*;

    /// How far in from the left the first node sits.
    pub const INSET: f32 = 14.0;
    /// How much further right each generation is drawn.
    pub const STEP: f32 = 18.0;
    pub const RADIUS: f32 = 5.0;

    /// How many layers this one follows, up to the root.
    ///
    /// Bounded by the layer count: a file edited by hand can hold a cycle, and
    /// this must terminate rather than hang the timeline.
    pub fn generation(scene: &Scene, id: LayerId) -> usize {
        let layers = scene.layers();
        let mut seen = Vec::new();
        let mut current = layers.get(id).and_then(|l| l.follows);
        for _ in 0..layers.len() {
            let Some(next) = current else { break };
            if seen.contains(&next) {
                break;
            }
            seen.push(next);
            current = layers.get(next).and_then(|l| l.follows);
        }
        seen.len()
    }

    /// Where a layer's node is drawn within its row.
    pub fn node_centre(name_row: egui::Rect, generation: usize) -> egui::Pos2 {
        egui::pos2(
            name_row.min.x + INSET + generation as f32 * STEP,
            name_row.center().y,
        )
    }

    /// The link being dragged, remembered across rows and frames.
    ///
    /// In egui's own store rather than in [`TimelineState`] because it is
    /// transient interaction state that belongs to the widget: the app has no
    /// use for a half-finished drag, and threading it through the response
    /// would make every caller carry it.
    pub fn dragging(ctx: &egui::Context) -> Option<LayerId> {
        ctx.data(|d| d.get_temp::<LayerId>(egui::Id::new("timeline-parent-drag")))
    }

    pub fn set_dragging(ctx: &egui::Context, layer: Option<LayerId>) {
        let id = egui::Id::new("timeline-parent-drag");
        match layer {
            Some(l) => ctx.data_mut(|d| {
                d.insert_temp(id, l);
            }),
            None => ctx.data_mut(|d| d.remove::<LayerId>(id)),
        }
    }

    /// Every node drawn this frame, so the connectors can be drawn over them
    /// once the rows are done. A row scrolled out of view is not in here, and
    /// a connector to it is simply not drawn — it is off screen anyway.
    pub fn nodes(ctx: &egui::Context) -> Vec<(LayerId, egui::Pos2)> {
        ctx.data(|d| {
            d.get_temp::<Vec<(LayerId, egui::Pos2)>>(egui::Id::new("timeline-parent-nodes"))
                .unwrap_or_default()
        })
    }

    pub fn record_node(ctx: &egui::Context, layer: LayerId, at: egui::Pos2) {
        let id = egui::Id::new("timeline-parent-nodes");
        ctx.data_mut(|d| {
            let mut all = d
                .get_temp::<Vec<(LayerId, egui::Pos2)>>(id)
                .unwrap_or_default();
            all.retain(|(other, _)| *other != layer);
            all.push((layer, at));
            d.insert_temp(id, all);
        });
    }

    /// A node let go of this frame, and where: resolved once every row has
    /// recorded its node. Read on the dragged row itself, the drop only knew
    /// the rows drawn above it — so a head dragged down onto the body below
    /// it landed on "nothing" and detached instead of linking.
    pub fn set_dropped(ctx: &egui::Context, layer: LayerId, at: egui::Pos2) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("timeline-parent-dropped"), (layer, at)));
    }

    pub fn take_dropped(ctx: &egui::Context) -> Option<(LayerId, egui::Pos2)> {
        let id = egui::Id::new("timeline-parent-dropped");
        ctx.data_mut(|d| {
            let dropped = d.get_temp::<(LayerId, egui::Pos2)>(id);
            d.remove::<(LayerId, egui::Pos2)>(id);
            dropped
        })
    }

    /// The node within reach of `at`, if any.
    pub fn node_at(nodes: &[(LayerId, egui::Pos2)], at: egui::Pos2) -> Option<LayerId> {
        nodes.iter().find(|(_, p)| p.distance(at) <= 11.0).map(|(id, _)| *id)
    }

    /// A folder's row as drawn this frame: a node let go of over one files
    /// its layer there.
    pub fn record_folder(ctx: &egui::Context, folder: LayerId, row: egui::Rect) {
        ctx.data_mut(|d| {
            d.get_temp_mut_or_default::<Vec<(LayerId, egui::Rect)>>(egui::Id::new("timeline-parent-folders")).push((folder, row));
        });
    }

    pub fn folder_at(ctx: &egui::Context, at: egui::Pos2) -> Option<LayerId> {
        let rows = ctx.data(|d| d.get_temp::<Vec<(LayerId, egui::Rect)>>(egui::Id::new("timeline-parent-folders")))?;
        rows.iter().find(|(_, row)| row.contains(at)).map(|(id, _)| *id)
    }

    pub fn clear_nodes(ctx: &egui::Context) {
        ctx.data_mut(|d| {
            d.remove::<Vec<(LayerId, egui::Rect)>>(egui::Id::new("timeline-parent-folders"));
            d.insert_temp::<Vec<(LayerId, egui::Pos2)>>(
                egui::Id::new("timeline-parent-nodes"),
                Vec::new(),
            )
        });
    }

    /// What a drop means.
    ///
    /// `None` for *nothing happened*; `Some(None)` to detach; `Some(Some(id))`
    /// to follow that layer. A pure decision so the destructive half of it can
    /// be tested without driving a pointer.
    pub fn drop_decision(
        layers: &buzz_scene::LayerStack,
        dragged: LayerId,
        dropped_on: Option<LayerId>,
    ) -> Option<Option<LayerId>> {
        match dropped_on {
            // **Back where it started.** A press that barely moves still ends
            // as a drag, and reading that as "detach" meant a click on a node
            // cut the very link it was drawn to show.
            Some(other) if other == dragged => None,
            Some(other) if layers.can_follow(dragged, other) => Some(Some(other)),
            // An illegal target, or open column: detach. Dropping a node into
            // space is how a limb comes off a rig.
            _ => Some(None),
        }
    }

    /// The elbow from a child's node up to its parent's.
    ///
    /// Drawn as a curve rather than a straight line so that two links crossing
    /// the same rows stay tellable apart, which is the whole reason to draw
    /// them at all.
    pub fn connector(painter: &egui::Painter, from: egui::Pos2, to: egui::Pos2, colour: Color32) {
        let stroke = egui::Stroke::new(1.5, colour);
        let bend = ((to.y - from.y).abs() * 0.4).clamp(6.0, 26.0);
        let points = [
            from,
            egui::pos2(from.x, from.y - bend.copysign(from.y - to.y)),
            egui::pos2(to.x, to.y + bend.copysign(from.y - to.y)),
            to,
        ];
        painter.add(egui::Shape::CubicBezier(
            egui::epaint::CubicBezierShape::from_points_stroke(
                points,
                false,
                Color32::TRANSPARENT,
                stroke,
            ),
        ));
    }
}

/// Draw the timeline.
pub fn timeline_panel(ui: &mut Ui, scene: &Scene, state: &TimelineState) -> TimelineResponse {
    timeline_panel_with_tools_slot(ui, scene, state, None)
}

/// The least width the layer tools need on one line: wider than the row
/// they draw ([`layer_tools`] at the theme's own sizes — checked by
/// `the_layer_tools_fit_the_header_slot_they_ask_for`), so a slot this wide
/// never clips the Reset button off its end. L1's filter, search, Compact and
/// "N hidden" label added about 330 points; K2's Protect lock about 70, and
/// its scope dropdown (shown while protect is on) about 175 more.
pub const LAYER_TOOLS_INLINE_WIDTH: f32 = 360.0;

/// The header line at least this wide carries the playback controls too, and
/// the timeline has one toolbar line instead of two. Under it, the controls
/// keep their own row.
pub const HEADER_ONE_LINE_WIDTH: f32 = 1100.0;

/// **Options**: the layer tools on the timeline's header shown or hidden
/// (user 2026-11-28: "the timeline options shall be able to be shown or
/// hidden"), the play buttons and the frame counter staying either way.
fn options_toggle(ui: &mut Ui, state: &TimelineState, out: &mut TimelineResponse) {
    if ui
        .add(egui::Button::new("Options").selected(state.show_options))
        .on_hover_text(if state.show_options {
            "Hide the timeline's layer tools (Folder, Camera, Shadows, Parent, More)"
        } else {
            "Show the timeline's layer tools (Folder, Camera, Shadows, Parent, More)"
        })
        .clicked()
    {
        out.command = Some(crate::Command::ToggleTimelineOptions);
    }
}

/// [`timeline_panel`], with the layer tools (New Layer, Folder, Camera,
/// Parent, Depth, the two size sliders) drawn into `tools_slot` rather than
/// a strip of their own under the grid.
///
/// The slot is the empty run of the panel's own header line, right of the
/// "Timeline" tab (user 2026-10-02: the strip at the bottom was "eating
/// space"). Handing it over gives the frame grid back a whole row. A slot
/// narrower than [`LAYER_TOOLS_INLINE_WIDTH`] — a narrow window, a timeline
/// docked in a column — falls back to the strip at the bottom, so the tools
/// are never clipped out of reach.
pub fn timeline_panel_with_tools_slot(
    ui: &mut Ui,
    scene: &Scene,
    state: &TimelineState,
    tools_slot: Option<egui::Rect>,
) -> TimelineResponse {
    let mut response = TimelineResponse::default();

    // **One line, not two** (user 2026-11-28, "optimise the space"): with
    // room on the header line the playback controls go on it, before the
    // layer tools, and the row they had under it is given to the layers.
    let one_line = tools_slot.filter(|slot| slot.width() >= HEADER_ONE_LINE_WIDTH);
    if one_line.is_none() {
        transport(ui, scene, state, &mut response);
        ui.separator();
    }

    let frame_count = scene.frame_count().max(1);
    // Always offer some empty frames past the end so the span can be extended
    // by clicking, as in Animate.
    //
    // **The end stands three quarters of the way across** (user 2026-11-29:
    // the bar "goes till end", make it "go till 3/4th so it's easier to
    // notice"): scrolled fully right, a quarter of the frames view is empty
    // frames after the last one, so where the film stops is plain to see.
    let columns = frame_columns(frame_count, ui.available_width() - LAYER_COLUMN, state.frame_width);

    // Animate keeps New Layer, New Folder and Delete under the layer names, at
    // the bottom left of the timeline, and that is where the hand goes looking
    // for them. Claimed before the grid so the grid takes what is left:
    // reserving it afterwards would leave the strip fighting the scroll area
    // for the last row of pixels.
    //
    // **A height that starts right rather than one guessed at.** An
    // `egui::Panel` with no explicit size asks `PanelState` for last frame's
    // rect and falls back to a plain guess on the first frame it is ever
    // shown — so for a frame or two (a fresh document, a resized dock, this
    // very screenshot harness's warm-up frame) the reserved strip could be
    // shorter than the row it is about to draw, and the grid above claimed
    // the difference: at a 220 px timeline that was enough to draw the last
    // layer's row half under this one. `default_size`/`min_size` at the row's
    // own height fixes the common case immediately rather than waiting for a
    // frame to settle. The tallest control on the row is a button or slider
    // at `Tokens::CONTROL_H`; `+ 4.0` is this panel's own default vertical
    // margin (`Frame::side_top_panel`'s `Margin::symmetric(8, 2)`, top and
    // bottom). Not `exact_size`: `layer_tools` wraps onto a second line on a
    // narrow window (see its own comment), and an exact height would clip
    // that second line rather than let the panel grow to fit it — egui
    // persists the *drawn* rect every frame regardless, so growing here still
    // takes only the one frame the rest of this dock already budgets for.
    match tools_slot.filter(|slot| slot.width() >= LAYER_TOOLS_INLINE_WIDTH) {
        Some(slot) => {
            let mut tools = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("timeline-layer-tools-inline")
                    .max_rect(slot)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            tools.set_clip_rect(slot);
            if one_line.is_some() {
                // **The play buttons in the middle** (user 2026-11-28): first,
                // previous, play, next and last centred on the header line;
                // the frame counter and the keyframe buttons after them; the
                // layer tools before them, shown or hidden with Options.
                let width_id = egui::Id::new("timeline-play-buttons-width");
                let play_w: f32 = ui.ctx().data(|d| d.get_temp(width_id)).unwrap_or(134.0);
                let centre = slot.center().x;
                let play = egui::Rect::from_min_max(egui::pos2(centre - play_w / 2.0, slot.top()), egui::pos2(centre + play_w / 2.0, slot.bottom()));
                let mut buttons = ui.new_child(
                    egui::UiBuilder::new().id_salt("timeline-play-buttons").max_rect(play.expand2(egui::vec2(4.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                transport_controls(&mut buttons, scene, state, &mut response, true, TransportPart::Play);
                let drawn = buttons.min_rect().width();
                if (drawn - play_w).abs() > 0.5 {
                    ui.ctx().data_mut(|d| d.insert_temp(width_id, drawn));
                    ui.ctx().request_repaint();
                }
                let mut rest = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt("timeline-play-rest")
                        .max_rect(egui::Rect::from_min_max(egui::pos2(play.right() + 8.0, slot.top()), slot.max))
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                rest.set_clip_rect(slot);
                rest.separator();
                transport_controls(&mut rest, scene, state, &mut response, true, TransportPart::Rest);
                // **Talk Range, Copy Stage and Bring Character always on the
                // row** (user 2026-11-28), just before the play buttons, the
                // width they took last frame kept for them.
                let extras_id = egui::Id::new("timeline-stage-extras-width");
                let extras_w: f32 = ui.ctx().data(|d| d.get_temp(extras_id)).unwrap_or(280.0);
                let extras_left = (play.left() - 8.0 - extras_w).max(slot.left());
                let mut extras = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt("timeline-stage-extras")
                        .max_rect(egui::Rect::from_min_max(egui::pos2(extras_left, slot.top()), egui::pos2(play.left() - 4.0, slot.bottom())))
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                extras.set_clip_rect(slot);
                stage_extras(&mut extras, state, &mut response);
                let drawn = extras.min_rect().width();
                if (drawn - extras_w).abs() > 0.5 {
                    ui.ctx().data_mut(|d| d.insert_temp(extras_id, drawn));
                    ui.ctx().request_repaint();
                }
                // The layer tools in what is left before them.
                tools = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt("timeline-layer-tools-left")
                        .max_rect(egui::Rect::from_min_max(slot.min, egui::pos2(extras_left - 2.0, slot.bottom())))
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                tools.set_clip_rect(slot);
                options_toggle(&mut tools, state, &mut response);
            }
            // **On the header line, always**, as Animate keeps its layer
            // buttons on the timeline's top line: what does not fit goes
            // under More (see `layer_tools`) rather than sending them all
            // back to a strip under the layers. It needed 1450 points to come
            // up here at all, which a window with its side columns open never
            // had.
            if one_line.is_none() {
                options_toggle(&mut tools, state, &mut response);
            }
            if state.show_options {
                layer_tools(&mut tools, scene, state, &mut response, true);
            }
        }
        None if !state.show_options => {}
        None => {
            egui::Panel::bottom("timeline-layer-tools")
                .resizable(false)
                .default_size(LAYER_TOOLS_HEIGHT)
                .min_size(LAYER_TOOLS_HEIGHT)
                .show(ui, |ui| layer_tools(ui, scene, state, &mut response, false));
        }
    }

    // **A timeline scroll bar you can see** (user 2026-10-01: "too thin and
    // dark"). The theme's bar is 6 px and its thumb takes the widget fill,
    // dark grey on a near-black track in the dark theme. Here only: 10 px, and
    // the thumb in the text colour (light on dark, dark on light), so it has
    // the contrast of the labels around it. Put back after, so nothing nested
    // and no other panel changes.
    //
    // **Slim, as Animate's** (user 2026-12-21: "too thick"): back to the
    // theme's 6 px, the other panels' width; the thumb keeps its light colour,
    // so slim is not dark again.
    //
    // **The stage's own bars** (user 2026-12-23: "as thin as the stage
    // section"): the same width as before, but the solid track behind the thumb
    // made it read far thicker. Now the thumb alone, in the stage's colour,
    // rounded, and blue under the pointer.
    let panel_style = ui.style().clone();
    {
        let style = ui.style_mut();
        style.spacing.scroll.bar_width = 6.0;
        style.spacing.scroll.foreground_color = false;
        style.visuals.extreme_bg_color = egui::Color32::TRANSPARENT;
        let widgets = &mut style.visuals.widgets;
        widgets.inactive.bg_fill = Palette::scroll_thumb();
        widgets.hovered.bg_fill = Palette::active();
        widgets.active.bg_fill = Palette::active();
        for state in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active] {
            state.corner_radius = egui::CornerRadius::same(3);
        }
    }
    // The horizontal bar runs under the frames only, from the first frame
    // column, not under the layer names (which never scroll sideways).
    let mut bars = ui.available_rect_before_wrap();
    bars.min.x = (bars.min.x + LAYER_COLUMN).min(bars.max.x);
    egui::ScrollArea::both()
        .id_salt("timeline-grid")
        .auto_shrink([false, false])
        .scroll_bar_rect(bars)
        // Rows scroll rather than being silently clipped when a short
        // timeline (Essentials' 220 px default among them) cannot show every
        // layer at once — the bar stays on screen rather than only on hover,
        // so a layer past the fold is a scrollbar away rather than invisible.
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        .show(ui, |ui| {
            // The bars' look is for the bars alone, not for what the rows draw.
            ui.set_style(panel_style.clone());
            // **No gaps between the rows.** egui puts its standard item spacing
            // between anything laid out one after another, which here was a
            // stripe of panel background between every layer — Animate's rows
            // touch, and the space was costing a row of layers for every three
            // shown. The cells' own outlines are what separate them.
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;

            // Where the rows start, left and top, for the playhead line drawn
            // down through all of them once they are laid out (below).
            let rows_left = ui.cursor().min.x;
            // **The ruler stays in sight** (user 2026-11-17): its place is
            // kept here, above the rows, but it is drawn last, pinned to the
            // top of the view, so the frame numbers stay as the layers scroll
            // up under it — as the layer names stay when they scroll sideways.
            let (ruler_slot, _) = ui.allocate_exact_size(
                egui::vec2(LAYER_COLUMN + columns as f32 * state.frame_width, RULER_HEIGHT),
                Sense::hover(),
            );
            let rows_top = ui.cursor().min.y;

            // The camera sits above every layer, as it does in Animate — but
            // only on the document's own timeline. See [`shows_camera_row`].
            if shows_camera_row(scene) {
                camera_row(ui, scene, columns, state, &mut response);
            }
            // The Shadow layer's row, fixed just under the Camera's (user
            // 2026-11-28: "it sits below camera fixed").
            if shows_shadow_row(scene) {
                shadow_row(ui, scene, columns, state, &mut response);
            }
            // The master audio's row, fixed under the Camera's on the
            // document's own timeline, and not drawn again in its place.
            let master = state
                .master_audio_layer
                .filter(|_| scene.edit_path().is_empty())
                .filter(|id| scene.layers().get(*id).is_some());
            if let Some(layer) = master.and_then(|id| scene.layers().get(id)) {
                layer_row(ui, scene, layer, columns, state, &mut response);
            }

            // A channel per light that is already keyed, plus the one currently
            // selected so it can be keyed — on the document timeline only, since
            // lights are global. Cloned ids first to avoid holding a scene borrow
            // across the row draws.
            //
            // **Every light is a row, in its place in the stack.** A light at
            // the top lights everything and sits here, above the layers; one
            // dragged down between two layers sits there and lights only what
            // is below it. See `Scene::place_light`.
            let lights_in = |slot: Option<LayerId>| -> Vec<LightId> {
                if !scene.edit_path().is_empty() {
                    return Vec::new();
                }
                scene
                    .lights()
                    .lights
                    .iter()
                    .filter(|l| scene.light_slot(l.id) == slot)
                    .map(|l| l.id)
                    .collect()
            };
            for id in lights_in(None) {
                if let Some(light) = scene.lights().get(id) {
                    light_row(ui, scene, light, columns, state, &mut response);
                }
            }

            // The node table is rebuilt every frame the view is on: rows come
            // and go with the scroll, and a stale position would draw a
            // connector to where a layer used to be.
            if state.parenting_view {
                parenting::clear_nodes(ui.ctx());
            }

            let layer_ids: Vec<LayerId> = scene.layers().iter().map(|l| l.id).collect();
            let mut reveal = state.reveal_layer;
            while let Some(id) = reveal
                && state.row_filter.row_hidden(scene.layers(), id)
            {
                reveal = scene.layers().get(id).and_then(|l| l.parent);
            }
            for id in layer_ids {
                // I2: a row nested inside a collapsed folder is not drawn —
                // neither its own row nor a light keyed to it — though the
                // folder's own row always is. Collapse never touches the
                // stage; see `LayerStack::is_row_hidden`.
                // L1: and a row the layer filter or search leaves out.
                if state.row_filter.row_hidden(scene.layers(), id) {
                    continue;
                }
                for light_id in lights_in(Some(id)) {
                    if let Some(light) = scene.lights().get(light_id) {
                        light_row(ui, scene, light, columns, state, &mut response);
                    }
                }
                if master == Some(id) {
                    continue;
                }
                let Some(layer) = scene.layers().get(id) else {
                    continue;
                };
                let top = ui.cursor().min.y;
                layer_row(ui, scene, layer, columns, state, &mut response);
                if reveal == Some(id) {
                    // **Brought to the middle**, on screen already or not, so
                    // the picked object's row is always in the same place to
                    // look. Up or down only: the frame the grid shows stays.
                    let clip = ui.clip_rect();
                    let row = egui::Rect::from_x_y_ranges(clip.x_range(), top..=ui.cursor().min.y);
                    ui.scroll_to_rect(row, Some(egui::Align::Center));
                }
            }

            // The rows a frame drag covers, now that every row has been laid out.
            frame_drag_select(ui, scene, columns, state, &mut response);
            frame_move_autoscroll(ui, scene, state);

            // **The playhead runs down through every row.** Animate's playhead
            // is one line from the ruler to the bottom of the timeline, so the
            // current frame can be read on any layer; the per-cell wash alone
            // marked only the camera, the lights and the selected layer. Drawn
            // over the rows, clipped to the frame grid so it never crosses the
            // pinned layer names, and down to the bottom of the view even when
            // the layers end above it.
            draw_playhead_line(
                ui,
                rows_left,
                rows_top,
                state.current_frame,
                state.frame_width,
            );

            // **Connectors last**, over every row, because a link crosses the
            // rows between its two ends and would otherwise be painted over by
            // whichever row was drawn next.
            if state.parenting_view {
                let nodes = parenting::nodes(ui.ctx());
                if let Some((dragged, at)) = parenting::take_dropped(ui.ctx()) {
                    // **Onto a folder: into the folder**, its link left as it
                    // is. A folder draws nothing, so following one would move
                    // nothing; and it used to look as if the drop had failed.
                    if let Some(folder) = parenting::folder_at(ui.ctx(), at).filter(|f| *f != dragged) {
                        let row = scene.layer_index(folder).unwrap_or(0);
                        response.move_layer = Some((dragged, row + 1, Some(folder)));
                    } else {
                        let dropped_on = parenting::node_at(&nodes, at);
                        response.set_follows = parenting::drop_decision(scene.layers(), dragged, dropped_on)
                            .map(|parent| (dragged, parent));
                    }
                }
                let at = |id: LayerId| nodes.iter().find(|(l, _)| *l == id).map(|(_, p)| *p);
                let painter = ui.painter_at(ui.clip_rect());
                for (id, from) in &nodes {
                    let Some(parent) = scene.layers().get(*id).and_then(|l| l.follows) else {
                        continue;
                    };
                    // A parent scrolled out of view has no end to draw to.
                    let Some(to) = at(parent) else { continue };
                    let colour = scene
                        .layers()
                        .get(parent)
                        .map(|l| {
                            let [r, g, b, _] = l.color.to_rgba8().to_u8_array();
                            Color32::from_rgb(r, g, b)
                        })
                        .unwrap_or_else(Palette::text_dim);
                    parenting::connector(&painter, *from, to, colour);
                }
            }

            // **A Shot's end marker.** Frames past a shot's own playing
            // length are kept, never deleted (see
            // `docs/SEQUENCE_SETUPS_PLAN.md` "Setups are stamped, never
            // linked"), so they still show here — greyed, past a marker at
            // the end — rather than vanish. Drawn last, over every row, the
            // same reason connectors are.
            if let Some(end) = state.shot_end
                && end < columns
            {
                let cell_width = state.frame_width;
                let grid_left = ui.min_rect().min.x + LAYER_COLUMN;
                let x0 = grid_left + end as f32 * cell_width;
                let x1 = grid_left + columns as f32 * cell_width;
                let area = egui::Rect::from_min_max(
                    egui::pos2(x0, ui.min_rect().min.y),
                    egui::pos2(x1, ui.min_rect().max.y),
                );
                let painter = ui.painter_at(ui.clip_rect());
                painter.rect_filled(area, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 90));
                painter.line_segment(
                    [egui::pos2(x0, area.min.y), egui::pos2(x0, area.max.y)],
                    egui::Stroke::new(2.0, Palette::warning()),
                );
            }

            // The ruler, last: over the rows scrolled up under it, and the
            // one a click there reaches.
            let pinned = ruler_slot.translate(egui::vec2(0.0, (ui.clip_rect().min.y - ruler_slot.min.y).max(0.0)));
            ruler(ui, pinned, scene, columns, *scene.looping(), state, &mut response);
        });

    ui.set_style(panel_style);
    if ui.input(|i| i.pointer.any_released()) {
        // A frame drag ends here, with every row it crossed collected.
        let drag = ui
            .ctx()
            .data(|d| d.get_temp::<FrameVerticalDrag>(egui::Id::new("timeline_frame_vertical_drag")));
        if let Some(drag) = drag
            && let Some(layers) = response.select_layers.clone()
            && let Some(&first) = layers.first()
        {
            let anchor = drag.anchor_layer.filter(|a| layers.contains(a)).unwrap_or(first);
            response.select_cells = Some(crate::TimelineSelection::new(
                layers,
                drag.start_frame,
                drag.current_frame,
                anchor,
                drag.start_frame,
            ));
        }
        ui.ctx().data_mut(|d| {
            d.remove_temp::<FrameVerticalDrag>(egui::Id::new("timeline_frame_vertical_drag"));
            d.remove::<FrameMoveDrag>(egui::Id::new(FRAME_MOVE_DRAG));
        });
    }

    response
}

/// New Folder, Camera and the rest of the layer tools, under the layer names
/// (New Layer and Delete Layer are on the headings' row, see `ruler`).
///
/// The same three commands the Insert menu and the Layers panel raise — the
/// buttons are a third door onto one room, not a third implementation. Delete
/// is disabled at one layer, because a document with no layers is not a state
/// Animate lets you reach and not one worth supporting here.
fn layer_tools(ui: &mut Ui, scene: &Scene, state: &TimelineState, out: &mut TimelineResponse, inline: bool) {
    // `horizontal_wrapped`, not `horizontal`: Stage 6, item 3 brought every
    // button on this row up to `Tokens::CONTROL_H`/24 px wide-or-taller,
    // which is wider, in total, than the narrowest legal window — wrapping
    // onto a second line there is what `panel_bottom`'s own comment (above)
    // means by letting this panel grow to fit it, the same trade the
    // Library's action row already makes for the same reason.
    ui.horizontal_wrapped(|ui| {
        ui.add_space(4.0);
        // Stage 6, item 3: `.small()`/`small_button` opt out of the theme's
        // `interact_size.y` minimum (`Tokens::CONTROL_H`, 24 px) — fine for
        // dense inline text, wrong for the row's clickable buttons, which the
        // hit-target audit walks like any other. `LAYER_TOOLS_HEIGHT` above
        // already reserves the room for them at full size.
        // New Layer and Delete Layer are on the headings' row above the
        // layer names (see `ruler`), beside hide/lock/outline all.
        // **The rest, as many as fit.** On the timeline's header line each
        // goes on the line while there is room for it, and whatever does not
        // fit is kept under More at the end — nothing is ever cut off out of
        // reach, as it was when the line scrolled sideways with no bar to
        // say so. In the strip under the layers there is room for them all.
        // **Parent, Depth and Column under More** on the header line (user
        // 2026-11-28: "hide parent, depth, column in More"), whatever the
        // room; Folder, Camera and Shadows go there too only when the line
        // runs out.
        let items = [
            ToolItem::Folder,
            ToolItem::Camera,
            ToolItem::Shadows,
            ToolItem::Filter,
            ToolItem::Search,
            ToolItem::Compact,
            ToolItem::Focus,
            ToolItem::Locked,
            ToolItem::Protect,
            ToolItem::Count,
            ToolItem::Size,
        ];
        let always_more = [ToolItem::Parent, ToolItem::Depth, ToolItem::Column];
        if !inline {
            for item in items.iter().take(3).chain(always_more.iter()).chain(items.iter().skip(3)) {
                tool_item(ui, *item, scene, state, out, false);
            }
            return;
        }
        // "More" at full size and its spacing. The room left is measured on
        // the line itself, so this need not be generous.
        const MORE: f32 = 58.0;
        // More always holds Parent, Depth and Column, so room is kept for it.
        let keep = MORE;
        let mut overflow = Vec::new();
        for (i, item) in items.into_iter().enumerate() {
            // What is left of *this* line: in a wrapping row egui's
            // `available_width` is the whole line's, so what did not fit
            // used to wrap onto a second line the header clips away.
            let left = ui.max_rect().right() - ui.cursor().min.x;
            let rest_fits = items[i..].iter().map(|it| it.width(state)).sum::<f32>() + keep <= left;
            if overflow.is_empty() && (rest_fits || item.width(state) + MORE <= left) {
                tool_item(ui, item, scene, state, out, true);
            } else {
                overflow.push(item);
            }
        }
        // **One "More" for everything the one-line header leaves off**: the
        // layer tools that did not fit, and the playback row's stage
        // commands (unless one is mid-way, when it is on the row).
        {
            ui.menu_button("More", |ui| {
                for item in always_more {
                    ui.horizontal(|ui| tool_item(ui, item, scene, state, out, false));
                }
                for item in overflow {
                    ui.horizontal(|ui| tool_item(ui, item, scene, state, out, false));
                }
            })
            .response
            .on_hover_text("The rest of the timeline tools: Parent, Depth, Column, and whatever did not fit");
        }
    });
}

/// The layer tools after the five buttons every timeline shows, in the order
/// they are laid down — see [`layer_tools`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum ToolItem {
    Folder,
    Camera,
    Shadows,
    Parent,
    Depth,
    Column,
    Filter,
    Search,
    Compact,
    Focus,
    Locked,
    Protect,
    Count,
    Size,
}

impl ToolItem {
    /// About how wide it is drawn on the header line, spacing included.
    fn width(self, state: &TimelineState) -> f32 {
        match self {
            Self::Folder => 60.0,
            Self::Camera => 70.0,
            Self::Shadows => 74.0,
            Self::Parent => 62.0,
            Self::Depth => 58.0,
            Self::Column => 66.0,
            Self::Filter => 132.0,
            Self::Search => 96.0,
            Self::Compact => 80.0,
            Self::Focus => 62.0,
            Self::Locked => 80.0,
            Self::Protect => if state.protect_keyframes.is_some() { 240.0 } else { 86.0 },
            Self::Count => 70.0,
            Self::Size => 56.0,
        }
    }
}

/// One of the layer tools after the first five. `compact` draws Size as a
/// menu rather than its two sliders.
fn tool_item(ui: &mut Ui, item: ToolItem, scene: &Scene, state: &TimelineState, out: &mut TimelineResponse, compact: bool) {
    match item {
        ToolItem::Folder => {
            // F1: spelled out — "Fld" read as a typo or an abbreviation nobody
            // had agreed on, on a button that makes the one thing a folder
            // button ought to say plainly.
            if ui
                .button("Folder")
                .on_hover_text(crate::Command::NewLayerFolder.label())
                .clicked()
            {
                out.command = Some(crate::Command::NewLayerFolder);
            }


        }
        ToolItem::Camera => {
            // **C1**: the camera row's own on/off, reachable from the layer
            // tools the same way a layer's own eye is reachable from its row —
            // Animate keeps "Show/Hide Camera" beside its layer buttons rather
            // than making it a menu a user has to already know exists.
            let camera_on = scene.camera().enabled;
            if ui
                .add(egui::Button::new("Camera").selected(camera_on))
                .on_hover_text(if camera_on {
                    "The camera layer is on (highlighted) \u{2014} click to disable it; its keyframes are kept for when it is enabled again"
                } else {
                    "The camera layer is off \u{2014} click to enable it"
                })
                .clicked()
            {
                out.command = Some(crate::Command::ToggleCamera);
            }
        }
        ToolItem::Shadows => {
            // The Shadow layer, beside the Camera's button, added and removed the
            // same way.
            let shadows_on = scene.shadow_layer().enabled;
            if ui
                .add(egui::Button::new("Shadows").selected(shadows_on))
                .on_hover_text(if shadows_on {
                    "Remove the Shadow layer \u{2014} its keyframes are kept for when it is added again"
                } else {
                    "Add the Shadow layer: a row under the Camera's that gives each object on the stage its own shadow"
                })
                .clicked()
            {
                out.command = Some(crate::Command::ToggleShadowLayer);
            }

        }
        ToolItem::Parent => {
            // **Animate's parenting view**, on the same strip as the layer tools
            // because it is one: it changes what the layer column is for. A toggle
            // rather than a mode you have to leave — the frame grid and every
            // switch keep working while it is on.
            if ui
                .add(
                    // **Named, not a pictogram.** This was three box-drawing
                    // characters meant to look like two nodes on a wire. The
                    // bundled fonts do not have them, so the one control that turns
                    // on the whole parenting view drew as an empty box — which is
                    // why it could not be found.
                    egui::Button::new("Parent").selected(state.parenting_view),
                )
                .on_hover_text(
                    "Parenting view: the layer column becomes a node graph. Drag a \
                     layer's node onto another to make it follow that layer, or onto \
                     empty space to detach it.",
                )
                .clicked()
            {
                out.toggle_parenting = true;
            }

        }
        ToolItem::Depth | ToolItem::Column => {
            let depth = item == ToolItem::Depth;
        // **Layer depth, in the timeline.** Animate keeps this beside the layer
        // names because depth is a property of a *layer*, read down the stack:
        // the question is always "which of these is in front", and a panel on
        // the far side of the window cannot answer it next to the layer it is
        // about.
        if depth && ui
            .add(egui::Button::new("Depth").selected(state.depth_view))
            .on_hover_text(
                "Depth view: the layer column shows how far each layer sits \
                 from the camera. Drag a number to move that layer in space.",
            )
            .clicked()
        {
            out.toggle_depth = true;
        }

        // **One click for a whole column**: the playhead frame on every shown
        // layer, scrolled out of view or not — the same selection as a drag
        // from the top row to the bottom, or Option-clicking a frame.
        if !depth && ui
            .button("Column")
            .on_hover_text(
                "Select this frame on every layer (Option-click a frame does the same)",
            )
            .clicked()
            && let Some(&anchor) = display_rows(scene, &state.row_filter).first()
        {
            out.select_cells = Some(column_selection(
                scene,
                &state.row_filter,
                state.current_frame,
                state.active_layer.unwrap_or(anchor),
            ));
        }

        }
        ToolItem::Count => {
            // The count is the one thing about the layer stack that is not
            // visible when the list is scrolled.
            ui.label(egui::RichText::new(format!("{} layers", scene.layers().len())).small().weak());
        }
        ToolItem::Filter => {
            // **L1: the layer filter.** Hide empty rows, or show only what is
            // on the playhead frame — view only, never the film.
            let mut filter = state.layer_filter;
            egui::ComboBox::from_id_salt("timeline-layer-filter")
                .width(112.0)
                .selected_text(filter.label())
                .show_ui(ui, |ui| {
                    for option in LayerFilter::EVERY {
                        ui.selectable_value(&mut filter, option, option.label());
                    }
                })
                .response
                .on_hover_text("Which layer rows to show");
            if filter != state.layer_filter {
                out.set_layer_filter = Some(filter);
            }
        }
        ToolItem::Search => {
            let mut search = state.layer_search.clone();
            if ui
                .add(
                    egui::TextEdit::singleline(&mut search)
                        .id_salt("timeline-layer-search")
                        .hint_text("Find layer")
                        .desired_width(80.0),
                )
                .on_hover_text("Show only layers whose name contains this")
                .changed()
            {
                out.set_layer_search = Some(search);
            }
            if state.row_filter.hidden_count > 0
                && ui
                    .add(
                        egui::Label::new(
                            egui::RichText::new(format!("{} hidden", state.row_filter.hidden_count))
                                .small()
                                .color(Palette::warning()),
                        )
                        .sense(Sense::click()),
                    )
                    .on_hover_text("Show all layers")
                    .clicked()
            {
                out.set_layer_filter = Some(LayerFilter::All);
                out.set_layer_search = Some(String::new());
            }
        }
        ToolItem::Compact => {
            if ui
                .add(egui::Button::new("Compact").selected(state.compact))
                .on_hover_text("Short rows, to see more layers at once")
                .clicked()
            {
                out.toggle_compact = true;
            }
        }
        ToolItem::Focus => {
            // L3: Focus selection — open the active layer's folders, close the rest.
            if ui
                .add(egui::Button::new("Focus").selected(state.focus_folders))
                .on_hover_text("Open the active layer's folder and close the other folders")
                .clicked()
            {
                out.toggle_focus_folders = true;
            }
        }
        ToolItem::Locked => {
            if ui
                .add(egui::Button::new("\u{1F513} Locked").selected(state.frames_on_locked_layers))
                .on_hover_text(
                    "Edit Frames on Locked Layers \u{2014} insert and remove frames and \
                     keyframes, tweens, and move, cut or paste frames on locked layers too. \
                     The lock still keeps their artwork from being clicked or drawn over.",
                )
                .clicked()
            {
                out.toggle_frames_on_locked_layers = true;
            }
        }
        ToolItem::Protect => {
            // K2: Protect Other Keyframes — the lock, and its scope beside it.
            if ui
                .add(egui::Button::new("\u{1F512} Protect").selected(state.protect_keyframes.is_some()))
                .on_hover_text(
                    "Protect Other Keyframes \u{2014} an edit inside a shared symbol opened \
                     from the stage changes only the clicked keyframe (a copy is made); \
                     Auto Keyframe stays on",
                )
                .clicked()
            {
                out.toggle_protect_keyframes = true;
            }
            if let Some(scope) = state.protect_keyframes {
                let name = |s: buzz_scene::ProtectScope| match s {
                    buzz_scene::ProtectScope::ThisKeyframe => "This keyframe",
                    buzz_scene::ProtectScope::FromHere => "This keyframe and later",
                };
                let mut picked = scope;
                egui::ComboBox::from_id_salt("protect_scope")
                    .selected_text(name(scope))
                    .show_ui(ui, |ui| {
                        for s in [buzz_scene::ProtectScope::ThisKeyframe, buzz_scene::ProtectScope::FromHere] {
                            ui.selectable_value(&mut picked, s, name(s));
                        }
                    });
                if picked != scope {
                    out.set_protect_scope = Some(picked);
                }
            }
        }
        ToolItem::Size => {
            // **The two zooms**, frame width and row height: sliders, because
            // the useful size depends on the film. On the header line they
            // open from a Size button.
            if compact {
                ui.menu_button("Size", |ui| size_controls(ui, state, out))
                    .response
                    .on_hover_text("Frame width and row height");
            } else {
                ui.separator();
                size_controls(ui, state, out);
            }
        }
    }
}

/// The frame width and row height sliders, and Reset.
fn size_controls(ui: &mut Ui, state: &TimelineState, out: &mut TimelineResponse) {
    let mut width = state.frame_width;
    let mut rows = state.row_scale;

    // **The numbers are shown.** A bare slider says a size can be changed
    // and not what it currently is, which is the one thing somebody
    // matching two documents needs.
    ui.label(egui::RichText::new("frame width").small().weak());
    if ui
        .add(
            egui::Slider::new(&mut width, crate::workspace::FRAME_WIDTH_RANGE)
                .suffix(" px")
                .fixed_decimals(0)
                .handle_shape(egui::style::HandleShape::Rect { aspect_ratio: 0.5 }),
        )
        .on_hover_text("How wide one frame is drawn")
        .changed()
    {
        out.set_frame_width = Some(width);
    }

    ui.label(egui::RichText::new("row height").small().weak());
    if ui
        .add(
            egui::Slider::new(&mut rows, crate::workspace::ROW_SCALE_RANGE)
                .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
                .handle_shape(egui::style::HandleShape::Rect { aspect_ratio: 0.5 }),
        )
        .on_hover_text("How tall each layer's row is")
        .changed()
    {
        out.set_row_scale = Some(rows);
    }

    if ui
        .button("Reset")
        .on_hover_text("Back to the standard frame and row size")
        .clicked()
    {
        out.set_frame_width = Some(Metrics::FRAME_WIDTH);
        out.set_row_scale = Some(1.0);
    }
}

/// Playback controls and readouts.
fn transport(ui: &mut Ui, scene: &Scene, state: &TimelineState, out: &mut TimelineResponse) {
    // **Centred, and centred a frame late.** egui lays widgets out as it draws
    // them, so the row's width is not known until it has been drawn; the width
    // from the previous frame decides the leading space. The row's contents
    // change rarely — and when they do, by one button — so the correction
    // lands within a frame and is not visible.
    let id = ui.id().with("transport-width");
    let previous: f32 = ui.memory(|m| m.data.get_temp(id)).unwrap_or(0.0);
    let leading = ((ui.available_width() - previous) * 0.5).max(0.0);

    ui.horizontal(|ui| {
        ui.add_space(leading);
        let start = ui.cursor().min.x;
        transport_controls(ui, scene, state, out, false, TransportPart::All);
        let width = ui.cursor().min.x - start;
        if width > 0.0 {
            ui.memory_mut(|m| m.data.insert_temp(id, width));
        }
    });
}

/// The transport strip's symbols, drawn like Animate's — icon buttons, not
/// text. Every one of these — including the six the user's own icon sheet
/// once supplied a raster outline mask for (`Play`, `PreviousFrame`,
/// `NextFrame`, `OnionSkin`, `AddFrame`) — is now a hand-authored painter
/// path, the same choice `icons.rs` makes for the tool strip and for the
/// same reason: a mask cut from the sheet read as a blob at 20 px, and a
/// path drawn for the button's own size does not.
#[derive(Clone, Copy)]
enum Glyph {
    First,
    Pause,
    Last,
    AutoKey,
    EditMultiple,
    Loop,
    InsertKey,
    InsertBlank,
    Play,
    PreviousFrame,
    NextFrame,
    OnionSkin,
    AddFrame,
}

impl Glyph {
    /// Every variant — walked by the two tests below, the same way
    /// `icons.rs`'s `all_tools()` is walked by its own bounds and
    /// draws-something tests.
    #[cfg(test)]
    const ALL: [Glyph; 13] = [
        Glyph::First,
        Glyph::Pause,
        Glyph::Last,
        Glyph::AutoKey,
        Glyph::EditMultiple,
        Glyph::Loop,
        Glyph::InsertKey,
        Glyph::InsertBlank,
        Glyph::Play,
        Glyph::PreviousFrame,
        Glyph::NextFrame,
        Glyph::OnionSkin,
        Glyph::AddFrame,
    ];
}

/// A small square icon button, ghost-styled like every other icon-only
/// control (Stage 2, item 3 of `docs/WORKSPACE_DESIGN_PLAN.md`): no fill at
/// rest, `hover` on hover, `active` fill with the accent glyph when its mode
/// is on. Its glyph is painted rather than text — `Glyph` covers marks (go to
/// first/last frame, loop) with no settled Unicode codepoint — so it stays
/// its own small helper rather than calling `buzz_ui::widgets::icon_button`,
/// which draws `icon: &str`.
fn icon_button(ui: &mut Ui, active: bool, tip: &str, glyph: Glyph) -> bool {
    // **Tried at `Tokens::CONTROL_H` (24), reverted to 22.** A dozen of these
    // sit side by side in one un-wrapped row (`transport`, centred, not
    // wrapped — a playback strip whose buttons rearrange mid-row would be
    // its own usability problem); two points each was enough, over that many
    // buttons, to overrun the window in `dock_geometry_tests::the_stage_never_reaches_into_a_dock_column`'s
    // narrowest legal one. Left at 22 rather than solved properly (auditing
    // what the transport can drop first) in the time this pass had. Still
    // inside the Timeline dock's own hit-target exemption in
    // `hit_target_tests` — the same one the frame grid uses — so this is a
    // recorded gap, not a silently accepted one.
    let size = egui::vec2(22.0, 22.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let bg = if active {
        Some(Palette::selected())
    } else if resp.hovered() {
        Some(Palette::hover())
    } else {
        None
    };
    if let Some(bg) = bg {
        ui.painter().rect_filled(rect, 3.0, bg);
    }
    // On the active fill, the role made to be read against it — the fill is
    // the accent itself, so accent-coloured ink drew Pause blue on blue and
    // the button looked empty while playing. Same fix as the tool buttons'.
    let ink = if active {
        Palette::selected_text()
    } else {
        crate::icon_sheet::ink()
    };
    // The user's icon sheet where it has the mark; the painted glyph where it
    // does not (first/last frame, loop, auto-key and the rest).
    match sheet_glyph(glyph) {
        Some(icon) => crate::icon_sheet::paint(ui.painter(), rect.shrink(4.0), icon, ink),
        None => draw_glyph(ui.painter(), rect.shrink(6.0), glyph, ink),
    }

    // Stage 6, item 4: this button paints its own glyph rather than text, so
    // it carries no accessible name unless one is set explicitly — the same
    // string the tooltip already shows.
    let enabled = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, tip));

    resp.on_hover_text(tip).clicked()
}

/// The icon sheet's picture for a transport glyph, where it has one.
fn sheet_glyph(glyph: Glyph) -> Option<crate::icon_sheet::SheetIcon> {
    use crate::icon_sheet::SheetIcon as S;
    Some(match glyph {
        Glyph::Play => S::Play,
        Glyph::PreviousFrame => S::PreviousFrame,
        Glyph::NextFrame => S::NextFrame,
        Glyph::OnionSkin => S::OnionSkin,
        Glyph::AddFrame => S::AddFrame,
        Glyph::InsertKey => S::Keyframe,
        _ => return None,
    })
}

/// `glyph`'s shapes, positioned absolutely inside `r` — split out from
/// [`draw_glyph`] the same way `icons.rs`'s `tool_shapes` is split from
/// `tool_icon`: a `Vec<Shape>` is what a test can look at, and a painted mark
/// that silently drew nothing is exactly the failure worth catching.
fn glyph_shapes(r: egui::Rect, g: Glyph, c: Color32) -> Vec<Shape> {
    let mut out = Vec::new();
    let s = Stroke::new(1.5, c);
    let at = |x: f32, y: f32| egui::pos2(r.min.x + r.width() * x, r.min.y + r.height() * y);
    let tri = |a: egui::Pos2, b: egui::Pos2, d: egui::Pos2| -> Shape {
        Shape::convex_polygon(vec![a, b, d], c, Stroke::NONE)
    };
    let bar = |x0: f32, x1: f32| -> Shape {
        Shape::rect_filled(egui::Rect::from_min_max(at(x0, 0.08), at(x1, 0.92)), 0.0, c)
    };
    match g {
        Glyph::Pause => {
            out.push(bar(0.22, 0.4));
            out.push(bar(0.6, 0.78));
        }
        Glyph::First => {
            out.push(bar(0.12, 0.24));
            out.push(tri(at(0.92, 0.1), at(0.92, 0.9), at(0.34, 0.5)));
        }
        Glyph::Last => {
            out.push(bar(0.76, 0.88));
            out.push(tri(at(0.08, 0.1), at(0.08, 0.9), at(0.66, 0.5)));
        }
        // Previous/Next Frame carry the same bar-and-triangle mark as
        // First/Last — the user's own icon sheet draws its Previous Frame
        // and Next Frame icons that way, and the design brief groups all
        // four under one description, "bar + triangle".
        Glyph::PreviousFrame => {
            out.push(bar(0.12, 0.24));
            out.push(tri(at(0.92, 0.1), at(0.92, 0.9), at(0.34, 0.5)));
        }
        Glyph::NextFrame => {
            out.push(bar(0.76, 0.88));
            out.push(tri(at(0.08, 0.1), at(0.08, 0.9), at(0.66, 0.5)));
        }
        // Play: a plain triangle, no bar — one of the few solid accents the
        // design brief names outright.
        Glyph::Play => {
            out.push(tri(at(0.24, 0.14), at(0.24, 0.86), at(0.84, 0.5)));
        }
        // A key, as a filled diamond.
        Glyph::AutoKey => {
            out.push(tri(at(0.5, 0.1), at(0.12, 0.5), at(0.5, 0.9)));
            out.push(tri(at(0.5, 0.1), at(0.88, 0.5), at(0.5, 0.9)));
        }
        // Several frames at once — three columns.
        Glyph::EditMultiple => {
            for x in [0.16, 0.44, 0.72] {
                out.push(Shape::rect_filled(
                    egui::Rect::from_min_max(at(x, 0.15), at(x + 0.12, 0.85)),
                    0.0,
                    c,
                ));
            }
        }
        // A loop — a ring with an arrowhead.
        Glyph::Loop => {
            out.push(Shape::circle_stroke(r.center(), r.width() * 0.3, s));
            out.push(tri(at(0.62, 0.02), at(0.98, 0.14), at(0.66, 0.32)));
        }
        // Insert Keyframe / Blank Keyframe — a filled dot, a hollow dot:
        // Animate's own marks for the two.
        Glyph::InsertKey => {
            out.push(Shape::circle_filled(r.center(), r.width() * 0.24, c));
        }
        Glyph::InsertBlank => {
            out.push(Shape::circle_stroke(r.center(), r.width() * 0.24, s));
        }
        // Three offset rounded rectangles, stepping back and up-left, the
        // front one filled — a stack of frames rather than one frame, thrice.
        Glyph::OnionSkin => {
            out.push(Shape::rect_stroke(
                egui::Rect::from_min_max(at(0.10, 0.14), at(0.58, 0.62)),
                2.0,
                s,
                StrokeKind::Middle,
            ));
            out.push(Shape::rect_stroke(
                egui::Rect::from_min_max(at(0.22, 0.24), at(0.70, 0.72)),
                2.0,
                s,
                StrokeKind::Middle,
            ));
            out.push(Shape::rect_filled(
                egui::Rect::from_min_max(at(0.34, 0.34), at(0.86, 0.82)),
                2.0,
                c,
            ));
        }
        // A frame with a plus — a keyframe added.
        Glyph::AddFrame => {
            out.push(Shape::rect_stroke(
                egui::Rect::from_min_max(at(0.12, 0.12), at(0.88, 0.88)),
                2.0,
                s,
                StrokeKind::Middle,
            ));
            out.push(Shape::line_segment([at(0.5, 0.30), at(0.5, 0.70)], s));
            out.push(Shape::line_segment([at(0.30, 0.5), at(0.70, 0.5)], s));
        }
    }
    out
}

/// Paint [`glyph_shapes`] straight to `p`.
fn draw_glyph(p: &egui::Painter, r: egui::Rect, g: Glyph, c: Color32) {
    p.extend(glyph_shapes(r, g, c));
}

/// Which part of the playback row to draw: all of it, or — on the one-line
/// header, where the play buttons sit in the middle — the five play buttons
/// or everything after them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TransportPart {
    All,
    Play,
    Rest,
}

fn transport_controls(
    ui: &mut Ui,
    scene: &Scene,
    state: &TimelineState,
    out: &mut TimelineResponse,
    compact: bool,
    part: TransportPart,
) {
    {
        // Each button names the keys that do the same, from the user's keymap.
        let tip = |label: &str, command: crate::Command| match state.key_names.get(&command).filter(|k| !k.is_empty()) {
            Some(keys) => format!("{label} ({keys})"),
            None => label.to_string(),
        };
        if part != TransportPart::Rest {
        if icon_button(ui, false, &tip("Go to first frame", crate::Command::FirstFrame), Glyph::First) {
            out.go_to_start = true;
        }
        if icon_button(ui, false, &tip("Previous frame", crate::Command::PreviousFrame), Glyph::PreviousFrame) {
            out.step -= 1;
        }
        // Play and Pause share one button, switching face with `playing` —
        // both painted glyphs now, the same as every other transport icon.
        let play_tip = tip("Play or pause", crate::Command::PlayPause);
        let play_clicked = if state.playing {
            icon_button(ui, true, &play_tip, Glyph::Pause)
        } else {
            icon_button(ui, false, &play_tip, Glyph::Play)
        };
        if play_clicked {
            out.toggle_play = true;
        }
        if icon_button(ui, false, &tip("Next frame", crate::Command::NextFrame), Glyph::NextFrame) {
            out.step += 1;
        }
        if icon_button(ui, false, &tip("Go to last frame", crate::Command::LastFrame), Glyph::Last) {
            out.go_to_end = true;
        }
        }
        if part == TransportPart::Play {
            return;
        }
        if part == TransportPart::All {
            ui.separator();
        }

        if icon_button(ui, state.onion_enabled, &tip("Onion skinning", crate::Command::ToggleOnionSkin), Glyph::OnionSkin) {
            out.toggle_onion = true;
        }
        if icon_button(
            ui,
            state.auto_keyframe,
            &tip(
                "Auto Keyframe \u{2014} changing anything at a frame that is not a \
                 keyframe makes one first, so the change starts here rather than \
                 reaching back to the start of the span",
                crate::Command::ToggleAutoKeyframe,
            ),
            Glyph::AutoKey,
        ) {
            out.toggle_auto_keyframe = true;
        }
        if icon_button(
            ui,
            state.edit_multiple,
            &tip(
                "Edit Multiple Frames \u{2014} every keyframe inside the onion markers \
                 is drawn solid, can be clicked, and moves together",
                crate::Command::ToggleEditMultipleFrames,
            ),
            Glyph::EditMultiple,
        ) {
            out.toggle_edit_multiple = true;
        }

        // The onion markers, which both modes above read. Animate draws them as
        // brackets on the ruler and lets you drag them; here they are two
        // numbers, shown only when something is actually using them so the
        // transport does not carry controls for a mode that is off.
        if state.onion_enabled || state.edit_multiple {
            let mut before = state.onion_before;
            let mut after = state.onion_after;
            let frames = scene.frame_count().max(1);

            ui.label(egui::RichText::new("markers").small().weak());
            ui.add(
                egui::DragValue::new(&mut before)
                    .range(0..=frames)
                    .speed(0.2),
            )
            .on_hover_text("Frames covered before the playhead");
            ui.add(
                egui::DragValue::new(&mut after)
                    .range(0..=frames)
                    .speed(0.2),
            )
            .on_hover_text("Frames covered after it");
            if ui
                .small_button("All")
                .on_hover_text("Cover the whole timeline \u{2014} Animate's Onion All")
                .clicked()
            {
                before = frames;
                after = frames;
            }

            if (before, after) != (state.onion_before, state.onion_after) {
                out.set_onion_range = Some((before, after));
            }
        }

        loop_controls(ui, scene, out);

        ui.separator();

        let fps = scene.stage().frame_rate.max(0.01);
        let elapsed = state.current_frame as f64 / fps;
        ui.label(format!("Frame {}", state.current_frame + 1));

        // **How long the film is.** F5 and Shift+F5 add and remove a frame on
        // one layer at a time, which is the right tool inside a scene and a
        // poor one for "make this shot four seconds". This is the length
        // itself: dragging it extends every layer, or trims them.
        ui.label(egui::RichText::new("of").small().weak());
        let mut frames = scene.frame_count().max(1);
        if ui
            .add(
                egui::DragValue::new(&mut frames)
                    .range(1..=16_000)
                    .speed(0.25),
            )
            .on_hover_text("How many frames the document is \u{2014} every layer follows")
            .changed()
        {
            out.set_frame_count = Some(frames);
        }
        ui.label(
            egui::RichText::new(format!(
                "{:.0} fps · {elapsed:.2} s of {:.2} s",
                fps,
                scene.duration_seconds()
            ))
            .small()
            .weak(),
        );

        // In the row rather than pinned to the right edge: a right-aligned
        // group takes all the width that is left, which would leave nothing to
        // centre the row within.
        ui.separator();
        // Insert Frame is the one of the three with its own icon — Remove
        // Frame's own button lives only in the frame context menu as a text
        // item, and nothing here is called "duplicate", so Delete Frame and
        // Duplicate Frame stay unwired: there is nowhere this panel already
        // draws an icon for either.
        {
            let action = FrameAction::InsertFrame;
            let tip = format!("{} ({})", action.label(), action.shortcut_text());
            if icon_button(ui, false, &tip, Glyph::AddFrame) {
                out.action = Some(action);
            }
        }
        for (action, glyph) in [
            (FrameAction::InsertKeyframe, Glyph::InsertKey),
            (FrameAction::InsertBlankKeyframe, Glyph::InsertBlank),
        ] {
            let tip = format!("{} ({})", action.label(), action.shortcut_text());
            if icon_button(ui, false, &tip, glyph) {
                out.action = Some(action);
            }
        }

        // On the one-line header they have their own place, before the play
        // buttons (see `timeline_panel_with_tools_slot`).
        if !compact {
            stage_extras(ui, state, out);
        }
    }
}

/// **Talk Range, Copy Stage and Bring Character** — the three stage
/// commands, always on the row (user 2026-11-28): on the playback row in the
/// two-row layout, just before the play buttons on the one-line header.
fn stage_extras(ui: &mut Ui, state: &TimelineState, out: &mut TimelineResponse) {
    let (talk, copy, bring) = (true, true, true);
    if talk {
        // **Talk Range**: one button, two presses, marked by hand — a click
        // marks the start on the playhead; then it reads End Range, and a
        // click after moving the playhead forward marks the end there (on the
        // same frame, the end is taken from the line spoken there). A
        // right-click clears them. Counted once there are some.
        ui.separator();
        let marked = state.talk_ranges.len();
        let key = state
            .key_names
            .get(&crate::Command::MarkTalkRange)
            .filter(|k| !k.is_empty())
            .map(|k| format!(" ({k})"))
            .unwrap_or_default();
        let (label, tip) = match state.talk_range_marking {
            Some((start, end)) => (
                format!("End Range \u{00b7} {}", start + 1),
                format!(
                    "The range starts on frame {}. Move the playhead to the last frame they talk on and press to end it there (frame {} now){key}. \
                     Pressed on its first frame, the end is where the line spoken there ends.",
                    start + 1,
                    end + 1
                ),
            ),
            None => (
                if marked == 0 { "Talk Range".to_string() } else { format!("Talk Ranges \u{00b7} {marked}") },
                format!(
                    "Mark the start of a range a talking command (Shift+A) runs over, on the playhead{key}; then move to its last frame and press End Range, and pick who talks in it. \
                     Right-click to clear every range."
                ),
            ),
        };
        let button = egui::Button::new(egui::RichText::new(label).small()).selected(marked > 0 || state.talk_range_marking.is_some());
        let response = ui.add(button).on_hover_text(tip);
        if response.clicked() {
            out.command = Some(crate::Command::MarkTalkRange);
        }
        // While one is being marked, its start can be put right: started
        // over on the playhead, or the range let go of altogether.
        if state.talk_range_marking.is_some() {
            if response.secondary_clicked() {
                out.restart_talk_range = Some(false);
            }
            if ui
                .small_button("Start Here")
                .on_hover_text("Start the range on the frame the playhead is on instead")
                .clicked()
            {
                out.restart_talk_range = Some(true);
            }
            if ui.small_button("\u{2715}").on_hover_text("Let go of this range without marking it").clicked() {
                out.restart_talk_range = Some(false);
            }
        } else if response.secondary_clicked() && marked > 0 {
            out.command = Some(crate::Command::ClearTalkRanges);
        }

    }
    if copy {
        if !talk {
            ui.separator();
        }
        // **Copy / Paste Stage**: one button, two presses — here, then on
        // the frame to paste at.
        let (label, tip) = match state.stage_copied {
            None => ("Copy Stage".to_string(), "Copy everything on the stage at this frame, every layer, and the camera's position and zoom. Then go to another frame and press again to paste it there.".to_string()),
            Some(from) => (
                format!("Paste Stage \u{00b7} {}", from + 1),
                format!("Paste the stage copied at frame {} here, every symbol set to this frame's number. The copy stays: press on more frames to paste it again. \u{2715} or right-click lets go of it.", from + 1),
            ),
        };
        let button = egui::Button::new(egui::RichText::new(label).small()).selected(state.stage_copied.is_some());
        let pressed = ui.add(button).on_hover_text(tip);
        if pressed.clicked() {
            out.command = Some(crate::Command::CopyPasteStage);
        }
        // Holding a copy: let go of it, to copy something else.
        if state.stage_copied.is_some()
            && (pressed.secondary_clicked()
                || ui
                    .small_button("\u{2715}")
                    .on_hover_text("Clear Stage Copy \u{2014} let go of the copied stage, so the next press copies again")
                    .clicked())
        {
            out.command = Some(crate::Command::ClearStageCopy);
        }
    }
    if bring {
        // **Bring Character Here**, beside it: a character from other frames,
        // another scene or another open file, here with its frames aligned.
        if ui
            .add(egui::Button::new(egui::RichText::new("Bring Character").small()))
            .on_hover_text("Put a character from another frame, scene or open file here, its frame number set to this frame's")
            .clicked()
        {
            out.command = Some(crate::Command::BringCharacterHere);
        }
    }
}


/// The looping section's controls.
///
/// Animate's loop is a preview toggle. This one is part of the document and
/// the export repeats it, so the count is here beside the range: what the
/// numbers say is what the finished film will contain, and the readout says so
/// in frames rather than leaving it to be worked out.
fn loop_controls(ui: &mut Ui, scene: &Scene, out: &mut TimelineResponse) {
    ui.separator();

    let region = *scene.looping();
    let mut edited = region;

    if icon_button(
        ui,
        region.enabled,
        "Loop — repeat a section in playback and in the export",
        Glyph::Loop,
    ) {
        edited.enabled = !region.enabled;
        // Switching it on with nothing set would loop a single frame, which
        // reads as a bug. Default to the whole timeline, which is at least
        // what "loop" plainly means.
        if edited.enabled && edited.end <= edited.start {
            edited.start = 0;
            edited.end = scene.frame_count().saturating_sub(1);
        }
    }

    if region.enabled {
        // Shown one-based, like every other frame number in the timeline.
        let mut first = region.start + 1;
        let mut last = region.end + 1;
        let mut repeats = region.repeats;
        let frames = scene.frame_count().max(1);

        ui.label(egui::RichText::new("from").small().weak());
        ui.add(
            egui::DragValue::new(&mut first)
                .range(1..=frames)
                .speed(0.2),
        )
        .on_hover_text("First frame of the section");
        ui.label(egui::RichText::new("to").small().weak());
        ui.add(egui::DragValue::new(&mut last).range(1..=frames).speed(0.2))
            .on_hover_text("Last frame, inclusive");
        ui.label(egui::RichText::new("\u{00D7}").small().weak());
        ui.add(
            egui::DragValue::new(&mut repeats)
                .range(1..=MAX_REPEATS)
                .speed(0.1),
        )
        .on_hover_text("How many times it plays in total");

        edited.start = first.saturating_sub(1);
        edited.end = last.saturating_sub(1);
        edited.repeats = repeats;

        let length = edited.clamped(frames).rendered_length(frames);
        ui.label(egui::RichText::new(format!("film {length}")).small().weak())
            .on_hover_text("Length of the exported film, in frames");
    }

    if edited != region {
        out.set_loop = Some(edited.clamped(scene.frame_count().max(1)));
    }
}

/// The frame-number strip, which also scrubs.
fn ruler(
    ui: &mut Ui,
    rect: egui::Rect,
    scene: &Scene,
    columns: u32,
    region: LoopRegion,
    state: &TimelineState,
    out: &mut TimelineResponse,
) {
    let cell_width = state.frame_width;
    // `rect` is pinned to the top of the view (see the caller), not laid out.
    let response = ui.interact(rect, ui.id().with("timeline-ruler"), Sense::click_and_drag());
    let grid_left = rect.min.x + LAYER_COLUMN;
    let pinned_left = ui.clip_rect().min.x;
    // Where the frames start on screen: right of the pinned layer-names
    // column. Once the grid scrolls sideways `grid_left` runs under that
    // column, so a click on its hide/lock/outline-all headings must not also
    // scrub to the hidden frame beneath it (each click on Lock All used to
    // step the playhead back, the view followed, and the next went further).
    let frames_left = grid_left.max(pinned_left + LAYER_COLUMN);
    let font = FontId::proportional(crate::theme::Tokens::TEXT_SMALL);

    // The numbers, loop band and playhead scroll with the grid, clipped to the
    // area right of the pinned layer-names column so none of it draws over the
    // headings.
    let painter = ui.painter_at(
        egui::Rect::from_min_max(egui::pos2(pinned_left + LAYER_COLUMN, rect.min.y), rect.max)
            .intersect(ui.clip_rect()),
    );
    painter.rect_filled(rect, 0.0, Palette::ruler_bg());

    // Label every fifth frame, as Animate does — or every tenth, or every
    // twentieth, once the cells are too narrow for the numbers to fit beside
    // each other. A ruler whose labels overlap is worse than one with fewer.
    let step = if cell_width >= 12.0 {
        5
    } else if cell_width >= 7.0 {
        10
    } else {
        20
    } as u32;
    // Label frame 1 and every fifth frame after — 1, 5, 10, 15 — the way
    // Animate numbers its ruler, on the one-based frame the animator sees.
    let visible = visible_columns(ui.clip_rect(), grid_left, cell_width, columns);
    for frame in visible.clone() {
        let number = frame + 1;
        if number != 1 && number % step != 0 {
            continue;
        }
        let x = grid_left + frame as f32 * cell_width;
        painter.text(
            egui::pos2(x + 1.0, rect.min.y + 2.0),
            Align2::LEFT_TOP,
            format!("{number}"),
            font.clone(),
            Palette::ruler_text(),
        );
    }

    // **Seconds**, under the numbers: a tick at each whole second and its
    // label — 1s, 2s, 3s — so a line of dialogue or a beat can be timed by eye.
    // The tick sits on the boundary where that second ends (between frames 24
    // and 25 at 24 fps) and runs the ruler's height; a fractional rate (29.97)
    // puts it between cells, where the second really falls. Labelled as often
    // as there is room for, the way the frame numbers are.
    let fps = scene.stage().frame_rate;
    if fps.is_finite() && fps > 0.0 {
        let per_second = fps as f32 * cell_width;
        let every = [1u32, 2, 5, 10, 15, 30, 60].into_iter().find(|n| *n as f32 * per_second >= 26.0).unwrap_or(120);
        let first = ((visible.start as f64) / fps).floor().max(1.0) as u32;
        let last = ((visible.end as f64) / fps).ceil() as u32;
        let seconds_font = FontId::proportional(crate::theme::Tokens::TEXT_SMALL);
        // The theme's accent, so the seconds read apart from the grey frame numbers.
        let seconds_colour = Palette::ruler_seconds();
        for second in first..=last {
            let x = grid_left + (second as f64 * fps) as f32 * cell_width;
            let labelled = second % every == 0;
            painter.line_segment(
                [egui::pos2(x, if labelled { rect.min.y + 13.0 } else { rect.max.y - 4.0 }), egui::pos2(x, rect.max.y)],
                egui::Stroke::new(1.0, seconds_colour),
            );
            if labelled {
                painter.text(
                    egui::pos2(x + 2.0, rect.max.y - 1.0),
                    Align2::LEFT_BOTTOM,
                    format!("{second}s"),
                    seconds_font.clone(),
                    seconds_colour,
                );
            }
        }
    }

    // Beat ticks, under the numbers: a small mark at each detected beat so
    // action can be keyed to the music. Drawn before the playhead, which stays
    // the brightest thing on the strip.
    for &beat in &state.beats {
        if beat >= columns {
            continue;
        }
        let x = grid_left + (beat as f32 + 0.5) * cell_width;
        painter.line_segment(
            [egui::pos2(x, rect.max.y - 5.0), egui::pos2(x, rect.max.y)],
            // The theme's own guide colour: a beat tick is a marker on the
            // ruler the same way a dragged guide is a marker on the stage.
            egui::Stroke::new(1.5, Palette::guide()),
        );
    }

    draw_loop_band(&painter, rect, grid_left, columns, region, cell_width);
    draw_talk_ranges(&painter, rect, grid_left, columns, &state.talk_ranges, cell_width);
    if let Some((start, end)) = state.talk_range_marking {
        let band = TalkRangeBand { start: start.min(end), end: start.max(end), label: "new range".into() };
        draw_talk_ranges(&painter, rect, grid_left, columns, std::slice::from_ref(&band), cell_width);
    }
    draw_playhead(&painter, rect, grid_left, state.current_frame, cell_width);

    // **P1: the grid pages to keep the playhead in view.** Animate does the
    // same during playback and when stepping — it does not leave the
    // playhead to run off the edge of the window. A manual scroll is left
    // alone otherwise: this only fires when the frame just changed (or
    // playback is running) and the playhead is not already visible, and never
    // while the user is mid-drag on the grid or the ruler itself. See
    // `playhead_follow_target`.
    {
        let last_frame_id = egui::Id::new("timeline_last_shown_frame");
        let last_frame = ui.ctx().data(|d| d.get_temp::<u32>(last_frame_id));
        let dragging = response.dragged()
            || ui
                .ctx()
                .data(|d| {
                    d.get_temp::<FrameVerticalDrag>(egui::Id::new("timeline_frame_vertical_drag"))
                })
                .is_some();
        if let Some(target_x) = playhead_follow_target(
            last_frame != Some(state.current_frame),
            state.playing,
            dragging,
            grid_left + (state.current_frame as f32 + 0.5) * cell_width,
            pinned_left,
            ui.clip_rect().max.x,
            cell_width,
        ) {
            let clip = ui.clip_rect();
            ui.scroll_to_rect(
                egui::Rect::from_min_size(
                    egui::pos2(target_x, clip.min.y),
                    egui::vec2(1.0, clip.height().max(1.0)),
                ),
                Some(egui::Align::Min),
            );
        }
        ui.ctx()
            .data_mut(|d| d.insert_temp(last_frame_id, state.current_frame));
    }

    // The pinned header over the layer-names column: the eye/lock/outline
    // headings, sitting in the same columns their switches do on each row below.
    // Clicking a heading flips that switch on every layer — Animate's hide-all,
    // lock-all, outline-all.
    let name_row = egui::Rect::from_min_size(
        egui::pos2(pinned_left, rect.min.y),
        egui::vec2(LAYER_COLUMN, rect.height()),
    );
    let head = ui.painter_at(name_row.intersect(ui.clip_rect()));
    head.rect_filled(name_row, 0.0, Palette::ruler_bg());
    let hover = ui.ctx().input(|i| i.pointer.hover_pos());
    for (column, icon) in switch_columns(name_row)
        .iter()
        .zip(crate::panels::LayerIcon::ALL)
    {
        let hovered = hover.is_some_and(|p| column.contains(p) && response.hovered());
        // **H1**: the same painted eye/lock/outline every layer row draws,
        // rather than the 8 pt words, on when every layer already has it on
        // — the heading reads as the state of the whole stack, the way its
        // switches read the state of one layer. Neutral ink (the theme's own
        // text colour) rather than any one layer's, since the heading is not
        // about a layer.
        let all_on = scene.layers().iter().all(|l| match icon {
            crate::panels::LayerIcon::Eye => l.shown(),
            crate::panels::LayerIcon::Lock => l.locked,
            crate::panels::LayerIcon::Outline => l.outline,
        });
        crate::panels::paint_layer_icon(
            &head,
            *column,
            icon,
            all_on,
            crate::panels::from_egui(Palette::text()),
            hovered,
        );
        if hovered {
            let tip = match icon {
                crate::panels::LayerIcon::Eye => "Show/Hide All Layers",
                crate::panels::LayerIcon::Lock => "Lock/Unlock All Layers",
                crate::panels::LayerIcon::Outline => "Outline All Layers",
            };
            egui::Tooltip::always_open(
                ui.ctx().clone(),
                ui.layer_id(),
                egui::Id::new(("timeline-heading-tip", icon.heading())),
                *column,
            )
            .gap(4.0)
            .show(|ui| {
                ui.label(tip);
            });
        }
        if response.clicked()
            && ui
                .ctx()
                .input(|i| i.pointer.interact_pos())
                .is_some_and(|p| column.contains(p))
        {
            out.toggle_all = Some(icon);
        }
    }

    // **New Layer and Delete Layer on the headings' row**, left of the
    // hide/lock/outline-all switches: the layer buttons beside the switches
    // that act on every layer. Added after the ruler, so a click on them is
    // theirs, not a scrub.
    let side = crate::theme::Tokens::CONTROL_H;
    let buttons = egui::Rect::from_min_size(
        egui::pos2(name_row.min.x + 4.0, name_row.center().y - side / 2.0),
        egui::vec2(2.0 * side + 4.0, side),
    );
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(buttons).layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if crate::widgets::sheet_icon_button(ui, crate::icon_sheet::SheetIcon::NewLayer, crate::Command::NewLayer.label()).clicked() {
                out.command = Some(crate::Command::NewLayer);
            }
            let can_delete = scene.layers().len() > 1 && state.active_layer.is_some();
            if ui
                .add_enabled_ui(can_delete, |ui| {
                    crate::widgets::sheet_icon_button(ui, crate::icon_sheet::SheetIcon::DeleteLayer, crate::Command::DeleteLayer.label())
                })
                .inner
                .on_disabled_hover_text(if state.active_layer.is_some() { "The last layer cannot be deleted" } else { "Select a layer first" })
                .clicked()
            {
                out.command = Some(crate::Command::DeleteLayer);
            }
        },
    );

    // Initiating drag downward from the ruler begins vertical column frame selection.
    if response.drag_started()
        && let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos())
        && pos.x >= frames_left
    {
        let at = ((pos.x - grid_left) / cell_width).max(0.0);
        let frame = at.floor() as u32;
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                egui::Id::new("timeline_frame_vertical_drag"),
                FrameVerticalDrag {
                    start_y: rect.min.y,
                    start_at: at,
                    start_frame: frame.min(columns.saturating_sub(1)),
                    current_frame: frame.min(columns.saturating_sub(1)),
                    anchor_layer: scene.layers().iter().next().map(|l| l.id),
                },
            );
        });
    }

    let is_double_click = response.double_clicked();
    let is_shift_or_ctrl = (response.clicked() || response.dragged())
        && ui.input(|i| i.modifiers.shift || i.modifiers.command || i.modifiers.ctrl);

    // Clicking, dragging or double-clicking along the ruler scrubs.
    if (response.clicked() || response.dragged() || is_double_click)
        && let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos())
        && pos.x >= frames_left
    {
        let frame = ((pos.x - grid_left) / cell_width).floor().max(0.0) as u32;
        let clamped = frame.min(columns.saturating_sub(1));
        out.scrub_to = Some(clamped);

        // Double-clicking or Shift/Ctrl-clicking a frame number on the ruler selects all layers at that frame.
        if is_double_click || is_shift_or_ctrl {
            let all_layers: Vec<_> = scene.layers().iter().map(|l| l.id).collect();
            if let Some(anchor) = all_layers.first().copied() {
                out.select_cells = Some(crate::TimelineSelection::new(
                    all_layers, clamped, clamped, anchor, clamped,
                ));
            }
        }
    }

    // **M1: the frame is captured the instant the menu opens**, not read live
    // every frame it stays on screen — see `docs/TIMELINE_LIGHTS_FOLDERS_PLAN.md`.
    // Reading `interact_pos()` from inside the menu closure re-ran every frame
    // the popup was open, so the pointer travelling toward the popup itself
    // kept re-picking the frame under it.
    let ruler_menu_id = egui::Id::new("timeline_ruler_menu_frame");
    if response.secondary_clicked()
        && let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos())
        && pos.x >= frames_left
    {
        let frame = ((pos.x - grid_left) / cell_width).floor().max(0.0) as u32;
        let clamped = frame.min(columns.saturating_sub(1));
        ui.ctx().data_mut(|d| d.insert_temp(ruler_menu_id, clamped));
    }
    response.context_menu(|ui| {
        let Some(clamped) = ui.ctx().data(|d| d.get_temp::<u32>(ruler_menu_id)) else {
            return;
        };
        ui.label(format!("Frame {}", clamped + 1));
        ui.separator();
        if ui.button("Select All Layers at This Frame").clicked() {
            let all_layers: Vec<_> = scene.layers().iter().map(|l| l.id).collect();
            if let Some(anchor) = all_layers.first().copied() {
                out.select_cells = Some(crate::TimelineSelection::new(
                    all_layers, clamped, clamped, anchor, clamped,
                ));
            }
            out.scrub_to = Some(clamped);
            ui.close();
        }
        ui.separator();
        for (i, band) in state.talk_ranges.iter().enumerate() {
            if (band.start..=band.end).contains(&clamped)
                && ui.button(format!("Remove Talk Range: {}", band.label)).clicked()
            {
                out.remove_talk_range = Some(i);
                ui.close();
            }
        }
        if ui.button(crate::Command::MarkTalkRange.label()).clicked() {
            out.command = Some(crate::Command::MarkTalkRange);
            ui.close();
        }
        if !state.talk_ranges.is_empty() && ui.button(crate::Command::ClearTalkRanges.label()).clicked() {
            out.command = Some(crate::Command::ClearTalkRanges);
            ui.close();
        }
    });
}

/// **The talk ranges**, along the ruler: a band over the frames each one
/// covers, its edges marked, the characters' names written on it. Kept under
/// the frame numbers' line so the numbers still read.
fn draw_talk_ranges(
    painter: &egui::Painter,
    rect: egui::Rect,
    grid_left: f32,
    columns: u32,
    bands: &[TalkRangeBand],
    cell_width: f32,
) {
    let color = Palette::active();
    for band in bands {
        if band.start >= columns {
            continue;
        }
        let last = band.end.min(columns.saturating_sub(1));
        let left = grid_left + band.start as f32 * cell_width;
        let right = (grid_left + (last + 1) as f32 * cell_width).max(left + 2.0);
        let strip = egui::Rect::from_min_max(egui::pos2(left, rect.min.y + 12.0), egui::pos2(right, rect.max.y - 4.0));
        painter.rect_filled(strip, 2.0, color.gamma_multiply(0.75));
        for x in [left, right] {
            painter.rect_filled(
                egui::Rect::from_min_max(egui::pos2(x - 1.0, rect.min.y), egui::pos2(x + 1.0, rect.max.y)),
                0.0,
                color,
            );
        }
        // The names, as far as they fit.
        let label = painter.with_clip_rect(strip.intersect(painter.clip_rect()));
        label.text(
            egui::pos2(left + 4.0, strip.center().y),
            Align2::LEFT_CENTER,
            &band.label,
            FontId::proportional(crate::theme::Tokens::TEXT_SMALL),
            Color32::WHITE,
        );
    }
}

/// The looping section, marked along the ruler.
///
/// A bar under the numbers with a tick at each end — enough to see at a glance
/// which frames repeat, without covering the numbers themselves or competing
/// with the playhead, which stays the brightest thing on the strip.
fn draw_loop_band(
    painter: &egui::Painter,
    rect: egui::Rect,
    grid_left: f32,
    columns: u32,
    region: LoopRegion,
    cell_width: f32,
) {
    if !region.enabled || region.end < region.start {
        return;
    }
    let last = region.end.min(columns.saturating_sub(1));
    let left = grid_left + region.start as f32 * cell_width;
    let right = grid_left + (last + 1) as f32 * cell_width;
    let band = egui::Rect::from_min_max(
        egui::pos2(left, rect.max.y - 3.0),
        egui::pos2(right.max(left + 2.0), rect.max.y),
    );

    // Dimmed when the region would do nothing, so "on, but ×1" is visibly not
    // the same as a section that really repeats. The theme's own caution
    // colour — a loop is exactly that: a section that plays again, which is
    // worth a second look before exporting it.
    let color = if region.is_active() {
        Palette::warning()
    } else {
        Palette::warning().gamma_multiply(0.55)
    };
    painter.rect_filled(band, 0.0, color);
    for x in [left, right] {
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(x - 1.0, rect.min.y + 2.0),
                egui::pos2(x + 1.0, rect.max.y),
            ),
            0.0,
            color,
        );
    }
}

/// **The playhead** (Stage 5, item 3 of `docs/WORKSPACE_DESIGN_PLAN.md`): a
/// 1 px accent line down the column, with a small triangle head at the top —
/// a needle pointing at a frame, rather than the solid cell-wide band this
/// used to paint in a colour of its own regardless of theme.
fn draw_playhead(
    painter: &egui::Painter,
    rect: egui::Rect,
    grid_left: f32,
    frame: u32,
    cell_width: f32,
) {
    let x = grid_left + (frame as f32 + 0.5) * cell_width;
    let accent = Palette::accent();
    painter.rect_filled(
        egui::Rect::from_min_max(
            egui::pos2(x - 0.5, rect.min.y),
            egui::pos2(x + 0.5, rect.max.y),
        ),
        0.0,
        accent,
    );
    let half = (cell_width * 0.35).min(6.0).max(2.0);
    painter.add(egui::Shape::convex_polygon(
        vec![
            egui::pos2(x - half, rect.min.y),
            egui::pos2(x + half, rect.min.y),
            egui::pos2(x, rect.min.y + half * 1.6),
        ],
        accent,
        egui::Stroke::NONE,
    ));
}

/// The playhead's line through the rows: [`draw_playhead`]'s 1 px line,
/// carried from the bottom of the ruler (`top`) to the bottom of the visible
/// timeline, in the same accent. `left` is the rows' own (scrolled) left edge,
/// so the line sits at the same x as the ruler's. Its rect is recorded under
/// [`PLAYHEAD_LINE`] for tests.
fn draw_playhead_line(ui: &Ui, left: f32, top: f32, frame: u32, cell_width: f32) {
    let clip = ui.clip_rect();
    let x = left + LAYER_COLUMN + (frame as f32 + 0.5) * cell_width;
    let grid_area = egui::Rect::from_min_max(
        egui::pos2(clip.min.x + LAYER_COLUMN, top.max(clip.min.y)),
        clip.max,
    );
    if x < grid_area.min.x || x > grid_area.max.x || grid_area.height() <= 0.0 {
        return;
    }
    let line = egui::Rect::from_min_max(
        egui::pos2(x - 0.5, grid_area.min.y),
        egui::pos2(x + 0.5, grid_area.max.y),
    );
    ui.painter_at(grid_area)
        .rect_filled(line, 0.0, Palette::accent());
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(PLAYHEAD_LINE), line));
}

/// Where [`draw_playhead_line`] drew the playhead through the rows, for tests.
pub const PLAYHEAD_LINE: &str = "timeline-playhead-line";

/// **P1: whether the timeline should page to keep the playhead in view right
/// now, and the screen-space x it should scroll to if so.**
///
/// A pure decision, so the paging rule can be tested without a real
/// `ScrollArea`: `playhead_x`, `pinned_left` and `clip_right` are all in the
/// same screen-space coordinates `ruler` already computes them in (see
/// `draw_playhead`, `switch_columns`'s caller). Returns the x that should
/// land at the scroll area's own left edge — `playhead_x - LAYER_COLUMN`, so
/// the playhead itself ends up just past the pinned layer names, the way
/// Animate pages rather than creeping the playhead to the middle.
///
/// `None`, and nothing should move, when:
/// - the frame has not changed since the last draw and playback is not
///   running — a user's own manual scroll is left alone;
/// - the user is dragging the grid or the ruler;
/// - the playhead already sits inside
///   `[pinned_left + LAYER_COLUMN, clip_right - cell_width]`.
fn playhead_follow_target(
    frame_changed: bool,
    playing: bool,
    dragging: bool,
    playhead_x: f32,
    pinned_left: f32,
    clip_right: f32,
    cell_width: f32,
) -> Option<f32> {
    if dragging || !(frame_changed || playing) {
        return None;
    }
    let visible_left = pinned_left + LAYER_COLUMN;
    let visible_right = clip_right - cell_width;
    if playhead_x >= visible_left && playhead_x <= visible_right {
        return None;
    }
    Some(playhead_x - LAYER_COLUMN)
}

/// Whether the camera row belongs on the timeline right now.
///
/// It films the whole document, so it appears only on the document's own
/// timeline, never inside a symbol: a camera row there would suggest each
/// symbol carries a camera of its own, which it does not — the film has one.
///
/// **Shown while the camera is switched on**, as Animate's Add/Remove Camera
/// adds and takes away its layer: the Camera button on the layer tools (or
/// the row's own eye) is how the camera layer is enabled and disabled. Off,
/// the row is gone but its keyframes are kept, and come back with it. It
/// used to stay, dimmed, once it had keys, so switching it off did not
/// appear to do anything.
fn shows_camera_row(scene: &Scene) -> bool {
    scene.edit_path().is_empty() && scene.camera().enabled
}

/// The camera row's interpolated-run tint: a blue distinct from the accent,
/// so a camera move reads apart from an ordinary tween.
fn camera_tween_tint() -> Color32 {
    // Animate Dark: a blue cast of the same grey.
    if crate::theme::theme() == crate::theme::Theme::Dark {
        return Color32::from_rgb(0x6A, 0x83, 0xA8);
    }
    // Mid-toned in every theme, like a layer's own tween colours — a softer,
    // greyer blue than a motion tween's so the two still read apart.
    Color32::from_rgb(0x9C, 0xB4, 0xD6)
}

/// The camera row's occupied cells: the layers' own paper colour with a
/// slight blue cast, so the row looks like a layer's but reads as the camera.
fn camera_fill() -> Color32 {
    if crate::theme::theme() == crate::theme::Theme::Dark {
        Color32::from_rgb(0x87, 0x97, 0xAE)
    } else if crate::theme::theme().is_dark() {
        Color32::from_rgb(0xC6, 0xD4, 0xE8)
    } else {
        Color32::from_rgb(0xD6, 0xE2, 0xF3)
    }
}

/// Whether the Shadow row belongs on the timeline: the document's own, with
/// the Shadow layer added. Like the camera's, never inside a symbol.
fn shows_shadow_row(scene: &Scene) -> bool {
    scene.edit_path().is_empty() && scene.shadow_layer().enabled
}

/// What one cell of the Shadow row shows, drawn as a layer's frames are: a
/// key, a blank key (no shadows from there), a span that holds the key before
/// it and ends on the frame before the next key (or at `end`). With keys, the
/// frames before the first key are a span from a drawn blank key at frame 1
/// (the built-in shadows hold there); with none, only that blank key is drawn.
/// This is drawing only — none of it is a stored key.
fn shadow_cell(layer: &buzz_scene::ShadowLayer, frame: u32, end: u32) -> FrameKind {
    let keys = layer.keys();
    match keys.iter().find(|k| k.frame == frame) {
        Some(key) if key.shadows.values().any(|s| s.on) => FrameKind::Keyframe,
        Some(_) => FrameKind::BlankKeyframe,
        None if frame == 0 => FrameKind::BlankKeyframe,
        // User 2026-12-21: no keys reads as a fresh layer: the blank key at
        // frame 1 held to the end of the film.
        None if keys.is_empty() => match frame {
            f if f > end => FrameKind::Empty,
            f if f == end => FrameKind::SpanEnd,
            _ => FrameKind::Span,
        },
        None if frame < keys[0].frame => {
            if frame + 1 == keys[0].frame { FrameKind::SpanEnd } else { FrameKind::Span }
        }
        None if frame > end => FrameKind::Empty,
        None if frame == end || layer.has_key_at(frame + 1) => FrameKind::SpanEnd,
        None => FrameKind::Span,
    }
}

/// Whether the frame is governed by a blank key (no shadow on), as a layer's
/// blank span is drawn in the blank colour. Before the first key, and with no
/// keys, the drawn blank key at frame 1 governs.
fn shadow_blank(layer: &buzz_scene::ShadowLayer, frame: u32) -> bool {
    layer
        .keys()
        .iter()
        .rev()
        .find(|k| k.frame <= frame)
        .is_none_or(|k| !k.shadows.values().any(|s| s.on))
}

/// The tween wash on one cell of the Shadow row: only on the run after a key
/// that was made a tween and has a later key to run to. The tint is a layer's
/// Classic tween tint, and the arrow sits on the last tweened frame.
fn shadow_tween_cell(layer: &buzz_scene::ShadowLayer, frame: u32) -> Option<TweenCell> {
    let keys = layer.keys();
    let at = keys.partition_point(|k| k.frame <= frame);
    let from = keys.get(at.checked_sub(1)?)?;
    let to = keys.get(at)?;
    if !from.tween {
        return None;
    }
    let (r, g, b) = buzz_scene::TweenKind::Classic.timeline_tint()?;
    Some(TweenCell {
        tint: crate::theme::tween_tint(Color32::from_rgb(r, g, b)),
        complete: true,
        arrow: frame + 1 == to.frame && frame > from.frame,
    })
}

/// What the Shadow row draws for one frame: its kind, whether the blank
/// colour fills it, and whether a tween wash covers it. Exposed for tests.
#[cfg(test)]
pub(crate) fn shadow_cell_look(layer: &buzz_scene::ShadowLayer, frame: u32, end: u32) -> (FrameKind, bool, bool) {
    (shadow_cell(layer, frame, end), shadow_blank(layer, frame), shadow_tween_cell(layer, frame).is_some())
}

/// **The Shadow layer's row**, under the Camera's: its keys, its eye and
/// padlock, and the same frame menu a layer's frames have — the editor sends
/// the frame commands to its keys while it is the row selected.
///
/// **Frames work as a layer's do** (user 2026-12-13): a click picks a frame, a
/// drag along the row picks the run it covers, Shift+click picks from the
/// frame already picked; pressing inside the picked run and dragging moves its
/// keys (Alt copies), outlining where they would land.
fn shadow_row(
    ui: &mut Ui,
    scene: &Scene,
    columns: u32,
    state: &TimelineState,
    out: &mut TimelineResponse,
) {
    let height = Metrics::LAYER_ROW * state.row_scale;
    let cell_width = state.frame_width;
    let width = columns as f32 * cell_width;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(LAYER_COLUMN + width, height), Sense::click_and_drag());
    let pinned_left = ui.clip_rect().min.x;
    let name_row = egui::Rect::from_min_size(egui::pos2(pinned_left, rect.min.y), egui::vec2(LAYER_COLUMN, height));
    let grid_left = rect.min.x + LAYER_COLUMN;
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(SHADOW_ROW_RECT), rect));
    // This row's picked frames, when it is the row selected.
    let selected_here = state.shadow_cells.filter(|_| state.shadow_selected);

    let painter = ui.painter_at(
        egui::Rect::from_min_max(egui::pos2(pinned_left + LAYER_COLUMN, rect.min.y), rect.max).intersect(ui.clip_rect()),
    );
    let layer = scene.shadow_layer();
    let last = layer.last_frame();
    // Held to the end of the film after the last key, as the camera's is.
    let end = last.max(scene.stage_layers().frame_count().saturating_sub(1));
    for frame in visible_columns(ui.clip_rect(), grid_left, cell_width, columns) {
        let x = grid_left + frame as f32 * cell_width;
        let cell = egui::Rect::from_min_size(egui::pos2(x, rect.min.y), egui::vec2(cell_width, height));
        let kind = shadow_cell(layer, frame, end);
        draw_frame_cell(
            &painter,
            cell,
            frame,
            kind,
            shadow_tween_cell(layer, frame),
            shadow_blank(layer, frame),
            selected_here.is_some_and(|(a, b)| (a..=b).contains(&frame))
                || (selected_here.is_none() && frame == state.current_frame),
            None,
            None,
            frame == end,
        );
    }

    let names = ui.painter_at(name_row.intersect(ui.clip_rect()));
    names.rect_filled(name_row, 0.0, if state.shadow_selected { Palette::row_selected() } else { names_bg() });
    names.with_clip_rect(name_area(name_row).intersect(name_row)).text(
        egui::pos2(name_row.min.x + DISCLOSURE_WIDTH + 2.0, name_row.center().y),
        Align2::LEFT_CENTER,
        "Shadow",
        FontId::proportional(11.0),
        // As a layer's name: the ink made for the selected row's blue.
        match (state.shadow_selected, layer.hidden) {
            (true, false) => Palette::accent_text(),
            (true, true) => Palette::accent_text().gamma_multiply(0.6),
            (false, false) => Palette::text(),
            (false, true) => Palette::text_dim(),
        },
    );
    let hover = ui.ctx().input(|i| i.pointer.hover_pos());
    let switches = switch_columns(name_row);
    let (eye, lock) = (switches[0], switches[1]);
    let ink = crate::panels::from_egui(Palette::text());
    crate::panels::paint_layer_icon(&names, eye, crate::panels::LayerIcon::Eye, !layer.hidden, ink, hover.is_some_and(|p| eye.contains(p) && response.hovered()));
    crate::panels::paint_layer_icon(&names, lock, crate::panels::LayerIcon::Lock, layer.locked, ink, hover.is_some_and(|p| lock.contains(p) && response.hovered()));

    // **Picking and moving**: a press inside the picked run drags its keys
    // sideways; anywhere else a drag picks the run it covers.
    let frame_at = |x: f32| (((x - grid_left) / cell_width).max(0.0) as u32).min(columns.saturating_sub(1));
    let drag_id = ui.id().with("timeline-shadow-drag");
    let delta_id = ui.id().with("timeline-shadow-drag-delta");
    if response.drag_started()
        && let Some(press) = ui.ctx().input(|i| i.pointer.press_origin())
        && press.x > grid_left
        && !name_row.contains(press)
    {
        let at = frame_at(press.x);
        // Only a run with a key in it moves: a drag from an empty picked
        // frame picks a run, as anywhere else.
        let moving = selected_here
            .is_some_and(|(a, b)| (a..=b).contains(&at) && layer.keys().iter().any(|k| (a..=b).contains(&k.frame)));
        ui.ctx().data_mut(|d| {
            d.insert_temp(drag_id, (at, moving));
            d.insert_temp(delta_id, 0i32);
        });
    }
    let drag = ui.ctx().data(|d| d.get_temp::<(u32, bool)>(drag_id));
    if let Some((anchor, moving)) = drag
        && response.dragged()
        && let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos())
    {
        let here = frame_at(pos.x);
        match selected_here.filter(|_| moving) {
            Some((a, b)) => {
                // No key goes below frame 0: the run stops at the start.
                let delta = (here as i64 - anchor as i64).max(-(a as i64)) as i32;
                ui.ctx().data_mut(|d| d.insert_temp(delta_id, delta));
                let land = egui::Rect::from_min_max(
                    egui::pos2(grid_left + (a as i64 + delta as i64) as f32 * cell_width, rect.min.y),
                    egui::pos2(grid_left + (b as i64 + delta as i64 + 1) as f32 * cell_width, rect.max.y),
                );
                painter.rect_stroke(land, 0.0, Stroke::new(2.0, Palette::active()), StrokeKind::Inside);
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            None => {
                let (a, b) = (anchor.min(here), anchor.max(here));
                out.select_shadow = true;
                out.select_shadow_cells = Some((a, b));
                out.scrub_to = Some(a);
            }
        }
    }
    if response.drag_stopped() {
        if let Some((_, true)) = drag
            && let Some((a, b)) = selected_here
        {
            let delta = ui.ctx().data(|d| d.get_temp::<i32>(delta_id)).unwrap_or(0);
            if delta != 0 {
                out.move_shadow_keys = Some((a, b, delta, ui.input(|i| i.modifiers.alt)));
            }
        }
        ui.ctx().data_mut(|d| {
            d.remove::<(u32, bool)>(drag_id);
            d.remove::<i32>(delta_id);
        });
    }
    if response.clicked() {
        let hit = ui.ctx().input(|i| i.pointer.interact_pos());
        if hit.is_some_and(|p| eye.contains(p)) {
            out.toggle_shadow_eye = true;
        } else if hit.is_some_and(|p| lock.contains(p)) {
            out.toggle_shadow_lock = true;
        } else {
            out.select_shadow = true;
            if let Some(pos) = hit
                && pos.x > grid_left
            {
                let frame = frame_at(pos.x);
                let shift = ui.input(|i| i.modifiers.shift);
                let from = selected_here.map_or(state.current_frame, |(a, _)| a);
                let (a, b) = if shift { (from.min(frame), from.max(frame)) } else { (frame, frame) };
                out.select_shadow_cells = Some((a, b));
                out.scrub_to = Some(a);
            }
        }
    }
    let menu_frame_id = ui.id().with("timeline-shadow-menu-frame");
    if response.secondary_clicked() {
        let frame = ui
            .ctx()
            .input(|i| i.pointer.interact_pos())
            .filter(|p| p.x >= grid_left)
            .map(|p| (((p.x - grid_left) / cell_width) as u32).min(columns.saturating_sub(1)));
        ui.ctx().data_mut(|d| d.insert_temp(menu_frame_id, frame));
    }
    response.context_menu(|ui| {
        let frame = ui.ctx().data(|d| d.get_temp::<Option<u32>>(menu_frame_id)).flatten();
        out.select_shadow = true;
        // Inside the frames picked, the menu acts on all of them; anywhere
        // else it picks the frame it was opened on.
        if let Some(frame) = frame {
            match selected_here.filter(|(a, b)| (*a..=*b).contains(&frame)) {
                Some((a, _)) => out.scrub_to = Some(a),
                None => {
                    out.select_shadow_cells = Some((frame, frame));
                    out.scrub_to = Some(frame);
                }
            }
        }
        // User 2026-12-21: "support all actions like other layers" — the
        // layer frame menu's order, minus what means nothing for shadows
        // (Mood, Select All Layers at This Frame, Shape Tween).
        for command in [crate::Command::CutFrames, crate::Command::CopyFrames, crate::Command::PasteFrames] {
            let button = egui::Button::new(command.label()).shortcut_text(crate::command::shortcut_text(ui.ctx(), command));
            if ui.add(button).clicked() {
                out.command = Some(command);
                ui.close();
            }
        }
        ui.separator();
        frame_action_items(ui, out);
        ui.separator();
        for command in [crate::Command::ClearFrames, crate::Command::ReverseFrames, crate::Command::SelectAllFrames] {
            let button = egui::Button::new(command.label()).shortcut_text(crate::command::shortcut_text(ui.ctx(), command));
            if ui.add(button).clicked() {
                out.command = Some(command);
                ui.close();
            }
        }
        ui.separator();
        // Where the playhead goes: the run's first frame, else the frame the
        // menu opened on.
        let at = match (frame, selected_here) {
            (Some(f), Some((a, b))) if (a..=b).contains(&f) => a,
            (Some(f), _) => f,
            (None, _) => state.current_frame,
        };
        let tweened = layer.keys().iter().rev().find(|k| k.frame <= at).is_some_and(|k| k.tween);
        let tweens: &[TweenRequest] = if tweened {
            &[TweenRequest::Classic, TweenRequest::Motion, TweenRequest::Remove]
        } else {
            &[TweenRequest::Classic, TweenRequest::Motion]
        };
        for tween in tweens.iter().copied() {
            if ui.button(tween.label()).clicked() {
                out.tween = Some(tween);
                ui.close();
            }
        }
    });
}

/// [`camera_tween_tint`], for a light's channel — a warm amber rather than the
/// camera's blue, so the two read apart on the same timeline.
fn light_tween_tint() -> Color32 {
    if crate::theme::theme().is_dark() {
        Color32::from_rgb(0x63, 0x54, 0x2A)
    } else {
        Color32::from_rgb(0xEE, 0xDD, 0xB8)
    }
}

/// The last frame any layer filed in `folder` (at any depth) runs to, or
/// `None` when nothing in it has frames.
fn folder_last_frame(scene: &Scene, folder: LayerId) -> Option<u32> {
    let layers = scene.layers();
    layers
        .children_of(folder)
        .into_iter()
        .filter_map(|id| {
            let child = layers.get(id)?;
            if child.kind == LayerKind::Folder {
                folder_last_frame(scene, id)
            } else {
                child.length().checked_sub(1)
            }
        })
        .max()
}

/// A folder's span: the filled-frame paper, a shade darker.
fn folder_fill() -> Color32 {
    let c = Palette::timeline_cell_filled();
    let dim = |v: u8| (v as f32 * 0.82) as u8;
    Color32::from_rgb(dim(c.r()), dim(c.g()), dim(c.b()))
}

/// The camera's row, above every layer.
///
/// Its cells are the camera's own keyframes: a key where the shot is set, a
/// tinted run between two keys where it is being interpolated. That is the
/// point of showing it at all — an animator reads a camera move off the
/// timeline the same way they read a character's.
///
/// **It is not a `Layer`.** It holds no objects and cannot be drawn on, and
/// smuggling it into the layer stack would mean every piece of code that walks
/// layers had to know to skip it. Animate shows it as a layer; underneath, it
/// is the camera.
/// What one cell of the Camera row shows: a key, the held span after it up
/// to `end`, the end of that span, or nothing.
fn camera_cell(camera: &buzz_scene::CameraTrack, frame: u32, end: u32) -> FrameKind {
    if camera.has_key_at(frame) {
        FrameKind::Keyframe
    } else if !camera.is_empty() && frame < end {
        FrameKind::Span
    } else if !camera.is_empty() && frame == end {
        FrameKind::SpanEnd
    } else {
        FrameKind::Empty
    }
}

fn camera_row(
    ui: &mut Ui,
    scene: &Scene,
    columns: u32,
    state: &TimelineState,
    out: &mut TimelineResponse,
) {
    let height = Metrics::LAYER_ROW * state.row_scale;
    let cell_width = state.frame_width;
    let width = columns as f32 * cell_width;
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(LAYER_COLUMN + width, height), Sense::click());
    let pinned_left = ui.clip_rect().min.x;
    let name_row = egui::Rect::from_min_size(
        egui::pos2(pinned_left, rect.min.y),
        egui::vec2(LAYER_COLUMN, height),
    );
    let grid_left = rect.min.x + LAYER_COLUMN;
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(CAMERA_ROW_RECT), rect));

    // The camera's keyframe cells scroll with the grid, clipped right of the
    // pinned name column.
    let painter = ui.painter_at(
        egui::Rect::from_min_max(egui::pos2(pinned_left + LAYER_COLUMN, rect.min.y), rect.max)
            .intersect(ui.clip_rect()),
    );
    let camera = scene.camera();
    let last = camera.last_frame();
    // **Held to the end of the film.** After its last key the camera stays
    // where that key put it (`CameraTrack::state_at`) for as long as anything
    // plays, so the row runs to the last frame of the longest layer on the
    // main timeline, the way a layer's held keyframe does — rather than
    // stopping at the last key as if the shot ended there.
    let end = last.max(scene.stage_layers().frame_count().saturating_sub(1));
    let tint = camera_tween_tint();

    for frame in visible_columns(ui.clip_rect(), grid_left, cell_width, columns) {
        let x = grid_left + frame as f32 * cell_width;
        let cell =
            egui::Rect::from_min_size(egui::pos2(x, rect.min.y), egui::vec2(cell_width, height));

        let kind = camera_cell(camera, frame, end);
        // The tween wash between keys only; the hold after the last key is a
        // plain span.
        // Only where a key is tweened (user 2026-12-21): an untweened key holds.
        let tween = (camera.tweens_at(frame) && !camera.has_key_at(frame)).then_some(
            TweenCell {
                tint,
                complete: true,
                arrow: false,
            },
        );

        draw_frame_cell(
            &painter,
            cell,
            frame,
            kind,
            tween,
            false,
            frame == state.current_frame,
            None,
            Some(camera_fill()),
            !camera.is_empty() && frame == end,
        );
    }

    // The pinned "Camera" name cell, over the grid.
    let names = ui.painter_at(name_row.intersect(ui.clip_rect()));
    names.rect_filled(
        name_row,
        0.0,
        if state.camera_selected {
            Palette::row_selected()
        } else {
            names_bg()
        },
    );
    // The camera's row reads as a layer's, tinted blue so it is told apart
    // at a glance — lighter than a highlighted layer's wash.
    if !state.camera_selected {
        let [r, g, b, _] = camera_fill().to_array();
        names.rect_filled(name_row, 0.0, Color32::from_rgba_unmultiplied(r, g, b, 56));
    }
    // **C1**: dimmed while the camera is switched off — the same treatment a
    // hidden layer's own name gets — so a row shown only because it still
    // carries keys reads at a glance as "off".
    names
        .with_clip_rect(name_area(name_row).intersect(name_row))
        .text(
            egui::pos2(name_row.min.x + 4.0, name_row.center().y),
            Align2::LEFT_CENTER,
            "Camera",
            FontId::proportional(11.0),
            if camera.enabled {
                Palette::text()
            } else {
                Palette::text_dim()
            },
        );

    // **C1**: eye and lock switches, in the same columns a layer's row draws
    // them in. Eye is the camera's own on/off; lock refuses `MoveCamera`,
    // keyframe add/remove and the named camera moves — see `editor.rs`.
    let hover = ui.ctx().input(|i| i.pointer.hover_pos());
    let switches = switch_columns(name_row);
    let eye = switches[0];
    let lock = switches[1];
    let ink = crate::panels::from_egui(Palette::text());
    crate::panels::paint_layer_icon(
        &names,
        eye,
        crate::panels::LayerIcon::Eye,
        camera.enabled,
        ink,
        hover.is_some_and(|p| eye.contains(p) && response.hovered()),
    );
    crate::panels::paint_layer_icon(
        &names,
        lock,
        crate::panels::LayerIcon::Lock,
        camera.locked,
        ink,
        hover.is_some_and(|p| lock.contains(p) && response.hovered()),
    );

    if response.clicked() {
        // A switch first: clicking the eye or the lock does not also select
        // the camera and move the playhead — the same rule a layer's own
        // switches follow.
        let hit_pos = ui.ctx().input(|i| i.pointer.interact_pos());
        if hit_pos.is_some_and(|p| eye.contains(p)) {
            out.toggle_camera = true;
        } else if hit_pos.is_some_and(|p| lock.contains(p)) {
            out.toggle_camera_lock = true;
        } else {
            out.select_camera = true;
            if let Some(pos) = hit_pos
                && pos.x > grid_left
            {
                let frame = ((pos.x - grid_left) / cell_width) as u32;
                out.scrub_to = Some(frame.min(columns.saturating_sub(1)));
            }
        }
    }
    // **The camera's frame menu**, the same one a layer's frames get: the
    // frame under the pointer is captured when it opens (M1), the camera row
    // is selected and the playhead moved there first, so the command that
    // follows lands on that frame. The editor routes frame commands to the
    // camera's keys while the camera row is selected.
    let menu_frame_id = ui.id().with("timeline-camera-menu-frame");
    if response.secondary_clicked() {
        let frame = ui
            .ctx()
            .input(|i| i.pointer.interact_pos())
            .filter(|p| p.x >= grid_left)
            .map(|p| (((p.x - grid_left) / cell_width) as u32).min(columns.saturating_sub(1)));
        ui.ctx().data_mut(|d| d.insert_temp(menu_frame_id, frame));
    }
    response.context_menu(|ui| {
        let frame = ui
            .ctx()
            .data(|d| d.get_temp::<Option<u32>>(menu_frame_id))
            .flatten();
        out.select_camera = true;
        if let Some(frame) = frame
            && out.scrub_to.is_none()
        {
            out.scrub_to = Some(frame);
        }
        frame_context_menu(ui, scene, out);
    });
}

/// The drag payload of a light's row — kept apart from a layer's
/// (`rig_panel::DraggedPart`) so dropping a light can never reorder a layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DraggedLight(pub LightId);

/// The kind of row a dragged light is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DropRow {
    /// A layer's row: the top half puts the light above it, the bottom half
    /// above the layer below it.
    Layer(LayerId),
    /// Another light's row: the light joins that light's slot.
    Light(Option<LayerId>),
}

/// Where a light dropped on `row` lands: `Some(slot)` where `slot` is the
/// layer it will sit directly above (`None` = the top of the stack), or
/// `None` when the drop is not a place a light can go — the bottom half of
/// the last layer, since a light below every layer would light nothing.
pub(crate) fn light_drop_slot(
    scene: &Scene,
    row: DropRow,
    lower_half: bool,
) -> Option<Option<LayerId>> {
    match row {
        DropRow::Light(slot) => Some(slot),
        DropRow::Layer(id) if !lower_half => Some(Some(id)),
        DropRow::Layer(id) => {
            let at = scene.stage_layer_index(id)?;
            scene.stage_layers().iter().nth(at + 1).map(|l| Some(l.id))
        }
    }
}

/// While a light is being dragged over `rect`: draw the line where it would
/// land, and on release hand back which light goes where.
pub(crate) fn light_drop_target(
    ui: &Ui,
    painter: &egui::Painter,
    rect: egui::Rect,
    scene: &Scene,
    row: DropRow,
) -> Option<(LightId, Option<LayerId>)> {
    let dragged = egui::DragAndDrop::payload::<DraggedLight>(ui.ctx())?;
    let pos = ui.ctx().input(|i| i.pointer.hover_pos())?;
    if !rect.contains(pos) {
        return None;
    }
    let lower = pos.y >= rect.center().y && matches!(row, DropRow::Layer(_));
    let slot = light_drop_slot(scene, row, lower)?;
    let y = if lower { rect.bottom() } else { rect.top() };
    painter.line_segment(
        [egui::pos2(rect.min.x, y), egui::pos2(rect.max.x, y)],
        Stroke::new(2.0, light_tween_tint()),
    );
    if ui.input(|i| i.pointer.any_released()) {
        egui::DragAndDrop::clear_payload(ui.ctx());
        return Some((dragged.0, slot));
    }
    None
}

/// A light's row: its keyframes on the timeline, the same way the camera's are.
///
/// Shown for any light that is keyed, plus the selected one so it can be keyed
/// in the first place. Clicking selects the light and scrubs; the right-click
/// menu adds or removes a key at the frame under the pointer.
fn light_row(
    ui: &mut Ui,
    scene: &Scene,
    light: &Light,
    columns: u32,
    state: &TimelineState,
    out: &mut TimelineResponse,
) {
    let height = Metrics::LAYER_ROW * state.row_scale;
    let cell_width = state.frame_width;
    let width = columns as f32 * cell_width;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(LAYER_COLUMN + width, height),
        Sense::click_and_drag(),
    );
    let pinned_left = ui.clip_rect().min.x;
    let name_row = egui::Rect::from_min_size(
        egui::pos2(pinned_left, rect.min.y),
        egui::vec2(LAYER_COLUMN, height),
    );
    let grid_left = rect.min.x + LAYER_COLUMN;
    let painter = ui.painter_at(
        egui::Rect::from_min_max(egui::pos2(pinned_left + LAYER_COLUMN, rect.min.y), rect.max)
            .intersect(ui.clip_rect()),
    );

    // **Drawn as a layer is**: a light shines the whole film, so its frames
    // run unbroken to the film's end. A key is a keyframe dot — hollow where
    // the light is switched off, as a blank keyframe shows nothing, its span
    // the plainer grey — and only a tweened span, one that blends into the
    // next key, is tinted with the tween's arrow. It used to stop at the last
    // key and tint every span as a tween, though a key made now holds.
    let keys: &[buzz_scene::LightKey] = light.track.as_ref().map_or(&[], |t| t.keys());
    let end = scene.frame_count().max(1) - 1;
    // This row's selected frames, when it is the row selected.
    let selected_here = state
        .light_cells
        .filter(|_| state.light_row_selected && state.selected_light == Some(light.id));
    // A warm amber for the blended run, distinct from the camera's blue.
    let tint = light_tween_tint();

    for frame in visible_columns(ui.clip_rect(), grid_left, cell_width, columns) {
        let x = grid_left + frame as f32 * cell_width;
        let cell =
            egui::Rect::from_min_size(egui::pos2(x, rect.min.y), egui::vec2(cell_width, height));
        let at = keys.partition_point(|k| k.frame <= frame);
        let governing = at.checked_sub(1).map(|i| &keys[i]);
        let kind = match governing {
            _ if frame > end => FrameKind::Empty,
            Some(k) if k.frame == frame && k.enabled => FrameKind::Keyframe,
            Some(k) if k.frame == frame => FrameKind::BlankKeyframe,
            _ if frame == end => FrameKind::SpanEnd,
            _ => FrameKind::Span,
        };
        let tween = governing
            .filter(|k| k.tween && at < keys.len() && frame <= end)
            .map(|_| TweenCell { tint, complete: true, arrow: true });
        let selected = selected_here.is_some_and(|(a, b)| (a..=b).contains(&frame))
            || (selected_here.is_none() && frame == state.current_frame);
        draw_frame_cell(
            &painter,
            cell,
            frame,
            kind,
            tween,
            governing.is_some_and(|k| !k.enabled),
            selected,
            None,
            None,
            frame == end,
        );
    }

    let names = ui.painter_at(name_row.intersect(ui.clip_rect()));
    names.rect_filled(
        name_row,
        0.0,
        if state.light_row_selected && Some(light.id) == state.selected_light {
            Palette::active()
        } else {
            names_bg()
        },
    );
    // A small sun, so a light's row reads as a light and not as a layer.
    let sun = egui::pos2(name_row.min.x + 9.0, name_row.center().y);
    let ink = light_tween_tint();
    names.circle_filled(sun, 2.5, ink);
    for k in 0..8 {
        let a = k as f32 * std::f32::consts::FRAC_PI_4;
        let d = egui::vec2(a.cos(), a.sin());
        names.line_segment([sun + d * 4.0, sun + d * 5.5], Stroke::new(1.0, ink));
    }
    // **Named, switched and renamed as a layer is.** The name dims while
    // the light is off, as a hidden layer's does; double-click renames it.
    let rename_key = egui::Id::new("timeline-light-rename");
    let rename_id = LayerId(light.id.0);
    let name_rect = name_area(name_row).intersect(name_row);
    let text_x = name_row.min.x + 18.0;
    let renaming = layer_rename_in(ui.ctx(), rename_key).is_some_and(|(id, ..)| id == rename_id);
    if renaming {
        let field = egui::Rect::from_min_max(egui::pos2(text_x, name_rect.min.y + 1.0), egui::pos2(name_rect.max.x, name_rect.max.y - 1.0));
        if let Some(name) = layer_rename_field(ui, rename_key, rename_id, &light.name, |ui, edit| {
            ui.put(field, edit.font(FontId::proportional(11.0)).margin(egui::vec2(2.0, 0.0)))
        }) {
            out.rename_light = Some((light.id, name));
        }
    } else {
        names.with_clip_rect(name_rect).text(
            egui::pos2(text_x, name_row.center().y),
            Align2::LEFT_CENTER,
            &light.name,
            FontId::proportional(11.0),
            if light.enabled { Palette::text() } else { Palette::text_dim() },
        );
    }
    let hover = ui.ctx().input(|i| i.pointer.hover_pos());
    let switches = switch_columns(name_row);
    let (eye, lock) = (switches[0], switches[1]);
    let switch_ink = crate::panels::from_egui(Palette::text());
    for (column, icon, on) in [
        (eye, crate::panels::LayerIcon::Eye, light.enabled),
        (lock, crate::panels::LayerIcon::Lock, light.locked),
    ] {
        let hovered = hover.is_some_and(|p| column.contains(p) && response.hovered());
        crate::panels::paint_layer_icon(&names, column, icon, on, switch_ink, hovered);
    }
    let switch_hit = |pos: egui::Pos2| {
        if eye.contains(pos) {
            Some(crate::panels::LayerIcon::Eye)
        } else if lock.contains(pos) {
            Some(crate::panels::LayerIcon::Lock)
        } else {
            None
        }
    };
    if response.double_clicked()
        && response.interact_pointer_pos().is_some_and(|p| name_rect.contains(p) && switch_hit(p).is_none())
    {
        start_layer_rename_in(ui.ctx(), rename_key, rename_id, &light.name);
    }

    // **Dragged by its name, like a layer**, to sit between any two layers.
    if response.drag_started()
        && response
            .interact_pointer_pos()
            .is_some_and(|p| name_row.contains(p))
    {
        egui::DragAndDrop::set_payload(ui.ctx(), DraggedLight(light.id));
    }
    if response.dragged() && egui::DragAndDrop::has_payload_of_type::<DraggedLight>(ui.ctx()) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    let slot = scene.light_slot(light.id);
    if let Some(drop) = light_drop_target(ui, &names, name_row, scene, DropRow::Light(slot)) {
        out.place_light = Some(drop);
    }

    // **Frames are picked as on a layer**: a click takes one, a drag along
    // the row takes the run it covers, Shift+click takes everything from the
    // frame already picked. The playhead goes to the first of them, which is
    // where the frame commands start.
    let frame_at = |x: f32| (((x - grid_left) / cell_width).max(0.0) as u32).min(columns.saturating_sub(1));
    let anchor_id = ui.id().with(("timeline-light-drag", light.id.0));
    if response.drag_started()
        && let Some(press) = ui.ctx().input(|i| i.pointer.press_origin())
        && press.x > grid_left
        && !name_row.contains(press)
    {
        ui.ctx().data_mut(|d| d.insert_temp(anchor_id, frame_at(press.x)));
    }
    let anchor = ui.ctx().data(|d| d.get_temp::<u32>(anchor_id));
    if let Some(anchor) = anchor
        && response.dragged()
        && let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos())
    {
        let here = frame_at(pos.x);
        let (a, b) = (anchor.min(here), anchor.max(here));
        out.select_light = Some(light.id);
        out.select_light_cells = Some((light.id, a, b));
        out.scrub_to = Some(a);
    }
    if response.drag_stopped() {
        ui.ctx().data_mut(|d| d.remove::<u32>(anchor_id));
    }
    let switched = response
        .clicked()
        .then(|| ui.ctx().input(|i| i.pointer.interact_pos()).and_then(switch_hit))
        .flatten();
    if let Some(icon) = switched {
        // A switch first: clicking the eye does not also select the light.
        out.toggle_light = Some((light.id, icon));
    } else if response.clicked() {
        out.select_light = Some(light.id);
        if let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos())
            && pos.x > grid_left
        {
            let frame = frame_at(pos.x);
            let shift = ui.input(|i| i.modifiers.shift);
            let from = selected_here.map_or(state.current_frame, |(a, _)| a);
            let (a, b) = if shift { (from.min(frame), from.max(frame)) } else { (frame, frame) };
            out.select_light_cells = Some((light.id, a, b));
            out.scrub_to = Some(a);
        }
    }

    // **M1**: captured on open, not read live every frame the menu is open —
    // see `ruler`'s own fix above for why.
    let id = light.id;
    let menu_frame_id = ui.id().with(("timeline-light-menu-frame", id.0));
    let menu_on_name_id = ui.id().with(("timeline-light-menu-on-name", id.0));
    if response.secondary_clicked() {
        let on_name = response.interact_pointer_pos().is_some_and(|p| name_row.contains(p));
        ui.ctx().data_mut(|d| d.insert_temp(menu_on_name_id, on_name));
        let frame = response
            .interact_pointer_pos()
            .filter(|p| p.x > grid_left)
            .map(|p| (((p.x - grid_left) / cell_width) as u32).min(columns.saturating_sub(1)))
            .unwrap_or(state.current_frame);
        ui.ctx().data_mut(|d| d.insert_temp(menu_frame_id, frame));
    }
    // A layer's frame commands, as on the camera's row: the light's row is
    // selected and the playhead moved to the frame first, so the command
    // that follows keys this light there.
    response.context_menu(|ui| {
        out.select_light = Some(id);
        // On the name, the layer menu; on the frames, the frame commands.
        if ui.ctx().data(|d| d.get_temp::<bool>(menu_on_name_id)).unwrap_or(false) {
            light_context_menu(ui, light, out);
            return;
        }
        let menu_frame = ui
            .ctx()
            .data(|d| d.get_temp::<u32>(menu_frame_id))
            .unwrap_or(state.current_frame);
        // Inside the frames picked, the menu acts on all of them; anywhere
        // else it picks the frame it was opened on.
        match selected_here.filter(|(a, b)| (*a..=*b).contains(&menu_frame)) {
            Some((a, _)) => out.scrub_to = Some(a),
            None => {
                out.select_light_cells = Some((id, menu_frame, menu_frame));
                out.scrub_to = Some(menu_frame);
            }
        }
        frame_action_items(ui, out);
        ui.separator();
        // A light blends or holds; it has no shape to tween.
        for tween in [TweenRequest::Classic, TweenRequest::Motion, TweenRequest::Remove] {
            if ui.button(tween.label()).clicked() {
                out.tween = Some(tween);
                ui.close();
            }
        }
    });
}

/// **A light's layer menu**, from its name: what a layer's offers that a
/// light can do — rename, show or hide, lock, duplicate, delete.
fn light_context_menu(ui: &mut Ui, light: &Light, out: &mut TimelineResponse) {
    ui.label(egui::RichText::new(&light.name).small().weak());
    if ui.button("Rename Light").clicked() {
        start_layer_rename_in(ui.ctx(), egui::Id::new("timeline-light-rename"), LayerId(light.id.0), &light.name);
        ui.close();
    }
    ui.separator();
    for (icon, label) in [
        (crate::panels::LayerIcon::Eye, if light.enabled { "Hide Light" } else { "Show Light" }),
        (crate::panels::LayerIcon::Lock, if light.locked { "Unlock Light" } else { "Lock Light" }),
    ] {
        if ui.button(label).clicked() {
            out.toggle_light = Some((light.id, icon));
            ui.close();
        }
    }
    ui.separator();
    if ui.button("Duplicate Light").clicked() {
        out.duplicate_light = Some(light.id);
        ui.close();
    }
    if ui.button("Delete Light").clicked() {
        out.delete_light = Some(light.id);
        ui.close();
    }
}

/// **How many frame columns the grid has**: the film's frames, then enough
/// empty ones that, scrolled fully right, the last frame stands three quarters
/// of the way across `view` (the frames area's width). Never fewer than 10
/// spare, so the span can always be extended by clicking past the end; 40
/// before the view's width is known.
fn frame_columns(frame_count: u32, view: f32, frame_width: f32) -> u32 {
    let spare = if view.is_finite() && view > 0.0 && frame_width > 0.0 {
        ((view * 0.25 / frame_width).round() as u32).max(10)
    } else {
        40
    };
    (frame_count + spare).min(9_999)
}

/// One layer's row: name on the left, frames on the right.
/// The range of frame columns that fall inside the visible viewport.
///
/// The timeline grid is virtualized: a row still *allocates* its full width — so
/// clicking, context menus and the scroll extent are exactly as before — but it
/// only *paints* the cells the user can actually see. On a document with
/// thousands of frames and hundreds of layers that is the difference between a
/// few thousand shapes a frame and several million. `clip` is the visible
/// rectangle (`ui.clip_rect()`); it is padded by a column on each side so a cell
/// half-scrolled off an edge is not missing.
fn visible_columns(
    clip: egui::Rect,
    grid_left: f32,
    cell_width: f32,
    columns: u32,
) -> std::ops::Range<u32> {
    if cell_width <= 0.0 {
        return 0..columns;
    }
    let first = ((clip.min.x - grid_left) / cell_width).floor() - 1.0;
    let last = ((clip.max.x - grid_left) / cell_width).ceil() + 1.0;
    let first = first.max(0.0) as u32;
    let last = last.max(0.0) as u32;
    first.min(columns)..last.min(columns)
}

fn layer_row(
    ui: &mut Ui,
    scene: &Scene,
    layer: &buzz_scene::Layer,
    columns: u32,
    state: &TimelineState,
    out: &mut TimelineResponse,
) {
    let height = Metrics::LAYER_ROW * state.row_scale * (layer.height.percent() as f32 / 100.0);
    let cell_width = state.frame_width;
    let width = columns as f32 * cell_width;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(LAYER_COLUMN + width, height),
        Sense::click_and_drag(),
    );
    // A row scrolled out of view is allocated (above) but not painted — the
    // virtualization that keeps a 500-layer timeline responsive.
    if !rect.intersects(ui.clip_rect()) {
        return;
    }
    // The layer names column is **sticky**: it stays pinned to the left edge of
    // the viewport while the frames grid scrolls horizontally beside it, exactly
    // as Animate keeps its layer list in place. Everything on the left is drawn
    // at `name_row` (pinned to the viewport) rather than at the row's own
    // scrolled origin, and the grid is clipped to the area right of it so the two
    // never overlap.
    let pinned_left = ui.clip_rect().min.x;
    let name_row = egui::Rect::from_min_size(
        egui::pos2(pinned_left, rect.min.y),
        egui::vec2(LAYER_COLUMN, height),
    );
    let grid_left = rect.min.x + LAYER_COLUMN;
    let length = layer.length();
    // Where this row's frame cells are, for tests that drive the timeline
    // with pointer events the way a hand would (`ROW_GEOMETRY`). One small
    // entry per drawn row.
    let pass = ui.ctx().cumulative_pass_nr();
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            egui::Id::new((ROW_GEOMETRY, layer.id)),
            (rect, grid_left, cell_width),
        );
        let drawn = d.get_temp_mut_or_default::<(u64, Vec<LayerId>)>(egui::Id::new(ROWS_DRAWN));
        if drawn.0 != pass {
            *drawn = (pass, Vec::new());
        }
        drawn.1.push(layer.id);
    });

    // -- frame grid, clipped to the area right of the pinned column -------
    let grid = ui.painter_at(
        egui::Rect::from_min_max(egui::pos2(pinned_left + LAYER_COLUMN, rect.min.y), rect.max)
            .intersect(ui.clip_rect()),
    );
    let visible = visible_columns(ui.clip_rect(), grid_left, cell_width, columns);
    // H2: the highlight wash, carried into every cell of this layer's row —
    // "across the whole frame row" the same way the name cell gets one.
    let highlight_wash = layer.highlight.map(|h| {
        let [r, g, b, _] = h.to_rgba8().to_u8_array();
        Color32::from_rgba_unmultiplied(r, g, b, HIGHLIGHT_WASH_ALPHA)
    });
    // **A folder reads as a filled layer, a shade darker**: one unbroken span
    // as far as the layers filed in it run, with no keyframe dots of its own.
    // It used to be an empty strip, the same as a layer with nothing on it.
    let folder_end = (layer.kind == LayerKind::Folder).then(|| folder_last_frame(scene, layer.id)).flatten();
    for frame in visible.clone() {
        let x = grid_left + frame as f32 * cell_width;
        let cell =
            egui::Rect::from_min_size(egui::pos2(x, rect.min.y), egui::vec2(cell_width, height));
        // A frame reads as blank when the keyframe governing it holds nothing
        // at all — no art *and* no sound — across its own cell and every frame
        // of its span, so the hold after a blank keyframe no longer looks
        // filled. A sound keyframe carries no art but is not blank: its cell
        // stays occupied and shows the waveform.
        let blank = layer
            .frames
            .keyframe_at(frame)
            .is_some_and(|k| k.is_blank() && k.sound.is_none());
        if let Some(end) = folder_end {
            let kind = match frame {
                f if f > end => FrameKind::Empty,
                f if f == end => FrameKind::SpanEnd,
                _ => FrameKind::Span,
            };
            let selected = state.timeline_selection.as_ref().is_some_and(|s| s.contains(layer.id, frame));
            draw_frame_cell(&grid, cell, frame, kind, None, false, selected, highlight_wash, Some(folder_fill()), frame == end);
            continue;
        }
        draw_frame_cell(
            &grid,
            cell,
            frame,
            layer.frame_kind(frame),
            tween_cell(layer, frame, length),
            blank,
            state
                .timeline_selection
                .as_ref()
                .is_some_and(|s| s.contains(layer.id, frame))
                || (frame == state.current_frame
                    && state.timeline_selection.is_none()
                    && (state.active_layer == Some(layer.id)
                        || state.selected_layers.contains(&layer.id))),
            highlight_wash,
            None,
            matches!(layer.frame_kind(frame + 1), FrameKind::Empty),
        );
    }
    // **A puppet's one row carries every part's keys**: a dot on each frame
    // where any part is keyed, so its poses read as one strip.
    if layer.puppet {
        let keys = puppet_row_keys(scene, layer.id);
        let ink = Palette::text();
        for frame in visible.clone().filter(|f| keys.binary_search(f).is_ok()) {
            let centre = egui::pos2(grid_left + (frame as f32 + 0.5) * cell_width, rect.center().y);
            grid.circle_filled(centre, (cell_width * 0.3).clamp(2.0, 4.5), ink);
        }
    }
    // A sound layer draws its waveform across the frames the sound covers, over
    // the cells and translucently, so an animator finds the accents by looking.
    // It stops where the sound does — at the next keyframe on the layer, so a
    // blank keyframe cuts the waveform off just as it silences the audio.
    if let Some(waveform) = state.waveforms.get(&layer.id) {
        let sound_end = layer
            .frames
            .keyframes()
            .iter()
            .map(|k| k.start)
            .find(|s| *s > waveform.start_frame);
        draw_waveform(
            &grid, waveform, grid_left, rect, height, &visible, cell_width, sound_end,
        );
    }

    let active = state.active_layer == Some(layer.id) || state.selected_layers.contains(&layer.id);
    // **The selected layer is marked along its whole row**, not only on its
    // name: a faint wash of the theme's selection colour over the frames and
    // the layer's own colour as a line along the bottom of the row, carried on
    // from the name cell's, so the layer whose artwork is lit on the stage can
    // be followed across the timeline to any frame.
    if active {
        let [r, g, b, _] = Palette::active().to_array();
        let row = egui::Rect::from_min_max(egui::pos2(grid_left, rect.min.y), rect.max);
        grid.rect_filled(
            row,
            0.0,
            Color32::from_rgba_unmultiplied(r, g, b, ACTIVE_ROW_WASH_ALPHA),
        );
        let [r, g, b, _] = layer.color.to_rgba8().to_u8_array();
        grid.rect_filled(
            egui::Rect::from_min_max(egui::pos2(grid_left, rect.max.y - 2.0), rect.max),
            0.0,
            Color32::from_rgb(r, g, b),
        );
    }

    // -- name column, pinned and drawn over the grid ----------------------
    let painter = ui.painter_at(name_row.intersect(ui.clip_rect()));
    // Only the layer being worked on takes the solid blue. The others in a
    // multi-layer selection — a vertical frame drag selects a dozen — get a
    // light wash instead, so their names stay readable and their own
    // highlights still show: a column of solid blue hid every name in it.
    // A collapsed folder stands for the active layer filed out of sight in
    // it, so the picked object's row is highlighted even inside a puppet.
    let current = state.active_layer.is_some_and(|active| {
        active == layer.id
            || (layer.kind == LayerKind::Folder && layer.collapsed && scene.layers().is_inside(active, layer.id))
    });
    if current {
        // Animate marks the selected layer with a blue name panel and its own
        // outline colour as a line along the bottom of the row — the theme's
        // own "active/selected" role, not a fixed blue.
        painter.rect_filled(name_row, 0.0, Palette::row_selected());
        let [r, g, b, _] = layer.color.to_rgba8().to_u8_array();
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(name_row.min.x, name_row.max.y - 2.0),
                name_row.max,
            ),
            0.0,
            Color32::from_rgb(r, g, b),
        );
    } else {
        // Opaque, so the scrolling grid never shows through the pinned names.
        painter.rect_filled(name_row, 0.0, names_bg());
        // H2: the highlight wash. Painted only when the row is not the
        // current one — the solid blue above already owns that name cell.
        if let Some(h) = layer.highlight {
            let [r, g, b, _] = h.to_rgba8().to_u8_array();
            painter.rect_filled(
                name_row,
                0.0,
                Color32::from_rgba_unmultiplied(r, g, b, HIGHLIGHT_WASH_ALPHA),
            );
        }
    }
    if active && !current {
        let [r, g, b, _] = Palette::active().to_array();
        painter.rect_filled(name_row, 0.0, Color32::from_rgba_unmultiplied(r, g, b, 0x50));
    }
    // H2: the highlight's own bar at the row's left edge, painted last
    // so it stays visible even on the active row, whose blue would otherwise
    // cover it.
    if let Some(h) = layer.highlight {
        let [r, g, b, _] = h.to_rgba8().to_u8_array();
        let bar = egui::Rect::from_min_max(
            name_row.min,
            egui::pos2(name_row.min.x + HIGHLIGHT_BAR_WIDTH, name_row.max.y),
        );
        painter.rect_filled(bar, 0.0, Color32::from_rgb(r, g, b));
    }

    // **The parenting view puts the graph where the names go.** Everything
    // right of it — the switches, the colour chip, the frame grid, and every
    // click they answer — is untouched, because parenting is a thing layers do
    // rather than a different set of layers.
    if state.depth_view {
        depth_cell(ui, scene, layer, name_row, &painter, state, out);
    } else {
        let name_rect = name_area(name_row).intersect(name_row);
        // Where the name's text starts (it is painted 2 px in from here), and
        // where its own click zone starts.
        let (text_x, click_left, mark) = if state.parenting_view {
            // **The parenting view draws the graph where the names go, and the
            // names after it** — still the layer's name, so it still selects,
            // renames, opens the layer menu and **drags to reorder** as it does
            // in the plain view. Its zone starts past the node's own 18 px hit
            // box, so the node keeps its drag-to-parent and the two gestures
            // never share a pixel.
            //
            // **A folder has its triangle where the others have a node**, and
            // what is filed in it is set in (user 2026-12-24: layers could not
            // be put in a folder and the folder closed): it draws nothing, so
            // it has nothing to link. One linked in an older film keeps a node.
            let indent = folder_depth(scene, layer.id) as f32 * DISCLOSURE_WIDTH;
            let text_left = if layer.kind == LayerKind::Folder {
                let left = name_row.min.x + parenting::INSET - parenting::RADIUS + indent;
                let triangle = egui::Rect::from_min_size(egui::pos2(left, name_row.center().y - 7.0), egui::vec2(DISCLOSURE_WIDTH, 14.0));
                let id = ui.id().with(("timeline-folder-triangle", layer.id.0));
                if disclosure_triangle(ui, &painter, triangle, id, layer.collapsed) {
                    out.toggle_collapsed = Some(layer.id);
                }
                let linked = layer.follows.is_some() || scene.layers().iter().any(|l| l.follows == Some(layer.id));
                if linked { parenting_node(ui, scene, layer, name_row, indent + DISCLOSURE_WIDTH, &painter, out) } else { triangle.right() + 2.0 }
            } else {
                parenting_node(ui, scene, layer, name_row, indent, &painter, out)
            }
            .min(name_rect.max.x);
            let mark = match layer.kind {
                LayerKind::Folder if layer.puppet => "P ",
                LayerKind::Folder => "F ",
                _ => "",
            };
            (text_left - 2.0, text_left, mark)
        } else {
            // Defects brief item 3c: a flat 12 px for "has any parent at all"
            // drew a folder's grandchild at the same indent as its child — one
            // step per folder, so nesting reads as nesting.
            let indent = folder_depth(scene, layer.id) as f32 * 12.0;
            let mark = match layer.kind {
                LayerKind::Folder if layer.puppet => "P ",
                LayerKind::Folder => "F ",
                LayerKind::Mask => "M ",
                LayerKind::InverseMask => "iM ",
                LayerKind::Guide => "G ",
                LayerKind::Masked | LayerKind::Guided => ". ",
                LayerKind::Normal => "",
            };

            // I2: the disclosure triangle, one column reserved on every row so a
            // folder's name and a plain layer's name still line up.
            let triangle_rect = egui::Rect::from_min_size(
                egui::pos2(name_row.min.x + 2.0 + indent, name_row.center().y - 5.0),
                egui::vec2((DISCLOSURE_WIDTH - 2.0).max(1.0), 10.0),
            );
            if layer.kind == LayerKind::Folder {
                let triangle_id = ui.id().with(("timeline-folder-triangle", layer.id.0));
                if disclosure_triangle(ui, &painter, triangle_rect, triangle_id, layer.collapsed) {
                    out.toggle_collapsed = Some(layer.id);
                }
            }

            // The name's own click/drag zone starts past the triangle column, so
            // clicking the triangle never also selects or drags the row.
            let text_x = (name_row.min.x + indent + DISCLOSURE_WIDTH).min(name_rect.max.x);
            (text_x, text_x, mark)
        };
        let name_click_rect =
            egui::Rect::from_min_max(egui::pos2(click_left, name_rect.min.y), name_rect.max);
        let name_id = ui.id().with(("timeline-layer-name", layer.id.0));
        let name_resp = ui.interact(name_click_rect, name_id, Sense::click_and_drag());
        // In the parenting view too: once it showed the names, a view that
        // looked like the plain one but would not let a layer be dragged read
        // as reordering being broken.
        name_resp.dnd_set_drag_payload(crate::rig_panel::DraggedPart::Layer(layer.id));
        if name_resp.clicked() {
            let shift = ui.input(|i| i.modifiers.shift);
            let toggle = ui.input(|i| i.modifiers.command || i.modifiers.ctrl);
            if shift {
                // I1: sweep from the anchor (or the active layer, if there is
                // no anchor yet) to the layer just clicked, in stack order —
                // pulling in a collapsed folder's hidden children when the
                // folder itself falls inside the range. The anchor itself
                // does not move.
                let anchor = state
                    .range_anchor
                    .or(state.active_layer)
                    .unwrap_or(layer.id);
                let order = state.row_filter.visible_row_order(scene.layers());
                let range = crate::selection::layer_range(&order, anchor, layer.id);
                out.select_layers = Some(crate::selection::expand_collapsed_folders(scene, &range));
            } else if toggle {
                let mut current = state.selected_layers.clone();
                if !current.contains(&layer.id) {
                    current.push(layer.id);
                } else {
                    current.retain(|&id| id != layer.id);
                }
                out.select_layers = Some(current);
                // Ctrl/Cmd+click moves the anchor, so a Shift+click right
                // after sweeps from the layer just toggled.
                out.set_range_anchor = Some(layer.id);
            } else {
                out.select_layer = Some(layer.id);
            }
        }
        if name_resp.double_clicked() {
            start_layer_rename(ui.ctx(), layer);
        }
        name_resp.context_menu(|ui| {
            // Right-clicking one of several selected layers keeps them all
            // selected — the menu then offers "Highlight Selected Layers"
            // and acts on the lot. Re-selecting here, every frame the menu
            // was open, collapsed the selection to this one layer.
            if !state.selected_layers.contains(&layer.id) {
                out.select_layer = Some(layer.id);
            }
            layer_context_menu(ui, scene, layer, state, out);
        });

        // Being renamed: a text field where the name is.
        let renaming = layer_rename(ui.ctx()).is_some_and(|(id, ..)| id == layer.id);
        if renaming {
            let field = egui::Rect::from_min_max(egui::pos2(text_x, name_rect.min.y + 1.0), egui::pos2(name_rect.max.x, name_rect.max.y - 1.0));
            let renamed = layer_rename_field(ui, timeline_rename_key(), layer.id, &layer.name, |ui, edit| {
                ui.put(field, edit.font(FontId::proportional(11.0)).margin(egui::vec2(2.0, 0.0)))
            });
            if let Some(name) = renamed {
                out.rename_layer = Some((layer.id, name));
            }
        } else
        // **Clipped to the name area.** A painted string does not wrap or
        // truncate itself, and a long layer name would otherwise be drawn
        // straight through the three switches to its right.
        {
        painter.with_clip_rect(name_rect).text(
            egui::pos2(text_x + 2.0, name_row.center().y),
            Align2::LEFT_CENTER,
            format!("{mark}{}", layer.name),
            FontId::proportional(11.0),
            // On the selected row's blue, the ink made to be read against
            // it; the ordinary text colour vanished into it in Light.
            match (current, layer.shown()) {
                (true, true) => Palette::accent_text(),
                (true, false) => Palette::accent_text().gamma_multiply(0.6),
                (false, true) => Palette::text(),
                (false, false) => Palette::text_dim(),
            },
        );
        }
    }

    // **Animate's three columns, beside the name** — eye, lock and outline,
    // painted rather than laid out as widgets because the whole grid is.
    let hover = ui.ctx().input(|i| i.pointer.hover_pos());
    let switches = switch_columns(name_row);
    for (column, icon) in switches.iter().zip(crate::panels::LayerIcon::ALL) {
        let on = match icon {
            crate::panels::LayerIcon::Eye => layer.shown(),
            crate::panels::LayerIcon::Lock => layer.locked,
            crate::panels::LayerIcon::Outline => layer.outline,
        };
        let hovered = hover.is_some_and(|p| column.contains(p) && response.hovered());
        crate::panels::paint_layer_icon(&painter, *column, icon, on, layer.color, hovered);
    }

    // The layer's colour chip, which is also its outline-view colour.
    let chip = egui::Rect::from_min_size(
        egui::pos2(
            switches[0].left() - crate::panels::CHIP_WIDTH - SWITCH_GAP,
            name_row.center().y - 4.0,
        ),
        egui::vec2(7.0, 8.0),
    );
    let [r, g, b, a] = layer.color.to_rgba8().to_u8_array();
    painter.rect_filled(chip, 1.0, Color32::from_rgba_unmultiplied(r, g, b, a));

    // A light being dragged over this row lands above it, or above the next
    // layer down, and lights from there downwards.
    if scene.edit_path().is_empty()
        && let Some(drop) =
            light_drop_target(ui, &painter, name_row, scene, DropRow::Layer(layer.id))
    {
        out.place_light = Some(drop);
    }

    // **F1**: a layer being dragged over this row shows where it will land
    // and — with everything filed under it — moves it there on drop. See
    // `docs/TIMELINE_LIGHTS_FOLDERS_PLAN.md` F1: the top and bottom quarters
    // of the row mean "beside it, at this nesting level"; the middle half of
    // a **Folder** row means "into it"; the middle half of anything else is
    // the nearest of above/below. See `drop_zone`, the pure decision this
    // reads, and `buzz_scene::LayerStack::move_to`, which moves a folder's
    // whole contiguous block rather than just the one row.
    if let Some(drop) = layer_drop(ui, &painter, name_row, scene, layer) {
        out.move_layer = Some(drop);
    }
    // The parenting view's node dragged over a folder: into it, like the name.
    if state.parenting_view && layer.kind == LayerKind::Folder {
        parenting::record_folder(ui.ctx(), layer.id, name_row);
        if parenting::dragging(ui.ctx()).is_some_and(|from| from != layer.id)
            && hover.is_some_and(|p| name_row.contains(p))
        {
            painter.rect_filled(name_row, 0.0, Palette::active().gamma_multiply(0.4));
        }
    }

    // The grid begins to the right of the pinned column, not at its scrolled
    // origin, so a click on the pinned names is never read as a frame click.
    let grid_edge = pinned_left + LAYER_COLUMN;
    let drag_id = egui::Id::new("timeline_frame_vertical_drag");

    let clicked_frame = |ui: &Ui| -> Option<u32> {
        let pos = ui.ctx().input(|i| i.pointer.interact_pos())?;
        (pos.x >= grid_edge).then(|| {
            let frame = ((pos.x - grid_left) / cell_width).floor().max(0.0) as u32;
            frame.min(columns.saturating_sub(1))
        })
    };

    // **Move Frames**: a press inside the current frame selection, dragged
    // sideways, picks the selected frames up rather than starting a new
    // selection — Animate's frame drag. Read from where the button went down,
    // not where the pointer is once egui decides it is a drag, or a quick
    // flick would miss the selection it started on. Shift and Ctrl keep their
    // sweep, so extending a selection from inside it still works.
    let move_press = response.drag_started().then(|| {
        let press = ui
            .ctx()
            .input(|i| i.pointer.press_origin().or(i.pointer.interact_pos()))?;
        let modified = ui.input(|i| i.modifiers.shift || i.modifiers.command || i.modifiers.ctrl);
        if press.x < grid_edge || modified {
            return None;
        }
        let frame = (((press.x - grid_left) / cell_width).floor().max(0.0) as u32)
            .min(columns.saturating_sub(1));
        let selection = state.timeline_selection.as_ref()?;
        selection
            .contains(layer.id, frame)
            .then_some(FrameMoveDrag {
                press_frame: frame,
                current_frame: frame,
                press_layer: layer.id,
                first_frame: selection.first_frame,
                rows: 0,
            })
    });
    if let Some(Some(drag)) = move_press {
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new(FRAME_MOVE_DRAG), drag));
    }
    frame_move_drag(
        ui, scene, &grid, layer.id, rect, grid_left, cell_width, columns, state, out,
    );

    // **A frame drag starts on the row and the frame that were pressed** —
    // read from the press, not from wherever the pointer is once egui calls
    // it a drag: by then a quick downward flick was already on the next row,
    // and the row the drag began on was left out. Which rows it reaches is
    // decided once per frame after every row is laid out
    // (`frame_drag_select`), by row order, so rows scrolled out of view
    // are included too.
    if response.drag_started()
        && !matches!(move_press, Some(Some(_)))
        && let Some(pos) = ui
            .ctx()
            .input(|i| i.pointer.press_origin().or(i.pointer.interact_pos()))
        && pos.x >= grid_edge
    {
        let at = ((pos.x - grid_left) / cell_width).max(0.0);
        let frame = at.floor() as u32;
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                drag_id,
                FrameVerticalDrag {
                    start_y: pos.y,
                    start_at: at,
                    start_frame: frame.min(columns.saturating_sub(1)),
                    current_frame: frame.min(columns.saturating_sub(1)),
                    anchor_layer: Some(layer.id),
                },
            );
        });
    }

    // **Option/Alt-click selects the whole column**: this frame on every
    // layer, the one-click version of a drag from the top row to the bottom.
    let column_click = response.clicked() && ui.input(|i| i.modifiers.alt);
    if column_click && let Some(frame) = clicked_frame(ui) {
        out.select_cells = Some(column_selection(scene, &state.row_filter, frame, layer.id));
        out.scrub_to = Some(frame);
    }

    if response.clicked() && !column_click {
        // A switch first: clicking the eye hides the layer, it does not also
        // select it and move the playhead to frame one.
        let hit = ui
            .ctx()
            .input(|i| i.pointer.interact_pos())
            .and_then(|pos| switch_at(name_row, pos));
        if let Some(icon) = hit {
            out.toggle_layer = Some((layer.id, icon));
        } else {
            if let Some(frame) = clicked_frame(ui) {
                let shift = ui.input(|i| i.modifiers.shift);
                if shift {
                    if let Some(old) = &state.timeline_selection {
                        let order: Vec<_> = scene.layers().iter().map(|l| l.id).collect();
                        let a = order
                            .iter()
                            .position(|id| *id == old.anchor_layer)
                            .unwrap_or(0);
                        let b = order.iter().position(|id| *id == layer.id).unwrap_or(a);
                        let layers = order[a.min(b)..=a.max(b)].iter().copied();
                        out.select_cells = Some(crate::TimelineSelection::new(
                            layers,
                            old.anchor_frame,
                            frame,
                            old.anchor_layer,
                            old.anchor_frame,
                        ));
                    } else {
                        out.select_cells = Some(crate::TimelineSelection::cell(layer.id, frame));
                    }
                } else {
                    out.select_cells = Some(crate::TimelineSelection::cell(layer.id, frame));
                }
                out.scrub_to = Some(frame);
            } else {
                out.select_layer = Some(layer.id);
            }
        }
    }

    // **Two right-click menus, decided by where the pointer is.**
    //
    // Animate has a frame menu on the frames and a layer menu on the name, and
    // they are different sets of commands about different things. The frame
    // menu opening over a layer's name was the only menu here, so hiding or
    // deleting a layer from the timeline had no route at all.
    //
    // **M1**: both `in_name_column` and the clicked frame are captured once,
    // on `response.secondary_clicked()` — the frame the menu opens — rather
    // than read from the live pointer inside the menu closure below, which
    // runs again every frame the popup stays open. Moving the pointer toward
    // the popup afterwards used to re-pick the column and re-select or
    // re-scrub on every one of those frames. See
    // `docs/TIMELINE_LIGHTS_FOLDERS_PLAN.md` M1.
    let menu_target_id = ui.id().with(("timeline-layer-menu-target", layer.id.0));
    if response.secondary_clicked() {
        let in_name_column = ui
            .ctx()
            .input(|i| i.pointer.interact_pos())
            .is_some_and(|pos| pos.x < grid_edge);
        // Read the frame before taking the data lock: `clicked_frame` reads
        // the pointer through `ctx.input`, and egui's context lock is not
        // re-entrant — calling it inside `data_mut` froze the app.
        let frame = clicked_frame(ui);
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                menu_target_id,
                MenuTarget {
                    frame,
                    in_name_column,
                },
            )
        });
    }
    response.context_menu(|ui| {
        let target = ui
            .ctx()
            .data(|d| d.get_temp::<MenuTarget>(menu_target_id))
            .unwrap_or_default();
        let clicked = target.frame;
        if !clicked.is_some_and(|f| {
            state
                .timeline_selection
                .as_ref()
                .is_some_and(|s| s.contains(layer.id, f))
        }) {
            if let Some(frame) = clicked {
                out.select_cells = Some(crate::TimelineSelection::cell(layer.id, frame));
            } else if !state.selected_layers.contains(&layer.id) {
                // A layer already among several selected keeps them all.
                out.select_layer = Some(layer.id);
            }
        }
        if target.in_name_column {
            layer_context_menu(ui, scene, layer, state, out);
            return;
        }
        // Opening the frame menu moves the playhead first, so the command that
        // follows lands on the frame the user pointed at rather than wherever
        // the playhead happened to be.
        if let Some(frame) = clicked
            && out.scrub_to.is_none()
        {
            out.scrub_to = Some(frame);
        }
        frame_context_menu(ui, scene, out);
    });
}

/// Animate's right-click menu on a layer's name.
///
/// The same three switches the columns carry, spelled out — nothing on a
/// fifteen-point painted square says which one hides a layer — plus the layer
/// commands, which is where Delete belongs: a destructive action does not want
/// to be a fourth small square beside three toggles.
/// One layer's depth, in the layer column.
///
/// The name, the number, and a bar showing where the layer sits between the
/// camera and the focal plane — so the stack can be read at a glance rather
/// than one layer at a time.
///
/// # Why the bar is worth the room
///
/// A column of numbers says what the depths *are* and not how they relate,
/// which is the only thing anybody asks of depth: whether this layer is in
/// front of that one, and by how much. The bar answers it by being longer.
fn depth_cell(
    ui: &mut Ui,
    scene: &Scene,
    layer: &buzz_scene::Layer,
    name_row: egui::Rect,
    painter: &egui::Painter,
    state: &TimelineState,
    out: &mut TimelineResponse,
) {
    let area = name_area(name_row).intersect(name_row);

    // The name first, narrowed to leave room for the number and the bar.
    let name_width = (area.width() * 0.42).clamp(40.0, 110.0);
    // A folder opens and closes here too.
    let mut name_x = area.min.x + 4.0 + folder_depth(scene, layer.id) as f32 * DISCLOSURE_WIDTH;
    if layer.kind == LayerKind::Folder {
        let triangle = egui::Rect::from_min_size(egui::pos2(name_x - 2.0, area.center().y - 7.0), egui::vec2(DISCLOSURE_WIDTH, 14.0));
        let id = ui.id().with(("timeline-folder-triangle", layer.id.0));
        if disclosure_triangle(ui, painter, triangle, id, layer.collapsed) {
            out.toggle_collapsed = Some(layer.id);
        }
        name_x += DISCLOSURE_WIDTH;
    }
    painter
        .with_clip_rect(egui::Rect::from_min_size(
            area.min,
            egui::vec2(name_width, area.height()),
        ))
        .text(
            egui::pos2(name_x, area.center().y),
            Align2::LEFT_CENTER,
            layer.name.clone(),
            FontId::proportional(11.0),
            if layer.shown() {
                Palette::text()
            } else {
                Palette::text_dim()
            },
        );

    // The number, draggable. Bounded just short of the focal distance: a layer
    // *at* the camera's focal point has no size on screen, and one past it is
    // behind the lens and not drawn at all.
    let focal = if state.focal_distance.is_finite() && state.focal_distance > 1.0 {
        state.focal_distance
    } else {
        1000.0
    };
    // The near side is the camera's own bound, so a drag here and a drag in the
    // Layer Depth panel stop in the same place; the far side matches it only so
    // that the bar below reads symmetrically about the focal plane.
    let limit = -state.nearest_depth;

    let number = egui::Rect::from_min_size(
        egui::pos2(area.min.x + name_width, area.center().y - 9.0),
        egui::vec2(54.0, 18.0),
    );

    // **Painted and interacted, not `put`.**
    //
    // `Ui::put` builds a child `Ui` and then advances the parent's cursor past
    // it — and this rect is pinned to the viewport's left edge rather than
    // sitting where the row was laid out, so every layer row grew by the height
    // of its own depth box and the rows drifted apart down the timeline. The
    // switches beside a layer's name are painted for exactly this reason; so is
    // this. `interact` claims the pointer without claiming any space.
    let response = ui.interact(
        number,
        egui::Id::new(("layer-depth", layer.id.0)),
        Sense::click_and_drag(),
    );

    // Dragging sideways changes the depth, at a speed set by the focal
    // distance so the control feels the same whatever the lens.
    if response.dragged() {
        let step = response.drag_delta().x as f64 * (focal / 400.0);
        if step != 0.0 {
            out.set_depth = Some((layer.id, (layer.depth + step).clamp(-limit, limit)));
        }
    }
    if response.double_clicked() {
        // Back to the stage, which is the value everything is measured from.
        out.set_depth = Some((layer.id, 0.0));
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }

    let hot = response.hovered() || response.dragged();
    painter.rect_filled(
        number,
        2.0,
        if hot {
            Palette::chrome()
        } else {
            Color32::TRANSPARENT
        },
    );
    painter.text(
        egui::pos2(number.max.x - 4.0, number.center().y),
        Align2::RIGHT_CENTER,
        format!("{:.0}", layer.depth),
        FontId::proportional(11.0),
        if layer.depth == 0.0 {
            Palette::text_dim()
        } else {
            Palette::text()
        },
    );
    response.on_hover_text(
        "How far this layer sits from the focal plane. Drag sideways to move \
         it; double-click to put it back on the stage. Positive is further \
         away, and draws smaller; negative is nearer the camera.",
    );

    // The bar: the focal plane is the middle, and the layer's mark slides
    // either side of it.
    let track = egui::Rect::from_min_max(
        egui::pos2(number.max.x + 6.0, area.center().y - 3.0),
        egui::pos2(area.max.x - 2.0, area.center().y + 3.0),
    );
    if track.width() > 12.0 {
        painter.rect_filled(track, 2.0, Palette::chrome());
        // The focal plane, where depth is zero.
        let middle = track.center().x;
        painter.line_segment(
            [
                egui::pos2(middle, track.min.y - 2.0),
                egui::pos2(middle, track.max.y + 2.0),
            ],
            egui::Stroke::new(1.0, Palette::text_dim()),
        );
        let t = (layer.depth / limit).clamp(-1.0, 1.0) as f32;
        let x = middle + t * (track.width() * 0.5 - 2.0);
        let [r, g, b, _] = layer.color.to_rgba8().to_u8_array();
        painter.circle_filled(
            egui::pos2(x, track.center().y),
            3.5,
            Color32::from_rgb(r, g, b),
        );
    }
}

/// One layer's node in the parenting view, and the drag that rewires it.
///
/// Animate's gesture exactly: press the node of the layer you want to *move*,
/// drag to the layer you want it to follow, let go. Dropping anywhere that is
/// not another node detaches it, which is how a limb is taken off a rig without
/// hunting for a "none" entry in a menu.
fn parenting_node(
    ui: &mut Ui,
    scene: &Scene,
    layer: &buzz_scene::Layer,
    name_row: egui::Rect,
    // How far the folders it is filed in set it in.
    indent: f32,
    painter: &egui::Painter,
    out: &mut TimelineResponse,
) -> f32 {
    let ctx = ui.ctx().clone();
    let generation = parenting::generation(scene, layer.id);
    let centre = parenting::node_centre(name_row, generation) + egui::vec2(indent, 0.0);
    // Recorded before anything is drawn, so the connector pass below can find
    // both ends of a link however far apart their rows are.
    parenting::record_node(&ctx, layer.id, centre);

    // The name still has to be readable — a graph of anonymous dots says which
    // layers are linked but not which layers they are — so it runs from just
    // right of the node to where the switches begin. `layer_row` paints it
    // (and lets it be clicked and renamed) from the x handed back.
    let text_left = centre.x + parenting::RADIUS + 5.0;

    let hit = egui::Rect::from_center_size(centre, egui::vec2(18.0, 18.0));
    let response = ui.interact(
        hit,
        egui::Id::new(("parent-node", layer.id.0)),
        Sense::click_and_drag(),
    );

    if response.drag_started() {
        parenting::set_dragging(&ctx, Some(layer.id));
    }

    let dragging = parenting::dragging(&ctx);
    let source = dragging == Some(layer.id);
    // A node this drag could legally land on. Refusing the link here rather
    // than on release is what makes the illegal target *look* illegal.
    let target =
        dragging.is_some_and(|from| from != layer.id && scene.layers().can_follow(from, layer.id));
    let hovered = ui
        .ctx()
        .input(|i| i.pointer.hover_pos())
        .is_some_and(|p| hit.contains(p));

    let [r, g, b, _] = layer.color.to_rgba8().to_u8_array();
    let colour = Color32::from_rgb(r, g, b);
    // The node the drag came from and the node it would land on are both lit,
    // because a link has two ends and the gesture is about both of them.
    let ring = if source || (target && hovered) {
        Palette::active()
    } else if layer.follows.is_some() {
        Palette::text()
    } else {
        Palette::text_dim()
    };
    painter.circle_filled(centre, parenting::RADIUS, colour);
    painter.circle_stroke(
        centre,
        parenting::RADIUS,
        egui::Stroke::new(
            if source || (target && hovered) {
                2.0
            } else {
                1.0
            },
            ring,
        ),
    );

    // The line the pointer is dragging, drawn from the node it started on.
    if source && let Some(pointer) = ui.ctx().input(|i| i.pointer.interact_pos()) {
        painter.line_segment([centre, pointer], egui::Stroke::new(1.5, Palette::active()));
    }

    // **The drop.** Read on the *source* node's response, because that is the
    // widget egui gives the drag to for its whole life — the node under the
    // pointer at the end never sees a release of its own.
    // Only noted here: which node it landed on is decided after the last
    // row, when every node on screen is known (`parenting::take_dropped`).
    if response.drag_stopped() {
        match ui.ctx().input(|i| i.pointer.interact_pos()) {
            Some(at) => parenting::set_dropped(&ctx, layer.id, at),
            None => out.set_follows = parenting::drop_decision(scene.layers(), layer.id, None).map(|parent| (layer.id, parent)),
        }
        parenting::set_dragging(&ctx, None);
    }

    // **Detaching, spelled out.** Dropping a node in open space unlinks it,
    // but a gesture is not an option — there is nothing on screen that says it
    // is possible. A right-click on the node says so, and names the parent it
    // would break from so the answer is never guessed at.
    let parent_name = layer
        .follows
        .and_then(|id| scene.layers().get(id).map(|l| l.name.clone()));
    response.context_menu(|ui| match &parent_name {
        Some(name) => {
            if ui.button(format!("Detach from {name}")).clicked() {
                out.set_follows = Some((layer.id, None));
                ui.close();
            }
        }
        None => {
            ui.label(
                egui::RichText::new("Not parented\nDrag this node onto another to parent it")
                    .small()
                    .weak(),
            );
        }
    });

    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        let tip = match &parent_name {
            Some(name) => format!(
                "Follows {name}\nDrag onto another layer's node to re-parent \u{b7} \
                 drag into empty space to detach \u{b7} right-click to detach"
            ),
            None => "Drag onto another layer's node to make this follow it \u{b7} onto a folder to put it inside".to_string(),
        };
        response.clone().on_hover_text(tip);
    }
    text_left
}

/// Every keyframe start on the layers filed under a puppet folder, sorted.
fn puppet_row_keys(scene: &Scene, folder: LayerId) -> Vec<u32> {
    let layers = scene.layers();
    let under = |id: LayerId| {
        let mut at = layers.get(id).and_then(|l| l.parent);
        for _ in 0..layers.len() + 1 {
            match at {
                Some(p) if p == folder => return true,
                Some(p) => at = layers.get(p).and_then(|l| l.parent),
                None => return false,
            }
        }
        false
    };
    let mut keys: Vec<u32> = layers
        .iter()
        .filter(|l| under(l.id))
        .flat_map(|l| l.frames.keyframes().iter().map(|k| k.start).collect::<Vec<_>>())
        .collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// Where the timeline keeps the layer it is renaming; the Layers panel has a
/// key of its own, so a name is edited in one place at a time.
fn timeline_rename_key() -> egui::Id {
    egui::Id::new("timeline-layer-rename")
}

/// The layer being renamed in the panel keyed `panel`, the text typed so far,
/// and whether its field has had focus yet; kept in egui's memory between
/// frames.
pub(crate) fn layer_rename_in(ctx: &egui::Context, panel: egui::Id) -> Option<(LayerId, String, bool)> {
    ctx.data(|d| d.get_temp(panel))
}

pub(crate) fn set_layer_rename_in(ctx: &egui::Context, panel: egui::Id, layer: LayerId, text: String, focused: bool) {
    ctx.data_mut(|d| d.insert_temp(panel, (layer, text, focused)));
}

/// Begin renaming `layer` in `panel`, starting from `name` as it stands.
pub(crate) fn start_layer_rename_in(ctx: &egui::Context, panel: egui::Id, layer: LayerId, name: &str) {
    set_layer_rename_in(ctx, panel, layer, name.to_string(), false);
}

pub(crate) fn end_layer_rename_in(ctx: &egui::Context, panel: egui::Id) {
    ctx.data_mut(|d| d.remove::<(LayerId, String, bool)>(panel));
}

/// **A layer's name being edited in place**, when `layer` is the one `panel`
/// is renaming: the text field holding what has been typed so far, placed by
/// `place` where the name would otherwise be drawn, and focused on its first
/// frame. Enter, or focus leaving, keeps the name — an empty or unchanged one
/// does not — and Escape leaves it as it was; either ends the rename. The
/// new name, on the frame it is kept. `None` when `layer` is not being
/// renamed here, so the caller draws the name as usual.
pub(crate) fn layer_rename_field(
    ui: &mut Ui,
    panel: egui::Id,
    layer: LayerId,
    current: &str,
    place: impl FnOnce(&mut Ui, egui::TextEdit<'_>) -> egui::Response,
) -> Option<String> {
    let (_, mut text, focused) = layer_rename_in(ui.ctx(), panel).filter(|(id, ..)| *id == layer)?;
    let edit = place(ui, egui::TextEdit::singleline(&mut text));
    if !focused {
        edit.request_focus();
    }
    let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
    if escape {
        end_layer_rename_in(ui.ctx(), panel);
        None
    } else if focused && edit.lost_focus() || enter {
        // Enter, or a click anywhere else, keeps it — an empty name does not.
        end_layer_rename_in(ui.ctx(), panel);
        let name = text.trim().to_string();
        (!name.is_empty() && name != current).then_some(name)
    } else {
        set_layer_rename_in(ui.ctx(), panel, layer, text, true);
        None
    }
}

/// The layer being renamed in the timeline; see [`layer_rename_in`].
fn layer_rename(ctx: &egui::Context) -> Option<(LayerId, String, bool)> {
    layer_rename_in(ctx, timeline_rename_key())
}

fn start_layer_rename(ctx: &egui::Context, layer: &buzz_scene::Layer) {
    start_layer_rename_in(ctx, timeline_rename_key(), layer.id, &layer.name);
}

fn layer_context_menu(
    ui: &mut Ui,
    scene: &Scene,
    layer: &buzz_scene::Layer,
    state: &TimelineState,
    out: &mut TimelineResponse,
) {
    ui.label(egui::RichText::new(&layer.name).small().weak());
    if ui.button("Rename Layer").clicked() {
        start_layer_rename(ui.ctx(), layer);
        ui.close();
    }
    ui.separator();

    for (icon, label) in [
        (
            crate::panels::LayerIcon::Eye,
            if layer.shown() {
                "Hide Layer"
            } else {
                "Show Layer"
            },
        ),
        (
            crate::panels::LayerIcon::Lock,
            if layer.locked {
                "Unlock Layer"
            } else {
                "Lock Layer"
            },
        ),
        (
            crate::panels::LayerIcon::Outline,
            if layer.outline {
                "Show Layer Filled"
            } else {
                "Show Layer as Outlines"
            },
        ),
    ] {
        if ui.button(label).clicked() {
            out.toggle_layer = Some((layer.id, icon));
            ui.close();
        }
    }

    // H2: Animate's Highlight Layer — a colour to pick this layer out down
    // the track, independent of its automatic colour chip.
    // This layer only, so layers can be coloured one after another and each
    // keeps its own; "Highlight Selected Layers" below colours a selection.
    ui.menu_button("Highlight", |ui| {
        crate::panels::highlight_menu_body(ui, layer.highlight, |picked| {
            out.set_highlight = Some((vec![layer.id], picked));
        });
    });
    if state.selected_layers.len() > 1 {
        let selected = state.selected_layers.clone();
        ui.menu_button("Highlight Selected Layers", |ui| {
            crate::panels::highlight_menu_body(ui, None, |picked| {
                out.set_highlight = Some((selected.clone(), picked));
            });
        });
    }

    // **Mask**, as Animate's layer menu has it: this layer masks the one
    // below, and both are locked — the stage shows a mask's effect only on
    // locked layers, so without the lock it looked as if nothing happened.
    // Ticked on a mask layer, where it turns the pair back into plain layers.
    if layer.kind != LayerKind::Folder {
        use buzz_scene::LayerKind as K;
        let is_mask = matches!(layer.kind, K::Mask | K::InverseMask);
        let rows: Vec<&std::sync::Arc<buzz_scene::Layer>> = scene.layers().iter().collect();
        let below = rows
            .iter()
            .position(|l| l.id == layer.id)
            .and_then(|i| rows.get(i + 1))
            .filter(|l| l.kind != K::Folder)
            .map(|l| l.id);
        if ui.checkbox(&mut is_mask.clone(), "Mask").clicked() {
            out.set_kinds = Some(if is_mask {
                // Unmask: the mask and every layer it was clipping go back.
                let mut kinds = vec![(layer.id, K::Normal, false)];
                let start = rows.iter().position(|l| l.id == layer.id).unwrap_or(0) + 1;
                kinds.extend(
                    rows[start.min(rows.len())..]
                        .iter()
                        .take_while(|l| l.kind == K::Masked)
                        .map(|l| (l.id, K::Normal, false)),
                );
                kinds
            } else {
                let mut kinds = vec![(layer.id, K::Mask, true)];
                if let Some(below) = below {
                    kinds.push((below, K::Masked, true));
                }
                kinds
            });
            ui.close();
        }
        ui.menu_button("Layer Type", |ui| {
            for choice in [K::Normal, K::Mask, K::InverseMask, K::Masked, K::Guide, K::Guided] {
                if ui.selectable_label(layer.kind == choice, choice.display_name()).clicked() {
                    out.set_kinds = Some(vec![(layer.id, choice, false)]);
                    ui.close();
                }
            }
        });
    }

    // **F2: a way out of a folder that does not require dragging.** Placed
    // just after the folder's own block — the same place it would land if
    // it were dragged out and dropped directly below the folder.
    if let Some(folder) = layer.parent {
        if ui.button("Move Out of Folder").clicked() {
            let new_parent = scene.layers().get(folder).and_then(|f| f.parent);
            let mut block = vec![folder];
            block.extend(scene.layers().descendants_of(folder));
            let after = block
                .iter()
                .filter_map(|id| scene.layers().index_of(*id))
                .max()
                .map(|i| i + 1)
                .unwrap_or(0);
            out.move_layer = Some((layer.id, after, new_parent));
            ui.close();
        }
    }

    // **Parenting, without having to find the view.**
    //
    // The node graph is the way to *see* a rig, and the way to build one when
    // the layers are on screen together. This is the other way in: a layer, and
    // the list of layers it could follow, right where the layer is. Both make
    // the same edit.
    ui.separator();

    // **Detaching is one click, at the top level.** It was inside the "Parent
    // To" submenu, which is the right place to *choose* a parent and the wrong
    // place to look for a way out of one — nobody opens a menu called "parent
    // to" to stop parenting. Named for the parent, so it says what it breaks.
    if let Some(parent) = layer.follows {
        let name = scene
            .layers()
            .get(parent)
            .map(|l| l.name.clone())
            .unwrap_or_else(|| "parent".to_string());
        if ui.button(format!("Detach from {name}")).clicked() {
            out.set_follows = Some((layer.id, None));
            ui.close();
        }
    }

    ui.menu_button("Parent To", |ui| {
        if ui
            .add_enabled(layer.follows.is_some(), egui::Button::new("None (detach)"))
            .clicked()
        {
            out.set_follows = Some((layer.id, None));
            ui.close();
        }
        ui.separator();
        let mut offered = false;
        for other in scene.layers().iter() {
            // A layer cannot follow itself, nor anything that already follows
            // it — that would be a cycle with nothing sensible to draw.
            if other.id == layer.id || !scene.layers().can_follow(layer.id, other.id) {
                continue;
            }
            offered = true;
            let already = layer.follows == Some(other.id);
            if ui.selectable_label(already, &other.name).clicked() {
                out.set_follows = Some((layer.id, Some(other.id)));
                ui.close();
            }
        }
        if !offered {
            ui.label(
                egui::RichText::new("No other layer can be its parent")
                    .small()
                    .weak(),
            );
        }
    });

    // **Tweens on whole layers** (user 2026-11-28): on the layers picked,
    // or this one when it is not among them — every span on them, as
    // Animate's layer selection is every frame.
    ui.separator();
    for tween in [TweenRequest::Classic, TweenRequest::Remove] {
        if ui.button(tween.label()).clicked() {
            let layers = if state.selected_layers.contains(&layer.id) {
                state.selected_layers.clone()
            } else {
                vec![layer.id]
            };
            out.select_layers = Some(layers);
            out.tween = Some(tween);
            ui.close();
        }
    }

    ui.separator();
    if ui.button("Select All Layers").clicked() {
        out.select_layers = Some(scene.layers().iter().map(|l| l.id).collect());
        ui.close();
    }
    for command in [
        crate::Command::NewLayer,
        crate::Command::NewLayerFolder,
        crate::Command::MoveLayerUp,
        crate::Command::MoveLayerDown,
        crate::Command::DeleteLayer,
        crate::Command::GroupEmptyLayers,
        crate::Command::RemoveFolder,
        crate::Command::RemoveAllFolders,
    ] {
        if ui.button(command.label()).clicked() {
            // The folder right-clicked is the one it means.
            if command == crate::Command::RemoveFolder {
                out.select_layer = Some(layer.id);
            }
            out.command = Some(command);
            ui.close();
        }
    }
}

/// The tween drawn in one cell, if any.
///
/// `None` for a frame with no tween, which is the overwhelmingly common case
/// and costs one keyframe lookup.
fn tween_cell(layer: &buzz_scene::Layer, frame: u32, length: u32) -> Option<TweenCell> {
    let span = layer.frames.tween_span_at(frame)?;
    let (r, g, b) = span.tween.kind.timeline_tint()?;
    Some(TweenCell {
        tint: crate::theme::tween_tint(Color32::from_rgb(r, g, b)),
        complete: span.is_complete(),
        // The arrowhead sits on the last frame the tween covers, so the span
        // reads as one arrow running between its two keyframes.
        arrow: frame == span.last_frame(length) && frame > span.start,
    })
}

/// How a single cell participates in a tween span.
#[derive(Debug, Clone, Copy)]
struct TweenCell {
    tint: Color32,
    /// False when the tween has no keyframe to run to. Drawn dashed, because
    /// nothing will actually move.
    complete: bool,
    /// Draw the arrowhead here.
    arrow: bool,
}

/// Animate's right-click menu on a frame.
fn frame_context_menu(ui: &mut Ui, scene: &Scene, out: &mut TimelineResponse) {
    // User 2026-12-18: "on right click I don't have copy or paste frame
    // options". Cut, Copy and Paste Frames act on the frames selected.
    for command in [crate::Command::CutFrames, crate::Command::CopyFrames, crate::Command::PasteFrames] {
        let button = egui::Button::new(command.label()).shortcut_text(crate::command::shortcut_text(ui.ctx(), command));
        if ui.add(button).clicked() {
            out.command = Some(command);
            ui.close();
        }
    }
    ui.separator();
    if ui.button("Select All Layers at This Frame").clicked() {
        let layers: Vec<_> = scene.layers().iter().map(|l| l.id).collect();
        if let Some(anchor) = layers.first().copied() {
            let frame = out.scrub_to.unwrap_or(0);
            out.select_cells = Some(crate::TimelineSelection::new(
                layers, frame, frame, anchor, frame,
            ));
        }
        ui.close();
    }
    ui.separator();
    frame_action_items(ui, out);
    ui.separator();
    mood_menu(ui, out);
    ui.separator();

    for tween in [
        TweenRequest::Motion,
        TweenRequest::Shape,
        TweenRequest::Classic,
        TweenRequest::Remove,
    ] {
        if ui.button(tween.label()).clicked() {
            out.tween = Some(tween);
            ui.close();
        }
    }
}

/// **Mood ▸** (user 2026-12-11: "when I select the range I can select from a
/// dropdown the mood, and that mood is done"): the selected frames of a
/// character get its lip sync, blinks and head movement made in the mood.
fn mood_menu(ui: &mut Ui, out: &mut TimelineResponse) {
    ui.menu_button("Mood", |ui| {
        for mood in buzz_act::mood::Mood::ALL {
            if ui.button(mood.name()).on_hover_text(mood.hint()).clicked() {
                out.set_mood = Some(mood.name().to_string());
                ui.close();
            }
        }
        ui.separator();
        if ui
            .button("Character Traits\u{2026}")
            .on_hover_text("This character's own way of moving: mouth size, blinks, head, breathing. Every mood starts from it")
            .clicked()
        {
            out.edit_traits = true;
            ui.close();
        }
    });
}

/// Insert/Remove Frame, Insert Keyframe, Insert Blank Keyframe and Clear
/// Keyframe, with their shortcuts: the frame menu's own commands.
fn frame_action_items(ui: &mut Ui, out: &mut TimelineResponse) {
    for action in [
        FrameAction::InsertFrame,
        FrameAction::RemoveFrame,
        FrameAction::InsertKeyframe,
        FrameAction::InsertBlankKeyframe,
        FrameAction::ClearKeyframe,
    ] {
        let button = egui::Button::new(action.label()).shortcut_text(action.shortcut_text());
        if ui.add(button).clicked() {
            out.action = Some(action);
            ui.close();
        }
    }
}

/// Draw a sound's envelope across the frames it covers.
///
/// Drawn as a bar per frame, mirrored about the middle — the shape of the
/// sound, in the same units as the frames beside it, so what you see lines up
/// with what you can key.
fn draw_waveform(
    painter: &egui::Painter,
    waveform: &Waveform,
    grid_left: f32,
    row: egui::Rect,
    height: f32,
    visible: &std::ops::Range<u32>,
    cell_width: f32,
    // The frame the sound stops on — the next keyframe on the layer — past
    // which no waveform is drawn, so a blank keyframe cuts the strip off.
    end: Option<u32>,
) {
    let middle = row.center().y;
    let half = (height * 0.5 - 2.0).max(1.0);
    // Deep red, nearly opaque, so the accents an animator times to stand out
    // on Animate's light paper; a thin centre line keeps silence readable.
    let colour = Color32::from_rgba_unmultiplied(150, 18, 28, 230);

    // Only the trimmed section of the clip is drawn, laid out from the sound's
    // start frame: timeline frame `start_frame + i` shows clip frame
    // `level_start + i`, up to the out-point (`level_end`) or the clip's end.
    let last_level = waveform
        .level_end
        .unwrap_or(waveform.levels.len())
        .min(waveform.levels.len());
    let first = waveform.start_frame.max(visible.start);
    let stop = {
        let clip_end = waveform.start_frame as u64 + last_level.saturating_sub(waveform.level_start) as u64;
        // The sound also stops at the next keyframe (a blank keyframe cuts
        // it), so the waveform does too.
        let mut stop = clip_end.min(visible.end as u64);
        if let Some(e) = end {
            stop = stop.min(e as u64);
        }
        stop as u32
    };
    if first >= stop {
        return;
    }
    let x0 = grid_left + first as f32 * cell_width;
    let x1 = grid_left + stop as f32 * cell_width;
    painter.line_segment(
        [egui::pos2(x0, middle), egui::pos2(x1, middle)],
        Stroke::new(1.0, colour.gamma_multiply(0.6)),
    );

    let per = WAVE_PEAKS_PER_FRAME;
    let has_peaks = !waveform.peaks.is_empty();
    // One vertical stroke per screen pixel at most: below that the slices
    // would overdraw each other for nothing.
    let slices = if has_peaks { (cell_width.floor() as usize).clamp(1, per) } else { 1 };
    let slice_w = cell_width / slices as f32;
    for frame in first..stop {
        let clip_frame = waveform.level_start + (frame - waveform.start_frame) as usize;
        let x = grid_left + frame as f32 * cell_width;
        for k in 0..slices {
            let (lo, hi) = if has_peaks {
                // The slices this column covers, merged.
                let from = clip_frame * per + k * per / slices;
                let to = (clip_frame * per + (k + 1) * per / slices).max(from + 1);
                waveform.peaks.get(from..to.min(waveform.peaks.len())).map_or((0.0, 0.0), |s| {
                    s.iter().fold((0.0f32, 0.0f32), |(lo, hi), &(a, b)| (lo.min(a), hi.max(b)))
                })
            } else {
                let level = waveform.levels.get(clip_frame).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                (-level, level)
            };
            let top = middle - hi.clamp(-1.0, 1.0) * half;
            let bottom = (middle - lo.clamp(-1.0, 1.0) * half).max(top + 1.0);
            let left = x + k as f32 * slice_w;
            painter.rect_filled(
                egui::Rect::from_min_max(egui::pos2(left, top), egui::pos2(left + slice_w.max(1.0), bottom)),
                0.0,
                colour,
            );
        }
    }
}

/// Every shown row at `frame` — the whole column — anchored on `anchor`.
fn column_selection(scene: &Scene, filter: &RowFilter, frame: u32, anchor: LayerId) -> crate::TimelineSelection {
    let rows = display_rows(scene, filter);
    let anchor = if rows.contains(&anchor) { anchor } else { rows.first().copied().unwrap_or(anchor) };
    crate::TimelineSelection::new(rows, frame, frame, anchor, frame)
}

/// **The rows a frame drag covers**, decided once all of them are laid out:
/// every shown row from the one the drag began on to the one under the
/// pointer, in timeline order — so a row scrolled out of view between the two
/// is in it as surely as one on screen. Past the last row (or above the
/// first) the drag reaches the end, and near the edge of the view the
/// timeline scrolls, so rows below the fold can be reached at all.
fn frame_drag_select(ui: &mut Ui, scene: &Scene, columns: u32, state: &TimelineState, out: &mut TimelineResponse) {
    let drag_id = egui::Id::new("timeline_frame_vertical_drag");
    let Some(mut drag) = ui.ctx().data(|d| d.get_temp::<FrameVerticalDrag>(drag_id)) else {
        return;
    };
    let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos())) else {
        return;
    };
    let rows = display_rows(scene, &state.row_filter);
    let geometry: Vec<(LayerId, egui::Rect, f32, f32)> = rows
        .iter()
        .filter_map(|&id| {
            ui.ctx()
                .data(|d| d.get_temp::<(egui::Rect, f32, f32)>(egui::Id::new((ROW_GEOMETRY, id))))
                .map(|(r, g, w)| (id, r, g, w))
        })
        .collect();
    // The frames' left edge and cell width from a row drawn this pass: a row scrolled out of view
    // keeps the geometry it had when last drawn, from before any scroll since.
    let pass = ui.ctx().cumulative_pass_nr();
    let drawn: Vec<LayerId> = ui
        .ctx()
        .data(|d| d.get_temp::<(u64, Vec<LayerId>)>(egui::Id::new(ROWS_DRAWN)))
        .filter(|(stamp, _)| *stamp == pass)
        .map(|(_, rows)| rows)
        .unwrap_or_default();
    let Some(&(_, _, grid_left, cell_width)) = geometry.iter().find(|(id, ..)| drawn.contains(id)).or(geometry.first()) else {
        return;
    };
    let under = geometry
        .iter()
        .find(|(_, r, _, _)| pos.y < r.max.y)
        .or(geometry.last())
        .map(|(id, ..)| *id);
    let from = drag.anchor_layer.and_then(|a| rows.iter().position(|&id| id == a)).unwrap_or(0);
    let to = under.and_then(|u| rows.iter().position(|&id| id == u)).unwrap_or(from);
    let picked: Vec<LayerId> = rows[from.min(to)..=from.max(to)].to_vec();

    let at = ((pos.x - grid_left) / cell_width).max(0.0);
    drag.current_frame = if (at - drag.start_at).abs() < 1.0 { drag.start_frame } else { (at.floor() as u32).min(columns.saturating_sub(1)) };
    ui.ctx().data_mut(|d| d.insert_temp(drag_id, drag));
    out.select_layers = Some(picked.clone());
    out.scrub_to = Some(drag.current_frame);

    // The block being swept, washed over the frames — never over the names,
    // which stay readable while the drag is on.
    let clip = ui.clip_rect();
    let grid = ui.painter_at(egui::Rect::from_min_max(egui::pos2(clip.min.x + LAYER_COLUMN, clip.min.y), clip.max));
    let first = drag.start_frame.min(drag.current_frame);
    let last = drag.start_frame.max(drag.current_frame);
    let [r, g, b, _] = Palette::active().to_array();
    for (id, row, grid_left, cell_width) in &geometry {
        if !picked.contains(id) {
            continue;
        }
        let block = egui::Rect::from_min_max(
            egui::pos2(grid_left + first as f32 * cell_width, row.min.y),
            egui::pos2(grid_left + (last + 1) as f32 * cell_width, row.max.y),
        );
        grid.rect_filled(block, 0.0, Color32::from_rgba_unmultiplied(r, g, b, 0x70));
        grid.rect_stroke(block, 0.0, Stroke::new(1.5, Palette::active()), StrokeKind::Inside);
    }

    edge_scroll(ui, pos);
}

/// **Moving frames scrolls the timeline too.** Dragging a selection of
/// frames up or down to another layer used to stop at the edge of the view:
/// a layer scrolled out of sight could not be reached without letting go.
/// Now the drag scrolls the rows (and the frames) under it, exactly as
/// sweeping out a selection does; the row under the pointer is read from where
/// each row is drawn, so the ghost and the drop follow the scroll.
///
/// Past the top or bottom edge the pointer is over no row, so the drag aims
/// at the first or last row in view — the one the scroll keeps bringing in.
fn frame_move_autoscroll(ui: &mut Ui, scene: &Scene, state: &TimelineState) {
    let id = egui::Id::new(FRAME_MOVE_DRAG);
    let Some(mut drag) = ui.ctx().data(|d| d.get_temp::<FrameMoveDrag>(id)) else {
        return;
    };
    let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos())) else {
        return;
    };
    let clip = ui.clip_rect();
    if pos.y < clip.min.y || pos.y >= clip.max.y {
        let rows = display_rows(scene, &state.row_filter);
        let pass = ui.ctx().cumulative_pass_nr();
        let drawn: Vec<LayerId> = ui
            .ctx()
            .data(|d| d.get_temp::<(u64, Vec<LayerId>)>(egui::Id::new(ROWS_DRAWN)))
            .filter(|(stamp, _)| *stamp == pass)
            .map(|(_, rows)| rows)
            .unwrap_or_default();
        let in_view: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, layer)| drawn.contains(layer))
            .filter_map(|(index, &layer)| {
                ui.ctx()
                    .data(|d| d.get_temp::<(egui::Rect, f32, f32)>(egui::Id::new((ROW_GEOMETRY, layer))))
                    .filter(|(row, ..)| row.min.y >= clip.min.y - 0.5 && row.max.y <= clip.max.y + 0.5)
                    .map(|_| index)
            })
            .collect();
        let edge_row = if pos.y < clip.min.y { in_view.first() } else { in_view.last() };
        if let (Some(&here), Some(pressed)) =
            (edge_row, rows.iter().position(|&layer| layer == drag.press_layer))
        {
            drag.rows = here as i32 - pressed as i32;
            ui.ctx().data_mut(|d| d.insert_temp(id, drag));
        }
    }
    edge_scroll(ui, pos);
}

/// Auto-scroll at the edges of the timeline while a drag is on, faster the
/// further past them the pointer is.
fn edge_scroll(ui: &mut Ui, pos: egui::Pos2) {
    let clip = ui.clip_rect();
    const EDGE: f32 = 12.0;
    let mut delta = egui::Vec2::ZERO;
    if pos.y > clip.max.y - EDGE {
        delta.y = -(pos.y - (clip.max.y - EDGE)).min(40.0);
    } else if pos.y < clip.min.y + EDGE {
        delta.y = ((clip.min.y + EDGE) - pos.y).min(40.0);
    }
    if pos.x > clip.max.x - EDGE {
        delta.x = -(pos.x - (clip.max.x - EDGE)).min(40.0);
    } else if pos.x < clip.min.x + LAYER_COLUMN + EDGE && pos.x > clip.min.x + LAYER_COLUMN - EDGE * 4.0 {
        delta.x = ((clip.min.x + LAYER_COLUMN + EDGE) - pos.x).min(40.0);
    }
    if delta != egui::Vec2::ZERO && ui.input(|i| i.pointer.primary_down()) {
        ui.scroll_with_delta(delta);
        ui.ctx().request_repaint();
    }
}

/// Draw one frame cell using Animate's conventions.
fn draw_frame_cell(
    painter: &egui::Painter,
    cell: egui::Rect,
    // Zero-based frame number: Animate shades every fifth empty one.
    frame: u32,
    kind: FrameKind,
    tween: Option<TweenCell>,
    blank: bool,
    playhead: bool,
    highlight_wash: Option<Color32>,
    // The row's own fill for an occupied cell, in place of the paper colour
    // — the camera's light blue. `None` for an ordinary layer.
    occupied_fill: Option<Color32>,
    // A span closes at this cell's right edge: the next frame is empty.
    span_ends: bool,
) {
    // The frame grid, brightest where there is the most to see: a frame that
    // **holds art** stands out light; a **blank** keyframe and the span it holds
    // open are the plainer grey; a frame with **no layer** under it reads as
    // the panel behind it — the theme's own background rather than a block
    // fixed to Dark's. `blank` is true for the whole span a blank keyframe
    // governs, not just its own cell. A tween tints its whole span so it
    // reads apart too. `filled`/`blank_fill` stay close to Animate's own
    // paper regardless of theme — see `Colors::timeline_cell_filled`.
    let filled = Palette::timeline_cell_filled();
    let blank_fill = Palette::timeline_cell_blank();
    let empty = if frame % 5 == 4 {
        Palette::cell_empty_fifth()
    } else {
        Palette::cell_empty()
    };
    let background = match (kind, tween) {
        (FrameKind::Empty, _) => empty,
        (_, Some(t)) => t.tint,
        _ if blank => blank_fill,
        _ => occupied_fill.unwrap_or(filled),
    };
    painter.rect_filled(cell, 0.0, background);

    // **Rows ruled, frames notched** — Animate's grid. A hairline along the
    // bottom of every row separates the layers; between frames only a short
    // notch at the foot of the row counts them, so the grid reads as rows
    // rather than as a wall of boxes. The one full-height line is where a
    // span begins or ends — the edge of a keyframe's block, as in Animate.
    let on_empty = matches!(kind, FrameKind::Empty) && tween.is_none();
    let rule = if on_empty {
        Palette::timeline_rule_empty()
    } else {
        Palette::timeline_rule_filled()
    };
    painter.rect_filled(
        egui::Rect::from_min_max(egui::pos2(cell.min.x, cell.max.y - 1.0), cell.max),
        0.0,
        rule,
    );
    let notch = (cell.height() * 0.2).clamp(3.0, 5.0);
    painter.rect_filled(
        egui::Rect::from_min_max(egui::pos2(cell.max.x - 1.0, cell.max.y - notch), cell.max),
        0.0,
        rule,
    );
    // The same near-black ink as the keyframe dots.
    let edge = Palette::frame_mark();
    if matches!(kind, FrameKind::Keyframe | FrameKind::BlankKeyframe) {
        painter.rect_filled(
            egui::Rect::from_min_max(cell.min, egui::pos2(cell.min.x + 1.0, cell.max.y)),
            0.0,
            edge,
        );
    }
    if span_ends && !matches!(kind, FrameKind::Empty) {
        painter.rect_filled(
            egui::Rect::from_min_max(egui::pos2(cell.max.x - 1.0, cell.min.y), cell.max),
            0.0,
            edge,
        );
    }

    // H2: the highlight wash — over the background and its ruling, under
    // every mark the frame draws next, exactly like the name cell's own.
    if let Some(wash) = highlight_wash {
        painter.rect_filled(cell, 0.0, wash);
    }

    if let Some(t) = tween {
        draw_tween_mark(painter, cell, t);
    }

    let centre = cell.center();
    let dot = 3.0;
    // On Animate's light grid the marks are near-black — the same ink a
    // transform handle's outline uses in every theme, since both have to read
    // against a paper-light fill regardless of which way the chrome runs.
    let mark = Palette::frame_mark();

    match kind {
        FrameKind::Empty => {}
        FrameKind::Keyframe => {
            // Filled circle: a keyframe with artwork.
            painter.circle_filled(egui::pos2(centre.x, cell.max.y - 5.0), dot, mark);
        }
        FrameKind::BlankKeyframe => {
            // Hollow circle: a keyframe that deliberately shows nothing.
            painter.circle_stroke(
                egui::pos2(centre.x, cell.max.y - 5.0),
                dot,
                Stroke::new(1.0, mark),
            );
        }
        FrameKind::Span => {}
        FrameKind::SpanEnd => {
            // Hollow rectangle: the last frame of a span.
            let end = egui::Rect::from_center_size(
                egui::pos2(centre.x, cell.max.y - 5.0),
                egui::vec2(5.0, 5.0),
            );
            painter.rect_stroke(end, 0.0, Stroke::new(1.0, mark), StrokeKind::Inside);
        }
    }

    if playhead {
        // Animate marks the current frame's whole column with a translucent
        // wash, not just an outline — drawn in the theme's own accent rather
        // than a colour fixed to one hex value regardless of theme.
        painter.rect_filled(cell, 0.0, Palette::frame_selected());
    }
}

/// The line an animator reads a tween by: solid with an arrowhead when the
/// tween runs between two keyframes, dashed when it has nowhere to go.
fn draw_tween_mark(painter: &egui::Painter, cell: egui::Rect, tween: TweenCell) {
    let y = cell.center().y;
    // The accent, not plain text ink: the line is what says "this span is
    // tweened" at a glance, so it gets the one colour the theme reserves for
    // "the thing that is happening" rather than blending into the grid.
    let stroke = Stroke::new(1.0, Palette::tween_line());

    if tween.complete {
        painter.line_segment(
            [egui::pos2(cell.min.x, y), egui::pos2(cell.max.x, y)],
            stroke,
        );
    } else {
        // Animate's broken-tween dashes. Two short strokes per cell is enough
        // to read as dashed at this width without any dash-pattern support.
        let quarter = cell.width() / 4.0;
        for i in 0..2 {
            let x0 = cell.min.x + (i as f32 * 2.0 + 0.5) * quarter;
            painter.line_segment([egui::pos2(x0, y), egui::pos2(x0 + quarter, y)], stroke);
        }
    }

    if tween.arrow {
        let tip = egui::pos2(cell.max.x - 1.0, y);
        let back = 4.0;
        painter.add(egui::Shape::convex_polygon(
            vec![
                tip,
                egui::pos2(tip.x - back, y - 3.0),
                egui::pos2(tip.x - back, y + 3.0),
            ],
            Palette::tween_line(),
            Stroke::NONE,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **The Camera row runs to the end of the film**: a camera keyed at 0
    /// and 10 on a timeline whose longest layer is 40 frames shows its span
    /// to frame 39 — the hold after its last key — and nothing past it.
    #[test]
    fn the_camera_row_runs_to_the_longest_layer() {
        let mut scene = Scene::default();
        let layer = scene.add_layer("Long", LayerKind::Normal);
        scene.update_layer(layer, |l| {
            l.frames.insert_frame(39);
        });
        let centre = scene.stage().stage_rect().center();
        scene.camera_mut().enabled = true;
        scene.camera_mut().set_key(buzz_scene::CameraKey::new(0, centre));
        scene.camera_mut().set_key(buzz_scene::CameraKey::new(10, centre));
        let end = scene.camera().last_frame().max(scene.stage_layers().frame_count() - 1);
        assert_eq!(end, 39);
        assert_eq!(camera_cell(scene.camera(), 10, end), FrameKind::Keyframe);
        assert_eq!(camera_cell(scene.camera(), 25, end), FrameKind::Span, "held after the last key");
        assert_eq!(camera_cell(scene.camera(), 39, end), FrameKind::SpanEnd);
        assert_eq!(camera_cell(scene.camera(), 40, end), FrameKind::Empty);
    }
    /// **The Shadow row is drawn as a layer is** (user 2026-12-21): no keys is
    /// the blank key at frame 1 held to the end; a shadow key is a keyframe
    /// in paper, not blank; a blank key and its hold are blank; a tweened key
    /// washes to the next key.
    #[test]
    fn the_shadow_row_is_drawn_like_a_layer() {
        use buzz_scene::{ObjectId, ObjectShadow, ShadowKey, ShadowLayer};
        let mut layer = ShadowLayer::default();
        let end = 9;
        assert_eq!(shadow_cell_look(&layer, 0, end), (FrameKind::BlankKeyframe, true, false));
        assert_eq!(shadow_cell_look(&layer, 4, end), (FrameKind::Span, true, false), "held");
        assert_eq!(shadow_cell_look(&layer, 9, end), (FrameKind::SpanEnd, true, false), "to the film's end");
        assert_eq!(shadow_cell_look(&layer, 10, end).0, FrameKind::Empty);

        let on = |frame: u32, tween: bool| {
            let mut key = ShadowKey::new(frame);
            key.shadows.insert(ObjectId(1), ObjectShadow { on: true, ..Default::default() });
            key.tween = tween;
            key
        };
        layer.set_key(on(3, false));
        assert_eq!(shadow_cell_look(&layer, 0, end), (FrameKind::BlankKeyframe, true, false));
        assert_eq!(shadow_cell_look(&layer, 2, end), (FrameKind::SpanEnd, true, false), "blank before the first key");
        assert_eq!(shadow_cell_look(&layer, 3, end), (FrameKind::Keyframe, false, false), "key in paper");
        assert_eq!(shadow_cell_look(&layer, 6, end), (FrameKind::Span, false, false));

        let mut off = ShadowKey::new(6);
        off.shadows.insert(ObjectId(1), ObjectShadow { on: false, ..Default::default() });
        layer.set_key(off);
        assert_eq!(shadow_cell_look(&layer, 5, end), (FrameKind::SpanEnd, false, false));
        assert_eq!(shadow_cell_look(&layer, 6, end), (FrameKind::BlankKeyframe, true, false));
        assert_eq!(shadow_cell_look(&layer, 8, end), (FrameKind::Span, true, false), "blank hold");

        layer.set_key(on(3, true));
        assert_eq!(shadow_cell_look(&layer, 4, end).2, true, "tween wash between keys");
        assert_eq!(shadow_cell_look(&layer, 5, end).2, true);
        assert_eq!(shadow_cell_look(&layer, 7, end).2, false, "none after the last key");
        let tween = shadow_tween_cell(&layer, 5).unwrap();
        assert!(tween.arrow, "arrow on the last tweened frame");
        let (r, g, b) = buzz_scene::TweenKind::Classic.timeline_tint().unwrap();
        assert_eq!(tween.tint, crate::theme::tween_tint(Color32::from_rgb(r, g, b)), "a layer's classic tint");
    }

    use buzz_geom::Shape as _;
    use buzz_scene::ShapeData;
    use kurbo::Rect;
    use peniko::Color;

    /// The visible-column range is the heart of the timeline's virtualization:
    /// only cells overlapping the clip rectangle are painted, padded a column
    /// each side. Pins plan 1.6's arithmetic.
    /// Scrolled fully right, the film's end sits at three quarters of the
    /// frames view (user 2026-11-29), with at least 10 spare frames.
    #[test]
    fn the_last_frame_stands_three_quarters_across_when_scrolled_to_the_end() {
        // 2000 px of frames at 4 px a frame: 500 show, a quarter is 125.
        assert_eq!(frame_columns(100, 2000.0, 4.0), 100 + 125);
        // At the standard 12 px and several widths, the end lands at 3/4.
        for view in [700.0f32, 1200.0, 1600.0, 2400.0] {
            let (count, w) = (4567u32, 12.0f32);
            let columns = frame_columns(count, view, w);
            // Scrolled fully right the view's right edge is the last column's.
            let end_x = count as f32 * w - (columns as f32 * w - view);
            assert!((end_x / view - 0.75).abs() < 0.02, "{view}: end at {:.3} of the view", end_x / view);
        }
        // A tiny view still leaves 10 spare frames to click into.
        assert_eq!(frame_columns(10, 100.0, 40.0), 20);
        // No width known yet (first frame): the old 40 spare frames.
        assert_eq!(frame_columns(10, f32::NAN, 8.0), 50);
        assert_eq!(frame_columns(9_990, 4000.0, 4.0), 9_999);
    }

    #[test]
    fn visible_columns_covers_the_clip_and_pads_by_one() {
        let grid_left = 100.0;
        let cell_width = 10.0;
        let columns = 9_999;

        // A clip showing content x 300..500: cells 20..40, padded to 19..41.
        let clip = egui::Rect::from_min_max(egui::pos2(300.0, 0.0), egui::pos2(500.0, 50.0));
        let range = visible_columns(clip, grid_left, cell_width, columns);
        assert_eq!(range, 19..41);
        // Far fewer than the whole grid — that is the whole point.
        assert!(range.len() < 30);

        // Clamped to the grid at both ends.
        let far_left = egui::Rect::from_min_max(egui::pos2(-1000.0, 0.0), egui::pos2(-500.0, 1.0));
        assert_eq!(
            visible_columns(far_left, grid_left, cell_width, columns).start,
            0
        );
        let far_right =
            egui::Rect::from_min_max(egui::pos2(1e9, 0.0), egui::pos2(1e9 + 100.0, 1.0));
        let r = visible_columns(far_right, grid_left, cell_width, columns);
        assert!(r.start <= columns && r.end <= columns);
    }

    /// Every transport glyph draws at least one shape — the same guarantee
    /// `icons.rs`'s own `every_tool_draws_a_symbol` gives the tool strip, so
    /// a forgotten `Glyph` arm cannot render as a silently empty button.
    #[test]
    fn every_transport_glyph_draws_something() {
        let r = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(22.0, 22.0));
        for g in Glyph::ALL {
            assert!(
                !glyph_shapes(r, g, Color32::WHITE).is_empty(),
                "a transport glyph drew nothing"
            );
        }
    }

    /// A glyph's shapes stay inside the button they are drawn in, at any
    /// button size — the same property `icons.rs`'s
    /// `a_symbol_stays_inside_its_button` checks for the tool strip.
    #[test]
    fn a_transport_glyph_stays_inside_its_button() {
        for side in [8.0f32, 22.0, 64.0] {
            let r = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(side, side));
            for g in Glyph::ALL {
                for shape in glyph_shapes(r, g, Color32::WHITE) {
                    let bounds = shape.visual_bounding_rect();
                    if !bounds.is_positive() {
                        continue;
                    }
                    assert!(
                        r.expand(3.0).contains_rect(bounds),
                        "a transport glyph at {side}px drew {bounds:?} outside {r:?}"
                    );
                }
            }
        }
    }

    fn scene_with_frames() -> Scene {
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().unwrap().id;
        scene.add_shape(
            layer,
            ShapeData::filled(Rect::new(0.0, 0.0, 50.0, 50.0).to_path(1e-9), Color::WHITE),
        );
        scene.update_layer(layer, |l| {
            l.frames.insert_frame(23);
            l.frames.insert_keyframe(8);
            l.frames.insert_blank_keyframe(16);
        });
        scene.add_layer("Layer_2", LayerKind::Normal);
        scene
    }

    fn state() -> TimelineState {
        TimelineState {
            reveal_layer: None,
            beats: Vec::new(),
            waveforms: Default::default(),
            current_frame: 4,
            active_layer: None,
            selected_layers: Vec::new(),
            range_anchor: None,
            timeline_selection: None,
            camera_selected: false,
            shadow_selected: false,
            show_options: true,
            master_audio_layer: None,
            selected_light: None,
            light_row_selected: false,
            light_cells: None,
            shadow_cells: None,
            playing: false,
            onion_enabled: false,
            auto_keyframe: false,
            edit_multiple: false,
            onion_before: 2,
            onion_after: 2,
            frame_width: Metrics::FRAME_WIDTH,
            row_scale: 1.0,
            compact: false,
            focus_folders: false,
            protect_keyframes: None,
            frames_on_locked_layers: true,
            key_names: Default::default(),
            layer_filter: Default::default(),
            layer_search: String::new(),
            row_filter: Default::default(),
            parenting_view: false,
            depth_view: false,
            focal_distance: 1000.0,
            nearest_depth: -900.0,
            shot_end: None,
            stage_copied: None,
            talk_range_marking: None,
            talk_ranges: Vec::new(),
        }
    }

    /// **A node's indent is how deep it hangs in the rig.** This is the whole
    /// readability of the parenting view: a spine at the left, a hand three
    /// generations in from it.
    #[test]
    fn a_node_is_indented_by_its_generation() {
        let mut scene = Scene::default();
        let spine = scene.add_layer("Spine", LayerKind::Normal);
        let arm = scene.add_layer("Arm", LayerKind::Normal);
        let hand = scene.add_layer("Hand", LayerKind::Normal);
        scene.update_layer(arm, |l| l.follows = Some(spine));
        scene.update_layer(hand, |l| l.follows = Some(arm));

        assert_eq!(parenting::generation(&scene, spine), 0, "the root");
        assert_eq!(parenting::generation(&scene, arm), 1);
        assert_eq!(parenting::generation(&scene, hand), 2);

        // Indent follows from it, so the graph reads left to right.
        let row = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(210.0, 20.0));
        let x = |id| parenting::node_centre(row, parenting::generation(&scene, id)).x;
        assert!(x(spine) < x(arm) && x(arm) < x(hand));
    }

    /// Defects brief item 3c: a folder's grandchild indents one step further
    /// than its child, not the same flat 12 px every non-root layer used to
    /// get regardless of how many folders deep it actually was.
    #[test]
    fn a_layer_indents_once_per_folder_it_is_filed_under() {
        let mut scene = Scene::default();
        let outer = scene.add_layer("Folder 1", LayerKind::Folder);
        let inner = scene.add_layer("Folder 2", LayerKind::Folder);
        let leaf = scene.add_layer("Leaf", LayerKind::Normal);
        scene.update_layer(inner, |l| l.parent = Some(outer));
        scene.update_layer(leaf, |l| l.parent = Some(inner));

        assert_eq!(folder_depth(&scene, outer), 0, "the root folder");
        assert_eq!(folder_depth(&scene, inner), 1, "one folder down");
        assert_eq!(folder_depth(&scene, leaf), 2, "two folders down");
    }

    /// A `parent` chain that loops back on itself must stop rather than hang
    /// the timeline — the same guarantee `parenting::generation` gives its
    /// own (`follows`) chain.
    #[test]
    fn a_folder_cycle_does_not_hang_the_indent() {
        let mut scene = Scene::default();
        let a = scene.add_layer("A", LayerKind::Folder);
        let b = scene.add_layer("B", LayerKind::Folder);
        scene.update_layer(a, |l| l.parent = Some(b));
        scene.update_layer(b, |l| l.parent = Some(a));

        // Does not hang; the exact number only has to be finite and no larger
        // than the layer count.
        assert!(folder_depth(&scene, a) <= scene.layers().len());
    }

    /// Defects brief item 3a: the name column and the frame grid must share
    /// one row origin. Measured through egui's own painted output rather than
    /// trusted from the source: the layer-name background (`names_bg()`) and
    /// that row's own frame-0 cell (a blank keyframe's cell fill, distinct
    /// from both `names_bg()` and the ruler's background) must land at the
    /// same y for every layer row, in the same order top to bottom.
    ///
    /// `names_bg()` is [`Palette::panel`] now, the same fill the footer strip
    /// and an "empty" frame cell both paint — so a name row is told apart
    /// from those by its width, [`LAYER_COLUMN`] exactly, which neither of
    /// them share (the footer spans the whole panel; an empty cell is one
    /// frame wide).
    #[test]
    fn a_layer_rows_name_and_its_frame_cells_share_one_y_origin() {
        // `Scene::empty()`, not `::default()`: the default document's own
        // starter layer would be a fourth row this test does not ask for.
        // The camera defaults to disabled (`CameraTrack::default`), so there
        // is no camera row either — nothing but the ruler and three plain
        // layers, so every other cell fill in the output is one of theirs.
        let mut scene = Scene::empty();
        for name in ["One", "Two", "Three"] {
            scene.add_layer(name, LayerKind::Normal);
        }

        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut input = egui::RawInput::default();
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1000.0, 600.0),
        ));
        let s = state();
        let output = ctx.run_ui(input, |ui| {
            let _ = timeline_panel(ui, &scene, &s);
        });

        // A freshly added layer has exactly one keyframe, blank, at frame 0
        // (`LayerTimeline::default`) — `draw_frame_cell` paints a blank
        // keyframe's cell in this colour, distinct from every other fill in
        // the panel, so matching it picks out exactly one cell per row: that
        // row's frame 0, the one the name column's own left edge lines up
        // with.
        let blank_keyframe_cell = Palette::timeline_cell_blank();
        let names_bg = names_bg();

        let mut name_ys: Vec<f32> = Vec::new();
        let mut grid_ys: Vec<f32> = Vec::new();
        for clipped in &output.shapes {
            if let egui::Shape::Rect(r) = &clipped.shape {
                if r.fill == names_bg && (r.rect.width() - LAYER_COLUMN).abs() < 0.5 {
                    name_ys.push(r.rect.min.y);
                } else if r.fill == blank_keyframe_cell {
                    grid_ys.push(r.rect.min.y);
                }
            }
        }

        name_ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
        name_ys.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        // Animate Dark (user 2026-12-18: "exactly the same as animate dark
        // theme"): the ruler's heading cell is the panel's colour too, so the
        // topmost match is that cell, not a layer.
        if Palette::ruler_bg() == names_bg && !name_ys.is_empty() {
            name_ys.remove(0);
        }
        assert_eq!(name_ys.len(), 3, "expected one name row per layer");

        grid_ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
        grid_ys.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        assert_eq!(grid_ys.len(), 3, "expected one frame-0 cell per layer row");

        for (name_y, grid_y) in name_ys.iter().zip(grid_ys.iter()) {
            assert!(
                (name_y - grid_y).abs() < 0.5,
                "a name row at y={name_y} does not line up with its own \
                 frame grid row at y={grid_y}"
            );
        }
    }

    /// I1: **Shift+click sweeps a range; Ctrl/Cmd+click toggles one.** Drives
    /// real pointer clicks through [`timeline_panel`] itself, not just the
    /// pure `layer_range` function in `selection.rs` — so the modifier
    /// reading and the anchor bookkeeping actually in `layer_row`'s click
    /// handler are what is under test. `state()` is a plain fixture with no
    /// behaviour of its own, so each click's effect on the anchor and the
    /// selection is applied by hand between frames, exactly as
    /// `App::apply_timeline` would.
    /// The playhead is one line through every row, not a wash on two or three
    /// of them: with six layers it runs from the ruler past the last row.
    #[test]
    fn the_playhead_line_runs_down_through_every_row() {
        let mut scene = Scene::empty();
        for name in ["L1", "L2", "L3", "L4", "L5", "L6"] {
            scene.add_layer(name, LayerKind::Normal);
        }
        let ids: Vec<LayerId> = scene.layers().iter().map(|l| l.id).collect();
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut st = state();
        st.current_frame = 4;
        let screen = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 600.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run_ui(screen, |ui| {
            let _ = timeline_panel(ui, &scene, &st);
        });
        let line: egui::Rect = ctx
            .data(|d| d.get_temp(egui::Id::new(PLAYHEAD_LINE)))
            .expect("the playhead line is drawn");
        let row = |id: LayerId| -> (egui::Rect, f32, f32) {
            ctx.data(|d| d.get_temp(egui::Id::new((ROW_GEOMETRY, id))))
                .expect("row drawn")
        };
        let (first, grid_left, cell) = row(ids[0]);
        let (last, _, _) = row(*ids.last().unwrap());
        assert!(
            line.min.y <= first.min.y + 0.5,
            "starts at the first row: {line:?} vs {first:?}"
        );
        assert!(
            line.max.y >= last.max.y - 0.5,
            "reaches past the last row: {line:?} vs {last:?}"
        );
        let x = grid_left + 4.5 * cell;
        assert!(
            (line.center().x - x).abs() < 0.6,
            "at frame 5's centre: {} vs {x}",
            line.center().x
        );
    }

    /// **The frame numbers stay in sight** while the layers scroll up under
    /// them (user 2026-11-17): after scrolling down to the last layer, the
    /// ruler's "10" is where it was, above that row.
    #[test]
    fn the_ruler_stays_on_top_while_the_layers_scroll() {
        let mut scene = Scene::empty();
        let names: Vec<String> = (0..40).map(|i| format!("Row {}", (b'A' + (i % 26) as u8) as char)).collect();
        for name in &names {
            scene.add_layer(name, LayerKind::Normal);
        }
        let last = scene.layers().iter().last().map(|l| l.id).expect("a layer");
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut time = 0.0;
        let mut drive = |st: &TimelineState| -> Option<f32> {
            time += 0.1;
            let input = egui::RawInput {
                time: Some(time),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 400.0))),
                ..Default::default()
            };
            let out = ctx.run_ui(input, |ui| {
                let _ = timeline_panel(ui, &scene, st);
            });
            out.shapes.iter().find_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t) if t.galley.text() == "10" => Some(t.pos.y),
                _ => None,
            })
        };
        // Rows out of view are not drawn, so the last row is read: it
        // comes into view only once the layers have scrolled.
        let row_top = |ctx: &egui::Context| -> Option<f32> {
            ctx.data(|d| d.get_temp::<(egui::Rect, f32, f32)>(egui::Id::new((ROW_GEOMETRY, last)))).map(|r| r.0.min.y)
        };
        let still = state();
        drive(&still);
        let before = drive(&still).expect("the ruler's 10");
        assert!(row_top(&ctx).is_none_or(|y| y > 400.0), "the last row starts out of view");
        // Scrolled down to the last layer, as picking it on the stage does.
        let mut down = state();
        down.reveal_layer = Some(last);
        drive(&down);
        let after = (0..10).filter_map(|_| drive(&still)).last().expect("the ruler's 10, still drawn");
        let row_after = row_top(&ctx).expect("the last row is drawn");
        assert!(row_after < 400.0, "the layers scrolled the last row into view: {row_after}");
        assert!(row_after > after, "below the ruler: {row_after} vs {after}");
        assert!((after - before).abs() < 0.5, "the frame numbers stayed: {before} -> {after}");
    }

    /// **A picked object's row comes to the middle** even when it was
    /// already on screen, near the bottom.
    #[test]
    fn a_revealed_row_already_in_view_is_brought_to_the_middle() {
        let mut scene = Scene::empty();
        for i in 0..40 {
            scene.add_layer(&format!("Row {i}"), LayerKind::Normal);
        }
        let ids: Vec<LayerId> = scene.layers().iter().map(|l| l.id).collect();
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut time = 0.0;
        let mut drive = |st: &TimelineState| {
            time += 0.1;
            let input = egui::RawInput {
                time: Some(time),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 400.0))),
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                let _ = timeline_panel(ui, &scene, st);
            });
        };
        let top = |ctx: &egui::Context, id: LayerId| {
            ctx.data(|d| d.get_temp::<(egui::Rect, f32, f32)>(egui::Id::new((ROW_GEOMETRY, id)))).map(|r| r.0)
        };
        let still = state();
        drive(&still);
        drive(&still);
        // The lowest row fully on screen.
        let (low, before) = ids
            .iter()
            .filter_map(|id| top(&ctx, *id).filter(|r| r.max.y < 390.0).map(|r| (*id, r)))
            .max_by(|a, b| a.1.min.y.total_cmp(&b.1.min.y))
            .expect("rows on screen");
        assert!(before.min.y > 250.0, "picked near the bottom: {before:?}");
        let mut pick = state();
        pick.reveal_layer = Some(low);
        drive(&pick);
        for _ in 0..10 {
            drive(&still);
        }
        let after = top(&ctx, low).expect("still drawn");
        assert!(after.min.y < before.min.y - 40.0, "brought up towards the middle: {before:?} -> {after:?}");
    }

    /// Right-clicking a frame cell must not freeze the app. Capturing the
    /// menu's frame used to read the pointer inside `ctx.data_mut`, and
    /// egui's context lock is not re-entrant, so the UI thread waited on
    /// itself forever. Run on a thread so a regression fails instead of hangs.
    #[test]
    fn right_clicking_a_frame_does_not_freeze() {
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut scene = Scene::empty();
            let id = scene.add_layer("L1", LayerKind::Normal);
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx);
            let st = state();
            let drive = |events: Vec<egui::Event>| {
                let input = egui::RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 600.0),
                    )),
                    ..Default::default()
                };
                let _ = ctx.run_ui(input, |ui| {
                    let _ = timeline_panel(ui, &scene, &st);
                });
            };
            drive(vec![]);
            let (row, grid_left, cell) = ctx
                .data(|d| d.get_temp::<(egui::Rect, f32, f32)>(egui::Id::new((ROW_GEOMETRY, id))))
                .expect("row drawn");
            let at = egui::pos2(grid_left + 3.5 * cell, row.center().y);
            let click = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::default(),
            };
            drive(vec![egui::Event::PointerMoved(at)]);
            drive(vec![click(true)]);
            drive(vec![click(false)]);
            drive(vec![]);
            let _ = done.send(());
        });
        assert!(
            wait.recv_timeout(std::time::Duration::from_secs(20))
                .is_ok(),
            "right-clicking a frame deadlocked the timeline"
        );
    }

    /// **A light's row works like a layer's**: its eye switches it, and the
    /// master audio's layer is pinned right under the Camera, above every
    /// other row.
    #[test]
    fn a_light_row_has_switches_and_the_master_audio_is_pinned_on_top() {
        let mut scene = Scene::default();
        // A new layer goes in front, so the audio layer ends at the bottom.
        let audio = scene.add_stage_layer("Audio", LayerKind::Normal);
        for name in ["L1", "L2"] {
            scene.add_stage_layer(name, LayerKind::Normal);
        }
        let light = scene.add_light(buzz_scene::LightKind::lamp(buzz_geom::Point::new(10.0, 10.0)));

        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut st = state();
        st.master_audio_layer = Some(audio);
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 600.0));
        let frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(rect), events, ..Default::default() };
            let mut out = TimelineResponse::default();
            let _ = ctx.run_ui(input, |ui| out = timeline_panel(ui, &scene, &st));
            out
        };
        frame(vec![]);
        let row = |id: LayerId| ctx.data(|d| d.get_temp::<(egui::Rect, f32, f32)>(egui::Id::new((ROW_GEOMETRY, id)))).unwrap().0;
        let audio_row = row(audio);
        for id in scene.stage_layers().iter().map(|l| l.id).filter(|id| *id != audio) {
            assert!(audio_row.max.y <= row(id).min.y + 0.5, "the master audio is above every layer");
        }

        // The lamp's row sits between the pinned audio row and the first layer.
        let first = scene.stage_layers().iter().map(|l| l.id).find(|id| *id != audio).unwrap();
        let light_row = egui::Rect::from_min_max(egui::pos2(audio_row.min.x, audio_row.max.y), egui::pos2(audio_row.min.x + LAYER_COLUMN, row(first).min.y));
        let eye = switch_columns(light_row)[0].center();
        let press = |pressed| egui::Event::PointerButton { pos: eye, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame(vec![egui::Event::PointerMoved(eye)]);
        frame(vec![press(true)]);
        let out = frame(vec![press(false)]);
        assert_eq!(out.toggle_light, Some((light, crate::panels::LayerIcon::Eye)));
        assert_eq!(out.select_light, None, "a switch does not also select the light");

        let lock = switch_columns(light_row)[1].center();
        let press = |pressed| egui::Event::PointerButton { pos: lock, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame(vec![egui::Event::PointerMoved(lock)]);
        frame(vec![press(true)]);
        let out = frame(vec![press(false)]);
        assert_eq!(out.toggle_light, Some((light, crate::panels::LayerIcon::Lock)));
    }

    /// The selected layer's row is marked across the frames too, with its
    /// colour along the bottom — not only on its name cell.
    #[test]
    fn the_selected_layers_whole_row_is_marked() {
        let mut scene = Scene::empty();
        for name in ["L1", "L2", "L3"] {
            scene.add_layer(name, LayerKind::Normal);
        }
        let ids: Vec<LayerId> = scene.layers().iter().map(|l| l.id).collect();
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut st = state();
        st.active_layer = Some(ids[1]);
        let screen = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 600.0),
            )),
            ..Default::default()
        };
        let out = ctx.run_ui(screen, |ui| {
            let _ = timeline_panel(ui, &scene, &st);
        });
        let (row, grid_left, _) = ctx
            .data(|d| d.get_temp::<(egui::Rect, f32, f32)>(egui::Id::new((ROW_GEOMETRY, ids[1]))))
            .expect("row drawn");
        let [r, g, b, _] = scene
            .layers()
            .get(ids[1])
            .unwrap()
            .color
            .to_rgba8()
            .to_u8_array();
        let colour = Color32::from_rgb(r, g, b);
        let underline = out.shapes.iter().any(|c| match &c.shape {
            egui::Shape::Rect(s) => {
                s.fill == colour
                    && (s.rect.min.x - grid_left).abs() < 0.5
                    && (s.rect.max.y - row.max.y).abs() < 0.5
                    && s.rect.height() <= 2.5
                    && s.rect.width() > 100.0
            }
            _ => false,
        });
        assert!(
            underline,
            "the layer's colour runs along the bottom of its frames"
        );
    }

    /// **Parenting by dragging a node, downwards as well as up.** The drop
    /// was read while the dragged row was drawn, when only the rows above it
    /// had placed their nodes: a head dragged down onto the body below it
    /// found nothing there and was detached instead of linked.
    #[test]
    fn a_node_dragged_onto_a_layer_below_it_links_them() {
        let mut scene = Scene::empty();
        let body = scene.add_layer("body", LayerKind::Normal);
        let head = scene.add_layer("head", LayerKind::Normal);
        let rows: Vec<LayerId> = scene.layers().iter().map(|l| l.id).collect();
        assert_eq!(rows, [head, body], "the fixture puts the head above the body");

        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut st = state();
        st.parenting_view = true;
        let mut time = 1.0;
        let mut frame = |events: Vec<egui::Event>| -> TimelineResponse {
            time += 0.05;
            let mut response = TimelineResponse::default();
            let _ = ctx.run_ui(
                egui::RawInput {
                    events,
                    time: Some(time),
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 600.0))),
                    ..Default::default()
                },
                |ui| response = timeline_panel(ui, &scene, &st),
            );
            response
        };
        frame(vec![]);
        let nodes = parenting::nodes(&ctx);
        let node = |id: LayerId| nodes.iter().find(|(l, _)| *l == id).map(|(_, p)| *p).expect("a node");
        let mut drag = |from: egui::Pos2, to: egui::Pos2| -> Option<(LayerId, Option<LayerId>)> {
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            let mut linked = None;
            frame(vec![egui::Event::PointerMoved(from)]);
            frame(vec![button(from, true)]);
            for step in 1..=6 {
                let at = from + (to - from) * (step as f32 / 6.0);
                linked = linked.or(frame(vec![egui::Event::PointerMoved(at)]).set_follows);
            }
            linked = linked.or(frame(vec![button(to, false)]).set_follows);
            linked.or(frame(vec![]).set_follows)
        };

        assert_eq!(drag(node(head), node(body)), Some((head, Some(body))), "down: the head follows the body");
        assert_eq!(drag(node(body), node(head)), Some((body, Some(head))), "up still links");
    }

    /// **Layers dragged into a folder, and the folder closed over them** (user
    /// 2026-12-24: "I am not able to put layers inside any folder by dragging,
    /// then collapsing the folder"), in the plain view, the parenting view (by
    /// the name and by the node) and the Layers panel. The parenting view drew
    /// a folder with no triangle and nothing set in, and a node dropped on a
    /// folder linked to it.
    #[test]
    fn layers_go_into_a_folder_by_dragging_and_the_folder_closes() {
        #[derive(Clone, Copy, PartialEq, Debug)]
        enum View {
            Plain,
            Parenting,
            Node,
            LayersPanel,
        }
        for view in [View::Plain, View::Parenting, View::Node, View::LayersPanel] {
            let mut scene = Scene::empty();
            let arm = scene.add_layer("arm", LayerKind::Normal);
            let leg = scene.add_layer("leg", LayerKind::Normal);
            let head = scene.add_layer("head", LayerKind::Normal);
            let folder = scene.add_layer("Raju", LayerKind::Folder);
            scene.set_follows(arm, Some(head), 0);
            let mut selection = crate::Selection::default();
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx);
            let mut st = state();
            st.parenting_view = matches!(view, View::Parenting | View::Node);
            let mut time = 1.0;
            // One frame, applied as the app applies it; and where the text is.
            let mut frame = |scene: &mut Scene, selection: &mut crate::Selection, events: Vec<egui::Event>| -> Vec<(String, egui::Rect)> {
                time += 0.4;
                let input = egui::RawInput {
                    events,
                    time: Some(time),
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 600.0))),
                    ..Default::default()
                };
                let mut response = TimelineResponse::default();
                let out = ctx.run_ui(input, |ui| {
                    if view == View::LayersPanel {
                        crate::panels::layers_panel(ui, scene, selection, 0);
                    } else {
                        response = timeline_panel(ui, scene, &st);
                    }
                });
                if let Some((layer, at, parent)) = response.move_layer {
                    scene.move_layers_to(&selection.layers_dragged_with(layer), at, parent);
                }
                if let Some((layer, parent)) = response.set_follows {
                    scene.set_follows(layer, parent, 0);
                }
                if let Some(id) = response.toggle_collapsed {
                    scene.update_layer(id, |l| l.collapsed = !l.collapsed);
                }
                fn texts(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
                    match shape {
                        egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                        egui::Shape::Path(p) if p.closed && p.points.len() == 3 => out.push(("triangle".into(), egui::Rect::from_points(&p.points))),
                        egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
                        _ => {}
                    }
                }
                let mut found = Vec::new();
                out.shapes.iter().for_each(|s| texts(&s.shape, &mut found));
                found
            };
            let row = |texts: &[(String, egui::Rect)], name: &str| {
                texts.iter().find(|(t, _)| t.trim_start_matches("F ") == name).map(|(_, r)| *r)
            };
            let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            let mut drag = |scene: &mut Scene, selection: &mut crate::Selection, name: &str| {
                frame(scene, selection, vec![]);
                let texts = frame(scene, selection, vec![]);
                let mut from = row(&texts, name).unwrap_or_else(|| panic!("{view:?}: {name} is a row")).center();
                if view == View::Node {
                    let id = scene.layers().iter().find(|l| l.name == name).unwrap().id;
                    from = parenting::nodes(&ctx).iter().find(|(l, _)| *l == id).expect("a node").1;
                }
                let to = row(&texts, "Raju").expect("the folder's row").center();
                frame(scene, selection, vec![egui::Event::PointerMoved(from)]);
                frame(scene, selection, vec![button(from, true)]);
                for step in 1..=6 {
                    frame(scene, selection, vec![egui::Event::PointerMoved(from + (to - from) * (step as f32 / 6.0))]);
                }
                frame(scene, selection, vec![button(to, false)]);
                frame(scene, selection, vec![])
            };
            let parent = |scene: &Scene, id| scene.layers().get(id).unwrap().parent;

            // One by itself; then two selected, dragged by either.
            drag(&mut scene, &mut selection, "arm");
            assert_eq!(parent(&scene, arm), Some(folder), "{view:?}: arm is in the folder");
            assert_eq!(scene.layers().get(arm).unwrap().follows, Some(head), "{view:?}: and still follows the head");
            selection.select_layers(&scene, &[head, leg], 0);
            drag(&mut scene, &mut selection, "leg");
            assert_eq!([head, leg].map(|l| parent(&scene, l)), [Some(folder); 2], "{view:?}: every selected layer");
            let order: Vec<LayerId> = scene.layers().iter().map(|l| l.id).collect();
            assert_eq!(order, [folder, head, leg, arm], "{view:?}: together, in their order, under the folder");

            // Set in, and closed and opened by the triangle left of the name.
            let texts = frame(&mut scene, &mut selection, vec![]);
            let name = row(&texts, "Raju").unwrap();
            if view != View::LayersPanel {
                assert!(row(&texts, "leg").unwrap().left() > name.left(), "{view:?}: what is in the folder is set in");
            }
            let triangle = texts
                .iter()
                .find(|(t, r)| t == "triangle" && r.right() <= name.left() + 1.0 && name.y_range().contains(r.center().y))
                .unwrap_or_else(|| panic!("{view:?}: the folder's triangle"))
                .1
                .center();
            for closed in [true, false] {
                frame(&mut scene, &mut selection, vec![egui::Event::PointerMoved(triangle)]);
                frame(&mut scene, &mut selection, vec![button(triangle, true)]);
                frame(&mut scene, &mut selection, vec![button(triangle, false)]);
                let texts = frame(&mut scene, &mut selection, vec![]);
                assert_eq!(scene.layers().get(folder).unwrap().collapsed, closed, "{view:?}: the triangle");
                for name in ["arm", "leg", "head"] {
                    assert_eq!(row(&texts, name).is_none(), closed, "{view:?}: {name} hidden with the folder closed");
                }
                assert!(row(&texts, "Raju").is_some());
            }
        }
    }

    /// **Renaming a layer**: double-click its name, type, Enter. Esc leaves it.
    #[test]
    fn a_layer_is_renamed_by_double_clicking_its_name() {
        let mut scene = Scene::empty();
        scene.add_layer("arm", LayerKind::Normal);
        let id = scene.layers().iter().next().unwrap().id;
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let st = state();
        let mut time = 1.0;
        let mut frame = |events: Vec<egui::Event>| -> TimelineResponse {
            time += 0.05;
            let mut response = TimelineResponse::default();
            let _ = ctx.run_ui(
                egui::RawInput {
                    events,
                    time: Some(time),
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 600.0))),
                    ..Default::default()
                },
                |ui| response = timeline_panel(ui, &scene, &st),
            );
            response
        };
        let names_bg = names_bg();
        let out = ctx.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 600.0))), ..Default::default() },
            |ui| {
                let _ = timeline_panel(ui, &scene, &st);
            },
        );
        let row = out
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Rect(r) if r.fill == names_bg && (r.rect.width() - LAYER_COLUMN).abs() < 0.5 => Some(r.rect),
                _ => None,
            })
            .expect("the layer's row");
        let at = egui::pos2(row.min.x + 40.0, row.center().y);
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let key = |key, pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
        frame(vec![egui::Event::PointerMoved(at)]);
        for _ in 0..2 {
            frame(vec![button(true)]);
            frame(vec![button(false)]);
        }
        frame(vec![]);
        frame(vec![egui::Event::Text("Left".into())]);
        let out = frame(vec![key(egui::Key::Enter, true), key(egui::Key::Enter, false)]);
        assert_eq!(out.rename_layer, Some((id, "armLeft".to_string())));

        // Esc: nothing renamed.
        for _ in 0..2 {
            frame(vec![button(true)]);
            frame(vec![button(false)]);
        }
        frame(vec![]);
        frame(vec![egui::Event::Text("X".into())]);
        let out = frame(vec![key(egui::Key::Escape, true), key(egui::Key::Escape, false)]);
        assert_eq!(out.rename_layer, None);
    }

    /// **Renaming a layer with the parenting view on**, where the graph's
    /// nodes sit beside the names: the name was only painted there, so a
    /// double-click on it fell through to the row and never opened the field.
    #[test]
    fn a_layer_is_renamed_in_the_parenting_view() {
        let mut scene = Scene::empty();
        scene.add_layer("arm", LayerKind::Normal);
        let id = scene.layers().iter().next().unwrap().id;
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut st = state();
        st.parenting_view = true;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 600.0));
        let mut time = 1.0;
        let mut frame = |events: Vec<egui::Event>| -> (TimelineResponse, egui::FullOutput) {
            time += 0.05;
            let mut response = TimelineResponse::default();
            let out = ctx.run_ui(
                egui::RawInput { events, time: Some(time), screen_rect: Some(screen), ..Default::default() },
                |ui| response = timeline_panel(ui, &scene, &st),
            );
            (response, out)
        };
        let (_, out) = frame(vec![]);
        let at = out
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == "arm" => Some(t.visual_bounding_rect().center()),
                _ => None,
            })
            .expect("the layer's name, painted after its node");
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let key = |key, pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
        frame(vec![egui::Event::PointerMoved(at)]);
        let (first, _) = frame(vec![button(true)]);
        let (released, _) = frame(vec![button(false)]);
        assert!(
            first.select_layer == Some(id) || released.select_layer == Some(id),
            "a click on the name still selects the layer"
        );
        frame(vec![button(true)]);
        frame(vec![button(false)]);
        frame(vec![]);
        frame(vec![egui::Event::Text("Left".into())]);
        let (out, _) = frame(vec![key(egui::Key::Enter, true), key(egui::Key::Enter, false)]);
        assert_eq!(out.rename_layer, Some((id, "armLeft".to_string())));
    }

    #[test]
    fn shift_click_sweeps_a_range_and_ctrl_click_toggles_one() {
        let mut scene = Scene::empty();
        for name in ["L1", "L2", "L3", "L4", "L5", "L6"] {
            scene.add_layer(name, LayerKind::Normal);
        }
        let ids: Vec<LayerId> = scene.layers().iter().map(|l| l.id).collect();
        assert_eq!(ids.len(), 6);

        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut st = state();

        let screen = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 600.0),
            )),
            ..Default::default()
        };

        // A plain render finds each row's own name-column rect, top to
        // bottom — the same fill and width `a_layer_rows_name...` keys on.
        // Row order here matches `ids`' order: both come from the same
        // front-to-back `scene.layers()` iteration.
        let names_bg = names_bg();
        let out = ctx.run_ui(screen(), |ui| {
            let _ = timeline_panel(ui, &scene, &st);
        });
        let mut rows: Vec<egui::Rect> = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Rect(r)
                    if r.fill == names_bg && (r.rect.width() - LAYER_COLUMN).abs() < 0.5 =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .collect();
        rows.sort_by(|a, b| a.min.y.partial_cmp(&b.min.y).unwrap());
        rows.dedup_by(|a, b| (a.min.y - b.min.y).abs() < 0.5);
        // Animate Dark: the ruler's heading cell is the panel's colour too.
        if Palette::ruler_bg() == names_bg && !rows.is_empty() {
            rows.remove(0);
        }
        assert_eq!(rows.len(), 6, "expected one row per layer");
        let click_pos = |row: egui::Rect| egui::pos2(row.min.x + 60.0, row.center().y);

        let click =
            |pos: egui::Pos2, modifiers: egui::Modifiers, st: &TimelineState| -> TimelineResponse {
                let _ = ctx.run_ui(
                    egui::RawInput {
                        events: vec![egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers,
                        }],
                        modifiers,
                        ..screen()
                    },
                    |ui| {
                        let _ = timeline_panel(ui, &scene, st);
                    },
                );
                let mut response = TimelineResponse::default();
                let _ = ctx.run_ui(
                    egui::RawInput {
                        events: vec![egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers,
                        }],
                        modifiers,
                        ..screen()
                    },
                    |ui| {
                        response = timeline_panel(ui, &scene, st);
                    },
                );
                response
            };

        // A plain click on row 2 becomes the anchor.
        let r = click(click_pos(rows[1]), egui::Modifiers::NONE, &st);
        assert_eq!(r.select_layer, Some(ids[1]));
        st.active_layer = Some(ids[1]);
        st.selected_layers = vec![ids[1]];
        st.range_anchor = Some(ids[1]);

        // Shift+click on row 6 sweeps rows 2 through 6 — five layers.
        let r = click(click_pos(rows[5]), egui::Modifiers::SHIFT, &st);
        let mut swept = r.select_layers.expect("a shift-click range");
        swept.sort();
        let mut expected: Vec<LayerId> = ids[1..=5].to_vec();
        expected.sort();
        assert_eq!(swept.len(), 5, "row 2 through row 6 is five layers");
        assert_eq!(swept, expected);
        assert_eq!(
            r.set_range_anchor, None,
            "a shift-click leaves the anchor where it was"
        );

        // Back to just row 2 selected; Ctrl+click row 4 toggles it in.
        st.selected_layers = vec![ids[1]];
        let ctrl = egui::Modifiers {
            ctrl: true,
            ..Default::default()
        };
        let r = click(click_pos(rows[3]), ctrl, &st);
        let mut toggled_in = r.select_layers.expect("a ctrl-click toggle");
        toggled_in.sort();
        let mut expected_in = vec![ids[1], ids[3]];
        expected_in.sort();
        assert_eq!(toggled_in, expected_in);
        assert_eq!(
            r.set_range_anchor,
            Some(ids[3]),
            "ctrl-click moves the anchor to the layer it toggled"
        );

        // Ctrl+click row 4 again removes it — a plain toggle, not a range.
        st.selected_layers = expected_in;
        let r = click(click_pos(rows[3]), ctrl, &st);
        assert_eq!(r.select_layers, Some(vec![ids[1]]));
    }

    /// **The frame grid's canvas follows the theme.** `draw_frame_cell` used
    /// to paint an "empty" cell — no layer reaching this frame — in a colour
    /// fixed to Dark's own tone, so the timeline stayed a dark block in Light
    /// and Contrast while every panel around it followed the theme. It now
    /// reads as [`Palette::panel`], the same background the rest of the dock
    /// sits on, so this renders the timeline under each of the three themes
    /// and checks that the plain grid cell painted past the name column is
    /// exactly the current theme's panel colour — and that Light's is
    /// markedly lighter than Dark's, not merely a different dark tone.
    #[test]
    fn the_frame_grid_canvas_tracks_the_panel_role() {
        use crate::theme::{self, Theme};
        let _theme = crate::theme::lock_theme_for_test();

        fn luminance(c: Color32) -> f32 {
            0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32
        }

        let was = theme::theme();
        let mut luminances = std::collections::HashMap::new();
        for t in [Theme::Dark, Theme::Light, Theme::Contrast] {
            theme::set_theme(t);
            let ctx = egui::Context::default();
            theme::apply(&ctx);

            // One short layer: past its own frame it draws nothing, which is
            // exactly the "empty" cell whose colour this test is about.
            let mut scene = Scene::empty();
            scene.add_layer("Only", LayerKind::Normal);
            let mut input = egui::RawInput::default();
            input.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 300.0),
            ));
            let s = state();
            let output = ctx.run_ui(input, |ui| {
                let _ = timeline_panel(ui, &scene, &s);
            });

            let panel = Palette::panel();
            // Past the name column, wider than the 1 px grid rules, and
            // clipped to the frame grid's own region — not just anywhere past
            // x=260, which the transport row's separators and slider handles
            // also satisfy — so this can only be a cell's own background fill.
            let canvas = output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Rect(r)
                        if r.rect.min.x > LAYER_COLUMN + 50.0
                            && r.rect.width() > 1.0
                            && clipped.clip_rect.min.x >= LAYER_COLUMN - 1.0 =>
                    {
                        Some(r.fill)
                    }
                    _ => None,
                });
            let canvas = canvas.unwrap_or_else(|| {
                panic!("{t:?}: no frame-grid cell painted past the name column")
            });
            // Animate Dark (user 2026-12-18: "exactly the same as animate dark
            // theme"): its empty cells are its own two greys; every other
            // theme's read as the panel behind them.
            if t == Theme::Dark {
                assert!(
                    canvas == Palette::cell_empty() || canvas == Palette::cell_empty_fifth(),
                    "{t:?}: an empty frame cell should be Animate's own empty grey"
                );
            } else {
                assert_eq!(
                    canvas, panel,
                    "{t:?}: an empty frame cell should read as the panel behind it, \
                     not a colour fixed to one theme"
                );
            }
            luminances.insert(t, luminance(canvas));
        }
        theme::set_theme(was);

        assert!(
            luminances[&Theme::Light] > luminances[&Theme::Dark] + 100.0,
            "the light theme's timeline canvas is not light: {} against {}",
            luminances[&Theme::Light],
            luminances[&Theme::Dark]
        );
    }

    /// The room the Timeline's header line reserves for the layer tools
    /// ([`LAYER_TOOLS_INLINE_WIDTH`]) holds the whole row at the theme's own
    /// sizes — so drawn there, nothing (the Reset button last of all) is
    /// clipped off its end.
    #[test]
    fn the_layer_tools_fit_the_header_slot_they_ask_for() {
        let scene = scene_with_frames();
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut width = 0.0;
        let _ = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(4000.0, 200.0),
                )),
                ..Default::default()
            },
            |ui| {
                // In a header slot a thousand points wide: what does not fit
                // goes under More rather than past the slot's end.
                let mut out = TimelineResponse::default();
                let slot = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 30.0));
                let mut tools = ui.new_child(egui::UiBuilder::new().max_rect(slot).layout(egui::Layout::left_to_right(egui::Align::Center)));
                layer_tools(&mut tools, &scene, &state(), &mut out, true);
                width = tools.min_rect().width();
                assert!(tools.min_rect().height() <= 30.0, "one line, nothing wrapped onto a hidden second: {:?}", tools.min_rect());
            },
        );
        assert!(
            width > LAYER_TOOLS_INLINE_WIDTH,
            "the layer tools drew nothing measurable ({width})"
        );
        // On the header line beside the Timeline tab, with a laptop's side
        // columns open, there are about a thousand points; narrower, it scrolls.
        assert!(width <= 1000.0, "the header-line layer tools are {width:.0} points wide");
    }

    /// Defects brief item 3b: the New Layer / New Folder / Delete strip is
    /// reserved *before* the frame grid's scroll area lays out (see
    /// [`timeline_panel`]'s own `egui::Panel::bottom` call), so the grid
    /// never has room to draw a row into where that strip sits — measured by
    /// checking that no drawn layer-name row reaches past the panel height
    /// [`LAYER_TOOLS_HEIGHT`] leaves for it, in a viewport short enough that
    /// this would fail immediately if the reservation were missing or
    /// ordered the other way round.
    #[test]
    fn the_footer_never_overlaps_the_layer_list() {
        let _theme = crate::theme::lock_theme_for_test();
        let mut scene = Scene::empty();
        for i in 0..10 {
            scene.add_layer(format!("Layer {i}"), LayerKind::Normal);
        }

        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let screen_height = 220.0;
        let mut input = egui::RawInput::default();
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1000.0, screen_height),
        ));
        let s = state();
        let output = ctx.run_ui(input, |ui| {
            let _ = timeline_panel(ui, &scene, &s);
        });

        // The *visible* extent, not the shape's own unclipped geometry —
        // egui clips a shape at render time via `ClippedShape::clip_rect`
        // rather than truncating the geometry itself, so a row's rect can
        // legitimately extend past its scroll area's edge without a single
        // one of its pixels actually landing there.
        //
        // `names_bg()` is [`Palette::panel`], which the footer strip's own
        // background also paints — filtered out by width, since only a name
        // row is exactly [`LAYER_COLUMN`] wide.
        let names_bg = names_bg();
        let mut lowest_row_bottom = 0.0f32;
        for clipped in &output.shapes {
            if let egui::Shape::Rect(r) = &clipped.shape
                && r.fill == names_bg
                && (r.rect.width() - LAYER_COLUMN).abs() < 0.5
            {
                let visible = r.rect.intersect(clipped.clip_rect);
                lowest_row_bottom = lowest_row_bottom.max(visible.max.y);
            }
        }

        assert!(lowest_row_bottom > 0.0, "no layer row drew at all");
        let footer_top = screen_height - LAYER_TOOLS_HEIGHT;
        assert!(
            lowest_row_bottom <= footer_top + 1.0,
            "a layer row's bottom edge reached y={lowest_row_bottom}, past the \
             y={footer_top} the footer needs — the list overlaps the footer"
        );
    }

    /// **What a drop means**, including the case that used to destroy work: a
    /// click on a node registers as a tiny drag that ends where it began, and
    /// reading that as "detach" cut the link the node was drawn to show.
    #[test]
    fn dropping_a_node_back_on_itself_changes_nothing() {
        let mut scene = Scene::default();
        let spine = scene.add_layer("Spine", LayerKind::Normal);
        let arm = scene.add_layer("Arm", LayerKind::Normal);
        let hand = scene.add_layer("Hand", LayerKind::Normal);
        scene.update_layer(arm, |l| l.follows = Some(spine));
        scene.update_layer(hand, |l| l.follows = Some(arm));
        let layers = scene.layers();

        assert_eq!(
            parenting::drop_decision(layers, arm, Some(arm)),
            None,
            "a click that went nowhere must not unlink anything"
        );
        assert_eq!(
            parenting::drop_decision(layers, hand, Some(spine)),
            Some(Some(spine)),
            "a legal parent is taken"
        );
        assert_eq!(
            parenting::drop_decision(layers, arm, None),
            Some(None),
            "open column detaches"
        );
        // Spine already follows nothing, but arm follows it: parenting the
        // spine to the hand would close a loop, so the drop detaches instead
        // of building something undrawable.
        assert_eq!(
            parenting::drop_decision(layers, spine, Some(hand)),
            Some(None),
            "a cycle is refused"
        );
    }

    /// **A right-click on the stage must open its menu.**
    ///
    /// The stage's own widget senses click *and* drag, because the tools need
    /// the drag; this pins down that the two can coexist, which is the thing
    /// that was in doubt when the menu did not appear.
    #[test]
    fn a_secondary_click_opens_the_context_menu_on_a_draggable_widget() {
        let ctx = egui::Context::default();

        let area = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 300.0));
        let at = egui::pos2(200.0, 150.0);
        let mods = egui::Modifiers::default();

        let mut opened = false;
        let mut drive = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(400.0, 300.0),
                )),
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                let response =
                    ui.interact(area, ui.id().with("probe"), egui::Sense::click_and_drag());
                response.context_menu(|ui| {
                    let _ = ui.button("Cut");
                });
                if response.context_menu_opened() {
                    opened = true;
                }
            });
        };

        drive(vec![egui::Event::PointerMoved(at)]);
        drive(vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed: true,
            modifiers: mods,
        }]);
        drive(vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed: false,
            modifiers: mods,
        }]);
        drive(vec![]);

        assert!(
            opened,
            "a secondary click on a click-and-drag widget should open its menu"
        );
    }

    /// P1's paging rule, as a pure decision: it fires only when the frame
    /// just moved (or playback is running), never mid-drag, and only when
    /// the playhead has actually left the visible band.
    #[test]
    fn playhead_follow_target_pages_only_when_the_frame_moved_and_is_out_of_view() {
        let pinned_left = 0.0;
        let clip_right = 1000.0;
        let cell_width = 10.0;

        // Off-screen to the right, but the frame did not just change and
        // playback is not running: a manual scroll is left alone.
        assert_eq!(
            playhead_follow_target(
                false,
                false,
                false,
                2000.0,
                pinned_left,
                clip_right,
                cell_width
            ),
            None
        );

        // The frame changed, and the playhead sits well past the right edge:
        // page to it.
        let target = playhead_follow_target(
            true,
            false,
            false,
            2000.0,
            pinned_left,
            clip_right,
            cell_width,
        );
        assert_eq!(target, Some(2000.0 - LAYER_COLUMN));

        // Playback running has the same effect as a frame change.
        assert!(
            playhead_follow_target(
                false,
                true,
                false,
                2000.0,
                pinned_left,
                clip_right,
                cell_width
            )
            .is_some()
        );

        // Already inside the visible band: nothing to do.
        let visible_x = pinned_left + LAYER_COLUMN + 20.0;
        assert_eq!(
            playhead_follow_target(
                true,
                false,
                false,
                visible_x,
                pinned_left,
                clip_right,
                cell_width
            ),
            None
        );

        // Dragging the grid or ruler always wins, even off-screen.
        assert_eq!(
            playhead_follow_target(
                true,
                true,
                true,
                2000.0,
                pinned_left,
                clip_right,
                cell_width
            ),
            None
        );
    }

    /// **M1**: the ruler's context menu names the frame that was under the
    /// pointer when it opened, and keeps naming it even as the pointer then
    /// travels toward the popup — it must not re-read the live pointer and
    /// re-pick a frame under wherever the popup itself now sits.
    #[test]
    fn ruler_context_menu_frame_stays_fixed_as_the_pointer_moves_toward_it() {
        let ctx = egui::Context::default();
        let scene = Scene::default();
        let st = state();
        let columns = 200u32;
        let cell_width = st.frame_width;

        // Frame index 3 (shown as "Frame 4"), inside the ruler's own strip.
        let open_at = egui::pos2(LAYER_COLUMN + 3.0 * cell_width + 1.0, 8.0);
        // Far along the ruler — where the pointer travels once the menu is
        // open, well past the popup that opened at `open_at`.
        let later_at = egui::pos2(LAYER_COLUMN + 30.0 * cell_width + 1.0, 8.0);
        let mods = egui::Modifiers::default();

        let mut texts: Vec<String> = Vec::new();
        let mut drive = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(2000.0, 600.0),
                )),
                ..Default::default()
            };
            let out = ctx.run_ui(input, |ui| {
                let mut response = TimelineResponse::default();
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(LAYER_COLUMN + columns as f32 * st.frame_width, RULER_HEIGHT),
                    Sense::hover(),
                );
                ruler(
                    ui,
                    rect,
                    &scene,
                    columns,
                    LoopRegion::default(),
                    &st,
                    &mut response,
                );
            });
            texts = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::epaint::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect();
        };

        drive(vec![egui::Event::PointerMoved(open_at)]);
        drive(vec![egui::Event::PointerButton {
            pos: open_at,
            button: egui::PointerButton::Secondary,
            pressed: true,
            modifiers: mods,
        }]);
        drive(vec![egui::Event::PointerButton {
            pos: open_at,
            button: egui::PointerButton::Secondary,
            pressed: false,
            modifiers: mods,
        }]);
        drive(vec![]);
        // The pointer now moves away, toward the popup — across a couple of
        // frames, as it would while actually travelling there.
        drive(vec![egui::Event::PointerMoved(later_at)]);
        drive(vec![]);

        assert!(
            texts.iter().any(|t| t == "Frame 4"),
            "the menu must still name the frame it opened on: {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t == "Frame 31"),
            "the menu must not have re-picked the frame under the pointer's \
             later position: {texts:?}"
        );
    }

    /// **Lock All does not move the playhead** (user 2026-11-21: "when I lock
    /// all the layers from the top, the current frame moves to previous
    /// frames each time I click the lock"). With the grid scrolled sideways
    /// the frames run under the pinned headings; a click on a heading flips
    /// its switch on every layer and scrubs nowhere.
    #[test]
    fn clicking_lock_all_on_a_scrolled_timeline_does_not_scrub() {
        let ctx = egui::Context::default();
        let mut scene = Scene::default();
        scene.add_layer("A", buzz_scene::LayerKind::Normal);
        let st = state();
        let columns = 400u32;
        // Scrolled 600 points to the right: the ruler starts off screen.
        let rect = egui::Rect::from_min_size(
            egui::pos2(-600.0, 0.0),
            egui::vec2(LAYER_COLUMN + columns as f32 * st.frame_width, RULER_HEIGHT),
        );
        let name_row = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(LAYER_COLUMN, RULER_HEIGHT));
        let lock = switch_columns(name_row)[1].center();
        let mut got = TimelineResponse::default();
        let mut drive = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1200.0, 600.0))),
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                let mut response = TimelineResponse::default();
                ruler(ui, rect, &scene, columns, LoopRegion::default(), &st, &mut response);
                if response.toggle_all.is_some() || response.scrub_to.is_some() {
                    got = response;
                }
            });
        };
        let mods = egui::Modifiers::default();
        drive(vec![egui::Event::PointerMoved(lock)]);
        drive(vec![egui::Event::PointerButton { pos: lock, button: egui::PointerButton::Primary, pressed: true, modifiers: mods }]);
        drive(vec![egui::Event::PointerButton { pos: lock, button: egui::PointerButton::Primary, pressed: false, modifiers: mods }]);
        assert_eq!(got.toggle_all, Some(crate::panels::LayerIcon::Lock), "the heading still locks every layer");
        assert_eq!(got.scrub_to, None, "and the playhead stays where it was");
    }

    /// The layer column has three things it can be, and each has to draw for
    /// a real document — including a layer pushed behind the camera, which is
    /// the value the depth scale has to clamp rather than divide by.
    #[test]
    fn every_layer_column_view_draws() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);

        let mut scene = Scene::default();
        let spine = scene.add_layer("Spine", LayerKind::Normal);
        let arm = scene.add_layer("Arm", LayerKind::Normal);
        scene.update_layer(arm, |l| l.follows = Some(spine));
        scene.update_layer(arm, |l| l.depth = 400.0);
        scene.update_layer(spine, |l| l.depth = -9_000.0);

        for (parenting, depth) in [(false, false), (true, false), (false, true)] {
            let _ = ctx.run_ui(Default::default(), |ui| {
                let mut st = state();
                st.parenting_view = parenting;
                st.depth_view = depth;
                let _ = timeline_panel(ui, &scene, &st);
            });
        }
    }

    /// **The layer column claims no space of its own.**
    ///
    /// Every row is one `allocate_exact_size` and then paint; anything in the
    /// name column that *allocates* adds its own height to the row. The depth
    /// cell used `Ui::put`, which builds a child `Ui` and advances the parent
    /// cursor past it — so every layer grew by the height of its depth box and
    /// the rows drifted apart down the timeline.
    #[test]
    fn the_layer_column_claims_no_space_of_its_own() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);

        let mut scene = Scene::default();
        let spine = scene.add_layer("Spine", LayerKind::Normal);
        let arm = scene.add_layer("Arm", LayerKind::Normal);
        scene.update_layer(arm, |l| l.follows = Some(spine));
        scene.update_layer(arm, |l| l.depth = 120.0);
        let layer = scene.layers().get(arm).expect("the layer").clone();

        for depth_view in [true, false] {
            let mut moved = egui::Vec2::ZERO;
            let _ = ctx.run_ui(Default::default(), |ui| {
                let row =
                    egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(LAYER_COLUMN, 20.0));
                let painter = ui.painter().clone();
                let mut out = TimelineResponse::default();
                let mut st = state();
                st.depth_view = depth_view;
                st.parenting_view = !depth_view;

                let before = ui.cursor().min;
                if depth_view {
                    depth_cell(ui, &scene, &layer, row, &painter, &st, &mut out);
                } else {
                    parenting_node(ui, &scene, &layer, row, 0.0, &painter, &mut out);
                }
                moved = ui.cursor().min - before;
            });
            assert_eq!(
                moved,
                egui::Vec2::ZERO,
                "depth_view={depth_view}: the column moved the cursor by {moved:?},                  which is a gap under every layer"
            );
        }
    }

    /// A file edited by hand can hold a follow cycle. The timeline must draw
    /// something and move on rather than spin, which is why `generation` is
    /// bounded by the layer count.
    #[test]
    fn a_follow_cycle_does_not_hang_the_parenting_view() {
        let mut scene = Scene::default();
        let a = scene.add_layer("A", LayerKind::Normal);
        let b = scene.add_layer("B", LayerKind::Normal);
        // `can_follow` refuses this, so it is written straight in — the point
        // is what happens when a *document* already contains one.
        scene.update_layer(a, |l| l.follows = Some(b));
        scene.update_layer(b, |l| l.follows = Some(a));

        assert!(parenting::generation(&scene, a) <= scene.layers().len());
        assert!(parenting::generation(&scene, b) <= scene.layers().len());
    }

    /// The camera row appears only once the camera is switched on — which is
    /// exactly when Animate adds it.
    #[test]
    fn the_camera_row_appears_with_the_camera() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);

        let mut scene = Scene::default();
        assert!(!scene.camera().enabled, "the camera starts off");

        // Off: the panel draws the layers and nothing else.
        let _ = ctx.run_ui(Default::default(), |ui| {
            let _ = timeline_panel(ui, &scene, &state());
        });

        scene.camera_mut().enabled = true;
        let _ = ctx.run_ui(Default::default(), |ui| {
            let _ = timeline_panel(ui, &scene, &state());
        });
    }

    /// **The camera belongs to the film, not to each symbol.** On the main
    /// timeline the enabled camera shows its row; step into a symbol and the
    /// row is gone, because a symbol has no camera of its own.
    #[test]
    fn the_camera_row_is_hidden_inside_a_symbol() {
        let mut scene = Scene::default();
        scene.camera_mut().enabled = true;
        assert!(shows_camera_row(&scene), "the camera row shows at the root");

        let symbol = scene.add_symbol("S", buzz_scene::SymbolKind::Graphic, None);
        scene.enter_symbol(symbol);
        assert!(
            !shows_camera_row(&scene),
            "the camera row must not appear inside a symbol"
        );

        scene.exit_symbol();
        assert!(
            shows_camera_row(&scene),
            "and it returns on the main timeline"
        );
    }

    /// **A folder's span runs as far as its layers do**, through folders
    /// inside it; an empty folder has none.
    #[test]
    fn a_folder_spans_as_far_as_its_layers() {
        let mut scene = Scene::default();
        let outer = scene.add_layer("Outer", LayerKind::Folder);
        assert_eq!(folder_last_frame(&scene, outer), None, "nothing in it");
        let inner = scene.add_layer("Inner", LayerKind::Folder);
        let short = scene.add_layer("Short", LayerKind::Normal);
        let long = scene.add_layer("Long", LayerKind::Normal);
        scene.update_layer(short, |l| {
            l.frames.insert_frame(4);
        });
        scene.update_layer(long, |l| {
            l.frames.insert_frame(29);
        });
        scene.edit_open_layers(|stack| {
            let at = stack.index_of(outer).unwrap() + 1;
            stack.move_to(inner, at, Some(outer));
            let at = stack.index_of(outer).unwrap() + 1;
            stack.move_to(short, at, Some(outer));
            let at = stack.index_of(inner).unwrap() + 1;
            stack.move_to(long, at, Some(inner));
        });
        let length = |id| scene.layers().get(id).unwrap().length();
        assert_eq!(folder_last_frame(&scene, inner), Some(length(long) - 1));
        assert_eq!(folder_last_frame(&scene, outer), Some(length(long).max(length(short)) - 1));
    }

    /// **Disabling the camera takes its row away**, keys and all kept: on
    /// again, it is back as it was.
    #[test]
    fn the_camera_row_goes_when_the_camera_is_switched_off() {
        let mut scene = Scene::default();
        assert!(
            !shows_camera_row(&scene),
            "an empty, disabled camera has nothing to show"
        );

        scene
            .camera_mut()
            .set_key(buzz_scene::CameraKey::new(0, kurbo::Point::ZERO));
        scene.camera_mut().enabled = false;
        assert!(!shows_camera_row(&scene), "switched off, the camera layer is gone");
        assert!(!scene.camera().is_empty(), "with its keys kept");
        scene.camera_mut().enabled = true;
        assert!(shows_camera_row(&scene), "and back when switched on");
    }

    /// **F1's drop-zone decision, as a pure fn:** the outer quarters are
    /// always "beside it"; the middle half is "into it" only for a folder.
    #[test]
    fn drop_zone_picks_into_only_for_a_folder_in_the_middle_band() {
        assert_eq!(drop_zone(0.0, true), DropZone::Above);
        assert_eq!(drop_zone(0.24, false), DropZone::Above);
        assert_eq!(drop_zone(0.5, true), DropZone::Into);
        assert_eq!(
            drop_zone(0.5, false),
            DropZone::Below,
            "a plain layer has nothing to hold a drop, so the middle picks a side"
        );
        assert_eq!(drop_zone(0.4, false), DropZone::Above);
        assert_eq!(drop_zone(0.75, true), DropZone::Below);
        assert_eq!(drop_zone(1.0, false), DropZone::Below);
    }

    /// With the camera row selected the panel still draws every layer: the
    /// camera is another row, not a mode.
    #[test]
    fn the_camera_row_draws_selected() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);

        let mut scene = Scene::default();
        scene.camera_mut().enabled = true;
        scene.camera_mut().set_key(buzz_scene::CameraKey::new(
            0,
            buzz_geom::Point::new(0.0, 0.0),
        ));
        scene.camera_mut().set_key(buzz_scene::CameraKey::new(
            12,
            buzz_geom::Point::new(80.0, 0.0),
        ));

        let selected = TimelineState {
            camera_selected: true,
            selected_light: None,
            ..state()
        };
        let _ = ctx.run_ui(Default::default(), |ui| {
            let _ = timeline_panel(ui, &scene, &selected);
        });
    }

    /// Right-click a frame cell in `timeline_panel`; returns every text drawn
    /// once the popup is up.
    fn right_click_texts(scene: &Scene, st: &TimelineState, camera_row: bool) -> Vec<String> {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let screen = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 600.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run_ui(screen(), |ui| {
            let _ = timeline_panel(ui, scene, st);
        });
        let target = if camera_row {
            // The camera row is the first row under the ruler.
            let r: egui::Rect = ctx
                .data(|d| d.get_temp(egui::Id::new(CAMERA_ROW_RECT)))
                .expect("camera row drawn");
            egui::pos2(LAYER_COLUMN + 60.0, r.center().y)
        } else {
            let id = scene.layers().iter().next().unwrap().id;
            let (row, grid_left, cell) = ctx
                .data(|d| d.get_temp::<(egui::Rect, f32, f32)>(egui::Id::new((ROW_GEOMETRY, id))))
                .expect("row drawn");
            egui::pos2(grid_left + 3.5 * cell, row.center().y)
        };
        let mut texts = Vec::new();
        let mut step = |events: Vec<egui::Event>| {
            let mut input = screen();
            input.events = events;
            let out = ctx.run_ui(input, |ui| {
                let _ = timeline_panel(ui, scene, st);
            });
            texts = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::epaint::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect();
        };
        let mods = egui::Modifiers::default();
        step(vec![egui::Event::PointerMoved(target)]);
        for pressed in [true, false] {
            step(vec![egui::Event::PointerButton {
                pos: target,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: mods,
            }]);
        }
        step(vec![]);
        step(vec![]);
        texts
    }

    #[test]
    fn right_click_on_a_layer_frame_opens_the_frame_menu() {
        let mut scene = Scene::empty();
        scene.add_layer("One", LayerKind::Normal);
        let texts = right_click_texts(&scene, &state(), false);
        assert!(texts.iter().any(|t| t == "Insert Keyframe"), "{texts:?}");
        // Moods are set from the same menu (user 2026-12-11).
        assert!(texts.iter().any(|t| t == "Mood"), "{texts:?}");
    }

    #[test]
    fn right_click_on_a_camera_frame_opens_the_frame_menu() {
        let mut scene = Scene::empty();
        scene.add_layer("One", LayerKind::Normal);
        scene.camera_mut().enabled = true;
        let texts = right_click_texts(&scene, &state(), true);
        assert!(texts.iter().any(|t| t == "Insert Keyframe"), "{texts:?}");
    }

    /// A response starts with nothing selected, so drawing the panel cannot
    /// silently steal the selection from a layer.
    #[test]
    fn drawing_the_camera_row_selects_nothing() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut scene = Scene::default();
        scene.camera_mut().enabled = true;

        let mut response = TimelineResponse::default();
        let _ = ctx.run_ui(Default::default(), |ui| {
            response = timeline_panel(ui, &scene, &state());
        });
        assert!(!response.select_camera);
    }

    #[test]
    fn frame_actions_carry_animates_shortcut_labels() {
        assert_eq!(FrameAction::InsertFrame.shortcut_text(), "F5");
        assert_eq!(FrameAction::InsertKeyframe.shortcut_text(), "F6");
        assert_eq!(FrameAction::InsertBlankKeyframe.shortcut_text(), "F7");
        assert_eq!(FrameAction::RemoveFrame.shortcut_text(), "Shift+F5");
        assert_eq!(FrameAction::ClearKeyframe.shortcut_text(), "Shift+F6");
        for action in [
            FrameAction::InsertFrame,
            FrameAction::RemoveFrame,
            FrameAction::InsertKeyframe,
            FrameAction::InsertBlankKeyframe,
            FrameAction::ClearKeyframe,
        ] {
            assert!(!action.label().is_empty());
        }
    }

    /// Animate's three tween colours are how an animator tells the kinds apart
    /// without clicking anything, so each must reach the cell distinctly.
    #[test]
    fn each_tween_kind_tints_its_span_in_its_own_colour() {
        use buzz_scene::{Tween, TweenKind};

        let mut seen = Vec::new();
        for (tween, kind) in [
            (Tween::motion(), TweenKind::Motion),
            (Tween::classic(), TweenKind::Classic),
            (Tween::shape(), TweenKind::Shape),
        ] {
            let mut scene = Scene::default();
            let id = scene.layers().iter().next().unwrap().id;
            scene.update_layer(id, |l| {
                l.frames.insert_frame(19);
                l.frames.insert_keyframe(10);
                l.frames.set_tween(0, tween);
            });
            let layer = scene.layers().get(id).unwrap();

            let cell = tween_cell(layer, 5, layer.length()).expect("frame 5 is inside the tween");
            assert!(cell.complete, "{kind:?} runs to the keyframe at 10");
            assert!(!cell.arrow, "the arrowhead belongs at the end of the span");

            assert!(
                tween_cell(layer, 10, layer.length()).is_none(),
                "the span stops at the next keyframe"
            );
            let end = tween_cell(layer, 9, layer.length()).expect("frame 9 ends the tween");
            assert!(end.arrow, "{kind:?} needs an arrowhead on its last frame");

            seen.push(cell.tint);
        }

        seen.dedup();
        assert_eq!(seen.len(), 3, "the three tween colours must all differ");
    }

    /// A tween that cannot run is drawn differently from one that can — this is
    /// the first thing to look at when a new tween appears to do nothing.
    #[test]
    fn a_tween_with_nowhere_to_go_is_marked_incomplete() {
        let mut scene = Scene::default();
        let id = scene.layers().iter().next().unwrap().id;
        scene.update_layer(id, |l| {
            l.frames.insert_frame(9);
            l.frames.set_tween(0, buzz_scene::Tween::classic());
        });
        let layer = scene.layers().get(id).unwrap();

        let cell = tween_cell(layer, 5, layer.length()).expect("the tween is set");
        assert!(!cell.complete, "there is no keyframe after frame 0");
    }

    #[test]
    fn an_untweened_frame_has_no_tween_mark() {
        let scene = scene_with_frames();
        let layer = scene.layers().iter().next().unwrap();
        for frame in 0..24 {
            assert!(
                tween_cell(layer, frame, layer.length()).is_none(),
                "frame {frame} carries no tween"
            );
        }
    }

    #[test]
    fn the_panel_draws_without_panicking() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let scene = scene_with_frames();

        let _ = ctx.run_ui(Default::default(), |ui| {
            let _ = timeline_panel(ui, &scene, &state());
        });
    }

    #[test]
    fn an_empty_document_draws_a_usable_timeline() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let scene = Scene::default();

        let _ = ctx.run_ui(Default::default(), |ui| {
            let response = timeline_panel(ui, &scene, &state());
            assert!(response.action.is_none());
        });
    }

    /// A long timeline must not try to draw tens of thousands of columns.
    #[test]
    fn a_very_long_document_stays_bounded() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);

        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().unwrap().id;
        scene.update_layer(layer, |l| {
            l.frames.insert_frame(50_000);
        });

        let started = std::time::Instant::now();
        let _ = ctx.run_ui(Default::default(), |ui| {
            let _ = timeline_panel(ui, &scene, &state());
        });
        assert!(
            started.elapsed().as_millis() < 2_000,
            "drawing a 50k-frame timeline took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn frame_kinds_come_through_from_the_document() {
        let scene = scene_with_frames();
        let layer = scene.layers().iter().last().unwrap();

        assert_eq!(layer.frame_kind(0), FrameKind::Keyframe);
        assert_eq!(layer.frame_kind(4), FrameKind::Span);
        assert_eq!(layer.frame_kind(8), FrameKind::Keyframe);
        assert_eq!(layer.frame_kind(16), FrameKind::BlankKeyframe);
        assert_eq!(layer.frame_kind(23), FrameKind::SpanEnd);
        assert_eq!(layer.frame_kind(24), FrameKind::Empty);
    }

    #[test]
    fn the_document_length_is_the_longest_layer() {
        let scene = scene_with_frames();
        assert_eq!(scene.frame_count(), 24);
        assert!(
            (scene.duration_seconds() - 1.0).abs() < 0.001,
            "24 frames at 24 fps"
        );
    }
}

#[cfg(test)]
mod layer_switch_tests {
    use super::*;
    use crate::panels::LayerIcon;

    fn row() -> egui::Rect {
        egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(LAYER_COLUMN + 400.0, 20.0))
    }

    /// **A switch is clickable exactly where it is drawn.**
    ///
    /// The row is painted and hit-tested separately — there is no widget to
    /// keep the two in step — so the one thing that must hold is that the
    /// rectangle the eye is drawn in is the rectangle that toggles it. Off by
    /// a few points and the icon is decoration.
    #[test]
    fn every_switch_is_hit_where_it_is_drawn() {
        let row = row();
        for (column, icon) in switch_columns(row).iter().zip(LayerIcon::ALL) {
            assert_eq!(
                switch_at(row, column.center()),
                Some(icon),
                "{icon:?} is not clickable at its own centre"
            );
            // And the corners, because a hit test that only works in the middle
            // of a fifteen-point square is a fight.
            for corner in [
                column.min + egui::vec2(1.0, 1.0),
                column.max - egui::vec2(1.0, 1.0),
            ] {
                assert_eq!(
                    switch_at(row, corner),
                    Some(icon),
                    "{icon:?} misses a corner"
                );
            }
        }
    }

    /// The three columns sit inside the name column, in order, and do not
    /// overlap each other or run into the frame grid.
    #[test]
    fn the_switch_columns_fit_the_layer_name_column() {
        let row = row();
        let columns = switch_columns(row);
        let grid_left = row.min.x + LAYER_COLUMN;

        for column in &columns {
            assert!(
                column.left() >= row.min.x && column.right() <= grid_left,
                "a switch at {column:?} is outside the {LAYER_COLUMN}-point name column"
            );
        }
        for pair in columns.windows(2) {
            assert!(
                pair[0].right() <= pair[1].left(),
                "the switch columns overlap: {:?} and {:?}",
                pair[0],
                pair[1]
            );
        }
        // Eye, padlock, outline — left to right, as Animate rules them.
        assert!(columns[0].left() < columns[1].left());
        assert!(columns[1].left() < columns[2].left());
    }

    /// The name never runs under the switches: there is real room left for it,
    /// and the two areas do not overlap.
    #[test]
    fn the_name_has_room_of_its_own() {
        let row = row();
        let name = name_area(row);
        let first = switch_columns(row)[0];

        assert!(
            name.right() <= first.left(),
            "the name area runs into the switches"
        );
        // Enough for an ordinary layer name — "Right hand" and the like — at
        // the eleven points the row draws them in.
        assert!(
            name.width() >= 120.0,
            "only {:.0} points left for a layer name",
            name.width()
        );
    }

    /// A click anywhere else in the row is not a switch — otherwise selecting
    /// a layer by its name would silently hide it.
    #[test]
    fn the_rest_of_the_row_is_not_a_switch() {
        let row = row();
        for x in [2.0, 40.0, name_area(row).right() - 2.0, LAYER_COLUMN + 50.0] {
            assert_eq!(
                switch_at(row, egui::pos2(x, row.center().y)),
                None,
                "x = {x} was taken for a switch"
            );
        }
    }

    /// The timeline and the Layers panel draw the same three switches, in the
    /// same order, meaning the same things.
    #[test]
    fn the_two_places_agree_about_what_the_switches_are() {
        assert_eq!(
            LayerIcon::ALL,
            [LayerIcon::Eye, LayerIcon::Lock, LayerIcon::Outline]
        );
        for icon in LayerIcon::ALL {
            assert!(!icon.heading().is_empty());
            assert!(!icon.hint(true).is_empty());
            assert!(!icon.hint(false).is_empty());
        }
    }

    #[test]
    fn selecting_all_layers_via_timeline_response() {
        let mut scene = Scene::default();
        let l1 = scene.add_layer("L1", LayerKind::Normal);
        let l2 = scene.add_layer("L2", LayerKind::Normal);
        let response = TimelineResponse {
            select_layers: Some(vec![l1, l2]),
            scrub_to: Some(5),
            ..Default::default()
        };
        assert_eq!(response.select_layers, Some(vec![l1, l2]));
        assert_eq!(response.scrub_to, Some(5));
    }
}

#[cfg(test)]
mod light_drop_tests {
    use super::*;

    /// Where a dragged light lands on each part of each row.
    #[test]
    fn a_light_lands_above_the_row_half_it_is_dropped_on() {
        let mut scene = Scene::default();
        let a = scene.add_stage_layer("A", LayerKind::Normal);
        let b = scene.add_stage_layer("B", LayerKind::Normal);
        let rows: Vec<LayerId> = scene.stage_layers().iter().map(|l| l.id).collect();
        let (first, next, last) = (rows[0], rows[1], *rows.last().unwrap());
        assert!([a, b].contains(&first), "a new layer goes in front");

        // Top half of a layer: directly above it.
        assert_eq!(
            light_drop_slot(&scene, DropRow::Layer(first), false),
            Some(Some(first))
        );
        // Bottom half: above the layer beneath it.
        assert_eq!(
            light_drop_slot(&scene, DropRow::Layer(first), true),
            Some(Some(next))
        );
        // Bottom half of the last layer is not a place — it would light nothing.
        assert_eq!(light_drop_slot(&scene, DropRow::Layer(last), true), None);
        // Onto another light: that light's own slot, top of stack included.
        assert_eq!(
            light_drop_slot(&scene, DropRow::Light(None), true),
            Some(None)
        );
        assert_eq!(
            light_drop_slot(&scene, DropRow::Light(Some(last)), false),
            Some(Some(last))
        );
    }
}
