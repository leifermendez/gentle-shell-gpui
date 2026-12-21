//! Project Factory's validated tool reports onto the delivery route. Never
//! interpret chat text, start a worker or read the host's private journal.

use crate::transcript::{Item, ToolStatus};
use serde::Deserialize;
use serde_json::Value;
use std::borrow::Cow;

mod receipts;
pub use receipts::Receipt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Lane {
    Trivial,
    Standard,
    HighRisk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[serde(skip)]
    Progress,
    /// GitHub names the next stage, not whether a worker is running it.
    #[serde(skip)]
    Published,
    Cleaned,
    Paused,
    TargetReached,
    AwaitingRunner,
    AwaitingApproval,
    AwaitingAudit,
    AwaitingDeployment,
    AwaitingEvidence,
    BudgetExhausted,
    Blocked,
    Failed,
    #[serde(rename = "DONE")]
    Done,
    #[serde(rename = "REVERTED")]
    Reverted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Pending,
    Next,
    Recorded,
    Completed,
    Waiting,
    Blocked,
    Failed,
}

#[derive(Clone, Debug)]
pub struct Phase {
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub status: Status,
    pub duration_ms: Option<u64>,
    pub receipt: Option<Receipt>,
}

// The union of the three bbc.handoff/v1 routes, in dispatch order. Never
// use the number of attempts or the revision as a position on this route.
const ROUTE: &[(&str, &str, &str)] = &[
    (
        "issue-reviewer",
        "factory.phase.issue",
        "factory.group.intake",
    ),
    ("specify", "factory.phase.specify", "factory.group.intake"),
    ("claim", "factory.phase.claim", "factory.group.claim"),
    ("risk-scout", "factory.phase.risk", "factory.group.build"),
    ("reproduce", "factory.phase.red", "factory.group.build"),
    (
        "implement",
        "factory.phase.implement",
        "factory.group.build",
    ),
    ("verify", "factory.phase.green", "factory.group.build"),
    ("quality", "factory.phase.quality", "factory.group.build"),
    ("docs", "factory.phase.docs", "factory.group.build"),
    (
        "integration",
        "factory.phase.integration",
        "factory.group.build",
    ),
    ("commit_pr", "factory.phase.pr", "factory.group.pr"),
    ("review", "factory.phase.review", "factory.group.pr"),
    (
        "residual_risk",
        "factory.phase.residual",
        "factory.group.pr",
    ),
    ("audit-ledger", "factory.phase.audit", "factory.group.pr"),
    (
        "code_owner",
        "factory.phase.code_owner",
        "factory.group.people",
    ),
    (
        "release_owner",
        "factory.phase.release_owner",
        "factory.group.people",
    ),
    (
        "verify-deploy",
        "factory.phase.deploy",
        "factory.group.deploy",
    ),
];

fn included(id: &str, lane: Lane) -> bool {
    match id {
        "risk-scout" | "residual_risk" => lane == Lane::HighRisk,
        "docs" => lane == Lane::Trivial,
        "reproduce" | "verify" => lane != Lane::Trivial,
        _ => true,
    }
}

/// Steps every lane runs. The others depend on a lane nobody has reported.
fn common(id: &str) -> bool {
    [Lane::Trivial, Lane::Standard, Lane::HighRisk]
        .into_iter()
        .all(|lane| included(id, lane))
}

/// The route as a person can read it: `known` keeps its recorded status; a
/// step that is still to come shows as pending. With no known lane that is
/// every common step and any conditional one the report already evidenced.
fn route(known: &[Phase]) -> Vec<Phase> {
    ROUTE
        .iter()
        .filter_map(|&(id, label, group)| {
            let seen = known.iter().find(|phase| phase.id == id);
            (seen.is_some() || common(id)).then(|| {
                seen.cloned().unwrap_or(Phase {
                    id,
                    label,
                    group,
                    status: Status::Pending,
                    duration_ms: None,
                    receipt: None,
                })
            })
        })
        .collect()
}

/// What a conversation about an issue can say before Factory reports: the
/// steps all lanes share, none reached. Not a run and not a prediction.
pub fn planned() -> Vec<Phase> {
    route(&[])
}

#[derive(Clone, Debug)]
pub struct Workflow {
    pub issue: String,
    pub run_id: String,
    /// Live events without a final snapshot must not be replaced by a poll.
    pub revision: Option<u64>,
    pub lane: Option<Lane>,
    pub state: State,
    pub phases: Vec<Phase>,
    pub focus: Option<usize>,
    /// Stop after this phase, not after the first approval following it.
    pub goal: Option<(&'static str, &'static str)>,
    pub tokens: Option<u64>,
    pub attempts: Option<u64>,
    pub repairs: Option<u64>,
    pub duration_ms: Option<u64>,
    pub pr: Option<String>,
    pub budget_reason: Option<&'static str>,
    pub branch: Option<String>,
    pub worktree: Option<String>,
}

