//! Orbit camera: left-drag (or one finger) rotates around the globe; scroll
//! (or pinch) zooms.
//!
//! - Momentum: letting go mid-drag "throws" the globe; the spin then eases out.
//! - Auto-rotate: while on (sidebar checkbox or Space), the camera drifts slowly,
//!   pausing only while the left button is held. Momentum adds on top of it.
//! - Fly-to: `FlyTo` swings the camera round to face a satellite (used by search).

use bevy::{
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit},
    prelude::*,
};
use bevy_egui::input::egui_wants_any_keyboard_input;

pub struct OrbitCameraPlugin;

impl Plugin for OrbitCameraPlugin {
    fn build(&self, app: &mut App) {
        // Dragging or scrolling over the sidebar shouldn't spin the globe, but
        // momentum, auto-rotate and placing the camera always run.
        app.insert_resource(AutoRotate(true)).init_resource::<FlyTo>().add_systems(
            Update,
            (
                // Not while typing in the sidebar (e.g. a space in search).
                toggle_pause.run_if(not(egui_wants_any_keyboard_input)),
                // Mouse input is ignored over panels; touches that start on a
                // panel are ignored inside the system.
                orbit_input,
                coast,
                follow_selection,
                fly_to,
                ease_zoom,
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
    /// Distance being eased towards (zoom animation); `None` when idle.
    pub target_distance: Option<f32>,
    /// Distance to return to when the selection is cleared.
    pub home_distance: f32,
    /// Spin carried after a drag, in radians per second.
    pub yaw_velocity: f32,
    pub pitch_velocity: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: 0.3,
            distance: 30.0,
            target_distance: None,
            home_distance: 30.0,
            yaw_velocity: 0.0,
            pitch_velocity: 0.0,
        }
    }
}

/// Whether the camera drifts on its own (sidebar checkbox). Holding the left
/// button pauses it; letting go resumes it.
#[derive(Resource)]
pub struct AutoRotate(pub bool);

/// Request to turn the camera to face a catalogue index. Cleared when the
/// camera arrives, after `FLY_MAX_SECS`, or when the user grabs the globe.
#[derive(Resource, Default)]
pub struct FlyTo(pub Option<usize>);

/// A flight never lasts longer than this, so the camera can't stay locked on
/// a moving satellite.
const FLY_MAX_SECS: f32 = 2.5;

/// Fraction of the remaining angle covered per second while flying; gives a
/// fast start and gentle arrival, about a second overall.
const FLY_RATE: f32 = 5.0;
const FLY_DONE_RADIANS: f32 = 0.005;

/// Radians per second: one lap of the globe in about two minutes.
const AUTO_ROTATE_SPEED: f32 = 0.05;
/// Radians of rotation per pixel dragged.
const DRAG_SENSITIVITY: f32 = 0.005;
/// How quickly a throw slows down (per second). Higher stops sooner:
/// at 2.5 a throw loses ~92% of its speed in one second.
const MOMENTUM_DAMPING: f32 = 2.5;
/// Fastest a throw can spin, so a frantic flick doesn't blur the globe.
const MAX_SPIN: f32 = 6.0;
/// Weight of the newest frame when averaging drag speed. Averaging over a few
/// frames stops one jittery frame deciding the throw.
const VELOCITY_SMOOTHING: f32 = 0.4;

/// Zoom per wheel notch: each notch moves the camera ~10% closer or further.
const ZOOM_PER_NOTCH: f32 = 0.1;
/// Browsers and touchpads report scrolling in pixels; roughly this many make
/// one wheel notch (one "line", as the desktop reports a mouse wheel).
const PIXELS_PER_NOTCH: f32 = 100.0;

const MIN_DISTANCE: f32 = 8.0;
const MAX_DISTANCE: f32 = 120.0;
const PITCH_LIMIT: f32 = 1.5;

/// Pure rule, kept separate so it can be unit-tested.
fn should_auto_rotate(enabled: bool, left_held: bool) -> bool {
    enabled && !left_held
}

/// Exponential decay of a spin over `dt` seconds. Frame-rate independent:
/// two half-frames decay exactly as much as one full frame.
fn decay(velocity: f32, dt: f32) -> f32 {
    velocity * (-MOMENTUM_DAMPING * dt).exp()
}

/// Rolling average of drag speed, clamped to `MAX_SPIN`.
fn track_velocity(previous: f32, delta_radians: f32, dt: f32) -> f32 {
    if dt <= 0.0 {
        return previous;
    }
    let instant = delta_radians / dt;
    (previous + (instant - previous) * VELOCITY_SMOOTHING).clamp(-MAX_SPIN, MAX_SPIN)
}

/// Camera yaw and pitch that put `direction` (from the globe's centre) in the
/// middle of the view. Inverse of the placement in `apply_camera_transform`.
pub fn look_angles(direction: Vec3) -> (f32, f32) {
    let d = direction.normalize_or_zero();
    (d.x.atan2(d.z), d.y.clamp(-1.0, 1.0).asin().clamp(-PITCH_LIMIT, PITCH_LIMIT))
}

/// Shortest signed angle from `from` to `to`, in (-π, π].
fn angle_diff(from: f32, to: f32) -> f32 {
    let d = (to - from).rem_euclid(std::f32::consts::TAU);
    if d > std::f32::consts::PI { d - std::f32::consts::TAU } else { d }
}

fn fly_to(
    time: Res<Time>,
    mut flying_for: Local<(Option<usize>, f32)>,
    buttons: Res<ButtonInput<MouseButton>>,
    touches: Res<Touches>,
    mut request: ResMut<FlyTo>,
    dots: Query<(&crate::satellites::SatelliteDot, &Transform), Without<OrbitCamera>>,
    mut q: Query<&mut OrbitCamera>,
) {
    let Some(index) = request.0 else {
        *flying_for = (None, 0.0);
        return;
    };
    // Time limit, restarted whenever a new target is requested.
    if flying_for.0 != Some(index) {
        *flying_for = (Some(index), 0.0);
    }
    flying_for.1 += time.delta_secs();
    if flying_for.1 > FLY_MAX_SECS {
        request.0 = None;
        return;
    }
    // Grabbing the globe cancels the flight.
    if buttons.pressed(MouseButton::Left) || touches.iter().next().is_some() {
        request.0 = None;
        return;
    }
    let Some((_, target)) = dots.iter().find(|(d, _)| d.0 == index) else {
        request.0 = None;
        return;
    };
    // The satellite keeps moving, so re-aim every frame.
    let (yaw, pitch) = look_angles(target.translation);
    let step = 1.0 - (-FLY_RATE * time.delta_secs()).exp();
    for mut cam in &mut q {
        cam.yaw_velocity = 0.0;
        cam.pitch_velocity = 0.0;
        let dy = angle_diff(cam.yaw, yaw);
        let dp = pitch - cam.pitch;
        cam.yaw += dy * step;
        cam.pitch += dp * step;
        if dy.abs() < FLY_DONE_RADIANS && dp.abs() < FLY_DONE_RADIANS {
            request.0 = None;
        }
    }
}

/// Camera distance that frames a satellite `radius` units from the Earth's
/// centre: close enough to feel like zooming in on it, far enough to keep
/// some of the globe behind it. Works from low orbits out to geostationary.
pub fn zoom_distance_for(radius: f32) -> f32 {
    (radius * 1.55).clamp(MIN_DISTANCE + 2.0, MAX_DISTANCE)
}

/// Selecting a satellite (click, tap, search or pass list) swings the camera
/// to it and zooms in; clearing the selection zooms back out to where you were.
fn follow_selection(
    selection: Res<crate::selection::Selection>,
    mut last: Local<Option<usize>>,
    mut fly: ResMut<FlyTo>,
    dots: Query<(&crate::satellites::SatelliteDot, &Transform), Without<OrbitCamera>>,
    mut q: Query<&mut OrbitCamera>,
) {
    if selection.selected == *last {
        return;
    }
    let previous = std::mem::replace(&mut *last, selection.selected);
    for mut cam in &mut q {
        match selection.selected {
            Some(i) => {
                if previous.is_none() {
                    cam.home_distance = cam.distance; // remember where we came from
                }
                if let Some((_, tf)) = dots.iter().find(|(d, _)| d.0 == i) {
                    cam.target_distance = Some(zoom_distance_for(tf.translation.length()));
                }
                fly.0 = Some(i);
            }
            None => cam.target_distance = Some(cam.home_distance),
        }
    }
}

/// Eases the camera distance towards its target (same feel as the fly-to).
fn ease_zoom(time: Res<Time>, mut q: Query<&mut OrbitCamera>) {
    let step = 1.0 - (-FLY_RATE * 0.7 * time.delta_secs()).exp();
    for mut cam in &mut q {
        let Some(target) = cam.target_distance else { continue };
        cam.distance += (target - cam.distance) * step;
        if (target - cam.distance).abs() < 0.02 {
            cam.distance = target;
            cam.target_distance = None;
        }
    }
}

/// Space pauses/resumes rotation. Pausing also cancels any thrown spin, so
/// the globe stops dead rather than coasting to a halt.
fn toggle_pause(
    keys: Res<ButtonInput<KeyCode>>,
    mut auto: ResMut<AutoRotate>,
    mut q: Query<&mut OrbitCamera>,
) {
    if !keys.just_pressed(KeyCode::Space) {
        return;
    }
    auto.0 = !auto.0;
    if !auto.0 {
        for mut cam in &mut q {
            cam.yaw_velocity = 0.0;
            cam.pitch_velocity = 0.0;
        }
    }
}

/// While dragging: move with the mouse and remember how fast it's moving.
/// Holding still while pressed brings the tracked speed to zero, so
/// "grab, stop, release" doesn't throw.
fn orbit_input(
    time: Res<Time>,
    window: Single<&Window, With<bevy::window::PrimaryWindow>>,
    rects: Res<crate::sidebar::PanelRects>,
    egui_wants: Res<bevy_egui::input::EguiWantsInput>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    touches: Res<Touches>,
    mut q: Query<&mut OrbitCamera>,
) {
    let dt = time.delta_secs();
    let mouse_free = !crate::sidebar::pointer_over_ui(&window, &rects, &egui_wants);
    // Touches that started on a panel belong to the panel (scrolling it, etc.).
    let globe_touches: Vec<_> = touches.iter().filter(|t| !rects.contains(t.start_position())).collect();

    // One finger drags like the mouse; otherwise the mouse, if it's over the globe.
    let drag = match globe_touches.as_slice() {
        [t] => Some(t.delta()),
        [] if mouse_free && buttons.pressed(MouseButton::Left) => Some(motion.delta),
        _ => None,
    };
    for mut cam in &mut q {
        if let Some(delta) = drag {
            let d_yaw = -delta.x * DRAG_SENSITIVITY;
            let d_pitch = delta.y * DRAG_SENSITIVITY;
            cam.yaw += d_yaw;
            cam.pitch = (cam.pitch + d_pitch).clamp(-PITCH_LIMIT, PITCH_LIMIT);
            cam.yaw_velocity = track_velocity(cam.yaw_velocity, d_yaw, dt);
            cam.pitch_velocity = track_velocity(cam.pitch_velocity, d_pitch, dt);
        }
        if let [a, b] = globe_touches.as_slice() {
            // Two fingers: pinch to zoom, and no throw when they lift.
            let factor = crate::touch::pinch_factor(
                (a.previous_position(), b.previous_position()),
                (a.position(), b.position()),
            );
            cam.distance = (cam.distance * factor).clamp(MIN_DISTANCE, MAX_DISTANCE);
            cam.target_distance = None; // the user is zooming: stop animating
            cam.yaw_velocity = 0.0;
            cam.pitch_velocity = 0.0;
        }
        if mouse_free && scroll.delta.y != 0.0 {
            cam.distance = zoomed_distance(cam.distance, scroll.delta.y, scroll.unit);
            cam.target_distance = None; // the user is zooming: stop animating
        }
    }
}

/// New camera distance after scrolling `delta` in `unit`.
///
/// The desktop reports a mouse wheel in lines (~1 per notch) but browsers and
/// touchpads use pixels (~100 per notch), so both are converted to notches
/// first; otherwise one browser notch zoomed straight to the limit. Zoom is
/// exponential, so it feels the same near and far and can never overshoot.
fn zoomed_distance(distance: f32, delta: f32, unit: MouseScrollUnit) -> f32 {
    let notches = match unit {
        MouseScrollUnit::Line => delta,
        MouseScrollUnit::Pixel => delta / PIXELS_PER_NOTCH,
    };
    (distance * (-notches * ZOOM_PER_NOTCH).exp()).clamp(MIN_DISTANCE, MAX_DISTANCE)
}

/// When not dragging: carry on with the thrown spin (easing out) plus the
/// gentle auto-rotate drift.
fn coast(
    time: Res<Time>,
    auto: Res<AutoRotate>,
    flying: Res<FlyTo>,
    buttons: Res<ButtonInput<MouseButton>>,
    touches: Res<Touches>,
    mut q: Query<&mut OrbitCamera>,
) {
    // Held still while a finger or the mouse button is down.
    if buttons.pressed(MouseButton::Left) || touches.iter().next().is_some() {
        return;
    }
    let dt = time.delta_secs();
    // No drift during a fly-to: it would keep pulling the view off target, and
    // the flight would chase the satellite forever.
    let drift = if should_auto_rotate(auto.0, false) && flying.0.is_none() { AUTO_ROTATE_SPEED } else { 0.0 };
    for mut cam in &mut q {
        cam.yaw += (cam.yaw_velocity + drift) * dt;
        cam.pitch = (cam.pitch + cam.pitch_velocity * dt).clamp(-PITCH_LIMIT, PITCH_LIMIT);
        cam.yaw_velocity = decay(cam.yaw_velocity, dt);
        cam.pitch_velocity = decay(cam.pitch_velocity, dt);
    }
}

/// Places the camera from its angles. Runs every frame, even over the sidebar.
fn apply_camera_transform(mut q: Query<(&OrbitCamera, &mut Transform)>) {
    for (cam, mut transform) in &mut q {
        let rotation = Quat::from_euler(EulerRot::YXZ, cam.yaw, -cam.pitch, 0.0);
        transform.translation = rotation * Vec3::new(0.0, 0.0, cam.distance);
        transform.look_at(Vec3::ZERO, Vec3::Y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_only_while_held_and_respects_toggle() {
        assert!(should_auto_rotate(true, false), "spins when idle");
        assert!(!should_auto_rotate(true, true), "still while held");
        assert!(!should_auto_rotate(false, false), "toggle off stays off");
    }

    #[test]
    fn look_angles_point_the_camera_at_the_target() {
        for dir in [Vec3::new(1.0, 0.2, 0.0), Vec3::new(-0.3, -0.5, -0.8), Vec3::Z] {
            let (yaw, pitch) = look_angles(dir);
            // Same placement as apply_camera_transform: camera sits along `dir`.
            let cam = Quat::from_euler(EulerRot::YXZ, yaw, -pitch, 0.0) * Vec3::Z;
            // Compare vectors directly: angle_between uses acos, imprecise near 0 in f32.
            assert!((cam - dir.normalize()).length() < 1e-5, "{dir} -> {cam}");
        }
    }

    #[test]
    fn yaw_takes_the_short_way_round() {
        let d = angle_diff(3.0, -3.0);
        assert!((d - (std::f32::consts::TAU - 6.0)).abs() < 1e-5, "{d}");
        assert!((angle_diff(0.0, 1.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn one_wheel_notch_zooms_the_same_in_lines_or_pixels() {
        let line = zoomed_distance(30.0, 1.0, MouseScrollUnit::Line);
        let pixel = zoomed_distance(30.0, 100.0, MouseScrollUnit::Pixel);
        assert!((line - pixel).abs() < 1e-4);
        // ~10% closer, not slammed to the limit (the browser bug).
        assert!((25.0..29.0).contains(&pixel), "{pixel}");
        assert!(zoomed_distance(30.0, -1.0, MouseScrollUnit::Line) > 30.0, "scrolling back zooms out");
    }

    #[test]
    fn huge_scrolls_stay_within_limits() {
        for delta in [-10_000.0, -50.0, 50.0, 10_000.0] {
            for unit in [MouseScrollUnit::Line, MouseScrollUnit::Pixel] {
                let d = zoomed_distance(30.0, delta, unit);
                assert!((MIN_DISTANCE..=MAX_DISTANCE).contains(&d), "{delta} {unit:?} -> {d}");
            }
        }
    }

    #[test]
    fn zoom_frames_low_and_high_orbits() {
        let earth = 6.371;
        let iss = zoom_distance_for(earth + 0.42);
        assert!(iss > earth + 0.42 && iss < 15.0, "close to a low-orbit satellite: {iss}");
        let geo = zoom_distance_for(42.164);
        assert!(geo > 42.164 && geo <= MAX_DISTANCE, "outside the geostationary ring: {geo}");
    }

    #[test]
    fn throw_eases_out_independent_of_frame_rate() {
        let one_step = decay(4.0, 1.0 / 30.0);
        let two_steps = decay(decay(4.0, 1.0 / 60.0), 1.0 / 60.0);
        assert!((one_step - two_steps).abs() < 1e-5);
        assert!(decay(4.0, 2.0) < 0.05, "a throw has stopped after ~2 s");
    }

    #[test]
    fn velocity_tracks_drag_and_stops_when_held_still() {
        let dt = 1.0 / 60.0;
        let mut v = 0.0;
        for _ in 0..20 {
            v = track_velocity(v, 0.05, dt); // steady 3 rad/s drag
        }
        assert!((v - 3.0).abs() < 0.01, "{v}");
        for _ in 0..20 {
            v = track_velocity(v, 0.0, dt); // button held, mouse still
        }
        assert!(v.abs() < 0.01, "holding still shouldn't throw: {v}");
        assert_eq!(track_velocity(0.0, 10.0, dt), MAX_SPIN, "frantic flicks are capped");
    }
}
