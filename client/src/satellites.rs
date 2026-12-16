//! Satellite rendering using the "snapshot + extrapolate" approach:
//! full SGP4 runs once per second (in parallel), and every frame in between
//! just nudges each dot along its velocity. That keeps per-frame cost tiny.

use std::sync::Arc;

use bevy::prelude::*;
use chrono::Utc;

use crate::orbit::{self, Satellite, State};

const SNAPSHOT_INTERVAL_SECS: f32 = 1.0;
const DOT_RADIUS: f32 = 0.04;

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
            .add_systems(Startup, (take_snapshot, spawn_dots).chain())
            .add_systems(Update, (refresh_snapshot, move_dots).chain());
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

fn spawn_dots(
    mut commands: Commands,
    catalogue: Res<Catalogue>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // One shared mesh + material: Bevy batches these into few draw calls.
    let mesh = meshes.add(Sphere::new(DOT_RADIUS).mesh().ico(1).unwrap());
    let material = materials.add(StandardMaterial {
        emissive: LinearRgba::rgb(4.0, 3.0, 0.6),
        unlit: true,
        ..default()
    });
    commands.spawn_batch((0..catalogue.0.len()).map(move |i| {
        (
            Mesh3d(mesh.clone()),
            MeshMaterial3d(material.clone()),
            Transform::default(),
            SatelliteDot(i),
        )
    }));
}

fn move_dots(
    time: Res<Time>,
    snap: Res<Snapshot>,
    mut dots: Query<(&SatelliteDot, &mut Transform, &mut Visibility)>,
) {
    let dt = time.elapsed_secs_f64() - snap.taken_at;
    // Parallel query: each dot is independent.
    dots.par_iter_mut().for_each(|(dot, mut transform, mut vis)| {
        match snap.states.get(dot.0).copied().flatten() {
            Some(state) => {
                transform.translation = Vec3::from(orbit::teme_to_render(state.extrapolate(dt)));
                *vis = Visibility::Inherited;
            }
            None => *vis = Visibility::Hidden,
        }
    });
}
