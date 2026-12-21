//! Phylogenetic cladogram growth: a seeded birth-death tree is revealed from a root on the left
//! toward the present on the right. Lineages extend, speciate (`┬ │ └`), or go extinct (`✕`),
//! collecting mutation ticks and evolving traits; traits that arise independently on separate
//! lineages (convergence) pulse in matching accent colors. Surviving tips get species labels on
//! a Mya time axis, then the tree fades and regrows from a new seed.

use super::util::SeededRng;
use anim_core::{
    build_oklab_lut, lerp_rgb, scale_rgb, smoothstep, AirflowOpts, AnimError, Animation,
    AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL, TICK_PERIOD,
};

pub const META: AnimationMeta = AnimationMeta {
    slug: "cladogram",
    title: "Phylogenetic Cladogram Growth",
    description: "A box-drawn tree of life grows from its root across a Mya time axis as lineages tick with mutations, branch into new species or die out under dim crosses, while traits that evolve independently on separate branches pulse in matching accent colors beside the named living tips.",
    modality: "Box Drawing Tree + Glyph Traits + Time Axis",
    bundle: "biology",
    palettes: &["fossil", "verdant", "abyssal"],
    palette_swatches: &[
        [(226, 204, 160), (236, 112, 74), (92, 196, 236)],
        [(150, 226, 120), (255, 196, 70), (226, 96, 186)],
        [(110, 210, 236), (255, 150, 90), (190, 130, 255)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

/// Seconds per grow / hold / fade cycle.
const CYCLE: f64 = 26.0;
const GROW_END: f64 = 19.0;
const FADE_START: f64 = 24.0;
const TRAIT_GLYPHS: [char; 5] = ['◆', '●', '▲', '■', '★'];
const SPANS_MYA: [u32; 8] = [66, 145, 201, 252, 299, 359, 419, 541];

#[derive(Clone, Copy)]
struct Pal {
    branch: [Rgb; 3],
    clades: [Rgb; 4],
    traits: [Rgb; 5],
    text: Rgb,
    muted: Rgb,
}

fn palette(name: &str) -> Pal {
    match name {
        "verdant" => Pal {
            branch: [(52, 98, 60), (104, 176, 92), (196, 240, 150)],
            clades: [
                (150, 226, 120),
                (90, 200, 170),
                (200, 220, 90),
                (120, 180, 220),
            ],
            traits: [
                (255, 196, 70),
                (226, 96, 186),
                (90, 170, 255),
                (255, 120, 80),
                (250, 240, 120),
            ],
            text: (226, 240, 216),
            muted: (112, 136, 108),
        },
        "abyssal" => Pal {
            branch: [(36, 70, 110), (70, 150, 196), (170, 236, 250)],
            clades: [
                (110, 210, 236),
                (120, 140, 250),
                (80, 220, 190),
                (200, 170, 250),
            ],
            traits: [
                (255, 150, 90),
                (190, 130, 255),
                (120, 255, 170),
                (255, 96, 140),
                (255, 230, 120),
            ],
            text: (214, 232, 246),
            muted: (96, 120, 146),
        },
        _ => Pal {
            branch: [(96, 76, 58), (176, 148, 110), (238, 222, 186)],
            clades: [
                (226, 204, 160),
                (206, 170, 130),
                (214, 196, 150),
                (190, 178, 160),
            ],
            traits: [
                (236, 112, 74),
                (92, 196, 236),
                (150, 210, 96),
                (220, 120, 210),
                (255, 210, 90),
            ],
            text: (238, 228, 208),
            muted: (138, 122, 102),
        },
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Fate {
    Speciated { child_row: i32 },
    Extinct,
    Survived,
}

struct Lineage {
    row: i32,
    /// Column of the node this lineage branched from (its line starts at `born + 1`).
    born: i32,
    end: i32,
    fate: Fate,
    clade: u8,
    ticks: Vec<i32>,
    origins: Vec<(i32, u8)>,
    /// Trait bitmask carried at the tip (inherited plus own origins).
    traits: u8,
    name: String,
}

struct Tree {
    cols: usize,
    rows: usize,
    cycle: i64,
    x0: i32,
    x_end: i32,
    y0: i32,
    y1: i32,
    span_mya: u32,
    lineages: Vec<Lineage>,
    /// Column where each trait type first becomes convergent (second independent origin).
    conv_x: [Option<i32>; 5],
    extinct: usize,
    survivors: usize,
}

fn species_name(rng: &mut SeededRng) -> String {
    const HEAD: [&str; 24] = [
        "Ar", "Bel", "Cor", "Dra", "Eu", "Fel", "Gal", "Hy", "Ix", "Lu", "Mor", "Neo", "Or", "Pyr",
        "Rha", "Syl", "Tri", "Ul", "Vor", "Xen", "Zy", "Cal", "Ther", "Ost",
    ];
    const MID: [&str; 10] = ["", "", "", "o", "a", "i", "e", "ar", "on", "y"];
    const TAIL: [&str; 14] = [
        "ax", "ia", "on", "us", "is", "ex", "yx", "ops", "ura", "ites", "odon", "ella", "erus",
        "ix",
    ];
    let mut s = String::new();
    s.push_str(HEAD[rng.gen_index(HEAD.len())]);
    s.push_str(MID[rng.gen_index(MID.len())]);
    s.push_str(TAIL[rng.gen_index(TAIL.len())]);
    s.chars().take(8).collect()
}

impl Tree {
    fn generate(cols: usize, rows: usize, cycle: i64, seed: u64) -> Self {
        let (w, h) = (cols as i32, rows as i32);
        let label_w = if w >= 70 {
            16
        } else if w >= 50 {
            10
        } else {
            1
        };
        let x0 = 2;
        let x_end = (w - 2 - label_w).max(x0 + 4);
        let y0 = 2;
        let y1 = (h - 4).max(y0);
        let mut rng = SeededRng::from_seed(seed);
        let span_mya = SPANS_MYA[rng.gen_index(SPANS_MYA.len())];
        let width = (x_end - x0).max(1) as f64;
        let nrows = (y1 - y0 + 1) as f64;
        // Speciation scales with the free rows a lineage owns, so wide ranges split early and
        // the tree fills the screen; extinction mostly prunes lineages with little room.
        let lambda0 = (2.7 / width).clamp(0.01, 0.2);
        let mu = (1.6 / width).clamp(0.005, 0.1);
        let rho = 0.075;
        let tau = (3.5 / (width * nrows.sqrt())).clamp(0.004, 0.05);

        struct Pending {
            row: i32,
            hi: i32,
            born: i32,
            traits: u8,
            clade: u8,
            depth: u32,
        }
        let mut stack = vec![Pending {
            row: y0,
            hi: y1,
            born: x0 - 1,
            traits: 0,
            clade: 0,
            depth: 0,
        }];
        let mut lineages = Vec::new();
        let mut origin_count = [0u32; 5];
        let mut next_clade = 1u8;
        while let Some(p) = stack.pop() {
            let mut ticks = Vec::new();
            let mut origins = Vec::new();
            let mut traits = p.traits;
            let mut fate = Fate::Survived;
            let mut end = x_end;
            for x in (p.born + 1)..=x_end {
                if x == x_end {
                    break;
                }
                let age = x - p.born;
                let r = rng.gen_f64();
                let room = (p.hi - p.row + 1) as f64;
                let lambda = (lambda0 * (0.6 + 0.25 * room)).min(0.45);
                if age >= 3 && x <= x_end - 4 && p.hi > p.row && r < lambda {
                    let n = p.hi - p.row + 1;
                    let m = p.row
                        + ((n as f64 * (0.3 + 0.4 * rng.gen_f64())).round() as i32).clamp(1, n - 1);
                    fate = Fate::Speciated { child_row: m };
                    end = x;
                    let c2 = if p.depth < 3 {
                        let c = next_clade % 4;
                        next_clade = next_clade.wrapping_add(1);
                        c
                    } else {
                        p.clade
                    };
                    stack.push(Pending {
                        row: m,
                        hi: p.hi,
                        born: x,
                        traits,
                        clade: c2,
                        depth: p.depth + 1,
                    });
                    stack.push(Pending {
                        row: p.row,
                        hi: m - 1,
                        born: x,
                        traits,
                        clade: p.clade,
                        depth: p.depth + 1,
                    });
                    break;
                }
                let mu_eff = if room > 2.0 { mu * 0.25 } else { mu };
                if p.depth > 0 && age >= 4 && x < x_end - 1 && rng.gen_f64() < mu_eff {
                    fate = Fate::Extinct;
                    end = x;
                    break;
                }
                if age >= 2 {
                    let q = rng.gen_f64();
                    if q < tau {
                        let free: Vec<u8> = (0..5u8).filter(|&k| traits & (1 << k) == 0).collect();
                        if !free.is_empty() {
                            let seen: Vec<u8> = free
                                .iter()
                                .copied()
                                .filter(|&k| origin_count[k as usize] > 0)
                                .collect();
                            let k = if !seen.is_empty() && rng.gen_f64() < 0.6 {
                                seen[rng.gen_index(seen.len())]
                            } else {
                                free[rng.gen_index(free.len())]
                            };
                            traits |= 1 << k;
                            origin_count[k as usize] += 1;
                            origins.push((x, k));
                            continue;
                        }
                    }
                    if q > 1.0 - rho {
                        ticks.push(x);
                    }
                }
            }
            let name = if fate == Fate::Survived {
                species_name(&mut rng)
            } else {
                String::new()
            };
            lineages.push(Lineage {
                row: p.row,
                born: p.born,
                end,
                fate,
                clade: p.clade,
                ticks,
                origins,
                traits,
                name,
            });
        }
        let mut conv_x = [None; 5];
        for (k, slot) in conv_x.iter_mut().enumerate() {
            let mut xs: Vec<i32> = lineages
                .iter()
                .flat_map(|l| l.origins.iter())
                .filter(|o| o.1 as usize == k)
                .map(|o| o.0)
                .collect();
            xs.sort_unstable();
            *slot = xs.get(1).copied();
        }
        let extinct = lineages.iter().filter(|l| l.fate == Fate::Extinct).count();
        let survivors = lineages.iter().filter(|l| l.fate == Fate::Survived).count();
        Self {
            cols,
            rows,
            cycle,
            x0,
            x_end,
            y0,
            y1,
            span_mya,
            lineages,
            conv_x,
            extinct,
            survivors,
        }
    }

    /// Several seeded candidates; keep the one that fills the most rows and shows convergence.
    fn best(cols: usize, rows: usize, cycle: i64) -> Self {
        let base = (cycle as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xC1AD_0001;
        let mut best: Option<(f64, Tree)> = None;
        for k in 0..6u64 {
            let t = Tree::generate(
                cols,
                rows,
                cycle,
                base.wrapping_add(k.wrapping_mul(0x2545_F491)),
            );
            let conv = t.conv_x.iter().filter(|c| c.is_some()).count() as f64;
            let score = t.survivors as f64 + 0.5 * t.extinct.min(6) as f64 + 3.0 * conv.min(2.0);
            if best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((score, t));
            }
        }
        best.map(|b| b.1)
            .unwrap_or_else(|| Tree::generate(cols, rows, cycle, base))
    }

    fn mya_at(&self, x: f64) -> f64 {
        let f = ((x - self.x0 as f64) / (self.x_end - self.x0).max(1) as f64).clamp(0.0, 1.0);
        self.span_mya as f64 * (1.0 - f)
    }
}

struct CladogramAnim {
    pal: Pal,
    time_lut: Vec<Rgb>,
    tree: Option<Tree>,
}

impl CladogramAnim {
    fn new(pal: Pal) -> Self {
        Self {
            pal,
            time_lut: build_oklab_lut(&pal.branch, 64),
            tree: None,
        }
    }

    fn branch_color(&self, tree: &Tree, x: i32, clade: u8) -> Rgb {
        let f = ((x - tree.x0) as f64 / (tree.x_end - tree.x0).max(1) as f64).clamp(0.0, 1.0);
        let base = self.time_lut[((f * 63.0) as usize).min(63)];
        lerp_rgb(base, self.pal.clades[(clade % 4) as usize], 0.3)
    }

    fn draw_axis(&self, surf: &mut Surface, tree: &Tree, fade: f64) {
        let pal = self.pal;
        let ay = tree.y1 + 2;
        let c = scale_rgb(pal.muted, fade);
        for x in tree.x0..=tree.x_end {
            surf.set_glyph(x, ay, '─', Some(c), ATTR_DIM);
        }
        let width = tree.x_end - tree.x0;
        let n = (width / 12).max(1);
        for i in 0..=n {
            let x = tree.x0 + width * i / n;
            surf.set_glyph(x, ay, '┴', Some(c), ATTR_NORMAL);
            let mya = tree.mya_at(x as f64).round() as i32;
            let label = mya.to_string();
            let lx = x - label.chars().count() as i32 / 2;
            surf.draw_text(lx, ay + 1, &label, Some(c), None, ATTR_NORMAL);
            // Faint time gridlines.
            for y in (tree.y0..=tree.y1).step_by(2) {
                surf.set_glyph(x, y, '·', Some(scale_rgb(pal.muted, 0.45 * fade)), ATTR_DIM);
            }
        }
        let unit_x = tree.x_end + 3;
        if unit_x + 3 < surf.cols as i32 {
            surf.draw_text(unit_x, ay + 1, "Mya", Some(c), None, ATTR_DIM);
        }
    }
}

impl Animation for CladogramAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 24 || surf.rows < 9 {
            return;
        }
        let tn = if t.is_finite() {
            t.rem_euclid(TICK_PERIOD)
        } else {
            0.0
        };
        let cycle = (tn / CYCLE).floor() as i64;
        let lt = (tn - cycle as f64 * CYCLE).clamp(0.0, CYCLE);
        let stale = self
            .tree
            .as_ref()
            .is_none_or(|tr| tr.cols != surf.cols || tr.rows != surf.rows || tr.cycle != cycle);
        if stale {
            self.tree = Some(Tree::best(surf.cols, surf.rows, cycle));
        }
        let Some(tree) = self.tree.take() else { return };
        let pal = self.pal;
        let fade = smoothstep(0.0, 0.5, lt) * (1.0 - smoothstep(FADE_START, CYCLE, lt));
        let fade = 0.15 + 0.85 * fade;
        let low = fade < 0.5;
        let grow = (lt / GROW_END).min(1.0);
        let xf = tree.x0 as f64 - 1.0 + (tree.x_end - tree.x0 + 2) as f64 * grow;
        let xi = xf.floor() as i32;

        self.draw_axis(surf, &tree, fade);

        // Frontier marker.
        if grow < 1.0 {
            let fc = scale_rgb(pal.muted, 0.8 * fade);
            for y in tree.y0..=tree.y1 {
                if surf
                    .get(xi, y)
                    .is_some_and(|c| c.glyph == ' ' || c.glyph == '·')
                {
                    surf.set_glyph(xi, y, '┊', Some(fc), ATTR_DIM);
                }
            }
            let label = format!("▼ {:.0} Mya", tree.mya_at(xf));
            let lx = (xi - 1).min(surf.cols as i32 - label.chars().count() as i32 - 1);
            surf.draw_text(
                lx,
                1,
                &label,
                Some(scale_rgb(pal.text, fade)),
                None,
                ATTR_BOLD,
            );
        }

        let conv_now = |k: usize| tree.conv_x[k].is_some_and(|x| (x as f64) <= xf);
        let pulse = 0.7 + 0.3 * (tn * 3.2).sin();

        for l in &tree.lineages {
            if (l.born as f64) > xf {
                continue;
            }
            let dead = l.fate == Fate::Extinct;
            let shown_to = l.end.min(xi);
            let (body_attr, body_scale) = if dead {
                (ATTR_DIM, 0.5)
            } else if low {
                (ATTR_DIM, 1.0)
            } else {
                (ATTR_NORMAL, 1.0)
            };
            for x in (l.born + 1)..=shown_to {
                let c = scale_rgb(self.branch_color(&tree, x, l.clade), body_scale * fade);
                surf.set_glyph(x, l.row, '─', Some(c), body_attr);
            }
            // Mutation ticks (fresh ones flash).
            for &x in &l.ticks {
                if x > shown_to {
                    continue;
                }
                let fresh = xf - (x as f64) < 1.5;
                let base = self.branch_color(&tree, x, l.clade);
                let c = if fresh {
                    lerp_rgb(base, (255, 255, 255), 0.6)
                } else {
                    lerp_rgb(base, pal.text, 0.35)
                };
                let a = if fresh { ATTR_BOLD } else { body_attr };
                surf.set_glyph(x, l.row, '┼', Some(scale_rgb(c, body_scale * fade)), a);
            }
            // Trait origins; convergent types pulse in their accent.
            for &(x, k) in &l.origins {
                if x > shown_to {
                    continue;
                }
                let k = k as usize;
                let conv = conv_now(k);
                let (c, a) = if conv {
                    (scale_rgb(pal.traits[k], pulse * fade), ATTR_BOLD)
                } else {
                    (scale_rgb(pal.traits[k], 0.75 * fade), ATTR_NORMAL)
                };
                surf.set_glyph(x, l.row, TRAIT_GLYPHS[k], Some(c), a);
            }
            if l.end > xi {
                // Growing tip.
                let c = lerp_rgb(self.branch_color(&tree, xi, l.clade), (255, 255, 255), 0.5);
                let g = if xf.fract() < 0.5 { '╴' } else { '▸' };
                let x = (xi + 1).max(l.born + 1);
                surf.set_glyph(x, l.row, g, Some(scale_rgb(c, fade)), ATTR_BOLD);
                continue;
            }
            let fresh = xf - (l.end as f64) < 2.0;
            match l.fate {
                Fate::Speciated { child_row } => {
                    let c = self.branch_color(&tree, l.end, l.clade);
                    let c = if fresh {
                        lerp_rgb(c, (255, 255, 255), 0.55)
                    } else {
                        c
                    };
                    let a = if fresh { ATTR_BOLD } else { body_attr };
                    let c = scale_rgb(c, fade);
                    surf.set_glyph(l.end, l.row, '┬', Some(c), a);
                    for y in (l.row + 1)..child_row {
                        surf.set_glyph(l.end, y, '│', Some(c), a);
                    }
                    surf.set_glyph(l.end, child_row, '└', Some(c), a);
                }
                Fate::Extinct => {
                    let c = if fresh {
                        lerp_rgb(pal.muted, pal.text, 0.8)
                    } else {
                        pal.muted
                    };
                    let a = if fresh { ATTR_BOLD } else { ATTR_DIM };
                    surf.set_glyph(l.end, l.row, '✕', Some(scale_rgb(c, fade)), a);
                }
                Fate::Survived => {
                    let c = self.branch_color(&tree, l.end, l.clade);
                    surf.set_glyph(l.end, l.row, '─', Some(scale_rgb(c, fade)), body_attr);
                    surf.set_glyph(l.end + 1, l.row, '●', Some(scale_rgb(c, fade)), ATTR_BOLD);
                    let label_t = smoothstep(GROW_END, GROW_END + 1.2, lt);
                    if label_t <= 0.0 {
                        continue;
                    }
                    let lx = l.end + 3;
                    let room = surf.cols as i32 - lx - 1;
                    if room < 3 {
                        continue;
                    }
                    let name: String = l.name.chars().take(room as usize).collect();
                    let nc = scale_rgb(lerp_rgb(pal.text, c, 0.35), label_t * fade);
                    surf.draw_text(lx, l.row, &name, Some(nc), None, ATTR_NORMAL);
                    let mut tx = lx + name.chars().count() as i32 + 1;
                    for k in 0..5usize {
                        if l.traits & (1 << k) == 0 || tx >= surf.cols as i32 - 1 {
                            continue;
                        }
                        let conv = conv_now(k);
                        let (tc, a) = if conv {
                            (scale_rgb(pal.traits[k], pulse * label_t * fade), ATTR_BOLD)
                        } else {
                            (scale_rgb(pal.traits[k], 0.6 * label_t * fade), ATTR_DIM)
                        };
                        surf.set_glyph(tx, l.row, TRAIT_GLYPHS[k], Some(tc), a);
                        tx += 1;
                    }
                }
            }
        }

        // HUD.
        let w = surf.cols as i32;
        surf.draw_text(
            1,
            0,
            "PHYLOGENY",
            Some(scale_rgb(pal.text, fade.max(0.6))),
            None,
            ATTR_BOLD,
        );
        if w >= 64 {
            surf.draw_text(11, 0, "· cladogram growth", Some(pal.muted), None, ATTR_DIM);
        }
        let revealed = tree
            .lineages
            .iter()
            .filter(|l| (l.born as f64) < xf)
            .count();
        let dead = tree
            .lineages
            .iter()
            .filter(|l| l.fate == Fate::Extinct && (l.end as f64) <= xf)
            .count();
        let stats = format!("lineages {revealed}  extinct {dead}");
        let conv: Vec<usize> = (0..5).filter(|&k| conv_now(k)).collect();
        let conv_w = if conv.is_empty() {
            0
        } else {
            12 + conv.len() as i32 * 2
        };
        let sx = w - 1 - stats.chars().count() as i32 - conv_w;
        if sx > 30 {
            surf.draw_text(sx, 0, &stats, Some(pal.muted), None, ATTR_NORMAL);
            if !conv.is_empty() {
                let cx = sx + stats.chars().count() as i32 + 2;
                surf.draw_text(cx, 0, "convergent", Some(pal.text), None, ATTR_NORMAL);
                for (i, &k) in conv.iter().enumerate() {
                    let c = scale_rgb(pal.traits[k], pulse);
                    surf.set_glyph(
                        cx + 11 + i as i32 * 2,
                        0,
                        TRAIT_GLYPHS[k],
                        Some(c),
                        ATTR_BOLD,
                    );
                }
            }
        }
        self.tree = Some(tree);
    }
}

pub fn build(palette_name: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(CladogramAnim::new(palette(palette_name))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_never_shared_by_live_lineages() {
        for cycle in 0..12 {
            let tree = Tree::best(100, 32, cycle);
            let mut tips: Vec<i32> = tree
                .lineages
                .iter()
                .filter(|l| l.fate == Fate::Survived)
                .map(|l| l.row)
                .collect();
            let n = tips.len();
            tips.sort_unstable();
            tips.dedup();
            assert_eq!(tips.len(), n);
            assert!(n >= 1);
            assert!(tips.iter().all(|&r| r >= tree.y0 && r <= tree.y1));
        }
    }

    #[test]
    fn origins_never_repeat_within_a_lineage_path() {
        let tree = Tree::best(120, 36, 3);
        for l in &tree.lineages {
            let mut seen = 0u8;
            for &(_, k) in &l.origins {
                assert_eq!(seen & (1 << k), 0);
                seen |= 1 << k;
            }
        }
    }
}
