//! Model training, live: a tiny tanh MLP is trained with mini-batch Adam on a 2-D two-class
//! dataset (moons, circles, XOR, spirals). The decision field sharpens over the scattered
//! points while a log-scale Braille loss curve falls with noise, an accuracy gauge climbs and a
//! toy optimiser ball rolls down a contour landscape. On convergence a new dataset arrives.

use super::util::{resync_seed, run_budgeted, sim_target, SeededRng};
use anim_core::{
    braille_char, build_oklab_lut, lerp_rgb, scale_rgb, smoothstep, AirflowOpts, AnimError,
    Animation, AnimationMeta, BoxStyle, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
    BRAILLE_BIT, TICK_PERIOD,
};
use std::collections::VecDeque;

pub const META: AnimationMeta = AnimationMeta {
    slug: "training",
    title: "Model Training",
    description: "A tiny neural net trains live on moons, circles, XOR and spirals: its shaded decision field sharpens around ●/○ data points while a log-scale Braille loss curve falls with noise, an accuracy gauge climbs and an optimiser ball rolls down a contour landscape before the next dataset arrives.",
    modality: "Shaded Decision Field + 2×4 Braille Loss Curve + Contours",
    bundle: "algorithms",
    palettes: &["coolwarm", "aurora", "viridis"],
    palette_swatches: &[
        [(80, 140, 255), (245, 90, 75), (240, 236, 220)],
        [(40, 225, 185), (230, 90, 225), (200, 240, 255)],
        [(110, 80, 210), (245, 225, 70), (60, 190, 150)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

/// Training steps per second of animation time.
const SIM_RATE: f64 = 24.0;
/// Steps run at most per frame (each step is a 32-sample mini-batch, ~tens of µs).
const MAX_PER_FRAME: u64 = 24;
/// Debt beyond which we skip ahead and start a fresh run instead of replaying.
const CATCHUP_CAP: u64 = 240;
/// Steps to hold the converged result before switching datasets.
const HOLD_STEPS: u32 = 80;
/// Hard cap on training steps per run.
const MAX_STEPS: u32 = 1200;
/// The decision field is re-evaluated every this many steps (and blended in between).
const FIELD_EVERY: u64 = 3;
const BATCH: usize = 32;
/// Data range shown in the main pane: [-R, R]².
const R: f64 = 1.45;
/// Loss-curve log range.
const LOSS_LO: f64 = 0.01;
const LOSS_HI: f64 = 1.2;

#[derive(Clone, Copy)]
struct Pal {
    a: Rgb,
    b: Rgb,
    mid: Rgb,
    warn: Rgb,
    text: Rgb,
    frame: Rgb,
    accent: Rgb,
    land: [Rgb; 3],
}

fn palette(name: &str) -> Pal {
    match name {
        "aurora" => Pal {
            a: (40, 225, 185),
            b: (230, 90, 225),
            mid: (200, 240, 255),
            warn: (255, 220, 90),
            text: (214, 236, 240),
            frame: (52, 84, 96),
            accent: (120, 240, 220),
            land: [(30, 60, 90), (60, 150, 170), (190, 250, 230)],
        },
        "viridis" => Pal {
            a: (110, 80, 210),
            b: (245, 225, 70),
            mid: (60, 190, 150),
            warn: (255, 100, 90),
            text: (226, 232, 214),
            frame: (66, 70, 100),
            accent: (90, 210, 150),
            land: [(50, 30, 90), (40, 140, 140), (230, 230, 90)],
        },
        _ => Pal {
            a: (80, 140, 255),
            b: (245, 90, 75),
            mid: (240, 236, 220),
            warn: (255, 214, 70),
            text: (226, 230, 240),
            frame: (70, 78, 100),
            accent: (150, 190, 255),
            land: [(40, 50, 100), (120, 120, 170), (250, 200, 170)],
        },
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Moons,
    Circles,
    Xor,
    Spirals,
}

impl Kind {
    fn from_index(i: u64) -> Self {
        match i % 4 {
            0 => Self::Moons,
            1 => Self::Circles,
            2 => Self::Xor,
            _ => Self::Spirals,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Moons => "two moons",
            Self::Circles => "concentric circles",
            Self::Xor => "XOR blobs",
            Self::Spirals => "twin spirals",
        }
    }
    fn arch(self) -> &'static [usize] {
        match self {
            Self::Moons => &[2, 8, 1],
            Self::Circles => &[2, 8, 1],
            Self::Xor => &[2, 6, 6, 1],
            Self::Spirals => &[7, 10, 10, 1],
        }
    }
    fn lr(self) -> f64 {
        match self {
            Self::Spirals => 0.006,
            Self::Xor => 0.003,
            Self::Circles => 0.008,
            Self::Moons => 0.015,
        }
    }
}

fn gauss(rng: &mut SeededRng) -> f64 {
    // Irwin–Hall approximation: cheap and deterministic.
    (0..4).map(|_| rng.gen_f64()).sum::<f64>() - 2.0
}

fn make_data(kind: Kind, rng: &mut SeededRng) -> (Vec<(f64, f64)>, Vec<u8>) {
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let per = 64;
    for c in 0..2u8 {
        for i in 0..per {
            let u = i as f64 / per as f64;
            let (x, y) = match kind {
                Kind::Moons => {
                    let a = u * std::f64::consts::PI;
                    let n = 0.09;
                    if c == 0 {
                        (
                            a.cos() - 0.5 + gauss(rng) * n,
                            a.sin() - 0.25 + gauss(rng) * n,
                        )
                    } else {
                        (
                            0.5 - a.cos() + gauss(rng) * n,
                            0.25 - a.sin() + gauss(rng) * n,
                        )
                    }
                }
                Kind::Circles => {
                    let a = rng.gen_f64() * std::f64::consts::TAU;
                    let r = if c == 0 { 0.45 } else { 1.15 } + gauss(rng) * 0.08;
                    (a.cos() * r, a.sin() * r)
                }
                Kind::Xor => {
                    let q = rng.gen_index(2);
                    let (sx, sy) = if c == 0 {
                        if q == 0 {
                            (1.0, 1.0)
                        } else {
                            (-1.0, -1.0)
                        }
                    } else if q == 0 {
                        (1.0, -1.0)
                    } else {
                        (-1.0, 1.0)
                    };
                    (sx * 0.72 + gauss(rng) * 0.22, sy * 0.72 + gauss(rng) * 0.22)
                }
                Kind::Spirals => {
                    let r = 0.18 + u * 1.15;
                    let a = u * 1.25 * std::f64::consts::TAU
                        + if c == 0 { 0.0 } else { std::f64::consts::PI };
                    (
                        a.cos() * r + gauss(rng) * 0.035,
                        a.sin() * r + gauss(rng) * 0.035,
                    )
                }
            };
            xs.push((x.clamp(-R, R), y.clamp(-R, R)));
            ys.push(c);
        }
    }
    (xs, ys)
}

/// Input encoding: raw (x, y), or the Playground feature set
/// (x, y, x², y², xy, sin 2x, sin 2y) when the input layer has 7 units.
fn encode(x: (f64, f64), out: &mut [f64]) {
    let f = [
        x.0,
        x.1,
        x.0 * x.0,
        x.1 * x.1,
        x.0 * x.1,
        (2.0 * x.0).sin(),
        (2.0 * x.1).sin(),
    ];
    for (o, v) in out.iter_mut().zip(f) {
        *o = v;
    }
}

/// Small fully connected tanh network with a sigmoid output, trained by Adam.
struct Mlp {
    sizes: Vec<usize>,
    w: Vec<Vec<f64>>,
    b: Vec<Vec<f64>>,
    mw: Vec<Vec<f64>>,
    vw: Vec<Vec<f64>>,
    mb: Vec<Vec<f64>>,
    vb: Vec<Vec<f64>>,
    t: i32,
    // Scratch buffers.
    acts: Vec<Vec<f64>>,
    deltas: Vec<Vec<f64>>,
    gw: Vec<Vec<f64>>,
    gb: Vec<Vec<f64>>,
}

impl Mlp {
    fn new(sizes: &[usize], rng: &mut SeededRng) -> Self {
        let mut w = Vec::new();
        let mut b = Vec::new();
        for l in 0..sizes.len() - 1 {
            let (i, o) = (sizes[l], sizes[l + 1]);
            let s = (6.0 / (i + o) as f64).sqrt();
            w.push(
                (0..i * o)
                    .map(|_| (rng.gen_f64() * 2.0 - 1.0) * s)
                    .collect::<Vec<_>>(),
            );
            b.push(vec![0.0; o]);
        }
        let zeros_w: Vec<Vec<f64>> = w.iter().map(|v| vec![0.0; v.len()]).collect();
        let zeros_b: Vec<Vec<f64>> = b.iter().map(|v| vec![0.0; v.len()]).collect();
        Self {
            sizes: sizes.to_vec(),
            acts: sizes.iter().map(|&n| vec![0.0; n]).collect(),
            deltas: sizes.iter().map(|&n| vec![0.0; n]).collect(),
            gw: zeros_w.clone(),
            gb: zeros_b.clone(),
            mw: zeros_w.clone(),
            vw: zeros_w,
            mb: zeros_b.clone(),
            vb: zeros_b,
            w,
            b,
            t: 0,
        }
    }

    fn params(&self) -> usize {
        self.w.iter().map(Vec::len).sum::<usize>() + self.b.iter().map(Vec::len).sum::<usize>()
    }

    /// Forward pass into `acts`; returns the output probability.
    fn forward(&mut self, x: (f64, f64)) -> f64 {
        encode(x, &mut self.acts[0]);
        let nl = self.w.len();
        for l in 0..nl {
            let (ni, no) = (self.sizes[l], self.sizes[l + 1]);
            let (lo, hi) = self.acts.split_at_mut(l + 1);
            let src = &lo[l];
            let dst = &mut hi[0];
            for o in 0..no {
                let row = &self.w[l][o * ni..o * ni + ni];
                let z = self.b[l][o] + row.iter().zip(src).map(|(w, a)| w * a).sum::<f64>();
                dst[o] = if l + 1 == nl { z } else { z.tanh() };
            }
        }
        let z = self.acts[nl][0];
        1.0 / (1.0 + (-z.clamp(-30.0, 30.0)).exp())
    }

    fn predict(&mut self, x: (f64, f64)) -> f64 {
        self.forward(x)
    }

    /// One Adam step on a mini-batch; returns the mean BCE loss.
    fn step(&mut self, xs: &[(f64, f64)], ys: &[u8], batch: &[usize], lr: f64) -> f64 {
        for g in self.gw.iter_mut() {
            g.fill(0.0);
        }
        for g in self.gb.iter_mut() {
            g.fill(0.0);
        }
        let nl = self.w.len();
        let mut loss = 0.0;
        for &i in batch {
            let p = self.forward(xs[i]);
            let y = f64::from(ys[i]);
            loss -= y * p.max(1e-9).ln() + (1.0 - y) * (1.0 - p).max(1e-9).ln();
            self.deltas[nl][0] = p - y;
            for l in (0..nl).rev() {
                let (ni, no) = (self.sizes[l], self.sizes[l + 1]);
                for o in 0..no {
                    let d = self.deltas[l + 1][o];
                    self.gb[l][o] += d;
                    for k in 0..ni {
                        self.gw[l][o * ni + k] += d * self.acts[l][k];
                    }
                }
                if l > 0 {
                    for k in 0..ni {
                        let s: f64 = (0..no)
                            .map(|o| self.w[l][o * ni + k] * self.deltas[l + 1][o])
                            .sum();
                        let a = self.acts[l][k];
                        self.deltas[l][k] = s * (1.0 - a * a);
                    }
                }
            }
        }
        let n = batch.len().max(1) as f64;
        self.t = self.t.saturating_add(1);
        let (b1, b2, eps) = (0.9f64, 0.999f64, 1e-8);
        let c1 = 1.0 - b1.powi(self.t);
        let c2 = 1.0 - b2.powi(self.t);
        for l in 0..nl {
            for (k, g) in self.gw[l].iter().enumerate() {
                let g = g / n;
                self.mw[l][k] = b1 * self.mw[l][k] + (1.0 - b1) * g;
                self.vw[l][k] = b2 * self.vw[l][k] + (1.0 - b2) * g * g;
                self.w[l][k] -= lr * (self.mw[l][k] / c1) / ((self.vw[l][k] / c2).sqrt() + eps);
            }
            for (k, g) in self.gb[l].iter().enumerate() {
                let g = g / n;
                self.mb[l][k] = b1 * self.mb[l][k] + (1.0 - b1) * g;
                self.vb[l][k] = b2 * self.vb[l][k] + (1.0 - b2) * g * g;
                self.b[l][k] -= lr * (self.mb[l][k] / c1) / ((self.vb[l][k] / c2).sqrt() + eps);
            }
        }
        loss / n
    }
}

/// Toy loss landscape for the optimiser-ball inset: a tilted double well.
fn landscape(u: f64, v: f64) -> f64 {
    0.55 * (u * u - 1.0).powi(2) + 1.4 * (v - 0.35 * u).powi(2) + 0.18 * u + 0.08 * (2.6 * v).sin()
}

fn landscape_grad(u: f64, v: f64) -> (f64, f64) {
    let h = 1e-4;
    (
        (landscape(u + h, v) - landscape(u - h, v)) / (2.0 * h),
        (landscape(u, v + h) - landscape(u, v - h)) / (2.0 * h),
    )
}

struct Run {
    idx: u64,
    kind: Kind,
    xs: Vec<(f64, f64)>,
    ys: Vec<u8>,
    net: Mlp,
    rng: SeededRng,
    step: u32,
    losses: Vec<f32>,
    ema: f64,
    acc: f64,
    correct: Vec<bool>,
    streak: u32,
    hold: Option<u32>,
    ball: (f64, f64),
    vel: (f64, f64),
    trail: VecDeque<(f64, f64)>,
}

impl Run {
    fn new(idx: u64, seed: u64) -> Self {
        let kind = Kind::from_index(idx);
        let mut rng = SeededRng::from_seed(seed ^ idx.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let (xs, ys) = make_data(kind, &mut rng);
        let net = Mlp::new(kind.arch(), &mut rng);
        let ball = (
            if rng.gen_index(2) == 0 { -1.9 } else { 1.9 },
            (rng.gen_f64() - 0.5) * 2.4,
        );
        let n = xs.len();
        let mut r = Self {
            idx,
            kind,
            xs,
            ys,
            net,
            rng,
            step: 0,
            losses: Vec::new(),
            ema: 0.7,
            acc: 0.5,
            correct: vec![false; n],
            streak: 0,
            hold: None,
            ball,
            vel: (0.0, 0.0),
            trail: VecDeque::new(),
        };
        r.evaluate();
        r
    }

    fn evaluate(&mut self) {
        let mut ok = 0;
        for i in 0..self.xs.len() {
            let p = self.net.predict(self.xs[i]);
            let c = (p >= 0.5) == (self.ys[i] == 1);
            self.correct[i] = c;
            ok += usize::from(c);
        }
        self.acc = ok as f64 / self.xs.len().max(1) as f64;
    }

    fn converged(&self) -> bool {
        self.hold.is_some()
    }

    /// One simulation tick. Returns true when the run is finished (hold elapsed).
    fn tick(&mut self) -> bool {
        if let Some(h) = self.hold.as_mut() {
            *h += 1;
            return *h >= HOLD_STEPS;
        }
        let n = self.xs.len();
        let mut batch = [0usize; BATCH];
        for b in batch.iter_mut() {
            *b = self.rng.gen_index(n);
        }
        let lr = self.kind.lr();
        let loss = self.net.step(&self.xs, &self.ys, &batch, lr);
        self.step += 1;
        self.losses.push(loss as f32);
        self.ema = self.ema * 0.92 + loss * 0.08;
        if self.step.is_multiple_of(4) {
            self.evaluate();
        }
        // Optimiser ball: heavy-ball descent on the toy landscape, one step per batch.
        let (gu, gv) = landscape_grad(self.ball.0, self.ball.1);
        self.vel = (self.vel.0 * 0.9 - 0.006 * gu, self.vel.1 * 0.9 - 0.006 * gv);
        self.ball = (
            (self.ball.0 + self.vel.0).clamp(-2.2, 2.2),
            (self.ball.1 + self.vel.1).clamp(-1.6, 1.6),
        );
        if self.step.is_multiple_of(3) {
            self.trail.push_back(self.ball);
            if self.trail.len() > 40 {
                self.trail.pop_front();
            }
        }
        if self.acc >= 0.985 {
            self.streak += 1;
        } else {
            self.streak = 0;
        }
        if self.streak >= 40 || self.step >= MAX_STEPS {
            self.hold = Some(0);
            self.evaluate();
        }
        false
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Layout {
    cols: usize,
    rows: usize,
    hud: bool,
    /// Main pane.
    mx: i32,
    my: i32,
    mw: i32,
    mh: i32,
    /// Cells per data unit (vertical); horizontal is twice this.
    scale: f64,
    cx: f64,
    cy: f64,
    /// Side column.
    side: Option<(i32, i32)>,
    loss_h: i32,
    stats_h: i32,
    land_h: i32,
    /// Field evaluation grid size.
    gw: usize,
    gh: usize,
}

impl Layout {
    fn new(cols: usize, rows: usize) -> Self {
        let c = cols as i32;
        let r = rows as i32;
        let hud = rows >= 12 && cols >= 40;
        let (top, bot) = if hud { (2, 1) } else { (0, 0) };
        let mh = (r - top - bot).max(1);
        let side_min = 30;
        let has_side = cols >= 64 && rows >= 14;
        let max_w = if has_side { c - side_min - 3 } else { c - 2 };
        let mw = (mh * 2).min(max_w).max(1);
        let mx = 1;
        let my = top;
        let scale = (mh as f64 / (2.0 * R)).min(mw as f64 / (4.0 * R));
        let side = if has_side {
            Some((mx + mw + 2, c - (mx + mw + 2) - 1))
        } else {
            None
        };
        let avail = mh;
        let stats_h = 7;
        let land_h = if avail - stats_h >= 20 {
            ((avail - stats_h) * 2 / 5).clamp(9, 16)
        } else {
            0
        };
        let loss_h = (avail - stats_h - land_h).max(0);
        Self {
            cols,
            rows,
            hud,
            mx,
            my,
            mw,
            mh,
            scale,
            cx: mx as f64 + (mw as f64 - 1.0) * 0.5,
            cy: my as f64 + (mh as f64 - 1.0) * 0.5,
            side,
            loss_h,
            stats_h,
            land_h,
            gw: ((mw / 2).max(2) as usize).min(48),
            gh: (mh.max(2) as usize).min(32),
        }
    }
    fn cell_of(&self, p: (f64, f64)) -> (i32, i32) {
        (
            (self.cx + p.0 * self.scale * 2.0).round() as i32,
            (self.cy - p.1 * self.scale).round() as i32,
        )
    }
    fn data_at(&self, x: f64, y: f64) -> (f64, f64) {
        let s = self.scale.max(1e-6);
        ((x - self.cx) / (s * 2.0), (self.cy - y) / s)
    }
}

struct TrainAnim {
    pal: Pal,
    lut_a: Vec<Rgb>,
    lut_b: Vec<Rgb>,
    land_lut: Vec<Rgb>,
    layout: Option<Layout>,
    run: Option<Run>,
    next_idx: u64,
    sim_step: u64,
    field_prev: Vec<f32>,
    field_cur: Vec<f32>,
    field_step: u64,
    field_valid: bool,
    land_cells: Vec<(i32, i32, u8, u8)>,
    bmask: Vec<u8>,
    bcol: Vec<u8>,
    vals: Vec<f32>,
}

impl TrainAnim {
    fn new(name: &str) -> Self {
        let pal = palette(name);
        Self {
            lut_a: build_oklab_lut(
                &[
                    scale_rgb(pal.a, 0.35),
                    pal.a,
                    lerp_rgb(pal.a, (255, 255, 255), 0.35),
                ],
                32,
            ),
            lut_b: build_oklab_lut(
                &[
                    scale_rgb(pal.b, 0.35),
                    pal.b,
                    lerp_rgb(pal.b, (255, 255, 255), 0.35),
                ],
                32,
            ),
            land_lut: build_oklab_lut(&pal.land, 16),
            pal,
            layout: None,
            run: None,
            next_idx: 0,
            sim_step: 0,
            field_prev: Vec::new(),
            field_cur: Vec::new(),
            field_step: 0,
            field_valid: false,
            land_cells: Vec::new(),
            bmask: Vec::new(),
            bcol: Vec::new(),
            vals: Vec::new(),
        }
    }

    fn reset(&mut self) {
        self.next_idx = 0;
        self.sim_step = 0;
        self.run = Some(Run::new(0, 0x7EA1_17A1));
        self.field_valid = false;
    }

    fn step_sim(&mut self) {
        let finished = self.run.as_mut().is_some_and(Run::tick);
        if finished || self.run.is_none() {
            self.next_idx = self.run.as_ref().map_or(0, |r| r.idx + 1);
            self.run = Some(Run::new(self.next_idx, 0x7EA1_17A1));
            self.field_valid = false;
        }
        self.sim_step += 1;
    }

    fn refresh_field(&mut self, lay: &Layout) {
        let Some(run) = self.run.as_mut() else { return };
        let n = lay.gw * lay.gh;
        if self.field_cur.len() != n {
            self.field_cur = vec![0.5; n];
            self.field_prev = vec![0.5; n];
            self.field_valid = false;
        }
        std::mem::swap(&mut self.field_prev, &mut self.field_cur);
        for gy in 0..lay.gh {
            for gx in 0..lay.gw {
                let x =
                    lay.mx as f64 + gx as f64 / (lay.gw - 1).max(1) as f64 * (lay.mw - 1) as f64;
                let y =
                    lay.my as f64 + gy as f64 / (lay.gh - 1).max(1) as f64 * (lay.mh - 1) as f64;
                let p = run.net.predict(lay.data_at(x, y));
                self.field_cur[gy * lay.gw + gx] = p as f32;
            }
        }
        if !self.field_valid {
            self.field_prev.copy_from_slice(&self.field_cur);
            self.field_valid = true;
        }
        self.field_step = self.sim_step;
    }

    fn field_at(&self, lay: &Layout, x: i32, y: i32, blend: f64) -> f64 {
        let fx = (x - lay.mx) as f64 / (lay.mw - 1).max(1) as f64 * (lay.gw - 1) as f64;
        let fy = (y - lay.my) as f64 / (lay.mh - 1).max(1) as f64 * (lay.gh - 1) as f64;
        let x0 = (fx.floor().max(0.0) as usize).min(lay.gw - 1);
        let y0 = (fy.floor().max(0.0) as usize).min(lay.gh - 1);
        let x1 = (x0 + 1).min(lay.gw - 1);
        let y1 = (y0 + 1).min(lay.gh - 1);
        let (tx, ty) = (
            (fx - x0 as f64).clamp(0.0, 1.0),
            (fy - y0 as f64).clamp(0.0, 1.0),
        );
        let s = |f: &[f32]| {
            let g = |xx: usize, yy: usize| f64::from(f[yy * lay.gw + xx]);
            let top = g(x0, y0) * (1.0 - tx) + g(x1, y0) * tx;
            let bot = g(x0, y1) * (1.0 - tx) + g(x1, y1) * tx;
            top * (1.0 - ty) + bot * ty
        };
        let a = s(&self.field_prev);
        let b = s(&self.field_cur);
        a + (b - a) * blend
    }

    fn build_landscape(&mut self, lay: &Layout) {
        self.land_cells.clear();
        let Some((sx, sw)) = lay.side else { return };
        if lay.land_h < 6 {
            return;
        }
        let y0 = lay.my + lay.loss_h + lay.stats_h;
        let (iw, ih) = (sw - 2, lay.land_h - 2);
        if iw < 4 || ih < 3 {
            return;
        }
        // Contours at 2×4 Braille resolution: a dot wherever the level changes.
        let (pw, ph) = (iw * 2, ih * 4);
        let lv = |x: i32, y: i32| {
            let u = (x as f64 + 0.5) / pw as f64 * 4.4 - 2.2;
            let v = 1.6 - (y as f64 + 0.5) / ph as f64 * 3.2;
            let f = landscape(u, v) + 0.35;
            (f.max(0.0).ln_1p() * 3.2).floor() as i32
        };
        let mut mask = vec![0u8; (iw * ih) as usize];
        let mut level = vec![0u8; (iw * ih) as usize];
        for y in 0..ph {
            for x in 0..pw {
                let l = lv(x, y);
                let edge = (x + 1 < pw && lv(x + 1, y) != l) || (y + 1 < ph && lv(x, y + 1) != l);
                if edge {
                    let ci = ((y / 4) * iw + x / 2) as usize;
                    mask[ci] |= BRAILLE_BIT[(y % 4) as usize][(x % 2) as usize];
                    level[ci] = l.clamp(0, 15) as u8;
                }
            }
        }
        for (ci, &m) in mask.iter().enumerate() {
            if m != 0 {
                let (x, y) = (ci as i32 % iw, ci as i32 / iw);
                self.land_cells.push((sx + 1 + x, y0 + 1 + y, m, level[ci]));
            }
        }
    }
}

fn draw_frame(surf: &mut Surface, x: i32, y: i32, w: i32, h: i32, title: &str, p: &Pal) {
    if w < 4 || h < 3 {
        return;
    }
    surf.draw_box(
        x,
        y,
        w,
        h,
        Some(p.frame),
        None,
        ATTR_DIM,
        BoxStyle::Rounded,
        false,
    );
    let t: String = title.chars().take((w - 4).max(0) as usize).collect();
    surf.draw_text(x + 2, y, &t, Some(p.accent), None, ATTR_BOLD);
}

impl Animation for TrainAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        let (cols, rows) = (surf.cols, surf.rows);
        if cols < 20 || rows < 8 {
            return;
        }
        if self.run.is_none() {
            self.reset();
        }
        let lay = Layout::new(cols, rows);
        if self.layout != Some(lay) {
            self.layout = Some(lay);
            self.field_valid = false;
            self.build_landscape(&lay);
        }

        // Fixed-rate training steps with capped catch-up.
        let target = sim_target(t, SIM_RATE, 0);
        if target < self.sim_step {
            self.reset();
        }
        if target - self.sim_step > CATCHUP_CAP {
            // Skip the debt: start the next dataset fresh at the target step.
            let idx = self.run.as_ref().map_or(0, |r| r.idx + 1);
            let seed = resync_seed(0x7EA1_17A1, 0, 0, target);
            self.run = Some(Run::new(idx, seed));
            self.sim_step = target;
            self.field_valid = false;
        }
        let owed = (target - self.sim_step).min(MAX_PER_FRAME);
        let before = self.sim_step;
        run_budgeted(owed, || self.step_sim());
        let n = lay.gw * lay.gh;
        if !self.field_valid
            || self.field_cur.len() != n
            || self.sim_step >= self.field_step + FIELD_EVERY
            || (self.sim_step != before && self.run.as_ref().is_some_and(|r| r.step == 0))
        {
            self.refresh_field(&lay);
        }
        let frac = if t.is_finite() && t > 0.0 && self.sim_step == target {
            (t * SIM_RATE).fract()
        } else {
            0.0
        };
        let blend = ((self.sim_step - self.field_step) as f64 + frac) / FIELD_EVERY as f64;
        let blend = blend.clamp(0.0, 1.0);
        let tn = if t.is_finite() {
            t.rem_euclid(TICK_PERIOD)
        } else {
            0.0
        };
        let p = self.pal;
        let Some(run) = self.run.take() else { return };
        let glow = if let Some(h) = run.hold {
            let k = f64::from(h) / f64::from(HOLD_STEPS);
            0.5 + 0.5 * (k * std::f64::consts::PI * 3.0).sin().abs()
        } else {
            0.0
        };

        // Decision field (bilinear from the coarse grid, blended between refreshes).
        let (mw, mh) = (lay.mw as usize, lay.mh as usize);
        self.vals.clear();
        for y in 0..mh {
            for x in 0..mw {
                let v = self.field_at(&lay, lay.mx + x as i32, lay.my + y as i32, blend);
                self.vals.push(v as f32);
            }
        }
        for y in 0..mh {
            for x in 0..mw {
                let v = f64::from(self.vals[y * mw + x]);
                let side = v >= 0.5;
                let cross = (x + 1 < mw && (f64::from(self.vals[y * mw + x + 1]) >= 0.5) != side)
                    || (y + 1 < mh && (f64::from(self.vals[(y + 1) * mw + x]) >= 0.5) != side);
                let (cx, cy) = (lay.mx + x as i32, lay.my + y as i32);
                if cross {
                    let c = lerp_rgb(p.mid, (255, 255, 255), glow * 0.4);
                    surf.set_glyph(
                        cx,
                        cy,
                        '•',
                        Some(c),
                        if glow > 0.0 { ATTR_BOLD } else { ATTR_NORMAL },
                    );
                    continue;
                }
                let conf = ((v - 0.5).abs() * 2.0).clamp(0.0, 1.0);
                let lut = if side { &self.lut_b } else { &self.lut_a };
                let (ch, at) = if conf < 0.3 {
                    ('·', ATTR_DIM)
                } else if conf < 0.97 {
                    ('░', ATTR_DIM)
                } else {
                    ('▒', ATTR_DIM)
                };
                let ci = ((conf * 0.6 + glow * 0.15) * (lut.len() - 1) as f64).round() as usize;
                surf.set_glyph(cx, cy, ch, Some(lut[ci.min(lut.len() - 1)]), at);
            }
        }
        // Axes ticks.
        let (ox, oy) = lay.cell_of((0.0, 0.0));
        if lay.hud {
            surf.set_glyph(ox, lay.my + lay.mh - 1, '┴', Some(p.frame), ATTR_DIM);
            surf.set_glyph(lay.mx, oy, '├', Some(p.frame), ATTR_DIM);
        }
        // Data points.
        let blink = (tn * 4.0).sin() > 0.0;
        for i in 0..run.xs.len() {
            let (x, y) = lay.cell_of(run.xs[i]);
            if x < lay.mx || x >= lay.mx + lay.mw || y < lay.my || y >= lay.my + lay.mh {
                continue;
            }
            let base = if run.ys[i] == 0 { p.a } else { p.b };
            let g = if run.ys[i] == 0 { '●' } else { '○' };
            let (c, at) = if run.correct[i] {
                (lerp_rgb(base, (255, 255, 255), 0.35), ATTR_BOLD)
            } else if blink {
                (p.warn, ATTR_BOLD)
            } else {
                (base, ATTR_NORMAL)
            };
            surf.set_glyph(x, y, g, Some(c), at);
        }

        // Side column.
        if let Some((sx, sw)) = lay.side {
            // Loss curve.
            if lay.loss_h >= 5 {
                let (bx, by, bw, bh) = (sx, lay.my, sw, lay.loss_h);
                draw_frame(surf, bx, by, bw, bh, " LOSS · log scale ", &p);
                let lab_w = 5;
                let (px0, py0) = (bx + 1 + lab_w, by + 1);
                let (pw, ph) = ((bw - 2 - lab_w).max(1), (bh - 2).max(1));
                let ly = |l: f64| -> f64 {
                    let a = (l.max(LOSS_LO).ln() - LOSS_LO.ln()) / (LOSS_HI.ln() - LOSS_LO.ln());
                    (1.0 - a.clamp(0.0, 1.0)) * (ph * 4 - 1) as f64
                };
                for (val, txt) in [(1.0, "1.0"), (0.1, "0.1"), (0.01, ".01")] {
                    let yy = py0 + (ly(val) / 4.0).floor() as i32;
                    surf.draw_text(bx + 1, yy, txt, Some(p.frame), None, ATTR_NORMAL);
                    surf.set_glyph(px0 - 1, yy, '┤', Some(p.frame), ATTR_DIM);
                    for xx in (px0..px0 + pw).step_by(3) {
                        surf.set_glyph(xx, yy, '·', Some(scale_rgb(p.frame, 0.8)), ATTR_DIM);
                    }
                }
                let pxw = (pw * 2) as usize;
                let nsteps = run.losses.len();
                let span = nsteps.max(240);
                let cells = (pw * ph) as usize;
                self.bmask.clear();
                self.bmask.resize(cells, 0);
                self.bcol.clear();
                self.bcol.resize(cells, 0);
                let mut ema = f64::from(run.losses.first().copied().unwrap_or(0.7));
                let mut j = 0usize;
                let mut prev_e: Option<i32> = None;
                let plot = |yy: i32, col: usize, tier: u8, m: &mut [u8], c: &mut [u8]| {
                    let ci = (yy.max(0) / 4) as usize * pw as usize + col / 2;
                    if ci < cells {
                        m[ci] |= BRAILLE_BIT[(yy.max(0) % 4) as usize][col % 2];
                        c[ci] = c[ci].max(tier);
                    }
                };
                for col in 0..pxw {
                    let s0 = col * span / pxw;
                    let s1 = ((col + 1) * span / pxw).max(s0 + 1);
                    if s0 >= nsteps {
                        break;
                    }
                    let mut raw = None;
                    while j < s1.min(nsteps) {
                        let l = f64::from(run.losses[j]);
                        ema = ema * 0.93 + l * 0.07;
                        raw = Some(l);
                        j += 1;
                    }
                    let Some(l) = raw else { continue };
                    plot(
                        ly(l).round() as i32,
                        col,
                        1,
                        &mut self.bmask,
                        &mut self.bcol,
                    );
                    let ye = ly(ema).round() as i32;
                    let pe = prev_e.unwrap_or(ye);
                    for yy in pe.min(ye)..=pe.max(ye) {
                        plot(yy, col, 2, &mut self.bmask, &mut self.bcol);
                    }
                    prev_e = Some(ye);
                }
                for (ci, &m) in self.bmask.iter().enumerate() {
                    if m == 0 {
                        continue;
                    }
                    let (x, y) = (
                        px0 + (ci % pw as usize) as i32,
                        py0 + (ci / pw as usize) as i32,
                    );
                    let (c, at) = if self.bcol[ci] == 2 {
                        (p.accent, ATTR_BOLD)
                    } else {
                        (scale_rgb(p.accent, 0.5), ATTR_DIM)
                    };
                    surf.set_glyph(x, y, braille_char(m), Some(c), at);
                }
            }
            // Stats.
            let sy = lay.my + lay.loss_h;
            if lay.stats_h >= 5 && sw >= 20 {
                draw_frame(surf, sx, sy, sw, lay.stats_h, " METRICS ", &p);
                let iw = sw - 4;
                let x = sx + 2;
                let acc_s = format!("accuracy {:5.1}%", run.acc * 100.0);
                surf.draw_text(x, sy + 1, &acc_s, Some(p.text), None, ATTR_BOLD);
                let bar_x = x + acc_s.chars().count() as i32 + 1;
                let bar_w = (sx + sw - 2 - bar_x).max(0);
                let fill = run.acc * bar_w as f64;
                for k in 0..bar_w {
                    let f = (fill - k as f64).clamp(0.0, 1.0);
                    let (ch, c, at) = if f >= 0.75 {
                        (
                            '█',
                            lerp_rgb(p.a, p.b, k as f64 / bar_w.max(1) as f64),
                            ATTR_BOLD,
                        )
                    } else if f >= 0.25 {
                        (
                            '▌',
                            lerp_rgb(p.a, p.b, k as f64 / bar_w.max(1) as f64),
                            ATTR_NORMAL,
                        )
                    } else {
                        ('░', p.frame, ATTR_DIM)
                    };
                    surf.set_glyph(bar_x + k, sy + 1, ch, Some(c), at);
                }
                let epoch = (run.step as usize * BATCH) / run.xs.len().max(1);
                let lines = [
                    format!("loss {:.4}  (ema)", run.ema),
                    format!("step {:>4}  · epoch {}", run.step, epoch),
                    format!("Adam  lr {:.3} · batch {}", run.kind.lr(), BATCH),
                    format!(
                        "net {} · {} params",
                        run.kind
                            .arch()
                            .iter()
                            .map(|n| n.to_string())
                            .collect::<Vec<_>>()
                            .join("→"),
                        run.net.params()
                    ),
                ];
                for (k, l) in lines.iter().enumerate() {
                    let yy = sy + 2 + k as i32;
                    if yy >= sy + lay.stats_h - 1 {
                        break;
                    }
                    let s: String = l.chars().take(iw as usize).collect();
                    let (c, at) = if k == 0 {
                        (p.text, ATTR_NORMAL)
                    } else {
                        (scale_rgb(p.text, 0.75), ATTR_NORMAL)
                    };
                    surf.draw_text(x, yy, &s, Some(c), None, at);
                }
            }
            // Loss-landscape inset with the optimiser ball.
            if lay.land_h >= 6 && !self.land_cells.is_empty() {
                let ly0 = sy + lay.stats_h;
                draw_frame(
                    surf,
                    sx,
                    ly0,
                    sw,
                    lay.land_h,
                    " LANDSCAPE · momentum GD ",
                    &p,
                );
                for &(x, y, m, l) in &self.land_cells {
                    let c = self.land_lut[(l as usize * 2).min(self.land_lut.len() - 1)];
                    surf.set_glyph(
                        x,
                        y,
                        braille_char(m),
                        Some(c),
                        if l < 3 { ATTR_NORMAL } else { ATTR_DIM },
                    );
                }
                let (iw, ih) = (sw - 2, lay.land_h - 2);
                let to = |b: (f64, f64)| {
                    (
                        sx + 1 + (((b.0 + 2.2) / 4.4) * (iw - 1) as f64).round() as i32,
                        ly0 + 1 + (((1.6 - b.1) / 3.2) * (ih - 1) as f64).round() as i32,
                    )
                };
                let nt = run.trail.len();
                for (k, &b) in run.trail.iter().enumerate() {
                    let (x, y) = to(b);
                    let f = k as f64 / nt.max(1) as f64;
                    surf.set_glyph(x, y, '∘', Some(lerp_rgb(p.frame, p.warn, f)), ATTR_DIM);
                }
                let (x, y) = to(run.ball);
                surf.set_glyph(x, y, '●', Some(p.warn), ATTR_BOLD);
            }
        }

        // HUD.
        if lay.hud {
            let w = cols as i32;
            let left = "◆ MODEL TRAINING";
            surf.draw_text(1, 0, left, Some(p.accent), None, ATTR_BOLD);
            let feats = if run.kind.arch()[0] > 2 {
                " + x², xy, sin features"
            } else {
                ""
            };
            let ds = format!("│ {} · tanh MLP{} · BCE", run.kind.name(), feats);
            surf.draw_text(18, 0, &ds, Some(p.text), None, ATTR_NORMAL);
            let rs = format!("run #{}", run.idx + 1);
            let rx = w - rs.chars().count() as i32 - 1;
            if rx > 18 + ds.chars().count() as i32 + 1 {
                surf.draw_text(rx, 0, &rs, Some(p.frame), None, ATTR_NORMAL);
            }
            for x in 0..w {
                surf.set_glyph(x, 1, '─', Some(p.frame), ATTR_DIM);
            }
            let status = if run.converged() {
                let left_s =
                    f64::from(HOLD_STEPS - run.hold.unwrap_or(0).min(HOLD_STEPS)) / SIM_RATE;
                if run.acc >= 0.985 {
                    format!(
                        "converged ✓ {:.1}% in {} steps · next dataset in {:.0}s",
                        run.acc * 100.0,
                        run.step,
                        left_s.ceil()
                    )
                } else {
                    format!("step budget reached · {:.1}% · moving on", run.acc * 100.0)
                }
            } else {
                let wrong = run.correct.iter().filter(|&&c| !c).count();
                format!("training · {} misclassified · • marks p = 0.5", wrong)
            };
            let s: String = status.chars().take(cols.saturating_sub(4)).collect();
            surf.draw_text(1, rows as i32 - 1, "▸", Some(p.accent), None, ATTR_BOLD);
            let sc = if run.converged() {
                lerp_rgb(p.text, p.mid, smoothstep(0.0, 1.0, glow))
            } else {
                p.text
            };
            surf.draw_text(3, rows as i32 - 1, &s, Some(sc), None, ATTR_NORMAL);
        }
        self.run = Some(run);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(TrainAnim::new(palette)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_dataset_trains_to_high_accuracy() {
        for idx in 0..4u64 {
            let mut run = Run::new(idx, 0x7EA1_17A1);
            let mut steps = 0;
            while !run.converged() && steps < MAX_STEPS + 5 {
                run.tick();
                steps += 1;
            }
            run.evaluate();
            assert!(run.acc >= 0.9, "{:?} only reached {:.2}", run.kind, run.acc);
        }
    }
}
