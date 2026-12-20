use anim_core::{
    build_oklab_lut, hash2d, tick, value_noise2d, AirflowOpts, AnimError, Animation, AnimationMeta,
    Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL, TICK_PERIOD,
};

pub const META: AnimationMeta = AnimationMeta {
    slug: "pizza",
    title: "Pizza Oven Flicker",
    description: "Arched brick hearth oven with roaring foreground-only orange and crimson flames licking the dome while a blistered artisan pizza rotates slowly on a peel.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "food",
    palettes: &["neapolitan", "woodfire", "inferno"],
    palette_swatches: &[
        [(252, 128, 36), (224, 54, 38), (186, 86, 56)],
        [(246, 176, 52), (196, 78, 32), (118, 114, 118)],
        [(255, 214, 88), (242, 48, 36), (88, 78, 86)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

struct PaletteSpec {
    brick: &'static [Rgb],
    mortar: Rgb,
    fire: &'static [Rgb],
    crust: &'static [Rgb],
    cheese: Rgb,
    sauce: Rgb,
    pepperoni: Rgb,
    basil: Rgb,
    peel: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "woodfire" => PaletteSpec {
            brick: &[(74, 72, 76), (118, 114, 118), (188, 146, 108)],
            mortar: (56, 54, 58),
            fire: &[
                (128, 34, 18),
                (196, 78, 32),
                (246, 176, 52),
                (255, 244, 186),
            ],
            crust: &[(136, 82, 34), (198, 134, 62), (232, 178, 96)],
            cheese: (248, 232, 176),
            sauce: (188, 46, 36),
            pepperoni: (168, 34, 32),
            basil: (84, 186, 78),
            peel: (148, 104, 58),
        },
        "inferno" => PaletteSpec {
            brick: &[(58, 52, 60), (96, 82, 92), (186, 104, 78)],
            mortar: (42, 38, 46),
            fire: &[
                (148, 22, 24),
                (242, 48, 36),
                (255, 148, 42),
                (255, 236, 148),
            ],
            crust: &[(92, 54, 28), (178, 112, 48), (228, 166, 82)],
            cheese: (252, 224, 152),
            sauce: (212, 38, 34),
            pepperoni: (188, 28, 34),
            basil: (92, 206, 92),
            peel: (132, 96, 62),
        },
        _ => PaletteSpec {
            brick: &[(98, 46, 32), (168, 78, 52), (224, 132, 86)],
            mortar: (68, 46, 38),
            fire: &[
                (142, 28, 18),
                (224, 54, 38),
                (252, 128, 36),
                (255, 234, 136),
            ],
            crust: &[(142, 84, 32), (204, 138, 60), (238, 184, 98)],
            cheese: (252, 238, 186),
            sauce: (198, 44, 34),
            pepperoni: (178, 32, 32),
            basil: (78, 194, 84),
            peel: (156, 108, 58),
        },
    }
}

struct Layout {
    cols: usize,
    rows: usize,
    cx: i32,
    hearth_y: i32,
    inner_rx: i32,
    inner_ry: i32,
    brick_thick_x: i32,
    brick_thick_y: i32,
    pizza_cx: i32,
    pizza_cy: i32,
    pizza_rx: i32,
    pizza_ry: i32,
}

fn build_layout(cols_u: usize, rows_u: usize) -> Layout {
    let cols = cols_u as i32;
    let rows = rows_u as i32;
    let cx = cols / 2;

    let brick_thick_x = if cols >= 60 { 5 } else { 3 };
    let brick_thick_y = if rows >= 18 { 3 } else { 2 };

    let inner_rx = (((cols as f64 * 0.30).round() as i32).clamp(11, 28))
        .min((cols / 2 - brick_thick_x - 1).max(6));
    let inner_ry =
        (((rows as f64 * 0.52).round() as i32).clamp(5, 15)).min((rows - brick_thick_y - 4).max(4));
    let hearth_y = (brick_thick_y + inner_ry).min(rows - 3);

    let pizza_rx = ((inner_rx as f64 * 0.50).round() as i32).clamp(5, 13);
    let pizza_ry = ((pizza_rx as f64 * 0.40).round() as i32).clamp(2, 5);
    let pizza_cx = cx;
    let pizza_cy = (hearth_y - pizza_ry - 1).max(brick_thick_y + 2);

    Layout {
        cols: cols_u,
        rows: rows_u,
        cx,
        hearth_y,
        inner_rx,
        inner_ry,
        brick_thick_x,
        brick_thick_y,
        pizza_cx,
        pizza_cy,
        pizza_rx,
        pizza_ry,
    }
}

const TOPPING_ANGLES: [f64; 6] = [
    0.0,
    std::f64::consts::FRAC_PI_3,
    2.0 * std::f64::consts::FRAC_PI_3,
    std::f64::consts::PI,
    4.0 * std::f64::consts::FRAC_PI_3,
    5.0 * std::f64::consts::FRAC_PI_3,
];

struct PizzaAnim {
    brick_lut: Vec<Rgb>,
    fire_lut: Vec<Rgb>,
    crust_lut: Vec<Rgb>,
    mortar: Rgb,
    cheese: Rgb,
    sauce: Rgb,
    pepperoni: Rgb,
    basil: Rgb,
    peel: Rgb,
    cached_layout: Option<Layout>,
}

impl PizzaAnim {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        Self {
            brick_lut: build_oklab_lut(spec.brick, 24),
            fire_lut: build_oklab_lut(spec.fire, 32),
            crust_lut: build_oklab_lut(spec.crust, 16),
            mortar: spec.mortar,
            cheese: spec.cheese,
            sauce: spec.sauce,
            pepperoni: spec.pepperoni,
            basil: spec.basil,
            peel: spec.peel,
            cached_layout: None,
        }
    }
}

impl Animation for PizzaAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        // M2/M3: noise inputs use a wrapped time so `t * k` never nears i32 range.
        let tn = if t.is_finite() {
            t.rem_euclid(TICK_PERIOD)
        } else {
            0.0
        };
        let ember_tick = tick(t, 9.0);
        // Strictly transparent background (bg: None on every cell)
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
        let hearth_y = layout.hearth_y;
        let b_max = self.brick_lut.len() - 1;
        let f_max = self.fire_lut.len() - 1;
        let c_max = self.crust_lut.len() - 1;

        let outer_rx = layout.inner_rx + layout.brick_thick_x;
        let outer_ry = layout.inner_ry + layout.brick_thick_y;
        let fire_pulse = 0.5 + 0.5 * (t * 6.5).sin();

        // 1. Arched Brick Oven & Roaring fg-only Flames
        let top_y = (hearth_y - outer_ry).max(0);
        for y in top_y..hearth_y {
            let dy = (hearth_y - y) as f64;
            for x in (cx - outer_rx).max(0)..=(cx + outer_rx).min(cols_u as i32 - 1) {
                let dx = (x - cx) as f64;
                let inner_d = ((dx / layout.inner_rx as f64).powi(2)
                    + (dy / layout.inner_ry as f64).powi(2))
                .sqrt();
                let outer_d =
                    ((dx / outer_rx as f64).powi(2) + (dy / outer_ry as f64).powi(2)).sqrt();

                if inner_d < 1.0 {
                    // Inside dome cavity: roaring fg-only flames rising from back & sides
                    let dome_h = (1.0 - dy / layout.inner_ry as f64).clamp(0.0, 1.0);
                    let side_bias = (dx.abs() / layout.inner_rx as f64).powf(1.4);
                    let n1 = value_noise2d(x as f64 * 0.24, y as f64 * 0.34 - tn * 5.2, 307);
                    let n2 = value_noise2d(x as f64 * 0.48 + 4.0, y as f64 * 0.62 - tn * 8.4, 389);
                    let flame = (n1 * 0.65 + n2 * 0.35)
                        * (0.45 + 0.55 * dome_h)
                        * (0.72 + 0.36 * side_bias);

                    if flame > 0.24 {
                        let heat = ((flame - 0.22) / 0.72).clamp(0.0, 1.0);
                        let fg = self.fire_lut[((heat * f_max as f64) as usize).min(f_max)];
                        let (ch, attr) = if heat > 0.78 {
                            ('█', ATTR_BOLD)
                        } else if heat > 0.58 {
                            ('▓', ATTR_BOLD)
                        } else if heat > 0.40 {
                            ('▒', ATTR_NORMAL)
                        } else if heat > 0.25 {
                            ('^', ATTR_NORMAL)
                        } else {
                            ('~', ATTR_DIM)
                        };
                        surf.set_glyph(x, y, ch, Some(fg), attr);
                    } else if hash2d(x, y.wrapping_add(ember_tick), 419) > 0.965 {
                        // Rising glowing ember sparks in upper arch
                        surf.set_glyph(x, y, '·', Some(self.fire_lut[f_max]), ATTR_BOLD);
                    }
                } else if outer_d <= 1.02 {
                    // Brick arch masonry
                    let is_inner_lip = inner_d < 1.12;
                    let brick_row = y / 2;
                    let is_horiz_mortar = y % 2 == 0;
                    let stagger = if brick_row % 2 == 0 { 0 } else { 3 };
                    let is_vert_mortar = (x + stagger).rem_euclid(6) == 0;

                    if is_inner_lip {
                        // Fire-lit inner brick arch bevel
                        let warmth = (0.55 + 0.45 * fire_pulse * (1.0 - dy / outer_ry as f64))
                            .clamp(0.0, 1.0);
                        let fg = self.brick_lut[((warmth * b_max as f64) as usize).min(b_max)];
                        let ch = if dx.abs() < 3.0 && y <= top_y + layout.brick_thick_y {
                            '▓'
                        } else {
                            '▒'
                        };
                        surf.set_glyph(x, y, ch, Some(fg), ATTR_BOLD);
                    } else if is_horiz_mortar || is_vert_mortar {
                        let ch = if is_horiz_mortar && is_vert_mortar {
                            '┼'
                        } else if is_horiz_mortar {
                            '─'
                        } else {
                            '│'
                        };
                        surf.set_glyph(x, y, ch, Some(self.mortar), ATTR_DIM);
                    } else {
                        let shade = (0.25
                            + 0.45 * (1.0 - (outer_d - 0.5).clamp(0.0, 1.0))
                            + 0.2 * hash2d(x / 6, brick_row, 503))
                        .clamp(0.0, 1.0);
                        let fg = self.brick_lut[((shade * b_max as f64) as usize).min(b_max)];
                        let ch = if shade > 0.55 { '▓' } else { '▒' };
                        surf.set_glyph(x, y, ch, Some(fg), ATTR_NORMAL);
                    }
                }
            }
        }

        // 2. Hearth sill / stone ledge
        for x in (cx - outer_rx).max(0)..=(cx + outer_rx).min(cols_u as i32 - 1) {
            let is_joint = x.rem_euclid(6) == 0;
            let ch = if is_joint { '╤' } else { '═' };
            let is_warm = (x - cx).abs() < layout.inner_rx;
            let fg = if is_warm {
                self.brick_lut[b_max]
            } else {
                self.brick_lut[b_max / 3]
            };
            surf.set_glyph(
                x,
                hearth_y,
                ch,
                Some(fg),
                if is_warm { ATTR_NORMAL } else { ATTR_DIM },
            );
        }

        // 3. Pizza Peel blade & handle extending onto the hearth ledge
        let peel_y = (layout.pizza_cy + layout.pizza_ry + 1).min(hearth_y);
        for dx in -(layout.pizza_rx + 1)..=(layout.pizza_rx + 1) {
            let x = layout.pizza_cx + dx;
            let ch = if dx == -(layout.pizza_rx + 1) {
                '╰'
            } else if dx == layout.pizza_rx + 1 {
                '╯'
            } else {
                '─'
            };
            surf.set_glyph(x, peel_y, ch, Some(self.peel), ATTR_NORMAL);
        }
        // Peel handle extending right-downward
        let handle_start_x = layout.pizza_cx + layout.pizza_rx + 2;
        let handle_end_x = (handle_start_x + 10).min(cols_u as i32 - 2);
        let handle_end_y = (peel_y + 2).min(rows_u as i32 - 1);
        if handle_end_x > handle_start_x {
            surf.draw_line(
                handle_start_x,
                peel_y,
                handle_end_x,
                handle_end_y,
                Some('═'),
                Some(self.peel),
                None,
                ATTR_BOLD,
            );
        }

        // 4. Rotating Artisan Pizza on the Peel
        let theta = t * 0.90;
        let rx_f = layout.pizza_rx as f64;
        let ry_f = layout.pizza_ry as f64;

        // L1: topping centres depend only on theta, so compute them once per frame
        // instead of 6 cos/sin pairs per pizza cell.
        let mut toppings = [(0.0_f64, 0.0_f64); 6];
        for (slot, (idx, &base_a)) in toppings.iter_mut().zip(TOPPING_ANGLES.iter().enumerate()) {
            let tr = if idx % 2 == 0 { 0.44 } else { 0.30 };
            let ta = base_a + theta;
            *slot = (tr * ta.cos(), tr * ta.sin());
        }

        for dy in -layout.pizza_ry..=layout.pizza_ry {
            for dx in -layout.pizza_rx..=layout.pizza_rx {
                let px = dx as f64 / rx_f;
                let py = dy as f64 / ry_f;
                let r = (px * px + py * py).sqrt();
                if r > 1.0 {
                    continue;
                }
                let x = layout.pizza_cx + dx;
                let y = layout.pizza_cy + dy;
                let ang = py.atan2(px) - theta;

                if r >= 0.76 {
                    // Blistered golden-brown crust rotating smoothly
                    let blister = 0.5 + 0.5 * (ang * 7.0).sin();
                    let fg = self.crust_lut[((blister * c_max as f64) as usize).min(c_max)];
                    let (ch, attr) = if blister > 0.78 {
                        ('o', ATTR_DIM)
                    } else if blister > 0.35 {
                        ('▓', ATTR_BOLD)
                    } else {
                        ('▒', ATTR_NORMAL)
                    };
                    surf.set_glyph(x, y, ch, Some(fg), attr);
                } else {
                    // Check rotating pepperoni & basil toppings in polar pizza-space
                    let mut is_pep = false;
                    let mut is_basil = false;
                    for (idx, &(tx, ty)) in toppings.iter().enumerate() {
                        let dist = ((px - tx).powi(2) + (py - ty).powi(2)).sqrt();
                        if idx % 2 == 0 && dist < 0.19 {
                            is_pep = true;
                            break;
                        } else if idx % 2 == 1 && dist < 0.15 {
                            is_basil = true;
                            break;
                        }
                    }

                    if is_pep {
                        surf.set_glyph(x, y, '◉', Some(self.pepperoni), ATTR_BOLD);
                    } else if is_basil {
                        surf.set_glyph(x, y, '*', Some(self.basil), ATTR_BOLD);
                    } else {
                        // Slice cut lines & bubbling melted cheese / sauce
                        let slice_line = (ang * 3.0).sin().abs() < 0.08 && r > 0.12;
                        let bubble = value_noise2d(
                            (r * ang.cos()) * 4.0 + tn * 0.5,
                            (r * ang.sin()) * 4.0,
                            613,
                        );
                        if slice_line {
                            surf.set_glyph(x, y, '░', Some(self.sauce), ATTR_DIM);
                        } else if bubble > 0.58 {
                            surf.set_glyph(x, y, '▓', Some(self.cheese), ATTR_BOLD);
                        } else if bubble > 0.34 {
                            surf.set_glyph(x, y, '▒', Some(self.cheese), ATTR_NORMAL);
                        } else {
                            surf.set_glyph(x, y, '~', Some(self.sauce), ATTR_NORMAL);
                        }
                    }
                }
            }
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(PizzaAnim::new(palette)))
}
