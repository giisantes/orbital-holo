//! "What's above me?": pick a location, then find which satellites pass over
//! it in the next few hours and which of those you can see by eye.
//!
//! The search is spread across frames under a small time budget, so it never
//! stalls the globe (important on the web, where it shares one core).

use std::sync::{Arc, Mutex};

use bevy::platform::time::Instant;
use bevy::prelude::*;
use chrono::Utc;

use crate::earth::EarthFrame;
use crate::orbit::{self, Category};
use crate::passes::{self, Observer, Pass};
use crate::satellites::Catalogue;

/// How far ahead to look, and how finely. One-minute steps catch every pass
/// that reaches 10°; rise and set are then refined to a few seconds.
pub const SEARCH_HOURS: f64 = 12.0;
const STEP_SECS: i64 = 60;
/// Work per frame: about a third of a 60 fps frame, so the globe stays smooth
/// while a search runs (a few seconds for all candidates on a phone).
const FRAME_BUDGET_MS: f64 = 6.0;

pub struct AboveMePlugin;

impl Plugin for AboveMePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AboveMe>()
            .init_resource::<GeoInbox>()
            .add_systems(Update, (receive_geolocation, run_search, place_marker, pulse_marker));
    }
}

#[derive(Resource)]
pub struct AboveMe {
    /// Values in the sidebar's latitude/longitude boxes.
    pub lat_input: f64,
    pub lon_input: f64,
    /// The location of the current or last search.
    pub observer: Option<Observer>,
    pub search: Option<Search>,
    pub results: Vec<Pass>,
    /// Pass shown in the "how to spot it" chart (skychart.rs).
    pub chart: Option<Pass>,
    /// List only passes you can see by eye (on by default: that's what most
    /// people are asking).
    pub visible_only: bool,
    /// Shown under the controls (e.g. location permission denied).
    pub message: Option<String>,
}

impl Default for AboveMe {
    fn default() -> Self {
        // Greenwich until the user picks somewhere.
        Self { lat_input: 51.48, lon_input: 0.0, observer: None, search: None, results: Vec::new(), chart: None, visible_only: true, message: None }
    }
}

impl AboveMe {
    /// Starts a new search from the latitude/longitude boxes.
    pub fn start(&mut self, catalogue: &Catalogue) {
        let observer = Observer { lat_deg: self.lat_input.clamp(-90.0, 90.0), lon_deg: self.lon_input.clamp(-180.0, 180.0) };
        // Skip the mega-constellations (thousands of near-identical satellites)
        // and anything whose orbit can never be seen from here.
        let candidates = catalogue
            .0
            .iter()
            .enumerate()
            .filter(|(_, s)| matches!(s.category, Category::Station | Category::Other))
            .filter(|(_, s)| passes::can_ever_be_seen(s, observer))
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        self.observer = Some(observer);
        self.results.clear();
        self.message = None;
        self.search = Some(Search { start: Utc::now().naive_utc(), candidates, next: 0, found: Vec::new() });
    }

    /// Fraction done, while a search is running.
    pub fn progress(&self) -> Option<f32> {
        self.search.as_ref().map(|s| s.next as f32 / s.candidates.len().max(1) as f32)
    }
}

pub struct Search {
    start: chrono::NaiveDateTime,
    candidates: Vec<usize>,
    next: usize,
    found: Vec<Pass>,
}

fn run_search(catalogue: Res<Catalogue>, mut state: ResMut<AboveMe>) {
    let Some(observer) = state.observer else { return };
    let Some(search) = state.search.as_mut() else { return };
    let started = Instant::now();
    while search.next < search.candidates.len() && started.elapsed().as_secs_f64() * 1000.0 < FRAME_BUDGET_MS {
        let i = search.candidates[search.next];
        if let Some(sat) = catalogue.0.get(i) {
            let start = search.start;
            search.found.extend(
                passes::find_passes(i, sat, observer, &start, SEARCH_HOURS, STEP_SECS)
                    .into_iter()
                    .filter(|p| !always_up(p, &start)),
            );
        }
        search.next += 1;
    }
    if search.next >= search.candidates.len() {
        let mut found = std::mem::take(&mut search.found);
        found.sort_by_key(|p| p.rise);
        state.results = found;
        state.search = None;
    }
}

/// A "you are here" pin at the chosen location, fixed to the turning Earth:
/// a ring flat on the ground, a stalk and a head. Amber, so it can't be
/// mistaken for a satellite dot (white) or an orbit (cyan).
#[derive(Component)]
struct LocationMarker;

/// The ground ring, which pulses gently.
#[derive(Component)]
struct MarkerRing;

const MARKER_COLOUR: Color = Color::srgb(1.0, 0.6, 0.1);

