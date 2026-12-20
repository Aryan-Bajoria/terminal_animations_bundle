use anim_core::{
    build_oklab_lut, hash2d, smoothstep, tick, value_noise2d, AirflowOpts, AnimError, Animation,
    AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL, TICK_PERIOD,
};
use std::f64::consts::TAU;

pub const META: AnimationMeta = AnimationMeta {
    slug: "skillet",
    title: "Sizzling Skillet",
    description: "Heavy cast-iron skillet over glowing embers with a sunny-side-up egg and seared patty, yellow-orange grease sparks popping outward, oil bubbles, and shimmering heat waves.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "food",
    palettes: &["breakfast", "diner", "midnight"],
    palette_swatches: &[
        [(255, 204, 48), (242, 128, 36), (112, 122, 136)],
        [(250, 178, 42), (176, 86, 48), (156, 108, 72)],
        [(255, 146, 44), (228, 74, 48), (78, 108, 146)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

struct PaletteSpec {
    iron: &'static [Rgb],
    spark: &'static [Rgb],
    heat: &'static [Rgb],
    egg_white: Rgb,
    egg_crisp: Rgb,
    yolk: &'static [Rgb],
    patty: Rgb,
    patty_sear: Rgb,
    burner: &'static [Rgb],
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "diner" => PaletteSpec {
            iron: &[(58, 48, 46), (104, 86, 78), (168, 136, 114)],
            spark: &[(172, 62, 22), (242, 142, 38), (255, 232, 138)],
            heat: &[(110, 82, 68), (178, 134, 104)],
            egg_white: (248, 242, 228),
            egg_crisp: (196, 142, 74),
            yolk: &[(218, 116, 22), (250, 178, 42), (255, 232, 136)],
            patty: (146, 72, 44),
            patty_sear: (92, 42, 26),
            burner: &[(138, 48, 18), (236, 118, 32)],
        },
        "midnight" => PaletteSpec {
            iron: &[(42, 54, 72), (78, 108, 146), (146, 182, 218)],
            spark: &[(198, 48, 36), (255, 146, 44), (255, 238, 168)],
            heat: &[(84, 104, 138), (146, 176, 212)],
            egg_white: (236, 242, 250),
            egg_crisp: (182, 132, 86),
            yolk: &[(228, 86, 28), (255, 152, 42), (255, 228, 132)],
            patty: (132, 64, 52),
            patty_sear: (78, 36, 32),
            burner: &[(48, 116, 218), (118, 212, 255)],
        },
        _ => PaletteSpec {
            iron: &[(52, 56, 66), (96, 104, 118), (166, 176, 194)],
            spark: &[(188, 68, 20), (248, 156, 36), (255, 242, 148)],
            heat: &[(112, 108, 102), (178, 170, 156)],
            egg_white: (250, 248, 242),
            egg_crisp: (206, 156, 78),
            yolk: &[(226, 128, 24), (255, 204, 48), (255, 244, 168)],
            patty: (152, 78, 46),
            patty_sear: (96, 46, 26),
            burner: &[(172, 54, 18), (252, 142, 38)],
        },
    }
}

struct Spark {
    ox: f64,
    oy: f64,
    vx: f64,
    vy0: f64,
    gravity: f64,
    period: f64,
    phase: f64,
    life: f64,
}

struct Layout {
    cols: usize,
    rows: usize,
    pan_cx: i32,
    pan_cy: i32,
    pan_rx: i32,
    pan_ry: i32,
    handle_len: i32,
    has_patty: bool,
    egg_cx: i32,
    egg_cy: i32,
    patty_cx: i32,
    patty_cy: i32,
    sparks: Vec<Spark>,
}

fn build_layout(cols_u: usize, rows_u: usize) -> Layout {
    let cols = cols_u as i32;
    let rows = rows_u as i32;

    let pan_rx = (((cols as f64 * 0.25).round() as i32).clamp(10, 24)).min((cols - 12).max(8) / 2);
    let pan_ry = ((rows as f64 * 0.21).round() as i32).clamp(3, 6);
    let handle_len = ((cols - pan_rx * 2 - 4) / 2).clamp(4, 15);
    let pan_cx = ((cols - handle_len / 2) / 2).max(pan_rx + 2);
    // H1: at rows 8-9 the upper bound (rows - pan_ry - 2) drops below pan_ry + 2;
    // never let Ord::clamp see min > max (it panics in release too).
    let pan_cy_lo = pan_ry + 2;
    let pan_cy_hi = (rows - pan_ry - 2).max(pan_cy_lo);
    let pan_cy = ((rows as f64 * 0.62).round() as i32).clamp(pan_cy_lo, pan_cy_hi);

    let has_patty = pan_rx >= 16;
    let egg_cx = if has_patty {
        pan_cx - pan_rx / 2 + 1
    } else {
        pan_cx
    };
    let egg_cy = pan_cy;
    let patty_cx = pan_cx + pan_rx / 2 - 1;
    let patty_cy = pan_cy;

    let spark_count = ((pan_rx * 2) as usize).clamp(16, 36);
    let mut sparks = Vec::with_capacity(spark_count);
    for i in 0..spark_count {
        let ii = i as i32;
        let ox = pan_cx as f64 + (hash2d(ii, 3, 101) - 0.5) * (pan_rx as f64 * 1.4);
        let oy = pan_cy as f64 + (hash2d(ii, 7, 101) - 0.5) * (pan_ry as f64 * 0.9);
        let vx = (hash2d(ii, 13, 101) - 0.5) * 14.0;
        let vy0 = 5.5 + hash2d(ii, 19, 101) * 7.5;
        let gravity = 11.0 + hash2d(ii, 29, 101) * 4.0;
        let period = 0.85 + hash2d(ii, 37, 101) * 1.25;
        let phase = hash2d(ii, 43, 101) * period;
        let life = (0.55 + hash2d(ii, 53, 101) * 0.45).min(period * 0.9);
        sparks.push(Spark {
            ox,
            oy,
            vx,
            vy0,
            gravity,
            period,
            phase,
            life,
        });
    }

    Layout {
        cols: cols_u,
        rows: rows_u,
        pan_cx,
        pan_cy,
        pan_rx,
        pan_ry,
        handle_len,
        has_patty,
        egg_cx,
        egg_cy,
        patty_cx,
        patty_cy,
        sparks,
    }
}

struct SkilletAnim {
    iron_lut: Vec<Rgb>,
    spark_lut: Vec<Rgb>,
    heat_lut: Vec<Rgb>,
    yolk_lut: Vec<Rgb>,
    burner_lut: Vec<Rgb>,
    egg_white: Rgb,
    egg_crisp: Rgb,
    patty: Rgb,
    patty_sear: Rgb,
    cached_layout: Option<Layout>,
}

impl SkilletAnim {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        Self {
            iron_lut: build_oklab_lut(spec.iron, 32),
            spark_lut: build_oklab_lut(spec.spark, 32),
            heat_lut: build_oklab_lut(spec.heat, 16),
            yolk_lut: build_oklab_lut(spec.yolk, 24),
            burner_lut: build_oklab_lut(spec.burner, 16),
            egg_white: spec.egg_white,
            egg_crisp: spec.egg_crisp,
            patty: spec.patty,
            patty_sear: spec.patty_sear,
            cached_layout: None,
        }
    }
}

impl Animation for SkilletAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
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

        let pan_cx = layout.pan_cx;
        let pan_cy = layout.pan_cy;
        let pan_rx = layout.pan_rx;
        let pan_ry = layout.pan_ry;
        let i_max = self.iron_lut.len() - 1;
        let sp_max = self.spark_lut.len() - 1;
        let h_max = self.heat_lut.len() - 1;
        let y_max = self.yolk_lut.len() - 1;
        let b_max = self.burner_lut.len() - 1;
        // M2/M3: noise inputs use a wrapped time so `t * k` never nears i32 range.
        let tn = if t.is_finite() {
            t.rem_euclid(TICK_PERIOD)
        } else {
            0.0
        };

        // 1. Shimmering heat waves rising above the skillet
        let top_limit = 0;
        let rim_top = (pan_cy - pan_ry).max(1);
        for x in (pan_cx - pan_rx)..=(pan_cx + pan_rx) {
            if (x - (pan_cx - pan_rx)).rem_euclid(3) != 1 {
                continue;
            }
            for y in top_limit..rim_top {
                let h_frac = (rim_top - y) as f64 / rim_top.max(1) as f64;
                let n = value_noise2d(x as f64 * 0.22 + tn * 0.6, y as f64 * 0.38 - tn * 2.6, 131);
                let pulse = 0.5 + 0.5 * (y as f64 * 0.7 - t * 3.2 + x as f64 * 0.35).sin();
                let strength = (1.0 - h_frac * 0.75) * n * pulse;
                if strength < 0.24 {
                    continue;
                }
                let sway = ((y as f64 * 0.6 - t * 2.8 + x as f64 * 0.2).sin() * 0.8).round() as i32;
                let fg = self.heat_lut[(((1.0 - h_frac * 0.6) * h_max as f64) as usize).min(h_max)];
                let ch = if strength > 0.50 {
                    '∼'
                } else if strength > 0.35 {
                    '~'
                } else {
                    ':'
                };
                surf.set_glyph(
                    x + sway,
                    y,
                    ch,
                    Some(fg),
                    if strength > 0.48 && h_frac < 0.4 {
                        ATTR_NORMAL
                    } else {
                        ATTR_DIM
                    },
                );
            }
        }

        // 2. Burner glow beneath the cast-iron pan
        let burner_y = (pan_cy + pan_ry + 1).min(rows_u as i32 - 1);
        if burner_y > pan_cy + pan_ry {
            let b_rx = (pan_rx - 3).max(4);
            for dx in -b_rx..=b_rx {
                let x = pan_cx + dx;
                let flick = value_noise2d(dx as f64 * 0.4, tn * 5.2, 211);
                if flick > 0.28 {
                    let fg = self.burner_lut[((flick * b_max as f64) as usize).min(b_max)];
                    let ch = if flick > 0.72 {
                        '^'
                    } else if flick > 0.48 {
                        '~'
                    } else {
                        '·'
                    };
                    surf.set_glyph(
                        x,
                        burner_y,
                        ch,
                        Some(fg),
                        if flick > 0.75 { ATTR_BOLD } else { ATTR_DIM },
                    );
                }
            }
        }

        // 3. Cast-iron skillet body & rim
        for dy in -pan_ry..=pan_ry {
            let y = pan_cy + dy;
            let rel_y = dy as f64 / pan_ry.max(1) as f64;
            let row_rx =
                ((pan_rx as f64 * (1.0 - rel_y * rel_y).max(0.0).sqrt()).round() as i32).max(3);
            for dx in -row_rx..=row_rx {
                let x = pan_cx + dx;
                let h_frac = (dx + row_rx) as f64 / (2 * row_rx).max(1) as f64;
                let is_edge = dx.abs() >= row_rx - 1 || dy.abs() == pan_ry;
                if is_edge {
                    let ch = if dy == -pan_ry {
                        if dx == -row_rx {
                            '╭'
                        } else if dx == row_rx {
                            '╮'
                        } else {
                            '─'
                        }
                    } else if dy == pan_ry {
                        if dx == -row_rx {
                            '╰'
                        } else if dx == row_rx {
                            '╯'
                        } else {
                            '═'
                        }
                    } else if dx.abs() == row_rx {
                        '│'
                    } else {
                        '▓'
                    };
                    let rim_light = if dy == pan_ry || dx < 0 { 0.85 } else { 0.35 };
                    let fg = self.iron_lut[((rim_light * i_max as f64) as usize).min(i_max)];
                    let attr = if dy == pan_ry && h_frac > 0.15 && h_frac < 0.75 {
                        ATTR_BOLD
                    } else if dx > 0 && dy < 0 {
                        ATTR_DIM
                    } else {
                        ATTR_NORMAL
                    };
                    surf.set_glyph(x, y, ch, Some(fg), attr);
                } else {
                    // Oily dark skillet floor with subtle sizzle sheen
                    let sheen = value_noise2d(dx as f64 * 0.4 + tn * 1.1, dy as f64 * 0.5, 67);
                    let fg =
                        self.iron_lut[(((0.12 + 0.18 * sheen) * i_max as f64) as usize).min(i_max)];
                    let ch = if sheen > 0.78 { '·' } else { '░' };
                    surf.set_glyph(x, y, ch, Some(fg), ATTR_DIM);
                }
            }
        }

        // Cast-iron handle extending to the right
        let handle_start = pan_cx + pan_rx + 1;
        let handle_y = pan_cy;
        for i in 0..layout.handle_len {
            let hx = handle_start + i;
            let ch = if i == layout.handle_len - 1 {
                ')'
            } else if i == layout.handle_len - 2 {
                '○'
            } else {
                '═'
            };
            let fg = if i < 3 {
                self.iron_lut[i_max / 2]
            } else {
                self.iron_lut[i_max]
            };
            surf.set_glyph(
                hx,
                handle_y,
                ch,
                Some(fg),
                if i >= layout.handle_len - 3 {
                    ATTR_BOLD
                } else {
                    ATTR_NORMAL
                },
            );
        }

        // 4. Sunny-side-up Egg inside the skillet
        let sizzle_tick = tick(t, 8.0);
        let egg_rx = (pan_rx / 2 - 1).clamp(4, 7);
        let egg_ry = (pan_ry - 1).clamp(2, 3);
        for dy in -egg_ry..=egg_ry {
            for dx in -egg_rx..=egg_rx {
                let nx = dx as f64 / egg_rx as f64;
                let ny = dy as f64 / egg_ry as f64;
                let wobble = 0.16 * (dx as f64 * 0.9 + dy as f64 * 1.1 + t * 2.5).sin();
                let dist = (nx * nx + ny * ny).sqrt() + wobble;
                if dist <= 1.0 {
                    let x = layout.egg_cx + dx;
                    let y = layout.egg_cy + dy;
                    if dist < 0.42 {
                        // Golden dome yolk
                        let y_shine = (1.0 - dist / 0.42).clamp(0.0, 1.0);
                        let fg = self.yolk_lut[((y_shine * y_max as f64) as usize).min(y_max)];
                        let is_glint = dx == -1 && dy <= 0;
                        let ch = if is_glint {
                            '✦'
                        } else if dist < 0.25 {
                            '█'
                        } else {
                            '▓'
                        };
                        surf.set_glyph(x, y, ch, Some(fg), ATTR_BOLD);
                    } else if dist > 0.86 {
                        // Lacy crispy brown edge
                        let sizzle_ch = if (dx.wrapping_add(dy).wrapping_add(sizzle_tick) & 1) == 0
                        {
                            '▒'
                        } else {
                            '~'
                        };
                        surf.set_glyph(x, y, sizzle_ch, Some(self.egg_crisp), ATTR_NORMAL);
                    } else {
                        let ch = if dist > 0.72 { '▒' } else { '█' };
                        surf.set_glyph(x, y, ch, Some(self.egg_white), ATTR_NORMAL);
                    }
                }
            }
        }

        // 5. Seared burger patty on wider skillets
        if layout.has_patty {
            let p_rx = (pan_rx / 2 - 2).clamp(4, 6);
            let p_ry = (pan_ry - 1).clamp(2, 3);
            for dy in -p_ry..=p_ry {
                for dx in -p_rx..=p_rx {
                    let nx = dx as f64 / p_rx as f64;
                    let ny = dy as f64 / p_ry as f64;
                    let dist = (nx * nx + ny * ny).sqrt();
                    if dist <= 0.98 {
                        let x = layout.patty_cx + dx;
                        let y = layout.patty_cy + dy;
                        let is_sear = (dx + dy).rem_euclid(3) == 0;
                        let (ch, fg, attr) = if is_sear {
                            ('═', self.patty_sear, ATTR_DIM)
                        } else if dist < 0.55 {
                            ('▓', self.patty, ATTR_NORMAL)
                        } else {
                            ('▒', self.patty, ATTR_NORMAL)
                        };
                        surf.set_glyph(x, y, ch, Some(fg), attr);
                    }
                }
            }
        }

        // 6. Sizzling oil bubbles around food edges
        for b in 0..8 {
            let bf = b as f64;
            let phase = (t * 3.4 + bf * 0.41).rem_euclid(1.0);
            if phase < 0.75 {
                let ang = bf * TAU / 8.0 + 0.3;
                let bx = pan_cx + (ang.cos() * (pan_rx as f64 * 0.55)).round() as i32;
                let by = pan_cy + (ang.sin() * (pan_ry as f64 * 0.6)).round() as i32;
                let ch = if phase < 0.35 { 'o' } else { '°' };
                let fg = self.spark_lut[sp_max - 4];
                surf.set_glyph(bx, by, ch, Some(fg), ATTR_BOLD);
            }
        }

        // 7. Grease sparks popping outward in parabolic arcs & cooling
        for sp in &layout.sparks {
            let age = (t + sp.phase).rem_euclid(sp.period);
            if age > sp.life {
                continue;
            }
            let norm = (age / sp.life).clamp(0.0, 1.0);
            let sx = (sp.ox + sp.vx * age).round() as i32;
            let sy = (sp.oy - sp.vy0 * age + 0.5 * sp.gravity * age * age).round() as i32;
            let heat = 1.0 - smoothstep(0.0, 1.0, norm);
            let fg = self.spark_lut[((heat * sp_max as f64) as usize).min(sp_max)];
            let (ch, attr) = if norm < 0.25 {
                ('*', ATTR_BOLD)
            } else if norm < 0.55 {
                ('+', ATTR_NORMAL)
            } else if norm < 0.80 {
                ('\'', ATTR_DIM)
            } else {
                ('.', ATTR_DIM)
            };
            surf.set_glyph(sx, sy, ch, Some(fg), attr);
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(SkilletAnim::new(palette)))
}
