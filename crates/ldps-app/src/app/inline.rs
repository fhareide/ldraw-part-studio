//! Subfiles unfolded inside their part's text. The editor shows the file in
//! this tab with an unfolded subfile's lines spliced in below its type 1
//! line, in a block of their own, and an edit there goes to the subfile.
//!
//! The subfile is open in a tab of its own in the background (as when it is
//! opened in context), which keeps its text, its undo history and whether it
//! needs saving; the 3D view draws the part with that text.
//!
//! Editing in place (Tab), a click in 3D on a subfile makes it the file being
//! edited, so every select mode and tool works on it, but the text goes on
//! showing the part with the subfile unfolded: the part "hosts" it. Then the
//! part's lines are the other file in the view, and the block is this tab's.

use super::tabs::{Tab, read_ldraw, same_file};
use super::*;
use ldps_core::model::{Kind, normalize_name};
use std::ops::Range;

/// A subfile unfolded below a type 1 line of the file in this tab.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Fold {
    /// The type 1 line, in this tab's file.
    pub line: usize,
    /// The subfile's tab.
    pub tab: u64,
}

/// A run of the editor's rows: lines of this tab's file, or a subfile's.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Seg {
    /// None: this tab's own file; else the subfile's tab.
    pub tab: Option<u64>,
    /// Its first line, in its own file.
    pub first_line: usize,
    pub first_row: usize,
    pub rows: usize,
    /// Where it is in the editor's text, without the newline after it.
    pub bytes: Range<usize>,
    /// A library file not unlocked for editing.
    pub locked: bool,
    /// For a subfile: its name in the part, and the type 1 line it hangs from.
    pub name: String,
    pub ref_line: usize,
    /// Drawn as an unfolded subfile's block.
    pub block: bool,
}

/// The editor's text with the unfolded subfiles in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct View {
    pub text: String,
    pub segs: Vec<Seg>,
    /// The part's tab, when it hosts the subfile being edited.
    pub host: Option<u64>,
}

impl View {
    /// The editor row of a line of this tab's file.
    pub fn row_of_line(&self, line: usize) -> usize {
        for s in self.segs.iter().filter(|s| s.tab.is_none()) {
            if line < s.first_line + s.rows {
                return s.first_row + line.saturating_sub(s.first_line);
            }
        }
        let last = self.segs.last().map_or(0, |s| s.first_row + s.rows);
        last + line.saturating_sub(self.segs.iter().filter(|s| s.tab.is_none()).map(|s| s.rows).sum())
    }

    /// The segment an editor row is in.
    pub fn seg_of_row(&self, row: usize) -> Option<&Seg> {
        self.segs.iter().find(|s| row >= s.first_row && row < s.first_row + s.rows)
    }

    /// Which file an editor row shows (None: this tab's), and its line there.
    pub fn line_of_row(&self, row: usize) -> (Option<u64>, usize) {
        match self.seg_of_row(row) {
            Some(s) => (s.tab, s.first_line + row - s.first_row),
            None => (None, row),
        }
    }

    /// The segment holding a byte of the editor's text (its end included,
    /// so a cursor at the end of a block's last line is in the block).
    fn seg_at(&self, byte: usize) -> Option<usize> {
        self.segs.iter().position(|s| byte >= s.bytes.start && byte <= s.bytes.end)
    }
}

/// What an edit in the editor did.
#[derive(Debug, PartialEq)]
pub(super) enum Applied {
    /// To this tab's file, with the line it starts on and lines added (or removed).
    Own { line: usize, added: isize },
    /// To a subfile.
    Sub(u64),
    /// Nothing: it crossed a block's edge, or the block is locked.
    Refused(&'static str),
}

/// The bytes that differ between two texts: the range in `old` and the
/// text that replaces it.
fn changed(old: &str, new: &str) -> (Range<usize>, String) {
    let (a, b) = (old.as_bytes(), new.as_bytes());
    let mut p = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    while !old.is_char_boundary(p) || !new.is_char_boundary(p) {
        p -= 1;
    }
    let max = a.len().min(b.len()) - p;
    let mut s = a.iter().rev().zip(b.iter().rev()).take(max).take_while(|(x, y)| x == y).count();
    while !old.is_char_boundary(a.len() - s) || !new.is_char_boundary(b.len() - s) {
        s -= 1;
    }
    (p..a.len() - s, new[p..b.len() - s].to_string())
}

/// Byte offset of the start of a line.
fn line_start(text: &str, line: usize) -> usize {
    if line == 0 {
        return 0;
    }
    text.match_indices('\n').nth(line - 1).map_or(text.len(), |(i, _)| i + 1)
}

impl App {
    /// The editor's marks (issues, vertex highlights, colour boxes) for the
    /// rows of `v`: this file's moved down past the unfolded subfiles, and
    /// colour boxes for the subfiles' own lines.
    pub(super) fn inline_marks(&self, v: &View) -> crate::editor::Marks {
        let m = &self.panes.marks;
        let mut out = crate::editor::Marks { vert_bg: m.vert_bg, ..Default::default() };
        for seg in &v.segs {
            match seg.tab {
                None => {
                    for k in 0..seg.rows {
                        let (l, r) = (seg.first_line + k, seg.first_row + k);
                        if let Some(x) = m.issues.get(&l) {
                            out.issues.insert(r, *x);
                        }
                        if let Some(x) = m.verts.get(&l) {
                            out.verts.insert(r, *x);
                        }
                        out.swatches.push(m.swatches.get(l).copied().flatten());
                    }
                }
                Some(t) => {
                    let doc = self.stashed(t).and_then(|i| self.tabs.list[i].stash.as_ref()).map(|s| &s.doc);
                    let sw = doc.map(|d| Self::swatches(&self.colours, d)).unwrap_or_default();
                    out.swatches.extend((0..seg.rows).map(|k| sw.get(seg.first_line + k).copied().flatten()));
                }
            }
        }
        out
    }

