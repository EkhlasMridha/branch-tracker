//! `track sync`: fetch, merge and push `refs/notes/track` so recorded parents are shared.

use crate::git::Repo;
use crate::resolve::notes::NOTES_REF;
use anyhow::{bail, Result};

const INCOMING: &str = "refs/notes/track-incoming";

pub fn run(repo: &Repo, remote: &str) -> Result<String> {
    if !repo.remotes.iter().any(|r| r == remote) {
        bail!("no remote named `{remote}` (try --remote <name>)");
    }
    let mut report = vec![];
    let fetched = match repo.git.run(&["fetch", "--quiet", remote, &format!("+{NOTES_REF}:{INCOMING}")]) {
        Ok(_) => true,
        Err(e) if e.to_string().contains("couldn't find remote ref") => false,
        Err(e) => return Err(e),
    };
    let have_local = repo.git.ok(&["rev-parse", "--verify", "--quiet", NOTES_REF]);
    if fetched {
        if have_local {
            repo.git.run(&["notes", &format!("--ref={NOTES_REF}"), "merge", "-q", "-s", "cat_sort_uniq", INCOMING])?;
            report.push(format!("merged notes from {remote}"));
        } else {
            repo.git.run(&["update-ref", NOTES_REF, INCOMING])?;
            report.push(format!("fetched notes from {remote}"));
        }
        let _ = repo.git.run(&["update-ref", "-d", INCOMING]);
    } else {
        report.push(format!("{remote} has no track notes yet"));
    }
    if repo.git.ok(&["rev-parse", "--verify", "--quiet", NOTES_REF]) {
        repo.git.run(&["push", "--quiet", remote, &format!("{NOTES_REF}:{NOTES_REF}")])?;
        report.push(format!("pushed notes to {remote}"));
    } else {
        report.push("nothing recorded locally to push".into());
    }
    Ok(report.join(", "))
}
