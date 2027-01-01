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
use std::collections::BTreeSet;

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
    /// The last text the app put on the clipboard.
    copied: Option<String>,
    /// Where the last frame drew circles (vertex dots, for one).
    circles: Vec<Pos2>,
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
            copied: None,
            circles: vec![],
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
        // As the real view: the mesh placed in the scene (a copy edited in place).
        let m = self.app.viewport.model;
        let (vp, rect) = (self.vp * m, self.rect);
        let (eye, forward) = (m.inverse().transform_point3(self.eye), m.inverse().transform_vector3(self.forward).normalize());
        let app = &mut self.app;
        let out = self.ctx.run_ui(raw, |ui| {
            app.handle_shortcuts(&ui.ctx().clone());
            let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
            let v = ViewResult { response, rect, view_proj: vp, eye, forward };
            app.view_interaction(ui, &v);
        });
        self.circles = out.shapes.iter().filter_map(|s| if let egui::Shape::Circle(c) = &s.shape { Some(c.center) } else { None }).collect();
        for c in &out.platform_output.commands {
            if let egui::OutputCommand::CopyText(t) = c {
                self.copied = Some(t.clone());
            }
        }
        out.drop_without_applying_deltas();
    }

    /// Where a point of the mesh (the file being edited) is on screen.
    fn at(&self, p: [f64; 3]) -> Pos2 {
        let s = project(&(self.vp * self.app.viewport.model), self.rect, p).expect("in front of the camera");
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
    /// Every face line selected (primitives mode).
    fn select_faces(&mut self) {
        let faces = (0..self.app.doc.lines.len())
            .filter(|&i| matches!(self.app.doc.lines[i].kind, ldps_core::model::Kind::Tri(_) | ldps_core::model::Kind::Quad(_)));
        self.app.sel.lines = faces.collect();
    }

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
    h.app.run(&h.ctx.clone(), Action::GizmoMove); // Shift+G is Select similar now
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
fn draw_free_triangle_then_quad_and_no_lines() {
    let mut h = Harness::new("");
    h.key(Key::D);
    // Away from edges: three clicks are a triangle's corners.
    h.click(h.at([0.0, 0.0, 0.0]));
    h.click(h.at([40.0, 0.0, 0.0]));
    assert_eq!(h.body().len(), 0, "nothing until the third corner: {:?}", h.body());
    h.click(h.at([40.0, 40.0, 0.0]));
    assert_eq!(h.count("3"), 1, "{:?} ({})", h.body(), h.app.status);
    // The next point beside its new side makes a flat quad.
    h.click(h.at([0.0, 40.0, 0.0]));
    assert_eq!((h.count("3"), h.count("4")), (0, 1), "the triangle became a quad: {:?} ({})", h.body(), h.app.status);
    // Faces only.
    assert_eq!((h.count("2"), h.count("5")), (0, 0), "{:?}", h.body());
    // Undo one step: back to the triangle.
    h.app.undo();
    assert_eq!((h.count("3"), h.count("4")), (1, 0));
}

#[test]
fn draw_from_an_edge_line_makes_a_triangle() {
    let mut h = Harness::new("2 24 0 0 0 40 0 0\n");
    h.key(Key::D);
    h.click(h.at([20.0, -40.0, 0.0]));
    assert_eq!(h.count("3"), 1, "a triangle from the open edge: {:?} ({})", h.body(), h.app.status);
    assert_eq!(h.count("2"), 1, "the line stays, nothing added: {:?}", h.body());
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
    h.click(h.at([0.0, 40.0, 0.0]));
    assert_eq!(h.count("3"), 1, "{:?} ({})", h.body(), h.app.status);
    assert!(h.body()[0].contains(" 35 0 0"), "the second corner 35 along X: {:?}", h.body());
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
    // Draw makes faces only: no edge lines anywhere.
    assert_eq!(h.count("2"), 0, "{:?}", h.body());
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
fn draw_esc_drops_the_corners_then_leaves() {
    let mut h = Harness::new("");
    h.key(Key::D);
    h.click(h.at([0.0, 0.0, 0.0]));
    h.click(h.at([40.0, 0.0, 0.0]));
    h.key(Key::Escape);
    assert!(h.app.tools.draw.on && !h.app.tools.draw.busy(), "the first Esc only drops the corners");
    // A new triangle starts fresh.
    for p in [[0.0, 50.0, 0.0], [40.0, 50.0, 0.0], [0.0, 80.0, 0.0]] {
        h.click(h.at(p));
    }
    assert_eq!(h.count("3"), 1, "{:?}", h.body());
    assert!(!h.body()[0].contains("40 0 0"), "{:?}", h.body());
    h.key(Key::Escape);
    assert!(!h.app.tools.draw.on, "a second Esc leaves Draw");
}

#[test]
fn draw_triangle_far_from_a_short_edge_starts_a_free_face() {
    // Far from every edge (more than its length away): a new face's corner, not a stretched triangle.
    let mut h = Harness::new("2 24 0 0 0 10 0 0\n");
    h.key(Key::D);
    h.click(h.at([5.0, 80.0, 0.0]));
    assert_eq!(h.count("3"), 0, "{:?}", h.body());
    assert!(h.app.tools.draw.busy(), "a free face started");
}

/// Every character in the app's string literals can be drawn: no boxes for
/// missing glyphs (egui 0.38 only loads its emoji fonts with a feature).
#[test]
fn every_character_in_the_interface_has_a_glyph() {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    let ctx = egui::Context::default();
    ctx.run_ui(egui::RawInput::default(), |_| {}).drop_without_applying_deltas();
    let mut files = vec![];
    walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    let mut missing = vec![];
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        for (n, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            // The characters inside string literals on this line.
            let mut inside = false;
            let mut prev = ' ';
            for c in line.chars() {
                if c == '"' && prev != '\\' {
                    inside = !inside;
                } else if inside && !c.is_ascii() && c != '\u{fe0f}' {
                    let ok = ctx.fonts_mut(|fonts| fonts.has_glyph(&egui::FontId::proportional(14.0), c));
                    if !ok {
                        missing.push(format!("{c} (U+{:04X}) at {}:{}", c as u32, f.file_name().unwrap().to_string_lossy(), n + 1));
                    }
                }
                prev = c;
            }
        }
    }
    assert!(missing.is_empty(), "no glyph for:\n{}", missing.join("\n"));
}

#[test]
fn s_with_an_axis_flattens_at_the_middle_and_stops_there() {
    // A slanted quad's bottom edge: two vertices at different heights.
    let mut h = Harness::new("4 16 0 0 0 40 10 0 40 40 0 0 40 0\n");
    h.key(Key::Num1);
    h.click(h.at([0.0, 0.0, 0.0]));
    h.click_with(h.at([40.0, 10.0, 0.0]), Modifiers::SHIFT);
    assert_eq!(h.app.sel.verts.len(), 2, "{}", h.app.status);
    let c = h.at([20.0, 5.0, 0.0]);
    h.hover(c + egui::vec2(0.0, 100.0));
    h.key(Key::S);
    h.key(Key::Y);
    // Right onto the middle: scale 0, both at the middle's height.
    h.hover(c);
    assert!(h.app.status.starts_with("Scale 0.000"), "{}", h.app.status);
    // On past the middle: still 0, not growing again or turning over.
    h.hover(c - egui::vec2(0.0, 100.0));
    assert!(h.app.status.starts_with("Scale 0.000"), "{}", h.app.status);
    h.click(h.pointer);
    assert_eq!(h.body()[0], "4 16 0 5 0 40 5 0 40 40 0 0 40 0");
}

#[test]
fn emulated_numpad_changes_views_like_blender() {
    let mut h = Harness::new(SQUARE);
    // Off: the top-row 1 is the vertex select mode, not a view.
    h.app.viewport.camera.yaw = 0.3;
    h.key(Key::Num1);
    assert_eq!(h.app.tools.mode, EditMode::Vertices);
    assert!((h.app.viewport.camera.yaw - 0.3).abs() < 1e-9);

    h.app.settings.emulate_numpad = true;
    h.app.tools.mode = EditMode::Primitives;
    let deg = |r: f64| r.to_degrees().round();
    h.key(Key::Num1);
    let c = h.app.viewport.camera;
    assert_eq!((deg(c.yaw), deg(c.pitch)), (0.0, 0.0), "front");
    assert!(c.ortho, "an axis view is orthographic");
    assert_eq!(h.app.tools.mode, EditMode::Primitives, "the select mode stays");

    h.key_with(Key::Num7, Modifiers::COMMAND);
    let c = h.app.viewport.camera;
    assert_eq!(deg(c.pitch), -90.0, "Ctrl+7 is the bottom");

    h.key(Key::Num3);
    assert_eq!(deg(h.app.viewport.camera.yaw), 90.0, "right");
    h.key(Key::Num9);
    assert_eq!(deg(h.app.viewport.camera.yaw), 270.0, "9: the other side");

    // Orbiting a step leaves the axis view's orthographic.
    h.key(Key::Num8);
    let c = h.app.viewport.camera;
    assert_eq!(deg(c.pitch), 15.0);
    assert!(!c.ortho);
    h.key(Key::Num5);
    assert!(h.app.viewport.camera.ortho, "5 toggles");
}

#[test]
fn alt_snaps_to_the_nearest_axis_view() {
    use crate::viewport::snap_to_axis_view;
    let deg = |(y, p): (f64, f64)| (y.to_degrees().round(), p.to_degrees().round());
    assert_eq!(deg(snap_to_axis_view(0.2, 0.3)), (0.0, 0.0));
    assert_eq!(deg(snap_to_axis_view(1.3, -0.2)), (90.0, 0.0));
    assert_eq!(deg(snap_to_axis_view(-2.0, 1.0)), (-90.0, 90.0));
    assert_eq!(deg(snap_to_axis_view(3.0, -1.2)), (180.0, -90.0));
}

/// 4 × 2 quads, 10 apart, in the XY plane, seen from the front.
fn quad_grid() -> String {
    let mut s = String::new();
    for x in 0..4 {
        for y in 0..2 {
            let (x0, x1, y0, y1) = (x * 10, x * 10 + 10, y * 10, y * 10 + 10);
            s += &format!("4 16 {x0} {y0} 0 {x1} {y0} 0 {x1} {y1} 0 {x0} {y1} 0\n");
        }
    }
    s
}

fn picked(h: &Harness) -> BTreeSet<(i64, i64)> {
    h.app.sel.verts.iter().map(|v| (v.f()[0].round() as i64, v.f()[1].round() as i64)).collect()
}

#[test]
fn double_click_selects_the_edge_loop_and_alt_ctrl_the_ring() {
    let mut h = Harness::new(&quad_grid());
    h.app.tools.mode = EditMode::Edges;
    let p = h.at([15.0, 10.0, 0.0]);
    h.click(p);
    h.click(p);
    let row: BTreeSet<(i64, i64)> = (0..5).map(|k| (k * 10, 10)).collect();
    assert_eq!(picked(&h), row, "the whole middle row");

    // Alt+click does the same; Ctrl+Alt+click the ring across it.
    h.app.sel = Selection::default();
    h.click_with(h.at([5.0, 10.0, 0.0]), Modifiers::ALT);
    assert_eq!(picked(&h), row);
    h.click_with(h.at([10.0, 5.0, 0.0]), Modifiers::ALT | Modifiers::COMMAND);
    let ring: BTreeSet<(i64, i64)> = (0..5).flat_map(|k| [(k * 10, 0), (k * 10, 10)]).collect();
    assert_eq!(picked(&h), ring, "the upright edges of the bottom row");
}

#[test]
fn ctrl_click_selects_the_shortest_path_and_shift_click_toggles() {
    let mut h = Harness::new(&quad_grid());
    h.app.tools.mode = EditMode::Vertices;
    h.click(h.at([0.0, 0.0, 0.0]));
    h.click_with(h.at([40.0, 0.0, 0.0]), Modifiers::COMMAND);
    assert_eq!(picked(&h).len(), 5, "along the bottom");
    // (Not the middle one: the move gizmo sits on it.)
    h.click_with(h.at([10.0, 0.0, 0.0]), Modifiers::SHIFT);
    assert_eq!(picked(&h).len(), 4, "Shift+click takes one off again");
}

#[test]
fn select_similar_coplanar_more_and_less() {
    // The grid, plus a face bent back from its right side.
    let body = quad_grid() + "4 16 40 0 0 40 0 10 40 10 10 40 10 0\n";
    let mut h = Harness::new(&body);
    h.key(Key::Num3); // faces
    h.click(h.at([5.0, 5.0, 0.0]));
    assert_eq!(h.app.sel.lines.len(), 1);
    h.app.run(&h.ctx.clone(), Action::SimilarCoplanar);
    assert_eq!(h.app.sel.lines.len(), 8, "the grid, not the bent face");

    h.app.tools.mode = EditMode::Vertices;
    h.app.sel = Selection::default();
    h.click(h.at([20.0, 10.0, 0.0]));
    h.app.run(&h.ctx.clone(), Action::SelectMore);
    assert_eq!(picked(&h).len(), 9);
    // Less keeps what touches nothing unselected: the grid's top and bottom
    // edges have nothing beyond them (as in Blender).
    h.app.run(&h.ctx.clone(), Action::SelectLess);
    assert_eq!(picked(&h), [(20, 0), (20, 10), (20, 20)].into());
}

#[test]
fn draw_click_on_an_edge_splits_it_and_starts_a_face() {
    // The square with an edge line along its right side.
    let mut h = Harness::new(&format!("{SQUARE}2 24 40 0 0 40 40 0\n"));
    h.key(Key::D);
    h.click(h.at([40.0, 20.0, 0.0]));
    assert_eq!((h.count("3"), h.count("4")), (1, 1), "a triangle and a quad: {:?} ({})", h.body(), h.app.status);
    assert_eq!(h.count("2"), 2, "the edge line split too: {:?}", h.body());
    assert!(h.app.tools.draw.busy(), "a face starts from the new vertex");
    h.click(h.at([80.0, 20.0, 0.0]));
    h.click(h.at([80.0, 60.0, 0.0]));
    assert!(h.body().iter().any(|l| l.starts_with("3 16") && l.contains("40 20 0") && l.contains("80 60 0")), "{:?}", h.body());
    assert_eq!(h.count("2"), 2, "no new lines: {:?}", h.body());
    // One step each: undo the triangle, then the split.
    h.app.undo();
    h.app.undo();
    assert_eq!(h.body(), vec!["4 16 0 0 0 40 0 0 40 40 0 0 40 0".to_string(), "2 24 40 0 0 40 40 0".to_string()]);
}

#[test]
fn draw_starts_from_selected_vertices_like_add() {
    let mut h = Harness::new(SQUARE);
    h.key(Key::Num1);
    h.app.sel.verts = vec![v(40.0, 0.0, 0.0), v(40.0, 40.0, 0.0)];
    h.key(Key::D);
    assert!(h.app.tools.draw.busy(), "{}", h.app.status);
    h.click(h.at([80.0, 20.0, 0.0]));
    assert_eq!(h.count("3"), 1, "{:?} ({})", h.body(), h.app.status);
    assert!(h.app.tools.add_last.is_some(), "the adjust box has it");
}

#[test]
fn draw_alt_click_locks_an_edge_as_the_base() {
    // The square and, far off, a lone edge line.
    let mut h = Harness::new(&format!("{SQUARE}2 24 100 0 0 100 40 0\n"));
    h.key(Key::D);
    h.click_with(h.at([0.0, 20.0, 0.0]), Modifiers::ALT);
    assert!(h.app.status.contains("locked"), "{}", h.app.status);
    // A click on the far line's end: the triangle still builds on the locked edge.
    h.click(h.at([100.0, 0.0, 0.0]));
    let tri: Vec<String> = h.body().into_iter().filter(|l| l.starts_with('3')).collect();
    assert_eq!(tri.len(), 1, "{:?} ({})", h.body(), h.app.status);
    assert!(tri[0].contains("0 0 0") && tri[0].contains("0 40 0") && tri[0].contains("100 0 0"), "{tri:?}");
    assert!(!h.app.status.contains("locked"));
}

// ------------------------------------------------------------ extrude, bevel

#[test]
fn e_extrudes_the_selected_face_along_its_normal() {
    let mut h = Harness::new(SQUARE);
    h.key(Key::Num3);
    h.select_faces();
    h.hover(h.at([20.0, 20.0, 0.0]));
    h.key(Key::E);
    assert!(h.app.tools.grab.is_some(), "{}", h.app.status);
    h.typed("10");
    h.key(Key::Enter);
    assert_eq!(h.count("4"), 5, "the face and four sides: {:?} ({})", h.body(), h.app.status);
    assert!(h.body().iter().any(|l| l.contains("40 40 10") && l.contains("0 0 10")), "the face moved out: {:?}", h.body());
    assert_eq!(h.count("2"), 0, "no lines made: {:?}", h.body());
    // The moved face is selected; one undo puts it back.
    assert_eq!(h.app.sel.lines.len(), 1);
    h.app.undo();
    assert_eq!(h.body(), vec![SQUARE.trim().to_string()]);
}

#[test]
fn alt_e_extrudes_faces_each_on_its_own() {
    let mut h = Harness::new("4 16 0 0 0 40 0 0 40 40 0 0 40 0\n4 16 40 0 0 80 0 0 80 40 0 40 40 0\n");
    h.key(Key::Num3);
    h.select_faces();
    h.hover(h.at([20.0, 20.0, 0.0]));
    h.key_with(Key::E, Modifiers::ALT);
    h.typed("5");
    h.key(Key::Enter);
    // Two tops and four sides each: the shared edge gets a wall from both.
    assert_eq!(h.count("4"), 10, "{:?} ({})", h.body(), h.app.status);
}

#[test]
fn ctrl_b_bevels_an_edge_between_two_faces() {
    // A floor and a wall meeting along x = 40.
    let mut h = Harness::new("4 16 0 0 0 40 0 0 40 40 0 0 40 0\n4 16 40 0 0 40 0 -40 40 40 -40 40 40 0\n2 24 40 0 0 40 40 0\n");
    h.key(Key::Num2);
    h.app.sel.verts = vec![v(40.0, 0.0, 0.0), v(40.0, 40.0, 0.0)];
    h.hover(h.at([20.0, 20.0, 0.0]));
    h.key_with(Key::B, Modifiers::COMMAND);
    assert!(h.app.tools.bevel.run.is_some(), "{}", h.app.status);
    h.typed("5");
    h.key(Key::Enter);
    assert!(h.app.tools.bevel.run.is_none());
    assert_eq!(h.count("4"), 3, "two faces and the bevel between: {:?} ({})", h.body(), h.app.status);
    assert!(h.body().iter().any(|l| l.contains("35 0 0") && l.contains("35 40 0")), "the floor is 5 shorter: {:?}", h.body());
    assert_eq!(h.count("2"), 0, "the edge line went with the edge: {:?}", h.body());
    h.app.undo();
    assert_eq!(h.count("4"), 2);
}

#[test]
fn bevel_wheel_sets_segments_and_esc_cancels() {
    let body = "4 16 0 0 0 40 0 0 40 40 0 0 40 0\n4 16 40 0 0 40 0 -40 40 40 -40 40 40 0\n";
    let mut h = Harness::new(body);
    h.key(Key::Num2);
    h.app.sel.verts = vec![v(40.0, 0.0, 0.0), v(40.0, 40.0, 0.0)];
    h.hover(h.at([20.0, 20.0, 0.0]));
    h.key_with(Key::B, Modifiers::COMMAND);
    for _ in 0..3 {
        h.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, 1.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: Modifiers::NONE }]);
    }
    h.typed("4");
    h.frame(vec![]);
    assert_eq!(h.app.tools.bevel.run.as_ref().map(|r| r.opts.segments), Some(4));
    assert_eq!(h.count("4"), 2 + 4, "four strips: {:?}", h.body());
    h.key(Key::Escape);
    assert_eq!(h.body(), body.lines().map(String::from).collect::<Vec<_>>());
}

#[test]
fn bevel_s_then_a_number_sets_the_segments() {
    let mut h = Harness::new("4 16 0 0 0 40 0 0 40 40 0 0 40 0\n4 16 40 0 0 40 0 -40 40 40 -40 40 40 0\n");
    h.key(Key::Num2);
    h.app.sel.verts = vec![v(40.0, 0.0, 0.0), v(40.0, 40.0, 0.0)];
    h.hover(h.at([20.0, 20.0, 0.0]));
    h.key_with(Key::B, Modifiers::COMMAND);
    h.typed("3");
    h.key(Key::S);
    h.typed("2");
    h.frame(vec![]);
    let o = h.app.tools.bevel.run.as_ref().unwrap().opts;
    assert_eq!((o.width, o.segments), (3.0, 2));
    h.key(Key::Enter);
    assert_eq!(h.count("4"), 2 + 2, "{:?}", h.body());
}

#[test]
fn tab_edits_subfiles_in_place() {
    use crate::actions::Action;
    assert_eq!(Action::ToggleInline.default_shortcut().unwrap().logical_key, Key::Tab);
    assert_eq!(Action::Extrude.default_shortcut().unwrap().logical_key, Key::E);
}

// ------------------------------------------------------------ Add (Shift+A)

fn add(h: &mut Harness, a: Action) {
    let ctx = h.ctx.clone();
    h.app.run(&ctx, a);
    h.frame(vec![]);
}

#[test]
fn shift_a_opens_the_add_menu() {
    let mut h = Harness::new("");
    h.hover(h.at([10.0, 10.0, 0.0]));
    h.key_with(Key::A, Modifiers::SHIFT);
    assert!(h.app.tools.add_menu.is_some());
}

#[test]
fn add_triangle_by_clicks_faces_the_camera_and_stays_on() {
    let mut h = Harness::new("");
    add(&mut h, Action::AddTriangle);
    for p in [[0.0, 0.0, 0.0], [40.0, 0.0, 0.0], [0.0, 40.0, 0.0]] {
        h.click(h.at(p));
    }
    assert_eq!(h.count("3"), 1, "{:?} ({})", h.body(), h.app.status);
    // Seen from -Z: the normal points at the camera.
    let t = h.app.doc.lines.iter().find_map(|l| match l.kind {
        ldps_core::model::Kind::Tri(v) => Some(v.map(|x| DVec3::from(x.f()))),
        _ => None,
    });
    let t = t.unwrap();
    assert!((t[1] - t[0]).cross(t[2] - t[0]).dot(h.eye - t[0]) > 0.0, "faces the camera");
    // Still adding: three more clicks, a second triangle.
    for p in [[60.0, 0.0, 0.0], [80.0, 0.0, 0.0], [60.0, 20.0, 0.0]] {
        h.click(h.at(p));
    }
    assert_eq!(h.count("3"), 2);
    h.app.undo();
    assert_eq!(h.count("3"), 1, "one undo step per item");
    h.key(Key::Escape);
    assert!(!h.app.tools.draw.on && h.app.tools.draw.add.is_none());
}

#[test]
fn add_uses_the_selection_first_then_clicks() {
    let mut h = Harness::new(SQUARE);
    h.key(Key::Num1);
    h.app.sel.verts = vec![v(40.0, 0.0, 0.0), v(40.0, 40.0, 0.0)];
    add(&mut h, Action::AddQuad);
    h.click(h.at([80.0, 40.0, 0.0]));
    h.click(h.at([80.0, 0.0, 0.0]));
    assert_eq!(h.count("4"), 2, "{:?} ({})", h.body(), h.app.status);
    assert!(h.body().iter().any(|l| l.starts_with("4 16") && l.contains("80 40 0") && l.contains("40 0 0")), "{:?}", h.body());
}

#[test]
fn add_line_chains_and_uses_edge_colour() {
    let mut h = Harness::new("");
    add(&mut h, Action::AddLine);
    for p in [[0.0, 0.0, 0.0], [40.0, 0.0, 0.0], [40.0, 40.0, 0.0]] {
        h.click(h.at(p));
    }
    assert_eq!(h.body(), vec!["2 24 0 0 0 40 0 0".to_string(), "2 24 40 0 0 40 40 0".to_string()], "{}", h.app.status);
}

#[test]
fn add_vertex_writes_an_lpe_helper_that_can_be_picked_and_removed() {
    let mut h = Harness::new("");
    // With nothing selected, the first one goes on the 3D cursor.
    h.app.cursor3d = [20.0, 20.0, 0.0];
    add(&mut h, Action::AddVertex);
    let helpers = |h: &Harness| h.app.text.lines().filter(|l| l.starts_with("0 !LPE VERTEX")).count();
    assert!(h.app.text.contains("\n0 !LPE VERTEX 20 20 0"), "{}", h.app.status);
    h.key(Key::Escape);
    // Picked in vertex mode, and a triangle can be built on it (the helper stays).
    h.key(Key::Num1);
    h.click(h.at([20.0, 20.0, 0.0]));
    assert_eq!(h.app.sel.verts, vec![v(20.0, 20.0, 0.0)], "{}", h.app.status);
    add(&mut h, Action::AddTriangle);
    h.click(h.at([60.0, 20.0, 0.0]));
    h.click(h.at([20.0, 60.0, 0.0]));
    assert_eq!((helpers(&h), h.count("3")), (1, 1), "{:?}", h.body());
    h.key(Key::Escape);
    add(&mut h, Action::RemoveHelpers);
    assert_eq!(helpers(&h), 0);
    assert_eq!(h.count("3"), 1);
}

