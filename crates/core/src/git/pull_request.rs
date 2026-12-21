//! The floating issue and pull request cards: the `gh pr view` arguments for
//! a branch, a parser for its answer (state, review, CI checks), and the
//! stages each card draws (Issue → Branch → Fix → PR → Merge while there is
//! no pull request; Issue → Commits → CI → Review → Merge once there is).
//! The app runs `gh` and `git`; this module only reads their output.

use serde::Deserialize;

use super::issues::branch_issue_numbers;
use crate::usage::time::parse_iso_ms;

/// The fields `gh pr view --json` is asked for.
/// `closingIssuesReferences` is left out: GitHub CLI 2.44 rejects it. The
/// body still names the issues the pull request closes, and a newer CLI's
/// references are read when the answer includes them.
pub const FIELDS: &str = "number,title,state,isDraft,url,headRefName,headRefOid,baseRefName,reviewDecision,commits,statusCheckRollup,body";

/// `gh` arguments viewing the pull request of `branch`.
pub fn view_args(branch: &str) -> Vec<String> {
    ["pr", "view", branch, "--json", FIELDS]
        .map(str::to_string)
        .to_vec()
}

/// Whether `gh pr view` failed only because the branch has no pull request.
pub fn is_missing(stderr: &str) -> bool {
    stderr.to_lowercase().contains("no pull requests found")
}

/// `gh` could not find that pull request in the repository.
pub fn unresolved(stderr: &str) -> bool {
    let stderr = stderr.to_lowercase();
    stderr.contains("could not resolve to a pullrequest") || is_missing(&stderr)
}

