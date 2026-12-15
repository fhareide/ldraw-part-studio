# Import from LEGO instructions: decisions

This file records the decisions for searching parts in LEGO's Building Instructions (BI) and importing them into Part Studio through tex2ldraw. Each round of questions is listed in order. The recommended option was offered first.

## Round 1
| Question | Answer |
| --- | --- |
| What an import produces | It opens as unsaved tabs (main file and subparts); Save all writes them. |
| Edge lines where colours meet | A setting whose default follows the LDraw rules: edges between separately moulded colours, none on prints. You can turn it on for every colour border. |
| Subparts | Primitives (replace matching geometry). Whether to split patterns into `sNN` + `pNN` is **open**, and the spike will decide it. You asked for a spike that converts parts already in the library and measures how close the result comes. |
| Where search lives | In Part Studio. |

## Round 2
| Question | Answer |
| --- | --- |
| Integration | A hybrid. tex2ldraw fetches the part and hands over the mesh and its colour regions. Part Studio does the segmenting, subparts, primitives and edges in Rust. |
| Licence | tex2ldraw code may be ported into Part Studio under MIT (you own both). |
| Index | Use tex2ldraw's index and cache, so both programs share them. |
| Spike parts | I propose a spread of parts for you to approve. |

## Round 3
| Question | Answer |
| --- | --- |
| Running tex2ldraw | Through a CLI in its releases. The packaged app gets a `tex2ldraw cli ...` mode, and pip installs it as `tex2ldraw-cli`. |
| Textures to colour regions | tex2ldraw vectorises them and hands over a colour for each face. |
| Spike metric | All four: file structure, geometry deviation, lines, and size and quality. |
| Search results | Every match, with parts that are not yet in LDraw sorted first, and element photos. |

## Round 4
| Question | Answer |
| --- | --- |
| Hand-over format | OBJ in LDU (one object per source region, with a `usemtl ldraw_<code>`) plus JSON metadata. |
| Order of work | 1) The CLI and the hand-over. 2) The spike and its report. 3) Search and import in Part Studio. |
| UI | A dialog: search plus import, opened from the File menu. |
| Folder | A work folder setting (`parts/`, `parts/s/`). Tabs open with those paths, unsaved. |

## Round 5
| Question | Answer |
| --- | --- |
| Cases in version 1 | New moulds, and multi-colour (dual-moulded) moulds. A new print on a known mould is not included. |
| Spike report | A page for each reference part: renders side by side, scores, and the files. |

## Step 1: done (tex2ldraw)

New and changed files in tex2ldraw:
- `tex2ldraw/handover.py`: `export(out, element=|design=)` writes `<id>.obj` and `<id>.json`.
  - The OBJ is in LDU, in LDraw axes, with counter-clockwise faces and one object per region. Decoration layers (`VME_*`) and generated studs come as objects of their own.
  - The JSON holds the element and design numbers, the name, the LEGO and LDraw colour of each region, the decorations, the sets, and the matching LDraw part if there is one.
  - Colours per region come from the set model when the index has only one.
- `tex2ldraw/cli_tool.py`: the commands `search`, `moulds`, `sets`, `set`, `export` and `status`. Each prints JSON on stdout and returns `{"error"}` with exit code 1 on failure.
- `packaging/launcher.py`: `tex2ldraw cli <cmd>` runs the CLI from the packaged app.
- `pyproject.toml`: adds the `tex2ldraw-cli` script.

The CLI was checked by hand:
- `status` reports 1,984 sets, all indexed.
- `search 3626` finds the minifig head.
- `export --element 6528968` (Krusty) gives Shell 226, hat 84 and hair 3.
- `export --design 67649` (Minion head) gives two moulded colour regions.

