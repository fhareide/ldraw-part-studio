//! The 3D view driven like a person would: a headless egui context gets
//! pointer and key events, and the app's own shortcut and view code handles
//! them. Checks select modes, move/rotate/scale, the gizmo and Draw.

use super::*;
use ldps_core::Dec;
use ldps_core::model::Vertex;
use xform::{Lock, Orient, Xform};
use crate::viewport::{ViewResult, look_at_rh, perspective_rh, project};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, pos2};
use glam::{DMat4, DVec3};

const W: f32 = 800.0;
const H: f32 = 600.0;

struct Harness {
    app: App,
    ctx: egui::Context,
    time: f64,
    vp: DMat4,
    eye: DVec3,
    forward: DVec3,
    rect: Rect,
    pointer: Pos2,
    mods: Modifiers,
}

fn part(body: &str) -> String {
    format!("0 Test\n0 Name: test.dat\n0 Author: Test\n0 !LDRAW_ORG Unofficial_Part\n\n0 BFC CERTIFY CCW\n\n{body}")
}

/// A 40 × 40 square face in the XY plane (z = 0), seen from the front.
const SQUARE: &str = "4 16 0 0 0 40 0 0 40 40 0 0 40 0\n";

impl Harness {
    /// Looking along +Z (LDraw's front view: -Y is up), at `target`.
    fn new(body: &str) -> Harness {
        Self::looking(body, DVec3::new(20.0, 20.0, -300.0), DVec3::new(20.0, 20.0, 0.0))
    }

    fn looking(body: &str, eye: DVec3, target: DVec3) -> Harness {
        let mut app = App::bare(Settings::default(), Keymap::default(), None, Dock::default(), None);
        app.set_text(part(body), true);
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(W, H));
        let view = look_at_rh(eye, target, DVec3::NEG_Y);
        let proj = perspective_rh(0.6, (W / H) as f64, 1.0, 10000.0);
        let mut h = Harness {
            app,
            ctx: egui::Context::default(),
            time: 0.0,
            vp: proj * view,
            eye,
            forward: (target - eye).normalize(),
            rect,
            pointer: pos2(5.0, 5.0),
            mods: Modifiers::NONE,
        };
        h.frame(vec![Event::PointerMoved(h.pointer)]);
        h
    }

    /// One frame with these events: shortcuts first, then the 3D view, as the app does.
    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.02;
        let raw = egui::RawInput {
            screen_rect: Some(self.rect),
            time: Some(self.time),
            events: std::iter::once(Event::ModifiersChanged(self.mods)).chain(events).collect(),
            ..Default::default()
        };
        let (vp, eye, forward, rect) = (self.vp, self.eye, self.forward, self.rect);
        let app = &mut self.app;
        let out = self.ctx.run_ui(raw, |ui| {
            app.handle_shortcuts(&ui.ctx().clone());
            let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
            let v = ViewResult { response, rect, view_proj: vp, eye, forward };
            app.view_interaction(ui, &v);
        });
        out.drop_without_applying_deltas();
    }

    fn at(&self, p: [f64; 3]) -> Pos2 {
        let s = project(&self.vp, self.rect, p).expect("in front of the camera");
        assert!(self.rect.contains(s), "{p:?} is off the screen at {s:?}");
        s
    }

    fn hover(&mut self, p: Pos2) {
        self.pointer = p;
        self.frame(vec![Event::PointerMoved(p)]);
    }

    fn button(&mut self, button: PointerButton, pressed: bool) {
        let e = Event::PointerButton { pos: self.pointer, button, pressed, modifiers: self.mods };
        self.frame(vec![e]);
    }

    fn click(&mut self, p: Pos2) {
        self.hover(p);
        self.button(PointerButton::Primary, true);
        self.button(PointerButton::Primary, false);
        self.frame(vec![]);
    }

    fn click_with(&mut self, p: Pos2, mods: Modifiers) {
        self.mods = mods;
        self.click(p);
        self.mods = Modifiers::NONE;
    }

    fn right_click(&mut self) {
        self.button(PointerButton::Secondary, true);
        self.button(PointerButton::Secondary, false);
        self.frame(vec![]);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.hover(from);
        self.button(PointerButton::Primary, true);
        for i in 1..=8 {
            let p = from.lerp(to, i as f32 / 8.0);
            self.pointer = p;
            self.frame(vec![Event::PointerMoved(p)]);
        }
        self.button(PointerButton::Primary, false);
        self.frame(vec![]);
    }

    fn key_with(&mut self, key: Key, mods: Modifiers) {
        self.mods = mods;
        let ev = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: mods };
        let mut events = vec![ev(true)];
        // Typing a digit also sends its text, as a real keyboard does.
        let name = key.name();
        if mods.is_none() && name.len() == 1 && name.chars().all(|c| c.is_ascii_digit()) {
            events.push(Event::Text(name.into()));
        }
        self.frame(events);
        self.frame(vec![ev(false)]);
        self.mods = Modifiers::NONE;
    }

    fn key(&mut self, key: Key) {
        self.key_with(key, Modifiers::NONE);
    }

    fn typed(&mut self, s: &str) {
        self.frame(vec![Event::Text(s.into())]);
    }

    /// The geometry lines of the file (no header, no blanks).
    fn body(&self) -> Vec<String> {
        self.app.text.lines().filter(|l| !l.is_empty() && !l.starts_with('0')).map(|l| l.to_string()).collect()
    }

    fn count(&self, kind: &str) -> usize {
        self.body().iter().filter(|l| l.starts_with(&format!("{kind} "))).count()
    }
}

