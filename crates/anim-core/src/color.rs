use ratatui::style::Color as RatatuiColor;
use std::env;

pub type Rgb = (u8, u8, u8);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColorMode {
    NoColor,
    TrueColor,
    Ansi256,
    Ansi16,
}

impl ColorMode {
    pub fn detect() -> Self {
        let var = |k: &str| env::var(k).unwrap_or_default();
        if cfg!(windows) && var("TERM").is_empty() && var("NO_COLOR").is_empty() {
            // Windows 10+ consoles (conhost, Windows Terminal) render 24-bit colour; TERM is unset.
            return Self::TrueColor;
        }
        Self::from_env(
            &var("NO_COLOR"),
            &var("COLORTERM"),
            &var("TERM"),
            &var("TERM_PROGRAM"),
        )
    }

    /// Pure detection logic behind [`ColorMode::detect`].
    pub fn from_env(no_color: &str, colorterm: &str, term: &str, term_program: &str) -> Self {
        if !no_color.is_empty() {
            return Self::NoColor;
        }
        let ct = colorterm.to_ascii_lowercase();
        let term = term.to_ascii_lowercase();
        let prog = term_program.to_ascii_lowercase();
        if ct.contains("truecolor") || ct.contains("24bit") {
            return Self::TrueColor;
        }
        // Terminals known to support 24-bit colour even when COLORTERM is not propagated
        // (e.g. through sudo/ssh).
        let truecolor_term = term.ends_with("-direct")
            || term.contains("truecolor")
            || term.contains("24bit")
            || matches!(
                term.as_str(),
                "xterm-kitty" | "xterm-ghostty" | "alacritty" | "wezterm" | "foot" | "contour"
            )
            || matches!(prog.as_str(), "iterm.app" | "wezterm" | "ghostty");
        if ct.is_empty() && truecolor_term {
            Self::TrueColor
        } else if term.contains("256color") || ct.contains("256") {
            Self::Ansi256
        } else if matches!(
            term.as_str(),
            "ansi" | "vt100" | "vt220" | "xterm" | "linux" | "dumb"
        ) {
            Self::Ansi16
        } else {
            // Unknown or unset TERM (screen, rxvt, ...) without COLORTERM: 256 colours is the safe
            // bet.
            Self::Ansi256
        }
    }
}

#[inline]
#[must_use]
pub fn lerp_rgb(c1: Rgb, c2: Rgb, t: f64) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    (
        (c1.0 as f64 + (c2.0 as f64 - c1.0 as f64) * t + 0.5) as u8,
        (c1.1 as f64 + (c2.1 as f64 - c1.1 as f64) * t + 0.5) as u8,
        (c1.2 as f64 + (c2.2 as f64 - c1.2 as f64) * t + 0.5) as u8,
    )
}

#[inline]
pub fn scale_rgb(c: Rgb, factor: f64) -> Rgb {
    let f = factor.max(0.0);
    (
        ((c.0 as f64 * f + 0.5) as i32).min(255) as u8,
        ((c.1 as f64 * f + 0.5) as i32).min(255) as u8,
        ((c.2 as f64 * f + 0.5) as i32).min(255) as u8,
    )
}

#[inline]
pub fn add_rgb(base: Rgb, glow: Rgb, strength: f64) -> Rgb {
    (
        ((base.0 as f64 + glow.0 as f64 * strength + 0.5) as i32).clamp(0, 255) as u8,
        ((base.1 as f64 + glow.1 as f64 * strength + 0.5) as i32).clamp(0, 255) as u8,
        ((base.2 as f64 + glow.2 as f64 * strength + 0.5) as i32).clamp(0, 255) as u8,
    )
}

#[inline]
fn srgb_to_lin(c: f64) -> f64 {
    let c = c / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn lin_to_srgb(c: f64) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let v = if c <= 0.0031308 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (v * 255.0 + 0.5) as u8
}

pub fn build_oklab_lut(stops: &[Rgb], size: usize) -> Vec<Rgb> {
    let n = size.max(1);
    if stops.is_empty() {
        return vec![(255, 255, 255); n];
    }
    if stops.len() == 1 || n <= 1 {
        return vec![stops[0]; n];
    }

    let labs: Vec<(f64, f64, f64)> = stops
        .iter()
        .map(|&(r, g, b)| {
            let lr = srgb_to_lin(r as f64);
            let lg = srgb_to_lin(g as f64);
            let lb = srgb_to_lin(b as f64);
            let l = (0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb).cbrt();
            let m = (0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb).cbrt();
            let s = (0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb).cbrt();
            (
                0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
                1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
                0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
            )
        })
        .collect();

    let n_seg = labs.len() - 1;
    let mut lut = Vec::with_capacity(n);
    for i in 0..n {
        let t = (i as f64 / (n - 1) as f64) * n_seg as f64;
        let idx = (t as usize).min(n_seg - 1);
        let f = t - idx as f64;
        let big_l = labs[idx].0 + (labs[idx + 1].0 - labs[idx].0) * f;
        let a = labs[idx].1 + (labs[idx + 1].1 - labs[idx].1) * f;
        let b_ = labs[idx].2 + (labs[idx + 1].2 - labs[idx].2) * f;

        let l = (big_l + 0.3963377774 * a + 0.2158037573 * b_).powi(3);
        let m = (big_l - 0.1055613458 * a - 0.0638541728 * b_).powi(3);
        let s = (big_l - 0.0894841775 * a - 1.2914855480 * b_).powi(3);

        lut.push((
            lin_to_srgb(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s),
            lin_to_srgb(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s),
            lin_to_srgb(-0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s),
        ));
    }
    lut
}

