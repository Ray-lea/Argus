//! Recognition of AI applications and user-defined process rules.
//!
//! Only executable identity and packaged app identity are inspected. Command
//! lines, conversation text and window titles are deliberately not read here.

use argus_core::ProcessRow;

/// Exact executable names of applications whose main process is a dedicated
/// AI client or AI programming environment. Generic browsers and editors are
/// intentionally absent: users can add them explicitly for a chosen workflow.
const BUILT_IN_EXECUTABLES: &[&str] = &[
    "aider.exe",
    "antigravity.exe",
    "chatbox.exe",
    "chatgpt.exe",
    "cherry studio.exe",
    "claude.exe",
    "codex.exe",
    "copilot.exe",
    "cursor.exe",
    "deepseek.exe",
    "doubao.exe",
    "gemini.exe",
    "gpt4all.exe",
    "jan.exe",
    "kimi.exe",
    "kiro.exe",
    "lm studio.exe",
    "lmstudio.exe",
    "msty.exe",
    "ollama app.exe",
    "qwen.exe",
    "trae.exe",
    "trae cn.exe",
    "trae-cn.exe",
    "windsurf.exe",
    "yuanbao.exe",
];

const BUILT_IN_PACKAGES: &[&str] = &["openai.chatgpt-desktop", "microsoft.copilot"];

const CODING_EXECUTABLES: &[&str] = &[
    "antigravity.exe",
    "copilot.exe",
    "cursor.exe",
    "kiro.exe",
    "trae.exe",
    "trae cn.exe",
    "trae-cn.exe",
    "windsurf.exe",
];

const AGENT_EXECUTABLES: &[&str] = &["aider.exe", "claude.exe", "codex.exe"];

pub(super) fn category(row: &ProcessRow, custom: bool) -> super::TaskCategory {
    use super::TaskCategory;
    if custom {
        return TaskCategory::Custom;
    }
    let name = row.name.trim().to_lowercase();
    if AGENT_EXECUTABLES.contains(&name.as_str()) {
        TaskCategory::Agent
    } else if CODING_EXECUTABLES.contains(&name.as_str()) {
        TaskCategory::Coding
    } else {
        TaskCategory::Conversation
    }
}

pub(super) fn built_in_ai(row: &ProcessRow) -> bool {
    let name = row.name.trim().to_lowercase();
    if BUILT_IN_EXECUTABLES.contains(&name.as_str()) {
        return true;
    }
    row.app_id
        .as_deref()
        .or(row.package.as_deref())
        .is_some_and(|identity| {
            let identity = identity.to_lowercase();
            BUILT_IN_PACKAGES
                .iter()
                .any(|prefix| identity.starts_with(prefix))
        })
}

pub(super) fn custom_match(row: &ProcessRow, rules: &[String]) -> bool {
    let name = row.name.trim().to_lowercase();
    let stem = name.strip_suffix(".exe").unwrap_or(&name);
    let path = row.path.as_deref().map(normalize_path);
    rules.iter().any(|rule| {
        let rule = rule.trim().to_lowercase();
        if rule.contains('\\') || rule.contains('/') {
            path.as_deref() == Some(normalize_path(&rule).as_str())
        } else {
            let rule_stem = rule.strip_suffix(".exe").unwrap_or(&rule);
            name == rule || stem == rule_stem
        }
    })
}

pub(super) fn normalize_program_rule(value: &str) -> Option<String> {
    let value = value
        .trim()
        .trim_matches('"')
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(512)
        .collect::<String>();
    if value.is_empty() {
        return None;
    }
    let normalized = if value.contains('\\') || value.contains('/') {
        normalize_path(&value)
    } else {
        value.to_lowercase()
    };
    (!normalized.is_empty()).then_some(normalized)
}

fn normalize_path(value: &str) -> String {
    value
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use argus_core::ProcessBirthMs;

    fn row(name: &str, path: Option<&str>) -> ProcessRow {
        ProcessRow {
            name: name.into(),
            path: path.map(Into::into),
            create_time: ProcessBirthMs::from_raw(1000),
            ..ProcessRow::default()
        }
    }

    #[test]
    fn recognizes_dedicated_ai_apps_but_not_generic_browsers() {
        assert!(built_in_ai(&row("Claude.exe", None)));
        assert!(built_in_ai(&row("Trae CN.exe", None)));
        assert!(!built_in_ai(&row("chrome.exe", None)));
        assert!(!built_in_ai(&row("Code.exe", None)));
        assert!(!built_in_ai(&row("ollama.exe", None)));
    }

    #[test]
    fn custom_rules_match_a_name_or_one_exact_path() {
        let row = row("Code.exe", Some(r"C:\Tools\Code.exe"));
        assert!(custom_match(&row, &["code.exe".into()]));
        assert!(custom_match(&row, &[r"c:\tools\code.exe".into()]));
        assert!(!custom_match(&row, &[r"D:\Tools\Code.exe".into()]));
        assert!(!custom_match(&row, &["other.exe".into()]));
    }

    #[test]
    fn program_rules_reject_empty_text_and_outer_quotes_are_removed() {
        assert_eq!(
            normalize_program_rule("  \"Code.exe\" "),
            Some("code.exe".into())
        );
        assert_eq!(normalize_program_rule(" \t "), None);
    }
}