/// Issue numbers a pull request body closes, from GitHub's keywords
/// (`Closes #12`, `fixes #12`, `resolves #12`).
pub fn closing_issues_in(body: &str) -> Vec<u64> {
    let lower = body.to_lowercase();
    let bytes = lower.as_bytes();
    let mut numbers = Vec::new();
    for keyword in [
        "closes", "closed", "close", "fixes", "fixed", "fix", "resolves", "resolved", "resolve",
    ] {
        let mut from = 0;
        while let Some(at) = lower[from..].find(keyword) {
            let start = from + at;
            from = start + keyword.len();
            let before_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
            let mut i = from;
            while bytes.get(i) == Some(&b' ') {
                i += 1;
            }
            if bytes.get(i) == Some(&b'#') {
                i += 1;
            } else if i == from {
                continue;
            }
            let digits = bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
            let end = i + digits;
            let ends_word = bytes.get(end).is_none_or(|b| !b.is_ascii_alphanumeric());
            if before_ok
                && digits > 0
                && ends_word
                && let Ok(number) = lower[i..end].parse::<u64>()
                && !numbers.contains(&number)
            {
                numbers.push(number);
            }
        }
    }
    numbers
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Open,
    Closed,
    Merged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Review {
    /// No review is required, or none was asked for.
    None,
    Required,
    ChangesRequested,
    Approved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    Pending,
    Running,
    Passed,
    Failed,
    /// Skipped, neutral or cancelled: it neither passes nor blocks.
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub workflow: Option<String>,
    pub state: CheckState,
    pub url: Option<String>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequest {
    pub number: u64,
    pub title: String,
    pub state: State,
    pub draft: bool,
    pub url: String,
    pub head: String,
    /// The head commit, when `gh` gives it.
    pub head_oid: Option<String>,
    pub base: String,
    pub review: Review,
    /// Issues the pull request closes when merged.
    pub closing_issues: Vec<u64>,
    pub commits: usize,
    pub checks: Vec<Check>,
}

/// The pull request in a `gh pr view --json FIELDS` answer.
pub fn parse(json: &str) -> Result<PullRequest, String> {
    let raw: RawPullRequest = serde_json::from_str(json).map_err(|e| e.to_string())?;
    Ok(PullRequest {
        number: raw.number,
        title: raw.title,
        state: match raw.state.as_str() {
            "MERGED" => State::Merged,
            "CLOSED" => State::Closed,
            _ => State::Open,
        },
        draft: raw.is_draft,
        url: raw.url,
        head: raw.head_ref_name,
        head_oid: present(raw.head_ref_oid),
        base: raw.base_ref_name,
        review: match raw.review_decision.as_deref() {
            Some("APPROVED") => Review::Approved,
            Some("CHANGES_REQUESTED") => Review::ChangesRequested,
            Some("REVIEW_REQUIRED") => Review::Required,
            _ => Review::None,
        },
        closing_issues: {
            let mut numbers: Vec<u64> = raw
                .closing_issues_references
                .into_iter()
                .map(|issue| issue.number)
                .collect();
            if numbers.is_empty() {
                numbers = closing_issues_in(&raw.body);
            }
            numbers
        },
        commits: raw.commits.len(),
        checks: raw
            .status_check_rollup
            .into_iter()
            .map(RawCheck::into_check)
            .collect(),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPullRequest {
    number: u64,
    title: String,
    state: String,
    #[serde(default)]
    is_draft: bool,
    #[serde(default)]
    url: String,
    #[serde(default)]
    head_ref_name: String,
    head_ref_oid: Option<String>,
    #[serde(default)]
    base_ref_name: String,
    review_decision: Option<String>,
    #[serde(default)]
    closing_issues_references: Vec<RawIssueRef>,
    #[serde(default)]
    body: String,
    #[serde(default)]
    commits: Vec<serde_json::Value>,
    #[serde(default)]
    status_check_rollup: Vec<RawCheck>,
}

#[derive(Deserialize)]
struct RawIssueRef {
    number: u64,
}

/// A `CheckRun` (name, status, conclusion) or a `StatusContext` (context,
/// state) of the rollup.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCheck {
    name: Option<String>,
    context: Option<String>,
    workflow_name: Option<String>,
    status: Option<String>,
    conclusion: Option<String>,
    state: Option<String>,
    details_url: Option<String>,
    target_url: Option<String>,
    started_at: Option<String>,
    completed_at: Option<String>,
}

impl RawCheck {
    fn into_check(self) -> Check {
        let state = match (self.status.as_deref(), self.state.as_deref()) {
            (Some("COMPLETED"), _) => match self.conclusion.as_deref() {
                Some("SUCCESS") => CheckState::Passed,
                Some("FAILURE" | "TIMED_OUT" | "ACTION_REQUIRED" | "STARTUP_FAILURE") => {
                    CheckState::Failed
                }
                _ => CheckState::Skipped,
            },
            (Some("IN_PROGRESS"), _) => CheckState::Running,
            (Some(_), _) => CheckState::Pending,
            (None, Some("SUCCESS")) => CheckState::Passed,
            (None, Some("FAILURE" | "ERROR")) => CheckState::Failed,
            (None, _) => CheckState::Pending,
        };
        Check {
            name: self.name.or(self.context).unwrap_or_default(),
            workflow: present(self.workflow_name),
            state,
            url: present(self.details_url.or(self.target_url)),
            started_at: present(self.started_at),
            completed_at: present(self.completed_at).filter(|at| !at.starts_with("0001-")),
        }
    }
}

fn present(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.is_empty())
}

/// How the checks stand, counted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Checks {
    pub passed: usize,
    pub failed: usize,
    /// Pending or running.
    pub waiting: usize,
    pub skipped: usize,
}

impl Checks {
    pub fn of(checks: &[Check]) -> Self {
        let mut counts = Self::default();
        for check in checks {
            match check.state {
                CheckState::Passed => counts.passed += 1,
                CheckState::Failed => counts.failed += 1,
                CheckState::Pending | CheckState::Running => counts.waiting += 1,
                CheckState::Skipped => counts.skipped += 1,
            }
        }
        counts
    }

    /// Checks that count towards "N of M": every one but the skipped.
    pub fn total(&self) -> usize {
        self.passed + self.failed + self.waiting
    }
}

/// What "Create PR now" asks the agent: open a pull request whose merge
/// closes `issue`, from `branch` (the issue's branch the tab is on) or, off
/// it, from a new branch for the issue.
pub fn create_pr_prompt(issue: u64, branch: Option<&str>) -> String {
    let from = match branch {
        Some(branch) => format!(
            "Open a pull request for the branch `{branch}` that closes GitHub issue #{issue}: commit what is pending, push the branch"
        ),
        None => format!(
            "Open a pull request that closes GitHub issue #{issue}: create a new branch for issue #{issue} from the default branch, commit the changes for it, push the branch"
        ),
    };
    format!(
        "{from}, then run `gh pr create` with a title and a body that summarize the changes and include `Closes #{issue}`."
    )
}

/// Whether the card should read the pull request again on its own: it is
/// open and a check is still pending or running.
pub fn polls(pr: &PullRequest) -> bool {
    pr.state == State::Open && Checks::of(&pr.checks).waiting > 0
}

/// Where "View CI" goes: the first failed check's page, else the first check
/// with a page, else the pull request's Checks tab.
pub fn ci_url(pr: &PullRequest) -> String {
    let failed = pr
        .checks
        .iter()
        .filter(|check| check.state == CheckState::Failed)
        .find_map(|check| check.url.clone());
    failed
        .or_else(|| pr.checks.iter().find_map(|check| check.url.clone()))
        .unwrap_or_else(|| format!("{}/checks", pr.url))
}

/// How long `check` ran: from its start to its end, or to `now_ms` while it
/// runs. `None` before it starts.
pub fn check_duration_ms(check: &Check, now_ms: i64) -> Option<u64> {
    let started = parse_iso_ms(check.started_at.as_deref()?)?;
    let ended = match check.completed_at.as_deref() {
        Some(at) => parse_iso_ms(at)?,
        None => now_ms,
    };
    u64::try_from(ended - started).ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Issue,
    Branch,
    Fix,
    PullRequest,
    Commits,
    Ci,
    Review,
    Merge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Done,
    /// Where the work is now.
    Active,
    Failed,
    Waiting,
}

/// What a card follows: the issue, the branch the work happens on, how many
/// commits it is ahead of its base, and its pull request once there is one.
#[derive(Debug, Clone, Default)]
pub struct Track<'a> {
    pub issue: Option<u64>,
    pub branch: Option<&'a str>,
    pub commits_ahead: usize,
    pub pull_request: Option<&'a PullRequest>,
}

/// The stages the card draws, in order, each with its status.
pub fn stages(track: &Track) -> Vec<(Stage, Status)> {
    let issue = if track.issue.is_some() {
        Status::Done
    } else {
        Status::Waiting
    };
    let mut stages = vec![(Stage::Issue, issue)];
    let Some(pr) = track.pull_request else {
        // The first stage not done yet is where the work is.
        let done = [
            (Stage::Branch, track.branch.is_some()),
            (Stage::Fix, track.commits_ahead > 0),
            (Stage::PullRequest, false),
            (Stage::Merge, false),
        ];
        let active = done.iter().position(|(_, done)| !done);
        stages.extend(done.iter().enumerate().map(|(index, &(stage, done))| {
            let status = match (done, Some(index) == active) {
                (true, _) => Status::Done,
                (false, true) => Status::Active,
                (false, false) => Status::Waiting,
            };
            (stage, status)
        }));
        return stages;
    };
    if pr.state == State::Merged {
        stages.extend(
            [Stage::Commits, Stage::Ci, Stage::Review, Stage::Merge].map(|s| (s, Status::Done)),
        );
        return stages;
    }
    let checks = Checks::of(&pr.checks);
    let ci = if checks.failed > 0 {
        Status::Failed
    } else if checks.waiting > 0 {
        Status::Active
    } else {
        Status::Done
    };
    let review = match (ci, pr.review) {
        (Status::Done, Review::Approved | Review::None) => Status::Done,
        (Status::Done, Review::ChangesRequested) => Status::Failed,
        (Status::Done, Review::Required) => Status::Active,
        _ => Status::Waiting,
    };
    let merge = match (pr.state, review) {
        (State::Closed, _) => Status::Failed,
        (_, Status::Done) => Status::Active,
        _ => Status::Waiting,
    };
    let commits = if pr.commits > 0 {
        Status::Done
    } else {
        Status::Active
    };
    stages.extend([
        (Stage::Commits, commits),
        (Stage::Ci, ci),
        (Stage::Review, review),
        (Stage::Merge, merge),
    ]);
    stages
}

/// Whether `branch` is the branch of `issue`: its name points at it.
pub fn on_issue_branch(branch: &str, issue: u64) -> bool {
    branch_issue_numbers(branch).contains(&issue)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "number": 202, "title": "feat: release automation", "state": "OPEN", "isDraft": false,
      "url": "https://github.com/o/r/pull/202", "headRefName": "feat/199-release-automation",
      "baseRefName": "main", "reviewDecision": "REVIEW_REQUIRED", "headRefOid": "e68bc78aa1b2c3d4",
      "closingIssuesReferences": [{"id": "I1", "number": 199, "url": "https://github.com/o/r/issues/199"}],
      "commits": [{"oid": "e68bc78"}, {"oid": "a1"}, {"oid": "a2"}],
      "statusCheckRollup": [
        {"__typename": "CheckRun", "name": "suites (ubuntu-latest)", "workflowName": "CI",
         "status": "COMPLETED", "conclusion": "SUCCESS",
         "detailsUrl": "https://github.com/o/r/actions/runs/1/job/2",
         "startedAt": "2026-12-09T10:00:00Z", "completedAt": "2026-12-09T10:02:00Z"},
        {"__typename": "CheckRun", "name": "cli", "workflowName": "CI",
         "status": "IN_PROGRESS", "conclusion": "", "detailsUrl": "https://github.com/o/r/actions/runs/1/job/3",
         "startedAt": "2026-12-09T10:00:00Z", "completedAt": "0001-01-01T00:00:00Z"},
        {"__typename": "CheckRun", "name": "lint", "status": "QUEUED", "conclusion": ""},
        {"__typename": "CheckRun", "name": "e2e", "status": "COMPLETED", "conclusion": "FAILURE"},
        {"__typename": "CheckRun", "name": "docs", "status": "COMPLETED", "conclusion": "SKIPPED"},
        {"__typename": "StatusContext", "context": "vercel", "state": "SUCCESS",
         "targetUrl": "https://vercel.com/x"},
        {"__typename": "StatusContext", "context": "codecov", "state": "PENDING"}
      ]
    }"#;

    fn pr(state: State, review: Review, checks: Vec<CheckState>) -> PullRequest {
        PullRequest {
            number: 202,
            title: "t".into(),
            state,
            draft: false,
            url: String::new(),
            head: "feat/199-x".into(),
            head_oid: None,
            base: "main".into(),
            review,
            closing_issues: vec![199],
            commits: 5,
            checks: checks
                .into_iter()
                .map(|state| Check {
                    name: "c".into(),
                    workflow: None,
                    state,
                    url: None,
                    started_at: None,
                    completed_at: None,
                })
                .collect(),
        }
    }

    #[test]
    fn asked_fields_are_ones_gh_2_44_accepts() {
        assert!(!FIELDS.contains("closingIssuesReferences"));
        assert!(FIELDS.contains("body"));
        assert!(FIELDS.contains("title"));
    }

    #[test]
    fn a_body_names_the_issues_it_closes() {
        assert_eq!(
            closing_issues_in("Closes #199 and fixes #12"),
            vec![199, 12]
        );
        assert_eq!(closing_issues_in("see the close button"), Vec::<u64>::new());
        let json = r#"{"number": 202, "title": "t", "state": "OPEN", "url": "https://github.com/o/r/pull/202",
            "headRefName": "feat", "baseRefName": "main", "body": "Closes #199"}"#;
        assert_eq!(parse(json).unwrap().closing_issues, vec![199]);
    }

    #[test]
    fn view_args_name_the_branch() {
        let expected: Vec<String> = ["pr", "view", "feat/199-x", "--json", FIELDS]
            .map(str::to_string)
            .to_vec();
        assert_eq!(view_args("feat/199-x"), expected);
    }

    #[test]
    fn create_pr_prompt_closes_the_issue() {
        let prompt = create_pr_prompt(199, Some("feat/199-release"));
        assert!(prompt.contains("`feat/199-release`"));
        assert!(prompt.contains("`Closes #199`"));
        assert!(prompt.contains("gh pr create"));
        // Off the issue's branch, the agent starts one for it.
        let prompt = create_pr_prompt(208, None);
        assert!(prompt.contains("new branch for issue #208"));
        assert!(prompt.contains("`Closes #208`"));
        assert!(prompt.contains("gh pr create"));
    }

    #[test]
    fn waiting_checks_of_an_open_pull_request_keep_polling() {
        use CheckState::*;
        assert!(polls(&pr(State::Open, Review::None, vec![Passed, Running])));
        assert!(polls(&pr(State::Open, Review::None, vec![Pending])));
        assert!(!polls(&pr(State::Open, Review::None, vec![Passed, Failed])));
        assert!(!polls(&pr(State::Open, Review::None, vec![])));
        assert!(!polls(&pr(State::Merged, Review::None, vec![Pending])));
        assert!(!polls(&pr(State::Closed, Review::None, vec![Running])));
    }

    #[test]
    fn ci_link_prefers_a_failed_check() {
        let pr = parse(SAMPLE).unwrap();
        // `e2e` failed but has no link: the first linked check stands in.
        assert_eq!(ci_url(&pr), "https://github.com/o/r/actions/runs/1/job/2");
        let mut failed = pr.clone();
        failed.checks[3].url = Some("https://github.com/o/r/actions/runs/1/job/9".into());
        assert_eq!(
            ci_url(&failed),
            "https://github.com/o/r/actions/runs/1/job/9"
        );
        let mut unlinked = pr.clone();
        unlinked.checks.iter_mut().for_each(|c| c.url = None);
        assert_eq!(ci_url(&unlinked), "https://github.com/o/r/pull/202/checks");
    }

    #[test]
    fn check_duration_from_start_to_end_or_now() {
        let pr = parse(SAMPLE).unwrap();
        let now = parse_iso_ms("2026-12-09T10:05:00Z").unwrap();
        assert_eq!(check_duration_ms(&pr.checks[0], now), Some(120_000));
        // Still running: until now.
        assert_eq!(check_duration_ms(&pr.checks[1], now), Some(300_000));
        // Never started.
        assert_eq!(check_duration_ms(&pr.checks[2], now), None);
    }

    #[test]
    fn missing_pull_request_is_not_an_error() {
        assert!(is_missing(
            "no pull requests found for branch \"feat/208-compact\"\n"
        ));
        assert!(!is_missing("HTTP 502: Bad Gateway"));
    }

    #[test]
    fn parses_pull_request() {
        let pr = parse(SAMPLE).unwrap();
        assert_eq!(pr.number, 202);
        assert_eq!(pr.title, "feat: release automation");
        assert_eq!(pr.state, State::Open);
        assert!(!pr.draft);
        assert_eq!(pr.url, "https://github.com/o/r/pull/202");
        assert_eq!(pr.head, "feat/199-release-automation");
        assert_eq!(pr.base, "main");
        assert_eq!(pr.review, Review::Required);
        assert_eq!(pr.closing_issues, vec![199]);
        assert_eq!(pr.commits, 3);
        assert_eq!(pr.head_oid.as_deref(), Some("e68bc78aa1b2c3d4"));
        let states: Vec<_> = pr
            .checks
            .iter()
            .map(|c| (c.name.as_str(), c.state))
            .collect();
        assert_eq!(
            states,
            vec![
                ("suites (ubuntu-latest)", CheckState::Passed),
                ("cli", CheckState::Running),
                ("lint", CheckState::Pending),
                ("e2e", CheckState::Failed),
                ("docs", CheckState::Skipped),
                ("vercel", CheckState::Passed),
                ("codecov", CheckState::Pending),
            ]
        );
        let suites = &pr.checks[0];
        assert_eq!(suites.workflow.as_deref(), Some("CI"));
        assert_eq!(
            suites.url.as_deref(),
            Some("https://github.com/o/r/actions/runs/1/job/2")
        );
        assert_eq!(suites.started_at.as_deref(), Some("2026-12-09T10:00:00Z"));
        assert_eq!(suites.completed_at.as_deref(), Some("2026-12-09T10:02:00Z"));
        assert_eq!(pr.checks[1].completed_at, None);
        assert_eq!(pr.checks[5].url.as_deref(), Some("https://vercel.com/x"));
    }

    #[test]
    fn parses_states_and_reviews() {
        let with = |state: &str, review: &str| {
            let json = format!(
                r#"{{"number":1,"title":"t","state":"{state}","isDraft":true,"url":"","headRefName":"h","baseRefName":"b","reviewDecision":"{review}","closingIssuesReferences":[],"commits":[],"statusCheckRollup":[]}}"#
            );
            let pr = parse(&json).unwrap();
            (pr.state, pr.review, pr.draft)
        };
        assert_eq!(
            with("MERGED", "APPROVED"),
            (State::Merged, Review::Approved, true)
        );
        assert_eq!(
            with("CLOSED", "CHANGES_REQUESTED"),
            (State::Closed, Review::ChangesRequested, true)
        );
        assert_eq!(with("OPEN", ""), (State::Open, Review::None, true));
        assert!(parse("{oops").is_err());
    }

    #[test]
    fn counts_checks() {
        let pr = parse(SAMPLE).unwrap();
        let checks = Checks::of(&pr.checks);
        assert_eq!(
            checks,
            Checks {
                passed: 2,
                failed: 1,
                waiting: 3,
                skipped: 1
            }
        );
        assert_eq!(checks.total(), 6);
    }

    #[test]
    fn issue_card_stages_before_a_pull_request() {
        use Stage::*;
        use Status::*;
        let only_issue = Track {
            issue: Some(208),
            ..Track::default()
        };
        assert_eq!(
            stages(&only_issue),
            vec![
                (Issue, Done),
                (Branch, Active),
                (Fix, Waiting),
                (PullRequest, Waiting),
                (Merge, Waiting)
            ]
        );
        let branched = Track {
            issue: Some(208),
            branch: Some("fix/208-compact"),
            ..Track::default()
        };
        assert_eq!(stages(&branched)[1..3], [(Branch, Done), (Fix, Active)]);
        let fixing = Track {
            issue: Some(208),
            branch: Some("fix/208-compact"),
            commits_ahead: 3,
            pull_request: None,
        };
        assert_eq!(
            stages(&fixing),
            vec![
                (Issue, Done),
                (Branch, Done),
                (Fix, Done),
                (PullRequest, Active),
                (Merge, Waiting)
            ]
        );
    }

    #[test]
    fn pull_request_card_stages() {
        use super::Review as Decision;
        use CheckState::{Passed, Running, Skipped};
        use Stage::*;
        use Status::*;
        let running = pr(State::Open, Decision::Required, vec![Passed, Running]);
        let track = |pr| Track {
            issue: Some(199),
            branch: Some("feat/199-x"),
            commits_ahead: 5,
            pull_request: Some(pr),
        };
        assert_eq!(
            stages(&track(&running)),
            vec![
                (Issue, Done),
                (Commits, Done),
                (Ci, Active),
                (Review, Waiting),
                (Merge, Waiting)
            ]
        );
        let red = pr(
            State::Open,
            Decision::Required,
            vec![Passed, CheckState::Failed],
        );
        assert_eq!(
            stages(&track(&red))[2..4],
            [(Ci, Failed), (Review, Waiting)]
        );
        let green = pr(State::Open, Decision::Required, vec![Passed, Skipped]);
        assert_eq!(
            stages(&track(&green))[2..5],
            [(Ci, Done), (Review, Active), (Merge, Waiting)]
        );
        let changes = pr(State::Open, Decision::ChangesRequested, vec![Passed]);
        assert_eq!(stages(&track(&changes))[3], (Review, Failed));
        let approved = pr(State::Open, Decision::Approved, vec![Passed]);
        assert_eq!(
            stages(&track(&approved))[3..5],
            [(Review, Done), (Merge, Active)]
        );
        let no_review = pr(State::Open, Decision::None, vec![]);
        assert_eq!(
            stages(&track(&no_review))[2..5],
            [(Ci, Done), (Review, Done), (Merge, Active)]
        );
        let merged = pr(State::Merged, Decision::None, vec![Passed]);
        assert!(
            stages(&track(&merged))
                .iter()
                .all(|(_, status)| *status == Done)
        );
        let without_issue = Track {
            issue: None,
            ..track(&running)
        };
        assert_eq!(stages(&without_issue)[0], (Issue, Waiting));
    }

    #[test]
    fn a_branch_is_the_branch_of_the_issue_it_names() {
        assert!(on_issue_branch("feat/199-x", 199));
        assert!(!on_issue_branch("feat/199-x", 208));
    }
}
