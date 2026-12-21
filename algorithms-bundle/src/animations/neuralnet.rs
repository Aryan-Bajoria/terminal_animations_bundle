//! Neural network forward pass: a tiny MLP (35 → 10 → 8 → 10, trained once at start-up on a
//! 5×7 digit font) classifies noisy digits. Pulses race along the strongest connections layer
//! by layer, neurons light up with their activations, a softmax bar chart crowns the predicted
//! class, then gradients flow backward in a contrasting hue.

use super::util::SeededRng;
use anim_core::{
    braille_char, build_oklab_lut, ease_in_out_cubic, hash2d, lerp_rgb, scale_rgb, smoothstep,
    AirflowOpts, AnimError, Animation, AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM,
    ATTR_NORMAL, BRAILLE_BIT, TICK_PERIOD,
};
use std::sync::OnceLock;

pub const META: AnimationMeta = AnimationMeta {
    slug: "neuralnet",
    title: "Neural Network Forward Pass",
    description: "A noisy 5×7 digit feeds a small trained network: pulses race along the strongest signed connections layer by layer, neurons glow with their activations, a softmax bar chart crowns the predicted class, then gradients flow backward in a contrasting hue.",
    modality: "2×4 Braille Connections + Block Pixels + Bar Chart",
    bundle: "algorithms",
    palettes: &["synapse", "phosphor", "infrared"],
    palette_swatches: &[
        [(80, 200, 255), (255, 110, 90), (255, 210, 80)],
        [(110, 250, 140), (240, 180, 60), (200, 140, 255)],
        [(255, 140, 60), (150, 90, 255), (90, 230, 255)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const NI: usize = 35;
const H1: usize = 10;
const H2: usize = 8;
const NO: usize = 10;
/// Label-smoothing mass spread over the wrong classes during training.
const SMOOTH: f64 = 0.3;

/// 5×7 digit font: each row is 5 bits, MSB on the left.
const FONT: [[u8; 7]; 10] = [
    [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
    [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
    [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
    [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
    [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
    [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
    [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
    [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
    [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
    [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
];

// Timeline of one sample (seconds).
const T_IN: f64 = 0.9;
const T_L: [f64; 3] = [1.3, 1.1, 1.1];
const T_HOLD: f64 = 1.5;
const T_BACK: f64 = 2.1;
const T_OUT: f64 = 0.5;
const CYCLE: f64 = T_IN + T_L[0] + T_L[1] + T_L[2] + T_HOLD + T_BACK + T_OUT;

fn glyph_pixels(d: usize) -> [f64; NI] {
    let mut x = [0.0; NI];
    for (r, bits) in FONT[d % 10].iter().enumerate() {
        for c in 0..5 {
            if bits & (0x10 >> c) != 0 {
                x[r * 5 + c] = 1.0;
            }
        }
    }
    x
}

struct Net {
    w1: Vec<f64>,
    b1: Vec<f64>,
    w2: Vec<f64>,
    b2: Vec<f64>,
    w3: Vec<f64>,
    b3: Vec<f64>,
}

#[derive(Clone)]
struct Pass {
    x: [f64; NI],
    a1: [f64; H1],
    a2: [f64; H2],
    p: [f64; NO],
    pred: usize,
    target: usize,
    loss: f64,
    flips: usize,
    d1: [f64; H1],
    d2: [f64; H2],
    d3: [f64; NO],
}

impl Net {
    fn init(seed: u64) -> Self {
        let mut rng = SeededRng::from_seed(seed);
        let mut mk = |n: usize, fan: usize| -> Vec<f64> {
            let s = (2.0 / fan as f64).sqrt();
            (0..n).map(|_| (rng.gen_f64() * 2.0 - 1.0) * s).collect()
        };
        Self {
            w1: mk(H1 * NI, NI),
            b1: vec![0.05; H1],
            w2: mk(H2 * H1, H1),
            b2: vec![0.05; H2],
            w3: mk(NO * H2, H2),
            b3: vec![0.0; NO],
        }
    }

    fn forward(&self, x: &[f64; NI], target: usize) -> Pass {
        let mut a1 = [0.0; H1];
        for (j, a) in a1.iter_mut().enumerate() {
            let z: f64 = self.b1[j] + (0..NI).map(|i| self.w1[j * NI + i] * x[i]).sum::<f64>();
            *a = z.max(0.0);
        }
        let mut a2 = [0.0; H2];
        for (k, a) in a2.iter_mut().enumerate() {
            let z: f64 = self.b2[k] + (0..H1).map(|j| self.w2[k * H1 + j] * a1[j]).sum::<f64>();
            *a = z.max(0.0);
        }
        let mut z3 = [0.0; NO];
        for (o, z) in z3.iter_mut().enumerate() {
            *z = self.b3[o] + (0..H2).map(|k| self.w3[o * H2 + k] * a2[k]).sum::<f64>();
        }
        let m = z3.iter().copied().fold(f64::MIN, f64::max);
        let mut p = [0.0; NO];
        let mut s = 0.0;
        for o in 0..NO {
            p[o] = (z3[o] - m).exp();
            s += p[o];
        }
        for v in p.iter_mut() {
            *v /= s.max(1e-12);
        }
        let pred = (0..NO).max_by(|&a, &b| p[a].total_cmp(&p[b])).unwrap_or(0);
        let target = target % NO;
        let mut d3 = p;
        d3[target] -= 1.0;
        let mut d2 = [0.0; H2];
        for (k, d) in d2.iter_mut().enumerate() {
            if a2[k] > 0.0 {
                *d = (0..NO).map(|o| self.w3[o * H2 + k] * d3[o]).sum();
            }
        }
        let mut d1 = [0.0; H1];
        for (j, d) in d1.iter_mut().enumerate() {
            if a1[j] > 0.0 {
                *d = (0..H2).map(|k| self.w2[k * H1 + j] * d2[k]).sum();
            }
        }
        Pass {
            x: *x,
            a1,
            a2,
            p,
            pred,
            target,
            loss: -(p[target].max(1e-12)).ln(),
            flips: 0,
            d1,
            d2,
            d3,
        }
    }

    fn sgd(&mut self, x: &[f64; NI], target: usize, lr: f64) {
        let mut ps = self.forward(x, target);
        // Label smoothing keeps the softmax calibrated instead of saturating at 100%.
        for (o, d) in ps.d3.iter_mut().enumerate() {
            let y = if o == ps.target {
                1.0 - SMOOTH
            } else {
                SMOOTH / (NO - 1) as f64
            };
            *d = ps.p[o] - y;
        }
        for (k, d) in ps.d2.iter_mut().enumerate() {
            *d = if ps.a2[k] > 0.0 {
                (0..NO).map(|o| self.w3[o * H2 + k] * ps.d3[o]).sum()
            } else {
                0.0
            };
        }
        for (j, d) in ps.d1.iter_mut().enumerate() {
            *d = if ps.a1[j] > 0.0 {
                (0..H2).map(|k| self.w2[k * H1 + j] * ps.d2[k]).sum()
            } else {
                0.0
            };
        }
        for o in 0..NO {
            for k in 0..H2 {
                self.w3[o * H2 + k] -= lr * ps.d3[o] * ps.a2[k];
            }
            self.b3[o] -= lr * ps.d3[o];
        }
        for k in 0..H2 {
            for j in 0..H1 {
                self.w2[k * H1 + j] -= lr * ps.d2[k] * ps.a1[j];
            }
            self.b2[k] -= lr * ps.d2[k];
        }
        for j in 0..H1 {
            for i in 0..NI {
                self.w1[j * NI + i] -= lr * ps.d1[j] * x[i];
            }
            self.b1[j] -= lr * ps.d1[j];
        }
    }
}

fn noisy(d: usize, rng: &mut SeededRng, flips: usize) -> [f64; NI] {
    let mut x = glyph_pixels(d);
    for _ in 0..flips {
        let i = rng.gen_index(NI);
        x[i] = 1.0 - x[i];
    }
    x
}

/// The network is trained once per process (deterministically) on clean + noisy digits.
fn trained() -> &'static Net {
    static NET: OnceLock<Net> = OnceLock::new();
    NET.get_or_init(|| {
        let mut net = Net::init(0x5EED_0A11_CE11);
        let mut rng = SeededRng::from_seed(0xD161_7500);
        for epoch in 0..260 {
            let lr = 0.08 * (1.0 - epoch as f64 / 400.0);
            for d in 0..NO {
                net.sgd(&glyph_pixels(d), d, lr);
                let flips = 1 + rng.gen_index(2);
                let x = noisy(d, &mut rng, flips);
                net.sgd(&x, d, lr);
            }
        }
        net
    })
}

fn sample(idx: u64) -> Pass {
    let mut rng = SeededRng::from_seed(idx.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA11C_E5ED);
    let d = ((idx.wrapping_mul(7).wrapping_add(3)) % 10) as usize;
    let flips = match rng.gen_index(6) {
        0 => 0,
        1..=3 => 1,
        4 => 2,
        _ => 4,
    };
    let x = noisy(d, &mut rng, flips);
    let mut ps = trained().forward(&x, d);
    ps.flips = flips;
    ps
}

#[derive(Clone, Copy)]
struct Pal {
    pos: Rgb,
    neg: Rgb,
    grad: Rgb,
    act: [Rgb; 4],
    pix_on: Rgb,
    pix_off: Rgb,
    text: Rgb,
    accent: Rgb,
    frame: Rgb,
}

fn palette(name: &str) -> Pal {
    match name {
        "phosphor" => Pal {
            pos: (110, 250, 140),
            neg: (240, 180, 60),
            grad: (200, 140, 255),
            act: [
                (20, 50, 28),
                (40, 130, 60),
                (120, 240, 140),
                (230, 255, 220),
            ],
            pix_on: (150, 255, 160),
            pix_off: (34, 70, 40),
            text: (190, 240, 190),
            accent: (110, 250, 140),
            frame: (40, 90, 50),
        },
        "infrared" => Pal {
            pos: (255, 140, 60),
            neg: (150, 90, 255),
            grad: (90, 230, 255),
            act: [
                (50, 20, 60),
                (150, 40, 110),
                (255, 130, 60),
                (255, 240, 150),
            ],
            pix_on: (255, 190, 90),
            pix_off: (70, 34, 70),
            text: (250, 214, 200),
            accent: (255, 110, 80),
            frame: (96, 50, 90),
        },
        _ => Pal {
            pos: (80, 200, 255),
            neg: (255, 110, 90),
            grad: (255, 210, 80),
            act: [
                (20, 34, 60),
                (40, 100, 170),
                (90, 210, 255),
                (235, 250, 255),
            ],
            pix_on: (150, 225, 255),
            pix_off: (34, 50, 80),
            text: (214, 230, 250),
            accent: (80, 200, 255),
            frame: (44, 70, 110),
        },
    }
}

#[derive(Clone, PartialEq)]
struct Layout {
    cols: usize,
    rows: usize,
    hud: bool,
    px_w: i32,
    px_h: i32,
    gx: i32,
    gy: i32,
    lx: [i32; 3],
    ly: [Vec<i32>; 3],
    bar_x: i32,
    bar_w: i32,
}

fn spread(n: usize, y0: i32, y1: i32) -> Vec<i32> {
    let span = (y1 - y0 + 1).max(1) as f64;
    (0..n)
        .map(|i| y0 + ((i as f64 + 0.5) * span / n as f64).floor() as i32)
        .collect()
}

impl Layout {
    fn new(cols: usize, rows: usize) -> Self {
        let c = cols as i32;
        let r = rows as i32;
        let hud = rows >= 14 && cols >= 50;
        let (top, bot) = if hud { (3, r - 3) } else { (0, r - 1) };
        let big = rows >= 30 && cols >= 110;
        let (px_w, px_h) = if big { (4, 2) } else { (2, 1) };
        let grid_w = 5 * px_w;
        let grid_h = 7 * px_h;
        let gx = 2;
        let gy = top + ((bot - top + 1 - grid_h) / 2).max(0);
        let bar_w = (c / 9).clamp(4, 22);
        let out_x = (c - bar_w - 12).max(gx + grid_w + 6);
        let left = gx + grid_w + 2;
        let span = (out_x - left).max(3) as f64;
        let h1x = left + (span * 0.42) as i32;
        let h2x = left + (span * 0.74) as i32;
        let pad = if hud { 0 } else { 1 };
        Self {
            cols,
            rows,
            hud,
            px_w,
            px_h,
            gx,
            gy,
            lx: [h1x, h2x, out_x],
            ly: [
                spread(H1, top + pad, bot - pad),
                spread(H2, top + 1 + pad, bot - 1 - pad),
                spread(NO, top, bot),
            ],
            bar_x: out_x + 4,
            bar_w,
        }
    }
    /// Cell where connections from input pixel `i` leave the grid (its row, right edge).
    fn pix_anchor(&self, i: usize) -> (i32, i32) {
        let r = (i / 5) as i32;
        (
            self.gx + 5 * self.px_w + 1,
            self.gy + r * self.px_h + self.px_h / 2,
        )
    }
}

struct Conn {
    layer: usize,
    src: usize,
    dst: usize,
    w: f64,
    /// Normalised signal |w·a| carried forward (0..1).
    sig: f64,
    /// Normalised gradient |δ·a| carried backward (0..1).
    grad: f64,
}

struct NeuralAnim {
    pal: Pal,
    lut: Vec<Rgb>,
    layout: Option<Layout>,
    idx: u64,
    pass: Option<Pass>,
    conns: Vec<Conn>,
    mask: Vec<u8>,
    val: Vec<f32>,
    col: Vec<Rgb>,
    attr: Vec<u8>,
    trail: Vec<usize>,
}

impl NeuralAnim {
    fn new(name: &str) -> Self {
        let pal = palette(name);
        Self {
            lut: build_oklab_lut(&pal.act, 64),
            pal,
            layout: None,
            idx: u64::MAX,
            pass: None,
            conns: Vec::new(),
            mask: Vec::new(),
            val: Vec::new(),
            col: Vec::new(),
            attr: Vec::new(),
            trail: Vec::new(),
        }
    }

    fn act_col(&self, a: f64) -> Rgb {
        let i = (a.clamp(0.0, 1.0) * (self.lut.len() - 1) as f64).round() as usize;
        self.lut[i.min(self.lut.len() - 1)]
    }

    fn select_conns(&mut self) {
        let Some(ps) = &self.pass else { return };
        let net = trained();
        self.conns.clear();
        // Input → H1: for every hidden neuron, the two lit pixels with the largest |w|.
        for j in 0..H1 {
            let mut lit: Vec<(f64, usize)> = (0..NI)
                .filter(|&i| ps.x[i] > 0.5)
                .map(|i| (net.w1[j * NI + i].abs(), i))
                .collect();
            lit.sort_by(|a, b| b.0.total_cmp(&a.0));
            for &(_, i) in lit.iter().take(2) {
                let w = net.w1[j * NI + i];
                self.conns.push(Conn {
                    layer: 0,
                    src: i,
                    dst: j,
                    w,
                    sig: (w * ps.x[i]).abs(),
                    grad: (ps.d1[j] * ps.x[i]).abs(),
                });
            }
        }
        // Hidden layers: per destination, the incoming weights that matter most.
        let a1m = ps.a1.iter().fold(1e-9f64, |m, &a| m.max(a));
        let a2m = ps.a2.iter().fold(1e-9f64, |m, &a| m.max(a));
        for k in 0..H2 {
            let mut c: Vec<(f64, usize)> = (0..H1)
                .map(|j| (net.w2[k * H1 + j].abs() * (0.35 + ps.a1[j] / a1m), j))
                .collect();
            c.sort_by(|a, b| b.0.total_cmp(&a.0));
            for &(_, j) in c.iter().take(2) {
                let w = net.w2[k * H1 + j];
                self.conns.push(Conn {
                    layer: 1,
                    src: j,
                    dst: k,
                    w,
                    sig: (w * ps.a1[j]).abs(),
                    grad: (ps.d2[k] * ps.a1[j]).abs(),
                });
            }
        }
        for o in 0..NO {
            let mut c: Vec<(f64, usize)> = (0..H2)
                .map(|k| (net.w3[o * H2 + k].abs() * (0.35 + ps.a2[k] / a2m), k))
                .collect();
            c.sort_by(|a, b| b.0.total_cmp(&a.0));
            for &(_, k) in c.iter().take(2) {
                let w = net.w3[o * H2 + k];
                self.conns.push(Conn {
                    layer: 2,
                    src: k,
                    dst: o,
                    w,
                    sig: (w * ps.a2[k]).abs(),
                    grad: (ps.d3[o] * ps.a2[k]).abs(),
                });
            }
        }
        for l in 0..3 {
            let ms = self
                .conns
                .iter()
                .filter(|c| c.layer == l)
                .fold(1e-9f64, |m, c| m.max(c.sig));
            let mg = self
                .conns
                .iter()
                .filter(|c| c.layer == l)
                .fold(1e-9f64, |m, c| m.max(c.grad));
            for c in self.conns.iter_mut().filter(|c| c.layer == l) {
                c.sig /= ms;
                c.grad /= mg;
            }
        }
    }

    fn endpoints(&self, lay: &Layout, c: &Conn) -> ((i32, i32), (i32, i32)) {
        let a = if c.layer == 0 {
            lay.pix_anchor(c.src)
        } else {
            (lay.lx[c.layer - 1] + 1, lay.ly[c.layer - 1][c.src])
        };
        let b = (lay.lx[c.layer] - 1, lay.ly[c.layer][c.dst]);
        (a, b)
    }

    fn raster(
        &mut self,
        cols: usize,
        rows: usize,
        a: (i32, i32),
        b: (i32, i32),
        st: (Rgb, u8, f32),
    ) {
        let (ax, ay) = (a.0 as f64 * 2.0 + 1.0, a.1 as f64 * 4.0 + 1.5);
        let (bx, by) = (b.0 as f64 * 2.0 + 0.5, b.1 as f64 * 4.0 + 1.5);
        let steps = ((bx - ax).abs().max((by - ay).abs()).ceil() as usize).clamp(1, 4000);
        self.trail.clear();
        let (w, h) = (cols as i64 * 2, rows as i64 * 4);
        for i in 0..=steps {
            let f = i as f64 / steps as f64;
            let px = (ax + (bx - ax) * f).round() as i64;
            let py = (ay + (by - ay) * f).round() as i64;
            if px < 0 || py < 0 || px >= w || py >= h {
                continue;
            }
            let idx = (py / 4) as usize * cols + (px / 2) as usize;
            self.mask[idx] |= BRAILLE_BIT[(py % 4) as usize][(px % 2) as usize];
            if st.2 >= self.val[idx] {
                self.val[idx] = st.2;
                self.col[idx] = st.0;
                self.attr[idx] = st.1;
            }
            if self.trail.last() != Some(&idx) {
                self.trail.push(idx);
            }
        }
    }
}

/// Phase of the cycle: `fwd[l]` is the progress of forward layer `l`, `back` the backward pass.
struct Phase {
    input: f64,
    fwd: [f64; 3],
    back: f64,
    fade: f64,
}

fn phase(local: f64) -> Phase {
    let mut t = local;
    let input = (t / T_IN).clamp(0.0, 1.0);
    t -= T_IN;
    let mut fwd = [0.0; 3];
    for (l, f) in fwd.iter_mut().enumerate() {
        *f = (t / T_L[l]).clamp(0.0, 1.0);
        t -= T_L[l];
    }
    t -= T_HOLD;
    let back = (t / T_BACK).clamp(0.0, 1.0);
    t -= T_BACK;
    let fade = 1.0 - (t / T_OUT).clamp(0.0, 1.0) * 0.85;
    Phase {
        input,
        fwd,
        back,
        fade,
    }
}

impl Animation for NeuralAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        let (cols, rows) = (surf.cols, surf.rows);
        if cols < 24 || rows < 8 {
            return;
        }
        let tt = if t.is_finite() && t > 0.0 { t } else { 0.0 };
        let idx = (tt / CYCLE).floor() as u64;
        let local = tt.rem_euclid(CYCLE);
        let tn = if t.is_finite() {
            t.rem_euclid(TICK_PERIOD)
        } else {
            0.0
        };
        if self
            .layout
            .as_ref()
            .is_none_or(|l| l.cols != cols || l.rows != rows)
        {
            self.layout = Some(Layout::new(cols, rows));
            let n = cols * rows;
            self.mask = vec![0; n];
            self.val = vec![0.0; n];
            self.col = vec![(0, 0, 0); n];
            self.attr = vec![0; n];
        }
        if self.idx != idx || self.pass.is_none() {
            self.idx = idx;
            self.pass = Some(sample(idx));
            self.select_conns();
        }
        let Some(lay) = self.layout.clone() else {
            return;
        };
        let Some(ps) = self.pass.clone() else { return };
        let p = self.pal;
        let ph = phase(local);
        let fc = |c: Rgb| scale_rgb(c, ph.fade);
        // Back-pass sub-phases: output→H2, H2→H1, H1→input.
        let back_l = |l: usize| ((ph.back * 3.0) - (2 - l) as f64).clamp(0.0, 1.0);

        // Neuron display activations (revealed as the forward signal arrives).
        let amax1 = ps.a1.iter().fold(1e-9f64, |m, &a| m.max(a));
        let amax2 = ps.a2.iter().fold(1e-9f64, |m, &a| m.max(a));
        let reveal = |l: usize| smoothstep(0.55, 1.0, ph.fwd[l]);

        // Connections.
        self.mask.fill(0);
        self.val.fill(0.0);
        let mut pulses: Vec<(Vec<usize>, f64, Rgb, bool)> = Vec::new();
        let conns = std::mem::take(&mut self.conns);
        for (ci, c) in conns.iter().enumerate() {
            let (a, b) = self.endpoints(&lay, c);
            let sign = if c.w >= 0.0 { p.pos } else { p.neg };
            let mag = (c.w.abs() / 1.5).clamp(0.15, 1.0);
            let lit = ph.fwd[c.layer];
            let hot = c.sig * smoothstep(0.0, 0.3, lit) * (1.0 - ph.back * 0.7);
            let bl = back_l(c.layer);
            let gl =
                c.grad * smoothstep(0.0, 0.4, bl) * (1.0 - smoothstep(0.85, 1.0, ph.back) * 0.5);
            let base = scale_rgb(sign, 0.22 + 0.3 * mag);
            let mut colr = lerp_rgb(base, sign, hot * 0.8);
            let mut at = if hot > 0.5 { ATTR_NORMAL } else { ATTR_DIM };
            if gl > 0.05 {
                colr = lerp_rgb(colr, p.grad, gl.min(1.0));
                at = if gl > 0.5 { ATTR_NORMAL } else { ATTR_DIM };
            }
            let strength = (0.2 * mag + hot + gl) as f32;
            self.raster(cols, rows, a, b, (fc(colr), at, strength));
            // Forward pulse.
            if lit > 0.0 && lit < 1.0 && c.sig > 0.3 {
                let d = hash2d(ci as i32, idx as i32, 7) * 0.3;
                let f = ((lit - d) / 0.65).clamp(0.0, 1.0);
                if f > 0.0 && f < 1.0 {
                    pulses.push((self.trail.clone(), ease_in_out_cubic(f), sign, false));
                }
            }
            // Backward pulse.
            if bl > 0.0 && bl < 1.0 && c.grad > 0.3 {
                let d = hash2d(ci as i32, idx as i32, 11) * 0.25;
                let f = ((bl - d) / 0.7).clamp(0.0, 1.0);
                if f > 0.0 && f < 1.0 {
                    pulses.push((self.trail.clone(), 1.0 - ease_in_out_cubic(f), p.grad, true));
                }
            }
        }
        self.conns = conns;
        for (i, &m) in self.mask.iter().enumerate() {
            if m != 0 {
                surf.set_glyph(
                    (i % cols) as i32,
                    (i / cols) as i32,
                    braille_char(m),
                    Some(self.col[i]),
                    self.attr[i],
                );
            }
        }
        for (trail, f, c, back) in &pulses {
            if trail.is_empty() {
                continue;
            }
            let head = ((trail.len() - 1) as f64 * f).round() as usize;
            for k in 0..4usize {
                let j = if *back {
                    head + k
                } else {
                    head.wrapping_sub(k)
                };
                let Some(&ci) = trail.get(j) else { break };
                let (x, y) = ((ci % cols) as i32, (ci / cols) as i32);
                if k == 0 {
                    surf.set_glyph(
                        x,
                        y,
                        '•',
                        Some(fc(lerp_rgb(*c, (255, 255, 255), 0.45))),
                        ATTR_BOLD,
                    );
                } else {
                    let g = surf.get(x, y).map_or('·', |cell| cell.glyph);
                    surf.set_glyph(
                        x,
                        y,
                        g,
                        Some(fc(lerp_rgb(*c, (255, 255, 255), 0.3 / k as f64))),
                        ATTR_BOLD,
                    );
                }
            }
        }

        // Input pixels.
        for i in 0..NI {
            let (r, c) = ((i / 5) as i32, (i % 5) as i32);
            let on = ps.x[i] > 0.5;
            let order = (r * 5 + c) as f64 / NI as f64;
            let shown = ph.input > order;
            let flipped = on != (glyph_pixels(ps.target)[i] > 0.5);
            let back_glow = back_l(0) * if on { 1.0 } else { 0.0 };
            let (ch, colr, at) = if on && shown {
                let base = if flipped {
                    lerp_rgb(p.pix_on, p.neg, 0.45)
                } else {
                    p.pix_on
                };
                ('█', lerp_rgb(base, p.grad, back_glow * 0.5), ATTR_BOLD)
            } else if shown {
                ('░', p.pix_off, ATTR_DIM)
            } else {
                ('·', p.pix_off, ATTR_DIM)
            };
            for dy in 0..lay.px_h {
                for dx in 0..lay.px_w {
                    surf.set_glyph(
                        lay.gx + c * lay.px_w + dx,
                        lay.gy + r * lay.px_h + dy,
                        ch,
                        Some(fc(colr)),
                        at,
                    );
                }
            }
        }
        // Grid frame.
        let (gw, gh) = (5 * lay.px_w, 7 * lay.px_h);
        let frame = Some(fc(p.frame));
        for x in lay.gx..lay.gx + gw {
            surf.set_glyph(x, lay.gy - 1, '─', frame, ATTR_DIM);
            surf.set_glyph(x, lay.gy + gh, '─', frame, ATTR_DIM);
        }
        for y in lay.gy..lay.gy + gh {
            surf.set_glyph(lay.gx - 1, y, '│', frame, ATTR_DIM);
            surf.set_glyph(lay.gx + gw, y, '│', frame, ATTR_DIM);
        }
        surf.set_glyph(lay.gx + gw, lay.gy - 1, '┐', frame, ATTR_DIM);
        surf.set_glyph(lay.gx + gw, lay.gy + gh, '┘', frame, ATTR_DIM);
        surf.set_glyph(lay.gx - 1, lay.gy - 1, '┌', frame, ATTR_DIM);
        surf.set_glyph(lay.gx - 1, lay.gy + gh, '└', frame, ATTR_DIM);
        if lay.hud {
            let cap = format!("noise {}px", ps.flips);
            surf.draw_text(
                lay.gx - 1,
                lay.gy + gh + 1,
                &cap,
                Some(fc(p.frame)),
                None,
                ATTR_NORMAL,
            );
        }

        // Hidden and output neurons.
        let pulse = 0.5 + 0.5 * (tn * 6.0).sin();
        for l in 0..3 {
            let n = lay.ly[l].len();
            for i in 0..n {
                let (a, d) = match l {
                    0 => (ps.a1[i] / amax1, ps.d1[i]),
                    1 => (ps.a2[i] / amax2, ps.d2[i]),
                    _ => (ps.p[i], ps.d3[i]),
                };
                let a = a * reveal(l);
                let x = lay.lx[l];
                let y = lay.ly[l][i];
                let (g, at) = if a < 0.04 {
                    ('○', ATTR_DIM)
                } else if a < 0.3 {
                    ('◎', ATTR_NORMAL)
                } else if a < 0.7 {
                    ('◉', ATTR_BOLD)
                } else {
                    ('●', ATTR_BOLD)
                };
                let mut colr = self.act_col(0.15 + 0.85 * a);
                let gb = back_l(l) * (d.abs() * 3.0).min(1.0);
                if gb > 0.02 {
                    colr = lerp_rgb(colr, p.grad, gb * (0.6 + 0.4 * pulse));
                }
                surf.set_glyph(x - 1, y, ' ', None, ATTR_NORMAL);
                surf.set_glyph(x, y, g, Some(fc(colr)), at);
                surf.set_glyph(x + 1, y, ' ', None, ATTR_NORMAL);
            }
        }

        // Softmax bars.
        let show = reveal(2);
        for o in 0..NO {
            let y = lay.ly[2][o];
            let x0 = lay.lx[2] + 2;
            let is_pred = o == ps.pred && show > 0.9;
            let is_tgt = o == ps.target && ph.back > 0.0;
            let lc = if is_pred { p.accent } else { p.text };
            surf.draw_text(
                x0,
                y,
                &o.to_string(),
                Some(fc(lc)),
                None,
                if is_pred { ATTR_BOLD } else { ATTR_NORMAL },
            );
            let len = ps.p[o] * show * lay.bar_w as f64;
            let full = len.floor() as i32;
            let part = len - full as f64;
            for k in 0..lay.bar_w {
                let (ch, at) = if k < full {
                    ('█', ATTR_BOLD)
                } else if k == full && part > 0.5 {
                    ('▌', ATTR_NORMAL)
                } else {
                    ('·', ATTR_DIM)
                };
                let colr = if ch == '·' {
                    p.frame
                } else if is_pred {
                    lerp_rgb(p.accent, (255, 255, 255), pulse * 0.25)
                } else {
                    self.act_col(0.4 + 0.6 * ps.p[o])
                };
                surf.set_glyph(lay.bar_x + k, y, ch, Some(fc(colr)), at);
            }
            let tx = lay.bar_x + lay.bar_w + 1;
            if show > 0.05 && ps.p[o] >= 0.01 {
                let pct = format!("{:>3.0}%", ps.p[o] * show * 100.0);
                surf.draw_text(
                    tx,
                    y,
                    &pct,
                    Some(fc(if is_pred { p.accent } else { p.frame })),
                    None,
                    if is_pred { ATTR_BOLD } else { ATTR_DIM },
                );
            }
            if is_pred {
                surf.set_glyph(tx + 5, y, '◀', Some(fc(p.accent)), ATTR_BOLD);
            }
            if is_tgt && o != ps.pred {
                surf.set_glyph(tx + 5, y, '✓', Some(fc(p.grad)), ATTR_BOLD);
            }
        }

        // HUD.
        if lay.hud {
            let w = cols as i32;
            surf.draw_text(
                1,
                0,
                "◆ NEURAL NETWORK",
                Some(fc(p.accent)),
                None,
                ATTR_BOLD,
            );
            let stage = if ph.back > 0.0 {
                "BACKPROPAGATION"
            } else {
                "FORWARD PASS"
            };
            surf.draw_text(19, 0, "│", Some(fc(p.frame)), None, ATTR_DIM);
            surf.draw_text(
                21,
                0,
                stage,
                Some(fc(if ph.back > 0.0 { p.grad } else { p.text })),
                None,
                ATTR_BOLD,
            );
            let info = format!("sample #{} · 35→10→8→10 · ReLU", idx + 1);
            let ix = w - info.chars().count() as i32 - 1;
            if ix > 23 + stage.len() as i32 {
                surf.draw_text(ix, 0, &info, Some(fc(p.frame)), None, ATTR_NORMAL);
            }
            for x in 0..w {
                surf.set_glyph(x, 1, '─', Some(fc(p.frame)), ATTR_DIM);
            }
            let roomy = lay.lx[1] - lay.lx[0] >= 12;
            let labels = [
                (lay.gx - 1, "INPUT 5×7"),
                (lay.lx[0] - 3, if roomy { "HIDDEN 10" } else { "H₁ 10" }),
                (lay.lx[1] - 3, if roomy { "HIDDEN 8" } else { "H₂ 8" }),
                (lay.lx[2] - 1, "SOFTMAX"),
            ];
            for (k, (x, s)) in labels.iter().enumerate() {
                let on = match k {
                    0 => ph.input < 1.0 || ph.back > 0.67,
                    _ => {
                        ph.fwd[k - 1] > 0.0 && ph.fwd[k - 1] < 1.0
                            || back_l(k - 1) > 0.0 && back_l(k - 1) < 1.0
                    }
                };
                let (c, at) = if on {
                    (p.accent, ATTR_BOLD)
                } else {
                    (p.frame, ATTR_NORMAL)
                };
                surf.draw_text(*x, 2, s, Some(fc(c)), None, at);
            }
            // Legend + status.
            let by = rows as i32 - 2;
            for x in 0..w {
                surf.set_glyph(x, by, '─', Some(fc(p.frame)), ATTR_DIM);
            }
            let status = if ph.input < 1.0 {
                format!(
                    "load input · digit {} with {} flipped pixels",
                    ps.target, ps.flips
                )
            } else if ph.fwd[0] < 1.0 {
                "layer 1 · z = W₁·x + b₁ → ReLU".to_string()
            } else if ph.fwd[1] < 1.0 {
                "layer 2 · z = W₂·h₁ + b₂ → ReLU".to_string()
            } else if ph.fwd[2] < 1.0 {
                "output · z = W₃·h₂ + b₃ → softmax".to_string()
            } else if ph.back <= 0.0 {
                let verdict = if ps.pred == ps.target { "✓" } else { "✗" };
                format!(
                    "predict {} · {:.0}% confidence · target {} {}",
                    ps.pred,
                    ps.p[ps.pred] * 100.0,
                    ps.target,
                    verdict
                )
            } else {
                format!("backprop · loss −ln p = {:.3} · ∂L/∂W flows back", ps.loss)
            };
            surf.draw_text(1, rows as i32 - 1, "▸", Some(fc(p.accent)), None, ATTR_BOLD);
            let legend = cols >= 76;
            let room = cols.saturating_sub(if legend { 30 } else { 4 });
            let s: String = status.chars().take(room).collect();
            surf.draw_text(3, rows as i32 - 1, &s, Some(fc(p.text)), None, ATTR_NORMAL);
            if legend {
                let lx = w - 26;
                surf.draw_text(lx, rows as i32 - 1, "⠶", Some(fc(p.pos)), None, ATTR_BOLD);
                surf.draw_text(
                    lx + 2,
                    rows as i32 - 1,
                    "w>0",
                    Some(fc(p.frame)),
                    None,
                    ATTR_NORMAL,
                );
                surf.draw_text(
                    lx + 7,
                    rows as i32 - 1,
                    "⠶",
                    Some(fc(p.neg)),
                    None,
                    ATTR_BOLD,
                );
                surf.draw_text(
                    lx + 9,
                    rows as i32 - 1,
                    "w<0",
                    Some(fc(p.frame)),
                    None,
                    ATTR_NORMAL,
                );
                surf.draw_text(
                    lx + 14,
                    rows as i32 - 1,
                    "•",
                    Some(fc(p.grad)),
                    None,
                    ATTR_BOLD,
                );
                surf.draw_text(
                    lx + 16,
                    rows as i32 - 1,
                    "gradient",
                    Some(fc(p.frame)),
                    None,
                    ATTR_NORMAL,
                );
            }
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(NeuralAnim::new(palette)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trained_net_reads_clean_digits() {
        let net = trained();
        for d in 0..10 {
            let ps = net.forward(&glyph_pixels(d), d);
            assert_eq!(ps.pred, d, "digit {d} misread");
        }
    }

    #[test]
    fn cycle_covers_phases() {
        let ph = phase(CYCLE - 0.01);
        assert!(ph.back >= 1.0 && ph.fade < 0.5);
        let ph = phase(0.0);
        assert!(ph.input == 0.0 && ph.fwd[0] == 0.0);
    }
}
