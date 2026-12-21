//! The ACP protocol model (`gentle_core::acp`), through its public
//! interface, with the payloads `cursor-agent acp` answers with.

use gentle_core::acp::{
    self, ConfigOption, Message, PermissionKind, StopReason, ToolContent, ToolStatus, Update,
};
use serde_json::{Value, json};

fn parsed(line: &str) -> Value {
    serde_json::from_str(line).expect("valid JSON line")
}

#[test]
fn cursor_is_the_external_agent_and_says_how_to_run_it() {
    let cursor = acp::agents::cursor();
    assert_eq!(cursor.id, "cursor");
    assert_eq!(cursor.name, "Cursor");
    assert_eq!(cursor.program, "cursor-agent");
    assert_eq!(cursor.acp_args, ["acp"]);
    assert_eq!(cursor.login_args, ["login"]);
    assert_eq!(cursor.status_args, ["status", "--format", "json"]);
    assert!(
        cursor.install_hint.contains("cursor.com"),
        "{}",
        cursor.install_hint
    );
    assert_eq!(acp::agents::by_id("cursor").map(|a| a.id), Some("cursor"));
    assert!(acp::agents::by_id("nope").is_none());
}

#[test]
fn another_tools_program_under_cursors_name_is_not_cursor() {
    let cursor = acp::agents::cursor();
    let own = |path: &str| cursor.is_own_program(std::path::Path::new(path));
    assert!(own(
        "/home/me/.local/share/cursor-agent/versions/2026.12.15-99da7c2/cursor-agent"
    ));
    assert!(own("/apps/cursor-agent.exe"), "Windows adds an extension");
    assert!(own("/apps/cursor-agent.CMD"));
    assert!(!own(
        "/home/me/.grok/downloads/agent-host-2.0.25-macos-aarch64"
    ));
    assert!(!own("/"));
}

#[test]
fn cursor_is_looked_for_where_its_installers_put_it() {
    let home = std::path::Path::new("/Users/ana");
    let places = acp::agents::cursor().install_candidates(home, "macos");
    assert_eq!(places[0], home.join(".local/bin/cursor-agent"));
    assert!(
        places.contains(
            &home.join("Library/Application Support/Zed/external_agents/registry/cursor")
        ),
        "{places:?}"
    );
    let linux = acp::agents::cursor().install_candidates(home, "linux");
    assert_eq!(linux[0], home.join(".local/bin/cursor-agent"));
    assert!(
        linux.contains(&home.join(".local/share/zed/external_agents/registry/cursor")),
        "{linux:?}"
    );
}

#[test]
fn the_newest_zed_build_wins() {
    let mut builds = vec![
        "v_2026.11.02_aaa".to_string(),
        "v_2026.12.10_bbb".to_string(),
        "README".to_string(),
        "v_2026.09.30_ccc".to_string(),
    ];
    assert_eq!(
        acp::agents::newest_build(&mut builds),
        Some("v_2026.12.10_bbb")
    );
    assert_eq!(acp::agents::newest_build(&mut []), None);
}

