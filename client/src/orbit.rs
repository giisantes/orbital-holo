//! Orbit maths with no Bevy dependency, so it can be unit-tested and reused
//! (e.g. in a WebAssembly build or the backend later).

use rayon::prelude::*;
use sgp4::chrono::NaiveDateTime;

/// Kilometres per render unit. 1 unit = 1000 km keeps numbers near 1–50,
/// which suits f32 precision on the GPU.
pub const KM_PER_UNIT: f64 = 1000.0;
pub const EARTH_RADIUS_KM: f64 = 6371.0;

/// One tracked object: its catalogue identity plus precomputed SGP4 constants.
pub struct Satellite {
    pub name: String,
    pub norad_id: u64,
    elements: sgp4::Elements,
    constants: sgp4::Constants,
}

impl Satellite {
    /// Returns `None` for element sets SGP4 rejects (e.g. decayed objects).
    pub fn new(elements: sgp4::Elements) -> Option<Self> {
        let constants = sgp4::Constants::from_elements(&elements).ok()?;
        Some(Self {
            name: elements.object_name.clone().unwrap_or_else(|| "UNKNOWN".into()),
            norad_id: elements.norad_id,
            elements,
            constants,
        })
    }

    /// Position (km) and velocity (km/s) in the TEME inertial frame.
    pub fn state_at(&self, t: &NaiveDateTime) -> Option<State> {
        let minutes = self.elements.datetime_to_minutes_since_epoch(t).ok()?;
        let p = self.constants.propagate(minutes).ok()?;
        Some(State { position_km: p.position, velocity_kms: p.velocity })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    pub position_km: [f64; 3],
    pub velocity_kms: [f64; 3],
}

impl State {
    pub fn speed_kms(&self) -> f64 {
        let [x, y, z] = self.velocity_kms;
        (x * x + y * y + z * z).sqrt()
    }

    /// Straight-line estimate `seconds` after this state. Accurate to well
    /// under a kilometre for the ~1 s gaps between full SGP4 updates.
    pub fn extrapolate(&self, seconds: f64) -> [f64; 3] {
        let [px, py, pz] = self.position_km;
        let [vx, vy, vz] = self.velocity_kms;
        [px + vx * seconds, py + vy * seconds, pz + vz * seconds]
    }
}

/// Propagates every satellite in parallel across CPU cores.
/// Index `i` of the result belongs to `sats[i]`; `None` means propagation failed.
pub fn propagate_all(sats: &[Satellite], t: &NaiveDateTime) -> Vec<Option<State>> {
    sats.par_iter().map(|s| s.state_at(t)).collect()
}

/// TEME (z = north pole) to render space (y = up), scaled to render units.
pub fn teme_to_render(km: [f64; 3]) -> [f32; 3] {
    let [x, y, z] = km;
    [
        (x / KM_PER_UNIT) as f32,
        (z / KM_PER_UNIT) as f32,
        (-y / KM_PER_UNIT) as f32,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    // ISS element set (CelesTrak OMM JSON format).
    const ISS: &str = r#"{"OBJECT_NAME":"ISS (ZARYA)","OBJECT_ID":"1998-067A","EPOCH":"2020-07-12T21:16:01.000416","MEAN_MOTION":15.49507896,"ECCENTRICITY":0.0001052,"INCLINATION":51.6455,"RA_OF_ASC_NODE":200.5097,"ARG_OF_PERICENTER":12.5927,"MEAN_ANOMALY":347.5352,"EPHEMERIS_TYPE":0,"CLASSIFICATION_TYPE":"U","NORAD_CAT_ID":25544,"ELEMENT_SET_NO":999,"REV_AT_EPOCH":23587,"BSTAR":0.0049,"MEAN_MOTION_DOT":0.00000406,"MEAN_MOTION_DDOT":0}"#;

    fn iss() -> Satellite {
        Satellite::new(serde_json::from_str(ISS).unwrap()).unwrap()
    }

    #[test]
    fn iss_is_in_low_earth_orbit() {
        let sat = iss();
        let t = sat.elements.datetime;
        let s = sat.state_at(&t).unwrap();
        let [x, y, z] = s.position_km;
        let altitude = (x * x + y * y + z * z).sqrt() - EARTH_RADIUS_KM;
        assert!((380.0..460.0).contains(&altitude), "altitude {altitude}");
        assert!((7.5..7.8).contains(&s.speed_kms()), "speed {}", s.speed_kms());
    }

    #[test]
    fn extrapolation_tracks_sgp4_over_one_second() {
        let sat = iss();
        let t0 = sat.elements.datetime;
        let t1 = t0 + sgp4::chrono::Duration::seconds(1);
        let guess = sat.state_at(&t0).unwrap().extrapolate(1.0);
        let truth = sat.state_at(&t1).unwrap().position_km;
        let err: f64 = (0..3).map(|i| (guess[i] - truth[i]).powi(2)).sum::<f64>().sqrt();
        assert!(err < 0.1, "error {err} km");
    }
}
