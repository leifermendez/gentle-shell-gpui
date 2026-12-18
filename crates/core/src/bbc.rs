//! Bounded, inert presentation data for BBC Skills. Only Pi tool metadata
//! carries cards; a JSON example in an answer or terminal is ordinary text.

use crate::transcript::Item;
use serde_json::Value;

pub const TOOL: &str = "bbc_view";
pub const SUMMARY: &str = "bbc_summary";
const LIMIT: usize = 64 * 1024;

/// Cheap discriminator used by transcript folding, before a row is visible.
pub fn document(item: &Item) -> Option<&Value> {
    let (details, allowed) = match item {
        Item::Tool {
            name,
            details,
            images,
            ..
        } => (
            details,
            images.is_empty()
                && matches!(
                    name.as_str(),
                    TOOL | SUMMARY | "bash" | "powershell" | "bash_background"
                ),
        ),
        // A background Factory job reports its contract in the exit notice,
        // not in the short "started" tool result.
        Item::Custom { kind, details, .. } => (details, kind == "gentle-jobs.notice"),
        _ => return None,
    };
    if !allowed {
        return None;
    }
    let doc = details.get("bbc")?;
    let schema = doc.get("schema")?.as_str()?;
    (schema.starts_with("bbc.view/v") || matches!(schema, "bbc.output/v1" | "bbc.progress/v1"))
        .then_some(doc)
}

/// The final Factory contract quoted in a background-job exit notice.
/// The command must be an explicit apply run. The log path is never opened.
pub fn job_factory(notice: &str) -> Option<Value> {
    if notice.len() > LIMIT {
        return None;
    }
    let command = notice
        .lines()
        .find_map(|line| line.strip_prefix("Command:"))?;
    explicit_factory_apply(command).then(|| envelope(notice))?
}

fn explicit_factory_apply(command: &str) -> bool {
    let words: Vec<&str> = command.split_whitespace().collect();
    let Some(start) = words
        .iter()
        .position(|word| matches!(*word, "bbc" | "bbc.cmd"))
    else {
        return false;
    };
    let rest = &words[start..];
    if rest.len() < 4
        || rest[1] != "--contract"
        || rest[2] != "factory"
        || !matches!(rest[3], "run" | "retry" | "rewind")
    {
        return false;
    }
    let mut apply = false;
    let mut progress = false;
    for word in &rest[4..] {
        match *word {
            "--dry-run" => return false,
            "--apply" => apply = true,
            "--progress" => progress = true,
            _ => {}
        }
    }
    apply && progress
}

fn envelope(notice: &str) -> Option<Value> {
    notice.lines().rev().find_map(|line| {
        let line = line.trim();
        if line.len() > LIMIT || !line.starts_with('{') {
            return None;
        }
        let doc: Value = serde_json::from_str(line).ok()?;
        (doc["schema"] == "bbc.output/v1"
            && doc["command"] == "factory"
            && doc["data"]["issue"].is_string()
            && doc["data"]["run_id"].is_string())
        .then_some(doc)
    })
}

/// Pi's shell streams stdout and stderr together. Only take a complete
/// progress event from an explicit Factory run; never infer one from prose.
pub fn shell_progress(command: &str, partial: &str) -> Option<Value> {
    let mut args = command.split_ascii_whitespace();
    if !matches!(args.next(), Some("bbc" | "bbc.cmd"))
        || args.next() != Some("--contract")
        || args.next() != Some("factory")
        || !matches!(args.next(), Some("run" | "retry" | "rewind"))
        || !args.any(|a| a == "--progress")
        || !command
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" \t./:=+_-".contains(&b))
    {
        return None;
    }
    let line = partial.rsplit_once('\n')?.0.lines().next_back()?;
    if line.len() > LIMIT || !line.starts_with('{') {
        return None;
    }
    let mut row: Value = serde_json::from_str(line).ok()?;
    if row.get("schema").is_some()
        || !row["issue"].is_string()
        || !row["run_id"].is_string()
        || !(row["stage"].is_string() || row["state"].is_string())
    {
        return None;
    }
    row["schema"] = "bbc.progress/v1".into();
    Some(serde_json::json!({"bbc":row}))
}

#[derive(Debug)]
pub struct Card {
    pub title: String,
    pub command: String,
    pub context: String,
    pub blocks: Vec<Block>,
    pub actions: Vec<Action>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Success,
    Warning,
    Danger,
    Info,
    Muted,
}

