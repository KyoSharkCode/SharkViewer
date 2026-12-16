// Release builds on Windows run without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod icons;
mod render;
mod shell;
mod theme;
mod widgets;

use eframe::egui;
use eframe::egui_wgpu::{self, wgpu};
use sharkviewer::settings::Settings;

fn options(settings: &Settings, backends: Option<wgpu::Backends>) -> eframe::NativeOptions {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icons/sharkviewer.png")).expect("icono incrustado válido");
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("SharkViewer")
        .with_app_id("sharkviewer")
        .with_icon(icon)
        .with_inner_size([1280.0, 720.0])
        .with_min_inner_size([480.0, 270.0])
        .with_fullscreen(settings.fullscreen);
    if let Some(place) = settings.window {
        viewport = viewport.with_position([place.x, place.y]).with_inner_size([place.width, place.height]);
    }

    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    if let Some(backends) = backends {
        setup.instance_descriptor.backends = backends;
    }
    let wgpu_options = egui_wgpu::WgpuConfiguration {
        wgpu_setup: egui_wgpu::WgpuSetup::CreateNew(setup),
        // One picture in flight at most: each one is on screen as soon as possible.
        surface: egui_wgpu::SurfaceConfig::LOW_LATENCY,
        ..Default::default()
    };

    eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        wgpu_options,
        // Where the window goes is remembered by SharkViewer itself.
        persist_window: false,
        ..Default::default()
    }
}

fn main() -> eframe::Result {
    // A second copy brings the first to the front and ends.
    let Some(instance) = shell::single_instance() else { return Ok(()) };
    // Settings of version 0.1.0 move to the family's folder before being read.
    sharkviewer::settings::move_old_folder();
    let settings = Settings::load();

    // On Windows, Direct3D 12: it can show each picture as soon as it is ready
    // without tearing (the "mailbox" mode). If it is not there, whatever works.
    let preferred = if cfg!(windows) && std::env::var_os("WGPU_BACKEND").is_none() { Some(wgpu::Backends::DX12) } else { None };
    let instance = std::cell::Cell::new(Some(instance));
    let run = |backends| {
        let settings = settings.clone();
        let instance = instance.take();
        eframe::run_native(
            "SharkViewer",
            options(&settings, backends),
            Box::new(move |cc| Ok(Box::new(app::ViewerApp::new(cc, settings, instance)))),
        )
    };
    match run(preferred) {
        Err(error) if preferred.is_some() => {
            eprintln!("Direct3D 12 no disponible ({error}); se prueba otra API gráfica");
            run(None)
        }
        result => result,
    }
}
