//! Satellite rendering using "slices + extrapolate": each frame, SGP4 is re-run
//! for a slice of the satellites (every satellite every `SWEEP_FRAMES` frames,
//! in parallel on desktop, on one core on the web), and in between every dot
//! is moved along its velocity from its own last update. That keeps every
//! frame equally cheap.
//!
//! Each satellite's look comes from its `Category`: stations are large, cyan
//! (#00FFFF) and have their orbit drawn; Starlink (`S`) and other
//! mega-constellations (`C`) are hidden until toggled; `H` hides every
//! satellite at once.

use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use bevy_egui::input::egui_wants_any_keyboard_input;
use chrono::Utc;

use crate::catalog::Satcat;
use crate::source::{self, DataSource, LoadResult};
use crate::orbit::{self, Category, Satellite, State};

pub const ORBIT_PATH_SAMPLES: usize = 180;
pub const ORBIT_PATH_REFRESH_SECS: f32 = 10.0;

// Moderate emissive values keep their colour under bloom; very bright
// values get tone-mapped towards white (the grey look in the first build).
// #00FFFF, scaled above 1.0 so the station dots glow under bloom.
const STATION_COLOUR: LinearRgba = LinearRgba::rgb(0.0, 2.0, 2.0);
const OTHER_COLOUR: LinearRgba = LinearRgba::rgb(1.2, 0.85, 0.15);
const MEGA_COLOUR: LinearRgba = LinearRgba::rgb(0.15, 0.35, 0.5);
/// Debris: dim rust red, so it reads as junk rather than working satellites.
const DEBRIS_COLOUR: LinearRgba = LinearRgba::rgb(0.55, 0.16, 0.08);
const STATION_PATH_COLOUR: Color = Color::srgba(0.0, 1.0, 1.0, 0.6);

pub struct SatellitesPlugin {
    source: DataSource,
}

impl SatellitesPlugin {
    pub fn new(source: DataSource) -> Self {
        Self { source }
    }
}

impl Plugin for SatellitesPlugin {
    fn build(&self, app: &mut App) {
        // Start empty; `install_data` swaps in the real data when it arrives.
        app.insert_resource(Catalogue(Arc::new(Vec::new())))
            .insert_resource(SatcatIndex(Arc::new(Satcat::default())))
            .insert_resource(Snapshot::default())
            .insert_resource(LoadStatus::Loading)
            .insert_resource(Inbox::default())
            .insert_resource(Source(self.source.clone()))
            .insert_resource(ViewFilter::default())
            .insert_resource(OrbitPaths::default())
            .add_systems(Startup, start_loading)
            .add_systems(
                Update,
                (
                    install_data,
                    // Don't toggle layers while the user is typing in the sidebar.
                    toggle_filter.run_if(not(egui_wants_any_keyboard_input)),
                    refresh_snapshot,
                    move_dots,
                    refresh_orbit_paths,
                    draw_orbit_paths,
                )
                    .chain(),
            );
    }
}

#[derive(Resource)]
pub struct Catalogue(pub Arc<Vec<Satellite>>);

/// Launch/owner/type details by NORAD ID.
#[derive(Resource)]
pub struct SatcatIndex(pub Arc<Satcat>);

/// Where the data comes from (set once at startup).
#[derive(Resource)]
struct Source(DataSource);

/// Background loads drop their result here; `install_data` picks it up.
#[derive(Resource, Default, Clone)]
struct Inbox(Arc<Mutex<Option<LoadResult>>>);

/// Shown to the user while loading, or if loading fails.
#[derive(Resource, Debug, PartialEq)]
pub enum LoadStatus {
    Loading,
    Ready { warning: Option<String> },
    Failed(String),
}

/// Latest SGP4 result for each satellite and when (app time) it was taken.
/// Satellites are refreshed a slice at a time across frames; in between,
/// each dot is moved along its velocity from its own timestamp.
#[derive(Resource, Default)]
pub struct Snapshot {
    pub states: Vec<Option<State>>,
    pub taken_at: Vec<f64>,
    cursor: usize,
}

impl Snapshot {
    /// Estimated position (km, TEME) of satellite `i` at app time `now`.
    pub fn position_km(&self, i: usize, now: f64) -> Option<[f64; 3]> {
        let state = self.states.get(i).copied().flatten()?;
        Some(state.extrapolate(now - self.taken_at[i]))
    }
}

/// Every satellite is refreshed once per this many frames (~0.5 s at 60 fps).
/// Spreading the work keeps every frame equally cheap, which matters on the
/// web where it runs on one core.
const SWEEP_FRAMES: usize = 30;

/// The next `ceil(len / frames)` indices after `cursor`, wrapping around.
fn next_slice(cursor: usize, len: usize, frames: usize) -> (std::ops::Range<usize>, usize) {
    if len == 0 {
        return (0..0, 0);
    }
    let start = cursor % len;
    let end = (start + len.div_ceil(frames.max(1))).min(len);
    (start..end, if end == len { 0 } else { end })
}

