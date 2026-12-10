//! Builds a small demo repository and renders the real views into SVG "screenshots"
//! for the README.
//!
//!     cargo run --example screenshots -- [out-dir] [work-dir]
//!
//! `out-dir` defaults to `docs/screenshots`. `work-dir` is where the demo repository is
//! created (it shows up in the worktree paths, so keep it short); it defaults to a temp dir.

use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use track::config::Config;
use track::git::Repo;
use track::lineage::{build, Options};
use track::ui::{config_panel, graph, plain, theme};

const AUTHORS: [&str; 3] = ["ana", "sam", "lee"];

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or_else(|| "docs/screenshots".into()));
    let _tmp;
    let work = match args.next() {
        Some(w) => PathBuf::from(w),
        None => {
            _tmp = tempfile::TempDir::new()?;
            _tmp.path().to_path_buf()
        }
    };
    std::fs::create_dir_all(&out)?;
    let (main_dir, wt_dir) = demo_repo(&work);

    let cfg = Config { default_sources: vec!["main".into(), "develop".into()], ..Default::default() };

    // Run from the worktree, like a developer working on the invoice export.
    let repo = Repo::discover(&wt_dir)?;
    let target = repo.find_branch("feature/invoice-export").expect("demo branch");
    let (w, h) = (132, 21);

    let shots: Vec<(&str, &str, Buffer)> = vec![
        ("graph", "track", graph::render_buffer(repo.clone(), cfg.clone(), target.clone(), w, h, "")?),
        ("commits", "track  (enter)", graph::render_buffer(repo.clone(), cfg.clone(), target.clone(), w, h, "\n")?),
        ("diffstat", "track  (k, d)", graph::render_buffer(repo.clone(), cfg.clone(), target.clone(), w, h, "kd")?),
        // Add a `release/*` pattern; the preview follows the branch checked out in the worktree.
        ("config", "track config", config_panel::render_buffer(&repo, cfg.clone(), w, 24, "prelease/*\n")?),
    ];
    for (name, title, buf) in shots {
        write(&out, name, title, &grid_from_buffer(&buf))?;
    }

    // `--plain`: the same graph as text, for a remote-only branch.
    let repo = Repo::discover(&main_dir)?;
    let target = repo.find_branch("origin/fix/rounding").expect("remote demo branch");
    let opts = Options::from_config(&cfg, &repo, true);
    let lin = build(&repo, &target, &opts)?;
    let text = plain::render(&lin, &theme::glyphs(cfg.ui.glyphs), true);
    let mut grid = vec![vec![]];
    grid.push(prompt("track origin/fix/rounding --plain"));
    grid.push(vec![]);
    grid.extend(grid_from_ansi(&text));
    write(&out, "plain", "track --plain", &grid)?;

    println!("wrote screenshots to {}", out.display());
    Ok(())
}

// ---------------------------------------------------------------- demo repo

struct Git<'a> {
    dir: &'a Path,
    now: i64,
}

