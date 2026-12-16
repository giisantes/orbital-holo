//! The hologram Earth: translucent core, glowing coastlines and a lat/long
//! grid, all parented to one `EarthFrame` entity that turns with real
//! sidereal time. Rotating that one transform is far cheaper than converting
//! every satellite into Earth-fixed coordinates.

use bevy::{
    asset::RenderAssetUsages,
    mesh::PrimitiveTopology,
    prelude::*,
};
use chrono::Utc;

use crate::orbit::{self, EARTH_RADIUS_KM, KM_PER_UNIT};

/// Natural Earth 1:50m coastlines (public domain), preprocessed to
/// `[[lon, lat, lon, lat, ...], ...]`. Embedded so the binary (and later the
/// WebAssembly build) needs no asset files at runtime.
const COASTLINES_JSON: &str = include_str!("../assets/coastlines.json");

const GRID_STEP_DEG: i32 = 30;

pub struct EarthPlugin;

impl Plugin for EarthPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_earth)
            .add_systems(Update, rotate_earth);
    }
}

/// Parent of everything fixed to the Earth's surface.
#[derive(Component)]
pub struct EarthFrame;

fn earth_radius() -> f32 {
    (EARTH_RADIUS_KM / KM_PER_UNIT) as f32
}

fn spawn_earth(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let r = earth_radius();

    let core = materials.add(StandardMaterial {
        // Opaque so satellites behind the Earth are hidden (halves the clutter).
        base_color: Color::srgb(0.0, 0.03, 0.05),
        unlit: true,
        ..default()
    });
    let rim = materials.add(StandardMaterial {
        base_color: Color::NONE,
        emissive: LinearRgba::rgb(0.0, 0.06, 0.09),
        alpha_mode: AlphaMode::Add,
        unlit: true,
        ..default()
    });
    let coast = materials.add(StandardMaterial {
        emissive: LinearRgba::rgb(0.05, 0.9, 1.2),
        unlit: true,
        ..default()
    });
    let grid = materials.add(StandardMaterial {
        emissive: LinearRgba::rgb(0.0, 0.12, 0.16),
        unlit: true,
        ..default()
    });

    commands
        .spawn((EarthFrame, Transform::default(), Visibility::default()))
        .with_children(|earth| {
            earth.spawn((
                Mesh3d(meshes.add(Sphere::new(r).mesh().uv(64, 32))),
                MeshMaterial3d(core),
            ));
            // Faint additive shell slightly above the surface: a cheap atmosphere glow.
            earth.spawn((
                Mesh3d(meshes.add(Sphere::new(r * 1.015).mesh().uv(64, 32))),
                MeshMaterial3d(rim),
            ));
            // Lines sit a hair above the core so they never z-fight with it.
            earth.spawn((
                Mesh3d(meshes.add(line_mesh(&coastline_segments(r * 1.002)))),
                MeshMaterial3d(coast),
            ));
            earth.spawn((
                Mesh3d(meshes.add(line_mesh(&grid_segments(r * 1.001)))),
                MeshMaterial3d(grid),
            ));
        });
}

fn rotate_earth(mut q: Query<&mut Transform, With<EarthFrame>>) {
    let theta = orbit::gmst_radians(&Utc::now().naive_utc()) as f32;
    for mut t in &mut q {
        t.rotation = Quat::from_rotation_y(theta);
    }
}

/// Builds a line-list mesh. Normals point outward so StandardMaterial is happy.
fn line_mesh(segments: &[[f32; 3]]) -> Mesh {
    let normals: Vec<[f32; 3]> = segments
        .iter()
        .map(|p| Vec3::from(*p).normalize_or_zero().to_array())
        .collect();
    Mesh::new(PrimitiveTopology::LineList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, segments.to_vec())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
}

/// Each polyline becomes consecutive point pairs (LineList topology).
fn coastline_segments(radius: f32) -> Vec<[f32; 3]> {
    let lines: Vec<Vec<f64>> =
        serde_json::from_str(COASTLINES_JSON).expect("embedded coastline data is valid");
    let mut out = Vec::new();
    for line in &lines {
        let pts: Vec<[f32; 3]> = line
            .chunks_exact(2)
            .map(|p| orbit::lat_lon_to_render(p[1], p[0], radius))
            .collect();
        for pair in pts.windows(2) {
            out.extend_from_slice(pair);
        }
    }
    out
}

/// Parallels and meridians every `GRID_STEP_DEG`, sampled every 2 degrees.
fn grid_segments(radius: f32) -> Vec<[f32; 3]> {
    let mut out = Vec::new();
    let mut add_polyline = |pts: Vec<[f32; 3]>| {
        for pair in pts.windows(2) {
            out.extend_from_slice(pair);
        }
    };
    for lat in (-90 + GRID_STEP_DEG..90).step_by(GRID_STEP_DEG as usize) {
        add_polyline(
            (-180..=180).step_by(2)
                .map(|lon| orbit::lat_lon_to_render(lat as f64, lon as f64, radius))
                .collect(),
        );
    }
    for lon in (-180..180).step_by(GRID_STEP_DEG as usize) {
        add_polyline(
            (-90..=90).step_by(2)
                .map(|lat| orbit::lat_lon_to_render(lat as f64, lon as f64, radius))
                .collect(),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coastlines_parse_into_point_pairs() {
        let segs = coastline_segments(1.0);
        assert!(segs.len() > 10_000);
        assert_eq!(segs.len() % 2, 0, "LineList needs an even vertex count");
        // Every point lies on the sphere.
        assert!(segs.iter().all(|p| (Vec3::from(*p).length() - 1.0).abs() < 1e-4));
    }
}
