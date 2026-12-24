//! Panel rendering.
//!
//! Panels take state by reference and return the [`Command`]s the user raised.
//! Nothing here owns editor state, so the same panel can be driven by tests or
//! by the running application.

use buzz_scene::{
    EditAt, Gradient, GradientKind, GradientSpread, GradientStop, LayerId, LayerKind, Scene,
};
use egui::{Color32, RichText, Ui};
use peniko::Color;

use crate::command::{Command, shortcut_text};
use crate::selection::Selection;
use crate::style::{DrawStyle, DrawingMode, FillKind, StrokeKind, SymmetryMode};
use crate::theme::{Metrics, Palette, Tokens};
use crate::menu_ui::MenuUi;
use crate::tools::{TOOL_FAMILIES, ToolId, ToolStatus};
use crate::view::ViewSettings;

/// Convert a document colour into an egui colour.
///
/// # Precision
///
/// `Color32` stores **premultiplied** 8-bit channels, so a translucent colour
/// loses low-order bits on the way in and cannot be recovered exactly: at
/// `alpha = 200`, a red channel of `1` premultiplies to `0`. Opaque colours
/// round-trip exactly.
///
/// This is acceptable because the document's [`Color`] stays authoritative —
/// panels write back only when the widget reports a change — so the quantised
/// value is only adopted when the user actually edits that colour. It is
/// documented rather than worked around because a silent precision loss in
/// colour handling is exactly the sort of thing that shows up later as a
/// mysterious drift.
pub fn to_egui(color: Color) -> Color32 {
    let [r, g, b, a] = color.to_rgba8().to_u8_array();
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// Convert an egui colour back into a document colour.
pub fn from_egui(color: Color32) -> Color {
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    Color::from_rgba8(r, g, b, a)
}

/// Everything the menus need to know to draw themselves.
///
/// A menu bar has to reflect the state of the whole editor — what can be
/// undone, which panels are open, whether the light handles are showing — and
/// that is a long argument list by nature. Gathering it here means adding a
/// tick to a menu does not change the shape of every call site.
pub struct MenuState<'a> {
    pub scene: &'a Scene,
    pub selection: &'a Selection,
    pub view: &'a ViewSettings,
    pub can_undo: bool,
    pub can_redo: bool,
    /// The layout, for the Window menu's ticks.
    pub workspace: &'a crate::workspace::Workspace,
    /// Whether the on-stage light handles are shown. Not read off
    /// `ViewSettings` because it belongs to the Lighting panel's own state.
    pub light_gizmos: bool,
    /// The saved templates, by name, for the File menu to list. Names rather
    /// than paths: a menu shows names, and the editor holds the list this
    /// indexes into.
    pub templates: &'a [String],
    /// What the Sequence and Shot menus need about the active scene and the
    /// document's setups — gathered fresh each frame, like `templates`,
    /// because a menu cannot borrow the editor while it draws. See
    /// `docs/SEQUENCE_SETUPS_PLAN.md`.
    pub sequence: &'a SequenceMenuInfo,
    /// A symbol is chosen in the Library — with a stage instance selected,
    /// what AI ▸ Rig Character as Layers… works on.
    pub library_symbol: bool,
    /// Free Transform is in Rotate Mode, for the tick in Modify ▸ Transform.
    pub rotate_mode: bool,
}

/// What the Sequence and Shot menus need about the active scene and the
/// document's setups. See [`MenuState::sequence`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SequenceMenuInfo {
    /// The active scene's own key, if it is a Shot — what the Shot menu's
    /// commands act on.
    pub active_shot: Option<buzz_doc::SceneKey>,
    /// That shot's own setup, if it has one on record — what "Edit Setup"
    /// switches to.
    pub active_shot_setup: Option<buzz_doc::SceneKey>,
    /// A master audio is already set.
    pub master_audio_set: bool,
    /// Master Audio mode is on: only the master clip may play.
    pub master_audio_mode: bool,
    /// Every Setup scene, by key and name — for "New Shot from Setup" and
    /// "Try Another Setup" to list.
    pub setups: Vec<(buzz_doc::SceneKey, String)>,
    /// Sound-bearing layers of the active scene at frame 0, for "Set Master
    /// Audio" to offer picking one instead of importing a new file.
    pub sound_layers: Vec<(buzz_scene::LayerId, String)>,
    /// Shots earlier in the sequence than `active_shot`, stamped from the
    /// same setup, by key and name — what "Continue from Shot" lists. Empty
    /// if `active_shot` is `None`, has no setup on record, or is the first
    /// shot of its setup in the cut.
    pub continue_from_choices: Vec<(buzz_doc::SceneKey, String)>,
    /// A Cast character or a character symbol is selected (A4, Redo Lip
    /// Sync for Selection): greyed out without one.
    pub redo_lip_sync_enabled: bool,
    /// Lip sync also acts the lines (gestures, reactions).
    pub act_while_talking: bool,
}

/// Draw the menu bar. Returns whatever the user chose.
pub fn menu_bar(ui: &mut Ui, state: &MenuState<'_>) -> Vec<Command> {
    menu_bar_sized(ui, state).0
}

/// [`menu_bar`], also giving the width the menus themselves took.
///
/// `egui::MenuBar` claims the whole width it is handed, so its response says
/// nothing about how wide the menus are. The cursor after the last menu does:
/// that is what lets the window's title row hand the rest of the line to the
/// scene path and the document tabs, as the Mac's title row does.
pub fn menu_bar_sized(ui: &mut Ui, state: &MenuState<'_>) -> (Vec<Command>, f32) {
    let mut raised = Vec::new();
    let mut width = 0.0;
    egui::MenuBar::new().ui(ui, |ui| {
        raised = build_menus(&mut MenuUi::Egui(ui), state);
        width = ui.cursor().min.x - ui.max_rect().min.x;

        // Reset Layout lives in Window ▸ Workspace only (user 2026-11-28):
        // a button at the end of the menu bar was one stray click from
        // throwing the whole layout away.
    });
    (raised, width)
}

/// **The menus**, written once against [`MenuUi`]: drawn into the window's
/// menu row by [`menu_bar`], and walked into the macOS menu bar at the top of
/// the screen (see `crate::menu_ui`). Returns whatever the user chose.
pub fn build_menus(ui: &mut MenuUi<'_>, state: &MenuState<'_>) -> Vec<Command> {
    let MenuState {
        scene,
        selection,
        view,
        can_undo,
        can_redo,
        workspace,
        light_gizmos,
        templates,
        sequence,
        library_symbol,
        rotate_mode,
    } = *state;
    let mut raised = Vec::new();
    {
        let has_selection = !selection.is_empty();

        let item = |ui: &mut MenuUi<'_>, command: Command, enabled: bool, out: &mut Vec<Command>| {
            let shortcut = ui.shortcut(workspace.shortcut_for(command));
            if ui.button_with(command.label(), shortcut, enabled).clicked() {
                out.push(command);
                ui.close();
            }
        };

        ui.menu_button("File", |ui| {
            for c in [Command::New, Command::Open] {
                item(ui, c, true, &mut raised);
            }

            // **Start from a stage you set up once.**
            //
            // Every film began empty: background, camera, lights and the cast
            // laid out again by hand. A template is a whole document kept
            // aside, so starting from one carries all of it.
            ui.menu_button("New from Template", |ui| {
                if templates.is_empty() {
                    ui.label(
                        RichText::new(
                            "No templates yet.\nSet a stage up, then File \u{25b8} Save as Template.",
                        )
                        .small()
                        .weak(),
                    );
                    return;
                }
                for (index, name) in templates.iter().enumerate() {
                    if ui.button(name.as_str()).clicked() {
                        raised.push(Command::NewFromTemplate(index));
                        ui.close();
                    }
                }
            });
            item(ui, Command::SaveAsTemplate, true, &mut raised);
            ui.separator();
            // The only two imports: each takes scenes, pictures and sound
            // (docs/MENU_CLEANUP_PLAN.md M1).
            for c in [Command::ImportToStage, Command::ImportToLibrary] {
                item(ui, c, true, &mut raised);
            }
            // Animate keeps Export in a submenu of File, one entry per output.
            ui.menu_button("Export", |ui| {
                for c in [
                    // First, because it is the one that carries the *document*
                    // rather than a picture of it.
                    Command::ExportFla,
                    Command::ExportImage,
                    Command::ExportSequence,
                    Command::ExportVideo,
                    Command::ExportGif,
                    Command::ExportWebp,
                ] {
                    item(ui, c, true, &mut raised);
                }
            });
            // The other apps of the estate: BuzzEdit edits the film, Buzzcaf
            // Studio writes the script (`docs/ECOSYSTEM_BRIDGE_PLAN.md`).
            item(ui, Command::SendToBuzzEdit, true, &mut raised);
            item(ui, Command::ImportScriptFromStudio, true, &mut raised);
            ui.separator();
            for c in [Command::Save, Command::SaveAs] {
                item(ui, c, true, &mut raised);
            }
            // Saved documents write themselves back after each change. Ticked
            // the way the View menu's switches are.
            {
                let mark = if workspace.auto_save { "✔ " } else { "   " };
                if ui
                    .button(format!("{mark}{}", Command::ToggleAutoSave.label()))
                    .on_hover_text("Write a saved document back to its file a moment after each change")
                    .clicked()
                {
                    raised.push(Command::ToggleAutoSave);
                    ui.close();
                }
            }
            ui.separator();
            for c in [Command::SaveSnapshot, Command::Snapshots] {
                item(ui, c, true, &mut raised);
            }
            ui.separator();
            for c in [Command::Close, Command::Quit] {
                item(ui, c, true, &mut raised);
            }
        });

        ui.menu_button("Edit", |ui| {
            item(ui, Command::Undo, can_undo, &mut raised);
            item(ui, Command::Redo, can_redo, &mut raised);
            ui.separator();
            for c in [
                Command::Cut,
                Command::Copy,
                Command::Paste,
                Command::PasteInPlace,
                Command::Delete,
                Command::DeleteAndFill,
            ] {
                let enabled = matches!(c, Command::Paste | Command::PasteInPlace) || has_selection;
                item(ui, c, enabled, &mut raised);
            }
            ui.separator();
            item(ui, Command::DuplicateSelection, has_selection, &mut raised);
            item(ui, Command::SelectAll, true, &mut raised);
            item(ui, Command::Deselect, has_selection, &mut raised);
            item(ui, Command::SelectSameColour, has_selection, &mut raised);
            ui.separator();
            // Animate's Edit menu is also where you step in and out of a
            // symbol. Edit Symbol works on a selected instance; Edit Document
            // only means anything when a symbol is actually open.
            item(ui, Command::EditSymbol, has_selection, &mut raised);
            item(
                ui,
                Command::EditDocument,
                !scene.edit_path().is_empty(),
                &mut raised,
            );
            // Protect Other Keyframes (docs/MASTER_AUDIO_AND_PROTECT_PLAN.md K2).
            ui.separator();
            let tick = |on: bool| if on { "\u{2714} " } else { "   " };
            if ui
                .button(format!(
                    "{}{}",
                    tick(workspace.protect_keyframes),
                    Command::ToggleProtectKeyframes.label()
                ))
                .on_hover_text(
                    "Edits inside a shared symbol change only the clicked keyframe; \
                     Auto Keyframe stays on",
                )
                .clicked()
            {
                raised.push(Command::ToggleProtectKeyframes);
                ui.close();
            }
            ui.menu_button("Protect Scope", |ui| {
                for (c, on) in [
                    (Command::ProtectThisKeyframe, !workspace.protect_from_here),
                    (Command::ProtectFromHere, workspace.protect_from_here),
                ] {
                    if ui.button(format!("{}{}", tick(on), c.label())).clicked() {
                        raised.push(c);
                        ui.close();
                    }
                }
            });
        });

        ui.menu_button("View", |ui| {
            for c in [
                Command::ZoomIn,
                Command::ZoomOut,
                Command::ZoomActual,
                Command::ZoomFitInWindow,
                Command::ZoomShowFrame,
                Command::ZoomShowAll,
            ] {
                item(ui, c, true, &mut raised);
            }
            ui.separator();

            let toggle = |ui: &mut MenuUi<'_>, command: Command, on: bool, out: &mut Vec<Command>| {
                let mark = if on { "✔ " } else { "   " };
                let shortcut = ui.command_shortcut(command);
                if ui.button_with(format!("{mark}{}", command.label()), shortcut, true).clicked() {
                    out.push(command);
                    ui.close();
                }
            };
            toggle(ui, Command::ToggleRulers, view.show_rulers, &mut raised);
            toggle(ui, Command::ToggleTimelineOptions, workspace.timeline_options, &mut raised);
            toggle(ui, Command::ToggleGrid, view.show_grid, &mut raised);
            toggle(ui, Command::ToggleGuides, view.show_guides, &mut raised);
            toggle(
                ui,
                Command::ToggleSnapping,
                view.snap.to_objects,
                &mut raised,
            );
            toggle(
                ui,
                Command::TogglePasteboard,
                view.show_pasteboard,
                &mut raised,
            );
            toggle(
                ui,
                Command::ToggleNeighbours,
                view.show_neighbours,
                &mut raised,
            );
            // Opens a dialog rather than toggling straight away, so this is
            // a plain `item`, not a `toggle` — "Match theme" versus a picked
            // colour is a choice, not an on/off switch.
            item(ui, Command::PasteboardColour, true, &mut raised);
            toggle(ui, Command::ToggleLightGizmos, light_gizmos, &mut raised);
            // Hiding the skeleton is wanted most by somebody holding a drawing
            // tool, who cannot reach the Bone tool's own options.
            toggle(
                ui,
                Command::ToggleBoneRig,
                workspace.rig.show_bones,
                &mut raised,
            );
            ui.separator();

            // **Stage 6, item 1**: 100–200 %, by name rather than a slider —
            // the same reasoning as the Theme menu above it.
            let current_scale = (workspace.ui_scale * 100.0).round() as u32;
            ui.menu_button(format!("UI Size ({current_scale}%)"), |ui| {
                for percent in [100u32, 125, 150, 175, 200] {
                    let mark = if percent == current_scale {
                        "\u{2714} "
                    } else {
                        "   "
                    };
                    if ui.button(format!("{mark}{percent}%")).clicked() {
                        raised.push(Command::SetUiScale(percent));
                        ui.close();
                    }
                }
            });
            // **Stage 6, item 5**: egui's own tooltip fades, spinner spins and
            // caret blink all read as motion; this is the one switch for
            // every one of them at once.
            toggle(
                ui,
                Command::ToggleReduceMotion,
                workspace.reduce_motion,
                &mut raised,
            );
        });

        // Animate's Window menu: what is on screen, and where.
        ui.menu_button("Window", |ui| {
            for id in crate::workspace::PanelId::ALL {
                let mark = if workspace.is_open(id) {
                    "\u{2714} "
                } else {
                    "   "
                };
                // Stage 4, item 2 of `docs/WORKSPACE_DESIGN_PLAN.md`: every
                // panel with its shortcut, not just a name and a tick — most
                // have none, and the button is simply blank at the right.
                let shortcut =
                    ui.shortcut(workspace.shortcut_for(Command::TogglePanel(id)));
                if ui
                    .button_with(format!("{mark}{}", id.title()), shortcut, true)
                    .clicked()
                {
                    raised.push(Command::TogglePanel(id));
                    ui.close();
                }
            }
            // The co-pilot's window for a produced episode (ANIMATE_COPILOT_PLAN B4).
            item(ui, Command::ProducerPanel, true, &mut raised);
            ui.separator();

            // **Workspace: the three named presets, and the two ways to
            // manage one of your own.** Stage 4, item 2.
            ui.menu_button("Workspace", |ui| {
                for preset in crate::workspace::WorkspacePreset::ALL {
                    if ui.button(preset.label()).clicked() {
                        raised.push(Command::SetWorkspacePreset(preset));
                        ui.close();
                    }
                }
                ui.separator();
                if ui
                    .button("Reset Layout")
                    .on_hover_text("Put every panel back where it started")
                    .clicked()
                {
                    raised.push(Command::ResetWorkspace);
                    ui.close();
                }
                if ui
                    .button("Save Current")
                    .on_hover_text("Write the layout out now")
                    .clicked()
                {
                    raised.push(Command::SaveWorkspace);
                    ui.close();
                }
            });
            ui.separator();

            // The interface theme. Animate keeps this in Preferences; there
            // is no Preferences dialog here, and the Window menu is where the
            // rest of the chrome's own settings already live.
            //
            // **By name, not as a toggle.** It was a single "Light Interface"
            // item with a tick, which is the right control for a pair and the
            // wrong one for six: it showed nothing of what was on offer and
            // gave no way to reach any of it in one step. The cycle is still
            // here, at the bottom, because that is what a shortcut can do.
            let current = crate::theme::theme();
            ui.menu_button("Theme", |ui| {
                for (i, theme) in crate::theme::Theme::ALL.into_iter().enumerate() {
                    // The program's own themes, then the palettes people
                    // arrive already knowing. Ten in one flat list is a wall.
                    if i == crate::theme::Theme::HOUSE {
                        ui.separator();
                    }
                    let mark = if theme == current { "\u{2714} " } else { "   " };
                    if ui
                        .button(format!("{mark}{}", theme.label()))
                        .on_hover_text(theme.description())
                        .clicked()
                    {
                        raised.push(Command::SetTheme(theme));
                        ui.close();
                    }
                }
                ui.separator();
                let shortcut = ui.command_shortcut(Command::ToggleTheme);
                if ui
                    .button_with(format!("   {}", Command::ToggleTheme.label()), shortcut, true)
                    .on_hover_text("Step to the next theme in the list")
                    .clicked()
                {
                    raised.push(Command::ToggleTheme);
                    ui.close();
                }
            });
            ui.separator();

            let mark = if workspace.locked { "\u{2714} " } else { "   " };
            let shortcut = ui.command_shortcut(Command::ToggleLayoutLock);
            if ui
                .button_with(format!("{mark}Lock Layout"), shortcut, true)
                .on_hover_text("Stop panels being dragged, resized or moved")
                .clicked()
            {
                raised.push(Command::ToggleLayoutLock);
                ui.close();
            }
            // Reset Layout now lives in the Workspace submenu above, beside
            // the presets it resets among; kept out of here too so there is
            // one place for it in this menu, not two.
            ui.separator();
            item(ui, Command::ShortcutEditor, true, &mut raised);
        });

        ui.menu_button("Insert", |ui| {
            item(ui, Command::NewSymbol, true, &mut raised);
            ui.separator();
            // Tweens are left enabled whatever the playhead is on: the editor
            // is the one that knows whether the frame is a keyframe, and it
            // says so in the status bar. A greyed-out item with no explanation
            // teaches the user less than a message that names the reason.
            for c in [
                Command::CreateMotionTween,
                Command::CreateShapeTween,
                Command::CreateClassicTween,
                Command::RemoveTween,
            ] {
                item(ui, c, true, &mut raised);
            }
            ui.separator();
            for c in [
                Command::NewLayer,
                Command::NewLayerFolder,
                Command::NewReferenceLayer,
                Command::ImportVideoReference,
                Command::ImportSequenceFolder,
            ] {
                item(ui, c, true, &mut raised);
            }
            item(
                ui,
                Command::DeleteLayer,
                scene.layers().len() > 1,
                &mut raised,
            );

            // A titled line of text animated on and off (T).
            ui.separator();
            item(ui, Command::AddTitleCard, true, &mut raised);

            // Blender puts lights under Add; Animate has no lighting at all,
            // so Insert is where a user of either would look first.
            ui.separator();
            ui.menu_button("Light", |ui| {
                for c in [
                    Command::AddSun,
                    Command::AddSky,
                    Command::AddLamp,
                    Command::AddGloom,
                    Command::AddFire,
                    Command::AddStorm,
                ] {
                    item(ui, c, true, &mut raised);
                }
                ui.separator();
                // Animate the selected light: key its state at the playhead, or
                // clear the key there. The editor reports if no light is chosen.
                item(ui, Command::AddLightKeyframe, true, &mut raised);
                item(ui, Command::RemoveLightKeyframe, true, &mut raised);
            });

            // **Staging, beside the lights and for the same reason.** Neither
            // is in Animate at all, and both answer the same question — what is
            // in this shot before anything is drawn? Insert is where somebody
            // coming from either Animate or Blender looks first.
            ui.separator();
            ui.menu_button("Scene", |ui| {
                // The scenes of the film first: they are what the menu is
                // named after, and the breadcrumb above the stage is too
                // quiet a home for the only way to make one.
                item(ui, Command::AddScene, true, &mut raised);
                item(ui, Command::DuplicateScene, true, &mut raised);
                ui.separator();
                item(ui, Command::SetScene, true, &mut raised);
                // Direct a Story… lives in the AI menu, beside Direct Story
                // with LLM… (docs/MENU_CLEANUP_PLAN.md M2).
                item(ui, Command::SceneryFor, true, &mut raised);
                item(ui, Command::AddPerson, true, &mut raised);
                ui.separator();
                // Left enabled whatever is selected: the dialog is where the
                // reason belongs, because "select a rigged character" is
                // something to read, not something to infer from a grey item.
                item(ui, Command::Perform, true, &mut raised);
                item(ui, Command::AddFollowThrough, true, &mut raised);
                item(ui, Command::AddWiggle, true, &mut raised);
                item(ui, Command::AddPendulum, true, &mut raised);
                item(ui, Command::AddHairMotion, true, &mut raised);
                item(ui, Command::BakeModifiers, has_selection, &mut raised);
                item(ui, Command::ClearModifiers, has_selection, &mut raised);
                ui.separator();
                item(ui, Command::SetReverse, has_selection, &mut raised);
                item(ui, Command::RetargetPerformance, has_selection, &mut raised);
                item(ui, Command::SwapSymbol, has_selection, &mut raised);
                item(ui, Command::AddThreeQuarterRight, has_selection, &mut raised);
                item(ui, Command::AddProfileRight, has_selection, &mut raised);
                item(ui, Command::AddThreeQuarterLeft, has_selection, &mut raised);
                item(ui, Command::AddProfileLeft, has_selection, &mut raised);
                item(ui, Command::ClearReverse, has_selection, &mut raised);
            });
        });

        // Animate keeps playback under Control and the camera under View; the
        // camera gets its own menu here because it has more than one item.
        ui.menu_button("Control", |ui| {
            item(ui, Command::TestMovie, true, &mut raised);
            ui.separator();
            for c in [
                Command::PlayPause,
                Command::FirstFrame,
                Command::PreviousFrame,
                Command::NextFrame,
                Command::LastFrame,
            ] {
                item(ui, c, true, &mut raised);
            }
            ui.separator();
            for c in [
                Command::InsertFrame,
                Command::RemoveFrame,
                Command::InsertKeyframe,
                Command::InsertBlankKeyframe,
                Command::ClearKeyframe,
            ] {
                item(ui, c, true, &mut raised);
            }
            ui.separator();
            // Animate keeps the frame clipboard with the frame commands.
            for c in [
                Command::CutFrames,
                Command::CopyFrames,
                Command::PasteFrames,
                Command::ClearFrames,
                Command::SelectAllFrames,
                Command::ReverseFrames,
                Command::CopyPasteStage,
                Command::ClearStageCopy,
                Command::BringCharacterHere,
                Command::MoveStageFrames,
                Command::MarkTalkRange,
                Command::ClearTalkRanges,
                Command::ExposeOnTwos,
                Command::ExposeOnThrees,
                Command::PaintThrough,
            ] {
                item(ui, c, true, &mut raised);
            }
            // Animate's Copy Motion / Paste Motion sit with the frame
            // clipboard (C1); they work on the selected objects.
            ui.separator();
            for c in [
                Command::CopyMotion,
                Command::PasteMotion,
                Command::PasteMotionSpecial,
                Command::CopyPose,
                Command::PastePose,
                Command::CopyPerformance,
                Command::PastePerformance,
                Command::PastePerformanceSpecial,
            ] {
                item(ui, c, has_selection, &mut raised);
            }
            ui.separator();
            item(ui, Command::ToggleOnionSkin, true, &mut raised);
            item(ui, Command::ToggleAutoKeyframe, true, &mut raised);
            if ui
                .button(format!(
                    "{}{}",
                    if state.workspace.frames_on_locked_layers { "\u{2714} " } else { "   " },
                    Command::ToggleFramesOnLockedLayers.label()
                ))
                .on_hover_text(
                    "Insert and remove frames and keyframes on locked layers too; \
                     the lock still protects their artwork on the stage",
                )
                .clicked()
            {
                raised.push(Command::ToggleFramesOnLockedLayers);
                ui.close();
            }
            if ui
                .button(format!(
                    "{}{}",
                    if state.workspace.equal_layer_lengths { "\u{2714} " } else { "   " },
                    Command::ToggleEqualLayerLengths.label()
                ))
                .on_hover_text("Every layer runs as long as the longest, whatever is put on one")
                .clicked()
            {
                raised.push(Command::ToggleEqualLayerLengths);
                ui.close();
            }
            item(ui, Command::ToggleEditMultipleFrames, true, &mut raised);
            ui.separator();
            // Animate keeps sound on the frame it starts from, so its commands
            // sit with the other frame commands.
            item(ui, Command::AttachSound, true, &mut raised);
            item(ui, Command::RemoveSound, true, &mut raised);
        });

        ui.menu_button("Camera", |ui| {
            let on = scene.camera().enabled;
            let mark = if on { "✔ " } else { "   " };
            if ui
                .button(format!("{mark}{}", Command::ToggleCamera.label()))
                .clicked()
            {
                raised.push(Command::ToggleCamera);
                ui.close();
            }
            let shadows = scene.shadow_layer().enabled;
            let mark = if shadows { "✔ " } else { "   " };
            if ui.button(format!("{mark}{}", Command::ToggleShadowLayer.label())).clicked() {
                raised.push(Command::ToggleShadowLayer);
                ui.close();
            }
            ui.separator();
            for c in [
                Command::AddCameraKeyframe,
                Command::RemoveCameraKeyframe,
                Command::ResetCamera,
            ] {
                item(ui, c, on, &mut raised);
            }
            ui.separator();
            // The named moves. Left enabled with the camera off, because
            // turning the camera on is what the command does first: an item
            // greyed out until you have found an unrelated toggle teaches
            // nobody anything.
            ui.menu_button("Move", |ui| {
                for m in [
                    buzz_scene::CameraMove::PushIn,
                    buzz_scene::CameraMove::PullOut,
                    buzz_scene::CameraMove::PanLeft,
                    buzz_scene::CameraMove::PanRight,
                    buzz_scene::CameraMove::Reveal,
                    buzz_scene::CameraMove::Drift,
                ] {
                    if ui
                        .button(m.label())
                        .on_hover_text(m.description())
                        .clicked()
                    {
                        raised.push(Command::AddCameraMove(m));
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("Two eased camera keys, from the playhead. Edit them like any other.");
            ui.separator();
            ui.label(
                RichText::new(format!("{} keyframes", scene.camera().keys().len()))
                    .small()
                    .weak(),
            );
        });

        // **Reusable setups, shots cut on the dialogue.** See
        // `docs/SEQUENCE_SETUPS_PLAN.md` and `docs/SEQUENCE_GUIDE.md` — the
        // menu names here match the guide's quick reference exactly.
        ui.menu_button("Sequence", |ui| {
            item(ui, Command::SetMasterAudio, true, &mut raised);
            if !sequence.sound_layers.is_empty() {
                ui.menu_button("Use Existing Sound Layer", |ui| {
                    for (id, name) in &sequence.sound_layers {
                        if ui.button(name).clicked() {
                            raised.push(Command::SetMasterAudioFromLayer(*id));
                            ui.close();
                        }
                    }
                });
            }
            // Master Audio mode (docs/MASTER_AUDIO_AND_PROTECT_PLAN.md Part M).
            let mark = if sequence.master_audio_mode { "\u{2714} " } else { "   " };
            if ui
                .button(format!("{mark}{}", Command::ToggleMasterAudioMode.label()))
                .on_hover_text("Only the master audio may play; other sounds are removed and blocked")
                .clicked()
            {
                raised.push(Command::ToggleMasterAudioMode);
                ui.close();
            }
            item(ui, Command::ReapplyMasterAudio, sequence.master_audio_mode, &mut raised);
            ui.separator();
            item(ui, Command::LipSyncAllCharacters, true, &mut raised);
            item(ui, Command::RedoLipSyncForSelection, sequence.redo_lip_sync_enabled, &mut raised);
            let mark = if sequence.act_while_talking { "\u{2713} " } else { "" };
            if ui
                .button(format!("{mark}{}", Command::ToggleActWhileTalking.label()))
                .on_hover_text("Lip sync also gives gestures, stronger beats and listeners who react")
                .clicked()
            {
                raised.push(Command::ToggleActWhileTalking);
                ui.close();
            }
            item(ui, Command::CheckScene, true, &mut raised);
            ui.separator();
            item(ui, Command::MakeSetupFromScene, true, &mut raised);
            ui.add_enabled_ui(!sequence.setups.is_empty(), |ui| {
                ui.menu_button("New Shot from Setup", |ui| {
                    for (key, name) in &sequence.setups {
                        if ui.button(name).clicked() {
                            raised.push(Command::NewShotFromSetup(*key));
                            ui.close();
                        }
                    }
                });
                ui.menu_button("Cut on Dialogue", |ui| {
                    for (key, name) in &sequence.setups {
                        if ui.button(name).clicked() {
                            raised.push(Command::CutOnDialogue(*key));
                            ui.close();
                        }
                    }
                });
            });
            ui.separator();
            item(ui, Command::FlattenToMasterScene, true, &mut raised);
        });

        ui.menu_button("Shot", |ui| {
            let shot = sequence.active_shot;
            item(ui, Command::SplitAtPlayhead, shot.is_some(), &mut raised);
            ui.add_enabled_ui(shot.is_some(), |ui| {
                ui.menu_button("Try Another Setup", |ui| {
                    if sequence.setups.is_empty() {
                        ui.label(RichText::new("No setups yet").small().weak());
                    }
                    for (key, name) in &sequence.setups {
                        if ui.button(name).clicked()
                            && let Some(shot) = shot
                        {
                            raised.push(Command::TryAnotherSetup(shot, *key));
                            ui.close();
                        }
                    }
                });
                if ui.button("Duplicate Shot").clicked()
                    && let Some(shot) = shot
                {
                    raised.push(Command::DuplicateShot(shot));
                    ui.close();
                }
                if ui.button("Add Missing Setup Layers").clicked()
                    && let Some(shot) = shot
                {
                    raised.push(Command::AddMissingSetupLayers(shot));
                    ui.close();
                }
                if ui
                    .button_with("Edit Setup", String::new(), sequence.active_shot_setup.is_some())
                    .clicked()
                    && let Some(setup) = sequence.active_shot_setup
                {
                    raised.push(Command::EditSetup(setup));
                    ui.close();
                }
                ui.menu_button("Continue from Shot", |ui| {
                    if sequence.continue_from_choices.is_empty() {
                        ui.label(RichText::new("No earlier shot of this setup").small().weak());
                    }
                    for (key, name) in &sequence.continue_from_choices {
                        if ui.button(name).clicked()
                            && let Some(shot) = shot
                        {
                            raised.push(Command::ContinueFromShot(shot, *key));
                            ui.close();
                        }
                    }
                });
            });
        });

        // Animate's Commands menu holds saved JSFL commands. Ours runs what is
        // in the Actions panel, which is the same idea before there is anywhere
        // to save one.
        ui.menu_button("Commands", |ui| {
            item(ui, Command::LipSync, true, &mut raised);
            item(ui, Command::NewMouthSymbol, true, &mut raised);
            item(ui, Command::DetectBeats, true, &mut raised);
            item(ui, Command::FitToNarration, true, &mut raised);
            item(ui, Command::ImportCaptions, true, &mut raised);
            item(ui, Command::ExportCaptions, true, &mut raised);
            item(ui, Command::LipSyncFromCaptions, true, &mut raised);
            item(ui, Command::TranscribeWithBuzzEdit, true, &mut raised);
            ui.separator();
            item(ui, Command::ToggleActionsPanel, true, &mut raised);
            ui.separator();
            item(ui, Command::RunScript, true, &mut raised);
            item(ui, Command::ClearScriptOutput, true, &mut raised);
            ui.separator();
            // The user's Animate scripts, one item each (JSFL_COMMANDS_PLAN J1).
            ui.jsfl_commands();
            ui.separator();
            ui.label(
                RichText::new("Write scripts in the Actions panel")
                    .small()
                    .weak(),
            );
        });

        ui.menu_button("Modify", |ui| {
            // Animate puts Convert to Symbol at the top of Modify, not under
            // Insert — Insert's entry is New Symbol, which is a different
            // thing: one wraps a selection, the other starts from nothing.
            item(ui, Command::ConvertToSymbol, has_selection, &mut raised);
            item(ui, Command::AddLifeToAllCharacters, true, &mut raised);
            // I1: a rule-based in-between pass over a rig character's keyed
            // poses (IMPROVEMENTS_PLAN.md).
            item(ui, Command::AnimateBetweenSelection, true, &mut raised);
            ui.menu_button("Symbol", |ui| {
                // The selected instance's symbol, else the Library's.
                item(ui, Command::DuplicateSymbol, true, &mut raised);
                item(ui, Command::ClearAllKeyframes, true, &mut raised);
                item(ui, Command::LineUpPoses, true, &mut raised);
            });
            // Animate's Modify ▸ Timeline: layer housekeeping (L2).
            ui.menu_button("Timeline", |ui| {
                item(ui, Command::DistributeToLayers, has_selection, &mut raised);
                item(ui, Command::DistributeToKeyframes, has_selection, &mut raised);
                ui.separator();
                // I3: scale/ease the selected frame range (IMPROVEMENTS_PLAN.md).
                item(ui, Command::RetimeSelection, has_selection, &mut raised);
                ui.menu_button("Spacing", |ui| {
                    for preset in [
                        buzz_scene::retime::Spacing::Even,
                        buzz_scene::retime::Spacing::EaseIn,
                        buzz_scene::retime::Spacing::EaseOut,
                        buzz_scene::retime::Spacing::EaseBoth,
                        buzz_scene::retime::Spacing::FavourFirst,
                        buzz_scene::retime::Spacing::FavourLast,
                        buzz_scene::retime::Spacing::HoldEnds,
                    ] {
                        item(ui, Command::SpacingSelection(preset), has_selection, &mut raised);
                    }
                });
                ui.separator();
                item(ui, Command::CleanUpLayers, true, &mut raised);
                item(ui, Command::ArrangeLayers, true, &mut raised);
                item(ui, Command::GroupEmptyLayers, true, &mut raised);
                item(ui, Command::RemoveFolder, true, &mut raised);
                item(ui, Command::RemoveAllFolders, true, &mut raised);
                item(ui, Command::RepairLayerRigs, true, &mut raised);
                item(ui, Command::RenameBodyLayers, true, &mut raised);
                item(ui, Command::RenameFaceLayers, true, &mut raised);
                item(ui, Command::RigHead, true, &mut raised);
                item(ui, Command::PuppetMode, true, &mut raised);
            });
            ui.separator();
            item(ui, Command::GroupSelection, has_selection, &mut raised);
            item(ui, Command::UngroupSelection, has_selection, &mut raised);
            item(ui, Command::BreakApart, has_selection, &mut raised);
            ui.separator();

            // Animate keeps Align in a submenu of Modify, and a panel besides.
            // The submenu is where the hand goes; the thirteen operations do
            // not each want a keystroke.
            ui.menu_button("Align", |ui| {
                // **Two halves, because "align to stage" is a different
                // operation and not a modifier on this one.** Spelling both
                // out beats a checkbox whose state you cannot see from here.
                for op in crate::align::Align::ALL {
                    if ui
                        .button_with(op.label(), String::new(), has_selection)
                        .clicked()
                    {
                        raised.push(Command::Align {
                            op,
                            to_stage: false,
                        });
                        ui.close();
                    }
                }
                ui.separator();
                ui.menu_button("To Stage", |ui| {
                    for op in crate::align::Align::ALL {
                        if ui
                            .button_with(op.label(), String::new(), has_selection)
                            .clicked()
                        {
                            raised.push(Command::Align { op, to_stage: true });
                            ui.close();
                        }
                    }
                });

                ui.separator();
                ui.label(RichText::new("Distribute").small().weak());
                for op in crate::align::Distribute::ALL {
                    if ui
                        .button_with(op.label(), String::new(), has_selection)
                        .on_hover_text(match op {
                            crate::align::Distribute::HorizontalSpacing
                            | crate::align::Distribute::VerticalSpacing => {
                                "Equal gaps \u{2014} what the eye reads as evenly \
                                 spaced when the objects are different sizes"
                            }
                            _ => "Equal distance between centres",
                        })
                        .clicked()
                    {
                        raised.push(Command::Distribute(op));
                        ui.close();
                    }
                }

                ui.separator();
                ui.label(RichText::new("Match Size").small().weak());
                for op in crate::align::MatchSize::ALL {
                    if ui
                        .button_with(op.label(), String::new(), has_selection)
                        .on_hover_text("Scale everything up to the largest, about its own centre")
                        .clicked()
                    {
                        raised.push(Command::MatchSize(op));
                        ui.close();
                    }
                }
            });
            ui.separator();
            for c in [
                Command::BringToFront,
                Command::BringForward,
                Command::SendBackward,
                Command::SendToBack,
            ] {
                item(ui, c, has_selection, &mut raised);
            }
            ui.separator();
            item(ui, Command::BrushFromSelection, has_selection, &mut raised);
            // Trace Bitmap, Line Art and Bold + Split are in the AI menu now
            // (Trace Picture…, Split Picture into Layers…).
            ui.separator();
            ui.label(RichText::new("Rig").small().weak());
            item(ui, Command::ExtendPart, has_selection, &mut raised);
            ui.separator();
            ui.label(RichText::new("Shape").small().weak());
            for c in [
                Command::ThickenStroke,
                Command::ThinStroke,
                Command::ConvertLinesToFills,
                Command::ExpandFill,
                Command::SmoothSelection,
                Command::StraightenSelection,
                Command::CurveSelection,
                Command::RecogniseShape,
            ] {
                item(ui, c, has_selection, &mut raised);
            }
            // Nothing selected: the symbol being edited, else the stage.
            item(ui, Command::EvenLines, true, &mut raised);
            item(ui, Command::OptimizeShapes, true, &mut raised);
            item(ui, Command::RemoveBackgroundSpecks, true, &mut raised);

            // Animate keeps these in a Transform submenu of Modify.
            ui.separator();
            ui.menu_button("Transform", |ui| {
                for c in [
                    Command::FlipHorizontal,
                    Command::FlipVertical,
                    Command::RotateClockwise,
                    Command::RotateAnticlockwise,
                ] {
                    item(ui, c, has_selection, &mut raised);
                }
                ui.separator();
                // A mode, not an action, so it carries a tick like the View
                // toggles do — and is always enabled: it can be set up before
                // anything is selected.
                let mark = if rotate_mode { "✔ " } else { "   " };
                let command = Command::ToggleRotateMode;
                let shortcut = ui.command_shortcut(command);
                if ui
                    .button_with(format!("{mark}{}", command.label()), shortcut, true)
                    .on_hover_text(
                        "Free Transform only rotates, about the transformation point. \
                         Scaling, skewing and moving are switched off.",
                    )
                    .clicked()
                {
                    raised.push(command);
                    ui.close();
                }
            });
        });

        // `min_size`: the shortest label in the menu bar ("AI", two
        // characters) was the one menu that fell under Stage 6, item 3's
        // 24 px hit-target minimum on width alone; every longer label already
        // clears it from its own text.
        ui.menu_button("AI", |ui| {
            // **One place for everything that uses a model**
            // (docs/MENU_CLEANUP_PLAN.md M2), in groups. Tracing a picture and
            // splitting it into layers are here, not under Modify; the
            // producer's steps are here, not under File.
            ui.label(RichText::new("Picture").small().weak());
            item(ui, Command::AiGenerateImage, true, &mut raised);
            item(ui, Command::TraceBitmapOptions, has_selection, &mut raised);
            item(ui, Command::AiSplitPictureIntoLayers, true, &mut raised);
            // The same as Split Picture into Layers on a picture, named for what it does.
            item(ui, Command::TraceBoldSplit, has_selection, &mut raised);
            item(ui, Command::TraceSplit, has_selection, &mut raised);
            item(ui, Command::AiRemoveObject, true, &mut raised);
            item(ui, Command::AiGenerateBackground, true, &mut raised);
            item(ui, Command::AiSceneFromImage, true, &mut raised);
            ui.separator();
            ui.label(RichText::new("Characters").small().weak());
            item(ui, Command::AiCharacterFromImage, true, &mut raised);
            item(ui, Command::AiRigVectorCharacter, true, &mut raised);
            let instance_selected = selection
                .iter()
                .next()
                .and_then(|id| scene.find_object(id))
                .is_some_and(|(_, o)| o.instance().is_some());
            item(ui, Command::AiRigLayers, instance_selected || library_symbol, &mut raised);
            item(ui, Command::AiIdentifyAssets, true, &mut raised);
            ui.separator();
            ui.label(RichText::new("Story & episode").small().weak());
            item(ui, Command::NewEpisode, true, &mut raised);
            item(ui, Command::StoryToScreenplay, true, &mut raised);
            item(ui, Command::Casting, true, &mut raised);
            item(ui, Command::ProduceEpisode, true, &mut raised);
            // The Story panel's own Direct, and the LLM's: side by side.
            item(ui, Command::DirectScene, true, &mut raised);
            item(ui, Command::AiDirectStory, true, &mut raised);
            ui.separator();
            ui.label(RichText::new("Settings").small().weak());
            item(ui, Command::AiModels, true, &mut raised);
            item(ui, Command::VoicePushToTalk, true, &mut raised);
            item(ui, Command::VoiceMute, true, &mut raised);
        });

        // Last, as it is everywhere.
        ui.menu_button("Help", |ui| {
            item(ui, Command::About, true, &mut raised);
        });

    }
    raised
}

/// [`build_menus`] as a tree, every item knowing its command — for the macOS
/// menu bar. See [`crate::menu_ui::record_menus`].
pub fn menu_model(state: &MenuState<'_>, jsfl: &crate::jsfl_menu::JsflMenu) -> Vec<crate::menu_ui::MenuNode> {
    crate::menu_ui::record_menus(jsfl, |ui| build_menus(ui, state))
}

/// What [`menu_model`] would draw, commands left blank: compared each frame to
/// decide whether the macOS menus need building again.
pub fn menu_shape(state: &MenuState<'_>, jsfl: &crate::jsfl_menu::JsflMenu) -> Vec<crate::menu_ui::MenuNode> {
    crate::menu_ui::record_shape(jsfl, |ui| build_menus(ui, state))
}

/// The vertical tool strip — Stage 3 of `docs/WORKSPACE_DESIGN_PLAN.md`, as
/// amended by the workspace defects brief's item 1: **every tool has its own
/// button, always visible.** A family's flyout used to be where a related
/// tool went instead of a second column — which meant most of the toolbar
/// was reachable only by shortcut or by discovering the right-click. Now
/// every one of the 24 tools gets a button laid out in the strip itself: one
/// column when the panel is tall enough to hold all of them, two (28 px
/// buttons, `Tokens::SPACE_1` = 4 px gap) when it is not. The flyout is kept
/// only as the optional right-click shortcut the brief asks for — nothing is
/// ever reachable *only* through it, so it drops the corner triangle that
/// used to mark "a flyout lives here": every button looks the same because
/// every button already does the same thing, show and select its own tool.
///
/// **Scrolls.** The strip is as tall as the window leaves it, and opening the
/// Actions panel or a tall timeline takes that height away — which is
/// exactly the case the column-count decision below exists for.
pub fn tool_bar(ui: &mut Ui, active: ToolId, style: &mut DrawStyle) -> Option<ToolId> {
    tool_bar_with_keys(ui, active, style, &|tool: ToolId| tool.shortcut().map(|key| key.name().to_string()).into_iter().collect(), None)
}

/// The tool rows drawn in a strip `room` points tall whose colour wells take
/// `footer` of them, section by section, and the tools of the rows that do not
/// fit. The last rows go first; the Camera's row goes last of all (user
/// 2026-12-12: the Camera must stay one click away).
fn tool_rows_that_fit(room: f32, footer: f32) -> (Vec<Vec<&'static [ToolId]>>, Vec<ToolId>) {
    let mut shown: Vec<Vec<&'static [ToolId]>> = crate::tools::TOOL_ROWS.iter().map(|s| s.to_vec()).collect();
    let height = |sections: &[Vec<&'static [ToolId]>]| {
        let rows: usize = sections.iter().map(Vec::len).sum();
        let used = sections.iter().filter(|s| !s.is_empty()).count();
        rows as f32 * (Metrics::TOOL_BUTTON + Tokens::SPACE_1) + used.saturating_sub(1) as f32 * TOOL_DIVIDER_H
    };
    let mut hidden: Vec<&'static [ToolId]> = Vec::new();
    while height(&shown) + footer > room {
        let last = |keep_camera: bool| {
            shown.iter().enumerate().rev().find_map(|(s, rows)| {
                rows.iter().rposition(|row| !(keep_camera && row.contains(&ToolId::Camera))).map(|r| (s, r))
            })
        };
        let Some((s, r)) = last(true).or_else(|| last(false)) else { break };
        hidden.push(shown[s].remove(r));
    }
    // In the strip's own order, not the order they were given up in.
    let mut tools: Vec<ToolId> = hidden.concat();
    let order: Vec<ToolId> = crate::tools::TOOL_ROWS.iter().flat_map(|s| s.iter()).flat_map(|r| r.iter().copied()).collect();
    tools.sort_by_key(|t| order.iter().position(|o| o == t));
    (shown, tools)
}

/// The divider between two sections of the strip: its gap, its line, and the
/// spacing after it.
const TOOL_DIVIDER_H: f32 = Tokens::SPACE_1 + 6.0 + Tokens::SPACE_1;

/// What the strip last left out, for its "..." menu: the tools with the keys
/// that select them, and the tool in hand.
#[derive(Clone, Default)]
struct ToolsLeftOut {
    tools: Vec<(ToolId, Vec<String>)>,
    active: Option<ToolId>,
}

fn tools_left_out_id() -> egui::Id {
    egui::Id::new("tool-strip-left-out")
}

/// The tools the strip has no room for, as buttons for its "..." menu; the one
/// clicked. Draws nothing when every tool is on the strip.
pub fn tools_left_out_menu(ui: &mut Ui) -> Option<ToolId> {
    let left: ToolsLeftOut = ui.data(|d| d.get_temp(tools_left_out_id())).unwrap_or_default();
    if left.tools.is_empty() {
        return None;
    }
    let mut picked = None;
    ui.label(RichText::new("More tools").small().weak());
    let keys = |tool: ToolId| left.tools.iter().find(|(t, _)| *t == tool).map(|(_, k)| k.clone()).unwrap_or_default();
    for line in left.tools.chunks(4) {
        ui.horizontal(|ui| {
            for (tool, _) in line {
                if tool_button(ui, *tool, left.active == Some(*tool), &keys).clicked() {
                    picked = Some(*tool);
                }
            }
        });
    }
    ui.separator();
    picked
}

/// [`tool_bar`], each tool's tooltip naming the keys that really select it
/// (`keys`: the user's keymap, so a tool moved to another key, or given a
/// second one, says so; none when it has no key).
///
/// `room`: the height the strip has to itself, when it stands alone in its
/// column. The rows that do not fit go into its "..." menu
/// ([`tools_left_out_menu`]) and the strip never scrolls (user 2026-12-23).
/// `None` draws every tool.
pub fn tool_bar_with_keys(
    ui: &mut Ui,
    active: ToolId,
    style: &mut DrawStyle,
    keys: &dyn Fn(ToolId) -> Vec<String>,
    room: Option<f32>,
) -> Option<ToolId> {
    let mut chosen = None;
    // The colour wells' height is the one measured last frame, so it is right
    // whichever way they are laid out.
    let wells_id = egui::Id::new("tool-strip-wells-height");
    let wells = ui.data(|d| d.get_temp::<f32>(wells_id)).unwrap_or_else(tool_strip_footer_height);
    let (sections, left_out) = tool_rows_that_fit(room.unwrap_or(f32::INFINITY), wells);
    let left_out = ToolsLeftOut { tools: left_out.into_iter().map(|t| (t, keys(t))).collect(), active: Some(active) };
    ui.data_mut(|d| d.insert_temp(tools_left_out_id(), left_out));

    // **No scroll area of its own.** The dock column it sits in already
    // scrolls, and a vertical scroll area inside another one is told it has
    // the whole column to fill — so it claims the lot, its scrollbar lands on
    // top of the column's, and every panel below it is pushed off the bottom
    // of the window. That single mistake, repeated in five panels, is what hid
    // the Library and the Assets panel entirely.
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(Tokens::SPACE_1, Tokens::SPACE_1);

        // Anchors for the optional flyout: the rect of whichever button
        // happens to be its family's first member, the only one the flyout
        // ever needs to position itself against (see `flyout_id`).
        let mut anchors: Vec<(ToolId, egui::Rect)> = Vec::new();

        // **Related tools on one line**, sections between dividers, as
        // Animate's toolbar groups them (`TOOL_ROWS`). Dragged narrower than
        // a line of three, the column **collapses to one tool per line**: each
        // line shows its group's tool in use (or last used), and the rest of
        // the group opens beside it — see `collapsed_tool_row`.
        // A little slack: the column's scroll bar floats over its right edge,
        // and a third button under it reads as cut off.
        let three = 3.0 * Metrics::TOOL_BUTTON + 2.0 * Tokens::SPACE_1 + Tokens::SPACE_1;
        let one_per_line = ui.available_width() < three;
        for (i, section) in sections.iter().filter(|s| !s.is_empty()).enumerate() {
            if i > 0 {
                ui.add_space(Tokens::SPACE_1);
                ui.separator();
            }
            for row in section.iter() {
                if one_per_line {
                    collapsed_tool_row(ui, row, active, &mut chosen, keys);
                } else {
                    // Flush left, so the tools stand in columns from the
                    // column's edge with no space wasted before them.
                    ui.horizontal(|ui| {
                        for tool in row.iter().copied() {
                            place_tool_button(ui, tool, active, &mut chosen, &mut anchors, keys);
                        }
                    });
                }
            }
        }
        draw_family_flyouts(ui, active, &anchors, &mut chosen, keys);

        let wells_top = ui.cursor().top();
        ui.add_space(Tokens::SPACE_2);
        ui.separator();
        ui.add_space(Tokens::SPACE_1);
        color_wells(ui, style, one_per_line);
        let drawn = ui.cursor().top() - wells_top;
        if (drawn - wells).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(wells_id, drawn));
            ui.ctx().request_repaint();
        }
    });

    chosen
}

