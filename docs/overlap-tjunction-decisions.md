# Overlapping faces and T-junctions: decisions

Task 3 of `ldpe-tasks.md`. Answers to the open questions, 16 December 2026.

## Sources

- "Parts Tracker Submit Validation Checks and Automatic Corrections"
  (library.ldraw.org) lists "Planar Type 3 or 4 geometry that overlaps" as an
  error, without numbers.
- The tracker's own code, `ldraw-org/ldraworg-library` on GitHub (MIT
  licence), gives the numbers and the method: `config/ldraw.php`
  (`overlap_plane_distance` 0.001, `overlap_depth` 0.01),
  `app/Services/LDraw/PolygonOverlapFinder.php` and
  `app/Services/Check/PartChecks/NoOverlappingPolygons.php`. The overlap check
  here follows that method, so a part passes here when it passes there.
- The "General" chapter of the Official Parts Library Standards: overlapping
  coplanar polygons must be removed where possible.

## Overlapping faces (`overlap`)

- **Every file, as an error.** Like the other geometry rules (duplicates,
  collinear faces), not only files with an official header.
- **Tolerances as on the tracker**: the two faces' normals within the
  coplanar warning angle (1°, either way round, so back-to-back faces
  overlap too), every corner of one within 0.001 LDU of the other's plane,
  and an overlap is ignored up to 0.01 LDU deep (rounded coordinates cause
  slight ones). Colour does not matter.
- **Only valid faces take part**: no repeated corners, not collinear, and
  quads convex and bent by no more than the coplanar error angle. Those
  faces already have their own error.
- **Each face is reported once**, against the first earlier face it overlaps
  ("overlaps line 12"), as the tracker does.
- **Exact copies are reported once**, as `duplicate` (with its Delete fix),
  not as an overlap too. Every other overlap (a triangle inside a quad, two
  faces sharing part of their area, a copy shifted by 0.0001) is `overlap`.
- **Texmap**: a face in a `!TEXMAP` block's textured section and one in the
  same block's fallback are never drawn together, so they may overlap.
  Geometry in `0 !:` lines takes part, as on the tracker.
- **Subfiles are not resolved**, as on the tracker: primitives may overlap
  faces a little.
- **No fix.** Which face should go, or how to cut them, is the author's
  call.
- **Speed**: faces go into a grid over the part's two longest axes, about
  eight faces to a cell, so only neighbours are compared.

## T-junctions

A T-junction is a vertex that lies on another face's edge without being one
of its corners. An experienced LDraw author's view, which these rules
follow: T-junctions on a hard edge, and those where the vertex is exactly on
the edge, never caused visible trouble. Cracks show when the vertex is a
little off the edge on a smooth or flat surface.

- **Risky T-junctions** are what Find and Fix act on: the vertex is off the
  edge by more than 0 (1e-6 LDU) and at most 0.01 LDU (the tracker's
  rounding depth), more than 0.01 LDU from both ends of the edge, and no
  edge line (type 2) runs along the edge there.
- **Fix all T-junctions** (LDPE's "fix aggressively") also splits faces at
  vertices exactly on an edge and along hard edges.
- **Which vertices count**: the corners of the file's own triangles and
  quads, and the vertices of referenced subfiles (a cylinder primitive
  meeting a flat face). Only the file's own faces are split. Edge lines from
  subfiles count as hard edges.
- **How a face is split**: at the vertex itself. A triangle becomes two
  triangles. A quad keeps a quad where it can: a triangle is cut off at the
  new point and the rest stays a quad (A-P-D and P-B-C-D), using whichever
  of the two cuts leaves the larger smallest angle. Several points split
  one after the other. The winding and the colour stay the same.
- **A warning in the Problems panel is an option** (Settings > Precision and
  checks > "Warn about T-junctions", off by default): one `t-junction`
  warning per face, with a fix that splits it. The tracker does not reject
  T-junctions, so this is not on unless asked for.
- **Scope**: the Tools menu entries act on the whole file, or on the
  selection when "Selection only" is ticked in the Tools pane.

## Official parts

Run over the official library at `C:\Users\FGH\Documents\LDraw` (36,967
files in `parts` and `p`) with the ignored tests `library_survey` in
`crates/ldps-core/src/overlap.rs` and `tjunction_survey` in
`crates/ldps-core/src/tjunction.rs`:

- **Overlaps**: 586 files, 2,239 faces, none in primitives. The ones looked
  at are real overlaps, not false hits: two-colour pattern patches laid over
  each other (`777s08.dat`, `973pb9.dat`), grille bars crossing (`4151b.dat`),
  a quad inside another (`30095.dat`), and overlapping quads on curved
  surfaces (`539.dat`). The method is the tracker's, so it flags what the
  tracker would flag; these older parts were released before the check.
  Exact copies are not counted here (they are `duplicate`).
- **T-junctions** (own faces only): 100,571 in all, 22,789 risky (just off a
  soft edge) in 1,461 files. That many exact or hard-edge ones is why only
  the risky ones are found by default, and why the warning is opt-in.
- **Speed**: the largest official part (`4510086c.dat`, a sticker with
  28,000 coplanar faces, the worst case) takes about 20 ms more to check;
  ordinary parts well under a millisecond. The T-junction warning takes
  about 55 ms on that file.
- **Inlining**: the inline tool's library test now ignores `overlap` as it
  ignores `duplicate`: primitives may overlap faces a little, and inlined
  they become the file's own faces.
