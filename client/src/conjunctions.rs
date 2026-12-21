//! Close approaches: which other objects come near the selected one over the
//! next day, when, and by how much.
//!
//! This is a screening tool, not a collision warning. Public orbital data is
//! good to about a kilometre when fresh and worse with age (see advanced.rs),
//! so every miss distance is shown with that error next to it, and an approach
//! closer than the error is labelled as one the data can't resolve.
//!
//! The search runs a little each frame, like the pass search, so the globe
//! never stalls.

use bevy::platform::time::Instant;
use bevy::prelude::*;
use chrono::{Duration, NaiveDateTime, Utc};

use crate::advanced;
use crate::orbit::Satellite;
use crate::satellites::Catalogue;

/// How far ahead to look.
pub const SEARCH_HOURS: f64 = 24.0;
/// Approaches wider than this aren't listed.
pub const THRESHOLD_KM: f64 = 100.0;
/// Inside this distance the pair is followed in small steps.
const FINE_ZONE_KM: f64 = 400.0;
const FINE_STEP_SECS: f64 = 10.0;
/// No two Earth satellites close on each other faster than this (twice the
/// escape speed at the surface), so a pair `d` km apart can't be inside the
/// fine zone sooner than (d - zone) / this.
const MAX_CLOSING_KMS: f64 = 22.5;
const MAX_STEP_SECS: f64 = 900.0;
/// Slower than this relative to each other, two objects are flying together
/// (docked, or one formation), not passing.
pub const TOGETHER_KMS: f64 = 0.05;
const FRAME_BUDGET_MS: f64 = 6.0;
/// The list keeps the closest few.
const MAX_RESULTS: usize = 25;

pub struct ConjunctionsPlugin;

impl Plugin for ConjunctionsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Conjunctions>().add_systems(Update, run_search);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Approach {
    /// Index of the other object in the catalogue.
    pub index: usize,
    pub time: NaiveDateTime,
    pub miss_km: f64,
    pub relative_speed_kms: f64,
    /// Rough combined 1-sigma position error of the two objects at that time.
    pub sigma_km: f64,
}

impl Approach {
    /// The miss distance is smaller than the error on it.
    pub fn unresolved(&self) -> bool {
        self.miss_km < self.sigma_km
    }

    pub fn flying_together(&self) -> bool {
        self.relative_speed_kms < TOGETHER_KMS
    }
}

/// Can the two orbits ever be within `margin_km`? Compares the altitude bands
/// (perigee to apogee) they sweep; most of the catalogue is ruled out here
/// before any propagation.
pub fn shells_overlap(a: &Satellite, b: &Satellite, margin_km: f64) -> bool {
    let (a_hi, a_lo) = a.apogee_perigee_km();
    let (b_hi, b_lo) = b.apogee_perigee_km();
    a_lo - margin_km <= b_hi && b_lo - margin_km <= a_hi
}

/// Distance (km), rate of change of half its square (km^2/s; negative while
/// closing) and relative speed (km/s) at `t`.
fn relative(a: &Satellite, b: &Satellite, t: &NaiveDateTime) -> Option<(f64, f64, f64)> {
    let (sa, sb) = (a.state_at(t)?, b.state_at(t)?);
    let r: [f64; 3] = std::array::from_fn(|i| sb.position_km[i] - sa.position_km[i]);
    let v: [f64; 3] = std::array::from_fn(|i| sb.velocity_kms[i] - sa.velocity_kms[i]);
    let dot = |x: &[f64; 3], y: &[f64; 3]| x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
    Some((dot(&r, &r).sqrt(), dot(&r, &v), dot(&v, &v).sqrt()))
}

