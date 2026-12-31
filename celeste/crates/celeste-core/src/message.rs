//! What a model reads and writes.
//!
//! A [`Message`] is one row of a transcript, tagged by who wrote it:
//! [`Message::System`] is prompt text, [`Message::User`] is what the person
//! typed or attached, [`Message::Assistant`] is what the model said and asked
//! for, [`Message::Tool`] is the answers to those calls, and [`Message::Notice`]
//! is harness-authored input such as a subagent report.
//!
//! Tool calls and their answers are structured fields of the assistant and
//! tool messages, which is how providers describe them — some put a call in
//! the content, some in a sibling field, some both — so the role-typed message
//! is the shape they can all be projected from, and the nesting lives in the
//! adapter and nowhere else.
//!
//! The loop never walks the parts to find calls; it asks
//! [`Message::tool_calls`], which is the same list without the noise.
//!
//! Two rules the runtime depends on, both cheap to state and impossible to
//! check here, because a message does not know what surrounds it:
//!
//! - a message with [`Message::tool_calls`] must be followed by tool results
//!   answering every one of those ids, and
//! - a message with [`Message::tool_results`] must not name a call that no
//!   message made.
//!
//! The history that stores the sequence enforces both.

use serde::{Deserialize, Serialize};

use crate::tools::{Attachment, ToolCall, ToolResult};

/// One piece of a user message. Attachments can stand alone; text is what the
/// person typed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UserPart {
    Text {
        text: String,
    },
    #[serde(alias = "image")]
    Attachment(Attachment),
}

impl UserPart {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text { text } => Some(text),
            Self::Attachment(_) => None,
        }
    }
}

/// One piece of an assistant message. A reply may hold several: reasoning that
/// led to the text, the text itself, the calls it wants run, and the provider
/// state that annotates the part that follows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AssistantPart {
    Text {
        text: String,
    },
    /// The model's own thinking. Providers that stream it separately from the
    /// answer keep it separate here, so a UI can fold it away and the request
    /// can put it back.
    Reasoning {
        text: String,
    },
    /// A call the model wants run, in the order it asked.
    ToolCall(ToolCall),
    /// Provider state that must go back where it came from: Gemini's thought
    /// signatures annotate the part that follows them, and a provider rejects
    /// the replay if the annotation is missing or moved.
    ///
    /// It is a part rather than a field of the message because only its
    /// neighbours know which part it belongs to, and it is never shown: it is
    /// bytes to keep, not text to read.
    Signature {
        data: String,
    },
}

impl AssistantPart {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }

    pub fn reasoning(text: impl Into<String>) -> Self {
        Self::Reasoning { text: text.into() }
    }

    pub fn signature(data: impl Into<String>) -> Self {
        Self::Signature { data: data.into() }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text { text } | Self::Reasoning { text } => Some(text),
            _ => None,
        }
    }
}

/// Provider state this crate does not model, carried so it can be sent back.
///
/// Gemini's thought signatures and Anthropic's encrypted reasoning are the
/// reason this exists: a provider that hands them out rejects the next turn if
/// they are missing, and inventing a field for each one would put provider
/// details in the middle of the transcript. It is opaque on purpose; only the
/// adapter that filled it reads it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProviderEcho(pub serde_json::Map<String, serde_json::Value>);

impl ProviderEcho {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, key: &str) -> Option<&serde_json::Value> {
        self.0.get(key)
    }

    pub fn insert(&mut self, key: impl Into<String>, value: serde_json::Value) {
        self.0.insert(key.into(), value);
    }
}

impl From<serde_json::Map<String, serde_json::Value>> for ProviderEcho {
    fn from(map: serde_json::Map<String, serde_json::Value>) -> Self {
        Self(map)
    }
}

/// Tokens one request and its answer cost.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: u32,
    pub output_tokens: u32,
    /// Input tokens served from the provider's prompt cache, when it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_input_tokens: Option<u32>,
    /// Output tokens spent thinking, when the provider counts them apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_tokens: Option<u32>,
}

impl Usage {
    pub fn total(&self) -> u32 {
        self.input_tokens + self.output_tokens
    }

    /// Adds another measurement of the same request, as a stream that reports
    /// usage more than once would.
    pub fn merge(&mut self, other: &Usage) {
        self.input_tokens = self.input_tokens.max(other.input_tokens);
        self.output_tokens = self.output_tokens.max(other.output_tokens);
        self.cached_input_tokens = self.cached_input_tokens.or(other.cached_input_tokens);
        self.reasoning_tokens = self.reasoning_tokens.or(other.reasoning_tokens);
    }
}

/// Why the model stopped. A turn is over when the assistant said something
/// with no tool calls; the reason says whether it meant to finish or was cut
/// off, which is the difference between an answer and a retry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StopReason {
    EndTurn,
    /// A stop sequence the caller supplied.
    StopSequence,
    /// The output budget ran out, so the text may end mid-sentence.
    MaxTokens,
    /// The model wants a tool run before it goes on.
    ToolUse,
    ContentFilter,
    Other {
        raw: String,
    },
}

impl StopReason {
    /// Whether the text that arrived is the whole text the model meant to
    /// write. A truncated reply wants another round, not a stored answer.
    pub fn is_truncated(&self) -> bool {
        matches!(self, Self::MaxTokens)
    }
}

/// What the model said, and what it asked for.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AssistantMessage {
    pub parts: Vec<AssistantPart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<StopReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    #[serde(default, skip_serializing_if = "ProviderEcho::is_empty")]
    pub echo: ProviderEcho,
}

impl AssistantMessage {
    pub fn new(parts: Vec<AssistantPart>) -> Self {
        Self {
            parts,
            stop: None,
            usage: None,
            echo: ProviderEcho::default(),
        }
    }

