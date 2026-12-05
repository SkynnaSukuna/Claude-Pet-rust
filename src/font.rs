//! A tiny pixel font for the pet's speech bubbles: five rows high, one to
//! five columns wide.

pub const ROWS: usize = 5;

/// Width and rows of a character; in each row the lowest bit is the
/// rightmost column. Unknown characters come out as a blank.
pub fn glyph(ch: u8) -> (usize, [u8; ROWS]) {
    match ch {
        b'0' => (3, [0b111, 0b101, 0b101, 0b101, 0b111]),
        b'1' => (3, [0b010, 0b110, 0b010, 0b010, 0b111]),
        b'2' => (3, [0b111, 0b001, 0b111, 0b100, 0b111]),
        b'3' => (3, [0b111, 0b001, 0b111, 0b001, 0b111]),
        b'4' => (3, [0b101, 0b101, 0b111, 0b001, 0b001]),
        b'5' => (3, [0b111, 0b100, 0b111, 0b001, 0b111]),
        b'6' => (3, [0b111, 0b100, 0b111, 0b101, 0b111]),
        b'7' => (3, [0b111, 0b001, 0b001, 0b010, 0b010]),
        b'8' => (3, [0b111, 0b101, 0b111, 0b101, 0b111]),
        b'9' => (3, [0b111, 0b101, 0b111, 0b001, 0b111]),
        b'a' => (3, [0b000, 0b011, 0b101, 0b101, 0b011]),
        b'b' => (3, [0b100, 0b100, 0b110, 0b101, 0b110]),
        b'c' => (3, [0b000, 0b011, 0b100, 0b100, 0b011]),
        b'd' => (3, [0b001, 0b001, 0b011, 0b101, 0b011]),
        b'e' => (3, [0b000, 0b010, 0b101, 0b110, 0b011]),
        b'h' => (3, [0b100, 0b100, 0b110, 0b101, 0b101]),
        b'i' => (1, [0b1, 0b0, 0b1, 0b1, 0b1]),
        b'm' => (5, [0b00000, 0b11010, 0b10101, 0b10101, 0b10101]),
        b'o' => (3, [0b000, 0b010, 0b101, 0b101, 0b010]),
        b'p' => (3, [0b110, 0b101, 0b110, 0b100, 0b100]),
        b't' => (3, [0b010, 0b111, 0b010, 0b010, 0b011]),
        b'r' => (3, [0b000, 0b101, 0b110, 0b100, 0b100]),
        b'u' => (3, [0b000, 0b101, 0b101, 0b101, 0b011]),
        b'y' => (3, [0b101, 0b101, 0b011, 0b001, 0b110]),
        b'z' => (3, [0b000, 0b111, 0b001, 0b010, 0b111]),
        b'!' => (1, [0b1, 0b1, 0b1, 0b0, 0b1]),
        b'?' => (3, [0b110, 0b001, 0b010, 0b000, 0b010]),
        b'.' => (1, [0b0, 0b0, 0b0, 0b0, 0b1]),
        b':' => (1, [0b0, 0b1, 0b0, 0b1, 0b0]),
        _ => (2, [0; ROWS]),
    }
}

/// Columns a text takes, with one empty column between characters.
pub fn width(text: &[u8]) -> usize {
    let letters: usize = text.iter().map(|&ch| glyph(ch).0).sum();
    letters + text.len().saturating_sub(1)
}

/// Call `put(column, row)` for every lit pixel of the text.
pub fn draw(text: &[u8], mut put: impl FnMut(usize, usize)) {
    let mut left = 0;
    for &ch in text {
        let (wide, rows) = glyph(ch);
        for (row, bits) in rows.iter().enumerate() {
            for col in 0..wide {
                if bits >> (wide - 1 - col) & 1 == 1 {
                    put(left + col, row);
                }
            }
        }
        left += wide + 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_width_counts_the_gaps() {
        assert_eq!(width(b""), 0);
        assert_eq!(width(b"hi!"), 3 + 1 + 1 + 1 + 1);
        assert_eq!(width(b"12:00"), 17);
    }

    #[test]
    fn every_used_character_has_pixels_inside_its_width() {
        for &ch in b"0123456789abcdehimprtuyz!?.:" {
            let (wide, rows) = glyph(ch);
            assert!(rows.iter().any(|&bits| bits != 0), "{}", ch as char);
            assert!(
                rows.iter().all(|&bits| (bits as usize) < 1 << wide),
                "{}",
                ch as char
            );
        }
        let mut lit = 0;
        draw(b"hi!", |x, y| {
            assert!(x < width(b"hi!") && y < ROWS);
            lit += 1;
        });
        assert!(lit > 10);
    }
}
