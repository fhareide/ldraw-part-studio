# LDPE audit: what we have and what we miss

A feature-by-feature comparison of LDPE (LDraw Part Editor by Nils Schmidt,
MIT, Java, about 145,000 lines, read from its GitHub source on 2026-12-15) with
LDraw Part Studio as of the same day. The status is checked against our code,
not guessed.

- **Yes**: we have it, possibly done differently.
- **Partial**: we cover part of it; the gap is named.
- **No**: missing.

## Done since the first audit (15 December)

Hide and show (H, Shift+H, Alt+H, grey in the text); find and replace;
toggle comment; the text bar (sort, move lines, round the selection per axis,
Draw only the selection, insert history, keyword and reference lines);
Blender-style snapping (grid, vertex, edge, edge middle, face; Ctrl flips);
the Parts Tracker checks (edge lines colour 24, number format, body meta
lines, name characters, patterns, licenses).

Then, from the seven tasks in `ldpe-tasks.md` (16 December): copy, cut and
paste in the 3D view; the Merge menu (M) with at last, to nearest vertex,
edge (and split it) and face; the overlapping faces check and the T-junction
finder and fixer; the remaining LDPE checks with their fixes; the Problems
panel grouped by type, with Fix similar, Select similar, Copy problem info
and a quick-fix key (Ctrl+.); split edges, subdivide (Catmull-Clark, Loop,
Simple) and smooth vertices; noticing files changed on disk, and opening
files dropped on the window.

## Still missing, ranked

Updated 16 December 2026. Ranked by how often a part author would hit them.
**Task** marks the gaps with a task of their own.

Tasks 1 to 7 are done (see above). What they left:

- **Arrow-key nudging**: on hold until it proves needed
  ([decisions](clipboard-decisions.md)).
- **Merge to a face along a direction** ([decisions](merge-decisions.md)).
- **Fixes for a wrong argument count and a singular matrix.**

8. **LDraw.org downloads**: categories.txt and LDConfig.ldr; Part review
   (fetch a part and its references from the Parts Tracker).
9. **More primitives**: tori, tndis, tang, cylo, cylc, cyls, any division
   count, CW.
10. **Several 3D views** at once (split, sync, lock a file to a view).
11. **Generators**: Txt2Dat, SlicerPro, PathTruder with two rails, YTruder
    radial.
12. **Measuring objects** that stay in the view, ruler, unit converter.
13. **Diagnostic render modes**: coplanarity heat map, random colours, red
    back faces, real culling, TEXMAP, stud logo.
14. **Small text tools**: SyncEdit, Draw until selection, toggle TEXMAP
    (`0 !: `), `!DATA` to and from PNG.

## Where we go further than LDPE

- Blender-style modelling: Extrude (faces, edges, individual), Bevel (edges
  and vertices), the Draw poly tool, loops, rings, boundary, sharp, select
  similar, adjust last operation, a 3D cursor with snapping.
- Find primitives (circles, studs) with Before/After, a primitive suggester
  for ring and cone bands.
- Symmetry split into a mirrored subpart, with near-miss pairing.
- Subfiles edited in place in the text (fold arrows), and in context in 3D.
- Import from LEGO building instructions (OBJ), with stud blocks.
- Autosave with recovery (LDPE has none), Show in folder, a History panel,
  a Header panel, Fix all, checks for encoding, line endings, precision and
  history order.

## Rounding: how LDPE does it, and how we do

| | LDPE | Ours |
|---|---|---|
| Dialog | X/Y/Z checkboxes, coordinate decimals (0–9, default 3), matrix decimals (0–9, default 5) | Coordinate decimals (default 4) and matrix decimals (default 5) in Settings |
| Scope | Selection (text lines or 3D); "Round (5 digits, whole file)" | Whole file only (Round all numbers), and the `precision` fix per line |
| Math | BigDecimal, HALF_UP | Exact decimals, half away from zero (the same thing) |
| Vertices | Each unique vertex is rounded once and every use moves with it, so shared corners stay shared | Per line; equal inputs round equally, so shared corners stay shared |
| Matrix | All 9 entries rounded | All 9 entries rounded |
| After rounding | No clean-up; collapsed faces are left to the checker | The same |
| Writing numbers | Trailing zeros dropped, `-0` → `0`, no scientific notation, leading zero dropped (`.5`) | Trailing zeros dropped, `-0` → `0`, no scientific notation, leading zero kept (`0.5`) |
| Smart snap on write | A `0000` or `9999` run in the decimals cuts the number there (`1.20000004` → `1.2`, `0.99999` → `1`); "precise" and "ultra-precise" modes turn this down or off | None: numbers are kept as typed |
| Inside tools | PathTruder, SlicerPro, Isecalc, Subdivide, Unificator, YTruder round to 6 / 10 | New points are rounded to the coordinate decimals |