**Open for step 3:** a printed decoration (a `3DP_Paint` texture on the shell's UVs, as on Krusty) still arrives as a texture and not yet as a colour for each face. tex2ldraw's vectoriser (`autoparts.fit_original`) has to go into the hand-over for prints.

## Round 6
| Question | Answer |
| --- | --- |
| Spike parts | 67649 Minion head (multi-colour mould); 11602 Cat sitting and 30124 Helmet standard (organic); 3068 Tile 2x2 and 3626 Minifig head with a print (to settle the pattern split). The plain/primitive parts (3001, 3039, 32523) were left out. |

## Decision (mid-spike): patterns stay in tex2ldraw
Part Studio builds only the **base mesh**: the plain part, colour regions of the mould, subparts, primitives and lines. Prints and patterns are made in tex2ldraw, and this settles the open pattern-split question: it belongs to tex2ldraw. What is wanted instead is a **bridge both ways**: a base built in Part Studio goes back to tex2ldraw to be printed on, and tex2ldraw's parts open in Part Studio.

Because of this, the print step was taken out of the hand-over again (no `print.dat`). The two printed spike parts (3068, 3626) now test only their plain moulds against the library's plain parts (3068b, 3626b).

## Spike result
Report: https://claude.ai/artifact/7iGatTtE1juYNGG96KZ6Rc

| Part | Mean deviation | Within 0.5 LDU | Library edges matched |
| --- | --- | --- | --- |
| Cat 11602 | 0.18 LDU | 95% | 73% |
| Plain head 3626 | 0.13 LDU | 97% | 63% |
| Helmet 30124 | 0.51 LDU | 63% | 21% |
| Minion 67649 | 0.52 LDU | 55% | 29% |
| Tile 3068 | 0.33 LDU | 77% | 58% (worst gap 5 LDU: LEGO's shell has no underside) |

Krusty (112021, not in LDraw): three moulded colours became three subparts, with edges on the colour borders.

Code:
- `ldps-core/src/import.rs` (converter);
- `ldps-cli/src/bin/spike.rs` (compare and render).

Still to do in the converter:
- primitive fitting, including the stud type (the Minion's stud should be hollow);
- reusing library bases for plain moulds;
- fewer conditional lines on dense meshes.

## Round 7
| Question | Answer |
| --- | --- |
| Next | The import dialog in the app (search, pick, open as unsaved tabs), using the converter as it is now. |

## Step 3: the import dialog (first version)
- **Opening it:** File > Import from LEGO instructions (Ctrl+Shift+I). It is a window with Parts and Sets modes.
- **Search results:** moulds LDraw lacks come first and are marked, with an "Only moulds LDraw lacks" filter. Element photos come through `tex2ldraw-cli images`.
- **Picking:** choosing a mould lists its elements; choosing a set lists the set's elements. "Import base mesh" uses an element (its moulded colours), and "Import mould" uses the plain design.
- **Import:** runs `tex2ldraw-cli export`, then `ldps_core::import::build_part`, then opens unsaved tabs in `<work folder>/parts` and `parts/s`.
- **Finding tex2ldraw:** the command setting, then `tex2ldraw-cli` on the PATH, then a sibling checkout's `.venv`, then `tex2ldraw cli`.
- **Known limits:**
  - each search starts tex2ldraw again, which takes about 7 s while it loads the index;
  - imported parts keep LEGO's origin;
  - studs are always solid `stud.dat`.

## Decision: search in Part Studio, tex2ldraw only for data and conversion
Running tex2ldraw for each search took 6–7 s, which was too slow.
- `tex2ldraw-cli index --out FILE` writes everything the search needs: 4,581 moulds, 35,664 elements and 1,984 sets in 13 MB. Writing it takes about 30 s.
- Part Studio keeps the file in its settings folder, reads it in the background (0.5 s), and searches as you type (7–15 ms; `app/bi_index.rs` follows tex2ldraw's own matching rules).
- tex2ldraw still runs to write the index again (when it is a day old, or on "Update index"), for pictures, and for exporting the element picked.
