# Tasks from the LDPE audit

The seven most important gaps from `ldpe-audit.md` ("Still missing, ranked"),
each written so one session can take it on its own. Written 16 December 2026. All seven were
done and merged the same day; what they left is in the audit.

These apply to every task:

- Ask design questions first and record the answers in a `docs/*-decisions.md` file.
- Add unit tests (`ldps-core`) and UI tests (`crates/ldps-app/src/app/ui_tests.rs`).
- Update the README and the row in `ldpe-audit.md`.
- A task is done when `cargo test --workspace` and
  `cargo clippy --workspace --all-targets -- -D warnings` both pass.
- Write the code from how LDPE behaves, never from its source.
- Run rustfmt on new files only.
- Build with `--target-dir target/uitest`.

The tasks touch different files and can run side by side, apart from small
edits to `actions.rs`, the README and the audit.

## 1. 3D clipboard and arrow-key nudging

- Ctrl+C, Ctrl+X and Ctrl+V work in the 3D view. Copy and paste go through the
  system clipboard as text lines, so a paste from the text editor or from
  another program works too.
- A paste goes in after the selection as one undo step, and the pasted lines
  are selected.
- The arrow keys nudge the selection by the snap step in the view plane, and
  Ctrl+arrows nudge a copy.
- To decide: which keys move along the depth axis.
- The actions go in `actions.rs`, so the keys can be rebound.
- Decisions: `docs/clipboard-decisions.md`.

## 2. Merge variants

Today there is Merge onto first vertex and Merge to average. Add these, in a
Merge menu like Blender's M:

- merge to the last selected vertex;
- merge to the nearest unselected vertex;
- merge to the nearest edge, optionally splitting that edge's faces;
- merge to the nearest face.

The geometry goes in `ldps-core`. Faces that collapse are handled as the
existing merge does. To decide: a distance limit for "nearest", and whether
subfile vertices count. Decisions: `docs/merge-decisions.md`.

## 3. Overlapping faces check and T-junction fixer

- **A check for overlapping coplanar triangles and quads.** The Parts Tracker
  rejects them, and `parts-tracker-decisions.md` lists this under "Not checked".
  - Use a spatial grid so big parts stay fast.
  - Choose tolerances that match the tracker, and test them against official
    parts to keep false hits down.
- **A T-junction finder and fixer** in the Tools menu: find vertices that lie
  on another face's edge, then split that face so the mesh is closed.
- Decisions: `docs/overlap-tjunction-decisions.md`.

## 4. The remaining checks

Each with a fix where one is safe, and with the Parts Tracker's severity:

- references using `/` (fix to `\`), and references with upper case or spaces;
- references to a `~Moved to` part (fix to the new part);
- a flat subfile scaled on its flat axis, or used with INVERTNEXT (fix to
  -1 scale);
- empty subfiles;
- invisible conditional lines;
- recursion deeper than one level;
- duplicated header lines;
- insert fixes for each missing header line;
- fixes for MLCad BFC relics and for `0 /` comments (to `0 //`).

Run the checker over the official library so that no new false positives come
up. Decisions go in `docs/parts-tracker-decisions.md`.

## 5. Problems panel workflow

- Group the problems by type, with counts, and fold the groups.
- Fix similar: fix every problem of this type.
- Select similar: select the lines of every problem of this type in the text and in 3D.
- Copy problem info to the clipboard.
- A quick-fix key for the problem at the text cursor.

Decisions: `docs/problems-decisions.md`.

## 6. Split edges, subdivide and smooth

- Split the selected edges at the midpoint, or N times, and update the faces
  that use them.
- Subdivide the selected faces: Catmull-Clark for quads, Loop for triangles.
- Smooth the selected vertices, with iterations and a factor, adjustable
  afterwards like Extrude and Bevel.
- Edge lines and conditional lines along a split edge are split too.
- New points are rounded to the coordinate decimals.

Decisions: `docs/subdivide-decisions.md`.

## 7. Files on disk

- **Changes on disk.** Notice when another program changes or deletes an open
  file, or a subfile that the part uses.
  - With no unsaved edits, reload it.
  - With unsaved edits, ask the user whether to keep theirs or reload.
  - Prefer checking modification times on focus over a heavy watcher.
- **Dropped files.** Open `.dat`, `.ldr` and `.mpd` files dropped onto the
  window, and import a dropped `.obj` file as Import from LEGO instructions
  does.

Decisions: `docs/disk-decisions.md`.
