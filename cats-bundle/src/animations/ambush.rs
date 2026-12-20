use anim_core::{
    build_oklab_lut, ease_out_back, ease_out_cubic, lerp_rgb, AirflowOpts, AnimError, Animation,
    AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
};

use super::common::{draw_art_line, draw_floor_line, draw_tinted_line};

pub const META: AnimationMeta = AnimationMeta {
    slug: "ambush",
    title: "Box Ambush",
    description: "Corrugated cardboard box in the center; glowing eyes peer from inside, paws hook over the rim, and a cat springs out to bat at a passing moth before ducking back down.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "cats",
    palettes: &["cardboard", "midnight", "pastel"],
    palette_swatches: &[
        [(198, 148, 92), (255, 214, 72), (212, 218, 230)],
        [(128, 144, 174), (154, 255, 92), (96, 114, 154)],
        [(226, 166, 144), (98, 244, 232), (246, 232, 218)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const CYCLE_SECS: f64 = 4.5;

struct PaletteSpec {
    box_stops: &'static [Rgb],
    tape_fg: Rgb,
    eye_fg: Rgb,
    cat_stops: &'static [Rgb],
    ear_inner_fg: Rgb,
    nose_fg: Rgb,
    moth_fg: Rgb,
    spark_fg: Rgb,
    floor_fg: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "midnight" => PaletteSpec {
            box_stops: &[(76, 86, 112), (128, 144, 174), (182, 196, 224)],
            tape_fg: (164, 182, 212),
            eye_fg: (154, 255, 92),
            cat_stops: &[(62, 74, 108), (96, 114, 154), (154, 176, 218)],
            ear_inner_fg: (214, 138, 176),
            nose_fg: (224, 146, 182),
            moth_fg: (148, 224, 255),
            spark_fg: (218, 255, 164),
            floor_fg: (72, 82, 108),
        },
        "pastel" => PaletteSpec {
            box_stops: &[(168, 114, 96), (226, 166, 144), (248, 212, 192)],
            tape_fg: (242, 224, 206),
            eye_fg: (98, 244, 232),
            cat_stops: &[(198, 176, 158), (232, 214, 198), (248, 238, 226)],
            ear_inner_fg: (246, 152, 168),
            nose_fg: (242, 144, 162),
            moth_fg: (255, 226, 128),
            spark_fg: (186, 252, 246),
            floor_fg: (148, 124, 116),
        },
        _ => PaletteSpec {
            box_stops: &[(126, 88, 48), (198, 148, 92), (236, 194, 138)],
            tape_fg: (228, 208, 172),
            eye_fg: (255, 214, 72),
            cat_stops: &[(134, 142, 158), (184, 192, 208), (224, 230, 242)],
            ear_inner_fg: (242, 148, 158),
            nose_fg: (242, 138, 148),
            moth_fg: (255, 238, 164),
            spark_fg: (255, 232, 134),
            floor_fg: (118, 94, 68),
        },
    }
}

struct BoxAmbush {
    box_lut: Vec<Rgb>,
    cat_lut: Vec<Rgb>,
    spec: PaletteSpec,
}

impl BoxAmbush {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        let box_lut = build_oklab_lut(spec.box_stops, 24);
        let cat_lut = build_oklab_lut(spec.cat_stops, 24);
        Self {
            box_lut,
            cat_lut,
            spec,
        }
    }

    fn moth_pos(
        &self,
        phase: f64,
        cols: i32,
        box_cx: i32,
        rim_y: i32,
        cycle_idx: u64,
    ) -> (f64, f64, bool) {
        let dir = if cycle_idx.is_multiple_of(2) {
            1.0
        } else {
            -1.0
        };
        let span = (cols - 8).max(16) as f64;
        let start_x = if dir > 0.0 { 4.0 } else { cols as f64 - 5.0 };

        // Before swat (~2.15s), moth flutters smoothly across toward center-top of box
        let target_y = (rim_y - 4).max(2) as f64;
        if phase < 2.15 {
            let u = phase / 2.15;
            let mx = start_x + dir * (span * 0.52) * u;
            let my = target_y + (phase * 5.2).sin() * 1.4 - (1.0 - u) * 1.5;
            (mx, my.max(1.0), false)
        } else {
            // Knocked tumbling upward and away!
            let post_u = ((phase - 2.15) / (CYCLE_SECS - 2.15)).clamp(0.0, 1.0);
            let hit_x = box_cx as f64 + dir * 2.0;
            let mx = hit_x + dir * (span * 0.56) * ease_out_cubic(post_u);
            let my = target_y - (post_u * 6.5) + (post_u * 14.0).sin() * 0.9;
            (mx, my.max(1.0), post_u < 0.28)
        }
    }

    fn render_moth(&self, surf: &mut Surface, mx: f64, my: f64, startled: bool, phase: f64) {
        let ix = mx.round() as i32;
        let iy = my.round() as i32;
        let flap = ((phase * 18.0).sin() > 0.0) as usize;
        let glyph_str = if startled {
            "✦>o<✦"
        } else if flap == 0 {
            "~◈~"
        } else {
            "˙◈˙"
        };
        let offset = if startled { 2 } else { 1 };
        draw_art_line(
            surf,
            ix - offset,
            iy,
            glyph_str,
            if startled {
                self.spec.spark_fg
            } else {
                self.spec.moth_fg
            },
            ATTR_BOLD,
        );
        // Flutter wake dot
        let wake_x = ix - if flap == 0 { 3 } else { -3 };
        surf.set_glyph(wake_x, iy, '·', Some(self.spec.moth_fg), ATTR_DIM);
    }

    fn render_box(
        &self,
        surf: &mut Surface,
        box_rect: (i32, i32, i32, i32),
        jiggle_x: i32,
        eye_glow: f64,
        eye_offset: i32,
    ) {
        let (box_x, rim_y, box_w, box_h) = box_rect;
        let bx = box_x + jiggle_x;
        let box_dark = self.box_lut[0];
        let box_mid = self.box_lut[self.box_lut.len() / 2];
        let box_hi = self.box_lut[self.box_lut.len() - 1];

        let right_x = bx + box_w - 1;
        let bot_y = rim_y + box_h - 1;

        // Open top cardboard flaps angled outward
        let flap_y = rim_y - 1;
        surf.set_glyph(bx - 1, flap_y, '\\', Some(box_hi), ATTR_NORMAL);
        surf.set_glyph(right_x + 1, flap_y, '/', Some(box_hi), ATTR_NORMAL);
        for x in bx..=right_x {
            let ch = if x == bx {
                '┌'
            } else if x == right_x {
                '┐'
            } else if x < bx + 5 || x > right_x - 5 {
                '─'
            } else {
                ' '
            };
            if ch != ' ' {
                surf.set_glyph(x, flap_y, ch, Some(box_hi), ATTR_NORMAL);
            }
        }

        // Recessed shadow gap & glowing eyes inside box top opening
        for x in (bx + 1)..right_x {
            surf.set_glyph(x, rim_y, '░', Some(box_dark), ATTR_DIM);
        }
        surf.set_glyph(bx, rim_y, '├', Some(box_hi), ATTR_NORMAL);
        surf.set_glyph(right_x, rim_y, '┤', Some(box_hi), ATTR_NORMAL);

        if eye_glow > 0.08 {
            let eye_col = lerp_rgb(box_dark, self.spec.eye_fg, eye_glow);
            let eye_attrs = if eye_glow > 0.55 {
                ATTR_BOLD
            } else {
                ATTR_NORMAL
            };
            let eye_ch = if eye_glow > 0.6 { '◉' } else { '◦' };
            let mid_x = bx + box_w / 2 + eye_offset;
            surf.set_glyph(mid_x - 2, rim_y, eye_ch, Some(eye_col), eye_attrs);
            surf.set_glyph(mid_x + 2, rim_y, eye_ch, Some(eye_col), eye_attrs);
        }

        // Front corrugated box walls & packing tape
        for dy in 1..(box_h - 1) {
            let y = rim_y + dy;
            surf.set_glyph(bx, y, '│', Some(box_mid), ATTR_NORMAL);
            surf.set_glyph(right_x, y, '│', Some(box_mid), ATTR_NORMAL);
            for x in (bx + 1)..right_x {
                if dy == 1 {
                    surf.set_glyph(x, y, '─', Some(box_hi), ATTR_NORMAL);
                } else if dy == 2 && (x - (bx + box_w / 2)).abs() <= 2 {
                    let ch = if x == bx + box_w / 2 { '╪' } else { '═' };
                    surf.set_glyph(x, y, ch, Some(self.spec.tape_fg), ATTR_BOLD);
                } else if dy == box_h - 2 && x >= right_x - 7 && x <= right_x - 2 {
                    // L3: fixed char array instead of `chars().nth()` per cell.
                    const LABEL: [char; 5] = ['[', ':', ':', ':', ']'];
                    let idx = (x - (right_x - 7)) as usize;
                    let ch = LABEL.get(idx).copied().unwrap_or(' ');
                    surf.set_glyph(x, y, ch, Some(self.spec.tape_fg), ATTR_DIM);
                } else {
                    let tex = if ((x + dy) & 3) == 0 { '░' } else { ' ' };
                    if tex != ' ' {
                        surf.set_glyph(x, y, tex, Some(box_dark), ATTR_DIM);
                    }
                }
            }
        }

        // Bottom edge of box
        surf.set_glyph(bx, bot_y, '└', Some(box_dark), ATTR_NORMAL);
        surf.set_glyph(right_x, bot_y, '┘', Some(box_dark), ATTR_NORMAL);
        for x in (bx + 1)..right_x {
            surf.set_glyph(x, bot_y, '─', Some(box_mid), ATTR_NORMAL);
        }
    }

    fn render_paws_and_pop(
        &self,
        surf: &mut Surface,
        box_cx: i32,
        rim_y: i32,
        phase: f64,
        dir: f64,
    ) {
        let cat_mid = self.cat_lut[self.cat_lut.len() / 2];
        let cat_hi = self.cat_lut[self.cat_lut.len() - 1];

        // Stage 2: Paws hook over top edge + ear tips peek (0.95..1.70s)
        if (0.95..1.70).contains(&phase) {
            let u = ((phase - 0.95) / 0.75).clamp(0.0, 1.0);
            if u > 0.25 {
                draw_tinted_line(surf, box_cx - 5, rim_y - 1, " /^\\   /^\\ ", |ch, _| {
                    let col = if ch == '^' {
                        self.spec.ear_inner_fg
                    } else {
                        cat_hi
                    };
                    (ch, col, ATTR_NORMAL)
                });
            }
            // Hooked paws gripping box edge
            draw_tinted_line(surf, box_cx - 7, rim_y, "╭m╮       ╭m╮", |ch, _| {
                if ch == 'm' {
                    ('m', cat_hi, ATTR_BOLD)
                } else {
                    (ch, cat_mid, ATTR_NORMAL)
                }
            });
            return;
        }

        // Stage 3 & 4: Pop up, bat, and duck back down (1.70..3.75s)
        if (1.70..3.75).contains(&phase) {
            let pop_height = if phase < 2.15 {
                let u = ((phase - 1.70) / 0.45).clamp(0.0, 1.0);
                ease_out_back(u)
            } else if phase < 2.75 {
                1.0
            } else {
                let u = ((phase - 2.75) / 1.00).clamp(0.0, 1.0);
                1.0 - ease_out_cubic(u)
            };

            let rows_visible = (pop_height * 4.2).round() as i32;
            if rows_visible <= 0 {
                return;
            }

            let is_batting = (2.00..2.55).contains(&phase);
            let bat_arm_right = dir >= 0.0;

            let sprite: [&str; 4] = if is_batting {
                if bat_arm_right {
                    [
                        "   /\\_/\\    ✦╱ ",
                        "  ( ◉ω◉ )  ╱   ",
                        "  ╭▓▒░▒▓╮ ╱    ",
                        " ╭m╯   ╰─╯     ",
                    ]
                } else {
                    [
                        " ╲✦    /\\_/\\   ",
                        "   ╲  ( ◉ω◉ )  ",
                        "    ╲ ╭▓▒░▒▓╮  ",
                        "     ╰─╯   ╰m╮ ",
                    ]
                }
            } else {
                [
                    "   /\\_/\\       ",
                    "  ( ◉.◉ )      ",
                    "  ╭▓▒░▒▓╮      ",
                    " ╭m╯   ╰m╮     ",
                ]
            };

            let cat_x = box_cx - 7;
            for (idx, line) in sprite.iter().enumerate() {
                if (idx as i32) >= rows_visible {
                    break;
                }
                let y = rim_y - rows_visible + idx as i32;
                draw_tinted_line(surf, cat_x, y, line, |ch, _| {
                    if ch == '◉' {
                        return ('◉', self.spec.eye_fg, ATTR_BOLD);
                    }
                    if ch == '✦' {
                        return ('✦', self.spec.spark_fg, ATTR_BOLD);
                    }
                    if ch == '╲' || ch == '╱' {
                        return (ch, self.spec.spark_fg, ATTR_NORMAL);
                    }
                    if ch == 'ω' || ch == '.' {
                        return (ch, self.spec.nose_fg, ATTR_BOLD);
                    }
                    if ch == 'm' {
                        return ('ω', cat_hi, ATTR_BOLD);
                    }
                    if ch == '▓' {
                        return ('▓', cat_hi, ATTR_NORMAL);
                    }
                    if ch == '▒' {
                        return ('▒', cat_mid, ATTR_NORMAL);
                    }
                    if ch == '░' {
                        return ('░', self.cat_lut[0], ATTR_DIM);
                    }
                    (ch, cat_hi, ATTR_NORMAL)
                });
            }
        }
    }
}

impl Animation for BoxAmbush {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols == 0 || surf.rows == 0 {
            return;
        }
        let cols = surf.cols as i32;
        let rows = surf.rows as i32;

        let cycle_idx = (t / CYCLE_SECS).floor().max(0.0) as u64;
        let phase = t.rem_euclid(CYCLE_SECS);
        let dir = if cycle_idx.is_multiple_of(2) {
            1.0
        } else {
            -1.0
        };

        let box_w = (cols / 3).clamp(18, 24);
        let box_h = if rows < 15 { 4 } else { 5 };
        let box_cx = cols / 2;
        let box_x = box_cx - box_w / 2;
        let floor_y = (rows - 3).max(box_h + 4);
        let rim_y = floor_y - box_h;

        draw_floor_line(surf, floor_y, self.spec.floor_fg, self.box_lut[0], ATTR_DIM);

        // Box trembles slightly while cat prepares inside
        let jiggle_x = if (0.55..1.70).contains(&phase) && ((phase * 18.0).sin() > 0.72) {
            if ((phase * 9.0) as i32) & 1 == 0 {
                1
            } else {
                -1
            }
        } else {
            0
        };

        // Glowing eyes fade in inside the dark opening and track the moth
        let (mx, my, startled) = self.moth_pos(phase, cols, box_cx, rim_y, cycle_idx);
        let eye_glow = if phase < 0.25 {
            phase / 0.25 * 0.55
        } else if phase < 1.05 {
            0.55 + 0.45 * ((phase - 0.25) / 0.80).clamp(0.0, 1.0)
        } else if phase >= 3.65 {
            let blink = 1.0 - ((phase - 3.65) / 0.45).clamp(0.0, 1.0);
            blink * 0.85
        } else {
            0.0
        };
        let eye_offset = ((mx - box_cx as f64) / (cols as f64 * 0.25))
            .clamp(-1.0, 1.0)
            .round() as i32;

        self.render_box(
            surf,
            (box_x, rim_y, box_w, box_h),
            jiggle_x,
            eye_glow,
            eye_offset,
        );
        self.render_paws_and_pop(surf, box_cx + jiggle_x, rim_y, phase, dir);
        self.render_moth(surf, mx, my, startled, phase);

        // Quiet ambient wall starlight / dust specks
        for s in 0..6 {
            // cols >= 1 (guarded above), so the modulo is already in 0..cols.
            let sx = (s * 17 + 5) % cols;
            let sy = 1 + (s * 3) % (rim_y - 2).max(2);
            let twinkle = (t * 1.8 + s as f64 * 1.1).sin();
            if twinkle > 0.65 && surf.get(sx, sy).is_some_and(|c| c.glyph == ' ') {
                surf.set_glyph(sx, sy, '·', Some(self.spec.floor_fg), ATTR_DIM);
            }
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(BoxAmbush::new(palette)))
}
