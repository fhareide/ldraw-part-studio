# Progress

Where LDraw Part Studio stands and what is left. The detailed plans are in
[ROADMAP.md](ROADMAP.md); how to use what is done is in the [user guide](docs/guide.md).

Last updated: 2026-12-15 (after commit `9b99c55`).

## Done

| Phase | What | Commit |
| --- | --- | --- |
| 1 | Core library: parser, decimals, rounding, checker; `ldps` command-line checker | `07b4c2e` |
| 2 | Editor app with linked text and 3D views | `caad86d` |
| 3 | Editing geometry in 3D, written back as text | `05b0af1` |
| 4 | Geometry tools: Edger, Unificator, Rectifier, Slicer, Intersector | `62d4fd9` |
| 5 | Full editor shell, LDraw-accurate renderer, subfiles drawn in context | `39777c3` |
| 6 | Primitives panel, Primgen, and the rest of LDPE's tools | `eba8205` |
| 7 | Header panel, header checks with fixes, `ldps fix --header` | `78537e2` |
| 8 | Interface redesign: no tool bars, Blender-style 3D view header, Overlays, shading, axis gizmo, adjust last tool, wires on faces, vertex dots | `78537e2` |
| 9 | Import from LEGO instructions (search over tex2ldraw's index), Vertex/Edge/Face select modes, G/R/S with axis locks and orientations, transform gizmo, Draw tool, floor grid | `bb3b460` |
| 10 | Tests that drive the 3D view headlessly (clicks, drags, keys) for the select modes, moving and Draw; fixes they found | `9b99c55` |
| 11 | Find primitives in plain geometry (circular families and studs), list and replace; `ldps prims` | not committed |
| 12 | Blender views: numpad view keys (with Emulate numpad), middle-drag mouse by default, Alt snaps to axis views, auto perspective ([decisions](docs/blender-views-decisions.md)) | not committed |
| 13 | Floating sidebar; Blender's select tools: edge loops and rings (double-click, Alt+click), shortest path, linked, more/less, similar, by trait ([decisions](docs/blender-views-decisions.md)) | not committed |
| 14 | Draw: a click on an edge splits it and starts a line; Alt+click locks a base edge; status-bar hints; grid sized on screen ([decisions](docs/draw-tool-decisions.md)) | not committed |
| 15 | No automatic edge lines from Draw; X-ray and dots as in Blender; Extrude (E, Alt+E, edges) and Bevel (Ctrl+B, Ctrl+Shift+B) with an adjust box; Edit in place moves to Tab ([decisions](docs/draw-tool-decisions.md), round 4) | not committed |
| 16 | Add (Shift+A): helper vertices (`0 !LPE VERTEX`, flagged by the checks), lines, conditional lines (control points from the faces), triangles and quads, from the selection then clicks, with an adjust box; a colour for new faces; N and Shift+N removed ([decisions](docs/add-tools-decisions.md)) | not committed |
| 17 | Draw is a faces-only poly tool (three clicks a triangle, selection first, adjust box); Add icons on the top bar; lines lifted over faces instead of a slope bias; SymSplitter cuts at the middle and stays in the part ([decisions](docs/draw-tool-decisions.md), round 5) | not committed |
| 18 | 3D cursor (Shift+right-click), snap menu (Shift+S): cursor to selected or origin, selection to cursor, origin to cursor; pivot on the cursor; primitives and helper vertices at it ([decisions](docs/cursor-decisions.md)) | not committed |
| 19 | Lines drawn in a second pass, hidden only by faces in front of their middle pixel; face-mode box select takes every face it touches; Selection panel lists line numbers as links | not committed |
| 20 | Speed on big files, measured with `perf_profile` (an ignored test; `LDPS_PERF=file.dat`): the editor lays out only changed lines (an edit's frame 600 ms → 6 ms), moves skip the checks until they end and are not parsed again (a G step 15 → 4 ms), unchanged lines are reused when parsing, faster checks and vertex maps, vertex dots cached per view (hover 2.6 → 0.25 ms); lines hidden by the nearest sample, so no specks along outlines; a Subfiles select mode (7); the side of a face (BFC colours, shading) judged from its plane, not its smoothed normal, so no red slivers along stud outlines | not committed |
| 21 | Pictures without a window: `ldps-app render` draws a file to a PNG with the app's own renderer; picture tests check BFC colours on a closed part, edges at a stud's foot from 10° to 75°, and hidden edges up to the outline. Fixed with them: lines on a face seen at a glancing angle broke into dashes (now allowed up to 1.5 px of the scene's depth slope, measured per pixel). Imported LEGO meshes came out inside-out (tex2ldraw's hand-over reverses triangles that already run CCW): the import now winds faces outward by the mesh's signed volume | not committed |
| 22 | Subfiles unfold inside the part's text (fold arrow or Ctrl+click): edits in the tinted block go to the subfile, its lines under the cursor light up in every copy, Save writes both, library files unfold read-only; "In context" (Alt+Enter) still opens its tab (decisions in `docs/inline-subfile-decisions.md`). Big files open faster: off-screen lines get stand-ins until they scroll near (2019.dat's first frame 645 → 49 ms) | not committed |
| 23 | Symmetry split pairs near misses (each corner within 0.05 LDU) and quads against two triangles: 2019.dat leaves no faces behind. A colour picker with search on the editor's colour boxes. Imports suggest primitives instead of replacing studs, with Before/After in the 3D view. Copy and paste with other programs (eframe's clipboard was off). More room in dialogs, buttons and menus. Recovery without a window: a bar over the file (and its part's subfiles) it belongs to, the rest under File > Recover; restoring a subfile not on disk keeps its path. Subfiles open but not saved are not "missing" (an info note instead). The Selection panel counts vertices, lines and faces. Close crosses only on the open or hovered tab (panels and files); file tabs always shown, one piece each, with + for a new part. A box selecting Everything takes the faces it touches, as Faces mode does | not committed |
| 24 | Hide while working (H, Shift+H, Alt+H; not saved, hidden lines grey in the text); comment out or back in (Ctrl+/); a bar over the text: find and replace (Ctrl+F, Ctrl+H), round the selection on chosen axes (Alt+C, shared corners together, float noise cut), sort by type or colour, move lines (Alt+Up/Down), flip, inline, split quads, to quads, insert history/keywords/reference lines; Undo, Redo and the full History (with times) on the bar; a 3D click on a subfile unfolds it in place (Tab on), Ctrl+click always opens it in a tab; steady gutter and scroll bars. LDPE audit in `docs/ldpe-audit.md` | not committed |
| 25 | AI agents (MCP, as in Kinebrick Studio): `ldps-app --mcp`, switched on in Settings > Agents; agents look (pictures), read the state, click, drag and type as a user, select, edit lines; end-to-end tests in `tests/e2e` drive the window through it ([decisions](docs/mcp-decisions.md)). Editing subfiles in place: select modes inside them, Tab off picks them whole, a changed dot, subfile tabs hidden until opened on purpose; clicks that switch files land where they were aimed (fixes the first test runs found) | not committed |

Phase 11 in more detail (decisions in
[docs/primitive-finder-decisions.md](docs/primitive-finder-decisions.md)):

- **How it finds them:** circles are chains of equal sides that turn by the
  same angle. Each circle, or pair of circles on one axis, suggests shapes,
  and studs are laid on circles of their size. Every candidate is expanded
  from the library and must match the geometry.
- **Tried on real parts:** flattening 3062b, 4073, 3005, 3941, 6143, 3960 and
  6222 to plain lines and finding them again gives back the same surface:
  - face area matches within 0.4 LDU² (out of up to 40,000);
  - edge lines are the same, apart from duplicates in the originals;
  - 3062b, 4073 and 3005 come back line for line.
- **Speed:** 0.1 to 2 seconds for parts of up to 4,700 lines, in the
  background.

Phase 10 found and fixed:

- **The selection was lost while moving:** the rebuild during a move dropped
  the selected vertices, so their dots vanished. They now stay and follow.
- **Typed numbers while moving:** `G X 25 Enter` moves exactly 25 LDU (no
  lock: along X), `R Z 90` turns 90°, `S 0.5` halves. Backspace corrects.
- **Draw's reach:** a click now grows a triangle from an open edge when it
  is within the edge's own length on screen (it was a fixed 60 points, so
  most triangles started a new line instead).

