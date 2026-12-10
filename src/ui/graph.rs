//! Interactive lineage view.

use crate::config::Config;
use crate::git::Repo;
use crate::lineage::{self, Options};
use crate::model::{BranchRef, Lineage};
use crate::ui::config_panel;
use crate::ui::theme::{self, *};
use crate::util::{ago, base64, shorten_path};
use anyhow::Result;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Paragraph, Wrap};
use ratatui::{DefaultTerminal, Frame};
use std::collections::HashMap;
use std::io::Write;
use std::time::{Duration, Instant};

/// Draw the lineage rail. Returns the lines and, per node, the index of its line.
pub fn lineage_lines(
    lin: &Lineage,
    g: &Glyphs,
    reveal: usize,
    selected: Option<usize>,
) -> (Vec<Line<'static>>, Vec<usize>) {
    let mut lines: Vec<Line<'static>> = vec![];
    let mut index = vec![];
    if !lin.root_is_source {
        lines.push(Line::from(vec![
            Span::styled(format!("  {} ", g.warn), Style::new().fg(AMBER)),
            Span::styled(
                "no source branch reached: run `track config` to set yours",
                Style::new().fg(AMBER),
            ),
        ]));
        lines.push(Line::from(Span::styled(format!("  {}", g.rail_dashed), Style::new().fg(DIM))));
    }
    for (i, node) in lin.nodes.iter().enumerate().take(reveal) {
        let color = depth(i);
        let is_sel = selected == Some(i);
        let marker = |sel: bool| {
            if sel {
                Span::styled(g.cursor, Style::new().fg(color))
            } else {
                Span::raw(" ")
            }
        };

        if let Some(e) = &node.edge {
            let prev = depth(i.saturating_sub(1));
            let dashed = e.confidence.is_guess();
            let pad = format!(" {}", "  ".repeat(i.saturating_sub(1)));
            lines.push(Line::from(vec![
                Span::raw(" "),
                Span::raw(pad.clone()),
                Span::styled(if dashed { g.rail_dashed } else { g.rail }, Style::new().fg(prev)),
            ]));
            let (glyph, label, ccol) = theme::confidence(e.confidence, g);
            let mut spans = vec![
                Span::raw(" "),
                Span::raw(pad),
                Span::styled(if dashed { g.curve_dashed } else { g.curve }, Style::new().fg(prev)),
                Span::raw("  "),
            ];
            if let Some(f) = &e.fork {
                spans.push(Span::styled(format!("{} {} ", g.fork, f.short), Style::new().fg(MUTED)));
                spans.push(Span::styled(format!("{} {}  ", g.dot, ago(f.time)), Style::new().fg(DIM)));
            }
            spans.push(Span::styled(format!("{glyph} {label}"), Style::new().fg(ccol)));
            if !e.alternatives.is_empty() {
                spans.push(Span::styled(
                    format!("  (or {})", e.alternatives.join(", ")),
                    Style::new().fg(DIM),
                ));
            }
            lines.push(Line::from(spans));
        }

        let pad = format!(" {}", "  ".repeat(i));
        let glyph = if node.is_target { g.target } else { g.node };
        let mut name_style = Style::new().fg(color).add_modifier(Modifier::BOLD);
        if node.branch.is_remote() {
            name_style = name_style.add_modifier(Modifier::ITALIC);
        }
        let mut spans = vec![
            marker(is_sel),
            Span::raw(pad),
            Span::styled(format!("{glyph} "), Style::new().fg(color)),
            Span::styled(node.branch.name.clone(), name_style),
        ];
        if node.is_source && node.edge.is_none() {
            spans.push(Span::raw(" "));
            spans.push(pill("SOURCE", color));
        }
        if node.is_target {
            spans.push(Span::raw(" "));
            spans.push(pill("TARGET", color));
        }
        if node.is_head {
            spans.push(Span::styled(" HEAD", Style::new().fg(GREEN).add_modifier(Modifier::BOLD)));
        }
        if let Some(e) = &node.edge {
            spans.push(Span::styled(format!("  {}{}", g.up, e.ahead), Style::new().fg(GREEN)));
            spans.push(Span::styled(format!(" {}{}", g.down, e.behind), Style::new().fg(AMBER)));
        }
        if let Some(wt) = &node.worktree {
            spans.push(Span::styled(
                format!("  {} {}", g.worktree, shorten_path(wt, 38)),
                Style::new().fg(DIM),
            ));
        }
        let mut line = Line::from(spans);
        if is_sel {
            line = line.style(Style::new().bg(SEL_BG));
        }
        index.push(lines.len());
        lines.push(line);
    }
    (lines, index)
}

