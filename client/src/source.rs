//! Where orbital data comes from. A trait (Strategy pattern) lets the app use
//! the Go backend normally, a saved JSON file offline, and fixtures in tests,
//! without the rest of the code knowing which.

use crate::catalog::SatcatRecord;
use crate::orbit::Satellite;

#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("HTTP request failed: {0}")]
    Http(#[from] ureq::Error),
    #[error("could not read file: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid OMM JSON: {0}")]
    Json(#[from] serde_json::Error),
}

pub trait SatelliteSource: Send + Sync {
    fn load(&self) -> Result<Vec<sgp4::Elements>, SourceError>;

    /// Catalogue details. Optional: sources without one return nothing and the
    /// UI shows "unknown".
    fn load_satcat(&self) -> Result<Vec<SatcatRecord>, SourceError> {
        Ok(Vec::new())
    }
}

/// Reads from our Go backend (`GET /api/gp`, `GET /api/satcat`).
pub struct HttpSource {
    /// e.g. `http://127.0.0.1:8787`
    pub base_url: String,
}

impl SatelliteSource for HttpSource {
    fn load(&self) -> Result<Vec<sgp4::Elements>, SourceError> {
        Ok(ureq::get(format!("{}/api/gp", self.base_url)).call()?.body_mut().read_json()?)
    }

    fn load_satcat(&self) -> Result<Vec<SatcatRecord>, SourceError> {
        Ok(ureq::get(format!("{}/api/satcat", self.base_url)).call()?.body_mut().read_json()?)
    }
}

/// Reads a CelesTrak-format JSON file saved on disk.
pub struct FileSource {
    pub path: std::path::PathBuf,
}

impl SatelliteSource for FileSource {
    fn load(&self) -> Result<Vec<sgp4::Elements>, SourceError> {
        let text = std::fs::read_to_string(&self.path)?;
        Ok(serde_json::from_str(&text)?)
    }
}

/// Picks a source from the command line: a path means file, a URL means the
/// backend at that address (a trailing `/api/gp` is accepted too).
pub fn from_arg(arg: Option<String>) -> Box<dyn SatelliteSource> {
    match arg {
        Some(a) if !a.starts_with("http") => Box::new(FileSource { path: a.into() }),
        Some(url) => Box::new(HttpSource {
            base_url: url.trim_end_matches('/').trim_end_matches("/api/gp").to_owned(),
        }),
        None => Box::new(HttpSource { base_url: "http://127.0.0.1:8787".into() }),
    }
}

/// Loads and converts elements, dropping any SGP4 can't handle.
pub fn load_satellites(source: &dyn SatelliteSource) -> Result<Vec<Satellite>, SourceError> {
    Ok(source.load()?.into_iter().filter_map(Satellite::new).collect())
}