Phase 6 in more detail:

- **Primitives panel:** suggests the right primitives for a circle, arc, ring,
  cone, cylinder or sphere. It picks the resolution (8, 16 or 48), builds arcs
  from the fractions that exist, splits ring and cone bands, and fits a circle
  to three selected points.
- **Primgen:** writes edge, disc, ndis, chord, cylinder, ring and cone files.
  238 of 356 generated files have the same shape as the official ones; the
  rest differ only in where conditional lines put their control points.
- **New tools:** Isecalc, Ytruder, PathTruder, Lines2Pattern, Mesh reducer,
  Split quads, Inline, Move to new subfile, SymSplitter, Measure.

Checks at `eba8205`: clippy clean, 69 core tests and 15 app tests pass.
Inlining every reference in 267 official parts adds no new errors apart from
duplicates.

## Not yet checked in the app

These pass their tests but have not been clicked through in the running app:

- [ ] Primitives panel: suggestions, "From selection", insert
- [ ] Primgen: Create opens a new tab with the file
- [ ] Each new tool from the Tools menu and the Geometry tools panel
- [ ] Move to new subfile and SymSplitter: the new subfile tab, then Save all
- [ ] Header panel: editing fields, Tidy, Add a header, fixes
- [ ] 3D view header: select-type icons (and Shift-click), Overlays popover,
      shading buttons, grid, Persp/Ortho