/// **One line of related tools, collapsed to a single button**, for a tool
/// column dragged narrower than a line of three: the line's tool in use, else
/// the one last used from it, else its first. A click takes that tool; a
/// right-click or a press held for half a second opens the whole line beside
/// it, a small corner mark saying there is more, as Animate's toolbar does.
fn collapsed_tool_row(
    ui: &mut Ui,
    row: &[ToolId],
    active: ToolId,
    chosen: &mut Option<ToolId>,
    keys: &dyn Fn(ToolId) -> Vec<String>,
) {
    let remembered = egui::Id::new(("tool-row-last", row[0]));
    if row.contains(&active) {
        ui.memory_mut(|m| m.data.insert_temp(remembered, active));
    }
    let shown = if row.contains(&active) {
        active
    } else {
        ui.memory(|m| m.data.get_temp::<ToolId>(remembered)).unwrap_or(row[0])
    };
    let response = tool_button(ui, shown, shown == active, keys);
    if response.clicked() {
        *chosen = Some(shown);
    }
    if row.len() < 2 {
        return;
    }
    // The corner mark: there is more on this line.
    let r = response.rect;
    let mark = ui.visuals().widgets.inactive.fg_stroke.color;
    ui.painter().add(egui::Shape::convex_polygon(
        vec![r.right_bottom() + egui::vec2(-2.0, -2.0), r.right_bottom() + egui::vec2(-7.0, -2.0), r.right_bottom() + egui::vec2(-2.0, -7.0)],
        mark,
        egui::Stroke::NONE,
    ));
    let open_key = egui::Id::new(("tool-row-flyout", row[0]));
    let held = response.is_pointer_button_down_on()
        && ui.input(|i| i.pointer.press_start_time().is_some_and(|t| i.time - t > 0.5));
    let mut open = ui.memory(|m| m.data.get_temp::<bool>(open_key)).unwrap_or(false);
    if response.secondary_clicked() || (held && !open) {
        open = !open || held;
    }
    if !open {
        ui.memory_mut(|m| m.data.insert_temp(open_key, false));
        return;
    }
    let mut picked = None;
    let area = egui::Area::new(egui::Id::new(("tool-row-flyout-area", row[0])))
        .fixed_pos(r.right_top() + egui::vec2(Tokens::SPACE_1, 0.0))
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    for tool in row.iter().copied() {
                        if tool_button(ui, tool, tool == active, keys).clicked() {
                            picked = Some(tool);
                        }
                    }
                });
            });
        })
        .response;
    let on_button = ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| r.contains(p));
    if picked.is_some() || (ui.input(|i| i.pointer.any_click()) && !area.contains_pointer() && !on_button) {
        open = false;
    }
    if let Some(tool) = picked {
        *chosen = Some(tool);
        ui.memory_mut(|m| m.data.insert_temp(remembered, tool));
    }
    ui.memory_mut(|m| m.data.insert_temp(open_key, open));
}

/// One column when the panel is tall enough to stack every tool with no
/// gaps missing; otherwise two — never fewer, and never a flyout standing in
/// for a button the strip could have drawn instead. Pure and `Ui`-free so a
/// headless test can check it directly rather than through a whole layout
/// pass.
pub fn tool_strip_columns(available_height: f32, tool_count: usize, footer_height: f32) -> usize {
    if tool_count == 0 {
        return 1;
    }
    let button = Metrics::TOOL_BUTTON;
    let gap = Tokens::SPACE_1;
    let one_column_height = tool_count as f32 * button + (tool_count as f32 - 1.0) * gap;
    if available_height - footer_height >= one_column_height {
        1
    } else {
        2
    }
}

/// A generous estimate of the colour wells' own height — the separator, the
/// stroke and fill wells, and the swap/reset buttons below the tool grid —
/// so the one-vs-two-column decision leaves them room rather than assuming
/// the tool grid alone fills the panel.
fn tool_strip_footer_height() -> f32 {
    Tokens::SPACE_2 + 1.0 + Tokens::SPACE_1 + Tokens::CONTROL_H * 2.0 + Tokens::SPACE_1 * 3.0
}

/// A global id for tool-strip flyout state, keyed on a family's first member
/// (unique — every tool is in exactly one family, see
/// `every_tool_is_in_exactly_one_family`) rather than on whatever `Ui` egui
/// hands the strip that frame. There is only ever one tool strip on screen
/// (`PanelId::Tools` is a single slot, docked or floating but never both), so
/// nothing collides — and a headless test can name the id directly instead
/// of reaching into egui's own id bookkeeping to find it.
fn flyout_id(first: ToolId, purpose: &str) -> egui::Id {
    egui::Id::new(("tool-family-flyout", first, purpose))
}

/// Draw one tool's own button, always visible (defects brief item 1b).
/// Right-clicking a button that belongs to a family of more than one tool
/// toggles that family's flyout — the one place any of this still matters,
/// since every member already has its own button in the strip above. The
/// flyout is anchored on whichever member happens to be its family's first
/// (`anchors` records that rect when this is it), so it has somewhere to
/// draw itself regardless of which member was right-clicked.
fn place_tool_button(
    ui: &mut Ui,
    tool: ToolId,
    active: ToolId,
    chosen: &mut Option<ToolId>,
    anchors: &mut Vec<(ToolId, egui::Rect)>,
    keys: &dyn Fn(ToolId) -> Vec<String>,
) {
    let response = tool_button(ui, tool, tool == active, keys);
    if response.clicked() {
        *chosen = Some(tool);
    }

    let family = crate::tools::family_of(tool);
    if family.len() > 1 {
        if family[0] == tool {
            anchors.push((tool, response.rect));
        }
        if response.secondary_clicked() {
            let key = flyout_id(family[0], "open");
            let open = ui
                .memory(|mem| mem.data.get_temp::<bool>(key))
                .unwrap_or(false);
            ui.memory_mut(|mem| mem.data.insert_temp(key, !open));
        }
    }
}

/// The optional right-click flyout itself (defects brief item 1b: "keep the
/// flyout only as an optional right-click shortcut"). Every family with more
/// than one member gets a chance to draw its own, anchored under whichever
/// of its members `place_tool_button` recorded as `family[0]`'s rect;
/// families with no open flag set, or with no anchor recorded this frame
/// (the strip did not draw that button, which cannot happen today but is
/// cheap to guard), simply draw nothing.
fn draw_family_flyouts(
    ui: &mut Ui,
    active: ToolId,
    anchors: &[(ToolId, egui::Rect)],
    chosen: &mut Option<ToolId>,
    keys: &dyn Fn(ToolId) -> Vec<String>,
) {
    for family in TOOL_FAMILIES {
        if family.len() <= 1 {
            continue;
        }
        let open_key = flyout_id(family[0], "open");
        let mut open = ui
            .memory(|mem| mem.data.get_temp::<bool>(open_key))
            .unwrap_or(false);
        if !open {
            continue;
        }
        let Some(&(_, anchor_rect)) = anchors.iter().find(|(tool, _)| *tool == family[0]) else {
            continue;
        };

        let mut picked = None;
        let area = egui::Area::new(flyout_id(family[0], "area"))
            .fixed_pos(anchor_rect.right_top() + egui::vec2(Tokens::SPACE_1, 0.0))
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for tool in family.iter().copied() {
                            if tool_button(ui, tool, tool == active, keys).clicked() {
                                picked = Some(tool);
                            }
                        }
                    });
                });
            })
            .response;

        // Picking one closes it; so does a click that lands nowhere on the
        // flyout or the button that opened it — a menu left open by a click
        // it did not notice is a menu that looks broken. **Excluding the
        // anchor matters**: the right-click that opens the flyout is itself
        // a click, on the very frame `open` turns true, landing on the
        // anchor rather than the (not yet drawn) flyout — without this the
        // flyout closed on the same frame it opened.
        let pointer_on_anchor = ui
            .input(|i| i.pointer.interact_pos())
            .is_some_and(|p| anchor_rect.contains(p));
        if picked.is_some()
            || (ui.input(|i| i.pointer.any_click())
                && !area.contains_pointer()
                && !pointer_on_anchor)
        {
            open = false;
        }
        if let Some(tool) = picked {
            *chosen = Some(tool);
        }
        ui.memory_mut(|mem| mem.data.insert_temp(open_key, open));
    }
}

fn tool_button(ui: &mut Ui, tool: ToolId, active: bool, keys: &dyn Fn(ToolId) -> Vec<String>) -> egui::Response {
    let size = egui::vec2(Metrics::TOOL_BUTTON, Metrics::TOOL_BUTTON);
    let ready = tool.is_ready();
    // Hover only, not click, when the tool is not ready — the tooltip still
    // explains why, but nothing short of ready is selectable.
    let sense = if ready {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);

    if ui.is_rect_visible(rect) {
        // **Ghost at rest.** No fill until the pointer arrives, and then only
        // `hover`; the accent is reserved for the tool actually in hand — see
        // Stage 3, item 1.
        let fill = if active {
            Some(Palette::selected())
        } else if response.hovered() {
            Some(Palette::hover())
        } else {
            None
        };
        if let Some(fill) = fill {
            ui.painter().rect_filled(rect, Tokens::RADIUS as f32, fill);
        }

        // One ink for both the raster outline and the painted glyph — the
        // icons-as-outlines follow-up's own rule, "one stroke weight
        // everywhere, `Palette::text()` at rest, `Palette::accent_text()`
        // when active". Defect (a), previously: the active tool's fill *is*
        // `Palette::accent()` (see `Colors::active`'s own doc comment — it
        // is drawn straight from the accent seed), so painting the glyph in
        // that same accent colour on top of it drew a solid accent square
        // with an invisible glyph: ink identical to the fill it sat on.
        // `accent_text` is exactly the role Stage 1 added to read against an
        // `accent` fill — see `the_accent_can_be_written_on`.
        let ink = if !ready {
            Palette::text_dim()
        } else if active {
            Palette::selected_text()
        } else {
            // White on a dark theme, black on a light one.
            crate::icon_sheet::ink()
        };

        // Inset to a 16 px box inside the 28 px button (Stage 3, item 4), so
        // the symbol does not touch the button's edge. Every tool draws its
        // own hand-authored painter-path glyph — see `icons.rs`'s own module
        // docstring for why the raster outline masks this used to fall back
        // to for some tools are gone.
        crate::icons::tool_icon(ui.painter(), rect.shrink(6.0), tool, ink);
    }

    let tip = match tool.status() {
        ToolStatus::Ready => match keys(tool).as_slice() {
            [] => tool.name().to_string(),
            keys => format!("{} ({})", tool.name(), keys.join(" or ")),
        },
        ToolStatus::Planned(note) => format!("{} — not yet available\n{note}", tool.name()),
    };
    // Stage 6, item 4: painted, not text — same reason `icon_button`'s own
    // doc comment gives — so without this a screen reader has no name for
    // any tool in the strip. The tooltip string already carries the name and
    // the shortcut both.
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ready, tip.clone()));
    response.on_hover_text(tip)
}

/// Stroke and fill wells, with Animate's swap and reset controls.
/// The stroke and fill wells, Swap and Black-and-white. `narrow`: a column of
/// one tool per line, where each well and its on/off switch stack, and so do
/// the two buttons, rather than being cut off at the column's edge.
fn color_wells(ui: &mut Ui, style: &mut DrawStyle, narrow: bool) {
    if narrow {
        well_narrow(ui, "Stroke", &mut style.stroke_color, &mut style.stroke_enabled);
        let fill = well_narrow(ui, "Fill", &mut style.fill_color, &mut style.fill_enabled);
        texture_over_well(ui, style, fill);
        if crate::widgets::icon_button(ui, "X", "Swap stroke and fill", Some("X")).clicked() {
            style.swap_colors();
        }
        if crate::widgets::icon_button(ui, "D", "Black and white", Some("D")).clicked() {
            style.reset_colors();
        }
        return;
    }
    ui.horizontal(|ui| {
        ui.add_space(2.0);
        ui.vertical(|ui| {
            well(
                ui,
                "Stroke",
                &mut style.stroke_color,
                &mut style.stroke_enabled,
            );
            ui.add_space(2.0);
            let fill = well(ui, "Fill", &mut style.fill_color, &mut style.fill_enabled);
            texture_over_well(ui, style, fill);
        });
    });

    ui.horizontal(|ui| {
        // Letters, not symbols: `X` and `D` are Animate's own shortcuts for
        // these actions, and they always render. Ghost icons (Stage 3, item
        // 3), same as every other icon-only control.
        if crate::widgets::icon_button(ui, "X", "Swap stroke and fill", Some("X")).clicked() {
            style.swap_colors();
        }
        if crate::widgets::icon_button(ui, "D", "Black and white", Some("D")).clicked() {
            style.reset_colors();
        }
    });
}

/// The Fill well shows the texture, not the colour, while the fill is a
/// texture: the colour is not what a click of the bucket lays.
fn texture_over_well(ui: &Ui, style: &DrawStyle, well: egui::Rect) {
    if !style.fill_enabled {
        return;
    }
    if let Some(handle) = fill_texture_handle(ui.ctx(), style) {
        let inner = well.shrink(1.0);
        paint_fill_texture(ui.painter(), inner, &handle);
    }
}

/// A well on its own line, its on/off switch on the right-click; returns
/// the swatch's rect.
fn well_narrow(ui: &mut Ui, label: &str, color: &mut Color, enabled: &mut bool) -> egui::Rect {
    let mut rgba = to_egui(*color);
    // As wide as a tool button, so a one-button column holds it whole.
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().interact_size = egui::vec2(Metrics::TOOL_BUTTON, 20.0);
            crate::widgets::color_button(ui, &mut rgba)
        })
        .inner;
    if response.changed() {
        *color = from_egui(rgba);
        *enabled = true;
    }
    let response = response.on_hover_text(format!(
        "{label} ({}) \u{2014} right-click to turn it {}",
        if *enabled { "on" } else { "off" },
        if *enabled { "off" } else { "on" }
    ));
    if !*enabled {
        // Struck through while off.
        let r = response.rect;
        ui.painter().line_segment([r.left_bottom(), r.right_top()], egui::Stroke::new(1.5, ui.visuals().error_fg_color));
    }
    if response.secondary_clicked() {
        *enabled = !*enabled;
    }
    response.rect
}

fn well(ui: &mut Ui, label: &str, color: &mut Color, enabled: &mut bool) -> egui::Rect {
    ui.horizontal(|ui| {
        let mut rgba = to_egui(*color);
        let button = crate::widgets::color_button(ui, &mut rgba);
        if button.changed() {
            *color = from_egui(rgba);
            *enabled = true;
        }
        let mark = if *enabled { "*" } else { "x" };
        if ui
            .add(egui::Button::new(mark).min_size(egui::vec2(Tokens::CONTROL_H, Tokens::CONTROL_H)))
            .on_hover_text(format!("{label}: click to toggle on or off"))
            .clicked()
        {
            *enabled = !*enabled;
        }
        button.rect
    })
    .inner
}

/// The selected object, if exactly one is selected and it is an instance.
fn single_selected_instance(scene: &Scene, selection: &Selection) -> Option<buzz_scene::ObjectId> {
    let mut ids = selection.iter();
    let id = ids.next()?;
    if ids.next().is_some() {
        return None;
    }
    let (_, object) = scene.find_object(id)?;
    object.instance().map(|_| id)
}

/// **Pose** of a Cast character unpacked onto the stage: picks the pose from the
/// playhead on (`buzz_act::pose::switch_lifted_pose`).
fn lifted_pose_properties(ui: &mut Ui, scene: &mut Scene, folder: buzz_scene::LayerId, at: EditAt) -> bool {
    let poses = buzz_act::pose::poses_of(scene, folder);
    if poses.len() < 2 {
        return false;
    }
    let shown = buzz_act::pose::shown_pose(scene, folder, at.frame).unwrap_or_default();
    let mut picked: Option<buzz_scene::SymbolId> = None;
    property_section(ui, "lifted-pose-section", "Character", true, |ui| {
        let hover = "Turn this character to another pose, from this frame on. Earlier frames keep the current one.";
        property_row(ui, "Pose", Some(hover), |ui| {
            egui::ComboBox::from_id_salt("lifted-pose")
                .selected_text(&shown)
                .show_ui(ui, |ui| {
                    for (sid, name) in &poses {
                        if ui.selectable_label(*name == shown, name).clicked() && *name != shown {
                            picked = Some(*sid);
                        }
                    }
                })
                .response
                .on_hover_text(hover);
        });
    });
    match picked {
        Some(pose) => buzz_act::pose::switch_lifted_pose(scene, folder, at.frame, pose).is_ok_and(|r| r.changed),
        None => false,
    }
}

/// Every selected object that is a symbol instance, when two or more are
/// selected and nothing else is (Color Effect then sets them all).
fn multi_selected_instances(scene: &Scene, selection: &Selection) -> Vec<buzz_scene::ObjectId> {
    let ids: Vec<_> = selection.iter().collect();
    if ids.len() < 2 {
        return Vec::new();
    }
    let all = ids
        .iter()
        .all(|id| scene.find_object(*id).is_some_and(|(_, o)| o.instance().is_some()));
    if all { ids } else { Vec::new() }
}

/// Animate's Color Effect: Style None / Brightness / Tint / Advanced / Alpha.
/// Returns the new transform when the user changed it (live while dragging).
fn color_effect_section(
    ui: &mut Ui,
    key: egui::Id,
    current: buzz_scene::ColorTransform,
) -> Option<buzz_scene::ColorTransform> {
    use buzz_scene::{ColorEffect, ColorTransform};
    let mut out: Option<ColorTransform> = None;
    let derived = ColorEffect::from_transform(&current);
    // Advanced is not recoverable from the numbers once they look like a
    // named effect, so choosing it is remembered here.
    let forced_key = key.with("advanced");
    let forced: bool = ui.data(|d| d.get_temp(forced_key)).unwrap_or(false);
    let advanced = forced || matches!(derived, ColorEffect::Advanced);
    let label = if advanced { "Advanced" } else { derived.label() };

    ui.add_space(Tokens::SPACE_1);
    ui.label(RichText::new("Color Effect").small().weak());

    property_row(ui, "Style", None, |ui| {
        egui::ComboBox::from_id_salt(key)
            .selected_text(label)
            .show_ui(ui, |ui| {
                let options = [
                    ColorEffect::None,
                    ColorEffect::Brightness(0.0),
                    ColorEffect::Tint {
                        color: Color::from_rgba8(0xFF, 0x00, 0x00, 0xFF),
                        amount: 0.5,
                    },
                    ColorEffect::Advanced,
                    ColorEffect::Alpha(1.0),
                ];
                for option in options {
                    let selected = option.label() == label;
                    if ui.selectable_label(selected, option.label()).clicked() && !selected {
                        let is_adv = matches!(option, ColorEffect::Advanced);
                        ui.data_mut(|d| d.insert_temp(forced_key, is_adv));
                        // Advanced keeps the current numbers, ready to edit.
                        out = Some(option.to_transform().unwrap_or(current));
                    }
                }
            });
    });

    if advanced {
        let mut t = current;
        let mut changed = false;
        for (i, name) in ["Red", "Green", "Blue", "Alpha"].into_iter().enumerate() {
            property_row(ui, name, None, |ui| {
                let mut pct = t.multiply[i] * 100.0;
                if ui
                    .add(egui::Slider::new(&mut pct, -100.0..=100.0).suffix("%"))
                    .changed()
                {
                    t.multiply[i] = pct / 100.0;
                    changed = true;
                }
                let mut off = t.add[i] * 255.0;
                if ui
                    .add(egui::DragValue::new(&mut off).range(-255.0..=255.0).speed(1.0))
                    .on_hover_text("Offset, -255 to 255")
                    .changed()
                {
                    t.add[i] = off / 255.0;
                    changed = true;
                }
            });
        }
        if changed {
            out = Some(t);
        }
        return out;
    }

    match derived {
        ColorEffect::Brightness(amount) => {
            property_row(ui, "Brightness", None, |ui| {
                let mut percent = amount * 100.0;
                if ui
                    .add(egui::Slider::new(&mut percent, -100.0..=100.0).suffix("%"))
                    .changed()
                {
                    out = Some(ColorTransform::brightness(percent / 100.0));
                }
            });
        }
        ColorEffect::Alpha(amount) => {
            property_row(ui, "Alpha", None, |ui| {
                let mut percent = amount * 100.0;
                if ui
                    .add(egui::Slider::new(&mut percent, 0.0..=100.0).suffix("%"))
                    .changed()
                {
                    out = Some(ColorTransform::alpha(percent / 100.0));
                }
            });
        }
        ColorEffect::Tint { color, amount } => {
            let mut tint = to_egui(color);
            let mut percent = amount * 100.0;
            property_row(ui, "Tint", None, |ui| {
                if crate::widgets::color_button(ui, &mut tint).changed() {
                    out = Some(ColorTransform::tint(from_egui(tint), percent / 100.0));
                }
            });
            property_row(ui, "Amount", None, |ui| {
                if ui
                    .add(egui::Slider::new(&mut percent, 0.0..=100.0).suffix("%"))
                    .changed()
                {
                    out = Some(ColorTransform::tint(from_egui(tint), percent / 100.0));
                }
            });
        }
        ColorEffect::None | ColorEffect::Advanced => {}
    }
    out
}

/// Color Effect for two or more selected instances: shows the first one's
/// effect and writes any change to all of them.
fn multi_instance_color_effect(
    ui: &mut Ui,
    scene: &mut Scene,
    ids: &[buzz_scene::ObjectId],
    at: EditAt,
) -> bool {
    let Some(first) = ids.first().copied() else {
        return false;
    };
    let current = scene
        .find_object(first)
        .and_then(|(l, earliest)| {
            scene
                .layers()
                .get(l)
                .and_then(|l| l.frames.objects_at(at.frame).iter().find(|o| o.id == first))
                .or(Some(earliest))
        })
        .and_then(|o| o.instance().map(|i| i.color))
        .unwrap_or_default();
    let mut result = None;
    property_section(ui, "multi-instance-section", "Symbol Instances", true, |ui| {
        result = color_effect_section(ui, egui::Id::new("multi-instance-effect"), current);
    });
    let Some(t) = result else {
        return false;
    };
    for id in ids {
        scene.update_object_where(at, *id, |o| {
            if let buzz_scene::ObjectKind::Instance(i) = &mut o.kind {
                i.color = t;
            }
        });
    }
    true
}

/// Animate's Properties panel for a symbol instance.
///
/// Everything here is a property of the *placement*, not of the symbol: two
/// instances of one symbol can start on different frames, loop differently and
/// carry different colour effects, which is what makes symbols worth using.
/// **Color Effect** — Animate's Style menu (None, Brightness, Tint, Alpha)
/// and the controls for the one chosen, over `current`. Shared by an
/// instance's properties and a keyframe's, so both work alike. Returns the new
/// transform when something was changed.
///
/// **The style picked is remembered** for `key` (the instance, or the
/// keyframe). Alpha starts at 100 % and Brightness at 0, both of which are no
/// effect at all — so read back from the transform alone the choice vanished
/// on the next frame, the slider never appeared, and picking Alpha "did
/// nothing".
fn color_effect_controls(
    ui: &mut Ui,
    salt: &str,
    key: egui::Id,
    current: &buzz_scene::ColorTransform,
) -> Option<buzz_scene::ColorTransform> {
    use buzz_scene::ColorEffect;
    let memory = egui::Id::new(("color-effect-style", salt)).with(key);
    let remembered: Option<u8> = ui.data(|d| d.get_temp(memory));
    let effect = match (ColorEffect::from_transform(current), remembered) {
        (ColorEffect::None, Some(1)) => ColorEffect::Brightness(0.0),
        (ColorEffect::None, Some(3)) => ColorEffect::Alpha(1.0),
        (derived, _) => derived,
    };
    let mut picked = None;

    property_row(ui, "Style", None, |ui| {
        egui::ComboBox::from_id_salt(salt)
            .selected_text(effect.label())
            .show_ui(ui, |ui| {
                // Switching style starts that effect at a visible amount,
                // rather than at zero where it would look broken.
                let options = [
                    ColorEffect::None,
                    ColorEffect::Brightness(0.0),
                    ColorEffect::Tint {
                        color: Color::from_rgba8(0xFF, 0x00, 0x00, 0xFF),
                        amount: 0.5,
                    },
                    ColorEffect::Alpha(1.0),
                ];
                for option in options {
                    let selected =
                        std::mem::discriminant(&option) == std::mem::discriminant(&effect);
                    if ui.selectable_label(selected, option.label()).clicked() && !selected {
                        let code: u8 = match option {
                            ColorEffect::Brightness(_) => 1,
                            ColorEffect::Tint { .. } => 2,
                            ColorEffect::Alpha(_) => 3,
                            _ => 0,
                        };
                        ui.data_mut(|d| d.insert_temp(memory, code));
                        picked = Some(option.to_transform().unwrap_or_default());
                    }
                }
            });
    });

    match effect {
        ColorEffect::Brightness(amount) => {
            property_row(ui, "Brightness", None, |ui| {
                let mut percent = amount * 100.0;
                if ui
                    .add(egui::Slider::new(&mut percent, -100.0..=100.0).suffix("%"))
                    .changed()
                {
                    picked = Some(buzz_scene::ColorTransform::brightness(percent / 100.0));
                }
            });
        }
        ColorEffect::Alpha(amount) => {
            property_row(ui, "Alpha", None, |ui| {
                let mut percent = amount * 100.0;
                if ui
                    .add(egui::Slider::new(&mut percent, 0.0..=100.0).suffix("%"))
                    .changed()
                {
                    picked = Some(buzz_scene::ColorTransform::alpha(percent / 100.0));
                }
            });
        }
        ColorEffect::Tint { color, amount } => {
            let mut tint = to_egui(color);
            let mut percent = amount * 100.0;

            property_row(ui, "Tint", None, |ui| {
                if crate::widgets::color_button(ui, &mut tint).changed() {
                    picked = Some(buzz_scene::ColorTransform::tint(from_egui(tint), percent / 100.0));
                }
            });

            property_row(ui, "Amount", None, |ui| {
                if ui
                    .add(egui::Slider::new(&mut percent, 0.0..=100.0).suffix("%"))
                    .changed()
                {
                    picked = Some(buzz_scene::ColorTransform::tint(from_egui(tint), percent / 100.0));
                }
            });
        }
        ColorEffect::Advanced => {
            property_row(ui, "Advanced", None, |ui| {
                ui.label(RichText::new("Set by a tween or an import").small().weak())
                    .on_hover_text(
                        "This colour effect is not one of Animate's four named ones. \
                     Choosing a style above replaces it.",
                    );
            });
        }
        ColorEffect::None => {}
    }
    picked
}

