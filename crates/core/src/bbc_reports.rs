//! Pure projections of BBC reports. Never copy report subtrees, arguments or free-form text.
use serde_json::{Value, json};
use std::fmt::Write;

type Text<'a> = dyn Fn(&'static str) -> String + 'a;

// Both a command allowlist and a per-command projection. Arrays contribute only their length.
fn fields(command: &str) -> Option<&'static str> {
    Some(match command {
        "factory" => {
            "issue state code stage next_stage lane revision advanced repairs \
             metrics/tokens metrics/duration_ms github missing_workers missing_roles missing_env"
        }
        "orchestrate" => "issue state code next_stage lane revision advanced",
        "check-contract" => "issue valid state stage next_stage lane revision errors",
        "check-depot-guard" | "check-worktree-guard" => "decision",
        "verify-deploy" | "ticket-report" => "verdict",
        "audit-ledger" => "verdict checked/stages violations gaps",
        "check-issue-claim" | "plan-issue-triage" => "issue verdict findings",
        "check-view" => "verdict violations",
        "tool-depot validate-catalog" => "valid tools",
        "tool-depot checkout" => "disposition",
        "tool-depot verify-ticket" => "valid",
        "tool-depot loki-runtime-logs" => "lines",
        "tool-depot clickhouse-read" => "row_count",
        "tool-depot setup" | "setup" => "configured applied initialized",
        "export-public" => "verdict files",
        "fetch-issue-attachments" => "attachments",
        "record-test-run" => "phase exit_code recorded",
        "sprites" => "status exitCode durationMs estimatedComputeUsd",
        "review-loop" => "verdict round score open_findings dry_run",
        "sweep" => "verdict dry_run",
        "sweep-github" => "issues dry_run",
        "sweep-issues" => "verdict actions",
        "validate-skills" => "verdict checked errors",
        "classify-change-lane" => "lane files_changed lines_changed required_stages",
        "pipeline" => "valid validation/valid validation/errors",
        "triage-question" => "verdict clauses",
        "triage-tool" => "recorded",
        "triage-turn" => "outcome sent",
        "validate-pr-artifact" => "verdict violations gaps",
        "bbc-install" => "verdict clients dry_run",
        "auto" => "dry_run",
        "check-changed" => "verdict checks",
        "daily" => "issues pulls",
        "error-scan" | "summarize-logs" => "severity/error severity/warn",
        "extract-diff-scope" => "scope/files",
        "list-zed-commands" => "commands",
        "measure-bigo" => "results",
        "factory-metrics" => {
            "prs summary/total/merged summary/total/retained \
             summary/total/reverted summary/total/pending gaps"
        }
        "render-manifests" => "files",
        "render-workflow" => "", // The workflow itself is not displayable metadata.
        "resolve-containers" => "containers",
        "save-counts" => "mode",
        "skills" => "version skills kind",
        "version" => "running pins",
        "watch-live" => "status windows",
        _ => return None,
    })
}

// The output contract types several codes as arbitrary strings. Only known values are safe.
#[rustfmt::skip]
const STAGES: &[&str] = &[
    "issue-reviewer", "specify", "claim", "risk-scout", "reproduce", "implement", "verify",
    "quality", "docs", "integration", "commit_pr", "review", "residual_risk", "audit-ledger",
    "code_owner", "release_owner", "verify-deploy", "plan", "build", "test", "deploy",
];

#[rustfmt::skip]
const CODES: &[&str] = &[
    "error", "paths", "contract", "initialized", "ready", "incomplete", "preview", "paused",
    "target_reached", "awaiting_runner", "awaiting_approval", "awaiting_audit", "awaiting_deployment",
    "awaiting_evidence", "budget_exhausted", "cleaned", "blocked", "failed", "DONE", "REVERTED",
    "running", "completed", "invalid", "allow", "block", "unusable", "unverified", "conforms",
    "gaps", "violations", "confirmed", "unconfirmed", "not-reproduced", "eligible", "needs-approval",
    "needs-clarification", "unavailable", "denied", "exported", "red", "green", "succeeded",
    "timed_out", "recovered", "reviewed", "already-reviewed", "budget-exhausted", "prepared",
    "needs-verifier", "pass", "fail", "planned", "ok", "ready-with-gaps", "invalid-proposal",
    "no_input", "no_question", "block_question", "block_format", "allow_question", "aborted",
    "blocked_human_gate", "unknown", "partial", "removed", "unchanged", "updated", "deadline",
    "released", "claimed", "unclaimed", "claimed-by-you", "free", "closed", "claimed-by-other",
    "contended-lost", "orphan-claim", "invalid-branch", "unrecorded-claim", "still-held",
    "duplicate-work", "stale-claim", "live", "sleuth", "historical", "skill", "agent",
    "INVALID_ARGUMENTS", "COMMAND_FAILED", "INVALID_OUTPUT", "PROCESS_ERROR", "FACTORY_ERROR",
    "ORCHESTRATION_ERROR", "UNKNOWN_STAGE", "INVALID_ISSUE", "INVALID_REPO", "INVALID_RUN",
    "INVALID_TARGET", "INVALID_RECOVERY", "REPO_REQUIRED", "REPO_MISMATCH", "NOTHING_TO_RETRY",
    "NOTHING_TO_REWIND", "DUPLICATE_OPTION", "INVALID_LANGUAGE",
];

