use crate::config::GlyphSet;
use crate::model::Confidence;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType};

/// One colour per depth of the lineage, cycling.
pub const DEPTH: [Color; 6] = [
    Color::Rgb(122, 162, 247), // blue
    Color::Rgb(187, 154, 247), // violet
    Color::Rgb(125, 207, 255), // cyan
    Color::Rgb(158, 206, 106), // green
    Color::Rgb(224, 175, 104), // amber
    Color::Rgb(247, 118, 142), // rose
];

pub const TEXT: Color = Color::Rgb(192, 202, 245);
pub const MUTED: Color = Color::Rgb(140, 150, 196);
pub const DIM: Color = Color::Rgb(86, 95, 137);
pub const BORDER: Color = Color::Rgb(59, 66, 97);
pub const SEL_BG: Color = Color::Rgb(41, 46, 66);
pub const INK: Color = Color::Rgb(22, 22, 30);
pub const BLUE: Color = DEPTH[0];
pub const CYAN: Color = DEPTH[2];
pub const GREEN: Color = DEPTH[3];
pub const AMBER: Color = DEPTH[4];
pub const RED: Color = DEPTH[5];

pub fn depth(i: usize) -> Color {
    DEPTH[i % DEPTH.len()]
}

#[derive(Clone, Copy)]
pub struct Glyphs {
    pub node: &'static str,
    pub target: &'static str,
    pub rail: &'static str,
    pub rail_dashed: &'static str,
    pub curve: &'static str,
    pub curve_dashed: &'static str,
    pub fork: &'static str,
    pub up: &'static str,
    pub down: &'static str,
    pub worktree: &'static str,
    pub recorded: &'static str,
    pub mr: &'static str,
    pub inferred: &'static str,
    pub ambiguous: &'static str,
    pub branch: &'static str,
    pub warn: &'static str,
    pub on: &'static str,
    pub pattern: &'static str,
    pub off: &'static str,
    pub dot: &'static str,
    pub cursor: &'static str,
}

pub fn glyphs(set: GlyphSet) -> Glyphs {
    let unicode = Glyphs {
        node: "◉",
        target: "◆",
        rail: "│",
        rail_dashed: "┆",
        curve: "╰─╮",
        curve_dashed: "╰┄╮",
        fork: "⑂",
        up: "↑",
        down: "↓",
        worktree: "⌂",
        recorded: "✔",
        mr: "◇",
        inferred: "~",
        ambiguous: "?",
        branch: "⎇",
        warn: "⚠",
        on: "[✔]",
        pattern: "[~]",
        off: "[ ]",
        dot: "·",
        cursor: "▌",
    };
    match set {
        GlyphSet::Unicode => unicode,
        GlyphSet::Nerd => Glyphs {
            branch: "\u{e725}",
            fork: "\u{f402}",
            worktree: "\u{f07b}",
            recorded: "\u{f00c}",
            mr: "\u{f407}",
            warn: "\u{f071}",
            ..unicode
        },
        GlyphSet::Ascii => Glyphs {
            node: "o",
            target: "@",
            rail: "|",
            rail_dashed: ":",
            curve: "`-.",
            curve_dashed: "`..",
            fork: "Y",
            up: "+",
            down: "-",
            worktree: "wt:",
            recorded: "ok",
            mr: "MR",
            inferred: "~",
            ambiguous: "?",
            branch: "*",
            warn: "!",
            on: "[x]",
            pattern: "[~]",
            off: "[ ]",
            dot: "-",
            cursor: ">",
        },
    }
}

/// (glyph, label, colour) for a confidence level.
pub fn confidence(c: Confidence, g: &Glyphs) -> (&'static str, &'static str, Color) {
    match c {
        Confidence::Note | Confidence::Reflog => (g.recorded, c.label(), GREEN),
        Confidence::MergeRequest => (g.mr, c.label(), CYAN),
        Confidence::Inferred => (g.inferred, c.label(), AMBER),
        Confidence::Ambiguous => (g.ambiguous, c.label(), RED),
    }
}

pub fn pill(text: impl Into<String>, bg: Color) -> Span<'static> {
    Span::styled(
        format!(" {} ", text.into()),
        Style::new().fg(INK).bg(bg).add_modifier(Modifier::BOLD),
    )
}

/// Rounded panel with a coloured title; brighter border when focused.
pub fn panel(title: impl Into<String>, accent: Color, focused: bool) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(if focused { accent } else { BORDER }))
        .title(Line::from(vec![
            Span::raw(" "),
            Span::styled(title.into(), Style::new().fg(accent).add_modifier(Modifier::BOLD)),
            Span::raw(" "),
        ]))
}