    /// The subfile tab's index, if it is still open and in the background.
    fn stashed(&self, tab: u64) -> Option<usize> {
        self.tabs.index_of(tab).filter(|&i| i != self.tabs.active && self.tabs.list[i].stash.is_some())
    }

    /// The folds of the current tab that still hold: their tab is open and
    /// their line still refers to that subfile. A fold whose line moved (an
    /// edit in 3D, an undo) follows the nearest line that refers to it.
    fn live_folds(&mut self) -> Vec<Fold> {
        let mut folds = std::mem::take(&mut self.tabs.current_mut().inline);
        folds.retain_mut(|f| {
            let Some(i) = self.stashed(f.tab) else { return false };
            let Some(name) = self.tabs.list[i].ref_name.clone() else { return false };
            let refers = |l: usize| matches!(self.doc.lines.get(l).map(|x| &x.kind), Some(Kind::Ref(r)) if normalize_name(&r.file) == name);
            if refers(f.line) {
                return true;
            }
            match (0..self.doc.lines.len()).filter(|&l| refers(l)).min_by_key(|&l| l.abs_diff(f.line)) {
                Some(l) => {
                    f.line = l;
                    true
                }
                None => false,
            }
        });
        folds.sort_by_key(|f| f.line);
        folds.dedup_by_key(|f| f.line);
        self.tabs.current_mut().inline = folds.clone();
        folds
    }

    /// The part hosting the subfile being edited (see the module notes): its
    /// tab's index and the fold the subfile shows in.
    pub(super) fn hosted(&self) -> Option<(usize, Fold)> {
        let host = self.inline_host.filter(|_| self.settings.inline_edit)?;
        let t = self.tabs.current();
        if t.root != Some(host) || !t.inline.is_empty() {
            return None;
        }
        let i = self.stashed(host)?;
        let fold = self.tabs.list[i].inline.iter().find(|f| f.tab == t.id)?.clone();
        Some((i, fold))
    }

    /// The editor's text and segments, or None with nothing unfolded.
    pub(super) fn inline_view(&mut self) -> Option<View> {
        let folds = self.live_folds();
        if folds.is_empty() {
            let (i, fold) = self.hosted()?;
            let key = (self.version, self.tabs.current().id, vec![fold.clone()], vec![self.tabs.list[i].locked, true]);
            if let Some((k, v)) = &self.inline_cache
                && *k == key
            {
                return Some(v.clone());
            }
            let v = self.make_hosted_view(i, &fold);
            self.inline_cache = Some((key, v.clone()));
            return Some(v);
        }
        let locked: Vec<bool> = folds.iter().map(|f| self.stashed(f.tab).is_some_and(|i| self.tabs.list[i].locked)).collect();
        let key = (self.version, self.tabs.current().id, folds.clone(), locked);
        if let Some((k, v)) = &self.inline_cache
            && *k == key
        {
            return Some(v.clone());
        }
        let v = self.make_view(&folds);
        self.inline_cache = Some((key, v.clone()));
        Some(v)
    }

    fn make_view(&self, folds: &[Fold]) -> View {
        let own: Vec<&str> = self.text.split('\n').collect();
        let mut v = View::default();
        let mut row = 0;
        let mut push = |v: &mut View, tab: Option<u64>, first_line: usize, lines: &[&str], locked: bool, name: &str, ref_line: usize| {
            if lines.is_empty() {
                return;
            }
            if !v.text.is_empty() || row > 0 {
                v.text.push('\n');
            }
            let start = v.text.len();
            v.text.push_str(&lines.join("\n"));
            v.segs.push(Seg {
                tab,
                first_line,
                first_row: row,
                rows: lines.len(),
                bytes: start..v.text.len(),
                locked,
                name: name.to_string(),
                ref_line,
                block: tab.is_some(),
            });
            row += lines.len();
        };
        let mut next = 0;
        for f in folds {
            let Some(i) = self.stashed(f.tab) else { continue };
            let t = &self.tabs.list[i];
            let s = t.stash.as_ref().unwrap();
            let end = (f.line + 1).min(own.len());
            push(&mut v, None, next, &own[next..end], false, "", 0);
            next = end;
            let sub: Vec<&str> = s.text.split('\n').collect();
            push(&mut v, Some(f.tab), 0, &sub, t.locked, t.ref_name.as_deref().unwrap_or(""), f.line);
        }
        push(&mut v, None, next, &own[next..], false, "", 0);
        v
    }

    /// The part's text with this tab's subfile unfolded in it, at `fold`.
    fn make_hosted_view(&self, host: usize, fold: &Fold) -> View {
        let t = &self.tabs.list[host];
        let s = t.stash.as_ref().unwrap();
        let part: Vec<&str> = s.text.split('\n').collect();
        let own: Vec<&str> = self.text.split('\n').collect();
        let cur = self.tabs.current();
        let name = cur.ref_name.clone().unwrap_or_default();
        let end = (fold.line + 1).min(part.len());
        let mut v = View { host: Some(t.id), ..Default::default() };
        let mut row = 0;
        for (tab, first_line, lines, locked, block) in
            [(Some(t.id), 0, &part[..end], t.locked, false), (None, 0, &own[..], cur.locked, true), (Some(t.id), end, &part[end..], t.locked, false)]
        {
            if lines.is_empty() {
                continue;
            }
            if !v.text.is_empty() || row > 0 {
                v.text.push('\n');
            }
            let start = v.text.len();
            v.text.push_str(&lines.join("\n"));
            v.segs.push(Seg {
                tab,
                first_line,
                first_row: row,
                rows: lines.len(),
                bytes: start..v.text.len(),
                locked,
                name: if block { name.clone() } else { String::new() },
                ref_line: fold.line,
                block,
            });
            row += lines.len();
        }
        v
    }

