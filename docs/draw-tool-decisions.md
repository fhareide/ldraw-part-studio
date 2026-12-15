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
