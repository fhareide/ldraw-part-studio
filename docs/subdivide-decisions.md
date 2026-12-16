# Split edges, subdivide and smooth: decisions

Task 6 of `ldpe-tasks.md`. Asked 16 December 2026. The geometry is in
`crates/ldps-core/src/subdiv.rs`; the commands are in the Geometry menu and
use the "adjust last tool" box (`crates/ldps-app/src/app/geo.rs`).

## Asked

| Question | Decision |
| --- | --- |
| Faces on a split edge get more corners than LDraw holds. How are they filled? | Quads and triangles: fan from the new point, joining pairs into quads where they are flat and convex. A quad split once becomes one quad and one triangle. |
| Subdivide: what stays put, and what is sharp? | The border of the selection stays and its edges split at the midpoint, so faces next to it get the same points and no T-junctions. Edges with an edge line (type 2) stay sharp, like a crease in Blender. |
| Lines on subdivided faces | Lines along subdivided edges are cut and follow the new points; the Edger adds lines on the new edges (conditional lines on soft folds, edge lines on hard ones). An option in the box turns that off. |
| One command or two? | One Subdivide with Catmull-Clark, Loop or Simple (flat) and levels in the box. It starts on Loop when every selected face is a triangle, else Catmull-Clark. |

## Decided while building

- **Fan start.** When a fan from the new point would lay a triangle along a
  side (two or more new points on one side), the next corner that makes a
  clean fan is used; when no corner does (a triangle cut on every side, say),
  the polygon is cut ear by ear, best-shaped ear first, and pairs are joined
  into quads. No flat triangle is ever made.
- **Split** acts on the selected edges (both ends selected, or the sides of
  selected faces and lines in line mode). Cuts: 1 to 32. Conditional lines
  along a split edge keep their control points. The new points and the
  edges' ends are selected afterwards.
- **Rules.** Catmull-Clark: face points are the corner average; edge points
  average the ends and the two face points; a vertex goes to
  (Q + 2R + (n − 3)P) / n. Loop: edge points 3/8 of each end and 1/8 of each
  far corner; vertices with Warren's weights (3/16 for three neighbours, else
  3/(8n)). A vertex on two sharp edges follows them (6/8 itself, 1/8 each
  end); on three or more it stays. Loop cuts quads into two triangles first,
  along the shorter diagonal. Simple moves nothing: triangles into four,
  quads into four round their middle.
- **Edges shared by three or more selected faces** count as sharp.
- **Warped quads.** A smoothed quad that is not flat within 0.5° is written
  as two triangles, as everywhere else.
- **Levels** 1 to 4 (each level makes four times the faces).
- **Points that don't move keep their exact text**; everything new is
  rounded to the coordinate decimals once, at the end, so the inside of the
  calculation is not rounded level by level.
- **Conditional lines** on an inner subdivided edge get new control points
  from the faces now on each side; on the border they keep theirs. The Edger
  never adds lines along the selection's border, so the neighbours'
  look is unchanged.
- **Smooth** moves each selected vertex a factor (0 to 1) of the way to the
  average of its neighbours along face sides, all at once, repeated 1 to 100
  times. A vertex on an open border uses only its border neighbours, so the
  outline does not shrink inwards; a vertex on no face uses its edge lines.
  Unselected vertices stay. Every line using a moved vertex follows,
  conditional line control points included. In line mode, the vertices of
  the selected lines are smoothed.
- **Adjusting** runs the command again, in place of its last step, on what
  it first acted on (not on what it selected afterwards).
- **Keys.** None by default (Blender has none either; it uses menus). The
  commands are in the Geometry menu and the 3D view's right-click menu, and
  can be bound in Settings.