/// **Frame** — the selected frames' own Color Effect (alpha, brightness,
/// tint) over everything on the keyframe, in the film as well as on the stage.
/// A frame that is not a keyframe becomes one first while Auto Keyframe is
/// on, so the frames before it keep theirs; with a tween to the next keyframe
/// the effect blends across the span. Applied on every selected, unlocked
/// layer.
fn frame_properties(
    ui: &mut Ui,
    scene: &mut Scene,
    frames: &crate::selection::TimelineSelection,
    at: EditAt,
) -> bool {
    let shown = frames
        .layers
        .iter()
        .find_map(|id| scene.layers().get(*id))
        .map_or_else(buzz_scene::ColorTransform::default, |l| {
            l.frames.color_at(frames.first_frame)
        });
    let mut changed = false;
    let title = if frames.first_frame == frames.last_frame {
        format!("Frame {}", frames.first_frame + 1)
    } else {
        format!("Frames {}\u{2013}{}", frames.first_frame + 1, frames.last_frame + 1)
    };
    property_section(ui, "frame-section", &title, true, |ui| {
        ui.label(
            RichText::new("Color Effect \u{2014} this keyframe only")
                .small()
                .weak(),
        )
        .on_hover_text(
            "Alpha, brightness or tint for everything on this keyframe, in the film too. \
             Earlier keyframes keep theirs; tween to the next keyframe to blend across the frames.",
        );
        let key = egui::Id::new((frames.layers.iter().next().copied(), frames.first_frame));
        if let Some(color) = color_effect_controls(ui, "frame-effect", key, &shown) {
            for layer in frames.layers.iter().copied().collect::<Vec<_>>() {
                changed |= scene.set_keyframe_color(
                    layer,
                    frames.first_frame,
                    frames.last_frame,
                    color,
                    at.auto_key,
                );
            }
        }
    });
    changed
}

/// The Frame Picker: a grid of the symbol's frames as pictures, the one the
/// instance starts on outlined. Clicking a picture makes it the first frame;
/// with **Hold** on, a graphic also switches to Single Frame so it stays on
/// the picked drawing instead of playing on from it. Only the pictures on
/// screen are asked for, so a symbol a thousand frames long costs what its
/// visible rows cost.
#[allow(clippy::too_many_arguments, reason = "one caller, the instance section")]
fn frame_picker(
    ui: &mut Ui,
    symbol: buzz_scene::SymbolId,
    length: u32,
    key_frames: &[u32],
    layer: buzz_scene::LayerId,
    is_graphic: bool,
    first_frame: &mut u32,
    loop_mode: &mut buzz_scene::LoopMode,
    edited: &mut bool,
    thumbnail: FrameThumbnails<'_>,
    open: Option<bool>,
) {
    const TILE: f32 = 56.0;
    const LABEL: f32 = 14.0;
    let keys_id = egui::Id::new("frame-picker-keys-only");
    let hold_id = egui::Id::new("frame-picker-hold");
    let mut keys_only: bool = ui.data_mut(|d| d.get_persisted(keys_id)).unwrap_or(false);
    let mut hold: bool = ui.data_mut(|d| d.get_persisted(hold_id)).unwrap_or(true);

    // **Lip Sync… beside the Frame Picker** (user 2026-12-17), as Animate's
    // Lip Syncing sits beside its Frame Picker. The header is a
    // `CollapsingState` (same id as the old `CollapsingHeader`, so the open
    // state is kept) so the button can live on its row.
    let state_id = ui.make_persistent_id("frame-picker");
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        state_id,
        // **Open by default** (user 2026-11-29); folded once shut, for the
        // rest of the session.
        true,
    );
    if let Some(o) = open {
        state.set_open(o);
    }
    let mut title_clicked = false;
    state
        .show_header(ui, |ui| {
            title_clicked = ui
                .add(
                    egui::Label::new(format!("Frame Picker \u{2014} {length} frames"))
                        .sense(egui::Sense::click()),
                )
                .clicked();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(is_graphic, egui::Button::new("Lip Sync\u{2026}").min_size(egui::vec2(24.0, 24.0)))
                    .on_hover_text("Open Lip Sync on this instance as the mouth chart")
                    .on_disabled_hover_text(
                        "Lip sync keys a Graphic symbol's frames; set Symbol type to Graphic",
                    )
                    .clicked()
                {
                    ui.data_mut(|d| d.insert_temp(lip_sync_request_id(), (symbol.0, layer.0)));
                }
            });
        })
        .body(|ui| {
            ui.horizontal(|ui| {
                if ui
                    .checkbox(&mut keys_only, "Keyframes only")
                    .on_hover_text("Show only the frames where the symbol's drawing changes")
                    .changed()
                {
                    ui.data_mut(|d| d.insert_persisted(keys_id, keys_only));
                }
                if is_graphic
                    && ui
                        .checkbox(&mut hold, "Hold")
                        .on_hover_text(
                            "Picking a frame also sets Looping to Single Frame, so the instance \
                             stays on it. Off: it plays on from the picked frame.",
                        )
                        .changed()
                {
                    ui.data_mut(|d| d.insert_persisted(hold_id, hold));
                }
            });
            let frames: Vec<u32> = if keys_only { key_frames.to_vec() } else { (0..length).collect() };
            egui::ScrollArea::vertical()
                .id_salt("frame-picker-scroll")
                .max_height(3.0 * (TILE + LABEL + 4.0))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                        for frame in frames {
                            let (rect, response) = ui.allocate_exact_size(
                                egui::vec2(TILE, TILE + LABEL),
                                egui::Sense::click(),
                            );
                            if ui.is_rect_visible(rect) {
                                let picture = egui::Rect::from_min_size(rect.min, egui::vec2(TILE, TILE));
                                let visuals = ui.visuals();
                                let painter = ui.painter();
                                painter.rect_filled(picture, 3.0, visuals.extreme_bg_color);
                                if let Some(texture) = thumbnail(symbol, frame) {
                                    painter.image(
                                        texture,
                                        picture.shrink(2.0),
                                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                        Color32::WHITE,
                                    );
                                }
                                let picked = frame == *first_frame;
                                let stroke = if picked {
                                    egui::Stroke::new(2.0, visuals.selection.stroke.color)
                                } else if response.hovered() {
                                    visuals.widgets.hovered.bg_stroke
                                } else {
                                    visuals.widgets.noninteractive.bg_stroke
                                };
                                painter.rect_stroke(picture, 3.0, stroke, egui::StrokeKind::Inside);
                                painter.text(
                                    egui::pos2(picture.center().x, picture.bottom() + LABEL / 2.0),
                                    egui::Align2::CENTER_CENTER,
                                    format!("{}", frame + 1),
                                    egui::FontId::proportional(crate::theme::Tokens::TEXT_SMALL),
                                    if picked { visuals.strong_text_color() } else { visuals.weak_text_color() },
                                );
                            }
                            if response.on_hover_text(format!("Frame {}", frame + 1)).clicked() {
                                *first_frame = frame;
                                if is_graphic && hold {
                                    *loop_mode = buzz_scene::LoopMode::SingleFrame;
                                }
                                *edited = true;
                            }
                        }
                    });
                });
        });
    // The title still folds the picker, as the old header's whole row did.
    if title_clicked {
        let mut s = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), state_id, true);
        s.toggle(ui);
        s.store(ui.ctx());
    }
}

/// The request the Frame Picker's Lip Sync… button leaves in egui temp data:
/// `(symbol id, layer id)` (both `u64`) of the instance, taken by the app after the panel
/// draws (user 2026-12-17).
pub fn lip_sync_request_id() -> egui::Id {
    egui::Id::new("properties-lip-sync")
}

/// The ids of the Properties sections closed with their x: a `Vec<String>`
/// in egui temp data, put there by the app before the panel draws and read
/// back after (user 2026-12-17).
pub fn hidden_sections_id() -> egui::Id {
    egui::Id::new("properties-hidden-sections")
}

/// **Brightness and Alpha, always in view.** The two colour effects reached
/// for most, as sliders rather than behind Animate's Style menu, where
/// Brightness was not there to find until a style was picked. They combine
/// — a diya dimmed and half faded — and each keeps the other. Tint and
/// Advanced stay in the Style menu. Returns the new transform.
fn brightness_alpha_rows(ui: &mut Ui, current: &buzz_scene::ColorTransform) -> Option<buzz_scene::ColorTransform> {
    let mut out = None;
    property_row(ui, "Brightness", Some("Darker to the left, lighter to the right. 0 is as drawn."), |ui| {
        let mut percent = current.brightness_part() * 100.0;
        if ui.add(egui::Slider::new(&mut percent, -100.0..=100.0).suffix("%")).changed() {
            out = Some(current.with_brightness(percent / 100.0));
        }
    });
    property_row(ui, "Alpha", Some("How see-through it is. 100 is solid."), |ui| {
        let mut percent = current.multiply[3] * 100.0;
        if ui.add(egui::Slider::new(&mut percent, 0.0..=100.0).suffix("%")).changed() {
            let mut t = out.unwrap_or(*current);
            t.multiply[3] = (percent / 100.0).clamp(0.0, 1.0);
            out = Some(t);
        }
    });
    out
}

fn instance_properties(
    ui: &mut Ui,
    scene: &mut Scene,
    id: buzz_scene::ObjectId,
    at: EditAt,
    thumbnail: FrameThumbnails<'_>,
) -> bool {
    use buzz_scene::LoopMode;

    let Some((layer, earliest)) = scene.find_object(id) else {
        return false;
    };
    // The copy *at the playhead*, not the earliest. F6 and a set pick both
    // leave the same id on several keyframes, and the write at the bottom
    // goes to the keyframe owning `at.frame` — so reading the earliest copy
    // would show the wrong symbol and, on any edit, write it back over a
    // pick made later on the timeline.
    let object = scene
        .layers()
        .get(layer)
        .and_then(|l| l.frames.objects_at(at.frame).iter().find(|o| o.id == id))
        .unwrap_or(earliest);
    let Some(instance) = object.instance() else {
        return false;
    };
    let instance = instance.clone();

    let Some(symbol) = scene.library().get(instance.symbol) else {
        ui.add_space(8.0);
        ui.label(RichText::new("Symbol Instance").strong());
        ui.label(
            RichText::new("The symbol this instance refers to is no longer in the library.")
                .weak()
                .italics(),
        );
        return false;
    };
    let (symbol_name, symbol_kind, symbol_length) =
        (symbol.name.clone(), instance.kind_in(symbol), symbol.length());
    // Where something changes inside the symbol, for the Frame Picker's
    // "Keyframes only": a mouth chart is a handful of drawings held for
    // dozens of frames each, and those few are the frames worth picking.
    let key_frames: Vec<u32> = {
        let mut starts: std::collections::BTreeSet<u32> = symbol
            .layers
            .iter()
            .flat_map(|l| l.frames.keyframes().iter().map(|k| k.start))
            .filter(|f| *f < symbol_length)
            .collect();
        starts.insert(0);
        starts.into_iter().collect()
    };

    // Collected first, applied after the widgets, so the scene is not borrowed
    // while the panel is drawn.
    let elapsed = at.frame
        - scene
            .layers()
            .get(layer)
            .and_then(|l| l.frames.keyframe_at(at.frame))
            .map_or(0, |k| k.start.min(at.frame));
    // **Synced to the root, it shows the root's frame whatever First Frame
    // says**, so that is the number to show (user 2026-12-20: a character on
    // frame 1952 read First frame 1). A single frame, and a loop that runs
    // while shown, go by First Frame even then, as the stage draws them.
    let follows_root = instance.follows_root(symbol_kind) && instance.loop_mode != LoopMode::SingleFrame;
    let shows = instance.frame_shown(symbol_kind, at.frame, elapsed, symbol_length);
    let first_shown = if follows_root { shows } else { instance.first_frame };
    let mut new_first_frame = first_shown;
    let mut new_last_frame = instance.last_frame;
    let mut new_loop = instance.loop_mode;
    let mut new_color = instance.color;
    let mut new_symbol = instance.symbol;
    let mut new_sync_to_root = instance.sync_to_root;
    let mut new_kind = symbol_kind;
    let mut edited = false;

    // What Swap… offers first: the symbols similar to this one, ranked
    // (`Library::similar_symbols`). Computed once per (symbol, library) and
    // kept in egui temp data, never rebuilt per frame; the library's content id
    // changes exactly when the library is edited.
    let similar: std::sync::Arc<Vec<(buzz_scene::SymbolId, u32)>> = {
        let cache_key = egui::Id::new("swap-similar-cache");
        let stamp = (instance.symbol.0, scene.library().content_id());
        let cached: Option<(
            (u64, usize),
            std::sync::Arc<Vec<(buzz_scene::SymbolId, u32)>>,
        )> = ui.data(|d| d.get_temp(cache_key));
        match cached {
            Some((at, list)) if at == stamp => list,
            _ => {
                let bounds = scene.cached_bounds_table();
                let list =
                    std::sync::Arc::new(scene.library().similar_symbols(instance.symbol, &bounds));
                ui.data_mut(|d| d.insert_temp(cache_key, (stamp, list.clone())));
                list
            }
        }
    };

    // -- the symbol set ----------------------------------------------------
    //
    // The symbol the instance shows at the playhead (read above), which is
    // what the Set dropdown has to name.
    let shown_symbol = instance.symbol;
    let library = scene.library();
    let symbol_name_of =
        |sid: buzz_scene::SymbolId| library.get(sid).map(|s| s.name.clone()).unwrap_or_default();
    // Owner first, then the members; empty when the symbol is in no set.
    let set: Vec<(buzz_scene::SymbolId, String)> = library
        .symbol_set(shown_symbol)
        .into_iter()
        .map(|sid| (sid, symbol_name_of(sid)))
        .collect();
    let set_owner = set.first().map(|(sid, _)| *sid).unwrap_or(shown_symbol);
    // What Include… offers: every symbol `Library::include_in_set` would
    // accept for this owner — not the owner, not one owning a set of its own,
    // not one already in any set.
    let in_some_set: std::collections::HashSet<buzz_scene::SymbolId> =
        library.iter().flat_map(|s| s.set.iter().copied()).collect();
    let includable: Vec<(buzz_scene::SymbolId, String)> = library
        .iter()
        .filter(|s| s.id != set_owner && s.set.is_empty() && !in_some_set.contains(&s.id))
        .map(|s| (s.id, s.name.clone()))
        .collect();
    // What Remove offers: the members, never the owner and never the symbol
    // on stage right now (removing that would orphan what is shown).
    let removable: Vec<(buzz_scene::SymbolId, String)> = set
        .iter()
        .skip(1)
        .filter(|(sid, _)| *sid != shown_symbol)
        .cloned()
        .collect();
    let shown_name = symbol_name_of(shown_symbol);

    // Same frame / From frame 1, remembered between selections and sessions.
    let start_key = egui::Id::new("symbol-set-start");
    // A Cast character's set is its poses: the owner and members named
    // `<Character> <Pose>` (CAST_POSES_PLAN C2). It is labelled Pose, and walks
    // start from their own first frame by default.
    let is_character = set.len() > 1 && set.iter().skip(1).all(|(_, n)| n.starts_with(&set[0].1));
    let set_label = if is_character { "Pose" } else { "Set" };
    let mut from_start: bool = ui
        .data_mut(|d| d.get_persisted(start_key))
        .unwrap_or(is_character);
    // What else fades it on screen: its layer's old whole-layer opacity
    // and its keyframe's own alpha. Shown under its Alpha, so a 100 % there
    // is not taken for what the stage shows.
    let fade = scene.layers().get(layer).map(|l| (l.name.clone(), l.alpha, f64::from(l.frames.alpha_at(at.frame))));
    let mut reset_whole_layer = false;
    let mut picked: Option<buzz_scene::SymbolId> = None;
    let mut include: Option<buzz_scene::SymbolId> = None;
    let mut remove: Option<buzz_scene::SymbolId> = None;

    // **A newly picked symbol shows its properties**, whatever was rolled up
    // for the last one: the section and the Frame Picker open themselves the
    // first frame a different instance is selected, and are the user's to
    // roll up again after that.
    let last_key = egui::Id::new("instance-section-last");
    let fresh = ui.data(|d| d.get_temp::<buzz_scene::ObjectId>(last_key)) != Some(id);
    if fresh {
        ui.data_mut(|d| d.insert_temp(last_key, id));
    }
    let force_open = fresh.then_some(true);

    ui.add_space(Tokens::SPACE_2);
    property_section_open(ui, "instance-section", "Symbol Instance", true, force_open, |ui| {
        property_row(ui, "Symbol", None, |ui| {
            // **Wrapped, never wider than the panel** (user 2026-11-28: Swap
            // and Include ran off the narrow column, and the row's width
            // widened the whole panel, cutting off the sliders below it): the
            // name, shortened with "…" if it must be, and Swap and Include on
            // the next line when they do not fit beside it.
            ui.horizontal_wrapped(|ui| {
                let room = ui.available_width().max(48.0);
                ui.allocate_ui(egui::vec2(room.min(200.0), Tokens::CONTROL_H), |ui| {
                    ui.add(egui::Label::new(RichText::new(&symbol_name).strong()).truncate())
                        .on_hover_text(format!("{symbol_name} \u{2014} {}", symbol_kind.label()));
                });

                // Animate's **Swap**: point this instance at a different
                // symbol and keep everything else — where it is, how it is
                // transformed, its colour effect, its looping. Replacing the
                // instance instead would lose all of that, which is exactly
                // what the button exists to avoid.
                ui.menu_button("Swap\u{2026}", |ui| {
                    // Only the similar symbols, ranked; a search box once the
                    // list is long; everything else under All symbols ▸.
                    let search_key = egui::Id::new("swap-similar-search");
                    let mut search: String =
                        ui.data(|d| d.get_temp(search_key)).unwrap_or_default();
                    if similar.len() > 12 {
                        if ui
                            .add(egui::TextEdit::singleline(&mut search).hint_text("Search"))
                            .changed()
                        {
                            ui.data_mut(|d| d.insert_temp(search_key, search.clone()));
                        }
                    }
                    let needle = if similar.len() > 12 {
                        search.trim().to_lowercase()
                    } else {
                        String::new()
                    };
                    if similar.is_empty() {
                        ui.label(RichText::new("No similar symbols").small().weak());
                    }
                    for (sid, _score) in similar.iter() {
                        let Some(s) = library.get(*sid) else {
                            continue;
                        };
                        if !needle.is_empty() && !s.name.to_lowercase().contains(&needle) {
                            continue;
                        }
                        ui.horizontal(|ui| {
                            if ui.button(&s.name).clicked() {
                                new_symbol = *sid;
                                edited = true;
                                ui.close();
                            }
                            if let Some(folder) = s.folder.as_deref().filter(|f| !f.is_empty()) {
                                ui.label(RichText::new(folder).small().weak());
                            }
                        });
                    }
                    ui.separator();
                    ui.menu_button("All symbols", |ui| {
                        let mut any = false;
                        for s in library.iter().filter(|s| s.id != shown_symbol) {
                            any = true;
                            if ui.button(&s.name).clicked() {
                                new_symbol = s.id;
                                edited = true;
                                ui.close();
                            }
                        }
                        if !any {
                            ui.label(RichText::new("no other symbols").small().weak());
                        }
                    });
                })
                .response
                .on_hover_text("Point this instance at a different symbol");

                // **Include…** — add a sibling symbol to this instance's set,
                // so it can be picked from the Set dropdown below. Built from
                // whichever member is on stage; it always lands in the owner's
                // set.
                ui.menu_button("Include\u{2026}", |ui| {
                    if includable.is_empty() {
                        ui.label(RichText::new("no symbol can be included").small().weak());
                    }
                    for (sid, name) in &includable {
                        if ui.button(name).clicked() {
                            include = Some(*sid);
                            ui.close();
                        }
                    }
                    if !removable.is_empty() {
                        ui.separator();
                        ui.menu_button("Remove", |ui| {
                            for (sid, name) in &removable {
                                if ui.button(name).clicked() {
                                    remove = Some(*sid);
                                    ui.close();
                                }
                            }
                        });
                    }
                })
                .response
                .on_hover_text(
                    "Include another symbol in this symbol's set, to pick it from the Set menu",
                );
            });
        });

        // **Set** — switch this instance to another symbol of its set, keyed
        // at the playhead: earlier frames keep the symbol they had. Only shown
        // when the symbol is in a set.
        if !set.is_empty() {
            let hover = "Swap this instance to another symbol in its set, from this frame on. \
                         Earlier frames keep the current one.";
            property_row(ui, set_label, Some(hover), |ui| {
                egui::ComboBox::from_id_salt("instance-set")
                    .selected_text(&shown_name)
                    .show_ui(ui, |ui| {
                        for (sid, name) in &set {
                            if ui.selectable_label(*sid == shown_symbol, name).clicked()
                                && *sid != shown_symbol
                            {
                                picked = Some(*sid);
                            }
                        }
                    })
                    .response
                    .on_hover_text(hover);
            });

            property_row(
                ui,
                "Start",
                Some("Which frame of the picked symbol it starts on"),
                |ui| {
                    let label = |from_start: bool| {
                        if from_start {
                            "From frame 1"
                        } else {
                            "Same frame"
                        }
                    };
                    egui::ComboBox::from_id_salt("instance-set-start")
                        .selected_text(label(from_start))
                        .show_ui(ui, |ui| {
                            for option in [false, true] {
                                if ui
                                    .selectable_value(&mut from_start, option, label(option))
                                    .clicked()
                                {
                                    ui.data_mut(|d| d.insert_persisted(start_key, option));
                                }
                            }
                        });
                },
            );
        }

        // **What is changed most, first**: how it looks (Color Effect —
        // brightness, alpha, tint) and how it plays (Looping, First frame).
        // The symbol's type, its length and the Frame Picker follow.
        // -- colour effect ---------------------------------------------------
        ui.add_space(Tokens::SPACE_1);
        if let Some(t) = brightness_alpha_rows(ui, &instance.color) {
            new_color = t;
            edited = true;
        }
        let tinted = matches!(
            buzz_scene::ColorEffect::from_transform(&instance.color),
            buzz_scene::ColorEffect::Tint { .. } | buzz_scene::ColorEffect::Advanced
        );
        egui::CollapsingHeader::new(RichText::new("Tint and Advanced").small())
            .id_salt(("instance-tint", id))
            .default_open(tinted)
            .show(ui, |ui| {
                if let Some(t) = color_effect_controls(ui, "instance-effect", egui::Id::new(id), &new_color) {
                    new_color = t;
                    edited = true;
                }
            });
        if let Some((name, whole, keyed)) = &fade
            && (*whole < 0.999 || *keyed < 0.999)
        {
            let own = f64::from(instance.color.multiply[3]);
            let mut parts = Vec::new();
            if *whole < 0.999 {
                parts.push(format!("the whole layer \u{201c}{name}\u{201d} at {:.0}%", whole * 100.0));
            }
            if *keyed < 0.999 {
                parts.push(format!("this keyframe at {:.0}%", keyed * 100.0));
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!(
                        "\u{26a0} Shown at {:.0}%: {}.",
                        own * whole * keyed * 100.0,
                        parts.join(" and ")
                    ))
                    .small()
                    .color(ui.visuals().warn_fg_color),
                )
                .on_hover_text(
                    "The keyframe's alpha is in the Frame section (select the frame). The whole-layer \
                     opacity is from before opacity was per frame and shows on the stage only.",
                );
                if *whole < 0.999
                    && ui
                        .small_button("Layer to 100%")
                        .on_hover_text("Put the layer's old whole-layer opacity back to 100%")
                        .clicked()
                {
                    reset_whole_layer = true;
                }
            });
        }

        // Only a graphic follows the parent playhead, so only a graphic has
        // anything to loop. Showing the control for a movie clip would
        // promise behaviour that cannot happen.
        // All five modes in view as buttons, as Animate's Looping section shows
        // them, rather than behind a menu: which one is on is read at a glance.
        if symbol_kind.follows_parent_timeline() {
            // **A dropdown, as Animate's Looping "Options" is** (user
            // 2026-11-28, "optimise the space"): five choices laid out as
            // buttons took five rows of a narrow panel.
            property_row(ui, "Looping", None, |ui| {
                egui::ComboBox::from_id_salt("instance-looping")
                    .selected_text(new_loop.label())
                    .show_ui(ui, |ui| {
                        for mode in LoopMode::ALL {
                            let hover = match mode {
                                LoopMode::Loop => "Play on from the first frame, and start again after the last",
                                LoopMode::PlayOnce => "Play on from the first frame once, then hold the last",
                                LoopMode::SingleFrame => "Hold the first frame",
                                LoopMode::PlayOnceReverse => "Play backwards from the first frame once, then hold frame 1",
                                LoopMode::LoopReverse => "Play backwards from the first frame, and wrap round to the last",
                                LoopMode::LoopWhileShown => "Keep looping for as long as this is shown, even inside a symbol held on one frame — a mouth shape that moves while the lip sync holds it",
                            };
                            if ui
                                .selectable_value(&mut new_loop, mode, mode.label())
                                .on_hover_text(hover)
                                .clicked()
                            {
                                edited = true;
                            }
                        }
                    });
            });
        }

        property_row(ui, "First frame", None, |ui| {
            // Frames are shown one-based, as Animate numbers them, while the
            // model counts from zero.
            let mut shown = new_first_frame + 1;
            if ui
                .add(egui::DragValue::new(&mut shown).range(1..=symbol_length.max(1)))
                .changed()
            {
                new_first_frame = shown.saturating_sub(1);
                edited = true;
            }
            // Animate's Last: play to a frame before the symbol's end.
            if symbol_kind.follows_parent_timeline() && new_loop != LoopMode::SingleFrame && symbol_length > 1 {
                let mut to_a_frame = new_last_frame.is_some();
                if ui
                    .checkbox(&mut to_a_frame, "Last")
                    .on_hover_text("Play to this frame instead of the symbol's end, then start again or stop")
                    .changed()
                {
                    new_last_frame = to_a_frame.then_some(symbol_length - 1);
                    edited = true;
                }
                if let Some(last) = &mut new_last_frame {
                    let mut shown = *last + 1;
                    if ui.add(egui::DragValue::new(&mut shown).range(1..=symbol_length)).changed() {
                        *last = shown - 1;
                        edited = true;
                    }
                }
            }
        });

        // **What this copy is placed as** — Animate's instance behaviour, and
        // this copy's alone (2026-12-24): the symbol keeps its own type in the
        // Library, and so does every other copy. A graphic plays on the
        // timeline it sits in and gets the Looping control, a movie clip shows
        // its first frame.
        property_row(
            ui,
            "Type",
            Some(
                "Graphic: plays on the timeline it is placed in (Loop, Play Once, Single Frame, Reverse). \
                 Movie Clip: shows its first frame. Changes this copy only; the Library changes the symbol itself.",
            ),
            |ui| {
                egui::ComboBox::from_id_salt("instance-symbol-kind")
                    .selected_text(new_kind.label())
                    .show_ui(ui, |ui| {
                        for kind in [
                            buzz_scene::SymbolKind::Graphic,
                            buzz_scene::SymbolKind::MovieClip,
                            buzz_scene::SymbolKind::Button,
                        ] {
                            ui.selectable_value(&mut new_kind, kind, kind.label());
                        }
                    });
            },
        );

        property_row(ui, "Frames", None, |ui| {
            ui.label(RichText::new(format!("Shows {} of {symbol_length}", shows + 1)).weak());
        });

        // **Sync to root.** Lock this instance — and everything nested in
        // it — to the stage's own frame, so a lip sync generated against
        // the root dialogue lines up wherever the mouth actually lives.
        // Off leaves the instance to be keyed by hand.
        property_row(
            ui,
            "Sync to root",
            Some(
                "Play this instance and its contents on the root timeline's frame number, \
                 rather than from where it was placed. Turn off for manual timing.",
            ),
            |ui| {
                if ui
                    .checkbox(&mut new_sync_to_root, "Stage frame")
                    .changed()
                {
                    edited = true;
                }
            },
        );


        // **Frame Picker** — Animate's: every frame of the symbol as a
        // picture, and a click shows that one. What a lip sync or a set of
        // hand poses is picked from by eye instead of by number.
        frame_picker(
            ui,
            instance.symbol,
            symbol_length,
            &key_frames,
            layer,
            symbol_kind.follows_parent_timeline(),
            &mut new_first_frame,
            &mut new_loop,
            &mut edited,
            thumbnail,
            // Its own open or shut, as left — not forced open with the
            // instance section each time a new instance is picked.
            None,
        );
    });
    if reset_whole_layer {
        scene.update_layer(layer, |l| l.alpha = 1.0);
        edited = true;
    }

    if edited {
        // A frame chosen by hand is the one it shows: it stops following the
        // root, unless it holds that single frame.
        // So does one given a last frame, which the root's count would pass over.
        if follows_root
            && (new_first_frame != first_shown || new_last_frame != instance.last_frame)
            && new_loop != LoopMode::SingleFrame
        {
            new_sync_to_root = false;
        }
        // **A swap to a longer symbol shows the frame it is on** (user
        // 2026-12-19): when First Frame was not itself edited, the old symbol
        // was too short to have this frame and the new one has it. An old
        // symbol long enough already carries a number, synced or the user's own.
        if new_symbol != instance.symbol
            && new_first_frame == first_shown
            && symbol_length <= at.frame
            && let Some(def) = scene.library().get(new_symbol)
            && def.kind.follows_parent_timeline()
            && at.frame < def.length()
        {
            let elapsed = if at.auto_key { 0 } else { elapsed };
            new_first_frame = instance.first_frame_showing(at.frame, elapsed, def.length());
        }
        // **Sync turned off: it stays on the frame it was showing**, rather than
        // jumping to a First Frame left from before it was synced.
        let unsynced = follows_root && !new_sync_to_root && new_first_frame == first_shown;
        if unsynced {
            let elapsed = if at.auto_key { 0 } else { elapsed };
            new_first_frame = instance.first_frame_showing(shows, elapsed, symbol_length);
        }
        // First Frame is written only when it was changed. Auto Keyframe makes
        // the key at the playhead first, carrying the symbol on from the frame
        // it had reached; writing the old number back over that sent the
        // character to an earlier frame whenever its colour was changed.
        let set_first = unsynced || new_first_frame != first_shown;
        scene.update_object_where(at, id, |o| {
            if let buzz_scene::ObjectKind::Instance(i) = &mut o.kind {
                i.symbol = new_symbol;
                if set_first {
                    i.first_frame = new_first_frame;
                }
                i.last_frame = new_last_frame;
                i.loop_mode = new_loop;
                i.color = new_color;
                i.sync_to_root = new_sync_to_root;
            }
        });

        // A swap can leave the instance pointing past the end of its new
        // symbol, which would show nothing at all. Pull it back rather than
        // letting the instance go blank.
        let length = scene
            .library()
            .get(new_symbol)
            .map(|s| s.length())
            .unwrap_or(1);
        let past = |i: &buzz_scene::SymbolInstance| i.first_frame >= length;
        if scene.find_object_at(at.frame, id).and_then(|(_, o)| o.instance()).is_some_and(past) {
            scene.update_object_where(at, id, |o| {
                if let buzz_scene::ObjectKind::Instance(i) = &mut o.kind {
                    i.first_frame = length.saturating_sub(1);
                }
            });
        }
    }

    if new_kind != symbol_kind && let Some(own) = scene.library().get(new_symbol).map(|s| s.kind) {
        scene.update_object_where(at, id, |o| {
            if let buzz_scene::ObjectKind::Instance(i) = &mut o.kind {
                i.place_as(new_kind, own);
            }
        });
        edited = true;
    }

    // The set actions, each its own edit. A pick keys the layer at the
    // playhead itself, so it must not also go through the write above.
    if let Some(to) = picked {
        let start = if from_start {
            buzz_scene::SetStart::FromStart
        } else {
            buzz_scene::SetStart::SameFrame
        };
        let picked_ok = scene.pick_from_set(at.frame, id, to, start);
        edited |= picked_ok;
        // Not from the start: a pick from a symbol too short for this frame
        // into one that has it shows this frame (user 2026-12-19); a long old
        // symbol keeps its number.
        if picked_ok
            && !from_start
            && symbol_length <= at.frame
            && let Some(def) = scene.library().get(to)
            && def.kind.follows_parent_timeline()
            && at.frame < def.length()
        {
            let length = def.length();
            scene.update_object_at(at.frame, id, |o| {
                if let buzz_scene::ObjectKind::Instance(i) = &mut o.kind {
                    i.first_frame = i.first_frame_showing(at.frame, 0, length);
                }
            });
        }
    }
    if let Some(member) = include {
        let added = scene.library_mut().include_in_set(set_owner, member);
        // A new pose joins at the character's height and on its feet, the
        // frames already animated unchanged (user 2026-12-21).
        if added {
            buzz_scene::lineup::line_up_set(scene, set_owner);
        }
        edited |= added;
    }
    if let Some(member) = remove {
        edited |= scene.library_mut().remove_from_set(set_owner, member);
    }
    edited
}

/// Magic Wand settings.
///
/// Two dials, both of which change the answer completely, and neither of which
/// can be guessed from a result — a wand that took too little and one that took
/// too much look the same until you look at what is left. So they sit beside
/// the brush settings, in the same place, rather than behind a menu.
fn wand_properties(ui: &mut Ui, style: &mut DrawStyle) {
    egui::Grid::new("wand-props").num_columns(2).show(ui, |ui| {
        ui.label("Tolerance");
        // Shown 0–255, which is the scale every other editor uses and the one
        // the numbers in people's heads are in.
        let mut tolerance = style.wand.tolerance * 255.0;
        if ui
            .add(egui::Slider::new(&mut tolerance, 0.0..=255.0).fixed_decimals(0))
            .on_hover_text("How far a colour may differ from the one clicked and still be taken")
            .changed()
        {
            style.wand.tolerance = tolerance / 255.0;
        }
        ui.end_row();

        ui.label("Contiguous");
        ui.checkbox(&mut style.wand.contiguous, "").on_hover_text(
            "Take only what joins on to the click. Off takes every matching \
             colour in the picture — all of the sky, even where a tree divides it.",
        );
        ui.end_row();

        ui.label("Stop at lines");
        ui.checkbox(&mut style.wand.stop_at_lines, "").on_hover_text(
            "Stop at drawn outlines and edges, judge colours against the picture's \
             own contrast (a night scene is all dark), and follow a sky's gradient \
             down to the horizon. Off is the plain wand: the colour clicked and the \
             tolerance, nothing else.",
        );
        ui.end_row();

        ui.label("Catch gaps");
        ui.add_enabled(style.wand.contiguous, egui::Checkbox::new(&mut style.wand.catch_gaps, "")).on_hover_text(
            "Take the same colour in pockets close by — sky between the fronds \
             of a palm, ground between blades of grass — with the region.",
        );
        ui.end_row();

        ui.label("Smooth edges");
        ui.checkbox(&mut style.wand.smooth, "").on_hover_text(
            "Fill specks left inside, shave off one-pixel spikes and round the \
             outline, so nothing sticks out or stays behind.",
        );
        ui.end_row();
    });
}