    /// Apply the editor's new text, made from `view` by one edit, to the
    /// file it was made in. `cursor_seg`: the segment the cursor was in
    /// before, for an insertion right where two segments meet.
    pub(super) fn apply_inline_edit(&mut self, view: &View, new: &str, cursor_seg: Option<usize>) -> Applied {
        if self.reviewing() {
            return Applied::Refused("Review mode is for looking: switch to Build (Ctrl+Alt+1) to edit");
        }
        let (range, ins) = changed(&view.text, new);
        if range.is_empty() && ins.is_empty() {
            return Applied::Refused("nothing changed");
        }
        let mut k = view.seg_at(range.start);
        // Typing Enter at the end of a block's last line: the same text can be
        // read as a new line at the start of what follows. Keep it in the
        // segment the cursor was in.
        let (mut range, mut ins) = (range, ins);
        if range.is_empty()
            && let (Some(c), Some(at)) = (cursor_seg, k)
            && c + 1 == at
            && range.start == view.segs[at].bytes.start
            && ins.ends_with('\n')
        {
            k = Some(c);
            let end = view.segs[c].bytes.end;
            ins = format!("\n{}", &ins[..ins.len() - 1]);
            range = end..end;
        }
        let Some(k) = k.filter(|&k| range.end <= view.segs[k].bytes.end) else {
            return Applied::Refused("an edit cannot cross the edge of an unfolded subfile");
        };
        let seg = &view.segs[k];
        if seg.locked {
            return Applied::Refused("this subfile is a library file: unlock its tab to edit it");
        }
        let rel = range.start - seg.bytes.start..range.end - seg.bytes.start;
        match seg.tab {
            None => {
                let base = line_start(&self.text, seg.first_line);
                let line = seg.first_line + view.text[seg.bytes.start..range.start].matches('\n').count();
                let added = ins.matches('\n').count() as isize - view.text[range.clone()].matches('\n').count() as isize;
                self.text.replace_range(base + rel.start..base + rel.end, &ins);
                self.history.record(&self.last_text, "Typing");
                // Unfolded subfiles below the edit move with their lines.
                for f in &mut self.tabs.current_mut().inline {
                    if f.line > line
                        || (f.line == line && added > 0 && rel.start <= line_start(&view.text[seg.bytes.clone()], line - seg.first_line))
                    {
                        f.line = (f.line as isize + added).max(0) as usize;
                    }
                }
                self.rebuild();
                self.last_text = self.text.clone();
                Applied::Own { line, added }
            }
            Some(tab) => {
                let Some(i) = self.stashed(tab) else { return Applied::Refused("the subfile's tab is closed") };
                let line = seg.first_line + view.text[seg.bytes.start..range.start].matches('\n').count();
                let added = ins.matches('\n').count() as isize - view.text[range.clone()].matches('\n').count() as isize;
                let at_start = rel.start <= line_start(&view.text[seg.bytes.clone()], line - seg.first_line);
                let s = self.tabs.list[i].stash.as_mut().unwrap();
                let before = s.text.clone();
                let base = line_start(&s.text, seg.first_line);
                s.text.replace_range(base + rel.start..base + rel.end, &ins);
                s.history.record(&before, "Typing");
                s.doc = Document::parse(&s.text);
                // A part hosting this subfile: its folds move with its lines.
                for f in &mut self.tabs.list[i].inline {
                    if f.line > line || (f.line == line && added > 0 && at_start) {
                        f.line = (f.line as isize + added).max(0) as usize;
                    }
                }
                self.rebuild();
                Applied::Sub(tab)
            }
        }
    }

    /// Where a subfile a type 1 line refers to is: its name, its path, and
    /// whether it is a library file.
    pub(super) fn find_subfile(&self, line: usize) -> Result<(String, PathBuf, bool), String> {
        let Some(Kind::Ref(r)) = self.doc.lines.get(line).map(|l| &l.kind) else {
            return Err("Not a subfile line (type 1)".into());
        };
        let name = normalize_name(&r.file);
        if self.doc.lines.iter().any(|l| matches!(l.kind.meta(), Some(("FILE", n)) if normalize_name(n) == name)) {
            return Err(format!("{name} is inside this file: scroll to its 0 FILE line"));
        }
        match self.locate_subfile(&name) {
            Some((p, locked)) => Ok((name, p, locked)),
            None => Err(format!("{name} was not found next to the part or in a library")),
        }
    }

    /// The subfiles of this part open (unfolded, or in a tab of this part)
    /// with changes not saved yet, by the name the part uses for them.
    pub(super) fn changed_subfiles(&self) -> std::collections::HashSet<String> {
        let tree = self.tabs.tree_id();
        (0..self.tabs.list.len())
            .filter(|&i| i != self.tabs.active && self.tabs.list[i].root == Some(tree) && self.tab_dirty(i))
            .filter_map(|i| self.tabs.list[i].ref_name.clone())
            .collect()
    }

