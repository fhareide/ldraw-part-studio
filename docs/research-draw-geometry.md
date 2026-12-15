# Research: drawing new geometry directly in the viewport

Goal: inform a "Draw" tool for LDraw Part Studio, where the user starts from a line and grows
triangles/quads from it (LDraw types 2/3/4/5, LDU coordinates, 20 LDU stud grid).
Every behaviour below is taken from the page cited in brackets (see Sources). Where a page did not
say something, that is noted rather than filled in.

## 1. Blender: Poly Build (Edit Mode toolbar tool) [B1]

- **Ctrl+LMB**: "Creates a new vertex at the mouse cursor, then creates a triangle using this new
  vertex and the nearest existing edge." If that nearest edge already has two faces, it instead
  creates a new edge from the new vertex to the nearest existing vertex. Holding Ctrl previews the
  result in blue before clicking.
- **Create Quads** (tool setting): when a new triangle shares an edge with an existing triangle,
  that shared edge is dissolved automatically, so two clicks give a quad.
- **Shift+LMB**: dissolves the vertex / deletes the face under the cursor; holding Shift
  highlights the target in red.
- **LMB drag on a vertex** moves it; **LMB drag on an edge** extrudes it into a quad.
- Merging: the page only gives a tip to enable Snapping and Auto Merge while tweaking vertices so
  dragged vertices combine. Snapping target "Face" snaps to the surface under the cursor and is
  described as "useful for retopologizing" [B7]. Holding Ctrl toggles snapping temporarily during
  a transform; other targets include Increment, Grid, Vertex, Edge, Edge Center, Edge
  Perpendicular, Face Center [B7].

## 2. Blender: other ways to add geometry

- **Extrude to Cursor or Add, Ctrl+RMB** [B2, B3]: with nothing selected it adds a vertex "at the
  depth of the 3D Cursor". With an isolated selected vertex it extrudes an edge to the mouse; the
  new vertex becomes selected, so repeated Ctrl+RMB draws a chain of edges. With a selected edge
  (two connected vertices) it extrudes a quad toward the cursor, using the view plane. The source
  edge is auto-rotated to smooth the strip; **Shift+Ctrl+RMB** disables that rotation. The manual
  advises using a top/side view to stay in a global plane (the extrusion follows the view).
- **Extrude Edges / Vertices, E** [B4, B5]: extrudes selected edges (ignoring neighbouring faces)
  or each selected vertex individually, then the user moves the result.
- **Knife, K** [B6]: LMB places cut points anywhere (vertex, edge, face, or outside the mesh); a
  yellow line previews new edges and aqua dots new vertices. Double-click closes the loop to the
  first point, RMB ends the current path and starts a new one, Space/Return confirms, Esc cancels,
  Ctrl+Z undoes the last cut segment. Shift snaps to edge midpoints, Ctrl ignores snapping, C cuts
  through occluded faces, X/Y/Z constrain the segment to a global axis (again for local, third time
  off), A enables angle snapping in screen space, a second A snaps relative to an adjacent edge
  (R picks the reference), with measurements shown along the path (S cycles).
- **F, New Edge/Face from Vertices** [B8]: 2 selected verts make an edge, 3–4 make a face, more
  make an n-gon; a chain of edges gives an n-gon. With a single boundary vertex or edge selected
  on a hole, F builds a face from neighbouring edges and leaves only the new edge selected, so
  pressing F again keeps filling.
- **Alt+F, Fill** [B9]: fills a closed loop of selected edges with triangles, holes supported.
- **Grid Fill** [B10]: fills a roughly rectangular edge loop (or two opposite sides) with a quad
  grid; best when opposite sides have equal vertex counts. Options: Span, Offset, Simple Blending.
- **Bridge Edge Loops** [B11]: builds faces between two or more selected edge chains; options for
  open/closed/paired loops, Twist, Number of Cuts, and Linear/Blend interpolation.

