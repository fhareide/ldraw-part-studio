//! The window's side of the live link (`crate::live`): requests from an
//! agent, answered in the frame loop. Input requests become real input
//! events, fed to egui one step a frame (`raw_input_hook`), so a click from
//! an agent takes the same path as one from the mouse; where it lands is
//! worked out from the last frame (the 3D view's camera, the text's layout).

use super::*;
use crate::live::{At, Gesture, LineEdit, Mods, Op, Request};
use egui::{Event, Modifiers, PointerButton, Pos2, Rect};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::mpsc::Sender;

/// Frames to wait after the last input step before answering: the app
/// catches up (a pending click, a rebuild).
const SETTLE: u32 = 3;
/// Frames a line of the text may take to scroll into view.
const SCROLL_TRIES: u32 = 6;

#[derive(Default)]
pub(crate) struct AgentState {
    pub live: Option<crate::live::Live>,
    /// Requests waiting while an input request plays.
    waiting: VecDeque<Request>,
    job: Option<Job>,
    /// From the last frame: the 3D view's camera and rectangle...
    pub(super) view: Option<(glam::DMat4, Rect)>,
    /// ... and the text's layout, where it is drawn, and its visible part.
    pub(super) text: Option<(std::sync::Arc<egui::Galley>, Pos2, Rect)>,
    /// Where the agent's pointer is.
    pointer: Pos2,
    /// Turned on for this run only (`--allow-agents`).
    pub(super) by_flag: bool,
    /// The window's context, to see what is on top at a point.
    ctx: Option<egui::Context>,
}

struct Job {
    steps: VecDeque<Step>,
    reply: Sender<Result<Value, String>>,
    settle: u32,
    tries: u32,
    mods: Modifiers,
}

enum Step {
    Move(At),
    MoveTo(Pos2),
    /// A drag: from where the pointer is to `At`, in steps.
    DragTo(At, PointerButton),
    Button(PointerButton, bool),
    Key(egui::Key, bool),
    Text(String),
    Wheel(f32),
    Mods(Modifiers),
}

fn modifiers(m: Mods) -> Modifiers {
    Modifiers { alt: m.alt, ctrl: m.ctrl, shift: m.shift, mac_cmd: false, command: m.ctrl }
}

fn button(name: &str) -> Result<PointerButton, String> {
    match name {
        "left" | "" => Ok(PointerButton::Primary),
        "right" => Ok(PointerButton::Secondary),
        "middle" => Ok(PointerButton::Middle),
        b => Err(format!("no button {b}: left, right or middle")),
    }
}

fn steps(gestures: Vec<Gesture>) -> Result<VecDeque<Step>, String> {
    let mut out = VecDeque::new();
    for g in gestures {
        match g {
            Gesture::Click { at, button: b, mods, double } => {
                let b = button(&b)?;
                out.push_back(Step::Mods(modifiers(mods)));
                out.push_back(Step::Move(at));
                for _ in 0..if double { 2 } else { 1 } {
                    out.push_back(Step::Button(b, true));
                    out.push_back(Step::Button(b, false));
                }
                out.push_back(Step::Mods(Modifiers::NONE));
            }
            Gesture::Drag { from, to, button: b, mods } => {
                let b = button(&b)?;
                out.push_back(Step::Mods(modifiers(mods)));
                out.push_back(Step::Move(from));
                out.push_back(Step::Button(b, true));
                out.push_back(Step::DragTo(to, b));
                out.push_back(Step::Mods(Modifiers::NONE));
            }
            Gesture::Hover { at } => out.push_back(Step::Move(at)),
            Gesture::Scroll { at, lines } => {
                out.push_back(Step::Move(at));
                out.push_back(Step::Wheel(lines));
            }
            Gesture::Key { key, mods, repeat } => {
                let k = egui::Key::from_name(&key).ok_or_else(|| format!("no key {key}"))?;
                out.push_back(Step::Mods(modifiers(mods)));
                for _ in 0..repeat {
                    out.push_back(Step::Key(k, true));
                    out.push_back(Step::Key(k, false));
                }
                out.push_back(Step::Mods(Modifiers::NONE));
            }
            Gesture::Type { text } => out.push_back(Step::Text(text)),
        }
    }
    Ok(out)
}

