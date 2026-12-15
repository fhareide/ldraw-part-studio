# AI agents (MCP): decisions

Asked 2026-12-15, after selection kept going wrong while editing subfiles in
place: an MCP server so an agent (Claude Code) can drive the app and run whole
test suites in it, like the one in Kinebrick Studio.

| Question | Decision |
|---|---|
| Subfile tabs when editing in the part's text | Hidden until opened on purpose (Ctrl+click, "In context", Alt+Enter); closing the part closes hidden ones that have no unsaved changes. |
| How the agent reaches the app | As Kinebrick Studio: `ldps-app --mcp` is an MCP server over stdio (the official Rust SDK, rmcp); it reaches the open window over 127.0.0.1 at a random port, with a random key, both in a file only this user can read (`live.json` in the settings folder). One JSON request per line. Off unless Settings > Agents is on or the app was started with `--allow-agents`. |
| What the agent can do | Drive it like a user (click, drag, hover, scroll, keys, typing: real input events, fed to egui one step a frame, so they take the same path as the mouse); read the state (status, text, problems, history); pictures (the window, the 3D view or the text, as PNG); edits by line (one undo step, labelled "Agent: ..."). |
| Opening and saving files | The agent asks the user each time (its guide and the tools' descriptions say so); it never writes over a file without `replace`. Undo and redo only undo its own steps. |
| Places | A point in 3D (in the edited file's coordinates, or the part's with `part: true`), a line of the text (of the file being edited, or of a named unfolded subfile or the part around it; scrolled into view first), or a point in the window. |
| Tests | `tests/e2e/run.py` runs scenarios through the MCP server in a fresh window with its own settings and a scratch copy of `tests/e2e/parts`, checking the state after each step. |

## What the first runs found

- A click that switches files (Tab on) was replayed at its screen spot on the
  next frame, but switching shows the bar above the 3D view and moves the view
  down: the click missed, or hit something else. It now carries the 3D point
  clicked.
- In vertex and edge modes the file under a click came from the faces and
  type 2/5 lines only, so a corner (often off every face) went to the wrong
  file. It now comes from the nearest corner or edge, as the pick does.
- Switching brought back the other file's old selection next to the new pick.
- Tab off while editing in place left the hidden subfile as the file edited.
- A click on a line of the part in the text, editing a subfile in place, did
  nothing; it now goes back to the part with that line selected.