    /// The subfile a type 1 line of this part refers to has changes not saved.
    #[cfg(test)]
    pub(super) fn subfile_changed(&self, line: usize) -> bool {
        let Some(Kind::Ref(r)) = self.doc.lines.get(line).map(|l| &l.kind) else { return false };
        self.changed_subfiles().contains(&normalize_name(&r.file))
    }

    /// Unfold the subfile of a type 1 line in the text, or fold it away.
    /// Only one reference to a file shows it at a time: unfolding another
    /// moves it there.
    pub(super) fn toggle_fold(&mut self, line: usize) {
        if let Some(k) = self.tabs.current().inline.iter().position(|f| f.line == line) {
            self.tabs.current_mut().inline.remove(k);
            self.highlight_cache = None;
            self.inline_focus = None;
            return;
        }
        let (name, path, locked) = match self.find_subfile(line) {
            Ok(x) => x,
            Err(e) => return self.set_status(e),
        };
        let tree = self.tabs.tree_id();
        let root_line = match self.tabs.current().root {
            None => Some(line as u32),
            Some(_) => self.tabs.current().root_line,
        };
        let open = (0..self.tabs.list.len()).find(|&i| self.tab_path(i).is_some_and(|p| same_file(p, &path)));
        let id = match open {
            Some(i) if i == self.tabs.active => return self.set_status("That is this file"),
            Some(i) => {
                let t = &mut self.tabs.list[i];
                if t.id != tree {
                    t.root = Some(tree);
                    t.ref_name = Some(name.clone());
                    t.root_line = root_line;
                }
                t.id
            }
            None => match read_ldraw(&path) {
                Ok((text, eol)) => {
                    let id = self.new_tab_id();
                    let tab = Tab { root: Some(tree), ref_name: Some(name.clone()), root_line, locked, in_background: true, ..Tab::new(id) };
                    self.push_tab_behind(tab, Some(path), text, eol);
                    id
                }
                Err(e) => return self.set_status(format!("Could not open {}: {e}", path.display())),
            },
        };
        let folds = &mut self.tabs.current_mut().inline;
        folds.retain(|f| f.tab != id);
        folds.push(Fold { line, tab: id });
        self.highlight_cache = None;
        self.rebuild();
        self.set_status(if locked {
            format!("{name} unfolded, read-only: a library file")
        } else {
            format!("{name} unfolded: edit it here")
        });
    }

    /// Editing in place (Tab): the subfile a click in 3D works in, the copy
    /// of the top-level subfile that owns `o` (folds go one level deep, so a
    /// subfile inside a subfile is picked whole there); None for the part.
    pub(super) fn inline_target(&self, o: ldps_core::mesh::OwnerRef) -> Option<u32> {
        let top = self.mesh.owners.get(o.owner as usize)?.root_line?;
        // Copies are listed outer first.
        self.mesh.owners.iter().position(|x| x.file.is_some() && x.root_line == Some(top)).map(|k| k as u32)
    }

    /// Editing in place (Tab): make this copy of a subfile the file being
    /// edited, drawn in the part, with the part's text still shown around it
    /// (unfolded at its line).
    pub(super) fn edit_inline(&mut self, owner: u32) {
        let Some(top) = self.mesh.owners.get(owner as usize).and_then(|o| o.root_line) else { return };
        let before: Vec<u64> = self.tabs.list.iter().map(|t| t.id).collect();
        self.edit_owner(owner);
        // Opened only for this: no tab of its own in the strip.
        if !before.contains(&self.tabs.current().id) {
            self.tabs.current_mut().in_background = true;
        }
        let t = self.tabs.current();
        let (id, Some(host)) = (t.id, t.root) else { return };
        let Some(i) = self.tabs.index_of(host) else { return };
        let folds = &mut self.tabs.list[i].inline;
        folds.retain(|f| f.tab != id && f.line != top as usize);
        folds.push(Fold { line: top as usize, tab: id });
        folds.sort_by_key(|f| f.line);
        self.inline_host = Some(host);
        self.inline_focus = None;
        self.inline_cache = None;
        self.highlight_cache = None;
        let name = self.tabs.current().ref_name.clone().unwrap_or_default();
        self.set_status(format!("Editing {name} in place: a click on the part goes back to it"));
    }

    /// Fold away the subfile the part hosts (its arrow in the gutter): back to
    /// the part, with the subfile folded up.
    pub(super) fn fold_hosted(&mut self) {
        let Some((i, fold)) = self.hosted() else { return };
        self.activate(i);
        self.tabs.current_mut().inline.retain(|f| f.line != fold.line);
        self.highlight_cache = None;
    }

    /// A subfile picked whole in 3D: fold its block in the text away.
    pub(super) fn fold_up(&mut self, o: ldps_core::mesh::OwnerRef) {
        if self.tabs.current().root.is_some() {
            return;
        }
        let Some(top) = self.mesh.owners.get(o.owner as usize).and_then(|x| x.root_line) else { return };
        if self.tabs.current().inline.iter().any(|f| f.line == top as usize) {
            self.toggle_fold(top as usize);
        }
    }

    /// Save the subfiles unfolded in this file that were changed (Save saves
    /// what the editor shows).
    pub(super) fn save_unfolded(&mut self) {
        let tabs: Vec<u64> = match self.hosted() {
            Some((i, _)) => vec![self.tabs.list[i].id],
            None => self.tabs.current().inline.iter().map(|f| f.tab).collect(),
        };
        self.save_stashed(&tabs);
    }

