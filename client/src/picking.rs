//! Pure geometry for choosing which satellite the cursor means. No Bevy
//! systems here, so it's unit-tested directly.
//!
//! Approach: project every visible satellite to screen space and take the
//! nearest one within a few pixels. For ~17k points that's cheap enough to do
//! every frame, simpler than GPU picking, and it naturally ignores hidden layers.

use bevy::math::{Vec2, Vec3};

/// How close (in logical pixels) the cursor must be to count as pointing at a dot.
pub const PICK_RADIUS_PX: f32 = 8.0;

/// Index of the candidate nearest to `cursor`, if any lies within `radius_px`.
pub fn nearest_on_screen(
    candidates: impl IntoIterator<Item = (usize, Vec2)>,
    cursor: Vec2,
    radius_px: f32,
) -> Option<usize> {
    let max_sq = radius_px * radius_px;
    candidates
        .into_iter()
        .map(|(i, p)| (i, p.distance_squared(cursor)))
        .filter(|&(_, d)| d <= max_sq)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// True when the straight line from `eye` to `point` passes through a sphere of
/// `radius` at the origin, i.e. the Earth hides the point. Such dots aren't
/// drawn (the globe is opaque), so they mustn't be pickable either.
pub fn hidden_behind_sphere(eye: Vec3, point: Vec3, radius: f32) -> bool {
    // Solve |eye + t·d|² = r² for t, with d = point − eye. The point is hidden
    // if the segment enters the sphere somewhere strictly between eye and point.
    let d = point - eye;
    let a = d.length_squared();
    let b = 2.0 * eye.dot(d);
    let c = eye.length_squared() - radius * radius;
    let disc = b * b - 4.0 * a * c;
    if a == 0.0 || disc < 0.0 {
        return false;
    }
    let t_enter = (-b - disc.sqrt()) / (2.0 * a);
    t_enter > 0.0 && t_enter < 1.0
}

/// A press and release this close together counts as a click rather than a drag.
pub const CLICK_SLOP_PX: f32 = 4.0;

pub fn is_click(pressed_at: Vec2, released_at: Vec2) -> bool {
    pressed_at.distance(released_at) <= CLICK_SLOP_PX
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_nearest_within_radius() {
        let pts = [(0, Vec2::new(100.0, 100.0)), (1, Vec2::new(104.0, 100.0)), (2, Vec2::new(300.0, 0.0))];
        assert_eq!(nearest_on_screen(pts, Vec2::new(103.0, 100.0), 8.0), Some(1));
        assert_eq!(nearest_on_screen(pts, Vec2::new(150.0, 150.0), 8.0), None, "nothing nearby");
        assert_eq!(nearest_on_screen([], Vec2::ZERO, 8.0), None);
    }

    #[test]
    fn earth_hides_points_on_the_far_side() {
        let eye = Vec3::new(0.0, 0.0, 30.0);
        assert!(hidden_behind_sphere(eye, Vec3::new(0.0, 0.0, -7.0), 6.4), "directly behind");
        assert!(!hidden_behind_sphere(eye, Vec3::new(0.0, 0.0, 7.0), 6.4), "in front");
        assert!(!hidden_behind_sphere(eye, Vec3::new(10.0, 0.0, -7.0), 6.4), "behind but off to the side");
    }

    #[test]
    fn small_movement_is_a_click_large_is_a_drag() {
        assert!(is_click(Vec2::new(10.0, 10.0), Vec2::new(12.0, 11.0)));
        assert!(!is_click(Vec2::new(10.0, 10.0), Vec2::new(40.0, 10.0)));
    }
}
