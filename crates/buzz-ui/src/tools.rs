//! The tool set, its shortcuts, and how the toolbar is grouped.
//!
//! This module is the *catalogue*: what tools exist, what they are called, what
//! key selects them, and how they group in the toolbar. The behaviour lives in
//! `buzz-app`, so the shortcut map can be tested without a window.
//!
//! Letters follow Animate exactly. Muscle memory is the whole point — a user
//! who presses `V` expects the Selection tool, and getting that wrong is worse
//! than having fewer tools.

use egui::Key;

/// Every tool in the toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ToolId {
    Selection,
    Subselection,
    /// Freehand region select — and, on artwork, a freehand cut.
    Lasso,
    /// Click a colour and take everything like it.
    MagicWand,
    FreeTransform,
    GradientTransform,
    Pen,
    Text,
    Line,
    Rectangle,
    Oval,
    PolyStar,
    Pencil,
    Brush,
    Bone,
    /// Animate's Asset Warp: handles dropped on artwork, dragged to deform it.
    AssetWarp,
    /// Draw a curve; the selected object is baked travelling along it.
    MotionPath,
    PaintBucket,
    InkBottle,
    Eyedropper,
    Eraser,
    Camera,
    Hand,
    Zoom,
}

/// Whether a tool is usable yet.
///
/// Shown honestly in the toolbar. A tool that looks available but silently does
/// nothing is worse than one that says it is not ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolStatus {
    Ready,
    /// Arrives in a later phase; the tooltip says which.
    Planned(&'static str),
}

