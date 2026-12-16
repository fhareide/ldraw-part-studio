# Problems panel decisions

The Problems panel workflow (task 5 in `ldpe-tasks.md`): grouping, Fix
similar, Select similar, Copy problem info and a quick-fix key. Asked
2026-12-16.

| Question | Decision |
| --- | --- |
| Groups | One group per problem type (check code, such as `precision` or `bent-quad`), finer than LDPE's Hints / Warnings / Errors / Duplicates. Each header shows the code and how many problems it has, in the colour of its worst one. |
| Order | Worst first: groups with an error, then warnings, then info; by name within each. Problems keep their list order inside a group. |
| Folding | Groups start open. Clicking a group's name folds or unfolds it; the ⋯ menu has Fold all and Unfold all. Folds are kept while the app runs, not saved. |
| Where the actions go | A group header has a **Fix N** button (when some of its problems have a fix) and a **Select** button. Right-clicking a problem gives its fix, Copy problem info, Fix similar and Select similar; right-clicking a group gives Fix similar, Select similar and Copy problem info for the group. Each problem keeps its own fix button. |
| Fix similar | Fixes every problem of that type in the whole file, not only the ones listed under the selection filter, as one undo step. Fixes that touch the same line run in later rounds (up to five), as Fix all does. |
| Select similar | Selects the lines of every problem of that type in the file, switches to line select mode so the 3D view shows them, and scrolls the text to the first. File-level problems have no line and select nothing. |
| Copy problem info | `line 12: warning: message [code]`, then the line's text indented, then `fix: <label>` when there is one. Several problems (a group, or ⋯ > Copy all problem info) go one block after another. |
| Quick-fix key | **Ctrl+.** (as in VS Code), in Tools > Quick fix the problem at the cursor, and rebindable in Settings. It applies the fix of the worst fixable problem on the line at the text cursor; from the 3D view, with the cursor line not selected, the first selected line. With nothing to fix it says so in the status bar. |

The grouping, the quick-fix choice and the text for the clipboard are in
`ldps-core/src/problems.rs`, with unit tests; the panel is in
`ldps-app/src/app/problems.rs`, with UI tests in `ui_tests.rs`.