fn place_marker(
    mut commands: Commands,
    state: Res<AboveMe>,
    earth: Query<Entity, With<EarthFrame>>,
    mut marker: Query<&mut Transform, With<LocationMarker>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if !state.is_changed() {
        return;
    }
    let Some(obs) = state.observer else { return };
    let radius = (orbit::EARTH_RADIUS_KM / orbit::KM_PER_UNIT) as f32 * 1.002;
    let at = Vec3::from(orbit::lat_lon_to_render(obs.lat_deg, obs.lon_deg, radius));
    let pose = marker_pose(at);
    if let Ok(mut tf) = marker.single_mut() {
        *tf = pose;
        return;
    }
    let Ok(earth) = earth.single() else { return };
    let material = materials.add(StandardMaterial { base_color: MARKER_COLOUR, unlit: true, ..default() });
    let marker = commands
        .spawn((LocationMarker, pose, Visibility::default()))
        .with_children(|pin| {
            pin.spawn((
                MarkerRing,
                Mesh3d(meshes.add(Torus::new(0.2, 0.24))),
                MeshMaterial3d(material.clone()),
            ));
            pin.spawn((
                Mesh3d(meshes.add(Cylinder::new(0.022, 0.5))),
                MeshMaterial3d(material.clone()),
                Transform::from_xyz(0.0, 0.25, 0.0),
            ));
            pin.spawn((
                Mesh3d(meshes.add(Sphere::new(0.09).mesh().ico(2).unwrap())),
                MeshMaterial3d(material),
                Transform::from_xyz(0.0, 0.5, 0.0),
            ));
        })
        .id();
    commands.entity(earth).add_child(marker);
}

/// Stands the pin up on the surface: its local Y axis points straight out.
fn marker_pose(surface_point: Vec3) -> Transform {
    Transform::from_translation(surface_point)
        .with_rotation(Quat::from_rotation_arc(Vec3::Y, surface_point.normalize()))
}

fn pulse_marker(time: Res<Time>, mut rings: Query<&mut Transform, With<MarkerRing>>) {
    let scale = 1.0 + 0.35 * (time.elapsed_secs() * 2.5).sin().abs();
    for mut ring in &mut rings {
        ring.scale = Vec3::new(scale, 1.0, scale);
    }
}

/// Geostationary and other very high satellites can sit above the horizon for
/// the whole search: that's not a pass you can go out and watch, so it's left
/// out of the list (it would otherwise swamp it).
pub fn always_up(pass: &Pass, start: &chrono::NaiveDateTime) -> bool {
    pass.rise <= *start + chrono::Duration::seconds(STEP_SECS)
        && pass.duration_minutes() >= SEARCH_HOURS * 60.0 - 2.0 * STEP_SECS as f64 / 60.0
}

/// A pass worth going outside for without a telescope: sunlit against a dark
/// sky, and short, because only low-orbit satellites (which cross the sky in
/// minutes) are bright enough to see by eye. Hour-long passes are high-orbit
/// objects far too faint to spot.
pub fn easy_to_see(pass: &Pass) -> bool {
    pass.visible_to_eye && pass.duration_minutes() <= MAX_NAKED_EYE_PASS_MINUTES
}

const MAX_NAKED_EYE_PASS_MINUTES: f64 = 25.0;

/// "in 2 h 14 min", "in 9 min", "now".
pub fn format_until(minutes: i64) -> String {
    match minutes {
        m if m <= 0 => "now".to_owned(),
        m if m < 60 => format!("in {m} min"),
        m => format!("in {} h {} min", m / 60, m % 60),
    }
}

// --- Browser geolocation (web only) ---------------------------------------

/// Results from the browser's location prompt land here.
#[derive(Resource, Default, Clone)]
pub struct GeoInbox(Arc<Mutex<Option<Result<(f64, f64), String>>>>);

/// Whether "Use my location" can be offered (the desktop app has no GPS).
pub const GEOLOCATION_AVAILABLE: bool = cfg!(target_arch = "wasm32");

/// Asks the browser for the user's location; the answer arrives later via
/// [`GeoInbox`]. The browser shows its own permission prompt.
pub fn request_geolocation(inbox: &GeoInbox) {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::{JsCast, JsValue, closure::Closure};
        // The typed position classes are "unstable" in web-sys, so read the
        // plain JS object instead: position.coords.latitude / .longitude.
        let get = |obj: &JsValue, key: &str| js_sys::Reflect::get(obj, &JsValue::from_str(key)).ok();
        let ok_slot = inbox.0.clone();
        let err_slot = inbox.0.clone();
        let on_ok = Closure::<dyn FnMut(JsValue)>::new(move |pos: JsValue| {
            let coords = get(&pos, "coords");
            let num = |k| coords.as_ref().and_then(|c| get(c, k)).and_then(|v| v.as_f64());
            *ok_slot.lock().unwrap() = Some(match (num("latitude"), num("longitude")) {
                (Some(lat), Some(lon)) => Ok((lat, lon)),
                _ => Err("the browser gave an unreadable location".to_owned()),
            });
        });
        let on_err = Closure::<dyn FnMut(JsValue)>::new(move |e: JsValue| {
            let msg = get(&e, "message").and_then(|m| m.as_string()).unwrap_or_else(|| "unknown error".to_owned());
            *err_slot.lock().unwrap() = Some(Err(msg));
        });
        let result = web_sys::window()
            .ok_or("no browser window")
            .and_then(|w| w.navigator().geolocation().map_err(|_| "location isn't available in this browser"))
            .and_then(|g| {
                g.get_current_position_with_error_callback(on_ok.as_ref().unchecked_ref(), Some(on_err.as_ref().unchecked_ref()))
                    .map_err(|_| "couldn't ask for your location")
            });
        if let Err(e) = result {
            *inbox.0.lock().unwrap() = Some(Err(e.to_owned()));
        }
        // The browser calls these later; keep them alive for the page's lifetime.
        on_ok.forget();
        on_err.forget();
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        *inbox.0.lock().unwrap() = Some(Err("location lookup is only available on the website".to_owned()));
    }
}

