// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `intertext --mcp`: MCP server over stdio for LLM tools (no window).
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--mcp") {
        intertext_lib::run_mcp(args);
        return;
    }
    // `intertext --project <folder>` (or just a folder): open that Godot project instead of the last one.
    // The Godot addon starts the app this way.
    if let Some(path) = startup_project(&args) {
        intertext_lib::set_startup_project(path);
    }
    // `--embedded`: start hidden; the Godot addon then shows the window inside its Intertext tab.
    if args.iter().any(|a| a == "--embedded") {
        intertext_lib::set_start_embedded();
    }
    // Debug builds: `intertext --bridge` serves the backend to a browser without opening a window.
    #[cfg(debug_assertions)]
    if std::env::args().any(|a| a == "--bridge") {
        println!("Intertext bridge on http://127.0.0.1:1421");
        intertext_lib::serve_bridge_headless();
    }
    intertext_lib::run()
}

fn startup_project(args: &[String]) -> Option<String> {
    let given = match args.iter().position(|a| a == "--project") {
        Some(i) => args.get(i + 1).cloned(),
        None => args.iter().skip(1).find(|a| !a.starts_with("--")).cloned(),
    }?;
    std::path::Path::new(&given).join("project.godot").exists().then_some(given)
}
