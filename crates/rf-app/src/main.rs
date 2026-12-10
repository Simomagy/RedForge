//! RedForge: a map editor for RedM.

// No console window on Windows, but in debug builds (for the logs).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod amv_props;
mod app;
mod blender;
mod browser;
mod commands;
mod export;
mod exporting;
mod game;
mod brush;
mod help;
mod hierarchy;
mod instance;
mod loading;
mod map;
mod navmesh_props;
mod objects;
mod pacing;
mod pausemap;
mod project_pane;
mod properties;
mod session;
mod settings;
mod theme;
mod tour;
mod ui;
mod update;
mod viewers;
#[cfg(target_os = "linux")]
mod wayland_drop;

use std::sync::Arc;

use eframe::egui_wgpu::{WgpuSetup, WgpuSetupCreateNew};
use eframe::wgpu;

/// The C# RedForge's icon, its largest size.
pub(crate) fn icon() -> eframe::egui::IconData {
    let ico = include_bytes!("../assets/redforge.ico");
    match image::load_from_memory_with_format(ico, image::ImageFormat::Ico) {
        Ok(img) => {
            let img = img.into_rgba8();
            eframe::egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
        }
        Err(_) => eframe::egui::IconData::default(),
    }
}

fn main() -> eframe::Result {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info,wgpu_core=warn,wgpu_hal=warn"))
        .init();

    // `redforge file.rfproj` (a project opened from the file manager): the
    // RedForge already running opens it, if there's one.
    let project = instance::project_argument();
    if project.as_deref().is_some_and(instance::hand_over) {
        return Ok(());
    }

    let mut options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("RedForge")
            // The desktop entry the window goes with: the Flatpak's is named
            // after its id. Screenshots for testing go as another app, so the
            // compositor doesn't remember their windows as RedForge's.
            .with_app_id(match std::env::var("REDFORGE_SCREENSHOT") {
                Ok(_) => "redforge-test".into(),
                Err(_) => std::env::var("FLATPAK_ID").unwrap_or_else(|_| "redforge".into()),
            })
            .with_icon(icon())
            .with_inner_size([1600.0, 950.0])
            // Also keeps a size saved before the window had one from being used.
            .with_min_inner_size([800.0, 500.0]),
        // The window's size is kept between runs, but not for screenshots.
        persist_window: std::env::var("REDFORGE_SCREENSHOT").is_err() || std::env::var("REDFORGE_SESSION").is_ok(),
        ..Default::default()
    };
    // RDR2's textures are block compressed: ask for BC support.
    let setup = WgpuSetupCreateNew {
        power_preference: wgpu::PowerPreference::HighPerformance,
        device_descriptor: Arc::new(|adapter| wgpu::DeviceDescriptor {
            label: Some("RedForge"),
            required_features: rf_render::wanted_features(adapter),
            // The pause map's families are texture arrays of up to 957 tiles.
            required_limits: wgpu::Limits {
                max_texture_array_layers: adapter.limits().max_texture_array_layers,
                ..wgpu::Limits::default().using_resolution(adapter.limits())
            },
            ..Default::default()
        }),
        ..WgpuSetupCreateNew::without_display_handle()
    };
    options.wgpu_options.wgpu_setup = WgpuSetup::CreateNew(setup);
    options.wgpu_options.surface = pacing::surface(pacing::wanted(&settings::Settings::load()));

    eframe::run_native("RedForge", options, Box::new(|cc| Ok(Box::new(app::RedForgeApp::new(cc, project)))))
}