fn item(field: &str, value: &Value, text: &Text<'_>) -> Option<(String, Value)> {
    let label = match field {
        "issue" => "bbc.report.issue",
        "stage" => "bbc.report.stage",
        "next_stage" => "bbc.report.next",
        "lane" => "bbc.report.lane",
        "revision" => "bbc.report.revision",
        "advanced" => "bbc.report.advanced",
        "repairs" => "bbc.report.repairs",
        "metrics/tokens" => "bbc.report.tokens",
        "metrics/duration_ms" | "durationMs" => "bbc.report.duration",
        "missing_workers" => "bbc.report.workers",
        "missing_roles" => "bbc.report.roles",
        "missing_env" => "bbc.report.env",
        "valid" | "validation/valid" => "bbc.report.valid",
        "configured" | "applied" | "initialized" => "bbc.report.configured",
        "exit_code" | "exitCode" => "bbc.report.exit",
        "recorded" => "bbc.report.recorded",
        "sent" => "bbc.report.sent",
        "dry_run" => "bbc.report.dry_run",
        "round" => "bbc.report.round",
        "score" => "bbc.report.score",
        "issues" => "bbc.report.issues",
        "pulls" | "prs" => "bbc.report.prs",
        "summary/total/merged" => "bbc.report.merged",
        "summary/total/retained" => "bbc.report.retained",
        "summary/total/reverted" => "bbc.report.reverted",
        "summary/total/pending" => "bbc.report.pending",
        "files" | "scope/files" | "files_changed" => "bbc.report.files",
        "lines" | "lines_changed" => "bbc.report.lines",
        "errors" | "validation/errors" | "severity/error" => "bbc.report.errors",
        "severity/warn" => "bbc.report.warnings",
        "findings" | "open_findings" => "bbc.report.findings",
        "violations" => "bbc.report.violations",
        "gaps" => "bbc.report.gaps",
        "checked" | "checks" | "checked/stages" => "bbc.report.checks",
        "version" | "running" => "bbc.report.version",
        "code" => "bbc.report.error",
        "state" | "status" | "decision" | "verdict" | "disposition" | "phase" | "outcome"
        | "mode" | "kind" => "bbc.report.status",
        "github" => return Some(("GitHub".into(), flag(value, text)?)),
        "estimatedComputeUsd" => {
            return (value.as_f64()? >= 0.0).then(|| ("USD".into(), value.clone()));
        }
        _ => "bbc.report.items",
    };
    let result = match field {
        "issue" => {
            let n = value
                .as_u64()
                .or_else(|| value.as_str()?.rsplit('#').next()?.parse().ok())?;
            format!("#{n}").into()
        }
        "version" | "running" => {
            let v = value.as_str()?.trim_start_matches('v');
            if v.len() > 24
                || v.split('.').count() != 3
                || !v.split('.').all(|p| p.parse::<u32>().is_ok())
            {
                return None;
            }
            v.into()
        }
        "stage" | "next_stage" => STAGES.contains(&value.as_str()?).then(|| value.clone())?,
        "lane" => ["trivial", "standard", "high-risk", "unknown"]
            .contains(&value.as_str()?)
            .then(|| value.clone())?,
        "state" | "status" | "decision" | "verdict" | "disposition" | "phase" | "outcome"
        | "mode" | "kind" | "code" => CODES.contains(&value.as_str()?).then(|| value.clone())?,
        _ if value.is_boolean() => flag(value, text)?,
        _ if value.is_array() => value.as_array()?.len().into(),
        _ => value.as_u64()?.into(),
    };
    Some((text(label), result))
}

fn flag(value: &Value, text: &Text<'_>) -> Option<Value> {
    let key = if value.as_bool()? {
        "bbc.report.yes"
    } else {
        "bbc.report.no"
    };
    Some(text(key).into())
}

