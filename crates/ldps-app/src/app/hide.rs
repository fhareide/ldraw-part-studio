//! Hiding lines while working, and commenting lines out.
//!
//! Hidden lines are known by their text (as LDPE does), so hiding survives
//! edits to other lines; editing a hidden line shows it again. Hiding is not
//! saved, but each hide or show is an undo step. Commenting out (`0 // `)
//! changes the part.

use super::App;
use ldps_core::model::Kind;

/// What commenting out puts in front of a line.
const COMMENT: &str = "0 // ";

/// The line commented out, or back in.
pub(super) fn toggle_comment_line(raw: &str, out: bool) -> String {
    if out {
        format!("{COMMENT}{raw}")
    } else {
        let body = raw.trim_start();
        body.strip_prefix(COMMENT).or_else(|| body.strip_prefix("0 //")).unwrap_or(body).to_string()
    }
}

/// Whether a line has been commented out (`0 //` and, after it, a line).
fn commented(raw: &str) -> bool {
    raw.trim_start().starts_with("0 //")
}

impl App {
    /// The lines of this file whose text is hidden; forgets texts no longer
    /// in the file (a hidden line edited shows again).
    pub(super) fn find_hidden(&mut self) {
        self.hidden_idx.clear();
        let doc = &self.doc;
        let tab = self.tabs.current_mut();
        if tab.hidden.is_empty() {
            return;
        }
        let mut present = std::collections::HashSet::new();
        for (i, l) in doc.lines.iter().enumerate() {
            let t = l.raw.trim();
            if l.kind.is_geometry() && tab.hidden.contains(t) {
                self.hidden_idx.insert(i);
                present.insert(t.to_string());
            }
        }
        tab.hidden.retain(|t| present.contains(t));
    }

    /// Take what the hidden lines draw out of the mesh.
    pub(super) fn leave_out_hidden(&mut self) {
        if self.hidden_idx.is_empty() {
            return;
        }
        let h = &self.hidden_idx;
        let keep = |s: u32| !h.contains(&(s as usize));
        self.mesh.tris.retain(|t| keep(t.source));
        self.mesh.lines.retain(|l| keep(l.source));
        self.mesh.conds.retain(|c| keep(c.source));
        self.mesh.outlines.retain(|l| keep(l.source));
    }

    /// The lines a hide works on: the selected ones, and those whose every
    /// corner is a selected vertex.
    fn lines_to_hide(&self) -> Vec<usize> {
        let verts: std::collections::HashSet<_> = self.sel.verts.iter().copied().collect();
        (0..self.doc.lines.len())
            .filter(|i| {
                let l = &self.doc.lines[*i];
                if !l.kind.is_geometry() {
                    return false;
                }
                if self.sel.lines.contains(i) {
                    return true;
                }
                let vs = l.kind.vertices();
                let corners = if matches!(l.kind, Kind::Cond(_)) { &vs[..2] } else { vs };
                !verts.is_empty() && !corners.is_empty() && corners.iter().all(|v| verts.contains(v))
            })
            .collect()
    }

    /// H: hide the selection. Shift+H (`others`): hide everything else.
    pub(super) fn hide_selection(&mut self, others: bool) {
        let before = self.tabs.current().hidden.clone();
        self.hide_selection_as(others, before, if others { "Hide others" } else { "Hide" });
    }

    /// Hide, as one undo step back to `before`.
    fn hide_selection_as(&mut self, others: bool, before: std::collections::HashSet<String>, label: &str) {
        let picked = self.lines_to_hide();
        if !others && picked.is_empty() {
            return self.set_status("Hide: select something first");
        }
        let lines: Vec<usize> = if others {
            let keep: std::collections::HashSet<usize> = picked.into_iter().collect();
            (0..self.doc.lines.len()).filter(|i| !keep.contains(i) && self.doc.lines[*i].kind.is_geometry()).collect()
        } else {
            picked
        };
        let texts: Vec<String> = lines.iter().map(|&i| self.doc.lines[i].raw.trim().to_string()).collect();
        self.tabs.current_mut().hidden.extend(texts);
        if self.tabs.current().hidden != before {
            self.history.record_hidden(&self.text, &before, label);
        }
        if !others {
            self.sel.lines.clear();
            self.sel.verts.clear();
        }
        self.refresh_hidden();
        self.set_status(format!("{} line(s) hidden: Alt+H shows them again", self.hidden_idx.len()));
    }

