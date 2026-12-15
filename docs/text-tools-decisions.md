# Hiding, the text bar and rounding: decisions

Decided 2026-12-15, after reading how LDPE does it (see `ldpe-audit.md`).

## Hiding

- **Two separate things.** Hiding is for working: it is kept in memory, never
  written to the file, and undo does not touch it. Commenting out changes the
  part.
- **Keys, as in Blender:** H hides the selection, Shift+H hides everything
  else, Alt+H shows everything. They work in the 3D view and on the lines
  selected in the text.
- Hidden lines are not drawn, cannot be picked, and Select all skips them. A
  vertex is hidden only when no shown line uses it.
- In the text, hidden lines are drawn grey.
- A hidden line is known by its text, as LDPE does, so hiding survives edits
  elsewhere. Editing a hidden line's text shows it again.
- **Toggle comment:** Ctrl+/ puts `0 // ` in front of the selected lines, or
  takes it off when they all have it (`0 //` without the space too).

## Text bar

A bar over the text with:

- Toggle comment, Hide, Show all, Draw only the selection.
- Find and replace (Ctrl+F, Ctrl+H): a bar over the text with match case,
  within the selected lines, Replace and Replace all.
- Line tools on the selected lines: Round, Sort (by type or colour), move up
  and down (Alt+Up / Alt+Down), Flip winding, Inline, Split quads, Merge to
  quads.
- Insert: a history line, a keyword line, a reference (plain or mirrored
  on X).

## Rounding

- **Round the selection:** only the selected lines (or the lines of the
  selected vertices), from the 3D view or the text. Round all numbers stays
  for the whole file.
- **Per axis:** X, Y and Z can each be left out, as in LDPE.
- **Float noise:** a number with a run of `0000` or `9999` in its decimals is
  cut there (`1.20000004` → `1.2`, `0.99999996` → `1`), when rounding and for
  new points from tools. Other numbers are left as typed.
- Not taken: dropping the leading zero (`.5`); we keep `0.5`, as the official
  library mostly does.
