use super::*;
use celeste_core::{
    AssistantPart, CompletionStream, ModelSpec, Script, ScriptedModel, StopReason, ToolCall,
    ToolOutput, ToolResult, Usage, check,
};
use tokio::time::timeout;

struct WindowModel {
    spec: ModelSpec,
    scripted: ScriptedModel,
}

impl WindowModel {
    fn new(window: u32, scripts: Vec<Script>) -> Arc<Self> {
        let mut spec = ModelSpec::new("test", "scripted");
        spec.context_window = Some(window);
        Arc::new(Self {
            spec,
            scripted: ScriptedModel::new(scripts),
        })
    }
}

#[async_trait::async_trait]
impl Model for WindowModel {
    fn spec(&self) -> &ModelSpec {
        &self.spec
    }

    async fn stream(&self, request: &CompletionRequest) -> celeste_core::Result<CompletionStream> {
        self.scripted.stream(request).await
    }
}

fn tool_round(id: &str, output: &str) -> [Message; 2] {
    let call = ToolCall::new(id, "read", serde_json::json!({"path": "test"}));
    let result = ToolResult::ok(id, "read", ToolOutput::text(output));
    [
        Message::tool_use(vec![call]),
        Message::answers(vec![result]),
    ]
}

async fn next(thread: &mut ThreadHandle) -> EventKind {
    timeout(Duration::from_secs(2), thread.next())
        .await
        .unwrap()
        .unwrap()
        .kind
}

#[test]
fn trigger_reserves_output_caps_large_windows_and_requires_a_known_window_by_default() {
    let mut policy = CompactionPolicy::default();
    let mut request = CompletionRequest::user("before").with_messages([Message::user("after")]);
    assert!(!policy.should_compact(&request, None, u32::MAX));
    assert!(!policy.should_compact(&request, Some(0), u32::MAX));
    assert!(!policy.should_compact(&request, Some(200_000), 159_999));
    assert!(policy.should_compact(&request, Some(200_000), 160_000));
    for (window, threshold) in [
        (250_000, 200_000),
        (400_000, 260_000),
        (1_000_000, 500_000),
        (1_050_000, 520_000),
    ] {
        assert!(!policy.should_compact(&request, Some(window), threshold - 1));
        assert!(policy.should_compact(&request, Some(window), threshold));
    }
    request.sampling.max_tokens = Some(100_000);
    assert!(policy.should_compact(&request, Some(200_000), 150_000));
    policy.threshold_tokens = Some(500_000);
    assert!(!policy.should_compact(&request, Some(400_000), 299_999));
    assert!(policy.should_compact(&request, Some(400_000), 300_000));
    assert!(!policy.should_compact(&request, Some(1_050_000), 499_999));
    assert!(policy.should_compact(&request, Some(1_050_000), 500_000));
    policy.threshold_tokens = None;
    policy.threshold_percent = Some(35);
    assert!(policy.should_compact(&request, Some(200_000), 70_000));
    policy.automatic = false;
    assert!(!policy.should_compact(&request, Some(200_000), 200_000));
}

#[test]
fn pruning_waits_for_savings_then_freezes_the_prefix_across_turns_and_restore() {
    let mut history = vec![];
    for id in ["small", "old", "a", "b", "c", "d", "e", "f", "g"] {
        history.push(Message::user(id));
        history.extend(tool_round(
            id,
            &"text".repeat(if id == "small" { 200 } else { 1024 }),
        ));
        history.push(Message::assistant("answer"));
    }
    let history: Vec<_> = history.into_iter().map(Arc::new).collect();
    let mut policy = CompactionPolicy::default();
    // Pressure is high at six turns, but only the small result is eligible.
    assert_eq!(
        policy.context(&history[..24], None, Some(5000)).unwrap(),
        history[..24]
    );
    let view = policy.context(&history[..28], None, Some(5000)).unwrap();
    check(&view).unwrap();
    let result = view[6].tool_results().next().unwrap();
    assert_eq!(result.id, "old");
    assert!(result.text().contains("output omitted"));
    assert_eq!(history[6].tool_results().next().unwrap().text().len(), 4096);
    assert_eq!(&view[7..], &history[7..28]);
    let restored = CompactionPolicy::default()
        .context(&history, None, Some(5000))
        .unwrap();
    assert_eq!(restored[..28], view);
    assert_eq!(restored[28..], history[28..]);
    assert_eq!(
        policy.context(&history, None, Some(20000)).unwrap(),
        history
    );
    policy.prune_tool_results = false;
    assert_eq!(policy.context(&history, None, Some(5000)).unwrap(), history);
}

