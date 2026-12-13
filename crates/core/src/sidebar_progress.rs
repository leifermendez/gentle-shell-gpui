//! LAYER: Domain
//! BigO: O(n) score:3
//! keywords: [ThreadState, Card, Filter, Counts, Inbox, Fold]
//! GOAL: Turn each thread's plain facts into what the sidebar shows, with no text and no IO.
//! Per-thread progress in the sidebar (`odd/tasks/22-sidebar-progress-v2.md`):
//! what a thread is doing ([`ThreadState`]), its card's second line, bar and
//! clock ([`card`], [`elapsed`], [`overdue`]), and how the list groups
//! threads: the tabs and their counts ([`Filter`], [`Counts`]), a
//! workspace's state dots ([`dots`]), the needs-you inbox ([`inbox`]) and
//! finished threads folded away ([`fold`]). Values only: the view names
//! them from the locale catalogs.

use crate::gentle_state::ODD_PHASES;
use crate::todo_view::Progress;
use crate::tools::TodoTask;

/// Past this long stuck, the inbox makes the time stand out.
pub const OVERDUE_MS: u64 = 30 * MINUTE_MS;

const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
const DAY_MS: u64 = 24 * HOUR_MS;

/// What a thread is doing, the icon on its card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadState {
    InProgress,
    /// An open dialog waits for the person.
    Waiting,
    /// A task is blocked or the tab failed.
    Blocked,
    Done,
    /// No todo list and nothing running.
    NoPlan,
}

impl ThreadState {
    /// Waiting or blocked: the thread needs the person.
    pub fn stuck(self) -> bool {
        matches!(self, ThreadState::Waiting | ThreadState::Blocked)
    }
}

/// The plain facts a thread's card comes from.
#[derive(Debug, Clone, Copy, Default)]
pub struct Thread<'a> {
    pub running: bool,
    pub failed: bool,
    /// The title of the dialog waiting for the person, if one is open.
    pub dialog: Option<&'a str>,
    /// The agent's todo list; empty when it has none.
    pub tasks: &'a [TodoTask],
    /// When the dialog opened or the block began, in ms.
    pub stuck_since: Option<u64>,
    /// The tab's last activity, in ms.
    pub last_active: Option<u64>,
}

/// The card's second line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// The task the agent works on or takes next.
    Next(String),
    /// Why the thread is stuck: the dialog's title or the block's note.
    Reason(String),
}

/// What a thread's card shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub state: ThreadState,
    pub line: Option<Line>,
    /// Settled tasks and the list's length; none without a list.
    pub bar: Option<(usize, usize)>,
    /// The moment the card's clock counts from, in ms.
    pub since: Option<u64>,
}

/// A thread's card. An open dialog comes before a block: answering it is
/// the one thing the person can do right away, and both reach the inbox.
pub fn card(thread: &Thread) -> Card {
    let progress = Progress::of(thread.tasks);
    let blocked_task = || thread.tasks.iter().find(|t| t.status == "blocked");
    let state = if thread.dialog.is_some() {
        ThreadState::Waiting
    } else if progress.blocked > 0 || thread.failed {
        ThreadState::Blocked
    } else if progress.finished() && !thread.running {
        ThreadState::Done
    } else if thread.running || progress.total > 0 {
        ThreadState::InProgress
    } else {
        ThreadState::NoPlan
    };
    let filled = |text: &str| {
        Some(text.trim())
            .filter(|t| !t.is_empty())
            .map(str::to_string)
    };
    let line = match state {
        ThreadState::Waiting => thread.dialog.and_then(filled).map(Line::Reason),
        ThreadState::Blocked => blocked_task()
            .and_then(|t| {
                t.note
                    .as_deref()
                    .and_then(filled)
                    .or_else(|| filled(&t.title))
            })
            .map(Line::Reason),
        ThreadState::InProgress => crate::todo_view::current(thread.tasks)
            .and_then(|t| filled(&t.title))
            .map(Line::Next),
        ThreadState::Done | ThreadState::NoPlan => None,
    };
    let since = if state.stuck() {
        thread.stuck_since.or(thread.last_active)
    } else {
        thread.last_active
    };
    Card {
        state,
        line,
        bar: bar(progress),
        since,
    }
}

