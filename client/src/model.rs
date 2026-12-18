//! A spinning hologram model of the selected object, shown at the top of the
//! info panel. The models are simple and procedural, one per kind of object
//! (station, satellite, rocket body, debris): real 3D models for 17k objects
//! don't exist, and a recognisable silhouette is what the panel needs.
//!
//! The model lives on its own render layer, seen only by a small camera whose
//! viewport is the box the info panel leaves for it.

use bevy::{camera::{ClearColorConfig, Viewport, visibility::RenderLayers}, prelude::*};

use crate::{
    holo::HoloMaterial,
    orbit::Category,
    satellites::{Catalogue, SatcatIndex},
    selection::Selection,
    sidebar::PanelRects,
};

const MODEL_LAYER: usize = 1;
const SPIN_SPEED: f32 = 0.6;

pub struct ModelPlugin;

impl Plugin for ModelPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup)
            .add_systems(PostUpdate, (rebuild_model, spin, fit_viewport));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelKind {
    /// Well-known objects with a model of their own.
    Iss,
    Tiangong,
    Hubble,
    Starlink,
    Station,
    Satellite,
    RocketBody,
    Debris,
}

impl ModelKind {
    /// Picks the model from the orbit category and the SATCAT object type
    /// (`PAY`, `R/B`, `DEB`, `UNK`). Unknown objects get the satellite model.
    /// Famous objects (by NORAD ID) get their own, more detailed model.
    pub fn for_satellite(norad_id: u64, category: Category, object_type: Option<&str>) -> Self {
        match norad_id {
            25544 => Self::Iss,
            48274 => Self::Tiangong,
            20580 => Self::Hubble,
            _ if category == Category::Starlink => Self::Starlink,
            _ => Self::for_object(category, object_type),
        }
    }

    pub fn for_object(category: Category, object_type: Option<&str>) -> Self {
        match category {
            Category::Station => return Self::Station,
            Category::Debris => return Self::Debris,
            _ => {}
        }
        match object_type {
            Some("R/B") => Self::RocketBody,
            Some("DEB") => Self::Debris,
            _ => Self::Satellite,
        }
    }
}

#[derive(Component)]
struct ModelCamera;

#[derive(Component)]
struct ModelRoot {
    showing: Option<usize>,
}

fn setup(mut commands: Commands) {
    let layer = RenderLayers::layer(MODEL_LAYER);
    commands.spawn((
        Camera3d::default(),
        Camera {
            order: 2,
            is_active: false,
            clear_color: ClearColorConfig::Custom(Color::srgb(0.0, 0.03, 0.045)),
            ..default()
        },
        Transform::from_xyz(0.0, 0.8, 3.1).looking_at(Vec3::ZERO, Vec3::Y),
        layer.clone(),
        ModelCamera,
    ));
    commands.spawn((ModelRoot { showing: None }, Transform::default(), Visibility::default(), layer));
}

fn rebuild_model(
    mut commands: Commands,
    selection: Res<Selection>,
    catalogue: Res<Catalogue>,
    satcat: Res<SatcatIndex>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<HoloMaterial>>,
    mut root: Single<(Entity, &mut ModelRoot, &mut Transform)>,
) {
    let (entity, ref mut state, ref mut transform) = *root;
    if state.showing == selection.selected {
        return;
    }
    state.showing = selection.selected;
    commands.entity(entity).despawn_related::<Children>();
    let Some(sat) = selection.selected.and_then(|i| catalogue.0.get(i)) else { return };
    let object_type = satcat.0.get(sat.norad_id).and_then(|r| r.object_type.as_deref());
    transform.rotation = Quat::IDENTITY;

    let material = materials.add(HoloMaterial::cyan(1.4, 2.0, 18.0, 0.18));
    let layer = RenderLayers::layer(MODEL_LAYER);
    let kind = ModelKind::for_satellite(sat.norad_id, sat.category, object_type);
    let fit = fit_scale(kind);
    let parts = parts(kind).into_iter().map(|(mesh, part)| {
        (mesh, Transform { translation: part.translation * fit, scale: part.scale * fit, ..part })
    });
    commands.entity(entity).with_children(|parent| {
        for (mesh, part) in parts {
            parent.spawn((Mesh3d(meshes.add(mesh)), MeshMaterial3d(material.clone()), part, layer.clone()));
        }
    });
}

/// Shrinks the taller models so they fit the panel's box.
fn fit_scale(kind: ModelKind) -> f32 {
    match kind {
        ModelKind::Hubble => 0.68,
        _ => 1.0,
    }
}

