use super::*;
use crate::protocol::responses;
use celeste_core::InputCapabilities;
use serde_json::json;

pub struct Codex;

impl Provider for Codex {
    fn id(&self) -> crate::ProviderId {
        crate::ProviderId::Codex
    }

    fn defaults(&self) -> ProviderDefaults {
        ProviderDefaults {
            endpoint: "https://chatgpt.com/backend-api/codex",
            catalog: "openai",
            variables: &[],
            model: "gpt-5.4",
        }
    }

    fn inputs(&self, catalog: Option<InputCapabilities>) -> InputCapabilities {
        InputCapabilities {
            pdf: false,
            image: catalog.unwrap_or(InputCapabilities::ALL).image,
        }
    }

    fn request(&self, model: &ModelSpec, req: &CompletionRequest) -> Result<ProviderRequest> {
        let mut wire = responses::request(model, req)?;
        wire.headers.push(("originator".into(), "celeste".into()));
        if let Some(session_id) = req.session_id.as_deref().filter(|s| !s.is_empty()) {
            let key = responses::clamp_cache_key(session_id);
            wire.headers.push(("session-id".into(), key.clone()));
            wire.headers.push(("x-client-request-id".into(), key));
        }
        if let Some(turn_state) = req.turn_state.as_deref().filter(|s| !s.is_empty()) {
            wire.headers
                .push(("x-codex-turn-state".into(), turn_state.into()));
        }
        let body = wire.body.as_object_mut().expect("Responses request object");
        for key in [
            "max_output_tokens",
            "max_tokens",
            "temperature",
            "top_p",
            "stop",
        ] {
            body.remove(key);
        }
        // Keep the system prompt in a leading developer item instead of top-level
        // `instructions`: GPT-6.2+/6.3 appends `instructions` after `input`,
        // hurting prompt-cache reuse across turns.
        if !req.extra.contains_key("instructions") {
            body.remove("instructions");
            if let Some(system) = req.system.as_deref().filter(|s| !s.is_empty())
                && let Some(input) = body.get_mut("input").and_then(serde_json::Value::as_array_mut)
            {
                input.insert(0, json!({"role": "developer", "content": system}));
            }
        }
        body.insert("store".into(), false.into());
        Ok(wire)
    }

    fn decoder(&self, model: &ModelSpec) -> Box<dyn StreamDecoder> {
        responses::Decoder::boxed(model)
    }
}
