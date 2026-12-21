//! LAYER: Domain
//! The issues and pull requests a conversation works on, for its floating
//! card: what the user's messages name, the agent's `gh issue` / `gh pr`
//! commands, the links `gh` prints when it creates one, the links in the
//! agent's answers, and the branches the conversation creates or switches
//! to. The conversation's list, the ones the user removed and the one shown
//! are kept per conversation in a [`Record`].

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::issues::{self, Mention};
use crate::transcript::{Block, Item, ToolStatus};

/// One issue or pull request a conversation points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub mention: Mention,
    /// The user message (counted from 0) that names it; `None` when the
    /// agent's work points at it.
    pub user: Option<usize>,
    /// The `(owner, repository)` a link or a `--repo` names; `None` for the
    /// conversation's own repository.
    pub repo: Option<(String, String)>,
}

impl Seen {
    /// Whether it belongs to `repo`, the folder's GitHub repository: a link
    /// to another one, or one when the folder has none, does not.
    pub fn in_repo(&self, repo: Option<(&str, &str)>) -> bool {
        match (&self.repo, repo) {
            (None, _) => true,
            (Some((owner, name)), Some((o, n))) => {
                owner.eq_ignore_ascii_case(o) && name.eq_ignore_ascii_case(n)
            }
            (Some(_), None) => false,
        }
    }
}

/// Where the search of a conversation's items stopped: only the items added
/// since are searched again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Scanner {
    next: usize,
    users: usize,
}

impl Scanner {
    /// What the settled items added since the last call point at, in order.
    /// An item still being written (a running tool, a streaming answer) and
    /// the ones after it wait for the next call; fewer items than were
    /// searched (a compacted conversation) start over.
    pub fn scan(&mut self, items: &[Item]) -> Vec<Seen> {
        if items.len() < self.next {
            *self = Self::default();
        }
        let mut seen = Vec::new();
        for item in &items[self.next..] {
            if !settled(item) {
                break;
            }
            match item {
                Item::User { text, .. } => {
                    seen.extend(user_seen(text, self.users));
                    self.users += 1;
                }
                Item::Assistant { blocks, .. } => {
                    for block in blocks {
                        if let Block::Text(text) = block {
                            seen.extend(links(text).into_iter().map(Link::seen));
                        }
                    }
                }
                Item::Tool {
                    name, args, output, ..
                } if name == "bash" => {
                    if let Some(command) = args.get("command").and_then(|c| c.as_str()) {
                        seen.extend(command_seen(command, output));
                    }
                }
                Item::Shell {
                    command, output, ..
                } => seen.extend(command_seen(command, output)),
                _ => {}
            }
            self.next += 1;
        }
        seen
    }

    /// The user messages searched so far.
    pub fn users(&self) -> usize {
        self.users
    }
}

fn settled(item: &Item) -> bool {
    match item {
        Item::Assistant { streaming, .. } => !streaming,
        Item::Tool { status, .. } => *status != ToolStatus::Running,
        Item::Shell { running, .. } => !running,
        _ => true,
    }
}

/// A user message: its links, then what the rest names, its subject (the
/// last pull request, else the last issue) last.
fn user_seen(text: &str, user: usize) -> Vec<Seen> {
    let found = links(text);
    let mut rest = text.to_string();
    for link in found.iter().rev() {
        rest.replace_range(link.start..link.end, &" ".repeat(link.end - link.start));
    }
    let mut named = issues::mentions(&rest);
    if let Some(subject) = issues::subject(&rest) {
        named.retain(|m| *m != subject);
        named.push(subject);
    }
    let user = Some(user);
    found
        .into_iter()
        .map(|link| Seen {
            user,
            ..link.seen()
        })
        .chain(named.into_iter().map(|mention| Seen {
            mention,
            user,
            repo: None,
        }))
        .collect()
}

struct Link {
    owner: String,
    name: String,
    mention: Mention,
    start: usize,
    end: usize,
}

