//! Copy, cut and paste in the 3D view, through the system clipboard.
//!
//! egui turns Ctrl+C, Ctrl+X and Ctrl+V into clipboard events, not key
//! presses. When no text field has the keyboard, those events are turned
//! back into key presses, so the [`Copy`](crate::actions::Action::Copy), [`Cut`](crate::actions::Action::Cut)
//! and [`Paste`](crate::actions::Action::Paste) shortcuts (which the user can change) decide what runs.
//! A Paste from a menu asks the window for the clipboard and pastes when it
//! arrives, a frame later.

use super::App;
use eframe::egui;
use ldps_core::clipboard::{copy_text, paste_lines};
use ldps_core::edit::with_inverts;
use ldps_core::model::{Kind, TextEdit, Vertex, format_kind};
use std::collections::{BTreeSet, HashSet};

#[derive(Default)]
pub(super) struct Paste {
    /// What the paste key brought this frame.
    text: Option<String>,
    /// A Paste from a menu asked for the clipboard.
    waiting: bool,
}

impl App {
    /// Turn this frame's clipboard events into key presses (or paste what a
    /// menu asked for). Only called when no text field has the keyboard.
    pub(super) fn clipboard_events(&mut self, ctx: &egui::Context) {
        self.paste.text = None;
        let mut now = None;
        let paste = &mut self.paste;
        ctx.input_mut(|i| {
            i.events.retain_mut(|e| {
                let key = match e {
                    egui::Event::Copy => egui::Key::C,
                    egui::Event::Cut => egui::Key::X,
                    egui::Event::Paste(t) if paste.waiting => {
                        paste.waiting = false;
                        now = Some(std::mem::take(t));
                        return false;
                    }
                    egui::Event::Paste(t) => {
                        paste.text = Some(std::mem::take(t));
                        egui::Key::V
                    }
                    _ => return true,
                };
                *e = egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND };
                true
            })
        });
        if let Some(t) = now {
            self.paste_text(&t);
        }
    }

    /// The lines a copy takes: the selected lines and, in vertex mode, the
    /// lines that use a selected vertex. A subfile brings its INVERTNEXT.
    fn clip_lines(&self) -> BTreeSet<usize> {
        let mut lines = self.target_lines();
        lines.extend(self.sel.lines.iter().copied().filter(|&i| self.doc.lines.get(i).is_some_and(|l| l.kind != Kind::Empty)));
        with_inverts(&self.doc, &lines)
    }

    /// Selected vertices that only subfiles have, as helper vertices.
    fn clip_vertices(&mut self) -> Vec<String> {
        let subs: HashSet<Vertex> = self.sub_vertices().iter().map(|(v, _)| *v).collect();
        self.sel.verts.iter().filter(|v| subs.contains(v)).map(|v| format_kind("", &Kind::Helper([*v])) + "\n").collect()
    }

    pub(super) fn copy_selection(&mut self, ctx: &egui::Context, cut: bool) {
        let lines = self.clip_lines();
        let what = if cut { "Cut" } else { "Copy" };
        // Out of a subfile things can be copied, not cut.
        let mut inner: Vec<String> = if cut { vec![] } else { self.inner_selected().into_iter().flat_map(|(_, l)| l).map(|l| l.raw + "\n").collect() };
        if !cut {
            inner.extend(self.clip_vertices());
        }
        if lines.is_empty() && inner.is_empty() {
            self.status = format!("{what}: select something first");
            return;
        }
        ctx.copy_text(copy_text(&self.doc, &lines) + &inner.concat());
        if cut {
            self.commit_edits(&ldps_core::edit::delete_lines(&lines), "Cut");
            self.sel = Default::default();
        }
        self.status = format!("{what}: {} line(s) on the clipboard", lines.len() + inner.len());
    }

    pub(super) fn paste_action(&mut self, ctx: &egui::Context) {
        match self.paste.text.take() {
            Some(t) => self.paste_text(&t),
            None => {
                self.paste.waiting = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            }
        }
    }

    /// Put pasted text in after the selection (or at the end) as one undo
    /// step, and select it.
    pub(super) fn paste_text(&mut self, text: &str) {
        let Some(lines) = paste_lines(text) else {
            self.status = "Paste: the clipboard holds no LDraw lines".into();
            return;
        };
        let at = self.clip_lines().last().map_or(self.doc.lines.len(), |&i| i + 1);
        let n = lines.len();
        self.commit_edits(&[TextEdit { line: at, remove: 0, insert: lines }], "Paste");
        self.sel.lines = (at..at + n).filter(|&i| self.doc.lines.get(i).is_some_and(|l| l.kind != Kind::Empty)).collect();
        self.sel.verts.clear();
        self.status = format!("Paste: {n} line(s)");
    }
}
