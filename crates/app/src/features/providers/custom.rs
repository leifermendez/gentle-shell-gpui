//! Add a custom provider: any endpoint that speaks the OpenAI
//! chat-completions API, by name, base URL and API key. The key reads the
//! endpoint's model list (as a bearer token); the review then confirms each
//! model's context window and whether it has reasoning effort, the entry
//! goes to the engine's `models.json`, and the key to the engine's own
//! API-key sign-in, which stores it in `auth.json`: this app never writes a
//! credential file itself.

use std::io::Write as _;
use std::path::Path;
use std::time::Duration;

use gentle_core::custom_provider::{self, CONTEXT_PRESETS};
use gentle_core::transcript::format_tokens;
use gpui_kit::assets::IconName;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::render::notice;
use super::{Flow, ProvidersView};
use crate::shared::button::ActionButton;
use crate::shared::language;
use crate::shared::ui;

/// Bounded: a wrong URL must not hang the form.
const FETCH_TIMEOUT: Duration = Duration::from_secs(10);

/// The custom-provider form: what it has read, and what to say about it. The
/// name and URL live in the view's inputs.
#[derive(Default)]
pub(super) struct Custom {
    /// The models the endpoint listed, with the limits the review confirmed.
    pub(super) models: Vec<custom_provider::Model>,
    pub(super) fetching: bool,
    /// The models are listed and waiting for context and effort to be confirmed.
    pub(super) reviewing: bool,
    /// Why the form cannot go on, in the screen's language.
    pub(super) problem: Option<String>,
    /// Why the endpoint answered nothing usable.
    pub(super) fetch_error: Option<FetchError>,
}

/// Why an endpoint's model list is missing. Kept apart from the form's
/// message so it can be said in the screen's language when drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum FetchError {
    /// The key was refused.
    Unauthorized,
    /// No answer, or one that is not a model list.
    Unreachable(String),
}

impl FetchError {
    fn message(&self, cx: &App) -> String {
        match self {
            FetchError::Unauthorized => language::text(cx, "providers.custom.error.unauthorized"),
            FetchError::Unreachable(detail) => {
                language::text(cx, "providers.custom.error.unreachable").replace("{detail}", detail)
            }
        }
    }
}

/// The provider id `name` gets in `models.json`, and the file it will be
/// written to: the first problem, as a locale key, when there is one.
pub(super) fn plan(
    name: &str,
    url: &str,
    key: &str,
    current: &str,
) -> Result<(String, String), &'static str> {
    let name = name.trim();
    if name.is_empty() {
        return Err("providers.custom.error.name_empty");
    }
    if let Some(problem) = custom_provider::url_problem(url) {
        return Err(problem.locale_key());
    }
    if key.trim().is_empty() {
        return Err("providers.custom.error.key_empty");
    }
    if let Some(id) = custom_provider::existing_id(current, name, url) {
        return Ok((id, name.to_string()));
    }
    let taken = custom_provider::ids(current);
    let id = custom_provider::free_id(name, taken.iter().map(String::as_str))
        .ok_or("providers.custom.error.name_empty")?;
    Ok((id, name.to_string()))
}

impl ProvidersView {
    pub(super) fn open_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.custom = Some(Custom::default());
        self.flow = None;
        self.pending_logout = None;
        for input in [
            &self.name,
            &self.base_url,
            &self.api_key,
            &self.custom_context,
        ] {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
        cx.notify();
    }

