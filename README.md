# LDraw Part Studio

A fast, modern LDraw part editor written in Rust. Phase 1 is the core library
and a command-line checker; the editor (linked text and 3D views) builds on it.

## Design rules

- **The text is the source of truth.** Every line keeps its exact original
  text. Edits (yours, or from the 3D view later) replace whole lines, so lines
  you did not touch never change. Reading and writing the full official library
  gives back identical bytes.
- **Numbers are exact decimals, not floats.** Rounding works on the decimal
  digits (half away from zero), so `0.0005` to 3 places is always `0.001`.
- **Fixes are text edits.** Every automatic fix is a list of line edits that
  can be previewed and undone like any other edit.

## Layout

| Crate | What it is |
| --- | --- |
| `crates/ldps-core` | Parser, document model, exact decimals, rounding, checks, header rules, library lookup, LDConfig colours |
| `crates/ldps-cli` | The `ldps` command |
| `crates/ldps-app` | The editor: text and 3D views of one file, kept in sync (egui + wgpu) |

## The editor

```
cargo run --release -p ldps-app -- path/to/part.dat
```

- Every keystroke re-parses, re-checks and rebuilds the 3D view (subfiles stay
  cached), typically in a few milliseconds.
- The cursor or selection in the text highlights the matching geometry in 3D.
  Clicking geometry in 3D selects the line that drew it (for subfiles, the
  type 1 line).
- Problems are listed in their own panel; click one to jump to its line, or use
  its fix button.
- Controls: left-click picks, left-drag selects with a box (left to right:
  fully inside; right to left: touching; Shift adds, Ctrl removes). Right-drag
  or Alt+left-drag orbits; middle-drag, Shift+right-drag or Alt+Shift+left-drag
  pans (Settings can swap right and middle); the wheel zooms towards the mouse.
  Help > Keyboard shortcuts lists everything.

### The window

- **Panels:** Text, 3D view, Problems, History, Selection, Geometry tools,
  Colours and Parts library are tabs that can be dragged, split, stacked and
  closed. The Window menu reopens them and resets the layout, which is saved
  between sessions.
- **Menus:** File (with Open recent), Edit, Select, View, Geometry, Tools,
  Window and Help. There is no tool bar: the search box at the right of the
  menu bar opens the command palette (Ctrl+Shift+P). Every command has one
  entry point, so menus, the palette and shortcuts all do the same thing.
  Panels keep their own commands in a ⋯ menu.
- **Settings (Ctrl+,):** library folder, author and licence for new parts,
  autosave, theme, interface scale (Ctrl+Plus / Ctrl+Minus / Ctrl+0), accent
  colour, editor font, mouse scheme, display options, background colours,
  precision and check angles, tool defaults, and every keyboard shortcut.
  Searchable; changes apply on Save.
- **Safety:** unsaved changes are kept in an autosave every few minutes and
  offered back at the next start; closing, New and Open ask before throwing
  changes away.
- **Parts library:** search parts, primitives and subparts by name or title;
  double-click to insert a reference after the selection.
- **Colours:** click to recolour the selection; right-click sets the colour
  the 3D view uses for 16.
- **3D view:** faces, edge lines and conditional lines drawn as LDraw
  specifies: quads split on the 1-3 diagonal, BFC with mirrored matrices,
  INVERTNEXT and NOCLIP, uncertified faces two-sided, colours 16 and 24
  inherited, and conditional lines tested on the GPU every frame. Lines have a
  set width (Settings > 3D view), and conditional lines are drawn in a colour of
  their own (blue by default; off draws them in their LDraw colour). View menu:
  wireframe (Z: the sides of every face plus edge and conditional lines), every
  conditional line (Shift+C), BFC colours (B), smooth shading (curved where
  conditional lines say so), lighting.
- **3D view header** (as in Blender): what a click picks (vertices 1, edge
  lines 2, conditional lines 3, faces and subfiles 4, everything 5;
  Shift-click combines types), grid step, X-ray (Alt+Z: pick through faces),
  Persp/Ortho (O), an **Overlays** popover (edge and conditional lines, wires
  on faces, BFC colours, dots on all vertices (V), axis gizmo, the part around
  a subfile, statistics) and shading buttons: wireframe, solid, solid smooth
  (Unlit is in View > Shading). The normal view is solid with thin wires on
  every face.