impl ToolId {
    /// Name as shown in the tooltip.
    pub fn name(self) -> &'static str {
        use ToolId::*;
        match self {
            Selection => "Selection",
            Subselection => "Subselection",
            Lasso => "Lasso",
            MagicWand => "Magic Wand",
            FreeTransform => "Free Transform",
            GradientTransform => "Gradient Transform",
            Pen => "Pen",
            Text => "Text",
            Line => "Line",
            Rectangle => "Rectangle",
            Oval => "Oval",
            PolyStar => "PolyStar",
            Pencil => "Pencil",
            Brush => "Brush",
            Bone => "Bone",
            AssetWarp => "Asset Warp",
            MotionPath => "Motion Path",
            PaintBucket => "Paint Bucket",
            InkBottle => "Ink Bottle",
            Eyedropper => "Eyedropper",
            Eraser => "Eraser",
            Camera => "Camera",
            Hand => "Hand",
            Zoom => "Zoom",
        }
    }

    /// Animate's single-letter shortcut.
    pub fn shortcut(self) -> Option<Key> {
        use ToolId::*;
        match self {
            Selection => Some(Key::V),
            Subselection => Some(Key::A),
            Lasso => Some(Key::L),
            // Animate has no letter for the Magic Wand — it is a mode of the
            // Lasso there, not a tool. Here it is its own tool and takes the
            // free letter next to it. Recorded in PROGRESS.md §7.
            MagicWand => Some(Key::G),
            FreeTransform => Some(Key::Q),
            Pen => Some(Key::P),
            Text => Some(Key::T),
            Line => Some(Key::N),
            Rectangle => Some(Key::R),
            Oval => Some(Key::O),
            Pencil => Some(Key::Y),
            Brush => Some(Key::B),
            Bone => Some(Key::M),
            // Animate's own letter for Asset Warp.
            AssetWarp => Some(Key::W),
            // Animate has no motion-path tool; J is free and next to nothing
            // that would be confused with it.
            MotionPath => Some(Key::J),
            PaintBucket => Some(Key::K),
            InkBottle => Some(Key::S),
            Eyedropper => Some(Key::I),
            Eraser => Some(Key::E),
            Camera => Some(Key::C),
            Hand => Some(Key::H),
            Zoom => Some(Key::Z),
            // Animate leaves these two without a letter.
            GradientTransform | PolyStar => None,
        }
    }

    /// The button's glyph.
    ///
    /// # Why these are letters
    ///
    /// Adobe's tool icons cannot be used, and egui's bundled fonts cover only a
    /// scattering of the symbols a tool palette wants — measured on the real
    /// window, `▭ ◯ ╱ ➤ ⇱ ⤢ ✒ ▨` all rendered as empty boxes, which is worse
    /// than no icon at all.
    ///
    /// So each button shows its **shortcut letter**. It always renders, and it
    /// teaches the keyboard shortcut every time the user looks at the palette.
    /// The two tools Animate leaves without a letter use symbols confirmed to
    /// render. Full names are in the tooltip.
    pub fn glyph(self) -> &'static str {
        use ToolId::*;
        match self {
            Selection => "V",
            Subselection => "A",
            Lasso => "L",
            MagicWand => "G",
            FreeTransform => "Q",
            // No shortcut in Animate; both of these render correctly.
            GradientTransform => "◑",
            PolyStar => "☆",
            Pen => "P",
            Text => "T",
            Line => "N",
            Rectangle => "R",
            Oval => "O",
            Pencil => "Y",
            Brush => "B",
            Bone => "M",
            AssetWarp => "W",
            MotionPath => "J",
            PaintBucket => "K",
            InkBottle => "S",
            Eyedropper => "I",
            Eraser => "E",
            Camera => "C",
            Hand => "H",
            Zoom => "Z",
        }
    }

    /// Is this tool implemented?
    pub fn status(self) -> ToolStatus {
        use ToolId::*;
        match self {
            Selection | Subselection | Lasso | MagicWand | FreeTransform | Line | Rectangle
            | Oval | PolyStar | Pencil | Brush | Eraser | PaintBucket | InkBottle | Eyedropper
            | Hand | Zoom | Pen | Camera | Bone | AssetWarp | MotionPath | GradientTransform
            | Text => ToolStatus::Ready,
        }
    }

    pub fn is_ready(self) -> bool {
        matches!(self.status(), ToolStatus::Ready)
    }

    /// Does this tool draw a new shape, rather than edit existing ones?
    pub fn is_drawing_tool(self) -> bool {
        use ToolId::*;
        matches!(
            self,
            Line | Rectangle | Oval | PolyStar | Pencil | Brush | Pen
        )
    }

    /// Does the tool navigate rather than modify the document?
    ///
    /// Navigation tools stay usable on a locked layer.
    pub fn is_navigation(self) -> bool {
        matches!(self, ToolId::Hand | ToolId::Zoom)
    }

    /// Does the tool edit the camera rather than artwork?
    ///
    /// The camera belongs to the document, so this is *not* navigation even
    /// though it looks like panning: moving it changes the exported result.
    pub fn is_camera(self) -> bool {
        matches!(self, ToolId::Camera)
    }
}

/// Toolbar groups, separated by a divider, following Animate's arrangement.
pub const TOOL_GROUPS: &[&[ToolId]] = &[
    &[
        ToolId::Selection,
        ToolId::Subselection,
        ToolId::FreeTransform,
        ToolId::GradientTransform,
    ],
    &[ToolId::Lasso, ToolId::MagicWand],
    &[ToolId::Pen, ToolId::Text],
    &[
        ToolId::Line,
        ToolId::Rectangle,
        ToolId::Oval,
        ToolId::PolyStar,
    ],
    &[ToolId::Pencil, ToolId::Brush],
    &[ToolId::Bone, ToolId::AssetWarp, ToolId::MotionPath],
    &[
        ToolId::PaintBucket,
        ToolId::InkBottle,
        ToolId::Eyedropper,
        ToolId::Eraser,
    ],
    &[ToolId::Camera, ToolId::Hand, ToolId::Zoom],
];

