//! Pictures of the 3D view without a window, drawn by the app's own renderer:
//! the `render` command and the picture tests.

use super::*;
use crate::headless::Headless;
use glam::DMat4;

/// What to draw and how; the defaults are the app's own settings.
#[derive(Clone, Debug)]
pub struct Shot {
    pub size: [u32; 2],
    pub view: StdView,
    /// Extra turn from `view`, degrees: to the right, upwards.
    pub yaw: f64,
    pub pitch: f64,
    /// Above 1 is closer.
    pub zoom: f64,
    pub ortho: bool,
    pub dark: bool,
    pub bfc: Option<bool>,
    /// Back faces red, front faces in their own colours.
    pub bfc_back: Option<bool>,
    pub xray: Option<bool>,
    pub lighting: Option<bool>,
    pub edges: Option<bool>,
    pub conds: Option<bool>,
    pub floor: Option<bool>,
    /// Lines of the file to show selected (1-based, as in the editor).
    pub select: Vec<usize>,
}

impl Default for Shot {
    fn default() -> Self {
        Shot {
            size: [1200, 900],
            view: StdView::Iso,
            yaw: 0.0,
            pitch: 0.0,
            zoom: 1.0,
            ortho: false,
            dark: true,
            bfc: None,
            bfc_back: None,
            xray: None,
            lighting: None,
            edges: None,
            conds: None,
            floor: None,
            select: vec![],
        }
    }
}

/// A finished picture and the camera it was taken with.
pub struct Picture {
    pub image: image::RgbaImage,
    /// World (mesh) to clip space, for the picture tests to find points.
    #[cfg_attr(not(test), allow(dead_code))]
    pub view_proj: DMat4,
}

#[cfg(test)]
impl Picture {
    /// Pixel position of a point of the part, if in front of the camera.
    pub fn project(&self, p: [f64; 3]) -> Option<(f32, f32)> {
        let (w, h) = self.image.dimensions();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32, h as f32));
        crate::viewport::project(&self.view_proj, rect, p).map(|p| (p.x, p.y))
    }

    pub fn pixel(&self, x: f32, y: f32) -> Option<[u8; 3]> {
        let (w, h) = self.image.dimensions();
        if x < 0.0 || y < 0.0 || x >= w as f32 || y >= h as f32 {
            return None;
        }
        let p = self.image.get_pixel(x as u32, y as u32).0;
        Some([p[0], p[1], p[2]])
    }
}

impl App {
    /// The app as `render` uses it: the user's settings and library, no window.
    pub fn for_pictures() -> App {
        let settings = Settings::load();
        let library = open_library(&settings);
        let mut app = App::bare(settings, Keymap::default(), library, Dock::default(), None);
        app.apply_view_settings();
        app.apply_other_settings();
        app
    }

    /// Load a file to draw, without touching recent files or settings.
    pub fn load_for_picture(&mut self, path: &std::path::Path) -> Result<(), String> {
        let (text, eol) = tabs::read_ldraw(path).map_err(|e| format!("{}: {e}", path.display()))?;
        self.eol = eol;
        self.path = Some(path.to_path_buf());
        self.set_text(text, true);
        Ok(())
    }

    /// Draw the open file as the 3D view would, framed whole.
    pub fn picture(&mut self, gpu: &Headless, shot: &Shot) -> Result<Picture, String> {
        // Each picture starts from the settings, not from the last picture.
        self.apply_view_settings();
        let o = &mut self.viewport.options;
        let set = |v: &mut bool, x: Option<bool>| {
            if let Some(x) = x {
                *v = x;
            }
        };
        set(&mut o.bfc, shot.bfc);
        set(&mut o.bfc_back, shot.bfc_back);
        set(&mut o.xray, shot.xray);
        set(&mut o.lighting, shot.lighting);
        set(&mut o.edges, shot.edges);
        set(&mut o.conds, shot.conds);
        set(&mut o.floor, shot.floor);
        o.ortho_views = false;
        let selected: Vec<usize> = shot.select.iter().filter(|&&l| l > 0).map(|l| l - 1).collect();
        let copies: Vec<u32> = self.copies.iter().map(|c| c.0).collect();
        self.viewport.prepare(&gpu.device, &self.mesh, self.version, &selected, &copies, shot.dark);
        self.viewport.set_view(shot.view);
        if let Some((lo, hi)) = self.mesh.bounds() {
            self.viewport.frame_box(lo, hi);
        }
        let cam = &mut self.viewport.camera;
        cam.yaw += shot.yaw.to_radians();
        cam.pitch = (cam.pitch + shot.pitch.to_radians()).clamp(-1.55, 1.55);
        cam.distance /= shot.zoom.max(0.01);
        cam.ortho = shot.ortho;
        let (view_proj, _, _) = self.viewport.render(&gpu.device, &gpu.queue, shot.size, 1.0, shot.dark);
        let image = self.viewport.read_pixels(&gpu.device, &gpu.queue).ok_or("could not read the picture back")?;
        Ok(Picture { image, view_proj })
    }
}

