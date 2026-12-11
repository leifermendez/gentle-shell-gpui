//! LAYER: Domain
//! BigO: O(n) score:3
//! keywords: [BitSnapshot, ParseState, SettingsCommand, ClampPosition]
//! GOAL: Read Bit's published state and decide its commands, form rules and placement without IO.
//! Bit, the summary mascot over an agent tab's conversation
//! (`odd/tasks/bit-summary-mascot.md`): the state the bundled `gentle-bit`
//! extension publishes on its [`STATE_WIDGET`] widget (one JSON line, the
//! Herdr `DesktopFeedBit` shape), read defensively ([`parse_state`]); the
//! `/gentle-bit:event` commands the app sends back ([`refresh_command`],
//! [`settings_command`], [`prompt_command`]); the settings form's rules
//! ([`parse_cap`], [`settings_from_form`], [`behavior_change`]); and the
//! view's numbers and placement
//! ([`usd`], [`latency`], [`per_million`], [`clamp_position`],
//! [`place_bubble`], [`place_panel`]).

use serde_json::{Map, Value, json};

/// The widget key the extension publishes Bit's state on.
pub const STATE_WIDGET: &str = "gentle-bit.state";
/// The hidden extension command the app drives Bit with.
pub const EVENT_COMMAND: &str = "gentle-bit:event";
/// The daily cap the extension starts with, in dollars.
pub const DEFAULT_CAP_USD: f64 = 2.;
/// The highest daily cap a person may set, in dollars.
pub const MAX_CAP_USD: f64 = 100.;
/// The longest behavior prompt the extension keeps, in characters.
pub const BEHAVIOR_MAX_CHARS: usize = 2000;
/// Room kept between Bit's pieces and the conversation's edges, px.
pub const MARGIN: f32 = 8.;
/// Space between the avatar and the bubble or panel next to it, px.
pub const GAP: f32 = 10.;

/// What Bit is showing, the extension's `state`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum State {
    Green,
    Working,
    Waiting,
    Failed,
    #[default]
    Idle,
}

impl State {
    /// An unknown or missing value reads as [`State::Idle`].
    pub fn parse(value: &str) -> Self {
        match value {
            "green" => Self::Green,
            "working" => Self::Working,
            "waiting" => Self::Waiting,
            "failed" => Self::Failed,
            _ => Self::Idle,
        }
    }
}

/// When Bit writes a new summary on its own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Refresh {
    #[default]
    Todos,
    TodosAndCommands,
    Manual,
}

impl Refresh {
    /// In the order the settings panel offers them.
    pub const ALL: [Refresh; 3] = [Self::Todos, Self::TodosAndCommands, Self::Manual];

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == value)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Todos => "todos",
            Self::TodosAndCommands => "todos_and_commands",
            Self::Manual => "manual",
        }
    }
}

/// How much reasoning effort Bit requests from the summary model.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Reasoning {
    #[default]
    Minimal,
    Low,
    Medium,
    High,
}

impl Reasoning {
    /// In the order the settings panel offers them.
    pub const ALL: [Reasoning; 4] = [Self::Minimal, Self::Low, Self::Medium, Self::High];

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == value)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Minimal => "minimal",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

/// The three lines of the bubble.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    pub progress: String,
    pub task: String,
    pub next: String,
}

/// The model that wrote the last summary.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModelRef {
    pub id: String,
    pub name: String,
}

/// Bit's settings, as the extension keeps them.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// `auto` or `<provider>/<id>`.
    pub model: String,
    pub daily_cap_usd: f64,
    pub refresh: Refresh,
    pub reasoning: Reasoning,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            model: "auto".into(),
            daily_cap_usd: DEFAULT_CAP_USD,
            refresh: Refresh::default(),
            reasoning: Reasoning::default(),
        }
    }
}

impl Settings {
    pub fn is_auto(&self) -> bool {
        self.model == "auto"
    }
}

/// One connected model Bit may summarize with.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Provider {
    /// `<provider>/<id>`, what [`Settings::model`] names.
    pub id: String,
    pub provider: String,
    pub provider_name: String,
    pub model: String,
    pub name: String,
    pub cost_per_1m: Option<f64>,
    pub latency_ms: Option<f64>,
    /// The one Auto picks (the cheapest).
    pub auto: bool,
}

