//! Human summaries for tool cards: `Edit src/a.rs +12 −3`, `Bash cargo test`.

use serde_json::Value;

#[derive(Debug, PartialEq, Eq)]
pub struct ToolSummary {
    pub title: String,
    pub subject: String,
    pub added: Option<usize>,
    pub removed: Option<usize>,
}

/// The BBC Software Factory CLI's package; a command that mentions it is a
/// BBC card (`BBC triage-question`), also inside `cd … &&`, loops and pipes.
pub const BBC_CLI: &str = "@bbcsoftwarefactory";

/// The BBC CLI subcommand a command runs: the word after the package or the
/// `bbc` binary, empty for a flag (`--help`); `None` when the command runs
/// neither. `bbc` counts only as a whole word, so paths like `bbc-gentle-shell`
/// stay plain Bash.
pub fn bbc_subcommand(command: &str) -> Option<String> {
    let mut words = command.split_whitespace();
    let mut found = false;
    while let Some(word) = words.next() {
        let token = word
            .trim_start_matches(['(', '"', '\''])
            .trim_end_matches(SHELL_PUNCTUATION);
        let binary = token.rsplit(['/', '\\']).next().unwrap_or_default();
        let package = token.contains(BBC_CLI);
        if !package && !matches!(binary, "bbc" | "bbc.cmd" | "bbc.exe" | "bbc.js") {
            continue;
        }
        found = true;
        // A package variable or a lookup isn't necessarily the invocation.
        // Keep looking for the actual command, without copying the argv.
        if token.contains('=') || word.ends_with([';', '|', '&']) {
            continue;
        }
        let mut args = words.clone();
        let next = match args.next() {
            Some("--contract") => args.next(),
            other => other,
        };
        if let Some(sub) = next.and_then(cli_word) {
            return Some(sub);
        }
    }
    found.then(String::new)
}

const SHELL_PUNCTUATION: [char; 6] = [';', '&', '|', ')', '"', '\''];

fn cli_word(token: &str) -> Option<String> {
    let token = token.trim_end_matches(SHELL_PUNCTUATION);
    let word = token.starts_with(|c: char| c.is_ascii_lowercase())
        && token
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    word.then(|| token.to_string())
}

/// What a BBC CLI call answered, in one line: its JSON's verdict, lane or
/// version, else its output's first line (its HUD). The output is often cut
/// by `tail`/`head`, so JSON that does not parse falls back to the line.
pub fn bbc_headline(output: &str) -> Option<String> {
    let text = output.trim();
    if text.is_empty() {
        return None;
    }
    if text.starts_with('{')
        && let Ok(json) = serde_json::from_str::<Value>(text)
        && let Some(field) = [
            ("verdict", "verdict"),
            ("lane", "lane"),
            ("running", "version"),
        ]
        .into_iter()
        .find_map(|(key, label)| json[key].as_str().map(|v| format!("{label}: {v}")))
    {
        return Some(field);
    }
    let line = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or_default();
    Some(crate::text::first_line(line.trim(), 120))
}