/// The meshes of each model, each with its place in the model. Models fit
/// in roughly a 2.4-unit cube around the origin.
fn parts(kind: ModelKind) -> Vec<(Mesh, Transform)> {
    let at = Transform::from_xyz;
    let turned = |x, y, z, rotation| Transform::from_xyz(x, y, z).with_rotation(rotation);
    let x90 = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    let z90 = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    match kind {
        // Truss across the top, the pressurised modules along the middle,
        // four pairs of solar wings at the truss ends and radiators below.
        ModelKind::Iss => {
            let mut parts: Vec<(Mesh, Transform)> = vec![(Cuboid::new(2.6, 0.07, 0.07).into(), at(0.0, 0.0, 0.0))];
            for (z, len) in [(-0.55, 0.45), (-0.15, 0.35), (0.2, 0.35), (0.55, 0.35)] {
                parts.push((Cylinder::new(0.085, len).into(), turned(0.0, -0.12, z, x90)));
            }
            parts.push((Cylinder::new(0.08, 0.5).into(), turned(0.0, -0.12, 0.2, z90))); // Node 2 cross modules
            for x in [-1.25, -0.95, 0.95, 1.25] {
                for z in [-0.6, 0.6] {
                    parts.push((Cuboid::new(0.2, 0.01, 0.95).into(), at(x, 0.0, z)));
                }
            }
            for x in [-0.45, 0.45] {
                parts.push((Cuboid::new(0.25, 0.01, 0.35).into(), turned(x, -0.05, 0.25, Quat::from_rotation_x(0.6))));
            }
            parts
        }
        // T-shape: Tianhe core with Wentian and Mengtian at the sides, each
        // with a long solar wing.
        ModelKind::Tiangong => vec![
            (Cylinder::new(0.11, 0.9).into(), turned(0.0, 0.0, 0.0, x90)),
            (Sphere::new(0.14).into(), at(0.0, 0.0, -0.5)),
            (Cylinder::new(0.1, 0.9).into(), turned(-0.6, 0.0, -0.5, z90)),
            (Cylinder::new(0.1, 0.9).into(), turned(0.6, 0.0, -0.5, z90)),
            (Cuboid::new(0.28, 0.01, 1.6).into(), at(-0.85, 0.15, -0.5)),
            (Cuboid::new(0.28, 0.01, 1.6).into(), at(0.85, 0.15, -0.5)),
            (Cuboid::new(0.7, 0.01, 0.16).into(), at(0.0, 0.0, 0.25)),
        ],
        // Stepped tube with the aperture door open and two solar panels.
        ModelKind::Hubble => vec![
            (Cylinder::new(0.3, 1.3).into(), at(0.0, 0.15, 0.0)),
            (Cylinder::new(0.36, 0.6).into(), at(0.0, -0.8, 0.0)),
            (Cuboid::new(0.6, 0.02, 0.6).into(), turned(0.0, 0.95, -0.3, Quat::from_rotation_x(-1.2))),
            (Cuboid::new(0.25, 1.4, 0.01).into(), at(-0.6, 0.0, 0.0)),
            (Cuboid::new(0.25, 1.4, 0.01).into(), at(0.6, 0.0, 0.0)),
            (Cylinder::new(0.02, 0.3).into(), turned(-0.42, 0.0, 0.0, z90)),
            (Cylinder::new(0.02, 0.3).into(), turned(0.42, 0.0, 0.0, z90)),
        ],
        // Flat-pack bus with one long solar array, angled.
        ModelKind::Starlink => vec![
            (Cuboid::new(1.0, 0.08, 0.6).into(), at(-0.75, 0.0, 0.0)),
            (Cuboid::new(1.5, 0.01, 0.5).into(), turned(0.55, 0.12, 0.0, Quat::from_rotation_x(0.35))),
            (Cylinder::new(0.02, 0.1).into(), turned(-0.22, 0.06, 0.0, z90)),
        ],
        ModelKind::Station => {
            let mut parts = vec![(Cuboid::new(2.6, 0.08, 0.08).into(), at(0.0, 0.0, 0.0))];
            for z in [-0.35, 0.0, 0.35] {
                parts.push((Cylinder::new(0.12, 0.35).into(), turned(0.0, 0.0, z, Quat::from_rotation_x(1.5708))));
            }
            for x in [-1.1, -0.75, 0.75, 1.1] {
                for z in [-0.55, 0.55] {
                    parts.push((Cuboid::new(0.28, 0.02, 0.75).into(), at(x, 0.0, z)));
                }
            }
            parts.push((Cuboid::new(0.5, 0.02, 0.25).into(), at(0.0, 0.25, 0.0)));
            parts
        }
        ModelKind::Satellite => vec![
            (Cuboid::new(0.6, 0.6, 0.8).into(), at(0.0, 0.0, 0.0)),
            (Cuboid::new(0.9, 0.02, 0.5).into(), at(-0.85, 0.0, 0.0)),
            (Cuboid::new(0.9, 0.02, 0.5).into(), at(0.85, 0.0, 0.0)),
            (Cylinder::new(0.03, 0.3).into(), at(0.0, 0.45, 0.0)),
            (Cone::new(0.3, 0.2).into(), turned(0.0, 0.65, 0.0, Quat::from_rotation_x(3.1416))),
        ],
        ModelKind::RocketBody => vec![
            (Cylinder::new(0.32, 1.8).into(), at(0.0, 0.0, 0.0)),
            (Cone::new(0.22, 0.4).into(), at(0.0, -1.05, 0.0)),
            (Cylinder::new(0.34, 0.06).into(), at(0.0, 0.6, 0.0)),
            (Cylinder::new(0.34, 0.06).into(), at(0.0, -0.4, 0.0)),
        ],
        ModelKind::Debris => vec![
            (Cuboid::new(0.7, 0.15, 0.5).into(), turned(0.0, 0.0, 0.0, Quat::from_euler(EulerRot::XYZ, 0.4, 0.2, 0.7))),
            (Cuboid::new(0.3, 0.5, 0.1).into(), turned(0.35, 0.3, 0.1, Quat::from_euler(EulerRot::XYZ, 1.1, 0.5, 0.2))),
            (Cylinder::new(0.08, 0.6).into(), turned(-0.4, -0.2, 0.2, Quat::from_euler(EulerRot::XYZ, 0.3, 0.9, 1.2))),
            (Cuboid::new(0.2, 0.2, 0.2).into(), turned(-0.1, -0.45, -0.3, Quat::from_euler(EulerRot::XYZ, 0.7, 0.1, 0.4))),
        ],
    }
}