    /// Alt+H: show everything hidden, selected so it is easy to see.
    pub(super) fn show_all(&mut self) {
        if self.hidden_idx.is_empty() {
            return;
        }
        let was: Vec<usize> = self.hidden_idx.iter().copied().collect();
        let before = std::mem::take(&mut self.tabs.current_mut().hidden);
        self.history.record_hidden(&self.text, &before, "Show hidden");
        self.refresh_hidden();
        self.sel.verts.clear();
        self.sel.lines = was.into_iter().collect();
        self.set_status(format!("{} line(s) shown", self.sel.lines.len()));
    }

    /// Draw only the selected lines: hide every other line.
    pub(super) fn draw_selection_only(&mut self) {
        let before = std::mem::take(&mut self.tabs.current_mut().hidden);
        self.hide_selection_as(true, before, "Draw selection only");
    }

    /// Redraw after hiding or showing; the text and its history are untouched.
    fn refresh_hidden(&mut self) {
        let doc = self.doc.clone();
        self.rebuild_from(doc, false);
        self.highlight_cache = None;
    }

    /// Ctrl+/: comment the selected lines out (`0 // `), or back in when
    /// they are all commented out already. One undo step.
    pub(super) fn toggle_comment(&mut self) {
        let mut lines: Vec<usize> = self.sel.lines.iter().copied().filter(|&i| i < self.doc.lines.len()).collect();
        if lines.is_empty() {
            lines = vec![self.cursor_line.min(self.doc.lines.len().saturating_sub(1))];
        }
        lines.sort_unstable();
        let lines: Vec<usize> = lines.into_iter().filter(|&i| !self.doc.lines[i].raw.trim().is_empty()).collect();
        if lines.is_empty() {
            return;
        }
        let out = !lines.iter().all(|&i| commented(&self.doc.lines[i].raw));
        let edits: Vec<ldps_core::model::TextEdit> = lines
            .iter()
            .filter(|&&i| out || commented(&self.doc.lines[i].raw))
            .map(|&i| ldps_core::model::TextEdit::replace(i, toggle_comment_line(self.doc.lines[i].raw.trim_end(), out)))
            .collect();
        let n = edits.len();
        let mut doc = self.doc.clone();
        doc.apply(&edits);
        self.commit_doc(doc, if out { "Comment out" } else { "Comment in" });
        self.sel.lines = lines.into_iter().collect();
        self.set_status(format!("{n} line(s) commented {}", if out { "out" } else { "back in" }));
    }
}

impl App {
    /// Round the selected vertices (and every corner of the selected lines)
    /// wherever they are used, and the selected subfile references, on the
    /// axes ticked in the text bar. One undo step.
    pub(super) fn round_selection(&mut self) {
        let mut verts: std::collections::HashSet<ldps_core::model::Vertex> = self.sel.verts.iter().copied().collect();
        let mut refs = std::collections::HashSet::new();
        for &i in &self.sel.lines {
            match self.doc.lines.get(i).map(|l| &l.kind) {
                Some(Kind::Ref(_)) => {
                    refs.insert(i);
                }
                Some(k) => verts.extend(k.vertices().iter().copied()),
                None => {}
            }
        }
        if verts.is_empty() && refs.is_empty() {
            return self.set_status("Round: select something first (Tools > Round all numbers does the whole file)");
        }
        let (p, axes) = (self.config.precision, self.tools.round_axes);
        let edits = ldps_core::round::round_vertices(&self.doc, &verts, &refs, p, axes);
        if edits.is_empty() {
            return self.set_status(format!("Round: already at {} decimals (matrix {})", p.coords, p.matrix));
        }
        let n = edits.len();
        let mut doc = self.doc.clone();
        doc.apply(&edits);
        // The selected vertices move with the rounding.
        let moved: Vec<_> = self.sel.verts.iter().map(|v| ldps_core::round::round_vertex(v, p.coords, axes)).collect();
        self.commit_doc(doc, "Round");
        self.sel.verts = moved;
        self.set_status(format!("Rounded {n} line(s) to {} decimals", p.coords));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_go_on_and_come_off() {
        assert_eq!(toggle_comment_line("3 16 0 0 0 1 0 0 0 1 0", true), "0 // 3 16 0 0 0 1 0 0 0 1 0");
        assert_eq!(toggle_comment_line("0 // 3 16 0 0 0 1 0 0 0 1 0", false), "3 16 0 0 0 1 0 0 0 1 0");
        assert_eq!(toggle_comment_line("0 //2 24 0 0 0 1 0 0", false), "2 24 0 0 0 1 0 0");
        assert!(commented("  0 // x") && !commented("0 Name: x.dat"));
    }
}
