//! Where the panels are — Animate's workspace, and the layout the user makes
//! of it.
//!
//! # Why this exists rather than a docking library
//!
//! egui has no docking, and the crate that adds it targets an egui this project
//! cannot move to (the GPU stack is pinned to wgpu 29 — see the README). It
//! would also be more machinery than the problem needs: an animator wants a
//! panel on the other side, floating, or gone, and wants the arrangement to
//! still be there tomorrow. That is a list of panels with a side each, which is
//! what this is.
//!
//! # The model
//!
//! Every panel names a [`Dock`]: a side of the window, a floating window, or
//! hidden. Panels docked to the same side stack in `order`. The stage is
//! whatever is left over, exactly as before — it is not a panel and cannot be
//! moved, because the thing you are drawing on is not furniture.
//!
//! **Locking** is Animate's: with the layout locked, nothing can be dragged,
//! resized or moved between sides. It is one flag rather than a per-panel one,
//! because the point of locking is that you have finished arranging *the
//! workspace* and want to stop knocking it out of place.

use serde::{Deserialize, Serialize};

/// Every panel the window can show.
///
/// The stage is deliberately absent: it is what the panels leave behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PanelId {
    Tools,
    /// Settings for the tool currently in hand, and nothing else.
    ///
    /// Animate keeps these in a strip under the toolbar. They were collapsing
    /// sections inside Properties here — one per tool, all of them present at
    /// once, all closed by default — which meant the Brush's size lived three
    /// clicks deep behind a header that looked the same whether the Brush was
    /// in hand or not. A panel that shows the tool you are actually holding is
    /// the thing being reached for.
    ToolOptions,
    Layers,
    Properties,
    Color,
    Swatches,
    Depth,
    Rig,
    Filters,
    Lighting,
    Sound,
    Library,
    Assets,
    /// **The cast** — the characters a film is directed from, kept where they
    /// outlive it, with a wardrobe that re-skins every part and pose at once.
    /// Beside the Assets panel, because a character is an asset with a face.
    /// See [`crate::cast_panel`].
    Cast,
    Timeline,
    /// **The Sequence strip** — the master audio's waveform across the whole
    /// film, with shots as coloured blocks on it. Tabbed beside the Timeline
    /// in `Dock::Bottom`, but not the front tab: the Timeline is what a new
    /// document opens onto. See `docs/SEQUENCE_SETUPS_PLAN.md` "The Sequence
    /// strip" and [`crate::sequence_panel`].
    Sequence,
    Actions,
    /// **The brief, the set and the scenery.**
    ///
    /// What used to be two modal dialogs. Directing is written and rewritten
    /// rather than answered once, and a box covering the stage while you type
    /// is a box you cannot see the result through. See [`crate::story_panel`].
    Story,
    /// The easing-curve editor for the tween under the playhead. Hidden until
    /// asked for, from the Window menu.
    MotionEditor,
    /// Everything the program is doing in the background: exports, imports,
    /// asset scans. Global rather than per-document; hidden until asked for.
    Tasks,
    /// **Every AI flow in one place** (F7.0 of `docs/LOCAL_AI_PLAN.md`):
    /// Models, Character from Image, Auto-Rig, Scene from Image, Direct Story,
    /// Identify & Rename, Transcribe and the running AI tasks, as sections.
    /// Hidden until asked for; its home is the outer right column.
    Ai,
    /// **The storyboard** (`docs/STORYBOARD_PLAN.md` S3): the episode's
    /// panels as a grid of pictures with their captions, edited, reordered,
    /// redrawn and exported as sheets. Hidden until asked for (Window >
    /// Storyboard); its home is the bottom, beside the Timeline.
    Storyboard,
    /// **Character voices** (`docs/VOICES_AND_ACTING_PLAN.md`): record a
    /// line, make a voice from it with sliders, give each character a voice,
    /// and put a character's line on the timeline with only that character's
    /// mouth lip-synced over it. A column of its own on the far right.
    Voices,
    /// **The JSFL command shelf** — every command a button, grouped, with its
    /// key; the shelf's shared settings; importing Animate's keymap. Below
    /// Voices in the far-right column.
    Commands,
    /// Fill textures for the selected shapes, beside Color.
    Textures,
}

impl PanelId {
    /// The name on the panel's title bar and in the Window menu.
    pub fn title(self) -> &'static str {
        match self {
            Self::Tools => "Tools",
            Self::ToolOptions => "Tool Options",
            Self::Layers => "Layers",
            Self::Properties => "Properties",
            Self::Color => "Color",
            Self::Swatches => "Swatches",
            Self::Depth => "Layer Depth",
            Self::Rig => "Rigging",
            Self::Filters => "Effects",
            Self::Lighting => "Lighting",
            Self::Sound => "Sound",
            Self::Library => "Library",
            Self::Assets => "Assets",
            Self::Cast => "Cast",
            Self::Timeline => "Timeline",
            Self::Sequence => "Sequence",
            Self::Actions => "Actions",
            Self::Story => "Story",
            Self::MotionEditor => "Motion Editor",
            Self::Tasks => "Tasks",
            Self::Ai => "AI",
            Self::Storyboard => "Storyboard",
            Self::Voices => "Voices",
            Self::Commands => "Commands",
            Self::Textures => "Textures",
        }
    }

    /// The name on a tab, which has a column to share rather than fill.
    ///
    /// Five tabs in a 216-point section is the arrangement this was added for,
    /// and "Layer Depth" and "Rigging" spelled out do not fit in it. Animate
    /// abbreviates its own tabs for the same reason. Only the four long ones
    /// differ; the rest are already short, and a second name for a panel that
    /// does not need one is just something else to keep in step.
    pub fn tab_title(self) -> &'static str {
        match self {
            Self::Depth => "Depth",
            Self::Rig => "Rig",
            Self::Lighting => "Light",
            Self::Filters => "Effects",
            Self::ToolOptions => "Tool",
            other => other.title(),
        }
    }

    /// Does this panel draw its own name?
    ///
    /// Most do — the heading is part of the panel. The two that do not would
    /// otherwise be nameless strips, so the dock chrome names them, and the
    /// rest are left alone rather than labelled twice.
    pub fn draws_own_title(self) -> bool {
        !matches!(self, Self::Tools | Self::Timeline | Self::Sequence | Self::Ai)
    }

    pub const ALL: [PanelId; 25] = [
        PanelId::Tools,
        PanelId::ToolOptions,
        PanelId::Layers,
        PanelId::Properties,
        PanelId::Color,
        PanelId::Swatches,
        PanelId::Depth,
        PanelId::Rig,
        PanelId::Filters,
        PanelId::Lighting,
        PanelId::Sound,
        PanelId::Library,
        PanelId::Assets,
        PanelId::Cast,
        PanelId::Timeline,
        PanelId::Sequence,
        PanelId::Actions,
        PanelId::Story,
        PanelId::MotionEditor,
        PanelId::Tasks,
        PanelId::Ai,
        PanelId::Storyboard,
        PanelId::Voices,
        PanelId::Commands,
        PanelId::Textures,
    ];
}

/// **How the Bone tool behaves, and whether the skeleton is on screen.**
///
/// Two settings, and they answer the two things that make an existing rig hard
/// to work with.
///
/// **Showing.** A figure's skeleton covers most of its artwork, and there is no
/// way to draw on what is underneath while it is in the way. Hiding it takes it
/// out of the *pointer's* way too — see `rigging::target_at_visible` — because
/// a rig you cannot see and can still grab by accident is worse than one you
/// can see.
///
/// **Building.** Dragging from a bone's tip extends the chain, which is how a
/// skeleton is built and is *not* what an animator wants ninety-nine times out
/// of a hundred: the tip is the end of the limb, and the end of the limb is
/// what you reach for to move it. So building is a mode you turn on, and
/// posing — dragging any part of a bone, including its tip — is what the tool
/// does the rest of the time.
///
/// **BM** (`docs/PRODUCTION_SPEED_PLAN.md`): the bones are drawn and found
/// only while the Bone tool is held, and the tool is in one of two modes —
/// [`BoneMode::Create`] builds, [`BoneMode::Move`] poses, never both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "RigOptionsWire")]
pub struct RigOptions {
    /// Draw the bones over the artwork while the Bone tool is active, and let
    /// the pointer find them.
    pub show_bones: bool,
    /// What a press with the Bone tool does: build bones, or move them.
    pub mode: BoneMode,
}

/// The Bone tool's two modes. **Create** builds a skeleton (a press on artwork
/// starts a chain, on a tip extends it, on a bone body branches from it);
/// **Move** poses one (a press on a bone or its tip moves the limb).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BoneMode {
    Create,
    #[default]
    Move,
}

impl BoneMode {
    /// The other mode, for the toggle shortcut.
    pub fn toggled(self) -> Self {
        match self {
            BoneMode::Create => BoneMode::Move,
            BoneMode::Move => BoneMode::Create,
        }
    }

    /// The mode's name, as the status bar and Tool Options say it.
    pub fn label(self) -> &'static str {
        match self {
            BoneMode::Create => "Create bones",
            BoneMode::Move => "Move bones",
        }
    }
}

/// [`RigOptions`] as read from disk: a workspace saved before BM has
/// `build: bool` instead of `mode`, and `build: true` means Create.
#[derive(Deserialize)]
struct RigOptionsWire {
    #[serde(default = "yes")]
    show_bones: bool,
    #[serde(default)]
    mode: Option<BoneMode>,
    #[serde(default)]
    build: Option<bool>,
}

impl From<RigOptionsWire> for RigOptions {
    fn from(wire: RigOptionsWire) -> Self {
        let mode = wire.mode.unwrap_or(match wire.build {
            Some(true) => BoneMode::Create,
            _ => BoneMode::Move,
        });
        Self {
            show_bones: wire.show_bones,
            mode,
        }
    }
}

impl Default for RigOptions {
    fn default() -> Self {
        Self {
            show_bones: true,
            mode: BoneMode::Move,
        }
    }
}

/// `true`, for a serde default that has to be a function.
fn yes() -> bool {
    true
}

/// Where a panel lives.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub enum Dock {
    Left,
    #[default]
    Right,
    /// The outer right column. Animate's default workspace has two, and a long
    /// library wants to scroll without dragging the properties above it along.
    RightOuter,
    Bottom,
    /// A window of its own, over the stage.
    Float,
    /// Not shown. Kept rather than removed so its place is still there when it
    /// comes back.
    Hidden,
}

impl Dock {
    /// The docks that are actually columns of stacked panels, where a slot's
    /// `order` is its place on screen.
    ///
    /// `Float` and `Hidden` are not here on purpose. A panel in either still
    /// carries an `order`, but it describes the place it will take in its
    /// `home` dock when it comes back — renumbering those by their position in
    /// the hidden pile would quietly rearrange where closed panels reopen.
    pub const COLUMNS: [Dock; 4] = [Dock::Left, Dock::Right, Dock::RightOuter, Dock::Bottom];

    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Dock Left",
            Self::Right => "Dock Right",
            Self::RightOuter => "Dock Far Right",
            Self::Bottom => "Dock Bottom",
            Self::Float => "Float",
            Self::Hidden => "Close",
        }
    }

    /// Is this one of the window's edges?
    pub fn is_docked(self) -> bool {
        matches!(
            self,
            Self::Left | Self::Right | Self::RightOuter | Self::Bottom
        )
    }

    /// The choices offered on a panel's own menu, in the order Animate lists
    /// them.
    pub const CHOICES: [Dock; 6] = [
        Dock::Left,
        Dock::Right,
        Dock::RightOuter,
        Dock::Bottom,
        Dock::Float,
        Dock::Hidden,
    ];
}

/// One panel's place in the layout.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub id: PanelId,
    pub dock: Dock,
    /// Where this panel belongs when it is reopened.
    ///
    /// [`Dock::Hidden`] says a panel is not on screen; it says nothing about
    /// where it goes when it comes back. Without this, closing the Actions
    /// panel and pressing F9 again put it in a floating window — which is
    /// where a panel with no home ends up.
    #[serde(default = "default_home")]
    pub home: Dock,
    /// Position within its side, low first.
    pub order: u32,
    /// Where a floating panel sits, and how big it is.
    pub float_pos: (f32, f32),
    pub float_size: (f32, f32),
    /// Rolled up to its title bar.
    ///
    /// A dock column holds nine panels in the default layout, and a column is
    /// as tall as the window. Without this, reaching the ninth means scrolling
    /// past the other eight every time — so the ones an animator opens
    /// occasionally start rolled up, and the ones they live in start open.
    #[serde(default)]
    pub collapsed: bool,
    /// Which tab stack this panel is part of, within its dock.
    ///
    /// Panels sharing a dock **and** a group are one *section*: one strip of
    /// tabs, one set of chrome, and only the front tab's contents drawn. This
    /// is Animate's panel group, and it is the answer to a column that is
    /// taller than the window — five occasional panels in one section cost the
    /// height of one.
    ///
    /// A number rather than a list of members, because the membership has to
    /// survive a panel being moved, hidden and brought back, and a list would
    /// need mending at every one of those. Nothing outside this module should
    /// mint one: [`Workspace::group_with`] and [`Workspace::ungroup`] are the
    /// only ways in and out.
    #[serde(default)]
    pub group: GroupId,
    /// Is this the front tab of its section?
    ///
    /// Exactly one panel in each section carries this; [`Workspace::sections`]
    /// falls back to the first member if a hand-edited file carries none or
    /// several, so a damaged layout shows a panel rather than an empty box.
    #[serde(default)]
    pub selected: bool,
}

/// Identifies a tab stack within one dock. See [`Slot::group`].
pub type GroupId = u32;

/// One tab stack: the panels in it, and which one is at the front.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub group: GroupId,
    /// Every panel in the stack, in tab order. Never empty.
    pub panels: Vec<PanelId>,
    /// The one whose contents are drawn.
    pub front: PanelId,
    /// Rolled up to its tab strip.
    pub collapsed: bool,
}

impl Section {
    /// Is this a real stack, or a lone panel wearing the same chrome?
    pub fn is_tabbed(&self) -> bool {
        self.panels.len() > 1
    }
}

/// The whole arrangement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    /// Which build's idea of a layout this file holds.
    ///
    /// Not a file format version — the layout is plain JSON and every field
    /// has a default. This is for the one thing defaults cannot express: a
    /// change to what a *sensible* arrangement looks like. A saved layout from
    /// before panels could be rolled up has every panel open, which is
    /// indistinguishable from a user who opened them all, and is also exactly
    /// the wall of nine panels the roll-up was added to fix. Bumping this
    /// adopts the new arrangement once, and never touches it again.
    #[serde(default)]
    pub version: u32,
    /// What the user called this arrangement.
    pub name: String,
    pub slots: Vec<Slot>,
    /// Nothing can be moved or resized while this is set.
    pub locked: bool,
    /// Directories documents have been opened from or saved to, most recent
    /// first, so a crash can be recovered from wherever the work was.
    ///
    /// Autosave writes its recovery copy *beside the document*, which is the
    /// right place for it and an impossible place to find again from a fresh
    /// launch — the program has no idea what was open. This is that memory,
    /// and it is capped because it is a convenience, not a document history.
    #[serde(default)]
    pub recovery_dirs: Vec<std::path::PathBuf>,
    /// Properties sections closed with their x (user 2026-12-17: "close
    /// completely the 3D, stroke and fill and view options"). Kept here so a
    /// closed section stays closed across launches until Show all.
    #[serde(default)]
    pub hidden_property_sections: Vec<String>,
    /// What the last new document was made with, so the next one opens on it.
    ///
    /// Kept here for the same reason the theme is: it belongs to the person,
    /// not to any one film, and must not travel inside a `.buzz` file.
    #[serde(default)]
    pub new_document: crate::new_document::DocumentSetup,
    /// Dark or light chrome.
    ///
    /// Kept with the layout because it is the same kind of thing: a preference
    /// belonging to the person rather than to the film, and one that must not
    /// travel inside a `.buzz` file handed to somebody else.
    #[serde(default)]
    pub theme: crate::theme::Theme,
    /// Widths and heights of the four sides, in points.
    pub left_width: f32,
    pub right_width: f32,
    pub right_outer_width: f32,
    /// **The Far Right column as a strip of icons**, as Animate's Essentials
    /// docks Color, Swatches, Transform, Align… down the right edge: one icon
    /// per panel, the panel opening beside the strip when its icon is
    /// clicked, and [`ICON_STRIP_WIDTH`] wide. Off, the column draws its panels
    /// as any column does.
    #[serde(default)]
    pub icon_strip: bool,
    pub bottom_height: f32,
    /// How wide one frame cell is drawn, in points.
    ///
    /// Animate offers Tiny through Large from the timeline's menu; this is the
    /// same idea as a number, because the useful setting depends on the film —
    /// a four-thousand-frame timeline wants narrow cells and a twelve-frame
    /// cycle wants wide ones. Here rather than in the document because it is
    /// how somebody looks at the film, not part of it.
    #[serde(default = "default_frame_width")]
    pub frame_width: f32,
    /// Row height, as a multiple of the standard row.
    #[serde(default = "default_row_scale")]
    pub row_scale: f32,
    /// **The timeline's layer tools shown** on its header (Options; user
    /// 2026-11-28). Off leaves the play buttons and the frame counter.
    #[serde(default = "default_true_options")]
    pub timeline_options: bool,
    /// The row height to go back to when the timeline's **Compact** toggle is
    /// switched off. `Some` while Compact is on. L1 of
    /// `docs/LAYER_MANAGEMENT_PLAN.md`.
    #[serde(default)]
    pub row_scale_before_compact: Option<f32>,
    /// Which layer rows the timeline and Layers panel show: all of them, only
    /// the ones with content, or only the ones with content at the playhead.
    /// A view setting, never part of the film. L1.
    #[serde(default)]
    pub layer_filter: crate::timeline_panel::LayerFilter,
    /// **Auto-tidy**: run Arrange Layers (with its empty-layer cleanup)
    /// silently after the builds that make the mess — episode/Producer scene
    /// builds, Set Up Shot, XFL/FLA import, AI scene direction. On by default.
    /// L3 of `docs/LAYER_MANAGEMENT_PLAN.md`.
    #[serde(default = "default_true")]
    pub auto_tidy_layers: bool,
    /// **Focus selection**: when the active layer changes, open its folders
    /// and close the other top-level folders. Off by default. L3.
    #[serde(default)]
    pub focus_folders: bool,
    /// How big the Assets panel draws its pictures, in points, and so how it
    /// lays them out (Cmd+scroll over the panel). A way of looking at the
    /// library rather than part of any film. `0` is the default size.
    #[serde(default)]
    pub asset_thumbnail_edge: f32,
    /// The timeline's layer column shows the **parenting view** — Animate's
    /// node graph — instead of layer names.
    ///
    /// A way of looking at the film rather than part of it, so it lives here
    /// with the other view preferences and survives a restart.
    #[serde(default)]
    pub parenting_view: bool,
    /// The timeline's layer column shows **layer depth** instead of names.
    /// Mutually exclusive with the parenting view: one column, one question.
    #[serde(default)]
    pub depth_view: bool,
    /// How the Bone tool behaves, and whether the skeleton is on screen.
    ///
    /// A way of looking at the film and a way of working on it, so it lives
    /// here with the other preferences and survives a restart.
    #[serde(default)]
    pub rig: RigOptions,
    /// **Pan speed** — how far the stage moves for a given drag of the Hand
    /// tool, a Space-drag or the middle mouse button (I4b of
    /// `docs/INTERACTION_FIXES_PLAN.md`). `1.0` tracks the pointer exactly;
    /// the others move the view faster than the hand, for a canvas too big
    /// to cross in one comfortable drag. Never touches the wheel or
    /// Ctrl+wheel zoom. A person's own preference, not part of any one film.
    #[serde(default = "default_pan_speed")]
    pub pan_speed: f32,
    /// **How far Smooth, Straighten and Curvier go** in one press, `0`–`1` —
    /// the Strength under the Selection tool's buttons, and what Animate asks
    /// for in Advanced Smooth and Advanced Straighten. Pressing again goes
    /// further, as it does there. A person's preference, not any one film's.
    #[serde(default = "default_reshape_strength")]
    pub reshape_strength: f32,
    /// **File ▸ Auto-Save**: a document that has a file of its own is
    /// written back to it a moment after each change, so it never needs
    /// saving by hand. On unless switched off; a person's preference, like the
    /// rest of this struct, not a property of any one film.
    #[serde(default = "default_auto_save")]
    pub auto_save: bool,
    /// **Auto Keyframe**, remembered: a change at a frame with no keyframe of
    /// its own makes one there first, so it never reaches back into the
    /// frames before. On unless switched off — a change on one keyframe
    /// leaving the earlier ones alone is what people expect.
    #[serde(default = "default_auto_keyframe")]
    pub auto_keyframe: bool,
    /// **Edit Frames on Locked Layers**: the frame commands (insert and remove
    /// frames, insert, blank and clear keyframes, tweens, move, cut and paste
    /// frames) work on a locked layer too. The lock still keeps its artwork
    /// from being clicked, moved or drawn over. On unless switched off — a
    /// lock is usually there to stop stray clicks on the stage, not to stop
    /// the timing being worked on.
    #[serde(default = "yes")]
    pub frames_on_locked_layers: bool,
    /// **Equal Layer Lengths**: after any edit every layer of the timeline
    /// being edited runs as long as the longest, so whatever is put on a
    /// layer is there to the end. On unless switched off.
    #[serde(default = "yes")]
    pub equal_layer_lengths: bool,
    /// **Exports at once** — how many exports the queue runs side by side
    /// (step P of `docs/PRODUCTION_SPEED_PLAN.md`), set in the Tasks panel.
    /// The queue still holds it under what the GPU's free memory allows. A
    /// person's own preference, not part of any one film.
    #[serde(default = "default_exports_at_once")]
    pub exports_at_once: u8,
    /// The nib shape remembered for the Fluid and Normal brushes.
    ///
    /// A person's own preference, not part of any one film, so it lives here
    /// with the other per-person settings rather than travelling inside a
    /// `.buzz` file. See [`crate::brush::BrushSettings::tip`].
    #[serde(default)]
    pub brush_tips: crate::brush::BrushTips,
    /// Merge or Object Drawing for each drawing tool and brush. Per person,
    /// like [`Self::brush_tips`].
    #[serde(default)]
    pub drawing_modes: crate::style::ToolDrawingModes,
    /// **Protect Other Keyframes** (Part K of
    /// `docs/MASTER_AUDIO_AND_PROTECT_PLAN.md`): edits inside a shared symbol
    /// opened in place change only the clicked keyframe. Per person, like
    /// [`Self::drawing_modes`]; see [`Self::protect_scope`].
    #[serde(default)]
    pub protect_keyframes: bool,
    /// Protect scope: `false` = this keyframe, `true` = this keyframe and later.
    #[serde(default)]
    pub protect_from_here: bool,
    /// The Trace Bitmap settings, remembered between traces. A person's own
    /// preference for the same reason [`Self::brush_tips`] is. Only the
    /// dialog reads this directly — see `Editor::default()`'s note about why.
    #[serde(default)]
    pub trace: buzz_scene::TraceOptions,
    /// The user's keyboard-shortcut overrides, keyed by a stable command id.
    ///
    /// `Some(chord)` rebinds a command; `None` explicitly unbinds one that has a
    /// default. A command absent from the map keeps its built-in shortcut. `None`
    /// plus an [`Self::extra_keys`] list is a list the person set in the
    /// Keyboard Shortcuts window. Held here because a keymap belongs to the
    /// person, not to any one film.
    #[serde(default)]
    pub keymap: std::collections::BTreeMap<String, Option<KeyChord>>,
    /// **Second (and further) keys for a command or tool**, by the same id as
    /// [`Self::keymap`] — Animate lets one command have several (Insert
    /// Keyframe on both F6 and S), and a keymap brought over from it should
    /// keep them all. Beside a `None` main key, the list is the command's whole
    /// key list as the person set it in the Keyboard Shortcuts window.
    #[serde(default)]
    pub extra_keys: std::collections::BTreeMap<String, Vec<KeyChord>>,
    /// **Keys that run a JSFL command from the shelf**, by its file stem
    /// (`eyeLeft` → `Commands/eyeLeft.jsfl`). See [`crate::animate_keys`].
    #[serde(default)]
    pub script_keys: std::collections::BTreeMap<String, Vec<KeyChord>>,
    /// **Who's who** for Lip Sync All Characters: a script's speaker name
    /// (normalised: lower case, words only) and the character on the stage
    /// who says those lines, as the person answered once. An empty character
    /// is nobody on screen (narration, off screen).
    #[serde(default)]
    pub speaker_cast: std::collections::BTreeMap<String, String>,
    /// **Act While Talking**: lip sync also gives gestures, beats and listeners' reactions.
    #[serde(default = "act_while_talking_default")]
    pub act_while_talking: bool,
    /// Settings for local AI models, vision, and LLM backends.
    #[serde(default)]
    pub ai: AiSettings,
    /// **UI Size** — Stage 6, item 1 of `docs/WORKSPACE_DESIGN_PLAN.md`:
    /// View > UI Size (100/125/150/175/200 %), applied with
    /// `ctx.set_zoom_factor` and persisted here rather than left to reset on
    /// every launch. A person's own preference, not part of any film.
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    /// **Reduced motion** — Stage 6, item 5: when set, the window is asked
    /// to run with `ctx.options().animation_time = 0`, so nothing — a
    /// section's roll-up, the reveal emphasis outline — animates into place.
    #[serde(default)]
    pub reduce_motion: bool,
    /// **A panel its column should scroll to**, once.
    ///
    /// The fourth way a panel can be out of sight, and the one none of the
    /// others covers: open, at the front of its section, unrolled — and below
    /// the bottom of a column that scrolls. The Story panel sits sixth in the
    /// right-hand column, under Layers, Tool Options, Properties, Color and
    /// Swatches, and on a 1080-pixel screen that is below the fold. Every
    /// measure in this struct said it was showing.
    ///
    /// Set by [`Self::reveal`], taken by whichever column draws the panel. Not
    /// saved: it is a request about the next frame, not part of the layout.
    #[serde(skip)]
    pub scroll_to: Option<PanelId>,
    /// **A panel to light up**, so the eye lands on it.
    ///
    /// Set by [`Self::reveal`] beside `scroll_to`; the window draws the
    /// section's header in the accent colour and fades it over a couple of
    /// seconds, then clears this. Not saved, for the same reason.
    #[serde(skip)]
    pub highlight: Option<PanelId>,
    /// **View > Pasteboard Colour…'s override.** `None` (the default) means
    /// "match the theme" — see `Palette::pasteboard` and
    /// `theme::pasteboard_for`. `Some(rgba)` is the user's own colour,
    /// straight sRGB bytes so it round-trips through JSON without a colour
    /// type of its own. A person's own preference, not part of any one
    /// film, so it lives here with the theme rather than travelling inside
    /// a `.buzz` file.
    #[serde(default)]
    pub pasteboard: Option<[u8; 4]>,
    /// **Where the progress window was last dropped** (top-left, points), so
    /// the next long operation opens it there. `None` means centred on the
    /// stage. Q2 of `docs/AI_QUIET_ACTIONS_PLAN.md`.
    #[serde(default)]
    pub progress_window_pos: Option<[f32; 2]>,
}

