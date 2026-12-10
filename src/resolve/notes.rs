//! Layer 1: parents recorded by `track` itself as git notes under `refs/notes/track`.
//! Notes are ordinary refs, so `track sync` can share them through any remote.

use crate::git::Repo;
use crate::model::{BranchRef, Confidence, Resolution};
use crate::util::{ago, now};
use anyhow::Result;

pub const NOTES_REF: &str = "refs/notes/track";

#[derive(Clone, Debug)]
pub struct NoteEntry {
    pub branch: String,
    pub parent: String,
    pub at: i64,
    /// Commit the note is attached to (the branch tip when it was recorded).
    pub commit: String,
}

pub fn format_line(branch: &str, parent: &str, at: i64) -> String {
    format!("track: branch={branch} parent={parent} at={at}")
}

fn parse_line(line: &str, commit: &str) -> Option<NoteEntry> {
    let rest = line.trim().strip_prefix("track:")?;
    let (mut branch, mut parent, mut at) = (None, None, 0);
    for field in rest.split_whitespace() {
        match field.split_once('=') {
            Some(("branch", v)) => branch = Some(v.to_string()),
            Some(("parent", v)) => parent = Some(v.to_string()),
            Some(("at", v)) => at = v.parse().unwrap_or(0),
            _ => {}
        }
    }
    Some(NoteEntry { branch: branch?, parent: parent?, at, commit: commit.to_string() })
}

/// Read every track note in one `cat-file --batch` call.
pub fn load(repo: &Repo) -> Vec<NoteEntry> {
    let Some(list) = repo.git.try_run(&["notes", &format!("--ref={NOTES_REF}"), "list"]) else {
        return vec![];
    };
    let pairs: Vec<(&str, &str)> = list.lines().filter_map(|l| l.split_once(' ')).collect();
    if pairs.is_empty() {
        return vec![];
    }
    let input: String = pairs.iter().map(|(blob, _)| format!("{blob}\n")).collect();
    let Ok(out) = repo.git.run_stdin(&["cat-file", "--batch"], input.as_bytes()) else {
        return vec![];
    };
    let mut entries = vec![];
    let mut pos = 0;
    for (_, commit) in &pairs {
        let Some(nl) = out[pos..].iter().position(|&b| b == b'\n') else { break };
        let header = String::from_utf8_lossy(&out[pos..pos + nl]).to_string();
        pos += nl + 1;
        let parts: Vec<&str> = header.split(' ').collect();
        if parts.len() < 3 {
            continue; // "<sha> missing"
        }
        let size: usize = parts[2].parse().unwrap_or(0);
        let end = (pos + size).min(out.len());
        let body = String::from_utf8_lossy(&out[pos..end]).to_string();
        pos = (end + 1).min(out.len());
        entries.extend(body.lines().filter_map(|l| parse_line(l, commit)));
    }
    entries
}

pub fn resolve(repo: &Repo, notes: &[NoteEntry], target: &BranchRef) -> Option<Resolution> {
    let tip = repo.sha(target)?;
    let short = target.short();
    let mut found: Vec<&NoteEntry> = notes
        .iter()
        .filter(|n| n.branch == short)
        .filter(|n| n.commit == tip || repo.is_ancestor(&n.commit, tip))
        .collect();
    found.sort_by_key(|n| std::cmp::Reverse(n.at));
    found.into_iter().find_map(|n| {
        let parent = repo.find_branch(&n.parent)?;
        (parent.short() != short).then(|| Resolution {
            parent,
            confidence: Confidence::Note,
            detail: format!(
                "note: recorded by track {} on {}",
                ago(n.at),
                &n.commit[..n.commit.len().min(8)]
            ),
            alternatives: vec![],
        })
    })
}

/// Record `branch` was created from `parent`, on commit `commit`. Returns false if already recorded.
pub fn record(repo: &Repo, branch: &str, parent: &str, commit: &str) -> Result<bool> {
    if load(repo).iter().any(|n| n.branch == branch && n.commit == commit) {
        return Ok(false);
    }
    repo.git.run(&[
        "notes",
        &format!("--ref={NOTES_REF}"),
        "append",
        "-m",
        &format_line(branch, parent, now()),
        commit,
    ])?;
    Ok(true)
}