- **Edit in place** (E, the header button after the select icons): a click
  on a subfile of your own (open in a tab or next to the part; never a library
  file or primitive) switches the editor to that file and selects there; the
  text editor, selection and undo follow, and the camera stays where it is.
  The subfile is drawn where its copy sits, with the rest of the part solid
  around it. A click on the part goes back; a click on another copy of the
  same subfile edits that copy. Library files and primitives belong to the
  file that references them.
  Every copy of the subfile changes as you edit, and shows the selection
  and the selected vertices too.
- **Select modes:** Vertex, Edge and Face (keys 1–3), as in any 3D program,
  then the LDraw line types 2 (edge lines) and 5 (conditional lines) (keys 4
  and 5), and Everything (6). An edge is any side of a triangle or quad, or any
  line. Picking it selects its two vertices, so Move carries both, and the
  faces and lines that share them follow. Selected edges are drawn bold.
- **Move, rotate and scale** as in Blender:
  - **Keys:** G, R and S start a move, turn or scale with the mouse. G, R and S switch between them while it runs. A click or Enter keeps the change; Esc or a right-click cancels it.
  - **Axis locks:** X, Y or Z locks to that axis in the file's own axes. Pressing it again locks to the same axis in the chosen orientation (Normal while that is Global), and a third press removes the lock. Shift+X/Y/Z locks to the plane of the other two axes.
  - **Guide line:** a locked axis shows a line through the selection, with ticks where a move can land and longer ticks every stud (20 LDU).
  - **Snapping:** moves follow the grid, turns go in 15° steps and scales in steps of 0.1. Shift gives finer steps (a tenth of the grid, 1°, 0.01); Ctrl gives no steps.