fn attempts(metrics: &Value, text: &Text<'_>, blocks: &mut Vec<Value>) {
    if let (Some(n), Some(max)) = (metrics["blocked"].as_u64(), metrics["dispatched"].as_u64())
        && max > 0
        && n <= max
    {
        let label = text("bbc.report.blocked");
        blocks.push(json!({"type":"progress","label":label,"value":n,"max":max,
            "fallback":format!("{label}: {n}/{max}")}));
    }
    let Some(stages) = metrics["stages"].as_array() else {
        return;
    };
    let mut rows = Vec::new();
    for row in &stages[stages.len().saturating_sub(50)..] {
        let Some(stage) = row["stage"].as_str().filter(|s| STAGES.contains(s)) else {
            continue;
        };
        let status = row["status"]
            .as_str()
            .filter(|s| matches!(*s, "completed" | "blocked" | "failed"));
        rows.push(
            json!({"stage":stage,"status":status,"duration":row["duration_ms"].as_u64(),
            "tokens":row["tokens"].as_u64()}),
        );
    }
    if !rows.is_empty() {
        let stage = text("bbc.report.stage");
        let mut table = json!({"type":"table","fallback":format!("{stage}: {}", stages.len()),
            "columns":[{"key":"stage","label":stage},{"key":"status","label":text("bbc.report.status")},
                {"key":"duration","kind":"number","label":text("bbc.report.duration")},
                {"key":"tokens","kind":"number","label":text("bbc.report.tokens")}]});
        table["rows"] = Value::Array(rows);
        blocks.push(table);
    }
}

