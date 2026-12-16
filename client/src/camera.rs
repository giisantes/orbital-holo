//! Orbit camera: left-drag rotates around the globe, scroll zooms.
//! Until the user first clicks, the camera drifts slowly around the globe.

use bevy::{
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll},
    prelude::*,
};
use bevy_egui::input::egui_wants_any_pointer_input;

pub struct OrbitCameraPlugin;

impl Plugin for OrbitCameraPlugin {
    fn build(&self, app: &mut App) {
        // Dragging or scrolling over the sidebar shouldn't spin the globe.
        app.insert_resource(AutoRotate(true)).add_systems(
            Update,
            (
                stop_auto_rotate_on_click.run_if(not(egui_wants_any_pointer_input)),
                orbit_input.run_if(not(egui_wants_any_pointer_input)),
                auto_rotate,
                apply_camera_transform,
            )
                .chain(),
        );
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

/// Whether the camera drifts on its own. Turned off by the first click on the
/// globe; the sidebar can turn it back on.
#[derive(Resource)]
pub struct AutoRotate(pub bool);

/// Radians per second: one lap of the globe in about two minutes.
const AUTO_ROTATE_SPEED: f32 = 0.05;

const MIN_DISTANCE: f32 = 8.0;
const MAX_DISTANCE: f32 = 120.0;

fn stop_auto_rotate_on_click(buttons: Res<ButtonInput<MouseButton>>, mut auto: ResMut<AutoRotate>) {
    if buttons.just_pressed(MouseButton::Left) {
        auto.0 = false;
    }
}

fn auto_rotate(time: Res<Time>, auto: Res<AutoRotate>, mut q: Query<&mut OrbitCamera>) {
    if !auto.0 {
        return;
    }
    for mut cam in &mut q {
        cam.yaw += AUTO_ROTATE_SPEED * time.delta_secs();
    }
}

/// Holding the button without moving leaves the view still: only mouse
/// motion changes the angles.
fn orbit_input(
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    mut q: Query<&mut OrbitCamera>,
) {
    for mut cam in &mut q {
        if buttons.pressed(MouseButton::Left) {
            cam.yaw -= motion.delta.x * 0.005;
            cam.pitch = (cam.pitch + motion.delta.y * 0.005).clamp(-1.5, 1.5);
        }
        // Zoom proportionally so it feels the same near and far.
        cam.distance = (cam.distance * (1.0 - scroll.delta.y * 0.1))
            .clamp(MIN_DISTANCE, MAX_DISTANCE);
    }
}

/// Places the camera from its angles. Runs every frame, even over the sidebar,
/// so auto-rotation never freezes.
fn apply_camera_transform(mut q: Query<(&OrbitCamera, &mut Transform)>) {
    for (cam, mut transform) in &mut q {
        let rotation = Quat::from_euler(EulerRot::YXZ, cam.yaw, -cam.pitch, 0.0);
        transform.translation = rotation * Vec3::new(0.0, 0.0, cam.distance);
        transform.look_at(Vec3::ZERO, Vec3::Y);
    }
}
