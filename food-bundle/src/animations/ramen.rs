use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, tick, value_noise2d, AirflowOpts, AnimError, Animation,
    AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL, TICK_PERIOD,
};
use std::f64::consts::TAU;

pub const META: AnimationMeta = AnimationMeta {
    slug: "ramen",
    title: "Ramen Steam & Slurp",
    description: "Ceramic noodle bowl with rich simmering broth, chashu and soft-boiled egg toppings, dissipating steam wisps, and chopsticks lifting a swaying noodle strand in a smooth vertical loop.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "food",
    palettes: &["tonkotsu", "miso", "shoyu"],
    palette_swatches: &[
        [(238, 198, 118), (196, 58, 48), (246, 242, 232)],
        [(214, 134, 48), (146, 92, 54), (252, 214, 120)],
        [(168, 92, 36), (62, 108, 146), (242, 224, 178)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

struct PaletteSpec {
    broth: &'static [Rgb],
    bowl: &'static [Rgb],
    bowl_accent: Rgb,
    noodle: &'static [Rgb],
    steam: &'static [Rgb],
    chopstick: Rgb,
    chopstick_hi: Rgb,
    egg_white: Rgb,
    egg_yolk: Rgb,
    chashu: Rgb,
    scallion: Rgb,
    nori: Rgb,
    table: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "miso" => PaletteSpec {
            broth: &[(128, 62, 20), (186, 106, 36), (228, 158, 66)],
            bowl: &[(68, 44, 34), (118, 72, 50), (176, 118, 78)],
            bowl_accent: (224, 168, 86),
            noodle: &[(198, 152, 62), (244, 202, 104), (255, 236, 168)],
            steam: &[(110, 98, 90), (176, 164, 152), (242, 236, 226)],
            chopstick: (158, 96, 52),
            chopstick_hi: (218, 156, 96),
            egg_white: (242, 236, 224),
            egg_yolk: (252, 174, 38),
            chashu: (176, 88, 64),
            scallion: (86, 194, 88),
            nori: (38, 62, 46),
            table: (94, 68, 48),
        },
        "shoyu" => PaletteSpec {
            broth: &[(84, 40, 18), (142, 74, 28), (196, 118, 48)],
            bowl: &[(36, 54, 82), (62, 108, 146), (132, 182, 214)],
            bowl_accent: (218, 228, 240),
            noodle: &[(188, 154, 78), (236, 206, 126), (255, 240, 188)],
            steam: &[(104, 114, 128), (170, 182, 198), (236, 244, 252)],
            chopstick: (132, 82, 48),
            chopstick_hi: (196, 138, 88),
            egg_white: (238, 236, 228),
            egg_yolk: (248, 184, 52),
            chashu: (168, 82, 58),
            scallion: (78, 188, 96),
            nori: (36, 58, 48),
            table: (78, 68, 60),
        },
        _ => PaletteSpec {
            broth: &[(168, 128, 72), (222, 184, 112), (248, 226, 172)],
            bowl: &[(108, 30, 28), (176, 48, 42), (234, 98, 76)],
            bowl_accent: (244, 206, 106),
            noodle: &[(204, 164, 72), (246, 212, 114), (255, 244, 184)],
            steam: &[(118, 114, 108), (186, 182, 174), (248, 245, 238)],
            chopstick: (152, 92, 46),
            chopstick_hi: (216, 152, 86),
            egg_white: (248, 244, 236),
            egg_yolk: (255, 168, 34),
            chashu: (186, 94, 68),
            scallion: (82, 204, 92),
            nori: (42, 66, 48),
            table: (106, 78, 54),
        },
    }
}

struct SteamWisp {
    dx: i32,
    phase: f64,
    speed: f64,
    freq: f64,
}

struct Layout {
    cols: usize,
    rows: usize,
    cx: i32,
    rim_y: i32,
    bowl_h: i32,
    half_w: i32,
    foot_y: i32,
    table_y: i32,
    row_radii: Vec<i32>,
    steam_wisps: Vec<SteamWisp>,
}

fn build_layout(cols_u: usize, rows_u: usize) -> Layout {
    let cols = cols_u as i32;
    let rows = rows_u as i32;
    let cx = cols / 2;

    let half_w = (((cols as f64 * 0.27).round() as i32).clamp(11, 26)).min((cols - 4).max(4) / 2);
    let bowl_h = ((rows as f64 * 0.34).round() as i32).clamp(4, 10);
    let max_rim = (rows - bowl_h - 2).max(2);
    let rim_y = ((rows as f64 * 0.56).round() as i32).clamp(3.min(max_rim), max_rim);
    let foot_y = (rim_y + bowl_h).min(rows - 1);
    let table_y = (foot_y + 1).min(rows - 1);

    let mut row_radii = Vec::with_capacity(bowl_h as usize);
    let denom = (bowl_h - 1).max(1) as f64;
    for dy in 0..bowl_h {
        let rel = dy as f64 / denom;
        let rx = (half_w as f64 * (1.0 - 0.44 * rel * rel)).round() as i32;
        row_radii.push(rx.max(4));
    }

    let wisp_count = ((half_w * 2) / 3).clamp(5, 12) as usize;
    let mut steam_wisps = Vec::with_capacity(wisp_count);
    for i in 0..wisp_count {
        let frac = (i as f64 + 0.5) / wisp_count as f64 - 0.5;
        let dx = (frac * (half_w as f64 * 1.55)).round() as i32;
        let phase = hash2d(i as i32, 11, 71) * TAU;
        let speed = 2.4 + hash2d(i as i32, 23, 71) * 1.6;
        let freq = 0.42 + hash2d(i as i32, 37, 71) * 0.25;
        steam_wisps.push(SteamWisp {
            dx,
            phase,
            speed,
            freq,
        });
    }

    Layout {
        cols: cols_u,
        rows: rows_u,
        cx,
        rim_y,
        bowl_h,
        half_w,
        foot_y,
        table_y,
        row_radii,
        steam_wisps,
    }
}

struct RamenAnim {
    broth_lut: Vec<Rgb>,
    bowl_lut: Vec<Rgb>,
    noodle_lut: Vec<Rgb>,
    steam_lut: Vec<Rgb>,
    bowl_accent: Rgb,
    chopstick: Rgb,
    chopstick_hi: Rgb,
    egg_white: Rgb,
    egg_yolk: Rgb,
    chashu: Rgb,
    scallion: Rgb,
    nori: Rgb,
    table: Rgb,
    cached_layout: Option<Layout>,
}

impl RamenAnim {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        Self {
            broth_lut: build_oklab_lut(spec.broth, 32),
            bowl_lut: build_oklab_lut(spec.bowl, 32),
            noodle_lut: build_oklab_lut(spec.noodle, 32),
            steam_lut: build_oklab_lut(spec.steam, 32),
            bowl_accent: spec.bowl_accent,
            chopstick: spec.chopstick,
            chopstick_hi: spec.chopstick_hi,
            egg_white: spec.egg_white,
            egg_yolk: spec.egg_yolk,
            chashu: spec.chashu,
            scallion: spec.scallion,
            nori: spec.nori,
            table: spec.table,
            cached_layout: None,
        }
    }
}

impl Animation for RamenAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        // M2/M3: noise inputs use a wrapped time so `t * k` never nears i32 range.
        let tn = if t.is_finite() {
            t.rem_euclid(TICK_PERIOD)
        } else {
            0.0
        };
        let steam_tick = tick(t, 3.0);
        let strand_tick = tick(t, 6.0);
        surf.clear_back(None);
        let cols_u = surf.cols;
        let rows_u = surf.rows;
        if cols_u < 16 || rows_u < 8 {
            return;
        }

        let layout = match &self.cached_layout {
            Some(l) if l.cols == cols_u && l.rows == rows_u => l,
            _ => self.cached_layout.insert(build_layout(cols_u, rows_u)),
        };

        let cx = layout.cx;
        let rim_y = layout.rim_y;
        let foot_y = layout.foot_y;
        let table_y = layout.table_y;
        let half_w = layout.half_w;
        let b_max = self.bowl_lut.len() - 1;
        let br_max = self.broth_lut.len() - 1;
        let n_max = self.noodle_lut.len() - 1;
        let s_max = self.steam_lut.len() - 1;

        // 1. Wooden counter / placemat beneath the bowl
        if table_y > foot_y {
            let mat_rx = (half_w + 6).min((cols_u as i32 - 2) / 2);
            for dx in -mat_rx..=mat_rx {
                let x = cx + dx;
                let ch = if dx.abs() == mat_rx {
                    '─'
                } else if dx % 5 == 0 {
                    '═'
                } else {
                    '─'
                };
                surf.set_glyph(x, table_y, ch, Some(self.table), ATTR_DIM);
            }
        }

        // 2. Steam wisps rising behind/above the bowl and noodles
        let steam_top = 0;
        let steam_bot = (rim_y - 1).max(1);
        let steam_span = (steam_bot - steam_top).max(1) as f64;
        for wisp in &layout.steam_wisps {
            for y in steam_top..=steam_bot {
                let h_norm = ((steam_bot - y) as f64 / steam_span).clamp(0.0, 1.0);
                let wave = value_noise2d(
                    wisp.dx as f64 * 0.18 + tn * 0.4,
                    y as f64 * 0.3 - tn * 1.8,
                    19,
                );
                let density = (1.0 - h_norm * 0.78)
                    * (0.5 + 0.5 * (y as f64 * wisp.freq - t * wisp.speed + wisp.phase).sin())
                    * (0.6 + 0.5 * wave);
                if density < 0.30 {
                    continue;
                }
                let sway = ((y as f64 * 0.45 - t * wisp.speed * 0.7 + wisp.phase).sin()
                    * (0.8 + h_norm * 1.4))
                    .round() as i32;
                let sx = cx + wisp.dx + sway;
                let col_idx = (((1.0 - h_norm * 0.75) * s_max as f64) as usize).min(s_max);
                let fg = self.steam_lut[col_idx];
                let (ch, attr) = if h_norm < 0.30 && density > 0.62 {
                    ('~', ATTR_NORMAL)
                } else if density > 0.56 {
                    let g = if (y.wrapping_add(wisp.dx).wrapping_add(steam_tick) & 1) == 0 {
                        '('
                    } else {
                        ')'
                    };
                    (g, if h_norm < 0.45 { ATTR_NORMAL } else { ATTR_DIM })
                } else if h_norm < 0.70 {
                    ('~', ATTR_DIM)
                } else {
                    ('·', ATTR_DIM)
                };
                surf.set_glyph(sx, y, ch, Some(fg), attr);
            }
        }

        // 3. Nori seaweed sheets tucked behind the broth rim
        if rim_y >= 3 && half_w >= 12 {
            let nori_x0 = cx - half_w + 3;
            for ny in (rim_y - 2).max(1)..rim_y {
                for nx in nori_x0..(nori_x0 + 4) {
                    let ch = if ny == rim_y - 2 && (nx == nori_x0 || nx == nori_x0 + 3) {
                        '▒'
                    } else {
                        '▓'
                    };
                    surf.set_glyph(nx, ny, ch, Some(self.nori), ATTR_NORMAL);
                }
            }
        }

        // 4. Bowl rim & simmering broth interior
        let rim_inner_rx = half_w - 1;
        // Back rim arc (1 row above rim_y when space allows)
        if rim_y >= 2 {
            let back_y = rim_y - 1;
            let back_rx = (half_w - 2).max(4);
            for dx in -back_rx..=back_rx {
                let x = cx + dx;
                if dx == -back_rx {
                    surf.set_glyph(x, back_y, '╭', Some(self.bowl_lut[b_max]), ATTR_BOLD);
                } else if dx == back_rx {
                    surf.set_glyph(x, back_y, '╮', Some(self.bowl_lut[b_max / 2]), ATTR_NORMAL);
                } else {
                    let rim_shade = ((1.0 - (dx + back_rx) as f64 / (2 * back_rx) as f64)
                        * b_max as f64) as usize;
                    surf.set_glyph(
                        x,
                        back_y,
                        '─',
                        Some(self.bowl_lut[rim_shade.min(b_max)]),
                        if dx < 0 { ATTR_BOLD } else { ATTR_NORMAL },
                    );
                }
            }
        }

        // Broth surface at rim_y
        for dx in -rim_inner_rx..=rim_inner_rx {
            let x = cx + dx;
            let n = value_noise2d(dx as f64 * 0.25 + tn * 0.9, tn * 1.4, 53);
            let ripple = 0.5 + 0.5 * (dx as f64 * 0.45 - t * 2.6).sin();
            let b_val = (0.35 + 0.45 * n + 0.20 * ripple).clamp(0.0, 1.0);
            let fg = self.broth_lut[((b_val * br_max as f64) as usize).min(br_max)];
            let (ch, attr) = if n > 0.74 {
                ('≈', ATTR_BOLD)
            } else if n > 0.48 {
                ('~', ATTR_NORMAL)
            } else if n > 0.28 {
                ('∼', ATTR_NORMAL)
            } else {
                ('░', ATTR_DIM)
            };
            surf.set_glyph(x, rim_y, ch, Some(fg), attr);
        }

        // Toppings floating on broth surface (rim_y)
        // Chashu pork slice on left
        let chashu_cx = cx - (half_w / 2).max(4);
        if chashu_cx - 2 > cx - rim_inner_rx {
            surf.set_glyph(chashu_cx - 1, rim_y, '(', Some(self.chashu), ATTR_NORMAL);
            surf.set_glyph(chashu_cx, rim_y, '◎', Some(self.chashu), ATTR_BOLD);
            surf.set_glyph(chashu_cx + 1, rim_y, ')', Some(self.chashu), ATTR_NORMAL);
        }
        // Soft-boiled egg half on right
        let egg_cx = cx + (half_w / 2).max(4);
        if egg_cx + 2 < cx + rim_inner_rx {
            surf.set_glyph(egg_cx - 1, rim_y, '(', Some(self.egg_white), ATTR_NORMAL);
            surf.set_glyph(egg_cx, rim_y, '◉', Some(self.egg_yolk), ATTR_BOLD);
            surf.set_glyph(egg_cx + 1, rim_y, ')', Some(self.egg_white), ATTR_NORMAL);
        }
        // Scallion rings & narutomaki bobbing gently
        let scallion_offsets: [i32; 4] = [-3, 3, -6, 6];
        for (idx, &so) in scallion_offsets.iter().enumerate() {
            if so.abs() < rim_inner_rx - 1 {
                let sx = cx + so;
                let sy = rim_y;
                let glint = (t * 2.5 + idx as f64 * 1.3).sin() > 0.3;
                let ch = if idx == 1 {
                    '@'
                } else if glint {
                    'o'
                } else {
                    '°'
                };
                let fg = if idx == 1 {
                    self.egg_white
                } else {
                    self.scallion
                };
                surf.set_glyph(
                    sx,
                    sy,
                    ch,
                    Some(fg),
                    if glint { ATTR_BOLD } else { ATTR_NORMAL },
                );
            }
        }

        // 5. Ceramic Bowl Body (from rim_y + 1 down to rim_y + bowl_h - 1)
        let denom = (layout.bowl_h - 1).max(1) as f64;
        let last_dy = layout.bowl_h.saturating_sub(1) as usize;
        for (dy_u, &rx) in layout.row_radii.iter().enumerate() {
            let y = rim_y + dy_u as i32;
            if dy_u == 0 {
                // Left/right rim outer corners
                surf.set_glyph(cx - half_w, y, '╰', Some(self.bowl_lut[b_max]), ATTR_BOLD);
                surf.set_glyph(
                    cx + half_w,
                    y,
                    '╯',
                    Some(self.bowl_lut[b_max / 3]),
                    ATTR_NORMAL,
                );
                continue;
            }
            let rel_y = dy_u as f64 / denom;
            let is_band = dy_u == 1 || (layout.bowl_h >= 7 && dy_u == 2);
            for dx in -rx..=rx {
                let x = cx + dx;
                let h_frac = (dx + rx) as f64 / (2 * rx).max(1) as f64;
                let spec = (1.0 - h_frac * 0.85) * (1.0 - rel_y * 0.45);
                let fg = self.bowl_lut[((spec * b_max as f64) as usize).min(b_max)];
                if dx == -rx {
                    let ch = if dy_u == last_dy { '╰' } else { '╲' };
                    surf.set_glyph(x, y, ch, Some(self.bowl_lut[b_max]), ATTR_BOLD);
                } else if dx == rx {
                    let ch = if dy_u == last_dy { '╯' } else { '╱' };
                    surf.set_glyph(x, y, ch, Some(self.bowl_lut[b_max / 4]), ATTR_DIM);
                } else if is_band {
                    let ch = if (dx + dy_u as i32).rem_euclid(4) == 0 {
                        '◆'
                    } else {
                        '═'
                    };
                    surf.set_glyph(
                        x,
                        y,
                        ch,
                        Some(lerp_rgb(fg, self.bowl_accent, 0.72)),
                        if h_frac < 0.45 {
                            ATTR_BOLD
                        } else {
                            ATTR_NORMAL
                        },
                    );
                } else {
                    let ch = if h_frac < 0.25 {
                        '▓'
                    } else if h_frac < 0.68 {
                        '▒'
                    } else {
                        '░'
                    };
                    let attr = if h_frac < 0.20 {
                        ATTR_BOLD
                    } else if h_frac > 0.72 {
                        ATTR_DIM
                    } else {
                        ATTR_NORMAL
                    };
                    surf.set_glyph(x, y, ch, Some(fg), attr);
                }
            }
        }

        // Bowl foot ring
        let foot_rx = (*layout.row_radii.last().unwrap_or(&4) - 2).max(3);
        for dx in -foot_rx..=foot_rx {
            let x = cx + dx;
            let ch = if dx == -foot_rx {
                '└'
            } else if dx == foot_rx {
                '┘'
            } else {
                '─'
            };
            surf.set_glyph(x, foot_y, ch, Some(self.bowl_lut[b_max / 3]), ATTR_DIM);
        }

        // 6. Chopsticks lifting a swaying strand of noodles in a smooth vertical loop
        let lift_frac = 0.5 - 0.5 * (t * 1.55).cos();
        let max_lift = (rim_y - 2).clamp(2, 9) as f64;
        let pinch_y = (rim_y as f64 - 0.8 - lift_frac * max_lift).round() as i32;
        let pinch_x = cx + ((t * 1.55).sin() * 1.2).round() as i32;

        // Noodle strands hanging from pinch_y down to rim_y
        if pinch_y < rim_y {
            let strand_offsets = [-1, 0, 1];
            for (s_idx, &off) in strand_offsets.iter().enumerate() {
                for y in (pinch_y + 1)..=rim_y {
                    let frac = (y - pinch_y) as f64 / (rim_y - pinch_y).max(1) as f64;
                    let sway = ((y as f64 * 0.75 - t * 3.8 + s_idx as f64 * 1.1).sin()
                        * (0.5 + 0.9 * lift_frac))
                        .round() as i32;
                    let nx = pinch_x + off + sway;
                    let n_col = self.noodle_lut
                        [(((0.45 + 0.55 * (1.0 - frac * 0.4)) * n_max as f64) as usize).min(n_max)];
                    let ch = if s_idx == 1 {
                        if (y.wrapping_add(strand_tick) & 1) == 0 {
                            '∫'
                        } else {
                            '~'
                        }
                    } else if sway > 0 {
                        '╲'
                    } else if sway < 0 {
                        '╱'
                    } else {
                        '│'
                    };
                    surf.set_glyph(
                        nx,
                        y,
                        ch,
                        Some(n_col),
                        if s_idx == 1 { ATTR_BOLD } else { ATTR_NORMAL },
                    );
                }
            }

            // Broth droplets falling back down from the lifted noodles
            for d in 0..3 {
                let d_phase = (t * 1.9 + d as f64 * 0.37).rem_euclid(1.0);
                let dy = pinch_y + 1 + (d_phase * (rim_y - pinch_y) as f64).round() as i32;
                if dy > pinch_y && dy < rim_y && lift_frac > 0.25 {
                    let dx = pinch_x + (d - 1) * 2;
                    let drop_ch = if d_phase < 0.7 { '·' } else { '╷' };
                    surf.set_glyph(
                        dx,
                        dy,
                        drop_ch,
                        Some(self.broth_lut[br_max]),
                        if d_phase < 0.5 { ATTR_BOLD } else { ATTR_DIM },
                    );
                }
            }
        } else {
            // Dipped noodle mound glint at broth center
            for dx in -1..=1 {
                surf.set_glyph(
                    pinch_x + dx,
                    rim_y,
                    '≈',
                    Some(self.noodle_lut[n_max]),
                    ATTR_BOLD,
                );
            }
        }

        // Chopsticks angled from upper-right to pinch point
        let stick_len_x = (cols_u as i32 - 2 - pinch_x).clamp(6, 20);
        let stick_len_y = (pinch_y).clamp(2, 7);
        let spread = if lift_frac < 0.15 { 1 } else { 0 };
        let upper_end_x = pinch_x + stick_len_x;
        let upper_end_y = (pinch_y - stick_len_y).max(0);
        let lower_end_x = pinch_x + stick_len_x;
        let lower_end_y = (pinch_y - stick_len_y + 2 + spread).max(1);

        surf.draw_line(
            pinch_x,
            pinch_y,
            upper_end_x,
            upper_end_y,
            None,
            Some(self.chopstick_hi),
            None,
            ATTR_BOLD,
        );
        surf.draw_line(
            pinch_x,
            pinch_y + spread,
            lower_end_x,
            lower_end_y,
            None,
            Some(self.chopstick),
            None,
            ATTR_NORMAL,
        );
        // Bright noodle pinch highlight
        surf.set_glyph(
            pinch_x,
            pinch_y,
            '≈',
            Some(self.noodle_lut[n_max]),
            ATTR_BOLD,
        );
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(RamenAnim::new(palette)))
}
