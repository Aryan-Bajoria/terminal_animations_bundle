//! Pizzeria corner: an arched brick oven on a log-store base, standing on the floor, with
//! roaring flames, a smoking chimney and a blistered pizza turning on its peel. Around it sit
//! a woodpile, a chopping stump, a shelf of jars, a prep table, and café string lights overhead.

use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, scale_rgb, tick, value_noise2d, AirflowOpts, AnimError,
    Animation, AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL, TICK_PERIOD,
};

pub const META: AnimationMeta = AnimationMeta {
    slug: "pizza",
    title: "Pizza Oven Flicker",
    description: "Pizzeria corner: an arched brick oven on a log-store base roars under café string lights while chimney smoke curls upward, a blistered pizza turns on its peel, and a woodpile, shelf of jars and prep table with dough, tomatoes and basil fill the room.",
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

const STEEL: Rgb = (176, 184, 194);
const OLIVE_OIL: Rgb = (196, 178, 66);

struct PaletteSpec {
    brick: &'static [Rgb],
    mortar: Rgb,
    fire: &'static [Rgb],
    crust: &'static [Rgb],
    wood: &'static [Rgb],
    cheese: Rgb,
    sauce: Rgb,
    pepperoni: Rgb,
    basil: Rgb,
    peel: Rgb,
    smoke: Rgb,
    bulb: Rgb,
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
            wood: &[(66, 48, 34), (124, 88, 56), (196, 152, 104)],
            cheese: (248, 232, 176),
            sauce: (188, 46, 36),
            pepperoni: (168, 34, 32),
            basil: (84, 186, 78),
            peel: (148, 104, 58),
            smoke: (150, 150, 156),
            bulb: (255, 224, 164),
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
            wood: &[(58, 36, 28), (114, 68, 42), (184, 122, 74)],
            cheese: (252, 224, 152),
            sauce: (212, 38, 34),
            pepperoni: (188, 28, 34),
            basil: (92, 206, 92),
            peel: (132, 96, 62),
            smoke: (128, 112, 120),
            bulb: (255, 192, 108),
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
            wood: &[(78, 48, 28), (138, 90, 50), (204, 154, 98)],
            cheese: (252, 238, 186),
            sauce: (198, 44, 34),
            pepperoni: (178, 32, 32),
            basil: (78, 194, 84),
            peel: (156, 108, 58),
            smoke: (142, 132, 132),
            bulb: (255, 214, 140),
        },
    }
}

struct Chimney {
    x0: i32,
    w: i32,
    top: i32,
}

struct Layout {
    cols: usize,
    rows: usize,
    cx: i32,
    /// Floor line (last row); everything stands on it.
    ground_y: i32,
    hearth_y: i32,
    top_y: i32,
    inner_rx: i32,
    inner_ry: i32,
    outer_rx: i32,
    outer_ry: i32,
    brick_thick_y: i32,
    /// Rows of masonry between the hearth sill and the floor.
    base_h: i32,
    pizza_cx: i32,
    pizza_cy: i32,
    pizza_rx: i32,
    pizza_ry: i32,
    chimney: Option<Chimney>,
    /// Sag (rows) of the string-light swags across the top.
    lights: Option<i32>,
    /// Leftmost column and number of levels of the log pyramid.
    woodpile: Option<(i32, i32)>,
    stump: Option<i32>,
    /// Shelf left column, width and row.
    shelf: Option<(i32, i32, i32)>,
    /// Prep table left column and width; its top is `ground_y - 3`.
    table: Option<(i32, i32)>,
    /// Chalkboard menu left column, width and top row.
    menu: Option<(i32, i32, i32)>,
    /// Hanging chili strings: column, peg row, length.
    ristras: Vec<(i32, i32, i32)>,
}

