# Animate's dark theme, and parenting that never moves the artwork

User 2026-12-18: "i want one color theme for the app which is exactly the same as animate dark theme that is
opened on my pc right now, implement it. also when i am doing layer parenting, the object shifts from its place, fix it".

## A. Layer parenting: nothing moves when a link is made, changed or removed

**Cause.** `Scene::set_follows` records the parent's rest pose only when it has none and never touches the child.
The child is drawn at `inherited(child, f) * stored`. So it jumps whenever `inherited` changes at that frame: the
parent already carries an older `rest_pose` and has moved since; the parent itself follows something that moved; the
child is moved from one parent to another; or it is unparented. `rigging.rs::set_follows_in` is a copy of the same code.

**Rule.** At the playhead frame, the child, and everything following it, is drawn exactly where it was. At each of the
child's other keyframes it also stays where it was. Between, it follows its new parent.

A1. New `LayerStack::set_follows(&mut self, child, parent: Option<LayerId>, frame: u32) -> bool` in `buzz-scene/src/layer.rs`:
  1. Refuse as now (`can_follow`, unknown child). If the link is unchanged, return true and change nothing.
  2. Before anything changes, record for the child: the drawn transform of every object at the playhead
     (`inherited_transform * resolved_at_rigged`), and `inherited_old(t)` for each keyframe, where `t` is the keyframe's
     `start`, except the keyframe whose span holds the playhead **and has no tween**: there `t = frame`.
  3. Rest poses. New parent with **no followers**: `rest_pose = its resolved transform at frame` (if it has an object
     there; else leave as is). New parent **with** followers and no recorded rest: record `effective_rest` (so its
     present followers do not move). With followers and a rest: leave it. If the child itself has followers but no
     recorded rest, record its `effective_rest` first, since its keyframes are about to change.
     Record nothing that is not invertible.
  4. Set `follows`; when the parent really changes clear `follows_bone`.
  5. For each keyframe: every object's `transform = inherited_new(t)^-1 * inherited_old(t) * transform`. Skip when that is
     the identity (1e-9), so files are not rewritten for nothing, and skip when `inherited_new` is not invertible.
     Never touch `Object::pivot` (it is in the object's own coordinates), tweens, eases, or colour.
  6. Playhead inside a tween: if any object is now drawn more than 0.25 px from where it was (compare the corners of its
     bounds, or a 100 px box if it has none), put a keyframe at the playhead with the existing insert helper that keeps a
     tween's look, and set its objects so they are drawn where they were.
A2. `Scene::set_follows` calls it through `active_layers_mut()` and bumps as before (keep its doc comment, updated).
    `rigging.rs::set_follows_in` becomes a call to it. All UI, script and agent paths go through these already.
A3. Throwaway `crates/buzz-app/examples/zz_parent_probe.rs` on `<scratch>/b6.buzz` (a copy): for at least 6 pose symbols,
    many (child, new parent) pairs, playheads at keyframe starts, mid-hold and mid-tween; operations link, change parent,
    unlink. Print per symbol: cases, worst shift in px of child and of all its descendants **at the playhead**, worst
    shift of the child at its other keyframes, worst pivot shift (drawn), worst shift of layers outside the child's tree
    (must be 0), keyframes added. Run the same probe with the old code first (stash only by keeping an old copy of the
    function in the probe) to show the fault.

## B. "Dark" becomes Animate's dark theme, colour for colour

Measured from the user's open Animate 2023 window (exact pixels) unless marked ~ (from Adobe's own bundled videos, scaled).

| Where in Animate | Colour |
|---|---|
| Panel bodies, toolbar, menu bar, timeline, ruler | #323232 |
| Gaps between panels, rules between sections, pasteboard | #252525 |
| Panel tab strips, empty document tab strip | #2F2F2F |
| Text boxes, number boxes | #262626, 1 px #4A4A4A edge |
| Buttons, dropdowns at rest | #2E2E2E, 1 px #4A4A4A edge |
| Hover, toggled timeline button | #3D3D3D |
| Selected tool, selected segment (Object / Frame / Doc) | #4A4A4A with #FFFFFF glyph or text |
| Ordinary text / icons | #E3E3E3 |
| Active tab text | #F0F0F0 |
| Section headings | #BABABA |
| Labels ("Instance of:") | #8F8F8F |
| Inactive tabs, disabled | #6E6E6E |
| Scroll thumb on its track | #6E6E6E on #272727 |
| Selected layer's name row | #356191, white text |
| Playhead, accent | #3790F0 |
| Selected frames | #3790F0 at 40% over the cell |
| Frames with artwork | #909090 |
| Empty frames / every fifth | #2F2F2F / #3A3A3A |
| Lines in the frame grid | #252525 |
| Ruler numbers and seconds / ticks | #949494 / #252525 |
| Classic tween span | ~#7C5DA4, its arrow and all frame marks near-black |
| Selection outline on the stage | #00A8FF |

