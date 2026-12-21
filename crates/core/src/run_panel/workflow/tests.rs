//! Contract examples for restored reports and transient progress from Pi.

use super::*;
use serde_json::json;

fn report(data: Value) -> Item {
    let error = data["state"] == "blocked" || data["state"] == "failed";
    Item::Tool {
        name: "bash".into(),
        args: json!({"command":"bbc --contract factory run --issue 8 --progress --apply"}),
        status: if error {
            ToolStatus::Failed
        } else {
            ToolStatus::Done
        },
        details: json!({"bbc":{"schema":"bbc.output/v1","command":"factory",
            "status":if error {"error"} else {"ok"}, "exit_code":u8::from(error),"data":data}}),
        images: vec![],
        output: String::new(),
        call_id: "a".into(),
        duration_ms: None,
    }
}

fn paused() -> Value {
    json!({"issue":"org/project#8","run_id":"issue-8","revision":8,
        "until":"pr-ready","state":"paused","next_stage":"implement","lane":"standard",
        "stages":["issue-reviewer","specify","claim","reproduce"],
        "metrics":{"stages":[{"stage":"reproduce","status":"failed","duration_ms":900},
            {"stage":"implement","status":"failed"},{"stage":"reproduce","status":"completed","duration_ms":20}],
            "dispatched":6,"tokens":350,"duration_ms":1450},
        "worktrees":[{"path":"C:\\private\\checkout","branch":"feature/8"}]})
}

fn progress(row: Value) -> Item {
    let mut item = report(Value::Null);
    if let Item::Tool {
        details,
        status,
        args,
        ..
    } = &mut item
    {
        *status = ToolStatus::Running;
        *details =
            crate::bbc::shell_progress(args["command"].as_str().unwrap(), &format!("{row}\n"))
                .unwrap();
    }
    item
}

fn published(revision: u64, stage: &str, count: u32, next: &str) -> Value {
    let digest = "a".repeat(64);
    let result = if next.is_empty() {
        "Result `blocked` · Risk `unknown` · Evidence 0".to_string()
    } else {
        format!("Result `completed` · Risk `high-risk` · Evidence {count}\n\nNext `{next}`")
    };
    let replaced = if revision == 2 {
        "\n\nSupersedes revision 1 · receipt 1"
    } else {
        ""
    };
    json!({
        "viewerDidAuthor": true,
        "url": format!("https://github.com/org/project/issues/8#issuecomment-{revision}"),
        "body": format!("<!-- bbc.orchestrator/v1 issue-8 {revision} {digest} -->\n\n**BBC · issue-8 · {revision} · {stage}**\n\n{result}{replaced}")
    })
}

#[test]
fn published_retry_supersedes_the_block_not_the_stage_number() {
    let local = Workflow::read(
        &report(json!({
            "issue":"org/project#8","run_id":"issue-8","revision":1,"until":"pr-ready",
            "state":"blocked","lane":"unknown","stages":["issue-reviewer"],
            "metrics":{"tokens":0,"dispatched":1,"duration_ms":397}
        })),
        None,
    )
    .unwrap();
    let mut rows = vec![
        json!({"body":"Daily follow-up"}),
        published(1, "issue-reviewer", 0, ""),
        published(2, "issue-reviewer", 5, "specify"),
        published(3, "specify", 8, "claim"),
        published(4, "claim", 4, "risk-scout"),
        published(5, "risk-scout", 11, "reproduce"),
    ];
    let project =
        |run: &Workflow, rows: &[Value]| run.with_receipts(&serde_json::to_string(rows).unwrap());
    let run = project(&local, &rows).unwrap();
    assert_eq!(run.revision, Some(5));
    assert_eq!(run.state, State::Published);
    assert_eq!(run.lane, Some(Lane::HighRisk));
    assert_eq!(run.phases.len(), 16);
    assert_eq!(run.phases[0].receipt.unwrap().replaces, Some(1));
    assert_eq!(
        run.phases
            .iter()
            .filter_map(|p| p.receipt.map(|r| r.evidence))
            .collect::<Vec<_>>(),
        [5, 8, 4, 11]
    );
    assert_eq!(run.phases[run.focus.unwrap()].id, "reproduce");
    assert_eq!(run.phases[4].status, Status::Next);
    assert_eq!(run.duration_ms, None);
    assert!(project(&run, &rows[..5]).is_none(), "older read");
    rows[3]["viewerDidAuthor"] = json!(false);
    assert!(
        project(&local, &rows).is_none(),
        "untrusted author leaves a gap"
    );
    rows[3] = published(3, "specify", 8, "claim");
    rows[3]["url"] = json!("https://github.com/org/project/issues/9#issuecomment-3");
    assert!(project(&local, &rows).is_none(), "different issue");
    rows[3] = published(3, "specify", 8, "claim");
    rows[3]["body"] = json!(
        rows[3]["body"]
            .as_str()
            .unwrap()
            .replace("issue-8", "other-run")
    );
    assert!(project(&local, &rows).is_none(), "different run");
}

