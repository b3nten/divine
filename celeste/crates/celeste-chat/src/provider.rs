//! Provider setup is a local modal, never a message or a draft. In particular, the
//! key editor doesn't share the composer's undo history, selections or clipboard writes.
use std::sync::{Arc, Mutex};

use celeste_client::{Client, ProviderId, ProviderInfo, ProviderRegistration};
use celeste_protocol::ProviderAuth;
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use futures_util::future::BoxFuture;

use crate::Result;

pub struct Registration {
    id: ProviderId,
    step: Step,
}

enum Step {
    Key(String),
    Browser(BoxFuture<'static, std::io::Result<String>>),
    Grok {
        prompt: Arc<Mutex<Option<DevicePrompt>>>,
        login: BoxFuture<'static, std::io::Result<String>>,
    },
    Saving(BoxFuture<'static, celeste_client::Result<ProviderInfo>>),
}

#[derive(Clone)]
struct DevicePrompt {
    url: String,
    code: String,
}

impl Registration {
    pub fn start(id: ProviderId, catalog_only: bool, client: &Client) -> Self {
        let step = if catalog_only {
            Self::save(client.clone(), id, None)
        } else {
            match id.auth() {
                ProviderAuth::CodexOAuth => {
                    Step::Browser(Box::pin(celeste_auth::codex::authorize_in_chat()))
                }
                ProviderAuth::GrokOAuth => Self::grok(),
                ProviderAuth::ApiKey => Step::Key(String::new()),
            }
        };
        Self { id, step }
    }

    fn grok() -> Step {
        let prompt = Arc::new(Mutex::new(None));
        let shown = Arc::clone(&prompt);
        let login = celeste_auth::grok::authorize(move |url, code| {
            if let Ok(mut prompt) = shown.lock() {
                *prompt = Some(DevicePrompt {
                    url: url.to_owned(),
                    code: code.to_owned(),
                });
            }
        });
        Step::Grok {
            prompt,
            login: Box::pin(login),
        }
    }

    /// True while a device login can update its visible prompt as polling proceeds.
    pub fn polling(&self) -> bool {
        matches!(self.step, Step::Grok { .. })
    }

    fn save(client: Client, id: ProviderId, api_key: Option<String>) -> Step {
        Step::Saving(Box::pin(async move {
            client
                .add_provider(ProviderRegistration { id, api_key })
                .await
        }))
    }

    pub fn display(&self) -> (String, String, &'static str) {
        let id = self.id.id();
        match &self.step {
            Step::Key(key) => (
                format!(" {id} · API key "),
                if key.is_empty() {
                    "Type or paste a key".into()
                } else {
                    "•".repeat(key.len().min(48))
                },
                " Enter save · Esc cancel ",
            ),
            Step::Browser(_) => (
                format!(" {id} · Sign in "),
                "Continue in your browser…".into(),
                " Esc cancel ",
            ),
            Step::Grok { prompt, .. } => {
                let prompt = prompt.lock().ok().and_then(|prompt| prompt.clone());
                let message = match prompt {
                    Some(DevicePrompt { url, code }) => {
                        format!("Open this URL in your browser:\n{url}\nCode: {code}")
                    }
                    None => "Continue in your browser…".into(),
                };
                (format!(" {id} · Sign in "), message, " Esc cancel ")
            }
            Step::Saving(_) => (format!(" {id} "), "Registering provider…".into(), ""),
        }
    }

    /// Return true to dismiss. Dropping a browser login closes its callback listener.
    /// Once submitted, the server may already have committed a credential; wait for its reply.
    pub fn handle(&mut self, event: Event, client: &Client) -> Result<bool> {
        if matches!(self.step, Step::Saving(_)) {
            return Ok(false);
        }
        if let Event::Key(key) = &event {
            if key.kind == KeyEventKind::Release {
                return Ok(false);
            }
            if key.code == KeyCode::Esc
                || (key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c'))
            {
                return Ok(true);
            }
        }
        let Step::Key(secret) = &mut self.step else {
            return Ok(false);
        };
        match event {
            Event::Paste(text) => append(secret, text.trim())?,
            Event::Key(KeyEvent {
                code,
                modifiers,
                kind,
                ..
            }) => {
                let ctrl = modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER);
                match code {
                    KeyCode::Enter if modifiers.is_empty() && kind == KeyEventKind::Press => {
                        if secret.is_empty() {
                            return Err("Enter an API key".into());
                        }
                        self.step =
                            Self::save(client.clone(), self.id, Some(std::mem::take(secret)));
                    }
                    KeyCode::Char('v' | 'V') if ctrl && kind == KeyEventKind::Press => {
                        let text = arboard::Clipboard::new()
                            .and_then(|mut c| c.get_text())
                            .map_err(|_| "Could not read clipboard")?;
                        append(secret, text.trim())?;
                    }
                    KeyCode::Char('u') if ctrl => secret.clear(),
                    KeyCode::Backspace => {
                        secret.pop();
                    }
                    KeyCode::Char(c) if !ctrl => append(secret, c.encode_utf8(&mut [0; 4]))?,
                    _ => (),
                }
            }
            _ => (),
        }
        Ok(false)
    }

    // The event loop may stop polling on any tick. Keep each future in the modal
    // so polling resumes the same login/request, never a second registration.
    pub async fn advance(&mut self, client: &Client) -> Result<Option<ProviderInfo>> {
        match &mut self.step {
            Step::Key(_) => std::future::pending().await,
            Step::Browser(login) | Step::Grok { login, .. } => {
                let bundle = login.await?;
                self.step = Self::save(client.clone(), self.id, Some(bundle));
                Ok(None)
            }
            Step::Saving(request) => Ok(Some(request.await?)),
        }
    }
}

fn append(secret: &mut String, text: &str) -> Result<()> {
    if !text.bytes().all(|b| b.is_ascii_graphic()) || secret.len() + text.len() > 8192 {
        return Err("Enter a single API key without spaces or line breaks".into());
    }
    secret.push_str(text);
    Ok(())
}

impl Registration {
    /// Simulate the device authorization callback in tests without network access.
    #[cfg(test)]
    pub(crate) fn show_grok_prompt(&mut self, url: &str, code: &str) -> bool {
        let Step::Grok { prompt, .. } = &mut self.step else {
            return false;
        };
        let Ok(mut prompt) = prompt.lock() else {
            return false;
        };
        *prompt = Some(DevicePrompt {
            url: url.into(),
            code: code.into(),
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use celeste_client::Endpoint;

    fn client() -> Client {
        Client::new(Endpoint {
            port: 0,
            token: String::new(),
        })
    }

    #[test]
    fn provider_auth_selects_api_key_and_device_login_flows() {
        let client = client();
        let xai = Registration::start(ProviderId::Xai, false, &client);
        assert_eq!(xai.display().0, " xai · API key ");
        assert!(!xai.polling());

        let grok = Registration::start(ProviderId::Grok, false, &client);
        let (title, message, help) = grok.display();
        assert_eq!(title, " grok · Sign in ");
        assert!(message.contains("Continue in your browser"));
        assert_eq!(help, " Esc cancel ");
        assert!(grok.polling());

        let codex = Registration::start(ProviderId::Codex, false, &client);
        assert!(codex.display().1.contains("Continue in your browser"));
        assert!(!codex.polling());
    }

    #[test]
    fn grok_device_login_shows_link_and_code_and_cancels() {
        let client = client();
        let mut registration = Registration::start(ProviderId::Grok, false, &client);
        assert!(registration.show_grok_prompt("https://accounts.x.ai/oauth2/device", "ABCD-1234",));
        let (title, message, help) = registration.display();
        assert_eq!(title, " grok · Sign in ");
        assert!(message.contains("https://accounts.x.ai/oauth2/device"));
        assert!(message.contains("ABCD-1234"));
        assert_eq!(help, " Esc cancel ");
        let cancel = Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(registration.handle(cancel, &client).unwrap());
    }

    #[test]
    fn catalog_only_skips_device_login() {
        let client = client();
        let registration = Registration::start(ProviderId::Grok, true, &client);
        assert!(registration.display().1.contains("Registering provider"));
        assert!(!registration.polling());
    }
}
