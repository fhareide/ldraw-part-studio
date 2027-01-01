# <img src="crates/ldps-app/assets/logo/ldraw-part-studio.svg" width="56" alt=""> LDraw Part Studio

A modern editor for [LDraw](https://www.ldraw.org) parts. It shows the text and
the 3D model side by side and keeps them in sync, lets you model in 3D the way
Blender does, and runs the Parts Tracker's checks as you type.

Free and open source (MIT), for Windows, macOS and Linux.

![LDraw Part Studio with a minifig head open: the text on the left, the 3D view in the middle with the face pattern selected, and the Selection panel on the right](docs/images/screenshot.png)

## The goal

Making an LDraw part today means moving between several programs: a part
editor, a header editor, a primitive generator, helper tools for edges and
patterns, and finally the Parts Tracker, which tells you what is wrong only
after you submit.

LDraw Part Studio aims to do all of that in one fast program. The aim is that
a part which passes here also passes on the Parts Tracker.

## What it does

- **Text and 3D together.** Select a line and see it in 3D; click in 3D and
  the line is selected. The text is the source of truth: lines you didn't
  touch are never rewritten.
- **Modelling as in Blender.** Move, rotate and scale (G, R, S), extrude,
  bevel, draw faces, select loops and rings, snap to vertices, edges and faces,
  and use a 3D cursor.
- **Checks as you type.** The Parts Tracker's rules, header rules and geometry
  problems, most with a one-click fix.
- **The usual part tools built in.** Edger, Unificator, Rectifier, Intersector,
  Isecalc, Ytruder, PathTruder, SymSplitter, Lines2Pattern, a mesh reducer and
  a header editor.
- **Primitives.** Generate primitive files, and find circles and cylinders
  drawn by hand to replace them with primitives.
- **Subfiles in context.** Edit a subfile in place, or open it with the part
  around it.
- **Import from LEGO building instructions**, together with
  [tex2ldraw](https://github.com/fhareide/tex2ldraw-releases).
- **A command line checker.** `ldps` checks and fixes a single file or a whole
  folder.

## Status

Early beta, at 0.13.0, so expect missing features and rough edges.
- What it still lacks compared with LDPE: [docs/ldpe-audit.md](docs/ldpe-audit.md).
- What is planned: [ROADMAP.md](ROADMAP.md).

## Get it

Download the latest build from
[Releases](https://github.com/fhareide/ldraw-part-studio/releases):

- **Windows:** a zip.
- **macOS:** a dmg for Intel and Apple Silicon. The first time, right-click
  the app and choose Open, because it is not notarized.
- **Linux:** a tar.gz.

The app tells you when a newer version is out and updates itself when you click
**Update now**. On macOS, move it to Applications first. (0.5.0 and older can't:
download the next version by hand.)

The releases after 0.6.0 are attested: `gh attestation verify <file> --repo
fhareide/ldraw-part-studio` (GitHub's command line tool) shows that a download
was built here, from this source. The Windows programs are not signed yet, so
Windows or a virus scanner may warn about them; if yours does, please open an
issue with the name it gives.

You also need the [LDraw parts library](https://library.ldraw.org/updates?latest).
The app looks for it in `Documents/LDraw` or `$LDRAWDIR`, as a folder or as the
`complete.zip` you downloaded; you can set another place, and more libraries, in
Settings.

To build it yourself, install Rust, then run:

```
cargo run --release -p ldps-app -- path/to/part.dat
```

## Learn more

- [User guide](docs/guide.md): every tool, the keys, the command line and the
  checks.
- [docs/](docs): the design decisions behind each feature.

## Credits

LDraw Part Studio is inspired by
[LDPartEditor (LDPE)](https://github.com/nilsschmidt1337/ldparteditor) by Nils
Schmidt. LDPE showed what a complete part editor needs, and much of this
project is measured against it. Thanks also to LDraw.org for the file format
specification and the Parts Tracker documents.

## License and trademarks

MIT; see [LICENSE](LICENSE). The Settings window's fonts have licenses of their
own: [Inter](crates/ldps-app/assets/fonts/Inter-LICENSE.txt) (OFL) and
[Phosphor](crates/ldps-app/assets/fonts/Phosphor-LICENSE.txt) (MIT).

LDraw is a trademark of the Estate of James Jessiman. LEGO® is a trademark of
the LEGO Group, which does not sponsor, authorize or endorse this software.