/// The stage dots under the shown thread: one per ODD phase.
pub const STAGES: usize = ODD_PHASES.len();

/// Which stage dot the phase lights; none for no or an unknown phase.
pub fn stage(phase: Option<&str>) -> Option<usize> {
    let phase = phase?;
    ODD_PHASES.iter().position(|p| *p == phase)
}

/// When a thread got stuck: the first refresh that finds it stuck sets it,
/// later ones keep it, and it clears once the thread moves again.
pub fn stuck_since(was: Option<u64>, stuck: bool, now_ms: u64) -> Option<u64> {
    stuck.then(|| was.unwrap_or(now_ms))
}

/// Settled tasks over the list's length, settled never past the length;
/// none for an empty list.
pub fn bar(progress: Progress) -> Option<(usize, usize)> {
    (progress.total > 0).then_some((progress.done.min(progress.total), progress.total))
}

/// How long ago a moment was, in the largest whole unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Elapsed {
    Unknown,
    /// Under a minute (or a moment ahead of the clock).
    Now,
    Minutes(u64),
    Hours(u64),
    Days(u64),
}

pub fn elapsed(since: Option<u64>, now_ms: u64) -> Elapsed {
    let Some(since) = since else {
        return Elapsed::Unknown;
    };
    match now_ms.saturating_sub(since) {
        ms if ms < MINUTE_MS => Elapsed::Now,
        ms if ms < HOUR_MS => Elapsed::Minutes(ms / MINUTE_MS),
        ms if ms < DAY_MS => Elapsed::Hours(ms / HOUR_MS),
        ms => Elapsed::Days(ms / DAY_MS),
    }
}

/// Whether more than [`OVERDUE_MS`] passed since `since`.
pub fn overdue(since: Option<u64>, now_ms: u64) -> bool {
    since.is_some_and(|since| now_ms.saturating_sub(since) > OVERDUE_MS)
}

/// The sidebar's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    InProgress,
    /// Waiting and blocked threads.
    Waiting,
    Done,
}

impl Filter {
    pub const ALL: [Filter; 4] = [
        Filter::All,
        Filter::InProgress,
        Filter::Waiting,
        Filter::Done,
    ];

    /// Threads without a plan show only under All.
    pub fn matches(self, state: ThreadState) -> bool {
        match self {
            Filter::All => true,
            Filter::InProgress => state == ThreadState::InProgress,
            Filter::Waiting => state.stuck(),
            Filter::Done => state == ThreadState::Done,
        }
    }
}

/// How many threads each tab holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub all: usize,
    pub in_progress: usize,
    pub waiting: usize,
    pub done: usize,
}

impl Counts {
    pub fn of(cards: &[Card]) -> Counts {
        let mut counts = Counts::default();
        for card in cards {
            counts.all += 1;
            match card.state {
                ThreadState::InProgress => counts.in_progress += 1,
                ThreadState::Waiting | ThreadState::Blocked => counts.waiting += 1,
                ThreadState::Done => counts.done += 1,
                ThreadState::NoPlan => {}
            }
        }
        counts
    }

    pub fn get(self, filter: Filter) -> usize {
        match filter {
            Filter::All => self.all,
            Filter::InProgress => self.in_progress,
            Filter::Waiting => self.waiting,
            Filter::Done => self.done,
        }
    }
}