#[test]
fn equal_receipts_keep_local_waits_and_rewinds_clear_published_evidence() {
    let local = Workflow::read(
        &report(json!({
            "issue":"org/project#8","run_id":"issue-8","revision":3,"until":"pr-ready",
            "state":"awaiting_runner","lane":"high-risk","stages":["issue-reviewer","specify"],
            "next_stage":"claim","metrics":{"tokens":90,"dispatched":3}
        })),
        None,
    )
    .unwrap();
    let mut rows = vec![
        published(2, "issue-reviewer", 5, "specify"),
        published(3, "specify", 8, "claim"),
    ];
    let run = local.with_receipts(&json!(rows).to_string()).unwrap();
    assert_eq!(run.state, State::AwaitingRunner);
    assert_eq!(run.tokens, Some(90));
    assert_eq!(run.phases[1].receipt.unwrap().evidence, 8);
    let mut retry = published(4, "issue-reviewer", 10, "specify");
    assert!(
        run.with_receipts(&json!([rows[0], rows[1], retry]).to_string())
            .is_none()
    );
    retry["body"] = json!(format!(
        "{}\n\nSupersedes revision 2 · receipt 2",
        retry["body"].as_str().unwrap()
    ));
    rows.push(retry);
    let run = run.with_receipts(&json!(rows).to_string()).unwrap();
    assert_eq!(run.phases[1].status, Status::Next);
    assert!(run.phases[1].receipt.is_none());
}

#[test]
fn route_position_ignores_superseded_attempts_and_revision() {
    let run = Workflow::read(&report(paused()), None).unwrap();
    assert_eq!(run.phases.len(), 14);
    assert_eq!(run.focus, Some(4));
    assert_eq!(run.phases[3].status, Status::Completed);
    assert_eq!(run.phases[3].duration_ms, Some(20));
    assert_eq!(run.phases[4].status, Status::Next);
    assert_eq!(run.phases[4].duration_ms, None);
    assert_eq!(run.attempts, Some(6));
    assert_eq!(run.worktree.as_deref(), Some("checkout"));
    assert_eq!(run.goal, Some(("pr-ready", "audit-ledger")));
}

#[test]
fn lane_selects_the_actual_build_and_review_gates() {
    for (lane, count, index) in [("trivial", 13, 3), ("high-risk", 16, 5)] {
        let mut data = paused();
        data["lane"] = json!(lane);
        data["stages"] = if lane == "trivial" {
            json!(["issue-reviewer", "specify", "claim"])
        } else {
            json!([
                "issue-reviewer",
                "specify",
                "claim",
                "risk-scout",
                "reproduce"
            ])
        };
        let run = Workflow::read(&report(data), None).unwrap();
        assert_eq!(run.phases.len(), count);
        assert_eq!(run.focus, Some(index));
        assert_eq!(
            run.phases.iter().any(|p| p.id == "residual_risk"),
            lane == "high-risk"
        );
        assert_eq!(run.phases.iter().any(|p| p.id == "docs"), lane == "trivial");
    }
}

