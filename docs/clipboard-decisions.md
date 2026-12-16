# 3D clipboard decisions

Copy, cut and paste in the 3D view, and arrow-key nudging. Task 1 of
`ldpe-tasks.md`. Asked 2026-12-16.

| Question | Decision |
| --- | --- |
| What goes on the clipboard | Plain LDraw text, one line per line, through the system clipboard. Lines copied in the text editor or another program paste into the view, and a copy from the view pastes anywhere. |
| What a copy takes | The selected lines, and in vertex and edge modes every line that uses a selected vertex (as Duplicate and Delete do). Cut deletes the same lines as one undo step. |
| Where a paste goes | After the last line of the selection; with nothing selected, at the end of the file. One undo step, and the pasted lines are selected. |
| A whole file pasted | Its header lines (title, `Name:`, `Author:`, `!LDRAW_ORG`, `!LICENSE`, `BFC CERTIFY`, `!HISTORY` and the rest) are dropped, so the part does not get a second header. Body comments stay. Blank lines at the start and end are dropped. A file counts as whole when it has `0 Name:` or `0 !LDRAW_ORG`. |
| Text that is not LDraw | When no line of it is an LDraw line (prose, a path), nothing is pasted and the status bar says so. Otherwise every line is pasted and the checks flag any bad one. |
| Keys | Copy, Cut and Paste are actions (Ctrl+C, Ctrl+X, Ctrl+V), so they can be changed in Settings. They work in the view only when no text field has the keyboard; the text editor keeps its own copy and paste. A Paste from a menu asks the window for the clipboard and pastes when it arrives. |
| Arrow-key nudging | **On hold.** The user is not sure it is needed, so the arrow keys, Ctrl+arrows (nudge a copy), the depth keys and the nudge direction (nearest world axis or exact screen direction) are left for later. |
