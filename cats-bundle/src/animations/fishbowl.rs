use std::f64::consts::TAU;

use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, AirflowOpts, AnimError, Animation, AnimationMeta, Rgb,
    Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
};

use super::common::draw_tinted_line;

pub const META: AnimationMeta = AnimationMeta {
    slug: "fishbowl",
    title: "Fishbowl Watch",
    description: "Profile view of an inquisitive cat perched beside a bubbling glass fishbowl, head tracking back and forth as a bright fish loops in a figure-eight.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "cats",
    palettes: &["aquarium", "koi", "reef"],
    palette_swatches: &[
        [(126, 224, 248), (255, 146, 52), (172, 184, 208)],
        [(106, 228, 192), (246, 78, 86), (238, 214, 178)],
        [(94, 168, 248), (255, 218, 72), (136, 148, 182)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

struct PaletteSpec {
    glass_stops: &'static [Rgb],
    water_fg: Rgb,
    fish_stops: &'static [Rgb],
    cat_stops: &'static [Rgb],
    eye_fg: Rgb,
    ear_inner_fg: Rgb,
    plant_fg: Rgb,
    pebble_fg: Rgb,
    table_fg: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "koi" => PaletteSpec {
            glass_stops: &[(74, 148, 134), (106, 228, 192), (222, 252, 244)],
            water_fg: (92, 196, 174),
            fish_stops: &[(246, 78, 86), (255, 178, 118), (255, 244, 236)],
            cat_stops: &[(168, 132, 92), (218, 184, 142), (246, 226, 198)],
            eye_fg: (126, 234, 148),
            ear_inner_fg: (238, 152, 162),
            plant_fg: (68, 182, 108),
            pebble_fg: (128, 148, 138),
            table_fg: (132, 104, 78),
        },
        "reef" => PaletteSpec {
            glass_stops: &[(62, 108, 192), (94, 168, 248), (206, 238, 255)],
            water_fg: (86, 148, 232),
            fish_stops: &[(236, 146, 36), (255, 218, 72), (255, 248, 196)],
            cat_stops: &[(92, 104, 138), (136, 148, 182), (196, 206, 234)],
            eye_fg: (255, 218, 86),
            ear_inner_fg: (224, 142, 168),
            plant_fg: (72, 196, 164),
            pebble_fg: (118, 132, 174),
            table_fg: (98, 112, 148),
        },
        _ => PaletteSpec {
            glass_stops: &[(68, 156, 196), (126, 224, 248), (228, 250, 255)],
            water_fg: (106, 198, 232),
            fish_stops: &[(228, 86, 36), (255, 146, 52), (255, 228, 136)],
            cat_stops: &[(108, 122, 148), (164, 176, 202), (220, 228, 244)],
            eye_fg: (156, 246, 128),
            ear_inner_fg: (238, 148, 162),
            plant_fg: (78, 196, 118),
            pebble_fg: (132, 152, 168),
            table_fg: (128, 102, 76),
        },
    }
}

struct FishbowlWatch {
    glass_lut: Vec<Rgb>,
    fish_lut: Vec<Rgb>,
    cat_lut: Vec<Rgb>,
    spec: PaletteSpec,
}

impl FishbowlWatch {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        let glass_lut = build_oklab_lut(spec.glass_stops, 24);
        let fish_lut = build_oklab_lut(spec.fish_stops, 24);
        let cat_lut = build_oklab_lut(spec.cat_stops, 24);
        Self {
            glass_lut,
            fish_lut,
            cat_lut,
            spec,
        }
    }

    fn render_bowl_and_fish(
        &self,
        surf: &mut Surface,
        bowl_cx: i32,
        table_y: i32,
        bowl_rx: i32,
        bowl_h: i32,
        t: f64,
    ) -> (f64, f64) {
        let top_y = table_y - bowl_h;
        let glass_dim = self.glass_lut[0];
        let glass_mid = self.glass_lut[self.glass_lut.len() / 2];
        let glass_hi = self.glass_lut[self.glass_lut.len() - 1];

        let rim_hw = (bowl_rx - 3).max(4);
        let water_y = top_y + 2;

        // Top rim lip
        surf.set_glyph(bowl_cx - rim_hw, top_y, '╭', Some(glass_hi), ATTR_BOLD);
        surf.set_glyph(bowl_cx + rim_hw, top_y, '╮', Some(glass_hi), ATTR_BOLD);
        for x in (bowl_cx - rim_hw + 1)..(bowl_cx + rim_hw) {
            surf.set_glyph(x, top_y, '─', Some(glass_mid), ATTR_NORMAL);
        }

        // Curved glass walls & interior water / gravel / plants
        let bowl_mid_y = top_y as f64 + bowl_h as f64 * 0.52;
        let mut wall_spans: Vec<(i32, i32)> = Vec::new();
        let _ = &mut wall_spans; // unused; compute analytically per row for zero allocation!

        for row in 1..bowl_h {
            let y = top_y + row;
            let norm = (y as f64 - bowl_mid_y) / (bowl_h as f64 * 0.52);
            let curve = (1.0 - (norm * 0.85).powi(2)).max(0.18).sqrt();
            let row_hw = ((bowl_rx as f64 * curve).round() as i32).max(rim_hw - 1);

            let lx = bowl_cx - row_hw;
            let rx = bowl_cx + row_hw;

            let (lch, rch) = if row == 1 {
                ('╲', '╱')
            } else if row == bowl_h - 1 {
                ('╰', '╯')
            } else if norm < -0.2 {
                ('/', '\\')
            } else if norm > 0.35 {
                ('\\', '/')
            } else {
                ('│', '│')
            };

            if row == bowl_h - 1 {
                surf.set_glyph(lx, y, lch, Some(glass_mid), ATTR_NORMAL);
                surf.set_glyph(rx, y, rch, Some(glass_mid), ATTR_NORMAL);
                for x in (lx + 1)..rx {
                    surf.set_glyph(x, y, '─', Some(glass_mid), ATTR_NORMAL);
                }
            } else {
                surf.set_glyph(lx, y, lch, Some(glass_hi), ATTR_BOLD);
                surf.set_glyph(rx, y, rch, Some(glass_mid), ATTR_NORMAL);

                // Left glass specular gleam
                if row > 1 && row < bowl_h - 2 {
                    surf.set_glyph(lx + 2, y, '╎', Some(glass_hi), ATTR_DIM);
                }

                // Water surface ripple
                if y == water_y {
                    for x in (lx + 1)..rx {
                        let wave = (x as f64 * 0.65 - t * 3.8).sin();
                        let ch = if wave > 0.35 {
                            '~'
                        } else if wave < -0.35 {
                            '∼'
                        } else {
                            '─'
                        };
                        surf.set_glyph(x, y, ch, Some(self.spec.water_fg), ATTR_NORMAL);
                    }
                } else if y == bowl_h - 2 + top_y {
                    // Gravel pebbles at bottom of bowl
                    for x in (lx + 1)..rx {
                        let ch = match (x + row) % 4 {
                            0 => 'o',
                            1 => '░',
                            2 => '·',
                            _ => '◦',
                        };
                        surf.set_glyph(x, y, ch, Some(self.spec.pebble_fg), ATTR_DIM);
                    }
                } else if y > water_y {
                    // Sparse water shimmer specks inside bowl
                    for x in (lx + 3)..(rx - 1) {
                        if hash2d(x, y, (t * 2.0) as i32) > 0.94 {
                            surf.set_glyph(x, y, '·', Some(glass_dim), ATTR_DIM);
                        }
                    }
                }
            }
        }

        // Swaying aquatic plants anchored to the gravel floor
        let plant_base_y = top_y + bowl_h - 2;
        let plant_h = (bowl_h - 4).clamp(2, 4);
        for (idx, px_off) in [-bowl_rx / 2, bowl_rx / 2 - 1].iter().enumerate() {
            let base_px = bowl_cx + *px_off;
            for h in 1..=plant_h {
                let py = plant_base_y - h;
                if py <= water_y {
                    break;
                }
                let sway = (t * 2.1 + h as f64 * 0.7 + idx as f64 * 1.5).sin();
                let ch = if sway > 0.2 {
                    ')'
                } else if sway < -0.2 {
                    '('
                } else {
                    '│'
                };
                let dx = if sway > 0.55 {
                    1
                } else if sway < -0.55 {
                    -1
                } else {
                    0
                };
                surf.set_glyph(base_px + dx, py, ch, Some(self.spec.plant_fg), ATTR_NORMAL);
            }
        }

        // Parametric figure-eight loop for the tiny fish!
        let omega = TAU / 3.4;
        let swim_rx = ((bowl_rx - 4).max(3)) as f64;
        let swim_ry = ((bowl_h - 5).max(2) as f64 * 0.42).max(1.2);
        let center_fy = (water_y + plant_base_y) as f64 * 0.5;

        let fx = bowl_cx as f64 + swim_rx * (omega * t).sin();
        let fy = center_fy + swim_ry * (2.0 * omega * t).sin();
        let vx = (omega * t).cos();
        let heading_right = vx >= 0.0;

        let f_ix = fx.round() as i32;
        let f_iy = fy.round() as i32;
        let wag = ((t * 11.0).sin() > 0.0) as usize;

        let fish_str: &str = match (heading_right, wag) {
            (true, 0) => "><>",
            (true, _) => "}<>",
            (false, 0) => "<><",
            (false, _) => "<>{",
        };

        let fish_hi = self.fish_lut[self.fish_lut.len() - 1];
        let fish_mid = self.fish_lut[self.fish_lut.len() / 2];
        draw_tinted_line(surf, f_ix - 1, f_iy, fish_str, |ch, idx| {
            let col = if (heading_right && idx == 2) || (!heading_right && idx == 0) {
                fish_hi
            } else {
                fish_mid
            };
            (ch, col, ATTR_BOLD)
        });

        // Rising bubbles from gravel & fish mouth
        let rise_span = (plant_base_y - water_y).max(2) as f64;
        for b in 0..4 {
            let b_age = (t * 0.95 + b as f64 * 0.65) % 2.4;
            let prog = b_age / 2.4;
            let by = (plant_base_y as f64 - prog * rise_span).round() as i32;
            let bx =
                bowl_cx + ((b - 1) * 2) + ((b_age * 4.2 + b as f64).sin() * 0.9).round() as i32;
            if by > water_y && by < plant_base_y {
                let b_ch = if prog > 0.72 {
                    'o'
                } else if prog > 0.35 {
                    '°'
                } else {
                    '·'
                };
                let b_attrs = if prog > 0.7 { ATTR_BOLD } else { ATTR_DIM };
                surf.set_glyph(bx, by, b_ch, Some(glass_hi), b_attrs);
            } else if by == water_y && b_age > 2.15 {
                surf.set_glyph(bx, water_y, '✧', Some(glass_hi), ATTR_BOLD);
            }
        }

        (fx, fy)
    }

    fn render_cat_profile(
        &self,
        surf: &mut Surface,
        cat_origin: (i32, i32),
        fish_pos: (f64, f64),
        bowl_ref: (i32, f64),
        t: f64,
    ) {
        let (cat_x, table_y) = cat_origin;
        let (fish_x, fish_y) = fish_pos;
        let (bowl_cx, bowl_mid_y) = bowl_ref;
        let cat_dark = self.cat_lut[0];
        let cat_mid = self.cat_lut[self.cat_lut.len() / 2];
        let cat_hi = self.cat_lut[self.cat_lut.len() - 1];

        // Compute head tracking offset from fish position relative to bowl center
        let look_x = ((fish_x - bowl_cx as f64) / 4.0).clamp(-1.0, 1.0).round() as i32;
        let look_up = fish_y < bowl_mid_y - 0.8;
        let look_down = fish_y > bowl_mid_y + 0.8;

        // Gentle tail curl oscillation behind the sitting cat
        let tail_sway = ((t * 1.9).sin() > 0.25) as usize;
        let ear_forward = look_x < 0;

        let head_dx = if look_x > 0 { 1 } else { 0 };
        let head_dy = if look_up {
            -1
        } else if look_down {
            1
        } else {
            0
        };

        // Sitting torso (5 rows above table)
        let body_y = table_y - 5;
        let body_lines: [&str; 5] = [
            "    ╭▓▓▓▒╮       ",
            "   ╭▓▓▓▓▒│       ",
            "   │▓▓▓▒▒│       ",
            if tail_sway == 0 {
                " ╭─╯▒▒░░▒╰╮      "
            } else {
                "~╰─╮▒▒░░▒╰╮      "
            },
            " ╰──┴┴──┴┴╯      ",
        ];

        for (dy, line) in body_lines.iter().enumerate() {
            draw_tinted_line(surf, cat_x, body_y + dy as i32, line, |ch, _| {
                if ch == '▓' {
                    return ('▓', cat_hi, ATTR_NORMAL);
                }
                if ch == '▒' {
                    return ('▒', cat_mid, ATTR_NORMAL);
                }
                if ch == '░' || ch == '~' {
                    return (ch, cat_dark, ATTR_DIM);
                }
                (ch, cat_mid, ATTR_NORMAL)
            });
        }

        // Articulated cat head in profile (tracks fish up/down & forward/back)
        let head_x = cat_x + 4 + head_dx;
        let head_y = body_y - 3 + head_dy;

        let ear_row = if ear_forward {
            "  /\\ /\\   "
        } else {
            " /\\ /\\    "
        };
        let eye_row = if look_up {
            " (  ^ > )="
        } else if look_down {
            " (  v > )="
        } else {
            " (  ◉ > )="
        };
        let jaw_row = "  ╰─ω──╯  ";

        let head_rows = [(0, ear_row), (1, eye_row), (2, jaw_row)];
        for (dy, line) in head_rows {
            draw_tinted_line(surf, head_x, head_y + dy, line, |ch, _| {
                if ch == '◉' || ch == '^' || ch == 'v' {
                    return (ch, self.spec.eye_fg, ATTR_BOLD);
                }
                if ch == '>' {
                    return ('▸', self.spec.eye_fg, ATTR_BOLD);
                }
                if ch == 'ω' {
                    return ('ω', self.spec.ear_inner_fg, ATTR_BOLD);
                }
                if ch == '=' {
                    return ('─', cat_hi, ATTR_DIM);
                }
                (ch, cat_hi, ATTR_BOLD)
            });
        }

        // Curious paw tap when the fish swings closest to the cat's side!
        if fish_x < bowl_cx as f64 - 2.0 {
            surf.set_glyph(cat_x + 11, table_y - 2, '╭', Some(cat_hi), ATTR_NORMAL);
            surf.set_glyph(cat_x + 12, table_y - 2, 'ω', Some(cat_hi), ATTR_BOLD);
        }
    }
}

impl Animation for FishbowlWatch {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols == 0 || surf.rows == 0 {
            return;
        }
        let cols = surf.cols as i32;
        let rows = surf.rows as i32;

        let table_y = (rows - 3).max(9);
        let bowl_h = (rows / 2).clamp(7, 13);
        let bowl_rx = (cols / 6).clamp(8, 14);

        let total_span = 14 + bowl_rx * 2 + 4;
        let start_x = ((cols - total_span) / 2).max(1);
        let cat_x = start_x;
        let bowl_cx = (start_x + 15 + bowl_rx).min(cols - bowl_rx - 2);

        // Tabletop line
        for x in 0..cols {
            let ch = if x % 8 == 0 { '╪' } else { '═' };
            surf.set_glyph(x, table_y, ch, Some(self.spec.table_fg), ATTR_DIM);
        }

        let (fish_x, fish_y) =
            self.render_bowl_and_fish(surf, bowl_cx, table_y, bowl_rx, bowl_h, t);
        let bowl_mid_y = (table_y - bowl_h) as f64 + bowl_h as f64 * 0.55;
        self.render_cat_profile(
            surf,
            (cat_x, table_y),
            (fish_x, fish_y),
            (bowl_cx, bowl_mid_y),
            t,
        );

        // Subtle ambient room light motes
        for i in 0..5 {
            let mx = ((i * 23 + 7) % cols.max(1)).clamp(0, cols - 1);
            let my = 1 + (i * 5) % (table_y - bowl_h - 1).max(2);
            if (t * 1.4 + i as f64).sin() > 0.55 && surf.get(mx, my).is_some_and(|c| c.glyph == ' ')
            {
                surf.set_glyph(
                    mx,
                    my,
                    '·',
                    Some(lerp_rgb(self.spec.table_fg, self.glass_lut[0], 0.5)),
                    ATTR_DIM,
                );
            }
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(FishbowlWatch::new(palette)))
}
