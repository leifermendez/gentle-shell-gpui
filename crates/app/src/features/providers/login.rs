//! Login-helper IO and sign-in flow state: spawning the helper (this
//! computer's, or another machine's for a tab following one of its
//! sessions), applying its messages, and starting, answering or cancelling
//! a flow.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gentle_core::list_nav;
use gentle_core::login_options::default_option;
use gpui_kit::component::input::InputState;
use gpui_kit::*;
use pi_rpc::{
    AuthEvent, AuthPrompt, LoginHelper, LoginMessage, LoginRequest, PromptOption, ProviderInfo,
};

use crate::features::remote::{self, RemoteLogin};
use crate::features::workspace::CloseOverlay;

use super::{Flow, OnMachine, ProvidersEvent, ProvidersView};
use crate::shared::language;

/// The sign-in helper the screen drives: this computer's, or the one
/// another machine runs for it.
pub(super) enum Helper {
    Here(LoginHelper),
    Machine(RemoteLogin),
}

impl Helper {
    pub(super) fn request(&self, request: &LoginRequest) -> anyhow::Result<()> {
        match self {
            Self::Here(helper) => helper.request(request),
            Self::Machine(login) => login.request(request),
        }
    }
}

type Started = anyhow::Result<(Helper, async_channel::Receiver<LoginMessage>)>;

const LIST_TIMEOUT: Duration = Duration::from_secs(12);

/// One read-only snapshot for quick reopen. Never cache a process, a prompt,
/// a secret, or another machine's provider list.
struct LocalCatalog {
    cwd: PathBuf,
    home: PathBuf,
    at: Instant,
    rows: Arc<[ProviderInfo]>,
}

impl Global for LocalCatalog {}

