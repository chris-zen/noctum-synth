//! The MCP server's settings and how to connect to it.

use eframe::egui;

use synth_desktop_core::mcp::{ENDPOINT_PATH, MIN_PORT, McpSettings, McpStatus};

use crate::mcp::{McpServerManager, SERVER_NAME};

/// Returns whether the settings changed and have to be saved.
pub fn show(ui: &mut egui::Ui, settings: &mut McpSettings, mcp: &mut McpServerManager) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        changed |= ui.checkbox(&mut settings.enabled, "MCP server").changed();
        ui.label("Port");
        changed |= ui
            .add(egui::DragValue::new(&mut settings.port).range(MIN_PORT..=u16::MAX))
            .changed();
        changed |= ui
            .checkbox(
                &mut settings.allow_overwrite_patches,
                "Allow the AI to overwrite patches",
            )
            .changed();
        match mcp.status() {
            McpStatus::Stopped => ui.weak("Stopped"),
            McpStatus::Running(address) => ui.label(format!("Listening on {address}")),
            McpStatus::Error(error) => ui.colored_label(ui.visuals().error_fg_color, error),
        };
    });
    // Not while the port is dragged, which would rebind at every step.
    if mcp.is_pending(settings) && !ui.input(|input| input.pointer.any_down()) {
        mcp.apply(settings, ui.ctx());
    }
    if settings.enabled {
        ui.horizontal(|ui| {
            let command = connect_command(settings);
            if ui.button("Copy").clicked() {
                ui.ctx().copy_text(command.clone());
            }
            let shown = match settings.auth_token.trim() {
                "" => command,
                token => command.replace(token, "<token>"),
            };
            ui.monospace(shown);
        });
    }
    changed
}

/// The command that adds the server to Claude Code.
fn connect_command(settings: &McpSettings) -> String {
    let url = format!("http://127.0.0.1:{}{ENDPOINT_PATH}", settings.port);
    let header = match settings.auth_token.trim() {
        "" => String::new(),
        token => format!(" --header \"Authorization: Bearer {token}\""),
    };
    format!("claude mcp add --transport http {SERVER_NAME} {url}{header}")
}