impl Git<'_> {
    fn run(&self, args: &[&str]) -> String {
        self.run_at(args, 0, "ana")
    }

    fn run_at(&self, args: &[&str], ago_secs: i64, who: &str) -> String {
        let date = format!("@{} +0000", self.now - ago_secs);
        let out = Command::new("git")
            .arg("-C")
            .arg(self.dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", who)
            .env("GIT_AUTHOR_EMAIL", format!("{who}@example.com"))
            .env("GIT_COMMITTER_NAME", who)
            .env("GIT_COMMITTER_EMAIL", format!("{who}@example.com"))
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date)
            .output()
            .expect("git runs");
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// Commit a change to `files` (each gets `lines` new lines), `hours` ago.
    fn commit(&self, msg: &str, files: &[(&str, usize)], hours: f64, who: &str) {
        for (f, lines) in files {
            let p = self.dir.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            let mut body = std::fs::read_to_string(&p).unwrap_or_default();
            for i in 0..*lines {
                let _ = writeln!(body, "// {msg} {i}");
            }
            std::fs::write(&p, body).unwrap();
            self.run(&["add", f]);
        }
        self.run_at(&["commit", "-q", "--allow-empty", "-m", msg], (hours * 3600.0) as i64, who);
    }
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

/// Returns (main checkout, invoice worktree).
fn demo_repo(work: &Path) -> (PathBuf, PathBuf) {
    let origin = work.join("origin.git");
    let dir = work.join("acme-shop");
    let wt = work.join("wt-invoice");
    for d in [&origin, &dir, &wt] {
        let _ = std::fs::remove_dir_all(d);
    }
    std::fs::create_dir_all(&dir).unwrap();
    let n = now();
    let g = Git { dir: &dir, now: n };
    g.run(&["init", "-q", "-b", "main"]);
    g.run(&["config", "commit.gpgsign", "false"]);
    g.run(&["config", "core.autocrlf", "false"]);
    g.run(&["config", "core.hooksPath", ".no-hooks"]);
    g.commit("initial storefront", &[("src/app.ts", 40), ("README.md", 8)], 24.0 * 40.0, AUTHORS[0]);
    g.commit("cart: keep items between visits", &[("src/cart.ts", 30)], 24.0 * 21.0, AUTHORS[1]);

    g.run(&["branch", "develop", "main"]);
    g.run(&["checkout", "-q", "develop"]);
    g.commit("checkout: address form", &[("src/checkout.ts", 26)], 24.0 * 12.0, AUTHORS[2]);
    g.commit("checkout: shipping rates", &[("src/shipping.ts", 18)], 24.0 * 6.0, AUTHORS[0]);

    g.run(&["checkout", "-q", "-b", "feature/payments"]);
    g.commit("payments: card form", &[("src/payments/card.ts", 44)], 24.0 * 3.0, AUTHORS[1]);
    g.commit("payments: stripe client", &[("src/payments/stripe.ts", 38)], 50.0, AUTHORS[1]);
    g.commit("payments: receipts", &[("src/payments/receipt.ts", 21)], 30.0, AUTHORS[0]);

    g.run(&["checkout", "-q", "develop"]);
    g.commit("checkout: tax per region", &[("src/tax.ts", 15)], 20.0, AUTHORS[2]);

    // Other branches, for the config panel and the remote-only example.
    g.run(&["branch", "feature/login", "develop"]);
    g.run(&["branch", "release/2.4", "main"]);
    g.run(&["checkout", "-q", "main"]);
    g.commit("footer: support links", &[("src/footer.ts", 9)], 24.0 * 2.0, AUTHORS[1]);
    g.run(&["checkout", "-q", "-b", "fix/rounding", "main"]);
    g.commit("money: round half to even", &[("src/money.ts", 12)], 9.0, AUTHORS[2]);
    g.run(&["checkout", "-q", "main"]);

    // The invoice branch lives in its own worktree. Dropping its reflog hides how it was made,
    // so `track` has to infer the parent from history.
    g.run(&["worktree", "add", "-q", "-b", "feature/invoice-export", wt.to_str().unwrap(), "feature/payments"]);
    let w = Git { dir: &wt, now: n };
    w.commit("invoices: export as csv", &[("src/invoices/export.ts", 33), ("src/invoices/csv.ts", 24)], 6.0, AUTHORS[0]);
    w.commit("invoices: pdf layout", &[("src/invoices/pdf.ts", 52), ("src/payments/receipt.ts", 6)], 2.0, AUTHORS[0]);
    let _ = std::fs::remove_file(dir.join(".git/logs/refs/heads/feature/invoice-export"));
    let _ = std::fs::remove_file(dir.join(".git/worktrees/wt-invoice/logs/HEAD"));

    // Publish fix/rounding, then delete it locally: it only exists as origin/fix/rounding.
    Git { dir: work, now: n }.run(&["init", "-q", "--bare", origin.to_str().unwrap()]);
    g.run(&["remote", "add", "origin", origin.to_str().unwrap()]);
    g.run(&["push", "-q", "origin", "main", "develop", "fix/rounding"]);
    g.run(&["branch", "-q", "-D", "fix/rounding"]);
    (dir, wt)
}

// ---------------------------------------------------------------- cells → SVG

#[derive(Clone, PartialEq)]
struct Cell {
    ch: String,
    fg: Option<(u8, u8, u8)>,
    bg: Option<(u8, u8, u8)>,
    bold: bool,
    italic: bool,
}

impl Cell {
    fn blank() -> Self {
        Cell { ch: " ".into(), fg: None, bg: None, bold: false, italic: false }
    }
    fn same_style(&self, o: &Cell) -> bool {
        self.fg == o.fg && self.bg == o.bg && self.bold == o.bold && self.italic == o.italic
    }
}

fn rgb(c: Color) -> Option<(u8, u8, u8)> {
    match c {
        Color::Rgb(r, g, b) => Some((r, g, b)),
        Color::Black => Some((0, 0, 0)),
        _ => None,
    }
}

fn grid_from_buffer(buf: &Buffer) -> Vec<Vec<Cell>> {
    (0..buf.area.height)
        .map(|y| {
            (0..buf.area.width)
                .map(|x| {
                    let c = &buf[(x, y)];
                    Cell {
                        ch: c.symbol().to_string(),
                        fg: rgb(c.fg),
                        bg: rgb(c.bg),
                        bold: c.modifier.contains(Modifier::BOLD),
                        italic: c.modifier.contains(Modifier::ITALIC),
                    }
                })
                .collect()
        })
        .collect()
}

fn grid_from_ansi(text: &str) -> Vec<Vec<Cell>> {
    let mut rows = vec![];
    for line in text.lines() {
        let mut row = vec![];
        let mut cur = Cell::blank();
        let mut chars = line.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\x1b' && chars.peek() == Some(&'[') {
                chars.next();
                let mut code = String::new();
                for c in chars.by_ref() {
                    if c == 'm' {
                        break;
                    }
                    code.push(c);
                }
                let parts: Vec<u8> = code.split(';').filter_map(|p| p.parse().ok()).collect();
                let mut i = 0;
                while i < parts.len() {
                    match parts[i] {
                        0 => cur = Cell::blank(),
                        1 => cur.bold = true,
                        3 => cur.italic = true,
                        38 | 48 if i + 4 < parts.len() => {
                            let c = Some((parts[i + 2], parts[i + 3], parts[i + 4]));
                            if parts[i] == 38 { cur.fg = c } else { cur.bg = c }
                            i += 4;
                        }
                        _ => {}
                    }
                    i += 1;
                }
                continue;
            }
            row.push(Cell { ch: ch.to_string(), ..cur.clone() });
        }
        rows.push(row);
    }
    rows
}

