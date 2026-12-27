//! The MCP server, and how to connect a client to it.

use eframe::egui;

use crate::{
    mcp::{MAX_RENDER_SECONDS_LIMIT, MIN_PORT, McpSettings, McpStatus, generate_token},
    settings::panel_with_header,
    theme,
};

/// Stands in for the access token while it is hidden.
const TOKEN_MASK: &str = "********";

/// How the server is doing.
pub struct McpState {
    pub status: McpStatus,
    /// The server runs with other settings than these.
    pub pending: bool,
}

/// Lets an AI client edit sounds through the embedded MCP server. Returns true
/// when the server has to follow the settings now, which are to be saved then.
pub fn mcp_panel(
    ui: &mut egui::Ui,
    width: f32,
    settings: &mut McpSettings,
    state: &McpState,
) -> bool {
    let status = &state.status;
    let pending = settings.enabled && state.pending;
    let invalid = settings.validation_error();
    let mut button_clicked = false;
    let mut toggled = false;

    panel_with_header(
        ui,
        width,
        "MCP server (AI sound design)",
        |ui| {
            let retry = !pending && matches!(status, McpStatus::Error(_));
            if pending || retry {
                let label = if retry { "Retry" } else { "Apply changes" };
                let mut button = egui::Button::new(label);
                if invalid.is_none() {
                    button = button.fill(theme::apply(ui.visuals()));
                }
                button_clicked = ui.add_enabled(invalid.is_none(), button).clicked();
            }
            mcp_status(ui, status);
        },
        |ui, _| {
            let was_enabled = settings.enabled;
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| mcp_server_fields(ui, settings));
                ui.add_space(32.0);
                ui.vertical(|ui| mcp_permissions(ui, settings));
            });
            toggled = settings.enabled != was_enabled;

            // What stops these settings from working, or what stopped the server.
            let problem = match (&invalid, status) {
                (Some(invalid), _) if settings.enabled => Some(invalid.as_str()),
                (_, McpStatus::Error(error)) => Some(error.as_str()),
                _ => None,
            };
            if let Some(problem) = problem {
                ui.colored_label(theme::unavailable(ui.visuals()), problem);
            }

            ui.add_space(4.0);
            egui::CollapsingHeader::new("Connect an AI client")
                .id_salt("mcp_connect")
                .show(ui, |ui| mcp_connect(ui, settings));
        },
    );

    button_clicked || toggled
}

/// Colored dot and text for the server's state, laid out right to left.
fn mcp_status(ui: &mut egui::Ui, status: &McpStatus) {
    let (color, text) = match status {
        McpStatus::Running(address) => (
            theme::running(ui.visuals()),
            format!("Running on {address}"),
        ),
        McpStatus::Stopped => (ui.visuals().weak_text_color(), "Stopped".to_owned()),
        McpStatus::Error(_) => (theme::unavailable(ui.visuals()), "Not running".to_owned()),
    };
    ui.label(text);
    let (dot, _) = ui.allocate_exact_size(egui::Vec2::splat(8.0), egui::Sense::hover());
    ui.painter().circle_filled(dot.center(), 4.0, color);
}

fn mcp_server_fields(ui: &mut egui::Ui, settings: &mut McpSettings) {
    ui.checkbox(&mut settings.enabled, "Enable MCP server")
        .on_hover_text("Lets an AI client such as Claude read and edit the live patch");
    egui::Grid::new("mcp_settings_grid")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Port");
            ui.add(egui::DragValue::new(&mut settings.port).range(MIN_PORT..=u16::MAX));
            ui.end_row();

            ui.label("Access token");
            ui.horizontal(|ui| {
                let show_id = show_token_id();
                let mut show = ui.data(|data| data.get_temp(show_id).unwrap_or(false));
                ui.add(
                    egui::TextEdit::singleline(&mut settings.auth_token)
                        .password(!show)
                        .hint_text("none (this computer only)")
                        .desired_width(220.0),
                );
                if ui.toggle_value(&mut show, "Show").changed() {
                    ui.data_mut(|data| data.insert_temp(show_id, show));
                }
                if ui.button("Generate").clicked() {
                    settings.auth_token = generate_token();
                }
                if !settings.auth_token.is_empty() && ui.button("Clear").clicked() {
                    settings.auth_token.clear();
                }
            });
            ui.end_row();

            ui.label("Longest render");
            ui.add(
                egui::DragValue::new(&mut settings.max_render_seconds)
                    .range(1..=MAX_RENDER_SECONDS_LIMIT)
                    .suffix(" s"),
            );
            ui.end_row();
        });
}

fn mcp_permissions(ui: &mut egui::Ui, settings: &mut McpSettings) {
    ui.checkbox(
        &mut settings.allow_lan,
        "Allow other computers on the network",
    );
    if settings.allow_lan {
        ui.colored_label(
            theme::unavailable(ui.visuals()),
            "Anyone on the network who has the token can change and save your patches.",
        );
    }
    ui.checkbox(
        &mut settings.allow_overwrite_patches,
        "Allow the AI to overwrite existing patches",
    )
    .on_hover_text(
        "Off: the AI can only create new patches, and update or move the ones it created",
    );
}