B1. `theme.rs`: build `Theme::Dark`'s `Colors` as a literal table, not through `derive`. Add roles where one colour now
    serves two jobs: `button`, `selected` + `selected_text` (tool in hand, toggles), `row_selected`, `tab_strip`, `heading`,
    `text_disabled`, `scroll_thumb`, `scroll_track`, `cell_empty`, `cell_empty_fifth`, `frame_mark`, `tween_line`,
    `ruler_seconds`. `derive` fills each with the value used at that spot today, so **the other nine themes look exactly as
    they do now**. `Theme::Dark` keeps its saved name; its label becomes "Animate Dark" and stays the default.
    `timeline_cell_blank` = #686868 (Animate's own not seen). `stage_border`, `hairline`, `divider` = #252525.
B2. `build_visuals`: buttons `button`, text boxes `field`, pressed and selected fills `selected`, panel edges `hairline`,
    scroll handles `scroll_thumb` on `scroll_track` if egui lets them be set (and the app's own stage scroll bars).
    The focus ring stays the 2 px accent.
B3. Call sites: tool buttons (`panels.rs` ~1431), `toggle_icon_button` (`widgets.rs` ~72), dock and panel tabs (no blue underline
    in Animate Dark: active tab = panel colour + #F0F0F0 text, others #6E6E6E on the strip), the Tool panel's big blue
    title and rule (heading text, `divider` rule), timeline toggles (Options / Camera / Shadows), layer name row
    (`row_selected`), the document tabs, the Scene path row.
B4. Timeline grid: empty cells and the fifth-frame shading, marks, tween line, seconds, selected frames at 40%. In Animate Dark
    the camera row is a blue cast of the same grey: cells #8797AE, its tween #6A83A8. Classic tween tint as above; the other
    tween kinds keep their hue, darkened by the same amount. Keep every other highlight the user asked for (row wash, layer
    colour line, layer highlights, shadow and light rows).
B5. Tests that fixed Dark's old colours (panel edge 3:1, dim text 4.5:1, accent, empty cell = panel, and so on) are changed for
    Animate Dark only, with the user's request quoted; they stay as they are for the other themes. No new tests.

## Status

| Item | State |
|---|---|
| A1 | Done: `LayerStack::set_follows` in layer.rs (+ `LayerTimeline::insert_keyframe_with_reference` wrapper). Deviations: rest poses are not recorded when an existing follower follows a bone (a recorded rest would override its per-bone rest); Instance objects use the 100 px box in the 0.25 px check. |
| A2 | Done: `Scene::set_follows` and `rigging.rs::set_follows_in` call it. buzz-scene 721, buzz-act, buzz-script and buzz-app lib 1319 + rig/layer/cast/pose integration tests all pass. |
| A3 | Done: examples/zz_parent_probe.rs on b6.buzz copy, 8 pose symbols, 1077 cases. Old code: child up to 1618 px, descendants up to 1423 px, keys up to 1618 px. New: 0.000 at keyframes and holds, worst 0.235 px mid-tween (under the 0.25 limit); outside layers 0.000; keys added only where a tween was split at the playhead. |
| B1 | Done: `animate_dark()` literal table in theme.rs; label "Animate Dark". Roles added: the plan's list plus `toggle_text`, `heading_rule`, `tab_text`, `input_bg`, `frame_selected`, `ruler_seconds` (so each other theme keeps the exact value painted before). Checked with examples/zz_theme_dump.rs: all 30 old roles of the nine other themes identical before/after; each new role equals its old source. |
| B2 | Done: `build_visuals` uses `input_bg` (text boxes), `button` (resting buttons), `selected` (pressed, selected), `scroll_thumb` as egui's handle fill. Open: egui's own scroll thumb cannot take a separate colour from slider rails, so hover/drag thumbs are the hover/selected greys. |
| B3 | Done: tool buttons, `toggle_icon_button`, timeline icon buttons, icon-strip open icon, dock tabs (strip fill, front tab panel colour, no underline), Tool panel title and rule, layer / Camera / Shadow selected rows, document tabs and path row, stage scroll bars. |
| B4 | Done: empty and every-fifth cells, marks, tween line and arrow, seconds, selected frames at 40%, classic tween #7C5DA4 (others x0.8), camera cells #8797AE and tween #6A83A8. Row wash, layer colour line, highlights, shadow and light rows untouched. |
| B5 | Done: changed for Animate Dark only, each quoting the request: panel_edges_meet_three_to_one_in_dark_and_light, the_pasteboard_contrasts_with_the_stage_in_both_themes, every_theme_meets_contrast, the_frame_grid_canvas_tracks_the_panel_role, and the two row-finding tests (a_layer_rows_name_and_its_frame_cells_share_one_y_origin, shift_click_sweeps_a_range_and_ctrl_click_toggles_one: ruler heading cell is now the panel colour). buzz-ui 445 pass; buzz-app lib theme|timeline|dock|panel|tab|tool|chrome 222 pass. |
| RV (Opus) | done: probe rerun, 1,077 cases on an alaxmi6 copy: old code up to 1,618.7 px, new 0.00 px on keys and holds, at most 0.235 px mid-tween. Full workspace 4,956 pass, 0 fail. Installed 23:52; colours sampled from the running app match (title bar and timeline scroll bars corrected after the first look). One speed test (huge stroke preview) missed by 0.1 ms under load, passes 6 of 6 alone. Parenting not yet tried by hand in the app |
