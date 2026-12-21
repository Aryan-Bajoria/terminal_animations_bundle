//! Lotka-Volterra phase spirals: hares and lynx oscillate. The left pane scrolls both
//! populations as Braille line traces, and the right pane traces the same state as an orbit
//! in phase space (prey on x, predator on y) over a dim flow field, nullclines and the
//! equilibrium point.
//!
//! The model is integrated with fixed-step RK4. A slow schedule alternates between the
//! classic closed-orbit regime (a gentle governor plus noise makes the orbit wander between
//! nested cycles) and a logistic-prey regime whose damped spiral winds into equilibrium,
//! after which a migration event kicks the system back out.

use std::f64::consts::TAU;

use anim_core::{
    braille_char, build_oklab_lut, hash2d, lerp_rgb, scale_rgb, smoothstep, tick, AirflowOpts,
    AnimError, Animation, AnimationMeta, BoxStyle, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
    BRAILLE_BIT,
};

use super::util::{resync_seed, run_budgeted, sim_target, SeededRng};

pub const META: AnimationMeta = AnimationMeta {
    slug: "lotka",
    title: "Lotka-Volterra Phase Spirals",
    description: "Hare and lynx populations rise and crash as scrolling Braille traces while the same state loops through phase space, a bright head trailing a fading orbit over a flow field that winds into a damped spiral whenever the prey hits its carrying capacity.",
    modality: "2×4 Braille Traces + Phase Portrait",
    bundle: "biology",
    palettes: &["savanna", "tundra", "neon"],
    palette_swatches: &[
        [(244, 204, 92), (232, 96, 64), (255, 220, 120)],
        [(210, 236, 255), (255, 170, 80), (90, 160, 220)],
        [(150, 255, 110), (255, 80, 200), (110, 255, 230)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

/// Simulation steps per second.
const SIM_RATE: f64 = 30.0;
/// Model time advanced per RK4 step.
const H: f64 = 0.034;
/// Max catch-up steps per frame before resyncing.
const CATCHUP_CAP: u64 = 900;
/// Steps replayed after a resync so the history panes are full.
const WARMUP: u64 = 720;
/// History ring length (samples).
const HIST: usize = 4096;
/// Samples per Braille dot column in the time series.
const SPD: usize = 3;
/// Samples drawn in the phase-space trail.
const TRAIL: usize = 620;
const UMAX: f64 = 2.6;
const VMAX: f64 = 2.6;
/// Regime schedule length in steps.
const CYCLE: u64 = 1320;
const RAMP_UP: (u64, u64) = (660, 730);
const RAMP_DOWN: (u64, u64) = (1170, 1240);
/// Shifts the schedule so t = 0 lands just after a migration event.
const SHIFT: u64 = CYCLE - WARMUP + 20;
const EVENT_STEPS: u64 = 120;
const SEED: u64 = 0x1075_CA11_AB1E_0001;

struct Pal {
    prey: Rgb,
    pred: Rgb,
    axis: Rgb,
    text: Rgb,
    accent: Rgb,
    null: Rgb,
    trail: [Rgb; 3],
}

fn palette(name: &str) -> Pal {
    match name {
        "tundra" => Pal {
            prey: (214, 238, 255),
            pred: (255, 170, 80),
            axis: (96, 126, 156),
            text: (186, 212, 234),
            accent: (150, 232, 255),
            null: (86, 116, 146),
            trail: [(36, 56, 96), (84, 156, 220), (226, 246, 255)],
        },
        "neon" => Pal {
            prey: (150, 255, 110),
            pred: (255, 80, 200),
            axis: (118, 96, 170),
            text: (204, 192, 244),
            accent: (90, 240, 255),
            null: (104, 82, 156),
            trail: [(62, 30, 112), (172, 82, 255), (120, 255, 232)],
        },
        _ => Pal {
            prey: (244, 204, 92),
            pred: (232, 96, 64),
            axis: (146, 126, 96),
            text: (222, 202, 168),
            accent: (255, 238, 196),
            null: (124, 110, 88),
            trail: [(86, 56, 36), (204, 122, 60), (255, 222, 124)],
        },
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Regime {
    Classic,
    Rising,
    Damped,
    Falling,
}

fn mix64(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn unit(x: u64) -> f64 {
    (mix64(x) >> 11) as f64 / (1u64 << 53) as f64
}

/// (cycle index, position within the cycle) for a sim step.
fn cycle_pos(step: u64) -> (u64, u64) {
    let s = step.wrapping_add(SHIFT);
    (s / CYCLE, s % CYCLE)
}

/// Carrying-capacity term `1/K` and regime for a sim step.
fn schedule(step: u64) -> (f64, Regime) {
    let (cyc, p) = cycle_pos(step);
    let ikmax = 0.12 + 0.12 * unit(cyc);
    if p < RAMP_UP.0 || p >= RAMP_DOWN.1 {
        (0.0, Regime::Classic)
    } else if p < RAMP_UP.1 {
        let s = smoothstep(RAMP_UP.0 as f64, RAMP_UP.1 as f64, p as f64);
        (ikmax * s, Regime::Rising)
    } else if p < RAMP_DOWN.0 {
        (ikmax, Regime::Damped)
    } else {
        let s = smoothstep(RAMP_DOWN.0 as f64, RAMP_DOWN.1 as f64, p as f64);
        (ikmax * (1.0 - s), Regime::Falling)
    }
}

const EVENTS: [&str; 4] = [
    "hare boom: prey irrupts",
    "lynx crash: predators starve",
    "lynx influx: predators migrate in",
    "harsh winter: both populations fall",
];

#[derive(Clone, Copy)]
struct Params {
    a: f64,
    g: f64,
    ik: f64,
}

fn params(step: u64) -> Params {
    let pa = (step % 2100) as f64 / 2100.0;
    let pg = (step % 1700) as f64 / 1700.0;
    Params {
        a: 1.0 + 0.18 * (pa * TAU).sin(),
        g: 1.0 + 0.2 * (pg * TAU + 1.3).sin(),
        ik: schedule(step).0,
    }
}

fn deriv(p: Params, u: f64, v: f64) -> (f64, f64) {
    (p.a * u * (1.0 - p.ik * u - v), p.g * v * (u - 1.0))
}

/// Conserved quantity of the classic system (0 at equilibrium).
fn energy(p: Params, u: f64, v: f64) -> f64 {
    let u = u.max(1e-6);
    let v = v.max(1e-6);
    p.g * (u - u.ln() - 1.0) + p.a * (v - v.ln() - 1.0)
}

struct Sim {
    u: f64,
    v: f64,
    pu: f64,
    pv: f64,
    step: u64,
    rng: SeededRng,
    hist: Vec<[f32; 2]>,
    head: usize,
    len: usize,
}

impl Sim {
    fn new(start: u64) -> Self {
        let mut rng = SeededRng::from_seed(resync_seed(SEED, 0, 0, start));
        let u = 0.6 + 1.2 * rng.gen_f64();
        let v = 0.5 + 0.9 * rng.gen_f64();
        Self {
            u,
            v,
            pu: u,
            pv: v,
            step: start,
            rng,
            hist: vec![[0.0; 2]; HIST],
            head: 0,
            len: 0,
        }
    }

    fn sample(&self, age: usize) -> Option<(f64, f64)> {
        if age >= self.len {
            return None;
        }
        let s = self.hist[(self.head + HIST - 1 - age) % HIST];
        Some((s[0] as f64, s[1] as f64))
    }

    fn step(&mut self) {
        let p = params(self.step);
        let (cyc, phase) = cycle_pos(self.step);
        self.pu = self.u;
        self.pv = self.v;
        if phase == 0 {
            match mix64(cyc ^ SEED) % 4 {
                0 => self.u *= 2.3,
                1 => self.v *= 0.35,
                2 => self.v *= 2.1,
                _ => {
                    self.u *= 0.45;
                    self.v *= 0.6;
                }
            }
        }
        let (u, v) = (self.u, self.v);
        let (k1u, k1v) = deriv(p, u, v);
        let (k2u, k2v) = deriv(p, u + 0.5 * H * k1u, v + 0.5 * H * k1v);
        let (k3u, k3v) = deriv(p, u + 0.5 * H * k2u, v + 0.5 * H * k2v);
        let (k4u, k4v) = deriv(p, u + H * k3u, v + H * k3v);
        let mut u = u + H / 6.0 * (k1u + 2.0 * k2u + 2.0 * k3u + k4u);
        let mut v = v + H / 6.0 * (k1v + 2.0 * k2v + 2.0 * k3v + k4v);
        // Demographic noise.
        let n1 = self.rng.gen_f64() + self.rng.gen_f64() - 1.0;
        let n2 = self.rng.gen_f64() + self.rng.gen_f64() - 1.0;
        u *= (0.012 * n1).exp();
        v *= (0.012 * n2).exp();
        if p.ik < 1e-9 {
            // Governor: nudge the orbit toward a slowly wandering energy level so it
            // drifts between nested closed cycles instead of blowing up.
            let wander = ((self.step % 1100) as f64 / 1100.0 * TAU + cyc as f64).sin();
            let target = 0.6 + 0.32 * wander;
            let e = energy(p, u, v);
            let gain = (0.004 * (target - e)).clamp(-0.01, 0.01);
            u = (u.max(1e-6).ln() * (1.0 + gain)).exp();
            v = (v.max(1e-6).ln() * (1.0 + gain)).exp();
        }
        if !u.is_finite() || !v.is_finite() {
            u = 1.4;
            v = 0.8;
        }
        self.u = u.clamp(0.03, 5.0);
        self.v = v.clamp(0.03, 5.0);
        self.hist[self.head] = [self.u as f32, self.v as f32];
        self.head = (self.head + 1) % HIST;
        self.len = (self.len + 1).min(HIST);
        self.step = self.step.wrapping_add(1);
    }
}

/// Braille dot canvas covering a cell rectangle. `tag` keeps the minimum tag per cell.
struct Dots {
    w: usize,
    h: usize,
    mask: Vec<u8>,
    tag: Vec<u16>,
}

impl Dots {
    fn new() -> Self {
        Self {
            w: 0,
            h: 0,
            mask: Vec::new(),
            tag: Vec::new(),
        }
    }

    fn resize(&mut self, w: usize, h: usize) {
        self.w = w;
        self.h = h;
        self.mask = vec![0; w * h];
        self.tag = vec![u16::MAX; w * h];
    }

    fn clear(&mut self) {
        self.mask.fill(0);
        self.tag.fill(u16::MAX);
    }

    fn plot(&mut self, x: i32, y: i32, tag: u16) {
        if x < 0 || y < 0 {
            return;
        }
        let (cx, cy) = (x as usize / 2, y as usize / 4);
        if cx >= self.w || cy >= self.h {
            return;
        }
        let i = cy * self.w + cx;
        self.mask[i] |= BRAILLE_BIT[y as usize % 4][x as usize % 2];
        self.tag[i] = self.tag[i].min(tag);
    }

    fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, tag: u16) {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let n = dx.abs().max(dy.abs()).clamp(1, 400);
        for s in 0..=n {
            let x = x0 + (dx * s + n / 2 * dx.signum()) / n;
            let y = y0 + (dy * s + n / 2 * dy.signum()) / n;
            self.plot(x, y, tag);
        }
    }
}

#[derive(Clone, Copy)]
struct Pane {
    bx: i32,
    by: i32,
    bw: i32,
    bh: i32,
    px: i32,
    py: i32,
    pw: i32,
    ph: i32,
}

impl Pane {
    fn new(bx: i32, by: i32, bw: i32, bh: i32) -> Option<Self> {
        let pane = Self {
            bx,
            by,
            bw,
            bh,
            px: bx + 6,
            py: by + 1,
            pw: bw - 7,
            ph: bh - 3,
        };
        (pane.pw >= 4 && pane.ph >= 2).then_some(pane)
    }

    fn dot_x(&self, val: f64, max: f64) -> i32 {
        ((val / max).clamp(-0.1, 1.1) * (self.pw * 2 - 1) as f64).round() as i32
    }

    fn dot_y(&self, val: f64, max: f64) -> i32 {
        ((1.0 - (val / max).clamp(-0.1, 1.1)) * (self.ph * 4 - 1) as f64).round() as i32
    }
}

struct Layout {
    title: bool,
    herds: bool,
    footer: bool,
    series: Option<Pane>,
    phase: Option<Pane>,
}

fn build_layout(cols: i32, rows: i32) -> Layout {
    let title = rows >= 8;
    let herds = rows >= 18 && cols >= 40;
    let footer = rows >= 11;
    let top = if herds { 3 } else { i32::from(title) };
    let bottom = rows - i32::from(footer);
    let h = bottom - top;
    if cols >= 56 {
        let ideal = 2 * (h - 3) + 7;
        let lo = (cols as f64 * 0.36) as i32;
        let hi = (cols as f64 * 0.56) as i32;
        let rw = ideal.clamp(lo, hi.max(lo));
        let lw = cols - rw;
        Layout {
            title,
            herds,
            footer,
            series: Pane::new(0, top, lw, h),
            phase: Pane::new(lw, top, rw, h),
        }
    } else {
        Layout {
            title,
            herds,
            footer,
            series: None,
            phase: Pane::new(0, top, cols, h),
        }
    }
}

struct LotkaAnim {
    pal: Pal,
    trail_lut: Vec<Rgb>,
    sim: Sim,
    cols: usize,
    rows: usize,
    layout: Layout,
    prey_dots: Dots,
    pred_dots: Dots,
    trail_dots: Dots,
    null_dots: Dots,
}

impl LotkaAnim {
    fn new(palette_name: &str) -> Self {
        let pal = palette(palette_name);
        let trail_lut = build_oklab_lut(&pal.trail, 64);
        Self {
            pal,
            trail_lut,
            sim: Sim::new(0),
            cols: 0,
            rows: 0,
            layout: build_layout(0, 0),
            prey_dots: Dots::new(),
            pred_dots: Dots::new(),
            trail_dots: Dots::new(),
            null_dots: Dots::new(),
        }
    }

    fn rebuild(&mut self, cols: usize, rows: usize) {
        self.cols = cols;
        self.rows = rows;
        self.layout = build_layout(cols as i32, rows as i32);
        if let Some(p) = self.layout.series {
            self.prey_dots.resize(p.pw as usize, p.ph as usize);
            self.pred_dots.resize(p.pw as usize, p.ph as usize);
        }
        if let Some(p) = self.layout.phase {
            self.trail_dots.resize(p.pw as usize, p.ph as usize);
            self.null_dots.resize(p.pw as usize, p.ph as usize);
        }
    }

    fn draw_frame(&self, surf: &mut Surface, p: &Pane, title: &str, ticks_x: bool) {
        let pal = &self.pal;
        let frame = scale_rgb(pal.axis, 0.75);
        surf.draw_box(
            p.bx,
            p.by,
            p.bw,
            p.bh,
            Some(frame),
            None,
            ATTR_DIM,
            BoxStyle::Rounded,
            false,
        );
        surf.draw_text(p.bx + 2, p.by, title, Some(pal.text), None, ATTR_NORMAL);
        // Axes.
        let ax = p.px - 1;
        let ay = p.py + p.ph;
        for y in p.py..ay {
            surf.set_glyph(ax, y, '│', Some(pal.axis), ATTR_NORMAL);
        }
        surf.set_glyph(ax, ay, '└', Some(pal.axis), ATTR_NORMAL);
        for x in p.px..p.px + p.pw {
            surf.set_glyph(x, ay, '─', Some(pal.axis), ATTR_NORMAL);
        }
        let mut last_row: Option<i32> = None;
        for k in (0..=2).rev() {
            let row = p.py + p.dot_y(k as f64, VMAX) / 4;
            if last_row.is_some_and(|l| row - l < 2) {
                continue;
            }
            last_row = Some(row);
            surf.set_glyph(ax, row, '┤', Some(pal.axis), ATTR_NORMAL);
            let label = format!("{k}.0");
            surf.draw_text(ax - 4, row, &label, Some(pal.axis), None, ATTR_DIM);
        }
        if ticks_x {
            for k in 1..=2 {
                let x = p.px + p.dot_x(k as f64, UMAX) / 2;
                if x < p.px + p.pw - 10 {
                    surf.set_glyph(x, ay, '┴', Some(pal.axis), ATTR_NORMAL);
                    let d = char::from_digit(k, 10).unwrap_or('?');
                    surf.set_glyph(x - 1, ay, d, Some(pal.axis), ATTR_DIM);
                }
            }
        }
    }

    fn draw_series(&mut self, surf: &mut Surface, p: Pane) {
        let pal = &self.pal;
        let title = if p.bw >= 30 {
            "╴ populations over time ╶"
        } else {
            "╴ time ╶"
        };
        self.draw_frame(surf, &p, title, false);
        // Legend on the top border.
        if p.bw >= 46 {
            let lx = p.bx + p.bw - 18;
            surf.draw_text(lx, p.by, "━", Some(self.pal.prey), None, ATTR_BOLD);
            surf.draw_text(
                lx + 2,
                p.by,
                "hares",
                Some(self.pal.text),
                None,
                ATTR_NORMAL,
            );
            surf.draw_text(lx + 8, p.by, "━", Some(self.pal.pred), None, ATTR_BOLD);
            surf.draw_text(
                lx + 10,
                p.by,
                "lynx",
                Some(self.pal.text),
                None,
                ATTR_NORMAL,
            );
        }
        let ay = p.py + p.ph;
        if p.pw >= 14 {
            surf.draw_text(
                p.px + p.pw - 7,
                ay,
                "time →",
                Some(pal.text),
                None,
                ATTR_DIM,
            );
            surf.draw_text(p.px, ay, "past", Some(pal.axis), None, ATTR_DIM);
        }
        // Equilibrium guide at 1.0.
        let eq_row = p.py + p.dot_y(1.0, VMAX) / 4;
        for x in p.px..p.px + p.pw {
            if (x - p.px) % 2 == 0 {
                surf.set_glyph(x, eq_row, '┄', Some(pal.null), ATTR_DIM);
            }
        }
        if p.pw >= 10 {
            surf.draw_text(p.px + 1, eq_row, "eq", Some(pal.null), None, ATTR_DIM);
        }

        self.prey_dots.clear();
        self.pred_dots.clear();
        let w2 = (p.pw * 2) as usize;
        let mut prev: Option<(i32, i32, i32)> = None;
        for c in (0..w2).rev() {
            let age = (w2 - 1 - c) * SPD;
            let Some((u, v)) = self.sim.sample(age) else {
                break;
            };
            let (yu, yv) = (p.dot_y(u, VMAX), p.dot_y(v, VMAX));
            let x = c as i32;
            match prev {
                Some((px, pu, pv)) => {
                    self.prey_dots.line(px, pu, x, yu, 0);
                    self.pred_dots.line(px, pv, x, yv, 0);
                }
                None => {
                    self.prey_dots.plot(x, yu, 0);
                    self.pred_dots.plot(x, yv, 0);
                }
            }
            prev = Some((x, yu, yv));
        }
        let pw = p.pw as usize;
        for cy in 0..p.ph as usize {
            for cx in 0..pw {
                let i = cy * pw + cx;
                let (a, b) = (self.prey_dots.mask[i], self.pred_dots.mask[i]);
                if a | b == 0 {
                    continue;
                }
                // Fade toward the past (left).
                let f = 0.45 + 0.55 * (cx as f64 / pw.max(1) as f64);
                let fg = match (a != 0, b != 0) {
                    (true, false) => scale_rgb(pal.prey, f),
                    (false, true) => scale_rgb(pal.pred, f),
                    _ => scale_rgb(lerp_rgb(pal.prey, pal.pred, 0.5), f),
                };
                let attrs = if cx * 5 < pw { ATTR_DIM } else { ATTR_NORMAL };
                surf.set_glyph(
                    p.px + cx as i32,
                    p.py + cy as i32,
                    braille_char(a | b),
                    Some(fg),
                    attrs,
                );
            }
        }
        // "Now" markers at the leading edge.
        if let Some((u, v)) = self.sim.sample(0) {
            let x = p.px + p.pw - 1;
            surf.set_glyph(
                x,
                p.py + p.dot_y(u, VMAX) / 4,
                '●',
                Some(pal.prey),
                ATTR_BOLD,
            );
            surf.set_glyph(
                x,
                p.py + p.dot_y(v, VMAX) / 4,
                '●',
                Some(pal.pred),
                ATTR_BOLD,
            );
        }
    }

    fn draw_phase(&mut self, surf: &mut Surface, p: Pane, alpha: f64, t: f64) {
        let title = if p.bw >= 40 {
            "╴ phase space · lynx ↑ vs hares → ╶"
        } else if p.bw >= 20 {
            "╴ phase space ╶"
        } else {
            "╴ phase ╶"
        };
        self.draw_frame(surf, &p, title, true);
        let pal = &self.pal;
        let ay = p.py + p.ph;
        if p.pw >= 16 {
            surf.draw_text(
                p.px + p.pw - 8,
                ay,
                "hares →",
                Some(pal.text),
                None,
                ATTR_DIM,
            );
        }
        let params = params(self.sim.step);

        // Flow field arrows.
        const ARROWS: [char; 8] = ['→', '↗', '↑', '↖', '←', '↙', '↓', '↘'];
        let (gx, gy) = (6, 3);
        let mut y = p.py + 1;
        while y < ay - 1 {
            let mut x = p.px + 3;
            while x < p.px + p.pw - 2 {
                let u = (x - p.px) as f64 / p.pw as f64 * UMAX;
                let v = (1.0 - (y - p.py) as f64 / p.ph as f64) * VMAX;
                let (du, dv) = deriv(params, u, v);
                let sx = du / UMAX * p.pw as f64;
                let sy = dv / VMAX * p.ph as f64 * 2.0;
                let mag = (sx * sx + sy * sy).sqrt();
                if mag > 1e-6 {
                    let ang = sy.atan2(sx).rem_euclid(TAU);
                    let k = ((ang / (TAU / 8.0)).round() as usize) % 8;
                    surf.set_glyph(x, y, ARROWS[k], Some(scale_rgb(pal.null, 0.8)), ATTR_DIM);
                }
                x += gx;
            }
            y += gy;
        }

        // Nullclines: prey v = 1 - u/K, predator u = 1.
        self.null_dots.clear();
        let w2 = p.pw * 2;
        let h4 = p.ph * 4;
        for dx in (0..w2).step_by(3) {
            let u = dx as f64 / (w2 - 1).max(1) as f64 * UMAX;
            let v = 1.0 - params.ik * u;
            if v > 0.0 {
                self.null_dots.plot(dx, p.dot_y(v, VMAX), 0);
            }
        }
        let ux = p.dot_x(1.0, UMAX);
        for dy in (0..h4).step_by(3) {
            self.null_dots.plot(ux, dy, 0);
        }
        let pw = p.pw as usize;
        for (i, &m) in self.null_dots.mask.iter().enumerate() {
            if m != 0 {
                let (cx, cy) = ((i % pw) as i32, (i / pw) as i32);
                surf.set_glyph(
                    p.px + cx,
                    p.py + cy,
                    braille_char(m),
                    Some(pal.null),
                    ATTR_DIM,
                );
            }
        }

        let veq = 1.0 - params.ik;
        let ex = p.px + p.dot_x(1.0, UMAX) / 2;
        let ey = p.py + p.dot_y(veq, VMAX) / 4;
        if p.bw >= 34 {
            let y = p.by + p.bh - 1;
            surf.draw_text(p.bx + 2, y, "╴", Some(pal.axis), None, ATTR_DIM);
            surf.draw_text(p.bx + 3, y, "✛", Some(pal.accent), None, ATTR_NORMAL);
            surf.draw_text(p.bx + 5, y, "equilibrium ", Some(pal.text), None, ATTR_DIM);
            surf.draw_text(p.bx + 17, y, "⠒⠂", Some(pal.null), None, ATTR_NORMAL);
            surf.draw_text(p.bx + 20, y, "nullclines", Some(pal.text), None, ATTR_DIM);
            surf.draw_text(p.bx + 30, y, "╶", Some(pal.axis), None, ATTR_DIM);
        }

        // Orbit trail.
        self.trail_dots.clear();
        let mut prev: Option<(i32, i32)> = None;
        for age in 0..TRAIL {
            let Some((u, v)) = self.sim.sample(age) else {
                break;
            };
            let (x, y) = (p.dot_x(u, UMAX), p.dot_y(v, VMAX));
            match prev {
                Some((px, py)) => self.trail_dots.line(px, py, x, y, age as u16),
                None => self.trail_dots.plot(x, y, 0),
            }
            prev = Some((x, y));
        }
        let lut_n = self.trail_lut.len();
        for (i, &m) in self.trail_dots.mask.iter().enumerate() {
            if m == 0 {
                continue;
            }
            let age = self.trail_dots.tag[i] as usize;
            let fresh = 1.0 - (age as f64 / TRAIL as f64).min(1.0);
            let k = ((fresh * (lut_n - 1) as f64).round() as usize).min(lut_n - 1);
            let attrs = if fresh > 0.85 {
                ATTR_BOLD
            } else if fresh > 0.35 {
                ATTR_NORMAL
            } else {
                ATTR_DIM
            };
            let (cx, cy) = ((i % pw) as i32, (i / pw) as i32);
            surf.set_glyph(
                p.px + cx,
                p.py + cy,
                braille_char(m),
                Some(self.trail_lut[k]),
                attrs,
            );
        }

        // Equilibrium marker.
        let pulse = 0.5 + 0.5 * ((tick(t, 240.0) % 1000) as f64 / 1000.0 * TAU).sin();
        surf.set_glyph(
            ex,
            ey,
            '✛',
            Some(lerp_rgb(pal.null, pal.accent, 0.4 + 0.4 * pulse)),
            ATTR_NORMAL,
        );

        // Head, interpolated between the last two sim states.
        let u = self.sim.pu + (self.sim.u - self.sim.pu) * alpha;
        let v = self.sim.pv + (self.sim.v - self.sim.pv) * alpha;
        let hx = p.px + p.dot_x(u, UMAX) / 2;
        let hy = p.py + p.dot_y(v, VMAX) / 4;
        if hx >= p.px && hx < p.px + p.pw && hy >= p.py && hy < p.py + p.ph {
            surf.set_glyph(hx, hy, '●', Some(pal.accent), ATTR_BOLD);
        }
    }

    fn draw_header(&self, surf: &mut Surface, t: f64) {
        let pal = &self.pal;
        let cols = self.cols as i32;
        let (_, regime) = schedule(self.sim.step);
        let (cyc, phase) = cycle_pos(self.sim.step);
        let mode = match regime {
            Regime::Classic => "◯ classic cycle · closed orbits",
            Regime::Rising => "⇢ prey meets carrying capacity",
            Regime::Damped => "◎ logistic prey · damped spiral",
            Regime::Falling => "⇢ carrying capacity lifts",
        };
        if self.layout.title {
            let name = if cols >= 60 {
                " LOTKA–VOLTERRA · predator ⇄ prey"
            } else {
                " LOTKA–VOLTERRA"
            };
            surf.draw_text(0, 0, name, Some(pal.accent), None, ATTR_BOLD);
            let event_active = phase < EVENT_STEPS;
            let right: String = if event_active {
                let ev = EVENTS[(mix64(cyc ^ SEED) % 4) as usize];
                format!("⚡ {ev} ")
            } else {
                format!("{mode} ")
            };
            let len = right.chars().count() as i32;
            let x = cols - len;
            if x > name.chars().count() as i32 + 1 {
                let fg = if event_active {
                    let blink = tick(t, 4.0) % 2 == 0;
                    if blink {
                        pal.accent
                    } else {
                        pal.pred
                    }
                } else {
                    pal.text
                };
                let attrs = if event_active { ATTR_BOLD } else { ATTR_NORMAL };
                surf.draw_text(x, 0, &right, Some(fg), None, attrs);
            }
        }
        if self.layout.herds {
            let avail = (cols - 10).max(0);
            let rows: [(i32, &str, char, f64, Rgb); 2] = [
                (1, " hares", 'ᵔ', self.sim.u, pal.prey),
                (2, " lynx ", 'ᴧ', self.sim.v, pal.pred),
            ];
            let hop = tick(t, 6.0);
            for (k, &(y, label, glyph, pop, col)) in rows.iter().enumerate() {
                surf.draw_text(0, y, label, Some(pal.text), None, ATTR_DIM);
                let n = ((pop / UMAX).clamp(0.0, 1.0) * (avail as f64 / 2.0)).round() as i32;
                for i in 0..n {
                    let jig = hash2d(i, hop.wrapping_add(k as i32 * 31), 7) > 0.9;
                    let g = if jig && k == 0 { '˄' } else { glyph };
                    let fade = 0.55 + 0.45 * hash2d(i, k as i32, 3);
                    surf.set_glyph(8 + i * 2, y, g, Some(scale_rgb(col, fade)), ATTR_NORMAL);
                }
                surf.set_glyph(8 + n * 2, y, '▸', Some(col), ATTR_BOLD);
            }
        }
    }

    fn draw_footer(&self, surf: &mut Surface) {
        if !self.layout.footer {
            return;
        }
        let pal = &self.pal;
        let p = params(self.sim.step);
        let k = if p.ik < 1e-3 {
            "∞".to_string()
        } else {
            format!("{:.1}", 1.0 / p.ik)
        };
        let y = self.rows as i32 - 1;
        let e = energy(p, self.sim.u, self.sim.v);
        let parts: [(String, Rgb); 4] = [
            (format!(" hares {:4.2}", self.sim.u), pal.prey),
            (format!("  lynx {:4.2}", self.sim.v), pal.pred),
            (format!("   α {:.2}  γ {:.2}  K {k}", p.a, p.g), pal.text),
            (format!("   H {e:.2}"), pal.null),
        ];
        let mut x = 0;
        for (s, c) in &parts {
            surf.draw_text(x, y, s, Some(*c), None, ATTR_NORMAL);
            x += s.chars().count() as i32;
        }
        let day = format!("season {} ", self.sim.step / 90);
        let len = day.chars().count() as i32;
        if self.cols as i32 - len > x + 1 {
            surf.draw_text(
                self.cols as i32 - len,
                y,
                &day,
                Some(pal.axis),
                None,
                ATTR_DIM,
            );
        }
    }
}

impl Animation for LotkaAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 12 || surf.rows < 6 {
            return;
        }
        if surf.cols != self.cols || surf.rows != self.rows {
            self.rebuild(surf.cols, surf.rows);
        }
        let target = sim_target(t, SIM_RATE, WARMUP);
        if target < self.sim.step || target - self.sim.step > CATCHUP_CAP {
            self.sim = Sim::new(target.saturating_sub(WARMUP));
        }
        let owed = target - self.sim.step;
        let sim = &mut self.sim;
        run_budgeted(owed, || sim.step());
        let alpha = if self.sim.step == target && t.is_finite() && t > 0.0 {
            (t * SIM_RATE).fract()
        } else {
            1.0
        };

        if let Some(p) = self.layout.series {
            self.draw_series(surf, p);
        }
        if let Some(p) = self.layout.phase {
            self.draw_phase(surf, p, alpha, t);
        }
        self.draw_header(surf, t);
        self.draw_footer(surf);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(LotkaAnim::new(palette)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orbit_stays_bounded() {
        let mut sim = Sim::new(0);
        for _ in 0..20_000 {
            sim.step();
            assert!(sim.u.is_finite() && sim.v.is_finite());
            assert!((0.03..=5.0).contains(&sim.u) && (0.03..=5.0).contains(&sim.v));
        }
    }

    #[test]
    fn schedule_ramps_are_continuous() {
        for s in 0..CYCLE * 2 {
            let (a, _) = schedule(s);
            let (b, _) = schedule(s + 1);
            assert!((a - b).abs() < 0.02, "step {s}: {a} -> {b}");
        }
    }
}
