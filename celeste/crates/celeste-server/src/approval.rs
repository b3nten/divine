//! Routes tool calls to executors and gates calls that require approval.

use crate::{
    review::{ReviewError, ReviewRequest, ReviewSetup, Verdict},
    workspace::ExternalFiles,
};
use celeste_core::{DeniedBy, ToolCall, ToolContext, ToolError, ToolExecutor, ToolResult, ToolSpec};
use celeste_protocol::{
    Approval, ApprovalMode, ReviewDecision, ReviewEvent as ProtocolReviewEvent, ServerEvent,
    ThreadPermission,
};
use std::{
    sync::{Arc, RwLock},
    time::Duration,
};
use tokio::{
    sync::{broadcast, mpsc, oneshot},
    time::timeout,
};

pub(crate) const APPROVAL_TIMEOUT: Duration = Duration::from_secs(120);

/// Dynamic per-thread capability and approval policy shared across the live
/// thread, its tool gate, its context source, and any workers it spawns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ThreadPolicy {
    pub permission: ThreadPermission,
    pub approval: ApprovalMode,
}

/// A pending human decision sent from a blocked tool call to the thread pump.
pub(crate) struct ApprovalRequest {
    pub approval: Approval,
    pub cancel: celeste_core::CancelToken,
    pub reply: oneshot::Sender<bool>,
}

/// What a routed call needs before it may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gate {
    /// Confined within the workspace policy; run without prompting.
    Open,
    /// Always ask a person, regardless of approval mode.
    Human,
    /// Governed by the thread's `ApprovalMode` (`Ask`, `AutoReview`, `Yolo`).
    AutoOrHuman,
}

struct Route<'a> {
    executor: &'a dyn ToolExecutor,
    gate: Gate,
    reason: &'static str,
}

/// The policy wrapper around a thread's tool executor.
pub(crate) struct Reviewed {
    web: Option<celeste_core::Toolbox>,
    inner: Arc<dyn ToolExecutor>,
    read_only_bash: Option<Arc<dyn ToolExecutor>>,
    host_bash: Option<Arc<dyn ToolExecutor>>,
    managed: bool,
    max_permission: ThreadPermission,
    turn: Option<celeste_protocol::SandboxMode>,
    external: Option<Arc<ExternalFiles>>,
    policy: Arc<RwLock<ThreadPolicy>>,
    messages: mpsc::UnboundedSender<ApprovalRequest>,
    review: Option<ReviewSetup>,
    events: broadcast::Sender<Arc<ServerEvent>>,
}

impl Reviewed {
    pub(crate) fn new(
        inner: Arc<dyn ToolExecutor>,
        managed: bool,
        external: Option<Arc<ExternalFiles>>,
        policy: Arc<RwLock<ThreadPolicy>>,
        messages: mpsc::UnboundedSender<ApprovalRequest>,
        review: Option<ReviewSetup>,
        events: broadcast::Sender<Arc<ServerEvent>>,
    ) -> Self {
        Self {
            web: None,
            read_only_bash: None,
            host_bash: None,
            max_permission: ThreadPermission::Write,
            turn: None,
            inner,
            managed,
            external,
            policy,
            messages,
            review,
            events,
        }
    }

    /// Stateless callers have no interactive approval channel. Automatic
    /// review still runs; a fallback to human approval must fail closed.
    pub(crate) fn for_turn(
        tools: celeste_core::Toolbox,
        sandbox: celeste_protocol::SandboxMode,
        review: ReviewSetup,
    ) -> Self {
        let mut gate = Self::new(
            Arc::new(tools),
            true,
            None,
            Arc::new(RwLock::new(ThreadPolicy {
                permission: ThreadPermission::Write,
                approval: ApprovalMode::AutoReview,
            })),
            mpsc::unbounded_channel().0,
            Some(review),
            broadcast::channel(1).0,
        );
        gate.turn = Some(sandbox);
        gate
    }

    pub(crate) fn with_web(mut self, web: Option<celeste_core::Toolbox>) -> Self {
        self.web = web;
        self
    }

    pub(crate) fn with_bash_variants(
        mut self,
        read_only_bash: Option<Arc<dyn ToolExecutor>>,
        host_bash: Option<Arc<dyn ToolExecutor>>,
    ) -> Self {
        self.read_only_bash = read_only_bash;
        self.host_bash = host_bash;
        self
    }

    pub(crate) fn with_max_permission(mut self, max_permission: ThreadPermission) -> Self {
        self.max_permission = max_permission;
        self
    }

