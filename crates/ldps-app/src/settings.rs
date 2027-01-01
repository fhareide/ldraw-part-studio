//! User settings, saved as RON in the user's config folder.
//!
//! Every field has a default, and `#[serde(default)]` means a settings file
//! from an older version still loads: missing fields take their defaults and
//! unknown ones are ignored.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    Dark,
    Light,
    System,
}

/// Which moulds Import from LEGO instructions lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouldFilter {
    #[default]
    Any,
    /// Only those LDraw lacks.
    Missing,
    Has,
}

/// Which elements it lists: printed or not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrintFilter {
    #[default]
    Any,
    Printed,
    Plain,
}

/// Which elements it lists: by what LDraw has of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LdrawFilter {
    #[default]
    Any,
    NoMould,
    /// The shape, but not the print.
    NoPrint,
    Has,
}

/// The order it lists elements in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortBy {
    /// A set's most used first; a mould's as the index has them.
    #[default]
    Usual,
    MissingFirst,
    Newest,
    Name,
    Colour,
}

/// How Import from LEGO instructions was left.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LegoView {
    /// A list instead of a grid of pictures.
    pub list: bool,
    /// The width of the grid's pictures.
    pub size: f32,
    pub moulds: MouldFilter,
    pub print: PrintFilter,
    pub ldraw: LdrawFilter,
    pub sort: SortBy,
}

impl Default for LegoView {
    fn default() -> Self {
        LegoView { list: false, size: 116.0, moulds: Default::default(), print: Default::default(), ldraw: Default::default(), sort: Default::default() }
    }
}

/// How the part around a subfile being edited is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartAround {
    /// As solid as the subfile.
    Solid,
    /// See-through: it hides nothing.
    #[default]
    Faded,
    Hidden,
}

impl PartAround {
    pub const ALL: [PartAround; 3] = [PartAround::Solid, PartAround::Faded, PartAround::Hidden];

    pub fn label(self) -> &'static str {
        match self {
            PartAround::Solid => "Solid",
            PartAround::Faded => "Faded",
            PartAround::Hidden => "Hidden",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            PartAround::Solid => "drawn as it is",
            PartAround::Faded => "see-through, so the subfile stands out",
            PartAround::Hidden => "not drawn, only the subfile",
        }
    }

    pub fn solid(self) -> bool {
        self == PartAround::Solid
    }
}

/// Which point of what moves goes onto the snap target (Blender's "Snap With").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SnapWith {
    /// The moving vertex nearest the target.
    #[default]
    Closest,
    /// The middle of the moving vertices' bounding box.
    Center,
    /// The average of the moving vertices.
    Median,
    /// The vertex selected last.
    Active,
}

/// What moves snap to (Blender's "Snap To"), any mix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnapTo {
    /// Grid steps (and 15° and 0.1 steps for rotate and scale).
    pub increment: bool,
    pub vertex: bool,
    /// The nearest point of an edge, or its middle.
    pub edge: bool,
    /// The surface under the pointer.
    pub face: bool,
}

