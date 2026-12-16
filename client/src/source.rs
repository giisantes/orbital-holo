//! Where orbital data comes from, loaded in the background so the window (or
//! web page) appears straight away and the satellites arrive a moment later.
//!
//! - Desktop: the Go backend (`/api/gp`, `/api/satcat`) or a saved JSON file.
//! - Web: `data/gp.json` and `data/satcat.json` published next to the page.

use crate::catalog::{Satcat, SatcatRecord};
use crate::orbit::Satellite;

/// A finished load: the satellites, plus their catalogue details if available.
pub struct Loaded {
    pub sats: Vec<Satellite>,
    pub satcat: Satcat,
    /// Something non-fatal went wrong (e.g. no catalogue); shown in the UI.
    pub warning: Option<String>,
}

pub type LoadResult = Result<Loaded, String>;

#[derive(Clone, Debug, PartialEq)]
pub enum DataSource {
    /// Orbital data and (optional) catalogue at these URLs.
    Http { gp_url: String, satcat_url: String },
    /// A saved CelesTrak GP JSON file, no catalogue. Desktop only.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    File(std::path::PathBuf),
}

impl DataSource {
    /// Desktop command-line argument: a path means a file; a URL means the
    /// backend at that address (a trailing `/api/gp` is accepted too).
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn from_arg(arg: Option<String>) -> Self {
        match arg {
            Some(a) if !a.starts_with("http") => Self::File(a.into()),
            Some(url) => Self::backend(url.trim_end_matches('/').trim_end_matches("/api/gp")),
            None => Self::backend("http://127.0.0.1:8787"),
        }
    }

    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn backend(base: &str) -> Self {
        Self::Http { gp_url: format!("{base}/api/gp"), satcat_url: format!("{base}/api/satcat") }
    }

    /// Files published alongside the web page by the scheduled GitHub Action.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn web() -> Self {
        Self::Http { gp_url: "data/gp.json".into(), satcat_url: "data/satcat.json".into() }
    }
}

pub fn parse_gp(bytes: &[u8]) -> Result<Vec<Satellite>, String> {
    let elements: Vec<sgp4::Elements> =
        serde_json::from_slice(bytes).map_err(|e| format!("orbital data isn't valid: {e}"))?;
    // Drop element sets SGP4 rejects (e.g. decayed objects).
    Ok(elements.into_iter().filter_map(Satellite::new).collect())
}

pub fn parse_satcat(bytes: &[u8]) -> Result<Satcat, String> {
    let records: Vec<SatcatRecord> =
        serde_json::from_slice(bytes).map_err(|e| format!("catalogue isn't valid: {e}"))?;
    Ok(Satcat::from_records(records))
}

