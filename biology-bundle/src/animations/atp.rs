//! ATP synthase and the proton gradient: a phospholipid bilayer runs down the screen between a
//! crowded, proton-rich intermembrane space and the matrix. Electron-transport complexes pass
//! electrons along and pump H⁺ uphill; protons trickle back one by one through the c-ring of ATP
//! synthase, spinning the γ stalk so the α₃β₃ head cycles its β sites and pops out ATP.

use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, scale_rgb, smoothstep, value_noise2d, AirflowOpts,
    AnimError, Animation, AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
    TICK_PERIOD,
};
use std::f64::consts::{PI, TAU};

pub const META: AnimationMeta = AnimationMeta {
    slug: "atp",
    title: "ATP Synthase Turbine",
    description: "Protons crowd one side of a phospholipid bilayer while electron-transport complexes pump more across; they trickle back through ATP synthase's c-ring, spinning the γ stalk so the α₃β₃ head flashes ADP + Pᵢ → ATP and new ATP drifts off into the matrix.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "biology",
    palettes: &["mitochondria", "chloroplast", "blueprint"],
    palette_swatches: &[
        [(255, 96, 120), (236, 196, 140), (255, 206, 72)],
        [(255, 160, 60), (120, 200, 100), (250, 240, 120)],
        [(120, 200, 255), (70, 110, 170), (255, 190, 90)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

/// c-subunits in the rotor ring (protons per revolution).
const C_SUBUNITS: f64 = 8.0;
/// Nominal rotor speed (rad/s) at a full gradient.
const OMEGA0: f64 = 2.3;

struct Pal {
    head: Rgb,
    tail: Rgb,
    proton: Rgb,
    electron: Rgb,
    complex: [Rgb; 3],
    rotor: [Rgb; 3],
    alpha: [Rgb; 3],
    beta: [Rgb; 3],
    stator: Rgb,
    atp: Rgb,
    text: Rgb,
    dim: Rgb,
}

fn palette(name: &str) -> Pal {
    match name {
        "chloroplast" => Pal {
            head: (120, 200, 100),
            tail: (70, 120, 70),
            proton: (255, 160, 60),
            electron: (200, 240, 255),
            complex: [(30, 80, 50), (70, 160, 100), (170, 236, 170)],
            rotor: [(40, 90, 60), (110, 190, 130), (210, 250, 210)],
            alpha: [(40, 90, 50), (110, 180, 90), (200, 240, 170)],
            beta: [(70, 90, 30), (190, 200, 70), (255, 250, 170)],
            stator: (130, 160, 120),
            atp: (250, 240, 120),
            text: (210, 236, 200),
            dim: (100, 130, 100),
        },
        "blueprint" => Pal {
            head: (120, 170, 230),
            tail: (60, 90, 140),
            proton: (120, 200, 255),
            electron: (255, 255, 255),
            complex: [(30, 50, 90), (70, 110, 170), (170, 200, 240)],
            rotor: [(40, 60, 110), (100, 150, 220), (210, 230, 255)],
            alpha: [(30, 50, 90), (80, 120, 190), (180, 210, 250)],
            beta: [(40, 70, 120), (110, 170, 230), (230, 244, 255)],
            stator: (110, 130, 170),
            atp: (255, 190, 90),
            text: (200, 220, 245),
            dim: (90, 110, 150),
        },
        _ => Pal {
            head: (236, 196, 140),
            tail: (150, 110, 90),
            proton: (255, 96, 120),
            electron: (110, 230, 255),
            complex: [(70, 40, 80), (150, 90, 170), (230, 190, 250)],
            rotor: [(60, 70, 110), (120, 150, 220), (220, 230, 255)],
            alpha: [(80, 50, 40), (200, 120, 80), (255, 210, 170)],
            beta: [(90, 70, 20), (220, 170, 60), (255, 240, 170)],
            stator: (170, 150, 170),
            atp: (255, 206, 72),
            text: (236, 222, 214),
            dim: (130, 110, 120),
        },
    }
}

/// Proton gradient (0..1) — ETC bursts push it up, synthase draws it down.
fn gradient(t: f64) -> f64 {
    (0.66 + 0.18 * (0.21 * t).sin() + 0.08 * (0.53 * t + 1.0).sin()).clamp(0.0, 1.0)
}

/// Rotor angle: the integral of a speed proportional to the gradient.
fn rotor_angle(t: f64) -> f64 {
    let k = OMEGA0 / 1.06;
    k * (0.4 * t + 0.66 * t - 0.18 / 0.21 * (0.21 * t).cos() - 0.08 / 0.53 * (0.53 * t + 1.0).cos())
}

fn rotor_speed(t: f64) -> f64 {
    OMEGA0 / 1.06 * (0.4 + gradient(t))
}

struct Complex {
    y: i32,
    name: &'static str,
}

struct Layout {
    cols: usize,
    rows: usize,
    hud: bool,
    top: i32,
    bot: i32,
    /// Membrane centre column.
    mx: i32,
    complexes: Vec<Complex>,
    /// Rotor (Fo) centre row, F1 head centre and radii.
    sy: i32,
    ring_r: f64,
    fx: f64,
    rx: f64,
    ry: f64,
}

fn build_layout(cols: usize, rows: usize) -> Layout {
    let (c, r) = (cols as i32, rows as i32);
    let hud = r >= 16 && c >= 60;
    let top = if hud { 1 } else { 0 };
    let bot = if hud { r - 2 } else { r - 1 };
    let mx = ((c as f64) * 0.38) as i32;
    let rx = ((c as f64) / 11.0).clamp(4.0, 10.0);
    let ry = (rx * 0.45)
        .clamp(2.0, 4.5)
        .min(((bot - top) as f64 / 3.0).max(1.0));
    let ring_r = (ry * 0.62).clamp(1.2, 2.8);
    let span = (bot - top) as f64;
    let etc = r >= 16;
    let sy = if etc {
        (top as f64 + span * 0.74).round() as i32
    } else {
        (top as f64 + span * 0.5).round() as i32
    }
    .min(bot - ry.ceil() as i32)
    .max(top + 1);
    let fx = mx as f64 + 8.0 + rx;
    let mut complexes = Vec::new();
    if etc {
        let first = top + 3;
        let last = sy - ring_r as i32 - 5;
        let names: &[&'static str] = if last - first >= 10 {
            &["I", "III", "IV"]
        } else if last - first >= 4 {
            &["I", "IV"]
        } else if last >= first {
            &["I"]
        } else {
            &[]
        };
        let k = names.len().saturating_sub(1).max(1) as f64;
        for (i, name) in names.iter().enumerate() {
            let y = first + ((last - first) as f64 * i as f64 / k).round() as i32;
            complexes.push(Complex { y, name });
        }
    }
    Layout {
        cols,
        rows,
        hud,
        top,
        bot,
        mx,
        complexes,
        sy,
        ring_r,
        fx,
        rx,
        ry,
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

fn is_blank(surf: &Surface, x: i32, y: i32) -> bool {
    surf.get(x, y).is_some_and(|c| c.glyph == ' ')
}

struct AtpAnim {
    pal: Pal,
    complex_lut: Vec<Rgb>,
    rotor_lut: Vec<Rgb>,
    alpha_lut: Vec<Rgb>,
    beta_lut: Vec<Rgb>,
    layout: Option<Layout>,
}

impl AtpAnim {
    fn new(name: &str) -> Self {
        let pal = palette(name);
        Self {
            complex_lut: build_oklab_lut(&pal.complex, 24),
            rotor_lut: build_oklab_lut(&pal.rotor, 24),
            alpha_lut: build_oklab_lut(&pal.alpha, 24),
            beta_lut: build_oklab_lut(&pal.beta, 24),
            pal,
            layout: None,
        }
    }

    /// Rows where the bilayer is replaced by a protein.
    fn membrane_blocked(l: &Layout, y: i32) -> bool {
        let n = l.ring_r as i32;
        let ring = y >= l.sy - n - 1 && y <= l.sy + n;
        let cplx = l.complexes.iter().any(|c| (y - c.y).abs() <= 1);
        ring || cplx
    }

    fn draw_bilayer(&self, surf: &mut Surface, l: &Layout, tn: f64) {
        let mx = l.mx;
        for y in l.top..=l.bot {
            if Self::membrane_blocked(l, y) {
                continue;
            }
            for (side, hx, tx) in [(0, mx - 2, mx - 1), (1, mx + 2, mx + 1)] {
                let n = value_noise2d(y as f64 * 0.9 + side as f64 * 7.0, tn * 0.6, 0x21);
                let head = if n > 0.62 { '◍' } else { '●' };
                let shade = 0.75 + 0.25 * n;
                surf.set_glyph(
                    hx,
                    y,
                    head,
                    Some(scale_rgb(self.pal.head, shade)),
                    ATTR_NORMAL,
                );
                let tail = if (y + side + (tn * 1.3 + n * 3.0) as i32) % 3 == 0 {
                    '┊'
                } else {
                    '╎'
                };
                surf.set_glyph(tx, y, tail, Some(self.pal.tail), ATTR_DIM);
            }
        }
    }

    fn draw_protons(&self, surf: &mut Surface, l: &Layout, tn: f64) {
        let g = gradient(tn);
        let cols = l.cols as i32;
        let (top, bot) = (l.top, l.bot);
        let h = (bot - top + 1).max(1) as f64;
        // Intermembrane space: dense; matrix: sparse.
        for (side, x0, x1, density) in [
            (0, 0, l.mx - 4, 0.11 * (0.45 + g)),
            (1, l.mx + 4, cols - 1, 0.018 * (1.3 - g)),
        ] {
            let w = (x1 - x0).max(0) as f64;
            let n_max = (w * h * 0.11 * 1.45) as i32;
            let n_vis = (w * h * density) as i32;
            for i in 0..n_max.min(4000) {
                let seed = side * 0x100 + 0x30;
                let hx = hash2d(i, 1, seed);
                let hy = hash2d(i, 2, seed);
                let jx =
                    (value_noise2d(tn * 0.45 + i as f64 * 0.37, i as f64, seed + 1) - 0.5) * 5.0;
                let jy = (value_noise2d(tn * 0.4, i as f64 * 1.9, seed + 2) - 0.5) * 2.4;
                let x = (x0 as f64 + hx * w + jx).clamp(x0 as f64, x1 as f64) as i32;
                let y = (top as f64 + hy * h + jy).clamp(top as f64, bot as f64) as i32;
                if i >= n_vis {
                    continue;
                }
                if !is_blank(surf, x, y) {
                    continue;
                }
                let depth = hash2d(i, 3, seed);
                let (fg, attrs) = if depth > 0.7 {
                    (self.pal.proton, ATTR_BOLD)
                } else if depth > 0.3 {
                    (scale_rgb(self.pal.proton, 0.8), ATTR_NORMAL)
                } else {
                    (scale_rgb(self.pal.proton, 0.55), ATTR_DIM)
                };
                surf.set_glyph(x, y, '+', Some(fg), attrs);
            }
        }
    }

    fn draw_complexes(&self, surf: &mut Surface, l: &Layout, tn: f64) {
        if l.complexes.is_empty() {
            return;
        }
        let mx = l.mx;
        // Electron path: NADH → I → Q (in membrane) → III → cyt c (IMS side) → IV → O₂.
        let m = mx as f64 + 0.5;
        let ys: Vec<f64> = l.complexes.iter().map(|c| c.y as f64 + 0.5).collect();
        let mut path = vec![(m + 10.0, ys[0]), (m, ys[0])];
        for i in 1..ys.len() {
            if i >= 2 {
                path.push((m - 6.0, ys[i - 1]));
                path.push((m - 6.0, ys[i]));
            }
            path.push((m, ys[i]));
        }
        path.push((m + 10.0, ys[ys.len() - 1]));
        let lens: Vec<f64> = path
            .windows(2)
            .map(|w| (w[1].0 - w[0].0).abs() * 0.5 + (w[1].1 - w[0].1).abs())
            .collect();
        let total: f64 = lens.iter().sum();
        let point = |mut d: f64| -> (f64, f64) {
            for (i, &len) in lens.iter().enumerate() {
                if d <= len || i == lens.len() - 1 {
                    let u = (d / len.max(1e-6)).clamp(0.0, 1.0);
                    let (a, b) = (path[i], path[i + 1]);
                    return (a.0 + (b.0 - a.0) * u, a.1 + (b.1 - a.1) * u);
                }
                d -= len;
            }
            path[0]
        };
        // Faint guide of the chain.
        for k in 0..((total * 2.0) as i32) {
            let (x, y) = point(k as f64 * 0.5);
            if is_blank(surf, x as i32, y as i32) && k % 2 == 0 {
                surf.set_glyph(
                    x as i32,
                    y as i32,
                    '·',
                    Some(scale_rgb(self.pal.electron, 0.35)),
                    ATTR_DIM,
                );
            }
        }

        // Electrons hopping along the chain (hidden while inside a complex).
        let speed = 6.0;
        for e in 0..4 {
            let d = (tn * speed + e as f64 * total / 4.0).rem_euclid(total);
            let (x, y) = point(d);
            surf.set_glyph(x as i32, y as i32, '•', Some(self.pal.electron), ATTR_BOLD);
            let (tx, ty) = point((d - 0.8).max(0.0));
            if (tx as i32, ty as i32) != (x as i32, y as i32) {
                surf.set_glyph(
                    tx as i32,
                    ty as i32,
                    '∙',
                    Some(scale_rgb(self.pal.electron, 0.6)),
                    ATTR_DIM,
                );
            }
        }

        // Complexes spanning the membrane.
        let pump_period = 1.35;
        for (ci, c) in l.complexes.iter().enumerate() {
            let phase = tn / pump_period + ci as f64 * 0.37;
            let u = phase.fract();
            let glow = 1.0 - smoothstep(0.0, 0.35, u);
            let w = 4;
            for dy in -1..=1 {
                for dx in -w..=w {
                    let x = mx + dx;
                    let y = c.y + dy;
                    let edge = dx.abs() == w;
                    let lam = 0.55 + 0.25 * (1.0 - dx.abs() as f64 / w as f64) - 0.15 * dy as f64;
                    let fg = lerp_rgb(
                        lut_at(&self.complex_lut, lam),
                        self.pal.complex[2],
                        0.3 * glow,
                    );
                    let ch = match (dy, edge, dx < 0) {
                        (-1, true, true) => '▗',
                        (-1, true, false) => '▖',
                        (-1, false, _) => '▄',
                        (1, true, true) => '▝',
                        (1, true, false) => '▘',
                        (1, false, _) => '▓',
                        (_, true, true) => '▐',
                        (_, true, false) => '▌',
                        _ => '█',
                    };
                    let attrs = if dy == 1 { ATTR_DIM } else { ATTR_NORMAL };
                    surf.set_glyph(x, y, ch, Some(fg), attrs);
                }
            }
            let nx = mx - (c.name.len() as i32 - 1) / 2;
            surf.draw_text(nx - 1, c.y, " ", None, None, ATTR_NORMAL);
            put_str(surf, nx, c.y, c.name, self.pal.text, ATTR_BOLD);
            surf.draw_text(nx + c.name.len() as i32, c.y, " ", None, None, ATTR_NORMAL);

            // Pumped protons: matrix → through the complex → intermembrane space.
            let pumps = if ci == 2 { 1 } else { 2 };
            for p in 0..pumps {
                let up = (u - 0.08 * p as f64) / 0.55;
                if !(0.0..1.0).contains(&up) {
                    continue;
                }
                let x = mx as f64 + 6.0 - 15.0 * smoothstep(0.0, 1.0, up);
                let y = c.y + if p == 0 { -1 } else { 1 };
                let yy = if (x - mx as f64).abs() <= w as f64 {
                    c.y + if p == 0 { -1 } else { 1 }
                } else {
                    y
                };
                let attrs = if up < 0.85 { ATTR_BOLD } else { ATTR_NORMAL };
                surf.set_glyph(x as i32, yy, '+', Some(self.pal.proton), attrs);
                surf.set_glyph(
                    x as i32 + 1,
                    yy,
                    '‹',
                    Some(scale_rgb(self.pal.proton, 0.6)),
                    ATTR_DIM,
                );
            }
        }

        // Chemistry labels on the matrix side.
        if l.hud {
            let lx = mx + 8;
            put_str(
                surf,
                lx,
                l.complexes[0].y - 1,
                "NADH → NAD⁺",
                self.pal.dim,
                ATTR_NORMAL,
            );
            let last = &l.complexes[l.complexes.len() - 1];
            if l.complexes.len() > 1 {
                put_str(surf, lx, last.y + 1, "½O₂ → H₂O", self.pal.dim, ATTR_NORMAL);
                put_str(
                    surf,
                    mx + 1,
                    (l.complexes[0].y + l.complexes[1].y) / 2,
                    "Q",
                    self.pal.electron,
                    ATTR_DIM,
                );
            }
            if l.complexes.len() > 2 {
                let cy = (l.complexes[1].y + l.complexes[2].y) / 2;
                put_str(surf, mx - 11, cy, "cyt c", self.pal.electron, ATTR_DIM);
            }
        }
    }

    fn draw_synthase(&self, surf: &mut Surface, l: &Layout, tn: f64, theta: f64) {
        let mx = l.mx;
        let sy = l.sy;
        let r = l.ring_r;
        let n_rows = r as i32;

        // Stator a-subunit with its half-channel, above the ring.
        let ya = sy - n_rows - 1;
        for dx in -3..=3 {
            surf.set_glyph(mx + dx, ya, '▄', Some(self.pal.stator), ATTR_NORMAL);
        }
        surf.set_glyph(
            mx - 3,
            ya + 1,
            '▐',
            Some(scale_rgb(self.pal.stator, 0.8)),
            ATTR_NORMAL,
        );

        // c-ring seen side-on: subunits sweep around the horizontal axis.
        for y in (sy - n_rows)..=(sy + n_rows) {
            for dx in -2i32..=2 {
                let fg = lut_at(&self.rotor_lut, 0.25 + 0.1 * (2 - dx.abs()) as f64);
                surf.set_glyph(mx + dx, y, '▒', Some(fg), ATTR_DIM);
            }
        }
        for k in 0..C_SUBUNITS as i32 {
            let a = theta + k as f64 * TAU / C_SUBUNITS;
            let depth = a.cos();
            if depth < -0.1 {
                continue;
            }
            let y = (sy as f64 + 0.5 + (n_rows as f64 + 0.45) * a.sin()).floor() as i32;
            let fg = lut_at(&self.rotor_lut, 0.45 + 0.55 * depth);
            let attrs = if depth > 0.6 { ATTR_BOLD } else { ATTR_NORMAL };
            for dx in -2i32..=2 {
                let ch = if dx.abs() == 2 { '▐' } else { '█' };
                let ch = if dx == 2 { '▌' } else { ch };
                surf.set_glyph(mx + dx, y, ch, Some(fg), attrs);
            }
        }

        // Peripheral stalk from the stator over to the F1 head.
        let head_top = (sy as f64 + 0.5 - l.ry).floor() as i32;
        let stalk_x = (l.fx + l.rx * 0.45) as i32;
        let sfg = scale_rgb(self.pal.stator, 0.85);
        let stalk_y = ya.min(head_top - 1);
        for y in (stalk_y + 1)..=ya {
            surf.set_glyph(mx + 4, y, '│', Some(sfg), ATTR_NORMAL);
        }
        surf.set_glyph(mx + 4, ya, '┘', Some(sfg), ATTR_NORMAL);
        surf.set_glyph(mx + 4, stalk_y, '╭', Some(sfg), ATTR_NORMAL);
        if stalk_y == ya {
            surf.set_glyph(mx + 4, ya, '─', Some(sfg), ATTR_NORMAL);
        }
        for x in (mx + 5)..stalk_x {
            surf.set_glyph(x, stalk_y, '─', Some(sfg), ATTR_NORMAL);
        }
        surf.set_glyph(stalk_x, stalk_y, '╮', Some(sfg), ATTR_NORMAL);
        for y in (stalk_y + 1)..head_top {
            surf.set_glyph(stalk_x, y, '│', Some(sfg), ATTR_NORMAL);
        }

        // Central γ stalk: a twisted shaft whose glyphs roll with the rotor.
        let shaft = ['│', '╱', '─', '╲'];
        let head_left = (l.fx - l.rx * 0.9) as i32;
        for x in (mx + 3)..head_left.max(mx + 4) {
            let ph = (theta * 4.0 / TAU + (x - mx) as f64 * 0.5).rem_euclid(4.0);
            let ch = shaft[(ph as usize).min(3)];
            surf.set_glyph(x, sy, ch, Some(lut_at(&self.rotor_lut, 0.85)), ATTR_BOLD);
        }
        let hub = ['◐', '◓', '◑', '◒'];
        let hub_i = ((theta / TAU * 4.0).rem_euclid(4.0) as usize).min(3);
        surf.set_glyph(
            mx + 3,
            sy,
            hub[hub_i],
            Some(lut_at(&self.rotor_lut, 1.0)),
            ATTR_BOLD,
        );

        // α₃β₃ head: alternating sectors; β sites cycle open → loose → tight.
        let step = TAU / 3.0;
        let n = (theta / step).floor() as i64;
        let since_release = (theta - n as f64 * step) / rotor_speed(tn).max(0.1);
        let flash = 1.0 - smoothstep(0.0, 0.7, since_release);
        let (fx, rx, ry) = (l.fx, l.rx, l.ry);
        let cy = sy as f64 + 0.5;
        for y in (cy - ry - 1.0) as i32..=(cy + ry + 1.0) as i32 {
            for x in (fx - rx - 1.0) as i32..=(fx + rx + 1.0) as i32 {
                let dx = (x as f64 + 0.5 - fx) / rx;
                let dy = (y as f64 + 0.5 - cy) / ry;
                let d2 = dx * dx + dy * dy;
                if d2 > 1.0 {
                    continue;
                }
                let nz = (1.0 - d2).sqrt();
                let lam = (0.7 * nz - 0.25 * dx - 0.35 * dy).clamp(0.0, 1.0);
                let phi = dy.atan2(dx).rem_euclid(TAU);
                let sf = phi / (TAU / 6.0) + 0.5;
                let s = (sf.floor() as i64).rem_euclid(6);
                let fr = sf - sf.floor();
                let arc = fr.min(1.0 - fr) * (TAU / 6.0) * d2.sqrt() * rx;
                let edge = arc < 0.45 && d2 > 0.05;
                let (fg, attrs) = if s % 2 == 0 {
                    (lut_at(&self.alpha_lut, 0.15 + 0.75 * lam), ATTR_NORMAL)
                } else {
                    let j = s / 2;
                    let state = (n + j).rem_euclid(3);
                    let level = match state {
                        0 => 0.3 + 0.3 * flash,
                        1 => 0.6,
                        _ => 0.95,
                    };
                    let a = if state == 2 { ATTR_BOLD } else { ATTR_NORMAL };
                    (lut_at(&self.beta_lut, level * (0.45 + 0.55 * lam)), a)
                };
                let ch = if edge {
                    '░'
                } else if lam > 0.55 {
                    '█'
                } else if lam > 0.3 {
                    '▓'
                } else {
                    '▒'
                };
                let attrs = if edge || lam < 0.2 { ATTR_DIM } else { attrs };
                surf.set_glyph(x, y, ch, Some(fg), attrs);
            }
        }
        surf.set_glyph(
            fx as i32,
            sy,
            hub[(hub_i + 2) % 4],
            Some(lut_at(&self.rotor_lut, 1.0)),
            ATTR_BOLD,
        );
        if rx >= 6.0 && ry >= 2.5 {
            for s in 0..6i64 {
                let a = s as f64 * TAU / 6.0;
                let x = (fx + a.cos() * rx * 0.62) as i32;
                let y = (cy + a.sin() * ry * 0.62) as i32;
                let ch = if s % 2 == 0 { 'α' } else { 'β' };
                surf.set_glyph(x, y, ch, Some(self.pal.text), ATTR_BOLD);
            }
        }

        // Protons trickling through Fo: IMS → half-channel → ring → matrix.
        let p_step = TAU / C_SUBUNITS;
        let j_now = (theta / p_step).floor() as i64;
        for j in (j_now - 8)..=(j_now + 3) {
            let ph = theta - j as f64 * p_step;
            let (x, y, attrs) = if ph < -1.2 {
                continue;
            } else if ph < 0.0 {
                // Funnelling into the stator half-channel.
                let u = (ph + 1.2) / 1.2;
                let x = mx as f64 - 9.0 + 5.5 * u;
                let y = ya as f64 + 1.0 - 2.0 * (1.0 - u) * (1.0 - u);
                (x, y, ATTR_BOLD)
            } else if ph < PI {
                // Riding a c-subunit around the ring.
                let a = -PI / 2.0 + ph;
                let depth = a.cos();
                let x = mx as f64 - 1.0 + 2.0 * (ph / PI);
                let y = sy as f64 + 0.5 + r * a.sin();
                let at = if depth > 0.2 { ATTR_BOLD } else { ATTR_DIM };
                (x, y, at)
            } else if ph < PI + 2.0 {
                // Released into the matrix.
                let u = (ph - PI) / 2.0;
                let x = mx as f64 + 3.0 + 7.0 * u;
                let y = sy as f64 + r + 1.0 + 1.5 * u;
                (x, y, if u < 0.5 { ATTR_NORMAL } else { ATTR_DIM })
            } else {
                continue;
            };
            surf.set_glyph(x as i32, y as i32, '+', Some(self.pal.proton), attrs);
        }

        // Fresh ATP leaving the head; ADP + Pᵢ arriving.
        for back in 0..6i64 {
            let k = n - back;
            let age = (theta - k as f64 * step) / rotor_speed(tn).max(0.1);
            if age > 5.5 {
                continue;
            }
            let j = (3 - k.rem_euclid(3)) % 3;
            let a = (2 * j + 1) as f64 * TAU / 6.0;
            let wob = (value_noise2d(age * 0.8, k as f64, 0x77) - 0.5) * 2.0;
            let rad = 1.05 + age * 0.9;
            let x = fx + (a.cos() * rx * rad).abs() + age * 1.2;
            let y = cy + a.sin() * ry * rad * 0.7 + wob;
            let fade = 1.0 - smoothstep(3.5, 5.5, age);
            let fg = scale_rgb(self.pal.atp, 0.35 + 0.65 * fade);
            let attrs = if age < 1.0 {
                ATTR_BOLD
            } else if fade > 0.5 {
                ATTR_NORMAL
            } else {
                ATTR_DIM
            };
            if (y as i32) <= l.bot && (y as i32) >= l.top {
                put_str(surf, x as i32, y as i32, "ATP", fg, attrs);
            }
        }
        for ahead in 1..3i64 {
            let k = n + ahead;
            let eta = (k as f64 * step - theta) / rotor_speed(tn).max(0.1);
            let u = (eta / 3.0).clamp(0.0, 1.0);
            let x = fx + rx + 2.0 + u * 10.0;
            let y = cy - ry * 0.9 + (k % 2) as f64 * ry * 1.8 - u * 0.0;
            let fg = scale_rgb(self.pal.dim, 1.0 - 0.4 * u);
            put_str(surf, x as i32, y as i32, "ADP", fg, ATTR_DIM);
            put_str(surf, x as i32 + 4, y as i32, "Pᵢ", fg, ATTR_DIM);
        }
        if flash > 0.05 {
            let label = "ADP + Pᵢ → ATP";
            let lx = (fx - label.chars().count() as f64 / 2.0) as i32;
            let ly = (cy + ry + 1.0) as i32;
            let fg = lerp_rgb(self.pal.dim, self.pal.atp, flash);
            if ly <= l.bot {
                let attrs = if flash > 0.5 { ATTR_BOLD } else { ATTR_NORMAL };
                surf.draw_text(lx, ly, label, Some(fg), None, attrs);
            }
        }

        if l.hud {
            put_str(surf, mx - 6, sy, "F₀", self.pal.text, ATTR_BOLD);
            put_str(surf, stalk_x + 2, stalk_y, "F₁", self.pal.text, ATTR_BOLD);
            put_str(surf, mx + 5, sy - 1, "γ", self.pal.dim, ATTR_NORMAL);
        }
    }

    fn draw_hud(&self, surf: &mut Surface, l: &Layout, tn: f64, theta: f64) {
        if !l.hud {
            let count = (theta / (TAU / 3.0)).floor().max(0.0) as i64;
            let s = format!("ATP {count}");
            put_str(
                surf,
                l.cols as i32 - s.len() as i32 - 1,
                0,
                &s,
                self.pal.atp,
                ATTR_BOLD,
            );
            return;
        }
        let cols = l.cols as i32;
        put_str(surf, 1, 0, "ATP SYNTHASE", self.pal.text, ATTR_BOLD);
        put_str(surf, 14, 0, "· chemiosmosis", self.pal.dim, ATTR_NORMAL);
        let flux = rotor_speed(tn) * C_SUBUNITS / TAU;
        let rate = format!("{flux:.1} H⁺/s ⟳");
        let rx = cols - rate.chars().count() as i32 - 1;
        if rx > 32 {
            put_str(surf, rx, 0, &rate, self.pal.dim, ATTR_NORMAL);
        }
        // Compartment labels.
        surf.draw_text(
            1,
            l.top,
            "INTERMEMBRANE SPACE ",
            Some(self.pal.text),
            None,
            ATTR_BOLD,
        );
        surf.draw_text(
            1,
            l.top + 1,
            "[H⁺] high ",
            Some(self.pal.proton),
            None,
            ATTR_NORMAL,
        );
        let mlab = " MATRIX";
        surf.draw_text(cols - 8, l.top, mlab, Some(self.pal.text), None, ATTR_BOLD);
        surf.draw_text(
            cols - 10,
            l.top + 1,
            " [H⁺] low",
            Some(self.pal.proton),
            None,
            ATTR_DIM,
        );

        // Bottom row: gradient meter and ATP counter.
        let y = l.rows as i32 - 1;
        let g = gradient(tn);
        put_str(surf, 1, y, "ΔpH", self.pal.dim, ATTR_NORMAL);
        let w = ((cols as f64 * 0.22) as i32).clamp(8, 30);
        surf.set_glyph(5, y, '▕', Some(self.pal.dim), ATTR_DIM);
        for i in 0..w {
            let f = (i as f64 + 0.5) / w as f64;
            let (ch, fg, attrs) = if f <= g {
                let c = lerp_rgb(scale_rgb(self.pal.proton, 0.6), self.pal.proton, f);
                ('█', c, if f > g - 0.08 { ATTR_BOLD } else { ATTR_NORMAL })
            } else {
                ('░', self.pal.dim, ATTR_DIM)
            };
            surf.set_glyph(6 + i, y, ch, Some(fg), attrs);
        }
        surf.set_glyph(6 + w, y, '▏', Some(self.pal.dim), ATTR_DIM);
        let mv = format!("Δψ {:>3.0} mV", 120.0 + 70.0 * g);
        put_str(surf, 8 + w, y, &mv, self.pal.text, ATTR_NORMAL);
        let count = (theta / (TAU / 3.0)).floor().max(0.0) as i64;
        let counter = format!("ATP × {count:>5}");
        let cx = cols - counter.chars().count() as i32 - 1;
        if cx > 20 + w {
            put_str(surf, cx, y, &counter, self.pal.atp, ATTR_BOLD);
        }
        let legend = "+ H⁺  • e⁻  3 ATP / turn";
        let lx = cx - legend.chars().count() as i32 - 3;
        if lx > 20 + w {
            surf.draw_text(lx, y, legend, Some(self.pal.dim), None, ATTR_DIM);
        }
    }
}

impl Animation for AtpAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 24 || surf.rows < 6 {
            return;
        }
        if self
            .layout
            .as_ref()
            .is_none_or(|l| l.cols != surf.cols || l.rows != surf.rows)
        {
            self.layout = Some(build_layout(surf.cols, surf.rows));
        }
        let Some(l) = self.layout.take() else {
            return;
        };
        let tn = if t.is_finite() {
            t.rem_euclid(TICK_PERIOD)
        } else {
            0.0
        } + 2.0;
        let theta = rotor_angle(tn) - rotor_angle(0.0);

        self.draw_bilayer(surf, &l, tn);
        self.draw_protons(surf, &l, tn);
        self.draw_complexes(surf, &l, tn);
        self.draw_synthase(surf, &l, tn, theta);
        self.draw_hud(surf, &l, tn, theta);
        self.layout = Some(l);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(AtpAnim::new(palette)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotor_angle_is_monotonic() {
        let mut prev = rotor_angle(0.0);
        for i in 1..2000 {
            let a = rotor_angle(i as f64 * 0.05);
            assert!(a > prev);
            prev = a;
        }
    }

    #[test]
    fn layout_fits() {
        for &(c, r) in &[(80, 24), (120, 36), (40, 12), (24, 6), (200, 60)] {
            let l = build_layout(c, r);
            assert!(l.sy >= l.top && l.sy <= l.bot, "{c}x{r}");
            for cx in &l.complexes {
                assert!(cx.y > l.top && cx.y + 1 < l.sy, "{c}x{r}");
            }
        }
    }
}
