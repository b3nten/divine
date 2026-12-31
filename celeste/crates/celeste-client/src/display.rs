//! Shared display helpers for notices and tool calls.

use celeste_core::Notice;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoticeDisplay {
    pub label: String,
    pub body: String,
    pub expanded_by_default: bool,
}

impl NoticeDisplay {
    pub fn from_notice(notice: &Notice) -> Self {
        let raw_title = notice
            .title
            .as_deref()
            .map(|title| title.strip_prefix("Subagent ").unwrap_or(title));
        let child = notice
            .meta
            .get("child")
            .and_then(serde_json::Value::as_str)
            .filter(|name| !name.is_empty())
            .or_else(|| {
                let title = raw_title?;
                if title == "awaiting answer" {
                    return None;
                }
                title
                    .split_once(" · ")
                    .or_else(|| title.split_once(" asks"))
                    .or_else(|| title.split_once(" stopped"))
                    .or_else(|| title.split_once(" failed"))
                    .map(|(name, _)| name)
                    .filter(|name| !name.is_empty())
            });
        let role = notice
            .meta
            .get("role")
            .and_then(serde_json::Value::as_str)
            .filter(|role| !role.is_empty() && *role != "worker");
        let label = match notice.kind.as_str() {
            "subagent.question" => match child {
                Some(child) => format!("{child} asks"),
                None => "Worker asks".into(),
            },
            "subagent.waiting" => match child {
                Some(child) => format!("{child} awaiting answer"),
                None => "Awaiting answer".into(),
            },
            "subagent.error" => {
                let stopped = raw_title.is_some_and(|title| title.contains("stopped"));
                match (child, stopped) {
                    (Some(child), true) => format!("{child} stopped"),
                    (Some(child), false) => format!("{child} failed"),
                    (None, true) => "Worker stopped".into(),
                    (None, false) => "Worker failed".into(),
                }
            }
            "subagent.report" => match (child, role) {
                (Some(child), Some(role)) => format!("{child} · {role}"),
                (Some(child), None) => child.to_owned(),
                (None, _) => raw_title.unwrap_or("Worker").to_owned(),
            },
            _ => raw_title.unwrap_or("Notice").to_owned(),
        };
        // Never fold a request for input or an error into routine activity.
        let expanded_by_default = matches!(
            notice.kind.as_str(),
            "subagent.question" | "subagent.error" | "subagent.waiting"
        ) || raw_title.is_some_and(|title| {
            title.contains(" asks (")
                || title == "awaiting answer"
                || title.ends_with(" failed")
                || title.ends_with("stopped at the round limit")
        });
        Self {
            label,
            body: notice.body.trim().to_owned(),
            expanded_by_default,
        }
    }
}

pub fn tool_action(name: &str) -> &str {
    match name {
        "spawn_agent" | "spawn_worker" => "delegate",
        "send_agent" | "send_worker" => "follow_up",
        "wait_agent" | "wait_worker" => "wait_for",
        "close_agent" | "close_worker" => "close",
        "list_agents" | "list_workers" => "workers",
        "inspect_agent" | "inspect_worker" => "inspect",
        other => other,
    }
}

