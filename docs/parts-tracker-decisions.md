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
- **Licenses**: CC BY 4.0, CC BY 2.0 and CC BY 4.0, and CC0 1.0 are accepted;
  CC BY 2.0 gets a warning; CCAL and "Not redistributable" are errors.
- **No fix for `body-meta`**: turning a misplaced meta line into a comment
  could hide what it was meant to do, so the author decides.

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