#[test]
fn the_status_answer_says_whether_cursor_is_signed_in() {
    let status = |body: &str| acp::agents::signed_in(body);
    assert_eq!(
        status(r#"{"status":"authenticated","isAuthenticated":true,"userInfo":{"email":"a@b"}}"#),
        Some(true)
    );
    assert_eq!(
        status(r#"{"status":"unauthenticated","isAuthenticated":false}"#),
        Some(false)
    );
    assert_eq!(
        status("✓ Logged in as a@b"),
        None,
        "text output is not trusted"
    );
    assert_eq!(status(""), None);
}

#[test]
fn only_permission_requests_are_served_by_the_client() {
    assert!(acp::served_by_client("session/request_permission"));
    assert!(!acp::served_by_client("fs/read_text_file"));
    assert!(!acp::served_by_client("terminal/create"));
}

#[test]
fn requests_are_one_json_rpc_line_each() {
    let line = acp::request(7, "session/prompt", json!({"sessionId": "s1"}));
    assert!(!line.contains('\n'), "{line}");
    assert_eq!(
        parsed(&line),
        json!({"jsonrpc": "2.0", "id": 7, "method": "session/prompt", "params": {"sessionId": "s1"}})
    );
    assert_eq!(
        parsed(&acp::notification(
            "session/cancel",
            acp::cancel_params("s1")
        )),
        json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": "s1"}})
    );
    assert_eq!(
        parsed(&acp::response(&json!("r-1"), json!({"ok": true}))),
        json!({"jsonrpc": "2.0", "id": "r-1", "result": {"ok": true}})
    );
    assert_eq!(
        parsed(&acp::error_response(&json!(3), -32601, "Method not found")),
        json!({"jsonrpc": "2.0", "id": 3, "error": {"code": -32601, "message": "Method not found"}})
    );
}

#[test]
fn the_client_asks_for_protocol_1_without_fs_or_terminal() {
    let params = acp::initialize_params("BBC Shell", "0.1.0");
    assert_eq!(params["protocolVersion"], 1);
    assert_eq!(params["clientCapabilities"]["fs"]["readTextFile"], false);
    assert_eq!(params["clientCapabilities"]["fs"]["writeTextFile"], false);
    assert_eq!(params["clientCapabilities"]["terminal"], false);
    assert_eq!(params["clientInfo"]["name"], "BBC Shell");
    assert_eq!(
        acp::new_session_params("/work/repo"),
        json!({"cwd": "/work/repo", "mcpServers": []})
    );
    assert_eq!(
        acp::prompt_params("s1", "hola"),
        json!({"sessionId": "s1", "prompt": [{"type": "text", "text": "hola"}]})
    );
    assert_eq!(
        acp::set_config_params("s1", "model", "gpt-6.2-sol[]"),
        json!({"sessionId": "s1", "configId": "model", "value": "gpt-6.2-sol[]"})
    );
}

#[test]
fn incoming_lines_are_told_apart() {
    let response =
        acp::parse_message(r#"{"jsonrpc":"2.0","id":2,"result":{"stopReason":"end_turn"}}"#);
    match response {
        Some(Message::Response {
            id: 2,
            result: Ok(result),
        }) => {
            assert_eq!(acp::stop_reason(&result), StopReason::EndTurn)
        }
        other => panic!("{other:?}"),
    }
    let failed = acp::parse_message(
        r#"{"jsonrpc":"2.0","id":4,"error":{"code":-32000,"message":"Authentication required"}}"#,
    );
    match failed {
        Some(Message::Response {
            id: 4,
            result: Err(error),
        }) => {
            assert!(error.is_auth_required());
            assert_eq!(error.message, "Authentication required");
        }
        other => panic!("{other:?}"),
    }
    let request = acp::parse_message(
        r#"{"jsonrpc":"2.0","id":"p1","method":"session/request_permission","params":{"sessionId":"s1"}}"#,
    );
    match request {
        Some(Message::Request { id, method, .. }) => {
            assert_eq!(id, json!("p1"));
            assert_eq!(method, "session/request_permission");
        }
        other => panic!("{other:?}"),
    }
    let notification = acp::parse_message(
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1"}}"#,
    );
    assert!(
        matches!(notification, Some(Message::Notification { ref method, .. }) if method == "session/update")
    );
    // Agents log to stdout by mistake: a line that is not JSON-RPC is skipped.
    assert!(acp::parse_message("Starting Cursor Agent...").is_none());
    assert!(acp::parse_message("").is_none());
    assert!(acp::parse_message(r#"{"jsonrpc":"2.0"}"#).is_none());
}

#[test]
fn only_the_auth_error_asks_for_sign_in() {
    let error = |code: i64, message: &str| acp::RpcError {
        code,
        message: message.into(),
    };
    assert!(error(-32000, "Authentication required").is_auth_required());
    assert!(!error(-32603, "Internal error").is_auth_required());
    assert!(!error(-32602, "Invalid params").is_auth_required());
}

#[test]
fn stop_reasons_map_to_known_kinds() {
    let reason = |value: &str| acp::stop_reason(&json!({"stopReason": value}));
    assert_eq!(reason("end_turn"), StopReason::EndTurn);
    assert_eq!(reason("cancelled"), StopReason::Cancelled);
    assert_eq!(reason("max_tokens"), StopReason::MaxTokens);
    assert_eq!(reason("max_turn_requests"), StopReason::MaxTurnRequests);
    assert_eq!(reason("refusal"), StopReason::Refusal);
    assert_eq!(reason("other"), StopReason::Other("other".into()));
    assert_eq!(
        acp::stop_reason(&json!({})),
        StopReason::Other(String::new())
    );
}

#[test]
fn initialize_says_how_to_sign_in() {
    let agent = acp::parse_initialize(&json!({
        "protocolVersion": 1,
        "agentCapabilities": {"loadSession": true, "promptCapabilities": {"image": true}},
        "authMethods": [{"id": "cursor_login", "name": "Cursor Login",
            "description": "Run 'agent login' first if not logged in."}]
    }));
    assert!(agent.load_session);
    assert!(agent.image_prompts);
    assert_eq!(agent.auth_methods.len(), 1);
    assert_eq!(agent.auth_methods[0].id, "cursor_login");
    assert_eq!(agent.auth_methods[0].name, "Cursor Login");

    let bare = acp::parse_initialize(&json!({"protocolVersion": 1}));
    assert!(!bare.load_session);
    assert!(!bare.image_prompts);
    assert!(bare.auth_methods.is_empty());
}

fn cursor_new_session() -> Value {
    json!({
        "sessionId": "9bf0e0a8",
        "modes": {"currentModeId": "agent", "availableModes": [
            {"id": "agent", "name": "Agent"}, {"id": "plan", "name": "Plan"}, {"id": "ask", "name": "Ask"}]},
        "models": {"currentModelId": "composer-2.5[fast=true]", "availableModels": [
            {"modelId": "default[]", "name": "Auto"}, {"modelId": "composer-2.5[fast=true]", "name": "composer-2.5"}]},
        "configOptions": [
            {"id": "mode", "name": "Mode", "category": "mode", "type": "select", "currentValue": "agent",
             "options": [{"value": "agent", "name": "Agent", "description": "Full agent capabilities"},
                         {"value": "plan", "name": "Plan"}, {"value": "ask", "name": "Ask"}]},
            {"id": "model", "name": "Model", "category": "model", "type": "select",
             "currentValue": "composer-2.5[fast=true]",
             "options": [{"value": "default[]", "name": "Auto"},
                         {"value": "composer-2.5[fast=true]", "name": "composer-2.5"}]}
        ]
    })
}

#[test]
fn a_new_session_brings_its_mode_and_model_choices() {
    let session = acp::parse_new_session(&cursor_new_session()).expect("session");
    assert_eq!(session.id, "9bf0e0a8");
    let mode = session.option("mode").expect("mode option");
    assert_eq!(mode.current, "agent");
    assert_eq!(
        mode.choices
            .iter()
            .map(|c| c.value.as_str())
            .collect::<Vec<_>>(),
        vec!["agent", "plan", "ask"]
    );
    assert_eq!(
        mode.choices[0].description.as_deref(),
        Some("Full agent capabilities")
    );
    let model = session.option("model").expect("model option");
    assert_eq!(model.current_name(), Some("composer-2.5"));
    assert!(session.option("missing").is_none());
    assert!(
        acp::parse_new_session(&json!({"modes": {}})).is_none(),
        "no session id"
    );
}

#[test]
fn an_agent_without_config_options_still_gets_mode_and_model_pickers() {
    let mut legacy = cursor_new_session();
    legacy.as_object_mut().unwrap().remove("configOptions");
    let session = acp::parse_new_session(&legacy).expect("session");
    let mode = session.option("mode").expect("mode from `modes`");
    assert_eq!(mode.current, "agent");
    assert_eq!(mode.choices.len(), 3);
    let model = session.option("model").expect("model from `models`");
    assert_eq!(model.current, "composer-2.5[fast=true]");
    assert_eq!(model.choices[0].name, "Auto");
}

#[test]
fn a_config_answer_replaces_the_options() {
    let options: Vec<ConfigOption> = acp::parse_config_options(&json!({"configOptions": [
        {"id": "mode", "name": "Mode", "type": "select", "currentValue": "plan",
         "options": [{"value": "agent", "name": "Agent"}, {"value": "plan", "name": "Plan"}]},
        {"id": "brave", "name": "Brave", "type": "boolean", "currentValue": true}
    ]}));
    assert_eq!(
        options.len(),
        1,
        "only select options are pickers: {options:?}"
    );
    assert_eq!(options[0].current, "plan");
    assert_eq!(options[0].current_name(), Some("Plan"));
}

fn update(update: Value) -> Update {
    let (session, update) =
        acp::parse_update(&json!({"sessionId": "s1", "update": update})).expect("known update");
    assert_eq!(session, "s1");
    update
}

#[test]
fn message_and_thought_chunks_stream_text() {
    assert_eq!(
        update(
            json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Hola"}})
        ),
        Update::AgentText("Hola".into())
    );
    assert_eq!(
        update(
            json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "pienso"}})
        ),
        Update::Thought("pienso".into())
    );
    assert_eq!(
        update(
            json!({"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": "yo"}})
        ),
        Update::UserText("yo".into())
    );
    // A non-text block (an image) adds no text.
    assert_eq!(
        update(
            json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "image", "data": "x"}})
        ),
        Update::AgentText(String::new())
    );
}

