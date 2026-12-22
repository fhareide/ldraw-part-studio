# Files on disk decisions

Noticing files changed by other programs, and files dropped on the window
(task 7 in `ldpe-tasks.md`). Asked 2026-12-16.

| Question | Decision |
| --- | --- |
| Reload of a file without unsaved changes | Read again as one undo step, "Reload from disk", so Ctrl+Z goes back to the text before it. The status bar says it happened. |
| File with unsaved changes changed on disk | A dialog: **Keep mine** (the default, also Esc) or **Reload**. Reload is an undo step too, so the user's changes are one Ctrl+Z away. Keep mine takes the disk's text as what "not saved" is measured against, so the tab stays marked unsaved and saving replaces the file. It is not asked again until the file changes again. |
| File deleted or renamed | The tab stays open with its text, marked as not saved, so Save writes it back. The status bar says so. No dialog. |
| How changes are noticed | No watcher. Every two seconds while the window has focus, the modification time and length of each open file and of each subfile read from next to the part are compared with what they were; the library's files are looked at too when the window gets focus back. A file whose stamp changed is read and its text compared, so saving here (or touching the file) is not taken for a change. |
| Subfiles | A changed or deleted subfile is dropped from the cache and the part is drawn again. A missing subfile that turns up where the part looks for it (next to it, in the library, or in the `parts` and `p` folders of the library the part is in) is picked up. A subfile open in a tab is handled as an open file. |
| Dropped `.dat`, `.ldr`, `.mpd` | Opened as File > Open does: in the tab the file is already open in, the current tab if it is an untouched new part, or a new tab. Several files open in several tabs. Other files are not opened; the status bar says why. While files are dragged over the window it says what dropping does. |
| Dropped `.obj` | Opens the Import OBJ window (as File > Import OBJ does), which asks for the units and up axis and shows the size; then imported as Import from LEGO instructions does (welded, subparts per colour, edges, studs suggested as primitives), named after the file, opening unsaved in `parts/` of the import work folder, which is asked for once if not set. An OBJ tex2ldraw hands over imports at once. |