/// The closest approach of `other` to `target` within `hours` of `start`, if
/// it comes within [`THRESHOLD_KM`].
///
/// Far apart, the pair is skipped ahead by the least time they would need to
/// get near. Close in, it is stepped finely until the distance stops falling
/// and starts rising; that turning point is then pinned down by bisection.
pub fn closest_approach(
    target: &Satellite,
    other: &Satellite,
    index: usize,
    start: &NaiveDateTime,
    hours: f64,
) -> Option<Approach> {
    let at = |secs: f64| *start + Duration::milliseconds((secs * 1000.0) as i64);
    let end = hours * 3600.0;
    let mut best: Option<(f64, f64, f64)> = None; // seconds, miss, relative speed
    let mut keep = |secs: f64, miss: f64, speed: f64| {
        if miss <= THRESHOLD_KM && best.is_none_or(|(_, b, _)| miss < b) {
            best = Some((secs, miss, speed));
        }
    };
    let mut prev: Option<(f64, f64)> = None; // seconds, closing rate at the last fine step
    let mut secs = 0.0;
    while secs <= end {
        let Some((dist, rate, speed)) = relative(target, other, &at(secs)) else {
            prev = None;
            secs += 60.0;
            continue;
        };
        if dist > FINE_ZONE_KM {
            prev = None;
            secs += ((dist - FINE_ZONE_KM) / MAX_CLOSING_KMS).clamp(FINE_STEP_SECS, MAX_STEP_SECS);
            continue;
        }
        match prev {
            // Was closing, now opening: the minimum is between the two steps.
            Some((before, rate_before)) if rate_before < 0.0 && rate >= 0.0 => {
                let (mut a, mut b) = (before, secs);
                while b - a > 0.01 {
                    let mid = (a + b) / 2.0;
                    match relative(target, other, &at(mid)) {
                        Some((_, r, _)) if r < 0.0 => a = mid,
                        _ => b = mid,
                    }
                }
                if let Some((miss, _, speed)) = relative(target, other, &at(b)) {
                    keep(b, miss, speed);
                }
            }
            // Already near and drifting apart when the window opens.
            None if secs == 0.0 && rate >= 0.0 => keep(secs, dist, speed),
            _ => {}
        }
        prev = Some((secs, rate));
        secs += FINE_STEP_SECS;
    }
    // Still closing when the window shuts: report where it had got to.
    if let Some((last, rate)) = prev
        && rate < 0.0
        && let Some((dist, _, speed)) = relative(target, other, &at(last))
    {
        keep(last, dist, speed);
    }
    best.map(|(secs, miss_km, relative_speed_kms)| {
        let time = at(secs);
        let sigma = |sat: &Satellite| {
            advanced::position_uncertainty_km(sat.apogee_perigee_km().1, advanced::age_days(sat, &time))
        };
        let sigma_km = (sigma(target).powi(2) + sigma(other).powi(2)).sqrt();
        Approach { index, time, miss_km, relative_speed_kms, sigma_km }
    })
}

/// "12.4 km ± 6 km" with a warning when the data can't resolve it.
pub fn describe(a: &Approach) -> String {
    let miss = if a.miss_km < 10.0 { format!("{:.1} km", a.miss_km) } else { format!("{:.0} km", a.miss_km) };
    let note = if a.flying_together() {
        " · flying together"
    } else if a.unresolved() {
        " · closer than the data can tell"
    } else {
        ""
    };
    format!("{miss} ± {:.0} km · {:.1} km/s{note}", a.sigma_km, a.relative_speed_kms)
}

#[derive(Resource, Default)]
pub struct Conjunctions {
    /// The object the results (or running search) are for.
    pub target: Option<usize>,
    pub search: Option<Search>,
    /// Closest first.
    pub results: Vec<Approach>,
    /// How many objects were worth checking in the last search.
    pub checked: usize,
}

pub struct Search {
    start: NaiveDateTime,
    candidates: Vec<usize>,
    next: usize,
    found: Vec<Approach>,
}

impl Conjunctions {
    /// Starts a search around catalogue entry `target`.
    pub fn start(&mut self, target: usize, catalogue: &Catalogue) {
        let Some(sat) = catalogue.0.get(target) else { return };
        let candidates: Vec<usize> = catalogue
            .0
            .iter()
            .enumerate()
            .filter(|&(i, other)| i != target && shells_overlap(sat, other, THRESHOLD_KM))
            .map(|(i, _)| i)
            .collect();
        self.target = Some(target);
        self.results.clear();
        self.checked = candidates.len();
        self.search = Some(Search { start: Utc::now().naive_utc(), candidates, next: 0, found: Vec::new() });
    }

