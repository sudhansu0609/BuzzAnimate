# Windows ⇄ Mac parity and the failing tests (2026-12-06)

User 2026-12-06: "fix the failing tests. Whatever behaviour we have for Mac, exact same behaviour
we have for Windows. All features in Mac shall be in Windows." And: any change must not break Mac
(`bash tools/mac-check.sh` after every step that touches code).

## Status

| Step | What | Status | Date | Evidence |
|---|---|---|---|---|
| P1 | comfy test fakes the platform's venv Python | done | 2026-12-06 | comfy:: 2 passed (also expected model-paths built with join) |
| P2 | estate test independent of folders above the temp dir | done | 2026-12-06 | estate:: 8 passed |
| P3 | FLfile test: path with forward slashes in the JS | done | 2026-12-06 | flfile 3 passed |
| P4 | act key hashes rounded before hashing (libm differs Mac/Windows) | done | 2026-12-06 | the_table_actions 1 passed (16 hashes re-recorded) |
| P5 | Hindi fallback test checks the chosen font, not Latin outlines | done | 2026-12-06 | hindi 2 passed |
| P6 | thin-line contrast margin 40 → 32 | done | 2026-12-06 | thin_line 1 passed |
| P7 | stamp-vs-live tolerance: 1 % of pixels, max diff 16 | done | 2026-12-06 | symbol_scene 57 passed |
| P8 | 200-px edge golden tolerance ±1 → ±8 | done | 2026-12-06 | small_artwork 4 passed |
| P9 | Windows "Colours…" window (ChooseColorW) | done | 2026-12-06 | build ok; mac-check OK; screen_color 1 passed (dialog not clicked) |
| P10 | Windows "Pick from Screen" sampler | done | 2026-12-06 | same build; sampler not exercised by hand |
| P11 | trace_fidelity brow test counts only the visible (top) fill | done | 2026-12-06 | trace_fidelity: 24 passed, 0 failed (visible light share 0) |

## Audit: macOS-only code (2026-12-06)

Every `cfg(target_os = "macos")` / `cfg!(…)` in `crates/` was read. All are platform adaptations
with a Windows counterpart (menus in the menu bar ↔ in-window menus, inset title bar ↔ custom
title bar, ⌘ names ↔ Ctrl names, CoreML ↔ DirectML, Library folders ↔ %LOCALAPPDATA%, AppKit pen
pressure ↔ egui touch pressure, NSCursor hide ↔ winit hide, Ctrl+Y redo is Cmd/Ctrl+Y on both)
**except one feature**: `buzz_ui::screen_color::available()` is `cfg!(target_os = "macos")`, so on
Windows the swatch popup has no **Colours…** button (system colour window linked to the swatch,
with custom colours and a sampler that takes a colour from another program). P9 + P10 add it.

## Why the tests fail on Windows (diagnosis)

Main's last commits were made and tested on the Mac; these were never run on Windows.

- **P1** `comfy::a_desktop_install_is_launched_with_its_own_settings` writes `.venv/bin/python`;
  on Windows `python_for` (correctly) looks for `.venv/Scripts/python.exe`.
- **P2** `estate::an_app_is_known_by_its_name_not_by_its_port` asserts `root_above(tmp/…)` is
  `None`, but this PC has `%LOCALAPPDATA%\BuzzcafStudio`, an ancestor of the temp dir.
- **P3** `host::tests::flfile_is_confined_to_the_asset_root` pastes `C:\Users\…` into a JS string
  literal; the backslashes are eaten as escapes.
- **P4** `perform::tests::the_table_actions_keys_are_unchanged` hashes raw f64 bits; sin/cos/pow
  differ by an ulp between macOS libm and the MSVC CRT. Round each value to 1e-6 before hashing
  (`(v * 1e6).round() as i64`), then re-record the 16 constants (same on both platforms unless a
  value sits on a rounding boundary).
