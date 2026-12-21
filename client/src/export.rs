//! Export for people who want the numbers in their own tools: CSV for
//! spreadsheets and scripts, and OMM (the CCSDS Orbit Mean-Elements Message,
//! the standard successor to the two-line element set) for orbit software.
//!
//! Everything here builds text. `save` is the only part that touches the
//! outside world: a file in Downloads on desktop, a download in the browser.

use chrono::NaiveDateTime;

use crate::advanced;
use crate::orbit::Satellite;
use crate::passes::{Observer, Pass};
use crate::skychart::TrackPoint;

/// UTC, ISO 8601, to the millisecond.
fn iso(t: &NaiveDateTime) -> String {
    t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// One CSV field. Quoted when it holds a comma, quote or line break. Text
/// starting with `=`, `+`, `-` or `@` gets a leading apostrophe, so a
/// spreadsheet shows it as text and never runs it as a formula (object names
/// come from a public catalogue).
fn field(text: &str) -> String {
    let text = if text.starts_with(['=', '+', '-', '@']) { format!("'{text}") } else { text.to_owned() };
    if text.contains([',', '"', '\n', '\r']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text }
}

/// A safe file name stem from an object name: "ISS (ZARYA)" -> "iss-zarya".
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() { "object".to_owned() } else { out.chars().take(40).collect() }
}

/// The element set and the values derived from it, one per row.
pub fn elements_csv(sat: &Satellite, now: &NaiveDateTime) -> String {
    let e = sat.elements();
    let (apogee, perigee) = sat.apogee_perigee_km();
    let age = advanced::age_days(sat, now);
    let rows: [(&str, String, &str); 17] = [
        ("name", field(&sat.name), ""),
        ("norad_id", sat.norad_id.to_string(), ""),
        ("international_designator", field(sat.international_designator().unwrap_or("")), ""),
        ("epoch", iso(&e.datetime), "UTC"),
        ("mean_motion", format!("{:.8}", e.mean_motion), "rev/day"),
        ("eccentricity", format!("{:.7}", e.eccentricity), ""),
        ("inclination", format!("{:.4}", e.inclination), "deg"),
        ("raan", format!("{:.4}", e.right_ascension), "deg"),
        ("argument_of_perigee", format!("{:.4}", e.argument_of_perigee), "deg"),
        ("mean_anomaly", format!("{:.4}", e.mean_anomaly), "deg"),
        ("bstar", format!("{:e}", e.drag_term), "1/earth radii"),
        ("period", format!("{:.3}", sat.period_minutes()), "min"),
        ("apogee_altitude", format!("{apogee:.1}"), "km"),
        ("perigee_altitude", format!("{perigee:.1}"), "km"),
        ("data_age", format!("{age:.2}"), "days"),
        ("position_error_rough", format!("{:.0}", advanced::position_uncertainty_km(perigee, age)), "km"),
        ("exported", iso(now), "UTC"),
    ];
    let mut out = String::from("field,value,unit\n");
    for (name, value, unit) in rows {
        out.push_str(&format!("{name},{value},{unit}\n"));
    }
    out
}

/// The "What's above me?" results. `name_of` maps a pass to (name, NORAD ID).
pub fn passes_csv<'a>(obs: Observer, passes: &[Pass], name_of: impl Fn(&Pass) -> Option<(&'a str, u64)>) -> String {
    let mut out = String::from(
        "name,norad_id,observer_lat_deg,observer_lon_deg,rise_utc,set_utc,duration_min,\
         max_elevation_deg,rise_azimuth_deg,set_azimuth_deg,visible_to_eye\n",
    );
    for pass in passes {
        let Some((name, norad)) = name_of(pass) else { continue };
        out.push_str(&format!(
            "{},{norad},{:.2},{:.2},{},{},{:.1},{:.1},{:.1},{:.1},{}\n",
            field(name),
            obs.lat_deg,
            obs.lon_deg,
            iso(&pass.rise),
            iso(&pass.set),
            pass.duration_minutes(),
            pass.max_elevation_deg,
            pass.rise_azimuth_deg,
            pass.set_azimuth_deg,
            pass.visible_to_eye,
        ));
    }
    out
}

