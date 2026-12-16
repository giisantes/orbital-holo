//! Right-hand panel describing the selected satellite: what it is (catalogue),
//! where it is right now (live), and its orbit.

use bevy::prelude::*;
use bevy_egui::{EguiContexts, EguiPrimaryContextPass, egui};
use chrono::Utc;

use crate::catalog::{object_type_name, owner_name, size_class};
use crate::links;
use crate::orbit;
use crate::satellites::{Catalogue, SatcatIndex, Snapshot};
use crate::selection::Selection;
use crate::sidebar::{self, ACCENT, FontsReady, PANEL_BG, PanelRects, display};

pub struct InfoPanelPlugin;

impl Plugin for InfoPanelPlugin {
    fn build(&self, app: &mut App) {
        // Must run before fonts are installed in a frame; see sidebar::FontsReady.
        app.add_systems(EguiPrimaryContextPass, draw_info_panel.before(sidebar::install_fonts));
    }
}

fn draw_info_panel(
    mut contexts: EguiContexts,
    time: Res<Time>,
    fonts: Res<FontsReady>,
    catalogue: Res<Catalogue>,
    satcat: Res<SatcatIndex>,
    snapshot: Res<Snapshot>,
    mut selection: ResMut<Selection>,
    mut rects: ResMut<PanelRects>,
) -> Result {
    rects.info = None;
    let Some(index) = selection.selected else { return Ok(()) };
    if !fonts.0 {
        return Ok(());
    }
    let ctx = contexts.ctx_mut()?;
    let sat = &catalogue.0[index];
    let record = satcat.0.get(sat.norad_id);
    let now = Utc::now().naive_utc();
    let live = snapshot.states.get(index).copied().flatten().map(|state| {
        let dt = time.elapsed_secs_f64() - snapshot.taken_at;
        let position = state.extrapolate(dt);
        (orbit::subpoint(position, &now), state.speed_kms())
    });

    let mut root = egui::Ui::new(
        ctx.clone(),
        "info_viewport".into(),
        egui::UiBuilder::new()
            .layer_id(egui::LayerId::background())
            .max_rect(ctx.viewport_rect()),
    );
    let frame = egui::Frame::new()
        .fill(PANEL_BG)
        .stroke(egui::Stroke::new(1.0, ACCENT.gamma_multiply(0.4)))
        .inner_margin(egui::Margin::same(14));

    let mut close = false;
    let shown = egui::Panel::right("info_panel").resizable(false).exact_size(280.0).frame(frame).show(&mut root, |ui| {
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(display(&sat.name, 15.0)).wrap());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = ui.button("✕").on_hover_text("Close (Esc)").clicked();
            });
        });
        ui.separator();

        let unknown = || "Unknown".to_owned();
        section(ui, "IDENTITY", &[
            ("NORAD ID", sat.norad_id.to_string()),
            ("Designator", sat.international_designator().map(str::to_owned).unwrap_or_else(unknown)),
            ("Type", record.and_then(|r| r.object_type.as_deref()).map(|c| object_type_name(c).to_owned()).unwrap_or_else(unknown)),
            ("Owner", record.and_then(|r| r.owner.as_deref()).map(|c| owner_name(c).to_owned()).unwrap_or_else(unknown)),
            ("Launched", record.and_then(|r| r.launch_date.as_ref().map(|date| match &r.launch_site {
                Some(site) => format!("{date} ({site})"),
                None => date.clone(),
            })).unwrap_or_else(unknown)),
            ("Size", record.and_then(|r| r.rcs).map(|rcs| size_class(rcs).to_owned()).unwrap_or_else(unknown)),
        ]);

        match live {
            Some(((lat, lon, alt), speed)) => section(ui, "RIGHT NOW", &[
                ("Altitude", format!("{alt:.0} km")),
                ("Speed", format!("{speed:.2} km/s ({:.0} km/h)", speed * 3600.0)),
                ("Above", format_lat_lon(lat, lon)),
            ]),
            None => section(ui, "RIGHT NOW", &[("Position", "Unavailable".to_owned())]),
        }

        let (apogee, perigee) = sat.apogee_perigee_km();
        section(ui, "ORBIT", &[
            ("Period", format!("{:.1} min", sat.period_minutes())),
            ("Inclination", format!("{:.1}°", sat.inclination_deg())),
            ("Highest", format!("{apogee:.0} km")),
            ("Lowest", format!("{perigee:.0} km")),
            ("Data age", format_age_hours((now - sat.epoch()).num_minutes() as f64 / 60.0)),
        ]);

        ui.add_space(8.0);
        ui.label(display("FIND OUT MORE", 11.0));
        for link in links::links_for(sat.norad_id) {
            // Opens in the default browser (new tab on the web build).
            ui.hyperlink_to(link.text, &link.url).on_hover_text(link.hint);
        }
    });
    rects.info = Some(shown.response.rect);
    if close {
        selection.selected = None;
    }
    Ok(())
}

fn section(ui: &mut egui::Ui, title: &str, rows: &[(&str, String)]) {
    ui.add_space(8.0);
    ui.label(display(title, 11.0));
    egui::Grid::new(title).num_columns(2).spacing([12.0, 3.0]).show(ui, |ui| {
        for (label, value) in rows {
            ui.label(egui::RichText::new(*label).weak());
            ui.label(value);
            ui.end_row();
        }
    });
}

/// "51.6° N, 0.1° W" style.
pub fn format_lat_lon(lat: f64, lon: f64) -> String {
    let ns = if lat >= 0.0 { 'N' } else { 'S' };
    let ew = if lon >= 0.0 { 'E' } else { 'W' };
    format!("{:.1}° {ns}, {:.1}° {ew}", lat.abs(), lon.abs())
}

/// How old the orbital data is, in the largest sensible unit.
pub fn format_age_hours(hours: f64) -> String {
    if hours < 1.0 {
        format!("{:.0} min", (hours * 60.0).max(0.0))
    } else if hours < 48.0 {
        format!("{hours:.0} h")
    } else {
        format!("{:.0} days", hours / 24.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_coordinates_with_hemispheres() {
        assert_eq!(format_lat_lon(51.5, -0.12), "51.5° N, 0.1° W");
        assert_eq!(format_lat_lon(-33.9, 151.2), "33.9° S, 151.2° E");
    }

    #[test]
    fn formats_data_age() {
        assert_eq!(format_age_hours(0.25), "15 min");
        assert_eq!(format_age_hours(6.2), "6 h");
        assert_eq!(format_age_hours(72.0), "3 days");
    }
}
