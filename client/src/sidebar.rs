//! Collapsible left sidebar: layer toggles and controls help.
//!
//! The sidebar only edits `ViewFilter`; the satellite systems read it. Keeping
//! the UI as a thin view over shared state means the keyboard shortcuts and
//! the checkboxes can never disagree.

use bevy::prelude::*;
use chrono::TimeZone;
use bevy_egui::{EguiContexts, EguiPlugin, EguiPrimaryContextPass, egui};

use crate::above_me::{self, AboveMe, GeoInbox};
use crate::camera::{AutoRotate, FlyTo};
use crate::layout;
use crate::search;
use crate::selection::Selection;
use crate::orbit::Category;
use crate::satellites::{Catalogue, LoadStatus, ViewFilter};

/// Orbitron for headings (it gets hard to read small) and Exo 2 for body text.
/// Both SIL Open Font License (see assets/fonts/OFL-*.txt), embedded so the app
/// ships as one binary.
const ORBITRON: &[u8] = include_bytes!("../assets/fonts/Orbitron.ttf");
const EXO2: &[u8] = include_bytes!("../assets/fonts/Exo2.ttf");
const DISPLAY_FONT: &str = "orbitron";
const BODY_FONT: &str = "exo2";

pub const ACCENT: egui::Color32 = egui::Color32::from_rgb(0x00, 0xFF, 0xFF);
// Opaque: the globe is no longer drawn behind the panels (see fit_camera_to_visible_area).
pub const PANEL_BG: egui::Color32 = egui::Color32::from_rgb(0, 12, 18);

/// Screen rectangles (logical pixels) of the egui panels this frame. The
/// globe ignores presses and releases inside them, so clicking a link or
/// button in a panel never also counts as a click on the globe behind it.
/// Tracked here rather than relying only on egui's "wants pointer" flags.
#[derive(Resource, Default)]
pub struct PanelRects {
    pub sidebar: Option<egui::Rect>,
    pub open_button: Option<egui::Rect>,
    pub info: Option<egui::Rect>,
    /// Box inside the info panel where the hologram model is drawn.
    pub model: Option<egui::Rect>,
}

impl PanelRects {
    pub fn contains(&self, point: Vec2) -> bool {
        let p = egui::pos2(point.x, point.y);
        [self.sidebar, self.open_button, self.info].into_iter().flatten().any(|r| r.contains(p))
    }
}

/// True when the pointer is over any UI: a tracked panel, or anything egui
/// says it is using. Systems that react to clicks on the globe check this.
pub fn pointer_over_ui(
    window: &Window,
    rects: &PanelRects,
    egui_wants: &bevy_egui::input::EguiWantsInput,
) -> bool {
    egui_wants.wants_any_pointer_input()
        || window.cursor_position().is_some_and(|c| rects.contains(c))
}

pub struct SidebarPlugin;

impl Plugin for SidebarPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(EguiPlugin::default())
            // egui gets a dedicated full-window camera (see main.rs) rather
            // than attaching to the first camera, the viewport-limited globe.
            .insert_resource(bevy_egui::EguiGlobalSettings {
                auto_create_primary_context: false,
                ..Default::default()
            })
            .insert_resource(SidebarState {
                open: true,
                query: String::new(),
                results: Vec::new(),
                results_for: String::new(),
                last_selected: None,
                user_chose: false,
            })
            .add_systems(Update, count_categories.run_if(resource_changed::<Catalogue>))
            .add_systems(EguiPrimaryContextPass, draw_load_status)
            .add_systems(Update, (toggle_sidebar_key, fit_camera_to_visible_area))
            .init_resource::<FontsReady>()
            .init_resource::<PanelRects>()
            .add_systems(EguiPrimaryContextPass, (draw_sidebar, install_fonts).chain());
    }
}

#[derive(Resource)]
struct SidebarState {
    open: bool,
    query: String,
    /// Results for `results_for`, recomputed only when the query changes.
    results: Vec<usize>,
    results_for: String,
    /// Selection seen last frame, to notice when a new satellite is picked.
    last_selected: Option<usize>,
    /// Until the user opens or closes the sidebar themselves, it follows the
    /// window size: closed on narrow windows, open on wide ones. (In the
    /// browser the canvas only reaches its real size a moment after start.)
    user_chose: bool,
}