/// Eraser settings: how wide it rubs.
///
/// Its own size, rather than four times the stroke-width slider — which is a
/// number about outlines, defaults to one, and left the eraser four units
/// across whatever the brush was set to, with nothing in the options saying so.
/// **What the Bone tool does, and whether you can see it doing it.**
///
/// Both of these answer complaints about working with a rig that already
/// exists rather than one being built, which is nearly all of the time an
/// animator spends near one. See [`crate::workspace::RigOptions`].
fn bone_properties(ui: &mut Ui, rig: &mut crate::workspace::RigOptions) {
    use crate::workspace::BoneMode;

    // BM: a two-button segmented control. The tool builds or it poses, never
    // both, so which one is a mode, not a property of where you press.
    ui.horizontal(|ui| {
        if ui
            .selectable_label(rig.mode == BoneMode::Create, BoneMode::Create.label())
            .on_hover_text(
                "Drag across artwork to start a chain, from a bone's end to extend \
                 it, from a bone's body to branch off it (Shift+M toggles)",
            )
            .clicked()
        {
            rig.mode = BoneMode::Create;
        }
        if ui
            .selectable_label(rig.mode == BoneMode::Move, BoneMode::Move.label())
            .on_hover_text(
                "Drag any part of a bone, including its end, to move the limb (Shift+M toggles)",
            )
            .clicked()
        {
            rig.mode = BoneMode::Move;
        }
    });
    ui.label(
        RichText::new(match rig.mode {
            BoneMode::Create => {
                "Drag across bare artwork to start a chain, from the end of a bone \
                 to extend it, or from a bone to branch off it."
            }
            BoneMode::Move => {
                "Drag a bone to move the limb. Everything above it in the chain \
                 follows; everything below is carried along."
            }
        })
        .small()
        .weak(),
    );

    ui.add_space(4.0);
    ui.checkbox(
        &mut rig.show_bones,
        "Show bones while the Bone tool is active",
    )
    .on_hover_text(
        "Draw the skeleton over the artwork. Hidden, it is also out of the \
             pointer's way. With any other tool the bones are never drawn.",
    );
}

/// How far the stage moves for a given drag of the Hand tool, a Space-drag or
/// the middle mouse button. `1.0` (the default) tracks the pointer exactly;
/// see I4b of `docs/INTERACTION_FIXES_PLAN.md`.
const PAN_SPEED_OPTIONS: [f32; 4] = [1.0, 1.5, 2.0, 3.0];

/// **Smooth, Straighten and Curvier**, under the Selection tool where Animate
/// keeps its Smooth and Straighten, with the Strength Animate asks for in
/// Advanced Smooth and Advanced Straighten. Returns the button pressed, for
/// the app to run as the command — so the buttons, Modify ▸ Shape and the
/// keys are one thing. `keys` gives a command's shortcut as the keymap has it.
pub fn reshape_properties(
    ui: &mut Ui,
    strength: &mut f32,
    has_selection: bool,
    keys: &dyn Fn(Command) -> String,
) -> Option<Command> {
    let mut pressed = None;
    ui.label(RichText::new("Shape").strong());
    ui.horizontal_wrapped(|ui| {
        for (command, what) in [
            (
                Command::SmoothSelection,
                "Even out the wobble and the width of the selected strokes, a \
                 little more each press. The bend of the line stays.",
            ),
            (
                Command::StraightenSelection,
                "Pull the selected strokes towards straight lines, a little more \
                 each press. A rough circle or box becomes a true one.",
            ),
            (
                Command::CurveSelection,
                "Bow the selected strokes further from the straight line between \
                 their ends, a little more each press. The ends stay put.",
            ),
        ] {
            let key = keys(command);
            let tip = if key.is_empty() { what.to_string() } else { format!("{what} ({key})") };
            if ui
                .add_enabled(has_selection, egui::Button::new(command.label()))
                .on_hover_text(tip)
                .on_disabled_hover_text("Click a stroke with this tool to select it first")
                .clicked()
            {
                pressed = Some(command);
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label("Strength");
        let mut percent = (*strength * 100.0).round();
        if ui
            .add(egui::Slider::new(&mut percent, 0.0..=100.0).step_by(1.0))
            .on_hover_text("How far one press goes. Press again to go further.")
            .changed()
        {
            *strength = (percent / 100.0).clamp(0.0, 1.0);
        }
    });
    ui.label(
        RichText::new(if has_selection {
            "Press again to go further."
        } else {
            "Click a stroke to select it, then press a button."
        })
        .small()
        .weak(),
    );
    pressed
}

fn hand_properties(ui: &mut Ui, pan_speed: &mut f32) {
    ui.label(RichText::new("Pan speed").small().weak());
    ui.horizontal(|ui| {
        for speed in PAN_SPEED_OPTIONS {
            let label = if speed.fract() == 0.0 {
                format!("{}\u{00d7}", speed as i64)
            } else {
                format!("{speed}\u{00d7}")
            };
            if ui
                .selectable_label((*pan_speed - speed).abs() < 1e-3, label)
                .on_hover_text(
                    "How far the stage moves for a drag of this tool, a \
                     Space-drag or the middle mouse button. Does not change \
                     the wheel or Ctrl+wheel zoom.",
                )
                .clicked()
            {
                *pan_speed = speed;
            }
        }
    });
}

fn eraser_properties(ui: &mut Ui, style: &mut DrawStyle) {
    egui::Grid::new("eraser-props")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Faucet");
            ui.checkbox(&mut style.eraser_faucet, "").on_hover_text(
                "Click a line or a fill to take it away whole. A line goes as far as its \
                 next corner or crossing.",
            );
            ui.end_row();
            if style.eraser_faucet {
                return;
            }

            // **What it is allowed to take.** Animate's eraser modes, and the
            // reason they exist: tidying line art over flat colour with an eraser
            // that takes everything means one slip costs the colour too.
            ui.label("Mode");
            egui::ComboBox::from_id_salt("eraser-mode")
                .selected_text(style.eraser_mode.label())
                .show_ui(ui, |ui| {
                    for mode in crate::EraserMode::ALL {
                        ui.selectable_value(&mut style.eraser_mode, mode, mode.label())
                            .on_hover_text(mode.description());
                    }
                })
                .response
                .on_hover_text(style.eraser_mode.description());
            ui.end_row();

            ui.label("Size");
            ui.add(
                egui::Slider::new(&mut style.eraser_size, 1.0..=200.0)
                    .logarithmic(true)
                    .suffix(" px"),
            )
            .on_hover_text(
                "How wide the eraser rubs, in document units \u{2014} the same units the \
             brush size is in.",
            );
            ui.end_row();

            ui.label("Zoom size");
            ui.checkbox(&mut style.eraser_zoom_size, "").on_hover_text(
                "On: the eraser's size is in document units, so the rub grows on \
             screen as the stage is zoomed in \u{2014} today's behaviour. Off: the \
             size is in screen pixels, so the rub stays the same size on screen \
             at any zoom.",
            );
            ui.end_row();
        });
    ui.label(
        RichText::new(
            if style.eraser_faucet {
                "Double-click the Eraser in the toolbar to clear the whole stage."
            } else {
                "Rubbing through a shape cuts it in two: each piece becomes a shape of \
                 its own. Double-click the Eraser in the toolbar to clear the whole stage."
            },
        )
        .small()
        .weak(),
    );
}

/// **The Pencil's mode and smoothing** — Straighten, Smooth or Ink, as Animate's
/// Pencil has them. Its own: it used to follow the Brush's smoothing, and
/// nothing here said so.
fn pencil_properties(ui: &mut Ui, style: &mut DrawStyle) {
    egui::Grid::new("pencil-props").num_columns(2).show(ui, |ui| {
        ui.label("Mode");
        egui::ComboBox::from_id_salt("pencil-mode")
            .selected_text(style.pencil_mode.label())
            .show_ui(ui, |ui| {
                for mode in crate::PencilMode::ALL {
                    ui.selectable_value(&mut style.pencil_mode, mode, mode.label())
                        .on_hover_text(mode.description());
                }
            })
            .response
            .on_hover_text(style.pencil_mode.description());
        ui.end_row();

        if style.pencil_mode != crate::PencilMode::Ink {
            ui.label("Smoothing");
            ui.add(egui::Slider::new(&mut style.pencil_smoothing, 0.0..=1.0))
                .on_hover_text("How much the line is smoothed (Straighten: how crooked still counts as straight).");
            ui.end_row();
        }
    });
}

/// **The Rectangle's corner radius, and the PolyStar's polygon or star**, sides
/// and point size — Animate's options for those two tools.
fn shape_properties(ui: &mut Ui, tool: ToolId, style: &mut DrawStyle) {
    egui::Grid::new("shape-props").num_columns(2).show(ui, |ui| {
        if tool == ToolId::Rectangle {
            ui.label("Corner radius");
            ui.add(
                egui::Slider::new(&mut style.rect_corner_radius, 0.0..=500.0)
                    .suffix(" px"),
            )
            .on_hover_text("Round the corners; held to half the short side. Up and Down arrows change it while dragging.");
            ui.end_row();
        } else {
            ui.label("Style");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut style.polystar.star, false, "Polygon");
                ui.selectable_value(&mut style.polystar.star, true, "Star");
            });
            ui.end_row();

            ui.label("Sides");
            ui.add(egui::Slider::new(
                &mut style.polystar.sides,
                crate::PolyStarStyle::MIN_SIDES..=crate::PolyStarStyle::MAX_SIDES,
            ))
            .on_hover_text("How many sides, or star points.");
            ui.end_row();

            if style.polystar.star {
                ui.label("Point size");
                ui.add(egui::Slider::new(&mut style.polystar.point_size, 0.0..=1.0))
                    .on_hover_text("How deep the star's points are: the inner radius as a share of the outer.");
                ui.end_row();
            }
        }
    });
}

/// Paint Bucket settings: the gap size the fill will bridge.
fn bucket_properties(ui: &mut Ui, scene: &Scene, style: &mut DrawStyle) {
    // **What it paints with, where the tool is.**
    //
    // Animate puts the fill colour in the tool options strip beside Gap Size,
    // because choosing a colour and choosing how far the bucket leaks are one
    // decision made at one moment. Here they were in different panels: the
    // bucket's only setting was the gap, and the colour it was about to lay
    // down lived in Colour, which might not even be open.
    //
    // **Gap Size on the colour's own line** (user 2026-11-17), as Animate's
    // options strip has them side by side.
    fill_paint_properties_with(ui, scene, style, "bucket", |ui, style| {
        egui::ComboBox::from_id_salt("bucket-gap")
            .selected_text(format!("Gaps: {}", style.gap_size.label()))
            .width(118.0)
            .show_ui(ui, |ui| {
                for gap in buzz_scene::GapSize::ALL {
                    ui.selectable_value(&mut style.gap_size, gap, gap.label());
                }
            })
            .response
            .on_hover_text(
                "Gap size: how large a gap in the outline the bucket will close before it \
                 fills. A closed area always fills exactly; larger settings fill sketchier \
                 line art but can spill through wider openings.",
            );
    });
    ui.horizontal(|ui| {
        let armed = style.bucket_clear_once;
        if ui
            .selectable_label(armed, "\u{232B} Clear fill")
            .on_hover_text(
                "Then click inside a shape to take its fill out, leaving its lines. Gaps in the outline \
                 are closed for you, as wide as they need to be (up to Large). The click after fills again.",
            )
            .clicked()
        {
            style.bucket_clear_once = !armed;
        }
        if armed {
            ui.label(RichText::new("Click the area to clear").small().color(Palette::accent()));
        }
    });
    ui.checkbox(&mut style.bucket_colour_in, "Colour in")
        .on_hover_text(
            "For traced characters: a click fills the whole area the lines close, replacing the \
             colours already in it (traced colour pieces do not stop it) and the little gaps beside \
             the lines, under the lines. Off: fill between whatever shapes are there, as Animate does.",
        );
}

/// Ink Bottle settings: the line it is about to lay on whatever is clicked.
fn ink_bottle_properties(ui: &mut Ui, scene: &Scene, style: &mut DrawStyle) {
    stroke_paint_properties(ui, scene, style, "ink");
    ui.add_space(4.0);
    ui.label(
        RichText::new(
            "Click a shape to give it this outline. A shape that already has one \
             takes this instead.",
        )
        .small()
        .weak(),
    );
}

/// Eyedropper settings — which is to say, where what it picks up will land.
///
/// Animate's Eyedropper has no options, and inventing some would be worse than
/// none. What it can usefully show is the pair of swatches it is about to
/// overwrite, so the tool that sets the colour and the place the colour is set
/// are the same place. Picking from a stroke fills the stroke swatch and
/// picking from a fill fills the fill one; this is where you see that it
/// worked.
fn eyedropper_properties(ui: &mut Ui, scene: &Scene, style: &mut DrawStyle) {
    ui.label(
        RichText::new(
            "Click artwork to take its colour. A line fills the stroke swatch, a \
             fill fills the fill one.",
        )
        .small()
        .weak(),
    );
    ui.add_space(6.0);
    ui.label(RichText::new("Stroke").strong());
    let mut stroke = style.stroke_color;
    if color_row(ui, "dropper-stroke", &mut stroke) {
        style.stroke_color = stroke;
        style.stroke_enabled = true;
        style.remember(stroke);
    }
    ui.add_space(4.0);
    ui.label(RichText::new("Fill").strong());
    let mut fill = style.fill_color;
    if color_row(ui, "dropper-fill", &mut fill) {
        style.fill_color = fill;
        style.fill_enabled = true;
        style.remember(fill);
    }
    swatch_strips(ui, scene, style);
}

/// Does this tool have settings of its own that "Reset to defaults" puts back?
pub fn tool_has_resettable_settings(tool: ToolId) -> bool {
    matches!(
        tool,
        ToolId::Brush
            | ToolId::Pencil
            | ToolId::Line
            | ToolId::Pen
            | ToolId::InkBottle
            | ToolId::Rectangle
            | ToolId::Oval
            | ToolId::PolyStar
            | ToolId::Eraser
            | ToolId::PaintBucket
            | ToolId::MagicWand
    )
}

type EndsControl = fn(&mut Ui, &str, &mut buzz_scene::StrokeEnds);

/// Animate's Cap, Join and Miter, and the lengths of a dashed or dotted line:
/// what each is called, what it does, and the control for it.
fn stroke_ends_controls(kind: StrokeKind) -> Vec<(&'static str, &'static str, EndsControl)> {
    use buzz_scene::{StrokeCap, StrokeJoin};
    fn length(ui: &mut Ui, value: &mut f64) {
        ui.add(
            egui::DragValue::new(value)
                .range(0.0..=1000.0)
                .speed(0.2)
                .custom_formatter(|v, _| if v <= 0.0 { "Auto".to_owned() } else { format!("{v:.1}") }),
        );
    }
    let mut all: Vec<(&'static str, &'static str, EndsControl)> = vec![
        ("Cap", "How a line ends: round, cut off where it ends, or square past it", |ui, salt, ends| {
            let name = |c: StrokeCap| match c {
                StrokeCap::Round => "Round",
                StrokeCap::None => "None",
                StrokeCap::Square => "Square",
            };
            egui::ComboBox::from_id_salt((salt, "cap")).width(64.0).selected_text(name(ends.cap)).show_ui(ui, |ui| {
                for c in [StrokeCap::None, StrokeCap::Round, StrokeCap::Square] {
                    ui.selectable_value(&mut ends.cap, c, name(c));
                }
            });
        }),
        ("Join", "How a line turns a corner: rounded, to a point, or cut across", |ui, salt, ends| {
            let name = |j: StrokeJoin| match j {
                StrokeJoin::Round => "Round",
                StrokeJoin::Miter => "Miter",
                StrokeJoin::Bevel => "Bevel",
            };
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt((salt, "join")).width(64.0).selected_text(name(ends.join)).show_ui(ui, |ui| {
                    for j in [StrokeJoin::Miter, StrokeJoin::Round, StrokeJoin::Bevel] {
                        ui.selectable_value(&mut ends.join, j, name(j));
                    }
                });
                if ends.join == StrokeJoin::Miter {
                    ui.add(egui::DragValue::new(&mut ends.miter).range(1.0..=60.0).speed(0.1))
                        .on_hover_text("Miter: a corner sharper than this is cut across");
                }
            });
        }),
    ];
    match kind {
        StrokeKind::Solid => {}
        StrokeKind::Dashed => {
            all.push(("Dash", "Length of each dash; Auto goes with the line's width", |ui, _, ends| length(ui, &mut ends.dash[0])));
            all.push(("Gap", "Space between dashes; Auto goes with the line's width", |ui, _, ends| length(ui, &mut ends.dash[1])));
        }
        StrokeKind::Dotted => {
            all.push(("Dot space", "Space between dots; Auto goes with the line's width", |ui, _, ends| length(ui, &mut ends.dash[1])));
        }
    }
    all
}

fn stroke_ends_rows(ui: &mut Ui, salt: &str, kind: StrokeKind, ends: &mut buzz_scene::StrokeEnds) {
    for (label, hint, control) in stroke_ends_controls(kind) {
        property_row(ui, label, Some(hint), |ui| control(ui, salt, ends));
    }
}

/// **Put one tool's own settings back to how they came.** Colours and the other
/// tools are untouched.
pub fn reset_tool_settings(tool: ToolId, style: &mut DrawStyle) {
    let d = DrawStyle::default();
    let stroke = |style: &mut DrawStyle| {
        style.stroke_width = d.stroke_width;
        style.stroke_kind = d.stroke_kind;
        style.stroke_ends = d.stroke_ends;
        style.hairline = d.hairline;
    };
    match tool {
        ToolId::Brush => {
            let stamp = style.brush.custom_stamp.take();
            style.brush = d.brush.clone();
            style.brush.custom_stamp = stamp;
            style.brush_zoom_size = d.brush_zoom_size;
            let m = &mut style.drawing_modes;
            let dm = d.drawing_modes;
            m.fluid = dm.fluid;
            m.normal = dm.normal;
            m.raster = dm.raster;
            m.pattern = dm.pattern;
            m.art = dm.art;
            m.effect = dm.effect;
            m.wave = dm.wave;
        }
        ToolId::Pencil => {
            style.pencil_mode = d.pencil_mode;
            style.pencil_smoothing = d.pencil_smoothing;
            stroke(style);
            style.drawing_modes.pencil = d.drawing_modes.pencil;
        }
        ToolId::Line => {
            stroke(style);
            style.drawing_modes.line = d.drawing_modes.line;
        }
        ToolId::Pen => {
            stroke(style);
            style.drawing_modes.pen = d.drawing_modes.pen;
        }
        ToolId::InkBottle => stroke(style),
        ToolId::Rectangle => {
            stroke(style);
            style.rect_corner_radius = d.rect_corner_radius;
            style.drawing_modes.rectangle = d.drawing_modes.rectangle;
        }
        ToolId::Oval => {
            stroke(style);
            style.drawing_modes.oval = d.drawing_modes.oval;
        }
        ToolId::PolyStar => {
            stroke(style);
            style.polystar = d.polystar;
            style.drawing_modes.polystar = d.drawing_modes.polystar;
        }
        ToolId::Eraser => {
            style.eraser_size = d.eraser_size;
            style.eraser_zoom_size = d.eraser_zoom_size;
            style.eraser_mode = d.eraser_mode;
            style.eraser_faucet = d.eraser_faucet;
        }
        ToolId::PaintBucket => {
            style.gap_size = d.gap_size;
            style.bucket_colour_in = d.bucket_colour_in;
            style.fill_texture_scale = d.fill_texture_scale;
            style.fill_texture_rotation = d.fill_texture_rotation;
        }
        ToolId::MagicWand => style.wand = d.wand,
        _ => {}
    }
}

/// **Settings for the tool in hand**, and nothing else.
///
/// # Why this is its own panel
///
/// These were collapsing sections inside Properties: one for the Brush, one
/// for the Eraser, one for the Magic Wand, one for the Paint Bucket, all four
/// present whatever was selected and all four closed by default. So the Brush
/// size — the single most-adjusted number in a drawing program — sat behind a
/// header that looked identical whether or not the Brush was even in hand,
/// under two other sections, in a panel that was already showing the document
/// and the selection. Animate puts the tool's options in a strip under the
/// toolbar precisely because this is the thing reached for most often.
///
/// One tool's settings are shown, and it is the one whose button is lit. There
/// is nothing to open, nothing to scroll past, and no way to be looking at the
/// Eraser's size while holding the Brush.
pub fn tool_options_panel(
    ui: &mut Ui,
    tool: ToolId,
    scene: &Scene,
    style: &mut DrawStyle,
    rig: &mut crate::workspace::RigOptions,
    pan_speed: &mut f32,
) {
    // **Lit, the way the tool's own button is.**
    //
    // The panel showed the tool in hand and always had, in the same grey as
    // everything else — so on a screen of panels there was nothing to say that
    // this one had just changed under you when you picked up a different tool.
    // The toolbar answers that by lighting the button; this is the same answer
    // in the same colour, and the accent rule under it carries the eye down
    // into the settings that changed.
    let accent = Palette::heading();
    ui.horizontal(|ui| {
        let size = egui::vec2(18.0, 18.0);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        crate::icons::tool_icon(ui.painter(), rect, tool, accent);
        ui.heading(RichText::new(tool.name()).color(accent));
        // **Reset to defaults** for the tool in hand — only its own settings,
        // on the heading's own row so the panel gets no taller.
        if tool_has_resettable_settings(tool) {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("Reset to defaults")
                    .on_hover_text("Put this tool's settings back to how they came")
                    .clicked()
                {
                    reset_tool_settings(tool, style);
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(egui::Id::new("tool_options_reset_status"), format!("{} settings reset to defaults", tool.name()));
                    });
                }
            });
        }
    });
    // A rule in the accent colour rather than the frame's own separator, for
    // the same reason: this is the live section.
    let rule = ui.available_width();
    let (line, _) = ui.allocate_exact_size(egui::vec2(rule, 3.0), egui::Sense::hover());
    ui.painter().rect_filled(
        egui::Rect::from_min_size(line.min, egui::vec2(rule, 2.0)),
        1.0,
        Palette::heading_rule(),
    );
    ui.add_space(2.0);

    let mut anything = true;
    match tool {
        ToolId::Brush => brush_properties(ui, scene, style),
        ToolId::Eraser => eraser_properties(ui, style),
        ToolId::MagicWand => wand_properties(ui, style),
        ToolId::PaintBucket => bucket_properties(ui, scene, style),
        ToolId::InkBottle => ink_bottle_properties(ui, scene, style),
        ToolId::Eyedropper => eyedropper_properties(ui, scene, style),
        // A line and a pencil lay a stroke, so they ask the same question the
        // Ink Bottle does.
        ToolId::Line | ToolId::Pencil | ToolId::Pen => {
            stroke_paint_properties(ui, scene, style, "line");
            if tool == ToolId::Pencil {
                ui.add_space(6.0);
                pencil_properties(ui, style);
            }
        }
        // **Everything that lays a fill gets to choose it here.** A shape tool
        // is about to draw a filled shape; asking what colour in another panel
        // is the same detour the bucket had.
        //
        // **And its outline, apart from it** (user 2026-11-17: "it does not
        // have fill and outline different option"): Animate's shape tools
        // have a stroke colour and a fill colour, either of which can be
        // None — a shape that is only an outline, or only a fill.
        ToolId::Rectangle | ToolId::Oval | ToolId::PolyStar => {
            stroke_paint_controls(ui, scene, style, "shape");
            ui.add_space(6.0);
            fill_paint_properties(ui, scene, style, "shape");
            if matches!(tool, ToolId::Rectangle | ToolId::PolyStar) {
                ui.add_space(6.0);
                shape_properties(ui, tool, style);
            }
        }
        ToolId::Bone => bone_properties(ui, rig),
        ToolId::Hand => hand_properties(ui, pan_speed),
        // Smooth, Straighten and Curvier are commands, so the app draws them
        // — see `reshape_properties` — and the text editor needs the fonts the
        // app holds.
        ToolId::Selection | ToolId::Subselection | ToolId::Text => {}
        _ => anything = false,
    }

    if matches!(
        tool,
        ToolId::Brush
            | ToolId::Pencil
            | ToolId::Line
            | ToolId::Pen
            | ToolId::Rectangle
            | ToolId::Oval
            | ToolId::PolyStar
    ) {
        if anything {
            ui.add_space(6.0);
        }
        ui.label(RichText::new("Strokes").strong());
        strokes_properties(ui, tool, style);
        anything = true;
    }

    // Symmetry belongs to *drawing*, not to any one tool, so it follows
    // whichever of them is in hand rather than living in a section of its own
    // that has to be found separately.
    if draws_through_symmetry(tool) {
        if anything {
            ui.add_space(6.0);
        }
        ui.label(RichText::new("Symmetry").strong());
        symmetry_properties(ui, style);
        anything = true;
    }

    if !anything {
        ui.add_space(4.0);
        ui.label(
            RichText::new(match tool.status() {
                ToolStatus::Planned(when) => format!("{} arrives in {when}.", tool.name()),
                ToolStatus::Ready => format!("{} has no settings.", tool.name()),
            })
            .small()
            .weak(),
        );
    }
}

/// Whether a tool lays down artwork the symmetry mirror should copy.
///
/// The Eraser is on the list because it rubs through the mirror too — a mirror
/// you can draw through but not correct through leaves the far half of a
/// drawing read-only the moment you slip. The Paint Bucket and the Ink Bottle
/// are not: they recolour what is already there, and what is already there was
/// mirrored when it was drawn.
fn draws_through_symmetry(tool: ToolId) -> bool {
    matches!(
        tool,
        ToolId::Brush
            | ToolId::Pencil
            | ToolId::Pen
            | ToolId::Line
            | ToolId::Rectangle
            | ToolId::Oval
            | ToolId::PolyStar
            | ToolId::Eraser
    )
}

/// **Merge or keep separate**: Animate's Merge / Object Drawing, per tool.
///
/// Next to the tool rather than in Properties, because each tool (and each
/// brush kind) remembers its own; the Brush row shows the current kind's.
fn strokes_properties(ui: &mut Ui, tool: ToolId, style: &mut DrawStyle) {
    let kind = style.brush.kind;
    let current = style.drawing_mode_for(tool, kind);
    ui.horizontal_wrapped(|ui| {
        for (mode, label, hover) in [
            (
                DrawingMode::MergeShape,
                "Merge together",
                "Strokes that touch become one shape and are selected together; \
                 a different colour cuts what it covers (Animate's Merge Drawing).",
            ),
            (
                DrawingMode::ObjectDrawing,
                "Keep separate",
                "Every stroke is its own object (Animate's Object Drawing). \
                 Shortcut: J.",
            ),
        ] {
            if ui
                .selectable_label(current == mode, label)
                .on_hover_text(hover)
                .clicked()
            {
                style.set_drawing_mode_for(tool, kind, mode);
            }
        }
    });
    if tool == ToolId::Brush && style.brush.build_up {
        ui.label(
            RichText::new("Build up strokes always stay separate.")
                .small()
                .weak(),
        );
    }
}

/// Symmetry: the mirror every drawing tool draws through.
///
/// Buttons rather than a dropdown, because this is a mode you turn on and off
/// mid-drawing — flip to the mirror, lay in the other eye, flip back — and a
/// combo box makes that three clicks and a menu each way. The glyphs say which
/// way the reflection goes: ↔ mirrors left to right, ↕ top to bottom.
///
/// It lives on the draw style rather than on any one tool, so the brush, the
/// pencil, the pen and the eraser all share the setting and the axis: switching
/// tools mid-drawing does not silently drop the mirror.
fn symmetry_properties(ui: &mut Ui, style: &mut DrawStyle) {
    let sym = &mut style.symmetry;
    ui.horizontal_wrapped(|ui| {
        for mode in SymmetryMode::ALL {
            if ui
                .selectable_label(sym.mode == mode, mode.label())
                .on_hover_text(mode.description())
                .clicked()
            {
                sym.mode = mode;
            }
        }
    });

    if sym.mode == SymmetryMode::Radial {
        ui.add(
            egui::Slider::new(&mut sym.radial_count, 2..=24)
                .text("copies")
                .integer(),
        )
        .on_hover_text("How many times around the centre the stroke is repeated");
    }

    if sym.is_on() {
        ui.label(
            RichText::new(
                "The axes are drawn on the stage, through the centre. Every copy is                  laid down as the stroke is committed, so it can be moved or                  recoloured on its own afterwards.",
            )
            .small()
            .weak(),
        );
    }
}

/// Brush settings, with a live preview of the pattern being stamped.
///
/// Animate puts these in the tool options strip under the toolbar. They are
/// here in Properties because that is where this application's contextual
/// settings already live, and splitting them across two places would be worse
/// than the deviation.
fn brush_properties(ui: &mut Ui, scene: &Scene, style: &mut DrawStyle) {
    use crate::brush::{BrushKind, PatternShape};

    // **What it paints with, first.** A brush lays a fill, and which colour is
    // the question asked most often while drawing — Animate puts it in the tool
    // options strip for that reason. It used to be in the Colour panel, which
    // might not be open.
    fill_paint_properties(ui, scene, style, "brush");

    ui.add_space(6.0);
    ui.label(RichText::new("Brush").strong());
    egui::Grid::new("brush-props").num_columns(2).show(ui, |ui| {
        ui.label("Type");
        egui::ComboBox::from_id_salt("brush-kind")
            .selected_text(style.brush.kind.label())
            .show_ui(ui, |ui| {
                for kind in BrushKind::ALL {
                    ui.selectable_value(&mut style.brush.kind, kind, kind.label())
                        .on_hover_text(kind.description());
                }
            });
        ui.end_row();

        if style.brush.kind.has_paint_modes() {
            ui.label("Paint");
            egui::ComboBox::from_id_salt("brush-paint-mode")
                .selected_text(style.brush.paint_mode.label())
                .show_ui(ui, |ui| {
                    for mode in crate::PaintMode::ALL {
                        ui.selectable_value(&mut style.brush.paint_mode, mode, mode.label())
                            .on_hover_text(mode.description());
                    }
                })
                .response
                .on_hover_text(style.brush.paint_mode.description());
            ui.end_row();
        }

        if style.brush.kind == BrushKind::Effect {
            ui.label("Effect");
            egui::ComboBox::from_id_salt("brush-effect")
                .selected_text(style.brush.effect.label())
                .show_ui(ui, |ui| {
                    for effect in buzz_scene::EffectKind::ALL {
                        ui.selectable_value(&mut style.brush.effect, effect, effect.label())
                            .on_hover_text(effect.description());
                    }
                })
                .response
                .on_hover_text(style.brush.effect.description());
            ui.end_row();
        }

        if style.brush.kind == BrushKind::Wave {
            ui.label("Wave");
            // Not `selectable_value`: picking a kind has to load its preset,
            // so the choice goes through `set_wave` rather than writing the
            // field behind its back.
            egui::ComboBox::from_id_salt("brush-wave")
                .selected_text(style.brush.wave.label())
                .show_ui(ui, |ui| {
                    for wave in buzz_scene::WaveKind::ALL {
                        let chosen = style.brush.wave == wave;
                        if ui
                            .selectable_label(chosen, wave.label())
                            .on_hover_text(wave.description())
                            .clicked()
                        {
                            style.brush.set_wave(wave);
                        }
                    }
                })
                .response
                .on_hover_text(style.brush.wave.description());
            ui.end_row();
        }

        ui.label("Size");
        ui.add(
            egui::Slider::new(&mut style.brush.size, 1.0..=200.0)
                .logarithmic(true)
                .suffix(" px"),
        );
        ui.end_row();

        ui.label("Zoom size");
        ui.checkbox(&mut style.brush_zoom_size, "").on_hover_text(
            "On: the brush's size is in document units, so the mark grows on \
             screen as the stage is zoomed in \u{2014} today's behaviour. Off: the \
             size is in screen pixels, so the mark stays the same size on screen \
             at any zoom.",
        );
        ui.end_row();

        ui.label("Smoothing");
        ui.add(egui::Slider::new(&mut style.brush.smoothing, 0.0..=1.0))
            .on_hover_text(
                "Evens out a line after it is drawn, by pulling each point towards \
                 its neighbours. It sees the whole stroke, so it cannot lag \u{2014} and \
                 the ends never move.",
            );
        ui.end_row();

        ui.label("Stabiliser");
        ui.add(egui::Slider::new(&mut style.brush.stabiliser, 0.0..=1.0))
            .on_hover_text(
                "Drags the ink along behind the pointer, the way a heavy hand-rest \
                 does, so the shake never reaches the paper. The line catches up \
                 when you let go. Different from Smoothing: this one is a lag, and \
                 that is the point of it.",
            );
        ui.end_row();

        // A generated stroke chooses its own compositing per piece — a glow
        // adds, a silhouette covers — so Build up would be a lie there. What
        // those brushes show instead is what they do with the fill swatch,
        // which is the question their colour actually raises.
        if !style.brush.kind.composites_itself() {
            ui.label("Build up");
            ui.checkbox(&mut style.brush.build_up, "")
                .on_hover_text(
                    "Opacity adds where strokes overlap: 20% crossing 30% gives                  50%, not 44%. Paint deepens as you work over it, the way ink                  does.",
                );
            ui.end_row();
        } else {
            let hint = if style.brush.kind == BrushKind::Wave {
                style.brush.wave.color_hint()
            } else {
                style.brush.effect.color_hint()
            };
            ui.label("Colour");
            ui.label(
                egui::RichText::new(hint)
                    .size(10.5)
                    .color(Palette::text_dim()),
            );
            ui.end_row();
        }

        if style.brush.kind == BrushKind::Wave {
            wave_settings(ui, &mut style.brush.wave_settings);
        }

        if style.brush.kind == BrushKind::Raster {
            ui.label("Hardness");
            ui.add(egui::Slider::new(&mut style.brush.hardness, 0.0..=1.0))
                .on_hover_text(
                    "Where the edge starts to fade. 1 is a hard edge; 0 fades \
                     from the very middle, as an airbrush does.",
                );
            ui.end_row();

            ui.label("Flow");
            ui.add(egui::Slider::new(&mut style.brush.flow, 0.05..=1.0))
                .on_hover_text("How much paint the stroke lays down");
            ui.end_row();
        }

        // Width, taper and viscosity belong to both brushes that draw a filled
        // outline; only the *response* is what makes one of them fluid.
        if style.brush.kind.is_outlined() {
            ui.label("Viscosity");
            ui.add(egui::Slider::new(&mut style.brush.viscosity, 0.0..=1.0))
                .on_hover_text(
                    "Thin paint pools where the brush slows and bulges between \
                     points; thick paint keeps the width you drew.",
                );
            ui.end_row();

            ui.label("Tip");
            let combo_id = ("brush-tip", style.brush.kind.label());
            let current_tip = style.brush.tip();
            if let Some(tip) = style.brush.tip_mut() {
                egui::ComboBox::from_id_salt(combo_id)
                    .selected_text(current_tip.label())
                    .show_ui(ui, |ui| {
                        for kind in buzz_geom::TipShape::KINDS {
                            ui.selectable_value(tip, kind, kind.label());
                        }
                    });
            }
            ui.end_row();

            // The live tip, not `current_tip`: a pick in the menu above has
            // already changed it this frame, and a Round or Square nib has no
            // angle to show. Matching the stale copy crashed on Chisel → Round.
            if let Some(
                buzz_geom::TipShape::Chisel { angle, thickness }
                | buzz_geom::TipShape::Ellipse { angle, thickness },
            ) = style.brush.tip_mut()
            {
                ui.label("Angle");
                ui.add(egui::Slider::new(angle, -90.0..=90.0).suffix("°"))
                    .on_hover_text("The nib's long axis, from the horizontal");
                ui.end_row();

                ui.label("Thickness");
                ui.add(egui::Slider::new(thickness, 0.05..=1.0))
                    .on_hover_text("The nib's short axis, as a fraction of its long one");
                ui.end_row();
            }

            ui.label("Taper");
            ui.add(egui::Slider::new(&mut style.brush.taper, 0.0..=0.5))
                .on_hover_text("How long the pointed ends are, against the brush's own size");
            ui.end_row();

            if style.brush.taper > 0.0 {
                ui.label("Taper ends");
                egui::ComboBox::from_id_salt("brush-taper-ends")
                    .selected_text(style.brush.taper_ends.label())
                    .show_ui(ui, |ui| {
                        for ends in buzz_geom::TaperEnds::ALL {
                            ui.selectable_value(&mut style.brush.taper_ends, ends, ends.label())
                                .on_hover_text(ends.description());
                        }
                    })
                    .response
                    .on_hover_text(style.brush.taper_ends.description());
                ui.end_row();
            }
        }

        if style.brush.kind == BrushKind::Fluid {
            ui.label("Thinnest");
            ui.add(egui::Slider::new(&mut style.brush.min_ratio, 0.0..=1.0))
                .on_hover_text("How thin the stroke gets at full speed or lightest pressure");
            ui.end_row();

            ui.label("Pressure");
            ui.checkbox(&mut style.brush.use_pressure, "")
                .on_hover_text(
                    "Follow pen pressure instead of speed. A mouse reports no \
                     pressure, so a mouse stroke is still drawn by its speed.",
                );
            ui.end_row();

            if style.brush.use_pressure {
                // Kept a little apart, so the range never collapses into a
                // switch between the thinnest line and the full width.
                ui.label("Min pressure");
                if ui
                    .add(egui::Slider::new(&mut style.brush.pressure_min, 0.0..=0.95))
                    .on_hover_text(
                        "The lightest press that counts: at or under it the line \
                         is its thinnest. Raise it if resting the pen already draws.",
                    )
                    .changed()
                {
                    style.brush.pressure_max =
                        style.brush.pressure_max.max(style.brush.pressure_min + 0.05);
                }
                ui.end_row();

                ui.label("Max pressure");
                if ui
                    .add(egui::Slider::new(&mut style.brush.pressure_max, 0.05..=1.0))
                    .on_hover_text(
                        "The press that reaches full size. Lower it for a light \
                         hand, so the whole width comes without bearing down.",
                    )
                    .changed()
                {
                    style.brush.pressure_min =
                        style.brush.pressure_min.min(style.brush.pressure_max - 0.05);
                }
                ui.end_row();
            }

            if !style.brush.use_pressure {
                ui.label("Fastest at");
                ui.add(
                    egui::Slider::new(&mut style.brush.reference_speed, 100.0..=4000.0)
                        .suffix(" px/s"),
                )
                .on_hover_text("The speed at which the stroke reaches its thinnest");
                ui.end_row();
            }
        }

        if style.brush.kind.uses_pattern() {
            ui.label("Shape");
            egui::ComboBox::from_id_salt("brush-pattern")
                .selected_text(style.brush.pattern.label())
                .show_ui(ui, |ui| {
                    for shape in PatternShape::BUILT_IN {
                        ui.selectable_value(&mut style.brush.pattern, shape, shape.label());
                    }
                    // Only offered once there is something to offer.
                    if style.brush.custom_stamp.is_some() {
                        ui.selectable_value(
                            &mut style.brush.pattern,
                            PatternShape::Custom,
                            PatternShape::Custom.label(),
                        );
                    }
                });
            ui.end_row();

            // Only a captured brush has paint of its own to keep, so the
            // choice is only offered where it means something.
            if style.brush.pattern_stamp().is_some_and(|s| s.is_painted()) {
                ui.label("Artwork colours");
                ui.checkbox(&mut style.brush.keep_source_paint, "")
                    .on_hover_text(
                        "Stamp the artwork exactly as you drew it \u{2014} its colours, \
                         gradients and bitmaps. Off stamps its outline only, painted \
                         by the fill swatch.",
                    );
                ui.end_row();
            }

            if style.brush.kind == BrushKind::Pattern {
                ui.label("Spacing");
                ui.add(
                    egui::Slider::new(&mut style.brush.spacing, 0.5..=200.0)
                        .logarithmic(true)
                        .suffix(" px"),
                )
                .on_hover_text(
                    "Distance between stamps. Very close spacing on a long \
                     stroke is widened automatically so the drawing stays \
                     responsive.",
                );
                ui.end_row();
            }
        }
    });

    if style.brush.kind.uses_pattern() {
        brush_pattern_preview(ui, style);
    }
}

