//! CelesTrak SATCAT records: who launched a satellite, when, and what it is.
//! Joined to the orbital data by NORAD catalogue number. Pure data, no Bevy.

use std::collections::HashMap;

use serde::{Deserialize, Deserializer};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct SatcatRecord {
    #[serde(deserialize_with = "number_or_string")]
    pub norad_cat_id: u64,
    #[serde(default)]
    pub object_type: Option<String>,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub launch_date: Option<String>,
    #[serde(default)]
    pub launch_site: Option<String>,
    /// Radar cross-section in m², a rough size indicator.
    #[serde(default, deserialize_with = "opt_number_or_string")]
    pub rcs: Option<f64>,
}

/// Catalogue records by NORAD ID. Missing entries are normal (new objects,
/// classified ones) and the UI shows "unknown" for them.
#[derive(Default)]
pub struct Satcat(HashMap<u64, SatcatRecord>);

impl Satcat {
    pub fn from_records(records: Vec<SatcatRecord>) -> Self {
        Self(records.into_iter().map(|r| (r.norad_cat_id, r)).collect())
    }

    pub fn get(&self, norad_id: u64) -> Option<&SatcatRecord> {
        self.0.get(&norad_id)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
}

pub fn object_type_name(code: &str) -> &str {
    match code {
        "PAY" => "Payload",
        "R/B" => "Rocket body",
        "DEB" => "Debris",
        "UNK" => "Unknown",
        other => other,
    }
}

/// Plain-English owner for the most common CelesTrak codes; otherwise the code.
pub fn owner_name(code: &str) -> &str {
    match code {
        "US" => "United States",
        "PRC" => "China",
        "CIS" => "Russia / former USSR",
        "UK" => "United Kingdom",
        "FR" => "France",
        "JPN" => "Japan",
        "IND" => "India",
        "ESA" => "European Space Agency",
        "ISS" => "International Space Station partners",
        "GER" => "Germany",
        "IT" => "Italy",
        "CA" => "Canada",
        "SKOR" => "South Korea",
        "UAE" => "United Arab Emirates",
        "ISRA" => "Israel",
        "AUS" => "Australia",
        "BRAZ" => "Brazil",
        "SES" => "SES (Luxembourg)",
        "O3B" => "O3b Networks",
        "ITSO" => "Intelsat",
        "EUTE" => "Eutelsat",
        "GLOB" => "Globalstar",
        "ORB" => "Orbcomm",
        "IRID" => "Iridium",
        other => other,
    }
}

/// Rough size class from radar cross-section, as CelesTrak describes them.
pub fn size_class(rcs_m2: f64) -> &'static str {
    if rcs_m2 < 0.1 {
        "Small"
    } else if rcs_m2 < 1.0 {
        "Medium"
    } else {
        "Large"
    }
}

// CelesTrak has sent some numeric fields as strings in the past; accept both.
fn number_or_string<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum N {
        Num(u64),
        Str(String),
    }
    match N::deserialize(d)? {
        N::Num(n) => Ok(n),
        N::Str(s) => s.trim().parse().map_err(serde::de::Error::custom),
    }
}

fn opt_number_or_string<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum N {
        Num(f64),
        Str(String),
        Null,
    }
    Ok(match Option::<N>::deserialize(d)? {
        Some(N::Num(n)) => Some(n),
        Some(N::Str(s)) => s.trim().parse().ok(),
        Some(N::Null) | None => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_records_with_missing_and_stringly_fields() {
        let json = r#"[
            {"OBJECT_NAME":"ISS (ZARYA)","OBJECT_ID":"1998-067A","NORAD_CAT_ID":25544,
             "OBJECT_TYPE":"PAY","OWNER":"ISS","LAUNCH_DATE":"1998-11-20","LAUNCH_SITE":"TYMSC","RCS":399.0524},
            {"NORAD_CAT_ID":"99999","RCS":null},
            {"NORAD_CAT_ID":12345,"RCS":"0.05"}
        ]"#;
        let records: Vec<SatcatRecord> = serde_json::from_str(json).unwrap();
        let cat = Satcat::from_records(records);
        assert_eq!(cat.len(), 3);
        let iss = cat.get(25544).unwrap();
        assert_eq!(iss.launch_date.as_deref(), Some("1998-11-20"));
        assert_eq!(owner_name(iss.owner.as_deref().unwrap()), "International Space Station partners");
        assert_eq!(size_class(iss.rcs.unwrap()), "Large");
        assert!(cat.get(99999).unwrap().rcs.is_none());
        assert_eq!(cat.get(12345).unwrap().rcs, Some(0.05));
        assert!(cat.get(1).is_none());
    }

    #[test]
    fn unknown_codes_pass_through() {
        assert_eq!(object_type_name("R/B"), "Rocket body");
        assert_eq!(object_type_name("XYZ"), "XYZ");
        assert_eq!(owner_name("NEWCO"), "NEWCO");
    }
}
