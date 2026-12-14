//! Runtime configuration: `<home>/runtime.toml`, with defaults that work out of the box.

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Deserialize, Clone, Debug)]
pub struct Config {
    #[serde(default = "default_listen")]
    pub listen: String,
    #[serde(default = "default_true", alias = "experimental_codex")]
    pub codex_enabled: bool,
    /// Development only: CLI adapters to treat as experimental although they are disabled,
    /// for conformance runs. Enabling them still needs the local admin opt-in.
    #[serde(default)]
    pub conformance_clis: Vec<String>,
    #[serde(default)]
    pub providers: Vec<ProviderConfig>,
    #[serde(default)]
    pub agents: Vec<AgentSeed>,
    #[serde(default)]
    pub limits: Limits,
    /// What goes into prompts besides the conversation.
    #[serde(default)]
    pub context: ContextConfig,
    /// The managed browser (Chromium over CDP).
    #[serde(default)]
    pub browser: crate::browser::BrowserConfig,
    #[serde(default)]
    pub desktop: crate::desktop::DesktopConfig,
    /// The nightly learner (skills from repeated steps, memory consolidation).
    #[serde(default)]
    pub learner: crate::learner::LearnerConfig,
    /// Remote agents reachable over A2A, by name.
    #[serde(default)]
    pub peers: Vec<PeerConfig>,
    /// Time zone for routines, such as "Australia/Perth"; the system's when unset.
    #[serde(default)]
    pub timezone: Option<String>,
    /// Agent Link: an MCP endpoint that Grok Bot, OpenAI Dots and Muse check in to. Off by default.
    #[serde(default)]
    pub agent_link: crate::agent_link::AgentLinkConfig,
    #[serde(skip)]
    pub home: PathBuf,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    /// OpenAI Chat Completions and compatible servers (OpenRouter, Ollama, LM Studio, llama.cpp, vLLM).
    Openai,
    Anthropic,
    /// OpenAI Responses API (api.openai.com, or the ChatGPT subscription with `auth = "chatgpt"`).
    Responses,
    /// Scripted responses from a JSON file, for tests and demos.
    Mock,
    Cli,
}

#[derive(Deserialize, Clone, Debug)]
pub struct ProviderConfig {
    pub id: String,
    pub kind: ProviderKind,
    #[serde(default)]
    pub base_url: Option<String>,
    /// Name of the environment variable holding the API key. The key itself never lives in config.
    #[serde(default)]
    pub api_key_env: Option<String>,
    /// `chatgpt` signs in with a ChatGPT subscription instead of an API key.
    #[serde(default)]
    pub auth: Option<String>,
    /// Default reasoning effort for this provider's models (`low`, `medium`, `high`).
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub models: Vec<ModelConfig>,
}