/// Starts loading in the background; `done` is called once, from another
/// thread on desktop or from a browser callback on the web.
pub fn start(source: DataSource, done: impl FnOnce(LoadResult) + Send + 'static) {
    match source {
        DataSource::Http { gp_url, satcat_url } => {
            ehttp::fetch(ehttp::Request::get(&gp_url), move |res| {
                let sats = match res {
                    Ok(r) if r.ok => match parse_gp(&r.bytes) {
                        Ok(s) => s,
                        Err(e) => return done(Err(e)),
                    },
                    Ok(r) => return done(Err(format!("{gp_url} answered {} {}", r.status, r.status_text))),
                    Err(e) => return done(Err(format!("couldn't reach {gp_url}: {e}"))),
                };
                // The catalogue only adds detail: carry on without it if needed.
                ehttp::fetch(ehttp::Request::get(&satcat_url), move |res| {
                    let (satcat, warning) = match res.map_err(|e| e.to_string()).and_then(|r| {
                        if r.ok { parse_satcat(&r.bytes) } else { Err(format!("answered {}", r.status)) }
                    }) {
                        Ok(c) => (c, None),
                        Err(e) => (Satcat::default(), Some(format!("Catalogue unavailable ({e}); some details will show as unknown"))),
                    };
                    done(Ok(Loaded { sats, satcat, warning }));
                });
            });
        }
        DataSource::File(path) => {
            #[cfg(not(target_arch = "wasm32"))]
            std::thread::spawn(move || {
                let result = std::fs::read(&path)
                    .map_err(|e| format!("couldn't read {}: {e}", path.display()))
                    .and_then(|bytes| parse_gp(&bytes))
                    .map(|sats| Loaded { sats, satcat: Satcat::default(), warning: None });
                done(result);
            });
            #[cfg(target_arch = "wasm32")]
            done(Err(format!("files can't be opened on the web: {}", path.display())));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line_picks_the_right_source() {
        assert_eq!(DataSource::from_arg(None), DataSource::backend("http://127.0.0.1:8787"));
        assert_eq!(
            DataSource::from_arg(Some("http://example.com:9000/api/gp".into())),
            DataSource::backend("http://example.com:9000")
        );
        assert_eq!(DataSource::from_arg(Some("active.json".into())), DataSource::File("active.json".into()));
    }

    #[test]
    fn parse_errors_are_readable() {
        assert!(parse_gp(b"not json").err().unwrap().contains("orbital data"));
        assert!(parse_gp(b"[]").unwrap().is_empty());
        assert!(parse_satcat(b"{").err().unwrap().contains("catalogue"));
    }

    #[test]
    fn file_source_loads_in_the_background() {
        let dir = std::env::temp_dir().join("orbital-holo-test.json");
        std::fs::write(&dir, b"[]").unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        start(DataSource::File(dir), move |r| tx.send(r.map(|l| l.sats.len())).unwrap());
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), Ok(0));
    }

    /// Serves `routes` (path -> (status, body)) on a local port; returns its base URL.
    fn serve(routes: Vec<(&'static str, u16, &'static str)>) -> String {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                let path = line.split_whitespace().nth(1).unwrap_or("").to_owned();
                let (status, body) = routes
                    .iter()
                    .find(|(p, ..)| *p == path)
                    .map(|(_, s, b)| (*s, *b))
                    .unwrap_or((404, "not found"));
                let mut stream = stream;
                write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        base
    }

    fn load(source: DataSource) -> LoadResult {
        let (tx, rx) = std::sync::mpsc::channel();
        start(source, move |r| tx.send(r).unwrap());
        rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap()
    }

    const ISS: &str = r#"[{"OBJECT_NAME":"ISS (ZARYA)","OBJECT_ID":"1998-067A","EPOCH":"2020-07-12T21:16:01.000416","MEAN_MOTION":15.49507896,"ECCENTRICITY":0.0001052,"INCLINATION":51.6455,"RA_OF_ASC_NODE":200.5097,"ARG_OF_PERICENTER":12.5927,"MEAN_ANOMALY":347.5352,"EPHEMERIS_TYPE":0,"CLASSIFICATION_TYPE":"U","NORAD_CAT_ID":25544,"ELEMENT_SET_NO":999,"REV_AT_EPOCH":23587,"BSTAR":0.0049,"MEAN_MOTION_DOT":0.00000406,"MEAN_MOTION_DDOT":0}]"#;

    #[test]
    fn loads_orbits_and_catalogue_over_http() {
        let base = serve(vec![
            ("/api/gp", 200, ISS),
            ("/api/satcat", 200, r#"[{"NORAD_CAT_ID":25544,"OWNER":"ISS"}]"#),
        ]);
        let loaded = load(DataSource::backend(&base)).unwrap();
        assert_eq!(loaded.sats.len(), 1);
        assert_eq!(loaded.satcat.get(25544).unwrap().owner.as_deref(), Some("ISS"));
        assert!(loaded.warning.is_none());
    }

    #[test]
    fn missing_catalogue_is_a_warning_not_a_failure() {
        let base = serve(vec![("/api/gp", 200, ISS), ("/api/satcat", 503, "not loaded yet")]);
        let loaded = load(DataSource::backend(&base)).unwrap();
        assert_eq!(loaded.sats.len(), 1);
        assert!(loaded.warning.unwrap().contains("Catalogue unavailable"));
    }

    #[test]
    fn missing_orbital_data_is_a_readable_failure() {
        let base = serve(vec![("/api/gp", 503, "not loaded yet")]);
        assert!(load(DataSource::backend(&base)).err().unwrap().contains("503"));
    }
}
