//! Advanced mode: extra detail for hobbyists and professionals, off by
//! default so the everyday view stays simple.
//!
//! - the raw orbital elements and their epoch,
//! - a rough position uncertainty that grows with the age of the data, and
//!   what it means for a pass (timing and pointing),
//! - the day/night terminator and the selected object's ground track,
//! - its coverage footprint (where on Earth it can be seen from right now),
//! - where its orbit runs through Earth's shadow, and when it next crosses in or out.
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
const FOOTPRINT_COLOUR: Color = Color::srgba(0.4, 1.0, 0.6, 0.8);
const HORIZON_COLOUR: Color = Color::srgba(0.4, 1.0, 0.6, 0.25);
const SHADOW_COLOUR: Color = Color::srgba(0.55, 0.35, 1.0, 0.9);
const SHADOW_SAMPLES: usize = 180;

pub struct AdvancedPlugin;

impl Plugin for AdvancedPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Advanced>()
            .add_systems(Update, (draw_terminator, draw_ground_track, draw_footprint, draw_shadow_arc).run_if(|a: Res<Advanced>| a.0));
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

/// Rows about where the object is right now: its footprint and the Sun.
pub fn situation_rows(sat: &Satellite, now: &NaiveDateTime) -> Vec<(&'static str, String)> {
    let Some(state) = sat.state_at(now) else { return Vec::new() };
    let (_, _, altitude) = orbit::subpoint(state.position_km, now);
    let km = |deg: f64| deg.to_radians() * orbit::EARTH_RADIUS_KM;
    let (horizon, mask) = (footprint_radius_deg(altitude, 0.0), footprint_radius_deg(altitude, passes::MIN_ELEVATION_DEG));
    vec![
        (
            "Footprint",
            format!("{:.0} km radius to the horizon, {:.0} km at 10° up", km(horizon), km(mask)),
        ),
        ("Sunlight", describe_shadow(&shadow_status(sat, now), now)),
    ]
}

/// Angular radius (degrees at the Earth's centre) of the circle on the ground
/// from which a satellite at `altitude_km` is at least `min_elevation_deg`
/// above the horizon. Spherical Earth.
pub fn footprint_radius_deg(altitude_km: f64, min_elevation_deg: f64) -> f64 {
    let r = orbit::EARTH_RADIUS_KM;
    let el = min_elevation_deg.to_radians();
    ((r / (r + altitude_km.max(0.0)) * el.cos()).acos() - el).to_degrees().max(0.0)
}

/// Whether the object is in sunlight now, and when that next changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowStatus {
    pub sunlit: bool,
    /// `None`: no change within one orbit (always lit, or the data ran out).
    pub next_change: Option<NaiveDateTime>,
}

/// Looks one orbit ahead for the next crossing of Earth's shadow edge, to
/// within a second. Uses the same cylindrical shadow as pass visibility.
pub fn shadow_status(sat: &Satellite, now: &NaiveDateTime) -> ShadowStatus {
    let lit = |t: &NaiveDateTime| sat.state_at(t).map(|s| passes::is_sunlit(s.position_km, passes::sun_position_km(t)));
    let Some(sunlit) = lit(now) else { return ShadowStatus { sunlit: true, next_change: None } };
    // Shadow crossings in low orbit last 20 minutes or more; 20 s can't skip one.
    let step = chrono::Duration::seconds(20);
    let end = *now + chrono::Duration::milliseconds((sat.period_minutes() * 60_000.0) as i64);
    let mut before = *now;
    while before < end {
        let after = before + step;
        if lit(&after).is_some_and(|l| l != sunlit) {
            let (mut a, mut b) = (before, after);
            while (b - a).num_milliseconds() > 1_000 {
                let mid = a + (b - a) / 2;
                if lit(&mid) == Some(sunlit) { a = mid } else { b = mid }
            }
            return ShadowStatus { sunlit, next_change: Some(b) };
        }
        before = after;
    }
    ShadowStatus { sunlit, next_change: None }
}

/// "In sunlight; enters Earth's shadow at 21:14:05 UTC (in 12 min)".
pub fn describe_shadow(status: &ShadowStatus, now: &NaiveDateTime) -> String {
    let when = |t: &NaiveDateTime| {
        let mins = (*t - *now).num_seconds() as f64 / 60.0;
        format!("{} UTC (in {:.0} min)", t.format("%H:%M:%S"), mins.max(0.0))
    };
    match (status.sunlit, &status.next_change) {
        (true, Some(t)) => format!("In sunlight; enters Earth's shadow at {}", when(t)),
        (false, Some(t)) => format!("In Earth's shadow; back in sunlight at {}", when(t)),
        (true, None) => "In sunlight for the whole orbit".to_owned(),
        (false, None) => "In Earth's shadow".to_owned(),
    }
}