/// Prices are US dollars per million tokens.
#[derive(Deserialize, Clone, Debug, Default)]
pub struct ModelConfig {
    pub id: String,
    #[serde(default)]
    pub input: f64,
    #[serde(default)]
    pub output: f64,
    #[serde(default)]
    pub cache_read: Option<f64>,
    #[serde(default)]
    pub cache_write: Option<f64>,
    #[serde(default = "default_context")]
    pub context: u32,
    #[serde(default = "default_max_output")]
    pub max_output: u32,
    /// Whether the model accepts images (screenshots from the browser's visual fallback).
    #[serde(default)]
    pub vision: Option<bool>,
    /// Give the model its provider's own computer-use tool for the desktop: `true` (Claude's
    /// computer toolset, OpenAI's `computer` tool), or a tool version such as
    /// "computer_20251124" for models that only take the earlier Claude tool.
    #[serde(default)]
    pub computer: Option<toml::Value>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct AgentSeed {
    pub id: String,
    pub name: String,
    /// `provider/model`, for example `openrouter/anthropic/claude-sonnet-4.5`.
    pub model: String,
    #[serde(default)]
    pub workspace: Option<PathBuf>,
    #[serde(default)]
    pub persona: Option<String>,
    /// Cheaper `provider/model` refs to try first; the governor escalates on trouble.
    #[serde(default)]
    pub tiers: Vec<String>,
    /// "cheap", "balanced" (default) or "best".
    #[serde(default)]
    pub compute: Option<String>,
}

/// A remote A2A agent: `url` is its base (the card is at `url/.well-known/agent-card.json`).
#[derive(Deserialize, Clone, Debug)]
pub struct PeerConfig {
    pub name: String,
    pub url: String,
    /// Environment variable holding its bearer token, if it needs one.
    #[serde(default)]
    pub token_env: Option<String>,
    #[serde(default)]
    pub description: String,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Limits {
    #[serde(default = "default_steps")]
    pub max_steps_per_turn: u32,
    #[serde(default = "default_cell_seconds")]
    pub cell_timeout_seconds: u64,
    /// Upper bound on the prompt's working set, in tokens, whatever the model's window.
    #[serde(default = "default_working_set")]
    pub working_set_tokens: u32,
    /// Hard cap on model spend per UTC day across all agents, in US dollars.
    #[serde(default)]
    pub daily_usd: Option<f64>,
    /// Hard cap on model spend for a single turn, in US dollars.
    #[serde(default)]
    pub turn_usd: Option<f64>,
    /// Hard cap on prompt tokens sent during one turn; stops runaway loops on any model.
    #[serde(default = "default_turn_tokens")]
    pub turn_tokens: u64,
    /// When the working-set cap leaves out old turns, summarise them with one extra model call
    /// on the cheapest route (falls back to a list of the requests if it can't).
    #[serde(default = "default_true")]
    pub summarise_omitted: bool,
}

#[derive(Deserialize, Clone, Debug)]
pub struct ContextConfig {
    /// Instruction files read from the workspace root once the owner approves them; the first
    /// one present is used. An empty list turns this off.
    #[serde(default = "default_project_files")]
    pub project_files: Vec<String>,
}

impl Default for ContextConfig {
    fn default() -> Self {
        ContextConfig {
            project_files: default_project_files(),
        }
    }
}

fn default_project_files() -> Vec<String> {
    crate::project::DEFAULT_FILES
        .iter()
        .map(|s| s.to_string())
        .collect()
}
fn default_true() -> bool {
    true
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_steps_per_turn: default_steps(),
            cell_timeout_seconds: default_cell_seconds(),
            working_set_tokens: default_working_set(),
            daily_usd: None,
            turn_usd: None,
            turn_tokens: default_turn_tokens(),
            summarise_omitted: true,
        }
    }
}

fn default_listen() -> String {
    "127.0.0.1:9150".into()
}
fn default_context() -> u32 {
    128_000
}
fn default_max_output() -> u32 {
    8_192
}
fn default_steps() -> u32 {
    40
}
fn default_cell_seconds() -> u64 {
    120
}
fn default_turn_tokens() -> u64 {
    1_000_000
}
fn default_working_set() -> u32 {
    48_000
}

pub const TEMPLATE: &str = r#"# Bridge Native runtime configuration.
# API keys are read from the environment variable named in api_key_env; never put keys here.

listen = "127.0.0.1:9150"

# Agent Link lets Grok Bot, OpenAI Dots and Meta's Muse app check in over MCP (bridge link token NAME).
# Loopback only: publish the port with your own HTTPS tunnel (Tailscale Funnel, Cloudflare Tunnel).
# [agent_link]
# enabled = true
# listen = "127.0.0.1:9151"
# timezone = "Australia/Perth"   # for routines; defaults to this computer's time zone

# Hard limits, enforced before every model call.
# [limits]
# daily_usd = 5.0        # all agents, per UTC day
# turn_usd = 1.0         # one request from you, including every step it takes
# turn_tokens = 1000000  # prompt tokens per turn, even on subscription models
# working_set_tokens = 48000   # older turns past this are left out (and summarised)
# summarise_omitted = true     # one call on the cheapest route; a list of requests if it can't

# Instruction files read from the workspace root, used once you approve each version.
# [context]
# project_files = ["AGENTS.md", "CLAUDE.md", ".cursorrules"]

