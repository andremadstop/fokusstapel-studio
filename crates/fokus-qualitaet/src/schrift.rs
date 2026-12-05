//! Winzige 5×7-Pixelschrift für Spaltenbeschriftungen im Seitenvergleich.
//! Nur Großbuchstaben, Ziffern und wenige Zeichen; Kleinbuchstaben werden
//! großgeschrieben, Umlaute als Grundbuchstabe, Unbekanntes als Leerzeichen.
use image::{Rgb, RgbImage};

fn glyphe(c: char) -> [u8; 7] {
    match c {
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 15],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [7, 2, 2, 2, 2, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 17, 25, 21, 19, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 10, 4, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [31, 2, 4, 2, 1, 17, 14],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 30, 1, 1, 17, 14],
        '6' => [6, 8, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 2, 12],
        '-' => [0, 0, 0, 31, 0, 0, 0],
        '.' => [0, 0, 0, 0, 0, 12, 12],
        ':' => [0, 12, 12, 0, 12, 12, 0],
        '/' => [0, 1, 2, 4, 8, 16, 0],
        '%' => [24, 25, 2, 4, 8, 19, 3],
        _ => [0; 7],
    }
}

fn grund(c: char) -> char {
    match c {
        'ä' | 'Ä' => 'A',
        'ö' | 'Ö' => 'O',
        'ü' | 'Ü' => 'U',
        'ß' => 'S',
        _ => c.to_ascii_uppercase(),
    }
}

/// Breite eines Texts in Pixeln bei Vergrößerung `s`.
pub fn breite(text: &str, s: u32) -> u32 {
    text.chars().count() as u32 * 6 * s
}

/// Schreibt `text` ab `(x, y)`; Pixel außerhalb werden ignoriert.
pub fn schreiben(bild: &mut RgbImage, x: u32, y: u32, text: &str, s: u32, farbe: Rgb<u8>) {
    for (n, c) in text.chars().enumerate() {
        let g = glyphe(grund(c));
        for (zeile, bits) in g.iter().enumerate() {
            for spalte in 0..5u32 {
                if bits & (16 >> spalte) == 0 {
                    continue;
                }
                for dy in 0..s {
                    for dx in 0..s {
                        let px = x + (n as u32 * 6 + spalte) * s + dx;
                        let py = y + zeile as u32 * s + dy;
                        if px < bild.width() && py < bild.height() {
                            bild.put_pixel(px, py, farbe);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schreibt_sichtbare_pixel_und_bleibt_im_bild() {
        let mut b = RgbImage::new(40, 10);
        schreiben(&mut b, 1, 1, "zä-9", 1, Rgb([255, 255, 255]));
        assert!(b.pixels().any(|p| p[0] == 255));
        schreiben(&mut b, 38, 8, "WWW", 3, Rgb([255, 0, 0]));
        assert_eq!(breite("abc", 2), 36);
    }
}
