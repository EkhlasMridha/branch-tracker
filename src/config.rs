use crate::model::BranchRef;
use crate::util::glob_match;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Source branches used by every repository without its own list.
    #[serde(default = "default_sources")]
    pub default_sources: Vec<String>,
    #[serde(default)]
    pub ui: UiConfig,
    /// Optional GitLab/GitHub lookup of merge request targets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<ProviderConfig>,
    /// Per-repository source lists, keyed by the repository's common git dir.
    #[serde(default)]
    pub repos: BTreeMap<String, RepoConfig>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RepoConfig {
    #[serde(default)]
    pub sources: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    /// "gitlab" or "github".
    pub kind: String,
    /// API base URL. Defaults to https://<host of the remote> (GitLab) or https://api.github.com.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// Environment variable that holds the token (default GITLAB_TOKEN / GITHUB_TOKEN).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_env: Option<String>,
    /// Remote whose URL identifies the project (default "origin").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiConfig {
    #[serde(default = "yes")]
    pub animation: bool,
    #[serde(default)]
    pub glyphs: GlyphSet,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GlyphSet {
    #[default]
    Unicode,
    Ascii,
    Nerd,
}

fn default_sources() -> Vec<String> {
    vec!["main".into(), "master".into(), "develop".into()]
}

fn yes() -> bool {
    true
}

impl Default for UiConfig {
    fn default() -> Self {
        Self { animation: true, glyphs: GlyphSet::Unicode }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            default_sources: default_sources(),
            ui: UiConfig::default(),
            provider: None,
            repos: BTreeMap::new(),
        }
    }
}

impl Config {
    /// `$TRACK_CONFIG`, else `%APPDATA%\track\config.toml` / `~/.config/track/config.toml`.
    pub fn path() -> PathBuf {
        if let Some(p) = std::env::var_os("TRACK_CONFIG") {
            return PathBuf::from(p);
        }
        directories::BaseDirs::new()
            .map(|b| b.config_dir().join("track").join("config.toml"))
            .unwrap_or_else(|| PathBuf::from("track-config.toml"))
    }

    pub fn load() -> Result<Self> {
        let path = Self::path();
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("could not read {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("invalid config file {}", path.display()))
    }

    pub fn save(&self) -> Result<PathBuf> {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(self)?;
        std::fs::write(&path, text).with_context(|| format!("could not write {}", path.display()))?;
        Ok(path)
    }

    /// The repository's own list if it has one, else the global defaults.
    pub fn effective_sources(&self, repo_key: &str) -> Vec<String> {
        match self.repos.get(repo_key) {
            Some(r) if !r.sources.is_empty() => r.sources.clone(),
            _ => self.default_sources.clone(),
        }
    }
}

/// Ordered list of source branch names or glob patterns (`release/*`).
#[derive(Debug, Clone, Default)]
pub struct SourceSet {
    pub patterns: Vec<String>,
}

impl SourceSet {
    pub fn new(patterns: Vec<String>) -> Self {
        Self { patterns }
    }

    /// Index of the first pattern matching the branch (lower = higher priority).
    pub fn priority_of_name(&self, name: &str, short: &str) -> Option<usize> {
        self.patterns
            .iter()
            .position(|p| glob_match(p, short) || glob_match(p, name))
    }

    pub fn priority(&self, b: &BranchRef) -> Option<usize> {
        self.priority_of_name(&b.name, b.short())
    }

    pub fn contains(&self, b: &BranchRef) -> bool {
        self.priority(b).is_some()
    }
}
