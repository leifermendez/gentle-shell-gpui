//! LAYER: Domain
//! BigO: O(n) score:3
//! keywords: [AcpConversation, TranscriptEntry, TurnPhase, PermissionPrompt]
//! GOAL: Fold an ACP agent's session updates into the transcript an external agent tab shows.

use std::collections::VecDeque;

use serde_json::Value;

use super::StopReason;
use super::session::{ConfigOption, Session};
use super::update::{PermissionRequest, PlanEntry, ToolCall, Update};

/// One block of the transcript.
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    User(String),
    Agent(String),
    Thought(String),
    Tool(ToolCall),
    Plan(Vec<PlanEntry>),
    /// Why a turn ended early: a locale key (`acp.stopped.*`) or the agent's
    /// own error message.
    Notice(String),
}

/// Where the current turn is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Idle,
    Running,
    /// The agent waits for the user to allow or reject a tool call.
    Asking,
}

/// An external agent tab's conversation.
#[derive(Debug, Clone, Default)]
pub struct Conversation {
    pub session: Option<String>,
    pub entries: Vec<Entry>,
    pub phase: Phase,
    /// Permission requests waiting for the user, oldest first, each with
    /// the JSON-RPC id to answer it with.
    pub permissions: VecDeque<(Value, PermissionRequest)>,
    /// The session's options (mode, model, ...), as the agent last reported.
    pub options: Vec<ConfigOption>,
    /// Tokens in context, of the window's size.
    pub usage: Option<(u64, u64)>,
}

impl Conversation {
    /// The session `session/new` opened.
    pub fn open(&mut self, session: Session) {
        self.session = Some(session.id);
        self.options = session.options;
    }

    pub fn option(&self, id: &str) -> Option<&ConfigOption> {
        self.options.iter().find(|option| option.id == id)
    }

    /// The user sends `text`: a new turn starts.
    pub fn send(&mut self, text: &str) {
        self.entries.push(Entry::User(text.to_owned()));
        self.phase = Phase::Running;
    }

    pub fn apply(&mut self, update: Update) {
        match update {
            Update::AgentText(text) => self.append(text, Entry::Agent),
            Update::Thought(text) => self.append(text, Entry::Thought),
            Update::UserText(text) => self.append(text, Entry::User),
            Update::ToolCall(call) => match self.tool_mut(&call.id) {
                Some(shown) => *shown = call,
                None => self.entries.push(Entry::Tool(call)),
            },
            Update::ToolCallUpdate(patch) => match self.tool_mut(&patch.id) {
                Some(shown) => shown.apply(&patch),
                None => self.entries.push(Entry::Tool(patch.into_call())),
            },
            Update::Plan(plan) => {
                match self.entries.iter_mut().rev().find_map(|entry| match entry {
                    Entry::Plan(shown) => Some(shown),
                    _ => None,
                }) {
                    Some(shown) => *shown = plan,
                    None => self.entries.push(Entry::Plan(plan)),
                }
            }
            Update::CurrentMode(mode) => {
                if let Some(option) = self.options.iter_mut().find(|o| o.id == "mode") {
                    option.current = mode;
                }
            }
            Update::ConfigOptions(options) => self.options = options,
            Update::Usage { used, size } => self.usage = Some((used, size)),
            Update::Other(_) => {}
        }
    }

    /// The turn ended with `reason`; an early end says why.
    pub fn finish(&mut self, reason: &StopReason) {
        self.phase = Phase::Idle;
        self.permissions.clear();
        let key = match reason {
            StopReason::EndTurn | StopReason::Other(_) => return,
            StopReason::Cancelled => "acp.stopped.cancelled",
            StopReason::Refusal => "acp.stopped.refusal",
            StopReason::MaxTokens => "acp.stopped.max_tokens",
            StopReason::MaxTurnRequests => "acp.stopped.max_turns",
        };
        self.entries.push(Entry::Notice(key.to_owned()));
    }

    /// The turn failed with the agent's `message`.
    pub fn fail(&mut self, message: &str) {
        self.phase = Phase::Idle;
        self.permissions.clear();
        self.entries.push(Entry::Notice(message.to_owned()));
    }

    /// The agent asks to run a tool call; `id` answers it. Requests asked
    /// while one is open wait behind it.
    pub fn ask(&mut self, id: Value, request: PermissionRequest) {
        self.permissions.push_back((id, request));
        self.phase = Phase::Asking;
    }

    /// The request shown to the user: the oldest one waiting.
    pub fn permission(&self) -> Option<&PermissionRequest> {
        self.permissions.front().map(|(_, request)| request)
    }

    /// The user answered the shown request: the id to respond to, once.
    pub fn answer(&mut self) -> Option<Value> {
        let (id, _) = self.permissions.pop_front()?;
        if self.permissions.is_empty() {
            self.phase = Phase::Running;
        }
        Some(id)
    }

    /// The user stops the turn: every waiting request's id, to answer
    /// cancelled.
    pub fn stop(&mut self) -> Vec<Value> {
        self.permissions.drain(..).map(|(id, _)| id).collect()
    }

    /// Show `value` for option `id` at once; `false` when it is not one of
    /// the option's choices.
    pub fn choose(&mut self, id: &str, value: &str) -> bool {
        let Some(option) = self.options.iter_mut().find(|o| o.id == id) else {
            return false;
        };
        if !option.choices.iter().any(|choice| choice.value == value) {
            return false;
        }
        option.current = value.to_owned();
        true
    }

    /// Extend the last entry when it is of the same kind, else start one.
    fn append(&mut self, text: String, kind: fn(String) -> Entry) {
        let same = matches!(
            (self.entries.last(), kind(String::new())),
            (Some(Entry::Agent(_)), Entry::Agent(_))
                | (Some(Entry::Thought(_)), Entry::Thought(_))
                | (Some(Entry::User(_)), Entry::User(_))
        );
        match self.entries.last_mut() {
            Some(Entry::Agent(shown) | Entry::Thought(shown) | Entry::User(shown)) if same => {
                shown.push_str(&text)
            }
            _ => self.entries.push(kind(text)),
        }
    }

    fn tool_mut(&mut self, id: &str) -> Option<&mut ToolCall> {
        self.entries.iter_mut().rev().find_map(|entry| match entry {
            Entry::Tool(call) if call.id == id => Some(call),
            _ => None,
        })
    }
}
