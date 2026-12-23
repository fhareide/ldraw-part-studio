//! Updating Part Studio in place (`docs/update-decisions.md`).
//!
//! At start, at most once a day, GitHub is asked for the latest release
//! (Settings > General turns it off); Help > Check for updates asks at once.
//! Nothing is sent but the request. A newer release is shown with its notes.
//! **Update now** downloads this system's package, checks it against the size
//! and SHA-256 GitHub gives, unpacks it in a hidden folder next to the app,
//! tries it, and swaps it in under the app's own name. The version that was
//! there is moved into that folder, as a running program can be moved but not
//! overwritten, and deleted at the next start. When any of it fails, the app
//! is as it was.

use super::shell::{dialog_button, dialog_frame};
use super::t2l::{self, Release};
use super::{AfterSave, App};
use crate::settings::config_dir;
use eframe::egui;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const REPO: &str = "fhareide/ldraw-part-studio";
const PAGE: &str = "https://github.com/fhareide/ldraw-part-studio/releases/latest";
const NAME: &str = "LDraw Part Studio";
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The program's name in the packages; one built from source is `ldps-app`.
const PROGRAM: &str = if cfg!(windows) { "ldraw-part-studio.exe" } else { "ldraw-part-studio" };
const CHECKER: &str = if cfg!(windows) { "ldps.exe" } else { "ldps" };
/// The hidden folder next to the app: the new version before the swap, and
/// the old one after it.
const STAGE: &str = ".ldraw-part-studio-update";
const CHECK_EVERY: Duration = Duration::from_secs(24 * 3600);

/// What to start once the window has closed: the app, and its arguments.
static RELAUNCH: Mutex<Option<(PathBuf, Vec<OsString>)>> = Mutex::new(None);

#[derive(Default)]
enum Step {
    #[default]
    Idle,
    Checking(Receiver<Result<Release, String>>),
    UpToDate,
    Found(Release),
    Working {
        release: Release,
        done: Arc<AtomicU64>,
        cancel: Arc<AtomicBool>,
        rx: Receiver<Result<PathBuf, String>>,
    },
    /// In place: the app to start.
    Ready(Release, PathBuf),
    Failed(String),
}

#[derive(Default)]
pub(super) struct UpdateState {
    step: Step,
    /// The dialog shows. (A check at start shows it only for a new version.)
    open: bool,
    /// Quit, then start the new version.
    restart: bool,
}

// ------------------------------------------------------------ the files

/// What an update replaces: the app bundle on macOS, else the program.
fn target() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().and_then(|p| p.canonicalize()).map_err(|e| e.to_string())?;
    target_of(&exe, cfg!(target_os = "macos"))
}

fn target_of(exe: &Path, macos: bool) -> Result<PathBuf, String> {
    if exe.file_stem().is_some_and(|n| n == "ldps-app") {
        return Err("This copy was built from source, so it doesn't update itself.".into());
    }
    let t = if macos {
        let app = exe.ancestors().find(|p| p.extension().is_some_and(|x| x == "app"));
        app.ok_or("This copy is not an app bundle, so it can't update itself.")?.to_path_buf()
    } else {
        exe.to_path_buf()
    };
    let moved = "Move LDraw Part Studio to the Applications folder and start it from there; then it can update itself.";
    // Gatekeeper runs an app that was only just downloaded from a read-only copy.
    if macos && t.to_string_lossy().contains("/AppTranslocation/") {
        return Err(format!("macOS is running this app from a temporary copy. {moved}"));
    }
    let folder = t.parent().unwrap_or(Path::new("/"));
    if macos && t.starts_with("/Volumes") {
        return Err(format!("This app is running from the disk image. {moved}"));
    }
    let probe = folder.join(format!(".ldps-write-{}", std::process::id()));
    if std::fs::write(&probe, "").is_err() {
        return Err(format!("Part Studio can't write to its own folder ({}), so it can't update itself there.", folder.display()));
    }
    let _ = std::fs::remove_file(&probe);
    Ok(t)
}

fn supported() -> Result<(), String> {
    if cfg!(target_os = "macos") || std::env::consts::ARCH == "x86_64" {
        Ok(())
    } else {
        Err("The releases for this system are built for x86-64 only.".into())
    }
}

