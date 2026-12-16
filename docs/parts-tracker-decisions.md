# Parts Tracker rules: decisions

Source: `https://library.ldraw.org/api/documents`, the LDraw.org documents as
JSON (no sign-in). The rules come from "Parts Tracker Submit Validation Checks
and Automatic Corrections" (Quick Reference Guides, updated 15 December 2026)
and the draft "Official Parts Library Standards" (header meta commands,
patterned parts). Fetch a document with its `api_url`; `content` is Markdown.

## Decisions

- **Severity matches the Parts Tracker.** What the tracker rejects is an
  error, what it warns about is a warning, so a part that passes here passes
  there.
- **Tracker-only rules apply to files with an official header** (`Name:` or
  `!LDRAW_ORG`, and not an MPD): body comments, edge-line colour, number
  format, 5 decimals, BFC CERTIFY CCW, pattern rules. Models and plain files
  are not submitted, so they get the geometry checks only.
- **Geometry rules changed for every file**: duplicates ignore colour for
  types 2 to 5, conditional lines are duplicates when their end points match,
  a control point on an end point or on the line through them is an error,
  and colour 24 on a subfile is an error.
- **Older official files show errors.** They were released before some rules
  existed. The errors are kept: resubmitting such a file would be rejected.
- **The category is the `!CATEGORY` line, or the description's first word**
  after `~`, `=`, `|` or `_`. Every official part passes this, so a missing
  `!CATEGORY` line is not reported (the draft standard requires one; the
  tracker's list does not).
- **Numbers**: `.25` (no zero before the point) is how the library writes
  numbers and is allowed; `0.25` is allowed too. `01` and `2.50` are not.
- **Pattern names** end in `pNNNN` or `pXX(X)` before `.dat`, trying each
  length (`98138p1p.dat`). Flexible sections end in `kNN`, optionally followed
  by a pattern suffix (`t1094k01p01.dat`).
- **Condline control points** use the triangle check's 0.025° angle, measured
  at the end point, so a control point far away is not flagged by distance.
- **Licences**: CC BY 4.0, CC BY 2.0 and CC BY 4.0, and CC0 1.0 are accepted;
  CC BY 2.0 gets a warning; CCAL and "Not redistributable" are errors.
- **No fix for `body-meta`**: turning a misplaced meta line into a comment
  could hide what it was meant to do, so the author decides.

## The checks from the LDPE audit (16 December 2026)

The Parts Tracker's list says nothing about these, so they follow LDPE's
severities (the user's choice), read from LDPE's behaviour and messages.

| Code | Severity | Rule | Fix |
|---|---|---|---|
| `reference-slash` | Error | a reference with `/` | `\` instead |
| `reference-case` | Warning | upper case in a reference, library files only | lower case |
| `reference-space` | Warning | a space in a reference, library files only | none |
| `moved-to` | Error | the referenced file starts `0 ~Moved to` | its own reference, placed where the old one was |
| `recursive-reference` | Error | a subfile leads back to this file through other files | none |
| `empty-subfile` | Warning | the subfile and its subfiles draw nothing (or one point) | none |
| `flat-scaled` | Warning | the subfile is flat away from 0 on an axis that is scaled unlike the others | scale 1, moved to stay in place |
| `flat-invertnext` | Error | `BFC INVERTNEXT` on a flat subfile | delete it and use a -1 scale on the flat axis (moved back when not flat at 0) |
| `invisible-condline` | Error | the control points lie on opposite sides of the line, more than 179.9° apart seen along it | delete the line |
| `bfc-mlcad` | Warning | `0 BFC CERTIFY CLIP`, `CERTIFY CLIP CCW/CW`, `CERTIFY NOCLIP`, `CERTIFY INVERTNEXT` | drop `CERTIFY` |
| `header-duplicate` | Info | `Name:`, `Author:`, `!LDRAW_ORG`, `!LICENSE`, `!CATEGORY`, `!CMDLINE` or `!PREVIEW` again | delete it when it repeats the same value |

- **Upper case and spaces only matter in library files.** Models and MPD
  files name their own submodels freely (`My Car.ldr`).
- **Flat-scaled only where the scale matters.** LDPE warns about every
  scaled flat axis: 17,814 warnings in the official library, nearly all on
  discs, rings and edges that reuse the matrix of the cylinder they cap
  (`1.15 0 0 0 0 -1.5 0 20 0 2-4disc.dat`). Those lie flat at 0, where any
  scale draws the same, so they pass. The check warns when the subfile lies
  flat away from 0 (the scale moves it) and the flat axis is scaled unlike
  the other axes (an even scale sizes the whole subfile). Skipping only even
  scales still left 14,902.
- **Fixes on a flat axis keep the subfile in place**: the position moves by
  what the new scale or mirror would shift it.
- **`empty.dat` is a placeholder.** The chord primitives (`1-16chrd.dat`)
  refer to it and draw nothing on purpose, so a subfile that leads to it is
  not empty.
- **Invisible conditional lines keep LDPE's 179.9°.** That gives about 6,000
  errors in official parts, many on finely curved surfaces; such a line shows
  only from within 0.1° of edge-on.
- **Insert fixes** put the missing line where the header order puts it:
  `Name:` from the file name with the type's folder, `Author:` from Settings
  (no fix when it is empty), `!LDRAW_ORG Unofficial_<type from the folder>`,
  `!LICENSE` CC BY 4.0, and `0 BFC CERTIFY CCW` in place of `NOCERTIFY` or in
  order (the winding then needs a look). The title has no insert fix.
- **`0 /` comments** stay a `body-meta` error (the tracker rejects them) and
  get a fix to `0 //`.
- **Subfiles are read through a shared cache** keyed by path and
  modification time, so checking again after an edit reads nothing new.
- `library_sweep` (an ignored test in `check.rs`) runs these checks over the
  official library and prints what they find.

## Not checked

- Overlapping coplanar triangles and quads (the tracker rejects them). It
  needs a search across all faces of a part; a separate piece of work.
- Deprecated categories: the documents do not say which ones are deprecated.
- `!HISTORY` authors being registered, and `u` numbers assigned to another
  author: these need the tracker's user list.
- Description control characters cover control characters and U+2028/U+2029,
  not unassigned code points.
- The tracker's automatic corrections (whitespace, blank lines, header order,
  the `Unofficial_` prefix) are not reported as problems, apart from the
  existing tab and header-order notes.