pub(crate) fn view(input: &Value, text: &dyn Fn(&'static str) -> String) -> Option<Value> {
    let progress = match input["schema"].as_str()? {
        "bbc.progress/v1" => true,
        "bbc.output/v1" => false,
        _ => return None,
    };
    let (command, data, exit) = if progress {
        input["run_id"].as_str().filter(|id| !id.is_empty())?;
        input.get("issue")?;
        ("factory", input, 0)
    } else {
        let exit = input["exit_code"].as_u64()?;
        match (input["status"].as_str()?, exit) {
            ("ok", 0) if input["data"].is_object() && input["error"].is_null() => {}
            ("error" | "failed", 1..=255) => {}
            _ => return None,
        }
        (
            input["command"].as_str().unwrap_or_default(),
            &input["data"],
            exit,
        )
    };
    let (command, projection) = match (progress, fields(command)) {
        (true, _) => (
            command,
            "issue state stage next_stage revision advanced repairs metrics/tokens metrics/duration_ms",
        ),
        (_, Some(projection)) => (command, projection),
        (_, None) if exit > 0 => ("bbc", ""),
        _ => return None,
    };
    let title = if progress {
        format!("bbc factory · {}", text("bbc.report.progress"))
    } else if command == "bbc" {
        "bbc".into()
    } else {
        format!("bbc {command}")
    };
    let mut blocks = Vec::new();
    if exit > 0 {
        let error = input["error"]["code"]
            .as_str()
            .filter(|c| {
                matches!(
                    *c,
                    "INVALID_ARGUMENTS" | "COMMAND_FAILED" | "INVALID_OUTPUT" | "PROCESS_ERROR"
                )
            })
            .map_or_else(|| text("bbc.report.error"), String::from);
        let message = format!("{error} · {}: {exit}", text("bbc.report.exit"));
        blocks.push(json!({"type":"callout","tone":"danger","text":message,"fallback":message}));
    }
    let mut items = Vec::new();
    let mut fallback = String::new();
    for key in projection.split_ascii_whitespace() {
        let value = key.split('/').fold(data, |v, k| &v[k]);
        let Some((label, value)) = item(key, value, text) else {
            continue;
        };
        if !fallback.is_empty() {
            fallback.push_str(" · ");
        }
        let _ = write!(fallback, "{label}: ");
        if let Some(s) = value.as_str() {
            fallback.push_str(s);
        } else {
            let _ = write!(fallback, "{value}");
        }
        let mut entry = json!({});
        entry["label"] = label.into();
        entry["value"] = value;
        items.push(entry);
    }
    if !items.is_empty() {
        let mut stats = json!({"type":"stats","fallback":fallback});
        stats["items"] = Value::Array(items);
        blocks.push(stats);
    }
    if command == "factory" {
        attempts(&data["metrics"], text, &mut blocks);
    }
    if blocks.is_empty() {
        let summary = if progress {
            title.clone()
        } else {
            format!("{}: 0", text("bbc.report.exit"))
        };
        blocks.push(json!({"type":"header","text":summary,"fallback":summary}));
    }
    let locale = text("bbc.report.locale");
    let locale = match locale.as_str() {
        "es" => "es",
        "pt" => "pt",
        _ => "en",
    };
    let mut result = json!({"schema":"bbc.view/v1","command":command.replace(' ', "-"),
        "locale":locale,"title":title,"actions":[]});
    result["blocks"] = Value::Array(blocks);
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(key: &'static str) -> String {
        match key {
            "bbc.report.locale" => "es".into(),
            "bbc.report.next" => "Siguiente".into(),
            _ => key.into(),
        }
    }

    fn report(command: &str, data: Value) -> Value {
        json!({"schema":"bbc.output/v1","command":command,"status":"ok",
            "data":data,"exit_code":0,"error":null})
    }

    #[test]
    fn progress_keeps_partial_counts_and_next_stage_without_inventing_a_total() {
        let output = view(
            &json!({"schema":"bbc.progress/v1","issue":"private/repo#42","run_id":"private",
                "stage":"implement","revision":3,"advanced":0,"repairs":1,"next_stage":"verify"}),
            &text,
        )
        .unwrap();
        assert_eq!(output["locale"], "es");
        assert_eq!(output["blocks"].as_array().unwrap().len(), 1);
        let summary = output["blocks"][0]["fallback"].as_str().unwrap();
        for fact in [
            "#42",
            "implement",
            "Siguiente: verify",
            "advanced: 0",
            "repairs: 1",
        ] {
            assert!(summary.contains(fact));
        }
        assert!(!output.to_string().contains("private"));
    }

    #[test]
    fn nonzero_exit_keeps_the_receipt_without_exposing_provider_output() {
        for status in ["error", "failed"] {
            let input = json!({"schema":"bbc.output/v1","command":"sprites","status":status,
                "exit_code":1,"error":{"code":"COMMAND_FAILED"},"data":{"jobId":"private",
                "branch":"private","logs":"private","exitCode":17,"durationMs":700,
                "status":"failed","estimatedComputeUsd":0.12,"recovered":false}});
            let output = view(&input, &text).unwrap();
            assert_eq!(output["blocks"][0]["tone"], "danger");
            assert!(
                output["blocks"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains("COMMAND_FAILED")
            );
            let summary = output["blocks"][1]["fallback"].as_str().unwrap();
            for fact in ["failed", "17", "700", "0.12"] {
                assert!(summary.contains(fact));
            }
            assert!(!output.to_string().contains("private"));
        }
    }

    #[test]
    fn factory_attempts_show_the_latest_fifty_and_only_declared_cells() {
        let stages: Vec<_> = (0..55)
            .map(|i| {
                json!({"stage":"verify","tokens":i,"duration_ms":42,"status":"completed",
                "model":"private"})
            })
            .collect();
        let input = report(
            "factory",
            json!({"state":"DONE","metrics":{
            "blocked":2,"dispatched":55,"stages":stages},"worktrees":[{"path":"private"}]}),
        );
        let output = view(&input, &text).unwrap();
        let blocks = &output["blocks"];
        assert_eq!(blocks[1]["max"], 55);
        let rows = blocks[2]["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 50);
        assert_eq!(rows[0]["tokens"], 5);
        for row in rows {
            for column in blocks[2]["columns"].as_array().unwrap() {
                assert!(row.get(column["key"].as_str().unwrap()).is_some());
            }
        }
        assert!(!output.to_string().contains("private"));
    }

    #[test]
    fn command_specific_fields_never_forward_raw_values_or_actions() {
        for (command, data, expected) in [
            (
                "factory",
                json!({"state":"incomplete","missing_env":["private"]}),
                "env: 1",
            ),
            (
                "factory-metrics",
                json!({"summary":{"total":{"merged":8}}}),
                "merged: 8",
            ),
            (
                "audit-ledger",
                json!({"violations":[{"detail":"private"}]}),
                "violations: 1",
            ),
            (
                "record-test-run",
                json!({"phase":"red","command":"private"}),
                "red",
            ),
            (
                "review-loop",
                json!({"score":4,"verdict":"private"}),
                "score: 4",
            ),
            (
                "triage-question",
                json!({"clauses":["private"]}),
                "items: 1",
            ),
            (
                "tool-depot clickhouse-read",
                json!({"rows":["private"],"row_count":9}),
                "items: 9",
            ),
        ] {
            let output = view(&report(command, data), &text).unwrap();
            assert_eq!(output["actions"], json!([]));
            assert!(!output["command"].as_str().unwrap().contains(' '));
            assert!(!output.to_string().contains("private"));
            assert!(
                output["blocks"][0]["fallback"]
                    .as_str()
                    .unwrap()
                    .contains(expected)
            );
        }
    }

    #[test]
    fn unknown_commands_cannot_claim_success_or_leak_arguments() {
        assert!(view(&report("private --args", json!({})), &text).is_none());
        let input = json!({"schema":"bbc.output/v1","command":null,"status":"error",
            "exit_code":2,"data":null,"error":{"code":"INVALID_ARGUMENTS"}});
        let output = view(&input, &text).unwrap();
        assert_eq!(output["blocks"][0]["tone"], "danger");
        assert!(output.to_string().contains("INVALID_ARGUMENTS"));
        assert!(view(&output, &text).is_none());
    }
}