#[test]
fn stops_are_not_success_or_inferred_approvals() {
    let mut data = paused();
    data["next_stage"] = Value::Null;
    for (state, status) in [
        ("blocked", Status::Blocked),
        ("failed", Status::Failed),
        ("awaiting_evidence", Status::Waiting),
        ("REVERTED", Status::Failed),
    ] {
        data["state"] = json!(state);
        let run = Workflow::read(&report(data.clone()), None).unwrap();
        assert_eq!(run.phases[run.focus.unwrap()].status, status);
    }
    data["next_stage"] = json!("claim");
    data["stages"] = json!(["issue-reviewer", "specify"]);
    data["until"] = json!("plan");
    data["state"] = json!("target_reached");
    let run = Workflow::read(&report(data.clone()), None).unwrap();
    assert_eq!(run.focus, Some(1));
    assert_eq!(run.phases[2].status, Status::Pending);
    data["state"] = json!("awaiting_approval");
    let run = Workflow::read(&report(data), None).unwrap();
    assert_eq!(run.phases[2].status, Status::Waiting);
}

#[test]
fn receipts_are_not_success_and_rewinds_clear_the_old_tail() {
    let receipt = progress(
        json!({"issue":"org/project#8","run_id":"issue-8","stage":"implement","revision":9,"receipt":12}),
    );
    let run = Workflow::read(&receipt, None).unwrap();
    assert_eq!(run.lane, None);
    assert_eq!(run.phases.len(), 1);
    assert_eq!(run.phases[0].status, Status::Recorded);
    let prior = Workflow::read(&report(paused()), None).unwrap();
    let run = Workflow::read(&receipt, Some(&prior)).unwrap();
    assert_eq!(run.phases[3].status, Status::Completed);
    let rewind = progress(
        json!({"issue":"org/project#8","run_id":"issue-8","rewind":"rewound","stage":"reproduce","revision":10}),
    );
    let next = Workflow::read(&rewind, Some(&run)).unwrap();
    assert_eq!(next.phases[3].status, Status::Next);
    assert_eq!(next.phases[4].status, Status::Pending);
    let other = progress(
        json!({"issue":"other/project#8","run_id":"issue-8","state":"awaiting_runner","next_stage":"verify"}),
    );
    let run = Workflow::read(&other, Some(&next)).unwrap();
    assert_eq!(run.lane, None);
    assert_eq!(run.phases.len(), 1);
    assert_eq!(run.phases[0].status, Status::Waiting);
}

#[test]
fn previews_unrelated_or_invalid_data_cannot_take_over_the_panel() {
    for (key, value) in [
        ("issue", "org/../../secret#8"),
        ("state", "preview"),
        ("next_stage", "unrecognized"),
        ("run_id", "bad\nid"),
    ] {
        let mut data = paused();
        data[key] = json!(value);
        assert!(Workflow::read(&report(data), None).is_none());
    }
    let event = progress(
        json!({"issue":"org/project#7","run_id":"issue-7","state":"paused","next_stage":"implement"}),
    );
    assert!(Workflow::read(&event, None).is_none());
    let mut item = report(paused());
    if let Item::Tool { args, .. } = &mut item {
        args["command"] = json!("bbc --contract factory run --issue 8 --dry-run");
    }
    assert!(Workflow::read(&item, None).is_none());
}

