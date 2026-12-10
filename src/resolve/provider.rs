//! Layer 3 (optional): the target branch of an open GitLab merge request or GitHub pull
//! request. Off unless `[provider]` is configured and its token variable is set.

use crate::config::ProviderConfig;
use crate::git::Repo;
use crate::model::{BranchRef, Confidence, Resolution};
use crate::util::{now, percent_encode};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

const CACHE_TTL: i64 = 15 * 60;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    GitLab,
    GitHub,
}

#[derive(Default, Serialize, Deserialize)]
struct Cache {
    entries: BTreeMap<String, CacheEntry>,
}

#[derive(Clone, Serialize, Deserialize)]
struct CacheEntry {
    target: Option<String>,
    at: i64,
}

pub struct Provider<'a> {
    repo: &'a Repo,
    kind: Kind,
    api: String,
    token: String,
    project: String,
    cache: Cache,
    cache_path: PathBuf,
    dirty: bool,
}

/// `git@host:group/proj.git`, `https://host/group/proj.git`, `ssh://git@host:22/group/proj`
/// -> (host, "group/proj"). For http(s) the host keeps its port.
pub fn parse_remote_url(url: &str) -> Option<(String, String)> {
    let u = url.trim().trim_end_matches('/');
    let u = u.strip_suffix(".git").unwrap_or(u);
    for (scheme, keep_port) in [("https://", true), ("http://", true), ("ssh://", false), ("git://", false)] {
        if let Some(rest) = u.strip_prefix(scheme) {
            let (hostpart, path) = rest.split_once('/')?;
            let host = hostpart.rsplit('@').next()?;
            let host = if keep_port { host } else { host.split(':').next()? };
            return Some((host.to_string(), path.to_string()));
        }
    }
    let (left, path) = u.split_once(':')?;
    let host = left.rsplit('@').next()?;
    Some((host.to_string(), path.trim_start_matches('/').to_string()))
}

impl<'a> Provider<'a> {
    pub fn new(repo: &'a Repo, cfg: &ProviderConfig) -> Option<Self> {
        let kind = match cfg.kind.to_ascii_lowercase().as_str() {
            "gitlab" => Kind::GitLab,
            "github" => Kind::GitHub,
            _ => return None,
        };
        let token_env = cfg.token_env.clone().unwrap_or_else(|| {
            match kind {
                Kind::GitLab => "GITLAB_TOKEN",
                Kind::GitHub => "GITHUB_TOKEN",
            }
            .to_string()
        });
        let token = std::env::var(&token_env).ok().filter(|t| !t.trim().is_empty())?;
        let remote = cfg.remote.clone().unwrap_or_else(|| "origin".into());
        let url = repo.git.try_run(&["remote", "get-url", &remote])?;
        let (host, project) = parse_remote_url(&url)?;
        let api = match (&cfg.host, kind) {
            (Some(h), _) => h.trim_end_matches('/').to_string(),
            (None, Kind::GitLab) => format!("https://{host}"),
            (None, Kind::GitHub) if host == "github.com" => "https://api.github.com".into(),
            (None, Kind::GitHub) => format!("https://{host}/api/v3"),
        };
        let cache_path = repo.common_dir.join("track-mr-cache.json");
        let cache = std::fs::read_to_string(&cache_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Some(Self { repo, kind, api, token, project, cache, cache_path, dirty: false })
    }

    pub fn resolve(&mut self, target: &BranchRef) -> Option<Resolution> {
        let short = target.short().to_string();
        let cached = self.cache.entries.get(&short).filter(|e| now() - e.at < CACHE_TTL).cloned();
        let target_branch = match cached {
            Some(e) => e.target,
            None => {
                let fetched = self.fetch(&short).ok()?;
                self.cache.entries.insert(short.clone(), CacheEntry { target: fetched.clone(), at: now() });
                self.dirty = true;
                fetched
            }
        }?;
        let parent = self.repo.find_branch(&target_branch)?;
        if parent.short() == short {
            return None;
        }
        let what = if self.kind == Kind::GitLab { "GitLab merge request" } else { "GitHub pull request" };
        Some(Resolution {
            parent,
            confidence: Confidence::MergeRequest,
            detail: format!("{what}: open, targets `{target_branch}`"),
            alternatives: vec![],
        })
    }

    fn fetch(&self, branch: &str) -> Result<Option<String>> {
        let timeout = Duration::from_secs(4);
        let v: serde_json::Value = match self.kind {
            Kind::GitLab => {
                let url = format!(
                    "{}/api/v4/projects/{}/merge_requests?state=opened&source_branch={}&per_page=1",
                    self.api,
                    percent_encode(&self.project),
                    percent_encode(branch)
                );
                ureq::get(&url).set("PRIVATE-TOKEN", &self.token).timeout(timeout).call()?.into_json()?
            }
            Kind::GitHub => {
                let owner = self.project.split('/').next().unwrap_or_default();
                let url = format!(
                    "{}/repos/{}/pulls?state=open&per_page=1&head={}",
                    self.api,
                    self.project,
                    percent_encode(&format!("{owner}:{branch}"))
                );
                ureq::get(&url)
                    .set("Authorization", &format!("Bearer {}", self.token))
                    .set("Accept", "application/vnd.github+json")
                    .set("User-Agent", "track-cli")
                    .timeout(timeout)
                    .call()?
                    .into_json()?
            }
        };
        let first = v.get(0);
        let target = match self.kind {
            Kind::GitLab => first.and_then(|m| m["target_branch"].as_str()),
            Kind::GitHub => first.and_then(|m| m["base"]["ref"].as_str()),
        };
        Ok(target.map(str::to_string))
    }
}

impl Drop for Provider<'_> {
    fn drop(&mut self) {
        if self.dirty {
            if let Ok(s) = serde_json::to_string(&self.cache) {
                let _ = std::fs::write(&self.cache_path, s);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_remote_url;

    #[test]
    fn remote_urls() {
        let p = |u| parse_remote_url(u).unwrap();
        assert_eq!(p("git@gitlab.com:group/sub/proj.git"), ("gitlab.com".into(), "group/sub/proj".into()));
        assert_eq!(p("https://github.com/o/r.git"), ("github.com".into(), "o/r".into()));
        assert_eq!(p("ssh://git@host.io:2222/g/p"), ("host.io".into(), "g/p".into()));
        assert_eq!(p("https://user@git.local:8443/g/p/"), ("git.local:8443".into(), "g/p".into()));
    }
}
