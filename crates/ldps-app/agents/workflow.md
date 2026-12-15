# Working with LDraw Part Studio

LDraw Part Studio edits one LDraw part at a time: a text editor and a 3D view
of the same file, kept in sync. The tools reach the window that is open on
the user's screen; the user sees everything you do.

## Look first

- `live_status`: which file is being edited, its tabs, what is unfolded in
  the text, the select mode, the selection, the status line, unsaved files.
- `live_picture`: the window (`area: window`), the 3D view (`view`) or the
  text panel (`text`). Look after each step that should change something.
- `live_text`: the text as the editor shows it. With a subfile unfolded, the
  rows hold lines of two files: each row says its `file` and its `line` there.
- `live_problems` and `live_history`.

## Places

The input tools take a place `at`, one of:

- `{"world": [x, y, z]}`: a point in 3D, in the coordinates of the file being
  edited, as the 3D view draws it. With a subfile open, those are the
  subfile's own: the copy being edited sits at its origin (`copy_in_part` in
  `live_status` says where it is in the part). Add `"part": true` to give the
  point in the part's coordinates instead. It must be on screen.
- `{"line": 12}`: line 12 of the file being edited, as the editor numbers it
  (from 1); add `"file": "s/123s01.dat"` for a line of an unfolded subfile or
  of the part around a subfile being edited in place, and `"column": 5` for a
  character in it. The text scrolls to it first.
- `{"screen": [x, y]}`: a point in the window, in points. `live_status` gives
  the 3D view's rectangle; pictures give theirs.

## Doing

- `click` (with `ctrl`, `shift`, `alt`, `double`, `button`), `drag`,
  `hover`, `scroll`: as a person does with the mouse.
- `press_key` with egui key names (`G`, `Tab`, `Enter`, `Escape`, `Num1`,
  `Delete`, `Z` with `ctrl` for undo) and `type_text`: as from the keyboard,
  where the pointer and keyboard focus are. Keys meant for the 3D view need
  the pointer over it: `hover` there first.
- Shortcuts: `select` (lines and vertices), `set_mode` (vertices, edges,
  faces, lines, everything; `inline_edit` is the Tab key's Edit subfiles in
  place), `edit_lines` (one undo step).
- `undo` and `redo` undo only your own steps (labelled "Agent: ...").

Every input tool answers with the window's status after it, as
`live_status` does.

## Files

`open_file` opens a part in a tab; `save_file` writes the file being edited
(and the subfiles or part the text shows). Ask the user before each, every
time. Never change a file the user did not ask you to change.

## A loop

1. `live_status`, and a `live_picture` of the window.
2. One step: a click, a key, an edit.
3. Read the answer (and a picture when it should look different).
4. Compare with what should have happened; say what did not.
