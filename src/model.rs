use serde::Serialize;

/// A local (`refs/heads/x`) or remote-tracking (`refs/remotes/origin/x`) branch.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct BranchRef {
    /// Display name: `feature-x` or `origin/feature-x`.
    pub name: String,
    /// Full ref name.
    pub full: String,
    /// Remote name for remote-tracking branches.
    pub remote: Option<String>,
}

impl BranchRef {
    pub fn local(name: &str) -> Self {
        Self { name: name.to_string(), full: format!("refs/heads/{name}"), remote: None }
    }

    pub fn remote(remote: &str, short: &str) -> Self {
        Self {
            name: format!("{remote}/{short}"),
            full: format!("refs/remotes/{remote}/{short}"),
            remote: Some(remote.to_string()),
        }
    }

    /// Branch name without the remote prefix.
    pub fn short(&self) -> &str {
        match &self.remote {
            Some(r) => self.name.get(r.len() + 1..).unwrap_or(&self.name),
            None => &self.name,
        }
    }

    pub fn is_remote(&self) -> bool {
        self.remote.is_some()
    }
}

/// How sure we are about a parent. Ordered from most to least certain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// Recorded by `track` in `refs/notes/track` (shared through the remote).
    Note,
    /// Read from the branch's reflog ("branch: Created from …").
    Reflog,
    /// Target branch of an open merge/pull request.
    MergeRequest,
    /// Best guess from commit history.
    Inferred,
    /// Commit history fits more than one parent equally well.
    Ambiguous,
}

impl Confidence {
    pub fn label(self) -> &'static str {
        match self {
            Confidence::Note | Confidence::Reflog => "recorded",
            Confidence::MergeRequest => "MR target",
            Confidence::Inferred => "inferred",
            Confidence::Ambiguous => "ambiguous",
        }
    }

    pub fn is_guess(self) -> bool {
        matches!(self, Confidence::Inferred | Confidence::Ambiguous)
    }
}

/// The answer one resolver layer gives for "what is this branch's parent?".
#[derive(Clone, Debug, Serialize)]
pub struct Resolution {
    pub parent: BranchRef,
    pub confidence: Confidence,
    pub detail: String,
    pub alternatives: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct CommitInfo {
    pub sha: String,
    pub short: String,
    pub subject: String,
    pub author: String,
    pub time: i64,
}

/// The link from a node up to its parent.
#[derive(Clone, Debug, Serialize)]
pub struct Edge {
    pub parent: String,
    pub parent_full: String,
    pub confidence: Confidence,
    pub detail: String,
    pub alternatives: Vec<String>,
    pub fork: Option<CommitInfo>,
    /// Commits on this branch that are not on the parent.
    pub ahead: usize,
    /// Commits on the parent that are not on this branch.
    pub behind: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct Node {
    pub branch: BranchRef,
    pub tip: CommitInfo,
    pub is_source: bool,
    pub is_target: bool,
    pub is_head: bool,
    pub worktree: Option<String>,
    /// Edge to the parent (None for the root).
    pub edge: Option<Edge>,
}

/// Root first, target last.
#[derive(Clone, Debug, Serialize)]
pub struct Lineage {
    pub repo: String,
    pub worktree: String,
    pub target: String,
    pub root_is_source: bool,
    pub nodes: Vec<Node>,
}

impl Lineage {
    /// The least certain link in the chain.
    pub fn weakest(&self) -> Option<Confidence> {
        self.nodes.iter().filter_map(|n| n.edge.as_ref().map(|e| e.confidence)).max()
    }
}
