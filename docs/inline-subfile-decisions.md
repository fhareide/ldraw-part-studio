# Inline subfile editing: decisions

Asked 2026-12-15. A subfile's lines can unfold inside the part's text editor,
in a block that makes clear it is another file, and be edited there directly
(no jump into another tab first).

| Question | Decision |
|---|---|
| How a subfile opens inline | A fold arrow (▸) in the gutter beside each type 1 line whose file can be found; clicking it unfolds the subfile's lines below that line. Ctrl+click on the line (or on its geometry in 3D) opens it in its own tab, as Alt+Enter does (changed 2026-12-15). With Edit subfiles in place (Tab) on, a plain click in 3D on a subfile unfolds it in the part's text at the clicked line instead of switching tabs; a nested subfile unfolds its outer subfile at the line referring to it. |
| A subfile referenced more than once | One copy at a time: only the reference you unfold shows the lines; the other references to the same file say so. Edits are to the file, so every copy changes in 3D. |
| The 3D view while the cursor is inside an unfolded subfile | Both ways, switchable. The default inline is the whole part, with the subfile's selected lines highlighted in every copy; the other way is the subfile in context (the part faded around that copy, tools working on the subfile), as its own tab does. |
| Library files (primitives) | Unfold read-only, greyed and locked, with "Edit anyway" as in their tab. |
| Selection colour, changed subfiles | Asked 2026-12-15. Selected vertices are orange (Blender's) squares with a dark rim, with no numbers; faces and lines selected in 3D use the same orange. With Tab off, a click picks a subfile whole and folds its block back up. A subfile with changes not saved: an orange dot by its fold arrow (folded or not), the block's note says "changed, not saved", and its tab has a star. With Tab on, the selection modes work on a subfile's own vertices, edges and faces: a click makes it the file being edited (drawn in the part) while the text goes on showing the part with it unfolded at its line; a click on the part goes back, the fold arrow folds it up, a nested subfile is edited in its outer one. |

How it was built from these:

- The subfile is a tab of its own in the background, so its text, undo
  history and unsaved state are kept as before; the editor shows the part's
  text with that tab's text spliced in, and splits each edit back.
- An edit that spans the block's edge, or lands in a locked block, is not
  made; the status bar says why. Enter at the end of the block's last line
  belongs to the block.
- Ctrl+Z / Ctrl+Y act on the file the text cursor is in. Save writes the part
  and the unfolded subfiles that changed.
- The other way of drawing it, the subfile in context, is its tab as before:
  "In context" after the line, or Alt+Enter. Nested subfiles unfold from there.

Also asked then: open big files faster. The first frame after opening the
9,600-line 2019.dat took 645 ms, all of it laying out the text. Now only the
lines on and near the screen are laid out and coloured; the rest get
stand-ins (same characters, positions from the monospace advance, nothing
painted) until they scroll near: 49 ms.

## Block colour and the part around a subfile

Asked 2026-12-15. An unfolded subfile's block keeps the editor's own
background: blue only as a frame round it and in its gutter (with the bar).
Editing in place, the part around the subfile is drawn as normal. Ctrl+click
opens a subfile on its own, without the part around it; "Show the part around
a subfile" brings the part back for it.