fn stage(app: &Path) -> PathBuf {
    app.with_file_name(STAGE)
}

fn is_there(p: &Path) -> bool {
    p.symlink_metadata().is_ok()
}

/// Delete a file or folder; false when some of it is still in use.
fn remove(p: &Path) -> bool {
    let is_dir = p.symlink_metadata().is_ok_and(|m| m.is_dir());
    let _ = if is_dir { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
    !is_there(p)
}

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    cmd
}

/// Unpack the package into `dir`: what is new, and what it replaces.
fn unpack(package: &Path, dir: &Path, app: &Path) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Could not make {}: {e}", dir.display()))?;
    if app.extension().is_some_and(|x| x == "app") {
        // Under the app's own name from the start: macOS remembers a bundle
        // by the name it first saw.
        let new = dir.join(app.file_name().unwrap_or_default());
        t2l::copy_app(package, &new)?;
        return Ok(vec![(new, app.to_path_buf())]);
    }
    // Windows' own tar reads .zip; another one first in PATH may not.
    let tar = std::env::var_os("SystemRoot").filter(|_| cfg!(windows)).map(|r| PathBuf::from(r).join("System32\\tar.exe"));
    t2l::run(hidden(&mut Command::new(tar.unwrap_or_else(|| "tar".into()))).arg("-xf").arg(package).arg("-C").arg(dir))?;
    let program = t2l::find_named(dir, PROGRAM).ok_or("The download holds no Part Studio program")?;
    let from = program.parent().unwrap_or(dir).to_path_buf();
    let mut out = vec![(program, app.to_path_buf())];
    for n in [CHECKER, "README.md", "LICENSE"] {
        // Only what came with the app and is still beside it.
        let (new, old) = (from.join(n), app.with_file_name(n));
        let ours = n == CHECKER || app.with_file_name(CHECKER).is_file();
        if ours && new.is_file() && old.is_file() {
            out.push((new, old));
        }
    }
    Ok(out)
}

/// The new version runs on this computer, and is the one it should be.
fn try_it(new: &Path, version: &str) -> Result<(), String> {
    let folder = if new.is_dir() { new.join("Contents/MacOS") } else { new.parent().unwrap_or(new).to_path_buf() };
    let out = hidden(Command::new(folder.join(CHECKER)).arg("--version")).output();
    let out = out.map_err(|e| format!("The new version doesn't start on this computer ({e})"))?;
    let said = String::from_utf8_lossy(&out.stdout);
    if out.status.success() && said.trim() == format!("ldps {version}") {
        Ok(())
    } else {
        let why = format!("{}{}", said.trim(), String::from_utf8_lossy(&out.stderr).trim());
        Err(format!("The new version doesn't start on this computer: {}", if why.is_empty() { "it said nothing" } else { &why }))
    }
}

/// Put each new file in its place, what was there moved into `stage`. All of
/// them or none.
fn swap(files: &[(PathBuf, PathBuf)], stage: &Path) -> Result<(), String> {
    let old = (0..50).map(|n| stage.join(format!("old{n}"))).find(|p| remove(p)).ok_or("Old versions could not be deleted")?;
    std::fs::create_dir_all(&old).map_err(|e| e.to_string())?;
    let mut done: Vec<(&Path, PathBuf)> = vec![];
    for (new, place) in files {
        let aside = old.join(place.file_name().unwrap_or_default());
        let r = std::fs::rename(place, &aside).and_then(|()| {
            std::fs::rename(new, place).inspect_err(|_| {
                let _ = std::fs::rename(&aside, place);
            })
        });
        if let Err(e) = r {
            for (place, aside) in done.iter().rev() {
                // The new one is taken away first: a folder is not replaced by a rename.
                let _ = std::fs::rename(place, stage.join("new-failed"));
                let _ = std::fs::rename(aside, place);
                remove(&stage.join("new-failed"));
            }
            return Err(format!("Could not put the new version in place: {e}"));
        }
        done.push((place, aside));
    }
    Ok(())
}

