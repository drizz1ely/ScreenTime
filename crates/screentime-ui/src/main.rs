#![windows_subsystem = "windows"]

mod controller;
mod dialog;
mod host;

slint::include_modules!();

use std::path::PathBuf;
use std::time::Duration;

fn main() {
    screentime_core::paths::init();
    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--export") {
        std::process::exit(screentime_core::export::run_cli(&args));
    }

    let snapshot_path = args
        .iter()
        .position(|a| a == "--snapshot")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from);
    let snapshot_view = args
        .iter()
        .position(|a| a == "--snapshot-view")
        .and_then(|i| args.get(i + 1))
        .cloned();

    let Some(_instance) = host::acquire_single_instance() else {
        host::activate_existing_instance();
        return;
    };
    let _helper = host::start_helper();

    // The lightweight software renderer keeps the UI well under the memory
    // budget and starts fast; femtovg can still be selected explicitly with
    // SLINT_BACKEND=winit-femtovg when a GPU backend is preferred.
    if std::env::var_os("SLINT_BACKEND").is_none() {
        let _ = slint::BackendSelector::new()
            .backend_name("winit".to_string())
            .renderer_name("software".to_string())
            .select();
    }

    let app = AppWindow::new().expect("failed to create window");
    controller::init(&app, snapshot_path, snapshot_view);
    app.window().on_close_requested(|| {
        let _ = slint::quit_event_loop();
        slint::CloseRequestResponse::HideWindow
    });
    if let Err(e) = app.show() {
        screentime_core::paths::log(&format!("window show failed: {e}"));
        return;
    }
    slint::Timer::single_shot(Duration::from_millis(20), controller::kickoff);
    if let Err(e) = app.run() {
        screentime_core::paths::log(&format!("ui run failed: {e}"));
    }
}
