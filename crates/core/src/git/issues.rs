//! The Issues pane's GitHub issues: the `gh` arguments that list them, a
//! parser for `gh issue list --json`, and which issues are already being
//! worked on (a local branch or an open pull request names them, or an
//! agent tab was opened from them). The app runs `gh`; this module only
//! reads its output.

use serde::Deserialize;

/// The fields `gh issue list --json` is asked for. `comments` is left out:
/// it carries every comment's whole body.
pub const FIELDS: &str = "number,title,state,labels,assignees,author,createdAt,updatedAt,url,closedByPullRequestsReferences";

/// How many issues one listing asks for.
pub const LIMIT: u32 = 100;

/// Which issues the pane lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    Open,
    Closed,
    /// Open issues assigned to the signed-in `gh` account.
    Mine,
}

/// `gh` arguments listing the issues `filter` selects in the current folder's
/// repository.
pub fn list_args(filter: Filter) -> Vec<String> {
    let state = match filter {
        Filter::Open | Filter::Mine => "open",
        Filter::Closed => "closed",
    };
    let mut args = vec!["issue", "list", "--state", state];
    if filter == Filter::Mine {
        args.extend(["--assignee", "@me"]);
    }
    let limit = LIMIT.to_string();
    args.extend(["--limit", &limit, "--json", FIELDS]);
    args.into_iter().map(str::to_string).collect()
}

/// `gh` arguments telling whether the repository has issues turned on.
pub fn enabled_args() -> Vec<String> {
    ["repo", "view", "--json", "hasIssuesEnabled"]
        .map(str::to_string)
        .to_vec()
}

/// `hasIssuesEnabled` from `gh repo view --json hasIssuesEnabled`.
pub fn parse_enabled(json: &str) -> Option<bool> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    value.get("hasIssuesEnabled")?.as_bool()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Open,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub name: String,
    /// `rrggbb`, without `#`.
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub number: u64,
    pub title: String,
    pub state: State,
    pub labels: Vec<Label>,
    /// Assignee logins.
    pub assignees: Vec<String>,
    pub author: Option<String>,
    /// RFC 3339, as GitHub writes it.
    pub created_at: String,
    pub updated_at: String,
    pub url: String,
    /// Pull requests that close the issue when merged.
    pub pull_requests: Vec<u64>,
}