const MAX_RESULTS: usize = 8;
const MAX_PASSES_SHOWN: usize = 10;

/// Turns on the layer a satellite belongs to (and the master switch), so a
/// satellite picked from a list is actually visible.
fn show_layer_of(filter: &mut ViewFilter, category: Category) {
    filter.show_satellites = true;
    match category {
        Category::Station => filter.show_stations = true,
        Category::Starlink => filter.show_starlink = true,
        Category::MegaConstellation => filter.show_mega_constellations = true,
        Category::Debris => filter.show_debris = true,
        Category::Other => filter.show_other = true,
    }
}

/// How many satellites are in each layer, shown next to the toggles.
#[derive(Resource, Default)]
struct CategoryCounts {
    station: usize,
    starlink: usize,
    mega: usize,
    debris: usize,
    other: usize,
}

fn count_categories(mut commands: Commands, catalogue: Res<Catalogue>) {
    let mut c = CategoryCounts::default();
    for sat in catalogue.0.iter() {
        match sat.category {
            Category::Station => c.station += 1,
            Category::Starlink => c.starlink += 1,
            Category::MegaConstellation => c.mega += 1,
            Category::Debris => c.debris += 1,
            Category::Other => c.other += 1,
        }
    }
    commands.insert_resource(c);
}

/// egui applies `set_fonts` from the *next* frame, so the sidebar must not
/// use Orbitron until a frame after it was registered (doing so panics).
#[derive(Resource, Default)]
pub struct FontsReady(pub bool);

/// Registers Orbitron as a named font family, once. Runs after `draw_sidebar`,
/// so the first frame draws nothing and every later frame has the font.
pub fn install_fonts(mut contexts: EguiContexts, mut ready: ResMut<FontsReady>) -> Result {
    if ready.0 {
        return Ok(());
    }
    contexts.ctx_mut()?.set_fonts(font_definitions());
    ready.0 = true;
    Ok(())
}

/// Orbitron as a named family for headings; Exo 2 first in the default
/// proportional family so all other text uses it (egui's font stays as fallback).
fn font_definitions() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    for (name, bytes) in [(DISPLAY_FONT, ORBITRON), (BODY_FONT, EXO2)] {
        fonts
            .font_data
            .insert(name.to_owned(), std::sync::Arc::new(egui::FontData::from_static(bytes)));
    }
    fonts
        .families
        .insert(egui::FontFamily::Name(DISPLAY_FONT.into()), vec![DISPLAY_FONT.to_owned()]);
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, BODY_FONT.to_owned());
    fonts
}

/// Heading-style text in Orbitron.
pub fn display(text: &str, size: f32) -> egui::RichText {
    egui::RichText::new(text)
        .family(egui::FontFamily::Name(DISPLAY_FONT.into()))
        .size(size)
        .color(ACCENT)
}

/// Centred message while satellites load, or if loading failed. Painted
/// directly (no layout) and in the default font, so it works from frame one.
fn draw_load_status(mut contexts: EguiContexts, status: Res<LoadStatus>) -> Result {
    let text = match &*status {
        LoadStatus::Loading => "Loading satellites…".to_owned(),
        LoadStatus::Failed(e) => format!("Couldn't load satellites: {e}"),
        LoadStatus::Ready { .. } => return Ok(()),
    };
    let ctx = contexts.ctx_mut()?;
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("load_status")));
    let colour = if matches!(*status, LoadStatus::Failed(_)) { egui::Color32::from_rgb(255, 120, 100) } else { ACCENT };
    painter.text(
        ctx.viewport_rect().center() + egui::vec2(0.0, 120.0),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(16.0),
        colour,
    );
    Ok(())
}