## 3. RetopoFlow (Blender add-on; v4 integrated in Edit Mode, v3 docs still online)

- General [R1, R2]: geometry-creating tools use **Ctrl+click or Ctrl+drag**; plain click/drag
  selects and tweaks. At least one source object is needed to draw on. RetopoFlow does its own
  snapping: merges vertices by pixel distance (so object scale does not matter), switches between
  screen-space and world-space snapping automatically, can filter which objects are sources, and
  has an experimental "Source Feature Detection" to snap to source edges, aimed at hard-surface/CAD
  shapes. Shortest-path select moves to Shift+Ctrl+LMB because Ctrl+LMB is taken.
- **PolyPen** [R3]: with nothing selected, Ctrl+LMB makes a vertex; with it selected, Ctrl+LMB makes
  an edge; with an edge selected, Ctrl+LMB makes a triangle; with that triangle selected, Ctrl+LMB
  adds a fourth corner making a quad. "Insert Method" chooses Tri/Quad, Quad (one click per quad),
  Triangle, Edge (no faces) or Vertex. With one edge selected, Ctrl+LMB on a second edge fills a quad
  between them. Ctrl+LMB from a vertex/edge to another edge acts as a knife, splitting faces once the
  cut reaches another side.
- **PolyStrips** [R4]: Ctrl+LMB drag paints a strip of quads; quad size follows the brush
  (Shift+F, [ and ]); after drawing, Ctrl+Scroll changes segment count, Shift+Scroll width. Drawing
  to/from an existing face, or alongside boundary edges, attaches the strip.
- **Strokes** [R5]: with nothing selected, Ctrl+LMB drag draws a stroke (an "Edge Strip"). With that
  stroke selected, drawing another stroke extrudes the selection to it as evenly spaced quads;
  Ctrl+Wheel changes the count. Context-dependent types: Equals strip (parallel to selection),
  T strip (start on a selected vertex, draw perpendicular), I strip (vertex to vertex, bridges two
  pieces); sides of the extrusion try to merge into nearby geometry to fill holes. A yellow circle
  shows when the stroke end will snap to a vertex.
- **Contours** [R6]: Ctrl+LMB drag across a cylindrical form creates a loop; with a loop selected, a
  new cut extends it; Ctrl+Scroll sets spans/in-between loops, Shift+Scroll twists.
- **Patches** (v3) [R7]: select boundary edges of a hole (L, parallel, C or rectangular
  configurations), toggle corners, press Enter/F to fill with a visualised quad patch;
  +/- changes segment count.
- **Knife** (v3) [R8]: Ctrl+LMB inserts points; only cuts into existing geometry; E resets the start.

## 4. Maya: Quad Draw (Modeling Toolkit)

- Reference surface can be "a polygon mesh, NURBS surface, or construction plane" [M1]. The hotkey
  table says clicking "on the reference surface or grid" places a dot [M2]; dots snap to the
  reference mesh surface [M3].
- **Shift** hover over dots previews possible faces in green; **Shift-click** a preview creates
  the face [M4]. Off-mesh, Shift-drag creates quads/triangles (fills); on-mesh, Shift-drag relaxes
  vertices, Shift+middle-drag relaxes only selected ones [M2].
- **Ctrl-click** inserts an edge loop (Ctrl+middle-click: centred loop); **Ctrl+Shift-click**
  deletes components; Ctrl+Shift+middle-drag moves an edge loop [M2]. (Ctrl-drag is not "extrude".)
- **Tab-drag** an edge extends it into new polygons (off-mesh: creates quad strips);
  **Tab+middle-drag** extends an edge loop / border (off-mesh: resizes strips) [M2, M5]. Extend
  modes Edge (default; dragging vertices also creates polygons), Loop, Border; Quad Strip Width [M6].
- **Auto Weld** (on by default) welds adjacent vertices/edges within a pixel tolerance; disabled
  by Soft Selection [M1, M6]. Surface Offset, Snap to Backfaces for the live surface [M6].
