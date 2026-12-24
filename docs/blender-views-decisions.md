# Blender-style views: decisions

## Round 1 (2026-12-15)
1. **View keys:** like Blender.
   - Numpad digits change the view; top-row 1/2/3 stay the select modes.
   - An "Emulate numpad" setting (off by default) makes the top row change
     the view instead, for laptops.
   - egui reports numpad digits as the same keys as the top row. On Windows
     the app reads the key codes in its own window messages to tell them
     apart, not with a keyboard hook, which virus scanners take for a key logger.
2. **Mouse:** Blender's is the default.
   - Middle-drag orbits, Shift+middle pans, Ctrl+middle zooms.
   - Holding Alt while orbiting snaps to the nearest axis view.
   - Right-drag orbit stays available as a setting.
3. **Auto perspective:** on by default, with a setting.
   - An axis view (or an Alt snap) makes the view orthographic.
   - Orbiting away goes back to perspective.
4. **Extra keys:**
   - Numpad 2/4/6/8 orbit 15°; Ctrl+Numpad 4/6/8/2 pan; Numpad 9 flips to
     the opposite side.
   - Numpad 5 toggles perspective and orthographic; Numpad . frames the
     selection; Home frames everything.
   - Numpad + and - zoom.
   - Not wanted: the backtick view pie menu.

## Round 2: floating sidebar, edge loops, select tools (2026-12-15)
1. **Sidebar:** floats over the 3D view as Blender's region overlap does.
   - It sits in the top-right corner and is only as tall as its contents.
   - It is slightly see-through, with rounded corners.
   - The view runs underneath it, and the tabs stay on the right edge.
2. **Edge loops:**
   - Blender's rule through quads.
   - Over triangles, the loop carries on along the straightest next edge,
     stopping at a sharp turn or back at the start.
   - A border edge follows the border.
3. **Loop clicks:**
   - Double-click or Alt+click selects the loop; Shift adds.
   - Ctrl+Alt+click selects the edge ring.
4. **Select tools,** in a new Select menu in the 3D view header:
   - Select Similar (Shift+G): coplanar, normal, area, edge length,
     direction, colour, type.
   - L (linked under the mouse), Ctrl+L, and Ctrl+Numpad +/- to grow or
     shrink.
   - Loops, rings and the boundary loop from the selection.
   - Sharp edges, non-manifold edges, loose geometry, faces by sides,
     Ctrl+click shortest path, checker deselect and random.

## The floating sidebar removed (2026-12-24)
- It showed the same fields as the docked Selection panel and covered the part,
  so only the panel is left, redesigned (Claude Design canvas "Part Studio
  selection sidebar").
- T hides the panel with the tabs beside it, so the view gets the room, and
  brings them back in the same place. Behind another tab, it comes to the front.
- The Tool and View tabs repeated the 3D view's top bar, the menus and
  Settings. Field of view moved to Settings > 3D view; typing the camera's
  distance and target is gone.
