//! A provider the user adds by hand: any endpoint that speaks the OpenAI
//! chat-completions API. It lives in the agent engine's `models.json`
//! (`providers.<id>` with `baseUrl`, `api` and its models), and its API key
//! goes to `auth.json` through the engine itself, so nothing here ever reads
//! or writes a credential.
//!
//! `models.json` is the engine's file: every unknown key it already has is
//! kept as it is, and only the one provider entry is added or removed.

use std::collections::HashMap;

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

/// Pi's context window when a custom model declares none.
pub const PI_CONTEXT: u64 = 128_000;

/// Common context sizes offered when confirming a custom model.
pub const CONTEXT_PRESETS: [u64; 4] = [128_000, 200_000, 262_144, 1_000_000];

/// A model an endpoint lists, with the limits it states. A limit it does not
/// state is left out of `models.json`, where the engine assumes its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub id: String,
    /// Prompt plus response, in tokens.
    pub context_window: Option<u64>,
    /// The longest response, in tokens.
    pub max_tokens: Option<u64>,
    /// Whether the model supports thinking. `None` when neither the endpoint
    /// nor a previous declaration said.
    pub reasoning: Option<bool>,
}

impl Model {
    pub fn named(id: &str) -> Self {
        Self {
            id: id.to_string(),
            context_window: None,
            max_tokens: None,
            reasoning: None,
        }
    }

    /// The context the review shows: what is known, or Pi's default.
    pub fn shown_context(&self) -> u64 {
        self.context_window.unwrap_or(PI_CONTEXT)
    }

    /// Whether the review treats the model as having effort levels.
    pub fn shown_reasoning(&self) -> bool {
        self.reasoning.unwrap_or(false)
    }
}

/// The context field names OpenAI-compatible servers use: OpenRouter-style
/// first, then vLLM's own.
const CONTEXT_FIELDS: [&str; 4] = [
    "context_length",
    "max_model_len",
    "context_window",
    "max_context_length",
];
const OUTPUT_FIELDS: [&str; 2] = ["max_output_tokens", "max_completion_tokens"];
const REASONING_PARAMS: [&str; 3] = ["reasoning", "reasoning_effort", "include_reasoning"];

