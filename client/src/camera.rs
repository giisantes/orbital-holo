//! Orbit camera: left-drag rotates around the globe, scroll zooms.

use bevy::{
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll},
    prelude::*,
};
use bevy_egui::input::egui_wants_any_pointer_input;

pub struct OrbitCameraPlugin;

impl Plugin for OrbitCameraPlugin {
    fn build(&self, app: &mut App) {
        // Dragging or scrolling over the sidebar shouldn't spin the globe.
        app.add_systems(Update, orbit_camera.run_if(not(egui_wants_any_pointer_input)));
    }
}

#[derive(Component)]
pub struct OrbitCamera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self { yaw: 0.0, pitch: 0.3, distance: 30.0 }
    }
}

const MIN_DISTANCE: f32 = 8.0;
const MAX_DISTANCE: f32 = 120.0;

fn orbit_camera(
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    mut q: Query<(&mut OrbitCamera, &mut Transform)>,
) {
    for (mut cam, mut transform) in &mut q {
        if buttons.pressed(MouseButton::Left) {
            cam.yaw -= motion.delta.x * 0.005;
            cam.pitch = (cam.pitch + motion.delta.y * 0.005).clamp(-1.5, 1.5);
        }
        // Zoom proportionally so it feels the same near and far.
        cam.distance = (cam.distance * (1.0 - scroll.delta.y * 0.1))
            .clamp(MIN_DISTANCE, MAX_DISTANCE);

        let rotation = Quat::from_euler(EulerRot::YXZ, cam.yaw, -cam.pitch, 0.0);
        transform.translation = rotation * Vec3::new(0.0, 0.0, cam.distance);
        transform.look_at(Vec3::ZERO, Vec3::Y);
    }
}