/// What a place in the text or 3D resolved to.
enum Place {
    At(Pos2),
    /// Not on screen yet: scrolled towards it, try again next frame.
    Later,
}

impl App {
    /// Lets agents in or shuts them out, to match the setting (or the flag).
    pub(super) fn set_live(&mut self, ctx: &egui::Context, on: bool) {
        if !on {
            self.agent.live = None;
        } else if self.agent.live.is_none() {
            let ctx = ctx.clone();
            match crate::live::Live::start(move || ctx.request_repaint()) {
                Ok(l) => self.agent.live = Some(l),
                Err(e) => self.set_status(format!("Could not let agents in: {e}")),
            }
        }
    }

    /// Agents connected now (the status bar shows it).
    pub(super) fn agents_connected(&self) -> Option<usize> {
        self.agent.live.as_ref().map(|l| l.connected())
    }

    /// Takes the requests that came in, once a frame, after the frame.
    pub(super) fn agent_frame(&mut self, ctx: &egui::Context) {
        if self.agent.ctx.is_none() {
            self.agent.ctx = Some(ctx.clone());
        }
        let Some(live) = &self.agent.live else { return };
        while let Ok(r) = live.requests.try_recv() {
            self.agent.waiting.push_back(r);
        }
        if let Some(job) = &mut self.agent.job {
            ctx.request_repaint();
            if job.steps.is_empty() {
                if job.settle > 0 {
                    job.settle -= 1;
                } else {
                    let job = self.agent.job.take().unwrap();
                    let _ = job.reply.send(Ok(self.agent_status()));
                }
            }
            return;
        }
        while self.agent.job.is_none()
            && let Some(r) = self.agent.waiting.pop_front()
        {
            self.agent_request(ctx, r);
        }
    }