impl Default for SnapTo {
    fn default() -> Self {
        SnapTo { increment: true, vertex: true, edge: true, face: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseScheme {
    /// Right-drag orbits, middle-drag pans (LDPartEditor, most CAD).
    RightOrbit,
    /// Middle-drag orbits, Shift+middle-drag pans (Blender).
    MiddleOrbit,
}

/// The current settings version, for `Settings::migrate`.
const SETTINGS_VERSION: u32 = 7;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // General
    /// LDraw library folder; empty means find it automatically.
    pub library_path: String,
    /// Libraries searched after the main one, in this order: folders or zips.
    pub other_libraries: Vec<String>,
    pub author_name: String,
    pub author_user: String,
    /// Read under its old name too, so saved settings keep it.
    #[serde(alias = "default_licence")]
    pub default_license: String,
    /// Colour used for colour 16 in the 3D view. 16 itself means LDraw's own
    /// Main_Colour from LDConfig.ldr (yellow).
    pub main_colour: u32,
    /// Which changes to old settings files have been made (see `migrate`).
    /// A file without it is from before migrations, so it reads as 0.
    #[serde(default)]
    pub version: u32,
    pub reopen_last_file: bool,
    /// The file in front, for `reopen_last_file`; none after it is closed.
    /// Never a model (`.mpd`).
    pub open_file: Option<PathBuf>,
    /// The mode last used, Build or Review: the window opens in it.
    pub workspace: crate::dock::Workspace,
    /// AI agents may reach the open window through `--mcp` (off by default).
    pub allow_agents: bool,
    pub autosave_minutes: u32,
    pub recent_files: Vec<PathBuf>,

    // Appearance
    pub theme: Theme,
    pub ui_scale: f32,
    pub accent: [u8; 3],

    // Text editor
    pub editor_font_size: f32,
    pub editor_line_numbers: bool,
    pub editor_highlight_line: bool,
    /// Colour each x y z group, two soft colours in turn.
    pub editor_group_colours: bool,
    /// List parts and primitives while a type 1 line is typed.
    pub complete_refs: bool,
    /// What the list shows: parts (and models), subparts and primitives of the
    /// libraries, and the files next to the part or open in tabs. A folder
    /// typed by name (`p\`, `s\`) is shown anyway.
    pub complete_parts: bool,
    pub complete_subparts: bool,
    pub complete_primitives: bool,
    pub complete_own: bool,
    /// A reference typed without a position goes to the 3D cursor, else to 0,0,0.
    pub complete_at_cursor: bool,

    // 3D view
    pub mouse: MouseScheme,
    /// The top-row digits change the view like the numpad (for keyboards
    /// without one); the select modes then need other keys.
    pub emulate_numpad: bool,
    /// R, S and the gizmo turn and scale about the 3D cursor instead of the
    /// selection's middle.
    pub pivot_cursor: bool,
    pub invert_zoom: bool,
    pub zoom_to_mouse: bool,
    pub move_adjacent: bool,
    pub background_dark: [u8; 3],
    pub background_light: [u8; 3],
    pub show_edges: bool,
    pub show_conds: bool,
    pub show_bfc: bool,
    /// Back faces red and front faces in their own colours (not with `show_bfc`).
    pub show_bfc_back: bool,
    pub show_axes: bool,
    /// Thin outlines of every face over the shaded view.
    pub show_face_wires: bool,
    /// A dot on every vertex, not only in vertex mode.
    pub show_vertex_dots: bool,
    /// Rings where two vertices almost meet.
    pub show_near_misses: bool,
    /// Statistics (view, file, counts) in the 3D view's corner.
    pub show_stats: bool,
    /// Clicks and boxes also pick what is hidden behind faces.
    pub xray: bool,
    /// Edit in place: a click on a subfile of your own (not a library file)
    /// switches to editing it, inside the part.
    pub inline_edit: bool,
    /// How the part around a subfile being edited is drawn.
    pub part_around: PartAround,
    /// Snapping (the magnet, Shift+Tab); Ctrl flips it while held.
    pub snap: bool,
    pub snap_to: SnapTo,
    pub snap_with: SnapWith,
    /// Field of view of the perspective view, top to bottom, in degrees.
    pub fov_deg: f32,
    pub line_width: f32,
    pub cond_width: f32,
    pub ortho_views: bool,
    /// Dragging turns the view any way, also upside down and tilted, instead
    /// of stopping at straight up and straight down.
    pub free_orbit: bool,
    pub cond_own_colour: bool,
    pub cond_colour: [u8; 3],
    /// Draw edge lines (type 2) in `edge_colour` rather than their LDraw edge colour.
    pub edge_own_colour: bool,
    pub edge_colour: [u8; 3],
    /// A floor with a stud grid under the part.
    pub show_floor: bool,
    pub vertex_marker_size: f32,
    pub pick_radius: f32,

    // Precision and checks
    /// Decimals new numbers get while a part is built (coordinates and matrices).
    pub build_decimals: u32,
    /// Decimals of a finished part, for rounding and the checks.
    pub coord_decimals: u32,
    pub matrix_decimals: u32,
    pub collinear_deg: f64,
    pub coplanar_warn_deg: f64,
    pub coplanar_error_deg: f64,
    pub show_info_issues: bool,
    /// A click on a problem also frames its line in the 3D view.
    pub frame_problems: bool,
    /// Warn about T-junctions a little off an edge (Problems panel).
    pub warn_tjunctions: bool,

    // Tools
    pub grid_step: f64,
    pub edger_hard_deg: f64,
    pub edger_flat_deg: f64,
    /// Vertices closer than this are the same one to the Edger.
    pub edger_match: f64,
    pub unify_tolerance: f64,
    /// How far Merge to nearest vertex, edge or face reaches (LDU, 0 = no limit).
    pub merge_limit: f64,
    pub rectifier_flat_deg: f64,

    // Import from LEGO instructions (tex2ldraw)
    /// How to run tex2ldraw's command line: empty finds it (tex2ldraw-cli,
    /// tex2ldraw.exe cli, or a tex2ldraw checkout next to this one).
    pub tex2ldraw_command: String,
    /// Where imported parts are saved: parts/ and parts/s/ inside it.
    pub import_folder: String,
    pub lego_view: LegoView,

    /// Ask GitHub for a newer release at start, at most once a day.
    pub check_updates: bool,
    /// A version not to be told about at start.
    pub skip_update: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            library_path: String::new(),
            other_libraries: vec![],
            author_name: String::new(),
            author_user: String::new(),
            default_license: "Licensed under CC BY 4.0 : see CAreadme.txt".into(),
            main_colour: 16,
            version: SETTINGS_VERSION,
            reopen_last_file: true,
            open_file: None,
            workspace: Default::default(),
            allow_agents: false,
            autosave_minutes: 2,
            recent_files: vec![],
            theme: Theme::Dark,
            ui_scale: 1.0,
            accent: [90, 170, 255],
            editor_font_size: 13.0,
            editor_line_numbers: true,
            editor_highlight_line: true,
            editor_group_colours: true,
            complete_refs: true,
            complete_parts: true,
            complete_subparts: true,
            complete_primitives: true,
            complete_own: true,
            complete_at_cursor: true,
            mouse: MouseScheme::MiddleOrbit,
            emulate_numpad: false,
            pivot_cursor: false,
            invert_zoom: false,
            zoom_to_mouse: true,
            move_adjacent: true,
            background_dark: [58, 61, 68],
            background_light: [232, 234, 238],
            show_edges: true,
            show_conds: true,
            show_bfc: false,
            show_bfc_back: false,
            show_axes: true,
            show_face_wires: true,
            show_vertex_dots: false,
            show_near_misses: false,
            show_stats: true,
            xray: false,
            inline_edit: true,
            part_around: PartAround::default(),
            snap: true,
            snap_to: SnapTo::default(),
            snap_with: SnapWith::default(),
            fov_deg: 30.0,
            line_width: 1.5,
            cond_width: 2.0,
            ortho_views: true,
            free_orbit: false,
            cond_own_colour: true,
            cond_colour: [0xe5, 0x46, 0xff],
            edge_own_colour: true,
            edge_colour: [12, 12, 14],
            show_floor: true,
            vertex_marker_size: 4.0,
            pick_radius: 8.0,
            build_decimals: 10,
            coord_decimals: 4,
            matrix_decimals: 5,
            collinear_deg: 0.025,
            coplanar_warn_deg: 1.0,
            coplanar_error_deg: 3.0,
            show_info_issues: false,
            frame_problems: false,
            warn_tjunctions: false,
            grid_step: 1.0,
            edger_hard_deg: 50.0,
            edger_flat_deg: ldps_core::tools::FLAT_DEG,
            edger_match: ldps_core::tools::MATCH_DIST,
            unify_tolerance: 0.001,
            merge_limit: 1.0,
            rectifier_flat_deg: 0.5,
            tex2ldraw_command: String::new(),
            import_folder: String::new(),
            lego_view: Default::default(),
            check_updates: true,
            skip_update: String::new(),
        }
    }
}

