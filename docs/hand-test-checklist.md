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
8. Comma cycles (or the menu in the view's bar picks) Global / Local / Normal.
9. Ctrl+Z undoes each move in one step.

## Gizmo
10. The Move tool (left of the view): arrows on the selection. Drag an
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
34. Top-row 1, 2, 3 still pick the select modes. Turn on Settings > Mouse and
    picking > Emulate numpad: now they change the view instead.
35. Numpad 8 and 2 tilt, 4 and 6 turn, 15° a press; the view goes back to
    perspective. Numpad 5 toggles. Numpad + and - zoom. Numpad . frames the
    selection; Home frames everything.
36. Middle-drag orbits; hold Alt during the drag: it jumps to the nearest
    axis view, orthographic, and follows as you keep dragging. Let go of Alt:
    free orbiting again, in perspective.
37. Shift+middle pans, Ctrl+middle zooms. An old settings file with
    right-drag orbiting now starts with the Blender mouse.

## Selection panel and select tools
38. Pick a vertex, faces, then a subfile: the Selection panel names each, and
    its X, Y and Z move them. T: the panel and the tabs beside it go, and the
    view gets their room; T again: back in the same place.
38b. Face mode (3), click a face of a primitive: only that face lights up.
    Shift+click more, Ctrl+C, Ctrl+V: copies in the same place. The same with
    edge lines (4), and Tools > Isecalc on a few faces.
38c. Select a coloured face and press C: a face you add next has that colour.
    Colours panel, In this part: only the file's colours; with faces selected
    a click recolours them, and the row follows.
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
62. Look at a stud on a brick from low down (the brick top at a glancing
    angle): the edge round the stud's foot is a whole line, not dashes.
    `ldps-app render part.dat --view front --pitch 10` writes part.png and
    opens no window. Import a mould from LEGO instructions and turn on BFC
    view: the outside is green, not red.
63. A part with a subfile of its own used twice: click the arrow beside the
    first type 1 line. The subfile's lines appear below it in a blue block
    with their own numbers; the other line says "same file as unfolded at
    line N". Change a number in the block: both copies change in 3D, the part's
    lines stay as they were. Put the cursor on a block line: it lights up in
    both copies. Ctrl+Z undoes it; Ctrl+S saves the subfile too. Backspace at
    the block's first character does nothing (status says why). Unfold a
    primitive: greyed, read-only until "Edit anyway". "In context" opens its
    tab as Alt+Enter does.
64. Open 2019.dat (or another file of thousands of lines): the window shows it
    at once; scroll to the end quickly: lines are coloured as they come in.
65. Copy text from a browser and paste it into the LEGO import search and the
    text editor; copy a line from the editor into Notepad.
66. Click the coloured box of a line's colour number: the picker opens under
    it. Type "red", press Enter: the line is colour 4, one undo step. Inside
    an unfolded subfile the change goes to the subfile.
67. Import a part with studs from LEGO instructions: the studs are still
    faces; Primitives lists them (and other finds) with Before lit. After
    shows stud.dat in their place; untick one and it goes back to faces in
    After. The text is unchanged until Replace.
68. Symmetry split of 2019.dat (X, middle): the status says some pairs were up
    to about 0.03 LDU off; no faces are left behind at the ear discs. Set
    near misses to 0 and they stay, as before.
69. Ctrl+W with unsaved changes: the dialog has room round its text, Save is
    filled and on the right, Enter saves, Escape cancels.
70. Make a change, end the app from Task Manager, start it again: no window
    pops up; opening the file shows a bar over the text with Restore and
    Discard. Symmetry split, then end it the same way before Save all: the
    bar over the part restores the subpart as a tab of it, still unsaved.
71. After a symmetry split (before saving), Problems shows no "missing-file"
    error for the new subpart, only an info note that it is not saved yet.
72. Select everything: the Selection panel shows counts (vertices, triangles,
    quads, ...), not line numbers.
73. Panel tabs: only the open one and the one under the mouse show a cross;
    tabs do not move as the mouse passes. Over the text: one file shows its
    tab and a +; + opens a new part; with two files the cross is inside the
    open tab.
74. Select Everything, drag a small box over the middle of a fan of
    triangles (2019.dat, inside the helmet): the faces it touches are
    selected, as in Faces mode.
75. Select a few faces, H: they vanish and their lines turn grey in the
    text; Select all skips them; the title shows no unsaved change. Shift+H
    with one face selected leaves only it; Alt+H brings everything back.
76. Select lines in the text, Ctrl+/: they get `0 // ` and leave the 3D
    view; Ctrl+/ again brings them back; Ctrl+Z undoes each in one step.
77. Ctrl+F, type a word: the first match is outlined; Enter goes on,
    Shift+Enter goes back; Ctrl+H, Replace all, then Ctrl+Z.
78. Text bar: Round (untick Z) with a few vertices selected, Alt+C: only X
    and Y change, on every line sharing them. Sort, Up/Down (Alt+arrows),
    Insert > History line lands after the cursor with today's date.
79. Make three changes; the bar's Undo tip names the last one; History
    lists them with times; a click on the first goes back three steps, a
    click on an italic one goes forward again.
80. Tab on, click a face of the split subpart in 3D: you stay in the part,
    the subfile unfolds in the text at that face's line, lit in 3D.
    Ctrl+click the face: the subfile opens in its own tab. In the text,
    Ctrl+click a type 1 line: it opens in a tab, it does not unfold.
81. Open a file whose gutter shows 2-digit numbers and a subfile with
    thousands of lines: unfolding it does not move the text sideways; the
    scroll bars always keep their room.
82. Select some vertices: orange squares with a dark rim, no numbers; they
    show clearly on a yellow part.
83. Tab off, unfold a subfile, click its face in 3D: its type 1 line is
    selected and the block folds up. Edit a line in an unfolded block: an
    orange dot by the fold arrow, the note says "changed, not saved", its
    tab has a star; fold it: the dot stays; Ctrl+S: all gone.
84. Select a few lines with problems: Problems lists only theirs, "Selected
    (n)" ticked; untick it: all of them; select nothing and then something
    again: ticked again.
85. At 125% or 150% Windows scaling, unfold a big subfile and scroll to its
    end: every line number sits on its own row, none missing at the top.
86. Tab on, Vertex mode: click a face of the split subpart. The text still
    shows 2019.dat with the subfile unfolded; click a corner: it is picked;
    G moves it, every copy follows; the block's line numbers are blue and the
    part's grey. Edge and Face modes pick its edges and faces. Click the
    part's own geometry: back to the part, still unfolded. Ctrl+S saves both.
87. Tab on, Vertex mode, a part with two copies of a subfile not at the
    origin: click a corner of the second copy: it is picked at once (the bar
    above the 3D view appears, the click still lands on that corner). From
    the part, click a subfile's corner: into it, the corner picked.
88. Editing a subfile in place, click one of the part's lines in the text:
    back to the part, that line selected in text and 3D. Arrow keys over the
    part's lines do not switch. Press Tab: back to the part, still unfolded.
89. Unfold a subfile, or edit one in place: no new tab appears. Ctrl+click it:
    its tab appears. Close the part: the hidden subfile tab goes with it.
90. Settings > AI agents: tick "Let AI agents reach this window": the status bar
    says "Agents allowed". Copy the command, run it in a terminal, start Claude
    Code and ask it to look at the window: "Agent connected"; its clicks show
    in the window. Untick: it is shut out.
91. Settings > Library and import: choose LDraw's `complete.zip`: a green line
    says it was found; Save: parts draw as before. Choose the folder it is in:
    the same. Add a folder of your own and `ldrawunf.zip` under Additional
    libraries: their parts are found; a wrong path says why in red.
92. Open each Settings page, in the dark and the light theme and in a narrow
    window: nothing sticks out at the right. Type "colour" in the search.
93. Settings > Library and import > Unofficial parts: Download shows how far it
    is; Cancel stops it. Afterwards the day is shown and a part only on the
    Parts Tracker draws without Save or a restart. Update says it is already
    the newest. Remove: the part is missing again.
94. Select an edge line, then two, then a conditional line: the Selection panel
    shows the length, the angle and the dihedral angle. Click a number: it is
    copied.
95. Drag X in the Selection panel: the part moves with the mouse. Undo takes the
    whole drag back; Esc during a drag does too.
96. Make the side panels narrow: every button of the bars moves to the next row,
    and nothing in the panels runs off the edge.
97. Double-click a number with a minus sign and decimals in the text: all of it
    is selected. The same for a file name.
98. Zoom in on a corner as far as it goes: the camera does not pass through it.
99. Overlays > Vertices that almost meet, on a part with a corner 0.004 LDU from a
    primitive's: an orange ring. Unificator with 0.01: the ring is gone.
100. With one file open, click the cross on its tab: a new, empty part. With
    changes, it asks first. The same with a subfile unfolded in the text.
101. The bar over the 3D view stays one row while you drag the panels wider and
    narrower, and nothing in it moves when you turn on Draw, change the grid
    step or the orientation.
102. Cmd/Ctrl+click a subfile: a bar at the top of the view with its name and
    its copies. Solid, Faded, Hidden: the part around it changes, the bar stays
    where it is. Faded: a click through the part selects in the subfile. The
    arrow goes back to the part. The next subfile opens the same way.
103. The tools at the left: Select hides the gizmo; Draw, then Move, ends
    drawing. A click between two buttons does nothing to the selection.
104. File > Import from LEGO instructions: type "minifig head", pick a mould. The
    pictures come within a second or two, also while scrolling a long list.
105. There, Sets, a set, tick three parts, Import: the window closes, then three new tabs.
    Import one of them again: it opens at once.
106. There, make the window as narrow as it goes, in the light theme too: the
    filters wrap, nothing overlaps. Close and open it: the filters are as left.
107. A part with conditional lines: they look like edge lines. Shift+C, key 5, or
    Add > Conditional line: all show, in purple. Run the Edger: purple until you
    click something else or close its box.
108. On a tilted flat face with a dent, select its faces, Geometry > Flatten: the
    dent goes, the outline stays. In the box, change an angle: the faces turn
    with it. Undo takes all of it back in one step.
109. On a printed minifig head with some bumps, select all faces, Geometry > Make
    round: the box says Worked out: minifig head, and the rounded top and bottom
    keep their shape. Choose Cylinder: axis Y and radius 13 show. Change Sides or
    Radius: the faces follow.
110. In the text, press on a line and drag below the pane, and hold still: the text
    keeps scrolling and selecting, faster farther out. The same upwards.
111. Scroll the text far to the right, then click a face in 3D: its line shows from
    the start. Find a word at the end of a long line: the word shows.
112. Select some faces, Tools > Move selection to new subfile: the new type 1 line is
    selected and nothing else. Save all: the subfile opens well in another editor.
113. Save as under a new name: the Name: line has it, and Ctrl+Z takes it back.
114. In vertex mode, select two neighbouring corners of a quad, M, At first: the quad
    is a triangle, and the status bar says so. Ctrl+Z takes both back. The same
    by dragging one corner onto the other with the gizmo.
115. Open a file, close its tab, quit and start again: the program starts empty.
    Quit with a file open: that file is there at the next start.
116. Type `2 4 0 0 0 40 0 0` in a part: the line is red in 3D, also in wireframe (Z),
    and Problems lists it. With `2 24` it is dark again.
117. Import a part with two moulded colours from LEGO instructions: the part and its
    subparts have two !HISTORY lines with today's date, the second with your name.
118. Select an edge line where two faces meet at an angle, Turn into > Conditional
    lines in the Selection panel: its text line starts with 5 and it stays selected.
    Edge lines there turns it back. A line on the outer border stays an edge line,
    and the status bar says why.
119. Turn a face by 7 degrees: its numbers get up to 10 decimals, and Problems has one
    warning with Round the part. That rounds to 4 decimals and says whether there are
    new problems; Undo brings the decimals back. Review lists each line instead.
    Dragging a vertex by hand gives 4 decimals at most.
120. Over the text, open the rounding button and set Decimals to 2: Round the selection and
    Round all numbers in the file there round to 2, and matrices still to 5. Back to 4
    sets it back; Settings and Round the part never change.
121. The axis balls in the corner of the 3D view: a click turns smoothly to that side with
     the part in the middle, a second click to the opposite side, the house back to the
     slanted view. Dragging them turns the part, also upside down; middle-drag goes on from there.
122. Type `1 16 stud` on an empty line: a list opens under it and the 3D view shows the marked
     file. Tab and Shift+Tab change it in 3D only, Esc closes the list, Enter puts the file in
     at the 3D cursor (or 0,0,0, by the setting) as one undo step. `1 16 3001` marks nothing
     until Tab. Near the bottom of the window the list opens over the line.
