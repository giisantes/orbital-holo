//! Hover and click selection of satellites.
//!
//! - Hovering shows the satellite's name by the cursor.
//! - A click or tap (press and release without dragging) selects the dot under the
//!   cursor: it gets a ring, a label and its orbit drawn. Clicking empty space
//!   or pressing Esc clears the selection. Drags and throws never select.

use bevy::{prelude::*, window::PrimaryWindow};
use bevy_egui::{EguiContexts, EguiPrimaryContextPass, egui};
use chrono::Utc;

use crate::camera::OrbitCamera;
use crate::orbit::{self, Category, EARTH_RADIUS_KM, KM_PER_UNIT};
use crate::picking;
use crate::satellites::{self, Catalogue, SatelliteDot, ViewFilter};
use crate::sidebar::{PanelRects, pointer_over_ui};

const SELECT_RING_COLOUR: Color = Color::srgb(1.0, 1.0, 1.0);
const HOVER_RING_COLOUR: Color = Color::srgba(1.0, 1.0, 1.0, 0.5);
const SELECTED_PATH_COLOUR: Color = Color::srgba(1.0, 0.85, 0.3, 0.7);
/// Ring radius as a fraction of the camera distance, so it looks the same size at any zoom.
const RING_SCREEN_FRACTION: f32 = 0.012;

pub struct SelectionPlugin;

impl Plugin for SelectionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Selection>()
            .init_resource::<PressStart>()
            .init_resource::<SelectedPath>()
            .add_systems(Update, reset_on_new_data.run_if(resource_changed::<Catalogue>))
            .add_systems(
                Update,
                (
                    update_hover,
                    handle_click,
                    clear_on_escape,
                    drop_hidden_selection,
                    refresh_selected_path,
                    draw_markers,
                )
                    .chain()
                    .after(satellites::move_dots),
            )
            .add_systems(EguiPrimaryContextPass, draw_labels);
    }
}

/// Indices into the catalogue.
#[derive(Resource, Default)]
pub struct Selection {
    pub selected: Option<usize>,
    pub hovered: Option<usize>,
}

/// Where the left button went down, to tell clicks from drags.
#[derive(Resource, Default)]
struct PressStart(Option<Vec2>);

/// Orbit loop of the selected satellite, refreshed every few seconds.
#[derive(Resource, Default)]
struct SelectedPath {
    index: Option<usize>,
    points: Vec<Vec3>,
    since_refresh: f32,
}

fn earth_radius() -> f32 {
    (EARTH_RADIUS_KM / KM_PER_UNIT) as f32
}

/// The visible, unobstructed dot within `radius_px` of a screen position.
fn pick_at(
    camera: &Camera,
    cam_tf: &GlobalTransform,
    dots: &Query<(&SatelliteDot, &Transform, &Visibility)>,
    pos: Vec2,
    radius_px: f32,
) -> Option<usize> {
    let eye = cam_tf.translation();
    let r = earth_radius();
    let candidates = dots.iter().filter_map(|(dot, tf, vis)| {
        if *vis == Visibility::Hidden || picking::hidden_behind_sphere(eye, tf.translation, r) {
            return None;
        }
        camera.world_to_viewport(cam_tf, tf.translation).ok().map(|p| (dot.0, p))
    });
    picking::nearest_on_screen(candidates, pos, radius_px)
}

/// Finds the visible, unobstructed dot nearest the cursor, if any.
fn update_hover(
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform), With<OrbitCamera>>,
    dots: Query<(&SatelliteDot, &Transform, &Visibility)>,
    egui_wants: Res<bevy_egui::input::EguiWantsInput>,
    rects: Res<PanelRects>,
    mut selection: ResMut<Selection>,
) {
    let (camera, cam_tf) = *camera;
    selection.hovered = match window.cursor_position() {
        Some(cursor) if !pointer_over_ui(&window, &rects, &egui_wants) => {
            pick_at(camera, cam_tf, &dots, cursor, picking::PICK_RADIUS_PX)
        }
        _ => None,
    };
}

