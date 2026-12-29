# Merge decisions

The Merge menu (M), as Blender's, with LDPE's merge variants. Asked
2026-12-16.

| Question | Decision |
| --- | --- |
| Keys | M opens the Merge menu at the pointer, as Blender. Shift+M stays Merge at average. Merge at first selected (M before) and the other entries have no key of their own; any can be bound in Settings, Keyboard. The menu is also under Geometry and in the 3D view's right-click menu. |
| At first / last / average | Every selected vertex goes to one point: the first or the last picked (the selection keeps the picking order), or their average rounded to the coordinate decimals. |
| Nearest: what moves | Each selected vertex on its own, to its own nearest target. A vertex drawn by a subfile never moves. |
| Nearest: the limit | A setting, "Merge nearest within" (Settings, Tools), 1 LDU by default; 0 means no limit. A vertex with nothing in reach stays put, and the status says how many did. |
| Nearest: targets | Vertex: any vertex not selected (helper vertices too). Edge: the nearest point on an edge line, a conditional line's end points, or a side of a triangle or quad. Face: the nearest point on a triangle or quad (inside it, or on its border). Edges and faces that use a selected vertex are not targets, since they move too. |
| Subfile geometry | Counts as a target: an own vertex can merge onto a primitive's vertex, edge or face. The subfile itself never changes. |
| Split | "To nearest edge and split it" splits every line of this file along that edge at the new point: an edge line or conditional line becomes two, a triangle two triangles, a quad x-y-z-w with the point p on x-y becomes the quad x-p-z-w and the triangle p-y-z (fewest lines; both stay flat and convex, winding kept). A subfile's edge is not split. No split when the point lands on an end of the edge. |
| Collapsed faces | Cleaned up in the same undo step, for the plain merge and for moving and snapping too (issue 36): removed, or a quad made a triangle. Those already in the file stay for the checker. |
| Rounding | The new point is rounded to the coordinate decimals, so a point on a face or edge can sit a rounding step off it. |
| Not done | Merge to a face along a direction (LDPE). |
