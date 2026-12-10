//! `track config`: choose and order the source branches, per repository or globally.

use crate::config::{Config, RepoConfig, SourceSet};
use crate::git::Repo;
use crate::lineage::{self, Options};
use crate::model::BranchRef;
use crate::ui::graph::lineage_lines;
use crate::ui::theme::{self, *};
use crate::util::fuzzy_match;
use anyhow::Result;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Alignment, Constraint, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, List, ListItem, ListState, Paragraph};
use ratatui::{DefaultTerminal, Frame};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
enum Scope {
    Repo,
    Global,
}

#[derive(Clone, Copy, PartialEq)]
enum Focus {
    Branches,
    Sources,
}

#[derive(Clone, Copy, PartialEq)]
enum Input {
    None,
    Filter,
    Pattern,
}

/// Standalone: owns the terminal. Returns true if the config was saved.
pub fn run(repo: &Repo, cfg: &mut Config) -> Result<bool> {
    let mut term = ratatui::init();
    let res = run_in(&mut term, repo, cfg);
    ratatui::restore();
    res
}

/// Inside an existing full-screen session (opened from the graph view with `c`).
pub fn run_in(term: &mut DefaultTerminal, repo: &Repo, cfg: &mut Config) -> Result<bool> {
    let mut app = ConfigApp::new(repo, cfg.clone());
    app.event_loop(term)?;
    match app.saved.take() {
        Some(saved) => {
            *cfg = saved;
            Ok(true)
        }
        None => Ok(false),
    }
}

struct ConfigApp<'a> {
    repo: &'a Repo,
    cfg: Config,
    key: String,
    scope: Scope,
    global: Vec<String>,
    local: Vec<String>,
    /// This repo has its own list (otherwise it follows the global defaults).
    local_custom: bool,
    branches: Vec<String>,
    filter: String,
    input: Input,
    buf: String,
    focus: Focus,
    bsel: usize,
    ssel: usize,
    dirty: bool,
    saved: Option<Config>,
    confirm_quit: bool,
    msg: Option<(String, Instant, Color)>,
    preview: Vec<Line<'static>>,
    preview_due: Option<Instant>,
    preview_target: Option<BranchRef>,
    g: Glyphs,
}

impl<'a> ConfigApp<'a> {
    fn new(repo: &'a Repo, cfg: Config) -> Self {
        let key = repo.key();
        let global = cfg.default_sources.clone();
        let custom = cfg.repos.get(&key).map(|r| r.sources.clone()).filter(|s| !s.is_empty());
        let local_custom = custom.is_some();
        let local = custom.unwrap_or_else(|| global.clone());
        let branches = repo.branches().into_iter().map(|b| b.name).collect();
        let preview_target = repo.current_branch().and_then(|b| repo.find_branch(&b));
        Self {
            g: theme::glyphs(cfg.ui.glyphs),
            repo,
            cfg,
            key,
            scope: Scope::Repo,
            global,
            local,
            local_custom,
            branches,
            filter: String::new(),
            input: Input::None,
            buf: String::new(),
            focus: Focus::Branches,
            bsel: 0,
            ssel: 0,
            dirty: false,
            saved: None,
            confirm_quit: false,
            msg: None,
            preview: vec![],
            preview_due: Some(Instant::now()),
            preview_target,
        }
    }

    fn sources(&self) -> &Vec<String> {
        match self.scope {
            Scope::Repo => &self.local,
            Scope::Global => &self.global,
        }
    }

    fn edit(&mut self, f: impl FnOnce(&mut Vec<String>)) {
        match self.scope {
            Scope::Repo => {
                f(&mut self.local);
                self.local_custom = true;
            }
            Scope::Global => {
                f(&mut self.global);
                if !self.local_custom {
                    self.local = self.global.clone();
                }
            }
        }
        self.dirty = true;
        self.confirm_quit = false;
        self.preview_due = Some(Instant::now() + Duration::from_millis(250));
    }

    fn visible(&self) -> Vec<String> {
        self.branches
            .iter()
            .filter(|b| self.filter.is_empty() || fuzzy_match(&self.filter, b))
            .cloned()
            .collect()
    }

    fn flash(&mut self, msg: impl Into<String>, color: Color) {
        self.msg = Some((msg.into(), Instant::now(), color));
    }

    fn save(&mut self) {
        self.cfg.default_sources = self.global.clone();
        if self.local_custom {
            self.cfg.repos.insert(self.key.clone(), RepoConfig { sources: self.local.clone() });
        } else {
            self.cfg.repos.remove(&self.key);
        }
        match self.cfg.save() {
            Ok(path) => {
                self.dirty = false;
                self.confirm_quit = false;
                self.saved = Some(self.cfg.clone());
                self.flash(format!("saved to {}", path.display()), GREEN);
            }
            Err(e) => self.flash(format!("could not save: {e}"), RED),
        }
    }