fn handle_click(
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform), With<OrbitCamera>>,
    dots: Query<(&SatelliteDot, &Transform, &Visibility)>,
    touches: Res<Touches>,
    buttons: Res<ButtonInput<MouseButton>>,
    egui_wants: Res<bevy_egui::input::EguiWantsInput>,
    rects: Res<PanelRects>,
    mut press: ResMut<PressStart>,
    mut selection: ResMut<Selection>,
) {
    let cursor = window.cursor_position();
    let over_ui = pointer_over_ui(&window, &rects, &egui_wants);
    if buttons.just_pressed(MouseButton::Left) {
        // Presses that start on a panel are the panel's business.
        press.0 = if over_ui { None } else { cursor };
    }
    if buttons.just_released(MouseButton::Left) {
        // Releasing over a panel doesn't count as a click on the globe either.
        if let (Some(start), Some(end), false) = (press.0.take(), cursor, over_ui) {
            if picking::is_click(start, end) {
                selection.selected = selection.hovered;
            }
        }
    }

    // Taps: a touch that barely moved selects what's under the finger (or
    // clears the selection on empty space), like a click. Touches have no
    // hover, so pick at the tap position directly, a little more generously.
    for t in touches.iter_just_released() {
        if rects.contains(t.start_position()) || !crate::touch::is_tap(t.start_position(), t.position()) {
            continue;
        }
        let (camera, cam_tf) = *camera;
        selection.selected = pick_at(camera, cam_tf, &dots, t.position(), crate::touch::TAP_PICK_RADIUS_PX);
    }
}

/// Indices refer to the old catalogue once new data is installed.
fn reset_on_new_data(mut selection: ResMut<Selection>) {
    *selection = Selection::default();
}

fn clear_on_escape(keys: Res<ButtonInput<KeyCode>>, mut selection: ResMut<Selection>) {
    if keys.just_pressed(KeyCode::Escape) {
        selection.selected = None;
    }
}

/// Hiding a layer also drops a selection that belongs to it.
fn drop_hidden_selection(
    catalogue: Res<Catalogue>,
    filter: Res<ViewFilter>,
    mut selection: ResMut<Selection>,
) {
    if let Some(i) = selection.selected {
        if !filter.shows(catalogue.0[i].category) {
            selection.selected = None;
        }
    }
}

fn refresh_selected_path(
    time: Res<Time>,
    catalogue: Res<Catalogue>,
    selection: Res<Selection>,
    mut path: ResMut<SelectedPath>,
) {
    path.since_refresh += time.delta_secs();
    let changed = path.index != selection.selected;
    if !changed && path.since_refresh < satellites::ORBIT_PATH_REFRESH_SECS {
        return;
    }
    path.index = selection.selected;
    path.since_refresh = 0.0;
    path.points = match selection.selected {
        // Stations already have their orbit drawn.
        Some(i) if catalogue.0[i].category != Category::Station => {
            orbit::orbit_path(&catalogue.0[i], &Utc::now().naive_utc(), satellites::ORBIT_PATH_SAMPLES)
                .into_iter()
                .map(Vec3::from)
                .collect()
        }
        _ => Vec::new(),
    };
}