impl Link {
    fn seen(self) -> Seen {
        Seen {
            mention: self.mention,
            user: None,
            repo: Some((self.owner, self.name)),
        }
    }
}

/// Every `github.com/<owner>/<repository>/issues/<n>` and `…/pull/<n>` in
/// `text`.
fn links(text: &str) -> Vec<Link> {
    const HOST: &str = "github.com/";
    let part = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find(HOST) {
        let start = from + at;
        from = start + HOST.len();
        let mut parts = text[from..].splitn(4, '/');
        let (Some(owner), Some(name), Some(kind), Some(tail)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
        let ends_word = tail[digits..]
            .bytes()
            .next()
            .is_none_or(|b| !b.is_ascii_alphanumeric());
        let (true, true, true, Ok(number)) =
            (part(owner), part(name), ends_word, tail[..digits].parse())
        else {
            continue;
        };
        let mention = match kind {
            "issues" => Mention::Issue(number),
            "pull" => Mention::PullRequest(number),
            _ => continue,
        };
        let end = from + owner.len() + name.len() + kind.len() + 3 + digits;
        found.push(Link {
            owner: owner.to_string(),
            name: name.to_string(),
            mention,
            start,
            end,
        });
        from = end;
    }
    found
}

/// What a shell command points at: each `gh issue|pr <verb> <n>` and each
/// branch a `git` creates or switches to that names an issue. The `output`
/// counts only for `gh issue create` and `gh pr create`, which print the
/// link of what they created.
fn command_seen(command: &str, output: &str) -> Vec<Seen> {
    let mut seen = Vec::new();
    for segment in command.split(['\n', ';', '|', '&']) {
        let words: Vec<&str> = segment
            .split_whitespace()
            .map(|w| w.trim_matches(['"', '\'', '`', '(', ')']))
            .filter(|w| !w.is_empty())
            .collect();
        if let Some(at) = words.iter().position(|w| *w == "gh") {
            seen.extend(gh_seen(&words[at + 1..], output));
        }
        if let Some(at) = words.iter().position(|w| *w == "git") {
            seen.extend(git_branch(&words[at + 1..]).into_iter().flat_map(|branch| {
                issues::branch_issue_numbers(branch)
                    .into_iter()
                    .map(|n| Seen {
                        mention: Mention::Issue(n),
                        user: None,
                        repo: None,
                    })
            }));
        }
    }
    seen
}

/// `gh` flags whose value is the next word.
const GH_VALUE_FLAGS: &[&str] = &[
    "-R",
    "--repo",
    "--json",
    "-q",
    "--jq",
    "-t",
    "--template",
    "--title",
    "-b",
    "--body",
    "-F",
    "--body-file",
    "-B",
    "--base",
    "-H",
    "--head",
    "-l",
    "--label",
    "-a",
    "--assignee",
    "-m",
    "--milestone",
    "-L",
    "--limit",
    "-i",
    "--interval",
    "-s",
    "--state",
    "-A",
    "--author",
    "-p",
    "--project",
    "-r",
    "--reviewer",
    "--add-label",
    "--remove-label",
    "--name",
    "-n",
];

fn gh_seen(words: &[&str], output: &str) -> Vec<Seen> {
    let (Some(&kind), Some(&verb)) = (words.first(), words.get(1)) else {
        return Vec::new();
    };
    if !matches!(kind, "issue" | "pr") || matches!(verb, "list" | "status" | "search") {
        return Vec::new();
    }
    let mut repo = None;
    let mut target = None;
    let mut rest = words[2..].iter();
    while let Some(&word) = rest.next() {
        if let Some(value) = word.strip_prefix("--repo=") {
            repo = Some(value);
        } else if matches!(word, "-R" | "--repo") {
            repo = rest.next().copied();
        } else if GH_VALUE_FLAGS.contains(&word) {
            rest.next();
        } else if !word.starts_with('-') && target.is_none() {
            target = Some(word);
        }
    }
    let repo = repo.and_then(owner_and_name);
    if verb == "create" {
        return links(output)
            .into_iter()
            .map(Link::seen)
            .filter(|s| repo.is_none() || s.repo == repo)
            .collect();
    }
    let Some(target) = target else {
        return Vec::new();
    };
    if let Some(link) = links(target).into_iter().next() {
        return vec![link.seen()];
    }
    let Ok(number) = target.trim_start_matches('#').parse() else {
        return Vec::new();
    };
    let mention = if kind == "pr" {
        Mention::PullRequest(number)
    } else {
        Mention::Issue(number)
    };
    vec![Seen {
        mention,
        user: None,
        repo,
    }]
}

/// `owner/name`, or a GitHub URL of the repository.
fn owner_and_name(value: &str) -> Option<(String, String)> {
    let path = value
        .trim_end_matches('/')
        .rsplit_once("github.com/")
        .map_or(value, |(_, path)| path);
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, name) = path.split_once('/')?;
    (!owner.is_empty() && !name.is_empty() && !name.contains('/'))
        .then(|| (owner.to_string(), name.to_string()))
}

