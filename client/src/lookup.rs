//! Small web lookups: place names to coordinates (Open-Meteo geocoding) and
//! a satellite's English Wikipedia article (Wikidata, by NORAD ID).
//!
//! Both services are free, need no key and allow browser requests. Requests
//! go out on ehttp's background thread; results land in a shared inbox that
//! a system drains each frame, the same way the satellite data is loaded.
//!
//! Security: what we send is percent-encoded, and the only thing taken from
//! a Wikidata answer is a URL that must start with the English Wikipedia
//! article prefix, so a bad answer can't make the panel link anywhere else.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use serde::Deserialize;

use crate::{satellites::Catalogue, selection::Selection};

const GEOCODE_URL: &str = "https://geocoding-api.open-meteo.com/v1/search";
const WIKIDATA_URL: &str = "https://query.wikidata.org/sparql";
const WIKIPEDIA_PREFIX: &str = "https://en.wikipedia.org/wiki/";
pub const MAX_PLACES: usize = 5;

pub struct LookupPlugin;

impl Plugin for LookupPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PlaceSearch>()
            .init_resource::<WikiLinks>()
            .add_systems(Update, (receive_places, request_wiki_link, receive_wiki_links));
    }
}

// ---------------------------------------------------------------- places

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// "Cardiff, Wales, United Kingdom"
    pub label: String,
    pub lat: f64,
    pub lon: f64,
}

type Inbox<T> = Arc<Mutex<Option<T>>>;

#[derive(Resource, Default)]
pub struct PlaceSearch {
    pub query: String,
    pub results: Vec<Place>,
    pub busy: bool,
    pub message: Option<String>,
    inbox: Inbox<Result<Vec<Place>, String>>,
}

impl PlaceSearch {
    pub fn start(&mut self) {
        let name = self.query.trim();
        if name.len() < 2 || self.busy {
            return;
        }
        self.busy = true;
        self.message = None;
        let url = format!("{GEOCODE_URL}?count={MAX_PLACES}&language=en&format=json&name={}", percent_encode(name));
        let inbox = self.inbox.clone();
        ehttp::fetch(ehttp::Request::get(url), move |response| {
            let result = response
                .and_then(|r| if r.ok { Ok(r.bytes) } else { Err(format!("HTTP {}", r.status)) })
                .and_then(|bytes| parse_places(&bytes));
            *inbox.lock().unwrap() = Some(result);
        });
    }
}

fn receive_places(mut search: ResMut<PlaceSearch>) {
    let Some(result) = search.inbox.lock().unwrap().take() else { return };
    search.busy = false;
    match result {
        Ok(places) if places.is_empty() => {
            search.results.clear();
            search.message = Some("No places found".into());
        }
        Ok(places) => search.results = places,
        Err(e) => {
            warn!("place search failed: {e}");
            search.message = Some("Place search failed, check your connection".into());
        }
    }
}

#[derive(Deserialize)]
struct GeocodeAnswer {
    #[serde(default)]
    results: Vec<GeocodeResult>,
}

#[derive(Deserialize)]
struct GeocodeResult {
    name: String,
    latitude: f64,
    longitude: f64,
    admin1: Option<String>,
    country: Option<String>,
}

pub fn parse_places(bytes: &[u8]) -> Result<Vec<Place>, String> {
    let answer: GeocodeAnswer = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    Ok(answer
        .results
        .into_iter()
        .filter(|r| (-90.0..=90.0).contains(&r.latitude) && (-180.0..=180.0).contains(&r.longitude))
        .take(MAX_PLACES)
        .map(|r| {
            let mut label = r.name;
            for part in [r.admin1, r.country].into_iter().flatten() {
                if !label.contains(&part) {
                    label.push_str(", ");
                    label.push_str(&part);
                }
            }
            Place { label, lat: r.latitude, lon: r.longitude }
        })
        .collect())
}

// ------------------------------------------------------------- wikipedia

/// Wikipedia article per NORAD ID; `None` once looked up and not found.
#[derive(Resource, Default)]
pub struct WikiLinks {
    found: HashMap<u64, Option<String>>,
    asked: HashSet<u64>,
    inbox: Arc<Mutex<Vec<(u64, Option<String>)>>>,
}

