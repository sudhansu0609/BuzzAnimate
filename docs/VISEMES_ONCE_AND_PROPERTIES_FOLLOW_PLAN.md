# Visemes set once; tools and objects bring their properties (2026-12-24)

User: "when I am setting visemes it is not getting saved, I have to set it
again... it shall be done only once and saved. Also when I select any tool its
properties shall be selected like in the Tool menu. If I select any object its
properties shall open."

## Found

- Set Visemes was stored on the mouth symbol only. A character placed or pasted
  brings its mouth as a new copy (`man3MouthFront`, `... 1`, `... 2`), so every
  copy and every film asked again. In the user's alaxmi6 film, 3 of 34 mouths
  carried them.
- Tool Options came forward only when the tool *changed*, and never for the
  Hand; Properties only when the *selection* changed, with the Selection and
  Subselection tools.

## Rules set

- `buzz-app/src/visemes.rs`: `visemes.json` beside the workspace keeps each
  mouth's visemes by its drawings (`face::ChartPrint`: how the drawings are made
  up and their sizes; not names, colours or ids), else by name and length.
- Order (`App::visemes_for`): the mouth's own; set by hand on the same drawings;
  found on the same drawings in a film; the same two by name; the Animate
  mapping; read from the drawings. What a lip sync left by itself does not hide
  what was set by hand.
- Setting them puts them on every copy in the film (one undo step). A film
  opened teaches the store what its mouths carry.
- `SelectTool` always brings the tool's options forward (`Editor::choose_tool`).
  An object pressed or picked on the stage always brings Properties
  (`Editor::take_stage_pick`), with any tool that picks. A Free Transform drag,
  the Bone tool and the Magic Wand keep their options in front.

## Status

| Step | Status | Evidence |
|---|---|---|
| Visemes kept | built | `visemes_set_on_one_mouth_serve_every_copy_and_film`; a copy of alaxmi6: every man3/Man2 mouth gets the user's own mapping |
| Panels follow | built | `tools_and_objects_bring_their_own_properties_every_time` |
| Whole suite, install | installed 22:15 | the suite was stopped by the user: every program but one had finished with no failure; `headless_video` had hung for 14 min on an ffmpeg h264_nvenc encode (not run to the end) |

## Follow-up 2026-12-24 (night): layers into folders

| Item | Status |
|---|---|
| Parenting and depth views: folder triangle, folder indent | Done, installed 23:22 (parenting view tested; depth view not covered by a test) |
| Drop a layer's name or node on a folder: filed inside, its link kept | Done, tested |
| Several selected layers move together, one undo step (`Scene::move_layers_to`) | Done, tested |
| Layers panel: drop into a folder (it only reordered) | Done, tested |

Suite: every program passed; 11 GPU tests and one timing test needed a rerun ("Parent device is lost", with a stuck `headless_video` and a release build running alongside).