fn goal(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "plan" => ("plan", "specify"),
        "pr-open" => ("pr-open", "commit_pr"),
        "reviewed" => ("reviewed", "review"),
        "pr-ready" => ("pr-ready", "audit-ledger"),
        "done" => ("done", "verify-deploy"),
        _ => return None,
    })
}

fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !matches!(s, "." | "..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn reference(s: &str) -> bool {
    let Some((repo, number)) = s.split_once('#') else {
        return false;
    };
    repo.split_once('/')
        .is_some_and(|(owner, repo)| identifier(owner) && identifier(repo))
        && number.bytes().all(|b| b.is_ascii_digit())
        && number.parse::<u64>().is_ok_and(|n| n > 0)
}

fn display(value: &Value) -> Option<String> {
    let s = value.as_str()?;
    (!s.is_empty() && s.len() <= 512 && !s.chars().any(char::is_control)).then(|| s.to_owned())
}

fn folder(value: &Value) -> Option<String> {
    let path = value.as_str()?.trim_end_matches(['/', '\\']);
    let name = path.rsplit(['/', '\\']).next()?;
    (name.len() <= 128 && !name.is_empty() && !name.chars().any(char::is_control))
        .then(|| name.to_owned())
}

/// The shell tool interleaves stderr with stdout. A progress line may
/// update this panel only for the target of an explicit, non-preview run.
fn matches_target(command: &str, issue: &str, run: &str) -> bool {
    let Some((repo, number)) = issue.split_once('#') else {
        return false;
    };
    let mut words = command.split_ascii_whitespace();
    if !matches!(words.next(), Some("bbc" | "bbc.cmd"))
        || words.next() != Some("--contract")
        || words.next() != Some("factory")
        || !matches!(words.next(), Some("run" | "retry" | "rewind"))
    {
        return false;
    }
    let (mut apply, mut progress, mut target, mut custom) = (false, false, false, None);
    while let Some(arg) = words.next() {
        match arg {
            "--apply" => apply = true,
            "--progress" => progress = true,
            "--dry-run" => return false,
            "--issue" => target = words.next().is_some_and(|s| s == number || s == issue),
            "--repo" if words.next() != Some(repo) => return false,
            "--run" => custom = words.next(),
            _ => {}
        }
    }
    apply
        && progress
        && target
        && custom.map_or_else(
            || run.strip_prefix("issue-") == Some(number),
            |id| id == run,
        )
}