#[test]
fn a_tool_call_and_its_updates_build_one_card() {
    let Update::ToolCall(mut call) = update(json!({
        "sessionUpdate": "tool_call", "toolCallId": "t1", "title": "Read src/main.rs",
        "kind": "read", "status": "pending"
    })) else {
        panic!("tool call")
    };
    assert_eq!(call.id, "t1");
    assert_eq!(call.title, "Read src/main.rs");
    assert_eq!(call.kind, "read");
    assert_eq!(call.status, ToolStatus::Pending);
    assert!(call.content.is_empty());

    let Update::ToolCallUpdate(patch) = update(json!({
        "sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed",
        "content": [
            {"type": "content", "content": {"type": "text", "text": "fn main() {}"}},
            {"type": "diff", "path": "/work/a.rs", "oldText": "a", "newText": "b"},
            {"type": "diff", "path": "/work/new.rs", "newText": "new"},
            {"type": "terminal", "terminalId": "term-1"}
        ]
    })) else {
        panic!("tool call update")
    };
    assert_eq!(patch.id, "t1");
    call.apply(&patch);
    assert_eq!(call.status, ToolStatus::Completed);
    assert_eq!(
        call.title, "Read src/main.rs",
        "an update without a title keeps it"
    );
    assert_eq!(
        call.content,
        vec![
            ToolContent::Text("fn main() {}".into()),
            ToolContent::Diff {
                path: "/work/a.rs".into(),
                old: Some("a".into()),
                new: "b".into()
            },
            ToolContent::Diff {
                path: "/work/new.rs".into(),
                old: None,
                new: "new".into()
            },
            ToolContent::Terminal("term-1".into()),
        ]
    );

    let Update::ToolCallUpdate(failed) = update(json!({
        "sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "failed", "title": "Read failed"
    })) else {
        panic!("tool call update")
    };
    call.apply(&failed);
    assert_eq!(call.status, ToolStatus::Failed);
    assert_eq!(call.title, "Read failed");
    assert_eq!(call.content.len(), 4, "an update without content keeps it");
}

