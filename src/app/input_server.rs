//! Server-config page input.

use crossterm::event::{self, KeyCode};
use tracing::info;

use crate::error::Error;
use crate::ipc::DaemonResponse;

use super::keys::Action;
use super::paging;
use super::{App, AppState, DaemonRequest, Page};

const MAX_FIELD_LEN: usize = 1024;
const SERVER_FIELD_COUNT: usize = 5;
const TESTING: &str = "Testing connection...";

impl App {
    pub(super) async fn handle_server_key(&self, key: event::KeyEvent) -> Result<(), Error> {
        let Some(req) = self.with_state(|s| server_step(s, &key)).await else {
            return Ok(());
        };
        let testing = matches!(req, DaemonRequest::TestServerConnection { .. });
        self.detach(|app| async move {
            let status = match app.client.request(req).await {
                Ok(DaemonResponse::ConnectionTestResult { ok: true, .. }) => {
                    "Connection successful!".to_string()
                }
                Ok(DaemonResponse::ConnectionTestResult { message, .. }) => message,
                Ok(_) if testing => "Unexpected daemon response".to_string(),
                Err(e) if testing => format!("IPC error: {e}"),
                Ok(resp) => {
                    info!("Config saved and refetched");
                    server_save_status(&resp)
                }
                Err(e) => {
                    info!("Config save failed: {e}");
                    format!("Save failed: {e}")
                }
            };
            let mut cs = app.client_state.write().await;
            // A slow test must not hide the result of a save that came after it.
            if !testing || cs.server_state.status.as_deref() == Some(TESTING) {
                cs.server_state.status = Some(status);
            }
        })
        .await;
        Ok(())
    }
}

fn server_step(state: &mut AppState<'_>, key: &event::KeyEvent) -> Option<DaemonRequest> {
    let field = state.client.server_state.selected_field;

    // A printable key types into a text field; it never runs a bound action there.
    let typing = field <= 2 && matches!(key.code, KeyCode::Char(_));
    let act = if typing {
        None
    } else {
        state.client.keymap.page_action(Page::Server, key)
    };
    let height = paging::pane_rows(state.client.layout.content);
    let server = &mut state.client.server_state;
    if let Some(jump) = act.and_then(Action::jump) {
        server.selected_field =
            paging::jump_index(Some(field), SERVER_FIELD_COUNT, height, jump).unwrap_or(field);
        return None;
    }

    match (act, key.code) {
        (Some(Action::ServerPrevField), _) if field > 0 => server.selected_field -= 1,
        (Some(Action::ServerNextField), _) if field < SERVER_FIELD_COUNT - 1 => {
            server.selected_field += 1;
        }
        (Some(Action::FocusNext), _) => {
            server.selected_field = (field + 1) % SERVER_FIELD_COUNT;
        }
        (None, KeyCode::Char(c)) => match field {
            0 if server.base_url.len() < MAX_FIELD_LEN => server.base_url.push(c),
            1 if server.username.len() < MAX_FIELD_LEN => server.username.push(c),
            2 if server.password.len() < MAX_FIELD_LEN => server.password.push_char(c),
            _ => {}
        },
        (None, KeyCode::Backspace) => match field {
            0 => {
                server.base_url.pop();
            }
            1 => {
                server.username.pop();
            }
            2 => {
                server.password.pop_char();
            }
            _ => {}
        },
        // Enter on a text field does nothing, so a paste with newlines is safe.
        (Some(Action::Activate), _) if field >= 3 => return submit_step(state, field == 4),
        _ => {}
    }
    None
}

/// Enter on the Test or the Save button.
fn submit_step(state: &mut AppState<'_>, save: bool) -> Option<DaemonRequest> {
    let server = &mut state.client.server_state;
    let base_url = server.base_url.clone();
    let username = server.username.clone();
    let password = server.password.clone();
    if url::Url::parse(&base_url).is_err() {
        server.status = Some("Invalid URL (must start with http:// or https://)".to_string());
        return None;
    }
    if !save {
        server.status = Some(TESTING.to_string());
        return Some(DaemonRequest::TestServerConnection {
            base_url,
            username,
            password,
        });
    }
    info!("Saving config: url='{base_url}', user='{username}'");
    server.status = Some("Saving...".to_string());
    Some(DaemonRequest::UpdateServerConfig {
        base_url,
        username,
        password,
    })
}

/// Status line for a successful save, naming where the password was stored.
/// Each string carries a positive keyword so the page renders it in green.
fn server_save_status(resp: &crate::ipc::DaemonResponse) -> String {
    use crate::ipc::{DaemonResponse, PasswordStorage};
    match resp {
        DaemonResponse::ServerConfigSaved(PasswordStorage::Keyring) => {
            "Connected! Password saved to your OS keychain.".to_string()
        }
        DaemonResponse::ServerConfigSaved(PasswordStorage::PasswordFile) => {
            "Connected! Password saved to your PasswordFile.".to_string()
        }
        DaemonResponse::ServerConfigSaved(PasswordStorage::PasswordEval) => {
            "Connected successfully! Password supplied by your PasswordEval command.".to_string()
        }
        DaemonResponse::ServerConfigSaved(PasswordStorage::Environment) => {
            "Connected successfully! Password supplied by FERROSONIC_PASSWORD.".to_string()
        }
        DaemonResponse::ServerConfigSaved(PasswordStorage::Inline) => {
            "Connected! No OS keychain found; password saved to the config file (owner-only)."
                .to_string()
        }
        _ => "Connected and loaded data!".to_string(),
    }
}