fn draw_markers(
    camera: Single<&GlobalTransform, With<OrbitCamera>>,
    dots: Query<(&SatelliteDot, &Transform)>,
    selection: Res<Selection>,
    path: Res<SelectedPath>,
    mut gizmos: Gizmos,
) {
    let eye = camera.translation();
    let mut ring = |index: usize, colour: Color, scale: f32| {
        // A linear scan over ~17k dots is fine for one or two lookups a frame.
        if let Some((_, tf)) = dots.iter().find(|(d, _)| d.0 == index) {
            let to_eye = (eye - tf.translation).normalize_or_zero();
            let radius = eye.distance(tf.translation) * RING_SCREEN_FRACTION * scale;
            let facing = Quat::from_rotation_arc(Vec3::Z, to_eye);
            gizmos.circle(Isometry3d::new(tf.translation, facing), radius, colour);
        }
    };
    if let Some(i) = selection.selected {
        ring(i, SELECT_RING_COLOUR, 1.0);
    }
    if let Some(i) = selection.hovered.filter(|h| Some(*h) != selection.selected) {
        ring(i, HOVER_RING_COLOUR, 0.7);
    }
    if !path.points.is_empty() {
        gizmos.linestrip(path.points.iter().copied(), SELECTED_PATH_COLOUR);
    }
}

/// Name by the cursor on hover, and a name tag beside the selected satellite.
fn draw_labels(
    mut contexts: EguiContexts,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform), With<OrbitCamera>>,
    dots: Query<(&SatelliteDot, &Transform)>,
    catalogue: Res<Catalogue>,
    selection: Res<Selection>,
    rects: Res<crate::sidebar::PanelRects>,
) -> Result {
    let ctx = contexts.ctx_mut()?;
    let (camera, cam_tf) = *camera;
    if let Some(i) = selection.selected {
        if let Some((_, tf)) = dots.iter().find(|(d, _)| d.0 == i) {
            let hidden = picking::hidden_behind_sphere(cam_tf.translation(), tf.translation, earth_radius());
            // Not under a panel, or under a window such as the sky chart.
            if let (false, Ok(p)) = (hidden, camera.world_to_viewport(cam_tf, tf.translation))
                && !rects.contains(p)
                && ctx.layer_id_at(egui::pos2(p.x, p.y)).is_none_or(|l| l.order == egui::Order::Background)
            {
                name_tag(ctx, "selected_label", p, &catalogue.0[i].name, true);
            }
        }
    }
    if let (Some(i), Some(cursor)) = (selection.hovered, window.cursor_position()) {
        if Some(i) != selection.selected {
            name_tag(ctx, "hover_label", cursor, &catalogue.0[i].name, false);
        }
    }
    Ok(())
}

/// A small framed name beside a screen point. Returns the tag's screen rect.
///
/// Painted directly rather than laid out in an egui Area: an Area's width can
/// be squeezed by the surrounding layout, which wrapped names one letter per
/// line. `layout_no_wrap` cannot wrap, whatever the layout around it.
fn name_tag(ctx: &egui::Context, id: &str, at: Vec2, text: &str, strong: bool) -> egui::Rect {
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new(id)));
    let colour = if strong { egui::Color32::WHITE } else { egui::Color32::from_gray(220) };
    let galley = painter.layout_no_wrap(text.to_owned(), egui::FontId::proportional(14.0), colour);
    let padding = egui::vec2(6.0, 3.0);
    let rect = egui::Rect::from_min_size(
        egui::pos2(at.x + 12.0, at.y - 10.0),
        galley.size() + 2.0 * padding,
    );
    painter.rect(
        rect,
        2.0,
        egui::Color32::from_rgba_premultiplied(0, 12, 18, 210),
        egui::Stroke::new(1.0, egui::Color32::from_rgb(0, 255, 255).gamma_multiply(0.5)),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.min + padding, galley, colour);
    rect
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_tag_is_one_line() {
        let ctx = egui::Context::default();
        let mut rect = egui::Rect::NOTHING;
        // Run twice: egui sizes Areas on the frame after they first appear.
        for _ in 0..2 {
            ctx.begin_pass(Default::default());
            rect = name_tag(&ctx, "t", Vec2::new(500.0, 300.0), "YAOGAN-36 03C", true);
            ctx.end_pass().textures_delta.clear();
        }
        assert!(rect.width() > rect.height() * 3.0, "tag is {rect:?}");
        assert!(rect.height() < 30.0, "tag wraps onto several lines: {rect:?}");
    }
}
