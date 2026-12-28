//! Renderiza códigos QR en terminal usando caracteres de medio bloque Unicode/ANSI
//! (equivalente a `qrencode -t ANSIUTF8`, sin depender de binarios externos).

use anyhow::{Context, Result};
use qrcode::{Color, QrCode};

const QUIET_ZONE: usize = 2;

/// Devuelve un string con el QR listo para imprimir en terminal (negro sobre fondo blanco).
pub fn render_terminal_qr(data: &str) -> Result<String> {
    let code = QrCode::new(data.as_bytes()).context("no se pudo generar el código QR")?;
    let width = code.width();
    let colors = code.to_colors();

    let is_dark = |x: isize, y: isize| -> bool {
        if x < 0 || y < 0 || x >= width as isize || y >= width as isize {
            return false;
        }
        colors[y as usize * width + x as usize] == Color::Dark
    };

    let qz = QUIET_ZONE as isize;
    let total = width + QUIET_ZONE * 2;
    let mut out = String::new();

    let mut row = 0;
    while row < total {
        let y_top = row as isize - qz;
        let y_bot = row as isize + 1 - qz;
        out.push_str("\x1b[30;47m");
        for col in 0..total {
            let x = col as isize - qz;
            let top = is_dark(x, y_top);
            let bot = if row + 1 < total {
                is_dark(x, y_bot)
            } else {
                false
            };
            let ch = match (top, bot) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            };
            out.push(ch);
        }
        out.push_str("\x1b[0m\n");
        row += 2;
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_non_empty_ansi_qr() {
        let qr = render_terminal_qr("https://rubcc95.github.io/wol-remote/#invitar=test123").unwrap();
        assert!(qr.contains('█') || qr.contains('▀') || qr.contains('▄'));
        assert!(qr.contains("\x1b[30;47m"));
        assert!(qr.contains("\x1b[0m\n"));
    }
}