    /// An assistant message that says one thing and nothing else.
    pub fn text_message(text: impl Into<String>) -> Self {
        Self::new(vec![AssistantPart::text(text)])
    }

    /// Alias for [`AssistantMessage::text_message`].
    pub fn from_text(text: impl Into<String>) -> Self {
        Self::text_message(text)
    }

    /// An assistant message that asked for tools instead of answering.
    pub fn tool_use(calls: Vec<ToolCall>) -> Self {
        debug_assert!(
            calls.iter().all(|call| !call.id.is_empty()),
            "a tool call must carry the id its answer will name"
        );
        Self::new(calls.into_iter().map(AssistantPart::ToolCall).collect())
    }

    pub fn with_part(mut self, part: AssistantPart) -> Self {
        self.parts.push(part);
        self
    }

    pub fn with_stop(mut self, stop: StopReason) -> Self {
        self.stop = Some(stop);
        self
    }

    pub fn with_usage(mut self, usage: Usage) -> Self {
        self.usage = Some(usage);
        self
    }

    /// The text parts joined, which is what a UI shows and what a caller who
    /// only wants the answer reads.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for part in &self.parts {
            if let AssistantPart::Text { text: chunk } = part {
                text.push_str(chunk);
            }
        }
        text
    }

    /// The first text part, without copying, for the common single-part case.
    pub fn first_text(&self) -> Option<&str> {
        self.parts.iter().find_map(|part| match part {
            AssistantPart::Text { text } => Some(text.as_str()),
            _ => None,
        })
    }

    /// The reasoning parts joined, when the model thought out loud.
    pub fn reasoning(&self) -> Option<String> {
        let reasoning: String = self
            .parts
            .iter()
            .filter_map(|part| match part {
                AssistantPart::Reasoning { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        (!reasoning.is_empty()).then_some(reasoning)
    }

    pub fn tool_calls(&self) -> impl Iterator<Item = &ToolCall> {
        self.parts.iter().filter_map(|part| match part {
            AssistantPart::ToolCall(call) => Some(call),
            _ => None,
        })
    }

    pub fn is_tool_use(&self) -> bool {
        self.tool_calls().next().is_some()
    }

    /// An assistant message that carries nothing the model could act on. A
    /// turn that ends on one of these has failed rather than finished, so the
    /// loop treats it as an error instead of storing an empty answer.
    pub fn is_blank(&self) -> bool {
        self.text().is_empty() && !self.is_tool_use()
    }
}

/// A harness-authored message that is model input but not text authored by
/// the person: a child report, a child's question, a status notice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub body: String,
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub meta: serde_json::Map<String, serde_json::Value>,
}

impl Notice {
    pub fn new(kind: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            title: None,
            body: body.into(),
            meta: serde_json::Map::new(),
        }
    }

    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn with_meta(mut self, key: impl Into<String>, value: serde_json::Value) -> Self {
        self.meta.insert(key.into(), value);
        self
    }

    /// The notice written as the plain text a provider receives: the title
    /// above the body when both are present, otherwise whichever one is.
    pub fn wire_text(&self) -> String {
        match &self.title {
            Some(title) if !title.is_empty() => {
                if self.body.is_empty() {
                    title.clone()
                } else {
                    format!("{title}\n{}", self.body)
                }
            }
            _ => self.body.clone(),
        }
    }
}

/// One row of a transcript, tagged by who wrote it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum Message {
    System { text: String },
    User { parts: Vec<UserPart> },
    Assistant(AssistantMessage),
    Tool { results: Vec<ToolResult> },
    Notice(Notice),
}

impl Message {
    pub fn system(text: impl Into<String>) -> Self {
        Self::System { text: text.into() }
    }

    pub fn user(text: impl Into<String>) -> Self {
        Self::User {
            parts: vec![UserPart::text(text)],
        }
    }

    pub fn user_parts(parts: Vec<UserPart>) -> Self {
        Self::User { parts }
    }

    pub fn assistant(text: impl Into<String>) -> Self {
        Self::Assistant(AssistantMessage::text_message(text))
    }

    pub fn assistant_parts(parts: Vec<AssistantPart>) -> Self {
        Self::Assistant(AssistantMessage::new(parts))
    }

    /// An assistant message that asked for tools instead of answering.
    pub fn tool_use(calls: Vec<ToolCall>) -> Self {
        Self::Assistant(AssistantMessage::tool_use(calls))
    }

    /// The answers to the calls of the message before it.
    pub fn answers(results: Vec<ToolResult>) -> Self {
        debug_assert!(
            results.iter().all(|result| !result.id.is_empty()),
            "a tool result must name the call it answers"
        );
        Self::Tool { results }
    }

    pub fn notice(notice: Notice) -> Self {
        Self::Notice(notice)
    }

    pub fn with_attachment(mut self, file: Attachment) -> Self {
        if let Self::User { parts } = &mut self {
            parts.push(UserPart::Attachment(file));
        } else {
            debug_assert!(false, "only a user message can carry an attachment");
        }
        self
    }

    pub fn with_stop(mut self, stop: StopReason) -> Self {
        if let Self::Assistant(message) = &mut self {
            message.stop = Some(stop);
        }
        self
    }

    pub fn with_usage(mut self, usage: Usage) -> Self {
        if let Self::Assistant(message) = &mut self {
            message.usage = Some(usage);
        }
        self
    }

    /// User-authored input for an interactive or one-shot turn. Images can
    /// stand alone; tool traffic and notices cannot.
    pub fn is_user_input(&self) -> bool {
        matches!(self, Self::User { parts } if parts.iter().any(|part| match part {
            UserPart::Text { text } => !text.trim().is_empty(),
            UserPart::Attachment(_) => true,
        }))
    }

    /// Whether this message is what the model said, as opposed to something
    /// the harness put in the transcript.
    pub fn is_model_output(&self) -> bool {
        matches!(self, Self::Assistant(_))
    }

