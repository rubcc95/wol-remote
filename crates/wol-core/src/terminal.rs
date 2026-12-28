//! Emulador/buffer VT100 ligero para renderizar sesiones SSH en Rune.

use vt100::Parser;

pub struct TerminalScreen {
    parser: Parser,
    pub rows: u16,
    pub cols: u16,
}

impl TerminalScreen {
    pub fn new(rows: u16, cols: u16) -> Self {
        Self {
            parser: Parser::new(rows, cols, 500),
            rows,
            cols,
        }
    }

    pub fn process(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        self.rows = rows;
        self.cols = cols;
        self.parser.screen_mut().set_size(rows, cols);
    }

    pub fn lines(&self) -> Vec<String> {
        let screen = self.parser.screen();
        let mut out = Vec::with_capacity(self.rows as usize);
        for row in 0..self.rows {
            let mut line = String::with_capacity(self.cols as usize);
            for col in 0..self.cols {
                if let Some(cell) = screen.cell(row, col) {
                    let s = cell.contents();
                    if s.is_empty() {
                        line.push(' ');
                    } else {
                        line.push_str(&s);
                    }
                } else {
                    line.push(' ');
                }
            }
            out.push(line.trim_end().to_string());
        }
        out
    }

    pub fn cursor(&self) -> (u16, u16) {
        self.parser.screen().cursor_position()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ansi_output() {
        let mut term = TerminalScreen::new(10, 40);
        term.process(b"hola\r\n\x1b[32mmundo\x1b[0m");
        let lines = term.lines();
        assert_eq!(lines[0], "hola");
        assert_eq!(lines[1], "mundo");
    }
}
