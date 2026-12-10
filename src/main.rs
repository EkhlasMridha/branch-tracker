use anyhow::{anyhow, bail, Result};
use clap::{Parser, Subcommand};
use std::io::IsTerminal;
use track::config::{Config, GlyphSet};
use track::git::Repo;
use track::resolve::notes;
use track::{hook, lineage, sync, ui};

#[derive(Parser)]
#[command(
    name = "track",
    version,
    about = "Show which branch a git branch was created from, as a graph from your source branches",
    args_conflicts_with_subcommands = true
)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,

    /// Branch to trace (default: the current branch). Remote branches work too: origin/feature-x
    branch: Option<String>,

    /// Same as the positional branch; use it for a branch named like a subcommand (e.g. `config`)
    #[arg(short = 'b', long = "branch", value_name = "BRANCH", conflicts_with = "branch")]
    branch_opt: Option<String>,

    /// Print a plain-text graph instead of the interactive view
    #[arg(long)]
    plain: bool,

    /// Print the lineage as JSON
    #[arg(long, conflicts_with = "plain")]
    json: bool,

    /// Use ASCII characters only
    #[arg(long)]
    ascii: bool,

    /// Skip the draw-in animation
    #[arg(long)]
    no_anim: bool,

    /// Don't ask GitLab/GitHub for merge request targets
    #[arg(long)]
    offline: bool,
}

#[derive(Subcommand)]
enum Cmd {
    /// Open the panel for choosing your source branches
    Config,
    /// Create a branch and record its parent (share it with `track sync`)
    New {
        /// Name of the new branch
        name: String,
        /// Branch to start from (default: the current branch)
        from: Option<String>,
        /// Create the branch without switching to it
        #[arg(long)]
        no_switch: bool,
    },
    /// Install or remove the post-checkout hook that records parents automatically
    Hook {
        #[command(subcommand)]
        action: HookCmd,
    },
    /// Fetch, merge and push recorded parents (refs/notes/track)
    Sync {
        /// Remote to sync with
        #[arg(long, default_value = "origin")]
        remote: String,
    },
}

#[derive(Subcommand)]
enum HookCmd {
    /// Add the hook to this repository (all worktrees share it)
    Install,
    /// Remove the hook
    Uninstall,
    /// Called by the hook itself
    #[command(hide = true)]
    Record { prev: String, new: String, flag: String },
}

fn main() {
    if let Err(e) = real_main() {
        eprintln!("track: {e:#}");
        std::process::exit(1);
    }
}

fn real_main() -> Result<()> {
    let cli = Cli::parse();
    let cwd = std::env::current_dir()?;

    // The hook must never fail a checkout.
    if let Some(Cmd::Hook { action: HookCmd::Record { prev, new, flag } }) = &cli.cmd {
        if let Ok(repo) = Repo::discover(&cwd) {
            let _ = hook::record(&repo, prev, new, flag);
        }
        return Ok(());
    }

    let mut cfg = Config::load()?;
    if cli.ascii || std::env::var("TERM").is_ok_and(|t| t == "dumb") {
        cfg.ui.glyphs = GlyphSet::Ascii;
    }
    let repo = Repo::discover(&cwd)?;

    match cli.cmd {
        Some(Cmd::Config) => {
            if !std::io::stdout().is_terminal() {
                bail!("`track config` needs an interactive terminal");
            }
            if ui::config_panel::run(&repo, &mut cfg)? {
                println!("saved {}", Config::path().display());
            }
        }
        Some(Cmd::New { name, from, no_switch }) => new_branch(&repo, &cwd, &name, from, no_switch)?,
        Some(Cmd::Hook { action }) => match action {
            HookCmd::Install => println!("{}", hook::install(&repo)?),
            HookCmd::Uninstall => println!("{}", hook::uninstall(&repo)?),
            HookCmd::Record { .. } => unreachable!("handled above"),
        },
        Some(Cmd::Sync { remote }) => println!("{}", sync::run(&repo, &remote)?),
        None => {
            let name = cli
                .branch
                .or(cli.branch_opt)
                .or_else(|| repo.current_branch())
                .ok_or_else(|| anyhow!("HEAD is detached: pass a branch name, e.g. `track feature-x`"))?;
            let target = repo
                .find_branch(&name)
                .ok_or_else(|| anyhow!("branch `{name}` not found in local or remote-tracking branches"))?;
            let stdout = std::io::stdout();
            if cli.json {
                let opts = lineage::Options::from_config(&cfg, &repo, cli.offline);
                let lin = lineage::build(&repo, &target, &opts)?;
                println!("{}", serde_json::to_string_pretty(&lin)?);
            } else if cli.plain || !stdout.is_terminal() {
                let opts = lineage::Options::from_config(&cfg, &repo, cli.offline);
                let lin = lineage::build(&repo, &target, &opts)?;
                let color = stdout.is_terminal() && std::env::var_os("NO_COLOR").is_none();
                print!("{}", ui::plain::render(&lin, &ui::theme::glyphs(cfg.ui.glyphs), color));
            } else {
                let flags = ui::graph::Flags { anim: !cli.no_anim && cfg.ui.animation, offline: cli.offline };
                ui::graph::run(repo, cfg, target, flags)?;
            }
        }
    }
    Ok(())
}

fn new_branch(repo: &Repo, cwd: &std::path::Path, name: &str, from: Option<String>, no_switch: bool) -> Result<()> {
    let from = match from {
        Some(f) => f,
        None => repo
            .current_branch()
            .ok_or_else(|| anyhow!("HEAD is detached: say where to start, e.g. `track new {name} main`"))?,
    };
    let parent = repo
        .find_branch(&from)
        .ok_or_else(|| anyhow!("branch `{from}` not found in local or remote-tracking branches"))?;
    if repo.refs.contains_key(&format!("refs/heads/{name}")) {
        bail!("branch `{name}` already exists");
    }
    if no_switch {
        repo.git.run(&["branch", "--no-track", name, &parent.name])?;
    } else {
        repo.git.run(&["switch", "--no-track", "-c", name, &parent.name])?;
    }
    let repo = Repo::discover(cwd)?;
    let tip = repo
        .sha(&track::model::BranchRef::local(name))
        .ok_or_else(|| anyhow!("could not read the new branch"))?
        .to_string();
    notes::record(&repo, name, parent.short(), &tip)?;
    println!(
        "created {name} from {}{} and recorded it (share with `track sync`)",
        parent.name,
        if no_switch { "" } else { ", switched to it" }
    );
    Ok(())
}