/// A workspace's dots: in progress, waiting and blocked, each with its
/// count, only those present.
pub fn dots(cards: &[Card]) -> Vec<(ThreadState, usize)> {
    let mut tally = [0; 3];
    for card in cards {
        match card.state {
            ThreadState::InProgress => tally[0] += 1,
            ThreadState::Waiting => tally[1] += 1,
            ThreadState::Blocked => tally[2] += 1,
            ThreadState::Done | ThreadState::NoPlan => {}
        }
    }
    [
        ThreadState::InProgress,
        ThreadState::Waiting,
        ThreadState::Blocked,
    ]
    .into_iter()
    .zip(tally)
    .filter(|(_, n)| *n > 0)
    .collect()
}

/// The indices of the stuck threads, longest stuck first; those with no
/// known moment go last. Ties keep their order.
pub fn inbox(cards: &[Card]) -> Vec<usize> {
    let mut stuck: Vec<usize> = (0..cards.len())
        .filter(|&i| cards[i].state.stuck())
        .collect();
    stuck.sort_by_key(|&i| (cards[i].since.is_none(), cards[i].since));
    stuck
}

/// Which threads a tab lists and which fold into an "N done" row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folded {
    /// Indices of the threads listed, in order.
    pub shown: Vec<usize>,
    /// Indices of the finished threads folded away (only under All).
    pub folded: Vec<usize>,
}

