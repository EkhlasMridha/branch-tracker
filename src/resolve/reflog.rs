//! Layer 2: the branch reflog. `git branch b main`, `git worktree add -b b <path> main`
//! write "branch: Created from main"; `git checkout -b` / `git switch -c` write
//! "branch: Created from HEAD", which we resolve through the HEAD logs of every worktree.

use crate::git::Repo;
use crate::model::{BranchRef, Confidence, Resolution};
use crate::util::looks_like_sha;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Entry {
    pub new: String,
    pub ts: i64,
    pub msg: String,
}

fn parse_line(line: &str) -> Option<Entry> {
    // "<old> <new> Name <email> <ts> <tz>\t<message>"
    let (head, msg) = line.split_once('\t').unwrap_or((line, ""));
    let toks: Vec<&str> = head.split(' ').collect();
    if toks.len() < 4 {
        return None;
    }
    let ts = toks[toks.len() - 2].parse().ok()?;
    Some(Entry { new: toks[1].to_string(), ts, msg: msg.to_string() })
}

pub fn parse_file(path: &Path) -> Vec<Entry> {
    std::fs::read_to_string(path)
        .map(|t| t.lines().filter_map(parse_line).collect())
        .unwrap_or_default()
}

/// Oldest entry first.
pub fn branch_log(repo: &Repo, short: &str) -> Vec<Entry> {
    let path = repo.common_dir.join("logs").join("refs").join("heads").join(short);
    if path.exists() {
        return parse_file(&path);
    }
    // Fallback for ref backends without plain log files (reftable).
    let full = format!("refs/heads/{short}");
    let Some(out) = repo
        .git
        .try_run(&["reflog", "show", "--date=unix", "--format=%H%x1f%gd%x1f%gs", &full, "--"])
    else {
        return vec![];
    };
    let mut v: Vec<Entry> = out
        .lines()
        .filter_map(|l| {
            let mut p = l.split('\x1f');
            let sha = p.next()?;
            let selector = p.next()?;
            let msg = p.next().unwrap_or("");
            let ts = selector.rsplit_once("@{")?.1.trim_end_matches('}').parse().ok()?;
            Some(Entry { new: sha.to_string(), ts, msg: msg.to_string() })
        })
        .collect();
    v.reverse();
    v
}

pub struct HeadLog {
    pub entries: Vec<Entry>,
    /// Branch that worktree has checked out now.
    pub current: Option<String>,
}

fn head_log_in(dir: &Path) -> Option<HeadLog> {
    let entries = parse_file(&dir.join("logs").join("HEAD"));
    if entries.is_empty() {
        return None;
    }
    let current = std::fs::read_to_string(dir.join("HEAD"))
        .ok()
        .and_then(|s| s.trim().strip_prefix("ref: refs/heads/").map(str::to_string));
    Some(HeadLog { entries, current })
}

/// HEAD logs of the main worktree and every linked worktree.
pub fn head_logs(repo: &Repo) -> Vec<HeadLog> {
    let mut logs: Vec<HeadLog> = head_log_in(&repo.common_dir).into_iter().collect();
    if let Ok(rd) = std::fs::read_dir(repo.common_dir.join("worktrees")) {
        logs.extend(rd.flatten().filter_map(|e| head_log_in(&e.path())));
    }
    logs
}

fn parse_checkout(msg: &str) -> Option<(&str, &str)> {
    msg.strip_prefix("checkout: moving from ")?.split_once(" to ")
}

/// Which branch was HEAD on when `branch` was created from HEAD at time `ts` with tip `sha`?
fn resolve_head(repo: &Repo, branch: &str, ts: i64, sha: &str) -> Option<String> {
    let logs = head_logs(repo);
    // `checkout -b` / `switch -c`: HEAD moved from the parent to the new branch at once.
    for log in &logs {
        for e in &log.entries {
            if let Some((from, to)) = parse_checkout(&e.msg) {
                if to == branch && (e.ts - ts).abs() <= 5 && e.new == sha && !looks_like_sha(from) {
                    return Some(from.to_string());
                }
            }
        }
    }
    // `git branch b` without switching: find the worktree whose HEAD was at `sha` then.
    for log in &logs {
        let before: Vec<&Entry> = log.entries.iter().filter(|e| e.ts <= ts).collect();
        let Some(last) = before.last() else { continue };
        if last.new != sha {
            continue;
        }
        let checked_out = before
            .iter()
            .rev()
            .find_map(|e| parse_checkout(&e.msg).map(|(_, to)| to.to_string()))
            .or_else(|| {
                let never_switched = !log.entries.iter().any(|e| parse_checkout(&e.msg).is_some());
                if never_switched { log.current.clone() } else { None }
            });
        if let Some(b) = checked_out {
            if b != branch && !looks_like_sha(&b) {
                return Some(b);
            }
        }
    }
    None
}

pub fn resolve(repo: &Repo, target: &BranchRef) -> Option<Resolution> {
    let short = target.short();
    repo.sha(&BranchRef::local(short))?;
    let log = branch_log(repo, short);
    let first = log.first()?;
    let from = first.msg.strip_prefix("branch: Created from ")?.trim();
    let (name, detail) = if from == "HEAD" {
        let parent = resolve_head(repo, short, first.ts, &first.new)?;
        let detail = format!("reflog: created from HEAD while `{parent}` was checked out");
        (parent, detail)
    } else {
        let n = from
            .strip_prefix("refs/heads/")
            .or_else(|| from.strip_prefix("refs/remotes/"))
            .unwrap_or(from);
        (n.to_string(), format!("reflog: \"{}\"", first.msg))
    };
    let parent = repo.find_branch(&name)?;
    if parent.short() == short {
        return None;
    }
    Some(Resolution { parent, confidence: Confidence::Reflog, detail, alternatives: vec![] })
}