fn v(x: f64, y: f64, z: f64) -> Vertex {
    let d = |x: f64| Dec::from_f64(x, 3).unwrap();
    Vertex::new(d(x), d(y), d(z))
}

fn mid(a: Pos2, b: Pos2) -> Pos2 {
    a.lerp(b, 0.5)
}

// ------------------------------------------------------------ select modes

#[test]
fn edge_mode_click_selects_both_ends() {
    let mut h = Harness::new(SQUARE);
    h.key(Key::Num2);
    assert_eq!(h.app.tools.mode, tools::EditMode::Edges, "key 2 picks Edge mode");
    let (a, b) = (h.at([0.0, 0.0, 0.0]), h.at([40.0, 0.0, 0.0]));
    h.click(mid(a, b));
    let mut got = h.app.sel.verts.clone();
    got.sort_by(|p, q| p.f().partial_cmp(&q.f()).unwrap());
    assert_eq!(got, vec![v(0.0, 0.0, 0.0), v(40.0, 0.0, 0.0)], "status: {}", h.app.status);
}

#[test]
fn edge_mode_shift_click_adds_and_removes() {
    let mut h = Harness::new(SQUARE);
    h.key(Key::Num2);
    let top = mid(h.at([0.0, 0.0, 0.0]), h.at([40.0, 0.0, 0.0]));
    let right = mid(h.at([40.0, 0.0, 0.0]), h.at([40.0, 40.0, 0.0]));
    h.click(top);
    h.click_with(right, Modifiers::SHIFT);
    assert_eq!(h.app.sel.verts.len(), 3, "two edges sharing a corner: three vertices");
    h.click_with(top, Modifiers::SHIFT);
    let mut got = h.app.sel.verts.clone();
    got.sort_by(|p, q| p.f().partial_cmp(&q.f()).unwrap());
    assert_eq!(got, vec![v(40.0, 0.0, 0.0), v(40.0, 40.0, 0.0)], "the shared corner stays with the other edge");
}

#[test]
fn edge_mode_box_selects_edges_inside() {
    let mut h = Harness::new(SQUARE);
    h.key(Key::Num2);
    // A box round the top edge only.
    let (a, b) = (h.at([0.0, 0.0, 0.0]), h.at([40.0, 0.0, 0.0]));
    h.drag(a + egui::vec2(-10.0, -10.0), b + egui::vec2(10.0, 10.0));
    let mut got = h.app.sel.verts.clone();
    got.sort_by(|p, q| p.f().partial_cmp(&q.f()).unwrap());
    assert_eq!(got, vec![v(0.0, 0.0, 0.0), v(40.0, 0.0, 0.0)]);
}

#[test]
fn number_keys_pick_the_select_modes() {
    let mut h = Harness::new(SQUARE);
    h.key(Key::Num1);
    assert_eq!(h.app.tools.mode, tools::EditMode::Vertices);
    h.key(Key::Num3);
    assert_eq!((h.app.tools.mode, h.app.tools.types), (tools::EditMode::Primitives, tools::T_FACES));
    h.key(Key::Num4);
    assert_eq!(h.app.tools.types, tools::T_LINES);
    h.key(Key::Num5);
    assert_eq!(h.app.tools.types, tools::T_CONDS);
    h.key(Key::Num6);
    assert_eq!(h.app.tools.types, tools::ALL_TYPES);
}

// ------------------------------------------------------------ move, rotate, scale

/// Vertex mode with the square's corner (40, 0, 0) selected.
fn corner_selected() -> Harness {
    let mut h = Harness::new(SQUARE);
    h.key(Key::Num1);
    let p = h.at([40.0, 0.0, 0.0]);
    h.click(p);
    assert_eq!(h.app.sel.verts, vec![v(40.0, 0.0, 0.0)], "status: {}", h.app.status);
    h
}

