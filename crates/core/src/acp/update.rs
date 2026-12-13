//! LAYER: Domain
//! BigO: O(n) score:3
//! keywords: [SessionUpdate, ToolCall, ToolCallPatch, PermissionRequest]
//! GOAL: Read the session updates and permission requests an ACP agent sends during a turn.

use serde_json::{Value, json};

use super::session::{ConfigOption, parse_config_options};

/// One `session/update`.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// A piece of the agent's answer.
    AgentText(String),
    /// A piece of its reasoning.
    Thought(String),
    /// A piece of a user message (replayed by `session/load`).
    UserText(String),
    ToolCall(ToolCall),
    ToolCallUpdate(ToolCallPatch),
    Plan(Vec<PlanEntry>),
    CurrentMode(String),
    ConfigOptions(Vec<ConfigOption>),
    /// Tokens in context, of the window's size.
    Usage {
        used: u64,
        size: u64,
    },
    /// A kind the app does not show, by name.
    Other(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolStatus {
    Pending,
    InProgress,
    Completed,
    Failed,
}

impl ToolStatus {
    fn parse(value: &Value) -> Option<Self> {
        Some(match value.as_str()? {
            "pending" => Self::Pending,
            "in_progress" => Self::InProgress,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            _ => return None,
        })
    }
}

/// What a tool call shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolContent {
    Text(String),
    /// A file change; `old` is `None` for a new file.
    Diff {
        path: String,
        old: Option<String>,
        new: String,
    },
    /// A terminal the agent runs (its id).
    Terminal(String),
}

/// A tool call card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    pub id: String,
    pub title: String,
    /// `read`, `edit`, `execute`, `search`, … as the agent names it.
    pub kind: String,
    pub status: ToolStatus,
    pub content: Vec<ToolContent>,
}

impl ToolCall {
    /// `patch` on this card: the fields it carries replace these; `content`
    /// replaces the whole list, as ACP says.
    pub fn apply(&mut self, patch: &ToolCallPatch) {
        if let Some(title) = &patch.title {
            self.title = title.clone();
        }
        if let Some(kind) = &patch.kind {
            self.kind = kind.clone();
        }
        if let Some(status) = patch.status {
            self.status = status;
        }
        if let Some(content) = &patch.content {
            self.content = content.clone();
        }
    }
}

/// A `tool_call_update`: only the fields it carries change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCallPatch {
    pub id: String,
    pub title: Option<String>,
    pub kind: Option<String>,
    pub status: Option<ToolStatus>,
    pub content: Option<Vec<ToolContent>>,
}

