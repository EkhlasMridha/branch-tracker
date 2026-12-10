//! Walks from the target branch up through its parents until a configured source branch.

use crate::config::{Config, ProviderConfig, SourceSet};
use crate::git::Repo;
use crate::model::{BranchRef, Edge, Lineage, Node, Resolution};
use crate::resolve::{notes, provider::Provider, reflog, topology};
use anyhow::Result;
use std::collections::HashSet;

pub struct Options {
    pub sources: SourceSet,
    pub provider: Option<ProviderConfig>,
    pub offline: bool,
    pub max_depth: usize,
}

impl Options {
    pub fn from_config(cfg: &Config, repo: &Repo, offline: bool) -> Self {
        Self {
            sources: SourceSet::new(cfg.effective_sources(&repo.key())),
            provider: cfg.provider.clone(),
            offline,
            max_depth: 16,
        }
    }
}

pub fn build(repo: &Repo, target: &BranchRef, opts: &Options) -> Result<Lineage> {
    let notes = notes::load(repo);
    let mut provider = match (&opts.provider, opts.offline) {
        (Some(p), false) => Provider::new(repo, p),
        _ => None,
    };
    let exact = |b: &BranchRef| -> Option<BranchRef> {
        notes::resolve(repo, &notes, b)
            .or_else(|| reflog::resolve(repo, b))
            .map(|r| r.parent)
    };

    let mut chain = vec![target.clone()];
    let mut links: Vec<Resolution> = vec![];
    let mut seen: HashSet<String> = HashSet::from([target.short().to_string()]);

    loop {
        let cur = chain.last().expect("chain is never empty").clone();
        if opts.sources.contains(&cur) || chain.len() > opts.max_depth {
            break;
        }
        let found = notes::resolve(repo, &notes, &cur)
            .or_else(|| reflog::resolve(repo, &cur))
            .or_else(|| provider.as_mut().and_then(|p| p.resolve(&cur)))
            .or_else(|| topology::resolve(repo, &cur, &opts.sources, &seen, &exact));
        let Some(res) = found else { break };
        if !seen.insert(res.parent.short().to_string()) {
            break; // would loop back into the chain
        }
        chain.push(res.parent.clone());
        links.push(res);
    }

    let root_is_source = chain.last().is_some_and(|b| opts.sources.contains(b));
    let current = repo.current_branch();
    let n = chain.len();
    let mut nodes = Vec::with_capacity(n);
    for i in (0..n).rev() {
        let b = &chain[i];
        let tip = repo.sha(b).and_then(|s| repo.commit(s)).unwrap_or_default();
        let edge = (i + 1 < n).then(|| {
            let parent = &chain[i + 1];
            let link = &links[i];
            let fork = repo.merge_base(&parent.full, &b.full).and_then(|s| repo.commit(&s));
            let (behind, ahead) = repo.left_right(&parent.full, &b.full);
            Edge {
                parent: parent.name.clone(),
                parent_full: parent.full.clone(),
                confidence: link.confidence,
                detail: link.detail.clone(),
                alternatives: link.alternatives.clone(),
                fork,
                ahead,
                behind,
            }
        });
        nodes.push(Node {
            branch: b.clone(),
            tip,
            is_source: opts.sources.contains(b),
            is_target: i == 0,
            is_head: !b.is_remote() && current.as_deref() == Some(b.name.as_str()),
            worktree: if b.is_remote() { None } else { repo.worktree_of(&b.name) },
            edge,
        });
    }

    Ok(Lineage {
        repo: repo.repo_name(),
        worktree: repo.toplevel.to_string_lossy().to_string(),
        target: target.name.clone(),
        root_is_source,
        nodes,
    })
}