[[providers]]
id = "openrouter"
kind = "openai"
base_url = "https://openrouter.ai/api/v1"
api_key_env = "OPENROUTER_API_KEY"

# Your ChatGPT subscription (run `bridge login chatgpt` once):
# [[providers]]
# id = "chatgpt"
# kind = "responses"
# auth = "chatgpt"
# effort = "medium"

# Gemini through its OpenAI-compatible endpoint:
# [[providers]]
# id = "gemini"
# kind = "openai"
# base_url = "https://generativelanguage.googleapis.com/v1beta/openai"
# api_key_env = "GEMINI_API_KEY"

# [[providers]]
# id = "anthropic"
# kind = "anthropic"
# api_key_env = "ANTHROPIC_API_KEY"
# [[providers.models]]
# id = "claude-sonnet-4-5"
# input = 3.0
# output = 15.0
# cache_read = 0.3
# cache_write = 3.75

# [[providers]]
# id = "ollama"
# kind = "openai"
# base_url = "http://127.0.0.1:11434/v1"

[[agents]]
id = "default"
name = "Assistant"
model = "openrouter/openrouter/auto"
"#;

impl Config {
    pub fn home_dir(explicit: Option<&Path>) -> PathBuf {
        if let Some(p) = explicit {
            return p.to_path_buf();
        }
        if let Ok(p) = std::env::var("BRIDGE_NATIVE_HOME") {
            return PathBuf::from(p);
        }
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".bridge-native")
    }

    /// Loads `<home>/runtime.toml`, writing the commented template on first run.
    pub fn load(home: &Path) -> Result<Config> {
        std::fs::create_dir_all(home).with_context(|| format!("create {}", home.display()))?;
        #[cfg(unix)]
        {
            // Conversations, memory and tokens live here: owner only.
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(home, std::fs::Permissions::from_mode(0o700))?;
        }
        let path = home.join("runtime.toml");
        if !path.exists() {
            std::fs::write(&path, TEMPLATE)?;
        }
        let text = std::fs::read_to_string(&path)?;
        let mut config: Config =
            toml::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
        config.home = home.to_path_buf();
        crate::providers::merge(&mut config);
        Ok(config)
    }

    /// Splits `provider/model` and returns the provider plus model settings (defaults when unlisted).
    pub fn resolve(&self, model_ref: &str) -> Result<(ProviderConfig, ModelConfig)> {
        let Some((provider_id, model_id)) = model_ref.split_once('/') else {
            bail!("model `{model_ref}` must be written as provider/model");
        };
        let provider = self
            .providers
            .iter()
            .find(|p| p.id == provider_id)
            .with_context(|| format!("no provider `{provider_id}` in runtime.toml"))?
            .clone();
        let model = provider
            .models
            .iter()
            .find(|m| m.id == model_id)
            .cloned()
            .unwrap_or(ModelConfig {
                id: model_id.to_string(),
                context: default_context(),
                max_output: default_max_output(),
                ..Default::default()
            });
        Ok((provider, model))
    }
}

impl ModelConfig {
    /// Dollar cost of one call.
    pub fn cost(&self, usage: &crate::model::Usage) -> f64 {
        let read = self.cache_read.unwrap_or(self.input * 0.1);
        let write = self.cache_write.unwrap_or(self.input);
        (usage.input as f64 * self.input
            + usage.output as f64 * self.output
            + usage.cache_read as f64 * read
            + usage.cache_write as f64 * write)
            / 1_000_000.0
    }

    /// Cache read and write prices relative to normal input, used by context folding.
    pub fn cache_ratios(&self, kind: &ProviderKind) -> (f64, f64) {
        if self.input > 0.0 {
            let r = self.cache_read.unwrap_or(self.input * 0.1) / self.input;
            let w = self.cache_write.unwrap_or(self.input) / self.input;
            return (r, w);
        }
        match kind {
            ProviderKind::Anthropic => (0.1, 1.25),
            _ => (0.1, 1.0),
        }
    }
}
