use std::f64::consts::TAU;

use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, tick, AirflowOpts, AnimError, Animation, AnimationMeta, Rgb,
    Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
};

use super::common::{draw_art_line, draw_tinted_line};

pub const META: AnimationMeta = AnimationMeta {
    slug: "napper",
    title: "Keyboard Napper",
    description: "Curled-up cat napping across a backlit mechanical ASCII keyboard with gentle breathing motion, ear twitches, and rising z/Z sleep motes.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "cats",
    palettes: &["ginger", "tuxedo", "siamese"],
    palette_swatches: &[
        [(238, 146, 54), (255, 226, 178), (96, 178, 224)],
        [(112, 126, 152), (236, 242, 252), (244, 178, 72)],
        [(232, 206, 172), (118, 82, 66), (138, 218, 198)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

struct PaletteSpec {
    fur_stops: &'static [Rgb],
    belly_fg: Rgb,
    stripe_fg: Rgb,
    ear_inner_fg: Rgb,
    nose_fg: Rgb,
    whisker_fg: Rgb,
    kb_frame_fg: Rgb,
    kb_key_dim: Rgb,
    kb_glow_stops: &'static [Rgb],
    zzz_stops: &'static [Rgb],
    desk_fg: Rgb,
    mug_fg: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "tuxedo" => PaletteSpec {
            fur_stops: &[(58, 66, 86), (112, 126, 152), (168, 182, 208)],
            belly_fg: (236, 242, 252),
            stripe_fg: (78, 88, 112),
            ear_inner_fg: (224, 146, 162),
            nose_fg: (238, 146, 164),
            whisker_fg: (196, 208, 228),
            kb_frame_fg: (116, 126, 148),
            kb_key_dim: (92, 102, 124),
            kb_glow_stops: &[(124, 82, 34), (244, 178, 72), (255, 232, 162)],
            zzz_stops: &[(146, 174, 214), (214, 230, 252), (252, 244, 206)],
            desk_fg: (86, 94, 114),
            mug_fg: (184, 196, 216),
        },
        "siamese" => PaletteSpec {
            fur_stops: &[(168, 138, 108), (218, 192, 158), (244, 228, 204)],
            belly_fg: (250, 238, 220),
            stripe_fg: (118, 82, 66),
            ear_inner_fg: (218, 146, 146),
            nose_fg: (146, 96, 82),
            whisker_fg: (224, 206, 182),
            kb_frame_fg: (132, 116, 106),
            kb_key_dim: (108, 102, 112),
            kb_glow_stops: &[(58, 118, 112), (138, 218, 198), (214, 250, 238)],
            zzz_stops: &[(142, 186, 178), (204, 238, 228), (250, 246, 226)],
            desk_fg: (106, 94, 88),
            mug_fg: (212, 188, 164),
        },
        _ => PaletteSpec {
            fur_stops: &[(168, 86, 32), (238, 146, 54), (255, 194, 108)],
            belly_fg: (255, 226, 178),
            stripe_fg: (192, 92, 28),
            ear_inner_fg: (242, 144, 152),
            nose_fg: (246, 134, 138),
            whisker_fg: (248, 220, 178),
            kb_frame_fg: (112, 132, 158),
            kb_key_dim: (86, 104, 132),
            kb_glow_stops: &[(46, 98, 146), (96, 178, 224), (192, 240, 255)],
            zzz_stops: &[(128, 178, 218), (196, 228, 252), (255, 236, 174)],
            desk_fg: (92, 106, 128),
            mug_fg: (212, 178, 138),
        },
    }
}

const ROW_KEYS_TOP_FULL: &str = "ESC F1  F2  F3  F4  F5  F6  F7  F8  F9  F10 F11 F12 DEL";
const ROW_KEYS_NUM_FULL: &str = " ~   1   2   3   4   5   6   7   8   9   0   -   =  BKSP";
const ROW_KEYS_QWERTY_FULL: &str = "TAB  Q   W   E   R   T   Y   U   I   O   P   [   ]   \\  ";
const ROW_KEYS_HOME_FULL: &str = "CAPS  A   S   D   F   G   H   J   K   L   ;   '   ENTER ";
const ROW_KEYS_BOT_FULL: &str = "CTRL ALT  CMD [           SPACE           ]  FN   CTRL  ";

const ROW_KEYS_TOP_COMPACT: &str = "ESC 1  2  3  4  5  6  7  8  9  0  DEL";
const ROW_KEYS_QWERTY_COMPACT: &str = "TAB Q  W  E  R  T  Y  U  I  O  P  BS ";
const ROW_KEYS_HOME_COMPACT: &str = "CAP A  S  D  F  G  H  J  K  L  ENTER ";
const ROW_KEYS_BOT_COMPACT: &str = "CTL ALT [     SPACE     ] ALT CTL";

// L3: key rows are pure ASCII, so byte length == glyph count; computed at compile time
// instead of `chars().count()` every frame.
const _: () = assert!(ROW_KEYS_TOP_FULL.is_ascii() && ROW_KEYS_TOP_COMPACT.is_ascii());
const KB_INNER_W_FULL: i32 = ROW_KEYS_TOP_FULL.len() as i32;
const KB_INNER_W_COMPACT: i32 = ROW_KEYS_TOP_COMPACT.len() as i32;

struct Napper {
    fur_lut: Vec<Rgb>,
    glow_lut: Vec<Rgb>,
    zzz_lut: Vec<Rgb>,
    spec: PaletteSpec,
}

impl Napper {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        let fur_lut = build_oklab_lut(spec.fur_stops, 32);
        let glow_lut = build_oklab_lut(spec.kb_glow_stops, 32);
        let zzz_lut = build_oklab_lut(spec.zzz_stops, 24);
        Self {
            fur_lut,
            glow_lut,
            zzz_lut,
            spec,
        }
    }

    fn render_keyboard(
        &self,
        surf: &mut Surface,
        kb_origin: (i32, i32),
        compact: bool,
        t: f64,
        paw_pos: (i32, i32),
    ) {
        let (kb_x, kb_y) = kb_origin;
        let (paw_x, paw_y) = paw_pos;
        let rows: [&str; 4] = if compact {
            [
                ROW_KEYS_TOP_COMPACT,
                ROW_KEYS_QWERTY_COMPACT,
                ROW_KEYS_HOME_COMPACT,
                ROW_KEYS_BOT_COMPACT,
            ]
        } else {
            [
                ROW_KEYS_TOP_FULL,
                ROW_KEYS_QWERTY_FULL,
                ROW_KEYS_HOME_FULL,
                ROW_KEYS_BOT_FULL,
            ]
        };
        let extra_num = if !compact && surf.rows >= 20 {
            Some(ROW_KEYS_NUM_FULL)
        } else {
            None
        };

        let inner_w = if compact {
            KB_INNER_W_COMPACT
        } else {
            KB_INNER_W_FULL
        };
        let kb_w = inner_w + 4;
        let key_rows = if extra_num.is_some() { 5 } else { 4 };
        let kb_h = key_rows + 2;

        // Outer beveled mechanical keyboard case
        let x1 = kb_x + kb_w - 1;
        let y1 = kb_y + kb_h - 1;
        surf.set_glyph(kb_x, kb_y, '╭', Some(self.spec.kb_frame_fg), ATTR_NORMAL);
        surf.set_glyph(x1, kb_y, '╮', Some(self.spec.kb_frame_fg), ATTR_NORMAL);
        surf.set_glyph(kb_x, y1, '╰', Some(self.spec.kb_frame_fg), ATTR_NORMAL);
        surf.set_glyph(x1, y1, '╯', Some(self.spec.kb_frame_fg), ATTR_NORMAL);
        for x in (kb_x + 1)..x1 {
            let top_ch = if (x - kb_x) % 8 == 0 { '┬' } else { '─' };
            let bot_ch = if (x - kb_x) % 8 == 0 { '┴' } else { '─' };
            surf.set_glyph(x, kb_y, top_ch, Some(self.spec.kb_frame_fg), ATTR_DIM);
            surf.set_glyph(x, y1, bot_ch, Some(self.spec.kb_frame_fg), ATTR_NORMAL);
        }
        for y in (kb_y + 1)..y1 {
            surf.set_glyph(kb_x, y, '│', Some(self.spec.kb_frame_fg), ATTR_NORMAL);
            surf.set_glyph(x1, y, '│', Some(self.spec.kb_frame_fg), ATTR_NORMAL);
            surf.set_glyph(kb_x + 1, y, '░', Some(self.spec.kb_key_dim), ATTR_DIM);
            surf.set_glyph(x1 - 1, y, '░', Some(self.spec.kb_key_dim), ATTR_DIM);
        }

        let glow_max = self.glow_lut.len() - 1;
        let mut draw_key_row = |row_idx: i32, text: &str| {
            let gy = kb_y + 1 + row_idx;
            for (i, ch) in text.chars().enumerate() {
                let gx = kb_x + 2 + i as i32;
                let wave = 0.5 + 0.5 * (i as f64 * 0.22 - t * 1.9 + row_idx as f64 * 0.65).sin();
                let dist_paw = ((gx - paw_x).abs() + (gy - paw_y).abs() * 2) as f64;
                let pressed = dist_paw < 3.5;

                if ch == ' ' {
                    if wave > 0.68 {
                        let c = self.glow_lut[((wave * 0.45) * glow_max as f64) as usize];
                        surf.set_glyph(gx, gy, '·', Some(c), ATTR_DIM);
                    }
                    continue;
                }

                if pressed {
                    let c = self.glow_lut[glow_max];
                    let out = if ch == '[' || ch == ']' { ch } else { '▓' };
                    surf.set_glyph(gx, gy, out, Some(c), ATTR_BOLD);
                } else if wave > 0.72 {
                    let idx = ((wave * glow_max as f64) as usize).min(glow_max);
                    surf.set_glyph(gx, gy, ch, Some(self.glow_lut[idx]), ATTR_NORMAL);
                } else {
                    let dim_col = lerp_rgb(self.spec.kb_key_dim, self.glow_lut[0], wave * 0.5);
                    surf.set_glyph(gx, gy, ch, Some(dim_col), ATTR_DIM);
                }
            }
        };

        let mut r = 0;
        draw_key_row(r, rows[0]);
        r += 1;
        if let Some(num_row) = extra_num {
            draw_key_row(r, num_row);
            r += 1;
        }
        draw_key_row(r, rows[1]);
        r += 1;
        draw_key_row(r, rows[2]);
        r += 1;
        draw_key_row(r, rows[3]);
    }

    fn render_cat(&self, surf: &mut Surface, cx: i32, base_y: i32, t: f64) -> (i32, i32) {
        // 3.6s slow rhythmic breathing cycle
        let breath_raw = 0.5 - 0.5 * (t * TAU / 3.6).cos();
        let breath_expand = breath_raw > 0.52;
        let deep_inhale = breath_raw > 0.80;

        // Periodic gentle ear twitch every ~4.5s
        let ear_phase = (t % 4.5) / 4.5;
        let ear_twitch = ear_phase > 0.46 && ear_phase < 0.58;

        let fur_dark = self.fur_lut[0];
        let fur_mid = self.fur_lut[self.fur_lut.len() / 2];
        let fur_hi = self.fur_lut[self.fur_lut.len() - 1];

        let top_y = if deep_inhale { base_y - 1 } else { base_y };

        // Curled sleeping cat sprite using standard ASCII, box-drawing & shaded blocks (no U+2580)
        let ear_row = if ear_twitch {
            "    /\\~  /\\             "
        } else {
            "    /\\   /\\             "
        };
        let crown_row = if breath_expand {
            "   /v \\_/ v\\   ╭─▓▓▓▓─╮ "
        } else {
            "   /v \\_/ v\\   ╭─▒▒▒▒─╮ "
        };
        let face_row = if breath_expand {
            "  (  - . -  )╭─▓▓█▓▒█▓█╮"
        } else {
            "  (  u . u  )╭─▒▒▓▒░▓▒▓╮"
        };
        let muzzle_row = " =  >  ω  <  ▓▒█▓▒█▓▒▓▒█│";
        let belly_row = if breath_expand {
            "   ╰───┬───╯ ╰─▒▓▓▓▓▓▓▒╯"
        } else {
            "   ╰───┬───╯ ╰─░▒▒▒▒▒▒░╯"
        };
        let paw_row = "  ╭────┴──╮  ╭────────╯ ";
        let tail_row = "  ╰─(w)(w)╰──╯          ";

        let cat_x = cx - 12;
        let sprite_rows = [
            (0, ear_row),
            (1, crown_row),
            (2, face_row),
            (3, muzzle_row),
            (4, belly_row),
            (5, paw_row),
            (6, tail_row),
        ];

        for (dy, line) in sprite_rows {
            let y = top_y + dy;
            draw_tinted_line(surf, cat_x, y, line, |ch, i| {
                if dy == 0 && (ch == 'v' || ch == '~') {
                    return (ch, self.spec.ear_inner_fg, ATTR_BOLD);
                }
                if dy == 1 && ch == 'v' {
                    return ('v', self.spec.ear_inner_fg, ATTR_NORMAL);
                }
                if dy == 2 && (ch == '-' || ch == 'u') {
                    return (ch, fur_dark, ATTR_BOLD);
                }
                if dy == 2 && ch == '.' {
                    return ('·', self.spec.nose_fg, ATTR_BOLD);
                }
                if dy == 3 && (ch == '=' || ch == '>' || ch == '<') {
                    return (ch, self.spec.whisker_fg, ATTR_DIM);
                }
                if dy == 3 && ch == 'ω' {
                    return ('ω', self.spec.nose_fg, ATTR_BOLD);
                }
                if ch == 'w' {
                    return ('ω', self.spec.belly_fg, ATTR_BOLD);
                }
                if ch == '█' {
                    return ('█', self.spec.stripe_fg, ATTR_NORMAL);
                }
                if ch == '▓' {
                    let c = if breath_expand { fur_hi } else { fur_mid };
                    return ('▓', c, ATTR_BOLD);
                }
                if ch == '▒' {
                    return ('▒', fur_mid, ATTR_NORMAL);
                }
                if ch == '░' {
                    return ('░', fur_dark, ATTR_DIM);
                }
                if dy >= 5 && i < 11 {
                    return (ch, self.spec.belly_fg, ATTR_NORMAL);
                }
                let outline_col = if i < 12 { fur_hi } else { fur_mid };
                (ch, outline_col, ATTR_NORMAL)
            });
        }

        // Nose origin for Zzz motes and dangling paw position on the keyboard
        (cat_x + 7, top_y + 1)
    }

    fn render_zzz(&self, surf: &mut Surface, nose_x: i32, nose_y: i32, t: f64) {
        let z_max = self.zzz_lut.len() - 1;
        let spawn_period = 1.15;
        let max_rise = (nose_y - 1).clamp(3, 12) as f64;
        let count = 5;

        for k in 0..count {
            let phase = k as f64 * spawn_period;
            let cycle_len = count as f64 * spawn_period;
            let age = (t + phase) % cycle_len;
            let progress = (age / (cycle_len * 0.85)).clamp(0.0, 1.0);
            if age > cycle_len * 0.85 {
                continue;
            }

            let y_f = nose_y as f64 - progress * max_rise;
            let sway = (age * 2.4 + k as f64 * 1.3).sin() * 1.8 + progress * 3.0;
            let x_f = nose_x as f64 - 2.0 + sway;

            let ix = x_f.round() as i32;
            let iy = y_f.round() as i32;
            if iy < 0 || iy >= surf.rows as i32 {
                continue;
            }

            let (ch, attrs) = if progress < 0.16 {
                ('·', ATTR_DIM)
            } else if progress < 0.44 {
                ('z', ATTR_NORMAL)
            } else if progress < 0.78 {
                ('Z', ATTR_BOLD)
            } else {
                ('z', ATTR_DIM)
            };

            let col_idx = ((1.0 - (progress - 0.5).abs() * 1.6).clamp(0.0, 1.0) * z_max as f64)
                .round() as usize;
            surf.set_glyph(ix, iy, ch, Some(self.zzz_lut[col_idx.min(z_max)]), attrs);
        }
    }

    fn render_ambient_desk(&self, surf: &mut Surface, kb_x: i32, kb_w: i32, desk_y: i32, t: f64) {
        let cols = surf.cols as i32;
        if desk_y >= 0 && desk_y < surf.rows as i32 {
            for x in 0..cols {
                let ch = if x % 10 == 0 { '┬' } else { '─' };
                surf.set_glyph(x, desk_y, ch, Some(self.spec.desk_fg), ATTR_DIM);
            }
        }

        // Cozy coffee mug to the right of the keyboard when there is room
        let mug_x = kb_x + kb_w + 3;
        if mug_x + 7 < cols && desk_y >= 4 {
            let mug_y = desk_y - 3;
            draw_art_line(surf, mug_x, mug_y, "╭────╮ ", self.spec.mug_fg, ATTR_NORMAL);
            draw_art_line(
                surf,
                mug_x,
                mug_y + 1,
                "│▓▓▓▓├─╮",
                self.spec.mug_fg,
                ATTR_NORMAL,
            );
            draw_art_line(
                surf,
                mug_x,
                mug_y + 2,
                "╰────╯─╯",
                self.spec.mug_fg,
                ATTR_DIM,
            );

            // Gentle rising steam wisps
            for s in 0..3 {
                let s_age = (t * 0.8 + s as f64 * 0.9) % 2.4;
                let sy = mug_y - 1 - (s_age * 1.6) as i32;
                let sx = mug_x + 1 + s + ((t * 2.2 + s as f64).sin() * 0.8).round() as i32;
                let steam_ch = if s_age < 1.2 { '~' } else { '·' };
                let attrs = if s_age < 1.0 { ATTR_NORMAL } else { ATTR_DIM };
                if sy >= 0 {
                    surf.set_glyph(sx, sy, steam_ch, Some(self.spec.whisker_fg), attrs);
                }
            }
        }

        // Subtle drifting dust motes in upper room air
        let mote_count = ((cols * surf.rows as i32) / 280).clamp(4, 14);
        // M3: overflow-safe ticks, combined with wrapping ops.
        let mote_tick = tick(t, 3.0);
        let drift = tick(t, 0.7);
        for m in 0..mote_count {
            let mx = ((hash2d(m, 3, 19) * cols as f64) as i32)
                .wrapping_add(drift)
                .rem_euclid(cols);
            let my = (hash2d(m, 11, 29) * (desk_y.max(4) as f64 * 0.6)) as i32;
            let glow = 0.5 + 0.5 * (t * 1.5 + m as f64 * 1.7).sin();
            if glow > 0.45 && surf.get(mx, my).is_some_and(|c| c.glyph == ' ') {
                let ch = if mote_tick.wrapping_add(m).rem_euclid(5) == 0 {
                    '·'
                } else {
                    '.'
                };
                surf.set_glyph(mx, my, ch, Some(self.spec.desk_fg), ATTR_DIM);
            }
        }
    }
}

impl Animation for Napper {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols == 0 || surf.rows == 0 {
            return;
        }
        let cols = surf.cols as i32;
        let rows = surf.rows as i32;

        let compact = cols < 64 || rows < 16;
        let kb_inner_w = if compact {
            KB_INNER_W_COMPACT
        } else {
            KB_INNER_W_FULL
        };
        let kb_w = kb_inner_w + 4;
        let kb_rows = if !compact && rows >= 20 { 7 } else { 6 };

        let kb_x = ((cols - kb_w) / 2).max(1);
        let kb_y = (rows - kb_rows - 1).max(3);
        let desk_y = kb_y + kb_rows;

        self.render_ambient_desk(surf, kb_x, kb_w, desk_y, t);

        let cat_cx = (kb_x + kb_w / 2 - 2).clamp(13, (cols - 13).max(13));
        let cat_base_y = (kb_y - 4).max(1);
        let paw_x = cat_cx - 6;
        let paw_y = kb_y + 2;

        self.render_keyboard(surf, (kb_x, kb_y), compact, t, (paw_x, paw_y));
        let (nose_x, nose_y) = self.render_cat(surf, cat_cx, cat_base_y, t);
        self.render_zzz(surf, nose_x, nose_y, t);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(Napper::new(palette)))
}