pub fn fold(cards: &[Card], filter: Filter) -> Folded {
    let mut folded = Folded::default();
    for (i, card) in cards.iter().enumerate() {
        if filter == Filter::All && card.state == ThreadState::Done {
            folded.folded.push(i);
        } else if filter.matches(card.state) {
            folded.shown.push(i);
        }
    }
    folded
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(title: &str, status: &str) -> TodoTask {
        TodoTask {
            title: title.into(),
            status: status.into(),
            note: None,
        }
    }

    fn noted(title: &str, note: &str) -> TodoTask {
        TodoTask {
            note: Some(note.into()),
            ..task(title, "blocked")
        }
    }

    fn state(thread: Thread) -> ThreadState {
        card(&thread).state
    }

    fn at(state: ThreadState, since: Option<u64>) -> Card {
        Card {
            state,
            line: None,
            bar: None,
            since,
        }
    }

    #[test]
    fn a_dialog_beats_a_block_which_beats_a_finished_or_running_list() {
        let finished = [task("a", "done"), task("b", "dropped")];
        let open = [task("a", "done"), task("b", "pending")];
        let blocked = [task("a", "in_progress"), task("b", "blocked")];
        let waiting = Thread {
            running: true,
            dialog: Some("Allow edit?"),
            tasks: &blocked,
            ..Thread::default()
        };
        assert_eq!(state(waiting), ThreadState::Waiting);
        let busy = Thread {
            running: true,
            tasks: &blocked,
            ..Thread::default()
        };
        assert_eq!(state(busy), ThreadState::Blocked);
        let failed = Thread {
            failed: true,
            tasks: &finished,
            ..Thread::default()
        };
        assert_eq!(state(failed), ThreadState::Blocked);
        let crashed = Thread {
            failed: true,
            ..Thread::default()
        };
        assert_eq!(state(crashed), ThreadState::Blocked);
        let done = Thread {
            tasks: &finished,
            ..Thread::default()
        };
        assert_eq!(state(done), ThreadState::Done);
        // A finished list while the agent still runs is not done yet.
        let wrapping_up = Thread {
            running: true,
            tasks: &finished,
            ..Thread::default()
        };
        assert_eq!(state(wrapping_up), ThreadState::InProgress);
        let paused = Thread {
            tasks: &open,
            ..Thread::default()
        };
        assert_eq!(state(paused), ThreadState::InProgress);
        let unplanned = Thread {
            running: true,
            ..Thread::default()
        };
        assert_eq!(state(unplanned), ThreadState::InProgress);
        assert_eq!(state(Thread::default()), ThreadState::NoPlan);
    }

    #[test]
    fn the_second_line_says_what_is_next_or_why_it_is_stuck() {
        let line = |thread: Thread| card(&thread).line;
        let next = |s: &str| Some(Line::Next(s.into()));
        let reason = |s: &str| Some(Line::Reason(s.into()));
        let working = [
            task("a", "done"),
            task("b", "in_progress"),
            task("c", "pending"),
        ];
        let running = Thread {
            running: true,
            tasks: &working,
            ..Thread::default()
        };
        assert_eq!(line(running), next("b"));
        let asking = Thread {
            dialog: Some("Allow edit?"),
            tasks: &working,
            ..running
        };
        assert_eq!(line(asking), reason("Allow edit?"));
        let untitled = Thread {
            dialog: Some("  "),
            ..running
        };
        assert_eq!(line(untitled), None);
        let with_note = [task("a", "done"), noted("b", "waiting for an admin")];
        let stuck = Thread {
            tasks: &with_note,
            ..Thread::default()
        };
        assert_eq!(line(stuck), reason("waiting for an admin"));
        let blank_note = [noted("b", " ")];
        let stuck = Thread {
            tasks: &blank_note,
            ..Thread::default()
        };
        assert_eq!(line(stuck), reason("b"));
        let crashed = Thread {
            failed: true,
            ..Thread::default()
        };
        assert_eq!(line(crashed), None);
        let finished = [task("a", "done")];
        let done = Thread {
            tasks: &finished,
            ..Thread::default()
        };
        assert_eq!(line(done), None);
        assert_eq!(line(Thread::default()), None);
    }

    #[test]
    fn the_bar_counts_settled_tasks_and_is_absent_without_a_list() {
        let progress = |done, total| Progress {
            done,
            total,
            blocked: 0,
        };
        assert_eq!(bar(progress(2, 5)), Some((2, 5)));
        assert_eq!(bar(progress(7, 5)), Some((5, 5)));
        assert_eq!(bar(progress(0, 0)), None);
        let tasks = [
            task("a", "done"),
            task("b", "dropped"),
            task("c", "pending"),
        ];
        let thread = Thread {
            tasks: &tasks,
            ..Thread::default()
        };
        assert_eq!(card(&thread).bar, Some((2, 3)));
        assert_eq!(card(&Thread::default()).bar, None);
    }

    #[test]
    fn stuck_threads_count_from_when_they_got_stuck_others_from_their_last_change() {
        let since = |thread: Thread| card(&thread).since;
        let blocked = [task("b", "blocked")];
        let open = [task("a", "pending")];
        let asking = Thread {
            dialog: Some("Allow edit?"),
            stuck_since: Some(100),
            last_active: Some(500),
            ..Thread::default()
        };
        assert_eq!(since(asking), Some(100));
        let unstamped = Thread {
            tasks: &blocked,
            last_active: Some(500),
            ..Thread::default()
        };
        assert_eq!(since(unstamped), Some(500));
        // A stamp left from an earlier block does not count once it moves on.
        let moving = Thread {
            running: true,
            tasks: &open,
            stuck_since: Some(100),
            last_active: Some(500),
            ..Thread::default()
        };
        assert_eq!(since(moving), Some(500));
        assert_eq!(since(Thread::default()), None);
    }

    #[test]
    fn elapsed_steps_through_minutes_hours_and_days() {
        let now = 10 * DAY_MS;
        let ago = |ms: u64| elapsed(Some(now - ms), now);
        assert_eq!(elapsed(None, now), Elapsed::Unknown);
        assert_eq!(ago(59_999), Elapsed::Now);
        assert_eq!(ago(MINUTE_MS), Elapsed::Minutes(1));
        assert_eq!(ago(HOUR_MS - 1), Elapsed::Minutes(59));
        assert_eq!(ago(HOUR_MS), Elapsed::Hours(1));
        assert_eq!(ago(DAY_MS - 1), Elapsed::Hours(23));
        assert_eq!(ago(3 * DAY_MS), Elapsed::Days(3));
        assert_eq!(elapsed(Some(now + 5_000), now), Elapsed::Now);
    }

    #[test]
    fn a_thread_is_overdue_only_past_thirty_minutes() {
        let now = DAY_MS;
        assert!(!overdue(Some(now - 30 * MINUTE_MS), now));
        assert!(overdue(Some(now - 30 * MINUTE_MS - 1), now));
        assert!(!overdue(None, now));
        assert!(!overdue(Some(now + 1), now));
    }

    #[test]
    fn each_tab_holds_its_states_and_counts_them() {
        use ThreadState::*;
        let held = |filter: Filter| {
            [InProgress, Waiting, Blocked, Done, NoPlan].map(|s| filter.matches(s))
        };
        assert_eq!(held(Filter::All), [true, true, true, true, true]);
        assert_eq!(held(Filter::InProgress), [true, false, false, false, false]);
        assert_eq!(held(Filter::Waiting), [false, true, true, false, false]);
        assert_eq!(held(Filter::Done), [false, false, false, true, false]);
        let cards: Vec<Card> = [InProgress, Waiting, Blocked, Done, NoPlan, InProgress]
            .into_iter()
            .map(|s| at(s, None))
            .collect();
        let counts = Counts::of(&cards);
        assert_eq!(
            Filter::ALL.map(|f| counts.get(f)),
            [6, 2, 2, 1],
            "All, In progress, Waiting, Done"
        );
    }

    #[test]
    fn workspace_dots_name_each_present_state_once_with_its_count() {
        use ThreadState::*;
        let cards: Vec<Card> = [Blocked, InProgress, Done, InProgress, NoPlan]
            .into_iter()
            .map(|s| at(s, None))
            .collect();
        assert_eq!(dots(&cards), vec![(InProgress, 2), (Blocked, 1)]);
        assert_eq!(dots(&[at(Done, None)]), vec![]);
    }

    #[test]
    fn the_inbox_puts_the_longest_stuck_first_and_unknown_moments_last() {
        use ThreadState::*;
        let cards = [
            at(Waiting, Some(300)),
            at(InProgress, Some(10)),
            at(Blocked, Some(100)),
            at(Waiting, None),
            at(Blocked, None),
            at(Done, Some(5)),
            at(Blocked, Some(100)),
        ];
        assert_eq!(inbox(&cards), vec![2, 6, 0, 3, 4]);
        assert!(inbox(&[at(InProgress, Some(1))]).is_empty());
    }

    #[test]
    fn all_folds_finished_threads_and_other_tabs_list_only_their_own() {
        use ThreadState::*;
        let cards: Vec<Card> = [Done, InProgress, Waiting, Done, NoPlan, Blocked]
            .into_iter()
            .map(|s| at(s, None))
            .collect();
        let folded = |shown: Vec<usize>, folded: Vec<usize>| Folded { shown, folded };
        assert_eq!(
            fold(&cards, Filter::All),
            folded(vec![1, 2, 4, 5], vec![0, 3])
        );
        assert_eq!(fold(&cards, Filter::Done), folded(vec![0, 3], vec![]));
        assert_eq!(fold(&cards, Filter::Waiting), folded(vec![2, 5], vec![]));
        assert_eq!(fold(&cards, Filter::InProgress), folded(vec![1], vec![]));
    }

    #[test]
    fn the_stage_dots_follow_the_eight_odd_phases() {
        assert_eq!(STAGES, 8);
        assert_eq!(stage(Some("authorizing")), Some(0));
        assert_eq!(stage(Some("checking")), Some(6));
        assert_eq!(stage(Some("closing")), Some(7));
        assert_eq!(stage(Some("mystery")), None);
        assert_eq!(stage(None), None);
    }

    #[test]
    fn the_stuck_moment_starts_once_stays_and_clears_when_unstuck() {
        assert_eq!(stuck_since(None, false, 1_000), None);
        assert_eq!(stuck_since(None, true, 1_000), Some(1_000));
        assert_eq!(stuck_since(Some(1_000), true, 9_000), Some(1_000));
        assert_eq!(stuck_since(Some(1_000), false, 9_000), None);
    }
}