    pub fn is_notice(&self) -> bool {
        matches!(self, Self::Notice(_))
    }

    pub fn as_assistant(&self) -> Option<&AssistantMessage> {
        match self {
            Self::Assistant(message) => Some(message),
            _ => None,
        }
    }

    pub fn as_assistant_mut(&mut self) -> Option<&mut AssistantMessage> {
        match self {
            Self::Assistant(message) => Some(message),
            _ => None,
        }
    }

    pub fn as_notice(&self) -> Option<&Notice> {
        match self {
            Self::Notice(notice) => Some(notice),
            _ => None,
        }
    }

    /// The text parts joined, which is what a UI shows and what a caller who
    /// only wants the answer reads. A notice renders as its wire text.
    pub fn text(&self) -> String {
        match self {
            Self::System { text } => text.clone(),
            Self::User { parts } => parts.iter().filter_map(UserPart::as_text).collect(),
            Self::Assistant(message) => message.text(),
            Self::Tool { .. } => String::new(),
            Self::Notice(notice) => notice.wire_text(),
        }
    }

    /// The first text part, without copying, for the common single-part case.
    pub fn first_text(&self) -> Option<&str> {
        match self {
            Self::System { text } => Some(text),
            Self::User { parts } => parts.iter().find_map(UserPart::as_text),
            Self::Assistant(message) => message.first_text(),
            Self::Tool { .. } => None,
            Self::Notice(notice) => Some(notice.body.as_str()),
        }
    }

    /// The reasoning parts joined, when the model thought out loud.
    pub fn reasoning(&self) -> Option<String> {
        self.as_assistant().and_then(AssistantMessage::reasoning)
    }

    pub fn tool_calls(&self) -> impl Iterator<Item = &ToolCall> {
        self.as_assistant()
            .into_iter()
            .flat_map(|message| message.tool_calls())
    }

    pub fn tool_results(&self) -> impl Iterator<Item = &ToolResult> {
        let results: &[ToolResult] = match self {
            Self::Tool { results } => results.as_slice(),
            _ => &[],
        };
        results.iter()
    }

    pub fn is_tool_use(&self) -> bool {
        self.tool_calls().next().is_some()
    }

    pub fn is_tool_answer(&self) -> bool {
        self.tool_results().next().is_some()
    }

    /// A message that carries nothing the model could act on. A turn that
    /// ends on one of these has failed rather than finished, so the loop
    /// treats it as an error instead of storing an empty answer.
    pub fn is_blank(&self) -> bool {
        self.text().is_empty() && !self.is_tool_use()
    }

    pub fn stop(&self) -> Option<&StopReason> {
        self.as_assistant()
            .and_then(|message| message.stop.as_ref())
    }

    pub fn usage(&self) -> Option<Usage> {
        self.as_assistant().and_then(|message| message.usage)
    }
}

impl From<AssistantMessage> for Message {
    fn from(message: AssistantMessage) -> Self {
        Self::Assistant(message)
    }
}

impl From<Notice> for Message {
    fn from(notice: Notice) -> Self {
        Self::Notice(notice)
    }
}

/// The old flat part type, kept only so transcripts written before the
/// role-typed split still deserialize.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum LegacyPart {
    Text {
        text: String,
    },
    Reasoning {
        text: String,
    },
    #[serde(alias = "image")]
    Attachment(Attachment),
    ToolCall(ToolCall),
    ToolResult(ToolResult),
    Signature {
        data: String,
    },
}

impl LegacyPart {
    fn kind(&self) -> &'static str {
        match self {
            Self::Text { .. } => "a text part",
            Self::Reasoning { .. } => "a reasoning part",
            Self::Attachment(_) => "an attachment",
            Self::ToolCall(_) => "a tool call",
            Self::ToolResult(_) => "a tool result",
            Self::Signature { .. } => "a signature",
        }
    }
}

fn some<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// The union of the new tagged representation and the old flat one.
#[derive(Deserialize)]
struct RawMessage {
    role: String,
    #[serde(default, deserialize_with = "some")]
    text: Option<String>,
    #[serde(default, deserialize_with = "some")]
    parts: Option<Vec<LegacyPart>>,
    #[serde(default, deserialize_with = "some")]
    results: Option<Vec<ToolResult>>,
    #[serde(default)]
    subagent_report: bool,
    #[serde(default)]
    stop: Option<StopReason>,
    #[serde(default)]
    usage: Option<Usage>,
    #[serde(default)]
    echo: ProviderEcho,
    #[serde(default, deserialize_with = "some")]
    kind: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default, deserialize_with = "some")]
    body: Option<String>,
    #[serde(default)]
    meta: serde_json::Map<String, serde_json::Value>,
}

