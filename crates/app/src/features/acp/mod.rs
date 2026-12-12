//! LAYER: Interface
//! BigO: O(n) score:3
//! keywords: [AcpView, ExternalAgentTab, CursorAgent, AcpTranscript]
//! GOAL: Run an external agent such as Cursor Agent in a tab of its own and show its conversation.
//! An external agent tab (`odd/tasks/cursor-agent-acp.md`): the agent runs as
//! its own ACP server (`pi_rpc::acp`), with its own sign-in and models; the
//! conversation is `gentle_core::acp::conversation`'s. Nothing here touches
//! Gentle Shell's engine or its tabs, and none of their features (fork,
//! review, todo board, plan usage, Bit) apply.

mod render;
mod start;

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use gentle_core::acp::agents::ExternalAgent;
use gentle_core::acp::conversation::{Conversation, Entry, Phase};
use gentle_core::acp::{self, Update};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::text::TextViewState;
use gpui_kit::*;
use pi_rpc::acp::{AcpIncoming, AcpProcess, RequestError};

use crate::shared::language;
use crate::shared::pane::RunInTerminal;
use start::Started;

/// Stderr lines kept to explain an exit.
const STDERR_KEPT: usize = 6;

/// Where the agent is.
#[derive(Debug, Clone, PartialEq)]
enum Status {
    Starting,
    NotInstalled,
    SignedOut {
        program: PathBuf,
    },
    Ready,
    Failed(String),
    /// It exited; `None` when a signal ended it.
    Exited(Option<i32>),
}

pub struct AcpView {
    agent: ExternalAgent,
    cwd: PathBuf,
    /// The program to run instead of looking for it.
    program: Option<PathBuf>,
    status: Status,
    chat: Conversation,
    process: Option<Arc<AcpProcess>>,
    /// The agent's last stderr lines.
    stderr: VecDeque<String>,
    composer: Entity<InputState>,
    /// Each agent answer's Markdown, by entry, with the length it shows.
    markdown: Vec<Option<(Entity<TextViewState>, usize)>>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    _start: Task<()>,
    _incoming: Task<()>,
    _turn: Task<()>,
    /// The pending reply to each option change, by option id.
    _config: HashMap<String, Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for AcpView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl AcpView {
    /// `agent` working in `cwd`, started at once from wherever it is installed.
    pub fn new(
        agent: ExternalAgent,
        cwd: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_program(agent, cwd, None, window, cx)
    }

    /// [`Self::new`] running `program` instead of looking for it.
    pub(crate) fn with_program(
        agent: ExternalAgent,
        cwd: PathBuf,
        program: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let composer = cx.new(|cx| {
            InputState::new(window, cx).placeholder(format!(
                "{} {}",
                language::text(cx, "acp.composer.placeholder"),
                agent.name
            ))
        });
        let subscriptions = vec![cx.subscribe_in(
            &composer,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        )];
        let mut this = Self {
            agent,
            cwd,
            program,
            status: Status::Starting,
            chat: Conversation::default(),
            process: None,
            stderr: VecDeque::new(),
            composer,
            markdown: Vec::new(),
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            _start: Task::ready(()),
            _incoming: Task::ready(()),
            _turn: Task::ready(()),
            _config: HashMap::new(),
            _subscriptions: subscriptions,
        };
        this.restart(cx);
        this
    }

    /// The tab and pane label: `<agent> · <folder>`.
    pub fn title(&self) -> SharedString {
        let folder = self
            .cwd
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.cwd.display().to_string());
        format!("{} · {folder}", self.agent.name).into()
    }

    /// Stop whatever runs and start the agent again, with a new session.
    fn restart(&mut self, cx: &mut Context<Self>) {
        self.process = None;
        self._incoming = Task::ready(());
        self._turn = Task::ready(());
        self._config.clear();
        self.chat = Conversation::default();
        self.markdown.clear();
        self.stderr.clear();
        self.status = Status::Starting;
        let (agent, cwd, program) = (self.agent, self.cwd.clone(), self.program.clone());
        self._start = cx.spawn(async move |this, cx| {
            let started = cx
                .background_executor()
                .spawn(start::start(agent, cwd, program))
                .await;
            let _ = this.update(cx, |this, cx| this.started(started, cx));
        });
        cx.notify();
    }

    fn started(&mut self, started: Started, cx: &mut Context<Self>) {
        self.status = match started {
            Started::NotInstalled => Status::NotInstalled,
            Started::SignedOut { program } => Status::SignedOut { program },
            Started::Failed(message) => Status::Failed(message),
            Started::Ready {
                process,
                incoming,
                session,
                program,
            } => {
                self.program = Some(program);
                self.chat.open(session);
                self.process = Some(process);
                self._incoming = cx.spawn(async move |this, cx| {
                    while let Ok(message) = incoming.recv().await {
                        if this
                            .update(cx, |this, cx| this.on_incoming(message, cx))
                            .is_err()
                        {
                            break;
                        }
                    }
                });
                Status::Ready
            }
        };
        cx.notify();
    }