## 3D editor

### Selection

| LDPE | What it does | Ours |
|---|---|---|
| Vertex / Surface / Line / Subpart modes (F2–F5) | What a click picks | Yes: modes 1–7, Shift+click combines |
| Only triangles / quads / lines / condlines | Narrow picking to one type | Partial: lines and condlines are modes; triangles and quads only through Select menu |
| Select all, clear | | Yes |
| All shown / with same colour / shown with same colour | | Yes: Select all and same colour skip hidden lines |
| Connected (Ctrl+J) | | Yes: Select linked |
| Touching (Ctrl+T) | Grow to what shares a vertex | Partial: Select more |
| Isolated vertices | | Yes: Loose geometry |
| Inverse | | Yes |
| Select options: same type, colour, orientation, accuracy, edge adjacency, whole subfile, except subfile content, stop at edges, hidden | | Partial: Select similar (coplanar, normal, area, perimeter, length, direction, colour, type); no stop-at-edges, whole-subfile or hidden options |
| Colour-sensitive selection toggle | | No |
| Select single vertex by coordinates | | No |
| Pick through transparent | | Yes: X-ray |
| Selection shown in text, text selection shown in 3D | | Yes, both ways and live |

### Transform and manipulator

| LDPE | Ours |
|---|---|
| Move / Rotate / Scale / Combined manipulator | Partial: G/R/S and three gizmos; no combined gizmo |
| Quick G/R/S with axis and plane locks | Yes, with typed values |
| Global / local scope | Yes: Global, Local, Normal |
| Manipulator to origin / world / average, reset | Partial: through the 3D cursor; the gizmo sits on the selection |
| Manipulator to nearest vertex / edge / face, and their normals | Partial: Normal orientation only |
| Reverse or swap manipulator axes | No |
| Camera to manipulator | Partial: Frame selection |
| Subfile to manipulator (Ctrl resets scale) | Partial: Selection to cursor; no scale reset |
| Move adjacent data | Yes |
| Arrow keys nudge; Ctrl+arrows nudge a copy | No: on hold |
| Translate / Rotate / Scale / Set X/Y/Z dialogs | Yes: Selection panel |
| Swap X/Y/Z coordinates | No |
| Align and distribute | No |
| Move on line | No |
| Slanting matrix projector | No |

### Add and create

