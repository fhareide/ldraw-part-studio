# Add tools: decisions

Tools to add a vertex, an edge line (type 2), a conditional line (type 5), a
triangle and a quad. They follow LDPE, fitted to Draw, Extrude and Bevel.
Agreed 2026-12-15.

## What exists before

- N made a line, triangle or quad from 2 to 4 selected vertices (pick order),
  turned to face the camera. Shift+N made a conditional line from 4.
- Draw (D) builds lines and faces by clicking.
- There was no way to add a lone vertex, and no current colour for new faces.

## Decisions

1. **Vertex:** saved the LDPE way, as `0 !LPE VERTEX x y z`.
   - **Checks:** they are listed as "remove before submitting", with a
     one-click fix.
   - **Clean-up:** one command removes them all.
   - **Lines on them:** building a line or face on a helper vertex keeps the
     helper, as LDPE does.
   - **In the view:** a small cross in every mode, so they are not mistaken
     for corners. They can be picked in vertex mode. G/R/S move them, Delete
     removes them, and Draw and Add snap to them.
2. **Menu:** a Blender-style **Shift+A Add** menu: Vertex, Line, Conditional
   line, Triangle, Quad.
   - **N and Shift+N are removed;** Shift+A has every item.
3. **From the selection, then clicks:** the selected vertices are used first,
   in pick order. If there are too few, you click the rest in the view, with a
   preview.
4. **Stays on:** after an item is added the tool keeps adding the same kind,
   each one its own undo step, until Esc or a right-click.
5. **Lines chain:** with Line, each click after the first adds a line from the
   last point, as Draw does.
6. **Conditional line:** on an edge shared by two faces, the control points
   come from those faces. Otherwise you click the two control points.
7. **Snapping as in Draw:**
   - points snap to vertices and helper vertices, then to edges and their
     middles, then to the grid on the working plane;
   - Ctrl turns snapping off;
   - X/Y/Z and a typed number work too.
8. **Exact numbers:** afterwards the adjust box at the bottom left shows:
   - X Y Z of each point;
   - the colour code;
   - Flip winding, for faces.

   Each change there is still that one undo step.
9. **Winding:** new triangles and quads face the camera, whatever the click
   order.
10. **Bent or bow-tied quad:** the quad becomes two triangles along the
    shorter diagonal, and the status bar says so. A bow-tie is reordered
    first.
11. **Current colour:**
    - Clicking a colour in the Colours panel with nothing selected makes it
      the colour for new faces. It is marked in the panel; it starts at 16.
    - Draw, Extrude and Add all use it.
    - Lines stay 24.

## Notes from building it

- Add runs inside Draw, so it shares Draw's snapping, plane and grid. The first
  Esc (or right-click) drops points already clicked; the next one stops.
- Extruded faces keep their own colour on the sides; only quads pulled from
  edges with no face take the colour for new faces.
- A conditional line's control points from the faces are the corner of each
  face across from the edge.
- `Kind::Helper` in the core model holds a helper vertex: a type 0 line that
  draws nothing, but whose point is a vertex for picking, moving and snapping.
