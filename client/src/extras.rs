//! Extra facts shown alongside the orbital data: mass and size (GCAT), who
//! is on board the crewed stations, and upcoming launches (Launch Library 2).
//!
//! The Pages workflow builds these as small JSON files next to gp.json (see
//! `scripts/extras.py`), so the site makes no calls to rate-limited APIs.
//! The web build reads them from its own `data/`; the desktop build reads the
//! live site's copies. Each file is optional: if one fails to load, its part
//! of the panel just doesn't appear.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use serde::Deserialize;

#[cfg(target_arch = "wasm32")]
const BASE: &str = "data/";
#[cfg(not(target_arch = "wasm32"))]
const BASE: &str = "https://giisantes.github.io/orbital-holo/data/";

pub struct ExtrasPlugin;

impl Plugin for ExtrasPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Extras>().add_systems(Startup, fetch).add_systems(Update, receive);
    }
}

/// Mass and dimensions. Unknown values are `None`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Physical(pub Option<f64>, pub Option<f64>, pub Option<f64>, pub Option<f64>, pub Option<String>);

impl Physical {
    pub fn mass_kg(&self) -> Option<f64> {
        self.0
    }
    pub fn length_m(&self) -> Option<f64> {
        self.1
    }
    pub fn diameter_m(&self) -> Option<f64> {
        self.2
    }
    /// Width across solar panels, antennas or booms.
    pub fn span_m(&self) -> Option<f64> {
        self.3
    }
    /// GCAT shape code, e.g. "Cyl + 2 Pan" (cylinder with two panels).
    pub fn shape(&self) -> Option<&str> {
        self.4.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct CrewMember {
    pub name: String,
    pub role: String,
    pub expedition: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Launch {
    pub name: String,
    /// "No earlier than", ISO 8601 UTC.
    pub net: String,
    pub provider: String,
    pub pad: String,
    pub location: String,
    pub status: String,
}

#[derive(Resource, Default)]
pub struct Extras {
    pub physical: HashMap<u64, Physical>,
    pub crew: HashMap<u64, Vec<CrewMember>>,
    pub launches: Vec<Launch>,
    inbox: Arc<Mutex<Vec<Arrived>>>,
}

enum Arrived {
    Physical(HashMap<u64, Physical>),
    Crew(HashMap<u64, Vec<CrewMember>>),
    Launches(Vec<Launch>),
}

fn get<T: for<'de> Deserialize<'de> + Send + 'static>(
    file: &str,
    inbox: Arc<Mutex<Vec<Arrived>>>,
    wrap: fn(T) -> Arrived,
) {
    let url = format!("{BASE}{file}");
    ehttp::fetch(ehttp::Request::get(&url), move |response| match response {
        Ok(r) if r.ok => match serde_json::from_slice::<T>(&r.bytes) {
            Ok(data) => inbox.lock().unwrap().push(wrap(data)),
            Err(e) => warn!("{url}: {e}"),
        },
        Ok(r) => warn!("{url}: HTTP {}", r.status),
        Err(e) => warn!("{url}: {e}"),
    });
}

fn fetch(extras: Res<Extras>) {
    get("physical.json", extras.inbox.clone(), |m: HashMap<String, Physical>| Arrived::Physical(by_id(m)));
    get("crew.json", extras.inbox.clone(), |m: HashMap<String, Vec<CrewMember>>| Arrived::Crew(by_id(m)));
    get("launches.json", extras.inbox.clone(), Arrived::Launches);
}

/// JSON object keys are strings; ours are NORAD IDs.
fn by_id<T>(map: HashMap<String, T>) -> HashMap<u64, T> {
    map.into_iter().filter_map(|(k, v)| Some((k.parse().ok()?, v))).collect()
}

fn receive(mut extras: ResMut<Extras>) {
    let arrived: Vec<_> = extras.inbox.lock().unwrap().drain(..).collect();
    for a in arrived {
        match a {
            Arrived::Physical(m) => extras.physical = m,
            Arrived::Crew(m) => extras.crew = m,
            Arrived::Launches(l) => extras.launches = l,
        }
    }
}

/// "20,351 kg", "1.2 t"... kept simple: kilograms below 10 t, tonnes above.
pub fn format_mass(kg: f64) -> String {
    if kg >= 10_000.0 {
        format!("{:.1} t", kg / 1000.0)
    } else {
        format!("{} kg", group_thousands(kg.round() as u64))
    }
}

fn group_thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_files_the_workflow_writes() {
        let physical: HashMap<String, Physical> =
            serde_json::from_str(r#"{"25544":[20351.0,12.6,4.2,23.9,"Cyl + 2 Pan"],"1":[null,1.0,null,null,null],"x":[1,1,1,1,null]}"#)
                .unwrap();
        let physical = by_id(physical);
        assert_eq!(physical.len(), 2, "non-numeric keys dropped");
        assert_eq!(physical[&25544].span_m(), Some(23.9));
        assert_eq!(physical[&1].mass_kg(), None);

        let crew: HashMap<String, Vec<CrewMember>> =
            serde_json::from_str(r#"{"48274":[{"name":"Wu Yi","role":"Operator","expedition":"Shenzhou 24"}]}"#).unwrap();
        assert_eq!(by_id(crew)[&48274][0].name, "Wu Yi");

        let launches: Vec<Launch> = serde_json::from_str(
            r#"[{"name":"Falcon 9 | X","net":"2026-12-18T17:10:00Z","provider":"SpaceX","pad":"SLC-40","location":"Cape Canaveral","status":"Go"}]"#,
        )
        .unwrap();
        assert_eq!(launches[0].status, "Go");
    }

    #[test]
    fn formats_mass() {
        assert_eq!(format_mass(850.0), "850 kg");
        assert_eq!(format_mass(7547.4), "7,547 kg");
        assert_eq!(format_mass(20351.0), "20.4 t");
    }
}