impl Provider {
    /// The provider's name for a row: its display name, else its key, else the id.
    pub fn title(&self) -> &str {
        first_filled(&[&self.provider_name, &self.provider, &self.id])
    }

    /// The model's name for a row: the model id, else its name, else the id.
    pub fn model_title(&self) -> &str {
        first_filled(&[&self.model, &self.name, &self.id])
    }
}

/// Bit's behavior prompt, the part of its system prompt a person may
/// replace (the answer format always follows it).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Behavior {
    /// The custom prompt; `None` while Bit uses its own.
    pub prompt: Option<String>,
    pub default_prompt: String,
    pub max_chars: usize,
}

impl Behavior {
    /// The prompt in use: the custom one, else Bit's own.
    pub fn current(&self) -> &str {
        self.prompt.as_deref().unwrap_or(&self.default_prompt)
    }
}

/// One published state of Bit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub state: State,
    pub summary: Option<Summary>,
    /// Milliseconds since the Unix epoch.
    pub updated_at: Option<f64>,
    pub model: Option<ModelRef>,
    pub latency_ms: Option<f64>,
    pub cost_usd: Option<f64>,
    pub error: Option<String>,
    pub cap_reached: bool,
    pub spent_today_usd: f64,
    pub settings: Settings,
    pub providers: Vec<Provider>,
    /// `None` from an extension that predates the behavior prompt.
    pub behavior: Option<Behavior>,
}

impl Snapshot {
    /// The provider Auto picks, if the extension marked one.
    pub fn auto_provider(&self) -> Option<&Provider> {
        self.providers.iter().find(|p| p.auto)
    }
}

/// The extension's widget line as a [`Snapshot`]: `None` unless it is a JSON
/// object. Missing or mistyped fields take their defaults.
pub fn parse_state(line: &str) -> Option<Snapshot> {
    let value: Value = serde_json::from_str(line).ok()?;
    let bit = value.as_object()?;
    let settings = bit.get("settings").and_then(Value::as_object);
    let setting = |key: &str| settings.and_then(|s| s.get(key));
    let defaults = Settings::default();
    Some(Snapshot {
        state: State::parse(text(bit, "state")),
        summary: bit
            .get("summary")
            .and_then(Value::as_object)
            .map(|s| Summary {
                progress: text(s, "progress").into(),
                task: text(s, "task").into(),
                next: text(s, "next").into(),
            }),
        updated_at: number(bit, "updatedAt"),
        model: bit
            .get("model")
            .and_then(Value::as_object)
            .map(|m| ModelRef {
                id: text(m, "id").into(),
                name: text(m, "name").into(),
            }),
        latency_ms: number(bit, "latencyMs"),
        cost_usd: number(bit, "costUsd"),
        error: Some(text(bit, "error").trim())
            .filter(|e| !e.is_empty())
            .map(String::from),
        cap_reached: bit.get("capReached") == Some(&Value::Bool(true)),
        spent_today_usd: number(bit, "spentTodayUsd").unwrap_or(0.),
        settings: Settings {
            model: setting("model")
                .and_then(Value::as_str)
                .filter(|m| !m.is_empty())
                .map_or(defaults.model, String::from),
            daily_cap_usd: setting("dailyCapUsd")
                .and_then(Value::as_f64)
                .unwrap_or(defaults.daily_cap_usd),
            refresh: setting("refresh")
                .and_then(Value::as_str)
                .and_then(Refresh::parse)
                .unwrap_or(defaults.refresh),
            reasoning: setting("reasoning")
                .and_then(Value::as_str)
                .and_then(Reasoning::parse)
                .unwrap_or(defaults.reasoning),
        },
        providers: bit
            .get("providers")
            .and_then(Value::as_array)
            .map(|rows| rows.iter().filter_map(provider).collect())
            .unwrap_or_default(),
        behavior: bit
            .get("behavior")
            .and_then(Value::as_object)
            .map(|b| Behavior {
                prompt: Some(text(b, "prompt").trim())
                    .filter(|p| !p.is_empty())
                    .map(String::from),
                default_prompt: text(b, "defaultPrompt").into(),
                max_chars: b
                    .get("maxLength")
                    .and_then(Value::as_u64)
                    .and_then(|n| usize::try_from(n).ok())
                    .unwrap_or(BEHAVIOR_MAX_CHARS),
            }),
    })
}