#[test]
fn g_moves_and_the_selection_follows() {
    let mut h = corner_selected();
    let start = h.at([40.0, 0.0, 0.0]);
    h.key(Key::G);
    assert!(h.app.tools.grab.is_some(), "G starts a move: {}", h.app.status);
    h.hover(h.at([60.0, 20.0, 0.0]));
    assert!(h.body()[0].contains("60 20 0"), "moved while the mouse moves: {:?}", h.body());
    h.click(h.pointer);
    assert!(h.app.tools.grab.is_none());
    assert_eq!(h.app.sel.verts, vec![v(60.0, 20.0, 0.0)], "the selected vertex follows");
    h.app.undo();
    assert!(h.body()[0].contains("40 0 0"), "one undo step: {:?}", h.body());
    let _ = start;
}

#[test]
fn esc_and_right_click_cancel_a_move() {
    let mut h = corner_selected();
    let before = h.app.text.clone();
    h.key(Key::G);
    h.hover(h.at([60.0, 20.0, 0.0]));
    h.key(Key::Escape);
    assert_eq!(h.app.text, before, "Esc puts it back");
    assert!(h.app.tools.grab.is_none());
    h.key(Key::G);
    h.hover(h.at([60.0, 20.0, 0.0]));
    h.right_click();
    assert_eq!(h.app.text, before, "right-click puts it back");
    assert!(h.app.history.undo(&h.app.text).is_none(), "nothing recorded");
}

#[test]
fn x_locks_the_axis_and_cycles() {
    let mut h = corner_selected();
    h.key(Key::G);
    h.key(Key::X);
    assert_eq!(h.app.grab_lock(), Some(Lock::Axis(0, Orient::Global)));
    h.hover(h.at([60.0, 20.0, 0.0]));
    assert!(h.body()[0].contains(" 60 0 0"), "only X moves: {:?}", h.body());
    h.key(Key::X);
    assert_eq!(h.app.grab_lock(), Some(Lock::Axis(0, Orient::Normal)), "again: the second orientation");
    h.key(Key::X);
    assert_eq!(h.app.grab_lock(), None, "a third time: free");
    h.key_with(Key::X, Modifiers::SHIFT);
    assert_eq!(h.app.grab_lock(), Some(Lock::Plane(0, Orient::Global)), "Shift+X: the plane across X");
    h.key(Key::Escape);
}

#[test]
fn typed_number_moves_exactly() {
    let mut h = corner_selected();
    h.key(Key::G);
    h.key(Key::X);
    h.hover(h.at([47.0, 3.0, 0.0]));
    h.typed("25");
    h.key(Key::Enter);
    assert!(h.app.tools.grab.is_none(), "Enter keeps the move");
    assert!(h.body()[0].contains(" 65 0 0"), "moved exactly 25 along X: {:?}", h.body());
}

#[test]
fn s_scales_from_the_middle() {
    let mut h = Harness::new(SQUARE);
    h.key(Key::Num3);
    h.click(h.at([20.0, 20.0, 0.0]));
    assert_eq!(h.app.sel.lines.len(), 1, "the face is selected: {}", h.app.status);
    let c = h.at([20.0, 20.0, 0.0]);
    h.hover(h.at([40.0, 20.0, 0.0]));
    h.key(Key::S);
    // Twice as far from the middle: twice the size.
    h.hover(c + (h.at([40.0, 20.0, 0.0]) - c) * 2.0);
    h.click(h.pointer);
    assert_eq!(h.body()[0], "4 16 -20 -20 0 60 -20 0 60 60 0 -20 60 0");
}

#[test]
fn r_with_z_turns_about_z() {
    let mut h = Harness::new(SQUARE);
    h.key(Key::Num3);
    h.click(h.at([20.0, 20.0, 0.0]));
    let c = h.at([20.0, 20.0, 0.0]);
    h.hover(c + egui::vec2(100.0, 0.0));
    h.key(Key::R);
    h.key(Key::Z);
    h.hover(c + egui::vec2(0.0, 100.0));
    h.click(h.pointer);
    // A quarter turn about the middle keeps the square on itself.
    let corners: std::collections::BTreeSet<String> =
        h.body()[0].split(' ').skip(2).collect::<Vec<_>>().chunks(3).map(|c| c.join(" ")).collect();
    let want: std::collections::BTreeSet<String> = ["0 0 0", "40 0 0", "40 40 0", "0 40 0"].iter().map(|s| s.to_string()).collect();
    assert_eq!(corners, want, "{:?}", h.body());
}

