//! A glowing hologram-style globe with every active satellite
//! moving in real time. Drag to rotate, scroll to zoom, S toggles Starlink, C toggles OneWeb/Kuiper/Qianfan,
//! Tab shows or hides the sidebar.
//!
//! Usage: `cargo run --release [-- <backend URL | path/to/gp.json>]`

mod above_me;
mod advanced;
mod camera;
mod catalog;
mod conjunctions;
mod earth;
mod export;
mod export_ui;
mod extras;
mod holo;
mod info_panel;
mod layout;
mod links;
mod lookup;
mod model;
mod orbit;
mod passes;
mod picking;
mod satellites;
mod search;
mod selection;
mod sidebar;
mod skychart;
mod source;
mod touch;

use bevy::{
    core_pipeline::tonemapping::Tonemapping,
    post_process::bloom::Bloom,
    prelude::*,
};

fn main() {
    // Desktop: backend URL or file from the command line. Web: files published
    // next to the page. Either way the data loads in the background.
    #[cfg(not(target_arch = "wasm32"))]
    let source = source::DataSource::from_arg(std::env::args().nth(1));
    #[cfg(target_arch = "wasm32")]
    let source = source::DataSource::web();

    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Orbital Holo".into(),
                // Web: draw into the page's <canvas id="bevy">, sized to its container,
                // and keep keys like Tab and Space from scrolling the page.
                canvas: Some("#bevy".into()),
                fit_canvas_to_parent: true,
                prevent_default_event_handling: true,
                ..default()
            }),
            ..default()
        }))
        .add_plugins((
            holo::HoloPlugin,
            model::ModelPlugin,
            lookup::LookupPlugin,
            extras::ExtrasPlugin,
            advanced::AdvancedPlugin,
            skychart::SkyChartPlugin,
            camera::OrbitCameraPlugin,
            earth::EarthPlugin,
            satellites::SatellitesPlugin::new(source),
            sidebar::SidebarPlugin,
            selection::SelectionPlugin,
            info_panel::InfoPanelPlugin,
            above_me::AboveMePlugin,
            conjunctions::ConjunctionsPlugin,
        ))
        .init_resource::<export_ui::ExportStatus>()
        .add_systems(Startup, setup_camera)
        .run();
}

fn setup_camera(mut commands: Commands) {
    commands.spawn((
        Camera3d::default(),
        Camera { clear_color: ClearColorConfig::Custom(Color::BLACK), ..default() },
        Tonemapping::TonyMcMapface,
        // Gentler than NATURAL so thin coastlines stay crisp.
        Bloom { intensity: 0.12, ..Bloom::NATURAL },
        camera::OrbitCamera::default(),
        Transform::default(),
    ));
    // The panels get their own camera covering the whole window, drawn on top.
    // The globe camera's viewport is shrunk to the space the panels leave, and
    // egui drawn through that camera would be clipped to it.
    // It renders into its own transparent image, which is alpha-blended over
    // the globe; otherwise it would replace the globe's (HDR) output.
    commands.spawn((
        Camera2d,
        Camera {
            order: 1,
            clear_color: ClearColorConfig::Custom(Color::NONE),
            output_mode: bevy::camera::CameraOutputMode::Write {
                blend_state: Some(bevy::render::render_resource::BlendState::ALPHA_BLENDING),
                clear_color: ClearColorConfig::None,
            },
            ..default()
        },
        bevy_egui::PrimaryEguiContext,
    ));
}
