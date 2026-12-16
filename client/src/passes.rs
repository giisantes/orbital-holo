//! "What's above me?": when satellites rise over a place on Earth, how high
//! they get, and whether you could see them by eye. Pure maths, no Bevy.
//!
//! Positions are in the same TEME inertial frame as SGP4; the observer sits on
//! the WGS-84 ellipsoid. Checked against Skyfield (see `crosscheck` below):
//! rise and set within a few seconds, peak elevation within 0.1°.

use sgp4::chrono::{Duration, NaiveDateTime};

use crate::orbit::{EARTH_RADIUS_KM, Satellite, gmst_radians};

/// Passes lower than this are hard to see over buildings and trees.
pub const MIN_ELEVATION_DEG: f64 = 10.0;
/// The sky is dark enough to see satellites once the Sun is this far below
/// the horizon (civil twilight).
const DARK_SUN_ELEVATION_DEG: f64 = -6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Observer {
    pub lat_deg: f64,
    pub lon_deg: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pass {
    /// Index into the satellite catalogue.
    pub index: usize,
    pub rise: NaiveDateTime,
    pub set: NaiveDateTime,
    pub max_elevation_deg: f64,
    pub rise_azimuth_deg: f64,
    pub set_azimuth_deg: f64,
    /// Sunlit while the observer's sky is dark, at the highest point.
    pub visible_to_eye: bool,
}

impl Pass {
    pub fn duration_minutes(&self) -> f64 {
        (self.set - self.rise).num_seconds() as f64 / 60.0
    }
}

/// WGS-84 Earth shape: equatorial radius (km) and flattening.
const WGS84_A_KM: f64 = 6378.137;
const WGS84_F: f64 = 1.0 / 298.257_223_563;

/// The observer's position (km, TEME) at time `t`, on the WGS-84 ellipsoid
/// (latitude is geodetic, as GPS gives it). Fixed to the Earth, so it turns
/// with sidereal time. Using the real, slightly flattened shape rather than a
/// sphere matters for near-overhead passes (checked against Skyfield).
pub fn observer_position(obs: Observer, t: &NaiveDateTime) -> [f64; 3] {
    let lat = obs.lat_deg.to_radians();
    let lon = obs.lon_deg.to_radians() + gmst_radians(t);
    let e2 = WGS84_F * (2.0 - WGS84_F);
    let n = WGS84_A_KM / (1.0 - e2 * lat.sin().powi(2)).sqrt();
    [n * lat.cos() * lon.cos(), n * lat.cos() * lon.sin(), n * (1.0 - e2) * lat.sin()]
}

/// Azimuth (degrees from north, clockwise) and elevation (degrees above the
/// horizon) of `target` as seen by the observer at time `t`.
pub fn look_angles(obs: Observer, target: [f64; 3], t: &NaiveDateTime) -> (f64, f64) {
    let site = observer_position(obs, t);
    let d = [target[0] - site[0], target[1] - site[1], target[2] - site[2]];
    let lat = obs.lat_deg.to_radians();
    let lst = obs.lon_deg.to_radians() + gmst_radians(t);
    let (sl, cl, so, co) = (lat.sin(), lat.cos(), lst.sin(), lst.cos());
    // Rotate into the local south-east-up frame.
    let south = sl * co * d[0] + sl * so * d[1] - cl * d[2];
    let east = -so * d[0] + co * d[1];
    let up = cl * co * d[0] + cl * so * d[1] + sl * d[2];
    let range = (south * south + east * east + up * up).sqrt();
    let elevation = (up / range).asin().to_degrees();
    let azimuth = east.atan2(-south).to_degrees().rem_euclid(360.0);
    (azimuth, elevation)
}

/// Approximate Sun position (km, equatorial frame) from the Astronomical
/// Almanac low-precision formula: about 0.01° accurate, which is far more than
/// day/night and shadow tests need.
pub fn sun_position_km(t: &NaiveDateTime) -> [f64; 3] {
    let j2000 = crate::orbit::j2000();
    let n = (*t - j2000).num_milliseconds() as f64 / 86_400_000.0;
    let mean_lon = (280.460 + 0.985_647_4 * n).rem_euclid(360.0);
    let g = (357.528 + 0.985_600_3 * n).rem_euclid(360.0).to_radians();
    let ecl_lon = (mean_lon + 1.915 * g.sin() + 0.020 * (2.0 * g).sin()).to_radians();
    let obliquity = (23.439 - 0.000_000_4 * n).to_radians();
    let dist_au = 1.000_14 - 0.016_71 * g.cos() - 0.000_14 * (2.0 * g).cos();
    let r = dist_au * 149_597_870.7;
    [
        r * ecl_lon.cos(),
        r * obliquity.cos() * ecl_lon.sin(),
        r * obliquity.sin() * ecl_lon.sin(),
    ]
}

/// True if the satellite is in sunlight (outside Earth's cylindrical shadow).
pub fn is_sunlit(sat: [f64; 3], sun: [f64; 3]) -> bool {
    let sun_len = (sun[0] * sun[0] + sun[1] * sun[1] + sun[2] * sun[2]).sqrt();
    let s = [sun[0] / sun_len, sun[1] / sun_len, sun[2] / sun_len];
    let along = sat[0] * s[0] + sat[1] * s[1] + sat[2] * s[2];
    if along > 0.0 {
        return true; // on the day side
    }
    let perp = [sat[0] - along * s[0], sat[1] - along * s[1], sat[2] - along * s[2]];
    (perp[0] * perp[0] + perp[1] * perp[1] + perp[2] * perp[2]).sqrt() > EARTH_RADIUS_KM
}

/// Quick filter: can this orbit ever rise above `MIN_ELEVATION_DEG` here?
/// A satellite never passes over latitudes beyond its inclination (or
/// 180° − inclination if retrograde); from altitude h it's visible up to an
/// Earth-central angle away, which rules out most orbits for high latitudes
/// before any propagation.
pub fn can_ever_be_seen(sat: &Satellite, obs: Observer) -> bool {
    let (apogee, _) = sat.apogee_perigee_km();
    let r = EARTH_RADIUS_KM;
    let el = MIN_ELEVATION_DEG.to_radians();
    // Earth-central angle within which a satellite at the apogee clears the elevation mask.
    let reach = ((r / (r + apogee.max(1.0)) * el.cos()).acos() - el).to_degrees();
    let incl = sat.inclination_deg();
    let max_ground_lat = if incl > 90.0 { 180.0 - incl } else { incl };
    obs.lat_deg.abs() <= max_ground_lat + reach
}

/// Finds passes of one satellite over the next `hours`, stepping `step_secs`
/// at a time and refining rise and set to a few seconds.
pub fn find_passes(
    index: usize,
    sat: &Satellite,
    obs: Observer,
    start: &NaiveDateTime,
    hours: f64,
    step_secs: i64,
) -> Vec<Pass> {
    let elevation_at = |t: &NaiveDateTime| sat.state_at(t).map(|s| look_angles(obs, s.position_km, t));
    let end = *start + Duration::milliseconds((hours * 3_600_000.0) as i64);
    let mut passes = Vec::new();
    let mut prev: Option<(NaiveDateTime, f64)> = None;
    let mut current: Option<(NaiveDateTime, f64, f64, NaiveDateTime)> = None; // rise, rise az, max el, time of max
    let mut t = *start;

    while t <= end {
        let Some((az, el)) = elevation_at(&t) else {
            t += Duration::seconds(step_secs);
            continue;
        };
        let above = el >= MIN_ELEVATION_DEG;
        match (&mut current, above) {
            (None, true) => {
                // Refine the rise between the previous step and now.
                let rise = prev
                    .map(|(pt, _)| refine_crossing(&elevation_at, pt, t, true))
                    .unwrap_or(t);
                let rise_az = elevation_at(&rise).map(|(a, _)| a).unwrap_or(az);
                current = Some((rise, rise_az, el, t));
            }
            (Some((_, _, max_el, max_t)), true) => {
                if el > *max_el {
                    *max_el = el;
                    *max_t = t;
                }
            }
            (Some((rise, rise_az, max_el, max_t)), false) => {
                let set = prev.map(|(pt, _)| refine_crossing(&elevation_at, pt, t, false)).unwrap_or(t);
                let set_az = elevation_at(&set).map(|(a, _)| a).unwrap_or(az);
                // The highest sample can be well short of the true peak on
                // near-overhead passes, where elevation changes fast: refine.
                let (peak_t, peak_el) = refine_peak(&elevation_at, *max_t, step_secs);
                if peak_el > *max_el {
                    *max_el = peak_el;
                    *max_t = peak_t;
                }
                let visible = sat.state_at(max_t).is_some_and(|s| {
                    let sun = sun_position_km(max_t);
                    is_sunlit(s.position_km, sun) && look_angles(obs, sun, max_t).1 < DARK_SUN_ELEVATION_DEG
                });
                passes.push(Pass {
                    index,
                    rise: *rise,
                    set,
                    max_elevation_deg: *max_el,
                    rise_azimuth_deg: *rise_az,
                    set_azimuth_deg: set_az,
                    visible_to_eye: visible,
                });
                current = None;
            }
            (None, false) => {}
        }
        prev = Some((t, el));
        // Never jump past the end of the window: a satellite rising just
        // before the end would otherwise be skipped.
        let next = t + Duration::seconds(next_step(el, step_secs));
        t = if t < end && next > end { end } else { next };
    }
    // A pass still in progress when the window ends counts, ending there.
    if let Some((rise, rise_az, max_el, _)) = current {
        let set_az = elevation_at(&end).map(|(a, _)| a).unwrap_or(rise_az);
        passes.push(Pass {
            index,
            rise,
            set: end,
            max_elevation_deg: max_el,
            rise_azimuth_deg: rise_az,
            set_azimuth_deg: set_az,
            visible_to_eye: false,
        });
    }
    passes
}

/// Fastest a satellite's elevation can change while it's below the horizon,
/// with a wide safety margin (low orbits manage about 0.07°/s; higher ones less).
const MAX_ELEVATION_RATE_DEG_PER_S: f64 = 0.25;
const MAX_STEP_SECS: i64 = 600;

/// How far to jump to the next check. Far below the horizon a satellite can't
/// possibly reach the 10° mask within a minute, so skip ahead by the least
/// time it would need; near or above the horizon, use the normal step. This
/// cuts the work several-fold without missing passes (see tests).
fn next_step(elevation_deg: f64, step_secs: i64) -> i64 {
    if elevation_deg >= 0.0 {
        return step_secs;
    }
    let least_time_to_rise = (MIN_ELEVATION_DEG - elevation_deg) / MAX_ELEVATION_RATE_DEG_PER_S;
    (least_time_to_rise as i64).clamp(step_secs, MAX_STEP_SECS)
}

/// Ternary search for the highest elevation within one step either side of
/// `t` (elevation has a single peak there), to within about a second.
fn refine_peak(
    elevation_at: &impl Fn(&NaiveDateTime) -> Option<(f64, f64)>,
    t: NaiveDateTime,
    step_secs: i64,
) -> (NaiveDateTime, f64) {
    let el = |t: &NaiveDateTime| elevation_at(t).map(|(_, e)| e).unwrap_or(f64::MIN);
    let (mut a, mut b) = (t - Duration::seconds(step_secs), t + Duration::seconds(step_secs));
    while (b - a).num_milliseconds() > 1_000 {
        let third = (b - a) / 3;
        let (m1, m2) = (a + third, b - third);
        if el(&m1) < el(&m2) { a = m1 } else { b = m2 }
    }
    let mid = a + (b - a) / 2;
    (mid, el(&mid))
}

/// Binary search for when elevation crosses `MIN_ELEVATION_DEG` between `a`
/// (below if `rising`) and `b`, to within a couple of seconds.
fn refine_crossing(
    elevation_at: &impl Fn(&NaiveDateTime) -> Option<(f64, f64)>,
    mut a: NaiveDateTime,
    mut b: NaiveDateTime,
    rising: bool,
) -> NaiveDateTime {
    while (b - a).num_seconds() > 2 {
        let mid = a + (b - a) / 2;
        let above = elevation_at(&mid).is_some_and(|(_, el)| el >= MIN_ELEVATION_DEG);
        if above == rising { b = mid } else { a = mid }
    }
    if rising { b } else { a }
}

/// "NW", "E" etc. for an azimuth in degrees.
pub fn compass(azimuth_deg: f64) -> &'static str {
    const POINTS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    POINTS[((azimuth_deg.rem_euclid(360.0) + 22.5) / 45.0) as usize % 8]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap()
    }

    fn iss() -> Satellite {
        let json = r#"{"OBJECT_NAME":"ISS (ZARYA)","OBJECT_ID":"1998-067A","EPOCH":"2020-07-12T21:16:01.000416","MEAN_MOTION":15.49507896,"ECCENTRICITY":0.0001052,"INCLINATION":51.6455,"RA_OF_ASC_NODE":200.5097,"ARG_OF_PERICENTER":12.5927,"MEAN_ANOMALY":347.5352,"EPHEMERIS_TYPE":0,"CLASSIFICATION_TYPE":"U","NORAD_CAT_ID":25544,"ELEMENT_SET_NO":999,"REV_AT_EPOCH":23587,"BSTAR":0.0049,"MEAN_MOTION_DOT":0.00000406,"MEAN_MOTION_DDOT":0}"#;
        Satellite::new(serde_json::from_str(json).unwrap()).unwrap()
    }

    const LONDON: Observer = Observer { lat_deg: 51.5, lon_deg: -0.13 };

    #[test]
    fn point_straight_up_is_90_degrees() {
        let t = dt("2026-03-01 12:00:00");
        let site = observer_position(LONDON, &t);
        // "Up" is the geodetic normal (perpendicular to the ellipsoid).
        let (lat, lst) = (LONDON.lat_deg.to_radians(), LONDON.lon_deg.to_radians() + gmst_radians(&t));
        let up = [lat.cos() * lst.cos(), lat.cos() * lst.sin(), lat.sin()];
        let overhead = [site[0] + 400.0 * up[0], site[1] + 400.0 * up[1], site[2] + 400.0 * up[2]];
        assert!((look_angles(LONDON, overhead, &t).1 - 90.0).abs() < 1e-6);
    }

    #[test]
    fn compass_directions() {
        assert_eq!(compass(0.0), "N");
        assert_eq!(compass(44.0), "NE");
        assert_eq!(compass(270.0), "W");
        assert_eq!(compass(350.0), "N");
        assert_eq!(compass(-45.0), "NW");
    }

    #[test]
    fn sun_is_where_the_seasons_say() {
        // June solstice: Sun ~23.4° north of the equator; around noon UTC it's
        // high over London, at midnight below the horizon.
        let noon = dt("2026-06-21 12:00:00");
        let sun = sun_position_km(&noon);
        let r = (sun[0] * sun[0] + sun[1] * sun[1] + sun[2] * sun[2]).sqrt();
        let declination = (sun[2] / r).asin().to_degrees();
        assert!((declination - 23.4).abs() < 0.3, "declination {declination}");
        assert!((r / 149_597_870.7 - 1.016).abs() < 0.002, "distance {} AU", r / 149_597_870.7);
        let el_noon = look_angles(LONDON, sun, &noon).1;
        assert!((el_noon - 62.0).abs() < 1.5, "London noon Sun elevation {el_noon}");
        let midnight = dt("2026-06-21 00:00:00");
        assert!(look_angles(LONDON, sun_position_km(&midnight), &midnight).1 < 0.0);
    }

    #[test]
    fn earth_shadow() {
        let sun = [149_597_870.0, 0.0, 0.0];
        assert!(is_sunlit([7000.0, 0.0, 0.0], sun), "day side");
        assert!(!is_sunlit([-7000.0, 0.0, 0.0], sun), "directly behind Earth");
        assert!(is_sunlit([-7000.0, 7000.0, 0.0], sun), "behind but outside the shadow");
    }

    #[test]
    fn iss_passes_over_london_a_few_times_a_day() {
        let sat = iss();
        let passes = find_passes(0, &sat, LONDON, &sat.epoch(), 24.0, 30);
        assert!((2..=8).contains(&passes.len()), "{} passes", passes.len());
        for p in &passes {
            assert!(p.set > p.rise);
            assert!((1.0..15.0).contains(&p.duration_minutes()), "{} min", p.duration_minutes());
            assert!(p.max_elevation_deg >= MIN_ELEVATION_DEG && p.max_elevation_deg <= 90.0);
            // Refined crossings sit right on the 10° mask.
            let el = |t: &NaiveDateTime| look_angles(LONDON, sat.state_at(t).unwrap().position_km, t).1;
            assert!((el(&p.rise) - MIN_ELEVATION_DEG).abs() < 1.0, "rise el {}", el(&p.rise));
        }
    }

    /// Reference: plain scan every `step` seconds. Returns each pass's rise
    /// time and duration (a pass still up at the end is cut off there).
    fn exhaustive_passes(sat: &Satellite, obs: Observer, start: &NaiveDateTime, hours: f64, step: i64) -> Vec<(NaiveDateTime, i64)> {
        let mut out = Vec::new();
        let mut up_since: Option<NaiveDateTime> = None;
        let n = (hours * 3600.0 / step as f64) as i64;
        for k in 0..=n {
            let t = *start + Duration::seconds(k * step);
            let up = sat.state_at(&t).is_some_and(|s| look_angles(obs, s.position_km, &t).1 >= MIN_ELEVATION_DEG);
            match (up, up_since) {
                (true, None) => up_since = Some(t),
                (false, Some(r)) => {
                    out.push((r, (t - r).num_seconds()));
                    up_since = None;
                }
                _ => {}
            }
        }
        if let Some(r) = up_since {
            out.push((r, (*start + Duration::seconds(n * step) - r).num_seconds()));
        }
        out
    }

    #[test]
    fn adaptive_steps_miss_no_passes() {
        // Many orbits (LEO to GEO, all inclinations) and places: every pass a
        // 10-second scan finds that lasts at least 90 s must be found, including
        // passes cut off by the end of the window. (Grazing passes shorter than
        // the 1-minute step can be missed; they barely clear the 10° mask.)
        let base = sat_json_template();
        let mut checked = 0;
        for (i, (mm, incl)) in [(15.5, 51.6), (14.2, 98.0), (16.0, 28.5), (12.5, 65.0), (2.0, 55.0), (1.0027, 0.1), (15.0, 87.0), (13.8, 45.0)].into_iter().enumerate() {
            for (j, lat) in [-60.0, -20.0, 0.0, 35.0, 51.5, 70.0].into_iter().enumerate() {
                let json = base.replace("{mm}", &mm.to_string()).replace("{incl}", &incl.to_string()).replace("{raan}", &((i * 47 + j * 13) % 360).to_string());
                let sat = Satellite::new(serde_json::from_str(&json).unwrap()).unwrap();
                let obs = Observer { lat_deg: lat, lon_deg: (j as f64) * 50.0 - 120.0 };
                let ours = find_passes(0, &sat, obs, &sat.epoch(), 12.0, 60);
                for (rise, secs) in exhaustive_passes(&sat, obs, &sat.epoch(), 12.0, 10) {
                    if secs < 90 {
                        continue;
                    }
                    let found = ours.iter().any(|p| (p.rise - rise).num_seconds().abs() <= 15);
                    assert!(found, "missed {secs} s pass at {rise} (mean motion {mm}, incl {incl}, lat {lat})");
                    checked += 1;
                }
            }
        }
        assert!(checked > 20, "the sample should include plenty of passes ({checked})");
    }

    #[test]
    fn pass_rising_just_before_the_window_ends_is_kept() {
        // Regression: a big step used to jump past the end of the window.
        let json = sat_json_template().replace("{mm}", "15.5").replace("{incl}", "51.6").replace("{raan}", "0");
        let sat = Satellite::new(serde_json::from_str(&json).unwrap()).unwrap();
        let obs = Observer { lat_deg: 51.5, lon_deg: -0.13 };
        let all = find_passes(0, &sat, obs, &sat.epoch(), 24.0, 60);
        let first = all.first().expect("passes in 24 h");
        // End the window a minute after that pass rises.
        let hours = ((first.rise - sat.epoch()).num_seconds() + 60) as f64 / 3600.0;
        let cut = find_passes(0, &sat, obs, &sat.epoch(), hours, 60);
        assert_eq!(cut.len(), 1, "the cut-off pass should still be reported");
        assert!((cut[0].rise - first.rise).num_seconds().abs() <= 2);
    }

    fn sat_json_template() -> String {
        r#"{"OBJECT_NAME":"T","OBJECT_ID":"2020-001A","EPOCH":"2026-03-01T00:00:00.000000","MEAN_MOTION":{mm},"ECCENTRICITY":0.001,"INCLINATION":{incl},"RA_OF_ASC_NODE":{raan},"ARG_OF_PERICENTER":10.0,"MEAN_ANOMALY":20.0,"EPHEMERIS_TYPE":0,"CLASSIFICATION_TYPE":"U","NORAD_CAT_ID":1,"ELEMENT_SET_NO":999,"REV_AT_EPOCH":1,"BSTAR":0.0001,"MEAN_MOTION_DOT":0,"MEAN_MOTION_DDOT":0}"#.to_owned()
    }

    #[test]
    fn high_latitudes_rule_out_low_inclination_orbits() {
        let sat = iss(); // 51.6° inclination, ~420 km up: visible to roughly 65°
        assert!(can_ever_be_seen(&sat, LONDON));
        assert!(!can_ever_be_seen(&sat, Observer { lat_deg: 80.0, lon_deg: 0.0 }), "Svalbard");
        // The filter must never drop a satellite that actually has passes.
        let passes = find_passes(0, &sat, Observer { lat_deg: 60.0, lon_deg: 10.0 }, &sat.epoch(), 24.0, 30);
        assert!(!passes.is_empty() && can_ever_be_seen(&sat, Observer { lat_deg: 60.0, lon_deg: 10.0 }));
    }
}

