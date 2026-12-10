//! End-to-end tests against throwaway repositories built with the real git CLI.

use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;
use track::config::SourceSet;
use track::git::Repo;
use track::lineage::{build, Options};
use track::model::{Confidence, Lineage};
use track::resolve::notes;
use track::{hook, sync};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn configure(dir: &Path) {
    git(dir, &["config", "user.name", "t"]);
    git(dir, &["config", "user.email", "t@example.com"]);
    git(dir, &["config", "commit.gpgsign", "false"]);
    let hooks = dir.join(".git").join("hooks");
    git(dir, &["config", "core.hooksPath", &hooks.to_string_lossy()]);
}

fn commit(dir: &Path, msg: &str) {
    git(dir, &["commit", "--allow-empty", "-q", "-m", msg]);
}

/// A new repo on `main` with one commit.
fn new_repo(tmp: &TempDir, name: &str) -> PathBuf {
    let dir = tmp.path().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    configure(&dir);
    commit(&dir, "root");
    dir
}

fn opts(sources: &[&str]) -> Options {
    Options {
        sources: SourceSet::new(sources.iter().map(|s| s.to_string()).collect()),
        provider: None,
        offline: true,
        max_depth: 16,
    }
}

fn lineage_of(dir: &Path, branch: &str, sources: &[&str]) -> Lineage {
    let repo = Repo::discover(dir).unwrap();
    let target = repo.find_branch(branch).unwrap_or_else(|| panic!("branch {branch} exists"));
    build(&repo, &target, &opts(sources)).unwrap()
}

fn names(l: &Lineage) -> Vec<String> {
    l.nodes.iter().map(|n| n.branch.name.clone()).collect()
}

fn conf(l: &Lineage, i: usize) -> Confidence {
    l.nodes[i].edge.as_ref().expect("edge").confidence
}

#[test]
fn reflog_with_explicit_start_points() {
    let tmp = TempDir::new().unwrap();
    let r = new_repo(&tmp, "r");
    git(&r, &["branch", "develop", "main"]);
    git(&r, &["checkout", "-q", "develop"]);
    commit(&r, "d1");
    git(&r, &["branch", "feat", "develop"]);

    let l = lineage_of(&r, "feat", &["main"]);
    assert_eq!(names(&l), ["main", "develop", "feat"]);
    assert!(l.root_is_source);
    assert_eq!(conf(&l, 1), Confidence::Reflog);
    assert_eq!(conf(&l, 2), Confidence::Reflog);
    assert!(l.nodes[2].is_target);
    assert_eq!(l.nodes[1].edge.as_ref().unwrap().ahead, 1);
}

#[test]
fn checkout_b_resolves_through_head_log() {
    let tmp = TempDir::new().unwrap();
    let r = new_repo(&tmp, "r");
    git(&r, &["checkout", "-q", "-b", "develop"]);
    commit(&r, "d1");
    git(&r, &["checkout", "-q", "-b", "feat"]);
    commit(&r, "f1");

    let l = lineage_of(&r, "feat", &["main"]);
    assert_eq!(names(&l), ["main", "develop", "feat"]);
    assert_eq!(conf(&l, 2), Confidence::Reflog);
    assert!(l.nodes[2].edge.as_ref().unwrap().detail.contains("HEAD"));
    assert!(l.nodes[2].is_head);
}

#[test]
fn worktree_branches_resolve_from_any_worktree() {
    let tmp = TempDir::new().unwrap();
    let r = new_repo(&tmp, "r");
    git(&r, &["branch", "develop", "main"]);
    let wt = tmp.path().join("wt");
    git(&r, &["worktree", "add", "-q", "-b", "wtb", &wt.to_string_lossy(), "develop"]);
    commit(&wt, "w1");
    // checkout -b inside the linked worktree: needs that worktree's own HEAD log.
    git(&wt, &["checkout", "-q", "-b", "wtc"]);
    commit(&wt, "w2");

    for dir in [&r, &wt] {
        let l = lineage_of(dir, "wtc", &["main"]);
        assert_eq!(names(&l), ["main", "develop", "wtb", "wtc"], "from {}", dir.display());
        assert!(l.nodes.iter().skip(1).all(|n| n.edge.as_ref().unwrap().confidence == Confidence::Reflog));
    }
    let l = lineage_of(&wt, "wtc", &["main"]);
    assert!(l.nodes[3].worktree.is_some(), "worktree path shown for wtc");
    assert!(l.nodes[3].is_head);
}