/// **The tool column, as Animate groups it: related tools side by side on
/// one line** — Selection with Subselection, the shapes together, the fill
/// tools together — in sections split by a divider, three to a line at most
/// so the column stays narrow. It used to be one tool to a line, two dozen
/// lines long. Every tool is on exactly one line (see
/// `every_tool_has_one_place_in_the_rows`).
pub const TOOL_ROWS: &[&[&[ToolId]]] = &[
    &[
        &[ToolId::Selection, ToolId::Subselection],
        &[ToolId::FreeTransform, ToolId::GradientTransform],
        &[ToolId::Lasso, ToolId::MagicWand],
    ],
    &[
        &[ToolId::Brush, ToolId::Pencil, ToolId::Eraser],
        &[ToolId::Rectangle, ToolId::Oval, ToolId::PolyStar],
        &[ToolId::Line, ToolId::Pen, ToolId::Text],
    ],
    &[
        &[ToolId::PaintBucket, ToolId::InkBottle, ToolId::Eyedropper],
        &[ToolId::Bone, ToolId::AssetWarp, ToolId::MotionPath],
    ],
    &[&[ToolId::Hand, ToolId::Zoom], &[ToolId::Camera]],
];

/// Every tool, in toolbar order.
pub fn all_tools() -> Vec<ToolId> {
    TOOL_GROUPS.iter().flat_map(|g| g.iter().copied()).collect()
}

/// **Tool families, for the flyout tool strip** — Stage 3, item 2 of
/// `docs/WORKSPACE_DESIGN_PLAN.md`.
///
/// One button per family: it shows the family's last-used tool, and a family
/// of more than one member gets a small corner triangle and a flyout (opened
/// by a right-click or a press-and-hold) listing the rest. A tool's shortcut
/// still selects it directly whether or not its flyout has ever been opened
/// — a keyboard user never needs to know the families exist.
///
/// Distinct from [`TOOL_GROUPS`], which is the older, plain grid grouping and
/// stays as it is: this is additive, not a replacement, so nothing that
/// already reads `TOOL_GROUPS` has to change.
pub const TOOL_FAMILIES: &[&[ToolId]] = &[
    // Animate's arrow tools plus the two region-select tools, which pick by
    // drawing a shape rather than by clicking an object.
    &[
        ToolId::Selection,
        ToolId::Subselection,
        ToolId::Lasso,
        ToolId::MagicWand,
    ],
    &[ToolId::FreeTransform, ToolId::GradientTransform],
    &[ToolId::Pen, ToolId::Text],
    &[ToolId::Rectangle, ToolId::Oval, ToolId::PolyStar, ToolId::Line],
    &[ToolId::Brush, ToolId::Pencil, ToolId::Eraser],
    &[ToolId::PaintBucket, ToolId::InkBottle, ToolId::Eyedropper],
    // A family of one: still drawn as a plain button, no triangle, no flyout.
    &[ToolId::Camera],
    &[ToolId::Bone, ToolId::AssetWarp, ToolId::MotionPath],
    &[ToolId::Hand, ToolId::Zoom],
];

/// The family a tool belongs to. Every `ToolId` is in exactly one — see
/// `every_tool_is_in_exactly_one_family`.
pub fn family_of(tool: ToolId) -> &'static [ToolId] {
    TOOL_FAMILIES
        .iter()
        .copied()
        .find(|family| family.contains(&tool))
        .expect("every tool is in a family — see every_tool_is_in_exactly_one_family")
}