fn tone(v: &Value) -> Tone {
    match v["tone"].as_str() {
        Some("success") => Tone::Success,
        Some("warning") => Tone::Warning,
        Some("danger") => Tone::Danger,
        Some("info") => Tone::Info,
        Some("muted") => Tone::Muted,
        _ => Tone::Normal,
    }
}

#[derive(Debug)]
pub struct Cell {
    pub text: String,
    pub tone: Tone,
    pub link: Option<String>,
}

#[derive(Debug)]
pub enum Block {
    Header(String, String),
    Stats(Vec<(String, Cell)>),
    Table {
        columns: Vec<String>,
        rows: Vec<Vec<Cell>>,
    },
    List(Vec<(String, Cell)>),
    Callout(String, Cell),
    Issue(Cell, String),
    Progress {
        label: String,
        count: String,
        fraction: f32,
    },
    Code(String, String),
    Plain(String),
}

/// No command string survives parsing. A choice can only prepare a message.
#[derive(Debug)]
pub enum Action {
    Link {
        label: String,
        url: String,
    },
    Reply {
        question: String,
        options: Vec<String>,
        danger: bool,
    },
}

fn string(v: &Value) -> Option<&str> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty())
}

fn label(v: &Value) -> Option<String> {
    let s = string(v)?;
    (s.len() <= 800 && !s.chars().any(char::is_control)).then(|| s.to_owned())
}

fn url(v: &Value) -> Option<String> {
    let raw = string(v)?;
    let host = raw
        .strip_prefix("https://")?
        .split(['/', '?', '#'])
        .next()?;
    (raw.len() <= 2048
        && !raw.contains(['\\', '@'])
        && !raw.chars().any(|c| c.is_whitespace() || c.is_control())
        && host.contains('.')
        && host
            .split('.')
            .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        && host
            .rsplit('.')
            .next()?
            .bytes()
            .all(|b| b.is_ascii_alphabetic()))
    .then(|| raw.to_owned())
}

fn issue(v: &Value) -> Option<Cell> {
    Some(Cell {
        text: format!("#{}  {}", v["number"].as_u64()?, label(&v["title"])?),
        link: url(&v["url"]),
        tone: Tone::Normal,
    })
}

fn strings(v: &Value) -> Option<String> {
    Some(
        v.as_array()?
            .iter()
            .map(string)
            .collect::<Option<Vec<_>>>()?
            .join(" · "),
    )
}

fn cell(v: &Value, kind: &str) -> Option<Cell> {
    let text = match v {
        Value::Null => "—".into(),
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Array(_) if kind == "tags" => strings(v)?,
        Value::Object(_) if kind == "issue-ref" => return issue(v),
        Value::Object(_) if kind == "status" => label(&v["text"])?,
        _ => return None,
    };
    Some(Cell {
        text,
        tone: tone(v),
        link: None,
    })
}

fn rows(v: &Value, max: usize) -> Option<&[Value]> {
    let array = v.as_array()?;
    (array.len() <= max).then_some(array)
}

fn block(v: &Value) -> Option<Block> {
    let title = || label(&v["title"]).unwrap_or_default();
    let items = || rows(&v["items"], 100);
    Some(match v["type"].as_str()? {
        "header" => Block::Header(
            label(&v["text"])?,
            label(&v["subtitle"]).unwrap_or_default(),
        ),
        "stats" => Block::Stats(
            items()?
                .iter()
                .map(|i| {
                    let mut value = cell(&i["value"], "text")?;
                    value.tone = tone(i);
                    Some((label(&i["label"])?, value))
                })
                .collect::<Option<_>>()?,
        ),
        "table" => {
            let cols = rows(&v["columns"], 16)?;
            if cols.is_empty() {
                return None;
            }
            let columns = cols
                .iter()
                .map(|c| label(&c["label"]))
                .collect::<Option<_>>()?;
            let rows = rows(&v["rows"], 50)?
                .iter()
                .map(|r| {
                    cols.iter()
                        .map(|c| {
                            cell(
                                r.get(string(&c["key"])?)?,
                                c["kind"].as_str().unwrap_or("text"),
                            )
                        })
                        .collect::<Option<Vec<_>>>()
                })
                .collect::<Option<_>>()?;
            Block::Table { columns, rows }
        }
        "list" | "timeline" => Block::List(
            items()?
                .iter()
                .map(|i| {
                    let mut value = cell(&i["text"], "text")?;
                    value.tone = tone(i);
                    let prefix = if let Some(at) = string(&i["at"]) {
                        at.replace('T', " ").replace('Z', " UTC")
                    } else if let Some(reference) = issue(&i["ref"]) {
                        value.link = reference.link;
                        reference.text
                    } else {
                        "•".into()
                    };
                    Some((prefix, value))
                })
                .collect::<Option<_>>()?,
        ),
        "callout" => Block::Callout(
            title(),
            Cell {
                text: string(&v["text"])?.to_owned(),
                tone: tone(v),
                link: None,
            },
        ),
        "issue-card" => {
            let mut meta = Vec::new();
            if let Some(s) = label(&v["state"]) {
                meta.push(s);
            }
            if let Some(s) = label(&v["assignee"]) {
                meta.push(s);
            }
            if let Some(s) = strings(&v["labels"]) {
                meta.push(s);
            }
            Block::Issue(issue(v)?, meta.join(" · "))
        }
        "progress" => {
            let (n, max) = (v["value"].as_f64()?, v["max"].as_f64()?);
            if max <= 0. || !(0. ..=max).contains(&n) {
                return None;
            }
            Block::Progress {
                label: label(&v["label"])?,
                count: format!("{n}/{max}"),
                fraction: (n / max) as f32,
            }
        }
        "code" => Block::Code(
            label(&v["language"]).unwrap_or_default(),
            v["text"].as_str()?.into(),
        ),
        _ => return None,
    })
}