    /// Feeds the next input step to egui (`eframe::App::raw_input_hook`).
    pub(crate) fn agent_input(&mut self, raw: &mut egui::RawInput) {
        let Some(mut job) = self.agent.job.take() else { return };
        // While the agent's input plays, the real mouse does not move the
        // pointer between its press and release.
        raw.events.retain(|e| {
            !matches!(e, Event::PointerMoved(_) | Event::MouseMoved(_) | Event::PointerButton { .. } | Event::PointerGone | Event::MouseWheel { .. })
        });
        let mut error = None;
        let stepped = !job.steps.is_empty();
        if let Some(step) = job.steps.pop_front() {
            match step {
                Step::Mods(m) => {
                    job.mods = m;
                    raw.events.push(Event::ModifiersChanged(m));
                }
                Step::Move(at) => match self.place(&at) {
                    Ok(Place::At(p)) => {
                        job.tries = 0;
                        self.agent.pointer = p;
                        raw.events.push(Event::PointerMoved(p));
                    }
                    Ok(Place::Later) if job.tries < SCROLL_TRIES => {
                        job.tries += 1;
                        job.steps.push_front(Step::Move(at));
                    }
                    Ok(Place::Later) => error = Some("the line did not scroll into view".to_string()),
                    Err(e) => error = Some(e),
                },
                Step::MoveTo(p) => {
                    self.agent.pointer = p;
                    raw.events.push(Event::PointerMoved(p));
                }
                Step::DragTo(at, b) => match self.place(&at) {
                    Ok(Place::At(to)) => {
                        let from = self.agent.pointer;
                        for i in (1..=8).rev() {
                            job.steps.push_front(Step::MoveTo(from.lerp(to, i as f32 / 8.0)));
                        }
                        // After the moves: let go.
                        let at = job.steps.iter().position(|s| !matches!(s, Step::MoveTo(_))).unwrap_or(job.steps.len());
                        job.steps.insert(at, Step::Button(b, false));
                    }
                    Ok(Place::Later) => error = Some("a drag can only end on a line already on screen".to_string()),
                    Err(e) => error = Some(e),
                },
                Step::Button(button, pressed) => {
                    raw.events.push(Event::PointerButton { pos: self.agent.pointer, button, pressed, modifiers: job.mods });
                }
                Step::Key(key, pressed) => {
                    raw.events.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: job.mods });
                    // A typed character also comes as text, as from a keyboard.
                    let name = key.name();
                    if pressed && !job.mods.ctrl && !job.mods.alt && name.len() == 1 {
                        let c = if job.mods.shift { name.to_string() } else { name.to_lowercase() };
                        if c.chars().all(|c| c.is_ascii_alphanumeric()) {
                            raw.events.push(Event::Text(c));
                        }
                    }
                }
                Step::Text(t) => raw.events.push(Event::Text(t)),
                Step::Wheel(lines) => raw.events.push(Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, -lines),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: job.mods,
                }),
            }
        }
        match error {
            Some(e) => {
                raw.events.push(Event::ModifiersChanged(Modifiers::NONE));
                let _ = job.reply.send(Err(e));
            }
            None => {
                // The last step went in: a few frames to settle, then the answer.
                if stepped && job.steps.is_empty() {
                    job.settle = SETTLE;
                }
                self.agent.job = Some(job);
            }
        }
    }

    /// Where a place is on screen now.
    fn place(&mut self, at: &At) -> Result<Place, String> {
        let given = [at.world.is_some(), at.screen.is_some(), at.line.is_some()].iter().filter(|x| **x).count();
        if given != 1 {
            return Err("give one of world, screen or line".into());
        }
        if let Some([x, y]) = at.screen {
            return Ok(Place::At(Pos2::new(x, y)));
        }
        if let Some(mut p) = at.world {
            if at.part
                && let Some(i) = self.mesh.active_instance
            {
                p = self.mesh.instances[i].xf.inverse().ok_or("the copy is flat: no way back to its coordinates")?.apply(p);
            }
            let (vp, rect) = self.agent.view.ok_or("the 3D view is not shown")?;
            let s = crate::viewport::project(&vp, rect, p).ok_or(format!("{p:?} is behind the camera"))?;
            if !rect.shrink(2.0).contains(s) {
                return Err(format!("{p:?} is outside the 3D view (at {s:?}, the view is {rect:?})"));
            }
            // A panel or menu floating over the view there would take the click.
            if let Some(ctx) = &self.agent.ctx
                && ctx.layer_id_at(s).is_some_and(|l| l.order != egui::Order::Background)
            {
                return Err(format!("{p:?} is under a panel over the 3D view (at {s:?}); turn the view, or click it by `screen` on purpose"));
            }
            return Ok(Place::At(s));
        }
        let line = at.line.unwrap_or(1).max(1) - 1;
        let row = self.row_of(line, at.file.as_deref())?;
        let (galley, pos, clip) = self.agent.text.clone().ok_or("the text is not shown")?;
        let r = galley.rows.get(row).ok_or("past the end of the text")?;
        let rect = r.rect().translate(pos.to_vec2());
        if rect.top() < clip.top() || rect.bottom() > clip.bottom() {
            self.scroll_row = Some(row);
            return Ok(Place::Later);
        }
        let col = at.column.unwrap_or(1).max(1) - 1;
        let x = r.glyphs.get(col).map_or(rect.left() + 1.0, |g| pos.x + r.pos.x + g.pos.x + 1.0);
        if x > clip.right() {
            return Err("that column is off the side of the text".into());
        }
        Ok(Place::At(Pos2::new(x.max(clip.left() + 1.0), rect.center().y)))
    }

    /// The editor's row of a line: of the file being edited, or of the
    /// unfolded subfile or hosting part named `file`.
    fn row_of(&mut self, line: usize, file: Option<&str>) -> Result<usize, String> {
        let view = self.inline_view();
        let names = self.seg_names(view.as_ref());
        let Some(v) = view else {
            return match file {
                Some(f) if !same_name(f, &names[0]) => Err(format!("{f} is not shown in the text")),
                _ => Ok(line),
            };
        };
        let seg = v
            .segs
            .iter()
            .zip(&names)
            .filter(|(s, n)| match file {
                None => s.tab.is_none(),
                Some(f) => same_name(f, n),
            })
            .map(|(s, _)| s)
            .find(|s| line >= s.first_line && line < s.first_line + s.rows)
            .ok_or_else(|| format!("line {} of {} is not shown in the text", line + 1, file.unwrap_or("the file being edited")))?;
        Ok(seg.first_row + line - seg.first_line)
    }

    /// The name of the file each segment of the view shows (or of the one
    /// file, with nothing unfolded).
    fn seg_names(&self, view: Option<&super::inline::View>) -> Vec<String> {
        let own = self.tabs.current().ref_name.clone().unwrap_or_else(|| self.file_name());
        let Some(v) = view else { return vec![own] };
        v.segs
            .iter()
            .map(|s| match s.tab {
                None => own.clone(),
                Some(t) => self.tabs.index_of(t).map_or_else(String::new, |i| {
                    let tab = &self.tabs.list[i];
                    tab.ref_name.clone().filter(|_| tab.root.is_some()).unwrap_or_else(|| self.tab_title(i))
                }),
            })
            .collect()
    }

    fn agent_request(&mut self, ctx: &egui::Context, r: Request) {
        let answer = match r.op {
            Op::Input { gestures } => match steps(gestures) {
                Ok(mut steps) => {
                    // Keys and typing go where the agent's pointer was, even if
                    // the real mouse moved since.
                    if self.agent.pointer != Pos2::ZERO && !matches!(steps.front(), Some(Step::Move(_))) {
                        steps.push_front(Step::MoveTo(self.agent.pointer));
                    }
                    self.agent.job = Some(Job { steps, reply: r.reply, settle: 0, tries: 0, mods: Modifiers::NONE });
                    ctx.request_repaint();
                    return;
                }
                Err(e) => Err(e),
            },
            Op::Picture { area, max_width } => return self.agent_picture(ctx, &area, max_width, r.reply),
            Op::Status => Ok(self.agent_status()),
            Op::Text { from, to } => Ok(self.agent_text(from, to)),
            Op::Problems { selected_only } => Ok(self.agent_problems(selected_only)),
            Op::History => Ok(self.agent_history()),
            Op::Select { lines, vertices, add } => self.agent_select(lines, vertices, add),
            Op::SetMode { mode, inline_edit, xray } => self.agent_mode(ctx, mode, inline_edit, xray),
            Op::EditLines { edits, label } => self.agent_edit(edits, &label),
            Op::Undo { redo } => self.agent_undo(redo),
            Op::Open { file } => self.agent_open(&file),
            Op::Save { file, replace } => self.agent_save(file, replace),
        };
        let _ = r.reply.send(answer);
    }

    pub(super) fn agent_status(&mut self) -> Value {
        let tabs: Vec<Value> = (0..self.tabs.list.len())
            .filter(|&i| !self.tabs.list[i].in_background)
            .map(|i| {
                let t = &self.tabs.list[i];
                json!({
                    "title": self.tab_title(i),
                    "path": self.tab_path(i).map(|p| p.display().to_string()),
                    "active": i == self.tabs.active,
                    "unsaved": self.tab_dirty(i),
                    "subfile_of": t.root.and_then(|r| self.tabs.index_of(r)).map(|r| self.tab_title(r)),
                    "library_locked": t.locked,
                })
            })
            .collect();
        let view = self.inline_view();
        let names = self.seg_names(view.as_ref());
        let unfolded: Vec<Value> = view
            .iter()
            .flat_map(|v| v.segs.iter().zip(&names))
            .filter(|(s, _)| s.block)
            .map(|(s, n)| json!({"file": n, "at_line": s.ref_line + 1, "lines": s.rows}))
            .collect();
        let hosted = self.hosted().map(|(i, _)| self.tab_title(i));
        let mode = match self.tools.mode {
            tools::EditMode::Vertices => "vertices".to_string(),
            tools::EditMode::Edges => "edges".to_string(),
            tools::EditMode::Primitives => match self.tools.types {
                tools::T_FACES => "faces".into(),
                tools::T_LINES => "lines".into(),
                tools::T_CONDS => "conditional lines".into(),
                tools::T_REFS => "subfiles".into(),
                _ => "everything".into(),
            },
        };
        let lines: Vec<Value> = self
            .sel
            .lines
            .iter()
            .take(60)
            .map(|&l| json!({"line": l + 1, "text": self.doc.lines.get(l).map(|x| x.raw.trim().to_string())}))
            .collect();
        let verts: Vec<[f64; 3]> = self.sel.verts.iter().take(60).map(|v| v.f()).collect();
        let errors = self.issues.iter().filter(|i| i.severity == Severity::Error).count();
        let warnings = self.issues.iter().filter(|i| i.severity == Severity::Warning).count();
        json!({
            "editing": self.tabs.current().ref_name.clone().unwrap_or_else(|| self.file_name()),
            "path": self.path.as_ref().map(|p| p.display().to_string()),
            "in_part": self.context_title(),
            "editing_in_place_in": hosted,
            "tabs": tabs,
            "unfolded": unfolded,
            "mode": mode,
            "inline_edit": self.settings.inline_edit,
            "xray": self.settings.xray,
            "moving": self.tools.grab.is_some(),
            "drawing": self.tools.draw.on,
            "selection": {"lines": self.sel.lines.len(), "vertices": self.sel.verts.len(), "inside_subfiles": self.inner_count(), "selected_lines": lines, "selected_vertices": verts},
            "unfolded_lines_lit": self.inline_focus.as_ref().map(|(_, l)| l.iter().map(|x| x + 1).collect::<Vec<_>>()),
            "cursor_line": self.cursor_line + 1,
            "lines": self.doc.lines.len(),
            "unsaved": self.dirty(),
            "status_line": self.status,
            "problems": {"errors": errors, "warnings": warnings},
            "view_3d": self.agent.view.map(|(_, r)| [r.min.x, r.min.y, r.max.x, r.max.y]),
            // The 3D view draws in the edited subfile's coordinates; this is
            // where that copy sits in the part (row-major 3x4).
            "copy_in_part": self.mesh.active_instance.map(|i| self.mesh.instances[i].xf.0),
        })
    }

    fn agent_text(&mut self, from: usize, to: usize) -> Value {
        let view = self.inline_view();
        let names = self.seg_names(view.as_ref());
        let shown = view.as_ref().map_or(self.text.as_str(), |v| v.text.as_str()).to_string();
        let rows: Vec<&str> = shown.split('\n').collect();
        let out: Vec<Value> = (from.max(1) - 1..to.min(rows.len()))
            .map(|r| {
                let (file, line) = match &view {
                    Some(v) => v
                        .segs
                        .iter()
                        .zip(&names)
                        .find(|(s, _)| r >= s.first_row && r < s.first_row + s.rows)
                        .map_or((names[0].clone(), r), |(s, n)| (n.clone(), s.first_line + r - s.first_row)),
                    None => (names[0].clone(), r),
                };
                json!({"row": r + 1, "file": file, "line": line + 1, "text": rows[r]})
            })
            .collect();
        json!({"rows": rows.len(), "text": out})
    }

    fn agent_problems(&mut self, selected_only: bool) -> Value {
        let keep = self.panes.problems_all;
        self.panes.problems_all = !selected_only;
        let (shown, ..) = self.problem_rows();
        self.panes.problems_all = keep;
        let list: Vec<Value> = shown
            .iter()
            .take(300)
            .map(|&i| {
                let is = &self.issues[i];
                json!({"severity": format!("{:?}", is.severity).to_lowercase(), "line": is.line.map(|l| l + 1), "message": is.message, "code": is.code, "fix": is.fix.as_ref().map(|f| f.label.clone())})
            })
            .collect();
        json!({"count": shown.len(), "problems": list})
    }

    fn agent_history(&self) -> Value {
        let undo: Vec<&str> = self.history.undo_steps().map(|(l, _)| l).collect();
        let redo: Vec<&str> = self.history.redo_steps().map(|(l, _)| l).collect();
        json!({"done": undo, "can_redo": redo})
    }

    fn agent_select(&mut self, lines: Vec<usize>, vertices: Vec<[f64; 3]>, add: bool) -> Result<Value, String> {
        let n = self.doc.lines.len();
        if let Some(l) = lines.iter().find(|&&l| l == 0 || l > n) {
            return Err(format!("no line {l}: the file has {n}"));
        }
        if !add {
            self.sel = Default::default();
        }
        self.sel.lines.extend(lines.iter().map(|l| l - 1));
        for v in vertices {
            let places = self.building().coords.max(6);
            let d = |x: f64| ldps_core::Dec::from_f64(x, places).ok_or("not a number");
            let mut v = ldps_core::model::Vertex::new(d(v[0])?, d(v[1])?, d(v[2])?);
            // Given with fewer decimals than it has: the one that is there.
            if !self.vertices().contains(&v) {
                let near = |x: &ldps_core::model::Vertex| (0..3).all(|k| (x.f()[k] - v.f()[k]).abs() < 1e-4);
                let there = self.vertices().iter().find(|x| near(x)).copied();
                if let Some(x) = there.or_else(|| self.sub_vertices().iter().map(|(x, _)| *x).find(|x| near(x))) {
                    v = x;
                }
            }
            if !self.sel.verts.contains(&v) {
                self.sel.verts.push(v);
            }
        }
        self.inline_focus = None;
        Ok(self.agent_status())
    }

    fn agent_mode(
        &mut self,
        ctx: &egui::Context,
        mode: Option<String>,
        inline_edit: Option<bool>,
        xray: Option<bool>,
    ) -> Result<Value, String> {
        if let Some(m) = mode {
            let a = match m.as_str() {
                "vertices" => Action::ModeVertices,
                "edges" => Action::ModeEdges,
                "faces" => Action::SelectFaces,
                "lines" => Action::SelectLines,
                "everything" => Action::ModePrimitives,
                m => return Err(format!("no mode {m}: vertices, edges, faces, lines or everything")),
            };
            self.run(ctx, a);
        }
        if let Some(on) = inline_edit
            && on != self.settings.inline_edit
        {
            self.run(ctx, Action::ToggleInline);
        }
        if let Some(on) = xray
            && on != self.settings.xray
        {
            self.run(ctx, Action::ToggleXray);
        }
        Ok(self.agent_status())
    }

    fn agent_edit(&mut self, edits: Vec<LineEdit>, label: &str) -> Result<Value, String> {
        if self.tools.grab.is_some() {
            return Err("a move is in progress: finish it first".into());
        }
        let mut lines: Vec<String> = self.text.split('\n').map(str::to_string).collect();
        for e in edits {
            let n = lines.len();
            match e {
                LineEdit::Set { line, text } => {
                    let l = lines.get_mut(line.wrapping_sub(1)).ok_or(format!("no line {line}: the file has {n}"))?;
                    *l = text;
                }
                LineEdit::Insert { after, lines: new } => {
                    if after > n {
                        return Err(format!("no line {after}: the file has {n}"));
                    }
                    lines.splice(after..after, new);
                }
                LineEdit::Delete { line, count } => {
                    if line == 0 || line - 1 + count.max(1) > n {
                        return Err(format!("lines {line} to {} are not all there: the file has {n}", line + count.max(1) - 1));
                    }
                    lines.drain(line - 1..line - 1 + count.max(1));
                }
            }
        }
        if self.tabs.current().locked {
            return Err("this is a library file, locked".into());
        }
        if self.reviewing() {
            return Err("Part Studio is in Review mode, which is for looking: ask the user to switch to Build".into());
        }
        self.commit(lines.join("\n"), &format!("Agent: {label}"));
        Ok(self.agent_status())
    }

    fn agent_undo(&mut self, redo: bool) -> Result<Value, String> {
        let label = if redo { self.history.redo_label() } else { self.history.undo_label() };
        match label {
            Some(l) if l.starts_with("Agent:") => {}
            Some(l) => return Err(format!("the step to {} is the user's ({l}): only your own", if redo { "redo" } else { "undo" })),
            None => return Err(format!("nothing to {}", if redo { "redo" } else { "undo" })),
        }
        if redo {
            self.redo()
        } else {
            self.undo()
        }
        Ok(self.agent_status())
    }

    fn agent_open(&mut self, file: &str) -> Result<Value, String> {
        let p = PathBuf::from(file);
        if !ldps_core::files::is_file(&p) {
            return Err(format!("no file {file}"));
        }
        self.open_in_tab(p);
        Ok(self.agent_status())
    }

    fn agent_save(&mut self, file: Option<String>, replace: bool) -> Result<Value, String> {
        let old = self.path.clone();
        let saved = match file {
            Some(f) => {
                let p = PathBuf::from(&f);
                if p.exists() && !replace && old.as_deref().is_none_or(|o| !tabs::same_file(o, &p)) {
                    return Err(format!("{f} is there already: replace to write over it"));
                }
                self.save_to(p)
            }
            None if old.is_none() => return Err("never saved: give a file".into()),
            None => self.save(false),
        };
        if !saved {
            return Err(self.status.clone());
        }
        self.save_unfolded();
        Ok(self.agent_status())
    }

    /// A screenshot of the window, cut to `area`, made smaller to fit
    /// `max_width`, as a PNG: answered from the screenshot's own thread.
    fn agent_picture(&mut self, ctx: &egui::Context, area: &str, max_width: u32, reply: Sender<Result<Value, String>>) {
        let rect = match area {
            "window" => None,
            "view" => match self.agent.view {
                Some((_, r)) => Some(r),
                None => return drop(reply.send(Err("the 3D view is not shown".into()))),
            },
            "text" => match &self.agent.text {
                Some((_, _, clip)) => Some(*clip),
                None => return drop(reply.send(Err("the text is not shown".into()))),
            },
            a => return drop(reply.send(Err(format!("no area {a}: window, view or text")))),
        };
        let ppp = ctx.pixels_per_point();
        let area = area.to_string();
        ctx.request_screenshot(move |image| {
            let _ = reply.send(picture(&image, rect, ppp, max_width).map(
                |(png, w, h, r)| json!({"png": png, "width": w, "height": h, "area": area, "rect": [r.min.x, r.min.y, r.max.x, r.max.y]}),
            ));
        });
        ctx.request_repaint();
    }
}

