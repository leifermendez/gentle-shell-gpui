//! LAYER: Interface
//! BigO: O(n) score:3
//! keywords: [ExternalAgents, ProvidersSection, CursorSignIn, AgentState]
//! GOAL: List the external agents (Cursor Agent) on the Providers screen with their own sign-in state.
//! Their credentials are their own: signing in runs the agent's sign-in in a
//! terminal, and nothing is written to the engine's `auth.json`.

use std::path::PathBuf;

use gentle_core::acp::agents::{self, ExternalAgent};
use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{ProvidersEvent, ProvidersView};
use crate::shared::button::ActionButton;
use crate::shared::language;
use crate::shared::ui;

/// What the screen knows of an external agent.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum AgentState {
    Checking,
    NotInstalled,
    SignedIn,
    SignedOut(PathBuf),
    /// Installed, but its status said neither.
    Unknown(PathBuf),
}

impl AgentState {
    /// From where it is installed and what its status says.
    fn of(program: Option<PathBuf>, signed_in: Option<bool>) -> Self {
        match (program, signed_in) {
            (None, _) => Self::NotInstalled,
            (Some(_), Some(true)) => Self::SignedIn,
            (Some(program), Some(false)) => Self::SignedOut(program),
            (Some(program), None) => Self::Unknown(program),
        }
    }

    /// The row's status text key.
    fn label(&self) -> &'static str {
        match self {
            Self::Checking => "providers.external.checking",
            Self::NotInstalled => "providers.external.not_installed",
            Self::SignedIn => "providers.external.signed_in",
            Self::SignedOut(_) | Self::Unknown(_) => "providers.external.signed_out",
        }
    }

    /// The command its Sign in button types in a terminal, when it has one.
    fn sign_in(&self, agent: &ExternalAgent) -> Option<String> {
        match self {
            Self::SignedOut(program) | Self::Unknown(program) => {
                Some(agent.login_command(&program.to_string_lossy(), cfg!(windows)))
            }
            _ => None,
        }
    }
}

impl ProvidersView {
    /// Look for every external agent and ask each whether it is signed in.
    pub(super) fn check_external(&mut self, cx: &mut Context<Self>) {
        self.external = agents::all()
            .into_iter()
            .map(|agent| (agent, AgentState::Checking))
            .collect();
        self._external = cx.spawn(async move |this, cx| {
            let states = cx
                .background_executor()
                .spawn(async move {
                    agents::all()
                        .into_iter()
                        .map(|agent| {
                            let program = pi_rpc::acp::locate(&agent);
                            let signed_in = program
                                .as_deref()
                                .and_then(|program| pi_rpc::acp::signed_in(program, &agent));
                            (agent, AgentState::of(program, signed_in))
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.external = states;
                cx.notify();
            });
        });
    }

    pub(super) fn render_external(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self
            .external
            .iter()
            .enumerate()
            .map(|(ix, (agent, state))| {
                let signed_in = *state == AgentState::SignedIn;
                h_flex()
                    .id(("provider-external", ix))
                    .px_2()
                    .py_1p5()
                    .gap_3()
                    .rounded_lg()
                    .child(
                        div()
                            .flex_shrink_0()
                            .size(rems(30. / 16.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_lg()
                            .bg(ui::accent().opacity(0.12))
                            .border_1()
                            .border_color(ui::accent().opacity(0.25))
                            .child(
                                Icon::new(IconName::Sparkles)
                                    .xsmall()
                                    .text_color(ui::accent()),
                            ),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().text_color(ui::fg()).child(agent.name))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(if signed_in {
                                        ui::success()
                                    } else {
                                        ui::muted()
                                    })
                                    .child(language::text(cx, state.label())),
                            ),
                    )
                    .when(*state == AgentState::Checking, |d| {
                        d.child(Spinner::new().xsmall().color(ui::muted()))
                    })
                    .when_some(state.sign_in(agent), |d, command| {
                        d.child(
                            ActionButton::new(("provider-external-sign-in", ix))
                                .small()
                                .icon(Icon::new(IconName::LogIn))
                                .label(language::text(cx, "providers.external.sign_in"))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(ProvidersEvent::Terminal(
                                        crate::cli::default_cwd(),
                                        command.clone(),
                                    ));
                                })),
                        )
                    })
            });
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .px_1()
                    .pb_1()
                    .child(ui::section_label(language::text(
                        cx,
                        "providers.group.external",
                    ))),
            )
            .child(ui::card().p_1().gap_0p5().children(rows))
    }
}

#[cfg(test)]
mod tests {
    use super::AgentState;
    use gentle_core::acp::agents;
    use std::path::PathBuf;

    #[test]
    fn an_agent_shows_signed_in_or_a_sign_in_button_for_its_own_program() {
        let cursor = agents::cursor();
        let program = PathBuf::from("/home/me/.local/bin/cursor-agent");

        let signed_in = AgentState::of(Some(program.clone()), Some(true));
        assert_eq!(signed_in, AgentState::SignedIn);
        assert_eq!(signed_in.label(), "providers.external.signed_in");
        assert_eq!(signed_in.sign_in(&cursor), None);

        let signed_out = AgentState::of(Some(program.clone()), Some(false));
        assert_eq!(signed_out.label(), "providers.external.signed_out");
        let login = if cfg!(windows) {
            "& '/home/me/.local/bin/cursor-agent' login"
        } else {
            "/home/me/.local/bin/cursor-agent login"
        };
        assert_eq!(signed_out.sign_in(&cursor).as_deref(), Some(login));

        // A status it can't read still offers the sign-in.
        let unknown = AgentState::of(Some(program), None);
        assert!(unknown.sign_in(&cursor).is_some());

        let missing = AgentState::of(None, None);
        assert_eq!(missing, AgentState::NotInstalled);
        assert_eq!(missing.label(), "providers.external.not_installed");
        assert_eq!(missing.sign_in(&cursor), None);
    }
}
