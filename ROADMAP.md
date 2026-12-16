# Roadmap

What is planned, so the app can replace the usual mix of LDPE, DATHeader and
the separate helper programs. Everything is written from the published LDraw
specifications and from how the tools behave; LDPE's source (MIT) was read to
see what it can do.

## Primitives

Done: the Primitives panel (see the [user guide](docs/guide.md)). Next:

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

Done: the Header panel, the header checks and `ldps fix --header` (see the
[user guide](docs/guide.md)). Next:

- Check categories and keywords against a list downloaded from ldraw.org, so
  new categories need no new release; also `LDConfig.ldr` for `!PREVIEW`
  colours.
- A Batch window in the app: check or fix the headers of a folder, with a
  report, as `ldps fix --header` does.
- Suggest keywords (set numbers, BrickLink and Rebrickable ids) and catch part
  numbers and description words used as keywords, which the spec forbids.
- Settings for the default type of new files and a history text template.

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
