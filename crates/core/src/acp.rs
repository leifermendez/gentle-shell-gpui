//! LAYER: Domain
//! BigO: O(1) score:5
//! keywords: [AcpMessage, RpcError, JsonRpcFraming, StopReason]
//! GOAL: Frame and classify the JSON-RPC 2.0 lines of the Agent Client Protocol without IO.
//! The Agent Client Protocol (ACP, <https://agentclientprotocol.com>), the
//! JSON-RPC 2.0 over stdio that external agents such as `cursor-agent acp`
//! speak (`odd/tasks/cursor-agent-acp.md`). This file frames the lines and
//! builds the client's requests; [`session`] reads what the agent says about
//! itself and its sessions, [`update`] what it reports during a turn.
//!
//! The client advertises neither `fs` nor `terminal`: the agent works with its
//! own tools and the app only shows what it reports.

use serde_json::{Value, json};

pub mod agents;
pub mod conversation;
mod session;
mod update;

pub use session::{
    AgentInfo, AuthMethod, Choice, ConfigOption, Session, parse_config_options, parse_initialize,
    parse_new_session,
};
pub use update::{
    PermissionKind, PermissionOption, PermissionRequest, PlanEntry, ToolCall, ToolCallPatch,
    ToolContent, ToolStatus, Update, parse_permission, parse_update, permission_cancelled,
    permission_selected,
};

/// The protocol version this client speaks.
pub const PROTOCOL_VERSION: u64 = 1;

/// ACP's "authentication required" error code.
pub const AUTH_REQUIRED: i64 = -32000;
/// JSON-RPC's "method not found", for agent requests the client does not serve.
pub const METHOD_NOT_FOUND: i64 = -32601;

/// A JSON-RPC error an agent answered with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

impl RpcError {
    /// Whether the agent refused because nobody is signed in.
    pub fn is_auth_required(&self) -> bool {
        self.code == AUTH_REQUIRED
    }
}

/// One line from the agent.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// The answer to a request the client sent (the client's ids are numbers).
    Response {
        id: u64,
        result: Result<Value, RpcError>,
    },
    /// A request the agent sends the client (`session/request_permission`);
    /// its id is echoed back as it came.
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    /// A notification (`session/update`).
    Notification { method: String, params: Value },
}

/// The message on `line`, or `None` for anything that is not JSON-RPC (an
/// agent that logs to stdout, a blank line).
pub fn parse_message(line: &str) -> Option<Message> {
    let json: Value = serde_json::from_str(line.trim()).ok()?;
    let object = json.as_object()?;
    let params = object.get("params").cloned().unwrap_or(Value::Null);
    if let Some(method) = object.get("method").and_then(Value::as_str) {
        let method = method.to_string();
        return Some(match object.get("id") {
            Some(id) if !id.is_null() => Message::Request {
                id: id.clone(),
                method,
                params,
            },
            _ => Message::Notification { method, params },
        });
    }
    let id = object.get("id")?.as_u64()?;
    if let Some(error) = object.get("error") {
        return Some(Message::Response {
            id,
            result: Err(RpcError {
                code: error["code"].as_i64().unwrap_or_default(),
                message: error["message"].as_str().unwrap_or_default().to_string(),
            }),
        });
    }
    let result = object.get("result")?.clone();
    Some(Message::Response {
        id,
        result: Ok(result),
    })
}

/// A request line (no trailing newline).
pub fn request(id: u64, method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

/// A notification line.
pub fn notification(method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "method": method, "params": params}).to_string()
}

/// Whether the client answers the agent's request `method` itself. Every
/// other request (`fs/*`, `terminal/*`, which this client does not
/// advertise) gets "method not found" at once, so the agent never waits.
pub fn served_by_client(method: &str) -> bool {
    method == "session/request_permission"
}

/// The answer to an agent's request `id`.
pub fn response(id: &Value, result: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

/// An error answer to an agent's request `id`.
pub fn error_response(id: &Value, code: i64, message: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
}

/// `initialize`: protocol 1, without `fs` or `terminal`.
pub fn initialize_params(client_name: &str, client_version: &str) -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "clientCapabilities": {
            "fs": {"readTextFile": false, "writeTextFile": false},
            "terminal": false
        },
        "clientInfo": {"name": client_name, "version": client_version}
    })
}

/// `session/new` in `cwd`, with no MCP servers of the app's own.
pub fn new_session_params(cwd: &str) -> Value {
    json!({"cwd": cwd, "mcpServers": []})
}

/// `session/prompt` with one text block.
pub fn prompt_params(session: &str, text: &str) -> Value {
    json!({"sessionId": session, "prompt": [{"type": "text", "text": text}]})
}

/// `session/cancel` (a notification).
pub fn cancel_params(session: &str) -> Value {
    json!({"sessionId": session})
}

/// `session/set_config_option`: the mode and the model are config options
/// (ACP removed `session/set_model`).
pub fn set_config_params(session: &str, config_id: &str, value: &str) -> Value {
    json!({"sessionId": session, "configId": config_id, "value": value})
}

/// Why a turn ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopReason {
    EndTurn,
    MaxTokens,
    MaxTurnRequests,
    Refusal,
    Cancelled,
    Other(String),
}

/// The `stopReason` of a `session/prompt` answer.
pub fn stop_reason(result: &Value) -> StopReason {
    match result["stopReason"].as_str().unwrap_or_default() {
        "end_turn" => StopReason::EndTurn,
        "max_tokens" => StopReason::MaxTokens,
        "max_turn_requests" => StopReason::MaxTurnRequests,
        "refusal" => StopReason::Refusal,
        "cancelled" => StopReason::Cancelled,
        other => StopReason::Other(other.to_string()),
    }
}
