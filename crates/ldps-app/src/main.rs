//! LDraw Part Studio: text editor and 3D view of one LDraw file, kept in sync.

mod actions;
mod app;
mod dock;
mod editor;
mod headless;
mod history;
mod live;
mod mcp;
mod numpad;
mod settings;
mod single;
mod viewport;

use eframe::egui;

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "render") {
        match app::render::run(&args[1..]) {
            Ok(out) => println!("{}", out.display()),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(2);
            }
        }
        return Ok(());
    }
    // An MCP server for AI agents over stdio, reaching the open window.
    if args.iter().any(|a| a == "--mcp") {
        if let Err(e) = mcp::run() {
            eprintln!("{e}");
            std::process::exit(2);
        }
        return Ok(());
    }
    // Agents let in for this run only, without changing the setting.
    let allow_agents = args.iter().any(|a| a == "--allow-agents");
    let files: Vec<std::path::PathBuf> =
        std::env::args_os().skip(1).filter(|a| !a.to_string_lossy().starts_with("--")).map(std::path::PathBuf::from).collect();
    // One running copy: a second start opens its files in the window already open.
    let own = single::own_window(&args);
    if !own && single::hand_over(&files) {
        return Ok(());
    }
    let instance = if own { None } else { single::Instance::start().ok() };
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("LDraw Part Studio")
            .with_inner_size([1400.0, 860.0])
            .with_min_inner_size([720.0, 440.0])
            .with_icon(logo_icon()),
        ..Default::default()
    };
    numpad::watch(&mut options);
    let r = eframe::run_native("LDraw Part Studio", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, files, allow_agents, instance)))));
    // An update that is in place starts now that this window is gone.
    app::update::relaunch();
    r
}

/// The logo (`assets/logo/icon-256.png`, made by `tools/icons`), for the title bar, the taskbar
/// and the About box. macOS takes the app bundle's icon instead.
pub const LOGO_PNG: &[u8] = include_bytes!("../assets/logo/icon-256.png");

/// The logo as the window icon, or none if it can't be read.
fn logo_icon() -> std::sync::Arc<egui::IconData> {
    std::sync::Arc::new(eframe::icon_data::from_png_bytes(LOGO_PNG).unwrap_or_default())
}
