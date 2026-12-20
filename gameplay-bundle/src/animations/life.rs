use anim_core::{
    build_oklab_lut, AirflowOpts, AnimError, Animation, AnimationMeta, Rgb, Surface, ATTR_BOLD,
    ATTR_DIM, ATTR_NORMAL,
};

use super::{resync_seed, run_budgeted, sim_target, SeededRng};

const LIFE_SEED: u64 = 0xC04E_A11F_7E88_42A9;
/// Max catch-up generations per frame before resyncing (H4).
const LIFE_CATCHUP_CAP: u64 = 360;
/// Generations simulated after a resync so the field looks evolved, not freshly seeded.
const LIFE_WARMUP: u64 = 24;

pub const META: AnimationMeta = AnimationMeta {
    slug: "life",
    title: "Cellular Life Automaton",
    description: "Conway's Game of Life with OKLab age gradients — newly born cells glow bright cyan and age smoothly into deep blue before fading cleanly.",
    modality: "ANSI Cellular Automata",
    bundle: "gameplay",
    palettes: &["bioluminescent", "coral", "solar"],
    palette_swatches: &[
        [(156, 255, 255), (56, 178, 248), (24, 54, 146)],
        [(255, 214, 186), (255, 108, 142), (108, 38, 118)],
        [(255, 250, 176), (255, 156, 52), (132, 42, 34)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

struct PaletteSpec {
    age_stops: [Rgb; 4], // oldest -> deep -> mid -> newborn
    trail: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "coral" => PaletteSpec {
            age_stops: [
                (72, 24, 92),
                (156, 54, 128),
                (255, 108, 142),
                (255, 224, 198),
            ],
            trail: (62, 28, 76),
        },
        "solar" => PaletteSpec {
            age_stops: [(92, 28, 24), (186, 76, 36), (255, 166, 56), (255, 252, 192)],
            trail: (76, 32, 24),
        },
        _ => PaletteSpec {
            age_stops: [
                (24, 54, 146),
                (34, 108, 214),
                (56, 198, 248),
                (168, 255, 255),
            ],
            trail: (24, 48, 112),
        },
    }
}

const GLIDER: &[(i32, i32)] = &[(1, 0), (2, 1), (0, 2), (1, 2), (2, 2)];
const R_PENTOMINO: &[(i32, i32)] = &[(1, 0), (2, 0), (0, 1), (1, 1), (1, 2)];
const ACORN: &[(i32, i32)] = &[(1, 0), (3, 1), (0, 2), (1, 2), (4, 2), (5, 2), (6, 2)];
const LWSS: &[(i32, i32)] = &[
    (1, 0),
    (4, 0),
    (0, 1),
    (0, 2),
    (4, 2),
    (0, 3),
    (1, 3),
    (2, 3),
    (3, 3),
];

struct LifeAnim {
    age_lut: Vec<Rgb>,
    trail_fg: Rgb,
    cols: usize,
    rows: usize,
    cur: Vec<u8>,
    next: Vec<u8>,
    trail: Vec<u8>,
    sim_step: u64,
    gens_since_seed: u64,
    recent_hashes: [u64; 4],
    rng: SeededRng,
}

impl LifeAnim {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        Self {
            age_lut: build_oklab_lut(&spec.age_stops, 32),
            trail_fg: spec.trail,
            cols: 0,
            rows: 0,
            cur: Vec::new(),
            next: Vec::new(),
            trail: Vec::new(),
            sim_step: 0,
            gens_since_seed: 0,
            recent_hashes: [0; 4],
            rng: SeededRng::from_seed(LIFE_SEED),
        }
    }

    fn reset_sim(&mut self, cols: usize, rows: usize) {
        self.cols = cols;
        self.rows = rows;
        let len = cols * rows;
        self.cur.resize(len, 0);
        self.next.resize(len, 0);
        self.trail.resize(len, 0);
        self.cur.fill(0);
        self.next.fill(0);
        self.trail.fill(0);
        self.sim_step = 0;
        self.gens_since_seed = 0;
        self.recent_hashes = [0; 4];
        self.rng = SeededRng::from_seed(LIFE_SEED ^ ((cols as u64) << 16) ^ (rows as u64));
        self.seed_colony();
    }

    /// H4: Life is visually memoryless, so instead of replaying a large step debt
    /// jump to `step` with a deterministic colony derived from (size, step).
    fn resync(&mut self, cols: usize, rows: usize, step: u64) {
        self.reset_sim(cols, rows);
        self.rng = SeededRng::from_seed(resync_seed(LIFE_SEED, cols, rows, step));
        self.seed_colony();
        self.sim_step = step;
    }

    fn stamp(&mut self, ox: i32, oy: i32, pts: &[(i32, i32)], flip_x: bool) {
        let w = self.cols as i32;
        let h = self.rows as i32;
        if w == 0 || h == 0 {
            return;
        }
        for &(dx, dy) in pts {
            let x = (ox + if flip_x { -dx } else { dx }).rem_euclid(w) as usize;
            let y = (oy + dy).rem_euclid(h) as usize;
            self.cur[y * self.cols + x] = 1;
        }
    }

    fn seed_colony(&mut self) {
        self.cur.fill(0);
        self.gens_since_seed = 0;
        let w = self.cols as i32;
        let h = self.rows as i32;

        // Place methuselahs + gliders + spaceships across the field
        self.stamp(w / 3, h / 2, R_PENTOMINO, false);
        let flip_acorn = (self.rng.next_u64() & 1) == 0;
        self.stamp((w * 2) / 3, h / 2, ACORN, flip_acorn);
        self.stamp(w / 5, h / 4, LWSS, false);
        self.stamp((w * 4) / 5, (h * 3) / 4, LWSS, true);

        let glider_count = ((w * h) / 320).clamp(4, 12);
        for _ in 0..glider_count {
            let gx = self.rng.gen_index(self.cols) as i32;
            let gy = self.rng.gen_index(self.rows) as i32;
            let flip = (self.rng.next_u64() & 1) == 0;
            self.stamp(gx, gy, GLIDER, flip);
        }

        // Add organic soup clusters for immediate newborn sparkle
        for _ in 0..3 {
            let cx = 4 + self.rng.gen_index(self.cols.saturating_sub(8).max(1)) as i32;
            let cy = 3 + self.rng.gen_index(self.rows.saturating_sub(6).max(1)) as i32;
            for dy in -2..=2 {
                for dx in -3..=3 {
                    if self.rng.gen_index(3) == 0 {
                        let x = (cx + dx).rem_euclid(w) as usize;
                        let y = (cy + dy).rem_euclid(h) as usize;
                        self.cur[y * self.cols + x] = 1;
                    }
                }
            }
        }
    }

    fn step_sim(&mut self) {
        self.sim_step += 1;
        self.gens_since_seed += 1;

        let w = self.cols;
        let h = self.rows;
        let mut live_count = 0usize;
        let mut hash = 0x517C_C1B7_2722_0A95_u64;

        for y in 0..h {
            let ym = if y == 0 { h - 1 } else { y - 1 };
            let yp = if y + 1 == h { 0 } else { y + 1 };
            let row_m = ym * w;
            let row_0 = y * w;
            let row_p = yp * w;

            for x in 0..w {
                let xm = if x == 0 { w - 1 } else { x - 1 };
                let xp = if x + 1 == w { 0 } else { x + 1 };

                let neighbors = (self.cur[row_m + xm] > 0) as u8
                    + (self.cur[row_m + x] > 0) as u8
                    + (self.cur[row_m + xp] > 0) as u8
                    + (self.cur[row_0 + xm] > 0) as u8
                    + (self.cur[row_0 + xp] > 0) as u8
                    + (self.cur[row_p + xm] > 0) as u8
                    + (self.cur[row_p + x] > 0) as u8
                    + (self.cur[row_p + xp] > 0) as u8;

                let idx = row_0 + x;
                let age = self.cur[idx];

                let next_age = if age > 0 {
                    if neighbors == 2 || neighbors == 3 {
                        age.saturating_add(1)
                    } else {
                        0
                    }
                } else if neighbors == 3 {
                    1
                } else {
                    0
                };

                self.next[idx] = next_age;
                if next_age > 0 {
                    live_count += 1;
                    self.trail[idx] = 0;
                    hash = hash.wrapping_mul(0x9E37_79B9_7F4A_7C15)
                        ^ ((idx as u64) << 8)
                        ^ (next_age > 1) as u64;
                } else if age > 0 {
                    self.trail[idx] = 6;
                } else if self.trail[idx] > 0 {
                    self.trail[idx] -= 1;
                }
            }
        }

        std::mem::swap(&mut self.cur, &mut self.next);

        let stalled =
            live_count < 10 || self.recent_hashes.contains(&hash) || self.gens_since_seed >= 220;
        self.recent_hashes[self.sim_step as usize % 4] = hash;

        if stalled {
            self.seed_colony();
        }
    }
}

impl Animation for LifeAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 6 || surf.rows < 4 {
            return;
        }

        if self.cols != surf.cols || self.rows != surf.rows {
            self.reset_sim(surf.cols, surf.rows);
        }

        let target_step = sim_target(t, 10.0, 0);
        if target_step < self.sim_step {
            self.reset_sim(surf.cols, surf.rows);
        }
        if target_step - self.sim_step > LIFE_CATCHUP_CAP {
            self.resync(surf.cols, surf.rows, target_step - LIFE_WARMUP);
        }
        let catchup = (target_step - self.sim_step).min(LIFE_CATCHUP_CAP);
        run_budgeted(catchup, || self.step_sim());

        let lut_max = self.age_lut.len() - 1;
        for y in 0..self.rows {
            for x in 0..self.cols {
                let idx = y * self.cols + x;
                let age = self.cur[idx];
                let ix = x as i32;
                let iy = y as i32;

                if age > 0 {
                    // Newly born (age=1) maps to lut_max (bright cyan), aging down to 0 (deep blue)
                    let norm = (1.0 - ((age.saturating_sub(1)) as f64 / 22.0)).clamp(0.0, 1.0);
                    let fg = self.age_lut[((norm * lut_max as f64) as usize).min(lut_max)];
                    let (ch, attrs) = if age == 1 {
                        ('✦', ATTR_BOLD)
                    } else if age <= 3 {
                        ('▓', ATTR_BOLD)
                    } else if age <= 9 {
                        ('▒', ATTR_NORMAL)
                    } else if age <= 18 {
                        ('░', ATTR_NORMAL)
                    } else {
                        ('▪', ATTR_DIM)
                    };
                    surf.set_glyph(ix, iy, ch, Some(fg), attrs);
                } else {
                    let tr = self.trail[idx];
                    if tr > 0 {
                        let ch = if tr >= 4 { '·' } else { '.' };
                        surf.set_glyph(ix, iy, ch, Some(self.trail_fg), ATTR_DIM);
                    }
                }
            }
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(LifeAnim::new(palette)))
}
