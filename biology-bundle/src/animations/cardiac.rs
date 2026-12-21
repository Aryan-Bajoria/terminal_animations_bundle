//! Cardiac conduction loop: a stylised Braille heart with its conduction system (SA node,
//! internodal and Bachmann pathways, AV node, bundle of His, bundle branches and Purkinje
//! fibres) lighting up in sequence with physiological relative timing while the chambers
//! squeeze. Beside it a ladder diagram (SA / A / AV / V) and a scrolling Braille ECG share
//! one time axis, so every P, QRS and T lines up with the events that cause it. The rate
//! drifts with respiration and the occasional premature ventricular contraction cuts in.

use anim_core::{
    braille_char, hash2d, lerp_rgb, scale_rgb, smoothstep, AirflowOpts, AnimError, Animation,
    AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL, BRAILLE_BIT, TICK_PERIOD,
};
use std::f64::consts::TAU;

pub const META: AnimationMeta = AnimationMeta {
    slug: "cardiac",
    title: "Cardiac Conduction Loop",
    description: "A Braille heart fires its conduction system in sequence, SA node to atria, through the delaying AV node and down the His bundle, bundle branches and Purkinje fibres, as the chambers squeeze, while a ladder diagram and a scrolling ECG labelled P, QRS and T track each beat, its drifting rate and the occasional PVC.",
    modality: "2×4 Braille Traces + Box Drawing",
    bundle: "biology",
    palettes: &["anatomy", "monitor", "neon"],
    palette_swatches: &[
        [(226, 64, 72), (255, 214, 90), (120, 200, 255)],
        [(90, 255, 140), (255, 190, 70), (60, 120, 90)],
        [(255, 70, 200), (80, 240, 255), (180, 120, 255)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const SEED: i32 = 0x0ca2;
/// Physiological seconds per animation second (slow motion so the sequence is readable).
const SLOW: f64 = 0.32;
const BPM0: f64 = 70.0;
const BPM_A1: f64 = 8.0;
const BPM_P1: f64 = 23.0;
const BPM_A2: f64 = 3.0;
const BPM_P2: f64 = 4.5;

struct Pal {
    title: Rgb,
    label: Rgb,
    dim: Rgb,
    outline: Rgb,
    muscle: Rgb,
    muscle_hot: Rgb,
    repol: Rgb,
    path_idle: Rgb,
    sa: Rgb,
    atrial: Rgb,
    node: Rgb,
    vent: Rgb,
    hot: Rgb,
    pvc: Rgb,
    ecg: Rgb,
    grid: Rgb,
}

fn palette_spec(name: &str) -> Pal {
    match name {
        "monitor" => Pal {
            title: (140, 255, 170),
            label: (110, 200, 140),
            dim: (50, 100, 70),
            outline: (90, 200, 130),
            muscle: (40, 90, 60),
            muscle_hot: (150, 255, 170),
            repol: (80, 160, 200),
            path_idle: (50, 90, 70),
            sa: (255, 230, 120),
            atrial: (255, 190, 70),
            node: (120, 220, 255),
            vent: (90, 255, 140),
            hot: (240, 255, 240),
            pvc: (255, 90, 80),
            ecg: (90, 255, 140),
            grid: (30, 70, 45),
        },
        "neon" => Pal {
            title: (255, 140, 230),
            label: (200, 150, 230),
            dim: (90, 70, 120),
            outline: (180, 120, 255),
            muscle: (70, 40, 100),
            muscle_hot: (255, 110, 220),
            repol: (90, 160, 255),
            path_idle: (80, 60, 120),
            sa: (255, 240, 120),
            atrial: (255, 120, 200),
            node: (80, 240, 255),
            vent: (255, 70, 200),
            hot: (255, 255, 255),
            pvc: (255, 170, 40),
            ecg: (80, 240, 255),
            grid: (50, 40, 80),
        },
        _ => Pal {
            title: (255, 170, 170),
            label: (220, 170, 170),
            dim: (120, 90, 96),
            outline: (210, 90, 96),
            muscle: (100, 40, 50),
            muscle_hot: (255, 120, 110),
            repol: (120, 150, 230),
            path_idle: (110, 80, 70),
            sa: (255, 236, 120),
            atrial: (255, 190, 90),
            node: (120, 200, 255),
            vent: (226, 64, 72),
            hot: (255, 250, 230),
            pvc: (255, 120, 40),
            ecg: (255, 214, 90),
            grid: (70, 50, 56),
        },
    }
}

// ---------------------------------------------------------------- beat model

/// Heart rate (bpm) at physiological time `tp`: slow drift plus respiratory sinus arrhythmia.
fn bpm(tp: f64) -> f64 {
    BPM0 + BPM_A1 * (TAU * tp / BPM_P1).sin() + BPM_A2 * (TAU * tp / BPM_P2).sin()
}

/// Integral of bpm/60: beats elapsed since `tp = 0`.
fn phase(tp: f64) -> f64 {
    BPM0 / 60.0 * tp
        - BPM_A1 / 60.0 * BPM_P1 / TAU * (TAU * tp / BPM_P1).cos()
        - BPM_A2 / 60.0 * BPM_P2 / TAU * (TAU * tp / BPM_P2).cos()
}

fn raw_pvc(n: i64) -> bool {
    hash2d(n as i32, 5, SEED) < 0.11
}

/// A premature ventricular beat fires late in interval `n` (never two in a row).
fn pvc_in(n: i64) -> bool {
    raw_pvc(n) && !raw_pvc(n.wrapping_sub(1))
}

fn pvc_frac(n: i64) -> f64 {
    0.66 + 0.1 * hash2d(n as i32, 6, SEED)
}

#[derive(Clone, Copy)]
struct Beat {
    n: i64,
    /// ms since this beat's SA discharge.
    tau: f64,
    rr: f64,
    /// Sinus impulse blocked at the AV node (refractory after a PVC).
    blocked: bool,
    /// ms since a PVC in this interval, or in the previous one.
    pvc: Option<f64>,
}

fn beat_at(tp: f64) -> Beat {
    let ph = phase(tp);
    let nf = ph.floor();
    let n = nf as i64;
    let rr = 60_000.0 / bpm(tp).max(20.0);
    let tau = (ph - nf) * rr;
    let pvc = if pvc_in(n) && tau >= pvc_frac(n) * rr {
        Some(tau - pvc_frac(n) * rr)
    } else if pvc_in(n.wrapping_sub(1)) {
        Some(tau + (1.0 - pvc_frac(n.wrapping_sub(1))) * rr)
    } else {
        None
    };
    Beat {
        n,
        tau,
        rr,
        blocked: pvc_in(n.wrapping_sub(1)),
        pvc,
    }
}

#[inline]
fn gauss(x: f64, mu: f64, sigma: f64) -> f64 {
    let z = (x - mu) / sigma;
    (-0.5 * z * z).exp()
}

fn t_wave_at(rr: f64) -> f64 {
    300.0 + 0.12 * rr
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Wave {
    Base,
    P,
    T,
    Qrs,
    Pvc,
}

/// Lead-II style voltage and the wave that dominates it.
fn ecg(b: &Beat, tp: f64) -> (f64, Wave) {
    let tau = b.tau;
    let mut v = 0.16 * gauss(tau, 55.0, 22.0);
    let mut kind = if (10.0..110.0).contains(&tau) {
        Wave::P
    } else {
        Wave::Base
    };
    let tt = t_wave_at(b.rr);
    if !b.blocked {
        v += -0.1 * gauss(tau, 158.0, 7.0) + 1.0 * gauss(tau, 178.0, 9.0)
            - 0.22 * gauss(tau, 197.0, 8.0)
            + 0.28 * gauss(tau, tt, 42.0);
        if (145.0..215.0).contains(&tau) {
            kind = Wave::Qrs;
        } else if (tt - 90.0..tt + 90.0).contains(&tau) {
            kind = Wave::T;
        }
    }
    if let Some(tp_ms) = b.pvc {
        v += 1.1 * gauss(tp_ms, 60.0, 28.0)
            - 0.3 * gauss(tp_ms, 135.0, 25.0)
            - 0.4 * gauss(tp_ms, 330.0, 60.0);
        if tp_ms < 450.0 {
            kind = Wave::Pvc;
        }
    }
    v += 0.025 * (TAU * tp / 3.7).sin();
    (v, kind)
}

// ---------------------------------------------------------------- heart geometry

type P2 = (f64, f64);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Atrial,
    His,
    Branch,
    Purkinje,
}

struct PathDef {
    pts: &'static [P2],
    t0: f64,
    t1: f64,
    kind: Kind,
}

const SA_POS: P2 = (-7.0, 10.0);
const AV_POS: P2 = (0.5, 3.6);
const PVC_FOCUS: P2 = (8.5, -6.0);
const Y_AV: f64 = 3.0;

const PATHS: &[PathDef] = &[
    PathDef {
        pts: &[
            (-7.0, 10.0),
            (-3.0, 9.6),
            (2.0, 9.2),
            (6.0, 9.6),
            (10.5, 8.6),
        ],
        t0: 0.0,
        t1: 55.0,
        kind: Kind::Atrial,
    },
    PathDef {
        pts: &[(-7.0, 10.0), (-4.0, 8.0), (-1.5, 5.6), (0.5, 3.6)],
        t0: 0.0,
        t1: 40.0,
        kind: Kind::Atrial,
    },
    PathDef {
        pts: &[(-7.0, 10.0), (-6.5, 7.0), (-3.5, 5.0), (0.5, 3.6)],
        t0: 0.0,
        t1: 45.0,
        kind: Kind::Atrial,
    },
    PathDef {
        pts: &[
            (-7.0, 10.0),
            (-10.0, 7.5),
            (-9.0, 4.6),
            (-4.0, 3.9),
            (0.5, 3.6),
        ],
        t0: 0.0,
        t1: 50.0,
        kind: Kind::Atrial,
    },
    PathDef {
        pts: &[(0.5, 3.6), (0.5, 1.0)],
        t0: 140.0,
        t1: 150.0,
        kind: Kind::His,
    },
    PathDef {
        pts: &[(0.5, 1.0), (-0.8, -2.5), (-2.0, -7.0), (-2.2, -11.0)],
        t0: 150.0,
        t1: 175.0,
        kind: Kind::Branch,
    },
    PathDef {
        pts: &[(0.5, 1.0), (1.4, -0.8)],
        t0: 150.0,
        t1: 156.0,
        kind: Kind::Branch,
    },
    PathDef {
        pts: &[(1.4, -0.8), (4.5, -2.5), (7.5, -4.5)],
        t0: 156.0,
        t1: 172.0,
        kind: Kind::Branch,
    },
    PathDef {
        pts: &[(1.4, -0.8), (2.8, -5.0), (2.2, -10.5)],
        t0: 156.0,
        t1: 175.0,
        kind: Kind::Branch,
    },
    PathDef {
        pts: &[(-2.2, -11.0), (-0.8, -14.8)],
        t0: 175.0,
        t1: 185.0,
        kind: Kind::Purkinje,
    },
    PathDef {
        pts: &[(2.2, -10.5), (0.8, -14.8)],
        t0: 175.0,
        t1: 185.0,
        kind: Kind::Purkinje,
    },
    PathDef {
        pts: &[
            (-2.2, -11.0),
            (-5.0, -8.0),
            (-8.5, -4.5),
            (-11.0, -1.0),
            (-12.5, 1.8),
        ],
        t0: 175.0,
        t1: 205.0,
        kind: Kind::Purkinje,
    },
    PathDef {
        pts: &[
            (2.2, -10.5),
            (5.5, -7.5),
            (9.0, -4.0),
            (11.5, -1.0),
            (13.0, 1.8),
        ],
        t0: 175.0,
        t1: 205.0,
        kind: Kind::Purkinje,
    },
    PathDef {
        pts: &[(-5.0, -8.0), (-3.6, -5.6)],
        t0: 185.0,
        t1: 192.0,
        kind: Kind::Purkinje,
    },
    PathDef {
        pts: &[(-8.5, -4.5), (-6.4, -2.6)],
        t0: 194.0,
        t1: 200.0,
        kind: Kind::Purkinje,
    },
    PathDef {
        pts: &[(5.5, -7.5), (4.2, -5.0)],
        t0: 185.0,
        t1: 192.0,
        kind: Kind::Purkinje,
    },
    PathDef {
        pts: &[(9.0, -4.0), (6.8, -2.3)],
        t0: 194.0,
        t1: 200.0,
        kind: Kind::Purkinje,
    },
    PathDef {
        pts: &[(7.5, -4.5), (9.6, -6.6)],
        t0: 172.0,
        t1: 180.0,
        kind: Kind::Purkinje,
    },
];

const SEPTUM: &[P2] = &[
    (0.2, 5.0),
    (0.5, 3.0),
    (0.6, -2.0),
    (0.0, -9.0),
    (-0.5, -15.8),
];
const AORTA: &[P2] = &[
    (1.5, 6.6),
    (1.5, 13.0),
    (3.0, 15.0),
    (6.0, 15.6),
    (9.0, 14.6),
    (10.6, 12.8),
];
const SVC: &[P2] = &[(-7.0, 11.4), (-7.0, 16.0)];

fn heart_pt(th: f64) -> P2 {
    let s = th.sin();
    (
        16.0 * s * s * s,
        13.0 * th.cos() - 5.0 * (2.0 * th).cos() - 2.0 * (3.0 * th).cos() - (4.0 * th).cos(),
    )
}

#[inline]
fn dist(a: P2, b: P2) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

#[derive(Clone, Copy)]
struct Sample {
    u: P2,
    t: f64,
    t_pvc: f64,
    kind: Kind,
}

#[derive(Clone, Copy)]
struct Stip {
    u: P2,
    h: f32,
    atrial: bool,
    t: f32,
    t_pvc: f32,
}

/// Activation time (ms) of working myocardium after the SA discharge.
fn myo_time(u: P2) -> f64 {
    if u.1 > Y_AV {
        dist(u, SA_POS) * 4.2
    } else {
        let base = (u.1 + 15.0).max(0.0);
        168.0 + 2.2 * base + 1.6 * (u.0.abs() - 1.0).max(0.0) * 0.6
    }
}

struct HeartGeom {
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    /// Dot-space origin and scale (dots per unit).
    cx: f64,
    cy: f64,
    s: f64,
    sy: f64,
    outline: Vec<P2>,
    samples: Vec<Sample>,
    stip: Vec<Stip>,
    mask: Vec<u8>,
    prio: Vec<u8>,
    col: Vec<Rgb>,
    attr: Vec<u8>,
}

impl HeartGeom {
    fn new(x0: i32, y0: i32, w: i32, h: i32) -> Option<Self> {
        if w < 8 || h < 4 {
            return None;
        }
        let wd = (w * 2) as f64;
        let hd = (h * 4) as f64;
        let s = (wd / 35.0).min(hd / 35.0).min(5.0);
        // Allow a slightly taller heart when the panel is width-limited.
        let sy = (hd / 35.5).min(s * 1.2).max(s);
        // Normalised extents: x ±16, y -17..16.
        let cx = wd * 0.5;
        let cy = hd * 0.5 + (16.0 - 17.0) * 0.5 * sy;
        let outline: Vec<P2> = (0..360).map(|i| heart_pt(i as f64 * TAU / 360.0)).collect();

        let mut samples = Vec::new();
        let step = (1.0 / s).clamp(0.12, 0.5);
        for p in PATHS {
            let total: f64 = p.pts.windows(2).map(|w| dist(w[0], w[1])).sum();
            let mut acc = 0.0;
            for wseg in p.pts.windows(2) {
                let (a, b) = (wseg[0], wseg[1]);
                let len = dist(a, b);
                let n = (len / step).ceil().max(1.0) as usize;
                for i in 0..n {
                    let f = i as f64 / n as f64;
                    let u = (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
                    let along = (acc + len * f) / total.max(1e-6);
                    let t = p.t0 + (p.t1 - p.t0) * along;
                    let t_pvc = if p.kind == Kind::Atrial {
                        f64::INFINITY
                    } else {
                        dist(u, PVC_FOCUS) * 7.0
                    };
                    samples.push(Sample {
                        u,
                        t,
                        t_pvc,
                        kind: p.kind,
                    });
                }
                acc += len;
            }
        }

        // Myocardium stipple: scanline fill of the outline in dot space.
        let mut stip = Vec::new();
        let nd_y = h * 4;
        let nd_x = w * 2;
        let mut xs: Vec<f64> = Vec::with_capacity(16);
        for dy in 0..nd_y {
            let uy = -((dy as f64 + 0.5) - cy) / sy;
            xs.clear();
            for i in 0..outline.len() {
                let a = outline[i];
                let b = outline[(i + 1) % outline.len()];
                if (a.1 <= uy) != (b.1 <= uy) {
                    let f = (uy - a.1) / (b.1 - a.1);
                    xs.push(a.0 + (b.0 - a.0) * f);
                }
            }
            xs.sort_by(|a, b| a.total_cmp(b));
            for pair in xs.as_chunks::<2>().0 {
                let d0 = ((pair[0] + 0.6) * s + cx).ceil().max(0.0) as i32;
                let d1 = ((pair[1] - 0.6) * s + cx).floor().min((nd_x - 1) as f64) as i32;
                for dx in d0..=d1 {
                    let hv = hash2d(dx, dy, SEED + 3);
                    if hv > 0.42 {
                        continue;
                    }
                    let u = ((dx as f64 + 0.5 - cx) / s, uy);
                    stip.push(Stip {
                        u,
                        h: hv as f32,
                        atrial: uy > Y_AV,
                        t: myo_time(u) as f32,
                        t_pvc: (dist(u, PVC_FOCUS) * 9.0) as f32,
                    });
                }
            }
        }

        let n = (w * h) as usize;
        Some(Self {
            x0,
            y0,
            w,
            h,
            cx,
            cy,
            s,
            sy,
            outline,
            samples,
            stip,
            mask: vec![0; n],
            prio: vec![0; n],
            col: vec![(0, 0, 0); n],
            attr: vec![0; n],
        })
    }

    fn clear(&mut self) {
        self.mask.fill(0);
        self.prio.fill(0);
    }

    fn to_dot(&self, u: P2) -> (i32, i32) {
        (
            (u.0 * self.s + self.cx).floor() as i32,
            (-u.1 * self.sy + self.cy).floor() as i32,
        )
    }

    fn plot(&mut self, d: (i32, i32), prio: u8, col: Rgb, attr: u8) {
        let (dx, dy) = d;
        if dx < 0 || dy < 0 || dx >= self.w * 2 || dy >= self.h * 4 {
            return;
        }
        let i = ((dy / 4) * self.w + dx / 2) as usize;
        self.mask[i] |= BRAILLE_BIT[(dy % 4) as usize][(dx % 2) as usize];
        if prio >= self.prio[i] {
            self.prio[i] = prio;
            self.col[i] = col;
            self.attr[i] = attr;
        }
    }

    fn line(&mut self, a: P2, b: P2, prio: u8, col: Rgb, attr: u8) {
        let da = self.to_dot(a);
        let db = self.to_dot(b);
        let n = (db.0 - da.0).abs().max((db.1 - da.1).abs()).clamp(1, 4000);
        for i in 0..=n {
            let f = i as f64 / n as f64;
            let x = da.0 as f64 + (db.0 - da.0) as f64 * f;
            let y = da.1 as f64 + (db.1 - da.1) as f64 * f;
            self.plot((x.round() as i32, y.round() as i32), prio, col, attr);
        }
    }

    fn blit(&self, surf: &mut Surface) {
        for cy in 0..self.h {
            for cx in 0..self.w {
                let i = (cy * self.w + cx) as usize;
                if self.mask[i] != 0 {
                    surf.set_glyph(
                        self.x0 + cx,
                        self.y0 + cy,
                        braille_char(self.mask[i]),
                        Some(self.col[i]),
                        self.attr[i],
                    );
                }
            }
        }
    }

    fn cell_of(&self, u: P2) -> (i32, i32) {
        let (dx, dy) = self.to_dot(u);
        (self.x0 + dx.div_euclid(2), self.y0 + dy.div_euclid(4))
    }
}

/// Chamber squeeze: atria toward their centres, ventricles toward the apex-ward centre.
#[derive(Clone, Copy)]
struct Squeeze {
    atria: f64,
    vent: f64,
}

impl Squeeze {
    fn apply(&self, u: P2) -> P2 {
        let wa = smoothstep(Y_AV - 1.5, Y_AV + 1.5, u.1);
        let ca = (if u.0 < 0.0 { -7.5 } else { 7.5 }, 8.0);
        let cv = (0.0, -5.0);
        let ka = wa * self.atria * 0.09;
        let kv = (1.0 - wa) * self.vent * 0.11;
        (
            u.0 - ka * (u.0 - ca.0) - kv * (u.0 - cv.0),
            u.1 - ka * (u.1 - ca.1) - kv * 0.6 * (u.1 - cv.1),
        )
    }
}

fn bump(x: f64, a: f64, b: f64) -> f64 {
    if x <= a || x >= b || b <= a {
        0.0
    } else {
        (std::f64::consts::PI * (x - a) / (b - a)).sin()
    }
}

// ---------------------------------------------------------------- layout

struct Strip {
    x0: i32,
    x1: i32,
    y0: i32,
    rows: i32,
}

struct Layout {
    cols: usize,
    rows: usize,
    heart: Option<HeartGeom>,
    /// Ladder: label gutter x, plot strip, rows per tier.
    ladder: Option<(Strip, i32)>,
    ecg: Option<Strip>,
    ecg_label_y: Option<i32>,
    status_y: Option<i32>,
    plot_x0: i32,
    plot_x1: i32,
    t_now: f64,
    /// Physiological seconds shown across the ladder / ECG strip.
    window: f64,
    samples: Vec<(Beat, f64, Wave)>,
    ecg_cells: Vec<(u8, Wave)>,
    ladder_cells: Vec<(u8, u8)>,
}

fn build_layout(cols: usize, rows: usize) -> Option<Layout> {
    let c = cols as i32;
    let r = rows as i32;
    if c < 20 || r < 6 {
        return None;
    }
    let status_y = (r >= 14).then_some(r - 1);
    let bottom = r - 1 - i32::from(status_y.is_some());
    let top = 1;
    let full = c >= 60 && r >= 16;
    let heart_w = if c >= 40 {
        ((c as f64 * 0.4).round() as i32).clamp(16, 120)
    } else {
        0
    };
    let heart = if heart_w > 0 {
        HeartGeom::new(0, top, heart_w, bottom - top + 1)
    } else {
        None
    };
    let px0 = heart_w + 1 + if full { 4 } else { 0 };
    let px1 = c - 2;
    if px1 - px0 < 10 {
        return None;
    }
    let avail = bottom - top + 1;
    let (ladder, ecg_top) = if full {
        let tier = if avail >= 34 {
            3
        } else if avail >= 22 {
            2
        } else {
            1
        };
        let lh = tier * 4 + 3;
        let ladder = Strip {
            x0: px0,
            x1: px1,
            y0: top + 1,
            rows: lh,
        };
        (Some((ladder, tier)), top + 1 + lh + 1)
    } else {
        (None, top)
    };
    let ecg_label_y = (bottom - ecg_top >= 4).then_some(ecg_top);
    let ey0 = ecg_top + i32::from(ecg_label_y.is_some());
    let erows = (bottom - ey0 + 1).max(0);
    let ecg = (erows >= 2).then_some(Strip {
        x0: px0,
        x1: px1,
        y0: ey0,
        rows: erows,
    });
    let n_dots = ((px1 - px0 + 1) * 2) as usize;
    let ncell = (px1 - px0 + 1).max(0) as usize;
    Some(Layout {
        cols,
        rows,
        heart,
        ladder,
        ecg,
        ecg_label_y,
        status_y,
        plot_x0: px0,
        plot_x1: px1,
        t_now: 0.0,
        window: ((px1 - px0 + 1) as f64 * 0.065).clamp(2.2, 4.0),
        samples: Vec::with_capacity(n_dots),
        ecg_cells: vec![(0, Wave::Base); ncell * erows.max(0) as usize],
        ladder_cells: Vec::with_capacity(ncell * 16),
    })
}

// ---------------------------------------------------------------- animation

struct Cardiac {
    pal: Pal,
    layout: Option<Layout>,
}

impl Cardiac {
    fn draw_heart(&self, hg: &mut HeartGeom, surf: &mut Surface, now: &Beat) {
        let p = &self.pal;
        hg.clear();
        let tau = now.tau;
        let vent_tau = match now.pvc {
            Some(tp_ms) => Some((tp_ms, true)),
            None if !now.blocked => Some((tau, false)),
            None => None,
        };
        let sq = Squeeze {
            atria: bump(tau, 70.0, 230.0),
            vent: vent_tau.map_or(0.0, |(vt, pvc)| {
                if pvc {
                    bump(vt, 120.0, 480.0) * 0.8
                } else {
                    bump(vt, 210.0, 520.0)
                }
            }),
        };

        // Myocardium stipple.
        for i in 0..hg.stip.len() {
            let st = hg.stip[i];
            let act = if st.atrial {
                Some(tau - st.t as f64)
            } else {
                vent_tau.map(|(vt, pvc)| vt - if pvc { st.t_pvc } else { st.t } as f64)
            };
            let (glow, plateau, repol) = match act {
                Some(a) if a >= 0.0 => {
                    let lim = if st.atrial { 220.0 } else { 300.0 };
                    let repol = if st.atrial {
                        0.0
                    } else {
                        bump(a, lim - 40.0, lim + 220.0)
                    };
                    ((-a / 140.0).exp(), f64::from(a < lim), repol)
                }
                _ => (0.0, 0.0, 0.0),
            };
            let dens = 0.035 + 0.26 * glow + 0.05 * plateau;
            if (st.h as f64) >= dens {
                continue;
            }
            let base = lerp_rgb(p.muscle, p.repol, repol * 0.8);
            let col = lerp_rgb(base, p.muscle_hot, glow);
            let a = if glow > 0.6 { ATTR_NORMAL } else { ATTR_DIM };
            let d = hg.to_dot(sq.apply(st.u));
            hg.plot(d, 1, col, a);
        }

        // Septum and fibrous AV ring.
        let sep_col = scale_rgb(p.outline, 0.55);
        for w in SEPTUM.windows(2) {
            hg.line(sq.apply(w[0]), sq.apply(w[1]), 2, sep_col, ATTR_DIM);
        }
        let mut x = -14.6;
        while x < 14.6 {
            let a = sq.apply((x, Y_AV));
            let d = hg.to_dot(a);
            hg.plot(d, 2, sep_col, ATTR_DIM);
            x += 1.6 / hg.s.max(0.5) + 0.35;
        }

        // Outline and great vessels.
        let n = hg.outline.len();
        for i in 0..n {
            let a = sq.apply(hg.outline[i]);
            let b = sq.apply(hg.outline[(i + 1) % n]);
            let lower = hg.outline[i].1 < Y_AV;
            let k = if lower { sq.vent } else { sq.atria };
            let col = lerp_rgb(p.outline, p.muscle_hot, k * 0.8);
            hg.line(a, b, 3, col, if k > 0.5 { ATTR_BOLD } else { ATTR_NORMAL });
        }
        for vessel in [AORTA, SVC] {
            for off in [-1.1, 1.1] {
                for w in vessel.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    let l = (dx * dx + dy * dy).sqrt().max(1e-6);
                    let (nx, ny) = (-dy / l * off, dx / l * off);
                    hg.line(
                        (a.0 + nx, a.1 + ny),
                        (b.0 + nx, b.1 + ny),
                        3,
                        scale_rgb(p.outline, 0.8),
                        ATTR_DIM,
                    );
                }
            }
        }

        // Conduction system.
        for i in 0..hg.samples.len() {
            let sm = hg.samples[i];
            let at = match sm.kind {
                Kind::Atrial => Some(tau - sm.t),
                _ => match vent_tau {
                    Some((vt, true)) => Some(vt - sm.t_pvc),
                    Some((vt, false)) => Some(vt - sm.t),
                    None => None,
                },
            };
            let kcol = match sm.kind {
                Kind::Atrial => p.atrial,
                Kind::His => p.node,
                Kind::Branch | Kind::Purkinje => {
                    if matches!(vent_tau, Some((_, true))) {
                        p.pvc
                    } else {
                        p.vent
                    }
                }
            };
            let (col, attr, prio) = match at {
                Some(a) if (0.0..900.0).contains(&a) => {
                    let g = (-a / 110.0).exp();
                    let col = if a < 12.0 {
                        p.hot
                    } else {
                        lerp_rgb(scale_rgb(kcol, 0.45), kcol, g)
                    };
                    let attr = if g > 0.5 {
                        ATTR_BOLD
                    } else if g > 0.12 {
                        ATTR_NORMAL
                    } else {
                        ATTR_DIM
                    };
                    (col, attr, 5)
                }
                _ => (p.path_idle, ATTR_NORMAL, 4),
            };
            let d = hg.to_dot(sq.apply(sm.u));
            hg.plot(d, prio, col, attr);
            if hg.s >= 2.6 {
                hg.plot((d.0 + 1, d.1), prio, col, attr);
            }
        }
        hg.blit(surf);

        // Nodes and labels.
        let sa_hot = (-tau / 90.0).exp();
        let sa = hg.cell_of(sq.apply(SA_POS));
        surf.set_glyph(
            sa.0,
            sa.1,
            '◆',
            Some(lerp_rgb(scale_rgb(p.sa, 0.55), p.hot, sa_hot)),
            if sa_hot > 0.3 { ATTR_BOLD } else { ATTR_NORMAL },
        );
        // AV node charges through its delay, then discharges into the His bundle.
        let charge = smoothstep(40.0, 140.0, tau) * f64::from(tau < 200.0);
        let av = hg.cell_of(sq.apply(AV_POS));
        let av_glyph = if now.blocked && tau > 90.0 && tau < 400.0 {
            '✕'
        } else if charge > 0.66 {
            '◆'
        } else if charge > 0.2 {
            '◈'
        } else {
            '◇'
        };
        let av_col = if now.blocked && tau > 90.0 {
            p.pvc
        } else {
            lerp_rgb(scale_rgb(p.node, 0.55), p.hot, charge * charge)
        };
        surf.set_glyph(
            av.0,
            av.1,
            av_glyph,
            Some(av_col),
            if charge > 0.5 { ATTR_BOLD } else { ATTR_NORMAL },
        );
        if hg.w >= 26 {
            let lab = |surf: &mut Surface, u: P2, dx: i32, txt: &str, col: Rgb| {
                let c = hg.cell_of(u);
                surf.draw_text(c.0 + dx, c.1, txt, Some(col), None, ATTR_DIM);
            };
            lab(surf, SA_POS, -3, "SA", p.sa);
            lab(surf, AV_POS, 2, "AV", p.node);
            if hg.w >= 40 && hg.h >= 18 {
                lab(surf, (0.5, 1.2), 2, "His", p.node);
                lab(surf, (-8.6, 7.2), 0, "RA", p.label);
                lab(surf, (6.0, 6.8), 0, "LA", p.label);
                lab(surf, (-6.0, -1.5), 0, "RV", p.label);
                lab(surf, (5.0, -1.0), 1, "LV", p.label);
                lab(surf, (-2.6, -9.0), -4, "RBB", p.vent);
                lab(surf, (2.8, -7.0), 1, "LBB", p.vent);
                lab(surf, (0.0, -17.0), -4, "Purkinje", p.vent);
            }
        }
    }

    fn sample_strip(lay: &mut Layout, tp_now: f64) {
        lay.samples.clear();
        let n = ((lay.plot_x1 - lay.plot_x0 + 1) * 2).max(1) as usize;
        let dt = lay.window / n as f64;
        for i in 0..n {
            let tp = tp_now - (n - 1 - i) as f64 * dt;
            let b = beat_at(tp);
            let (v, w) = ecg(&b, tp);
            lay.samples.push((b, v, w));
        }
    }

    fn draw_ladder(&self, lay: &mut Layout, surf: &mut Surface) {
        let p = &self.pal;
        let Some((strip, tier)) = lay.ladder.as_ref() else {
            return;
        };
        let (sx0, sx1, sy0, tier) = (strip.x0, strip.x1, strip.y0, *tier);
        let w = (sx1 - sx0 + 1).max(0) as usize;
        let n = lay.samples.len();
        let dtau = lay.window * 1000.0 / n.max(1) as f64;
        let names = ["SA", "A", "AV", "V"];
        surf.draw_text(sx0 - 4, sy0 - 1, "LADDER", Some(p.label), None, ATTR_BOLD);
        for (k, name) in names.iter().enumerate() {
            let ty = sy0 + k as i32 * (tier + 1);
            let col = [p.sa, p.atrial, p.node, p.vent][k];
            surf.draw_text(
                sx0 - 4,
                ty + (tier - 1) / 2,
                name,
                Some(col),
                None,
                ATTR_BOLD,
            );
            if k < 3 {
                for x in sx0..=sx1 {
                    if (x - sx0) % 2 == 0 {
                        surf.set_glyph(x, ty + tier, '┄', Some(p.grid), ATTR_DIM);
                    }
                }
            }
        }
        lay.ladder_cells.clear();
        lay.ladder_cells.resize(w * 4 * tier as usize, (0, 0));
        // (tier, ta, tb, reversed, colour index)
        for (i, &(b, _, _)) in lay.samples.iter().enumerate() {
            let t0 = b.tau;
            let t1 = b.tau + dtau;
            let mut spans: [(usize, f64, f64, bool, u8); 6] = [(9, 0.0, 0.0, false, 0); 6];
            spans[0] = (0, 0.0, dtau.max(14.0), false, 0);
            spans[1] = (1, 0.0, 85.0, false, 1);
            if b.blocked {
                spans[2] = (2, 45.0, 95.0, false, 4);
            } else {
                spans[2] = (2, 45.0, 150.0, false, 2);
                spans[3] = (3, 150.0, 235.0, false, 3);
            }
            if let Some(pv) = b.pvc {
                let (a0, a1) = (pv, pv + dtau);
                if a1 >= 0.0 && a0 <= 130.0 {
                    let f0 = (a0 / 130.0).clamp(0.0, 1.0);
                    let f1 = (a1 / 130.0).clamp(0.0, 1.0);
                    mark(&mut lay.ladder_cells, w, tier, i, 3, 1.0 - f1, 1.0 - f0, 4);
                }
            }
            for &(tr, ta, tb, _, ci) in spans.iter().filter(|s| s.0 < 4) {
                if t1 < ta || t0 > tb {
                    continue;
                }
                let f0 = ((t0 - ta) / (tb - ta)).clamp(0.0, 1.0);
                let f1 = ((t1 - ta) / (tb - ta)).clamp(0.0, 1.0);
                let (f0, f1) = if tb - ta < 20.0 { (0.0, 1.0) } else { (f0, f1) };
                mark(&mut lay.ladder_cells, w, tier, i, tr, f0, f1, ci);
            }
        }
        let tier_u = tier as usize;
        for tr in 0..4 {
            for cy in 0..tier_u {
                for cx in 0..w {
                    let (m, ci) = lay.ladder_cells[(tr * tier_u + cy) * w + cx];
                    if m == 0 {
                        continue;
                    }
                    let col = match ci {
                        0 => p.sa,
                        1 => p.atrial,
                        2 => p.node,
                        3 => p.vent,
                        _ => p.pvc,
                    };
                    let age = cx as f64 / w.max(1) as f64;
                    let a = if age > 0.85 {
                        ATTR_BOLD
                    } else if age < 0.3 {
                        ATTR_DIM
                    } else {
                        ATTR_NORMAL
                    };
                    let y = sy0 + tr as i32 * (tier + 1) + cy as i32;
                    surf.set_glyph(
                        sx0 + cx as i32,
                        y,
                        braille_char(m),
                        Some(scale_rgb(col, 0.55 + 0.45 * age)),
                        a,
                    );
                }
            }
        }
    }

    fn draw_ecg(&self, lay: &mut Layout, surf: &mut Surface) {
        let p = &self.pal;
        let Some(strip) = lay.ecg.as_ref() else {
            return;
        };
        let (x0, x1, y0, rows) = (strip.x0, strip.x1, strip.y0, strip.rows);
        let w = (x1 - x0 + 1).max(0) as usize;
        let hd = (rows * 4) as f64;
        let n = lay.samples.len();
        let cells = &mut lay.ecg_cells;
        cells.clear();
        cells.resize(w * rows as usize, (0, Wave::Base));
        let vmin = -0.55;
        let vmax = 1.25;
        let to_y = |v: f64| -> i32 {
            let f = ((v - vmin) / (vmax - vmin)).clamp(0.0, 1.0);
            ((1.0 - f) * (hd - 1.0)).round() as i32
        };
        let mut prev: Option<i32> = None;
        for (i, &(_, v, wv)) in lay.samples.iter().enumerate() {
            let y = to_y(v);
            let (ya, yb) = match prev {
                Some(py) => (py.min(y), py.max(y)),
                None => (y, y),
            };
            let cx = i / 2;
            for yy in ya..=yb {
                let cy = (yy / 4) as usize;
                let idx = cy * w + cx;
                if idx < cells.len() {
                    cells[idx].0 |= BRAILLE_BIT[(yy % 4) as usize][i % 2];
                    if wv > cells[idx].1 {
                        cells[idx].1 = wv;
                    }
                }
            }
            prev = Some(y);
        }
        // Paper grid (0.4 s boxes), anchored to time so it scrolls with the trace.
        let dt = lay.window / n.max(1) as f64;
        for cx in 0..w {
            let ti = lay.t_now - n.saturating_sub(1 + cx * 2) as f64 * dt;
            let grid_col = (ti / 0.4).floor() != ((ti + 2.0 * dt) / 0.4).floor();
            for cy in 0..rows as usize {
                let (m, wv) = cells[cy * w + cx];
                let x = x0 + cx as i32;
                let y = y0 + cy as i32;
                if m == 0 {
                    if grid_col {
                        let g = if cy % 2 == 0 { '┊' } else { '·' };
                        surf.set_glyph(x, y, g, Some(p.grid), ATTR_DIM);
                    }
                    continue;
                }
                let age = cx as f64 / w.max(1) as f64;
                let base = match wv {
                    Wave::Qrs => p.hot,
                    Wave::Pvc => p.pvc,
                    Wave::P => lerp_rgb(p.ecg, p.atrial, 0.5),
                    Wave::T => lerp_rgb(p.ecg, p.repol, 0.4),
                    Wave::Base => p.ecg,
                };
                let col = lerp_rgb(scale_rgb(p.ecg, 0.35), base, 0.3 + 0.7 * age);
                let a = if age > 0.9 || (wv >= Wave::Qrs && age > 0.4) {
                    ATTR_BOLD
                } else if age < 0.3 {
                    ATTR_DIM
                } else {
                    ATTR_NORMAL
                };
                surf.set_glyph(x, y, braille_char(m), Some(col), a);
            }
        }
        // Wave labels above the strip, placed at each peak.
        if let Some(ly) = lay.ecg_label_y {
            surf.draw_text(
                x0 - if lay.ladder.is_some() { 4 } else { 0 },
                ly,
                "ECG",
                Some(p.label),
                None,
                ATTR_BOLD,
            );
            let mut cands: Vec<(i32, &str, Rgb, u8)> = Vec::new();
            for i in 1..n {
                let (b, _, _) = lay.samples[i];
                let (pb, _, _) = lay.samples[i - 1];
                if pb.n != b.n {
                    continue;
                }
                let crossed = |a: f64, bb: f64, th: f64| a < th && bb >= th;
                let tt = t_wave_at(b.rr);
                let cx = x0 + (i / 2) as i32;
                if crossed(pb.tau, b.tau, 55.0) {
                    cands.push((cx, "P", lerp_rgb(p.ecg, p.atrial, 0.5), 1));
                }
                if !b.blocked && crossed(pb.tau, b.tau, 178.0) {
                    cands.push((cx, "QRS", p.hot, 3));
                }
                if !b.blocked && crossed(pb.tau, b.tau, tt) {
                    cands.push((cx, "T", lerp_rgb(p.ecg, p.repol, 0.4), 2));
                }
                if let (Some(a), Some(c)) = (pb.pvc, b.pvc) {
                    if crossed(a, c, 60.0) {
                        cands.push((cx, "PVC", p.pvc, 4));
                    }
                }
            }
            cands.sort_by_key(|c| std::cmp::Reverse(c.3));
            let w = (x1 - x0 + 1).max(0) as usize;
            let mut used = vec![false; w];
            if lay.ladder.is_none() {
                // "ECG" sits inside the strip when there is no gutter.
                used.iter_mut().take(4).for_each(|u| *u = true);
            }
            for (cx, txt, col, prio) in cands {
                let len = txt.chars().count() as i32;
                let shifts: &[i32] = if prio >= 3 {
                    &[0, 1, -1]
                } else {
                    &[0, -1, -2, 1]
                };
                for &sh in shifts {
                    let x = cx - len / 2 + sh;
                    let lo = x - 1 - x0;
                    let hi = x + len - x0;
                    if x < x0 || x + len > x1 + 1 {
                        continue;
                    }
                    let free = (lo.max(0)..=hi.min(w as i32 - 1)).all(|k| !used[k as usize]);
                    if free {
                        for k in (x - x0)..(x - x0 + len) {
                            used[k as usize] = true;
                        }
                        surf.draw_text(x, ly, txt, Some(col), None, ATTR_BOLD);
                        break;
                    }
                }
            }
        }
    }

    fn draw_hud(&self, lay: &Layout, surf: &mut Surface, now: &Beat, tp: f64) {
        let p = &self.pal;
        let c = lay.cols as i32;
        surf.draw_text(1, 0, "CARDIAC CONDUCTION", Some(p.title), None, ATTR_BOLD);
        let rate = bpm(tp).round() as i32;
        let beat_flash = !now.blocked && (160.0..260.0).contains(&now.tau)
            || now.pvc.is_some_and(|v| (30.0..140.0).contains(&v));
        let heart_col = if beat_flash { p.hot } else { p.vent };
        let hud = format!("{rate:>3} bpm");
        let slow = "  slow-motion ×0.32";
        let total = 2 + hud.chars().count() as i32 + slow.chars().count() as i32;
        let mut x = c - 1 - total;
        if x > 21 {
            surf.set_glyph(
                x,
                0,
                '♥',
                Some(heart_col),
                if beat_flash { ATTR_BOLD } else { ATTR_NORMAL },
            );
            x += 2;
            surf.draw_text(x, 0, &hud, Some(p.label), None, ATTR_BOLD);
            x += hud.chars().count() as i32;
            surf.draw_text(x, 0, slow, Some(p.dim), None, ATTR_DIM);
        } else if c - 9 > 19 {
            surf.draw_text(
                c - 9,
                0,
                &format!("♥{rate:>3}bpm"),
                Some(heart_col),
                None,
                ATTR_BOLD,
            );
        }
        if let Some(y) = lay.status_y {
            let qt = (t_wave_at(now.rr) + 90.0).round() as i32 - 140;
            let rr = now.rr.round() as i32;
            let variants: [String; 3] = if now.pvc.is_some() {
                [
                    format!("PVC · ectopic ventricular focus · wide QRS · next sinus P blocked at the AV node · RR {rr} ms"),
                    format!("PVC · ectopic focus · wide QRS · next P blocked · RR {rr} ms"),
                    "PVC · wide QRS".to_string(),
                ]
            } else {
                [
                    format!(
                        "PR 160 ms · QRS 90 ms · QT {qt} ms · RR {rr} ms · AV node delay ≈ 100 ms"
                    ),
                    format!("PR 160 · QRS 90 · QT {qt} · RR {rr} ms"),
                    format!("RR {rr} ms"),
                ]
            };
            let room = lay.cols.saturating_sub(2);
            let s = variants
                .iter()
                .find(|v| v.chars().count() <= room)
                .cloned()
                .unwrap_or_default();
            let col = if now.pvc.is_some() { p.pvc } else { p.dim };
            surf.draw_text(1, y, &s, Some(col), None, ATTR_DIM);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn mark(
    cells: &mut [(u8, u8)],
    w: usize,
    tier: i32,
    i: usize,
    tr: usize,
    f0: f64,
    f1: f64,
    ci: u8,
) {
    let hd = (tier * 4) as f64;
    let ya = (f0.min(f1) * (hd - 1.0)).round() as i32;
    let yb = (f0.max(f1) * (hd - 1.0)).round() as i32;
    let cx = i / 2;
    for yy in ya..=yb {
        let cy = (yy / 4) as usize;
        let idx = (tr * tier as usize + cy) * w + cx;
        if let Some(c) = cells.get_mut(idx) {
            c.0 |= BRAILLE_BIT[(yy % 4) as usize][i % 2];
            if ci >= c.1 {
                c.1 = ci;
            }
        }
    }
}

impl Animation for Cardiac {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        let stale = self
            .layout
            .as_ref()
            .is_none_or(|l| l.cols != surf.cols || l.rows != surf.rows);
        if stale {
            self.layout = build_layout(surf.cols, surf.rows);
        }
        let Some(mut lay) = self.layout.take() else {
            return;
        };
        let tn = if t.is_finite() {
            t.rem_euclid(TICK_PERIOD)
        } else {
            0.0
        };
        let tp = tn * SLOW;
        let now = beat_at(tp);
        lay.t_now = tp;
        if let Some(mut hg) = lay.heart.take() {
            self.draw_heart(&mut hg, surf, &now);
            lay.heart = Some(hg);
        }
        Self::sample_strip(&mut lay, tp);
        self.draw_ladder(&mut lay, surf);
        self.draw_ecg(&mut lay, surf);
        self.draw_hud(&lay, surf, &now, tp);
        self.layout = Some(lay);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(Cardiac {
        pal: palette_spec(palette),
        layout: None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_is_monotonic() {
        let mut prev = phase(-10.0);
        for i in -999..2000 {
            let p = phase(i as f64 * 0.01);
            assert!(p > prev);
            prev = p;
        }
    }

    #[test]
    fn qrs_peaks_after_p() {
        let b = Beat {
            n: 4,
            tau: 178.0,
            rr: 850.0,
            blocked: false,
            pvc: None,
        };
        let (r, w) = ecg(&b, 0.0);
        assert!(r > 0.8 && w == Wave::Qrs);
        let b = Beat { tau: 55.0, ..b };
        let (pv, w) = ecg(&b, 0.0);
        assert!(pv < 0.3 && w == Wave::P);
    }

    #[test]
    fn pvcs_never_back_to_back() {
        for n in -500..500 {
            assert!(!(pvc_in(n) && pvc_in(n + 1)));
        }
        assert!((0..400).any(pvc_in));
    }
}
