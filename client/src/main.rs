//! A glowing hologram-style globe with every active satellite
//! moving in real time. Drag to rotate, scroll to zoom, S toggles Starlink, C toggles OneWeb/Kuiper/Qianfan,
//! Tab shows or hides the sidebar.
//!
//! Usage: `cargo run --release [-- <backend URL | path/to/gp.json>]`

mod camera;
mod catalog;
mod earth;
mod info_panel;
mod layout;
mod links;
mod orbit;
mod picking;
mod satellites;
mod search;
mod selection;
mod sidebar;
mod source;

use bevy::{
    core_pipeline::tonemapping::Tonemapping,
    post_process::bloom::Bloom,
    prelude::*,
};

fn main() {
    let source = source::from_arg(std::env::args().nth(1));
    let sats = match source::load_satellites(source.as_ref()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Could not load satellites: {e}\nIs the backend running on 127.0.0.1:8787? (cd backend && go run .)\nCheck with: curl -s 127.0.0.1:8787/api/gp | head -c 200");
            std::process::exit(1);
        }
    };
    println!("Loaded {} satellites", sats.len());
    // The catalogue only adds detail, so carry on without it if it's unavailable
    // (e.g. the backend is still downloading it on first run).
    let satcat = match source.load_satcat() {
        Ok(records) => catalog::Satcat::from_records(records),
        Err(e) => {
            eprintln!("Catalogue unavailable, details will show as unknown: {e}");
            catalog::Satcat::default()
        }
    };
    println!("Loaded {} catalogue records", satcat.len());

    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window { title: "Orbital Holo".into(), ..default() }),
            ..default()
        }))
        .add_plugins((
            camera::OrbitCameraPlugin,
            earth::EarthPlugin,
            satellites::SatellitesPlugin::new(sats, satcat),
            sidebar::SidebarPlugin,
            selection::SelectionPlugin,
            info_panel::InfoPanelPlugin,
        ))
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
}