    fn refresh_preview(&mut self) {
        let Some(target) = &self.preview_target else {
            self.preview = vec![Line::from(Span::styled(
                "  HEAD is detached: nothing to preview",
                Style::new().fg(DIM),
            ))];
            return;
        };
        let opts = Options {
            sources: SourceSet::new(self.local.clone()),
            provider: None,
            offline: true,
            max_depth: 16,
        };
        self.preview = match lineage::build(self.repo, target, &opts) {
            Ok(lin) => {
                let mut lines = vec![Line::raw("")];
                lines.extend(lineage_lines(&lin, &self.g, usize::MAX, None).0);
                lines
            }
            Err(e) => vec![Line::from(Span::styled(format!("  {e}"), Style::new().fg(RED)))],
        };
    }

    fn event_loop(&mut self, term: &mut DefaultTerminal) -> Result<()> {
        loop {
            term.draw(|f| self.draw(f))?;
            if let Some(due) = self.preview_due {
                if Instant::now() >= due {
                    self.refresh_preview();
                    self.preview_due = None;
                    continue;
                }
            }
            let timeout = self
                .preview_due
                .map(|d| d.saturating_duration_since(Instant::now()))
                .unwrap_or(Duration::from_millis(500))
                .max(Duration::from_millis(16));
            if !event::poll(timeout)? {
                continue;
            }
            if let Event::Key(k) = event::read()? {
                if k.kind == KeyEventKind::Press && self.on_key(k) {
                    return Ok(());
                }
            }
        }
    }

    /// Returns true to close the panel.
    fn on_key(&mut self, k: KeyEvent) -> bool {
        if self.input != Input::None {
            self.on_input_key(k.code);
            return false;
        }
        let visible_len = self.visible().len();
        let src_len = self.sources().len();
        match k.code {
            KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => return true,
            KeyCode::Char('q') | KeyCode::Esc => {
                if self.dirty && !self.confirm_quit {
                    self.confirm_quit = true;
                    self.flash("unsaved changes: press q again to discard, or s to save", AMBER);
                } else {
                    return true;
                }
            }
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Left | KeyCode::Right | KeyCode::Char('h') | KeyCode::Char('l') => {
                self.focus = if self.focus == Focus::Branches { Focus::Sources } else { Focus::Branches };
            }
            KeyCode::Char('j') | KeyCode::Down => match self.focus {
                Focus::Branches => self.bsel = (self.bsel + 1).min(visible_len.saturating_sub(1)),
                Focus::Sources => self.ssel = (self.ssel + 1).min(src_len.saturating_sub(1)),
            },
            KeyCode::Char('k') | KeyCode::Up => match self.focus {
                Focus::Branches => self.bsel = self.bsel.saturating_sub(1),
                Focus::Sources => self.ssel = self.ssel.saturating_sub(1),
            },
            KeyCode::Char('J') if self.focus == Focus::Sources => {
                let i = self.ssel;
                if i + 1 < src_len {
                    self.edit(|s| s.swap(i, i + 1));
                    self.ssel += 1;
                }
            }
            KeyCode::Char('K') if self.focus == Focus::Sources => {
                let i = self.ssel;
                if i > 0 && i < src_len {
                    self.edit(|s| s.swap(i, i - 1));
                    self.ssel -= 1;
                }
            }
            KeyCode::Char(' ') | KeyCode::Enter if self.focus == Focus::Branches => {
                if let Some(name) = self.visible().get(self.bsel).cloned() {
                    if self.sources().contains(&name) {
                        self.edit(|s| s.retain(|x| x != &name));
                    } else {
                        self.edit(|s| s.push(name));
                    }
                }
            }
            KeyCode::Char('x') | KeyCode::Delete | KeyCode::Backspace if self.focus == Focus::Sources => {
                let i = self.ssel;
                if i < src_len {
                    self.edit(|s| {
                        s.remove(i);
                    });
                    self.ssel = self.ssel.min(src_len.saturating_sub(2));
                }
            }
            KeyCode::Char('/') => {
                self.input = Input::Filter;
                self.focus = Focus::Branches;
            }
            KeyCode::Char('p') => {
                self.input = Input::Pattern;
                self.buf.clear();
            }
            KeyCode::Char('g') => {
                self.scope = if self.scope == Scope::Repo { Scope::Global } else { Scope::Repo };
                self.ssel = 0;
            }
            KeyCode::Char('u') if self.scope == Scope::Repo && self.local_custom => {
                self.local = self.global.clone();
                self.local_custom = false;
                self.dirty = true;
                self.preview_due = Some(Instant::now());
                self.flash("this repo now follows the global defaults", CYAN);
            }
            KeyCode::Char('s') => self.save(),
            _ => {}
        }
        false
    }

