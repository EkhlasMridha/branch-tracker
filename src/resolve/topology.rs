//! Layer 4: infer the parent from commit history alone. Works for any branch,
//! including remote-only ones. The parent is the branch that already contains the most
//! of the target's history, i.e. leaves the fewest commits unique to the target.

use crate::config::SourceSet;
use crate::git::Repo;
use crate::model::{BranchRef, Confidence, Resolution};
use std::collections::{HashMap, HashSet};

#[derive(Clone)]
struct Candidate {
    branch: BranchRef,
    /// Commits on the target that the candidate does not have (lower is closer).
    unique: usize,
    priority: Option<usize>,
}

impl Candidate {
    fn sort_key(&self) -> (usize, usize, bool, String) {
        (self.unique, self.priority.unwrap_or(usize::MAX), self.branch.is_remote(), self.branch.name.clone())
    }
}

/// `exclude`: short names already in the chain. `exact_parent`: parent from the exact layers
/// (notes/reflog), used to drop branches that were created *from* the target.
pub fn resolve(
    repo: &Repo,
    target: &BranchRef,
    sources: &SourceSet,
    exclude: &HashSet<String>,
    exact_parent: &dyn Fn(&BranchRef) -> Option<BranchRef>,
) -> Option<Resolution> {
    let tip = repo.sha(target)?.to_string();
    let short = target.short().to_string();

    // (branch, ahead of target, commits on target it lacks)
    let rows: Vec<(BranchRef, usize, usize)> = match repo.ahead_behind_all(&tip) {
        Some(rows) => rows
            .into_iter()
            .filter_map(|(r, a, b)| repo.branch_from_full(&r).map(|br| (br, a, b)))
            .collect(),
        None => repo
            .branches()
            .into_iter()
            .map(|br| {
                let (a, b) = repo.left_right(&br.full, &tip);
                (br, a, b)
            })
            .collect(),
    };

    // One candidate per short name; a local branch beats its remote twin on a tie.
    let mut best: HashMap<String, Candidate> = HashMap::new();
    for (branch, _ahead, unique) in rows {
        let name = branch.short().to_string();
        if name == short || exclude.contains(&name) {
            continue;
        }
        let priority = sources.priority(&branch);
        // Contains all of the target: a descendant or the same commit. Only a configured
        // source can still be the parent then (target has no commits of its own yet).
        if unique == 0 && priority.is_none() {
            continue;
        }
        let cand = Candidate { branch, unique, priority };
        match best.get(&name) {
            Some(cur) if cur.sort_key() <= cand.sort_key() => {}
            _ => {
                best.insert(name, cand);
            }
        }
    }

    let mut cands: Vec<Candidate> = best.into_values().collect();
    cands.sort_by_key(Candidate::sort_key);

    // Drop the closest few that we know were created from the target.
    let mut checked = 0;
    cands.retain(|c| {
        if checked >= 8 {
            return true;
        }
        checked += 1;
        exact_parent(&c.branch).is_none_or(|p| p.short() != short)
    });

    let first = cands.first()?.clone();
    let ties: Vec<&Candidate> = cands.iter().filter(|c| c.unique == first.unique).collect();

    let (chosen, alternatives) = if ties.len() == 1 {
        (first, vec![])
    } else {
        // Prefer the fork point that is newest; equal fork points are a real tie.
        let mut scored: Vec<(i64, &Candidate)> = ties
            .iter()
            .map(|c| {
                let t = repo
                    .merge_base(&c.branch.full, &tip)
                    .and_then(|mb| repo.commit(&mb))
                    .map(|ci| ci.time)
                    .unwrap_or(0);
                (t, *c)
            })
            .collect();
        let newest = scored.iter().map(|s| s.0).max().unwrap_or(0);
        scored.retain(|s| s.0 == newest);
        let alts = scored[1..].iter().take(4).map(|s| s.1.branch.name.clone()).collect();
        (scored[0].1.clone(), alts)
    };

    let confidence = if alternatives.is_empty() { Confidence::Inferred } else { Confidence::Ambiguous };
    let detail = format!(
        "history: {} commit(s) on {} are not on {} (closest branch)",
        chosen.unique, target.name, chosen.branch.name
    );
    Some(Resolution { parent: chosen.branch, confidence, detail, alternatives })
}
