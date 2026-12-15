# Draw tool: decisions

Background: `docs/research-draw-geometry.md` (Blender Poly Build, RetopoFlow, Maya Quad Draw, LDPE, SketchUp, Plasticity).

## Round 1
1. **Add style:** Poly Build style. One Draw mode:
   - Ctrl+click adds: from the nearest edge, or by chaining lines when there is no edge to build from.
   - Dragging an edge pulls out a quad strip.
   - Shift+click deletes.
   - A live preview shows what the click will make.
2. **Working plane:** automatic, plus an explicit plane.
   - On a face under the pointer, points go on that face's plane.
   - Otherwise they go on a working plane. By default it is the world plane nearest the view.
   - The plane can be aligned to a picked face or to three vertices, and the grid is drawn on it.
3. **Snapping:** to existing vertices (which welds), then to points on edges (midpoints, or anywhere along the edge), then to the grid on the plane.
   - Ctrl turns snapping off.
   - X/Y/Z lock the direction.
   - A typed number gives an exact length.
4. **Edge lines:** made automatically on the new boundary.
   - New faces get type 2 lines on their open edges and sharp folds; the edger runs only on the new faces.
   - Edges that become shared and flat lose them again.

## Round 2
5. **Faces:** quads when they are flat. The first click makes a triangle with the edge. The next click on the triangle's new side turns the pair into a quad if the four points are flat and convex; otherwise they stay two triangles.
6. **Version 1 scope:** all four parts:
   - lines and faces from edges;
   - dragging an edge to extrude;
   - filling between edges (F fills along a hole, B bridges two edges);
   - working-plane tools.
7. **Entry:** a header button and the D key. Esc or a select mode leaves Draw.
   - Because Draw is its own mode, a plain click adds (Ctrl+click adds without snapping), and Shift+click deletes.

## Round 3: pointing at edges, a fixed base, hints (2026-12-15)
8. **A click on an edge** (its middle, or anywhere along it):
   - It splits the edge there, as in SketchUp and Blender's Knife.
   - The faces on the edge split with it. A triangle becomes two triangles,
     and a quad becomes a triangle and a quad. Edge and conditional lines
     along the edge split too.
   - A line then starts from the new vertex.
   - During a line, a point that lands on an edge splits it as well.
9. **Pointing at an edge** shows only the snap mark: no triangle preview
   while the point is on the edge or in line with it.
10. **Fixing the base of a triangle:**
    - Alt+click an open edge to lock it. It is drawn solid, and the preview
      stays on it wherever the pointer goes.
    - The next click places the third point, even on another edge.
    - Alt+click it again, or Esc, lets it go.
11. **Hints:** the status bar says what a click, a drag and Shift+click
    would do, like Blender's status bar.
12. **Grid:**
    - The user did not choose. Their message showed lines running across the
      whole screen.
    - The patch round the pointer is now sized on screen (about 120 px).
      When steps would be closer than 8 px, it shows only every 5th or 10th
      line; snapping keeps the real step.

## Round 4: no automatic lines, X-ray, extrude and bevel (2026-12-15)
13. **No automatic lines.**
    - Draw, extrude and bevel only make faces. They add no edge or
      conditional lines and remove none.
    - Lines come from the Edger and the other tools, or by hand.
    - Splitting an edge still splits the lines along it, because those lines
      are already there.
14. **X-ray like Blender (Alt+Z):**
    - Faces are drawn half see-through, and picking goes through them.
    - Face dots show only in X-ray, in face mode.
    - Vertex dots show only in vertex mode; edge and line modes show none.
    - The Overlays "dots on all vertices" option stays, off by default.
15. **Extrude (E)** follows the mouse like G, along the normal, with X/Y/Z
    locks and typed lengths:
    - faces as a region;
    - individual faces (Alt+E);
    - edges into quads.
    - Vertices are not extruded.
16. **Bevel (Ctrl+B):**
    - It chamfers or rounds edges between faces; vertices with
      Ctrl+Shift+B.
    - The mouse sets the width; the wheel or typing sets the segments.
    - A profile setting shapes it.
    - Width, segments and profile can be changed afterwards in the box at the
      bottom left.
17. **Keys:** E is Extrude and Alt+E extrudes individual faces. Edit subfiles
    in place moves from E to **Tab** (Ctrl+Tab and Ctrl+Shift+Tab stay the
    tab keys).

Notes from building it:
- While a bevel runs, a typed number is the width, as in Blender; S then a
  number sets the segments, W goes back to the width. The wheel sets the
  segments too.
- Extrude of edges with no face facing quads toward the camera.
- At a vertex on the open border of the faces the bevel leaves no cap; inside
  a closed surface, the corner gets one face (a triangle for three edges).
- Settings move to version 4, which turns "dots on all vertices" off once.

## Round 5: Draw is a poly tool (2026-12-15)

1. **Faces only:** Draw never makes edge or conditional lines. Away from open
   edges, three clicks are a triangle's corners; a fourth beside its new side
   makes it a quad when flat (as from an edge).
2. **Like Add:** 1 to 3 selected vertices are the first corners when Draw
   starts; new faces get Add's adjust box (points, colour, winding); an axis
   lock holds for one point.
3. **Splitting an edge** splits the faces and any edge or conditional lines
   already on it, and starts a free face from the new vertex.
4. **Top bar:** five Add icons (vertex, line, conditional line, triangle,
   quad) after the pen; the running one is lit, and a click on it stops it.
