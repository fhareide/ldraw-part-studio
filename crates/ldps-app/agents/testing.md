# Testing the editor by driving it

Drive it as a person would, and after every step check both halves: the text
and the 3D view must agree.

- After a click in 3D: `selection` in the answer (lines and vertices), which
  file is `editing`, `editing_in_place_in`, `unfolded`, and the
  `status_line`. In the text, the selected lines are lit: a `live_picture`
  of `text` shows it.
- After a click on a line (`at: {"line": n}`): `cursor_line` and the
  selection; in 3D the line lights up (`live_picture` of `view`).
- Editing subfiles in place (`set_mode` with `inline_edit: true`, the Tab
  key): a click on a subfile in 3D makes it the file being edited
  (`editing` is its name, `editing_in_place_in` the part) while the text
  shows the part with the subfile unfolded. Vertex, edge and face modes then
  pick the subfile's own geometry. A click on the part's own geometry goes
  back to the part.
- A move: `press_key` `G` with the pointer over the 3D view, then
  `type_text` `x5` and `press_key` `Enter`; check the text changed.
- Undo with `press_key` `Z` and `ctrl` (the user's way), or `undo` (only
  your own steps).

Report each failure with the steps that led to it, what you expected and
what happened, and a picture.