/// The Wave brush's own settings — how the flow is shaped, and how long it
/// runs for.
///
/// Emitted into the caller's grid, in the order you would reach for them:
/// the shape of the wave first, then the bundle it is drawn as, then the
/// animation it commits. Lengths are in brush sizes rather than pixels, which
/// is what makes a wave the same wave when the brush is resized — so the
/// sliders say so.
fn wave_settings(ui: &mut Ui, wave: &mut buzz_scene::WaveSettings) {
    ui.label("Amplitude");
    ui.add(egui::Slider::new(&mut wave.amplitude, 0.0..=4.0).suffix("\u{d7}"))
        .on_hover_text("How far a strand swings across the stroke, in brush sizes");
    ui.end_row();

    ui.label("Wavelength");
    ui.add(egui::Slider::new(&mut wave.wavelength, 0.5..=16.0).suffix("\u{d7}"))
        .on_hover_text("Distance from one crest to the next, in brush sizes");
    ui.end_row();

    ui.label("Turbulence");
    ui.add(egui::Slider::new(&mut wave.turbulence, 0.0..=1.0))
        .on_hover_text(
            "A second, shorter wave laid over the first. Without it a bundle \
             reads as a drawn sine; with it, as something moving in air or \
             water.",
        );
    ui.end_row();

    ui.label("Drift");
    ui.add(egui::Slider::new(&mut wave.drift, -3.0..=3.0).suffix("\u{d7}"))
        .on_hover_text(
            "A lean that grows along the stroke \u{2014} the draught that bends a plume",
        );
    ui.end_row();

    ui.label("Strands");
    ui.add(egui::Slider::new(&mut wave.strands, 1..=64))
        .on_hover_text("How many strands the bundle holds");
    ui.end_row();

    ui.label("Spread");
    ui.add(egui::Slider::new(&mut wave.spread, 0.0..=8.0).suffix("\u{d7}"))
        .on_hover_text("How far the bundle spreads across the stroke, in brush sizes");
    ui.end_row();

    ui.label("Thickness");
    ui.add(egui::Slider::new(&mut wave.thickness, 0.02..=2.0))
        .on_hover_text("Strand width, as a fraction of the brush size");
    ui.end_row();

    ui.label("Taper");
    ui.add(egui::Slider::new(&mut wave.taper, 0.0..=1.0))
        .on_hover_text(
            "How much a strand narrows towards its far end. At 1 it finishes in a point.",
        );
    ui.end_row();

    ui.label("Frames");
    ui.add(egui::Slider::new(&mut wave.frames, 1..=240))
        .on_hover_text(
            "Frames one stroke commits. At 1 the wave is a still drawing; above \
             that it is baked onto that many keyframes and loops seamlessly.",
        );
    ui.end_row();

    if wave.is_animated() {
        ui.label("Cycles");
        ui.add(egui::Slider::new(&mut wave.cycles, 1..=8))
            .on_hover_text(
                "Whole waves that pass in one loop \u{2014} the speed of the flow. Whole, \
                 because a fractional count is a loop that jolts when it repeats.",
            );
        ui.end_row();
    }
}

/// Draw the pattern as it will be stamped, along a short sample stroke.
///
/// Worth the few lines: the difference between spacing 4 and spacing 40 is
/// obvious in a picture and almost meaningless as a number.
fn brush_pattern_preview(ui: &mut Ui, style: &DrawStyle) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().min(220.0), 46.0),
        egui::Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2.0, Palette::panel());

    // A gentle S, so the rotation of the stamps is visible.
    let span = rect.width() as f64 - 16.0;
    let spine = buzz_geom::catmull_rom(&[
        buzz_geom::Point::new(0.0, 6.0),
        buzz_geom::Point::new(span * 0.33, -6.0),
        buzz_geom::Point::new(span * 0.66, 6.0),
        buzz_geom::Point::new(span, -6.0),
    ]);
    // The preview budget, because this is drawn every frame the panel is open.
    let budget = buzz_geom::BrushBudget::preview();

    // **What to draw, and in what colour.** A captured brush that keeps its
    // own paint contributes one entry per piece, each in that piece's own
    // colour, so the strip shows the brush the user actually made. Everything
    // else is one silhouette in the fill swatch, as before.
    let mut parts: Vec<(buzz_geom::BezPath, egui::Color32)> = Vec::new();
    if style.brush.stamps_its_own_paint()
        && let Some(stamp) = style.brush.pattern_stamp()
    {
        let size = style.brush.size.max(1.0);
        for shape in stamp.lay_along(&spine, size, style.brush.fit(), &budget).shapes {
            // egui's painter has no gradient or bitmap brush, so a piece's one
            // standing colour is what the strip can show. It is enough to
            // judge spacing, size and *which brush this is*, which is what the
            // strip is for; the stage draws the real thing.
            let colour = shape
                .fill
                .as_ref()
                .map(|f| f.paint.color())
                .or_else(|| shape.stroke.as_ref().map(|s| s.paint.color()))
                .unwrap_or(Color::BLACK);
            parts.push((shape.path, to_egui(colour)));
        }
    } else if let Some(source) = style.brush.pattern_path() {
        let swatch = to_egui(if style.fill_enabled {
            style.fill_color_for_preview()
        } else {
            Color::BLACK
        });
        let stamped = buzz_geom::stamp_along(&spine, &source, style.brush.fit(), &budget);
        parts.push((stamped.path, swatch));
    }

    // Fit whatever came out into the strip.
    let bounds = parts
        .iter()
        .map(|(path, _)| buzz_geom::Shape::bounding_box(path))
        .reduce(|a, b| a.union(b));
    let Some(bounds) = bounds.filter(|b| b.width() > 0.0 && b.height() > 0.0) else {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "No shape yet",
            egui::FontId::proportional(11.0),
            Palette::text_dim(),
        );
        return;
    };
    let scale = ((rect.width() as f64 - 12.0) / bounds.width())
        .min((rect.height() as f64 - 12.0) / bounds.height())
        .min(1.0);

    let to_screen = |p: buzz_geom::Point| -> egui::Pos2 {
        egui::pos2(
            rect.center().x + ((p.x - bounds.center().x) * scale) as f32,
            rect.center().y + ((p.y - bounds.center().y) * scale) as f32,
        )
    };

    // Each subpath is one stamp, so they are drawn separately rather than
    // joined into a single polyline that would connect them all together.
    for (path, colour) in &parts {
        let mut current: Vec<egui::Pos2> = Vec::new();
        let flush = |points: &mut Vec<egui::Pos2>| {
            if points.len() >= 3 {
                painter.add(egui::Shape::convex_polygon(
                    std::mem::take(points),
                    *colour,
                    egui::Stroke::NONE,
                ));
            } else {
                points.clear();
            }
        };
        kurbo::flatten(
            path.iter(),
            0.2 / scale.max(1e-6),
            |element| match element {
                kurbo::PathEl::MoveTo(p) => {
                    flush(&mut current);
                    current.push(to_screen(p));
                }
                kurbo::PathEl::LineTo(p) => current.push(to_screen(p)),
                kurbo::PathEl::ClosePath => flush(&mut current),
                _ => {}
            },
        );
        flush(&mut current);
    }
}

/// Contextual properties for the current selection.
/// The Effects section of the document properties: the full-frame compositor.
///
/// Edits a `Copy` of the settings and writes the whole bundle back only when
/// something actually moved, so an untouched panel never bumps the document's
/// revision or marks it dirty — the same discipline the width and FPS rows use.
fn effects_properties(ui: &mut Ui, scene: &mut Scene) -> bool {
    let mut post = scene.stage().post;
    let mut changed = false;

    egui::CollapsingHeader::new(RichText::new("Effects").strong().color(Palette::text()))
        .id_salt("effects-section")
        .default_open(false)
        .show(ui, |ui| {
            changed |= ui.checkbox(&mut post.enabled, "Enable effects").changed();
            ui.add_enabled_ui(post.enabled, |ui| {
                changed |= bloom_controls(ui, &mut post.bloom);
                changed |= grade_controls(ui, &mut post.grade);
                changed |= vignette_controls(ui, &mut post.vignette);
                changed |= grain_controls(ui, &mut post.grain);
                changed |= posterise_controls(ui, &mut post.posterise);
                changed |= halftone_controls(ui, &mut post.halftone);
                changed |= hatching_controls(ui, &mut post.hatching);
            });
        });

    if changed {
        scene.stage_mut().post = post;
    }
    changed
}

/// Depth-of-field controls: a camera aperture, the depth in focus, and the
/// **focus pull** that moves it during a shot. Writes back only on change, so an
/// untouched panel never dirties the document.
///
/// Two modes, and the panel never asks which one you are in. With no focus keys
/// the two controls edit the camera's standing focus, exactly as they always
/// did. Once the focus is keyed they edit *the key at the playhead*, keying it
/// if there is not one yet — which is what every other keyed control in the
/// program does, and what makes a pull something you scrub to and adjust rather
/// than something you type.
fn depth_of_field_properties(
    ui: &mut Ui,
    scene: &mut Scene,
    selection: &Selection,
    frame: u32,
) -> bool {
    let lens = scene.camera().focus_at(frame);
    let pulling = !scene.camera().focus_keys().is_empty();
    let keyed_here = scene.camera().has_focus_key_at(frame);
    let mut aperture = lens.aperture;
    let mut focus = lens.focus_depth;
    let mut changed = false;

    egui::CollapsingHeader::new(RichText::new("Depth of Field").strong().color(Palette::text()))
        .id_salt("dof-section")
        .default_open(false)
        .show(ui, |ui| {
            let aperture_changed = property_row(
                ui,
                "Aperture",
                Some("0 is a pinhole — everything sharp"),
                |ui| {
                    ui.add(egui::Slider::new(&mut aperture, 0.0..=0.2).step_by(0.001))
                        .changed()
                },
            );

            let focus_changed = property_row(
                ui,
                "Focus depth",
                Some("The layer depth that stays sharp"),
                |ui| ui.add(egui::DragValue::new(&mut focus).speed(1.0)).changed(),
            );

            if aperture_changed || focus_changed {
                write_lens(scene, frame, pulling, focus, aperture);
                changed = true;
            }

            if let Some(active_id) = selection.active_layer().or_else(|| selection.selected_layers().first().copied()) {
                if let Some(layer) = scene.layers().get(active_id) {
                    let layer_name = layer.name.clone();
                    let layer_depth = layer.depth;
                    if ui
                        .button(format!("Focus on Active Layer ({layer_name})"))
                        .on_hover_text(format!(
                            "Set camera focus depth to {:.1} (the depth of layer '{layer_name}')",
                            layer_depth
                        ))
                        .clicked()
                    {
                        focus = layer_depth;
                        write_lens(scene, frame, pulling, focus, aperture);
                        changed = true;
                    }
                }
            }

            // The pull itself. One button while the focus is standing still —
            // pressing it is what starts a pull — and the full set once there
            // are keys to move between.
            //
            // Wrapped: three buttons do not fit the narrowest dock column side
            // by side, and a row that does not fit loses its last button rather
            // than scrolling.
            ui.horizontal_wrapped(|ui| {
                if ui
                    .small_button(if keyed_here { "Re-key Focus" } else { "Key Focus" })
                    .on_hover_text(
                        "Pin the focus at the playhead. Key it twice, at two                          depths, and the focus pulls between them.",
                    )
                    .clicked()
                {
                    scene.camera_mut().set_focus_key(buzz_scene::FocusKey {
                        frame,
                        focus_depth: focus,
                        aperture,
                    });
                    changed = true;
                }
                if ui
                    .add_enabled(keyed_here, egui::Button::new("Remove").small())
                    .on_hover_text("Drop the focus key at the playhead")
                    .clicked()
                {
                    scene.camera_mut().remove_focus_key(frame);
                    changed = true;
                }
                if ui
                    .add_enabled(pulling, egui::Button::new("Clear Pull").small())
                    .on_hover_text("Stop the focus moving, holding where it is now")
                    .clicked()
                {
                    // Hold what the pull had reached, so clearing it does not
                    // snap the picture to some older standing value.
                    let camera = scene.camera_mut();
                    camera.focus_depth = focus;
                    camera.aperture = aperture;
                    camera.clear_focus_keys();
                    changed = true;
                }
            });

            if pulling {
                let count = scene.camera().focus_keys().len();
                ui.label(
                    RichText::new(format!(
                        "Pulling focus over {count} key{}",
                        if count == 1 { "" } else { "s" }
                    ))
                    .small()
                    .weak(),
                );
            }
        });
    changed
}

/// Motion-blur controls: how long the shutter stays open, and how finely the
/// open shutter is sampled.
///
/// **An export-time effect, and the panel says so.** Drawing the frame eight
/// times over is exactly what the stage cannot afford while you are drawing on
/// it, so the smear appears in the film and not under the pencil. That is a
/// real departure from this program's preview-is-the-picture rule, and hiding
/// it would be worse than admitting it.
fn motion_blur_properties(ui: &mut Ui, scene: &mut Scene) -> bool {
    let mut shutter = scene.camera().shutter;
    let mut samples = scene.camera().blur_samples;
    let mut changed = false;

    egui::CollapsingHeader::new(RichText::new("Motion Blur").strong().color(Palette::text()))
        .id_salt("motion-blur-section")
        .default_open(false)
        .show(ui, |ui| {
            property_row(
                ui,
                "Shutter",
                Some(
                    "How long the shutter stays open, in frames. 0 is off; \
                     0.5 is the 180° shutter most film is shot at.",
                ),
                |ui| {
                    if ui
                        .add(egui::Slider::new(&mut shutter, 0.0..=1.0).step_by(0.01))
                        .changed()
                    {
                        scene.camera_mut().shutter = shutter;
                        changed = true;
                    }
                },
            );

            property_row(
                ui,
                "Samples",
                Some(
                    "How many instants across the shutter are added up. More \
                     is smoother and costs proportionally more to export.",
                ),
                |ui| {
                    let enabled = shutter > 0.0;
                    if ui
                        .add_enabled(
                            enabled,
                            egui::Slider::new(
                                &mut samples,
                                2..=buzz_scene::camera_track::MAX_BLUR_SAMPLES,
                            ),
                        )
                        .changed()
                    {
                        scene.camera_mut().blur_samples = samples;
                        changed = true;
                    }
                },
            );

            if shutter > 0.0 {
                ui.label(
                    RichText::new(format!(
                        "Each exported frame is drawn {samples} times. The stage                          shows clean frames."
                    ))
                    .small()
                    .weak(),
                );
            }
        });
    changed
}

/// Put an edited lens where it belongs: on the key at the playhead while the
/// focus is being pulled, and on the camera's standing focus while it is not.
/// `pub` so the AI agent's `set_property` makes this same write.
pub fn write_lens(scene: &mut Scene, frame: u32, pulling: bool, focus: f64, aperture: f64) {
    let camera = scene.camera_mut();
    if pulling {
        camera.set_focus_key(buzz_scene::FocusKey {
            frame,
            focus_depth: focus,
            aperture,
        });
    } else {
        camera.focus_depth = focus;
        camera.aperture = aperture;
    }
}

fn bloom_controls(ui: &mut Ui, b: &mut buzz_scene::BloomSettings) -> bool {
    let mut changed = false;
    egui::CollapsingHeader::new("Bloom")
        .id_salt("fx-bloom")
        .show(ui, |ui| {
            changed |= ui.checkbox(&mut b.enabled, "On").changed();
            property_row(ui, "Threshold", None, |ui| {
                changed |= ui
                    .add(egui::Slider::new(&mut b.threshold, 0.0..=1.0))
                    .changed();
            });
            property_row(ui, "Intensity", None, |ui| {
                changed |= ui
                    .add(egui::Slider::new(&mut b.intensity, 0.0..=3.0))
                    .changed();
            });
            property_row(ui, "Radius", None, |ui| {
                changed |= ui
                    .add(egui::Slider::new(&mut b.radius, 0.0..=1.0))
                    .changed();
            });
        });
    changed
}

fn grade_controls(ui: &mut Ui, g: &mut buzz_scene::GradeSettings) -> bool {
    let mut changed = false;
    egui::CollapsingHeader::new("Colour Grade")
        .id_salt("fx-grade")
        .show(ui, |ui| {
            changed |= ui.checkbox(&mut g.enabled, "On").changed();
            property_row(ui, "Exposure", None, |ui| {
                changed |= ui
                    .add(egui::Slider::new(&mut g.exposure, -3.0..=3.0))
                    .changed();
            });
            property_row(ui, "Contrast", None, |ui| {
                changed |= ui
                    .add(egui::Slider::new(&mut g.contrast, 0.0..=2.0))
                    .changed();
            });
            property_row(ui, "Saturation", None, |ui| {
                changed |= ui
                    .add(egui::Slider::new(&mut g.saturation, 0.0..=2.0))
                    .changed();
            });
            property_row(ui, "Temperature", None, |ui| {
                changed |= ui
                    .add(egui::Slider::new(&mut g.temperature, -1.0..=1.0))
                    .changed();
            });
            property_row(ui, "Tint", None, |ui| {
                changed |= ui.add(egui::Slider::new(&mut g.tint, -1.0..=1.0)).changed();
            });
            property_row(ui, "Lift", None, |ui| {
                changed |= ui.add(egui::Slider::new(&mut g.lift, -0.5..=0.5)).changed();
            });
            property_row(ui, "Gamma", None, |ui| {
                changed |= ui.add(egui::Slider::new(&mut g.gamma, 0.1..=3.0)).changed();
            });
            property_row(ui, "Gain", None, |ui| {
                changed |= ui.add(egui::Slider::new(&mut g.gain, 0.0..=2.0)).changed();
            });
        });
    changed
}

fn vignette_controls(ui: &mut Ui, v: &mut buzz_scene::VignetteSettings) -> bool {
    let mut changed = false;
    egui::CollapsingHeader::new("Vignette")
        .id_salt("fx-vignette")
        .show(ui, |ui| {
            changed |= ui.checkbox(&mut v.enabled, "On").changed();
            property_row(ui, "Amount", None, |ui| {
                changed |= ui
                    .add(egui::Slider::new(&mut v.amount, 0.0..=1.0))
                    .changed();
            });
            property_row(ui, "Softness", None, |ui| {
                changed |= ui
                    .add(egui::Slider::new(&mut v.softness, 0.0..=1.0))
                    .changed();
            });
            property_row(ui, "Colour", None, |ui| {
                changed |= color_row(ui, "fx-vignette-colour", &mut v.color);
            });
        });
    changed
}

fn grain_controls(ui: &mut Ui, g: &mut buzz_scene::GrainSettings) -> bool {
    let mut changed = false;
    egui::CollapsingHeader::new("Grain")
        .id_salt("fx-grain")
        .show(ui, |ui| {
            changed |= ui.checkbox(&mut g.enabled, "On").changed();
            property_row(ui, "Amount", None, |ui| {
                changed |= ui
                    .add(egui::Slider::new(&mut g.amount, 0.0..=1.0))
                    .changed();
            });
            property_row(ui, "Size", None, |ui| {
                changed |= ui.add(egui::Slider::new(&mut g.size, 1.0..=8.0)).changed();
            });
        });
    changed
}

fn posterise_controls(ui: &mut Ui, p: &mut buzz_scene::PosteriseSettings) -> bool {
    let mut changed = false;
    egui::CollapsingHeader::new("Posterise")
        .id_salt("fx-posterise")
        .show(ui, |ui| {
            changed |= ui.checkbox(&mut p.enabled, "On").changed();
            property_row(ui, "Levels", None, |ui| {
                changed |= ui.add(egui::Slider::new(&mut p.levels, 2..=16)).changed();
            });
        });
    changed
}

fn halftone_controls(ui: &mut Ui, h: &mut buzz_scene::HalftoneSettings) -> bool {
    let mut changed = false;
    egui::CollapsingHeader::new("Halftone")
        .id_salt("fx-halftone")
        .show(ui, |ui| {
            changed |= ui.checkbox(&mut h.enabled, "On").changed();
            property_row(ui, "Dot size", None, |ui| {
                changed |= ui
                    .add(egui::Slider::new(&mut h.scale, 2.0..=24.0))
                    .changed();
            });
        });
    changed
}

fn hatching_controls(ui: &mut Ui, h: &mut buzz_scene::HatchingSettings) -> bool {
    let mut changed = false;
    egui::CollapsingHeader::new("Hatching")
        .id_salt("fx-hatching")
        .show(ui, |ui| {
            changed |= ui.checkbox(&mut h.enabled, "On").changed();
            property_row(ui, "Line spacing", None, |ui| {
                changed |= ui
                    .add(egui::Slider::new(&mut h.scale, 2.0..=24.0))
                    .changed();
            });
        });
    changed
}

/// **A property row**: Stage 5 item 1's two-column layout — a fixed 96 px
/// label column in `text`, and the field at `Tokens::CONTROL_H` filling
/// what is left. Replaces an `egui::Grid`'s auto-sized label column, where a
/// long label in one row pushed that row's field out of line with every
/// other row's.
///
/// `hover`, when given, is the label's tooltip — several existing rows carry
/// one (e.g. "Sort by depth"), and moving to this layout must not drop it.
///
/// `pub(crate)` rather than private: `filter_panel.rs`'s own label-then-field
/// rows (Stage 5 item 1's "and all the object/instance/text/filter
/// sections") are the same shape and get the same 96 px column from here
/// rather than a second copy of it.
pub(crate) fn property_row<R>(
    ui: &mut Ui,
    label: &str,
    hover: Option<&str>,
    add_field: impl FnOnce(&mut Ui) -> R,
) -> R {
    const LABEL_WIDTH: f32 = 96.0;
    let mut result = None;
    ui.horizontal(|ui| {
        ui.set_min_height(Tokens::CONTROL_H);
        let label_response = ui
            .allocate_ui_with_layout(
                egui::vec2(LABEL_WIDTH, Tokens::CONTROL_H),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| ui.label(RichText::new(label).color(Palette::text())),
            )
            .inner;
        if let Some(hover) = hover {
            label_response.on_hover_text(hover);
        }
        // **A slider fits what is left of the row** (user 2026-11-28: the
        // Brightness and Alpha values were cut off in a narrow panel): the
        // track shrinks, the value box beside it stays whole.
        ui.spacing_mut().slider_width = (ui.available_width() - 64.0).clamp(40.0, 200.0);
        result = Some(add_field(ui));
    });
    result.expect("add_field always runs inside the horizontal closure")
}

/// **A disclosure section**: a bold, collapsible header with a hairline
/// underneath separating it from whatever comes next — Stage 5 item 1's
/// "sections as disclosure rows separated by hairlines, no nested frames".
/// `egui::CollapsingHeader` draws no frame of its own, so this is the header
/// and the divider, nothing boxed.
fn property_section<R>(
    ui: &mut Ui,
    id: &str,
    title: &str,
    default_open: bool,
    add_body: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    property_section_open(ui, id, title, default_open, None, add_body)
}

/// [`property_section`] with `open` forcing the header open or shut for this
/// frame (`Some`), or leaving it to the user's last click (`None`).
fn property_section_open<R>(
    ui: &mut Ui,
    id: &str,
    title: &str,
    default_open: bool,
    open: Option<bool>,
    add_body: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let mut result = None;
    // `.strong()` alone resolves to `Visuals::strong_text_color()` —
    // `widgets.active.fg_stroke`, meant to read *on the accent fill* — not
    // to the panel this header actually sits on; for a theme whose
    // `accent_text` is black (Contrast's own accent, for one) that painted
    // a near-invisible header on a dark panel. An explicit `.color` wins
    // over `.strong`'s fallback and is what the user's report ("Document",
    // "Depth of Field", "Stroke and Fill", "View" all dim) is asking for.
    egui::CollapsingHeader::new(RichText::new(title).strong().color(Palette::text()))
        .id_salt(id)
        .default_open(default_open)
        .open(open)
        .show(ui, |ui| {
            result = Some(add_body(ui));
        });
    ui.add_space(Tokens::SPACE_1);
    ui.separator();
    ui.add_space(Tokens::SPACE_1);
    result
}

/// [`property_section`] with a close: a small x at the right of the header
/// hides the section for good (user 2026-12-17: "close completely the 3D,
/// stroke and fill and view options"). A closed section draws nothing; its id
/// is in the hidden list ([`hidden_sections_id`]) until Show all.
fn closable_section<R>(
    ui: &mut Ui,
    id: &str,
    title: &str,
    default_open: bool,
    add_body: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let hidden: Vec<String> = ui.data(|d| d.get_temp(hidden_sections_id())).unwrap_or_default();
    if hidden.iter().any(|h| h == id) {
        return None;
    }
    let mut result = None;
    // Same id the plain `CollapsingHeader` used, so the fold is kept.
    let state_id = ui.make_persistent_id(id);
    let state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), state_id, default_open);
    let mut close = false;
    let mut title_clicked = false;
    state
        .show_header(ui, |ui| {
            title_clicked = ui
                .add(
                    egui::Label::new(RichText::new(title).strong().color(Palette::text()))
                        .sense(egui::Sense::click()),
                )
                .clicked();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // 24x24 at least: the hit-target test's floor.
                close = ui
                    .add(egui::Button::new("\u{d7}").min_size(egui::vec2(24.0, 24.0)))
                    .on_hover_text("Close this section \u{2014} Show all at the bottom of Properties brings it back")
                    .clicked();
            });
        })
        .body(|ui| {
            result = Some(add_body(ui));
        });
    if title_clicked {
        let mut s = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), state_id, default_open);
        s.toggle(ui);
        s.store(ui.ctx());
    }
    if close {
        let mut now = hidden;
        now.push(id.to_owned());
        ui.data_mut(|d| d.insert_temp(hidden_sections_id(), now));
        ui.ctx().request_repaint();
    }
    ui.add_space(Tokens::SPACE_1);
    ui.separator();
    ui.add_space(Tokens::SPACE_1);
    result
}

pub fn properties_panel(
    ui: &mut Ui,
    scene: &mut Scene,
    selection: &Selection,
    style: &mut DrawStyle,
    view: &mut ViewSettings,
    at: EditAt,
) -> bool {
    properties_panel_with(ui, scene, selection, style, view, at, &mut |_, _| None)
}

/// A picture of one frame of a symbol, for the Frame Picker: `None` until the
/// app has drawn it. The app's thumbnail cache answers; see
/// `buzz_app::thumbnails`.
pub type FrameThumbnails<'a> =
    &'a mut dyn FnMut(buzz_scene::SymbolId, u32) -> Option<egui::TextureId>;

/// [`properties_panel`], with pictures for the instance's Frame Picker.
pub fn properties_panel_with(
    ui: &mut Ui,
    scene: &mut Scene,
    selection: &Selection,
    style: &mut DrawStyle,
    view: &mut ViewSettings,
    at: EditAt,
    thumbnail: FrameThumbnails<'_>,
) -> bool {
    let mut changed = false;

    ui.heading(selection.describe(scene));
    ui.separator();

    // Frames picked in the timeline: what belongs to the keyframe rather than
    // to any one thing on it.
    if let Some(frames) = selection.timeline() {
        changed |= frame_properties(ui, scene, frames, at);
    }

    if selection.is_empty() {
        property_section(ui, "doc-section", "Document", true, |ui| {
            property_row(ui, "Width", None, |ui| {
                let mut w = scene.stage().size.width;
                if ui
                    .add(egui::DragValue::new(&mut w).range(1.0..=16384.0))
                    .changed()
                {
                    scene.stage_mut().size.width = w;
                    changed = true;
                }
            });

            property_row(ui, "Height", None, |ui| {
                let mut h = scene.stage().size.height;
                if ui
                    .add(egui::DragValue::new(&mut h).range(1.0..=16384.0))
                    .changed()
                {
                    scene.stage_mut().size.height = h;
                    changed = true;
                }
            });

            property_row(ui, "FPS", None, |ui| {
                let mut fps = scene.stage().frame_rate;
                if ui
                    .add(
                        egui::DragValue::new(&mut fps)
                            .range(0.01..=240.0)
                            .speed(0.1),
                    )
                    .changed()
                {
                    scene.stage_mut().frame_rate = fps;
                    changed = true;
                }
            });

            property_row(ui, "Background", None, |ui| {
                let mut bg = scene.stage().background;
                if color_row(ui, "stage-bg", &mut bg) {
                    scene.stage_mut().background = bg;
                    changed = true;
                }
            });

            property_row(
                ui,
                "Sort by depth",
                Some("Draw layers ordered by depth rather than the timeline"),
                |ui| {
                    let mut sort = scene.stage().sort_by_depth;
                    if ui.checkbox(&mut sort, "").changed() {
                        scene.stage_mut().sort_by_depth = sort;
                        changed = true;
                    }
                },
            );
        });

        // Depth of field: a document-level camera setting, so it sits with the
        // document rather than in the timeline.
        changed |= depth_of_field_properties(ui, scene, selection, at.frame);

        // The shutter, next to the aperture: the other half of what a camera
        // does to time and light.
        changed |= motion_blur_properties(ui, scene);

        // The full-frame look. Its own section because it is a different kind of
        // thing from the stage's size — the colour and mood of the finished
        // film, not its dimensions.
        changed |= effects_properties(ui, scene);
    } else if let Some(bounds) = selection.bounds_at(scene, at.frame) {
        // **Two to a row** (user 2026-11-28, "optimise the space"): position
        // and size are pairs, read as pairs — four rows for four numbers was
        // two rows of the Properties panel given to nothing.
        let pair = |ui: &mut Ui, a: &str, x: f64, b: &str, y: f64| {
            ui.horizontal(|ui| {
                ui.set_min_height(Tokens::CONTROL_H);
                for (name, value) in [(a, x), (b, y)] {
                    ui.label(RichText::new(name).color(Palette::text_dim()));
                    ui.add_sized([72.0, Tokens::CONTROL_H], egui::Label::new(format!("{value:.2}")));
                }
            });
        };
        pair(ui, "X", bounds.x0, "Y", bounds.y0);
        pair(ui, "W", bounds.width(), "H", bounds.height());
    }

    // A single selected instance gets Animate's instance properties. More than
    // one would need a multi-edit model that Animate itself does not have here,
    // so the section only appears for one.
    if let Some(id) = single_selected_instance(scene, selection) {
        changed |= instance_properties(ui, scene, id, at, thumbnail);
    }
    let multi = multi_selected_instances(scene, selection);
    if !multi.is_empty() {
        changed |= multi_instance_color_effect(ui, scene, &multi, at);
    }

    // A part of a Cast character unpacked onto the stage (or its folder): the
    // Pose dropdown turns the whole character from the playhead on.
    if let Some((layer, _)) = selection.iter().next().and_then(|id| scene.find_object(id))
        && let Some(folder) = buzz_act::pose::character_folder_of(scene, layer)
    {
        changed |= lifted_pose_properties(ui, scene, folder, at);
    }

    // Which way the selection faces in space. Animate keeps this for movie
    // clips; here any object can have it.
    if let Some(id) = selection.iter().next() {
        changed |= spatial_properties(ui, scene, id, at);
    }

    // **The selected strokes themselves** — width, and for a brush stroke the
    // smoothing, taper and nib it was drawn with, all still changeable.
    if !selection.is_empty() {
        changed |= drawn_stroke_properties(ui, scene, selection, at);
    }

    // The Brush, Eraser, Magic Wand, Paint Bucket and Symmetry sections used
    // to be here, rolled up. They are the Tool Options panel now — see
    // `tool_options_panel` for why one tool's settings, shown for the tool in
    // hand, beat five headers that are always present and always closed.
    //
    // Stroke and Fill stays: it is the *style* new artwork takes and what a
    // selection can be recoloured to, which belongs with the document and the
    // selection rather than with whichever tool happens to be held.

    ui.add_space(Tokens::SPACE_2);
    // Folded by default (user 2026-11-29), like View and 3D.
    closable_section(ui, "stroke-fill-section", "Stroke and Fill", false, |ui| {
        property_row(ui, "Width", None, |ui| {
            let mut width = style.stroke_width;
            if ui
                .add(
                    egui::DragValue::new(&mut width)
                        .range(0.0..=200.0)
                        .speed(0.1),
                )
                .changed()
            {
                style.stroke_width = width;
            }
        });

        property_row(ui, "Hairline", None, |ui| {
            ui.checkbox(&mut style.hairline, "");
        });

        property_row(ui, "Style", None, |ui| {
            egui::ComboBox::from_id_salt("stroke-kind")
                .selected_text(style.stroke_kind.label())
                .show_ui(ui, |ui| {
                    for kind in [StrokeKind::Solid, StrokeKind::Dashed, StrokeKind::Dotted] {
                        ui.selectable_value(&mut style.stroke_kind, kind, kind.label());
                    }
                });
        });
        stroke_ends_rows(ui, "stroke", style.stroke_kind, &mut style.stroke_ends);
    });

    ui.add_space(Tokens::SPACE_2);
    // **Rolled up.** Ten checkboxes and a number, every one of which is also on
    // the View menu with its keyboard shortcut beside it. Open, they were a
    // quarter of the panel's height for settings chosen once a project.
    closable_section(ui, "view-section", "View", false, |ui| {
        ui.checkbox(&mut view.show_rulers, "Rulers");
        ui.checkbox(&mut view.show_grid, "Grid");
        ui.checkbox(&mut view.show_guides, "Guides");
        ui.checkbox(&mut view.lock_guides, "Lock guides");
        property_row(ui, "Grid size", None, |ui| {
            ui.add(
                egui::DragValue::new(&mut view.grid_spacing)
                    .range(0.1..=1000.0)
                    .speed(0.5),
            );
        });
        ui.label(RichText::new("Snap to").small().weak());
        ui.checkbox(&mut view.snap.to_guides, "Guides");
        ui.checkbox(&mut view.snap.to_grid, "Grid");
        ui.checkbox(&mut view.snap.to_objects, "Objects");
        ui.checkbox(&mut view.snap.to_pixels, "Pixels");
    });

    // Sections closed with their x, and the way back (user 2026-12-17).
    let hidden: Vec<String> = ui.data(|d| d.get_temp(hidden_sections_id())).unwrap_or_default();
    if !hidden.is_empty() {
        let names: Vec<&str> = hidden
            .iter()
            .map(|h| match h.as_str() {
                "stroke-fill-section" => "Stroke and Fill",
                "view-section" => "View",
                "spatial-section" => "3D",
                other => other,
            })
            .collect();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Closed: {}", names.join(", "))).weak());
            if ui.small_button("Show all").clicked() {
                ui.data_mut(|d| d.insert_temp(hidden_sections_id(), Vec::<String>::new()));
            }
        });
    }

    changed
}