    pub(super) fn close_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.custom = None;
        self.api_key
            .update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }

    /// Leave the review and go back to the name, URL and key.
    fn leave_custom_review(&mut self, cx: &mut Context<Self>) {
        if let Some(custom) = &mut self.custom {
            custom.reviewing = false;
            custom.models.clear();
            custom.problem = None;
        }
        cx.notify();
    }

    /// The engine reads the agent dir's `models.json`, not the project's
    /// routing file.
    fn models_path() -> std::path::PathBuf {
        pi_rpc::resolve_homes().agent.join("models.json")
    }

    fn read_models_file() -> String {
        std::fs::read_to_string(Self::models_path()).unwrap_or_default()
    }

    /// Read the endpoint's models, or write them once the review confirmed
    /// context and effort. Without models the engine lists the provider but
    /// nothing can be picked from it, so a silent endpoint stops here.
    pub(super) fn save_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.custom.as_ref().is_some_and(|custom| custom.reviewing) {
            self.confirm_custom(window, cx);
            return;
        }
        self.read_custom(window, cx);
    }

    fn read_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(custom) = &self.custom else {
            return;
        };
        if custom.fetching {
            return;
        }
        let name = self.name.read(cx).value().trim().to_string();
        let url = self.base_url.read(cx).value().trim().to_string();
        let key = self.api_key.read(cx).value().trim().to_string();
        let current = Self::read_models_file();
        if let Err(key) = plan(&name, &url, &key, &current) {
            if let Some(custom) = &mut self.custom {
                custom.problem = Some(language::text(cx, key));
            }
            cx.notify();
            return;
        }
        if let Some(custom) = &mut self.custom {
            custom.fetching = true;
            custom.problem = None;
            custom.fetch_error = None;
            custom.models.clear();
            custom.reviewing = false;
        }
        cx.notify();
        let endpoint = custom_provider::models_url(&url);
        let bearer = key;
        cx.spawn_in(window, async move |this, cx| {
            let fetched = cx
                .background_executor()
                .spawn(async move { fetch_models(&endpoint, &bearer) })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                {
                    let Some(custom) = &mut this.custom else {
                        return;
                    };
                    custom.fetching = false;
                    custom.fetch_error = None;
                }
                let models = match fetched {
                    Ok(models) if models.is_empty() => {
                        if let Some(custom) = &mut this.custom {
                            custom.problem =
                                Some(language::text(cx, "providers.custom.error.no_models"));
                        }
                        cx.notify();
                        return;
                    }
                    Ok(models) => models,
                    Err(error) => {
                        if let Some(custom) = &mut this.custom {
                            custom.fetch_error = Some(error);
                        }
                        cx.notify();
                        return;
                    }
                };
                let name = this.name.read(cx).value().trim().to_string();
                let url = this.base_url.read(cx).value().trim().to_string();
                let current = Self::read_models_file();
                let id = custom_provider::existing_id(&current, &name, &url).unwrap_or_default();
                if let Some(custom) = &mut this.custom {
                    custom.models = custom_provider::keep_declared_limits(&current, &id, models);
                    custom.reviewing = true;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Write the reviewed models, then hand the key to the engine.
    fn confirm_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(custom) = &self.custom else {
            return;
        };
        if custom.fetching || custom.models.is_empty() {
            return;
        }
        let name = self.name.read(cx).value().trim().to_string();
        let url = self.base_url.read(cx).value().trim().to_string();
        let key = self.api_key.read(cx).value().trim().to_string();
        let current = Self::read_models_file();
        let (id, name) = match plan(&name, &url, &key, &current) {
            Ok(found) => found,
            Err(key) => {
                if let Some(custom) = &mut self.custom {
                    custom.problem = Some(language::text(cx, key));
                }
                cx.notify();
                return;
            }
        };
        let models = custom_provider::confirmed(&custom.models);
        let written =
            custom_provider::upsert(&current, &id, &custom_provider::entry(&name, &url, &models))
                .map_err(|_| ())
                .and_then(|json| write_atomic(&Self::models_path(), &json).map_err(|_| ()));
        if let Some(custom) = &mut self.custom {
            custom.models = models;
        }
        match written {
            Ok(()) => self.store_custom_key(id, name, key, window, cx),
            Err(()) => {
                if let Some(custom) = &mut self.custom {
                    custom.problem = Some(language::text(cx, "providers.custom.error.file"));
                }
                cx.notify();
            }
        }
    }

    fn set_all_context(&mut self, window: u64, cx: &mut Context<Self>) {
        if let Some(custom) = &mut self.custom {
            for model in &mut custom.models {
                model.context_window = Some(window);
            }
            custom.problem = None;
        }
        cx.notify();
    }

    fn set_model_context(&mut self, index: usize, window: u64, cx: &mut Context<Self>) {
        if let Some(model) = self
            .custom
            .as_mut()
            .and_then(|custom| custom.models.get_mut(index))
        {
            model.context_window = Some(window);
        }
        if let Some(custom) = &mut self.custom {
            custom.problem = None;
        }
        cx.notify();
    }

    fn set_all_reasoning(&mut self, on: bool, cx: &mut Context<Self>) {
        if let Some(custom) = &mut self.custom {
            for model in &mut custom.models {
                model.reasoning = Some(on);
            }
        }
        cx.notify();
    }

    fn set_model_reasoning(&mut self, index: usize, on: bool, cx: &mut Context<Self>) {
        if let Some(model) = self
            .custom
            .as_mut()
            .and_then(|custom| custom.models.get_mut(index))
        {
            model.reasoning = Some(on);
        }
        cx.notify();
    }

    /// Apply the typed context to every model, or to one of them.
    pub(super) fn apply_typed_context(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let typed = self.custom_context.read(cx).value().to_string();
        let Some(window) = custom_provider::parse_context(&typed) else {
            if let Some(custom) = &mut self.custom {
                custom.problem = Some(language::text(cx, "providers.custom.error.context"));
            }
            cx.notify();
            return;
        };
        match index {
            Some(index) => self.set_model_context(index, window, cx),
            None => self.set_all_context(window, cx),
        }
    }

    /// Hand the key to the engine's own API-key sign-in for the new provider:
    /// its prompt is answered with the key from the form (see
    /// [`Self::answer_custom_key`]), and the engine stores it in `auth.json`.
    fn store_custom_key(
        &mut self,
        id: String,
        name: String,
        key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(helper) = &self.helper else {
            if let Some(custom) = &mut self.custom {
                custom.problem = Some(language::text(cx, "providers.error.helper_stopped"));
            }
            cx.notify();
            return;
        };
        if let Err(error) = helper.request(&pi_rpc::LoginRequest::Login {
            provider: id.clone(),
            oauth: false,
        }) {
            if let Some(custom) = &mut self.custom {
                custom.problem = Some(error.to_string());
            }
            cx.notify();
            return;
        }
        self.custom_key = Some(key);
        self.flow = Some(Flow {
            provider: name,
            log: Vec::new(),
            auth_url: None,
            device: None,
            prompt: None,
            finished: None,
        });
        self.close_custom(window, cx);
    }

    /// The engine asks the new provider's key: answer with the one the form
    /// already has, once. `true` when the prompt was answered.
    pub(super) fn answer_custom_key(&mut self, id: u64, prompt: &pi_rpc::AuthPrompt) -> bool {
        if !matches!(prompt, pi_rpc::AuthPrompt::Secret { .. }) {
            return false;
        }
        let (Some(key), Some(helper)) = (self.custom_key.take(), &self.helper) else {
            return false;
        };
        helper
            .request(&pi_rpc::LoginRequest::Answer { id, value: key })
            .is_ok()
    }

    pub(super) fn render_custom(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(custom) = &self.custom else {
            return div().into_any_element();
        };
        let reviewing = custom.reviewing;
        let busy = custom.fetching;
        let problem = custom.problem.clone();
        let fetch_error = custom.fetch_error.clone();
        if reviewing {
            return self.render_custom_review(cx);
        }
        let fields = [
            ("providers.custom.name", &self.name, IconName::Tag),
            ("providers.custom.url", &self.base_url, IconName::Globe),
            ("providers.custom.key", &self.api_key, IconName::KeyRound),
        ];
        let column = v_flex()
            .id("custom-provider-form")
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(ui::muted())
                    .child(language::text(cx, "providers.custom.why")),
            )
            .child(ui::card().gap_3().p_4().children(fields.into_iter().map(
                |(label, input, icon)| {
                    v_flex()
                        .gap_1()
                        .child(ui::section_label(language::text(cx, label)))
                        .child(
                            ui::field()
                                .child(Icon::new(icon).small().text_color(ui::faint()))
                                .child(
                                    gpui_kit::component::input::Input::new(input)
                                        .appearance(false)
                                        .small(),
                                ),
                        )
                },
            )))
            .when_some(problem, |d, problem| {
                d.child(notice(IconName::CircleAlert, ui::warning(), problem))
            })
            .when_some(fetch_error, |d, error| {
                d.child(notice(
                    IconName::CircleAlert,
                    ui::danger(),
                    error.message(cx),
                ))
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1())
                    .child(
                        ActionButton::new("custom-cancel")
                            .small()
                            .label(language::text(cx, "providers.back"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_custom(window, cx)),
                            ),
                    )
                    .child(
                        ActionButton::new("custom-save")
                            .primary()
                            .small()
                            .icon(Icon::new(if busy {
                                IconName::Loader
                            } else {
                                IconName::ArrowRight
                            }))
                            .label(language::text(
                                cx,
                                if busy {
                                    "providers.custom.reading"
                                } else {
                                    "providers.custom.read"
                                },
                            ))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.save_custom(window, cx)),
                            ),
                    ),
            );
        column.into_any_element()
    }

    fn render_custom_review(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(custom) = &self.custom else {
            return div().into_any_element();
        };
        let found = custom.models.len();
        let all_effort = custom
            .models
            .iter()
            .all(custom_provider::Model::shown_reasoning);
        let problem = custom.problem.clone();
        let mut rows = Vec::with_capacity(found);
        for (index, model) in custom.models.iter().enumerate() {
            rows.push(self.render_custom_model(index, model, cx));
        }
        v_flex()
            .id("custom-provider-review")
            .gap_3()
            .child(notice(
                IconName::CircleCheck,
                ui::success(),
                language::text(cx, "providers.custom.models_ready")
                    .replace("{n}", &found.to_string()),
            ))
            .child(
                div()
                    .text_sm()
                    .text_color(ui::muted())
                    .child(language::text(cx, "providers.custom.review")),
            )
            .child(
                ui::card()
                    .gap_3()
                    .p_4()
                    .child(ui::section_label(language::text(
                        cx,
                        "providers.custom.apply_all",
                    )))
                    .child(self.render_context_picks(None, None, cx))
                    .child(self.render_typed_context(None, cx))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .text_sm()
                                    .text_color(ui::fg())
                                    .child(language::text(cx, "providers.custom.effort")),
                            )
                            .child(
                                Switch::new("custom-effort-all")
                                    .checked(all_effort)
                                    .color(ui::accent())
                                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                                        this.set_all_reasoning(*on, cx);
                                    })),
                            ),
                    ),
            )
            .child(ui::card().p_1().gap_0p5().children(rows))
            .when_some(problem, |d, problem| {
                d.child(notice(IconName::CircleAlert, ui::warning(), problem))
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1())
                    .child(
                        ActionButton::new("custom-review-back")
                            .small()
                            .label(language::text(cx, "providers.back"))
                            .on_click(cx.listener(|this, _, _, cx| this.leave_custom_review(cx))),
                    )
                    .child(
                        ActionButton::new("custom-confirm")
                            .primary()
                            .small()
                            .icon(Icon::new(IconName::ArrowRight))
                            .label(language::text(cx, "providers.custom.add"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.save_custom(window, cx)),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_custom_model(
        &self,
        index: usize,
        model: &custom_provider::Model,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        v_flex()
            .id(("custom-model", index))
            .px_2()
            .py_1p5()
            .gap_1p5()
            .rounded_lg()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .text_color(ui::fg())
                            .child(model.id.clone()),
                    )
                    .child(
                        Switch::new(("custom-effort", index))
                            .checked(model.shown_reasoning())
                            .color(ui::accent())
                            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                this.set_model_reasoning(index, *on, cx);
                            })),
                    ),
            )
            .child(self.render_context_picks(Some(index), Some(model.shown_context()), cx))
            .when(model.context_window.is_none(), |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(ui::faint())
                        .child(language::text(cx, "providers.custom.default_context")),
                )
            })
            .into_any_element()
    }

    fn render_context_picks(
        &self,
        index: Option<usize>,
        current: Option<u64>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut picks: Vec<u64> = CONTEXT_PRESETS.to_vec();
        if let Some(window) = current
            && !picks.contains(&window)
        {
            picks.insert(0, window);
        }
        h_flex()
            .gap_1()
            .flex_wrap()
            .child(
                div()
                    .text_xs()
                    .text_color(ui::muted())
                    .child(language::text(cx, "providers.custom.context")),
            )
            .children(picks.into_iter().map(|window| {
                let selected = current == Some(window);
                let color = if selected { ui::accent() } else { ui::muted() };
                div()
                    .id(SharedString::from(format!(
                        "custom-ctx-{}-{window}",
                        index.map(|i| i.to_string()).unwrap_or_else(|| "all".into())
                    )))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| match index {
                        Some(index) => this.set_model_context(index, window, cx),
                        None => this.set_all_context(window, cx),
                    }))
                    .child(ui::chip(format_tokens(window), color))
            }))
            .child(
                div()
                    .id(SharedString::from(format!(
                        "custom-ctx-other-{}",
                        index.map(|i| i.to_string()).unwrap_or_else(|| "all".into())
                    )))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.apply_typed_context(index, cx);
                    }))
                    .child(ui::chip(
                        language::text(cx, "providers.custom.other_context"),
                        ui::muted(),
                    )),
            )
    }

    fn render_typed_context(
        &self,
        index: Option<usize>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        h_flex()
            .gap_2()
            .items_center()
            .child(
                div().flex_1().min_w_0().child(
                    ui::field().child(
                        gpui_kit::component::input::Input::new(&self.custom_context)
                            .appearance(false)
                            .small(),
                    ),
                ),
            )
            .child(
                ActionButton::new(SharedString::from(format!(
                    "custom-ctx-apply-{}",
                    index.map(|i| i.to_string()).unwrap_or_else(|| "all".into())
                )))
                .small()
                .label(language::text(cx, "providers.custom.apply"))
                .on_click(cx.listener(move |this, _, _, cx| this.apply_typed_context(index, cx))),
            )
    }
}