pub const MAX_RECENT: usize = 12;

/// The app's folder in `base`: `LDraw Part Studio`, or `ldraw-part-studio` on Linux.
fn app_folder(base: &std::path::Path) -> PathBuf {
    base.join(if cfg!(any(windows, target_os = "macos")) { "LDraw Part Studio" } else { "ldraw-part-studio" })
}

/// The folder for settings, layout and autosaves: `%APPDATA%\LDraw Part Studio`,
/// `~/Library/Application Support/LDraw Part Studio` or `$XDG_CONFIG_HOME/ldraw-part-studio`.
pub fn config_dir() -> PathBuf {
    // Tests keep to a folder of their own, not the settings of whoever runs them.
    if cfg!(test) {
        return std::env::temp_dir().join(format!("ldps-test-config-{}", std::process::id()));
    }
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let base = if cfg!(windows) {
        env("APPDATA").unwrap_or_else(std::env::temp_dir)
    } else if cfg!(target_os = "macos") {
        env("HOME").map_or_else(std::env::temp_dir, |h| h.join("Library/Application Support"))
    } else {
        env("XDG_CONFIG_HOME").or_else(|| env("HOME").map(|h| h.join(".config"))).unwrap_or_else(std::env::temp_dir)
    };
    app_folder(&base)
}