    /// Save these background tabs, if changed.
    fn save_stashed(&mut self, tabs: &[u64]) {
        let mut saved = vec![];
        for &t in tabs {
            let Some(i) = self.stashed(t) else { continue };
            let s = self.tabs.list[i].stash.as_mut().unwrap();
            let Some(path) = s.path.clone().filter(|_| s.text != s.saved_text) else { continue };
            let out = match s.eol {
                Eol::CrLf => s.text.replace('\n', "\r\n"),
                Eol::Lf => s.text.clone(),
            };
            match std::fs::write(&path, out) {
                Ok(()) => {
                    s.saved_text = s.text.clone();
                    saved.push(path.file_name().unwrap_or_default().to_string_lossy().into_owned());
                }
                Err(e) => return self.set_status(format!("Could not save {}: {e}", path.display())),
            }
        }
        if !saved.is_empty() {
            // Now on disk: checked again, without the note that they are not.
            self.cache.clear();
            self.rebuild();
            let path = self.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
            self.set_status(format!("Saved {path} and {}", saved.join(", ")));
        }
    }

    /// Undo or redo in the unfolded subfile the text cursor is in; false
    /// when the cursor is not in one.
    pub(super) fn undo_inline(&mut self, redo: bool) -> bool {
        let Some((tab, _)) = self.inline_focus.clone() else { return false };
        let Some(i) = self.stashed(tab) else { return false };
        let s = self.tabs.list[i].stash.as_mut().unwrap();
        let r = if redo { s.history.redo(&s.text) } else { s.history.undo(&s.text) };
        let Some((text, label)) = r else { return true };
        s.text = text;
        s.doc = Document::parse(&s.text);
        self.rebuild();
        self.set_status(format!("{} {label} in {}", if redo { "Redo" } else { "Undo" }, self.tab_title(i)));
        true
    }

