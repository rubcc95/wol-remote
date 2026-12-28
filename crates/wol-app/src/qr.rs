//! Generación y guardado de códigos QR en memoria y en disco (PNG).

use anyhow::{Context, Result};
use qrcode::{Color, QrCode};
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;

/// Genera la matriz booleana del código QR (`true` = módulo oscuro).
pub fn build_qr_matrix(data: &str) -> Result<Vec<Vec<bool>>> {
    let code = QrCode::new(data.as_bytes()).context("no se pudo generar el código QR")?;
    let width = code.width();
    let colors = code.to_colors();
    let mut rows = Vec::with_capacity(width);
    for y in 0..width {
        let mut row = Vec::with_capacity(width);
        for x in 0..width {
            row.push(colors[y * width + x] == Color::Dark);
        }
        rows.push(row);
    }
    Ok(rows)
}

/// Guarda el código QR como imagen PNG con zona tranquila de 4 módulos.
pub fn save_qr_png(data: &str, filename: &str) -> Result<PathBuf> {
    let matrix = build_qr_matrix(data)?;
    let n = matrix.len();
    let quiet = 4usize;
    let scale = 8usize;
    let side = (n + quiet * 2) * scale;
    let mut pixels = vec![255u8; side * side];

    for (y, row) in matrix.iter().enumerate() {
        for (x, &dark) in row.iter().enumerate() {
            if !dark {
                continue;
            }
            let py0 = (y + quiet) * scale;
            let px0 = (x + quiet) * scale;
            for dy in 0..scale {
                let row_off = (py0 + dy) * side + px0;
                for dx in 0..scale {
                    pixels[row_off + dx] = 0u8;
                }
            }
        }
    }

    let dir = default_save_dir();
    std::fs::create_dir_all(&dir).with_context(|| format!("creando {}", dir.display()))?;
    let path = dir.join(filename);
    let file = File::create(&path).with_context(|| format!("creando {}", path.display()))?;
    let writer = BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, side as u32, side as u32);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    let mut png_writer = encoder
        .write_header()
        .context("escribiendo cabecera PNG del QR")?;
    png_writer
        .write_image_data(&pixels)
        .context("escribiendo datos PNG del QR")?;
    Ok(path)
}

fn default_save_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    if let Some(h) = home {
        let downloads = h.join("Downloads");
        if downloads.is_dir() {
            return downloads;
        }
        let descargas = h.join("Descargas");
        if descargas.is_dir() {
            return descargas;
        }
        let desktop = h.join("Desktop");
        if desktop.is_dir() {
            return desktop;
        }
        let escritorio = h.join("Escritorio");
        if escritorio.is_dir() {
            return escritorio;
        }
        return h;
    }
    wol_core::AppConfig::default_path()
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}