impl ProvidersView {
    fn wait_for_list(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.loading = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LIST_TIMEOUT).await;
            let _ = this.update(cx, |this, cx| {
                // Cancel the old listener before allowing another attempt.
                this._io = Task::ready(());
                this.load_failed(language::text(cx, "providers.error.timeout"), cx);
            });
        }));
    }

    fn load_failed(&mut self, message: String, cx: &mut Context<Self>) {
        self.loading = None;
        self.helper = None;
        self.error = Some(message);
        cx.notify();
    }

    pub(super) fn retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading.is_some() {
            return;
        }
        self._io = Task::ready(());
        self.helper = None;
        self.providers = Arc::default();
        self.flow = None;
        self.clear_inputs(window, cx);
        self.pending_logout = None;
        self.custom_key = None;
        self.error = None;
        if let Some((machine, _)) = &self.machine {
            self.start_on_machine(machine.clone(), window, cx);
        } else if let Some(cwd) = &self.local_cwd {
            self.start(cwd.clone(), window, cx);
        }
        cx.notify();
    }

    fn preview(&mut self, home: PathBuf, cx: &mut Context<Self>) {
        self.providers = cx
            .try_global::<LocalCatalog>()
            .filter(|last| {
                self.local_cwd.as_ref() == Some(&last.cwd)
                    && home == last.home
                    && last.at.elapsed() < Duration::from_secs(60)
            })
            .map(|last| last.rows.clone())
            .unwrap_or_default();
        self.local_home = Some(home);
        if !self.providers.is_empty() {
            cx.notify();
        }
    }

    /// Resolving the launcher can wait on the login-shell PATH probe, and
    /// spawning starts Node: both run on the background executor.
    pub(super) fn start(&mut self, cwd: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.local_cwd = Some(cwd.clone());
        self.wait_for_list(cx);
        self._io = cx.spawn_in(window, async move |this, cx| {
            let homes = cx
                .background_executor()
                .spawn(async { pi_rpc::resolve_homes() })
                .await;
            if this
                .update(cx, |this, cx| this.preview(homes.agent.clone(), cx))
                .is_err()
            {
                return;
            }
            let started = cx
                .background_executor()
                .spawn(async move {
                    pi_rpc::resolve_backend(&cwd).and_then(|spec| LoginHelper::spawn(&spec, &homes))
                })
                .await
                .map(|(helper, rx)| (Helper::Here(helper), rx));
            Self::listen(started, this, cx).await;
        });
    }

    /// Sign in on `machine`, with its own helper, when its server can;
    /// else say why, by its name.
    pub(super) fn start_on_machine(
        &mut self,
        machine: OnMachine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = remote::login_target(&machine.fingerprint, &machine.name, cx);
        let name = machine.name.clone();
        let target = match target {
            Ok(target) => {
                self.machine = Some((machine, None));
                target
            }
            Err(why) => {
                self.machine = Some((machine, Some(why)));
                return;
            }
        };
        let unoffered = language::text(cx, "providers.machine.unoffered").replace("{}", &name);
        let silent = language::text(cx, "providers.machine.silent").replace("{}", &name);
        self.wait_for_list(cx);
        self._io = cx.spawn_in(window, async move |this, cx| {
            let started = remote::open_login(target, unoffered, silent, cx)
                .await
                .map(|(login, rx)| (Helper::Machine(login), rx));
            Self::listen(started, this, cx).await;
        });
    }

    /// Take the helper `started`, or say why there is none, ask it for its
    /// providers and apply what it says until it ends or the screen goes.
    async fn listen(started: Started, this: WeakEntity<Self>, cx: &mut AsyncWindowContext) {
        let rx = this.update(cx, |this, cx| {
            match started.and_then(|(helper, rx)| {
                helper.request(&LoginRequest::List)?;
                Ok((helper, rx))
            }) {
                Ok((helper, rx)) => {
                    this.helper = Some(helper);
                    Some(rx)
                }
                Err(error) => {
                    this.load_failed(format!("{error:#}"), cx);
                    None
                }
            }
        });
        let Ok(Some(rx)) = rx else { return };
        loop {
            let message = rx.recv().await.unwrap_or(LoginMessage::Exited);
            let keep = this.update_in(cx, |this, window, cx| {
                this.handle(message, window, cx);
                this.helper.is_some()
            });
            if !matches!(keep, Ok(true)) {
                break;
            }
        }
    }

    /// The machine whose key the credentials are under, when not this
    /// computer's.
    fn machine_key(&self) -> Option<String> {
        self.machine.as_ref().map(|(m, _)| m.fingerprint.clone())
    }

    fn handle(&mut self, message: LoginMessage, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(message, LoginMessage::Error(_) | LoginMessage::Exited) {
            self.custom_key = None;
        }
        match message {
            LoginMessage::Ready => {}
            LoginMessage::Providers(list) => {
                self.loading = None;
                self.providers = list.into();
                if let (Some(cwd), Some(home)) = (&self.local_cwd, &self.local_home) {
                    cx.set_global(LocalCatalog {
                        cwd: cwd.clone(),
                        home: home.clone(),
                        at: Instant::now(),
                        rows: self.providers.clone(),
                    });
                }
            }
            LoginMessage::Prompt { id, prompt } => {
                if self.answer_custom_key(id, &prompt) {
                    cx.notify();
                    return;
                }
                if let Some(flow) = &mut self.flow {
                    if let AuthPrompt::Select { options, .. } = &prompt {
                        self.option_cursor =
                            default_option(options.iter().map(|o| o.label.as_str())).unwrap_or(0);
                        self.focus.focus(window, cx);
                    }
                    flow.prompt = Some((id, prompt));
                }
            }
            LoginMessage::PromptDismissed(id) => {
                if let Some(flow) = &mut self.flow
                    && flow.prompt.as_ref().is_some_and(|(p, _)| *p == id)
                {
                    flow.prompt = None;
                }
            }
            LoginMessage::Event(event) => {
                if let Some(flow) = &mut self.flow {
                    match event {
                        AuthEvent::AuthUrl { url, instructions } => {
                            cx.open_url(&url);
                            flow.auth_url = Some((url, instructions));
                        }
                        AuthEvent::DeviceCode {
                            user_code,
                            verification_uri,
                        } => {
                            cx.write_to_clipboard(ClipboardItem::new_string(user_code.clone()));
                            cx.open_url(&verification_uri);
                            flow.device = Some((user_code, verification_uri));
                        }
                        AuthEvent::Info { message } | AuthEvent::Progress { message } => {
                            flow.log.push(message)
                        }
                        AuthEvent::Other => {}
                    }
                }
            }
            LoginMessage::Done => {
                self.custom_key = None;
                if let Some(flow) = &mut self.flow {
                    flow.finished = Some(Ok(()));
                    flow.prompt = None;
                }
                if self.machine.is_none() && cx.has_global::<LocalCatalog>() {
                    cx.remove_global::<LocalCatalog>();
                }
                if let Some(helper) = &self.helper {
                    match helper.request(&LoginRequest::List) {
                        Ok(()) => self.wait_for_list(cx),
                        Err(error) => self.load_failed(format!("{error:#}"), cx),
                    }
                }
                // This computer's Claude sign-in, only when it changed here.
                if self.machine.is_none() {
                    crate::features::settings::forget_claude_auth();
                }
                cx.emit(ProvidersEvent::Changed(self.machine_key()));
            }
            LoginMessage::Error(message) if self.loading.is_some() => self.load_failed(message, cx),
            LoginMessage::Error(message) => {
                // A cancelled sign-in can report its rejection after the
                // screen has already returned to a healthy provider list.
                if let Some(flow) = &mut self.flow {
                    flow.finished = Some(Err(message));
                    flow.prompt = None;
                }
            }
            LoginMessage::Exited => {
                self.load_failed(language::text(cx, "providers.error.helper_stopped"), cx);
            }
        }
        cx.notify();
    }

    pub(super) fn begin(
        &mut self,
        provider: &ProviderInfo,
        oauth: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(helper) = &self.helper else { return };
        let login = LoginRequest::Login {
            provider: provider.id.clone(),
            oauth,
        };
        if let Err(error) = helper.request(&login) {
            self.load_failed(format!("{error:#}"), cx);
            return;
        }
        self.flow = Some(Flow {
            provider: provider.name.clone(),
            log: Vec::new(),
            auth_url: None,
            device: None,
            prompt: None,
            finished: None,
        });
        self.clear_inputs(window, cx);
        cx.notify();
    }

    fn clear_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for input in [&self.answer, &self.secret] {
            input.update(cx, |s, cx| s.set_value("", window, cx));
        }
    }

    pub(super) fn active_input(&self) -> &Entity<InputState> {
        match self.flow.as_ref().and_then(|f| f.prompt.as_ref()) {
            Some((_, AuthPrompt::Secret { .. })) => &self.secret,
            _ => &self.answer,
        }
    }

    /// Only the explicit confirmation button may remove stored credentials.
    pub(super) fn confirm_logout(&mut self, cx: &mut Context<Self>) {
        let Some(provider) = self.pending_logout.take() else {
            return;
        };
        if self.remote.is_none()
            && self.providers.iter().any(|p| {
                p.id == provider.id && p.configured && p.source.as_deref() == Some("stored")
            })
            && let Some(helper) = &self.helper
        {
            let _ = helper.request(&LoginRequest::Logout {
                provider: provider.id.clone(),
            });
            if self.machine.is_none() {
                crate::features::settings::forget_claude_auth();
            }
        }
        cx.notify();
    }

    pub(super) fn submit_answer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.active_input().read(cx).value().trim().to_string();
        self.respond(value, window, cx);
    }

    pub(super) fn respond(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(helper), Some(flow)) = (&self.helper, &mut self.flow) else {
            return;
        };
        let Some((id, _)) = flow.prompt.take() else {
            return;
        };
        let _ = helper.request(&LoginRequest::Answer { id, value });
        self.clear_inputs(window, cx);
        cx.notify();
    }

    fn select_options(&self) -> Option<&[PromptOption]> {
        match self.flow.as_ref()?.prompt.as_ref()? {
            (_, AuthPrompt::Select { options, .. }) if !options.is_empty() => Some(options),
            _ => None,
        }
    }

    /// ↑/↓, Enter and 1–9 in a sign-in choice, as in the extension dialogs.
    pub(super) fn on_option_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = &event.keystroke.modifiers;
        if m.platform || m.control || m.alt {
            return;
        }
        let Some(options) = self.select_options() else {
            return;
        };
        let n = options.len();
        let cursor = self.option_cursor.min(n - 1);
        let chosen = match event.keystroke.key.as_str() {
            "up" | "down" => {
                self.option_cursor = list_nav::cycle(cursor, n, event.keystroke.key == "down");
                None
            }
            "enter" => Some(options[cursor].id.clone()),
            digit => match digit.parse::<usize>() {
                Ok(d) if (1..=9).contains(&d) && d <= n => Some(options[d - 1].id.clone()),
                _ => return,
            },
        };
        cx.stop_propagation();
        match chosen {
            Some(id) => self.respond(id, window, cx),
            None => cx.notify(),
        }
    }

    /// Esc while a sign-in choice is shown cancels the sign-in and goes back
    /// to the providers; otherwise it closes the screen as usual.
    pub(super) fn on_close_overlay(
        &mut self,
        _: &CloseOverlay,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.select_options().is_some() {
            self.cancel_flow(cx);
        } else {
            cx.propagate();
        }
    }

    pub(super) fn cancel_flow(&mut self, cx: &mut Context<Self>) {
        self.custom_key = None;
        if let (Some(helper), Some(flow)) = (&self.helper, &self.flow)
            && flow.finished.is_none()
        {
            if let Some((id, _)) = &flow.prompt {
                let _ = helper.request(&LoginRequest::CancelPrompt { id: *id });
            }
            let _ = helper.request(&LoginRequest::Cancel);
        }
        self.flow = None;
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, LoginMessage, ProviderInfo, ProvidersView};
    use crate::features::providers::Mode;
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    fn empty_reply_stops_loading_and_does_not_time_out(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut view = ProvidersView::blank(Mode::Manage, window, cx);
            view.wait_for_list(cx);
            view
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("providers-loading").is_some());
        view.update_in(cx, |view, window, cx| {
            view.handle(LoginMessage::Providers(Vec::new()), window, cx);
        });
        cx.executor().advance_clock(Duration::from_secs(30));
        cx.run_until_parked();
        assert!(cx.debug_bounds("providers-loading").is_none());
        assert!(cx.debug_bounds("providers-retry").is_some());
        view.read_with(cx, |view, _| assert!(view.error.is_none()));
    }

    #[gpui_kit::test]
    fn preview_is_local_to_one_workspace_and_home_until_credentials_change(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let (view, cx) =
            cx.add_window_view(|window, cx| ProvidersView::blank(Mode::Login, window, cx));
        view.update_in(cx, |view, window, cx| {
            view.local_cwd = Some("project".into());
            view.preview("home".into(), cx);
            let row = ProviderInfo {
                id: "sample".into(),
                name: "Sample".into(),
                configured: true,
                source: Some("stored".into()),
                oauth: None,
                api_key: None,
            };
            view.handle(LoginMessage::Providers(vec![row]), window, cx);
            view.preview("another-home".into(), cx);
            assert!(view.providers.is_empty());
            view.local_cwd = Some("other".into());
            view.preview("home".into(), cx);
            assert!(view.providers.is_empty());
            view.local_cwd = Some("project".into());
            view.preview("home".into(), cx);
            assert_eq!(view.providers[0].id, "sample");
            view.handle(LoginMessage::Done, window, cx);
            view.preview("home".into(), cx);
            assert!(view.providers.is_empty());
        });
    }
}
