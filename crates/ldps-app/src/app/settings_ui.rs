//! The Settings dialog: pages in a sidebar, a search box, and a draft copy
//! that only takes effect on Save.

use super::App;
use crate::actions::{Action, Keymap, shortcut_text};
use crate::settings::{MouseScheme, Settings, Theme};
use eframe::egui::{self, RichText, Ui};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    General,
    Appearance,
    Editor,
    View3D,
    Precision,
    Tools,
    Keyboard,
}

const PAGES: &[(Page, &str, &str)] = &[
    (Page::General, "General", "Library, author and files"),
    (Page::Appearance, "Appearance", "Theme, size and colours"),
    (Page::Editor, "Text editor", "How the text looks"),
    (Page::View3D, "3D view", "Mouse, display and picking"),
    (Page::Precision, "Precision and checks", "Rounding and the LDraw checks"),
    (Page::Tools, "Geometry tools", "Defaults for the tools"),
    (Page::Keyboard, "Keyboard", "Shortcuts for every command"),
];

/// Every setting with its page and extra words to find it by.
const ITEMS: &[(Page, &str, &str)] = &[
    (Page::General, "LDraw library folder", "ldrawdir parts path location"),
    (Page::General, "Author name", "header real name"),
    (Page::General, "Author user name", "header username ldraw.org"),
    (Page::General, "License", "license header ca cc by"),
    (Page::General, "Reopen the last file", "startup start restore"),
    (Page::General, "Check for updates", "new version release upgrade startup"),
    (Page::General, "Autosave every", "recovery backup minutes crash"),
    (Page::Appearance, "Theme", "dark light mode colour scheme"),
    (Page::Appearance, "Interface scale", "zoom size bigger smaller dpi font"),
    (Page::Appearance, "Accent colour", "highlight selection color"),
    (Page::Editor, "Font size", "text size monospace"),
    (Page::Editor, "Line numbers", "gutter"),
    (Page::Editor, "Highlight the current line", "cursor row"),
    (Page::View3D, "Mouse buttons", "orbit rotate pan blender cad right middle"),
    (Page::View3D, "Emulate numpad", "keypad views laptop blender top row digits"),
    (Page::View3D, "Zoom towards the mouse", "wheel scroll cursor"),
    (Page::View3D, "Invert wheel zoom", "scroll direction reverse"),
    (Page::View3D, "Background (dark theme)", "colour color"),
    (Page::View3D, "Background (light theme)", "colour color"),
    (Page::View3D, "Edge lines", "type 2 outlines"),
    (Page::View3D, "Conditional lines", "type 5 optional"),
    (Page::View3D, "BFC colours", "winding back face culling certify green red"),
    (Page::View3D, "Axes indicator", "xyz gizmo orientation"),
    (Page::View3D, "Edge thickness", "line width thick thin edges"),
    (Page::View3D, "Conditional thickness", "line width thick thin conditional lines"),
    (Page::View3D, "Standard views are orthographic", "front top left iso ortho perspective snap"),
    (Page::View3D, "Conditional line colour", "condline optional line colour color"),
    (Page::View3D, "Vertex marker size", "dot point"),
    (Page::View3D, "Pick distance", "click radius tolerance select"),
    (Page::View3D, "Main colour", "16 colour color default grey"),
    (Page::Precision, "Coordinate decimals", "rounding precision places"),
    (Page::Precision, "Matrix decimals", "rounding precision rotation"),
    (Page::Precision, "Collinear angle", "check degenerate"),
    (Page::Precision, "Coplanar warning angle", "check warped quad bend"),
    (Page::Precision, "Coplanar error angle", "check warped quad bend"),
    (Page::Precision, "Show info problems", "issues hints"),
    (Page::Tools, "Grid step", "snap move"),
    (Page::Tools, "Move adjacent data", "move edges conditional lines neighbours together"),
    (Page::Tools, "Edger hard angle", "edge lines sharp"),
    (Page::Tools, "Edger flat angle", "conditional lines smooth"),
    (Page::Tools, "Unificator distance", "merge close vertices tolerance"),
    (Page::Tools, "Merge nearest within", "merge nearest vertex edge face distance limit"),
    (Page::Tools, "Rectifier flatness", "triangles quads coplanar"),
];

