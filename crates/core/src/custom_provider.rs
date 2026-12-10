//! A provider the user adds by hand: any endpoint that speaks the OpenAI
//! chat-completions API. It lives in the agent engine's `models.json`
//! (`providers.<id>` with `baseUrl`, `api` and its models), and its API key
//! goes to `auth.json` through the engine itself, so nothing here ever reads
//! or writes a credential.
//!
//! `models.json` is the engine's file: every unknown key it already has is
//! kept as it is, and only the one provider entry is added or removed.

use serde_json::{Map, Value, json};

/// The API type a custom endpoint is declared with: the OpenAI-compatible
/// shape every proxy and gateway speaks.
pub const API: &str = "openai-completions";

/// Why a base URL cannot be used, as a locale key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrlProblem {
    Empty,
    NotHttp,
    HasSpaces,
    HasQuery,
}

impl UrlProblem {
    pub fn locale_key(self) -> &'static str {
        match self {
            UrlProblem::Empty => "providers.custom.error.url_empty",
            UrlProblem::NotHttp => "providers.custom.error.url_not_http",
            UrlProblem::HasSpaces => "providers.custom.error.url_spaces",
            UrlProblem::HasQuery => "providers.custom.error.url_query",
        }
    }
}

/// The provider id a name becomes: lowercase alphanumerics in runs, joined
/// by dashes (`Mi Gateway!` → `mi-gateway`). The engine keys providers by id,
/// so the id is what `auth.json` and the model list refer to.
pub fn id_for(name: &str) -> Option<String> {
    let mut id = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            id.push(c.to_ascii_lowercase());
        } else if !id.is_empty() && !id.ends_with('-') {
            id.push('-');
        }
    }
    let id = id.trim_matches('-').to_string();
    // A name with no ASCII letter or digit at all (`Ñandú`) gets a generic
    // id rather than none: the engine only needs something unique.
    Some(id).filter(|id| !id.is_empty())
}

/// The first free id for `name` among `taken` (`mi-gateway`, `mi-gateway-2`,
/// …), so adding a provider twice does not overwrite the first.
pub fn free_id<'a>(name: &str, taken: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let base = id_for(name)?;
    let taken: Vec<&str> = taken.into_iter().collect();
    if !taken.contains(&base.as_str()) {
        return Some(base);
    }
    (2..1000)
        .map(|n| format!("{base}-{n}"))
        .find(|candidate| !taken.contains(&candidate.as_str()))
}

/// Why `base_url` cannot be used, if it cannot. A trailing slash is fine and
/// is dropped by [`normalized_url`].
pub fn url_problem(base_url: &str) -> Option<UrlProblem> {
    let url = base_url.trim();
    if url.is_empty() {
        return Some(UrlProblem::Empty);
    }
    if url.chars().any(char::is_whitespace) {
        return Some(UrlProblem::HasSpaces);
    }
    let lower = url.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return Some(UrlProblem::NotHttp);
    }
    if url.contains('?') || url.contains('#') {
        return Some(UrlProblem::HasQuery);
    }
    None
}

/// The base URL as it is stored: trimmed, without a trailing slash.
pub fn normalized_url(base_url: &str) -> String {
    base_url.trim().trim_end_matches('/').to_string()
}

/// Where the models of an OpenAI-compatible endpoint are listed.
pub fn models_url(base_url: &str) -> String {
    format!("{}/models", normalized_url(base_url))
}

/// A model an endpoint lists, with the limits it states. A limit it does not
/// state is left out of `models.json`, where the engine assumes its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub id: String,
    /// Prompt plus response, in tokens.
    pub context_window: Option<u64>,
    /// The longest response, in tokens.
    pub max_tokens: Option<u64>,
}

impl Model {
    pub fn named(id: &str) -> Self {
        Self {
            id: id.to_string(),
            context_window: None,
            max_tokens: None,
        }
    }
}

/// The context field names OpenAI-compatible servers use: OpenRouter-style
/// first, then vLLM's own.
const CONTEXT_FIELDS: [&str; 3] = ["context_length", "max_model_len", "context_window"];
const OUTPUT_FIELDS: [&str; 2] = ["max_output_tokens", "max_completion_tokens"];