pub struct Flags {
    pub anim: bool,
    pub offline: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Mode {
    Summary,
    Commits,
    Diffstat,
}

struct App {
    repo: Repo,
    cfg: Config,
    target: BranchRef,
    flags: Flags,
    lineage: Lineage,
    g: Glyphs,
    selected: usize,
    reveal: usize,
    last_step: Instant,
    mode: Mode,
    scroll: u16,
    /// Keyed by selected node, mode and (for the diffstat only) the panel width.
    cache: HashMap<(usize, Mode, u16), Vec<Line<'static>>>,
    toast: Option<(String, Instant)>,
}

/// Build the lineage first (so errors print normally), then open the full-screen view.
pub fn run(repo: Repo, cfg: Config, target: BranchRef, flags: Flags) -> Result<()> {
    let mut app = App::new(repo, cfg, target, flags)?;
    let mut terminal = ratatui::init();
    let res = app.event_loop(&mut terminal);
    ratatui::restore();
    res
}

/// Render one frame of the view off-screen and return it as text (for tests and previews).
/// `keys` are pressed first, e.g. `"k"` to select the parent or `"\n"` for the commit list.
pub fn render_to_string(repo: Repo, cfg: Config, target: BranchRef, width: u16, height: u16, keys: &str) -> Result<String> {
    Ok(crate::ui::buffer_to_string(&render_buffer(repo, cfg, target, width, height, keys)?))
}

/// Like [`render_to_string`], but keeps colours and styles (used to make the README screenshots).
pub fn render_buffer(
    repo: Repo,
    cfg: Config,
    target: BranchRef,
    width: u16,
    height: u16,
    keys: &str,
) -> Result<ratatui::buffer::Buffer> {
    use ratatui::backend::TestBackend;
    let mut app = App::new(repo, cfg, target, Flags { anim: false, offline: true })?;
    let mut term = ratatui::Terminal::new(TestBackend::new(width, height))?;
    for ch in keys.chars() {
        match ch {
            'k' => app.select(app.selected.saturating_sub(1)),
            'j' => app.select((app.selected + 1).min(app.lineage.nodes.len().saturating_sub(1))),
            '\n' => app.toggle_mode(Mode::Commits),
            'd' => app.toggle_mode(Mode::Diffstat),
            _ => {}
        }
    }
    term.draw(|f| app.draw(f))?;
    Ok(term.backend().buffer().clone())
}

impl App {
    fn new(repo: Repo, cfg: Config, target: BranchRef, flags: Flags) -> Result<Self> {
        let lineage = lineage::build(&repo, &target, &Options::from_config(&cfg, &repo, flags.offline))?;
        let n = lineage.nodes.len();
        Ok(App {
            g: theme::glyphs(cfg.ui.glyphs),
            selected: n.saturating_sub(1),
            reveal: if flags.anim { 1 } else { n },
            last_step: Instant::now(),
            mode: Mode::Summary,
            scroll: 0,
            cache: HashMap::new(),
            toast: None,
            repo,
            cfg,
            target,
            flags,
            lineage,
        })
    }

