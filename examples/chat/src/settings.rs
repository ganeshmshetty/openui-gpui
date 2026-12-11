//! Persisted provider settings for the chat app.
//!
//! Saved to `~/.config/openui-gpui/settings.json` (or
//! `$XDG_CONFIG_HOME/openui-gpui/settings.json`). The API key is never logged
//! and never rendered in diagnostics.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// An OpenAI-compatible provider.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Provider {
    /// OpenUI gateway (api.thesys.dev).
    #[default]
    #[serde(alias = "open-ui-gateway")]
    OpenUi,
    /// api.openai.com
    OpenAi,
    /// openrouter.ai
    OpenRouter,
    /// OpenCode Zen (pay-per-use).
    OpenCode,
    /// OpenCode Go (subscription).
    OpenCodeGo,
}

impl Provider {
    /// Every provider, in the order shown in Settings.
    pub const ALL: [Self; 5] = [
        Self::OpenUi,
        Self::OpenAi,
        Self::OpenRouter,
        Self::OpenCode,
        Self::OpenCodeGo,
    ];

    /// The short display name.
    pub fn label(self) -> &'static str {
        match self {
            Self::OpenUi => "OpenUI",
            Self::OpenAi => "OpenAI",
            Self::OpenRouter => "OpenRouter",
            Self::OpenCode => "OpenCode",
            Self::OpenCodeGo => "OpenCode Go",
        }
    }

    /// The default OpenAI-compatible base URL.
    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::OpenUi => "https://api.thesys.dev/v1",
            Self::OpenAi => "https://api.openai.com/v1",
            Self::OpenRouter => "https://openrouter.ai/api/v1",
            Self::OpenCode => "https://opencode.ai/inference/openai/v1",
            Self::OpenCodeGo => "https://opencode.ai/inference/go/openai/v1",
        }
    }

    /// The default OpenAI-compatible model id.
    ///
    /// Prefers a free model where the provider documents one usable from a
    /// generic OpenAI-compatible client, otherwise the latest fast model.
    pub fn default_model(self) -> &'static str {
        match self {
            // Thesys Gateway's own FastAPI example defaults to this free model.
            Self::OpenUi => "google/gemini-3.6-flash-free",
            // OpenAI's current fast/cheap tier.
            Self::OpenAi => "gpt-5.6-luna",
            // OpenRouter's newest free model (Dec 2026).
            Self::OpenRouter => "meta/muse-ember-1.1:free",
            // Free-tier Console models are restricted to the OpenCode client,
            // so a generic client uses the current fast paid model.
            Self::OpenCode => "deepseek-v4.1-flash",
            // Go includes Luna; this is the current fast tier.
            Self::OpenCodeGo => "gpt-6-luna",
        }
    }

    /// Environment variables checked (in order) when no API key is saved.
    pub fn env_vars(self) -> &'static [&'static str] {
        match self {
            Self::OpenUi => &["THESYS_API_KEY", "OPENUI_API_KEY"],
            Self::OpenAi => &["OPENAI_API_KEY", "OPENUI_API_KEY"],
            Self::OpenRouter => &["OPENROUTER_API_KEY", "OPENUI_API_KEY"],
            Self::OpenCode => &["OPENCODE_API_KEY", "OPENUI_API_KEY"],
            Self::OpenCodeGo => &["OPENCODE_GO_API_KEY", "OPENCODE_API_KEY", "OPENUI_API_KEY"],
        }
    }

    /// Placeholder shown in the API key input.
    pub fn key_placeholder(self) -> &'static str {
        match self {
            Self::OpenUi => "THESYS_API_KEY",
            Self::OpenAi => "sk-…",
            Self::OpenRouter => "sk-or-…",
            Self::OpenCode => "OPENCODE_API_KEY",
            Self::OpenCodeGo => "OPENCODE_GO_API_KEY",
        }
    }
}

/// User settings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Selected provider.
    pub provider: Provider,
    /// Base URL without the trailing `/chat/completions`.
    pub base_url: String,
    /// Model id.
    pub model: String,
    /// API key. Stored in plain text locally, never logged.
    pub api_key: String,
    /// Last selected theme (`true` = dark).
    pub dark: bool,
}

