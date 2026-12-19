use std::f64::consts::TAU;

use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, AirflowOpts, AnimError, Animation, AnimationMeta, Rgb,
    Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
};

use super::common::draw_tinted_line;

pub const META: AnimationMeta = AnimationMeta {
    slug: "loaf",
    title: "Tail-Swish Loaf",
    description: "Front-facing cat loaf perched on a woven rug, blinking slowly (o_o -> -_-) while its plush tail swishes rhythmically behind it.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "cats",
    palettes: &["calico", "lavender", "tabby"],
    palette_swatches: &[
        [(248, 232, 206), (236, 134, 58), (98, 96, 114)],
        [(188, 174, 218), (234, 230, 246), (88, 178, 168)],
        [(196, 136, 82), (112, 72, 46), (114, 168, 108)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

struct PaletteSpec {
    base_stops: &'static [Rgb],
    patch_a_fg: Rgb,
    patch_b_fg: Rgb,
    eye_fg: Rgb,
    nose_fg: Rgb,
    ear_inner_fg: Rgb,
    whisker_fg: Rgb,
    rug_stops: &'static [Rgb],
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "lavender" => PaletteSpec {
            base_stops: &[(142, 128, 172), (188, 174, 218), (234, 230, 246)],
            patch_a_fg: (162, 146, 198),
            patch_b_fg: (224, 216, 242),
            eye_fg: (146, 246, 218),
            nose_fg: (238, 164, 192),
            ear_inner_fg: (236, 162, 194),
            whisker_fg: (218, 212, 240),
            rug_stops: &[(48, 102, 102), (88, 178, 168), (156, 224, 212)],
        },
        "tabby" => PaletteSpec {
            base_stops: &[(142, 92, 52), (196, 136, 82), (238, 194, 142)],
            patch_a_fg: (112, 72, 46),
            patch_b_fg: (246, 224, 192),
            eye_fg: (172, 236, 118),
            nose_fg: (226, 132, 126),
            ear_inner_fg: (232, 146, 142),
            whisker_fg: (242, 220, 188),
            rug_stops: &[(58, 96, 56), (114, 168, 108), (174, 216, 154)],
        },
        _ => PaletteSpec {
            base_stops: &[(204, 178, 146), (238, 214, 184), (252, 242, 222)],
            patch_a_fg: (236, 134, 58),
            patch_b_fg: (98, 96, 114),
            eye_fg: (132, 228, 138),
            nose_fg: (244, 142, 152),
            ear_inner_fg: (244, 152, 162),
            whisker_fg: (240, 228, 210),
            rug_stops: &[(112, 58, 66), (178, 96, 98), (228, 158, 142)],
        },
    }
}

struct Loaf {
    base_lut: Vec<Rgb>,
    rug_lut: Vec<Rgb>,
    spec: PaletteSpec,
}

impl Loaf {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        let base_lut = build_oklab_lut(spec.base_stops, 24);
        let rug_lut = build_oklab_lut(spec.rug_stops, 24);
        Self {
            base_lut,
            rug_lut,
            spec,
        }
    }

    fn render_rug(&self, surf: &mut Surface, cx: i32, base_y: i32, half_w: i32) {
        let rug_max = self.rug_lut.len() - 1;
        let rug_dim = self.rug_lut[0];
        let rug_mid = self.rug_lut[rug_max / 2];
        let rug_hi = self.rug_lut[rug_max];

        // Oval woven rug under and slightly behind the loaf
        for dy in -1..=2 {
            let y = base_y + dy;
            let row_hw = match dy {
                -1 => half_w - 3,
                0 => half_w,
                1 => half_w,
                _ => half_w - 4,
            }
            .max(8);

            for x in (cx - row_hw)..=(cx + row_hw) {
                let edge = (x - cx).abs();
                if edge == row_hw {
                    let fringe = if dy == 0 || dy == 1 { '╪' } else { '─' };
                    surf.set_glyph(x, y, fringe, Some(rug_hi), ATTR_NORMAL);
                } else if dy == -1 || dy == 2 {
                    let ch = if edge % 3 == 0 { '═' } else { '─' };
                    surf.set_glyph(x, y, ch, Some(rug_mid), ATTR_DIM);
                } else {
                    let weave = if ((x + dy) & 1) == 0 { '░' } else { '▒' };
                    let col = if edge > row_hw - 3 { rug_hi } else { rug_dim };
                    surf.set_glyph(x, y, weave, Some(col), ATTR_DIM);
                }
            }
        }
    }

    fn render_tail(&self, surf: &mut Surface, cx: i32, body_top_y: i32, body_half_w: i32, t: f64) {
        // Smooth rhythmic pendulum swish behind the loaf
        let omega = 2.35;
        let phase = t * omega;
        let base_col = self.spec.patch_b_fg;
        let hi_col = self.base_lut[self.base_lut.len() - 1];

        // Draw faint previous-frame tail wake first (ATTR_DIM), then current tail on top
        for sample_idx in [0usize, 1usize] {
            let is_wake = sample_idx == 0;
            let s_phase = if is_wake { phase - 0.38 } else { phase };

            let root_x = cx as f64 + (body_half_w as f64 * 0.55) * s_phase.sin().signum();
            let root_y = body_top_y as f64 + 3.0;
            let tail_len = (surf.rows as f64 * 0.24).clamp(5.0, 8.5);
            let segs = 16;

            let mut prev_ix = root_x.round() as i32;
            let mut prev_iy = root_y.round() as i32;

            for i in 1..=segs {
                let frac = i as f64 / segs as f64;
                let sway = (s_phase - frac * 0.85).sin() * (body_half_w as f64 * 0.72 + 3.5);
                let arc_lift = (frac * 1.15).powf(0.85) * tail_len;
                let tip_curl = (s_phase - frac * 1.35).cos() * frac * 2.2;

                let fx = cx as f64 + sway * frac + tip_curl * 0.6;
                let fy = root_y - arc_lift;
                let ix = fx.round() as i32;
                let iy = fy.round() as i32;

                if is_wake {
                    if i % 2 == 0 {
                        let wake_ch = if frac > 0.75 { '·' } else { '░' };
                        surf.set_glyph(ix, iy, wake_ch, Some(base_col), ATTR_DIM);
                    }
                } else {
                    let dx = ix - prev_ix;
                    let dy = iy - prev_iy;
                    let ch = if frac > 0.86 {
                        '●'
                    } else if dx.abs() > dy.abs() {
                        '▓'
                    } else if dx > 0 && dy < 0 {
                        '/'
                    } else if dx < 0 && dy < 0 {
                        '\\'
                    } else {
                        '▓'
                    };
                    let col = if frac > 0.78 {
                        hi_col
                    } else {
                        lerp_rgb(base_col, self.spec.patch_a_fg, frac * 0.45)
                    };
                    let attrs = if frac > 0.75 { ATTR_BOLD } else { ATTR_NORMAL };
                    surf.set_glyph(ix, iy, ch, Some(col), attrs);
                    if frac < 0.85 && (ix != prev_ix || iy != prev_iy) {
                        surf.set_glyph(ix + 1, iy, '▒', Some(base_col), ATTR_DIM);
                    }
                }
                prev_ix = ix;
                prev_iy = iy;
            }
        }
    }

    fn render_loaf_cat(&self, surf: &mut Surface, cx: i32, base_y: i32, t: f64) {
        // Blink cycle (~2.6s period; catches open, mid-blink, closed cleanly)
        let blink_t = (t + 0.15) % 2.6;
        let eyes = if blink_t > 1.38 && blink_t < 1.56 {
            "-_-"
        } else if (1.30..=1.38).contains(&blink_t) || (1.56..1.66).contains(&blink_t) {
            "◔_◔"
        } else {
            "o_o"
        };

        // Subtle purr-breath chest puff
        let breath = 0.5 + 0.5 * (t * TAU / 3.2).sin();
        let ear_twitch = (t % 5.0) > 4.65 && (t % 5.0) < 4.82;

        let base_mid = self.base_lut[self.base_lut.len() / 2];
        let base_hi = self.base_lut[self.base_lut.len() - 1];

        let top_y = base_y - 7;
        let left_x = cx - 12;

        // 8-row symmetrical front-facing cat loaf
        let ear_line = if ear_twitch {
            "     /\\~        /\\       "
        } else {
            "     /\\         /\\       "
        };
        let brow_line = "    /v \\_______/ v\\      ";
        let cheek_line = if eyes == "-_-" {
            "   /  ▒  - _ -  ▓  \\     "
        } else if eyes == "◔_◔" {
            "   /  ▒  ◔ _ ◔  ▓  \\     "
        } else {
            "   /  ▒  o _ o  ▓  \\     "
        };
        let muzzle_line = " ==   ▒   (ω)   ▓   ==   ";
        let chest_line = if breath > 0.6 {
            "  ╭──▒▒▒───────▓▓▓──╮    "
        } else {
            "  ╭──░░▒───────▒▓▓──╮    "
        };
        let flank_line = " │░░▒▒▒▒▒▒▓▓▓▓▓▓▓▓▓▒▒│   ";
        let belly_line = " │░▒▒▒▒▒▓▓▓▓▓▓▓▓▓▓▓▒▒│   ";
        let paws_line = "  ╰──(w)────────(w)─╯    ";

        let rows_art = [
            (0, ear_line),
            (1, brow_line),
            (2, cheek_line),
            (3, muzzle_line),
            (4, chest_line),
            (5, flank_line),
            (6, belly_line),
            (7, paws_line),
        ];

        for (dy, line) in rows_art {
            let y = top_y + dy;
            draw_tinted_line(surf, left_x, y, line, |ch, i| {
                if dy <= 1 && (ch == 'v' || ch == '~') {
                    return (ch, self.spec.ear_inner_fg, ATTR_BOLD);
                }
                if dy == 2 && (ch == 'o' || ch == '◔' || ch == '-') {
                    return (ch, self.spec.eye_fg, ATTR_BOLD);
                }
                if dy == 2 && ch == '_' {
                    return ('_', self.spec.nose_fg, ATTR_NORMAL);
                }
                if dy == 3 && ch == '=' {
                    return ('─', self.spec.whisker_fg, ATTR_DIM);
                }
                if dy == 3 && ch == 'ω' {
                    return ('ω', self.spec.nose_fg, ATTR_BOLD);
                }
                if dy == 7 && ch == 'w' {
                    return ('ω', base_hi, ATTR_BOLD);
                }
                if ch == '▓' {
                    let patch = if i > 11 {
                        self.spec.patch_b_fg
                    } else {
                        self.spec.patch_a_fg
                    };
                    return ('▓', patch, ATTR_NORMAL);
                }
                if ch == '▒' {
                    let col = if i < 9 {
                        self.spec.patch_a_fg
                    } else {
                        base_mid
                    };
                    return ('▒', col, ATTR_NORMAL);
                }
                if ch == '░' {
                    return ('░', self.base_lut[0], ATTR_DIM);
                }
                (ch, base_hi, ATTR_NORMAL)
            });
        }
    }
}

impl Animation for Loaf {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols == 0 || surf.rows == 0 {
            return;
        }
        let cols = surf.cols as i32;
        let rows = surf.rows as i32;

        let cx = cols / 2;
        let base_y = (rows - 4).max(9);
        let rug_half_w = (cols / 3).clamp(15, 24);
        let body_half_w = 10;

        // Quiet floating warmth / purr motes around the loaf
        let mote_count = ((cols * rows) / 260).clamp(4, 12);
        for m in 0..mote_count {
            let phase = hash2d(m, 7, 91) * TAU;
            let speed = 0.55 + hash2d(m, 13, 91) * 0.45;
            let mx = ((hash2d(m, 23, 91) * (cols - 4) as f64) + (t * speed + phase).sin() * 1.5)
                .round() as i32
                + 2;
            let my = ((hash2d(m, 31, 91) * (rows - 3) as f64) - t * speed * 0.7)
                .rem_euclid((rows - 2).max(2) as f64) as i32;
            let glow = 0.5 + 0.5 * (t * 2.0 + phase).sin();
            if glow > 0.35 {
                let ch = if glow > 0.82 { '✧' } else { '·' };
                surf.set_glyph(mx, my, ch, Some(self.spec.whisker_fg), ATTR_DIM);
            }
        }

        // Layer order: rug -> tail behind loaf -> front-facing loaf
        self.render_rug(surf, cx, base_y, rug_half_w);
        self.render_tail(surf, cx, base_y - 7, body_half_w, t);
        self.render_loaf_cat(surf, cx, base_y, t);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(Loaf::new(palette)))
}
