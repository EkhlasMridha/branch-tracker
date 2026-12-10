# track

**See which branch a git branch was created from, drawn as a graph from your source branches.**

![track showing feature/invoice-export, created from feature/payments, created from develop](docs/screenshots/graph.svg)

- `track`: show the lineage of the branch you're on, in any worktree.
- `track <branch>`: show the lineage of any local or remote branch (`origin/feature-x` works too).
- `track config`: pick your main source branches (`main`, `develop`, `enterprise`, …).

---

## What it looks like

**The lineage of the branch you're on** (the image at the top). There `feature/invoice-export` is checked out in its own worktree. `track` reads the reflog to find that `feature/payments` was created from `develop` (`✔ recorded`, solid line). The invoice branch has no reflog left, so its parent comes from the commit history (`~ inferred`, dashed line). The right-hand panel shows the selected branch: its tip, its worktree, how the parent was found, the fork point, and how far it has moved ahead or behind.

**The commits that belong to a branch.** Press `enter` to list the commits on the selected branch that are not on its parent. Press `d` for the diffstat against the parent instead.

![The commits panel listing the two commits on feature/invoice-export that are not on feature/payments](docs/screenshots/commits.svg)

![The diffstat panel: the files feature/payments changed since it left develop](docs/screenshots/diffstat.svg)

**Choosing your source branches.** `track config` lists every local and remote branch. Mark the ones the chain should stop at, or add a glob pattern such as `release/*`. The preview at the bottom right redraws the current branch's lineage as you edit.

