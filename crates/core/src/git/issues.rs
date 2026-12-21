//! The Issues pane's GitHub issues: the `gh` arguments that list them, a
//! parser for `gh issue list --json`, and which issues are already being
//! worked on (a local branch or an open pull request names them, or an
//! agent tab was opened from them). The app runs `gh`; this module only
//! reads its output.

use serde::{Deserialize, Serialize};

/// The fields `gh issue list --json` and `gh issue view --json` are asked for.
/// `comments` is left out: it carries every comment's whole body.
/// `closedByPullRequestsReferences` is left out too: GitHub CLI 2.44 rejects
/// it, and a newer CLI still fills `pull_requests` when the answer has it.
pub const FIELDS: &str = "number,title,state,labels,assignees,author,createdAt,updatedAt,url";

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

/// Like [`list_args`] but with a configurable `limit` (for pagination).
pub fn list_args_paginated(filter: Filter, limit: u32) -> Vec<String> {
    let state = match filter {
        Filter::Open | Filter::Mine => "open",
        Filter::Closed => "closed",
    };
    let mut args = vec!["issue", "list", "--state", state];
    if filter == Filter::Mine {
        args.extend(["--assignee", "@me"]);
    }
    let limit_str = limit.to_string();
    args.extend(["--limit", &limit_str, "--json", FIELDS]);
    args.into_iter().map(str::to_string).collect()
}

/// Like [`list_args_paginated`] but includes the `body` field for AI excerpts.
pub fn list_args_with_body(filter: Filter, limit: u32) -> Vec<String> {
    const BODY_FIELDS: &str =
        "number,title,state,labels,assignees,author,createdAt,updatedAt,url,body";
    let state = match filter {
        Filter::Open | Filter::Mine => "open",
        Filter::Closed => "closed",
    };
    let mut args = vec!["issue", "list", "--state", state];
    if filter == Filter::Mine {
        args.extend(["--assignee", "@me"]);
    }
    let limit_str = limit.to_string();
    args.extend(["--limit", &limit_str, "--json", BODY_FIELDS]);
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
    /// Issue body, present only when fetched with the body fields variant.
    pub body: Option<String>,
}

/// A GitHub issue or pull request a message points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "number", rename_all = "snake_case")]
pub enum Mention {
    Issue(u64),
    PullRequest(u64),
}

impl Mention {
    /// The GitHub number. Issues and pull requests share one sequence, so
    /// the number identifies the subject inside a repository.
    pub fn number(self) -> u64 {
        match self {
            Self::Issue(number) | Self::PullRequest(number) => number,
        }
    }
}

/// The repository and the issue or pull request a GitHub URL names.
pub fn github_url(url: &str) -> Option<(String, String, Mention)> {
    let path = url
        .trim()
        .split("github.com/")
        .nth(1)?
        .trim_end_matches('/');
    let mut parts = path.split('/');
    let owner = parts.next().filter(|part| !part.is_empty())?;
    let repo = parts.next().filter(|part| !part.is_empty())?;
    let kind = parts.next()?;
    let number = parts.next()?.split(['?', '#']).next()?.parse().ok()?;
    let mention = match kind {
        "issues" => Mention::Issue(number),
        "pull" => Mention::PullRequest(number),
        _ => return None,
    };
    Some((owner.to_string(), repo.to_string(), mention))
}

/// Whether `url` is an issue or pull request of `owner/repo`.
pub fn url_in_repo(url: &str, owner: &str, repo: &str) -> bool {
    github_url(url).is_some_and(|(url_owner, url_repo, _)| {
        url_owner.eq_ignore_ascii_case(owner) && url_repo.eq_ignore_ascii_case(repo)
    })
}

/// `gh` could not find that issue or pull request in the repository.
pub fn unresolved(stderr: &str) -> bool {
    stderr
        .to_lowercase()
        .contains("could not resolve to an issue or pull request")
}

