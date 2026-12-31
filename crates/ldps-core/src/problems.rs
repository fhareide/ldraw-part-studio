//! Working with the list of problems: grouping them by type, finding the one
//! to quick-fix at a line, and describing them as text for the clipboard.

use crate::check::{Issue, Severity};
use crate::model::Document;

/// The problems of one type (one check code).
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub code: &'static str,
    /// The worst severity in the group.
    pub severity: Severity,
    /// Indices into the issue list, in list order.
    pub issues: Vec<usize>,
    /// How many of them have a fix.
    pub fixable: usize,
}

/// Group the problems at `shown` (indices into `issues`) by code, the worst
/// groups first (errors, then warnings, then info), then by name.
pub fn group_by_code(issues: &[Issue], shown: &[usize]) -> Vec<Group> {
    let mut groups: Vec<Group> = vec![];
    for &i in shown {
        let is = &issues[i];
        match groups.iter_mut().find(|g| g.code == is.code) {
            Some(g) => {
                g.severity = g.severity.max(is.severity);
                g.issues.push(i);
                g.fixable += is.fix.is_some() as usize;
            }
            None => groups.push(Group { code: is.code, severity: is.severity, issues: vec![i], fixable: is.fix.is_some() as usize }),
        }
    }
    groups.sort_by(|a, b| b.severity.cmp(&a.severity).then(a.code.cmp(b.code)));
    groups
}

/// The problem a quick fix at `line` applies: the worst one on that line
/// that has a fix, the first of those in list order.
pub fn quick_fix_at(issues: &[Issue], line: usize) -> Option<usize> {
    (0..issues.len())
        .filter(|&i| issues[i].line == Some(line) && issues[i].fix.is_some())
        .max_by(|&a, &b| issues[a].severity.cmp(&issues[b].severity).then(b.cmp(&a)))
}

/// Every problem with this code, as indices into `issues`.
pub fn similar(issues: &[Issue], code: &str) -> Vec<usize> {
    (0..issues.len()).filter(|&i| issues[i].code == code).collect()
}

/// The lines of these problems, sorted and without repeats; file-level
/// problems have none.
pub fn lines_of(issues: &[Issue], which: &[usize]) -> Vec<usize> {
    let mut v: Vec<usize> = which.iter().filter_map(|&i| issues[i].line).collect();
    v.sort_unstable();
    v.dedup();
    v
}

pub fn severity_word(s: Severity) -> &'static str {
    match s {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Info => "info",
    }
}

/// One problem as text: `line 12: error: message [code]`, then the line's
/// text indented on the next line, and the fix if there is one.
pub fn describe(doc: &Document, is: &Issue) -> String {
    let loc = is.line.map_or("file".to_string(), |l| format!("line {}", l + 1));
    let mut s = format!("{loc}: {}: {} [{}]", severity_word(is.severity), is.message, is.code);
    if let Some(l) = is.line.and_then(|l| doc.lines.get(l)) {
        s.push_str("\n    ");
        s.push_str(l.raw.trim_end());
    }
    if let Some(f) = &is.fix {
        s.push_str("\n    fix: ");
        s.push_str(&f.label);
    }
    s
}

/// Several problems as text, one block each.
pub fn describe_all(doc: &Document, issues: &[Issue], which: &[usize]) -> String {
    which.iter().map(|&i| describe(doc, &issues[i])).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::Fix;

    fn issue(line: Option<usize>, severity: Severity, code: &'static str, fix: bool) -> Issue {
        Issue { other: None, at: vec![], line, severity, code, message: format!("{code} here"), fix: fix.then(|| Fix { label: "Fix it".into(), edits: vec![] }) }
    }

    #[test]
    fn groups_come_worst_first_with_counts() {
        let v = vec![
            issue(Some(0), Severity::Info, "precision", true),
            issue(Some(1), Severity::Warning, "bent-quad", false),
            issue(Some(2), Severity::Info, "precision", false),
            issue(Some(3), Severity::Error, "collinear", true),
            issue(Some(4), Severity::Warning, "bent-quad", true),
        ];
        let g = group_by_code(&v, &[0, 1, 2, 3, 4]);
        let codes: Vec<_> = g.iter().map(|g| (g.code, g.issues.len(), g.fixable)).collect();
        assert_eq!(codes, vec![("collinear", 1, 1), ("bent-quad", 2, 1), ("precision", 2, 1)]);
        // Only the shown ones count.
        assert_eq!(group_by_code(&v, &[2]).len(), 1);
        assert_eq!(group_by_code(&v, &[2])[0].issues, vec![2]);
    }

    #[test]
    fn a_group_takes_its_worst_severity() {
        let v = vec![
            issue(Some(0), Severity::Info, "x", false),
            issue(Some(1), Severity::Error, "x", false),
            issue(Some(2), Severity::Warning, "y", false),
        ];
        let g = group_by_code(&v, &[0, 1, 2]);
        assert_eq!((g[0].code, g[0].severity), ("x", Severity::Error));
    }

    #[test]
    fn quick_fix_takes_the_worst_fixable_problem_on_the_line() {
        let v = vec![
            issue(Some(5), Severity::Info, "precision", true),
            issue(Some(5), Severity::Error, "collinear", false),
            issue(Some(5), Severity::Warning, "bent-quad", true),
            issue(Some(6), Severity::Error, "collinear", true),
        ];
        assert_eq!(quick_fix_at(&v, 5), Some(2));
        assert_eq!(quick_fix_at(&v, 6), Some(3));
        assert_eq!(quick_fix_at(&v, 7), None);
        // Same severity: the first in the list.
        let w = vec![issue(Some(1), Severity::Warning, "a", true), issue(Some(1), Severity::Warning, "b", true)];
        assert_eq!(quick_fix_at(&w, 1), Some(0));
    }

    #[test]
    fn similar_and_their_lines() {
        let v = vec![
            issue(Some(3), Severity::Warning, "a", false),
            issue(None, Severity::Warning, "a", false),
            issue(Some(1), Severity::Warning, "a", false),
            issue(Some(1), Severity::Info, "b", false),
        ];
        assert_eq!(similar(&v, "a"), vec![0, 1, 2]);
        assert_eq!(lines_of(&v, &similar(&v, "a")), vec![1, 3]);
    }

    #[test]
    fn description_has_the_line_text_and_the_fix() {
        let doc = Document::parse("0 Test\n4 16 0 0 0 1 0 0 1 1 0 0 1 1\n");
        let is = issue(Some(1), Severity::Warning, "bent-quad", true);
        assert_eq!(describe(&doc, &is), "line 2: warning: bent-quad here [bent-quad]\n    4 16 0 0 0 1 0 0 1 1 0 0 1 1\n    fix: Fix it");
        let f = issue(None, Severity::Error, "encoding", false);
        assert_eq!(describe(&doc, &f), "file: error: encoding here [encoding]");
        assert_eq!(describe_all(&doc, &[is, f], &[1, 0]).lines().count(), 4);
    }
}
