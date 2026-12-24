# Tool settings kept, bucket fills closed shapes, brush paint modes (2026-12-22)

User, 2026-12-22: "when I make some changes to brush or any tool setting save it so
that I do not need to change it next time, and have a button to reset it to
default. Also when I am drawing a closed path or shape and trying to colour it I
am not able to colour it unless I enable fill small gaps — closed paths shall be
filled normally. Also in brush tool and fluid tool make sure paint behind, paint
fills, paint normal, paint lines etc options work perfectly."

Backups of every file touched (with the user's uncommitted work):
`C:\Users\singh\AppData\Local\Temp\claude\s\306885671048\scratchpad\backup-2026-12-22\`.

## Findings (measured with a headless probe, `crates/buzz-app/tests/zz_probe_tools.rs`, temporary)

1. **Tool settings are never saved.** `Editor::new` (editor.rs ~1179) starts from
   `DrawStyle::default()`; only the brush tips and drawing modes come back, from
   the workspace. Every brush size, smoothing, taper, paint mode, gap size, eraser
   size… is lost on restart.
2. **Bucket on a hand-closed shape.** Clean closures fill at every Gap Size
   (pencil, Fluid/Normal brush, Rectangle/Oval without fill, four Lines, both
   drawing modes, zoom 50/100/300 %). A brush loop whose ends miss by **~1
   document unit** — invisible, the tapered tips just don't touch — does **not**
   fill at "Don't close gaps", which is the default (`GapSize` `#[default] None`).
   Animate's default is **Close Small Gaps**. The fill logic already prefers the
   closed area when there is one (`fill_region`: closed first, bridged only when
   the closed one is ≥8× bigger), so closing small gaps by default does not hurt
   closed shapes.
3. **Paint modes** (Fluid and Normal brush; both go through
   `ToolAction::PaintStroke` → `Editor::paint_brush_stroke` → `clip_for_paint_mode`):
   - Normal, Behind, Colour In: correct.
   - **Fills** only keeps *stroked* shapes clear. A line drawn with the brush is a
     fill, so Paint Fills paints straight over it (merge mode cuts the black line
     in two).
   - **Inside / Selection** in Object Drawing: the paint is clipped to the fill's
     path, so it covers the brush lines inside the shape and the inner half of
     the shape's own outline. Animate: "never paints lines".
   - **Preview ≠ commit** for Fills/Behind/Inside/Selection: the in-flight
     stroke (`Preview::Artwork`, drawn in `stage.rs` ~541) is drawn whole on top;
     the clip only happens on release, so the stroke visibly jumps.
   - Stamped/pattern brushes ignore paint mode (by design: the field's doc says
     so). The panel already shows the mode only for outlined brushes? — check, and
     hide it where it does nothing.
   - There is no "Paint lines" mode in Animate's brush (that is the Eraser's
     *Erase Lines*); nothing to add.

## Stages

### P1 — Tool settings saved and restored
- `DrawStyle` (buzz-ui/src/style.rs) gets `Serialize, Deserialize` with
  `#[serde(default)]` at struct level; nested types get serde derives where
  missing (`BrushSettings` + its enums, `PaintMode`, `PencilMode`, `EraserMode`,
  `FillKind`, `PolyStarStyle`, `SymmetrySettings`/`SymmetryMode`, `WandOptions`,
  effect/wave settings… — whatever the compiler asks for; `Default` on each
  struct so `#[serde(default)]` works).
- **Not saved** (`#[serde(skip)]`): `fill_texture_asset`, `fill_texture_copy`,
  `bucket_clear_once`, `brush.custom_stamp` (an `Arc` bitmap), and anything else
  that holds a document asset. `fill_kind == Texture` with no recipe asset is
  fine (the editor bakes the recipe itself); if it is not, load it as Solid.
- File: `tool_settings.json` beside `workspace.json`
  (`buzz_ui::workspace::workspace_path().with_file_name(...)`).
- Loaded in `Editor::new` **only when `buzz_ui::workspace` says this is the
  application** (the `IS_THE_APPLICATION` flag / its public getter), after the
  workspace brush tips and drawing modes are applied; a missing or unreadable
  file is defaults. Saved from the editor/app per-frame path when the saved part
  of the style changed, not while a pointer is down, at most every ~0.5 s, and
  once on exit. Tests never read or write the user's file.
- The saved and loaded forms go through one pair of functions
  (`ToolSettings::load_from(path)` / `save_to(path)` or `DrawStyle` helpers) so a
  test can round-trip a style through a scratch file.

### P2 — Reset to defaults
- A **"Reset to defaults"** button at the top of the Tool Options panel
  (`tool_options_panel`, panels.rs ~3224) for the current tool. It resets only
  that tool's fields to `DrawStyle::default()`'s; colours and the other tools
  are untouched:
  - Brush: `brush` (keep `custom_stamp`), `brush_zoom_size`, the brush entries
    of `drawing_modes`.
  - Pencil: `pencil_mode`, `pencil_smoothing`, `stroke_width`, `stroke_kind`, `hairline`.
  - Line / Pen / Ink Bottle: `stroke_width`, `stroke_kind`, `hairline`.
  - Rectangle / Oval / PolyStar: as Line, plus `rect_corner_radius` / `polystar`.
  - Eraser: `eraser_size`, `eraser_zoom_size`, `eraser_mode`.
  - Paint Bucket: `gap_size`, `bucket_colour_in`, `fill_texture_scale`, `fill_texture_rotation`.
  - Magic Wand: `wand`.
  - Others: no button.
