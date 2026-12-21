//! "How to spot it": a chart of the observer's sky for one pass, with the
//! brightest stars, constellation lines and the satellite's track across them.
//!
//! The chart is a dome seen from below: the zenith in the middle, the horizon
//! as the outer circle, north at the top and east on the LEFT (as on any
//! star chart you hold over your head). Distance from the centre is
//! proportional to 90° minus elevation.
//!
//! Stars come from the Yale Bright Star Catalogue via d3-celestial (see
//! `data/LICENSE-d3-celestial`), J2000 positions. Precession since 2000 moves
//! stars by about a third of a degree, far below what the chart can show.

use std::sync::OnceLock;

use bevy::prelude::*;
use bevy_egui::{EguiContexts, EguiPrimaryContextPass, egui};
use chrono::{Duration, NaiveDateTime, TimeZone};
use serde::Deserialize;

use crate::{
    above_me::AboveMe,
    passes::{self, Observer, Pass},
    satellites::Catalogue,
    sidebar::{self, ACCENT, FontsReady, PANEL_BG},
};

const TRACK_STEP_SECS: i64 = 10;
/// Stars fainter than this aren't drawn: they'd clutter the chart and few
/// are visible from a town anyway.
const FAINTEST_MAG: f32 = 4.8;
const TRACK_COLOUR: egui::Color32 = egui::Color32::from_rgb(255, 160, 30);
/// A body this far away gives effectively the same direction from anywhere
/// on Earth, so stars can reuse the satellite look-angle code.
const STAR_DISTANCE_KM: f64 = 1.0e12;

pub struct SkyChartPlugin;

impl Plugin for SkyChartPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(EguiPrimaryContextPass, draw_chart.before(sidebar::install_fonts));
    }
}

#[derive(Deserialize)]
struct SkyData {
    stars: Vec<(f64, f64, f32)>,
    constellations: Vec<Constellation>,
}

#[derive(Deserialize)]
struct Constellation {
    name: String,
    rank: u8,
    lines: Vec<Vec<(f64, f64)>>,
}

fn sky() -> &'static SkyData {
    static SKY: OnceLock<SkyData> = OnceLock::new();
    SKY.get_or_init(|| serde_json::from_str(include_str!("../data/sky.json")).expect("bundled sky.json is valid"))
}

/// Unit-free direction of a star (right ascension and declination in degrees)
/// as a far-away point in the Earth-centred equatorial frame.
pub fn star_position(ra_deg: f64, dec_deg: f64) -> [f64; 3] {
    let (ra, dec) = (ra_deg.to_radians(), dec_deg.to_radians());
    [STAR_DISTANCE_KM * dec.cos() * ra.cos(), STAR_DISTANCE_KM * dec.cos() * ra.sin(), STAR_DISTANCE_KM * dec.sin()]
}

/// Chart position of an azimuth/elevation, in units of the chart radius
/// (x right, y down). Above the horizon it's inside the unit circle.
pub fn project(azimuth_deg: f64, elevation_deg: f64) -> egui::Vec2 {
    let r = ((90.0 - elevation_deg) / 90.0) as f32;
    let az = azimuth_deg.to_radians() as f32;
    // North up, east left.
    egui::vec2(-az.sin() * r, -az.cos() * r)
}

pub struct TrackPoint {
    pub time: NaiveDateTime,
    pub azimuth_deg: f64,
    pub elevation_deg: f64,
    /// Right ascension and declination of date, as seen from the observer.
    pub ra_deg: f64,
    pub dec_deg: f64,
    /// Distance from the observer.
    pub range_km: f64,
    /// In sunlight (and so able to shine), not in Earth's shadow.
    pub sunlit: bool,
}

/// The satellite's path across the sky from rise to set.
pub fn track(sat: &crate::orbit::Satellite, obs: Observer, pass: &Pass) -> Vec<TrackPoint> {
    track_every(sat, obs, pass, TRACK_STEP_SECS)
}