/// Put a downloaded, checked package in the place of `app`.
fn put_in_place(package: &Path, app: &Path, version: &str) -> Result<(), String> {
    let stage = stage(app);
    let new = stage.join("new");
    remove(&new);
    let r = unpack(package, &new, app).and_then(|files| {
        try_it(&files[0].0, version)?;
        swap(&files, &stage)
    });
    remove(&new);
    r
}

fn install(rel: &Release, app: &Path, done: &AtomicU64, cancel: &AtomicBool, ctx: &egui::Context) -> Result<(), String> {
    let stage = stage(app);
    std::fs::create_dir_all(&stage).map_err(|e| format!("Could not make {}: {e}", stage.display()))?;
    #[cfg(windows)]
    {
        let _ = hidden(Command::new("attrib").arg("+h").arg(&stage)).output();
    }
    let package = stage.join("package");
    let r = t2l::fetch(rel, &package, done, cancel, ctx).and_then(|()| put_in_place(&package, app, &rel.version));
    remove(&package);
    if r.is_err() {
        let _ = std::fs::remove_dir(&stage); // unless an old version is in it
    } else if cfg!(target_os = "macos") {
        let _ = Command::new(
            "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister",
        )
        .arg("-f")
        .arg(app)
        .output();
    }
    r
}

/// At start: delete the version an update moved aside. It may still be
/// closing, so this tries for a while.
fn clean_up() {
    let Ok(app) = target() else { return };
    let stage = stage(&app);
    // Only what is there now: an update started from this window uses the folder too.
    let Ok(left) = std::fs::read_dir(&stage) else { return };
    let mut left: Vec<PathBuf> = left.flatten().map(|e| e.path()).collect();
    std::thread::spawn(move || {
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(1500));
            left.retain(|p| !remove(p));
            if left.is_empty() {
                let _ = std::fs::remove_dir(&stage);
                return;
            }
        }
    });
}

/// After the window has closed: start the new version, if an update asked.
pub fn relaunch() {
    let Some((app, args)) = RELAUNCH.lock().unwrap().take() else { return };
    let r = if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg("-n").arg(&app);
        if !args.is_empty() {
            c.arg("--args").args(&args);
        }
        c.spawn()
    } else {
        Command::new(&app).args(&args).spawn()
    };
    if let Err(e) = r {
        eprintln!("Could not start {}: {e}", app.display());
    }
}

// ----------------------------------------------------------- the window

/// Has a day passed since the last check at start? Notes one as done now.
fn due() -> bool {
    let f = config_dir().join("update-checked.txt");
    let last = std::fs::metadata(&f).and_then(|m| m.modified()).ok();
    let due = last.is_none_or(|t| t.elapsed().unwrap_or_default() > CHECK_EVERY);
    if due {
        let _ = std::fs::write(&f, "");
    }
    due
}

impl App {
    /// At start, in a window of the released app.
    pub(super) fn update_at_start(&mut self, ctx: &egui::Context) {
        clean_up();
        let released = !matches!(std::env::current_exe(), Ok(p) if p.file_stem().is_some_and(|n| n == "ldps-app"));
        if released && self.settings.check_updates && due() {
            self.ask_for_update(ctx);
        }
    }

    /// Help > Check for updates.
    pub(super) fn check_for_update(&mut self, ctx: &egui::Context) {
        self.updates.open = true;
        if matches!(self.updates.step, Step::Idle | Step::UpToDate | Step::Failed(_)) {
            self.ask_for_update(ctx);
        }
    }