#[test]
fn add_conditional_line_takes_control_points_from_the_faces() {
    // A floor and a wall meeting along x = 40.
    let mut h = Harness::new("4 16 0 0 0 40 0 0 40 40 0 0 40 0\n4 16 40 0 0 40 0 -40 40 40 -40 40 40 0\n");
    h.key(Key::Num1);
    h.app.sel.verts = vec![v(40.0, 0.0, 0.0), v(40.0, 40.0, 0.0)];
    add(&mut h, Action::AddCond);
    let cond: Vec<String> = h.body().into_iter().filter(|l| l.starts_with("5 ")).collect();
    assert_eq!(cond.len(), 1, "{:?} ({})", h.body(), h.app.status);
    assert!(cond[0].starts_with("5 24 40 0 0 40 40 0 "), "{cond:?}");
    // A corner of each face off the edge: (0, 40, 0) on the floor, (40, 0, -40) on the wall.
    assert!(cond[0].ends_with("0 40 0 40 0 -40"), "{cond:?}");
}

#[test]
fn add_conditional_line_off_a_fold_asks_for_control_points() {
    let mut h = Harness::new("");
    add(&mut h, Action::AddCond);
    for p in [[0.0, 0.0, 0.0], [40.0, 0.0, 0.0]] {
        h.click(h.at(p));
    }
    assert_eq!(h.count("5"), 0, "{}", h.app.status);
    for p in [[20.0, 20.0, 0.0], [20.0, -20.0, 0.0]] {
        h.click(h.at(p));
    }
    assert_eq!(h.body(), vec!["5 24 0 0 0 40 0 0 20 20 0 20 -20 0".to_string()]);
}

/// Two segments of a minifig head's front, one of them cut by its print into
/// triangles that meet a little off its plane.
const HEAD: &str = "4 16 -4.9751 4 -12.0107 0 4 -13 0 17 -13 -4.9751 17 -12.0107\n\
    3 16 0 4 -13 4.9751 4 -12.0107 2.51 10 -12.62\n3 16 4.9751 4 -12.0107 4.9751 17 -12.0107 2.51 10 -12.62\n\
    3 16 4.9751 17 -12.0107 0 17 -13 2.51 10 -12.62\n3 16 0 17 -13 0 4 -13 2.51 10 -12.62\n";

#[test]
fn edger_on_a_head_file_keeps_to_the_heads_own_folds() {
    let mut h = Harness::new(HEAD);
    h.app.geo.edger.flat_deg = 0.01;
    h.app.geo.edger.boundary = false;
    // By its shape in a file with no name yet (issue 11), or by its name.
    for path in [None, Some("/none/3626bp99.dat".into())] {
        h.app.path = path;
        add(&mut h, Action::Edger);
        assert_eq!(h.count("5"), 1, "{}", h.app.status);
        h.app.undo();
    }
    add(&mut h, Action::Edger);
    assert!(h.body().contains(&"5 24 0 4 -13 0 17 -13 -4.9751 4 -12.0107 4.9751 4 -12.0107".to_string()), "{:?}", h.body());
    // Off in the adjust box: as on any other part.
    h.app.geo.edger.head = false;
    h.app.adjust_last_tool();
    assert_eq!(h.count("5"), 5, "{}", h.app.status);
}

#[test]
fn head_lines_alone_adds_no_edge_lines_and_undoes_in_one_step() {
    let mut h = Harness::new(HEAD);
    add(&mut h, Action::HeadLines);
    assert_eq!((h.count("2"), h.count("5")), (0, 1), "{}", h.app.status);
    add(&mut h, Action::HeadLines);
    assert_eq!(h.count("5"), 1);
    assert!(h.app.status.contains("none missing"), "{}", h.app.status);
    h.app.undo();
    assert_eq!(h.count("5"), 0);
}

#[test]
fn new_faces_take_the_current_colour() {
    let mut h = Harness::new("");
    h.app.tools.new_colour = 4;
    add(&mut h, Action::AddTriangle);
    for p in [[0.0, 0.0, 0.0], [40.0, 0.0, 0.0], [0.0, 40.0, 0.0]] {
        h.click(h.at(p));
    }
    assert!(h.body()[0].starts_with("3 4 "), "{:?}", h.body());
    h.key(Key::Escape);
    // Draw too.
    h.key(Key::D);
    h.click(h.at([0.0, -40.0, 0.0]));
    assert!(h.body().iter().all(|l| l.starts_with("3 4 ")), "{:?}", h.body());
}

/// The boxes of the Colours panel's row "In this part", from the left: the
/// place of each, found by what a click there says.
fn click_used_colour(h: &mut Harness, nth: usize) {
    let ctx = egui::Context::default();
    settings_ui::install_fonts(&ctx);
    let frame = |h: &mut Harness, events: Vec<Event>| {
        h.time += 0.02;
        let raw = egui::RawInput { screen_rect: Some(h.rect), time: Some(h.time), events, ..Default::default() };
        let mut row = Rect::NOTHING;
        ctx.run_ui(raw, |ui| {
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(10.0, 10.0), egui::vec2(300.0, 500.0))));
            let pick = h.app.colours_used_row(&mut ui);
            h.app.pick_colour(pick);
            row = ui.min_rect();
        })
        .drop_without_applying_deltas();
        row
    };
    let row = frame(h, vec![]);
    let p = pos2(10.0 + 11.0 + 25.0 * nth as f32, row.bottom() - 6.0 - 4.0 - 11.0);
    let press = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    frame(h, vec![Event::PointerMoved(p)]);
    frame(h, vec![press(true)]);
    frame(h, vec![press(false)]);
}

#[test]
fn the_colours_of_the_part_are_one_click_away() {
    let body = "3 4 0 0 0 40 0 0 0 40 0\n3 16 0 0 0 40 0 0 0 -40 0\n3 4 9 0 0 40 0 0 0 40 9\n1 1 0 0 0 1 0 0 0 1 0 0 0 1 a.dat\n2 24 0 0 0 40 0 0\n3 0x2FF0000 0 0 0 40 0 0 0 40 5\n";
    let mut h = Harness::new(body);
    // By number; 24 and direct colours are left out.
    assert_eq!(tools::colours_used(h.app.doc.lines.iter()), [(1, 1), (4, 2), (16, 1)]);
    // Nothing selected: the colour for new faces.
    click_used_colour(&mut h, 1);
    assert_eq!(h.app.tools.new_colour, 4);
    // Faces selected: they get it, and the row follows the file.
    h.select_faces();
    click_used_colour(&mut h, 0);
    assert!(h.body().iter().filter(|l| l.starts_with('3')).all(|l| l.starts_with("3 1 ")), "{:?}", h.body());
    assert_eq!(tools::colours_used(h.app.doc.lines.iter()), [(1, 5)]);
    assert_eq!(h.app.tools.new_colour, 4, "only the selection changed");
}

#[test]
fn take_colour_from_the_selection() {
    let mut h = Harness::new("4 4 0 0 0 40 0 0 40 40 0 0 40 0\n3 1 0 50 0 40 50 0 0 90 0\n3 4 0 50 5 40 50 5 0 90 5\n2 24 0 0 0 40 0 0\n");
    let before = h.body();
    let n = h.app.doc.lines.len() - 4;
    let first = h.app.doc.lines.iter().position(|l| l.kind.is_geometry()).unwrap();
    assert!(first <= n);
    // Nothing selected: nothing happens.
    h.key(Key::C);
    assert_eq!(h.app.tools.new_colour, 16);
    h.app.sel.lines = [first + 1].into();
    h.key(Key::C);
    assert_eq!(h.app.tools.new_colour, 1, "{}", h.app.status);
    // Several: the most used one. The edge line does not count.
    h.app.sel.lines = (first..first + 4).collect();
    h.key(Key::C);
    assert_eq!(h.app.tools.new_colour, 4, "{}", h.app.status);
    assert!(h.app.status.contains("most used of 2"), "{}", h.app.status);
    // Only an edge line: 24 is no colour for a face.
    h.app.sel.lines = [first + 3].into();
    h.key(Key::C);
    assert_eq!(h.app.tools.new_colour, 4);
    assert_eq!(h.body(), before, "the file stays as it is");
}

#[test]
fn take_colour_from_a_face_inside_a_subfile() {
    let mut h = with_floor("take");
    h.click(h.at([10.0, 30.0, 5.0]));
    assert_eq!(h.app.inner_count(), 1);
    h.key(Key::C);
    assert_eq!(h.app.tools.new_colour, 2, "16 in the subfile is the colour of its line");
}

#[test]
fn bent_and_crossed_quads() {
    use super::add::quad_or_triangles;
    // Crossed: reordered into one quad.
    let (f, note) = quad_or_triangles([v(0.0, 0.0, 0.0), v(10.0, 10.0, 0.0), v(10.0, 0.0, 0.0), v(0.0, 10.0, 0.0)]).unwrap();
    assert_eq!((f.len(), f[0].len()), (1, 4));
    assert!(note.is_some());
    // Bent: two triangles.
    let (f, _) = quad_or_triangles([v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0), v(10.0, 10.0, 5.0), v(0.0, 10.0, 0.0)]).unwrap();
    assert_eq!(f.len(), 2);
    // In a line: nothing.
    assert!(quad_or_triangles([v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(2.0, 0.0, 0.0), v(3.0, 0.0, 0.0)]).is_none());
}

// ------------------------------------------------------------ symmetry split

#[test]
fn symmetry_split_cuts_at_the_middle_and_stays_in_the_part() {
    // Symmetric about x = 20: a quad across the middle, and a pair of triangles.
    let body = "4 16 0 0 0 40 0 0 40 10 0 0 10 0\n3 16 30 20 0 40 20 0 40 30 0\n3 16 10 20 0 0 30 0 0 20 0\n";
    let mut h = Harness::new(body);
    h.app.path = Some(std::env::temp_dir().join("ldps-symsplit-test").join("test.dat"));
    h.app.geo.build.sym_axis = 0;
    h.frame(vec![]);
    assert_eq!(h.app.part_middle(0), Some(20.0));
    let tabs = h.app.tabs.list.len();
    add(&mut h, Action::SymmetrySplit);
    assert_eq!(h.app.tabs.list.len(), tabs + 1, "a tab for the subpart: {}", h.app.status);
    assert!(h.app.tabs.current().root.is_none(), "still in the part");
    // Everything paired: only the two references are left.
    let refs: Vec<String> = h.body();
    assert_eq!(refs.len(), 2, "{refs:?} ({})", h.app.status);
    assert!(refs.iter().all(|l| l.starts_with("1 16 ")), "{refs:?}");
    assert!(refs.iter().any(|l| l.starts_with("1 16 40 0 0 -1 ")), "mirrored across x = 20: {refs:?}");
    // One undo step puts the part back.
    h.app.undo();
    assert_eq!(h.body().len(), 3);
}

#[test]
fn shift_right_click_places_the_cursor_snapped_to_a_vertex() {
    let mut h = Harness::new(SQUARE);
    h.hover(h.at([40.0, 40.0, 0.0]));
    h.mods = Modifiers::SHIFT;
    h.right_click();
    h.mods = Modifiers::NONE;
    assert_eq!(h.app.cursor3d, [40.0, 40.0, 0.0], "{}", h.app.status);
    assert_eq!(h.app.panes.prims.shape.centre, [40.0, 40.0, 0.0], "primitives follow the cursor");
    assert!(h.app.tools.snap_menu.is_none());
}

#[test]
fn shift_s_opens_the_snap_menu() {
    let mut h = Harness::new(SQUARE);
    h.hover(h.at([20.0, 20.0, 0.0]));
    h.key_with(Key::S, Modifiers::SHIFT);
    assert!(h.app.tools.snap_menu.is_some());
    assert_ne!(h.app.tools.gizmo, Some(super::xform::Xform::Scale), "Shift+S is no longer the scale gizmo");
}

#[test]
fn origin_to_cursor_moves_everything_and_undoes_in_one_step() {
    let mut h = Harness::new(&format!("{SQUARE}1 16 40 40 0 1 0 0 0 1 0 0 0 1 stud.dat\n0 !LPE VERTEX 40 0 0\n"));
    h.app.cursor3d = [40.0, 40.0, 0.0];
    add(&mut h, Action::OriginToCursor);
    let body = h.body();
    assert_eq!(body[0], "4 16 -40 -40 0 0 -40 0 0 0 0 -40 0 0", "{body:?}");
    assert_eq!(body[1], "1 16 0 0 0 1 0 0 0 1 0 0 0 1 stud.dat", "{body:?}");
    assert!(h.app.text.contains("0 !LPE VERTEX 0 -40 0"), "helpers move too");
    assert_eq!(h.app.cursor3d, [0.0; 3], "the cursor stays on the point, now the origin");
    h.app.undo();
    assert_eq!(h.body()[0], "4 16 0 0 0 40 0 0 40 40 0 0 40 0");
}

#[test]
fn cursor_to_selected_then_selection_to_cursor() {
    let mut h = Harness::new(&format!("{SQUARE}2 24 100 0 0 120 0 0\n"));
    h.key(Key::Num1);
    h.app.sel.verts = vec![v(40.0, 0.0, 0.0), v(40.0, 40.0, 0.0)];
    add(&mut h, Action::CursorToSelected);
    assert_eq!(h.app.cursor3d, [40.0, 20.0, 0.0]);
    // The line keeps its shape; its middle lands on the cursor.
    h.app.sel.verts = vec![v(100.0, 0.0, 0.0), v(120.0, 0.0, 0.0)];
    add(&mut h, Action::SelectionToCursor);
    assert!(h.body().iter().any(|l| l == "2 24 30 20 0 50 20 0"), "{:?}", h.body());
    add(&mut h, Action::CursorToOrigin);
    assert_eq!(h.app.cursor3d, [0.0; 3]);
}

#[test]
fn scale_about_the_cursor_when_it_is_the_pivot() {
    let mut h = Harness::new("2 24 10 0 0 20 0 0\n");
    h.app.settings.pivot_cursor = true;
    h.app.sel.lines = [h.app.doc.lines.len() - 1].into_iter().collect();
    h.app.apply_transform("Scale", |c| ldps_core::mesh::Affine::scale([2.0; 3], c));
    assert_eq!(h.body(), vec!["2 24 20 0 0 40 0 0".to_string()], "about 0,0,0, not the middle");
}

#[test]
fn add_vertex_with_nothing_selected_goes_on_the_cursor() {
    let mut h = Harness::new(SQUARE);
    h.app.cursor3d = [10.0, 20.0, 30.0];
    add(&mut h, Action::AddVertex);
    assert!(h.app.text.contains("0 !LPE VERTEX 10 20 30"), "{}", h.app.text);
    assert!(h.app.tools.draw.add.is_some(), "the tool stays on for more");
}

#[test]
fn face_mode_box_selects_every_face_it_touches() {
    // Two big triangles; a small box inside the first one, touching no corner,
    // and one more face far away.
    let mut h = Harness::new("3 16 0 0 0 80 0 0 0 80 0\n3 16 80 0 0 80 80 0 0 80 0\n3 16 200 0 0 220 0 0 200 20 0\n");
    h.key(Key::Num3);
    let c = h.at([20.0, 20.0, 0.0]);
    h.drag(c - egui::vec2(6.0, 6.0), c + egui::vec2(6.0, 6.0));
    let base = h.app.doc.lines.len() - 3;
    assert_eq!(h.app.sel.lines.iter().copied().collect::<Vec<_>>(), vec![base], "{}", h.app.status);
    // Across the shared side: both (a drag on a selected face would move it).
    h.app.sel = Default::default();
    let m = h.at([40.0, 40.0, 0.0]);
    h.drag(m - egui::vec2(6.0, 6.0), m + egui::vec2(6.0, 6.0));
    assert_eq!(h.app.sel.lines.iter().copied().collect::<Vec<_>>(), vec![base, base + 1], "{}", h.app.status);
}

#[test]
fn face_mode_box_touches_faces_in_xray_too() {
    let mut h = Harness::new("3 16 0 0 0 80 0 0 0 80 0\n3 16 80 0 0 80 80 0 0 80 0\n");
    h.key(Key::Num3);
    h.app.settings.xray = true;
    let c = h.at([20.0, 20.0, 0.0]);
    h.drag(c - egui::vec2(6.0, 6.0), c + egui::vec2(6.0, 6.0));
    assert_eq!(h.app.sel.lines.len(), 1, "{}", h.app.status);
}

#[test]
fn polygon_and_rect_overlap() {
    use super::tools::polygon_touches_rect;
    use egui::{Rect, pos2};
    let tri = [pos2(0.0, 0.0), pos2(100.0, 0.0), pos2(0.0, 100.0)];
    assert!(polygon_touches_rect(&tri, Rect::from_min_max(pos2(10.0, 10.0), pos2(20.0, 20.0))), "box inside");
    assert!(polygon_touches_rect(&tri, Rect::from_min_max(pos2(-10.0, -10.0), pos2(200.0, 200.0))), "face inside");
    assert!(polygon_touches_rect(&tri, Rect::from_min_max(pos2(40.0, -10.0), pos2(45.0, 200.0))), "edges cross");
    assert!(!polygon_touches_rect(&tri, Rect::from_min_max(pos2(60.0, 60.0), pos2(90.0, 90.0))), "beyond the slope");
}

/// Where the time goes on a big file. Run with
/// `LDPS_PERF=path\to\file.dat cargo test --release perf_profile -- --ignored --nocapture`.
#[test]
#[ignore]
fn perf_profile() {
    use std::time::Instant;
    let Ok(path) = std::env::var("LDPS_PERF") else { return };
    let text = std::fs::read_to_string(&path).unwrap();
    let t = Instant::now();
    let mut h = Harness::looking("", DVec3::new(0.0, -10.0, -120.0), DVec3::ZERO);
    h.app.set_text(text.replace("\r\n", "\n"), true);
    println!("load (set_text): {:?}", t.elapsed());
    let ms = |t: Instant, n: u32| t.elapsed().as_secs_f64() * 1000.0 / n as f64;
    // The whole window, headless (no 3D rendering).
    let ctx = egui::Context::default();
    let whole = |app: &mut App, n: u32, moving: bool| {
        let t = Instant::now();
        for k in 0..n {
            let p = pos2(300.0 + k as f32 * 3.0, 300.0);
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1600.0, 1000.0))),
                time: Some(k as f64 * 0.016),
                events: if moving { vec![Event::PointerMoved(p)] } else { vec![] },
                ..Default::default()
            };
            ctx.run_ui(raw, |ui| app.frame_ui(ui)).drop_without_applying_deltas();
        }
        ms(t, n)
    };
    {
        // Where the first layout of the text goes: egui's glyph layout or our colouring.
        let font = egui::FontId::monospace(13.0);
        let fresh = || {
            let c = egui::Context::default();
            c.run_ui(Default::default(), |_| {}).drop_without_applying_deltas();
            c
        };
        let c = fresh();
        let t = Instant::now();
        for l in h.app.text.split('\n') {
            let _ = c.fonts_mut(|f| f.layout_job(egui::text::LayoutJob::single_section(l.to_string(), egui::TextFormat::simple(font.clone(), egui::Color32::WHITE))));
        }
        println!("  cold, plain per line: {:.2} ms", ms(t, 1));
        let c = fresh();
        let p = crate::editor::Palette::new(true);
        let t = Instant::now();
        for (i, l) in h.app.text.split('\n').enumerate() {
            let mut job = egui::text::LayoutJob::default();
            crate::editor::highlight_line(&mut job, i, l, &font, &p, &h.app.panes.marks);
            let _ = c.fonts_mut(|f| f.layout_job(job));
        }
        println!("  cold, coloured per line: {:.2} ms", ms(t, 1));
        let c = fresh();
        let t = Instant::now();
        let _ = c.fonts_mut(|f| f.layout_job(egui::text::LayoutJob::single_section(h.app.text.clone(), egui::TextFormat::simple(font.clone(), egui::Color32::WHITE))));
        println!("  cold, whole text plain, one job: {:.2} ms", ms(t, 1));
    }
    println!("first whole frame after loading: {:.2} ms", whole(&mut h.app, 1, false));
    super::panes::PANE_TIMES.with(|m| println!("  by pane: {:?}", m.borrow()));
    println!("second whole frame: {:.2} ms", whole(&mut h.app, 1, false));
    println!("  layout calls, real lines, stand-ins so far: {:?}", h.app.panes.line_galleys.counts);
    println!("whole window, idle: {:.2} ms/frame", whole(&mut h.app, 30, false));
    println!("whole window, pointer moving: {:.2} ms/frame", whole(&mut h.app, 30, true));
    for (name, key) in [("vertex", Key::Num1), ("edge", Key::Num2), ("face", Key::Num3), ("lines", Key::Num4), ("all", Key::Num6)] {
        h.key(key);
        let t = Instant::now();
        for k in 0..30 {
            h.hover(pos2(200.0 + k as f32 * 7.0, 250.0 + k as f32 * 3.0));
        }
        println!("3D view hover, {name} mode: {:.2} ms/frame", ms(t, 30));
    }
    h.key(Key::Num6);
    let first = (0..h.app.doc.lines.len()).find(|&i| h.app.doc.lines[i].raw.starts_with("3 ")).unwrap();
    h.app.sel.lines = [first].into_iter().collect();
    crate::app::REBUILD_TIMES.with(|m| m.borrow_mut().clear());
    let t = Instant::now();
    h.app.apply_transform("Move", |_| ldps_core::mesh::Affine::translation([0.5, 0.0, 0.0]));
    println!("one edit (commit + rebuild): {:.2} ms", ms(t, 1));
    crate::app::REBUILD_TIMES.with(|m| println!("  rebuild: {:?}", m.borrow()));
    for (name, f) in [
        ("vertices()", (|a: &mut App| a.vertices().len()) as fn(&mut App) -> usize),
        ("mesh_edges()", |a: &mut App| a.mesh_edges().len()),
        ("sub_vertices()", |a: &mut App| a.sub_vertices().len()),
        ("helper_vertices()", |a: &mut App| a.helper_vertices().len()),
    ] {
        let t = Instant::now();
        let n = f(&mut h.app);
        println!("  {name}: {:.2} ms ({n})", ms(t, 1));
    }
    let t = Instant::now();
    h.frame(vec![]);
    println!("first 3D frame after the edit: {:.2} ms", ms(t, 1));
    let t = Instant::now();
    super::panes::PANE_TIMES.with(|m| m.borrow_mut().clear());
    whole(&mut h.app, 1, false);
    println!("first whole frame after the edit: {:.2} ms", ms(t, 1));
    println!("  layout calls, real lines, stand-ins so far: {:?}", h.app.panes.line_galleys.counts);
    super::panes::PANE_TIMES.with(|m| println!("  by pane: {:?}", m.borrow()));
    {
        let font = egui::FontId::monospace(13.0);
        let t = Instant::now();
        let job = crate::editor::highlight(&h.app.text, font, &crate::editor::Palette::new(true), &h.app.panes.marks);
        println!("  highlight(): {:.2} ms ({} sections)", ms(t, 1), job.sections.len());
        let t = Instant::now();
        let _ = ctx.fonts_mut(|f| f.layout_job(job.clone()));
        println!("  layout_job, first: {:.2} ms", ms(t, 1));
        let t = Instant::now();
        let _ = ctx.fonts_mut(|f| f.layout_job(job));
        println!("  layout_job, same again: {:.2} ms", ms(t, 1));
    }
    whole(&mut h.app, 3, false);
    let t = Instant::now();
    let second = (first + 1..h.app.doc.lines.len()).find(|&i| h.app.doc.lines[i].raw.starts_with("3 ")).unwrap();
    h.app.sel.lines = [second].into_iter().collect();
    whole(&mut h.app, 1, false);
    println!("whole frame after a selection change: {:.2} ms", ms(t, 1));
    let t = Instant::now();
    whole(&mut h.app, 10, false);
    println!("whole window, idle again: {:.2} ms/frame", ms(t, 10));
    // A G move, each step drawn with the whole window as well.
    h.hover(pos2(400.0, 300.0));
    h.key(Key::G);
    let t = Instant::now();
    for k in 0..10 {
        h.hover(pos2(380.0 + k as f32 * 4.0, 300.0));
        whole(&mut h.app, 1, false);
    }
    println!("G move with the whole window, per step: {:.2} ms", ms(t, 10));
    h.key(Key::Escape);
    h.hover(pos2(400.0, 300.0));
    h.key(Key::G);
    let t = Instant::now();
    for k in 0..20 {
        h.hover(pos2(400.0 + k as f32 * 4.0, 300.0));
    }
    println!("G move, per pointer step: {:.2} ms", ms(t, 20));
    h.key(Key::Escape);
    let t = Instant::now();
    h.app.undo();
    println!("undo: {:.2} ms", ms(t, 1));
}

