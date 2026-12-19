# Lip Sync All: script speakers find characters named by pose

User, 2026-12-17: "check if lip sync works separately".

## Found

The check was the real Lip Sync All Characters (`zz_e3_gate` copy). It used
Marker 01 at 128–178 s, scenes 3–4 of `production/copilot_script.md`, and the
current Cast "Character" (on stage as "DeepakFront") and "Character 8"
("bhushan").

- The run itself works:
  - 9 lines: 7 narrator lines, during which no mouth moves.
  - BHUSHAN's line was matched. His mouth opens only on his line (29 frames
    from frame 1171) and stays closed everywhere else.
  - One undo step; a re-run replaces what it wrote.
  - Faces: `scratchpad/lipsync/e3_faces.png`.
- **DEEPAK was not matched.** `StageCharacter::is_speaker` compares
  `normal(speaker)` with `normal(name)` exactly. The stage names are the
  Cast's own: "DeepakFront", "radhe Walk Front", "mishraFront". "deepak" ≠
  "deepakfront", so his line is reported unmatched and his mouth never
  moves.
- Separately (not a code bug): only 3 of the 8 current Cast characters have a
  face that lip sync drives:
  - Character / DeepakFront
  - Character 4 / frontBody 1
  - Character 8 / bhushan

  Characters 2, 3, 5, 6 and 7 (alaxmi, mishraFront, man2, man1, radhe) have
  no mouth that lip sync can find.

## Rule

A script speaker names a character when, after both are normalised:

1. the full names are equal (as now); or
2. the speaker equals the character's **core name**, which is its folder or
   asset name with camelCase split into words, then pose/view words and
   numbers dropped. The dropped words are: front, back, side, left, right,
   walk, walking, run, sit, sitting, stand, standing, pose, view, three,
   quarter, and any all-digit word. So "DeepakFront" → "deepak" and "radhe
   Walk Front" → "radhe"; or
3. the speaker's **first word** equals a one-word core name: "Mishra ji" →
   "mishra" = core of "mishraFront".

A core name that becomes empty after dropping is not used ("Front 1").

## Steps

| Step | What | Status |
|---|---|---|
| N1 | `scene_life.rs` `is_speaker` (+ a `core_name` helper) per the rule; comment the why (user 2026-12-17) | built |
| NV | Opus: re-run the gate: DEEPAK matched, his mouth only on his line, BHUSHAN's unchanged; suites | done: 9 lines, 2 matched, 7 narrator, 0 unmatched; DeepakFront open 52 frames all inside his line 827–881, bhushan 29 inside 1171–1200, 0 open outside own lines for either; faces sheet checked; one undo step, re-run replaces; buzz-app lib 1313 pass / 0 fail |
