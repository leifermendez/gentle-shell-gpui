//! A bounded, borrowed activity diagram for a conversation. Transcript order
//! is the axis: restored messages do not always carry wall-clock timestamps.

use super::{Item, NoticeLevel, ToolStatus};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role<'a> {
    User,
    Assistant,
    Helper(&'a str),
    Files,
    Terminal,
    Tools,
    System,
}

#[derive(Debug)]
pub struct Step<'a> {
    pub index: usize,
    pub role: Role<'a>,
    pub status: ToolStatus,
    pub tool: Option<&'a str>,
    pub duration_ms: Option<u64>,
}

/// Only visit the visible page. Never copy messages, arguments, tool results
/// or images into a second transcript, even during streaming.
pub fn page(items: &[Item], end: Option<usize>, width: usize) -> Vec<Step<'_>> {
    let end = end.unwrap_or(items.len()).min(items.len());
    let start = end.saturating_sub(width);
    items[start..end]
        .iter()
        .enumerate()
        .map(|(offset, item)| {
            use ToolStatus::{Done, Failed, Running};
            let mut step = Step {
                index: start + offset,
                role: Role::System,
                status: Done,
                tool: None,
                duration_ms: None,
            };
            match item {
                Item::User { .. } => step.role = Role::User,
                Item::Assistant {
                    streaming, error, ..
                } => {
                    step.role = Role::Assistant;
                    step.status = if error.is_some() {
                        Failed
                    } else if *streaming {
                        Running
                    } else {
                        Done
                    };
                }
                Item::Shell {
                    running, exit_code, ..
                } => {
                    step.role = Role::Terminal;
                    step.status = if *running {
                        Running
                    } else if exit_code.is_some_and(|c| c != 0) {
                        Failed
                    } else {
                        Done
                    };
                }
                Item::Tool {
                    name,
                    args,
                    status,
                    duration_ms,
                    ..
                } => {
                    step.role = match name.as_str() {
                        "read" | "edit" | "write" | "grep" | "find" | "ls" => Role::Files,
                        "bash" | "shell" => Role::Terminal,
                        "subagent" | "agent" | "delegate" => args
                            .get("agent")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .map_or(Role::Tools, Role::Helper),
                        _ => Role::Tools,
                    };
                    step.status = *status;
                    step.tool = Some(name);
                    step.duration_ms = *duration_ms;
                }
                Item::Notice {
                    level: NoticeLevel::Error,
                    ..
                } => step.status = Failed,
                Item::Custom { kind, .. } => step.tool = Some(kind),
                Item::Notice { .. } | Item::CommandOutput { .. } => {}
            }
            step
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_stays_anchored_while_the_live_page_follows_new_events() {
        let mut items = vec![
            Item::User {
                text: "task".into(),
                images: vec![],
            },
            Item::Shell {
                command: "test".into(),
                output: String::new(),
                exit_code: Some(1),
                running: false,
            },
        ];
        let anchor = items.len();
        items.push(Item::Assistant {
            blocks: vec![],
            streaming: true,
            error: None,
        });
        let past = page(&items, Some(anchor), 8);
        assert_eq!(past.len(), 2);
        assert_eq!(past[1].status, ToolStatus::Failed);
        let live = page(&items, None, 2);
        assert_eq!(live[0].index, 1);
        assert_eq!(live[1].role, Role::Assistant);
        assert_eq!(live[1].status, ToolStatus::Running);
        assert!(page(&[], Some(anchor), 8).is_empty());
    }

    #[test]
    fn a_delegated_tool_reports_its_actual_role_and_duration() {
        let items = [Item::Tool {
            name: "subagent".into(),
            args: serde_json::json!({"agent":"QA"}),
            status: ToolStatus::Done,
            duration_ms: Some(420),
            call_id: "id".into(),
            output: String::new(),
            images: vec![],
            details: serde_json::Value::Null,
        }];
        let steps = page(&items, None, 1);
        assert_eq!(steps[0].role, Role::Helper("QA"));
        assert_eq!(steps[0].duration_ms, Some(420));
    }
}
