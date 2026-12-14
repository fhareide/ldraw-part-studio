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
- Issues are listed below; click one to jump to its line, or use its fix button.
- View menu: BFC view (green front, red back, blue uncertified), edge lines and
  conditional lines on or off.
- Controls: left-drag to orbit, right/middle-drag or Shift+left-drag to pan,
  wheel to zoom, F to frame. Ctrl+O to open, Ctrl+S to save (the file's own line
  endings are kept).

### Editing in 3D

Every 3D edit is written back to the text as line edits and is one undo step
(Ctrl+Z / Ctrl+Y cover typing and 3D edits alike).

- **Modes:** 1 = primitives (pick lines), 2 = vertices. Ctrl/Shift+click adds
  to the selection, Ctrl+drag selects with a box, Esc clears.
- **Move (G):** moves the selection with the mouse, live in the text. X/Y/Z
  lock an axis, the grid snaps the offset, click or Enter finishes, Esc or
  right-click cancels.
- **Shared vertices:** moving a vertex moves it in every line that uses that
  exact point, so corners stay joined.
- **Tools:** Create (N) a line, triangle or quad from 2-4 picked vertices
  (turned to face the camera, so BFC is right); Cond for conditional lines;
  Merge (M) onto the first vertex; Snap to grid; Flip (W) winding, or
  INVERTNEXT for subfiles; Delete.
- **Transform window:** numeric move, rotate, scale and mirror about the
  selection centre, and exact vertex coordinates. Mirroring flips polygon
  winding to keep BFC; subfile references need no change.

### Geometry tools

In the Geometry window (toolbar or Tools menu), on the whole file or only the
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
| `not-coplanar` | warning > 1Â°, error > 3Â° | split into two triangles |
| `duplicate` | error | delete |
| `singular-matrix`, `missing-file`, `self-reference` | error | |
| `cond-controls-identical` | error | |
| `bfc-syntax`, `bfc-invertnext`, `bfc-certify-late` | error | |
| `bfc-uncertified`, `bfc-certify-repeated` | warning | |
| `bfc-cw`, `precision`, `mixed-line-endings` | info | round (precision) |
| `header-*` (title, Name, Author, !LDRAW_ORG, !LICENSE, order, !HISTORY) | error/warning | Name: from file name |
| `encoding` | warning | |

## Results on the official library

37,000 files and 8 million lines are parsed and checked in about 3 seconds.
All files read back byte for byte, with no header, colour or missing-file
issues reported. It finds a small number of real problems in official files
(duplicate edges, a repeated `BFC CERTIFY` after geometry, thin concave quads).

## Open calibration questions

These defaults were chosen without the Parts Tracker's exact values, and
should be matched to the official checker:

- Coplanarity: 1Â° warning and 3Â° error give about 17,000 warnings and 124
  errors in official parts.
- Collinearity: a triangle angle below 0.025Â° flags 124 slivers in 28 official
  parts.
- Precision: 4 decimals for coordinates and 5 for matrices are only reported as
  info.

## License

MIT, see [LICENSE](LICENSE).