/// The branch `git checkout -b`, `git switch [-c]` or `git worktree add -b`
/// creates or switches to. A bare `git checkout <x>` may name a file: it
/// does not count.
fn git_branch<'a>(words: &[&'a str]) -> Option<&'a str> {
    let mut at = 0;
    while let Some(word) = words.get(at).filter(|w| w.starts_with('-')) {
        at += if matches!(*word, "-C" | "-c") { 2 } else { 1 };
    }
    let after = |flags: &[&str], from: usize| {
        let i = words[from..].iter().position(|w| flags.contains(w))?;
        words.get(from + i + 1).copied()
    };
    match *words.get(at)? {
        "checkout" => after(&["-b", "-B"], at + 1),
        "switch" => after(&["-c", "-C", "--create"], at + 1).or_else(|| {
            words[at + 1..]
                .iter()
                .find(|w| !w.starts_with('-'))
                .copied()
        }),
        "worktree" if words.get(at + 1) == Some(&"add") => after(&["-b", "-B"], at + 2),
        _ => None,
    }
}

/// A removed issue or pull request, and how many user messages there were
/// then: only a later one naming it brings it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Removed {
    pub mention: Mention,
    pub after: usize,
}

/// A conversation's issues and pull requests, in the order they first came
/// up, the ones the user removed, and the one the card shows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    #[serde(default)]
    pub subjects: Vec<Mention>,
    #[serde(default)]
    pub removed: Vec<Removed>,
    #[serde(default)]
    pub selected: Option<Mention>,
}

impl Record {
    /// Add what `seen` points at that the record lacks: the newest one
    /// becomes the one shown. A removed one stays out unless a user message
    /// written after its removal names it. Whether anything changed.
    pub fn absorb(&mut self, seen: &[Seen]) -> bool {
        let mut changed = false;
        for s in seen {
            if let Some(i) = self
                .removed
                .iter()
                .position(|r| r.mention.number() == s.mention.number())
            {
                if !s.user.is_some_and(|user| user >= self.removed[i].after) {
                    continue;
                }
                self.removed.remove(i);
            }
            if let Some(i) = self
                .subjects
                .iter()
                .position(|mention| mention.number() == s.mention.number())
            {
                // The same GitHub number is one subject. A later, explicit
                // pull request replaces an earlier bare issue mention.
                if self.subjects[i] != s.mention && matches!(s.mention, Mention::PullRequest(_)) {
                    let previous = self.subjects[i];
                    self.subjects[i] = s.mention;
                    if self.selected == Some(previous) {
                        self.selected = Some(s.mention);
                    }
                    changed = true;
                }
                continue;
            }
            self.subjects.push(s.mention);
            self.selected = Some(s.mention);
            changed = true;
        }
        changed
    }