#[test]
fn branch_without_reflog_is_inferred() {
    let tmp = TempDir::new().unwrap();
    let r = new_repo(&tmp, "r");
    git(&r, &["branch", "develop", "main"]);
    git(&r, &["checkout", "-q", "develop"]);
    commit(&r, "d1");
    commit(&r, "d2");
    git(&r, &["checkout", "-q", "--detach"]);
    commit(&r, "f1");
    git(&r, &["update-ref", "refs/heads/feat", "HEAD"]);
    git(&r, &["checkout", "-q", "main"]);

    let l = lineage_of(&r, "feat", &["main"]);
    assert_eq!(names(&l), ["main", "develop", "feat"]);
    assert_eq!(conf(&l, 2), Confidence::Inferred);
    assert_eq!(conf(&l, 1), Confidence::Reflog);
}

#[test]
fn equally_close_parents_are_ambiguous() {
    let tmp = TempDir::new().unwrap();
    let r = new_repo(&tmp, "r");
    git(&r, &["branch", "develop", "main"]);
    git(&r, &["checkout", "-q", "--detach"]);
    commit(&r, "f1");
    git(&r, &["update-ref", "refs/heads/feat", "HEAD"]);
    git(&r, &["checkout", "-q", "main"]);

    let l = lineage_of(&r, "feat", &["main", "develop"]);
    assert_eq!(names(&l), ["main", "feat"]);
    assert_eq!(conf(&l, 1), Confidence::Ambiguous);
    assert_eq!(l.nodes[1].edge.as_ref().unwrap().alternatives, ["develop"]);
}

#[test]
fn child_branch_is_not_mistaken_for_parent() {
    let tmp = TempDir::new().unwrap();
    let r = new_repo(&tmp, "r");
    // feat has no reflog; child was created from feat (reflog) and feat moved on.
    git(&r, &["checkout", "-q", "--detach"]);
    commit(&r, "f1");
    git(&r, &["update-ref", "refs/heads/feat", "HEAD"]);
    git(&r, &["branch", "child", "feat"]);
    git(&r, &["checkout", "-q", "feat"]);
    commit(&r, "f2");

    let l = lineage_of(&r, "feat", &["main"]);
    assert_eq!(names(&l), ["main", "feat"]);
}