/// User preferences for local AI models, vision, and LLM backends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiSettings {
    #[serde(default)]
    pub backend: Option<buzz_ai::llm::Backend>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub vision_model: Option<String>,
    #[serde(default)]
    pub embedding_model: Option<String>,
    #[serde(default = "default_true")]
    pub auto_detect: bool,
    /// Ask models for no hidden reasoning (F7.3). On by default.
    #[serde(default = "default_true")]
    pub low_reasoning: bool,
}

fn default_true() -> bool {
    true
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            backend: None,
            model: None,
            vision_model: None,
            embedding_model: None,
            auto_detect: true,
            low_reasoning: true,
        }
    }
}

/// A serialisable keyboard chord — the modifiers and the key, stored by name so
/// the keymap is plain, editable JSON.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct KeyChord {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub command: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ctrl: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alt: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shift: bool,
    /// A number-pad key. egui reports Num 4 and the top-row 4 as the same
    /// `Key::Num4`, so a number-pad chord is told apart here and matched by
    /// `numpad` before egui merges the press. Its `key` is "0"–"9", "+", "-",
    /// "*", "/", "." or "=".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub numpad: bool,
    /// The key's egui name, e.g. "A", "F5", "Enter".
    pub key: String,
}

impl KeyChord {
    /// Capture the chord for a shortcut.
    pub fn from_shortcut(shortcut: egui::KeyboardShortcut) -> Self {
        let m = shortcut.modifiers;
        Self {
            command: m.command,
            ctrl: m.ctrl,
            alt: m.alt,
            shift: m.shift,
            numpad: false,
            key: shortcut.logical_key.name().to_string(),
        }
    }

    /// Rebuild an egui shortcut, or `None` if the key name is not one egui knows.
    pub fn to_shortcut(&self) -> Option<egui::KeyboardShortcut> {
        // A number-pad chord has no egui key of its own, so nothing that matches
        // through egui can take it.
        if self.numpad {
            return None;
        }
        let key = egui::Key::ALL
            .iter()
            .copied()
            .find(|k| k.name() == self.key)?;
        let modifiers = egui::Modifiers {
            alt: self.alt,
            ctrl: self.ctrl,
            shift: self.shift,
            mac_cmd: false,
            command: self.command,
        };
        Some(egui::KeyboardShortcut::new(modifiers, key))
    }

    /// Whether two chords are the same key press. On Windows and Linux the
    /// Ctrl and Command flags are one key, so they are folded together; on a
    /// Mac they are different keys. `R` and `Shift+R` are different chords.
    pub fn same_keys(&self, other: &KeyChord) -> bool {
        let mac = cfg!(target_os = "macos");
        let norm = |c: &KeyChord| {
            if mac {
                (c.command, c.ctrl)
            } else {
                (c.command || c.ctrl, false)
            }
        };
        norm(self) == norm(other)
            && self.alt == other.alt
            && self.shift == other.shift
            && self.numpad == other.numpad
            && self.key == other.key
    }

    /// How this chord reads on screen — "Ctrl+Shift+S" on Windows, "⌘⇧S"-style
    /// names on a Mac, where the command key is ⌘ and Alt is Option.
    pub fn label(&self) -> String {
        let mac = cfg!(target_os = "macos");
        let mut parts: Vec<&str> = Vec::new();
        if self.ctrl && (mac || !self.command) {
            parts.push("Ctrl");
        }
        if self.command {
            parts.push(if mac { "Cmd" } else { "Ctrl" });
        }
        if self.alt {
            parts.push(if mac { "Option" } else { "Alt" });
        }
        if self.shift {
            parts.push("Shift");
        }
        let mut out = parts.join("+");
        if !out.is_empty() {
            out.push('+');
        }
        if self.numpad {
            out.push_str("Num ");
        }
        out.push_str(&self.key);
        out
    }
}

/// Who holds a key: a command (a menu command, tool or panel toggle) or a
/// script on the Commands shelf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyHolder {
    Command(crate::command::Command),
    Script(String),
}

impl KeyHolder {
    /// The name to show when a key moves away from this holder.
    pub fn label(&self) -> String {
        match self {
            KeyHolder::Command(c) => crate::command::command_label(*c),
            KeyHolder::Script(name) => format!("{name} (Commands shelf)"),
        }
    }
}

/// A command's built-in keys, whatever the person has changed: its default
/// main key (a tool's letter) and its built-in extra keys.
fn builtin_keys(command: crate::command::Command) -> Vec<KeyChord> {
    let main = match command {
        crate::command::Command::SelectTool(tool) => tool
            .shortcut()
            .map(|key| egui::KeyboardShortcut::new(egui::Modifiers::NONE, key)),
        other => other.shortcut(),
    };
    main.into_iter()
        .chain(command.extra_shortcuts())
        .map(KeyChord::from_shortcut)
        .collect()
}

/// The stable id a shortcut override is stored under: the command's own name.
/// For the unit commands a keymap can touch, `Debug` is exactly the variant
/// name and never changes unless the variant is renamed — as stable as a
/// hand-written id, without a match over the whole enum.
pub fn command_id(command: crate::command::Command) -> String {
    format!("{command:?}")
}

/// Bounds for the timeline's two zooms.
///
/// Below the minimum a cell is thinner than the line drawn around it and the
/// grid turns to mush; above the maximum a handful of frames fills the panel.
pub const FRAME_WIDTH_RANGE: std::ops::RangeInclusive<f32> = 4.0..=40.0;
pub const ROW_SCALE_RANGE: std::ops::RangeInclusive<f32> = 0.6..=2.5;

/// How wide a dock column may be dragged.
///
/// # Why the minimum is not smaller
///
/// It was 120, which is narrower than the *contents* of every panel that goes
/// in one of these columns. A Layers row is three switches, a colour chip and a
/// name; a Properties row is a label and two number fields. Dragged down to
/// 120 the column still drew — it just drew everything with its right-hand end
/// cut off, which is indistinguishable from a panel whose controls are
/// missing, and is exactly how it was reported. This number is the width at
/// which those rows are whole, and the scroll bar's width is on top of it.
pub const COLUMN_WIDTH_RANGE: std::ops::RangeInclusive<f32> = 216.0..=900.0;
/// The tool strip, which holds icons rather than rows.
///
/// As narrow as **one** 28 px tool button, its margins and the scroll bar:
/// dragged that narrow, the tools collapse to one per line, each line its
/// group's tool with the rest a click away (`panels::tool_bar`), as Animate's
/// narrow toolbar does.
///
/// The column's frames and scroll bar take 32 points (see [`TOOL_ROWS_WIDTH`]),
/// so the floor is one button and those 32 and a little over: dragged to
/// it, every tool is whole. It was the button and the margins without the
/// scroll bar, which cut each button down to three quarters of itself.
///
/// **Narrower when the column is the tool strip alone** (user 2026-12-07:
/// "it shall be only wide enough that the icon is still seen if I drag it to
/// the very left"): its header is only the "..." menu and its frames drop to
/// a couple of points a side, so one button and [`TOOLS_ONLY_LEFT_MIN`] is
/// all it needs — see [`Workspace::left_floor`]. This range starts there; a
/// left column holding anything else keeps [`LEFT_WIDTH_FLOOR`].
pub const LEFT_WIDTH_RANGE: std::ops::RangeInclusive<f32> = TOOLS_ONLY_LEFT_MIN..=400.0;
/// The narrowest a left column holding more than the tool strip is drawn.
pub const LEFT_WIDTH_FLOOR: f32 = crate::theme::Metrics::TOOL_BUTTON + 34.0;
/// The narrowest the tool strip alone is drawn: one 28 px button, two points
/// of panel margin and two of body margin a side, and four of slack.
pub const TOOLS_ONLY_LEFT_MIN: f32 = crate::theme::Metrics::TOOL_BUTTON + 12.0;
/// The tool strip's own width: **three** 28 px buttons side by side — the
/// longest line of related tools (`tools::TOOL_ROWS`) — the gaps between
/// them, the margins and the scroll bar.
///
/// The column's frames and scroll bar take 32 points of it (measured: a 125
/// point column leaves 93 for the tools), so this is the line of three, the
/// few points `panels::tool_bar` asks above it, and those 32 — no more.
pub const TOOL_ROWS_WIDTH: f32 = 3.0 * crate::theme::Metrics::TOOL_BUTTON + 3.0 * crate::theme::Tokens::SPACE_1 + 32.0;
/// What the tool strip shipped at before it held rows: two buttons wide. Only
/// for recognising a layout saved untouched from that default.
const LEGACY_LEFT_WIDTH: f32 = 2.0 * crate::theme::Metrics::TOOL_BUTTON
    + crate::theme::Tokens::SPACE_1
    + 2.0 * crate::theme::Tokens::SPACE_2
    + crate::theme::Metrics::SCROLL_BAR;
/// The timeline, which needs a couple of layer rows to be worth having.
pub const BOTTOM_HEIGHT_RANGE: std::ops::RangeInclusive<f32> = 80.0..=900.0;

/// The narrowest the artwork may be squeezed to by the columns either side.
///
/// # Why the columns are not simply allowed to take the window
///
/// `egui` gives each side to whichever panel asks first and clamps it to what
/// is left, so on a window that cannot hold every column at the width it was
/// dragged to, the last one asked was placed *on top of* its neighbour — the
/// Properties column drawn over the far-right column, and the stage between
/// them a forty-point sliver. That is the "the left edge drags over the
/// property panel" report: nothing was overlapping the stage, the panels were
/// overlapping each other because there was no room left to share.
///
/// So the columns are fitted to the window *before* they are drawn, and this
/// is the artwork's share that they may not eat into.
pub const MIN_STAGE_WIDTH: f32 = 200.0;

/// The two sections the default arrangement ships grouped.
///
/// Numbered above any `order` so they cannot collide with the one-panel
/// sections, which take their group from their position.
const GROUP_UTILITY: GroupId = 100;
const GROUP_ASSETS: GroupId = 101;
/// The compact inspector stack: Properties stays visible first, while
/// Effects, Tool Options, Library, Assets and Cast remain one click away in
/// the same chrome.
const GROUP_INSPECTOR: GroupId = 103;
const GROUP_PALETTE: GroupId = 104;
/// Essentials' own right column: Properties and the Library, tabbed.
const GROUP_ESSENTIALS_RIGHT: GroupId = 105;
/// The panels on Essentials' icon strip, top to bottom.
pub const ESSENTIALS_STRIP: [PanelId; 11] = [
    PanelId::Color,
    PanelId::Swatches,
    PanelId::Lighting,
    PanelId::ToolOptions,
    PanelId::Filters,
    PanelId::Layers,
    PanelId::Depth,
    PanelId::Rig,
    PanelId::Sound,
    PanelId::Cast,
    PanelId::Sequence,
];
/// The first of the strip's sections; each panel on it has its own.
const GROUP_ESSENTIALS_STRIP: GroupId = 120;
/// The Far Right column drawn as an icon strip (see [`Workspace::icon_strip`]):
/// one icon button and the padding round it.
pub const ICON_STRIP_WIDTH: f32 = 36.0;

/// What the three dock columns are actually drawn at this frame.
///
/// The workspace's own `left_width` / `right_width` / `right_outer_width` are
/// what the user dragged them to and what gets saved; these are those numbers
/// after the window has had its say. A column absent from the layout is zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnWidths {
    pub left: f32,
    pub right: f32,
    pub right_outer: f32,
}

impl ColumnWidths {
    /// Everything the columns take together.
    pub fn total(&self) -> f32 {
        self.left + self.right + self.right_outer
    }
}

/// Squeeze the columns into the width there actually is.
///
/// `wanted` is what each column was dragged to, `floor` the narrowest each may
/// be drawn at, and a zero in `wanted` means that column is not in the layout
/// at all. Nothing is widened — a window with room to spare gets the widths it
/// was given back unchanged.
///
/// # How the shortfall is shared
///
/// Off the widest column first, down to the width of the next widest, and then
/// off both together — the shape a window manager uses, and the one that keeps
/// a 240-point column whole while a 900-point one gives up the space it was
/// not using. Only when every column is at its floor does the stage start
/// losing its own minimum, and only when *that* is gone are the floors
/// themselves scaled down, because a column drawn narrow is still better than
/// two columns drawn on top of each other.
pub fn fit_columns(available: f32, wanted: ColumnWidths, floor: ColumnWidths) -> ColumnWidths {
    fit_columns_keeping(available, wanted, floor, None)
}

/// [`fit_columns`], with one column held at the width it asked for.
///
/// `keep` is the column whose boundary the user has hold of. Without it, a
/// drag outwards is shared out over every column including the one being
/// dragged, and the boundary crawls away from the pointer instead of following
/// it. With it, the columns beyond give up their space first and the dragged
/// one only starts losing width when they have none left to give.
pub fn fit_columns_keeping(
    available: f32,
    wanted: ColumnWidths,
    floor: ColumnWidths,
    keep: Option<Dock>,
) -> ColumnWidths {
    let room = if available.is_nan() {
        0.0
    } else {
        available.max(0.0)
    };
    // A column that is not in the layout has no width and no floor.
    let floor = ColumnWidths {
        left: if wanted.left > 0.0 { floor.left } else { 0.0 },
        right: if wanted.right > 0.0 { floor.right } else { 0.0 },
        right_outer: if wanted.right_outer > 0.0 {
            floor.right_outer
        } else {
            0.0
        },
    };
    let wanted = ColumnWidths {
        left: wanted.left.max(floor.left),
        right: wanted.right.max(floor.right),
        right_outer: wanted.right_outer.max(floor.right_outer),
    };
    if wanted.total() + MIN_STAGE_WIDTH <= room {
        return wanted;
    }

    let target = (room - MIN_STAGE_WIDTH).max(0.0);
    if floor.total() > target {
        // Not even the floors and a stage fit. The stage gives up what it has
        // left before any column is drawn narrower than its contents.
        if floor.total() <= room {
            return floor;
        }
        // And a window narrower than the floors themselves gets them scaled,
        // because the one thing that must not happen is a column placed over
        // its neighbour.
        let scale = if floor.total() > 0.0 {
            room / floor.total()
        } else {
            0.0
        };
        return ColumnWidths {
            left: floor.left * scale,
            right: floor.right * scale,
            right_outer: floor.right_outer * scale,
        };
    }

    // (wanted, floor, is this the one the user has hold of?)
    let mut columns = [
        (wanted.left, floor.left, keep == Some(Dock::Left)),
        (wanted.right, floor.right, keep == Some(Dock::Right)),
        (
            wanted.right_outer,
            floor.right_outer,
            keep == Some(Dock::RightOuter),
        ),
    ];

    // The columns beyond the boundary being dragged go first; only if they run
    // out does the second pass take the dragged one down with them.
    for protect_the_dragged in [true, false] {
        let spare: f32 = columns
            .iter()
            .filter(|(_, _, held)| protect_the_dragged && *held)
            .map(|(w, _, _)| *w)
            .sum();
        let share = target - spare;
        let movable: Vec<&(f32, f32, bool)> = columns
            .iter()
            .filter(|(_, _, held)| !(protect_the_dragged && *held))
            .collect();
        let lowest: f32 = movable.iter().map(|(_, f, _)| *f).sum();
        if lowest > share {
            // These alone cannot get under it; try again with everything.
            continue;
        }
        // The widest cap under which they fit. Anything already narrower than
        // the cap keeps its width; anything wider is cut back to it.
        let under = |cap: f32| -> f32 {
            movable
                .iter()
                .map(|(w, f, _)| w.min(cap).max(*f))
                .sum::<f32>()
        };
        let (mut low, mut high) = (0.0f32, wanted.total().max(1.0));
        for _ in 0..40 {
            let mid = (low + high) * 0.5;
            if under(mid) <= share {
                low = mid;
            } else {
                high = mid;
            }
        }
        for (w, f, held) in &mut columns {
            if protect_the_dragged && *held {
                continue;
            }
            *w = w.min(low).max(*f);
        }
        break;
    }

    ColumnWidths {
        left: columns[0].0,
        right: columns[1].0,
        right_outer: columns[2].0,
    }
}

/// Bring a size back inside its range — including a NaN out of a damaged file,
/// which `f32::clamp` panics on rather than fixing.
pub fn clamp_to(value: f32, range: std::ops::RangeInclusive<f32>) -> f32 {
    if value.is_nan() {
        return *range.start();
    }
    value.clamp(*range.start(), *range.end())
}

fn default_frame_width() -> f32 {
    crate::theme::Metrics::FRAME_WIDTH
}

fn default_row_scale() -> f32 {
    1.0
}

/// 1x — the pointer is tracked exactly until a person asks for faster.
fn default_pan_speed() -> f32 {
    1.0
}

/// Halfway: a wobbly stroke comes out even in one press, and its bend stays.
fn default_reshape_strength() -> f32 {
    0.5
}

fn default_auto_save() -> bool {
    true
}

fn default_auto_keyframe() -> bool {
    true
}

/// 4 — the knee of P0's measurements: four scenes in about a third of the
/// serial time, without filling the card.
fn default_exports_at_once() -> u8 {
    4
}

/// 100 % — the middle of Stage 6's 100–200 % UI Size range is 150, but the
/// range a workspace with no saved preference starts at is the one that
/// changes nothing until asked.
fn default_true_options() -> bool {
    true
}

fn default_ui_scale() -> f32 {
    1.0
}

fn act_while_talking_default() -> bool {
    true
}

impl Default for Workspace {
    fn default() -> Self {
        Self::essentials()
    }
}

/// One of Window > Workspace's named presets — Stage 4, item 2 of
/// `docs/WORKSPACE_DESIGN_PLAN.md`. A command's payload rather than a
/// `Workspace` itself, so raising `Command::SetWorkspacePreset` does not
/// require building one just to name which.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorkspacePreset {
    Essentials,
    Animator,
    Classic,
}

impl WorkspacePreset {
    pub const ALL: [WorkspacePreset; 3] = [Self::Essentials, Self::Animator, Self::Classic];

    pub fn label(self) -> &'static str {
        match self {
            Self::Essentials => "Essentials",
            Self::Animator => "Animator",
            Self::Classic => "Classic",
        }
    }

    pub fn build(self) -> Workspace {
        match self {
            Self::Essentials => Workspace::essentials(),
            Self::Animator => Workspace::animate(),
            Self::Classic => Workspace::classic(),
        }
    }
}

impl Workspace {
    /// The Protect Other Keyframes scope to hand the document, `None` when off.
    pub fn protect_scope(&self) -> Option<buzz_scene::ProtectScope> {
        self.protect_keyframes.then_some(if self.protect_from_here {
            buzz_scene::ProtectScope::FromHere
        } else {
            buzz_scene::ProtectScope::ThisKeyframe
        })
    }

    /// The first key a command runs on, which is the one menus show. A command
    /// with several keys shows the first of [`Self::shortcuts_for`]; one the
    /// user has left with no keys shows nothing.
    pub fn shortcut_for(&self, command: crate::command::Command) -> Option<egui::KeyboardShortcut> {
        self.shortcuts_for(command).first().copied()
    }

