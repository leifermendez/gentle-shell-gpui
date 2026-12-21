//! The GitHub CLI for the Issues pane: `gh` run in the folder, its answer or
//! why it failed. Call everything here off the UI thread. Credentials are
//! never prompted for (there is no terminal to answer), so a repository that
//! needs a sign-in fails with `gh`'s own message instead.

use std::path::Path;
use std::process::Stdio;
use std::sync::LazyLock;

use gentle_core::git::issues::{GhError, Issue, classify_error};
use gentle_core::git::pull_request::PullRequest;
use regex::Regex;

/// `gh` with `args` in `cwd`, its standard output when it succeeds.
pub fn run(cwd: &Path, args: &[&str]) -> Result<String, GhError> {
    let argv: Vec<&str> = std::iter::once("gh").chain(args.iter().copied()).collect();
    let mut command = match crate::features::backend::in_folder(cwd, &argv) {
        Some(command) => command,
        None => {
            let mut command = pi_rpc::command("gh");
            command.args(args).current_dir(cwd);
            command
        }
    };
    let out = command
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        // Forced color can override NO_COLOR even with redirected stdout.
        .env_remove("CLICOLOR_FORCE")
        .env_remove("FORCE_COLOR")
        .env_remove("GH_FORCE_TTY")
        .env("CLICOLOR", "0")
        .env("NO_COLOR", "1")
        .env("GH_PAGER", "")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| GhError::Other(format!("gh: {e}")))?;
    answer(
        out.status.success(),
        &String::from_utf8_lossy(&out.stdout),
        &String::from_utf8_lossy(&out.stderr),
    )
}

/// `args` as the borrowed slice [`run`] takes.
pub fn args(args: &[String]) -> Vec<&str> {
    args.iter().map(String::as_str).collect()
}

/// The pull request `target` names in `cwd` (its number, or the branch it
/// heads), when `gh` knows one: a branch with none, or a `gh` that can't
/// answer, has none to show.
pub fn pull_request(cwd: &Path, target: &str) -> Option<PullRequest> {
    let args = gentle_core::git::pull_request::view_args(target);
    let answer = run(cwd, &self::args(&args)).ok()?;
    gentle_core::git::pull_request::parse(&answer).ok()
}

/// Issue `number` of the repository in `cwd`, when `gh` can read it.
pub fn issue(cwd: &Path, number: u64) -> Option<Issue> {
    issue_read(cwd, number).ok()
}

/// Issue `number`, or why `gh` could not read it.
pub fn issue_read(cwd: &Path, number: u64) -> Result<Issue, GhError> {
    let args = gentle_core::git::issues::view_args(number);
    let answer = run(cwd, &self::args(&args))?;
    gentle_core::git::issues::parse_issue(&answer).map_err(GhError::Other)
}

/// The pull request `target` names, or why `gh` could not read it.
pub fn pull_request_read(cwd: &Path, target: &str) -> Result<PullRequest, GhError> {
    let args = gentle_core::git::pull_request::view_args(target);
    let answer = run(cwd, &self::args(&args))?;
    gentle_core::git::pull_request::parse(&answer).map_err(GhError::Other)
}

/// A bounded, read-only page for one known local run. Let gh discard
/// unrelated comments before they enter the app, including other authors.
pub fn factory_receipts(cwd: &Path, owner: &str, repo: &str, number: u64) -> Option<String> {
    run(cwd, &[
        "api", "graphql",
        "-f", "query=query($owner:String!,$repo:String!,$number:Int!){repository(owner:$owner,name:$repo){issue(number:$number){comments(last:50){nodes{viewerDidAuthor url body}}}}}",
        "-f", &format!("owner={owner}"),
        "-f", &format!("repo={repo}"),
        "-F", &format!("number={number}"),
        "--jq", r#".data.repository.issue.comments.nodes | map(select(.viewerDidAuthor and (.body | startswith("<!-- bbc.orchestrator/v1 "))))"#,
    ]).ok()
}

/// What a finished `gh` means: its output, or why it failed, in its own
/// words (its standard error, else its standard output).
fn answer(success: bool, stdout: &str, stderr: &str) -> Result<String, GhError> {
    if success {
        let clean = stdout.strip_prefix('\u{FEFF}').unwrap_or(stdout);
        // A remote gh may still color JSON. Match only raw terminal styling;
        // escapes inside JSON strings are encoded and must survive unchanged.
        static SGR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;]*m").unwrap());
        return Ok(SGR.replace_all(clean, "").into_owned());
    }
    let message = if stderr.trim().is_empty() {
        stdout
    } else {
        stderr
    };
    Err(classify_error(message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_successful_run_answers_its_output() {
        assert_eq!(answer(true, "[]\n", "").unwrap(), "[]\n".to_string());
    }

    #[test]
    fn colored_gh_output_preserves_issue_text_and_json_escapes() {
        let output = concat!(
            "\u{feff}\x1b[1;37m[\x1b[0m{",
            "\"number\":\x1b[36m27\x1b[m,",
            "\"title\":\x1b[32m\"Revisión 🧪 \\u001b[31m\"\x1b[0m,",
            "\"state\":\"OPEN\"}\x1b[1;37m]\x1b[0m\n"
        );
        let clean = answer(true, output, "").unwrap();
        let issues = gentle_core::git::issues::parse_issues(&clean).unwrap();
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].number, 27);
        assert_eq!(issues[0].title, "Revisión 🧪 \x1b[31m");
    }

    #[test]
    fn colored_gh_output_does_not_hide_non_json_prefixes() {
        let clean = answer(true, "\x1b[31mwarning\x1b[0m\n[]", "").unwrap();
        assert!(gentle_core::git::issues::parse_issues(&clean).is_err());
    }

    #[test]
    fn a_signed_out_gh_asks_for_a_login() {
        assert_eq!(
            answer(
                false,
                "",
                "To get started with GitHub CLI, please run:  gh auth login\n"
            ),
            Err(GhError::NotLoggedIn)
        );
        assert_eq!(
            answer(
                false,
                "",
                "You are not logged into any GitHub hosts. To log in, run: gh auth login"
            ),
            Err(GhError::NotLoggedIn)
        );
    }

    #[test]
    fn another_failure_keeps_ghs_message() {
        assert_eq!(
            answer(false, "", "  GraphQL: Could not resolve to a Repository\n"),
            Err(GhError::Other(
                "GraphQL: Could not resolve to a Repository".into()
            ))
        );
        // No standard error: the answer itself says why.
        assert_eq!(
            answer(false, "no issues\n", " \n"),
            Err(GhError::Other("no issues".into()))
        );
    }
}
