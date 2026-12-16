//! Responsive sizing for the panels, in logical pixels. Pure functions so the
//! rules are unit-tested; the UI systems just apply them.
//!
//! - Wide windows: sidebar on the left, info panel on the right, globe between.
//! - Narrow windows (phones, split screens, small tabs): the info panel becomes
//!   a bottom sheet, and selecting a satellite tucks the sidebar away.

/// Below this window width the layout switches to narrow mode.
pub const NARROW_WIDTH: f32 = 760.0;
/// The globe should keep at least this much width between side panels.
const MIN_GLOBE_WIDTH: f32 = 320.0;

pub fn is_narrow(window_width: f32) -> bool {
    window_width < NARROW_WIDTH
}

/// Sidebar width: about 30% of the window, kept between 200 and 250 px, and
/// never wider than the window itself.
pub fn sidebar_width(window_width: f32) -> f32 {
    (window_width * 0.3).clamp(200.0, 250.0).min(window_width)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InfoPlacement {
    /// Panel down the right-hand side, this wide.
    Right { width: f32 },
    /// Sheet along the bottom, this tall.
    Bottom { height: f32 },
}

/// Where the info panel goes, given the space the sidebar leaves free.
pub fn info_placement(free_width: f32, window_height: f32) -> InfoPlacement {
    let width = (free_width * 0.3).clamp(260.0, 300.0);
    if free_width - width >= MIN_GLOBE_WIDTH {
        InfoPlacement::Right { width }
    } else {
        // Leave over half the height for the globe.
        InfoPlacement::Bottom { height: (window_height * 0.42).clamp(150.0, 360.0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_window_uses_side_panels() {
        let side = sidebar_width(1400.0);
        assert_eq!(side, 250.0);
        assert!(matches!(info_placement(1400.0 - side, 900.0), InfoPlacement::Right { .. }));
        assert!(!is_narrow(1400.0));
    }

    #[test]
    fn narrow_window_moves_info_to_the_bottom() {
        // The window from the bug report: ~480 px wide.
        assert!(is_narrow(480.0));
        let side = sidebar_width(480.0);
        assert_eq!(side, 200.0);
        match info_placement(480.0 - side, 1000.0) {
            InfoPlacement::Bottom { height } => assert!(height <= 1000.0 * 0.5),
            other => panic!("expected bottom sheet, got {other:?}"),
        }
        // Even with the sidebar tucked away, 480 px is too tight for a side panel.
        assert!(matches!(info_placement(480.0, 1000.0), InfoPlacement::Bottom { .. }));
    }

    #[test]
    fn panels_and_globe_always_fit_side_by_side() {
        // Whenever the info panel goes on the right, sidebar + info + globe fit.
        for w in (300..2600).step_by(10) {
            let w = w as f32;
            let side = sidebar_width(w);
            if let InfoPlacement::Right { width } = info_placement(w - side, 800.0) {
                assert!(side + width + MIN_GLOBE_WIDTH <= w + 0.01, "overlap at {w} px");
            }
            assert!(side <= w);
        }
    }

    #[test]
    fn tiny_windows_dont_get_oversized_panels() {
        assert_eq!(sidebar_width(150.0), 150.0);
        assert!(matches!(info_placement(150.0, 300.0), InfoPlacement::Bottom { height } if height == 150.0));
    }
}