#[cfg(test)]
mod crosscheck {
    use super::*;

    /// Reference passes from Skyfield (an established Python astronomy
    /// library) for the same ISS elements over London (51.5° N, 0.13° W),
    /// 10° mask, first 24 h after the element epoch: (rise, set, peak °).
    const SKYFIELD: [(&str, &str, f64); 5] = [
        ("2020-07-12 21:30:35", "2020-07-12 21:36:45", 33.6),
        ("2020-07-12 23:06:52", "2020-07-12 23:13:37", 86.0),
        ("2020-07-13 00:43:40", "2020-07-13 00:50:25", 82.9),
        ("2020-07-13 02:20:35", "2020-07-13 02:26:36", 30.6),
        ("2020-07-13 20:42:51", "2020-07-13 20:48:25", 24.1),
    ];

    #[test]
    fn iss_passes_match_skyfield() {
        let json = r#"{"OBJECT_NAME":"ISS (ZARYA)","OBJECT_ID":"1998-067A","EPOCH":"2020-07-12T21:16:01.000416","MEAN_MOTION":15.49507896,"ECCENTRICITY":0.0001052,"INCLINATION":51.6455,"RA_OF_ASC_NODE":200.5097,"ARG_OF_PERICENTER":12.5927,"MEAN_ANOMALY":347.5352,"EPHEMERIS_TYPE":0,"CLASSIFICATION_TYPE":"U","NORAD_CAT_ID":25544,"ELEMENT_SET_NO":999,"REV_AT_EPOCH":23587,"BSTAR":0.0049,"MEAN_MOTION_DOT":0.00000406,"MEAN_MOTION_DDOT":0}"#;
        let sat = Satellite::new(serde_json::from_str(json).unwrap()).unwrap();
        let ours = find_passes(0, &sat, Observer { lat_deg: 51.5, lon_deg: -0.13 }, &sat.epoch(), 24.0, 60);
        assert_eq!(ours.len(), SKYFIELD.len());
        let parse = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap();
        for (p, (rise, set, peak)) in ours.iter().zip(SKYFIELD) {
            let dr = (p.rise - parse(rise)).num_seconds().abs();
            let ds = (p.set - parse(set)).num_seconds().abs();
            assert!(dr <= 6 && ds <= 6, "rise off by {dr}s, set off by {ds}s");
            assert!((p.max_elevation_deg - peak).abs() < 0.5, "peak {:.1} vs {peak}", p.max_elevation_deg);
        }
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    /// cargo test bench_pass_search -- --ignored --nocapture
    #[test]
    #[ignore]
    fn bench_pass_search() {
        let base = r#"{"OBJECT_NAME":"T","OBJECT_ID":"2020-001A","EPOCH":"2026-03-01T00:00:00.000000","MEAN_MOTION":{mm},"ECCENTRICITY":0.001,"INCLINATION":{incl},"RA_OF_ASC_NODE":{raan},"ARG_OF_PERICENTER":10.0,"MEAN_ANOMALY":20.0,"EPHEMERIS_TYPE":0,"CLASSIFICATION_TYPE":"U","NORAD_CAT_ID":1,"ELEMENT_SET_NO":999,"REV_AT_EPOCH":1,"BSTAR":0.0001,"MEAN_MOTION_DOT":0,"MEAN_MOTION_DDOT":0}"#;
        let sats: Vec<Satellite> = (0..500)
            .map(|i| {
                let json = base.replace("{mm}", &format!("{}", 13.5 + (i % 20) as f64 * 0.12)).replace("{incl}", &format!("{}", (i * 7 % 100) as f64)).replace("{raan}", &format!("{}", i * 13 % 360));
                Satellite::new(serde_json::from_str(&json).unwrap()).unwrap()
            })
            .collect();
        let obs = Observer { lat_deg: 51.5, lon_deg: -0.13 };
        let t0 = std::time::Instant::now();
        let n: usize = sats.iter().map(|s| find_passes(0, s, obs, &s.epoch(), 12.0, 60).len()).sum();
        let per_sat = t0.elapsed().as_secs_f64() * 1000.0 / sats.len() as f64;
        println!("adaptive: {per_sat:.3} ms per satellite (12 h), {n} passes; 3,650 satellites = {:.2} s", per_sat * 3.65);
    }
}
