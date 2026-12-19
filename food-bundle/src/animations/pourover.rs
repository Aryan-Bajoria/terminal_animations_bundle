use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, smoothstep, AirflowOpts, AnimError, Animation,
    AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL, BAYER4, SHADE_BLOCKS,
};
use std::f64::consts::TAU;

pub const META: AnimationMeta = AnimationMeta {
    slug: "pourover",
    title: "Coffee Pour-Over",
    description: "Minimalist glass pour-over carafe where dark roasted coffee drips steadily from a ribbed cone filter, shifting gradient as it fills before cycling cleanly.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "food",
    palettes: &["espresso", "mocha", "amber"],
    palette_swatches: &[
        [(138, 72, 32), (214, 152, 82), (176, 214, 236)],
        [(148, 84, 48), (222, 168, 108), (206, 178, 146)],
        [(176, 98, 34), (244, 186, 86), (178, 198, 214)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const CYCLE_SEC: f64 = 7.6;

struct PaletteSpec {
    coffee: &'static [Rgb],
    crema: &'static [Rgb],
    glass: &'static [Rgb],
    grounds: Rgb,
    stand: Rgb,
    aroma: &'static [Rgb],
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "mocha" => PaletteSpec {
            coffee: &[(46, 22, 12), (98, 50, 26), (148, 84, 48), (196, 128, 78)],
            crema: &[(168, 106, 62), (222, 168, 108), (248, 222, 184)],
            glass: &[(92, 84, 78), (156, 142, 128), (228, 214, 196)],
            grounds: (74, 42, 26),
            stand: (146, 108, 74),
            aroma: &[(108, 92, 80), (178, 156, 138)],
        },
        "amber" => PaletteSpec {
            coffee: &[(74, 34, 12), (134, 68, 20), (186, 106, 36), (226, 148, 58)],
            crema: &[(198, 136, 52), (244, 186, 86), (255, 234, 168)],
            glass: &[(84, 98, 114), (148, 172, 196), (224, 238, 248)],
            grounds: (88, 46, 22),
            stand: (132, 142, 156),
            aroma: &[(114, 104, 92), (188, 172, 148)],
        },
        _ => PaletteSpec {
            coffee: &[(38, 18, 8), (88, 44, 18), (138, 72, 32), (186, 112, 54)],
            crema: &[(162, 104, 48), (214, 152, 82), (246, 214, 164)],
            glass: &[(76, 104, 126), (142, 186, 214), (224, 244, 255)],
            grounds: (64, 34, 18),
            stand: (158, 124, 74),
            aroma: &[(98, 102, 112), (174, 178, 188)],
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
    neck_y: i32,
    base_y: i32,
    carafe_half_w: i32,
    carafe_radii: Vec<i32>,
}

fn build_layout(cols_u: usize, rows_u: usize) -> Layout {
    let cols = cols_u as i32;
    let rows = rows_u as i32;
    let cx = cols / 2;

    let aroma_h = if rows >= 20 { 3 } else { 1 };
    let cone_h = ((rows as f64 * 0.22).round() as i32).clamp(3, 6);
    let drip_gap = if rows >= 18 { 3 } else { 2 };

    let cone_top = aroma_h;
    let cone_tip = (cone_top + cone_h - 1).min(rows - 6);
    let neck_y = (cone_tip + drip_gap).min(rows - 4);
    let base_y = (rows - 2).max(neck_y + 2);

    let carafe_half_w = (((cols as f64 * 0.16).round() as i32).clamp(6, 14)).min((cols - 8) / 2);
    let neck_half_w = (carafe_half_w / 3).clamp(2, 4);
    let cone_half_w = (carafe_half_w - 1).clamp(4, 11);

    let carafe_h = (base_y - neck_y + 1).max(3);
    let mut carafe_radii = Vec::with_capacity(carafe_h as usize);
    for dy in 0..carafe_h {
        let rel = dy as f64 / (carafe_h - 1).max(1) as f64;
        let rx = if rel < 0.18 {
            neck_half_w
        } else if rel < 0.55 {
            let f = smoothstep(0.18, 0.55, rel);
            (neck_half_w as f64 + f * (carafe_half_w - neck_half_w) as f64).round() as i32
        } else if rel > 0.88 {
            let f = (rel - 0.88) / 0.12;
            (carafe_half_w as f64 - f * 2.0).round() as i32
        } else {
            carafe_half_w
        };
        carafe_radii.push(rx.max(2));
    }

    Layout {
        cols: cols_u,
        rows: rows_u,
        cx,
        cone_top,
        cone_tip,
        cone_half_w,
        neck_y,
        base_y,
        carafe_half_w,
        carafe_radii,
    }
}

struct PourOverAnim {
    coffee_lut: Vec<Rgb>,
    crema_lut: Vec<Rgb>,
    glass_lut: Vec<Rgb>,
    aroma_lut: Vec<Rgb>,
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
            glass_lut: build_oklab_lut(spec.glass, 24),
            aroma_lut: build_oklab_lut(spec.aroma, 16),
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

        let layout = match &self.cached_layout {
            Some(l) if l.cols == cols_u && l.rows == rows_u => l,
            _ => self.cached_layout.insert(build_layout(cols_u, rows_u)),
        };

        let cx = layout.cx;
        let c_max = self.coffee_lut.len() - 1;
        let cr_max = self.crema_lut.len() - 1;
        let g_max = self.glass_lut.len() - 1;
        let a_max = self.aroma_lut.len() - 1;

        let cycle_t = t.rem_euclid(CYCLE_SEC);
        let fill_frac = if cycle_t < 6.1 {
            0.05 + 0.87 * (cycle_t / 6.1)
        } else if cycle_t < 6.8 {
            0.92
        } else {
            let drain = smoothstep(6.8, CYCLE_SEC, cycle_t);
            0.92 * (1.0 - drain) + 0.05 * drain
        };
        let is_dripping = cycle_t < 6.3;

        // 1. Minimalist pour-over stand (on wider terminals)
        let stand_x = cx - layout.carafe_half_w - 3;
        if stand_x >= 1 {
            let collar_y = layout.cone_tip;
            for y in collar_y..=layout.base_y + 1 {
                let ch = if y == collar_y {
                    '╭'
                } else if y == layout.base_y + 1 {
                    '╰'
                } else {
                    '│'
                };
                surf.set_glyph(stand_x, y, ch, Some(self.stand), ATTR_DIM);
            }
            for x in (stand_x + 1)..=(cx - 2) {
                surf.set_glyph(x, collar_y, '─', Some(self.stand), ATTR_NORMAL);
            }
            for x in (stand_x + 1)..=(cx + layout.carafe_half_w + 2) {
                surf.set_glyph(x, layout.base_y + 1, '─', Some(self.stand), ATTR_DIM);
            }
        }

        // 2. Aroma wisps rising above the cone filter
        for w in 0..4 {
            let dx = (w - 1) * 2 - 1;
            for y in 0..layout.cone_top {
                let phase = hash2d(w, 17, 401) * TAU;
                let wave = 0.5 + 0.5 * (y as f64 * 0.9 - t * 2.8 + phase).sin();
                if wave > 0.35 {
                    let sway = ((y as f64 * 0.7 - t * 2.1 + phase).sin() * 0.9).round() as i32;
                    let fg = self.aroma_lut[((wave * a_max as f64) as usize).min(a_max)];
                    let ch = if wave > 0.72 {
                        '~'
                    } else if ((y + w) & 1) == 0 {
                        '('
                    } else {
                        ')'
                    };
                    surf.set_glyph(cx + dx + sway, y, ch, Some(fg), ATTR_DIM);
                }
            }
        }

        // 3. Ribbed V-cone filter dripper & blooming coffee grounds
        let cone_h = (layout.cone_tip - layout.cone_top).max(1);
        for y in layout.cone_top..=layout.cone_tip {
            let rel = (y - layout.cone_top) as f64 / cone_h as f64;
            let rx = ((layout.cone_half_w as f64 * (1.0 - rel * 0.85)).round() as i32).max(1);
            if y == layout.cone_tip {
                surf.set_glyph(cx - 1, y, '╲', Some(self.glass_lut[g_max]), ATTR_BOLD);
                surf.set_glyph(cx, y, '▼', Some(self.coffee_lut[c_max / 2]), ATTR_NORMAL);
                surf.set_glyph(cx + 1, y, '╱', Some(self.glass_lut[g_max / 2]), ATTR_DIM);
                continue;
            }
            for dx in -rx..=rx {
                let x = cx + dx;
                if dx == -rx {
                    surf.set_glyph(x, y, '╲', Some(self.glass_lut[g_max]), ATTR_BOLD);
                } else if dx == rx {
                    surf.set_glyph(x, y, '╱', Some(self.glass_lut[g_max / 2]), ATTR_DIM);
                } else if y == layout.cone_top {
                    // Blooming crema swirl at top of cone
                    let swirl = 0.5 + 0.5 * (dx as f64 * 0.7 + t * 2.6).sin();
                    let fg = self.crema_lut[((swirl * cr_max as f64) as usize).min(cr_max)];
                    let ch = if swirl > 0.65 {
                        '~'
                    } else if swirl > 0.35 {
                        'o'
                    } else {
                        '░'
                    };
                    surf.set_glyph(
                        x,
                        y,
                        ch,
                        Some(fg),
                        if swirl > 0.7 { ATTR_BOLD } else { ATTR_NORMAL },
                    );
                } else {
                    let is_rib = (dx + y).rem_euclid(3) == 0;
                    if is_rib {
                        surf.set_glyph(x, y, '▒', Some(self.grounds), ATTR_DIM);
                    } else {
                        surf.set_glyph(x, y, '▓', Some(self.grounds), ATTR_NORMAL);
                    }
                }
            }
        }

        // 4. Carafe liquid fill & glass outline
        let inner_top = layout.neck_y + 1;
        let inner_bot = layout.base_y - 1;
        let inner_span = (inner_bot - inner_top + 1).max(1) as f64;
        let surface_y_f = inner_bot as f64 - fill_frac * (inner_span - 0.5);
        let surface_y = (surface_y_f.round() as i32).clamp(inner_top, inner_bot);

        // Falling droplets from cone tip down to liquid surface
        if is_dripping {
            let fall_dist = (surface_y - layout.cone_tip).max(1) as f64;
            for d in 0..3 {
                let d_phase = (t * 2.2 + d as f64 / 3.0).rem_euclid(1.0);
                let dy = layout.cone_tip + 1 + (d_phase * d_phase * fall_dist).round() as i32;
                if dy > layout.cone_tip && dy < surface_y {
                    let fg = if d_phase < 0.4 {
                        self.crema_lut[cr_max]
                    } else {
                        self.coffee_lut[c_max]
                    };
                    let ch = if d_phase < 0.35 {
                        '•'
                    } else if d_phase < 0.75 {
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

        // Render carafe row by row
        for (idx, &rx) in layout.carafe_radii.iter().enumerate() {
            let y = layout.neck_y + idx as i32;
            let prev_rx = if idx > 0 {
                layout.carafe_radii[idx - 1]
            } else {
                rx
            };
            let is_top = y == layout.neck_y;
            let is_bot = y == layout.base_y;

            for dx in -rx..=rx {
                let x = cx + dx;
                if is_top && dx.abs() < rx {
                    continue;
                }
                if is_bot {
                    let ch = if dx == -rx {
                        '╰'
                    } else if dx == rx {
                        '╯'
                    } else {
                        '─'
                    };
                    let fg = if dx < 0 {
                        self.glass_lut[g_max]
                    } else {
                        self.glass_lut[g_max / 2]
                    };
                    surf.set_glyph(
                        x,
                        y,
                        ch,
                        Some(fg),
                        if dx < 0 { ATTR_BOLD } else { ATTR_NORMAL },
                    );
                    continue;
                }

                if dx == -rx {
                    let ch = if is_top {
                        '╭'
                    } else if rx > prev_rx {
                        '╱'
                    } else {
                        '┃'
                    };
                    surf.set_glyph(x, y, ch, Some(self.glass_lut[g_max]), ATTR_BOLD);
                } else if dx == rx {
                    let ch = if is_top {
                        '╮'
                    } else if rx > prev_rx {
                        '╲'
                    } else {
                        '│'
                    };
                    surf.set_glyph(x, y, ch, Some(self.glass_lut[g_max / 2]), ATTR_DIM);
                } else if y > surface_y {
                    // Rich coffee gradient: deepens with depth and with overall fill_frac
                    let depth = (y - surface_y) as f64 / (inner_bot - surface_y).max(1) as f64;
                    let horiz = (dx as f64 / rx.max(1) as f64).abs();
                    let intensity = (0.85 - depth * 0.55 - horiz * 0.18 + (1.0 - fill_frac) * 0.25)
                        .clamp(0.05, 0.98);
                    let dither = BAYER4[(y as usize) & 3][(x as usize) & 3] * 0.14;
                    let shade_val = (intensity + dither).clamp(0.0, 1.0);
                    let fg = self.coffee_lut[((shade_val * c_max as f64) as usize).min(c_max)];
                    let s_idx = ((shade_val * 3.0 + 1.2) as usize).clamp(1, 4);
                    let ch = SHADE_BLOCKS[s_idx];
                    let attr = if horiz < 0.25 && depth < 0.35 {
                        ATTR_NORMAL
                    } else if depth > 0.65 {
                        ATTR_DIM
                    } else {
                        ATTR_NORMAL
                    };
                    surf.set_glyph(x, y, ch, Some(fg), attr);
                } else if y == surface_y {
                    // Shimmering crema meniscus with droplet ripple
                    let ripple = 0.5 + 0.5 * (dx.abs() as f64 * 0.9 - t * 6.0).sin();
                    let splash = is_dripping && dx.abs() <= 1 && (t * 6.6).sin() > 0.2;
                    let fg = lerp_rgb(
                        self.coffee_lut[c_max],
                        self.crema_lut[cr_max],
                        0.45 + 0.55 * ripple,
                    );
                    let ch = if splash {
                        '≈'
                    } else if ripple > 0.55 {
                        '~'
                    } else {
                        '▄'
                    };
                    surf.set_glyph(x, y, ch, Some(fg), ATTR_BOLD);
                } else if dx == -rx + 1 && y % 2 == 0 {
                    // Subtle glass specular reflection inside empty upper carafe
                    surf.set_glyph(x, y, '·', Some(self.glass_lut[g_max]), ATTR_DIM);
                }
            }

            // Minimalist glass handle on right side of carafe
            if idx >= 2 && idx < layout.carafe_radii.len().saturating_sub(1) {
                let hx = cx + rx + 2;
                let ch = if idx == 2 {
                    '╮'
                } else if idx == layout.carafe_radii.len() - 2 {
                    '╯'
                } else {
                    '│'
                };
                if idx == 2 || idx == layout.carafe_radii.len() - 2 {
                    surf.set_glyph(
                        cx + rx + 1,
                        y,
                        '─',
                        Some(self.glass_lut[g_max / 2]),
                        ATTR_DIM,
                    );
                }
                surf.set_glyph(hx, y, ch, Some(self.glass_lut[g_max / 2]), ATTR_NORMAL);
            }
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(PourOverAnim::new(palette)))
}
