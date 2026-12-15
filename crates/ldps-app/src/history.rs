//! Undo and redo for every change to the text, whether typed or made in 3D.
//!
//! Snapshots of the whole text are simple and robust; LDraw parts are small
//! enough that this costs little. Bursts of typing are merged into one step.
//! Hiding lines (H) changes no text, so its steps keep the hidden lines as
//! they were instead.

use std::collections::HashSet;
use std::time::{Duration, Instant};

const LIMIT: usize = 500;
const TYPING_MERGE: Duration = Duration::from_millis(1200);

struct Step {
    text: String,
    /// For a hide step: the hidden lines before it. Text steps leave the
    /// hidden lines alone.
    hidden: Option<HashSet<String>>,
    label: String,
    /// When the change was made.
    when: Instant,
}

#[derive(Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// When the last mergeable step was recorded, and its label.
    last_typing: Option<(Instant, String)>,
}

/// Steps that merge with the one before when they come in a quick burst:
/// typing in the editor, and typing in the Header panel's fields.
const MERGED: &[&str] = &["Typing", "Edit header"];

impl History {
    pub fn clear(&mut self) {
        *self = History::default();
    }

    /// Record the text as it was before a change.
    pub fn record(&mut self, before: &str, label: &str) {
        let typing = MERGED.contains(&label);
        let now = Instant::now();
        let merge = typing && self.last_typing.as_ref().is_some_and(|(t, l)| l == label && now - *t < TYPING_MERGE);
        self.last_typing = typing.then(|| (now, label.to_string()));
        self.redo.clear();
        if merge {
            if let Some(s) = self.undo.last_mut() {
                s.when = now;
            }
            return;
        }
        self.push(Step { text: before.to_string(), hidden: None, label: label.to_string(), when: now });
    }

    /// Record the hidden lines as they were before hiding or showing some.
    pub fn record_hidden(&mut self, text: &str, before: &HashSet<String>, label: &str) {
        self.last_typing = None;
        self.redo.clear();
        self.push(Step { text: text.to_string(), hidden: Some(before.clone()), label: label.to_string(), when: Instant::now() });
    }

    fn push(&mut self, step: Step) {
        self.undo.push(step);
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
    }

    /// The text to go back to, given the current text.
    pub fn undo(&mut self, current: &str) -> Option<(String, String)> {
        self.undo_with(current, &HashSet::new()).map(|(t, l, _)| (t, l))
    }

    pub fn redo(&mut self, current: &str) -> Option<(String, String)> {
        self.redo_with(current, &HashSet::new()).map(|(t, l, _)| (t, l))
    }

    /// Undo, given the current text and hidden lines: the text, the label,
    /// and for a hide step the hidden lines to go back to.
    pub fn undo_with(&mut self, current: &str, hidden: &HashSet<String>) -> Option<(String, String, Option<HashSet<String>>)> {
        let step = self.undo.pop()?;
        let now_hidden = step.hidden.as_ref().map(|_| hidden.clone());
        self.redo.push(Step { text: current.to_string(), hidden: now_hidden, label: step.label.clone(), when: step.when });
        self.last_typing = None;
        Some((step.text, step.label, step.hidden))
    }

    pub fn redo_with(&mut self, current: &str, hidden: &HashSet<String>) -> Option<(String, String, Option<HashSet<String>>)> {
        let step = self.redo.pop()?;
        let now_hidden = step.hidden.as_ref().map(|_| hidden.clone());
        self.undo.push(Step { text: current.to_string(), hidden: now_hidden, label: step.label.clone(), when: step.when });
        self.last_typing = None;
        Some((step.text, step.label, step.hidden))
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Labels of the steps that can be undone, oldest first.
    pub fn undo_labels(&self) -> impl DoubleEndedIterator<Item = &str> + ExactSizeIterator {
        self.undo.iter().map(|s| s.label.as_str())
    }

    /// The steps that can be undone, oldest first, with when they were made.
    pub fn undo_steps(&self) -> impl Iterator<Item = (&str, Instant)> {
        self.undo.iter().map(|s| (s.label.as_str(), s.when))
    }

    /// The steps that can be redone, next first, with when they were made.
    pub fn redo_steps(&self) -> impl Iterator<Item = (&str, Instant)> {
        self.redo.iter().rev().map(|s| (s.label.as_str(), s.when))
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|s| s.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|s| s.label.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_round_trip() {
        let mut h = History::default();
        h.record("a", "Move");
        h.record("b", "Delete");
        assert_eq!(h.undo("c").unwrap().0, "b");
        assert_eq!(h.undo("b").unwrap().0, "a");
        assert!(h.undo("a").is_none());
        assert_eq!(h.redo("a").unwrap().0, "b");
        assert_eq!(h.redo("b").unwrap().0, "c");
    }

    #[test]
    fn typing_is_merged() {
        let mut h = History::default();
        h.record("", "Typing");
        h.record("x", "Typing");
        h.record("xy", "Typing");
        assert_eq!(h.undo("xyz").unwrap().0, "");
        assert!(!h.can_undo());
        h.record("a", "Edit header");
        h.record("b", "Typing");
        h.record("c", "Edit header");
        assert_eq!(h.undo_labels().count(), 3);
    }

    #[test]
    fn steps_keep_when_they_were_made_through_undo_and_redo() {
        let mut h = History::default();
        h.record("a", "Move");
        let t = h.undo_steps().next().unwrap().1;
        h.undo("b");
        assert_eq!(h.redo_steps().next(), Some(("Move", t)));
        h.redo("a");
        assert_eq!(h.undo_steps().next(), Some(("Move", t)));
    }
}