#[test]
fn subfile_mode_picks_references_and_face_mode_does_not() {
    let mut h = Harness::new(&format!("{SQUARE}1 16 20 20 -10 1 0 0 0 1 0 0 0 1 box.dat\n"));
    let r = h.app.doc.lines.len() - 1;
    h.key(Key::Num7);
    assert_eq!(h.app.tools.types, tools::T_REFS);
    assert_eq!(tools::type_mask(&h.app.doc.lines[r].kind), tools::T_REFS);
    assert_eq!(tools::type_mask(&h.app.doc.lines[r - 1].kind), tools::T_FACES);
    // A box round the whole square takes the reference only.
    let (a, b) = (h.at([0.0, 0.0, 0.0]), h.at([40.0, 40.0, 0.0]));
    h.drag(a - egui::vec2(10.0, 10.0), b + egui::vec2(10.0, 10.0));
    assert_eq!(h.app.sel.lines.iter().copied().collect::<Vec<_>>(), vec![r], "{}", h.app.status);
    h.app.sel = Default::default();
    h.key(Key::Num3);
    h.drag(a - egui::vec2(10.0, 10.0), b + egui::vec2(10.0, 10.0));
    assert_eq!(h.app.sel.lines.iter().copied().collect::<Vec<_>>(), vec![r - 1], "{}", h.app.status);
}

#[test]
fn the_selection_panel_counts_what_is_selected() {
    let h = Harness::new("4 16 0 0 0 40 0 0 40 40 0 0 40 0\n3 16 40 0 0 80 0 0 40 40 0\n2 24 0 0 0 40 0 0\n5 24 0 0 0 0 40 0 9 9 9 -9 -9 -9\n");
    let mut app = h.app;
    let first = app.doc.lines.len() - 4;
    app.sel.lines = (first..first + 4).collect();
    // Corners shared between lines count once; a conditional line's control points not at all.
    assert_eq!(
        app.selection_counts(),
        vec![("Vertices", 5), ("Edge lines", 1), ("Conditional lines", 1), ("Triangles", 1), ("Quads", 1)]
    );
    app.sel.lines.clear();
    assert!(app.selection_counts().is_empty());
}

#[test]
fn everything_mode_box_selects_faces_it_touches_as_faces_mode_does() {
    // Selecting Everything (the start): a small box inside a big triangle,
    // touching none of its corners, takes it; an edge line reaching out of
    // the box still needs both ends inside.
    let mut h = Harness::new("3 16 0 0 0 80 0 0 0 80 0\n3 16 200 0 0 220 0 0 200 20 0\n2 24 0 0 0 80 0 0\n");
    assert_eq!(h.app.tools.types, super::tools::ALL_TYPES);
    let c = h.at([20.0, 20.0, 0.0]);
    h.drag(c - egui::vec2(6.0, 6.0), c + egui::vec2(6.0, 6.0));
    let base = h.app.doc.lines.len() - 3;
    assert_eq!(h.app.sel.lines.iter().copied().collect::<Vec<_>>(), vec![base], "{}", h.app.status);
}

#[test]
fn h_hides_the_selection_until_alt_h_and_nothing_is_saved() {
    let mut h = Harness::new("3 16 0 0 0 80 0 0 0 80 0\n3 16 200 0 0 220 0 0 200 20 0\n2 24 0 0 0 80 0 0\n");
    let base = h.app.doc.lines.len() - 3;
    let text = h.app.text.clone();
    h.app.sel.lines = [base].into_iter().collect();
    h.key(Key::H);
    assert_eq!(h.app.mesh.tris.len(), 1, "the hidden triangle is not drawn");
    assert!(h.app.sel.lines.is_empty());
    assert_eq!(h.app.text, text, "hiding does not change the file");
    assert!(!h.app.dirty());
    // Not picked by Select all, and its corners that only it uses are gone.
    h.app.select_all();
    assert!(!h.app.sel.lines.contains(&base));
    assert_eq!(h.app.vertices().len(), 5, "the edge line still uses (0,0,0) and (80,0,0)");
    // Editing another line keeps it hidden.
    let t = h.app.text.replace("2 24 0 0 0 80 0 0", "2 24 0 0 0 80 0 1");
    h.app.commit(t, "Edit");
    assert_eq!(h.app.mesh.tris.len(), 1);
    // The text shows it grey.
    assert!(h.app.hidden_idx.contains(&base));
    // Alt+H shows it again, selected.
    h.key_with(Key::H, Modifiers::ALT);
    assert_eq!(h.app.mesh.tris.len(), 2);
    assert!(h.app.sel.lines.contains(&base));
}

#[test]
fn hiding_and_showing_are_undo_steps() {
    let mut h = Harness::new("3 16 0 0 0 80 0 0 0 80 0\n3 16 200 0 0 220 0 0 200 20 0\n");
    let base = h.app.doc.lines.len() - 2;
    h.app.sel.lines = [base].into_iter().collect();
    h.key(Key::H);
    assert_eq!(h.app.mesh.tris.len(), 1);
    assert_eq!(h.app.history.undo_label(), Some("Hide"));
    h.key_with(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.app.mesh.tris.len(), 2, "undo shows it again");
    h.key_with(Key::Y, Modifiers::COMMAND);
    assert_eq!(h.app.mesh.tris.len(), 1, "redo hides it again");
    h.key_with(Key::H, Modifiers::ALT);
    assert_eq!(h.app.mesh.tris.len(), 2);
    h.key_with(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.app.mesh.tris.len(), 1, "undoing Show hidden hides it again");
    assert!(!h.app.dirty());
}

#[test]
fn shift_h_hides_the_rest_and_editing_a_hidden_line_shows_it() {
    let mut h = Harness::new("3 16 0 0 0 80 0 0 0 80 0\n3 16 200 0 0 220 0 0 200 20 0\n");
    let base = h.app.doc.lines.len() - 2;
    h.app.sel.lines = [base].into_iter().collect();
    h.key_with(Key::H, Modifiers::SHIFT);
    assert_eq!(h.app.mesh.tris.len(), 1);
    assert!(h.app.hidden_idx.contains(&(base + 1)));
    let t = h.app.text.replace("3 16 200 0 0 220 0 0 200 20 0", "3 16 200 0 0 230 0 0 200 20 0");
    h.app.commit(t, "Edit");
    assert!(h.app.hidden_idx.is_empty(), "an edited hidden line shows again");
    assert_eq!(h.app.mesh.tris.len(), 2);
}

#[test]
fn ctrl_slash_comments_lines_out_and_back_in() {
    let mut h = Harness::new("3 16 0 0 0 80 0 0 0 80 0\n2 24 0 0 0 80 0 0\n");
    let base = h.app.doc.lines.len() - 2;
    h.app.sel.lines = [base, base + 1].into_iter().collect();
    h.key_with(Key::Slash, Modifiers::COMMAND);
    assert!(h.app.text.contains("0 // 3 16 0 0 0 80 0 0 0 80 0\n0 // 2 24 0 0 0 80 0 0"), "{}", h.app.text);
    assert!(h.app.mesh.tris.is_empty());
    h.key_with(Key::Slash, Modifiers::COMMAND);
    assert!(h.app.text.contains("\n3 16 0 0 0 80 0 0 0 80 0\n2 24 0 0 0 80 0 0"), "{}", h.app.text);
    assert_eq!(h.app.mesh.tris.len(), 1);
    // One undo step each way.
    h.key_with(Key::Z, Modifiers::COMMAND);
    assert!(h.app.text.contains("0 // 3 16"));
}

#[test]
fn ctrl_f_finds_and_replace_all_is_one_undo_step() {
    let mut h = Harness::new("2 24 0 0 0 80 0 0\n2 24 0 0 0 0 80 0\n3 16 0 0 0 80 0 0 0 80 0\n");
    h.key_with(Key::F, Modifiers::COMMAND);
    assert!(h.app.find.open);
    h.app.find.find = "2 24".into();
    h.app.find_next(true);
    assert_eq!(h.app.find.note, "1 of 2");
    let first = h.app.find.hit.unwrap().0;
    h.app.find_next(true);
    assert!(h.app.find.hit.unwrap().0 > first, "the next one");
    h.app.find.with = "2 4".into();
    h.app.replace_all();
    assert!(!h.app.text.contains("2 24 "), "{}", h.app.text);
    assert!(h.app.text.contains("2 4 0 0 0 80 0 0\n2 4 0 0 0 0 80 0"));
    h.key_with(Key::Z, Modifiers::COMMAND);
    assert!(h.app.text.contains("2 24 0 0 0 80 0 0\n2 24 0 0 0 0 80 0"));
    h.frame(vec![]);
}

#[test]
fn alt_arrows_move_lines_and_insert_adds_after_the_cursor() {
    let mut h = Harness::new("2 24 0 0 0 1 0 0\n2 24 0 0 0 2 0 0\n2 24 0 0 0 3 0 0\n");
    let base = h.app.doc.lines.len() - 3;
    h.app.sel.lines = [base + 1, base + 2].into_iter().collect();
    h.key_with(Key::ArrowUp, Modifiers::ALT);
    let raw = |h: &Harness, i: usize| h.app.doc.lines[i].raw.clone();
    assert_eq!(raw(&h, base), "2 24 0 0 0 2 0 0");
    assert_eq!(raw(&h, base + 1), "2 24 0 0 0 3 0 0");
    assert_eq!(raw(&h, base + 2), "2 24 0 0 0 1 0 0");
    h.key_with(Key::ArrowDown, Modifiers::ALT);
    assert_eq!(raw(&h, base + 2), "2 24 0 0 0 3 0 0");
    h.app.cursor_line = base;
    h.app.insert_new_line(super::textbar::Insert::Mirrored);
    assert_eq!(raw(&h, base + 1).trim_end(), "1 16 0 0 0 -1 0 0 0 1 0 0 0 1", "a space left for the name");
}

#[test]
fn alt_c_rounds_the_selection_only() {
    let mut h = Harness::new("2 24 0.123456 0 0 1 0 0\n2 24 0.123456 0 0 0.987654 0 0\n2 24 5.555555 0 0 1 0 0\n");
    let base = h.app.doc.lines.len() - 3;
    h.app.sel.lines = [base].into_iter().collect();
    h.key_with(Key::C, Modifiers::ALT);
    let p = h.app.config.precision.coords;
    assert_eq!(p, 4);
    assert_eq!(h.app.doc.lines[base].raw, "2 24 0.1235 0 0 1 0 0");
    // The shared corner moves too; the rest of that line does not.
    assert_eq!(h.app.doc.lines[base + 1].raw, "2 24 0.1235 0 0 0.987654 0 0");
    assert_eq!(h.app.doc.lines[base + 2].raw, "2 24 5.555555 0 0 1 0 0");
}

#[test]
fn the_text_bar_history_goes_back_several_steps_at_once() {
    let mut h = Harness::new("2 24 0 0 0 1 0 0\n");
    let start = h.app.text.clone();
    for k in 2..5 {
        let t = h.app.text.replace(&format!("0 0 0 {} 0 0", k - 1), &format!("0 0 0 {k} 0 0"));
        h.app.commit(t, "Edit");
    }
    assert_eq!(h.app.history.undo_steps().count(), 3);
    h.app.history_go(-3);
    assert_eq!(h.app.text, start);
    h.app.history_go(2);
    assert!(h.app.text.contains("0 0 0 3 0 0"));
    h.frame(vec![]);
}

#[test]
fn a_click_on_nothing_in_3d_lets_go_of_the_text_selection() {
    let mut h = Harness::new("3 16 0 0 0 40 0 0 0 40 0\n2 24 0 0 0 40 0 0\n");
    let base = h.app.doc.lines.len() - 2;
    h.app.sel.lines = [base, base + 1].into_iter().collect();
    h.click(pos2(10.0, H - 10.0));
    assert!(h.app.sel.lines.is_empty());
    assert!(h.app.text_deselect, "the text is told to let go");
    // The whole window: the editor collapses its selection to the caret.
    let ctx = egui::Context::default();
    let id = egui::Id::unique("ldps-editor");
    let raw = || egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1600.0, 1000.0))), ..Default::default() };
    ctx.run_ui(raw(), |_| {}).drop_without_applying_deltas();
    let mut state = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(3), egui::text::CCursor::new(40))));
    state.store(&ctx, id);
    ctx.run_ui(raw(), |ui| h.app.frame_ui(ui)).drop_without_applying_deltas();
    let r = egui::TextEdit::load_state(&ctx, id).and_then(|s| s.cursor.char_range()).unwrap();
    assert_eq!(r.primary, r.secondary, "only the caret is left");
    assert!(!h.app.text_deselect);
    assert!(h.app.sel.lines.is_empty(), "and the caret does not select its line again");
}

#[test]
fn line_numbers_find_their_rows_far_down_at_any_display_scaling() {
    use crate::editor::{LineGalleys, Marks, Palette, layout_lines};
    let text = vec!["5 24 13.182 8.953 -2.5 12.682 5.122 -2.513 13.145 4.25 -2.5 12.742 8.953 -2.502"; 5000].join("\n");
    for ppp in [1.0f32, 1.25, 1.5, 1.75] {
        let ctx = egui::Context::default();
        let info = egui::ViewportInfo { native_pixels_per_point: Some(ppp), ..Default::default() };
        let raw = egui::RawInput { viewports: std::iter::once((egui::ViewportId::ROOT, info)).collect(), ..Default::default() };
        ctx.run_ui(raw.clone(), |_| {}).drop_without_applying_deltas();
        ctx.run_ui(raw, |ui| {
            let font = egui::FontId::monospace(13.0);
            let g = layout_lines(ui, &mut LineGalleys::default(), &text, &font, &Palette::new(true), &Marks::default(), 0, 4900..5000);
            for k in [0, 1000, 3000, 4950, 4999] {
                let r = g.rows[k].rect();
                assert_eq!(super::panes::row_at_y(&g, r.top() + 0.5), k, "scaling {ppp}, row {k}");
                assert_eq!(super::panes::row_at_y(&g, r.bottom() - 0.5), k, "scaling {ppp}, row {k}");
            }
        })
        .drop_without_applying_deltas();
    }
}

#[test]
fn problems_show_the_selection_s_own_when_asked() {
    // Two bent quads; the second is selected.
    let mut h = Harness::new("4 16 0 0 0 10 0 0 10 10 0 0 10 5\n4 16 20 0 0 30 0 0 30 10 0 20 10 5\n");
    let base = h.app.doc.lines.len() - 2;
    let all = h.app.problem_rows().0;
    assert!(all.len() >= 2, "{:?}", h.app.issues);
    h.app.sel.lines = [base + 1].into_iter().collect();
    // Selecting alone does not shorten the list; ticking "Selected" does.
    let (shown, has, only, n) = h.app.problem_rows();
    assert!(shown == all && has && !only && n >= 1);
    h.app.panes.problems_selected = true;
    let (shown, has, only, n) = h.app.problem_rows();
    assert!(has && only);
    assert!(n >= 1 && shown.len() < all.len());
    assert!(shown.iter().all(|&i| h.app.issues[i].line == Some(base + 1)));
    // Still ticked, but nothing is selected: all.
    h.app.sel = Default::default();
    assert_eq!(h.app.problem_rows().0, all);
    assert!(h.app.panes.problems_selected);
    // A selected vertex picks the lines using it.
    h.app.sel.verts = h.app.doc.lines[base].kind.vertices().iter().take(1).copied().collect();
    assert!(h.app.problem_rows().0.iter().all(|&i| h.app.issues[i].line == Some(base)));
}