    fn on_input_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Esc => {
                if self.input == Input::Filter {
                    self.filter.clear();
                }
                self.input = Input::None;
                self.buf.clear();
            }
            KeyCode::Enter => {
                if self.input == Input::Pattern {
                    let p = self.buf.trim().to_string();
                    if !p.is_empty() && !self.sources().contains(&p) {
                        self.edit(|s| s.push(p));
                    }
                }
                self.input = Input::None;
                self.buf.clear();
            }
            KeyCode::Backspace => {
                if self.input == Input::Filter {
                    self.filter.pop();
                    self.bsel = 0;
                } else {
                    self.buf.pop();
                }
            }
            KeyCode::Char(c) => {
                if self.input == Input::Filter {
                    self.filter.push(c);
                    self.bsel = 0;
                } else {
                    self.buf.push(c);
                }
            }
            _ => {}
        }
    }

    fn draw(&mut self, f: &mut Frame) {
        let [header, body, footer] =
            Layout::vertical([Constraint::Length(3), Constraint::Min(8), Constraint::Length(1)]).areas(f.area());

        // Header: title and scope tabs.
        let block = Block::bordered().border_type(BorderType::Rounded).border_style(Style::new().fg(BORDER));
        let inner = block.inner(header);
        f.render_widget(block, header);
        let tab = |label: &str, on: bool| {
            if on {
                pill(label, CYAN)
            } else {
                Span::styled(format!(" {label} "), Style::new().fg(DIM))
            }
        };
        let left = Line::from(vec![
            pill(format!("{} track config", self.g.branch), BLUE),
            Span::raw("   "),
            tab(&format!("this repo: {}", self.repo.repo_name()), self.scope == Scope::Repo),
            Span::raw(" "),
            tab("global defaults", self.scope == Scope::Global),
            Span::styled("   g switch", Style::new().fg(DIM)),
        ]);
        f.render_widget(Paragraph::new(left), inner);
        let state = if self.dirty {
            Span::styled("● unsaved ", Style::new().fg(AMBER))
        } else {
            Span::styled("saved ", Style::new().fg(DIM))
        };
        f.render_widget(Paragraph::new(Line::from(state)).alignment(Alignment::Right), inner);

        let [left_area, right_area] =
            Layout::horizontal([Constraint::Percentage(42), Constraint::Percentage(58)]).areas(body);
        let [src_area, prev_area] =
            Layout::vertical([Constraint::Percentage(42), Constraint::Min(6)]).areas(right_area);

        // Branch list.
        let visible = self.visible();
        self.bsel = self.bsel.min(visible.len().saturating_sub(1));
        let set = SourceSet::new(self.sources().clone());
        let items: Vec<ListItem> = visible
            .iter()
            .map(|name| {
                let exact = self.sources().contains(name);
                let short = self.repo.find_branch(name).map(|b| b.short().to_string()).unwrap_or_default();
                let (mark, col) = if exact {
                    (self.g.on, GREEN)
                } else if set.priority_of_name(name, &short).is_some() {
                    (self.g.pattern, CYAN)
                } else {
                    (self.g.off, DIM)
                };
                let remote = name.contains('/') && self.repo.find_branch(name).is_some_and(|b| b.is_remote());
                let style = if remote {
                    Style::new().fg(MUTED).add_modifier(Modifier::ITALIC)
                } else {
                    Style::new().fg(TEXT)
                };
                ListItem::new(Line::from(vec![
                    Span::styled(mark, Style::new().fg(col)),
                    Span::raw(" "),
                    Span::styled(name.clone(), style),
                ]))
            })
            .collect();
        let mut title = format!("branches · {}", visible.len());
        if !self.filter.is_empty() {
            title += &format!(" · /{}", self.filter);
        }
        let cursor = format!("{} ", self.g.cursor);
        let list = List::new(items)
            .block(panel(title, BLUE, self.focus == Focus::Branches))
            .highlight_style(Style::new().bg(SEL_BG).add_modifier(Modifier::BOLD))
            .highlight_symbol(&cursor);
        let mut st = ListState::default().with_selected((!visible.is_empty()).then_some(self.bsel));
        f.render_stateful_widget(list, left_area, &mut st);

        // Source list.
        let sources = self.sources().clone();
        self.ssel = self.ssel.min(sources.len().saturating_sub(1));
        let src_items: Vec<ListItem> = if sources.is_empty() {
            vec![ListItem::new(Span::styled(
                "  none yet: press space on a branch, or p for a pattern",
                Style::new().fg(DIM),
            ))]
        } else {
            sources
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let mut spans = vec![
                        Span::styled(format!("{:>2}. ", i + 1), Style::new().fg(DIM)),
                        Span::styled(s.clone(), Style::new().fg(depth(i)).add_modifier(Modifier::BOLD)),
                    ];
                    if s.contains('*') || s.contains('?') {
                        spans.push(Span::styled("  pattern", Style::new().fg(DIM)));
                    }
                    ListItem::new(Line::from(spans))
                })
                .collect()
        };
        let src_title = match self.scope {
            Scope::Repo if self.local_custom => "sources · this repo".to_string(),
            Scope::Repo => "sources · this repo (following global defaults)".to_string(),
            Scope::Global => "sources · global defaults".to_string(),
        };
        let focused = self.focus == Focus::Sources;
        let src_list = List::new(src_items)
            .block(panel(src_title, GREEN, focused).title_bottom(
                Line::from(Span::styled(" first = highest priority ", Style::new().fg(DIM))).right_aligned(),
            ))
            .highlight_style(if focused { Style::new().bg(SEL_BG) } else { Style::new() })
            .highlight_symbol(if focused { cursor.as_str() } else { "  " });
        let mut sst = ListState::default().with_selected((!sources.is_empty()).then_some(self.ssel));
        f.render_stateful_widget(src_list, src_area, &mut sst);

        // Live preview of the current branch.
        let ptitle = match &self.preview_target {
            Some(t) => format!("preview · {}", t.name),
            None => "preview".into(),
        };
        let pblock = panel(ptitle, CYAN, false).title_bottom(
            Line::from(Span::styled(" this repo's sources, offline ", Style::new().fg(DIM))).right_aligned(),
        );
        f.render_widget(Paragraph::new(self.preview.clone()).block(pblock), prev_area);

        // Footer: input prompt, message or key hints.
        let footer_line = match self.input {
            Input::Filter => Line::from(vec![
                Span::styled(" filter ", Style::new().fg(INK).bg(BLUE)),
                Span::styled(format!(" {}▏", self.filter), Style::new().fg(TEXT)),
                Span::styled("   enter keep · esc clear", Style::new().fg(DIM)),
            ]),
            Input::Pattern => Line::from(vec![
                Span::styled(" pattern ", Style::new().fg(INK).bg(GREEN)),
                Span::styled(format!(" {}▏", self.buf), Style::new().fg(TEXT)),
                Span::styled("   e.g. release/*   enter add · esc cancel", Style::new().fg(DIM)),
            ]),
            Input::None => match &self.msg {
                Some((m, at, col)) if at.elapsed() < Duration::from_secs(4) => {
                    Line::from(vec![Span::raw(" "), pill(m.clone(), *col)])
                }
                _ => hints(self.focus),
            },
        };
        f.render_widget(Paragraph::new(footer_line), footer);
    }
}