    /// The mesh owners that are copies of the unfolded subfile the cursor is
    /// in, and its selected lines: the 3D view highlights them in every copy.
    pub(super) fn inline_highlight(&self) -> Option<(Vec<u32>, Vec<usize>)> {
        let (tab, lines) = self.inline_focus.clone()?;
        let name = self.tabs.list.get(self.tabs.index_of(tab)?)?.ref_name.clone()?;
        let owners =
            self.mesh.owners.iter().enumerate().filter(|(_, o)| o.file.as_deref() == Some(name.as_str())).map(|(k, _)| k as u32).collect();
        Some((owners, lines))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dock::Dock;

    const SUB: &str = "0 Sub\n0 BFC CERTIFY CCW\n3 16 0 0 0 10 0 0 0 10 0";

    /// A part next to `s/sub.dat`, using it twice (lines 2 and 4).
    fn app(tag: &str) -> App {
        let dir = std::env::temp_dir().join(format!("ldps-inline-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("s")).unwrap();
        std::fs::write(dir.join("s").join("sub.dat"), SUB).unwrap();
        let mut app = App::bare(Settings::default(), Keymap::default(), None, Dock::default(), None);
        app.path = Some(dir.join("test.dat"));
        app.set_text("0 Test\n0 BFC CERTIFY CCW\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\sub.dat\n2 24 0 0 0 1 1 1\n1 16 50 0 0 1 0 0 0 1 0 0 0 1 s\\sub.dat".into(), true);
        app
    }

    fn sub_text(app: &App) -> String {
        let t = app.tabs.current().inline[0].tab;
        app.tabs.list[app.tabs.index_of(t).unwrap()].stash.as_ref().unwrap().text.clone()
    }

    #[test]
    fn unfolding_puts_the_subfile_under_its_line_and_stays_in_the_part() {
        let mut a = app("unfold");
        let active = a.tabs.active;
        a.toggle_fold(2);
        assert_eq!(a.tabs.active, active, "still editing the part");
        let v = a.inline_view().expect("unfolded");
        let rows: Vec<&str> = v.text.split('\n').collect();
        assert_eq!(rows.len(), 5 + 3);
        assert!(rows[2].ends_with("sub.dat") && rows[3] == "0 Sub" && rows[5].starts_with("3 16") && rows[6].starts_with("2 24"));
        assert_eq!(v.line_of_row(4), (Some(a.tabs.current().inline[0].tab), 1));
        assert_eq!(v.line_of_row(6), (None, 3));
        assert_eq!(v.row_of_line(4), 7);
        // One copy at a time: unfolding the other reference moves it there.
        a.toggle_fold(4);
        let v = a.inline_view().unwrap();
        assert_eq!(a.tabs.current().inline.len(), 1);
        assert_eq!(v.segs.iter().find(|s| s.tab.is_some()).unwrap().ref_line, 4);
        // And folding it away again.
        a.toggle_fold(4);
        assert!(a.inline_view().is_none());
    }

    #[test]
    fn an_edit_in_the_block_goes_to_the_subfile_and_every_copy() {
        let mut a = app("edit-sub");
        a.toggle_fold(2);
        let v = a.inline_view().unwrap();
        let tris_x = |a: &App| a.mesh.tris.iter().map(|t| t.p.iter().map(|p| p[0]).fold(f64::MIN, f64::max)).fold(f64::MIN, f64::max);
        assert_eq!(tris_x(&a), 60.0);
        let new = v.text.replacen("10 0 0 0 10 0", "20 0 0 0 10 0", 1);
        assert_eq!(a.apply_inline_edit(&v, &new, None), Applied::Sub(a.tabs.current().inline[0].tab));
        assert!(sub_text(&a).contains("3 16 0 0 0 20 0 0 0 10 0"));
        assert!(!a.text.contains("20 0 0"), "the part is untouched");
        assert_eq!(a.inline_view().unwrap().text, new);
        assert_eq!(tris_x(&a), 70.0, "the copy at x = 50 changed too");
        let sub = a.tabs.current().inline[0].tab;
        assert!(a.tab_dirty(a.tabs.index_of(sub).unwrap()));
        // Undo with the cursor in the block undoes the subfile's edit.
        a.inline_focus = Some((sub, vec![2]));
        a.undo();
        assert_eq!(sub_text(&a), SUB);
        assert_eq!(tris_x(&a), 60.0);
        // Save saves the part and the subfile it shows.
        let v = a.inline_view().unwrap();
        let new = v.text.replacen("0 Sub", "0 Saved", 1);
        a.apply_inline_edit(&v, &new, None);
        a.save(false);
        a.save_unfolded();
        let dir = a.path.as_ref().unwrap().parent().unwrap().to_path_buf();
        assert!(std::fs::read_to_string(dir.join("s").join("sub.dat")).unwrap().starts_with("0 Saved"));
        assert!(std::fs::read_to_string(dir.join("test.dat")).unwrap().starts_with("0 Test"));
        assert!(!a.tab_dirty(a.tabs.index_of(sub).unwrap()));
    }

    #[test]
    fn an_edit_outside_goes_to_the_part_and_the_block_follows_its_line() {
        let mut a = app("edit-own");
        a.toggle_fold(4);
        // A new line typed at the start of line 2: the reference moves down.
        let v = a.inline_view().unwrap();
        let at = v.text.match_indices('\n').nth(1).unwrap().0 + 1;
        let mut new = v.text.clone();
        new.insert_str(at, "0 // note\n");
        assert_eq!(a.apply_inline_edit(&v, &new, None), Applied::Own { line: 2, added: 1 });
        assert_eq!(a.tabs.current().inline[0].line, 5);
        let v = a.inline_view().unwrap();
        assert_eq!(v.text, new);
        assert_eq!(sub_text(&a), SUB);
        assert!(a.text.split('\n').nth(2) == Some("0 // note"));
        // Enter at the end of the subfile's last line, with the cursor in the
        // block: the new line is the subfile's.
        let k = v.segs.iter().position(|s| s.tab.is_some()).unwrap();
        let end = v.segs[k].bytes.end;
        let mut new = v.text.clone();
        new.insert(end, '\n');
        assert!(matches!(a.apply_inline_edit(&v, &new, Some(k)), Applied::Sub(_)));
        assert_eq!(sub_text(&a), format!("{SUB}\n"));
    }

    #[test]
    fn edits_across_the_edge_or_into_a_library_file_are_refused() {
        let mut a = app("refuse");
        a.toggle_fold(2);
        let v = a.inline_view().unwrap();
        let seg = v.segs.iter().find(|s| s.tab.is_some()).unwrap().clone();
        let mut new = v.text.clone();
        new.replace_range(seg.bytes.start - 3..seg.bytes.start + 2, "");
        assert!(matches!(a.apply_inline_edit(&v, &new, None), Applied::Refused(_)));
        assert_eq!(sub_text(&a), SUB);
        let i = a.tabs.index_of(seg.tab.unwrap()).unwrap();
        a.tabs.list[i].locked = true;
        let v = a.inline_view().unwrap();
        let new = v.text.replacen("0 Sub", "0 Changed", 1);
        assert!(matches!(a.apply_inline_edit(&v, &new, None), Applied::Refused(_)));
        assert_eq!(sub_text(&a), SUB);
    }

    #[test]
    fn a_colour_picked_in_the_block_goes_to_the_subfile() {
        let mut a = app("colour");
        a.toggle_fold(2);
        let v = a.inline_view().unwrap();
        let row = v.text.split('\n').position(|l| l.starts_with("3 16")).unwrap();
        a.set_row_colour(Some(&v), Some(&v.text.clone()), row, 4);
        assert!(sub_text(&a).contains("3 4 0 0 0 10 0 0 0 10 0"), "{}", sub_text(&a));
        assert!(!a.text.contains("3 4 "));
    }

    #[test]
    fn the_cursor_in_the_block_highlights_its_lines_in_every_copy() {
        let mut a = app("focus");
        a.toggle_fold(2);
        let sub = a.tabs.current().inline[0].tab;
        a.inline_focus = Some((sub, vec![2]));
        let (owners, lines) = a.inline_highlight().unwrap();
        assert_eq!(owners.len(), 2, "both copies");
        assert_eq!(lines, vec![2]);
    }

    #[test]
    fn the_editor_draws_and_folds_from_its_gutter() {
        let mut a = app("draw");
        a.toggle_fold(2);
        let ctx = egui::Context::default();
        for _ in 0..2 {
            ctx.run_ui(Default::default(), |ui| a.editor(ui)).drop_without_applying_deltas();
        }
        assert!(a.inline_view().is_some());
    }

    #[test]
    fn typing_in_the_text_box_edits_the_block_or_the_part() {
        let mut a = app("typing");
        a.toggle_fold(2);
        let ctx = egui::Context::default();
        let id = egui::Id::unique("ldps-editor");
        let frame = |a: &mut App, events: Vec<egui::Event>| {
            let raw = egui::RawInput { events, ..Default::default() };
            ctx.run_ui(raw, |ui| a.editor(ui)).drop_without_applying_deltas();
        };
        frame(&mut a, vec![]);
        let put_cursor = |a: &mut App, ch: usize| {
            let mut st = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
            st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(ch))));
            st.store(&ctx, id);
            ctx.memory_mut(|m| m.request_focus(id));
            frame(a, vec![]);
        };
        // After "0 Sub" (the block's first line).
        let v = a.inline_view().unwrap();
        let at = v.text.find("0 Sub").unwrap() + 5;
        put_cursor(&mut a, at);
        assert!(a.inline_focus.is_some(), "the cursor is in the block");
        frame(&mut a, vec![egui::Event::Text("part".into())]);
        assert!(sub_text(&a).starts_with("0 Subpart\n"), "{}", sub_text(&a));
        assert!(!a.text.contains("Subpart"));
        // On the part's first line.
        put_cursor(&mut a, 6);
        assert!(a.inline_focus.is_none());
        frame(&mut a, vec![egui::Event::Text("!".into())]);
        assert!(a.text.starts_with("0 Test!\n"), "{}", a.text);
        assert!(sub_text(&a).starts_with("0 Subpart\n"));
    }

