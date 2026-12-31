use crate::{PendingMessage, SessionOptions, ThreadId, TurnStatus, VERSION};
use celeste_core::{AssistantMessage, CompletionRequest, Delta};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const AUTH: &str = "/v3/auth";
/// Local daemon control only. Never routed on the mobile listener.
pub const REMOTE: &str = "/v3/remote";

#[derive(Serialize, Deserialize)]
pub struct Pairing {
    pub address: std::net::SocketAddrV4,
    pub fingerprint: String,
    pub token: String,
}

impl Pairing {
    pub fn code(&self) -> String {
        format!(
            "celeste1 {} {} {}",
            self.address, self.fingerprint, self.token
        )
    }
}

pub const LIVE: &str = "/v3/live";
pub const TURNS: &str = "/v3/turns";
pub const COMPLETIONS: &str = "/v3/completions";
pub const PROVIDERS: &str = "/v3/providers";
pub const VALIDATE_MODEL: &str = "/v3/models/validate";
pub const WORKSPACES: &str = "/v3/workspaces";
pub const SESSIONS: &str = "/v3/sessions";
pub const PREFERENCES: &str = "/v3/preferences";
pub const THREADS: &str = "/v3/threads";
pub const PROOF: &str = "x-celeste-proof";
pub const CHALLENGE: &str = "x-celeste-challenge";
pub const CHUNK_SIZE: usize = 256 * 1024;
pub const MAX_RECORD: usize = 512 * 1024 * 1024;

pub struct Handshake {
    pub client: String,
    pub server: String,
}

impl Handshake {
    pub fn new(endpoint: &crate::Endpoint, client: &str, server: &str) -> Option<Self> {
        use hmac::{Hmac, KeyInit, Mac};
        use sha2::Sha256;

        for value in [&endpoint.token, client, server] {
            if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
        }
        let proof = |role: &str| {
            let mut mac = Hmac::<Sha256>::new_from_slice(endpoint.token.as_bytes()).unwrap();
            mac.update(format!("celeste/v{VERSION}/{role}/{client}/{server}").as_bytes());
            mac.finalize()
                .into_bytes()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        Some(Self {
            client: format!("Bearer {}", proof("client")),
            server: proof("server"),
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetWorker {
    pub worker: Option<crate::ModelConfig>,
}

#[derive(Serialize, Deserialize)]
pub struct CreateWorkspace {
    pub directory: PathBuf,
}

#[derive(Serialize, Deserialize)]
pub struct CreateSession {
    pub title: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct UpdateThread {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<crate::ThreadPermission>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<crate::ApprovalMode>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetTitle {
    pub title: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidateModel {
    pub provider: String,
    pub model: String,
}

#[derive(Serialize, Deserialize)]
pub struct Completion {
    pub provider: String,
    pub model: String,
    pub request: CompletionRequest,
}

impl Completion {
    /// A request-level reasoning choice overrides the model preference.
    pub fn new(model: crate::ModelConfig, mut request: CompletionRequest) -> Self {
        request.reasoning = request.reasoning.or(model.reasoning);
        Self {
            provider: model.provider,
            model: model.model,
            request,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum CompletionEvent {
    Delta(Delta),
    Completed(AssistantMessage),
    Error(String),
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Open {
    Create {
        session_id: Option<u64>,
        options: SessionOptions,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        permission: Option<crate::ThreadPermission>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        approval: Option<crate::ApprovalMode>,
    },
    Attach {
        id: ThreadId,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Snapshot {
    Start {
        id: ThreadId,
        options: SessionOptions,
        #[serde(default)]
        permission: crate::ThreadPermission,
        #[serde(default)]
        approval: crate::ApprovalMode,
        count: usize,
        #[serde(default)]
        active: bool,
        #[serde(default)]
        turn: TurnStatus,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pending: Vec<PendingMessage>,
    },
    End,
    Error {
        error: String,
    },
}