/// Renders the globe only in the area the panels leave, so it's centred in
/// what you can see rather than half behind the sidebar or bottom sheet.
fn fit_camera_to_visible_area(
    window: Single<&Window, With<bevy::window::PrimaryWindow>>,
    rects: Res<PanelRects>,
    mut camera: Single<&mut Camera, With<crate::camera::OrbitCamera>>,
) {
    let to_rect = |r: egui::Rect| Rect::new(r.min.x, r.min.y, r.max.x, r.max.y);
    let logical = layout::visible_rect(
        Rect::new(0.0, 0.0, window.width(), window.height()),
        rects.sidebar.map(to_rect),
        rects.info.map(to_rect),
    );
    let scale = window.scale_factor();
    let (w, h) = (window.physical_width(), window.physical_height());
    let min = (logical.min * scale).round().as_uvec2().min(UVec2::new(w, h));
    let size = ((logical.size() * scale).round().as_uvec2()).min(UVec2::new(w, h) - min).max(UVec2::ONE);
    let viewport = bevy::camera::Viewport { physical_position: min, physical_size: size, ..default() };
    let unchanged = camera.viewport.as_ref().is_some_and(|v| {
        v.physical_position == viewport.physical_position && v.physical_size == viewport.physical_size
    });
    if !unchanged {
        camera.viewport = Some(viewport);
    }
}

fn toggle_sidebar_key(
    keys: Res<ButtonInput<KeyCode>>,
    mut state: ResMut<SidebarState>,
    mut contexts: EguiContexts,
) {
    let typing = contexts.ctx_mut().is_ok_and(|ctx| ctx.egui_wants_keyboard_input());
    if !typing && keys.just_pressed(KeyCode::Tab) {
        state.open = !state.open;
        state.user_chose = true;
    }
}

