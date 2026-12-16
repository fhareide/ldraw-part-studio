# Build and Review modes: decisions

Asked for on 2026-12-16: two modes, like Kinebrick Studio's Build | Simulate, with Review
listing the Parts Tracker's focus parts that need review.

## What the tracker offers (researched 2026-12-16)

The tracker is open source: [ldraw-org/ldraworg-library](https://github.com/ldraw-org/ldraworg-library)
(Laravel). Read at commit 0473c9c and checked live.

- **"Focus Parts" is Review Summary 1.** Admins keep Review Summaries at `/admin/summaries`:
  a title and a plain-text list, one file a line (`parts/6801.dat`), `/ Heading` lines
  starting sections. Focus Parts has sections such as "Recent Parts by TLG", "Subfile
  holding others", "From the bottom of the PT" and "Hold oldtimers in need of a fix". The
  others today: Train Parts (9V), Train Parts (PF/RC Switches), Axle Bevel, Old Parts in
  need of a Redesign, Modulex, Stickerbacks, Slope curvature.
- **No endpoint gives a summary.** It is only the page `/tracker/summary/{id}`: a card per
  part with its tracker link (`/parts/{id}`), file name, description and a status icon
  whose title is the status and vote code, e.g. `Needs 2 More Votes (N)`, `Certified (ACCN)`,
  `Errors Found (HN)`, and `Not releaseable` when a subfile holds it back. The summaries
  are the `/tracker/summary/{id}` links in the Tracker menu on every page.
- The JSON endpoints there are (`/api/parts/latest`, `/tracker/weekly-parts`,
  `/api/updates/latest`) carry no status or votes. Status and votes are nowhere but the pages.
- Files: `/library/unofficial/{parts|parts/s|p|p/48|p/8}/{name}.dat` and the same under
  `/library/official/`. No login needed. `api` and `file` routes allow 60 requests a minute.

## Decisions

| Question | Decision |
| --- | --- |
| Where the list comes from | Read the summary page now, and propose a JSON endpoint to the tracker (`/api/summaries`, `/api/summaries/{id}`); Part Studio uses it once it exists. |
| Which lists | Every Review Summary, in a picker that opens on Focus Parts, with its sections as headings. |
| Clicking a part | Fetch the tracker's current file and the unofficial subfiles it uses into Part Studio's review folder and open it in a tab, with the checks shown, and an "Open on tracker" button to vote there (voting needs the user's tracker login in the browser). |
| The modes' names | **Build \| Review** (the user left it to me): it matches Kinebrick's Build \| Simulate, and Build covers making and editing parts. |

## What was built (2026-12-16)

- **The switch**: Build | Review in the middle of the menu bar, the chosen one filled,
  both one width (`shell.rs` `workspace_switch`), plus Build mode and Review mode in the
  Window menu (Ctrl+Alt+1, Ctrl+Alt+2). The mode is remembered (`workspace` in settings).
- **Two layouts** (`dock.rs` `Workspace`): Build keeps `layout.json`; Review has
  `layout-review.json` with Review and Text on the left, the 3D view over Problems and
  History, and Header, Selection and Parts library on the right.
- **The Review panel** (`app/review.rs`): the summary picker (Focus Parts first), a
  filter, the parts by section with picture, number, description and status in colour.
  Clicking one fetches it and its unofficial files into `<settings>/review/<name>/`, laid
  out as Part Studio looks for subfiles next to a file, and opens it with Problems shown.
  The part opened has a box with its status, **Open on tracker** and **Fetch again**.
- **The tracker endpoint**, drafted, not sent: `GET /api/summaries` (id, header, page and
  API links, in menu order) and `GET /api/summaries/{id}` (header and sections, each part
  with what `/api/parts/latest` gives plus id, official, status, status_label, vote_code,
  ready_for_admin and file_url), with a Pest test. Part Studio reads it when it answers
  and the page until then. Its PHP passes `php -l`; the tests were not run (the tracker
  needs PHP 8.5 and its test database).

- **Review is read-only** (the user asked that no editing tool be active there).
  `App::reviewing()` reads the mode from settings, because the dock is taken out while
  its panes draw. Commands that edit (`Action::edits()`) are off; `commit`, `commit_doc`,
  `apply_doc_change`, `fix_similar`, history steps, row colours, inline edits and agent
  edits refuse. The text editor is read-only, the Header panel and vertex fields are
  greyed, the Transform box is hidden, the 3D toolbar's Draw, Add and gizmo buttons and
  the text toolbar's editing buttons are greyed, and the Problems panel offers no fixes.
  A move, a gizmo, Draw or Add in hand is put down on entering Review.

**Tested**: the summary page parsed (unit tests and live), Focus Parts shown in the app
with pictures, 6801 fetched with its four subfiles and two unofficial primitives and
opened with no problems, switching back to Build and its layout.
