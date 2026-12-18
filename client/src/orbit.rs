//! Orbit maths with no Bevy dependency, so it can be unit-tested and reused
//! (e.g. in a WebAssembly build or the backend later).

use sgp4::chrono::NaiveDateTime;

/// Kilometres per render unit. 1 unit = 1000 km keeps numbers near 1–50,
/// which suits f32 precision on the GPU.
pub const KM_PER_UNIT: f64 = 1000.0;
pub const EARTH_RADIUS_KM: f64 = 6371.0;
/// Earth's gravitational parameter (km³/s²), as used by SGP4 (WGS-72).
const MU_KM3_S2: f64 = 398_600.8;

/// How a satellite is drawn. Decided once from its name/ID at load time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    /// Crewed stations: always highlighted, orbit drawn.
    Station,
    /// SpaceX Starlink: by far the largest group (~9k). Hidden by default, toggled separately.
    Starlink,
    /// OneWeb, Kuiper, Qianfan: other large constellations, hidden by default.
    MegaConstellation,
    /// Fragments from break-ups and collisions ("... DEB"). Hidden by default.
    Debris,
    Other,
}

/// ISS (Zarya) and Tiangong (Tianhe core module).
const STATION_IDS: [u64; 2] = [25544, 48274];
const MEGA_PREFIXES: [&str; 3] = ["ONEWEB", "KUIPER", "QIANFAN"];

pub fn categorise(name: &str, norad_id: u64) -> Category {
    if STATION_IDS.contains(&norad_id) {
        Category::Station
    } else if name.ends_with(" DEB") || name.contains(" DEB ") {
        Category::Debris
    } else if name.starts_with("STARLINK") {
        Category::Starlink
    } else if MEGA_PREFIXES.iter().any(|p| name.starts_with(p)) {
        Category::MegaConstellation
    } else {
        Category::Other
    }
}

/// One tracked object: its catalogue identity plus precomputed SGP4 constants.
pub struct Satellite {
    pub name: String,
    pub norad_id: u64,
    pub category: Category,
    elements: sgp4::Elements,
    constants: sgp4::Constants,
}

impl Satellite {
    /// Returns `None` for element sets SGP4 rejects (e.g. decayed objects).
    pub fn new(elements: sgp4::Elements) -> Option<Self> {
        let constants = sgp4::Constants::from_elements(&elements).ok()?;
        let name = elements.object_name.clone().unwrap_or_else(|| "UNKNOWN".into());
        Some(Self {
            category: categorise(&name, elements.norad_id),
            name,
            norad_id: elements.norad_id,
            elements,
            constants,
        })
    }

    /// International designator (launch year, launch number, piece), e.g. 1998-067A.
    pub fn international_designator(&self) -> Option<&str> {
        self.elements.international_designator.as_deref()
    }

    pub fn inclination_deg(&self) -> f64 {
        self.elements.inclination
    }

    /// The raw element set, for advanced mode.
    pub fn elements(&self) -> &sgp4::Elements {
        &self.elements
    }

    /// When the orbital data was measured; predictions degrade as this ages.
    pub fn epoch(&self) -> NaiveDateTime {
        self.elements.datetime
    }

    /// Highest and lowest altitude above a spherical Earth (km), from the
    /// mean motion and eccentricity: a = (mu / n^2)^(1/3).
    pub fn apogee_perigee_km(&self) -> (f64, f64) {
        let n_rad_s = self.elements.mean_motion * std::f64::consts::TAU / 86_400.0;
        let a = (MU_KM3_S2 / (n_rad_s * n_rad_s)).cbrt();
        let e = self.elements.eccentricity;
        (a * (1.0 + e) - EARTH_RADIUS_KM, a * (1.0 - e) - EARTH_RADIUS_KM)
    }

