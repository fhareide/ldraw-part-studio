# Primitive finder: decisions

Finds plain geometry (triangles, quads, lines, conditional lines) that a library primitive draws, and replaces it with type 1 lines.

## Round 1
1. **Shapes:** all circular families plus studs.
   - Circular: cylinders (`cyli`, `cylo`, `cylc`), discs, negative discs, rings, cones, edges and chords.
   - Studs: known composites such as `stud.dat` and `stud4.dat`, found when all their pieces are there together.
   - Boxes and rectangles are left for later.
2. **Workflow:** list, pick, apply.
   - It scans the selection, or the whole part when nothing is selected.
   - The finds are listed and highlighted in the view, each with a tick box.
   - The ticked ones are applied as one undo step.
3. **Tolerance:** a setting in LDU, 0.05 by default.
   - Finds within it are replaced.
   - Each find shows how far the replacement moves the geometry.
4. **Odd segment counts** (for example 24 or 32 sides): listed as finds marked "changes shape".
   - They are replaced at the nearest resolution (16 or 48).
   - They are unticked by default.

## How it was built (2026-12-15)
- **Core:** `ldps-core/src/primfind.rs`. App section: `ldps-app/src/app/findprims.rs`.
- **Every find is checked against the library file.** There are no special
  cases per family, so a find can never draw something that is not there.
- **Conditional lines:**
  - Normally a find takes only the conditional lines its primitive draws,
    one each. A second line in the same place belongs to the next surface.
  - When the circle changes shape, it takes those on its surface, except
    along its border.
- **What wins:** the most lines replaced, then:
  1. studs over their pieces;
  2. finds that keep the shape;
  3. round numbers;
  4. fewer pieces;
  5. no INVERTNEXT;
  6. plainer matrices.
- **Small finds:** those replacing fewer than 3 lines are dropped. They are as
  likely to be chance as a primitive.