![The config panel with main, develop and release/* as sources, and a live preview of the lineage](docs/screenshots/config.svg)

**Plain output for scripts and pipes.** `--plain` prints the same graph as text and explains each link. This branch only exists on the remote, so its parent is inferred from history.

![Plain-text output for origin/fix/rounding, inferred from main](docs/screenshots/plain.svg)

The screenshots are rendered from the real views by `cargo run --example screenshots`. See [Development](#development).

---

## Install

You need **git 2.31 or newer** (2.41+ is faster) and a **Rust toolchain** (install it from <https://rustup.rs>).

### Windows: install script (recommended)

Run this from the project folder:

```powershell
.\install.ps1
```

You can also double-click `install.cmd`, which works even when PowerShell scripts are blocked. The script:

- checks git and cargo;
- builds the release binary;
- copies `track.exe` to `%LOCALAPPDATA%\Programs\track\bin`;
- adds that folder to your **user** PATH. No admin rights are needed, and existing PATH entries are kept as they are.

Open a new terminal afterwards. The terminal you ran the script in can use `track` straight away.

| Option | Effect |
|---|---|
| `-NoBuild` | Install the already built `target\release\track.exe` |
| `-InstallDir <dir>` | Install somewhere else |
| `-NoPath` | Don't touch PATH |
| `-Uninstall` | Remove `track.exe` and its PATH entry (your config is kept) |

If you're running the script from `cmd.exe` and scripts are blocked, use `powershell -ExecutionPolicy Bypass -File install.ps1`.

### Any OS: cargo

```sh
git clone <this repo> branch-tracker
cd branch-tracker
cargo install --path .
```

This builds an optimised binary and puts it in Cargo's bin folder:

| OS | Binary location | On PATH? |
|---|---|---|
| Windows | `%USERPROFILE%\.cargo\bin\track.exe` | yes, rustup adds it |
| macOS / Linux | `~/.cargo/bin/track` | yes, if you sourced `~/.cargo/env` |

Check that it worked:

```sh
track --version
```

To update after pulling new code, run `cargo install --path . --force`. To remove it, run `cargo uninstall track`.

**Terminal tips:** the view looks best in a terminal with true colour and Unicode, such as Windows Terminal, WezTerm, iTerm2 or Kitty. Use `--ascii` (or `glyphs = "ascii"` in the config) if box-drawing characters render badly. Use `glyphs = "nerd"` if you have a Nerd Font installed.

---

## Quick start

```sh
cd your-repo
track config          # mark your source branches (e.g. main, develop), press s to save
track                 # lineage of the current branch
track feature/login   # lineage of another branch
track origin/fix-123  # works for branches that only exist on the remote

# optional, for exact results that your teammates' clones can see too:
track hook install    # record the parent of every branch you create from now on
track sync            # share the recorded parents through the remote
```

---

## Usage

### Commands

| Command | What it does |
|---|---|
| `track` | Interactive graph for the current branch |
| `track <branch>` | Interactive graph for `<branch>` (local, or a remote branch like `origin/x`) |
| `track -b <branch>` | Same as above; use this for a branch named like a subcommand (e.g. `config`) |
| `track <branch> --plain` | Plain-text graph (used automatically when output is piped) |
| `track <branch> --json` | Lineage as JSON, for scripts |
| `track config` | Panel for choosing your source branches |
| `track new <name> [from]` | Create a branch from `from` (default: the current branch), switch to it, and record its parent. Add `--no-switch` to stay where you are |
| `track hook install` / `uninstall` | Add or remove the `post-checkout` hook that records parents automatically |
| `track sync [--remote origin]` | Fetch, merge and push recorded parents (`refs/notes/track`) |

Flags for the graph:

| Flag | Effect |
|---|---|
| `--ascii` | ASCII characters only |
| `--no-anim` | Skip the draw-in animation |
| `--offline` | Don't ask GitLab or GitHub for merge request targets |

### Keys in the graph view

| Key | Action |
|---|---|
| `j` / `k` or `↓` / `↑` | Select a branch in the chain |
| `g` / `G` | Jump to the root / the target |
| `enter` | Commits on the selected branch that are not on its parent |
| `d` | Diffstat of the selected branch against its parent |
| `PgUp` / `PgDn` (or `K` / `J`) | Scroll the right-hand panel |
| `y` | Copy the branch name to the clipboard (OSC 52) |
| `c` | Open the config panel; the graph is rebuilt after you save |
| `r` | Reload refs and rebuild |
| `esc` | Return to the details view; quits when already there |
| `q` | Quit |

### Keys in the config panel

| Key | Action |
|---|---|
| `tab` / `h` / `l` | Switch between the branch list and the source list |
| `space` / `enter` | Add or remove the selected branch as a source |
| `/` | Fuzzy-filter the branch list |
| `p` | Add a glob pattern as a source, e.g. `release/*` or `*-dev` |
| `J` / `K` | Move the selected source down or up (the first one has the highest priority) |
| `x` / `del` | Remove the selected source |
| `g` | Switch between **this repo** and **global defaults** |
| `u` | Drop this repo's own list and follow the global defaults again |
| `s` | Save |
| `q` | Quit (asks again if there are unsaved changes) |

The preview pane shows, live, how your current branch resolves with the list you're editing.

### Config file

The config panel writes this file, but you can edit it by hand too.

- Windows: `%APPDATA%\track\config.toml`
- Linux: `~/.config/track/config.toml`
- macOS: `~/Library/Application Support/track/config.toml`
- To use a different file, set `TRACK_CONFIG=/path/to/config.toml`.

```toml
# Used by every repo that doesn't have its own list.
default_sources = ["main", "master", "develop"]

[ui]
animation = true
glyphs = "unicode"        # "unicode" | "ascii" | "nerd"

# Optional: use the target branch of an open MR/PR as a strong hint.
[provider]
kind = "gitlab"           # or "github"
token_env = "GITLAB_TOKEN"  # name of the environment variable that holds the token
# host = "https://gitlab.example.com"   # API base URL; default: the host of the remote
# remote = "origin"

# Per-repository source lists, keyed by the repo's git directory.
[repos."D:/work/stylent/.git"]
sources = ["enterprise", "financfy-dev", "release/*"]
```

**Provider tokens:** GitLab needs a token with the `read_api` scope. GitHub needs a token with read access to pull requests. `track` reads the token from the environment variable you name in `token_env`, and never stores it. Answers are cached for 15 minutes in `.git/track-mr-cache.json`. Use `--offline` to skip the lookup.

---

## How it works

### Why git can't just tell you

A branch is a ref, such as `refs/heads/feature`, and a ref holds nothing but a commit hash. Git doesn't store "this branch was created from `develop`". After a branch is created, `develop` and `feature` are just two pointers into the same commit graph. So `track` collects evidence from four places. It tries them in order and uses the first that gives an answer.

### The four layers

| # | Layer | Badge | Works for | Where the answer comes from |
|---|---|---|---|---|
| 1 | **Notes** | `✔ recorded` | Any clone, after `track sync` | When a branch is created through `track new` or the hook, `track` writes `track: branch=<b> parent=<p> at=<time>` as a git note on the commit the branch started from, under `refs/notes/track`. Notes are ordinary refs, so `track sync` pushes and fetches them like any other ref. |
| 2 | **Reflog** | `✔ recorded` | Branches created in this clone | `git branch b main` and `git worktree add -b b <path> main` write `branch: Created from main` as the first entry of the branch's reflog. `git checkout -b` and `git switch -c` write `Created from HEAD`. `track` then reads the HEAD log of every worktree for the matching `checkout: moving from develop to b` entry, to learn what HEAD was. |
| 3 | **MR / PR target** | `◇ MR target` | Branches with an open merge request (opt-in) | The target branch of the open GitLab merge request or GitHub pull request whose source is this branch. |
| 4 | **Topology** | `~ inferred` / `? ambiguous` | Every branch, including remote-only ones | See below. |

**Topology inference** uses only commits. For every other branch C, it counts how many commits of the target T are *not* on C (`git rev-list --count C..T`). The parent is the branch that leaves the **fewest** commits unique to T, meaning it already contains most of T's history.

To reduce false matches:

- Branches that contain all of T (descendants of T) are skipped. A configured source is the exception, because T may not have commits of its own yet.
- Branches that layers 1–2 know were created *from* T are skipped, so a child is never shown as T's parent.
- A local branch and its remote twin (`develop` / `origin/develop`) count as one candidate.
- When two candidates are equally close, the one with the newest fork point wins. If they share the same fork point, the link is marked `? ambiguous` and the other candidates are listed.

All counts come from a single `git for-each-ref --format=%(ahead-behind:T)` call on git 2.41+. Older git falls back to one `rev-list` per branch.

### Walking the chain

`track` starts at the target, finds its parent, then that branch's parent, and so on. It stops when it reaches one of your **source branches**, when no parent can be found, or after 16 levels. Branches already in the chain are never visited twice, so cycles are impossible. For each link in the chain it also shows:

- the fork point (`git merge-base`);
- ahead/behind counts (`git rev-list --left-right --count`);
- the worktree path if the branch is checked out somewhere.

Lines drawn **solid** come from recorded evidence (layers 1–3). **Dashed** lines (`┆`, `╰┄╮`) are inferences. The header shows the weakest link in the whole chain.

### Worktrees

Branch refs and branch reflogs live in the repository's *common* git directory, so every worktree sees the same data. Each linked worktree also has its own HEAD log in `.git/worktrees/<name>/logs/HEAD`, and `track` reads all of them. That is why a branch created with `git checkout -b` inside a worktree still resolves when you run `track` from the main checkout. The hook is installed once and shared by all worktrees.

### Remote branches

A branch that only exists as `origin/x` has no reflog in your clone. It resolves through:

1. a recorded note, if the author used `track new` or the hook and ran `track sync`;
2. the MR/PR target, if a provider is configured;
3. topology.

To make remote branches exact for the whole team, have everyone run `track hook install` once per repo, and `track sync` now and then.

---

## Limitations

- **Reflogs expire.** Git prunes reflog entries after 90 days by default (`gc.reflogExpire`). Older branches fall back to notes or topology. Notes never expire.
- **Merged branches.** Once T has been merged into `develop`, `develop` contains all of T. If `develop` is a source, topology may then name it as the parent. Recorded evidence (layers 1–3) is not affected.
- **Branches with no commits of their own** are indistinguishable from their parent by history alone. These show as `? ambiguous` when more than one source fits.
- **Renamed or deleted parents:** if the recorded parent no longer exists, `track` moves on to the next layer.
- **The hook needs `track` on PATH.** If it isn't, the hook silently does nothing and never blocks a checkout.

---

## Development

```sh
cargo build
cargo test        # builds throwaway repos with the real git CLI
cargo run -- --plain

# rebuild the README screenshots from a throwaway demo repo
# (the second argument is where the demo repo goes; its path shows in the images)
cargo run --example screenshots -- docs/screenshots D:/demo
```

Project layout:

```
src/
  main.rs            CLI (clap)
  git.rs             git CLI wrapper, refs, worktrees, ahead/behind
  lineage.rs         walks target -> parent -> … -> source
  resolve/
    notes.rs         layer 1: refs/notes/track
    reflog.rs        layer 2: branch reflogs + per-worktree HEAD logs
    provider.rs      layer 3: GitLab MR / GitHub PR target
    topology.rs      layer 4: history-based inference
  hook.rs            post-checkout hook install/record
  sync.rs            notes fetch/merge/push
  config.rs          TOML config, source patterns
  ui/
    graph.rs         interactive lineage view (ratatui)
    config_panel.rs  source-branch picker
    plain.rs         text / ANSI output
    theme.rs         colours and glyph sets
examples/
  screenshots.rs     renders the views of a demo repo to docs/screenshots/*.svg
tests/lineage.rs     end-to-end tests: reflog, checkout -b, worktrees, remote-only,
                     notes + sync, ambiguity, hook, rendering
```