/// The same path at a chosen step. The first and last points are the exact
/// rise and set; the ones between fall on whole multiples of the step
/// (21:31:00, 21:31:30 ...), which is easier to follow by a clock.
pub fn track_every(sat: &crate::orbit::Satellite, obs: Observer, pass: &Pass, step_secs: i64) -> Vec<TrackPoint> {
    let step = step_secs.max(1);
    let mut times = vec![pass.rise];
    let first = pass.rise.and_utc().timestamp().div_euclid(step) * step + step;
    let mut t = chrono::DateTime::from_timestamp(first, 0).map(|d| d.naive_utc()).unwrap_or(pass.set);
    while t < pass.set {
        times.push(t);
        t += Duration::seconds(step);
    }
    if pass.set > pass.rise {
        times.push(pass.set);
    }
    times
        .into_iter()
        .filter_map(|t| {
            let state = sat.state_at(&t)?;
            let (azimuth_deg, elevation_deg) = passes::look_angles(obs, state.position_km, &t);
            let (ra_deg, dec_deg) = crate::advanced::ra_dec(obs, state.position_km, &t);
            let site = passes::observer_position(obs, &t);
            let range_km = (0..3).map(|i| (state.position_km[i] - site[i]).powi(2)).sum::<f64>().sqrt();
            let sunlit = passes::is_sunlit(state.position_km, passes::sun_position_km(&t));
            Some(TrackPoint { time: t, azimuth_deg, elevation_deg, ra_deg, dec_deg, range_km, sunlit })
        })
        .collect()
}

/// Plain-language directions: "Look NW at 21:31. It climbs to 86° (almost
/// overhead) at 21:34, passing near Ursa Major, and sets in the SE at 21:37."
pub fn directions(points: &[TrackPoint], pass: &Pass, near: Option<&str>) -> String {
    let local = |t: &NaiveDateTime| chrono::Local.from_utc_datetime(t).format("%H:%M").to_string();
    let Some(peak) = points.iter().max_by(|a, b| a.elevation_deg.total_cmp(&b.elevation_deg)) else {
        return String::new();
    };
    let height = match peak.elevation_deg {
        e if e >= 75.0 => " (almost overhead)",
        e if e >= 45.0 => " (high up)",
        e if e < 20.0 => " (low, keep the horizon clear)",
        _ => "",
    };
    let near = near.map(|n| format!(", passing near {n}")).unwrap_or_default();
    let mut text = format!(
        "Look {} at {}. It climbs to {:.0}°{height} in the {} at {}{near}, and sets in the {} at {}.",
        passes::compass(pass.rise_azimuth_deg),
        local(&pass.rise),
        peak.elevation_deg,
        passes::compass(peak.azimuth_deg),
        local(&peak.time),
        passes::compass(pass.set_azimuth_deg),
        local(&pass.set),
    );
    if let Some(dark) = points.iter().skip_while(|p| !p.sunlit).find(|p| !p.sunlit) {
        text.push_str(&format!(" It fades out at {} as it enters Earth's shadow.", local(&dark.time)));
    } else if !points.iter().any(|p| p.sunlit) {
        text.push_str(" It's in Earth's shadow the whole time, so you won't see it by eye.");
    }
    text
}