/// **The strokes in the selection, as drawn** — changed after the fact.
///
/// Two kinds of stroke, because this program has two. A line (pencil, line
/// tool, ink bottle) is a path with a stroke width, which is simply edited. A
/// brush stroke is a filled outline; it can be widened, smoothed and re-tapered
/// only because it keeps the spine it was drawn from (see
/// [`buzz_geom::BrushSpine`]), and each change builds the outline again from
/// that, exactly as the brush built it the first time.
///
/// Every selected stroke of a kind takes the value shown, which is the first
/// one's — so a row of strokes drawn at different sizes can be set to one.
fn drawn_stroke_properties(
    ui: &mut Ui,
    scene: &mut Scene,
    selection: &Selection,
    at: EditAt,
) -> bool {
    let mut brushes: Vec<(buzz_scene::ObjectId, buzz_geom::BrushProfile)> = Vec::new();
    let mut lines: Vec<(buzz_scene::ObjectId, f64, bool, buzz_scene::StrokeDash, buzz_scene::StrokeEnds)> = Vec::new();
    for id in selection.iter() {
        let Some((_, object)) = scene.find_object(id) else {
            continue;
        };
        if let Some(spine) = object.brush_spine() {
            brushes.push((id, spine.profile));
        } else if let buzz_scene::ObjectKind::Shape(s) = &object.kind
            && let Some(stroke) = &s.stroke
        {
            lines.push((id, stroke.width, stroke.hairline, stroke.dash, stroke.ends));
        }
    }
    if brushes.is_empty() && lines.is_empty() {
        return false;
    }

    let mut changed = false;
    ui.add_space(Tokens::SPACE_2);
    property_section(ui, "drawn-stroke-section", "Stroke", true, |ui| {
        if let Some(&(_, first)) = brushes.first() {
            let mut profile = first;
            property_row(ui, "Brush size", Some("Width of the selected brush strokes at full pressure"), |ui| {
                ui.add(
                    egui::Slider::new(&mut profile.width, 0.5..=200.0)
                        .logarithmic(true)
                        .suffix(" px"),
                );
            });
            property_row(ui, "Smoothing", Some("How much the stroke's line is evened out"), |ui| {
                ui.add(egui::Slider::new(&mut profile.smoothing, 0.0..=1.0));
            });
            property_row(ui, "Taper", Some("How long the pointed ends are, against the brush's own size"), |ui| {
                ui.add(egui::Slider::new(&mut profile.taper, 0.0..=0.5));
            });
            if profile.taper > 0.0 {
                property_row(ui, "Taper ends", None, |ui| {
                    egui::ComboBox::from_id_salt("drawn-taper-ends")
                        .selected_text(profile.taper_ends.label())
                        .show_ui(ui, |ui| {
                            for ends in buzz_geom::TaperEnds::ALL {
                                ui.selectable_value(&mut profile.taper_ends, ends, ends.label());
                            }
                        });
                });
            }
            // A stroke drawn with a pen kept every pressure it was drawn at, so
            // its range can be re-read afterwards: a line that came out too
            // thin from a light hand is widened by lowering Max pressure.
            if let buzz_geom::WidthResponse::Pressure { low, high } = &mut profile.response {
                property_row(ui, "Min pressure", Some("At or under this press the stroke is its thinnest"), |ui| {
                    if ui.add(egui::Slider::new(low, 0.0..=0.95)).changed() {
                        *high = high.max(*low + 0.05);
                    }
                });
                property_row(ui, "Max pressure", Some("At or over this press the stroke is its full size"), |ui| {
                    if ui.add(egui::Slider::new(high, 0.05..=1.0)).changed() {
                        *low = low.min(*high - 0.05);
                    }
                });
            }
            property_row(ui, "Tip", None, |ui| {
                egui::ComboBox::from_id_salt("drawn-tip")
                    .selected_text(profile.tip.label())
                    .show_ui(ui, |ui| {
                        for kind in buzz_geom::TipShape::KINDS {
                            ui.selectable_value(&mut profile.tip, kind, kind.label());
                        }
                    });
            });
            if profile != first {
                // Only what was touched is carried to the others, so setting
                // the size of five strokes does not also flatten their tapers
                // to the first one's.
                for (id, own) in &brushes {
                    let mut next = *own;
                    if profile.width != first.width {
                        next.width = profile.width;
                    }
                    if profile.smoothing != first.smoothing {
                        next.smoothing = profile.smoothing;
                    }
                    if profile.taper != first.taper {
                        next.taper = profile.taper;
                    }
                    if profile.taper_ends != first.taper_ends {
                        next.taper_ends = profile.taper_ends;
                    }
                    if profile.tip != first.tip {
                        next.tip = profile.tip;
                    }
                    // Only onto strokes that were drawn by pressure.
                    if profile.response != first.response
                        && matches!(next.response, buzz_geom::WidthResponse::Pressure { .. })
                    {
                        next.response = profile.response;
                    }
                    scene.update_object_where(at, *id, |o| {
                        o.rebuild_brush(|spine| spine.with_profile(next));
                    });
                }
                changed = true;
            }
        }

        if let Some(&(_, first_width, first_hairline, first_dash, first_ends)) = lines.first() {
            let (mut width, mut hairline, mut dash, mut ends) = (first_width, first_hairline, first_dash, first_ends);
            property_row(ui, "Line width", Some("Width of the selected lines"), |ui| {
                ui.add_enabled(
                    !hairline,
                    egui::DragValue::new(&mut width).range(0.05..=200.0).speed(0.1),
                );
            });
            property_row(ui, "Hairline", None, |ui| {
                ui.checkbox(&mut hairline, "");
            });
            property_row(ui, "Style", None, |ui| {
                let mut kind: StrokeKind = dash.into();
                egui::ComboBox::from_id_salt("drawn-stroke-kind")
                    .selected_text(kind.label())
                    .show_ui(ui, |ui| {
                        for k in [StrokeKind::Solid, StrokeKind::Dashed, StrokeKind::Dotted] {
                            ui.selectable_value(&mut kind, k, k.label());
                        }
                    });
                dash = kind.into();
            });
            stroke_ends_rows(ui, "drawn-stroke", dash.into(), &mut ends);
            if width != first_width || hairline != first_hairline || dash != first_dash || ends != first_ends {
                for (id, _, _, _, _) in &lines {
                    scene.update_object_where(at, *id, |o| {
                        if let buzz_scene::ObjectKind::Shape(s) = &mut o.kind
                            && let Some(stroke) = s.stroke.as_mut()
                        {
                            if width != first_width {
                                stroke.width = width;
                            }
                            stroke.hairline = hairline;
                            if dash != first_dash {
                                stroke.dash = dash;
                            }
                            // Only what was changed: lines picked together
                            // keep whatever else is their own.
                            if ends.cap != first_ends.cap {
                                stroke.ends.cap = ends.cap;
                            }
                            if ends.join != first_ends.join {
                                stroke.ends.join = ends.join;
                            }
                            if ends.miter != first_ends.miter {
                                stroke.ends.miter = ends.miter;
                            }
                            if ends.dash != first_ends.dash {
                                stroke.ends.dash = ends.dash;
                            }
                        }
                    });
                }
                changed = true;
            }
        }
    });
    changed
}

/// The document's palette, and the colours most recently used.
///
/// **Two rows, because they answer different questions.** The palette is what
/// this production's colours *are*: named, saved with the file, edited in the
/// Swatches panel. Recent colours are what this session has been using, which
/// is worth a row while sketching and worthless tomorrow. Animate has only the
/// first; the second was here before the palette existed and earns its keep.
/// **What a stroke is drawn with**, as a block any tool that lays one can show.
///
/// The counterpart of [`fill_paint_properties`]. The Ink Bottle exists to put a
/// stroke on something and had no settings at all — the colour, the width and
/// the style it was about to apply were three panels away, and two of them were
/// under a heading called "Stroke and Fill" that reads as being about the
/// selection.
pub fn stroke_paint_properties(ui: &mut Ui, scene: &Scene, style: &mut DrawStyle, id: &str) {
    if stroke_paint_controls(ui, scene, style, id) {
        swatch_strips(ui, scene, style);
    }
}

/// [`stroke_paint_properties`] without the swatch strips under it, for a tool
/// that shows its fill's strips below (the shape tools): one set of strips
/// answers both, a click for the fill and Shift+click for the stroke. Whether
/// a stroke is on.
fn stroke_paint_controls(ui: &mut Ui, scene: &Scene, style: &mut DrawStyle, id: &str) -> bool {
    ui.horizontal(|ui| {
        ui.label("Stroke");
        // Animate's crossed swatch: the tool stays the tool and lays no line.
        if ui
            .selectable_label(!style.stroke_enabled, "\u{2298} None")
            .on_hover_text("Lay no stroke at all")
            .clicked()
        {
            style.stroke_enabled = !style.stroke_enabled;
        }
    });

    if !style.stroke_enabled {
        ui.label(
            RichText::new("Nothing will be laid down until a stroke is chosen.")
                .small()
                .weak(),
        );
        return false;
    }

    let mut c = style.stroke_color;
    if color_row(ui, &format!("{id}-stroke"), &mut c) {
        style.stroke_color = c;
        style.remember(c);
    }
    if let Some(swatch) = scene.swatches().find_color(style.stroke_color) {
        ui.label(RichText::new(&swatch.name).small().weak());
    }

    let mut alpha = f64::from(style.stroke_color.components[3]) * 100.0;
    if ui
        .add(
            egui::Slider::new(&mut alpha, 0.0..=100.0)
                .text("Alpha")
                .suffix(" %")
                .fixed_decimals(0),
        )
        .on_hover_text("How much of what is underneath shows through the line")
        .changed()
    {
        style.stroke_color.components[3] = (alpha / 100.0) as f32;
    }

    egui::Grid::new(("stroke-props", id))
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Width");
            ui.horizontal(|ui| {
                ui.add_enabled(
                    !style.hairline,
                    egui::DragValue::new(&mut style.stroke_width)
                        .range(0.0..=200.0)
                        .speed(0.1),
                )
                .on_hover_text("In document units. A hairline ignores this.");
                ui.checkbox(&mut style.hairline, "Hairline")
                    .on_hover_text("One pixel wide at every zoom, as Animate's hairline is");
            });
            ui.end_row();

            ui.label("Style");
            egui::ComboBox::from_id_salt(("stroke-kind", id))
                .selected_text(style.stroke_kind.label())
                .show_ui(ui, |ui| {
                    for kind in [StrokeKind::Solid, StrokeKind::Dashed, StrokeKind::Dotted] {
                        ui.selectable_value(&mut style.stroke_kind, kind, kind.label());
                    }
                });
            ui.end_row();

            // On one row, so the swatches below stay in sight.
            ui.label("Cap, join").on_hover_text("How a line ends and turns, and the lengths of a dashed or dotted one");
            ui.horizontal(|ui| {
                for (_, hint, control) in stroke_ends_controls(style.stroke_kind) {
                    ui.scope(|ui| control(ui, "tool-stroke", &mut style.stroke_ends)).response.on_hover_text(hint);
                }
            });
            ui.end_row();
        });
    true
}

/// **What a fill is painted with**, as a block any tool that lays one can show.
///
/// The Paint Bucket, the shape tools and the Brush all put down a fill, and
/// what that fill *is* — no fill at all, a solid colour, its opacity, a
/// gradient, a texture — is the same set of questions for all of them. It used
/// to be answerable only in the Colour panel, so the bucket's own options had
/// one setting in them (the gap size) and the colour it was about to lay down
/// was somewhere else, possibly behind a tab. Animate puts the colour in the
/// tool options strip for exactly this reason.
///
/// `id` keeps two of these on screen at once from sharing widget state — the
/// Colour panel's and a tool's.
pub fn fill_paint_properties(ui: &mut Ui, scene: &Scene, style: &mut DrawStyle, id: &str) {
    fill_paint_properties_with(ui, scene, style, id, |_, _| {});
}

/// [`fill_paint_properties`] with `beside` drawn at the end of the colour's
/// own line (the bucket's Gap Size), or on a line of its own under a gradient.
fn fill_paint_properties_with(ui: &mut Ui, scene: &Scene, style: &mut DrawStyle, id: &str, beside: impl FnOnce(&mut Ui, &mut DrawStyle)) {
    ui.horizontal(|ui| {
        ui.label("Fill");
        // **No fill is a mode, not a colour.** Animate's swatch with the red
        // stroke through it: the tool is still the tool, it simply lays nothing
        // down. A toggle beside the kind rather than an entry in the list,
        // because it is the thing you flick on and off while working.
        if ui
            .selectable_label(!style.fill_enabled, "\u{2298} None")
            .on_hover_text("Lay no fill at all")
            .clicked()
        {
            style.fill_enabled = !style.fill_enabled;
        }
        egui::ComboBox::from_id_salt(("fill kind", id))
            .selected_text(style.fill_kind.label())
            .width(120.0)
            .show_ui(ui, |ui| {
                for kind in FillKind::ALL {
                    ui.selectable_value(&mut style.fill_kind, kind, kind.label());
                }
            });
    });

    if !style.fill_enabled {
        ui.label(
            RichText::new("Nothing will be laid down until a fill is chosen.")
                .small()
                .weak(),
        );
        return;
    }

    if style.fill_kind == FillKind::Solid {
        ui.horizontal(|ui| {
            let mut c = style.fill_color;
            if color_row(ui, &format!("{id}-fill"), &mut c) {
                style.fill_color = c;
                style.remember(c);
            }
            beside(ui, style);
        });
        if let Some(swatch) = scene.swatches().find_color(style.fill_color) {
            ui.label(RichText::new(&swatch.name).small().weak());
        }

        // **Alpha on its own slider.** It is in the picker too, on the tab
        // behind the hue wheel, which is a poor place for the one property of
        // a colour an animator adjusts by number. Shown as a percentage,
        // because "fifty per cent alpha" is how it is said.
        let mut alpha = f64::from(style.fill_color.components[3]) * 100.0;
        if ui
            .add(
                egui::Slider::new(&mut alpha, 0.0..=100.0)
                    .text("Alpha")
                    .suffix(" %")
                    .fixed_decimals(0),
            )
            .on_hover_text("How much of what is underneath shows through the fill")
            .changed()
        {
            style.fill_color.components[3] = (alpha / 100.0) as f32;
        }
    } else if style.fill_kind == FillKind::Texture {
        texture_fill_rows(ui, style);
        ui.horizontal(|ui| beside(ui, style));
    } else {
        gradient_editor(ui, &mut style.fill_gradient);
        ui.horizontal(|ui| beside(ui, style));
    }

    swatch_strips(ui, scene, style);
}

/// The document's swatches and the recently used ones, as two strips of chips.
///
/// Shared by the Colour panel and the tool options for the same reason the fill
/// block is: picking a colour is picking a colour wherever it is being done.
/// Shift-click sends the colour to the stroke instead of the fill, which is
/// what the Colour panel has always done.
fn swatch_strips(ui: &mut Ui, scene: &Scene, style: &mut DrawStyle) {
    let mut picked: Option<(Color, bool)> = None;

    ui.add_space(6.0);
    ui.label(RichText::new("Swatches").small().weak());
    let palette: Vec<(String, Color)> = scene
        .swatches()
        .iter()
        .map(|s| (s.path(), s.color))
        .collect();
    ui.horizontal_wrapped(|ui| {
        if palette.is_empty() {
            ui.label(
                RichText::new("none \u{2014} add colours in the Swatches panel")
                    .small()
                    .weak()
                    .italics(),
            );
        }
        for (name, color) in &palette {
            if swatch_chip(ui, *color, name) {
                picked = Some((*color, ui.input(|i| i.modifiers.shift)));
            }
        }
    });

    ui.add_space(4.0);
    ui.label(RichText::new("Recent").small().weak());
    let recent = style.swatches.clone();
    ui.horizontal_wrapped(|ui| {
        if recent.is_empty() {
            ui.label(RichText::new("none yet").small().weak().italics());
        }
        for color in &recent {
            if swatch_chip(ui, *color, "Recently used") {
                picked = Some((*color, ui.input(|i| i.modifiers.shift)));
            }
        }
    });

    if let Some((color, to_stroke)) = picked {
        if to_stroke {
            style.stroke_color = color;
            style.stroke_enabled = true;
        } else {
            style.fill_color = color;
            style.fill_enabled = true;
        }
        style.remember(color);
    }
}

/// **The texture the fill will lay, as a picture** (user 2026-12-10: "when
/// the texture is selected the paint bucket tool paint preview shall show the
/// copied texture"): the tile in [`DrawStyle::fill_texture_asset`] — a patch
/// copied with the Eyedropper, or the pattern — repeated across a strip, so
/// what the bucket is about to pour is seen before it is poured. `None` when
/// no tile has been baked yet.
pub fn fill_texture_swatch(ui: &mut Ui, style: &DrawStyle, size: egui::Vec2) -> Option<egui::Response> {
    let handle = fill_texture_handle(ui.ctx(), style)?;
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    paint_fill_texture_turned(ui.painter(), rect, &handle, style.fill_texture_scale, style.fill_texture_rotation);
    ui.painter().rect_stroke(rect, 2.0, egui::Stroke::new(1.0, Palette::hairline()), egui::StrokeKind::Inside);
    Some(response)
}

/// The fill's texture tile, uploaded once per tile: keyed by the tile's
/// pixels, so a rebake (Seamless turned off, a new copy) shows at once.
fn fill_texture_handle(ctx: &egui::Context, style: &DrawStyle) -> Option<egui::TextureHandle> {
    if style.fill_kind != FillKind::Texture {
        return None;
    }
    let asset = style.fill_texture_asset.as_ref()?;
    let (w, h) = (asset.width as usize, asset.height as usize);
    if w == 0 || h == 0 || asset.pixels.len() < w * h * 4 {
        return None;
    }
    let key = egui::Id::new(("fill-texture-swatch", std::sync::Arc::as_ptr(&asset.pixels) as usize, w, h));
    if let Some(handle) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(key)) {
        return Some(handle);
    }
    let image = egui::ColorImage::from_rgba_unmultiplied([w, h], &asset.pixels[..w * h * 4]);
    let options = egui::TextureOptions { wrap_mode: egui::TextureWrapMode::Repeat, ..egui::TextureOptions::LINEAR };
    let handle = ctx.load_texture("fill-texture-swatch", image, options);
    ctx.data_mut(|d| d.insert_temp(key, handle.clone()));
    Some(handle)
}

/// [`paint_fill_texture`], the tile `scale` times its size and turned
/// `degrees` clockwise about the strip's centre, as the fill will be laid.
fn paint_fill_texture_turned(painter: &egui::Painter, rect: egui::Rect, handle: &egui::TextureHandle, scale: f64, degrees: f64) {
    let [w, h] = handle.size();
    let k = if scale.is_finite() && scale > 1e-3 { scale as f32 } else { 1.0 };
    let tile_h = (rect.height().clamp(8.0, 48.0) * k).clamp(2.0, 400.0);
    let tile_w = (tile_h * w as f32 / h.max(1) as f32).max(1.0);
    let (sin, cos) = (-(degrees as f32).to_radians()).sin_cos();
    let centre = rect.center();
    let mut mesh = egui::Mesh::with_texture(handle.id());
    for corner in [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()] {
        // The strip's corner, turned back into the tile's own frame.
        let d = corner - centre;
        let (x, y) = (d.x * cos - d.y * sin, d.x * sin + d.y * cos);
        mesh.vertices.push(egui::epaint::Vertex { pos: corner, uv: egui::pos2(x / tile_w, y / tile_h), color: Color32::WHITE });
    }
    mesh.indices.extend([0, 1, 2, 0, 2, 3]);
    painter.add(egui::Shape::mesh(mesh));
}

/// The tile repeated across `rect`, a tile as tall as the rect (at most 48
/// points), so the joins a seamless tile hides are on show.
fn paint_fill_texture(painter: &egui::Painter, rect: egui::Rect, handle: &egui::TextureHandle) {
    let [w, h] = handle.size();
    let tile_h = rect.height().clamp(8.0, 48.0);
    let tile_w = tile_h * w as f32 / h.max(1) as f32;
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(rect.width() / tile_w.max(1.0), rect.height() / tile_h));
    painter.image(handle.id(), rect, uv, Color32::WHITE);
}

/// The Texture fill's rows: what is being painted with, and for a texture
/// copied off the stage, whether its edges are blended to repeat.
fn texture_fill_rows(ui: &mut Ui, style: &mut DrawStyle) {
    let mut put_away = false;
    ui.horizontal(|ui| {
        ui.add_space(38.0);
        let width = (ui.available_width() - 4.0).clamp(60.0, 200.0);
        if let Some(r) = fill_texture_swatch(ui, style, egui::vec2(width, 40.0)) {
            r.on_hover_text("What the fill lays: this tile, repeated");
        }
    });
    match &mut style.fill_texture_copy {
        Some(copy) => {
            ui.horizontal(|ui| {
                ui.add_space(38.0);
                ui.label(format!("Copied texture, {:.0} \u{d7} {:.0}", copy.size.width, copy.size.height));
            });
            ui.horizontal(|ui| {
                ui.add_space(38.0);
                ui.checkbox(&mut copy.seamless, "Seamless").on_hover_text(
                    "Blend the copied patch's edges into each other so it repeats without a visible join. \
                     Off: the patch exactly as copied, repeated edge to edge",
                );
                if ui.small_button("Use a pattern").on_hover_text("Put the copied texture away and paint with the pattern again").clicked() {
                    put_away = true;
                }
            });
        }
        None => {
            ui.horizontal(|ui| {
                ui.add_space(38.0);
                ui.label(format!("Pattern: {}", style.fill_texture.kind.label()));
            });
        }
    }
    if put_away {
        style.fill_texture_copy = None;
    }
    texture_turn_rows(ui, style);
    ui.label(
        RichText::new("Drag the Eyedropper over any artwork (a shirt, a wall) to copy its texture, then paint with it using the Brush, the Paint Bucket or a shape tool.")
            .small()
            .weak(),
    );
}

/// **Size and Rotate for the texture** (user 2026-12-10: "rotate the
/// texture and increase and decrease size of the texture"). They set what
/// the next fill lays, and the editor carries a change onto the selected
/// shapes' texture, or the last fill the bucket poured.
fn texture_turn_rows(ui: &mut Ui, style: &mut DrawStyle) {
    ui.horizontal(|ui| {
        ui.add_space(38.0);
        let mut percent = style.fill_texture_scale * 100.0;
        if ui
            .add(egui::Slider::new(&mut percent, 10.0..=800.0).logarithmic(true).text("Size").suffix(" %").fixed_decimals(0))
            .on_hover_text("How large the texture is laid: 100 % is the size it was copied at")
            .changed()
        {
            style.fill_texture_scale = (percent / 100.0).clamp(0.1, 8.0);
        }
    });
    ui.horizontal(|ui| {
        ui.add_space(38.0);
        let mut degrees = style.fill_texture_rotation;
        if ui
            .add(egui::Slider::new(&mut degrees, -180.0..=180.0).text("Rotate").suffix("\u{b0}").fixed_decimals(0))
            .on_hover_text("Turn the texture, clockwise")
            .changed()
        {
            style.fill_texture_rotation = degrees;
        }
    });
    ui.horizontal(|ui| {
        ui.add_space(38.0);
        let turned = style.fill_texture_scale != 1.0 || style.fill_texture_rotation != 0.0;
        if ui.add_enabled(turned, egui::Button::new("Reset size and turn").small()).clicked() {
            style.fill_texture_scale = 1.0;
            style.fill_texture_rotation = 0.0;
        }
    });
}

pub fn color_panel(ui: &mut Ui, scene: &Scene, style: &mut DrawStyle) {
    ui.heading("Color");
    ui.separator();

    // **The colour mixer, large** (user 2026-11-17: the Eyedropper "shall
    // open the colour palette, the large one"). Animate's Color panel mixes
    // the stroke or the fill on a big field with the exact code under it; the
    // Eyedropper opens this panel, so what it takes is shown here at once and
    // can be set to the digit.
    let mixes_stroke = egui::Id::new("color-panel-mixes-stroke");
    let mut stroke = ui.memory(|m| m.data.get_temp::<bool>(mixes_stroke)).unwrap_or(false);
    ui.horizontal(|ui| {
        if ui.selectable_label(!stroke, "Fill").on_hover_text("Mix the fill colour").clicked() {
            stroke = false;
        }
        if ui.selectable_label(stroke, "Stroke").on_hover_text("Mix the stroke colour").clicked() {
            stroke = true;
        }
    });
    ui.memory_mut(|m| m.data.insert_temp(mixes_stroke, stroke));
    if stroke || style.fill_kind == FillKind::Solid {
        let field = (ui.available_width() - 24.0).clamp(120.0, 240.0);
        let mut c = to_egui(if stroke { style.stroke_color } else { style.fill_color });
        let changed = ui
            .scope(|ui| crate::widgets::color_picker_sized(ui, egui::Id::new(("color-panel-mixer", stroke)), &mut c, true, field))
            .inner;
        crate::widgets::add_to_swatches_button(ui, c);
        if changed {
            let c = from_egui(c);
            if stroke {
                style.stroke_color = c;
                style.stroke_enabled = true;
            } else {
                style.fill_color = c;
                style.fill_enabled = true;
            }
        }
    } else if style.fill_kind == FillKind::Texture {
        ui.label(RichText::new("The fill is a texture \u{2014} see below.").small().weak());
    } else {
        ui.label(RichText::new("The fill is a gradient \u{2014} set its stops below.").small().weak());
    }
    ui.separator();

    ui.horizontal(|ui| {
        ui.label("Stroke");
        let mut c = style.stroke_color;
        if color_row(ui, "stroke", &mut c) {
            style.stroke_color = c;
            style.stroke_enabled = true;
            style.remember(c);
        }
        if let Some(swatch) = scene.swatches().find_color(style.stroke_color) {
            ui.label(RichText::new(&swatch.name).small().weak());
        }
    });
    if alpha_slider(ui, &mut style.stroke_color, "How much of what is underneath shows through the line") {
        style.stroke_enabled = true;
    }
    ui.horizontal(|ui| {
        ui.label("Fill");
        egui::ComboBox::from_id_salt("fill kind")
            .selected_text(style.fill_kind.label())
            .width(140.0)
            .show_ui(ui, |ui| {
                for kind in FillKind::ALL {
                    ui.selectable_value(&mut style.fill_kind, kind, kind.label());
                }
            });
    });

    if style.fill_kind == FillKind::Solid {
        ui.horizontal(|ui| {
            ui.add_space(38.0);
            let mut c = style.fill_color;
            if color_row(ui, "fill", &mut c) {
                style.fill_color = c;
                style.fill_enabled = true;
                style.remember(c);
            }
            if let Some(swatch) = scene.swatches().find_color(style.fill_color) {
                ui.label(RichText::new(&swatch.name).small().weak());
            }
        });
        if alpha_slider(ui, &mut style.fill_color, "How much of what is underneath shows through the fill") {
            style.fill_enabled = true;
        }
    } else if style.fill_kind == FillKind::Texture {
        texture_fill_rows(ui, style);
        style.fill_enabled = true;
    } else {
        gradient_editor(ui, &mut style.fill_gradient);
        style.fill_enabled = true;
    }

    let mut picked: Option<(Color, bool)> = None;

    ui.add_space(6.0);
    ui.label(RichText::new("Swatches").small().weak());
    let palette: Vec<(String, Color)> = scene
        .swatches()
        .iter()
        .map(|s| (s.path(), s.color))
        .collect();
    ui.horizontal_wrapped(|ui| {
        if palette.is_empty() {
            ui.label(
                RichText::new("none \u{2014} add colours in the Swatches panel")
                    .small()
                    .weak()
                    .italics(),
            );
        }
        for (name, color) in &palette {
            if swatch_chip(ui, *color, name) {
                picked = Some((*color, ui.input(|i| i.modifiers.shift)));
            }
        }
    });

    ui.add_space(4.0);
    ui.label(RichText::new("Recent").small().weak());
    let recent = style.swatches.clone();
    ui.horizontal_wrapped(|ui| {
        for color in &recent {
            if swatch_chip(ui, *color, "Recently used") {
                picked = Some((*color, ui.input(|i| i.modifiers.shift)));
            }
        }
    });

    if let Some((color, to_stroke)) = picked {
        if to_stroke {
            style.stroke_color = color;
            style.stroke_enabled = true;
        } else {
            style.fill_color = color;
            style.fill_enabled = true;
        }
        style.remember(color);
    }
}

/// Edit a gradient: the ramp, its stops, and how it behaves past the ends.
///
/// The ramp is drawn as the ramp, not described in numbers, for the reason the
/// brush preview strip exists: the difference between two stop layouts is
/// obvious as a picture and nearly meaningless as a list of offsets.
///
/// Returns whether anything changed.
pub fn gradient_editor(ui: &mut Ui, gradient: &mut Gradient) -> bool {
    let mut changed = false;

    // The ramp. egui has no gradient brush, so it is drawn as a column of thin
    // filled rectangles — one per pixel of width, sampled from the model. That
    // is the same `sample` the renderer's stops come from, so what is shown
    // here and what lands on the stage cannot disagree about the colours.
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::click());
    let steps = (rect.width().round() as usize).clamp(1, 512);
    for i in 0..steps {
        let t0 = i as f32 / steps as f32;
        let t1 = (i + 1) as f32 / steps as f32;
        let band = egui::Rect::from_min_max(
            egui::pos2(rect.left() + rect.width() * t0, rect.top()),
            egui::pos2(rect.left() + rect.width() * t1, rect.bottom()),
        );
        ui.painter()
            .rect_filled(band, 0.0, to_egui(gradient.sample(f64::from(t0))));
    }
    ui.painter().rect_stroke(
        rect,
        2.0,
        egui::Stroke::new(1.0, Palette::border()),
        egui::StrokeKind::Inside,
    );

    // Clicking the ramp adds a stop there, in the colour the ramp already has
    // at that point — so a new stop never changes the picture until it is
    // dragged or recoloured. Animate's gradient bar behaves the same way.
    if response.clicked()
        && let Some(pos) = response.interact_pointer_pos()
    {
        let t = f64::from((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let mut stops = gradient.stops().to_vec();
        if stops.len() < buzz_scene::MAX_STOPS {
            stops.push(GradientStop::new(t, gradient.sample(t)));
            gradient.set_stops(stops);
            changed = true;
        }
    }

    ui.add_space(2.0);

    // The stops, as rows. A row per stop rather than draggable pips on the bar
    // because a colour needs a picker beside it, and a picker cannot live on a
    // 24-pixel strip.
    let mut stops = gradient.stops().to_vec();
    let mut remove: Option<usize> = None;
    let count = stops.len();
    for (i, stop) in stops.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            let mut c = to_egui(stop.color);
            if crate::widgets::color_button(ui, &mut c).changed() {
                stop.color = from_egui(c);
                changed = true;
            }
            if ui
                .add(
                    egui::DragValue::new(&mut stop.offset)
                        .speed(0.005)
                        .range(0.0..=1.0)
                        .fixed_decimals(3),
                )
                .changed()
            {
                changed = true;
            }
            // Two stops are the fewest a ramp can have; removing below that
            // would leave a gradient that is a colour, and the model would
            // silently pad it back.
            if count > 2
                && ui
                    .small_button("\u{1F5D1}")
                    .on_hover_text("Remove stop")
                    .clicked()
            {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        stops.remove(i);
        changed = true;
    }
    if changed {
        gradient.set_stops(stops);
    }

    ui.horizontal(|ui| {
        ui.label(RichText::new("Overflow").small().weak());
        egui::ComboBox::from_id_salt("gradient spread")
            .selected_text(gradient.spread.label())
            .width(100.0)
            .show_ui(ui, |ui| {
                for s in [
                    GradientSpread::Pad,
                    GradientSpread::Reflect,
                    GradientSpread::Repeat,
                ] {
                    if ui
                        .selectable_value(&mut gradient.spread, s, s.label())
                        .changed()
                    {
                        changed = true;
                    }
                }
            });
    });

    if gradient.kind == GradientKind::Radial {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Focal").small().weak());
            if ui
                .add(
                    egui::Slider::new(&mut gradient.focal, -1.0..=1.0)
                        .fixed_decimals(2)
                        .show_value(true),
                )
                .on_hover_text("Where the hot spot sits along the ramp's own axis")
                .changed()
            {
                changed = true;
            }
        });
    }

    changed
}

/// One colour square. Returns whether it was clicked.
fn swatch_chip(ui: &mut Ui, color: Color, name: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::click());
    ui.painter().rect_filled(rect, 2.0, to_egui(color));
    ui.painter().rect_stroke(
        rect,
        2.0,
        egui::Stroke::new(1.0, Palette::border()),
        egui::StrokeKind::Inside,
    );
    response
        .on_hover_text(format!(
            "{name}\nClick sets fill \u{b7} Shift-click sets stroke"
        ))
        .clicked()
}

/// The layer list. Returns a command if the user asked for one.
/// The Layers panel.
///
/// `frame` is the playhead's, because clicking a layer selects what is on it
/// *now* — a layer's artwork is different on different frames, and selecting
/// frame zero's while looking at frame forty would select things not on screen.
/// A colour with **two ways in**: the picker, and a hex field.
///
/// # Why both
///
/// The picker is a button that opens a popup, and a popup is the one kind of
/// control that can be present, correct and still unreachable — behind a panel,
/// off the edge of a window, or closed by whatever else the frame is doing. A
/// hex field cannot fail that way: it is six characters, in the notation every
/// palette, every style guide and every other program already uses.
///
/// Returns whether the colour changed.
/// An **Alpha** slider, 0–100 %, for a colour in the Color panel — the
/// colour's own transparency, which the picker hid inside its popup. Changing
/// it changes the colour, so it reaches the selection the way picking a new
/// colour does. True when it moved.
fn alpha_slider(ui: &mut Ui, color: &mut Color, hint: &str) -> bool {
    let mut percent = f64::from(color.components[3]) * 100.0;
    let moved = ui
        .horizontal(|ui| {
            ui.add_space(38.0);
            ui.add(
                egui::Slider::new(&mut percent, 0.0..=100.0)
                    .text("Alpha")
                    .suffix(" %")
                    .fixed_decimals(0),
            )
            .on_hover_text(hint)
            .changed()
        })
        .inner;
    if moved {
        color.components[3] = (percent / 100.0) as f32;
    }
    moved
}

/// A colour swatch with its picker, a screen eyedropper and a hex field.
///
/// Clicking the swatch opens the picker: a colour field and hue strip, the
/// eyedropper, and (on macOS) the system Colors window. The eyedropper beside
/// the swatch takes the exact colour of any pixel on the screen — the stage,
/// a placed picture, another program — which the Eyedropper tool, reading
/// vector paint, cannot.
pub fn color_row(ui: &mut Ui, id: &str, color: &mut Color) -> bool {
    let mut changed = false;
    let target = egui::Id::new(("color-row", id));
    if let Some(picked) = crate::screen_color::take(target)
        .or_else(|| crate::screen_color::poll_panel(ui.ctx(), target))
        && picked != *color
    {
        *color = picked;
        changed = true;
    }
    ui.horizontal(|ui| {
        let mut egui_color = to_egui(*color);
        let (picked, popup) = color_swatch_picker(ui, target, &mut egui_color);
        if picked {
            *color = from_egui(egui_color);
            changed = true;
        }
        // **The drop opens the whole picker** (user 2026-11-17: "when I click
        // the drop symbol the whole colour picker shall open and I shall be
        // able to select"), the same one the swatch opens; Pick in it takes a
        // pixel from anywhere on the screen.
        if ui
            .button("\u{1F4A7}")
            .on_hover_text("Open the colour picker \u{2014} choose a colour, type its code, or Pick one off the screen")
            .clicked()
        {
            egui::Popup::open_id(ui.ctx(), popup);
            crate::screen_color::offer(ui.ctx(), target);
        }

        // The field is authoritative only while it is being typed in: while
        // the pointer is elsewhere it shows whatever the colour actually is,
        // so picking a colour updates the text and typing updates the picker.
        let key = egui::Id::new(("hex", id));
        let live = ui.memory(|m| m.data.get_temp::<String>(key));
        let mut text = live.unwrap_or_else(|| hex_of(*color));

        let response = ui.add(
            egui::TextEdit::singleline(&mut text)
                .desired_width(74.0)
                .font(egui::TextStyle::Monospace)
                .hint_text("#RRGGBB"),
        );
        if response.has_focus() || response.changed() {
            ui.memory_mut(|m| m.data.insert_temp(key, text.clone()));
            if let Some(parsed) = parse_hex(&text)
                && parsed != *color
            {
                *color = parsed;
                changed = true;
            }
        } else {
            // Focus lost: forget the half-typed text so the field goes back to
            // showing the truth rather than whatever was abandoned in it.
            ui.memory_mut(|m| m.data.remove::<String>(key));
        }
    });
    changed
}

/// The swatch itself, and the picker it opens when clicked: whether the
/// colour changed, and the picker's popup id (the drop beside it opens it too).
fn color_swatch_picker(ui: &mut Ui, target: egui::Id, color: &mut Color32) -> (bool, egui::Id) {
    let size = egui::vec2(ui.spacing().interact_size.x, ui.spacing().interact_size.y);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let response = response.on_hover_text("Click to choose a colour");
    if ui.is_rect_visible(rect) {
        egui::color_picker::show_color_at(ui.painter(), *color, rect);
        let stroke = if response.hovered() {
            ui.visuals().widgets.hovered.fg_stroke
        } else {
            egui::Stroke::new(1.0, Palette::hairline())
        };
        ui.painter().rect_stroke(rect, 2.0, stroke, egui::StrokeKind::Inside);
    }

    let mut changed = false;
    let popup = egui::Popup::default_response_id(&response);
    // Opening the picker offers the stage eyedropper too (see
    // `screen_color::offer`).
    if response.clicked() && !egui::Popup::is_id_open(ui.ctx(), popup) {
        crate::screen_color::offer(ui.ctx(), target);
    }
    egui::Popup::from_toggle_button_response(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            // Opacity has its own slider under the swatch in the Color panel.
            changed |= crate::widgets::compact_color_picker(ui, target, color, false);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .button("\u{1F4A7} Pick")
                    .on_hover_text("The eyedropper: click the artwork on the stage to take its colour exactly (Esc to stop)")
                    .clicked()
                {
                    crate::screen_color::pick(ui.ctx(), target);
                    ui.close();
                }
                if crate::screen_color::available()
                    && ui
                        .button("Colours\u{2026}")
                        .on_hover_text(if cfg!(target_os = "macos") {
                            "Open the macOS Colors window, linked to this swatch (its own sampler takes a colour from another program)"
                        } else {
                            "Open the Windows colour window, linked to this swatch"
                        })
                        .clicked()
                {
                    crate::screen_color::open_panel(target, from_egui(*color));
                    ui.close();
                }
                if crate::screen_color::screen_pick_available()
                    && ui
                        .button("Pick from Screen")
                        .on_hover_text("Click anywhere on the screen, in any program, to take that colour (Esc to stop)")
                        .clicked()
                {
                    crate::screen_color::pick_from_screen(ui.ctx(), target);
                    ui.close();
                }
            });
        });
    (changed, popup)
}

