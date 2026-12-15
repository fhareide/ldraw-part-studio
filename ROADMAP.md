# Roadmap

What is planned, so the app can replace the usual mix of LDPE, DATHeader and
the separate helper programs. Everything is written from the published LDraw
specifications and from how the tools behave, never from their source.

## Primitives

Done: the Primitives panel (see the README). Next:

- **Find primitives in existing geometry.** Spot rings of faces, cylinders and
  edge circles drawn by hand and offer to replace them with the primitive
  lines (as LDPE's ring and cone finder does).
- **Hi-res advice.** Suggest `48/` when a 16-segment circle would be large
  enough to look angular. The spec gives no radius rule, so this needs a
  threshold chosen with reviewers.
- **More families:** tori (`t04i1333`: sweep, inner/outer/tube, minor radius in
  the name), sloped cylinders (`cyls`, `cylse`), tangent and truncated negative
  discs (`tang`, `tndis`), `rect` and the `box` family, and the 48-to-16
  adapter `aring`.
- **Rules as checks:** studs, axles, pegs and stud groups must not be scaled
  in x or z; subparts with studs must not be mirrored; rect and box primitives
  only turned by right angles; an existing fraction instead of a rotated one.
- **Primitive generator:** done for edge, disc, ndis, chord, cylinder, ring and
  cone; next tori, `cylo`, `cylc` and `cyls`.

## Header editor (everything DATHeader does)

A Header panel with one field per line, kept in sync with the text:

- Fields: description, `Name:`, `Author:` (real name, `[username]`),
  `!LDRAW_ORG` (type, qualifiers `Alias`, `Physical_Colour`, `Flexible_Section`,
  `ORIGINAL` or `UPDATE YYYY-RR`, `Unofficial_` types), `!LICENSE`, `!HELP`,
  `BFC`, `!CATEGORY`, `!KEYWORDS`, `!CMDLINE`, `!PREVIEW`, `!HISTORY` (a table:
  date, `[user]` or `{name}`, text).
- Defaults from Settings: author name, username, licence.
- Checks, each with a fix where one is safe:
  - order of the header lines; missing `Name:`, `Author:`, `!LDRAW_ORG`,
    `!LICENSE`, `BFC CERTIFY CCW`;
  - `Name:` against the file name and folder (`s\`, `48\`, `8\`);
  - description: `~` for subparts, `=` for aliases, `_` for physical colours,
    `|` for third-party parts, `(Needs Work)` needs a comment after the header,
    numbers with two decimals at most and a leading space for one digit,
    no tabs, no "new"/"old";
  - type against the description and folder (Part, Subpart, Primitive,
    8_Primitive, 48_Primitive, Shortcut);
  - `!CATEGORY` required when the first word is not a category; categories and
    keywords against the official list; keywords only in parts, no duplicates,
    no line too long;
  - `!HELP` length; `!PREVIEW` left out when it is the identity;
  - `!HISTORY` date format, brackets, order;
  - obsolete meta commands (`0 WRITE`, `0 COLOR`, `0 ROTATION`).
- Batch: check or fix a whole folder, with a report (also in the `ldps` command).
- Download the category list and `LDConfig.ldr` from ldraw.org when asked.

Already done in the checker: syntax, colours, identical and collinear vertices,
bow-tie, concave and non-planar quads, duplicates, singular matrices, missing
files, self references, BFC, precision, line endings, and the basic header
lines.

## Tools menu (LDPE's tools)

| Tool | What it does | Status |
| --- | --- | --- |
| Edger | edge and conditional lines on folds and borders | done |
| Unificator | merges near vertices | done |
| Rectifier | flat triangle pairs to quads | done |
| Slicer | split along a plane | done (X, Y, Z planes) |
| Intersector | cut faces where they cross | done |
| Rings and cones | primitives for a shape | done (Primitives panel) |
| Isecalc | edge lines where faces cross, without cutting | done |
| Ytruder | extrude lines along an axis, to a plane, or mirrored | done |
| PathTruder | sweep a profile along a path | done (one profile, mitred corners) |
| SymSplitter | split a part on a symmetry plane into subparts | done |
| Lines2Pattern | fill an outline with triangles (patterns) | done (with holes) |
| Txt2Dat | text in a font to triangles | to do (needs a font reader) |
| Primgen | write primitive files | done (7 families, 8/16/48) |
| Inline / make subfile | inline a reference, or move the selection to a subfile | done |
| Mesh reducer | fewer faces in flat areas | done |
| Smooth | softer organic shapes | to do |
| Triangle and quad tools | split quads, join triangles | done |
| Measure | distance and angle between selected vertices | done |
| Round | round the selection | done |