fn draw_chart(
    mut contexts: EguiContexts,
    fonts: Res<FontsReady>,
    catalogue: Res<Catalogue>,
    mut above: ResMut<AboveMe>,
    advanced: Res<crate::advanced::Advanced>,
    mut export_status: ResMut<crate::export_ui::ExportStatus>,
) -> Result {
    let (Some(pass), Some(obs)) = (above.chart.clone(), above.observer) else { return Ok(()) };
    if !fonts.0 {
        return Ok(());
    }
    let Some(sat) = catalogue.0.get(pass.index) else {
        above.chart = None;
        return Ok(());
    };
    let ctx = contexts.ctx_mut()?;
    let points = track(sat, obs, &pass);
    let peak_time = points.iter().max_by(|a, b| a.elevation_deg.total_cmp(&b.elevation_deg)).map(|p| p.time).unwrap_or(pass.rise);

    let mut open = true;
    let mut status = None;
    egui::Window::new(sidebar::display("HOW TO SPOT IT", 12.0))
        .id(egui::Id::new("sky_chart"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(360.0)
        .frame(egui::Frame::window(&ctx.global_style()).fill(PANEL_BG))
        .show(ctx, |ui| {
            ui.label(egui::RichText::new(&sat.name).color(ACCENT).strong());
            let size = ui.available_width().min(ctx.content_rect().height() - 200.0).clamp(220.0, 400.0);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
            let near = paint(ui.painter_at(rect.expand(2.0)), rect, obs, &peak_time, &points);
            ui.add_space(4.0);
            ui.label(directions(&points, &pass, near.as_deref()));
            if advanced.0 {
                advanced_details(ui, sat, obs, &peak_time);
                pointing_table(ui, sat, obs, &pass, &mut status);
            }
            ui.label(
                egui::RichText::new("Hold the chart over your head with north at the top. Stars shown as they'll be at the highest point.")
                    .weak()
                    .small(),
            );
        });
    if let Some(message) = status {
        export_status.0 = Some(message);
    }
    if !open {
        above.chart = None;
    }
    Ok(())
}

/// RA/Dec and expected error at the highest point, for pointing a telescope.
fn advanced_details(ui: &mut egui::Ui, sat: &crate::orbit::Satellite, obs: Observer, peak: &NaiveDateTime) {
    use crate::advanced as adv;
    let Some(state) = sat.state_at(peak) else { return };
    let (ra, dec) = adv::ra_dec(obs, state.position_km, peak);
    let site = passes::observer_position(obs, peak);
    let range = (0..3).map(|i| (state.position_km[i] - site[i]).powi(2)).sum::<f64>().sqrt();
    let speed = state.velocity_kms.iter().map(|v| v * v).sum::<f64>().sqrt();
    let (_, perigee) = sat.apogee_perigee_km();
    let sigma = adv::position_uncertainty_km(perigee, adv::age_days(sat, &chrono::Utc::now().naive_utc()));
    let (secs, deg) = adv::pass_uncertainty(sigma, speed, range);
    ui.add_space(4.0);
    egui::Grid::new("sky_chart_advanced").num_columns(2).spacing([12.0, 2.0]).show(ui, |ui| {
        for (k, v) in [
            ("At peak (UTC)", peak.format("%H:%M:%S").to_string()),
            ("RA / Dec (of date)", format!("{}  {:+.2}°", adv::format_ra(ra), dec)),
            ("Range", format!("{range:.0} km")),
            ("Expected error", format!("≈ ±{secs:.0} s, ±{deg:.2}° (rough)")),
        ] {
            ui.label(egui::RichText::new(k).weak());
            ui.label(v);
            ui.end_row();
        }
    });
}

/// Seconds between rows of the pointing table and its CSV.
pub const POINTING_STEP_SECS: i64 = 30;

/// Where to point at regular steps along the pass, for telescope users, with
/// the same rows as CSV.
fn pointing_table(
    ui: &mut egui::Ui,
    sat: &crate::orbit::Satellite,
    obs: Observer,
    pass: &Pass,
    status: &mut Option<String>,
) {
    let rows = track_every(sat, obs, pass, POINTING_STEP_SECS);
    egui::CollapsingHeader::new("Pointing along the pass").id_salt("pointing_table").show(ui, |ui| {
        egui::ScrollArea::vertical().max_height(150.0).id_salt("pointing_rows").show(ui, |ui| {
            egui::Grid::new("pointing_grid").num_columns(5).spacing([10.0, 2.0]).striped(true).show(ui, |ui| {
                for heading in ["UTC", "Az", "El", "RA", "Dec"] {
                    ui.label(egui::RichText::new(heading).weak().small());
                }
                ui.end_row();
                for row in pointing_rows(&rows) {
                    for cell in row {
                        ui.label(egui::RichText::new(cell).small().monospace());
                    }
                    ui.end_row();
                }
            });
        });
        let name = format!("{}-pass-{}.csv", crate::export::slug(&sat.name), pass.rise.format("%Y%m%d-%H%M"));
        crate::export_ui::buttons(ui, status, "track (CSV)", &name, || crate::export::track_csv(sat, obs, &rows));
        ui.label(egui::RichText::new("RA/Dec are of date, as seen from your location. Times are UTC.").weak().small());
    });
}

/// The table's cells: time, azimuth, elevation, right ascension, declination.
pub fn pointing_rows(points: &[TrackPoint]) -> Vec<[String; 5]> {
    points
        .iter()
        .map(|p| {
            [
                p.time.format("%H:%M:%S").to_string(),
                format!("{:05.1}°", p.azimuth_deg),
                format!("{:4.1}°", p.elevation_deg),
                crate::advanced::format_ra(p.ra_deg),
                format!("{:+06.2}°", p.dec_deg),
            ]
        })
        .collect()
}

/// Draws the chart and returns the constellation the track passes closest
/// to at its peak, for the directions.
fn paint(
    painter: egui::Painter,
    rect: egui::Rect,
    obs: Observer,
    time: &NaiveDateTime,
    points: &[TrackPoint],
) -> Option<String> {
    let centre = rect.center();
    let radius = rect.width() * 0.5 - 16.0;
    let at = |az: f64, el: f64| centre + project(az, el) * radius;
    let look = |ra: f64, dec: f64| passes::look_angles(obs, star_position(ra, dec), time);
    let faint = egui::Color32::from_rgb(60, 90, 110);

    painter.circle_filled(centre, radius, egui::Color32::from_rgb(2, 10, 22));
    for el in [30.0, 60.0] {
        painter.circle_stroke(centre, radius * (90.0 - el) / 90.0, egui::Stroke::new(0.5, faint.gamma_multiply(0.6)));
    }

    // Constellation lines, clipped to the sky above the horizon.
    let sky = sky();
    let mut peak_label: Option<(f32, String)> = None;
    let peak = points.iter().max_by(|a, b| a.elevation_deg.total_cmp(&b.elevation_deg));
    for c in &sky.constellations {
        let mut sum = egui::Vec2::ZERO;
        let mut count = 0.0;
        for line in &c.lines {
            let projected: Vec<_> = line.iter().map(|&(ra, dec)| look(ra, dec)).collect();
            for pair in projected.windows(2) {
                if pair[0].1 > 0.0 && pair[1].1 > 0.0 {
                    painter.line_segment(
                        [at(pair[0].0, pair[0].1), at(pair[1].0, pair[1].1)],
                        egui::Stroke::new(0.7, faint),
                    );
                }
            }
            for &(az, el) in &projected {
                if el > 0.0 {
                    sum += at(az, el).to_vec2();
                    count += 1.0;
                }
            }
        }
        if count >= 2.0 {
            let label_at = (sum / count).to_pos2();
            if c.rank == 1 {
                painter.text(label_at, egui::Align2::CENTER_CENTER, &c.name, egui::FontId::proportional(9.5), faint.gamma_multiply(1.4));
            }
            if let Some(p) = peak {
                let d = label_at.distance(at(p.azimuth_deg, p.elevation_deg));
                if d < radius * 0.35 && peak_label.as_ref().is_none_or(|(best, _)| d < *best) {
                    peak_label = Some((d, c.name.clone()));
                }
            }
        }
    }

    for &(ra, dec, mag) in &sky.stars {
        if mag > FAINTEST_MAG {
            continue;
        }
        let (az, el) = look(ra, dec);
        if el > 0.0 {
            let size = (3.2 - mag * 0.55).max(0.6);
            painter.circle_filled(at(az, el), size, egui::Color32::from_gray(((255.0 - mag * 25.0) as u8).max(120)));
        }
    }

    // Horizon and compass points (east on the left: we're looking up).
    painter.circle_stroke(centre, radius, egui::Stroke::new(1.0, ACCENT.gamma_multiply(0.6)));
    for (az, label) in [(0.0, "N"), (90.0, "E"), (180.0, "S"), (270.0, "W")] {
        let pos = centre + project(az, 0.0) * (radius + 9.0);
        painter.text(pos, egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(12.0), ACCENT);
    }

    // The track: solid while sunlit, faint once in shadow.
    for pair in points.windows(2) {
        let colour = if pair[0].sunlit { TRACK_COLOUR } else { TRACK_COLOUR.gamma_multiply(0.25) };
        painter.line_segment(
            [at(pair[0].azimuth_deg, pair[0].elevation_deg), at(pair[1].azimuth_deg, pair[1].elevation_deg)],
            egui::Stroke::new(2.0, colour),
        );
    }
    // Time labels at round times, about six along the track, and an arrow for
    // the direction of travel.
    let font = egui::FontId::proportional(9.5);
    let every = label_interval_secs(points.first().zip(points.last()).map_or(0, |(a, b)| (b.time - a.time).num_seconds()));
    let slot = |p: &TrackPoint| p.time.and_utc().timestamp().div_euclid(every);
    for p in points.windows(2).filter(|w| slot(&w[1]) != slot(&w[0])).map(|w| &w[1]) {
        let pos = at(p.azimuth_deg, p.elevation_deg);
        painter.circle_filled(pos, 2.0, TRACK_COLOUR);
        let local = chrono::Local.from_utc_datetime(&p.time).format("%H:%M").to_string();
        painter.text(pos + egui::vec2(5.0, -5.0), egui::Align2::LEFT_BOTTOM, local, font.clone(), TRACK_COLOUR);
    }
    if let [.., a, b] = points {
        let (from, to) = (at(a.azimuth_deg, a.elevation_deg), at(b.azimuth_deg, b.elevation_deg));
        painter.arrow(from, (to - from).normalized() * 10.0, egui::Stroke::new(2.0, TRACK_COLOUR));
    }
    if let Some(p) = peak {
        painter.circle_stroke(at(p.azimuth_deg, p.elevation_deg), 5.0, egui::Stroke::new(1.5, TRACK_COLOUR));
    }
    peak_label.map(|(_, name)| name)
}

/// Spacing of the time labels: a round number of minutes giving about six.
pub fn label_interval_secs(duration_secs: i64) -> i64 {
    [1, 2, 5, 10, 15, 30, 60, 120]
        .into_iter()
        .map(|m| m * 60)
        .find(|&step| duration_secs / step <= 6)
        .unwrap_or(240 * 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chart_puts_zenith_in_the_middle_and_east_on_the_left() {
        assert!(project(123.0, 90.0).length() < 1e-6);
        let north = project(0.0, 0.0);
        let east = project(90.0, 0.0);
        assert!((north - egui::vec2(0.0, -1.0)).length() < 1e-6);
        assert!((east - egui::vec2(-1.0, 0.0)).length() < 1e-6);
    }

    fn iss_pass() -> (crate::orbit::Satellite, Observer, Pass) {
        let json = r#"{"OBJECT_NAME":"ISS (ZARYA)","OBJECT_ID":"1998-067A","EPOCH":"2020-07-12T21:16:01.000416","MEAN_MOTION":15.49507896,"ECCENTRICITY":0.0001052,"INCLINATION":51.6455,"RA_OF_ASC_NODE":200.5097,"ARG_OF_PERICENTER":12.5927,"MEAN_ANOMALY":347.5352,"EPHEMERIS_TYPE":0,"CLASSIFICATION_TYPE":"U","NORAD_CAT_ID":25544,"ELEMENT_SET_NO":999,"REV_AT_EPOCH":23587,"BSTAR":0.0049,"MEAN_MOTION_DOT":0.00000406,"MEAN_MOTION_DDOT":0}"#;
        let sat = crate::orbit::Satellite::new(serde_json::from_str(json).unwrap()).unwrap();
        let obs = Observer { lat_deg: 51.5, lon_deg: -0.13 };
        // The second pass after the epoch is the near-overhead one (86 degrees).
        let pass = passes::find_passes(0, &sat, obs, &sat.epoch(), 24.0, 60).remove(1);
        (sat, obs, pass)
    }

    #[test]
    fn pointing_rows_run_from_rise_to_set_on_round_times() {
        let (sat, obs, pass) = iss_pass();
        let points = track_every(&sat, obs, &pass, 30);
        assert_eq!(points.first().unwrap().time, pass.rise);
        assert_eq!(points.last().unwrap().time, pass.set);
        let inner = &points[1..points.len() - 1];
        assert!(inner.iter().all(|p| p.time.and_utc().timestamp() % 30 == 0), "whole half-minutes");
        assert!(points.windows(2).all(|w| w[0].time < w[1].time && (w[1].time - w[0].time).num_seconds() <= 30));
        // Rise and set sit on the 10 degree mask; the peak matches the pass.
        assert!((points[0].elevation_deg - passes::MIN_ELEVATION_DEG).abs() < 1.0);
        let peak = points.iter().map(|p| p.elevation_deg).fold(0.0, f64::max);
        assert!(peak <= pass.max_elevation_deg + 0.01 && peak > pass.max_elevation_deg - 12.0, "peak {peak}");
    }

    #[test]
    fn pointing_is_consistent_between_the_two_coordinate_systems() {
        // A star at the track's RA/Dec must appear at the track's az/el: the
        // table's two halves describe the same direction.
        let (sat, obs, pass) = iss_pass();
        for p in track_every(&sat, obs, &pass, 60) {
            let (az, el) = passes::look_angles(obs, star_position(p.ra_deg, p.dec_deg), &p.time);
            assert!((el - p.elevation_deg).abs() < 0.01, "elevation {el} vs {}", p.elevation_deg);
            let d_az = (az - p.azimuth_deg + 540.0).rem_euclid(360.0) - 180.0;
            assert!(d_az.abs() * p.elevation_deg.to_radians().cos() < 0.01, "azimuth {az} vs {}", p.azimuth_deg);
            // The ISS is never nearer than its altitude or beyond its horizon.
            assert!((380.0..1600.0).contains(&p.range_km), "range {}", p.range_km);
        }
    }

    #[test]
    fn pointing_rows_are_fixed_width() {
        let (sat, obs, pass) = iss_pass();
        let rows = pointing_rows(&track_every(&sat, obs, &pass, 30));
        assert!(rows.len() > 8);
        assert!(rows.iter().all(|r| r[0].len() == 8 && r[1].chars().count() == 6 && r[3].len() == 11));
    }

    #[test]
    fn about_six_time_labels() {
        assert_eq!(label_interval_secs(6 * 60), 60);
        assert_eq!(label_interval_secs(10 * 60), 120);
        assert_eq!(label_interval_secs(4 * 3600), 60 * 60);
    }

    #[test]
    fn bundled_sky_data_loads() {
        let sky = sky();
        assert!(sky.stars.len() > 1000);
        assert_eq!(sky.constellations.len(), 89);
    }

    #[test]
    fn polaris_stands_at_the_observers_latitude_due_north() {
        // Polaris: RA 37.95°, Dec +89.26°. From Cardiff it's 51.5° up, ±1°.
        let obs = Observer { lat_deg: 51.48, lon_deg: -3.18 };
        let t = chrono::NaiveDate::from_ymd_opt(2026, 12, 17).unwrap().and_hms_opt(22, 0, 0).unwrap();
        let (az, el) = passes::look_angles(obs, star_position(37.95, 89.26), &t);
        assert!((el - 51.48).abs() < 1.0, "elevation {el}");
        assert!(!(2.0..358.0).contains(&az), "azimuth {az}");
    }

    #[test]
    fn orion_is_up_on_a_winter_evening_and_down_in_summer() {
        // Betelgeuse: RA 88.79°, Dec +7.41°, seen from London at 22:00 UTC.
        let obs = Observer { lat_deg: 51.5, lon_deg: 0.0 };
        let at = |m, d| chrono::NaiveDate::from_ymd_opt(2026, m, d).unwrap().and_hms_opt(22, 0, 0).unwrap();
        let el = |t| passes::look_angles(obs, star_position(88.79, 7.41), &t).1;
        assert!(el(at(12, 17)) > 15.0);
        assert!(el(at(6, 17)) < 0.0);
    }
}