/// The first GitHub issue `text` points at: `issue 208`, `issue #208`, a
/// bare `#208` or an `/issues/208` link. A pull request (`PR #202`,
/// `pull request #202`), a hex color (`#123abc`) or an anchor (`page#42`)
/// is not one.
pub fn mentioned_issue(text: &str) -> Option<u64> {
    let lower = text.to_lowercase();
    let bytes = lower.as_bytes();
    let number_at = |from: usize| -> Option<(u64, usize)> {
        let end = from
            + bytes[from..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
        let ends_word = bytes.get(end).is_none_or(|b| !b.is_ascii_alphanumeric());
        (end > from && ends_word)
            .then(|| lower[from..end].parse().ok().map(|n| (n, end)))
            .flatten()
    };
    let word_before = |at: usize| -> &str {
        let head = lower[..at].trim_end();
        let start = head
            .rfind(|c: char| !c.is_alphanumeric())
            .map_or(0, |i| i + 1);
        &head[start..]
    };
    for (at, _) in lower.char_indices() {
        let rest = &lower[at..];
        if rest.starts_with('#') {
            let glued = at > 0 && bytes[at - 1].is_ascii_alphanumeric();
            let before = word_before(at);
            let pull_request = matches!(before, "pr" | "request" | "pull" | "prs");
            if !glued
                && !pull_request
                && let Some((number, _)) = number_at(at + 1)
            {
                return Some(number);
            }
        } else if rest.starts_with("issue") || rest.starts_with("/issues/") {
            let starts_word = at == 0 || !bytes[at - 1].is_ascii_alphanumeric();
            let skip = if rest.starts_with("/issues/") {
                "/issues/".len()
            } else if starts_word {
                let after = &rest["issue".len()..];
                let after = after.strip_prefix('s').unwrap_or(after);
                let spaces = after.len() - after.trim_start().len();
                let hash = usize::from(after.trim_start().starts_with('#'));
                (rest.len() - after.len()) + spaces + hash
            } else {
                continue;
            };
            if let Some((number, _)) = number_at(at + skip) {
                return Some(number);
            }
        }
    }
    None
}

/// `gh` arguments viewing issue `number` of the current folder's repository.
pub fn view_args(number: u64) -> Vec<String> {
    let number = number.to_string();
    ["issue", "view", number.as_str(), "--json", FIELDS]
        .map(str::to_string)
        .to_vec()
}

/// The issue in a `gh issue view --json FIELDS` answer.
pub fn parse_issue(json: &str) -> Result<Issue, String> {
    let raw: RawIssue = serde_json::from_str(json).map_err(|e| e.to_string())?;
    Ok(raw.into_issue())
}

/// The issues in a `gh issue list --json FIELDS` answer.
pub fn parse_issues(json: &str) -> Result<Vec<Issue>, String> {
    let raw: Vec<RawIssue> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    Ok(raw.into_iter().map(RawIssue::into_issue).collect())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawIssue {
    number: u64,
    title: String,
    state: String,
    #[serde(default)]
    labels: Vec<RawLabel>,
    #[serde(default)]
    assignees: Vec<RawUser>,
    author: Option<RawUser>,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    url: String,
    #[serde(default, rename = "closedByPullRequestsReferences")]
    pull_requests: Vec<RawPullRequest>,
}

#[derive(Deserialize)]
struct RawLabel {
    name: String,
    #[serde(default)]
    color: String,
}

#[derive(Deserialize)]
struct RawUser {
    login: String,
}

#[derive(Deserialize)]
struct RawPullRequest {
    number: u64,
}

impl RawIssue {
    fn into_issue(self) -> Issue {
        Issue {
            number: self.number,
            title: self.title,
            state: if self.state.eq_ignore_ascii_case("closed") {
                State::Closed
            } else {
                State::Open
            },
            labels: self
                .labels
                .into_iter()
                .map(|label| Label {
                    name: label.name,
                    color: label.color,
                })
                .collect(),
            assignees: self.assignees.into_iter().map(|user| user.login).collect(),
            author: self.author.map(|user| user.login),
            created_at: self.created_at,
            updated_at: self.updated_at,
            url: self.url,
            pull_requests: self.pull_requests.into_iter().map(|pr| pr.number).collect(),
        }
    }
}

/// Why `gh` could not list the issues, from its stderr.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GhError {
    /// `gh` has no signed-in account for github.com.
    NotLoggedIn,
    /// Anything else, with `gh`'s own message.
    Other(String),
}

pub fn classify_error(stderr: &str) -> GhError {
    let lower = stderr.to_lowercase();
    if lower.contains("gh auth login") || lower.contains("not logged in") {
        GhError::NotLoggedIn
    } else {
        GhError::Other(stderr.trim().to_string())
    }
}

/// The issue numbers a branch name points at: a path segment that starts
/// with a number (`feat/123-login`, `123`), or a number right after
/// `issue`, `issues` or `gh` (`issue-123`, `issues/123`, `gh-123`).
pub fn branch_issue_numbers(branch: &str) -> Vec<u64> {
    let mut numbers = Vec::new();
    for segment in branch.to_lowercase().split('/') {
        let mut previous: Option<&str> = None;
        for (index, token) in segment.split(['-', '_', '.']).enumerate() {
            let token = token.trim_start_matches('#');
            let after_keyword = matches!(previous, Some("issue" | "issues" | "gh"));
            if (index == 0 || after_keyword)
                && let Ok(number) = token.parse::<u64>()
                && !numbers.contains(&number)
            {
                numbers.push(number);
            }
            previous = Some(token);
        }
    }
    numbers
}

/// Why an issue counts as being worked on; empty when it does not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    /// Local branches whose name points at the issue.
    pub branches: Vec<String>,
    /// Pull requests that close the issue.
    pub pull_requests: Vec<u64>,
    /// An agent tab of the workspace was opened from the issue.
    pub agent_tab: bool,
}

impl Progress {
    pub fn is_active(&self) -> bool {
        !self.branches.is_empty() || !self.pull_requests.is_empty() || self.agent_tab
    }
}

/// What says `issue` is being worked on, among the workspace's local
/// `branches` and the issue numbers its agent tabs were opened from.
pub fn progress(issue: &Issue, branches: &[String], tab_issues: &[u64]) -> Progress {
    Progress {
        branches: branches
            .iter()
            .filter(|branch| branch_issue_numbers(branch).contains(&issue.number))
            .cloned()
            .collect(),
        pull_requests: issue.pull_requests.clone(),
        agent_tab: tab_issues.contains(&issue.number),
    }
}