    fn event_loop(&mut self, term: &mut DefaultTerminal) -> Result<()> {
        loop {
            term.draw(|f| self.draw(f))?;
            let animating = self.reveal < self.lineage.nodes.len();
            let timeout = if animating { Duration::from_millis(40) } else { Duration::from_millis(500) };
            if event::poll(timeout)? {
                if let Event::Key(k) = event::read()? {
                    if k.kind == KeyEventKind::Press && self.on_key(k.code, k.modifiers, term)? {
                        return Ok(());
                    }
                }
            }
            if animating && self.last_step.elapsed() >= Duration::from_millis(140) {
                self.reveal += 1;
                self.last_step = Instant::now();
            }
        }
    }

    /// Returns true to quit.
    fn on_key(&mut self, code: KeyCode, mods: KeyModifiers, term: &mut DefaultTerminal) -> Result<bool> {
        self.reveal = self.lineage.nodes.len(); // any key finishes the animation
        let last = self.lineage.nodes.len().saturating_sub(1);
        match code {
            KeyCode::Char('c') if mods.contains(KeyModifiers::CONTROL) => return Ok(true),
            KeyCode::Char('q') => return Ok(true),
            KeyCode::Esc if self.mode != Mode::Summary => self.set_mode(Mode::Summary),
            KeyCode::Esc => return Ok(true),
            KeyCode::Char('j') | KeyCode::Down => self.select((self.selected + 1).min(last)),
            KeyCode::Char('k') | KeyCode::Up => self.select(self.selected.saturating_sub(1)),
            KeyCode::Char('g') | KeyCode::Home => self.select(0),
            KeyCode::Char('G') | KeyCode::End => self.select(last),
            KeyCode::Enter => self.toggle_mode(Mode::Commits),
            KeyCode::Char('d') => self.toggle_mode(Mode::Diffstat),
            KeyCode::PageDown | KeyCode::Char('J') => self.scroll = self.scroll.saturating_add(5),
            KeyCode::PageUp | KeyCode::Char('K') => self.scroll = self.scroll.saturating_sub(5),
            KeyCode::Char('y') => {
                if let Some(n) = self.lineage.nodes.get(self.selected) {
                    let name = n.branch.name.clone();
                    let mut out = std::io::stdout();
                    let _ = write!(out, "\x1b]52;c;{}\x07", base64(name.as_bytes()));
                    let _ = out.flush();
                    self.toast(format!("copied {name}"));
                }
            }
            KeyCode::Char('c') => {
                if config_panel::run_in(term, &self.repo, &mut self.cfg)? {
                    self.rebuild()?;
                    self.toast("config saved, lineage rebuilt".into());
                }
                term.clear()?;
            }
            KeyCode::Char('r') => {
                self.repo.reload()?;
                self.rebuild()?;
                self.toast("reloaded".into());
            }
            _ => {}
        }
        Ok(false)
    }

    fn select(&mut self, i: usize) {
        if i != self.selected {
            self.selected = i;
            self.scroll = 0;
        }
    }

    fn set_mode(&mut self, m: Mode) {
        self.mode = m;
        self.scroll = 0;
    }

    fn toggle_mode(&mut self, m: Mode) {
        self.set_mode(if self.mode == m { Mode::Summary } else { m });
    }

    fn toast(&mut self, msg: String) {
        self.toast = Some((msg, Instant::now()));
    }

    fn rebuild(&mut self) -> Result<()> {
        let opts = Options::from_config(&self.cfg, &self.repo, self.flags.offline);
        self.lineage = lineage::build(&self.repo, &self.target, &opts)?;
        self.g = theme::glyphs(self.cfg.ui.glyphs);
        self.reveal = self.lineage.nodes.len();
        self.selected = self.selected.min(self.reveal.saturating_sub(1));
        self.cache.clear();
        Ok(())
    }

