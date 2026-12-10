//! `post-checkout` hook that records the parent of every newly created branch as a note.

use crate::git::Repo;
use crate::model::BranchRef;
use crate::resolve::{notes, reflog};
use crate::util::now;
use anyhow::Result;
use std::path::PathBuf;

const BEGIN: &str = "# >>> track: record branch parents >>>";
const END: &str = "# <<< track <<<";

fn block() -> String {
    format!(
        "{BEGIN}\nif command -v track >/dev/null 2>&1; then track hook record \"$1\" \"$2\" \"$3\" >/dev/null 2>&1 || true; fi\n{END}\n"
    )
}

/// Respects `core.hooksPath`; shared by all worktrees.
pub fn hook_path(repo: &Repo) -> Result<PathBuf> {
    let p = repo
        .git
        .run(&["rev-parse", "--path-format=absolute", "--git-path", "hooks/post-checkout"])?;
    Ok(PathBuf::from(p))
}

pub fn install(repo: &Repo) -> Result<String> {
    let path = hook_path(repo)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut note = String::new();
    if path.exists() {
        let existing = std::fs::read_to_string(&path)?;
        if existing.contains(BEGIN) {
            return Ok(format!("hook already installed: {}", path.display()));
        }
        if existing.contains("exit ") {
            note = "\n  note: the existing hook contains `exit`; make sure it doesn't exit before the track block".into();
        }
        let sep = if existing.ends_with('\n') { "\n" } else { "\n\n" };
        std::fs::write(&path, format!("{existing}{sep}{}", block()))?;
    } else {
        std::fs::write(&path, format!("#!/bin/sh\n{}", block()))?;
    }
    make_executable(&path)?;
    Ok(format!("installed post-checkout hook: {}{note}", path.display()))
}

pub fn uninstall(repo: &Repo) -> Result<String> {
    let path = hook_path(repo)?;
    let Ok(existing) = std::fs::read_to_string(&path) else {
        return Ok("no post-checkout hook installed".into());
    };
    let (Some(start), Some(end)) = (existing.find(BEGIN), existing.find(END)) else {
        return Ok("post-checkout hook has no track block".into());
    };
    let end = existing[end..].find('\n').map(|i| end + i + 1).unwrap_or(existing.len());
    let rest = format!("{}{}", &existing[..start], &existing[end..]);
    if rest.trim().is_empty() || rest.trim() == "#!/bin/sh" {
        std::fs::remove_file(&path)?;
    } else {
        std::fs::write(&path, rest.trim_end().to_string() + "\n")?;
    }
    Ok(format!("removed track from {}", path.display()))
}

#[cfg(unix)]
fn make_executable(path: &std::path::Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut perm = std::fs::metadata(path)?.permissions();
    perm.set_mode(perm.mode() | 0o755);
    std::fs::set_permissions(path, perm)?;
    Ok(())
}

#[cfg(not(unix))]
fn make_executable(_: &std::path::Path) -> Result<()> {
    Ok(())
}

/// Called by the hook. `flag` is "1" for branch checkouts.
pub fn record(repo: &Repo, _prev: &str, _new: &str, flag: &str) -> Result<()> {
    if flag != "1" {
        return Ok(());
    }
    let Some(branch) = repo.current_branch() else { return Ok(()) };
    let existing = notes::load(repo);
    if existing.iter().any(|n| n.branch == branch) {
        return Ok(());
    }
    // Only branches that were just created.
    let log = reflog::branch_log(repo, &branch);
    match log.first() {
        Some(first) if now() - first.ts <= 120 => {}
        _ => return Ok(()),
    }
    let target = BranchRef::local(&branch);
    let Some(tip) = repo.sha(&target).map(str::to_string) else { return Ok(()) };
    if let Some(res) = reflog::resolve(repo, &target) {
        notes::record(repo, &branch, res.parent.short(), &tip)?;
    }
    Ok(())
}
