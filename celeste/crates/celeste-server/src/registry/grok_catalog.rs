//! The subscription listing determines access. models.dev only supplies metadata.
use super::{Registered, invalid};
use celeste_providers::catalog::{Limits, Modalities, ReasoningOption};
use serde_json::Value;
use std::{collections::BTreeMap, io};

fn positive_limit(value: &Value) -> Option<u32> {
    let n = value
        .as_u64()
        .and_then(|n| n.try_into().ok())
        .or_else(|| value.as_str()?.parse().ok())?;
    (n > 0).then_some(n)
}

pub(super) fn apply(entry: &mut Registered, bytes: &[u8]) -> io::Result<()> {
    // Decode fields independently: a malformed optional field or a non-model row
    // must not invalidate every other model (or the user's new sign-in).
    let listing: Value = serde_json::from_slice(bytes).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "Grok /models: expected JSON ({} bytes, line {}, column {})",
                bytes.len(),
                e.line(),
                e.column()
            ),
        )
    })?;
    let rows = [&listing["data"], &listing["models"], &listing]
        .into_iter()
        .find_map(Value::as_array)
        .ok_or_else(|| invalid("Grok /models: expected an array or a data/models array"))?;
    let mut models = BTreeMap::new();
    for row in rows {
        let Some(id) = row["id"]
            .as_str()
            .or_else(|| row["model"].as_str())
            .or_else(|| row.as_str())
        else {
            continue;
        };
        if id.is_empty()
            || id.contains("::")
            || id.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            continue;
        }
        let mut model = entry.catalog.get(id).cloned().unwrap_or_default();
        match row["api_backend"]
            .as_str()
            .or_else(|| row["backend"].as_str())
        {
            Some("responses" | "chat" | "language") => {
                model.modalities.get_or_insert_with(|| Modalities {
                    input: Some(vec!["text".into()]),
                    output: Some(vec!["text".into()]),
                });
            }
            None if entry.catalog.contains_key(id) => (),
            _ => continue,
        }
        if model.supports_text() == Some(false) {
            continue;
        }
        model.cost = None;
        model.tool_call = row["supports_tool_calling"].as_bool().or(model.tool_call);
        let limits = model.limit.get_or_insert(Limits {
            context: None,
            input: None,
            output: None,
        });
        limits.context = positive_limit(&row["context_window"])
            .or_else(|| positive_limit(&row["context_length"]))
            .or(limits.context);
        limits.output = positive_limit(&row["max_completion_tokens"])
            .or_else(|| positive_limit(&row["max_output_tokens"]))
            .or(limits.output);
        model.supports_reasoning_effort = row["supports_reasoning_effort"]
            .as_bool()
            .or(model.supports_reasoning_effort);
        if model.supports_reasoning_effort == Some(false) {
            model.reasoning_options = None;
        } else {
            let efforts: Vec<_> = row["reasoning_efforts"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.get("value").unwrap_or(v).as_str())
                .filter(|v| matches!(*v, "none" | "minimal" | "low" | "medium" | "high" | "xhigh"))
                .map(str::to_owned)
                .collect();
            if model.supports_reasoning_effort == Some(true) || !efforts.is_empty() {
                model.reasoning = Some(true);
            }
            if !efforts.is_empty() {
                model.reasoning_options = Some(vec![ReasoningOption {
                    kind: "effort".into(),
                    values: Some(efforts),
                }]);
            }
        }
        models.insert(id.to_owned(), model);
    }
    if models.is_empty() {
        return Err(invalid("no supported Grok subscription models available"));
    }
    entry.info.models = models.keys().cloned().collect();
    entry.catalog = models;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{ProviderId, parse_catalog};

    #[test]
    fn mixed_rows_and_optional_metadata_do_not_break_login() {
        let mut entry = parse_catalog(
            ProviderId::Grok,
            br#"{"xai":{"models":{"shared":{"tool_call":true,"reasoning":true}}}}"#,
        )
        .unwrap();
        let listing = br#"{"data":[null, {}, {"id":123},
            {"id":"shared","model":"alias","api_backend":"responses","backend":"other",
             "context_window":"500000","max_completion_tokens":-1,"reasoning_efforts":{},
             "supports_tool_calling":"unknown"}]}"#;
        apply(&mut entry, listing).unwrap();
        let info = entry.public_info();
        assert_eq!(info.models, ["shared"]);
        assert_eq!(info.details["shared"].context, Some(500000));
        assert_eq!(info.details["shared"].max_output, None);
        apply(&mut entry, br#"["shared"]"#).unwrap();
        apply(&mut entry, br#"{"models":[{"model":"shared"}]}"#).unwrap();
        for bad in ["<html>private</html>", r#"{"error":"private"}"#] {
            let error = apply(&mut entry, bad.as_bytes()).unwrap_err().to_string();
            assert!(error.contains("Grok /models") && !error.contains("private"));
        }
    }

    #[test]
    fn only_subscription_models_are_retained_and_account_limits_win() {
        let mut entry = parse_catalog(ProviderId::Grok, br#"{"xai":{"models":{"paid-only":{},"shared":{"tool_call":true,"limit":{"context":500}}}}}"#).unwrap();
        let listing = br#"{"data":[{"id":"shared","api_backend":"responses","context_window":200,"reasoning_efforts":[{"value":"low"},"high"]},{"id":"extra","api_backend":"language"},{"id":"picture","api_backend":"image"},{"id":"bad::id","api_backend":"chat"}]}"#;
        apply(&mut entry, listing).unwrap();
        assert_eq!(entry.info.models, ["extra", "shared"]);
        let public = entry.public_info();
        assert_eq!(public.models, ["shared"]);
        assert_eq!(public.details["shared"].efforts, ["low", "high"]);
        assert_eq!(public.details["shared"].context, Some(200));
        assert!(apply(&mut entry, br#"{"data":[]}"#).is_err());
        assert!(apply(&mut entry, b"invalid").is_err());
    }
}
