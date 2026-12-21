//! Meiosis & crossing-over: replicated maternal and paternal homologs condense out of
//! chromatin, zip together (synapsis), trade distal segments at glowing chiasmata, then ride
//! spindle fibers through two divisions while a Braille bilayer membrane pinches into four
//! haploid cells, each carrying its own recombinant mix. Every cycle draws fresh crossover
//! points and a fresh independent-assortment orientation.

use super::util::SeededRng;
use anim_core::{
    braille_char, ease_in_out_cubic, hash2d, lerp_rgb, scale_rgb, smoothstep, AirflowOpts,
    AnimError, Animation, AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
    BRAILLE_BIT, TICK_PERIOD,
};

pub const META: AnimationMeta = AnimationMeta {
    slug: "meiosis",
    title: "Meiosis & Crossing-Over",
    description: "Maternal and paternal chromosomes condense, zip together and swap colored segments at glowing chiasmata, then spindle fibers haul them through two divisions as the membrane pinches into four haploid cells, each with its own recombinant mix.",
    modality: "Shaded Block Chromosomes + Braille Membranes",
    bundle: "biology",
    palettes: &["karyotype", "fluorescence", "giemsa"],
    palette_swatches: &[
        [(236, 84, 138), (70, 164, 240), (255, 208, 96)],
        [(255, 82, 66), (84, 240, 130), (120, 140, 255)],
        [(178, 96, 206), (236, 156, 72), (214, 186, 150)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

/// Seconds per full meiosis cycle (prophase I through the gamete hold and fade).
const CYCLE: f64 = 28.0;

/// Spindle pole offset from a daughter cell's center, as a fraction of the cell half-width.
const POLE: f64 = 0.34;

/// (start time, phase name, caption) for the HUD.
const PHASES: [(f64, &str, &str); 10] = [
    (0.0, "Prophase I", "leptotene · chromatin condenses"),
    (2.5, "Prophase I", "zygotene · synapsis"),
    (5.5, "Prophase I", "pachytene · crossing-over"),
    (8.5, "Metaphase I", "bivalents align on the plate"),
    (11.0, "Anaphase I", "homologs pulled to poles"),
    (13.5, "Telophase I", "furrow pinches · two cells"),
    (16.0, "Metaphase II", "sister chromatids align"),
    (18.5, "Anaphase II", "sisters split apart"),
    (21.0, "Telophase II", "four haploid cells"),
    (23.5, "Gametes", "2n → n · four unique genomes"),
];

#[derive(Clone, Copy)]
struct Pal {
    mat: Rgb,
    pat: Rgb,
    accent: Rgb,
    membrane: Rgb,
    fiber: Rgb,
    text: Rgb,
    muted: Rgb,
}

fn palette(name: &str) -> Pal {
    match name {
        "fluorescence" => Pal {
            mat: (255, 82, 66),
            pat: (84, 240, 130),
            accent: (255, 246, 120),
            membrane: (120, 140, 255),
            fiber: (96, 118, 210),
            text: (214, 222, 255),
            muted: (110, 118, 160),
        },
        "giemsa" => Pal {
            mat: (178, 96, 206),
            pat: (236, 156, 72),
            accent: (255, 236, 196),
            membrane: (214, 186, 150),
            fiber: (150, 128, 116),
            text: (236, 222, 200),
            muted: (144, 128, 112),
        },
        _ => Pal {
            mat: (236, 84, 138),
            pat: (70, 164, 240),
            accent: (255, 208, 96),
            membrane: (132, 206, 168),
            fiber: (116, 140, 168),
            text: (222, 230, 238),
            muted: (116, 128, 140),
        },
    }
}

/// Braille sub-cell canvas (2×4 dots per cell) for membranes, spindle fibers and envelopes.
struct Canvas {
    cols: usize,
    rows: usize,
    mask: Vec<u8>,
    color: Vec<Rgb>,
    attr: Vec<u8>,
}

impl Canvas {
    fn new() -> Self {
        Self {
            cols: 0,
            rows: 0,
            mask: Vec::new(),
            color: Vec::new(),
            attr: Vec::new(),
        }
    }

    fn reset(&mut self, cols: usize, rows: usize) {
        let n = cols * rows;
        self.cols = cols;
        self.rows = rows;
        self.mask.clear();
        self.mask.resize(n, 0);
        self.color.resize(n, (0, 0, 0));
        self.attr.resize(n, ATTR_DIM);
    }

    fn plot(&mut self, sx: i64, sy: i64, c: Rgb, a: u8) {
        if sx < 0 || sy < 0 {
            return;
        }
        let (cx, cy) = ((sx / 2) as usize, (sy / 4) as usize);
        if cx >= self.cols || cy >= self.rows {
            return;
        }
        let i = cy * self.cols + cx;
        self.mask[i] |= BRAILLE_BIT[(sy % 4) as usize][(sx % 2) as usize];
        self.color[i] = c;
        self.attr[i] = a;
    }

    /// Line between two cell-space points; `dash` > 0 skips every other run of `dash` dots.
    fn line(&mut self, a: (f64, f64), b: (f64, f64), c: Rgb, at: u8, dash: usize) {
        let (x0, y0, x1, y1) = (a.0 * 2.0, a.1 * 4.0, b.0 * 2.0, b.1 * 4.0);
        let n = (x1 - x0).abs().max((y1 - y0).abs()).ceil();
        let n = if n.is_finite() {
            n.clamp(1.0, 4000.0) as usize
        } else {
            return;
        };
        for i in 0..=n {
            if dash > 0 && (i / dash) % 2 == 1 {
                continue;
            }
            let f = i as f64 / n as f64;
            self.plot(
                (x0 + (x1 - x0) * f).floor() as i64,
                (y0 + (y1 - y0) * f).floor() as i64,
                c,
                at,
            );
        }
    }

    fn flush(&self, surf: &mut Surface) {
        for (i, &m) in self.mask.iter().enumerate() {
            if m != 0 {
                let (x, y) = ((i % self.cols) as i32, (i / self.cols) as i32);
                surf.set_glyph(x, y, braille_char(m), Some(self.color[i]), self.attr[i]);
            }
        }
    }
}

/// One chromatid: per-row origin (0 maternal, 1 paternal) after crossing-over, and the
/// moment each row visibly switches to that origin.
struct Chromatid {
    origin: Vec<u8>,
    swap_at: Vec<f64>,
    /// Column slot within its homolog (0 = left sister, 1 = right sister).
    pos: u8,
}

struct Pair {
    len: usize,
    cen: usize,
    band: Vec<f64>,
    chromatids: Vec<Chromatid>,
    /// Chiasma rows (visible X marks).
    chiasmata: Vec<usize>,
    /// Bivalent orientation: side (-1 left pole, +1 right pole) of homolog 0 (maternal).
    mat_side: f64,
    scatter: [(f64, f64); 2],
    paired: (f64, f64),
    plate_top: f64,
    phase: f64,
}

impl Pair {
    fn side(&self, k: usize) -> f64 {
        if k < 2 {
            self.mat_side
        } else {
            -self.mat_side
        }
    }
}

struct Layout {
    cols: usize,
    rows: usize,
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    cw: f64,
}

/// Membrane lobes: (center x, half-width, half-height).
type Lobes = Vec<(f64, f64, f64)>;

#[derive(Clone, Copy, PartialEq)]
enum Kf {
    Scatter,
    Paired,
    Meta1,
    Ana1,
    Telo1,
    Ana2,
    Gamete,
}

/// Keyframe pair and eased blend for a cycle-local time.
fn keyframes(lt: f64) -> (Kf, Kf, f64) {
    const SEGS: [(f64, f64, Kf, Kf); 9] = [
        (0.0, 2.5, Kf::Scatter, Kf::Scatter),
        (2.5, 5.5, Kf::Scatter, Kf::Paired),
        (5.5, 8.5, Kf::Paired, Kf::Paired),
        (8.5, 11.0, Kf::Paired, Kf::Meta1),
        (11.0, 13.5, Kf::Meta1, Kf::Ana1),
        (13.5, 16.0, Kf::Ana1, Kf::Telo1),
        (16.0, 18.5, Kf::Telo1, Kf::Telo1),
        (18.5, 21.0, Kf::Telo1, Kf::Ana2),
        (21.0, 23.5, Kf::Ana2, Kf::Gamete),
    ];
    for &(a, b, k0, k1) in &SEGS {
        if lt < b {
            return (k0, k1, ease_in_out_cubic((lt - a) / (b - a)));
        }
    }
    (Kf::Gamete, Kf::Gamete, 0.0)
}

struct MeiosisAnim {
    pal: Pal,
    lay: Option<Layout>,
    cycle: i64,
    pairs: Vec<Pair>,
    /// Per gamete, per chromosome: 0 pure maternal, 1 pure paternal, 2 recombinant.
    gamete_tok: [[u8; 3]; 4],
    canvas: Canvas,
    inside: Vec<bool>,
}

fn env_height(lobes: &[(f64, f64, f64)], x: f64, sx: f64, sy: f64) -> f64 {
    let mut h: f64 = 0.0;
    for &(c, r, ry) in lobes {
        let r = (r - sx).max(0.5);
        let u = (x - c) / r;
        if u.abs() < 1.0 {
            h = h.max((ry - sy).max(0.0) * (1.0 - u * u).sqrt());
        }
    }
    h
}

impl MeiosisAnim {
    fn new(pal: Pal) -> Self {
        Self {
            pal,
            lay: None,
            cycle: i64::MIN,
            pairs: Vec::new(),
            gamete_tok: [[0; 3]; 4],
            canvas: Canvas::new(),
            inside: Vec::new(),
        }
    }

    fn layout(cols: usize, rows: usize) -> Layout {
        let (c, r) = (cols as f64, rows as f64);
        let ry = ((r - 2.0) * 0.5 - 0.4).max(1.0);
        let rx = (c * 0.5 - 1.5).max(2.0);
        Layout {
            cols,
            rows,
            cx: c * 0.5,
            cy: r * 0.5,
            rx,
            ry,
            cw: if cols >= 150 && rows >= 44 { 2.0 } else { 1.0 },
        }
    }

    fn rebuild_cycle(&mut self, cycle: i64) {
        let Some(lay) = &self.lay else { return };
        self.cycle = cycle;
        let mut rng =
            SeededRng::from_seed((cycle as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x51ED_2701);
        let avail = (2.0 * lay.ry - 2.0).max(3.0);
        let fracs: &[f64] = if avail >= 26.0 {
            &[0.4, 0.3, 0.2]
        } else {
            &[0.5, 0.32]
        };
        let np = fracs.len();
        let lens: Vec<usize> = fracs
            .iter()
            .map(|f| ((avail * f).round() as usize).clamp(3, 16))
            .collect();
        let total: f64 = lens.iter().map(|&l| l as f64).sum::<f64>() + (np - 1) as f64;
        let mut plate = lay.cy - total * 0.5;
        let mut placed: Vec<(f64, f64, f64)> = Vec::new();
        self.pairs.clear();
        for (p, &len) in lens.iter().enumerate() {
            let cen = ((len as f64 * (0.3 + 0.25 * rng.gen_f64())) as usize).clamp(1, len - 1);
            let mut band = Vec::with_capacity(len);
            let mut shade = 0.7;
            for r in 0..len {
                if r % 2 == 0 {
                    shade = 0.45 + 0.55 * rng.gen_f64();
                }
                band.push(shade);
            }
            // Crossovers: first on one arm, an optional second on the other arm.
            let arms = [
                (1usize, cen.saturating_sub(1)),
                (cen + 1, len.saturating_sub(2)),
            ];
            let first_arm = rng.gen_index(2);
            let n_xo = if len >= 7 && rng.gen_f64() < 0.5 {
                2
            } else {
                1
            };
            let mut xos: Vec<(usize, usize, usize)> = Vec::new();
            for i in 0..n_xo {
                let (lo, hi) = arms[(first_arm + i) % 2];
                let (lo, hi) = if hi >= lo {
                    (lo, hi)
                } else {
                    arms[(first_arm + i + 1) % 2]
                };
                if hi < lo {
                    continue;
                }
                let j = lo + rng.gen_index(hi - lo + 1);
                if j == cen || j >= len || xos.iter().any(|x| x.0 == j) {
                    continue;
                }
                xos.push((j, rng.gen_index(2), 2 + rng.gen_index(2)));
            }
            let mut origin: Vec<Vec<u8>> = (0..4).map(|k| vec![u8::from(k >= 2); len]).collect();
            let mut swap_at: Vec<Vec<f64>> = (0..4).map(|_| vec![f64::INFINITY; len]).collect();
            for (xi, &(j, a, b)) in xos.iter().enumerate() {
                let range = if j < cen { 0..j + 1 } else { j..len };
                let span = if j < cen { j + 1 } else { len - j } as f64;
                for r in range {
                    let tmp = origin[a][r];
                    origin[a][r] = origin[b][r];
                    origin[b][r] = tmp;
                    let when = 6.2 + 0.35 * xi as f64 + 1.0 * (r.abs_diff(j) as f64 / span);
                    for k in [a, b] {
                        swap_at[k][r] = swap_at[k][r].min(when);
                    }
                }
            }
            let mat_side = if rng.gen_f64() < 0.5 { -1.0 } else { 1.0 };
            // Inner sisters are the ones involved in the first crossover.
            let (inner_m, inner_p) = xos.first().map_or((1, 2), |x| (x.1, x.2));
            let chromatids = (0..4)
                .map(|k| {
                    let side = if k < 2 { mat_side } else { -mat_side };
                    let inner = k == inner_m || k == inner_p;
                    // Left homolog: inner sister sits right (pos 1); right homolog: inner left.
                    let pos = u8::from((side < 0.0) == inner);
                    Chromatid {
                        origin: std::mem::take(&mut origin[k]),
                        swap_at: std::mem::take(&mut swap_at[k]),
                        pos,
                    }
                })
                .collect();
            // Scattered homolog spots inside the nucleus, rejection-sampled against overlap.
            let mut scatter = [(lay.cx, lay.cy); 2];
            for spot in &mut scatter {
                let mut best = (lay.cx, lay.cy);
                for _ in 0..16 {
                    let x = lay.cx + (rng.gen_f64() - 0.5) * 0.9 * lay.rx * 0.62;
                    let yr = (lay.ry * 0.62 - len as f64 * 0.5).max(0.0);
                    let y = lay.cy + (rng.gen_f64() - 0.5) * 2.0 * yr;
                    best = (x, y);
                    let clash = placed.iter().any(|&(px, py, pl)| {
                        (px - x).abs() < 3.0 * lay.cw + 1.0
                            && (py - y).abs() < (pl + len as f64) * 0.5 + 0.5
                    });
                    if !clash {
                        break;
                    }
                }
                placed.push((best.0, best.1, len as f64));
                *spot = best;
            }
            let spread = lay.rx * 0.34;
            let paired = (
                lay.cx + (p as f64 - (np as f64 - 1.0) * 0.5) * spread,
                lay.cy + (rng.gen_f64() - 0.5) * (lay.ry * 0.5 - len as f64 * 0.35).max(0.0),
            );
            self.pairs.push(Pair {
                len,
                cen,
                band,
                chromatids,
                chiasmata: xos.iter().map(|x| x.0).collect(),
                mat_side,
                scatter,
                paired,
                plate_top: plate,
                phase: rng.gen_f64() * std::f64::consts::TAU,
            });
            plate += len as f64 + 1.0;
        }
        // Genotype tokens per gamete.
        for (p, pair) in self.pairs.iter().enumerate() {
            for (k, c) in pair.chromatids.iter().enumerate() {
                let g = Self::gamete_of(pair.side(k), c.pos);
                let mats = c.origin.iter().filter(|&&o| o == 0).count();
                self.gamete_tok[g][p] = match mats {
                    0 => 1,
                    m if m == c.origin.len() => 0,
                    _ => 2,
                };
            }
        }
    }

    fn gamete_of(side: f64, pos: u8) -> usize {
        (if side < 0.0 { 0 } else { 2 }) + pos as usize
    }

    /// Left edge x (cell space) and top row of chromatid `k` of pair `p` at keyframe `kf`.
    fn kf_pos(&self, lay: &Layout, p: usize, k: usize, kf: Kf) -> (f64, f64) {
        let pair = &self.pairs[p];
        let s = pair.side(k);
        let pos = pair.chromatids[k].pos as f64 - 0.5;
        let cw = lay.cw;
        let len = pair.len as f64;
        let np = self.pairs.len() as f64;
        match kf {
            Kf::Scatter => {
                let (hx, hy) = pair.scatter[k / 2];
                (hx + pos * cw, hy - len * 0.5)
            }
            Kf::Paired => (
                pair.paired.0 + s * 1.5 * cw + pos * cw,
                pair.paired.1 - len * 0.5,
            ),
            Kf::Meta1 => (lay.cx + s * 1.5 * cw + pos * cw, pair.plate_top),
            Kf::Ana1 => (lay.cx + s * 0.7 * lay.rx + pos * cw, pair.plate_top),
            Kf::Telo1 => (lay.cx + s * 0.5 * lay.rx + pos * cw, pair.plate_top),
            Kf::Ana2 => (
                lay.cx + s * 0.5 * lay.rx + pos * 0.5 * lay.rx,
                pair.plate_top,
            ),
            Kf::Gamete => {
                let gc = lay.cx + s * 0.5 * lay.rx + pos * 0.5 * lay.rx;
                (
                    gc + (p as f64 - (np - 1.0) * 0.5) * (cw + 2.0),
                    lay.cy - len * 0.5,
                )
            }
        }
    }

    fn chromatid_pos(&self, lay: &Layout, p: usize, k: usize, lt: f64, tn: f64) -> (f64, f64) {
        let (k0, k1, e) = keyframes(lt);
        let a = self.kf_pos(lay, p, k, k0);
        let (x, y) = if k0 == k1 {
            a
        } else {
            let b = self.kf_pos(lay, p, k, k1);
            (a.0 + (b.0 - a.0) * e, a.1 + (b.1 - a.1) * e)
        };
        // Brownian drift during prophase, damped as the spindle takes over.
        let amp = 1.0 - smoothstep(6.5, 8.6, lt);
        let pair = &self.pairs[p];
        let solo = 1.0 - smoothstep(2.5, 5.0, lt);
        let hp = pair.phase + (k / 2) as f64 * 2.1;
        let dx = amp * (0.9 * (tn * 0.55 + pair.phase).sin() + solo * 0.8 * (tn * 0.8 + hp).sin());
        let dy =
            amp * (0.5 * (tn * 0.43 + pair.phase * 1.3).sin() + solo * 0.5 * (tn * 0.6 + hp).cos());
        (x + dx, y + dy)
    }

    fn lobes(lay: &Layout, lt: f64) -> (Lobes, Lobes, f64) {
        let one = vec![(lay.cx, lay.rx, lay.ry)];
        let two: Vec<_> = [-1.0, 1.0]
            .iter()
            .map(|s| (lay.cx + s * 0.5 * lay.rx, 0.47 * lay.rx, 0.92 * lay.ry))
            .collect();
        let four: Vec<_> = [-0.75, -0.25, 0.25, 0.75]
            .iter()
            .map(|f| (lay.cx + f * lay.rx, 0.235 * lay.rx, 0.8 * lay.ry))
            .collect();
        if lt < 13.5 {
            (one.clone(), one, 0.0)
        } else if lt < 16.0 {
            (one, two, ease_in_out_cubic((lt - 13.5) / 2.5))
        } else if lt < 21.0 {
            (two.clone(), two, 0.0)
        } else if lt < 23.5 {
            (two, four, ease_in_out_cubic((lt - 21.0) / 2.5))
        } else {
            (four.clone(), four, 0.0)
        }
    }

    fn draw_membrane(&mut self, lay: &Layout, lt: f64, fade: f64) {
        let (a, b, e) = Self::lobes(lay, lt);
        let sw = lay.cols * 2;
        let sh = lay.rows * 4;
        self.inside.clear();
        self.inside.resize(sw * sh * 2, false);
        let (outer, inner) = self.inside.split_at_mut(sw * sh);
        for sx in 0..sw {
            let x = (sx as f64 + 0.5) * 0.5;
            let ho = env_height(&a, x, 0.0, 0.0) * (1.0 - e) + env_height(&b, x, 0.0, 0.0) * e;
            let hi = env_height(&a, x, 1.1, 0.6) * (1.0 - e) + env_height(&b, x, 1.1, 0.6) * e;
            for sy in 0..sh {
                let dy = ((sy as f64 + 0.5) * 0.25 - lay.cy).abs();
                outer[sy * sw + sx] = dy < ho - 0.12;
                inner[sy * sw + sx] = dy < hi - 0.12;
            }
        }
        let pal = self.pal;
        for (layer, grid) in [&*outer, &*inner].into_iter().enumerate() {
            let at = |x: usize, y: usize| grid[y * sw + x];
            for sy in 0..sh {
                for sx in 0..sw {
                    if !at(sx, sy) {
                        continue;
                    }
                    let edge = sx == 0
                        || sy == 0
                        || sx + 1 == sw
                        || sy + 1 == sh
                        || !at(sx - 1, sy)
                        || !at(sx + 1, sy)
                        || !at(sx, sy - 1)
                        || !at(sx, sy + 1);
                    if !edge {
                        continue;
                    }
                    let x = sx as f64 * 0.5;
                    let y = sy as f64 * 0.25;
                    let light = 0.5 - 0.25 * (x - lay.cx) / lay.rx - 0.45 * (y - lay.cy) / lay.ry;
                    let (c, at_) = if layer == 0 {
                        let c = scale_rgb(
                            lerp_rgb(scale_rgb(pal.membrane, 0.6), pal.membrane, light),
                            fade,
                        );
                        (c, if light > 0.75 { ATTR_BOLD } else { ATTR_NORMAL })
                    } else {
                        (scale_rgb(pal.membrane, 0.45 * fade), ATTR_DIM)
                    };
                    self.canvas.plot(sx as i64, sy as i64, c, at_);
                }
            }
        }
    }

    fn centrosomes(lay: &Layout, lt: f64) -> Vec<((f64, f64), f64)> {
        let mut out = Vec::new();
        let alpha = 1.0 - smoothstep(21.6, 23.2, lt);
        if alpha <= 0.0 {
            return out;
        }
        let e = ease_in_out_cubic(smoothstep(1.5, 8.5, lt));
        let pi = std::f64::consts::PI;
        for (start, end) in [(1.78, pi), (pi - 1.78, 0.0)] {
            let th: f64 = start + (end - start) * e;
            out.push((
                (
                    lay.cx + (0.5 + POLE) * lay.rx * th.cos(),
                    lay.cy - 0.8 * lay.ry * th.sin(),
                ),
                alpha,
            ));
        }
        let g = smoothstep(15.4, 17.6, lt);
        if g > 0.0 {
            for s in [-1.0f64, 1.0] {
                let dc = lay.cx + s * 0.5 * lay.rx;
                let (th0, th1) = if s < 0.0 { (pi, 0.0) } else { (0.0, pi) };
                let th: f64 = th0 + (th1 - th0) * ease_in_out_cubic(g);
                out.push((
                    (
                        dc + POLE * lay.rx * th.cos(),
                        lay.cy - 0.7 * lay.ry * th.sin(),
                    ),
                    alpha * smoothstep(0.0, 0.3, g),
                ));
            }
        }
        out
    }

    fn draw_spindle(&mut self, lay: &Layout, lt: f64, tn: f64, fade: f64) {
        let pal = self.pal;
        let cents = Self::centrosomes(lay, lt);
        // Astral rays.
        for (i, &((x, y), a)) in cents.iter().enumerate() {
            let c = scale_rgb(pal.fiber, 0.8 * a * fade);
            for r in 0..8 {
                let th = r as f64 * std::f64::consts::FRAC_PI_4 + tn * 0.4 + i as f64;
                let len = 1.4 + 0.5 * (tn * 2.0 + r as f64).sin();
                self.canvas.line(
                    (x + th.cos() * 0.9, y + th.sin() * 0.45),
                    (x + th.cos() * len * 2.0, y + th.sin() * len),
                    c,
                    ATTR_DIM,
                    0,
                );
            }
        }
        let phase1 = smoothstep(7.8, 9.8, lt) * (1.0 - smoothstep(13.6, 14.8, lt));
        if phase1 > 0.0 && cents.len() >= 2 {
            let c = scale_rgb(pal.fiber, phase1 * fade);
            for p in 0..self.pairs.len() {
                for h in 0..2 {
                    let k = h * 2;
                    let s = self.pairs[p].side(k);
                    let pole = cents[usize::from(s > 0.0)].0;
                    let (x0, y0) = self.chromatid_pos(lay, p, k, lt, tn);
                    let (x1, _) = self.chromatid_pos(lay, p, k + 1, lt, tn);
                    let kin = ((x0 + x1) * 0.5 + 0.5, y0 + self.pairs[p].cen as f64 + 0.5);
                    let end = (
                        pole.0 + (kin.0 - pole.0) * phase1,
                        pole.1 + (kin.1 - pole.1) * phase1,
                    );
                    self.canvas.line(pole, end, c, ATTR_DIM, 0);
                }
            }
            // Polar microtubules overlapping across the plate.
            let cd = scale_rgb(pal.fiber, 0.6 * phase1 * fade);
            for (i, &(pole, _)) in cents.iter().take(2).enumerate() {
                let dir = if i == 0 { 1.0 } else { -1.0 };
                for f in [-0.45, 0.45] {
                    let end = (lay.cx + dir * 0.12 * lay.rx, lay.cy + f * lay.ry);
                    let end = (
                        pole.0 + (end.0 - pole.0) * phase1,
                        pole.1 + (end.1 - pole.1) * phase1,
                    );
                    self.canvas.line(pole, end, cd, ATTR_DIM, 2);
                }
            }
        }
        let phase2 = smoothstep(16.4, 18.4, lt) * (1.0 - smoothstep(21.2, 22.2, lt));
        if phase2 > 0.0 && cents.len() >= 4 {
            let c = scale_rgb(pal.fiber, phase2 * fade);
            for p in 0..self.pairs.len() {
                for k in 0..4 {
                    let s = self.pairs[p].side(k);
                    let pos = self.pairs[p].chromatids[k].pos;
                    // Outer pole of each daughter is cents[0|1]; inner ones are cents[2|3].
                    let pole = match (s < 0.0, pos) {
                        (true, 0) => cents[0].0,
                        (true, _) => cents[2].0,
                        (false, 0) => cents[3].0,
                        (false, _) => cents[1].0,
                    };
                    let (x, y) = self.chromatid_pos(lay, p, k, lt, tn);
                    let kin = (x + 0.5 * lay.cw, y + self.pairs[p].cen as f64 + 0.5);
                    let end = (
                        pole.0 + (kin.0 - pole.0) * phase2,
                        pole.1 + (kin.1 - pole.1) * phase2,
                    );
                    self.canvas.line(pole, end, c, ATTR_DIM, 0);
                }
            }
        }
        // Nuclear envelope dissolving during prophase.
        let env = 1.0 - smoothstep(3.0, 6.0, lt);
        if env > 0.0 {
            let c = scale_rgb(pal.membrane, 0.55 * fade);
            let n = ((lay.rx + lay.ry) * 6.0) as usize;
            for i in 0..n {
                if (i / 3) % 2 == 1 || hash2d(i as i32, 7, self.cycle as i32) > env {
                    continue;
                }
                let th = i as f64 / n as f64 * std::f64::consts::TAU;
                let x = lay.cx + 0.62 * lay.rx * th.cos();
                let y = lay.cy + 0.78 * lay.ry * th.sin();
                self.canvas
                    .plot((x * 2.0) as i64, (y * 4.0) as i64, c, ATTR_DIM);
            }
        }
    }

    fn draw_chromosomes(&self, surf: &mut Surface, lay: &Layout, lt: f64, tn: f64, fade: f64) {
        let pal = self.pal;
        let cond = smoothstep(0.0, 2.4, lt);
        let wig = anim_core::tick(tn, 3.0);
        let (k0, k1, e) = keyframes(lt);
        let bend = if (k0 == Kf::Meta1 && k1 == Kf::Ana1) || (k0 == Kf::Telo1 && k1 == Kf::Ana2) {
            (e * std::f64::consts::PI).sin()
        } else {
            0.0
        };
        let cw = lay.cw as i32;
        for (p, pair) in self.pairs.iter().enumerate() {
            let mut xs = [0.0f64; 4];
            let mut ys = [0.0f64; 4];
            for k in 0..4 {
                let (x, y) = self.chromatid_pos(lay, p, k, lt, tn);
                xs[k] = x;
                ys[k] = y;
            }
            let hom_gap = ((xs[0] + xs[1]) - (xs[2] + xs[3])).abs() * 0.5;
            let adjacent = hom_gap < 3.6 * lay.cw;
            let gap_x =
                ((xs[0] + xs[1] + xs[2] + xs[3]) * 0.25 + 0.5 * lay.cw - 0.5).floor() as i32;
            let top = ((ys[0] + ys[2]) * 0.5).round() as i32;
            // Synaptonemal zipper and chiasmata in the gap between homologs.
            if adjacent {
                let zip = smoothstep(3.3, 5.6, lt) * (1.0 - smoothstep(7.6, 8.6, lt));
                let zrows = (zip * pair.len as f64).round() as usize;
                let zc = scale_rgb(pal.fiber, 0.9 * fade);
                for r in 0..zrows.min(pair.len) {
                    surf.set_glyph(gap_x, top + r as i32, '┆', Some(zc), ATTR_DIM);
                }
                let show = smoothstep(5.6, 6.2, lt) * (1.0 - smoothstep(11.2, 11.8, lt));
                if show > 0.0 {
                    let pulse = 0.75 + 0.25 * (tn * 5.0 + p as f64).sin();
                    let c = scale_rgb(lerp_rgb(pal.text, pal.accent, 0.8), pulse * show * fade);
                    for &j in &pair.chiasmata {
                        surf.set_glyph(gap_x, top + j as i32, '╳', Some(c), ATTR_BOLD);
                    }
                }
            }
            for (k, ch) in pair.chromatids.iter().enumerate() {
                let s = pair.side(k);
                let dir = match (k0, k1) {
                    (Kf::Telo1, Kf::Ana2) => ch.pos as f64 * 2.0 - 1.0,
                    _ => s,
                };
                let cohesive = !matches!(k1, Kf::Ana2 | Kf::Gamete);
                let x0 = xs[k] - 0.5 * (lay.cw - 1.0);
                let ytop = ys[k].round() as i32;
                for r in 0..pair.len {
                    let arm = r.abs_diff(pair.cen) as f64 / pair.len as f64;
                    let x = (x0 - dir * bend * arm * 3.0 * lay.cw).floor() as i32;
                    let y = ytop + r as i32;
                    let o = if lt >= ch.swap_at[r] {
                        ch.origin[r]
                    } else {
                        u8::from(k >= 2)
                    };
                    let base = if o == 0 { pal.mat } else { pal.pat };
                    let mut c = lerp_rgb(scale_rgb(base, 0.55), base, pair.band[r]);
                    let mut attr = ATTR_NORMAL;
                    let since = lt - ch.swap_at[r];
                    if (0.0..0.6).contains(&since) {
                        c = lerp_rgb(c, pal.accent, 1.0 - since / 0.6);
                        attr = ATTR_BOLD;
                    }
                    if r == pair.cen {
                        c = lerp_rgb(c, pal.text, 0.25);
                        attr = ATTR_BOLD;
                    }
                    let c = scale_rgb(c, fade);
                    let h = hash2d((p * 4 + k) as i32, r as i32, self.cycle as i32);
                    if h > cond * 1.15 {
                        // Uncondensed chromatin thread.
                        let jitter = 1.0 - cond;
                        let jx = ((hash2d(k as i32, r as i32, wig) - 0.5) * 4.0 * jitter).round();
                        let jy =
                            ((hash2d(r as i32, k as i32 + 9, wig) - 0.5) * 2.0 * jitter).round();
                        let g = ['∙', '~', '∽', '·'][(h * 97.0) as usize % 4];
                        surf.set_glyph(
                            x + jx as i32,
                            y + jy as i32,
                            g,
                            Some(scale_rgb(c, 0.75)),
                            ATTR_DIM,
                        );
                        continue;
                    }
                    for dx in 0..cw {
                        let g = if r == pair.cen && cohesive {
                            match (ch.pos, cw, dx) {
                                (0, 1, _) | (0, _, 0) => '▐',
                                (1, 1, _) | (1, _, 1) => '▌',
                                _ => '█',
                            }
                        } else if r == pair.cen || r == 0 || r + 1 == pair.len {
                            '▓'
                        } else {
                            '█'
                        };
                        surf.set_glyph(x + dx, y, g, Some(c), attr);
                    }
                }
            }
        }
    }

    fn draw_hud(&self, surf: &mut Surface, lay: &Layout, lt: f64, tn: f64) {
        let pal = self.pal;
        let idx = PHASES.iter().rposition(|p| lt >= p.0).unwrap_or(0);
        let (_, name, caption) = PHASES[idx];
        let w = lay.cols as i32;
        surf.draw_text(1, 0, "MEIOSIS", Some(pal.text), None, ATTR_BOLD);
        let mut x = 9;
        surf.draw_text(x, 0, "·", Some(pal.muted), None, ATTR_DIM);
        x += 2;
        surf.draw_text(x, 0, name, Some(pal.accent), None, ATTR_BOLD);
        x += name.chars().count() as i32 + 1;
        let pips_w = PHASES.len() as i32 * 2;
        if x + 3 + (caption.chars().count() as i32) < w - pips_w - 2 {
            surf.draw_text(x, 0, "— ", Some(pal.muted), None, ATTR_DIM);
            surf.draw_text(x + 2, 0, caption, Some(pal.muted), None, ATTR_NORMAL);
        }
        if w > pips_w + 30 {
            let px = w - pips_w - 1;
            for i in 0..PHASES.len() {
                let (g, c, a) = if i < idx {
                    ('●', scale_rgb(pal.accent, 0.6), ATTR_NORMAL)
                } else if i == idx {
                    let pulse = 0.7 + 0.3 * (tn * 4.0).sin();
                    ('◉', scale_rgb(pal.accent, pulse), ATTR_BOLD)
                } else {
                    ('○', pal.muted, ATTR_DIM)
                };
                surf.set_glyph(px + i as i32 * 2, 0, g, Some(c), a);
            }
        }
        // Legend.
        let y = lay.rows as i32 - 1;
        let items: [(char, Rgb, &str); 4] = [
            ('█', pal.mat, "maternal ♀"),
            ('█', pal.pat, "paternal ♂"),
            ('╳', pal.accent, "chiasma"),
            ('⇄', pal.accent, "recombinant"),
        ];
        let mut lx = 1;
        for (g, c, label) in items {
            let need = label.chars().count() as i32 + 4;
            if lx + need > w - 12 {
                break;
            }
            surf.set_glyph(lx, y, g, Some(c), ATTR_BOLD);
            surf.draw_text(lx + 2, y, label, Some(pal.muted), None, ATTR_DIM);
            lx += need;
        }
        let tag = format!("cycle {}", self.cycle.rem_euclid(10_000) + 1);
        let tx = w - tag.chars().count() as i32 - 1;
        if tx > lx {
            surf.draw_text(tx, y, &tag, Some(pal.muted), None, ATTR_DIM);
        }
        // Gamete labels.
        let show = smoothstep(22.6, 23.6, lt) * (1.0 - smoothstep(27.0, 27.8, lt));
        if show > 0.05 && lay.rx >= 22.0 {
            let ly = (lay.cy + 0.8 * lay.ry + 0.3).ceil() as i32;
            let np = self.pairs.len();
            for (g, toks) in self.gamete_tok.iter().enumerate() {
                let gc = lay.cx + (-0.75 + 0.5 * g as f64) * lay.rx;
                let tx = (gc - np as f64 + 0.5).round() as i32;
                for (i, &tok) in toks.iter().take(np).enumerate() {
                    let (glyph, c) = match tok {
                        0 => ('♀', pal.mat),
                        1 => ('♂', pal.pat),
                        _ => ('⇄', pal.accent),
                    };
                    surf.set_glyph(
                        tx + i as i32 * 2,
                        ly,
                        glyph,
                        Some(scale_rgb(c, show)),
                        ATTR_BOLD,
                    );
                }
                let n = format!("n{}", g + 1);
                let ny = (lay.cy - 0.8 * lay.ry - 1.3).floor() as i32;
                surf.draw_text(
                    (gc - 1.0).round() as i32,
                    ny,
                    &n,
                    Some(scale_rgb(pal.text, 0.8 * show)),
                    None,
                    ATTR_DIM,
                );
            }
        }
    }
}

impl Animation for MeiosisAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 30 || surf.rows < 10 {
            return;
        }
        let tn = if t.is_finite() {
            t.rem_euclid(TICK_PERIOD)
        } else {
            0.0
        };
        let cycle = (tn / CYCLE).floor() as i64;
        let lt = (tn - cycle as f64 * CYCLE).clamp(0.0, CYCLE);
        let resized = self
            .lay
            .as_ref()
            .is_none_or(|l| l.cols != surf.cols || l.rows != surf.rows);
        if resized {
            self.lay = Some(Self::layout(surf.cols, surf.rows));
        }
        if resized || cycle != self.cycle {
            self.rebuild_cycle(cycle);
        }
        let Some(lay) = self.lay.take() else { return };
        let fade = smoothstep(0.0, 0.6, lt) * (1.0 - smoothstep(27.1, 28.0, lt));
        let fade = 0.12 + 0.88 * fade;

        self.canvas.reset(lay.cols, lay.rows);
        self.draw_spindle(&lay, lt, tn, fade);
        self.draw_membrane(&lay, lt, fade);
        self.canvas.flush(surf);

        // Cytoplasm granules drifting inside the membrane.
        let sw = lay.cols * 2;
        let n = lay.cols * lay.rows / 45;
        let gc = scale_rgb(self.pal.membrane, 0.42 * fade);
        for i in 0..n {
            let bx = hash2d(i as i32, 1, 77) * lay.cols as f64;
            let by = hash2d(i as i32, 2, 77) * lay.rows as f64;
            let ph = hash2d(i as i32, 3, 77) * std::f64::consts::TAU;
            let x = bx + 1.8 * (tn * 0.21 + ph).sin();
            let y = by + 0.7 * (tn * 0.17 + ph * 1.7).cos();
            let (sx, sy) = ((x * 2.0) as usize, (y * 4.0) as usize);
            if x < 0.0 || y < 0.0 || sx >= sw || sy >= lay.rows * 4 {
                continue;
            }
            if self.inside.get(sy * sw + sx).copied().unwrap_or(false)
                && surf.get(x as i32, y as i32).is_some_and(|c| c.glyph == ' ')
            {
                let g = if i % 3 == 0 { '∘' } else { '·' };
                surf.set_glyph(x as i32, y as i32, g, Some(gc), ATTR_DIM);
            }
        }

        // Metaphase plates.
        let plate1 = smoothstep(8.8, 9.8, lt) * (1.0 - smoothstep(11.0, 11.8, lt));
        let plate2 = smoothstep(17.0, 18.0, lt) * (1.0 - smoothstep(18.6, 19.4, lt));
        let pc = self.pal.accent;
        for (alpha, xs) in [
            (plate1, vec![lay.cx]),
            (plate2, vec![lay.cx - 0.5 * lay.rx, lay.cx + 0.5 * lay.rx]),
        ] {
            if alpha <= 0.0 {
                continue;
            }
            for x in xs {
                let h = (lay.ry * 0.75) as i32;
                for dy in -h..=h {
                    if dy.rem_euclid(2) == 0 {
                        let y = lay.cy as i32 + dy;
                        surf.set_glyph(
                            x.floor() as i32,
                            y,
                            '╎',
                            Some(scale_rgb(pc, 0.45 * alpha * fade)),
                            ATTR_DIM,
                        );
                    }
                }
            }
        }

        self.draw_chromosomes(surf, &lay, lt, tn, fade);

        for ((x, y), a) in Self::centrosomes(&lay, lt) {
            let c = scale_rgb(lerp_rgb(self.pal.fiber, self.pal.text, 0.7), a * fade);
            surf.set_glyph(x.floor() as i32, y.floor() as i32, '✺', Some(c), ATTR_BOLD);
        }

        self.draw_hud(surf, &lay, lt, tn);
        self.lay = Some(lay);
    }
}

pub fn build(palette_name: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(MeiosisAnim::new(palette(palette_name))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyframes_cover_cycle() {
        assert!(keyframes(0.0).0 == Kf::Scatter);
        assert!(keyframes(12.0).1 == Kf::Ana1);
        assert!(keyframes(27.0).0 == Kf::Gamete);
    }

    #[test]
    fn crossovers_conserve_material() {
        let mut a = MeiosisAnim::new(palette("karyotype"));
        a.lay = Some(MeiosisAnim::layout(100, 32));
        for c in 0..20 {
            a.rebuild_cycle(c);
            for pair in &a.pairs {
                for r in 0..pair.len {
                    let mats = pair
                        .chromatids
                        .iter()
                        .filter(|ch| ch.origin[r] == 0)
                        .count();
                    assert_eq!(mats, 2, "each locus keeps two maternal copies");
                }
            }
        }
    }
}
