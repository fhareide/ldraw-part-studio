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
    let file = std::env::args_os().skip(1).find(|a| !a.to_string_lossy().starts_with("--")).map(std::path::PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("LDraw Part Studio").with_inner_size([1400.0, 860.0]),
        ..Default::default()
    };
    eframe::run_native("LDraw Part Studio", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, file, allow_agents)))))
}