- The workspace's brush tips / drawing modes follow the reset (the same
  `remember_*` path the panel already uses), so the reset survives a restart.
- Status line: "<Tool> settings reset to defaults".

### B1 — Bucket fills a closed shape at the default Gap Size
- `GapSize` default → `Small` (Animate's "Close Small Gaps").
- Check that the 1-unit brush loop from finding 2 fills by default, and that an
  open C-shape (70-unit opening) still does not.

### M1 — Paint Fills / Inside / Selection keep every line clear
- In `clip_for_paint_mode` (editor.rs ~22948), "the lines" = the outlined ink of
  every stroked shape (as now) **plus line-art fills** (`is_line_art(s,
  layer_ink(objects))` — the same test Colour In uses; dark ink lines drawn with
  the brush or traced). Shapes inside groups count too (walk groups like
  `collect_bucket_boundaries`).
- Fills: stroke minus lines (as now, with line art added).
- Inside / Selection: stroke ∩ target/selected fills, **minus lines**.
- Behind, Normal, Colour In unchanged.

### M2 — The preview shows the paint mode (preview == commit)
- When a Brush stroke with an outlined kind and mode Fills/Behind/Inside/
  Selection starts (`pointer_down_at`), the editor works out once and keeps, in
  **edit space** (the preview's space: layer paths through the inverse of
  `seen_to_layer`), a `PaintModeClip`: the region the stroke may show in (Inside/
  Selection: target/selected fills) and the region it is hidden by (Fills: the
  lines; Behind: every visible shape on the layer; Inside/Selection: the lines).
  No booleans: paths are collected only. Cleared on pointer up / cancel.
- `stage.rs` `Preview::Artwork` drawing wraps the placements in
  `push_clip(show)` … `pop_isolation()` and `push_inverse_clip(bounds)` …
  `pop_inverse_clip(hide)` when a clip is set. Normal and Colour In unchanged.
- Paint Inside on empty stage = Behind, in the preview too.

## Verification (Opus)
- Probe re-run: B1 1-unit brush loop fills by default; open C-shape doesn't.
- Probe re-run: each paint mode × Fluid/Normal × merge/object — Fills/Inside/
  Selection leave the black brush line and the rect outline whole.
- Preview check: in a headless test, the stage clip is set during a Fills stroke
  and gone after release.
- P1: round-trip a changed style through a scratch file; a real-app check that
  `tool_settings.json` appears after a change and is read on the next start.
- Full suites (buzz-ui, buzz-scene, buzz-app lib + tests in batches, the rest),
  with `BUZZANIMATE_RECOVERY` set to scratch; compare failures with a baseline.
- Then close the app, `installer\build_and_install.ps1`, relaunch.

## Status

| Stage | State | Notes |
|---|---|---|
| Probe / findings | done | 2026-12-22, see Findings |
| P1 settings saved | done | DrawStyle serde; tool_settings.json, Editor::new load + Editor::save_tool_settings (app.rs build_ui, exit flush) |
| P2 reset button | done | panels.rs reset_tool_settings, button on the Tool Options heading row; status via egui temp data |
| B1 gap default | done, verified | GapSize default Small. Opus probe: every hand closure (ends 1/3/6 units apart, overshoots) fills by default with pencil, Fluid and Normal at zoom 50/100/300 %; the open-C test (sets None) still holds |
| M1 lines kept clear | done, verified | editor.rs line_paths/stroke_ink/walk_shapes; clip_for_paint_mode Fills/Inside/Selection subtract lines; probe: brush line whole, green clear |
| M2 preview clip | done, verified | Editor::begin_paint_clip/paint_mode_clip (PaintModeClip), paint_inside_target shared; stage.rs push_clip/push_inverse_clip. Opus: stroked lines are outlined lazily as the brush nears them (`reach_paint_clip`, from pointer_move_at): press on 600 pencil lines 168 ms → 4 ms (debug). The clip is set during the drag and cleared on release (probe) |
| Tests / regression | done | workspace minus buzz-app all pass (headless_video OOM'd with many jobs, 10/10 pass at 1 thread); buzz-app 1842 pass, 8 fail all in tests/draw_inside_character.rs: pre-existing (its setup adds a symbol inside `edit_view`, which buzz-doc's debug assert forbids; file and assert untouched today, test added in 9500cc9) |
| Build + install + relaunch | done | installer/build_and_install.ps1 → installed 2026-12-22 09:53; relaunched via BuzzAnimate.vbs. tool_settings.json in the real app not yet seen written — needs the user to change a setting |