impl WikiLinks {
    pub fn get(&self, norad_id: u64) -> Option<&str> {
        self.found.get(&norad_id).and_then(|u| u.as_deref())
    }

    pub fn is_loading(&self, norad_id: u64) -> bool {
        self.asked.contains(&norad_id) && !self.found.contains_key(&norad_id)
    }
}

fn request_wiki_link(selection: Res<Selection>, catalogue: Res<Catalogue>, mut links: ResMut<WikiLinks>) {
    if !selection.is_changed() {
        return;
    }
    let Some(sat) = selection.selected.and_then(|i| catalogue.0.get(i)) else { return };
    let id = sat.norad_id;
    if !links.asked.insert(id) {
        return;
    }
    let query = format!(
        "SELECT ?a WHERE {{ ?i wdt:P377 \"{id}\". ?a schema:about ?i; schema:isPartOf <https://en.wikipedia.org/>. }}"
    );
    let url = format!("{WIKIDATA_URL}?format=json&query={}", percent_encode(&query));
    let mut request = ehttp::Request::get(url);
    request.headers.insert("Accept", "application/sparql-results+json");
    let inbox = links.inbox.clone();
    ehttp::fetch(request, move |response| {
        let link = response.ok().filter(|r| r.ok).and_then(|r| pick_article(&r.bytes));
        inbox.lock().unwrap().push((id, link));
    });
}

fn receive_wiki_links(mut links: ResMut<WikiLinks>) {
    let arrived: Vec<_> = links.inbox.lock().unwrap().drain(..).collect();
    for (id, link) in arrived {
        links.found.insert(id, link);
    }
}

#[derive(Deserialize)]
struct Sparql {
    results: SparqlResults,
}
#[derive(Deserialize)]
struct SparqlResults {
    bindings: Vec<SparqlRow>,
}
#[derive(Deserialize)]
struct SparqlRow {
    a: SparqlValue,
}
#[derive(Deserialize)]
struct SparqlValue {
    value: String,
}

/// The article to link. Some IDs map to several (the ISS number is also on
/// its first module, "Zarya (ISS module)"); a title without a bracketed
/// qualifier is the main one, then the shortest wins.
pub fn pick_article(bytes: &[u8]) -> Option<String> {
    let answer: Sparql = serde_json::from_slice(bytes).ok()?;
    answer
        .results
        .bindings
        .into_iter()
        .map(|row| row.a.value)
        .filter(|url| url.starts_with(WIKIPEDIA_PREFIX) && url.len() > WIKIPEDIA_PREFIX.len() && !url.contains(['"', ' ']))
        .min_by_key(|url| (url.contains("_("), url.len(), url.clone()))
}

/// Percent-encodes everything except RFC 3986 unreserved characters.
pub fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_reserved_and_unicode() {
        assert_eq!(percent_encode("São Paulo&x=1"), "S%C3%A3o%20Paulo%26x%3D1");
    }

    #[test]
    fn parses_places_with_region_and_country() {
        let json = br#"{"results":[{"name":"Cardiff","latitude":51.48,"longitude":-3.18,"admin1":"Wales","country":"United Kingdom"},
            {"name":"Bad","latitude":95.0,"longitude":0.0}]}"#;
        let places = parse_places(json).unwrap();
        assert_eq!(places, vec![Place { label: "Cardiff, Wales, United Kingdom".into(), lat: 51.48, lon: -3.18 }]);
    }

    #[test]
    fn no_matches_is_empty_not_an_error() {
        assert_eq!(parse_places(br#"{"generationtime_ms":0.1}"#).unwrap(), vec![]);
    }

    #[test]
    fn picks_main_wikipedia_article_only() {
        let json = br#"{"results":{"bindings":[
            {"a":{"value":"https://en.wikipedia.org/wiki/Zarya_(ISS_module)"}},
            {"a":{"value":"https://evil.example/wiki/x"}},
            {"a":{"value":"https://en.wikipedia.org/wiki/International_Space_Station"}}]}}"#;
        assert_eq!(pick_article(json).unwrap(), "https://en.wikipedia.org/wiki/International_Space_Station");
    }

    #[test]
    fn missing_article_is_none() {
        assert_eq!(pick_article(br#"{"results":{"bindings":[]}}"#), None);
        assert_eq!(pick_article(b"not json"), None);
    }
}