/// The models in a `GET /models` answer: `{"data": [{"id": …}]}`, or a bare
/// array of ids or of objects. Sorted by id and deduplicated, so the same
/// endpoint always declares the same list.
pub fn parse_models(body: &str) -> Vec<Model> {
    let Ok(json) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let items = match &json {
        Value::Array(items) => items.clone(),
        Value::Object(map) => match map.get("data").or_else(|| map.get("models")) {
            Some(Value::Array(items)) => items.clone(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    let mut models: Vec<Model> = items
        .iter()
        .filter_map(|item| match item {
            Value::String(id) => Some(Model::named(id.trim())),
            Value::Object(map) => {
                let id = map.get("id").or_else(|| map.get("name"))?.as_str()?;
                Some(Model {
                    id: id.trim().to_string(),
                    context_window: first_count(map, &CONTEXT_FIELDS),
                    max_tokens: first_count(map, &OUTPUT_FIELDS),
                })
            }
            _ => None,
        })
        .filter(|model| !model.id.is_empty())
        .collect();
    models.sort_by(|a, b| a.id.cmp(&b.id));
    models.dedup_by(|a, b| a.id == b.id);
    models
}

/// The first of `fields` holding a positive whole number.
fn first_count(map: &Map<String, Value>, fields: &[&str]) -> Option<u64> {
    fields
        .iter()
        .find_map(|field| map.get(*field).and_then(Value::as_u64).filter(|n| *n > 0))
}

/// `models` with the limits provider `id` already declares in `current` for
/// the models the endpoint states none for: a window set by hand for such a
/// model survives adding the provider again.
pub fn keep_declared_limits(current: &str, id: &str, models: Vec<Model>) -> Vec<Model> {
    let declared: Vec<Value> = serde_json::from_str::<Value>(current)
        .ok()
        .and_then(|json| json["providers"][id]["models"].as_array().cloned())
        .unwrap_or_default();
    let limit = |model: &str, field: &str| {
        declared
            .iter()
            .find(|entry| entry["id"].as_str() == Some(model))
            .and_then(|entry| entry[field].as_u64())
            .filter(|n| *n > 0)
    };
    models
        .into_iter()
        .map(|mut model| {
            model.context_window = model
                .context_window
                .or_else(|| limit(&model.id, "contextWindow"));
            model.max_tokens = model.max_tokens.or_else(|| limit(&model.id, "maxTokens"));
            model
        })
        .collect()
}

/// The `models.json` entry for a custom provider: its visible name, its base
/// URL, the OpenAI-compatible API and the models the endpoint lists.
pub fn entry(name: &str, base_url: &str, models: &[Model]) -> Value {
    json!({
        "name": name.trim(),
        "baseUrl": normalized_url(base_url),
        "api": API,
        "models": models.iter().map(model_entry).collect::<Vec<_>>(),
    })
}

fn model_entry(model: &Model) -> Value {
    let mut entry = Map::new();
    entry.insert("id".into(), json!(model.id));
    if let Some(window) = model.context_window {
        entry.insert("contextWindow".into(), json!(window));
    }
    if let Some(max) = model.max_tokens {
        entry.insert("maxTokens".into(), json!(max));
    }
    Value::Object(entry)
}

/// `models.json` with provider `id` set to `entry`, keeping every other key
/// as it is. An unreadable file is refused rather than overwritten: it is the
/// engine's, and it may hold providers this app does not know about.
pub fn upsert(current: &str, id: &str, entry: &Value) -> Result<String, String> {
    let mut root = parse_root(current)?;
    let providers = root
        .entry("providers")
        .or_insert_with(|| Value::Object(Map::new()));
    if !providers.is_object() {
        return Err("`providers` is not an object".to_string());
    }
    providers
        .as_object_mut()
        .expect("checked above")
        .insert(id.to_string(), entry.clone());
    serde_json::to_string_pretty(&Value::Object(root)).map_err(|e| e.to_string())
}

/// `models.json` without provider `id`, keeping every other key. `None` when
/// the provider was not there.
pub fn remove(current: &str, id: &str) -> Result<Option<String>, String> {
    let mut root = parse_root(current)?;
    let removed = root
        .get_mut("providers")
        .and_then(Value::as_object_mut)
        .and_then(|providers| providers.remove(id));
    if removed.is_none() {
        return Ok(None);
    }
    // An empty `providers` object is left in place: removing it would change
    // the file more than the user asked for.
    serde_json::to_string_pretty(&Value::Object(root))
        .map(Some)
        .map_err(|e| e.to_string())
}

/// The provider ids `models.json` declares, in file order.
pub fn ids(current: &str) -> Vec<String> {
    serde_json::from_str::<Value>(current)
        .ok()
        .and_then(|json| json.get("providers").and_then(Value::as_object).cloned())
        .map(|providers| providers.keys().cloned().collect())
        .unwrap_or_default()
}

/// The id of the entry already declaring `name` at `base_url`, so adding the
/// same provider again updates it instead of adding a copy.
pub fn existing_id(current: &str, name: &str, base_url: &str) -> Option<String> {
    let json = serde_json::from_str::<Value>(current).ok()?;
    let url = normalized_url(base_url);
    json.get("providers")?
        .as_object()?
        .iter()
        .find(|(_, entry)| {
            entry.get("name").and_then(Value::as_str) == Some(name.trim())
                && entry
                    .get("baseUrl")
                    .and_then(Value::as_str)
                    .map(normalized_url)
                    .as_deref()
                    == Some(url.as_str())
        })
        .map(|(id, _)| id.clone())
}

/// The visible name a provider entry declares, when it declares one.
pub fn declared_name(current: &str, id: &str) -> Option<String> {
    serde_json::from_str::<Value>(current)
        .ok()?
        .get("providers")?
        .get(id)?
        .get("name")?
        .as_str()
        .map(str::to_string)
}

fn parse_root(current: &str) -> Result<Map<String, Value>, String> {
    if current.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str::<Value>(current) {
        Ok(Value::Object(root)) => Ok(root),
        Ok(_) => Err("models.json is not an object".to_string()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_becomes_a_stable_provider_id() {
        assert_eq!(id_for("Mi Gateway"), Some("mi-gateway".into()));
        assert_eq!(id_for("50x Energy"), Some("50x-energy".into()));
        assert_eq!(id_for("  acme_ai!!  "), Some("acme-ai".into()));
        // Only ASCII letters and digits survive; a name without them has none.
        assert_eq!(id_for("Ñandú"), Some("and".into()));
        assert_eq!(id_for("日本"), None);
        assert_eq!(id_for("   "), None);
    }

    #[test]
    fn a_second_provider_with_the_same_name_gets_its_own_id() {
        assert_eq!(free_id("Acme", []), Some("acme".into()));
        assert_eq!(free_id("Acme", ["acme"]), Some("acme-2".into()));
        assert_eq!(free_id("Acme", ["acme", "acme-2"]), Some("acme-3".into()));
    }

    #[test]
    fn only_plain_http_urls_are_accepted() {
        assert_eq!(url_problem(""), Some(UrlProblem::Empty));
        assert_eq!(url_problem("   "), Some(UrlProblem::Empty));
        assert_eq!(url_problem("api.example.com/v1"), Some(UrlProblem::NotHttp));
        assert_eq!(
            url_problem("https://api.example.com /v1"),
            Some(UrlProblem::HasSpaces)
        );
        assert_eq!(
            url_problem("https://api.example.com/v1?key=1"),
            Some(UrlProblem::HasQuery)
        );
        assert_eq!(url_problem("https://api.ai.50x.energy/v1"), None);
        assert_eq!(url_problem("http://localhost:11434/v1"), None);
    }

    #[test]
    fn the_stored_url_keeps_no_trailing_slash() {
        assert_eq!(
            normalized_url("  https://api.ai.50x.energy/v1/  "),
            "https://api.ai.50x.energy/v1"
        );
        assert_eq!(
            models_url("https://api.ai.50x.energy/v1/"),
            "https://api.ai.50x.energy/v1/models"
        );
    }

    #[test]
    fn the_model_list_comes_from_an_openai_answer() {
        let body = r#"{"object":"list","data":[{"id":"gpt-4o-mini"},{"id":" zeta "},{"id":"gpt-4o-mini"}]}"#;
        let ids =
            |body: &str| -> Vec<String> { parse_models(body).into_iter().map(|m| m.id).collect() };
        assert_eq!(ids(body), vec!["gpt-4o-mini", "zeta"]);
        assert_eq!(ids(r#"["b","a","b"]"#), vec!["a", "b"]);
        assert_eq!(ids(r#"{"models":[{"name":"m"}]}"#), vec!["m".to_string()]);
        assert_eq!(ids("not json"), Vec::<String>::new());
        assert_eq!(ids(r#"{"data":[]}"#), Vec::<String>::new());
    }

    /// A vLLM-style answer, as 50x serves it: the context under
    /// `context_length` (or `max_model_len`), the output cap under
    /// `max_output_tokens`, and some models with neither.
    #[test]
    fn the_model_limits_come_from_the_answer_when_it_has_them() {
        let body = r#"{"object":"list","data":[
            {"id":"zai-org/GLM-5.3","max_model_len":1000000,"context_length":1000000,"max_output_tokens":131072},
            {"id":"qwen3.8-27b","max_model_len":229376},
            {"id":"deepseek-ai/DeepSeek-V4.1-Flash-1017","pricing":{"input":1}},
            {"id":"bad","context_length":"big","max_output_tokens":0}
        ]}"#;
        let models = parse_models(body);
        let limits: Vec<(&str, Option<u64>, Option<u64>)> = models
            .iter()
            .map(|m| (m.id.as_str(), m.context_window, m.max_tokens))
            .collect();
        assert_eq!(
            limits,
            vec![
                ("bad", None, None),
                ("deepseek-ai/DeepSeek-V4.1-Flash-1017", None, None),
                ("qwen3.8-27b", Some(229376), None),
                ("zai-org/GLM-5.3", Some(1000000), Some(131072)),
            ]
        );

        let entry = entry("50x Energy", "https://api.ai.50x.energy/v1", &models);
        let declared = &entry["models"];
        assert_eq!(declared[3]["contextWindow"], 1000000);
        assert_eq!(declared[3]["maxTokens"], 131072);
        assert_eq!(declared[2]["contextWindow"], 229376);
        assert!(declared[2].get("maxTokens").is_none(), "{declared}");
        assert_eq!(
            declared[1],
            json!({"id": "deepseek-ai/DeepSeek-V4.1-Flash-1017"})
        );
    }

    #[test]
    fn adding_a_provider_again_keeps_the_limits_set_by_hand() {
        let current = r#"{"providers":{"50x-energy":{"models":[
            {"id":"deepseek","contextWindow":1048576,"maxTokens":65536},
            {"id":"glm","contextWindow":5}
        ]}}}"#;
        let listed = vec![
            Model::named("deepseek"),
            Model {
                id: "glm".into(),
                context_window: Some(1000000),
                max_tokens: None,
            },
            Model::named("new"),
        ];
        let kept = keep_declared_limits(current, "50x-energy", listed.clone());
        assert_eq!(kept[0].context_window, Some(1048576));
        assert_eq!(kept[0].max_tokens, Some(65536));
        assert_eq!(kept[1].context_window, Some(1000000), "the endpoint wins");
        assert_eq!(kept[2], Model::named("new"));
        assert_eq!(
            keep_declared_limits(current, "other", listed.clone()),
            listed
        );
    }

    #[test]
    fn adding_a_provider_keeps_the_keys_the_file_already_had() {
        let current = r#"{"$schema":"x","providers":{"fireworks":{"models":[]}},"other":7}"#;
        let entry = entry(
            "50x Energy",
            "https://api.ai.50x.energy/v1/",
            &[Model::named("m2")],
        );
        let next = upsert(current, "fiftyx", &entry).unwrap();
        let json: Value = serde_json::from_str(&next).unwrap();
        assert_eq!(json["$schema"], "x");
        assert_eq!(json["other"], 7);
        assert_eq!(json["providers"]["fireworks"]["models"], json!([]));
        assert_eq!(json["providers"]["fiftyx"]["name"], "50x Energy");
        assert_eq!(
            json["providers"]["fiftyx"]["baseUrl"],
            "https://api.ai.50x.energy/v1"
        );
        assert_eq!(json["providers"]["fiftyx"]["api"], API);
        assert_eq!(json["providers"]["fiftyx"]["models"][0]["id"], "m2");
        assert_eq!(ids(&next), vec!["fireworks", "fiftyx"]);
        assert_eq!(
            declared_name(&next, "fiftyx").as_deref(),
            Some("50x Energy")
        );
    }

    #[test]
    fn a_file_that_is_not_an_object_is_refused_not_overwritten() {
        assert!(upsert("[1,2]", "acme", &entry("Acme", "https://a.b/v1", &[])).is_err());
        assert!(upsert("{oops", "acme", &entry("Acme", "https://a.b/v1", &[])).is_err());
        assert!(
            upsert(
                r#"{"providers":[]}"#,
                "acme",
                &entry("A", "https://a.b", &[])
            )
            .is_err()
        );
        // An empty or missing file starts one.
        assert!(upsert("", "acme", &entry("Acme", "https://a.b/v1", &[])).is_ok());
        let created = upsert("", "acme", &entry("Acme", "https://a.b/v1", &[])).unwrap();
        assert_eq!(ids(&created), vec!["acme"]);
    }

    #[test]
    fn removing_a_provider_leaves_the_rest_alone() {
        let current = upsert(
            r#"{"providers":{"keep":{}}}"#,
            "gone",
            &entry("Gone", "https://a.b/v1", &[]),
        )
        .unwrap();
        let next = remove(&current, "gone").unwrap().unwrap();
        assert_eq!(ids(&next), vec!["keep"]);
        assert_eq!(remove(&next, "gone").unwrap(), None);
    }
}