| LDPE | Ours |
|---|---|
| Add vertex, line, triangle, quad, conditional line | Yes: Add (Shift+A) and Draw (D) |
| Distance meter, angle protractor (stay in the view) | Partial: Measure (I) shows a readout only |
| Add comment / header line from 3D | Partial: Header panel |
| Subpart from selection (copy or cut, choose the type) | Partial: always cuts, always an `s\` subpart |
| BFC winding for new surfaces | Partial: flip in the Add box |
| Insert at cursor position (toggle) | Partial: inserts go after the selection |
| Allow invalid triangles and quads | No: bent quads are split |

### Merge, split and vertex operations

| LDPE | Ours |
|---|---|
| Merge to average | Yes |
| Merge to last selected | Yes: Merge menu (M) |
| Merge to nearest vertex / edge / edge + split / face / face along a direction | Yes, within a set distance; no "face along a direction" |
| Split edges at the midpoint; split N times | Yes: Split edges, 1 to 32 cuts |
| Subdivide Catmull-Clark / Loop | Yes, and Simple; 1 to 4 levels, edge lines stay sharp |
| Smooth vertices | Yes |
| Split quads, merge triangles into quads | Yes: Split quads, Rectifier |
| Swap BFC winding | Yes: Flip (W) |
| Flip / rotate vertex order | No |
| Line ↔ conditional line | No |
| Snap to grid, Round | Yes |
| Line–line and line–surface intersection points | No |

### Colour

| LDPE | Ours |
|---|---|
| 17-slot palette bar, edit a slot, load/save/reset palette | Partial: Colours panel and searchable picker; no slot palette |
| Colour 16, Decolour, take colour from selection (pipette) | Partial: colour 16; no Decolour, no pipette |
| Random colours | No |
| Type a colour number on the keypad | No |

### Hide and show

| LDPE | Ours |
|---|---|
| Hide selection (Alt+H), Show all; hidden things are not picked | Yes: H, Shift+H, Alt+H |
| Hide / show selected text lines (Alt+H / Alt+S); hidden lines grey | Yes |
| Draw selection, Draw until selection | Partial: Draw only the selection |
| Marker for subfiles that draw nothing | No |

### Clipboard

| LDPE | Ours |
|---|---|
| Copy, cut, paste, delete in 3D | Yes: through the system clipboard as LDraw lines |
| Move adjacent data off on paste | No |

### View and rendering

| LDPE | Ours |
|---|---|
| Render modes: no culling, random colours, green/red BFC, red back faces, real culling, LDraw standard with TEXMAP, special condline mode, coplanarity heat map, wireframe | Partial: Solid, Smooth, Unlit, Wireframe, BFC colours, every condline |
| Lights, smooth shading | Yes |
| Stud logo | No |
| Show/hide edge lines and condlines; always black lines | Partial: toggles and colours; no "always black" |
| Mesh lines; subfile mesh lines | Partial: Wires on faces |
| Vertex dots; hidden vertices; condline control points | Partial: dots and subfile rings; no control-point dots |
| Anaglyph 3D | No |
| Axes (corner or centred), labels | Partial: corner gizmo |
| Standard views | Yes |
| Lock rotation, roll the view | No |
| Zoom, invert wheel | Yes |
| Near / far clipping | No |
| Grid, 3D grid, grid size | Yes |
| Ruler | No |
| Background image and Calibrate | No |
| Primitive substitution, curve quality | No |
| `!LPE CSG` | No |
| Line thickness | Yes |
| Pan at the view border | No |

### Several views and layout

| LDPE | Ours |
|---|---|
| Split the 3D view, close a view, sync zoom/pan/manipulator, lock a file to a view | No: one 3D view |
| Text and 3D tabs in sync | Yes |
| Resizable, rearrangeable areas | Yes: dockable panels |
| Separate text windows | Partial: dockable, not separate OS windows |
| Icon and interface size | Yes |

### Files and projects

| LDPE | Ours |
|---|---|
| New, open, save, save as, save all, recent files | Yes |
| New part draft | No |
| Open STL | No: we import OBJ from LEGO instructions |
| Export a zip with dependencies | No |
| Projects (new, open, save) | No |
| Sync folders; notice changes made on disk | Partial: changes to open files and subfiles are noticed (reload, or keep mine); no folder sync |
| Rename / move updates `0 Name:` | Partial: a check offers the fix |
| Revert, close | Yes |
| Drop files from the OS onto the window | Yes: `.dat`, `.ldr`, `.mpd` open; `.obj` imports (File > Import OBJ, with units and up axis) |
| Save a data snapshot | No |
| Autosave | Yes (LDPE has none) |

### Snapping

| LDPE | Ours |
|---|---|
| Move/rotate/scale snap with Coarse/Medium/Fine/Plate presets | Partial: grid step, and snapping to vertex, edge, edge middle and face (Blender style); rotate 15° and scale 0.1 fixed |
| Warning below 0.001 | No |
| Unit converter (LDU, mm, inch, stud) | No |

### Preferences and keys

| LDPE | Ours |
|---|---|
| Author, folders, license, theme | Yes |
| Language | No |
| Mouse layouts; keys standing in for mouse buttons | Partial: two schemes, Alt+drag orbits |
| Download categories.txt and LDConfig.ldr | No |
| Save/load/reset all settings | No |
| Customisable keys with a conflict warning | Yes |

## Geometry tools

| LDPE tool | What it does | Ours |
|---|---|---|
| PrimGen2 | Circle, disc, ndis, truncated ndis, chord, cylinder, ring, cone, torus, tndis; any divisions/segments, CW or CCW | Partial: edge, disc, ndis, chord, cyli, ring, con at 8/16/48; no torus, tndis, tang, cylo/cylc/cyls, custom divisions, CW |
| Rings and Cones | Fill r1 → r2 with ring or cone primitives | Yes, by suggestion in the Primitives panel |
| Txt2Dat | Text in a font to triangles | No |
| YTruder | Extrude lines: distance, mirror, project to plane, radial | Partial: no radial |
| PathTruder | Sweep along two rails with transitions, twist | Partial: one profile on one path |
| Lines2Pattern | Fill a flat outline | Yes (also holes and quads) |
| Edger2 | Edge, condline and unmatched lines with three angles, precision, scope | Yes; no precision setting, no warped-quad option, no "unmatched only" |
| Unificator | Merge near vertices, snap to subfile vertices | Partial: no snap to subfile vertices |
| Rectifier | Triangles to quads; quads to `rect` primitives | Partial: no `rect` primitives |
| Mesh reducer | Remove needless edges, keep colours or not | Partial: flat areas of one colour only |
| T-junction finder | Find, fix, fix aggressively | Yes: find, fix, fix all |
| Surface overlap finder | | Yes: `overlap`, with the Parts Tracker's tolerances |
| Smooth vertices | Iterations, factor, preview | Yes: iterations and factor in the adjust box |
| Round | Per-axis, selection | Yes |
| Sort | By type and/or colour | Yes: text bar |
| Intersector | Cut faces along intersections; colourise | Yes; no colourise |
| Isecalc | Edge lines where faces meet | Yes |
| SlicerPro | Project a pattern onto a surface and cut it | No (our Slice cuts along a plane) |
| SymSplitter | Sort front / between / behind a plane | Different: our Symmetry split makes a mirrored subpart |
| Inline, inline recursively, inline linked (revertible) | | Partial: one level; our fold-in-place instead of linked |
| Calibrate | Scale a background image | No |

## Text editor

| LDPE | Ours |
|---|---|
| Highlighting, problem underlines | Yes |
| Selected vertex marked in the text | Yes |
| Text selection shown in 3D | Yes |
| SyncEdit (one vertex typed, every use changes) | No |
| Follow a reference | Yes: unfold in place, open in context |
| Find / replace | Yes: Ctrl+F, Ctrl+H |
| Sort | Yes |
| Move lines up/down | Yes: Alt+Up, Alt+Down |
| Toggle comment (`0 // `), toggle TEXMAP (`0 !: `) | Partial: toggle comment (Ctrl+/) |
| Hide / show lines, Draw selection, Draw until selection | Partial: no Draw until selection |
| Insert history, keywords, reference (plain, mirrored) | Yes: text bar |
| Font size keys | Partial: Settings |
| Inline (three modes), compile linked data | Partial |
| Flip winding | Yes |
| Round selection; round whole file to 5 | Yes |
| Split quads, merge to quads, Unrectify | Partial: no Unrectify |
| Move/rotate the selected lines by the snap step | No |
| Colour buttons on the selected lines | Yes: colour picker |
| Import/export `!DATA` as PNG | No |