/// The first prompt of an agent tab opened from `issue`.
pub fn agent_prompt(issue: &Issue) -> String {
    let number = issue.number;
    format!(
        "Work on GitHub issue #{number}: {}\n{}\n\nRead it first with `gh issue view {number} --comments`, then propose a plan before changing code.",
        issue.title, issue.url
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"[
      {"assignees":[{"id":"U1","login":"leifermendez","name":"Leifer"}],
       "author":{"id":"U1","is_bot":false,"login":"leifermendez","name":"Leifer"},
       "closedByPullRequestsReferences":[{"id":"PR1","number":181,"url":"https://github.com/o/r/pull/181"}],
       "createdAt":"2026-12-09T10:36:11Z",
       "labels":[{"id":"L1","name":"bug","description":"x","color":"d73a4a"}],
       "number":172,"state":"OPEN","title":"Cooldown race",
       "updatedAt":"2026-12-09T11:00:00Z","url":"https://github.com/o/r/issues/172"},
      {"assignees":[],"author":null,"closedByPullRequestsReferences":[],
       "createdAt":"2026-11-01T00:00:00Z","labels":[],"number":9,"state":"CLOSED",
       "title":"Old","updatedAt":"2026-11-02T00:00:00Z","url":"https://github.com/o/r/issues/9"}
    ]"#;

    fn issue(number: u64, pull_requests: Vec<u64>) -> Issue {
        Issue {
            number,
            title: "Fix login".into(),
            state: State::Open,
            labels: Vec::new(),
            assignees: Vec::new(),
            author: None,
            created_at: String::new(),
            updated_at: String::new(),
            url: format!("https://github.com/o/r/issues/{number}"),
            pull_requests,
        }
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn list_args_per_filter() {
        let tail = ["--limit", "100", "--json", FIELDS];
        let with = |head: &[&str]| args(&[head, &tail[..]].concat());
        assert_eq!(
            list_args(Filter::Open),
            with(&["issue", "list", "--state", "open"])
        );
        assert_eq!(
            list_args(Filter::Closed),
            with(&["issue", "list", "--state", "closed"])
        );
        assert_eq!(
            list_args(Filter::Mine),
            with(&["issue", "list", "--state", "open", "--assignee", "@me"])
        );
    }

    #[test]
    fn enabled_args_and_answer() {
        assert_eq!(
            enabled_args(),
            args(&["repo", "view", "--json", "hasIssuesEnabled"])
        );
        assert_eq!(parse_enabled(r#"{"hasIssuesEnabled":true}"#), Some(true));
        assert_eq!(parse_enabled(r#"{"hasIssuesEnabled":false}"#), Some(false));
        assert_eq!(parse_enabled("not json"), None);
    }

    #[test]
    fn parses_issue_list() {
        let issues = parse_issues(SAMPLE).unwrap();
        assert_eq!(issues.len(), 2);
        let first = &issues[0];
        assert_eq!(first.number, 172);
        assert_eq!(first.title, "Cooldown race");
        assert_eq!(first.state, State::Open);
        assert_eq!(
            first.labels,
            vec![Label {
                name: "bug".into(),
                color: "d73a4a".into()
            }]
        );
        assert_eq!(first.assignees, vec!["leifermendez".to_string()]);
        assert_eq!(first.author.as_deref(), Some("leifermendez"));
        assert_eq!(first.created_at, "2026-12-09T10:36:11Z");
        assert_eq!(first.updated_at, "2026-12-09T11:00:00Z");
        assert_eq!(first.url, "https://github.com/o/r/issues/172");
        assert_eq!(first.pull_requests, vec![181]);
        let second = &issues[1];
        assert_eq!(second.state, State::Closed);
        assert_eq!(second.author, None);
        assert!(second.pull_requests.is_empty());
    }

    #[test]
    fn finds_the_issue_a_message_mentions() {
        assert_eq!(mentioned_issue("mirá el issue #208"), Some(208));
        assert_eq!(mentioned_issue("Estado del issue 200"), Some(200));
        assert_eq!(mentioned_issue("look at #12, then #13"), Some(12));
        assert_eq!(
            mentioned_issue("see https://github.com/o/r/issues/199 please"),
            Some(199)
        );
        assert_eq!(mentioned_issue("Work on GitHub issue #4: title"), Some(4));
        // A pull request, a color, a heading or an anchor is not an issue.
        assert_eq!(mentioned_issue("review PR #202"), None);
        assert_eq!(mentioned_issue("the pull request #202 is green"), None);
        assert_eq!(mentioned_issue("use #123abc for the border"), None);
        assert_eq!(mentioned_issue("## Plan"), None);
        assert_eq!(mentioned_issue("page.html#42"), None);
        assert_eq!(mentioned_issue("no numbers here"), None);
        // The pull request is skipped, the issue after it is found.
        assert_eq!(mentioned_issue("PR #202 closes #199"), Some(199));
    }

    #[test]
    fn views_one_issue() {
        let expected: Vec<String> = ["issue", "view", "199", "--json", FIELDS]
            .map(str::to_string)
            .to_vec();
        assert_eq!(view_args(199), expected);
        let json = r#"{"number": 199, "title": "Release automation", "state": "OPEN",
            "url": "https://github.com/o/r/issues/199", "labels": [], "assignees": []}"#;
        let issue = parse_issue(json).unwrap();
        assert_eq!(issue.number, 199);
        assert_eq!(issue.title, "Release automation");
        assert_eq!(issue.state, State::Open);
        assert_eq!(issue.url, "https://github.com/o/r/issues/199");
        assert!(parse_issue("[]").is_err());
    }

    #[test]
    fn empty_list_and_bad_json() {
        assert_eq!(parse_issues("[]").unwrap(), Vec::new());
        assert!(parse_issues("{oops").is_err());
    }

    #[test]
    fn classifies_gh_errors() {
        assert_eq!(
            classify_error("To get started with GitHub CLI, please run:  gh auth login\n"),
            GhError::NotLoggedIn
        );
        assert_eq!(
            classify_error(
                "You are not logged into any GitHub hosts. To log in, run: gh auth login"
            ),
            GhError::NotLoggedIn
        );
        assert_eq!(
            classify_error("  GraphQL: Could not resolve to a Repository\n"),
            GhError::Other("GraphQL: Could not resolve to a Repository".into())
        );
    }

    #[test]
    fn branch_names_point_at_issues() {
        assert_eq!(branch_issue_numbers("feat/123-login"), vec![123]);
        assert_eq!(branch_issue_numbers("123-login"), vec![123]);
        assert_eq!(branch_issue_numbers("123"), vec![123]);
        assert_eq!(branch_issue_numbers("issue-45"), vec![45]);
        assert_eq!(branch_issue_numbers("fix/issues/46"), vec![46]);
        assert_eq!(branch_issue_numbers("gh-47-crash"), vec![47]);
        assert_eq!(branch_issue_numbers("fix/Issue_48"), vec![48]);
        assert_eq!(
            branch_issue_numbers("feat/bbc-shell-identity"),
            Vec::<u64>::new()
        );
        assert_eq!(branch_issue_numbers("v2-cleanup"), Vec::<u64>::new());
        assert_eq!(branch_issue_numbers("feat/login-v2-123"), Vec::<u64>::new());
        assert_eq!(branch_issue_numbers("main"), Vec::<u64>::new());
    }

    #[test]
    fn progress_from_branches_pull_requests_and_tabs() {
        let branches = args(&["main", "feat/172-cooldown", "issue-172", "feat/9-old"]);
        let busy = progress(&issue(172, vec![181]), &branches, &[]);
        assert_eq!(busy.branches, args(&["feat/172-cooldown", "issue-172"]));
        assert_eq!(busy.pull_requests, vec![181]);
        assert!(!busy.agent_tab);
        assert!(busy.is_active());

        let from_tab = progress(&issue(5, Vec::new()), &branches, &[5]);
        assert_eq!(
            from_tab,
            Progress {
                agent_tab: true,
                ..Progress::default()
            }
        );
        assert!(from_tab.is_active());

        let idle = progress(&issue(6, Vec::new()), &branches, &[5]);
        assert_eq!(idle, Progress::default());
        assert!(!idle.is_active());
    }

    #[test]
    fn agent_prompt_names_the_issue() {
        let prompt = agent_prompt(&issue(172, Vec::new()));
        assert!(prompt.contains("#172"));
        assert!(prompt.contains("Fix login"));
        assert!(prompt.contains("https://github.com/o/r/issues/172"));
        assert!(prompt.contains("gh issue view 172 --comments"));
    }
}