    /// Remove `mention`, `users` user messages into the conversation; the
    /// card turns to the newest one left.
    pub fn remove(&mut self, mention: Mention, users: usize) -> bool {
        let Some(i) = self
            .subjects
            .iter()
            .position(|m| m.number() == mention.number())
        else {
            return false;
        };
        let mention = self.subjects.remove(i);
        self.removed
            .retain(|r| r.mention.number() != mention.number());
        self.removed.push(Removed {
            mention,
            after: users,
        });
        if self
            .selected
            .is_some_and(|selected| selected.number() == mention.number())
        {
            self.selected = self.subjects.last().copied();
        }
        true
    }

    /// Show `mention`, one of the record's.
    pub fn select(&mut self, mention: Mention) -> bool {
        let Some(&kept) = self
            .subjects
            .iter()
            .find(|kept| kept.number() == mention.number())
        else {
            return false;
        };
        if self.selected == Some(kept) {
            return false;
        }
        self.selected = Some(kept);
        true
    }

    /// The one the card shows.
    pub fn current(&self) -> Option<Mention> {
        self.selected
            .and_then(|selected| {
                self.subjects
                    .iter()
                    .copied()
                    .find(|mention| mention.number() == selected.number())
            })
            .or_else(|| self.subjects.last().copied())
    }

    /// Rewrite `from` to the subject GitHub actually has, keeping its place.
    pub fn resolve(&mut self, from: Mention, to: Mention) -> bool {
        if from.number() != to.number() {
            return false;
        }
        let Some(i) = self
            .subjects
            .iter()
            .position(|mention| mention.number() == from.number())
        else {
            return false;
        };
        if self.subjects[i] == to {
            return false;
        }
        self.subjects[i] = to;
        if self
            .selected
            .is_some_and(|selected| selected.number() == to.number())
        {
            self.selected = Some(to);
        }
        true
    }

    /// Drop `mention` without recording a removal: GitHub does not have it
    /// in this repository, so a later read may find it again.
    pub fn discard(&mut self, mention: Mention) -> bool {
        let before = self.subjects.len();
        self.subjects
            .retain(|kept| kept.number() != mention.number());
        if self.subjects.len() == before {
            return false;
        }
        if self
            .selected
            .is_some_and(|selected| selected.number() == mention.number())
        {
            self.selected = self.subjects.last().copied();
        }
        true
    }

    /// One subject per GitHub number. The first mention keeps its place; a
    /// pull request wins over an issue of the same number.
    pub fn unique(&mut self) {
        let mut kept: Vec<Mention> = Vec::new();
        for mention in self.subjects.drain(..) {
            if let Some(existing) = kept
                .iter_mut()
                .find(|kept| kept.number() == mention.number())
            {
                if matches!(mention, Mention::PullRequest(_)) {
                    *existing = mention;
                }
            } else {
                kept.push(mention);
            }
        }
        self.subjects = kept;
        if let Some(selected) = self.selected {
            self.selected = self
                .subjects
                .iter()
                .copied()
                .find(|mention| mention.number() == selected.number());
        }
    }

    /// Add what `newer` (gathered before this record was read) holds: its
    /// removals and its subjects win, and so does the one it shows.
    pub fn merge(&mut self, newer: Record) {
        for removed in newer.removed {
            self.subjects
                .retain(|m| m.number() != removed.mention.number());
            self.removed
                .retain(|r| r.mention.number() != removed.mention.number());
            self.removed.push(removed);
        }
        for mention in newer.subjects {
            if !self
                .subjects
                .iter()
                .any(|kept| kept.number() == mention.number())
            {
                self.removed
                    .retain(|r| r.mention.number() != mention.number());
                self.subjects.push(mention);
            }
        }
        self.selected = newer.selected.or(self.selected);
        self.unique();
    }
}

/// The record's file name for the conversation stored in `session_file`.
pub fn record_name(session_file: &Path) -> Option<String> {
    let stem = session_file.file_stem()?.to_str()?;
    (!stem.is_empty()).then(|| format!("{stem}.json"))
}