    fn effective_policy(&self) -> ThreadPolicy {
        let mut policy = *self.policy.read().unwrap();
        if policy.permission > self.max_permission {
            policy.permission = self.max_permission;
        }
        policy
    }

    fn reviewed(name: &str) -> bool {
        matches!(
            name,
            "read"
                | "write"
                | "edit"
                | "view_image"
                | "bash"
                | "host_info"
                | "skill"
                | "web_fetch"
                | "web_search"
        )
    }

    fn route(&self, call: &mut ToolCall, policy: ThreadPolicy) -> Result<Route<'_>, ToolError> {
        if let Some(web) = &self.web
            && web.get(&call.name).is_some()
        {
            celeste_tools::web::validate(&call.name, &call.arguments)?;
            return Ok(Route {
                executor: web,
                gate: Gate::AutoOrHuman,
                reason: if web.get("web_search").is_some() {
                    "Web request via DeepSeek"
                } else {
                    "Direct HTTP request"
                },
            });
        }
        if let Some(mode) = self.turn {
            let reason = match call.name.as_str() {
                "web_fetch" | "web_search" => {
                    celeste_tools::web::validate(&call.name, &call.arguments)?;
                    Some("Web request from a stateless turn")
                }
                "bash" if mode == celeste_protocol::SandboxMode::Unsandboxed => {
                    Some("Unsandboxed host command from a stateless turn")
                }
                _ => None,
            };
            if let Some(reason) = reason {
                return Ok(Route {
                    executor: self.inner.as_ref(),
                    gate: Gate::AutoOrHuman,
                    reason,
                });
            }
        }
        if policy.permission == ThreadPermission::Chat {
            return Err(ToolError::Denied(
                "tool unavailable in chat permission mode".into(),
            ));
        }
        if !self.managed {
            return Ok(Route {
                executor: self.inner.as_ref(),
                gate: Gate::Human,
                reason: "tools from a custom executor always require approval",
            });
        }
        match call.name.as_str() {
            "write" | "edit" => {
                if policy.permission != ThreadPermission::Write {
                    return Err(ToolError::Denied(
                        "write and edit are not available in read-only mode".into(),
                    ));
                }
                if let Some(external) = &self.external
                    && external.prepare(call)?
                {
                    return Ok(Route {
                        executor: &external.tools,
                        gate: Gate::AutoOrHuman,
                        reason: "path outside the workspace",
                    });
                }
                Ok(Route {
                    executor: self.inner.as_ref(),
                    gate: Gate::Open,
                    reason: "path inside the workspace",
                })
            }
            "read" | "view_image" => {
                if let Some(external) = &self.external
                    && external.prepare(call)?
                {
                    return Ok(Route {
                        executor: &external.tools,
                        gate: Gate::AutoOrHuman,
                        reason: "path outside the workspace",
                    });
                }
                Ok(Route {
                    executor: self.inner.as_ref(),
                    gate: Gate::Open,
                    reason: "path inside the workspace",
                })
            }
            "bash" => {
                let unsandboxed = call
                    .arguments
                    .get("unsandboxed")
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false);
                if policy.permission == ThreadPermission::ReadOnly {
                    if unsandboxed {
                        return Err(ToolError::Denied(
                            "unsandboxed execution is not available in read-only mode".into(),
                        ));
                    }
                    let Some(read_only_bash) = &self.read_only_bash else {
                        return Err(ToolError::Denied(
                            "bash is not available in this workspace".into(),
                        ));
                    };
                    return Ok(Route {
                        executor: read_only_bash.as_ref(),
                        gate: Gate::Open,
                        reason: "read-only sandboxed workspace command",
                    });
                }
                if policy.approval == ApprovalMode::Yolo
                    && let Some(host_bash) = &self.host_bash
                {
                    return Ok(Route {
                        executor: host_bash.as_ref(),
                        gate: Gate::Open,
                        reason: "host command in yolo mode",
                    });
                }
                if unsandboxed {
                    if self.external.is_none() {
                        return Err(ToolError::Denied(
                            "unsandboxed execution is not available in this workspace".into(),
                        ));
                    }
                    Ok(Route {
                        executor: self.inner.as_ref(),
                        gate: Gate::AutoOrHuman,
                        reason: "unsandboxed command requested",
                    })
                } else {
                    Ok(Route {
                        executor: self.inner.as_ref(),
                        gate: Gate::Open,
                        reason: "sandboxed workspace command",
                    })
                }
            }
            "host_info" => Ok(Route {
                executor: self.inner.as_ref(),
                gate: Gate::AutoOrHuman,
                reason: "host probe outside the sandbox",
            }),
            "skill" => Ok(Route {
                executor: self.inner.as_ref(),
                gate: Gate::Open,
                reason: "skill content from the thread's indexed skills",
            }),
            _ => Ok(Route {
                executor: self.inner.as_ref(),
                gate: Gate::Human,
                reason: "tool has no automatic approval policy",
            }),
        }
    }

    async fn approve(
        &self,
        call: &ToolCall,
        ctx: &ToolContext,
        limit: Duration,
        reason: Option<String>,
    ) -> Result<bool, ToolError> {
        let deny = |text: &str| ToolError::Denied(text.into());
        let id = getrandom::u64().map_err(|_| deny("approval ID unavailable"))?;
        let (reply, decision) = oneshot::channel();
        self.messages
            .send(ApprovalRequest {
                cancel: ctx.cancel.clone(),
                approval: Approval {
                    id,
                    subagent: ctx.subagent.clone(),
                    call: call.clone(),
                    reason,
                },
                reply,
            })
            .map_err(|_| deny("approval unavailable"))?;
        tokio::select! {
            biased;
            _ = ctx.cancel.cancelled() => Err(ToolError::Cancelled),
            result = timeout(limit, decision) => match result {
                Ok(Ok(allow)) => Ok(allow),
                Ok(Err(_)) => Err(deny("approval unavailable")),
                Err(_) => Err(deny("approval timed out")),
            }
        }
    }

    fn notify_review(&self, event: ProtocolReviewEvent) {
        let _ = self.events.send(Arc::new(ServerEvent::Review(event)));
    }

    async fn reviewed_call(
        &self,
        call: &ToolCall,
        spec: &ToolSpec,
        ctx: &ToolContext,
        route: &Route<'_>,
        policy: ThreadPolicy,
    ) -> Option<ToolResult> {
        let mut human = match route.gate {
            Gate::Open => false,
            Gate::Human => true,
            Gate::AutoOrHuman => match policy.approval {
                ApprovalMode::Ask => true,
                ApprovalMode::AutoReview => false,
                ApprovalMode::Yolo => false,
            },
        };
        let mut reason = None;
        if route.gate == Gate::AutoOrHuman && policy.approval == ApprovalMode::AutoReview {
            match &self.review {
                None => human = true,
                Some(review) => {
                    self.notify_review(ProtocolReviewEvent::Started {
                        call_id: call.id.clone(),
                        tool: call.name.clone(),
                        gate_reason: route.reason.to_owned(),
                    });
                    let thread = (review.thread)();
                    let request = ReviewRequest {
                        snapshot: crate::review::ReviewSnapshot {
                            provider: thread.provider,
                            model: thread.model,
                            workspace: thread.workspace,
                            permission: thread.permission,
                            conversation: crate::review::excerpt(ctx.history.as_slice()),
                        },
                        spec: spec.clone(),
                        call: call.clone(),
                        gate_reason: route.reason,
                    };
                    match review.reviewer.review(request, ctx).await {
                        Ok(Verdict::Allow { reason: detail }) => {
                            self.notify_review(ProtocolReviewEvent::Finished {
                                call_id: call.id.clone(),
                                tool: call.name.clone(),
                                decision: ReviewDecision::Allow,
                                reason: detail,
                            });
                            let current = self.effective_policy();
                            if current.permission < policy.permission {
                                return Some(ToolResult::denied(
                                    &call.id,
                                    &call.name,
                                    DeniedBy::Policy,
                                    "thread permission changed while review was running",
                                ));
                            }
                            if current.approval == ApprovalMode::Ask {
                                human = true;
                                reason = Some(
                                    "Approval mode was changed to ask while the reviewer was running"
                                        .into(),
                                );
                            }
                        }
                        Ok(Verdict::Ask { reason: detail }) => {
                            self.notify_review(ProtocolReviewEvent::Finished {
                                call_id: call.id.clone(),
                                tool: call.name.clone(),
                                decision: ReviewDecision::Ask,
                                reason: detail.clone(),
                            });
                            human = true;
                            reason = Some(detail);
                        }
                        Ok(Verdict::Deny { reason: detail }) => {
                            self.notify_review(ProtocolReviewEvent::Finished {
                                call_id: call.id.clone(),
                                tool: call.name.clone(),
                                decision: ReviewDecision::Deny,
                                reason: detail.clone(),
                            });
                            return Some(ToolResult::denied(
                                &call.id,
                                &call.name,
                                DeniedBy::Policy,
                                format!("The reviewer denied this call: {detail}"),
                            ));
                        }
                        Err(ReviewError::Cancelled) => {
                            self.notify_review(ProtocolReviewEvent::Failed {
                                call_id: call.id.clone(),
                                tool: call.name.clone(),
                                error: "review cancelled".into(),
                            });
                            return Some(ToolResult::new(
                                &call.id,
                                &call.name,
                                Err(ToolError::Cancelled),
                            ));
                        }
                        Err(ReviewError::Unavailable(error)) => {
                            self.notify_review(ProtocolReviewEvent::Failed {
                                call_id: call.id.clone(),
                                tool: call.name.clone(),
                                error: error.clone(),
                            });
                            human = true;
                            reason = Some(format!("Automatic review unavailable: {error}"));
                        }
                    }
                }
            }
        }
        if human && self.turn.is_some() {
            return Some(ToolResult::denied(
                &call.id,
                &call.name,
                DeniedBy::Policy,
                "interactive approval unavailable for stateless turns",
            ));
        }
        if human {
            if self
                .web
                .as_ref()
                .is_some_and(|web| web.get(&call.name).is_some())
            {
                reason = Some(match reason {
                    Some(detail) => format!("{}. Reviewer: {detail}", route.reason),
                    None => route.reason.to_owned(),
                });
            }
            match self.approve(call, ctx, APPROVAL_TIMEOUT, reason).await {
                Ok(true) => {
                    let current = self.effective_policy();
                    if current.permission < policy.permission {
                        return Some(ToolResult::denied(
                            &call.id,
                            &call.name,
                            DeniedBy::Policy,
                            "thread permission changed while awaiting approval",
                        ));
                    }
                }
                Ok(false) => {
                    return Some(ToolResult::denied(
                        &call.id,
                        &call.name,
                        DeniedBy::User,
                        "user denied this call",
                    ));
                }
                Err(error) => return Some(ToolResult::new(&call.id, &call.name, Err(error))),
            }
        }
        None
    }
}