fn prompt(cmd: &str) -> Vec<Cell> {
    let mut row = vec![];
    for (s, fg, bold) in [(" $ ", (158, 206, 106), true), (cmd, (192, 202, 245), false)] {
        for ch in s.chars() {
            row.push(Cell { ch: ch.to_string(), fg: Some(fg), bg: None, bold, italic: false });
        }
    }
    row
}

const CW: f64 = 8.4; // cell width
const CH: f64 = 18.0; // cell height
const FONT: f64 = 14.0;
const PAD: f64 = 16.0;
const BAR: f64 = 34.0;
const BG: &str = "#1a1b26";
const FG: (u8, u8, u8) = (192, 202, 245);

fn hex((r, g, b): (u8, u8, u8)) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Box-drawing glyphs are drawn as lines so rails join up whatever the viewer's font.
fn shape(ch: &str, x: f64, y: f64, color: &str) -> Option<String> {
    let (cx, cy, r) = (x + CW / 2.0, y + CH / 2.0, CW / 2.0);
    let (x2, y2) = (x + CW, y + CH);
    let line = |d: String, dash: bool| {
        let da = if dash { r#" stroke-dasharray="2.5 2""# } else { "" };
        format!(r#"<path d="{d}" stroke="{color}" stroke-width="1.4" fill="none"{da}/>"#)
    };
    Some(match ch {
        "─" => line(format!("M{x} {cy}H{x2}"), false),
        "┄" => line(format!("M{x} {cy}H{x2}"), true),
        "│" => line(format!("M{cx} {y}V{y2}"), false),
        "┆" => line(format!("M{cx} {y}V{y2}"), true),
        "╭" => line(format!("M{x2} {cy}H{}Q{cx} {cy} {cx} {}V{y2}", cx + r, cy + r), false),
        "╮" => line(format!("M{x} {cy}H{}Q{cx} {cy} {cx} {}V{y2}", cx - r, cy + r), false),
        "╰" => line(format!("M{cx} {y}V{}Q{cx} {cy} {} {cy}H{x2}", cy - r, cx + r), false),
        "╯" => line(format!("M{cx} {y}V{}Q{cx} {cy} {} {cy}H{x}", cy - r, cx - r), false),
        "▌" => format!(r#"<rect x="{x}" y="{y}" width="{}" height="{CH}" fill="{color}"/>"#, CW / 2.0),
        _ => return None,
    })
}

fn svg(grid: &[Vec<Cell>], title: &str) -> String {
    let cols = grid.iter().map(|r| r.len()).max().unwrap_or(0).max(60);
    let (w, h) = (cols as f64 * CW + PAD * 2.0, grid.len() as f64 * CH + PAD * 2.0 + BAR);
    let mut s = String::new();
    let _ = write!(
        s,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" font-family="'Cascadia Mono','JetBrains Mono','SF Mono',Menlo,Consolas,'DejaVu Sans Mono',monospace" font-size="{FONT}">
<rect width="{w}" height="{h}" rx="10" fill="{BG}"/>
<rect width="{w}" height="{BAR}" rx="10" fill="#16161e"/><rect y="{}" width="{w}" height="10" fill="#16161e"/>
<circle cx="20" cy="17" r="6" fill="#f7768e"/><circle cx="40" cy="17" r="6" fill="#e0af68"/><circle cx="60" cy="17" r="6" fill="#9ece6a"/>
<text x="{}" y="22" fill="#565f89" text-anchor="middle" font-size="13">{}</text>
"##,
        BAR - 10.0,
        w / 2.0,
        esc(title)
    );
    let top = BAR + PAD;
    // Backgrounds.
    for (yi, row) in grid.iter().enumerate() {
        let mut x = 0;
        while x < row.len() {
            let Some(bg) = row[x].bg else {
                x += 1;
                continue;
            };
            let start = x;
            while x < row.len() && row[x].bg == Some(bg) {
                x += 1;
            }
            let _ = writeln!(
                s,
                r#"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{CH}" fill="{}"/>"#,
                PAD + start as f64 * CW,
                top + yi as f64 * CH,
                (x - start) as f64 * CW,
                hex(bg)
            );
        }
    }
    // Text runs and drawn glyphs.
    for (yi, row) in grid.iter().enumerate() {
        let y = top + yi as f64 * CH;
        let mut x = 0;
        while x < row.len() {
            let c = &row[x];
            let color = hex(c.fg.unwrap_or(FG));
            if c.ch == "─" || c.ch == "┄" {
                // One stroke for a whole horizontal run keeps the file small.
                let start = x;
                while x < row.len() && row[x].ch == c.ch && row[x].fg == c.fg {
                    x += 1;
                }
                let (x1, x2, cy) = (PAD + start as f64 * CW, PAD + x as f64 * CW, y + CH / 2.0);
                let dash = if c.ch == "┄" { r#" stroke-dasharray="2.5 2""# } else { "" };
                let _ = writeln!(s, r#"<path d="M{x1:.1} {cy}H{x2:.1}" stroke="{color}" stroke-width="1.4"{dash}/>"#);
                continue;
            }
            if let Some(d) = shape(&c.ch, PAD + x as f64 * CW, y, &color) {
                s += &d;
                s.push('\n');
                x += 1;
                continue;
            }
            let start = x;
            let mut text = String::new();
            while x < row.len() && row[x].same_style(c) && shape(&row[x].ch, 0.0, 0.0, "").is_none() {
                text += if row[x].ch.is_empty() { "" } else { &row[x].ch };
                x += 1;
            }
            if text.trim().is_empty() {
                continue;
            }
            let lead = text.len() - text.trim_start().len();
            let body = text.trim();
            let n = body.chars().count();
            let tx = PAD + (start + lead) as f64 * CW;
            let mut attrs = format!(r#"fill="{color}""#);
            if c.bold {
                attrs += r#" font-weight="bold""#;
            }
            if c.italic {
                attrs += r#" font-style="italic""#;
            }
            let _ = writeln!(
                s,
                r#"<text x="{tx:.1}" y="{:.1}" {attrs} textLength="{:.1}" lengthAdjust="spacingAndGlyphs" xml:space="preserve">{}</text>"#,
                y + CH * 0.72,
                n as f64 * CW,
                esc(body)
            );
        }
    }
    s += "</svg>\n";
    s
}

fn write(out: &Path, name: &str, title: &str, grid: &[Vec<Cell>]) -> anyhow::Result<()> {
    std::fs::write(out.join(format!("{name}.svg")), svg(grid, title))?;
    Ok(())
}