fn parse_view(s: &str) -> Option<StdView> {
    Some(match s.to_ascii_lowercase().as_str() {
        "front" => StdView::Front,
        "back" => StdView::Back,
        "left" => StdView::Left,
        "right" => StdView::Right,
        "top" => StdView::Top,
        "bottom" => StdView::Bottom,
        "iso" => StdView::Iso,
        _ => return None,
    })
}

pub const RENDER_HELP: &str = "\
ldps-app render FILE [options]   Draw FILE's 3D view to a PNG, as the app shows it.

  --out PATH         where to write it (default: FILE with .png)
  --size WxH         pixels (default 1200x900)
  --view NAME        front, back, left, right, top, bottom or iso (default iso)
  --yaw DEG          turn right from that view (negative: left)
  --pitch DEG        turn upwards from that view (negative: down)
  --zoom F           closer (2 is twice as close) or further (0.5)
  --ortho            orthographic instead of perspective
  --light            light theme background
  --bfc / --no-bfc   BFC colours (green front, red back)
  --bfc-back         Red back faces, front faces in their own colours
  --xray             see-through faces
  --flat             no lighting
  --no-edges         hide edge lines
  --no-conds         hide conditional lines
  --no-floor         hide the floor grid
  --select N,N-M     show these file lines selected

Settings (colours, line width, library) are the app's own.";