    fn on_incoming(&mut self, message: AcpIncoming, cx: &mut Context<Self>) {
        match message {
            AcpIncoming::Notification { method, params } if method == "session/update" => {
                let Some((session, update)) = acp::parse_update(&params) else {
                    return;
                };
                if self.chat.session.as_deref() == Some(session.as_str()) {
                    self.apply(update);
                }
            }
            AcpIncoming::Notification { .. } => return,
            AcpIncoming::Request { id, params, .. } => match acp::parse_permission(&params) {
                Some(request) => self.chat.ask(id, request),
                None => {
                    if let Some(process) = &self.process {
                        let _ = process.respond(&id, acp::permission_cancelled());
                    }
                }
            },
            AcpIncoming::Stderr(line) => {
                if self.stderr.len() == STDERR_KEPT {
                    self.stderr.pop_front();
                }
                self.stderr.push_back(line);
                // The exit card quotes these; lines can trail the exit.
                if !matches!(self.status, Status::Exited(_)) {
                    return;
                }
            }
            AcpIncoming::Exited(code) => {
                self.process = None;
                self.chat.permissions.clear();
                self.status = Status::Exited(code);
            }
        }
        cx.notify();
    }

    fn apply(&mut self, update: Update) {
        self.chat.apply(update);
        self.scroll.scroll_to_bottom();
    }

    fn ready(&self) -> Option<(Arc<AcpProcess>, String)> {
        Some((self.process.clone()?, self.chat.session.clone()?))
    }

    /// Send what the composer holds as the next prompt.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().trim().to_string();
        if text.is_empty() || self.chat.phase != Phase::Idle {
            return;
        }
        let Some((process, session)) = self.ready() else {
            return;
        };
        self.composer
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.chat.send(&text);
        self.scroll.scroll_to_bottom();
        let turn = process.request("session/prompt", acp::prompt_params(&session, &text));
        self._turn = cx.spawn(async move |this, cx| {
            let result = turn.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(result) => this.chat.finish(&acp::stop_reason(&result)),
                    Err(RequestError::Rpc(error)) if error.is_auth_required() => {
                        this.chat.fail(&error.message);
                        if let Some(program) = this.program.clone() {
                            this.process = None;
                            this._incoming = Task::ready(());
                            this.status = Status::SignedOut { program };
                        }
                    }
                    Err(error) => this.chat.fail(&error.to_string()),
                }
                this.scroll.scroll_to_bottom();
                cx.notify();
            });
        });
        cx.notify();
    }

    /// Stop the turn: cancel it, and answer an open permission cancelled.
    fn stop(&mut self, cx: &mut Context<Self>) {
        let Some((process, session)) = self.ready() else {
            return;
        };
        for id in self.chat.stop() {
            let _ = process.respond(&id, acp::permission_cancelled());
        }
        let _ = process.notify("session/cancel", acp::cancel_params(&session));
        cx.notify();
    }

    /// Answer the shown permission request with `option`.
    fn allow(&mut self, option: &str, cx: &mut Context<Self>) {
        let Some(id) = self.chat.answer() else {
            return;
        };
        if let Some(process) = &self.process {
            let _ = process.respond(&id, acp::permission_selected(option));
        }
        cx.notify();
    }

    /// Switch session option `id` (mode, model) to `value`.
    fn choose(&mut self, id: &str, value: &str, cx: &mut Context<Self>) {
        let Some((process, session)) = self.ready() else {
            return;
        };
        let previous = self.chat.option(id).map(|option| option.current.clone());
        if !self.chat.choose(id, value) {
            return;
        }
        let id = id.to_owned();
        let set = process.request(
            "session/set_config_option",
            acp::set_config_params(&session, &id, value),
        );
        let key = id.clone();
        let task = cx.spawn(async move |this, cx| {
            let result = set.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(result) => {
                        let options = acp::parse_config_options(&result);
                        if !options.is_empty() {
                            this.chat.options = options;
                        }
                    }
                    Err(error) => {
                        if let Some(previous) = &previous {
                            this.chat.choose(&id, previous);
                        }
                        this.chat.entries.push(Entry::Notice(error.to_string()));
                    }
                }
                cx.notify();
            });
        });
        self._config.insert(key, task);
        cx.notify();
    }

    /// Sign in in a terminal tab: the agent's own sign-in opens the browser.
    fn sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Status::SignedOut { program } = &self.status else {
            return;
        };
        let command = self
            .agent
            .login_command(&program.to_string_lossy(), cfg!(windows));
        window.dispatch_action(
            Box::new(RunInTerminal {
                cwd: self.cwd.clone(),
                command,
            }),
            cx,
        );
    }

    /// Each agent answer's Markdown state, made or updated to its text.
    fn sync_markdown(&mut self, cx: &mut Context<Self>) {
        self.markdown.resize(self.chat.entries.len(), None);
        for (entry, shown) in self.chat.entries.iter().zip(self.markdown.iter_mut()) {
            let Entry::Agent(text) = entry else {
                continue;
            };
            match shown {
                Some((_, len)) if *len == text.len() => {}
                Some((state, len)) => {
                    state.update(cx, |state, cx| state.set_text(text, cx));
                    *len = text.len();
                }
                None => {
                    *shown = Some((cx.new(|cx| TextViewState::markdown(text, cx)), text.len()));
                }
            }
        }
    }
}

// The tab's tests drive a POSIX shell stand-in for the agent.
#[cfg(all(test, unix))]
mod tests;