fn same_name(a: &str, b: &str) -> bool {
    let n = |s: &str| s.replace('\\', "/").to_ascii_lowercase();
    n(a) == n(b) || n(b).ends_with(&format!("/{}", n(a)))
}

/// The PNG (base64), its size, and the rectangle (points) it shows.
fn picture(image: &egui::ColorImage, rect: Option<Rect>, ppp: f32, max_width: u32) -> Result<(String, u32, u32, Rect), String> {
    use base64::Engine;
    let [w, h] = image.resolution();
    let full = Rect::from_min_size(Pos2::ZERO, egui::vec2(w as f32 / ppp, h as f32 / ppp));
    let r = rect.unwrap_or(full).intersect(full);
    let (x0, y0) = ((r.min.x * ppp).round() as usize, (r.min.y * ppp).round() as usize);
    let (x1, y1) = (((r.max.x * ppp).round() as usize).min(w), ((r.max.y * ppp).round() as usize).min(h));
    if x1 <= x0 || y1 <= y0 {
        return Err("nothing to show there".into());
    }
    let mut out = image::RgbaImage::new((x1 - x0) as u32, (y1 - y0) as u32);
    for y in y0..y1 {
        for x in x0..x1 {
            let c = image.pixels()[y * w + x];
            out.put_pixel((x - x0) as u32, (y - y0) as u32, image::Rgba([c.r(), c.g(), c.b(), 255]));
        }
    }
    let out = if out.width() > max_width {
        let nh = (out.height() as f64 * max_width as f64 / out.width() as f64).round().max(1.0) as u32;
        image::imageops::resize(&out, max_width, nh, image::imageops::FilterType::Triangle)
    } else {
        out
    };
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(out.clone())
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok((base64::engine::general_purpose::STANDARD.encode(png), out.width(), out.height(), r))
}