## Problems and quick fixes

The problems list: LDPE groups by Hints, Warnings, Errors and Duplicates, and
offers Quick fix, Quick fix similar, Inspect, Inspect similar and Copy problem
info. Ours groups by problem type, worst first, with a fix per problem, Fix
similar, Select similar, Copy problem info, Fix all and a quick-fix key
(Ctrl+.). **Yes.**

| LDPE check | Ours |
|---|---|
| Unknown line type, bad numbers, bad colour, wrong line type | Yes: `syntax`, `unknown-colour` |
| Wrong argument count (fix pads) | Partial: no fix |
| Bad TEXMAP | No |
| `/` in a reference (fix to `\`) | Yes: `reference-slash`, with a fix |
| Recursive reference | Yes: `self-reference`, and `recursive-reference` through other files |
| File not found | Yes: `missing-file`, `unsaved-subfile` |
| `~Moved to` reference (fix to the new part) | Yes: `moved-to`, with a fix |
| Singular matrix (fix) | Partial: no fix |
| Flat subfile with INVERTNEXT (fix to −1 scale) | Yes: `flat-invertnext`, with a fix |
| INVERTNEXT misuse | Yes |
| Flat subfile scaled on an axis | Yes: `flat-scaled`, skipping subfiles flat at 0 and even scales |
| Empty subfile | Yes: `empty-subfile`; `empty.dat` placeholders pass |
| Identical vertices, collinear, hourglass, concave, not coplanar | Yes, with fixes |
| Identical control points | Yes |
| Duplicate lines | Yes, with a fix |
| Invisible conditional line | Yes: `invisible-condline`, with a fix |
| Dithered colour | Partial: as unknown colour |
| Upper case or spaces in subfile names | Yes: `reference-case` (fix) and `reference-space`, library files only |
| Inlining relic, unofficial meta, `!LPE TODO`, `!LPE CONST` | Partial: `!LPE VERTEX` only |
| MLCad BFC relics (fix) | Yes: `bfc-mlcad`, with a fix |
| CW winding, repeated CERTIFY | Yes |
| Line colour should be 24 | Yes, with a fix |
| Faces should not be 24 | Yes |
| Scientific notation | Partial: `number-format` covers leading and trailing zeros |
| `0 /` comment (fix to `0 //`) | Yes: a fix on `body-meta` |

### Header

| LDPE check | Ours |
|---|---|
| Missing title, name, author, type, license, BFC (each with an insert fix) | Yes, apart from the title (nothing to fill it with); the author comes from Settings |
| Missing `Unofficial_` | No |
| Bad UPDATE, type/folder and name/folder mismatches, subpart tilde | Yes |
| Duplicated header lines | Yes: `header-duplicate`, a fix for exact repeats |
| Misplaced header lines, split blocks | Partial: one `header-order` problem with Tidy |
| History order | Yes |

## Library and projects

| LDPE | Ours |
|---|---|
| Tree: Project, Unsaved, Unofficial, Official; parts, subparts, primitives, 48 and 8 | Partial: one searchable list with kind filters |
| Tree menu: open, close, rename/move, copy to unofficial, revert, save | No |
| Drag a part or primitive into the view or text | Partial: double-click inserts |
| Primitive browser with previews | Partial: the Primitives panel generates and suggests |
| Projects | No |
| Part review from the Parts Tracker | No |
| Download categories.txt, LDConfig.ldr | No |
