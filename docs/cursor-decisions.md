# 3D cursor and origin: decisions

Like Blender's 3D cursor, for placing things and setting the origin. Agreed
2026-12-15.

1. **Set origin:** "Origin to cursor" moves all of the file's geometry so the
   cursor's point becomes 0,0,0, as one undo step. The cursor goes to 0,0,0
   with it.
2. **Placing the cursor:** Shift+right-click in the 3D view, snapping like
   Draw (vertices, edge middles and edges, then the grid on the face or view
   plane); Ctrl for no snapping.
3. **Snap menu (Shift+S, at the pointer):**
   - Cursor to selected;
   - Cursor to world origin;
   - Selection to cursor: the selection moves as a whole so its middle lands on
     the cursor;
   - Origin to cursor.

   The Scale gizmo loses Shift+S; it keeps its header button.
4. **Uses of the cursor:**
   - the Primitives panel's Centre starts at the cursor, with a button to take
     it again;
   - a **Pivot** choice (selection's middle or 3D cursor) for R, S, the gizmo
     and the Selection panel's rotate, scale and mirror, picked in a dropdown
     on the 3D view's top bar and remembered between sessions;
   - Add > Vertex with no vertex selected puts a helper vertex on the cursor.
5. **Where it lives:** one cursor per tab, starting at 0,0,0, not saved in the
   file.