- Relax with lock options Auto-Lock / Interior / Border / All [M1, M6].
  Ctrl+Shift+RMB opens the Quad Draw marking menu [M2].

## 5. 3D-Coat retopo and ZBrush (brief)

- **3D-Coat Retopo room** [C1]: Add/Split places points with LMB and adds polygons along lines
  between points, splits faces/edges; Shift forces triangles; RMB tweaks. "Quads" tool: select an
  edge and place points to add a strip of quads. Points snap to the reference mesh (per summary of
  the docs/tutorials; exact option list not confirmed).
- **ZBrush Topology brush** [Z1]: draw curves on a support mesh; when three or four connected green
  dots close a loop a triangle (red) or quad (orange) indicator appears; clicking the mesh then
  creates the topology. Draw Size 1 gives zero thickness; Shift while drawing a curve makes it
  straight.

## 6. CAD-style and LDraw-specific (brief)

- **LDPartEditor (LDPE)** has toolbar modes "Add Vertex", "Add Line", "Add Triangle", "Add Quad",
  "Add Optional Line" (condline), plus distance/protractor [L1]. From its source [L2]:
  - The 3D cursor is snapped per axis to the manipulator translate-snap step before a vertex is
    created; a click within ~10 px of an existing vertex picks that vertex instead of creating one.
  - Add Line: after the first segment, the next click connects to whichever end of the last line
    is nearer the cursor, so clicks chain a polyline. Shift jumps the start to the nearest line end.
  - Add Triangle: 3 clicks make a triangle; afterwards each new click forms a triangle with the
    two vertices of the last triangle's edge nearest the cursor (a strip/fan). Shift picks the
    nearest existing line as the base edge.
  - Add Quad: 4 clicks make a quad; afterwards the nearest edge of the last quad is reused, so two
    more clicks add the next quad of a strip.
  - Settings define merge thresholds for new elements: a 3D distance in LDU and a 2D pixel
    distance [L3]. Esc cancels an "Add..." mode [L4].
- **LDCad** is an LDraw model editor; its geometry generation is template-based (flexible paths
  with Bezier control points), not polygon drawing [D1]. No polygon draw tool found.
- **SketchUp** [S1, S2]: Line tool (L): click start, click end; segments chain; "When you join
  several lines into a shape, they form a face." Inference snaps to endpoint, midpoint, on-edge,
  on-face, and colours the direction when parallel to an axis. Shift locks the current inference
  direction/plane; arrow keys lock Up=blue, Right=red, Left=green, Down=parallel/perpendicular to
  the inferenced edge/face (magenta). Type a length (or [abs] / <rel> coordinates) + Enter.
  Push/Pull (P): click a face, move, click or type a distance; double-click repeats on another face.
- **Plasticity** [P1–P4]: Line tool (Shift+A) clicks out a polyline; Tab for dimension input,
  X/Y/Z axis constraint, Ctrl+Z drops last click, RMB finishes. Curves are drawn on the active
  construction plane (CPlane): XY/YZ/XZ via Numpad 7/3/1; select a face + Space to align to it
  (Shift+Space without turning the view); face + edge for a perpendicular plane; two parallel faces
  for a midplane; 2–4 points; Ctrl+Space for a view-aligned plane through the origin. Snapping
  (Ctrl to force on, Shift+X to disable/cycle) to endpoints, midpoints, intersections, face
  centres, mesh vertices/faces. Extrude (E) works on faces, regions and curves; the docs do not
  say how closed curves become regions.

## Sources