- **Draw** (D, or the pen button), like Blender's Poly Build:
  - **Faces from edges:** a click near an open edge (a face's border, or an edge line with no face) adds a triangle from it, with a preview. The next click on the triangle's new side makes the pair a quad when the four points are flat.
  - **Lines:** away from open edges, clicks draw a chain of edge lines. Enter, a right-click or Esc ends the chain.
  - **Extrude:** dragging an open edge pulls out a quad.
  - **Fill and bridge:** F fills the next face along a hole. B on one edge and then B on another bridges the two.
  - **Delete:** Shift+click deletes the line or face under the pointer.
  - **Snapping:** points snap to vertices, then to edges and their middles, then to the grid on the working plane. Ctrl turns snapping off, X/Y/Z lock the direction from the last point, and a typed number sets the length.
  - **Working plane:** by default, the face under the pointer, otherwise the world plane facing the view. It can also be a fixed world plane, the selection's plane, or a picked face. A patch of grid shows it around the pointer.
  - **Edge lines:** new faces get edge lines on open edges and folds, and conditional lines on gentle folds. Lines that end up inside a flat surface are removed.
- **Gizmo** on the selection: arrows to move, rings to rotate, or handles to scale. Drag one to work along that axis; the middle handle moves freely, scales evenly, or (the outer ring) turns about the view.
  - **Switching:** the header buttons or Shift+G/R/S pick the gizmo, and picking the one shown hides it.
  - **Orientation:** Global (the file's axes), Local (a selected subfile's own axes) or Normal (along the selected faces' normal, with X along a selected edge). Pick it in the header, press comma, or click its name under the gizmo.
- **Select modes change the view** (as in Blender): vertex mode puts a clear
  dot on every vertex (faint where hidden behind faces); edge line and
  conditional line modes draw those lines wider (conditional line mode shows
  every one, so hidden ones can be picked); face mode puts a dot in the middle
  of every triangle and quad.
- **Axis gizmo** in the top-right corner: click an axis to look along it.
- **Vertex window:** selecting vertices shows a floating box below the gizmo
  with X, Y and Z (the middle point for several). Enter or a drag moves them.
  With one vertex it says how many lines use it; with two, their distance.
- **Subfile vertices:** in vertex mode the corners drawn by subfiles, library
  files and primitives included, show as hollow rings. They can be picked to
  measure, build faces from or fit primitives to, but they are read-only.
- **Adjust last tool:** after Edger, Unificator, Rectifier, Slice or
  Intersector runs from a menu, its options float over the bottom left of the
  3D view; changing one runs the tool again in place of its last step.
- **Views:** Front, Top, Left, Iso and the others snap to an orthographic view
  (top and bottom look exactly straight down and up); orbiting goes back to
  perspective. O switches between the two by hand.
- Settings, the layout and the keymap live in `%APPDATA%\LDraw Part Studio`,
  `~/Library/Application Support/LDraw Part Studio` or
  `~/.config/ldraw-part-studio`.

### Editing in text and 3D together

- Selected vertices are highlighted behind their x y z values on every line
  that uses them, and lines selected in 3D get a tinted row, so the text shows
  exactly what a move will change.
- Each line's colour number has a box behind it filled with that colour (16
  and 24 in the main colour and its edge colour).
- **Move adjacent data** (Edit menu, the Adjacent button, on by default):
  moving, rotating, scaling or mirroring lines also moves the edges,
  conditional lines and faces on the same points, so nothing tears open. With
  it on, the vertices that will come along are highlighted in the text too.

### Subfiles in context

Files open as tabs. Ctrl+click (Cmd+click on a Mac) the file name in a type 1
line, or press Alt+Enter on it, to open that subfile in its own tab. The 3D
view then draws the whole part faded around one copy of the subfile, in that
copy's coordinates, so every tool works on the subfile while you see where it
sits. `<` and `>` step through the copies; mirrored copies are marked. Edits
show in every copy and in the part's tab at once, before anything is saved
(File > Save all writes them). Library files open locked until you choose
"Edit anyway".

### Platforms

Windows, macOS and Linux from the same code (eframe and wgpu: Direct3D 12 or
Vulkan, Metal, Vulkan or OpenGL). `.github/workflows/ci.yml` checks formatting,
clippy and tests on any of the three; `release.yml` builds a Windows zip, a
universal macOS `.app` in a `.dmg` and a Linux tarball.

### Editing in 3D

Every 3D edit is written back to the text as line edits and is one undo step
(Ctrl+Z / Ctrl+Y cover typing and 3D edits alike).

- **Modes:** 1 = primitives (pick lines), 2 = vertices. Ctrl/Shift+click adds
  to the selection, a left-drag box selects in either mode, Esc clears.
- **Move (G):** moves the selection with the mouse, live in the text. X/Y/Z
  lock an axis, the grid snaps the offset, click or Enter finishes, Esc or
  right-click cancels.
- **Shared vertices:** moving a vertex moves it in every line that uses that
  exact point, so corners stay joined.
- **Tools:** Create (N) a line, triangle or quad from 2-4 picked vertices
  (turned to face the camera, so BFC is right); Cond for conditional lines;
  Merge (M) onto the first vertex; Snap to grid; Flip (W) winding, or
  INVERTNEXT for subfiles; Delete.
- **Selection panel:** numeric move, rotate, scale and mirror about the
  selection centre, and exact vertex coordinates. Mirroring flips polygon
  winding to keep BFC; subfile references need no change.

### Primitives

The Primitives panel (Window menu) turns a shape into the primitive lines
that draw it. Pick a kind (circle, disc, negative disc, chord, ring, cylinder,
open or closed cylinder, cone, sphere), its centre, axis, radii, height and how
much of a circle, or press **From selection** to fit a circle through the
selected vertices or lines: centre, radius, axis and arc are filled in.

It follows the library's rules and checks every file name against your library:

- Fractions are named the LDraw way (`1-4`, `3-16`, `2-4` for a half) and the
  resolution is picked from the angles: standard (16 segments) for multiples of
  22.5°, hi-res `48/` for multiples of 7.5°, or the one you choose.
- An arc with no file of its own is made from ones that exist
  (`7-16cylc` = `3-8cylc` + `1-16cylc`, the second turned to follow on).
- Rings and cones use the `ringN`/`conN` whose shape matches (inner / width =
  N) and are scaled; when none does, the band is split into ones that do, with
  edges that stay round to 4 decimals. A cone's bands are stacked at the right
  heights.
- Spheres are built from octants (`1-8sphe`, `2-8sphe`, `4-8sphe`).
- The matrix always keeps the primitive's handedness, so nothing is mirrored.

The lines are shown before they go in, with notes on any split, and are
inserted after the selection as one undo step.

### Header

The Header panel (Window menu) shows every header line as a field, so the
header can be written without a separate program. It stays in step with the
text both ways: change a field and only that line changes (a missing line is
added where the specification puts it, an emptied one removed); type in the
text and the fields follow. A burst of typing in a field is one undo step.

- **Description, Name, Author:** *From file* fills `Name:` with the file name
  and the folder its type belongs in (`s\`, `48\`, `8\`); *Me* fills the author
  from Settings > General.
- **Type:** Unofficial, the type, the Alias and Flexible Section qualifiers, and
  the release (`ORIGINAL` or `UPDATE YYYY-RR`).
- **Licence, BFC, Category:** chosen from the official lists. Category shows
  what the description already implies.
- **Help, Keywords:** one header line per row.
- **Command line, Preview, History:** history as a table; *Add history line*
  adds today's date and your user name.
- **Tidy** puts the header in the standard order with a blank line between
  groups. Other comments among the header lines keep their order below it.
- A file with no header gets an **Add a header** button: name and type from
  the file's folder, author and licence from Settings, `BFC CERTIFY CCW`.

The header's problems are listed under the fields, with their fixes.

### Geometry tools

In the Geometry window (or the Tools menu, with the adjust-last-tool box), on the whole file or only the
selection. Each run is one undo step; original vertices are never rounded,
only new points.

- **Edger:** adds missing edge lines (folds above an adjustable angle, 50° by
  default, so 8-segment curves stay soft), conditional lines on softer folds,
  and edge lines on open boundaries. Faces inside referenced primitives count
  as neighbours, and lines that already exist, including ones that cover several
  face edges at a T-junction, are not repeated.
- **Unificator:** merges vertices closer than a tolerance onto the cleanest
  value of each group, and removes lines that collapse.
- **Rectifier:** joins flat neighbouring triangles of the same colour into
  convex quads with the same winding, and removes the conditional line inside.
- **Slice:** splits faces, edges and conditional lines along an X, Y or Z plane.
- **Intersector:** cuts the selected faces (and optionally the faces they
  cross) where they pass through each other, and adds edge lines along the cuts.

- **Isecalc:** edge lines where the selected faces pass through other faces,
  without cutting anything.
- **Ytruder:** extrudes the selected edge lines into faces along X, Y or Z: by
  a distance, down to a plane, or to their mirror image across a plane.
- **PathTruder:** sweeps a profile (edge lines drawn where the path starts)
  along a path of edge lines, with mitred corners.
- **Lines2Pattern:** fills closed outlines of edge lines with faces; outlines
  inside the biggest one are holes. Flat triangle pairs become quads.
- **Mesh reducer:** removes points inside flat areas of triangles of one
  colour, leaving points on edge lines, quads and borders alone.
- **Split quads** into triangles along the shorter diagonal.

The building tools can add edge and conditional lines to the faces they make,
with the edger's angle, in the same undo step.

### Import from LEGO instructions

**File > Import from LEGO instructions** (Ctrl+Shift+I) finds parts in LEGO's Building Instructions that are not yet in LDraw and turns their base mesh into a new part. It works with [tex2ldraw](https://github.com/fhareide/tex2ldraw-releases), which does the search and the download.

- **Search** by part (number, name, print or set) or by set, as you type. Results show element photos. Moulds that LDraw lacks are listed first and marked, and a check box can hide the ones LDraw already has.
  - The search runs in Part Studio, over an index tex2ldraw writes: `tex2ldraw-cli index`, about 13 MB, kept in the settings folder. Each search takes about 10 ms.
  - tex2ldraw writes the index again in the background when it is a day old, or when you press **Update index**.
- **Pick an element** and choose **Import base mesh**. The part opens in unsaved tabs, in `parts/` and `parts/s/` of the work folder:
  - LEGO's mesh is welded;
  - each moulded colour becomes a subpart, referenced in its colour, with edge lines on the borders between colours;
  - generated studs become `stud.dat`;
  - flat triangle pairs become quads;
  - edge and conditional lines are added by fold angle.
- **Prints stay in tex2ldraw.** Only the plain mould is imported.
- **Settings > General > Import from LEGO instructions** sets the tex2ldraw command and the work folder.
  - When the command is empty, Part Studio looks for `tex2ldraw-cli` on the PATH, then a `tex2ldraw` checkout with its `.venv` next to Part Studio, then `tex2ldraw cli`.
  - It asks for the work folder on the first import if none is set.

### Subfile tools

- **Inline:** replaces the selected type 1 lines with what their files draw,
  placed, coloured (16 becomes the line's colour) and with windings turned
  where the placement mirrors or `BFC INVERTNEXT` asks for it.
- **Move to new subfile:** moves the selection into a new subpart
  (`s\<part>s01.dat`, with a header) and puts one reference in its place.
- **Split into mirrored subpart** (SymSplitter): for a part that is symmetric
  across a plane, lines whose mirror image is also in the file move to a new
  subpart, and both halves become two references to it, one mirrored. Studs
  stay in the part, because a mirrored stud mirrors its logo.

New subparts open in a tab drawn inside the part, unsaved until you save them.

- **Measure** (I): the distance between two selected vertices, the angle at
  the middle of three, the length of an edge line or the angle between two.
- **Primgen** (Primitives panel): writes a primitive file for any fraction of
  edge, disc, negative disc, chord, cylinder, ring or cone, at 8, 16 or 48
  segments, with the official layout: the unit circle rounded to 4 decimals and
  then scaled, conditional lines with tangent controls at open ends, chords as
  quad strips, and a header with your name and licence. Compared with the
  library's own files, 238 of 356 come out the same shape for shape; the rest
  differ only in where conditional lines put their control points, which the
  library itself does two ways.

Measured on official parts with their edges removed, the edger put back 94% of
the authors' conditional lines. It matched 61% of their edge lines exactly; most
of the rest differ only in where a line is split, or in which angle the author
called hard. On 300 random parts the rectifier made 260 quads and added no new
check warnings.

## Usage

```
cargo build --release
target/release/ldps check part.dat                  # problems (warnings and errors)
target/release/ldps check parts/ --min info --json  # a whole folder, as JSON
target/release/ldps fix part.dat --write            # apply all automatic fixes
target/release/ldps fix part.dat --code bowtie      # only some fixes (prints result)
target/release/ldps fix parts/ --header --write     # fix the header of every file in a folder
target/release/ldps round part.dat --coords 3 --matrix 4 --write
target/release/ldps tool edger part.dat --write      # add missing edge/conditional lines
target/release/ldps tool unify part.dat --tolerance 0.01
target/release/ldps tool rectify part.dat --write
target/release/ldps tool slice part.dat --plane x=10
target/release/ldps scan                            # whole-library report
```

The library is found from `--library`, `$LDRAWDIR`, or common locations such as
`Documents/LDraw`. It is used for missing-file and colour checks.

## Checks

| Code | Severity | Fix |
| --- | --- | --- |
| `syntax` | error | |
| `unknown-colour`, `edge-colour-on-face` | error | colour 16 for faces |
| `identical-vertices` | error | delete, or quad to triangle |
| `collinear` | error | delete, or quad to triangle |
| `bowtie` | error | reorder vertices |
| `concave` | error | split into two triangles |
| `not-coplanar` | warning > 1°, error > 3° | split into two triangles |
| `duplicate` | error | delete |
| `singular-matrix`, `missing-file`, `self-reference` | error | |
| `cond-controls-identical` | error | |
| `bfc-syntax`, `bfc-invertnext`, `bfc-certify-late` | error | |
| `bfc-uncertified`, `bfc-certify-repeated` | warning | |
| `bfc-cw`, `precision`, `mixed-line-endings` | info | round (precision) |
| `header-title`, `header-name`, `header-author`, `header-license` | error | |
| `header-name-mismatch` | error | Name: from file name |
| `header-type`, `header-history` | error/warning | |
| `header-order` | warning (info for optional lines) | tidy the header |
| `header-name-folder`, `header-type-folder` | warning | folder or type from the file's place |
| `header-description` | warning/info | `~` for subparts, `=` for aliases, pad sizes (`Brick  2 x  4`), tabs |
| `header-category` | warning | |
| `header-keywords` | info | remove repeats, rewrap at 80 characters |
| `header-preview` | warning | remove the default `!PREVIEW` |
| `header-obsolete` | warning | `0 LDRAW_ORG` to `0 !LDRAW_ORG` |
| `header-help`, `header-needs-work` | info | |
| `encoding` | warning | |

## Results on the official library

37,000 files and 8 million lines are parsed and checked in about 3 seconds.
All files read back byte for byte, with no header, colour or missing-file
issues reported. It finds a small number of real problems in official files
(duplicate edges, a repeated `BFC CERTIFY` after geometry, thin concave quads).

## Open calibration questions

These defaults were chosen without the Parts Tracker's exact values, and
should be matched to the official checker:

- Coplanarity: 1° warning and 3° error give about 17,000 warnings and 124
  errors in official parts.
- Collinearity: a triangle angle below 0.025° flags 124 slivers in 28 official
  parts.
- Precision: 4 decimals for coordinates and 5 for matrices are only reported as
  info.

## License

MIT, see [LICENSE](LICENSE).