/// Which tool a bare letter selects.
pub fn tool_for_key(key: Key) -> Option<ToolId> {
    all_tools().into_iter().find(|t| t.shortcut() == Some(key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_tool_has_one_place_in_the_rows() {
        let mut placed: Vec<ToolId> = TOOL_ROWS.iter().flat_map(|s| s.iter()).flat_map(|r| r.iter().copied()).collect();
        assert!(TOOL_ROWS.iter().flat_map(|s| s.iter()).all(|r| r.len() <= 3), "three to a line at most");
        let mut all = all_tools();
        placed.sort_by_key(|t| format!("{t:?}"));
        all.sort_by_key(|t| format!("{t:?}"));
        assert_eq!(placed, all);
    }

    #[test]
    fn the_toolbar_contains_every_tool_exactly_once() {
        let tools = all_tools();
        let unique: HashSet<ToolId> = tools.iter().copied().collect();
        assert_eq!(
            tools.len(),
            unique.len(),
            "a tool appears in more than one group"
        );
        // 21 through Phase 5, plus Asset Warp when rigging landed in Phase 7,
        // plus the Lasso and the Magic Wand once bitmaps arrived and there was
        // something for them to cut, plus the Motion Path tool.
        assert_eq!(tools.len(), 24, "unexpected tool count");
    }

    /// **Two *object* selection tools, and only two.** Animate's first group is
    /// Selection and Subselection with the two transform tools, and that is
    /// what this one is.
    ///
    /// The Lasso and the Magic Wand sit in their own group, deliberately. They
    /// do not pick objects: they mark out a *region* and cut artwork along it.
    /// Putting them beside Selection would suggest a third and fourth way to
    /// click on a thing, which is exactly the confusion the two-tool rule was
    /// there to prevent.
    #[test]
    fn there_are_exactly_two_selection_tools() {
        let selection: Vec<ToolId> = all_tools()
            .into_iter()
            .filter(|t| matches!(t, ToolId::Selection | ToolId::Subselection))
            .collect();
        assert_eq!(selection.len(), 2);

        // And the first group is those two plus the transform tools, which is
        // what Animate's first group is.
        assert_eq!(
            TOOL_GROUPS[0],
            &[
                ToolId::Selection,
                ToolId::Subselection,
                ToolId::FreeTransform,
                ToolId::GradientTransform,
            ]
        );
    }

    /// Every tool in the palette does something now that Text places vector
    /// type. A greyed-out promise is worse than a missing tool, so there are no
    /// inert tools left at all.
    #[test]
    fn no_tool_is_still_inert() {
        let waiting: Vec<ToolId> = all_tools().into_iter().filter(|t| !t.is_ready()).collect();
        assert!(waiting.is_empty(), "unexpected inert tools: {waiting:?}");
    }

    /// Muscle memory: these letters must do what an Animate user expects.
    #[test]
    fn letter_shortcuts_match_animate() {
        let cases = [
            (Key::V, ToolId::Selection),
            (Key::A, ToolId::Subselection),
            (Key::L, ToolId::Lasso),
            (Key::Q, ToolId::FreeTransform),
            (Key::P, ToolId::Pen),
            (Key::T, ToolId::Text),
            (Key::N, ToolId::Line),
            (Key::R, ToolId::Rectangle),
            (Key::O, ToolId::Oval),
            (Key::Y, ToolId::Pencil),
            (Key::B, ToolId::Brush),
            (Key::M, ToolId::Bone),
            (Key::W, ToolId::AssetWarp),
            (Key::K, ToolId::PaintBucket),
            (Key::S, ToolId::InkBottle),
            (Key::I, ToolId::Eyedropper),
            (Key::E, ToolId::Eraser),
            (Key::C, ToolId::Camera),
            (Key::H, ToolId::Hand),
            (Key::Z, ToolId::Zoom),
        ];
        for (key, expected) in cases {
            assert_eq!(
                tool_for_key(key),
                Some(expected),
                "{key:?} should select {expected:?}"
            );
        }
    }

    #[test]
    fn no_two_tools_share_a_letter() {
        let mut seen: HashSet<Key> = HashSet::new();
        for tool in all_tools() {
            if let Some(key) = tool.shortcut() {
                assert!(seen.insert(key), "{key:?} is bound by two tools");
            }
        }
    }

    #[test]
    fn every_tool_has_a_name_and_a_glyph() {
        for tool in all_tools() {
            assert!(!tool.name().is_empty(), "{tool:?} has no name");
            assert!(!tool.glyph().is_empty(), "{tool:?} has no glyph");
        }
    }

    /// The glyph must be the shortcut letter wherever there is one, so the
    /// palette teaches the keyboard. Regression guard for the empty-box
    /// symbols this replaced.
    #[test]
    fn glyphs_show_the_shortcut_letter() {
        for tool in all_tools() {
            let Some(key) = tool.shortcut() else { continue };
            assert_eq!(
                tool.glyph(),
                key.name(),
                "{tool:?} should show its shortcut letter"
            );
        }
    }

    /// The tools that arrived across the phases are all ready, Text now among
    /// them.
    #[test]
    fn the_implemented_tools_are_ready() {
        assert!(ToolId::Selection.is_ready());
        assert!(ToolId::Rectangle.is_ready());
        assert!(ToolId::Camera.is_ready(), "the camera arrived in Phase 3");
        assert!(ToolId::Bone.is_ready(), "rigging arrived in Phase 7");
        assert!(ToolId::AssetWarp.is_ready(), "and so did the warp");
        assert!(ToolId::Text.is_ready(), "text places vector type now");
    }

    /// The camera edits the document, so it must not be classed as navigation
    /// — navigation tools are allowed on locked layers and are not undoable.
    #[test]
    fn the_camera_is_not_a_navigation_tool() {
        assert!(ToolId::Camera.is_camera());
        assert!(!ToolId::Camera.is_navigation());
        assert!(!ToolId::Hand.is_camera());
    }

    #[test]
    fn most_of_the_toolbar_is_usable() {
        let ready = all_tools().iter().filter(|t| t.is_ready()).count();
        assert!(
            ready >= 15,
            "only {ready} of {} tools are ready",
            all_tools().len()
        );
    }

    /// Stage 3, item 5: every tool is in exactly one family, and every family
    /// member is still reachable by its own shortcut whether or not the
    /// flyout that holds it has ever been opened.
    #[test]
    fn every_tool_is_in_exactly_one_family() {
        let mut seen: HashSet<ToolId> = HashSet::new();
        for family in TOOL_FAMILIES {
            for tool in family.iter().copied() {
                assert!(seen.insert(tool), "{tool:?} is in more than one family");
            }
        }
        for tool in all_tools() {
            assert!(
                seen.contains(&tool),
                "{tool:?} is not in any family at all"
            );
        }
        assert_eq!(
            seen.len(),
            all_tools().len(),
            "a family lists a tool that does not exist"
        );
    }

    #[test]
    fn family_of_finds_every_tool_and_agrees_with_the_table() {
        for family in TOOL_FAMILIES {
            for tool in family.iter().copied() {
                assert_eq!(
                    family_of(tool),
                    *family,
                    "{tool:?}'s family does not match the table it is listed in"
                );
            }
        }
    }

    /// A tool with a shortcut is reachable by it directly, regardless of
    /// which family's flyout it sits behind — the whole point of keeping the
    /// shortcut map separate from the flyout grouping.
    #[test]
    fn every_tool_with_a_shortcut_is_still_reachable_through_its_family() {
        for family in TOOL_FAMILIES {
            for tool in family.iter().copied() {
                if let Some(key) = tool.shortcut() {
                    assert_eq!(tool_for_key(key), Some(tool));
                }
            }
        }
    }

    #[test]
    fn drawing_and_navigation_tools_are_classified() {
        assert!(ToolId::Rectangle.is_drawing_tool());
        assert!(ToolId::Pencil.is_drawing_tool());
        assert!(!ToolId::Selection.is_drawing_tool());

        assert!(ToolId::Hand.is_navigation());
        assert!(ToolId::Zoom.is_navigation());
        assert!(!ToolId::Brush.is_navigation());
    }
}
