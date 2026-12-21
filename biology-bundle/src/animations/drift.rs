//! Wright-Fisher drift and selective sweeps as scrolling Muller plots: several populations with
//! different sizes N and selection coefficients s run side by side. Every generation becomes one
//! stacked column of allele frequencies (eighth-block precision, dark seams between alleles);
//! new mutations enter as thin slivers, drift wanders, beneficial alleles sweep, and fixation or
//! loss events are flagged as they scroll off to the left.

use super::util::{resync_seed, run_budgeted, sim_target, SeededRng};
use anim_core::{
    build_oklab_lut, lerp_rgb, scale_rgb, AirflowOpts, AnimError, Animation, AnimationMeta, Rgb,
    Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL, TICK_PERIOD,
};

pub const META: AnimationMeta = AnimationMeta {
    slug: "drift",
    title: "Wright-Fisher Allele Drift",
    description: "Stacked Muller streams of allele frequencies scroll left generation by generation across populations of different size and selection strength, where alleles wander, vanish or snap to fixation and beneficial mutants sweep through as thin new colors swell to fill the pane.",
    modality: "Eighth-Block Muller Streams + HUD",
    bundle: "biology",
    palettes: &["muller", "lichen", "abyssal"],
    palette_swatches: &[
        [(64, 196, 214), (246, 196, 84), (238, 96, 104)],
        [(120, 168, 70), (206, 184, 92), (214, 128, 72)],
        [(40, 120, 220), (60, 220, 220), (200, 90, 230)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

/// Generations simulated per second.
const GEN_RATE: f64 = 10.0;
/// History ring length (generations) kept per population.
const HIST: usize = 512;
const MAX_ALLELES: usize = 8;
/// Generations replayed after a reset so the panes open full.
const WARMUP: u64 = 320;
/// Larger debts than this reset the populations instead of stepping through.
const CATCHUP_CAP: u64 = 600;
const BASE_SEED: u64 = 0xD71F_7A11_5EED_0001;
/// Alleles whose frequency ever reached this get a loss marker when they vanish.
const LOSS_MARK: f64 = 0.12;

struct PaneCfg {
    n: u32,
    s: f64,
    tag: &'static str,
}

const PANES: [PaneCfg; 4] = [
    PaneCfg {
        n: 16,
        s: 0.0,
        tag: "small N · pure drift",
    },
    PaneCfg {
        n: 240,
        s: 0.06,
        tag: "selection · sweeps",
    },
    PaneCfg {
        n: 240,
        s: 0.0,
        tag: "large N · pure drift",
    },
    PaneCfg {
        n: 60,
        s: 0.02,
        tag: "weak selection",
    },
];

#[derive(Clone, Copy)]
struct Pal {
    stops: [Rgb; 5],
    text: Rgb,
    muted: Rgb,
    accent: Rgb,
}

fn palette(name: &str) -> Pal {
    match name {
        "lichen" => Pal {
            stops: [
                (120, 168, 70),
                (206, 184, 92),
                (150, 196, 170),
                (214, 128, 72),
                (96, 140, 120),
            ],
            text: (226, 222, 200),
            muted: (128, 124, 104),
            accent: (250, 236, 170),
        },
        "abyssal" => Pal {
            stops: [
                (40, 120, 220),
                (60, 220, 220),
                (200, 90, 230),
                (250, 120, 180),
                (110, 150, 255),
            ],
            text: (210, 226, 255),
            muted: (100, 116, 150),
            accent: (180, 255, 250),
        },
        _ => Pal {
            stops: [
                (64, 196, 214),
                (246, 196, 84),
                (238, 96, 104),
                (150, 118, 230),
                (110, 214, 130),
            ],
            text: (220, 226, 234),
            muted: (120, 128, 140),
            accent: (255, 244, 200),
        },
    }
}

#[derive(Clone, Copy)]
struct Allele {
    id: u32,
    count: u32,
    fit: f64,
    peak: f64,
}

/// One generation's stacked allele column (bottom to top).
#[derive(Clone, Copy, Default)]
struct Col {
    len: u8,
    ids: [u32; MAX_ALLELES],
    counts: [u16; MAX_ALLELES],
    /// Bitmask of beneficial alleles.
    ben: u8,
}

#[derive(Clone, Copy, PartialEq)]
enum EvKind {
    Fixed,
    Sweep,
    Lost,
}

#[derive(Clone, Copy)]
struct Event {
    gen: u64,
    kind: EvKind,
    id: u32,
    y: f64,
}

struct Pane {
    n: u32,
    s: f64,
    mu: f64,
    alleles: Vec<Allele>,
    hist: Vec<Col>,
    events: Vec<Event>,
    rng: SeededRng,
    next_id: u32,
    /// Allele that most recently went to fixation (re-fixing after a lost mutant is no event).
    last_fixed: u32,
}

impl Pane {
    fn new(cfg: &PaneCfg, seed: u64) -> Self {
        let mut rng = SeededRng::from_seed(seed);
        let n = cfg.n.max(1);
        let k = 3 + rng.gen_index(2);
        let mut alleles = Vec::with_capacity(MAX_ALLELES);
        let mut left = n;
        for i in 0..k {
            let c = if i + 1 == k {
                left
            } else {
                let share = (n as f64 * (0.15 + 0.3 * rng.gen_f64())) as u32;
                share.clamp(1, left.saturating_sub((k - i - 1) as u32).max(1))
            };
            left = left.saturating_sub(c);
            if c > 0 {
                alleles.push(Allele {
                    id: (seed as u32).wrapping_add(i as u32 * 7),
                    count: c,
                    fit: 0.0,
                    peak: c as f64 / n as f64,
                });
            }
        }
        Self {
            n,
            s: cfg.s,
            mu: (n as f64 * 0.0007).clamp(0.08, 0.18),
            alleles,
            hist: vec![Col::default(); HIST],
            events: Vec::new(),
            next_id: (seed as u32).wrapping_add(101),
            last_fixed: u32::MAX,
            rng,
        }
    }

    fn step(&mut self, gen: u64) {
        let len = self.alleles.len();
        if len == 0 {
            return;
        }
        // Wright-Fisher resampling with fitness weights.
        let mut cum = [0.0f64; MAX_ALLELES];
        let mut tot = 0.0;
        for (i, a) in self.alleles.iter().enumerate() {
            tot += a.count as f64 * (1.0 + a.fit);
            cum[i] = tot;
        }
        let mut newc = [0u32; MAX_ALLELES];
        if tot > 0.0 {
            for _ in 0..self.n {
                let u = self.rng.gen_f64() * tot;
                let i = cum[..len].iter().position(|&c| u < c).unwrap_or(len - 1);
                newc[i] += 1;
            }
        } else {
            newc[0] = self.n;
        }
        for (a, &c) in self.alleles.iter_mut().zip(newc.iter()) {
            a.count = c;
        }
        // Mutation: one individual founds a new allele next to its parent's band.
        if len < MAX_ALLELES && self.rng.gen_f64() < self.mu {
            let mut pick = self.rng.gen_index(self.n as usize) as u32;
            let mut parent = 0;
            for (i, a) in self.alleles.iter().enumerate() {
                if pick < a.count {
                    parent = i;
                    break;
                }
                pick -= a.count;
            }
            if self.alleles[parent].count > 0 {
                self.alleles[parent].count -= 1;
                let ben = self.s > 0.0 && self.rng.gen_f64() < 0.3;
                let fit =
                    (self.alleles[parent].fit + if ben { self.s } else { 0.0 }).min(self.s * 3.0);
                self.alleles.insert(
                    parent + 1,
                    Allele {
                        id: self.next_id,
                        count: 1,
                        fit,
                        peak: 1.0 / self.n as f64,
                    },
                );
                self.next_id = self.next_id.wrapping_add(1);
            }
        }
        // Losses and fixation.
        let had = self.alleles.len();
        let mut below = 0u32;
        for a in &self.alleles {
            if a.count == 0 && a.peak >= LOSS_MARK {
                self.events.push(Event {
                    gen,
                    kind: EvKind::Lost,
                    id: a.id,
                    y: below as f64 / self.n as f64,
                });
            }
            below += a.count;
        }
        self.alleles.retain(|a| a.count > 0);
        if self.alleles.is_empty() {
            self.alleles.push(Allele {
                id: self.next_id,
                count: self.n,
                fit: 0.0,
                peak: 1.0,
            });
            self.next_id = self.next_id.wrapping_add(1);
        }
        if had >= 2 && self.alleles.len() == 1 && self.alleles[0].id != self.last_fixed {
            let a = self.alleles[0];
            self.last_fixed = a.id;
            self.events.push(Event {
                gen,
                kind: if a.fit > 0.0 {
                    EvKind::Sweep
                } else {
                    EvKind::Fixed
                },
                id: a.id,
                y: 0.5,
            });
        }
        // Keep fitness relative to the least fit allele so sweeps never saturate.
        let min_fit = self
            .alleles
            .iter()
            .map(|a| a.fit)
            .fold(f64::INFINITY, f64::min);
        let n = self.n as f64;
        let mut col = Col::default();
        for (i, a) in self.alleles.iter_mut().enumerate() {
            a.fit -= min_fit;
            a.peak = a.peak.max(a.count as f64 / n);
            col.ids[i] = a.id;
            col.counts[i] = a.count.min(u16::MAX as u32) as u16;
            if a.fit > 0.0 {
                col.ben |= 1 << i;
            }
        }
        col.len = self.alleles.len() as u8;
        self.hist[(gen % HIST as u64) as usize] = col;
        self.events
            .retain(|e| gen.saturating_sub(e.gen) < HIST as u64);
    }

    fn heterozygosity(&self) -> f64 {
        let n = self.n as f64;
        1.0 - self
            .alleles
            .iter()
            .map(|a| (a.count as f64 / n).powi(2))
            .sum::<f64>()
    }
}

struct DriftAnim {
    pal: Pal,
    lut: Vec<Rgb>,
    panes: Vec<Pane>,
    /// Generations simulated so far (the newest column is `step - 1`).
    step: u64,
    hist_start: u64,
    init: bool,
}

const EIGHTHS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

impl DriftAnim {
    fn new(pal: Pal) -> Self {
        Self {
            pal,
            lut: build_oklab_lut(&pal.stops, 64),
            panes: Vec::new(),
            step: 0,
            hist_start: 0,
            init: false,
        }
    }

    fn reset(&mut self, target: u64) {
        let seed = resync_seed(BASE_SEED, 0, 0, target);
        self.panes = PANES
            .iter()
            .enumerate()
            .map(|(i, cfg)| {
                Pane::new(
                    cfg,
                    seed ^ (i as u64 + 1).wrapping_mul(0xA24B_AED4_963E_E407),
                )
            })
            .collect();
        self.step = target.saturating_sub(WARMUP);
        self.hist_start = self.step;
        self.init = true;
    }

    fn allele_color(&self, id: u32) -> Rgb {
        let f = (id as f64 * 0.618_033_988_75).fract();
        self.lut[((f * (self.lut.len() - 1) as f64) as usize).min(self.lut.len() - 1)]
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_pane(
        &self,
        surf: &mut Surface,
        pi: usize,
        top: i32,
        ph: i32,
        px0: i32,
        px1: i32,
        legend: bool,
        tn: f64,
    ) {
        let pal = self.pal;
        let pane = &self.panes[pi];
        let cur = self.step - 1;
        let w = surf.cols as i32;
        // Header.
        let s_txt = if pane.s > 0.0 {
            format!("{:.2}", pane.s)
        } else {
            "0".to_string()
        };
        let head = format!("N={}  s={}", pane.n, s_txt);
        surf.set_glyph(px0, top, '▍', Some(pal.accent), ATTR_BOLD);
        surf.draw_text(px0 + 2, top, &head, Some(pal.text), None, ATTR_BOLD);
        let tx = px0 + 3 + head.chars().count() as i32;
        surf.draw_text(tx, top, "·", Some(pal.muted), None, ATTR_DIM);
        surf.draw_text(
            tx + 2,
            top,
            PANES[pi].tag,
            Some(pal.muted),
            None,
            ATTR_NORMAL,
        );
        let stats = format!(
            "H={:.2}  {} allele{}",
            pane.heterozygosity(),
            pane.alleles.len(),
            if pane.alleles.len() == 1 { "" } else { "s" }
        );
        let sx = w - 1 - stats.chars().count() as i32;
        if sx > tx + 4 + PANES[pi].tag.chars().count() as i32 {
            surf.draw_text(sx, top, &stats, Some(pal.muted), None, ATTR_DIM);
        }
        // Dim rule across the rest of the header.
        let rule_from = tx + 3 + PANES[pi].tag.chars().count() as i32;
        for x in rule_from..sx.min(w) - 1 {
            surf.set_glyph(x, top, '─', Some(scale_rgb(pal.muted, 0.6)), ATTR_DIM);
        }

        let h8 = ph * 8;
        let y_bottom = top + ph; // plot rows are top+1 ..= top+ph
        let span = (px1 - px0).max(1) as f64;
        for x in px0..=px1 {
            let back = (px1 - x) as u64;
            if back > cur || cur - back < self.hist_start || back >= HIST as u64 {
                continue;
            }
            let gen = cur - back;
            let col = &pane.hist[(gen % HIST as u64) as usize];
            let len = (col.len as usize).min(MAX_ALLELES);
            if len == 0 {
                continue;
            }
            // Band heights in eighths, each at least 2 so new mutants stay visible.
            let mut wts = [0i32; MAX_ALLELES];
            let mut sum = 0;
            let mut big = 0;
            for i in 0..len {
                let f = col.counts[i] as f64 / pane.n as f64;
                wts[i] = ((f * h8 as f64).round() as i32).max(2);
                sum += wts[i];
                if wts[i] > wts[big] {
                    big = i;
                }
            }
            wts[big] = (wts[big] - (sum - h8)).max(2);
            let age = (x - px0) as f64 / span;
            let bright = 0.32 + 0.68 * age.powf(0.8);
            let attr = if age < 0.3 {
                ATTR_DIM
            } else if px1 - x < 2 {
                ATTR_BOLD
            } else {
                ATTR_NORMAL
            };
            let mut b = 0;
            for i in 0..len {
                // Visible top: a 1-eighth seam separates stacked alleles.
                let top8 = if i + 1 == len {
                    h8
                } else {
                    (b + wts[i] - 1).min(h8)
                };
                let base = self.allele_color(col.ids[i]);
                let ben = col.ben & (1 << i) != 0;
                let c = if ben {
                    lerp_rgb(base, pal.accent, 0.18)
                } else {
                    base
                };
                let r0 = (b / 8).max(0);
                let r1 = ((top8 - 1).max(b) / 8).min(ph - 1);
                for r in r0..=r1 {
                    let cell_lo = r * 8;
                    let cell_hi = cell_lo + 8;
                    let lvl = if top8 < cell_hi { top8 - cell_lo } else { 8 };
                    if lvl <= 0 {
                        continue;
                    }
                    let y = y_bottom - r;
                    // Lower alleles' partial tops win over a band that merely starts here.
                    if top8 >= cell_hi && b > cell_lo {
                        if let Some(cell) = surf.get(x, y) {
                            if cell.glyph != ' ' {
                                continue;
                            }
                        }
                    }
                    let shade = 0.86 + 0.14 * ((r * 8 + 4 - b) as f64 / wts[i].max(1) as f64);
                    let g = EIGHTHS[(lvl.clamp(1, 8) - 1) as usize];
                    surf.set_glyph(x, y, g, Some(scale_rgb(c, bright * shade)), attr);
                }
                b += wts[i];
            }
        }
        // Event markers.
        for e in &pane.events {
            let back = cur.saturating_sub(e.gen);
            if e.gen > cur || back as i64 > (px1 - px0) as i64 || e.gen < self.hist_start {
                continue;
            }
            let x = px1 - back as i32;
            let fresh = back < 12;
            let flash = if fresh {
                0.6 + 0.4 * (tn * 12.0).sin().abs()
            } else {
                0.0
            };
            let fade = (1.0 - back as f64 / span).clamp(0.25, 1.0);
            match e.kind {
                EvKind::Fixed | EvKind::Sweep => {
                    let base = lerp_rgb(self.allele_color(e.id), pal.accent, 0.55);
                    let c = scale_rgb(lerp_rgb(base, (255, 255, 255), flash * 0.5), fade);
                    let a = if fresh { ATTR_BOLD } else { ATTR_NORMAL };
                    for r in 1..=ph {
                        let g = if fresh { '┃' } else { '╎' };
                        surf.set_glyph(x, top + r, g, Some(c), a);
                    }
                    let label = if e.kind == EvKind::Sweep {
                        "▲ sweep"
                    } else {
                        "✦ fixed"
                    };
                    let lx = x - label.chars().count() as i32 - 1;
                    if lx >= px0 && ph >= 2 {
                        surf.draw_text(lx, top + 1, label, Some(c), None, a);
                    }
                }
                EvKind::Lost => {
                    let y = y_bottom - ((e.y * ph as f64).floor() as i32).clamp(0, ph - 1);
                    let c = scale_rgb(lerp_rgb(pal.text, (255, 255, 255), flash * 0.6), fade);
                    surf.set_glyph(
                        x,
                        y,
                        '✕',
                        Some(c),
                        if fresh { ATTR_BOLD } else { ATTR_NORMAL },
                    );
                }
            }
        }
        // Growth front and live legend.
        for r in 1..=ph {
            surf.set_glyph(
                px1 + 1,
                top + r,
                '▏',
                Some(scale_rgb(pal.muted, 0.8)),
                ATTR_DIM,
            );
        }
        if legend {
            let mut order: Vec<&Allele> = pane.alleles.iter().collect();
            order.sort_by_key(|a| std::cmp::Reverse(a.count));
            for (i, a) in order.iter().take(ph as usize).enumerate() {
                let y = top + 1 + i as i32;
                let pct = (a.count as f64 * 100.0 / pane.n as f64).round() as i32;
                let c = self.allele_color(a.id);
                surf.set_glyph(px1 + 3, y, '█', Some(c), ATTR_NORMAL);
                let txt = if a.count > 0 && pct < 1 {
                    " <1%".to_string()
                } else {
                    format!("{pct:>3}%")
                };
                surf.draw_text(px1 + 5, y, &txt, Some(pal.text), None, ATTR_NORMAL);
                if a.fit > 0.0 {
                    surf.set_glyph(px1 + 9, y, '▲', Some(pal.accent), ATTR_BOLD);
                }
            }
        }
    }
}

impl Animation for DriftAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        let target = sim_target(t, GEN_RATE, WARMUP);
        if !self.init || target < self.step || target - self.step > CATCHUP_CAP {
            self.reset(target);
        }
        let owed = target - self.step;
        let mut step = self.step;
        let panes = &mut self.panes;
        run_budgeted(owed, || {
            for p in panes.iter_mut() {
                p.step(step);
            }
            step += 1;
        });
        self.step = step;
        if surf.cols < 24 || surf.rows < 8 || self.step == 0 {
            return;
        }
        let tn = if t.is_finite() {
            t.rem_euclid(TICK_PERIOD)
        } else {
            0.0
        };
        let pal = self.pal;
        let (w, h) = (surf.cols as i32, surf.rows as i32);
        let cur = self.step - 1;

        // Title bar.
        surf.draw_text(1, 0, "WRIGHT-FISHER DRIFT", Some(pal.text), None, ATTR_BOLD);
        if w > 60 {
            surf.draw_text(
                21,
                0,
                "· Muller plot of allele frequencies",
                Some(pal.muted),
                None,
                ATTR_DIM,
            );
        }
        let gtxt = format!("gen {cur}");
        surf.draw_text(
            w - 1 - gtxt.chars().count() as i32,
            0,
            &gtxt,
            Some(pal.accent),
            None,
            ATTR_BOLD,
        );

        let avail = h - 2;
        let k = (avail / 6).clamp(1, PANES.len() as i32);
        let pane_h = avail / k;
        let ph = pane_h - 1;
        if ph < 2 {
            return;
        }
        let legend = w >= 60;
        let px0 = 1;
        let px1 = w - 2 - if legend { 10 } else { 1 };
        if px1 - px0 < 8 {
            return;
        }
        for pi in 0..k {
            let top = 1 + pi * pane_h;
            self.draw_pane(surf, pi as usize, top, ph, px0, px1, legend, tn);
        }

        // Scrolling generation axis.
        let ay = h - 1;
        let axis_c = scale_rgb(pal.muted, 0.7);
        for x in px0..=px1 {
            surf.set_glyph(x, ay, '─', Some(axis_c), ATTR_DIM);
        }
        let step_g = if w >= 120 { 50 } else { 100 };
        for x in px0..=px1 {
            let back = (px1 - x) as u64;
            if back > cur {
                continue;
            }
            let g = cur - back;
            if g.is_multiple_of(step_g) {
                surf.set_glyph(x, ay, '┴', Some(pal.muted), ATTR_NORMAL);
                let label = format!("{g}");
                let lx = x + 1;
                if lx + label.chars().count() as i32 <= px1 {
                    surf.draw_text(lx, ay, &label, Some(pal.muted), None, ATTR_NORMAL);
                }
            }
        }
        if legend {
            surf.draw_text(px1 + 2, ay, "◀ now", Some(pal.text), None, ATTR_NORMAL);
        }
    }
}

pub fn build(palette_name: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(DriftAnim::new(palette(palette_name))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn population_size_is_conserved() {
        let mut p = Pane::new(&PANES[1], 7);
        for g in 0..500 {
            p.step(g);
            let total: u32 = p.alleles.iter().map(|a| a.count).sum();
            assert_eq!(total, p.n);
            assert!(!p.alleles.is_empty() && p.alleles.len() <= MAX_ALLELES);
        }
    }

    #[test]
    fn small_population_fixes() {
        let mut p = Pane::new(&PANES[0], 3);
        for g in 0..400 {
            p.step(g);
        }
        assert!(p.events.iter().any(|e| e.kind != EvKind::Lost));
    }
}