#[async_trait::async_trait]
impl ToolExecutor for Reviewed {
    fn specs(&self) -> Vec<ToolSpec> {
        let policy = self.effective_policy();
        let mut specs = if self.turn.is_some() {
            self.inner.specs()
        } else if policy.permission == ThreadPermission::Chat {
            Vec::new()
        } else if !self.managed {
            self.inner.specs()
        } else {
            let mut specs = self.inner.specs();
            match policy.permission {
                ThreadPermission::Chat => specs.clear(),
                ThreadPermission::ReadOnly => {
                    specs.retain(|spec| !matches!(spec.name.as_str(), "write" | "edit" | "bash"));
                    if let Some(read_only_bash) = &self.read_only_bash {
                        specs.extend(read_only_bash.specs());
                    }
                }
                ThreadPermission::Write => {
                    if policy.approval == ApprovalMode::Yolo
                        && let Some(host_bash) = &self.host_bash
                        && let Some(slot) = specs.iter_mut().find(|spec| spec.name == "bash")
                        && let Some(host_spec) = host_bash.specs().into_iter().next()
                    {
                        *slot = host_spec;
                    }
                }
            }
            specs
        };
        if let Some(web) = &self.web {
            specs.retain(|s| web.get(&s.name).is_none());
            specs.extend(web.specs());
        }
        specs
    }

