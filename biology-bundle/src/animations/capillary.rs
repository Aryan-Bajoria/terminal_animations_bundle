//! Capillary gas exchange: a capillary runs from an arteriole (left) to a venule (right)
//! through a bed of tissue cells. Red blood cells file through in single file, their
//! hemoglobin fading from bright oxygenated red to dusky deoxygenated violet, while O₂
//! molecules diffuse out across the wall into the cells' mitochondria and CO₂ diffuses back
//! into the plasma to be swept downstream. A gauge plots pO₂ and pCO₂ along the length.

use anim_core::{
    build_oklab_lut, ease_in_out_cubic, hash2d, lerp_rgb, scale_rgb, tick, value_noise2d,
    AirflowOpts, AnimError, Animation, AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM,
    ATTR_NORMAL, TICK_PERIOD,
};
use std::f64::consts::TAU;

pub const META: AnimationMeta = AnimationMeta {
    slug: "capillary",
    title: "Capillary Gas Exchange",
    description: "Red blood cells file through a capillary between arteriole and venule, fading from oxygenated scarlet to deoxygenated violet as O₂ molecules diffuse out into the mitochondria of the surrounding tissue cells and CO₂ seeps back into the plasma, with a live pO₂/pCO₂ gauge tracking one cell's journey.",
    modality: "ANSI Character Art + Box Drawing + Sparklines",
    bundle: "biology",
    palettes: &["oxyhemoglobin", "histology", "fluorescence"],
    palette_swatches: &[
        [(240, 48, 56), (96, 48, 160), (110, 190, 255)],
        [(240, 80, 110), (90, 60, 170), (230, 170, 210)],
        [(255, 60, 140), (120, 255, 140), (80, 220, 255)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const SEED: i32 = 0x0ca9;
const LUT_N: usize = 64;
/// Seconds for a red cell to cross the screen.
const TRANSIT_S: f64 = 7.0;
const O2_LIFE: f64 = 2.6;
const CO2_LIFE: f64 = 3.2;
const SPARK: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

struct Pal {
    title: Rgb,
    label: Rgb,
    dim: Rgb,
    accent: Rgb,
    hb: Vec<Rgb>,
    wall: Rgb,
    plasma: Rgb,
    o2: Rgb,
    co2: Rgb,
    membrane: Rgb,
    hypoxic: Rgb,
    nucleus: Rgb,
    mito: Rgb,
}

fn palette_spec(name: &str) -> Pal {
    let lut = |s: &[Rgb]| build_oklab_lut(s, LUT_N);
    match name {
        "histology" => Pal {
            title: (250, 190, 220),
            label: (220, 170, 200),
            dim: (130, 100, 130),
            accent: (255, 230, 250),
            hb: lut(&[
                (240, 80, 110),
                (220, 90, 150),
                (170, 90, 180),
                (120, 80, 170),
            ]),
            wall: (230, 170, 210),
            plasma: (240, 200, 220),
            o2: (255, 140, 190),
            co2: (150, 150, 255),
            membrane: (220, 140, 190),
            hypoxic: (150, 130, 210),
            nucleus: (90, 60, 170),
            mito: (240, 120, 170),
        },
        "fluorescence" => Pal {
            title: (140, 255, 200),
            label: (110, 200, 170),
            dim: (50, 100, 90),
            accent: (240, 255, 220),
            hb: lut(&[
                (255, 60, 140),
                (220, 60, 200),
                (140, 70, 230),
                (70, 90, 240),
            ]),
            wall: (80, 220, 160),
            plasma: (60, 140, 120),
            o2: (120, 255, 140),
            co2: (80, 220, 255),
            membrane: (60, 170, 140),
            hypoxic: (60, 110, 190),
            nucleus: (90, 130, 255),
            mito: (255, 200, 80),
        },
        _ => Pal {
            title: (255, 200, 190),
            label: (210, 170, 170),
            dim: (120, 96, 104),
            accent: (255, 240, 200),
            hb: lut(&[(240, 48, 56), (200, 40, 80), (140, 40, 130), (96, 48, 160)]),
            wall: (230, 160, 170),
            plasma: (200, 180, 120),
            o2: (255, 160, 140),
            co2: (110, 190, 255),
            membrane: (200, 130, 140),
            hypoxic: (130, 115, 180),
            nucleus: (160, 100, 210),
            mito: (230, 150, 90),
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

/// Haemoglobin saturation along the capillary (0 = arteriole, 1 = venule).
fn so2(f: f64) -> f64 {
    let f = f.clamp(0.0, 1.0);
    0.97 - 0.27 * (1.0 - (-2.6 * f).exp()) / (1.0 - (-2.6f64).exp())
}

fn po2(f: f64) -> f64 {
    let f = f.clamp(0.0, 1.0);
    95.0 - 55.0 * (1.0 - (-3.0 * f).exp()) / (1.0 - (-3.0f64).exp())
}

fn pco2(f: f64) -> f64 {
    40.0 + 6.0 * f.clamp(0.0, 1.0).powf(0.8)
}

#[derive(Clone, Copy)]
struct CellBox {
    x0: i32,
    w: i32,
    /// Top row of the box (may be clipped).
    y0: i32,
    h: i32,
    nucleus: (i32, i32),
    mito: (i32, i32),
}

struct Gauge {
    y0: i32,
    x0: i32,
    x1: i32,
    spark_x0: i32,
    spark_x1: i32,
}

struct Layout {
    cols: usize,
    rows: usize,
    xl: i32,
    xr: i32,
    yc: i32,
    inter: i32,
    zone_top: i32,
    zone_bot: i32,
    /// Tissue cells; the first `n_inner_up` / `n_inner_dn` of each zone sit next to the vessel.
    cells: Vec<CellBox>,
    inner_up: Vec<usize>,
    inner_dn: Vec<usize>,
    art_w: i32,
    ven_w: i32,
    gauge: Option<Gauge>,
    /// Red cell offsets around the loop and the loop length.
    rbc: Vec<f64>,
    loop_len: f64,
}

fn build_layout(cols: usize, rows: usize) -> Option<Layout> {
    let c = cols as i32;
    let r = rows as i32;
    if c < 20 || r < 7 {
        return None;
    }
    let gauge_rows = if r >= 18 && c >= 40 { 4 } else { 0 };
    let scene_bot = r - 1 - gauge_rows;
    let yc = (1 + scene_bot) / 2;
    let inter = if r >= 30 { 2 } else { 1 };
    let zone_top = 1;
    let zone_bot = scene_bot;
    let art_w = if c >= 60 { 3 } else { 1 };
    let ven_w = if c >= 60 { 4 } else { 1 };
    let xl = art_w + 2;
    let xr = c - ven_w - 3;
    let th = if r >= 22 { 4 } else { 3 };

    let mut cells = Vec::new();
    let mut inner_up = Vec::new();
    let mut inner_dn = Vec::new();
    for zone in 0..2 {
        let up = zone == 0;
        let first = if up { yc - 3 - inter } else { yc + 3 + inter };
        for tier in 0..12 {
            let edge = if up {
                first - tier * th
            } else {
                first + tier * th
            };
            let (y0, y1) = if up {
                (edge - th + 1, edge)
            } else {
                (edge, edge + th - 1)
            };
            if (up && y1 < zone_top) || (!up && y0 > zone_bot) {
                break;
            }
            let mut x = -((hash2d(tier, zone, SEED + 1) * 8.0) as i32) - 1;
            let mut k = 0;
            while x < c {
                let w = 9 + (hash2d(k, tier * 2 + zone, SEED + 2) * 8.0) as i32;
                let inner_row = y0 + 1;
                let nuc_dx =
                    2 + (hash2d(k, tier + 7 * zone, SEED + 3) * (w - 6).max(1) as f64) as i32;
                let nucleus = (x + nuc_dx, inner_row + i32::from(th >= 4 && !up));
                let mito_row = if th >= 4 {
                    if up {
                        y0 + 2
                    } else {
                        y0 + 1
                    }
                } else {
                    inner_row
                };
                let mito_x = if nuc_dx > w / 2 { x + 2 } else { x + w - 4 };
                let cb = CellBox {
                    x0: x,
                    w,
                    y0,
                    h: th,
                    nucleus,
                    mito: (mito_x, mito_row),
                };
                if tier == 0 {
                    if up {
                        inner_up.push(cells.len());
                    } else {
                        inner_dn.push(cells.len());
                    }
                }
                cells.push(cb);
                x += w + 1;
                k += 1;
            }
        }
    }

    let gauge = (gauge_rows > 0).then(|| {
        let x0 = 1;
        let x1 = c - 2;
        Gauge {
            y0: r - 4,
            x0,
            x1,
            spark_x0: x0 + 11,
            spark_x1: x1 - 19,
        }
    });

    // Red cells: varied gaps around a loop slightly longer than the screen.
    let loop_len = (xr - xl + 1 + 12) as f64;
    let mut gaps = Vec::new();
    let mut sum = 0.0;
    let mut k = 0;
    while sum < loop_len - 6.0 {
        let g = 7.0 + hash2d(k, 0, SEED + 5) * 7.0;
        gaps.push(g);
        sum += g;
        k += 1;
    }
    let scale = loop_len / sum.max(1.0);
    let mut rbc = Vec::with_capacity(gaps.len());
    let mut acc = 0.0;
    for g in gaps {
        rbc.push(acc);
        acc += g * scale;
    }

    Some(Layout {
        cols,
        rows,
        xl,
        xr,
        yc,
        inter,
        zone_top,
        zone_bot,
        cells,
        inner_up,
        inner_dn,
        art_w,
        ven_w,
        gauge,
        rbc,
        loop_len,
    })
}

struct Capillary {
    pal: Pal,
    layout: Option<Layout>,
}

/// Deterministic particle slots: yields (slot id, age in seconds) for live particles.
fn live_slots(t: f64, tn: f64, rate: f64, life: f64, mut f: impl FnMut(i32, f64)) {
    if rate <= 0.0 {
        return;
    }
    let base = tick(t, rate);
    let frac = (tn * rate).fract();
    let n = (rate * life).ceil() as i32 + 1;
    for j in 0..n {
        let slot = base.wrapping_sub(j);
        let jit = hash2d(slot, 77, SEED) * 0.8;
        let age = (frac + j as f64 - jit) / rate;
        if (0.0..life).contains(&age) {
            f(slot, age);
        }
    }
}

/// Draws a molecule label unless it would overprint another molecule.
fn put_token(surf: &mut Surface, x: f64, y: f64, txt: &str, col: Rgb, attrs: u8) {
    let (xi, yi) = (x.round() as i32, y.round() as i32);
    let n = txt.chars().count() as i32;
    let busy = (xi - 1..xi + n + 1).any(|cx| {
        surf.get(cx, yi)
            .is_some_and(|c| matches!(c.glyph, 'O' | 'C' | '₂' | '✦'))
    });
    if !busy {
        surf.draw_text(xi, yi, txt, Some(col), None, attrs);
    }
}

impl Capillary {
    fn frac_x(lay: &Layout, x: f64) -> f64 {
        ((x - lay.xl as f64) / (lay.xr - lay.xl).max(1) as f64).clamp(0.0, 1.0)
    }

    fn cell_near(lay: &Layout, up: bool, x: f64) -> Option<CellBox> {
        let list = if up { &lay.inner_up } else { &lay.inner_dn };
        let mut best: Option<(f64, CellBox)> = None;
        for &i in list {
            let cb = lay.cells[i];
            let d = (cb.mito.0 as f64 - x).abs();
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, cb));
            }
        }
        best.map(|b| b.1)
    }

    fn draw_tissue(&self, lay: &Layout, surf: &mut Surface, tn: f64) {
        let p = &self.pal;
        let up_lim = lay.yc - 3 - lay.inter;
        let dn_lim = lay.yc + 3 + lay.inter;
        for (ci, cb) in lay.cells.iter().enumerate() {
            let fx = Self::frac_x(lay, (cb.x0 + cb.w / 2) as f64);
            let depth = if cb.y0 < lay.yc {
                (up_lim - (cb.y0 + cb.h - 1)) as f64
            } else {
                (cb.y0 - dn_lim) as f64
            };
            let hyp = (fx * 0.75 + depth * 0.04).clamp(0.0, 1.0);
            let mcol = lerp_rgb(p.membrane, p.hypoxic, hyp);
            let x1 = cb.x0 + cb.w - 1;
            let y1 = cb.y0 + cb.h - 1;
            for y in cb.y0..=y1 {
                if y < lay.zone_top || y > lay.zone_bot || y > up_lim && y < dn_lim {
                    continue;
                }
                for x in cb.x0..=x1 {
                    let top = y == cb.y0;
                    let bot = y == y1;
                    let left = x == cb.x0;
                    let right = x == x1;
                    let g = match (top, bot, left, right) {
                        (true, _, true, _) => '╭',
                        (true, _, _, true) => '╮',
                        (_, true, true, _) => '╰',
                        (_, true, _, true) => '╯',
                        (true, _, _, _) | (_, true, _, _) => '─',
                        (_, _, true, _) | (_, _, _, true) => '│',
                        _ => {
                            if hash2d(x, y, SEED + 9) < 0.06 {
                                surf.set_glyph(x, y, '·', Some(scale_rgb(mcol, 0.6)), ATTR_DIM);
                            }
                            continue;
                        }
                    };
                    surf.set_glyph(x, y, g, Some(mcol), ATTR_DIM);
                }
            }
            let (nx, ny) = cb.nucleus;
            if ny > cb.y0 && ny < y1 && ny >= lay.zone_top && ny <= lay.zone_bot {
                surf.set_glyph(nx, ny, '◉', Some(p.nucleus), ATTR_NORMAL);
            }
            let (mx, my) = cb.mito;
            if my > cb.y0 && my < y1 && my >= lay.zone_top && my <= lay.zone_bot {
                let pulse = 0.5 + 0.5 * (tn * 1.3 + ci as f64 * 0.7).sin();
                let col = scale_rgb(p.mito, 0.7 + 0.3 * pulse);
                surf.draw_text(mx, my, "⊂≡⊃", Some(col), None, ATTR_NORMAL);
            }
        }

        // Interstitial gradient: O₂-rich haze near the arteriole fading toward the venule.
        for k in 0..lay.inter {
            for &y in &[lay.yc - 3 - k, lay.yc + 3 + k] {
                for x in lay.xl..=lay.xr {
                    let f = Self::frac_x(lay, x as f64);
                    let dens = 0.30 - 0.22 * f - 0.06 * k as f64;
                    let h = hash2d(x, y, SEED + 21);
                    if h < dens {
                        let col = lerp_rgb(p.o2, p.co2, f);
                        let g = if h < dens * 0.3 { '∙' } else { '·' };
                        surf.set_glyph(x, y, g, Some(scale_rgb(col, 0.75)), ATTR_DIM);
                    }
                }
            }
        }
    }

    fn draw_vessel(&self, lay: &Layout, surf: &mut Surface, t: f64, tn: f64) -> Option<f64> {
        let p = &self.pal;
        let yc = lay.yc;
        let v = lay.cols as f64 / TRANSIT_S;
        let tk = tick(t, v);
        // Capillary walls (endothelium with small inter-cell junctions) and flowing plasma.
        for x in lay.xl..=lay.xr {
            let junction = (x + 3).rem_euclid(11) == 0;
            let (g, a) = if junction {
                ('┅', ATTR_DIM)
            } else {
                ('━', ATTR_NORMAL)
            };
            surf.set_glyph(x, yc - 2, g, Some(p.wall), a);
            surf.set_glyph(x, yc + 2, g, Some(p.wall), a);
            for y in [yc - 1, yc + 1] {
                if hash2d(x.wrapping_sub(tk), y, SEED + 31) < 0.07 {
                    surf.set_glyph(x, y, '·', Some(p.plasma), ATTR_DIM);
                }
            }
        }
        // Red blood cells, single file, pulsatile flow with a slight wobble.
        let pulse_t = 0.9;
        let s = v * (tn - 0.14 * pulse_t / TAU * (TAU * tn / pulse_t).cos());
        let mut tracked = None;
        for (i, &off) in lay.rbc.iter().enumerate() {
            let wob = 0.35 * (tn * 2.3 + i as f64 * 1.7).sin();
            let pos = (off + s).rem_euclid(lay.loop_len) + lay.xl as f64 - 6.0 + wob;
            let f = Self::frac_x(lay, pos + 2.5);
            let sat = so2(f) + 0.015 * (hash2d(i as i32, 1, SEED + 6) - 0.5);
            let deox = ((0.97 - sat) / 0.27).clamp(0.0, 1.0);
            let body = lut_at(&p.hb, deox);
            let rim = scale_rgb(body, 0.8);
            let center = lerp_rgb(body, (255, 255, 255), 0.18);
            let is_tracked = i == 0;
            if is_tracked {
                tracked = Some(pos + 2.5);
            }
            let a = if is_tracked { ATTR_BOLD } else { ATTR_NORMAL };
            let x0 = pos.floor() as i32;
            let half = pos - pos.floor() >= 0.5;
            let (l, r) = if half { ('▐', '▌') } else { ('◖', '◗') };
            surf.set_glyph(x0, yc, l, Some(rim), a);
            surf.set_glyph(x0 + 1, yc, '█', Some(body), a);
            surf.set_glyph(x0 + 2, yc, '▒', Some(center), a);
            surf.set_glyph(x0 + 3, yc, '█', Some(body), a);
            surf.set_glyph(x0 + 4, yc, r, Some(rim), a);
            if is_tracked {
                surf.set_glyph(x0 + 2, yc - 1, '▾', Some(p.accent), ATTR_BOLD);
            }
        }
        tracked
    }

    /// The arteriole (left, flowing down) or venule (right, flowing up) the capillary bridges.
    fn draw_feeder(&self, lay: &Layout, surf: &mut Surface, tn: f64, arterial: bool) {
        let p = &self.pal;
        let yc = lay.yc;
        let (wl, wr, lum) = if arterial {
            (0, lay.art_w + 1, lay.art_w)
        } else {
            (
                lay.cols as i32 - lay.ven_w - 2,
                lay.cols as i32 - 1,
                lay.ven_w,
            )
        };
        let tint = if arterial { p.o2 } else { p.co2 };
        let wcol = lerp_rgb(p.wall, tint, 0.3);
        let (y0, y1) = (lay.zone_top, lay.zone_bot);
        for y in y0..=y1 {
            for x in (wl + 1)..wr {
                surf.set_glyph(x, y, ' ', None, ATTR_NORMAL);
            }
            let open = (y - yc).abs() <= 1;
            let inner = if arterial { wr } else { wl };
            let outer = if arterial { wl } else { wr };
            surf.set_glyph(outer, y, '┃', Some(wcol), ATTR_NORMAL);
            if !open {
                let g = match (arterial, y - yc) {
                    (true, -2) => '┗',
                    (true, 2) => '┏',
                    (false, -2) => '┛',
                    (false, 2) => '┓',
                    _ => '┃',
                };
                surf.set_glyph(inner, y, g, Some(wcol), ATTR_NORMAL);
            }
        }
        let h = (y1 - y0 + 1).max(1) as f64;
        let speed = h / 2.2;
        let deox = if arterial { 0.0 } else { 1.0 };
        let col = lut_at(&p.hb, deox);
        let seed = if arterial { SEED + 60 } else { SEED + 61 };
        for k in 0..lum {
            let n = ((h / 3.2) as i32).max(1);
            for j in 0..n {
                let off = j as f64 * h / n as f64 + hash2d(k, j, seed) * 2.5;
                let travel = (speed * (1.0 + 0.12 * k as f64) * tn + off).rem_euclid(h);
                let yy = if arterial { travel } else { h - 1.0 - travel };
                let y = y0 + (yy.floor() as i32).clamp(0, (h as i32 - 1).max(0));
                let a = if hash2d(k, j, seed + 1) < 0.3 {
                    ATTR_BOLD
                } else {
                    ATTR_NORMAL
                };
                surf.set_glyph(wl + 1 + k, y, '●', Some(col), a);
            }
            for y in y0..=y1 {
                if surf.get(wl + 1 + k, y).is_some_and(|c| c.glyph == ' ')
                    && hash2d(
                        k,
                        y.wrapping_sub(tick(tn, speed) * if arterial { 1 } else { -1 }),
                        seed + 2,
                    ) < 0.1
                {
                    surf.set_glyph(wl + 1 + k, y, '·', Some(p.plasma), ATTR_DIM);
                }
            }
        }
    }

    fn draw_gases(&self, lay: &Layout, surf: &mut Surface, t: f64, tn: f64) {
        let p = &self.pal;
        let len = (lay.xr - lay.xl + 1) as f64;
        let v = lay.cols as f64 / TRANSIT_S;
        // O₂: plasma -> across the wall -> into a tissue cell's mitochondrion.
        live_slots(t, tn, len / 13.0, O2_LIFE, |slot, age| {
            let h1 = hash2d(slot, 1, SEED + 40);
            let up = hash2d(slot, 2, SEED + 40) < 0.5;
            let xs = lay.xl as f64 + 3.0 + (len - 6.0) * h1.powf(1.6);
            let Some(cb) = Self::cell_near(lay, up, xs) else {
                return;
            };
            let a = age / O2_LIFE;
            let (mx, my) = (cb.mito.0 as f64 + 1.0, cb.mito.1 as f64);
            let ys = if up { lay.yc - 1 } else { lay.yc + 1 } as f64;
            if a > 0.86 {
                if a < 0.97 {
                    surf.draw_text(cb.mito.0, cb.mito.1, "⊂✦⊃", Some(p.accent), None, ATTR_BOLD);
                }
                return;
            }
            let k = ease_in_out_cubic(a / 0.86);
            let jx = (value_noise2d(age * 2.5, slot as f64 * 0.37, SEED + 41) - 0.5) * 2.4;
            let x = xs + (mx - xs) * k + jx * (1.0 - k);
            let y = ys + (my - ys) * k;
            let crossing = (y - lay.yc as f64).abs() < 3.0;
            let at = if crossing {
                ATTR_BOLD
            } else if a > 0.7 {
                ATTR_DIM
            } else {
                ATTR_NORMAL
            };
            put_token(surf, x, y, "O₂", p.o2, at);
        });
        // CO₂: mitochondrion -> out of the cell -> into the plasma -> swept downstream.
        live_slots(t, tn, len / 16.0, CO2_LIFE, |slot, age| {
            let up = hash2d(slot, 2, SEED + 50) < 0.5;
            let list = if up { &lay.inner_up } else { &lay.inner_dn };
            if list.is_empty() {
                return;
            }
            let idx = list
                [((hash2d(slot, 1, SEED + 50) * list.len() as f64) as usize).min(list.len() - 1)];
            let cb = lay.cells[idx];
            let a = age / CO2_LIFE;
            let (sx, sy) = (cb.mito.0 as f64, cb.mito.1 as f64);
            let ye = if up { lay.yc - 1 } else { lay.yc + 1 } as f64;
            let xe = sx + (hash2d(slot, 3, SEED + 50) - 0.5) * 6.0;
            let (x, y) = if a < 0.6 {
                let k = ease_in_out_cubic(a / 0.6);
                let jx = (value_noise2d(age * 2.2, slot as f64 * 0.41, SEED + 51) - 0.5) * 2.0;
                (sx + (xe - sx) * k + jx * (1.0 - k), sy + (ye - sy) * k)
            } else {
                (xe + v * 0.8 * (age - 0.6 * CO2_LIFE), ye)
            };
            let at = if a > 0.85 {
                ATTR_DIM
            } else if (y - lay.yc as f64).abs() < 3.0 {
                ATTR_BOLD
            } else {
                ATTR_NORMAL
            };
            put_token(surf, x, y, "CO₂", p.co2, at);
        });
    }

    fn draw_gauge(
        &self,
        lay: &Layout,
        g: &Gauge,
        surf: &mut Surface,
        tracked: Option<f64>,
        tn: f64,
    ) {
        let p = &self.pal;
        let w = g.x1 - g.x0 + 1;
        surf.draw_box(
            g.x0,
            g.y0,
            w,
            4,
            Some(p.dim),
            None,
            ATTR_DIM,
            anim_core::BoxStyle::Rounded,
            false,
        );
        surf.draw_text(
            g.x0 + 2,
            g.y0,
            " partial pressure along the capillary ",
            Some(p.label),
            None,
            ATTR_NORMAL,
        );
        let tail = " arteriole → venule ";
        let tx = g.x1 - 1 - tail.chars().count() as i32;
        if tx > g.x0 + 42 {
            surf.draw_text(tx, g.y0, tail, Some(p.dim), None, ATTR_DIM);
        }
        let breathe = 1.5 * (tn * TAU / 4.5).sin();
        let span = (g.spark_x1 - g.spark_x0).max(1);
        let cursor = tracked.map(|x| {
            let f = Self::frac_x(lay, x);
            (g.spark_x0 + (f * span as f64).round() as i32, f)
        });
        let rows = [(g.y0 + 1, "pO₂ ", true), (g.y0 + 2, "pCO₂", false)];
        for (y, name, is_o2) in rows {
            let base = if is_o2 { p.o2 } else { p.co2 };
            surf.draw_text(g.x0 + 2, y, name, Some(base), None, ATTR_BOLD);
            let (lo, hi) = if is_o2 {
                (po2(0.0), po2(1.0))
            } else {
                (pco2(0.0), pco2(1.0))
            };
            surf.draw_text(
                g.spark_x0 - 4,
                y,
                &format!("{:>3}", lo.round() as i32),
                Some(p.label),
                None,
                ATTR_DIM,
            );
            for x in g.spark_x0..=g.spark_x1 {
                let f = (x - g.spark_x0) as f64 / span as f64;
                let norm = if is_o2 {
                    (po2(f) + breathe - 30.0) / 70.0
                } else {
                    (pco2(f) - breathe * 0.2 - 38.0) / 10.0
                };
                let gi = ((norm.clamp(0.0, 1.0) * 7.0).round() as usize).min(7);
                let on_cursor = cursor.is_some_and(|(cx, _)| cx == x);
                let (col, a) = if on_cursor {
                    (p.accent, ATTR_BOLD)
                } else {
                    (
                        lerp_rgb(scale_rgb(base, 0.55), base, f.min(1.0 - f) + 0.5),
                        ATTR_NORMAL,
                    )
                };
                surf.set_glyph(x, y, SPARK[gi], Some(col), a);
            }
            surf.draw_text(
                g.spark_x1 + 2,
                y,
                &format!("{:>2} mmHg", hi.round() as i32),
                Some(p.label),
                None,
                ATTR_DIM,
            );
        }
        if let Some((cx, f)) = cursor {
            if cx >= g.spark_x0 && cx <= g.spark_x1 {
                surf.set_glyph(cx, g.y0 + 3, '▲', Some(p.accent), ATTR_BOLD);
            }
            let rx = g.spark_x1 + 11;
            if rx + 7 < g.x1 {
                let sat = (so2(f) * 100.0).round() as i32;
                surf.draw_text(
                    rx,
                    g.y0 + 1,
                    &format!("SO₂{sat:>3}%"),
                    Some(lut_at(&p.hb, (0.97 - so2(f)) / 0.27)),
                    None,
                    ATTR_BOLD,
                );
                surf.draw_text(
                    rx,
                    g.y0 + 2,
                    &format!("pO₂{:>4}", po2(f).round() as i32),
                    Some(p.label),
                    None,
                    ATTR_DIM,
                );
            }
        }
    }

    fn draw_labels(&self, lay: &Layout, surf: &mut Surface) {
        let p = &self.pal;
        let c = lay.cols as i32;
        surf.draw_text(
            1,
            0,
            "CAPILLARY GAS EXCHANGE",
            Some(p.title),
            None,
            ATTR_BOLD,
        );
        let items: [(&str, Rgb, &str); 4] = [
            ("●", lut_at(&p.hb, 0.0), "HbO₂"),
            ("●", lut_at(&p.hb, 1.0), "Hb"),
            ("O₂", p.o2, "out"),
            ("CO₂", p.co2, "in"),
        ];
        let total: i32 = items
            .iter()
            .map(|(g, _, s)| (g.chars().count() + s.chars().count()) as i32 + 4)
            .sum();
        let mut x = c - total;
        if x > 25 {
            for (g, col, txt) in items {
                surf.draw_text(x, 0, g, Some(col), None, ATTR_BOLD);
                x += g.chars().count() as i32 + 1;
                surf.draw_text(x, 0, txt, Some(p.label), None, ATTR_DIM);
                x += txt.chars().count() as i32 + 3;
            }
        }
        let lbl_y = lay.yc - 3;
        let a = "◂ arteriole ";
        let v = " venule ▸";
        if lay.xr - lay.xl > 26 {
            surf.draw_text(
                lay.xl,
                lbl_y,
                a,
                Some(lerp_rgb(p.label, p.o2, 0.5)),
                None,
                ATTR_BOLD,
            );
            let vx = lay.xr + 1 - v.chars().count() as i32;
            surf.draw_text(
                vx,
                lbl_y,
                v,
                Some(lerp_rgb(p.label, p.co2, 0.5)),
                None,
                ATTR_BOLD,
            );
        }
    }
}

impl Animation for Capillary {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        let stale = self
            .layout
            .as_ref()
            .is_none_or(|l| l.cols != surf.cols || l.rows != surf.rows);
        if stale {
            self.layout = build_layout(surf.cols, surf.rows);
        }
        let Some(lay) = self.layout.as_ref() else {
            return;
        };
        let tn = if t.is_finite() {
            t.rem_euclid(TICK_PERIOD)
        } else {
            0.0
        };
        self.draw_tissue(lay, surf, tn);
        let tracked = self.draw_vessel(lay, surf, t, tn);
        self.draw_gases(lay, surf, t, tn);
        self.draw_feeder(lay, surf, tn, true);
        self.draw_feeder(lay, surf, tn, false);
        self.draw_labels(lay, surf);
        if let Some(g) = lay.gauge.as_ref() {
            self.draw_gauge(lay, g, surf, tracked, tn);
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(Capillary {
        pal: palette_spec(palette),
        layout: None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gradients_run_downhill() {
        assert!(so2(0.0) > so2(0.5) && so2(0.5) > so2(1.0));
        assert!(po2(0.0) > po2(1.0));
        assert!(pco2(1.0) > pco2(0.0));
    }

    #[test]
    fn slots_have_bounded_ages() {
        let mut n = 0;
        live_slots(12.3, 12.3, 5.0, 2.0, |_, age| {
            assert!((0.0..2.0).contains(&age));
            n += 1;
        });
        assert!(n > 3);
    }
}