fn hints(focus: Focus) -> Line<'static> {
    let keys: &[(&str, &str)] = match focus {
        Focus::Branches => &[
            ("space", "toggle"),
            ("/", "filter"),
            ("p", "pattern"),
            ("tab", "sources"),
            ("g", "scope"),
            ("s", "save"),
            ("q", "quit"),
        ],
        Focus::Sources => &[
            ("J/K", "reorder"),
            ("x", "remove"),
            ("p", "pattern"),
            ("u", "use global"),
            ("tab", "branches"),
            ("s", "save"),
            ("q", "quit"),
        ],
    };
    let mut spans = vec![Span::raw(" ")];
    for (k, d) in keys {
        spans.push(Span::styled(format!(" {k} "), Style::new().fg(INK).bg(MUTED)));
        spans.push(Span::styled(format!(" {d}  "), Style::new().fg(DIM)));
    }
    Line::from(spans)
}

/// Render one frame off-screen (for tests). `keys`: ' ' toggles the selected branch, 'j'/'k' move,
/// '\t' is tab and '\n' is enter.
pub fn render_to_string(repo: &Repo, cfg: Config, width: u16, height: u16, keys: &str) -> Result<String> {
    Ok(crate::ui::buffer_to_string(&render_buffer(repo, cfg, width, height, keys)?))
}

/// Like [`render_to_string`], but keeps colours and styles (used to make the README screenshots).
pub fn render_buffer(repo: &Repo, cfg: Config, width: u16, height: u16, keys: &str) -> Result<ratatui::buffer::Buffer> {
    use ratatui::backend::TestBackend;
    let mut app = ConfigApp::new(repo, cfg);
    for ch in keys.chars() {
        let code = match ch {
            '\t' => KeyCode::Tab,
            '\n' => KeyCode::Enter,
            c => KeyCode::Char(c),
        };
        app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
    }
    app.refresh_preview();
    let mut term = ratatui::Terminal::new(TestBackend::new(width, height))?;
    term.draw(|f| app.draw(f))?;
    Ok(term.backend().buffer().clone())
}
