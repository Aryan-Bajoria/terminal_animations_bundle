use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, smoothstep, AirflowOpts, AnimError, Animation,
    AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL, BAYER4, SHADE_BLOCKS,
    TICK_PERIOD,
};
use std::f64::consts::TAU;

pub const META: AnimationMeta = AnimationMeta {
    slug: "pourover",
    title: "Coffee Pour-Over",
    description: "Cozy ceramic pour-over mug resting on a saucer as dark roasted coffee drips steadily from a ribbed cone dripper with blooming crema, steam wisps, and warm glaze shading.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "food",
    palettes: &["espresso", "mocha", "amber"],
    palette_swatches: &[
        [(138, 72, 32), (222, 162, 92), (226, 214, 198)],
        [(148, 84, 48), (228, 174, 114), (218, 198, 178)],
        [(176, 98, 34), (246, 192, 92), (176, 202, 212)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const CYCLE_SEC: f64 = 7.6;

struct PaletteSpec {
    coffee: &'static [Rgb],
    crema: &'static [Rgb],
    mug: &'static [Rgb],
    mug_band: Rgb,
    saucer: Rgb,
    dripper: &'static [Rgb],
    grounds: Rgb,
    stand: Rgb,
    aroma: &'static [Rgb],
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "mocha" => PaletteSpec {
            coffee: &[(46, 22, 12), (98, 50, 26), (148, 84, 48), (196, 128, 78)],
            crema: &[(168, 106, 62), (222, 168, 108), (248, 224, 188)],
            mug: &[(98, 78, 66), (168, 142, 122), (232, 214, 196)],
            mug_band: (186, 124, 82),
            saucer: (132, 102, 82),
            dripper: &[(112, 96, 86), (178, 158, 142), (238, 226, 212)],
            grounds: (76, 42, 26),
            stand: (158, 112, 74),
            aroma: &[(116, 98, 86), (194, 172, 152)],
        },
        "amber" => PaletteSpec {
            coffee: &[(74, 34, 12), (134, 68, 20), (186, 106, 36), (228, 152, 62)],
            crema: &[(198, 136, 52), (244, 188, 88), (255, 236, 172)],
            mug: &[(76, 94, 104), (136, 166, 178), (218, 234, 240)],
            mug_band: (206, 146, 72),
            saucer: (116, 132, 142),
            dripper: &[(88, 106, 118), (154, 180, 196), (228, 242, 248)],
            grounds: (92, 48, 22),
            stand: (146, 156, 168),
            aroma: &[(116, 112, 104), (198, 188, 172)],
        },
        _ => PaletteSpec {
            coffee: &[(38, 18, 8), (88, 44, 18), (138, 72, 32), (188, 116, 56)],
            crema: &[(162, 104, 48), (216, 154, 84), (248, 218, 168)],
            mug: &[(92, 86, 82), (168, 158, 146), (238, 230, 216)],
            mug_band: (182, 108, 68),
            saucer: (136, 112, 86),
            dripper: &[(98, 116, 130), (162, 192, 210), (232, 246, 255)],
            grounds: (68, 36, 18),
            stand: (168, 132, 78),
            aroma: &[(108, 106, 112), (192, 188, 184)],
        },
    }
}

struct Layout {
    cols: usize,
    rows: usize,
    cx: i32,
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

    let aroma_h = if rows >= 24 {
        4
    } else if rows >= 18 {
        3
    } else {
        1
    };
    let cone_h = ((rows as f64 * 0.22).round() as i32).clamp(3, 7);
    let drip_gap = if rows >= 24 {
        4
    } else if rows >= 16 {
        3
    } else {
        2
    };

    let cone_top = aroma_h;
    let max_tip = (rows - 7).max(cone_top + 1);
    let cone_tip = (cone_top + cone_h - 1).clamp(cone_top + 1, max_tip);
    let mug_top = (cone_tip + drip_gap).min((rows - 5).max(cone_tip + 1));
    let saucer_y = (rows - 2).max(mug_top + 3);
    let mug_bot = (saucer_y - 1).max(mug_top + 2);

    // Wide, stout ceramic mug proportions (accounting for 1:2 terminal cell aspect ratio).
    let max_hw = ((cols - 12) / 2).max(5);
    let mug_half_w = ((cols as f64 * 0.14).round() as i32)
        .clamp(6, 15)
        .min(max_hw);
    let cone_half_w = (mug_half_w - 1).clamp(4, 12);
    let saucer_half_w = (mug_half_w + 4).min((cols - 4) / 2);

    let mug_h = (mug_bot - mug_top + 1).max(3);
    let handle_top = mug_top + if mug_h >= 6 { 1 } else { 0 };
    let handle_bot = mug_bot - if mug_h >= 6 { 1 } else { 0 };
    let handle_ext =
        (if mug_half_w >= 11 { 5 } else { 4 }).min((cols - cx - mug_half_w - 2).max(2));

    Layout {
        cols: cols_u,
        rows: rows_u,
        cx,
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
    dripper_lut: Vec<Rgb>,
    aroma_lut: Vec<Rgb>,
    mug_band: Rgb,
    saucer: Rgb,
    grounds: Rgb,
    stand: Rgb,
    cached_layout: Option<Layout>,
}

impl PourOverAnim {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        Self {
            coffee_lut: build_oklab_lut(spec.coffee, 48),
            crema_lut: build_oklab_lut(spec.crema, 24),
            mug_lut: build_oklab_lut(spec.mug, 32),
            dripper_lut: build_oklab_lut(spec.dripper, 24),
            aroma_lut: build_oklab_lut(spec.aroma, 16),
            mug_band: spec.mug_band,
            saucer: spec.saucer,
            grounds: spec.grounds,
            stand: spec.stand,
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
        let d_max = self.dripper_lut.len() - 1;
        let a_max = self.aroma_lut.len() - 1;

        let cycle_t = t.rem_euclid(CYCLE_SEC);
        let fill_frac = if cycle_t < 5.9 {
            0.06 + 0.88 * smoothstep(0.0, 5.9, cycle_t) * 0.35 + 0.88 * (cycle_t / 5.9) * 0.65
        } else if cycle_t < 6.75 {
            0.94
        } else {
            let drain = smoothstep(6.75, CYCLE_SEC, cycle_t);
            0.94 * (1.0 - drain) + 0.06 * drain
        };
        let is_dripping = cycle_t < 6.15;

        // 1. Minimalist brass/walnut pour-over stand (on wider terminals)
        let stand_x = cx - layout.saucer_half_w - 1;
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
            for x in (stand_x + 1)..=(cx - 2) {
                surf.set_glyph(x, collar_y, '─', Some(self.stand), ATTR_NORMAL);
            }
            for x in (stand_x + 1)..(cx - layout.saucer_half_w) {
                surf.set_glyph(x, layout.saucer_y, '─', Some(self.stand), ATTR_DIM);
            }
        }

        // 2. Cozy aroma wisps curling above the cone filter
        let n_wisps = if layout.cone_half_w >= 8 { 5 } else { 3 };
        for w in 0..n_wisps {
            let offset = (w - n_wisps / 2) * 2;
            let phase = hash2d(w, 17, 401) * TAU;
            for y in 0..layout.cone_top {
                let rise = (layout.cone_top - 1 - y) as f64 / layout.cone_top.max(1) as f64;
                let wave = 0.5 + 0.5 * (y as f64 * 0.85 - t * 2.6 + phase).sin();
                let fade = 1.0 - rise * 0.35;
                if wave * fade > 0.30 {
                    let sway = ((y as f64 * 0.65 - t * 1.9 + phase).sin() * 1.1).round() as i32;
                    let fg = self.aroma_lut[((wave * fade * a_max as f64) as usize).min(a_max)];
                    let ch = if wave > 0.74 {
                        '~'
                    } else if wave > 0.52 {
                        if ((y + w) & 1) == 0 {
                            '('
                        } else {
                            ')'
                        }
                    } else {
                        '·'
                    };
                    surf.set_glyph(cx + offset + sway, y, ch, Some(fg), ATTR_DIM);
                }
            }
        }

        // 3. Ribbed V-cone filter dripper & blooming coffee bed
        let cone_h = (layout.cone_tip - layout.cone_top).max(1);
        for y in layout.cone_top..=layout.cone_tip {
            let rel = (y - layout.cone_top) as f64 / cone_h as f64;
            let rx = ((layout.cone_half_w as f64 * (1.0 - rel * 0.82)).round() as i32).max(1);
            if y == layout.cone_tip {
                surf.set_glyph(cx - 2, y, '─', Some(self.dripper_lut[d_max / 2]), ATTR_DIM);
                surf.set_glyph(cx - 1, y, '╲', Some(self.dripper_lut[d_max]), ATTR_BOLD);
                surf.set_glyph(cx, y, '▼', Some(self.coffee_lut[c_max / 2]), ATTR_NORMAL);
                surf.set_glyph(cx + 1, y, '╱', Some(self.dripper_lut[d_max / 2]), ATTR_DIM);
                surf.set_glyph(cx + 2, y, '─', Some(self.dripper_lut[d_max / 2]), ATTR_DIM);
                continue;
            }
            for dx in -rx..=rx {
                let x = cx + dx;
                if dx == -rx {
                    surf.set_glyph(x, y, '╲', Some(self.dripper_lut[d_max]), ATTR_BOLD);
                } else if dx == rx {
                    surf.set_glyph(x, y, '╱', Some(self.dripper_lut[d_max / 2]), ATTR_DIM);
                } else if y == layout.cone_top {
                    // Swirling blooming crema foam at top of the dripper
                    let dist = (dx.abs() as f64 / rx.max(1) as f64).clamp(0.0, 1.0);
                    let swirl = 0.5 + 0.5 * (dx as f64 * 0.75 + t * 2.8 - dist * 1.4).sin();
                    let fg = self.crema_lut[((swirl * cr_max as f64) as usize).min(cr_max)];
                    let ch = if swirl > 0.72 {
                        '~'
                    } else if swirl > 0.44 {
                        'o'
                    } else if swirl > 0.25 {
                        '∘'
                    } else {
                        '░'
                    };
                    surf.set_glyph(
                        x,
                        y,
                        ch,
                        Some(fg),
                        if swirl > 0.72 { ATTR_BOLD } else { ATTR_NORMAL },
                    );
                } else {
                    // Classic V60 spiral fluted ridges
                    let rib = (dx + y).rem_euclid(3);
                    if rib == 0 {
                        let fg = lerp_rgb(self.grounds, self.dripper_lut[d_max / 2], 0.28);
                        surf.set_glyph(x, y, '▒', Some(fg), ATTR_DIM);
                    } else {
                        surf.set_glyph(x, y, '▓', Some(self.grounds), ATTR_NORMAL);
                    }
                }
            }
        }
        // Subtle wide flared lip ears on the cone dripper
        let lip_w = layout.cone_half_w;
        surf.set_glyph(
            cx - lip_w - 1,
            layout.cone_top,
            '╭',
            Some(self.dripper_lut[d_max]),
            ATTR_BOLD,
        );
        surf.set_glyph(
            cx + lip_w + 1,
            layout.cone_top,
            '╮',
            Some(self.dripper_lut[d_max / 2]),
            ATTR_NORMAL,
        );

        // 4. Sculpted Ceramic Coffee Mug
        let mw = layout.mug_half_w;
        let inner_top = layout.mug_top + 1;
        let inner_bot = layout.mug_bot - 1;
        let inner_span = (inner_bot - inner_top + 1).max(1) as f64;
        let surface_y_f = inner_bot as f64 - fill_frac * (inner_span - 0.35);
        let surface_y = (surface_y_f.round() as i32).clamp(inner_top, inner_bot);

        // Falling roasted coffee droplets from cone tip down to liquid surface
        if is_dripping {
            let fall_dist = (surface_y - layout.cone_tip).max(1) as f64;
            let n_drops = if layout.drip_gap >= 4 { 4 } else { 3 };
            for d in 0..n_drops {
                let d_phase = (t * 2.35 + d as f64 / n_drops as f64).rem_euclid(1.0);
                let dy = layout.cone_tip + 1 + (d_phase * d_phase * fall_dist).round() as i32;
                if dy > layout.cone_tip && dy < surface_y {
                    let fg = if d_phase < 0.32 {
                        self.crema_lut[cr_max]
                    } else {
                        self.coffee_lut[c_max]
                    };
                    let ch = if d_phase < 0.28 {
                        '●'
                    } else if d_phase < 0.68 {
                        '│'
                    } else {
                        '╷'
                    };
                    surf.set_glyph(
                        cx,
                        dy,
                        ch,
                        Some(fg),
                        if d_phase < 0.42 {
                            ATTR_BOLD
                        } else {
                            ATTR_NORMAL
                        },
                    );
                }
            }
        }

        // Gentle warm steam curls rising beside the mug rim once sufficiently filled
        if fill_frac > 0.38 && layout.mug_top >= 2 {
            let steam_strength = ((fill_frac - 0.38) / 0.56).clamp(0.0, 1.0);
            for side in [-1i32, 1i32] {
                let base_x = cx + side * (mw - 2).max(2);
                for sy in 1..=2 {
                    let y = layout.mug_top - sy;
                    if y <= layout.cone_tip {
                        continue;
                    }
                    let phase = if side < 0 { 0.8 } else { 2.7 };
                    let wisp = 0.5 + 0.5 * (y as f64 * 1.1 - t * 2.4 + phase).sin();
                    if wisp * steam_strength > 0.42 {
                        let sway = ((t * 1.8 + y as f64 + phase).sin() * 0.6).round() as i32;
                        let fg = self.aroma_lut
                            [((wisp * steam_strength * a_max as f64) as usize).min(a_max)];
                        let ch = if sy == 1 { '╭' } else { '·' };
                        surf.set_glyph(base_x + sway, y, ch, Some(fg), ATTR_DIM);
                    }
                }
            }
        }

        // Render ceramic mug row by row
        let mug_h = (layout.mug_bot - layout.mug_top + 1).max(3);
        let band_row = layout.mug_top + mug_h / 2;

        for y in layout.mug_top..=layout.mug_bot {
            let is_top = y == layout.mug_top;
            let is_bot = y == layout.mug_bot;

            // Thick, rounded ceramic rim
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
                            [(((1.0 - norm * 0.65) * m_max as f64) as usize).min(m_max)];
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

            // Rounded heavy mug bottom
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
                        self.mug_lut[(((0.95 - norm * 0.68) * m_max as f64) as usize).min(m_max)];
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

            // Mug body: thick ceramic walls + rich coffee level & crema meniscus inside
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
                    // Left glossy ceramic wall rim highlight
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
                    // Right shaded ceramic wall edge
                    let fg = if y == band_row {
                        lerp_rgb(self.mug_band, self.mug_lut[0], 0.45)
                    } else {
                        self.mug_lut[m_max / 4]
                    };
                    surf.set_glyph(x, y, '░', Some(fg), ATTR_DIM);
                    continue;
                }

                // Interior: rising dark coffee with rich crema meniscus
                if y > surface_y {
                    let depth = (y - surface_y) as f64 / (inner_bot - surface_y).max(1) as f64;
                    let horiz = (dx as f64 / (mw - 1).max(1) as f64).abs();
                    let band_tint = if y == band_row && mw >= 8 { 0.08 } else { 0.0 };
                    let intensity =
                        (0.86 - depth * 0.56 - horiz * 0.16 + (1.0 - fill_frac) * 0.22 + band_tint)
                            .clamp(0.05, 0.98);
                    let dither = BAYER4[(y as usize) & 3][(x as usize) & 3] * 0.14;
                    let shade_val = (intensity + dither).clamp(0.0, 1.0);
                    let fg = self.coffee_lut[((shade_val * c_max as f64) as usize).min(c_max)];
                    let s_idx = ((shade_val * 3.0 + 1.35) as usize).clamp(1, 4);
                    let ch = SHADE_BLOCKS[s_idx];
                    let attr = if depth > 0.68 {
                        ATTR_DIM
                    } else if horiz < 0.22 && depth < 0.25 {
                        ATTR_BOLD
                    } else {
                        ATTR_NORMAL
                    };
                    surf.set_glyph(x, y, ch, Some(fg), attr);
                } else if y == surface_y {
                    // Shimmering crema meniscus with live drip ripples
                    let ripple = 0.5 + 0.5 * (dx.abs() as f64 * 0.85 - t * 6.2).sin();
                    let splash = is_dripping && dx.abs() <= 1 && (t * 7.0).sin() > 0.15;
                    let fg = lerp_rgb(
                        self.coffee_lut[c_max],
                        self.crema_lut[cr_max],
                        0.48 + 0.52 * ripple,
                    );
                    let ch = if splash {
                        '≈'
                    } else if ripple > 0.58 {
                        '~'
                    } else {
                        '▄'
                    };
                    surf.set_glyph(x, y, ch, Some(fg), ATTR_BOLD);
                } else {
                    // Empty interior ceramic back wall (curved glaze gradient + subtle accent band)
                    let horiz = dx as f64 / (mw - 1).max(1) as f64;
                    let glaze = (0.58 - horiz * 0.28).clamp(0.15, 0.88);
                    if y == band_row {
                        let fg = lerp_rgb(self.mug_band, self.mug_lut[m_max], 0.22);
                        surf.set_glyph(x, y, '─', Some(fg), ATTR_NORMAL);
                    } else if dx == -mw + 2 && y % 2 == 1 {
                        // Crisp vertical specular reflection streak inside empty ceramic mug
                        surf.set_glyph(x, y, '│', Some(self.mug_lut[m_max]), ATTR_DIM);
                    } else if (x + y).rem_euclid(5) == 0 && glaze > 0.48 {
                        let fg = self.mug_lut[((glaze * m_max as f64) as usize).min(m_max)];
                        surf.set_glyph(x, y, '·', Some(fg), ATTR_DIM);
                    }
                }
            }
        }

        // 5. Classic sculpted D-shaped ceramic handle on the right side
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
            // Join handle smoothly to the right wall
            surf.set_glyph(
                cx + mw,
                layout.handle_top,
                '┳',
                Some(self.mug_lut[m_max * 2 / 3]),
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

        // 6. Ceramic saucer / wooden coaster & soft tabletop ground line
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
                lerp_rgb(self.saucer, self.mug_lut[m_max], 0.32)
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
        // Soft ambient tabletop dots extending lightly past the saucer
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
