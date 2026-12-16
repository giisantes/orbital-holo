//! Collapsible left sidebar: layer toggles and controls help.
//!
//! The sidebar only edits `ViewFilter`; the satellite systems read it. Keeping
//! the UI as a thin view over shared state means the keyboard shortcuts and
//! the checkboxes can never disagree.

use bevy::prelude::*;
use bevy_egui::{EguiContexts, EguiPlugin, EguiPrimaryContextPass, egui};

use crate::orbit::Category;
use crate::satellites::{Catalogue, ViewFilter};

/// Orbitron (SIL Open Font License, see assets/fonts/OFL.txt). Embedded so the
/// app ships as one binary. Used for headings only: it gets hard to read small.
const ORBITRON: &[u8] = include_bytes!("../assets/fonts/Orbitron.ttf");
const DISPLAY_FONT: &str = "orbitron";

const ACCENT: egui::Color32 = egui::Color32::from_rgb(0x00, 0xFF, 0xFF);
const PANEL_BG: egui::Color32 = egui::Color32::from_rgba_premultiplied(0, 12, 18, 225);

pub struct SidebarPlugin;

impl Plugin for SidebarPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(EguiPlugin::default())
            .insert_resource(SidebarState { open: true })
            .add_systems(Startup, count_categories)
            .add_systems(Update, toggle_sidebar_key)
            .add_systems(EguiPrimaryContextPass, (install_fonts, draw_sidebar).chain());
    }
}

#[derive(Resource)]
struct SidebarState {
    open: bool,
}

/// How many satellites are in each layer, shown next to the toggles.
#[derive(Resource, Default)]
struct CategoryCounts {
    station: usize,
    starlink: usize,
    mega: usize,
    other: usize,
}

fn count_categories(mut commands: Commands, catalogue: Res<Catalogue>) {
    let mut c = CategoryCounts::default();
    for sat in catalogue.0.iter() {
        match sat.category {
            Category::Station => c.station += 1,
            Category::Starlink => c.starlink += 1,
            Category::MegaConstellation => c.mega += 1,
            Category::Other => c.other += 1,
        }
    }
    commands.insert_resource(c);
}

/// Registers Orbitron as a named font family, once, on the first UI frame.
fn install_fonts(mut contexts: EguiContexts, mut done: Local<bool>) -> Result {
    if *done {
        return Ok(());
    }
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        DISPLAY_FONT.to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(ORBITRON)),
    );
    fonts
        .families
        .insert(egui::FontFamily::Name(DISPLAY_FONT.into()), vec![DISPLAY_FONT.to_owned()]);
    contexts.ctx_mut()?.set_fonts(fonts);
    *done = true;
    Ok(())
}

/// Heading-style text in Orbitron.
fn display(text: &str, size: f32) -> egui::RichText {
    egui::RichText::new(text)
        .family(egui::FontFamily::Name(DISPLAY_FONT.into()))
        .size(size)
        .color(ACCENT)
}

fn toggle_sidebar_key(
    keys: Res<ButtonInput<KeyCode>>,
    mut state: ResMut<SidebarState>,
    mut contexts: EguiContexts,
) {
    let typing = contexts.ctx_mut().is_ok_and(|ctx| ctx.egui_wants_keyboard_input());
    if !typing && keys.just_pressed(KeyCode::Tab) {
        state.open = !state.open;
    }
}

fn draw_sidebar(
    mut contexts: EguiContexts,
    mut state: ResMut<SidebarState>,
    mut filter: ResMut<ViewFilter>,
    counts: Option<Res<CategoryCounts>>,
) -> Result {
    let ctx = contexts.ctx_mut()?;
    let Some(counts) = counts else { return Ok(()) };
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
    egui::Panel::left("sidebar")
        .resizable(false)
        .exact_size(240.0)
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

            ui.label(display("LAYERS", 11.0));
            ui.checkbox(
                &mut filter.show_station_paths,
                format!("Space station orbits ({})", counts.station),
            );
            ui.checkbox(&mut filter.show_starlink, format!("Starlink ({})", counts.starlink))
                .on_hover_text("Toggle with S");
            ui.checkbox(
                &mut filter.show_mega_constellations,
                format!("Other constellations ({})", counts.mega),
            )
            .on_hover_text("OneWeb, Kuiper, Qianfan. Toggle with C");

            let visible = counts.station
                + counts.other
                + if filter.show_starlink { counts.starlink } else { 0 }
                + if filter.show_mega_constellations { counts.mega } else { 0 };
            ui.add_space(4.0);
            ui.label(egui::RichText::new(format!("Showing {visible} satellites")).weak());

            ui.add_space(12.0);
            ui.label(display("CONTROLS", 11.0));
            for (key, action) in [
                ("Drag", "Rotate"),
                ("Scroll", "Zoom"),
                ("S", "Starlink"),
                ("C", "Other constellations"),
                ("Tab", "Show / hide sidebar"),
            ] {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(key).monospace().color(ACCENT));
                    ui.label(action);
                });
            }
        });

    state.open = open && !close_clicked;

    // When collapsed, leave a small button to bring the sidebar back.
    if !state.open {
        egui::Area::new(egui::Id::new("sidebar_open"))
            .fixed_pos(egui::pos2(10.0, 10.0))
            .show(ctx, |ui| {
                if ui.button("☰").on_hover_text("Show sidebar (Tab)").clicked() {
                    state.open = true;
                }
            });
    }
    Ok(())
}
