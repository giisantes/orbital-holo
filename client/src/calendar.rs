//! "Add to calendar" for a pass: an iCalendar (.ics) file with the pass
//! times, where to look, and a reminder ten minutes before.
//!
//! On the web the file is handed to the browser as a download (phones offer
//! to add it to the calendar); on desktop it's written to ~/Downloads.

use chrono::NaiveDateTime;

const REMINDER_MINUTES: u32 = 10;

/// Builds the .ics text (RFC 5545). `now` stamps the event.
pub fn pass_event(
    name: &str,
    norad_id: u64,
    rise: &NaiveDateTime,
    set: &NaiveDateTime,
    directions: &str,
    now: &NaiveDateTime,
) -> String {
    let stamp = |t: &NaiveDateTime| t.format("%Y%m%dT%H%M%SZ").to_string();
    let lines = [
        "BEGIN:VCALENDAR".to_string(),
        "VERSION:2.0".into(),
        "PRODID:-//orbital-holo//pass//EN".into(),
        "CALSCALE:GREGORIAN".into(),
        "BEGIN:VEVENT".into(),
        format!("UID:{norad_id}-{}@orbital-holo", stamp(rise)),
        format!("DTSTAMP:{}", stamp(now)),
        format!("DTSTART:{}", stamp(rise)),
        format!("DTEND:{}", stamp(set)),
        format!("SUMMARY:{}", escape(&format!("{name} passes overhead"))),
        format!(
            "DESCRIPTION:{}",
            escape(&format!(
                "{directions}\n\nPredicted by Orbital Holo. Times can shift by a minute or so as orbits change."
            ))
        ),
        "BEGIN:VALARM".into(),
        "ACTION:DISPLAY".into(),
        format!(
            "DESCRIPTION:{}",
            escape(&format!("{name} in {REMINDER_MINUTES} minutes"))
        ),
        format!("TRIGGER:-PT{REMINDER_MINUTES}M"),
        "END:VALARM".into(),
        "END:VEVENT".into(),
        "END:VCALENDAR".into(),
    ];
    lines
        .iter()
        .map(|l| fold(l))
        .collect::<Vec<_>>()
        .join("\r\n")
        + "\r\n"
}

/// File name for the download: "iss-zarya-pass-2026-12-18-0235.ics".
pub fn file_name(name: &str, rise: &NaiveDateTime) -> String {
    let slug: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    format!("{slug}-pass-{}.ics", rise.format("%Y-%m-%d-%H%M"))
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace('\n', "\\n")
}

/// Lines longer than 75 bytes continue on the next line after a space,
/// never splitting a UTF-8 character.
fn fold(line: &str) -> String {
    let mut out = String::new();
    let mut len = 0;
    for c in line.chars() {
        if len + c.len_utf8() > 75 {
            out.push_str("\r\n ");
            len = 1;
        }
        out.push(c);
        len += c.len_utf8();
    }
    out
}

/// Hands the file to the user. Returns where it went, for the status line.
pub fn save(file_name: &str, ics: &str) -> Result<String, String> {
    #[cfg(target_arch = "wasm32")]
    {
        download(file_name, ics).map_err(|e| format!("{e:?}"))?;
        Ok("Downloaded: open it to add to your calendar".into())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let dir = std::env::var_os("HOME")
            .map(|h| std::path::PathBuf::from(h).join("Downloads"))
            .filter(|d| d.is_dir())
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let path = dir.join(file_name);
        std::fs::write(&path, ics).map_err(|e| e.to_string())?;
        Ok(format!("Saved to {}", path.display()))
    }
}

#[cfg(target_arch = "wasm32")]
fn download(file_name: &str, ics: &str) -> Result<(), wasm_bindgen::JsValue> {
    use wasm_bindgen::JsCast;
    let parts = js_sys::Array::of1(&wasm_bindgen::JsValue::from_str(ics));
    let options = web_sys::BlobPropertyBag::new();
    options.set_type("text/calendar");
    let blob = web_sys::Blob::new_with_str_sequence_and_options(&parts, &options)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob)?;
    let document = web_sys::window()
        .and_then(|w| w.document())
        .ok_or("no document")?;
    let link: web_sys::HtmlAnchorElement = document.create_element("a")?.dyn_into()?;
    link.set_href(&url);
    link.set_download(file_name);
    link.click();
    web_sys::Url::revoke_object_url(&url)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(h: u32, m: u32) -> NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2026, 12, 18)
            .unwrap()
            .and_hms_opt(h, m, 0)
            .unwrap()
    }

    #[test]
    fn event_has_times_alarm_and_escaped_text() {
        let ics = pass_event(
            "ISS (ZARYA)",
            25544,
            &t(2, 35),
            &t(2, 41),
            "Look NE, then W; it's bright",
            &t(1, 0),
        );
        assert!(ics.starts_with("BEGIN:VCALENDAR\r\n"));
        assert!(ics.contains("DTSTART:20261218T023500Z\r\n"));
        assert!(ics.contains("DTEND:20261218T024100Z\r\n"));
        assert!(ics.contains("TRIGGER:-PT10M"));
        assert!(ics.contains("Look NE\\, then W\\; it's bright"));
        assert!(ics.lines().all(|l| l.len() <= 76), "folded");
        assert!(ics.ends_with("END:VCALENDAR\r\n"));
    }

    #[test]
    fn folding_keeps_utf8_whole() {
        let long = "X".repeat(74) + "°°°";
        let folded = fold(&long);
        assert!(folded.split("\r\n ").all(|part| part.len() <= 75));
        assert_eq!(folded.replace("\r\n ", ""), long);
    }

    #[test]
    fn safe_file_name() {
        assert_eq!(
            file_name("ISS (ZARYA)", &t(2, 35)),
            "iss-zarya-pass-2026-12-18-0235.ics"
        );
    }
}