/// Write through a temporary file in the same folder, so a failure never
/// leaves a half-written `models.json` for the engine to read.
fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let Some(dir) = path.parent() else {
        return Err(std::io::Error::other("no folder"));
    };
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".models.json.{}.tmp", std::process::id()));
    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

/// The endpoint's model ids, or why it said nothing. A refused key and a
/// wrong URL are told apart, since they need different fixes.
fn fetch_models(url: &str, key: &str) -> Result<Vec<custom_provider::Model>, FetchError> {
    let agent: ureq::Agent = crate::shared::http::config()
        .http_status_as_error(false)
        .timeout_global(Some(FETCH_TIMEOUT))
        .build()
        .into();
    let mut response = agent
        .get(url)
        .header("Authorization", format!("Bearer {key}"))
        .call()
        .map_err(|e| FetchError::Unreachable(e.to_string()))?;
    let status = response.status().as_u16();
    if status == 401 || status == 403 {
        return Err(FetchError::Unauthorized);
    }
    if !(200..300).contains(&status) {
        return Err(FetchError::Unreachable(format!("{status}")));
    }
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|e| FetchError::Unreachable(e.to_string()))?;
    Ok(custom_provider::parse_models(&body))
}

#[cfg(test)]
mod tests {
    use super::plan;
    use gentle_core::custom_provider;

