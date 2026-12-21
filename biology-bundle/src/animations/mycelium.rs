//! Mycelial anastomosis: fungal hyphae germinate from spores and explore a textured nutrient
//! field with biased random walks, branching as they go. Tips that run into another part of
//! the network fuse (anastomosis) with a flash, closing loops. Absorbed food is routed back
//! toward the spores, so the cords that carry it thicken from `─│` to `━┃` and brighten,
//! while starved branches thin, fade and retract. Bright nutrient pulses stream along the
//! network, mushrooms fruit over rich ground, and a saturated colony senesces and regrows
//! from fresh spores.

use std::f32::consts::{PI, TAU};

use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, scale_rgb, smoothstep, value_noise2d, AirflowOpts,
    AnimError, Animation, AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
};

use super::util::{resync_seed, run_budgeted, sim_target, SeededRng};

pub const META: AnimationMeta = AnimationMeta {
    slug: "mycelium",
    title: "Mycelial Anastomosis",
    description: "Fungal hyphae fan out from spores across a speckled nutrient bed, branching and fusing into loops with bright flashes as food pulses stream home along cords that thicken toward rich ground, mushrooms fruit, and starved branches fade away.",
    modality: "Box-Drawing Network + Shaded Blocks",
    bundle: "biology",
    palettes: &["loam", "foxfire", "petri"],
    palette_swatches: &[
        [(214, 204, 182), (196, 150, 80), (204, 72, 48)],
        [(90, 230, 180), (40, 80, 120), (120, 255, 210)],
        [(240, 200, 230), (220, 200, 110), (230, 80, 170)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

/// Simulation steps per second.
const SIM_RATE: f64 = 24.0;
/// Max catch-up steps per frame before resyncing.
const CATCHUP_CAP: u64 = 360;
/// Growth replayed after a resync so the network is already spreading.
const WARMUP: u64 = 120;
const TIP_SPEED: f32 = 0.11;
const FLUX_EVERY: u64 = 6;
const SENESCE_STEPS: u16 = 96;
const COLONY_MAX_STEPS: u32 = 2600;
const EVENT_STEPS: u16 = 90;
const FLASH_STEPS: u8 = 16;
const SEED: u64 = 0x0F06_1C0D_E5A1_7EA5;

const DIRS: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
const LIGHT: [char; 16] = [
    '·', '╵', '╶', '╰', '╷', '│', '╭', '├', '╴', '╯', '─', '┴', '╮', '┤', '┬', '┼',
];
const HEAVY: [char; 16] = [
    '•', '╹', '╺', '┗', '╻', '┃', '┏', '┣', '╸', '┛', '━', '┻', '┓', '┫', '┳', '╋',
];

struct Pal {
    soil: [Rgb; 3],
    hypha: [Rgb; 3],
    tip: Rgb,
    pulse: Rgb,
    flash: Rgb,
    cap: Rgb,
    stem: Rgb,
    text: Rgb,
}

fn palette(name: &str) -> Pal {
    match name {
        "foxfire" => Pal {
            soil: [(22, 38, 64), (40, 84, 124), (74, 138, 178)],
            hypha: [(34, 84, 76), (88, 226, 178), (204, 255, 232)],
            tip: (226, 255, 244),
            pulse: (150, 255, 206),
            flash: (190, 255, 255),
            cap: (120, 255, 214),
            stem: (150, 206, 190),
            text: (150, 218, 200),
        },
        "petri" => Pal {
            soil: [(76, 64, 34), (152, 132, 62), (222, 202, 112)],
            hypha: [(128, 96, 124), (238, 198, 228), (255, 246, 255)],
            tip: (255, 255, 255),
            pulse: (255, 120, 200),
            flash: (255, 206, 242),
            cap: (232, 82, 172),
            stem: (238, 228, 238),
            text: (230, 210, 222),
        },
        _ => Pal {
            soil: [(64, 46, 30), (132, 94, 52), (198, 152, 82)],
            hypha: [(112, 102, 88), (214, 204, 182), (255, 248, 230)],
            tip: (255, 255, 238),
            pulse: (255, 214, 120),
            flash: (255, 238, 172),
            cap: (206, 74, 50),
            stem: (232, 222, 202),
            text: (212, 196, 168),
        },
    }
}

#[derive(Clone, Copy)]
struct Tip {
    x: f32,
    y: f32,
    px: f32,
    py: f32,
    hd: f32,
    cell: usize,
    id: u32,
    parent: u32,
    energy: f32,
    stuck: u8,
    alive: bool,
}

#[derive(Clone, Copy)]
struct Pulse {
    cell: usize,
}

#[derive(Clone, Copy)]
struct Mush {
    cell: usize,
    age: u16,
    life: u16,
    tint: f32,
}

#[derive(Clone, Copy)]
struct Flash {
    cell: usize,
    ttl: u8,
}

enum Move {
    Moved,
    Blocked,
    Fused,
}

struct Sim {
    w: usize,
    h: usize,
    rng: SeededRng,
    base_seed: u64,
    step: u64,
    colony: u32,
    age: u32,
    nutrient: Vec<f32>,
    rich: Vec<f32>,
    occ: Vec<bool>,
    links: Vec<u8>,
    parent: Vec<i32>,
    children: Vec<u16>,
    absorb: Vec<f32>,
    flux: Vec<f32>,
    thick: Vec<f32>,
    born: Vec<u32>,
    owner: Vec<u32>,
    root: Vec<u8>,
    ghost: Vec<u8>,
    order: Vec<(u32, u32)>,
    tips: Vec<Tip>,
    next_id: u32,
    pulses: Vec<Pulse>,
    mush: Vec<Mush>,
    flashes: Vec<Flash>,
    roots: Vec<usize>,
    fusions: u32,
    occupied: usize,
    max_tips: usize,
    senesce: u16,
    quiet: u32,
    food0: f32,
    food: f32,
    event: String,
    event_ttl: u16,
}

impl Sim {
    fn new(w: usize, h: usize, start: u64) -> Self {
        let n = w * h;
        let base_seed = resync_seed(SEED, w, h, start);
        let mut sim = Self {
            w,
            h,
            rng: SeededRng::from_seed(base_seed),
            base_seed,
            step: start,
            colony: 0,
            age: 0,
            nutrient: vec![0.0; n],
            rich: vec![0.0; n],
            occ: vec![false; n],
            links: vec![0; n],
            parent: vec![-1; n],
            children: vec![0; n],
            absorb: vec![0.0; n],
            flux: vec![0.0; n],
            thick: vec![0.0; n],
            born: vec![0; n],
            owner: vec![0; n],
            root: vec![0; n],
            ghost: vec![0; n],
            order: Vec::new(),
            tips: Vec::new(),
            next_id: 1,
            pulses: Vec::new(),
            mush: Vec::new(),
            flashes: Vec::new(),
            roots: Vec::new(),
            fusions: 0,
            occupied: 0,
            max_tips: (n / 110).clamp(8, 120),
            senesce: 0,
            quiet: 0,
            food0: 1.0,
            food: 1.0,
            event: String::new(),
            event_ttl: 0,
        };
        sim.reset_colony();
        sim
    }

    fn reset_colony(&mut self) {
        let (w, h) = (self.w, self.h);
        self.rng =
            SeededRng::from_seed(self.base_seed ^ (self.colony as u64).wrapping_mul(0x9E37_79B9));
        let s = (self.rng.next_u64() & 0x7FFF_FFFF) as i32;
        // Rich blobs on top of patchy noise.
        let nblobs = 2 + self.rng.gen_index(3);
        let blobs: Vec<(f32, f32, f32)> = (0..nblobs)
            .map(|_| {
                (
                    self.rng.gen_f64() as f32 * w as f32,
                    self.rng.gen_f64() as f32 * h as f32,
                    5.0 + self.rng.gen_f64() as f32 * (w as f32 * 0.08).max(4.0),
                )
            })
            .collect();
        let mut total = 0.0;
        for y in 0..h {
            for x in 0..w {
                let (nx, ny) = (x as f64 / 15.0, y as f64 / 7.5);
                let nv = 0.65 * value_noise2d(nx, ny, s)
                    + 0.35 * value_noise2d(nx * 2.3, ny * 2.3, s ^ 0x55);
                let mut v = smoothstep(0.42, 0.8, nv) as f32 * 0.75;
                for &(bx, by, r) in &blobs {
                    let dx = x as f32 - bx;
                    let dy = (y as f32 - by) * 2.0;
                    let g = (-(dx * dx + dy * dy) / (r * r)).exp();
                    v = v.max(g);
                }
                let i = y * w + x;
                self.nutrient[i] = v;
                self.rich[i] = v;
                total += v;
            }
        }
        self.food0 = total.max(1.0);
        self.food = total;
        self.occ.fill(false);
        self.links.fill(0);
        self.parent.fill(-1);
        self.children.fill(0);
        self.absorb.fill(0.0);
        self.flux.fill(0.0);
        self.thick.fill(0.0);
        self.ghost.fill(0);
        self.order.clear();
        self.tips.clear();
        self.pulses.clear();
        self.mush.clear();
        self.flashes.clear();
        self.roots.clear();
        self.fusions = 0;
        self.occupied = 0;
        self.age = 0;
        self.senesce = 0;
        self.quiet = 0;
        let area = w * h;
        let nspores = 1 + usize::from(area > 2200) + usize::from(area > 6000);
        for k in 0..nspores {
            let x = (w as f32 * (0.18 + 0.64 * self.rng.gen_f64() as f32)) as usize;
            let y = (h as f32 * (0.2 + 0.6 * self.rng.gen_f64() as f32)) as usize;
            let (x, y) = (x.min(w - 1), y.min(h - 1));
            let c = y * w + x;
            if self.occ[c] {
                continue;
            }
            self.occupy(c, -1, 0, k as u8);
            self.roots.push(c);
            let arms = 3 + self.rng.gen_index(2);
            let off = self.rng.gen_f64() as f32 * TAU;
            for a in 0..arms {
                let hd = off + a as f32 * TAU / arms as f32;
                self.spawn_tip(c, hd, 0, 1.0);
            }
        }
        self.colony += 1;
        self.event = format!("spores germinate · colony {}", self.colony);
        self.event_ttl = EVENT_STEPS;
    }

    fn occupy(&mut self, c: usize, parent: i32, owner: u32, root: u8) {
        self.occ[c] = true;
        self.parent[c] = parent;
        self.born[c] = self.age;
        self.owner[c] = owner;
        self.root[c] = root;
        self.thick[c] = 0.0;
        self.absorb[c] = 0.0;
        self.ghost[c] = 0;
        self.order.push((c as u32, self.age));
        self.occupied += 1;
        if parent >= 0 {
            let p = parent as usize;
            self.children[p] = self.children[p].saturating_add(1);
        }
    }

    fn spawn_tip(&mut self, cell: usize, hd: f32, parent: u32, energy: f32) {
        let (x, y) = ((cell % self.w) as f32 + 0.5, (cell / self.w) as f32 + 0.5);
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.children[cell] = self.children[cell].saturating_add(1);
        self.tips.push(Tip {
            x,
            y,
            px: x,
            py: y,
            hd,
            cell,
            id,
            parent,
            energy,
            stuck: 0,
            alive: true,
        });
    }

    fn kill_tip(&mut self, k: usize) {
        let c = self.tips[k].cell;
        self.children[c] = self.children[c].saturating_sub(1);
        self.tips[k].alive = false;
    }

    fn nutrient_at(&self, x: f32, y: f32) -> f32 {
        if !(x >= 0.0 && y >= 0.0) {
            return 0.0;
        }
        let (cx, cy) = (x as usize, y as usize);
        if cx >= self.w || cy >= self.h {
            return 0.0;
        }
        let i = cy * self.w + cx;
        if self.occ[i] {
            self.nutrient[i] * 0.3
        } else {
            self.nutrient[i]
        }
    }

    /// Advances tip `k` one cell in direction `d`.
    fn advance(&mut self, k: usize, d: usize) -> Move {
        let t = self.tips[k];
        let (cx, cy) = ((t.cell % self.w) as i32, (t.cell / self.w) as i32);
        let (nx, ny) = (cx + DIRS[d].0, cy + DIRS[d].1);
        if nx < 0 || ny < 0 || nx >= self.w as i32 || ny >= self.h as i32 {
            return Move::Blocked;
        }
        let c2 = ny as usize * self.w + nx as usize;
        let bit = 1u8 << d;
        let opp = 1u8 << ((d + 2) % 4);
        if !self.occ[c2] {
            let root = self.root[t.cell];
            self.occupy(c2, t.cell as i32, t.id, root);
            self.links[t.cell] |= bit;
            self.links[c2] |= opp;
            self.children[t.cell] = self.children[t.cell].saturating_sub(1);
            self.children[c2] = self.children[c2].saturating_add(1);
            self.tips[k].cell = c2;
            return Move::Moved;
        }
        let own = self.owner[c2] == t.id || self.owner[c2] == t.parent;
        let old = self.age.saturating_sub(self.born[c2]) > 70;
        let foreign = self.root[c2] != self.root[t.cell];
        if !own && (old || foreign) && self.parent[t.cell] != c2 as i32 {
            self.links[t.cell] |= bit;
            self.links[c2] |= opp;
            self.flashes.push(Flash {
                cell: c2,
                ttl: FLASH_STEPS,
            });
            self.fusions += 1;
            self.kill_tip(k);
            return Move::Fused;
        }
        Move::Blocked
    }

    fn step_tips(&mut self) {
        let n = self.tips.len();
        let mut alive = n;
        for k in 0..n {
            if !self.tips[k].alive {
                continue;
            }
            let mut t = self.tips[k];
            t.px = t.x;
            t.py = t.y;
            // Chemotropism: steer toward richer ground ahead.
            let look = 3.0;
            let sample =
                |s: &Self, a: f32| s.nutrient_at(t.x + a.cos() * look, t.y + a.sin() * look * 0.5);
            let nl = sample(self, t.hd - 0.55);
            let nr = sample(self, t.hd + 0.55);
            let noise = self.rng.gen_f64() as f32 - 0.5;
            t.hd = (t.hd + (nr - nl) * 0.3 + noise * 0.28).rem_euclid(TAU);
            let vx = t.hd.cos() * TIP_SPEED;
            let vy = t.hd.sin() * TIP_SPEED * 0.5;
            let (nx, ny) = (t.x + vx, t.y + vy);
            if nx < 0.0 || ny < 0.0 || nx >= self.w as f32 || ny >= self.h as f32 {
                // Bounce off the dish edge.
                if nx < 0.0 || nx >= self.w as f32 {
                    t.hd = PI - t.hd;
                }
                if ny < 0.0 || ny >= self.h as f32 {
                    t.hd = -t.hd;
                }
                self.tips[k] = t;
                continue;
            }
            self.tips[k] = t;
            let (cx, cy) = ((t.cell % self.w) as i32, (t.cell / self.w) as i32);
            let (tx, ty) = (nx as i32, ny as i32);
            let mut moves = [usize::MAX; 2];
            if tx != cx {
                moves[0] = if tx > cx { 1 } else { 3 };
            }
            if ty != cy {
                moves[1] = if ty > cy { 2 } else { 0 };
            }
            let mut blocked = false;
            for &d in &moves {
                if d == usize::MAX {
                    continue;
                }
                match self.advance(k, d) {
                    Move::Moved => {}
                    Move::Blocked => {
                        blocked = true;
                        break;
                    }
                    Move::Fused => {
                        blocked = true;
                        break;
                    }
                }
            }
            if !self.tips[k].alive {
                alive -= 1;
                continue;
            }
            let c = self.tips[k].cell;
            let (ccx, ccy) = ((c % self.w) as f32, (c / self.w) as f32);
            if blocked {
                let tip = &mut self.tips[k];
                let turn = if self.rng.gen_f64() < 0.5 { 1.0 } else { -1.0 };
                tip.hd = (tip.hd + turn * (PI * 0.5 + 0.4 * noise)).rem_euclid(TAU);
                tip.x = nx.clamp(ccx + 0.02, ccx + 0.98);
                tip.y = ny.clamp(ccy + 0.02, ccy + 0.98);
                tip.stuck = tip.stuck.saturating_add(1);
                if tip.stuck > 8 {
                    self.kill_tip(k);
                    alive -= 1;
                    continue;
                }
            } else {
                let tip = &mut self.tips[k];
                tip.x = nx;
                tip.y = ny;
                tip.stuck = tip.stuck.saturating_sub(1);
            }
            // Energy: feeding vs. the cost of growth.
            let food = self.nutrient[c];
            let tip = &mut self.tips[k];
            tip.energy = (tip.energy - 0.0026 + food * 0.005).min(1.5);
            if tip.energy <= 0.0 {
                self.kill_tip(k);
                alive -= 1;
                continue;
            }
            let entered = c != t.cell;
            if entered && alive < self.max_tips && self.rng.gen_f64() < (0.03 + 0.12 * food) as f64
            {
                let side = if self.rng.gen_f64() < 0.5 { 1.0 } else { -1.0 };
                let hd = self.tips[k].hd + side * (0.7 + 0.5 * self.rng.gen_f64() as f32);
                let e = 0.45 + 0.5 * food;
                let id = self.tips[k].id;
                self.tips[k].energy *= 0.85;
                self.spawn_tip(c, hd, id, e);
                alive += 1;
            }
        }
        self.tips.retain(|t| t.alive);
    }

    fn valid(&self, (i, b): (u32, u32)) -> bool {
        let i = i as usize;
        i < self.occ.len() && self.occ[i] && self.born[i] == b
    }

    fn absorb_food(&mut self) {
        let w = self.w;
        let h = self.h;
        let mut eaten = 0.0;
        for k in 0..self.order.len() {
            let e = self.order[k];
            if !self.valid(e) {
                continue;
            }
            let i = e.0 as usize;
            let take = self.nutrient[i] * 0.004;
            self.nutrient[i] -= take;
            let mut got = take;
            let (x, y) = (i % w, i / w);
            if x > 0 {
                got += eat(&mut self.nutrient[i - 1]);
            }
            if x + 1 < w {
                got += eat(&mut self.nutrient[i + 1]);
            }
            if y > 0 {
                got += eat(&mut self.nutrient[i - w]);
            }
            if y + 1 < h {
                got += eat(&mut self.nutrient[i + w]);
            }
            eaten += got;
            self.absorb[i] = self.absorb[i] * 0.94 + got * 0.06 * 100.0;
        }
        self.food = (self.food - eaten).max(0.0);
    }

    fn route_flux(&mut self) {
        let mut order = std::mem::take(&mut self.order);
        order.retain(|&e| self.valid(e));
        for &(i, _) in &order {
            self.flux[i as usize] = self.absorb[i as usize];
        }
        let mut max_flux = 1e-4f32;
        for &(i, _) in order.iter().rev() {
            let i = i as usize;
            max_flux = max_flux.max(self.flux[i]);
            let p = self.parent[i];
            if p >= 0 {
                self.flux[p as usize] += self.flux[i];
            }
        }
        let norm = 1.0 / (max_flux * 0.3);
        let mut pruned = 0;
        for &(i, _) in &order {
            let i = i as usize;
            let target = (self.flux[i] * norm).sqrt().min(1.0);
            self.thick[i] += (target - self.thick[i]) * 0.25;
            // Starved dead-end branches retract.
            let leaf = self.children[i] == 0 && self.links[i].count_ones() <= 1;
            let age = self.age.saturating_sub(self.born[i]);
            if leaf
                && self.parent[i] >= 0
                && self.thick[i] < 0.07
                && age > 220
                && pruned < 40
                && self.rng.gen_f64() < 0.3
            {
                self.remove_cell(i);
                pruned += 1;
            }
        }
        order.retain(|&e| self.valid(e));
        self.order = order;
    }

    fn remove_cell(&mut self, i: usize) {
        let (x, y) = ((i % self.w) as i32, (i / self.w) as i32);
        for (d, &(dx, dy)) in DIRS.iter().enumerate() {
            if self.links[i] & (1 << d) != 0 {
                let (nx, ny) = (x + dx, y + dy);
                if nx >= 0 && ny >= 0 && (nx as usize) < self.w && (ny as usize) < self.h {
                    let n = ny as usize * self.w + nx as usize;
                    self.links[n] &= !(1u8 << ((d + 2) % 4));
                }
            }
        }
        let p = self.parent[i];
        if p >= 0 {
            let p = p as usize;
            self.children[p] = self.children[p].saturating_sub(1);
        }
        self.links[i] = 0;
        self.occ[i] = false;
        self.parent[i] = -1;
        self.ghost[i] = 60;
        self.occupied = self.occupied.saturating_sub(1);
    }

    fn random_cell(&mut self) -> Option<usize> {
        if self.order.is_empty() {
            return None;
        }
        let e = self.order[self.rng.gen_index(self.order.len())];
        self.valid(e).then_some(e.0 as usize)
    }

    fn step_extras(&mut self) {
        // Nutrient pulses stream toward the spores.
        let max_pulses = 10 + self.occupied / 50;
        if self.pulses.len() < max_pulses && self.rng.gen_f64() < 0.45 {
            let mut best: Option<usize> = None;
            for _ in 0..6 {
                if let Some(c) = self.random_cell() {
                    if best.is_none_or(|b| self.absorb[c] > self.absorb[b]) {
                        best = Some(c);
                    }
                }
            }
            if let Some(c) = best {
                if self.absorb[c] > 0.02 && self.parent[c] >= 0 {
                    self.pulses.push(Pulse { cell: c });
                }
            }
        }
        if self.step.is_multiple_of(2) {
            for p in self.pulses.iter_mut() {
                let up = self.parent[p.cell];
                p.cell = if up >= 0 { up as usize } else { usize::MAX };
            }
            let occ = &self.occ;
            self.pulses.retain(|p| p.cell != usize::MAX && occ[p.cell]);
        }
        // Fruiting bodies over rich, well-fed ground.
        for m in self.mush.iter_mut() {
            m.age = m.age.saturating_add(1);
        }
        self.mush.retain(|m| m.age < m.life);
        let max_mush = 1 + self.w * self.h / 900;
        if self.age > 200 && self.age.is_multiple_of(25) && self.mush.len() < max_mush {
            for _ in 0..12 {
                let Some(c) = self.random_cell() else {
                    break;
                };
                let (x, y) = ((c % self.w) as i32, (c / self.w) as i32);
                if y < 3
                    || x < 1
                    || x + 2 > self.w as i32
                    || self.thick[c] < 0.3
                    || self.rich[c] < 0.45
                {
                    continue;
                }
                let crowded = self.mush.iter().any(|m| {
                    let (mx, my) = ((m.cell % self.w) as i32, (m.cell / self.w) as i32);
                    (mx - x).abs() < 9 && (my - y).abs() < 5
                });
                if !crowded {
                    let life = 380 + self.rng.gen_index(260) as u16;
                    let tint = self.rng.gen_f64() as f32;
                    self.mush.push(Mush {
                        cell: c,
                        age: 0,
                        life,
                        tint,
                    });
                    break;
                }
            }
        }
        for f in self.flashes.iter_mut() {
            f.ttl = f.ttl.saturating_sub(1);
        }
        self.flashes.retain(|f| f.ttl > 0);
        for g in self.ghost.iter_mut() {
            *g = g.saturating_sub(1);
        }
    }

    /// Older well-fed cords occasionally sprout fresh lateral tips.
    fn resprout(&mut self) {
        if self.tips.len() >= self.max_tips / 3 || self.rng.gen_f64() > 0.08 {
            return;
        }
        let Some(c) = self.random_cell() else {
            return;
        };
        let (x, y) = ((c % self.w) as f32 + 0.5, (c / self.w) as f32 + 0.5);
        let mut best = (0.0f32, 0.0f32);
        for k in 0..8 {
            let a = k as f32 * TAU / 8.0;
            let v = self.nutrient_at(x + a.cos() * 4.0, y + a.sin() * 2.0);
            if v > best.0 {
                best = (v, a);
            }
        }
        if best.0 > 0.25 {
            self.spawn_tip(c, best.1, self.owner[c], 0.6);
        }
    }

    fn step(&mut self) {
        self.step = self.step.wrapping_add(1);
        self.event_ttl = self.event_ttl.saturating_sub(1);
        if self.senesce > 0 {
            self.senesce += 1;
            for g in self.ghost.iter_mut() {
                *g = g.saturating_sub(1);
            }
            for f in self.flashes.iter_mut() {
                f.ttl = f.ttl.saturating_sub(1);
            }
            self.flashes.retain(|f| f.ttl > 0);
            if self.senesce >= SENESCE_STEPS {
                self.reset_colony();
            }
            return;
        }
        self.age = self.age.wrapping_add(1);
        self.step_tips();
        self.absorb_food();
        if self.step.is_multiple_of(FLUX_EVERY) {
            self.route_flux();
        }
        self.resprout();
        self.step_extras();
        if self.tips.is_empty() {
            self.quiet += 1;
        } else {
            self.quiet = 0;
        }
        let area = self.w * self.h;
        let saturated = self.occupied * 100 > area * 40;
        let exhausted = self.food < self.food0 * 0.35 || self.quiet > 160;
        if saturated || exhausted || self.age > COLONY_MAX_STEPS {
            self.senesce = 1;
            self.tips.clear();
            self.pulses.clear();
            self.event = if saturated {
                "dish saturated · colony senesces".to_string()
            } else {
                "nutrients spent · colony senesces".to_string()
            };
            self.event_ttl = EVENT_STEPS;
        }
    }

    fn fade(&self) -> f64 {
        if self.senesce == 0 {
            1.0
        } else {
            1.0 - (self.senesce as f64 / SENESCE_STEPS as f64).min(1.0)
        }
    }
}

fn eat(n: &mut f32) -> f32 {
    let t = *n * 0.0012;
    *n -= t;
    t
}

struct MyceliumAnim {
    pal: Pal,
    soil_lut: Vec<Rgb>,
    hypha_lut: Vec<Rgb>,
    sim: Option<Sim>,
    cols: usize,
    rows: usize,
    /// Field origin and size on screen, plus header/status rows.
    fx: i32,
    fy: i32,
    title: bool,
    status: bool,
}

impl MyceliumAnim {
    fn new(name: &str) -> Self {
        let pal = palette(name);
        let soil_lut = build_oklab_lut(&pal.soil, 32);
        let hypha_lut = build_oklab_lut(&pal.hypha, 48);
        Self {
            pal,
            soil_lut,
            hypha_lut,
            sim: None,
            cols: 0,
            rows: 0,
            fx: 0,
            fy: 0,
            title: false,
            status: false,
        }
    }

    fn draw_soil(&self, surf: &mut Surface, sim: &Sim) {
        let n = self.soil_lut.len();
        for y in 0..sim.h {
            for x in 0..sim.w {
                let i = y * sim.w + x;
                if sim.occ[i] {
                    continue;
                }
                let (sx, sy) = (self.fx + x as i32, self.fy + y as i32);
                if sim.ghost[i] > 0 {
                    let f = sim.ghost[i] as f64 / 60.0;
                    let fg = lerp_rgb(self.soil_lut[n / 3], self.hypha_lut[10], f);
                    surf.set_glyph(sx, sy, '·', Some(fg), ATTR_DIM);
                    continue;
                }
                let v = sim.nutrient[i] as f64;
                let grain = hash2d(x as i32, y as i32, 71);
                let v = v + (grain - 0.5) * 0.22;
                let k = ((v.clamp(0.0, 1.0) * (n - 1) as f64) as usize).min(n - 1);
                let (g, attrs) = if v > 0.78 {
                    ('▒', ATTR_NORMAL)
                } else if v > 0.5 {
                    ('░', ATTR_NORMAL)
                } else if v > 0.24 {
                    ('░', ATTR_DIM)
                } else if grain > 0.93 {
                    ('·', ATTR_DIM)
                } else {
                    continue;
                };
                surf.set_glyph(sx, sy, g, Some(self.soil_lut[k]), attrs);
            }
        }
    }

    fn draw_network(&self, surf: &mut Surface, sim: &Sim, fade: f64) {
        let n = self.hypha_lut.len();
        for &(i, b) in &sim.order {
            if !sim.valid((i, b)) {
                continue;
            }
            let i = i as usize;
            let (x, y) = ((i % sim.w) as i32, (i / sim.w) as i32);
            let th = sim.thick[i] as f64;
            let m = (sim.links[i] & 15) as usize;
            let g = if th > 0.42 { HEAVY[m] } else { LIGHT[m] };
            let age = sim.age.saturating_sub(sim.born[i]) as f64;
            let fresh = (1.0 - age / 36.0).max(0.0);
            let k = (((0.18 + 0.82 * th) * (n - 1) as f64) as usize).min(n - 1);
            let mut fg = lerp_rgb(self.hypha_lut[k], self.pal.tip, fresh * 0.7);
            let attrs = if th > 0.6 || fresh > 0.6 {
                ATTR_BOLD
            } else if th > 0.14 || fresh > 0.0 {
                ATTR_NORMAL
            } else {
                ATTR_DIM
            };
            fg = scale_rgb(fg, 0.25 + 0.75 * fade);
            surf.set_glyph(self.fx + x, self.fy + y, g, Some(fg), attrs);
        }
        for &r in &sim.roots {
            if sim.occ[r] {
                let (x, y) = ((r % sim.w) as i32, (r / sim.w) as i32);
                let fg = scale_rgb(self.pal.tip, 0.3 + 0.7 * fade);
                surf.set_glyph(self.fx + x, self.fy + y, '◉', Some(fg), ATTR_BOLD);
            }
        }
    }

    fn draw_mushrooms(&self, surf: &mut Surface, sim: &Sim, fade: f64) {
        let pal = &self.pal;
        for m in &sim.mush {
            let (x, y) = (
                self.fx + (m.cell % sim.w) as i32,
                self.fy + (m.cell / sim.w) as i32,
            );
            let left = m.life.saturating_sub(m.age) as f64;
            let wilt = (left / 70.0).min(1.0) * fade;
            let cap = scale_rgb(
                lerp_rgb(pal.cap, pal.flash, m.tint as f64 * 0.3),
                0.35 + 0.65 * wilt,
            );
            let stem = scale_rgb(pal.stem, 0.35 + 0.65 * wilt);
            let cap_attr = if wilt > 0.6 { ATTR_BOLD } else { ATTR_DIM };
            match m.age {
                0..=24 => surf.set_glyph(x, y - 1, '╻', Some(stem), ATTR_NORMAL),
                25..=54 => {
                    surf.set_glyph(x, y - 1, '┃', Some(stem), ATTR_NORMAL);
                    surf.set_glyph(x, y - 2, '▄', Some(cap), cap_attr);
                }
                _ => {
                    surf.set_glyph(x, y - 1, '┃', Some(stem), ATTR_NORMAL);
                    if wilt < 0.35 {
                        surf.set_glyph(x - 1, y - 2, '▗', Some(cap), cap_attr);
                        surf.set_glyph(x, y - 2, '▄', Some(cap), cap_attr);
                        surf.set_glyph(x + 1, y - 2, '▖', Some(cap), cap_attr);
                    } else {
                        surf.set_glyph(x - 1, y - 2, '▟', Some(cap), cap_attr);
                        surf.set_glyph(x, y - 2, '█', Some(cap), cap_attr);
                        surf.set_glyph(x + 1, y - 2, '▙', Some(cap), cap_attr);
                        // Spores drifting off the cap.
                        let spore = lerp_rgb(cap, pal.stem, 0.5);
                        for k in 0..3 {
                            let ph = (m.age as f64 * 0.06 + k as f64 * 2.1) % 6.0;
                            let sx = x
                                + ((ph * 0.9 + k as f64 + m.tint as f64 * 5.0).sin() * 2.5).round()
                                    as i32;
                            let sy = y - 3 - ph as i32;
                            let g = if ph < 3.0 { '·' } else { '˙' };
                            if sy >= self.fy {
                                surf.set_glyph(sx, sy, g, Some(spore), ATTR_DIM);
                            }
                        }
                    }
                }
            }
        }
    }

    fn draw_live(&self, surf: &mut Surface, sim: &Sim, alpha: f32) {
        let pal = &self.pal;
        for p in &sim.pulses {
            let (x, y) = ((p.cell % sim.w) as i32, (p.cell / sim.w) as i32);
            surf.set_glyph(self.fx + x, self.fy + y, '•', Some(pal.pulse), ATTR_BOLD);
        }
        for t in &sim.tips {
            let x = (t.px + (t.x - t.px) * alpha).floor() as i32;
            let y = (t.py + (t.y - t.py) * alpha).floor() as i32;
            surf.set_glyph(self.fx + x, self.fy + y, '∙', Some(pal.tip), ATTR_BOLD);
        }
    }

    fn draw_flashes(&self, surf: &mut Surface, sim: &Sim) {
        let pal = &self.pal;
        const BURST: [char; 4] = ['·', '✧', '✦', '✺'];
        for f in &sim.flashes {
            let (x, y) = (
                self.fx + (f.cell % sim.w) as i32,
                self.fy + (f.cell / sim.w) as i32,
            );
            let k = (f.ttl as usize * BURST.len() / (FLASH_STEPS as usize + 1)).min(3);
            let fg = lerp_rgb(pal.hypha[1], pal.flash, f.ttl as f64 / FLASH_STEPS as f64);
            surf.set_glyph(x, y, BURST[k], Some(fg), ATTR_BOLD);
            if f.ttl > FLASH_STEPS / 2 {
                let ring = scale_rgb(pal.flash, 0.6);
                surf.set_glyph(x - 1, y, '·', Some(ring), ATTR_NORMAL);
                surf.set_glyph(x + 1, y, '·', Some(ring), ATTR_NORMAL);
            }
        }
    }

    fn draw_hud(&self, surf: &mut Surface, sim: &Sim) {
        let pal = &self.pal;
        let cols = self.cols as i32;
        if self.title {
            let name = if cols >= 64 {
                " MYCELIUM · hyphal anastomosis"
            } else {
                " MYCELIUM"
            };
            surf.draw_text(0, 0, name, Some(pal.text), None, ATTR_BOLD);
            let right = if sim.event_ttl > 0 {
                format!("{} ", sim.event)
            } else {
                format!("colony {} ", sim.colony)
            };
            let x = cols - right.chars().count() as i32;
            if x > name.chars().count() as i32 + 1 {
                let attrs = if sim.event_ttl > 0 {
                    ATTR_BOLD
                } else {
                    ATTR_DIM
                };
                let fg = if sim.event_ttl > 0 {
                    pal.flash
                } else {
                    pal.text
                };
                surf.draw_text(x, 0, &right, Some(fg), None, attrs);
            }
        }
        if self.status {
            let y = self.rows as i32 - 1;
            let food = (sim.food / sim.food0 * 100.0).round() as i32;
            let items: [(String, Rgb); 5] = [
                (format!(" ∙ tips {}", sim.tips.len()), pal.tip),
                (format!("   ─ hyphae {}", sim.occupied), pal.hypha[1]),
                (format!("   ✦ fusions {}", sim.fusions), pal.flash),
                (format!("   ▟█▙ fruiting {}", sim.mush.len()), pal.cap),
                (format!("   ░ nutrients {food}%"), pal.soil[2]),
            ];
            let mut x = 0;
            for (s, c) in &items {
                let len = s.chars().count() as i32;
                if x + len > cols {
                    break;
                }
                surf.draw_text(x, y, s, Some(*c), None, ATTR_NORMAL);
                x += len;
            }
        }
    }
}

impl Animation for MyceliumAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 8 || surf.rows < 4 {
            return;
        }
        if surf.cols != self.cols || surf.rows != self.rows {
            self.cols = surf.cols;
            self.rows = surf.rows;
            self.title = self.rows >= 10;
            self.status = self.rows >= 8;
            self.fx = 0;
            self.fy = i32::from(self.title);
            self.sim = None;
        }
        let fw = self.cols;
        let fh = self.rows - usize::from(self.title) - usize::from(self.status);
        let target = sim_target(t, SIM_RATE, WARMUP);
        let stale = match &self.sim {
            Some(s) => target < s.step || target - s.step > CATCHUP_CAP,
            None => true,
        };
        if stale {
            self.sim = Some(Sim::new(fw, fh, target.saturating_sub(WARMUP)));
        }
        let Some(mut sim) = self.sim.take() else {
            return;
        };
        let owed = target - sim.step;
        run_budgeted(owed, || sim.step());
        let alpha = if sim.step == target && t.is_finite() && t > 0.0 {
            (t * SIM_RATE).fract() as f32
        } else {
            1.0
        };
        let fade = sim.fade();
        self.draw_soil(surf, &sim);
        self.draw_network(surf, &sim, fade);
        self.draw_live(surf, &sim, alpha);
        self.draw_mushrooms(surf, &sim, fade);
        self.draw_flashes(surf, &sim);
        self.draw_hud(surf, &sim);
        self.sim = Some(sim);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(MyceliumAnim::new(palette)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_stay_symmetric() {
        let mut sim = Sim::new(70, 22, 0);
        for _ in 0..3000 {
            sim.step();
        }
        for y in 0..sim.h {
            for x in 0..sim.w {
                let i = y * sim.w + x;
                for (d, &(dx, dy)) in DIRS.iter().enumerate() {
                    if sim.links[i] & (1 << d) != 0 {
                        let n = (y as i32 + dy) as usize * sim.w + (x as i32 + dx) as usize;
                        assert!(sim.links[n] & (1 << ((d + 2) % 4)) != 0);
                    }
                }
            }
        }
        assert!(sim.colony >= 1);
    }
}
