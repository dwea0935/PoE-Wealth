mod app_info;
mod client_log;
mod config;
mod db;
mod goals;
mod icons;
mod login_window;
mod poe_api;
mod pricing;
mod rate_limit;
mod tracker;
mod ui;

use anyhow::Result;
use eframe::egui;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|a| a == "-V" || a == "--version") {
        println!("{}", app_info::format_version_banner());
        return Ok(());
    }
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{}", app_info::format_help_text());
        return Ok(());
    }

    // Subprocess mode: isolated ephemeral GTK4 + WebKitGTK sign-in window.
    // Runs before tokio/eframe so GTK4 owns the main thread cleanly on Wayland.
    if args.iter().any(|a| a == "--login-window") {
        return login_window::run_login_window();
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let _rt_guard = rt.enter();

    let handle = tracker::spawn_tracker()?;
    let win_geom = config::load_window_ini();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(app_info::APP_NAME)
        .with_app_id(app_info::APP_ID)
        .with_decorations(false)
        .with_resizable(true)
        .with_inner_size([win_geom.width, win_geom.height])
        .with_min_inner_size([860.0, 560.0])
        .with_maximized(win_geom.maximized);
    if let (Some(x), Some(y)) = (win_geom.x, win_geom.y) {
        viewport = viewport.with_position([x, y]);
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        app_info::APP_NAME,
        native_options,
        Box::new(move |cc| Ok(Box::new(ui::PoeWealthApp::new(cc, handle, win_geom)))),
    )
    .map_err(|e| anyhow::anyhow!("eframe exited with error: {e}"))?;

    Ok(())
}