pub struct SettingsUi {
    pub open: bool,
    pub page: Page,
    draft: Settings,
    original: Settings,
    keymap: Keymap,
    original_keymap: Keymap,
    search: String,
    capture: Option<Action>,
}

impl Default for SettingsUi {
    fn default() -> Self {
        SettingsUi {
            open: false,
            page: Page::General,
            draft: Settings::default(),
            original: Settings::default(),
            keymap: Keymap::default(),
            original_keymap: Keymap::default(),
            search: String::new(),
            capture: None,
        }
    }
}

fn matches(filter: &str, label: &str) -> bool {
    if filter.is_empty() {
        return true;
    }
    let extra = ITEMS.iter().find(|(_, l, _)| *l == label).map_or("", |(_, _, k)| k);
    let hay = format!("{} {}", label.to_lowercase(), extra);
    filter.split_whitespace().all(|w| hay.contains(w))
}

fn page_hits(filter: &str, page: Page) -> usize {
    if page == Page::Keyboard {
        return Action::ALL.iter().filter(|a| a.label().to_lowercase().contains(filter)).count();
    }
    ITEMS.iter().filter(|(p, l, _)| *p == page && matches(filter, l)).count()
}

/// One setting: label and description on the left, its control on the right.
fn row(ui: &mut Ui, filter: &str, label: &str, desc: &str, add: impl FnOnce(&mut Ui)) {
    if !matches(filter, label) {
        return;
    }
    ui.horizontal(|ui| {
        let w = ui.available_width();
        ui.vertical(|ui| {
            ui.set_width(w * 0.52);
            ui.label(label);
            if !desc.is_empty() {
                ui.label(RichText::new(desc).weak().small());
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add);
    });
    ui.add_space(6.0);
}

fn section(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    ui.add_space(4.0);
    ui.label(RichText::new(title).strong());
    egui::Frame::group(ui.style()).inner_margin(10).corner_radius(6).show(ui, |ui| {
        ui.set_width(ui.available_width());
        body(ui);
    });
    ui.add_space(6.0);
}

fn num<T: egui::emath::Numeric>(ui: &mut Ui, v: &mut T, range: std::ops::RangeInclusive<T>, speed: f64, suffix: &str) {
    ui.add(egui::DragValue::new(v).range(range).speed(speed).suffix(suffix));
}

fn page_general(ui: &mut Ui, d: &mut Settings, f: &str) {
    section(ui, "LDraw library", |ui| {
        row(
            ui,
            f,
            "LDraw library folder",
            "The folder with parts/ and p/. Empty finds it automatically (LDRAWDIR, then common places). Parts in a folder of your own also find the files in its parts/ and p/.",
            |ui| {
                if ui.button("Browse...").clicked()
                    && let Some(p) = rfd::FileDialog::new().pick_folder()
                {
                    d.library_path = p.display().to_string();
                }
                ui.add(egui::TextEdit::singleline(&mut d.library_path).hint_text("automatic").desired_width(200.0));
            },
        );
    });
    section(ui, "Import from LEGO instructions", |ui| {
        row(
            ui,
            f,
            "tex2ldraw command",
            "How to run tex2ldraw's command line, for example C:\\Program Files\\tex2ldraw\\tex2ldraw.exe, tex2ldraw-cli, or python -m tex2ldraw.cli_tool. Empty finds it.",
            |ui| {
                ui.add(egui::TextEdit::singleline(&mut d.tex2ldraw_command).hint_text("automatic").desired_width(260.0));
            },
        );
        row(ui, f, "Work folder", "Imported parts are saved in parts/ and parts/s/ inside it.", |ui| {
            if ui.button("Browse...").clicked()
                && let Some(p) = rfd::FileDialog::new().pick_folder()
            {
                d.import_folder = p.display().to_string();
            }
            ui.add(egui::TextEdit::singleline(&mut d.import_folder).hint_text("not set").desired_width(200.0));
        });
    });
    section(ui, "New parts", |ui| {
        row(ui, f, "Author name", "Written in the header of new parts.", |ui| {
            ui.add(egui::TextEdit::singleline(&mut d.author_name).hint_text("Your Name").desired_width(200.0));
        });
        row(ui, f, "Author user name", "Your LDraw.org user name. Headers get it with [brackets] around it.", |ui| {
            ui.add(egui::TextEdit::singleline(&mut d.author_user).hint_text("username").desired_width(200.0));
        });
        row(ui, f, "License", "The !LICENSE line of new parts.", |ui| {
            ui.add(egui::TextEdit::singleline(&mut d.default_license).desired_width(260.0));
        });
    });
    section(ui, "Agents", |ui| {
        row(
            ui,
            f,
            "Let AI agents reach this window",
            "An AI agent (Claude Code) started with this app's MCP server can then look at, click in and edit the open window. It asks you before opening or saving files.",
            |ui| {
                ui.checkbox(&mut d.allow_agents, "");
            },
        );
        row(ui, f, "Add it to Claude Code", "Run this once in a terminal.", |ui| {
            let cmd = crate::live::agent_command();
            ui.label(egui::RichText::new(&cmd).monospace().small());
            if ui.small_button("Copy").clicked() {
                ui.ctx().copy_text(cmd);
            }
        });
    });
    section(ui, "Files", |ui| {
        row(ui, f, "Reopen the last file", "At start, open the file you had open last.", |ui| {
            ui.checkbox(&mut d.reopen_last_file, "");
        });
        row(ui, f, "Check for updates", "At start, at most once a day, ask GitHub if there is a newer version. Nothing else is sent.", |ui| {
            ui.checkbox(&mut d.check_updates, "");
        });
        row(ui, f, "Autosave every", "Keep a recovery copy of unsaved changes. 0 turns it off.", |ui| {
            num(ui, &mut d.autosave_minutes, 0..=60, 0.1, " min");
        });
    });
}

fn page_appearance(ui: &mut Ui, d: &mut Settings, f: &str) {
    section(ui, "Look", |ui| {
        row(ui, f, "Theme", "", |ui| {
            for (t, n) in [(Theme::System, "System"), (Theme::Light, "Light"), (Theme::Dark, "Dark")] {
                ui.selectable_value(&mut d.theme, t, n);
            }
        });
        row(ui, f, "Interface scale", "Also Ctrl+Plus, Ctrl+Minus and Ctrl+0.", |ui| {
            ui.add(egui::Slider::new(&mut d.ui_scale, 0.5..=2.5).step_by(0.05).fixed_decimals(2));
        });
        row(ui, f, "Accent colour", "Selections and links.", |ui| {
            ui.color_edit_button_srgb(&mut d.accent);
        });
    });
}

fn page_editor(ui: &mut Ui, d: &mut Settings, f: &str) {
    section(ui, "Text", |ui| {
        row(ui, f, "Font size", "", |ui| {
            num(ui, &mut d.editor_font_size, 8.0..=32.0, 0.1, " pt");
        });
        row(ui, f, "Line numbers", "Coloured by the worst problem on the line.", |ui| {
            ui.checkbox(&mut d.editor_line_numbers, "");
        });
        row(ui, f, "Highlight the current line", "", |ui| {
            ui.checkbox(&mut d.editor_highlight_line, "");
        });
        row(ui, f, "Colour x y z groups", "Two soft colours in turn, so the three numbers of a vertex read as one.", |ui| {
            ui.checkbox(&mut d.editor_group_colours, "");
        });
    });
}

fn page_view(ui: &mut Ui, d: &mut Settings, f: &str) {
    section(ui, "Mouse", |ui| {
        row(
            ui,
            f,
            "Mouse buttons",
            "Left always selects. Blender: middle-drag orbits, Shift+middle pans, Ctrl+middle zooms, Alt while orbiting snaps to the nearest axis view. Right orbits: Alt+left-drag orbits too.",
            |ui| {
                egui::ComboBox::from_id_salt("mouse")
                    .selected_text(match d.mouse {
                        MouseScheme::RightOrbit => "Right orbits, middle pans",
                        MouseScheme::MiddleOrbit => "Middle orbits (Blender)",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut d.mouse, MouseScheme::MiddleOrbit, "Middle orbits (Blender)");
                        ui.selectable_value(&mut d.mouse, MouseScheme::RightOrbit, "Right orbits, middle pans");
                    });
            },
        );
        row(
            ui,
            f,
            "Emulate numpad",
            "The top-row digits change the view like the numpad: 1 front, 3 right, 7 top (Ctrl: the opposite side), 2 4 6 8 orbit, 5 perspective, 9 the other side. The select modes then need other keys.",
            |ui| {
                ui.checkbox(&mut d.emulate_numpad, "");
            },
        );
        row(ui, f, "Zoom towards the mouse", "Otherwise the wheel zooms towards the centre.", |ui| {
            ui.checkbox(&mut d.zoom_to_mouse, "");
        });
        row(ui, f, "Invert wheel zoom", "", |ui| {
            ui.checkbox(&mut d.invert_zoom, "");
        });
        row(ui, f, "Pick distance", "How close a click must be to a vertex or line.", |ui| {
            num(ui, &mut d.pick_radius, 2.0..=30.0, 0.1, " px");
        });
    });
    section(ui, "Display", |ui| {
        row(ui, f, "Edge lines", "", |ui| {
            ui.checkbox(&mut d.show_edges, "");
        });
        row(ui, f, "Conditional lines", "Shown where they would be drawn.", |ui| {
            ui.checkbox(&mut d.show_conds, "");
        });
        row(ui, f, "BFC colours", "Green front, red back, blue uncertified.", |ui| {
            ui.checkbox(&mut d.show_bfc, "");
        });
        row(ui, f, "Axis gizmo", "", |ui| {
            ui.checkbox(&mut d.show_axes, "");
        });
        row(ui, f, "Floor", "A grid of studs (20 LDU) under the part, with its X and Z axes.", |ui| {
            ui.checkbox(&mut d.show_floor, "");
        });
        row(ui, f, "Wires on faces", "Thin outlines of every triangle and quad over the shaded faces.", |ui| {
            ui.checkbox(&mut d.show_face_wires, "");
        });
        row(ui, f, "Dots on all vertices", "Otherwise only in vertex mode.", |ui| {
            ui.checkbox(&mut d.show_vertex_dots, "");
        });
        row(ui, f, "Statistics", "View, file and selection in the 3D view's corner.", |ui| {
            ui.checkbox(&mut d.show_stats, "");
        });
        row(ui, f, "X-ray", "Clicks and boxes also pick what is hidden behind faces.", |ui| {
            ui.checkbox(&mut d.xray, "");
        });
        row(ui, f, "Edit in place", "A click on a subfile of your own (not a library file) edits it inside the part.", |ui| {
            ui.checkbox(&mut d.inline_edit, "");
        });
        row(ui, f, "Edge thickness", "Edge lines (type 2).", |ui| {
            num(ui, &mut d.line_width, 0.5..=6.0, 0.02, " pt");
        });
        row(ui, f, "Conditional thickness", "Conditional lines (type 5).", |ui| {
            num(ui, &mut d.cond_width, 0.5..=6.0, 0.02, " pt");
        });
        row(
            ui,
            f,
            "Standard views are orthographic",
            "Front, Top, Left, ... snap to a flat view without perspective; orbiting goes back to perspective. Num 5 switches by hand.",
            |ui| {
                ui.checkbox(&mut d.ortho_views, "");
            },
        );
        row(ui, f, "Edge line colour", "Off: their LDraw edge colour (light on dark parts).", |ui| {
            ui.checkbox(&mut d.edge_own_colour, "");
            ui.add_enabled_ui(d.edge_own_colour, |ui| ui.color_edit_button_srgb(&mut d.edge_colour));
        });
        row(ui, f, "Conditional line colour", "Off: their LDraw colour, the same as edge lines.", |ui| {
            ui.checkbox(&mut d.cond_own_colour, "");
            ui.add_enabled_ui(d.cond_own_colour, |ui| ui.color_edit_button_srgb(&mut d.cond_colour));
        });
        row(ui, f, "Vertex marker size", "", |ui| {
            num(ui, &mut d.vertex_marker_size, 2.0..=12.0, 0.05, " px");
        });
        row(
            ui,
            f,
            "Main colour",
            "Colour 16 in the 3D view. 16 is LDraw's own yellow. Right-click a colour in the Colours panel to set it.",
            |ui| {
                num(ui, &mut d.main_colour, 0..=511, 0.2, "");
            },
        );
        row(ui, f, "Background (dark theme)", "", |ui| {
            ui.color_edit_button_srgb(&mut d.background_dark);
        });
        row(ui, f, "Background (light theme)", "", |ui| {
            ui.color_edit_button_srgb(&mut d.background_light);
        });
    });
}

fn page_precision(ui: &mut Ui, d: &mut Settings, f: &str) {
    section(ui, "Rounding", |ui| {
        row(ui, f, "Coordinate decimals", "LDraw.org parts use at most 4 (3 is common).", |ui| {
            num(ui, &mut d.coord_decimals, 0..=8, 0.05, "");
        });
        row(ui, f, "Matrix decimals", "For the rotation part of type 1 lines.", |ui| {
            num(ui, &mut d.matrix_decimals, 0..=8, 0.05, "");
        });
    });
    section(ui, "Checks", |ui| {
        row(ui, f, "Collinear angle", "Triangles and quads with a corner this close to 0° or 180° are errors.", |ui| {
            num(ui, &mut d.collinear_deg, 0.0..=5.0, 0.001, "°");
        });
        row(ui, f, "Coplanar warning angle", "A quad bent more than this is a warning.", |ui| {
            num(ui, &mut d.coplanar_warn_deg, 0.0..=10.0, 0.01, "°");
        });
        row(ui, f, "Coplanar error angle", "A quad bent more than this is an error.", |ui| {
            num(ui, &mut d.coplanar_error_deg, 0.0..=20.0, 0.01, "°");
        });
        row(ui, f, "Show info problems", "Hints that are not errors or warnings.", |ui| {
            ui.checkbox(&mut d.show_info_issues, "");
        });
        row(
            ui,
            f,
            "Warn about T-junctions",
            "A vertex just off another face's edge, on a soft edge, can leave a crack. Tools > Fix T-junctions splits the faces.",
            |ui| {
                ui.checkbox(&mut d.warn_tjunctions, "");
            },
        );
    });
}

fn page_tools(ui: &mut Ui, d: &mut Settings, f: &str) {
    section(ui, "Moving", |ui| {
        row(ui, f, "Grid step", "Moves and Snap to grid use this step. 0 is off.", |ui| {
            num(ui, &mut d.grid_step, 0.0..=100.0, 0.01, " LDU");
        });
        row(
            ui,
            f,
            "Move adjacent data",
            "Moving, rotating or mirroring lines also moves the edges, conditional lines and faces on the same points.",
            |ui| {
                ui.checkbox(&mut d.move_adjacent, "");
            },
        );
    });
    section(ui, "Edger", |ui| {
        row(ui, f, "Edger hard angle", "Faces meeting at more than this get an edge line.", |ui| {
            num(ui, &mut d.edger_hard_deg, 0.0..=90.0, 0.1, "°");
        });
        row(ui, f, "Edger flat angle", "Below this, faces count as flat: no line at all.", |ui| {
            num(ui, &mut d.edger_flat_deg, 0.0..=10.0, 0.01, "°");
        });
    });
    section(ui, "Cleanup", |ui| {
        row(ui, f, "Unificator distance", "Vertices closer than this are merged.", |ui| {
            num(ui, &mut d.unify_tolerance, 0.0..=1.0, 0.0001, " LDU");
        });
        row(
            ui,
            f,
            "Merge nearest within",
            "Merge to nearest vertex, edge or face moves no vertex further than this. 0: no limit.",
            |ui| {
                num(ui, &mut d.merge_limit, 0.0..=1000.0, 0.01, " LDU");
            },
        );
        row(ui, f, "Rectifier flatness", "Triangle pairs flatter than this become quads.", |ui| {
            num(ui, &mut d.rectifier_flat_deg, 0.0..=5.0, 0.01, "°");
        });
    });
}

fn reset_page(page: Page, d: &mut Settings, km: &mut Keymap) {
    let def = Settings::default();
    match page {
        Page::General => {
            d.library_path = def.library_path;
            d.author_name = def.author_name;
            d.author_user = def.author_user;
            d.default_license = def.default_license;
            d.reopen_last_file = def.reopen_last_file;
            d.check_updates = def.check_updates;
            d.allow_agents = def.allow_agents;
            d.autosave_minutes = def.autosave_minutes;
        }
        Page::Appearance => {
            d.theme = def.theme;
            d.ui_scale = def.ui_scale;
            d.accent = def.accent;
        }
        Page::Editor => {
            d.editor_font_size = def.editor_font_size;
            d.editor_line_numbers = def.editor_line_numbers;
            d.editor_highlight_line = def.editor_highlight_line;
            d.editor_group_colours = def.editor_group_colours;
        }
        Page::View3D => {
            d.mouse = def.mouse;
            d.emulate_numpad = def.emulate_numpad;
            d.zoom_to_mouse = def.zoom_to_mouse;
            d.invert_zoom = def.invert_zoom;
            d.pick_radius = def.pick_radius;
            d.show_edges = def.show_edges;
            d.show_conds = def.show_conds;
            d.show_bfc = def.show_bfc;
            d.show_axes = def.show_axes;
            d.show_face_wires = def.show_face_wires;
            d.show_vertex_dots = def.show_vertex_dots;
            d.show_stats = def.show_stats;
            d.xray = def.xray;
            d.inline_edit = def.inline_edit;
            d.line_width = def.line_width;
            d.cond_width = def.cond_width;
            d.ortho_views = def.ortho_views;
            d.cond_own_colour = def.cond_own_colour;
            d.cond_colour = def.cond_colour;
            d.edge_own_colour = def.edge_own_colour;
            d.edge_colour = def.edge_colour;
            d.show_floor = def.show_floor;
            d.vertex_marker_size = def.vertex_marker_size;
            d.main_colour = def.main_colour;
            d.background_dark = def.background_dark;
            d.background_light = def.background_light;
        }
        Page::Precision => {
            d.coord_decimals = def.coord_decimals;
            d.matrix_decimals = def.matrix_decimals;
            d.collinear_deg = def.collinear_deg;
            d.coplanar_warn_deg = def.coplanar_warn_deg;
            d.coplanar_error_deg = def.coplanar_error_deg;
            d.show_info_issues = def.show_info_issues;
            d.warn_tjunctions = def.warn_tjunctions;
        }
        Page::Tools => {
            d.grid_step = def.grid_step;
            d.move_adjacent = def.move_adjacent;
            d.edger_hard_deg = def.edger_hard_deg;
            d.edger_flat_deg = def.edger_flat_deg;
            d.unify_tolerance = def.unify_tolerance;
            d.merge_limit = def.merge_limit;
            d.rectifier_flat_deg = def.rectifier_flat_deg;
        }
        Page::Keyboard => *km = Keymap::default(),
    }
}

/// Whether a page differs from what is saved (a dot in the sidebar).
fn page_changed(page: Page, a: &Settings, b: &Settings, ka: &Keymap, kb: &Keymap) -> bool {
    if page == Page::Keyboard {
        return ka != kb;
    }
    let mut y = b.clone();
    copy_page(page, a, &mut y);
    &y != b
}

/// Copy one page's settings from `src` into `dst`.
fn copy_page(page: Page, src: &Settings, dst: &mut Settings) {
    let s = src.clone();
    match page {
        Page::General => {
            dst.library_path = s.library_path;
            dst.author_name = s.author_name;
            dst.author_user = s.author_user;
            dst.default_license = s.default_license;
            dst.reopen_last_file = s.reopen_last_file;
            dst.check_updates = s.check_updates;
            dst.allow_agents = s.allow_agents;
            dst.autosave_minutes = s.autosave_minutes;
        }
        Page::Appearance => {
            dst.theme = s.theme;
            dst.ui_scale = s.ui_scale;
            dst.accent = s.accent;
        }
        Page::Editor => {
            dst.editor_font_size = s.editor_font_size;
            dst.editor_line_numbers = s.editor_line_numbers;
            dst.editor_highlight_line = s.editor_highlight_line;
            dst.editor_group_colours = s.editor_group_colours;
        }
        Page::View3D => {
            dst.mouse = s.mouse;
            dst.emulate_numpad = s.emulate_numpad;
            dst.zoom_to_mouse = s.zoom_to_mouse;
            dst.invert_zoom = s.invert_zoom;
            dst.pick_radius = s.pick_radius;
            dst.show_edges = s.show_edges;
            dst.show_conds = s.show_conds;
            dst.show_bfc = s.show_bfc;
            dst.show_axes = s.show_axes;
            dst.show_face_wires = s.show_face_wires;
            dst.show_vertex_dots = s.show_vertex_dots;
            dst.show_stats = s.show_stats;
            dst.xray = s.xray;
            dst.inline_edit = s.inline_edit;
            dst.line_width = s.line_width;
            dst.cond_width = s.cond_width;
            dst.ortho_views = s.ortho_views;
            dst.cond_own_colour = s.cond_own_colour;
            dst.cond_colour = s.cond_colour;
            dst.edge_own_colour = s.edge_own_colour;
            dst.edge_colour = s.edge_colour;
            dst.show_floor = s.show_floor;
            dst.vertex_marker_size = s.vertex_marker_size;
            dst.main_colour = s.main_colour;
            dst.background_dark = s.background_dark;
            dst.background_light = s.background_light;
        }
        Page::Precision => {
            dst.coord_decimals = s.coord_decimals;
            dst.matrix_decimals = s.matrix_decimals;
            dst.collinear_deg = s.collinear_deg;
            dst.coplanar_warn_deg = s.coplanar_warn_deg;
            dst.coplanar_error_deg = s.coplanar_error_deg;
            dst.show_info_issues = s.show_info_issues;
            dst.warn_tjunctions = s.warn_tjunctions;
        }
        Page::Tools => {
            dst.grid_step = s.grid_step;
            dst.move_adjacent = s.move_adjacent;
            dst.edger_hard_deg = s.edger_hard_deg;
            dst.edger_flat_deg = s.edger_flat_deg;
            dst.unify_tolerance = s.unify_tolerance;
            dst.merge_limit = s.merge_limit;
            dst.rectifier_flat_deg = s.rectifier_flat_deg;
        }
        Page::Keyboard => {}
    }
}

impl SettingsUi {
    pub fn open(&mut self, s: &Settings, km: &Keymap) {
        self.open = true;
        self.draft = s.clone();
        self.original = s.clone();
        self.keymap = km.clone();
        self.original_keymap = km.clone();
        self.search.clear();
        self.capture = None;
    }

    /// True while waiting for a key for a shortcut: the app must not act on keys.
    pub fn capturing(&self, _ctx: &egui::Context) -> bool {
        self.open
    }

    fn keyboard(&mut self, ui: &mut Ui, f: &str) {
        // Waiting for a key.
        if let Some(a) = self.capture {
            let got = ui.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                    _ => None,
                })
            });
            if let Some((key, mods)) = got {
                if key == egui::Key::Escape && mods.is_none() {
                    self.capture = None;
                } else {
                    let m = egui::Modifiers { command: mods.command || mods.ctrl, ctrl: false, mac_cmd: false, ..mods };
                    self.keymap.set(a, Some(egui::KeyboardShortcut::new(m, key)));
                    self.capture = None;
                }
            }
        }
        ui.label(
            RichText::new(
                "Click a shortcut, then press the new keys. Esc cancels. Single keys only work when the 3D view has the keyboard.",
            )
            .weak(),
        );
        ui.add_space(6.0);
        let mut group = "";
        let mut capture = self.capture;
        for &a in Action::ALL {
            if !f.is_empty() && !a.label().to_lowercase().contains(f) && !a.group().to_lowercase().contains(f) {
                continue;
            }
            if a.group() != group {
                group = a.group();
                ui.add_space(6.0);
                ui.label(RichText::new(group).strong());
            }
            let sc = self.keymap.shortcut(a);
            let conflicts = sc.map(|s| self.keymap.conflicts(a, s)).unwrap_or_default();
            ui.horizontal(|ui| {
                ui.label(a.label());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let changed = sc != a.default_shortcut();
                    if ui.add_enabled(changed, egui::Button::new("Default").small()).clicked() {
                        self.keymap.set(a, a.default_shortcut());
                    }
                    if ui.add_enabled(sc.is_some(), egui::Button::new("×").small()).on_hover_text("Remove the shortcut").clicked() {
                        self.keymap.set(a, None);
                    }
                    let text = if capture == Some(a) {
                        "Press keys...".to_string()
                    } else {
                        sc.map(shortcut_text).unwrap_or_else(|| "none".into())
                    };
                    let mut b = RichText::new(text).monospace();
                    if !conflicts.is_empty() {
                        b = b.color(ui.visuals().warn_fg_color);
                    }
                    let r = ui.add(egui::Button::new(b).selected(capture == Some(a)).min_size(egui::vec2(120.0, 0.0)));
                    let r = if conflicts.is_empty() {
                        r
                    } else {
                        let names: Vec<&str> = conflicts.iter().map(|c| c.label()).collect();
                        r.on_hover_text(format!("Also used by: {}", names.join(", ")))
                    };
                    if r.clicked() {
                        capture = Some(a);
                    }
                });
            });
        }
        self.capture = capture;
    }
}