#[test]
fn a_background_job_exit_notice_shows_the_blocked_stage() {
    use crate::transcript::Transcript;
    let envelope = r#"{"schema":"bbc.output/v1","command":"factory","exit_code":1,"status":"error","error":{"code":"COMMAND_FAILED"},"data":{"issue":"builberbot/builderbot-cloud#890","run_id":"issue-890","revision":1,"until":"pr-ready","state":"blocked","next_stage":null,"lane":"unknown","stages":["issue-reviewer"],"metrics":{"stages":[{"stage":"issue-reviewer","status":"blocked","duration_ms":397}],"dispatched":1,"tokens":0,"duration_ms":397}}}"#;
    let notice = format!(
        "Background job job-2 exited with code 1.\nCommand: cd /e/Projects/builderbot && PATH=\"/tmp/bbc-gh-new/bin:$PATH\" bbc --contract factory run --issue 890 --repo builberbot/builderbot-cloud --progress --apply --until pr-ready 2>&1\nLast output:\n{{\"issue\":\"builberbot/builderbot-cloud#890\",\"run_id\":\"issue-890\",\"stage\":\"issue-reviewer\",\"revision\":1,\"receipt\":1}}\n{envelope}\nFull output: C:\\\\private\\\\job-2.log"
    );
    let mut transcript = Transcript::default();
    transcript.apply(&json!({"type":"message_end","message":{
        "role":"custom","customType":"gentle-jobs.notice","display":true,"content":notice.clone(),
        "details":{"gentleJobs":{"jobId":"job-2","status":"exited","outputPath":"C:\\private\\job-2.log"}}
    }}));
    let run = Workflow::read(&transcript.items[0], None).unwrap();
    assert_eq!(run.issue, "builberbot/builderbot-cloud#890");
    assert_eq!(run.state, State::Blocked);
    assert_eq!(run.phases.len(), 1);
    assert_eq!(run.phases[0].id, "issue-reviewer");
    assert_eq!(run.phases[0].status, Status::Blocked);
    let setup = notice.replace(envelope, r#"{"schema":"bbc.output/v1","command":"factory","exit_code":2,"status":"error","data":{"state":"error","code":"GITHUB_UNAVAILABLE"},"error":{"code":"COMMAND_FAILED"}}"#);
    transcript.apply(&json!({"type":"message_end","message":{
        "role":"custom","customType":"gentle-jobs.notice","display":true,"content":setup,
        "details":{"gentleJobs":{"jobId":"job-1"}}
    }}));
    assert!(Workflow::read(transcript.items.last().unwrap(), None).is_none());
}

#[test]
fn the_planned_route_has_only_the_steps_every_lane_runs() {
    let ids: Vec<_> = planned().iter().map(|p| p.id).collect();
    assert_eq!(ids.len(), 12);
    for lane in [Lane::Trivial, Lane::Standard, Lane::HighRisk] {
        assert!(ids.iter().all(|id| included(id, lane)));
    }
    for conditional in ["risk-scout", "reproduce", "verify", "docs", "residual_risk"] {
        assert!(!ids.contains(&conditional));
    }
    assert!(
        planned()
            .iter()
            .all(|p| p.status == Status::Pending && p.duration_ms.is_none() && p.receipt.is_none())
    );
}

#[test]
fn an_early_report_keeps_its_progress_and_shows_what_is_left() {
    let receipt = progress(
        json!({"issue":"org/project#8","run_id":"issue-8","stage":"specify","revision":2,"receipt":3}),
    );
    let run = Workflow::read(&receipt, None).unwrap();
    assert_eq!(run.phases.len(), 1, "the validated report stays sparse");
    let shown = run.upcoming();
    assert_eq!(shown.len(), 12);
    assert_eq!(shown[1].id, "specify");
    assert_eq!(shown[1].status, Status::Recorded);
    assert!(
        shown
            .iter()
            .filter(|p| p.id != "specify")
            .all(|p| p.status == Status::Pending)
    );
}

#[test]
fn an_evidenced_conditional_step_joins_the_unknown_lane_route_in_order() {
    let next = progress(
        json!({"issue":"org/project#8","run_id":"issue-8","state":"awaiting_runner","next_stage":"reproduce"}),
    );
    let run = Workflow::read(&next, None).unwrap();
    let shown = run.upcoming();
    let ids: Vec<_> = shown.iter().map(|p| p.id).collect();
    let at = ids.iter().position(|id| *id == "reproduce").unwrap();
    assert_eq!(ids[at - 1], "claim");
    assert_eq!(ids[at + 1], "implement");
    assert_eq!(shown[at].status, Status::Waiting);
    assert!(!ids.contains(&"docs") && !ids.contains(&"risk-scout"));
}

#[test]
fn a_known_lane_is_shown_as_validated() {
    let run = Workflow::read(&report(paused()), None).unwrap();
    let shown = run.upcoming();
    assert!(matches!(shown, Cow::Borrowed(_)));
    assert_eq!(shown.len(), run.phases.len());
}