#[test]
fn tab_on_a_click_edits_the_subfile_in_place_and_its_modes_work_there() {
    let dir = std::env::temp_dir().join(format!("ldps-inplace-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("s")).unwrap();
    std::fs::write(dir.join("s").join("sub.dat"), "0 Sub\n0 BFC CERTIFY CCW\n3 16 0 0 0 40 0 0 0 40 0").unwrap();
    let mut h = Harness::new("");
    h.app.path = Some(dir.join("test.dat"));
    h.app.set_text(part("1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\sub.dat\n2 24 50 0 0 60 0 0"), true);
    let top = h.app.doc.lines.len() - 2;
    h.app.settings.inline_edit = true;
    h.app.tools.mode = EditMode::Vertices;
    h.frame(vec![]);
    let part_tab = h.app.tabs.current().id;
    // A click on the subfile's face: it becomes the file edited, shown in the part's text.
    let face = h.at([10.0, 10.0, 0.0]);
    h.click(face);
    assert_eq!(h.app.tabs.current().root, Some(part_tab), "editing the subfile");
    let v = h.app.inline_view().expect("the part's text, with the subfile in it");
    assert_eq!(v.host, Some(part_tab));
    assert!(v.text.contains("s\\sub.dat\n0 Sub\n0 BFC CERTIFY CCW\n3 16 0 0 0 40 0 0 0 40 0\n2 24"), "{}", v.text);
    let block = v.segs.iter().find(|s| s.block).unwrap();
    assert_eq!((block.tab, block.ref_line, block.rows), (None, top, 3));
    // Vertex mode picks the subfile's own corner.
    let corner = h.at([40.0, 0.0, 0.0]);
    h.click(corner);
    assert_eq!(h.app.sel.verts.len(), 1, "{:?}", h.app.sel);
    assert_eq!(h.app.sel.verts.first().unwrap().f(), [40.0, 0.0, 0.0]);
    // Moving it edits the subfile.
    h.key(Key::G);
    h.typed("x5");
    h.key(Key::Enter);
    assert!(h.app.text.contains("3 16 0 0 0 45 0 0 0 40 0"), "{}", h.app.text);
    // A click on the part's own line: back to the part, the subfile still unfolded.
    let line = h.at([55.0, 0.0, 0.0]);
    h.app.tools.mode = EditMode::Primitives;
    h.click(line);
    assert_eq!(h.app.tabs.current().id, part_tab);
    assert!(h.app.inline_view().is_some_and(|v| v.host.is_none() && v.segs.iter().any(|s| s.block)));
}

#[test]
fn tab_on_vertex_clicks_go_into_the_copy_whose_corner_they_hit() {
    let dir = std::env::temp_dir().join(format!("ldps-corners-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("s")).unwrap();
    std::fs::write(
        dir.join("s").join("sub.dat"),
        "0 Sub\n0 BFC CERTIFY CCW\n3 16 0 0 0 40 0 0 0 40 0\n4 16 0 0 0 0 40 0 0 40 40 0 0 40",
    )
    .unwrap();
    let mut h = Harness::new("");
    h.app.path = Some(dir.join("test.dat"));
    h.app.set_text(
        part("1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\sub.dat\n1 16 80 0 0 1 0 0 0 1 0 0 0 1 s\\sub.dat\n4 16 -60 0 0 -20 0 0 -20 40 0 -60 40 0"),
        true,
    );
    h.app.settings.inline_edit = true;
    h.app.tools.mode = EditMode::Vertices;
    h.frame(vec![]);
    let part_tab = h.app.tabs.current().id;
    // From the part: a corner of the first copy goes into it, picked.
    let c = h.at([40.0, 0.0, 0.0]);
    h.click(c);
    assert_eq!(h.app.tabs.current().root, Some(part_tab), "editing the subfile");
    assert_eq!(h.app.mesh.active_instance, Some(0));
    assert_eq!(h.app.sel.verts.iter().map(|v| v.f()).collect::<Vec<_>>(), vec![[40.0, 0.0, 0.0]], "the corner clicked");
    // A corner of the second copy: into that copy, picked.
    let c = h.at([120.0, 0.0, 0.0]);
    h.click(c);
    assert_eq!(h.app.mesh.active_instance, Some(1), "the second copy");
    assert_eq!(h.app.sel.verts.iter().map(|v| v.f()).collect::<Vec<_>>(), vec![[40.0, 0.0, 0.0]], "its corner, in the subfile");
    // Drawn around the second copy now: the first copy's corner is at -80.
    let c = h.at([-80.0, 40.0, 0.0]);
    h.click(c);
    assert_eq!(h.app.tabs.current().root, Some(part_tab), "still the subfile: {}", h.app.status);
    assert_eq!(h.app.mesh.active_instance, Some(0), "the first copy again");
    assert_eq!(h.app.sel.verts.iter().map(|v| v.f()).collect::<Vec<_>>(), vec![[0.0, 40.0, 0.0]]);
}


/// A part drawing a subfile (a triangle with an edge line on its long side)
/// and one edge line of its own, from (50, 0, 0) to (60, 0, 0).
fn with_subfile(tag: &str) -> Harness {
    let dir = std::env::temp_dir().join(format!("ldps-snap-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("s")).unwrap();
    std::fs::write(dir.join("s").join("sub.dat"), "0 Sub\n0 BFC CERTIFY CCW\n3 16 0 0 0 40 0 0 0 40 0\n2 24 40 0 0 0 40 0\n").unwrap();
    let mut h = Harness::new("");
    h.app.path = Some(dir.join("test.dat"));
    h.app.set_text(part("1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\sub.dat\n2 24 50 0 0 60 0 0"), true);
    h.app.settings.inline_edit = false;
    h.app.tools.mode = EditMode::Vertices;
    h.frame(vec![]);
    h
}

fn own_line(h: &Harness) -> String {
    h.body().into_iter().find(|l| l.starts_with("2 24")).unwrap()
}

#[test]
fn subfile_vertices_are_only_snapped_to_when_not_editing_in_place() {
    let mut h = with_subfile("pick");
    let corner = h.at([40.0, 0.0, 0.0]);
    h.click(corner);
    assert!(h.app.sel.verts.is_empty(), "a subfile's corner is not picked: {:?}", h.app.sel.verts);
    h.drag(h.at([30.0, -5.0, 0.0]), h.at([45.0, 5.0, 0.0]));
    assert!(h.app.sel.verts.is_empty(), "nor boxed: {:?}", h.app.sel.verts);
    // The part's own vertex is, and a move lands it on the subfile's corner.
    h.click(h.at([50.0, 0.0, 0.0]));
    assert_eq!(h.app.sel.verts, vec![v(50.0, 0.0, 0.0)]);
    h.key(Key::G);
    h.hover(corner + egui::vec2(3.0, -2.0));
    assert!(matches!(h.app.tools.grab.as_ref().unwrap().snapped, Some(super::snap::Hit::Vertex(_))));
    h.click(h.pointer);
    assert_eq!(own_line(&h), "2 24 40 0 0 60 0 0");
}

#[test]
fn a_move_snaps_to_an_edge_middle_and_ctrl_turns_snapping_off() {
    let mut h = with_subfile("edge");
    h.click(h.at([50.0, 0.0, 0.0]));
    h.key(Key::G);
    let middle = h.at([20.0, 20.0, 0.0]);
    h.hover(middle + egui::vec2(2.0, 1.0));
    assert!(matches!(h.app.tools.grab.as_ref().unwrap().snapped, Some(super::snap::Hit::Middle(_))));
    assert_eq!(own_line(&h), "2 24 20 20 0 60 0 0");
    // Ctrl held: no snapping at all, not even to the grid.
    h.mods = Modifiers::COMMAND;
    h.hover(h.at([40.0, 0.0, 0.0]) + egui::vec2(3.0, -2.0));
    assert!(h.app.tools.grab.as_ref().unwrap().snapped.is_none());
    assert_ne!(own_line(&h), "2 24 40 0 0 60 0 0");
    h.mods = Modifiers::NONE;
    h.key(Key::Escape);
    assert_eq!(own_line(&h), "2 24 50 0 0 60 0 0");
}

#[test]
fn the_magnet_off_moves_freely_and_ctrl_snaps() {
    let mut h = with_subfile("magnet");
    h.key_with(Key::Tab, Modifiers::SHIFT);
    assert!(!h.app.settings.snap, "Shift+Tab turns snapping off");
    h.click(h.at([50.0, 0.0, 0.0]));
    h.key(Key::G);
    let near = h.at([40.0, 0.0, 0.0]) + egui::vec2(3.0, -2.0);
    h.hover(near);
    assert!(h.app.tools.grab.as_ref().unwrap().snapped.is_none());
    h.mods = Modifiers::COMMAND;
    h.hover(near + egui::vec2(0.5, 0.0));
    assert_eq!(own_line(&h), "2 24 40 0 0 60 0 0", "Ctrl snaps while the magnet is off");
    h.mods = Modifiers::NONE;
    h.key(Key::Escape);
}

#[test]
fn a_face_box_skips_faces_underneath_that_share_a_corner() {
    // The square in front, and a face behind it sharing its corner at the origin.
    let mut h = Harness::new(&format!("{SQUARE}4 16 0 0 0 40 0 10 40 40 10 0 40 10\n"));
    h.key(Key::Num3);
    h.drag(h.at([-5.0, -5.0, 0.0]), h.at([45.0, 45.0, 0.0]));
    assert_eq!(h.app.sel.lines.len(), 1, "only the square: {:?}", h.app.sel.lines);
    let i = *h.app.sel.lines.iter().next().unwrap();
    assert!(h.app.doc.lines[i].kind.vertices().contains(&v(40.0, 0.0, 0.0)), "the square, not the face behind it");
}

#[test]
fn ctrl_click_opens_a_subfile_and_the_part_around_it_can_be_hidden() {
    use crate::settings::PartAround;
    use ldps_core::mesh::CONTEXT;
    let around = |h: &Harness| h.app.mesh.lines.iter().any(|l| l.source == CONTEXT);
    let mut h = with_subfile("alone");
    h.app.settings.inline_edit = true;
    h.frame(vec![]);
    h.click_with(h.at([10.0, 10.0, 0.0]), Modifiers::COMMAND);
    assert!(h.app.tabs.current().root.is_some(), "the subfile's tab");
    assert!(around(&h) && h.app.viewport.options.fade_context, "the part is there, faded");
    h.app.run(&h.ctx.clone(), Action::ToggleContext);
    assert_eq!(h.app.settings.part_around, PartAround::Hidden);
    assert!(!around(&h), "the part around it is not drawn");
    assert_eq!(h.app.mesh.active_instance, Some(0), "but its place in it is known");
    h.app.run(&h.ctx.clone(), Action::ToggleContext);
    assert!(around(&h), "the part's edge line is drawn again");
    h.app.set_part_around(PartAround::Solid);
    assert!(around(&h) && !h.app.viewport.options.fade_context);
    h.app.back_to_part();
    assert!(h.app.tabs.current().root.is_none());
}

#[test]
fn shift_click_picks_two_of_three_joined_edge_lines() {
    // Three edge lines round a corner: two long sides and the short end.
    let mut h = Harness::new("2 24 0 0 0 40 0 0\n2 24 40 0 0 40 40 0\n2 24 40 40 0 0 40 0\n");
    let first = h.app.doc.lines.len() - 3;
    h.click(h.at([20.0, 0.0, 0.0]));
    assert_eq!(h.app.sel.lines, [first].into());
    h.click_with(h.at([6.0, 40.0, 0.0]), Modifiers::SHIFT);
    assert_eq!(h.app.sel.lines, [first, first + 2].into(), "the two long sides, not the end between them");
    h.time += 1.0; // not a double-click (that is a loop select)
    h.click_with(h.at([6.0, 40.0, 0.0]), Modifiers::SHIFT);
    assert_eq!(h.app.sel.lines, [first].into(), "Shift+click again takes one off: {}", h.app.status);
}

/// The square face and an edge line under it.
const FACE_AND_EDGE: &str = "4 16 0 0 0 40 0 0 40 40 0 0 40 0\n2 24 0 0 0 40 0 0\n";

#[test]
fn ctrl_c_copies_and_ctrl_v_pastes_after_the_selection_as_one_step() {
    let mut h = Harness::new(FACE_AND_EDGE);
    let (face, edge) = (h.app.doc.lines.len() - 2, h.app.doc.lines.len() - 1);
    h.app.sel.lines = [face].into();
    h.frame(vec![Event::Copy]);
    assert_eq!(h.copied.as_deref(), Some("4 16 0 0 0 40 0 0 40 40 0 0 40 0\n"), "{}", h.app.status);
    // Paste after the edge line: the copy goes in under it and is selected.
    h.app.sel.lines = [edge].into();
    let before = h.app.text.clone();
    h.frame(vec![Event::Paste(h.copied.clone().unwrap())]);
    assert_eq!(h.count("4"), 2, "{}", h.app.status);
    assert_eq!(h.app.doc.lines[edge + 1].raw, "4 16 0 0 0 40 0 0 40 40 0 0 40 0");
    assert_eq!(h.app.sel.lines, [edge + 1].into(), "the pasted line is selected");
    h.app.run(&h.ctx.clone(), Action::Undo);
    assert_eq!(h.app.text, before, "one undo takes the whole paste away");
}

#[test]
fn ctrl_x_cuts_and_a_paste_with_nothing_selected_goes_at_the_end() {
    let mut h = Harness::new(FACE_AND_EDGE);
    let face = h.app.doc.lines.len() - 2;
    h.app.sel.lines = [face].into();
    h.frame(vec![Event::Cut]);
    assert_eq!(h.count("4"), 0, "the face is cut");
    assert!(h.app.sel.lines.is_empty());
    h.frame(vec![Event::Paste(h.copied.clone().unwrap())]);
    assert_eq!(h.body(), vec!["2 24 0 0 0 40 0 0", "4 16 0 0 0 40 0 0 40 40 0 0 40 0"]);
    assert_eq!(h.app.sel.lines, [h.app.doc.lines.len() - 1].into());
}

#[test]
fn vertex_mode_copies_the_lines_that_use_the_vertex() {
    let mut h = Harness::new(FACE_AND_EDGE);
    h.app.sel.verts = vec![v(40.0, 40.0, 0.0)];
    h.frame(vec![Event::Copy]);
    assert_eq!(h.copied.as_deref(), Some("4 16 0 0 0 40 0 0 40 40 0 0 40 0\n"), "only the face uses that corner");
}

#[test]
fn invertnext_is_copied_duplicated_and_deleted_with_its_subfile() {
    const INV: &str = "0 BFC INVERTNEXT";
    let r = |x: u32| format!("1 16 {x} 0 0 1 0 0 0 1 0 0 0 1 stud.dat");
    let start = || {
        let mut h = Harness::new(&format!("{INV}\n{}\n{}\n", r(0), r(9)));
        h.app.sel.lines = [h.app.doc.lines.len() - 2].into();
        h
    };
    let count = |h: &Harness| h.app.text.matches(INV).count();
    let mut h = start();
    h.frame(vec![Event::Copy]);
    assert_eq!(h.copied, Some(format!("{INV}\n{}\n", r(0))));
    let ctx = h.ctx.clone();
    h.app.run(&ctx, Action::Duplicate);
    assert!(h.app.text.ends_with(&format!("{INV}\n{}\n{INV}\n{}\n{}\n", r(0), r(0), r(9))), "{}", h.app.text);
    h.app.run(&ctx, Action::Delete);
    assert_eq!((h.count("1"), count(&h)), (2, 1), "{}", h.app.text);
    for cut in [true, false] {
        let mut h = start();
        if cut {
            h.frame(vec![Event::Cut]);
        } else {
            h.app.run(&ctx, Action::Delete);
        }
        assert_eq!((h.body(), count(&h)), (vec![r(9)], 0));
    }
}

#[test]
fn the_digit_row_of_a_french_keyboard_picks_modes() {
    let mut h = Harness::new(SQUARE);
    let press = |key, digit| Event::Key { key, physical_key: Some(digit), pressed: true, repeat: false, modifiers: Modifiers::NONE };
    // What the key does on a keyboard that types digits there.
    let mode = |h: &Harness| (h.app.tools.mode, h.app.tools.types);
    for (french, digit) in [(Key::Quote, Key::Num4), (Key::Minus, Key::Num6)] {
        h.key(digit);
        let want = mode(&h);
        h.key(Key::Num1);
        assert_ne!(mode(&h), want);
        h.frame(vec![press(french, digit)]);
        assert_eq!(mode(&h), want, "{french:?}");
        h.key(Key::Num1);
    }
    // A shortcut of the user's own on the character wins.
    h.app.keymap.set(Action::ModeEdges, Some(egui::KeyboardShortcut::new(Modifiers::NONE, Key::Quote)));
    h.key(Key::Num2);
    h.key(Key::Num1);
    let before = mode(&h);
    h.frame(vec![press(Key::Quote, Key::Num4)]);
    assert_ne!(mode(&h), before);
    assert_eq!(h.app.tools.mode, EditMode::Edges);
}

#[test]
fn pasting_a_whole_file_leaves_its_header_out() {
    let mut h = Harness::new(SQUARE);
    let file = "0 Other part\r\n0 Name: other.dat\r\n0 Author: Someone\r\n0 !LDRAW_ORG Unofficial_Part\r\n\r\n\
                0 BFC CERTIFY CCW\r\n\r\n0 // the body\r\n3 4 0 0 0 10 0 0 0 10 0\r\n";
    let n = h.app.doc.lines.len();
    h.frame(vec![Event::Paste(file.into())]);
    assert_eq!(h.app.doc.lines.len(), n + 2, "{}", h.app.text);
    assert_eq!(h.app.doc.lines[n].raw, "0 // the body");
    assert_eq!(h.app.sel.lines, [n, n + 1].into());
    assert_eq!(h.app.text.matches("0 Name:").count(), 1, "no second header");
}

#[test]
fn text_that_is_not_ldraw_is_not_pasted() {
    let mut h = Harness::new(SQUARE);
    let before = h.app.text.clone();
    h.frame(vec![Event::Paste("hello world".into())]);
    assert_eq!(h.app.text, before);
    assert!(h.app.status.contains("no LDraw lines"), "{}", h.app.status);
}

#[test]
fn paste_from_the_menu_asks_for_the_clipboard_and_pastes_when_it_comes() {
    let mut h = Harness::new(SQUARE);
    let ctx = h.ctx.clone();
    h.app.run(&ctx, Action::Paste);
    h.frame(vec![]);
    let n = h.app.doc.lines.len();
    assert_eq!(h.count("4"), 1, "nothing yet");
    h.frame(vec![Event::Paste("2 24 0 0 0 40 0 0\n".into())]);
    assert_eq!(h.count("2"), 1, "{}", h.app.status);
    assert_eq!(h.app.sel.lines, [n].into());
}

#[test]
fn a_rebound_copy_key_works_and_ctrl_c_then_does_nothing() {
    let mut h = Harness::new(FACE_AND_EDGE);
    h.app.keymap.set(Action::Copy, Some(egui::KeyboardShortcut::new(Modifiers::ALT, Key::C)));
    h.app.sel.lines = [h.app.doc.lines.len() - 1].into();
    h.frame(vec![Event::Copy]);
    assert_eq!(h.copied, None);
    h.key_with(Key::C, Modifiers::ALT);
    assert_eq!(h.copied.as_deref(), Some("2 24 0 0 0 40 0 0\n"));
}

/// Three lines with too many decimals and a bent quad: two problem types.
const PROBLEMS: &str = "2 24 0.123456 0 0 10 0 0\n2 24 0 0.123456 0 0 10 0\n4 16 0 0 0 10 0 0 10 10 0 0 10 5\n2 24 0 0 0.123456 0 0 10\n";

/// With as many decimals while building as in the finished part, so every
/// line with too many is a problem of its own.
fn listed(body: &str) -> Harness {
    let mut h = Harness::new(body);
    h.app.settings.build_decimals = 4;
    h.app.rebuild();
    h
}

#[test]
fn problems_group_by_type_with_counts_and_fold() {
    let mut h = listed(PROBLEMS);
    let (groups, rows) = h.app.problem_groups();
    let prec = groups.iter().find(|g| g.code == "precision").expect("precision group");
    assert_eq!(prec.issues.len(), 3);
    assert_eq!(prec.fixable, 3);
    // Worst first.
    assert!(groups.windows(2).all(|w| w[0].severity >= w[1].severity), "{groups:?}");
    // Open: a header per group and every problem.
    assert_eq!(rows.len(), groups.len() + groups.iter().map(|g| g.issues.len()).sum::<usize>());
    // Folded: only the header of that group.
    h.app.panes.problems_folded.insert("precision");
    let (_, folded) = h.app.problem_groups();
    assert_eq!(folded.len(), rows.len() - 3);
    // The panel draws, folded or not.
    for _ in 0..2 {
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(600.0, 400.0))), ..Default::default() };
        h.ctx.run_ui(raw, |ui| h.app.problems_pane(ui)).drop_without_applying_deltas();
        h.app.panes.problems_folded.clear();
    }
}

#[test]
fn a_clicked_problem_is_shown_until_it_is_solved() {
    // Two faces that share a strip, and a box lid in front of them.
    let mut h = Harness::new("4 16 0 0 0 10 0 0 10 0 10 0 0 10\n4 16 6 0 2 16 0 2 16 0 8 6 0 8\n4 16 -50 -5 -50 50 -5 -50 50 -5 50 -50 -5 50\n");
    let k = h.app.issues.iter().position(|i| i.code == "overlap").unwrap();
    let (line, other) = (h.app.issues[k].line.unwrap(), h.app.issues[k].other.unwrap());
    h.app.show_problem(k);
    h.app.frame_problem(line);
    let c = h.app.viewport.camera;
    // On the strip, not on the whole face.
    assert!(c.target.distance(DVec3::new(8.0, 0.0, 5.0)) < 1e-9, "{c:?}");
    assert!(c.dir().y < 0.0, "from above, where the lid is");
    h.app.face_problem(0.0);
    while h.app.viewport.step_turn(1.0) {}
    let c = h.app.viewport.camera;
    assert!(c.dir().y > 0.35 && c.target.distance(DVec3::new(8.0, 0.0, 5.0)) < 1e-9, "from below: {:?}", c.dir());
    // It can be seen now, so the view stays.
    h.app.face_problem(2.0);
    assert!(!h.app.viewport.step_turn(2.0));
    // A line put in above: still the same problem.
    h.app.apply_doc_change(|d| { d.apply(&[ldps_core::model::TextEdit::insert(other, "0 // here")]); 1 }, "Note");
    h.app.follow_problem();
    assert!(h.app.panes.problem.as_ref().is_some_and(|s| s.pin.area.len() == 4));
    let l = line + 1;
    h.app.apply_doc_change(|d| { d.apply(&[ldps_core::model::TextEdit::delete(l)]); 1 }, "Delete");
    h.app.follow_problem();
    assert!(h.app.panes.problem.is_none(), "solved");
    // Nothing to point at for a problem of the header.
    if let Some(k) = h.app.issues.iter().position(|i| i.code.starts_with("header")) {
        h.app.show_problem(k);
        assert!(h.app.panes.problem.is_none());
    }
}

#[test]
fn the_system_s_menus_have_what_the_window_s_have() {
    use crate::mac_menu::{Entry, Pick};
    fn walk(list: &[Entry], out: &mut Vec<(Pick, String, bool, bool)>) {
        for e in list {
            match e {
                Entry::Item { pick, label, enabled, checked, .. } => out.push((pick.clone(), label.clone(), *enabled, *checked)),
                Entry::Sub(_, l) => walk(l, out),
                Entry::Line | Entry::Head(_) => {}
            }
        }
    }
    let ctx = egui::Context::default();
    let mut h = Harness::new("4 16 0 0 0 10 0 0 10 0 10 0 0 10\n");
    h.app.settings.recent_files = vec!["/nowhere/a.dat".into()];
    let menus = h.app.system_menus(&ctx);
    assert_eq!(menus.iter().map(|m| m.0).collect::<Vec<_>>(), ["File", "Edit", "Select", "View", "Geometry", "Tools", "Window", "Help"]);
    let mut all = vec![];
    menus.iter().for_each(|m| walk(&m.1, &mut all));
    let find = |p: Pick| all.iter().find(|e| e.0 == p).unwrap_or_else(|| panic!("{p:?}"));
    assert!(find(Pick::Do(Action::Save)).1 == "Save" && !find(Pick::Do(Action::Undo)).2);
    assert!(find(Pick::Do(Action::ToggleEdges)).3, "a tick on what is on");
    assert_eq!(find(Pick::Recent("/nowhere/a.dat".into())).1, "a.dat");
    // Choosing does the same as in the window.
    h.app.pick(Pick::Do(Action::SelectAll));
    assert!(h.app.queued.contains(&Action::SelectAll));
    let on = h.app.dock.is_shown(Pane::Problems);
    h.app.pick(Pick::Pane(Pane::Problems));
    assert_ne!(h.app.dock.is_shown(Pane::Problems), on);
    h.app.pick(Pick::ClearRecent);
    assert!(h.app.settings.recent_files.is_empty());
}

#[test]
fn the_text_frames_its_lines_in_3d() {
    // A face under a lid, and a face elsewhere.
    let mut h = Harness::new("4 16 0 0 0 10 0 0 10 0 10 0 0 10\n4 16 -50 -5 -50 50 -5 -50 50 -5 50 -50 -5 50\n4 16 100 0 0 110 0 0 110 0 10 100 0 10\n");
    let base = h.app.doc.lines.len() - 3;
    let ctx = egui::Context::default();
    // Nothing selected: the line at the cursor. It is hidden from above.
    h.app.sel = Default::default();
    h.app.cursor_line = base;
    h.app.run(&ctx, Action::FrameLines);
    while h.app.viewport.step_turn(1.0) {}
    let c = h.app.viewport.camera;
    assert!(c.target.distance(DVec3::new(5.0, 0.0, 5.0)) < 1e-9 && c.dir().y > 0.35, "{c:?}");
    // Several lines: all of them, from where the view is.
    h.app.sel.lines = [base, base + 2].into();
    h.app.run(&ctx, Action::FrameLines);
    assert!(!h.app.viewport.step_turn(2.0));
    let c = h.app.viewport.camera;
    assert!(c.target.distance(DVec3::new(55.0, 0.0, 5.0)) < 1e-9, "{c:?}");
    // A comment draws nothing: the view stays.
    h.app.sel.lines = [0].into();
    h.app.run(&ctx, Action::FrameLines);
    assert_eq!(h.app.viewport.camera.target, c.target);
}

#[test]
fn a_problem_can_be_framed_in_3d() {
    let mut h = listed(PROBLEMS);
    let l = h.app.issues.iter().find(|i| i.code == "precision").and_then(|i| i.line).unwrap();
    let pts: Vec<DVec3> = h.app.doc.lines[l].kind.vertices().iter().map(|v| DVec3::from(v.f())).collect();
    let (lo, hi) = pts.iter().fold((pts[0], pts[0]), |(a, b), p| (a.min(*p), b.max(*p)));
    let angle = h.app.viewport.camera.yaw;
    h.app.frame_problem(l);
    let c = h.app.viewport.camera;
    assert!(c.target.distance((lo + hi) * 0.5) < 1e-9 && c.yaw == angle, "{c:?}");
    assert!(c.distance > (hi - lo).length());
    // A line that draws nothing leaves the view alone.
    h.app.frame_problem(0);
    assert_eq!(h.app.viewport.camera.target, c.target);
}

#[test]
fn fix_similar_fixes_every_problem_of_the_type_in_one_undo_step() {
    let mut h = listed(PROBLEMS);
    let before = h.app.text.clone();
    let bent: Vec<String> = h.app.issues.iter().filter(|i| i.code != "precision").map(|i| i.code.to_string()).collect();
    h.app.fix_similar("precision");
    assert!(h.app.issues.iter().all(|i| i.code != "precision"), "{:?}", h.app.issues);
    assert!(h.body().iter().all(|l| !l.contains("0.123456")), "{:?}", h.body());
    // Other types are left alone.
    let after: Vec<String> = h.app.issues.iter().map(|i| i.code.to_string()).collect();
    assert_eq!(after, bent);
    h.app.undo();
    assert_eq!(h.app.text, before, "one undo step brings them all back");
}

#[test]
fn select_similar_problems_selects_the_lines_in_text_and_3d() {
    let mut h = listed(PROBLEMS);
    h.app.tools.mode = EditMode::Vertices;
    h.app.sel.verts = h.app.vertices().iter().take(2).copied().collect();
    h.app.select_similar_problems("precision");
    let lines: Vec<usize> = h.app.issues.iter().filter(|i| i.code == "precision").filter_map(|i| i.line).collect();
    assert_eq!(h.app.sel.lines.iter().copied().collect::<Vec<_>>(), lines);
    assert!(h.app.sel.verts.is_empty());
    // Line mode, so the 3D view shows the lines selected; the text jumps to the first.
    assert_eq!(h.app.tools.mode, EditMode::Primitives);
    assert_eq!(h.app.jump, Some((lines[0], lines[0], false)));
}

#[test]
fn copy_problem_info_names_the_line_and_its_text() {
    let h = listed(PROBLEMS);
    let i = h.app.issues.iter().position(|i| i.code == "precision").unwrap();
    let l = h.app.issues[i].line.unwrap();
    let text = h.app.problem_info(&[i]);
    let word = ldps_core::problems::severity_word(h.app.issues[i].severity);
    assert!(text.starts_with(&format!("line {}: {word}: ", l + 1)), "{text}");
    assert!(text.contains("[precision]") && text.contains(h.app.doc.lines[l].raw.trim()) && text.contains("fix: Round"), "{text}");
}

#[test]
fn quick_fix_key_fixes_the_problem_at_the_text_cursor() {
    let mut h = listed(PROBLEMS);
    assert_eq!(Action::QuickFix.default_shortcut(), Some(egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::Period)));
    let lines: Vec<usize> = h.app.issues.iter().filter(|i| i.code == "precision").filter_map(|i| i.line).collect();
    h.app.cursor_line = lines[1];
    h.key_with(Key::Period, Modifiers::COMMAND);
    let left: Vec<usize> = h.app.issues.iter().filter(|i| i.code == "precision").filter_map(|i| i.line).collect();
    assert_eq!(left, vec![lines[0], lines[2]], "only the cursor's line");
    // A line with nothing to fix changes nothing.
    let text = h.app.text.clone();
    h.app.cursor_line = 0;
    h.key_with(Key::Period, Modifiers::COMMAND);
    assert_eq!(h.app.text, text);
    assert!(h.app.status.contains("nothing to fix"), "{}", h.app.status);
}

// ------------------------------------------------------------ files on disk

/// An app with `name` open from a fresh folder of its own.
fn on_disk(tag: &str, name: &str, text: &str) -> (App, PathBuf) {
    let dir = std::env::temp_dir().join(format!("ldps-disk-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, text).unwrap();
    let mut app = App::bare(Settings::default(), Keymap::default(), None, Dock::default(), None);
    app.open(path.clone());
    app.check_disk(false);
    (app, path)
}

#[test]
fn a_file_changed_on_disk_without_unsaved_changes_is_read_again_as_an_undo_step() {
    let (mut app, path) = on_disk("clean", "a.dat", "0 A\n");
    app.check_disk(false);
    assert_eq!(app.text, "0 A\n", "nothing changed yet");
    std::fs::write(&path, "0 A changed elsewhere\n").unwrap();
    app.check_disk(false);
    assert_eq!(app.text, "0 A changed elsewhere\n");
    assert!(!app.dirty());
    assert!(app.disk.ask.is_empty(), "nothing to ask");
    app.undo();
    assert_eq!(app.text, "0 A\n", "Undo goes back to the text before the reload");
}

#[test]
fn saving_here_is_not_taken_for_a_change() {
    let (mut app, _) = on_disk("save", "a.dat", "0 A\n");
    app.commit("0 A edited here, longer\n".into(), "Edit");
    assert!(app.save(false));
    app.check_disk(true);
    assert!(app.disk.ask.is_empty());
    assert_eq!(app.text, "0 A edited here, longer\n");
    assert!(app.history.can_undo(), "no reload step was added");
    assert_eq!(app.history.undo_label(), Some("Edit"));
}

#[test]
fn a_file_changed_on_disk_with_unsaved_changes_asks_and_reload_keeps_them_in_undo() {
    let (mut app, path) = on_disk("dirty", "a.dat", "0 A\n");
    app.commit("0 A mine\n".into(), "Edit");
    std::fs::write(&path, "0 A theirs, longer\n").unwrap();
    app.check_disk(false);
    assert_eq!(app.text, "0 A mine\n", "nothing changes before the user answers");
    assert_eq!(app.disk.ask.len(), 1);
    // Asked once only, even if looked at again.
    app.check_disk(false);
    assert_eq!(app.disk.ask.len(), 1);
    app.answer_disk(true);
    assert_eq!(app.text, "0 A theirs, longer\n");
    assert!(!app.dirty());
    app.undo();
    assert_eq!(app.text, "0 A mine\n", "the user's changes are one Undo away");
}

#[test]
fn keep_mine_keeps_the_text_and_marks_it_unsaved_against_the_disk() {
    let (mut app, path) = on_disk("keep", "a.dat", "0 A\n");
    app.commit("0 A mine\n".into(), "Edit");
    std::fs::write(&path, "0 A theirs, longer\n").unwrap();
    app.check_disk(false);
    app.answer_disk(false);
    assert_eq!(app.text, "0 A mine\n");
    assert!(app.disk.ask.is_empty());
    // Undoing back to the old text is still unsaved: the disk has theirs.
    app.undo();
    assert!(app.dirty());
    app.check_disk(false);
    assert!(app.disk.ask.is_empty(), "not asked again until it changes again");
}

#[test]
fn the_question_is_a_dialog_in_the_window() {
    let (mut app, path) = on_disk("dialog", "a.dat", "0 A\n");
    app.commit("0 A mine\n".into(), "Edit");
    std::fs::write(&path, "0 A theirs, longer\n").unwrap();
    app.check_disk(false);
    let ctx = egui::Context::default();
    let raw = |events: Vec<Event>| egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1600.0, 1000.0))),
        events,
        ..Default::default()
    };
    ctx.run_ui(raw(vec![]), |ui| app.frame_ui(ui)).drop_without_applying_deltas();
    assert_eq!(app.disk.ask.len(), 1, "still waiting for an answer");
    // Escape keeps the user's text.
    let esc = Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    ctx.run_ui(raw(vec![esc]), |ui| app.frame_ui(ui)).drop_without_applying_deltas();
    assert!(app.disk.ask.is_empty());
    assert_eq!(app.text, "0 A mine\n");
}

#[test]
fn a_file_deleted_on_disk_stays_open_as_not_saved() {
    let (mut app, path) = on_disk("deleted", "a.dat", "0 A\n");
    std::fs::remove_file(&path).unwrap();
    app.check_disk(false);
    assert_eq!(app.text, "0 A\n");
    assert!(app.dirty(), "saving writes it back");
    assert!(app.status.contains("deleted"), "{}", app.status);
    assert!(app.save(false));
    assert!(path.is_file());
}

