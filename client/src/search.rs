//! Finding satellites by name, NORAD ID or international designator.
//! Pure ranking logic, tested without Bevy.

use crate::orbit::{Category, Satellite};

/// Best matches for `query`, most relevant first, as catalogue indices.
///
/// Ranking: exact match, then prefix, then substring; ties go to crewed
/// stations, then to shorter names (so "ISS" beats "ISS DEB"), then by index
/// for a stable order. Numbers match NORAD IDs by prefix; designators like
/// "1998-067" match by prefix.
pub fn search(sats: &[Satellite], query: &str, limit: usize) -> Vec<usize> {
    let q = query.trim().to_uppercase();
    if q.is_empty() {
        return Vec::new();
    }
    let is_number = q.chars().all(|c| c.is_ascii_digit());

    let mut hits: Vec<(u8, bool, usize, usize)> = sats
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let name = s.name.to_uppercase();
            let id = s.norad_id.to_string();
            let rank = if name == q || (is_number && id == q) {
                0
            } else if name.starts_with(&q)
                || (is_number && id.starts_with(&q))
                || s.international_designator().is_some_and(|d| d.to_uppercase().starts_with(&q))
            {
                1
            } else if name.contains(&q) {
                2
            } else {
                return None;
            };
            Some((rank, s.category != Category::Station, name.len(), i))
        })
        .collect();
    hits.sort_unstable();
    hits.into_iter().take(limit).map(|(.., i)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sat(name: &str, id: u64, designator: &str) -> Satellite {
        let json = format!(
            r#"{{"OBJECT_NAME":"{name}","OBJECT_ID":"{designator}","EPOCH":"2020-07-12T21:16:01.000416","MEAN_MOTION":15.49507896,"ECCENTRICITY":0.0001052,"INCLINATION":51.6455,"RA_OF_ASC_NODE":200.5097,"ARG_OF_PERICENTER":12.5927,"MEAN_ANOMALY":347.5352,"EPHEMERIS_TYPE":0,"CLASSIFICATION_TYPE":"U","NORAD_CAT_ID":{id},"ELEMENT_SET_NO":999,"REV_AT_EPOCH":23587,"BSTAR":0.0049,"MEAN_MOTION_DOT":0.00000406,"MEAN_MOTION_DDOT":0}}"#
        );
        Satellite::new(serde_json::from_str(&json).unwrap()).unwrap()
    }

    fn catalogue() -> Vec<Satellite> {
        vec![
            sat("ISS DEB", 50000, "1998-067XY"),
            sat("HUBBLE SPACE TELESCOPE", 20580, "1990-037B"),
            sat("ISS (ZARYA)", 25544, "1998-067A"),
            sat("NOAA 19", 33591, "2009-005A"),
        ]
    }

    #[test]
    fn name_search_prefers_stations_and_shorter_names() {
        let c = catalogue();
        assert_eq!(search(&c, "iss", 10), vec![2, 0], "station first, case-insensitive");
        assert_eq!(search(&c, "hubble", 10), vec![1]);
        assert_eq!(search(&c, "telescope", 10), vec![1], "substring match");
        assert!(search(&c, "voyager", 10).is_empty());
        assert!(search(&c, "   ", 10).is_empty());
    }

    #[test]
    fn numbers_and_designators_match() {
        let c = catalogue();
        assert_eq!(search(&c, "25544", 10), vec![2], "exact NORAD ID");
        assert!(search(&c, "2558", 10).is_empty());
        assert_eq!(search(&c, "1998-067", 10), vec![2, 0], "designator prefix");
    }

    #[test]
    fn respects_limit() {
        assert_eq!(search(&catalogue(), "a", 2).len(), 2);
    }
}