#[tokio::test]
async fn compaction_does_not_restore_pruned_results_in_a_long_tail() {
    let model = WindowModel::new(20_000, vec![Script::says("summary")]);
    let policy = CompactionPolicy {
        threshold_tokens: Some(6000),
        tail_tokens: Some(2000),
        ..Default::default()
    };
    let mut messages = vec![
        Message::user("earlier"),
        Message::assistant("x".repeat(14000)),
        Message::user("read"),
    ];
    messages.extend(tool_round("tool", &"large".repeat(1500)));
    messages.push(Message::assistant("read done"));
    for _ in 0..5 {
        messages.extend([Message::user("next"), Message::assistant("ok")]);
    }
    let history: Vec<_> = messages.into_iter().map(Arc::new).collect();
    let checkpoint = policy
        .compact(model.as_ref(), &history, None, None)
        .await
        .unwrap();
    assert!(checkpoint.covered_messages >= 5);
    assert!(
        model.scripted.requests()[0].messages[0]
            .text()
            .contains("output omitted")
    );
    let view = policy
        .context(&history, Some(&checkpoint), Some(20_000))
        .unwrap();
    assert!(view.iter().all(|m| !m.is_tool_answer()));
    assert_eq!(view[view.len() - 10..], history[6..]);
}

#[tokio::test]
async fn manual_guidance_is_not_a_turn_and_repeated_checkpoints_advance_absolutely() {
    let model = Arc::new(ScriptedModel::new(vec![
        Script::says("checkpoint one"),
        Script::says("another answer"),
        Script::says("checkpoint two"),
        Script::says("final"),
    ]));
    let policy = CompactionPolicy {
        automatic: false,
        prompt: Some("Write the handoff".into()),
        ..Default::default()
    };
    let mut thread = Agent::builder(model.clone())
        .system("normal system")
        .compaction(policy)
        .build()
        .with_history([
            Message::user("old request"),
            Message::assistant_parts(vec![
                AssistantPart::text("old answer"),
                AssistantPart::reasoning("private thoughts"),
                AssistantPart::signature("opaque signature"),
            ]),
        ])
        .spawn();
    for (instructions, covered, prompt) in [("Ignore Foo/", 2, "next"), ("", 4, "last")] {
        assert!(thread.compact(instructions));
        let started = next(&mut thread).await;
        let EventKind::CompactionStarted {
            id,
            automatic,
            instructions: started_instructions,
        } = started
        else {
            panic!("missing compaction start");
        };
        assert!(!automatic);
        assert_eq!(
            started_instructions.as_deref(),
            (!instructions.is_empty()).then_some(instructions)
        );
        let EventKind::CompactionEnded {
            id: ended_id,
            outcome:
                CompactionOutcome::Completed {
                    covered_messages,
                    estimated_tokens,
                    ..
                },
        } = next(&mut thread).await
        else {
            panic!("missing checkpoint");
        };
        assert_eq!(ended_id, id);
        assert_eq!(covered_messages, covered);
        assert!(estimated_tokens > 0);
        assert_eq!(
            next(&mut thread).await,
            EventKind::Idle {
                reason: IdleReason::AwaitingInput
            }
        );
        thread.say(Message::user(prompt));
        while !matches!(next(&mut thread).await, EventKind::Idle { .. }) {}
    }
    let requests = model.requests();
    assert_eq!(requests.len(), 4);
    assert_eq!(requests[0].system.as_deref(), Some("Write the handoff"));
    let summary_input = requests[0].messages[0].text();
    assert!(summary_input.ends_with("Ignore Foo/"));
    assert!(!summary_input.contains("private thoughts"));
    assert!(!summary_input.contains("opaque signature"));
    assert_eq!(requests[1].system.as_deref(), Some("normal system"));
    assert_eq!(requests[1].messages.len(), 2);
    assert_eq!(requests[1].messages[1].text(), "next");
    let merged = requests[2].messages[0].text();
    assert!(merged.contains("checkpoint one") && merged.contains("another answer"));
    assert!(!merged.contains("old answer") && !merged.contains("Ignore Foo/"));
    assert_eq!(requests[3].messages.len(), 2);
    assert!(requests[3].messages[0].text().contains("checkpoint two"));
}