/// The parts of the next orbit spent in Earth's shadow, as pairs of points
/// (km, TEME) to join up.
pub fn shadow_segments(sat: &Satellite, now: &NaiveDateTime, samples: usize) -> Vec<([f64; 3], [f64; 3])> {
    let period_ms = sat.period_minutes() * 60_000.0;
    let points: Vec<Option<([f64; 3], bool)>> = (0..=samples)
        .map(|i| {
            let t = *now + chrono::Duration::milliseconds((period_ms * i as f64 / samples as f64) as i64);
            let state = sat.state_at(&t)?;
            Some((state.position_km, !passes::is_sunlit(state.position_km, passes::sun_position_km(&t))))
        })
        .collect();
    points
        .windows(2)
        .filter_map(|pair| match (pair[0], pair[1]) {
            (Some((a, true)), Some((b, true))) => Some((a, b)),
            _ => None,
        })
        .collect()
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

/// Two circles round the point under the selected object: the edge of where
/// it is above the horizon at all (faint), and where it clears the 10° mask
/// used for passes (bright). Drawn in the inertial frame straight from the
/// object's position, so no Earth rotation is needed.
fn draw_footprint(selection: Res<Selection>, catalogue: Res<Catalogue>, mut gizmos: Gizmos) {
    let Some(sat) = selection.selected.and_then(|i| catalogue.0.get(i)) else { return };
    let now = chrono::Utc::now().naive_utc();
    let Some(state) = sat.state_at(&now) else { return };
    let (_, _, altitude) = orbit::subpoint(state.position_km, &now);
    let below = Vec3::from(orbit::teme_to_render(state.position_km)).normalize();
    let radius = (orbit::EARTH_RADIUS_KM / orbit::KM_PER_UNIT) as f32 * 1.004;
    let facing = Quat::from_rotation_arc(Vec3::Z, below);
    for (min_elevation, colour) in [(0.0, HORIZON_COLOUR), (passes::MIN_ELEVATION_DEG, FOOTPRINT_COLOUR)] {
        let angle = footprint_radius_deg(altitude, min_elevation).to_radians() as f32;
        // A small circle on the sphere: its plane sits cos(angle) along the axis.
        gizmos
            .circle(Isometry3d::new(below * radius * angle.cos(), facing), radius * angle.sin(), colour)
            .resolution(96);
    }
}

/// The stretch of the selected object's next orbit that lies in Earth's
/// shadow, drawn just outside its orbit line so both stay visible.
fn draw_shadow_arc(selection: Res<Selection>, catalogue: Res<Catalogue>, mut gizmos: Gizmos) {
    let Some(sat) = selection.selected.and_then(|i| catalogue.0.get(i)) else { return };
    let now = chrono::Utc::now().naive_utc();
    for (a, b) in shadow_segments(sat, &now, SHADOW_SAMPLES) {
        let lift = |p: [f64; 3]| Vec3::from(orbit::teme_to_render(p)) * 1.004;
        gizmos.line(lift(a), lift(b), SHADOW_COLOUR);
    }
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

    fn iss() -> Satellite {
        let json = r#"{"OBJECT_NAME":"ISS (ZARYA)","OBJECT_ID":"1998-067A","EPOCH":"2020-07-12T21:16:01.000416","MEAN_MOTION":15.49507896,"ECCENTRICITY":0.0001052,"INCLINATION":51.6455,"RA_OF_ASC_NODE":200.5097,"ARG_OF_PERICENTER":12.5927,"MEAN_ANOMALY":347.5352,"EPHEMERIS_TYPE":0,"CLASSIFICATION_TYPE":"U","NORAD_CAT_ID":25544,"ELEMENT_SET_NO":999,"REV_AT_EPOCH":23587,"BSTAR":0.0049,"MEAN_MOTION_DOT":0.00000406,"MEAN_MOTION_DDOT":0}"#;
        Satellite::new(serde_json::from_str(json).unwrap()).unwrap()
    }

    #[test]
    fn footprint_matches_textbook_figures() {
        // ISS height: horizon about 2,290 km away along the ground (20.6°).
        let horizon = footprint_radius_deg(420.0, 0.0);
        assert!((horizon - 20.25).abs() < 0.5, "{horizon}");
        // Geostationary: about 81.3° of arc, the well-known coverage limit.
        assert!((footprint_radius_deg(35_786.0, 0.0) - 81.3).abs() < 0.2);
        // A higher mask shrinks it; on the ground there's no footprint.
        assert!(footprint_radius_deg(420.0, 10.0) < horizon - 5.0);
        assert!(footprint_radius_deg(0.0, 0.0).abs() < 1e-9);
        assert!(footprint_radius_deg(-5.0, 10.0).abs() < 1e-9, "below ground counts as on it");
    }

    #[test]
    fn footprint_edge_is_where_the_pass_mask_is() {
        // Stand on the edge of the 10° footprint: the satellite must be 10° up.
        let sat = iss();
        let t = sat.epoch();
        let state = sat.state_at(&t).unwrap();
        let (lat, lon, alt) = orbit::subpoint(state.position_km, &t);
        let edge = footprint_radius_deg(alt, passes::MIN_ELEVATION_DEG);
        // Due north of the sub-point by that angle (spherical Earth both sides).
        let obs = passes::Observer { lat_deg: lat + edge, lon_deg: lon };
        let elevation = passes::look_angles(obs, state.position_km, &t).1;
        assert!((elevation - passes::MIN_ELEVATION_DEG).abs() < 1.0, "elevation at the edge: {elevation}");
    }

    /// An ISS-like orbit whose plane contains the Sun (beta angle near zero):
    /// at the March equinox the Sun lies along the vernal equinox direction,
    /// so a node of 0° puts it in the plane. Such an orbit crosses the shadow
    /// every revolution. (The real ISS elements above are from July 2020,
    /// when it was in a high-beta spell with no night side at all.)
    fn low_beta() -> Satellite {
        let json = r#"{"OBJECT_NAME":"T","OBJECT_ID":"2020-001A","EPOCH":"2026-03-20T12:00:00.000000","MEAN_MOTION":15.5,"ECCENTRICITY":0.0005,"INCLINATION":51.6,"RA_OF_ASC_NODE":0.0,"ARG_OF_PERICENTER":0.0,"MEAN_ANOMALY":0.0,"EPHEMERIS_TYPE":0,"CLASSIFICATION_TYPE":"U","NORAD_CAT_ID":1,"ELEMENT_SET_NO":999,"REV_AT_EPOCH":1,"BSTAR":0.0,"MEAN_MOTION_DOT":0,"MEAN_MOTION_DDOT":0}"#;
        Satellite::new(serde_json::from_str(json).unwrap()).unwrap()
    }

    #[test]
    fn the_july_2020_iss_had_no_night() {
        // High beta angle: in sunlight the whole orbit. Reported as such, not
        // as a crossing that never comes.
        let sat = iss();
        let status = shadow_status(&sat, &sat.epoch());
        assert_eq!(status, ShadowStatus { sunlit: true, next_change: None });
        assert!(shadow_segments(&sat, &sat.epoch(), 360).is_empty());
    }

    #[test]
    fn a_low_beta_orbit_spends_over_a_third_of_each_orbit_in_shadow() {
        let sat = low_beta();
        let now = sat.epoch();
        let dark = shadow_segments(&sat, &now, 360).len() as f64 / 360.0;
        // At ~420 km with the Sun in the plane, about 36-40% (a cylindrical shadow).
        assert!((0.33..0.42).contains(&dark), "fraction in shadow {dark}");
    }

    #[test]
    fn shadow_crossing_is_where_sunlight_actually_changes() {
        let sat = low_beta();
        let now = sat.epoch();
        let status = shadow_status(&sat, &now);
        let change = status.next_change.expect("the ISS crosses the shadow every orbit");
        let lit = |t: NaiveDateTime| passes::is_sunlit(sat.state_at(&t).unwrap().position_km, passes::sun_position_km(&t));
        assert_eq!(lit(now), status.sunlit);
        assert_eq!(lit(change - chrono::Duration::seconds(2)), status.sunlit);
        assert_eq!(lit(change + chrono::Duration::seconds(2)), !status.sunlit);
        assert!(change > now && (change - now).num_minutes() < 93);
        // And the one after that flips back.
        let next = shadow_status(&sat, &(change + chrono::Duration::seconds(5)));
        assert_eq!(next.sunlit, !status.sunlit);
        assert!(next.next_change.is_some());
    }

    #[test]
    fn describes_the_sun_in_plain_words() {
        let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 21).unwrap().and_hms_opt(21, 2, 5).unwrap();
        let at = Some(now + chrono::Duration::minutes(12));
        assert_eq!(
            describe_shadow(&ShadowStatus { sunlit: true, next_change: at }, &now),
            "In sunlight; enters Earth's shadow at 21:14:05 UTC (in 12 min)"
        );
        assert_eq!(
            describe_shadow(&ShadowStatus { sunlit: false, next_change: at }, &now),
            "In Earth's shadow; back in sunlight at 21:14:05 UTC (in 12 min)"
        );
        assert_eq!(describe_shadow(&ShadowStatus { sunlit: true, next_change: None }, &now), "In sunlight for the whole orbit");
    }

    #[test]
    fn situation_rows_cover_footprint_and_sunlight() {
        let sat = iss();
        let rows = situation_rows(&sat, &sat.epoch());
        assert_eq!(rows.iter().map(|r| r.0).collect::<Vec<_>>(), ["Footprint", "Sunlight"]);
        assert!(rows[0].1.contains("km radius to the horizon"));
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
