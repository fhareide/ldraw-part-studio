# tex2ldraw bridge decisions

How LDraw Part Studio and tex2ldraw find each other and hand work back and
forth. Asked 2026-12-16, after Import from LEGO instructions failed on a Mac
because Part Studio did not find an installed tex2ldraw.

## Why it failed

Part Studio looks for tex2ldraw as `tex2ldraw-cli` or `tex2ldraw` on the PATH,
or as a developer checkout (`tex2ldraw/.venv`) next to it. The released
tex2ldraw is none of these: on macOS it is `/Applications/tex2ldraw.app`, on
Windows a single `.exe` wherever it was saved, on Linux an unpacked folder.
The released program already answers other programs as `tex2ldraw cli ...`
(`packaging/launcher.py`), so only finding it is missing.

## Decided

| Question | Decision |
| --- | --- |
| When tex2ldraw is missing | Download it on first use: Part Studio offers to fetch the latest tex2ldraw release from GitHub into its own data folder and keeps it updated. Installed copies (such as `/Applications/tex2ldraw.app`) are found and used first. |
| The longer run | Two apps with a tight bridge. Part Studio drives tex2ldraw in the background as an engine, and each can send work to the other with one click. No merge, no rewrite. |
| Hand-overs to make automatic | tex2ldraw → Part Studio (a finished print or pattern part opens in Part Studio); Part Studio → tex2ldraw (start a print on the part open in Part Studio); back again after editing (a part saved in one app reloads in the other). |
| Shared settings | Later: one LDraw library folder, author name and work folder for both. |
| Updating a downloaded tex2ldraw | Ask, then update: when the import is used, Part Studio checks GitHub at most once a day and shows an Update button in the import window when there is a newer release. It never downloads without a click. |
| tex2ldraw finding Part Studio | The same in reverse: installed copies first; otherwise tex2ldraw offers to download the latest Part Studio into its own data folder. |
| Sending to an app that is already open | The part opens as a new tab in the running window, which comes to the front: one running copy per user, with a small link between copies. |

## The work, in two parts

1. **Part Studio** (this repo):
   - find installed tex2ldraw: `/Applications/tex2ldraw.app` and
     `~/Applications` on macOS, Program Files, `%LOCALAPPDATA%\Programs` and
     the Downloads folder on Windows, `~/.local` and `/opt` on Linux;
   - download on first use from the `fhareide/tex2ldraw-releases` latest
     release (the platform's `.dmg`, `.exe` or `.tar.gz`) into the data
     folder, with progress and a cancel; the daily update check and button;
   - one running copy: a second start, or a hand-over, opens its files in
     the running window;
   - "Make a print in tex2ldraw" for the open part.
2. **tex2ldraw** (its own repo): find or download Part Studio, "Open in Part
   Studio" for a finished part, accept a part sent from Part Studio, and
   reload a part Part Studio saved.

## What was built (2026-12-16)

**Part Studio** (`crates/ldps-app/src/app/t2l.rs`, `bi_import.rs`, `single.rs`):

- tex2ldraw is looked for in this order: the Settings command, `tex2ldraw-cli` on
  the PATH, a checkout with its `.venv`, an installed app (the places above, plus
  the newest `tex2ldraw-*` release left in Downloads or on the Desktop),
  `tex2ldraw` on the PATH, then Part Studio's own download.
- With none, the import window says what tex2ldraw is and offers **Download
  tex2ldraw**. The latest release is fetched with the system's `curl` into
  `<settings>/tex2ldraw/`, with progress and Cancel, checked against GitHub's
  size and SHA-256, and unpacked (macOS: the app out of the disk image).
- The downloaded copy is checked for a newer release at most once a day, when the
  import window opens; **Update** downloads it, **Not now** hides the note.
- One running copy: the window listens on 127.0.0.1 and writes its port and a
  token to `<settings>/instance.json`. A later start sends its files there and
  quits; they open as tabs and the window comes to the front. Agent and test runs
  (`--allow-agents`, `LDPS_LIVE_FILE`) and `--new-window` get their own window.
- **File > Make a print in tex2ldraw** asks tex2ldraw to search its Library for
  the open part's design (from the "LEGO Building Instructions, design N" line,
  else the number the file name starts with). A running tex2ldraw gets it through
  its address file; otherwise tex2ldraw is started plainly and gets the search
  once it is up (a tex2ldraw from before the bridge just starts). Without
  tex2ldraw, the import window opens with the download offer.

**tex2ldraw** (`tex2ldraw/partstudio.py`, `ui/server.py`, `ui/window.py`, the page):

- It writes its port to `instance.json` in its settings folder while it runs.
  `POST /api/inbox {"search"}` queues a search for the page, which polls
  `/api/inbox`, and brings the window to the front. `--search` does the same at start.
- After Save, **Open in LDraw Part Studio** hands the part to a running Part Studio,
  or starts one with it. With none on the computer it offers to download the latest
  release (checked against GitHub's checksum) into `<tex2ldraw settings>/partstudio/`.
  `LDRAW_PART_STUDIO` names the program to use instead.
- Back again after editing: Part Studio already notices when the file it has open
  changes on disk, so a print saved again in tex2ldraw reloads there. tex2ldraw
  does not yet reload a part Part Studio saved.

**Tested on Windows**: second start hand-over (about 1 s), tex2ldraw → running
Part Studio, tex2ldraw starting Part Studio, Part Studio → running tex2ldraw (also
from minimized), Part Studio starting tex2ldraw (the checkout, and released 0.32.0),
a stale address file, and the full download of tex2ldraw 0.32.0 followed by the
index and pictures made with it. Not tested: macOS and Linux.

**Left**: tex2ldraw reloading a part saved in Part Studio, Part Studio started by Finder on macOS (a double-click on a file while it
runs comes as an Apple Event, which eframe does not pass on), shared settings, and a
tex2ldraw release with the bridge (0.32.0 does not take the search).
