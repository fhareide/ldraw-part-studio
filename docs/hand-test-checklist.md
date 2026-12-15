# Hand-test checklist

For the features added in commit bb3b460. Note anything that does not do what
the line says (a screenshot helps), and I fix it.

## Select modes
1. Open a part with faces (or draw a few, see Draw below).
2. Keys 1–6 switch: Vertex, Edge, Face, type 2 lines, type 5 lines, Everything.
   The header buttons follow.
3. Edge mode (2): hover an edge, it lights up; click selects it, and its two
   vertex dots show. Shift+click adds another edge. Drag a box: edges inside
   are selected.

## Move, rotate, scale
4. Select some vertices, press G, move the mouse: the shape and the selected
   dots follow. Click to keep, right-click or Esc to cancel (nothing moves).
5. G then X: locked to global X, a red guide line with steps. X again: local
   or normal X. X a third time: free again. Shift+X: locked to the YZ plane.
6. Type a number during G (e.g. `G X 20 Enter`): moves exactly 20 LDU.
7. R rotates around the selection's middle; S scales. Ctrl = no snapping,
   Shift = fine.
8. Comma, or the header combo, cycles Global / Local / Normal.
9. Ctrl+Z undoes each move in one step.

## Gizmo
10. Shift+G (or the header gizmo button): arrows on the selection. Drag an
    arrow: moves along it. Drag a plane square: moves in that plane.
11. Shift+R: rings; Shift+S: scale handles. The pill under the gizmo switches
    the orientation when clicked.

## Draw
12. D (or the pen button): the cursor shows a snap marker and a grid patch.
13. In an empty part: click, click, click: a chain of edge lines. Enter ends it.
14. Move near one of those lines: a blue triangle preview. Click: a triangle.
15. Click near the triangle's new side, so the 4 points are flat: it becomes a
    quad (one face, not two triangles).
16. Drag a face's open border edge: a quad is pulled out.
17. Hover a hole's edge and press F: the next face fills.
18. B on one edge, B on another: a bridge between them.
19. Shift+click a face or line: it is deleted (red first).
20. Ctrl while clicking: no snapping. X/Y/Z while drawing a line: locked
    direction. Type `40 Enter`: a 40 LDU line.
21. The Plane menu next to the pen: XZ floor, XY front, From the selection,
    Pick a face. The grid patch follows.
22. After a few faces, edge lines appear on the open borders and folds, and
    disappear where two faces are flat together.
23. Esc stops what is under way; Esc again leaves Draw. Key 1 also leaves it.

## View
24. The floor grid shows under the part (Overlays > Guides > Floor turns it off).
25. Edge lines are near black on the lighter background. Settings > Edge line
    colour changes them.

## Import
26. File > Import from LEGO instructions: parts and sets show at once; typing
    searches as you type. Update index works.
27. Pick an element: it opens as a new part, colours in subparts.