- [ ] Wires on faces (default) and dots on all vertices
- [ ] Axis gizmo clicks; statistics corner
- [ ] Adjust last tool box: changing an option re-runs the tool as one step
- [ ] Enter applies the Selection panel fields
- [ ] Picking only what can be seen; X-ray (Alt+Z) picks through
- [ ] Edit in place: click into a subfile, back to the part, another copy;
      nested subfiles; camera stays put
- [ ] Find primitives (Primitives panel): find, click a find, Replace,
      Undo
- [ ] Draw: split an edge with a click, Alt+click a base, the hints, the
      grid on a tiny part
- [ ] Floating sidebar; double-click edge loops on a real part; Select
      similar coplanar; the adjust box
- [ ] Blender views: numpad keys against the top row, Alt snapping while
      middle-drag orbiting, Ctrl+middle zoom
- [ ] X-ray faces half see-through, face dots only there; Extrude and Bevel
      by mouse, the bevel wheel and box, on a real part
- [ ] Add (Shift+A): the menu at the pointer, the preview, the box after an
      item (points, colour, flip), the helper crosses, the new-face colour dot
- [ ] Grazing angles: no faces showing through; lines still on top
      (lines are now lifted towards the eye instead of faces pushed back)
- [ ] Phase 9 by hand: the steps in
      [docs/hand-test-checklist.md](docs/hand-test-checklist.md). The view
      tests (`app::ui_tests`) already cover the logic of the select modes,
      moving, the gizmo and Draw; what they cannot see is how it looks: the
      gizmo, guides, previews, snap markers, the floor and the colours, and
      the LEGO import, which needs tex2ldraw and the network.
- [ ] File > Import OBJ: the window (units, up axis, size line), and a mesh
      exported from Blender and from a CAD program coming in the right size
      and way up

## To do

### Tools still missing

- [ ] **Txt2Dat:** turn text in a font into triangles, for printed patterns.
  - Needs a font reader. `ttf-parser` (MIT or Apache-2.0) reads TrueType and
    OpenType outlines without any other dependencies.
  - Flatten each glyph's curves into polylines, with a tolerance setting.
  - Fill the outlines with the Lines2Pattern triangulator, which already
    handles holes (the inside of "o", "A", "B").
  - Options: font, size, letter spacing, colour, and the plane and position
    to place the text on.
- [ ] **Smooth:** softer organic shapes.
  - Smooth the selected faces (Laplacian or Taubin smoothing, which does not
    shrink the shape), and optionally subdivide them first.
  - Keep points fixed where they lie on the selection's border, on primitives
    and on edge lines marked as hard.
  - Run the Edger afterwards so edge and conditional lines follow the new
    shape, all in one undo step.
- [ ] **PathTruder, two-rail mode:** today it sweeps one profile along one
  path.
  - LDPE can also take two rails, scaling and turning the profile so it spans
    the gap between them at every point.
  - Add a second path selection and a "Rails" mode to the panel.

### Header panel (everything DATHeader does)

- [x] One field per header line, kept in sync with the text
- [x] `!HISTORY` as a table
- [x] Author, username and license defaults from Settings
- [x] Header checks with fixes (order, `Name:` against the file and folder,
  description rules, type against the folder, categories, keywords, `!HELP`,
  `!PREVIEW`, `!HISTORY` order, old forms of the type line)
- [x] Batch fix of a folder in `ldps` (`ldps fix <folder> --header --write`)
- [ ] Batch window in the app
- [ ] Download the category list and `LDConfig.ldr` when asked
- [ ] Keyword suggestions, and forbidden keywords (part numbers, description words)

Written from the LDraw specifications only: DATHeader's source is not
published, so nothing comes from it.

### Primitives, next steps

- [x] Find primitives in hand-drawn geometry and offer to replace them
      (phase 11)
- [ ] Find more: tori, `cyls`/`cylse`, `tang`, axle and peg holes, boxes
- [ ] Advise `48/` when a 16-segment circle would look angular
- [ ] More families in the panel: tori, `cyls`, `cylse`, `tang`, `tndis`,
  `rect`, `box`, `aring`
- [ ] Primitive rules as checks: no scaled studs, axles or pegs; no mirrored
  subparts with studs; `rect` and `box` only turned by right angles
- [ ] Primgen for tori, `cylo`, `cylc` and `cyls`

### Open questions

- The radius at which `48/` should be suggested: the spec gives no rule, so it
  needs a threshold agreed with reviewers.
- Primgen's conditional-line control points: the library uses two layouts.
  Decide whether to match one, or to offer both.