/// The models in a `GET /models` answer: `{"data": [{"id": …}]}`, or a bare
/// array of ids or of objects. Sorted by id and deduplicated, so the same
/// endpoint always declares the same list.
pub fn parse_models(body: &str) -> Vec<Model> {
    let Ok(json) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let items = match &json {
        Value::Array(items) => items,
        Value::Object(map) => match map.get("data").or_else(|| map.get("models")) {
            Some(Value::Array(items)) => items,
            _ => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    let mut models: Vec<Model> = items
        .iter()
        .filter_map(|item| match item {
            Value::String(id) => Some(Model::named(id.trim())),
            Value::Object(map) => {
                let id = map.get("id").or_else(|| map.get("name"))?.as_str()?;
                Some(Model {
                    id: id.trim().to_string(),
                    context_window: context_of(map),
                    max_tokens: output_of(map),
                    reasoning: reasoning_of(map),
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

fn nested<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a Map<String, Value>> {
    map.get(key).and_then(Value::as_object)
}

fn context_of(map: &Map<String, Value>) -> Option<u64> {
    first_count(map, &CONTEXT_FIELDS).or_else(|| {
        nested(map, "top_provider").and_then(|provider| first_count(provider, &CONTEXT_FIELDS))
    })
}

fn output_of(map: &Map<String, Value>) -> Option<u64> {
    first_count(map, &OUTPUT_FIELDS).or_else(|| {
        nested(map, "top_provider").and_then(|provider| first_count(provider, &OUTPUT_FIELDS))
    })
}

/// Whether the endpoint says the model can reason. A missing answer is left
/// unknown: the review asks, and Pi otherwise assumes it cannot.
fn reasoning_of(map: &Map<String, Value>) -> Option<bool> {
    if let Some(flag) = map.get("reasoning").and_then(Value::as_bool) {
        return Some(flag);
    }
    if let Some(flag) = map.get("supports_reasoning").and_then(Value::as_bool) {
        return Some(flag);
    }
    let params = map.get("supported_parameters").and_then(Value::as_array)?;
    params
        .iter()
        .filter_map(Value::as_str)
        .any(|name| REASONING_PARAMS.contains(&name))
        .then_some(true)
}

/// A context window typed as tokens (`1000000`) or with a `k` / `m` suffix
/// (`128k`, `1M`). Commas and underscores are ignored.
pub fn parse_context(text: &str) -> Option<u64> {
    let cleaned: String = text
        .trim()
        .chars()
        .filter(|c| *c != ',' && *c != '_' && !c.is_whitespace())
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    let lower = cleaned.to_ascii_lowercase();
    let (number, scale) = if let Some(n) = lower.strip_suffix('m') {
        (n, 1_000_000f64)
    } else if let Some(n) = lower.strip_suffix('k') {
        (n, 1_000f64)
    } else {
        (lower.as_str(), 1f64)
    };
    let value: f64 = number.parse().ok()?;
    if !value.is_finite() || value <= 0.0 {
        return None;
    }
    let tokens = (value * scale).round();
    if tokens < 1.0 || tokens > u64::MAX as f64 {
        return None;
    }
    Some(tokens as u64)
}

/// `models` with the limits and reasoning flag provider `id` already
/// declares in `current` for the models the endpoint states none for: a
/// window or effort mode set by hand for such a model survives adding the
/// provider again.
pub fn keep_declared_limits(current: &str, id: &str, mut models: Vec<Model>) -> Vec<Model> {
    let Ok(json) = serde_json::from_str::<Value>(current) else {
        return models;
    };
    let Some(declared) = json["providers"][id]["models"].as_array() else {
        return models;
    };
    // Borrow the first declaration per id, even if a hand-edited file repeats it.
    let mut by_id = HashMap::with_capacity(declared.len());
    for entry in declared {
        if let Some(id) = entry["id"].as_str() {
            by_id.entry(id).or_insert(entry);
        }
    }
    for model in &mut models {
        let Some(entry) = by_id.get(model.id.as_str()) else {
            continue;
        };
        let limit = |field: &str| entry[field].as_u64().filter(|n| *n > 0);
        model.context_window = model.context_window.or_else(|| limit("contextWindow"));
        model.max_tokens = model.max_tokens.or_else(|| limit("maxTokens"));
        model.reasoning = model.reasoning.or_else(|| entry["reasoning"].as_bool());
    }
    models
}

/// The models as the review confirmed them: every one declares the context
/// it will use (Pi's default when none was chosen) and whether it reasons.
pub fn confirmed(models: &[Model]) -> Vec<Model> {
    models
        .iter()
        .map(|model| Model {
            id: model.id.clone(),
            context_window: Some(model.shown_context()),
            max_tokens: model.max_tokens,
            reasoning: Some(model.shown_reasoning()),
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
    if let Some(reasoning) = model.reasoning {
        entry.insert("reasoning".into(), json!(reasoning));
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
    let Ok(json) = serde_json::from_str::<Value>(current) else {
        return Vec::new();
    };
    json["providers"]
        .as_object()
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
        let limits: Vec<_> = models
            .iter()
            .map(|m| (m.id.as_str(), m.context_window, m.max_tokens, m.reasoning))
            .collect();
        assert_eq!(
            limits,
            vec![
                ("bad", None, None, None),
                ("deepseek-ai/DeepSeek-V4.1-Flash-1017", None, None, None),
                ("qwen3.8-27b", Some(229376), None, None),
                ("zai-org/GLM-5.3", Some(1000000), Some(131072), None),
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
                reasoning: None,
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

    #[test]
    fn nested_openrouter_limits_and_reasoning_are_read() {
        let body = r#"{"data":[{
            "id":"anthropic/claude",
            "top_provider":{"context_length":200000,"max_completion_tokens":64000},
            "supported_parameters":["temperature","reasoning"]
        }]}"#;
        let models = parse_models(body);
        assert_eq!(models[0].context_window, Some(200000));
        assert_eq!(models[0].max_tokens, Some(64000));
        assert_eq!(models[0].reasoning, Some(true));
    }

    #[test]
    fn a_typed_context_accepts_tokens_and_suffixes() {
        assert_eq!(parse_context("1000000"), Some(1_000_000));
        assert_eq!(parse_context("1M"), Some(1_000_000));
        assert_eq!(parse_context("1m"), Some(1_000_000));
        assert_eq!(parse_context("128k"), Some(128_000));
        assert_eq!(parse_context(" 1,000,000 "), Some(1_000_000));
        assert_eq!(parse_context("1.5m"), Some(1_500_000));
        assert_eq!(parse_context(""), None);
        assert_eq!(parse_context("0"), None);
        assert_eq!(parse_context("big"), None);
    }

    #[test]
    fn a_repeated_id_uses_the_first_declaration_and_only_fills_missing_fields() {
        let current = r#"{"providers":{"p":{"models":[
            {"id":"m","contextWindow":200000,"maxTokens":8000,"reasoning":false},
            {"id":"m","contextWindow":500000,"maxTokens":9000,"reasoning":true}
        ]}}}"#;
        let listed = parse_models(r#"[{"id":"m","context_length":1000000},"other"]"#);
        let kept = keep_declared_limits(current, "p", listed);
        assert_eq!(kept[0].context_window, Some(1_000_000));
        assert_eq!(kept[0].max_tokens, Some(8_000));
        assert_eq!(kept[0].reasoning, Some(false));
        assert_eq!(kept[1], Model::named("other"));
    }

    #[test]
    fn adding_a_provider_again_keeps_a_reasoning_flag_set_by_hand() {
        let current = r#"{"providers":{"acme":{"models":[
            {"id":"thinker","reasoning":true,"contextWindow":1000000}
        ]}}}"#;
        let kept = keep_declared_limits(current, "acme", vec![Model::named("thinker")]);
        assert_eq!(kept[0].reasoning, Some(true));
        assert_eq!(kept[0].context_window, Some(1000000));
        let listed = vec![Model {
            id: "thinker".into(),
            context_window: None,
            max_tokens: None,
            reasoning: Some(false),
        }];
        assert_eq!(
            keep_declared_limits(current, "acme", listed)[0].reasoning,
            Some(false),
            "the endpoint wins"
        );
    }

    #[test]
    fn confirming_writes_the_context_and_effort_the_review_chose() {
        let models = confirmed(&[
            Model::named("plain"),
            Model {
                id: "thinker".into(),
                context_window: Some(1_000_000),
                max_tokens: None,
                reasoning: Some(true),
            },
        ]);
        assert_eq!(models[0].context_window, Some(PI_CONTEXT));
        assert_eq!(models[0].reasoning, Some(false));
        let entry = entry("Acme", "https://a.b/v1", &models);
        assert_eq!(entry["models"][0]["contextWindow"], PI_CONTEXT);
        assert_eq!(entry["models"][0]["reasoning"], false);
        assert_eq!(entry["models"][1]["contextWindow"], 1_000_000);
        assert_eq!(entry["models"][1]["reasoning"], true);
    }
}