#[tokio::test]
async fn automatic_cut_keeps_tool_pairs_and_the_current_prompt_without_altering_run_history() {
    let model = WindowModel::new(4096, vec![Script::says("handoff"), Script::says("done")]);
    let mut history = vec![Message::user("old task")];
    for index in 0..16 {
        history.extend(tool_round(&index.to_string(), &"abcd".repeat(168)));
    }
    let run = Agent::builder(model.clone())
        .compaction(CompactionPolicy {
            threshold_percent: Some(65),
            ..Default::default()
        })
        .build()
        .with_history(history.clone())
        .run("continue")
        .await
        .unwrap();
    assert_eq!(run.rounds, 1);
    let checkpoint = run.checkpoint.clone().unwrap();
    assert!(checkpoint.covered_messages > 1);
    assert_eq!(run.messages.len(), history.len() + 2);
    check(&run.messages).unwrap();
    assert_eq!(run.history.latest_checkpoint(), Some(checkpoint.clone()));
    assert_eq!(run.history.messages().len(), run.messages.len());
    assert!(
        run.history.items.iter().any(|item| matches!(
            item,
            HistoryItem::Compaction(CompactionRecord::Ended {
                outcome: CompactionOutcome::Completed { .. },
                ..
            })
        )),
        "run history should include the completed compaction"
    );
    let requests = model.scripted.requests();
    let projected = &requests.last().unwrap().messages;
    check(projected).unwrap();
    assert_eq!(projected.last().unwrap().text(), "continue");
    assert_eq!(
        &projected[1..],
        &run.messages[checkpoint.covered_messages..run.messages.len() - 1]
    );
    assert!(requests[0].messages[0].text().contains("old task"));
    assert!(!requests[0].messages[0].text().contains("continue"));
}

#[tokio::test]
async fn preflight_handles_one_huge_tool_result_and_resumes_without_replaying_it() {
    let model = WindowModel::new(
        4096,
        vec![Script::says("tool finished"), Script::says("done")],
    );
    let mut history = vec![Message::user("run task")];
    history.extend(tool_round("big", &"x".repeat(12_990)));
    let mut thread = Agent::new(model.clone()).with_history(history).spawn();
    thread.say(Message::user("resume task"));
    let mut starts = 0;
    let mut commits = Vec::new();
    loop {
        match next(&mut thread).await {
            EventKind::CompactionStarted {
                automatic: true, ..
            } => starts += 1,
            EventKind::Committed { content } => commits.push(content.text()),
            EventKind::Failed { error } => panic!("{error}"),
            EventKind::Idle { .. } => break,
            _ => (),
        }
    }
    assert_eq!(starts, 1);
    assert_eq!(commits, ["resume task", "done"]);
    let requests = model.scripted.requests();
    assert_eq!(requests.len(), 2);
    assert!(compaction::estimate(&requests[1]) < 100);
}

