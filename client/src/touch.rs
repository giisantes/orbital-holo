//! Touch gestures for phones and tablets, as pure functions:
//! one finger rotates (like a mouse drag), two fingers pinch to zoom, and a
//! quick tap selects (like a click).

use bevy::math::Vec2;

/// A touch that lifts within this distance of where it started is a tap.
/// There's deliberately no time limit (a mouse click has none either): touch
/// timing is measured in whole frames, so on a slow device a quick tap can
/// look like a long press.
pub const TAP_SLOP_PX: f32 = 10.0;

/// Fingers are less precise than a mouse pointer, so taps pick from further away.
pub const TAP_PICK_RADIUS_PX: f32 = 22.0;

pub fn is_tap(start: Vec2, end: Vec2) -> bool {
    start.distance(end) <= TAP_SLOP_PX
}

/// How much the camera distance should change for a two-finger pinch: the
/// ratio of the old finger gap to the new one. Spreading fingers apart gives
/// < 1 (move closer, zoom in); pinching together gives > 1 (zoom out).
pub fn pinch_factor(prev: (Vec2, Vec2), now: (Vec2, Vec2)) -> f32 {
    let before = prev.0.distance(prev.1);
    let after = now.0.distance(now.1);
    if before < 1.0 || after < 1.0 {
        return 1.0; // fingers on top of each other: ignore rather than divide by ~0
    }
    // Clamp per frame so a glitchy touch event can't fling the camera.
    (before / after).clamp(0.5, 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn still_touch_is_a_tap_moving_touch_is_a_drag() {
        let p = Vec2::new(100.0, 100.0);
        assert!(is_tap(p, p + Vec2::new(4.0, 3.0)));
        assert!(!is_tap(p, p + Vec2::new(40.0, 0.0)), "moved: a drag");
    }

    #[test]
    fn spreading_fingers_zooms_in() {
        let prev = (Vec2::new(100.0, 100.0), Vec2::new(200.0, 100.0)); // 100 px apart
        let apart = (Vec2::new(75.0, 100.0), Vec2::new(225.0, 100.0)); // 150 px apart
        assert!((pinch_factor(prev, apart) - 100.0 / 150.0).abs() < 1e-5);
        assert!(pinch_factor(apart, prev) > 1.0, "pinching together zooms out");
    }

    #[test]
    fn degenerate_or_glitchy_pinches_are_safe() {
        let same = Vec2::new(50.0, 50.0);
        assert_eq!(pinch_factor((same, same), (same, Vec2::new(60.0, 50.0))), 1.0);
        let jump = pinch_factor((Vec2::ZERO, Vec2::new(10.0, 0.0)), (Vec2::ZERO, Vec2::new(1000.0, 0.0)));
        assert_eq!(jump, 0.5, "clamped");
    }
}