impl Settings {
    /// Reads settings from disk, falling back to defaults.
    pub fn load() -> Self {
        let Ok(text) = fs::read_to_string(Self::path()) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
    }

    /// Writes settings to disk.
    pub fn save(&self) -> Result<(), String> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| format!("create settings dir: {error}"))?;
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|error| format!("serialize settings: {error}"))?;
        fs::write(&path, text).map_err(|error| format!("write settings: {error}"))
    }

    /// The config file location.
    pub fn path() -> PathBuf {
        if let Ok(root) = std::env::var("XDG_CONFIG_HOME") {
            if !root.is_empty() {
                return PathBuf::from(root)
                    .join("openui-gpui")
                    .join("settings.json");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".config")
                .join("openui-gpui")
                .join("settings.json");
        }
        PathBuf::from("openui-gpui-settings.json")
    }

    /// The effective base URL (default when the field is blank).
    pub fn effective_base_url(&self) -> String {
        let text = self.base_url.trim();
        if text.is_empty() {
            self.provider.default_base_url().to_owned()
        } else {
            text.trim_end_matches('/').to_owned()
        }
    }

    /// The effective model id (default when the field is blank).
    pub fn effective_model(&self) -> String {
        let text = self.model.trim();
        if text.is_empty() {
            self.provider.default_model().to_owned()
        } else {
            text.to_owned()
        }
    }

    /// The key used for requests: the saved key first, then provider env vars.
    pub fn effective_api_key(&self) -> String {
        let saved = self.api_key.trim();
        if !saved.is_empty() {
            return saved.to_owned();
        }
        for name in self.provider.env_vars() {
            if let Ok(value) = std::env::var(name) {
                if !value.trim().is_empty() {
                    return value.trim().to_owned();
                }
            }
        }
        String::new()
    }

    /// Whether live requests can be made (an API key is configured).
    pub fn is_live(&self) -> bool {
        !self.effective_api_key().is_empty()
    }

    /// The full chat-completions endpoint.
    pub fn chat_completions_url(&self) -> String {
        let base = self.effective_base_url();
        if base.ends_with("/chat/completions") {
            base
        } else {
            format!("{base}/chat/completions")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let settings = Settings {
            provider: Provider::OpenCodeGo,
            base_url: "https://opencode.ai/inference/go/openai/v1".to_owned(),
            model: "gpt-6-luna".to_owned(),
            api_key: "sk-test".to_owned(),
            dark: true,
        };
        let json = serde_json::to_string(&settings).expect("serialize settings");
        let parsed: Settings = serde_json::from_str(&json).expect("parse settings");
        assert_eq!(parsed, settings);
    }

    #[test]
    fn legacy_openui_gateway_alias_deserializes() {
        let parsed: Settings =
            serde_json::from_str(r#"{"provider":"open-ui-gateway"}"#).expect("parse legacy alias");
        assert_eq!(parsed.provider, Provider::OpenUi);
        assert_eq!(parsed.effective_base_url(), "https://api.thesys.dev/v1");
        assert_eq!(parsed.effective_model(), "google/gemini-3.6-flash-free");
    }

    #[test]
    fn opencode_providers_have_documented_endpoints() {
        let zen = Settings {
            provider: Provider::OpenCode,
            ..Settings::default()
        };
        assert_eq!(
            zen.chat_completions_url(),
            "https://opencode.ai/inference/openai/v1/chat/completions"
        );
        assert_eq!(zen.effective_model(), "deepseek-v4.1-flash");

        let go = Settings {
            provider: Provider::OpenCodeGo,
            ..Settings::default()
        };
        assert_eq!(
            go.chat_completions_url(),
            "https://opencode.ai/inference/go/openai/v1/chat/completions"
        );
        assert_eq!(go.effective_model(), "gpt-6-luna");
    }

    #[test]
    fn chat_completions_url_is_normalized() {
        let settings = Settings {
            base_url: "https://example.test/v1/".to_owned(),
            ..Settings::default()
        };
        assert_eq!(
            settings.chat_completions_url(),
            "https://example.test/v1/chat/completions"
        );
        let already = Settings {
            base_url: "https://example.test/v1/chat/completions".to_owned(),
            ..Settings::default()
        };
        assert_eq!(
            already.chat_completions_url(),
            "https://example.test/v1/chat/completions"
        );
    }
}