impl ToolCallPatch {
    /// A card for a call the app has not seen announced.
    pub fn into_call(self) -> ToolCall {
        ToolCall {
            id: self.id,
            title: self.title.unwrap_or_default(),
            kind: self.kind.unwrap_or_default(),
            status: self.status.unwrap_or(ToolStatus::Pending),
            content: self.content.unwrap_or_default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanEntry {
    pub content: String,
    pub priority: String,
    pub status: String,
}

/// The session and update a `session/update` carries, or `None` without a
/// session or an update kind.
pub fn parse_update(params: &Value) -> Option<(String, Update)> {
    let session = params["sessionId"].as_str()?.to_string();
    let update = &params["update"];
    let kind = update["sessionUpdate"].as_str()?;
    let parsed = match kind {
        "agent_message_chunk" => Update::AgentText(block_text(&update["content"])),
        "agent_thought_chunk" => Update::Thought(block_text(&update["content"])),
        "user_message_chunk" => Update::UserText(block_text(&update["content"])),
        "tool_call" => Update::ToolCall(patch(update)?.into_call()),
        "tool_call_update" => Update::ToolCallUpdate(patch(update)?),
        "plan" => Update::Plan(plan(&update["entries"])),
        "current_mode_update" => Update::CurrentMode(update["currentModeId"].as_str()?.to_string()),
        "config_option_update" => Update::ConfigOptions(parse_config_options(update)),
        "usage_update" => Update::Usage {
            used: update["used"].as_u64().unwrap_or_default(),
            size: update["size"].as_u64().unwrap_or_default(),
        },
        other => Update::Other(other.to_string()),
    };
    Some((session, parsed))
}

/// The text of a content block; other blocks (images) add none.
fn block_text(block: &Value) -> String {
    match block["type"].as_str() {
        Some("text") => block["text"].as_str().unwrap_or_default().to_string(),
        _ => String::new(),
    }
}

fn patch(update: &Value) -> Option<ToolCallPatch> {
    Some(ToolCallPatch {
        id: update["toolCallId"].as_str()?.to_string(),
        title: update["title"].as_str().map(str::to_string),
        kind: update["kind"].as_str().map(str::to_string),
        status: ToolStatus::parse(&update["status"]),
        content: update["content"]
            .as_array()
            .map(|list| list.iter().filter_map(tool_content).collect()),
    })
}

fn tool_content(item: &Value) -> Option<ToolContent> {
    Some(match item["type"].as_str()? {
        "content" => ToolContent::Text(block_text(&item["content"])),
        "diff" => ToolContent::Diff {
            path: item["path"].as_str()?.to_string(),
            old: item["oldText"].as_str().map(str::to_string),
            new: item["newText"].as_str().unwrap_or_default().to_string(),
        },
        "terminal" => ToolContent::Terminal(item["terminalId"].as_str()?.to_string()),
        _ => return None,
    })
}

fn plan(entries: &Value) -> Vec<PlanEntry> {
    entries
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            Some(PlanEntry {
                content: entry["content"].as_str()?.to_string(),
                priority: entry["priority"].as_str().unwrap_or_default().to_string(),
                status: entry["status"].as_str().unwrap_or_default().to_string(),
            })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionKind {
    AllowOnce,
    AllowAlways,
    RejectOnce,
    RejectAlways,
    /// A kind this client does not know; still offered by name.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionOption {
    pub id: String,
    pub name: String,
    pub kind: PermissionKind,
}

/// A `session/request_permission`: what the agent wants to do and the
/// answers it accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionRequest {
    pub session: String,
    pub tool_call_id: String,
    pub title: String,
    pub options: Vec<PermissionOption>,
}

/// The request in `params`: the tool call at the top (protocol 1) or under
/// `subject` (newer agents, which also title the request).
pub fn parse_permission(params: &Value) -> Option<PermissionRequest> {
    let session = params["sessionId"].as_str()?.to_string();
    let call = match &params["toolCall"] {
        Value::Null => &params["subject"]["toolCall"],
        call => call,
    };
    let title = params["title"]
        .as_str()
        .or_else(|| call["title"].as_str())
        .unwrap_or_default()
        .to_string();
    let options = params["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|option| {
            let id = option["optionId"].as_str()?.to_string();
            Some(PermissionOption {
                name: option["name"].as_str().unwrap_or(&id).to_string(),
                kind: match option["kind"].as_str() {
                    Some("allow_once") => PermissionKind::AllowOnce,
                    Some("allow_always") => PermissionKind::AllowAlways,
                    Some("reject_once") => PermissionKind::RejectOnce,
                    Some("reject_always") => PermissionKind::RejectAlways,
                    _ => PermissionKind::Other,
                },
                id,
            })
        })
        .collect();
    Some(PermissionRequest {
        session,
        tool_call_id: call["toolCallId"].as_str().unwrap_or_default().to_string(),
        title,
        options,
    })
}

/// The answer that picks `option_id`.
pub fn permission_selected(option_id: &str) -> Value {
    json!({"outcome": {"outcome": "selected", "optionId": option_id}})
}

/// The answer when the person dismissed the request (or the turn was cancelled).
pub fn permission_cancelled() -> Value {
    json!({"outcome": {"outcome": "cancelled"}})
}