impl RawMessage {
    fn into_message(self) -> Result<Message, String> {
        let RawMessage {
            role,
            text,
            parts,
            results,
            subagent_report,
            stop,
            usage,
            echo,
            kind,
            title,
            body,
            meta,
        } = self;

        match role.as_str() {
            "system" => {
                let text = match (text, parts) {
                    (Some(text), _) => text,
                    (None, Some(parts)) => parts
                        .into_iter()
                        .filter_map(|part| match part {
                            LegacyPart::Text { text } => Some(text),
                            _ => None,
                        })
                        .collect(),
                    (None, None) => {
                        return Err("a system message needs text or parts".to_string());
                    }
                };
                Ok(Message::System { text })
            }
            "user" if subagent_report => {
                let parts = parts.ok_or_else(|| "a subagent report needs parts".to_string())?;
                let text: String = parts
                    .into_iter()
                    .filter_map(|part| match part {
                        LegacyPart::Text { text } => Some(text),
                        _ => None,
                    })
                    .collect();
                Ok(Message::Notice(legacy_notice(&text)))
            }
            "user" => {
                let parts = parts.ok_or_else(|| "a user message needs parts".to_string())?;
                let parts = parts
                    .into_iter()
                    .map(|part| match part {
                        LegacyPart::Text { text } => Ok(UserPart::Text { text }),
                        LegacyPart::Attachment(file) => Ok(UserPart::Attachment(file)),
                        other => Err(format!("a user message cannot carry {}", other.kind())),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Message::User { parts })
            }
            "assistant" => {
                let parts = parts.ok_or_else(|| "an assistant message needs parts".to_string())?;
                let parts = parts
                    .into_iter()
                    .map(|part| match part {
                        LegacyPart::Text { text } => Ok(AssistantPart::Text { text }),
                        LegacyPart::Reasoning { text } => Ok(AssistantPart::Reasoning { text }),
                        LegacyPart::ToolCall(call) => Ok(AssistantPart::ToolCall(call)),
                        LegacyPart::Signature { data } => Ok(AssistantPart::Signature { data }),
                        other => Err(format!(
                            "an assistant message cannot carry {}",
                            other.kind()
                        )),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Message::Assistant(AssistantMessage {
                    parts,
                    stop,
                    usage,
                    echo,
                }))
            }
            "tool" => {
                let results = match results {
                    Some(results) => results,
                    None => parts
                        .ok_or_else(|| "a tool message needs results or parts".to_string())?
                        .into_iter()
                        .filter_map(|part| match part {
                            LegacyPart::ToolResult(result) => Some(result),
                            _ => None,
                        })
                        .collect(),
                };
                Ok(Message::Tool { results })
            }
            "notice" => {
                let kind = kind.ok_or_else(|| "a notice message needs a kind".to_string())?;
                let body = body.ok_or_else(|| "a notice message needs a body".to_string())?;
                Ok(Message::Notice(Notice {
                    kind,
                    title,
                    body,
                    meta,
                }))
            }
            other => Err(format!("unknown message role {other:?}")),
        }
    }
}

impl<'de> Deserialize<'de> for Message {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        RawMessage::deserialize(deserializer)?
            .into_message()
            .map_err(serde::de::Error::custom)
    }
}

/// Turns a legacy `subagent_report` user message back into a structured
/// notice. Only runtime-marked reports reach this, so pasted XML in ordinary
/// user text is never interpreted as an agent identity.
fn legacy_notice(text: &str) -> Notice {
    if let Some((heading, body)) = text.split_once('\n')
        && heading.starts_with("Subagent ")
    {
        let kind = if heading.contains(" asks (") {
            "subagent.question"
        } else if heading == "Subagent awaiting answer" {
            "subagent.waiting"
        } else if heading.ends_with(" failed") || heading.ends_with("stopped at the round limit") {
            "subagent.error"
        } else {
            "subagent.report"
        };
        return Notice {
            kind: kind.to_string(),
            title: Some(heading.to_owned()),
            body: body.to_owned(),
            meta: serde_json::Map::new(),
        };
    }

    if let Some((heading, rest)) = text.split_once('\n')
        && heading.starts_with("<subagent ")
        && let Some(inner) = rest.strip_suffix("\n</subagent>")
    {
        let role = attr(heading, "name").unwrap_or("Subagent");
        let id = attr(heading, "id").unwrap_or("?");
        return Notice {
            kind: "subagent.report".to_string(),
            title: Some(format!("Subagent {role} #{id}")),
            body: inner.to_owned(),
            meta: serde_json::Map::new(),
        };
    }

    Notice {
        kind: "subagent.report".to_string(),
        title: None,
        body: text.to_owned(),
        meta: serde_json::Map::new(),
    }
}

fn attr<'a>(heading: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("{key}=\"");
    let rest = heading.split_once(needle.as_str())?.1;
    let (value, _) = rest.split_once('"')?;
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{ToolOutput, ToolStatus};
    use serde_json::json;

    #[test]
    fn a_user_message_says_what_the_person_typed() {
        let message = Message::user("hello");
        assert!(matches!(&message, Message::User { parts } if parts == &[UserPart::text("hello")]));
        assert_eq!(message.text(), "hello");
        assert_eq!(message.first_text(), Some("hello"));
        assert!(message.is_user_input());
        assert!(!message.is_model_output());
        assert!(!message.is_notice());
        assert!(message.as_assistant().is_none());
        assert!(message.as_notice().is_none());
        assert!(!message.is_tool_use());
        assert!(!message.is_tool_answer());
        assert!(!message.is_blank());
        assert_eq!(message.stop(), None);
        assert_eq!(message.usage(), None);
    }

    #[test]
    fn user_input_can_be_an_attachment_without_text() {
        let file = Attachment::new("image.png", "image/png", vec![1]);
        let mut message = Message::user_parts(vec![]).with_attachment(file.clone());
        assert!(message.is_user_input());
        assert_eq!(message.first_text(), None);
        assert_eq!(message.text(), "");
        assert!(matches!(
            &message,
            Message::User { parts } if parts == &[UserPart::Attachment(file.clone())]
        ));
        assert!(!Message::user("  ").is_user_input());
        assert!(!Message::assistant("hello").is_user_input());
        assert!(!Message::system("prompt").is_user_input());
        assert!(!Message::notice(Notice::new("subagent.report", "hello")).is_user_input());
        // Attachments can be added in order alongside text.
        message = Message::user("look").with_attachment(file.clone());
        assert_eq!(message.text(), "look");
        assert_eq!(
            message.first_text(),
            Some("look"),
            "text stays readable beside an attachment"
        );
        assert!(matches!(
            &message,
            Message::User { parts }
                if matches!(parts.as_slice(), [UserPart::Text { .. }, UserPart::Attachment(_)])
        ));
    }