/// Where to point along one pass, for a telescope or tracking mount.
pub fn track_csv(sat: &Satellite, obs: Observer, points: &[TrackPoint]) -> String {
    let mut out = String::from(
        "name,norad_id,observer_lat_deg,observer_lon_deg,time_utc,azimuth_deg,elevation_deg,\
         ra_deg,dec_deg,ra_hms,range_km,sunlit\n",
    );
    for p in points {
        out.push_str(&format!(
            "{},{},{:.2},{:.2},{},{:.3},{:.3},{:.4},{:.4},{},{:.1},{}\n",
            field(&sat.name),
            sat.norad_id,
            obs.lat_deg,
            obs.lon_deg,
            iso(&p.time),
            p.azimuth_deg,
            p.elevation_deg,
            p.ra_deg,
            p.dec_deg,
            advanced::format_ra(p.ra_deg),
            p.range_km,
            p.sunlit,
        ));
    }
    out
}

/// The orbit as a CCSDS OMM in keyword=value notation (CCSDS 502.0-B-2).
/// Values are written with enough digits to give back the same orbit.
pub fn omm_kvn(sat: &Satellite, created: &NaiveDateTime) -> String {
    let e = sat.elements();
    let stamp = |t: &NaiveDateTime| t.format("%Y-%m-%dT%H:%M:%S%.6f").to_string();
    let class = match e.classification {
        sgp4::Classification::Unclassified => "U",
        sgp4::Classification::Classified => "C",
        sgp4::Classification::Secret => "S",
    };
    // OMM values are single-line: fold any stray line break in a name.
    let one_line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    [
        ("CCSDS_OMM_VERS", "2.0".to_owned()),
        ("CREATION_DATE", stamp(created)),
        ("ORIGINATOR", "Orbital Holo (elements from CelesTrak)".to_owned()),
        ("OBJECT_NAME", one_line(&sat.name)),
        ("OBJECT_ID", one_line(sat.international_designator().unwrap_or("UNKNOWN"))),
        ("CENTER_NAME", "EARTH".to_owned()),
        ("REF_FRAME", "TEME".to_owned()),
        ("TIME_SYSTEM", "UTC".to_owned()),
        ("MEAN_ELEMENT_THEORY", "SGP4".to_owned()),
        ("EPOCH", stamp(&e.datetime)),
        ("MEAN_MOTION", format!("{:?}", e.mean_motion)),
        ("ECCENTRICITY", format!("{:?}", e.eccentricity)),
        ("INCLINATION", format!("{:?}", e.inclination)),
        ("RA_OF_ASC_NODE", format!("{:?}", e.right_ascension)),
        ("ARG_OF_PERICENTER", format!("{:?}", e.argument_of_perigee)),
        ("MEAN_ANOMALY", format!("{:?}", e.mean_anomaly)),
        ("EPHEMERIS_TYPE", e.ephemeris_type.to_string()),
        ("CLASSIFICATION_TYPE", class.to_owned()),
        ("NORAD_CAT_ID", e.norad_id.to_string()),
        ("ELEMENT_SET_NO", e.element_set_number.to_string()),
        ("REV_AT_EPOCH", e.revolution_number.to_string()),
        ("BSTAR", format!("{:?}", e.drag_term)),
        ("MEAN_MOTION_DOT", format!("{:?}", e.mean_motion_dot)),
        ("MEAN_MOTION_DDOT", format!("{:?}", e.mean_motion_ddot)),
    ]
    .iter()
    .map(|(key, value)| format!("{key} = {value}\n"))
    .collect()
}

