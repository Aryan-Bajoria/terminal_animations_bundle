use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, smoothstep, AirflowOpts, AnimError, Animation,
    AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL, BAYER4, SHADE_BLOCKS,
    TICK_PERIOD,
};
use std::f64::consts::TAU;

pub const META: AnimationMeta = AnimationMeta {
    slug: "pourover",
    title: "Coffee Pour-Over",
    description: "Relaxing pour-over ritual: pleated paper filter in a fluted V60 dripper slowly brewing golden-crema coffee into a cozy ceramic mug on a saucer, with curling steam and soft cafe warmth.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "food",
    palettes: &["espresso", "mocha", "amber"],
    palette_swatches: &[
        [(132, 68, 30), (232, 174, 104), (236, 228, 214)],
        [(144, 80, 46), (234, 182, 122), (222, 198, 176)],
        [(178, 102, 36), (248, 198, 102), (178, 206, 200)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const CYCLE_SEC: f64 = 13.5;

struct PaletteSpec {
    coffee: &'static [Rgb],
    crema: &'static [Rgb],
    mug: &'static [Rgb],
    mug_band: Rgb,
    saucer: Rgb,
    paper: &'static [Rgb],
    dripper: &'static [Rgb],
    grounds: Rgb,
    stand: Rgb,
    steam: &'static [Rgb],
    mote: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "mocha" => PaletteSpec {
            coffee: &[(44, 20, 11), (94, 48, 24), (146, 82, 46), (198, 130, 80)],
            crema: &[(172, 110, 66), (226, 174, 114), (250, 228, 194)],
            mug: &[(98, 76, 64), (172, 144, 124), (236, 218, 198)],
            mug_band: (188, 122, 82),
            saucer: (136, 104, 82),
            paper: &[(186, 166, 140), (228, 212, 188), (248, 238, 220)],
            dripper: &[(110, 88, 76), (174, 146, 128), (234, 214, 196)],
            grounds: (74, 40, 24),
            stand: (162, 116, 76),
            steam: &[(118, 102, 92), (186, 168, 152), (236, 224, 210)],
            mote: (212, 176, 132),
        },
        "amber" => PaletteSpec {
            coffee: &[(72, 34, 12), (132, 68, 20), (188, 108, 38), (232, 158, 68)],
            crema: &[(202, 140, 56), (246, 194, 96), (255, 240, 182)],
            mug: &[(72, 96, 94), (132, 168, 164), (214, 234, 228)],
            mug_band: (208, 154, 78),
            saucer: (114, 136, 134),
            paper: &[(188, 194, 190), (228, 232, 226), (248, 250, 246)],
            dripper: &[(84, 108, 112), (148, 180, 186), (224, 240, 244)],
            grounds: (92, 48, 22),
            stand: (146, 158, 164),
            steam: &[(114, 122, 120), (184, 192, 188), (234, 240, 236)],
            mote: (238, 206, 136),
        },
        _ => PaletteSpec {
            coffee: &[(36, 16, 7), (84, 42, 16), (136, 70, 30), (190, 118, 58)],
            crema: &[(166, 106, 50), (222, 162, 90), (250, 224, 176)],
            mug: &[(94, 88, 82), (174, 164, 150), (242, 234, 220)],
            mug_band: (184, 108, 68),
            saucer: (142, 116, 88),
            paper: &[(190, 178, 158), (230, 220, 202), (250, 244, 232)],
            dripper: &[(96, 112, 122), (164, 188, 202), (232, 244, 252)],
            grounds: (66, 34, 18),
            stand: (172, 136, 82),
            steam: &[(110, 108, 112), (184, 180, 176), (238, 234, 226)],
            mote: (226, 190, 126),
        },
    }
}

struct Layout {
    cols: usize,
    rows: usize,
    cx: i32,
    steam_top: i32,
    paper_top: i32,
    cone_top: i32,
    cone_tip: i32,
    cone_half_w: i32,
    drip_gap: i32,
    mug_top: i32,
    mug_bot: i32,
    mug_half_w: i32,
    saucer_y: i32,
    saucer_half_w: i32,
    handle_top: i32,
    handle_bot: i32,
    handle_ext: i32,
}

fn build_layout(cols_u: usize, rows_u: usize) -> Layout {
    let cols = cols_u as i32;
    let rows = rows_u as i32;
    let cx = cols / 2;

    // Normal-sized cozy ceramic mug proportions (width ~2.1x visual height in 1:2 cells),
    // capped so it stays tasteful and centered even on very large terminals.
    let mug_h = if rows >= 30 {
        9
    } else if rows >= 24 {
        8
    } else if rows >= 18 {
        6
    } else {
        4
    };
    let cone_h = if rows >= 28 {
        5
    } else if rows >= 20 {
        4
    } else {
        3
    };
    let drip_gap = if rows >= 26 {
        3
    } else if rows >= 16 {
        2
    } else {
        1
    };
    let has_paper_row = rows >= 15;
    let paper_rows = if has_paper_row { 1 } else { 0 };
    let steam_h = if rows >= 32 {
        7
    } else if rows >= 24 {
        5
    } else if rows >= 18 {
        3
    } else {
        1
    };

    // Total vertical span of the centered ritual (steam + paper + cone + gap + mug + saucer).
    let total_h = steam_h + paper_rows + cone_h + drip_gap + mug_h + 1;
    let start_y = ((rows - total_h) / 2).max(0);

    let steam_top = start_y;
    let paper_top = steam_top + steam_h;
    let cone_top = paper_top + paper_rows;
    let cone_tip = (cone_top + cone_h - 1).min((rows - 6).max(cone_top + 1));
    let mug_top = (cone_tip + drip_gap + 1).min((rows - 4).max(cone_tip + 1));
    let mug_bot = (mug_top + mug_h - 1).min((rows - 2).max(mug_top + 2));
    let saucer_y = (mug_bot + 1).min(rows - 1);

    // Normal mug width: ~2.1x mug_h in columns (half-width ≈ mug_h + 1), never over-wide.
    let max_hw = ((cols - 14) / 2).max(5);
    let ideal_hw = (mug_h + 1).clamp(6, 11);
    let mug_half_w = ideal_hw.min(max_hw);

    // Flared V60 dripper slightly narrower than the mug body so it sits naturally above it.
    let cone_half_w = (mug_half_w - 1).clamp(4, 10);
    let saucer_half_w = (mug_half_w + 4).min((cols - 4) / 2);

    // Classic D-handle centered vertically on the mug's right wall.
    let actual_mug_h = (mug_bot - mug_top + 1).max(3);
    let handle_top = mug_top + if actual_mug_h >= 6 { 1 } else { 0 };
    let handle_bot = mug_bot
        - if actual_mug_h >= 7 {
            2
        } else if actual_mug_h >= 5 {
            1
        } else {
            0
        };
    let handle_ext = (if mug_half_w >= 9 { 4 } else { 3 }).min((cols - cx - mug_half_w - 2).max(2));

    Layout {
        cols: cols_u,
        rows: rows_u,
        cx,
        steam_top,
        paper_top,
        cone_top,
        cone_tip,
        cone_half_w,
        drip_gap,
        mug_top,
        mug_bot,
        mug_half_w,
        saucer_y,
        saucer_half_w,
        handle_top,
        handle_bot,
        handle_ext,
    }
}

struct PourOverAnim {
    coffee_lut: Vec<Rgb>,
    crema_lut: Vec<Rgb>,
    mug_lut: Vec<Rgb>,
    paper_lut: Vec<Rgb>,
    dripper_lut: Vec<Rgb>,
    steam_lut: Vec<Rgb>,
    mug_band: Rgb,
    saucer: Rgb,
    grounds: Rgb,
    stand: Rgb,
    mote: Rgb,
    cached_layout: Option<Layout>,
}

impl PourOverAnim {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        Self {
            coffee_lut: build_oklab_lut(spec.coffee, 48),
            crema_lut: build_oklab_lut(spec.crema, 24),
            mug_lut: build_oklab_lut(spec.mug, 32),
            paper_lut: build_oklab_lut(spec.paper, 16),
            dripper_lut: build_oklab_lut(spec.dripper, 24),
            steam_lut: build_oklab_lut(spec.steam, 24),
            mug_band: spec.mug_band,
            saucer: spec.saucer,
            grounds: spec.grounds,
            stand: spec.stand,
            mote: spec.mote,
            cached_layout: None,
        }
    }
}

impl Animation for PourOverAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        let cols_u = surf.cols;
        let rows_u = surf.rows;
        if cols_u < 16 || rows_u < 10 {
            return;
        }

        let t = if t.is_finite() {
            t.rem_euclid(TICK_PERIOD)
        } else {
            0.0
        };

        let layout = match &self.cached_layout {
            Some(l) if l.cols == cols_u && l.rows == rows_u => l,
            _ => self.cached_layout.insert(build_layout(cols_u, rows_u)),
        };

        let cx = layout.cx;
        let c_max = self.coffee_lut.len() - 1;
        let cr_max = self.crema_lut.len() - 1;
        let m_max = self.mug_lut.len() - 1;
        let p_max = self.paper_lut.len() - 1;
        let d_max = self.dripper_lut.len() - 1;
        let s_max = self.steam_lut.len() - 1;

        // Meditative, unhurried pour-over rhythm:
        // 0..10.2s gentle steady brew -> 10.2..12.0s warm steaming rest -> 12.0..13.5s soft reset.
        let cycle_t = t.rem_euclid(CYCLE_SEC);
        let fill_frac = if cycle_t < 10.2 {
            let p = cycle_t / 10.2;
            0.06 + 0.86 * (0.4 * smoothstep(0.0, 1.0, p) + 0.6 * p)
        } else if cycle_t < 12.0 {
            0.92
        } else {
            let drain = smoothstep(12.0, CYCLE_SEC, cycle_t);
            0.92 * (1.0 - drain) + 0.06 * drain
        };
        let is_dripping = cycle_t < 10.45;

        // 0. Subtle warm cafe dust motes drifting lazily in quiet space (only on roomy screens)
        if cols_u >= 44 && rows_u >= 18 {
            let n_motes = 8i32;
            for i in 0..n_motes {
                let side = if (i & 1) == 0 { -1 } else { 1 };
                let dist = layout.saucer_half_w + 4 + (hash2d(i, 3, 709) * 14.0) as i32;
                let base_y = layout.steam_top
                    + (hash2d(i, 11, 709) * (layout.saucer_y - layout.steam_top).max(1) as f64)
                        as i32;
                let phase = hash2d(i, 23, 709) * TAU;
                let glow = 0.5 + 0.5 * (t * 0.75 + phase).sin();
                if glow > 0.55 {
                    let dx = ((t * 0.45 + phase).sin() * 1.4).round() as i32;
                    let dy = ((t * 0.35 + phase * 1.3).cos() * 0.9).round() as i32;
                    let mx = cx + side * dist + dx;
                    let my = base_y + dy;
                    if mx >= 1 && mx < cols_u as i32 - 1 && my >= 0 && my < layout.saucer_y {
                        let ch = if glow > 0.86 { '∘' } else { '·' };
                        let fg = lerp_rgb(self.steam_lut[0], self.mote, (glow - 0.55) / 0.45);
                        surf.set_glyph(mx, my, ch, Some(fg), ATTR_DIM);
                    }
                }
            }
        }

        // 1. Minimalist walnut/brass pour-over stand (clean slim arc on the left)
        let stand_x = cx - layout.saucer_half_w - 2;
        if stand_x >= 1 {
            let collar_y = layout.cone_tip;
            for y in collar_y..=layout.saucer_y {
                let ch = if y == collar_y {
                    '╭'
                } else if y == layout.saucer_y {
                    '╰'
                } else {
                    '│'
                };
                surf.set_glyph(
                    stand_x,
                    y,
                    ch,
                    Some(self.stand),
                    if y == collar_y { ATTR_NORMAL } else { ATTR_DIM },
                );
            }
            for x in (stand_x + 1)..=(cx - 3) {
                surf.set_glyph(x, collar_y, '─', Some(self.stand), ATTR_NORMAL);
            }
            for x in (stand_x + 1)..(cx - layout.saucer_half_w) {
                surf.set_glyph(x, layout.saucer_y, '─', Some(self.stand), ATTR_DIM);
            }
        }

        // 2. Silky, slow-curling aroma & steam ribbons rising above the blooming filter
        let steam_rows = (layout.paper_top - layout.steam_top).max(0);
        if steam_rows > 0 {
            let n_ribbons = if layout.cone_half_w >= 7 { 3 } else { 2 };
            for r in 0..n_ribbons {
                let base_dx = if n_ribbons == 3 {
                    (r - 1) * 3
                } else {
                    if r == 0 {
                        -2
                    } else {
                        2
                    }
                };
                let phase = hash2d(r, 19, 401) * TAU;
                for sy in 0..steam_rows {
                    let y = layout.paper_top - 1 - sy;
                    let height_frac = sy as f64 / steam_rows.max(1) as f64;
                    // Gentle, slow upward drift with soft harmonic sway
                    let flow = sy as f64 * 0.72 - t * 1.45 + phase;
                    let sway = (flow.sin() * (0.9 + height_frac * 0.9)
                        + (flow * 0.55 + 1.1).cos() * 0.45)
                        .round() as i32;
                    let strength = (0.5 + 0.5 * (flow * 1.15).cos()) * (1.0 - height_frac * 0.68);
                    if strength > 0.24 {
                        let fg = self.steam_lut[((strength * s_max as f64) as usize).min(s_max)];
                        let slope = flow.cos();
                        let ch = if height_frac > 0.72 {
                            if strength > 0.42 {
                                '·'
                            } else {
                                '˙'
                            }
                        } else if slope > 0.32 {
                            '('
                        } else if slope < -0.32 {
                            ')'
                        } else {
                            '~'
                        };
                        let attr = if strength > 0.68 && height_frac < 0.35 {
                            ATTR_NORMAL
                        } else {
                            ATTR_DIM
                        };
                        surf.set_glyph(cx + base_dx + sway, y, ch, Some(fg), attr);
                    }
                }
            }
        }

        // 3. Pleated Paper Filter + Sculpted Fluted V60 Ceramic Dripper
        // 3a. Delicate unbleached pleated paper filter peeking gracefully above the dripper rim
        if layout.paper_top < layout.cone_top {
            let prx = (layout.cone_half_w - 1).max(2);
            for dx in -prx..=prx {
                let x = cx + dx;
                let norm = (dx as f64 + prx as f64) / (2.0 * prx as f64).max(1.0);
                let paper_fg =
                    self.paper_lut[(((1.0 - norm * 0.55) * p_max as f64) as usize).min(p_max)];
                if dx == -prx {
                    surf.set_glyph(
                        x,
                        layout.paper_top,
                        '╱',
                        Some(self.paper_lut[p_max]),
                        ATTR_BOLD,
                    );
                } else if dx == prx {
                    surf.set_glyph(
                        x,
                        layout.paper_top,
                        '╲',
                        Some(self.paper_lut[p_max / 2]),
                        ATTR_NORMAL,
                    );
                } else {
                    // Blooming golden crema softly glowing inside the pleated paper cone
                    let center_dist = (dx.abs() as f64 / prx.max(1) as f64).clamp(0.0, 1.0);
                    let bloom = 0.5 + 0.5 * (dx as f64 * 0.65 + t * 1.4 - center_dist * 1.6).sin();
                    if dx.abs() <= prx - 2 && bloom > 0.38 {
                        let fg = self.crema_lut[((bloom * cr_max as f64) as usize).min(cr_max)];
                        let ch = if bloom > 0.78 {
                            '~'
                        } else if bloom > 0.58 {
                            '∘'
                        } else {
                            '·'
                        };
                        surf.set_glyph(
                            x,
                            layout.paper_top,
                            ch,
                            Some(fg),
                            if bloom > 0.78 { ATTR_BOLD } else { ATTR_NORMAL },
                        );
                    } else {
                        // Crisp pleated paper rim wave
                        let ch = if (dx + prx).rem_euclid(2) == 0 {
                            '╲'
                        } else {
                            '╱'
                        };
                        surf.set_glyph(x, layout.paper_top, ch, Some(paper_fg), ATTR_DIM);
                    }
                }
            }
        }

        // 3b. Ribbed ceramic V60 dripper cone with flared lip, spiral flutes, side ear, and collar ring
        let cone_h = (layout.cone_tip - layout.cone_top).max(1);
        for y in layout.cone_top..=layout.cone_tip {
            let rel = (y - layout.cone_top) as f64 / cone_h as f64;
            let rx = ((layout.cone_half_w as f64 * (1.0 - rel * 0.78)).round() as i32).max(2);

            if y == layout.cone_top {
                // Flared ceramic V60 top rim + glowing blooming coffee bed
                surf.set_glyph(
                    cx - rx - 1,
                    y,
                    '╭',
                    Some(self.dripper_lut[d_max]),
                    ATTR_BOLD,
                );
                surf.set_glyph(
                    cx + rx + 1,
                    y,
                    '╮',
                    Some(self.dripper_lut[d_max / 3]),
                    ATTR_NORMAL,
                );
                // Small ceramic dripper ear-handle on the right of the cone
                if cx + rx + 2 < cols_u as i32 - 1 {
                    surf.set_glyph(
                        cx + rx + 2,
                        y,
                        '╮',
                        Some(self.dripper_lut[d_max / 2]),
                        ATTR_DIM,
                    );
                }
                for dx in -rx..=rx {
                    let x = cx + dx;
                    if dx == -rx {
                        surf.set_glyph(x, y, '━', Some(self.dripper_lut[d_max]), ATTR_BOLD);
                    } else if dx == rx {
                        surf.set_glyph(x, y, '━', Some(self.dripper_lut[d_max / 2]), ATTR_NORMAL);
                    } else {
                        // Warm blooming crema surface inside the dripper rim
                        let swirl = 0.5 + 0.5 * (dx as f64 * 0.7 - t * 1.6).sin();
                        let fg = lerp_rgb(
                            self.coffee_lut[c_max],
                            self.crema_lut[cr_max],
                            0.35 + 0.65 * swirl,
                        );
                        let ch = if swirl > 0.72 {
                            '~'
                        } else if swirl > 0.42 {
                            '░'
                        } else {
                            '▒'
                        };
                        surf.set_glyph(
                            x,
                            y,
                            ch,
                            Some(fg),
                            if swirl > 0.72 { ATTR_BOLD } else { ATTR_NORMAL },
                        );
                    }
                }
                continue;
            }

            if y == layout.cone_tip {
                // Sleek flat ceramic dripper base collar + central drip spout
                let base_w = (layout.cone_half_w - 2).clamp(3, 6);
                for dx in -base_w..=base_w {
                    let x = cx + dx;
                    let ch = if dx == -base_w {
                        '╰'
                    } else if dx == base_w {
                        '╯'
                    } else if dx == -1 {
                        '╲'
                    } else if dx == 1 {
                        '╱'
                    } else if dx == 0 {
                        '▼'
                    } else {
                        '━'
                    };
                    let fg = if dx == 0 {
                        if is_dripping {
                            self.crema_lut[cr_max]
                        } else {
                            self.coffee_lut[c_max / 2]
                        }
                    } else if dx < 0 {
                        self.dripper_lut[d_max]
                    } else {
                        self.dripper_lut[d_max / 2]
                    };
                    let attr = if dx < 0 || (dx == 0 && is_dripping) {
                        ATTR_BOLD
                    } else {
                        ATTR_NORMAL
                    };
                    surf.set_glyph(x, y, ch, Some(fg), attr);
                }
                continue;
            }

            // Fluted ceramic dripper walls with subtle spiral V60 ribs and soft curved shading
            for dx in -rx..=rx {
                let x = cx + dx;
                if dx == -rx {
                    surf.set_glyph(x, y, '╲', Some(self.dripper_lut[d_max]), ATTR_BOLD);
                } else if dx == rx {
                    surf.set_glyph(x, y, '╱', Some(self.dripper_lut[d_max / 3]), ATTR_DIM);
                } else {
                    let norm = (dx as f64 + rx as f64) / (2.0 * rx as f64).max(1.0);
                    let rib = (dx + (y - layout.cone_top)).rem_euclid(3);
                    if rib == 0 {
                        // Raised ceramic spiral flute catching warm specular highlight
                        let lit = (1.0 - norm * 0.72).clamp(0.15, 1.0);
                        let fg = self.dripper_lut[((lit * d_max as f64) as usize).min(d_max)];
                        let ch = if dx < 0 {
                            '╲'
                        } else if dx > 0 {
                            '╱'
                        } else {
                            '│'
                        };
                        surf.set_glyph(
                            x,
                            y,
                            ch,
                            Some(fg),
                            if dx <= -rx / 2 {
                                ATTR_BOLD
                            } else {
                                ATTR_NORMAL
                            },
                        );
                    } else {
                        // Recessed ceramic groove / warm paper-lined shadow
                        let lit = (0.72 - norm * 0.52).clamp(0.12, 0.85);
                        let fg = lerp_rgb(
                            self.grounds,
                            self.dripper_lut[((lit * d_max as f64) as usize).min(d_max)],
                            0.62,
                        );
                        let ch = if rib == 1 { '░' } else { '▒' };
                        surf.set_glyph(x, y, ch, Some(fg), ATTR_DIM);
                    }
                }
            }
            // Lower end of the little dripper ear-handle on row cone_top + 1
            if y == layout.cone_top + 1 && cx + rx + 2 < cols_u as i32 - 1 {
                surf.set_glyph(
                    cx + rx + 2,
                    y,
                    '╯',
                    Some(self.dripper_lut[d_max / 3]),
                    ATTR_DIM,
                );
            }
        }

        // 4. Normal-Sized Sculpted Ceramic Coffee Mug
        let mw = layout.mug_half_w;
        let inner_top = layout.mug_top + 1;
        let inner_bot = layout.mug_bot - 1;
        let inner_span = (inner_bot - inner_top + 1).max(1) as f64;
        let surface_y_f = inner_bot as f64 - fill_frac * (inner_span - 0.35);
        let surface_y = (surface_y_f.round() as i32).clamp(inner_top, inner_bot);

        // Slow, hypnotic falling droplets from dripper spout to coffee surface
        let drop_rate = 1.05; // calm, meditative drops per second
        let drop_impact = (t * drop_rate * TAU).sin();
        if is_dripping {
            let fall_dist = (surface_y - layout.cone_tip).max(1) as f64;
            let n_drops = if layout.drip_gap >= 3 { 2 } else { 1 };
            for d in 0..n_drops {
                let d_phase = (t * drop_rate + d as f64 / n_drops as f64).rem_euclid(1.0);
                // Smooth gravity easing: hangs briefly at spout, then glides cleanly down
                let ease = d_phase * d_phase;
                let dy = layout.cone_tip + 1 + (ease * fall_dist).round() as i32;
                if dy > layout.cone_tip && dy < surface_y {
                    let fg = if d_phase < 0.36 {
                        self.crema_lut[cr_max]
                    } else {
                        self.coffee_lut[c_max]
                    };
                    let ch = if d_phase < 0.30 {
                        '●'
                    } else if d_phase < 0.72 {
                        '│'
                    } else {
                        '╷'
                    };
                    surf.set_glyph(
                        cx,
                        dy,
                        ch,
                        Some(fg),
                        if d_phase < 0.45 {
                            ATTR_BOLD
                        } else {
                            ATTR_NORMAL
                        },
                    );
                }
            }
        }

        // Soft warm steam wisps curling off the mug rim once it fills past 35%
        if fill_frac > 0.35 && layout.mug_top > layout.cone_tip + 1 {
            let warmth = ((fill_frac - 0.35) / 0.57).clamp(0.0, 1.0);
            for side in [-1i32, 1i32] {
                let base_x = cx + side * (mw - 2).max(2);
                let y = layout.mug_top - 1;
                let phase = if side < 0 { 0.7 } else { 2.9 };
                let wisp = 0.5 + 0.5 * (t * 1.35 + phase).sin();
                if wisp * warmth > 0.36 {
                    let sway = ((t * 1.1 + phase).cos() * 0.6).round() as i32;
                    let fg = self.steam_lut[((wisp * warmth * s_max as f64) as usize).min(s_max)];
                    let ch = if wisp > 0.68 { '~' } else { '·' };
                    surf.set_glyph(base_x + sway, y, ch, Some(fg), ATTR_DIM);
                }
            }
        }

        // Render normal-sized ceramic mug row by row
        let mug_h = (layout.mug_bot - layout.mug_top + 1).max(3);
        let band_row = layout.mug_top + mug_h / 2;

        for y in layout.mug_top..=layout.mug_bot {
            let is_top = y == layout.mug_top;
            let is_bot = y == layout.mug_bot;

            // Rounded ceramic rim
            if is_top {
                for dx in -mw..=mw {
                    let x = cx + dx;
                    if dx == -mw {
                        surf.set_glyph(x, y, '╭', Some(self.mug_lut[m_max]), ATTR_BOLD);
                    } else if dx == mw {
                        surf.set_glyph(x, y, '╮', Some(self.mug_lut[m_max / 3]), ATTR_NORMAL);
                    } else {
                        let norm = (dx as f64 + mw as f64) / (2.0 * mw as f64);
                        let fg = self.mug_lut
                            [(((1.0 - norm * 0.62) * m_max as f64) as usize).min(m_max)];
                        let ch = if dx == 0 && is_dripping { '·' } else { '━' };
                        surf.set_glyph(
                            x,
                            y,
                            ch,
                            Some(fg),
                            if dx < 0 { ATTR_BOLD } else { ATTR_NORMAL },
                        );
                    }
                }
                continue;
            }

            // Gently tapered rounded mug bottom
            if is_bot {
                for dx in -mw..=mw {
                    let x = cx + dx;
                    let ch = if dx == -mw {
                        '╰'
                    } else if dx == mw {
                        '╯'
                    } else {
                        '━'
                    };
                    let norm = (dx as f64 + mw as f64) / (2.0 * mw as f64);
                    let fg =
                        self.mug_lut[(((0.95 - norm * 0.66) * m_max as f64) as usize).min(m_max)];
                    surf.set_glyph(
                        x,
                        y,
                        ch,
                        Some(fg),
                        if dx < -mw / 2 {
                            ATTR_BOLD
                        } else if dx > mw / 2 {
                            ATTR_DIM
                        } else {
                            ATTR_NORMAL
                        },
                    );
                }
                continue;
            }

            // Mug body: glazed stoneware walls + rising coffee & golden crema meniscus
            for dx in -mw..=mw {
                let x = cx + dx;
                if dx == -mw {
                    surf.set_glyph(x, y, '┃', Some(self.mug_lut[m_max]), ATTR_BOLD);
                    continue;
                }
                if dx == mw {
                    surf.set_glyph(x, y, '┃', Some(self.mug_lut[m_max / 3]), ATTR_DIM);
                    continue;
                }
                if dx == -mw + 1 {
                    let fg = if y == band_row {
                        lerp_rgb(self.mug_band, self.mug_lut[m_max], 0.45)
                    } else {
                        self.mug_lut[m_max]
                    };
                    surf.set_glyph(
                        x,
                        y,
                        '▒',
                        Some(fg),
                        if y % 2 == 0 { ATTR_BOLD } else { ATTR_NORMAL },
                    );
                    continue;
                }
                if dx == mw - 1 {
                    let fg = if y == band_row {
                        lerp_rgb(self.mug_band, self.mug_lut[0], 0.45)
                    } else {
                        self.mug_lut[m_max / 4]
                    };
                    surf.set_glyph(x, y, '░', Some(fg), ATTR_DIM);
                    continue;
                }

                if y > surface_y {
                    // Rich coffee depth gradient with subtle Bayer dithering
                    let depth = (y - surface_y) as f64 / (inner_bot - surface_y).max(1) as f64;
                    let horiz = (dx as f64 / (mw - 1).max(1) as f64).abs();
                    let band_glow = if y == band_row && mw >= 7 { 0.06 } else { 0.0 };
                    let intensity =
                        (0.86 - depth * 0.56 - horiz * 0.16 + (1.0 - fill_frac) * 0.20 + band_glow)
                            .clamp(0.05, 0.98);
                    let dither = BAYER4[(y as usize) & 3][(x as usize) & 3] * 0.14;
                    let shade_val = (intensity + dither).clamp(0.0, 1.0);
                    let fg = self.coffee_lut[((shade_val * c_max as f64) as usize).min(c_max)];
                    let s_idx = ((shade_val * 3.0 + 1.35) as usize).clamp(1, 4);
                    let ch = SHADE_BLOCKS[s_idx];
                    let attr = if depth > 0.68 {
                        ATTR_DIM
                    } else if horiz < 0.22 && depth < 0.28 {
                        ATTR_BOLD
                    } else {
                        ATTR_NORMAL
                    };
                    surf.set_glyph(x, y, ch, Some(fg), attr);
                } else if y == surface_y {
                    // Calm concentric crema ripples expanding from center drop impact
                    let ripple = 0.5 + 0.5 * (dx.abs() as f64 * 0.85 - t * 3.2).sin();
                    let splash = is_dripping && dx.abs() <= 1 && drop_impact > 0.35;
                    let fg = lerp_rgb(
                        self.coffee_lut[c_max],
                        self.crema_lut[cr_max],
                        0.50 + 0.50 * ripple,
                    );
                    let ch = if splash {
                        '≈'
                    } else if ripple > 0.56 {
                        '~'
                    } else {
                        '▄'
                    };
                    surf.set_glyph(x, y, ch, Some(fg), ATTR_BOLD);
                } else {
                    // Warm empty stoneware interior
                    let horiz = dx as f64 / (mw - 1).max(1) as f64;
                    let glaze = (0.58 - horiz * 0.28).clamp(0.15, 0.88);
                    if y == band_row {
                        let fg = lerp_rgb(self.mug_band, self.mug_lut[m_max], 0.25);
                        surf.set_glyph(x, y, '─', Some(fg), ATTR_NORMAL);
                    } else if dx == -mw + 2 && y % 2 == 1 {
                        surf.set_glyph(x, y, '│', Some(self.mug_lut[m_max]), ATTR_DIM);
                    } else if (x + y).rem_euclid(6) == 0 && glaze > 0.50 {
                        let fg = self.mug_lut[((glaze * m_max as f64) as usize).min(m_max)];
                        surf.set_glyph(x, y, '·', Some(fg), ATTR_DIM);
                    }
                }
            }
        }

        // 5. Balanced D-shaped ceramic handle on the right wall
        if layout.handle_bot > layout.handle_top {
            let hx_outer = cx + mw + layout.handle_ext;
            for y in layout.handle_top..=layout.handle_bot {
                let is_htop = y == layout.handle_top;
                let is_hbot = y == layout.handle_bot;
                if is_htop || is_hbot {
                    let fg = if is_htop {
                        self.mug_lut[m_max]
                    } else {
                        self.mug_lut[m_max / 3]
                    };
                    let attr = if is_htop { ATTR_BOLD } else { ATTR_NORMAL };
                    for x in (cx + mw + 1)..hx_outer {
                        surf.set_glyph(x, y, '━', Some(fg), attr);
                    }
                    surf.set_glyph(hx_outer, y, if is_htop { '╮' } else { '╯' }, Some(fg), attr);
                } else {
                    surf.set_glyph(
                        hx_outer,
                        y,
                        '┃',
                        Some(self.mug_lut[(m_max * 2) / 3]),
                        ATTR_NORMAL,
                    );
                    if layout.handle_ext >= 4 {
                        surf.set_glyph(
                            hx_outer - 1,
                            y,
                            '│',
                            Some(self.mug_lut[m_max / 4]),
                            ATTR_DIM,
                        );
                    }
                }
            }
            surf.set_glyph(
                cx + mw,
                layout.handle_top,
                '┳',
                Some(self.mug_lut[(m_max * 2) / 3]),
                ATTR_NORMAL,
            );
            surf.set_glyph(
                cx + mw,
                layout.handle_bot,
                '┻',
                Some(self.mug_lut[m_max / 3]),
                ATTR_DIM,
            );
        }

        // 6. Ceramic saucer + subtle cozy wooden table line & soft shadow
        let sw = layout.saucer_half_w;
        for dx in -sw..=sw {
            let x = cx + dx;
            let ch = if dx == -sw {
                '╰'
            } else if dx == sw {
                '╯'
            } else if dx.abs() <= mw {
                '═'
            } else {
                '─'
            };
            let fg = if dx < -mw / 2 {
                lerp_rgb(self.saucer, self.mug_lut[m_max], 0.35)
            } else {
                self.saucer
            };
            let attr = if dx.abs() <= mw {
                ATTR_NORMAL
            } else {
                ATTR_DIM
            };
            surf.set_glyph(x, layout.saucer_y, ch, Some(fg), attr);
        }
        // Subtle tabletop ground line extending softly on wider screens
        let table_ext = (sw + 6).min((cols_u as i32 - 4) / 2);
        for dx in (sw + 1)..=table_ext {
            let fade = 1.0 - (dx - sw) as f64 / (table_ext - sw + 1).max(1) as f64;
            let ch = if fade > 0.45 { '─' } else { '·' };
            if cx - dx > stand_x || stand_x < 1 {
                surf.set_glyph(cx - dx, layout.saucer_y, ch, Some(self.saucer), ATTR_DIM);
            }
            surf.set_glyph(cx + dx, layout.saucer_y, ch, Some(self.saucer), ATTR_DIM);
        }
        if layout.saucer_y + 1 < rows_u as i32 {
            let shadow_y = layout.saucer_y + 1;
            for dx in -(sw - 1)..=(sw - 1) {
                if dx.rem_euclid(2) == 0 {
                    surf.set_glyph(cx + dx, shadow_y, '·', Some(self.saucer), ATTR_DIM);
                }
            }
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(PourOverAnim::new(palette)))
}
