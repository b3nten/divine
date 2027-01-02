use super::*;
use crate::protocol::responses;
use celeste_core::InputCapabilities;

pub struct Grok;

impl Provider for Grok {
    fn id(&self) -> crate::ProviderId {
        crate::ProviderId::Grok
    }

    fn defaults(&self) -> ProviderDefaults {
        ProviderDefaults {
            endpoint: "https://api.x.ai/v1",
            catalog: "xai",
            variables: &[],
            model: "grok-4.7",
        }
    }

    fn inputs(&self, catalog: Option<InputCapabilities>) -> InputCapabilities {
        InputCapabilities {
            pdf: false,
            image: catalog.unwrap_or(InputCapabilities::ALL).image,
        }
    }

    fn request(&self, model: &ModelSpec, req: &CompletionRequest) -> Result<ProviderRequest> {
        super::grok_family::request(model, req)
    }

    fn decoder(&self, model: &ModelSpec) -> Box<dyn StreamDecoder> {
        responses::Decoder::boxed(model)
    }
}
