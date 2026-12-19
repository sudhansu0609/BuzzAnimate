# Properties: Lip Sync beside the Frame Picker; 3D, Stroke and Fill, View can be closed completely

User, 2026-12-17: "give me lip sync option beside the frame picker. also make
sure I can close completely the 3D, stroke and fill and view options as well."

## Now

- **Frame Picker.** `frame_picker` (`crates/buzz-ui/src/panels.rs` ~1985) is
  an `egui::CollapsingHeader` "Frame Picker — N frames", id_salt
  "frame-picker", open by default. It sits in the instance section, which
  is called at ~2584.
- **Lip Sync.** Lip Sync is only reachable from Commands ▸ Lip Sync…
  (`Command::LipSync` → `App::open_lip_sync`, app.rs ~19659). That finds a
  mouth by name, or by reaching into a head.
- **The three sections.** "Stroke and Fill" (~4452), "View" (~4486) and "3D"
  (~6762, `spatial-section`) are `property_section` (~4241) folding headers.
  Folded, their header rows stay in the panel for good.

## Change

| Step | What | Status |
|---|---|---|
| P1 | **Lip Sync… button on the Frame Picker's header row** | built |
| P2 | **Close (×) on the 3D, Stroke and Fill and View headers**, hidden for good until shown again | built |
| P3 | **Lip Sync from the button stays between two keyframes** (user 2026-12-17: "lip sync shall be done only between two keyframes: starting on one, ending at the next keyframe") | built |
| PV | Opus: headless UI check (App + build_ui): the button is there and opens Lip Sync on the instance; × hides each section, which stays hidden after a workspace save/load; Show all brings them back; suites | done: headless App + build_ui at 1600×1000 (temporary test, removed): "Lip Sync…" on the Frame Picker row opens Lip Sync with that symbol and layer and span (10, 24) for keys at 0/10/25 with the playhead at 14; keys written only at 10–24, keys at 0 and 25 unchanged, the key at 10 reused; × on View (after scrolling Properties down) hides it, "Closed: View" shown, kept through a Workspace JSON round trip, Show all brings it back. buzz-app lib 1319 pass / 0 fail; the asset-drop timing test is load-sensitive (2 ms alone, 7+ ms under the full suite, budget 12) |

**P1, the Lip Sync button:**
- The Frame Picker's header becomes `egui::collapsing_header::CollapsingState`
  with the same id, so its open state is kept. Its `show_header` draws the
  title plus a small **"Lip Sync…"** button at the right, as Animate's Lip
  Syncing sits beside its Frame Picker.
- The button is enabled for a Graphic symbol (`is_graphic`). Otherwise it
  is disabled, with the hover text "Lip sync keys a Graphic symbol's frames;
  set Symbol type to Graphic".
- A click asks the app to open Lip Sync for **this instance's symbol on its
  layer**. Use egui temp data under one `Id`, e.g. "properties-lip-sync",
  holding `(SymbolId, LayerId)`, or whatever request path properties already
  uses if there is one.
- The app takes the request after the Properties panel draws and opens Lip
  Sync exactly as `open_lip_sync` does, then sets `lip_sync.mouth` = the
  symbol, `lip_sync.layer` = the layer, and `only_layer = true`. The
  instance is the mouth chart whatever it is named, as in Animate.

**P2, closing the three sections:**
- A `property_section` variant with a close: its header row (again
  `CollapsingState::show_header`) has the title, then a small "×"
  right-aligned. Hover text: "Close this section — Show all at the bottom of
  Properties brings it back".
- A closed section draws nothing at all.
- The closed ids are persisted in `Workspace` (`crates/buzz-ui/src/workspace.rs`
  ~421, saved to workspace.json) as `hidden_property_sections: Vec<String>`,
  `#[serde(default)]`.
- Getting the set to the panel and back is the implementer's choice of
  least plumbing. One option is egui temp data the app puts before
  `properties_panel_with` and reads back after, saving the workspace when it
  changed.
- At the bottom of the Properties panel, only when something is closed: a
  weak line "Closed: 3D, View" with a small **Show all** button that
  empties the set.
- Applies to exactly these three: "Stroke and Fill", "View" and "3D". The
  existing fold still works.

**P3 — between two keyframes:**
- `LipSyncState` gets `span: Option<(u32, u32)>` (first, last; inclusive).
  The Properties button sets it:
  - first = the start of the keyframe holding the instance on its layer at
    the playhead;
  - last = the next keyframe's start − 1 on that layer, or the layer's last
    frame when there is none.

  Commands ▸ Lip Sync… opens with `span = None`, as now.
- The Lip Sync window shows the span: "Between keyframes: frames F–L" and a
  small × that clears it. Cleared, the run covers the whole sound, as now.
- A run with a span goes through either path: the built-in reader
  (`Editor::run_lip_sync` → `buzz_act::lipsync::apply`) or the Rhubarb /
  speech model one (`lip_sync_with_rhubarb_over`, which already takes a
  range).
  - Only the stretch of sound under the span is heard: the clip is trimmed
    as `lip_sync_with_rhubarb_over` does.
  - Keys are written only at frames first..=last.
  - The layer's keys outside the span are unchanged, and so is the next
    keyframe (its frame and contents).
  - The keyframe at `first` is reused and set to the first shape, not
    duplicated.
  - After the last shape inside the span, the mouth holds until the next
    keyframe takes over.
- When the sound does not cover the span at all, the status says so and
  nothing is changed.

## Not doing

- No new tests (user 2026-10-11); existing ones are updated where these
  change them.
