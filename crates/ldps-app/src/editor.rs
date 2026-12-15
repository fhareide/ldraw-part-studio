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
    /// Two soft colours that take turns from one x y z group to the next, so
    /// the three numbers of a vertex read as one. `None` colours them all as
    /// numbers.
    pub groups: Option<[Color32; 2]>,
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
                groups: Some([Color32::from_rgb(222, 178, 190), Color32::from_rgb(168, 212, 168)]),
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
                groups: Some([Color32::from_rgb(150, 60, 92), Color32::from_rgb(40, 116, 60)]),
            }
        }
    }

    /// The same palette, with or without the x y z group colours.
    pub fn with_groups(mut self, on: bool) -> Palette {
        if !on {
            self.groups = None;
        }
        self
    }
}

const META_WORDS: &[&str] = &[
    "BFC",
    "!LDRAW_ORG",
    "Name:",
    "Author:",
    "!LICENSE",
    "!HISTORY",
    "!CATEGORY",
    "!KEYWORDS",
    "!CMDLINE",
    "!HELP",
    "!COLOUR",
    "FILE",
    "NOFILE",
    "!TEXMAP",
    "!:",
    "!DATA",
];

/// What the highlighter shows besides syntax.
#[derive(Default)]
pub struct Marks {
    /// The worst issue per line, shown as an underline.
    pub issues: HashMap<usize, Severity>,
    /// Per line, a bit per vertex (in line order) whose x y z is highlighted.
    pub verts: HashMap<usize, u8>,
    /// Per line, the colour its colour number stands for, shown as a box behind it.
    pub swatches: Vec<Option<Color32>>,
    /// Behind highlighted vertex values.
    pub vert_bg: Color32,
}

/// Black or white, whichever reads better on `bg`.
fn text_on(bg: Color32) -> Color32 {
    let l = 0.299 * bg.r() as f32 + 0.587 * bg.g() as f32 + 0.114 * bg.b() as f32;
    if l > 140.0 { Color32::BLACK } else { Color32::WHITE }
}

/// How many vertices a line of this type has.
fn vertex_count(ty: Option<&str>) -> usize {
    match ty {
        Some("2") => 2,
        Some("3") => 3,
        Some("4" | "5") => 4,
        _ => 0,
    }
}

/// Colour the text.
#[cfg(test)]
pub fn highlight(text: &str, font: FontId, p: &Palette, marks: &Marks) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (i, line) in text.split_inclusive('\n').enumerate() {
        highlight_line(&mut job, i, line, &font, p, marks);
    }
    job
}