impl Settings {
    fn path() -> PathBuf {
        config_dir().join("settings.ron")
    }

    pub fn load() -> Settings {
        let mut s: Settings = std::fs::read_to_string(Self::path()).ok().and_then(|t| ron::from_str(&t).ok()).unwrap_or_default();
        s.migrate();
        s
    }

    /// Bring settings from an older version up to date.
    fn migrate(&mut self) {
        if self.version < 1 && self.main_colour == 71 {
            // 71 was the old default; colour 16 now shows LDraw's own yellow.
            self.main_colour = 16;
        }
        if self.version < 2 && self.background_dark == [30, 32, 38] {
            // The old near-black default hid the (dark) edge lines.
            self.background_dark = [58, 61, 68];
        }
        if self.version < 3 && self.mouse == MouseScheme::RightOrbit {
            // Blender's mouse became the default; right-drag was the old one.
            self.mouse = MouseScheme::MiddleOrbit;
        }
        if self.version < 4 {
            // Dots on every vertex in every mode were on for some; vertex
            // dots now belong to vertex mode, as in Blender.
            self.show_vertex_dots = false;
        }
        if self.version < 5 && !self.cond_own_colour && self.cond_colour == [70, 140, 255] && self.cond_width == 1.5 {
            // Conditional lines got a colour of their own, unless their look
            // was changed by hand.
            let new = Settings::default();
            (self.cond_own_colour, self.cond_colour, self.cond_width) = (new.cond_own_colour, new.cond_colour, new.cond_width);
        }
        if self.version < 6 {
            // Older versions reopened the newest recent file.
            self.open_file = self.recent_files.first().cloned();
        }
        if self.version < 7 && self.edger_flat_deg == 0.5 {
            // The old default left out the conditional lines on shallow folds.
            self.edger_flat_deg = Settings::default().edger_flat_deg;
        }
        self.version = SETTINGS_VERSION;
    }

    pub fn save(&self) -> Result<(), String> {
        let dir = config_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default()).map_err(|e| e.to_string())?;
        // Write then rename, so a crash never leaves a half-written file.
        let tmp = dir.join("settings.ron.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, Self::path()).map_err(|e| e.to_string())
    }