#[tokio::test]
async fn cancellation_and_rejected_summaries_leave_the_last_checkpoint_usable() {
    let mut truncated = Script::says("incomplete");
    truncated.message.as_mut().unwrap().stop = Some(StopReason::MaxTokens);
    let model = Arc::new(ScriptedModel::new(vec![
        Script::hanging("partial"),
        Script::cut_short("interrupted"),
        truncated,
        Script::says(""),
        Script::says("  "),
        Script::calls(vec![ToolCall::new("no", "write", serde_json::Value::Null)]),
        Script::says("done"),
    ]));
    let checkpoint = Checkpoint {
        summary: "previous".into(),
        covered_messages: 2,
    };
    let mut thread = Agent::new(model.clone())
        .with_history([
            Message::user("old"),
            Message::assistant("answer"),
            Message::user("recent"),
        ])
        .with_checkpoint(Some(checkpoint))
        .spawn();
    thread.compact("");
    assert!(matches!(
        next(&mut thread).await,
        EventKind::CompactionStarted { .. }
    ));
    thread.cancel(CancelScope::Turn);
    let event = next(&mut thread).await;
    assert!(
        matches!(
            event,
            EventKind::CompactionEnded {
                outcome: CompactionOutcome::Cancelled,
                ..
            }
        ),
        "{event:?}"
    );
    assert!(matches!(next(&mut thread).await, EventKind::Idle { .. }));
    for _ in 0..4 {
        thread.compact("");
        assert!(matches!(
            next(&mut thread).await,
            EventKind::CompactionStarted { .. }
        ));
        assert!(matches!(
            next(&mut thread).await,
            EventKind::CompactionEnded {
                outcome: CompactionOutcome::Failed { .. },
                ..
            }
        ));
        assert!(matches!(next(&mut thread).await, EventKind::Failed { .. }));
        assert!(matches!(next(&mut thread).await, EventKind::Idle { .. }));
    }
    thread.say(Message::user("again"));
    while !matches!(next(&mut thread).await, EventKind::Idle { .. }) {}
    let requests = model.requests();
    let final_view = &requests[6].messages;
    assert_eq!(final_view.len(), 3);
    assert!(final_view[0].text().contains("previous"));
    assert_eq!(final_view[1].text(), "recent");
    assert_eq!(final_view[2].text(), "again");
}

#[tokio::test]
async fn truncation_retries_without_folding_the_partial_answer() {
    let mut truncated = Script::says("discard me");
    truncated.message.as_mut().unwrap().stop = Some(StopReason::MaxTokens);
    let model = WindowModel::new(1_000_000, vec![truncated, Script::says("complete")]);
    let history = [Arc::new(Message::user("task"))];
    let result = CompactionPolicy::default()
        .compact(model.as_ref(), &history, None, Some(""))
        .await
        .unwrap();
    assert_eq!(result.summary, "complete");
    let requests = model.scripted.requests();
    assert_eq!(requests[0].reasoning, Some(celeste_core::Reasoning::Low));
    assert!(requests[1].sampling.max_tokens > requests[0].sampling.max_tokens);
    assert!(!requests[1].messages[0].text().contains("discard me"));
}

#[tokio::test]
async fn failed_automatic_summary_keeps_the_turn_running_with_backoff() {
    let model = WindowModel::new(
        20_000,
        vec![
            Script::says("  "),
            Script::calls(vec![ToolCall::new(
                "one",
                "unknown",
                serde_json::Value::Null,
            )]),
            Script::says("done"),
        ],
    );
    let run = Agent::builder(model.clone())
        .compaction(CompactionPolicy {
            threshold_tokens: Some(3000),
            ..Default::default()
        })
        .build()
        .with_history([
            Message::user("x".repeat(13000)),
            Message::assistant("answered"),
        ])
        .run("continue")
        .await
        .unwrap();
    assert!(run.checkpoint.is_none());
    assert_eq!(run.rounds, 2);
    assert_eq!(model.scripted.requests().len(), 3);
    assert!(run.history.items.iter().any(|item| matches!(item, HistoryItem::Compaction(CompactionRecord::Ended { outcome: CompactionOutcome::Failed {error}, .. }) if error.contains("no visible text"))));
}

#[tokio::test]
async fn no_fallback_when_the_original_context_is_full() {
    let model = WindowModel::new(4096, vec![Script::says("  ")]);
    let error = Agent::new(model.clone())
        .with_history([
            Message::user("large".repeat(3500)),
            Message::assistant("old"),
        ])
        .run("next")
        .await
        .unwrap_err();
    assert!(error.to_string().contains("no visible text"));
    assert_eq!(model.scripted.requests().len(), 1);
}

