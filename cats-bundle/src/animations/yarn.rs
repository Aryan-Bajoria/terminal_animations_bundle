use anim_core::{
    braille_char, build_oklab_lut, lerp_rgb, tick, AirflowOpts, AnimError, Animation,
    AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL, BRAILLE_BIT,
};

use super::common::{draw_floor_line, draw_tinted_line, SeededRng};

pub const META: AnimationMeta = AnimationMeta {
    slug: "yarn",
    title: "Yarn Ball Unravel",
    description: "Playful cat batting a wound ball of yarn across the floor, leaving a trailing wiggly ANSI thread that tangles into loops before resetting cleanly.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "cats",
    palettes: &["rose", "teal", "sunflower"],
    palette_swatches: &[
        [(246, 92, 128), (244, 224, 194), (178, 148, 228)],
        [(62, 214, 198), (238, 144, 62), (248, 196, 86)],
        [(252, 196, 54), (136, 152, 186), (242, 108, 92)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const SIM_HZ: f64 = 60.0;
const CYCLE_SECS: f64 = 11.0;
const CYCLE_STEPS: usize = 660;
const TRAIL_CAP: usize = 360;

struct PaletteSpec {
    yarn_stops: &'static [Rgb],
    cat_stops: &'static [Rgb],
    eye_fg: Rgb,
    nose_fg: Rgb,
    floor_fg: Rgb,
    spark_fg: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "teal" => PaletteSpec {
            yarn_stops: &[(32, 118, 118), (62, 214, 198), (186, 252, 244)],
            cat_stops: &[(162, 86, 36), (238, 144, 62), (255, 206, 138)],
            eye_fg: (126, 246, 192),
            nose_fg: (246, 142, 146),
            floor_fg: (98, 112, 128),
            spark_fg: (248, 196, 86),
        },
        "sunflower" => PaletteSpec {
            yarn_stops: &[(168, 108, 24), (252, 196, 54), (255, 240, 168)],
            cat_stops: &[(82, 94, 126), (136, 152, 186), (218, 226, 244)],
            eye_fg: (255, 224, 92),
            nose_fg: (242, 108, 92),
            floor_fg: (106, 102, 122),
            spark_fg: (242, 108, 92),
        },
        _ => PaletteSpec {
            yarn_stops: &[(148, 42, 72), (246, 92, 128), (255, 198, 214)],
            cat_stops: &[(192, 164, 132), (232, 206, 174), (250, 238, 220)],
            eye_fg: (178, 148, 228),
            nose_fg: (246, 126, 146),
            floor_fg: (122, 104, 96),
            spark_fg: (224, 186, 255),
        },
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum YarnPhase {
    Batting,
    Tangled,
    Resetting,
}

struct YarnUnravel {
    yarn_lut: Vec<Rgb>,
    cat_lut: Vec<Rgb>,
    spec: PaletteSpec,

    // Preallocated buffers (resized only on (cols, rows) change)
    cols: usize,
    rows: usize,
    cycle_idx: u64,
    step_in_cycle: usize,
    rng: SeededRng,

    trail: Vec<(f64, f64)>,
    braille_mask: Vec<u8>,
    braille_fresh: Vec<f64>,
    /// L2: cell indices set this frame, so clearing and drawing touch only the thread
    /// instead of three full-surface passes.
    braille_touched: Vec<usize>,

    ball_x: f64,
    ball_y: f64,
    ball_vx: f64,
    ball_vy: f64,
    ball_spin: f64,
    cat_x: f64,
    cat_facing_right: bool,
    bat_anim: f64,
    phase: YarnPhase,
}

impl YarnUnravel {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        let yarn_lut = build_oklab_lut(spec.yarn_stops, 24);
        let cat_lut = build_oklab_lut(spec.cat_stops, 24);
        Self {
            yarn_lut,
            cat_lut,
            spec,
            cols: 0,
            rows: 0,
            cycle_idx: u64::MAX,
            step_in_cycle: 0,
            rng: SeededRng::new(0x7A49_BA11),
            trail: Vec::with_capacity(TRAIL_CAP),
            braille_mask: Vec::new(),
            braille_fresh: Vec::new(),
            braille_touched: Vec::new(),
            ball_x: 20.0,
            ball_y: 20.0,
            ball_vx: 0.0,
            ball_vy: 0.0,
            ball_spin: 0.0,
            cat_x: 12.0,
            cat_facing_right: true,
            bat_anim: 0.0,
            phase: YarnPhase::Batting,
        }
    }

    fn ensure_buffers(&mut self, cols: usize, rows: usize) {
        let needed = cols * rows;
        if self.braille_mask.len() != needed {
            // Buffers are all-zero except touched cells; clear those before reshaping.
            self.clear_touched();
            self.braille_mask.resize(needed, 0);
            self.braille_fresh.resize(needed, 0.0);
            // Each segment plots at most 65 cells, and there are < TRAIL_CAP segments.
            let cap = needed.min(TRAIL_CAP * 65);
            if self.braille_touched.capacity() < cap {
                self.braille_touched
                    .reserve_exact(cap - self.braille_touched.len());
            }
        }
    }

    fn clear_touched(&mut self) {
        for &idx in &self.braille_touched {
            self.braille_mask[idx] = 0;
            self.braille_fresh[idx] = 0.0;
        }
        self.braille_touched.clear();
    }

    fn reset_cycle(&mut self, cols: usize, rows: usize, cycle_idx: u64) {
        self.cols = cols;
        self.rows = rows;
        self.cycle_idx = cycle_idx;
        self.step_in_cycle = 0;
        self.rng = SeededRng::new(0x91A7_C470 ^ cycle_idx.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        self.ensure_buffers(cols, rows);

        let w = cols as f64;
        let floor_y = (rows as f64 - 3.0).max(6.0);

        self.cat_x = (w * 0.16).clamp(8.0, (w - 14.0).max(8.0));
        self.cat_facing_right = true;
        self.ball_x = (self.cat_x + 9.0).clamp(12.0, (w - 6.0).max(12.0));
        self.ball_y = floor_y - 1.0;
        self.ball_vx = 19.0;
        self.ball_vy = -10.0;
        self.ball_spin = 0.0;
        self.bat_anim = 0.35;
        self.phase = YarnPhase::Batting;

        self.trail.clear();
        self.trail.push((self.ball_x - 3.0, floor_y));
        self.trail.push((self.ball_x, self.ball_y));
    }

    fn step_sim(&mut self, step: usize) {
        let dt = 1.0 / SIM_HZ;
        let w = self.cols as f64;
        let floor_y = (self.rows as f64 - 3.0).max(6.0);
        let min_x = 5.0;
        let max_x = (w - 5.0).max(min_x + 4.0);
        let t_sec = step as f64 / SIM_HZ;

        if self.bat_anim > 0.0 {
            self.bat_anim = (self.bat_anim - dt * 2.6).max(0.0);
        }

        if t_sec < 6.8 {
            self.phase = YarnPhase::Batting;
            // Periodic playful cat bats
            let to_ball = self.ball_x - self.cat_x;
            self.cat_facing_right = to_ball >= 0.0;

            let chase_speed = (w * 0.34).clamp(14.0, 32.0);
            if to_ball.abs() > 8.0 {
                self.cat_x += to_ball.signum() * chase_speed * dt;
            }
            self.cat_x = self.cat_x.clamp(8.0, (w - 10.0).max(8.0));

            // Bat when near the ball and ball has slowed or at initial launch
            let can_bat =
                (to_ball.abs() < 10.5 && self.ball_vx.abs() < 11.0 && self.ball_y >= floor_y - 1.6)
                    || step == 6;
            if can_bat {
                let dir = if self.ball_x > w * 0.72 {
                    -1.0
                } else if self.ball_x < w * 0.25 || self.cat_facing_right {
                    1.0
                } else {
                    -1.0
                };
                self.ball_vx = dir * self.rng.gen_range(20.0, 32.0);
                self.ball_vy = self.rng.gen_range(-16.0, -9.5);
                self.bat_anim = 1.0;
            }

            // Ball physics + floor bounce + wall rebound
            self.ball_vy += 32.0 * dt;
            self.ball_x += self.ball_vx * dt;
            self.ball_y += self.ball_vy * dt;
            self.ball_spin += self.ball_vx * dt * 0.8;

            if self.ball_x <= min_x {
                self.ball_x = min_x;
                self.ball_vx = self.ball_vx.abs() * 0.85;
            } else if self.ball_x >= max_x {
                self.ball_x = max_x;
                self.ball_vx = -self.ball_vx.abs() * 0.85;
            }

            if self.ball_y >= floor_y - 1.0 {
                self.ball_y = floor_y - 1.0;
                if self.ball_vy.abs() > 3.5 {
                    self.ball_vy = -self.ball_vy * 0.52;
                } else {
                    self.ball_vy = 0.0;
                }
                self.ball_vx *= 0.965;
            }

            // Record wiggly trail point every 2 steps
            if step.is_multiple_of(2) && self.trail.len() < TRAIL_CAP {
                let wiggle_y = (t_sec * 9.0 + self.ball_x * 0.35).sin() * 0.55;
                let py = (self.ball_y + 0.5 + wiggle_y).clamp(2.0, floor_y + 0.4);
                self.trail.push((self.ball_x, py));
            }
        } else if t_sec < 9.6 {
            self.phase = YarnPhase::Tangled;
            // Ball loops rapidly around the cat creating tangled coils
            let tangle_t = t_sec - 6.8;
            let loop_r_x = 10.5 * (1.0 - tangle_t / 3.8).max(0.35);
            let loop_r_y = 3.2;
            self.ball_x = (self.cat_x + (tangle_t * 6.5).cos() * loop_r_x).clamp(min_x, max_x);
            self.ball_y =
                (floor_y - 2.2 + (tangle_t * 11.0).sin() * loop_r_y).clamp(2.0, floor_y - 0.5);
            self.ball_spin += 14.0 * dt;
            if step.is_multiple_of(2) && self.trail.len() < TRAIL_CAP {
                self.trail.push((self.ball_x, self.ball_y));
            }
        } else {
            self.phase = YarnPhase::Resetting;
            // Cleanly retract & rewind trail back to starting spot
            let reset_u = ((t_sec - 9.6) / (CYCLE_SECS - 9.6)).clamp(0.0, 1.0);
            let keep = ((1.0 - reset_u) * self.trail.len() as f64).round() as usize;
            self.trail.truncate(keep.max(1));
            let start_x = (w * 0.16).clamp(8.0, (w - 14.0).max(8.0)) + 9.0;
            self.ball_x = self.ball_x + (start_x - self.ball_x) * (dt * 6.0).min(1.0);
            self.ball_y = floor_y - 1.0;
        }
    }

    fn sync_to_time(&mut self, cols: usize, rows: usize, t: f64) {
        let cycle_idx = (t / CYCLE_SECS).floor().max(0.0) as u64;
        let t_in_cycle = t.rem_euclid(CYCLE_SECS);
        let target_step = ((t_in_cycle * SIM_HZ).floor() as usize).min(CYCLE_STEPS);

        if self.cols != cols
            || self.rows != rows
            || self.cycle_idx != cycle_idx
            || target_step < self.step_in_cycle
        {
            self.reset_cycle(cols, rows, cycle_idx);
        }

        while self.step_in_cycle < target_step {
            let next_step = self.step_in_cycle + 1;
            self.step_sim(next_step);
            self.step_in_cycle = next_step;
        }
    }

    fn plot_braille_segment(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, freshness: f64) {
        let px0 = x0 * 2.0;
        let py0 = y0 * 4.0;
        let px1 = x1 * 2.0;
        let py1 = y1 * 4.0;
        let steps = ((px1 - px0).abs().max((py1 - py0).abs()).ceil() as i32).clamp(1, 64);

        for s in 0..=steps {
            let u = s as f64 / steps as f64;
            let px = (px0 + (px1 - px0) * u).round() as i32;
            let py = (py0 + (py1 - py0) * u).round() as i32;
            if px < 0 || py < 0 {
                continue;
            }
            let cx = (px / 2) as usize;
            let cy = (py / 4) as usize;
            if cx >= self.cols || cy >= self.rows {
                continue;
            }
            let sub_x = (px % 2) as usize;
            let sub_y = (py % 4) as usize;
            let idx = cy * self.cols + cx;
            if self.braille_mask[idx] == 0 {
                self.braille_touched.push(idx);
            }
            self.braille_mask[idx] |= BRAILLE_BIT[sub_y][sub_x];
            if freshness > self.braille_fresh[idx] {
                self.braille_fresh[idx] = freshness;
            }
        }
    }

    fn render_thread(&mut self, surf: &mut Surface) {
        self.clear_touched();

        let n = self.trail.len();
        if n < 2 {
            return;
        }

        for i in 1..n {
            let (x0, y0) = self.trail[i - 1];
            let (x1, y1) = self.trail[i];
            let freshness = i as f64 / (n - 1).max(1) as f64;
            self.plot_braille_segment(x0, y0, x1, y1, freshness);
        }

        let yarn_max = self.yarn_lut.len() - 1;
        let cols = self.cols.max(1);
        for &idx in &self.braille_touched {
            let mask = self.braille_mask[idx];
            let f = self.braille_fresh[idx];
            let ch = braille_char(mask);
            let col = self.yarn_lut[((f * yarn_max as f64) as usize).min(yarn_max)];
            let attrs = if f > 0.82 {
                ATTR_BOLD
            } else if f > 0.35 {
                ATTR_NORMAL
            } else {
                ATTR_DIM
            };
            let (cx, cy) = (idx % cols, idx / cols);
            surf.set_glyph(cx as i32, cy as i32, ch, Some(col), attrs);
        }
    }

    fn render_yarn_ball(&self, surf: &mut Surface, t_in_cycle: f64) {
        let bx = self.ball_x.round() as i32;
        let by = self.ball_y.round() as i32;
        let yarn_dark = self.yarn_lut[0];
        let yarn_mid = self.yarn_lut[self.yarn_lut.len() / 2];
        let yarn_hi = self.yarn_lut[self.yarn_lut.len() - 1];

        // Ball shrinks slightly as more thread unspools, then re-plumps during reset
        let compact_ball = self.phase == YarnPhase::Tangled
            || (self.phase == YarnPhase::Batting && t_in_cycle > 4.2);
        let spin_phase = ((self.ball_spin.abs() * 2.0) as i32) % 3;

        if compact_ball {
            let line = match spin_phase {
                0 => "(▒╱)",
                1 => "(▓─)",
                _ => "(▒\\)",
            };
            draw_tinted_line(surf, bx - 2, by, line, |ch, _| {
                let col = if ch == '▓' { yarn_hi } else { yarn_mid };
                (ch, col, ATTR_BOLD)
            });
        } else {
            let rows_art: [&str; 3] = match spin_phase {
                0 => [" ╭─▓─╮ ", "│╱▒▓╲│", " ╰─▒─╯ "],
                1 => [" ╭─▒─╮ ", "│─▓▒─│", " ╰─▓─╯ "],
                _ => [" ╭─▓─╮ ", "│╲▓▒╱│", " ╰─▒─╯ "],
            };
            for (dy, line) in rows_art.iter().enumerate() {
                draw_tinted_line(surf, bx - 3, by - 1 + dy as i32, line, |ch, _| {
                    let (col, attrs) = match ch {
                        '▓' => (yarn_hi, ATTR_BOLD),
                        '▒' | '╱' | '╲' | '─' => (yarn_mid, ATTR_NORMAL),
                        _ => (yarn_dark, ATTR_NORMAL),
                    };
                    (ch, col, attrs)
                });
            }
        }
    }

    fn render_cat(&self, surf: &mut Surface, floor_y: i32, t: f64) {
        let cx = self.cat_x.round() as i32;
        let cat_dark = self.cat_lut[0];
        let cat_mid = self.cat_lut[self.cat_lut.len() / 2];
        let cat_hi = self.cat_lut[self.cat_lut.len() - 1];

        let batting = self.bat_anim > 0.2;
        let trot_step = tick(t, 10.0) & 1;

        let sprite: [&str; 4] = if self.phase == YarnPhase::Tangled {
            [
                "    /\\_/\\     ",
                "   ( @_@ )    ",
                "  ╭▓▒░▒▓▒╮    ",
                "  ╰─┴┴─┴┴╯    ",
            ]
        } else if self.cat_facing_right {
            if batting {
                [
                    "       /\\_/\\  ",
                    "  ╭─▓▓▓(◉.◉ )✦",
                    " ─╯ ▓▓▒╰─┬──╯ ",
                    "   ╱  ╲  ╰m╮  ",
                ]
            } else if trot_step == 0 {
                [
                    "       /\\_/\\  ",
                    "  ╭─▓▓▓(◉.◉ ) ",
                    " ─╯ ▓▓▒╰─┬─╯  ",
                    "   ╱  ╲ ╱  ╲  ",
                ]
            } else {
                [
                    "       /\\_/\\  ",
                    "  ╭─▓▓▓(◉.◉ ) ",
                    " ─╯ ▓▓▒╰─┬─╯  ",
                    "    ╲ ╱  ╲ ╱  ",
                ]
            }
        } else if batting {
            [
                "  /\\_/\\       ",
                "✦( ◉.◉)▓▓▓─╮  ",
                " ╰──┬─╯▒▓▓ ╰─ ",
                "  ╭m╯  ╱  ╲   ",
            ]
        } else if trot_step == 0 {
            [
                "  /\\_/\\       ",
                " ( ◉.◉)▓▓▓─╮  ",
                "  ╰─┬─╯▒▓▓ ╰─ ",
                "  ╱  ╲ ╱  ╲   ",
            ]
        } else {
            [
                "  /\\_/\\       ",
                " ( ◉.◉)▓▓▓─╮  ",
                "  ╰─┬─╯▒▓▓ ╰─ ",
                "   ╲ ╱  ╲ ╱   ",
            ]
        };

        let left_x = cx - 7;
        for (dy, line) in sprite.iter().enumerate() {
            let y = floor_y - 3 + dy as i32;
            draw_tinted_line(surf, left_x, y, line, |ch, _| {
                if ch == '◉' || ch == '@' {
                    return (ch, self.spec.eye_fg, ATTR_BOLD);
                }
                if ch == '✦' {
                    return ('✦', self.spec.spark_fg, ATTR_BOLD);
                }
                if ch == '.' || ch == '_' && dy == 1 {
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
                    return ('░', cat_dark, ATTR_DIM);
                }
                (ch, lerp_rgb(cat_mid, cat_hi, 0.5), ATTR_NORMAL)
            });
        }
    }
}

impl Animation for YarnUnravel {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols == 0 || surf.rows == 0 {
            return;
        }
        self.sync_to_time(surf.cols, surf.rows, t);
        let floor_y = (surf.rows as i32 - 3).max(6);
        let t_in_cycle = t.rem_euclid(CYCLE_SECS);

        draw_floor_line(
            surf,
            floor_y + 1,
            self.spec.floor_fg,
            self.cat_lut[0],
            ATTR_DIM,
        );
        self.render_thread(surf);
        self.render_cat(surf, floor_y, t);
        self.render_yarn_ball(surf, t_in_cycle);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(YarnUnravel::new(palette)))
}
