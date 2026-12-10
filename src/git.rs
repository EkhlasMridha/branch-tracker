//! Thin wrapper around the `git` command line. Using the real CLI keeps worktree,
//! config and credential behaviour identical to the user's own git.

use crate::model::{BranchRef, CommitInfo};
use anyhow::{anyhow, bail, Context, Result};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug)]
pub struct Git {
    pub cwd: PathBuf,
}

impl Git {
    pub fn new(cwd: impl Into<PathBuf>) -> Self {
        Self { cwd: cwd.into() }
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new("git");
        c.arg("-C").arg(&self.cwd).args(args).env("GIT_TERMINAL_PROMPT", "0");
        c
    }

    /// Run git and return trimmed stdout; fails on a non-zero exit.
    pub fn run(&self, args: &[&str]) -> Result<String> {
        let out = self
            .cmd(args)
            .stdin(Stdio::null())
            .output()
            .context("could not run `git`: is it installed and on PATH?")?;
        if !out.status.success() {
            bail!(
                "git {} failed: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
    }

    pub fn try_run(&self, args: &[&str]) -> Option<String> {
        self.run(args).ok()
    }

    /// True when git exits with status 0.
    pub fn ok(&self, args: &[&str]) -> bool {
        self.cmd(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    /// Run git with `input` on stdin and return raw stdout.
    pub fn run_stdin(&self, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
        let mut child = self
            .cmd(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("could not run `git`")?;
        let mut stdin = child.stdin.take().ok_or_else(|| anyhow!("no stdin"))?;
        let data = input.to_vec();
        // Write on a thread so a full stdout pipe can't deadlock us.
        let writer = std::thread::spawn(move || {
            let _ = stdin.write_all(&data);
        });
        let out = child.wait_with_output()?;
        let _ = writer.join();
        if !out.status.success() {
            bail!("git {} failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(out.stdout)
    }
}

#[derive(Clone, Debug)]
pub struct WorktreeInfo {
    pub path: String,
    pub branch: Option<String>,
}

/// A repository as seen from one worktree.
#[derive(Clone, Debug)]
pub struct Repo {
    pub git: Git,
    pub toplevel: PathBuf,
    pub git_dir: PathBuf,
    /// Shared by all worktrees: holds refs, branch reflogs and notes.
    pub common_dir: PathBuf,
    /// Full ref name -> commit sha, for every local and remote-tracking branch.
    pub refs: BTreeMap<String, String>,
    pub remotes: Vec<String>,
    pub worktrees: Vec<WorktreeInfo>,
}

impl Repo {
    pub fn discover(cwd: &Path) -> Result<Self> {
        let probe = Git::new(cwd);
        let out = probe
            .run(&[
                "rev-parse",
                "--path-format=absolute",
                "--show-toplevel",
                "--git-dir",
                "--git-common-dir",
            ])
            .map_err(|_| anyhow!("not inside a git work tree: {}", cwd.display()))?;
        let mut lines = out.lines();
        let mut next = || lines.next().map(PathBuf::from).ok_or_else(|| anyhow!("unexpected rev-parse output"));
        let toplevel = next()?;
        let git_dir = next()?;
        let common_dir = next()?;
        let mut repo = Self {
            git: Git::new(&toplevel),
            toplevel,
            git_dir,
            common_dir,
            refs: BTreeMap::new(),
            remotes: vec![],
            worktrees: vec![],
        };
        repo.reload()?;
        Ok(repo)
    }

    /// Re-read refs, remotes and worktrees.
    pub fn reload(&mut self) -> Result<()> {
        self.refs.clear();
        let out = self.git.run(&[
            "for-each-ref",
            "--format=%(refname)%09%(objectname)%09%(symref)",
            "refs/heads",
            "refs/remotes",
        ])?;
        for line in out.lines() {
            let mut parts = line.split('\t');
            let (Some(name), Some(sha)) = (parts.next(), parts.next()) else { continue };
            let symref = parts.next().unwrap_or("");
            if !symref.is_empty() || (name.starts_with("refs/remotes/") && name.ends_with("/HEAD")) {
                continue;
            }
            self.refs.insert(name.to_string(), sha.to_string());
        }
        self.remotes = self
            .git
            .try_run(&["remote"])
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .filter(|s| !s.is_empty())
            .collect();
        self.worktrees = self.load_worktrees();
        Ok(())
    }

    fn load_worktrees(&self) -> Vec<WorktreeInfo> {
        let Some(out) = self.git.try_run(&["worktree", "list", "--porcelain"]) else { return vec![] };
        let mut list = vec![];
        let mut cur: Option<WorktreeInfo> = None;
        for line in out.lines().chain(std::iter::once("")) {
            if let Some(p) = line.strip_prefix("worktree ") {
                cur = Some(WorktreeInfo { path: p.to_string(), branch: None });
            } else if let Some(b) = line.strip_prefix("branch refs/heads/") {
                if let Some(c) = cur.as_mut() {
                    c.branch = Some(b.to_string());
                }
            } else if line.is_empty() {
                if let Some(c) = cur.take() {
                    list.push(c);
                }
            }
        }
        list
    }

    /// Key that identifies this repository in the config: the common git dir.
    pub fn key(&self) -> String {
        self.common_dir.to_string_lossy().replace('\\', "/")
    }

    pub fn repo_name(&self) -> String {
        let c = &self.common_dir;
        let name = if c.file_name().is_some_and(|n| n == ".git") {
            c.parent().and_then(|p| p.file_name())
        } else {
            c.file_name()
        };
        name.map(|n| n.to_string_lossy().trim_end_matches(".git").to_string())
            .unwrap_or_else(|| "repo".into())
    }

    pub fn branch_from_full(&self, full: &str) -> Option<BranchRef> {
        if let Some(n) = full.strip_prefix("refs/heads/") {
            return Some(BranchRef::local(n));
        }
        let rest = full.strip_prefix("refs/remotes/")?;
        let remote = self
            .remotes
            .iter()
            .filter(|r| rest.starts_with(&format!("{r}/")))
            .max_by_key(|r| r.len())
            .cloned()
            .or_else(|| rest.split_once('/').map(|(r, _)| r.to_string()))?;
        let short = rest.get(remote.len() + 1..)?;
        Some(BranchRef::remote(&remote, short))
    }

    /// Find a branch by name: local first, then `origin/x` style, then `x` on any remote.
    pub fn find_branch(&self, name: &str) -> Option<BranchRef> {
        let name = name.trim();
        let name = name.strip_prefix("refs/heads/").unwrap_or(name);
        if let Some(rest) = name.strip_prefix("refs/remotes/") {
            let full = format!("refs/remotes/{rest}");
            return self.refs.contains_key(&full).then(|| self.branch_from_full(&full)).flatten();
        }
        if self.refs.contains_key(&format!("refs/heads/{name}")) {
            return Some(BranchRef::local(name));
        }
        let full = format!("refs/remotes/{name}");
        if self.refs.contains_key(&full) {
            return self.branch_from_full(&full);
        }
        for r in &self.remotes {
            let full = format!("refs/remotes/{r}/{name}");
            if self.refs.contains_key(&full) {
                return self.branch_from_full(&full);
            }
        }
        None
    }

    pub fn sha(&self, b: &BranchRef) -> Option<&str> {
        self.refs.get(&b.full).map(String::as_str)
    }

    /// All branches: locals first, then remote-tracking ones.
    pub fn branches(&self) -> Vec<BranchRef> {
        self.refs.keys().filter_map(|k| self.branch_from_full(k)).collect()
    }

    /// Branch checked out in this worktree, if any.
    pub fn current_branch(&self) -> Option<String> {
        self.git
            .try_run(&["symbolic-ref", "--short", "-q", "HEAD"])
            .filter(|s| !s.is_empty())
    }

    pub fn worktree_of(&self, local: &str) -> Option<String> {
        self.worktrees
            .iter()
            .find(|w| w.branch.as_deref() == Some(local))
            .map(|w| w.path.clone())
    }

    pub fn merge_base(&self, a: &str, b: &str) -> Option<String> {
        self.git.try_run(&["merge-base", a, b]).filter(|s| !s.is_empty())
    }

    /// Is `a` an ancestor of (or equal to) `b`?
    pub fn is_ancestor(&self, a: &str, b: &str) -> bool {
        self.git.ok(&["merge-base", "--is-ancestor", a, b])
    }

    /// (commits only in `a`, commits only in `b`).
    pub fn left_right(&self, a: &str, b: &str) -> (usize, usize) {
        let out = self
            .git
            .try_run(&["rev-list", "--left-right", "--count", &format!("{a}...{b}")])
            .unwrap_or_default();
        let mut it = out.split_whitespace().map(|n| n.parse().unwrap_or(0));
        (it.next().unwrap_or(0), it.next().unwrap_or(0))
    }

    /// For every branch: (ref, commits only in that ref, commits only in `tip`).
    /// Uses one `for-each-ref` call (git 2.41+); None on older git.
    pub fn ahead_behind_all(&self, tip: &str) -> Option<Vec<(String, usize, usize)>> {
        let fmt = format!("--format=%(refname)%09%(ahead-behind:{tip})");
        let out = self.git.run(&["for-each-ref", &fmt, "refs/heads", "refs/remotes"]).ok()?;
        let mut rows = vec![];
        for line in out.lines() {
            let (name, counts) = line.split_once('\t')?;
            if !self.refs.contains_key(name) {
                continue;
            }
            let mut it = counts.split_whitespace().map(|n| n.parse::<usize>().ok());
            let (Some(Some(a)), Some(Some(b))) = (it.next(), it.next()) else { return None };
            rows.push((name.to_string(), a, b));
        }
        Some(rows)
    }

    pub fn commit(&self, rev: &str) -> Option<CommitInfo> {
        self.commits_args(&["-1", rev]).into_iter().next()
    }

    pub fn commits(&self, range: &str, max: usize) -> Vec<CommitInfo> {
        self.commits_args(&[&format!("--max-count={max}"), range])
    }

    fn commits_args(&self, extra: &[&str]) -> Vec<CommitInfo> {
        let mut args = vec!["log", "--format=%H%x1f%h%x1f%s%x1f%an%x1f%ct"];
        args.extend_from_slice(extra);
        args.push("--");
        let Some(out) = self.git.try_run(&args) else { return vec![] };
        out.lines()
            .filter_map(|l| {
                let p: Vec<&str> = l.split('\x1f').collect();
                (p.len() >= 5).then(|| CommitInfo {
                    sha: p[0].into(),
                    short: p[1].into(),
                    subject: p[2].into(),
                    author: p[3].into(),
                    time: p[4].trim().parse().unwrap_or(0),
                })
            })
            .collect()
    }

    /// `git diff --stat`, sized to fit `width` columns so the bars don't wrap.
    pub fn diffstat(&self, base: &str, head: &str, width: usize) -> String {
        let stat = format!("--stat={}", width.max(20));
        self.git
            .try_run(&["diff", &stat, &format!("{base}...{head}")])
            .unwrap_or_default()
    }
}