    pub fn add_recent(&mut self, path: PathBuf) {
        self.recent_files.retain(|p| p != &path);
        self.recent_files.insert(0, path);
        self.recent_files.truncate(MAX_RECENT);
    }

    /// The LDraw.org user name, without the brackets some type around it.
    pub fn user_name(&self) -> &str {
        self.author_user.trim().trim_start_matches('[').trim_end_matches(']').trim()
    }

    /// The name for a history line: `[user]`, else `{Real Name}`.
    pub fn history_name(&self) -> Option<String> {
        match (self.user_name(), self.author_name.trim()) {
            ("", "") => None,
            ("", n) => Some(format!("{{{n}}}")),
            (u, _) => Some(format!("[{u}]")),
        }
    }

    /// The header author line, from the name and user name.
    pub fn author_line(&self) -> String {
        match (self.author_name.trim(), self.user_name()) {
            ("", "") => "Your Name [username]".into(),
            (n, "") => n.to_string(),
            ("", u) => format!("[{u}]"),
            (n, u) => format!("{n} [{u}]"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_license_saved_under_its_old_name_still_loads() {
        let s: Settings = ron::from_str("(default_licence: \"Licensed under CC BY 4.0 : see CAreadme.txt\")").unwrap();
        assert_eq!(s.default_license, "Licensed under CC BY 4.0 : see CAreadme.txt");
        assert!(ron::ser::to_string(&s).unwrap().contains("default_license:"));
    }

    #[test]
    fn old_files_still_load() {
        // A file with one field and one unknown field loads with defaults.
        let s: Settings = ron::from_str("(main_colour: 4, something_removed: 1)").unwrap();
        assert_eq!(s.main_colour, 4);
        // The old default grey becomes LDraw's yellow once, and stays a
        // choice after that.
        let mut old: Settings = ron::from_str("(main_colour: 71)").unwrap();
        old.migrate();
        assert_eq!(old.main_colour, 16);
        let mut chosen: Settings = ron::from_str("(main_colour: 71, version: 1)").unwrap();
        chosen.migrate();
        assert_eq!(chosen.main_colour, 71);
        assert_eq!(s.coord_decimals, 4);
    }

    #[test]
    fn round_trip() {
        let mut s = Settings { author_name: "A. Person".into(), ..Default::default() };
        s.add_recent(PathBuf::from("a.dat"));
        let t = ron::ser::to_string(&s).unwrap();
        assert_eq!(ron::from_str::<Settings>(&t).unwrap(), s);
        assert_eq!(s.author_line(), "A. Person");
        for user in ["aperson", "[aperson]", " [aperson] "] {
            s.author_user = user.into();
            assert_eq!(s.author_line(), "A. Person [aperson]");
        }
    }
}

#[cfg(test)]
mod look_tests {
    use super::*;

    #[test]
    fn the_old_flat_angle_of_the_edger_becomes_the_new_one() {
        let after = |version, edger_flat_deg| {
            let mut s = Settings { version, edger_flat_deg, ..Default::default() };
            s.migrate();
            s.edger_flat_deg
        };
        assert_eq!((after(6, 0.5), after(6, 1.0), after(7, 0.5)), (0.1, 1.0, 0.5), "only the old default");
    }

    #[test]
    fn conditional_lines_get_the_new_look_unless_changed() {
        let old = Settings { version: 4, cond_own_colour: false, cond_colour: [70, 140, 255], cond_width: 1.5, ..Default::default() };
        let look = |mut s: Settings| {
            s.migrate();
            (s.cond_own_colour, s.cond_colour, s.cond_width)
        };
        assert_eq!(look(old.clone()), (true, [0xe5, 0x46, 0xff], 2.0));
        assert_eq!(look(Settings { cond_width: 3.0, ..old.clone() }), (false, [70, 140, 255], 3.0));
        assert_eq!(look(Settings { version: 5, ..old }), (false, [70, 140, 255], 1.5), "changed back afterwards");
    }
}
