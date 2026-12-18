//! Responsive sizing for the panels, in logical pixels. Pure functions so the
//! rules are unit-tested; the UI systems just apply them.
//!
//! - Wide windows: sidebar on the left, info panel on the right, globe between.
//! - Narrow windows (phones, split screens, small tabs): the info panel becomes
//!   a bottom sheet, and selecting a satellite tucks the sidebar away. "Narrow"
//!   is defined by whether the side-by-side layout fits, not a fixed width.

/// The part of the window (logical pixels) not covered by panels: left of
/// the sidebar's edge, and above or left of the info panel. The camera renders
/// only here, so the globe is centred in what you can actually see.
/// `info` is a bottom sheet if it spans the window's bottom edge, otherwise a
/// right-hand panel.
pub fn visible_rect(
    window: bevy::math::Rect,
    sidebar: Option<bevy::math::Rect>,
    info: Option<bevy::math::Rect>,
) -> bevy::math::Rect {
    let mut r = window;
    if let Some(s) = sidebar {
        r.min.x = r.min.x.max(s.max.x);
    }
    if let Some(i) = info {
        let is_bottom_sheet = (i.max.y - window.max.y).abs() < 1.0 && i.min.y > window.min.y + 1.0;
        if is_bottom_sheet {
            r.max.y = r.max.y.min(i.min.y);
        } else {
            r.max.x = r.max.x.min(i.min.x);
        }
    }
    // Never collapse to nothing: fall back to the whole window.
    if r.width() < 50.0 || r.height() < 50.0 { window } else { r }
}

/// The globe should keep at least this much width between side panels.
const MIN_GLOBE_WIDTH: f32 = 320.0;

/// Narrow means there isn't room for sidebar, info panel and globe side by
/// side, i.e. exactly when the info panel would become a bottom sheet with the
/// sidebar open. Defined from `info_placement` so the two rules can't disagree.
pub fn is_narrow(window_width: f32) -> bool {
    matches!(
        info_placement(window_width - sidebar_width(window_width), 1000.0),
        InfoPlacement::Bottom { .. }
    )
}

/// Sidebar width: about 30% of the window, kept between 200 and 250 px, and
/// never wider than the window itself. On phone-sized windows it's a drawer
/// over most of the screen instead (up to 320 px, leaving a strip to tap).
pub fn sidebar_width(window_width: f32) -> f32 {
    if window_width < PHONE_WIDTH {
        return (window_width - 48.0).clamp(window_width.min(200.0), 320.0);
    }
    (window_width * 0.3).clamp(200.0, 250.0).min(window_width)
}

/// Below this width the layout is the phone one.
pub const PHONE_WIDTH: f32 = 520.0;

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
        // Aim for ~42% of the height (150 to 360 px), but never more than half,
        // so the globe always keeps at least half the window.
        InfoPlacement::Bottom { height: (window_height * 0.42).clamp(150.0, 360.0).min(window_height * 0.5) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::math::Rect;

    #[test]
    fn visible_area_excludes_panels() {
        let window = Rect::new(0.0, 0.0, 1400.0, 900.0);
        let sidebar = Rect::new(0.0, 0.0, 250.0, 900.0);
        let right = Rect::new(1100.0, 0.0, 1400.0, 900.0);
        assert_eq!(visible_rect(window, None, None), window);
        assert_eq!(visible_rect(window, Some(sidebar), Some(right)), Rect::new(250.0, 0.0, 1100.0, 900.0));
        // Narrow window with a bottom sheet.
        let phone = Rect::new(0.0, 0.0, 400.0, 800.0);
        let sheet = Rect::new(0.0, 480.0, 400.0, 800.0);
        assert_eq!(visible_rect(phone, None, Some(sheet)), Rect::new(0.0, 0.0, 400.0, 480.0));
        // Panels covering everything: keep the whole window rather than nothing.
        assert_eq!(visible_rect(phone, Some(Rect::new(0.0, 0.0, 400.0, 800.0)), None), phone);
    }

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
        assert_eq!(side, 320.0, "phone-sized: drawer");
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

    #[test]
    fn narrow_exactly_when_side_by_side_does_not_fit() {
        // Review finding: 760 to 828 px used to get a bottom sheet without
        // counting as narrow. Now the two always agree.
        for w in (300..2400).step_by(4) {
            let w = w as f32;
            let bottom = matches!(info_placement(w - sidebar_width(w), 800.0), InfoPlacement::Bottom { .. });
            assert_eq!(is_narrow(w), bottom, "disagree at {w} px");
        }
        assert!(is_narrow(800.0), "800 px can't fit all three side by side");
        assert!(!is_narrow(1000.0));
    }

    #[test]
    fn bottom_sheet_never_takes_more_than_half_the_height() {
        for h in (100..1400).step_by(10) {
            let h = h as f32;
            if let InfoPlacement::Bottom { height } = info_placement(400.0, h) {
                assert!(height <= h * 0.5 + 0.01, "{height} of {h}");
            }
        }
    }
}
