# Snapping decisions

Snapping as in Blender: a magnet, "Snap to" and "Snap with". Asked 2026-12-15.

| Question | Decision |
| --- | --- |
| Subfile vertices with editing in place (Tab) off | They can't be picked by a click or a box; moves, Draw and the 3D cursor still snap to them. In vertex mode they show as faint small dots, so you can see where you can snap but tell they can't be selected. With Tab on they are hollow rings and can be picked, as before. |
| Toggle | A magnet button in the 3D view's header and Shift+Tab, as Blender. It starts on, so nothing changes until you turn it off. Ctrl flips it while held (snaps while the magnet is off, moves freely while it is on). It is saved with the settings. |
| Snap to | Any mix of grid steps (increment), vertex, edge (the nearest point, or the middle when near it) and face, ticked in a menu beside the magnet. Default: grid, vertex and edge; face is off, since landing on any surface under the pointer is rarely what a part wants. |
| Order | A vertex under the pointer wins, then an edge, then a face; with none there the move goes in grid steps if those are ticked. |
| Snap with | Which point of what moves lands on the target: Closest (default, Blender's), Center (bounding box middle), Median (average) or Active (the vertex selected last; the average when that is not moving). |
| Locks | With an axis lock the move goes as far along the axis as reaches the target's level; with a plane lock it drops the part across the plane. |
| Targets | Taken when the move starts: the part's own vertices and edges, the subfiles' vertices, edges and faces, but nothing that moves (no vertex of the selection, no line or face using one). |
| What snaps | Moves (G, the gizmo arrows) snap to elements. Turns and scales keep their 15° and 0.1 steps, which follow the magnet and the grid tick. Draw and the 3D cursor follow the magnet and the vertex, edge and grid ticks. |
| Feedback | A circle where it snapped: yellow on a vertex, green on an edge or its middle, blue on a face; the status says "(snapped)". |