fn provider(row: &Value) -> Option<Provider> {
    let row = row.as_object()?;
    let id = text(row, "id");
    if id.is_empty() {
        return None;
    }
    Some(Provider {
        id: id.into(),
        provider: text(row, "provider").into(),
        provider_name: text(row, "providerName").into(),
        model: text(row, "model").into(),
        name: text(row, "name").into(),
        cost_per_1m: number(row, "costPer1M"),
        latency_ms: number(row, "latencyMs"),
        auto: row.get("auto") == Some(&Value::Bool(true)),
    })
}

fn text<'a>(object: &'a Map<String, Value>, key: &str) -> &'a str {
    object.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn number(object: &Map<String, Value>, key: &str) -> Option<f64> {
    object
        .get(key)
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
}

/// `/gentle-bit:event {"op":"refresh"}`: write a summary now.
pub fn refresh_command() -> String {
    event(json!({"op": "refresh"}))
}

/// `/gentle-bit:event {"op":"settings",…}`: save `settings`.
pub fn settings_command(settings: &Settings) -> String {
    event(json!({
        "op": "settings",
        "model": settings.model,
        "dailyCapUsd": settings.daily_cap_usd,
        "refresh": settings.refresh.as_str(),
        "reasoning": settings.reasoning.as_str(),
    }))
}

/// `/gentle-bit:event {"op":"prompt","prompt":…}`: use `prompt` as Bit's
/// behavior; empty goes back to Bit's own.
pub fn prompt_command(prompt: &str) -> String {
    event(json!({"op": "prompt", "prompt": prompt}))
}

fn event(payload: Value) -> String {
    format!("/{EVENT_COMMAND} {payload}")
}

/// Whether `usd` is a daily cap a person may set: above $0, up to $100.
pub fn valid_cap(usd: f64) -> bool {
    usd > 0. && usd <= MAX_CAP_USD
}

/// The daily cap field's text as dollars (an optional leading `$`), or
/// `None` when it is not a number in `0 < x <= 100`.
pub fn parse_cap(text: &str) -> Option<f64> {
    let text = text.trim();
    let digits = text.strip_prefix('$').unwrap_or(text).trim_start();
    let plain = !digits.is_empty()
        && digits.chars().all(|c| c.is_ascii_digit() || c == '.')
        && digits.matches('.').count() <= 1
        && digits != ".";
    plain
        .then(|| digits.parse::<f64>().ok())
        .flatten()
        .filter(|cap| valid_cap(*cap))
}

/// Why the settings form can't be saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormError {
    /// The daily cap is not in `0 < x <= 100`.
    Cap,
    /// Auto is off and no model is picked.
    NoModel,
    /// The behavior prompt is longer than [`BEHAVIOR_MAX_CHARS`].
    Behavior,
}

/// The behavior field's length as the extension counts it: characters of
/// the trimmed text, not bytes.
pub fn behavior_chars(text: &str) -> usize {
    text.trim().chars().count()
}

/// Whether the extension takes `text` as a behavior prompt.
pub fn valid_behavior(text: &str) -> bool {
    behavior_chars(text) <= BEHAVIOR_MAX_CHARS
}

/// The prompt to send for the behavior field's `text`, `None` when it
/// matches what the extension keeps. Bit's own text (or none) sends the
/// empty prompt, so the default stays the default.
pub fn behavior_change(text: &str, behavior: &Behavior) -> Result<Option<String>, FormError> {
    if !valid_behavior(text) {
        return Err(FormError::Behavior);
    }
    let text = text.trim();
    let wanted = if text == behavior.default_prompt.trim() {
        ""
    } else {
        text
    };
    let kept = behavior.prompt.as_deref().unwrap_or_default();
    Ok((wanted != kept).then(|| wanted.to_string()))
}