#[test]
fn a_tool_call_update_for_an_unseen_call_is_a_card_too() {
    let Update::ToolCallUpdate(patch) = update(json!({
        "sessionUpdate": "tool_call_update", "toolCallId": "t9", "status": "in_progress", "title": "Run tests"
    })) else {
        panic!("tool call update")
    };
    let call = patch.into_call();
    assert_eq!(call.id, "t9");
    assert_eq!(call.title, "Run tests");
    assert_eq!(call.status, ToolStatus::InProgress);
}

#[test]
fn plans_modes_options_and_usage_are_updates() {
    match update(json!({"sessionUpdate": "plan", "entries": [
        {"content": "Read the code", "priority": "high", "status": "completed"},
        {"content": "Write the fix", "priority": "medium", "status": "in_progress"}
    ]})) {
        Update::Plan(entries) => {
            assert_eq!(entries.len(), 2);
            assert_eq!(entries[0].content, "Read the code");
            assert_eq!(entries[1].status, "in_progress");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        update(json!({"sessionUpdate": "current_mode_update", "currentModeId": "plan"})),
        Update::CurrentMode("plan".into())
    );
    match update(
        json!({"sessionUpdate": "config_option_update", "configOptions": [
            {"id": "mode", "name": "Mode", "type": "select", "currentValue": "ask",
             "options": [{"value": "ask", "name": "Ask"}]}
        ]}),
    ) {
        Update::ConfigOptions(options) => assert_eq!(options[0].current, "ask"),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        update(json!({"sessionUpdate": "usage_update", "used": 53000, "size": 200000})),
        Update::Usage {
            used: 53000,
            size: 200000
        }
    );
    assert_eq!(
        update(json!({"sessionUpdate": "available_commands_update", "availableCommands": []})),
        Update::Other("available_commands_update".into())
    );
    assert!(
        acp::parse_update(&json!({"update": {"sessionUpdate": "plan"}})).is_none(),
        "no session"
    );
}

#[test]
fn a_permission_request_offers_the_agents_options() {
    let request = acp::parse_permission(&json!({
        "sessionId": "s1",
        "toolCall": {"toolCallId": "t1", "title": "Run `cargo test`"},
        "options": [
            {"optionId": "allow-once", "name": "Allow", "kind": "allow_once"},
            {"optionId": "allow-always", "name": "Always allow", "kind": "allow_always"},
            {"optionId": "reject-once", "name": "Reject", "kind": "reject_once"},
            {"optionId": "reject-always", "name": "Never", "kind": "reject_always"},
            {"optionId": "x", "name": "Other", "kind": "something_new"}
        ]
    }))
    .expect("permission");
    assert_eq!(request.session, "s1");
    assert_eq!(request.tool_call_id, "t1");
    assert_eq!(request.title, "Run `cargo test`");
    assert_eq!(
        request.options.iter().map(|o| o.kind).collect::<Vec<_>>(),
        vec![
            PermissionKind::AllowOnce,
            PermissionKind::AllowAlways,
            PermissionKind::RejectOnce,
            PermissionKind::RejectAlways,
            PermissionKind::Other,
        ]
    );
    assert_eq!(request.options[1].id, "allow-always");
    assert_eq!(request.options[1].name, "Always allow");

    // The newer shape nests the tool call under `subject` and titles the request.
    let nested = acp::parse_permission(&json!({
        "sessionId": "s1", "title": "Run tests?",
        "subject": {"type": "tool_call", "toolCall": {"toolCallId": "t2", "title": "Run tests"}},
        "options": [{"optionId": "allow", "name": "Allow", "kind": "allow_once"}]
    }))
    .expect("nested permission");
    assert_eq!(nested.tool_call_id, "t2");
    assert_eq!(nested.title, "Run tests?");

    assert_eq!(
        acp::permission_selected("allow-once"),
        json!({"outcome": {"outcome": "selected", "optionId": "allow-once"}})
    );
    assert_eq!(
        acp::permission_cancelled(),
        json!({"outcome": {"outcome": "cancelled"}})
    );
}

#[test]
fn the_sign_in_command_is_typed_so_the_shell_runs_that_very_program() {
    let cursor = acp::agents::cursor();
    assert_eq!(
        cursor.login_command("/home/me/.local/bin/cursor-agent", false),
        "/home/me/.local/bin/cursor-agent login"
    );
    assert_eq!(
        cursor.login_command(
            "/Users/me/Library/Application Support/Zed/it's/cursor-agent",
            false
        ),
        r"'/Users/me/Library/Application Support/Zed/it'\''s/cursor-agent' login"
    );
    assert_eq!(
        cursor.login_command(r"C:\Users\me\AppData\Local\Zed\o'k\cursor-agent.exe", true),
        r"& 'C:\Users\me\AppData\Local\Zed\o''k\cursor-agent.exe' login"
    );
}