    #[test]
    fn the_changed_bytes_are_found_from_both_ends() {
        assert_eq!(changed("abc\ndef", "abXc\ndef"), (2..2, "X".to_string()));
        assert_eq!(changed("abc\ndef", "abc\ndf"), (5..6, String::new()));
        assert_eq!(changed("aaa", "aaaa"), (3..3, "a".to_string()));
        assert_eq!(changed("x\n", "x\n\n"), (2..2, "\n".to_string()));
        assert_eq!(changed("é1", "é2"), (2..3, "2".to_string()));
    }

    #[test]
    fn line_starts() {
        assert_eq!(line_start("a\nbc\nd", 0), 0);
        assert_eq!(line_start("a\nbc\nd", 2), 5);
        assert_eq!(line_start("a\nbc\nd", 9), 6);
    }

    /// With LDPS_PERF set to a big file: the editor's frame time with a
    /// subfile unfolded near the top.
    #[test]
    #[ignore]
    fn perf_with_a_fold() {
        let Ok(big) = std::env::var("LDPS_PERF") else { return };
        let text = std::fs::read_to_string(big).unwrap().replace("\r\n", "\n");
        let mut a = app("perf");
        let mut lines: Vec<&str> = text.split('\n').collect();
        lines.insert(3, "1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\sub.dat");
        a.set_text(lines.join("\n"), true);
        let ctx = egui::Context::default();
        let frame = |a: &mut App, events: Vec<egui::Event>| {
            let raw = egui::RawInput { events, ..Default::default() };
            let t = std::time::Instant::now();
            ctx.run_ui(raw, |ui| a.editor(ui)).drop_without_applying_deltas();
            t.elapsed().as_secs_f64() * 1000.0
        };
        println!("first frame, folded: {:.2} ms", frame(&mut a, vec![]));
        println!("next frame, folded: {:.2} ms", frame(&mut a, vec![]));
        a.toggle_fold(3);
        println!("first frame, unfolded: {:.2} ms", frame(&mut a, vec![]));
        let n = 20;
        let total: f64 = (0..n).map(|_| frame(&mut a, vec![])).sum();
        println!("idle frame, unfolded: {:.2} ms", total / n as f64);
    }

    #[test]
    fn picking_a_subfile_whole_folds_it_back_up() {
        let mut a = app("foldup");
        a.toggle_fold(2);
        assert_eq!(a.tabs.current().inline.len(), 1);
        let o = a.mesh.tris.iter().map(|t| t.owner).find(|o| o.owner != 0).unwrap();
        a.fold_up(o);
        assert!(a.tabs.current().inline.is_empty(), "folded away");
    }

    #[test]
    fn a_changed_subfile_is_marked_by_its_line() {
        let mut a = app("changed");
        a.toggle_fold(2);
        assert!(!a.subfile_changed(2));
        let v = a.inline_view().unwrap();
        let new = v.text.replace("3 16 0 0 0 10 0 0 0 10 0", "3 16 0 0 0 20 0 0 0 10 0");
        assert!(matches!(a.apply_inline_edit(&v, &new, None), Applied::Sub(_)));
        assert!(a.subfile_changed(2) && a.subfile_changed(4), "both lines use it");
        assert!(!a.subfile_changed(3));
        // Folded away it is still marked, and its tab shows a star.
        a.toggle_fold(2);
        assert!(a.subfile_changed(2));
        let t = (0..a.tabs.list.len()).find(|&i| i != a.tabs.active).unwrap();
        assert!(a.tab_dirty(t));
    }

    /// Editing in place the subfile copy on line 2 of `app`.
    fn in_place(tag: &str) -> (App, u64) {
        let mut a = app(tag);
        a.settings.inline_edit = true;
        let part = a.tabs.current().id;
        let o = a.mesh.tris.iter().map(|t| t.owner).find(|o| o.owner != 0 && a.mesh.owners[o.owner as usize].root_line == Some(2)).unwrap();
        let t = a.inline_target(o).unwrap();
        a.edit_inline(t);
        (a, part)
    }

