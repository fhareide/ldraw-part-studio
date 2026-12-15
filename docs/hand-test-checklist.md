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

## Find primitives
28. Make a plain-geometry part to try it on. For example, open 3062b, select
    everything and Inline (Tools) until no type 1 lines are left.
29. Tools > Find primitives in the geometry: the Primitives panel opens and
    searches. The list shows cylinders, rings, edges and the stud, each ticked.
30. Click a find's name: its lines light up in the view and the editor.
    Hover it: files, lines, how far off, notes.
31. Untick one, press Replace: one undo step. The part looks the same; the
    editor now has type 1 lines. Ctrl+Z brings the plain lines back.
32. Select a few lines and search again: it says "in the selection" and only
    looks there. Edit the part after a search: Replace is greyed out.

## Blender views
33. Numpad 1, 3, 7: front, right, top, all orthographic. Ctrl+Numpad 1: the
    back. Numpad 9: the other side. The select mode does not change.
34. Top-row 1, 2, 3 still pick the select modes. Turn on Settings > 3D view >
    Emulate numpad: now they change the view instead.
35. Numpad 8 and 2 tilt, 4 and 6 turn, 15° a press; the view goes back to
    perspective. Numpad 5 toggles. Numpad + and - zoom. Numpad . frames the
    selection; Home frames everything.
36. Middle-drag orbits; hold Alt during the drag: it jumps to the nearest
    axis view, orthographic, and follows as you keep dragging. Let go of Alt:
    free orbiting again, in perspective.
37. Shift+middle pans, Ctrl+middle zooms. An old settings file with
    right-drag orbiting now starts with the Blender mouse.

## Floating sidebar and select tools
38. T: the sidebar floats over the top right of the view, only as tall as its
    contents; the axis gizmo moves left of it. Drag its left edge: wider.
39. Edge mode on a cylinder or the dome of a round part: double-click an edge
    round it: the whole ring of edges round the part. Shift+double-click adds
    another. Ctrl+Alt+click: the ring of upright edges.
40. Vertex mode: click one vertex, Ctrl+click another: the path between.
41. Faces mode: click a flat face, Shift+G > Coplanar: every face on that
    plane. The box at the bottom left: raise the threshold, it re-selects.
42. Ctrl+Numpad + and -: one ring more and less. L over a separate piece adds
    it. Select > Select all by trait > Sharp edges, Non-manifold.

## Draw on edges
43. Draw on a square: point at the middle of a side. Only the green diamond
    shows, and the status bar says the click splits the edge. Click: the
    square becomes a triangle and a quad; a line follows the pointer from the
    new point.
44. Alt+click another open side: it turns orange. Move round, even over other
    edges: the dashed triangle stays on it. Click: the triangle. Alt+click
    again or Esc lets a locked edge go.
45. Zoom far in on a tiny part (1 LDU grid): the grid round the pointer stays
    small and its lines no closer than a few pixels.

## Dots, X-ray, extrude and bevel
46. Draw a triangle and a quad: no new type 2 or 5 lines appear in the text.
47. Vertex mode (1) shows vertex dots; Edge (2) and lines (4, 5) show none.
    Face mode (3) shows no face dots until Alt+Z: then faces are half
    see-through, every face has a dot, and a click on one picks it.
48. Face mode, select the top of a box, E: it follows the mouse along its
    normal; type 8, Enter: it is 8 LDU out with four sides. Ctrl+Z: back.
    Alt+E on two faces: each goes its own way.
49. Edge mode, select one edge of a box, Ctrl+B: moving away from it widens
    the cut; the wheel adds segments (it does not zoom). Click: the box at the
    bottom left changes width, segments and profile. Ctrl+Shift+B on a
    corner vertex cuts it off.
50. Tab over a subfile edits it in place; E no longer does.

## Add (Shift+A)
51. Shift+A over the view: the Add menu opens at the pointer. Triangle, then
    three clicks: a triangle facing you; three more: another. Esc: done.
52. In the box at the bottom left, change a point's X: the face follows;
    Flip winding turns it; Ctrl+Z once removes the item.
53. Vertex, click: a cyan cross, and `0 !LPE VERTEX` in the text. The Checks
    list it; its fix removes every helper.
54. Select the two ends of a fold between two faces, Shift+A > Conditional
    line: a type 5 line with control points on the faces.
55. Colours panel with nothing selected: click red. Draw a triangle: it is red.

## Depth and splitting
56. Orbit a closed part to a grazing angle: no faces from behind show through
    (with BFC colours on, no green patches along the sides); edge lines still
    draw on top of their faces.
57. Save a symmetric part, Geometry tools > Split into mirrored subpart with
    "middle" ticked: the part keeps two references, the subpart tab appears
    but the part stays open, and nothing overlaps at the middle.
58. Draw away from edges: three clicks make a triangle, a fourth beside it a
    quad; no type 2 or 5 lines appear. The five Add icons after the pen light
    up while their tool runs; clicking the lit one stops it.
59. Shift+right-click on a corner: the red and white cursor ring sits on it and
    no context menu opens. Shift+S > Origin to cursor: the part moves so that
    corner is at 0,0,0 and the view does not jump; Ctrl+Z puts it back.
    Pivot "3D cursor" on the top bar: R and S turn and scale about the ring.
60. Orbit to a steep angle over a curved part with edge lines: the lines stay
    whole (no dashes or gaps where they meet their faces), and lines behind
    the part stay hidden. Face mode, drag a small box inside one face of a
    fan: that face (and any other face the box touches) is selected. The
    Selection panel shows only line numbers; clicking one jumps to it.
61. Open a big file (thousands of lines): clicking in 3D, G moves and typing
    stay smooth after the first second. A plain brick seen from above has
    clean outlines: no dark specks below its bottom edges. Key 7 (or the
    brick icon next to Face) picks only subfile references; Face mode no
    longer picks them.
