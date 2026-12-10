pub mod config_panel;
pub mod graph;
pub mod plain;
pub mod theme;

/// The symbols of an off-screen frame, one line per row, trailing spaces trimmed.
pub fn buffer_to_string(buf: &ratatui::buffer::Buffer) -> String {
    let mut out = String::new();
    for y in 0..buf.area.height {
        let line: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol().to_string()).collect();
        out += line.trim_end();
        out.push('\n');
    }
    out
}