    fn ask_for_update(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(t2l::latest_of(REPO, NAME));
            ctx.request_repaint();
        });
        self.updates.step = Step::Checking(rx);
    }

    fn start_update(&mut self, release: Release, ctx: &egui::Context) {
        let app = match supported().and_then(|()| target()) {
            Ok(a) => a,
            Err(e) => {
                self.updates.step = Step::Failed(e);
                return;
            }
        };
        let (tx, rx) = channel();
        let (done, cancel) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        let (r, d, c, ctx) = (release.clone(), done.clone(), cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(install(&r, &app, &d, &c, &ctx).map(|()| app));
            ctx.request_repaint();
        });
        self.updates.step = Step::Working { release, done, cancel, rx };
    }

    /// The new version starts when this window has closed: with the files
    /// open now, and as this one was started.
    fn note_relaunch(&self) {
        let Step::Ready(_, app) = &self.updates.step else { return };
        let mut args: Vec<OsString> = std::env::args_os().skip(1).filter(|a| a.to_string_lossy().starts_with("--")).collect();
        let n = self.tabs.list.len();
        args.extend((0..n).filter_map(|i| self.tab_path(i)).filter(|p| ldps_core::files::is_file(p)).map(|p| p.as_os_str().to_owned()));
        *RELAUNCH.lock().unwrap() = Some((app.clone(), args));
    }

    /// The window is about to close for good.
    pub(super) fn update_on_close(&mut self) {
        if self.updates.restart {
            self.note_relaunch();
        }
    }

    pub(super) fn update_dialog(&mut self, ctx: &egui::Context) {
        // Cancel in "Save changes?" also calls the restart off.
        if self.updates.restart && self.confirm.is_none() && !self.allow_close {
            self.updates.restart = false;
        }
        let next = match &self.updates.step {
            Step::Checking(rx) => match rx.try_recv() {
                Ok(Ok(r)) if t2l::newer(&r.version, VERSION) => {
                    if self.settings.skip_update != r.version {
                        self.updates.open = true;
                    }
                    Some(Step::Found(r))
                }
                Ok(Ok(_)) => Some(Step::UpToDate),
                Ok(Err(e)) => Some(Step::Failed(e)),
                Err(TryRecvError::Disconnected) => Some(Step::Failed("The check stopped".into())),
                Err(TryRecvError::Empty) => None,
            },
            Step::Working { rx, release, cancel, .. } => match rx.try_recv() {
                Ok(Ok(app)) => Some(Step::Ready(release.clone(), app)),
                Ok(Err(_)) if cancel.load(Ordering::Relaxed) => Some(Step::Found(release.clone())),
                Ok(Err(e)) => Some(Step::Failed(e)),
                Err(TryRecvError::Disconnected) => Some(Step::Failed("The update stopped".into())),
                Err(TryRecvError::Empty) => None,
            },
            _ => None,
        };
        if let Some(s) = next {
            self.updates.step = s;
        }
        // One question at a time.
        if !self.updates.open || self.confirm.is_some() {
            return;
        }

        enum Do {
            Close,
            Skip(String),
            Start(Release),
            Restart,
        }
        let mut act = None;
        // One id for each step: a dialog keeps the height it had, and these differ.
        let id = egui::Id::unique(("update", std::mem::discriminant(&self.updates.step)));
        egui::Modal::new(id).frame(dialog_frame(ctx)).show(ctx, |ui| {
            ui.set_width(480.0);
            let buttons = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui)| {
                ui.add_space(18.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    add(ui);
                });
            };
            let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
            match &self.updates.step {
                Step::Idle | Step::Checking(_) => {
                    ui.heading("Checking for updates...");
                    ui.add_space(10.0);
                    ui.spinner();
                    buttons(ui, &mut |ui| {
                        if dialog_button(ui, "Close", false).clicked() || escape {
                            act = Some(Do::Close);
                        }
                    });
                }
                Step::UpToDate => {
                    ui.heading("You have the latest version");
                    ui.add_space(10.0);
                    ui.label(format!("{NAME} {VERSION}"));
                    buttons(ui, &mut |ui| {
                        if dialog_button(ui, "Close", true).clicked() || escape {
                            act = Some(Do::Close);
                        }
                    });
                }
                Step::Found(r) => {
                    ui.heading(format!("{NAME} {} is out", r.version));
                    ui.label(format!("You have {VERSION}."));
                    ui.add_space(10.0);
                    egui::ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| notes(ui, &r.notes));
                    ui.add_space(8.0);
                    let can = supported().and_then(|()| target());
                    if let Err(why) = &can {
                        ui.colored_label(ui.visuals().warn_fg_color, why);
                    }
                    ui.hyperlink_to("Release page", PAGE);
                    buttons(ui, &mut |ui| {
                        if can.is_ok() && dialog_button(ui, "Update now", true).clicked() {
                            act = Some(Do::Start(r.clone()));
                        }
                        if dialog_button(ui, "Later", false).clicked() || escape {
                            act = Some(Do::Close);
                        }
                        if dialog_button(ui, "Skip this version", false).clicked() {
                            act = Some(Do::Skip(r.version.clone()));
                        }
                    });
                }
                Step::Working { release, done, cancel, .. } => {
                    let got = done.load(Ordering::Relaxed);
                    ui.heading(format!("Updating to {}", release.version));
                    ui.add_space(10.0);
                    let mb = |b: u64| b as f64 / 1e6;
                    let whole = got >= release.size;
                    let text = if whole { "Putting it in place...".into() } else { format!("{:.1} of {:.1} MB", mb(got), mb(release.size)) };
                    ui.add(egui::ProgressBar::new(got as f32 / release.size.max(1) as f32).text(text));
                    ui.add_space(6.0);
                    ui.label("You can go on working.");
                    buttons(ui, &mut |ui| {
                        if dialog_button(ui, "Hide", true).clicked() || escape {
                            act = Some(Do::Close);
                        }
                        if !whole && dialog_button(ui, "Cancel", false).clicked() {
                            cancel.store(true, Ordering::Relaxed);
                        }
                    });
                }
                Step::Ready(r, _) => {
                    ui.heading(format!("{NAME} {} is ready", r.version));
                    ui.add_space(10.0);
                    ui.label("Restart to use it. Your open files open again, and you are asked about unsaved changes first.");
                    buttons(ui, &mut |ui| {
                        if dialog_button(ui, "Restart now", true).clicked() {
                            act = Some(Do::Restart);
                        }
                        if dialog_button(ui, "Later", false).clicked() || escape {
                            act = Some(Do::Close);
                        }
                    });
                }
                Step::Failed(why) => {
                    ui.heading("Not updated");
                    ui.add_space(10.0);
                    ui.label(why);
                    ui.add_space(6.0);
                    ui.hyperlink_to("Download it from the release page", PAGE);
                    buttons(ui, &mut |ui| {
                        if dialog_button(ui, "Close", true).clicked() || escape {
                            act = Some(Do::Close);
                        }
                    });
                }
            }
        });
        match act {
            Some(Do::Close) => self.updates.open = false,
            Some(Do::Skip(v)) => {
                self.settings.skip_update = v;
                let _ = self.settings.save();
                self.updates.open = false;
            }
            Some(Do::Start(r)) => self.start_update(r, ctx),
            Some(Do::Restart) => {
                self.updates.restart = true;
                self.guard(AfterSave::Quit);
            }
            None => {}
        }
    }

    /// In the menu bar: an update that waits for a click.
    pub(super) fn update_button(&mut self, ui: &mut egui::Ui) {
        let text = match &self.updates.step {
            Step::Found(r) if self.settings.skip_update != r.version => format!("Update to {}", r.version),
            Step::Working { .. } => "Updating...".into(),
            Step::Ready(..) => "Restart to update".into(),
            _ => return,
        };
        if ui.button(egui::RichText::new(text).color(ui.visuals().hyperlink_color)).clicked() {
            self.updates.open = true;
        }
    }
}