    #[test]
    fn an_assistant_turn_keeps_its_reasoning_apart_from_its_answer() {
        let message = Message::assistant_parts(vec![
            AssistantPart::reasoning("thinking"),
            AssistantPart::text("done"),
        ]);
        assert!(matches!(message, Message::Assistant(_)));
        assert!(message.is_model_output());
        assert_eq!(message.text(), "done");
        assert_eq!(message.first_text(), Some("done"));
        assert_eq!(message.reasoning().as_deref(), Some("thinking"));
        let Message::Assistant(assistant) = &message else {
            panic!()
        };
        assert_eq!(assistant.parts.len(), 2);
        assert_eq!(assistant.parts[0].as_text(), Some("thinking"));
        assert_eq!(assistant.parts[1].as_text(), Some("done"));
    }

    #[test]
    fn a_tool_round_is_a_call_then_its_answer() {
        let call = ToolCall::new("c1", "read", json!({"path": "a.txt"}));
        let use_msg = Message::tool_use(vec![call]);
        assert!(use_msg.is_model_output());
        assert!(use_msg.is_tool_use());
        assert!(!use_msg.is_tool_answer());
        assert!(!use_msg.is_blank(), "a call is content, even with no text");
        assert_eq!(use_msg.tool_calls().count(), 1);

        let result = ToolResult::ok("c1", "read", ToolOutput::text("ok"));
        let answer = Message::answers(vec![result]);
        assert!(matches!(answer, Message::Tool { .. }));
        assert!(answer.is_tool_answer());
        assert_eq!(answer.tool_results().next().unwrap().status, ToolStatus::Ok);
        assert!(!answer.is_tool_use());
        assert!(!answer.is_model_output());
        assert!(!answer.is_user_input());
        assert_eq!(answer.text(), "");
        assert_eq!(answer.first_text(), None);
    }

    #[test]
    fn old_image_parts_and_tool_outputs_still_deserialize() {
        let image = json!({"media_type":"image/png","data":"AQID"});
        let mut old = image.clone();
        old["kind"] = json!("image");
        let UserPart::Attachment(file) = serde_json::from_value::<UserPart>(old).unwrap() else {
            panic!()
        };
        let out: ToolOutput =
            serde_json::from_value(json!({"text":"caption", "image":image})).unwrap();
        assert_eq!(out.attachments, [file]);
        let encoded = serde_json::to_value(&out).unwrap();
        assert!(encoded.get("image").is_none());
        assert_eq!(encoded["attachments"][0]["data"], "AQID");
        assert_eq!(serde_json::from_value::<ToolOutput>(encoded).unwrap(), out);
    }

