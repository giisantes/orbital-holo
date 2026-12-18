//! Advanced mode: extra detail for hobbyists and professionals, off by
//! default so the everyday view stays simple.
//!
//! - the raw orbital elements and their epoch,
//! - a rough position uncertainty that grows with the age of the data, and
//!   what it means for a pass (timing and pointing),
//! - the day/night terminator and the selected object's ground track.
//!
//! On uncertainty: SGP4 on public element sets is typically good to about a
//! kilometre at epoch, and the error then grows, mostly along the track,
//! fastest for low objects where atmospheric drag is hard to predict. Typical
//! figures in the literature are a few km per day in low orbit and well under
//! that higher up. There is no covariance in public GP data, so these are
//! order-of-magnitude estimates, labelled as such in the UI.

use bevy::prelude::*;
use chrono::NaiveDateTime;

use crate::{
    earth::EarthFrame,
    orbit::{self, Satellite},
    passes,
    satellites::Catalogue,
    selection::Selection,
};

const TERMINATOR_COLOUR: Color = Color::srgba(1.0, 0.75, 0.3, 0.55);
const GROUND_TRACK_COLOUR: Color = Color::srgba(0.4, 1.0, 0.6, 0.7);
const GROUND_TRACK_SAMPLES: usize = 240;

pub struct AdvancedPlugin;

impl Plugin for AdvancedPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Advanced>()
            .add_systems(Update, (draw_terminator, draw_ground_track).run_if(|a: Res<Advanced>| a.0));
    }
}

#[derive(Resource, Default)]
pub struct Advanced(pub bool);

/// Rough 1-sigma position error (km) for data of this age.
pub fn position_uncertainty_km(perigee_km: f64, age_days: f64) -> f64 {
    let growth_km_per_day = match perigee_km {
        p if p < 600.0 => 3.0,
        p if p < 2_000.0 => 1.5,
        _ => 0.5,
    };
    1.0 + growth_km_per_day * age_days.max(0.0)
}

/// How the position error shows up for an observer: an along-track timing
/// error (seconds) and a pointing error (degrees) at the given range.
pub fn pass_uncertainty(sigma_km: f64, speed_kms: f64, range_km: f64) -> (f64, f64) {
    (sigma_km / speed_kms.max(0.1), (sigma_km / range_km.max(1.0)).atan().to_degrees())
}

pub fn age_days(sat: &Satellite, now: &NaiveDateTime) -> f64 {
    (*now - sat.epoch()).num_minutes() as f64 / 1440.0
}

/// Rows for the info panel's ADVANCED section.
pub fn element_rows(sat: &Satellite, now: &NaiveDateTime) -> Vec<(&'static str, String)> {
    let e = sat.elements();
    let (_, perigee) = sat.apogee_perigee_km();
    let age = age_days(sat, now);
    vec![
        ("Epoch (UTC)", e.datetime.format("%Y-%m-%d %H:%M:%S").to_string()),
        ("Mean motion", format!("{:.8} rev/day", e.mean_motion)),
        ("Eccentricity", format!("{:.7}", e.eccentricity)),
        ("Inclination", format!("{:.4}°", e.inclination)),
        ("RAAN", format!("{:.4}°", e.right_ascension)),
        ("Arg. of perigee", format!("{:.4}°", e.argument_of_perigee)),
        ("Mean anomaly", format!("{:.4}°", e.mean_anomaly)),
        ("B* drag term", format!("{:.4e}", e.drag_term)),
        ("Position error", format!("≈ ±{:.0} km (rough, {:.1} days old)", position_uncertainty_km(perigee, age), age)),
    ]
}

/// Right ascension and declination (degrees) of the direction from the
/// observer to a TEME position: what a telescope mount or planetarium app
/// wants.
pub fn ra_dec(obs: passes::Observer, target_km: [f64; 3], t: &NaiveDateTime) -> (f64, f64) {
    let site = passes::observer_position(obs, t);
    let d = [target_km[0] - site[0], target_km[1] - site[1], target_km[2] - site[2]];
    let r = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    (d[1].atan2(d[0]).to_degrees().rem_euclid(360.0), (d[2] / r).asin().to_degrees())
}

