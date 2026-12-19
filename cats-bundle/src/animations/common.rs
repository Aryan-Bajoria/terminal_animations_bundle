use anim_core::{Rgb, Surface};

/// Deterministic xorshift64 pseudo-random number generator for time-driven catch-up sims.
#[derive(Clone, Debug)]
pub struct SeededRng(u64);

impl SeededRng {
    /// Creates a new deterministic generator from a 64-bit seed.
    pub fn new(seed: u64) -> Self {
        let mixed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        Self(if mixed == 0 {
            0xCAFE_BABE_DEAD_BEEF
        } else {
            mixed
        })
    }

    /// Generates the next 64-bit unsigned integer.
    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// Generates a uniform floating-point value in `[0.0, 1.0)`.
    #[inline]
    pub fn next_f64(&mut self) -> f64 {
        let bits = self.next_u64() >> 11;
        (bits as f64) * (1.0 / ((1u64 << 53) as f64))
    }

    /// Generates a uniform floating-point value in `[lo, hi)`.
    #[inline]
    pub fn gen_range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next_f64()
    }
}

/// Draws a single line of character art with transparent spaces (`' '` leaves underlying cells untouched).
#[inline]
pub fn draw_art_line(surf: &mut Surface, x: i32, y: i32, line: &str, fg: Rgb, attrs: u8) {
    if y < 0 || (y as usize) >= surf.rows {
        return;
    }
    for (i, ch) in line.chars().enumerate() {
        if ch != ' ' {
            surf.set_glyph(x + i as i32, y, ch, Some(fg), attrs);
        }
    }
}

/// Draws a character-art sprite with per-character color mapping (`' '` is transparent).
#[inline]
pub fn draw_tinted_line<F>(surf: &mut Surface, x: i32, y: i32, line: &str, mut style_fn: F)
where
    F: FnMut(char, usize) -> (char, Rgb, u8),
{
    if y < 0 || (y as usize) >= surf.rows {
        return;
    }
    for (i, ch) in line.chars().enumerate() {
        if ch != ' ' {
            let (out_ch, fg, attrs) = style_fn(ch, i);
            if out_ch != ' ' {
                surf.set_glyph(x + i as i32, y, out_ch, Some(fg), attrs);
            }
        }
    }
}

/// Draws an open horizontal floor line with subtle plank breaks.
pub fn draw_floor_line(surf: &mut Surface, y: i32, fg: Rgb, accent_fg: Rgb, attrs: u8) {
    if y < 0 || (y as usize) >= surf.rows {
        return;
    }
    let cols = surf.cols as i32;
    for x in 0..cols {
        let (ch, col) = if x % 14 == 0 {
            ('┼', accent_fg)
        } else if x % 7 == 0 {
            ('╌', fg)
        } else {
            ('─', fg)
        };
        surf.set_glyph(x, y, ch, Some(col), attrs);
    }
}