    #[test]
    fn a_subfile_edited_in_place_shows_in_the_part_s_text() {
        let (mut a, part) = in_place("hosted");
        assert_eq!(a.tabs.current().root, Some(part));
        assert_eq!(a.text, SUB);
        let v = a.inline_view().unwrap();
        assert_eq!(v.host, Some(part));
        assert_eq!(v.row_of_line(2), 5, "the subfile's lines sit under line 2 of the part");
        assert_eq!(v.line_of_row(4), (None, 1));
        assert_eq!(v.line_of_row(6), (Some(part), 3));
        // An edit to the part's lines goes to the part; a line added above
        // the fold moves it down.
        let new = v.text.replacen("0 Test\n", "0 Test\n0 // added\n", 1);
        assert_eq!(a.apply_inline_edit(&v, &new, None), Applied::Sub(part));
        let host = a.tabs.index_of(part).unwrap();
        assert!(a.tabs.list[host].stash.as_ref().unwrap().text.starts_with("0 Test\n0 // added\n0 BFC"));
        assert_eq!(a.tabs.list[host].inline[0].line, 3);
        let v = a.inline_view().unwrap();
        assert!(v.text.contains("s\\sub.dat\n0 Sub"), "{}", v.text);
        // An edit below the fold lands on the right line of the part.
        let new = v.text.replace("2 24 0 0 0 1 1 1", "2 4 0 0 0 1 1 1");
        assert_eq!(a.apply_inline_edit(&v, &new, None), Applied::Sub(part));
        assert!(a.tabs.list[host].stash.as_ref().unwrap().text.contains("\n2 4 0 0 0 1 1 1\n"));
        // And one in the block to this file.
        let v = a.inline_view().unwrap();
        let new = v.text.replace("3 16 0 0 0 10 0", "3 16 0 0 0 11 0");
        assert!(matches!(a.apply_inline_edit(&v, &new, None), Applied::Own { .. }));
        assert!(a.text.contains("3 16 0 0 0 11 0"));
        // Save writes both.
        a.save(false);
        a.save_unfolded();
        let dir = a.path.as_ref().unwrap().parent().unwrap().parent().unwrap().to_path_buf();
        assert!(std::fs::read_to_string(dir.join("test.dat")).unwrap().contains("0 // added"));
        assert!(std::fs::read_to_string(dir.join("s").join("sub.dat")).unwrap().contains("3 16 0 0 0 11 0"));
    }

    #[test]
    fn folding_or_switching_tabs_leaves_editing_in_place() {
        let (mut a, part) = in_place("leave");
        a.fold_hosted();
        assert_eq!(a.tabs.current().id, part);
        assert!(a.tabs.current().inline.is_empty(), "folded up");
        let (mut a, part) = in_place("switch");
        let sub = a.tabs.active;
        a.activate(a.tabs.index_of(part).unwrap());
        a.activate(sub);
        assert!(a.hosted().is_none(), "opened from its tab: its own text");
        let (mut a, _) = in_place("tab-off");
        a.settings.inline_edit = false;
        assert!(a.inline_view().is_none());
    }

    #[test]
    fn a_subfile_inside_a_subfile_is_edited_in_the_outer_one() {
        let dir = std::env::temp_dir().join(format!("ldps-inline-nested2-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("s")).unwrap();
        std::fs::write(dir.join("s").join("inner.dat"), "0 Inner\n0 BFC CERTIFY CCW\n3 16 0 0 0 10 0 0 0 10 0").unwrap();
        std::fs::write(dir.join("s").join("outer.dat"), "0 Outer\n0 BFC CERTIFY CCW\n2 24 0 0 0 1 1 1\n1 16 5 0 0 1 0 0 0 1 0 0 0 1 s\\inner.dat").unwrap();
        let mut a = App::bare(Settings::default(), Keymap::default(), None, Dock::default(), None);
        a.path = Some(dir.join("test.dat"));
        a.set_text("0 Test\n0 BFC CERTIFY CCW\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\outer.dat".into(), true);
        a.settings.inline_edit = true;
        let o = a.mesh.tris[0].owner;
        assert_eq!(a.mesh.owners[o.owner as usize].file.as_deref(), Some("s/inner.dat"));
        let t = a.inline_target(o).unwrap();
        assert_eq!(a.mesh.owners[t as usize].file.as_deref(), Some("s/outer.dat"));
        a.edit_inline(t);
        assert_eq!(a.tabs.current().ref_name.as_deref(), Some("s/outer.dat"));
        // There the inner one is part of the file being edited: picked whole.
        let o = a.mesh.tris[0].owner;
        assert_eq!(a.inline_target(o), a.mesh.active_owner);
    }

    #[test]
    fn subfile_tabs_show_only_when_opened_on_purpose() {
        let mut a = app("tabs");
        a.toggle_fold(2);
        let sub = a.tabs.current().inline[0].tab;
        let i = a.tabs.index_of(sub).unwrap();
        assert!(a.tabs.list[i].in_background, "unfolded: no tab of its own");
        // Opened on purpose (Ctrl+click on its line, Alt+Enter): in the strip.
        a.open_subfile(2);
        assert!(!a.tabs.current().in_background);
        // Edited in place, newly opened: hidden again only if it was not open.
        let (mut a, _) = in_place("tabs2");
        assert!(a.tabs.current().in_background);
        // Closing the part takes a clean hidden subfile with it, and keeps a changed one.
        let host = a.tabs.index_of(a.tabs.current().root.unwrap()).unwrap();
        a.activate(host);
        assert_eq!(a.tabs.current().id, a.tabs.list[host].id);
        a.close_tab();
        assert_eq!(a.tabs.list.len(), 1, "the hidden subfile went with its part");
        assert!(a.path.is_none() && a.tabs.current().root.is_none(), "a new file, not the hidden subfile");
        assert_ne!(a.text, SUB);
        // A hidden subfile with changes is kept, but another open file comes first.
        let (mut a, part) = in_place("tabs3");
        let sub = a.tabs.current().id;
        a.set_text(format!("{SUB}0 // changed\n"), false);
        a.new_tab();
        let other = a.tabs.current().id;
        a.activate(a.tabs.index_of(part).unwrap());
        a.close_tab();
        assert_eq!(a.tabs.current().id, other);
        let k = a.tabs.index_of(sub).expect("kept");
        assert!(!a.tabs.list[k].in_background, "in the strip now");
    }
}
