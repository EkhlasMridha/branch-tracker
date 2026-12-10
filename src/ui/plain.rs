//! Non-interactive output: the same graph, as plain text (optionally with ANSI colours).

use crate::model::Lineage;
use crate::ui::graph::lineage_lines;
use crate::ui::theme::{self, Glyphs};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;

pub fn render(lin: &Lineage, g: &Glyphs, color: bool) -> String {
    let mut out = String::new();
    let head = format!("{} {}  {}  target {}", g.branch, lin.repo, g.dot, lin.target);
    out += &paint(&head, Style::new().fg(theme::MUTED), color);
    out += "\n\n";
    let (lines, _) = lineage_lines(lin, g, usize::MAX, None);
    for l in &lines {
        out += &line_to_text(l, color);
        out.push('\n');
    }
    let edges: Vec<_> = lin.nodes.iter().filter_map(|n| n.edge.as_ref().map(|e| (n, e))).collect();
    if !edges.is_empty() {
        out.push('\n');
        for (n, e) in edges {
            let mut s = format!("  {} <- {}: {}", n.branch.name, e.parent, e.detail);
            if !e.alternatives.is_empty() {
                s += &format!(" (or {})", e.alternatives.join(", "));
            }
            out += &paint(&s, Style::new().fg(theme::DIM), color);
            out.push('\n');
        }
    }
    out
}

fn line_to_text(line: &Line, color: bool) -> String {
    let mut s = String::new();
    for span in &line.spans {
        s += &paint(&span.content, line.style.patch(span.style), color);
    }
    s.trim_end().to_string()
}

fn paint(text: &str, style: Style, color: bool) -> String {
    if !color {
        return text.to_string();
    }
    let mut codes: Vec<String> = vec![];
    if style.add_modifier.contains(Modifier::BOLD) {
        codes.push("1".into());
    }
    if style.add_modifier.contains(Modifier::ITALIC) {
        codes.push("3".into());
    }
    if let Some(c) = style.fg.and_then(|c| rgb(c, 38)) {
        codes.push(c);
    }
    if let Some(c) = style.bg.and_then(|c| rgb(c, 48)) {
        codes.push(c);
    }
    if codes.is_empty() {
        text.to_string()
    } else {
        format!("\x1b[{}m{text}\x1b[0m", codes.join(";"))
    }
}

fn rgb(c: Color, base: u8) -> Option<String> {
    match c {
        Color::Rgb(r, g, b) => Some(format!("{base};2;{r};{g};{b}")),
        Color::Black => Some(format!("{}", base - 8)),
        _ => None,
    }
}