    #[test]
    fn attachments_stay_with_the_call_that_produced_them() {
        let mut output = ToolOutput::text("[image: pic.png 1KB 4x2]");
        output.attachments.push(Attachment {
            name: None,
            pages: None,
            media_type: "image/png".to_string(),
            data: vec![1, 2, 3],
        });
        let answer = Message::answers(vec![
            ToolResult::ok("c1", "view_image", output),
            ToolResult::ok("c2", "read", ToolOutput::text("ok")),
        ]);
        let results: Vec<_> = answer.tool_results().collect();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].text(), "[image: pic.png 1KB 4x2]");
        let Message::Tool { results: stored } = &answer else {
            panic!()
        };
        assert_eq!(stored.len(), 2);
        assert_eq!(results[0].output.attachments[0].data, [1, 2, 3]);
        assert!(results[1].output.attachments.is_empty());
    }

    #[test]
    fn calls_keep_the_order_the_model_asked_in() {
        let message = Message::assistant_parts(vec![
            AssistantPart::text("two at once"),
            AssistantPart::ToolCall(ToolCall::new("a", "read", json!({}))),
            AssistantPart::ToolCall(ToolCall::new("b", "write", json!({}))),
        ]);
        let ids: Vec<&str> = message.tool_calls().map(|call| call.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(message.text(), "two at once");
    }

    #[test]
    fn a_signature_stays_where_the_provider_put_it() {
        let message = Message::assistant_parts(vec![
            AssistantPart::reasoning("thinking"),
            AssistantPart::signature("c2ln"),
            AssistantPart::ToolCall(ToolCall::new("c1", "read", json!({}))),
        ]);
        let Message::Assistant(assistant) = &message else {
            panic!()
        };
        assert_eq!(assistant.parts.len(), 3);
        assert_eq!(
            assistant.parts[1],
            AssistantPart::Signature {
                data: "c2ln".to_string()
            }
        );
        // It is not text, so it never leaks into what a person reads.
        assert_eq!(message.text(), "");
        assert_eq!(message.reasoning().as_deref(), Some("thinking"));
        // ...and it survives the transcript being written down.
        let json = serde_json::to_string(&message).unwrap();
        let back: Message = serde_json::from_str(&json).unwrap();
        assert_eq!(back, message);
    }

    #[test]
    fn a_truncated_reply_says_so() {
        assert!(StopReason::MaxTokens.is_truncated());
        assert!(!StopReason::EndTurn.is_truncated());
        assert!(!StopReason::ToolUse.is_truncated());
    }

    #[test]
    fn provider_state_rides_along_untouched() {
        let mut echo = ProviderEcho::default();
        assert!(echo.is_empty());
        echo.insert("thought_signature", json!("c2lnbmF0dXJl"));

        let mut message = Message::assistant("hi");
        message.as_assistant_mut().unwrap().echo = echo;
        let json = serde_json::to_string(&message).unwrap();
        assert!(json.contains("thought_signature"));
        let back: Message = serde_json::from_str(&json).unwrap();
        assert_eq!(back, message);
        assert!(!back.as_assistant().unwrap().echo.is_empty());
    }

    #[test]
    fn usage_is_added_up_the_way_a_provider_reports_it() {
        let mut usage = Usage {
            input_tokens: 10,
            output_tokens: 3,
            ..Usage::default()
        };
        assert_eq!(usage.total(), 13);
        usage.merge(&Usage {
            input_tokens: 10,
            output_tokens: 7,
            cached_input_tokens: Some(4),
            reasoning_tokens: None,
        });
        assert_eq!(usage.output_tokens, 7);
        assert_eq!(usage.cached_input_tokens, Some(4));
    }

    #[test]
    fn assistant_constructors_and_builders_keep_their_fields() {
        let mut assistant = AssistantMessage::new(vec![]);
        assert_eq!(assistant, AssistantMessage::default());
        assert!(assistant.is_blank());
        assert_eq!(assistant.text(), "");
        assert_eq!(assistant.first_text(), None);
        assert_eq!(assistant.reasoning(), None);
        assert!(!assistant.is_tool_use());

        assistant = assistant
            .with_part(AssistantPart::text("hello"))
            .with_part(AssistantPart::reasoning("why"))
            .with_stop(StopReason::EndTurn)
            .with_usage(Usage {
                input_tokens: 1,
                output_tokens: 2,
                ..Usage::default()
            });
        assert_eq!(assistant.text(), "hello");
        assert_eq!(assistant.first_text(), Some("hello"));
        assert_eq!(assistant.reasoning().as_deref(), Some("why"));
        assert_eq!(assistant.stop, Some(StopReason::EndTurn));
        assert_eq!(assistant.usage.unwrap().total(), 3);
        assert!(!assistant.is_blank());

        assert_eq!(
            AssistantMessage::text_message("same"),
            AssistantMessage::from_text("same")
        );
        assert_eq!(AssistantMessage::text_message("same").text(), "same");
    }

    #[test]
    fn message_builders_set_assistant_fields_and_expose_them() {
        let usage = Usage {
            input_tokens: 5,
            output_tokens: 6,
            ..Usage::default()
        };
        let message = Message::assistant("hi")
            .with_stop(StopReason::MaxTokens)
            .with_usage(usage);
        assert_eq!(message.stop(), Some(&StopReason::MaxTokens));
        assert_eq!(message.usage(), Some(usage));
        assert!(message.is_model_output());

        // Setting assistant-only fields on another role leaves it unchanged.
        let user = Message::user("hi")
            .with_stop(StopReason::EndTurn)
            .with_usage(usage);
        assert_eq!(user, Message::user("hi"));
        assert_eq!(user.stop(), None);
        assert_eq!(user.usage(), None);
    }

    #[test]
    fn assistant_message_converts_into_message() {
        let assistant = AssistantMessage::text_message("hi").with_stop(StopReason::EndTurn);
        let message: Message = assistant.clone().into();
        assert_eq!(message, Message::Assistant(assistant));
        assert_eq!(message.as_assistant().unwrap().text(), "hi");
        let notice: Message = Notice::new("kind", "body").into();
        assert!(notice.is_notice());
        assert_eq!(notice.as_notice().unwrap().kind, "kind");
    }

    #[test]
    fn blank_and_tool_helpers_agree_across_roles() {
        assert!(Message::system("").is_blank());
        assert!(!Message::system("prompt").is_blank());
        assert!(Message::user("").is_blank());
        assert!(!Message::user("hi").is_blank());
        assert!(
            Message::user_parts(vec![UserPart::Attachment(Attachment::new(
                "a.png",
                "image/png",
                vec![1]
            ))])
            .is_blank()
        );
        assert!(Message::assistant("").is_blank());
        assert!(!Message::assistant("hi").is_blank());
        assert!(Message::tool_use(vec![ToolCall::new("c1", "read", json!({}))]).is_tool_use());
        assert!(!Message::tool_use(vec![ToolCall::new("c1", "read", json!({}))]).is_blank());
        assert!(Message::notice(Notice::new("subagent.report", "")).is_blank());
        assert!(!Message::notice(Notice::new("subagent.report", "body")).is_blank());
    }

    #[test]
    fn notice_builders_and_wire_text() {
        let notice = Notice::new("subagent.report", "details")
            .with_title("Subagent Ada")
            .with_meta("agent", json!("Ada"))
            .with_meta("task", json!(1));
        assert_eq!(notice.kind, "subagent.report");
        assert_eq!(notice.title.as_deref(), Some("Subagent Ada"));
        assert_eq!(notice.body, "details");
        assert_eq!(notice.meta.get("agent"), Some(&json!("Ada")));
        assert_eq!(notice.meta.get("task"), Some(&json!(1)));
        assert_eq!(notice.wire_text(), "Subagent Ada\ndetails");

        assert_eq!(
            Notice::new("k", "body").with_title("title").wire_text(),
            "title\nbody"
        );
        assert_eq!(
            Notice::new("k", "").with_title("title").wire_text(),
            "title"
        );
        assert_eq!(Notice::new("k", "body").with_title("").wire_text(), "body");
        assert_eq!(Notice::new("k", "body").wire_text(), "body");
        assert_eq!(
            Notice::new("k", "line one\nline two")
                .with_title("title")
                .wire_text(),
            "title\nline one\nline two"
        );
        assert_eq!(Notice::new("k", "").wire_text(), "");
    }

    #[test]
    fn new_messages_serialize_in_the_tagged_role_shape() {
        assert_eq!(
            serde_json::to_value(Message::system("be brief")).unwrap(),
            json!({"role": "system", "text": "be brief"})
        );

        let attachment = Attachment::new("image.png", "image/png", vec![1, 2, 3]);
        let user = Message::user("look").with_attachment(attachment);
        let value = serde_json::to_value(&user).unwrap();
        assert_eq!(value["role"], "user");
        assert_eq!(value["parts"][0], json!({"kind": "text", "text": "look"}));
        assert_eq!(value["parts"][1]["kind"], "attachment");
        assert_eq!(value["parts"][1]["media_type"], "image/png");
        assert_eq!(value["parts"][1]["data"], "AQID");
        assert!(value.get("subagent_report").is_none());

        let usage = Usage {
            input_tokens: 10,
            output_tokens: 2,
            cached_input_tokens: Some(4),
            reasoning_tokens: None,
        };
        let assistant = Message::assistant_parts(vec![
            AssistantPart::reasoning("thinking"),
            AssistantPart::text("hi"),
        ])
        .with_stop(StopReason::EndTurn)
        .with_usage(usage);
        let value = serde_json::to_value(&assistant).unwrap();
        assert_eq!(value["role"], "assistant");
        assert_eq!(
            value["parts"],
            json!([
                {"kind": "reasoning", "text": "thinking"},
                {"kind": "text", "text": "hi"}
            ])
        );
        assert_eq!(value["stop"], json!({"kind": "end_turn"}));
        assert_eq!(
            value["usage"],
            json!({"input_tokens": 10, "output_tokens": 2, "cached_input_tokens": 4})
        );
        assert!(value.get("echo").is_none());

        let result = ToolResult::ok("c1", "read", ToolOutput::text("ok"));
        let tool = Message::answers(vec![result]);
        let value = serde_json::to_value(&tool).unwrap();
        assert_eq!(value["role"], "tool");
        assert_eq!(value["results"][0]["id"], "c1");
        assert!(value.get("parts").is_none());

        let notice = Message::notice(
            Notice::new("subagent.report", "details")
                .with_title("Subagent Ada")
                .with_meta("agent", json!("Ada")),
        );
        let value = serde_json::to_value(&notice).unwrap();
        assert_eq!(
            value,
            json!({
                "role": "notice",
                "kind": "subagent.report",
                "title": "Subagent Ada",
                "body": "details",
                "meta": {"agent": "Ada"}
            })
        );

        let bare = Message::notice(Notice::new("subagent.report", "details"));
        let value = serde_json::to_value(&bare).unwrap();
        assert_eq!(
            value,
            json!({"role": "notice", "kind": "subagent.report", "body": "details"})
        );

        for message in [Message::system("s"), user, assistant, tool, notice, bare] {
            let encoded = serde_json::to_string(&message).unwrap();
            let decoded: Message = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, message);
        }
    }

    #[test]
    fn legacy_system_parts_deserialize() {
        let legacy = json!({
            "role": "system",
            "parts": [{"kind": "text", "text": "be brief"}]
        });
        let message: Message = serde_json::from_value(legacy).unwrap();
        assert_eq!(
            message,
            Message::System {
                text: "be brief".into()
            }
        );
        assert_eq!(message.text(), "be brief");
        assert_eq!(message.first_text(), Some("be brief"));

        // A new system message uses the flat `text` field.
        let new: Message = serde_json::from_value(json!({
            "role": "system",
            "text": "be brief"
        }))
        .unwrap();
        assert_eq!(
            new,
            Message::System {
                text: "be brief".into()
            }
        );
    }

    #[test]
    fn legacy_user_messages_and_image_parts_deserialize() {
        let legacy = json!({
            "role": "user",
            "parts": [
                {"kind": "text", "text": "look at this"},
                {"kind": "image", "media_type": "image/png", "data": "AQID"}
            ]
        });
        let message: Message = serde_json::from_value(legacy).unwrap();
        let Message::User { parts } = &message else {
            panic!()
        };
        assert_eq!(parts[0], UserPart::text("look at this"));
        assert_eq!(
            parts[1],
            UserPart::Attachment(Attachment {
                name: None,
                pages: None,
                media_type: "image/png".into(),
                data: vec![1, 2, 3],
            })
        );
        assert!(message.is_user_input());
        assert_eq!(message.text(), "look at this");

        let legacy_false = json!({
            "role": "user",
            "subagent_report": false,
            "parts": [{"kind": "text", "text": "hi"}]
        });
        let message: Message = serde_json::from_value(legacy_false).unwrap();
        assert_eq!(message, Message::user("hi"));
    }

    #[test]
    fn legacy_subagent_reports_become_structured_notices() {
        let cases = [
            (
                "Subagent Ada asks (reply with send_worker to Ada)\nGlobal or local?",
                "subagent.question",
                "Subagent Ada asks (reply with send_worker to Ada)",
                "Global or local?",
            ),
            (
                "Subagent awaiting answer\nwaiting on Ada",
                "subagent.waiting",
                "Subagent awaiting answer",
                "waiting on Ada",
            ),
            (
                "Subagent Ada failed\nsomething broke",
                "subagent.error",
                "Subagent Ada failed",
                "something broke",
            ),
            (
                "Subagent Ada stopped at the round limit\nUnanswered question: why?",
                "subagent.error",
                "Subagent Ada stopped at the round limit",
                "Unanswered question: why?",
            ),
            (
                "Subagent Ada · reviewer · task 1 · idle\n**Passed**",
                "subagent.report",
                "Subagent Ada · reviewer · task 1 · idle",
                "**Passed**",
            ),
        ];
        for (text, kind, title, body) in cases {
            let legacy = json!({
                "role": "user",
                "subagent_report": true,
                "parts": [{"kind": "text", "text": text}]
            });
            let message: Message = serde_json::from_value(legacy).unwrap();
            let notice = message.as_notice().unwrap_or_else(|| panic!("{text:?}"));
            assert_eq!(notice.kind, kind, "{text:?}");
            assert_eq!(notice.title.as_deref(), Some(title), "{text:?}");
            assert_eq!(notice.body, body, "{text:?}");
            assert!(notice.meta.is_empty());
            assert!(message.is_notice());
            assert!(!message.is_user_input());
            assert_eq!(message.text(), *text, "wire text round-trips");
        }
    }

    #[test]
    fn legacy_subagent_xml_reports_become_notices() {
        let legacy = json!({
            "role": "user",
            "subagent_report": true,
            "parts": [{
                "kind": "text",
                "text": "<subagent id=\"2\" name=\"legacy\">\nOld report\n</subagent>"
            }]
        });
        let message: Message = serde_json::from_value(legacy).unwrap();
        let notice = message.as_notice().unwrap();
        assert_eq!(notice.kind, "subagent.report");
        assert_eq!(notice.title.as_deref(), Some("Subagent legacy #2"));
        assert_eq!(notice.body, "Old report");

        // Missing attributes fall back to the documented defaults.
        let legacy = json!({
            "role": "user",
            "subagent_report": true,
            "parts": [{
                "kind": "text",
                "text": "<subagent id=\"7\">\nBody\n</subagent>"
            }]
        });
        let message: Message = serde_json::from_value(legacy).unwrap();
        let notice = message.as_notice().unwrap();
        assert_eq!(notice.title.as_deref(), Some("Subagent Subagent #7"));
        assert_eq!(notice.body, "Body");
    }

    #[test]
    fn legacy_subagent_reports_without_a_known_heading_keep_their_text() {
        let legacy = json!({
            "role": "user",
            "subagent_report": true,
            "parts": [{"kind": "text", "text": "plain report text"}]
        });
        let message: Message = serde_json::from_value(legacy).unwrap();
        let notice = message.as_notice().unwrap();
        assert_eq!(notice.kind, "subagent.report");
        assert_eq!(notice.title, None);
        assert_eq!(notice.body, "plain report text");

        // A heading that looks like a report but has no body line is not split.
        let legacy = json!({
            "role": "user",
            "subagent_report": true,
            "parts": [{"kind": "text", "text": "Subagent Ada"}]
        });
        let message: Message = serde_json::from_value(legacy).unwrap();
        let notice = message.as_notice().unwrap();
        assert_eq!(notice.kind, "subagent.report");
        assert_eq!(notice.title, None);
        assert_eq!(notice.body, "Subagent Ada");

        // An XML wrapper without its closing line is not parsed as XML.
        let legacy = json!({
            "role": "user",
            "subagent_report": true,
            "parts": [{"kind": "text", "text": "<subagent id=\"2\">\nOld report"}]
        });
        let message: Message = serde_json::from_value(legacy).unwrap();
        let notice = message.as_notice().unwrap();
        assert_eq!(notice.title, None);
        assert_eq!(notice.body, "<subagent id=\"2\">\nOld report");
    }

    #[test]
    fn legacy_assistant_messages_deserialize_with_state() {
        let call = ToolCall::new("c1", "read", json!({"path": "a.txt"}));
        let legacy = json!({
            "role": "assistant",
            "parts": [
                {"kind": "reasoning", "text": "thinking"},
                {"kind": "signature", "data": "c2ln"},
                {"kind": "text", "text": "done"},
                {"kind": "tool_call", "id": call.id, "name": call.name, "arguments": call.arguments}
            ],
            "stop": {"kind": "tool_use"},
            "usage": {"input_tokens": 10, "output_tokens": 2},
            "echo": {"thought_signature": "c2lnbmF0dXJl"}
        });
        let message: Message = serde_json::from_value(legacy).unwrap();
        let Message::Assistant(assistant) = &message else {
            panic!()
        };
        assert_eq!(
            assistant.parts,
            vec![
                AssistantPart::reasoning("thinking"),
                AssistantPart::signature("c2ln"),
                AssistantPart::text("done"),
                AssistantPart::ToolCall(call),
            ]
        );
        assert_eq!(assistant.stop, Some(StopReason::ToolUse));
        assert_eq!(
            assistant.usage,
            Some(Usage {
                input_tokens: 10,
                output_tokens: 2,
                ..Usage::default()
            })
        );
        assert_eq!(
            assistant.echo.get("thought_signature"),
            Some(&json!("c2lnbmF0dXJl"))
        );
        assert_eq!(message.text(), "done");
        assert_eq!(message.reasoning().as_deref(), Some("thinking"));
        assert_eq!(message.tool_calls().count(), 1);
    }

    #[test]
    fn legacy_tool_parts_deserialize() {
        let first = ToolResult::ok("c1", "read", ToolOutput::text("one"));
        let second = ToolResult::ok("c2", "read", ToolOutput::text("two"));
        let part = |result: &ToolResult| {
            let mut value = serde_json::to_value(result).unwrap();
            value["kind"] = json!("tool_result");
            value
        };
        let legacy = json!({
            "role": "tool",
            "parts": [part(&first), part(&second)]
        });
        let message: Message = serde_json::from_value(legacy).unwrap();
        assert_eq!(
            message,
            Message::Tool {
                results: vec![first, second]
            }
        );
        assert!(message.is_tool_answer());
        assert_eq!(message.tool_results().count(), 2);
    }

    #[test]
    fn unknown_roles_and_malformed_messages_are_rejected() {
        assert!(serde_json::from_value::<Message>(json!({"role": "wizard"})).is_err());
        assert!(serde_json::from_value::<Message>(json!({"role": "system"})).is_err());
        assert!(serde_json::from_value::<Message>(json!({"role": "user"})).is_err());
        assert!(serde_json::from_value::<Message>(json!({"role": "assistant"})).is_err());
        assert!(serde_json::from_value::<Message>(json!({"role": "tool"})).is_err());
        assert!(
            serde_json::from_value::<Message>(json!({"role": "notice", "body": "hi"})).is_err()
        );
        assert!(serde_json::from_value::<Message>(json!({"role": "notice", "kind": "k"})).is_err());
        assert!(
            serde_json::from_value::<Message>(json!({
                "role": "assistant",
                "parts": [{"kind": "attachment", "media_type": "image/png", "data": "AQID"}]
            }))
            .is_err()
        );
    }
}