/// When the browser answers: fill in the boxes and start a search.
fn receive_geolocation(inbox: Res<GeoInbox>, catalogue: Res<Catalogue>, mut state: ResMut<AboveMe>) {
    let Some(answer) = inbox.0.lock().unwrap().take() else { return };
    match answer {
        Ok((lat, lon)) => {
            // Round to ~1 km: plenty for passes, and the exact spot isn't kept.
            state.lat_input = (lat * 100.0).round() / 100.0;
            state.lon_input = (lon * 100.0).round() / 100.0;
            state.start(&catalogue);
        }
        Err(e) => state.message = Some(format!("Couldn't get your location: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_short_sunlit_passes_count_as_easy_to_see() {
        let t = chrono::NaiveDate::from_ymd_opt(2026, 12, 18).unwrap().and_hms_opt(18, 0, 0).unwrap();
        let pass = |minutes, visible_to_eye| Pass {
            index: 0,
            rise: t,
            set: t + chrono::Duration::minutes(minutes),
            max_elevation_deg: 60.0,
            rise_azimuth_deg: 0.0,
            set_azimuth_deg: 180.0,
            visible_to_eye,
        };
        assert!(easy_to_see(&pass(6, true)));
        assert!(!easy_to_see(&pass(6, false)));
        assert!(!easy_to_see(&pass(300, true)), "high orbit: too faint");
    }

    #[test]
    fn pin_points_away_from_the_earth() {
        let at = Vec3::new(1.0, 2.0, -3.0);
        let up = marker_pose(at).rotation * Vec3::Y;
        assert!(up.dot(at.normalize()) > 0.9999);
    }

    #[test]
    fn time_until_reads_naturally() {
        assert_eq!(format_until(-3), "now");
        assert_eq!(format_until(9), "in 9 min");
        assert_eq!(format_until(134), "in 2 h 14 min");
    }

    #[test]
    fn search_spread_over_frames_matches_a_direct_search() {
        let json = r#"[{"OBJECT_NAME":"ISS (ZARYA)","OBJECT_ID":"1998-067A","EPOCH":"EPOCH_NOW","MEAN_MOTION":15.49507896,"ECCENTRICITY":0.0001052,"INCLINATION":51.6455,"RA_OF_ASC_NODE":200.5097,"ARG_OF_PERICENTER":12.5927,"MEAN_ANOMALY":347.5352,"EPHEMERIS_TYPE":0,"CLASSIFICATION_TYPE":"U","NORAD_CAT_ID":25544,"ELEMENT_SET_NO":999,"REV_AT_EPOCH":23587,"BSTAR":0.0001,"MEAN_MOTION_DOT":0.00000406,"MEAN_MOTION_DDOT":0}]"#
            .replace("EPOCH_NOW", &Utc::now().naive_utc().format("%Y-%m-%dT%H:%M:%S%.6f").to_string());
        let sats = crate::source::parse_gp(json.as_bytes()).unwrap();
        let catalogue = Catalogue(Arc::new(sats));
        let mut state = AboveMe { lat_input: 51.5, lon_input: -0.13, ..default() };
        state.start(&catalogue);
        assert_eq!(state.progress(), Some(0.0));
        let start = state.search.as_ref().unwrap().start;
        let observer = state.observer.unwrap();
        // Same passes as computing them in one go (a 12 h window can have none:
        // passes over one place come in clusters).
        let expected: Vec<_> = passes::find_passes(0, &catalogue.0[0], observer, &start, SEARCH_HOURS, STEP_SECS)
            .into_iter()
            .filter(|p| !always_up(p, &start))
            .collect();

        let mut app = App::new();
        app.insert_resource(catalogue).insert_resource(state).add_systems(Update, run_search);
        for _ in 0..1000 {
            app.update();
            if app.world().resource::<AboveMe>().search.is_none() {
                break;
            }
        }
        let state = app.world().resource::<AboveMe>();
        assert!(state.search.is_none(), "search should finish");
        assert_eq!(state.results, expected);
        assert!(state.results.windows(2).all(|w| w[0].rise <= w[1].rise), "sorted by time");
    }
}