/// Colour one line (`i`, counted from 0), with or without its newline.
fn highlight_line(job: &mut LayoutJob, i: usize, line: &str, font: &FontId, p: &Palette, marks: &Marks) {
    let fmt = |color: Color32, mark: Option<Severity>| {
        let mut f = TextFormat::simple(font.clone(), color);
        match mark {
            Some(Severity::Error) => f.underline = Stroke::new(1.5, p.error),
            Some(Severity::Warning) => f.underline = Stroke::new(1.0, p.warning),
            _ => {}
        }
        f
    };
    {
        let mark = marks.issues.get(&i).copied();
        let vmask = marks.verts.get(&i).copied().unwrap_or(0);
        let swatch = marks.swatches.get(i).copied().flatten();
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
        let nv = vertex_count(ty);
        // Token n is coordinate (n - 2) % 3 of vertex (n - 2) / 3.
        let vert_of = |n: usize| (n >= 2 && n < 2 + nv * 3).then(|| (n - 2) / 3);
        let lit = |n: usize| vert_of(n).is_some_and(|k| vmask & (1 << k) != 0);
        let mut pos = 0;
        for (n, (s, tok)) in tokens.iter().enumerate() {
            if *s > pos {
                let mut f = fmt(p.text, None);
                // The space inside a highlighted x y z is highlighted too.
                if n > 0 && lit(n) && vert_of(n) == vert_of(n - 1) {
                    f.background = marks.vert_bg;
                }
                job.append(&body[pos..*s], 0.0, f);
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
                    // Each x y z group in one colour, taking turns: the
                    // vertices, or for type 1 the position and the matrix rows.
                    _ if n < if ty == Some("1") { 14 } else { 2 + nv * 3 } => p.groups.map_or(p.number, |g| g[(n - 2) / 3 % 2]),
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
            let mut f = fmt(color, mark);
            if lit(n) {
                f.background = marks.vert_bg;
            }
            if n == 1
                && let Some(bg) = swatch
            {
                f.background = bg;
                f.color = text_on(bg);
            }
            job.append(tok, 0.0, f);
            pos = s + tok.len();
        }
        if pos < body.len() {
            job.append(&body[pos..], 0.0, fmt(p.text, None));
        }
        if !nl.is_empty() {
            job.append(nl, 0.0, fmt(p.text, None));
        }
    }
}

/// Laid-out lines, kept between frames, so a change to the text, the marks
/// or the selection lays out only the lines that changed (a file of ten
/// thousand lines takes half a second to lay out from scratch).
#[derive(Default)]
pub struct LineGalleys {
    map: HashMap<u64, (std::sync::Arc<egui::Galley>, u64)>,
    generation: u64,
}

/// The whole text as one galley for the text box, built from cached lines.
/// `style` stands for everything else that changes how lines look (theme,
/// font size, group colours).
pub fn layout_lines(ui: &egui::Ui, cache: &mut LineGalleys, text: &str, font: &FontId, p: &Palette, marks: &Marks, style: u64) -> std::sync::Arc<egui::Galley> {
    use std::hash::{Hash, Hasher};
    cache.generation += 1;
    let generation = cache.generation;
    let mut rows = vec![];
    for (i, body) in text.split('\n').enumerate() {
        let mut h = rustc_hash::FxHasher::default();
        (body, style, marks.issues.get(&i), marks.verts.get(&i), marks.swatches.get(i).copied().flatten()).hash(&mut h);
        if marks.verts.contains_key(&i) {
            marks.vert_bg.hash(&mut h);
        }
        let key = h.finish();
        let g = match cache.map.get_mut(&key) {
            Some((g, used)) => {
                *used = generation;
                g.clone()
            }
            None => {
                let mut job = LayoutJob::default();
                highlight_line(&mut job, i, body, font, p, marks);
                if job.sections.is_empty() {
                    job.append("", 0.0, TextFormat::simple(font.clone(), p.text));
                }
                let g = ui.fonts_mut(|f| f.layout_job(job));
                cache.map.insert(key, (g.clone(), generation));
                g
            }
        };
        rows.push(g);
    }
    // Forget lines no longer in the text, now and then.
    if cache.map.len() > rows.len() * 2 + 2000 {
        cache.map.retain(|_, (_, used)| *used == generation);
    }
    let mut job = LayoutJob::single_section(text.to_string(), TextFormat::simple(font.clone(), p.text));
    job.wrap.max_width = f32::INFINITY;
    std::sync::Arc::new(egui::Galley::concat(std::sync::Arc::new(job), &rows, ui.pixels_per_point()))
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
        let job = highlight(t, FontId::monospace(12.0), &Palette::new(true), &Marks::default());
        assert_eq!(job.text, t);
    }

    #[test]
    fn highlights_vertex_values_and_colour_boxes() {
        let t = "0 x\n2 24 1 2 3 4 5 6\n";
        let marks = Marks {
            verts: [(1, 0b10)].into(),
            swatches: vec![None, Some(Color32::from_rgb(250, 250, 250))],
            vert_bg: Color32::RED,
            ..Default::default()
        };
        let job = highlight(t, FontId::monospace(12.0), &Palette::new(true), &marks);
        assert_eq!(job.text, t);
        let bg = |s: &str| {
            let at = t.find(s).unwrap();
            job.sections.iter().find(|x| x.byte_range.contains(&egui::text::ByteIndex(at))).unwrap().format.background
        };
        // The second vertex "4 5 6", spaces included; not the first.
        assert_eq!(bg("4 5"), Color32::RED);
        assert_eq!(bg(" 5 6"), Color32::RED);
        assert_eq!(bg("1 2"), Color32::TRANSPARENT);
        // A light colour box with dark digits.
        let c = job.sections.iter().find(|x| x.byte_range.start == egui::text::ByteIndex(t.find("24").unwrap())).unwrap();
        assert_eq!(c.format.background, Color32::from_rgb(250, 250, 250));
        assert_eq!(c.format.color, Color32::BLACK);
    }

    #[test]
    fn colours_x_y_z_groups_in_turn() {
        let t = "3 16 10 20 30 11 21 31 12 22 32\n";
        let p = Palette::new(true);
        let g = p.groups.unwrap();
        let job = highlight(t, FontId::monospace(12.0), &p, &Marks::default());
        let colour = |s: &str| {
            let at = t.find(s).unwrap();
            job.sections.iter().find(|x| x.byte_range.start == egui::text::ByteIndex(at)).unwrap().format.color
        };
        assert_eq!([colour("10"), colour("20"), colour("30")], [g[0]; 3]);
        assert_eq!([colour("11"), colour("21"), colour("31")], [g[1]; 3]);
        assert_eq!([colour("12"), colour("22"), colour("32")], [g[0]; 3]);
        let plain = highlight(t, FontId::monospace(12.0), &Palette::new(true).with_groups(false), &Marks::default());
        assert!(plain.sections.iter().all(|x| !g.contains(&x.format.color)));
    }
}
