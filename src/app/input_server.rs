//! Server-config page input.

use crossterm::event::{self, KeyCode};
use tracing::info;

use crate::error::Error;

use super::keys::Action;
use super::paging;
use super::{App, AppState, DaemonRequest, Page};

const MAX_FIELD_LEN: usize = 1024;
const SERVER_FIELD_COUNT: usize = 5;

impl App {
    // Cohesive single match/render; splitting would fragment one logical unit.
    #[allow(clippy::too_many_lines)]
    // significant_drop_tightening: tokio guard held to scope; not tightened (early-drop is borrow-blocked, spans a trailing await, or saves nothing before return).
    #[allow(clippy::significant_drop_tightening)]
    pub(super) async fn handle_server_key(&self, key: event::KeyEvent) -> Result<(), Error> {
        let ds = self.daemon_state.read().await;
        let mut cs = self.client_state.write().await;
        let state = AppState {
            daemon: &ds,
            client: &mut cs,
        };

        let field = state.client.server_state.selected_field;

        // A printable key types into a text field; it never runs a bound action there.
        let typing = field <= 2 && matches!(key.code, KeyCode::Char(_));
        let act = if typing {
            None
        } else {
            state.client.keymap.page_action(Page::Server, &key)
        };
        if let Some(jump) = act.and_then(Action::jump) {
            let height = paging::pane_rows(state.client.layout.content);
            state.client.server_state.selected_field =
                paging::jump_index(Some(field), SERVER_FIELD_COUNT, height, jump).unwrap_or(field);
            return Ok(());
        }

        match (act, key.code) {
            (Some(Action::ServerPrevField), _) if field > 0 => {
                state.client.server_state.selected_field -= 1;
            }
            (Some(Action::ServerNextField), _) if field < SERVER_FIELD_COUNT - 1 => {
                state.client.server_state.selected_field += 1;
            }
            (Some(Action::FocusNext), _) => {
                state.client.server_state.selected_field = (field + 1) % SERVER_FIELD_COUNT;
            }
            (None, KeyCode::Char(c)) => match field {
                0 => {
                    let t = &mut state.client.server_state.base_url;
                    if t.len() < MAX_FIELD_LEN {
                        t.push(c);
                    }
                }
                1 => {
                    let t = &mut state.client.server_state.username;
                    if t.len() < MAX_FIELD_LEN {
                        t.push(c);
                    }
                }
                2 => {
                    let s = &mut state.client.server_state.password;
                    if s.len() < MAX_FIELD_LEN {
                        s.push_char(c);
                    }
                }
                _ => {}
            },
            (None, KeyCode::Backspace) => match field {
                0 => {
                    state.client.server_state.base_url.pop();
                }
                1 => {
                    state.client.server_state.username.pop();
                }
                2 => {
                    state.client.server_state.password.pop_char();
                }
                _ => {}
            },
            (Some(Action::Activate), _) => {
                match field {
                    3 => {
                        let base_url = state.client.server_state.base_url.clone();
                        let username = state.client.server_state.username.clone();
                        let password = state.client.server_state.password.clone();
                        if url::Url::parse(&base_url).is_err() {
                            state.client.server_state.status = Some(
                                "Invalid URL (must start with http:// or https://)".to_string(),
                            );
                            return Ok(());
                        }
                        state.client.server_state.status =
                            Some("Testing connection...".to_string());
                        let _ = state;
                        drop(cs);
                        drop(ds);

                        match self
                            .client
                            .request(DaemonRequest::TestServerConnection {
                                base_url,
                                username,
                                password,
                            })
                            .await
                        {
                            Ok(crate::ipc::DaemonResponse::ConnectionTestResult {
                                ok,
                                message,
                            }) => {
                                let ds = self.daemon_state.read().await;
                                let mut cs = self.client_state.write().await;
                                let state = AppState {
                                    daemon: &ds,
                                    client: &mut cs,
                                };
                                state.client.server_state.status = Some(if ok {
                                    "Connection successful!".to_string()
                                } else {
                                    message
                                });
                            }
                            Ok(_) => {
                                let ds = self.daemon_state.read().await;
                                let mut cs = self.client_state.write().await;
                                let state = AppState {
                                    daemon: &ds,
                                    client: &mut cs,
                                };
                                state.client.server_state.status =
                                    Some("Unexpected daemon response".to_string());
                            }
                            Err(e) => {
                                let ds = self.daemon_state.read().await;
                                let mut cs = self.client_state.write().await;
                                let state = AppState {
                                    daemon: &ds,
                                    client: &mut cs,
                                };
                                state.client.server_state.status = Some(format!("IPC error: {e}"));
                            }
                        }
                        return Ok(());
                    }
                    4 => {
                        info!(
                            "Saving config: url='{}', user='{}'",
                            state.client.server_state.base_url, state.client.server_state.username
                        );
                        let base_url = state.client.server_state.base_url.clone();
                        let username = state.client.server_state.username.clone();
                        let password = state.client.server_state.password.clone();
                        if url::Url::parse(&base_url).is_err() {
                            state.client.server_state.status = Some(
                                "Invalid URL (must start with http:// or https://)".to_string(),
                            );
                            return Ok(());
                        }
                        state.client.server_state.status = Some("Saving...".to_string());
                        let _ = state;
                        drop(cs);
                        drop(ds);

                        match self
                            .client
                            .request(DaemonRequest::UpdateServerConfig {
                                base_url,
                                username,
                                password,
                            })
                            .await
                        {
                            Ok(resp) => {
                                info!("Config saved and refetched");
                                let ds = self.daemon_state.read().await;
                                let mut cs = self.client_state.write().await;
                                let state = AppState {
                                    daemon: &ds,
                                    client: &mut cs,
                                };
                                state.client.server_state.status = Some(server_save_status(&resp));
                            }
                            Err(e) => {
                                info!("Config save failed: {}", e);
                                let ds = self.daemon_state.read().await;
                                let mut cs = self.client_state.write().await;
                                let state = AppState {
                                    daemon: &ds,
                                    client: &mut cs,
                                };
                                state.client.server_state.status =
                                    Some(format!("Save failed: {e}"));
                            }
                        }
                        return Ok(());
                    }
                    _ => {} // Ignore Enter on text fields (handles paste with newlines)
                }
            }
            _ => {}
        }

        Ok(())
    }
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
