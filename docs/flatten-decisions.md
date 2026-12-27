# Flatten and Make round: decisions

For issue 26. Asked 27 December 2026. The geometry is in
`crates/ldps-core/src/flatten.rs`; the commands are in the Geometry menu and
use the "adjust last tool" box (`crates/ldps-app/src/app/geo.rs`).

## Asked

| Question | Decision |
| --- | --- |
| What is covered? | Flat faces and cylinders (and the plain minifig head, see below). Not cones, tilted cylinders, flags or capes. |
| One command or two? | Two, so each can be found by its name. |
| What is selected? | Faces or vertices. |
| Points shared with faces that are not selected | They stay. A check box lets them move. |
| Points on a subfile or primitive | They always stay; the box counts them. |
| Edge and conditional lines | They always follow, control points too. |
| Preview? | No: it runs at once and the box changes it, as one undo step. |
| Which plane? | The one of the points that stay when they are flat among themselves, else the closest to all points. The box can set it square to an axis or type its angles. |
| Which way do points move? | Flatten: the shortest way, or along X, Y or Z. Make round: towards or away from the axis. |
| Round or flat sides? | Flat sides, as LDraw's primitives have. |
| How is the cylinder found? | Worked out, tidied to a neat number when that fits as well, and editable. Its axis is X, Y or Z. |
| Points far off the shape | They stay when farther off than "Move at most", 1 LDU to begin with. |
| Faces across a corner between two sides | Left alone and counted. |

## Decided while building

- **Vertices picked one by one** have no border: every face around one is not
  selected, so it could never move. They all move, and the points around them
  take the border's place in setting the plane or cylinder.
- **On a subfile** is within 0.001 LDU of a corner or side of a triangle it draws.
- **Most decide.** When more than half of the points that stay are within 0.01
  LDU of one plane or cylinder, that is the one. For Flatten the same goes for all
  picked points when those that stay give none: a dent in a face that is flat
  already moves nothing but the dent.
- **Fitting the cylinder.** A point's distance is measured to the flat side in
  front of it, not to a circle. Points far off count little, so bumps and a lid do
  not pull it. The axis is the one the faces face least; Y wins a tie.
- **The minifig head** is a shape of its own, added after the first try: with a
  cylinder, points just above the rounded bottom were pulled out to the straight
  wall. The plain head is always in the same place and as big, so there is nothing to
  set. It is chosen by itself when the file is a head by name or shape, or when the
  points fit it better than a cylinder. 20 of 22 official printed heads tried were known
  by their points alone (the other two draw only the straight part), and 19 of them are
  within 0.02 LDU of it.
- **On a head** points move straight towards the axis, so a print keeps its height,
  but the shortest way where the head is so flat that this is more than 1.5 times as far.
- **The radius** is the one many points have exactly, if any: bumps scatter, points
  nobody moved do not. Else the best fit.
- **There already.** A point within 0.0015 LDU of its place (what three decimals
  can tell) is not moved,
  so running a tool twice changes nothing the second time.
- **Remembered:** "Move at most" and the number of sides. The rest starts fresh each time.