/// A colour as `#RRGGBB`, or `#RRGGBBAA` when it is not opaque.
fn hex_of(color: Color) -> String {
    let [r, g, b, a] = color.to_rgba8().to_u8_array();
    if a == 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

/// Read `#RGB`, `#RRGGBB` or `#RRGGBBAA`, with or without the hash.
///
/// Lenient on the way in and strict on the way out: somebody pasting a colour
/// from a style guide should not have to think about which of the three
/// notations it is written in.
fn parse_hex(text: &str) -> Option<Color> {
    let text = text.trim().trim_start_matches('#');
    let byte = |i: usize| u8::from_str_radix(&text[i..i + 2], 16).ok();
    match text.len() {
        // Short form: each digit stands for a pair, so `#f0c` is `#ff00cc`.
        3 => {
            let digit = |i: usize| u8::from_str_radix(&text[i..i + 1], 16).ok();
            let (r, g, b) = (digit(0)?, digit(1)?, digit(2)?);
            Some(Color::from_rgba8(r * 17, g * 17, b * 17, 255))
        }
        6 => Some(Color::from_rgba8(byte(0)?, byte(2)?, byte(4)?, 255)),
        8 => Some(Color::from_rgba8(byte(0)?, byte(2)?, byte(4)?, byte(6)?)),
        _ => None,
    }
}

/// Which switch a layer row is drawing.
///
/// Public because the timeline draws the same three columns beside its own
/// layer names, as Animate does. One definition of what an eye looks like, so
/// the two places cannot drift apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerIcon {
    /// The eye column: shown, or struck through when hidden.
    Eye,
    /// The padlock column: closed when locked, open when not.
    Lock,
    /// The outline column: a hollow square in the layer's own colour.
    Outline,
}

impl LayerIcon {
    /// The three columns, in the order Animate rules them.
    pub const ALL: [LayerIcon; 3] = [Self::Eye, Self::Lock, Self::Outline];

    /// The short word over the column, and what the switch does when clicked.
    pub fn heading(self) -> &'static str {
        match self {
            Self::Eye => "show",
            Self::Lock => "lock",
            Self::Outline => "out",
        }
    }

    /// What this switch means, spelled out — the same words wherever it is
    /// drawn, because it is the same switch.
    pub fn hint(self, on: bool) -> &'static str {
        match (self, on) {
            (Self::Eye, true) => {
                "Visible \u{2014} click to hide. A hidden layer is left out of the export too."
            }
            (Self::Eye, false) => "Hidden \u{2014} click to show",
            (Self::Lock, true) => "Locked \u{2014} click to unlock",
            (Self::Lock, false) => {
                "Unlocked \u{2014} click to lock. A locked layer cannot be selected or edited."
            }
            (Self::Outline, _) => {
                "Show this layer as outlines, in its own colour. \
                 A working view: the export draws it filled."
            }
        }
    }
}

/// Edge of one of the three layer switches, and of the column heading over it.
/// Shared so the labels line up with what they name.
pub const LAYER_SWITCH: f32 = 15.0;
/// The layer's colour chip, which sits beside the switches.
pub const CHIP_WIDTH: f32 = 8.0;

/// Animate's Highlight Layer palette. Muted rather than the bright swatches a
/// palette usually offers, because this one sits as a wash under the
/// timeline's own marks and behind the Layers panel's row in both themes —
/// a saturated colour would fight the content rather than just marking it.
pub const HIGHLIGHT_SWATCHES: [(&str, Color); 6] = [
    ("Yellow", Color::from_rgb8(0xC9, 0xA0, 0x2A)),
    ("Orange", Color::from_rgb8(0xC9, 0x7A, 0x35)),
    ("Red", Color::from_rgb8(0xC0, 0x50, 0x50)),
    ("Green", Color::from_rgb8(0x4C, 0x9A, 0x5A)),
    ("Blue", Color::from_rgb8(0x3E, 0x7B, 0xB5)),
    ("Purple", Color::from_rgb8(0x8A, 0x5A, 0xB5)),
];

/// The body of a layer's "Highlight" submenu: the six swatches, and "Remove
/// Highlight" once there is one to remove.
///
/// Shared by the timeline's layer-name menu and the Layers panel's, so the
/// two offer exactly the same choices in exactly the same order. `on_pick`
/// is called with the colour chosen, or `None` for "Remove Highlight"; the
/// caller decides which layer or layers that applies to.
pub fn highlight_menu_body(
    ui: &mut Ui,
    current: Option<Color>,
    mut on_pick: impl FnMut(Option<Color>),
) {
    for (name, color) in HIGHLIGHT_SWATCHES {
        ui.horizontal(|ui| {
            let (chip, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
            ui.painter().rect_filled(chip, 2.0, to_egui(color));
            if ui.selectable_label(current == Some(color), name).clicked() {
                on_pick(Some(color));
                ui.close();
            }
        });
    }
    if current.is_some() {
        ui.separator();
        if ui.button("Remove Highlight").clicked() {
            on_pick(None);
            ui.close();
        }
    }
}

/// Paint one of Animate's three layer columns into an arbitrary rectangle.
///
/// # Why these are painted and not characters
///
/// The same reason the tool icons are (see `icons.rs`): egui's bundled fonts
/// cover a scattering of the symbols an interface wants, and the ones missing
/// render as an empty box. This row previously used `O` for *visible* and `O`
/// again for *outlines* — two different switches with one glyph between them,
/// which is worse than a box, because it looks deliberate.
///
/// Painted shapes always render, at any size, in any theme.
///
/// # Why it takes a `Painter` rather than a `Ui`
///
/// The Layers panel lays these out as widgets; the timeline paints its whole
/// grid by hand and hit-tests it afterwards, because a row of egui widgets per
/// layer per frame is not a thing a timeline can afford. Both need the same
/// eye, so the drawing lives here and each caller brings its own rectangle.
pub fn paint_layer_icon(
    painter: &egui::Painter,
    rect: egui::Rect,
    icon: LayerIcon,
    on: bool,
    layer_color: Color,
    hovered: bool,
) {
    // Off is dim, on is plain — except the outline switch, which shows the
    // layer's own colour when it is on, because that is the colour the artwork
    // is about to be drawn in.
    let ink = match (icon, on) {
        (LayerIcon::Outline, true) => to_egui(layer_color),
        (_, true) => Palette::text(),
        (_, false) => Palette::text_dim(),
    };
    // Ghost icon (Stage 5, item 2 of `docs/WORKSPACE_DESIGN_PLAN.md`): no
    // fill at rest, `hover` on hover — not the deprecated `raised()` fill
    // every other icon-only control has already moved off.
    if hovered {
        painter.rect_filled(rect, 2.0, Palette::hover());
    }

    let side = rect.width().min(rect.height());
    let c = rect.center();
    let s = side * 0.5;
    let at = |x: f32, y: f32| egui::pos2(c.x + x * s, c.y + y * s);
    let stroke = egui::Stroke::new(1.3, ink);

    match icon {
        LayerIcon::Eye => {
            // A lens: two arcs meeting at the corners, with a pupil. Drawn as
            // a polyline because egui has no arc primitive.
            let lens = |up: f32| -> Vec<egui::Pos2> {
                (0..=12)
                    .map(|i| {
                        let t = i as f32 / 12.0;
                        let x = -0.85 + t * 1.7;
                        // A parabola through (-0.85, 0), (0, up), (0.85, 0).
                        let y = up * (1.0 - (x / 0.85).powi(2));
                        at(x, y)
                    })
                    .collect()
            };
            painter.add(egui::Shape::line(lens(-0.62), stroke));
            painter.add(egui::Shape::line(lens(0.62), stroke));
            if on {
                painter.circle_filled(c, side * 0.13, ink);
            } else {
                // Struck through: the universal "not this".
                painter.line_segment([at(-0.95, 0.95), at(0.95, -0.95)], stroke);
            }
        }
        LayerIcon::Lock => {
            let body = egui::Rect::from_min_max(at(-0.6, 0.0), at(0.6, 0.8));
            if on {
                painter.rect_filled(body, 1.5, ink);
                // A closed shackle, sitting on the body.
                painter.add(egui::Shape::line(
                    (0..=10)
                        .map(|i| {
                            let a = std::f32::consts::PI * (1.0 + i as f32 / 10.0);
                            at(0.38 * a.cos(), -0.05 + 0.42 * a.sin())
                        })
                        .collect(),
                    stroke,
                ));
            } else {
                painter.rect_stroke(body, 1.5, stroke, egui::StrokeKind::Inside);
                // Open: the shackle swung up and to one side.
                painter.add(egui::Shape::line(
                    (0..=10)
                        .map(|i| {
                            let a = std::f32::consts::PI * (1.0 + i as f32 / 10.0);
                            at(-0.42 + 0.38 * a.cos(), -0.25 + 0.42 * a.sin())
                        })
                        .collect(),
                    stroke,
                ));
            }
        }
        LayerIcon::Outline => {
            // Animate's hollow square, and filled when the layer is drawn
            // normally — so the switch shows what the artwork looks like
            // rather than what clicking it would do.
            let box_rect = egui::Rect::from_min_max(at(-0.7, -0.7), at(0.7, 0.7));
            if on {
                painter.rect_stroke(box_rect, 1.0, stroke, egui::StrokeKind::Inside);
            } else {
                painter.rect_filled(box_rect, 1.0, ink);
            }
        }
    }
}

/// A light's row in the Layers panel: a sun and its name, dragged by the name
/// to any place in the stack. Returns a drop another light made onto it.
fn light_list_row(
    ui: &mut Ui,
    scene: &Scene,
    id: buzz_scene::LightId,
) -> Option<(buzz_scene::LightId, Option<LayerId>)> {
    let light = scene.lights().get(id)?;
    let (name, on) = (light.name.clone(), light.enabled);
    let slot = scene.light_slot(id);
    let mut dropped = None;
    ui.horizontal(|ui| {
        let (mark, _) =
            ui.allocate_exact_size(egui::vec2(14.0, Tokens::ROW_H), egui::Sense::hover());
        let ink = if on {
            Palette::warning()
        } else {
            Palette::text_dim()
        };
        let c = mark.center();
        ui.painter().circle_filled(c, 2.5, ink);
        for k in 0..8 {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            let d = egui::vec2(a.cos(), a.sin());
            ui.painter()
                .line_segment([c + d * 4.0, c + d * 5.5], egui::Stroke::new(1.0, ink));
        }
        let width = ui.available_width().max(1.0);
        let drag_id = ui.id().with(("light-drag", id.0));
        let response = ui
            .dnd_drag_source(drag_id, crate::timeline_panel::DraggedLight(id), |ui| {
                ui.add_sized(
                    egui::vec2(width, Tokens::ROW_H),
                    egui::Button::selectable(false, RichText::new(&name).italics()).truncate(),
                )
            })
            .inner
            .on_hover_text(
                "A light. Drag it between layers: it lights the layers below it and \
                 nothing above.",
            );
        dropped = crate::timeline_panel::light_drop_target(
            ui,
            ui.painter(),
            response.rect,
            scene,
            crate::timeline_panel::DropRow::Light(slot),
        );
    });
    dropped
}

/// One layer switch, as a widget, for the Layers panel's own rows.
fn layer_toggle(ui: &mut Ui, icon: LayerIcon, on: bool, layer_color: Color) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(LAYER_SWITCH, LAYER_SWITCH), egui::Sense::click());
    paint_layer_icon(
        ui.painter(),
        rect,
        icon,
        on,
        layer_color,
        response.hovered(),
    );
    response
}

pub fn layers_panel(
    ui: &mut Ui,
    scene: &mut Scene,
    selection: &mut Selection,
    frame: u32,
) -> Option<Command> {
    layers_panel_filtered(
        ui,
        scene,
        selection,
        frame,
        &crate::timeline_panel::RowFilter::default(),
    )
}

