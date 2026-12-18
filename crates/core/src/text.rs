//! One-line text for summaries, titles and chips.

/// The first line of an expanded skill can become the saved session title,
/// truncated halfway through a machine-local path. Display the invocation
/// name in the chrome; leave both the stored title and the prompt untouched.
pub fn session_caption(title: &str) -> &str {
    skill_name(title).unwrap_or(title)
}

/// Display only: a header can be truncated in saved history. Never infer
/// permission to run a skill or hide a chat message from this prefix.
fn skill_name(title: &str) -> Option<&str> {
    title
        .trim_start()
        .strip_prefix("<skill name=\"")
        .and_then(|s| s.lines().next()?.split_once("\" location=\""))
        .map(|(name, _)| name)
        .filter(|name| !name.trim().is_empty() && !name.contains(['"', '\r']))
}

pub struct SkillPreview {
    pub name: String,
    pub bbc: bool,
}

/// Project copies can use the same BBC commands as the bundled catalog.
/// Recognize their CLI references, not a coincidentally identical name.
pub fn skill_preview(message: &str) -> Option<SkillPreview> {
    let raw = skill_name(message)?;
    let envelope = message
        .split_once("\n</skill>")
        .map_or(message, |(body, _)| body);
    let bbc = envelope.contains("@bbcsoftwarefactory/cli")
        || envelope.contains("@bbcsoftwarefactory\\cli")
        || envelope.contains("bbc-skill-internals")
        || envelope.contains("bbc.view/v1");
    Some(SkillPreview {
        name: action_title(raw),
        bbc,
    })
}

/// Turn skill slugs and tool identifiers into the same short activity label.
pub fn action_title(raw: &str) -> String {
    let mut name = String::with_capacity(raw.len());
    for word in raw.split(['-', '_', ' ']) {
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            if !name.is_empty() {
                name.push(' ');
            }
            name.extend(first.to_uppercase());
            name.push_str(chars.as_str());
        }
    }
    if name.is_empty() {
        name.push_str(raw);
    }
    name
}

/// The first line of `text`, cut to `max_chars` with `…` when it is longer
/// or when more lines follow.
pub fn first_line(text: &str, max_chars: usize) -> String {
    let line = text.lines().next().unwrap_or_default();
    if line.chars().count() > max_chars {
        let cut: String = line.chars().take(max_chars).collect();
        format!("{cut}…")
    } else if text.lines().nth(1).is_some() {
        format!("{line} …")
    } else {
        line.to_string()
    }
}

/// Elapsed seconds as a clock: `0:07`, `1:42`, `1:02:03`.
pub fn elapsed_clock(seconds: u64) -> String {
    let (hours, minutes, secs) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes}:{secs:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_caption_does_not_expose_an_expanded_skill_path() {
        assert_eq!(
            session_caption(r#"<skill name="daily" location="C:\Users\…"#),
            "daily"
        );
        for title in [
            "#962 · Selector de modelo",
            "<skill name=\"example\">",
            "Run /daily",
        ] {
            assert_eq!(session_caption(title), title);
        }
    }

    #[test]
    fn skill_previews_keep_paths_bodies_and_arguments_out_of_activity() {
        let header =
            r#"<skill name="daily" location="E:\Projects\repo\.agents\skills\daily\SKILL.md">"#;
        let daily = skill_preview(&format!(
            "{header}\nRun @bbcsoftwarefactory/cli daily\n</skill>\n\n#42"
        ))
        .unwrap();
        assert_eq!(daily.name, "Daily");
        assert!(daily.bbc);
        let unrelated =
            skill_preview(&format!("{header}\nOther\n</skill>\n\nExplain bbc.view/v1")).unwrap();
        assert!(!unrelated.bbc);
        let truncated = skill_preview(r#"<skill name="review-loop" location="C:\Users\…"#).unwrap();
        assert_eq!(truncated.name, "Review Loop");
        for prompt in [
            "Explain <skill name=\"demo\" location=\"/x\">",
            "Run /daily",
            "<skill name=\"demo\">",
        ] {
            assert!(skill_preview(prompt).is_none());
        }
    }

    #[test]
    fn elapsed_clock_shows_minutes_then_hours() {
        assert_eq!(elapsed_clock(0), "0:00");
        assert_eq!(elapsed_clock(7), "0:07");
        assert_eq!(elapsed_clock(102), "1:42");
        assert_eq!(elapsed_clock(3599), "59:59");
        assert_eq!(elapsed_clock(3600), "1:00:00");
        assert_eq!(elapsed_clock(3601), "1:00:01");
        assert_eq!(elapsed_clock(3723), "1:02:03");
    }

    #[test]
    fn first_line_marks_truncation() {
        assert_eq!(first_line("abcdef", 3), "abc…");
        assert_eq!(first_line("ab\ncd", 10), "ab …");
        assert_eq!(first_line("ab", 10), "ab");
    }
}