fn draw_sidebar(
    mut contexts: EguiContexts,
    mut state: ResMut<SidebarState>,
    mut filter: ResMut<ViewFilter>,
    mut rects: ResMut<PanelRects>,
    mut auto_rotate: ResMut<AutoRotate>,
    mut selection: ResMut<Selection>,
    mut fly_to: ResMut<FlyTo>,
    mut above: ResMut<AboveMe>,
    mut places: ResMut<crate::lookup::PlaceSearch>,
    geo: Res<GeoInbox>,
    catalogue: Res<Catalogue>,
    counts: Option<Res<CategoryCounts>>,
    fonts: Res<FontsReady>,
    extras: Res<crate::extras::Extras>,
    mut advanced: ResMut<crate::advanced::Advanced>,
    mut export_status: ResMut<crate::export_ui::ExportStatus>,
) -> Result {
    if !fonts.0 {
        return Ok(());
    }
    let ctx = contexts.ctx_mut()?;
    let Some(counts) = counts else { return Ok(()) };
    let window_width = ctx.viewport_rect().width();

    // Phones and other narrow windows start with the globe, not the sidebar.
    if !state.user_chose {
        state.open = !layout::is_narrow(window_width);
    }

    // On narrow windows there isn't room for both panels: picking a satellite
    // tucks the sidebar away so its details are visible. Tab or ☰ reopens it.
    if selection.selected != state.last_selected {
        if selection.selected.is_some() && layout::is_narrow(window_width) {
            state.open = false;
        }
        state.last_selected = selection.selected;
    }
    // Panels attach to a Ui covering the window (egui 0.36 API).
    let mut root = egui::Ui::new(
        ctx.clone(),
        "viewport".into(),
        egui::UiBuilder::new()
            .layer_id(egui::LayerId::background())
            .max_rect(ctx.viewport_rect()),
    );

    let frame = egui::Frame::new()
        .fill(PANEL_BG)
        .stroke(egui::Stroke::new(1.0, ACCENT.gamma_multiply(0.4)))
        .inner_margin(egui::Margin::same(14));

    let mut open = state.open;
    let mut close_clicked = false;
    let shown = egui::Panel::left("sidebar")
        .resizable(false)
        .exact_size(layout::sidebar_width(window_width))
        .frame(frame)
        .show_collapsible(&mut root, &mut open, |ui| {
            ui.horizontal(|ui| {
                ui.label(display("ORBITAL HOLO", 18.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("◀").on_hover_text("Hide sidebar (Tab)").clicked() {
                        close_clicked = true;
                    }
                });
            });
            ui.separator();

            // Scrolls when the window is too short for everything.
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.label(display("SEARCH", 11.0));
            ui.add(
                egui::TextEdit::singleline(&mut state.query)
                    .hint_text("Name, NORAD ID or designator")
                    .desired_width(f32::INFINITY),
            );
            // Recompute when the text changes or new data arrives (a search typed
            // while loading would otherwise stay empty).
            if state.query != state.results_for || catalogue.is_changed() {
                state.results = search::search(&catalogue.0, &state.query, MAX_RESULTS);
                state.results_for = state.query.clone();
            }
            let mut picked = None;
            let mut passes_export = None;
            for &i in &state.results {
                let sat = &catalogue.0[i];
                let label = format!("{}  ·  {}", sat.name, sat.norad_id);
                if ui.selectable_label(selection.selected == Some(i), label).clicked() {
                    picked = Some(i);
                }
            }
            if !state.query.trim().is_empty() && state.results.is_empty() {
                ui.label(egui::RichText::new("No matches").weak());
            }
            // "What's above me?": location, search, and upcoming passes.
            ui.add_space(12.0);
            // Collapsible: the pass list is long and not everyone needs it.
            egui::CollapsingHeader::new(display("ABOVE ME", 11.0))
                .id_salt("above_me_section")
                .default_open(true)
                .show(ui, |ui| {
                // Type a place instead of coordinates.
                let field = ui.add(
                    egui::TextEdit::singleline(&mut places.query)
                        .hint_text("Town or city")
                        .desired_width(f32::INFINITY),
                );
                if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    places.start();
                }
                if places.busy {
                    ui.label(egui::RichText::new("Looking up…").weak());
                } else if let Some(m) = &places.message {
                    ui.label(egui::RichText::new(m).weak());
                }
                let mut chosen = None;
                for place in &places.results {
                    if ui.selectable_label(false, &place.label).clicked() {
                        chosen = Some(place.clone());
                    }
                }
                if let Some(place) = chosen {
                    above.lat_input = (place.lat * 100.0).round() / 100.0;
                    above.lon_input = (place.lon * 100.0).round() / 100.0;
                    places.query = place.label;
                    places.results.clear();
                    if !catalogue.0.is_empty() && above.search.is_none() {
                        above.start(&catalogue);
                    }
                }
                ui.horizontal(|ui| {
                    ui.label("Lat");
                    ui.add(egui::DragValue::new(&mut above.lat_input).speed(0.05).range(-90.0..=90.0).max_decimals(2));
                    ui.label("Lon");
                    ui.add(egui::DragValue::new(&mut above.lon_input).speed(0.05).range(-180.0..=180.0).max_decimals(2));
                });
                ui.horizontal(|ui| {
                    if above_me::GEOLOCATION_AVAILABLE
                        && ui.button("Use my location").on_hover_text("Your browser will ask first").clicked()
                    {
                        above_me::request_geolocation(&geo);
                    }
                    let searching = above.search.is_some();
                    if ui.add_enabled(!searching && !catalogue.0.is_empty(), egui::Button::new("Find passes")).clicked() {
                        above.start(&catalogue);
                    }
                });
                if let Some(p) = above.progress() {
                    ui.add(egui::ProgressBar::new(p).text("Searching the next 12 h…"));
                } else if let Some(m) = &above.message {
                    ui.label(egui::RichText::new(m).color(egui::Color32::from_rgb(255, 150, 120)));
                } else if above.observer.is_some() {
                    let visible = above.results.iter().filter(|p| p.visible_to_eye).count();
                    ui.label(egui::RichText::new(format!(
                        "{} passes in the next {} h, {visible} visible to the eye",
                        above.results.len(),
                        above_me::SEARCH_HOURS
                    )).weak());
                    let now = chrono::Utc::now().naive_utc();
                    let mut spot = None;
                    for pass in above.results.iter().take(MAX_PASSES_SHOWN) {
                        let sat = &catalogue.0[pass.index];
                        let local = chrono::Local.from_utc_datetime(&pass.rise).format("%H:%M");
                        let mut text = egui::text::LayoutJob::default();
                        let body = egui::TextFormat { color: ui.visuals().text_color(), ..Default::default() };
                        let weak = egui::TextFormat { color: ui.visuals().weak_text_color(), ..Default::default() };
                        text.append(&format!("{}\n", sat.name), 0.0, body.clone());
                        text.append(
                            &format!(
                                "{local} · {} · {:.0} min · max {:.0}° · {} to {}",
                                above_me::format_until((pass.rise - now).num_minutes()),
                                pass.duration_minutes(),
                                pass.max_elevation_deg,
                                crate::passes::compass(pass.rise_azimuth_deg),
                                crate::passes::compass(pass.set_azimuth_deg),
                            ),
                            0.0,
                            weak,
                        );
                        if pass.visible_to_eye {
                            text.append(" · visible", 0.0, egui::TextFormat { color: ACCENT, ..Default::default() });
                        }
                        if ui.selectable_label(selection.selected == Some(pass.index), text).clicked() {
                            picked = Some(pass.index);
                        }
                        if ui.small_button("How to spot it").clicked() {
                            picked = Some(pass.index);
                            spot = Some(pass.clone());
                        }
                    }
                    if spot.is_some() {
                        above.chart = spot;
                    }
                    if advanced.0 && !above.results.is_empty() && let Some(obs) = above.observer {
                        let name = format!("passes-{}.csv", now.format("%Y%m%d-%H%M"));
                        let mut message = None;
                        crate::export_ui::buttons(ui, &mut message, "passes (CSV)", &name, || {
                            crate::export::passes_csv(obs, &above.results, |p| {
                                catalogue.0.get(p.index).map(|s| (s.name.as_str(), s.norad_id))
                            })
                        });
                        if message.is_some() {
                            passes_export = message;
                        }
                        crate::export_ui::show_status(ui, &export_status);
                    }
                }
                });

            if let Some(message) = passes_export {
                export_status.0 = Some(message);
            }
            if let Some(i) = picked {
                // Make sure the result is visible, then select it and face it.
                show_layer_of(&mut filter, catalogue.0[i].category);
                selection.selected = Some(i);
                fly_to.0 = Some(i);
            }

            if !extras.launches.is_empty() {
                ui.add_space(12.0);
                egui::CollapsingHeader::new(display("UPCOMING LAUNCHES", 11.0))
                    .id_salt("launches_section")
                    .default_open(false)
                    .show(ui, |ui| {
                        let now = chrono::Utc::now();
                        for launch in &extras.launches {
                            let when = chrono::DateTime::parse_from_rfc3339(&launch.net)
                                .map(|t| {
                                    let local = t.with_timezone(&chrono::Local).format("%a %d %b %H:%M");
                                    let mins = (t.with_timezone(&chrono::Utc) - now).num_minutes();
                                    format!("{local} · {}", above_me::format_until(mins))
                                })
                                .unwrap_or_else(|_| "Date to be confirmed".into());
                            ui.label(&launch.name);
                            ui.label(
                                egui::RichText::new(format!("{when} · {}\n{}", launch.status, launch.location)).weak().small(),
                            );
                            ui.add_space(4.0);
                        }
                        ui.label(egui::RichText::new("From Launch Library 2 (thespacedevs.com)").weak().small());
                    });
            }

            ui.add_space(12.0);
            ui.label(display("LAYERS", 11.0));
            ui.checkbox(&mut filter.show_satellites, "Show satellites")
                .on_hover_text("Untick to leave just the globe. Toggle with H");
            // Per-layer choices are kept while the master switch is off.
            ui.add_enabled_ui(filter.show_satellites, |ui| {
                ui.indent("layers", |ui| {
                    ui.checkbox(&mut filter.show_stations, format!("Space stations ({})", counts.station));
                    ui.checkbox(&mut filter.show_station_paths, "Station orbits");
                    ui.checkbox(&mut filter.show_starlink, format!("Starlink ({})", counts.starlink))
                        .on_hover_text("Toggle with S");
                    ui.checkbox(
                        &mut filter.show_mega_constellations,
                        format!("Other constellations ({})", counts.mega),
                    )
                    .on_hover_text("OneWeb, Kuiper, Qianfan. Toggle with C");
                    if counts.debris > 0 {
                        ui.checkbox(&mut filter.show_debris, format!("Debris ({})", counts.debris))
                            .on_hover_text("Fragments of Fengyun-1C, Cosmos 2251, Iridium 33 and Cosmos 1408");
                    }
                    ui.checkbox(&mut filter.show_other, format!("Other satellites ({})", counts.other));
                });
            });

            let visible = [
                (Category::Station, counts.station),
                (Category::Starlink, counts.starlink),
                (Category::MegaConstellation, counts.mega),
                (Category::Debris, counts.debris),
                (Category::Other, counts.other),
            ]
            .iter()
            .filter(|(c, _)| filter.shows(*c))
            .map(|(_, n)| n)
            .sum::<usize>();
            ui.add_space(4.0);
            ui.label(egui::RichText::new(format!("Showing {visible} satellites")).weak());

            ui.add_space(12.0);
            ui.label(display("VIEW", 11.0));
            ui.checkbox(&mut auto_rotate.0, "Auto-rotate")
                .on_hover_text("Toggle with Space. Pauses while you hold the left mouse button");
            ui.checkbox(&mut advanced.0, "Advanced mode").on_hover_text(
                "Orbital elements, position uncertainty, telescope pointing along a pass, footprint, Earth's shadow, close approaches, CSV and OMM export, the day/night line and ground tracks",
            );

            ui.add_space(12.0);
            ui.label(display("CONTROLS", 11.0));
            for (key, action) in [
                ("Click", "Select a satellite"),
                ("Esc", "Clear selection"),
                ("Drag", "Rotate"),
                ("Scroll", "Zoom"),
                ("Space", "Pause / resume rotation"),
                ("S", "Starlink"),
                ("C", "Other constellations"),
                ("H", "Hide / show all satellites"),
                ("Tab", "Show / hide sidebar"),
                ("Touch", "Drag to rotate, pinch to zoom, tap to select"),
            ] {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(key).monospace().color(ACCENT));
                    ui.label(action);
                });
            }
            });
        });

    rects.sidebar = shown.map(|r| r.response.rect);
    if close_clicked {
        state.user_chose = true;
    }
    state.open = open && !close_clicked;

    // When collapsed, leave a small button to bring the sidebar back.
    rects.open_button = None;
    if !state.open {
        let area = egui::Area::new(egui::Id::new("sidebar_open"))
            .fixed_pos(egui::pos2(10.0, 10.0))
            .show(ctx, |ui| {
                if ui.button("☰").on_hover_text("Show sidebar (Tab)").clicked() {
                    state.open = true;
                    state.user_chose = true;
                }
            });
        rects.open_button = Some(area.response.rect);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn panel_rects_cover_their_area_only() {
        let rects = PanelRects {
            sidebar: Some(egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(240.0, 600.0))),
            open_button: None,
            model: None,
            info: Some(egui::Rect::from_min_max(egui::pos2(720.0, 0.0), egui::pos2(1000.0, 600.0))),
        };
        assert!(rects.contains(Vec2::new(100.0, 300.0)), "sidebar");
        assert!(rects.contains(Vec2::new(800.0, 20.0)), "a link in the info panel");
        assert!(!rects.contains(Vec2::new(500.0, 300.0)), "the globe between them");
        assert!(!PanelRects::default().contains(Vec2::new(100.0, 300.0)), "no panels shown");
    }

    use super::*;

    fn register(ctx: &egui::Context) {
        ctx.set_fonts(font_definitions());
    }

    fn draw_heading(ctx: &egui::Context) {
        egui::Area::new(egui::Id::new("t")).show(ctx, |ui| {
            ui.label(display("ORBITAL HOLO", 18.0)); // Orbitron
            ui.label("Starlink (9000)"); // Exo 2 via the default family
        });
    }

    /// One egui frame, the same way bevy_egui drives it.
    fn frame(ctx: &egui::Context, f: impl FnOnce(&egui::Context)) {
        ctx.begin_pass(Default::default());
        f(ctx);
        // Nothing renders here, so discard the texture updates explicitly.
        ctx.end_pass().textures_delta.clear();
    }

    /// The order the app uses: register on frame 1, draw from frame 2.
    #[test]
    fn orbitron_usable_the_frame_after_registering() {
        let ctx = egui::Context::default();
        frame(&ctx, register);
        frame(&ctx, draw_heading);
    }

    /// Documents the egui behaviour that crashed the first build.
    #[test]
    #[should_panic(expected = "not bound to any fonts")]
    fn orbitron_not_usable_in_the_same_frame() {
        let ctx = egui::Context::default();
        frame(&ctx, |ctx| {
            register(ctx);
            draw_heading(ctx);
        });
    }
}