impl App {
    pub(super) fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_ui.open {
            return;
        }
        let mut save = false;
        let mut cancel = false;
        let st = &mut self.settings_ui;
        egui::Modal::new(egui::Id::unique("settings")).frame(super::shell::dialog_frame(ctx)).show(ctx, |ui| {
            ui.set_width(800.0);
            let height = (ctx.content_rect().height() - 120.0).clamp(300.0, 560.0);
            let size = egui::vec2(ui.available_width(), height);
            ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Min), |ui| {
                ui.set_max_size(size);
                // Sidebar
                ui.vertical(|ui| {
                    ui.set_width(200.0);
                    ui.set_height(height);
                    ui.add(egui::TextEdit::singleline(&mut st.search).hint_text("Find a setting").desired_width(190.0));
                    ui.add_space(8.0);
                    let f = st.search.to_lowercase();
                    for &(page, name, _) in PAGES {
                        let hits = page_hits(&f, page);
                        let changed = page_changed(page, &st.draft, &st.original, &st.keymap, &st.original_keymap);
                        let mut label = RichText::new(format!("{}{name}", if changed { "• " } else { "" }));
                        if !f.is_empty() && hits == 0 {
                            label = label.weak();
                        }
                        let text = if f.is_empty() { label } else { RichText::new(format!("{}  ({hits})", label.text())) };
                        if ui
                            .add(egui::Button::selectable(st.page == page && f.is_empty(), text).min_size(egui::vec2(190.0, 24.0)))
                            .clicked()
                        {
                            st.page = page;
                            st.search.clear();
                        }
                    }
                });
                ui.separator();
                // Page
                ui.vertical(|ui| {
                    ui.set_height(height);
                    ui.set_max_height(height);
                    let f = st.search.to_lowercase();
                    egui::ScrollArea::vertical().max_height(height).auto_shrink([false, false]).show(ui, |ui| {
                        let pages: Vec<Page> = if f.is_empty() {
                            vec![st.page]
                        } else {
                            PAGES.iter().map(|p| p.0).filter(|&p| page_hits(&f, p) > 0).collect()
                        };
                        if pages.is_empty() {
                            ui.label(RichText::new("No setting matches.").weak());
                        }
                        for page in pages {
                            let (_, name, desc) = PAGES.iter().find(|p| p.0 == page).unwrap();
                            ui.heading(*name);
                            ui.label(RichText::new(*desc).weak());
                            ui.add_space(6.0);
                            let d = &mut st.draft;
                            match page {
                                Page::General => page_general(ui, d, &f),
                                Page::Appearance => page_appearance(ui, d, &f),
                                Page::Editor => page_editor(ui, d, &f),
                                Page::View3D => page_view(ui, d, &f),
                                Page::Precision => page_precision(ui, d, &f),
                                Page::Tools => page_tools(ui, d, &f),
                                Page::Keyboard => st.keyboard(ui, &f),
                            }
                            ui.add_space(10.0);
                        }
                    });
                });
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Reset page").on_hover_text("Put this page back to the defaults").clicked() {
                    reset_page(st.page, &mut st.draft, &mut st.keymap);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(RichText::new("Save").strong()).clicked() {
                        save = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
            if st.capture.is_none() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                cancel = true;
            }
        });
        if save {
            self.settings_ui.open = false;
            let recent = std::mem::take(&mut self.settings.recent_files);
            self.settings = self.settings_ui.draft.clone();
            self.settings.recent_files = recent;
            self.keymap = self.settings_ui.keymap.clone();
            self.apply_settings(ctx);
            self.save_settings();
            self.set_status("Settings saved");
        }
        if cancel {
            self.settings_ui.open = false;
        }
    }
}