pub fn rgb_to_256(r: u8, g: u8, b: u8) -> u8 {
    if r == g && g == b {
        if r < 8 {
            return 16;
        }
        if r > 248 {
            return 231;
        }
        return ((((r as f64 - 8.0) / 247.0) * 24.0).round() as u8) + 232;
    }
    let rr = (r as f64 / 255.0 * 5.0).round() as u8;
    let gg = (g as f64 / 255.0 * 5.0).round() as u8;
    let bb = (b as f64 / 255.0 * 5.0).round() as u8;
    16 + 36 * rr + 6 * gg + bb
}

const ANSI16_RGB: [(i32, i32, i32, RatatuiColor); 16] = [
    (0, 0, 0, RatatuiColor::Black),
    (170, 0, 0, RatatuiColor::Red),
    (0, 170, 0, RatatuiColor::Green),
    (170, 170, 0, RatatuiColor::Yellow),
    (0, 0, 170, RatatuiColor::Blue),
    (170, 0, 170, RatatuiColor::Magenta),
    (0, 170, 170, RatatuiColor::Cyan),
    (170, 170, 170, RatatuiColor::Gray),
    (85, 85, 85, RatatuiColor::DarkGray),
    (255, 85, 85, RatatuiColor::LightRed),
    (85, 255, 85, RatatuiColor::LightGreen),
    (255, 255, 85, RatatuiColor::LightYellow),
    (85, 85, 255, RatatuiColor::LightBlue),
    (255, 85, 255, RatatuiColor::LightMagenta),
    (85, 255, 255, RatatuiColor::LightCyan),
    (255, 255, 255, RatatuiColor::White),
];

pub fn rgb_to_ansi16_ratatui(r: u8, g: u8, b: u8) -> RatatuiColor {
    let mut best = RatatuiColor::Gray;
    let mut best_dist = i32::MAX;
    for &(ar, ag, ab, col) in &ANSI16_RGB {
        let dr = r as i32 - ar;
        let dg = g as i32 - ag;
        let db = b as i32 - ab;
        let dist = dr * dr + dg * dg + db * db;
        if dist < best_dist {
            best_dist = dist;
            best = col;
        }
    }
    best
}

#[inline]
pub fn to_ratatui_color(color: Option<Rgb>, mode: ColorMode) -> RatatuiColor {
    match (color, mode) {
        (None, _) | (_, ColorMode::NoColor) => RatatuiColor::Reset,
        (Some((r, g, b)), ColorMode::TrueColor) => RatatuiColor::Rgb(r, g, b),
        (Some((r, g, b)), ColorMode::Ansi256) => RatatuiColor::Indexed(rgb_to_256(r, g, b)),
        (Some((r, g, b)), ColorMode::Ansi16) => rgb_to_ansi16_ratatui(r, g, b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_mode_detection() {
        use ColorMode::*;
        assert_eq!(
            ColorMode::from_env("1", "truecolor", "xterm-kitty", ""),
            NoColor
        );
        assert_eq!(
            ColorMode::from_env("", "truecolor", "screen", ""),
            TrueColor
        );
        assert_eq!(ColorMode::from_env("", "24bit", "", ""), TrueColor);
        assert_eq!(ColorMode::from_env("", "", "xterm-kitty", ""), TrueColor);
        assert_eq!(
            ColorMode::from_env("", "", "xterm-256color", "iTerm.app"),
            TrueColor
        );
        assert_eq!(
            ColorMode::from_env("", "", "xterm-256color", "Apple_Terminal"),
            Ansi256
        );
        assert_eq!(ColorMode::from_env("", "", "screen", ""), Ansi256);
        assert_eq!(ColorMode::from_env("", "", "rxvt-unicode", ""), Ansi256);
        assert_eq!(ColorMode::from_env("", "", "tmux", ""), Ansi256);
        assert_eq!(ColorMode::from_env("", "", "xterm", ""), Ansi16);
        assert_eq!(ColorMode::from_env("", "", "linux", ""), Ansi16);
        assert_eq!(ColorMode::from_env("", "", "", ""), Ansi256);
    }
}