fn build_layout(cols_u: usize, rows_u: usize) -> Layout {
    let cols = cols_u as i32;
    let rows = rows_u as i32;
    let cx = cols / 2;
    let ground_y = rows - 1;

    let base_h = if rows >= 20 {
        ((rows as f64 * 0.17).round() as i32).clamp(3, 8)
    } else if rows >= 14 {
        2
    } else {
        0
    };
    let hearth_y = ground_y - base_h - 1;
    let brick_thick_x = if cols >= 60 { 5 } else { 3 };
    let brick_thick_y = if rows >= 18 { 3 } else { 2 };
    // Room above the dome for the chimney and its smoke.
    let headroom = if rows >= 22 { 6 } else { 1 };

    let inner_rx = ((cols as f64 * 0.25).round() as i32)
        .clamp(11, 36)
        .min((cols / 2 - brick_thick_x - 1).max(6));
    let inner_ry = ((rows as f64 * 0.42).round() as i32)
        .clamp(4, 20)
        .min(hearth_y - brick_thick_y - headroom)
        .min(inner_rx * 2 / 3)
        .max(3);
    let outer_rx = inner_rx + brick_thick_x;
    let outer_ry = inner_ry + brick_thick_y;
    let top_y = (hearth_y - outer_ry).max(0);

    let pizza_rx = ((inner_rx as f64 * 0.5).round() as i32).clamp(5, 16);
    let pizza_ry = ((pizza_rx as f64 * 0.4).round() as i32)
        .clamp(2, 6)
        .min((inner_ry - 1).max(2));
    let pizza_cx = cx;
    let pizza_cy = (hearth_y - pizza_ry - 1).max(top_y + brick_thick_y);

    let chimney = (rows >= 22 && top_y >= 5).then(|| {
        let w = if outer_rx >= 16 { 5 } else { 3 };
        Chimney {
            x0: cx - w / 2,
            w,
            top: top_y - 3,
        }
    });
    let lights = (rows >= 18).then_some(if rows >= 30 { 3 } else { 2 });
    let lights_bottom = lights.map_or(0, |sag| sag + 2);

    // Left of the oven: a log pyramid against the base, a stump further out, a shelf above.
    let left_end = cx - outer_rx - 2;
    let levels = ((left_end + 1) / 2)
        .min(6)
        .min(base_h + 2)
        .min(ground_y - 6);
    let woodpile = (levels >= 2).then(|| (left_end - (2 * levels - 2), levels));
    let stump = woodpile.and_then(|(x0, _)| {
        let sx = x0 - 8;
        (sx >= 1 && rows >= 16).then_some(sx)
    });
    let shelf_y = hearth_y - 3;
    let shelf = (rows >= 20 && left_end >= 12 && shelf_y - 2 > lights_bottom).then(|| {
        let w = (left_end - 2).min(17);
        (left_end - w + 1, w, shelf_y)
    });

    // Right of the oven (past the peel handle): the prep table.
    let right_start = cx + outer_rx + 5;
    let avail = cols - 1 - right_start;
    let table = (avail >= 14 && rows >= 16).then(|| (right_start, avail.min(26)));

    // Chalkboard on the wall above the table, clear of the lights and the bottle on the table.
    let menu_h = MENU_LINES.len() as i32 + 4;
    let menu_top = lights_bottom + 1;
    let menu = table.and_then(|(x0, w)| {
        let mw = w.min(22);
        (menu_top + menu_h <= ground_y - 8 && mw >= 16).then_some((x0 + (w - mw) / 2, mw, menu_top))
    });

    // Chili strings on the left wall, above the shelf (or the woodpile).
    let mut ristras = Vec::new();
    let peg_y = lights_bottom + 1;
    let floor_of_wall = shelf.map_or(ground_y - levels.max(0) - 2, |(_, _, y)| y - 4);
    let len = (floor_of_wall - peg_y - 1).min(7);
    if len >= 3 && left_end >= 10 {
        let n = if left_end >= 30 { 3 } else { 2 };
        let gap = (left_end / (n + 1)).max(4);
        for k in 0..n {
            let x = left_end - gap * (k + 1) + 2;
            if x >= 2 {
                ristras.push((x, peg_y, len - (k % 2)));
            }
        }
    }

    Layout {
        cols: cols_u,
        rows: rows_u,
        cx,
        ground_y,
        hearth_y,
        top_y,
        inner_rx,
        inner_ry,
        outer_rx,
        outer_ry,
        brick_thick_y,
        base_h,
        pizza_cx,
        pizza_cy,
        pizza_rx,
        pizza_ry,
        chimney,
        lights,
        woodpile,
        stump,
        shelf,
        table,
        menu,
        ristras,
    }
}

const MENU_LINES: [(&str, &str); 4] = [
    ("MARGHERITA", "9"),
    ("MARINARA", "8"),
    ("DIAVOLA", "11"),
    ("4 FORMAGGI", "12"),
];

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
    wood_lut: Vec<Rgb>,
    mortar: Rgb,
    cheese: Rgb,
    sauce: Rgb,
    pepperoni: Rgb,
    basil: Rgb,
    peel: Rgb,
    smoke: Rgb,
    bulb: Rgb,
    cached_layout: Option<Layout>,
}

fn lut_at(lut: &[Rgb], f: f64) -> Rgb {
    let max = lut.len() - 1;
    lut[((f.clamp(0.0, 1.0) * max as f64) as usize).min(max)]
}

fn put_str(surf: &mut Surface, x: i32, y: i32, s: &str, fg: Rgb, attrs: u8) {
    for (i, ch) in s.chars().enumerate() {
        if ch != ' ' {
            surf.set_glyph(x + i as i32, y, ch, Some(fg), attrs);
        }
    }
}