- [B1] Blender Manual, Poly Build: https://docs.blender.org/manual/en/latest/modeling/meshes/tools/poly_build.html
- [B2] Extrude to Cursor tool: https://docs.blender.org/manual/en/latest/modeling/meshes/tools/extrude_cursor.html
- [B3] Extrude to Cursor or Add: https://docs.blender.org/manual/en/latest/modeling/meshes/editing/vertex/extrude_cursor.html
- [B4] Extrude Edges: https://docs.blender.org/manual/en/latest/modeling/meshes/editing/edge/extrude_edges.html
- [B5] Extrude Vertices: https://docs.blender.org/manual/en/latest/modeling/meshes/editing/vertex/extrude_vertices.html
- [B6] Knife Topology Tool: https://docs.blender.org/manual/en/latest/modeling/meshes/editing/mesh/knife_topology_tool.html
- [B7] Snapping: https://docs.blender.org/manual/en/latest/editors/3dview/controls/snapping.html
- [B8] New Edge/Face from Vertices: https://docs.blender.org/manual/en/latest/modeling/meshes/editing/vertex/make_face_edge.html
- [B9] Fill: https://docs.blender.org/manual/en/latest/modeling/meshes/editing/face/fill.html
- [B10] Grid Fill: https://docs.blender.org/manual/en/latest/modeling/meshes/editing/face/grid_fill.html
- [B11] Bridge Edge Loops: https://docs.blender.org/manual/en/latest/modeling/meshes/editing/edge/bridge_edge_loops.html
- [R1] RetopoFlow 4 Quick Start: https://docs.retopoflow.com/v4/quick_start.html
- [R2] RetopoFlow 4 Retopoflow Mode: https://docs.retopoflow.com/v4/general.html
- [R3] PolyPen: https://docs.retopoflow.com/v4/polypen.html
- [R4] PolyStrips: https://docs.retopoflow.com/v4/polystrips.html
- [R5] Strokes: https://docs.retopoflow.com/v4/strokes.html
- [R6] Contours: https://docs.retopoflow.com/v4/contours.html
- [R7] Patches (v3): https://docs.retopoflow.com/v3/patches.html
- [R8] Knife (v3): https://docs.retopoflow.com/v3/knife.html
- [M1] Maya Quad Draw overview: https://help.autodesk.com/cloudhelp/2015/ENU/MayaLT/files/GUID-20DEA0B6-C090-49EA-98AE-172F1C382A05.htm
- [M2] Quad Draw Tool hotkeys: https://help.autodesk.com/cloudhelp/2016/ENU/Maya/files/GUID-ED28E6BC-6141-491C-8C1B-2AE6FC813284.htm
- [M3] Drop dots with Quad Draw: https://help.autodesk.com/cloudhelp/2016/ENU/Maya/files/GUID-F149C767-EAA4-4F9B-8EA4-6DBEFC8C6386.htm
- [M4] Create polygons with Quad Draw: https://help.autodesk.com/cloudhelp/2016/ENU/Maya/files/GUID-5308DF0F-8E0F-4851-A203-491A597001AC.htm
- [M5] Extend edges with Quad Draw: https://help.autodesk.com/cloudhelp/2022/ENU/Maya-Modeling/files/GUID-AD1DB294-3E91-4E91-8B8C-993F83634220.htm
- [M6] Quad Draw Tool Options: https://help.autodesk.com/cloudhelp/2017/ENU/MayaLT/files/GUID-35D650EE-C840-4E4B-8E5C-DC5FFE4DA53A.htm
- [C1] 3DCoat Retopo tools: https://3dcoat.com/documentation/?p=6896 and https://3dcoat.com/documentation/?p=2719
- [Z1] ZBrush Topology brush: https://help.maxon.net/zbr/en-us/Content/html/user-guide/3d-modeling/topology/topology-brush/topology-brush.html
- [L1] LDPE strings: https://github.com/nilsschmidt1337/ldparteditor/blob/master/src/org/nschmidt/ldparteditor/i18n/Keyboard.properties
- [L2] LDPE add logic: https://github.com/nilsschmidt1337/ldparteditor/blob/master/src/org/nschmidt/ldparteditor/helper/composite3d/MouseActions.java (mouseMove ~l.430–530, mouseUp ~l.795–1100)
- [L3] LDPE options text: https://github.com/nilsschmidt1337/ldparteditor/blob/master/src/org/nschmidt/ldparteditor/i18n/Editor3D.properties
- [L4] LDPE key help (ESC_1): same Keyboard.properties as [L1]
- [D1] LDCad path templates (forum): https://forums.ldraw.org/post-29747.html
- [S1] SketchUp drawing basics: https://help.sketchup.com/en/sketchup/introducing-drawing-basics-and-concepts
- [S2] SketchUp Push/Pull: https://help.sketchup.com/en/sketchup/pushing-and-pulling-shapes-3d
- [P1] Plasticity Line: https://doc.plasticity.xyz/tool/line
- [P2] Plasticity Construction Plane: https://doc.plasticity.xyz/plasticity-essentials/plasticity-interface/construction-plane
- [P3] Plasticity Snap: https://doc.plasticity.xyz/plasticity-essentials/plasticity-interface/snap
- [P4] Plasticity Extrude: https://doc.plasticity.xyz/solid/extrude