#[test]
fn a_file_in_another_tab_is_read_again_there() {
    let (mut app, a) = on_disk("tabs", "a.dat", "0 A\n");
    let b = a.with_file_name("b.dat");
    std::fs::write(&b, "0 B\n").unwrap();
    app.open_in_tab(b.clone());
    assert_eq!(app.text, "0 B\n");
    app.check_disk(false);
    std::fs::write(&a, "0 A changed elsewhere\n").unwrap();
    app.check_disk(false);
    assert_eq!(app.text, "0 B\n", "still in b");
    app.activate(0);
    assert_eq!(app.text, "0 A changed elsewhere\n");
    assert!(!app.dirty());
}

#[test]
fn a_subfile_changed_on_disk_is_drawn_again() {
    let part = "0 P\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\ps01.dat\n";
    let dir = std::env::temp_dir().join(format!("ldps-disk-sub-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("s")).unwrap();
    let sub = dir.join("s").join("ps01.dat");
    std::fs::write(&sub, "0 Half\n3 16 0 0 0 1 0 0 0 1 0\n").unwrap();
    std::fs::write(dir.join("p.dat"), part).unwrap();
    let mut app = App::bare(Settings::default(), Keymap::default(), None, Dock::default(), None);
    app.open(dir.join("p.dat"));
    assert_eq!(app.mesh.tris.len(), 1);
    std::fs::write(&sub, "0 Half\n3 16 0 0 0 1 0 0 0 1 0\n3 16 0 0 0 2 0 0 0 2 0\n").unwrap();
    app.check_disk(false);
    assert_eq!(app.mesh.tris.len(), 2);
    assert!(app.status.contains("subfile"), "{}", app.status);
    assert_eq!(app.text, part, "the part itself is untouched");
}

/// A file dropped on the window, as eframe hands it over.
#[derive(Debug)]
struct Drop(PathBuf);

impl egui::DroppedFile for Drop {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

#[test]
fn ldraw_files_dropped_on_the_window_open_in_tabs() {
    let (mut app, a) = on_disk("drop", "a.dat", "0 A\n");
    let b = a.with_file_name("b.ldr");
    let c = a.with_file_name("c.png");
    std::fs::write(&b, "0 B\n").unwrap();
    std::fs::write(&c, "not a part").unwrap();
    let ctx = egui::Context::default();
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1600.0, 1000.0))),
        dropped_files: vec![std::sync::Arc::new(Drop(b.clone())), std::sync::Arc::new(Drop(c.clone()))],
        ..Default::default()
    };
    ctx.run_ui(raw, |ui| app.frame_ui(ui)).drop_without_applying_deltas();
    assert_eq!(app.tabs.list.len(), 2);
    assert_eq!(app.text, "0 B\n", "b.ldr is open");
    assert!(app.status.contains("c.png"), "the picture is not opened: {}", app.status);
}

#[test]
fn an_obj_dropped_on_the_window_is_imported_as_a_new_part() {
    let (mut app, a) = on_disk("drop-obj", "a.dat", "0 A\n");
    let dir = a.parent().unwrap().to_path_buf();
    app.settings.import_folder = dir.join("work").display().to_string();
    let obj = dir.join("mesh.obj");
    std::fs::write(&obj, "o Shell\nusemtl ldraw_4\nv 0 0 0\nv 10 0 0\nv 10 0 10\nv 0 0 10\nf 1 2 3\nf 1 3 4\n").unwrap();
    app.open_dropped(&obj);
    // tex2ldraw's meshes are in LDU and LDraw axes: the window asks nothing new.
    let o = app.obj_import.as_ref().expect("the import window opens");
    assert_eq!(o.place, ldps_core::import::ObjPlacement::default());
    app.finish_obj_import();
    assert!(app.obj_import.is_none());
    assert_eq!(app.path.as_deref(), Some(dir.join("work").join("parts").join("mesh.dat").as_path()));
    assert!(app.text.contains("0 // Base mesh from mesh.obj"), "{}", app.text);
    assert!(app.dirty(), "not saved yet");
    assert!(app.status.starts_with("Opened mesh.dat"), "{}", app.status);
}

#[test]
fn an_obj_from_another_program_is_scaled_and_turned_to_ldraw() {
    let (mut app, a) = on_disk("import-obj", "a.dat", "0 A\n");
    let dir = a.parent().unwrap().to_path_buf();
    app.settings.import_folder = dir.join("work").display().to_string();
    // A 8 mm square lying on the floor (y = 0) of a +Y up program, raised 8 mm.
    let obj = dir.join("tile.obj");
    std::fs::write(&obj, "o Tile\nusemtl Material.001\nv 0 8 0\nv 8 8 0\nv 8 8 8\nv 0 8 8\nf 1 4 3 2\n").unwrap();
    app.ask_obj_import(&obj);
    let o = app.obj_import.as_mut().expect("the import window opens");
    assert_eq!((o.place.scale, o.place.up, o.place.to_origin), (2.5, ldps_core::import::ObjUp::PlusY, true), "millimetres, +Y up");
    o.name = "3070".into();
    // The window draws, and says the size the part will have.
    let ctx = egui::Context::default();
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1600.0, 1000.0))), ..Default::default() };
    ctx.run_ui(raw, |ui| app.frame_ui(ui)).drop_without_applying_deltas();
    assert!(app.obj_import.is_some(), "still open");
    app.finish_obj_import();
    assert_eq!(app.path.as_deref(), Some(dir.join("work").join("parts").join("3070.dat").as_path()));
    // 20 LDU wide, centred, on Y = 0.
    let quad = app.text.lines().find(|l| l.starts_with("4 ")).unwrap_or_else(|| panic!("{}", app.text));
    let n: Vec<f64> = quad.split_whitespace().skip(2).map(|v| v.parse().unwrap()).collect();
    for p in n.chunks(3) {
        assert_eq!(p[0].abs(), 10.0, "{quad}");
        assert_eq!(p[1], 0.0, "{quad}");
        assert_eq!(p[2].abs(), 10.0, "{quad}");
    }
}

#[test]
fn an_obj_without_faces_is_not_imported() {
    let (mut app, a) = on_disk("import-empty-obj", "a.dat", "0 A\n");
    let obj = a.parent().unwrap().join("empty.obj");
    std::fs::write(&obj, "v 0 0 0\n").unwrap();
    app.ask_obj_import(&obj);
    assert!(app.obj_import.is_none());
    assert!(app.status.contains("has no faces"), "{}", app.status);
}

// ------------------------------------------------------------ Merge (M)

#[test]
fn m_opens_the_merge_menu_and_escape_closes_it() {
    let mut h = Harness::new(SQUARE);
    h.hover(h.at([20.0, 20.0, 0.0]));
    h.key(Key::M);
    assert!(h.app.tools.merge_menu.is_some(), "M opens the Merge menu");
    // The menu is drawn beside the view, so draw it here, with Escape.
    let (ctx, rect) = (h.ctx.clone(), h.rect);
    let esc = Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    let raw = egui::RawInput { screen_rect: Some(rect), events: vec![esc], ..Default::default() };
    ctx.run_ui(raw, |ui| h.app.merge_popup(ui, rect)).drop_without_applying_deltas();
    assert!(h.app.tools.merge_menu.is_none());
}

#[test]
fn merge_at_last_selected_follows_the_picking_order() {
    let mut h = Harness::new(SQUARE);
    h.key(Key::Num1);
    h.click(h.at([0.0, 0.0, 0.0]));
    h.click_with(h.at([40.0, 0.0, 0.0]), Modifiers::SHIFT);
    assert_eq!(h.app.sel.verts, vec![v(0.0, 0.0, 0.0), v(40.0, 0.0, 0.0)], "{}", h.app.status);
    add(&mut h, Action::MergeLast);
    assert_eq!(h.body(), vec!["3 16 40 0 0 40 40 0 0 40 0"], "the quad lost a corner");
    assert!(h.app.status.contains("1 quad(s) made triangles"), "{}", h.app.status);
    assert_eq!(h.app.sel.verts, vec![v(40.0, 0.0, 0.0)]);
    h.app.undo();
    assert_eq!(h.body(), vec!["4 16 0 0 0 40 0 0 40 40 0 0 40 0"], "one undo step");
}

#[test]
fn merge_to_nearest_vertex_within_the_limit() {
    let mut h = Harness::new(&format!("{SQUARE}2 24 40.5 -0.5 0 40.5 -20 0\n2 24 20 -5 0 20 -20 0\n"));
    h.key(Key::Num1);
    h.app.sel.verts = vec![v(40.5, -0.5, 0.0), v(20.0, -5.0, 0.0)];
    add(&mut h, Action::MergeNearestVertex);
    let body = h.body();
    assert_eq!(body[1], "2 24 40 0 0 40.5 -20 0", "{body:?}");
    assert_eq!(body[2], "2 24 20 -5 0 20 -20 0", "5 LDU is beyond the default 1 LDU limit");
    assert!(h.app.status.contains("1 had nothing within 1 LDU"), "{}", h.app.status);
    assert_eq!(h.app.sel.verts, vec![v(40.0, 0.0, 0.0), v(20.0, -5.0, 0.0)], "the selection follows");
}

#[test]
fn merge_to_nearest_edge_and_split_the_face() {
    let mut h = Harness::new(&format!("{SQUARE}2 24 20 -0.5 0 20 -20 0\n"));
    h.key(Key::Num1);
    h.click(h.at([20.0, -0.5, 0.0]));
    assert_eq!(h.app.sel.verts, vec![v(20.0, -0.5, 0.0)], "{}", h.app.status);
    add(&mut h, Action::MergeNearestEdgeSplit);
    assert_eq!(h.body(), vec!["4 16 0 0 0 20 0 0 40 40 0 0 40 0", "3 16 20 0 0 40 0 0 40 40 0", "2 24 20 0 0 20 -20 0"]);
    h.app.undo();
    assert_eq!(h.body().len(), 2, "one undo step");
    // Without split the face is left whole.
    h.app.sel.verts = vec![v(20.0, -0.5, 0.0)];
    add(&mut h, Action::MergeNearestEdge);
    assert_eq!(h.body(), vec!["4 16 0 0 0 40 0 0 40 40 0 0 40 0", "2 24 20 0 0 20 -20 0"]);
}

#[test]
fn merge_to_nearest_face() {
    let mut h = Harness::new(&format!("{SQUARE}2 24 10 10 -0.75 10 10 -20\n"));
    h.app.sel.verts = vec![v(10.0, 10.0, -0.75)];
    add(&mut h, Action::MergeNearestFace);
    assert_eq!(h.body()[1], "2 24 10 10 0 10 10 -20");
}

#[test]
fn merge_menu_is_in_the_geometry_menu_with_its_keys() {
    assert_eq!(Action::MergeMenu.default_shortcut().unwrap().logical_key, Key::M);
    assert_eq!(Action::Merge.default_shortcut(), None, "M opens the menu now");
    let s = Action::MergeAverage.default_shortcut().unwrap();
    assert_eq!((s.logical_key, s.modifiers), (Key::M, Modifiers::SHIFT));
}

/// Two squares on top of one long face; the middle vertex sits 0.005 off
/// the long face's top edge: a T-junction that can show a crack.
const T_ROW: &str = "4 16 0 0 0 0 10 0 20 10 0 20 0 0\n4 16 0 10 0 0 20 0 10 20 0 10 10.005 0\n4 16 10 10.005 0 10 20 0 20 20 0 20 10 0\n";

fn geometry_lines(app: &App) -> Vec<String> {
    app.doc.lines.iter().filter(|l| l.kind.is_geometry()).map(|l| l.raw.clone()).collect()
}

#[test]
fn tools_fix_t_junctions_splits_the_face_in_one_undo_step() {
    let mut h = Harness::new(T_ROW);
    let before = h.app.text.clone();
    h.app.run(&h.ctx.clone(), Action::FixTJunctions);
    let lines = geometry_lines(&h.app);
    assert_eq!(lines.len(), 4, "the long face became a triangle and a quad: {lines:?}");
    assert!(lines.iter().filter(|l| l.contains("10 10.005 0")).count() >= 3, "{lines:?}");
    assert!(h.app.status.contains("split 1 face"), "{}", h.app.status);
    h.app.undo();
    assert_eq!(h.app.text, before);
}

#[test]
fn find_t_junctions_selects_the_face_and_fix_all_takes_exact_ones_too() {
    let mut h = Harness::new(T_ROW);
    h.app.run(&h.ctx.clone(), Action::FindTJunctions);
    let first = h.app.doc.lines.iter().position(|l| l.kind.is_geometry()).unwrap();
    assert_eq!(h.app.sel.lines, [first].into(), "{}", h.app.status);
    // Exactly on the edge: Fix leaves it, Fix all splits it.
    let mut h = Harness::new(&T_ROW.replace("10.005", "10"));
    h.app.run(&h.ctx.clone(), Action::FixTJunctions);
    assert_eq!(geometry_lines(&h.app).len(), 3, "{}", h.app.status);
    h.app.run(&h.ctx.clone(), Action::FixAllTJunctions);
    assert_eq!(geometry_lines(&h.app).len(), 4, "{}", h.app.status);
}

#[test]
fn t_junction_warnings_are_an_option_and_overlaps_are_errors() {
    let mut h = Harness::new(T_ROW);
    let has = |app: &App, code: &str| app.issues.iter().any(|i| i.code == code);
    assert!(!has(&h.app, "t-junction"), "off by default");
    h.app.settings.warn_tjunctions = true;
    h.app.apply_other_settings();
    let w = h.app.issues.iter().find(|i| i.code == "t-junction").expect("a warning once switched on");
    assert!(w.fix.is_some());
    // A triangle laid over the long face.
    h.app.set_text(part(&format!("{T_ROW}3 16 1 1 0 5 1 0 1 5 0\n")), true);
    let o = h.app.issues.iter().find(|i| i.code == "overlap").expect("overlap error");
    assert_eq!(o.severity, ldps_core::Severity::Error);
}

// ------------------------------------------------------------ split, subdivide, smooth

#[test]
fn split_edges_cuts_the_face_and_its_line_and_adjusts_afterwards() {
    use crate::actions::Action;
    let mut h = Harness::new(&format!("{SQUARE}2 24 0 0 0 40 0 0\n"));
    h.key(Key::Num2);
    h.app.sel.verts = vec![v(0.0, 0.0, 0.0), v(40.0, 0.0, 0.0)];
    let ctx = h.ctx.clone();
    h.app.run(&ctx, Action::SplitEdges);
    assert_eq!(h.count("4") + h.count("3"), 2, "a quad and a triangle: {:?} ({})", h.body(), h.app.status);
    assert!(h.body().contains(&"2 24 0 0 0 20 0 0".to_string()), "{:?}", h.body());
    assert_eq!(h.app.sel.verts.len(), 3, "the edge and its new point stay selected");
    // The box changes the cuts in place of the last step.
    h.app.geo.split_cuts = 3;
    h.app.adjust_last_tool();
    assert_eq!(h.count("2"), 4, "{:?} ({})", h.body(), h.app.status);
    assert!(h.body().contains(&"2 24 0 0 0 10 0 0".to_string()), "{:?}", h.body());
    h.app.undo();
    assert_eq!(h.count("2"), 1, "one undo step: {:?}", h.body());
}

#[test]
fn subdivide_picks_the_method_and_levels_adjust() {
    use crate::actions::Action;
    let mut h = Harness::new(SQUARE);
    h.key(Key::Num3);
    h.select_faces();
    let ctx = h.ctx.clone();
    h.app.run(&ctx, Action::Subdivide);
    assert_eq!(h.app.geo.subdiv.method, ldps_core::subdiv::Method::CatmullClark);
    // A lone quad: its border stays, so it splits flat into four.
    assert_eq!(h.count("4"), 4, "{:?} ({})", h.body(), h.app.status);
    assert_eq!(h.app.sel.lines.len(), 4, "the new faces are selected");
    h.app.geo.subdiv.levels = 2;
    h.app.adjust_last_tool();
    assert_eq!(h.count("4"), 16, "{:?} ({})", h.body(), h.app.status);
    h.app.undo();
    assert_eq!(h.body(), vec![SQUARE.trim().to_string()]);
}

#[test]
fn smooth_vertices_moves_the_selection_and_adjusts() {
    use crate::actions::Action;
    let body = "3 16 0 0 0 40 0 0 20 20 -10\n3 16 40 0 0 40 40 0 20 20 -10\n3 16 40 40 0 0 40 0 20 20 -10\n3 16 0 40 0 0 0 0 20 20 -10\n";
    let mut h = Harness::new(body);
    h.key(Key::Num1);
    h.app.sel.verts = vec![v(20.0, 20.0, -10.0)];
    let ctx = h.ctx.clone();
    h.app.run(&ctx, Action::SmoothVertices);
    assert_eq!(h.app.sel.verts, vec![v(20.0, 20.0, -5.0)], "{}", h.app.status);
    assert!(h.body().iter().all(|l| l.ends_with("20 20 -5")), "{:?}", h.body());
    h.app.geo.smooth.factor = 1.0;
    h.app.adjust_last_tool();
    assert!(h.body().iter().all(|l| l.ends_with("20 20 0")), "{:?}", h.body());
    h.app.undo();
    assert!(h.body().iter().all(|l| l.ends_with("20 20 -10")), "{:?}", h.body());
}

#[test]
fn fix_all_inserts_missing_header_lines_and_fixes_old_forms() {
    let mut h = Harness::new(&format!("{SQUARE}0 BFC CERTIFY NOCLIP\n0 / a note\n"));
    let codes: Vec<_> = h.app.issues.iter().map(|i| i.code).collect();
    for c in ["header-license", "bfc-mlcad", "body-meta"] {
        assert!(codes.contains(&c), "{c}: {codes:?}");
    }
    h.app.fix_all();
    let text = h.app.doc.to_text();
    assert!(text.contains("0 !LDRAW_ORG Unofficial_Part\n0 !LICENSE Licensed under CC BY 4.0 : see CAreadme.txt\n"), "{text}");
    assert!(text.contains("0 BFC NOCLIP\n") && text.contains("0 // a note\n"), "{text}");
}

// ------------------------------------------------------------ the user's own library

const TRI: &str = "0 T\n3 16 0 0 0 1 0 0 0 1 0\n";

fn write_file(path: &std::path::Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A main library in `LDraw`, and next to it the user's own folder `User`
/// with a part that refers to `refs`. The app has the part open; also the
/// `User` folder.
fn user_library(tag: &str, refs: &[&str]) -> (App, PathBuf) {
    let root = std::env::temp_dir().join(format!("ldps-user-lib-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    write_file(&root.join("LDraw/parts/3001.dat"), TRI);
    write_file(&root.join("LDraw/p/stud.dat"), TRI);
    let user = root.join("User");
    let body: String = refs.iter().map(|r| format!("1 16 0 0 0 1 0 0 0 1 0 0 0 1 {r}\n")).collect();
    write_file(&user.join("parts/mypart.dat"), &format!("0 My part\n{body}"));
    std::fs::create_dir_all(user.join("p")).unwrap();
    let lib = Library::open(&root.join("LDraw")).unwrap();
    let mut app = App::bare(Settings::default(), Keymap::default(), Some(Arc::new(lib)), Dock::default(), None);
    app.open(user.join("parts/mypart.dat"));
    (app, user)
}

/// The problems about files not found, and what the 3D view lacks.
fn not_found(app: &App) -> (Vec<&'static str>, Vec<String>) {
    let codes = app.issues.iter().map(|i| i.code).filter(|c| matches!(*c, "missing-file" | "unsaved-subfile")).collect();
    (codes, app.mesh.missing.clone())
}

const NONE_MISSING: (Vec<&str>, Vec<String>) = (vec![], vec![]);

#[test]
fn a_part_finds_the_files_of_its_own_library() {
    let refs = ["stud.dat", "MyPrim.dat", "48\\myhi.dat", "8\\mylo.dat", "s\\mysub.dat", "other.dat"];
    let (mut app, user) = user_library("find", &refs);
    for f in ["p/myprim.dat", "p/48/myhi.dat", "p/8/mylo.dat", "parts/s/mysub.dat", "parts/other.dat"] {
        write_file(&user.join(f), TRI);
    }
    app.open(user.join("parts/mypart.dat"));
    assert_eq!(not_found(&app), NONE_MISSING);
    assert_eq!(app.mesh.tris.len(), 6);
    // Opened from the part it is the user's own file, not a locked one.
    app.open_subfile(2);
    assert_eq!(app.path.as_deref(), Some(user.join("p/myprim.dat").as_path()), "{}", app.status);
    assert!(!app.tabs.current().locked);
    // A subpart opened on its own finds them too.
    write_file(&user.join("parts/s/mysub.dat"), "0 S\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 myprim.dat\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 48\\myhi.dat\n");
    app.open_in_tab(user.join("parts/s/mysub.dat"));
    assert_eq!(not_found(&app), NONE_MISSING);
}

#[test]
fn a_library_file_saved_somewhere_else_can_be_edited() {
    let (mut app, user) = user_library("saveas", &["stud.dat"]);
    app.open_subfile(app.doc.lines.iter().position(|l| matches!(l.kind, ldps_core::model::Kind::Ref(_))).unwrap());
    assert!(app.tabs.current().locked, "{}", app.status);
    let library = app.path.clone().unwrap();
    assert!(app.save_to(library.clone()));
    assert!(app.tabs.current().locked, "saved in the library itself");
    let copy = user.join("p/mystud.dat");
    assert!(app.save_to(copy.clone()));
    assert!(!app.tabs.current().locked);
    assert_eq!(app.path.as_deref(), Some(copy.as_path()));
    // Under a new name it is a file of its own, no longer the part's stud.
    assert_eq!(app.tab_title(app.tabs.active), "mystud.dat");
    assert!(app.status.contains("still uses stud.dat"), "{}", app.status);
    app.set_text(format!("{TRI}{}", "3 16 0 0 0 2 0 0 0 2 0\n"), false);
    assert_eq!(app.mesh.tris.len(), 2);
    app.activate(0);
    assert_eq!(app.mesh.tris.len(), 1, "the part draws the library's stud");
    // Under the same name it stays the part's subfile.
    app.open_subfile(app.doc.lines.iter().position(|l| matches!(l.kind, ldps_core::model::Kind::Ref(_))).unwrap());
    assert!(app.save_to(user.join("parts/stud.dat")));
    assert_eq!(app.tabs.current().ref_name.as_deref(), Some("stud.dat"));
    assert!(!app.tabs.current().locked);
}

#[test]
fn the_official_file_wins_over_one_in_the_users_p_folder() {
    let (mut app, user) = user_library("order", &["stud.dat"]);
    write_file(&user.join("p/stud.dat"), &format!("{TRI}3 16 0 0 0 2 0 0 0 2 0\n"));
    app.open(user.join("parts/mypart.dat"));
    assert_eq!(app.mesh.tris.len(), 1, "the official stud, with one triangle");
}

#[test]
fn a_missing_file_that_turns_up_in_a_library_clears_the_error() {
    let (mut app, user) = user_library("later", &["mine.dat", "new.dat"]);
    assert_eq!(not_found(&app), (vec!["missing-file"; 2], vec!["mine.dat".into(), "new.dat".into()]));
    // Saved by another program in the user's library, and in the main one.
    write_file(&user.join("p/mine.dat"), TRI);
    write_file(&user.join("../LDraw/p/new.dat"), TRI);
    app.check_disk(false);
    assert_eq!(not_found(&app), NONE_MISSING);
    assert_eq!(app.mesh.tris.len(), 2);
}

#[test]
fn a_missing_file_opened_in_a_tab_is_drawn_and_not_an_error() {
    let (mut app, user) = user_library("open", &["mine.dat", "48\\hi.dat"]);
    let part = app.tabs.current().id;
    // Kept where the part does not look.
    let away = user.join("../elsewhere");
    write_file(&away.join("mine.dat"), TRI);
    write_file(&away.join("48/hi.dat"), TRI);
    app.open_in_tab(away.join("mine.dat"));
    app.open_in_tab(away.join("48/hi.dat"));
    app.activate(app.tabs.index_of(part).unwrap());
    assert_eq!(not_found(&app), (vec!["unsaved-subfile"; 2], vec![]));
    assert_eq!(app.mesh.tris.len(), 2, "drawn from the tabs");
    let said = &app.issues.iter().find(|i| i.code == "unsaved-subfile").unwrap().message;
    assert!(!said.contains("not saved yet"), "both are saved: {said}");
    // The part opens it from where it is.
    app.open_subfile(1);
    assert!(app.path.as_deref().unwrap().ends_with("mine.dat"), "{}", app.status);
    app.activate(app.tabs.index_of(part).unwrap());
    // Saved in the user's p folder, the note goes too.
    let i = (0..app.tabs.list.len()).find(|&i| app.tab_path(i).is_some_and(|p| p.ends_with("mine.dat"))).unwrap();
    app.activate(i);
    app.path = Some(user.join("p/mine.dat"));
    assert!(app.save(false));
    app.activate(app.tabs.index_of(part).unwrap());
    assert_eq!(not_found(&app).0, ["unsaved-subfile"], "only 48\\hi.dat is left");
}

#[test]
fn saving_a_new_subfile_with_its_part_clears_the_note() {
    let (mut app, user) = user_library("save", &["s\\new.dat"]);
    let part = app.tabs.current().id;
    let path = user.join("parts/s/new.dat");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    app.new_subfile_tab("s\\new.dat", path.clone(), TRI.into(), Some(1));
    app.activate(app.tabs.index_of(part).unwrap());
    assert_eq!(not_found(&app), (vec!["unsaved-subfile"], vec![]));
    app.toggle_fold(1);
    // As Ctrl+S does: the part, then what is unfolded in it.
    assert!(app.save(false));
    app.save_unfolded();
    assert!(path.is_file(), "{}", app.status);
    assert_eq!(not_found(&app), NONE_MISSING);
}

// ------------------------------------------------------------ text editor

/// The text pane alone, in a window of 600 x 300.
struct TextPane {
    app: App,
    ctx: egui::Context,
    copied: String,
}

impl TextPane {
    /// `n` lines: "0 line 0", "0 line 1", ...
    fn new(n: usize) -> TextPane {
        let mut app = App::bare(Settings::default(), Keymap::default(), None, Dock::default(), None);
        app.set_text((0..n).map(|i| format!("0 line {i}\n")).collect(), true);
        let mut t = TextPane { app, ctx: egui::Context::default(), copied: String::new() };
        t.frame(vec![], Modifiers::NONE);
        t.frame(vec![], Modifiers::NONE);
        t
    }

    fn frame(&mut self, events: Vec<Event>, mods: Modifiers) {
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(600.0, 300.0));
        let events = std::iter::once(Event::ModifiersChanged(mods)).chain(events).collect();
        let raw = egui::RawInput { screen_rect: Some(rect), events, ..Default::default() };
        let app = &mut self.app;
        let out = self.ctx.run_ui(raw, |ui| app.editor(ui));
        for c in &out.platform_output.commands {
            if let egui::OutputCommand::CopyText(t) = c {
                self.copied = t.clone();
            }
        }
        out.drop_without_applying_deltas();
    }

    /// A double-click on column `col` of a row; what it selected.
    fn double_click(&mut self, row: usize, col: usize) -> String {
        let at = {
            let (galley, at, _) = self.app.agent.text.as_ref().unwrap();
            let r = &galley.rows[row];
            let g = &r.glyphs[col];
            pos2(at.x + r.pos.x + g.pos.x + g.advance_width * 0.3, at.y + r.rect().center().y)
        };
        self.frame(vec![Event::PointerMoved(at)], Modifiers::NONE);
        // Long enough after the last one not to be its third click.
        for _ in 0..40 {
            self.frame(vec![], Modifiers::NONE);
        }
        for pressed in [true, false, true, false] {
            self.frame(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }], Modifiers::NONE);
        }
        self.frame(vec![], Modifiers::NONE);
        self.frame(vec![Event::Copy], Modifiers::NONE);
        std::mem::take(&mut self.copied)
    }

    /// The middle of the line number of an editor row.
    fn number(&self, row: usize) -> Pos2 {
        let (galley, at, _) = self.app.agent.text.as_ref().unwrap();
        pos2(at.x - 12.0, at.y + galley.rows[row].rect().center().y)
    }

    fn drag(&mut self, from: usize, to: usize, mods: Modifiers) {
        let (a, b) = (self.number(from), self.number(to));
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: mods };
        self.frame(vec![Event::PointerMoved(a)], mods);
        self.frame(vec![button(a, true)], mods);
        self.frame(vec![Event::PointerMoved(b)], mods);
        self.frame(vec![button(b, false)], mods);
        self.frame(vec![], Modifiers::NONE);
    }

    fn key(&mut self, key: Key, mods: Modifiers) {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: mods }], mods);
        // egui scrolls over the next frames.
        for _ in 0..3 {
            self.frame(vec![], Modifiers::NONE);
        }
    }

    fn selected(&self) -> Vec<usize> {
        self.app.sel.lines.iter().copied().collect()
    }

    fn top_row(&self) -> usize {
        let (galley, at, clip) = self.app.agent.text.as_ref().unwrap();
        panes::row_at_y(galley, clip.top() - at.y)
    }
}