/// The record at `path`; a missing or unreadable one is empty.
pub fn load(path: &Path) -> Record {
    let mut record: Record = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    record.unique();
    record
}

/// Write `record` to `path`, creating its folder; through a temporary file
/// of its own, so a reader never finds half of it and two writers never
/// share one.
pub fn save(path: &Path, record: &Record) -> std::io::Result<()> {
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_string(record).map_err(std::io::Error::other)?;
    let write = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let partial = path.with_extension(format!("json.{}-{write}.partial", std::process::id()));
    std::fs::write(&partial, text)?;
    std::fs::rename(&partial, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Mention::*;
    use serde_json::json;

    fn user(text: &str) -> Item {
        Item::User {
            text: text.into(),
            images: Vec::new(),
        }
    }

    fn agent(text: &str) -> Item {
        Item::Assistant {
            blocks: vec![Block::Text(text.into())],
            streaming: false,
            error: None,
        }
    }

    fn bash(command: &str, output: &str, status: ToolStatus) -> Item {
        Item::Tool {
            call_id: "c".into(),
            name: "bash".into(),
            args: json!({ "command": command }),
            status,
            output: output.into(),
            images: Vec::new(),
            details: serde_json::Value::Null,
            duration_ms: None,
        }
    }

    fn ran(command: &str) -> Item {
        bash(command, "", ToolStatus::Done)
    }

    fn mentions(items: &[Item]) -> Vec<Mention> {
        Scanner::default()
            .scan(items)
            .into_iter()
            .map(|s| s.mention)
            .collect()
    }

    fn repo(owner: &str, name: &str) -> Option<(String, String)> {
        Some((owner.into(), name.into()))
    }

    #[test]
    fn user_messages_name_issues_and_pull_requests() {
        let seen = Scanner::default().scan(&[user("mirá el issue #208"), user("hola")]);
        assert_eq!(
            seen,
            vec![Seen {
                mention: Issue(208),
                user: Some(0),
                repo: None
            }]
        );
        // The message's subject comes last: the card turns to it.
        assert_eq!(
            mentions(&[user("revisá el PR 202, cierra el issue 199")]),
            vec![Issue(199), PullRequest(202)]
        );
    }

    #[test]
    fn a_link_in_a_user_message_carries_its_repository() {
        let seen =
            Scanner::default().scan(&[user("como https://github.com/x/y/issues/5 pero el #208")]);
        assert_eq!(
            seen,
            vec![
                Seen {
                    mention: Issue(5),
                    user: Some(0),
                    repo: repo("x", "y")
                },
                Seen {
                    mention: Issue(208),
                    user: Some(0),
                    repo: None
                },
            ]
        );
    }

    #[test]
    fn agent_gh_commands_point_at_their_issue_or_pull_request() {
        let seen =
            Scanner::default().scan(&[ran("gh issue view 303 --repo o/r --json number,url,title")]);
        assert_eq!(
            seen,
            vec![Seen {
                mention: Issue(303),
                user: None,
                repo: repo("o", "r")
            }]
        );
        assert_eq!(
            mentions(&[
                ran("gh pr checks --watch --interval 20 150 2>&1; printf done"),
                ran("cd app && gh pr merge 174 --squash --delete-branch"),
                ran("gh pr view https://github.com/o/r/pull/9"),
                ran("gh issue comment #41 --body 'fixed in #77'"),
            ]),
            vec![
                PullRequest(150),
                PullRequest(174),
                PullRequest(9),
                Issue(41)
            ]
        );
    }

    #[test]
    fn listing_and_searching_point_at_nothing() {
        assert_eq!(
            mentions(&[
                bash(
                    "gh issue list --repo o/r --limit 100 --json url",
                    "https://github.com/o/r/issues/1 https://github.com/o/r/issues/2",
                    ToolStatus::Done,
                ),
                ran("gh pr status"),
                ran("gh pr view --json url"),
            ]),
            Vec::<Mention>::new()
        );
    }

    #[test]
    fn created_issues_and_pull_requests_come_from_their_link() {
        let seen = Scanner::default().scan(&[
            bash(
                "gh issue create --repo o/r --title 'x' --body 'see #12'",
                "Creating issue in o/r\n\nhttps://github.com/o/r/issues/303\n",
                ToolStatus::Done,
            ),
            bash(
                "gh pr create --base main --fill",
                "https://github.com/o/r/pull/304\n",
                ToolStatus::Done,
            ),
        ]);
        assert_eq!(
            seen.iter().map(|s| s.mention).collect::<Vec<_>>(),
            vec![Issue(303), PullRequest(304)]
        );
        assert!(seen.iter().all(|s| s.repo == repo("o", "r")));
    }

    #[test]
    fn branches_created_or_switched_to_name_their_issue() {
        assert_eq!(
            mentions(&[
                ran("git checkout -b feat/208-login"),
                ran("git switch -c fix/templates-preview"),
                ran("git switch issue-12"),
                ran("git -C ../x worktree add -b feat/140-receipt ../wt main"),
                ran("git checkout src/99-notes.rs"),
            ]),
            vec![Issue(208), Issue(12), Issue(140)]
        );
    }

    #[test]
    fn the_agent_text_counts_only_links() {
        let seen = Scanner::default().scan(&[agent(
            "Listo, abrí https://github.com/o/r/pull/304 y quedó el #12.",
        )]);
        assert_eq!(
            seen,
            vec![Seen {
                mention: PullRequest(304),
                user: None,
                repo: repo("o", "r")
            }]
        );
    }

    #[test]
    fn a_user_shell_command_counts_like_the_agent_one() {
        let shell = Item::Shell {
            command: "gh pr view 5".into(),
            output: String::new(),
            exit_code: Some(0),
            running: false,
        };
        assert_eq!(mentions(&[shell]), vec![PullRequest(5)]);
    }

    #[test]
    fn a_running_tool_waits_until_it_settles() {
        let mut scanner = Scanner::default();
        let mut items = vec![
            bash("gh issue create --title x", "", ToolStatus::Running),
            user("y el issue #7"),
        ];
        assert!(scanner.scan(&items).is_empty());
        items[0] = bash(
            "gh issue create --title x",
            "https://github.com/o/r/issues/6",
            ToolStatus::Done,
        );
        let found: Vec<_> = scanner
            .scan(&items)
            .into_iter()
            .map(|s| s.mention)
            .collect();
        assert_eq!(found, vec![Issue(6), Issue(7)]);
        assert_eq!(scanner.users(), 1);
        assert!(scanner.scan(&items).is_empty(), "nothing new");
    }

    #[test]
    fn fewer_items_start_the_search_over() {
        let mut scanner = Scanner::default();
        scanner.scan(&[user("hola"), user("issue #3")]);
        let found = scanner.scan(&[user("el PR 9")]);
        assert_eq!(found[0].mention, PullRequest(9));
        assert_eq!(found[0].user, Some(0));
    }

    #[test]
    fn only_the_folder_repository_counts() {
        let own = Seen {
            mention: Issue(1),
            user: None,
            repo: repo("Owner", "Repo"),
        };
        assert!(own.in_repo(Some(("owner", "repo"))));
        assert!(!own.in_repo(Some(("other", "repo"))));
        assert!(!own.in_repo(None));
        let implicit = Seen { repo: None, ..own };
        assert!(implicit.in_repo(None));
        assert!(implicit.in_repo(Some(("other", "repo"))));
    }

    fn by_agent(mention: Mention) -> Seen {
        Seen {
            mention,
            user: None,
            repo: None,
        }
    }

    fn by_user(mention: Mention, user: usize) -> Seen {
        Seen {
            mention,
            user: Some(user),
            repo: None,
        }
    }

    #[test]
    fn the_record_keeps_every_subject_and_shows_the_newest() {
        let mut record = Record::default();
        assert!(record.absorb(&[by_agent(Issue(303)), by_agent(PullRequest(304))]));
        assert_eq!(record.subjects, vec![Issue(303), PullRequest(304)]);
        assert_eq!(record.current(), Some(PullRequest(304)));
        // One already there does not move the card.
        assert!(record.select(Issue(303)));
        assert!(!record.absorb(&[by_agent(PullRequest(304))]));
        assert_eq!(record.current(), Some(Issue(303)));
        assert!(!record.select(Issue(999)), "only one of the record's");
    }

    #[test]
    fn the_same_github_number_is_kept_once() {
        let mut record = Record::default();
        assert!(record.absorb(&[by_agent(Issue(890))]));
        assert!(record.absorb(&[by_agent(Issue(890)), by_agent(PullRequest(890))]));
        assert_eq!(record.subjects, vec![PullRequest(890)]);
        assert_eq!(record.current(), Some(PullRequest(890)));
        record.subjects = vec![Issue(890), PullRequest(890)];
        record.selected = Some(Issue(890));
        record.unique();
        assert_eq!(record.subjects, vec![PullRequest(890)]);
        assert_eq!(record.current(), Some(PullRequest(890)));
        assert!(record.discard(PullRequest(890)));
        assert!(record.subjects.is_empty());
    }

    #[test]
    fn a_removed_subject_comes_back_only_when_a_later_message_names_it() {
        let mut record = Record::default();
        record.absorb(&[by_user(Issue(12), 0), by_agent(PullRequest(30))]);
        assert!(record.remove(PullRequest(30), 2));
        assert_eq!(record.subjects, vec![Issue(12)]);
        assert_eq!(record.current(), Some(Issue(12)));
        // The agent touching it again, or an earlier message read again (a
        // restored conversation), keeps it out.
        assert!(!record.absorb(&[by_agent(PullRequest(30)), by_user(PullRequest(30), 1)]));
        assert_eq!(record.subjects, vec![Issue(12)]);
        // A message written after the removal brings it back, shown.
        assert!(record.absorb(&[by_user(PullRequest(30), 2)]));
        assert_eq!(record.subjects, vec![Issue(12), PullRequest(30)]);
        assert_eq!(record.current(), Some(PullRequest(30)));
        assert!(record.removed.is_empty());
        assert!(!record.remove(Issue(99), 3), "not one of the record's");
    }

    #[test]
    fn a_record_read_late_keeps_what_was_gathered_meanwhile() {
        let mut stored = Record::default();
        stored.absorb(&[by_agent(Issue(1)), by_agent(Issue(2))]);
        stored.remove(Issue(2), 0);
        let mut gathered = Record::default();
        gathered.absorb(&[by_agent(Issue(1)), by_agent(PullRequest(3))]);
        gathered.remove(Issue(1), 4);
        stored.merge(gathered);
        assert_eq!(stored.subjects, vec![PullRequest(3)]);
        assert_eq!(stored.current(), Some(PullRequest(3)));
        let removed: Vec<_> = stored.removed.iter().map(|r| r.mention).collect();
        assert_eq!(removed, vec![Issue(2), Issue(1)]);
    }

    #[test]
    fn a_record_survives_on_disk() {
        let dir = std::env::temp_dir().join(format!(
            "work-subjects-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let name = record_name(Path::new("/s/2026-10-17T10-05_01a1.jsonl")).unwrap();
        assert_eq!(name, "2026-10-17T10-05_01a1.json");
        let path = dir.join("work-cards").join(name);
        assert_eq!(load(&path), Record::default(), "none yet");
        let mut record = Record::default();
        record.absorb(&[by_agent(Issue(303)), by_agent(PullRequest(304))]);
        record.remove(Issue(303), 1);
        save(&path, &record).unwrap();
        assert_eq!(load(&path), record);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains(r#"{"kind":"pull_request","number":304}"#),
            "{text}"
        );
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(load(&path), Record::default(), "unreadable reads as empty");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