    /// Fraction done, while a search is running.
    pub fn progress(&self) -> Option<f32> {
        self.search.as_ref().map(|s| s.next as f32 / s.candidates.len().max(1) as f32)
    }

    /// Results and progress only apply to the object they were started for.
    pub fn is_for(&self, index: usize) -> bool {
        self.target == Some(index)
    }
}

fn run_search(catalogue: Res<Catalogue>, mut state: ResMut<Conjunctions>) {
    let Some(target) = state.target.and_then(|i| catalogue.0.get(i)) else {
        // The catalogue was reloaded under us: nothing sensible to continue.
        if state.search.is_some() {
            state.search = None;
        }
        return;
    };
    let Some(search) = state.search.as_mut() else { return };
    let started = Instant::now();
    while search.next < search.candidates.len() && started.elapsed().as_secs_f64() * 1000.0 < FRAME_BUDGET_MS {
        let i = search.candidates[search.next];
        if let Some(other) = catalogue.0.get(i) {
            search.found.extend(closest_approach(target, other, i, &search.start, SEARCH_HOURS));
        }
        search.next += 1;
    }
    if search.next >= search.candidates.len() {
        let mut found = std::mem::take(&mut search.found);
        found.sort_by(|a, b| a.miss_km.total_cmp(&b.miss_km));
        found.truncate(MAX_RESULTS);
        state.results = found;
        state.search = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const EPOCH: &str = "2026-03-01T00:00:00.000000";

    fn sat(mean_motion: f64, incl: f64, raan: f64, mean_anomaly: f64) -> Satellite {
        let json = format!(
            r#"{{"OBJECT_NAME":"T","OBJECT_ID":"2020-001A","EPOCH":"{EPOCH}","MEAN_MOTION":{mean_motion},"ECCENTRICITY":0.0005,"INCLINATION":{incl},"RA_OF_ASC_NODE":{raan},"ARG_OF_PERICENTER":0.0,"MEAN_ANOMALY":{mean_anomaly},"EPHEMERIS_TYPE":0,"CLASSIFICATION_TYPE":"U","NORAD_CAT_ID":1,"ELEMENT_SET_NO":999,"REV_AT_EPOCH":1,"BSTAR":0.0,"MEAN_MOTION_DOT":0,"MEAN_MOTION_DDOT":0}}"#
        );
        Satellite::new(serde_json::from_str(&json).unwrap()).unwrap()
    }

    fn epoch() -> NaiveDateTime {
        NaiveDateTime::parse_from_str(EPOCH, "%Y-%m-%dT%H:%M:%S%.f").unwrap()
    }

    /// Reference: the smallest distance on a plain one-second scan.
    fn brute_force(a: &Satellite, b: &Satellite, start: &NaiveDateTime, hours: f64) -> (f64, f64) {
        let mut best = (0.0, f64::MAX);
        for s in 0..=(hours * 3600.0) as i64 {
            let t = *start + Duration::seconds(s);
            let d = relative(a, b, &t).unwrap().0;
            if d < best.1 {
                best = (s as f64, d);
            }
        }
        best
    }

    #[test]
    fn altitude_bands_rule_out_most_pairs() {
        let (leo, also_leo, geo) = (sat(15.5, 51.6, 0.0, 0.0), sat(15.4, 98.0, 90.0, 0.0), sat(1.0027, 0.1, 0.0, 0.0));
        assert!(shells_overlap(&leo, &also_leo, THRESHOLD_KM));
        assert!(!shells_overlap(&leo, &geo, THRESHOLD_KM));
        assert!(shells_overlap(&leo, &leo, 0.0));
    }

    /// Phasings of a crossing orbit that bring it anywhere near the target
    /// within `hours`, found with a coarse 20-second scan (which can be off
    /// by up to ~150 km at crossing speeds, hence the wide net).
    fn near_phasings(target: &Satellite, hours: f64) -> Vec<Satellite> {
        (0..720)
            .map(|k| sat(15.5, 97.5, 40.0, k as f64 * 0.5))
            .filter(|other| {
                (0..=(hours * 180.0) as i64)
                    .filter_map(|s| relative(target, other, &(epoch() + Duration::seconds(s * 20))))
                    .any(|(d, _, _)| d < 300.0)
            })
            .collect()
    }

    #[test]
    fn crossing_orbits_match_a_one_second_scan() {
        // Same altitude, different planes: the two cross twice an orbit, and
        // how near they come depends on timing. For every phasing that comes
        // anywhere near, the result must agree with a brute-force scan: same
        // time and distance under the threshold, nothing reported above it.
        let target = sat(15.5, 51.6, 0.0, 0.0);
        let hours = 1.7;
        let (mut hits, mut misses) = (0, 0);
        for other in near_phasings(&target, hours) {
            let (secs, miss) = brute_force(&target, &other, &epoch(), hours);
            let ours = closest_approach(&target, &other, 7, &epoch(), hours);
            if miss <= THRESHOLD_KM - 1.0 {
                let ours = ours.unwrap_or_else(|| panic!("missed a {miss:.1} km approach"));
                // Bisection lands between whole seconds, so it is never meaningfully worse.
                assert!(ours.miss_km <= miss + 0.01 && miss - ours.miss_km < 8.0, "miss {} vs {miss}", ours.miss_km);
                let ours_secs = (ours.time - epoch()).num_milliseconds() as f64 / 1000.0;
                assert!((ours_secs - secs).abs() <= 1.0, "time {ours_secs} vs {secs}");
                assert!(ours.relative_speed_kms > 5.0, "crossing planes means a fast pass");
                assert_eq!(ours.index, 7);
                hits += 1;
            } else if miss > THRESHOLD_KM + 1.0 {
                assert!(ours.is_none(), "reported {ours:?} but the true minimum is {miss:.1} km");
                misses += 1;
            }
        }
        assert!(hits >= 3 && misses >= 1, "the sample should include both kinds ({hits} hits, {misses} misses)");
    }

    #[test]
    fn objects_in_the_same_orbit_are_flying_together() {
        // 0.01 degrees behind on the same orbit: about 1.2 km, no relative motion.
        let (lead, follow) = (sat(15.5, 51.6, 0.0, 10.0), sat(15.5, 51.6, 0.0, 9.99));
        let a = closest_approach(&lead, &follow, 0, &epoch(), 2.0).expect("always near");
        assert!(a.miss_km < 3.0 && a.flying_together(), "{a:?}");
        assert!(describe(&a).ends_with("flying together"));
    }

    #[test]
    fn far_apart_orbits_have_no_approach() {
        // Same plane, opposite sides of the Earth, same period: never near.
        let (a, b) = (sat(15.5, 51.6, 0.0, 0.0), sat(15.5, 51.6, 0.0, 180.0));
        assert!(closest_approach(&a, &b, 0, &epoch(), 6.0).is_none());
    }

    #[test]
    fn description_flags_what_the_data_cannot_resolve() {
        let near = Approach { index: 0, time: epoch(), miss_km: 0.8, relative_speed_kms: 14.2, sigma_km: 4.0 };
        assert_eq!(describe(&near), "0.8 km ± 4 km · 14.2 km/s · closer than the data can tell");
        let clear = Approach { miss_km: 62.0, ..near.clone() };
        assert_eq!(describe(&clear), "62 km ± 4 km · 14.2 km/s");
        assert!(near.unresolved() && !clear.unresolved());
    }

    #[test]
    fn error_grows_with_how_far_ahead_the_approach_is() {
        let (lead, follow) = (sat(15.5, 51.6, 0.0, 10.0), sat(15.5, 51.6, 0.0, 9.99));
        let soon = closest_approach(&lead, &follow, 0, &epoch(), 1.0).unwrap();
        let later = closest_approach(&lead, &follow, 0, &(epoch() + Duration::days(5)), 1.0).unwrap();
        assert!(later.sigma_km > soon.sigma_km + 5.0, "{} vs {}", later.sigma_km, soon.sigma_km);
    }

    #[test]
    fn search_spread_over_frames_finds_the_same_as_a_direct_one() {
        // Epochs at "now", because the search starts from the current time.
        let now = Utc::now().naive_utc().format("%Y-%m-%dT%H:%M:%S%.6f").to_string();
        let make = |mm: f64, incl: f64, raan: f64, ma: f64| {
            let json = format!(
                r#"{{"OBJECT_NAME":"T","OBJECT_ID":"2020-001A","EPOCH":"{now}","MEAN_MOTION":{mm},"ECCENTRICITY":0.0005,"INCLINATION":{incl},"RA_OF_ASC_NODE":{raan},"ARG_OF_PERICENTER":0.0,"MEAN_ANOMALY":{ma},"EPHEMERIS_TYPE":0,"CLASSIFICATION_TYPE":"U","NORAD_CAT_ID":1,"ELEMENT_SET_NO":999,"REV_AT_EPOCH":1,"BSTAR":0.0,"MEAN_MOTION_DOT":0,"MEAN_MOTION_DDOT":0}}"#
            );
            Satellite::new(serde_json::from_str(&json).unwrap()).unwrap()
        };
        let mut sats = vec![make(15.5, 51.6, 0.0, 0.0), make(1.0027, 0.1, 0.0, 0.0), make(15.5, 51.6, 0.0, 359.99)];
        sats.extend((0..12).map(|k| make(15.5, 97.5, 40.0, k as f64 * 30.0 + 0.3)));
        let catalogue = Catalogue(Arc::new(sats));
        let mut state = Conjunctions::default();
        state.start(0, &catalogue);
        assert_eq!(state.checked, 13, "the geostationary object is ruled out by altitude");
        assert_eq!(state.progress(), Some(0.0));
        let start = state.search.as_ref().unwrap().start;
        let mut expected: Vec<Approach> = (1..catalogue.0.len())
            .filter(|&i| shells_overlap(&catalogue.0[0], &catalogue.0[i], THRESHOLD_KM))
            .filter_map(|i| closest_approach(&catalogue.0[0], &catalogue.0[i], i, &start, SEARCH_HOURS))
            .collect();
        expected.sort_by(|a, b| a.miss_km.total_cmp(&b.miss_km));

        let mut app = App::new();
        app.insert_resource(catalogue).insert_resource(state).add_systems(Update, run_search);
        for _ in 0..5000 {
            app.update();
            if app.world().resource::<Conjunctions>().search.is_none() {
                break;
            }
        }
        let state = app.world().resource::<Conjunctions>();
        assert!(state.search.is_none(), "search should finish");
        assert_eq!(state.results, expected);
        assert!(state.results.first().is_some_and(|a| a.index == 2 && a.flying_together()), "the companion comes first");
        assert!(state.is_for(0) && !state.is_for(1));
    }

    /// cargo test bench_conjunctions -- --ignored --nocapture
    #[test]
    #[ignore]
    fn bench_conjunctions() {
        let target = sat(15.5, 51.6, 0.0, 0.0);
        let others: Vec<Satellite> = (0..300)
            .map(|i| sat(14.0 + (i % 30) as f64 * 0.06, (i * 7 % 100) as f64, (i * 13 % 360) as f64, (i * 29 % 360) as f64))
            .collect();
        let t0 = std::time::Instant::now();
        let n = others.iter().filter(|o| shells_overlap(&target, o, THRESHOLD_KM)).count();
        let found = others
            .iter()
            .filter(|o| shells_overlap(&target, o, THRESHOLD_KM))
            .filter_map(|o| closest_approach(&target, o, 0, &epoch(), SEARCH_HOURS))
            .count();
        let per = t0.elapsed().as_secs_f64() * 1000.0 / n.max(1) as f64;
        println!("{per:.2} ms per candidate over 24 h ({n} candidates, {found} approaches); 8,000 candidates = {:.0} s", per * 8.0);
    }
}