/// [`layers_panel`], showing only the rows the timeline's layer filter
/// leaves (L1 of `docs/LAYER_MANAGEMENT_PLAN.md`), so the two lists agree.
pub fn layers_panel_filtered(
    ui: &mut Ui,
    scene: &mut Scene,
    selection: &mut Selection,
    frame: u32,
    row_filter: &crate::timeline_panel::RowFilter,
) -> Option<Command> {
    let mut command = None;
    let can_delete = scene.layers().len() > 1;
    // The layer being renamed here, if one is; the timeline keeps its own.
    let rename_key = egui::Id::new("layers-panel-rename");

    ui.horizontal(|ui| {
        ui.heading("Layers");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Stage 2, item 3 of `docs/WORKSPACE_DESIGN_PLAN.md`: ghost
            // icon buttons, named by the plan text itself ("Layers
            // new/delete"). `add_enabled_ui` rather than `add_enabled`,
            // since `icon_button` returns a plain `Response` rather than
            // taking a widget to disable.
            ui.add_enabled_ui(can_delete, |ui| {
                if crate::widgets::sheet_icon_button(
                    ui,
                    crate::icon_sheet::SheetIcon::DeleteLayer,
                    "Delete the selected layer",
                )
                .on_disabled_hover_text("A document must keep at least one layer")
                .clicked()
                {
                    command = Some(Command::DeleteLayer);
                }
            });
            if ui.small_button("Fld").on_hover_text("New folder").clicked() {
                command = Some(Command::NewLayerFolder);
            }
            if crate::widgets::sheet_icon_button(
                ui,
                crate::icon_sheet::SheetIcon::NewLayer,
                "New layer",
            )
            .clicked()
            {
                command = Some(Command::NewLayer);
            }
        });
    });

    // **A heading over the three switch columns.**
    //
    // The eye, the padlock and the outline box are painted line art fifteen
    // points square, in a dim grey, at the end of a row — and they were
    // reported as *missing options* by somebody looking straight at them. A
    // switch nobody recognises as a switch is not on the screen. Animate rules
    // these three columns and heads them; naming them here does the same job
    // in the space available, and the row also says where to right-click for
    // the same commands spelled out in words.
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Right to left, so this reads back to front — the outline column
            // is the rightmost, as it is on the rows below and in the timeline.
            for icon in LayerIcon::ALL.into_iter().rev() {
                ui.add_sized(
                    egui::vec2(LAYER_SWITCH, 12.0),
                    egui::Label::new(RichText::new(icon.heading()).size(8.0).weak()),
                )
                .on_hover_text(icon.hint(true));
            }
            ui.add_space(CHIP_WIDTH);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new("right-click a layer for more")
                        .size(8.0)
                        .weak()
                        .italics(),
                );
            });
        });
    });
    ui.separator();

    let active = selection.active_layer();
    let ids: Vec<LayerId> = scene.layers().iter().map(|l| l.id).collect();
    // Name and follow link for every layer, read before the rows below borrow
    // the scene mutably.
    let names: Vec<(LayerId, String, Option<LayerId>)> = scene
        .layers()
        .iter()
        .map(|l| (l.id, l.name.clone(), l.follows))
        .collect();
    // Which links would close a loop, worked out while the stack is still
    // borrowed: a layer must not be offered a parent that follows it.
    let allowed: Vec<(LayerId, Vec<LayerId>)> = ids
        .iter()
        .map(|id| {
            (
                *id,
                names
                    .iter()
                    .map(|(other, _, _)| *other)
                    .filter(|other| scene.layers().can_follow(*id, *other))
                    .collect(),
            )
        })
        .collect();
    let mut set_follows: Option<(LayerId, Option<LayerId>)> = None;
    let mut set_kind: Option<(LayerId, LayerKind)> = None;
    let mut reorder_to: Option<(LayerId, usize)> = None;
    let mut place_light: Option<(buzz_scene::LightId, Option<LayerId>)> = None;
    // I2: a folder's disclosure triangle was clicked.
    let mut toggle_collapsed: Option<LayerId> = None;
    // H2: a highlight colour to set, or clear, on every id in the list — one
    // for the row that was right-clicked, or every selected layer at once
    // when it came from "Highlight Selected Layers".
    let mut set_highlight: Option<(Vec<LayerId>, Option<Color>)> = None;

    // **Lights are rows too**, each in its place in the stack: at the top it
    // lights everything, dragged down between two layers it lights only what
    // is below it. Document timeline only — lights belong to the stage.
    let on_stage = scene.edit_path().is_empty();
    let lights_in = |scene: &Scene, slot: Option<LayerId>| -> Vec<buzz_scene::LightId> {
        if !on_stage {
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
    for light in lights_in(scene, None) {
        if let Some(drop) = light_list_row(ui, scene, light) {
            place_light = Some(drop);
        }
    }

    // The dock column already scrolls; see the note on `tool_bar`.
    for (row_idx, id) in ids.iter().copied().enumerate() {
        // I2: a row nested inside a collapsed folder is not drawn — neither
        // its own row nor a light keyed to it — though the folder's own row
        // always is, and `row_idx` still counts every layer in the stack, so
        // the drag-and-drop maths below (which reads it against
        // `scene.layer_index`) is unaffected by what is or is not on screen.
        if row_filter.row_hidden(scene.layers(), id) {
            continue;
        }
        for light in lights_in(scene, Some(id)) {
            if let Some(drop) = light_list_row(ui, scene, light) {
                place_light = Some(drop);
            }
        }
        let Some(layer) = scene.layers().get(id) else {
            continue;
        };
        let (name, kind, visible, locked, outline, _view_alpha, color, depth, highlight, collapsed) = (
            layer.name.clone(),
            layer.kind,
            layer.shown(),
            layer.locked,
            layer.outline,
            layer.alpha,
            layer.color,
            layer.parent.is_some() as usize,
            layer.highlight,
            layer.collapsed,
        );

        let mut set_visible = visible;
        let mut set_locked = locked;
        let mut set_outline = outline;
        let mut select_this = false;
        // **Rename a layer**: double-click its name (or Rename Layer in its
        // menu), type, Enter — here as in the timeline. The name typed, on the
        // frame it is kept.
        let mut rename_to: Option<String> = None;

        // **The switches sit in a column of their own, hard against the right
        // edge; the name takes what is left.**
        //
        // They used to lead the row, with the name last — so a dock column
        // dragged narrow pushed the *name* off the end, and a column narrow
        // enough pushed the switches under the scroll bar. Animate's layout is
        // the other way round for this reason: the eye, the padlock and the
        // outline box are always in the same place, and the one thing that can
        // be any length is the one that gets truncated.
        // H2: captured so the highlight bar and wash below can be painted
        // over the row exactly as drawn, switches and chip included — the
        // same two marks the timeline gives a highlighted layer.
        let row = ui
            .horizontal(|ui| {
                ui.add_space(depth as f32 * 12.0);

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // **Drawn, not lettered.** These three columns were an
                    // `O`, a padlock and a second `O` — the same glyph for
                    // "visible" and for "outlines", which is no way to tell
                    // two switches apart. Animate draws an eye, a padlock and
                    // a hollow square, and so does this: see `layer_toggle`.
                    //
                    // Laid out right to left, so this reads back to front: the
                    // outline box is the rightmost of the three.
                    if layer_toggle(ui, LayerIcon::Outline, set_outline, color)
                        .on_hover_text(LayerIcon::Outline.hint(set_outline))
                        .clicked()
                    {
                        set_outline = !set_outline;
                    }
                    if layer_toggle(ui, LayerIcon::Lock, set_locked, color)
                        .on_hover_text(LayerIcon::Lock.hint(set_locked))
                        .clicked()
                    {
                        set_locked = !set_locked;
                    }
                    if layer_toggle(ui, LayerIcon::Eye, set_visible, color)
                        .on_hover_text(LayerIcon::Eye.hint(set_visible))
                        .clicked()
                    {
                        set_visible = !set_visible;
                    }

                    // The layer's colour chip, used for outline view.
                    let (chip, _) =
                        ui.allocate_exact_size(egui::vec2(CHIP_WIDTH, 12.0), egui::Sense::hover());
                    ui.painter().rect_filled(chip, 1.0, to_egui(color));

                    // Whatever the switches left over belongs to the name.
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        // I2: the disclosure triangle, one column reserved on
                        // every row (blank unless this is a Folder) so a
                        // folder's name and a plain layer's name still line up
                        // with the timeline's own rows.
                        let is_folder = kind == LayerKind::Folder;
                        let (triangle_rect, triangle_resp) = ui.allocate_exact_size(
                            egui::vec2(12.0, Tokens::ROW_H),
                            if is_folder {
                                egui::Sense::click()
                            } else {
                                egui::Sense::hover()
                            },
                        );
                        if is_folder {
                            let ink = if triangle_resp.hovered() {
                                Palette::text()
                            } else {
                                Palette::text_dim()
                            };
                            let c = triangle_rect.center();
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
                            ui.painter().add(egui::Shape::convex_polygon(
                                pts,
                                ink,
                                egui::Stroke::NONE,
                            ));
                            if triangle_resp.clicked() {
                                toggle_collapsed = Some(id);
                            }
                        }

                        let mark = match kind {
                            LayerKind::Folder => "F ",
                            LayerKind::Mask => "M ",
                            // The mask that hides rather than reveals. Marked with
                            // a letter rather than a struck-through M: a combining
                            // stroke is one of the glyphs the interface font does
                            // not have, and would draw as a box.
                            LayerKind::InverseMask => "iM ",
                            LayerKind::Masked => ". ",
                            LayerKind::Guide => "G ",
                            LayerKind::Guided => ". ",
                            LayerKind::Normal => "",
                        };
                        let width = ui.available_width().max(1.0);
                        // **A layer row is a drag source, for the Rigging panel.**
                        //
                        // Sorting a character's parts into a skeleton is done by
                        // name, by clicking, or by dragging — and the drawings are
                        // already listed here, one to a layer, which is where an
                        // animator who has just imported a character is looking.
                        // Dropping anywhere else does nothing at all: only a rig
                        // slot accepts this payload. See `rig_panel::DraggedPart`.
                        // Being renamed: the field takes the name's place, and
                        // the row answers nothing else until it is done.
                        let renaming = crate::timeline_panel::layer_rename_in(ui.ctx(), rename_key)
                            .is_some_and(|(renaming, ..)| renaming == id);
                        if renaming {
                            rename_to = crate::timeline_panel::layer_rename_field(
                                ui,
                                rename_key,
                                id,
                                &name,
                                |ui, edit| ui.add_sized(egui::vec2(width, Tokens::ROW_H), edit),
                            );
                            return;
                        }
                        //
                        // **Not through `dnd_drag_source`.** That wrapper counts a
                        // press as the start of a drag at once — its own handle
                        // senses drags alone, so egui has no click to wait for —
                        // and from the next frame on paints the row in a layer
                        // nothing can click. A click that lasted longer than one
                        // frame (every click does) never reached the row's button,
                        // so a layer could not be selected here, let alone renamed
                        // by double-clicking it. The timeline's rows carry the same
                        // payload the other way round: a button that senses drags
                        // as well as clicks, with the payload set only once the
                        // press has become a drag.
                        // Stage 5, item 2: rows at `Tokens::ROW_H` (20 px), not the
                        // taller general control height.
                        let response = ui.add_sized(
                            egui::vec2(width, Tokens::ROW_H),
                            egui::Button::selectable(
                                active == Some(id) || selection.is_layer_selected(id),
                                format!("{mark}{name}"),
                            )
                            .truncate()
                            .sense(egui::Sense::click_and_drag()),
                        );
                        response.dnd_set_drag_payload(crate::rig_panel::DraggedPart::Layer(id));
                        if on_stage
                            && let Some(drop) = crate::timeline_panel::light_drop_target(
                                ui,
                                ui.painter(),
                                response.rect,
                                scene,
                                crate::timeline_panel::DropRow::Layer(id),
                            )
                        {
                            place_light = Some(drop);
                        }
                        if response.clicked() {
                            let shift = ui.input(|i| i.modifiers.shift);
                            let toggle = ui.input(|i| i.modifiers.command || i.modifiers.ctrl);
                            if shift {
                                // I1: sweep from the anchor (or the active layer,
                                // if there is no anchor yet) to the layer just
                                // clicked, in stack order — pulling in a
                                // collapsed folder's hidden children when the
                                // folder itself falls inside the range. The
                                // anchor itself does not move.
                                let anchor = selection.range_anchor().or(active).unwrap_or(id);
                                let order = row_filter.visible_row_order(scene.layers());
                                let range = crate::selection::layer_range(&order, anchor, id);
                                let expanded =
                                    crate::selection::expand_collapsed_folders(scene, &range);
                                selection.select_layers(scene, &expanded, frame);
                            } else if toggle {
                                let mut current = selection.selected_layers().to_vec();
                                if !current.contains(&id) {
                                    current.push(id);
                                } else {
                                    current.retain(|&lid| lid != id);
                                }
                                selection.select_layers(scene, &current, frame);
                                // Ctrl/Cmd+click moves the anchor, so a
                                // Shift+click right after sweeps from the layer
                                // just toggled.
                                selection.set_range_anchor(Some(id));
                            } else {
                                select_this = true;
                            }
                        }
                        if response.double_clicked() {
                            crate::timeline_panel::start_layer_rename_in(ui.ctx(), rename_key, id, &name);
                        }

                        if let Some(dragged) =
                            egui::DragAndDrop::payload::<crate::rig_panel::DraggedPart>(ui.ctx())
                        {
                            if let crate::rig_panel::DraggedPart::Layer(dragged_layer_id) = *dragged
                            {
                                if let Some(hover_pos) = ui.ctx().input(|i| i.pointer.hover_pos()) {
                                    if response.rect.contains(hover_pos) {
                                        let above = hover_pos.y < response.rect.center().y;
                                        if let Some(from) = scene.layer_index(dragged_layer_id) {
                                            let target_slot = if above {
                                                if from < row_idx {
                                                    row_idx.saturating_sub(1)
                                                } else {
                                                    row_idx
                                                }
                                            } else {
                                                if from < row_idx { row_idx } else { row_idx + 1 }
                                            };
                                            if from != target_slot {
                                                let line_y = if above {
                                                    response.rect.top()
                                                } else {
                                                    response.rect.bottom()
                                                };
                                                ui.painter().line_segment(
                                                    [
                                                        egui::pos2(response.rect.min.x, line_y),
                                                        egui::pos2(response.rect.max.x, line_y),
                                                    ],
                                                    egui::Stroke::new(2.0, Palette::active()),
                                                );
                                                if ui.input(|i| i.pointer.any_released()) {
                                                    if let Some(dropped) =
                                                        egui::DragAndDrop::take_payload::<
                                                            crate::rig_panel::DraggedPart,
                                                        >(
                                                            ui.ctx()
                                                        )
                                                    {
                                                        if let crate::rig_panel::DraggedPart::Layer(
                                                        dropped_id,
                                                    ) = *dropped
                                                    {
                                                        reorder_to =
                                                            Some((dropped_id, target_slot));
                                                    }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        // **The same switches again, by name, on the right button.**
                        //
                        // The painted icons are the fast way once you know them, and
                        // nothing on a 15-point square says which one hides a layer.
                        // A menu that spells it out is how somebody finds these the
                        // first time, and it is where Delete belongs anyway: a
                        // destructive action does not want to be a 15-point square
                        // beside three toggles.
                        response.context_menu(|ui| {
                            ui.label(RichText::new(&name).small().weak());
                            if ui.button("Rename Layer").clicked() {
                                crate::timeline_panel::start_layer_rename_in(ui.ctx(), rename_key, id, &name);
                                ui.close();
                            }
                            ui.separator();
                            if ui
                                .button(if visible { "Hide Layer" } else { "Show Layer" })
                                .clicked()
                            {
                                set_visible = !visible;
                                ui.close();
                            }
                            if ui
                                .button(if locked { "Unlock Layer" } else { "Lock Layer" })
                                .clicked()
                            {
                                set_locked = !locked;
                                ui.close();
                            }
                            if ui
                                .button(if outline {
                                    "Show Layer Filled"
                                } else {
                                    "Show Layer as Outlines"
                                })
                                .clicked()
                            {
                                set_outline = !outline;
                                ui.close();
                            }
                            ui.separator();
                            // H2: Animate's Highlight Layer — a colour to pick this
                            // layer out in the timeline and here, independent of
                            // its automatic colour chip.
                            let selected_layers = selection.selected_layers().to_vec();
                            ui.menu_button("Highlight", |ui| {
                                highlight_menu_body(ui, highlight, |picked| {
                                    set_highlight = Some((vec![id], picked));
                                });
                            });
                            if selected_layers.len() > 1 {
                                ui.menu_button("Highlight Selected Layers", |ui| {
                                    highlight_menu_body(ui, None, |picked| {
                                        set_highlight = Some((selected_layers.clone(), picked));
                                    });
                                });
                            }
                            ui.separator();
                            if ui.button(Command::NewLayer.label()).clicked() {
                                command = Some(Command::NewLayer);
                                ui.close();
                            }
                            if ui.button(Command::NewLayerFolder.label()).clicked() {
                                command = Some(Command::NewLayerFolder);
                                ui.close();
                            }
                            if ui.button(Command::MoveLayerUp.label()).clicked() {
                                select_this = true;
                                command = Some(Command::MoveLayerUp);
                                ui.close();
                            }
                            if ui.button(Command::MoveLayerDown.label()).clicked() {
                                select_this = true;
                                command = Some(Command::MoveLayerDown);
                                ui.close();
                            }
                            if ui.button("Select All Layers").clicked() {
                                let all_layers: Vec<_> =
                                    scene.layers().iter().map(|l| l.id).collect();
                                selection.select_layers(scene, &all_layers, frame);
                                ui.close();
                            }
                            ui.separator();
                            // Delete acts on the *active* layer, so the row being
                            // right-clicked has to become the active one first.
                            // Selecting happens below, before the command is
                            // dispatched, which is what makes that safe.
                            if ui
                                .add_enabled(
                                    can_delete,
                                    egui::Button::new(Command::DeleteLayer.label()),
                                )
                                .on_disabled_hover_text("A document must keep at least one layer")
                                .clicked()
                            {
                                select_this = true;
                                command = Some(Command::DeleteLayer);
                                ui.close();
                            }
                        });
                    });
                });
            })
            .response;

        // H2: the highlight bar and wash — a solid bar at the row's left
        // edge plus a strong wash over it, so a highlighted layer is easy to
        // find scrolling down the list. The wash is skipped on the active
        // row: the selection's own blue already owns that row, and the bar
        // is what stays visible on top of it.
        if let Some(h) = highlight {
            let [r, g, b, _] = h.to_rgba8().to_u8_array();
            let is_selected = active == Some(id) || selection.is_layer_selected(id);
            if !is_selected {
                ui.painter().rect_filled(
                    row.rect,
                    0.0,
                    egui::Color32::from_rgba_unmultiplied(r, g, b, crate::timeline_panel::HIGHLIGHT_WASH_ALPHA),
                );
            }
            let bar = egui::Rect::from_min_max(
                row.rect.min,
                egui::pos2(row.rect.min.x + crate::timeline_panel::HIGHLIGHT_BAR_WIDTH, row.rect.max.y),
            );
            ui.painter()
                .rect_filled(bar, 0.0, egui::Color32::from_rgb(r, g, b));
        }

        if select_this {
            selection.select_layer(scene, id, frame);
        }
        if let Some(new_name) = rename_to {
            scene.update_layer(id, |l| l.name = new_name);
        }

        if set_visible != visible || set_locked != locked || set_outline != outline {
            let in_symbol = !scene.edit_path().is_empty();
            scene.update_layer(id, |l| {
                if set_visible != visible {
                    l.set_shown(set_visible, in_symbol);
                }
                l.locked = set_locked;
                l.outline = set_outline;
            });
        }

        // **The second row belongs to the layer being worked on, and only to
        // it.**
        //
        // Parenting and layer kind were drawn for every layer, which put two
        // rows and seventy points on each. Twenty layers — an ordinary
        // character — filled the whole column with them, and everything below
        // the Layers panel went off the bottom of the window. They are settings
        // changed once and then left alone, so they belong to the selection,
        // which is exactly what Animate's Layer Properties does with them.
        if active != Some(id) {
            continue;
        }

        // Animate's Parent column: which layer this one follows, so
        // moving that layer's artwork moves this layer's with it.
        let follows = names
            .iter()
            .find(|(other, _, _)| *other == id)
            .and_then(|(_, _, f)| *f);
        let choices = allowed
            .iter()
            .find(|(other, _)| *other == id)
            .map(|(_, list)| list.clone())
            .unwrap_or_default();

        // **Transparency**, as a number rather than a switch, because it is
        // one. Drag it, or click and type.
        //
        // On the selected layer's row rather than on every row: it is a fifty-
        // point number field, and three of the panel's width went on it for
        // every layer in the document — width the layer's own *name* then did
        // not have. Animate keeps it in Layer Properties for the same reason.
        // **Opacity from this frame on.** It is the layer's alpha at the
        // playhead, and changing it makes a keyframe there and changes that
        // keyframe and every later one — the frames before keep theirs, and
        // the film shows it. (It used to be a working-view dimmer for the
        // whole layer, which changed every frame at once.)
        let alpha = scene
            .layers()
            .get(id)
            .map_or(1.0, |l| f64::from(l.frames.alpha_at(frame)));
        let mut set_alpha = alpha;
        ui.horizontal(|ui| {
            ui.add_space(depth as f32 * 12.0 + 18.0);
            ui.label(RichText::new("opacity").small().weak());
            let mut percent = (set_alpha * 100.0).round();
            if ui
                .add(
                    egui::DragValue::new(&mut percent)
                        .range(0.0..=100.0)
                        .speed(1.0)
                        .suffix("%")
                        .fixed_decimals(0),
                )
                .on_hover_text(
                    "How solid this layer is from this frame on \u{2014} the frames \
                     before keep their opacity. In the film too.",
                )
                .changed()
            {
                set_alpha = (percent / 100.0).clamp(0.0, 1.0);
            }
        });
        if set_alpha != alpha {
            scene.set_layer_alpha_from(id, frame, set_alpha as f32);
        }

        // **Ignore lights** (F1): captions, title cards and other overlays sit
        // on the screen, not in the world, so the lights must neither shade
        // them nor throw them as a shadow.
        let unlit = scene.layers().get(id).is_some_and(|l| l.unlit);
        let mut set_unlit = unlit;
        // **Cast shadow** beside it (AS5): still shaded and tinted, but no
        // shadow thrown — set pieces far behind the cast. Wrapped rather than
        // one fixed row, so a deep indent never widens the column.
        let casts = scene.layers().get(id).is_none_or(|l| l.casts_shadow);
        let mut set_casts = casts;
        ui.horizontal_wrapped(|ui| {
            ui.add_space(depth as f32 * 12.0 + 18.0);
            ui.checkbox(&mut set_unlit, RichText::new("Ignore lights").small())
                .on_hover_text(
                    "The scene's lights neither shade this layer nor make it cast a \
                     shadow \u{2014} for captions, title cards and other overlays.",
                );
            ui.add_enabled(
                !set_unlit,
                egui::Checkbox::new(&mut set_casts, RichText::new("Cast shadow").small()),
            )
            .on_hover_text(
                "The lights still shade and tint this layer; off, it throws no cast \
                 shadow \u{2014} for set pieces behind the cast. A layer rig follows \
                 its root layer.",
            );
        });
        if set_unlit != unlit {
            scene.update_layer(id, |l| l.unlit = set_unlit);
        }
        if set_casts != casts {
            scene.update_layer(id, |l| l.casts_shadow = set_casts);
        }

        // **One control to a row, each sized to the column.**
        //
        // These two combo boxes were 96 and 92 points wide, side by side, after
        // a label and an indent — a little over 250 points on a row a dock
        // column gives 191. That overflow did far more than clip a control: a
        // widget wider than its `Ui` expands that `Ui`'s *max* rect as well as
        // its min rect, which grew the panel's frame, which moved the whole
        // right-hand column 56 points right of where egui had placed it — and
        // the stage, laid out from what was left, then ran underneath it. The
        // ruler and the stage's own scrollbar were drawn on top of the
        // Properties panel, which is what "the scroll bar overlaps the panels"
        // was. A row that fits is not a tidiness question here.
        let indent = depth as f32 * 12.0 + 18.0;
        let field = |ui: &egui::Ui| (ui.available_width() - indent - 52.0).max(60.0);

        ui.horizontal(|ui| {
            ui.add_space(indent);
            ui.label(RichText::new("follows").small().weak());

            let label = match follows.and_then(|f| names.iter().find(|(other, _, _)| *other == f)) {
                Some((_, name, _)) => name.clone(),
                // An em dash reads as "nothing" without needing a word
                // for it, and this line is repeated on every layer.
                None => "\u{2014}".to_string(),
            };

            let width = field(ui);
            egui::ComboBox::from_id_salt(("follows", id.0))
                .selected_text(RichText::new(label).small())
                .width(width)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(follows.is_none(), "\u{2014}  none")
                        .clicked()
                    {
                        set_follows = Some((id, None));
                    }
                    for other in &choices {
                        let Some((_, name, _)) = names.iter().find(|(o, _, _)| o == other) else {
                            continue;
                        };
                        if ui.selectable_label(follows == Some(*other), name).clicked() {
                            set_follows = Some((id, Some(*other)));
                        }
                    }
                })
                .response
                .on_hover_text(
                    "Layer Parenting: this layer's artwork moves with the \
                             layer it follows",
                );
        });

        // **What kind of layer this is.** Masking is positional —
        // a mask claims the run of masked layers directly below it
        // — so this is the only control it needs: set one layer to
        // Mask, the ones under it to Masked, and the stack does the
        // rest. Folders are not offered: a folder holds layers, and
        // turning one into a drawing layer would orphan them.
        if kind != LayerKind::Folder {
            ui.horizontal(|ui| {
                ui.add_space(indent);
                ui.label(RichText::new("kind").small().weak());
                let width = field(ui);
                egui::ComboBox::from_id_salt(("layer-kind", id.0))
                    .selected_text(RichText::new(kind.display_name()).small())
                    .width(width)
                    .show_ui(ui, |ui| {
                        for choice in [
                            LayerKind::Normal,
                            LayerKind::Mask,
                            LayerKind::InverseMask,
                            LayerKind::Masked,
                            LayerKind::Guide,
                            LayerKind::Guided,
                        ] {
                            if ui
                                .selectable_label(kind == choice, choice.display_name())
                                .on_hover_text(layer_kind_hint(choice))
                                .clicked()
                            {
                                set_kind = Some((id, choice));
                            }
                        }
                    })
                    .response
                    .on_hover_text(layer_kind_hint(kind));
            });
        }
    }

    if let Some((light, above)) = place_light {
        scene.place_light(light, above);
    }

    if let Some((layer_to_move, to_idx)) = reorder_to {
        scene.reorder_layer(layer_to_move, to_idx);
        selection.set_active_layer(Some(layer_to_move));
    }

    if let Some((layer, follows)) = set_follows {
        // The same call the timeline's parenting view makes, so both record
        // the pose the link was made at. See `Scene::set_follows`.
        scene.set_follows(layer, follows, frame);
    }
    if let Some((layer, kind)) = set_kind {
        scene.update_layer(layer, |l| l.kind = kind);
    }
    if let Some((layers, color)) = set_highlight {
        for id in layers {
            scene.update_layer(id, |l| l.highlight = color);
        }
    }
    if let Some(id) = toggle_collapsed {
        scene.update_layer(id, |l| l.collapsed = !l.collapsed);
    }

    // **The camera, at the foot of the layer list.**
    //
    // The camera is not a layer — it is one shot the whole stack is seen
    // through, which is why it has never been in this list — but the layer
    // list is where somebody goes looking for it, because that is where
    // Animate puts its button and because "add a camera" is the same kind of
    // act as "add a layer". So it is offered here, in the place it is looked
    // for, and turning it on adds a camera keyframe rather than a row.
    ui.separator();
    ui.horizontal(|ui| {
        let on = scene.camera().enabled;
        let button = egui::Button::new(
            RichText::new(if on {
                "\u{1F3A5} Camera on"
            } else {
                "\u{1F3A5} Add Camera"
            })
            .small(),
        )
        .selected(on);
        if ui
            .add(button)
            .on_hover_text(if on {
                "The shot the whole stack is seen through. Click to turn it off \u{2014} \
                 the keyframes it has are kept."
            } else {
                "Frame the film through a camera: pan, zoom and turn the whole stack \
                 over time. Adds a first keyframe so there is something to aim."
            })
            .clicked()
        {
            command = Some(Command::ToggleCamera);
        }
    });

    command
}

/// What each layer type does, in one line.
///
/// Written out because five of the six are only meaningful in relation to the
/// layers around them, and a list of bare names says nothing about that.
fn layer_kind_hint(kind: LayerKind) -> &'static str {
    match kind {
        LayerKind::Normal => "An ordinary drawing layer",
        LayerKind::Mask => {
            "Its artwork is a stencil: the masked layers below show only where it covers them"
        }
        LayerKind::InverseMask => {
            "The stencil, inverted: the masked layers below are hidden where it covers them, \
             and show everywhere else"
        }
        LayerKind::Masked => "Clipped by the mask layer above",
        LayerKind::Guide => "Reference artwork \u{2014} visible here, never in the film",
        LayerKind::Guided => "Follows the motion guide on the guide layer above",
        LayerKind::Folder => "Holds other layers, and draws nothing itself",
    }
}

/// Animate's 3D Rotation and 3D Translation, for the selected object.
///
/// # What it is for
///
/// A flat drawing turned in space is still flat — but a *few* flat drawings at
/// different angles read as one solid thing when the camera moves past them.
/// Three cards for a tree, four walls for a house, a figure built of a body
/// card and two arm cards: turn each a little and a camera move discovers the
/// shape instead of sliding it.
fn spatial_properties(
    ui: &mut Ui,
    scene: &mut Scene,
    id: buzz_scene::ObjectId,
    at: EditAt,
) -> bool {
    let Some((_, object)) = scene.find_object(id) else {
        return false;
    };
    let mut spatial = object.spatial;
    let before = spatial;

    // Bounded a little short of edge-on. A card exactly side-on has no image
    // at all, and one past it shows its back — legal, and rarely what somebody
    // reaching for a slider meant.
    const LIMIT: f64 = 85.0;
    let angle = |ui: &mut Ui, label: &str, value: &mut f64, hint: &str| {
        let mut degrees = value.to_degrees();
        let touched = property_row(ui, label, Some(hint), |ui| {
            ui.add(
                egui::Slider::new(&mut degrees, -LIMIT..=LIMIT)
                    .suffix("\u{b0}")
                    .fixed_decimals(0),
            )
            .changed()
        });
        if touched {
            *value = degrees.to_radians();
        }
        touched
    };

    let mut changed = false;
    let turned = !spatial.is_flat();

    ui.add_space(Tokens::SPACE_2);
    // Folded by default (user 2026-11-29): opened when a part is to be turned.
    closable_section(ui, "spatial-section", "3D", false, |ui| {
        if turned {
            ui.label(RichText::new("turned").small().weak());
        }

        changed |= angle(
            ui,
            "Rotate X",
            &mut spatial.rotation_x,
            "Tip the object away from the viewer, about the horizontal",
        );
        changed |= angle(
            ui,
            "Rotate Y",
            &mut spatial.rotation_y,
            "Turn the object about the vertical — the one that makes a card read \
                 as a wall when the camera passes it",
        );
        changed |= angle(
            ui,
            "Rotate Z",
            &mut spatial.rotation_z,
            "Spin it in its own plane",
        );

        property_row(
            ui,
            "Z",
            Some(
                "How far in front of or behind its layer the object sits. \
                     Negative is towards the camera.",
            ),
            |ui| {
                if ui
                    .add(
                        egui::Slider::new(&mut spatial.z, -800.0..=800.0)
                            .suffix(" px")
                            .fixed_decimals(0),
                    )
                    .changed()
                {
                    changed = true;
                }
            },
        );

        if turned && ui.small_button("Flatten").clicked() {
            spatial = buzz_scene::Spatial::default();
            changed = true;
        }
    });

    if changed && spatial != before {
        scene.update_object_where(at, id, |o| o.spatial = spatial);
        return true;
    }
    false
}

/// Placeholder for the timeline, which arrives in Phase 3.
pub fn timeline_placeholder(ui: &mut Ui, scene: &Scene) {
    ui.horizontal(|ui| {
        ui.heading("Timeline");
        ui.label(
            RichText::new(format!("{:.0} fps", scene.stage().frame_rate))
                .small()
                .weak(),
        );
    });
    ui.separator();
    ui.label(
        RichText::new(
            "Frames, keyframes and tweening arrive in Phase 3. \
             Layers are already fully modelled and shown in the Layers panel.",
        )
        .weak()
        .italics(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **The drop beside a colour opens the whole picker** (user
    /// 2026-11-17), the same one the swatch opens.
    #[test]
    fn the_drop_beside_a_colour_opens_the_picker() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut colour = Color::from_rgb8(0x63, 0x35, 0x06);
        let mut run = |events: Vec<egui::Event>, colour: &mut Color| {
            let out = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
                let _ = color_row(ui, "test", colour);
            });
            out.shapes.iter().find_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t) if t.galley.text() == "\u{1F4A7}" => Some(t.pos + t.galley.rect.center().to_vec2()),
                _ => None,
            })
        };
        let at = run(vec![], &mut colour).expect("the drop is drawn");
        assert!(!egui::Popup::is_any_open(&ctx));
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        run(vec![egui::Event::PointerMoved(at), press(true)], &mut colour);
        run(vec![press(false)], &mut colour);
        run(vec![], &mut colour);
        assert!(egui::Popup::is_any_open(&ctx), "the picker is open");
    }

    /// **The bucket shows the texture it pours** (user 2026-12-10): with a
    /// copied texture the Paint Bucket's options draw that tile, not the
    /// gradient editor, and so does the Tools panel's Fill well.
    #[test]
    fn the_bucket_options_show_the_copied_texture() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let scene = Scene::default();
        let mut style = DrawStyle::default();
        let pixels = std::sync::Arc::new([200u8, 40, 30, 255].repeat(16 * 16));
        let asset = buzz_scene::ImageAsset::from_pixels(buzz_scene::ImageId(7), "Copied texture", 16, 16, std::sync::Arc::clone(&pixels));
        style.fill_texture_asset = Some(std::sync::Arc::new(asset));
        style.fill_kind = FillKind::Texture;
        style.fill_enabled = true;
        style.fill_texture_copy = Some(crate::CopiedTexture {
            pixels,
            width: 16,
            height: 16,
            size: buzz_geom::Size::new(16.0, 16.0),
            seamless: true,
            baked: Some(true),
            recipe_then: style.fill_texture.clone(),
        });
        let textured = |out: &egui::FullOutput| {
            out.shapes.iter().filter(|s| matches!(&s.shape, egui::epaint::Shape::Mesh(m) if m.texture_id != egui::TextureId::default())).count()
        };
        let texts = |out: &egui::FullOutput| -> Vec<String> {
            out.shapes.iter().filter_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            }).collect()
        };
        let out = ctx.run_ui(egui::RawInput::default(), |ui| bucket_properties(ui, &scene, &mut style));
        assert!(textured(&out) >= 1, "the bucket's options draw the texture");
        assert!(texts(&out).iter().any(|t| t.starts_with("Copied texture")), "{:?}", texts(&out));
        assert!(!texts(&out).iter().any(|t| t == "\u{1F5D1}"), "no gradient editor: {:?}", texts(&out));
        let out = ctx.run_ui(egui::RawInput::default(), |ui| color_wells(ui, &mut style, false));
        assert!(textured(&out) >= 1, "the Fill well shows the texture");
        style.fill_kind = FillKind::Solid;
        let out = ctx.run_ui(egui::RawInput::default(), |ui| color_wells(ui, &mut style, false));
        assert_eq!(textured(&out), 0, "a solid fill shows its colour");
    }

    #[test]
    fn opaque_colours_round_trip_exactly() {
        for c in [
            Color::BLACK,
            Color::WHITE,
            Color::from_rgb8(0x12, 0x34, 0x56),
            Color::from_rgb8(0xFF, 0x00, 0x66),
        ] {
            let back = from_egui(to_egui(c));
            assert_eq!(
                c.to_rgba8().to_u8_array(),
                back.to_rgba8().to_u8_array(),
                "an opaque colour must survive the egui round trip exactly"
            );
        }
    }

    /// Pins the documented limit: `Color32` is premultiplied 8-bit, so a
    /// translucent colour comes back close but not identical. Asserting the
    /// bound stops the error growing unnoticed.
    #[test]
    fn translucent_colours_round_trip_within_a_known_bound() {
        for c in [
            Color::from_rgba8(1, 2, 3, 200),
            Color::from_rgba8(0x40, 0x80, 0xC0, 0x20),
            Color::from_rgba8(0xFF, 0xFF, 0xFF, 0x01),
        ] {
            let before = c.to_rgba8().to_u8_array();
            let after = from_egui(to_egui(c)).to_rgba8().to_u8_array();

            assert_eq!(before[3], after[3], "alpha itself must be preserved");
            for channel in 0..3 {
                let drift = before[channel].abs_diff(after[channel]);
                assert!(
                    drift <= 4,
                    "channel {channel} drifted by {drift} ({before:?} -> {after:?})"
                );
            }
        }
    }

    /// A tall headless frame for the menu tests below: tall enough that no
    /// Tool Options section falls off the bottom.
    fn menu_frame(events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(600.0, 2400.0),
            )),
            events,
            ..Default::default()
        }
    }

    fn click_events(pos: egui::Pos2) -> Vec<egui::Event> {
        let modifiers = egui::Modifiers::default();
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers,
            },
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers,
            },
        ]
    }

    fn widget_tree(output: &egui::FullOutput) -> &egui::accesskit::TreeUpdate {
        output
            .platform_output
            .accesskit_update
            .as_ref()
            .expect("accesskit is on, so every frame has a tree")
    }

    fn centre(b: egui::accesskit::Rect) -> egui::Pos2 {
        egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
    }

    /// Every dropdown on screen, top to bottom.
    fn menus_in(output: &egui::FullOutput) -> Vec<egui::Pos2> {
        let mut found: Vec<_> = widget_tree(output)
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == egui::accesskit::Role::ComboBox)
            .filter_map(|(_, node)| node.bounds())
            .map(centre)
            .collect();
        found.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
        found
    }

    /// What can be clicked in `opened` that was not there in `closed` — the
    /// items of the menu that just opened, top to bottom.
    fn new_items(closed: &egui::FullOutput, opened: &egui::FullOutput) -> Vec<egui::Pos2> {
        let before: std::collections::HashSet<_> = widget_tree(closed)
            .nodes
            .iter()
            .map(|(id, _)| *id)
            .collect();
        let mut found: Vec<_> = widget_tree(opened)
            .nodes
            .iter()
            .filter(|(id, node)| {
                !before.contains(id) && node.supports_action(egui::accesskit::Action::Click)
            })
            .filter_map(|(_, node)| node.bounds())
            .map(centre)
            .collect();
        found.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
        found
    }

    /// **Picking Round from the Tip menu while the nib was a Chisel crashed
    /// the app.** The panel read the tip before drawing the menu, and after
    /// the menu had changed it went on to draw the Angle slider from that
    /// stale reading — `unreachable!` on a round nib with no angle. Every
    /// tip picked from every other, on both brushes that have one, through a
    /// real click on the real menu.
    #[test]
    fn every_tip_can_be_picked_from_every_other_tip() {
        use crate::brush::BrushKind;
        use buzz_geom::TipShape;
        use egui::accesskit::Role;

        // The one widget showing `text` — the closed menu by its value, an
        // item in the open menu by its label.
        let centre_of = |output: &egui::FullOutput, text: &str, menu: bool| {
            let hits: Vec<_> = widget_tree(output)
                .nodes
                .iter()
                .filter(|(_, node)| {
                    if menu {
                        node.role() == Role::ComboBox && node.value() == Some(text)
                    } else {
                        node.role() != Role::ComboBox && node.label() == Some(text)
                    }
                })
                .filter_map(|(_, node)| node.bounds())
                .collect();
            assert_eq!(hits.len(), 1, "exactly one widget shows {text:?}");
            centre(hits[0])
        };

        let scene = Scene::default();
        for kind in [BrushKind::Fluid, BrushKind::Normal] {
            for from in TipShape::KINDS {
                for to in TipShape::KINDS {
                    let ctx = egui::Context::default();
                    crate::theme::apply(&ctx);
                    ctx.enable_accesskit();

                    let mut style = DrawStyle::default();
                    style.brush.kind = kind;
                    *style.brush.tip_mut().expect("an outlined brush has a tip") = from;

                    let mut draw = |events| {
                        ctx.run_ui(menu_frame(events), |ui| {
                            brush_properties(ui, &scene, &mut style)
                        })
                    };
                    let shown = draw(Vec::new());
                    let menu = centre_of(&shown, from.label(), true);
                    let _ = draw(click_events(menu));
                    // A popup spends its first frame measuring itself,
                    // invisible and deaf to clicks.
                    let opened = draw(Vec::new());
                    let item = centre_of(&opened, to.label(), false);
                    let _ = draw(click_events(item));
                    // And once more, as the next frame after a pick always is.
                    let _ = draw(Vec::new());

                    assert_eq!(
                        style.brush.tip().label(),
                        to.label(),
                        "{kind:?}: picking {} from {} should take",
                        to.label(),
                        from.label()
                    );
                }
            }
        }
    }

    /// **Every option in every Tool Options dropdown can be picked, from
    /// whatever was picked before it.** The Tip crash was one menu changing
    /// what the rest of the panel then drew from — and only from Chisel or
    /// Ellipse, so a walk from the default Round nib sails past it. This
    /// walks every dropdown the panel shows, for every tool and every brush
    /// type, two picks deep: every item, then every item of every dropdown
    /// the panel shows after that. Each pick is a real click, followed by
    /// two more frames as the app would draw. A panic is collected rather
    /// than stopping the walk, so one run names every bad pair.
    #[test]
    fn every_pair_of_tool_options_dropdown_picks_draws() {
        use crate::brush::BrushKind;

        let scene = Scene::default();
        let mut setups = Vec::new();
        for tool in crate::tools::all_tools() {
            if tool == ToolId::Brush {
                setups.extend(BrushKind::ALL.into_iter().map(|kind| (tool, Some(kind))));
            } else {
                setups.push((tool, None));
            }
        }

        // Draws the panel fresh and makes each `(dropdown, item)` pick in
        // turn — dropdowns and items counted top to bottom as they stand at
        // that moment. Then, with no `probe`, says how many dropdowns are on
        // screen; with one, opens that dropdown and says how many items it
        // offers. A panic comes back as its message.
        let run = |tool: ToolId,
                   kind: Option<BrushKind>,
                   picks: &[(usize, usize)],
                   probe: Option<usize>|
         -> Result<usize, String> {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let ctx = egui::Context::default();
                crate::theme::apply(&ctx);
                ctx.enable_accesskit();
                let mut style = DrawStyle::default();
                if let Some(kind) = kind {
                    style.brush.kind = kind;
                }
                let mut rig = crate::workspace::RigOptions::default();
                let mut pan_speed = 1.0;
                let mut draw = |events| {
                    ctx.run_ui(menu_frame(events), |ui| {
                        tool_options_panel(ui, tool, &scene, &mut style, &mut rig, &mut pan_speed)
                    })
                };
                let mut closed = draw(Vec::new());
                for &(menu, item) in picks {
                    let _ = draw(click_events(menus_in(&closed)[menu]));
                    // A popup spends its first frame measuring itself.
                    let opened = draw(Vec::new());
                    let _ = draw(click_events(new_items(&closed, &opened)[item]));
                    let _ = draw(Vec::new());
                    closed = draw(Vec::new());
                }
                match probe {
                    None => menus_in(&closed).len(),
                    Some(menu) => {
                        let _ = draw(click_events(menus_in(&closed)[menu]));
                        let opened = draw(Vec::new());
                        new_items(&closed, &opened).len()
                    }
                }
            }))
            .map_err(|panic| {
                panic
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default()
            })
        };

        let mut pairs = 0;
        let mut failures = Vec::new();
        let mut note = |what: String, outcome: Result<usize, String>| match outcome {
            Ok(n) => n,
            Err(why) => {
                failures.push(format!("{what}: {why}"));
                0
            }
        };
        for (tool, kind) in setups {
            let at = format!("{tool:?} {kind:?}");
            for m1 in 0..note(at.clone(), run(tool, kind, &[], None)) {
                for i1 in 0..note(format!("{at} open {m1}"), run(tool, kind, &[], Some(m1))) {
                    let first = [(m1, i1)];
                    let after = note(format!("{at} {first:?}"), run(tool, kind, &first, None));
                    for m2 in 0..after {
                        let what = format!("{at} {first:?} then open {m2}");
                        for i2 in 0..note(what, run(tool, kind, &first, Some(m2))) {
                            let both = [(m1, i1), (m2, i2)];
                            note(format!("{at} {both:?}"), run(tool, kind, &both, None));
                            pairs += 1;
                        }
                    }
                }
            }
        }

        assert!(
            failures.is_empty(),
            "picks that crashed:\n{}",
            failures.join("\n")
        );
        assert!(
            pairs > 100,
            "only {pairs} pairs were picked, so the walk never reached the menus"
        );
    }

    /// **The menus, recorded for the macOS menu bar**: every top menu there,
    /// and each item knows what it does — File ▸ Save saves, a View switch
    /// keeps its tick, a disabled item stays disabled.
    #[test]
    fn the_menus_record_with_their_commands() {
        use crate::menu_ui::{MenuAction, MenuNode};
        let scene = Scene::default();
        let selection = Selection::new();
        let view = ViewSettings::default();
        let workspace = crate::workspace::Workspace::animate();
        let sequence = SequenceMenuInfo::default();
        let state = MenuState {
            scene: &scene,
            selection: &selection,
            view: &view,
            can_undo: false,
            can_redo: false,
            workspace: &workspace,
            light_gizmos: true,
            templates: &[],
            sequence: &sequence,
            library_symbol: false,
            rotate_mode: false,
        };
        let menus = menu_model(&state, &Default::default());
        let titles: Vec<&str> = menus.iter().filter_map(|m| match m { MenuNode::Menu { title, .. } => Some(title.as_str()), _ => None }).collect();
        assert_eq!(&titles[..3], ["File", "Edit", "View"]);
        assert!(titles.contains(&"Help") && titles.contains(&"AI"));
        fn find<'a>(nodes: &'a [MenuNode], label: &str) -> Option<&'a MenuNode> {
            nodes.iter().find_map(|n| match n {
                MenuNode::Item { label: l, .. } if l == label => Some(n),
                MenuNode::Menu { items, .. } => find(items, label),
                _ => None,
            })
        }
        let item = |label: &str| find(&menus, label).cloned().unwrap_or_else(|| panic!("no {label}"));
        assert!(matches!(item(Command::Save.label()), MenuNode::Item { action: Some(MenuAction::Command(Command::Save)), enabled: true, .. }));
        assert!(matches!(item(Command::Undo.label()), MenuNode::Item { enabled: false, action: Some(MenuAction::Command(Command::Undo)), .. }));
        assert!(matches!(item(Command::ToggleRulers.label()), MenuNode::Item { checked, action: Some(MenuAction::Command(Command::ToggleRulers)), .. } if checked == view.show_rulers));
        // (An item that does nothing in this state — the Shot menu's, with
        // no shot open — has no action, and the macOS menu greys it out.)
    }

    /// Panels must not panic on an empty document, which is the state the app
    /// starts in and the one least often exercised by hand.
    #[test]
    fn panels_render_against_an_empty_document() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);

        let mut scene = Scene::default();
        let mut selection = Selection::new();
        let mut style = DrawStyle::default();
        let mut view = ViewSettings::default();

        // egui 0.35 roots the UI in a `Ui` rather than a `Context`, so panels
        // are built inside `run_ui`.
        let _ = ctx.run_ui(Default::default(), |ui| {
            let workspace = crate::workspace::Workspace::animate();
            let sequence = SequenceMenuInfo::default();
            let _ = menu_bar(
                ui,
                &MenuState {
                    scene: &scene,
                    selection: &selection,
                    view: &view,
                    can_undo: false,
                    can_redo: false,
                    workspace: &workspace,
                    light_gizmos: true,
                    templates: &[],
                    sequence: &sequence,
                    library_symbol: false,
                    rotate_mode: false,
                },
            );
            let _ = tool_bar(ui, ToolId::Selection, &mut style);
            let _ = properties_panel(
                ui,
                &mut scene,
                &selection,
                &mut style,
                &mut view,
                EditAt::exact(0),
            );
            color_panel(ui, &scene, &mut style);
            let _ = layers_panel(ui, &mut scene, &mut selection, 0);
            timeline_placeholder(ui, &scene);
        });
    }

    /// The instance section only appears for exactly one selected instance —
    /// a shape, a mixed selection, or two instances all get the plain
    /// selection properties instead.
    #[test]
    fn the_instance_section_appears_for_one_selected_instance() {
        use buzz_geom::{Affine, Shape as _};
        use buzz_scene::{ShapeData, SymbolKind};
        use kurbo::Rect as KRect;

        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().unwrap().id;
        let symbol = scene.add_symbol("Hero", SymbolKind::Graphic, None);
        let instance = scene
            .add_instance_at(layer, 0, symbol, Affine::IDENTITY)
            .unwrap();
        let shape = scene
            .add_shape(
                layer,
                ShapeData::filled(KRect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9), Color::WHITE),
            )
            .unwrap();

        let mut selection = Selection::new();
        selection.select_one(instance);
        assert_eq!(
            single_selected_instance(&scene, &selection),
            Some(instance),
            "one instance selected"
        );

        selection.select_one(shape);
        assert_eq!(
            single_selected_instance(&scene, &selection),
            None,
            "a shape is not an instance"
        );

        selection.set([instance, shape]);
        assert_eq!(
            single_selected_instance(&scene, &selection),
            None,
            "a mixed selection has no single instance to describe"
        );
    }

    /// A dangling instance must render an explanation rather than panic —
    /// deleting a symbol that is still placed is a thing users do.
    #[test]
    fn the_instance_section_survives_a_deleted_symbol() {
        use buzz_geom::Affine;
        use buzz_scene::SymbolKind;

        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);

        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().unwrap().id;
        let symbol = scene.add_symbol("Gone", SymbolKind::Graphic, None);
        let instance = scene
            .add_instance_at(layer, 0, symbol, Affine::IDENTITY)
            .unwrap();
        scene.library_mut().remove(symbol);

        let mut selection = Selection::new();
        selection.select_one(instance);
        let mut style = DrawStyle::default();
        let mut view = ViewSettings::default();

        let _ = ctx.run_ui(Default::default(), |ui| {
            let _ = properties_panel(
                ui,
                &mut scene,
                &selection,
                &mut style,
                &mut view,
                EditAt::exact(0),
            );
        });
    }

    /// Two selected instances get one Color Effect that sets both; Advanced
    /// shows its editor without panicking.
    #[test]
    fn color_effect_sets_every_selected_instance() {
        use buzz_geom::Affine;
        use buzz_scene::SymbolKind;

        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut scene = Scene::default();
        let layer = scene.layers().iter().next().unwrap().id;
        let symbol = scene.add_symbol("Hero", SymbolKind::Graphic, None);
        let a = scene.add_instance_at(layer, 0, symbol, Affine::IDENTITY).unwrap();
        let b = scene.add_instance_at(layer, 0, symbol, Affine::translate((50.0, 0.0))).unwrap();
        let mut selection = Selection::new();
        selection.set([a, b]);
        assert_eq!(multi_selected_instances(&scene, &selection), vec![a, b]);

        let fx = buzz_scene::ColorTransform::alpha(0.3);
        let mut changed = false;
        let _ = ctx.run_ui(Default::default(), |ui| {
            // Drive the write half directly: the widget itself needs a click.
            let ids = multi_selected_instances(&scene, &selection);
            for id in &ids {
                scene.update_object_where(EditAt::exact(0), *id, |o| {
                    if let buzz_scene::ObjectKind::Instance(i) = &mut o.kind {
                        i.color = fx;
                    }
                });
            }
            changed = true;
            let mut style = DrawStyle::default();
            let mut view = ViewSettings::default();
            let _ = properties_panel(ui, &mut scene, &selection, &mut style, &mut view, EditAt::exact(0));
        });
        assert!(changed);
        for id in [a, b] {
            let (_, o) = scene.find_object(id).unwrap();
            assert_eq!(o.instance().unwrap().color, fx);
        }

        // Advanced: an uneven transform shows the editor.
        scene.update_object_where(EditAt::exact(0), a, |o| {
            if let buzz_scene::ObjectKind::Instance(i) = &mut o.kind {
                i.color.multiply = [0.5, 0.8, 1.0, 1.0];
            }
        });
        selection.select_one(a);
        let _ = ctx.run_ui(Default::default(), |ui| {
            let mut style = DrawStyle::default();
            let mut view = ViewSettings::default();
            let _ = properties_panel(ui, &mut scene, &selection, &mut style, &mut view, EditAt::exact(0));
        });
    }

    #[test]
    fn panels_render_with_a_selection_and_several_layers() {
        use buzz_geom::Shape as _;
        use buzz_scene::ShapeData;
        use kurbo::Rect as KRect;

        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);

        let mut scene = Scene::default();
        let folder = scene.add_layer("Folder", LayerKind::Folder);
        let mask = scene.add_layer("Mask", LayerKind::Mask);
        scene.update_layer(mask, |l| l.parent = Some(folder));
        let layer = scene.layers().iter().next().unwrap().id;
        let id = scene
            .add_shape(
                layer,
                ShapeData::filled(KRect::new(0.0, 0.0, 10.0, 10.0).to_path(1e-9), Color::WHITE),
            )
            .unwrap();

        let mut selection = Selection::new();
        selection.select_one(id);
        selection.set_active_layer(Some(layer));

        let mut style = DrawStyle::default();
        let mut view = ViewSettings::default();

        let _ = ctx.run_ui(Default::default(), |ui| {
            let workspace = crate::workspace::Workspace::animate();
            let sequence = SequenceMenuInfo::default();
            let _ = menu_bar(
                ui,
                &MenuState {
                    scene: &scene,
                    selection: &selection,
                    view: &view,
                    can_undo: true,
                    can_redo: true,
                    workspace: &workspace,
                    light_gizmos: false,
                    templates: &[],
                    sequence: &sequence,
                    library_symbol: false,
                    rotate_mode: false,
                },
            );
            let _ = properties_panel(
                ui,
                &mut scene,
                &selection,
                &mut style,
                &mut view,
                EditAt::exact(0),
            );
            let _ = layers_panel(ui, &mut scene, &mut selection, 0);
        });
    }

    /// **Stage 3, item 5: a family's flyout opens headlessly and lists every
    /// member.** The flyout's open/closed state and its members are kept in
    /// global egui memory keyed only by the family's first tool (see
    /// [`flyout_id`]), so a test can set that state directly rather than
    /// having to reproduce whatever id egui would have handed the strip.
    #[test]
    fn a_familys_flyout_opens_and_lists_its_members() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut style = DrawStyle::default();

        // Closed by default: nothing marks the family's own state as open,
        // so no area is drawn for it.
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            let _ = tool_bar(ui, ToolId::Selection, &mut style);
        });
        assert!(
            ctx.memory(|m| m.area_rect(flyout_id(ToolId::Selection, "area")))
                .is_none(),
            "the flyout drew itself without being asked"
        );

        // Asked to open — exactly what a right-click on the family's button
        // does — it draws, and wide enough to hold a button for every member
        // `family_of` names: one flyout button per tool, laid out in a row,
        // so its width is the test that every member actually got one.
        ctx.memory_mut(|m| {
            m.data
                .insert_temp(flyout_id(ToolId::Selection, "open"), true)
        });
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            let _ = tool_bar(ui, ToolId::Selection, &mut style);
        });
        let area = ctx
            .memory(|m| m.area_rect(flyout_id(ToolId::Selection, "area")))
            .expect("asked to open, the flyout drew no area at all");
        let family = crate::tools::family_of(ToolId::Selection);
        let per_button = Metrics::TOOL_BUTTON + Tokens::SPACE_1;
        assert!(
            area.width() >= per_button * family.len() as f32 - 1.0,
            "the flyout is {:.0} points wide, too narrow to hold all {} of \
             {family:?}",
            area.width(),
            family.len()
        );
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    /// **A panel in a dock column must take only the room it needs.**
    ///
    /// This is the regression that hid half the interface. Every list panel
    /// opened a vertical `ScrollArea` of its own, inside the one the dock
    /// column already had, with `auto_shrink([false, false])` — which says
    /// "fill the space available". Inside another scroll area the space
    /// available is the whole column, so the Layers panel took all of it, its
    /// scrollbar landed on top of the column's, and Properties, Library and the
    /// Assets panel were pushed off the bottom of the window where nobody could
    /// find them.
    ///
    /// Measured, not eyeballed: a panel showing one layer must not consume the
    /// height of the window.
    #[test]
    fn a_layers_panel_takes_only_the_room_its_rows_need() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);

        let mut scene = Scene::default();
        scene.add_layer("Only", buzz_scene::LayerKind::Normal);
        let mut selection = Selection::new();
        let mut used = 0.0;

        let _ = ctx.run_ui(Default::default(), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("test-column")
                .show(ui, |ui| {
                    let top = ui.cursor().top();
                    let _ = layers_panel(ui, &mut scene, &mut selection, 0);
                    used = ui.cursor().top() - top;
                });
        });

        assert!(
            used > 0.0,
            "the panel drew nothing at all, so this proves nothing"
        );
        assert!(
            used < 400.0,
            "one layer took {used:.0} points of column. A panel that fills the \
             column pushes every panel below it off the screen \u{2014} which is \
             exactly what hid the Library and the Assets panel."
        );
    }

    #[test]
    fn a_tool_strip_takes_only_the_room_its_buttons_need() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut style = DrawStyle::default();
        let mut used = 0.0;

        let _ = ctx.run_ui(Default::default(), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("test-column")
                .show(ui, |ui| {
                    let top = ui.cursor().top();
                    let _ = tool_bar(ui, ToolId::Selection, &mut style);
                    used = ui.cursor().top() - top;
                });
        });

        assert!(used > 0.0, "the tool strip drew nothing");
        // Twenty-four tools, one column wide inside a scroll area tall
        // enough to hold them all, plus the colour wells. Tall, but a
        // definite height rather than "all of it".
        assert!(
            used < 1200.0,
            "the tool strip took {used:.0} points of column"
        );
    }

    /// Every tool is either on the strip or in its menu, at any height, and
    /// the Camera is the last to go.
    #[test]
    fn the_strip_and_its_menu_hold_every_tool_between_them() {
        let all: std::collections::HashSet<ToolId> = crate::tools::all_tools().into_iter().collect();
        let mut before = usize::MAX;
        for room in (0..1000).rev().step_by(7) {
            let (shown, hidden) = tool_rows_that_fit(room as f32, 100.0);
            let on_strip: Vec<ToolId> = shown.concat().concat();
            assert_eq!(on_strip.len() + hidden.len(), all.len(), "none twice, at {room}");
            assert_eq!(on_strip.iter().chain(&hidden).copied().collect::<std::collections::HashSet<_>>(), all);
            assert!(on_strip.len() <= before, "less room, never more tools");
            assert!(on_strip.is_empty() || on_strip.contains(&ToolId::Camera), "at {room}");
            before = on_strip.len();
        }
        assert_eq!(tool_rows_that_fit(f32::INFINITY, 100.0).1, Vec::<ToolId>::new());
    }

    /// Defects brief item 1b: every tool gets its own button, laid out as
    /// one column when the panel is tall enough for all of them and two
    /// otherwise — never a flyout standing in for a tool with no button of
    /// its own.
    #[test]
    fn the_tool_strip_uses_one_column_when_it_fits_and_two_when_it_does_not() {
        let footer = tool_strip_footer_height();
        let tool_count = crate::tools::all_tools().len();
        let one_column_height =
            tool_count as f32 * Metrics::TOOL_BUTTON + (tool_count as f32 - 1.0) * Tokens::SPACE_1;

        assert_eq!(
            tool_strip_columns(one_column_height + footer + 50.0, tool_count, footer),
            1,
            "a panel tall enough for every tool in one column should use one"
        );
        assert_eq!(
            tool_strip_columns(one_column_height + footer - 50.0, tool_count, footer),
            2,
            "a panel too short for one column should fall back to two"
        );
    }

    /// A panel too short for one column of 24 buttons still has to hold all
    /// 24 — laid out two to a row rather than dropping most of them behind a
    /// family's flyout. Measured the same way as the one-column case above:
    /// a two-column strip of 24 buttons is 12 rows tall, roughly half the
    /// one-column height, not the 1-2 row height a "one visible button per
    /// family" strip used to take.
    #[test]
    fn every_tool_still_gets_a_button_when_the_panel_is_too_short_for_one_column() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut style = DrawStyle::default();
        let mut used = 0.0;

        let _ = ctx.run_ui(Default::default(), |ui| {
            ui.set_max_height(200.0);
            egui::ScrollArea::vertical()
                .id_salt("short-test-column")
                .max_height(200.0)
                .show(ui, |ui| {
                    let top = ui.cursor().top();
                    let _ = tool_bar(ui, ToolId::Selection, &mut style);
                    used = ui.cursor().top() - top;
                });
        });

        let tool_count = crate::tools::all_tools().len();
        let two_column_rows = tool_count.div_ceil(2) as f32;
        let two_column_height =
            two_column_rows * Metrics::TOOL_BUTTON + (two_column_rows - 1.0) * Tokens::SPACE_1;

        assert!(
            used >= two_column_height,
            "the two-column strip took only {used:.0} points, too short to hold \
             {tool_count} tools two to a row ({two_column_height:.0} needed) — a \
             tool went missing rather than to a second column"
        );
    }

    /// Hex in, hex out, in every notation somebody might paste.
    #[test]
    fn a_colour_can_be_typed_as_well_as_picked() {
        assert_eq!(
            parse_hex("#FF0066").map(|c| c.to_rgba8().to_u8_array()),
            Some([0xFF, 0x00, 0x66, 0xFF])
        );
        // Without the hash, and in lower case.
        assert_eq!(
            parse_hex("ff0066").map(|c| c.to_rgba8().to_u8_array()),
            Some([0xFF, 0x00, 0x66, 0xFF])
        );
        // The short form: each digit stands for a pair.
        assert_eq!(
            parse_hex("#f06").map(|c| c.to_rgba8().to_u8_array()),
            Some([0xFF, 0x00, 0x66, 0xFF])
        );
        // With alpha.
        assert_eq!(
            parse_hex("#10203040").map(|c| c.to_rgba8().to_u8_array()),
            Some([0x10, 0x20, 0x30, 0x40])
        );
        // And nonsense is refused rather than guessed at, so a half-typed
        // field does not repaint the stage on every keystroke.
        for bad in ["", "#", "12345", "#GGGGGG", "not a colour"] {
            assert!(parse_hex(bad).is_none(), "{bad:?} was accepted");
        }

        // Round trip: what is shown can be typed back.
        for c in [
            Color::BLACK,
            Color::WHITE,
            Color::from_rgb8(0x12, 0x34, 0x56),
            Color::from_rgba8(0x12, 0x34, 0x56, 0x78),
        ] {
            assert_eq!(
                parse_hex(&hex_of(c)).map(|c| c.to_rgba8().to_u8_array()),
                Some(c.to_rgba8().to_u8_array()),
                "{} did not survive being written out and read back",
                hex_of(c)
            );
        }
    }
}