/// Every issue and pull request `text` points at, in order: `issue 208`,
/// `issue #208`, a bare `#208` or an `/issues/208` link are issues; `PR 202`,
/// `PR #202`, `pull request #202` or a `/pull/202` link are pull requests. A
/// hex color (`#123abc`), an anchor (`page#42`) or a plain number is neither.
pub fn mentions(text: &str) -> Vec<Mention> {
    let lower = text.to_lowercase();
    let bytes = lower.as_bytes();
    let starts_word = |at: usize| at == 0 || !bytes[at - 1].is_ascii_alphanumeric();
    let number_at = |from: usize| -> Option<(u64, usize)> {
        let digits = bytes[from..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        let end = from + digits;
        let ends_word = bytes.get(end).is_none_or(|b| !b.is_ascii_alphanumeric());
        let number = lower[from..end].parse().ok()?;
        (digits > 0 && ends_word).then_some((number, end))
    };
    // `word`, then spaces or a `#` (or both), then the number.
    let after_word = |at: usize, word: &str| -> Option<(u64, usize)> {
        if !starts_word(at) || !lower[at..].starts_with(word) {
            return None;
        }
        let mut i = at + word.len();
        while bytes.get(i) == Some(&b' ') {
            i += 1;
        }
        if bytes.get(i) == Some(&b'#') {
            i += 1;
        }
        if i == at + word.len() {
            return None;
        }
        number_at(i)
    };
    let mut found = Vec::new();
    let mut from = 0;
    for (at, _) in lower.char_indices() {
        if at < from {
            continue;
        }
        let rest = &lower[at..];
        let hit = if rest.starts_with("/issues/") {
            number_at(at + "/issues/".len()).map(|(n, end)| (Mention::Issue(n), end))
        } else if rest.starts_with("/pull/") {
            number_at(at + "/pull/".len()).map(|(n, end)| (Mention::PullRequest(n), end))
        } else if let Some((n, end)) = ["issues", "issue"]
            .iter()
            .find_map(|word| after_word(at, word))
        {
            Some((Mention::Issue(n), end))
        } else if let Some((n, end)) = ["pull request", "prs", "pr"]
            .iter()
            .find_map(|word| after_word(at, word))
        {
            Some((Mention::PullRequest(n), end))
        } else if bytes[at] == b'#' && starts_word(at) {
            number_at(at + 1).map(|(n, end)| (Mention::Issue(n), end))
        } else {
            None
        };
        if let Some((mention, end)) = hit {
            found.push(mention);
            from = end;
        }
    }
    found
}

/// What a message is about: the last pull request it names, else the last
/// issue.
pub fn subject(text: &str) -> Option<Mention> {
    let found = mentions(text);
    let last_pull_request = found
        .iter()
        .rev()
        .find(|m| matches!(m, Mention::PullRequest(_)));
    last_pull_request.or(found.last()).copied()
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
    let json = sanitize_json(json);
    if json.is_empty() {
        return Err("gh returned empty output".to_string());
    }
    let raw: RawIssue = serde_json::from_str(json).map_err(|e| e.to_string())?;
    Ok(raw.into_issue())
}

/// The issues in a `gh issue list --json FIELDS` answer.
pub fn parse_issues(json: &str) -> Result<Vec<Issue>, String> {
    let json = sanitize_json(json);
    if json.is_empty() {
        return Err("gh returned empty output".to_string());
    }
    let raw: Vec<RawIssue> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    Ok(raw.into_iter().map(RawIssue::into_issue).collect())
}

/// Strip leading/trailing whitespace and a UTF-8 BOM (\u{FEFF}) prefix so
/// that `serde_json` reliably parses the output even on systems that prepend it.
fn sanitize_json(json: &str) -> &str {
    let trimmed = json.trim();
    trimmed
        .strip_prefix('\u{FEFF}')
        .map(str::trim)
        .unwrap_or(trimmed)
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
    /// Present only when fetched with the body fields variant.
    #[serde(default)]
    body: Option<String>,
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
            body: self.body,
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

/// Shared by the prompt generator and `issue_from_prompt`; keeps the format in sync.
pub const FACTORY_RUN_MARKER: &str = "bbc factory run --issue ";

/// Non-empty, starts alphanumeric, ASCII letters/digits/`-`/`_`/`.` only, not `.` or `..`.
fn is_safe_github_component(s: &str) -> bool {
    !matches!(s, "." | "..")
        && s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Returns `"owner/repo"` only for an exact canonical GitHub issues URL
/// (`https://github.com/{owner}/{repo}/issues/{number}`) with safe components.
fn safe_repo_slug(url: &str, number: u64) -> Option<String> {
    let path = url
        .trim()
        .strip_prefix("https://github.com/")?
        .strip_suffix(&format!("/issues/{number}"))?;
    let (owner, repo) = path.split_once('/')?;
    if is_safe_github_component(owner) && is_safe_github_component(repo) {
        Some(format!("{owner}/{repo}"))
    } else {
        None
    }
}

/// The first prompt of an agent tab opened from `issue`.
///
/// Uses `bbc factory run --issue <n> --repo <owner>/<repo> --progress` when
/// the issue URL is an exact canonical GitHub issues URL with safe components;
/// falls back to the number-only form otherwise.
pub fn agent_prompt(issue: &Issue) -> String {
    let number = issue.number;
    match safe_repo_slug(&issue.url, number) {
        Some(slug) => format!("{FACTORY_RUN_MARKER}{number} --repo {slug} --progress"),
        None => format!("{FACTORY_RUN_MARKER}{number} --progress"),
    }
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
            body: None,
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
    fn list_args_paginated_uses_given_limit() {
        let tail = ["--limit", "200", "--json", FIELDS];
        let with = |head: &[&str]| args(&[head, &tail[..]].concat());
        assert_eq!(
            list_args_paginated(Filter::Open, 200),
            with(&["issue", "list", "--state", "open"])
        );
        assert_eq!(
            list_args_paginated(Filter::Mine, 200),
            with(&["issue", "list", "--state", "open", "--assignee", "@me"])
        );
    }

    #[test]
    fn list_args_with_body_includes_body_field() {
        let result = list_args_with_body(Filter::Open, 100);
        let json_arg = result.iter().find(|a| a.contains("body")).unwrap();
        assert!(
            json_arg.contains("body"),
            "body field must be in --json fields"
        );
        assert!(
            json_arg.contains("title"),
            "title field must still be present"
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

    /// A BOM prefix (\u{FEFF}) that some environments prepend to output must
    /// be silently stripped so the JSON parser sees a clean `[`.
    #[test]
    fn parses_issue_list_with_bom() {
        let with_bom = format!("\u{FEFF}{SAMPLE}");
        let issues = parse_issues(&with_bom).unwrap();
        assert_eq!(issues.len(), 2);
        assert_eq!(issues[0].number, 172);
    }

    /// An empty response (gh wrote nothing to stdout) must return a clear error
    /// rather than a confusing serde "expected value at line 1 column 1".
    #[test]
    fn empty_output_returns_clear_error() {
        let err = parse_issues("").unwrap_err();
        assert!(err.contains("empty"), "got: {err}");
        let err2 = parse_issues("   \n  ").unwrap_err();
        assert!(err2.contains("empty"), "got: {err2}");
    }

    #[test]
    fn finds_the_issues_and_pull_requests_a_message_mentions() {
        use Mention::*;
        assert_eq!(mentions("mirá el issue #208"), vec![Issue(208)]);
        assert_eq!(mentions("Estado del issue 200"), vec![Issue(200)]);
        assert_eq!(
            mentions("look at #12, then #13"),
            vec![Issue(12), Issue(13)]
        );
        assert_eq!(
            mentions("see https://github.com/o/r/issues/199 please"),
            vec![Issue(199)]
        );
        assert_eq!(mentions("Work on GitHub issue #4: title"), vec![Issue(4)]);
        assert_eq!(mentions("review PR #202"), vec![PullRequest(202)]);
        assert_eq!(mentions("Revisión del PR 1329"), vec![PullRequest(1329)]);
        assert_eq!(
            mentions("the pull request #202 is green"),
            vec![PullRequest(202)]
        );
        assert_eq!(
            mentions("https://github.com/o/r/pull/77/files"),
            vec![PullRequest(77)]
        );
        assert_eq!(
            mentions("PR #202 closes #199"),
            vec![PullRequest(202), Issue(199)]
        );
        // A color, a heading, an anchor or a plain number is neither.
        assert_eq!(mentions("use #123abc for the border"), vec![]);
        assert_eq!(mentions("## Plan"), vec![]);
        assert_eq!(mentions("page.html#42"), vec![]);
        assert_eq!(mentions("wait 30 seconds, issues remain"), vec![]);
        assert_eq!(mentions("no numbers here"), vec![]);
    }

    #[test]
    fn a_message_is_about_its_pull_request_else_its_last_issue() {
        use Mention::*;
        assert_eq!(
            subject("mirá el PR 1329 del issue 965"),
            Some(PullRequest(1329))
        );
        assert_eq!(subject("first #12, now look at issue #13"), Some(Issue(13)));
        assert_eq!(subject("hola"), None);
    }

    #[test]
    fn asked_fields_are_ones_gh_2_44_accepts() {
        assert!(!FIELDS.contains("closedByPullRequestsReferences"));
        assert!(FIELDS.contains("title"));
        assert!(FIELDS.contains("url"));
    }

    #[test]
    fn a_github_url_names_its_repository_and_subject() {
        assert_eq!(
            github_url("https://github.com/builberbot/builderbot-cloud/issues/890"),
            Some((
                "builberbot".into(),
                "builderbot-cloud".into(),
                Mention::Issue(890)
            ))
        );
        assert_eq!(
            github_url("https://github.com/o/r/pull/26"),
            Some(("o".into(), "r".into(), Mention::PullRequest(26)))
        );
        assert!(url_in_repo("https://github.com/O/R/issues/890", "o", "r"));
        assert!(!url_in_repo(
            "https://github.com/other/r/issues/890",
            "o",
            "r"
        ));
        assert!(unresolved(
            "GraphQL: Could not resolve to an issue or pull request with the number of 890."
        ));
        assert!(!unresolved("gh: not logged in"));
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
    fn agent_prompt_generates_factory_command() {
        assert_eq!(
            agent_prompt(&issue(172, Vec::new())),
            "bbc factory run --issue 172 --repo o/r --progress"
        );
    }

    #[test]
    fn agent_prompt_fallback_on_missing_or_unsafe_url() {
        let mut i = issue(172, Vec::new());
        let fallback = "bbc factory run --issue 172 --progress";
        for url in [
            "",
            "https://github.com/bad owner/r/issues/172", // unsafe owner
            "https://github.com/o/r/pull/172",           // pull request
            "https://github.com/o/r/issues/999",         // wrong number
            "https://notgithub.com/o/r/issues/172",      // non-GitHub host
            "https://github.com/o/r/issues/172/files",   // trailing path
            "https://github.com/./r/issues/172",         // dot owner
            "https://github.com/../r/issues/172",        // dotdot owner
        ] {
            i.url = url.into();
            assert_eq!(agent_prompt(&i), fallback, "url={url:?}");
        }
    }

    #[test]
    fn mentions_in_factory_command() {
        assert_eq!(
            mentions("bbc factory run --issue 172 --progress"),
            vec![Mention::Issue(172)]
        );
        assert_eq!(
            mentions("bbc factory run --issue 172 --repo o/r --progress"),
            vec![Mention::Issue(172)]
        );
    }
}