pub fn hidden_tool(name: &str, failed: bool) -> bool {
    !failed
        && matches!(
            name,
            "list_agents"
                | "list_workers"
                | "inspect_agent"
                | "inspect_worker"
                | "wait_agent"
                | "wait_worker"
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use celeste_core::Notice;
    use serde_json::json;

    #[test]
    fn notice_display_maps_subagent_labels_and_expansion() {
        let cases = [
            (
                Notice::new("subagent.question", "Details")
                    .with_title("Subagent Ada asks (reply with send_worker to Ada)"),
                "Ada asks",
                true,
            ),
            (
                Notice::new("subagent.error", "Details")
                    .with_title("Subagent Ada · worker · task 1 · failed"),
                "Ada failed",
                true,
            ),
            (
                Notice::new("subagent.waiting", "Details")
                    .with_title("Subagent awaiting answer"),
                "Awaiting answer",
                true,
            ),
            (
                Notice::new("subagent.error", "Details")
                    .with_title("Subagent Ada stopped at the round limit"),
                "Ada stopped",
                true,
            ),
            (
                Notice::new("subagent.question", "Details"),
                "Worker asks",
                true,
            ),
        ];
        for (notice, label, expanded) in cases {
            let display = NoticeDisplay::from_notice(&notice);
            assert_eq!(display.label, label, "{notice:?}");
            assert_eq!(display.expanded_by_default, expanded, "{notice:?}");
        }
    }

    #[test]
    fn notice_display_uses_meta_and_trims_the_body() {
        let report = Notice::new("subagent.report", "  Finished \n")
            .with_title("Subagent legacy #2")
            .with_meta("child", json!("Ada"))
            .with_meta("role", json!("reviewer"));
        let display = NoticeDisplay::from_notice(&report);
        assert_eq!(display.label, "Ada · reviewer");
        assert_eq!(display.body, "Finished");
        assert!(!display.expanded_by_default);

        let worker = Notice::new("subagent.report", "Finished")
            .with_meta("child", json!("Ada"))
            .with_meta("role", json!("worker"));
        assert_eq!(NoticeDisplay::from_notice(&worker).label, "Ada");

        let title_only = Notice::new("subagent.report", "Finished")
            .with_title("Subagent Ada · reviewer · task 1 · idle");
        assert_eq!(NoticeDisplay::from_notice(&title_only).label, "Ada");

        let unnamed = Notice::new("subagent.report", "Finished");
        assert_eq!(NoticeDisplay::from_notice(&unnamed).label, "Worker");

        let empty_child = Notice::new("subagent.question", "Details")
            .with_title("Subagent Ada asks (reply with send_worker to Ada)")
            .with_meta("child", json!(""));
        assert_eq!(NoticeDisplay::from_notice(&empty_child).label, "Ada asks");
    }

    #[test]
    fn custom_notice_titles_keep_their_heading_and_heuristic_expansion() {
        let plain = NoticeDisplay::from_notice(&Notice::new("custom", " body "));
        assert_eq!(plain.label, "Notice");
        assert_eq!(plain.body, "body");
        assert!(!plain.expanded_by_default);

        let prefixed = NoticeDisplay::from_notice(
            &Notice::new("custom", "Details").with_title("Subagent Ada asks (reply)"),
        );
        assert_eq!(prefixed.label, "Ada asks (reply)");
        assert!(prefixed.expanded_by_default);

        for title in [
            "awaiting answer",
            "Ada failed",
            "Ada stopped at the round limit",
        ] {
            let notice = Notice::new("custom", "Details").with_title(title);
            assert!(
                NoticeDisplay::from_notice(&notice).expanded_by_default,
                "{title}"
            );
        }
    }

    #[test]
    fn tool_action_maps_worker_coordination_names() {
        for (name, action) in [
            ("spawn_agent", "delegate"),
            ("spawn_worker", "delegate"),
            ("send_agent", "follow_up"),
            ("send_worker", "follow_up"),
            ("wait_agent", "wait_for"),
            ("wait_worker", "wait_for"),
            ("close_agent", "close"),
            ("close_worker", "close"),
            ("list_agents", "workers"),
            ("list_workers", "workers"),
            ("inspect_agent", "inspect"),
            ("inspect_worker", "inspect"),
            ("read", "read"),
            ("bash", "bash"),
        ] {
            assert_eq!(tool_action(name), action, "{name}");
        }
    }

    #[test]
    fn hidden_tool_only_hides_successful_coordination_calls() {
        for name in [
            "list_agents",
            "list_workers",
            "inspect_agent",
            "inspect_worker",
            "wait_agent",
            "wait_worker",
        ] {
            assert!(hidden_tool(name, false), "{name}");
            assert!(!hidden_tool(name, true), "{name}");
        }
        for name in ["spawn_agent", "send_worker", "close_agent", "read", "bash"] {
            assert!(!hidden_tool(name, false), "{name}");
            assert!(!hidden_tool(name, true), "{name}");
        }
    }
}