/// The settings the form describes: Auto, or the picked `model`.
pub fn settings_from_form(
    auto: bool,
    model: Option<&str>,
    refresh: Refresh,
    reasoning: Reasoning,
    cap: &str,
) -> Result<Settings, FormError> {
    let daily_cap_usd = parse_cap(cap).ok_or(FormError::Cap)?;
    let model = if auto {
        "auto".to_string()
    } else {
        model
            .filter(|m| !m.is_empty())
            .ok_or(FormError::NoModel)?
            .to_string()
    };
    Ok(Settings {
        model,
        daily_cap_usd,
        refresh,
        reasoning,
    })
}

/// Dollars as the bubble shows them: `$0`, `$0.0004`, `$0.035`, `$1.20`.
pub fn usd(value: f64) -> String {
    if value == 0. {
        "$0".into()
    } else if value < 0.01 {
        format!("${value:.4}")
    } else if value < 1. {
        format!("${value:.3}")
    } else {
        format!("${value:.2}")
    }
}

/// A latency as `820 ms` under a second, `1.2 s` from there.
pub fn latency(ms: f64) -> String {
    if ms.round() < 1000. {
        format!("{} ms", ms.round())
    } else {
        format!("{:.1} s", ms / 1000.)
    }
}

/// A price per million tokens, `$0.07`; `None` when it is free.
pub fn per_million(cost: f64) -> Option<String> {
    (cost > 0.).then(|| format!("${cost:.2}"))
}

/// The model Auto picks, as `DeepSeek · deepseek-v4.1-flash`.
pub fn auto_label(snapshot: &Snapshot) -> Option<String> {
    snapshot
        .auto_provider()
        .map(|p| format!("{} · {}", p.title(), p.model_title()))
}

/// The bubble's footer: model, latency and cost of the last summary,
/// without the parts it doesn't know.
pub fn footer(snapshot: &Snapshot) -> Vec<String> {
    let model = snapshot
        .model
        .as_ref()
        .map(|m| first_filled(&[&m.name, &m.id]))
        .filter(|m| !m.is_empty())
        .map(String::from);
    model
        .into_iter()
        .chain(snapshot.latency_ms.map(latency))
        .chain(snapshot.cost_usd.map(usd))
        .collect()
}

/// Whether the bubble is open after the state goes from `before` to `now`:
/// it opens by itself once each time Bit starts waiting.
pub fn next_open(before: Option<State>, now: State, open: bool) -> bool {
    (now == State::Waiting && before != Some(State::Waiting)) || open
}

/// How long ago a summary was written, for the bubble's header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Age {
    JustNow,
    Seconds(u64),
    Minutes(u64),
    Hours(u64),
    Days(u64),
}

/// The age of a summary written at `updated_ms`, seen at `now_ms`.
pub fn age(updated_ms: f64, now_ms: f64) -> Age {
    let seconds = ((now_ms - updated_ms) / 1000.).max(0.) as u64;
    match seconds {
        0..10 => Age::JustNow,
        10..60 => Age::Seconds(seconds),
        60..3600 => Age::Minutes(seconds / 60),
        3600..86_400 => Age::Hours(seconds / 3600),
        _ => Age::Days(seconds / 86_400),
    }
}

/// A spot inside the conversation, from its top-left corner, px.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Position {
    pub left: f32,
    pub top: f32,
}

/// A width and a height, px.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Area {
    pub width: f32,
    pub height: f32,
}

/// `pos` moved so a square of `size` stays inside `bounds`, [`MARGIN`] from
/// its edges (at the margin when it can't fit).
pub fn clamp_position(pos: Position, size: f32, bounds: Area) -> Position {
    Position {
        left: fit(pos.left, size, bounds.width),
        top: fit(pos.top, size, bounds.height),
    }
}

/// `value` kept so `size` from it fits in `room`, [`MARGIN`] from both ends.
fn fit(value: f32, size: f32, room: f32) -> f32 {
    value.min(room - size - MARGIN).max(MARGIN)
}

/// Where the bubble goes for an avatar of `avatar` px at `pos`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub left: f32,
    pub width: f32,
    /// Above the avatar (no room below), anchored by its bottom edge.
    pub above: bool,
}