pub fn summarize(name: &str, args: &Value, details: &Value) -> ToolSummary {
    let arg = |key: &str| args[key].as_str().unwrap_or_default().to_string();
    if matches!(name, "bash" | "bash_background" | "monitor")
        && let Some(sub) = bbc_subcommand(&arg("command"))
    {
        return ToolSummary {
            title: "BBC".into(),
            subject: if sub.is_empty() { "cli".into() } else { sub },
            added: None,
            removed: None,
        };
    }
    let (title, subject) = match name {
        "bash" => ("Bash", crate::text::first_line(&arg("command"), 120)),
        "edit" => ("Edit", arg("path")),
        "write" => ("Write", arg("path")),
        "read" => ("Read", arg("path")),
        "grep" => ("Grep", arg("pattern")),
        "find" => ("Find", arg("pattern")),
        "ls" => ("List", arg("path")),
        "todo" => ("Todo", arg("action")),
        // `click app · text/Save`, `open https://… `, `screenshot app`.
        "browser" => {
            let head = [arg("op"), arg("tab")]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let detail = ["url", "target", "js", "text"]
                .iter()
                .map(|k| arg(k))
                .find(|s| !s.is_empty());
            let subject = match detail {
                Some(detail) => format!("{head} · {detail}"),
                None => head,
            };
            ("Browser", crate::text::first_line(&subject, 120))
        }
        // `launch · npm run app`, `click 885 · 36,212`, `type 885 · hello`.
        "screen" => {
            let number = |key: &str| args[key].as_f64().map(|n| n.to_string());
            let head = [Some(arg("op")), number("window")]
                .into_iter()
                .flatten()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let command = args["command"].as_array().map(|c| {
                c.iter()
                    .filter_map(|w| w.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            });
            let point = number("x")
                .zip(number("y"))
                .map(|(x, y)| format!("{x},{y}"));
            let detail = [
                command,
                point,
                Some(arg("text")),
                Some(arg("keys")),
                Some(arg("app")),
            ]
            .into_iter()
            .flatten()
            .find(|s| !s.is_empty());
            let subject = match detail {
                Some(detail) => format!("{head} · {detail}"),
                None => head,
            };
            ("Screen", crate::text::first_line(&subject, 120))
        }
        _ => {
            let mut title: String = name.replace('_', " ");
            if let Some(first) = title.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            let subject = [
                "path", "command", "query", "url", "pattern", "prompt", "task",
            ]
            .iter()
            .find_map(|k| args[*k].as_str())
            .map(|s| crate::text::first_line(s, 120))
            .unwrap_or_default();
            return ToolSummary {
                title,
                subject,
                added: None,
                removed: None,
            };
        }
    };
    let (added, removed) = match name {
        "edit" => match details["diff"].as_str() {
            Some(diff) => {
                let (a, r) = diff_counts(diff);
                (Some(a), Some(r))
            }
            None => (None, None),
        },
        "write" => (args["content"].as_str().map(|c| c.lines().count()), None),
        _ => (None, None),
    };
    ToolSummary {
        title: title.into(),
        subject,
        added,
        removed,
    }
}

/// Count `+`/`-` lines in Pi's edit diff (`+12 text`, `-3 text`, ` 4 ctx`).
pub fn diff_counts(diff: &str) -> (usize, usize) {
    diff.lines()
        .fold((0, 0), |(a, r), line| match line.as_bytes().first() {
            Some(b'+') => (a + 1, r),
            Some(b'-') => (a, r + 1),
            _ => (a, r),
        })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TodoTask {
    pub title: String,
    pub status: String,
    pub note: Option<String>,
}

/// The todo list snapshot every successful `todo` result carries in
/// `details.gentleTodo` (gentle-pi `lib/shell-todo.ts`).
pub fn todo_tasks(details: &Value) -> Option<Vec<TodoTask>> {
    let tasks = details["gentleTodo"]["tasks"].as_array()?;
    Some(
        tasks
            .iter()
            .map(|t| TodoTask {
                title: t["title"].as_str().unwrap_or_default().to_string(),
                status: t["status"].as_str().unwrap_or("pending").to_string(),
                note: t["note"].as_str().map(str::to_string),
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn edit_counts_come_from_the_diff() {
        let s = summarize(
            "edit",
            &json!({"path": "src/prompt.rs"}),
            &json!({"diff": " 1 keep\n-2 old\n+2 new\n+3 more"}),
        );
        assert_eq!(
            s,
            ToolSummary {
                title: "Edit".into(),
                subject: "src/prompt.rs".into(),
                added: Some(2),
                removed: Some(1)
            }
        );
    }

    #[test]
    fn unknown_tools_use_a_known_argument() {
        let s = summarize("web_search", &json!({"query": "gpui"}), &Value::Null);
        assert_eq!(
            (s.title.as_str(), s.subject.as_str()),
            ("Web search", "gpui")
        );
    }

    #[test]
    fn browser_cards_name_the_op_page_and_target() {
        let s = summarize(
            "browser",
            &json!({"op": "click", "tab": "app", "target": "text/Save"}),
            &Value::Null,
        );
        assert_eq!(s.subject, "click app · text/Save");
        let s = summarize("browser", &json!({"op": "tabs"}), &Value::Null);
        assert_eq!(s.subject, "tabs");
    }

    #[test]
    fn screen_cards_name_the_op_window_and_what() {
        let s = summarize(
            "screen",
            &json!({"op": "click", "window": 885, "x": 36, "y": 212}),
            &Value::Null,
        );
        assert_eq!(s.subject, "click 885 · 36,212");
        let s = summarize(
            "screen",
            &json!({"op": "launch", "command": ["npm", "run", "app"]}),
            &Value::Null,
        );
        assert_eq!(s.subject, "launch · npm run app");
    }

    #[test]
    fn a_command_that_mentions_bbcsoftwarefactory_is_a_bbc_card() {
        let bbc = |command: &str| summarize("bash", &json!({ "command": command }), &Value::Null);
        let s = bbc("npx -y @bbcsoftwarefactory/cli triage-question --question \"x\"");
        assert_eq!(
            (s.title.as_str(), s.subject.as_str()),
            ("BBC", "triage-question")
        );
        let s = bbc(
            "cd /w/builderbot-cloud && npx -y @bbcsoftwarefactory/cli classify-change-lane --format hud 2>&1 | tail -30",
        );
        assert_eq!(s.subject, "classify-change-lane");
        let s =
            bbc("for n in 1 2; do npx -y @bbcsoftwarefactory/cli@3.1.0 check-issue-claim; done");
        assert_eq!(s.subject, "check-issue-claim");
        assert_eq!(bbc("npx -y @bbcsoftwarefactory/cli --help").subject, "cli");
        let s = summarize(
            "bash_background",
            &json!({ "command": "npx -y @bbcsoftwarefactory/cli recap" }),
            &Value::Null,
        );
        assert_eq!((s.title.as_str(), s.subject.as_str()), ("BBC", "recap"));
    }

    #[test]
    fn a_command_that_runs_bbc_is_a_bbc_card() {
        let bbc = |command: &str| summarize("bash", &json!({ "command": command }), &Value::Null);
        let s = bbc("cd /w/builderbot-cloud && bbc recap --lang es 2>&1 | tail -120");
        assert_eq!((s.title.as_str(), s.subject.as_str()), ("BBC", "recap"));
        assert_eq!(bbc("bbc pipeline trace --pr 991").subject, "pipeline");
        assert_eq!(bbc("(which bbc && bbc version) ; echo").subject, "version");
        assert_eq!(bbc("~/.npm/bin/bbc daily --json").subject, "daily");
        assert_eq!(bbc("bbc --help").subject, "cli");
    }

    #[test]
    fn a_path_or_word_that_only_contains_bbc_keeps_its_bash_card() {
        for command in [
            "cd ~/Project/bbc-gentle-shell && npm test",
            "cd /tmp/bbcchunks && ls",
            "echo bbc-cli",
            "rg -n bbcsoftware src",
        ] {
            assert_eq!(bbc_subcommand(command), None, "{command}");
            let s = summarize("bash", &json!({ "command": command }), &Value::Null);
            assert_eq!(s.title, "Bash", "{command}");
        }
    }

    #[test]
    fn any_other_command_keeps_its_bash_card() {
        let s = summarize(
            "bash",
            &json!({"command": "cd /w && cargo test"}),
            &Value::Null,
        );
        assert_eq!(
            (s.title.as_str(), s.subject.as_str()),
            ("Bash", "cd /w && cargo test")
        );
        assert_eq!(bbc_subcommand("cd /w && cargo test"), None);
    }

    #[test]
    fn the_bbc_headline_is_the_json_verdict_lane_or_version_else_the_first_line() {
        assert_eq!(
            bbc_headline("{\n  \"verdict\": \"allow_question\",\n  \"clauses\": []\n}").as_deref(),
            Some("verdict: allow_question")
        );
        assert_eq!(
            bbc_headline("{ \"lane\": \"standard\", \"files_changed\": 1 }").as_deref(),
            Some("lane: standard")
        );
        assert_eq!(
            bbc_headline("{ \"running\": \"3.1.0\", \"latest\": \"3.1.0\" }").as_deref(),
            Some("version: 3.1.0")
        );
        assert_eq!(
            bbc_headline("\n🛣️ Lane: 🟡 standard (1 files, 3 lines)\nmore").as_deref(),
            Some("🛣️ Lane: 🟡 standard (1 files, 3 lines)")
        );
        // Cut by `tail`/`head`: its first line, never a parse error.
        assert_eq!(bbc_headline("{\n  \"verdict\":").as_deref(), Some("{"));
        assert_eq!(bbc_headline("  \n "), None);
    }

    #[test]
    fn todo_snapshot_is_read_from_details() {
        let tasks = todo_tasks(
            &json!({"gentleTodo": {"tasks": [{"id":1,"title":"Write","status":"in_progress"}]}}),
        )
        .unwrap();
        assert_eq!(
            tasks[0],
            TodoTask {
                title: "Write".into(),
                status: "in_progress".into(),
                note: None
            }
        );
        assert!(todo_tasks(&json!({})).is_none());
    }
}
