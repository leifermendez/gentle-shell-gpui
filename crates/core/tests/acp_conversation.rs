//! The conversation of an external agent tab (`gentle_core::acp::conversation`):
//! what the transcript shows as updates arrive, through its public interface.

use gentle_core::acp::conversation::{Conversation, Entry, Phase};
use gentle_core::acp::{self, StopReason, ToolStatus, Update};
use serde_json::{Value, json};

fn update(value: Value) -> Update {
    acp::parse_update(&json!({"sessionId": "s1", "update": value}))
        .expect("known update")
        .1
}

fn text(chunk: &str) -> Update {
    update(
        json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": chunk}}),
    )
}

#[test]
fn a_prompt_starts_a_turn_and_chunks_join_into_one_answer() {
    let mut chat = Conversation::default();
    assert_eq!(chat.phase, Phase::Idle);
    chat.send("hola");
    assert_eq!(chat.phase, Phase::Running);
    chat.apply(text("Ho"));
    chat.apply(text("la!"));
    assert_eq!(
        chat.entries,
        vec![Entry::User("hola".into()), Entry::Agent("Hola!".into())]
    );
    chat.finish(&StopReason::EndTurn);
    assert_eq!(chat.phase, Phase::Idle);
    assert_eq!(chat.entries.len(), 2, "a normal end adds nothing");
}

#[test]
fn a_tool_call_splits_the_answer_and_updates_its_own_card() {
    let mut chat = Conversation::default();
    chat.send("lee main");
    chat.apply(update(json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "veamos"}})));
    chat.apply(text("Leo el archivo."));
    chat.apply(update(
        json!({"sessionUpdate": "tool_call", "toolCallId": "t1",
        "title": "Read main.rs", "kind": "read", "status": "pending"}),
    ));
    chat.apply(update(
        json!({"sessionUpdate": "tool_call", "toolCallId": "t2",
        "title": "Read lib.rs", "kind": "read", "status": "pending"}),
    ));
    chat.apply(update(
        json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed"}),
    ));
    chat.apply(text("Listo."));
    let kinds: Vec<&str> = chat
        .entries
        .iter()
        .map(|entry| match entry {
            Entry::User(_) => "user",
            Entry::Thought(_) => "thought",
            Entry::Agent(_) => "agent",
            Entry::Tool(_) => "tool",
            Entry::Plan(_) => "plan",
            Entry::Notice(_) => "notice",
        })
        .collect();
    assert_eq!(kinds, ["user", "thought", "agent", "tool", "tool", "agent"]);
    let Entry::Tool(first) = &chat.entries[3] else {
        panic!()
    };
    assert_eq!(
        (first.id.as_str(), first.status),
        ("t1", ToolStatus::Completed)
    );
    let Entry::Tool(second) = &chat.entries[4] else {
        panic!()
    };
    assert_eq!(second.status, ToolStatus::Pending);
    assert_eq!(chat.entries[5], Entry::Agent("Listo.".into()));
}

#[test]
fn an_update_for_an_unannounced_call_adds_its_card() {
    let mut chat = Conversation::default();
    chat.apply(update(
        json!({"sessionUpdate": "tool_call_update", "toolCallId": "t7",
        "title": "Run tests", "status": "in_progress"}),
    ));
    let Entry::Tool(call) = &chat.entries[0] else {
        panic!("{:?}", chat.entries)
    };
    assert_eq!(call.title, "Run tests");
}

#[test]
fn a_new_plan_replaces_the_shown_one() {
    let mut chat = Conversation::default();
    let plan = |status: &str| {
        update(json!({"sessionUpdate": "plan", "entries": [
            {"content": "Fix it", "priority": "high", "status": status}]}))
    };
    chat.apply(plan("pending"));
    chat.apply(plan("completed"));
    assert_eq!(chat.entries.len(), 1);
    let Entry::Plan(entries) = &chat.entries[0] else {
        panic!()
    };
    assert_eq!(entries[0].status, "completed");
}

#[test]
fn turns_that_end_early_say_why() {
    let mut chat = Conversation::default();
    chat.send("x");
    chat.finish(&StopReason::Cancelled);
    assert_eq!(
        chat.entries.last(),
        Some(&Entry::Notice("acp.stopped.cancelled".into()))
    );
    chat.send("y");
    chat.finish(&StopReason::Refusal);
    assert_eq!(
        chat.entries.last(),
        Some(&Entry::Notice("acp.stopped.refusal".into()))
    );
    chat.send("z");
    chat.finish(&StopReason::MaxTokens);
    assert_eq!(
        chat.entries.last(),
        Some(&Entry::Notice("acp.stopped.max_tokens".into()))
    );
    chat.send("w");
    chat.finish(&StopReason::MaxTurnRequests);
    assert_eq!(
        chat.entries.last(),
        Some(&Entry::Notice("acp.stopped.max_turns".into()))
    );
}

