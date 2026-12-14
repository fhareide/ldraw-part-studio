//! LDraw syntax colouring for the text editor.

use eframe::egui;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, Stroke};
use ldps_core::Severity;
use std::collections::HashMap;

pub struct Palette {
    pub text: Color32,
    pub comment: Color32,
    pub meta: Color32,
    pub line_type: Color32,
    pub colour: Color32,
    pub number: Color32,
    pub file: Color32,
    pub error: Color32,
    pub warning: Color32,
}

impl Palette {
    pub fn new(dark: bool) -> Palette {
        if dark {
            Palette {
                text: Color32::from_rgb(220, 220, 220),
                comment: Color32::from_rgb(120, 150, 120),
                meta: Color32::from_rgb(197, 134, 192),
                line_type: Color32::from_rgb(86, 156, 214),
                colour: Color32::from_rgb(220, 170, 90),
                number: Color32::from_rgb(181, 206, 168),
                file: Color32::from_rgb(78, 201, 176),
                error: Color32::from_rgb(244, 71, 71),
                warning: Color32::from_rgb(220, 180, 60),
            }
        } else {
            Palette {
                text: Color32::from_rgb(30, 30, 30),
                comment: Color32::from_rgb(80, 120, 80),
                meta: Color32::from_rgb(140, 40, 150),
                line_type: Color32::from_rgb(20, 80, 200),
                colour: Color32::from_rgb(170, 100, 0),
                number: Color32::from_rgb(40, 100, 40),
                file: Color32::from_rgb(0, 120, 110),
                error: Color32::from_rgb(210, 30, 30),
                warning: Color32::from_rgb(190, 130, 0),
            }
        }
    }
}

const META_WORDS: &[&str] = &[
    "BFC", "!LDRAW_ORG", "Name:", "Author:", "!LICENSE", "!HISTORY", "!CATEGORY", "!KEYWORDS",
    "!CMDLINE", "!HELP", "!COLOUR", "FILE", "NOFILE", "!TEXMAP", "!:", "!DATA",
];

/// Colour the text. `marks` gives the worst issue per line, which is shown
/// as an underline.
pub fn highlight(text: &str, font: FontId, p: &Palette, marks: &HashMap<usize, Severity>) -> LayoutJob {
    let mut job = LayoutJob::default();
    let fmt = |color: Color32, mark: Option<Severity>| {
        let mut f = TextFormat::simple(font.clone(), color);
        match mark {
            Some(Severity::Error) => f.underline = Stroke::new(1.5, p.error),
            Some(Severity::Warning) => f.underline = Stroke::new(1.0, p.warning),
            _ => {}
        }
        f
    };
    for (i, line) in text.split_inclusive('\n').enumerate() {
        let mark = marks.get(&i).copied();
        let body = line.trim_end_matches(['\n', '\r']);
        let nl = &line[body.len()..];
        // Split into whitespace and tokens, keeping everything.
        let mut tokens: Vec<(usize, &str)> = vec![];
        let mut start = None;
        for (k, ch) in body.char_indices() {
            match (ch.is_whitespace(), start) {
                (false, None) => start = Some(k),
                (true, Some(s)) => {
                    tokens.push((s, &body[s..k]));
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(s) = start {
            tokens.push((s, &body[s..]));
        }
        let ty = tokens.first().map(|t| t.1);
        let mut pos = 0;
        for (n, (s, tok)) in tokens.iter().enumerate() {
            if *s > pos {
                job.append(&body[pos..*s], 0.0, fmt(p.text, None));
            }
            let color = match ty {
                Some("0") if n == 0 => p.line_type,
                Some("0") => {
                    let first = tokens.get(1).map(|t| t.1).unwrap_or("");
                    if first.starts_with("//") {
                        p.comment
                    } else if n == 1 && META_WORDS.contains(tok) {
                        p.meta
                    } else if META_WORDS.contains(&first) {
                        p.text
                    } else {
                        p.comment
                    }
                }
                Some("1" | "2" | "3" | "4" | "5") => match n {
                    0 => p.line_type,
                    1 => p.colour,
                    _ if ty == Some("1") && n >= 14 => p.file,
                    _ => p.number,
                },
                _ => p.error,
            };
            // A type 1 file name may contain spaces: colour the rest of the line.
            if ty == Some("1") && n == 14 {
                job.append(&body[*s..], 0.0, fmt(color, mark));
                pos = body.len();
                break;
            }
            job.append(tok, 0.0, fmt(color, mark));
            pos = s + tok.len();
        }
        if pos < body.len() {
            job.append(&body[pos..], 0.0, fmt(p.text, None));
        }
        if !nl.is_empty() {
            job.append(nl, 0.0, fmt(p.text, None));
        }
    }
    job
}

/// Line index (0-based) of a char index.
pub fn line_of_char(text: &str, char_index: usize) -> usize {
    text.chars().take(char_index).filter(|&c| c == '\n').count()
}

/// Char index range covering a whole line (without its newline).
pub fn line_char_range(text: &str, line: usize) -> (usize, usize) {
    let mut start = 0;
    let mut current = 0;
    for (k, c) in text.chars().enumerate() {
        if current == line {
            if c == '\n' {
                return (start, k);
            }
        } else if c == '\n' {
            current += 1;
            start = k + 1;
        }
    }
    let total = text.chars().count();
    if current == line { (start, total) } else { (total, total) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_ranges() {
        let t = "ab\ncde\n\nf";
        assert_eq!(line_char_range(t, 0), (0, 2));
        assert_eq!(line_char_range(t, 1), (3, 6));
        assert_eq!(line_char_range(t, 2), (7, 7));
        assert_eq!(line_char_range(t, 3), (8, 9));
        assert_eq!(line_of_char(t, 4), 1);
    }

    #[test]
    fn highlight_keeps_all_text() {
        let t = "0 BFC CERTIFY CCW\n1 16  0 0 0 1 0 0 0 1 0 0 0 1 my part.dat\n\n4 16 0 0 0 1 0 0 1 1 0 0 1 0";
        let job = highlight(t, FontId::monospace(12.0), &Palette::new(true), &HashMap::new());
        assert_eq!(job.text, t);
    }
}