    fn draw(&mut self, f: &mut Frame) {
        let [header, body, footer] =
            Layout::vertical([Constraint::Length(3), Constraint::Min(6), Constraint::Length(1)]).areas(f.area());
        self.draw_header(f, header);
        let (left, right) = if body.width >= 100 {
            let [l, r] = Layout::horizontal([Constraint::Percentage(56), Constraint::Percentage(44)]).areas(body);
            (l, r)
        } else {
            let [l, r] = Layout::vertical([Constraint::Min(8), Constraint::Percentage(45)]).areas(body);
            (l, r)
        };
        self.draw_graph(f, left);
        self.draw_detail(f, right);
        self.draw_footer(f, footer);
    }

    fn draw_header(&self, f: &mut Frame, area: Rect) {
        let block = Block::bordered().border_type(BorderType::Rounded).border_style(Style::new().fg(BORDER));
        let inner = block.inner(area);
        f.render_widget(block, area);
        let l = &self.lineage;
        let dim = Style::new().fg(DIM);
        let sep = Span::styled(format!("  {}  ", self.g.dot), dim);
        let left = Line::from(vec![
            pill(format!("{} track", self.g.branch), BLUE),
            Span::raw("  "),
            Span::styled("repo ", dim),
            Span::styled(l.repo.clone(), Style::new().fg(TEXT).add_modifier(Modifier::BOLD)),
            sep.clone(),
            Span::styled("worktree ", dim),
            Span::styled(shorten_path(&l.worktree, 36), Style::new().fg(MUTED)),
            sep,
            Span::styled("target ", dim),
            Span::styled(
                l.target.clone(),
                Style::new().fg(depth(l.nodes.len().saturating_sub(1))).add_modifier(Modifier::BOLD),
            ),
        ]);
        let right = match l.weakest() {
            Some(c) => {
                let (glyph, label, col) = theme::confidence(c, &self.g);
                Line::from(vec![Span::styled("chain ", dim), pill(format!("{glyph} {label}"), col), Span::raw(" ")])
            }
            None => Line::from(vec![pill("source branch", GREEN), Span::raw(" ")]),
        };
        let [left_area, right_area] =
            Layout::horizontal([Constraint::Min(0), Constraint::Length(right.width() as u16 + 2)]).areas(inner);
        f.render_widget(Paragraph::new(left), left_area);
        f.render_widget(Paragraph::new(right).alignment(Alignment::Right), right_area);
    }

    fn draw_graph(&self, f: &mut Frame, area: Rect) {
        let n = self.lineage.nodes.len();
        let block = panel("lineage", BLUE, true).title_bottom(
            Line::from(Span::styled(
                format!(" {n} branch{} · source → target ", if n == 1 { "" } else { "es" }),
                Style::new().fg(DIM),
            ))
            .right_aligned(),
        );
        let (mut lines, index) = lineage_lines(&self.lineage, &self.g, self.reveal, Some(self.selected));
        lines.insert(0, Line::raw(""));
        let inner_h = area.height.saturating_sub(2) as usize;
        let sel_line = index.get(self.selected).map(|i| i + 1).unwrap_or(0);
        let offset = (sel_line + 2).saturating_sub(inner_h);
        f.render_widget(Paragraph::new(lines).block(block).scroll((offset as u16, 0)), area);
    }

    fn draw_detail(&mut self, f: &mut Frame, area: Rect) {
        let title = match self.mode {
            Mode::Summary => "details",
            Mode::Commits => "commits",
            Mode::Diffstat => "diffstat",
        };
        let lines = self.detail_lines(area.width.saturating_sub(2));
        let max_scroll = (lines.len() as u16).saturating_sub(area.height.saturating_sub(2));
        self.scroll = self.scroll.min(max_scroll);
        let block = panel(title, depth(self.selected), false);
        f.render_widget(
            Paragraph::new(lines).block(block).wrap(Wrap { trim: false }).scroll((self.scroll, 0)),
            area,
        );
    }

