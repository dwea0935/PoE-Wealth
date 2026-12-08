#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

mod app_info;
mod client_log;
mod config;
mod db;
mod goals;
mod icons;
#[cfg(target_os = "linux")]
mod linux_webview;
mod login_window;
mod oauth;
mod poe2_api;
mod poe2_pricing;
mod poe2_screenshot;
mod poe_api;
mod pricing;
mod rate_limit;
mod tracker;
mod trade_pricing;
mod ui;
mod viscera;

use anyhow::Result;
use eframe::egui;
use std::sync::Arc;

#[cfg(target_os = "windows")]
fn attach_parent_console_if_available() {
    unsafe {
        let _ = windows_sys::Win32::System::Console::AttachConsole(
            windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS,
        );
    }
}

#[cfg(target_os = "windows")]
fn show_windows_error_dialog(message: &str) {
    use std::ptr::null_mut;
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let title: Vec<u16> = "PoE Wealth — Startup Error\0".encode_utf16().collect();
    let body: Vec<u16> = format!("{message}\0").encode_utf16().collect();
    unsafe {
        let _ = MessageBoxW(null_mut(), body.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
    }
}

fn load_embedded_window_icon() -> Option<Arc<egui::IconData>> {
    const PNG_BYTES: &[u8] = include_bytes!("../assets/poe-wealth-64.png");
    let img = image::load_from_memory(PNG_BYTES).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(Arc::new(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    }))
}

#[cfg(target_os = "windows")]
fn build_windows_wgpu_options() -> eframe::egui_wgpu::WgpuConfiguration {
    use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
    use eframe::wgpu::{Backend, Backends, DeviceType};

    let mut setup = WgpuSetupCreateNew::default();
    setup.instance_descriptor.backends = Backends::DX12 | Backends::VULKAN;
    // Prefer hardware DX12/Vulkan GPU on real PCs, seamlessly falling back to Windows'
    // built-in DirectX 12 WARP (`Microsoft Basic Render Driver`) inside VMs or RDP sessions.
    setup.native_adapter_selector = Some(Arc::new(|adapters, surface| {
        let rank = |a: &eframe::wgpu::Adapter| -> u8 {
            let info = a.get_info();
            let dev_rank = match info.device_type {
                DeviceType::DiscreteGpu => 0,
                DeviceType::IntegratedGpu => 2,
                DeviceType::VirtualGpu => 4,
                DeviceType::Cpu => 6,
                DeviceType::Other => 8,
            };
            let backend_rank = match info.backend {
                Backend::Dx12 => 0,
                Backend::Vulkan => 1,
                _ => 2,
            };
            dev_rank + backend_rank
        };
        adapters
            .iter()
            .filter(|a| surface.is_none_or(|s| a.is_surface_supported(s)))
            .min_by_key(|a| rank(a))
            .cloned()
            .ok_or_else(|| {
                "No compatible DirectX 12 or Vulkan graphics adapter found.".to_string()
            })
    }));

    WgpuConfiguration {
        wgpu_setup: WgpuSetup::CreateNew(setup),
        ..Default::default()
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|a| a == "-V" || a == "--version") {
        #[cfg(target_os = "windows")]
        attach_parent_console_if_available();
        println!("{}", app_info::format_version_banner());
        return Ok(());
    }
    if args.iter().any(|a| a == "-h" || a == "--help") {
        #[cfg(target_os = "windows")]
        attach_parent_console_if_available();
        print!("{}", app_info::format_help_text());
        return Ok(());
    }

    // Subprocess mode: isolated ephemeral Path of Exile sign-in window
    // (GTK4 + WebKitGTK on Linux; native WebView2 on Windows MSVC).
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
        .with_min_inner_size([config::MIN_WINDOW_WIDTH, config::MIN_WINDOW_HEIGHT])
        .with_maximized(win_geom.maximized);
    if let Some(icon) = load_embedded_window_icon() {
        viewport = viewport.with_icon(icon);
    }
    if let (Some(x), Some(y)) = (win_geom.x, win_geom.y) {
        viewport = viewport.with_position([x, y]);
    }

    #[cfg(target_os = "windows")]
    let native_options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: build_windows_wgpu_options(),
        ..Default::default()
    };

    #[cfg(not(target_os = "windows"))]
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

fn main() -> Result<()> {
    match run() {
        Ok(()) => Ok(()),
        Err(err) => {
            #[cfg(target_os = "windows")]
            {
                if !std::env::args().any(|a| a == "--login-window") {
                    show_windows_error_dialog(&format!("{err:#}"));
                }
            }
            Err(err)
        }
    }
}