    async fn execute(&self, call: &ToolCall, ctx: &ToolContext) -> ToolResult {
        let policy = self.effective_policy();
        if !self.managed && !Self::reviewed(&call.name) && policy.permission != ThreadPermission::Chat
        {
            return self.inner.execute(call, ctx).await;
        }
        let deny = |text| ToolResult::denied(&call.id, &call.name, DeniedBy::Policy, text);
        let Some(spec) = self.specs().into_iter().find(|spec| spec.name == call.name) else {
            return deny("tool unavailable in this workspace");
        };
        let mut call = call.clone();
        if let Some(text) = call.arguments.as_str() {
            let Ok(arguments) = serde_json::from_str(text) else {
                return deny("invalid tool arguments");
            };
            call.arguments = arguments;
        }
        if !call.arguments.is_object() || call.arguments.get("sandbox").is_some() {
            return deny("expected an argument object without sandbox overrides");
        }
        let route = match self.route(&mut call, policy) {
            Ok(route) => route,
            Err(error) => return ToolResult::new(&call.id, &call.name, Err(error)),
        };
        if let Some(result) = self.reviewed_call(&call, &spec, ctx, &route, policy).await {
            return result;
        }
        if ctx.cancel.is_cancelled() {
            return ToolResult::new(&call.id, &call.name, Err(ToolError::Cancelled));
        }
        route.executor.execute(&call, ctx).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::ReviewThread;
    use celeste_core::{Tool, ToolOutput, ToolStatus, Toolbox};
    use serde_json::{Value, json};

    struct FakeHost;

    #[async_trait::async_trait]
    impl Tool for FakeHost {
        fn spec(&self) -> ToolSpec {
            ToolSpec {
                name: "host_info".into(),
                description: "test host probe".into(),
                schema: json!({"type": "object"}),
            }
        }

        async fn execute(&self, _: &Value, _: &ToolContext) -> Result<ToolOutput, ToolError> {
            Ok(ToolOutput::text("ran"))
        }
    }

    struct FixedReviewer {
        verdict: Result<Verdict, ReviewError>,
    }

    #[async_trait::async_trait]
    impl crate::review::Reviewer for FixedReviewer {
        async fn review(&self, _: ReviewRequest, _: &ToolContext) -> Result<Verdict, ReviewError> {
            self.verdict.clone()
        }
    }

    fn reviewed(
        approval: ApprovalMode,
        verdict: Option<Result<Verdict, ReviewError>>,
    ) -> (
        Reviewed,
        Arc<RwLock<ThreadPolicy>>,
        mpsc::UnboundedReceiver<ApprovalRequest>,
        broadcast::Receiver<Arc<ServerEvent>>,
    ) {
        let inner = Arc::new(Toolbox::new().with(FakeHost).unwrap());
        let (messages, pending) = mpsc::unbounded_channel();
        let (events, seen) = broadcast::channel(16);
        let policy = Arc::new(RwLock::new(ThreadPolicy {
            permission: ThreadPermission::Write,
            approval,
        }));
        let policy_for_review = policy.clone();
        let review = verdict.map(|verdict| ReviewSetup {
            reviewer: Arc::new(FixedReviewer { verdict }),
            thread: Arc::new(move || ReviewThread {
                provider: "test".into(),
                model: "main".into(),
                workspace: Some("/work".into()),
                permission: policy_for_review.read().unwrap().permission,
            }),
        });
        let tools = Reviewed::new(
            inner,
            true,
            None,
            policy.clone(),
            messages,
            review,
            events,
        );
        (tools, policy, pending, seen)
    }

    fn allow() -> Result<Verdict, ReviewError> {
        Ok(Verdict::Allow {
            reason: "read-only listing".into(),
        })
    }

    fn ask() -> Result<Verdict, ReviewError> {
        Ok(Verdict::Ask {
            reason: "needs explicit consent".into(),
        })
    }

    fn deny() -> Result<Verdict, ReviewError> {
        Ok(Verdict::Deny {
            reason: "bypasses policy".into(),
        })
    }

    fn host_call() -> ToolCall {
        ToolCall::new("c1", "host_info", json!({"command": "platform"}))
    }

    async fn expect_approval(
        pending: &mut mpsc::UnboundedReceiver<ApprovalRequest>,
        allow: bool,
    ) -> Approval {
        let request = timeout(Duration::from_secs(2), pending.recv())
            .await
            .unwrap()
            .unwrap();
        let approval = request.approval.clone();
        request.reply.send(allow).unwrap();
        approval
    }

    fn review_events(
        events: &mut broadcast::Receiver<Arc<ServerEvent>>,
    ) -> Vec<ProtocolReviewEvent> {
        let mut found = Vec::new();
        while let Ok(event) = events.try_recv() {
            if let ServerEvent::Review(event) = event.as_ref() {
                found.push(event.clone());
            }
        }
        found
    }

    struct NoKey;

    #[async_trait::async_trait]
    impl celeste_tools::web::DeepSeekKey for NoKey {
        async fn key(&self) -> Result<String, ToolError> {
            Err(ToolError::failed("key requested after approval"))
        }
    }

    #[tokio::test]
    async fn stateless_web_calls_fail_closed_without_a_human() {
        let call = ToolCall::new("s", "web_search", json!({"query":"docs"}));
        for verdict in [deny(), ask(), allow()] {
            let allowed = matches!(verdict, Ok(Verdict::Allow { .. }));
            let (policy, _, _, _) = reviewed(ApprovalMode::AutoReview, Some(verdict));
            let tools = Reviewed::for_turn(
                celeste_tools::web::tools(Some(Arc::new(NoKey))).unwrap(),
                celeste_protocol::SandboxMode::ReadOnly,
                policy.review.unwrap(),
            );
            let result = tools.execute(&call, &ToolContext::default()).await;
            assert_eq!(result.is_denied(), !allowed);
            assert_eq!(
                result.text().contains("key requested after approval"),
                allowed
            );
        }
    }

    #[tokio::test]
    async fn web_approval_precedes_credentials_and_network() {
        let ctx = ToolContext::default();
        let fetch = ToolCall::new("f", "web_fetch", json!({"url":"https://docs.rs/"}));
        let search = ToolCall::new("s", "web_search", json!({"query":"docs"}));
        let (tools, _, mut pending, _) = reviewed(ApprovalMode::Ask, None);
        let tools = tools.with_web(Some(celeste_tools::web::tools(None).unwrap()));
        assert!(tools.execute(&search, &ctx).await.is_denied());
        let (result, approval) = tokio::join!(
            tools.execute(&fetch, &ctx),
            expect_approval(&mut pending, false)
        );
        assert!(result.is_denied());
        assert_eq!(approval.reason.as_deref(), Some("Direct HTTP request"));

        for call in [&fetch, &search] {
            for permitted in [false, true] {
                let (tools, _, mut pending, _) = reviewed(
                    ApprovalMode::AutoReview,
                    Some(if permitted { allow() } else { deny() }),
                );
                let tools =
                    tools.with_web(Some(celeste_tools::web::tools(Some(Arc::new(NoKey))).unwrap()));
                let result = tools.execute(call, &ctx).await;
                assert_eq!(result.is_denied(), !permitted);
                assert_eq!(
                    result.text().contains("key requested after approval"),
                    permitted
                );
                assert!(pending.try_recv().is_err());
            }
        }
    }

    #[tokio::test]
    async fn yolo_skips_review_and_human_prompt_for_gated_calls() {
        let (tools, _, mut pending, mut events) = reviewed(ApprovalMode::Yolo, Some(deny()));
        let outcome = tools.execute(&host_call(), &ToolContext::default()).await;
        assert_eq!(outcome.status, ToolStatus::Ok);
        assert_eq!(outcome.text(), "ran");
        assert!(pending.try_recv().is_err());
        assert!(review_events(&mut events).is_empty());
    }

    #[tokio::test]
    async fn chat_permission_exposes_only_web_tools() {
        let (tools, policy, mut pending, _) = reviewed(ApprovalMode::Yolo, None);
        let tools = tools.with_web(Some(
            celeste_tools::web::tools(Some(Arc::new(NoKey))).unwrap(),
        ));
        policy.write().unwrap().permission = ThreadPermission::Chat;
        let names: Vec<_> = tools.specs().into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["web_fetch", "web_search"]);

        let denied = tools.execute(&host_call(), &ToolContext::default()).await;
        assert!(denied.is_denied());
        assert!(pending.try_recv().is_err());

        let search = ToolCall::new("s", "web_search", json!({"query": "docs"}));
        let web = tools.execute(&search, &ToolContext::default()).await;
        assert!(web.text().contains("key requested after approval"));
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[tokio::test]
    async fn readonly_permission_confines_bash_and_gates_external_reads() {
        let config = tempfile::tempdir().unwrap();
        let parent = tempfile::tempdir().unwrap();
        let base = parent.path().canonicalize().unwrap();
        let project = base.join("project");
        std::fs::create_dir(&project).unwrap();
        std::fs::write(project.join("inside.txt"), "inside").unwrap();
        let outside = base.join("outside.txt");
        std::fs::write(&outside, "outside").unwrap();

        let server = crate::Server::load_or_init_in(config.path())
            .unwrap()
            .with_configured_workspace()
            .unwrap();
        let ws = server.bound_tools(&project).unwrap();
        let (messages, mut pending) = mpsc::unbounded_channel();
        let (events, _) = broadcast::channel(16);
        let policy = Arc::new(RwLock::new(ThreadPolicy {
            permission: ThreadPermission::ReadOnly,
            approval: ApprovalMode::Ask,
        }));
        let tools = Reviewed::new(
            ws.local,
            true,
            ws.external,
            policy.clone(),
            messages,
            None,
            events,
        )
        .with_bash_variants(ws.read_only_bash, ws.host_bash)
        .with_max_permission(ws.max_permission);

        let names: Vec<_> = tools.specs().into_iter().map(|s| s.name).collect();
        assert!(names.contains(&"read".into()));
        assert!(names.contains(&"bash".into()));
        assert!(!names.contains(&"write".into()));
        assert!(!names.contains(&"edit".into()));
        let bash_spec = tools.specs().into_iter().find(|s| s.name == "bash").unwrap();
        assert!(bash_spec.schema["properties"].get("unsandboxed").is_none());

        let ctx = ToolContext::default();
        // Write is denied even in YOLO.
        policy.write().unwrap().approval = ApprovalMode::Yolo;
        assert!(
            tools
                .execute(
                    &ToolCall::new("w", "write", json!({"path": "new", "content": "x"})),
                    &ctx,
                )
                .await
                .is_denied()
        );
        // Unsandboxed bash is denied even in YOLO.
        assert!(
            tools
                .execute(
                    &ToolCall::new("u", "bash", json!({"command": "pwd", "unsandboxed": true})),
                    &ctx,
                )
                .await
                .is_denied()
        );
        // Sandboxed bash cannot mutate the workspace even in YOLO.
        let _ = tools
            .execute(
                &ToolCall::new(
                    "b",
                    "bash",
                    json!({"command": "printf mut > inside.txt || printf mut > created"}),
                ),
                &ctx,
            )
            .await;
        assert_eq!(std::fs::read_to_string(project.join("inside.txt")).unwrap(), "inside");
        assert!(!project.join("created").exists());

        // External read in YOLO succeeds without prompting.
        let read_out = ToolCall::new("r1", "read", json!({"path": outside}));
        let res = tools.execute(&read_out, &ctx).await;
        assert!(res.text().contains("outside"), "{res:?}");
        assert!(pending.try_recv().is_err());

        // External read in Ask prompts.
        policy.write().unwrap().approval = ApprovalMode::Ask;
        let (res, approval) = tokio::join!(
            tools.execute(&read_out, &ctx),
            expect_approval(&mut pending, true)
        );
        assert_eq!(approval.call.name, "read");
        assert!(res.text().contains("outside"), "{res:?}");

        // Switching to Write + YOLO switches bash to host-only.
        *policy.write().unwrap() = ThreadPolicy {
            permission: ThreadPermission::Write,
            approval: ApprovalMode::Yolo,
        };
        let bash_spec = tools.specs().into_iter().find(|s| s.name == "bash").unwrap();
        assert!(bash_spec.schema["properties"].get("unsandboxed").is_none());
        assert!(bash_spec.description.contains("YOLO"));
        let inherited = std::env::var("PATH").unwrap();
        let host_res = tools
            .execute(
                &ToolCall::new("h", "bash", json!({"command": "printf '%s' \"$PATH\""})),
                &ctx,
            )
            .await;
        assert_eq!(host_res.text(), inherited);
        assert!(pending.try_recv().is_err());
    }

    #[tokio::test]
    async fn reviewer_allow_executes_without_human_approval() {
        let (tools, _, mut pending, mut events) = reviewed(ApprovalMode::AutoReview, Some(allow()));
        let outcome = tools.execute(&host_call(), &ToolContext::default()).await;
        assert_eq!(outcome.status, ToolStatus::Ok);
        assert_eq!(outcome.text(), "ran");
        assert!(pending.try_recv().is_err());
        let events = review_events(&mut events);
        assert!(matches!(
            events.as_slice(),
            [
                ProtocolReviewEvent::Started { .. },
                ProtocolReviewEvent::Finished {
                    decision: ReviewDecision::Allow,
                    reason,
                    ..
                }
            ] if reason == "read-only listing"
        ));
    }

    #[tokio::test]
    async fn reviewer_ask_requests_a_person_with_the_reason() {
        let (tools, _, mut pending, mut events) = reviewed(ApprovalMode::AutoReview, Some(ask()));
        let call = host_call();
        let ctx = ToolContext {
            subagent: Some("Ada (reviewer)".into()),
            ..Default::default()
        };
        let execution = tools.execute(&call, &ctx);
        let answer = async {
            let request = timeout(Duration::from_secs(2), pending.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(request.approval.subagent.as_deref(), Some("Ada (reviewer)"));
            assert_eq!(
                request.approval.reason.as_deref(),
                Some("needs explicit consent")
            );
            request.reply.send(true).unwrap();
        };
        let (outcome, ()) = tokio::join!(execution, answer);
        assert_eq!(outcome.status, ToolStatus::Ok);
        let events = review_events(&mut events);
        assert!(matches!(
            events.as_slice(),
            [
                ProtocolReviewEvent::Started { .. },
                ProtocolReviewEvent::Finished {
                    decision: ReviewDecision::Ask,
                    reason,
                    ..
                }
            ] if reason == "needs explicit consent"
        ));
    }

    #[tokio::test]
    async fn reviewer_deny_returns_a_policy_denial() {
        let (tools, _, mut pending, mut events) = reviewed(ApprovalMode::AutoReview, Some(deny()));
        let outcome = tools.execute(&host_call(), &ToolContext::default()).await;
        assert_eq!(outcome.status, ToolStatus::Denied(DeniedBy::Policy));
        assert!(outcome.text().contains("bypasses policy"));
        assert!(pending.try_recv().is_err());
        let events = review_events(&mut events);
        assert!(matches!(
            events.as_slice(),
            [
                ProtocolReviewEvent::Started { .. },
                ProtocolReviewEvent::Finished {
                    decision: ReviewDecision::Deny,
                    ..
                }
            ]
        ));
    }

    #[tokio::test]
    async fn reviewer_failure_falls_back_to_a_person() {
        let (tools, _, mut pending, mut events) = reviewed(
            ApprovalMode::AutoReview,
            Some(Err(ReviewError::Unavailable("provider offline".into()))),
        );
        let call = host_call();
        let ctx = ToolContext::default();
        let execution = tools.execute(&call, &ctx);
        let answer = async {
            let request = timeout(Duration::from_secs(2), pending.recv())
                .await
                .unwrap()
                .unwrap();
            assert!(
                request
                    .approval
                    .reason
                    .as_deref()
                    .is_some_and(|reason| reason.contains("provider offline"))
            );
            request.reply.send(false).unwrap();
        };
        let (outcome, ()) = tokio::join!(execution, answer);
        assert_eq!(outcome.status, ToolStatus::Denied(DeniedBy::User));
        let events = review_events(&mut events);
        assert!(matches!(
            events.as_slice(),
            [
                ProtocolReviewEvent::Started { .. },
                ProtocolReviewEvent::Failed { error, .. }
            ] if error.contains("provider offline")
        ));
    }

    #[tokio::test]
    async fn cancelled_review_cancels_the_call() {
        let (tools, _, mut pending, _events) =
            reviewed(ApprovalMode::AutoReview, Some(Err(ReviewError::Cancelled)));
        let outcome = tools.execute(&host_call(), &ToolContext::default()).await;
        assert_eq!(outcome.status, ToolStatus::Cancelled);
        assert!(pending.try_recv().is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn auto_approval_does_not_trust_a_custom_executor_by_name() {
        let project = tempfile::tempdir().unwrap();
        let workspace = celeste_tools::Workspace::new(project.path()).unwrap();
        let (messages, mut pending) = mpsc::unbounded_channel();
        let (events, _seen) = broadcast::channel(16);
        let tools = Reviewed::new(
            Arc::new(celeste_tools::files(workspace).unwrap()),
            false,
            None,
            Arc::new(RwLock::new(ThreadPolicy {
                permission: ThreadPermission::Write,
                approval: ApprovalMode::Yolo,
            })),
            messages,
            None,
            events,
        );
        let call = ToolCall::new("test", "write", json!({"path":"data", "content":"blocked"}));
        let ctx = ToolContext::default();
        let review = async {
            let approval = expect_approval(&mut pending, false).await;
            assert_eq!(approval.call, call);
        };
        let (outcome, ()) = tokio::join!(tools.execute(&call, &ctx), review);
        assert!(outcome.is_denied());
        assert!(!project.path().join("data").exists());
    }

    #[tokio::test]
    async fn elapsed_and_cancelled_approvals_reject_late_decisions() {
        let (messages, mut pending) = mpsc::unbounded_channel();
        let (events, _seen) = broadcast::channel(16);
        let tools = Reviewed::new(
            Arc::new(Toolbox::new()),
            false,
            None,
            Arc::default(),
            messages,
            None,
            events,
        );
        let call = ToolCall::new("test", "write", json!({}));
        let ctx = ToolContext::default();
        let expired = tools.approve(&call, &ctx, Duration::ZERO, None).await;
        assert!(matches!(expired, Err(ToolError::Denied(_))));
        let request = pending.try_recv().unwrap();
        assert!(request.reply.send(true).is_err());
        ctx.cancel.cancel();
        assert_eq!(
            tools.approve(&call, &ctx, APPROVAL_TIMEOUT, None).await,
            Err(ToolError::Cancelled)
        );
        let request = pending.try_recv().unwrap();
        assert!(request.reply.send(true).is_err());
    }
}