/// A release's notes: headings, list items and **bold**, the rest as it is.
fn notes(ui: &mut egui::Ui, text: &str) {
    for line in text.lines().map(str::trim_end) {
        if line.is_empty() {
            ui.add_space(4.0);
            continue;
        }
        if let Some(h) = line.strip_prefix('#') {
            ui.strong(h.trim_start_matches('#').trim());
            continue;
        }
        let item = line.trim_start().strip_prefix("- ").or_else(|| line.trim_start().strip_prefix("* "));
        ui.horizontal_top(|ui| {
            if item.is_some() {
                ui.label("•");
            }
            ui.add(egui::Label::new(styled(ui, item.unwrap_or(line))).wrap());
        });
    }
}

fn styled(ui: &egui::Ui, text: &str) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let font = egui::TextStyle::Body.resolve(ui.style());
    for (i, part) in text.split("**").enumerate() {
        let color = if i % 2 == 1 { ui.visuals().strong_text_color() } else { ui.visuals().text_color() };
        job.append(&part.replace('`', ""), 0.0, egui::TextFormat::simple(font.clone(), color));
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ldps-update-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.canonicalize().unwrap()
    }

    fn read(p: &Path) -> String {
        std::fs::read_to_string(p).unwrap_or_default()
    }

    #[test]
    fn what_an_update_replaces() {
        let d = temp("target");
        let exe = d.join("My App.app/Contents/MacOS/ldraw-part-studio");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        assert_eq!(target_of(&exe, true).unwrap(), d.join("My App.app"));
        assert_eq!(target_of(&d.join(PROGRAM), false).unwrap(), d.join(PROGRAM));
        assert!(target_of(&d.join("ldraw-part-studio"), true).unwrap_err().contains("not an app bundle"));
        assert!(target_of(Path::new("/x/target/release/ldps-app"), false).unwrap_err().contains("source"));
        let away = "/private/var/folders/x/AppTranslocation/1/d/LDraw Part Studio.app/Contents/MacOS/ldraw-part-studio";
        assert!(target_of(Path::new(away), true).unwrap_err().contains("Applications"));
        assert!(target_of(Path::new("/Volumes/LDraw Part Studio/LDraw Part Studio.app/Contents/MacOS/x"), true).is_err());
        assert!(target_of(&d.join("gone").join(PROGRAM), false).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_swap_is_whole_or_not_at_all() {
        let d = temp("swap");
        let p = |n: &str| d.join(n);
        for n in ["a", "b"] {
            std::fs::write(p(n), "old").unwrap();
            std::fs::write(p(&format!("new-{n}")), "new").unwrap();
        }
        let s = p(STAGE);
        // The second new file is missing: the first goes back.
        assert!(swap(&[(p("new-a"), p("a")), (p("none"), p("b"))], &s).is_err());
        assert_eq!((read(&p("a")), read(&p("b"))), ("old".into(), "old".into()));
        std::fs::write(p("new-a"), "new").unwrap();
        swap(&[(p("new-a"), p("a")), (p("new-b"), p("b"))], &s).unwrap();
        assert_eq!((read(&p("a")), read(&p("b"))), ("new".into(), "new".into()));
        assert!(remove(&s));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A package as the Linux release has it, with shell scripts as programs.
    #[cfg(unix)]
    #[test]
    fn a_package_goes_in_place_and_a_bad_one_changes_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let d = temp("package");
        let app = d.join("app").join("studio"); // renamed by the user
        std::fs::create_dir_all(app.parent().unwrap()).unwrap();
        let ldps = app.with_file_name(CHECKER);
        let make = |version: &str| {
            let dir = d.join("make").join(format!("ldraw-part-studio-{version}-linux-x86_64"));
            std::fs::create_dir_all(&dir).unwrap();
            for (n, t) in [(PROGRAM, "new app".to_string()), (CHECKER, format!("#!/bin/sh\necho ldps {version}\n")), ("README.md", "new".into())] {
                std::fs::write(dir.join(n), t).unwrap();
                std::fs::set_permissions(dir.join(n), std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            let tar = d.join(format!("{version}.tar.gz"));
            t2l::run(Command::new("tar").arg("-C").arg(d.join("make")).arg("-czf").arg(&tar).arg(dir.file_name().unwrap())).unwrap();
            tar
        };
        for f in [&app, &ldps] {
            std::fs::write(f, "old").unwrap();
        }
        let good = make("9.9.9");
        // Not the version it should be, and not a package at all.
        assert!(put_in_place(&good, &app, "9.9.8").is_err());
        assert!(put_in_place(&ldps, &app, "9.9.9").is_err());
        assert_eq!((read(&app), read(&ldps)), ("old".into(), "old".into()));
        put_in_place(&good, &app, "9.9.9").unwrap();
        assert_eq!(read(&app), "new app");
        assert!(read(&ldps).contains("9.9.9"));
        assert!(!app.with_file_name("README.md").exists(), "only what was beside the app is replaced");
        assert!(!stage(&app).join("new").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
