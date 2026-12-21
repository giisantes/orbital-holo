//! The Copy and Save buttons shared by every export, and the line that says
//! what happened.

use bevy::prelude::*;
use bevy_egui::egui;

/// The result of the last export ("Saved ~/Downloads/iss-zarya.omm"), shown
/// under the buttons that caused it.
#[derive(Resource, Default)]
pub struct ExportStatus(pub Option<String>);

/// "Copy <what>" and "Save <what>" buttons. The text is only built when one
/// is clicked. Copy goes to the clipboard; Save goes to `export::save`.
pub fn buttons(
    ui: &mut egui::Ui,
    status: &mut Option<String>,
    what: &str,
    file_name: &str,
    build: impl FnOnce() -> String,
) {
    ui.horizontal_wrapped(|ui| {
        let copy = ui.small_button(format!("Copy {what}")).clicked();
        let save = ui.small_button(format!("Save {what}")).on_hover_text(file_name).clicked();
        if copy {
            ui.ctx().copy_text(build());
            *status = Some(format!("Copied {what}"));
        } else if save {
            *status = Some(crate::export::save(file_name, &build()).unwrap_or_else(|e| e));
        }
    });
}

/// Shows the last result, if any.
pub fn show_status(ui: &mut egui::Ui, status: &ExportStatus) {
    if let Some(message) = &status.0 {
        ui.label(egui::RichText::new(message).weak().small());
    }
}
