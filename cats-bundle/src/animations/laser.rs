use std::f64::consts::PI;

use anim_core::{
    build_oklab_lut, ease_out_cubic, lerp_rgb, tick, AirflowOpts, AnimError, Animation,
    AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
};

use super::common::{draw_floor_line, draw_tinted_line, SeededRng};

pub const META: AnimationMeta = AnimationMeta {
    slug: "laser",
    title: "Laser Pointer Chase",
    description: "Bright ANSI laser dot darting erratically across a plank floor while an agile cat sprints, skids in a puff of dust, stalks, and pounces.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "cats",
    palettes: &["crimson", "emerald", "magenta"],
    palette_swatches: &[
        [(255, 48, 56), (158, 174, 206), (168, 118, 74)],
        [(68, 255, 132), (240, 148, 64), (108, 128, 152)],
        [(255, 78, 218), (216, 222, 236), (114, 108, 174)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const SIM_HZ: f64 = 60.0;
const CYCLE_SECS: f64 = 12.0;
const CYCLE_STEPS: usize = 720;
const TRAIL_CAP: usize = 20;
const DUST_CAP: usize = 24;

struct PaletteSpec {
    laser_stops: &'static [Rgb],
    cat_stops: &'static [Rgb],
    eye_fg: Rgb,
    floor_fg: Rgb,
    floor_accent_fg: Rgb,
    dust_fg: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "emerald" => PaletteSpec {
            laser_stops: &[(32, 112, 62), (68, 255, 132), (222, 255, 232)],
            cat_stops: &[(142, 76, 32), (240, 148, 64), (255, 206, 136)],
            eye_fg: (126, 255, 168),
            floor_fg: (86, 102, 122),
            floor_accent_fg: (118, 138, 164),
            dust_fg: (168, 184, 204),
        },
        "magenta" => PaletteSpec {
            laser_stops: &[(118, 32, 98), (255, 78, 218), (255, 224, 250)],
            cat_stops: &[(108, 118, 148), (186, 196, 222), (236, 240, 252)],
            eye_fg: (255, 164, 242),
            floor_fg: (92, 86, 142),
            floor_accent_fg: (128, 122, 188),
            dust_fg: (186, 178, 226),
        },
        _ => PaletteSpec {
            laser_stops: &[(118, 24, 28), (255, 48, 56), (255, 212, 208)],
            cat_stops: &[(74, 86, 116), (138, 154, 188), (204, 216, 240)],
            eye_fg: (255, 218, 86),
            floor_fg: (128, 88, 56),
            floor_accent_fg: (168, 118, 74),
            dust_fg: (198, 174, 142),
        },
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CatState {
    Dash,
    Skid,
    Stalk,
    Pounce,
}

#[derive(Clone, Copy, Default)]
struct TrailPoint {
    x: f64,
    y: f64,
    active: bool,
}

#[derive(Clone, Copy, Default)]
struct DustPuff {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    age: f64,
    life: f64,
}

struct LaserChase {
    laser_lut: Vec<Rgb>,
    cat_lut: Vec<Rgb>,
    spec: PaletteSpec,

    // Preallocated sim state
    cols: usize,
    rows: usize,
    cycle_idx: u64,
    step_in_cycle: usize,
    rng: SeededRng,

    dot_x: f64,
    dot_y: f64,
    dot_target_x: f64,
    dot_target_y: f64,
    dot_hold_steps: usize,

    cat_x: f64,
    cat_vx: f64,
    cat_facing_right: bool,
    cat_state: CatState,
    pounce_progress: f64,
    pounce_start_x: f64,
    pounce_target_x: f64,
    skid_timer: f64,
    pounce_cooldown: usize,

    trail: Vec<TrailPoint>,
    trail_head: usize,
    dust: Vec<DustPuff>,
}

impl LaserChase {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        let laser_lut = build_oklab_lut(spec.laser_stops, 24);
        let cat_lut = build_oklab_lut(spec.cat_stops, 24);
        Self {
            laser_lut,
            cat_lut,
            spec,
            cols: 0,
            rows: 0,
            cycle_idx: u64::MAX,
            step_in_cycle: 0,
            rng: SeededRng::new(0xC475_1A53),
            dot_x: 50.0,
            dot_y: 20.0,
            dot_target_x: 75.0,
            dot_target_y: 22.0,
            dot_hold_steps: 10,
            cat_x: 24.0,
            cat_vx: 0.0,
            cat_facing_right: true,
            cat_state: CatState::Dash,
            pounce_progress: 0.0,
            pounce_start_x: 24.0,
            pounce_target_x: 50.0,
            skid_timer: 0.0,
            pounce_cooldown: 0,
            trail: vec![TrailPoint::default(); TRAIL_CAP],
            trail_head: 0,
            dust: vec![DustPuff::default(); DUST_CAP],
        }
    }

    fn reset_cycle(&mut self, cols: usize, rows: usize, cycle_idx: u64) {
        self.cols = cols;
        self.rows = rows;
        self.cycle_idx = cycle_idx;
        self.step_in_cycle = 0;
        self.rng = SeededRng::new(0x5EED_C475 ^ cycle_idx.wrapping_mul(0x9E37_79B9_7F4A_7C15));

        let w = cols as f64;
        let floor_y = (rows as f64 - 4.0).max(5.0);

        self.cat_x = (w * 0.20).clamp(8.0, (w - 10.0).max(8.0));
        self.cat_vx = 18.0;
        self.cat_facing_right = true;
        self.cat_state = CatState::Dash;
        self.pounce_progress = 0.0;
        self.pounce_start_x = self.cat_x;
        self.pounce_target_x = w * 0.75;
        self.skid_timer = 0.0;
        self.pounce_cooldown = 0;

        self.dot_x = (w * 0.56).clamp(8.0, (w - 6.0).max(8.0));
        self.dot_y = floor_y - 1.0;
        self.dot_target_x = (w * 0.84).clamp(10.0, (w - 5.0).max(10.0));
        self.dot_target_y = floor_y - 1.5;
        self.dot_hold_steps = 8;

        for tp in &mut self.trail {
            *tp = TrailPoint::default();
        }
        self.trail_head = 0;
        for d in &mut self.dust {
            *d = DustPuff::default();
        }
    }

    fn spawn_dust(&mut self, x: f64, y: f64, dir: f64) {
        for d in &mut self.dust {
            if d.age >= d.life {
                d.x = x + self.rng.gen_range(-1.5, 1.5);
                d.y = y;
                d.vx = dir * self.rng.gen_range(4.0, 11.0);
                d.vy = self.rng.gen_range(-4.5, -1.2);
                d.age = 0.0;
                d.life = self.rng.gen_range(0.32, 0.58);
                break;
            }
        }
    }

    fn step_sim(&mut self, step: usize) {
        let dt = 1.0 / SIM_HZ;
        let w = self.cols as f64;
        let floor_y = (self.rows as f64 - 4.0).max(5.0);
        let min_x = 8.0;
        let max_x = (w - 9.0).max(min_x + 2.0);
        let top_floor = (floor_y - 5.0).max(3.0);

        // Choreographed early beats so sparse samples at t=0.5, 1.5, 3.0 show dash, skid, opposite dash, and pounce!
        match step {
            12 => {
                self.dot_target_x = max_x - 2.0;
                self.dot_target_y = floor_y - 1.0;
                self.dot_hold_steps = 22;
            }
            42 => {
                // Sharp snap back left -> triggers skid!
                self.dot_target_x = min_x + 4.0;
                self.dot_target_y = floor_y - 2.0;
                self.dot_hold_steps = 30;
            }
            115 => {
                // Pause in center-left for stalk -> pounce around t=2.7..3.1s
                self.dot_target_x = (w * 0.42).clamp(min_x, max_x);
                self.dot_target_y = floor_y;
                self.dot_hold_steps = 58;
            }
            _ => {}
        }

        // Update laser target erratically
        if self.dot_hold_steps > 0 {
            self.dot_hold_steps -= 1;
            // Subtle jitter while sitting
            self.dot_x += self.rng.gen_range(-0.35, 0.35);
            self.dot_y += self.rng.gen_range(-0.18, 0.18);
        } else {
            let dx = self.dot_target_x - self.dot_x;
            let dy = self.dot_target_y - self.dot_y;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist < 1.5 || step > 190 && self.rng.next_f64() < 0.045 {
                if self.rng.next_f64() < 0.42 {
                    self.dot_hold_steps = 18 + (self.rng.next_u64() % 32) as usize;
                }
                let span = (max_x - min_x).max(6.0);
                // Prefer darting across to the opposite side from the cat
                let side_bias = if self.cat_x < w * 0.5 {
                    self.rng.gen_range(0.45, 0.96)
                } else {
                    self.rng.gen_range(0.04, 0.55)
                };
                self.dot_target_x = (min_x + span * side_bias).clamp(min_x, max_x);
                self.dot_target_y = self.rng.gen_range(top_floor, floor_y + 0.5);
            } else {
                let speed = 64.0;
                let step_move = speed * dt;
                self.dot_x += (dx / dist) * step_move.min(dist);
                self.dot_y += (dy / dist) * step_move.min(dist);
            }
        }
        self.dot_x = self.dot_x.clamp(4.0, (w - 4.0).max(4.0));
        self.dot_y = self.dot_y.clamp(top_floor, floor_y + 0.4);

        // Record laser trail every 2 steps
        if step.is_multiple_of(2) {
            self.trail[self.trail_head] = TrailPoint {
                x: self.dot_x,
                y: self.dot_y,
                active: true,
            };
            self.trail_head = (self.trail_head + 1) % TRAIL_CAP;
        }

        // Update dust puffs
        for d in &mut self.dust {
            if d.age < d.life {
                d.x += d.vx * dt;
                d.y += d.vy * dt;
                d.vy += 12.0 * dt;
                d.vx *= 0.93;
                d.age += dt;
            }
        }

        // Cat state machine
        if self.pounce_cooldown > 0 {
            self.pounce_cooldown -= 1;
        }

        let to_dot = self.dot_x - self.cat_x;
        let abs_dist = to_dot.abs();

        match self.cat_state {
            CatState::Pounce => {
                self.pounce_progress += dt / 0.52;
                if self.pounce_progress >= 1.0 {
                    self.cat_x = self.pounce_target_x.clamp(min_x, max_x);
                    self.cat_vx = 0.0;
                    self.cat_state = CatState::Stalk;
                    self.pounce_cooldown = 28;
                    self.spawn_dust(self.cat_x - 2.0, floor_y, -1.0);
                    self.spawn_dust(self.cat_x + 2.0, floor_y, 1.0);
                    // Dot escapes right after pounce lands!
                    if (self.dot_x - self.cat_x).abs() < 6.0 {
                        self.dot_hold_steps = 0;
                        self.dot_target_x = if self.cat_x < w * 0.5 {
                            max_x - 3.0
                        } else {
                            min_x + 3.0
                        };
                    }
                } else {
                    let u = ease_out_cubic(self.pounce_progress);
                    self.cat_x =
                        self.pounce_start_x + (self.pounce_target_x - self.pounce_start_x) * u;
                }
            }
            CatState::Skid => {
                self.skid_timer -= dt;
                self.cat_x += self.cat_vx * dt;
                self.cat_vx *= 0.88;
                if step.is_multiple_of(3) {
                    let dir = if self.cat_facing_right { 1.0 } else { -1.0 };
                    self.spawn_dust(self.cat_x + dir * 3.0, floor_y, dir);
                }
                if self.skid_timer <= 0.0 || self.cat_vx.abs() < 4.5 {
                    self.cat_facing_right = to_dot >= 0.0;
                    self.cat_state = CatState::Dash;
                }
            }
            CatState::Stalk => {
                let desired_dir = if to_dot >= 0.0 { 1.0 } else { -1.0 };
                self.cat_facing_right = desired_dir > 0.0;
                self.cat_vx = desired_dir * 8.0;
                self.cat_x += self.cat_vx * dt;
                if abs_dist < 13.0 && self.pounce_cooldown == 0 {
                    self.cat_state = CatState::Pounce;
                    self.pounce_progress = 0.0;
                    self.pounce_start_x = self.cat_x;
                    self.pounce_target_x = self.dot_x.clamp(min_x, max_x);
                } else if abs_dist > 18.0 {
                    self.cat_state = CatState::Dash;
                }
            }
            CatState::Dash => {
                let desired_dir = if to_dot >= 0.0 { 1.0 } else { -1.0 };
                let moving_opposite = (desired_dir > 0.0 && self.cat_vx < -14.0)
                    || (desired_dir < 0.0 && self.cat_vx > 14.0);

                if moving_opposite {
                    self.cat_state = CatState::Skid;
                    self.skid_timer = 0.34;
                    self.spawn_dust(self.cat_x, floor_y, -desired_dir);
                } else if abs_dist < 11.5 && self.dot_hold_steps > 10 && self.pounce_cooldown == 0 {
                    self.cat_state = CatState::Pounce;
                    self.pounce_progress = 0.0;
                    self.pounce_start_x = self.cat_x;
                    self.pounce_target_x = self.dot_x.clamp(min_x, max_x);
                } else if abs_dist < 14.0 && self.dot_hold_steps > 14 {
                    self.cat_state = CatState::Stalk;
                } else {
                    self.cat_facing_right = desired_dir > 0.0;
                    let max_speed = (w * 0.62).clamp(24.0, 56.0);
                    let target_vx = desired_dir * max_speed;
                    self.cat_vx += (target_vx - self.cat_vx) * (dt * 7.5).min(1.0);
                    self.cat_x += self.cat_vx * dt;
                }
            }
        }
        self.cat_x = self.cat_x.clamp(min_x, max_x);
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

    fn render_cat(&self, surf: &mut Surface, floor_y: i32, t: f64) {
        let cx = self.cat_x.round() as i32;
        let cat_dark = self.cat_lut[0];
        let cat_mid = self.cat_lut[self.cat_lut.len() / 2];
        let cat_hi = self.cat_lut[self.cat_lut.len() - 1];

        let lift_y = if self.cat_state == CatState::Pounce {
            let arc = (self.pounce_progress * PI).sin();
            (arc * 4.5).round() as i32
        } else {
            0
        };
        let base_y = floor_y - lift_y;

        let sprite: [&str; 4] = match (self.cat_state, self.cat_facing_right) {
            (CatState::Dash, true) => {
                if tick(t, 14.0) & 1 == 0 {
                    [
                        "          /\\_/\\  ",
                        "   ╭──▓▓▓▓(◉.◉ )>",
                        " ──╯ ▓▒▓▒▒╰─┬─╯  ",
                        "   ╱   ╲   ╱  ╲  ",
                    ]
                } else {
                    [
                        "          /\\_/\\  ",
                        "  ╭───▓▓▓▓(◉.◉ )>",
                        "──╯  ▓▒▓▒▒╰─┬─╯  ",
                        "    ╲ ╱    ╲ ╱   ",
                    ]
                }
            }
            (CatState::Dash, false) => {
                if tick(t, 14.0) & 1 == 0 {
                    [
                        "  /\\_/\\          ",
                        "<( ◉.◉)▓▓▓▓──╮   ",
                        "  ╰─┬─╯▒▒▓▒▓ ╰── ",
                        "  ╱  ╲   ╱   ╲   ",
                    ]
                } else {
                    [
                        "  /\\_/\\          ",
                        "<( ◉.◉)▓▓▓▓───╮  ",
                        "  ╰─┬─╯▒▒▓▒▓  ╰──",
                        "   ╲ ╱    ╲ ╱    ",
                    ]
                }
            }
            (CatState::Skid, true) => [
                "     │    /\\_/\\  ",
                "     ╰─▓▓▓(>_< ) ",
                "      ▓▓▒▒╰─┬──╯ ",
                "     ╱╱    ╱╱    ",
            ],
            (CatState::Skid, false) => [
                "  /\\_/\\    │     ",
                " ( >_<)▓▓▓─╯     ",
                " ╰──┬─╯▒▒▓▓      ",
                "    ╲╲    ╲╲     ",
            ],
            (CatState::Stalk, true) => {
                let wiggle = (((t * 10.0).sin()) > 0.0) as usize;
                if wiggle == 0 {
                    [
                        "         /\\_/\\   ",
                        " ╭~──▓▓▓▓(◉.◉ )  ",
                        " ╰──▓▓▒▓▒╰─ω──╯  ",
                        "    ╰─╯  ╰─╯     ",
                    ]
                } else {
                    [
                        "         /\\_/\\   ",
                        " ~╭──▓▓▓▓(◉.◉ )  ",
                        "  ╰─▓▓▒▓▒╰─ω──╯  ",
                        "    ╰─╯  ╰─╯     ",
                    ]
                }
            }
            (CatState::Stalk, false) => {
                let wiggle = (((t * 10.0).sin()) > 0.0) as usize;
                if wiggle == 0 {
                    [
                        "   /\\_/\\         ",
                        "  ( ◉.◉)▓▓▓▓──~╮ ",
                        "  ╰──ω─╯▒▓▒▓▓──╯ ",
                        "     ╰─╯  ╰─╯    ",
                    ]
                } else {
                    [
                        "   /\\_/\\         ",
                        "  ( ◉.◉)▓▓▓▓──╮~ ",
                        "  ╰──ω─╯▒▓▒▓▓─╯  ",
                        "     ╰─╯  ╰─╯    ",
                    ]
                }
            }
            (CatState::Pounce, true) => {
                if self.pounce_progress < 0.72 {
                    [
                        "          /\\_/\\  ",
                        "    ╭─▓▓▓▓(◉ω◉ ) ",
                        "   ╱ ▓▓▒▒╯ ╱ ╱   ",
                        "  ╰─╯     ╰─╯    ",
                    ]
                } else {
                    [
                        "   ╲   /\\_/\\   ╱ ",
                        "  ╭─▓▓▓(◉.◉ ) ✦  ",
                        "  ╰─▓▓▒╰┬─┬─╯    ",
                        "        ╰─╯      ",
                    ]
                }
            }
            (CatState::Pounce, false) => {
                if self.pounce_progress < 0.72 {
                    [
                        "  /\\_/\\          ",
                        " ( ◉ω◉)▓▓▓▓─╮    ",
                        "   ╲ ╲ ╰▒▒▓▓ ╲   ",
                        "    ╰─╯     ╰─╯  ",
                    ]
                } else {
                    [
                        " ╲   /\\_/\\   ╱   ",
                        "  ✦ ( ◉.◉)▓▓▓─╮  ",
                        "    ╰─┬─┬╯▒▓▓─╯  ",
                        "      ╰─╯        ",
                    ]
                }
            }
        };

        let left_x = cx - 8;
        for (row_idx, line) in sprite.iter().enumerate() {
            let y = base_y - 3 + row_idx as i32;
            draw_tinted_line(surf, left_x, y, line, |ch, _| {
                if ch == '◉' || ch == '>' || ch == '<' && row_idx == 1 {
                    return (ch, self.spec.eye_fg, ATTR_BOLD);
                }
                if ch == '✦' {
                    return ('✦', self.laser_lut[self.laser_lut.len() - 1], ATTR_BOLD);
                }
                if ch == '▓' {
                    return ('▓', cat_hi, ATTR_BOLD);
                }
                if ch == '▒' {
                    return ('▒', cat_mid, ATTR_NORMAL);
                }
                if ch == 'ω' || ch == '.' {
                    return (ch, cat_hi, ATTR_BOLD);
                }
                let col = if row_idx == 3 { cat_dark } else { cat_mid };
                (ch, col, ATTR_NORMAL)
            });
        }
    }
}

impl Animation for LaserChase {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols == 0 || surf.rows == 0 {
            return;
        }
        self.sync_to_time(surf.cols, surf.rows, t);

        let cols = surf.cols as i32;
        let rows = surf.rows as i32;
        let floor_y = (rows - 4).max(5);

        // Floor boards & subtle perspective baseboard
        draw_floor_line(
            surf,
            floor_y - 2,
            lerp_rgb(self.spec.floor_fg, (40, 40, 50), 0.5),
            self.spec.floor_fg,
            ATTR_DIM,
        );
        draw_floor_line(
            surf,
            floor_y + 1,
            self.spec.floor_fg,
            self.spec.floor_accent_fg,
            ATTR_DIM,
        );
        if floor_y + 3 < rows {
            draw_floor_line(
                surf,
                floor_y + 3,
                self.spec.floor_accent_fg,
                self.spec.floor_fg,
                ATTR_DIM,
            );
        }

        // Subtle pointer beam glint from upper-left or upper-right corner
        let laser_max = self.laser_lut.len() - 1;
        let origin_x = if self.dot_x > cols as f64 * 0.5 {
            2
        } else {
            cols - 3
        };
        let dx = self.dot_x.round() as i32 - origin_x;
        let dy = self.dot_y.round() as i32 - 1;
        let glint_tick = tick(t, 12.0);
        for step in 1..=6 {
            let frac = step as f64 / 7.0;
            if glint_tick.wrapping_add(step).rem_euclid(4) == 0 {
                let bx = origin_x + (dx as f64 * frac) as i32;
                let by = 1 + (dy as f64 * frac) as i32;
                surf.set_glyph(bx, by, '·', Some(self.laser_lut[4]), ATTR_DIM);
            }
        }

        // Laser afterimage trail
        for i in 0..TRAIL_CAP {
            let idx = (self.trail_head + i) % TRAIL_CAP;
            let tp = self.trail[idx];
            if !tp.active {
                continue;
            }
            let age_frac = i as f64 / TRAIL_CAP as f64;
            let tx = tp.x.round() as i32;
            let ty = tp.y.round() as i32;
            let col = self.laser_lut[((age_frac * laser_max as f64) as usize).min(laser_max)];
            let (ch, attrs) = if age_frac < 0.35 {
                ('.', ATTR_DIM)
            } else if age_frac < 0.72 {
                ('·', ATTR_DIM)
            } else {
                ('∘', ATTR_NORMAL)
            };
            surf.set_glyph(tx, ty, ch, Some(col), attrs);
        }

        // Dust puffs from skids and pounce landings
        for d in &self.dust {
            if d.age < d.life {
                let life_frac = d.age / d.life;
                let (ch, attrs) = if life_frac < 0.45 {
                    ('░', ATTR_NORMAL)
                } else {
                    ('·', ATTR_DIM)
                };
                surf.set_glyph(
                    d.x.round() as i32,
                    d.y.round() as i32,
                    ch,
                    Some(self.spec.dust_fg),
                    attrs,
                );
            }
        }

        // Cat sprite
        self.render_cat(surf, floor_y, t);

        // Bright laser dot & glow halo on top so the dot always stays crisp
        let lx = self.dot_x.round() as i32;
        let ly = self.dot_y.round() as i32;
        let pulse = 0.5 + 0.5 * (t * 22.0).sin();
        let halo_ch = if pulse > 0.5 { '·' } else { ':' };
        surf.set_glyph(
            lx - 1,
            ly,
            halo_ch,
            Some(self.laser_lut[laser_max / 2]),
            ATTR_DIM,
        );
        surf.set_glyph(
            lx + 1,
            ly,
            halo_ch,
            Some(self.laser_lut[laser_max / 2]),
            ATTR_DIM,
        );
        surf.set_glyph(lx, ly, '◉', Some(self.laser_lut[laser_max]), ATTR_BOLD);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(LaserChase::new(palette)))
}