/// Issue 19.
#[test]
fn a_double_click_selects_a_whole_number_or_file_name() {
    let mut t = TextPane::new(1);
    let line = "1 16 -12.0107 0 3.5 1 0 0 0 1 0 0 0 1 s\\my part-1.dat";
    t.app.set_text(format!("0 A 3-4 word\n{line}\n0 // see 3001s01.dat, -4.5\n"), true);
    t.frame(vec![], Modifiers::NONE);
    t.frame(vec![], Modifiers::NONE);
    for col in [5, 6, 9, 12] {
        assert_eq!(t.double_click(1, col), "-12.0107", "column {col}");
    }
    for part in ["s\\", "part", "-1.dat", "dat"] {
        assert_eq!(t.double_click(1, line.find(part).unwrap()), "s\\my part-1.dat", "{part}");
    }
    assert_eq!(t.double_click(2, 24), "-4.5");
    assert_eq!(t.double_click(0, 9), "word", "words as before");
}

#[test]
fn the_margin_selects_whole_lines() {
    let mut t = TextPane::new(9);
    t.drag(2, 2, Modifiers::NONE);
    assert_eq!(t.selected(), [2]);
    t.drag(2, 5, Modifiers::NONE);
    assert_eq!(t.selected(), [2, 3, 4, 5]);
    t.drag(6, 4, Modifiers::NONE);
    assert_eq!(t.selected(), [4, 5, 6], "upwards");
    t.drag(7, 7, Modifiers::SHIFT);
    assert_eq!(t.selected(), [6, 7], "Shift+click: from where the last one started");
    // The editor has the keyboard, and the lines go without leaving a gap.
    t.key(Key::Delete, Modifiers::NONE);
    assert_eq!(t.app.text, "0 line 0\n0 line 1\n0 line 2\n0 line 3\n0 line 4\n0 line 5\n0 line 8\n");
}

#[test]
fn page_keys_move_through_the_text() {
    let mut t = TextPane::new(200);
    // The mouse over the text and the keyboard nowhere: it only scrolls.
    t.frame(vec![Event::PointerMoved(pos2(300.0, 200.0))], Modifiers::NONE);
    t.key(Key::PageDown, Modifiers::NONE);
    let page = t.top_row();
    assert!((3..40).contains(&page), "{page}");
    assert_eq!(t.selected(), [0usize; 0]);
    t.key(Key::PageUp, Modifiers::NONE);
    assert_eq!(t.top_row(), 0);
    // With the caret in the text it goes along; Shift selects.
    t.drag(1, 1, Modifiers::NONE);
    t.key(Key::PageDown, Modifiers::NONE);
    assert_eq!((t.selected(), t.top_row()), (vec![1 + page], page));
    t.key(Key::PageDown, Modifiers::SHIFT);
    assert_eq!(t.selected(), (1 + page..1 + 2 * page).collect::<Vec<_>>(), "up to the caret, at the start of a line");
    for _ in 0..80 {
        t.key(Key::PageDown, Modifiers::NONE);
    }
    assert_eq!(t.selected(), [200], "the last line");
}

#[test]
fn ctrl_r_inserts_a_subfile_reference() {
    let mut h = Harness::new(SQUARE);
    h.app.cursor_line = h.app.doc.lines.len() - 1;
    h.key_with(Key::R, Modifiers::COMMAND);
    assert_eq!(h.body(), [SQUARE.trim(), "1 16 0 0 0 1 0 0 0 1 0 0 0 1 "]);
    assert_eq!(h.app.jump.map(|j| j.2), Some(true), "the text gets the keyboard, to type the name");
}

#[test]
fn the_two_bfc_views_replace_each_other() {
    let mut h = Harness::new(SQUARE);
    let views = |h: &Harness| (h.app.viewport.options.bfc, h.app.viewport.options.bfc_back);
    h.key_with(Key::B, Modifiers::SHIFT);
    assert_eq!(views(&h), (false, true));
    h.key(Key::B);
    assert_eq!(views(&h), (true, false));
    h.key_with(Key::B, Modifiers::SHIFT);
    assert_eq!(views(&h), (false, true));
    h.key_with(Key::B, Modifiers::SHIFT);
    assert_eq!(views(&h), (false, false));
}

#[test]
fn a_standard_view_or_turning_it_off_ends_a_free_rotation_upright() {
    let mut h = Harness::new(SQUARE);
    h.app.run(&h.ctx.clone(), Action::ToggleFreeOrbit);
    for off in [Action::ViewFront, Action::ToggleFreeOrbit] {
        h.app.viewport.orbit_by(0.3, 2.5);
        assert!(h.app.viewport.camera.up_hint().y > 0.5, "upside down");
        h.app.run(&h.ctx.clone(), off);
        assert_eq!(h.app.viewport.camera.up, None, "{off:?}");
        assert!(h.app.viewport.camera.up_hint().y < 0.0);
    }
    h.app.viewport.orbit_by(0.3, 2.5);
    assert!(h.app.viewport.camera.pitch <= std::f64::consts::FRAC_PI_2, "the usual orbit stops");
}

/// The Selection panel on its own, `width` wide.
struct Panel {
    ctx: egui::Context,
    width: f32,
    /// How far its contents reached past its right edge.
    over: f32,
}

impl Panel {
    fn new(width: f32) -> Panel {
        let ctx = egui::Context::default();
        settings_ui::install_fonts(&ctx);
        Panel { ctx, width, over: 0.0 }
    }

    fn frame(&mut self, h: &mut Harness, events: Vec<Event>) {
        h.time += 0.02;
        let raw = egui::RawInput { screen_rect: Some(h.rect), time: Some(h.time), events, ..Default::default() };
        let (w, over) = (self.width, &mut self.over);
        self.ctx
            .run_ui(raw, |ui| {
                let room = Rect::from_min_size(pos2(10.0, 10.0), egui::vec2(w, 560.0));
                let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(room));
                h.app.selection_ui(&mut ui);
                *over = ui.min_rect().right() - room.right();
            })
            .drop_without_applying_deltas();
    }

    fn key(&mut self, h: &mut Harness, key: Key) {
        self.frame(h, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        self.frame(h, vec![]);
    }

    /// To the X field: past the button that clears the selection.
    fn focus_x(&mut self, h: &mut Harness) {
        self.frame(h, vec![]);
        self.key(h, Key::Tab);
        self.key(h, Key::Tab);
    }

    fn text(&mut self, h: &mut Harness, t: &str) {
        self.frame(h, vec![Event::Text(t.into())]);
    }
}

fn int_vertex(x: i64, y: i64, z: i64) -> Vertex {
    Vertex::new(Dec::from_int(x), Dec::from_int(y), Dec::from_int(z))
}

/// Issue 12: the old point is gone after the edit, and so was the selection.
#[test]
fn typing_a_coordinate_in_the_selection_panel_moves_the_vertex() {
    let mut h = Harness::new(SQUARE);
    h.app.sel.verts = vec![int_vertex(40, 40, 0)];
    let mut p = Panel::new(400.0);
    p.focus_x(&mut h);
    p.text(&mut h, "55");
    p.key(&mut h, Key::Enter);
    assert_eq!(h.body(), ["4 16 0 0 0 40 0 0 55 40 0 0 40 0"]);
    assert_eq!(h.app.sel.verts, [int_vertex(55, 40, 0)], "still selected, to change the next one");
    // Tab applies too, and goes on to Y, which keeps the keyboard.
    let mut p = Panel::new(400.0);
    p.focus_x(&mut h);
    p.text(&mut h, "60,5");
    p.key(&mut h, Key::Tab);
    assert_eq!(h.body(), ["4 16 0 0 0 40 0 0 60.5 40 0 0 40 0"]);
    p.text(&mut h, "30");
    p.key(&mut h, Key::Enter);
    assert_eq!(h.body(), ["4 16 0 0 0 40 0 0 60.5 30 0 0 40 0"]);
    // Esc leaves it as it was.
    let mut p = Panel::new(400.0);
    p.focus_x(&mut h);
    p.text(&mut h, "99");
    p.key(&mut h, Key::Escape);
    assert_eq!(h.body(), ["4 16 0 0 0 40 0 0 60.5 30 0 0 40 0"]);
}

#[test]
fn a_half_typed_coordinate_is_not_given_to_the_next_selection() {
    let mut h = Harness::new(SQUARE);
    h.app.sel.verts = vec![int_vertex(40, 40, 0)];
    let mut p = Panel::new(400.0);
    p.focus_x(&mut h);
    p.text(&mut h, "55");
    h.app.sel.verts = vec![int_vertex(0, 0, 0)];
    p.frame(&mut h, vec![]);
    p.key(&mut h, Key::Enter);
    p.key(&mut h, Key::Tab);
    assert_eq!(h.body(), [SQUARE.trim()]);
}

#[test]
fn the_position_of_a_face_is_its_middle() {
    let mut h = Harness::new(SQUARE);
    h.app.sel.lines = [h.app.doc.lines.len() - 1].into();
    let mut p = Panel::new(400.0);
    p.focus_x(&mut h);
    p.text(&mut h, "30");
    p.key(&mut h, Key::Enter);
    assert_eq!(h.body(), ["4 16 10 0 0 50 0 0 50 40 0 10 40 0"]);
}

#[test]
fn the_selection_panel_fits_its_room() {
    let file = "a_very_long_name_for_a_subfile_that_never_fits_in_a_panel.dat";
    let refs = format!("1 4 -1234.5678 0 0 -1 0 0 0 1 0 0 0 1 {file}\n").repeat(12);
    let mut h = Harness::new(&format!("{SQUARE}2 24 0 0 0 40 0 0\n0 // a comment\n{refs}"));
    let n = h.app.doc.lines.len();
    let first = n - 15;
    let two = vec![int_vertex(40, 40, 0), int_vertex(0, 0, 0)];
    let picks: Vec<(Vec<usize>, Vec<Vertex>)> =
        vec![(vec![], vec![]), (vec![], two[..1].to_vec()), (vec![], two), (vec![first], vec![]), (vec![first + 2], vec![]), ((first..n).collect(), vec![])];
    for width in [190.0, 260.0, 300.0, 369.0, 372.0, 420.0] {
        for (lines, verts) in &picks {
            h.app.sel.lines = lines.iter().copied().collect();
            h.app.sel.verts = verts.clone();
            let mut p = Panel::new(width);
            p.frame(&mut h, vec![]);
            p.frame(&mut h, vec![]);
            assert!(p.over <= 0.5, "{} too wide in {width} with {lines:?} {verts:?}", p.over);
        }
        let mut h = with_floor("panel");
        h.app.click_inner(h.app.doc.lines.iter().position(|l| matches!(l.kind, ldps_core::model::Kind::Ref(_))).unwrap(), 0, false);
        let mut p = Panel::new(width);
        p.frame(&mut h, vec![]);
        p.frame(&mut h, vec![]);
        assert_eq!(h.app.inner_count(), 1);
        assert!(p.over <= 0.5, "{} too wide in {width} inside a subfile", p.over);
    }
}

/// T: hides the panel with the others in its tabs, and brings them back in
/// the same place; behind another tab, it comes to the front instead.
#[test]
fn t_shows_and_hides_the_selection_panel() {
    let mut h = Harness::new(SQUARE);
    let front = |h: &Harness, p| h.app.dock.is_front(p);
    let order = |h: &Harness| serde_json::to_string(&h.app.dock.tree.tiles.find_pane(&Pane::Selection).and_then(|s| h.app.dock.tree.tiles.parent_of(s)).and_then(|t| h.app.dock.tree.tiles.get(t))).unwrap();
    let before = order(&h);
    assert!(front(&h, Pane::Selection));
    h.key(Key::T);
    assert!(!front(&h, Pane::Selection) && !h.app.dock.is_shown(Pane::Colours));
    assert!(front(&h, Pane::View3D) && front(&h, Pane::Text));
    h.key(Key::T);
    assert!(front(&h, Pane::Selection));
    assert_eq!(order(&h), before);
    h.app.dock.show(Pane::Colours);
    assert!(!front(&h, Pane::Selection));
    h.key(Key::T);
    assert!(front(&h, Pane::Selection), "to the front, not hidden");
    // Any panel of a hidden column brings the column back.
    h.key(Key::T);
    h.app.dock.show(Pane::Colours);
    assert!(front(&h, Pane::Colours) && h.app.dock.is_shown(Pane::Selection));
}

/// The field of view is a setting: a tab left before it changed gets it too.
#[test]
fn the_field_of_view_is_the_same_in_every_tab() {
    let mut h = Harness::new(SQUARE);
    h.app.new_tab();
    let fov = |h: &Harness| h.app.viewport.camera.fov_y.to_degrees();
    assert!((fov(&h) - 30.0).abs() < 1e-6);
    h.app.settings.fov_deg = 60.0;
    h.app.apply_view_settings();
    assert!((fov(&h) - 60.0).abs() < 1e-6);
    let other = 1 - h.app.tabs.active;
    h.app.activate(other);
    assert!((fov(&h) - 60.0).abs() < 1e-6);
}

/// Beside the 3D view, hiding the panel does not take the view with it.
#[test]
fn hiding_the_selection_panel_keeps_the_3d_view() {
    let mut h = Harness::new(SQUARE);
    let t = &mut h.app.dock.tree;
    let (view, sel) = (t.tiles.find_pane(&Pane::View3D).unwrap(), t.tiles.find_pane(&Pane::Selection).unwrap());
    let tabs = t.tiles.parent_of(view).unwrap();
    t.move_tile_to_container(sel, tabs, 1, true);
    h.app.dock.show(Pane::Selection);
    h.app.dock.hide_column(Pane::Selection);
    assert!(h.app.dock.is_shown(Pane::View3D) && !h.app.dock.is_shown(Pane::Selection));
}

