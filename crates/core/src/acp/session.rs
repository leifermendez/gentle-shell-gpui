//! LAYER: Domain
//! BigO: O(n) score:3
//! keywords: [AgentInfo, AuthMethod, Session, ConfigOption]
//! GOAL: Read what an ACP agent says about itself and a new session: sign-in methods and mode/model choices.

use serde_json::Value;

/// What `initialize` answered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentInfo {
    /// How the agent can be signed in (`cursor_login`).
    pub auth_methods: Vec<AuthMethod>,
    /// Whether `session/load` resumes an earlier session.
    pub load_session: bool,
    /// Whether prompts may carry images.
    pub image_prompts: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthMethod {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
}

pub fn parse_initialize(result: &Value) -> AgentInfo {
    let capabilities = &result["agentCapabilities"];
    AgentInfo {
        auth_methods: result["authMethods"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|method| {
                let id = method["id"].as_str()?.to_string();
                Some(AuthMethod {
                    name: method["name"].as_str().unwrap_or(&id).to_string(),
                    description: method["description"].as_str().map(str::to_string),
                    id,
                })
            })
            .collect(),
        load_session: capabilities["loadSession"].as_bool().unwrap_or(false),
        image_prompts: capabilities["promptCapabilities"]["image"]
            .as_bool()
            .unwrap_or(false),
    }
}

/// A session the agent opened, with the choices its pickers offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    pub options: Vec<ConfigOption>,
}

impl Session {
    /// The option with `id` (`mode`, `model`).
    pub fn option(&self, id: &str) -> Option<&ConfigOption> {
        self.options.iter().find(|option| option.id == id)
    }
}

/// A select config option: a picker in the composer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigOption {
    pub id: String,
    pub name: String,
    pub category: Option<String>,
    /// The chosen value.
    pub current: String,
    pub choices: Vec<Choice>,
}

impl ConfigOption {
    /// The visible name of the chosen value.
    pub fn current_name(&self) -> Option<&str> {
        self.choices
            .iter()
            .find(|choice| choice.value == self.current)
            .map(|choice| choice.name.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub name: String,
    pub description: Option<String>,
}

/// The session `session/new` opened, or `None` without a session id. An agent
/// that predates config options still gets mode and model pickers, from its
/// `modes` and `models`.
pub fn parse_new_session(result: &Value) -> Option<Session> {
    let id = result["sessionId"].as_str()?.to_string();
    let mut options = parse_config_options(result);
    if !options.iter().any(|option| option.id == "mode") {
        options.extend(legacy_option(
            &result["modes"],
            ("mode", "Mode"),
            ("currentModeId", "availableModes", "id"),
        ));
    }
    if !options.iter().any(|option| option.id == "model") {
        options.extend(legacy_option(
            &result["models"],
            ("model", "Model"),
            ("currentModelId", "availableModels", "modelId"),
        ));
    }
    Some(Session { id, options })
}

/// The select options in a `configOptions` list (a `session/new` or
/// `session/set_config_option` answer, a `config_option_update`). Other
/// kinds (booleans) are not pickers and are left out.
pub fn parse_config_options(value: &Value) -> Vec<ConfigOption> {
    value["configOptions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|option| option["type"].as_str() == Some("select"))
        .filter_map(|option| {
            let id = option["id"].as_str()?.to_string();
            Some(ConfigOption {
                name: option["name"].as_str().unwrap_or(&id).to_string(),
                category: option["category"].as_str().map(str::to_string),
                current: option["currentValue"].as_str()?.to_string(),
                choices: choices(&option["options"], "value"),
                id,
            })
        })
        .collect()
}

fn legacy_option(
    state: &Value,
    (id, name): (&str, &str),
    (current, available, value_key): (&str, &str, &str),
) -> Option<ConfigOption> {
    let current = state[current].as_str()?.to_string();
    let choices = choices(&state[available], value_key);
    if choices.is_empty() {
        return None;
    }
    Some(ConfigOption {
        id: id.to_string(),
        name: name.to_string(),
        category: Some(id.to_string()),
        current,
        choices,
    })
}

fn choices(list: &Value, value_key: &str) -> Vec<Choice> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|choice| {
            let value = choice[value_key].as_str()?.to_string();
            Some(Choice {
                name: choice["name"].as_str().unwrap_or(&value).to_string(),
                description: choice["description"].as_str().map(str::to_string),
                value,
            })
        })
        .collect()
}
