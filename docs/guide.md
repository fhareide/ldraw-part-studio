# LDraw Part Studio: user guide

Everything the app and the `ldps` command can do, in detail. For what the
project is and how to get it, see the [README](../README.md).

## Design rules

- **The text is the source of truth.** Every line keeps its exact original
  text. Edits (yours, or from the 3D view later) replace whole lines, so lines
  you did not touch never change. Reading and writing the full official library
  gives back identical bytes.
- **Numbers are exact decimals, not floats.** Rounding works on the decimal
  digits (half away from zero), so `0.0005` to 3 places is always `0.001`.
- **Fixes are text edits.** Every automatic fix is a list of line edits that
  can be previewed and undone like any other edit.

## Layout

| Crate | What it is |
| --- | --- |
| `crates/ldps-core` | Parser, document model, exact decimals, rounding, checks, header rules, library lookup, LDConfig colours |
| `crates/ldps-cli` | The `ldps` command |
| `crates/ldps-app` | The editor: text and 3D views of one file, kept in sync (egui + wgpu) |

## The editor

```
cargo run --release -p ldps-app -- path/to/part.dat
```

- Every keystroke re-parses, re-checks and rebuilds the 3D view (subfiles stay
  cached), typically in a few milliseconds.
- The cursor or selection in the text highlights the matching geometry in 3D.
  Clicking geometry in 3D selects the line that drew it (for subfiles, the
  type 1 line).
