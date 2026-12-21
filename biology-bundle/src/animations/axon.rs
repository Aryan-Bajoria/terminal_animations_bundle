//! Action potential & saltatory conduction: a shaded neuron with branching dendrites fires spikes
//! down a myelinated axon. Each pulse lights the nodes of Ranvier one after another, leaping the
//! sheaths in faint arcs while Na⁺ rushes in and K⁺ leaks out, leaving a violet refractory tail.
//! The terminal boutons flash and release vesicles across the cleft, and a live Braille trace plots
//! the membrane voltage at a probe node.

use anim_core::{
    braille_char, build_oklab_lut, hash2d, lerp_rgb, scale_rgb, smoothstep, value_noise2d,
    AirflowOpts, AnimCell, AnimError, Animation, AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM,
    ATTR_NORMAL, BRAILLE_BIT, TICK_PERIOD,
};

pub const META: AnimationMeta = AnimationMeta {
    slug: "axon",
    title: "Saltatory Conduction",
    description: "A neuron fires spikes down a myelinated axon: depolarization leaps node to node in faint arcs as Na⁺ floods in and K⁺ leaks out, a refractory tail fades behind each pulse, the terminal boutons burst vesicles across the cleft, and a live Braille trace plots the membrane voltage.",
    modality: "ANSI Character Art + 2×4 Braille Voltage Trace",
    bundle: "biology",
    palettes: &["neuron", "gcamp", "thermal"],
    palette_swatches: &[
        [(255, 222, 96), (96, 168, 236), (150, 110, 232)],
        [(170, 255, 150), (50, 170, 110), (60, 150, 200)],
        [(255, 236, 170), (240, 110, 40), (110, 40, 90)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

/// Seconds for the pulse to leap one internode.
const DT_NODE: f64 = 0.15;
/// Delay between the soma spike and the hillock (node 0) firing.
const HILLOCK_DELAY: f64 = 0.04;
/// Length of one firing epoch; each holds one spike or a short burst.
const EPOCH: f64 = 1.25;
/// Seconds of history on the voltage trace.
const TRACE_SECS: f64 = 4.5;
const REST_MV: f64 = -70.0;
const V_MIN: f64 = -90.0;
const V_MAX: f64 = 50.0;

struct Pal {
    dendrite: [Rgb; 3],
    soma: [Rgb; 3],
    nucleus: Rgb,
    myelin: Rgb,
    /// Voltage LUT stops: hyperpolarized → rest → threshold → peak.
    volt: [Rgb; 5],
    refractory: Rgb,
    na: Rgb,
    k: Rgb,
    vesicle: Rgb,
    text: Rgb,
    dim: Rgb,
}

fn palette(name: &str) -> Pal {
    match name {
        "gcamp" => Pal {
            dendrite: [(20, 60, 40), (50, 150, 96), (140, 230, 160)],
            soma: [(20, 60, 40), (50, 170, 110), (190, 255, 190)],
            nucleus: (30, 90, 70),
            myelin: (150, 176, 160),
            volt: [
                (40, 90, 150),
                (40, 130, 90),
                (80, 210, 120),
                (170, 255, 150),
                (240, 255, 230),
            ],
            refractory: (60, 150, 200),
            na: (255, 210, 90),
            k: (230, 110, 220),
            vesicle: (200, 255, 200),
            text: (196, 236, 204),
            dim: (80, 120, 96),
        },
        "thermal" => Pal {
            dendrite: [(60, 20, 50), (150, 60, 70), (230, 140, 90)],
            soma: [(60, 20, 50), (180, 70, 60), (255, 190, 120)],
            nucleus: (110, 40, 90),
            myelin: (150, 140, 150),
            volt: [
                (70, 30, 120),
                (110, 40, 90),
                (220, 80, 40),
                (255, 170, 60),
                (255, 246, 200),
            ],
            refractory: (110, 60, 190),
            na: (255, 230, 120),
            k: (120, 200, 255),
            vesicle: (255, 220, 160),
            text: (240, 210, 190),
            dim: (130, 90, 100),
        },
        _ => Pal {
            dendrite: [(40, 60, 110), (96, 168, 236), (190, 220, 255)],
            soma: [(50, 50, 110), (110, 130, 230), (210, 220, 255)],
            nucleus: (90, 70, 160),
            myelin: (220, 206, 170),
            volt: [
                (120, 90, 220),
                (60, 140, 180),
                (120, 220, 200),
                (255, 222, 96),
                (255, 252, 236),
            ],
            refractory: (150, 110, 232),
            na: (255, 200, 70),
            k: (210, 120, 255),
            vesicle: (180, 240, 255),
            text: (206, 214, 236),
            dim: (100, 110, 140),
        },
    }
}

/// Membrane potential above rest (mV) `tau` seconds after a spike reaches a point.
fn ap_shape(tau: f64) -> f64 {
    if tau < -0.08 || tau > 1.2 {
        0.0
    } else if tau < 0.0 {
        let u = (tau + 0.08) / 0.08;
        15.0 * u * u
    } else if tau < 0.05 {
        15.0 + 95.0 * smoothstep(0.0, 0.05, tau)
    } else if tau < 0.16 {
        110.0 - 122.0 * smoothstep(0.05, 0.16, tau)
    } else {
        -12.0 * (-(tau - 0.16) / 0.2).exp()
    }
}

/// Spike times (seconds) of one firing epoch: a single spike, a doublet, or silence.
fn epoch_spikes(e: i64, out: &mut Vec<f64>) {
    let ei = e as i32;
    let base = e as f64 * EPOCH;
    let roll = hash2d(ei, 7, 0x51);
    if roll < 0.08 {
        return;
    }
    let t1 = base + 0.1 + 0.9 * hash2d(ei, 1, 0x52);
    out.push(t1);
    if roll > 0.66 {
        out.push(t1 + 0.28 + 0.16 * hash2d(ei, 2, 0x53));
    }
}

/// Braille scratch canvas in cell coordinates (2×4 dots per cell).
struct Canvas {
    w: usize,
    h: usize,
    mask: Vec<u8>,
    val: Vec<f32>,
}

impl Canvas {
    fn new() -> Self {
        Self {
            w: 0,
            h: 0,
            mask: Vec::new(),
            val: Vec::new(),
        }
    }

    fn reset(&mut self, w: usize, h: usize) {
        self.w = w;
        self.h = h;
        self.mask.clear();
        self.mask.resize(w * h, 0);
        self.val.clear();
        self.val.resize(w * h, f32::NEG_INFINITY);
    }

    fn dot(&mut self, x: f64, y: f64, v: f64) {
        if !(x.is_finite() && y.is_finite()) || x < 0.0 || y < 0.0 {
            return;
        }
        let (sx, sy) = ((x * 2.0) as usize, (y * 4.0) as usize);
        let (cx, cy) = (sx / 2, sy / 4);
        if cx >= self.w || cy >= self.h {
            return;
        }
        let i = cy * self.w + cx;
        self.mask[i] |= BRAILLE_BIT[sy % 4][sx % 2];
        self.val[i] = self.val[i].max(v as f32);
    }

    fn seg(&mut self, a: (f64, f64), b: (f64, f64), va: f64, vb: f64) {
        let n = ((b.0 - a.0).abs() * 2.0)
            .max((b.1 - a.1).abs() * 4.0)
            .ceil()
            .clamp(1.0, 4000.0) as usize;
        for i in 0..=n {
            let u = i as f64 / n as f64;
            self.dot(
                a.0 + (b.0 - a.0) * u,
                a.1 + (b.1 - a.1) * u,
                va + (vb - va) * u,
            );
        }
    }

    fn blit(&self, surf: &mut Surface, mut style: impl FnMut(f64) -> (Rgb, u8)) {
        for (i, &m) in self.mask.iter().enumerate() {
            if m == 0 {
                continue;
            }
            let (fg, attrs) = style(self.val[i] as f64);
            surf.set_glyph(
                (i % self.w) as i32,
                (i / self.w) as i32,
                braille_char(m),
                Some(fg),
                attrs,
            );
        }
    }
}

struct Trace {
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
}

struct Layout {
    cols: usize,
    rows: usize,
    hud: bool,
    ay: i32,
    soma: (f64, f64, f64, f64),
    hillock_x: i32,
    axon_end: i32,
    /// Node of Ranvier start columns (node 0 is the initial segment).
    nodes: Vec<(i32, i32)>,
    /// Sheath spans `[a, b]` between consecutive nodes.
    sheaths: Vec<(i32, i32)>,
    probe: usize,
    boutons: Vec<(i32, i32)>,
    post_x: i32,
    dendrites: Vec<Vec<(f64, f64)>>,
    trace: Option<Trace>,
    static_cells: Vec<AnimCell>,
}

impl Layout {
    fn node_mid(&self, n: usize) -> f64 {
        self.nodes
            .get(n)
            .map_or(0.0, |&(a, b)| (a + b) as f64 / 2.0 + 0.5)
    }
}

fn lut_at(lut: &[Rgb], f: f64) -> Rgb {
    let max = lut.len() - 1;
    lut[((f.clamp(0.0, 1.0) * max as f64) as usize).min(max)]
}

fn put_str(surf: &mut Surface, x: i32, y: i32, s: &str, fg: Rgb, attrs: u8) {
    for (i, ch) in (0i32..).zip(s.chars()) {
        if ch != ' ' {
            surf.set_glyph(x + i, y, ch, Some(fg), attrs);
        }
    }
}

fn build_layout(cols: usize, rows: usize, pal: &Pal, dend_lut: &[Rgb]) -> Layout {
    let (c, r) = (cols as i32, rows as i32);
    let hud = r >= 16 && c >= 50;
    let (band_top, band_bot, trace) = if r >= 16 {
        let th = ((r as f64 * 0.38) as i32).clamp(5, 18);
        let band_bot = r - th - 2;
        let tr = Trace {
            x0: 7,
            y0: band_bot + 2,
            w: (c - 9).max(4),
            h: th - 1,
        };
        (1, band_bot, Some(tr))
    } else if r >= 9 {
        let band_bot = (r as f64 * 0.6) as i32;
        let tr = Trace {
            x0: 1,
            y0: band_bot + 1,
            w: (c - 2).max(4),
            h: r - band_bot - 1,
        };
        (0, band_bot, Some(tr))
    } else {
        (0, r - 1, None)
    };
    let band_h = band_bot - band_top + 1;
    let ay = band_top + band_h / 2;
    let ry = ((band_h as f64) / 4.5).clamp(1.0, 5.0);
    let rx = (ry * 2.1).max(2.5);
    let reach = ((c as f64) / 11.0).clamp(3.0, 18.0);
    let scx = 1.0 + reach + rx;
    let scy = ay as f64 + 0.5;
    let hillock_x = (scx + rx + 3.0) as i32;

    // Terminal and post-synaptic membrane on the right.
    let term_w = if c >= 60 { 10 } else { 6 };
    let axon_end = c - term_w;
    let post_x = c - 2;

    // Nodes and sheaths.
    let sheath = ((c as f64) / 11.0).clamp(4.0, 12.0) as i32;
    let mut nodes = vec![(hillock_x, hillock_x + 2)];
    let mut sheaths = Vec::new();
    let mut x = hillock_x + 3;
    while x + sheath + 2 <= axon_end {
        sheaths.push((x, x + sheath - 1));
        nodes.push((x + sheath, x + sheath + 1));
        x += sheath + 2;
    }
    let probe = (nodes.len() / 2).max(1).min(nodes.len().saturating_sub(1));

    let spread = ((band_h as f64) / 4.0).clamp(1.0, 4.0) as i32;
    let bx = axon_end + term_w / 2 - 1;
    let boutons = if band_h >= 7 {
        vec![(bx, ay - spread), (bx + 1, ay), (bx, ay + spread)]
    } else {
        vec![(bx + 1, ay)]
    };

    // Dendritic arbor: seeded branching from the soma's left half.
    let mut rng_state = 0x000D_E7D8_17E5_u64 ^ ((cols as u64) << 20) ^ rows as u64;
    let mut rnd = || {
        rng_state ^= rng_state << 13;
        rng_state ^= rng_state >> 7;
        rng_state ^= rng_state << 17;
        (rng_state >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut dendrites: Vec<Vec<(f64, f64)>> = Vec::new();
    let roots = [100.0f64, 140.0, 180.0, 220.0, 260.0];
    let y_lo = band_top as f64 + 0.3;
    let y_hi = band_bot as f64 + 0.7;
    for &deg in &roots {
        let a0 = (deg + (rnd() - 0.5) * 20.0).to_radians();
        let start = (scx + a0.cos() * rx * 0.95, scy - a0.sin() * ry * 0.95);
        let len0 = reach * (0.55 + 0.2 * rnd());
        // Each root forks twice; store every leaf-to-soma path.
        let mut stack = vec![(vec![start], a0, len0, 0u8)];
        while let Some((path, ang, len, depth)) = stack.pop() {
            let last = *path.last().unwrap_or(&start);
            let wob = ang + (rnd() - 0.5) * 0.3;
            let mid = (
                last.0 + wob.cos() * len * 0.5,
                (last.1 - wob.sin() * len * 0.5 * 0.5).clamp(y_lo, y_hi),
            );
            let end = (
                (last.0 + ang.cos() * len).max(0.3),
                (last.1 - ang.sin() * len * 0.5).clamp(y_lo, y_hi),
            );
            let mut p = path.clone();
            p.push(mid);
            p.push(end);
            if depth < 2 && len > 1.5 {
                let spread_a = 0.45 + 0.25 * rnd();
                stack.push((p.clone(), ang + spread_a, len * 0.62, depth + 1));
                stack.push((p, ang - spread_a, len * 0.62, depth + 1));
            } else {
                // Stored tip-first so pulses travel toward the soma.
                p.reverse();
                dendrites.push(p);
            }
        }
    }

    // Static layer: dendrites, terminal branches and the post-synaptic membrane.
    let mut s = Surface::new(cols, rows);
    let mut cv = Canvas::new();
    cv.reset(cols, rows);
    for path in &dendrites {
        let n = path.len().max(2) as f64;
        for (i, w) in path.windows(2).enumerate() {
            // Thicker (brighter) toward the soma.
            let v0 = i as f64 / n;
            let v1 = (i + 1) as f64 / n;
            cv.seg(w[0], w[1], v0, v1);
        }
    }
    let ayc = ay as f64 + 0.5;
    for &(bxp, byp) in &boutons {
        cv.seg(
            (axon_end as f64 + 0.5, ayc),
            (bxp as f64 - 0.2, byp as f64 + 0.5),
            0.6,
            0.6,
        );
    }
    cv.blit(&mut s, |v| {
        let attrs = if v > 0.66 { ATTR_NORMAL } else { ATTR_DIM };
        (lut_at(dend_lut, 0.25 + 0.6 * v), attrs)
    });
    if !boutons.is_empty() && post_x > axon_end + 3 {
        let top = boutons.iter().map(|b| b.1).min().unwrap_or(ay) - 1;
        let bot = boutons.iter().map(|b| b.1).max().unwrap_or(ay) + 1;
        for y in top..=bot {
            s.set_glyph(
                post_x,
                y,
                '▐',
                Some(scale_rgb(pal.dendrite[1], 0.8)),
                ATTR_NORMAL,
            );
            s.set_glyph(
                post_x + 1,
                y,
                '█',
                Some(scale_rgb(pal.dendrite[0], 1.2)),
                ATTR_DIM,
            );
        }
    }

    Layout {
        cols,
        rows,
        hud,
        ay,
        soma: (scx, scy, rx, ry),
        hillock_x,
        axon_end,
        nodes,
        sheaths,
        probe,
        boutons,
        post_x,
        dendrites,
        trace,
        static_cells: s.cells,
    }
}

struct AxonAnim {
    pal: Pal,
    volt_lut: Vec<Rgb>,
    soma_lut: Vec<Rgb>,
    dend_lut: Vec<Rgb>,
    layout: Option<Layout>,
    spikes: Vec<f64>,
    canvas: Canvas,
}

impl AxonAnim {
    fn new(name: &str) -> Self {
        let pal = palette(name);
        Self {
            volt_lut: build_oklab_lut(&pal.volt, 64),
            soma_lut: build_oklab_lut(&pal.soma, 32),
            dend_lut: build_oklab_lut(&pal.dendrite, 32),
            pal,
            layout: None,
            spikes: Vec::new(),
            canvas: Canvas::new(),
        }
    }

    /// Voltage colour for a potential in mV.
    fn volt_rgb(&self, mv: f64) -> Rgb {
        lut_at(&self.volt_lut, (mv - V_MIN) / (V_MAX - V_MIN))
    }

    /// Potential above rest at node `n` (fractional for points between nodes).
    fn dv_at(&self, tn: f64, delay: f64) -> f64 {
        self.spikes
            .iter()
            .map(|&s| ap_shape(tn - s - delay))
            .sum::<f64>()
            .clamp(-20.0, 116.0)
    }

    fn node_delay(n: usize) -> f64 {
        HILLOCK_DELAY + n as f64 * DT_NODE
    }

    /// Seconds since the most recent spike reached `delay`, if within `window`.
    fn since(&self, tn: f64, delay: f64, window: f64) -> Option<f64> {
        self.spikes
            .iter()
            .map(|&s| tn - s - delay)
            .filter(|&d| d >= 0.0 && d <= window)
            .min_by(|a, b| a.total_cmp(b))
    }

    fn draw_soma(&self, surf: &mut Surface, l: &Layout, tn: f64) {
        let (cx, cy, rx, ry) = l.soma;
        let spike = (self.dv_at(tn, 0.0) / 110.0).clamp(0.0, 1.0);
        let hum = 0.08 * value_noise2d(tn * 1.7, 3.1, 11);
        let x0 = (cx - rx - 1.0).floor() as i32;
        let x1 = (cx + rx + 1.0).ceil() as i32;
        let y0 = (cy - ry - 1.0).floor() as i32;
        let y1 = (cy + ry + 1.0).ceil() as i32;
        let hot = self.volt_rgb(40.0);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let nx = (x as f64 + 0.5 - cx) / rx;
                let ny = (y as f64 + 0.5 - cy) / ry;
                let d2 = nx * nx + ny * ny;
                if d2 > 1.0 {
                    continue;
                }
                let nz = (1.0 - d2).max(0.0).sqrt();
                let lam = (0.75 * nz - 0.3 * nx - 0.35 * ny + hum).clamp(0.0, 1.0);
                let mut fg = lut_at(&self.soma_lut, 0.2 + 0.75 * lam);
                fg = lerp_rgb(fg, hot, spike * (0.35 + 0.5 * nz));
                // Nucleus with a bright nucleolus.
                let ux = (x as f64 + 0.5 - (cx - rx * 0.12)) / (rx * 0.42);
                let uy = (y as f64 + 0.5 - cy) / (ry * 0.5).max(0.6);
                let nd = ux * ux + uy * uy;
                let (ch, attrs) = if nd <= 1.0 {
                    fg = lerp_rgb(self.pal.nucleus, fg, 0.25);
                    if nd < 0.08 {
                        fg = lerp_rgb(self.pal.soma[2], hot, spike);
                        ('●', ATTR_BOLD)
                    } else {
                        ('▒', ATTR_NORMAL)
                    }
                } else if d2 > 0.78 {
                    ('▓', if lam < 0.35 { ATTR_DIM } else { ATTR_NORMAL })
                } else if lam > 0.7 {
                    ('█', ATTR_BOLD)
                } else {
                    ('█', ATTR_NORMAL)
                };
                surf.set_glyph(x, y, ch, Some(fg), attrs);
            }
        }
        // Axon hillock: a tapering cone into the initial segment.
        let hx0 = (cx + rx * 0.85) as i32;
        let dv0 = self.dv_at(tn, HILLOCK_DELAY * 0.5);
        let fg_h = self.volt_rgb(REST_MV + dv0);
        for x in hx0..l.hillock_x {
            let u = (x - hx0) as f64 / (l.hillock_x - hx0).max(1) as f64;
            let hh = ry * 0.55 * (1.0 - u) + 0.2;
            for y in (l.ay - 3)..=(l.ay + 3) {
                let dy = (y as f64 + 0.5 - cy).abs();
                if dy <= hh {
                    let ch = if hh - dy < 0.5 { '▒' } else { '█' };
                    let fg = lerp_rgb(lut_at(&self.soma_lut, 0.55), fg_h, 0.5 + 0.5 * u);
                    surf.set_glyph(x, y, ch, Some(fg), ATTR_NORMAL);
                }
            }
        }
    }

    fn draw_axon(&mut self, surf: &mut Surface, l: &Layout, tn: f64) {
        let ay = l.ay;
        let rest = self.volt_rgb(REST_MV);
        // Sheaths with the passive glow of the leaping current and a refractory tint.
        for (i, &(a, b)) in l.sheaths.iter().enumerate() {
            let d_in = Self::node_delay(i);
            let len = (b - a).max(1) as f64;
            let since = self.since(tn, d_in, 0.9);
            let myelin = self.pal.myelin;
            for x in a..=b {
                let q = (x - a) as f64 / len;
                let (mut fg, mut attrs, mut ch) = (scale_rgb(myelin, 0.7), ATTR_NORMAL, '═');
                if let Some(s) = since {
                    let p = s / DT_NODE;
                    if p < 1.4 {
                        let head = (1.0 - ((q - p) * 3.0).abs()).clamp(0.0, 1.0);
                        let lit = if q <= p { 0.35 + 0.65 * head } else { 0.0 };
                        fg = lerp_rgb(fg, self.volt_rgb(30.0), lit);
                        if head > 0.6 {
                            attrs = ATTR_BOLD;
                            ch = '━';
                        }
                    } else {
                        let tail = 1.0 - smoothstep(0.15, 0.9, s);
                        fg = lerp_rgb(fg, self.pal.refractory, 0.6 * tail);
                    }
                }
                surf.set_glyph(x, ay, ch, Some(fg), attrs);
                let edge = if x == a {
                    ('╭', '╰')
                } else if x == b {
                    ('╮', '╯')
                } else {
                    ('─', '─')
                };
                surf.set_glyph(x, ay - 1, edge.0, Some(myelin), ATTR_NORMAL);
                surf.set_glyph(x, ay + 1, edge.1, Some(scale_rgb(myelin, 0.6)), ATTR_DIM);
            }
            surf.set_glyph(a, ay, '┥', Some(myelin), ATTR_NORMAL);
            surf.set_glyph(b, ay, '┝', Some(myelin), ATTR_NORMAL);
        }
        // Unmyelinated tail into the terminal.
        let tail_x0 = l.nodes.last().map_or(l.hillock_x, |n| n.1 + 1);
        let last_delay = Self::node_delay(l.nodes.len().saturating_sub(1));
        for x in tail_x0..=l.axon_end {
            let u = (x - tail_x0) as f64 * 0.03;
            let dv = self.dv_at(tn, last_delay + u);
            let fg = self.volt_rgb(REST_MV + dv);
            let attrs = if dv > 60.0 { ATTR_BOLD } else { ATTR_NORMAL };
            surf.set_glyph(x, ay, '━', Some(fg), attrs);
        }
        // Nodes of Ranvier: exposed membrane that regenerates the spike.
        for (n, &(a, b)) in l.nodes.iter().enumerate() {
            let delay = Self::node_delay(n);
            let dv = self.dv_at(tn, delay);
            let mv = REST_MV + dv;
            let mut fg = self.volt_rgb(mv);
            if dv < -1.0 {
                fg = lerp_rgb(rest, self.pal.refractory, (-dv / 12.0).clamp(0.0, 1.0));
            }
            let attrs = if dv > 55.0 {
                ATTR_BOLD
            } else if dv.abs() < 2.0 {
                ATTR_DIM
            } else {
                ATTR_NORMAL
            };
            for x in a..=b {
                surf.set_glyph(x, ay, '━', Some(fg), attrs);
                let chan = if dv > 20.0 {
                    ('┃', '┃')
                } else {
                    ('╻', '╹')
                };
                surf.set_glyph(x, ay - 1, chan.0, Some(scale_rgb(fg, 0.85)), attrs);
                surf.set_glyph(x, ay + 1, chan.1, Some(scale_rgb(fg, 0.7)), attrs);
            }
            if dv > 60.0 {
                surf.set_glyph(a - 1, ay, '╸', Some(fg), ATTR_NORMAL);
                surf.set_glyph(b + 1, ay, '╺', Some(fg), ATTR_NORMAL);
            }
        }

        // Ions at active nodes and faint saltatory arcs over the sheaths.
        let rows = l.rows;
        self.canvas.reset(l.cols, rows);
        let ayc = ay as f64 + 0.5;
        for n in 0..l.nodes.len() {
            let delay = Self::node_delay(n);
            let (a, _) = l.nodes[n];
            for &s in &self.spikes {
                let tau = tn - s - delay;
                // Arc from this node to the next one.
                if n + 1 < l.nodes.len() && (0.0..0.55).contains(&tau) {
                    let x_from = l.node_mid(n);
                    let x_to = l.node_mid(n + 1);
                    let prog = (tau / DT_NODE).min(1.0);
                    let fade = 1.0 - smoothstep(DT_NODE, 0.55, tau);
                    let hgt = 1.6 + 0.04 * (x_to - x_from);
                    let steps = ((x_to - x_from) * 3.0).max(4.0) as usize;
                    for i in 0..=steps {
                        let u = i as f64 / steps as f64;
                        if u > prog {
                            break;
                        }
                        let x = x_from + (x_to - x_from) * u;
                        let y = ayc - 1.3 - hgt * (std::f64::consts::PI * u).sin();
                        let head = (1.0 - (prog - u) * 4.0).clamp(0.0, 1.0);
                        self.canvas.dot(x, y, fade * (0.35 + 0.65 * head));
                    }
                }
                // Na⁺ rushing in during the upstroke, K⁺ leaking out on the way down.
                if (-0.06..0.45).contains(&tau) {
                    for i in 0..4 {
                        let side = if i % 2 == 0 { -1 } else { 1 };
                        let jit = hash2d(n as i32 * 7 + i, (s * 10.0) as i32, 0x10);
                        let x = a + (i / 2) + if jit > 0.7 { 1 } else { 0 } - 1 + (i % 2);
                        if tau < 0.07 {
                            let p = smoothstep(-0.06, 0.07, tau);
                            let dist = 1.0 + 2.6 * (1.0 - p);
                            let y = ay + side * dist.round() as i32;
                            let fg = lerp_rgb(self.pal.na, (255, 255, 255), 0.2 * p);
                            surf.set_glyph(x, y, '+', Some(fg), ATTR_BOLD);
                        }
                        if tau > 0.05 {
                            let p = smoothstep(0.05, 0.45, tau);
                            let dist = 1.0 + 3.0 * p;
                            let y = ay + side * dist.round() as i32;
                            let attrs = if p > 0.7 { ATTR_DIM } else { ATTR_NORMAL };
                            let fg = scale_rgb(self.pal.k, 1.0 - 0.5 * p);
                            surf.set_glyph(x + side, y, '+', Some(fg), attrs);
                        }
                    }
                }
            }
        }
        let arc = self.volt_rgb(20.0);
        let dimc = self.pal.dim;
        self.canvas.blit(surf, |v| {
            let fg = lerp_rgb(dimc, arc, v.clamp(0.0, 1.0));
            let attrs = if v > 0.8 { ATTR_NORMAL } else { ATTR_DIM };
            (fg, attrs)
        });

        // Extracellular Na⁺ drifting around the axon: the gradient the spikes spend.
        let x_lo = l.hillock_x as f64;
        let span = (l.axon_end - l.hillock_x).max(1) as f64;
        let band = (l.ay as f64).min(6.0);
        let count = ((span * band * 2.0) / 40.0) as i32;
        for i in 0..count {
            let hx = hash2d(i, 1, 0x61);
            let hy = hash2d(i, 2, 0x62);
            let side = if i % 2 == 0 { -1.0 } else { 1.0 };
            let dx = (value_noise2d(tn * 0.35, i as f64 * 1.7, 0x63) - 0.5) * 6.0;
            let dy = (value_noise2d(tn * 0.3, i as f64 * 2.3, 0x64) - 0.5) * 1.6;
            let x = (x_lo + hx * span + dx) as i32;
            let y = (ay as f64 + 0.5 + side * (2.6 + hy * (band - 2.4).max(0.5)) + dy) as i32;
            if (y - ay).abs() < 2 || x >= l.axon_end - 1 {
                continue;
            }
            if surf.get(x, y).is_some_and(|c| c.glyph == ' ') {
                let ch = if i % 3 == 0 { '+' } else { '·' };
                surf.set_glyph(x, y, ch, Some(scale_rgb(self.pal.na, 0.45)), ATTR_DIM);
            }
        }

        // Probe marker.
        if let Some(&(pa, _)) = l.nodes.get(l.probe) {
            if l.trace.is_some() {
                surf.set_glyph(pa, ay + 2, '▲', Some(self.pal.text), ATTR_BOLD);
                if l.hud {
                    put_str(surf, pa + 1, ay + 2, "probe", self.pal.dim, ATTR_DIM);
                }
            }
        }
    }

    fn draw_dendrite_inputs(&self, surf: &mut Surface, l: &Layout, tn: f64) {
        if l.dendrites.is_empty() {
            return;
        }
        // A stream of EPSPs racing toward the soma, plus a volley before every spike.
        let rate = 3.2;
        let k_now = (tn * rate).floor() as i64;
        let travel = 0.6;
        let mut events: Vec<(f64, usize)> = Vec::new();
        for k in (k_now - 3)..=k_now {
            let start = k as f64 / rate + 0.2 * hash2d(k as i32, 3, 0x44);
            let path = (hash2d(k as i32, 4, 0x45) * l.dendrites.len() as f64) as usize;
            events.push((start, path));
        }
        for (j, &s) in self.spikes.iter().enumerate() {
            for v in 0..3 {
                let start = s - travel - 0.05 * v as f64;
                let path = (hash2d((s * 100.0) as i32, j as i32 * 3 + v, 0x46)
                    * l.dendrites.len() as f64) as usize;
                events.push((start, path));
            }
        }
        for (start, pi) in events {
            let u = (tn - start) / travel;
            if !(0.0..1.0).contains(&u) {
                continue;
            }
            let path = &l.dendrites[pi.min(l.dendrites.len() - 1)];
            if path.len() < 2 {
                continue;
            }
            let pos = u * (path.len() - 1) as f64;
            let i = (pos.floor() as usize).min(path.len() - 2);
            let f = pos - i as f64;
            let (a, b) = (path[i], path[i + 1]);
            let (x, y) = (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
            let fg = lerp_rgb(self.pal.dendrite[2], self.volt_rgb(20.0), u);
            surf.set_glyph(x as i32, y as i32, '•', Some(fg), ATTR_BOLD);
            // Short fading wake.
            let pos2 = (pos - 0.6).max(0.0);
            let i2 = (pos2.floor() as usize).min(path.len() - 2);
            let f2 = pos2 - i2 as f64;
            let (a2, b2) = (path[i2], path[i2 + 1]);
            let (x2, y2) = (a2.0 + (b2.0 - a2.0) * f2, a2.1 + (b2.1 - a2.1) * f2);
            if (x2 as i32, y2 as i32) != (x as i32, y as i32) {
                surf.set_glyph(
                    x2 as i32,
                    y2 as i32,
                    '∙',
                    Some(scale_rgb(fg, 0.6)),
                    ATTR_DIM,
                );
            }
        }
    }

    fn draw_terminal(&self, surf: &mut Surface, l: &Layout, tn: f64) {
        let arrive = Self::node_delay(l.nodes.len().saturating_sub(1))
            + (l.axon_end - l.nodes.last().map_or(l.axon_end, |n| n.1)).max(0) as f64 * 0.03
            + 0.06;
        let since = self.since(tn, arrive, 1.6);
        let flash = since.map_or(0.0, |s| 1.0 - smoothstep(0.0, 0.5, s));
        for (bi, &(bx, by)) in l.boutons.iter().enumerate() {
            let base = lut_at(&self.dend_lut, 0.75);
            let fg = lerp_rgb(base, self.volt_rgb(45.0), flash);
            let attrs = if flash > 0.3 { ATTR_BOLD } else { ATTR_NORMAL };
            surf.set_glyph(bx - 1, by, '◖', Some(fg), attrs);
            surf.set_glyph(
                bx,
                by,
                '●',
                Some(lerp_rgb(self.pal.vesicle, fg, 0.4)),
                attrs,
            );
            surf.set_glyph(bx + 1, by, '◗', Some(fg), attrs);
            // Vesicles crossing the cleft.
            if let Some(s) = since {
                for v in 0..4 {
                    let delay = 0.08 * v as f64 + 0.05 * hash2d(bi as i32, v, 0x71);
                    let u = ((s - delay) / 0.9).clamp(0.0, 1.0);
                    if u <= 0.0 || u >= 1.0 {
                        continue;
                    }
                    let gap = (l.post_x - (bx + 2)) as f64;
                    let x = bx as f64 + 2.0 + gap * u;
                    let wob = (hash2d(bi as i32, v + 10, 0x72) - 0.5) * 2.0;
                    let y = by as f64 + 0.5 + wob * u * 1.2;
                    let ch = if u < 0.5 { '∘' } else { '·' };
                    let attrs = if u < 0.6 { ATTR_NORMAL } else { ATTR_DIM };
                    surf.set_glyph(x as i32, y as i32, ch, Some(self.pal.vesicle), attrs);
                }
                // Receptors light up on the post-synaptic side.
                let rec = smoothstep(0.55, 0.8, s) * (1.0 - smoothstep(1.0, 1.6, s));
                if rec > 0.05 {
                    let fg = lerp_rgb(self.pal.dendrite[1], self.pal.vesicle, rec);
                    surf.set_glyph(l.post_x, by, '▌', Some(fg), ATTR_BOLD);
                }
            } else {
                // Idle vesicle shimmer inside the bouton.
                let h = value_noise2d(tn * 2.0, bi as f64 * 4.0, 0x73);
                if h > 0.6 {
                    surf.set_glyph(bx, by, '∘', Some(self.pal.vesicle), ATTR_NORMAL);
                }
            }
        }
    }

    fn draw_trace(&self, surf: &mut Surface, l: &Layout, tn: f64) {
        let Some(tr) = &l.trace else {
            return;
        };
        if tr.h < 2 || tr.w < 4 {
            return;
        }
        let (x0, y0, w, h) = (tr.x0, tr.y0, tr.w, tr.h);
        let map_y = |mv: f64| -> f64 {
            let u = (mv - V_MIN) / (V_MAX - V_MIN);
            y0 as f64 + (1.0 - u.clamp(0.0, 1.0)) * (h as f64 - 0.01)
        };
        let dim = self.pal.dim;
        // Grid: rest, threshold and 0 mV.
        let grid = [
            (40.0, "+40", '┈'),
            (0.0, "  0", '┈'),
            (-55.0, "-55", '┈'),
            (REST_MV, "-70", '┄'),
        ];
        let mut used_rows: Vec<i32> = Vec::new();
        for &(mv, label, ch) in &grid {
            let y = map_y(mv) as i32;
            if used_rows.contains(&y) {
                continue;
            }
            used_rows.push(y);
            let attrs = if mv == REST_MV { ATTR_NORMAL } else { ATTR_DIM };
            for x in x0..(x0 + w) {
                if (x - x0) % 2 == 0 || mv == REST_MV {
                    surf.set_glyph(x, y, ch, Some(scale_rgb(dim, 0.8)), ATTR_DIM);
                }
            }
            if x0 >= 5 {
                put_str(surf, x0 - 5, y, label, dim, attrs);
                surf.set_glyph(x0 - 1, y, '┤', Some(dim), ATTR_DIM);
            }
        }
        if x0 >= 5 {
            for y in y0..(y0 + h) {
                if !used_rows.contains(&(y)) {
                    surf.set_glyph(x0 - 1, y, '│', Some(scale_rgb(dim, 0.7)), ATTR_DIM);
                }
            }
            put_str(surf, x0 - 5, y0 - 1, "mV", self.pal.text, ATTR_NORMAL);
        }

        // The trace itself.
        let delay = Self::node_delay(l.probe);
        let sub_w = (w * 2) as usize;
        let mut prev: Option<f64> = None;
        let mut mask = vec![0u8; (w * h) as usize];
        let mut peak = vec![f64::NEG_INFINITY; (w * h) as usize];
        for sx in 0..sub_w {
            let age = (sub_w - 1 - sx) as f64 / sub_w as f64 * TRACE_SECS;
            let tt = tn - age;
            let noise = (value_noise2d(tt * 9.0, 1.3, 0x5A) - 0.5) * 2.4;
            let mv = REST_MV + self.dv_at(tt, delay) + noise;
            let ys = (map_y(mv) - y0 as f64) * 4.0;
            let (lo, hi) = match prev {
                Some(p) => (p.min(ys), p.max(ys)),
                None => (ys, ys),
            };
            prev = Some(ys);
            let mut yy = lo.floor();
            while yy <= hi.floor() {
                let iy = yy as i32;
                if iy >= 0 && iy < h * 4 {
                    let cell = ((iy / 4) * w + (sx / 2) as i32) as usize;
                    mask[cell] |= BRAILLE_BIT[(iy % 4) as usize][sx % 2];
                    peak[cell] = peak[cell].max(mv);
                }
                yy += 1.0;
            }
        }
        for (i, &m) in mask.iter().enumerate() {
            if m == 0 {
                continue;
            }
            let mv = peak[i];
            let x = x0 + (i as i32 % w);
            let y = y0 + (i as i32 / w);
            let age = 1.0 - (i as i32 % w) as f64 / w as f64;
            let fg = scale_rgb(self.volt_rgb(mv), 1.0 - 0.35 * age);
            let attrs = if mv > -20.0 {
                ATTR_BOLD
            } else if age > 0.75 {
                ATTR_DIM
            } else {
                ATTR_NORMAL
            };
            surf.set_glyph(x, y, braille_char(m), Some(fg), attrs);
        }
        // Live readout at the right edge.
        let now_mv = REST_MV + self.dv_at(tn, delay);
        let cy = map_y(now_mv) as i32;
        surf.set_glyph(x0 + w, cy, '◂', Some(self.volt_rgb(now_mv)), ATTR_BOLD);
        if l.hud {
            let label = format!("Vm {:+4.0} mV", now_mv);
            let lx = x0 + w - label.chars().count() as i32;
            put_str(
                surf,
                lx,
                y0 - 1,
                &label,
                self.volt_rgb(now_mv.max(-40.0)),
                ATTR_BOLD,
            );
            put_str(
                surf,
                x0 + 2,
                y0 - 1,
                "membrane potential at probe node",
                dim,
                ATTR_DIM,
            );
            let axis_y = y0 + h;
            if axis_y < l.rows as i32 - 1 {
                put_str(surf, x0, axis_y, "◂ past", dim, ATTR_DIM);
                let tl = format!("{TRACE_SECS:.1} s window · now ▸");
                put_str(
                    surf,
                    x0 + w - tl.chars().count() as i32,
                    axis_y,
                    &tl,
                    dim,
                    ATTR_DIM,
                );
            }
        }
    }

    fn draw_hud(&self, surf: &mut Surface, l: &Layout, tn: f64) {
        if !l.hud {
            return;
        }
        put_str(surf, 1, 0, "ACTION POTENTIAL", self.pal.text, ATTR_BOLD);
        put_str(
            surf,
            18,
            0,
            "· saltatory conduction",
            self.pal.dim,
            ATTR_NORMAL,
        );
        let recent = self
            .spikes
            .iter()
            .filter(|&&s| s <= tn && s > tn - 4.0)
            .count();
        let rate = recent as f64 / 4.0;
        let stat = format!("firing {:.1} Hz · ~60 m/s", rate);
        let sx = l.cols as i32 - stat.chars().count() as i32 - 1;
        if sx > 42 {
            put_str(surf, sx, 0, &stat, self.pal.text, ATTR_NORMAL);
        }
        // Legend along the bottom row.
        let y = l.rows as i32 - 1;
        let mut x = 1;
        let items: [(&str, Rgb, &str); 4] = [
            ("+", self.pal.na, "Na⁺ in"),
            ("+", self.pal.k, "K⁺ out"),
            ("━", self.pal.refractory, "refractory"),
            ("◖●◗", self.pal.vesicle, "vesicles"),
        ];
        for (g, c, name) in items {
            let need = g.chars().count() as i32 + name.chars().count() as i32 + 4;
            if x + need >= l.cols as i32 {
                break;
            }
            put_str(surf, x, y, g, c, ATTR_BOLD);
            x += g.chars().count() as i32 + 1;
            put_str(surf, x, y, name, self.pal.dim, ATTR_NORMAL);
            x += name.chars().count() as i32 + 3;
        }
        // Labels in the neuron band.
        let (cx, cy, _, ry) = l.soma;
        let ly = (cy - ry - 1.5) as i32;
        if ly > 0 {
            put_str(surf, (cx - 2.0) as i32, ly, "soma", self.pal.dim, ATTR_DIM);
        }
        if let Some(&(a, _)) = l.sheaths.first() {
            put_str(surf, a, l.ay - 3, "myelin", self.pal.dim, ATTR_DIM);
        }
        if let Some(&(bx, by)) = l.boutons.first() {
            put_str(surf, bx - 3, by - 2, "synapse", self.pal.dim, ATTR_DIM);
        }
    }
}

impl Animation for AxonAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 20 || surf.rows < 3 {
            return;
        }
        if self
            .layout
            .as_ref()
            .is_none_or(|l| l.cols != surf.cols || l.rows != surf.rows)
        {
            self.layout = Some(build_layout(
                surf.cols,
                surf.rows,
                &self.pal,
                &self.dend_lut,
            ));
        }
        let Some(l) = self.layout.take() else {
            return;
        };
        let tn = if t.is_finite() {
            t.rem_euclid(TICK_PERIOD)
        } else {
            0.0
        } + 1.0;

        // Spikes that can still be visible anywhere (trace window included).
        self.spikes.clear();
        let e_now = (tn / EPOCH).floor() as i64;
        let back = (TRACE_SECS / EPOCH).ceil() as i64 + 2;
        for e in (e_now - back)..=(e_now + 1) {
            epoch_spikes(e, &mut self.spikes);
        }

        if surf.cells.len() == l.static_cells.len() {
            surf.cells.copy_from_slice(&l.static_cells);
        }
        self.draw_dendrite_inputs(surf, &l, tn);
        self.draw_soma(surf, &l, tn);
        self.draw_axon(surf, &l, tn);
        self.draw_terminal(surf, &l, tn);
        self.draw_trace(surf, &l, tn);
        self.draw_hud(surf, &l, tn);
        self.layout = Some(l);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(AxonAnim::new(palette)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_potential_shape() {
        assert_eq!(ap_shape(-1.0), 0.0);
        assert!((ap_shape(0.05) - 110.0).abs() < 1e-6);
        assert!(ap_shape(0.2) < 0.0, "hyperpolarization after the spike");
        assert!(ap_shape(1.19).abs() < 0.1);
    }

    #[test]
    fn layout_has_nodes_and_probe() {
        let pal = palette("neuron");
        let lut = build_oklab_lut(&pal.dendrite, 8);
        for &(c, r) in &[(80, 24), (120, 36), (40, 12), (20, 3)] {
            let l = build_layout(c, r, &pal, &lut);
            assert!(!l.nodes.is_empty());
            assert!(l.probe < l.nodes.len());
        }
    }
}