// ------------------------------------------------------------ gizmo

#[test]
fn gizmo_arrow_drag_moves_along_its_axis() {
    let mut h = corner_selected();
    assert_eq!(h.app.tools.gizmo, Some(Xform::Move), "the move gizmo shows by default");
    h.key_with(Key::R, Modifiers::SHIFT);
    assert_eq!(h.app.tools.gizmo, Some(Xform::Rotate), "Shift+R: the rotate gizmo");
    h.key_with(Key::R, Modifiers::SHIFT);
    assert_eq!(h.app.tools.gizmo, None, "again: hidden");
    h.key_with(Key::G, Modifiers::SHIFT);
    assert_eq!(h.app.tools.gizmo, Some(Xform::Move));
    let c = DVec3::new(40.0, 0.0, 0.0);
    let handles = xform::handles(Xform::Move, &h.vp, h.rect, c, glam::DMat3::IDENTITY, h.forward);
    let (_, line) = handles.iter().find(|(hd, _)| hd.kind == Xform::Move && hd.axis == 0).expect("an X arrow");
    let grip = line[line.len() / 2];
    let to = grip + (h.at([60.0, 0.0, 0.0]) - h.at([40.0, 0.0, 0.0])) + egui::vec2(0.0, 30.0);
    h.drag(grip, to);
    assert!(h.app.tools.grab.is_none(), "letting go keeps it");
    assert!(h.body()[0].contains(" 60 0 0"), "moved along X only: {:?} ({})", h.body(), h.app.status);
}

// ------------------------------------------------------------ Draw

#[test]
fn d_toggles_draw_and_select_modes_leave_it() {
    let mut h = Harness::new("");
    h.key(Key::D);
    assert!(h.app.tools.draw.on);
    h.key(Key::Num1);
    assert!(!h.app.tools.draw.on, "a select mode leaves Draw");
    h.key(Key::D);
    h.key(Key::Escape);
    assert!(!h.app.tools.draw.on, "Esc with nothing under way leaves Draw");
}

#[test]
fn draw_chain_then_triangle_then_quad() {
    let mut h = Harness::new("");
    h.key(Key::D);
    // A chain of two edge lines.
    h.click(h.at([0.0, 0.0, 0.0]));
    h.click(h.at([40.0, 0.0, 0.0]));
    h.click(h.at([40.0, 40.0, 0.0]));
    h.key(Key::Enter);
    assert_eq!(h.count("2"), 2, "{:?}", h.body());
    // A triangle from the first line.
    h.click(h.at([0.0, -40.0, 0.0]));
    assert_eq!(h.count("3"), 1, "a triangle from the open edge: {:?} ({})", h.body(), h.app.status);
    // And the next point on its new side makes a flat quad.
    h.click(h.at([40.0, -40.0, 0.0]));
    assert_eq!((h.count("3"), h.count("4")), (0, 1), "the triangle became a quad: {:?} ({})", h.body(), h.app.status);
    // Edge lines on the quad's border, none inside.
    let edges = h.count("2");
    assert!(edges >= 4, "edge lines on the border: {:?}", h.body());
    // Undo one step: back to the triangle.
    h.app.undo();
    assert_eq!((h.count("3"), h.count("4")), (1, 0));
}

#[test]
fn draw_typed_length_along_a_locked_axis() {
    let mut h = Harness::new("");
    h.key(Key::D);
    h.click(h.at([0.0, 0.0, 0.0]));
    h.key(Key::X);
    h.hover(h.at([10.0, 7.0, 0.0]));
    h.typed("35");
    h.key(Key::Enter);
    h.key(Key::Escape);
    assert_eq!(h.body(), vec!["2 24 0 0 0 35 0 0".to_string()], "{}", h.app.status);
}

#[test]
fn draw_drag_extrudes_an_open_edge() {
    let mut h = Harness::new(SQUARE);
    h.key(Key::D);
    let edge = mid(h.at([40.0, 0.0, 0.0]), h.at([40.0, 40.0, 0.0]));
    let to = edge + (h.at([80.0, 0.0, 0.0]) - h.at([40.0, 0.0, 0.0]));
    h.drag(edge, to);
    assert_eq!(h.count("4"), 2, "a second quad pulled out: {:?} ({})", h.body(), h.app.status);
    assert!(h.body().iter().any(|l| l.starts_with("4 16") && l.contains("80 40 0") && l.contains("80 0 0")), "{:?}", h.body());
    // The shared edge between two flat faces has no edge line.
    assert!(!h.body().iter().any(|l| l.starts_with("2 ") && l.contains("40 0 0") && l.contains("40 40 0")), "{:?}", h.body());
}