## Synthesis for an LDraw "Draw" tool

Recommended interaction ideas (start from a line, grow faces):

1. **One modal Draw tool with a modifier-driven "build" action** (Poly Build / PolyPen / Quad Draw
   pattern). Plain click/drag selects and tweaks; Ctrl+click adds. With nothing selected, Ctrl+clicks
   chain a polyline of type-2 lines (Blender Ctrl+RMB chains, LDPE Add Line chaining). With an
   edge selected or hovered, Ctrl+click makes a triangle with the nearest edge (Poly Build); a
   "Create Quads" option merges two coplanar triangles sharing the new edge into a type-4 quad.
   Shift+click deletes the hovered face/line (Poly Build, highlighted red first). Always show a
   live preview of what the click will create (Poly Build blue, Quad Draw green).
2. **Drag an edge to extrude a quad** (Poly Build LMB-drag, Quad Draw Tab-drag, Blender Ctrl+RMB on
   an edge). Repeating from the new far edge grows a strip; optional loop/border variant extrudes
   a whole selected edge chain (Quad Draw Loop/Border, RetopoFlow Strokes "Equals strip").
3. **Fill between edges** (PolyPen edge-to-edge, Blender F repeated on a hole boundary, Grid Fill,
   Bridge): select an edge, Ctrl+click a second edge to fill one quad; F on a boundary vertex/edge
   fills the next face. For LDraw keep it to tri/quad output (no n-gons), and auto-add type-2 edge
   lines on boundaries / sharp edges afterwards with the existing edger.
4. **Strong, visible snapping with fixed priorities**: existing vertex (pixel radius, like Maya Auto
   Weld / RetopoFlow pixel merge / LDPE 10 px pick) > edge midpoint or point on edge (Blender Knife
   Shift, SketchUp inference) > grid on the working plane (LDPE per-axis snap step; offer 20/10/5/1
   LDU). One modifier temporarily disables snapping (Blender Knife Ctrl, Plasticity Shift+X), X/Y/Z
   keys lock the segment to an axis (Knife, Plasticity), and typed lengths set exact LDU values
   (SketchUp Measurements, Plasticity Tab). Weld new vertices to existing ones within a threshold
   in LDU and in pixels (LDPE has both [L3]).
5. **Explicit working plane when there is no surface to draw on**. Tools differ: Blender uses the
   3D cursor depth and the view plane and tells users to work in top/side views; LDPE projects
   onto the view plane and snaps to grid; Maya allows the grid or a construction plane as the
   "reference surface"; Plasticity has a dedicated CPlane. The CPlane model fits LDraw best:
   default to the world plane closest to the view (XZ is "ground" since -Y is up in LDraw;
   numpad-style keys for XY/YZ/XZ), let the user pick a face (and optionally an edge) to align the
   plane to it, or three vertices to define it, and let the plane origin snap to a vertex so
   offsets stay on the 20 LDU grid. When hovering an existing face, drawing on that face's plane
   (SketchUp on-face inference, Plasticity face+Space) avoids accidental non-planar quads.
