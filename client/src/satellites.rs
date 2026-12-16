//! Satellite rendering using the "snapshot + extrapolate" approach:
//! full SGP4 runs once per second (in parallel), and every frame in between
//! just nudges each dot along its velocity. That keeps per-frame cost tiny.
//!
//! Each satellite's look comes from its `Category`: stations are large, cyan (#00FFFF) and
//! have their orbit drawn; Starlink (`S`) and other mega-constellations (`C`) are hidden until toggled;
//! `H` hides every satellite at once.

use std::sync::Arc;

use bevy::prelude::*;
use bevy_egui::input::egui_wants_any_keyboard_input;
use chrono::Utc;

use crate::orbit::{self, Category, Satellite, State};

const SNAPSHOT_INTERVAL_SECS: f32 = 1.0;
const ORBIT_PATH_SAMPLES: usize = 180;
const ORBIT_PATH_REFRESH_SECS: f32 = 10.0;

// Moderate emissive values keep their colour under bloom; very bright
// values get tone-mapped towards white (the grey look in the first build).
// #00FFFF, scaled above 1.0 so the station dots glow under bloom.
const STATION_COLOUR: LinearRgba = LinearRgba::rgb(0.0, 2.0, 2.0);
const OTHER_COLOUR: LinearRgba = LinearRgba::rgb(1.2, 0.85, 0.15);
const MEGA_COLOUR: LinearRgba = LinearRgba::rgb(0.15, 0.35, 0.5);
const STATION_PATH_COLOUR: Color = Color::srgba(0.0, 1.0, 1.0, 0.6);

pub struct SatellitesPlugin {
    // Arc so the plugin can hand the data to the app without cloning 10k+ items.
    sats: Arc<Vec<Satellite>>,
}

impl SatellitesPlugin {
    pub fn new(sats: Vec<Satellite>) -> Self {
        Self { sats: Arc::new(sats) }
    }
}

impl Plugin for SatellitesPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Catalogue(self.sats.clone()))
            .insert_resource(Snapshot::default())
            .insert_resource(SnapshotTimer(Timer::from_seconds(
                SNAPSHOT_INTERVAL_SECS,
                TimerMode::Repeating,
            )))
            .insert_resource(ViewFilter::default())
            .insert_resource(OrbitPaths::default())
            .add_systems(Startup, (take_snapshot, spawn_dots).chain())
            .add_systems(
                Update,
                (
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

/// SGP4 results for every satellite at one moment.
#[derive(Resource, Default)]
pub struct Snapshot {
    states: Vec<Option<State>>,
    /// `Time::elapsed_secs_f64` when the snapshot was taken.
    taken_at: f64,
}

#[derive(Resource)]
struct SnapshotTimer(Timer);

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

fn take_snapshot(catalogue: Res<Catalogue>, time: Res<Time>, mut snap: ResMut<Snapshot>) {
    let now = Utc::now().naive_utc();
    snap.states = orbit::propagate_all(&catalogue.0, &now);
    snap.taken_at = time.elapsed_secs_f64();
}

fn refresh_snapshot(
    catalogue: Res<Catalogue>,
    time: Res<Time>,
    mut timer: ResMut<SnapshotTimer>,
    snap: ResMut<Snapshot>,
) {
    if timer.0.tick(time.delta()).just_finished() {
        take_snapshot(catalogue, time, snap);
    }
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
    mut commands: Commands,
    catalogue: Res<Catalogue>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let station = style(0.12, STATION_COLOUR, &mut meshes, &mut materials);
    let other = style(0.03, OTHER_COLOUR, &mut meshes, &mut materials);
    let mega = style(0.02, MEGA_COLOUR, &mut meshes, &mut materials);

    let dots: Vec<_> = catalogue
        .0
        .iter()
        .enumerate()
        .map(|(i, sat)| {
            let s = match sat.category {
                Category::Station => &station,
                Category::Starlink | Category::MegaConstellation => &mega,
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

fn move_dots(
    time: Res<Time>,
    snap: Res<Snapshot>,
    catalogue: Res<Catalogue>,
    filter: Res<ViewFilter>,
    mut dots: Query<(&SatelliteDot, &mut Transform, &mut Visibility)>,
) {
    let dt = time.elapsed_secs_f64() - snap.taken_at;
    // Parallel query: each dot is independent.
    dots.par_iter_mut().for_each(|(dot, mut transform, mut vis)| {
        let state = snap.states.get(dot.0).copied().flatten();
        let wanted = filter.shows(catalogue.0[dot.0].category);
        match state {
            Some(state) if wanted => {
                transform.translation = Vec3::from(orbit::teme_to_render(state.extrapolate(dt)));
                vis.set_if_neq(Visibility::Inherited);
            }
            _ => {
                vis.set_if_neq(Visibility::Hidden);
            }
        }
    });
}

/// Samples one full period ahead for each station. The path is in the inertial
/// frame, so it's a fixed ellipse the station travels along.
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
        .map(|sat| {
            let step = sat.period_minutes() / ORBIT_PATH_SAMPLES as f64;
            (0..=ORBIT_PATH_SAMPLES)
                .filter_map(|i| {
                    let t = now + chrono::Duration::milliseconds((i as f64 * step * 60_000.0) as i64);
                    sat.state_at(&t)
                })
                .map(|s| Vec3::from(orbit::teme_to_render(s.position_km)))
                .collect()
        })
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