/// Whether the access token is shown in clear.
fn show_token_id() -> egui::Id {
    egui::Id::new("mcp_show_token")
}

/// AI clients the MCP panel shows how to connect.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum McpClient {
    #[default]
    ClaudeCode,
    Codex,
    GeminiCli,
    OpenCode,
}

impl McpClient {
    const ALL: [Self; 4] = [
        Self::ClaudeCode,
        Self::Codex,
        Self::GeminiCli,
        Self::OpenCode,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::GeminiCli => "Gemini CLI",
            Self::OpenCode => "OpenCode",
        }
    }

    /// What to do with the client's snippet.
    fn instruction(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Run in a terminal:",
            Self::Codex => "Add to ~/.codex/config.toml:",
            Self::GeminiCli => "Add to ~/.gemini/settings.json:",
            Self::OpenCode => "Add to opencode.jsonc:",
        }
    }
}

/// How to connect each client. Copy gives the real token even while it is hidden.
fn mcp_connect(ui: &mut egui::Ui, settings: &McpSettings) {
    let client_id = egui::Id::new("mcp_client");
    let mut client: McpClient = ui.data(|data| data.get_temp(client_id).unwrap_or_default());
    ui.horizontal(|ui| {
        for option in McpClient::ALL {
            ui.selectable_value(&mut client, option, option.name());
        }
    });
    ui.data_mut(|data| data.insert_temp(client_id, client));

    ui.horizontal(|ui| {
        ui.label(client.instruction());
        if ui.button("Copy").clicked() {
            ui.ctx().copy_text(connect_snippet(client, settings));
        }
    });
    let mut shown = settings.clone();
    let show = ui.data(|data| data.get_temp(show_token_id()).unwrap_or(false));
    if !show && !shown.auth_token.trim().is_empty() {
        shown.auth_token = TOKEN_MASK.to_owned();
    }
    let snippet = egui::RichText::new(connect_snippet(client, &shown)).monospace();
    ui.add(egui::Label::new(snippet).wrap());
}

/// Command or configuration that connects `client` to this server.
fn connect_snippet(client: McpClient, settings: &McpSettings) -> String {
    let url = settings.local_url();
    let token = settings.auth_token.trim();
    let bearer = (!token.is_empty()).then(|| format!("Bearer {token}"));
    match client {
        McpClient::ClaudeCode => {
            let header = bearer
                .map(|bearer| format!(" --header \"Authorization: {bearer}\""))
                .unwrap_or_default();
            format!("claude mcp add --transport http noctum {url}{header}")
        }
        McpClient::Codex => {
            let header = bearer
                .map(|bearer| format!("\nhttp_headers = {{ \"Authorization\" = \"{bearer}\" }}"))
                .unwrap_or_default();
            format!("[mcp_servers.noctum]\nurl = \"{url}\"{header}")
        }
        McpClient::GeminiCli => {
            let header = bearer
                .map(|bearer| {
                    format!(",\n      \"headers\": {{ \"Authorization\": \"{bearer}\" }}")
                })
                .unwrap_or_default();
            format!(
                "{{\n  \"mcpServers\": {{\n    \"noctum\": {{\n      \"httpUrl\": \"{url}\"{header}\n    }}\n  }}\n}}"
            )
        }
        McpClient::OpenCode => {
            let header = bearer
                .map(|bearer| {
                    format!(",\n        \"headers\": {{ \"Authorization\": \"{bearer}\" }}")
                })
                .unwrap_or_default();
            format!(
                "{{\n  \"mcp\": {{\n    \"servers\": {{\n      \"noctum\": {{\n        \"type\": \"remote\",\n        \"url\": \"{url}\",\n        \"oauth\": false{header}\n      }}\n    }}\n  }}\n}}"
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connect_snippets_include_the_token_only_when_set() {
        let mut settings = McpSettings::default();
        assert_eq!(
            connect_snippet(McpClient::ClaudeCode, &settings),
            "claude mcp add --transport http noctum http://127.0.0.1:7411/mcp"
        );
        for client in McpClient::ALL {
            let snippet = connect_snippet(client, &settings);
            assert!(snippet.contains("http://127.0.0.1:7411/mcp"));
            assert!(!snippet.contains("Authorization"));
        }
        settings.auth_token = "abc".into();
        for client in McpClient::ALL {
            assert!(connect_snippet(client, &settings).contains("Bearer abc"));
        }
    }

    #[test]
    fn json_connect_snippets_parse() {
        let mut settings = McpSettings::default();
        for token in ["", "abc"] {
            settings.auth_token = token.into();
            for client in [McpClient::GeminiCli, McpClient::OpenCode] {
                let snippet = connect_snippet(client, &settings);
                serde_json::from_str::<serde_json::Value>(&snippet).unwrap();
            }
        }
    }
}
