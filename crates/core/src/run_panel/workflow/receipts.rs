//! Reconcile a local Factory report with its published GitHub receipts.
//! Comments are display data only: never execute or render their free text.

use super::{Lane, Phase, ROUTE, State, Status, Workflow, included, reference};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub revision: u64,
    pub evidence: u32,
    pub replaces: Option<u64>,
    pub comment: u64,
}

struct Entry<'a> {
    receipt: Receipt,
    stage: &'a str,
    lane: Option<Lane>,
    status: Status,
    reverted: bool,
    next: Option<&'a str>,
    pr: Option<&'a str>,
}

impl<'a> Entry<'a> {
    fn parse(row: &'a Value, prefix: &str, run: &str) -> Option<Self> {
        if row["viewerDidAuthor"] != true {
            return None;
        }
        let comment = row["url"].as_str()?.strip_prefix(prefix)?.parse().ok()?;
        let body = row["body"].as_str()?;
        if body.len() > 16 * 1024 {
            return None;
        }
        let mut lines = body.lines().filter(|s| !s.is_empty());
        let marker = lines
            .next()?
            .strip_prefix("<!-- bbc.orchestrator/v1 ")?
            .strip_suffix(" -->")?;
        let (id, rest) = marker.split_once(' ')?;
        let (revision, hash) = rest.split_once(' ')?;
        if id != run || hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let revision = revision.parse::<u64>().ok().filter(|r| *r > 0)?;
        let stage = lines
            .next()?
            .strip_prefix(&format!("**BBC · {id} · {revision} · "))?
            .strip_suffix("**")?;
        let (result, rest) = lines
            .next()?
            .strip_prefix("Result `")?
            .split_once("` · Risk `")?;
        let (risk, evidence) = rest.split_once("` · Evidence ")?;
        let lane = match risk {
            "trivial" => Some(Lane::Trivial),
            "standard" => Some(Lane::Standard),
            "high-risk" => Some(Lane::HighRisk),
            "unknown" => None,
            _ => return None,
        };
        let status = match (result, stage) {
            ("DONE", "verify-deploy") | ("completed", _) => Status::Completed,
            ("REVERTED", "verify-deploy") | ("failed", _) => Status::Failed,
            ("blocked", _) => Status::Blocked,
            _ => return None,
        };
        let mut entry = Self {
            receipt: Receipt {
                revision,
                evidence: evidence.parse().ok()?,
                replaces: None,
                comment,
            },
            stage,
            lane,
            status,
            reverted: result == "REVERTED",
            next: None,
            pr: None,
        };
        for line in lines {
            if let Some(name) = line.strip_prefix("Next `") {
                entry.next = Some(name.strip_suffix('`')?);
            } else if let Some(old) = line.strip_prefix("Supersedes revision ") {
                let old = old.split_once(" · ")?.0.parse::<u64>().ok()?;
                if old >= revision {
                    return None;
                }
                entry.receipt.replaces = Some(old);
            } else if let Some(pr) = line.strip_prefix("PR ") {
                entry.pr = pr.split_whitespace().next().filter(|s| reference(s));
            }
        }
        Some(entry)
    }
}

impl Workflow {
    /// Only a complete active chain from this run can supersede the local
    /// report. A missing page or an interrupted read leaves it intact.
    pub fn with_receipts(&self, comments: &str) -> Option<Self> {
        let local = self.revision?;
        let (repo, number) = self.issue.split_once('#')?;
        let prefix = format!("https://github.com/{repo}/issues/{number}#issuecomment-");
        if comments.len() > 1024 * 1024 {
            return None;
        }
        let rows: Vec<Value> = serde_json::from_str(comments).ok()?;
        let mut entries: Vec<_> = rows
            .iter()
            .filter_map(|row| Entry::parse(row, &prefix, &self.run_id))
            .collect();
        entries.sort_unstable_by_key(|e| e.receipt.revision);
        let last = entries.last()?;
        let revision = last.receipt.revision;
        if revision < local
            || entries
                .windows(2)
                .any(|w| w[0].receipt.revision == w[1].receipt.revision)
        {
            return None;
        }
        let mut chain: Vec<&Entry<'_>> = Vec::new();
        for entry in &entries {
            if let Some(index) = chain.iter().position(|old| old.stage == entry.stage) {
                if entry.receipt.replaces != Some(chain[index].receipt.revision) {
                    return None;
                }
                chain.truncate(index);
            }
            chain.push(entry);
        }
        let lane = last.lane?;
        let mut phases: Vec<_> = ROUTE
            .iter()
            .filter(|r| included(r.0, lane))
            .map(|&(id, label, group)| Phase {
                id,
                label,
                group,
                status: Status::Pending,
                duration_ms: None,
                receipt: None,
            })
            .collect();
        for (i, row) in chain.iter().enumerate() {
            let next = phases.get(i + 1).map(|p| p.id);
            let phase = phases.get_mut(i)?;
            if row.stage != phase.id || row.lane != Some(lane) {
                return None;
            }
            if row.status == Status::Completed {
                if row.next != next {
                    return None;
                }
            } else if row.next.is_some() || i + 1 != chain.len() {
                return None;
            }
            phase.status = row.status;
            phase.receipt = Some(row.receipt);
        }
        let mut updated = self.clone();
        if revision == local {
            // The CLI knows about waits, budget cuts and measured times that
            // GitHub doesn't. Only enrich a matching snapshot at equal age.
            if self.lane != Some(lane) || self.phases.len() != phases.len() {
                return None;
            }
            for (phase, published) in updated.phases.iter_mut().zip(phases) {
                if phase.id != published.id
                    || published.receipt.is_some()
                        && matches!(phase.status, Status::Pending | Status::Next)
                {
                    return None;
                }
                phase.receipt = published.receipt;
            }
            return Some(updated);
        }
        updated.revision = Some(revision);
        updated.lane = Some(lane);
        updated.state = match last.status {
            Status::Blocked => State::Blocked,
            Status::Failed if last.reverted => State::Reverted,
            Status::Failed => State::Failed,
            _ if last.stage == "verify-deploy" => State::Done,
            _ if self.goal.is_some_and(|(_, stage)| last.stage == stage) => State::TargetReached,
            _ => State::Published,
        };
        updated.focus = Some(if updated.state == State::Published {
            phases.get_mut(chain.len())?.status = Status::Next;
            chain.len()
        } else {
            chain.len() - 1
        });
        updated.phases = phases;
        updated.pr = last.pr.map(str::to_owned);
        // Never attribute the superseded snapshot's totals to the new run.
        updated.tokens = None;
        updated.attempts = None;
        updated.repairs = None;
        updated.duration_ms = None;
        updated.budget_reason = None;
        updated.branch = None;
        updated.worktree = None;
        Some(updated)
    }
}