    fn draw_footer(&self, f: &mut Frame, area: Rect) {
        let keys = [
            ("j/k", "move"),
            ("enter", "commits"),
            ("d", "diffstat"),
            ("y", "copy"),
            ("c", "config"),
            ("r", "reload"),
            ("q", "quit"),
        ];
        let mut spans = vec![Span::raw(" ")];
        for (k, d) in keys {
            spans.push(Span::styled(format!(" {k} "), Style::new().fg(INK).bg(MUTED)));
            spans.push(Span::styled(format!(" {d}  "), Style::new().fg(DIM)));
        }
        f.render_widget(Paragraph::new(Line::from(spans)), area);
        if let Some((msg, at)) = &self.toast {
            if at.elapsed() < Duration::from_secs(2) {
                let t = Line::from(vec![pill(msg.clone(), GREEN), Span::raw(" ")]);
                f.render_widget(Paragraph::new(t).alignment(Alignment::Right), area);
            }
        }
    }

    fn detail_lines(&mut self, width: u16) -> Vec<Line<'static>> {
        // Only the diffstat depends on the width; resizing must not refetch the other views.
        let width = if self.mode == Mode::Diffstat { width } else { 0 };
        let key = (self.selected, self.mode, width);
        if let Some(v) = self.cache.get(&key) {
            return v.clone();
        }
        let v = match self.mode {
            Mode::Summary => self.summary(),
            Mode::Commits => self.commits(),
            Mode::Diffstat => self.diffstat(width),
        };
        self.cache.insert(key, v.clone());
        v
    }

