//! Right-hand panel describing the selected satellite: what it is (catalogue),
//! where it is right now (live), and its orbit.

use bevy::prelude::*;
use bevy_egui::{EguiContexts, EguiPrimaryContextPass, egui};
use chrono::Utc;

use crate::catalog::{object_type_name, owner_name, size_class};
use crate::layout::{self, InfoPlacement};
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
    wiki: Res<crate::lookup::WikiLinks>,
    extras: Res<crate::extras::Extras>,
    advanced: Res<crate::advanced::Advanced>,
    mut conjunctions: ResMut<crate::conjunctions::Conjunctions>,
    mut export_status: ResMut<crate::export_ui::ExportStatus>,
) -> Result {
    rects.info = None;
    rects.model = None;
    let Some(index) = selection.selected else { return Ok(()) };
    if !fonts.0 {
        return Ok(());
    }
    let ctx = contexts.ctx_mut()?;
    let sat = &catalogue.0[index];
    let record = satcat.0.get(sat.norad_id);
    let now = Utc::now().naive_utc();
    let live = snapshot.states.get(index).copied().flatten().zip(snapshot.position_km(index, time.elapsed_secs_f64()))
        .map(|(state, position)| (orbit::subpoint(position, &now), state.speed_kms()));

    // Lay out only in the space the sidebar leaves, so the panels never overlap.
    let mut space = ctx.viewport_rect();
    if let Some(sidebar) = rects.sidebar {
        space.min.x = sidebar.right().min(space.max.x);
    }
    let mut root = egui::Ui::new(
        ctx.clone(),
        "info_viewport".into(),
        egui::UiBuilder::new().layer_id(egui::LayerId::background()).max_rect(space),
    );
    let frame = egui::Frame::new()
        .fill(PANEL_BG)
        .stroke(egui::Stroke::new(1.0, ACCENT.gamma_multiply(0.4)))
        .inner_margin(egui::Margin::same(14));

    let mut close = false;
    // Set by the close-approach list: select that object instead.
    let mut jump_to = None;
    let mut find_approaches = false;
    let mut export_message = None;
    let placement = layout::info_placement(space.width(), space.height());
    let panel = match placement {
        InfoPlacement::Right { width } => egui::Panel::right("info_panel").exact_size(width),
        InfoPlacement::Bottom { height } => egui::Panel::bottom("info_panel_bottom").exact_size(height),
    };
    let mut model_box = None;
    let shown = panel.resizable(false).frame(frame).show(&mut root, |ui| {
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(display(&sat.name, 15.0)).wrap());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = ui.button("×").on_hover_text("Close (Esc)").clicked();
            });
        });
        ui.separator();
        // The hologram model (model.rs) is drawn into this box. The bottom
        // sheet on small screens has no room for it.
        if matches!(placement, InfoPlacement::Right { .. }) && space.height() >= 520.0 {
            let width = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(egui::vec2(width, (width * 0.6).min(170.0)), egui::Sense::hover());
            ui.painter().rect_stroke(rect, 2.0, egui::Stroke::new(1.0, ACCENT.gamma_multiply(0.25)), egui::StrokeKind::Inside);
            model_box = Some(rect.shrink(1.0));
            ui.add_space(4.0);
        }

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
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

        if let Some(build) = extras.physical.get(&sat.norad_id) {
            let metres = |v: Option<f64>| v.map(|m| format!("{m:.1} m"));
            let rows: Vec<(&str, String)> = [
                // GCAT gives the launch mass of this catalogued piece: for the
                // ISS that's the first module, not the whole station.
                ("Mass at launch", build.mass_kg().map(crate::extras::format_mass)),
                ("Length", metres(build.length_m())),
                ("Diameter", metres(build.diameter_m())),
                ("Span", metres(build.span_m())),
                ("Shape", build.shape().map(str::to_owned)),
            ]
            .into_iter()
            .filter_map(|(k, v)| Some((k, v?)))
            .collect();
            if !rows.is_empty() {
                section(ui, "BUILD", &rows);
            }
        }

        if let Some(crew) = extras.crew.get(&sat.norad_id).filter(|c| !c.is_empty()) {
            ui.add_space(8.0);
            ui.label(display(&format!("ON BOARD ({})", crew.len()), 11.0));
            for member in crew {
                ui.horizontal_wrapped(|ui| {
                    ui.label(&member.name);
                    ui.label(egui::RichText::new(format!("{} · {}", member.role, member.expedition)).weak());
                });
            }
        }

        let (apogee, perigee) = sat.apogee_perigee_km();
        section(ui, "ORBIT", &[
            ("Period", format!("{:.1} min", sat.period_minutes())),
            ("Inclination", format!("{:.1}°", sat.inclination_deg())),
            ("Highest", format!("{apogee:.0} km")),
            ("Lowest", format!("{perigee:.0} km")),
            ("Data age", format_age_hours((now - sat.epoch()).num_minutes() as f64 / 60.0)),
        ]);

        if advanced.0 {
            let mut rows = crate::advanced::element_rows(sat, &now);
            rows.extend(crate::advanced::situation_rows(sat, &now));
            section(ui, "ADVANCED", &rows);

            ui.add_space(8.0);
            ui.label(display("EXPORT", 11.0));
            let stem = crate::export::slug(&sat.name);
            crate::export_ui::buttons(ui, &mut export_message, "elements (CSV)", &format!("{stem}-elements.csv"), || {
                crate::export::elements_csv(sat, &now)
            });
            crate::export_ui::buttons(ui, &mut export_message, "orbit (OMM)", &format!("{stem}.omm"), || {
                crate::export::omm_kvn(sat, &now)
            });
            crate::export_ui::show_status(ui, &export_status);

            ui.add_space(8.0);
            ui.label(display("CLOSE APPROACHES", 11.0));
            match close_approach_view(&conjunctions, index) {
                ApproachView::Idle => {
                    find_approaches = ui
                        .small_button("Find in the next 24 h")
                        .on_hover_text("Checks every object whose altitude overlaps this one's. Takes a little while.")
                        .clicked();
                }
                ApproachView::Searching(done) => {
                    ui.add(egui::ProgressBar::new(done).text("Checking the catalogue…"));
                }
                ApproachView::Done => {
                    ui.label(egui::RichText::new(format!(
                        "{} within {:.0} km, out of {} objects at overlapping altitudes",
                        conjunctions.results.len(),
                        crate::conjunctions::THRESHOLD_KM,
                        conjunctions.checked,
                    )).weak());
                    for approach in &conjunctions.results {
                        let Some(other) = catalogue.0.get(approach.index) else { continue };
                        let mins = (approach.time - now).num_minutes();
                        let when = format!("{} UTC · {}", approach.time.format("%H:%M:%S"), crate::above_me::format_until(mins));
                        if ui.link(&other.name).on_hover_text("Select this object").clicked() {
                            jump_to = Some(approach.index);
                        }
                        ui.label(egui::RichText::new(format!("{when}\n{}", crate::conjunctions::describe(approach))).weak().small());
                    }
                    ui.label(egui::RichText::new(
                        "A screening aid, not a collision warning: public orbital data is only good to a few km.",
                    ).weak().small());
                    find_approaches = ui.small_button("Search again").clicked();
                }
            }
        }

        ui.add_space(8.0);
        ui.label(display("FIND OUT MORE", 11.0));
        // Checked in lookup.rs to be an en.wikipedia.org article URL.
        if let Some(url) = wiki.get(sat.norad_id) {
            ui.hyperlink_to("Wikipedia", url).on_hover_text("What it is and what it's for");
        } else if wiki.is_loading(sat.norad_id) {
            ui.label(egui::RichText::new("Wikipedia…").weak());
        }
        for link in links::links_for(sat.norad_id) {
            // Opens in the default browser (new tab on the web build).
            ui.hyperlink_to(link.text, &link.url).on_hover_text(link.hint);
        }
        });
    });
    rects.info = Some(shown.response.rect);
    rects.model = model_box;
    if let Some(message) = export_message {
        export_status.0 = Some(message);
    }
    if find_approaches {
        conjunctions.start(index, &catalogue);
    }
    if let Some(other) = jump_to {
        selection.selected = Some(other);
    }
    if close {
        selection.selected = None;
    }
    Ok(())
}