/// bare "remote" + a clone that creates main -> develop -> feat and pushes.
fn remote_setup(tmp: &TempDir) -> (PathBuf, PathBuf) {
    let bare = tmp.path().join("remote.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "-q", "--bare", "-b", "main"]);
    let work = new_repo(tmp, "work");
    git(&work, &["remote", "add", "origin", &bare.to_string_lossy()]);
    git(&work, &["checkout", "-q", "-b", "develop"]);
    commit(&work, "d1");
    commit(&work, "d2");
    git(&work, &["checkout", "-q", "-b", "feat"]);
    commit(&work, "f1");
    git(&work, &["push", "-q", "origin", "main", "develop", "feat"]);
    (bare, work)
}

fn clone(tmp: &TempDir, bare: &Path, name: &str) -> PathBuf {
    let dir = tmp.path().join(name);
    git(tmp.path(), &["clone", "-q", &bare.to_string_lossy(), &dir.to_string_lossy()]);
    configure(&dir);
    dir
}

#[test]
fn remote_only_branch_uses_topology() {
    let tmp = TempDir::new().unwrap();
    let (bare, _work) = remote_setup(&tmp);
    let fresh = clone(&tmp, &bare, "fresh");

    let l = lineage_of(&fresh, "origin/feat", &["main"]);
    assert_eq!(names(&l), ["main", "origin/develop", "origin/feat"]);
    assert_eq!(conf(&l, 2), Confidence::Inferred);
    assert!(l.nodes[2].branch.is_remote());
}

#[test]
fn notes_travel_through_sync() {
    let tmp = TempDir::new().unwrap();
    let (bare, work) = remote_setup(&tmp);

    let repo = Repo::discover(&work).unwrap();
    let feat_tip = git(&work, &["rev-parse", "feat"]);
    assert!(notes::record(&repo, "feat", "develop", &feat_tip).unwrap());
    assert!(!notes::record(&repo, "feat", "develop", &feat_tip).unwrap(), "second record is a no-op");
    sync::run(&repo, "origin").unwrap();

    let fresh = clone(&tmp, &bare, "fresh");
    let fresh_repo = Repo::discover(&fresh).unwrap();
    sync::run(&fresh_repo, "origin").unwrap();

    let l = lineage_of(&fresh, "origin/feat", &["main"]);
    assert_eq!(names(&l)[1..], ["origin/develop", "origin/feat"]);
    assert_eq!(conf(&l, 2), Confidence::Note);
}

#[test]
fn hook_install_record_uninstall() {
    let tmp = TempDir::new().unwrap();
    let r = new_repo(&tmp, "r");
    let repo = Repo::discover(&r).unwrap();
    let msg = hook::install(&repo).unwrap();
    assert!(msg.contains("installed"), "{msg}");
    assert!(hook::install(&repo).unwrap().contains("already"));
    let path = hook::hook_path(&repo).unwrap();
    assert!(std::fs::read_to_string(&path).unwrap().contains("track hook record"));

    // What the hook does after `git checkout -b develop`.
    git(&r, &["checkout", "-q", "-b", "develop"]);
    let repo = Repo::discover(&r).unwrap();
    hook::record(&repo, "x", "y", "1").unwrap();
    let recorded = notes::load(&repo);
    assert_eq!(recorded.len(), 1);
    assert_eq!((recorded[0].branch.as_str(), recorded[0].parent.as_str()), ("develop", "main"));

    hook::uninstall(&repo).unwrap();
    assert!(!path.exists());
}

#[test]
fn interactive_view_renders() {
    let tmp = TempDir::new().unwrap();
    let r = new_repo(&tmp, "r");
    git(&r, &["checkout", "-q", "-b", "develop"]);
    commit(&r, "develop work");
    git(&r, &["checkout", "-q", "-b", "feat"]);
    commit(&r, "feature work");

    let repo = Repo::discover(&r).unwrap();
    let target = repo.find_branch("feat").unwrap();
    let cfg = track::config::Config { default_sources: vec!["main".into()], ..Default::default() };
    let wide = track::ui::graph::render_to_string(repo.clone(), cfg.clone(), target.clone(), 120, 22, "").unwrap();
    println!("{wide}");
    assert!(wide.contains("lineage") && wide.contains("details"));
    assert!(wide.contains("◆ feat") && wide.contains("◉ main"));
    assert!(wide.contains("parent") && wide.contains("develop"));

    let commits = track::ui::graph::render_to_string(repo.clone(), cfg.clone(), target.clone(), 120, 22, "\n").unwrap();
    println!("{commits}");
    assert!(commits.contains("feature work"));

    let narrow = track::ui::graph::render_to_string(repo, cfg, target, 70, 30, "k").unwrap();
    println!("{narrow}");
    assert!(narrow.contains("develop work"));
}

#[test]
fn config_panel_renders_and_toggles() {
    let tmp = TempDir::new().unwrap();
    let r = new_repo(&tmp, "r");
    git(&r, &["checkout", "-q", "-b", "develop"]);
    commit(&r, "d1");
    let repo = Repo::discover(&r).unwrap();
    let cfg = track::config::Config { default_sources: vec!["main".into()], ..Default::default() };
    // branches are listed develop, main: toggle develop on.
    let screen = track::ui::config_panel::render_to_string(&repo, cfg, 110, 20, " ").unwrap();
    println!("{screen}");
    assert!(screen.contains("[✔] develop"));
    assert!(screen.contains("1. main") && screen.contains("2. develop"));
    assert!(screen.contains("unsaved"));
}

#[test]
fn diffstat_fits_the_panel() {
    let tmp = TempDir::new().unwrap();
    let r = new_repo(&tmp, "r");
    git(&r, &["checkout", "-q", "-b", "feat"]);
    let body: String = (0..200).map(|i| format!("line {i}\n")).collect();
    std::fs::write(r.join("data.txt"), body).unwrap();
    git(&r, &["add", "data.txt"]);
    commit(&r, "add data");

    let repo = Repo::discover(&r).unwrap();
    let target = repo.find_branch("feat").unwrap();
    let cfg = track::config::Config { default_sources: vec!["main".into()], ..Default::default() };
    let screen = track::ui::graph::render_to_string(repo, cfg, target, 120, 22, "d").unwrap();
    println!("{screen}");
    // The bar stays on the file's line instead of wrapping onto the next one.
    let row = screen.lines().find(|l| l.contains("data.txt")).expect("diffstat row");
    assert!(row.contains("| 200 +"), "bar wrapped: {row:?}");
}