    /// Orbital period in minutes, from the mean motion (revolutions per day).
    pub fn period_minutes(&self) -> f64 {
        1440.0 / self.elements.mean_motion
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

/// Point on the ground directly below, at time `t`: (latitude°, longitude°,
/// altitude km). Uses a spherical Earth, which is within ~0.2° and ~20 km of
/// the true (ellipsoidal) values: fine for display, not for surveying.
pub fn subpoint(position_km: [f64; 3], t: &NaiveDateTime) -> (f64, f64, f64) {
    let [x, y, z] = position_km;
    let r = (x * x + y * y + z * z).sqrt();
    let lat = (z / r).asin().to_degrees();
    // Inertial longitude minus how far the Earth has turned = Earth-fixed longitude.
    let lon = (y.atan2(x) - gmst_radians(t)).to_degrees();
    let lon = (lon + 540.0).rem_euclid(360.0) - 180.0;
    (lat, lon, r - EARTH_RADIUS_KM)
}

/// One full orbit ahead of `now`, as `samples + 1` render-space points.
/// The path is in the inertial frame, so it's a fixed loop the satellite travels along.
pub fn orbit_path(sat: &Satellite, now: &NaiveDateTime, samples: usize) -> Vec<[f32; 3]> {
    let step_ms = sat.period_minutes() * 60_000.0 / samples as f64;
    (0..=samples)
        .filter_map(|i| {
            let t = *now + sgp4::chrono::Duration::milliseconds((i as f64 * step_ms) as i64);
            sat.state_at(&t)
        })
        .map(|s| teme_to_render(s.position_km))
        .collect()
}

/// Propagates `sats[range]`: in parallel across CPU cores on desktop, on one
/// core on the web (browsers only allow threads with headers GitHub Pages
/// can't set). Element `k` of the result belongs to `sats[range.start + k]`;
/// `None` means propagation failed.
pub fn propagate_range(sats: &[Satellite], range: std::ops::Range<usize>, t: &NaiveDateTime) -> Vec<Option<State>> {
    let slice = &sats[range];
    #[cfg(not(target_arch = "wasm32"))]
    {
        use rayon::prelude::*;
        slice.par_iter().map(|s| s.state_at(t)).collect()
    }
    #[cfg(target_arch = "wasm32")]
    slice.iter().map(|s| s.state_at(t)).collect()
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

/// The J2000 epoch, 2000-01-01 12:00 (UT). Built from numbers rather than
/// parsed from text: it's used on every sidereal-time and Sun calculation.
pub fn j2000() -> NaiveDateTime {
    sgp4::chrono::NaiveDate::from_ymd_opt(2000, 1, 1)
        .and_then(|d| d.and_hms_opt(12, 0, 0))
        .expect("valid date")
}

/// Greenwich Mean Sidereal Time in radians: how far the Earth has turned
/// relative to the stars. Rotating the globe by this angle about the render
/// y-axis lines Earth-fixed features (coastlines) up with TEME positions.
/// IAU-82 formula; UTC is used for UT1 (they differ by < 1 s, ~0.5 km at the equator).
pub fn gmst_radians(t: &NaiveDateTime) -> f64 {
    let j2000 = crate::orbit::j2000();
    let jd_since_j2000 = (*t - j2000).num_milliseconds() as f64 / 86_400_000.0;
    let centuries = jd_since_j2000 / 36_525.0;
    let seconds = 67_310.548_41
        + (876_600.0 * 3600.0 + 8_640_184.812_866) * centuries
        + 0.093_104 * centuries.powi(2)
        - 6.2e-6 * centuries.powi(3);
    (seconds.rem_euclid(86_400.0) / 240.0).to_radians()
}

/// Latitude/longitude (degrees) on a sphere of `radius` render units, in the
/// Earth-fixed frame using the same axis mapping as [`teme_to_render`].
pub fn lat_lon_to_render(lat_deg: f64, lon_deg: f64, radius: f32) -> [f32; 3] {
    let (lat, lon) = (lat_deg.to_radians(), lon_deg.to_radians());
    let (x, y, z) = (lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin());
    [x as f32 * radius, z as f32 * radius, -y as f32 * radius]
}

#[cfg(test)]
mod tests {
    use super::*;

    // ISS element set (CelesTrak OMM JSON format).
    const ISS: &str = r#"{"OBJECT_NAME":"ISS (ZARYA)","OBJECT_ID":"1998-067A","EPOCH":"2020-07-12T21:16:01.000416","MEAN_MOTION":15.49507896,"ECCENTRICITY":0.0001052,"INCLINATION":51.6455,"RA_OF_ASC_NODE":200.5097,"ARG_OF_PERICENTER":12.5927,"MEAN_ANOMALY":347.5352,"EPHEMERIS_TYPE":0,"CLASSIFICATION_TYPE":"U","NORAD_CAT_ID":25544,"ELEMENT_SET_NO":999,"REV_AT_EPOCH":23587,"BSTAR":0.0049,"MEAN_MOTION_DOT":0.00000406,"MEAN_MOTION_DDOT":0}"#;

    fn iss() -> Satellite {
        Satellite::new(serde_json::from_str(ISS).unwrap()).unwrap()
    }

    fn dt(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap()
    }

    #[test]
    fn gmst_matches_reference_values() {
        // At J2000.0 GMST is 280.46061837 degrees (by definition of the formula).
        let a = gmst_radians(&dt("2000-01-01 12:00:00")).to_degrees();
        assert!((a - 280.460_618).abs() < 1e-4, "{a}");
        // Vallado, Fundamentals of Astrodynamics, Example 3-5: 1992-08-20 12:14 UT1.
        let b = gmst_radians(&dt("1992-08-20 12:14:00")).to_degrees();
        assert!((b - 152.578_788).abs() < 1e-3, "{b}");
    }

    #[test]
    fn lat_lon_axes_match_teme_mapping() {
        // Lon 0 lies on +x, the north pole on +y (up), lon 90E on -z.
        assert_eq!(lat_lon_to_render(0.0, 0.0, 1.0), [1.0, 0.0, 0.0]);
        let n = lat_lon_to_render(90.0, 0.0, 1.0);
        assert!((n[1] - 1.0).abs() < 1e-6);
        let e = lat_lon_to_render(0.0, 90.0, 1.0);
        assert!((e[2] + 1.0).abs() < 1e-6);
    }

    #[test]
    fn categorises_stations_and_constellations() {
        assert_eq!(categorise("ISS (ZARYA)", 25544), Category::Station);
        assert_eq!(categorise("STARLINK-1007", 44713), Category::Starlink);
        assert_eq!(categorise("ONEWEB-0012", 44057), Category::MegaConstellation);
        assert_eq!(categorise("NOAA 19", 33591), Category::Other);
        assert_eq!(categorise("FENGYUN 1C DEB", 29733), Category::Debris);
        assert_eq!(categorise("FENGYUN 1C", 25730), Category::Other);
        assert_eq!(iss().category, Category::Station);
        assert!((iss().period_minutes() - 92.9).abs() < 0.5);
    }

    #[test]
    fn iss_apogee_and_perigee_match_its_altitude_band() {
        let (apo, peri) = iss().apogee_perigee_km();
        assert!(apo >= peri);
        assert!((400.0..450.0).contains(&apo) && (390.0..440.0).contains(&peri), "{apo} {peri}");
        assert_eq!(iss().international_designator(), Some("1998-067A"));
    }

    #[test]
    fn subpoint_undoes_earth_rotation() {
        let t = dt("2026-01-01 00:00:00");
        let theta = gmst_radians(&t) + 10f64.to_radians();
        let r = EARTH_RADIUS_KM + 400.0;
        // 10 degrees east of Greenwich, 30 degrees north, 400 km up.
        let lat = 30f64.to_radians();
        let p = [r * lat.cos() * theta.cos(), r * lat.cos() * theta.sin(), r * lat.sin()];
        let (la, lo, alt) = subpoint(p, &t);
        assert!((la - 30.0).abs() < 1e-6 && (lo - 10.0).abs() < 1e-6 && (alt - 400.0).abs() < 1e-6, "{la} {lo} {alt}");
    }

    #[test]
    fn orbit_path_closes_after_one_period() {
        let sat = iss();
        let path = orbit_path(&sat, &sat.elements.datetime, 90);
        assert_eq!(path.len(), 91);
        let (a, b) = (path[0], path[90]);
        let gap = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
        // Within ~50 km after a full lap (drag and Earth's oblateness shift it a little).
        assert!(gap < 0.05, "gap {gap} units");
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

#[cfg(test)]
mod bench {
    use super::*;

    /// Run with: cargo test bench_single_core -- --ignored --nocapture
    #[test]
    #[ignore]
    fn bench_single_core_propagation() {
        let base = r#"{"OBJECT_NAME":"X","OBJECT_ID":"1998-067A","EPOCH":"2020-07-12T21:16:01.000416","MEAN_MOTION":15.49507896,"ECCENTRICITY":0.0001052,"INCLINATION":51.6455,"RA_OF_ASC_NODE":200.5097,"ARG_OF_PERICENTER":12.5927,"MEAN_ANOMALY":@@,"EPHEMERIS_TYPE":0,"CLASSIFICATION_TYPE":"U","NORAD_CAT_ID":25544,"ELEMENT_SET_NO":999,"REV_AT_EPOCH":23587,"BSTAR":0.0049,"MEAN_MOTION_DOT":0.00000406,"MEAN_MOTION_DDOT":0}"#;
        let sats: Vec<Satellite> = (0..17_000)
            .map(|i| Satellite::new(serde_json::from_str(&base.replace("@@", &format!("{}", i % 360))).unwrap()).unwrap())
            .collect();
        let t = sats[0].elements.datetime + sgp4::chrono::Duration::days(1);
        let start = std::time::Instant::now();
        let runs = 20;
        for _ in 0..runs {
            let n = sats.iter().filter_map(|s| s.state_at(&t)).count();
            assert_eq!(n, 17_000);
        }
        let per = start.elapsed().as_secs_f64() * 1000.0 / runs as f64;
        println!("17k satellites, one core: {per:.2} ms per full update");
    }
}