impl Workflow {
    /// A report that has not named its lane lists only what it reached. Add
    /// the steps still to come for display; a known lane is already whole.
    /// A projection: it never replaces what `read` validated, so `focus`
    /// indexes `phases`, not this list.
    pub fn upcoming(&self) -> Cow<'_, [Phase]> {
        if self.lane.is_some() {
            Cow::Borrowed(&self.phases)
        } else {
            Cow::Owned(route(&self.phases))
        }
    }

    /// A receipt describes a published result, not a started dispatch.
    /// A final snapshot is authoritative even after a retry or rewind.
    pub fn read(item: &Item, prior: Option<&Self>) -> Option<Self> {
        let doc = crate::bbc::document(item)?;
        let (command, status) = match item {
            Item::Tool {
                name, args, status, ..
            } => {
                if *name == crate::bbc::SUMMARY || args["operation"] == "factory-preview" {
                    return None;
                }
                (args["command"].as_str().unwrap_or(""), *status)
            }
            Item::Custom { kind, text, .. } if kind == "gentle-jobs.notice" => {
                crate::bbc::job_factory(text)?;
                ("", ToolStatus::Done)
            }
            _ => return None,
        };
        if command
            .split_ascii_whitespace()
            .any(|arg| arg == "--dry-run")
        {
            return None;
        }
        let live = doc["schema"] == "bbc.progress/v1";
        let data = if live {
            if status != ToolStatus::Running || doc["rewind"] == "preview" {
                return None;
            }
            doc
        } else {
            if doc["schema"] != "bbc.output/v1"
                || doc["command"] != "factory"
                || !matches!(
                    (doc["status"].as_str(), doc["exit_code"].as_u64()),
                    (Some("ok"), Some(0)) | (Some("error"), Some(1..=255))
                )
            {
                return None;
            }
            &doc["data"]
        };
        let issue = data["issue"].as_str().filter(|s| reference(s))?;
        let run_id = data["run_id"].as_str().filter(|s| identifier(s))?;
        if live && !matches_target(command, issue, run_id) {
            return None;
        }
        let prior = prior.filter(|run| live && run.issue == issue && run.run_id == run_id);
        let lane = match data["lane"].as_str() {
            None | Some("unknown") => prior.and_then(|run| run.lane),
            Some(_) => Some(Lane::deserialize(&data["lane"]).ok()?),
        };
        let stage = data["stage"].as_str();
        let rewound = data["rewind"] == "rewound" || data["repair"] == "rewound";
        let state = if live && stage.is_some() && data["state"].is_null() {
            if !rewound && data["receipt"].is_null() || data["revision"].as_u64().is_none() {
                return None;
            }
            State::Progress
        } else {
            State::deserialize(&data["state"]).ok()?
        };
        let target = data["until"].as_str().and_then(goal).or_else(|| {
            command
                .split_ascii_whitespace()
                .skip_while(|arg| *arg != "--until")
                .nth(1)
                .and_then(goal)
        });
        let metrics = &data["metrics"];
        let attempts = metrics["stages"].as_array().map_or(&[][..], Vec::as_slice);
        let history = match data["stages"].as_array() {
            Some(rows) if rows.len() <= ROUTE.len() => rows.as_slice(),
            None if live => &[],
            _ => return None,
        };
        if attempts.len() > 512
            || !live && (target.is_none() || data["revision"].as_u64().is_none())
        {
            return None;
        }
        let next = if rewound {
            stage
        } else {
            data["next_stage"].as_str()
        };
        if [stage, next]
            .into_iter()
            .flatten()
            .any(|s| !ROUTE.iter().any(|r| r.0 == s) || lane.is_some_and(|l| !included(s, l)))
        {
            return None;
        }
        let mut latest = [None; ROUTE.len()];
        for attempt in attempts {
            if let Some(i) = ROUTE.iter().position(|r| attempt["stage"] == r.0) {
                // A repeat invalidates the old tail, even if an earlier
                // attempt there passed before the workflow was rewound.
                latest[i..].fill(None);
                latest[i] = Some(attempt);
            }
        }
        let mut phases = Vec::with_capacity(ROUTE.len());
        let mut active = 0;
        let mut focus = None;
        let mut past_rewind = false;
        for (i, &(id, label, group)) in ROUTE.iter().enumerate() {
            if lane.is_some_and(|l| !included(id, l)) {
                continue;
            }
            past_rewind |=
                live && (stage == Some(id) || next == Some(id) && state != State::TargetReached);
            let old = prior.and_then(|run| run.phases.iter().find(|p| p.id == id));
            let mut status = Status::Pending;
            let mut duration_ms = None;
            let in_history = history.get(active).is_some_and(|s| s == id);
            if in_history {
                active += 1;
            }
            let last = latest[i];
            // Only active stages count in a final report. The live
            // metrics snapshot has no separate active history.
            if in_history || (live && !past_rewind && last.is_some()) {
                status = match last.and_then(|a| a["status"].as_str()) {
                    Some("completed") => Status::Completed,
                    Some("blocked") => Status::Blocked,
                    Some("failed") => Status::Failed,
                    _ => Status::Recorded,
                };
                duration_ms = last.and_then(|a| a["duration_ms"].as_u64());
                focus = Some(phases.len());
            } else if live && stage == Some(id) && !rewound {
                status = Status::Recorded;
                focus = Some(phases.len());
            } else if !past_rewind
                && attempts.is_empty()
                && let Some(previous) = old
                && matches!(previous.status, Status::Completed | Status::Recorded)
            {
                status = previous.status;
                duration_ms = previous.duration_ms;
            }
            if next == Some(id) && state != State::TargetReached {
                status = match state {
                    State::AwaitingApproval
                    | State::AwaitingRunner
                    | State::AwaitingAudit
                    | State::AwaitingDeployment
                    | State::AwaitingEvidence => Status::Waiting,
                    State::Blocked | State::BudgetExhausted => Status::Blocked,
                    State::Failed => Status::Failed,
                    _ => Status::Next,
                };
                focus = Some(phases.len());
            }
            if lane.is_some() || status != Status::Pending {
                phases.push(Phase {
                    id,
                    label,
                    group,
                    status,
                    duration_ms,
                    receipt: None,
                });
            }
        }
        if active != history.len() || phases.is_empty() {
            return None;
        }
        if let Some(phase) = focus.and_then(|i| phases.get_mut(i)) {
            phase.status = match state {
                State::Failed | State::Reverted => Status::Failed,
                State::Blocked => Status::Blocked,
                State::AwaitingEvidence => Status::Waiting,
                _ => phase.status,
            };
        }
        let tree = data["worktrees"].as_array().and_then(|trees| {
            trees
                .iter()
                .rev()
                .take(50)
                .find(|tree| tree["removed_at"].is_null())
        });
        Some(Self {
            issue: issue.to_owned(),
            run_id: run_id.to_owned(),
            revision: data["revision"].as_u64().filter(|_| !live),
            lane,
            state,
            phases,
            focus,
            goal: target,
            tokens: metrics["tokens"].as_u64(),
            attempts: metrics["dispatched"].as_u64(),
            repairs: data["repairs"].as_u64(),
            duration_ms: metrics["duration_ms"].as_u64(),
            budget_reason: match data["budget"]["reason"].as_str() {
                Some("authority") => Some("factory.cut.authority"),
                Some("model_calls") => Some("factory.cut.calls"),
                Some("tokens") => Some("factory.cut.tokens"),
                _ => None,
            },
            pr: data["pr"]
                .as_str()
                .filter(|s| reference(s))
                .map(str::to_owned),
            branch: tree.and_then(|t| display(&t["branch"])),
            worktree: tree.and_then(|t| folder(&t["path"])),
        })
    }
}

#[cfg(test)]
mod tests;
