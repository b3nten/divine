use super::*;
use crate::protocol::{effort, responses};

pub(super) fn request(model: &ModelSpec, req: &CompletionRequest) -> Result<ProviderRequest> {
    let mut wire = responses::request(model, req)?;
    if let Some(level) = req.reasoning
        && wire.body.get("reasoning").is_some()
    {
        match supported_effort(model, effort(level)) {
            Some(value) => wire.body["reasoning"]["effort"] = value.into(),
            None => {
                wire.body.as_object_mut().unwrap().remove("reasoning");
            }
        }
    }
    Ok(wire)
}

fn supported_effort(model: &ModelSpec, desired: &'static str) -> Option<&'static str> {
    let family = |prefix: &str| {
        model.name == prefix
            || model
                .name
                .strip_prefix(prefix)
                .is_some_and(|s| s.starts_with('-'))
    };
    if model.supports_reasoning_effort == Some(false)
        || family("grok-build-0.1")
        || family("grok-4.20")
    {
        return None;
    }
    let levels = &model.reasoning_efforts;
    let capped = family("grok-4.5");
    if desired == "none"
        && !levels.iter().any(|v| v == "none")
        && (!levels.is_empty() || capped || family("grok-4.6") || family("grok-4.7"))
    {
        // Reasoning-only models reject an explicit `none`.
        return None;
    }
    let desired = if capped && desired == "xhigh" {
        "high"
    } else {
        desired
    };
    if levels.is_empty() || levels.iter().any(|v| v == desired) {
        return Some(desired);
    }
    if desired == "xhigh" && levels.iter().any(|v| v == "max") {
        return Some("max");
    }
    // Prefer the nearest offered level, breaking ties toward lower effort.
    const ORDER: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];
    let target = ORDER.iter().position(|v| *v == desired)?;
    ORDER
        .into_iter()
        .enumerate()
        .filter(|(_, value)| !capped || !matches!(*value, "xhigh" | "max"))
        .filter(|(_, value)| levels.iter().any(|v| v == value))
        .min_by_key(|(i, _)| i.abs_diff(target))
        .map(|(_, value)| value)
}
