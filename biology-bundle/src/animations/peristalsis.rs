//! Peristalsis: a long muscular tube (esophagus) runs across the screen. Rings of circular
//! muscle squeeze in a phase-lagged travelling wave behind each bolus while the longitudinal
//! layer shortens around it, so the lumen pinches shut behind the food and relaxes ahead of
//! it. Below, a mucociliary escalator: a carpet of cilia beating in a metachronal wave sweeps
//! a mucus blanket laden with debris toward the pharynx.

use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, scale_rgb, smoothstep, tick, value_noise2d, AirflowOpts,
    AnimError, Animation, AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
    TICK_PERIOD,
};
use std::f64::consts::TAU;

pub const META: AnimationMeta = AnimationMeta {
    slug: "peristalsis",
    title: "Peristaltic Wave",
    description: "A muscular esophagus squeezes food boluses along in a travelling ring of circular-muscle contraction while the longitudinal layer shortens ahead, and below it a metachronal carpet of beating cilia sweeps a debris-flecked mucus blanket toward the pharynx.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "biology",
    palettes: &["mucosa", "barium", "endoscope"],
    palette_swatches: &[
        [(226, 84, 78), (210, 120, 140), (214, 168, 96)],
        [(140, 166, 196), (240, 240, 245), (80, 100, 128)],
        [(90, 210, 180), (250, 190, 80), (220, 150, 110)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const SEED: i32 = 0x5e71;
const LUT_N: usize = 64;
/// Seconds for a bolus to traverse the visible tube.
const TRANSIT_S: f64 = 8.5;
const MAX_BOLUS: usize = 6;
const BOLUS_GLYPHS: [char; 5] = ['@', '%', '&', '#', '*'];
const DEBRIS_GLYPHS: [char; 5] = ['•', '∗', '◦', '°', '✱'];

struct Pal {
    title: Rgb,
    label: Rgb,
    dim: Rgb,
    accent: Rgb,
    muscle: Vec<Rgb>,
    longi: Vec<Rgb>,
    mucosa: Rgb,
    mucosa_hot: Rgb,
    bolus: Vec<Rgb>,
    fluid: Rgb,
    cilia: Vec<Rgb>,
    mucus: Rgb,
    debris: Rgb,
    epi: Rgb,
    nucleus: Rgb,
}

fn palette_spec(name: &str) -> Pal {
    let lut = |s: &[Rgb]| build_oklab_lut(s, LUT_N);
    match name {
        "barium" => Pal {
            title: (220, 232, 250),
            label: (170, 190, 215),
            dim: (90, 105, 125),
            accent: (255, 255, 255),
            muscle: lut(&[
                (40, 52, 70),
                (80, 100, 128),
                (140, 166, 196),
                (220, 234, 250),
            ]),
            longi: lut(&[(54, 64, 84), (110, 126, 150), (190, 206, 228)]),
            mucosa: (120, 140, 170),
            mucosa_hot: (190, 210, 240),
            bolus: lut(&[
                (120, 122, 128),
                (190, 192, 198),
                (236, 238, 244),
                (255, 255, 255),
            ]),
            fluid: (90, 110, 130),
            cilia: lut(&[(60, 80, 100), (120, 170, 200), (200, 240, 255)]),
            mucus: (110, 150, 170),
            debris: (220, 220, 200),
            epi: (90, 110, 140),
            nucleus: (160, 180, 220),
        },
        "endoscope" => Pal {
            title: (150, 240, 220),
            label: (120, 200, 190),
            dim: (60, 110, 105),
            accent: (255, 210, 120),
            muscle: lut(&[
                (30, 70, 70),
                (40, 140, 130),
                (90, 210, 180),
                (210, 255, 230),
            ]),
            longi: lut(&[(40, 80, 70), (70, 160, 140), (170, 240, 210)]),
            mucosa: (220, 150, 110),
            mucosa_hot: (255, 200, 140),
            bolus: lut(&[
                (110, 70, 20),
                (200, 130, 40),
                (250, 190, 80),
                (255, 240, 170),
            ]),
            fluid: (120, 180, 170),
            cilia: lut(&[(50, 90, 90), (110, 200, 190), (220, 255, 245)]),
            mucus: (160, 200, 90),
            debris: (250, 200, 120),
            epi: (60, 130, 120),
            nucleus: (240, 170, 110),
        },
        _ => Pal {
            title: (255, 190, 170),
            label: (220, 160, 160),
            dim: (130, 96, 106),
            accent: (255, 220, 120),
            muscle: lut(&[(92, 36, 44), (168, 52, 60), (226, 84, 78), (255, 170, 140)]),
            longi: lut(&[(96, 48, 52), (188, 96, 92), (250, 180, 150)]),
            mucosa: (210, 120, 140),
            mucosa_hot: (255, 170, 190),
            bolus: lut(&[
                (82, 52, 24),
                (150, 104, 52),
                (214, 168, 96),
                (250, 222, 160),
            ]),
            fluid: (150, 110, 120),
            cilia: lut(&[(90, 70, 90), (200, 150, 190), (255, 220, 240)]),
            mucus: (150, 180, 110),
            debris: (200, 180, 120),
            epi: (150, 90, 110),
            nucleus: (120, 80, 170),
        },
    }
}

#[inline]
fn lut_at(lut: &[Rgb], v: f64) -> Rgb {
    let n = lut.len();
    if n == 0 {
        return (255, 255, 255);
    }
    let i = (v.clamp(0.0, 1.0) * (n - 1) as f64).round() as usize;
    lut[i.min(n - 1)]
}

/// Mucociliary escalator rows.
struct Band {
    label_y: i32,
    mucus_y0: i32,
    mucus_rows: i32,
    tip_y: i32,
    base_y: i32,
    epi_y: i32,
    membrane_y: Option<i32>,
}

struct Layout {
    cols: usize,
    rows: usize,
    xl: i32,
    xr: i32,
    /// Tube centre line (cell-centre coordinates).
    yc: f64,
    y_top: i32,
    y_bot: i32,
    /// Relaxed lumen half-height and wall thickness (rows).
    h0: f64,
    t0: f64,
    ring_w: i32,
    n_bolus: usize,
    label_y: Option<i32>,
    legend_y: Option<i32>,
    status_y: Option<i32>,
    band: Option<Band>,
    radius: Vec<f64>,
    thick: Vec<f64>,
    circ: Vec<f64>,
    longi: Vec<f64>,
    squeeze: Vec<f64>,
}

fn build_layout(cols: usize, rows: usize) -> Option<Layout> {
    let c = cols as i32;
    let r = rows as i32;
    if c < 16 || r < 6 {
        return None;
    }
    let status_y = (r >= 12).then_some(r - 1);
    let mut bottom = r - 1 - i32::from(status_y.is_some());
    let band = if r >= 16 && c >= 30 {
        let mucus_rows = if r >= 34 { 2 } else { 1 };
        let membrane = r >= 22;
        let h = 4 + mucus_rows + i32::from(membrane);
        let y0 = bottom - h + 1;
        bottom = y0 - 1;
        Some(Band {
            label_y: y0,
            mucus_y0: y0 + 1,
            mucus_rows,
            tip_y: y0 + 1 + mucus_rows,
            base_y: y0 + 2 + mucus_rows,
            epi_y: y0 + 3 + mucus_rows,
            membrane_y: membrane.then_some(y0 + 4 + mucus_rows),
        })
    } else {
        None
    };
    let legend_y = (r >= 10).then(|| {
        let y = bottom;
        bottom -= 1;
        y
    });
    let label_y = (r >= 14).then_some(1);
    let y_top = if label_y.is_some() { 2 } else { 1 };
    let y_bot = bottom;
    let ht = y_bot - y_top + 1;
    if ht < 3 {
        return None;
    }
    let mid = y_top + (ht - 1) / 2;
    let half = ((ht - 1) / 2) as f64 + 0.5;
    let half = half.min((c as f64 / 7.0).max(2.0));
    let h0 = (half * 0.39).max(0.8);
    let t0 = (half * 0.47).max(1.2);
    let xl = 1;
    let xr = c - 2;
    let len = (xr - xl + 1) as f64;
    let margin = 5.5 * h0 + 10.0;
    let period = len + 2.0 * margin;
    let n_bolus = ((period / (h0 * 10.0 + 14.0)).round() as usize).clamp(2, MAX_BOLUS);
    let ring_w = (2 + (h0 * 0.5) as i32).clamp(3, 6);
    let n = (xr - xl + 1).max(0) as usize;
    Some(Layout {
        cols,
        rows,
        xl,
        xr,
        yc: mid as f64 + 0.5,
        y_top,
        y_bot,
        h0,
        t0,
        ring_w,
        n_bolus,
        label_y,
        legend_y,
        status_y,
        band,
        radius: vec![0.0; n],
        thick: vec![0.0; n],
        circ: vec![0.0; n],
        longi: vec![0.0; n],
        squeeze: vec![0.0; n],
    })
}

#[derive(Clone, Copy, Default)]
struct Bolus {
    pos: f64,
    rx: f64,
    ry: f64,
    /// Distance behind the bolus centre where the contraction ring peaks.
    dc: f64,
    w: f64,
    seed: i32,
}

struct Peristalsis {
    pal: Pal,
    layout: Option<Layout>,
}

impl Peristalsis {
    fn boluses(lay: &Layout, tn: f64) -> ([Bolus; MAX_BOLUS], u64) {
        let len = (lay.xr - lay.xl + 1) as f64;
        let v = len / TRANSIT_S;
        let margin = 5.5 * lay.h0 + 10.0;
        let period = len + 2.0 * margin;
        let mut out = [Bolus::default(); MAX_BOLUS];
        let mut swallows = 0u64;
        for (k, b) in out.iter_mut().enumerate().take(lay.n_bolus) {
            let s = v * tn + (lay.n_bolus - 1 - k) as f64 * period / lay.n_bolus as f64;
            let cyc = (s / period).floor();
            let pos = lay.xl as f64 - margin + (s - cyc * period);
            let cyc_i = cyc as i32;
            let size = 0.7 + 0.6 * hash2d(cyc_i, k as i32, SEED);
            let rx = lay.h0 * 1.5 * size + 1.0;
            let ry = lay.h0 + 0.9 * size;
            *b = Bolus {
                pos,
                rx,
                ry,
                dc: rx + 1.0 + 0.6 * lay.h0,
                w: 1.2 + 0.7 * lay.h0,
                seed: cyc_i.wrapping_mul(31).wrapping_add(k as i32),
            };
            let total = (cyc.max(0.0) as u64)
                .saturating_mul(lay.n_bolus as u64)
                .saturating_add(k as u64 + 1);
            swallows = swallows.max(total);
        }
        (out, swallows)
    }

    fn compute_columns(lay: &mut Layout, bol: &[Bolus], tn: f64) {
        let h0 = lay.h0;
        let tl = 2.0 + h0;
        let lambda = 6.0 + 3.0 * lay.ring_w as f64;
        for i in 0..lay.radius.len() {
            let xf = (lay.xl + i as i32) as f64 + 0.5;
            let (mut sq, mut bulge, mut relax, mut lon) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
            for b in bol {
                let d = b.pos - xf;
                let dd = d - b.dc;
                let ring = (-(dd / b.w).powi(2)).exp();
                let tail = if dd > 0.0 {
                    0.42 * (-dd / tl).exp() * (1.0 - smoothstep(2.0 * tl, 3.0 * tl, dd))
                } else {
                    0.0
                };
                sq = sq.max(ring.max(tail));
                let u = (xf - b.pos) / b.rx;
                if u.abs() < 1.0 {
                    bulge = bulge.max((b.ry - h0).max(0.0) * (1.0 - u * u).sqrt());
                }
                let ahead = -d - b.rx - 2.0;
                relax = relax.max((-(ahead / (h0 + 2.0)).powi(2)).exp());
                lon = lon.max((-(u / 1.8).powi(2)).exp());
            }
            let ripple = 0.5 + 0.5 * (TAU * (xf / lambda - tn / 2.3)).sin();
            let ripple2 = 0.5 + 0.5 * (TAU * (xf / (lambda * 1.7) - tn / 3.1)).sin();
            let radius =
                (h0 * (1.0 - 0.95 * sq) + bulge + 0.14 * h0 * relax - 0.07 * h0 * ripple).max(0.2);
            lay.radius[i] = radius;
            lay.thick[i] = (lay.t0 + (h0 - radius) * 0.5).clamp(lay.t0 * 0.7, lay.t0 + h0);
            lay.circ[i] = (0.1 + 0.9 * sq + 0.14 * ripple).min(1.0);
            lay.longi[i] = (0.12 + 0.78 * lon + 0.12 * ripple2).min(1.0);
            lay.squeeze[i] = sq;
        }
    }

    fn draw_tube(&self, lay: &Layout, surf: &mut Surface, bol: &[Bolus], t: f64, tn: f64) {
        let p = &self.pal;
        let len = (lay.xr - lay.xl + 1) as f64;
        let speck_shift = tick(t, len / TRANSIT_S * 0.3);
        for (i, x) in (lay.xl..=lay.xr).enumerate() {
            let rad = lay.radius[i];
            let th = lay.thick[i];
            let sq = lay.squeeze[i];
            let rel = x - lay.xl;
            let ring_c = (lay.xl + (rel / lay.ring_w) * lay.ring_w + lay.ring_w / 2).min(lay.xr);
            let ring_act = lay.circ[(ring_c - lay.xl).max(0) as usize];
            let boundary = rel % lay.ring_w == 0;
            for y in lay.y_top..=lay.y_bot {
                let dy = (y as f64 + 0.5 - lay.yc).abs();
                let ov = if dy < 0.5 {
                    if rad < 0.45 {
                        1.0
                    } else {
                        0.0
                    }
                } else {
                    ((dy + 0.5).min(rad + th) - (dy - 0.5).max(rad)).max(0.0)
                };
                if ov >= 0.4 {
                    let span = |lo: f64, hi: f64| (hi.min(rad + th) - lo.max(rad)).max(0.0);
                    let innermost =
                        dy < 0.5 || (dy >= 1.0 && rad >= 0.45 && span(dy - 1.5, dy - 0.5) < 0.4);
                    let outermost = span(dy + 0.5, dy + 1.5) < 0.4;
                    if innermost && !outermost {
                        let col = lerp_rgb(p.mucosa, p.mucosa_hot, sq);
                        let (g, a) = if ov < 0.7 {
                            ('░', ATTR_DIM)
                        } else if sq > 0.75 {
                            ('▓', ATTR_BOLD)
                        } else {
                            ('▒', ATTR_NORMAL)
                        };
                        surf.set_glyph(x, y, g, Some(col), a);
                    } else if outermost {
                        let la = lay.longi[i];
                        let col = lut_at(&p.longi, la);
                        let g = if la > 0.55 && ov >= 0.7 { '═' } else { '─' };
                        let a = if la > 0.7 {
                            ATTR_BOLD
                        } else if la < 0.3 || ov < 0.7 {
                            ATTR_DIM
                        } else {
                            ATTR_NORMAL
                        };
                        surf.set_glyph(x, y, g, Some(col), a);
                    } else if boundary {
                        let col = scale_rgb(lut_at(&p.muscle, ring_act), 0.75);
                        surf.set_glyph(x, y, '┃', Some(col), ATTR_DIM);
                    } else {
                        let g = if ring_act < 0.3 {
                            '░'
                        } else if ring_act < 0.55 {
                            '▒'
                        } else if ring_act < 0.8 {
                            '▓'
                        } else {
                            '█'
                        };
                        let a = if ring_act > 0.75 {
                            ATTR_BOLD
                        } else if ring_act < 0.3 {
                            ATTR_DIM
                        } else {
                            ATTR_NORMAL
                        };
                        surf.set_glyph(x, y, g, Some(lut_at(&p.muscle, ring_act)), a);
                    }
                } else if dy < rad && hash2d(x.wrapping_sub(speck_shift), y, SEED + 7) < 0.035 {
                    surf.set_glyph(x, y, '·', Some(p.fluid), ATTR_DIM);
                }
            }
        }

        // Boluses.
        for (k, b) in bol.iter().enumerate() {
            let x0 = ((b.pos - b.rx).floor() as i32).max(lay.xl);
            let x1 = ((b.pos + b.rx).ceil() as i32).min(lay.xr);
            for x in x0..=x1 {
                let i = (x - lay.xl) as usize;
                let rad = lay.radius[i];
                let xf = x as f64 + 0.5;
                let dxn = (xf - b.pos) / b.rx;
                for y in lay.y_top..=lay.y_bot {
                    let dyr = y as f64 + 0.5 - lay.yc;
                    if dyr.abs() + 0.15 >= rad {
                        continue;
                    }
                    let dyn_ = dyr / (rad - 0.1).max(0.4);
                    let ang = dyn_.atan2(dxn);
                    let e = (dxn * dxn + dyn_ * dyn_)
                        * (1.0 + 0.08 * (3.0 * ang + tn * 2.1 + k as f64).sin());
                    if e >= 1.0 {
                        continue;
                    }
                    let n = value_noise2d((xf - b.pos) * 0.55, dyr * 0.9, SEED + b.seed);
                    let g = BOLUS_GLYPHS[((n * 5.0) as usize).min(4)];
                    let light = 0.55 - 0.35 * dyn_ - 0.15 * dxn + 0.3 * (1.0 - e);
                    let a = if light > 0.8 {
                        ATTR_BOLD
                    } else if e > 0.72 {
                        ATTR_DIM
                    } else {
                        ATTR_NORMAL
                    };
                    surf.set_glyph(x, y, g, Some(lut_at(&p.bolus, light)), a);
                }
            }
            // Pinch markers squeezing the ring just behind the bolus.
            let xc = (b.pos - b.dc).floor() as i32;
            if xc >= lay.xl && xc <= lay.xr {
                let i = (xc - lay.xl) as usize;
                let outer = lay.radius[i] + lay.thick[i];
                let top = (lay.yc - outer - 0.5).floor() as i32;
                let bot = (lay.yc + outer - 0.5).ceil() as i32;
                if top >= lay.y_top && surf.get(xc, top).is_some_and(|c| c.glyph == ' ') {
                    surf.set_glyph(xc, top, '▾', Some(p.accent), ATTR_BOLD);
                }
                if bot <= lay.y_bot && surf.get(xc, bot).is_some_and(|c| c.glyph == ' ') {
                    surf.set_glyph(xc, bot, '▴', Some(p.accent), ATTR_BOLD);
                }
            }
        }
    }

    fn draw_band(&self, lay: &Layout, band: &Band, surf: &mut Surface, tn: f64) {
        let p = &self.pal;
        let len = (lay.xr - lay.xl + 1) as f64;
        surf.draw_text(
            lay.xl,
            band.label_y,
            "MUCOCILIARY ESCALATOR",
            Some(p.title),
            None,
            ATTR_BOLD,
        );
        let right = "mucus + debris ──▸ pharynx";
        let rx = lay.xr + 1 - right.chars().count() as i32;
        if rx > lay.xl + 24 {
            surf.draw_text(rx, band.label_y, right, Some(p.label), None, ATTR_DIM);
        }

        let beat_hz = 1.6;
        let lambda_m = 9.0;
        let vm = lambda_m * beat_hz * 0.32;
        // Mucus blanket.
        for my in 0..band.mucus_rows {
            let y = band.mucus_y0 + my;
            for x in lay.xl..=lay.xr {
                let n = value_noise2d((x as f64 - vm * tn) * 0.3, my as f64 * 1.7, SEED + 11);
                let (g, a) = if n < 0.32 {
                    continue;
                } else if n < 0.52 {
                    ('~', ATTR_DIM)
                } else if n < 0.74 {
                    ('≈', ATTR_DIM)
                } else {
                    ('≈', ATTR_NORMAL)
                };
                surf.set_glyph(x, y, g, Some(scale_rgb(p.mucus, 0.6 + 0.5 * n)), a);
            }
        }
        // Debris riding the blanket.
        let nd = ((len / 7.0) as usize).max(3);
        for i in 0..nd {
            let h = hash2d(i as i32, 3, SEED + 13);
            let x0 = h * len;
            let sp = vm * (0.85 + 0.3 * hash2d(i as i32, 4, SEED + 13));
            let x = lay.xl + (x0 + sp * tn).rem_euclid(len) as i32;
            let y = band.mucus_y0 + (i as i32).rem_euclid(band.mucus_rows.max(1));
            let g = DEBRIS_GLYPHS[i % DEBRIS_GLYPHS.len()];
            let (col, a) = if g == '✱' {
                (p.accent, ATTR_BOLD)
            } else {
                (p.debris, ATTR_NORMAL)
            };
            surf.set_glyph(x, y, g, Some(col), a);
        }

        // Cilia beating in a metachronal wave (effective stroke fast and upright, recovery low).
        for x in lay.xl..=lay.xr {
            let ph = (tn * beat_hz - x as f64 / lambda_m).rem_euclid(1.0);
            let (tip, base, energy) = if ph < 0.3 {
                let s = ph / 0.3;
                let tip = if s < 0.33 {
                    '\\'
                } else if s < 0.66 {
                    '|'
                } else {
                    '/'
                };
                (Some(tip), '│', 1.0 - 0.3 * s)
            } else {
                let s = (ph - 0.3) / 0.7;
                if s < 0.2 {
                    (None, '/', 0.45)
                } else if s < 0.6 {
                    (None, '_', 0.2)
                } else if s < 0.82 {
                    (None, '\\', 0.3)
                } else {
                    (Some('\\'), '│', 0.4)
                }
            };
            let col = lut_at(&p.cilia, energy);
            let a = if energy > 0.75 {
                ATTR_BOLD
            } else if energy < 0.35 {
                ATTR_DIM
            } else {
                ATTR_NORMAL
            };
            if let Some(g) = tip {
                surf.set_glyph(x, band.tip_y, g, Some(col), a);
            }
            surf.set_glyph(x, band.base_y, base, Some(col), a);
        }

        // Ciliated epithelium with occasional goblet cells.
        let cw = 6;
        for x in lay.xl..=lay.xr {
            let rel = x - lay.xl;
            let cell = rel / cw;
            let q = rel % cw;
            let goblet = hash2d(cell, 9, SEED + 17) < 0.18;
            let (g, col, a) = if q == 0 {
                ('│', scale_rgb(p.epi, 0.7), ATTR_DIM)
            } else if q == cw / 2 {
                if goblet {
                    ('◯', p.mucus, ATTR_NORMAL)
                } else {
                    ('●', p.nucleus, ATTR_NORMAL)
                }
            } else {
                ('▒', p.epi, ATTR_DIM)
            };
            surf.set_glyph(x, band.epi_y, g, Some(col), a);
            if goblet && q == cw / 2 {
                // A goblet cell's secretion bead rising into the blanket.
                let b = (tn * 0.7 + cell as f64 * 0.37).rem_euclid(1.0);
                if b < 0.5 {
                    surf.set_glyph(x, band.tip_y, '∘', Some(p.mucus), ATTR_DIM);
                }
            }
        }
        if let Some(my) = band.membrane_y {
            for x in lay.xl..=lay.xr {
                surf.set_glyph(x, my, '─', Some(p.dim), ATTR_DIM);
            }
        }
    }

    fn draw_hud(&self, lay: &Layout, surf: &mut Surface, swallows: u64) {
        let p = &self.pal;
        let c = lay.cols as i32;
        surf.draw_text(1, 0, "PERISTALSIS", Some(p.title), None, ATTR_BOLD);
        if c >= 46 {
            surf.draw_text(
                13,
                0,
                "· esophageal propulsion",
                Some(p.label),
                None,
                ATTR_DIM,
            );
        }
        let hud = format!("swallow #{swallows}  wave ▸ 3 cm/s");
        let hx = c - 1 - hud.chars().count() as i32;
        if hx > 38 {
            surf.draw_text(hx, 0, &hud, Some(p.label), None, ATTR_NORMAL);
        }
        if let Some(y) = lay.label_y {
            surf.draw_text(lay.xl, y, "◂ oral", Some(p.dim), None, ATTR_DIM);
            let s = "aboral · to stomach ▸";
            let x = lay.xr + 1 - s.chars().count() as i32;
            if x > lay.xl + 8 {
                surf.draw_text(x, y, s, Some(p.dim), None, ATTR_DIM);
            }
        }
        if let Some(y) = lay.legend_y {
            let items: [(&str, Rgb, &str); 5] = [
                ("═", lut_at(&p.longi, 0.8), "longitudinal muscle"),
                ("▓", lut_at(&p.muscle, 0.7), "circular muscle"),
                ("▒", p.mucosa, "mucosa"),
                ("@", lut_at(&p.bolus, 0.7), "bolus"),
                ("▾▴", p.accent, "contraction ring"),
            ];
            let mut x = lay.xl;
            for (g, col, txt) in items {
                let w = g.chars().count() as i32 + 1 + txt.chars().count() as i32;
                if x + w > lay.xr + 1 {
                    break;
                }
                surf.draw_text(x, y, g, Some(col), None, ATTR_BOLD);
                surf.draw_text(
                    x + g.chars().count() as i32 + 1,
                    y,
                    txt,
                    Some(p.label),
                    None,
                    ATTR_DIM,
                );
                x += w + 3;
            }
        }
        if let Some(y) = lay.status_y {
            let variants = [
                "circular rings squeeze behind the bolus · longitudinal layer shortens ahead · cilia beat out of phase",
                "rings squeeze behind the bolus · longitudinal shortens ahead · cilia beat in a metachronal wave",
                "rings squeeze behind · longitudinal shortens ahead · metachronal cilia",
                "squeeze behind · relax ahead",
            ];
            let room = lay.cols.saturating_sub(2);
            if let Some(s) = variants.iter().find(|s| s.chars().count() <= room) {
                surf.draw_text(1, y, s, Some(p.dim), None, ATTR_DIM);
            }
        }
    }
}

impl Animation for Peristalsis {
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
        let (bol, swallows) = Self::boluses(&lay, tn);
        let bol = &bol[..lay.n_bolus];
        Self::compute_columns(&mut lay, bol, tn);
        self.draw_tube(&lay, surf, bol, t, tn);
        if let Some(band) = lay.band.as_ref() {
            self.draw_band(&lay, band, surf, tn);
        }
        self.draw_hud(&lay, surf, swallows);
        self.layout = Some(lay);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(Peristalsis {
        pal: palette_spec(palette),
        layout: None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lumen_closes_behind_bolus() {
        let mut lay = build_layout(100, 32).expect("layout");
        let (bol, _) = Peristalsis::boluses(&lay, 3.0);
        let n = lay.n_bolus;
        Peristalsis::compute_columns(&mut lay, &bol[..n], 3.0);
        let min = lay.radius.iter().copied().fold(f64::INFINITY, f64::min);
        let max = lay.radius.iter().copied().fold(0.0, f64::max);
        assert!(min < lay.h0 * 0.4, "no pinch: {min}");
        assert!(max > lay.h0, "no bulge: {max}");
    }
}