/// "05h 32m 10s"
pub fn format_ra(ra_deg: f64) -> String {
    let total_s = (ra_deg / 15.0 * 3600.0).round() as i64;
    format!("{:02}h {:02}m {:02}s", total_s / 3600 % 24, total_s / 60 % 60, total_s % 60)
}

/// The great circle where the Sun is on the horizon, slightly above the
/// surface so it isn't hidden by the globe.
fn draw_terminator(mut gizmos: Gizmos) {
    let now = chrono::Utc::now().naive_utc();
    let sun = Vec3::from(orbit::teme_to_render(passes::sun_position_km(&now))).normalize();
    let radius = (orbit::EARTH_RADIUS_KM / orbit::KM_PER_UNIT) as f32 * 1.004;
    let facing = Quat::from_rotation_arc(Vec3::Z, sun);
    gizmos.circle(Isometry3d::new(Vec3::ZERO, facing), radius, TERMINATOR_COLOUR).resolution(128);
}

/// One orbit back and one ahead of the selected object, traced on the ground.
fn draw_ground_track(
    selection: Res<Selection>,
    catalogue: Res<Catalogue>,
    earth: Single<&GlobalTransform, With<EarthFrame>>,
    mut gizmos: Gizmos,
) {
    let Some(sat) = selection.selected.and_then(|i| catalogue.0.get(i)) else { return };
    let now = chrono::Utc::now().naive_utc();
    let points = ground_track(sat, &now);
    let radius = (orbit::EARTH_RADIUS_KM / orbit::KM_PER_UNIT) as f32 * 1.003;
    let world = |&(lat, lon): &(f64, f64)| earth.transform_point(Vec3::from(orbit::lat_lon_to_render(lat, lon, radius)));
    // Break the line where it jumps across the date line.
    for pair in points.windows(2) {
        if (pair[1].1 - pair[0].1).abs() < 180.0 {
            gizmos.line(world(&pair[0]), world(&pair[1]), GROUND_TRACK_COLOUR);
        }
    }
}

/// Sub-satellite points (lat, lon) from one period before now to one after.
pub fn ground_track(sat: &Satellite, now: &NaiveDateTime) -> Vec<(f64, f64)> {
    let period_ms = sat.period_minutes() * 60_000.0;
    (0..=GROUND_TRACK_SAMPLES)
        .filter_map(|i| {
            let offset = -period_ms + 2.0 * period_ms * i as f64 / GROUND_TRACK_SAMPLES as f64;
            let t = *now + chrono::Duration::milliseconds(offset as i64);
            let state = sat.state_at(&t)?;
            let (lat, lon, _) = orbit::subpoint(state.position_km, &t);
            Some((lat, lon))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uncertainty_grows_with_age_and_faster_when_low() {
        assert_eq!(position_uncertainty_km(400.0, 0.0), 1.0);
        assert!(position_uncertainty_km(400.0, 3.0) > position_uncertainty_km(20_000.0, 3.0));
        assert_eq!(position_uncertainty_km(400.0, -1.0), 1.0, "future epochs don't shrink it");
    }

    #[test]
    fn pass_uncertainty_for_the_iss() {
        // 10 km error, 7.66 km/s, 800 km away: ~1.3 s late or early, ~0.7° off.
        let (secs, deg) = pass_uncertainty(10.0, 7.66, 800.0);
        assert!((secs - 1.31).abs() < 0.01);
        assert!((deg - 0.716).abs() < 0.01);
    }

    #[test]
    fn formats_right_ascension() {
        assert_eq!(format_ra(0.0), "00h 00m 00s");
        assert_eq!(format_ra(88.7929), "05h 55m 10s");
    }

    #[test]
    fn ra_dec_of_a_star_like_target_matches_its_catalogue_position() {
        let obs = passes::Observer { lat_deg: 51.5, lon_deg: 0.0 };
        let t = chrono::NaiveDate::from_ymd_opt(2026, 12, 17).unwrap().and_hms_opt(22, 0, 0).unwrap();
        let (ra, dec) = ra_dec(obs, crate::skychart::star_position(88.79, 7.41), &t);
        assert!((ra - 88.79).abs() < 1e-3 && (dec - 7.41).abs() < 1e-3);
    }
}