/// `ldps-app render …`: the arguments after `render`.
pub fn run(args: &[String]) -> Result<std::path::PathBuf, String> {
    let mut shot = Shot::default();
    let mut file = None;
    let mut out = None;
    let mut it = args.iter();
    let num = |v: Option<&String>, what: &str| -> Result<f64, String> {
        v.and_then(|s| s.parse().ok()).ok_or(format!("{what} needs a number"))
    };
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => return Err(RENDER_HELP.into()),
            "--out" | "-o" => out = it.next().map(std::path::PathBuf::from),
            "--size" => {
                let s = it.next().ok_or("--size needs WxH")?;
                let (w, h) = s.split_once(['x', 'X']).ok_or("--size needs WxH")?;
                let p = |v: &str| v.trim().parse::<u32>().ok().filter(|&n| (16..=8192).contains(&n));
                shot.size = [p(w).ok_or("bad width")?, p(h).ok_or("bad height")?];
            }
            "--view" => {
                let v = it.next().ok_or("--view needs a name")?;
                shot.view = parse_view(v).ok_or(format!("unknown view {v}"))?;
            }
            "--yaw" => shot.yaw = num(it.next(), "--yaw")?,
            "--pitch" => shot.pitch = num(it.next(), "--pitch")?,
            "--zoom" => shot.zoom = num(it.next(), "--zoom")?,
            "--ortho" => shot.ortho = true,
            "--light" => shot.dark = false,
            "--bfc" => shot.bfc = Some(true),
            "--no-bfc" => shot.bfc = Some(false),
            "--bfc-back" => shot.bfc_back = Some(true),
            "--xray" => shot.xray = Some(true),
            "--flat" => shot.lighting = Some(false),
            "--no-edges" => shot.edges = Some(false),
            "--no-conds" => shot.conds = Some(false),
            "--no-floor" => shot.floor = Some(false),
            "--select" => {
                let v = it.next().ok_or("--select needs line numbers")?;
                for part in v.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                    let n = |s: &str| s.trim().parse::<usize>().map_err(|_| format!("bad line number {s}"));
                    match part.split_once('-') {
                        Some((a, b)) => shot.select.extend(n(a)?..=n(b)?),
                        None => shot.select.push(n(part)?),
                    }
                }
            }
            s if s.starts_with('-') => return Err(format!("unknown option {s}\n\n{RENDER_HELP}")),
            s => file = Some(std::path::PathBuf::from(s)),
        }
    }
    let file = file.ok_or(RENDER_HELP)?;
    let out = out.unwrap_or_else(|| file.with_extension("png"));
    let gpu = Headless::new()?;
    let mut app = App::for_pictures();
    app.load_for_picture(&file)?;
    let picture = app.picture(&gpu, &shot)?;
    picture.image.save(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    //! Pictures of small parts, checked pixel by pixel. They need a GPU and
    //! pass with a note when there is none.

    use super::*;
    use glam::DVec3;

    fn gpu() -> Option<Headless> {
        match Headless::new() {
            Ok(g) => Some(g),
            Err(e) => {
                eprintln!("no GPU, picture test skipped: {e}");
                None
            }
        }
    }

    fn part_app(body: &str) -> App {
        let mut app = App::bare(Settings::default(), Keymap::default(), None, Dock::default(), None);
        app.apply_view_settings();
        app.set_text(format!("0 Test\n0 Name: test.dat\n0 Author: Test\n0 !LDRAW_ORG Unofficial_Part\n\n0 BFC CERTIFY CCW\n\n{body}"), true);
        app
    }

    /// Plain: no floor, no lighting, so a face is one colour.
    fn plain() -> Shot {
        Shot { size: [600, 450], floor: Some(false), lighting: Some(false), ..Shot::default() }
    }

    fn fmt(v: f64) -> String {
        let s = format!("{v:.4}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s == "-0" { "0".into() } else { s.into() }
    }

    fn pt(p: DVec3) -> String {
        format!("{} {} {}", fmt(p.x), fmt(p.y), fmt(p.z))
    }

    /// A stud on a plate: a closed cylinder (radius 6, height 4, `n` sides)
    /// standing on a 40 × 40 square at y = 0, LDraw style: -Y is up, faces
    /// counter-clockwise seen from outside, edges round the foot and the top,
    /// conditional lines down the sides.
    fn stud(n: usize) -> String {
        stud_with(n, true)
    }

    /// The stud, with or without the edges round its foot.
    fn stud_with(n: usize, foot: bool) -> String {
        let r = 6.0;
        let at = |k: usize, y: f64| {
            let a = k as f64 / n as f64 * std::f64::consts::TAU;
            DVec3::new(r * a.cos(), y, r * a.sin())
        };
        let mut s = String::new();
        // The plate's top, seen from above (-Y): counter-clockwise from there.
        s += "4 15 -20 0 -20 20 0 -20 20 0 20 -20 0 20\n";
        for k in 0..n {
            let (b0, b1, t0, t1) = (at(k, 0.0), at(k + 1, 0.0), at(k, -4.0), at(k + 1, -4.0));
            s += &format!("4 15 {} {} {} {}\n", pt(b0), pt(b1), pt(t1), pt(t0));
            s += &format!("3 15 0 -4 0 {} {}\n", pt(t0), pt(t1));
            if foot {
                s += &format!("2 24 {} {}\n", pt(b0), pt(b1));
            }
            s += &format!("2 24 {} {}\n", pt(t0), pt(t1));
            s += &format!("5 24 {} {} {} {}\n", pt(b1), pt(t1), pt(at(k, 0.0)), pt(at(k + 2, 0.0)));
        }
        s
    }

    fn red(c: [u8; 3]) -> bool {
        c[0] > 150 && c[1] < 90 && c[2] < 90
    }

    fn dark(c: [u8; 3]) -> bool {
        c.iter().map(|&v| v as u32).sum::<u32>() < 3 * 70
    }

    #[test]
    fn a_closed_certified_part_shows_no_red_in_bfc_view_from_any_side() {
        let Some(gpu) = gpu() else { return };
        let mut app = part_app(&stud(16));
        // From above at several heights and round the stud, low enough to see
        // the side at a glancing angle along its outline.
        for (view, pitch) in [(StdView::Iso, 0.0), (StdView::Iso, -25.0), (StdView::Front, 8.0), (StdView::Top, 0.0)] {
            for yaw in [0.0, 20.0, 70.0] {
                let shot = Shot { view, yaw, pitch, bfc: Some(true), edges: Some(false), conds: Some(false), zoom: 1.6, ..plain() };
                let pic = app.picture(&gpu, &shot).unwrap();
                let reds = pic.image.pixels().filter(|p| red([p[0], p[1], p[2]])).count();
                assert!(reds < 3, "{view:?} yaw {yaw} pitch {pitch}: {reds} red pixels");
            }
        }
    }

    #[test]
    fn a_closed_part_shows_no_red_in_orthographic_views_either() {
        let Some(gpu) = gpu() else { return };
        let mut app = part_app(&stud(16));
        let mut all = 0;
        for (view, pitch) in [(StdView::Iso, 0.0), (StdView::Iso, -25.0), (StdView::Front, 8.0), (StdView::Front, 1.0), (StdView::Top, 0.0)] {
            for yaw in [0.0, 5.0, 20.0, 70.0] {
                let shot = Shot { view, yaw, pitch, ortho: true, bfc: Some(true), edges: Some(false), conds: Some(false), zoom: 1.6, ..plain() };
                let pic = app.picture(&gpu, &shot).unwrap();
                all += pic.image.pixels().filter(|p| red([p[0], p[1], p[2]])).count();
            }
        }
        assert!(all < 10, "{all} red pixels");
    }

    #[test]
    fn a_line_that_goes_past_the_camera_is_still_drawn() {
        let Some(gpu) = gpu() else { return };
        // Through the middle of the view and out behind the eye. The other
        // lines' far control points are behind it too: on the same side of
        // the line (shown), and on either side (not shown).
        let long = "-100 -60 -100 100 60 100";
        for (line, shown) in [
            (format!("2 24 {long}\n"), true),
            (format!("5 24 {long} -90 -60 -100 100 60 90\n"), true),
            (format!("5 24 {long} -90 -60 -100 90 60 100\n"), false),
        ] {
            let mut app = part_app(&line);
            for ortho in [false, true] {
                let shot = Shot { yaw: 15.0, zoom: 30.0, dark: false, ortho, ..plain() };
                let pic = app.picture(&gpu, &shot).unwrap();
                let n = pic.image.pixels().filter(|p| dark([p[0], p[1], p[2]])).count();
                assert_eq!(n > 200, shown, "{line} ortho {ortho}: {n} dark pixels");
                assert!(shown || n == 0, "{line} ortho {ortho}: {n} dark pixels");
            }
        }
    }

    /// Points along a line's projection, every two pixels, ends left out:
    /// how many there are, and those not drawn dark (edge colour).
    fn coverage(pic: &Picture, a: DVec3, b: DVec3) -> Option<(usize, Vec<(f32, f32)>)> {
        let (pa, pb) = (pic.project(a.into())?, pic.project(b.into())?);
        let len = ((pb.0 - pa.0).powi(2) + (pb.1 - pa.1).powi(2)).sqrt();
        let steps = (len / 2.0) as usize;
        let mut misses = vec![];
        let mut all = 0;
        for i in 1..steps.saturating_sub(1) {
            let t = i as f32 / steps as f32;
            let (x, y) = (pa.0 + (pb.0 - pa.0) * t, pa.1 + (pb.1 - pa.1) * t);
            // The line is about two pixels wide: look at the pixel and its neighbours.
            let near = [(0.0, 0.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)];
            all += 1;
            if !near.iter().any(|(dx, dy)| pic.pixel(x + dx, y + dy).is_some_and(dark)) {
                misses.push((x, y));
            }
        }
        Some((all, misses))
    }

    #[test]
    fn edges_at_a_studs_foot_are_whole_seen_from_low_down() {
        let Some(gpu) = gpu() else { return };
        let n = 16;
        let mut app = part_app(&stud(n));
        let at = |k: usize| {
            let a = k as f64 / n as f64 * std::f64::consts::TAU;
            DVec3::new(6.0 * a.cos(), 0.0, 6.0 * a.sin())
        };
        for pitch in [10.0, 20.0, 30.0, 45.0, 60.0, 75.0] {
            let shot = Shot { view: StdView::Front, pitch, zoom: 1.6, conds: Some(false), dark: false, ..plain() };
            let pic = app.picture(&gpu, &shot).unwrap();
            // The front half of the foot circle (towards the camera, -Z).
            let (mut all, mut misses) = (0, vec![]);
            for k in n / 2..n {
                let (a, m) = coverage(&pic, at(k), at(k + 1)).unwrap();
                all += a;
                misses.extend(m);
            }
            assert!(all > 20, "too few samples: {all}");
            // Where the foot turns behind the stud, the stud's side is seen
            // edge-on and may thin the line out for a few pixels; nowhere else.
            let (left, right) = (pic.project(at(n / 2).into()).unwrap().0, pic.project(at(0).into()).unwrap().0);
            let gaps: Vec<_> = misses.iter().filter(|(x, _)| (x - left).abs() > 5.0 && (x - right).abs() > 5.0).collect();
            assert!(gaps.is_empty(), "pitch {pitch}: {} of {all} points along the foot not drawn: {gaps:?}", gaps.len());
            assert!(misses.len() * 10 <= all, "pitch {pitch}: {} of {all} points not drawn", misses.len());
        }
    }

    #[test]
    fn edge_and_conditional_lines_have_their_own_thickness() {
        let Some(gpu) = gpu() else { return };
        // Alone and apart: an edge line (dark) and a conditional line (blue).
        let mut app = part_app("2 24 -20 0 0 -20 20 0\n5 24 20 0 0 20 20 0 30 0 5 30 20 5\n");
        app.settings.cond_own_colour = true;
        app.settings.cond_colour = [70, 140, 255];
        app.viewport.options.all_conds = true;
        let shot = Shot { view: StdView::Front, dark: false, ..plain() };
        let mut count = |edge: f32, cond: f32| {
            app.settings.line_width = edge;
            app.settings.cond_width = cond;
            app.apply_view_settings();
            let pic = app.picture(&gpu, &shot).unwrap();
            let of = |f: fn(&[u8; 3]) -> bool| pic.image.pixels().filter(|p| f(&[p[0], p[1], p[2]])).count();
            (of(|c| c.iter().all(|x| *x < 90)), of(|c| c[2] as i32 - c[0] as i32 > 90))
        };
        let (e, c) = count(1.5, 1.5);
        assert!(e > 0 && c > 0, "{e} {c}");
        let (e2, c2) = count(1.5, 6.0);
        assert!(c2 > 2 * c && e2.abs_diff(e) * 10 <= e, "conditional only: {e} {c} to {e2} {c2}");
        let (e3, c3) = count(6.0, 1.5);
        assert!(e3 > 2 * e && c3.abs_diff(c) * 10 <= c, "edge only: {e} {c} to {e3} {c3}");
    }

    #[test]
    fn conditional_lines_look_like_edge_lines_unless_all_are_shown() {
        let Some(gpu) = gpu() else { return };
        let shot = Shot { view: StdView::Front, dark: false, ..plain() };
        let picture = |all: bool, body: &str| {
            let mut app = part_app(body);
            app.viewport.options.all_conds = all;
            app.picture(&gpu, &shot).unwrap().image
        };
        let edge = "2 24 -20 0 0 -20 20 0\n";
        let cond = format!("{edge}5 24 20 0 0 20 20 0 30 0 5 30 20 5\n");
        let both = format!("{edge}2 24 20 0 0 20 20 0\n");
        let purple = |i: &image::RgbaImage| i.pixels().filter(|p| p[0] as i32 - p[1] as i32 > 90 && p[2] as i32 - p[1] as i32 > 90).count();
        let usual = picture(false, &cond);
        assert_eq!(purple(&usual), 0);
        assert!(usual == picture(false, &both), "as an edge line");
        assert!(purple(&picture(true, &cond)) > 0);
    }

    #[test]
    fn lines_with_a_colour_of_their_own_keep_it() {
        let Some(gpu) = gpu() else { return };
        let shot = Shot { view: StdView::Front, dark: false, ..plain() };
        let count = |all: bool, faces: bool, body: &str| {
            let mut app = part_app(body);
            app.viewport.options.all_conds = all;
            app.viewport.options.faces = faces;
            let i = app.picture(&gpu, &shot).unwrap().image;
            let of = |f: fn(i32, i32, i32) -> bool| i.pixels().filter(|p| f(p[0] as i32, p[1] as i32, p[2] as i32)).count();
            (of(|r, g, b| r - g > 90 && r - b > 90), of(|r, g, b| r - g > 90 && b - g > 90))
        };
        // Red stands out from the part's yellow and the dark edge lines. A
        // direct colour, as there is no library here to look 4 up in.
        let quad = "4 16 -20 0 0 -20 20 0 20 20 0 20 0 0\n";
        assert_eq!(count(false, true, &format!("{quad}2 24 -20 0 0 -20 20 0\n")).0, 0);
        let red = format!("{quad}2 0x2FF0000 -20 0 0 -20 20 0\n");
        assert!(count(false, true, &red).0 > 0);
        assert!(count(false, false, &red).0 > 0, "also in wireframe");
        // A conditional line too, but for the purple while all are shown.
        let cond = "2 24 -20 0 0 -20 20 0\n5 0x2FF0000 20 0 0 20 20 0 30 0 5 30 20 5\n";
        let (red, purple) = count(false, true, cond);
        assert!(red > 0 && purple == 0, "{red} {purple}");
        let (red, purple) = count(true, true, cond);
        assert!(red == 0 && purple > 0, "{red} {purple}");
    }

    #[test]
    fn edges_behind_faces_stay_hidden() {
        let Some(gpu) = gpu() else { return };
        let n = 16;
        let mut app = part_app(&stud(n));
        let at = |k: usize| {
            let a = k as f64 / n as f64 * std::f64::consts::TAU;
            DVec3::new(6.0 * a.cos(), 0.0, 6.0 * a.sin())
        };
        let mut bare = part_app(&stud_with(n, false));
        for pitch in [10.0, 30.0, 60.0] {
            let shot = Shot { view: StdView::Front, pitch, zoom: 1.6, conds: Some(false), dark: false, ..plain() };
            let pic = app.picture(&gpu, &shot).unwrap();
            let without = bare.picture(&gpu, &shot).unwrap();
            // The back half of the foot circle is behind the stud, up to close
            // to its outline, where the stud's side is seen edge-on. Other lines
            // cross it on screen, so it shows only where the picture differs
            // from one without the foot's edges.
            for k in 1..n / 2 - 1 {
                let (pa, pb) = (pic.project(at(k).into()).unwrap(), pic.project(at(k + 1).into()).unwrap());
                let steps = 12;
                for i in 1..steps {
                    let t = i as f32 / steps as f32;
                    let (x, y) = (pa.0 + (pb.0 - pa.0) * t, pa.1 + (pb.1 - pa.1) * t);
                    let (a, b) = (pic.pixel(x, y).unwrap(), without.pixel(x, y).unwrap());
                    let diff: i32 = (0..3).map(|c| (a[c] as i32 - b[c] as i32).abs()).sum();
                    assert!(diff < 30, "pitch {pitch}, segment {k}: hidden edge drawn at ({x:.0}, {y:.0}): {a:?} instead of {b:?}");
                }
            }
        }
    }

    #[test]
    fn render_writes_a_png() {
        let Some(_) = gpu() else { return };
        let dir = std::env::temp_dir().join(format!("ldps-render-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dat = dir.join("stud.dat");
        std::fs::write(&dat, format!("0 Stud\n0 BFC CERTIFY CCW\n{}", stud(8))).unwrap();
        let png = dir.join("out.png");
        let args: Vec<String> =
            [dat.to_str().unwrap(), "--out", png.to_str().unwrap(), "--size", "320x240", "--view", "top"].map(String::from).to_vec();
        let out = run(&args).unwrap();
        assert_eq!(out, png);
        let img = image::open(&png).unwrap();
        assert_eq!((img.width(), img.height()), (320, 240));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Writes pictures of the test parts for a person to look at:
    /// `LDPS_SHOTS=folder cargo test -p ldps-app write_shots -- --ignored`.
    #[test]
    #[ignore]
    fn write_shots() {
        let Some(gpu) = gpu() else { return };
        let dir = std::path::PathBuf::from(std::env::var("LDPS_SHOTS").unwrap_or_else(|_| "target/shots".into()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = part_app(&stud(16));
        let shots = [
            ("stud-iso", Shot { zoom: 1.6, ..plain() }),
            ("stud-low", Shot { view: StdView::Front, pitch: 20.0, zoom: 1.6, conds: Some(false), dark: false, ..plain() }),
            ("stud-bfc", Shot { pitch: -25.0, yaw: 20.0, bfc: Some(true), zoom: 1.6, ..plain() }),
            ("stud-bfc-front", Shot { view: StdView::Front, pitch: 8.0, bfc: Some(true), zoom: 1.6, ..plain() }),
            ("stud-low-10", Shot { view: StdView::Front, pitch: 10.0, zoom: 1.6, conds: Some(false), dark: false, ..plain() }),
        ];
        for (name, shot) in shots {
            app.picture(&gpu, &shot).unwrap().image.save(dir.join(format!("{name}.png"))).unwrap();
        }
    }
}