/// What the user has chosen to see. Starts uncluttered: constellations
/// hidden, everything else shown. `show_satellites` is a master switch that
/// leaves just the globe without losing the per-layer choices.
#[derive(Resource)]
pub struct ViewFilter {
    pub show_satellites: bool,
    pub show_stations: bool,
    pub show_station_paths: bool,
    pub show_starlink: bool,
    pub show_mega_constellations: bool,
    pub show_debris: bool,
    pub show_other: bool,
}

impl Default for ViewFilter {
    fn default() -> Self {
        Self {
            show_satellites: true,
            show_stations: true,
            show_station_paths: true,
            show_starlink: false,
            show_mega_constellations: false,
            show_debris: false,
            show_other: true,
        }
    }
}

impl ViewFilter {
    pub fn shows(&self, category: Category) -> bool {
        self.show_satellites
            && match category {
                Category::Station => self.show_stations,
                Category::Starlink => self.show_starlink,
                Category::MegaConstellation => self.show_mega_constellations,
                Category::Debris => self.show_debris,
                Category::Other => self.show_other,
            }
    }

    pub fn shows_station_paths(&self) -> bool {
        self.show_satellites && self.show_station_paths
    }
}

/// One full orbit per station, in render space, refreshed every few seconds.
#[derive(Resource, Default)]
struct OrbitPaths {
    paths: Vec<Vec<Vec3>>,
    since_refresh: f32,
}

/// Links a dot entity to its index in the catalogue.
#[derive(Component)]
pub struct SatelliteDot(pub usize);

fn start_loading(source: Res<Source>, inbox: Res<Inbox>) {
    let slot = inbox.0.clone();
    source::start(source.0.clone(), move |result| {
        *slot.lock().unwrap() = Some(result);
    });
}

/// When a load finishes: swap in the new data, respawn the dots, and take a
/// full snapshot so every dot starts in the right place.
fn install_data(
    mut commands: Commands,
    inbox: Res<Inbox>,
    time: Res<Time>,
    mut status: ResMut<LoadStatus>,
    mut catalogue: ResMut<Catalogue>,
    mut satcat: ResMut<SatcatIndex>,
    mut snap: ResMut<Snapshot>,
    old_dots: Query<Entity, With<SatelliteDot>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut paths: ResMut<OrbitPaths>,
) {
    let Some(result) = inbox.0.lock().unwrap().take() else { return };
    let loaded = match result {
        Ok(l) => l,
        Err(e) => {
            error!("Couldn't load satellites: {e}");
            *status = LoadStatus::Failed(e);
            return;
        }
    };
    for e in &old_dots {
        commands.entity(e).despawn();
    }
    info!("Loaded {} satellites, {} catalogue records", loaded.sats.len(), loaded.satcat.len());
    if let Some(w) = &loaded.warning {
        warn!("{w}");
    }
    catalogue.0 = Arc::new(loaded.sats);
    satcat.0 = Arc::new(loaded.satcat);
    let now = Utc::now().naive_utc();
    *snap = Snapshot {
        states: orbit::propagate_range(&catalogue.0, 0..catalogue.0.len(), &now),
        taken_at: vec![time.elapsed_secs_f64(); catalogue.0.len()],
        cursor: 0,
    };
    spawn_dots(&mut commands, &catalogue.0, &mut meshes, &mut materials);
    paths.paths.clear();
    *status = LoadStatus::Ready { warning: loaded.warning };
}

fn refresh_snapshot(catalogue: Res<Catalogue>, time: Res<Time>, mut snap: ResMut<Snapshot>) {
    let n = catalogue.0.len();
    if snap.states.len() != n {
        return;
    }
    let (range, next) = next_slice(snap.cursor, n, SWEEP_FRAMES);
    let now = Utc::now().naive_utc();
    let fresh = orbit::propagate_range(&catalogue.0, range.clone(), &now);
    let t = time.elapsed_secs_f64();
    for (i, state) in range.zip(fresh) {
        snap.states[i] = state;
        snap.taken_at[i] = t;
    }
    snap.cursor = next;
}

fn toggle_filter(keys: Res<ButtonInput<KeyCode>>, mut filter: ResMut<ViewFilter>) {
    if keys.just_pressed(KeyCode::KeyH) {
        filter.show_satellites = !filter.show_satellites;
    }
    if keys.just_pressed(KeyCode::KeyS) {
        filter.show_starlink = !filter.show_starlink;
    }
    if keys.just_pressed(KeyCode::KeyC) {
        filter.show_mega_constellations = !filter.show_mega_constellations;
    }
}

/// Size and material per category, built once and shared by every dot of that kind.
struct CategoryStyle {
    mesh: Handle<Mesh>,
    material: Handle<StandardMaterial>,
}

