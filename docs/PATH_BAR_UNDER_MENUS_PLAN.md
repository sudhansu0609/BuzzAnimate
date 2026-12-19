# The scene ▸ symbol path gets its own row under the menus

User, 2026-12-16: "also the scene>symbol etc shall come under the menu bar i.e
under the file edit window etc so that it has enough space".

## Now

On Windows (custom title bar), `title_bar_row` → `bounded_menu`
(`crates/buzz-app/src/app.rs`, the `natural.is_some()` block near the end of
`bounded_menu`) puts `breadcrumb_then_tabs(.., title: true)` on the menu row,
after File/Edit/Window… and before the window buttons. It sets
`self.tabs_in_title`, so the strip `egui::Panel::top("breadcrumb")` (drawn
after the dock panels, above the stage only) is skipped. The path and the file
tabs therefore share whatever is left beside the menus.

## Change

| Step | What | Status |
|---|---|---|
| P1 | Windows: no path/tabs on the menu row; a full-width row under it | built |
| PV | Opus: headless check | done — 1600×1000 build_ui: menus y 12–24, "Scene 1" x 11 y 46–54, tab "Untitled-1" x 1491–1586 same row, panels from y≈72 |

- In `bounded_menu`, the non-macOS path no longer calls `breadcrumb_then_tabs`
  and no longer sets `tabs_in_title`. The menu row is then menus, the document
  name in the drag zone (`title_drag_zone` already draws it when
  `tabs_in_title` is `None`), the status strip and the window buttons.
- Move the whole `// The edit-path breadcrumb …` block (the
  `match self.tabs_in_title.take()` with `Panel::top("breadcrumb")` and the
  `match tab_action`) to just after `egui::Panel::top("menu")…show(..)`, before
  the dock panels. That makes it a full-width row directly under the menu bar.
  Keep its id `"breadcrumb"`, its frame and `breadcrumb_then_tabs(.., false)`.
  Update its comment: under the menus, full width (user 2026-12-16); the stage
  loses one line of height for it.
- macOS is unchanged: with native menus the path and tabs stay on the window's
  top line (already under the system menu bar). If the native menus fail, the
  fallback now also draws the full-width row.
- `TitleBar::Native` (no custom bar) also gets the row, since nothing set
  `tabs_in_title` there.
- Fix any existing test that asserted the path is on the title row. Write no
  new tests.
