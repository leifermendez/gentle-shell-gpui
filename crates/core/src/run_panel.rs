//! Activity is a record of what happened, not a plan with a known total.

use crate::transcript::{Item, ToolStatus, assistant_visible, lanes};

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
    let mut recent = lanes::page(items, None, (items.len() - start).min(24));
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
