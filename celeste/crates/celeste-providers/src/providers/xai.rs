use super::*;
use crate::protocol::responses;
use celeste_core::InputCapabilities;

pub struct Xai;

impl Provider for Xai {
    fn id(&self) -> crate::ProviderId {
        crate::ProviderId::Xai
    }

    fn defaults(&self) -> ProviderDefaults {
        ProviderDefaults {
            endpoint: "https://api.grok.com/v1",
            catalog: "xai",
            variables: &["XAI_API_KEY"],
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