- Problems are listed in their own panel; click one to jump to its line, or use
  its fix button. A problem with a face or a line is also pointed out in the 3D
  view: its line in orange, the other line it is about in blue and what is wrong
  in red (the part drawn twice, a bad corner, where to split), with a card that
  says what to do. It stays until the problem is solved or you close it (Esc).
  Tick **Frame in 3D** and the click also brings the place into the middle of the
  view, and turns the view if it is hidden or seen edge-on; right-click >
  **Frame in 3D** does it once. Tick **Selected** to list only the problems of the
  selected lines and of the lines using a selected vertex.
  Problems are grouped by type (worst first), with a count; click a group's
  name to fold it. A group's **Fix N** button fixes every problem of that
  type as one undo step (Fix similar), and **Select** selects their lines in
  the text and in 3D (Select similar). Right-click a problem or a group for
  the same, and for **Copy problem info** (line, severity, message, code, the
  line's text and the fix). **Ctrl+.** quick-fixes the worst fixable problem
  on the line at the text cursor (Tools > Quick fix; rebindable).
- Controls: left-click picks, left-drag selects with a box (left to right:
  fully inside; right to left: touching; Shift adds, Ctrl removes). In face
  mode the box takes every face it touches that can be seen there (any face
  it touches in X-ray), as in Blender. Edge and conditional lines are hidden
  only by faces in front of their middle, so the faces they lie on never cut
  into them at steep angles. The Selection panel counts what is selected
  (vertices, edge and conditional lines, triangles, quads, subfiles). The mouse
  works like Blender's:
  - middle-drag orbits, Shift+middle pans and Ctrl+middle zooms;
  - holding Alt while orbiting snaps to the nearest axis view;
  - orbiting stops at straight up and straight down (a drag on the axis balls in the
    corner does not). **Free rotation** (view
    menu, or Settings > Mouse and picking) turns the view any way, also upside down and
    tilted; a standard view puts it upright again;
  - the wheel zooms towards the surface under the mouse, close enough to see a
    gap of 0.001 LDU.

  Settings > Mouse and picking can switch to right-drag orbiting. Then Alt+left-drag also
  orbits and middle-drag pans. Help > Keyboard shortcuts lists everything.
- **Numpad views, as in Blender:**
  - 1, 3 and 7 show the front, right and top; with Ctrl, the back, left and
    bottom. 9 shows the opposite side.
  - 2, 4, 6 and 8 orbit 15°; with Ctrl they pan.
  - 5 switches perspective and orthographic; + and - zoom.
  - Numpad . frames the selection and Home frames everything.
  - The top-row digits stay the select modes. Settings > Mouse and picking >
    Emulate numpad makes them change the view instead, for keyboards without a numpad.
    On Windows the app tells the numpad from the top row; elsewhere, use
    Emulate numpad.

### The window

- **Menus on a Mac:** they are in the menu bar at the top of the screen, not in the
  window.
- **Full screen:** View > **Full screen** (F11; on a Mac Globe+F or the green
  button) fills the screen, and the same again leaves it. On a Mac the menu bar
  stays visible in full screen, and the red and green buttons are at the left of the
  window's top row: the green one leaves full screen. The top row then also has the
  file's name (hover for where it is), with a dot when it has unsaved changes.
- **Panels:** Text, 3D view, Problems, History, Selection, Geometry tools,
  Colours and Parts library are tabs that can be dragged, split, stacked and
  closed. The Window menu reopens them and resets the layout, which is saved
  between sessions.
- **Small windows:** the window can be as small as 720 x 440. The 3D view's bar stays one row: with less room its words go, then the select and shading buttons become menus. Only below about 380 points does it wrap. In the menu bar, Build | Review moves next to the menus when the middle is taken, and the search field shrinks to its icon. Panels keep their content to their own width: rows wrap, and long paths and status messages are cut short, whole on hover.
- **Menus:** File (with Open recent), Edit, Select, View, Geometry, Tools,
  Window and Help. There is no tool bar: the search box at the right of the
  menu bar opens the command palette (Ctrl+Shift+P). Every command has one
  entry point, so menus, the palette and shortcuts all do the same thing.
  Panels keep their own commands in a ⋯ menu.
- **Settings (Ctrl+,):** pages in three groups. App: General (start-up,
  autosave), Appearance (theme, interface scale, also with Ctrl+Plus /
  Ctrl+Minus / Ctrl+0, accent colour), Keyboard (every shortcut) and AI agents.
  Parts: Library and import, New parts (author and license), Precision and
  checks. Editing: Text editor, 3D view, Mouse and picking, Geometry tools.
  **Find a setting** searches all pages. A dot marks the pages you changed;
  changes apply on Save, and **Reset page** puts one page back to the defaults.
- **LDraw library:** Settings > Library and import takes LDraw's official
  library as a folder with `parts` and `p`, or as the `complete.zip` from
  LDraw.org without unpacking it (or the folder the zip is in). Empty looks in
  `$LDRAWDIR` and the usual places, for either.
  - **Additional libraries** are searched after it, from the top down: folders
    or zips, such as the Parts Tracker's unofficial parts (`ldrawunf.zip`) or
    your own. An `unofficial` folder inside the library, and an `ldrawunf.zip`
    next to `complete.zip` or in the library's folder, are found by themselves.
  - **Unofficial parts > Download** fetches the Parts Tracker's `ldrawunf.zip`
    from LDraw.org (about 70 MB) into the settings folder and uses it at once,
    after your additional libraries. **Update** downloads it again only if
    LDraw.org has a newer one, and **Remove** deletes it. Part Studio never
    looks for it by itself. The command line needs `--extra-library` for it.
  - An official part always wins over one with the same name in the others.
  - A file from a zip opens like any other library file; it can only be saved
    somewhere else.
- **Safety:** unsaved changes are kept in an autosave every few minutes. If
  the app did not close normally, a bar over the text of that file (or of the
  part, for its subfiles) offers to restore or discard them; nothing pops up
  at start, and autosaves that match their file are dropped. Others wait
  under File > Recover unsaved work. Closing, New and Open ask before
  throwing changes away.
- **Files changed elsewhere:** when another program changes an open file,
  Part Studio reads it again (one undo step, so Ctrl+Z goes back). If the
  file has unsaved changes here, it asks: **Reload** (your changes stay in
  Undo) or **Keep mine**. A deleted file stays open, marked as not saved.
  Subfiles the part uses are read again too. It looks every two seconds
  while the window has focus (the library's files when it gets focus back),
  by modification time: no watcher runs.
- **Your own library:** a part in a folder of your own with `parts` and `p`
  (say `User/parts/mypart.dat`) finds the files in `User/p`, `User/p/48`,
  `User/p/8`, `User/parts` and `User/parts/s`; there is nothing to set up.
  References are looked for next to the part first, then in the LDraw library,
  the additional libraries, then in your own folders, so an official file wins over one of yours with the
  same name unless yours is next to the part.
- **Drop files on the window:** `.dat`, `.ldr` and `.mpd` files open in
  tabs; an `.obj` opens the Import OBJ window (see below).
- **Models (`.mpd`)** of whole sets can be very large and slow here, as this is an
  editor for parts. They open when you ask for it, but are not reopened when the
  program starts.
- **Parts library:** search parts, primitives and subparts by name or title;
  double-click to insert a reference after the selection.
- **Colours:** click to recolour the selection; right-click sets the colour
  the 3D view uses for 16. **In this part** at the top has just the colours the
  file uses, by number, to swap between them without a search; point at one for
  its name and how many lines use it. Edge colour 24 and direct colours
  (0x2...) are left out.
- **3D view:** faces, edge lines and conditional lines drawn as LDraw
  specifies: quads split on the 1-3 diagonal, BFC with mirrored matrices,
  INVERTNEXT and NOCLIP, uncertified faces two-sided, colours 16 and 24
  inherited, and conditional lines tested on the GPU every frame. Edge and
  conditional lines each have a thickness of their own (Settings > 3D view, which
  also has the field of view). Conditional lines look like edge lines, but for
  when the view shows every one of them: with Shift+C, while you select or add
  them, and just after the Edger added some. Then they are purple (Settings can
  change the colour or turn it off). A line with a colour other than 24 in the
  file is drawn in that colour, handy for temporary building lines; the checks
  still report it. View menu:
  wireframe (Z: the sides of every face plus edge and conditional lines), every
  conditional line (Shift+C), BFC colours (B), red back faces with
  the front ones in their own colours (Shift+B), smooth shading (curved where
  conditional lines say so), lighting.
- **The bar over the 3D view** (as in Blender) is one row, and nothing in it
  moves when you choose something else. In a narrow view the words go first,
  then the select buttons become a menu.
  - **Left, what a click picks:** everything; vertices, edges, faces;
    subfiles (a brick), edge lines, conditional lines (dashed). Shift-click
    combines types. Beside them, Edit subfiles in place.
  - **Middle, how things move:** the orientation, the pivot (the middle of the
    selection or the 3D cursor), and the magnet with its menu: grid step, what
    to snap to and with which point. While you draw, the drawing plane takes
    the place of the orientation and the pivot.
  - **Right, how the part is drawn:** the **Overlays** menu (edge and
    conditional lines, wires on faces, BFC colours, dots on all vertices (V),
    floor, axis balls, statistics), X-ray (Alt+Z: faces half see-through,
    picking goes through them, and in face mode every face shows a dot in its
    middle to click, as in Blender), and shading: wireframe, solid, solid
    smooth (Unlit is in View > Shading). The normal view is solid with thin
    wires on every face.
- **The tools** are in a column at the left of the view: Select (no gizmo,
  nothing is drawn), Move, Rotate and Scale, Draw, and the five Add tools.
- **Perspective or orthographic** (O): the round button under the axis balls.
- **Statistics** (what a click picks, how much is selected) are at the bottom
  left.
- **Dots, as in Blender:** vertex mode shows a dot on every vertex; edge and
  line modes show none; face dots show only in X-ray. Overlays > dots on all
  vertices shows them in every mode.
- **Edit in place** (Tab, the button after the select icons): a click
  on a subfile of your own (open in a tab, next to the part or in your own library; never a library
  file or primitive) switches the editor to that file and selects there; the
  text editor, selection and undo follow, and the camera stays where it is.
  The subfile is drawn where its copy sits, with the rest of the part around
  it (faded, solid or hidden: see [the bar inside a subfile](#subfiles-in-context)).
  A click on the part goes back; a click on another copy of the
  same subfile edits that copy. Library files and primitives belong to the
  file that references them.
  Every copy of the subfile changes as you edit, and shows the selection
  and the selected vertices too.
- **Select modes:** Vertex, Edge and Face (keys 1–3), as in any 3D program,
  Subfiles (type 1 references, key 7, next to Face), then the LDraw line
  types 2 (edge lines) and 5 (conditional lines) (keys 4 and 5), and
  Everything (6). Face mode takes only triangles and quads, also single ones
  inside subfiles (see "Faces inside subfiles" below). An edge is any side of a triangle or quad, or any
  line. Picking it selects its two vertices, so Move carries both, and the
  faces and lines that share them follow. Selected edges are drawn bold.
- **Move, rotate and scale** as in Blender:
  - **Keys:** G, R and S start a move, turn or scale with the mouse. G, R and S switch between them while it runs. A click or Enter keeps the change; Esc or a right-click cancels it.
  - **Axis locks:** X, Y or Z locks to that axis in the file's own axes. Pressing it again locks to the same axis in the chosen orientation (Normal while that is Global), and a third press removes the lock. Shift+X/Y/Z locks to the plane of the other two axes.
  - **Guide line:** a locked axis shows a line through the selection, with ticks where a move can land and longer ticks every stud (20 LDU).
  - **Snapping** ([decisions](snapping-decisions.md)), as in Blender: the magnet in the 3D view's header (Shift+Tab) turns it on or off, and Ctrl flips it while held. The menu beside it picks what to snap to, any mix: grid steps, vertices, edges and their middles, faces. A move lands on a vertex, edge or face under the pointer (the part's own or a subfile's), shown by a circle, along a locked axis or plane if there is one; elsewhere it goes in grid steps. "Snap with" picks which point of what moves lands there: the closest (the default), the middle, the average or the vertex selected last. Turns go in 15° steps and scales in steps of 0.1. Shift gives finer steps (a tenth of the grid, 1°, 0.01).
- **Draw** (D, or the pen in the tool column), a poly tool like Blender's Poly Build. It makes faces only, never edge or conditional lines:
  - **Faces from edges:** a click near an open edge (a face's border, or an edge line with no face) adds a triangle from it, with a preview. The next click on the triangle's new side makes the pair a quad when the four points are flat.
  - **Free faces:** away from open edges, three clicks are a new triangle's corners (with a preview); a fourth beside its new side makes it a quad when flat. Esc or a right-click drops corners already clicked. As in Add, 1 to 3 selected vertices are the first corners when Draw starts, and the box at the bottom left changes the last face's points, colour and winding.
  - **Extrude:** dragging an open edge pulls out a quad.
  - **Fill and bridge:** F fills the next face along a hole. B on one edge and then B on another bridges the two.
  - **On an edge:** a click splits the edge there, with the faces and the edge and conditional lines on it, and the new vertex is a free face's first corner. A corner that lands on an edge splits it too. Lines already on a split edge are split with it; none are added.
  - **Fixed base:** Alt+click an open edge to lock it. The preview then stays on it wherever the pointer goes, and the next click places the triangle's third point. Alt+click it again, or Esc, to let it go.
  - **Hints:** the status bar says what a click, a drag and Shift+click would do where the pointer is. The grid round the pointer is sized on screen, so it stays small on tiny parts.
  - **Delete:** Shift+click deletes the line or face under the pointer.
  - **Snapping:** points snap to vertices, then to edges and their middles, then to the grid on the working plane, as ticked in the snap menu. Ctrl flips the magnet, X/Y/Z lock the direction from the last point, and a typed number sets the length.
  - **Working plane:** by default, the face under the pointer, otherwise the world plane facing the view. It can also be a fixed world plane, the selection's plane, or a picked face. A patch of grid shows it around the pointer.
  - **No lines:** edge and conditional lines come from Add (Shift+A) or the Edger (Geometry tools).
- **3D cursor**, as in Blender ([decisions](cursor-decisions.md)): a
  red and white ring, placed with Shift+right-click (snapping to vertices,
  edge middles, edges and the grid like Draw; Ctrl for none). One per tab,
  not saved. Shift+S opens the snap menu: Cursor to selected, Cursor to
  world origin, Selection to cursor (moves it whole, its middle onto the
  cursor) and **Origin to cursor**, which moves the whole file so the
  cursor's point becomes 0,0,0 in one undo step. The **Pivot** choice on the
  top bar makes R, S, the gizmo and the Selection panel turn, scale and
  mirror about the cursor. New primitives are centred on it, and Add >
  Vertex with nothing selected puts a helper vertex on it. The Scale gizmo
  no longer has Shift+S.
- **Add** (Shift+A, or the five icons after the pen on the 3D view's top
  bar), after LDPE: Vertex, Line, Conditional line, Triangle and Quad
  ([decisions](add-tools-decisions.md)). The running one's icon is lit;
  clicking it again stops it.
  - **Points:** the selected vertices are used first, in pick order; clicks
    give the rest, with Draw's snapping (vertices and helper vertices, edges
    and their middles, the grid), X/Y/Z locks and typed lengths, and a
    preview. The vertices show while adding or drawing, in any mode.
  - **Stays on:** one item after another, each its own undo step, until Esc
    or a right-click (the first Esc drops points already clicked). Lines
    chain.
  - **Vertex:** a helper vertex, saved the LDPE way as `0 !LPE VERTEX x y z`.
    It draws a small cross in every mode, can be picked in vertex mode, moved
    with G/R/S and deleted, and stays when lines are built on it. The checks
    list each one as "remove before submitting", with a fix that removes them
    all (also Shift+A > Remove helper vertices).
  - **Conditional line:** on an edge between two faces, the control points
    come from the faces; elsewhere, click the two control points.
  - **Triangle and quad:** they face the camera. A quad whose points cross is
    reordered; a bent or dented one becomes two triangles, and the status bar
    says so.
  - **Afterwards:** the box at the bottom left changes the last item's
    points, its colour and (faces) its winding, still as one undo step.
- **Colour for new faces:** click a colour in the Colours panel with nothing
  selected; it gets a white dot. Add, Draw and extruded edges with no face
  use it (16 at start). Lines are always 24; extruded sides keep their face's
  colour.
- **Take colour from selection** (C, the Geometry menu, or **Take** in
  the Selection panel): the selection's colour becomes the colour for new
  faces, also from a single face inside a subfile. With several colours
  selected it takes the most used.
- **Extrude** (E), as in Blender: the selected faces come out as one piece,
  with sides from their border, following the mouse along their normal. Alt+E
  pulls each face out along its own normal. With edges selected (and no
  faces), E pulls them into quads that move freely. A typed number sets the
  length; X/Y/Z lock another way; a click or Enter keeps it, Esc cancels. The
  new faces or vertices are selected afterwards. Edge lines on edges inside
  the pulled faces go with them; no lines are added.
- **Bevel** (Ctrl+B; Ctrl+Shift+B for vertices), as in Blender: the selected
  edges between two faces are cut off along their length, flat or rounded.
  The mouse sets the width (from the selection's middle), the wheel sets the
  segments; type a width, or S and then the segments (W goes back to the
  width). A click or Enter keeps it. The box at the bottom left then changes
  the width, the segments and the profile (0.5 round, 0.25 straight, higher
  squarer, lower hollow); each change is still one undo step. Several edges
  meeting at a corner close it with a face. Edge lines on a bevelled edge go
  with it, and lines along the edges next to it are shortened to the new
  corners; no lines are added. Vertex bevel cuts the corner off each selected
  vertex.
- **Split edges, Subdivide, Smooth vertices, Flatten, Make round** (Geometry menu, and the 3D
  view's right-click menu; no keys by default, bind them in Settings). Each
  is one undo step, selects what it made, and opens the box at the bottom left
  to change it afterwards ([decisions](subdivide-decisions.md)).
  - **Split edges** cuts the selected edges at the middle, or into equal parts
    (Cuts). The faces on them are filled again with quads and triangles, and
    edge and conditional lines along them are cut too.
  - **Subdivide** splits the selected faces: Catmull-Clark (each face into
    quads, smoothed), Loop (triangles into four, smoothed) or Simple (flat), 1
    to 4 levels. It picks Loop when every face is a triangle, else
    Catmull-Clark. The border of the selection stays put and faces next to it
    get the new points (no T-junctions); edges with an edge line stay sharp.
    Lines along the edges are cut and follow them, and the Edger adds
    conditional lines on the new soft folds (an option in the box).
  - **Smooth vertices** moves the selected vertices towards the middle of
    their neighbours, with a factor and a repeat count. A vertex on an open
    border follows the border, so the outline keeps its shape.
  - **Flatten** puts the selected faces or vertices on one plane, at any angle
    ([decisions](flatten-decisions.md)). The plane is worked out from the points
    that stay when those are flat, or from most of the points when those are, so a bump
    cannot tilt it; else it is the one closest to all points. The box can set it square to X, Y or Z or turn it to an
    exact angle, and move points along one axis instead of the shortest way.
  - **Make round** puts them on a round shape with flat sides, exactly as LDraw's
    primitives have. **Shape** is worked out, and can be chosen:
    - **Minifig head:** the plain head (3626) with its rounded top and bottom, so all
      of a printed face can be selected at once.
    - **Cylinder:** 16 sides, or 8, 32 or 48. Points move straight towards or away
      from the axis (X, Y or Z). Axis, middle and radius are worked out and can be changed.

    A face that reaches across a fold between two sides stays as it is; the box
    says how many do.
  - With both, edge and conditional lines follow. Points shared with faces that are not
    selected stay, unless **Move the border too** is on; points on a subfile
    always stay, and so do points farther off than **Move at most** (1 LDU to
    begin with). Vertices picked one by one all move, and the points around them
    set the plane or cylinder. The box counts what moved and what stayed.
  - New points get the building decimals; points that don't move
    keep their text.
- **Gizmo** on the selection: arrows to move, rings to rotate, or handles to scale. Drag one to work along that axis; the middle handle moves freely, scales evenly, or (the outer ring) turns about the view.
  - **Switching:** the tool column, or Shift+R/S for rotate and scale, pick the gizmo, and picking the one shown hides it. (Shift+G is Select similar, as in Blender.)
  - **Orientation:** Global (the file's axes), Local (a selected subfile's own axes) or Normal (along the selected faces' normal, with X along a selected edge). Pick it in the header, press comma, or click its name under the gizmo.
- **Select modes change the view** (as in Blender): vertex mode puts a clear
  dot on every vertex (faint where hidden behind faces); edge line and
  conditional line modes draw those lines wider (conditional line mode shows
  every one, so hidden ones can be picked); face mode puts a dot in the middle
  of every triangle and quad.
- **Axis balls** in the top-right corner, as in Tex2LDraw. Click a ball to look from there: the
  view turns to it with the part in the middle. Click it again for the opposite side. Drag the
  balls to turn the part, also past the top and the bottom. The house goes back to the slanted
  view. A nearer ball is bigger and brighter.
- **Subfile vertices:** in vertex mode the corners drawn by subfiles, library
  files and primitives included, show as hollow rings. With editing in place
  (Tab) on they can be picked to measure, build faces from or fit primitives
  to, but they are read-only. Ctrl+C copies one as a helper vertex
  (`0 !LPE VERTEX`). With it off they show as faint small dots and
  can't be picked: moves, Draw and the 3D cursor only snap to them.
- **Adjust last tool:** after Edger, Unificator, Rectifier, Slice or
  Intersector runs from a menu, its options float over the bottom left of the
  3D view; changing one runs the tool again in place of its last step.
- **Views:** Front, Top, Left, Iso and the others snap to an orthographic view
  (top and bottom look exactly straight down and up). An Alt snap does the
  same, and orbiting away goes back to perspective, like Blender's Auto
  Perspective. O or Numpad 5 switches between the two by hand.
- Settings, the layout and the keymap live in `%APPDATA%\LDraw Part Studio`,
  `~/Library/Application Support/LDraw Part Studio` or
  `~/.config/ldraw-part-studio`.

### Editing in text and 3D together

- Selected vertices are highlighted behind their x y z values on every line
  that uses them, and lines selected in 3D get a tinted row, so the text shows
  exactly what a move will change.
- Each line's colour number has a box behind it filled with that colour (16
  and 24 in the main colour and its edge colour). Click the box for a colour
  picker: type part of a name ("dark blue") or a number, then click a colour
  or press Enter for the first; Escape closes it.
- **Move adjacent data** (Edit menu, the Adjacent button, on by default):
  moving, rotating, scaling or mirroring lines also moves the edges,
  conditional lines and faces on the same points, so nothing tears open. With
  it on, the vertices that will come along are highlighted in the text too.

### Moving and selecting in the text

- **Margin:** a click on a line number selects the line, a drag several lines,
  and Shift+click everything up to there. The arrow beside a subfile line still
  unfolds it.
- **Page Up and Page Down** move the caret a page, with Shift they select. With
  the mouse over the text and the keyboard elsewhere they only scroll.
- **Ctrl+R** puts a subfile reference after the caret's line, ready for the
  file name, as in LDPE. "Go to 3D view" is Ctrl+Shift+R.

### Suggested files for type 1 lines

Start a type 1 line and type a name or a description: `1 stud`, `1 16 4-4` or
`1 16 brick 2 x 4`. A list opens under the caret with the parts, subparts and
primitives that fit, from all your libraries, the files next to the part and the
subfiles open in tabs. The primitives most used in official parts come first.

- **Tab**, Shift+Tab and the arrow keys go through the list. The marked file is drawn in
  the 3D view, lit up and seen through the part. The text does not change yet.
- **Enter** or a click puts it in, as one undo step; **Esc** closes the list.
- What is missing is filled in: colour 16, the position and a plain matrix. A colour or
  position you typed is kept (`1 4 10 0 0 stud`), and in a whole line only the file name changes.
- `p\` lists only primitives, the most used first; `p\cylinder` searches in them. The file is
  put in without the `p\`, as LDraw wants it. `48\` and `8\` list those folders.
- `s\` lists only the subparts in the folder `s` next to the file you work on. Subparts of the
  libraries are found by number or description, without `s\`.
- **Settings > Text editor > Place new parts at** is where a line without a position goes:
  the 3D cursor (Shift+right-click in the 3D view puts it somewhere; it starts at 0,0,0)
  or always 0,0,0. In a subfile unfolded in the part's text it is always 0,0,0.
- `1 16 3001` may be a part or a position, so the list opens with nothing marked: press Tab
  to take a file from it. Enter starts a new line as usual.
- **Ctrl+Space** (Option+Space on a Mac) opens the list at any time, also for a file name
  already there. **Suggest files while typing** in Settings turns off the rest.
- What it lists is chosen in the same place: parts, subparts, primitives and your own files.
  `p\` and `s\` list theirs whatever is chosen.

### Hiding, commenting and the text bar

- **Hide while working:** H hides the selection, Shift+H everything else,
  Alt+H shows it all again. Hidden lines are not drawn or picked and show
  grey in the text; nothing about hiding is saved. Editing a hidden line
  shows it again.
- **Double-click** selects a whole number, with its sign and decimals, or a
  whole file name with its `.dat`; elsewhere a word.
- **Comment out:** Ctrl+/ puts `0 // ` in front of the selected lines, or
  takes it off.
- **Frame in 3D (Alt+F):** brings the selected lines, or the line at the cursor,
  into the middle of the 3D view. A single face or line that is hidden or seen
  edge-on also turns the view. It is in the bar over the text and in the text's
  right-click menu, and works while you type.
- **The bar over the text:** Undo and Redo (the tip names the step), History
  (every change to the file with when it was made; a click goes back or
  forward to it, as in the History panel); comment, hide, show all, draw only the
  selection; find and replace (Ctrl+F, Ctrl+H, match case, within the
  selected lines, Replace all); Round the selection (Alt+C) on the axes
  ticked, moving shared corners together and cutting float noise such as
  `1.20000004`, with a **Decimals** field to round to another number than the one in
  Settings; Sort by line type or colour; move lines up and down
  (Alt+Up/Down); Flip, Inline, Split quads, To quads; Insert a history,
  keywords or subfile reference line after the cursor.

### Decimals

New and moved points get 10 decimals while you build, so that rounding errors do
not add up. The Parts Tracker takes 5 at most, so a finished part must be rounded:

- In Build, the Problems panel has one line for it: how many lines have too many
  decimals, with a **Round the part** button. **Tools > Round all numbers** does the same.
  It rounds to 4 decimals (5 for matrices), as one undo step, with the faces that
  collapse by it removed, and says whether that made new problems, such as bent quads.
- To round to fewer decimals, such as 2 for a flat pattern, open the rounding button over
  the text and set **Decimals** there. It goes for that menu and for Round the selection
  (Alt+C) until you choose **Back to 4** or close the program. The settings, Round the part
  and Tools > Round all numbers stay as they are, and so do the decimals of matrices.
- Saving never rounds. Review lists every line with too many decimals.
- Coordinates and lengths are shown with the same decimals; angles with 4.
- Moving, drawing on a plane square to an axis, turning and scaling by hand go in steps
  of 4 decimals, as finer ones would be chance. Snapping to a point takes that point exactly.
- **Settings > Precision and checks** has the decimals while building and those of the
  finished part. With the same number for both, new points are rounded at once.

### Subfiles in context

Files open as tabs over the text, always shown, with + for a new part. A
tab's close cross is inside it and shows on the open tab and under the mouse
(the panel tabs work the same way; middle-click closes any). Closing the last
file leaves a new, empty part.

A type 1 line has a fold arrow in the gutter: click it to unfold the
subfile's lines right below it, in a tinted
block with the subfile's own line numbers. Edit them there as any other line:
the edit goes to the subfile, and every copy changes in 3D. The block's lines,
under the text cursor, light up in every copy. One reference shows the file at
a time (the others say where it is unfolded); an edit cannot cross the block's
edge; Ctrl+Z undoes the file the cursor is in; Save writes the part and the
subfiles it shows. Library files unfold read-only, greyed, with "Edit anyway".

With Edit subfiles in place on (Tab), a click in 3D on a subfile makes it the
file being edited, with the part drawn around it, while the text goes on
showing the part with the subfile unfolded at its line. Every select mode
(vertices, edges, faces) and tool then works on the subfile's own geometry,
and edits show in every copy. Lines of the part can still be edited in the
text; Save writes both. A click on the part's own geometry goes back to the
part (the subfile stays unfolded); the fold arrow folds it up. A subfile
inside a subfile is edited in its outer subfile, where the inner one is picked
whole (folds go one level deep). With it off,
a click picks the subfile whole, as a library part, and folds its block back up.

A subfile with changes not saved yet has an orange dot by its fold arrow,
folded or not, its block's note says so, and its tab has a star.

A click lands where it was aimed when it switches files: on a corner in
vertex mode or an edge in edge mode, the file is the one whose corner or edge
it is (corners often lie off every face). Editing a subfile in place, a click
on one of the part's lines in the text goes back to the part with that line
selected; turning Tab off goes back to the part, the subfile still unfolded.

A subfile opened only to be edited in the part's text (unfolded, or edited in
place) has no tab of its own. It gets one when you open it on purpose (Ctrl+click,
"In context", Alt+Enter), and closing the part closes the hidden ones that
have no unsaved changes.

**Ctrl+click** (Cmd+click on a Mac) always opens a subfile in its own tab:
on its line in the text (also a line inside an unfolded block), or on its
geometry in 3D.

Inside a subfile a bar at the top of the view shows where you are: an arrow
back to the part, the subfile's name, `<` and `>` to step through its copies
(mirrored ones say so in their tooltip), and how the **part around it** is
drawn: Solid, Faded (see-through, and clicks go through it to the subfile) or
Hidden. The choice is kept for the next subfile.

To work on a subfile in its own coordinates, click "In context" after its line
or press Alt+Enter on it: it opens in its own tab. The 3D
view then draws the part around one copy of the subfile, in that
copy's coordinates (its own place in the part with Edit in place on), so every tool works on the subfile while you see where it
sits. Edits
show in every copy and in the part's tab at once, before anything is saved
(File > Save all writes them). Library files open locked until you choose
"Edit anyway".

### Platforms

Windows, macOS and Linux from the same code (eframe and wgpu: Direct3D 12 or
Vulkan, Metal, Vulkan or OpenGL). `.github/workflows/ci.yml` checks formatting,
clippy and tests on any of the three; `release.yml` builds a Windows zip, a
universal macOS `.app` in a `.dmg` and a Linux tarball.

### Editing in 3D

Every 3D edit is written back to the text as line edits and is one undo step
(Ctrl+Z / Ctrl+Y cover typing and 3D edits alike).

- **Modes:** 1 vertices, 2 edges, 3 faces, 7 subfiles, 4 edge lines,
  5 conditional lines, 6 everything. Shift+click adds or takes off, a left-drag
  box selects in every mode, Esc clears.
- **Faces inside subfiles**, library files and primitives included: in Face
  mode (3) a click selects the single face a subfile draws; in modes 4 and 5
  its edge and conditional lines. Shift+click adds or takes off, L takes all
  of that kind in the subfile, and a box takes them when it holds nothing of
  the file itself. The subfile never changes. With them selected:
  - Ctrl+C copies them, placed, coloured and wound as the subfile draws them;
  - Ctrl+D, or **Copy into the part** in the Selection panel, puts the copies
    straight in the file, selected;
  - Isecalc works on just those faces.
  In Subfiles mode (7) and Everything (6) a click takes the subfile whole. With
  Edit subfiles in place on (Tab), a click on a subfile of your own edits it.
- **Selecting as in Blender** (the Select menu):
  - **Clicks:** a double-click or Alt+click on an edge selects its loop (in
    edge and vertex modes); Shift adds it, Ctrl+Alt+click selects the ring.
    Ctrl+click selects the shortest path from the last pick, along edges or
    across faces.
  - **Loops:** through quads, a loop goes straight across each corner. Over
    triangles it carries on along the straightest edge and stops at a sharp
    turn. A border edge follows the border round.
  - **Linked:** L adds what is joined to the part under the mouse, and Ctrl+L
    what is joined to the selection. Alt+L selects only the connected area of the
    same colour round the selected faces: it goes on where two faces, or a face and a
    subfile, share a whole side.
  - **More and less:** Ctrl+Numpad + and - grow or shrink the selection by one
    ring.
  - **Select similar (Shift+G):** coplanar, same normal, area or perimeter for
    faces; same length or direction for edges; same colour or type for lines.
  - **By trait:** sharp edges, non-manifold (open) edges, loose geometry,
    triangles, quads. Also checker deselect and select random.
  - **Adjust afterwards:** a box at the bottom left changes the threshold,
    angle or ratio of the last of these, as in Blender.
- **Move (G):** moves the selection with the mouse, live in the text. X/Y/Z
  lock an axis, the grid snaps the offset, click or Enter finishes, Esc or
  right-click cancels.
- **Shared vertices:** moving a vertex moves it in every line that uses that
  exact point, so corners stay joined.
- **Tools:** Add (Shift+A, below) for new lines and faces;
  Merge (M, below); Snap to grid; Flip (W) winding, or
  INVERTNEXT for subfiles (a flat subfile gets a -1 scale on its flat axis
  instead, as `BFC INVERTNEXT` is an error there); Delete. A `0 BFC INVERTNEXT` goes with its subfile
  when that is copied, cut, duplicated, deleted or moved to a new subfile.
- **Copy, cut and paste** ([decisions](clipboard-decisions.md)):
  Ctrl+C, Ctrl+X and Ctrl+V in the 3D view (also in the Edit menu and the
  right-click menu) go through the system clipboard as plain LDraw lines, so
  lines copied in the text editor or another program paste into the view,
  and the other way round. A copy in vertex mode takes the lines that use
  the selected vertices. A paste goes in after the selection (at the end
  with nothing selected) as one undo step, and the pasted lines are
  selected. A whole file pasted loses its header lines; text with no LDraw
  line in it is not pasted. The keys can be changed in Settings.
- **Merge (M):** a menu at the pointer, as Blender's. At first selected, at
  last selected, at average (Shift+M) move every selected vertex to one
  point. To nearest vertex, edge or face moves each selected vertex on its
  own to the nearest unselected vertex, the nearest point on an edge, or the
  nearest point on a triangle or quad, no further than "Merge nearest
  within" (Settings, Tools; 1 LDU, 0 for no limit). Subfiles' vertices,
  edges and faces count as targets but never change. "To nearest edge and
  split it" also splits the faces and lines along that edge at the new
  point (a quad becomes a quad and a triangle), so no T-junction is left.
  Each is one undo step.
- **Faces that collapse** because vertices were merged, moved or snapped onto
  each other are cleaned up in the same undo step: triangles and lines with
  no size are removed, and a quad that lost a corner becomes a triangle. The
  status bar says how many. Such faces that were in the file already stay,
  and the Problems panel lists them with a fix.
- **Selection panel** (T shows and hides it, with the other tabs beside it):
  - what is selected, and how many lines use the selected vertices;
  - X, Y and Z of a vertex, or of the middle of several vertices, faces or
    subfiles. Enter or Tab moves them to a typed number; dragging a field
    moves them as you drag, as one undo step. Esc leaves them where they were.
    Vertices of subfiles are read-only;
  - lengths and angles (Measuring, below); a click on a number copies it;
  - the selected subfiles, each with a button that opens it, and the colour,
    with a button to the Colours panel;
  - move, rotate, scale and mirror by numbers, about the selection's middle or
    the 3D cursor. Mirroring flips polygon winding to keep BFC; subfile
    references need no change.

### Primitives

The Primitives panel (Window menu) turns a shape into the primitive lines
that draw it. Pick a kind (circle, disc, negative disc, chord, ring, cylinder,
open or closed cylinder, cone, sphere), its centre, axis, radii, height and how
much of a circle, or press **From selection** to fit a circle through the
selected vertices or lines: centre, radius, axis and arc are filled in.

It follows the library's rules and checks every file name against your library:

- Fractions are named the LDraw way (`1-4`, `3-16`, `2-4` for a half) and the
  resolution is picked from the angles: standard (16 segments) for multiples of
  22.5°, hi-res `48/` for multiples of 7.5°, or the one you choose.
- An arc with no file of its own is made from ones that exist
  (`7-16cylc` = `3-8cylc` + `1-16cylc`, the second turned to follow on).
- Rings and cones use the `ringN`/`conN` whose shape matches (inner / width =
  N) and are scaled; when none does, the band is split into ones that do, with
  edges that stay round to 4 decimals. A cone's bands are stacked at the right
  heights.
- Spheres are built from octants (`1-8sphe`, `2-8sphe`, `4-8sphe`).
- The matrix always keeps the primitive's handedness, so nothing is mirrored.

The lines are shown before they go in, with notes on any split, and are
inserted after the selection as one undo step.

#### Find primitives in the geometry

Imported and drawn parts arrive as plain triangles, quads and lines. The
**Find primitives** section of the Primitives panel (also Tools > Find
primitives in the geometry) looks through the selection, or the whole part
when nothing is selected, for what a library primitive draws:

- circles, arcs, discs, negative discs, chords, rings, cones, and plain, open
  and closed cylinders, at 8, 16 or 48 segments;
- studs and stud tubes (`stud.dat`, `stud2a.dat`, `stud4a.dat`, ...) as a
  whole.

Every find is checked against the real library file:

- every face it replaces must lie on the primitive, and together they must
  cover it;
- every edge line the primitive draws must already be there;
- conditional lines it adds are fine, and the list says how many.

The **Tolerance** (0.05 LDU by default) says how far the geometry may be from
the primitive. Each find shows how far off it was.

The finds are listed with a tick box each:

- Clicking one selects its lines in the view and the editor.
- **Before** lights the ticked finds in the part; **After** draws the part as
  it would be with them replaced (from a copy: nothing changes, and the view
  is only for looking). Click the lit one again to go back to the plain view.
- **Replace** swaps the ticked ones for type 1 lines as one undo step.
- Centres and radii are rounded to the numbers the author meant (6, not
  6.00006), and matrices are kept plain and never mirrored.
- Faces wound the other way get `0 BFC INVERTNEXT`.

Circles with a segment count that has no primitive (24, 32, ...) are found
too. They are marked **changes shape**, drawn with 16 or 48 segments, and left
unticked.

From the command line: `ldps prims part.dat` lists the finds, and `--write`
replaces those that keep the shape.

### Header

The Header panel (Window menu) shows every header line as a field, so the
header can be written without a separate program. It stays in step with the
text both ways: change a field and only that line changes (a missing line is
added where the specification puts it, an emptied one removed); type in the
text and the fields follow. A burst of typing in a field is one undo step.

- **Description, Name, Author:** *From file* fills `Name:` with the file name
  and the folder its type belongs in (`s\`, `48\`, `8\`); *Me* fills the author
  from Settings > New parts.
- **Type:** Unofficial, the type, the Alias and Flexible Section qualifiers, and
  the release (`ORIGINAL` or `UPDATE YYYY-RR`).
- **License, BFC, Category:** chosen from the official lists. Category shows
  what the description already implies.
- **Help, Keywords:** one header line per row.
- **Command line, Preview, History:** history as a table; *Add history line*
  adds today's date and your user name.
- **Tidy** puts the header in the standard order with a blank line between
  groups. Other comments among the header lines keep their order below it.
- A file with no header gets an **Add a header** button: name and type from
  the file's folder, author and license from Settings, `BFC CERTIFY CCW`.

The header's problems are listed under the fields, with their fixes.

### Geometry tools

In the Geometry window (or the Tools menu, with the adjust-last-tool box), on the whole file or only the
selection. Each run is one undo step; original vertices are never rounded,
only new points.

- **Edger:** adds missing edge lines (folds above an adjustable angle, 50° by
  default, so 8-segment curves stay soft), conditional lines on softer folds (down to
  0.1°, as LDPE does; adjustable),
  and edge lines on open boundaries. Faces inside referenced primitives count
  as neighbours, and lines that already exist, including ones that cover several
  face edges at a T-junction, are not repeated.
  - Where **two subfiles meet**, the fold between them gets its line too.
  - A curved primitive's own line on its border only fits a surface that goes on
    straight or on the same curve. Where yours bends away more, the outline would
    be missing from some sides, so a second conditional line is added on top.
  - **Same vertex within** (0.001 LDU; also in Settings, Tools): vertices closer
    than this count as one. Make it smaller to get edge lines along small gaps,
    larger to have them taken as joined.
  - **Also on open edges of subfiles** draws an edge line wherever a subfile is
    not joined to anything: a way to find gaps and T-junctions. Undo it after.
  In a **minifig head** (a file named 3626... or 28621..., or any file whose
  faces lie on the plain head) the conditional lines go only where the plain
  head folds, not on the folds of the print. The option is in the Geometry
  window and the adjust-last-tool box.
- **Flip the edge between triangles** (Alt+W, or the Geometry menu): two triangles
  that share a side are split along their other diagonal instead, such as a badly split
  warped quad. Select both triangles, the edge between them, or only the thin one (it is
  turned with the triangle on its longest side). Again flips it back. Lines on the
  edge go with it, and the conditional lines around get the new corners. It is left alone
  when the new triangles would overlap, or when the two have different colours.
- **Edge lines to conditional lines**, and back (Geometry menu, or **Turn into** in
  the Selection panel), for the selected lines. The control points come from the two
  faces that meet along the line, subfiles' faces included. An edge line stays as it
  is where no two faces meet, where more than two do, or where they are flat (a
  conditional line would never show there); the status bar counts those.
- **Conditional lines of a minifig head:** adds only those a head lacks, and no
  edge lines, whatever the file is called. The head's top must be at the origin,
  as in the library. Each line is as long as its fold, and lines the subfiles
  draw already are not repeated. Where flat faces meet a curved primitive, the
  primitive's own last line covers only its side of the fold, so the
  complementary line is added there. The Edger does the same on a head.
- **Unificator:** merges vertices closer than a tolerance onto the cleanest
  value of each group, and removes lines that collapse. Vertices close to one a
  subfile draws, or (with Selection only) to one of a line that is not selected,
  move onto that one instead, as those cannot move.
- **Mark vertices that almost meet** (under Unificator, or Overlays): orange rings
  where two vertices are no more than a distance you choose (0.01 LDU) apart without
  being the same. Gaps that come only from rounding do not count: in a part written
  with 4 decimals, up to 0.00005 LDU along each axis. Two subfiles count as meeting
  within the Edger's "Same vertex within", as their own rounding cannot be mended here.
- **Rectifier:** joins flat neighbouring triangles of the same colour into
  convex quads with the same winding, and removes the conditional line inside.
- **Slice:** splits faces, edges and conditional lines along an X, Y or Z plane.
- **Intersector:** cuts the selected faces (and optionally the other faces they
  cross) where they pass through each other, and adds edge lines along the cuts.

- **Isecalc:** edge lines where the selected faces pass through each other or
  other faces, without cutting anything. Faces inside subfiles and primitives
  count too: select a face of the file itself, or single faces inside a
  primitive (Face mode); there is no need to select the other one. When selected faces cross each
  other, only those crossings get lines, so select both sides to leave other
  faces out. The lines go in the file, the subfile stays as it is, and edge
  lines that are there already are not added again.
- **Ytruder:** extrudes the selected edge lines into faces along X, Y or Z: by
  a distance, down to a plane, or to their mirror image across a plane.
- **PathTruder:** sweeps a profile (edge lines drawn where the path starts)
  along a path of edge lines, with mitred corners.
- **Lines2Pattern:** fills closed outlines of edge lines with faces; outlines
  inside the biggest one are holes. Flat triangle pairs become quads.
- **Mesh reducer:** removes points inside flat areas of triangles of one
  colour, leaving points on edge lines, quads and borders alone.
- **Split quads** into triangles along the shorter diagonal.
- **T-junctions** (Find, Fix, Fix all): a vertex that lies on another face's
  edge without being one of its corners. Find selects the faces with a vertex
  just off a soft edge (more than 0 and up to 0.01 LDU), where a crack can
  show; Fix splits those faces at the vertex, keeping a quad where it can;
  Fix all also splits at vertices exactly on an edge and along edge lines.
  Vertices of referenced primitives count, but only the file's own faces are
  split. See [docs/overlap-tjunction-decisions.md](overlap-tjunction-decisions.md).

The building tools can add edge and conditional lines to the faces they make,
with the edger's angle, in the same undo step.

### Import from LEGO instructions

**File > Import from LEGO instructions** (Ctrl+Shift+I) finds parts in LEGO's Building Instructions that are not yet in LDraw and turns their base mesh into a new part. It works with [tex2ldraw](https://github.com/fhareide/tex2ldraw-releases), which does the search and the download.

- **Search** parts (number, name, print, colour or a set they are in) or sets (number, name, theme, year or a part in them), as you type. Moulds that LDraw lacks are listed first and marked; the menu above the list shows only those, or only the ones LDraw has.
  - The search runs in Part Studio, over an index tex2ldraw writes: `tex2ldraw-cli index`, about 13 MB, kept in the settings folder. Each search takes a few milliseconds.
  - tex2ldraw writes the index again in the background when it is a day old, or when you press **Update index**.
- **At the right** are the versions of the part (each colour and print), or the parts of the set, as a grid of pictures (the slider sets their size) or a list. Filter them by print, by colour and by what LDraw has, and sort them. How you leave it is remembered.
  - **New mould**: LDraw lacks the shape. **New print**: LDraw has the shape, but no part whose header gives this print's Rebrickable number. **In LDraw**: it has both. Hover for the part's number.
  - When the search's words fit only some versions of a part, only those are shown; **Show all** shows the rest.
  - Pictures come from Rebrickable, and from LEGO through tex2ldraw for the few Rebrickable lacks. They are kept in the settings folder.
- **Pick** an element with a click, several with their ticks or Cmd/Ctrl+click, or all that are shown with **Pick all**, and press **Import**. The window closes, and each part opens in a tab when it comes; if one fails, the window comes back and says why. A double-click imports one at once.
  - Several elements of one mould make one part, as parts are named after their mould.
  - tex2ldraw needs some seconds for a part's mesh. It starts as soon as you pick one part, and a mesh fetched before opens at once. To stop, open the window again and press **Cancel**: the parts being fetched are not opened.
  - **Import plain shape** takes the mould without an element's colours. At the bottom left, a part can be imported by its element or design number, also one the index lacks (`3001;S` for a revision).
- **Right-click** an element to fetch its mesh from LEGO again, copy its number, see the sets it is in or all versions of its mould, show the mould's prints in tex2ldraw, or open it on Rebrickable, BrickLink, Brickset, LEGO's Pick a Brick or the LDraw Parts Tracker. A set has **Instructions**: LEGO's page with the PDFs.
- **An imported part** opens in unsaved tabs, in `parts/` and `parts/s/` of the work folder:
  - LEGO's mesh is welded;
  - each moulded colour becomes a subpart, referenced in its colour, with edge lines on the borders between colours;
  - generated studs stay as faces, each in a block of its own (`0 // Stud`),
    and are listed in the Primitives panel with the finds of a search the
    import starts, with Before lit: compare Before and After, untick what
    should stay, then **Replace**. Nothing is replaced on its own;
  - flat triangle pairs become quads;
  - edge and conditional lines are added by fold angle;
  - every file gets two `!HISTORY` lines dated today: the shape is from the LEGO Instructions App, and you prepared the file. Without a name in Settings, only the first;
  - faces are wound counter-clockwise seen from outside (`BFC CERTIFY CCW`), whichever way the hand-over winds them: Part Studio turns them round when the mesh's signed volume says they face in. Parts imported before this came out inside-out (red in BFC view): select all and **Flip winding** (W) to fix one.
- **Prints stay in tex2ldraw.** Only the plain mould is imported.
- **Settings > Library and import** sets the tex2ldraw command and the work folder.
  - When the command is empty, Part Studio looks for `tex2ldraw-cli` on the PATH, then a `tex2ldraw` checkout with its `.venv` next to Part Studio, then an installed tex2ldraw (Applications on macOS, `%LOCALAPPDATA%\Programs`, or a release left in Downloads), then the copy Part Studio downloaded.
- **No tex2ldraw?** The import window offers **Download tex2ldraw**: the latest release from GitHub (about 150 MB), checked against GitHub's checksum and kept in the settings folder. Part Studio looks for a newer release at most once a day and shows **Update** when there is one; it never downloads without a click.
- **File > Make a print in tex2ldraw** shows the prints of the open part's mould in tex2ldraw, starting it when it isn't running.
- **One window.** Opening a file while Part Studio runs, or **Open in LDraw Part Studio** in tex2ldraw, opens it as a new tab in the window already open. Start with `--new-window` for a second window.
  - It asks for the work folder on the first import if none is set.

### Import OBJ

**File > Import OBJ...**, or dropping an `.obj` file on the window, turns a
mesh made in another program (Blender, a CAD program, a scan) into a new part,
built as Import from LEGO instructions builds tex2ldraw's mesh: welded, a
subpart per colour, flat triangle pairs joined into quads, edge and
conditional lines by fold angle, faces wound counter-clockwise.

A small window asks first:

- **Part name:** the file name of the part, at first the OBJ's name.
- **One unit is:** LDU, millimetres, centimetres, metres or inches, or a scale
  typed in LDU (1 LDU = 0.4 mm).
- **Up is:** -Y (LDraw), +Y (most programs) or +Z (CAD programs, and Blender
  without its axis conversion). Turning the mesh never mirrors it.
- **Centre on the origin, bottom on Y = 0.**

It shows the size the part will have, in LDU and studs, so wrong units show
before importing. An OBJ from tex2ldraw (with `usemtl ldraw_<code>`
materials) starts as LDU and LDraw axes, as it is; any other starts as
millimetres, +Y up, centred on the origin. The part opens unsaved in `parts/`
of the import work folder, which is asked for once if not set.

### Build and Review

Two modes, switched in the middle of the menu bar (Ctrl+Alt+1 and Ctrl+Alt+2), each with a panel layout of its own. **Build** is for making and editing parts. **Review** is for reviewing parts on the LDraw.org Parts Tracker.

- **The Review panel** lists the tracker's Review Summaries, opening on **Focus Parts**, the parts the admins ask reviewers to look at. Each part shows its picture, number, description and status: needs votes, awaiting admin review, certified, errors found, or official, with its vote code and whether a subfile holds it back ("not releasable"). The box filters by number, name, status or section.
- **Review mode is for looking.** Nothing changes the file there: the text is read-only, the Header panel and vertex coordinates are greyed, and every editing command is off (Draw, Add, the gizmos, move, the Geometry, Merge and Tools menus, cut, paste, delete, undo, the Problems panel's fixes). Agents can't edit either. Selecting, measuring, hiding, finding, copying and every view setting still work. Switch to Build to edit.
- **Click a part** to fetch its current file from the tracker, with the unofficial subfiles and primitives it uses, into the settings folder's `review` folder. It opens in a tab with the checks shown. Official subfiles come from your library.
- **Open on tracker** opens the part's tracker page to vote, with your tracker login in the browser. **Fetch again** reads it again.
- The tracker has no endpoint for its summaries yet, so Part Studio reads the summary page. When the tracker answers at `/api/summaries`, Part Studio uses that instead.

### Subfile tools

- **Inline:** replaces the selected type 1 lines with what their files draw,
  placed, coloured (16 becomes the line's colour) and with windings turned
  where the placement mirrors or `BFC INVERTNEXT` asks for it.
- **Move to new subfile:** moves the selection into a new subpart
  (`s\<part>s01.dat`, with a header) and puts one reference in its place.
- **Split into mirrored subpart** (SymSplitter): for a part that is symmetric
  across a plane, lines whose mirror image is also in the file move to a new
  subpart, and both halves become two references to it, one mirrored. Studs
  stay in the part, because a mirrored stud mirrors its logo. By default the
  plane goes through the middle of the part along the chosen axis (untick
  "middle" to give a value), and faces and lines crossing it are cut there
  first, so the two halves meet at the plane instead of overlapping.
  **Near misses up to** (0.05 LDU) pairs what exact matching leaves: lines
  whose corners, mirrored, are each that close to a line on the other side,
  and a quad on one side drawn as two triangles on the other. The copy
  becomes the exact mirror image; the status line says how many and how far
  off.

New subparts open in a tab drawn inside the part, unsaved until you save
them; you stay in the file you were editing.

- **Measuring:** the Selection panel shows, and a click on a number copies:
  - two vertices: their distance, and how far along X, Y and Z;
  - three vertices: the angle at the second one picked, also flattened onto
    the XY, XZ and YZ planes;
  - an edge line: its length, and along each axis;
  - two edge lines: the angle between them, from the corner they share, also
    flattened. Without a shared corner it is the smaller angle;
  - a conditional line: also the dihedral angle between the faces its control
    points are on (180° is flat).

  Lines and vertices inside subfiles count too. **Measure** (I) puts the same
  in the status bar.
- **Primgen** (Primitives panel): writes a primitive file for any fraction of
  edge, disc, negative disc, chord, cylinder, ring or cone, at 8, 16 or 48
  segments, with the official layout: the unit circle rounded to 4 decimals and
  then scaled, conditional lines with tangent controls at open ends, chords as
  quad strips, and a header with your name and license. Compared with the
  library's own files, 238 of 356 come out the same shape for shape; the rest
  differ only in where conditional lines put their control points, which the
  library itself does two ways.

Measured on official parts with their edges removed, the edger put back 94% of
the authors' conditional lines. It matched 61% of their edge lines exactly; most
of the rest differ only in where a line is split, or in which angle the author
called hard. On 300 random parts the rectifier made 260 quads and added no new
check warnings.

## Usage

```
cargo build --release
target/release/ldps check part.dat                  # problems (warnings and errors)
target/release/ldps check parts/ --min info --json  # a whole folder, as JSON
target/release/ldps fix part.dat --write            # apply all automatic fixes
target/release/ldps fix part.dat --code bowtie      # only some fixes (prints result)
target/release/ldps fix parts/ --header --write     # fix the header of every file in a folder
target/release/ldps round part.dat --coords 3 --matrix 4 --write
target/release/ldps tool edger part.dat --write      # add missing edge/conditional lines
target/release/ldps tool head-lines 3626bp99.dat --write   # only the conditional lines a minifig head lacks
target/release/ldps tool unify part.dat --tolerance 0.01
target/release/ldps tool rectify part.dat --write
target/release/ldps tool slice part.dat --plane x=10
target/release/ldps scan                            # whole-library report
```

The library, a folder or `complete.zip`, is found from `--library`, `$LDRAWDIR`,
or common locations such as `Documents/LDraw`; `--extra-library` adds another
after it (as often as you like). It is used for missing-file and colour checks.

The app can also draw a file's 3D view to a PNG without opening a window, with
its own renderer and your settings (colours, line width, library):

```
target/release/ldps-app render part.dat                       # part.png, iso view
target/release/ldps-app render part.dat --view front --pitch 15 --zoom 2 --bfc --out front.png
target/release/ldps-app render part.dat --help                # every option
```

Picture tests (`cargo test -p ldps-app render`) draw small parts the same way and
check their pixels: no back faces showing on a closed part, edges whole where a
stud meets a face seen at a glancing angle, hidden edges staying hidden. They
pass with a note on a machine without a GPU.

## Updates

At start, at most once a day, Part Studio asks GitHub if there is a newer
version (Settings > General > Check for updates turns this off; **Help > Check
for updates** asks at once). When there is one, a dialog shows what is new:

- **Update now** downloads it, checks it against GitHub's checksum and puts it
  in place of this version. **Restart now** then starts it with your files open.
- **Later** closes the dialog; the button next to the version, at the right of
  the menu bar, opens it again.
- **Skip this version** stops the notice until the next version.

On macOS the app has to be in Applications (or another folder you can write
to), not on the disk image. Where it can't update itself the dialog says why.

## AI agents (MCP)

An AI agent such as Claude Code can work in the open window, as Kinebrick
Studio allows: look at it (pictures of the window, the 3D view or the text),
read its state (the file, tabs, what is unfolded, the selection, problems,
history), click, drag, scroll and type as a person does, select, change
modes, and edit lines. `ldps-app --mcp` is the MCP server (over stdio) that
the agent starts; it reaches the window over a local connection with a key of
its own, only while Settings > AI agents > "Let AI agents reach this window" is
on (or the app was started with `--allow-agents`). The status bar says
"Agent connected" while one is. Add it to Claude Code once:

```
claude mcp add ldraw-part-studio --scope user -- "<path to>/ldps-app.exe" --mcp
```

(Settings > AI agents shows the command with this copy's path, and a Copy
button.) The agent asks before opening or saving a file, every time; it can
undo only its own steps. Its guides are in `crates/ldps-app/agents/`.

The same server runs the end-to-end tests: `python tests/e2e/run.py` (after
`cargo build -p ldps-app`) opens a window on a scratch copy of
`tests/e2e/parts`, plays each scenario in `tests/e2e/scenarios` through the
MCP server, and checks the window's state after each step.

## Checks

The checks follow the rules the LDraw.org Parts Tracker applies to every
submitted part ("Parts Tracker Submit Validation Checks", from
`https://library.ldraw.org/api/documents`). A part that passes here should
pass there. Files with an official header (`Name:` or `!LDRAW_ORG`) get all
of them; other files get the geometry checks only. The checks the tracker
does not run (subfiles, references, old forms) follow LDPE's severities. See
[docs/parts-tracker-decisions.md](parts-tracker-decisions.md).

| Code | Severity | Fix |
| --- | --- | --- |
| `syntax` | error | |
| `unknown-colour`, `edge-colour-on-face` | error | colour 16 for faces and subfiles |
| `identical-vertices` | error | delete, or quad to triangle (always has a fix) |
| `collinear` | error | delete, or quad to triangle |
| `bowtie` | error | reorder vertices |
| `concave` | error | split into two triangles |
| `not-coplanar` | warning > 1°, error > 3° | split into two triangles |
| `duplicate` | error (types 2 to 5 ignore colour; conditional lines match on end points) | delete |
| `overlap` | error: coplanar triangles and quads on top of one another, as the Parts Tracker finds them (planes within 0.001 LDU, overlaps under 0.01 LDU deep ignored; exact copies are `duplicate`) | |
| `t-junction` | warning, when "Warn about T-junctions" is on in Settings (off by default) | split the face |
| `singular-matrix`, `missing-file`, `self-reference` | error | |
| `cond-controls-identical` | error | |
| `bfc-syntax`, `bfc-invertnext`, `bfc-certify-late` | error | |
| `bfc-uncertified` | error | insert `0 BFC CERTIFY CCW` |
| `bfc-cw` | error with a header, else info | |
| `bfc-mlcad` | warning: MLCad's `0 BFC CERTIFY CLIP`, `NOCLIP`, `INVERTNEXT` | drop `CERTIFY` |
| `reference-slash` | error: `/` in a reference | `\` |
| `reference-case`, `reference-space` | warning, library files only | lower case |
| `moved-to` | error: the subfile is `~Moved to` another | use the new part |
| `recursive-reference` | error: a subfile leads back to this file | |
| `empty-subfile` | warning: the subfile draws nothing | |
| `flat-scaled` | warning: a subfile flat away from 0, scaled there unlike its other axes | scale 1, kept in place |
| `flat-invertnext` | error: `BFC INVERTNEXT` on a flat subfile, also one that is empty on purpose (`1-16chrd.dat`) | -1 scale on the flat axis |
| `invisible-condline` | error: control points on opposite sides in one plane | delete |
| `bfc-certify-repeated` | warning | |
| `precision` | error past 5 decimals with a header, else info; in Build, one warning for the whole file | round |
| `mixed-line-endings` | info | |
| `body-meta` | error: after the header only `0 //`, `BFC` and `!TEXMAP` | `0 /` to `0 //` |
| `line-colour` | error: type 2 and 5 lines in colour 24 | colour 24 |
| `number-format` | error: leading or trailing zeros (`01`, `2.50`) | rewrite the numbers |
| `sticker-colour` | warning: sticker shortcuts use colour 16 | |
| `header-title`, `header-name`, `header-author` | error | insert the missing `Name:` or `Author:` (from Settings) |
| `header-license` | error if not accepted, warning for CC BY 2.0 | insert a missing CC BY 4.0 line |
| `header-duplicate` | info: a header line that may appear once appears again | delete an exact repeat |
| `header-name-mismatch` | error | Name: from file name |
| `header-type`, `header-history` | error (info for `Physical_Colour`) | insert a missing `!LDRAW_ORG` |
| `header-order` | warning (info for optional lines) | tidy the header |
| `header-name-folder` | error | folder from the type |
| `header-type-folder` | warning | type from the file's place |
| `header-description` | error/warning/info | `~` for subparts, `=` for aliases, pad sizes (`Brick  2 x  4`), tabs |
| `header-category` | error | |
| `header-pattern` | error: pattern parts end in `Pattern` and have a `Set`, `CMF` or `Build-A-Minifigure` keyword | |
| `header-keywords` | info | remove repeats, rewrap at 80 characters |
| `header-preview` | warning | remove the default `!PREVIEW` |
| `header-obsolete` | warning | `0 LDRAW_ORG` to `0 !LDRAW_ORG` |
| `header-help`, `header-needs-work` | info | |
| `encoding` | warning | |

## Results on the official library

37,000 files and 8 million lines are parsed and checked in about 3 seconds.
All files read back byte for byte, with no colour or missing-file issues
reported. It finds a small number of real problems in official files
(duplicate edges, a repeated `BFC CERTIFY` after geometry, thin concave quads).
Older official files break some of the Parts Tracker's newer rules: about
2,100 files have numbers with more than 5 decimals, 500 pattern parts lack the
pattern description or set keyword, 325 obsolete parts lack the Obsolete
category, 83 are CW, and 37 have edge lines in other colours than 24. These
are reported as errors, because the Parts Tracker would reject them if they
were submitted again. 586 official files have overlapping coplanar faces
(2,239 faces, none in primitives), mostly two-colour pattern patches laid on
top of each other; 1,461 files have T-junctions a little off a soft edge.
The checks from LDPE find 6,237 invisible conditional lines, 1,616
references to `~Moved to` parts (mostly moved files pointing at a part that
moved again) and 201 flat subfiles with `BFC INVERTNEXT`.

## Open calibration questions

These defaults were chosen without the Parts Tracker's exact values, and
should be matched to the official checker:

- Coplanarity: 1° warning and 3° error give about 17,000 warnings and 124
  errors in official parts.
- Collinearity: a triangle angle below 0.025° flags 124 slivers in 28 official
  parts.
- Precision: more than 4 decimals for coordinates and 5 for matrices are only reported as
  info.