/// What the close-approach section shows for the selected object.
#[derive(Debug, PartialEq)]
enum ApproachView {
    /// Nothing searched for this object yet.
    Idle,
    Searching(f32),
    Done,
}

fn close_approach_view(state: &crate::conjunctions::Conjunctions, selected: usize) -> ApproachView {
    if !state.is_for(selected) {
        return ApproachView::Idle;
    }
    match state.progress() {
        Some(done) => ApproachView::Searching(done),
        None => ApproachView::Done,
    }
}

fn section(ui: &mut egui::Ui, title: &str, rows: &[(&str, String)]) {
    ui.add_space(8.0);
    ui.label(display(title, 11.0));
    egui::Grid::new(title).num_columns(2).spacing([12.0, 3.0]).show(ui, |ui| {
        for (label, value) in rows {
            ui.label(egui::RichText::new(*label).weak());
            // Long values (e.g. owners) wrap rather than run off the panel.
            ui.add(egui::Label::new(value).wrap());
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
    fn close_approach_section_follows_the_selected_object() {
        use crate::conjunctions::Conjunctions;
        let mut state = Conjunctions::default();
        assert_eq!(close_approach_view(&state, 3), ApproachView::Idle);
        state.target = Some(3);
        assert_eq!(close_approach_view(&state, 3), ApproachView::Done);
        // Results for one object aren't shown under another.
        assert_eq!(close_approach_view(&state, 4), ApproachView::Idle);
    }

    #[test]
    fn formats_data_age() {
        assert_eq!(format_age_hours(0.25), "15 min");
        assert_eq!(format_age_hours(6.2), "6 h");
        assert_eq!(format_age_hours(72.0), "3 days");
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    /// Draws both panels the way the app does, in a window of the given size,
    /// and returns (sidebar rect, info panel rect). The two are separate Bevy
    /// systems with no fixed order, so `info_first` draws the info panel
    /// before the sidebar, using the sidebar's rect from the previous frame,
    /// exactly as `PanelRects` provides it.
    fn panels(w: f32, h: f32, info_first: bool) -> (egui::Rect, egui::Rect) {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
        let (mut side, mut info) = (None::<egui::Rect>, egui::Rect::NOTHING);
        let draw_side = |ctx: &egui::Context| {
            let mut a = egui::Ui::new(ctx.clone(), "a".into(),
                egui::UiBuilder::new().layer_id(egui::LayerId::background()).max_rect(ctx.viewport_rect()));
            egui::Panel::left("s").exact_size(layout::sidebar_width(w)).show(&mut a, |ui| { ui.label("x"); }).response.rect
        };
        let draw_info = |ctx: &egui::Context, side: Option<egui::Rect>| {
            let mut space = ctx.viewport_rect();
            if let Some(s) = side {
                space.min.x = s.right().min(space.max.x);
            }
            let mut b = egui::Ui::new(ctx.clone(), "b".into(),
                egui::UiBuilder::new().layer_id(egui::LayerId::background()).max_rect(space));
            let panel = match layout::info_placement(space.width(), space.height()) {
                InfoPlacement::Right { width } => egui::Panel::right("i").exact_size(width),
                InfoPlacement::Bottom { height } => egui::Panel::bottom("ib").exact_size(height),
            };
            panel.show(&mut b, |ui| { ui.label("y"); }).response.rect
        };
        for _ in 0..3 {
            ctx.begin_pass(egui::RawInput { screen_rect: Some(screen), ..Default::default() });
            if info_first {
                info = draw_info(&ctx, side);
                side = Some(draw_side(&ctx));
            } else {
                side = Some(draw_side(&ctx));
                info = draw_info(&ctx, side);
            }
            ctx.end_pass().textures_delta.clear();
        }
        (side.unwrap(), info)
    }

    #[test]
    fn panels_never_overlap_at_any_window_size_or_draw_order() {
        for info_first in [false, true] {
            for (w, h) in [(480.0, 1000.0), (700.0, 500.0), (1000.0, 700.0), (1920.0, 1080.0)] {
                let (side, info) = panels(w, h, info_first);
                let overlap = side.intersect(info);
                assert!(
                    overlap.width() <= 0.5 || overlap.height() <= 0.5,
                    "{w}x{h} info_first={info_first}: {side:?} vs {info:?}"
                );
                assert!(info.right() <= w + 0.5 && info.bottom() <= h + 0.5, "{w}x{h}: off screen {info:?}");
            }
        }
    }

    #[test]
    fn narrow_window_puts_info_along_the_bottom() {
        let (side, info) = panels(480.0, 1000.0, true);
        assert!(info.top() > 500.0, "should be a bottom sheet: {info:?}");
        assert!((info.left() - side.right()).abs() < 1.0, "starts where the sidebar ends: {info:?}");
    }
}