/// The bubble's place: under the avatar unless it doesn't fit there, inside
/// the conversation, narrowed to it; `None` when even `min_width` doesn't fit.
pub fn place_bubble(
    pos: Position,
    avatar: f32,
    bubble: Area,
    min_width: f32,
    bounds: Area,
) -> Option<Placement> {
    let width = bubble.width.min(bounds.width - 2. * MARGIN);
    if width < min_width {
        return None;
    }
    Some(Placement {
        left: fit(pos.left, width, bounds.width),
        width,
        above: pos.top + avatar + GAP + bubble.height > bounds.height - MARGIN,
    })
}

/// The settings panel's top-left corner: beside the avatar, moved in to stay
/// inside the conversation.
pub fn place_panel(pos: Position, avatar: f32, panel: Area, bounds: Area) -> Position {
    Position {
        left: (pos.left + avatar + GAP)
            .min(bounds.width - panel.width - MARGIN)
            .max(MARGIN),
        top: fit(pos.top, panel.height, bounds.height),
    }
}

fn first_filled<'a>(values: &[&'a String]) -> &'a str {
    values
        .iter()
        .find(|v| !v.trim().is_empty())
        .map_or("", |v| v.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> Value {
        json!({
            "state": "waiting",
            "summary": {"progress": "4 of 5 done", "task": "#962 model picker", "next": "Open the PR"},
            "updatedAt": 1_765_000_000_000_u64,
            "model": {"id": "deepseek/deepseek-v4.1-flash", "name": "deepseek-v4.1-flash"},
            "latencyMs": 380,
            "costUsd": 0.0002,
            "error": "  ",
            "capReached": true,
            "spentTodayUsd": 1.5,
            "settings": {"model": "groq/llama-3.1-8b-instant", "dailyCapUsd": 5, "refresh": "todos_and_commands"},
            "providers": [
                {"id": "deepseek/deepseek-v4.1-flash", "provider": "deepseek", "providerName": "DeepSeek",
                 "model": "deepseek-v4.1-flash", "name": "DeepSeek V4.1 Flash", "costPer1M": 0.07, "latencyMs": 380, "auto": true},
                {"id": "groq/llama-3.1-8b-instant", "provider": "groq", "providerName": "",
                 "model": "", "name": "Llama 3.1 8B", "costPer1M": null, "latencyMs": null, "auto": false},
                {"provider": "nameless"}
            ]
        })
    }

    #[test]
    fn parses_a_full_state() {
        let bit = parse_state(&full().to_string()).unwrap();
        assert_eq!(bit.state, State::Waiting);
        assert_eq!(
            bit.summary,
            Some(Summary {
                progress: "4 of 5 done".into(),
                task: "#962 model picker".into(),
                next: "Open the PR".into(),
            })
        );
        assert_eq!(bit.updated_at, Some(1_765_000_000_000.));
        assert_eq!(bit.model.as_ref().unwrap().name, "deepseek-v4.1-flash");
        assert_eq!(bit.latency_ms, Some(380.));
        assert_eq!(bit.cost_usd, Some(0.0002));
        // A blank error is no error.
        assert_eq!(bit.error, None);
        assert!(bit.cap_reached);
        assert_eq!(bit.spent_today_usd, 1.5);
        assert_eq!(
            bit.settings,
            Settings {
                model: "groq/llama-3.1-8b-instant".into(),
                daily_cap_usd: 5.,
                refresh: Refresh::TodosAndCommands,
                reasoning: Reasoning::Minimal,
            }
        );
        // A provider row without an id is dropped.
        assert_eq!(bit.providers.len(), 2);
        let (auto, groq) = (&bit.providers[0], &bit.providers[1]);
        assert!(auto.auto);
        assert_eq!(auto.cost_per_1m, Some(0.07));
        assert_eq!(
            (auto.title(), auto.model_title()),
            ("DeepSeek", "deepseek-v4.1-flash")
        );
        assert_eq!(groq.cost_per_1m, None);
        assert_eq!(groq.latency_ms, None);
        assert_eq!((groq.title(), groq.model_title()), ("groq", "Llama 3.1 8B"));
        assert_eq!(
            bit.auto_provider().map(|p| p.id.as_str()),
            Some(auto.id.as_str())
        );
    }

    #[test]
    fn a_partial_state_takes_the_defaults() {
        let bit =
            parse_state(r#"{"state":"working","summary":null,"error":"rate limited"}"#).unwrap();
        assert_eq!(bit.state, State::Working);
        assert_eq!(bit.summary, None);
        assert_eq!(bit.error.as_deref(), Some("rate limited"));
        assert_eq!(bit.updated_at, None);
        assert_eq!(bit.model, None);
        assert!(!bit.cap_reached);
        assert_eq!(bit.spent_today_usd, 0.);
        assert_eq!(bit.settings, Settings::default());
        assert!(bit.providers.is_empty());
        // Mistyped fields are defaults too; an unknown state is idle.
        let odd = parse_state(
            r#"{"state":"dancing","summary":{"task":7},"latencyMs":"fast","settings":{"refresh":"hourly","dailyCapUsd":"2"}}"#,
        )
        .unwrap();
        assert_eq!(odd.state, State::Idle);
        assert_eq!(odd.summary, Some(Summary::default()));
        assert_eq!(odd.latency_ms, None);
        assert_eq!(odd.settings, Settings::default());
    }

    #[test]
    fn anything_but_an_object_is_no_state() {
        for line in ["", "null", "[]", "\"green\"", "{not json", "42"] {
            assert_eq!(parse_state(line), None, "{line}");
        }
    }

    #[test]
    fn commands_carry_the_event_json() {
        assert_eq!(refresh_command(), r#"/gentle-bit:event {"op":"refresh"}"#);
        let text = settings_command(&Settings {
            model: "auto".into(),
            daily_cap_usd: 2.5,
            refresh: Refresh::Manual,
            reasoning: Reasoning::High,
        });
        let json = text.strip_prefix("/gentle-bit:event ").unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(json).unwrap(),
            json!({"op": "settings", "model": "auto", "dailyCapUsd": 2.5, "refresh": "manual", "reasoning": "high"})
        );
        assert!(crate::commands::hidden(&text));
    }

    #[test]
    fn parses_the_behavior_when_the_extension_sends_it() {
        let mut state = full();
        state["behavior"] = json!({"prompt": "Talk like a pirate.", "defaultPrompt": "You are Bit.", "maxLength": 2000});
        let bit = parse_state(&state.to_string()).unwrap();
        assert_eq!(
            bit.behavior,
            Some(Behavior {
                prompt: Some("Talk like a pirate.".into()),
                default_prompt: "You are Bit.".into(),
                max_chars: 2000,
            })
        );
        // Bit's own prompt: null, or blank.
        for prompt in [Value::Null, json!("  ")] {
            state["behavior"] = json!({"prompt": prompt, "defaultPrompt": "You are Bit."});
            let behavior = parse_state(&state.to_string()).unwrap().behavior.unwrap();
            assert_eq!(behavior.prompt, None);
            assert_eq!(behavior.max_chars, BEHAVIOR_MAX_CHARS);
        }
        // An older extension sends none.
        assert_eq!(parse_state(&full().to_string()).unwrap().behavior, None);
        assert_eq!(parse_state(r#"{"behavior":"x"}"#).unwrap().behavior, None);
    }

    #[test]
    fn the_prompt_command_escapes_its_text() {
        let prompt = "Say \"hi\"\nthen \\ stop";
        let text = prompt_command(prompt);
        assert!(!text.contains('\n'), "one line");
        let json = text.strip_prefix("/gentle-bit:event ").unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(json).unwrap(),
            json!({"op": "prompt", "prompt": prompt})
        );
        assert_eq!(
            prompt_command(""),
            r#"/gentle-bit:event {"op":"prompt","prompt":""}"#
        );
        assert!(crate::commands::hidden(&text));
    }

    #[test]
    fn the_behavior_limit_counts_characters_not_bytes() {
        assert_eq!(BEHAVIOR_MAX_CHARS, 2000);
        assert_eq!(behavior_chars("  ñandú  "), 5);
        assert!(valid_behavior(&"ñ".repeat(2000)));
        assert!(valid_behavior(&format!("  {}\n", "🦀".repeat(2000))));
        assert!(!valid_behavior(&"🦀".repeat(2001)));
        assert!(!valid_behavior(&"x".repeat(2001)));
        assert!(valid_behavior(""));
    }

    #[test]
    fn the_behavior_field_sends_only_a_change() {
        let own = Behavior {
            prompt: None,
            default_prompt: "You are Bit.".into(),
            max_chars: BEHAVIOR_MAX_CHARS,
        };
        // Bit's own text, untouched or reset to: nothing to send.
        assert_eq!(behavior_change(" You are Bit.\n", &own), Ok(None));
        assert_eq!(behavior_change("", &own), Ok(None));
        assert_eq!(
            behavior_change(" Talk like a pirate. ", &own),
            Ok(Some("Talk like a pirate.".into()))
        );
        let custom = Behavior {
            prompt: Some("Talk like a pirate.".into()),
            ..own.clone()
        };
        assert_eq!(behavior_change("Talk like a pirate.", &custom), Ok(None));
        // Back to Bit's own: the empty prompt, so it stays the default.
        assert_eq!(
            behavior_change("You are Bit.", &custom),
            Ok(Some(String::new()))
        );
        assert_eq!(behavior_change("   ", &custom), Ok(Some(String::new())));
        assert_eq!(
            behavior_change(&"x".repeat(2001), &custom),
            Err(FormError::Behavior)
        );
    }

    #[test]
    fn the_cap_is_above_zero_and_up_to_a_hundred() {
        for ok in [0.01, 2., 100.] {
            assert!(valid_cap(ok), "{ok}");
        }
        for bad in [0., -1., 100.01, f64::NAN, f64::INFINITY] {
            assert!(!valid_cap(bad), "{bad}");
        }
        assert_eq!(parse_cap(" 2 "), Some(2.));
        assert_eq!(parse_cap("$ 0.5"), Some(0.5));
        assert_eq!(parse_cap(".25"), Some(0.25));
        assert_eq!(parse_cap("100"), Some(100.));
        for bad in ["", "0", "abc", "101", "-3", "1e2", "2usd", "inf"] {
            assert_eq!(parse_cap(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_form_needs_a_cap_and_a_model() {
        assert_eq!(
            settings_from_form(true, None, Refresh::Todos, Reasoning::Medium, "3"),
            Ok(Settings {
                model: "auto".into(),
                daily_cap_usd: 3.,
                refresh: Refresh::Todos,
                reasoning: Reasoning::Medium,
            })
        );
        assert_eq!(
            settings_from_form(
                false,
                Some("groq/llama"),
                Refresh::Manual,
                Reasoning::Low,
                "$1"
            )
            .map(|s| (s.model, s.reasoning)),
            Ok(("groq/llama".into(), Reasoning::Low))
        );
        assert_eq!(
            settings_from_form(false, None, Refresh::Todos, Reasoning::Minimal, "3"),
            Err(FormError::NoModel)
        );
        assert_eq!(
            settings_from_form(true, None, Refresh::Todos, Reasoning::Minimal, "0"),
            Err(FormError::Cap)
        );
    }

    #[test]
    fn formats_cost_latency_and_price() {
        assert_eq!(usd(0.), "$0");
        assert_eq!(usd(0.0004), "$0.0004");
        assert_eq!(usd(0.035), "$0.035");
        assert_eq!(usd(1.2), "$1.20");
        assert_eq!(latency(820.), "820 ms");
        assert_eq!(latency(999.6), "1.0 s");
        assert_eq!(latency(1234.), "1.2 s");
        assert_eq!(per_million(0.07), Some("$0.07".into()));
        assert_eq!(per_million(1.), Some("$1.00".into()));
        assert_eq!(per_million(0.), None);
    }

    #[test]
    fn labels_auto_and_the_footer() {
        let bit = parse_state(&full().to_string()).unwrap();
        assert_eq!(
            auto_label(&bit),
            Some("DeepSeek · deepseek-v4.1-flash".into())
        );
        assert_eq!(footer(&bit), ["deepseek-v4.1-flash", "380 ms", "$0.0002"]);
        let bare = parse_state(r#"{"model":{"id":"x/y","name":""},"costUsd":0}"#).unwrap();
        assert_eq!(auto_label(&bare), None);
        assert_eq!(footer(&bare), ["x/y", "$0"]);
        assert!(footer(&Snapshot::default()).is_empty());
    }

    #[test]
    fn the_bubble_opens_once_per_wait() {
        assert!(next_open(Some(State::Working), State::Waiting, false));
        assert!(next_open(None, State::Waiting, false));
        // Closed while waiting, it stays closed.
        assert!(!next_open(Some(State::Waiting), State::Waiting, false));
        assert!(!next_open(Some(State::Waiting), State::Green, false));
        assert!(next_open(Some(State::Green), State::Working, true));
    }

    #[test]
    fn ages_a_summary() {
        let now = 1_000_000_000.;
        assert_eq!(age(now - 3_000., now), Age::JustNow);
        assert_eq!(age(now + 5_000., now), Age::JustNow);
        assert_eq!(age(now - 20_000., now), Age::Seconds(20));
        assert_eq!(age(now - 125_000., now), Age::Minutes(2));
        assert_eq!(age(now - 7_200_000., now), Age::Hours(2));
        assert_eq!(age(now - 3. * 86_400_000., now), Age::Days(3));
    }

    #[test]
    fn keeps_the_avatar_inside_the_conversation() {
        let area = Area {
            width: 400.,
            height: 300.,
        };
        let at = |left, top| Position { left, top };
        assert_eq!(clamp_position(at(24., 24.), 76., area), at(24., 24.));
        assert_eq!(
            clamp_position(at(-50., 900.), 76., area),
            at(MARGIN, 300. - 76. - MARGIN)
        );
        assert_eq!(
            clamp_position(at(390., 0.), 76., area),
            at(400. - 76. - MARGIN, MARGIN)
        );
        // Too small to fit: at the margin.
        let tiny = Area {
            width: 50.,
            height: 50.,
        };
        assert_eq!(clamp_position(at(30., 30.), 76., tiny), at(MARGIN, MARGIN));
    }

    #[test]
    fn places_the_bubble_below_above_or_not_at_all() {
        let bubble = Area {
            width: 268.,
            height: 240.,
        };
        let wide = Area {
            width: 800.,
            height: 600.,
        };
        let at = |left, top| Position { left, top };
        assert_eq!(
            place_bubble(at(24., 24.), 76., bubble, 200., wide),
            Some(Placement {
                left: 24.,
                width: 268.,
                above: false
            })
        );
        // No room below: above, and moved in from the right edge.
        assert_eq!(
            place_bubble(at(700., 400.), 76., bubble, 200., wide),
            Some(Placement {
                left: 800. - 268. - MARGIN,
                width: 268.,
                above: true
            })
        );
        // A narrow pane narrows it.
        let narrow = Area {
            width: 236.,
            height: 600.,
        };
        assert_eq!(
            place_bubble(at(24., 24.), 76., bubble, 200., narrow),
            Some(Placement {
                left: MARGIN,
                width: 236. - 2. * MARGIN,
                above: false
            })
        );
        // Narrower than its minimum: hidden.
        let tiny = Area {
            width: 180.,
            height: 600.,
        };
        assert_eq!(place_bubble(at(24., 24.), 76., bubble, 200., tiny), None);
    }

    #[test]
    fn places_the_panel_beside_the_avatar() {
        let panel = Area {
            width: 440.,
            height: 470.,
        };
        let wide = Area {
            width: 1200.,
            height: 800.,
        };
        let at = |left, top| Position { left, top };
        assert_eq!(
            place_panel(at(24., 24.), 76., panel, wide),
            at(24. + 76. + GAP, 24.)
        );
        let small = Area {
            width: 500.,
            height: 400.,
        };
        assert_eq!(
            place_panel(at(24., 200.), 76., panel, small),
            at(500. - 440. - MARGIN, MARGIN)
        );
    }
}