fn style(
    radius: f32,
    colour: LinearRgba,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) -> CategoryStyle {
    CategoryStyle {
        mesh: meshes.add(Sphere::new(radius).mesh().ico(1).unwrap()),
        material: materials.add(StandardMaterial { emissive: colour, unlit: true, ..default() }),
    }
}

fn spawn_dots(
    commands: &mut Commands,
    sats: &[Satellite],
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    let station = style(0.12, STATION_COLOUR, meshes, materials);
    let other = style(0.03, OTHER_COLOUR, meshes, materials);
    let mega = style(0.02, MEGA_COLOUR, meshes, materials);
    let debris = style(0.02, DEBRIS_COLOUR, meshes, materials);

    let dots: Vec<_> = sats
        .iter()
        .enumerate()
        .map(|(i, sat)| {
            let s = match sat.category {
                Category::Station => &station,
                Category::Starlink | Category::MegaConstellation => &mega,
                Category::Debris => &debris,
                Category::Other => &other,
            };
            (
                Mesh3d(s.mesh.clone()),
                MeshMaterial3d(s.material.clone()),
                Transform::default(),
                Visibility::Hidden,
                SatelliteDot(i),
            )
        })
        .collect();
    commands.spawn_batch(dots);
}

pub fn move_dots(
    time: Res<Time>,
    snap: Res<Snapshot>,
    catalogue: Res<Catalogue>,
    filter: Res<ViewFilter>,
    mut dots: Query<(&SatelliteDot, &mut Transform, &mut Visibility)>,
) {
    let now = time.elapsed_secs_f64();
    // Parallel query: each dot is independent.
    dots.par_iter_mut().for_each(|(dot, mut transform, mut vis)| {
        let Some(sat) = catalogue.0.get(dot.0) else { return };
        match snap.position_km(dot.0, now) {
            Some(position) if filter.shows(sat.category) => {
                transform.translation = Vec3::from(orbit::teme_to_render(position));
                vis.set_if_neq(Visibility::Inherited);
            }
            _ => {
                vis.set_if_neq(Visibility::Hidden);
            }
        }
    });
}

/// Recomputes each station's orbit loop every few seconds.
fn refresh_orbit_paths(time: Res<Time>, catalogue: Res<Catalogue>, mut paths: ResMut<OrbitPaths>) {
    paths.since_refresh += time.delta_secs();
    if !paths.paths.is_empty() && paths.since_refresh < ORBIT_PATH_REFRESH_SECS {
        return;
    }
    paths.since_refresh = 0.0;
    let now = Utc::now().naive_utc();
    paths.paths = catalogue
        .0
        .iter()
        .filter(|s| s.category == Category::Station)
        .map(|sat| orbit::orbit_path(sat, &now, ORBIT_PATH_SAMPLES).into_iter().map(Vec3::from).collect())
        .collect();
}

fn draw_orbit_paths(paths: Res<OrbitPaths>, filter: Res<ViewFilter>, mut gizmos: Gizmos) {
    if !filter.shows_station_paths() {
        return;
    }
    for path in &paths.paths {
        gizmos.linestrip(path.iter().copied(), STATION_PATH_COLOUR);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slices_cover_every_satellite_once_per_sweep() {
        for len in [0usize, 1, 7, 29, 30, 31, 17_000] {
            let mut seen = vec![0u32; len];
            let mut cursor = 0;
            for _ in 0..SWEEP_FRAMES {
                let (range, next) = next_slice(cursor, len, SWEEP_FRAMES);
                for i in range {
                    seen[i] += 1;
                }
                cursor = next;
            }
            assert!(seen.iter().all(|&n| n >= 1), "len {len}: some satellites never refreshed");
            let per_frame = len.div_ceil(SWEEP_FRAMES);
            assert!(next_slice(0, len, SWEEP_FRAMES).0.len() <= per_frame.max(0));
        }
    }

    #[test]
    fn filter_toggles_starlink_independently() {
        let mut f = ViewFilter::default();
        assert!(f.shows(Category::Station) && f.shows(Category::Other));
        assert!(!f.shows(Category::Starlink) && !f.shows(Category::MegaConstellation));
        f.show_starlink = true;
        assert!(f.shows(Category::Starlink));
        assert!(!f.shows(Category::MegaConstellation));
    }

    #[test]
    fn master_switch_hides_everything_and_restores_choices() {
        let mut f = ViewFilter { show_starlink: true, ..default() };
        f.show_satellites = false;
        for c in [Category::Station, Category::Starlink, Category::MegaConstellation, Category::Other] {
            assert!(!f.shows(c), "{c:?} still visible");
        }
        assert!(!f.shows_station_paths());
        f.show_satellites = true;
        assert!(f.shows(Category::Starlink), "per-layer choice should survive");
    }
}