    fn summary(&self) -> Vec<Line<'static>> {
        let Some(n) = self.lineage.nodes.get(self.selected) else { return vec![] };
        let g = &self.g;
        let c = depth(self.selected);
        let k = |s: &str| Span::styled(format!(" {s:<10}"), Style::new().fg(DIM));
        let txt = |s: String| Span::styled(s, Style::new().fg(TEXT));
        let mut v = vec![
            Line::from(vec![
                Span::styled(format!(" {} ", g.branch), Style::new().fg(c)),
                Span::styled(n.branch.name.clone(), Style::new().fg(c).add_modifier(Modifier::BOLD)),
            ]),
            Line::raw(""),
            Line::from(vec![
                k("tip"),
                Span::styled(n.tip.short.clone(), Style::new().fg(MUTED)),
                Span::raw(" "),
                txt(n.tip.subject.clone()),
            ]),
            Line::from(vec![
                k(""),
                Span::styled(format!("{} {} {}", n.tip.author, g.dot, ago(n.tip.time)), Style::new().fg(DIM)),
            ]),
        ];
        if let Some(wt) = &n.worktree {
            v.push(Line::from(vec![k("worktree"), txt(wt.clone())]));
        }
        if n.branch.is_remote() {
            v.push(Line::from(vec![k("kind"), txt("remote-tracking branch".into())]));
        }
        v.push(Line::raw(""));
        match &n.edge {
            Some(e) => {
                let (glyph, label, col) = theme::confidence(e.confidence, g);
                v.push(Line::from(vec![
                    k("parent"),
                    Span::styled(
                        e.parent.clone(),
                        Style::new().fg(depth(self.selected.saturating_sub(1))).add_modifier(Modifier::BOLD),
                    ),
                    Span::raw("  "),
                    Span::styled(format!("{glyph} {label}"), Style::new().fg(col)),
                ]));
                v.push(Line::from(vec![k("how"), txt(e.detail.clone())]));
                if !e.alternatives.is_empty() {
                    v.push(Line::from(vec![
                        k("or"),
                        Span::styled(e.alternatives.join(", "), Style::new().fg(AMBER)),
                        Span::styled("  (history fits these equally)", Style::new().fg(DIM)),
                    ]));
                }
                if let Some(fk) = &e.fork {
                    v.push(Line::from(vec![
                        k("forked at"),
                        Span::styled(fk.short.clone(), Style::new().fg(MUTED)),
                        Span::raw(" "),
                        txt(fk.subject.clone()),
                    ]));
                    v.push(Line::from(vec![k(""), Span::styled(ago(fk.time), Style::new().fg(DIM))]));
                }
                v.push(Line::from(vec![
                    k("diverged"),
                    Span::styled(format!("{}{} ahead", g.up, e.ahead), Style::new().fg(GREEN)),
                    Span::raw("  "),
                    Span::styled(format!("{}{} behind", g.down, e.behind), Style::new().fg(AMBER)),
                    Span::styled(format!("  vs {}", e.parent), Style::new().fg(DIM)),
                ]));
            }
            None if n.is_source => {
                v.push(Line::from(vec![k("role"), Span::styled("configured source branch (root)", Style::new().fg(GREEN))]));
            }
            None => {
                v.push(Line::from(vec![k("role"), Span::styled("origin unknown", Style::new().fg(AMBER))]));
                v.push(Line::from(vec![k(""), Span::styled("add your main branches with `track config`", Style::new().fg(DIM))]));
            }
        }
        v.push(Line::raw(""));
        v.push(Line::from(Span::styled(
            " enter: unique commits · d: diffstat vs parent · y: copy name",
            Style::new().fg(DIM),
        )));
        v
    }

    fn commits(&self) -> Vec<Line<'static>> {
        let Some(n) = self.lineage.nodes.get(self.selected) else { return vec![] };
        let (range, title) = match &n.edge {
            Some(e) => (
                format!("{}..{}", e.parent_full, n.branch.full),
                format!("on {} but not on {}", n.branch.name, e.parent),
            ),
            None => (n.branch.full.clone(), format!("latest on {}", n.branch.name)),
        };
        let list = self.repo.commits(&range, 300);
        let mut v = vec![
            Line::from(Span::styled(format!(" {} commit(s) {title}", list.len()), Style::new().fg(MUTED))),
            Line::raw(""),
        ];
        if list.is_empty() {
            v.push(Line::from(Span::styled(" nothing here yet", Style::new().fg(DIM))));
        }
        for c in list {
            v.push(Line::from(vec![
                Span::styled(format!(" {} ", c.short), Style::new().fg(depth(self.selected))),
                Span::styled(c.subject, Style::new().fg(TEXT)),
                Span::styled(format!("  {} {} {}", c.author, self.g.dot, ago(c.time)), Style::new().fg(DIM)),
            ]));
        }
        v
    }

    fn diffstat(&self, width: u16) -> Vec<Line<'static>> {
        let Some(n) = self.lineage.nodes.get(self.selected) else { return vec![] };
        let Some(e) = &n.edge else {
            return vec![Line::from(Span::styled(" the root has no parent to compare with", Style::new().fg(DIM)))];
        };
        let text = self.repo.diffstat(&e.parent_full, &n.branch.full, width as usize);
        let mut v = vec![
            Line::from(Span::styled(format!(" changes on {} since it left {}", n.branch.name, e.parent), Style::new().fg(MUTED))),
            Line::raw(""),
        ];
        if text.trim().is_empty() {
            v.push(Line::from(Span::styled(" no changes", Style::new().fg(DIM))));
        }
        for l in text.lines() {
            let mut spans = vec![];
            match l.split_once('|') {
                Some((file, bar)) => {
                    spans.push(Span::styled(format!("{file}|"), Style::new().fg(TEXT)));
                    for ch in bar.chars() {
                        let col = match ch {
                            '+' => GREEN,
                            '-' => RED,
                            _ => MUTED,
                        };
                        spans.push(Span::styled(ch.to_string(), Style::new().fg(col)));
                    }
                }
                None => spans.push(Span::styled(l.to_string(), Style::new().fg(MUTED))),
            }
            v.push(Line::from(spans));
        }
        v
    }
}
