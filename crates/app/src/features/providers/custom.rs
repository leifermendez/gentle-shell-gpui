//! Add a custom provider: any endpoint that speaks the OpenAI
//! chat-completions API, by name, base URL and API key. The key reads the
//! endpoint's model list (as a bearer token); the entry then goes to the
//! engine's `models.json` with those models, and the key to the engine's own
//! API-key sign-in, which stores it in `auth.json`: this app never writes a
//! credential file itself.

use std::io::Write as _;
use std::path::Path;
use std::time::Duration;

use gentle_core::custom_provider;
use gpui_kit::assets::IconName;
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
    /// The models the endpoint listed.
    pub(super) models: Vec<custom_provider::Model>,
    pub(super) fetching: bool,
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
        for input in [&self.name, &self.base_url, &self.api_key] {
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

    /// The engine reads the agent dir's `models.json`, not the project's
    /// routing file.
    fn models_path() -> std::path::PathBuf {
        pi_rpc::resolve_homes().agent.join("models.json")
    }

    fn read_models_file() -> String {
        std::fs::read_to_string(Self::models_path()).unwrap_or_default()
    }

    /// Read the endpoint's models with the key, then declare the provider
    /// with them and hand the key to the engine: without models the engine
    /// lists the provider but nothing can be picked from it, so a silent
    /// endpoint stops here, before anything is written.
    pub(super) fn save_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        if let Some(custom) = &mut self.custom {
            custom.fetching = true;
            custom.problem = None;
            custom.models.clear();
        }
        cx.notify();
        let endpoint = custom_provider::models_url(&url);
        let bearer = key.clone();
        cx.spawn_in(window, async move |this, cx| {
            let fetched = cx
                .background_executor()
                .spawn(async move { fetch_models(&endpoint, &bearer) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(custom) = &mut this.custom else {
                    return;
                };
                custom.fetching = false;
                custom.fetch_error = None;
                let models = match fetched {
                    Ok(models) if models.is_empty() => {
                        custom.problem =
                            Some(language::text(cx, "providers.custom.error.no_models"));
                        cx.notify();
                        return;
                    }
                    Ok(models) => models,
                    Err(error) => {
                        custom.fetch_error = Some(error);
                        cx.notify();
                        return;
                    }
                };
                // Re-read before writing: another tab may have added one.
                let current = Self::read_models_file();
                let models = custom_provider::keep_declared_limits(&current, &id, models);
                custom.models = models.clone();
                let written = custom_provider::upsert(
                    &current,
                    &id,
                    &custom_provider::entry(&name, &url, &models),
                )
                .map_err(|_| ())
                .and_then(|json| write_atomic(&Self::models_path(), &json).map_err(|_| ()));
                match written {
                    Ok(()) => this.store_custom_key(id, name, key, window, cx),
                    Err(()) => {
                        custom.problem = Some(language::text(cx, "providers.custom.error.file"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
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
        let found = custom.models.len();
        let busy = custom.fetching;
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
            .when(found > 0, |d| {
                d.child(notice(
                    IconName::CircleCheck,
                    ui::success(),
                    language::text(cx, "providers.custom.models_ready")
                        .replace("{n}", &found.to_string()),
                ))
            })
            .when_some(custom.problem.clone(), |d, problem| {
                d.child(notice(IconName::CircleAlert, ui::warning(), problem))
            })
            .when_some(custom.fetch_error.clone(), |d, error| {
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
                                    "providers.custom.add"
                                },
                            ))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.save_custom(window, cx)),
                            ),
                    ),
            );
        column.into_any_element()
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
}