    /// **Every key that raises `command`**: its main key (the override, else
    /// the built-in one), its built-in extra keys
    /// ([`crate::command::Command::extra_shortcuts`]) unless the user unbound
    /// the command, and any extra keys a keymap gave it. A tool's main key is
    /// its letter unless the keymap moved or removed it.
    pub fn shortcuts_for(&self, command: crate::command::Command) -> Vec<egui::KeyboardShortcut> {
        let id = command_id(command);
        let main = match (self.keymap.get(&id), command) {
            (Some(chord), _) => chord.as_ref().and_then(KeyChord::to_shortcut),
            (None, crate::command::Command::SelectTool(tool)) => tool
                .shortcut()
                .map(|key| egui::KeyboardShortcut::new(egui::Modifiers::NONE, key)),
            (None, other) => other.shortcut(),
        };
        let unbound = matches!(self.keymap.get(&id), Some(None));
        let mut keys: Vec<egui::KeyboardShortcut> = main.into_iter().collect();
        for key in command
            .extra_shortcuts()
            .into_iter()
            .filter(|_| !unbound)
            .chain(self.extra_keys.get(&id).into_iter().flatten().filter_map(KeyChord::to_shortcut))
        {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        keys
    }

    /// Whether the user has changed this command's shortcut from its default.
    pub fn has_shortcut_override(&self, command: crate::command::Command) -> bool {
        self.keymap.contains_key(&command_id(command))
    }

    /// Rebind a command to a chord.
    pub fn rebind(&mut self, command: crate::command::Command, chord: KeyChord) {
        self.keymap.insert(command_id(command), Some(chord));
    }

    /// Unbind a command — leave it with no shortcut, overriding any default.
    pub fn unbind(&mut self, command: crate::command::Command) {
        self.keymap.insert(command_id(command), None);
    }

    /// Drop any override (the main key and the extra keys), returning the
    /// command to its built-in shortcuts.
    pub fn reset_shortcut(&mut self, command: crate::command::Command) {
        let id = command_id(command);
        self.keymap.remove(&id);
        self.extra_keys.remove(&id);
    }

    /// Forget every override, main keys and extra keys alike. The shelf's
    /// script keys are the person's own additions, so they stay.
    pub fn reset_all_shortcuts(&mut self) {
        self.keymap.clear();
        self.extra_keys.clear();
    }

    /// Every key that raises `command`, as chords. **Number-pad chords are
    /// listed too**: `shortcuts_for` cannot hold them (egui has no key for
    /// them), but `set_keys` and `add_key` rebuild a command's keys from this
    /// list, so leaving them out would drop them on the next edit.
    pub fn keys_of(&self, command: crate::command::Command) -> Vec<KeyChord> {
        let id = command_id(command);
        let mut keys: Vec<KeyChord> = self
            .shortcuts_for(command)
            .into_iter()
            .map(KeyChord::from_shortcut)
            .collect();
        let pad = self
            .keymap
            .get(&id)
            .into_iter()
            .flatten()
            .chain(self.extra_keys.get(&id).into_iter().flatten())
            .filter(|k| k.numpad);
        for key in pad {
            if !keys.iter().any(|k| k.same_keys(key)) {
                keys.push(key.clone());
            }
        }
        keys
    }

    /// Set the complete list of keys for a command, in order. A list equal to
    /// the defaults clears the override instead of storing a copy of them.
    /// Otherwise the command gets no main key and the list as its extra keys,
    /// which `shortcuts_for` reads as exactly these keys and no built-in ones.
    pub fn set_keys(&mut self, command: crate::command::Command, keys: Vec<KeyChord>) {
        let id = command_id(command);
        let mut unique: Vec<KeyChord> = Vec::new();
        for key in keys {
            if !unique.iter().any(|k| k.same_keys(&key)) {
                unique.push(key);
            }
        }
        self.keymap.remove(&id);
        self.extra_keys.remove(&id);
        let defaults = self.keys_of(command);
        let same_set = defaults.len() == unique.len()
            && defaults.iter().all(|d| unique.iter().any(|k| k.same_keys(d)));
        if same_set {
            return;
        }
        self.keymap.insert(id.clone(), None);
        if !unique.is_empty() {
            self.extra_keys.insert(id, unique);
        }
    }

    /// Everything that holds `chord` now: commands, tools, panel toggles and
    /// shelf scripts.
    pub fn key_holders(&self, chord: &KeyChord) -> Vec<KeyHolder> {
        let mut holders: Vec<KeyHolder> = crate::command::bindable_commands()
            .into_iter()
            .filter(|c| self.keys_of(*c).iter().any(|k| k.same_keys(chord)))
            .map(KeyHolder::Command)
            .collect();
        for (name, keys) in &self.script_keys {
            if keys.iter().any(|k| k.same_keys(chord)) {
                holders.push(KeyHolder::Script(name.clone()));
            }
        }
        holders
    }

    /// Give `command` one more key. Whoever else holds the key loses it (the
    /// newest assignment wins, so no key stays on two actions) and is
    /// returned; they keep their other keys.
    ///
    /// **Except a pair that shares the key by design**: Run Script and Test
    /// Movie both answer Ctrl+Enter (the code editor's focus decides), and
    /// Show All and the Pasteboard share Animate's key. When both hold it by
    /// default, adding it to one (or resetting one) must not split them.
    pub fn add_key(&mut self, command: crate::command::Command, chord: KeyChord) -> Vec<KeyHolder> {
        let by_default = |c: crate::command::Command| builtin_keys(c).iter().any(|k| k.same_keys(&chord));
        let mine_by_default = by_default(command);
        let mut lost = Vec::new();
        for holder in self.key_holders(&chord) {
            match &holder {
                KeyHolder::Command(other) if *other == command => continue,
                KeyHolder::Command(other) if mine_by_default && by_default(*other) => continue,
                KeyHolder::Command(other) => {
                    let keys = self
                        .keys_of(*other)
                        .into_iter()
                        .filter(|k| !k.same_keys(&chord))
                        .collect();
                    self.set_keys(*other, keys);
                }
                KeyHolder::Script(name) => {
                    if let Some(keys) = self.script_keys.get_mut(name) {
                        keys.retain(|k| !k.same_keys(&chord));
                        if keys.is_empty() {
                            self.script_keys.remove(name);
                        }
                    }
                }
            }
            lost.push(holder);
        }
        let mut keys = self.keys_of(command);
        if !keys.iter().any(|k| k.same_keys(&chord)) {
            keys.push(chord);
            self.set_keys(command, keys);
        }
        lost
    }

    /// Take one key away from a command.
    pub fn remove_key(&mut self, command: crate::command::Command, chord: &KeyChord) {
        let keys = self
            .keys_of(command)
            .into_iter()
            .filter(|k| !k.same_keys(chord))
            .collect();
        self.set_keys(command, keys);
    }

    /// Back to the default keys, taking them from anyone holding them now (the
    /// reset is the newest assignment). Returns everyone who lost a key.
    pub fn restore_default_keys(&mut self, command: crate::command::Command) -> Vec<KeyHolder> {
        self.reset_shortcut(command);
        let mut lost = Vec::new();
        for key in self.keys_of(command) {
            lost.extend(self.add_key(command, key));
        }
        lost
    }

    /// **Put every panel back where it started, and change nothing else.**
    ///
    /// Panels can be docked, undocked, tabbed, rolled up, resized and closed,
    /// and a layout can end up in a state there is no obvious way back from —
    /// so there has to be one button that undoes all of it at once.
    ///
    /// # What it deliberately keeps
    ///
    /// This struct is where the *layout* lives, and it is also where a few
    /// things live that are not layout at all: the theme, the settings the
    /// next new document opens with, and the list of directories to look in
    /// for recovered work after a crash. Resetting by replacing the whole
    /// workspace — which is what this used to do — threw those away with it.
    /// Losing your dark theme is an irritation; losing the only record of
    /// where an autosave went is losing work, and nobody pressing "Reset
    /// Layout" is asking for either.
    /// # Everything else goes back
    ///
    /// Written as "the fresh layout, except these three", rather than as a
    /// list of what to reset. A field added to this struct later is then part
    /// of the reset by default, which is the safe way round: forgetting to add
    /// one here leaves a button called Reset Layout that does not reset the
    /// layout, and the mistake is invisible until somebody's panels will not
    /// go back.
    pub fn reset_layout(&mut self) {
        let recovery_dirs = std::mem::take(&mut self.recovery_dirs);
        let new_document = self.new_document.clone();
        let theme = self.theme;

        *self = Self {
            recovery_dirs,
            new_document,
            theme,
            ..Self::animate()
        };
    }

    /// **Switch to one of Window > Workspace's named presets.**
    ///
    /// Same preserved fields as [`Self::reset_layout`], and for the same
    /// reason: the theme, the new-document settings, the crash-recovery
    /// directories, the UI scale and reduced-motion preference all belong to
    /// the person rather than to any one arrangement of panels, and picking
    /// a different arrangement is not asking to lose any of them.
    ///
    /// **Only the arrangement changes**: which panels sit where, as tabs or
    /// rolled up, the column widths and the icon strip. Everything else — the
    /// keymap and script keys, brush tips, AI and rig settings, the timeline's
    /// look — is the person's, and stays. Picking a workspace used to rebuild
    /// the whole file from the preset, so it also wiped a keymap built up
    /// over months.
    pub fn apply_preset(&mut self, preset: WorkspacePreset) {
        let layout = preset.build();
        self.name = layout.name;
        self.slots = layout.slots;
        self.left_width = layout.left_width;
        self.right_width = layout.right_width;
        self.right_outer_width = layout.right_outer_width;
        self.icon_strip = layout.icon_strip;
        self.bottom_height = layout.bottom_height;
    }

    /// The layout this program opens with: Animate's, near enough — tools down
    /// the left, properties and the library on the right, timeline along the
    /// bottom.
    pub fn animate() -> Self {
        // `group` is the section this panel shares; `front` marks the tab that
        // starts at the front of it.
        let tab = |id: PanelId,
                   dock: Dock,
                   order: u32,
                   home: Dock,
                   group: GroupId,
                   front: bool,
                   collapsed: bool| {
            Slot {
                id,
                dock,
                home,
                order,
                collapsed,
                group,
                selected: front,
                // Floating panels start over the stage rather than at the
                // origin, where they would sit under the menu bar.
                float_pos: (320.0 + order as f32 * 24.0, 140.0 + order as f32 * 24.0),
                float_size: (300.0, 380.0),
            }
        };
        // A panel in a section of its own, which is what most of them are.
        let slot = |id: PanelId, dock: Dock, order: u32, home: Dock| {
            tab(id, dock, order, home, order, true, false)
        };

        Self {
            version: LAYOUT_VERSION,
            name: "Animator".into(),
            scroll_to: None,
            highlight: None,
            slots: vec![
                slot(PanelId::Tools, Dock::Left, 0, Dock::Left),
                // Layers leads the column — what you have selected is the
                // more urgent question than what is in the inspector.
                slot(PanelId::Layers, Dock::Right, 0, Dock::Right),
                // The inspector follows directly under it: Properties is its
                // initial tab, Effects/Filters and contextual Tool Options
                // share its body.
                tab(
                    PanelId::Properties,
                    Dock::Right,
                    1,
                    Dock::Right,
                    GROUP_INSPECTOR,
                    true,
                    false,
                ),
                tab(
                    PanelId::Filters,
                    Dock::Right,
                    2,
                    Dock::Right,
                    GROUP_INSPECTOR,
                    false,
                    false,
                ),
                tab(
                    PanelId::ToolOptions,
                    Dock::Right,
                    3,
                    Dock::Right,
                    GROUP_INSPECTOR,
                    false,
                    false,
                ),
                // **Color and Swatches tab in with the inspector**, beside Tool
                // Options: what you are holding, what you have selected, and
                // the colour you are about to give it are one stack, one click
                // apart, rather than a second section pushing the rest of the
                // column down. Swatches stays next to Color, where a palette
                // is reached for.
                tab(
                    PanelId::Color,
                    Dock::Right,
                    4,
                    Dock::Right,
                    GROUP_INSPECTOR,
                    false,
                    false,
                ),
                tab(
                    PanelId::Swatches,
                    Dock::Right,
                    5,
                    Dock::Right,
                    GROUP_INSPECTOR,
                    false,
                    false,
                ),
                // Textures, its own tab beside Color — it used to be a section
                // at the foot of the Color panel that could be neither rolled
                // up, docked elsewhere nor closed.
                tab(
                    PanelId::Textures,
                    Dock::Right,
                    6,
                    Dock::Right,
                    GROUP_INSPECTOR,
                    false,
                    false,
                ),
                // **One tab stack.** Library, Assets and Cast join Properties,
                // Effects and Tool Options rather than keep a second column of
                // their own — a character is an asset with a face, and the
                // comparison an animator makes between this film's symbols,
                // the shelf of reusable things and the people is the one all
                // six tabs now sit behind, one click apart. `Dock::RightOuter`
                // is left empty by this default; a panel dragged out there
                // still docks fine, it is just nobody's home any more.
                tab(
                    PanelId::Library,
                    Dock::Right,
                    7,
                    Dock::Right,
                    GROUP_INSPECTOR,
                    false,
                    false,
                ),
                tab(
                    PanelId::Assets,
                    Dock::Right,
                    8,
                    Dock::Right,
                    GROUP_INSPECTOR,
                    false,
                    false,
                ),
                tab(
                    PanelId::Cast,
                    Dock::Right,
                    9,
                    Dock::Right,
                    GROUP_INSPECTOR,
                    false,
                    false,
                ),
                // Contextual controls share one short stack instead of
                // pushing every occasional panel down the column.
                tab(
                    PanelId::Story,
                    Dock::Right,
                    10,
                    Dock::Right,
                    GROUP_UTILITY,
                    true,
                    false,
                ),
                tab(
                    PanelId::Depth,
                    Dock::Right,
                    11,
                    Dock::Right,
                    GROUP_UTILITY,
                    false,
                    false,
                ),
                tab(
                    PanelId::Rig,
                    Dock::Right,
                    12,
                    Dock::Right,
                    GROUP_UTILITY,
                    false,
                    false,
                ),
                tab(
                    PanelId::Lighting,
                    Dock::Right,
                    13,
                    Dock::Right,
                    GROUP_UTILITY,
                    false,
                    false,
                ),
                tab(
                    PanelId::Sound,
                    Dock::Right,
                    14,
                    Dock::Right,
                    GROUP_UTILITY,
                    false,
                    false,
                ),
                slot(PanelId::Timeline, Dock::Bottom, 0, Dock::Bottom),
                // A tab beside the Timeline, not the front one — a new
                // document opens onto the Timeline, and the Sequence strip
                // is there to switch to once there is a sequence to look at.
                // See `docs/SEQUENCE_SETUPS_PLAN.md` S5.
                tab(PanelId::Sequence, Dock::Bottom, 1, Dock::Bottom, 0, false, false),
                // Closed until F9 asks for it — and it belongs at the bottom,
                // under the stage, where Animate keeps it.
                slot(PanelId::Actions, Dock::Hidden, 1, Dock::Bottom),
                // Hidden until there is something to watch; opened from the
                // Window menu, or by the shell when an export is enqueued.
                slot(PanelId::Tasks, Dock::Hidden, 2, Dock::Bottom),
                // Closed until asked for; docks on the right beside Properties,
                // where a curve editor sits next to the tween's settings.
                slot(PanelId::MotionEditor, Dock::Hidden, 3, Dock::Right),
                // Closed until asked for (Window ▸ AI, or any AI menu
                // command); opens in the outer right column, which the one
                // tab stack otherwise leaves empty.
                slot(PanelId::Ai, Dock::Hidden, 4, Dock::RightOuter),
                // Closed until asked for (Window > Storyboard); a row of
                // pictures wants the width under the stage.
                slot(PanelId::Storyboard, Dock::Hidden, 5, Dock::Bottom),
                // **Voices has a column of its own**, the far right one the
                // inspector stack leaves empty: designing a voice is a long
                // list of sliders, and the lines go to whichever character is
                // selected on the stage beside it.
                slot(PanelId::Voices, Dock::RightOuter, 0, Dock::RightOuter),
                slot(PanelId::Commands, Dock::RightOuter, 1, Dock::RightOuter),
            ],
            locked: false,
            theme: crate::theme::Theme::default(),
            new_document: crate::new_document::DocumentSetup::default(),
            recovery_dirs: Vec::new(),
            hidden_property_sections: Vec::new(),
            // One tool column, its padding and the scroll bar — the strip is
            // Animate's narrow one, and the extra half-column of empty space
            // beside it was the first thing anybody noticed.
            left_width: TOOL_ROWS_WIDTH,
            right_width: 300.0,
            right_outer_width: 240.0,
            icon_strip: false,
            bottom_height: 170.0,
            frame_width: default_frame_width(),
            row_scale: default_row_scale(),
            timeline_options: true,
            row_scale_before_compact: None,
            layer_filter: crate::timeline_panel::LayerFilter::All,
            auto_tidy_layers: true,
            focus_folders: false,
            parenting_view: false,
            depth_view: false,
            rig: RigOptions::default(),
            pan_speed: default_pan_speed(),
            reshape_strength: default_reshape_strength(),
            auto_save: default_auto_save(),
            auto_keyframe: default_auto_keyframe(),
            frames_on_locked_layers: true,
            equal_layer_lengths: true,
            exports_at_once: default_exports_at_once(),
            brush_tips: crate::brush::BrushTips::default(),
            drawing_modes: crate::style::ToolDrawingModes::default(),
            protect_keyframes: false,
            protect_from_here: false,
            trace: buzz_scene::TraceOptions {
                soft_tones: true,
                optimize_after: true,
                even_lines: Some(0.0),
                ..buzz_scene::TraceOptions::default()
            },
            asset_thumbnail_edge: 0.0,
            keymap: std::collections::BTreeMap::new(),
            extra_keys: std::collections::BTreeMap::new(),
            script_keys: std::collections::BTreeMap::new(),
            speaker_cast: std::collections::BTreeMap::new(),
            act_while_talking: true,
            ai: AiSettings::default(),
            ui_scale: default_ui_scale(),
            reduce_motion: false,
            pasteboard: None,
            progress_window_pos: None,
        }
    }

    /// **Stage 4's new preset: four things on screen, everything else one
    /// click away in Window.**
    ///
    /// Built from [`Self::animate`] rather than from scratch, so nothing
    /// about a panel's identity — its shortcut, its `home` when revealed,
    /// its float size — has to be repeated or can drift out of step with the
    /// full layout. Only what Essentials actually shows or hides changes:
    /// Tools stays on the left, the one tab stack — Properties in front,
    /// Effects, Tool Options, Library, Assets and Cast riding along behind
    /// it — on the right at 300 px, Timeline keeps the bottom at 220 px, and
    /// every other panel moves to [`Dock::Hidden`] — kept, not deleted: its
    /// `home` is still wherever [`Self::animate`] would dock it, which is
    /// where Window opens it back to.
    pub fn essentials() -> Self {
        let mut workspace = Self::animate();
        workspace.name = "Essentials".into();

        // **Animate's Essentials**: Properties, Library and Assets as tabs in
        // the right column, Properties in front…
        for (order, (id, front)) in [(PanelId::Properties, true), (PanelId::Library, false), (PanelId::Assets, false)]
            .into_iter()
            .enumerate()
        {
            if let Some(slot) = workspace.slot_mut(id) {
                slot.dock = Dock::Right;
                slot.home = Dock::Right;
                slot.order = order as u32;
                slot.group = GROUP_ESSENTIALS_RIGHT;
                slot.selected = front;
                slot.collapsed = false;
            }
        }
        // …and beside it, down the right edge, a strip of icons, each opening
        // its panel: Color, Swatches and the rest, as Animate keeps Color,
        // Swatches, Transform, Align, Info and Layer Depth there.
        for (order, id) in ESSENTIALS_STRIP.into_iter().enumerate() {
            if let Some(slot) = workspace.slot_mut(id) {
                slot.dock = Dock::RightOuter;
                slot.home = Dock::RightOuter;
                slot.order = order as u32;
                // A section of its own each: one icon, one panel.
                slot.group = GROUP_ESSENTIALS_STRIP + order as GroupId;
                slot.selected = true;
                slot.collapsed = false;
            }
        }
        workspace.icon_strip = true;

        for id in PanelId::ALL {
            if matches!(id, PanelId::Tools | PanelId::Properties | PanelId::Library | PanelId::Assets | PanelId::Timeline)
                || ESSENTIALS_STRIP.contains(&id)
            {
                continue;
            }
            if let Some(slot) = workspace.slot_mut(id) {
                slot.dock = Dock::Hidden;
            }
        }

        workspace.right_width = 300.0;
        workspace.bottom_height = 220.0;
        // Every section still shows exactly one of its panels, and a
        // section nobody rolled up is not left rolled up — the same two
        // invariants `fill_gaps` protects a saved file with.
        workspace.mend_fronts();
        workspace.mend_collapse();
        workspace
    }

    /// **"Classic": today's shipped default, under the name Stage 4's
    /// Workspace submenu (Essentials, Animator, Classic, …) asks for
    /// alongside "Animator".**
    ///
    /// The plan names three presets in Window > Workspace but the Decision
    /// above it describes only two — Essentials and Animator — with no
    /// arrangement of Classic's own to distinguish it. Rather than invent a
    /// third layout nothing in the brief specifies, this is `Self::animate`
    /// again, under its own name: a deviation recorded here, not a design
    /// decided silently. Should the two ever need to differ, this is the one
    /// to change.
    pub fn classic() -> Self {
        let mut workspace = Self::animate();
        workspace.name = "Classic".into();
        workspace
    }

    /// Every panel on one side, in order.
    pub fn on(&self, dock: Dock) -> Vec<PanelId> {
        let mut found: Vec<&Slot> = self.slots.iter().filter(|s| s.dock == dock).collect();
        found.sort_by_key(|s| s.order);
        found.iter().map(|s| s.id).collect()
    }

    /// The sections on one side, in the order they are drawn down it.
    ///
    /// A section is a tab stack: every panel sharing this dock and a group.
    /// Sections are ordered by their earliest member, so grouping two panels
    /// puts the section where the first of them already was rather than
    /// shuffling the column.
    pub fn sections(&self, dock: Dock) -> Vec<Section> {
        let mut here: Vec<&Slot> = self.slots.iter().filter(|s| s.dock == dock).collect();
        here.sort_by_key(|s| s.order);

        let mut sections: Vec<Section> = Vec::new();
        for slot in here {
            match sections.iter_mut().find(|s| s.group == slot.group) {
                Some(section) => {
                    section.panels.push(slot.id);
                    if slot.selected {
                        section.front = slot.id;
                    }
                    // A section is rolled up if the layout says its front tab
                    // is; the two are kept in step by `set_collapsed`.
                    section.collapsed |= slot.collapsed && slot.selected;
                }
                None => sections.push(Section {
                    group: slot.group,
                    panels: vec![slot.id],
                    front: slot.id,
                    collapsed: slot.collapsed,
                }),
            }
        }

        // A file that names no front tab, or several, still has to draw one.
        for section in &mut sections {
            if !section.panels.contains(&section.front) {
                section.front = section.panels[0];
            }
            section.collapsed = self.slot(section.front).is_some_and(|slot| slot.collapsed);
        }
        sections
    }

    /// Is there anything docked on this side at all?
    fn occupied(&self, dock: Dock) -> bool {
        self.slots.iter().any(|slot| slot.dock == dock)
    }

    /// **The left column holds the tool strip and nothing else**, open, in a
    /// section of its own: drawn with slim frames and a header that is only
    /// its "..." menu, so it may be as narrow as [`TOOLS_ONLY_LEFT_MIN`].
    pub fn left_is_tools_only(&self) -> bool {
        let sections = self.sections(Dock::Left);
        sections.len() == 1 && sections[0].panels == [PanelId::Tools] && !sections[0].collapsed
    }

    /// The narrowest the left column may be drawn: one tool button and slim
    /// frames when it is the tool strip alone, [`LEFT_WIDTH_FLOOR`] otherwise.
    pub fn left_floor(&self) -> f32 {
        if self.left_is_tools_only() { TOOLS_ONLY_LEFT_MIN } else { LEFT_WIDTH_FLOOR }
    }

    /// What each column asks for, before the window has had its say. A side
    /// with nothing docked on it asks for nothing.
    fn wanted_widths(&self) -> ColumnWidths {
        ColumnWidths {
            left: if self.occupied(Dock::Left) {
                self.left_width.max(self.left_floor())
            } else {
                0.0
            },
            right: if self.occupied(Dock::Right) {
                self.right_width
            } else {
                0.0
            },
            right_outer: if !self.occupied(Dock::RightOuter) {
                0.0
            } else if self.icon_strip {
                ICON_STRIP_WIDTH
            } else {
                self.right_outer_width
            },
        }
    }

    /// The narrowest each column may be drawn.
    fn floor_widths(&self) -> ColumnWidths {
        ColumnWidths {
            left: self.left_floor(),
            right: *COLUMN_WIDTH_RANGE.start(),
            right_outer: if self.icon_strip { ICON_STRIP_WIDTH } else { *COLUMN_WIDTH_RANGE.start() },
        }
    }

    /// The widths to lay the columns out at in `available` points of window.
    ///
    /// Call this rather than reading `left_width` and friends directly: those
    /// are what the user dragged to, and on a window too narrow to hold them
    /// all, drawing them at those widths puts one column on top of another.
    /// See [`fit_columns`].
    pub fn column_widths(&self, available: f32) -> ColumnWidths {
        self.column_widths_dragging(available, None)
    }

    /// [`column_widths`](Self::column_widths), told which boundary the user
    /// currently has hold of so that column keeps the width it was dragged to.
    pub fn column_widths_dragging(&self, available: f32, dragging: Option<Dock>) -> ColumnWidths {
        fit_columns_keeping(
            available,
            self.wanted_widths(),
            self.floor_widths(),
            dragging,
        )
    }

    /// Take the widths the window forced and make them the layout's own.
    ///
    /// Called when a boundary is let go. During the drag the columns beyond it
    /// are squeezed for the display only, and the numbers behind them still say
    /// what they were before — which is fine until the drag ends and the fit is
    /// recomputed without a column to favour, at which point the space is
    /// shared out afresh and the boundary springs away from where it was
    /// dropped. Writing the fit back is what makes a drag *land*.
    pub fn commit_column_widths(&mut self, available: f32, dragged: Option<Dock>) {
        let fitted = self.column_widths_dragging(available, dragged);
        if self.occupied(Dock::Left) {
            self.left_width = clamp_to(fitted.left, LEFT_WIDTH_RANGE);
        }
        if self.occupied(Dock::Right) {
            self.right_width = clamp_to(fitted.right, COLUMN_WIDTH_RANGE);
        }
        // An icon strip's width is fixed; the column keeps the width it will
        // have again as a column.
        if self.occupied(Dock::RightOuter) && !self.icon_strip {
            self.right_outer_width = clamp_to(fitted.right_outer, COLUMN_WIDTH_RANGE);
        }
    }

    /// The widest one column may be dragged to and still leave its neighbours
    /// their minimum and the stage its own.
    ///
    /// Dragging a boundary squeezes the columns beyond it — that is what
    /// [`column_widths`](Self::column_widths) is for — but once they are at
    /// their floors the drag has to stop, or the stored width runs away past
    /// anything the window can show and dragging back does nothing until it
    /// has caught up.
    pub fn column_cap(&self, dock: Dock, available: f32) -> f32 {
        let wanted = self.wanted_widths();
        let floor = self.floor_widths();
        let others = match dock {
            Dock::Left => {
                (if wanted.right > 0.0 { floor.right } else { 0.0 })
                    + (if wanted.right_outer > 0.0 {
                        floor.right_outer
                    } else {
                        0.0
                    })
            }
            Dock::Right => {
                (if wanted.left > 0.0 { floor.left } else { 0.0 })
                    + (if wanted.right_outer > 0.0 {
                        floor.right_outer
                    } else {
                        0.0
                    })
            }
            Dock::RightOuter => {
                (if wanted.left > 0.0 { floor.left } else { 0.0 })
                    + (if wanted.right > 0.0 { floor.right } else { 0.0 })
            }
            _ => 0.0,
        };
        let own_floor = match dock {
            Dock::Left => floor.left,
            _ => floor.right,
        };
        (available - MIN_STAGE_WIDTH - others).max(own_floor)
    }

    /// The section a panel belongs to, if it is on screen.
    pub fn section_of(&self, id: PanelId) -> Option<Section> {
        let dock = self.slot(id)?.dock;
        self.sections(dock)
            .into_iter()
            .find(|s| s.panels.contains(&id))
    }

    /// Bring a panel to the front of its section.
    ///
    /// Allowed while the layout is locked, for the same reason opening and
    /// closing a panel is: locking is about where things are, and clicking a
    /// tab does not move anything.
    pub fn select_tab(&mut self, id: PanelId) {
        let Some(slot) = self.slot(id).copied() else {
            return;
        };
        // Whatever the outgoing front tab's roll-up state was, the section
        // keeps it — clicking a tab should not silently unroll the section, and
        // should not roll it up either.
        let collapsed = self
            .sections(slot.dock)
            .into_iter()
            .find(|s| s.group == slot.group)
            .is_some_and(|s| s.collapsed);

        for other in &mut self.slots {
            if other.dock == slot.dock && other.group == slot.group {
                other.selected = other.id == id;
                other.collapsed = collapsed;
            }
        }
    }

    /// Put `id` into `target`'s section, as the tab after it.
    ///
    /// The moved panel comes to the front, because a tab you have just asked
    /// for and cannot see is indistinguishable from one that did not move.
    pub fn group_with(&mut self, id: PanelId, target: PanelId) {
        if self.locked || id == target {
            return;
        }
        let Some(target_slot) = self.slot(target).copied() else {
            return;
        };
        if target_slot.dock == Dock::Hidden {
            return;
        }

        // Everything after the target on that side shuffles down one, so the
        // newcomer has a place in the tab order rather than sharing one.
        for slot in &mut self.slots {
            if slot.dock == target_slot.dock && slot.order > target_slot.order {
                slot.order += 1;
            }
        }
        if let Some(slot) = self.slot_mut(id) {
            slot.dock = target_slot.dock;
            slot.home = target_slot.dock;
            slot.group = target_slot.group;
            slot.order = target_slot.order + 1;
        }
        self.select_tab(id);
    }

    /// Take a panel out of its section into one of its own, directly below.
    pub fn ungroup(&mut self, id: PanelId) {
        if self.locked {
            return;
        }
        let Some(slot) = self.slot(id).copied() else {
            return;
        };
        // A panel already alone in its section has nothing to leave.
        if !self
            .slots
            .iter()
            .any(|s| s.dock == slot.dock && s.group == slot.group && s.id != id)
        {
            return;
        }

        let group = self.next_group(slot.dock);
        if let Some(slot) = self.slot_mut(id) {
            slot.group = group;
            slot.selected = true;
            slot.collapsed = false;
        }
        // The section it left needs a front tab again.
        self.mend_fronts();
    }

    /// Make every panel in a section agree about whether it is rolled up.
    ///
    /// The flag is per panel because that is what a saved layout can express,
    /// but what it *means* is a property of the section — so a file where two
    /// tabs of one stack disagree is mended to whatever the front tab says.
    fn mend_collapse(&mut self) {
        let states: Vec<(Dock, GroupId, bool)> = self
            .slots
            .iter()
            .filter(|s| s.selected)
            .map(|s| (s.dock, s.group, s.collapsed))
            .collect();
        for (dock, group, collapsed) in states {
            for slot in &mut self.slots {
                if slot.dock == dock && slot.group == group {
                    slot.collapsed = collapsed;
                }
            }
        }
    }

    /// A group number nothing on this side is using.
    fn next_group(&self, dock: Dock) -> GroupId {
        self.slots
            .iter()
            .filter(|s| s.dock == dock)
            .map(|s| s.group + 1)
            .max()
            .unwrap_or(0)
    }

    /// Make sure every section has exactly one front tab.
    ///
    /// Called after anything that can leave a section without one — a panel
    /// ungrouped, hidden, or moved to another side.
    fn mend_fronts(&mut self) {
        let keys: Vec<(Dock, GroupId)> = {
            let mut keys: Vec<(Dock, GroupId)> =
                self.slots.iter().map(|s| (s.dock, s.group)).collect();
            keys.sort();
            keys.dedup();
            keys
        };
        for (dock, group) in keys {
            if dock == Dock::Hidden {
                continue;
            }
            let mut members: Vec<(u32, PanelId, bool)> = self
                .slots
                .iter()
                .filter(|s| s.dock == dock && s.group == group)
                .map(|s| (s.order, s.id, s.selected))
                .collect();
            members.sort();
            if members.is_empty() || members.iter().filter(|(_, _, front)| *front).count() == 1 {
                continue;
            }
            let front = members[0].1;
            for slot in &mut self.slots {
                if slot.dock == dock && slot.group == group {
                    slot.selected = slot.id == front;
                }
            }
        }
    }

    /// Note that documents live here, for crash recovery to look at later.
    pub fn remember_directory(&mut self, directory: impl Into<std::path::PathBuf>) {
        /// Enough to cover the projects somebody is actually moving between.
        const KEEP: usize = 8;

        let directory = directory.into();
        if directory.as_os_str().is_empty() {
            return;
        }
        self.recovery_dirs.retain(|d| *d != directory);
        self.recovery_dirs.insert(0, directory);
        self.recovery_dirs.truncate(KEEP);
    }

    pub fn slot(&self, id: PanelId) -> Option<&Slot> {
        self.slots.iter().find(|s| s.id == id)
    }

    pub fn slot_mut(&mut self, id: PanelId) -> Option<&mut Slot> {
        self.slots.iter_mut().find(|s| s.id == id)
    }

    pub fn dock_of(&self, id: PanelId) -> Dock {
        self.slot(id).map(|s| s.dock).unwrap_or(Dock::Hidden)
    }

    pub fn is_open(&self, id: PanelId) -> bool {
        self.dock_of(id) != Dock::Hidden
    }

    /// **Put a panel back where the default arrangement has it** — its dock,
    /// its row, and its section — making room as `fill_gaps` does.
    ///
    /// Distinct from [`Self::move_to`], which is the call for a *user* dragging
    /// a panel somewhere and rightly appends to the end of a column in a
    /// section of its own. That is the wrong answer for "show me this panel":
    /// the end of a long column is below the fold, which looks exactly like
    /// nothing happening.
    pub fn restore_default_place(&mut self, id: PanelId) {
        if self.locked {
            return;
        }
        let defaults = Self::animate();
        let Some(default) = defaults.slot(id).copied() else {
            return;
        };
        // Make room at the row the default gives it, exactly as `fill_gaps`
        // does for a panel arriving for the first time.
        for existing in &mut self.slots {
            if existing.id != id && existing.dock == default.dock && existing.order >= default.order
            {
                existing.order += 1;
            }
        }
        match self.slot_mut(id) {
            Some(slot) => {
                slot.dock = default.dock;
                slot.home = default.home;
                slot.order = default.order;
                slot.group = default.group;
                slot.collapsed = default.collapsed;
            }
            None => self.slots.push(default),
        }
        // The section it has just joined shows it.
        self.select_tab(id);
    }

    /// **Show a panel**: open it where it belongs, bring its tab to the front,
    /// and unroll the section it is in.
    ///
    /// What a menu item naming a panel owes the user. Each of the four steps
    /// covers a way the panel can be out of sight, and a command that skips any
    /// of them can leave the user looking at an unchanged screen.
    pub fn reveal(&mut self, id: PanelId) {
        if !self.is_open(id) {
            self.restore_default_place(id);
        }
        // A panel the default arrangement keeps closed (Tasks, the AI panel)
        // is still hidden after that: open it at its home, the way Window's
        // own toggle does.
        if !self.is_open(id) && !self.locked {
            self.toggle(id);
        }
        self.select_tab(id);
        // Selecting a tab deliberately leaves a rolled-up section rolled up —
        // right for clicking a tab, wrong for a menu item, which has no other
        // way to show you anything.
        self.set_collapsed(id, false);
        // **And it goes to the top of its column**, lit up. Asked for in as
        // many words: whatever is chosen from a menu should be the first thing
        // in the column and obviously the thing that just arrived, rather
        // than somewhere down a scroll with nothing to mark it out.
        self.raise_to_top(id);
        self.scroll_to = Some(id);
        self.highlight = Some(id);
    }

    /// **Put a panel's section at the top of its column.**
    ///
    /// The whole section moves, tabs and all, and everything else on that side
    /// keeps its order below it. A floating or hidden panel has no column to
    /// be top of, and a locked layout is left as it is.
    pub fn raise_to_top(&mut self, id: PanelId) {
        if self.locked {
            return;
        }
        let Some(slot) = self.slot(id).copied() else {
            return;
        };
        if !slot.dock.is_docked() {
            return;
        }
        let (mine, rest): (Vec<PanelId>, Vec<PanelId>) = self
            .on(slot.dock)
            .into_iter()
            .partition(|p| self.slot(*p).is_some_and(|s| s.group == slot.group));
        for (order, panel) in mine.into_iter().chain(rest).enumerate() {
            if let Some(s) = self.slot_mut(panel) {
                s.order = order as u32;
            }
        }
    }

    /// **Dock a panel in a column at a chosen place** — in a section of its
    /// own, directly above the section `before`, or at the bottom when there
    /// is none.
    ///
    /// What dropping a dragged panel into the gap between two sections means.
    /// [`Self::move_to`] alone appends to the end of the column, which is the
    /// right answer for a menu item and the wrong one for a pointer that was
    /// released at a particular place.
    pub fn dock_at(&mut self, id: PanelId, dock: Dock, before: Option<GroupId>) {
        if self.locked || !dock.is_docked() {
            return;
        }
        self.move_to(id, dock);
        let Some(before) = before else {
            return;
        };
        let mut side = self.on(dock);
        side.retain(|p| *p != id);
        let at = side
            .iter()
            .position(|p| self.slot(*p).is_some_and(|s| s.group == before))
            .unwrap_or(side.len());
        side.insert(at, id);
        for (order, panel) in side.into_iter().enumerate() {
            if let Some(s) = self.slot_mut(panel) {
                s.order = order as u32;
            }
        }
    }

    /// **Float a panel at a point on the screen** — where it was dropped.
    ///
    /// A panel already floating stays in its window, which moves there.
    pub fn float_at(&mut self, id: PanelId, pos: (f32, f32)) {
        if self.locked {
            return;
        }
        if self.dock_of(id) != Dock::Float {
            self.move_to(id, Dock::Float);
        }
        if let Some(slot) = self.slot_mut(id) {
            slot.float_pos = pos;
        }
    }

    /// Move a panel to a side, putting it at the end of whatever is there.
    ///
    /// Does nothing while the layout is locked — that is what locking is for,
    /// and refusing here means every route to a move is covered rather than
    /// each caller having to remember.
    pub fn move_to(&mut self, id: PanelId, dock: Dock) {
        if self.locked {
            return;
        }
        let next = self
            .slots
            .iter()
            .filter(|s| s.dock == dock && s.id != id)
            .map(|s| s.order + 1)
            .max()
            .unwrap_or(0);
        // **A panel sent to another side arrives in a section of its own.**
        // Joining whatever section happened to carry the same group number
        // over there would group two panels that nobody asked to group, and
        // the second one would vanish behind the first's tab.
        let group = self.next_group(dock);
        if let Some(slot) = self.slot_mut(id) {
            slot.dock = dock;
            slot.order = next;
            slot.group = group;
            slot.selected = true;
            // Somewhere it can be seen is somewhere it can come back to.
            if dock != Dock::Hidden {
                slot.home = dock;
            }
        }
        // The section it left may have lost its front tab.
        self.mend_fronts();
    }

    /// Every panel sharing `id`'s dock and group, in tab order — the whole
    /// tab stack `id` sits in, not just `id` itself. A hidden panel has no
    /// section to speak of, so it is alone.
    pub fn section_members(&self, id: PanelId) -> Vec<PanelId> {
        let Some(slot) = self.slot(id) else {
            return vec![id];
        };
        if slot.dock == Dock::Hidden {
            return vec![id];
        }
        let dock = slot.dock;
        let group = slot.group;
        let mut members: Vec<&Slot> = self
            .slots
            .iter()
            .filter(|s| s.dock == dock && s.group == group)
            .collect();
        members.sort_by_key(|s| s.order);
        members.iter().map(|s| s.id).collect()
    }

    /// The front tab of `id`'s section, before any of the section-level moves
    /// below rearrange it. Used so a whole-section move can put the same tab
    /// back in front afterwards.
    fn front_before_move(&self, id: PanelId) -> PanelId {
        match self.slot(id) {
            Some(slot) if slot.dock != Dock::Hidden => {
                self.section_of(id).map(|s| s.front).unwrap_or(id)
            }
            _ => id,
        }
    }

    /// **Move a whole section to a side** — every tab it carries, not just the
    /// one the caller named. The section keeps its tab order and whichever tab
    /// was showing stays showing.
    pub fn move_section(&mut self, id: PanelId, dock: Dock) {
        if self.locked {
            return;
        }
        let members = self.section_members(id);
        let Some(&first) = members.first() else {
            return;
        };
        let original_front = self.front_before_move(id);

        self.move_to(first, dock);
        let mut previous = first;
        for &member in members.iter().skip(1) {
            self.group_with(member, previous);
            previous = member;
        }
        self.select_tab(original_front);
    }

    /// **Float a whole section at a point on the screen**, as one window
    /// rather than one per tab.
    pub fn float_section_at(&mut self, id: PanelId, pos: (f32, f32)) {
        if self.locked {
            return;
        }
        let members = self.section_members(id);
        let Some(&first) = members.first() else {
            return;
        };
        let original_front = self.front_before_move(id);

        self.float_at(first, pos);
        let size = self
            .slot(first)
            .map(|s| s.float_size)
            .unwrap_or((300.0, 380.0));
        let mut previous = first;
        for &member in members.iter().skip(1) {
            self.group_with(member, previous);
            previous = member;
        }
        for &member in &members {
            if let Some(slot) = self.slot_mut(member) {
                slot.float_pos = pos;
                slot.float_size = size;
            }
        }
        self.select_tab(original_front);
    }

    /// **Dock a whole section in a column at a chosen place**, the
    /// section-level counterpart to [`Self::dock_at`].
    pub fn dock_section_at(&mut self, id: PanelId, dock: Dock, before: Option<GroupId>) {
        if self.locked || !dock.is_docked() {
            return;
        }
        let members = self.section_members(id);
        let Some(&first) = members.first() else {
            return;
        };
        let original_front = self.front_before_move(id);

        self.dock_at(first, dock, before);
        let mut previous = first;
        for &member in members.iter().skip(1) {
            self.group_with(member, previous);
            previous = member;
        }
        self.select_tab(original_front);
    }

    /// **Tab a whole section in with `target`'s section**, every member
    /// chained in after it in order, then the same tab restored to the front.
    pub fn group_section_with(&mut self, id: PanelId, target: PanelId) {
        if self.locked || id == target {
            return;
        }
        let members = self.section_members(id);
        let original_front = self.front_before_move(id);

        let mut previous = target;
        for &member in &members {
            self.group_with(member, previous);
            previous = member;
        }
        self.select_tab(original_front);
    }

    /// Show a hidden panel, or hide a shown one.
    ///
    /// Allowed while locked: a locked *layout* is about where things are, and
    /// an animator still needs to open the Actions panel and close it again.
    /// Roll a section up to its tab strip, or open it again.
    ///
    /// Whole sections, not single tabs: what is rolled up is the *body* below
    /// the tabs, and there is only one of those however many tabs sit above it.
    pub fn toggle_collapsed(&mut self, id: PanelId) {
        let collapsed = self.is_collapsed(id);
        self.set_collapsed(id, !collapsed);
    }

    /// Roll a section up or open it, whichever is asked for.
    pub fn set_collapsed(&mut self, id: PanelId, collapsed: bool) {
        let Some(slot) = self.slot(id).copied() else {
            return;
        };
        for other in &mut self.slots {
            if other.dock == slot.dock && other.group == slot.group {
                other.collapsed = collapsed;
            }
        }
    }

    /// Is the section this panel is in rolled up to its tabs?
    pub fn is_collapsed(&self, id: PanelId) -> bool {
        self.slot(id).is_some_and(|s| s.collapsed)
    }

    pub fn toggle(&mut self, id: PanelId) {
        let hidden = self.dock_of(id) == Dock::Hidden;
        let locked = self.locked;
        self.locked = false;
        self.move_to(
            id,
            if hidden {
                self.default_dock(id)
            } else {
                Dock::Hidden
            },
        );
        self.locked = locked;
    }

    /// Where a panel goes when it is reopened: the last side it was on, or
    /// the one the default workspace gives it.
    fn default_dock(&self, id: PanelId) -> Dock {
        self.slot(id)
            .map(|s| s.home)
            .filter(|d| *d != Dock::Hidden)
            .unwrap_or(Dock::Float)
    }

    /// Move a panel up or down its own side.
    pub fn reorder(&mut self, id: PanelId, delta: i32) {
        if self.locked {
            return;
        }
        let Some(slot) = self.slot(id).copied() else {
            return;
        };
        let mut side = self.on(slot.dock);
        let Some(index) = side.iter().position(|p| *p == id) else {
            return;
        };
        let to = index as i32 + delta;
        if to < 0 || to as usize >= side.len() {
            return;
        }
        side.swap(index, to as usize);
        for (order, panel) in side.into_iter().enumerate() {
            if let Some(slot) = self.slot_mut(panel) {
                slot.order = order as u32;
            }
        }
    }

    /// Every panel this build knows, whether or not the saved layout mentioned
    /// it.
    ///
    /// A workspace saved by an older build has no slot for a panel added since,
    /// and that panel would be invisible with no way to reach it. Filling the
    /// gaps on load is what stops a new feature being lost behind an old
    /// layout — which is exactly the sort of thing nobody tests until a user
    /// reports that a panel "does not exist".
    pub fn fill_gaps(&mut self) {
        let defaults = Self::animate();
        // Only migrate the untouched shipped geometry. A user's moved or
        // regrouped panels must remain exactly where they put them.
        let adopt_effects_front =
            self.version < VERSION_EFFECTS_FRONT && self.legacy_default_shape();
        // Unlike the earlier migrations, this one deliberately compares the
        // whole saved layout state.  A user who merely chose another tab or
        // rolled a section up has customised their workspace just as surely as
        // one who moved a dock; neither should be reset by a new default.
        let adopt_compact_right = self.version < VERSION_COMPACT_RIGHT
            && self.untouched_compact_legacy_layout();
        // Narrower than the two above: only the three panels' own corner of
        // the layout has to still be untouched, not the whole arrangement,
        // because the migration itself only reaches into that corner.
        let adopt_properties_stack = self.version < VERSION_PROPERTIES_STACK
            && self.untouched_assets_outer_group();

        // A layout from before panels could be rolled up: adopt which ones
        // start rolled, once. Everything else the user arranged is left alone
        // — their docks, their widths, their order.
        if self.version < VERSION_ROLL_UPS {
            for slot in &mut self.slots {
                if let Some(default) = defaults.slot(slot.id) {
                    slot.collapsed = default.collapsed;
                }
            }
        }

        // **A layout from before panels could be grouped.**
        //
        // `group` defaults to zero, and zero for every panel means *one
        // section holding all of them* — a column that draws a single tab
        // strip and one panel, with everything else apparently gone. So the
        // migration is not optional and cannot be left to serde's default:
        // every saved slot takes the grouping the default arrangement gives
        // it, which puts the five occasional panels in one section and the
        // Library with the Assets panel, and leaves every other panel alone in
        // its own.
        if self.version < VERSION_TAB_GROUPS {
            for slot in &mut self.slots {
                match defaults.slot(slot.id) {
                    // Still where the default workspace put it: take the
                    // default grouping, tabs and all — including whether the
                    // section starts rolled up.
                    //
                    // The roll-up has to come across with the grouping or the
                    // migration produces the one state a tabbed section must
                    // never be in: five panels behind a strip of tabs, rolled
                    // up, showing nothing. The five that start grouped are
                    // exactly the five that used to start rolled up, so a file
                    // from the last build has them all `collapsed: true`.
                    Some(default) if default.dock == slot.dock => {
                        slot.group = default.group;
                        slot.selected = default.selected;
                        slot.collapsed = default.collapsed;
                    }
                    // Moved somewhere of their own: a section to itself, which
                    // is exactly what it was before groups existed.
                    _ => {
                        slot.group = slot.order;
                        slot.selected = true;
                    }
                }
            }
        }
        // **Put the Story panel back where the arrangement has it**, once.
        // See `VERSION_STORY_PLACED`.
        if self.version < VERSION_STORY_PLACED {
            self.restore_default_place(PanelId::Story);
        }
        if adopt_effects_front {
            for slot in &mut self.slots {
                if let Some(default) = defaults.slot(slot.id) {
                    slot.group = default.group;
                    slot.selected = default.selected;
                    slot.collapsed = default.collapsed;
                }
            }
        }
        if adopt_compact_right {
            self.slots = defaults.slots.clone();
        }
        // **Library, Assets and Cast fold into Properties' tab stack.** Only
        // once, and only for the corner `untouched_assets_outer_group`
        // checked above — if `adopt_compact_right` already replaced the
        // whole layout, that corner is the new shape already and the guard
        // below (still `Dock::RightOuter`) quietly does nothing.
        if adopt_properties_stack
            && let Some(target_group) = self.slot(PanelId::Properties).map(|s| s.group)
        {
            let mut next_order = self
                .slots
                .iter()
                .filter(|s| s.dock == Dock::Right && s.group == target_group)
                .map(|s| s.order)
                .max()
                .map_or(0, |order| order + 1);
            for id in [PanelId::Library, PanelId::Assets, PanelId::Cast] {
                if let Some(slot) = self.slot_mut(id)
                    && slot.dock == Dock::RightOuter
                {
                    slot.dock = Dock::Right;
                    slot.home = Dock::Right;
                    slot.group = target_group;
                    slot.order = next_order;
                    slot.selected = false;
                    slot.collapsed = false;
                    next_order += 1;
                }
            }
        }
        // **A layout from before the Sequence panel existed** gets it added
        // hidden rather than suddenly showing a tab beside the Timeline it
        // never asked for. Only for a file that does not have it at all —
        // once it has been opened once, a user's own choice to hide, move or
        // show it is never touched again. See
        // `docs/SEQUENCE_SETUPS_PLAN.md` S5.
        if self.version < VERSION_SEQUENCE_PANEL && self.slot(PanelId::Sequence).is_none() {
            let order = self
                .slots
                .iter()
                .filter(|s| s.dock == Dock::Hidden)
                .map(|s| s.order)
                .max()
                .map_or(0, |o| o + 1);
            self.slots.push(Slot {
                id: PanelId::Sequence,
                dock: Dock::Hidden,
                home: Dock::Bottom,
                order,
                float_pos: (320.0 + order as f32 * 24.0, 140.0 + order as f32 * 24.0),
                float_size: (300.0, 380.0),
                collapsed: false,
                group: order,
                selected: false,
            });
        }
        // **Color and Swatches fold into the inspector's tab stack**, once.
        // See `VERSION_PALETTE_IN_INSPECTOR`.
        if self.version < VERSION_PALETTE_IN_INSPECTOR {
            self.fold_palette_into_inspector();
        }
        self.version = LAYOUT_VERSION;

        for id in PanelId::ALL {
            if self.slot(id).is_none()
                && let Some(found) = defaults.slot(id)
            {
                let mut slot = *found;
                // **A panel manufactured from the default arrives in a
                // section of its own.** Copying the default's `group`
                // verbatim would tab it in behind whatever front tab is
                // already there in a fresh install's grouping — at the exact
                // spot the user is looking — which is indistinguishable from
                // the panel not existing. A group nothing else on this side
                // is using keeps it visible.
                slot.group = self.next_group(slot.dock);
                // **Room is made at the position the default gives it**, not
                // left to the end of the column.
                //
                // Sections are sorted by `order`, and that sort is stable, so a
                // new slot appended with an order it *ties* on lands after the
                // panel it was meant to sit above — below the fold, in a column
                // the user then has to scroll to discover a panel they were
                // never told about. Tool Options ties with Properties, sits
                // under a tall panel, and was invisible on a real layout
                // despite being present, open and correct in the file.
                //
                // Pushing the rest of the dock down by one preserves every
                // relative position the user arranged and costs nothing to the
                // groups, which are keyed by `group` rather than by `order`.
                //
                // A panel whose *default* group is still on this side (its
                // groupmates survived the older file, only this one member
                // was missing) is anchored on that group's front tab rather
                // than on its own raw default order: it used to live there,
                // and arriving one row above the tab a user already has open
                // reads as "this came back", not as a row shuffled in from
                // wherever the numbers happened to land it.
                let anchor = self
                    .slots
                    .iter()
                    .find(|s| s.dock == slot.dock && s.group == found.group && s.selected)
                    .map_or(slot.order, |s| s.order);
                for existing in &mut self.slots {
                    if existing.dock == slot.dock && existing.order >= anchor {
                        existing.order += 1;
                    }
                }
                slot.order = anchor;
                self.slots.push(slot);
            }
        }
        // And drop anything unrecognised, which is what a *newer* build's
        // layout looks like from here.
        self.slots.retain(|s| PanelId::ALL.contains(&s.id));

        // **Every column is renumbered so no two panels share a place.**
        //
        // `sections` sorts by `order`, and that sort is stable, so two panels
        // holding the same number come out in whatever order the *file* happens
        // to list them — which is not a decision anybody made. Tool Options tied
        // with Properties on a real layout, lost the tie to file order, and was
        // drawn below a panel tall enough to push it off the bottom of the
        // column: present, open, correct in the file, and invisible.
        //
        // Ties break towards the default arrangement, so the answer is the one
        // the layout was designed with rather than an accident of which line
        // came first. Everything else keeps the order the user put it in, and
        // the numbers come out contiguous, which is what `reorder` assumes.
        for dock in Dock::COLUMNS {
            let mut here: Vec<usize> = self
                .slots
                .iter()
                .enumerate()
                .filter(|(_, slot)| slot.dock == dock)
                .map(|(i, _)| i)
                .collect();
            here.sort_by_key(|&i| {
                let slot = &self.slots[i];
                let designed = defaults.slot(slot.id).map_or(u32::MAX, |d| d.order);
                (slot.order, designed)
            });
            for (place, i) in here.into_iter().enumerate() {
                self.slots[i].order = place as u32;
            }
        }

        // A hand-edited or half-migrated file must still show a panel in every
        // section rather than an empty body under a tab strip.
        self.mend_fronts();
        self.mend_collapse();

        // Sizes from a corrupt file must not collapse the window — and a
        // column dragged narrower than its contents by an earlier build is
        // brought back to a width its panels fit in, which is the whole point
        // of having a minimum at all.
        self.left_width = clamp_to(self.left_width, LEFT_WIDTH_RANGE);
        self.right_width = clamp_to(self.right_width, COLUMN_WIDTH_RANGE);
        self.right_outer_width = clamp_to(self.right_outer_width, COLUMN_WIDTH_RANGE);
        self.bottom_height = clamp_to(self.bottom_height, BOTTOM_HEIGHT_RANGE);
    }

    /// Tab Color and Swatches in with Properties, straight after its Tool
    /// Options tab — but only while they are still the pair the last default
    /// left them: the two of them alone in one section on Properties' side.
    /// Moved, split up or tabbed with anything else, they are where the user
    /// put them and stay there.
    fn fold_palette_into_inspector(&mut self) {
        let (Some(props), Some(color), Some(swatches)) = (
            self.slot(PanelId::Properties).copied(),
            self.slot(PanelId::Color).copied(),
            self.slot(PanelId::Swatches).copied(),
        ) else {
            return;
        };
        let dock = props.dock;
        let untouched = dock.is_docked()
            && color.dock == dock
            && swatches.dock == dock
            && color.group == swatches.group
            && color.group != props.group
            && self
                .slots
                .iter()
                .filter(|s| s.dock == dock && s.group == color.group)
                .count()
                == 2;
        if !untouched {
            return;
        }
        // Tabs follow `order`, so the column is renumbered with the pair
        // straight after the inspector's Tool Options tab, or after its last
        // tab where Tool Options has gone elsewhere. Everything else keeps its
        // place relative to everything else.
        let in_inspector =
            |workspace: &Self, id: PanelId| workspace.slot(id).is_some_and(|s| s.group == props.group);
        let mut column: Vec<PanelId> = self
            .on(dock)
            .into_iter()
            .filter(|id| !matches!(id, PanelId::Color | PanelId::Swatches))
            .collect();
        let after = column
            .iter()
            .position(|id| *id == PanelId::ToolOptions && in_inspector(self, *id))
            .or_else(|| column.iter().rposition(|id| in_inspector(self, *id)))
            .map_or(column.len(), |at| at + 1);
        column.splice(after..after, [PanelId::Color, PanelId::Swatches]);
        for (order, id) in column.into_iter().enumerate() {
            if let Some(slot) = self.slot_mut(id) {
                slot.order = order as u32;
            }
        }
        for id in [PanelId::Color, PanelId::Swatches] {
            if let Some(slot) = self.slot_mut(id) {
                slot.group = props.group;
                slot.home = props.home;
                slot.selected = false;
                slot.collapsed = props.collapsed;
            }
        }
    }

    /// Whether a saved layout still has the old untouched default geometry.
    /// Group zero is accepted for files written before tab groups existed;
    /// otherwise the utility and asset relationships must still be intact.
    fn legacy_default_shape(&self) -> bool {
        let expected = [
            (PanelId::Tools, Dock::Left, 0),
            (PanelId::Layers, Dock::Right, 0),
            (PanelId::ToolOptions, Dock::Right, 1),
            (PanelId::Properties, Dock::Right, 2),
            (PanelId::Color, Dock::Right, 3),
            (PanelId::Swatches, Dock::Right, 4),
            (PanelId::Story, Dock::Right, 5),
            (PanelId::Depth, Dock::Right, 6),
            (PanelId::Rig, Dock::Right, 7),
            (PanelId::Filters, Dock::Right, 8),
            (PanelId::Lighting, Dock::Right, 9),
            (PanelId::Sound, Dock::Right, 10),
            (PanelId::Library, Dock::RightOuter, 0),
            (PanelId::Assets, Dock::RightOuter, 1),
            (PanelId::Cast, Dock::RightOuter, 2),
            (PanelId::Timeline, Dock::Bottom, 0),
            (PanelId::Actions, Dock::Hidden, 1),
            (PanelId::Tasks, Dock::Hidden, 2),
            (PanelId::MotionEditor, Dock::Hidden, 3),
        ];
        if self.slots.len() != expected.len()
            || expected.iter().any(|(id, dock, order)| {
                self.slot(*id)
                    .is_none_or(|slot| slot.dock != *dock || slot.order != *order)
            })
        {
            return false;
        }
        let utility_group = self.slot(PanelId::Filters).map(|s| s.group).unwrap();
        let assets_group = self.slot(PanelId::Library).map(|s| s.group).unwrap();
        let groups_zero = self.slots.iter().all(|slot| slot.group == 0);
        let utility_intact = [
            PanelId::Story,
            PanelId::Depth,
            PanelId::Rig,
            PanelId::Lighting,
            PanelId::Sound,
        ]
        .iter()
        .all(|id| {
            self.slot(*id)
                .is_some_and(|slot| slot.group == utility_group)
        });
        let assets_intact = [PanelId::Assets, PanelId::Cast].iter().all(|id| {
            self.slot(*id)
                .is_some_and(|slot| slot.group == assets_group)
        });
        groups_zero || (utility_intact && assets_intact)
    }

    /// The complete version-4 shipped layout.  This is intentionally stricter
    /// than `legacy_default_shape`: its purpose is to distinguish a genuinely
    /// untouched workspace from one customised only through tabs, collapse
    /// state, grouping, dimensions, or a floating panel rectangle.
    fn untouched_compact_legacy_layout(&self) -> bool {
        const EXPECTED: &[(PanelId, Dock, Dock, u32, GroupId, bool, bool)] = &[
            (PanelId::Tools, Dock::Left, Dock::Left, 0, 0, true, false),
            (PanelId::Layers, Dock::Right, Dock::Right, 0, 0, true, false),
            (PanelId::ToolOptions, Dock::Right, Dock::Right, 1, GROUP_INSPECTOR, false, false),
            (PanelId::Properties, Dock::Right, Dock::Right, 2, GROUP_INSPECTOR, true, false),
            (PanelId::Color, Dock::Right, Dock::Right, 3, GROUP_PALETTE, true, false),
            (PanelId::Swatches, Dock::Right, Dock::Right, 4, GROUP_PALETTE, false, false),
            (PanelId::Story, Dock::Right, Dock::Right, 5, GROUP_UTILITY, true, false),
            (PanelId::Depth, Dock::Right, Dock::Right, 6, GROUP_UTILITY, false, false),
            (PanelId::Rig, Dock::Right, Dock::Right, 7, GROUP_UTILITY, false, false),
            (PanelId::Filters, Dock::Right, Dock::Right, 8, GROUP_INSPECTOR, false, false),
            (PanelId::Lighting, Dock::Right, Dock::Right, 9, GROUP_UTILITY, false, false),
            (PanelId::Sound, Dock::Right, Dock::Right, 10, GROUP_UTILITY, false, false),
            (PanelId::Library, Dock::RightOuter, Dock::RightOuter, 0, GROUP_ASSETS, true, false),
            (PanelId::Assets, Dock::RightOuter, Dock::RightOuter, 1, GROUP_ASSETS, false, false),
            (PanelId::Cast, Dock::RightOuter, Dock::RightOuter, 2, GROUP_ASSETS, false, false),
            (PanelId::Timeline, Dock::Bottom, Dock::Bottom, 0, 0, true, false),
            (PanelId::Actions, Dock::Hidden, Dock::Bottom, 1, 1, true, false),
            (PanelId::Tasks, Dock::Hidden, Dock::Bottom, 2, 2, true, false),
            (PanelId::MotionEditor, Dock::Hidden, Dock::Right, 3, 3, true, false),
        ];
        self.slots.len() == EXPECTED.len()
            && self.left_width == LEGACY_LEFT_WIDTH
            && self.right_width == 300.0
            && self.right_outer_width == 240.0
            && self.bottom_height == 170.0
            && EXPECTED.iter().all(|(id, dock, home, order, group, selected, collapsed)| {
                self.slot(*id).is_some_and(|slot| {
                    slot.dock == *dock
                        && slot.home == *home
                        && slot.order == *order
                        && slot.group == *group
                        && slot.selected == *selected
                        && slot.collapsed == *collapsed
                        && slot.float_pos == (320.0 + *order as f32 * 24.0, 140.0 + *order as f32 * 24.0)
                        && slot.float_size == (300.0, 380.0)
                })
            })
    }

    /// Whether Library, Assets and Cast are still sharing one section in
    /// `Dock::RightOuter`, with Properties still in `Dock::Right` — the one
    /// corner `VERSION_PROPERTIES_STACK` reaches into. Deliberately narrower
    /// than `untouched_compact_legacy_layout`: a user who rearranged anything
    /// else on the right has still customised their workspace, but the three
    /// tabs this migration folds in are the only ones it touches, so they are
    /// the only ones it need find untouched.
    fn untouched_assets_outer_group(&self) -> bool {
        let Some(properties) = self.slot(PanelId::Properties) else {
            return false;
        };
        if properties.dock != Dock::Right {
            return false;
        }
        let outer_groups: Vec<GroupId> = [PanelId::Library, PanelId::Assets, PanelId::Cast]
            .iter()
            .filter_map(|id| {
                self.slot(*id)
                    .filter(|slot| slot.dock == Dock::RightOuter)
                    .map(|slot| slot.group)
            })
            .collect();
        outer_groups.len() == 3 && outer_groups.iter().all(|group| *group == outer_groups[0])
    }
}

// ---------------------------------------------------------------------------
// Keeping it between runs
// ---------------------------------------------------------------------------

/// Bumped when the *default arrangement* changes in a way a saved layout
/// should adopt. See [`Workspace::version`].
pub const LAYOUT_VERSION: u32 = VERSION_PALETTE_IN_INSPECTOR;

/// Panels gained the roll-up, and five of them started rolled.
const VERSION_ROLL_UPS: u32 = 1;
/// Panels gained tab groups, and two sections started tabbed.
const VERSION_TAB_GROUPS: u32 = 2;
/// **The Story panel put where it belongs.**
///
/// It arrived in a build whose `raise_story_panel` reached for `move_to`, which
/// is the call for *a user dragging a panel somewhere*: it appends to the end of
/// a column in a section of its own. So the first person to pick "Direct a
/// Story…" off the menu got the panel opened, selected and unrolled at the
/// bottom of a right-hand column ten panels long — below the fold, and to every
/// appearance nothing happening at all.
///
/// A saved layout cannot fix itself, because `fill_gaps` only fills *gaps* and
/// the slot is present. So this migration puts it back once.
const VERSION_STORY_PLACED: u32 = 3;
/// Effects is the first tab in the occasional-controls stack.
const VERSION_EFFECTS_FRONT: u32 = 4;
/// Inspector-first, compact right-side workspace.
const VERSION_COMPACT_RIGHT: u32 = 5;
/// **One tab stack.** Library, Assets and Cast fold into Properties' section
/// instead of keeping a second column of their own in `Dock::RightOuter`.
const VERSION_PROPERTIES_STACK: u32 = 6;
/// **The Sequence strip arrives.** A saved layout from before it existed gets
/// it added `Hidden`, home `Dock::Bottom` — never suddenly shown as a tab
/// beside the Timeline it did not choose. See `docs/SEQUENCE_SETUPS_PLAN.md`
/// S5.
const VERSION_SEQUENCE_PANEL: u32 = 7;
/// **Color and Swatches join the inspector.** They tab in beside Properties,
/// Effects and Tool Options instead of keeping a section of their own below
/// it — for a saved layout only while the pair is still where the last
/// default put them. See [`Workspace::fold_palette_into_inspector`].
const VERSION_PALETTE_IN_INSPECTOR: u32 = 8;

/// The home a slot takes when a saved layout predates the field.
fn default_home() -> Dock {
    Dock::Right
}

/// Set once by the application's `main`, so only the program the user launched
/// reads and writes the user's layout.
///
/// See [`claim_user_workspace`].
static IS_THE_APPLICATION: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// **Claim the user's real layout file. Called by `main`, and by nothing else.**
///
/// # Why an opt-in rather than a test opt-out
///
/// An `Editor` loads the workspace when it is built and saves it whenever a
/// preference changes, and a *test* that builds one therefore reads and writes
/// the layout of whoever is running the suite. There was a guard for this, in
/// the unit tests' own helper — and it covered the unit tests only. Four
/// integration test binaries build an `Editor` without going near that helper,
/// so `cargo test` quietly rearranged the running user's panels; it was caught
/// when a test run left the Library and the Assets panel floating over the
/// stage.
///
/// Opting *out* in each test is the arrangement that failed: it has to be
/// remembered in every new test file, and forgetting is silent and destructive.
/// Opting *in*, from the one function that means "a person launched this", is a
/// thing you cannot forget, because everything that has not called it gets a
/// scratch file and nothing breaks.
pub fn claim_user_workspace() {
    IS_THE_APPLICATION.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Has the application claimed the user's files ([`claim_user_workspace`])? `false` in tests, so
/// whatever else keeps per-user records (the split's run records) can keep a test's apart.
pub fn is_the_application() -> bool {
    IS_THE_APPLICATION.load(std::sync::atomic::Ordering::Relaxed)
}

/// Where the layout is kept.
///
/// Beside the user's other application data, never beside the document: a
/// workspace belongs to the person, not to the film, and a `.buzz` file handed
/// to somebody else must not rearrange their window.
pub fn workspace_path() -> std::path::PathBuf {
    // An explicit override: what a test uses when it wants a layout file of its
    // own to look at, and what anybody wanting a second, separate arrangement
    // can use too.
    if let Some(path) = std::env::var_os("BUZZANIMATE_WORKSPACE") {
        return std::path::PathBuf::from(path);
    }

    // Nobody has claimed the user's layout, so this is not the application:
    // a scratch file per process and thread, which behaves exactly like the
    // real one and is nobody's to lose. **Per thread** because a test runner
    // runs each test on a thread of its own in one process: one test moving a
    // panel and saving used to rearrange the layout every other test then
    // loaded, so tests passed alone and failed together.
    if !IS_THE_APPLICATION.load(std::sync::atomic::Ordering::Relaxed) {
        let thread = format!("{:?}", std::thread::current().id()).replace(|c: char| !c.is_ascii_alphanumeric(), "");
        return std::env::temp_dir().join(format!(
            "buzzanimate-scratch-workspace-{}-{thread}.json",
            std::process::id()
        ));
    }

    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("BuzzAnimate").join("workspace.json")
}

impl Workspace {
    /// Read the saved layout, or start from the default one.
    ///
    /// **Never fails.** A missing, unreadable or corrupt file gives the default
    /// workspace: a window that will not open because its layout file is
    /// damaged would be an absurd way to lose a day's work.
    pub fn load() -> Self {
        Self::load_from(&workspace_path())
    }

    pub fn load_from(path: &std::path::Path) -> Self {
        let mut workspace = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Self>(&text).ok())
            .unwrap_or_default();
        // A layout from another build may be missing panels or hold sizes that
        // would collapse the window.
        workspace.fill_gaps();
        workspace
    }

    /// Write the layout out. Best effort: a workspace that cannot be saved is
    /// not worth interrupting anybody over.
    pub fn save(&self) {
        self.save_to(&workspace_path());
    }

    pub fn save_to(&self, path: &std::path::Path) {
        let Ok(text) = serde_json::to_string_pretty(self) else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;

    #[test]
    fn a_key_chord_round_trips_through_egui() {
        let shortcut = egui::KeyboardShortcut::new(
            egui::Modifiers {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            egui::Key::S,
        );
        let chord = KeyChord::from_shortcut(shortcut);
        assert_eq!(chord.key, "S");
        assert!(chord.ctrl && chord.shift && !chord.alt);
        assert_eq!(chord.to_shortcut(), Some(shortcut));
        assert_eq!(chord.label(), "Ctrl+Shift+S");
    }

    #[test]
    fn the_keymap_overrides_then_resets_a_shortcut() {
        let mut ws = Workspace::animate();
        let cmd = Command::PlayPause;
        let default = cmd.shortcut();
        assert_eq!(
            ws.shortcut_for(cmd),
            default,
            "unset resolves to the default"
        );

        // Rebind to a new chord.
        let chord = KeyChord {
            command: false,
            ctrl: true,
            alt: true,
            shift: false,
            numpad: false,
            key: "P".to_string(),
        };
        ws.rebind(cmd, chord.clone());
        assert_eq!(ws.shortcut_for(cmd), chord.to_shortcut());
        assert!(ws.has_shortcut_override(cmd));

        // Unbind: no shortcut at all, overriding the default.
        ws.unbind(cmd);
        assert_eq!(ws.shortcut_for(cmd), None);

        // Reset: back to the built-in.
        ws.reset_shortcut(cmd);
        assert_eq!(ws.shortcut_for(cmd), default);
        assert!(!ws.has_shortcut_override(cmd));
    }

    #[test]
    fn the_keymap_survives_a_serde_round_trip() {
        let mut ws = Workspace::animate();
        ws.rebind(
            Command::Save,
            KeyChord {
                command: true,
                ctrl: false,
                alt: false,
                shift: true,
                numpad: false,
                key: "S".into(),
            },
        );
        ws.unbind(Command::PlayPause);
        let json = serde_json::to_string(&ws).unwrap();
        let back: Workspace = serde_json::from_str(&json).unwrap();
        assert_eq!(
            back.shortcut_for(Command::Save),
            ws.shortcut_for(Command::Save)
        );
        assert_eq!(back.shortcut_for(Command::PlayPause), None);
    }

    // -----------------------------------------------------------------
    // Fitting the columns to the window
    // -----------------------------------------------------------------
    //
    // The report: dragging the stage's left boundary ran the left column's
    // edge over the Properties column on the right instead of shrinking it.
    // One fact underneath it — `egui` gives each side to whichever panel asks
    // first and clamps it to what is left, so three columns wanting more than
    // the window has are placed on top of one another. These measure that the
    // columns are fitted to the window before anybody draws.

    fn floors() -> ColumnWidths {
        ColumnWidths {
            left: *LEFT_WIDTH_RANGE.start(),
            right: *COLUMN_WIDTH_RANGE.start(),
            right_outer: *COLUMN_WIDTH_RANGE.start(),
        }
    }

    #[test]
    fn a_window_with_room_to_spare_leaves_the_columns_alone() {
        // 100, not the tool strip's own floor: this is a plain "comfortably
        // above the floor" width, standing in for whatever the left column
        // happens to be, not a claim about what that floor is.
        let wanted = ColumnWidths {
            left: *LEFT_WIDTH_RANGE.start(),
            right: 300.0,
            right_outer: 240.0,
        };
        assert_eq!(fit_columns(1920.0, wanted, floors()), wanted);
    }

    /// The defect itself, as a number: the three columns at the widths they
    /// may be dragged to are wider than a 1080p window, and drawn at those
    /// widths two of them share the same points.
    #[test]
    fn columns_wider_than_the_window_are_squeezed_rather_than_stacked() {
        let wanted = ColumnWidths {
            left: *LEFT_WIDTH_RANGE.end(),
            right: *COLUMN_WIDTH_RANGE.end(),
            right_outer: *COLUMN_WIDTH_RANGE.end(),
        };
        assert!(
            wanted.total() > 1920.0,
            "the ranges no longer describe a layout that cannot fit;              this test has nothing to catch"
        );

        let fitted = fit_columns(1920.0, wanted, floors());
        assert!(
            fitted.total() <= 1920.0 - MIN_STAGE_WIDTH + 0.5,
            "the columns took {:.0} of a 1920-point window and left the              stage {:.0}",
            fitted.total(),
            1920.0 - fitted.total()
        );
        // Nothing was widened on the way.
        assert!(fitted.left <= wanted.left && fitted.right <= wanted.right);
    }

    /// A column that is not in the layout is not owed any width — hiding the
    /// far-right column has to give its points to the others.
    #[test]
    fn an_empty_side_takes_nothing() {
        let wanted = ColumnWidths {
            left: *LEFT_WIDTH_RANGE.start(),
            right: 900.0,
            right_outer: 0.0,
        };
        let fitted = fit_columns(1000.0, wanted, floors());
        assert_eq!(fitted.right_outer, 0.0);
        assert_eq!(
            fitted.right,
            1000.0 - MIN_STAGE_WIDTH - *LEFT_WIDTH_RANGE.start(),
            "the hidden column's points were reserved anyway"
        );
    }

    /// The shortfall comes off the widest column first. A narrow column beside
    /// a very wide one should not be trimmed at all.
    #[test]
    fn the_widest_column_gives_up_the_space() {
        let wanted = ColumnWidths {
            left: *LEFT_WIDTH_RANGE.start(),
            right: 800.0,
            right_outer: 240.0,
        };
        let fitted = fit_columns(1200.0, wanted, floors());
        assert_eq!(fitted.left, *LEFT_WIDTH_RANGE.start(), "the tool strip was trimmed");
        assert_eq!(fitted.right_outer, 240.0, "the narrow column was trimmed");
        assert!(fitted.right < 800.0);
        assert!((fitted.total() - (1200.0 - MIN_STAGE_WIDTH)).abs() < 1.0);
    }

    /// While a boundary is being dragged, the column behind it keeps what the
    /// pointer asked for and the ones beyond give way. Without this the
    /// shortfall is shared with the column being dragged and its edge crawls
    /// away from the pointer.
    #[test]
    fn the_column_being_dragged_keeps_its_width() {
        let wanted = ColumnWidths {
            left: 380.0,
            right: 300.0,
            right_outer: 240.0,
        };
        let free = fit_columns(1100.0, wanted, floors());
        assert!(
            free.left < 380.0,
            "nothing was over-subscribed to begin with"
        );

        let dragged = fit_columns_keeping(1100.0, wanted, floors(), Some(Dock::Left));
        assert_eq!(
            dragged.left, 380.0,
            "the dragged column did not follow the pointer"
        );
        assert!(dragged.right < 300.0, "the property column did not shrink");
        assert!(dragged.total() <= 1100.0 - MIN_STAGE_WIDTH + 0.5);
    }

    /// Squeezed past every floor, the stage gives up its own minimum before a
    /// column is drawn narrower than its contents — and even then the columns
    /// never add up to more than the window.
    #[test]
    fn a_window_too_narrow_for_the_floors_still_never_overlaps() {
        for room in [900.0, 600.0, 400.0, 200.0, 40.0, 0.0] {
            let wanted = ColumnWidths {
                left: 400.0,
                right: 300.0,
                right_outer: 240.0,
            };
            let fitted = fit_columns(room, wanted, floors());
            assert!(
                fitted.total() <= room + 0.5,
                "in {room} points the columns took {:.0}",
                fitted.total()
            );
            assert!(fitted.left >= 0.0 && fitted.right >= 0.0 && fitted.right_outer >= 0.0);
        }
    }

    /// A damaged layout file reaches this with a NaN in it; the columns must
    /// still come out as numbers.
    #[test]
    fn a_nonsense_window_produces_numbers() {
        let wanted = ColumnWidths {
            left: 60.0,
            right: 300.0,
            right_outer: 240.0,
        };
        let fitted = fit_columns(f32::NAN, wanted, floors());
        assert!(fitted.left.is_finite() && fitted.right.is_finite());
        assert!(fitted.total() <= 0.5);
    }

    /// The cap the splitters clamp a drag to: wide enough to squeeze the
    /// neighbours flat, and not one point wider.
    #[test]
    fn a_boundary_stops_where_its_neighbours_run_out() {
        let workspace = Workspace::animate();
        let cap = workspace.column_cap(Dock::Left, 1200.0);
        // Left's occupied neighbours are Right (the inspector stack) and
        // RightOuter (the Voices panel), each squeezed to its floor.
        let neighbours = 2.0 * *COLUMN_WIDTH_RANGE.start();
        assert!((cap - (1200.0 - MIN_STAGE_WIDTH - neighbours)).abs() < 0.5);

        // And a drag to the cap leaves a layout that fits.
        let mut dragged = workspace.clone();
        dragged.left_width = cap;
        let fitted = dragged.column_widths_dragging(1200.0, Some(Dock::Left));
        assert_eq!(fitted.left, cap);
        assert!(fitted.total() <= 1200.0 - MIN_STAGE_WIDTH + 0.5);
    }

    /// Letting go of a boundary must not move it.
    ///
    /// While the drag is live the dragged column is favoured; once it is over
    /// nothing is, and if the squeeze were left to the display only the space
    /// would be shared out afresh and the boundary would jump. The fit is
    /// written back instead.
    #[test]
    fn a_dragged_boundary_stays_where_it_was_dropped() {
        const ROOM: f32 = 1200.0;
        let mut workspace = Workspace::animate();
        workspace.right_width = 300.0;
        workspace.right_outer_width = 240.0;

        // The Properties column dragged as wide as this window allows, which
        // is what the splitter clamps the drag to.
        let dropped = clamp_to(workspace.column_cap(Dock::Right, ROOM), COLUMN_WIDTH_RANGE);
        assert!(dropped > 300.0, "this window had no squeezing to do");
        workspace.right_width = dropped;

        let live = workspace.column_widths_dragging(ROOM, Some(Dock::Right));
        assert_eq!(live.right, dropped, "the edge left the pointer mid-drag");
        assert!(
            live.right_outer < 240.0,
            "the far-right column did not give way"
        );

        workspace.commit_column_widths(ROOM, Some(Dock::Right));
        let settled = workspace.column_widths(ROOM);
        assert!(
            (settled.right - dropped).abs() < 1.0,
            "the boundary was dropped at {dropped:.0} and settled at {:.0}",
            settled.right
        );
        assert!(settled.total() <= ROOM - MIN_STAGE_WIDTH + 0.5);
    }

    #[test]
    fn the_default_workspace_places_every_panel() {
        let workspace = Workspace::animate();
        for id in PanelId::ALL {
            assert!(workspace.slot(id).is_some(), "{id:?} has nowhere to live");
        }
    }

    /// **Essentials is Animate's Essentials**: Tools down the left,
    /// Properties, Library and Assets as tabs on the right with Properties in
    /// front, beside them a strip of icons — Color, Swatches, Lighting and
    /// the rest, each a section of its own — and the Timeline along the
    /// bottom; everything else hidden, without being lost.
    #[test]
    fn essentials_shows_three_regions() {
        let workspace = Workspace::essentials();
        assert_eq!(workspace.name, "Essentials");
        assert!(workspace.icon_strip, "the Far Right column is an icon strip");

        assert_eq!(workspace.on(Dock::Left), vec![PanelId::Tools]);
        assert_eq!(workspace.on(Dock::Right), vec![PanelId::Properties, PanelId::Library, PanelId::Assets]);
        let section = workspace.section_of(PanelId::Properties).expect("Properties is on screen");
        assert_eq!(section.panels, vec![PanelId::Properties, PanelId::Library, PanelId::Assets], "one tab stack");
        assert_eq!(section.front, PanelId::Properties);

        assert_eq!(workspace.on(Dock::RightOuter), ESSENTIALS_STRIP.to_vec(), "the strip, in order");
        assert_eq!(workspace.sections(Dock::RightOuter).len(), ESSENTIALS_STRIP.len(), "one icon, one panel");
        assert!(workspace.on(Dock::Bottom).contains(&PanelId::Timeline));
        assert_eq!(workspace.column_widths(1920.0).right_outer, ICON_STRIP_WIDTH, "drawn as narrow as an icon");
        assert_eq!(workspace.right_width, 300.0);
        assert_eq!(workspace.bottom_height, 220.0);

        // Nothing hidden is lost: every panel still has somewhere to reopen
        // into, which is what makes it "one click away" rather than gone.
        for id in PanelId::ALL {
            if workspace.dock_of(id) == Dock::Hidden {
                let home = workspace.slot(id).map(|s| s.home);
                assert_ne!(
                    home,
                    Some(Dock::Hidden),
                    "{id:?} is hidden with nowhere to come back to"
                );
            }
        }
    }

    /// Every panel Essentials hides is still there under the name Stage 4's
    /// preset is a deviation from — see [`Workspace::classic`] — and every
    /// preset opens with a name a Workspace submenu can show.
    #[test]
    fn the_three_presets_are_named_and_place_every_panel() {
        for workspace in [
            Workspace::essentials(),
            Workspace::animate(),
            Workspace::classic(),
        ] {
            assert!(!workspace.name.is_empty());
            for id in PanelId::ALL {
                assert!(workspace.slot(id).is_some(), "{id:?} has nowhere to live");
            }
        }
        assert_eq!(Workspace::essentials().name, "Essentials");
        assert_eq!(Workspace::animate().name, "Animator");
        assert_eq!(Workspace::classic().name, "Classic");
    }

    /// **Every panel is reachable from the Window menu**, whichever preset
    /// put it out of sight: `TogglePanel` opens it (and closing it again
    /// leaves it exactly where it was) regardless of preset. Stage 4, item 4.
    #[test]
    fn every_panel_is_reachable_from_every_preset() {
        for preset in WorkspacePreset::ALL {
            let mut workspace = preset.build();
            for id in PanelId::ALL {
                if workspace.dock_of(id) == Dock::Hidden {
                    workspace.toggle(id);
                    assert_ne!(
                        workspace.dock_of(id),
                        Dock::Hidden,
                        "{id:?} did not open from {}",
                        preset.label()
                    );
                }
            }
        }
    }

    /// Switching presets keeps what is not layout, exactly as resetting the
    /// layout does — see `resetting_the_layout_keeps_the_preferences_that_are_not_layout`.
    #[test]
    fn switching_presets_keeps_the_preferences_that_are_not_layout() {
        let mut workspace = Workspace::animate();
        workspace.theme = crate::theme::Theme::Light;
        workspace.ui_scale = 1.5;
        workspace.reduce_motion = true;
        workspace.recovery_dirs = vec![std::path::PathBuf::from("B:/films/one")];

        workspace.auto_tidy_layers = false;
        workspace.frame_width = 13.0;

        workspace.apply_preset(WorkspacePreset::Essentials);

        assert_eq!(workspace.name, "Essentials");
        assert!(!workspace.auto_tidy_layers, "a setting, not layout: kept");
        assert_eq!(workspace.frame_width, 13.0, "kept");
        assert_eq!(workspace.theme, crate::theme::Theme::Light);
        assert_eq!(workspace.ui_scale, 1.5);
        assert!(workspace.reduce_motion);
        assert_eq!(workspace.recovery_dirs.len(), 1);
    }

    #[test]
    fn panels_come_back_in_order() {
        let workspace = Workspace::animate();
        let right = workspace.on(Dock::Right);
        assert_eq!(right.first(), Some(&PanelId::Layers));
        assert!(right.contains(&PanelId::Filters));
        assert_eq!(workspace.on(Dock::Left), vec![PanelId::Tools]);
        assert_eq!(
            workspace.on(Dock::Bottom),
            vec![PanelId::Timeline, PanelId::Sequence]
        );
    }

    #[test]
    fn a_panel_can_be_moved_to_another_side() {
        let mut workspace = Workspace::animate();
        workspace.move_to(PanelId::Lighting, Dock::Left);

        assert_eq!(workspace.dock_of(PanelId::Lighting), Dock::Left);
        assert!(!workspace.on(Dock::Right).contains(&PanelId::Lighting));
        assert_eq!(
            workspace.on(Dock::Left),
            vec![PanelId::Tools, PanelId::Lighting]
        );
    }

    /// The whole point of the lock: with it on, nothing moves.
    #[test]
    fn a_locked_workspace_refuses_to_be_rearranged() {
        let mut workspace = Workspace::animate();
        workspace.locked = true;
        let before = workspace.clone();

        workspace.move_to(PanelId::Library, Dock::Left);
        workspace.reorder(PanelId::Properties, -1);

        assert_eq!(workspace, before, "a locked layout moved");
    }

    /// Opening and closing a panel still works while locked: locking is about
    /// where things are, not about whether they are there.
    #[test]
    fn a_locked_workspace_can_still_open_and_close_panels() {
        let mut workspace = Workspace::animate();
        workspace.locked = true;

        assert!(!workspace.is_open(PanelId::Actions));
        workspace.toggle(PanelId::Actions);
        assert!(workspace.is_open(PanelId::Actions));
        assert!(workspace.locked, "toggling must not unlock the layout");

        workspace.toggle(PanelId::Actions);
        assert!(!workspace.is_open(PanelId::Actions));
    }

    /// A panel closed and reopened comes back where it belongs, not wherever
    /// it happened to be last.
    #[test]
    fn a_reopened_panel_returns_to_its_home_side() {
        let mut workspace = Workspace::animate();
        workspace.toggle(PanelId::Library);
        assert_eq!(workspace.dock_of(PanelId::Library), Dock::Hidden);

        workspace.toggle(PanelId::Library);
        assert_eq!(workspace.dock_of(PanelId::Library), Dock::Right);
    }

    /// A panel moved somewhere, closed, and reopened comes back where the user
    /// last put it — not where it was born.
    #[test]
    fn a_reopened_panel_remembers_where_it_was_moved_to() {
        let mut workspace = Workspace::animate();
        workspace.move_to(PanelId::Library, Dock::Left);
        workspace.toggle(PanelId::Library);
        workspace.toggle(PanelId::Library);

        assert_eq!(workspace.dock_of(PanelId::Library), Dock::Left);
    }

    /// The Actions panel starts closed and belongs at the bottom, under the
    /// stage, where Animate keeps it. F9 must put it there rather than leaving
    /// it floating over the artwork.
    #[test]
    fn the_actions_panel_opens_along_the_bottom() {
        let mut workspace = Workspace::animate();
        assert!(!workspace.is_open(PanelId::Actions));

        workspace.toggle(PanelId::Actions);
        assert_eq!(workspace.dock_of(PanelId::Actions), Dock::Bottom);
    }

    /// Panels that draw their own heading must not be labelled twice.
    #[test]
    fn only_the_nameless_panels_are_named_by_the_dock() {
        assert!(!PanelId::Tools.draws_own_title());
        assert!(!PanelId::Timeline.draws_own_title());
        assert!(PanelId::Layers.draws_own_title());
        assert!(PanelId::Library.draws_own_title());
    }

    /// Moving a panel up swaps it with the one above, wherever in the column
    /// the two happen to be.
    ///
    /// Written against the panel's *found* position rather than a literal
    /// index. It used to assert that Properties ended up first, which was only
    /// true while Properties happened to be second — so adding a panel above it
    /// failed a test about reordering for reasons that had nothing to do with
    /// reordering.
    #[test]
    fn reordering_moves_a_panel_within_its_side() {
        let mut workspace = Workspace::animate();
        let before = workspace.on(Dock::Right);
        let at = before
            .iter()
            .position(|id| *id == PanelId::Properties)
            .expect("Properties is on the right");
        assert!(at > 0, "it needs something above it to swap with");

        workspace.reorder(PanelId::Properties, -1);
        let after = workspace.on(Dock::Right);

        assert_eq!(after.len(), before.len(), "no panel was gained or lost");
        assert_eq!(after[at - 1], PanelId::Properties, "it moved up one");
        assert_eq!(after[at], before[at - 1], "and the one above came down");
    }

    #[test]
    fn reordering_off_the_end_does_nothing() {
        let mut workspace = Workspace::animate();
        let before = workspace.clone();
        workspace.reorder(PanelId::Layers, -1);
        workspace.reorder(PanelId::Tools, 1);
        assert_eq!(workspace, before);
    }

    /// A layout saved before a panel existed must not hide it for ever.
    #[test]
    fn a_layout_from_an_older_build_gains_the_panels_it_never_knew() {
        let mut workspace = Workspace::animate();
        workspace.slots.retain(|s| s.id != PanelId::Filters);
        assert!(workspace.slot(PanelId::Filters).is_none());

        workspace.fill_gaps();
        assert_eq!(workspace.dock_of(PanelId::Filters), Dock::Right);
    }

    /// And a corrupt one must not collapse the window.
    #[test]
    fn silly_sizes_are_brought_back_into_range() {
        let mut workspace = Workspace::animate();
        workspace.right_width = -4000.0;
        workspace.right_outer_width = f32::NAN;
        workspace.bottom_height = f32::INFINITY;
        workspace.fill_gaps();

        assert!(workspace.right_width >= *COLUMN_WIDTH_RANGE.start());
        assert!(workspace.right_outer_width >= *COLUMN_WIDTH_RANGE.start());
        assert!(workspace.bottom_height <= *BOTTOM_HEIGHT_RANGE.end());
    }

    /// **A column dragged narrower than its contents is widened on load.**
    ///
    /// The minimum used to be 120 points, which is narrower than a Layers row
    /// — so a user who had dragged their right column in was left with panels
    /// whose right-hand end, switches and menus included, was simply not on
    /// screen. Raising the minimum only helps if the layouts already saved
    /// adopt it, which is what this checks.
    #[test]
    fn a_column_saved_narrower_than_its_contents_is_widened() {
        let mut workspace = Workspace::animate();
        // What was actually in a workspace file when this was reported.
        workspace.right_width = 144.0;
        workspace.fill_gaps();

        assert_eq!(workspace.right_width, *COLUMN_WIDTH_RANGE.start());
    }

    /// The default arrangement must not itself be narrower than the minimum,
    /// or a fresh install starts in the state that was reported as broken.
    #[test]
    fn the_default_columns_are_wide_enough_for_what_is_in_them() {
        let workspace = Workspace::animate();
        for (what, width) in [
            ("right", workspace.right_width),
            ("far right", workspace.right_outer_width),
        ] {
            assert!(
                COLUMN_WIDTH_RANGE.contains(&width),
                "the default {what} column is {width} points"
            );
        }
    }

    #[test]
    fn a_workspace_survives_a_round_trip() {
        let mut workspace = Workspace::animate();
        workspace.name = "Mine".into();
        workspace.move_to(PanelId::Lighting, Dock::Float);
        workspace.locked = true;

        let json = serde_json::to_string(&workspace).expect("serialise");
        let back: Workspace = serde_json::from_str(&json).expect("deserialise");
        assert_eq!(back, workspace);
    }

    /// The remembered tip shapes round-trip, and a layout saved before they
    /// existed at all must still load — with the default, round, tips.
    #[test]
    fn brush_tips_round_trip_and_old_layouts_load() {
        let mut workspace = Workspace::animate();
        workspace.brush_tips.fluid = buzz_geom::TipShape::Chisel {
            angle: 30.0,
            thickness: 0.4,
        };
        workspace.brush_tips.normal = buzz_geom::TipShape::Square;

        let json = serde_json::to_string(&workspace).expect("serialise");
        let back: Workspace = serde_json::from_str(&json).expect("deserialise");
        assert_eq!(back.brush_tips, workspace.brush_tips, "the tips round-trip");

        // An old layout file, saved before `brush_tips` existed, has no such
        // key at all.
        let mut value: serde_json::Value = serde_json::from_str(&json).expect("parse as json");
        value
            .as_object_mut()
            .expect("a json object")
            .remove("brush_tips");
        let old_json = value.to_string();
        let loaded: Workspace = serde_json::from_str(&old_json)
            .expect("an old layout with no brush_tips key must still load");
        assert_eq!(
            loaded.brush_tips,
            crate::brush::BrushTips::default(),
            "a layout that never saved tips gets the default: round"
        );
    }

    /// The Trace Bitmap settings round-trip, and an old layout with no
    /// `trace` key at all still loads, with the tracer's own defaults.
    #[test]
    fn trace_options_round_trip_and_old_layouts_load() {
        let mut workspace = Workspace::animate();
        workspace.trace = buzz_scene::TraceOptions {
            mode: buzz_scene::TraceMode::LineArt,
            colours: 12,
            ..buzz_scene::TraceOptions::default()
        };

        let json = serde_json::to_string(&workspace).expect("serialise");
        let back: Workspace = serde_json::from_str(&json).expect("deserialise");
        assert_eq!(back.trace, workspace.trace, "the trace settings round-trip");

        let mut value: serde_json::Value = serde_json::from_str(&json).expect("parse as json");
        value.as_object_mut().expect("a json object").remove("trace");
        let old_json = value.to_string();
        let loaded: Workspace = serde_json::from_str(&old_json)
            .expect("an old layout with no trace key must still load");
        assert_eq!(
            loaded.trace,
            buzz_scene::TraceOptions::default(),
            "a layout that never saved trace settings gets the tracer's own defaults"
        );
    }

    /// Follow-up 2026-09-26, item 3: the pasteboard override round-trips,
    /// and an old layout with no `pasteboard` key at all still loads, as
    /// "match theme" (`None`) — see `Workspace::pasteboard`'s own doc
    /// comment.
    #[test]
    fn pasteboard_override_round_trips_and_old_layouts_load() {
        let mut workspace = Workspace::animate();
        workspace.pasteboard = Some([0xC8, 0x20, 0x40, 0xFF]);

        let json = serde_json::to_string(&workspace).expect("serialise");
        let back: Workspace = serde_json::from_str(&json).expect("deserialise");
        assert_eq!(
            back.pasteboard, workspace.pasteboard,
            "the pasteboard override round-trips"
        );

        let mut value: serde_json::Value = serde_json::from_str(&json).expect("parse as json");
        value
            .as_object_mut()
            .expect("a json object")
            .remove("pasteboard");
        let old_json = value.to_string();
        let loaded: Workspace = serde_json::from_str(&old_json)
            .expect("an old layout with no pasteboard key must still load");
        assert_eq!(
            loaded.pasteboard, None,
            "a layout that never saved an override matches the theme"
        );
    }

    /// BM: the Bone tool's mode survives a restart, and a workspace saved
    /// before the modes existed (`build: true/false`) loads as Create/Move.
    #[test]
    fn bone_mode_round_trips_and_old_build_flag_migrates() {
        let mut workspace = Workspace::animate();
        workspace.rig.mode = BoneMode::Create;
        workspace.rig.show_bones = false;
        let json = serde_json::to_string(&workspace).expect("serialise");
        let back: Workspace = serde_json::from_str(&json).expect("deserialise");
        assert_eq!(back.rig, workspace.rig, "the mode survives a restart");

        let mut value: serde_json::Value = serde_json::from_str(&json).expect("parse as json");
        let old = |build: bool| {
            let mut value = value.clone();
            value["rig"] = serde_json::json!({"show_bones": true, "build": build});
            serde_json::from_str::<Workspace>(&value.to_string()).expect("an old layout loads")
        };
        assert_eq!(old(true).rig.mode, BoneMode::Create, "build: true is Create");
        assert_eq!(old(false).rig.mode, BoneMode::Move, "build: false is Move");

        value.as_object_mut().expect("a json object").remove("rig");
        let none: Workspace = serde_json::from_str(&value.to_string()).expect("no rig key loads");
        assert_eq!(none.rig, RigOptions::default());
        assert_eq!(none.rig.mode, BoneMode::Move, "Move is the default");
    }

    #[test]
    fn a_workspace_survives_being_written_and_read() {
        let dir = std::env::temp_dir().join("buzz-workspace-test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("layout.json");

        let mut workspace = Workspace::animate();
        workspace.name = "Mine".into();
        workspace.locked = true;
        workspace.move_to(PanelId::Library, Dock::Float);
        workspace.locked = true;
        workspace.save_to(&path);

        let back = Workspace::load_from(&path);
        assert_eq!(back.name, "Mine");
        assert!(back.locked);
        let _ = std::fs::remove_file(&path);
    }

    /// **Nothing but the application writes the user's layout.**
    ///
    /// An `Editor` loads the workspace when it is built and saves it whenever a
    /// preference changes, so any test that builds one used to read and write
    /// the layout of whoever was running the suite. It was caught by a test run
    /// leaving the Library and the Assets panel floating over the stage — the
    /// sort of damage that is invisible until somebody opens the program and
    /// finds their window rearranged.
    ///
    /// This test runs in a process that has never called `claim_user_workspace`,
    /// which is true of every test binary and false of `main`.
    #[test]
    fn a_test_process_never_touches_the_real_layout_file() {
        // The override still wins, because a test that wants to look at a file
        // has to be able to name one.
        assert!(
            std::env::var_os("BUZZANIMATE_WORKSPACE").is_some() || {
                let path = workspace_path();
                !path.ends_with("BuzzAnimate/workspace.json")
                    && !path.ends_with("BuzzAnimate\\workspace.json")
            },
            "a test process resolved to the user's own layout file: {}",
            workspace_path().display()
        );
    }

    /// **Reset puts every panel back.** Panels can be docked, undocked,
    /// tabbed, rolled up, resized, closed and locked in place, and there has
    /// to be one button that undoes all of it at once.
    #[test]
    fn resetting_the_layout_puts_every_panel_back() {
        let mut workspace = Workspace::animate();
        let fresh = Workspace::animate();

        // Make a mess of it: float a panel, hide another, roll one up, drag
        // the sides about and lock the lot.
        workspace.move_to(PanelId::Layers, Dock::Float);
        workspace.move_to(PanelId::Tools, Dock::Hidden);
        if let Some(slot) = workspace.slots.iter_mut().find(|s| s.id == PanelId::Color) {
            slot.collapsed = true;
        }
        workspace.left_width += 120.0;
        workspace.bottom_height += 90.0;
        workspace.locked = true;

        workspace.reset_layout();

        assert_eq!(workspace.locked, fresh.locked, "the lock comes off");
        assert_eq!(workspace.left_width, fresh.left_width);
        assert_eq!(workspace.bottom_height, fresh.bottom_height);
        for expected in &fresh.slots {
            let actual = workspace
                .slots
                .iter()
                .find(|s| s.id == expected.id)
                .unwrap_or_else(|| panic!("{:?} went missing", expected.id));
            assert_eq!(
                (actual.dock, actual.collapsed, actual.order),
                (expected.dock, expected.collapsed, expected.order),
                "{:?} did not go back where it started",
                expected.id
            );
        }
    }

    /// **And it keeps what is not layout.** The theme, the settings the next
    /// new document opens with, and the directories to look in for recovered
    /// work all live in this struct and are none of them layout. Resetting by
    /// replacing the whole workspace threw them away with it — losing a theme
    /// is an irritation, losing the only record of where an autosave went is
    /// losing work.
    #[test]
    fn resetting_the_layout_keeps_the_preferences_that_are_not_layout() {
        let mut workspace = Workspace::animate();
        workspace.theme = crate::theme::Theme::Light;
        workspace.recovery_dirs = vec![
            std::path::PathBuf::from("B:/films/one"),
            std::path::PathBuf::from("B:/films/two"),
        ];
        workspace.new_document.width = 1920.0;
        workspace.locked = true;

        workspace.reset_layout();

        assert_eq!(
            workspace.theme,
            crate::theme::Theme::Light,
            "resetting the layout must not change the theme"
        );
        assert_eq!(
            workspace.recovery_dirs.len(),
            2,
            "and must not forget where recovered work is"
        );
        assert_eq!(
            workspace.new_document.width, 1920.0,
            "and must not undo the new-document settings"
        );
        assert!(!workspace.locked, "while still resetting the layout itself");
    }

    /// A layout file that is missing, empty or nonsense must not stop the
    /// window opening.
    #[test]
    fn a_damaged_layout_falls_back_to_the_default() {
        let dir = std::env::temp_dir().join("buzz-workspace-test");
        let _ = std::fs::create_dir_all(&dir);

        let missing = dir.join("not-here.json");
        let _ = std::fs::remove_file(&missing);
        assert_eq!(Workspace::load_from(&missing), Workspace::essentials());

        let broken = dir.join("broken.json");
        std::fs::write(&broken, "{ not json at all").expect("write");
        assert_eq!(Workspace::load_from(&broken), Workspace::essentials());
        let _ = std::fs::remove_file(&broken);
    }

    #[test]
    fn every_panel_and_dock_has_a_name() {
        for id in PanelId::ALL {
            assert!(!id.title().is_empty());
        }
        for dock in Dock::CHOICES {
            assert!(!dock.label().is_empty());
        }
    }
}

#[cfg(test)]
mod migration_tests {
    use super::*;

    /// **A layout saved before panels could be rolled up adopts the new
    /// arrangement — once, and without disturbing anything else.**
    ///
    /// The failure this prevents is quiet: the user's file has every panel
    /// open, which is what a file from an older build looks like *and* what a
    /// user who opened them all looks like. Without a version to tell them
    /// apart, the fix would never reach anybody who had already run the
    /// program — which is everybody it was reported by.
    #[test]
    fn an_older_layout_adopts_the_new_default_roll_ups() {
        let mut saved = Workspace::animate();
        saved.version = 0;
        // As an older file has it: nothing rolled up, and no groups at all.
        for slot in &mut saved.slots {
            slot.collapsed = false;
            slot.group = 0;
            slot.selected = false;
        }
        // And an arrangement of their own, which must survive.
        saved.right_width = 444.0;
        saved.move_to(PanelId::Sound, Dock::Float);

        saved.fill_gaps();

        assert_eq!(saved.version, LAYOUT_VERSION);
        assert_eq!(saved.right_width, 444.0, "their column width was disturbed");
        assert_eq!(
            saved.dock_of(PanelId::Sound),
            Dock::Float,
            "their arrangement was disturbed"
        );
    }

    /// **A layout saved before panels could be grouped does not collapse into
    /// one section.**
    ///
    /// `group` defaults to zero, so an untouched older file says *every panel
    /// on this side is one tab stack* — a column that would draw a single strip
    /// of tabs and one panel, with the rest apparently gone. This is the one
    /// migration that cannot be skipped, and it is checked on the exact shape
    /// an older file has: no groups, no front tabs.
    #[test]
    fn an_older_layout_does_not_become_one_giant_tab_stack() {
        let mut saved = Workspace::animate();
        saved.version = VERSION_ROLL_UPS;
        for slot in &mut saved.slots {
            slot.group = 0;
            slot.selected = false;
        }

        saved.fill_gaps();

        let right = saved.sections(Dock::Right);
        assert!(
            right.len() > 1,
            "every panel on the right ended up in one section of {} tabs",
            right.first().map(|s| s.panels.len()).unwrap_or(0)
        );
        // And it adopted the arrangement this build ships: contextual utility
        // panels and the compact inspector are separate tab stacks.
        let utility = right
            .iter()
            .find(|s| s.panels.contains(&PanelId::Depth))
            .expect("the Depth panel is on the right");
        assert!(utility.panels.contains(&PanelId::Sound));
        assert!(utility.is_tabbed());
        // Story is the utility tab at the front.
        assert_eq!(utility.front, PanelId::Story);

        let inspector = right
            .iter()
            .find(|s| s.panels.contains(&PanelId::Properties))
            .expect("the inspector is on the right");
        assert!(inspector.panels.contains(&PanelId::Filters));
        assert_eq!(inspector.front, PanelId::Properties);

        for id in [PanelId::Layers] {
            let section = right
                .iter()
                .find(|s| s.panels.contains(&id))
                .expect("still on the right");
            assert!(!section.is_tabbed(), "{id:?} was grouped with something");
        }
    }

    /// **The migrated tab section is not rolled up.**
    ///
    /// The five panels that now share a section are exactly the five that used
    /// to start rolled up, so every saved layout from the last build has them
    /// `collapsed: true`. Carried across unchanged that gives a strip of tabs
    /// with nothing under it — the one state a tabbed section must never be in,
    /// and one that looks precisely like five panels that have gone missing.
    #[test]
    fn the_migrated_tab_section_is_not_left_rolled_up() {
        let mut saved = Workspace::animate();
        saved.version = VERSION_ROLL_UPS;
        // As a file from the previous build has it.
        for slot in &mut saved.slots {
            slot.group = 0;
            slot.selected = false;
            slot.collapsed = matches!(
                slot.id,
                PanelId::Depth
                    | PanelId::Rig
                    | PanelId::Filters
                    | PanelId::Lighting
                    | PanelId::Sound
            );
        }

        saved.fill_gaps();

        let section = saved
            .section_of(PanelId::Depth)
            .expect("Layer Depth is on screen");
        assert!(section.is_tabbed());
        assert!(
            !section.collapsed,
            "the new tabbed section arrived rolled up, so all five panels in it \
             show nothing at all"
        );
    }

    /// **A panel added in a later build arrives in a section of its own.**
    ///
    /// This is the trap `GROUP_TOOL_OPTIONS` exists to avoid. Every ungrouped
    /// panel in the default layout takes its `order` as its group id, so a new
    /// panel numbered like its neighbours would land in *their* section — as a
    /// tab, at the front, hiding whatever the user was looking at. Tool Options
    /// sits above Properties in a fresh layout, so it is exactly the panel that
    /// would have swallowed it.
    #[test]
    fn a_panel_from_a_later_build_does_not_tab_itself_over_an_existing_one() {
        // A layout saved before Tool Options existed.
        let mut saved = Workspace::animate();
        saved.slots.retain(|s| s.id != PanelId::ToolOptions);
        assert!(
            saved.slot(PanelId::ToolOptions).is_none(),
            "it starts absent"
        );

        saved.fill_gaps();

        let added = saved.slot(PanelId::ToolOptions).expect("it was added back");
        let properties = saved
            .slot(PanelId::Properties)
            .expect("Properties is there");
        assert_ne!(
            added.group, properties.group,
            "Tool Options tabbed itself into the Properties section"
        );
        for section in saved.sections(added.dock) {
            if section.panels.contains(&PanelId::ToolOptions) {
                assert_eq!(
                    section.panels.len(),
                    1,
                    "it should arrive alone, not sharing: {:?}",
                    section.panels
                );
            }
        }
        assert!(
            saved.is_open(PanelId::ToolOptions),
            "a panel nobody can see is a panel that does not exist"
        );

        // **And it lands where the default puts it**, above Properties, rather
        // than at the bottom of the column. Present-but-below-the-fold is the
        // same as absent to anyone who does not already know to scroll for it.
        let column = saved.on(Dock::Right);
        let tool = column
            .iter()
            .position(|id| *id == PanelId::ToolOptions)
            .expect("Tool Options is in the column");
        let props = column
            .iter()
            .position(|id| *id == PanelId::Properties)
            .expect("Properties is in the column");
        assert!(
            tool < props,
            "Tool Options should sit above Properties, got {column:?}"
        );
    }

    /// A panel the user had moved somewhere of its own is not swept into a
    /// group by the migration — it kept its place before, so it keeps it now.
    #[test]
    fn a_panel_the_user_moved_keeps_a_section_to_itself() {
        let mut saved = Workspace::animate();
        saved.version = VERSION_ROLL_UPS;
        for slot in &mut saved.slots {
            slot.group = 0;
            slot.selected = false;
        }
        // Their arrangement: the Filters panel dragged to the left column.
        if let Some(slot) = saved.slot_mut(PanelId::Filters) {
            slot.dock = Dock::Left;
            slot.order = 7;
        }

        saved.fill_gaps();

        let left = saved.sections(Dock::Left);
        let filters = left
            .iter()
            .find(|s| s.panels.contains(&PanelId::Filters))
            .expect("still on the left");
        assert!(
            !filters.is_tabbed(),
            "a panel the user had moved was grouped with the tools"
        );
    }

    /// And it happens once: a section the user rolls up stays rolled up.
    #[test]
    fn a_layout_already_migrated_is_left_alone() {
        let mut saved = Workspace::animate();
        saved.toggle_collapsed(PanelId::Depth); // the user rolls it up
        assert!(saved.is_collapsed(PanelId::Depth));
        // Their own grouping, too.
        saved.ungroup(PanelId::Sound);

        saved.fill_gaps();

        assert!(
            saved.is_collapsed(PanelId::Depth),
            "a section the user rolled up was opened again on the next launch"
        );
        assert!(
            saved
                .section_of(PanelId::Sound)
                .is_some_and(|s| !s.is_tabbed()),
            "a panel the user ungrouped was grouped again on the next launch"
        );
    }

    /// **One tab stack.** Properties, Effects, Tool Options, Color, Swatches,
    /// Library, Assets and Cast all share the one section `Dock::Right` docks
    /// by default — Properties in front, the rest one click behind it — and
    /// none of the eight is hidden. `Dock::RightOuter` is left empty.
    #[test]
    fn the_default_right_section_holds_all_six_inspector_tabs() {
        let workspace = Workspace::animate();
        let section = workspace
            .section_of(PanelId::Properties)
            .expect("Properties is on screen");
        assert_eq!(
            section.panels,
            vec![
                PanelId::Properties,
                PanelId::Filters,
                PanelId::ToolOptions,
                PanelId::Color,
                PanelId::Swatches,
                PanelId::Textures,
                PanelId::Library,
                PanelId::Assets,
                PanelId::Cast,
            ]
        );
        assert_eq!(section.front, PanelId::Properties);
        for id in section.panels.clone() {
            assert!(
                !workspace.is_collapsed(id),
                "{id:?} starts rolled up, so it still looks missing"
            );
            assert_ne!(workspace.dock_of(id), Dock::Hidden);
        }
        assert_eq!(
            workspace.on(Dock::RightOuter),
            vec![PanelId::Voices, PanelId::Commands],
            "RightOuter holds only Voices and Commands now the tab stack holds everything it used to"
        );
    }

    /// **`VERSION_PROPERTIES_STACK` folds an untouched Library/Assets/Cast
    /// group into Properties' tab stack**, appended after its existing tabs,
    /// not selected and not rolled up.
    #[test]
    fn an_old_assets_group_folds_into_the_inspector_stack() {
        let mut saved = Workspace::animate();
        saved.version = VERSION_COMPACT_RIGHT;
        // As the shape before Impl W has it: the three sharing a section of
        // their own in the outer column.
        for (order, id) in [PanelId::Library, PanelId::Assets, PanelId::Cast]
            .into_iter()
            .enumerate()
        {
            if let Some(slot) = saved.slot_mut(id) {
                slot.dock = Dock::RightOuter;
                slot.home = Dock::RightOuter;
                slot.order = order as u32;
                slot.group = GROUP_ASSETS;
                slot.selected = order == 0;
                slot.collapsed = false;
            }
        }

        saved.fill_gaps();

        assert_eq!(saved.version, LAYOUT_VERSION);
        assert!(
            saved
                .on(Dock::RightOuter)
                .iter()
                .all(|id| !matches!(id, PanelId::Library | PanelId::Assets | PanelId::Cast)),
            "Library, Assets and Cast should have moved out of the outer column"
        );
        let section = saved
            .section_of(PanelId::Properties)
            .expect("Properties is still on screen");
        assert_eq!(section.front, PanelId::Properties, "Properties stays in front");
        assert_eq!(
            section.panels,
            vec![
                PanelId::Properties,
                PanelId::Filters,
                PanelId::ToolOptions,
                PanelId::Color,
                PanelId::Swatches,
                PanelId::Textures,
                PanelId::Library,
                PanelId::Assets,
                PanelId::Cast,
            ],
            "the three should be appended after Properties' existing tabs"
        );
        for id in [PanelId::Library, PanelId::Assets, PanelId::Cast] {
            let slot = saved.slot(id).expect("still on screen");
            assert!(!slot.selected, "{id:?} should not have taken the front tab");
            assert!(!slot.collapsed, "{id:?} arrived rolled up");
        }
    }

    /// **A customised Library/Assets/Cast arrangement is left alone.** Only
    /// the exact shape this migration reaches into — all three sharing one
    /// section, Properties still in `Dock::Right` — is folded in; anything
    /// else is a layout the user already rearranged.
    #[test]
    fn a_customised_assets_group_is_left_alone() {
        let mut saved = Workspace::animate();
        saved.version = VERSION_COMPACT_RIGHT;
        // Library and Assets still paired in the outer column, but Cast was
        // pulled out into a section of its own first — the customisation
        // this migration must not undo.
        for (order, id) in [PanelId::Library, PanelId::Assets].into_iter().enumerate() {
            if let Some(slot) = saved.slot_mut(id) {
                slot.dock = Dock::RightOuter;
                slot.home = Dock::RightOuter;
                slot.order = order as u32;
                slot.group = GROUP_ASSETS;
                slot.selected = order == 0;
                slot.collapsed = false;
            }
        }
        if let Some(slot) = saved.slot_mut(PanelId::Cast) {
            slot.dock = Dock::RightOuter;
            slot.home = Dock::RightOuter;
            slot.order = 2;
            slot.group = 999;
            slot.selected = true;
            slot.collapsed = false;
        }

        saved.fill_gaps();

        assert_eq!(saved.version, LAYOUT_VERSION);
        assert_eq!(
            saved.dock_of(PanelId::Cast),
            Dock::RightOuter,
            "the user's own arrangement was disturbed"
        );
        let inspector = saved
            .section_of(PanelId::Properties)
            .expect("Properties is on screen");
        assert!(
            !inspector.panels.contains(&PanelId::Library),
            "an untouched shape was assumed from a partial match"
        );
    }
}

#[cfg(test)]
mod group_tests {
    use super::*;

    /// **A panel stranded at the bottom of a column is put back.**
    ///
    /// Taken from a real layout. The Story panel arrived in a build whose
    /// "show me this panel" reached for `move_to` — the call for a *user*
    /// dragging a panel, which appends to the end of a column in a section of
    /// its own. So it ended up at row ten of a right-hand column, alone,
    /// selected, unrolled, and below the fold: open by every measure the code
    /// had, and invisible to the person who asked for it.
    ///
    /// `fill_gaps` could not fix it, because it fills *gaps* and the slot was
    /// present. Hence the migration.
    #[test]
    fn a_story_panel_stranded_at_the_bottom_is_put_back() {
        let mut saved = Workspace::animate();
        saved.version = VERSION_TAB_GROUPS;
        // Exactly what `move_to` left behind.
        let last = saved
            .slots
            .iter()
            .filter(|s| s.dock == Dock::Right)
            .map(|s| s.order)
            .max()
            .expect("a right column");
        let lone = saved.next_group(Dock::Right);
        if let Some(slot) = saved.slot_mut(PanelId::Story) {
            slot.order = last + 1;
            slot.group = lone;
            slot.selected = true;
        }

        saved.fill_gaps();

        let section = saved
            .section_of(PanelId::Story)
            .expect("the Story panel is on screen");
        assert!(
            section.panels.contains(&PanelId::Depth),
            "the Story panel is still in a section of its own: {:?}",
            section.panels
        );
        assert_eq!(
            section.front,
            PanelId::Story,
            "put back, but behind another tab"
        );
        assert!(!section.collapsed, "put back into a rolled-up section");
    }

    /// **Revealing a hidden panel opens it where it belongs**, not at the end
    /// of whatever column it lands in — which is where `move_to` puts it, and
    /// which on a long column is off the bottom of the screen.
    #[test]
    fn revealing_a_hidden_panel_puts_it_in_its_own_section() {
        let mut workspace = Workspace::animate();
        workspace.move_to(PanelId::Story, Dock::Hidden);
        assert!(!workspace.is_open(PanelId::Story));

        workspace.reveal(PanelId::Story);

        assert!(workspace.is_open(PanelId::Story));
        let section = workspace.section_of(PanelId::Story).expect("on screen");
        assert!(
            section.panels.contains(&PanelId::Depth),
            "reveal dumped it in a section of its own: {:?}",
            section.panels
        );
        assert_eq!(section.front, PanelId::Story);

        // And its row is the designed one rather than the end of the column.
        let last = workspace
            .slots
            .iter()
            .filter(|s| s.dock == Dock::Right)
            .map(|s| s.order)
            .max()
            .expect("a right column");
        let mine = workspace.slot(PanelId::Story).expect("a slot").order;
        assert!(
            mine < last,
            "the panel came back at the bottom of the column (row {mine} of {last})"
        );
    }

    /// **Revealing a panel puts its section at the top of the column, lit.**
    ///
    /// Asked for in as many words: a panel chosen off a menu should be the
    /// first thing in its column and obviously the thing that just arrived.
    /// The whole section goes, so the tabs it shares stay together.
    #[test]
    fn revealing_a_panel_raises_its_section_and_lights_it_up() {
        let mut workspace = Workspace::animate();
        let was_first = workspace.sections(Dock::Right)[0].front;
        assert_ne!(was_first, PanelId::Story, "Story already starts at the top");

        workspace.reveal(PanelId::Story);

        let top = &workspace.sections(Dock::Right)[0];
        assert_eq!(top.front, PanelId::Story, "not at the top of the column");
        assert!(
            top.panels.contains(&PanelId::Depth),
            "the section came apart on the way up: {:?}",
            top.panels
        );
        assert_eq!(workspace.highlight, Some(PanelId::Story));
        // What was first is now second, and nothing else changed order.
        assert_eq!(workspace.sections(Dock::Right)[1].front, was_first);

        // A locked layout is not rearranged, but the panel is still pointed at.
        let mut locked = Workspace::animate();
        locked.locked = true;
        locked.reveal(PanelId::Story);
        assert_eq!(locked.sections(Dock::Right)[0].front, was_first);
        assert_eq!(locked.highlight, Some(PanelId::Story));
    }

    /// **Dropping a panel between two sections docks it there.**
    #[test]
    fn dock_at_puts_a_panel_above_the_section_it_was_dropped_on() {
        let mut workspace = Workspace::animate();
        let properties = workspace.slot(PanelId::Properties).unwrap().group;

        workspace.dock_at(PanelId::Library, Dock::Right, Some(properties));

        let side = workspace.on(Dock::Right);
        let at = side
            .iter()
            .position(|p| *p == PanelId::Library)
            .expect("docked right");
        assert_eq!(
            side[at + 1],
            PanelId::Properties,
            "not directly above Properties: {side:?}"
        );
        assert_eq!(
            workspace.section_of(PanelId::Library).unwrap().panels,
            vec![PanelId::Library],
            "it should be a section of its own"
        );

        // No section named: the bottom of the column.
        workspace.dock_at(PanelId::Assets, Dock::Right, None);
        assert_eq!(workspace.on(Dock::Right).last(), Some(&PanelId::Assets));
    }

    /// **Dropping a panel on the stage floats it there.**
    #[test]
    fn float_at_places_the_window_where_it_was_dropped() {
        let mut workspace = Workspace::animate();
        workspace.float_at(PanelId::Library, (100.0, 200.0));
        assert_eq!(workspace.dock_of(PanelId::Library), Dock::Float);
        assert_eq!(
            workspace.slot(PanelId::Library).unwrap().float_pos,
            (100.0, 200.0)
        );
        // Already floating: the window moves rather than being re-made.
        let group = workspace.slot(PanelId::Library).unwrap().group;
        workspace.float_at(PanelId::Library, (10.0, 20.0));
        assert_eq!(workspace.slot(PanelId::Library).unwrap().group, group);
        assert_eq!(
            workspace.slot(PanelId::Library).unwrap().float_pos,
            (10.0, 20.0)
        );
    }

    /// **Revealing a panel asks its column to scroll to it.**
    ///
    /// Open, fronted and unrolled are not enough on a column taller than the
    /// screen — and the Story panel sits under five others in the right-hand
    /// column, which on a 1080-pixel screen is exactly that. This was the
    /// second time "Direct a Story" was reported as doing nothing.
    #[test]
    fn revealing_a_panel_asks_its_column_to_scroll_to_it() {
        let mut workspace = Workspace::animate();
        assert_eq!(workspace.scroll_to, None, "nothing has been asked for yet");

        workspace.reveal(PanelId::Story);
        assert_eq!(workspace.scroll_to, Some(PanelId::Story));

        // A request, not a layout: it does not survive a save.
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = dir.path().join("layout.json");
        workspace.save_to(&path);
        assert_eq!(Workspace::load_from(&path).scroll_to, None);
    }

    /// The default arrangement keeps inspector and contextual utility controls
    /// in compact tab stacks.
    #[test]
    fn the_occasional_panels_share_one_section() {
        let workspace = Workspace::animate();
        let section = workspace
            .section_of(PanelId::Depth)
            .expect("Layer Depth is on screen");

        for id in [
            PanelId::Story,
            PanelId::Depth,
            PanelId::Rig,
            PanelId::Lighting,
            PanelId::Sound,
        ] {
            assert!(section.panels.contains(&id), "{id:?} is not in the section");
        }
        assert!(section.is_tabbed());
        assert_eq!(section.front, PanelId::Story, "no tab is at the front");
        assert!(
            !section.collapsed,
            "a tabbed section that starts rolled up shows nothing at all"
        );

        // Five panels, one section. The right column holds Layers, the
        // inspector's eight tabs and these five, and the grouping makes that
        // three sections rather than fourteen.
        let inspector = workspace
            .section_of(PanelId::Properties)
            .expect("the inspector is on screen");
        assert!(inspector.panels.contains(&PanelId::Filters));
        assert_eq!(inspector.front, PanelId::Properties);
        assert_eq!(workspace.sections(Dock::Right).len(), 3);
    }

    /// **Every section has exactly one front tab, always.**
    ///
    /// A section with none draws an empty body under a strip of tabs, which is
    /// indistinguishable from a panel that has stopped working.
    #[test]
    fn every_section_shows_exactly_one_of_its_panels() {
        let mut workspace = Workspace::animate();
        // Put it through everything that can disturb a section.
        workspace.group_with(PanelId::Color, PanelId::Layers);
        workspace.select_tab(PanelId::Color);
        workspace.ungroup(PanelId::Rig);
        workspace.move_to(PanelId::Filters, Dock::Left);
        workspace.toggle(PanelId::Sound);
        workspace.toggle(PanelId::Sound);

        for dock in [Dock::Left, Dock::Right, Dock::RightOuter, Dock::Bottom] {
            for section in workspace.sections(dock) {
                assert!(!section.panels.is_empty(), "an empty section in {dock:?}");
                assert!(
                    section.panels.contains(&section.front),
                    "{dock:?} has a section whose front tab is not in it"
                );
                let fronts = section
                    .panels
                    .iter()
                    .filter(|id| workspace.slot(**id).is_some_and(|s| s.selected))
                    .count();
                assert_eq!(fronts, 1, "{:?} has {fronts} front tabs", section.panels);
            }
        }
    }

    /// Grouping puts one panel into another's section and brings it forward —
    /// a tab you asked for and cannot see is one that did not move.
    #[test]
    fn grouping_joins_a_section_and_comes_to_the_front() {
        let mut workspace = Workspace::animate();
        workspace.group_with(PanelId::Assets, PanelId::Layers);

        let section = workspace
            .section_of(PanelId::Layers)
            .expect("the Layers panel is on screen");
        assert!(section.panels.contains(&PanelId::Assets));
        assert_eq!(section.front, PanelId::Assets);
        assert_eq!(workspace.dock_of(PanelId::Assets), Dock::Right);

        // And the section it left — the inspector stack — still shows
        // something.
        let inspector = workspace
            .section_of(PanelId::Properties)
            .expect("the inspector stack is still there");
        assert!(!inspector.panels.contains(&PanelId::Assets));
        assert_eq!(inspector.front, PanelId::Properties);
    }

    /// Ungrouping gives a tab a section of its own, and leaves the old one
    /// with a front tab.
    #[test]
    fn ungrouping_gives_a_panel_a_section_of_its_own() {
        let mut workspace = Workspace::animate();
        workspace.select_tab(PanelId::Sound);
        workspace.ungroup(PanelId::Sound);

        let sound = workspace
            .section_of(PanelId::Sound)
            .expect("still on screen");
        assert!(!sound.is_tabbed());
        assert_eq!(sound.front, PanelId::Sound);

        let utility = workspace
            .section_of(PanelId::Depth)
            .expect("still on screen");
        assert!(!utility.panels.contains(&PanelId::Sound));
        assert!(utility.panels.contains(&utility.front));
    }

    /// A panel alone in its section has nothing to leave, and asking must not
    /// disturb the layout.
    #[test]
    fn ungrouping_a_lone_panel_does_nothing() {
        let mut workspace = Workspace::animate();
        let before = workspace.clone();
        workspace.ungroup(PanelId::Layers);
        assert_eq!(workspace, before);
    }

    /// Clicking a tab is not moving a panel, so it works while locked — the
    /// same rule that lets a locked layout still open and close a panel.
    #[test]
    fn a_locked_layout_still_lets_tabs_be_clicked_but_not_regrouped() {
        let mut workspace = Workspace::animate();
        workspace.locked = true;

        workspace.select_tab(PanelId::Sound);
        assert_eq!(
            workspace.section_of(PanelId::Sound).map(|s| s.front),
            Some(PanelId::Sound),
            "a tab could not be brought forward in a locked layout"
        );

        let before = workspace.clone();
        workspace.group_with(PanelId::Layers, PanelId::Properties);
        workspace.ungroup(PanelId::Sound);
        assert_eq!(workspace, before, "a locked layout was regrouped");
    }

    /// Rolling up a section rolls up all of it: what is hidden is the one body
    /// under the tabs, and a section half rolled up is not a state that exists.
    #[test]
    fn rolling_up_a_section_takes_every_tab_with_it() {
        let mut workspace = Workspace::animate();
        workspace.toggle_collapsed(PanelId::Depth);

        for id in [PanelId::Depth, PanelId::Rig, PanelId::Sound] {
            assert!(workspace.is_collapsed(id), "{id:?} disagreed");
        }
        assert!(
            workspace
                .section_of(PanelId::Rig)
                .is_some_and(|s| s.collapsed)
        );

        // And clicking a tab in a rolled-up section leaves it rolled up.
        workspace.select_tab(PanelId::Sound);
        assert!(
            workspace
                .section_of(PanelId::Sound)
                .is_some_and(|s| s.collapsed),
            "clicking a tab silently opened the section"
        );
    }

    /// Moving a panel to another side gives it a section of its own there —
    /// it must not silently join whatever group number it happens to match.
    #[test]
    fn a_panel_moved_to_another_side_lands_in_its_own_section() {
        let mut workspace = Workspace::animate();
        workspace.move_to(PanelId::Sound, Dock::RightOuter);

        let section = workspace.section_of(PanelId::Sound).expect("on screen");
        assert!(
            !section.is_tabbed(),
            "it joined {:?} without being asked",
            section.panels
        );
        // The Library and Assets are still together, and still showing one.
        let library = workspace.section_of(PanelId::Library).expect("on screen");
        assert!(library.panels.contains(&PanelId::Assets));
    }

    /// A group survives being undocked: the section floats as one window.
    #[test]
    fn a_grouped_section_can_be_floated_together() {
        let mut workspace = Workspace::animate();
        workspace.group_with(PanelId::Assets, PanelId::Layers);
        for id in [PanelId::Layers, PanelId::Assets] {
            workspace.move_to(id, Dock::Float);
        }
        // Moved one at a time they each get their own section, which is right:
        // `move_to` is "send this panel there", not "send its section there".
        // Re-grouping them floats them as one window.
        workspace.group_with(PanelId::Assets, PanelId::Layers);

        let floating = workspace.sections(Dock::Float);
        assert_eq!(floating.len(), 1, "two windows, not one");
        assert_eq!(floating[0].panels.len(), 2);
    }

    /// Every panel is reachable: no panel may be left in a section that never
    /// shows it, and every open panel is in exactly one section.
    #[test]
    fn every_open_panel_belongs_to_exactly_one_section() {
        let workspace = Workspace::animate();
        for id in PanelId::ALL {
            if !workspace.is_open(id) {
                continue;
            }
            let found: Vec<_> = [Dock::Left, Dock::Right, Dock::RightOuter, Dock::Bottom]
                .into_iter()
                .flat_map(|d| workspace.sections(d))
                .filter(|s| s.panels.contains(&id))
                .collect();
            assert_eq!(found.len(), 1, "{id:?} is in {} sections", found.len());
        }
    }

    #[test]
    fn workspace_round_trips_ai_settings() {
        let mut workspace = Workspace::animate();
        workspace.ai = AiSettings {
            backend: Some(buzz_ai::llm::Backend::OpenAiCompatible {
                base_url: "http://127.0.0.1:1234/v1".into(),
            }),
            model: Some("google/gemma-4-12b".into()),
            vision_model: Some("google/gemma-4-12b".into()),
            embedding_model: Some("text-embedding-nomic-embed-text-v1.5".into()),
            auto_detect: false,
            low_reasoning: false,
        };

        let json = serde_json::to_string_pretty(&workspace).expect("serializes to json");
        let restored: Workspace = serde_json::from_str(&json).expect("deserializes from json");

        assert_eq!(workspace.ai, restored.ai);
    }

    /// Stage 6, items 1 and 5: UI Size and reduced motion are per-person
    /// preferences, so they have to survive the same save/load round trip as
    /// the theme and the keymap do, and a layout saved before either existed
    /// must not crash on load — old files have neither key at all.
    #[test]
    fn ui_scale_and_reduced_motion_round_trip_and_old_layouts_load() {
        let mut workspace = Workspace::animate();
        workspace.ui_scale = 1.5;
        workspace.reduce_motion = true;

        let json = serde_json::to_string_pretty(&workspace).expect("serializes to json");
        let restored: Workspace = serde_json::from_str(&json).expect("deserializes from json");
        assert_eq!(restored.ui_scale, 1.5);
        assert!(restored.reduce_motion);

        // What a file saved before either field existed looks like: neither
        // key present at all, not merely `null` or a default value written
        // out.
        let mut old_shape = serde_json::to_value(Workspace::animate()).expect("serialises");
        let map = old_shape.as_object_mut().expect("an object");
        map.remove("ui_scale");
        map.remove("reduce_motion");
        let from_before: Workspace =
            serde_json::from_value(old_shape).expect("a file with neither key still loads");
        assert_eq!(from_before.ui_scale, 1.0);
        assert!(!from_before.reduce_motion);
    }

    /// **Floating the inspector floats the whole section**, not just its
    /// front tab — all eight of Properties, Filters, Tool Options, Color,
    /// Swatches, Library, Assets and Cast arrive in one window.
    #[test]
    fn the_inspector_floats_as_one_window() {
        let mut workspace = Workspace::animate();
        workspace.float_section_at(PanelId::Properties, (200.0, 150.0));

        let floating = workspace.sections(Dock::Float);
        assert_eq!(floating.len(), 1, "one window, not several");
        assert_eq!(
            floating[0].panels.len(),
            9,
            "the whole inspector should have floated: {:?}",
            floating[0].panels
        );
        assert_eq!(floating[0].front, PanelId::Properties);
        for id in [
            PanelId::Properties,
            PanelId::Filters,
            PanelId::ToolOptions,
            PanelId::Library,
            PanelId::Assets,
            PanelId::Cast,
        ] {
            let slot = workspace.slot(id).expect("still on screen");
            assert_eq!(slot.dock, Dock::Float);
            assert_eq!(slot.float_pos, (200.0, 150.0));
        }
    }

    /// **Tabbing the inspector in with the Library groups all eight panels**,
    /// with Properties still in front. The default already docks the two
    /// together (Impl W's one tab stack), so this also covers the operation
    /// being a no-op on an already-merged pair rather than duplicating tabs
    /// or losing one.
    #[test]
    fn the_inspector_tabs_in_with_the_library() {
        let mut workspace = Workspace::animate();
        workspace.group_section_with(PanelId::Properties, PanelId::Library);

        assert_eq!(workspace.dock_of(PanelId::Properties), Dock::Right);
        let section = workspace
            .section_of(PanelId::Properties)
            .expect("on screen");
        assert_eq!(section.front, PanelId::Properties);
        for id in [
            PanelId::Library,
            PanelId::Assets,
            PanelId::Cast,
            PanelId::Properties,
            PanelId::Filters,
            PanelId::ToolOptions,
            PanelId::Color,
            PanelId::Swatches,
            PanelId::Textures,
        ] {
            assert!(
                section.panels.contains(&id),
                "{id:?} missing from the merged section: {:?}",
                section.panels
            );
        }
        assert_eq!(section.panels.len(), 9);
    }

    /// **A floated inspector docks back as one section**, in the same tab
    /// order it floated with.
    #[test]
    fn a_floated_inspector_docks_back_whole() {
        let mut workspace = Workspace::animate();
        workspace.float_section_at(PanelId::Properties, (200.0, 150.0));

        workspace.dock_section_at(PanelId::Properties, Dock::Right, None);

        assert_eq!(workspace.dock_of(PanelId::Properties), Dock::Right);
        let section = workspace
            .section_of(PanelId::Properties)
            .expect("docked");
        assert_eq!(section.front, PanelId::Properties);
        assert_eq!(section.panels.len(), 9);
        for id in [
            PanelId::Properties,
            PanelId::Filters,
            PanelId::ToolOptions,
            PanelId::Color,
            PanelId::Swatches,
            PanelId::Textures,
            PanelId::Library,
            PanelId::Assets,
            PanelId::Cast,
        ] {
            assert!(section.panels.contains(&id));
        }
    }

    /// **Reset Layout brings a moved inspector home**, whole and in the
    /// default place.
    #[test]
    fn reset_layout_brings_the_inspector_home() {
        let mut workspace = Workspace::animate();
        workspace.float_section_at(PanelId::Properties, (200.0, 150.0));
        assert_eq!(workspace.dock_of(PanelId::Properties), Dock::Float);

        workspace.reset_layout();

        assert_eq!(workspace.dock_of(PanelId::Properties), Dock::Right);
        let section = workspace
            .section_of(PanelId::Properties)
            .expect("back on screen");
        assert_eq!(section.front, PanelId::Properties);
        assert!(section.panels.contains(&PanelId::Filters));
        assert!(section.panels.contains(&PanelId::ToolOptions));
    }

    /// **A moved inspector survives a save and load** — the whole-section
    /// move is ordinary slot state, so the round trip needs nothing special.
    #[test]
    fn a_moved_inspector_survives_save_and_load() {
        let mut workspace = Workspace::animate();
        workspace.group_section_with(PanelId::Properties, PanelId::Library);

        let json = serde_json::to_string(&workspace).expect("serialise");
        let restored: Workspace = serde_json::from_str(&json).expect("deserialise");

        assert_eq!(restored.dock_of(PanelId::Properties), Dock::Right);
        let section = restored
            .section_of(PanelId::Properties)
            .expect("still on screen");
        assert_eq!(section.front, PanelId::Properties);
        assert_eq!(section.panels.len(), 9);
    }

    /// The layout the last build shipped: Color and Swatches tabbed together
    /// in a section of their own, below the inspector.
    fn palette_apart() -> Workspace {
        let mut workspace = Workspace::animate();
        let order = |workspace: &Workspace| {
            workspace
                .slots
                .iter()
                .map(|s| s.order)
                .max()
                .unwrap_or(0)
        };
        // Push the pair to the end of the column, under the inspector, in a
        // group nothing else shares — which is what version 7 shipped.
        let base = order(&workspace) + 1;
        for (i, id) in [PanelId::Color, PanelId::Swatches].into_iter().enumerate() {
            let slot = workspace.slot_mut(id).expect("in the default layout");
            slot.group = GROUP_PALETTE;
            slot.selected = i == 0;
            slot.order = base + i as u32;
        }
        workspace.version = VERSION_SEQUENCE_PANEL;
        workspace
    }

    /// **Color and Swatches fold into the inspector**, beside Tool Options,
    /// for a saved layout that still has them where the last default put them.
    #[test]
    fn the_palette_folds_into_the_inspector_once() {
        let mut workspace = palette_apart();
        assert_ne!(
            workspace.section_of(PanelId::Color).map(|s| s.group),
            workspace.section_of(PanelId::Properties).map(|s| s.group),
            "the fixture must start with the palette apart"
        );

        workspace.fill_gaps();

        let section = workspace
            .section_of(PanelId::Properties)
            .expect("on screen");
        assert_eq!(section.front, PanelId::Properties, "Properties stays in front");
        let tool = section
            .panels
            .iter()
            .position(|id| *id == PanelId::ToolOptions)
            .expect("Tool Options is in the inspector");
        assert_eq!(
            section.panels[tool + 1..tool + 3],
            [PanelId::Color, PanelId::Swatches],
            "Color and Swatches tab in straight after Tool Options: {:?}",
            section.panels
        );
        assert_eq!(workspace.version, LAYOUT_VERSION);
    }

    /// …and a palette the user has moved is theirs: left where it is.
    #[test]
    fn a_moved_palette_is_left_where_the_user_put_it() {
        let mut workspace = palette_apart();
        workspace.move_section(PanelId::Color, Dock::Left);
        let before = workspace.section_of(PanelId::Color).expect("on screen");

        workspace.fill_gaps();

        assert_eq!(workspace.dock_of(PanelId::Color), Dock::Left);
        assert_eq!(
            workspace.section_of(PanelId::Color).expect("on screen").panels,
            before.panels
        );
    }

    /// The default arrangement already has them in the inspector.
    #[test]
    fn the_default_inspector_holds_the_palette() {
        let workspace = Workspace::animate();
        let section = workspace
            .section_of(PanelId::Properties)
            .expect("on screen");
        assert!(section.panels.contains(&PanelId::Color));
        assert!(section.panels.contains(&PanelId::Swatches));
        assert_eq!(section.front, PanelId::Properties);
    }
}