/// Saves `text` as `file_name` where the user will find it, and says where.
/// Desktop: the Downloads folder (or the current folder if there isn't one).
#[cfg(not(target_arch = "wasm32"))]
pub fn save(file_name: &str, text: &str) -> Result<String, String> {
    let downloads = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(|home| std::path::PathBuf::from(home).join("Downloads"))
        .filter(|dir| dir.is_dir());
    let path = downloads.unwrap_or_else(|| std::path::PathBuf::from(".")).join(file_name);
    std::fs::write(&path, text).map_err(|e| format!("Couldn't save {}: {e}", path.display()))?;
    Ok(format!("Saved {}", path.display()))
}

/// Web: hands the text to the browser as a download.
#[cfg(target_arch = "wasm32")]
pub fn save(file_name: &str, text: &str) -> Result<String, String> {
    use wasm_bindgen::JsCast;
    let fail = |_| "the browser wouldn't start the download".to_owned();
    let parts = js_sys::Array::of1(&wasm_bindgen::JsValue::from_str(text));
    let blob = web_sys::Blob::new_with_str_sequence(&parts).map_err(fail)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(fail)?;
    let document = web_sys::window().and_then(|w| w.document()).ok_or("no browser window")?;
    let link: web_sys::HtmlAnchorElement =
        document.create_element("a").map_err(fail)?.dyn_into().map_err(|_| "no link element".to_owned())?;
    link.set_href(&url);
    link.set_download(file_name);
    link.click();
    let _ = web_sys::Url::revoke_object_url(&url);
    Ok(format!("Downloaded {file_name}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn iss() -> Satellite {
        let json = r#"{"OBJECT_NAME":"ISS (ZARYA)","OBJECT_ID":"1998-067A","EPOCH":"2020-07-12T21:16:01.000416","MEAN_MOTION":15.49507896,"ECCENTRICITY":0.0001052,"INCLINATION":51.6455,"RA_OF_ASC_NODE":200.5097,"ARG_OF_PERICENTER":12.5927,"MEAN_ANOMALY":347.5352,"EPHEMERIS_TYPE":0,"CLASSIFICATION_TYPE":"U","NORAD_CAT_ID":25544,"ELEMENT_SET_NO":999,"REV_AT_EPOCH":23587,"BSTAR":0.0049,"MEAN_MOTION_DOT":0.00000406,"MEAN_MOTION_DDOT":0}"#;
        Satellite::new(serde_json::from_str(json).unwrap()).unwrap()
    }

    const LONDON: Observer = Observer { lat_deg: 51.5, lon_deg: -0.13 };

    #[test]
    fn fields_are_quoted_and_cannot_be_formulas() {
        assert_eq!(field("ISS (ZARYA)"), "ISS (ZARYA)");
        assert_eq!(field("A, B"), "\"A, B\"");
        assert_eq!(field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(field("=HYPERLINK(\"http://x\")"), "\"'=HYPERLINK(\"\"http://x\"\")\"");
        assert_eq!(field("+1"), "'+1");
        assert_eq!(field("@cmd"), "'@cmd");
    }

    #[test]
    fn file_names_are_tame() {
        assert_eq!(slug("ISS (ZARYA)"), "iss-zarya");
        assert_eq!(slug("../../etc/passwd"), "etc-passwd");
        assert_eq!(slug("***"), "object");
        assert!(slug(&"x".repeat(200)).len() <= 40);
    }

    #[test]
    fn omm_gives_back_the_same_orbit() {
        let sat = iss();
        let omm = omm_kvn(&sat, &sat.epoch());
        assert!(omm.starts_with("CCSDS_OMM_VERS = 2.0\n"));
        let kv: HashMap<&str, &str> = omm.lines().filter_map(|l| l.split_once(" = ")).collect();
        assert_eq!(kv["REF_FRAME"], "TEME");
        assert_eq!(kv["MEAN_ELEMENT_THEORY"], "SGP4");
        // Rebuild the element set from the message alone and fly both forward.
        let text = |k: &str| format!("\"{k}\":\"{}\"", kv[k]);
        let num = |k: &str| format!("\"{k}\":{}", kv[k]);
        let json = format!(
            "{{{}}}",
            [
                text("OBJECT_NAME"), text("OBJECT_ID"), text("EPOCH"), num("MEAN_MOTION"), num("ECCENTRICITY"),
                num("INCLINATION"), num("RA_OF_ASC_NODE"), num("ARG_OF_PERICENTER"), num("MEAN_ANOMALY"),
                num("EPHEMERIS_TYPE"), text("CLASSIFICATION_TYPE"), num("NORAD_CAT_ID"), num("ELEMENT_SET_NO"),
                num("REV_AT_EPOCH"), num("BSTAR"), num("MEAN_MOTION_DOT"), num("MEAN_MOTION_DDOT"),
            ]
            .join(",")
        );
        let again = Satellite::new(serde_json::from_str(&json).unwrap()).unwrap();
        let later = sat.epoch() + chrono::Duration::hours(30);
        assert_eq!(again.state_at(&later), sat.state_at(&later));
        assert_eq!(again.name, sat.name);
    }

    #[test]
    fn omm_values_stay_on_one_line() {
        let json = r#"{"OBJECT_NAME":"BAD\nREF_FRAME = EVIL","OBJECT_ID":"1998-067A","EPOCH":"2020-07-12T21:16:01.000416","MEAN_MOTION":15.49507896,"ECCENTRICITY":0.0001052,"INCLINATION":51.6455,"RA_OF_ASC_NODE":200.5097,"ARG_OF_PERICENTER":12.5927,"MEAN_ANOMALY":347.5352,"EPHEMERIS_TYPE":0,"CLASSIFICATION_TYPE":"U","NORAD_CAT_ID":25544,"ELEMENT_SET_NO":999,"REV_AT_EPOCH":23587,"BSTAR":0.0049,"MEAN_MOTION_DOT":0.00000406,"MEAN_MOTION_DDOT":0}"#;
        let sat = Satellite::new(serde_json::from_str(json).unwrap()).unwrap();
        let omm = omm_kvn(&sat, &sat.epoch());
        assert_eq!(omm.lines().filter(|l| l.starts_with("REF_FRAME")).count(), 1);
        assert_eq!(omm.lines().count(), 24);
    }

    #[test]
    fn elements_csv_has_a_row_per_value() {
        let sat = iss();
        let csv = elements_csv(&sat, &(sat.epoch() + chrono::Duration::days(2)));
        let rows: HashMap<&str, &str> = csv.lines().skip(1).filter_map(|l| l.split_once(',')).collect();
        assert_eq!(csv.lines().next(), Some("field,value,unit"));
        assert_eq!(rows["norad_id"], "25544,");
        assert_eq!(rows["inclination"], "51.6455,deg");
        assert_eq!(rows["data_age"], "2.00,days");
        assert!(csv.lines().all(|l| l.matches(',').count() == 2), "three columns throughout");
    }

    #[test]
    fn passes_and_track_csv_line_up_with_their_headers() {
        let sat = iss();
        let found = crate::passes::find_passes(0, &sat, LONDON, &sat.epoch(), 24.0, 60);
        let csv = passes_csv(LONDON, &found, |_| Some((sat.name.as_str(), sat.norad_id)));
        let columns = csv.lines().next().unwrap().matches(',').count();
        assert_eq!(csv.lines().count(), found.len() + 1);
        assert!(csv.lines().all(|l| l.matches(',').count() == columns));
        assert!(csv.lines().nth(1).unwrap().starts_with("ISS (ZARYA),25544,51.50,-0.13,2020-07-12T21:30:"));

        let points = crate::skychart::track_every(&sat, LONDON, &found[0], 30);
        let csv = track_csv(&sat, LONDON, &points);
        let columns = csv.lines().next().unwrap().matches(',').count();
        assert_eq!(csv.lines().count(), points.len() + 1);
        assert!(csv.lines().all(|l| l.matches(',').count() == columns));
    }
}