fn action(v: &Value) -> Option<Action> {
    let question = label(&v["label"])?;
    let danger = v["danger"] == true;
    match v["kind"].as_str()? {
        "link" if !danger => Some(Action::Link {
            label: question,
            url: url(&v["url"])?,
        }),
        "choice" if !danger => {
            let options = rows(&v["options"], 12)?
                .iter()
                .map(|o| label(&o["label"]))
                .collect::<Option<Vec<_>>>()?;
            (!options.is_empty()).then_some(Action::Reply {
                question,
                options,
                danger,
            })
        }
        "confirm" => Some(Action::Reply {
            question,
            options: vec![],
            danger,
        }),
        _ => None,
    }
}

/// Check the serialized byte budget without allocating another copy of a
/// potentially very large session record.
struct Budget(usize);
impl std::io::Write for Budget {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or(std::io::ErrorKind::InvalidData)?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub fn parse(input: &Value, text: &dyn Fn(&'static str) -> String) -> Option<Card> {
    serde_json::to_writer(Budget(LIMIT), input).ok()?;
    let converted;
    let doc = if input["schema"].as_str()?.starts_with("bbc.view/v") {
        input
    } else {
        converted = crate::bbc_reports::view(input, text)?;
        &converted
    };
    let supported = doc["schema"] == "bbc.view/v1";
    let title = label(&doc["title"])?;
    let command = label(&doc["command"])?;
    if title.chars().count() > 80
        || command.len() > 64
        || !command
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return None;
    }
    let blocks = rows(&doc["blocks"], 64)?;
    if blocks.is_empty() {
        return None;
    }
    let blocks: Vec<_> = blocks
        .iter()
        .map(|v| {
            let fallback = string(&v["fallback"])?;
            Some(
                if supported { block(v) } else { None }
                    .unwrap_or_else(|| Block::Plain(fallback.into())),
            )
        })
        .collect::<Option<_>>()?;
    let context = doc["context"]
        .as_object()
        .into_iter()
        .flat_map(|o| o.values())
        .filter_map(label)
        .take(6)
        .collect::<Vec<_>>()
        .join(" · ");
    let mut ids = std::collections::HashSet::new();
    let actions = if supported && !blocks.iter().any(|b| matches!(b, Block::Plain(_))) {
        rows(&doc["actions"], 12)?
            .iter()
            .filter(|a| string(&a["id"]).is_some_and(|id| ids.insert(id)))
            .filter_map(action)
            .collect()
    } else {
        vec![]
    };
    Some(Card {
        title,
        command,
        context,
        blocks,
        actions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> Value {
        json!({"schema":"bbc.view/v1","command":"daily","locale":"es","title":"Daily",
            "blocks":[{"type":"stats","items":[{"label":"PR","value":3}],"fallback":"3 PR"},
            {"type":"table","columns":[{"key":"pr","label":"PR","kind":"issue-ref"}],
            "rows":[{"pr":{"number":12,"title":"Fix","url":"https://github.com/a/b/pull/12"}}],"fallback":"Fix"}],
            "actions":[{"id":"yes","kind":"confirm","command":"bbc sweep apply","danger":true,"label":"Apply?"},
            {"id":"bad","kind":"link","url":"file:///private","label":"Open"}]})
    }

    #[test]
    fn table_links_are_web_only_and_commands_never_reach_the_ui() {
        let card = parse(&fixture(), &|_| unreachable!()).unwrap();
        let Block::Table { rows, .. } = &card.blocks[1] else {
            panic!()
        };
        assert_eq!(
            rows[0][0].link.as_deref(),
            Some("https://github.com/a/b/pull/12")
        );
        assert!(matches!(
            card.actions.as_slice(),
            [Action::Reply { danger: true, .. }]
        ));
        assert!(!format!("{card:?}").contains("sweep apply"));
    }

    #[test]
    fn future_versions_and_large_tables_degrade_to_inert_text() {
        let mut doc = fixture();
        doc["blocks"][1]["rows"] = json!(vec![json!({}); 51]);
        let card = parse(&doc, &|_| unreachable!()).unwrap();
        assert!(matches!(&card.blocks[1], Block::Plain(s) if s == "Fix"));
        doc["schema"] = json!("bbc.view/v2");
        let card = parse(&doc, &|_| unreachable!()).unwrap();
        assert!(
            card.actions.is_empty() && card.blocks.iter().all(|b| matches!(b, Block::Plain(_)))
        );
        doc["blocks"][0]["fallback"] = json!("x".repeat(LIMIT));
        assert!(parse(&doc, &|_| unreachable!()).is_none());
    }

    #[test]
    fn progress_is_replaced_in_place_and_the_final_card_survives_reload() {
        use crate::transcript::{Transcript, step_open_by_default, steps::groupable};
        let mut transcript = Transcript::default();
        transcript.apply(&json!({"type":"tool_execution_start","toolCallId":"a","toolName":TOOL}));
        for n in [1, 2] {
            transcript.apply(&json!({"type":"tool_execution_update","toolCallId":"a",
                "partialResult":{"details":{"bbc":{"schema":"bbc.progress/v1","issue":"a/b#1",
                "run_id":"issue-1","advanced":n,"state":"running"}}}}));
            assert_eq!(document(&transcript.items[0]).unwrap()["advanced"], n);
        }
        let result = json!({"role":"toolResult","toolCallId":"a","details":{"bbc":fixture()}});
        transcript.apply(&json!({"type":"tool_execution_end","toolCallId":"a","result":result}));
        assert_eq!(transcript.items.len(), 1);
        let check = |item: &Item| {
            assert_eq!(document(item), Some(&fixture()));
            assert_eq!(step_open_by_default(item), None);
            assert!(!groupable(item));
        };
        check(&transcript.items[0]);
        transcript.load_messages(&[
            json!({"role":"assistant","content":[{"type":"toolCall","id":"a","name":TOOL}]}),
            result,
        ]);
        check(transcript.items.last().unwrap());
    }

    #[test]
    fn shell_progress_requires_an_explicit_run_and_a_complete_event() {
        let command = "bbc --contract factory run --issue 7 --progress";
        let event = "{\"issue\":\"a/b#7\",\"run_id\":\"issue-7\",\"stage\":\"verify\"}\n";
        assert!(shell_progress("echo bbc", event).is_none());
        assert!(shell_progress(command, event.trim()).is_none());
        assert!(shell_progress(&format!("{command} | cat"), event).is_none());
        let details = shell_progress(command, event).unwrap();
        let card = parse(&details["bbc"], &str::to_owned).unwrap();
        assert!(
            matches!(&card.blocks[0], Block::Stats(items) if items.iter().any(|(_,v)| v.text == "verify"))
        );
    }

    /// Feed an array of upstream *.view.json documents on stdin with
    /// --ignored --nocapture when refreshing the bundled CLI. No network in CI.
    #[test]
    #[ignore = "requires upstream view fixtures on stdin"]
    fn upstream_bbc_views() {
        let docs: Vec<Value> = serde_json::from_reader(std::io::stdin().lock()).unwrap();
        assert!(!docs.is_empty());
        for doc in &docs {
            let card = parse(doc, &str::to_owned).expect("upstream view");
            assert!(
                card.blocks.iter().all(|b| !matches!(b, Block::Plain(_))),
                "{}",
                card.title
            );
            assert_eq!(
                card.actions.len(),
                doc["actions"].as_array().unwrap().len(),
                "{}",
                card.title
            );
        }
        println!("{} upstream views rendered without fallback", docs.len());
    }
}
