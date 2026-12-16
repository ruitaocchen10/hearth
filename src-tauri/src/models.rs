//! The models each agent can run, for the model picker.

use serde::Serialize;
use serde_json::Value;
use std::process::Command;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    /// What the CLI takes: a Claude alias or full name, a Codex slug.
    pub id: String,
    pub label: String,
    pub description: String,
    pub efforts: Vec<String>,
    pub default_effort: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Catalog {
    pub claude: Vec<Model>,
    pub codex: Vec<Model>,
    pub gemini: Vec<Model>,
}

fn strings(xs: &[&str]) -> Vec<String> {
    xs.iter().map(|s| s.to_string()).collect()
}

/// Claude Code has no command that lists models; these aliases always mean the
/// latest of each family, so they don't go stale.
fn claude_models() -> Vec<Model> {
    let efforts = strings(&["low", "medium", "high", "xhigh", "max"]);
    [
        ("fable", "Fable", "Anthropic's most capable model"),
        ("opus", "Opus", "Deep reasoning for complex work"),
        ("sonnet", "Sonnet", "Fast and capable for everyday work"),
    ]
    .iter()
    .map(|(id, label, description)| Model {
        id: id.to_string(),
        label: label.to_string(),
        description: description.to_string(),
        efforts: efforts.clone(),
        default_effort: None,
    })
    .collect()
}

/// Gemini CLI's own aliases, which follow its newest models. It has no effort
/// setting on the command line, so none are offered.
fn gemini_models() -> Vec<Model> {
    [
        (
            "auto",
            "Auto",
            "Gemini CLI picks Pro or Flash for each request",
        ),
        ("pro", "Pro", "Google's most capable Gemini model"),
        ("flash", "Flash", "Fast and capable for everyday work"),
        ("flash-lite", "Flash-Lite", "Fastest, for simple tasks"),
    ]
    .iter()
    .map(|(id, label, description)| Model {
        id: id.to_string(),
        label: label.to_string(),
        description: description.to_string(),
        efforts: vec![],
        default_effort: None,
    })
    .collect()
}

/// Parses `codex debug models`, keeping the models Codex itself lists in its picker.
pub fn parse_codex_catalog(json: &str) -> Vec<Model> {
    let Ok(v) = serde_json::from_str::<Value>(json) else {
        return vec![];
    };
    v["models"]
        .as_array()
        .map(|models| {
            models
                .iter()
                .filter(|m| m["visibility"].as_str() == Some("list"))
                .filter_map(|m| {
                    Some(Model {
                        id: m["slug"].as_str()?.to_string(),
                        label: m["display_name"]
                            .as_str()
                            .or(m["slug"].as_str())?
                            .to_string(),
                        description: m["description"].as_str().unwrap_or("").to_string(),
                        efforts: m["supported_reasoning_levels"]
                            .as_array()
                            .map(|l| {
                                l.iter()
                                    .filter_map(|e| e["effort"].as_str().map(str::to_string))
                                    .collect()
                            })
                            .unwrap_or_default(),
                        default_effort: m["default_reasoning_level"].as_str().map(str::to_string),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn codex_models() -> Vec<Model> {
    let from_cli = crate::agents::find_command("codex").and_then(|bin| {
        Command::new(bin)
            .args(["debug", "models"])
            .env("PATH", crate::agents::path_env())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| parse_codex_catalog(&String::from_utf8_lossy(&o.stdout)))
    });
    // `codex debug models` is a debugging command that may change; the picker
    // also takes a typed model name, so an empty list is fine.
    from_cli.unwrap_or_default()
}

pub fn catalog() -> Catalog {
    Catalog {
        claude: claude_models(),
        codex: codex_models(),
        gemini: gemini_models(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_listed_codex_models() {
        let json = r#"{"models":[
            {"slug":"gpt-6.3-astra","display_name":"GPT-6.3-Astra","description":"Best","default_reasoning_level":"low",
             "supported_reasoning_levels":[{"effort":"low"},{"effort":"high"}],"visibility":"list"},
            {"slug":"internal-thing","display_name":"Hidden","visibility":"hide"}]}"#;
        let models = parse_codex_catalog(json);
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "gpt-6.3-astra");
        assert_eq!(models[0].efforts, vec!["low", "high"]);
        assert_eq!(models[0].default_effort.as_deref(), Some("low"));
        assert!(parse_codex_catalog("not json").is_empty());
    }
}