/// A floor of two quads in a subfile (green, placed at Z 5), with an
/// edge line, and a square of the part itself off to the side.
fn with_floor(tag: &str) -> Harness {
    let dir = std::env::temp_dir().join(format!("ldps-inner-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("s")).unwrap();
    let sub = "0 Sub\n0 BFC CERTIFY CCW\n4 16 0 0 0 20 0 0 20 40 0 0 40 0\n4 16 20 0 0 40 0 0 40 40 0 20 40 0\n2 24 0 0 0 40 0 0\n";
    std::fs::write(dir.join("s").join("sub.dat"), sub).unwrap();
    let mut h = Harness::new("1 2 0 0 5 1 0 0 0 1 0 0 0 1 s\\sub.dat\n4 16 50 0 0 60 0 0 60 40 0 50 40 0\n");
    h.app.path = Some(dir.join("test.dat"));
    h.app.settings.inline_edit = false;
    h.app.rebuild();
    h.key(Key::Num3);
    h
}

const LEFT: &str = "4 2 0 0 5 20 0 5 20 40 5 0 40 5";
const RIGHT: &str = "4 2 20 0 5 40 0 5 40 40 5 20 40 5";

#[test]
fn a_face_inside_a_subfile_is_selected_and_copied() {
    let mut h = with_floor("copy");
    let before = h.body();
    let (left, right, own) = (h.at([10.0, 30.0, 5.0]), h.at([30.0, 30.0, 5.0]), h.at([55.0, 20.0, 0.0]));
    h.click(left);
    assert_eq!(h.app.inner_count(), 1);
    assert!(h.app.sel.lines.is_empty(), "not the whole subfile");
    assert_eq!(h.app.inner_lit()[0].len(), 2, "both triangles of the quad light up");
    h.key_with(Key::C, Modifiers::COMMAND);
    assert_eq!(h.copied.as_deref(), Some(format!("{LEFT}\n").as_str()), "where and in the colour it is drawn");
    // Shift adds and takes off, also faces of the file itself.
    h.click_with(right, Modifiers::SHIFT);
    assert_eq!(h.app.inner_count(), 2);
    h.click_with(left, Modifiers::SHIFT);
    h.click_with(own, Modifiers::SHIFT);
    assert_eq!((h.app.inner_count(), h.app.sel.lines.len()), (1, 1));
    h.key_with(Key::C, Modifiers::COMMAND);
    assert_eq!(h.copied.as_deref(), Some(format!("4 16 50 0 0 60 0 0 60 40 0 50 40 0\n{RIGHT}\n").as_str()));
    // A plain click on the file's own face lets go of it.
    h.click(h.at([52.0, 37.0, 0.0])); // off the gizmo
    assert_eq!((h.app.inner_count(), h.app.sel.lines.len()), (0, 1));
    assert_eq!(h.body(), before, "nothing changed");
}

#[test]
fn copies_of_inner_faces_go_in_the_part_and_are_selected() {
    let mut h = with_floor("dup");
    h.click(h.at([10.0, 30.0, 5.0]));
    h.app.run(&egui::Context::default(), Action::Duplicate);
    assert_eq!(h.body()[1], LEFT);
    assert_eq!((h.app.inner_count(), h.app.sel.lines.len()), (0, 1), "now the copy is selected");
    h.app.undo();
    assert_eq!(h.body().len(), 2);
}

#[test]
fn delete_and_move_leave_inner_faces_alone() {
    let mut h = with_floor("safe");
    let before = h.body();
    h.click(h.at([10.0, 30.0, 5.0]));
    for a in [Action::Delete, Action::Cut, Action::Flip, Action::MirrorX, Action::SnapToGrid] {
        h.app.run(&egui::Context::default(), a);
    }
    assert_eq!(h.body(), before);
}

#[test]
fn edge_lines_inside_a_subfile_are_picked_in_their_own_mode() {
    let mut h = with_floor("edge");
    h.key(Key::Num4);
    h.click(h.at([10.0, 0.0, 5.0]));
    h.key_with(Key::C, Modifiers::COMMAND);
    assert_eq!(h.copied.as_deref(), Some("2 24 0 0 5 40 0 5\n"));
    // Subfile mode still takes the subfile whole.
    h.key(Key::Num7);
    h.click(h.at([10.0, 30.0, 5.0]));
    assert_eq!((h.app.inner_count(), h.app.sel.lines.len()), (0, 1));
}

#[test]
fn a_box_reaches_inside_subfiles_only_without_own_faces() {
    let mut h = with_floor("box");
    h.drag(h.at([2.0, 10.0, 5.0]), h.at([35.0, 30.0, 5.0]));
    assert_eq!((h.app.inner_count(), h.app.sel.lines.len()), (2, 0));
    h.drag(h.at([2.0, 10.0, 5.0]), h.at([15.0, 30.0, 5.0]));
    assert_eq!(h.app.inner_count(), 1);
    h.drag(h.at([2.0, 10.0, 5.0]), h.at([58.0, 30.0, 0.0]));
    assert_eq!((h.app.inner_count(), h.app.sel.lines.len()), (0, 1), "the file's own face only");
}

#[test]
fn isecalc_on_one_face_inside_a_subfile() {
    let mut h = with_floor("isecalc");
    // A slanted face of the part through both faces of the subfile.
    let mut t = h.app.text.clone();
    t = t.trim_end().to_string() + "\n4 16 -5 10 0 45 10 0 45 30 10 -5 30 10\n";
    h.app.set_text(t, false);
    h.app.rebuild();
    let line = h.app.doc.lines.iter().position(|l| matches!(l.kind, ldps_core::model::Kind::Ref(_))).unwrap();
    h.app.click_inner(line, 0, false);
    h.app.run(&egui::Context::default(), Action::Isecalc);
    let added: Vec<String> = h.body().into_iter().filter(|l| l.starts_with("2 ")).collect();
    assert_eq!(added.len(), 1, "{added:?}");
    let x: Vec<f64> = added[0].split(' ').skip(2).step_by(3).map(|n| n.parse().unwrap()).collect();
    assert!(x.iter().all(|&x| (-0.01..=20.01).contains(&x)), "only along the selected face: {added:?}");
    assert_eq!(h.app.inner_count(), 1, "still selected");
}

/// Issue 20.
#[test]
fn adding_shows_the_vertices() {
    let mut h = Harness::new(SQUARE);
    h.key(Key::Num3);
    let at = h.at([40.0, 40.0, 0.0]);
    let shown = |h: &Harness| h.circles.iter().any(|c| c.distance(at) < 1.0);
    assert!(!shown(&h), "not in face mode");
    add(&mut h, Action::AddTriangle);
    h.hover(pos2(5.0, 5.0));
    assert!(shown(&h));
    h.key(Key::Escape);
    h.hover(pos2(6.0, 5.0));
    assert!(!shown(&h), "and off again after it");
}

/// Issue 22.
#[test]
fn the_selection_panel_measures_and_copies() {
    let mut h = Harness::new("2 24 0 0 0 3 0 4\n2 24 0 0 0 0 5 0\n");
    let first = h.app.doc.lines.len() - 2;
    h.app.sel.lines = [first].into();
    for w in [200.0, 280.0, 400.0] {
        let mut p = Panel::new(w);
        p.frame(&mut h, vec![]);
        p.frame(&mut h, vec![]);
        assert!(p.over <= 0.5, "{w}: {} too wide", p.over);
    }
    h.app.run(&egui::Context::default(), Action::Measure);
    assert_eq!(h.app.status, "Length 5 · Along X 3, Y 0, Z 4");
    h.app.sel.lines = [first, first + 1].into();
    h.app.run(&egui::Context::default(), Action::Measure);
    assert_eq!(h.app.status, "Angle 90° · Projected XY 90°, XZ –, YZ 90°");
}

/// Issue 16: a file with nothing but subfiles.
#[test]
fn subfile_vertices_show_and_copy_as_helpers() {
    let mut h = with_floor("verts");
    h.app.settings.inline_edit = true;
    h.app.set_text("1 2 0 0 5 1 0 0 0 1 0 0 0 1 s\\sub.dat\n".into(), false);
    h.app.rebuild();
    h.key(Key::Num1);
    let at = h.at([40.0, 40.0, 5.0]);
    assert!(h.circles.iter().any(|c| c.distance(at) < 1.0), "drawn without any vertex of the file's own");
    // A click on a subfile of one's own edits it in place; on a primitive it
    // picks the vertex.
    h.app.sel.verts = vec![h.app.sub_vertices().iter().find(|(v, _)| v.f() == [40.0, 40.0, 5.0]).unwrap().0];
    h.key_with(Key::C, Modifiers::COMMAND);
    assert_eq!(h.copied.as_deref(), Some("0 !LPE VERTEX 40 40 5\n"));
    h.app.paste_text("0 !LPE VERTEX 40 40 5\n");
    assert!(h.app.text.contains("0 !LPE VERTEX 40 40 5"), "{}", h.app.status);
}

/// Issue 23.
#[test]
fn flipping_a_flat_subfile_changes_its_matrix() {
    let mut h = with_floor("flip");
    h.app.sel.lines = [h.app.doc.lines.iter().position(|l| matches!(l.kind, ldps_core::model::Kind::Ref(_))).unwrap()].into();
    let before = h.body();
    h.app.run(&egui::Context::default(), Action::Flip);
    assert_eq!(h.body()[0], "1 2 0 0 5 1 0 0 0 1 0 0 0 -1 s\\sub.dat");
    assert!(!h.app.text.contains("INVERTNEXT"));
    h.app.run(&egui::Context::default(), Action::Flip);
    assert_eq!(h.body(), before, "and back");
}

#[test]
fn an_inner_selection_ends_when_its_line_changes() {
    let mut h = with_floor("stale");
    h.click(h.at([10.0, 30.0, 5.0]));
    let t = h.app.text.replace("1 2 0 0 5", "0 // new\n1 2 0 0 5");
    h.app.set_text(t, false);
    h.app.tidy_inner();
    assert_eq!(h.app.inner_count(), 0);
}

/// Issue 14.
#[test]
fn delete_removes_a_helper_vertex() {
    let helper = "0 !LPE VERTEX 60 20 0";
    let mut h = Harness::new(&format!("{SQUARE}{helper}\n"));
    let p = h.at([60.0, 20.0, 0.0]);
    h.key(Key::Num1);
    h.click(p);
    assert_eq!(h.app.sel.verts.len(), 1);
    h.key(Key::Delete);
    assert_eq!(h.body(), [SQUARE.trim()]);
    // Selected in the text; and at a corner, it goes with what is there.
    let mut h = Harness::new(&format!("{SQUARE}{helper}\n"));
    h.app.sel.lines = [h.app.doc.lines.len() - 1].into();
    h.app.delete_selection();
    assert_eq!(h.body(), [SQUARE.trim()]);
}

/// Dragging X, Y or Z in the Selection panel moves the part all the way.
#[test]
fn dragging_a_coordinate_moves_the_part_at_once() {
    for one_vertex in [true, false] {
        let mut h = Harness::new("3 16 0 0 0 80 0 0 0 80 0\n");
        let tri = h.app.doc.lines.len() - 1;
        if one_vertex {
            h.app.sel.verts = vec![h.app.doc.lines[tri].kind.vertices()[1]];
        } else {
            h.app.sel.lines = [tri].into();
        }
        let start = h.app.text.clone();
        let mut p = Panel::new(280.0);
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let mut drag = |h: &mut Harness, end: Vec<Event>| {
            p.frame(h, vec![]);
            p.frame(h, vec![]);
            // Right of "X", in the first of the three fields.
            let top = p.ctx.data(|d| d.get_temp::<f32>(egui::Id::unique("ldps-x-field"))).expect("the X field");
            let at = pos2(60.0, top + 16.0);
            p.frame(h, vec![Event::PointerMoved(at)]);
            p.frame(h, vec![button(at, true)]);
            let mut seen = vec![h.app.text.clone()];
            for i in 1..=4 {
                p.frame(h, vec![Event::PointerMoved(at + egui::vec2(20.0 * i as f32, 0.0))]);
                seen.push(h.app.text.clone());
            }
            assert_eq!(seen[0], start, "a press alone moves nothing");
            assert!(seen[1..].windows(2).all(|w| w[0] != w[1]), "it follows the mouse: {seen:?}");
            assert!(h.app.dragging_field());
            p.frame(h, end);
            p.frame(h, vec![button(at, false)]);
            p.frame(h, vec![]);
            assert!(!h.app.dragging_field());
            seen.pop().unwrap()
        };
        let last = drag(&mut h, vec![]);
        assert_eq!(h.app.text, last, "letting go keeps it");
        assert!(if one_vertex { h.app.sel.verts.len() == 1 } else { h.app.sel.lines.contains(&tri) });
        h.app.run(&egui::Context::default(), Action::Undo);
        assert_eq!(h.app.text, start, "one undo step for the whole drag");
        if one_vertex {
            h.app.sel.verts = vec![h.app.doc.lines[tri].kind.vertices()[1]];
        }
        let steps = h.app.history.undo_labels().len();
        let esc = Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        drag(&mut h, vec![esc]);
        assert_eq!(h.app.text, start, "Esc puts it back");
        assert_eq!(h.app.history.undo_labels().len(), steps);
    }
}

/// No button of a bar runs off its panel, however narrow.
#[test]
fn the_bars_wrap_in_a_narrow_panel() {
    let mut h = Harness::new("3 16 0 0 0 80 0 0 0 80 0\n");
    let mut bad = vec![];
    for review in [false, true] {
        if review {
            h.app.set_workspace(crate::dock::Workspace::Review);
        }
        for w in (120..=900).step_by(13).map(|w| w as f32) {
            for bar in ["text", "view", "draw"] {
                h.app.tools.draw.on = bar == "draw";
                let ctx = egui::Context::default();
                let mut over = 0.0;
                for _ in 0..3 {
                    let raw = egui::RawInput { screen_rect: Some(h.rect), ..Default::default() };
                    ctx.run_ui(raw, |ui| {
                        let room = Rect::from_min_size(pos2(200.0, 10.0), egui::vec2(w, 560.0));
                        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(room));
                        if bar == "text" { h.app.text_bar(&mut ui) } else { h.app.view_header(&mut ui) }
                        let r = ui.min_rect();
                        over = (r.right() - room.right()).max(room.left() - r.left());
                    })
                    .drop_without_applying_deltas();
                }
                if over > 0.5 {
                    bad.push(format!("{bar} {w}: {over}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

/// Nor does anything in the other panels.
#[test]
fn every_panel_fits_a_narrow_sidebar() {
    use crate::dock::Pane;
    let mut h = Harness::new("3 16 0 0 0 80 0 0 0 80 0\n4 16 0 0 0 40 0 0 40 40 9 0 40 0\n");
    h.app.sel.lines = [h.app.doc.lines.len() - 1].into();
    h.app.run(&egui::Context::default(), Action::Flip);
    h.app.find.open = true;
    h.app.find.replace = true;
    let mut bad = vec![];
    for pane in [
        Pane::Text,
        Pane::Problems,
        Pane::Selection,
        Pane::Tools,
        Pane::Library,
        Pane::Colours,
        Pane::Primitives,
        Pane::History,
        Pane::Header,
        Pane::Review,
    ] {
        for w in [220.0, 260.0, 300.0, 340.0] {
            let ctx = egui::Context::default();
            settings_ui::install_fonts(&ctx);
            let mut over = 0.0;
            for _ in 0..3 {
                let raw = egui::RawInput { screen_rect: Some(h.rect), ..Default::default() };
                ctx.run_ui(raw, |ui| {
                    let room = Rect::from_min_size(pos2(10.0, 10.0), egui::vec2(w, 560.0));
                    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(room));
                    h.app.pane_ui(&mut ui, pane);
                    over = ui.min_rect().right() - room.right();
                })
                .drop_without_applying_deltas();
            }
            if over > 0.5 {
                bad.push(format!("{pane:?} {w}: {over}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

/// Issue 27: a gap too small for the Edger to see still shows close up.
#[test]
fn vertices_that_almost_meet_show_however_close() {
    let mut h = with_floor("near27");
    let at = |x: &str| format!("1 16 0 0 5 1 0 0 0 1 0 0 0 1 s\\sub.dat\n3 16 {x} 40 5 80 40 5 80 80 5\n");
    for (x, marks) in [("40.0001", 1), ("40.0008", 1), ("40.00005", 0), ("40", 0), ("40.02", 0), ("40.001", 1)] {
        h.app.set_text(at(x), false);
        h.app.rebuild();
        assert_eq!(h.app.near_misses().len(), marks, "{x}");
    }
}

/// Issue 35: lines of a new subfile end as those of other files, and what is
/// selected afterwards is the line that refers to it.
#[test]
fn moving_to_a_new_subfile_selects_its_line_and_saves_clean_line_endings() {
    let (mut app, path) = on_disk("newsub", "part.dat", "0 A\n0 Name: part.dat\n0 BFC CERTIFY CCW\n\n3 4 0 0 0 1 0 0 0 1 0\n3 16 0 0 0 2 0 0 0 2 0\n3 16 0 0 0 3 0 0 0 3 0\n3 16 0 0 0 4 0 0 0 4 0\n");
    app.sel.lines = [5, 6].into();
    app.run(&egui::Context::default(), Action::MakeSubfile);
    let lines: Vec<&str> = app.sel.lines.iter().map(|&l| app.doc.lines[l].raw.as_str()).collect();
    assert_eq!(lines, ["1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\parts01.dat"], "{}", app.status);
    let i = app.tabs.list.iter().position(|t| t.ref_name.is_some()).unwrap();
    app.activate(i);
    let to = path.with_file_name("parts01.dat");
    assert!(app.save_to(to.clone()));
    let bytes = std::fs::read(&to).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.contains("3 16 0 0 0 2 0 0 0 2 0\r\n") && !text.contains("\r\r"), "{text:?}");
    assert!(text.contains("0 Name: s\\parts01.dat\r\n"), "{text:?}");
}

/// Issue 34.
#[test]
fn save_as_puts_the_new_file_name_on_the_name_line() {
    let (mut app, path) = on_disk("rename", "old.dat", "0 A\n0 Name: s\\old.dat\n3 16 0 0 0 1 0 0 0 1 0\n");
    let new = path.with_file_name("New one.dat");
    assert!(app.save_to(new.clone()));
    assert!(std::fs::read_to_string(&new).unwrap().contains("0 Name: s\\New one.dat\n"));
    assert!(app.text.contains("0 Name: s\\New one.dat\n") && !app.dirty());
    assert!(std::fs::read_to_string(&path).unwrap().contains("old.dat"), "the old file stays as it was");
    app.undo();
    assert!(app.text.contains("0 Name: s\\old.dat\n") && app.dirty(), "one undo step");
    // An ordinary save leaves the line alone.
    assert!(app.save_to(new.clone()));
    assert!(app.text.contains("0 Name: s\\old.dat\n"));
    // A file holding several has a name for each.
    app.set_text("0 FILE a.ldr\n0 A\n0 Name: a.ldr\n0 FILE b.ldr\n0 B\n0 Name: b.ldr\n".into(), false);
    let mpd = path.with_file_name("all.mpd");
    assert!(app.save_to(mpd));
    assert!(app.text.contains("0 Name: a.ldr"));
}

/// Issue 30: selecting with the mouse past the top or bottom of the text.
#[test]
fn selecting_text_past_the_edge_scrolls() {
    let mut t = TextPane::new(200);
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let at = |t: &TextPane, row: usize| t.number(row) + egui::vec2(40.0, 0.0);
    t.app.jump = Some((100, 100, false));
    for _ in 0..40 {
        t.frame(vec![], Modifiers::NONE);
    }
    for (dy, up) in [(-30.0, true), (330.0, false)] {
        let top = t.top_row();
        assert!(top > 20 && top < 150, "{top}");
        let from = top + 4;
        let p = at(&t, from);
        t.frame(vec![Event::PointerMoved(p)], Modifiers::NONE);
        t.frame(vec![button(p, true)], Modifiers::NONE);
        let out = pos2(p.x, dy);
        t.frame(vec![Event::PointerMoved(out)], Modifiers::NONE);
        // Held still there: it goes on.
        for _ in 0..30 {
            t.frame(vec![], Modifiers::NONE);
        }
        let now = t.top_row();
        assert!(if up { now + 5 < top } else { now > top + 5 }, "from {top} to {now}");
        let sel = t.selected();
        assert!(sel.contains(&from) || sel.contains(&(from - 1)), "{sel:?}");
        assert!(if up { sel[0] <= now + 1 } else { *sel.last().unwrap() >= now + 5 }, "{sel:?} at {now}");
        t.frame(vec![button(out, false)], Modifiers::NONE);
        for _ in 0..40 {
            t.frame(vec![], Modifiers::NONE);
        }
    }
}

/// Issue 31: going to a line shows its start.
#[test]
fn going_to_a_long_line_shows_its_start() {
    let mut t = TextPane::new(3);
    let long = format!("0 {}\n", "word ".repeat(60));
    t.app.set_text(long.repeat(80), true);
    for row in [70, 5] {
        t.app.jump = Some((row, row, false));
        for _ in 0..60 {
            t.frame(vec![], Modifiers::NONE);
        }
        let (_, at, clip) = t.app.agent.text.as_ref().unwrap();
        assert!(at.x >= clip.left(), "the start is in view: {} {}", at.x, clip.left());
        assert!((t.top_row()..t.top_row() + 25).contains(&row), "{row} {}", t.top_row());
    }
}

/// Issue 21: vertices of the file and of a subfile that almost meet.
#[test]
fn near_misses_show_and_the_unificator_joins_them() {
    let mut h = with_floor("near");
    h.app.set_text("1 16 0 0 5 1 0 0 0 1 0 0 0 1 s\\sub.dat\n3 16 40.004 40 5 80 40 5 80 80 5\n".into(), false);
    h.app.rebuild();
    assert_eq!(h.app.near_misses().len(), 1, "{:?}", h.app.near_misses());
    h.app.geo.near_miss = 0.003;
    assert!(h.app.near_misses().is_empty());
    h.app.geo.near_miss = 0.01;
    h.app.geo.unify_tolerance = 0.01;
    h.app.run(&egui::Context::default(), Action::Unificator);
    assert!(h.app.text.contains("3 16 40 40 5 80 40 5 80 80 5"), "{} {}", h.app.text, h.app.status);
    assert!(h.app.near_misses().is_empty());
}

#[test]
fn the_only_file_tab_has_a_close_cross() {
    let mut app = App::bare(Settings::default(), Keymap::default(), None, Dock::default(), None);
    app.set_text(part(SQUARE), true);
    let ctx = egui::Context::default();
    let mut time = 0.0;
    let mut frame = |app: &mut App, events: Vec<Event>| {
        time += 0.02;
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(600.0, 200.0)));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect, time: Some(time), events, ..Default::default() }, |ui| app.tab_strip(ui));
        out.textures_delta.clear();
        // The cross: two diagonal lines through one middle.
        let lines: Vec<Pos2> = out.shapes.iter().filter_map(|s| if let egui::Shape::LineSegment { points: p, .. } = &s.shape { Some(p[0].lerp(p[1], 0.5)) } else { None }).collect();
        (lines.len() == 2 && lines[0].distance(lines[1]) < 0.01).then(|| lines[0])
    };
    let at = frame(&mut app, vec![]).expect("a cross");
    frame(&mut app, vec![Event::PointerMoved(at)]);
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    frame(&mut app, vec![press(true)]);
    frame(&mut app, vec![press(false)]);
    assert!(app.queued.contains(&Action::CloseTab));
}

/// The bars of the 3D view, driven on their own: every named control and
/// where it is.
struct Bars {
    ctx: egui::Context,
    width: f32,
    time: f64,
}

impl Bars {
    fn new(width: f32) -> Bars {
        let ctx = egui::Context::default();
        settings_ui::install_fonts(&ctx);
        ctx.enable_accesskit();
        Bars { ctx, width, time: 0.0 }
    }

    /// The view's rectangle, under the bar.
    fn view(&self) -> Rect {
        Rect::from_min_size(pos2(50.0, 38.0), egui::vec2(self.width, 500.0))
    }

    fn frame(&mut self, app: &mut App, events: Vec<Event>) -> std::collections::BTreeMap<String, Rect> {
        self.time += 0.05;
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(1400.0, 700.0));
        let raw = egui::RawInput { screen_rect: Some(screen), time: Some(self.time), events, ..Default::default() };
        let view = self.view();
        let out = self.ctx.run_ui(raw, |ui| {
            let room = Rect::from_min_max(pos2(view.left(), 5.0), view.right_top());
            app.view_header(&mut ui.new_child(egui::UiBuilder::new().max_rect(room)));
            app.tool_column(ui, view);
            app.subfile_bar(ui, view);
        });
        let mut found = std::collections::BTreeMap::new();
        let nodes = out.platform_output.accesskit_update.as_ref().map(|u| u.nodes.as_slice()).unwrap_or_default();
        for (_, n) in nodes {
            if let (Some(name), Some(b)) = (n.label(), n.bounds()) {
                found.insert(name.to_string(), Rect::from_min_max(pos2(b.x0 as f32, b.y0 as f32), pos2(b.x1 as f32, b.y1 as f32)));
            }
        }
        out.drop_without_applying_deltas();
        found
    }

    /// The controls, once laid out.
    fn all(&mut self, app: &mut App) -> std::collections::BTreeMap<String, Rect> {
        self.frame(app, vec![]);
        self.frame(app, vec![])
    }

    fn click(&mut self, app: &mut App, name: &str) {
        let all = self.all(app);
        let p = all.get(name).unwrap_or_else(|| panic!("no {name:?} in {:?}", all.keys())).center();
        let press = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.frame(app, vec![Event::PointerMoved(p)]);
        self.frame(app, vec![press(true)]);
        self.frame(app, vec![press(false)]);
        for a in std::mem::take(&mut app.queued) {
            app.run(&self.ctx.clone(), a);
        }
    }
}

/// The bar stays one row and inside the view, and nothing in the bars moves
/// when something else is chosen.
#[test]
fn nothing_in_the_bars_moves() {
    use crate::settings::PartAround;
    for width in [1200.0, 950.0, 720.0, 620.0, 480.0, 430.0] {
        let mut h = with_subfile(&format!("bars{width}"));
        h.app.settings.inline_edit = true;
        h.frame(vec![]);
        h.click_with(h.at([10.0, 10.0, 0.0]), Modifiers::COMMAND);
        assert!(h.app.tabs.current().root.is_some());
        let mut bars = Bars::new(width);
        let start = bars.all(&mut h.app);
        assert!(start.contains_key("Part around it: Hidden") && start.contains_key("Overlays") && start.contains_key("Draw"), "{:?}", start.keys());
        type Change = (&'static str, fn(&mut App));
        let changes: [Change; 12] = [
            ("vertices", |a| a.tools.mode = EditMode::Vertices),
            ("faces", |a| a.tools.select_only(tools::T_FACES)),
            ("normal", |a| a.tools.orient = Orient::Normal),
            ("cursor", |a| a.settings.pivot_cursor = true),
            ("grid", |a| a.tools.grid = 0.01),
            ("no grid", |a| a.tools.grid = 0.0),
            ("draw", |a| a.tools.draw.on = true),
            ("plane", |a| a.tools.draw.plane_choice = draw::PlaneChoice::World(1)),
            ("no snap", |a| a.settings.snap = false),
            ("solid", |a| a.set_part_around(PartAround::Solid)),
            ("hidden", |a| a.set_part_around(PartAround::Hidden)),
            ("faded", |a| a.set_part_around(PartAround::Faded)),
        ];
        for (what, change) in changes {
            change(&mut h.app);
            let now = bars.all(&mut h.app);
            for (name, r) in &now {
                if let Some(was) = start.get(name) {
                    assert!((was.min - r.min).length() < 0.6 && (was.max - r.max).length() < 0.6, "{width}, {what}: {name} moved from {was} to {r}");
                }
                let v = bars.view();
                assert!(r.left() >= v.left() - 0.6 && r.right() <= v.right() + 0.6, "{width}, {what}: {name} at {r} is outside");
                let header = r.top() < v.top();
                assert!(!header || (r.top() >= 4.9 && r.bottom() <= 33.1), "{width}, {what}: {name} at {r} is on another row");
            }
            if what != "draw" && what != "plane" {
                let gone: Vec<_> = start.keys().filter(|k| !now.contains_key(*k) && !["Orientation", "Pivot"].contains(&k.as_str())).collect();
                assert!(gone.is_empty(), "{width}, {what}: {gone:?} went away");
            }
        }
        // Nor do two controls of the header or the subfile bar overlap.
        let names: Vec<_> = start.iter().collect();
        for (i, (a, ra)) in names.iter().enumerate() {
            for (b, rb) in &names[i + 1..] {
                let shared = ra.intersect(**rb);
                assert!(shared.width() <= 0.6 || shared.height() <= 0.6, "{width}: {a} {ra} is over {b} {rb}");
            }
        }
    }
}

#[test]
fn the_bars_buttons_do_what_they_say() {
    use crate::settings::PartAround;
    let mut h = with_subfile("barclicks");
    h.app.settings.inline_edit = true;
    h.frame(vec![]);
    h.click_with(h.at([10.0, 10.0, 0.0]), Modifiers::COMMAND);
    let mut bars = Bars::new(950.0);
    // The tools: one at a time, Select puts them away.
    let app = &mut h.app;
    bars.click(app, "Rotate");
    assert_eq!(app.tools.gizmo, Some(Xform::Rotate));
    bars.click(app, "Draw");
    assert!(app.tools.draw.on && app.tools.draw.add.is_none());
    bars.click(app, "Move");
    assert!(!app.tools.draw.on, "another tool ends drawing");
    assert_eq!(app.tools.gizmo, Some(Xform::Move));
    bars.click(app, "Select");
    assert_eq!(app.tools.gizmo, None);
    // The bar.
    bars.click(app, "Faces");
    assert!(app.tools.selects(tools::T_FACES));
    let snap = app.settings.snap;
    bars.click(app, "Snapping");
    assert_ne!(app.settings.snap, snap);
    bars.click(app, "Snapping options");
    bars.click(app, "0.5");
    assert_eq!(app.tools.grid, 0.5);
    bars.click(app, "Snapping options"); // it stays open until then
    // Inside the subfile.
    for a in PartAround::ALL {
        bars.click(app, &format!("Part around it: {}", a.label()));
        assert_eq!(app.settings.part_around, a);
    }
    let back = bars.all(app).into_keys().find(|k| k.starts_with("Back to")).unwrap();
    bars.click(app, &back);
    assert!(app.tabs.current().root.is_none(), "back in the part");
    assert!(!bars.all(app).contains_key("Part around it: Hidden"), "and the bar is gone");
}

/// A click on the subfile through the faded part stays in the subfile; with
/// the part solid it goes back to the part.
#[test]
fn a_faded_part_hides_nothing_from_a_click() {
    use crate::settings::PartAround;
    for (a, stays) in [(PartAround::Faded, true), (PartAround::Solid, false)] {
        let mut h = with_subfile(&format!("through{stays}"));
        // The part's own face is in front of the subfile's (nearer the eye).
        h.app.set_text(part("1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\sub.dat\n3 16 0 0 -5 40 0 -5 0 40 -5\n2 24 0 0 0 0 0 1"), true);
        h.app.settings.inline_edit = true;
        h.app.tools.mode = EditMode::Primitives;
        h.app.tools.select_only(tools::T_FACES);
        h.app.settings.part_around = a;
        let i = h.app.doc.lines.iter().position(|l| l.raw.starts_with("1 16")).unwrap();
        h.app.open_subfile(i);
        assert!(h.app.tabs.current().root.is_some());
        h.frame(vec![]);
        h.click(h.at([12.0, 12.0, 0.0]));
        assert_eq!(h.app.tabs.current().root.is_some(), stays, "{a:?}");
    }
}

/// Hidden leaves only the copy being edited, in its place.
#[test]
fn a_hidden_part_takes_the_other_copies_with_it() {
    use crate::settings::PartAround;
    let mut h = with_subfile("copies");
    h.app.set_text(part("1 16 5 0 0 1 0 0 0 1 0 0 0 1 s\\sub.dat\n1 16 60 0 0 1 0 0 0 1 0 0 0 1 s\\sub.dat\n"), true);
    h.app.settings.inline_edit = true;
    let i = h.app.doc.lines.iter().rposition(|l| l.raw.starts_with("1 16")).unwrap();
    h.app.open_subfile(i);
    assert_eq!(h.app.mesh.tris.len(), 2);
    let shown = h.app.mesh.owners[h.app.mesh.active_owner.unwrap() as usize].clone();
    let place = h.app.viewport.model;
    h.app.set_part_around(PartAround::Hidden);
    assert_eq!(h.app.mesh.tris.len(), 1, "one copy");
    assert_eq!((h.app.mesh.active_instance, h.app.mesh.instances.len()), (Some(1), 2));
    assert_eq!(h.app.viewport.model, place, "where it was");
    assert_eq!(h.app.mesh.owners[h.app.mesh.active_owner.unwrap() as usize], shown);
}

#[test]
fn every_conditional_line_shows_while_adding_them() {
    // Two faces with a soft fold between them: the Edger adds a conditional line.
    let mut h = Harness::new("4 16 0 0 0 40 0 0 40 40 0 0 40 0\n4 16 40 0 0 80 0 5 80 40 5 40 40 0\n");
    assert!(!h.app.adding_conds());
    h.app.run_geo(Action::Edger);
    assert!(h.app.text.lines().any(|l| l.starts_with("5 ")), "{}", h.app.text);
    assert!(h.app.adding_conds());
    h.app.sel.lines = [7].into();
    assert!(!h.app.adding_conds(), "until something else is selected");
    h.app.begin_add(add::AddKind::Cond);
    assert!(h.app.adding_conds());
    h.app.end_add();
    assert!(!h.app.adding_conds());
}

#[test]
fn flatten_and_its_box() {
    // A dented square: its middle vertex sticks out.
    let body = "3 16 0 0 0 40 0 0 20 20 -0.5\n3 16 40 0 0 40 40 0 20 20 -0.5\n3 16 40 40 0 0 40 0 20 20 -0.5\n3 16 0 40 0 0 0 0 20 20 -0.5\n";
    let mut h = Harness::new(body);
    let ctx = h.ctx.clone();
    h.key(Key::Num1);
    h.app.sel.verts = vec![v(20.0, 20.0, -0.5)];
    h.app.run(&ctx, Action::Flatten);
    assert!(h.body().iter().all(|l| l.ends_with("20 20 0")), "{:?} {}", h.body(), h.app.status);
    assert_eq!(h.app.sel.verts, vec![v(20.0, 20.0, 0.0)]);
    h.app.undo();
    // All its faces, turned to an angle: nothing around, so all points move.
    h.key(Key::Num3);
    h.select_faces();
    h.app.run(&ctx, Action::Flatten);
    let t = h.app.geo.plane.unwrap();
    assert_eq!(t.facing, 2);
    let mut t = ldps_core::flatten::Tilt::square(2);
    t.turned[0] = 45.0;
    h.app.geo.flatten.plane = Some(t);
    h.app.geo.flatten.limit = 100.0;
    h.app.adjust_last_tool();
    let c = |i: usize| h.app.doc.lines[i].kind.vertices().iter().map(|v| v.f()).collect::<Vec<_>>();
    let first = h.app.doc.lines.iter().position(|l| matches!(l.kind, ldps_core::model::Kind::Tri(_))).unwrap();
    for q in (first..first + 4).flat_map(c) {
        // Halfway from +Z to -Y, as Rotate turns: z grows with y.
        assert!((q[1] - 20.0 - q[2]).abs() < 0.2, "{q:?} {}", h.app.status);
    }
    assert_eq!(h.app.sel.lines.len(), 4, "the faces stay selected");
    h.frame(vec![]);
    h.app.undo();
    assert_eq!(h.body().join("\n") + "\n", body, "one undo step");
    // Next time it is worked out again, but the limit is remembered.
    h.app.run(&ctx, Action::Flatten);
    assert_eq!((h.app.geo.flatten.plane, h.app.geo.flatten.limit), (None, 100.0));
}

#[test]
fn make_round_and_its_box() {
    let p = |k: usize, y: f64, out: f64| {
        let a = k as f64 * std::f64::consts::TAU / 16.0;
        format!("{:.4} {y} {:.4}", (13.0 + out) * a.cos(), (13.0 + out) * a.sin())
    };
    let mut body = String::new();
    for k in 0..16 {
        for j in 0..2 {
            let q = |k: usize, j: usize| p(k % 16, j as f64 * 10.0, if j == 1 && (k % 16).is_multiple_of(3) { 0.4 } else { 0.0 });
            body += &format!("4 16 {} {} {} {}\n", q(k, j), q(k + 1, j), q(k + 1, j + 1), q(k, j + 1));
        }
    }
    let mut h = Harness::new(&body);
    let ctx = h.ctx.clone();
    h.key(Key::Num3);
    h.select_faces();
    h.app.run(&ctx, Action::MakeRound);
    let radii = |h: &Harness| -> Vec<f64> {
        h.app.doc.lines.iter().filter(|l| matches!(l.kind, ldps_core::model::Kind::Quad(_))).flat_map(|l| l.kind.vertices().iter().map(|v| v.f())).map(|q| q[0].hypot(q[2])).collect()
    };
    let c = h.app.geo.cylinder.unwrap();
    assert_eq!((c.axis, c.radius, c.middle), (1, 13.0, [0.0; 3]), "{}", h.app.status);
    assert!(radii(&h).iter().all(|r| (r - 13.0).abs() < 0.001));
    h.frame(vec![]);
    h.app.geo.round.radius = Some(13.5);
    h.app.adjust_last_tool();
    assert!(radii(&h).iter().all(|r| (r - 13.5).abs() < 0.001), "{}", h.app.status);
    h.app.undo();
    assert_eq!(h.body().join("\n") + "\n", body);
}

/// A triangle with an edge line on its short side, and a triangle that was
/// bad from the start.
const TO_COLLAPSE: &str = "3 16 0 0 0 40 0 0 40 1 0\n2 24 40 0 0 40 1 0\n3 4 5 5 0 5 5 0 9 9 0\n4 16 40 1 0 60 1 0 60 40 0 40 40 0\n";

#[test]
fn merging_vertices_removes_what_collapsed_in_the_same_undo_step() {
    let mut h = Harness::new(TO_COLLAPSE);
    let before = h.body();
    h.key(Key::Num1);
    h.app.sel.verts = vec![v(40.0, 0.0, 0.0), v(40.0, 1.0, 0.0)];
    add(&mut h, Action::Merge);
    // The bad triangle in the file was not made here, so it stays.
    assert_eq!(h.body(), vec!["3 4 5 5 0 5 5 0 9 9 0", "4 16 40 0 0 60 1 0 60 40 0 40 40 0"]);
    assert!(h.app.status.contains("2 collapsed line(s) removed"), "{}", h.app.status);
    assert_eq!(h.app.sel.verts, vec![v(40.0, 0.0, 0.0)]);
    h.app.undo();
    assert_eq!(h.body(), before, "one undo step");
}

#[test]
fn moving_a_vertex_onto_another_removes_what_collapsed() {
    let mut h = Harness::new(TO_COLLAPSE);
    let before = h.body();
    let after = vec!["3 4 5 5 0 5 5 0 9 9 0", "4 16 40 0 0 60 1 0 60 40 0 40 40 0"];
    // Typed.
    h.app.sel.verts = vec![v(40.0, 1.0, 0.0)];
    h.app.set_vertex([40.0, 0.0, 0.0]);
    assert_eq!(h.body(), after);
    h.app.undo();
    assert_eq!(h.body(), before);
    // To the nearest vertex.
    h.app.sel.verts = vec![v(40.0, 1.0, 0.0)];
    add(&mut h, Action::MergeNearestVertex);
    assert_eq!(h.body(), after);
    h.app.undo();
    // With G, the other vertex along Y by a typed length.
    h.key(Key::Num1);
    h.hover(h.at([40.0, 20.0, 0.0]));
    h.app.sel.verts = vec![v(40.0, 0.0, 0.0)];
    h.key(Key::G);
    h.key(Key::Y);
    h.key(Key::Num1);
    h.key(Key::Enter);
    assert_eq!(h.body(), vec!["3 4 5 5 0 5 5 0 9 9 0", "4 16 40 1 0 60 1 0 60 40 0 40 40 0"], "{}", h.app.status);
    assert!(h.app.status.contains("collapsed"), "{}", h.app.status);
    h.app.undo();
    assert_eq!(h.body(), before, "one undo step");
}

#[test]
fn the_selected_face_stays_selected_when_lines_before_it_collapse() {
    let mut h = Harness::new("3 16 0 0 0 40 0 0 40 1 0\n4 16 40 1 0 60 1 0 60 40 0 40 40 0\n");
    h.app.tools.move_adjacent = true;
    let face = h.app.doc.lines.iter().position(|l| matches!(l.kind, ldps_core::model::Kind::Quad(_))).unwrap();
    h.app.sel = Selection { lines: [face].into(), ..Default::default() };
    h.app.apply_transform("Move", |_| ldps_core::mesh::Affine::translation([0.0, -1.0, 0.0]));
    assert_eq!(h.body(), vec!["4 16 40 0 0 60 0 0 60 39 0 40 39 0"]);
    assert_eq!(h.app.sel.lines, [face - 1].into());
}

#[test]
fn only_a_file_still_open_at_quit_is_opened_again() {
    let dir = std::env::temp_dir().join(format!("ldps-reopen-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b) = (dir.join("a.dat"), dir.join("b.dat"));
    for p in [&a, &b] {
        std::fs::write(p, part(SQUARE)).unwrap();
    }
    let mut app = App::bare(Settings::default(), Keymap::default(), None, Dock::default(), None);
    app.new_file();
    app.open_in_tab(a.clone());
    app.open_in_tab(b.clone());
    assert_eq!(app.settings.open_file, Some(b.clone()));
    // A model is often too large for that; an open part is opened instead.
    let m = dir.join("set.MPD");
    std::fs::write(&m, "0 FILE main.ldr\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 a.dat\n0 NOFILE\n").unwrap();
    app.open_in_tab(m.clone());
    assert_eq!(app.path, Some(m), "it opens when asked for");
    assert_eq!(app.settings.open_file, Some(a.clone()));
    app.close_tab();
    assert_eq!(app.settings.open_file, Some(b));
    app.close_tab();
    assert_eq!(app.settings.open_file, Some(a), "b was closed");
    app.close_tab();
    assert_eq!(app.settings.open_file, None, "everything was closed");
    assert_eq!(app.settings.recent_files.len(), 3, "still in the recent files");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn edge_lines_turn_into_conditional_lines_and_back() {
    let fold = "4 16 0 0 0 40 0 0 40 40 0 0 40 0\n4 16 0 40 0 40 40 0 40 60 20 0 60 20\n2 24 0 40 0 40 40 0\n2 24 0 0 0 40 0 0\n";
    let mut h = Harness::new(fold);
    let before = h.body();
    let first = h.app.doc.lines.iter().position(|l| l.raw.starts_with('2')).unwrap();
    h.app.sel.lines = [first, first + 1].into();
    add(&mut h, Action::EdgesToConds);
    let cond = "5 24 0 40 0 40 40 0 0 0 0 40 60 20";
    assert_eq!(h.body()[2..], [cond, "2 24 0 0 0 40 0 0"], "{}", h.app.status);
    assert_eq!(h.app.status, "1 edge line(s) turned into conditional lines; 1 left: no two faces meet there");
    assert_eq!(h.app.sel.lines, [first, first + 1].into(), "still selected");
    assert!(h.app.adding_conds(), "the new one shows");
    h.app.undo();
    assert_eq!(h.body(), before, "one undo step");
    // By its ends, as in vertex and edge mode; the faces and the other line stay.
    h.app.sel = Selection { verts: vec![v(0.0, 40.0, 0.0), v(40.0, 40.0, 0.0)], ..Default::default() };
    add(&mut h, Action::EdgesToConds);
    assert_eq!(h.body()[2], cond);
    add(&mut h, Action::CondsToEdges);
    assert_eq!(h.body(), before);
    // Nothing to turn: it says so, and no undo step is made.
    add(&mut h, Action::CondsToEdges);
    assert_eq!(h.app.status, "Select the conditional lines to turn into edge lines first");
}

/// Issue 29.
#[test]
fn many_decimals_while_building_and_few_when_finished() {
    let mut h = Harness::new("4 16 1 2 0 31 2 0 31 32 0 1 32 0\n2 24 1 2 0 31 2 0\n");
    let before = h.body();
    h.select_faces();
    for _ in 0..9 {
        h.app.apply_transform("Turn", |_| ldps_core::mesh::Affine::rotation(ldps_core::edit::Axis::Z, 7.0, [16.0, 17.0, 0.0]));
    }
    assert!(h.body()[0].split(' ').any(|n| n.split('.').nth(1).is_some_and(|d| d.len() >= 9)), "{:?}", h.body());
    // Building: one note, not a problem per line, and Fix all leaves it alone.
    let sums = |h: &Harness| h.app.issues.iter().filter(|i| i.code == "precision").map(|i| (i.line, i.severity)).collect::<Vec<_>>();
    assert_eq!(sums(&h), [(None, ldps_core::Severity::Warning)]);
    assert!(h.app.problem_groups().0.iter().any(|g| g.code == "precision"), "listed with something else selected too");
    let turned = h.body();
    add(&mut h, Action::FixAll);
    assert_eq!(h.body(), turned);
    // Review: each line.
    h.app.settings.workspace = crate::dock::Workspace::Review;
    h.app.rebuild();
    assert!(sums(&h).len() == 2 && sums(&h).iter().all(|(l, _)| l.is_some()), "{:?}", sums(&h));
    h.app.settings.workspace = crate::dock::Workspace::Build;
    h.app.rebuild();
    // Turned back, nothing was lost on the way.
    // (Fix all put a line in the header.)
    h.select_faces();
    for _ in 0..9 {
        h.app.apply_transform("Turn", |_| ldps_core::mesh::Affine::rotation(ldps_core::edit::Axis::Z, -7.0, [16.0, 17.0, 0.0]));
    }
    h.app.round_for_tracker();
    assert_eq!(h.body(), before, "{}", h.app.status);
    assert!(sums(&h).is_empty());
    assert_eq!(h.app.status, "Rounded 2 line(s) to 4 decimals; no new problems");
    h.app.undo();
    assert_eq!(sums(&h).len(), 1, "one undo step brings the decimals back");
}

/// Dragging by hand gives no digits that are only chance.
#[test]
fn a_drag_by_hand_stays_at_the_finished_parts_decimals() {
    let mut h = corner_selected();
    h.key(Key::G);
    let to = h.at([57.0, 13.0, 0.0]) + egui::vec2(0.37, 0.59);
    h.mods = Modifiers::COMMAND | Modifiers::CTRL; // without snapping
    h.hover(to);
    h.click(h.pointer);
    let most = h.app.vertices().iter().map(|v| v.max_decimals()).max().unwrap();
    assert!((1..=4).contains(&most), "{:?}", h.body());
}

/// A subfile's points are kept exactly, but not shown beside the file's own
/// ones that are the same but for the rounding.
#[test]
fn a_subfiles_point_is_not_shown_twice() {
    let mut h = with_floor("same");
    h.app.set_text("1 2 0 0 5 0.333333 0 0 0 0.333333 0 0 0 1 s\\sub.dat\n".into(), false);
    h.app.rebuild();
    let n = h.app.sub_vertices().len();
    let exact = h.app.sub_vertices().iter().map(|(v, _)| *v).find(|v| v.max_decimals() > 4).expect("one kept with all its decimals");
    let own = Vertex::new(exact.x.round(4), exact.y.round(4), exact.z.round(4));
    h.app.set_text(format!("1 2 0 0 5 0.333333 0 0 0 0.333333 0 0 0 1 s\\sub.dat\n2 24 {} {} {} 90 90 90\n", own.x, own.y, own.z), false);
    h.app.rebuild();
    assert_eq!(h.app.sub_vertices().len(), n - 1);
}

/// Issue 37.
#[test]
fn rounding_to_other_decimals_leaves_the_settings_alone() {
    let text = "1 16 1.23456 0 0 0.333333 0 0 0 1 0 0 0 1 s\\none.dat\n3 16 0.126 0 0 10.4567 0 0 0 0 9.8765\n3 16 0.126 0 0 0.1264 0 0.0001 0 0 9.8765\n";
    let mut h = Harness::new(text);
    let settings = (h.app.settings.coord_decimals, h.app.config.precision);
    assert_eq!(h.app.round_precision(), settings.1, "as in Settings until it is changed");
    h.app.tools.round_places = Some(2);
    // Only the selection. The point it shares moves in the other face too,
    // and that face collapses.
    h.app.sel.lines = [h.app.doc.lines.iter().position(|l| l.raw.contains("10.4567")).unwrap()].into();
    add(&mut h, Action::RoundSelection);
    assert!(h.body().iter().any(|l| l == "3 16 0.13 0 0 10.46 0 0 0 0 9.88"), "{:?}", h.body());
    assert!(h.body()[0].contains("1.23456"), "not selected");
    assert!(h.app.status.contains("to 2 decimals"), "{}", h.app.status);
    h.app.undo();
    // The whole file: the matrix goes by the settings, and the face that
    // collapses goes, in the same undo step.
    let before = h.app.text.clone();
    let p = h.app.round_precision();
    h.app.round_all(p);
    assert_eq!(h.body(), ["1 16 1.23 0 0 0.33333 0 0 0 1 0 0 0 1 s\\none.dat", "3 16 0.13 0 0 10.46 0 0 0 0 9.88"]);
    h.app.undo();
    assert_eq!(h.app.text, before);
    // Everything else still rounds as the settings say.
    add(&mut h, Action::RoundAll);
    assert!(h.body()[0].starts_with("1 16 1.2346 0 0 0.33333 "), "{:?}", h.body());
    assert_eq!((h.app.settings.coord_decimals, h.app.config.precision), settings);
}

/// Points that few decimals bring together are selected once.
#[test]
fn rounding_joins_selected_points() {
    let mut h = Harness::new("2 24 0.001 0 0 10 0 0\n2 24 0.002 0 0 0 10 0\n");
    h.app.sel.verts = h.app.vertices().iter().copied().filter(|v| v.max_decimals() == 3).collect();
    assert_eq!(h.app.sel.verts.len(), 2);
    h.app.tools.round_places = Some(2);
    add(&mut h, Action::RoundSelection);
    assert_eq!(h.body(), ["2 24 0 0 0 10 0 0", "2 24 0 0 0 0 10 0"]);
    assert_eq!(h.app.sel.verts.len(), 1);
}

#[test]
fn the_axis_balls_take_clicks_and_drags() {
    let mut h = Harness::new(SQUARE);
    let c = h.rect.right_top() + egui::vec2(-58.0, 58.0);
    let settle = |h: &mut Harness| while h.app.viewport.step_turn(h.time + 1.0) {};
    let deg = |r: f64| r.to_degrees().round();
    // Looking from the front: X is at the right, up is -Y.
    h.click(c + egui::vec2(36.0, 0.0));
    settle(&mut h);
    let v = h.app.viewport.camera;
    assert_eq!((deg(v.yaw), deg(v.pitch)), (90.0, 0.0), "from the right");
    assert!(v.target.distance(DVec3::new(20.0, 20.0, 0.0)) < 1e-9, "the part is in the middle: {:?}", v.target);
    // (The picture in this test stays as seen from the front.)
    h.click(c + egui::vec2(0.0, -36.0));
    settle(&mut h);
    assert_eq!(deg(h.app.viewport.camera.pitch), 90.0, "from the top");
    // The house.
    h.click(c + egui::vec2(43.0, -43.0));
    settle(&mut h);
    let v = h.app.viewport.camera;
    assert_eq!((deg(v.yaw), deg(v.pitch), v.ortho), (-35.0, 30.0, false));
    // A drag that starts on a ball turns the part, and is no click; nothing
    // behind it is selected.
    h.drag(c + egui::vec2(36.0, 0.0), c + egui::vec2(-4.0, 0.0));
    let w = h.app.viewport.camera;
    assert!(!h.app.viewport.step_turn(h.time + 1.0) && w.yaw > v.yaw + 0.5, "{} {}", v.yaw, w.yaw);
    assert!((w.pitch - v.pitch).abs() < 1e-9);
    assert!(h.app.sel.lines.is_empty() && h.app.sel.verts.is_empty());
    // A small shake is still a click.
    let ball = c + egui::vec2(-36.0, 0.0);
    h.hover(ball);
    h.button(PointerButton::Primary, true);
    h.hover(ball + egui::vec2(1.0, 1.0));
    assert!((h.app.viewport.camera.yaw - w.yaw).abs() < 1e-9);
    h.button(PointerButton::Primary, false);
    settle(&mut h);
    assert_eq!(deg(h.app.viewport.camera.yaw).rem_euclid(360.0), 270.0, "from the left");
}

#[test]
fn a_line_that_goes_past_the_camera_can_be_picked() {
    // Close over a long edge, with its far end behind the eye; a face under
    // it that also goes past the camera hides the edge below.
    let body = "2 24 0 0 0 0 0 -1000\n4 16 -50 0 0 50 0 0 50 0 -1000 -50 0 -1000\n2 24 0 5 0 5 5 0\n";
    let mut h = Harness::looking(body, DVec3::new(0.0, -20.0, -300.0), DVec3::new(0.0, 0.0, -200.0));
    let first = h.app.doc.lines.iter().position(|l| matches!(l.kind, ldps_core::model::Kind::Line(_))).unwrap();
    h.app.tools.mode = EditMode::Primitives;
    let p = h.at([0.0, 0.0, -200.0]);
    h.click(p);
    assert_eq!(h.app.sel.lines.iter().copied().collect::<Vec<_>>(), [first]);
    h.app.tools.mode = EditMode::Edges;
    h.click(p);
    assert_eq!(h.app.sel.verts.len(), 2);
    // The point found is the one under the mouse, not its share of the screen.
    let l = crate::viewport::ScreenLine::new(&h.vp, h.rect, [0.0; 3], [0.0, 0.0, -1000.0]).unwrap();
    let (d, k) = l.nearest(p);
    assert!(d < 0.01 && (k - 0.2).abs() < 1e-3, "{d} {k}");
}

#[test]
fn the_top_row_names_the_file_in_full_screen() {
    let mut h = Harness::new("4 16 0 0 0 10 0 0 10 0 10 0 0 10\n");
    h.app.last_title = "44031.dat • - LDraw Part Studio".into();
    let mut names = |full: bool| -> usize {
        h.app.full_screen = full;
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1500.0, 800.0))), ..Default::default() };
        let out = h.ctx.run_ui(raw, |ui| h.app.menu_bar(ui));
        let n = out.shapes.iter().filter(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "44031.dat •")).count();
        out.drop_without_applying_deltas();
        n
    };
    assert_eq!(names(false), 0, "the title bar has it");
    assert_eq!(names(true), 1);
}

#[test]
fn the_edge_between_triangles_flips_and_flips_back() {
    let mut h = Harness::new("3 16 0 0 0 40 0 0 40 40 0\n3 16 0 0 0 40 40 0 0 40 0\n");
    let before = h.body();
    let first = h.app.doc.lines.iter().position(|l| matches!(l.kind, ldps_core::model::Kind::Tri(_))).unwrap();
    h.app.sel.lines = [first, first + 1].into();
    add(&mut h, Action::FlipEdge);
    assert_eq!(h.app.status, "1 edge(s) flipped");
    assert!(h.body().iter().all(|l| l.contains("40 0 0") && l.contains("0 40 0")), "{:?}", h.body());
    assert_eq!(h.app.sel.lines, [first, first + 1].into());
    h.app.undo();
    assert_eq!(h.body(), before, "one undo step");
    // By the edge itself: the new one is selected after it.
    h.app.sel = Selection { verts: vec![v(0.0, 0.0, 0.0), v(40.0, 40.0, 0.0)], ..Default::default() };
    add(&mut h, Action::FlipEdge);
    assert!(h.app.sel.verts.len() == 2 && h.app.sel.verts.contains(&v(40.0, 0.0, 0.0)) && h.app.sel.verts.contains(&v(0.0, 40.0, 0.0)));
    add(&mut h, Action::FlipEdge);
    assert!(h.body().iter().all(|l| l.contains("40 40 0")), "{:?}", h.body());
    // Nothing to flip: it says what to select.
    h.app.sel = Selection { lines: [first].into(), ..Default::default() };
    h.app.set_text(part("3 16 0 0 0 40 0 0 40 40 0\n"), true);
    h.app.sel.lines = [first].into();
    add(&mut h, Action::FlipEdge);
    assert!(h.app.status.starts_with("Flip edge: select two triangles"), "{}", h.app.status);
}

#[test]
fn linked_of_the_same_colour_stops_at_other_colours_and_gaps() {
    let q = |c: u32, x: u32, y: u32| format!("4 {c} {x} {y} 0 {} {y} 0 {} {} 0 {x} {} 0\n", x + 10, x + 10, y + 10, y + 10);
    // Red, red, blue, red in a row; a red one that only touches a corner; one far off.
    let mut h = Harness::new(&(q(4, 0, 0) + &q(4, 10, 0) + &q(1, 20, 0) + &q(4, 30, 0) + &q(4, 20, 10) + &q(4, 90, 90)));
    let first = h.app.doc.lines.iter().position(|l| matches!(l.kind, ldps_core::model::Kind::Quad(_))).unwrap();
    h.app.sel.lines = [first].into();
    add(&mut h, Action::SelectLinkedColour);
    assert_eq!(h.app.sel.lines, [first, first + 1].into());
    h.app.sel.lines = [first + 2].into();
    add(&mut h, Action::SelectLinkedColour);
    assert_eq!(h.app.sel.lines, [first + 2].into());
}