    const CURRENT: &str = r#"{"providers":{"acme":{"models":[]}}}"#;

    #[test]
    fn the_form_names_what_is_missing_before_reading_the_endpoint() {
        assert_eq!(
            plan("  ", "https://a.b/v1", "k", CURRENT),
            Err("providers.custom.error.name_empty")
        );
        assert_eq!(
            plan("Acme", "a.b/v1", "k", CURRENT),
            Err("providers.custom.error.url_not_http")
        );
        assert_eq!(
            plan("Acme", "https://a.b/v1?x=1", "k", CURRENT),
            Err("providers.custom.error.url_query")
        );
        assert_eq!(
            plan("Acme", "https://api.ai.50x.energy/v1", "  ", CURRENT),
            Err("providers.custom.error.key_empty")
        );
        assert_eq!(
            plan("Acme", "https://api.ai.50x.energy/v1", "sk-1", CURRENT),
            Ok(("acme-2".to_string(), "Acme".to_string()))
        );
    }

    #[test]
    fn the_entry_keeps_the_other_providers_and_names_itself() {
        let (id, name) = plan(
            "50x Energy",
            "https://api.ai.50x.energy/v1/",
            "sk-1",
            CURRENT,
        )
        .unwrap();
        let entry = custom_provider::entry(
            &name,
            "https://api.ai.50x.energy/v1/",
            &[custom_provider::Model::named("m")],
        );
        let json = custom_provider::upsert(CURRENT, &id, &entry).unwrap();
        assert_eq!(custom_provider::ids(&json), vec!["acme", "50x-energy"]);
        assert_eq!(
            custom_provider::declared_name(&json, "50x-energy").as_deref(),
            Some("50x Energy")
        );
        assert_eq!(custom_provider::API, "openai-completions");
    }

    #[test]
    fn adding_the_same_provider_again_updates_its_entry() {
        let entry = custom_provider::entry("50x Energy", "https://api.ai.50x.energy/v1", &[]);
        let current = custom_provider::upsert(CURRENT, "50x-energy", &entry).unwrap();
        assert_eq!(
            plan(
                " 50x Energy ",
                "https://api.ai.50x.energy/v1/",
                "sk-1",
                &current
            ),
            Ok(("50x-energy".to_string(), "50x Energy".to_string()))
        );
        assert_eq!(
            plan("50x Energy", "https://other.example/v1", "sk-1", &current),
            Ok(("50x-energy-2".to_string(), "50x Energy".to_string()))
        );
    }

    #[test]
    fn confirming_declares_the_reviewed_context_and_effort() {
        let models = custom_provider::confirmed(&[custom_provider::Model {
            id: "glm".into(),
            context_window: Some(1_000_000),
            max_tokens: None,
            reasoning: Some(true),
        }]);
        let entry = custom_provider::entry("50x Energy", "https://api.ai.50x.energy/v1", &models);
        assert_eq!(entry["models"][0]["contextWindow"], 1_000_000);
        assert_eq!(entry["models"][0]["reasoning"], true);
    }
}
