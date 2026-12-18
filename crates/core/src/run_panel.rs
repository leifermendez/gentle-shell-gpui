//! Recent activity is independent of the risk-specific plan reported by Factory.

pub mod workflow;

use crate::transcript::{Item, ToolStatus, assistant_visible, lanes};
use serde_json::Value;

pub const RECENT_LIMIT: usize = 24;

pub struct BbcBadge {
    pub name: String,
    pub failed: bool,
}

/// The timeline identifies the operation, not the shell wrapper, arguments
/// or response. The full command and result remain in the transcript.
pub fn bbc_badge(item: &Item) -> Option<BbcBadge> {
    let (operation, output, details) = match item {
        Item::Tool {
            name,
            args,
            details,
            output,
            ..
        } => {
            let operation = match name.as_str() {
                crate::bbc::SUMMARY => "agent-summary".to_owned(),
                crate::bbc::TOOL => args["operation"]
                    .as_str()
                    .or_else(|| details["bbc"]["command"].as_str())
                    .unwrap_or_default()
                    .to_owned(),
                "bash" | "bash_background" | "monitor" | "powershell" | "shell" | "codemode" => {
                    if let Some(doc) = crate::bbc::document(item) {
                        doc["command"].as_str().unwrap_or("factory").to_owned()
                    } else {
                        crate::tools::bbc_subcommand(args["command"].as_str()?)?
                    }
                }
                _ => return None,
            };
            (operation, output.as_str(), details)
        }
        Item::Shell {
            command, output, ..
        } => (
            crate::tools::bbc_subcommand(command)?,
            output.as_str(),
            &Value::Null,
        ),
        Item::CommandOutput { command, .. } => {
            (crate::tools::bbc_subcommand(command)?, "", &Value::Null)
        }
        _ => return None,
    };
    let name = if operation.is_empty()
        || operation == "cli"
        || operation.len() > 64
        || !operation
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"-_ ".contains(&c))
    {
        "CLI".to_owned()
    } else {
        crate::text::action_title(&operation)
    };
    let failed = details["bbcExit"].as_i64().is_some_and(|exit| exit != 0)
        || report_failed(&details["bbc"])
        || (!matches!(
            item,
            Item::Tool {
                status: ToolStatus::Running,
                ..
            } | Item::Shell { running: true, .. }
        ) && output.len() <= 64 * 1024
            && output_failed(output.trim_start()));
    Some(BbcBadge { name, failed })
}

fn report_failed(report: &Value) -> bool {
    matches!(report["state"].as_str(), Some("error" | "failed"))
        || matches!(report["status"].as_str(), Some("error" | "failed"))
        || matches!(report["data"]["state"].as_str(), Some("error" | "failed"))
        || report["exit_code"].as_i64().is_some_and(|exit| exit != 0)
}

fn output_failed(output: &str) -> bool {
    output.starts_with("Unknown command:")
        || (output.starts_with('{')
            && (output.contains("\"error\"") || output.contains("\"failed\""))
            && serde_json::from_str::<Value>(output).is_ok_and(|v| report_failed(&v)))
}

pub struct RunActivity<'a> {
    pub recent: Vec<lanes::Step<'a>>,
    pub calls: usize,
}

/// Use the same turn boundary as the task board. Keep absolute transcript
/// indices for the view's cached tool summaries and local clocks.
pub fn activity(items: &[Item]) -> RunActivity<'_> {
    let start = items
        .iter()
        .rposition(|item| matches!(item, Item::User { .. }))
        .unwrap_or(0);
    let calls = items[start..]
        .iter()
        .filter(|item| matches!(item, Item::Tool { .. }))
        .count();
    let mut recent = lanes::page(items, None, (items.len() - start).min(RECENT_LIMIT));
    recent.retain(|step| match &items[step.index] {
        Item::Notice { .. } => step.status == ToolStatus::Failed,
        item => assistant_visible(item, false),
    });
    RunActivity { recent, calls }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::Block;

    fn tool() -> Item {
        Item::Tool {
            call_id: "id".into(),
            name: "read".into(),
            args: Default::default(),
            status: ToolStatus::Done,
            output: String::new(),
            images: vec![],
            details: Default::default(),
            duration_ms: Some(150),
        }
    }

    #[test]
    fn bbc_activity_uses_the_operation_and_keeps_raw_results_out_of_the_badge() {
        for (command, expected) in [
            (
                "cd /e/Projects/bbc-landing && bbc factory run --issue 2",
                "Factory",
            ),
            ("bbc.cmd --contract factory run --issue 2", "Factory"),
            (
                "npx -y @bbcsoftwarefactory/cli triage-question --question private",
                "Triage Question",
            ),
            (
                r#"node "C:\Program Files\BBC\dist\bbc.js" check-contract"#,
                "Check Contract",
            ),
            (
                r#"pkg=C:\Users\local\node_modules\@bbcsoftwarefactory\cli; echo $pkg"#,
                "CLI",
            ),
        ] {
            let item = Item::Shell {
                command: command.into(),
                output: r#"{"state":"error","code":"REPO_REQUIRED"}"#.into(),
                exit_code: Some(0),
                running: false,
            };
            let badge = bbc_badge(&item).unwrap();
            assert_eq!(badge.name, expected);
            assert!(badge.failed);
        }
        assert!(
            bbc_badge(&Item::Shell {
                command: "cd /e/Projects/bbc-landing && git status".into(),
                output: "bbc factory".into(),
                exit_code: Some(0),
                running: false
            })
            .is_none()
        );
    }

    #[test]
    fn native_bbc_reports_keep_their_operation_and_exit_status() {
        let mut item = tool();
        if let Item::Tool {
            name,
            args,
            details,
            ..
        } = &mut item
        {
            *name = crate::bbc::TOOL.into();
            *args = serde_json::json!({"operation":"pipeline-trace","issue":42});
            *details = serde_json::json!({"bbcExit":1,"bbc":{"command":"pipeline","schema":"bbc.view/v1"}});
        }
        let badge = bbc_badge(&item).unwrap();
        assert_eq!(badge.name, "Pipeline Trace");
        assert!(badge.failed);
    }

    #[test]
    fn new_turn_excludes_old_calls_and_hidden_tool_announcements() {
        let items = [
            tool(),
            Item::User {
                text: "go".into(),
                images: vec![],
            },
            Item::Assistant {
                blocks: vec![Block::ToolCall],
                streaming: false,
                error: None,
            },
            tool(),
        ];
        let turn = activity(&items);
        assert_eq!(turn.calls, 1);
        assert_eq!(turn.recent.len(), 2);
        assert_eq!(turn.recent[1].index, 3);
        assert_eq!(turn.recent[1].duration_ms, Some(150));
    }

    #[test]
    fn a_long_turn_keeps_its_call_count_and_latest_failure() {
        let mut items: Vec<_> = (0..100).map(|_| tool()).collect();
        items.push(Item::Shell {
            command: "test".into(),
            output: String::new(),
            exit_code: Some(1),
            running: false,
        });
        let turn = activity(&items);
        assert_eq!(turn.calls, 100);
        assert!(turn.recent.len() < turn.calls);
        let last = turn.recent.last().unwrap();
        assert_eq!(last.index, 100);
        assert_eq!(last.status, ToolStatus::Failed);
    }
}