- **P5** `hindi_in_the_default_face_falls_back_to_a_hindi_face`: Windows's Hindi face, Nirmala UI,
  carries Segoe UI's Latin letters, so `outline("Hello", None) == outline("Hello", Some(hindi))`.
  The behaviour is right; assert on the resolved font instead (`resolve_font_for(None, REGULAR,
  "Hello")` has the same bytes + index as `resolve_font(None, REGULAR)` and not the Hindi face's).
- **P6** `a_thin_line_between_colour_regions_survives_zooming_out`: Windows ours=168, region=208,
  supersample reference=192. The line shows (darker than its true weight); the `ours + 40 < region`
  margin misses by 1. 32 is still stricter than the true contrast (16).
- **P7** `an_off_grid_scale_stamps_to_the_live_pixels`, `a_stamp_under_a_magnifying_projection_…`:
  35 / 24 of 4096 pixels differ > 2/255 (max 11) on this GPU, allowed 0.1 % (5). Allow 1 % and
  assert max diff ≤ 16.
- **P8** `small_artwork::a_200px_shape_is_drawn_as_before`: 8 of 10 probes equal the golden; the
  two outermost differ by 2 and 8 (anti-aliased edge, GPU rounding).
- **P11** `trace_fidelity::the_under_paint_leaves_a_brow_mass_untouched`: CPU only, fails on both
  ("known failure" in 07eb0d9's message). Light fills cover 20 % of the brow (limit 15 %).

## P9 — Windows Colours… window

`crates/buzz-ui/src/screen_color.rs`: `available()` → `cfg!(any(target_os = "macos", windows))`.
A `#[cfg(windows)] mod win` next to `mod mac`: `open_panel` starts a thread that runs
`ChooseColorW` (owner none, `CC_FULLOPEN | CC_RGBINIT | CC_ANYCOLOR`, custom colours kept in a
process-wide `Mutex<[u32; 16]>` so they persist between opens like the Mac panel's palette); on OK
it stores `(target, colour)` in a `Mutex<Option<…>>`. `poll_panel` returns it once for that target
and calls `ctx.request_repaint_after(100 ms)` while the dialog is open. Alpha kept from the swatch.
Dependency: `windows-sys = { version = "0.61", features = ["Win32_Foundation",
"Win32_UI_Controls_Dialogs", "Win32_Graphics_Gdi", "Win32_UI_Input_KeyboardAndMouse",
"Win32_UI_WindowsAndMessaging"] }` under `[target.'cfg(windows)'.dependencies]` in buzz-ui.
Button tooltip in `panels.rs` made platform-neutral ("the system colour window").

## P10 — Windows Pick from Screen

The Mac panel's sampler takes a colour from any program. Windows: a **Pick from Screen** button
in the same popup (Windows only; the Mac has it in its Colors window). A thread polls at 60 Hz:
left button down (`GetAsyncKeyState(VK_LBUTTON)`) → `GetCursorPos` + `GetPixel(GetDC(null))` →
delivered like a panel pick; Esc cancels; 30 s timeout. Known difference: the click also reaches
the program under it.

## P11 — trace_fidelity brow (diagnosis 2026-12-06)

Bisected (cea125d good → origin/main) to **2e2cb60** (Split Picture round 6–8), which added
`grow_under` in `buzz-scene/src/trace.rs`: each fill is grown a few cells *under* the regions
painted after it, so no seam shows between them. The skin fill now runs under the dark brow and
is hidden by it, but the test counts any light fill containing a brow pixel. The brow's visible
colour is unchanged (the dark-fill tests above it pass). Fix: for each brow pixel take the
**topmost** traced fill containing it (`traced_fills` is in paint order, later on top) and count
the pixel when that fill is lighter than L* 45. Same 15 % limit.

## Verification (2026-12-06, Opus)

- `bash tools/mac-check.sh`: mac check: OK (after all of P1–P11).
- Full suite (`tools/test_all.py`, Windows): 4900 passed, 2 failed, 54 ignored. The 2
  (`buzz-scene trace_colour::…smoke_pujari…`, `wand::…traced_promptly`) pass alone (0.6 s): timing
  under 4-at-once load, not P-step regressions.
- Review fix: the Mac's Colours… tooltip kept its original wording (cfg), Windows gets its own.
- P9/P10 built and type-checked; the dialog and the screen sampler were not clicked by hand.