impl PizzaAnim {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        Self {
            brick_lut: build_oklab_lut(spec.brick, 24),
            fire_lut: build_oklab_lut(spec.fire, 32),
            crust_lut: build_oklab_lut(spec.crust, 16),
            wood_lut: build_oklab_lut(spec.wood, 12),
            mortar: spec.mortar,
            cheese: spec.cheese,
            sauce: spec.sauce,
            pepperoni: spec.pepperoni,
            basil: spec.basil,
            peel: spec.peel,
            smoke: spec.smoke,
            bulb: spec.bulb,
            cached_layout: None,
        }
    }

    /// One cell of running-bond brickwork: mortar lines or a shaded brick face.
    fn masonry(&self, surf: &mut Surface, x: i32, y: i32, shade: f64, attrs: u8) {
        let brick_row = y.div_euclid(2);
        let is_horiz_mortar = y.rem_euclid(2) == 0;
        let stagger = if brick_row.rem_euclid(2) == 0 { 0 } else { 3 };
        let is_vert_mortar = (x + stagger).rem_euclid(6) == 0;
        if is_horiz_mortar || is_vert_mortar {
            let ch = if is_horiz_mortar && is_vert_mortar {
                '┼'
            } else if is_horiz_mortar {
                '─'
            } else {
                '│'
            };
            surf.set_glyph(x, y, ch, Some(self.mortar), ATTR_DIM);
        } else {
            let shade = (shade + 0.2 * hash2d(x.div_euclid(6), brick_row, 503)).clamp(0.0, 1.0);
            let ch = if shade > 0.55 { '▓' } else { '▒' };
            surf.set_glyph(x, y, ch, Some(lut_at(&self.brick_lut, shade)), attrs);
        }
    }

    fn draw_lights(&self, surf: &mut Surface, l: &Layout, sag: i32, tn: f64) {
        let cols = l.cols as i32;
        let swags = (cols / 36).max(2);
        let seg = cols as f64 / swags as f64;
        let row_at = |x: i32| -> i32 {
            let u = (x as f64 / seg).fract();
            (sag as f64 * 4.0 * u * (1.0 - u)).round() as i32
        };
        let cable = scale_rgb(self.smoke, 0.55);
        for x in 0..cols {
            let r = row_at(x);
            let rn = row_at(x + 1);
            if rn > r {
                surf.set_glyph(x, r, '╮', Some(cable), ATTR_DIM);
                for y in r + 1..rn {
                    surf.set_glyph(x, y, '│', Some(cable), ATTR_DIM);
                }
                surf.set_glyph(x, rn, '╰', Some(cable), ATTR_DIM);
            } else if rn < r {
                surf.set_glyph(x, r, '╯', Some(cable), ATTR_DIM);
                for y in rn + 1..r {
                    surf.set_glyph(x, y, '│', Some(cable), ATTR_DIM);
                }
                surf.set_glyph(x, rn, '╭', Some(cable), ATTR_DIM);
            } else {
                surf.set_glyph(x, r, '─', Some(cable), ATTR_DIM);
            }
        }
        // Bulbs hang below the cable wherever it runs level, each twinkling on its own phase.
        let warm = self.fire_lut[self.fire_lut.len() * 3 / 4];
        let mut x = 3;
        let mut i = 0;
        while x < cols - 1 {
            let r = row_at(x);
            if row_at(x - 1) == r && row_at(x + 1) == r {
                let phase = hash2d(i, 7, 811) * std::f64::consts::TAU;
                let glow = 0.5 + 0.5 * (tn * (1.1 + 0.5 * hash2d(i, 3, 59)) + phase).sin();
                let base = if i % 3 == 1 { warm } else { self.bulb };
                let fg = scale_rgb(base, 0.45 + 0.55 * glow);
                let attrs = if glow > 0.75 {
                    ATTR_BOLD
                } else if glow > 0.3 {
                    ATTR_NORMAL
                } else {
                    ATTR_DIM
                };
                surf.set_glyph(x, r + 1, '●', Some(fg), attrs);
                i += 1;
            }
            x += 6;
        }
    }

    fn draw_chimney(&self, surf: &mut Surface, l: &Layout, ch: &Chimney, tn: f64) {
        let mid = ch.x0 + ch.w / 2;
        let max_h = ch.top.max(1) as f64;

        // Smoke plume, drifting right and up, thinning with height.
        for y in 0..ch.top {
            let h = (ch.top - y) as f64;
            let center = mid as f64 + h * 0.7 + (h * 0.4 - tn * 1.3).sin() * 1.2;
            let half = 0.8 + h * 0.42;
            let fade = (1.0 - h / (max_h + 3.0)).clamp(0.0, 1.0);
            for x in (center - half).floor() as i32..=(center + half).ceil() as i32 {
                let d = ((x as f64 - center) / half).abs();
                if d > 1.0 {
                    continue;
                }
                let n = value_noise2d(
                    x as f64 * 0.32 - tn * 0.6,
                    (y as f64 + tn * 2.6) * 0.45,
                    733,
                );
                let dens = n * (1.0 - d * d) * (0.35 + 0.65 * fade);
                if dens > 0.42 {
                    surf.set_glyph(x, y, '░', Some(self.smoke), ATTR_NORMAL);
                } else if dens > 0.27 {
                    surf.set_glyph(x, y, '·', Some(scale_rgb(self.smoke, 0.8)), ATTR_DIM);
                }
            }
        }

        // Sparks spat out of the flue.
        for i in 0..5 {
            let life = (tn * 0.45 + i as f64 * 0.213).fract();
            if life > 0.7 {
                continue;
            }
            let h = life * max_h * 1.1 + 0.6;
            let x = mid as f64 + h * 0.55 + (i as f64 * 2.3 + tn * 2.0).sin() * (0.5 + h * 0.15);
            let y = ch.top as f64 - h;
            let fg = lut_at(&self.fire_lut, 1.0 - life);
            let (glyph, attrs) = if life < 0.3 {
                ('*', ATTR_BOLD)
            } else {
                ('·', ATTR_NORMAL)
            };
            surf.set_glyph(x.round() as i32, y.round() as i32, glyph, Some(fg), attrs);
        }

        // Stack: a capped brick flue sitting on the crown of the dome.
        let cap = lut_at(&self.brick_lut, 0.75);
        for x in ch.x0 - 1..=ch.x0 + ch.w {
            surf.set_glyph(x, ch.top, '▄', Some(cap), ATTR_NORMAL);
        }
        for y in ch.top + 1..=l.top_y + 1 {
            surf.set_glyph(
                ch.x0,
                y,
                '▐',
                Some(lut_at(&self.brick_lut, 0.3)),
                ATTR_NORMAL,
            );
            for x in ch.x0 + 1..ch.x0 + ch.w - 1 {
                let shade = 0.35 + 0.3 * hash2d(x, y.div_euclid(2), 77);
                let glyph = if shade > 0.5 { '▓' } else { '▒' };
                surf.set_glyph(
                    x,
                    y,
                    glyph,
                    Some(lut_at(&self.brick_lut, shade)),
                    ATTR_NORMAL,
                );
            }
            surf.set_glyph(
                ch.x0 + ch.w - 1,
                y,
                '▌',
                Some(lut_at(&self.brick_lut, 0.3)),
                ATTR_NORMAL,
            );
        }
        // Hot glow at the lip of the flue.
        let glow = lut_at(&self.fire_lut, 0.6 + 0.3 * (tn * 5.0).sin().abs());
        surf.set_glyph(mid, ch.top, '▄', Some(glow), ATTR_BOLD);
    }

    fn draw_dome(&self, surf: &mut Surface, l: &Layout, t: f64, tn: f64) {
        let cx = l.cx;
        let hearth_y = l.hearth_y;
        let ember_tick = tick(t, 9.0);
        let fire_pulse = 0.5 + 0.5 * (t * 6.5).sin();
        let f_max = self.fire_lut.len() - 1;
        for y in l.top_y..hearth_y {
            let dy = (hearth_y - y) as f64;
            for x in (cx - l.outer_rx).max(0)..=(cx + l.outer_rx).min(l.cols as i32 - 1) {
                let dx = (x - cx) as f64;
                let inner_d =
                    ((dx / l.inner_rx as f64).powi(2) + (dy / l.inner_ry as f64).powi(2)).sqrt();
                let outer_d =
                    ((dx / l.outer_rx as f64).powi(2) + (dy / l.outer_ry as f64).powi(2)).sqrt();

                if inner_d < 1.0 {
                    // Inside the dome: flames rising from the back and sides.
                    let dome_h = (1.0 - dy / l.inner_ry as f64).clamp(0.0, 1.0);
                    let side_bias = (dx.abs() / l.inner_rx as f64).powf(1.4);
                    let n1 = value_noise2d(x as f64 * 0.24, y as f64 * 0.34 - tn * 5.2, 307);
                    let n2 = value_noise2d(x as f64 * 0.48 + 4.0, y as f64 * 0.62 - tn * 8.4, 389);
                    let flame = (n1 * 0.65 + n2 * 0.35)
                        * (0.45 + 0.55 * dome_h)
                        * (0.72 + 0.36 * side_bias);

                    if flame > 0.24 {
                        let heat = ((flame - 0.22) / 0.72).clamp(0.0, 1.0);
                        let fg = lut_at(&self.fire_lut, heat);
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
                        surf.set_glyph(x, y, '·', Some(self.fire_lut[f_max]), ATTR_BOLD);
                    }
                } else if outer_d <= 1.02 {
                    if inner_d < 1.12 {
                        // Fire-lit inner lip of the arch.
                        let warmth = 0.55 + 0.45 * fire_pulse * (1.0 - dy / l.outer_ry as f64);
                        let ch = if dx.abs() < 3.0 && y <= l.top_y + l.brick_thick_y {
                            '▓'
                        } else {
                            '▒'
                        };
                        surf.set_glyph(x, y, ch, Some(lut_at(&self.brick_lut, warmth)), ATTR_BOLD);
                    } else {
                        let shade = 0.25 + 0.45 * (1.0 - (outer_d - 0.5).clamp(0.0, 1.0));
                        self.masonry(surf, x, y, shade, ATTR_NORMAL);
                    }
                }
            }
        }

        // Hearth sill / stone ledge.
        let b_max = self.brick_lut.len() - 1;
        for x in (cx - l.outer_rx).max(0)..=(cx + l.outer_rx).min(l.cols as i32 - 1) {
            let ch = if x.rem_euclid(6) == 0 { '╤' } else { '═' };
            let warm = (x - cx).abs() < l.inner_rx;
            let (fg, attrs) = if warm {
                (self.brick_lut[b_max], ATTR_NORMAL)
            } else {
                (self.brick_lut[b_max / 3], ATTR_DIM)
            };
            surf.set_glyph(x, hearth_y, ch, Some(fg), attrs);
        }
    }

    /// Masonry plinth under the hearth with an arched log store, then the floor line.
    fn draw_base_and_floor(&self, surf: &mut Surface, l: &Layout) {
        let cols = l.cols as i32;
        let cx = l.cx;
        if l.base_h > 0 {
            let oh = l.base_h - 1;
            let ow = (l.inner_rx as f64 * 0.62).max(3.0);
            let arch = |dx: f64, y: i32, grow_x: f64, grow_y: f64| -> bool {
                let ny = (l.ground_y - y) as f64 / (oh as f64 + 0.35 + grow_y);
                (dx / (ow + grow_x)).powi(2) + ny * ny < 1.0
            };
            for y in l.hearth_y + 1..l.ground_y {
                for x in (cx - l.outer_rx + 1).max(0)..=(cx + l.outer_rx - 1).min(cols - 1) {
                    let dx = (x - cx) as f64;
                    if oh >= 2 && arch(dx, y, 0.0, 0.0) {
                        // Split logs stacked end-on, darker towards the back of the arch.
                        let r = l.ground_y - 1 - y;
                        if arch(dx, y, -1.5, -0.6) && (x - cx + r).rem_euclid(2) == 0 {
                            let tone = hash2d(x, y, 211);
                            let fg = lut_at(&self.wood_lut, 0.35 + 0.6 * tone);
                            let glyph = if tone > 0.55 { '◉' } else { '◎' };
                            let attrs = if r == 0 { ATTR_NORMAL } else { ATTR_DIM };
                            surf.set_glyph(x, y, glyph, Some(fg), attrs);
                        }
                    } else if oh >= 2 && arch(dx, y, 1.6, 0.9) {
                        // Voussoirs around the opening.
                        surf.set_glyph(x, y, '▓', Some(lut_at(&self.brick_lut, 0.5)), ATTR_NORMAL);
                    } else {
                        self.masonry(surf, x, y, 0.18, ATTR_NORMAL);
                    }
                }
            }
        }

        let floor = lerp_rgb(self.mortar, self.brick_lut[self.brick_lut.len() / 2], 0.45);
        for x in 0..cols {
            let glyph = if x.rem_euclid(9) == 4 { '┷' } else { '━' };
            let attrs = if (x - cx).abs() <= l.outer_rx {
                ATTR_NORMAL
            } else {
                ATTR_DIM
            };
            surf.set_glyph(x, l.ground_y, glyph, Some(floor), attrs);
        }
    }

    fn draw_left_side(&self, surf: &mut Surface, l: &Layout) {
        if let Some((x0, levels)) = l.woodpile {
            for k in 0..levels {
                let y = l.ground_y - 1 - k;
                for i in 0..levels - k {
                    let x = x0 + k + 2 * i;
                    let tone = hash2d(x, y, 97);
                    let fg = lut_at(&self.wood_lut, 0.4 + 0.6 * tone);
                    let glyph = if tone > 0.55 { '◉' } else { '◎' };
                    let attrs = if k == levels - 1 || tone > 0.8 {
                        ATTR_BOLD
                    } else {
                        ATTR_NORMAL
                    };
                    surf.set_glyph(x, y, glyph, Some(fg), attrs);
                }
            }
        }

        if let Some(sx) = l.stump {
            let y = l.ground_y - 1;
            put_str(surf, sx, y, "▐▓▓▌", self.wood_lut[2], ATTR_NORMAL);
            put_str(
                surf,
                sx,
                y - 1,
                "▄▄▄▄",
                lut_at(&self.wood_lut, 0.85),
                ATTR_NORMAL,
            );
            // Axe bitten into the stump, handle leaning right.
            surf.set_glyph(sx + 1, y - 1, '◢', Some(STEEL), ATTR_BOLD);
            surf.set_glyph(sx + 2, y - 2, '╱', Some(self.peel), ATTR_NORMAL);
            surf.set_glyph(sx + 3, y - 3, '╱', Some(self.peel), ATTR_NORMAL);
            // Kindling chips on the floor.
            surf.set_glyph(sx - 1, y, '`', Some(self.wood_lut[6]), ATTR_DIM);
            surf.set_glyph(sx + 5, y, ',', Some(self.wood_lut[6]), ATTR_DIM);
        }

        if let Some((x0, w, y)) = l.shelf {
            let board = lut_at(&self.wood_lut, 0.6);
            for x in x0..x0 + w {
                surf.set_glyph(x, y, '━', Some(board), ATTR_NORMAL);
            }
            surf.set_glyph(x0 + 1, y + 1, '◥', Some(scale_rgb(board, 0.7)), ATTR_DIM);
            surf.set_glyph(
                x0 + w - 2,
                y + 1,
                '◤',
                Some(scale_rgb(board, 0.7)),
                ATTR_DIM,
            );
            let contents = [
                self.sauce,
                self.cheese,
                self.basil,
                OLIVE_OIL,
                self.pepperoni,
            ];
            let glass = scale_rgb(self.smoke, 1.1);
            let mut x = x0 + 1;
            let mut k = 0;
            while x + 2 < x0 + w {
                put_str(surf, x, y - 2, "╒═╕", glass, ATTR_DIM);
                surf.set_glyph(x, y - 1, '│', Some(glass), ATTR_DIM);
                surf.set_glyph(x + 1, y - 1, '▓', Some(contents[k % 5]), ATTR_BOLD);
                surf.set_glyph(x + 2, y - 1, '│', Some(glass), ATTR_DIM);
                x += 4;
                k += 1;
            }
        }
    }

    fn draw_table(&self, surf: &mut Surface, l: &Layout, x0: i32, w: i32, tn: f64) {
        let top = l.ground_y - 3;
        let board = lut_at(&self.wood_lut, 0.7);
        for x in x0..x0 + w {
            let glyph = if x == x0 + 1 || x == x0 + w - 2 {
                '╤'
            } else {
                '═'
            };
            surf.set_glyph(x, top, glyph, Some(board), ATTR_NORMAL);
        }
        for y in top + 1..l.ground_y {
            surf.set_glyph(x0 + 1, y, '│', Some(scale_rgb(board, 0.75)), ATTR_DIM);
            surf.set_glyph(x0 + w - 2, y, '│', Some(scale_rgb(board, 0.75)), ATTR_DIM);
        }

        let right = x0 + w - 2;
        let mut x = x0 + 2;
        // Dough ball dusted with flour.
        if x + 4 <= right {
            let dough = lerp_rgb(self.cheese, (255, 250, 236), 0.35);
            put_str(surf, x, top - 1, "▟██▙", dough, ATTR_BOLD);
            surf.set_glyph(x + 4, top - 1, '·', Some(dough), ATTR_DIM);
            x += 6;
        }
        // Bowl of tomatoes.
        if x + 5 <= right {
            let tomato = lerp_rgb(self.pepperoni, (255, 96, 72), 0.45);
            put_str(
                surf,
                x,
                top - 1,
                "╰───╯",
                scale_rgb(self.smoke, 1.2),
                ATTR_NORMAL,
            );
            put_str(surf, x + 1, top - 2, "●●●", tomato, ATTR_BOLD);
            surf.set_glyph(
                x + 2,
                top - 3,
                '●',
                Some(scale_rgb(tomato, 0.85)),
                ATTR_NORMAL,
            );
            x += 7;
        }
        // Potted basil, swaying a little.
        if x + 3 <= right {
            let pot = lut_at(&self.brick_lut, 0.7);
            put_str(surf, x, top - 1, "▐▓▌", pot, ATTR_NORMAL);
            let s = (tn * 0.8).sin();
            let sway = if s > 0.55 {
                1
            } else if s < -0.55 {
                -1
            } else {
                0
            };
            put_str(surf, x, top - 2, "♣♣♣", self.basil, ATTR_NORMAL);
            surf.set_glyph(
                x + 1 + sway,
                top - 3,
                '♣',
                Some(lerp_rgb(self.basil, (255, 255, 255), 0.2)),
                ATTR_BOLD,
            );
            x += 5;
        }
        // Olive oil bottle.
        if x < right {
            surf.set_glyph(x, top - 1, '█', Some(OLIVE_OIL), ATTR_NORMAL);
            surf.set_glyph(x, top - 2, '█', Some(OLIVE_OIL), ATTR_BOLD);
            surf.set_glyph(
                x,
                top - 3,
                '│',
                Some(scale_rgb(OLIVE_OIL, 0.8)),
                ATTR_NORMAL,
            );
            surf.set_glyph(x, top - 4, '▪', Some(self.wood_lut[3]), ATTR_NORMAL);
        }
        // Flour sack under the table.
        let sx = x0 + 3;
        if sx + 4 <= x0 + w - 2 {
            let sack = lerp_rgb(self.cheese, (236, 226, 210), 0.6);
            put_str(surf, sx, l.ground_y - 2, "▟██▙", sack, ATTR_NORMAL);
            put_str(surf, sx, l.ground_y - 1, "█  █", sack, ATTR_NORMAL);
            put_str(surf, sx + 1, l.ground_y - 1, "00", self.sauce, ATTR_BOLD);
        }
    }

    /// Wood-framed chalkboard menu; today's special gets a twinkling chalk star.
    fn draw_menu(&self, surf: &mut Surface, x0: i32, w: i32, y0: i32, tn: f64) {
        let frame = lut_at(&self.wood_lut, 0.55);
        let h = MENU_LINES.len() as i32 + 4;
        let (x1, y1) = (x0 + w - 1, y0 + h - 1);
        for x in x0 + 1..x1 {
            surf.set_glyph(x, y0, '━', Some(frame), ATTR_NORMAL);
            surf.set_glyph(x, y1, '━', Some(frame), ATTR_NORMAL);
        }
        for y in y0 + 1..y1 {
            surf.set_glyph(x0, y, '┃', Some(frame), ATTR_NORMAL);
            surf.set_glyph(x1, y, '┃', Some(frame), ATTR_NORMAL);
        }
        surf.set_glyph(x0, y0, '┏', Some(frame), ATTR_NORMAL);
        surf.set_glyph(x1, y0, '┓', Some(frame), ATTR_NORMAL);
        surf.set_glyph(x0, y1, '┗', Some(frame), ATTR_NORMAL);
        surf.set_glyph(x1, y1, '┛', Some(frame), ATTR_NORMAL);

        let chalk: Rgb = (226, 226, 214);
        let title = "PIZZE";
        let tx = x0 + (w - title.len() as i32) / 2;
        surf.draw_text(tx, y0 + 1, title, Some(chalk), None, ATTR_BOLD);
        let special = (tn / 6.0) as usize % MENU_LINES.len();
        for (i, (name, price)) in MENU_LINES.iter().enumerate() {
            let y = y0 + 3 + i as i32;
            let fg = if i == special {
                chalk
            } else {
                scale_rgb(chalk, 0.75)
            };
            surf.draw_text(x0 + 2, y, name, Some(fg), None, ATTR_NORMAL);
            let px = x1 - 1 - price.len() as i32;
            for x in x0 + 3 + name.len() as i32..px - 1 {
                surf.set_glyph(x, y, '·', Some(scale_rgb(chalk, 0.5)), ATTR_DIM);
            }
            surf.draw_text(px, y, price, Some(fg), None, ATTR_NORMAL);
            if i == special {
                let glow = 0.5 + 0.5 * (tn * 4.0).sin();
                let star = lerp_rgb(self.bulb, (255, 255, 255), glow * 0.5);
                let attrs = if glow > 0.5 { ATTR_BOLD } else { ATTR_NORMAL };
                surf.set_glyph(x0 + 1, y, '✶', Some(star), attrs);
            }
        }
        // Chalk smudges.
        surf.set_glyph(x1 - 2, y0 + 1, '~', Some(scale_rgb(chalk, 0.45)), ATTR_DIM);
    }

    /// A string of dried chilis hanging from a peg, swaying slightly.
    fn draw_ristra(&self, surf: &mut Surface, x: i32, y0: i32, len: i32, tn: f64) {
        let twine = scale_rgb(self.peel, 0.9);
        surf.set_glyph(x, y0, '╤', Some(self.wood_lut[4]), ATTR_NORMAL);
        surf.set_glyph(x, y0 + 1, '│', Some(twine), ATTR_DIM);
        let sway = (tn * 0.7 + x as f64 * 0.37).sin();
        for k in 0..len {
            let y = y0 + 2 + k;
            let off = if k % 2 == 0 { 0 } else { -1 } + i32::from(sway > 0.6 && k >= len / 2);
            let tone = hash2d(x, y, 151);
            let fg = lerp_rgb(self.pepperoni, (255, 84, 52), 0.25 + 0.5 * tone);
            let attrs = if tone > 0.6 { ATTR_BOLD } else { ATTR_NORMAL };
            surf.set_glyph(x + off, y, '♦', Some(fg), attrs);
            surf.set_glyph(x + off + 1, y, '♦', Some(scale_rgb(fg, 0.8)), ATTR_NORMAL);
        }
        let tip = y0 + 2 + len;
        surf.set_glyph(x, tip, '╵', Some(twine), ATTR_DIM);
    }

    fn draw_pizza(&self, surf: &mut Surface, l: &Layout, t: f64, tn: f64) {
        // Peel blade under the pizza, handle running out along the sill.
        let peel_y = l.hearth_y;
        for dx in -(l.pizza_rx + 1)..=(l.pizza_rx + 1) {
            let ch = if dx == -(l.pizza_rx + 1) {
                '╰'
            } else if dx == l.pizza_rx + 1 {
                '╯'
            } else {
                '─'
            };
            surf.set_glyph(l.pizza_cx + dx, peel_y, ch, Some(self.peel), ATTR_NORMAL);
        }
        let hx0 = l.pizza_cx + l.pizza_rx + 2;
        let hx1 = (l.cx + l.outer_rx + 3).min(l.cols as i32 - 1);
        for x in hx0..hx1 {
            surf.set_glyph(x, peel_y, '━', Some(self.peel), ATTR_BOLD);
        }
        if hx1 > hx0 {
            surf.set_glyph(hx1, peel_y, '╸', Some(self.peel), ATTR_BOLD);
        }

        let theta = t * 0.90;
        let rx_f = l.pizza_rx as f64;
        let ry_f = l.pizza_ry as f64;
        // Topping centres depend only on theta: compute them once per frame.
        let mut toppings = [(0.0_f64, 0.0_f64); 6];
        for (slot, (idx, &base_a)) in toppings.iter_mut().zip(TOPPING_ANGLES.iter().enumerate()) {
            let tr = if idx % 2 == 0 { 0.44 } else { 0.30 };
            let ta = base_a + theta;
            *slot = (tr * ta.cos(), tr * ta.sin());
        }

        for dy in -l.pizza_ry..=l.pizza_ry {
            for dx in -l.pizza_rx..=l.pizza_rx {
                let px = dx as f64 / rx_f;
                let py = dy as f64 / ry_f;
                let r = (px * px + py * py).sqrt();
                if r > 1.0 {
                    continue;
                }
                let x = l.pizza_cx + dx;
                let y = l.pizza_cy + dy;
                let ang = py.atan2(px) - theta;

                if r >= 0.76 {
                    let blister = 0.5 + 0.5 * (ang * 7.0).sin();
                    let fg = lut_at(&self.crust_lut, blister);
                    let (ch, attr) = if blister > 0.78 {
                        ('o', ATTR_DIM)
                    } else if blister > 0.35 {
                        ('▓', ATTR_BOLD)
                    } else {
                        ('▒', ATTR_NORMAL)
                    };
                    surf.set_glyph(x, y, ch, Some(fg), attr);
                    continue;
                }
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
                    let slice_line = (ang * 3.0).sin().abs() < 0.08 && r > 0.12;
                    let bubble =
                        value_noise2d((r * ang.cos()) * 4.0 + tn * 0.5, (r * ang.sin()) * 4.0, 613);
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

impl Animation for PizzaAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        // M2/M3: noise inputs use a wrapped time so `t * k` never nears i32 range.
        let tn = if t.is_finite() {
            t.rem_euclid(TICK_PERIOD)
        } else {
            0.0
        };
        // Strictly transparent background (bg: None on every cell)
        surf.clear_back(None);
        let cols_u = surf.cols;
        let rows_u = surf.rows;
        if cols_u < 16 || rows_u < 8 {
            return;
        }
        if !matches!(&self.cached_layout, Some(l) if l.cols == cols_u && l.rows == rows_u) {
            self.cached_layout = Some(build_layout(cols_u, rows_u));
        }
        let Some(l) = self.cached_layout.as_ref() else {
            return;
        };

        if let Some(sag) = l.lights {
            self.draw_lights(surf, l, sag, tn);
        }
        self.draw_dome(surf, l, t, tn);
        if let Some(ch) = &l.chimney {
            self.draw_chimney(surf, l, ch, tn);
        }
        if let Some((x0, w, y0)) = l.menu {
            self.draw_menu(surf, x0, w, y0, tn);
        }
        for &(x, y0, len) in &l.ristras {
            self.draw_ristra(surf, x, y0, len, tn);
        }
        self.draw_base_and_floor(surf, l);
        self.draw_left_side(surf, l);
        if let Some((x0, w)) = l.table {
            self.draw_table(surf, l, x0, w, tn);
        }
        self.draw_pizza(surf, l, t, tn);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(PizzaAnim::new(palette)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oven_stands_on_the_floor() {
        for &(cols, rows) in &[(80, 24), (120, 34), (200, 60), (40, 16), (16, 8)] {
            let l = build_layout(cols, rows);
            assert_eq!(l.ground_y, rows as i32 - 1);
            assert_eq!(l.hearth_y + l.base_h + 1, l.ground_y, "{cols}x{rows}");
            assert!(l.top_y >= 0 && l.top_y < l.hearth_y, "{cols}x{rows}");
            if let Some(ch) = &l.chimney {
                assert!(ch.top >= 1 && ch.top < l.top_y);
            }
        }
        let l = build_layout(120, 34);
        assert!(l.chimney.is_some() && l.woodpile.is_some() && l.table.is_some());
    }
}