fn spin(time: Res<Time>, mut root: Single<&mut Transform, With<ModelRoot>>) {
    root.rotate_y(SPIN_SPEED * time.delta_secs());
}

/// Shows the model camera only while the info panel reserves a box for it.
fn fit_viewport(
    window: Single<&Window, With<bevy::window::PrimaryWindow>>,
    rects: Res<PanelRects>,
    mut camera: Single<&mut Camera, With<ModelCamera>>,
) {
    let Some(rect) = rects.model else {
        camera.is_active = false;
        return;
    };
    let scale = window.scale_factor();
    let limit = UVec2::new(window.physical_width(), window.physical_height());
    let min = (Vec2::new(rect.min.x, rect.min.y) * scale).round().as_uvec2().min(limit);
    let size = (Vec2::new(rect.width(), rect.height()) * scale).round().as_uvec2().min(limit - min);
    if size.x < 8 || size.y < 8 {
        camera.is_active = false;
        return;
    }
    camera.is_active = true;
    camera.viewport = Some(Viewport { physical_position: min, physical_size: size, ..default() });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stations_win_over_the_object_type() {
        assert_eq!(ModelKind::for_object(Category::Station, Some("PAY")), ModelKind::Station);
    }

    #[test]
    fn famous_objects_get_their_own_model() {
        assert_eq!(ModelKind::for_satellite(25544, Category::Station, Some("PAY")), ModelKind::Iss);
        assert_eq!(ModelKind::for_satellite(20580, Category::Other, Some("PAY")), ModelKind::Hubble);
        assert_eq!(ModelKind::for_satellite(44713, Category::Starlink, Some("PAY")), ModelKind::Starlink);
        assert_eq!(ModelKind::for_satellite(1, Category::Other, Some("R/B")), ModelKind::RocketBody);
    }

    #[test]
    fn object_type_picks_the_model() {
        assert_eq!(ModelKind::for_object(Category::Other, Some("R/B")), ModelKind::RocketBody);
        assert_eq!(ModelKind::for_object(Category::Other, Some("DEB")), ModelKind::Debris);
        assert_eq!(ModelKind::for_object(Category::Starlink, Some("PAY")), ModelKind::Satellite);
        assert_eq!(ModelKind::for_object(Category::Other, None), ModelKind::Satellite);
    }

    #[test]
    fn every_model_has_parts() {
        for kind in [ModelKind::Iss, ModelKind::Tiangong, ModelKind::Hubble, ModelKind::Starlink, ModelKind::Station, ModelKind::Satellite, ModelKind::RocketBody, ModelKind::Debris] {
            assert!(!parts(kind).is_empty());
        }
    }
}
