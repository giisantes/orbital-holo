//! Milestone 1: a glowing hologram-style globe with every active satellite
//! moving in real time. Drag to rotate, scroll to zoom.
//!
//! Usage: `cargo run --release [-- <backend URL | path/to/gp.json>]`

mod camera;
mod orbit;
mod satellites;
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

    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window { title: "Orbital Holo".into(), ..default() }),
            ..default()
        }))
        .add_plugins((camera::OrbitCameraPlugin, satellites::SatellitesPlugin::new(sats)))
        .add_systems(Startup, setup_globe)
        .run();
}

fn setup_globe(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.spawn((
        Camera3d::default(),
        Camera { clear_color: ClearColorConfig::Custom(Color::BLACK), ..default() },
        Tonemapping::TonyMcMapface,
        Bloom::NATURAL,
        camera::OrbitCamera::default(),
        Transform::default(),
    ));

    let radius = (orbit::EARTH_RADIUS_KM / orbit::KM_PER_UNIT) as f32;

    // Placeholder hologram: a dark translucent core plus a faint glowing shell.
    // Milestone 3 replaces this with a custom fresnel + scanline shader.
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(radius).mesh().uv(64, 32))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgba(0.0, 0.08, 0.12, 0.85),
            emissive: LinearRgba::rgb(0.0, 0.25, 0.35),
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            ..default()
        })),
    ));
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(radius * 1.01).mesh().uv(48, 24))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::NONE,
            emissive: LinearRgba::rgb(0.0, 1.2, 1.6),
            alpha_mode: AlphaMode::Add,
            unlit: true,
            ..default()
        })),
        // Rendered as a wireframe-ish lattice once the hologram shader lands;
        // for now the additive shell just gives the globe a cyan rim.
        Transform::default(),
    ));
}