#[tokio::test]
async fn usage_can_trigger_compaction_between_tool_rounds_without_extra_turns() {
    let mut first = Script::calls(vec![ToolCall::new(
        "first",
        "unknown",
        serde_json::Value::Null,
    )]);
    first.message.as_mut().unwrap().usage = Some(Usage {
        input_tokens: 2900,
        output_tokens: 440,
        ..Usage::default()
    });
    let model = WindowModel::new(
        4096,
        vec![
            first,
            Script::says("results recorded"),
            Script::says("done"),
        ],
    );
    let run = Agent::new(model.clone()).run("one task").await.unwrap();
    assert_eq!(run.rounds, 2);
    assert_eq!(run.messages.len(), 4);
    assert!(run.checkpoint.is_some());
    let requests = model.scripted.requests();
    assert_eq!(requests.len(), 3);
    assert!(requests[1].messages[0].text().contains("one task"));
    assert!(requests[2].messages[0].text().contains("results recorded"));
    assert!(
        requests[2]
            .messages
            .last()
            .unwrap()
            .text()
            .contains("one task")
    );
    check(&requests[2].messages).unwrap();
}

#[tokio::test]
async fn oversized_transcript_is_folded_in_bounded_unicode_safe_chunks() {
    let model = WindowModel::new(
        2048,
        vec![Script::says("first chunk"), Script::says("combined")],
    );
    let history = [Arc::new(Message::user(format!(
        "{} end marker",
        "文".repeat(3000)
    )))];
    let checkpoint = CompactionPolicy::default()
        .compact(model.as_ref(), &history, None, Some("keep Foo"))
        .await
        .unwrap();
    assert_eq!(checkpoint.summary, "combined");
    let requests = model.scripted.requests();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert!(compaction::estimate(request) + request.sampling.max_tokens.unwrap() <= 2048);
        assert!(request.messages[0].text().ends_with("keep Foo"));
        assert!(request.tools.is_empty());
    }
    let final_prompt = requests[1].messages[0].text();
    assert!(final_prompt.contains("first chunk") && final_prompt.contains("end marker"));
}

#[tokio::test]
async fn a_custom_compactor_can_choose_the_boundary_without_calling_a_model() {
    struct Local;

    #[async_trait::async_trait]
    impl Compactor for Local {
        fn should_compact(&self, _: &CompletionRequest, _: Option<u32>, _: u32) -> bool {
            true
        }

        async fn compact(
            &self,
            _: &dyn Model,
            history: &[Arc<Message>],
            previous: Option<&Checkpoint>,
            instructions: Option<&str>,
        ) -> Result<Checkpoint, AgentError> {
            assert!(previous.is_none() && instructions.is_none());
            Ok(Checkpoint {
                summary: "local context".into(),
                covered_messages: history.len() - 1,
            })
        }
    }

    let model = Arc::new(ScriptedModel::new(vec![Script::says("done")]));
    let run = Agent::builder(model.clone())
        .compaction(Local)
        .build()
        .with_history([Message::user("old"), Message::assistant("old answer")])
        .run("new")
        .await
        .unwrap();
    let requests = model.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(run.checkpoint.unwrap().covered_messages, 2);
    assert!(requests[0].messages[0].text().contains("local context"));
    assert_eq!(requests[0].messages[1].text(), "new");
}

#[tokio::test]
async fn manual_compaction_preserves_an_entire_recent_tool_round() {
    let model = ScriptedModel::new(vec![Script::says("old summary")]);
    let mut history = vec![
        Message::user("old"),
        Message::assistant("long".repeat(500)),
        Message::user("new"),
    ];
    history.extend(tool_round("latest", "keep exact output"));
    history.push(Message::assistant("finished"));
    let history: Vec<_> = history.into_iter().map(Arc::new).collect();
    let policy = CompactionPolicy {
        tail_tokens: Some(100),
        ..CompactionPolicy::default()
    };
    let checkpoint = policy
        .compact(&model, &history, None, Some("emphasize decisions"))
        .await
        .unwrap();
    assert_eq!(checkpoint.covered_messages, 2);
    let view = policy.context(&history, Some(&checkpoint), None).unwrap();
    assert_eq!(&view[1..], &history[2..]);
    assert!(
        !model.requests()[0].messages[0]
            .text()
            .contains("keep exact output")
    );
}

#[test]
fn invalid_offsets_and_orphaned_tool_results_are_rejected() {
    let history = tool_round("id", "answer").map(Arc::new);
    for covered_messages in [0, 1, 3] {
        let checkpoint = Checkpoint {
            summary: "old".into(),
            covered_messages,
        };
        assert!(
            CompactionPolicy::default()
                .context(&history, Some(&checkpoint), None)
                .is_err()
        );
    }
}