#[test]
fn draw_shift_click_deletes() {
    let mut h = Harness::new(SQUARE);
    h.key(Key::D);
    h.click_with(h.at([20.0, 20.0, 0.0]), Modifiers::SHIFT);
    assert_eq!(h.count("4"), 0, "{:?} ({})", h.body(), h.app.status);
}

#[test]
fn draw_bridge_joins_two_edges() {
    // Two lines facing each other.
    let mut h = Harness::new("2 24 0 0 0 40 0 0\n2 24 0 40 0 40 40 0\n");
    h.key(Key::D);
    h.hover(h.at([20.0, 0.0, 0.0]));
    h.key(Key::B);
    h.hover(h.at([20.0, 40.0, 0.0]));
    h.key(Key::B);
    assert_eq!(h.count("4"), 1, "a quad between them: {:?} ({})", h.body(), h.app.status);
}

#[test]
fn draw_fill_closes_a_hole() {
    // Three sides of a square as lines: F at one fills the quad.
    let mut h = Harness::new("2 24 0 0 0 40 0 0\n2 24 40 0 0 40 40 0\n2 24 40 40 0 0 40 0\n");
    h.key(Key::D);
    h.hover(h.at([40.0, 20.0, 0.0]));
    h.key(Key::F);
    assert_eq!(h.count("4"), 1, "{:?} ({})", h.body(), h.app.status);
}

#[test]
fn typed_rotate_and_scale() {
    let mut h = Harness::new(SQUARE);
    h.key(Key::Num3);
    h.click(h.at([20.0, 20.0, 0.0]));
    h.hover(h.at([60.0, 20.0, 0.0]));
    h.key(Key::R);
    h.key(Key::Z);
    h.typed("90");
    h.key(Key::Enter);
    let corners: std::collections::BTreeSet<String> =
        h.body()[0].split(' ').skip(2).collect::<Vec<_>>().chunks(3).map(|c| c.join(" ")).collect();
    assert_eq!(corners.len(), 4);
    assert!(corners.contains("0 0 0") && corners.contains("40 40 0"), "a quarter turn lands on itself: {:?}", h.body());
    assert_ne!(h.body()[0], "4 16 0 0 0 40 0 0 40 40 0 0 40 0", "but the corners moved round");
    h.key(Key::S);
    h.typed("0.5");
    h.key(Key::Enter);
    let corners: std::collections::BTreeSet<String> =
        h.body()[0].split(' ').skip(2).collect::<Vec<_>>().chunks(3).map(|c| c.join(" ")).collect();
    assert!(corners.contains("10 10 0") && corners.contains("30 30 0"), "half the size about the middle: {:?}", h.body());
}

#[test]
fn shift_x_keeps_the_move_off_x() {
    let mut h = corner_selected();
    h.key(Key::G);
    h.key_with(Key::X, Modifiers::SHIFT);
    // Locked to the YZ plane: the vertex keeps x = 40 wherever the mouse goes.
    h.hover(h.at([70.0, 20.0, 0.0]));
    h.click(h.pointer);
    let line = &h.body()[0];
    let p: Vec<&str> = line.split(' ').skip(5).take(3).collect();
    assert_eq!(p[0], "40", "x unchanged: {line}");
    assert_eq!(p[1], "20", "y follows the mouse: {line}");
}

#[test]
fn draw_esc_ends_the_chain_then_leaves() {
    let mut h = Harness::new("");
    h.key(Key::D);
    h.click(h.at([0.0, 0.0, 0.0]));
    h.click(h.at([40.0, 0.0, 0.0]));
    h.key(Key::Escape);
    assert!(h.app.tools.draw.on, "the first Esc only ends the line");
    // A click now starts a new chain instead of adding to the old one.
    h.click(h.at([0.0, 80.0, 0.0]));
    h.click(h.at([40.0, 80.0, 0.0]));
    assert_eq!(h.count("2"), 2, "{:?}", h.body());
    h.key(Key::Escape);
    h.key(Key::Escape);
    assert!(!h.app.tools.draw.on, "a second Esc leaves Draw");
}

#[test]
fn draw_triangle_far_from_a_short_edge_starts_a_line() {
    // Far from every edge (more than its length away): a new line, not a stretched triangle.
    let mut h = Harness::new("2 24 0 0 0 10 0 0\n");
    h.key(Key::D);
    h.click(h.at([5.0, 80.0, 0.0]));
    assert_eq!(h.count("3"), 0, "{:?}", h.body());
    assert!(h.app.tools.draw.busy(), "a chain started");
}