#[test]
fn a_failed_turn_ends_with_its_error() {
    let mut chat = Conversation::default();
    chat.send("x");
    chat.fail("Internal error");
    assert_eq!(chat.phase, Phase::Idle);
    assert_eq!(
        chat.entries.last(),
        Some(&Entry::Notice("Internal error".into()))
    );
}

#[test]
fn a_permission_waits_for_one_answer_and_a_cancel_drops_it() {
    let mut chat = Conversation::default();
    chat.send("corre los tests");
    let request = acp::parse_permission(&json!({"sessionId": "s1",
        "toolCall": {"toolCallId": "t1", "title": "Run cargo test"},
        "options": [{"optionId": "allow", "name": "Allow", "kind": "allow_once"}]}))
    .unwrap();
    chat.ask(json!("p-1"), request);
    assert_eq!(chat.phase, Phase::Asking);
    assert_eq!(
        chat.permission().map(|p| p.title.as_str()),
        Some("Run cargo test")
    );
    assert_eq!(chat.answer(), Some(json!("p-1")));
    assert_eq!(chat.phase, Phase::Running);
    assert_eq!(chat.answer(), None, "answered once");

    let again = acp::parse_permission(
        &json!({"sessionId": "s1", "toolCall": {"toolCallId": "t2"}, "options": []}),
    )
    .unwrap();
    chat.ask(json!("p-2"), again);
    // Stopping the turn answers the open request as cancelled.
    assert_eq!(chat.stop(), vec![json!("p-2")]);
    assert!(chat.permission().is_none());
}

#[test]
fn permissions_asked_together_are_answered_in_turn_and_all_cancelled_on_stop() {
    let ask = |chat: &mut Conversation, id: &str, title: &str| {
        let request = acp::parse_permission(&json!({"sessionId": "s1",
            "toolCall": {"toolCallId": id, "title": title}, "options": []}))
        .unwrap();
        chat.ask(json!(id), request);
    };
    let mut chat = Conversation::default();
    chat.send("arregla y prueba");
    ask(&mut chat, "p-1", "Edit main.rs");
    ask(&mut chat, "p-2", "Run cargo test");
    assert_eq!(
        chat.permission().map(|p| p.title.as_str()),
        Some("Edit main.rs")
    );
    assert_eq!(chat.answer(), Some(json!("p-1")));
    assert_eq!(chat.phase, Phase::Asking, "the second request still waits");
    assert_eq!(
        chat.permission().map(|p| p.title.as_str()),
        Some("Run cargo test")
    );
    assert_eq!(chat.answer(), Some(json!("p-2")));
    assert_eq!(chat.phase, Phase::Running);

    ask(&mut chat, "p-3", "Edit lib.rs");
    ask(&mut chat, "p-4", "Run cargo build");
    assert_eq!(chat.stop(), vec![json!("p-3"), json!("p-4")]);
    assert!(chat.permission().is_none());
}

#[test]
fn options_follow_the_agent_and_a_choice_shows_at_once() {
    let mut chat = Conversation::default();
    let session = acp::parse_new_session(&json!({"sessionId": "s1", "configOptions": [
        {"id": "mode", "name": "Mode", "type": "select", "currentValue": "agent",
         "options": [{"value": "agent", "name": "Agent"}, {"value": "plan", "name": "Plan"}]}
    ]}))
    .unwrap();
    chat.open(session);
    assert_eq!(chat.session.as_deref(), Some("s1"));
    assert!(chat.choose("mode", "plan"));
    assert_eq!(
        chat.option("mode").map(|o| o.current.as_str()),
        Some("plan")
    );
    assert!(!chat.choose("mode", "nope"), "not one of its choices");
    assert!(!chat.choose("model", "x"), "no such option");
    chat.apply(update(
        json!({"sessionUpdate": "current_mode_update", "currentModeId": "agent"}),
    ));
    assert_eq!(
        chat.option("mode").map(|o| o.current.as_str()),
        Some("agent")
    );
    chat.apply(update(
        json!({"sessionUpdate": "usage_update", "used": 10, "size": 100}),
    ));
    assert_eq!(chat.usage, Some((10, 100)));
}
