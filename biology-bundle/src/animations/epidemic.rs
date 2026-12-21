//! Spatial SIR contagion: agents wander through walled towns linked by narrow gates.
//! Susceptible `·` agents catch the infection (`!`, pulsing) by proximity with a per-contact
//! probability derived from the outbreak's R0, recover into `+` and slowly lose immunity.
//! One town at a time runs a vaccination drive (`◇`), a herd-immunity firewall the
//! contagion cannot cross. A monitor panel stacks S/I/R/V over time and tracks R0, Rt and
//! the day count. Each outbreak seeds, peaks and burns out, and the next one starts with a
//! new R0 once immunity wanes.

use std::f32::consts::{PI, TAU};

use anim_core::{
    hash2d, lerp_rgb, scale_rgb, tick, AirflowOpts, AnimError, Animation, AnimationMeta, BoxStyle,
    Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
};

use super::util::{resync_seed, run_budgeted, sim_target, SeededRng};

pub const META: AnimationMeta = AnimationMeta {
    slug: "epidemic",
    title: "Epidemic SIR Contagion",
    description: "Agents drift through walled towns linked by narrow gates while pulsing infections flare from contact to contact, burn out into recovered crosses and stall against a vaccinated herd-immunity town, all charted live as stacked S/I/R/V bands with R0, Rt and the day count.",
    modality: "ANSI Agents + Box Drawing + Stacked Block Chart",
    bundle: "biology",
    palettes: &["clinical", "thermal", "biohazard"],
    palette_swatches: &[
        [(255, 72, 72), (96, 220, 140), (110, 200, 255)],
        [(255, 170, 40), (60, 200, 200), (180, 140, 255)],
        [(210, 255, 40), (190, 110, 255), (80, 220, 255)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

/// Simulation steps per second.
const SIM_RATE: f64 = 15.0;
const STEPS_PER_DAY: u64 = 5;
/// Max catch-up steps per frame before resyncing.
const CATCHUP_CAP: u64 = 240;
/// History sample interval (steps) and ring length.
const HIST_EVERY: u64 = 6;
const HIST_LEN: usize = 512;
/// Agents per walkable cell.
const DENSITY: f64 = 0.22;
const MAX_AGENTS: usize = 2600;
/// Contact radius in visual units (rows count double).
const CONTACT_R: f32 = 1.7;
const INFECT_STEPS: (u16, u16) = (50, 90);
const IMMUNE_STEPS: (u16, u16) = (520, 900);
/// A wave older than this triggers distancing measures that drive Rt down.
const WAVE_FATIGUE: u32 = 520;
const QUIET_STEPS: u32 = 40;
const EVENT_STEPS: u16 = 80;
const FLASH_STEPS: u8 = 7;
const SEED: u64 = 0x5EED_0FE9_1DE4_1C5A;

#[derive(Clone, Copy, PartialEq, Eq)]
enum St {
    S,
    I,
    R,
    V,
}

struct Pal {
    s: Rgb,
    i: Rgb,
    r: Rgb,
    v: Rgb,
    wall: Rgb,
    text: Rgb,
    hot: Rgb,
}

fn palette(name: &str) -> Pal {
    match name {
        "thermal" => Pal {
            s: (124, 104, 168),
            i: (255, 170, 40),
            r: (60, 206, 200),
            v: (186, 146, 255),
            wall: (104, 84, 124),
            text: (232, 212, 194),
            hot: (255, 246, 196),
        },
        "biohazard" => Pal {
            s: (128, 148, 96),
            i: (214, 255, 44),
            r: (190, 112, 255),
            v: (82, 222, 255),
            wall: (92, 104, 72),
            text: (212, 224, 182),
            hot: (250, 255, 200),
        },
        _ => Pal {
            s: (126, 152, 184),
            i: (255, 72, 72),
            r: (96, 220, 140),
            v: (110, 200, 255),
            wall: (96, 106, 122),
            text: (204, 214, 228),
            hot: (255, 228, 228),
        },
    }
}

#[derive(Clone, Copy)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

/// Town interior (inclusive bounds).
#[derive(Clone, Copy)]
struct Town {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

impl Town {
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x0 && x <= self.x1 && y >= self.y0 && y <= self.y1
    }

    fn center(&self) -> (f32, f32) {
        (
            (self.x0 + self.x1 + 1) as f32 * 0.5,
            (self.y0 + self.y1 + 1) as f32 * 0.5,
        )
    }

    fn near(&self, x: i32, y: i32) -> bool {
        x >= self.x0 - 1 && x <= self.x1 + 1 && y >= self.y0 - 1 && y <= self.y1 + 1
    }
}

#[derive(Clone, Copy)]
struct Gate {
    a: usize,
    b: usize,
    x: f32,
    y: f32,
}

struct Layout {
    cols: i32,
    rows: i32,
    title: bool,
    panel: Option<Rect>,
    status_row: Option<i32>,
    open: Vec<bool>,
    walls: Vec<(i32, i32, char)>,
    towns: Vec<Town>,
    gates: Vec<Gate>,
    open_cells: Vec<(i32, i32)>,
}

impl Layout {
    fn is_open(&self, x: f32, y: f32) -> bool {
        if !(x >= 0.0 && y >= 0.0) {
            return false;
        }
        let (cx, cy) = (x as i32, y as i32);
        cx < self.cols && cy < self.rows && self.open[(cy * self.cols + cx) as usize]
    }

    fn town_of(&self, x: f32, y: f32) -> Option<usize> {
        let (cx, cy) = (x.floor() as i32, y.floor() as i32);
        self.towns.iter().position(|t| t.contains(cx, cy))
    }
}

/// First cell of a gate of length `len` inside `[lo, hi]`, kept off the corners when possible.
fn gate_start(lo: i32, hi: i32, len: i32, h: f64) -> i32 {
    let (a, b) = if hi - lo + 1 >= len + 2 {
        (lo + 1, hi - len)
    } else {
        (lo, hi - len + 1)
    };
    let b = b.max(a);
    a + ((h * (b - a + 1) as f64) as i32).min(b - a)
}

fn build_layout(cols: i32, rows: i32) -> Layout {
    let title = rows >= 12;
    let top = i32::from(title);
    let (field, panel, status_row) = if cols >= 96 && rows >= 16 {
        let pw = ((cols as f64 * 0.27) as i32).clamp(28, 42);
        (
            Rect {
                x: 0,
                y: top,
                w: cols - pw,
                h: rows - top,
            },
            Some(Rect {
                x: cols - pw,
                y: top,
                w: pw,
                h: rows - top,
            }),
            None,
        )
    } else if rows >= 22 && cols >= 40 {
        let ph = 8;
        (
            Rect {
                x: 0,
                y: top,
                w: cols,
                h: rows - top - ph,
            },
            Some(Rect {
                x: 0,
                y: rows - ph,
                w: cols,
                h: ph,
            }),
            None,
        )
    } else {
        let status = rows >= 8;
        (
            Rect {
                x: 0,
                y: top,
                w: cols,
                h: rows - top - i32::from(status),
            },
            None,
            status.then_some(rows - 1),
        )
    };

    let n = (cols.max(0) * rows.max(0)) as usize;
    let mut wall = vec![false; n];
    let mut open = vec![false; n];
    let idx = |x: i32, y: i32| (y * cols + x) as usize;
    let inside = |x: i32, y: i32| x >= 0 && y >= 0 && x < cols && y < rows;
    let (fx0, fy0, fx1, fy1) = (
        field.x,
        field.y,
        field.x + field.w - 1,
        field.y + field.h - 1,
    );
    let mut towns = Vec::new();
    let mut gates = Vec::new();
    if field.w >= 6 && field.h >= 4 {
        for y in fy0..=fy1 {
            for x in fx0..=fx1 {
                if inside(x, y) {
                    let border = x == fx0 || x == fx1 || y == fy0 || y == fy1;
                    wall[idx(x, y)] = border;
                    open[idx(x, y)] = !border;
                }
            }
        }
        let ncx: i32 = if field.w >= 64 {
            3
        } else if field.w >= 26 {
            2
        } else {
            1
        };
        let ncy: i32 = if field.h >= 18 { 2 } else { 1 };
        let xs: Vec<i32> = (0..=ncx).map(|k| fx0 + k * (field.w - 1) / ncx).collect();
        let ys: Vec<i32> = (0..=ncy).map(|k| fy0 + k * (field.h - 1) / ncy).collect();
        for &x in &xs[1..xs.len() - 1] {
            for y in fy0..=fy1 {
                if inside(x, y) {
                    wall[idx(x, y)] = true;
                    open[idx(x, y)] = false;
                }
            }
        }
        for &y in &ys[1..ys.len() - 1] {
            for x in fx0..=fx1 {
                if inside(x, y) {
                    wall[idx(x, y)] = true;
                    open[idx(x, y)] = false;
                }
            }
        }
        for j in 0..ncy as usize {
            for i in 0..ncx as usize {
                towns.push(Town {
                    x0: xs[i] + 1,
                    y0: ys[j] + 1,
                    x1: xs[i + 1] - 1,
                    y1: ys[j + 1] - 1,
                });
            }
        }
        let salt = cols * 131 + rows * 7;
        let mut cut = |x: i32, y: i32| {
            if inside(x, y) {
                wall[idx(x, y)] = false;
                open[idx(x, y)] = true;
            }
        };
        // Gates through vertical walls.
        for j in 0..ncy as usize {
            for (i, &wx) in xs.iter().enumerate().take(ncx as usize).skip(1) {
                let (y0, y1) = (ys[j] + 1, ys[j + 1] - 1);
                let span = y1 - y0 + 1;
                let gl = if span >= 7 { 2 } else { 1 };
                let gy = gate_start(y0, y1, gl, hash2d(i as i32, j as i32, salt));
                for k in 0..gl {
                    cut(wx, gy + k);
                }
                gates.push(Gate {
                    a: j * ncx as usize + i - 1,
                    b: j * ncx as usize + i,
                    x: wx as f32 + 0.5,
                    y: gy as f32 + gl as f32 * 0.5,
                });
            }
        }
        // Gates through horizontal walls.
        for (j, &wy) in ys.iter().enumerate().take(ncy as usize).skip(1) {
            for i in 0..ncx as usize {
                let (x0, x1) = (xs[i] + 1, xs[i + 1] - 1);
                let span = x1 - x0 + 1;
                let gw = if span >= 14 { 4 } else { 2 };
                let skip = (span / 2).min(14);
                let gx = gate_start(x0 + skip, x1, gw, hash2d(i as i32, j as i32, salt + 1));
                for k in 0..gw {
                    cut(gx + k, wy);
                }
                gates.push(Gate {
                    a: (j - 1) * ncx as usize + i,
                    b: j * ncx as usize + i,
                    x: gx as f32 + gw as f32 * 0.5,
                    y: wy as f32 + 0.5,
                });
            }
        }
    }
    // Auto-tile walls.
    let is_wall = |x: i32, y: i32| inside(x, y) && wall[idx(x, y)];
    const TILES: [char; 16] = [
        '·', '╹', '╺', '╰', '╻', '│', '╭', '├', '╸', '╯', '─', '┴', '╮', '┤', '┬', '┼',
    ];
    let mut walls = Vec::new();
    let mut open_cells = Vec::new();
    for y in 0..rows {
        for x in 0..cols {
            if is_wall(x, y) {
                let m = usize::from(is_wall(x, y - 1))
                    | usize::from(is_wall(x + 1, y)) << 1
                    | usize::from(is_wall(x, y + 1)) << 2
                    | usize::from(is_wall(x - 1, y)) << 3;
                walls.push((x, y, TILES[m]));
            } else if open[idx(x, y)] {
                open_cells.push((x, y));
            }
        }
    }
    Layout {
        cols,
        rows,
        title,
        panel,
        status_row,
        open,
        walls,
        towns,
        gates,
        open_cells,
    }
}

#[derive(Clone, Copy)]
struct Agent {
    x: f32,
    y: f32,
    px: f32,
    py: f32,
    hd: f32,
    speed: f32,
    st: St,
    timer: u16,
    flash: u8,
    /// While travelling: gate index, destination town and leg (0 = to gate, 1 = onward).
    travel: Option<(usize, usize, u8)>,
    trip: u16,
    town: usize,
    phase: u8,
}

struct Sim {
    rng: SeededRng,
    step: u64,
    agents: Vec<Agent>,
    head: Vec<i32>,
    next: Vec<i32>,
    r0: f32,
    p_inf: f32,
    contacts: f32,
    firewall: Option<usize>,
    outbreak: u32,
    quiet: u32,
    counts: [u32; 4],
    peak: u32,
    wave_age: u32,
    /// Smoothed incidence and recovery rates (per step) for the live Rt estimate.
    inc_ema: f32,
    rec_ema: f32,
    new_inc: u32,
    new_rec: u32,
    hist: Vec<[u16; 4]>,
    hist_head: usize,
    hist_len: usize,
    event: String,
    event_ttl: u16,
}

fn st_index(s: St) -> usize {
    match s {
        St::S => 0,
        St::I => 1,
        St::R => 2,
        St::V => 3,
    }
}

impl Sim {
    fn new(lay: &Layout, start: u64) -> Self {
        let seed = resync_seed(SEED, lay.cols as usize, lay.rows as usize, start);
        let mut rng = SeededRng::from_seed(seed);
        let n = ((lay.open_cells.len() as f64 * DENSITY) as usize).min(MAX_AGENTS);
        let mut agents = Vec::with_capacity(n);
        for k in 0..n {
            let (cx, cy) = lay.open_cells[rng.gen_index(lay.open_cells.len())];
            let x = cx as f32 + 0.2 + 0.6 * rng.gen_f64() as f32;
            let y = cy as f32 + 0.2 + 0.6 * rng.gen_f64() as f32;
            agents.push(Agent {
                x,
                y,
                px: x,
                py: y,
                hd: rng.gen_f64() as f32 * TAU,
                speed: 0.16 + 0.16 * rng.gen_f64() as f32,
                st: St::S,
                timer: 0,
                flash: 0,
                travel: None,
                trip: 0,
                town: lay.town_of(x, y).unwrap_or(0),
                phase: (k % 251) as u8,
            });
        }
        let ellipse = PI * CONTACT_R * CONTACT_R * 0.5;
        let mut sim = Self {
            rng,
            step: start,
            agents,
            head: vec![-1; (lay.cols.max(0) * lay.rows.max(0)) as usize],
            next: vec![-1; n],
            r0: 2.5,
            p_inf: 0.05,
            contacts: (DENSITY as f32 * ellipse).max(0.05),
            firewall: None,
            outbreak: 0,
            quiet: 0,
            counts: [n as u32, 0, 0, 0],
            peak: 0,
            wave_age: 0,
            inc_ema: 0.0,
            rec_ema: 0.0,
            new_inc: 0,
            new_rec: 0,
            hist: vec![[0; 4]; HIST_LEN],
            hist_head: 0,
            hist_len: 0,
            event: String::new(),
            event_ttl: 0,
        };
        // Some immunity left over from an earlier wave keeps the first frame varied.
        for a in sim.agents.iter_mut() {
            if sim.rng.gen_f64() < 0.12 {
                a.st = St::R;
                a.timer = IMMUNE_STEPS.0 / 2 + sim.rng.gen_index(IMMUNE_STEPS.0 as usize) as u16;
            }
        }
        if lay.towns.len() >= 2 {
            let fw = sim.rng.gen_index(lay.towns.len());
            sim.vaccinate(fw);
        }
        sim.seed_outbreak(lay);
        sim.recount();
        sim
    }

    fn vaccinate(&mut self, town: usize) {
        if let Some(old) = self.firewall {
            for a in self.agents.iter_mut() {
                if a.st == St::V && a.town == old {
                    a.st = St::S;
                }
            }
        }
        self.firewall = Some(town);
        for a in self.agents.iter_mut() {
            if a.town == town && a.st == St::S && self.rng.gen_f64() < 0.86 {
                a.st = St::V;
            }
        }
    }

    fn infect(&mut self, k: usize) {
        let lo = INFECT_STEPS.0 as usize;
        let span = (INFECT_STEPS.1 - INFECT_STEPS.0) as usize;
        let a = &mut self.agents[k];
        a.st = St::I;
        a.timer = (lo + self.rng.gen_index(span)) as u16;
        a.flash = FLASH_STEPS;
        self.new_inc += 1;
    }

    fn seed_outbreak(&mut self, lay: &Layout) {
        if self.agents.is_empty() {
            return;
        }
        let nt = lay.towns.len().max(1);
        if nt >= 2 && self.outbreak > 0 && self.rng.gen_f64() < 0.5 {
            let mut fw = self.rng.gen_index(nt);
            if Some(fw) == self.firewall {
                fw = (fw + 1) % nt;
            }
            self.vaccinate(fw);
        }
        let mut town = self.rng.gen_index(nt);
        if Some(town) == self.firewall {
            town = (town + 1 + self.rng.gen_index(nt - 1)) % nt;
        }
        let mut seeded = 0;
        for _ in 0..400 {
            let k = self.rng.gen_index(self.agents.len());
            let a = self.agents[k];
            if a.st == St::S && (nt < 2 || a.town == town) {
                self.infect(k);
                seeded += 1;
                if seeded >= if self.outbreak == 0 { 5 } else { 3 } {
                    break;
                }
            }
        }
        if seeded == 0 {
            return;
        }
        self.outbreak += 1;
        self.peak = 0;
        self.wave_age = 0;
        self.inc_ema = 0.0;
        self.rec_ema = 0.0;
        self.r0 = if self.outbreak == 1 {
            3.2 + self.rng.gen_f64() as f32
        } else {
            1.6 + 2.8 * self.rng.gen_f64() as f32
        };
        let dur = (INFECT_STEPS.0 + INFECT_STEPS.1) as f32 * 0.5;
        self.p_inf = (self.r0 * 1.8 / (self.contacts * dur)).min(0.8);
        let name = (b'A' + (town % 26) as u8) as char;
        self.event = format!(
            "outbreak #{} seeded in town {name} · R0 {:.1}",
            self.outbreak, self.r0
        );
        if nt < 2 {
            self.event = format!("outbreak #{} · R0 {:.1}", self.outbreak, self.r0);
        }
        self.event_ttl = EVENT_STEPS;
    }

    fn recount(&mut self) {
        let mut c = [0u32; 4];
        for a in &self.agents {
            c[st_index(a.st)] += 1;
        }
        self.counts = c;
    }

    fn sample(&self, age: usize) -> Option<[u16; 4]> {
        (age < self.hist_len).then(|| self.hist[(self.hist_head + HIST_LEN - 1 - age) % HIST_LEN])
    }

    fn move_agents(&mut self, lay: &Layout) {
        let rng = &mut self.rng;
        for a in self.agents.iter_mut() {
            a.px = a.x;
            a.py = a.y;
            let noise = (rng.gen_f64() as f32 - 0.5) * 0.9;
            match a.travel {
                Some((g, dest, leg)) => {
                    let gate = lay.gates[g];
                    let (tx, ty) = if leg == 0 {
                        (gate.x, gate.y)
                    } else {
                        lay.towns[dest].center()
                    };
                    a.trip = a.trip.saturating_add(1);
                    let (dx, dy) = (tx - a.x, (ty - a.y) * 2.0);
                    let want = dy.atan2(dx);
                    let mut diff = (want - a.hd).rem_euclid(TAU);
                    if diff > PI {
                        diff -= TAU;
                    }
                    a.hd += diff * 0.35 + noise * 0.3;
                    let dist = (dx * dx + dy * dy).sqrt();
                    if leg == 0 && dist < 1.2 {
                        a.travel = Some((g, dest, 1));
                    } else if (leg == 1 && dist < 4.0) || a.trip > 400 {
                        a.travel = None;
                    }
                }
                None => a.hd += noise,
            }
            a.hd = a.hd.rem_euclid(TAU);
            let mut vx = a.hd.cos() * a.speed;
            let mut vy = a.hd.sin() * a.speed * 0.5;
            if !lay.is_open(a.x + vx, a.y) {
                vx = -vx;
            }
            if !lay.is_open(a.x, a.y + vy) {
                vy = -vy;
            }
            if lay.is_open(a.x + vx, a.y + vy) {
                a.x += vx;
                a.y += vy;
                a.hd = (vy * 2.0).atan2(vx);
            } else {
                a.hd += PI;
            }
            if let Some(t) = lay.town_of(a.x, a.y) {
                a.town = t;
            }
        }
    }

    fn spread(&mut self, lay: &Layout) {
        let cols = lay.cols;
        self.head.fill(-1);
        for (k, a) in self.agents.iter().enumerate() {
            let (cx, cy) = (a.x as i32, a.y as i32);
            if cx >= 0 && cy >= 0 && cx < cols && cy < lay.rows {
                let c = (cy * cols + cx) as usize;
                self.next[k] = self.head[c];
                self.head[c] = k as i32;
            }
        }
        let r2 = CONTACT_R * CONTACT_R;
        for k in 0..self.agents.len() {
            let a = self.agents[k];
            if a.st != St::I || a.flash == FLASH_STEPS {
                continue;
            }
            let (cx, cy) = (a.x as i32, a.y as i32);
            for y in cy - 1..=cy + 1 {
                for x in cx - 2..=cx + 2 {
                    if x < 0 || y < 0 || x >= cols || y >= lay.rows {
                        continue;
                    }
                    let mut j = self.head[(y * cols + x) as usize];
                    while j >= 0 {
                        let ju = j as usize;
                        j = self.next[ju];
                        let b = self.agents[ju];
                        if b.st != St::S {
                            continue;
                        }
                        let (dx, dy) = (b.x - a.x, (b.y - a.y) * 2.0);
                        let d2 = dx * dx + dy * dy;
                        if d2 < r2
                            && (b.town == a.town || d2 < 1.0)
                            && (self.rng.gen_f64() as f32) < self.p_inf
                        {
                            self.infect(ju);
                        }
                    }
                }
            }
        }
    }

    fn step(&mut self, lay: &Layout) {
        self.move_agents(lay);
        self.spread(lay);
        let immune_span = (IMMUNE_STEPS.1 - IMMUNE_STEPS.0) as usize;
        for k in 0..self.agents.len() {
            let a = &mut self.agents[k];
            a.flash = a.flash.saturating_sub(1);
            match a.st {
                St::I => {
                    a.timer = a.timer.saturating_sub(1);
                    if a.timer == 0 {
                        a.st = St::R;
                        a.timer = IMMUNE_STEPS.0 + self.rng.gen_index(immune_span) as u16;
                        self.new_rec += 1;
                    }
                }
                St::R => {
                    a.timer = a.timer.saturating_sub(1);
                    if a.timer == 0 {
                        a.st = St::S;
                    }
                }
                St::S => {
                    // The vaccination drive keeps immunising whoever is in its town.
                    if Some(a.town) == self.firewall && self.rng.gen_f64() < 0.02 {
                        a.st = St::V;
                    }
                }
                St::V => {}
            }
            if a.travel.is_none() && !lay.gates.is_empty() && self.rng.gen_f64() < 0.0016 {
                let here = a.town;
                let n = lay.gates.len();
                let off = self.rng.gen_index(n);
                for g in 0..n {
                    let gi = (g + off) % n;
                    let gate = lay.gates[gi];
                    if gate.a == here || gate.b == here {
                        let dest = if gate.a == here { gate.b } else { gate.a };
                        a.travel = Some((gi, dest, 0));
                        a.trip = 0;
                        break;
                    }
                }
            }
        }
        self.recount();
        self.inc_ema = self.inc_ema * 0.97 + self.new_inc as f32 * 0.03;
        self.rec_ema = self.rec_ema * 0.97 + self.new_rec as f32 * 0.03;
        self.new_inc = 0;
        self.new_rec = 0;
        self.peak = self.peak.max(self.counts[1]);
        if self.counts[1] == 0 {
            self.quiet += 1;
            if self.quiet == 12 && self.outbreak > 0 {
                self.event = format!("outbreak #{} burned out · immunity waning", self.outbreak);
                self.event_ttl = EVENT_STEPS;
            }
            if self.quiet > QUIET_STEPS {
                self.seed_outbreak(lay);
                self.quiet = 0;
            }
        } else {
            self.quiet = 0;
            self.wave_age += 1;
            if self.wave_age == WAVE_FATIGUE {
                self.event = "distancing measures · contacts fall".to_string();
                self.event_ttl = EVENT_STEPS;
            }
            if self.wave_age > WAVE_FATIGUE {
                self.p_inf *= 0.996;
            }
        }
        if self.step.is_multiple_of(HIST_EVERY) {
            let n = self.agents.len().max(1) as f32;
            let mut s = [0u16; 4];
            for (o, &c) in s.iter_mut().zip(self.counts.iter()) {
                *o = (c as f32 / n * 1000.0).round() as u16;
            }
            self.hist[self.hist_head] = s;
            self.hist_head = (self.hist_head + 1) % HIST_LEN;
            self.hist_len = (self.hist_len + 1).min(HIST_LEN);
        }
        self.event_ttl = self.event_ttl.saturating_sub(1);
        self.step = self.step.wrapping_add(1);
    }

    /// Live reproduction number: smoothed incidence over smoothed recoveries, with the
    /// outbreak's R0 as a prior while the first cases are still infectious.
    fn rt(&self) -> f32 {
        if self.counts[1] == 0 {
            return 0.0;
        }
        let prior = 0.04;
        ((self.inc_ema + prior * self.r0) / (self.rec_ema + prior)).clamp(0.0, 6.0)
    }
}

struct EpidemicAnim {
    pal: Pal,
    layout: Layout,
    sim: Option<Sim>,
    cols: usize,
    rows: usize,
}

const LEFT_EIGHTHS: [char; 8] = [' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉'];
const LOW_EIGHTHS: [char; 8] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇'];

impl EpidemicAnim {
    fn new(name: &str) -> Self {
        Self {
            pal: palette(name),
            layout: build_layout(0, 0),
            sim: None,
            cols: 0,
            rows: 0,
        }
    }

    fn state_style(&self, s: usize) -> (char, Rgb, u8, &'static str) {
        let p = &self.pal;
        match s {
            0 => ('░', scale_rgb(p.s, 0.8), ATTR_DIM, "S"),
            1 => ('█', p.i, ATTR_BOLD, "I"),
            2 => ('▓', p.r, ATTR_NORMAL, "R"),
            _ => ('▒', p.v, ATTR_NORMAL, "V"),
        }
    }

    fn draw_field(&self, surf: &mut Surface, sim: &Sim, t: f64, alpha: f32) {
        let lay = &self.layout;
        let pal = &self.pal;
        let fw_town = sim.firewall.map(|f| lay.towns[f]);
        for &(x, y, g) in &lay.walls {
            let firewall = fw_town.is_some_and(|tw| tw.near(x, y));
            let (fg, attrs) = if g == '╹' || g == '╺' || g == '╻' || g == '╸' {
                (lerp_rgb(pal.wall, pal.text, 0.5), ATTR_NORMAL)
            } else if firewall {
                (scale_rgb(pal.v, 0.75), ATTR_NORMAL)
            } else {
                (pal.wall, ATTR_DIM)
            };
            surf.set_glyph(x, y, g, Some(fg), attrs);
        }
        // Agents, drawn S → V → R → I so the infected sit on top.
        let pulse_t = tick(t, 60.0);
        for pass in [St::S, St::V, St::R, St::I] {
            for a in &sim.agents {
                if a.st != pass {
                    continue;
                }
                let x = (a.px + (a.x - a.px) * alpha).floor() as i32;
                let y = (a.py + (a.y - a.py) * alpha).floor() as i32;
                let (g, fg, attrs) = match a.st {
                    St::S => ('·', pal.s, ATTR_DIM),
                    St::V => ('◇', pal.v, ATTR_NORMAL),
                    St::R => {
                        let waning = (a.timer as f64 / 90.0).min(1.0);
                        let fg = lerp_rgb(pal.s, pal.r, 0.35 + 0.65 * waning);
                        ('+', fg, if waning < 0.5 { ATTR_DIM } else { ATTR_NORMAL })
                    }
                    St::I => {
                        if a.flash > 0 {
                            ('✶', pal.hot, ATTR_BOLD)
                        } else {
                            let ph = pulse_t.wrapping_add(a.phase as i32 * 7).rem_euclid(60);
                            let k = (ph as f64 / 60.0 * std::f64::consts::TAU).sin();
                            let fg = lerp_rgb(pal.i, pal.hot, 0.3 + 0.3 * k);
                            ('!', fg, ATTR_BOLD)
                        }
                    }
                };
                surf.set_glyph(x, y, g, Some(fg), attrs);
            }
        }
        // Town labels with live infection counts.
        let mut town_inf = [0u32; 8];
        for a in &sim.agents {
            if a.st == St::I && a.town < town_inf.len() {
                town_inf[a.town] += 1;
            }
        }
        if lay.towns.len() >= 2 {
            for (k, tw) in lay.towns.iter().enumerate() {
                let w = tw.x1 - tw.x0 + 1;
                let name = (b'A' + (k % 26) as u8) as char;
                let lx = tw.x0;
                let ly = tw.y0 - 1;
                let label = format!("╴town {name}╶");
                if w >= 12 {
                    surf.draw_text(lx + 1, ly, &label, Some(pal.text), None, ATTR_DIM);
                }
                let mut x = lx + 1 + label.chars().count() as i32;
                if Some(k) == sim.firewall && w >= 32 {
                    surf.draw_text(x, ly, "◇ herd immunity", Some(pal.v), None, ATTR_NORMAL);
                    x += 16;
                } else if Some(k) == sim.firewall && w >= 22 {
                    surf.draw_text(x, ly, "◇ immune", Some(pal.v), None, ATTR_NORMAL);
                    x += 9;
                } else if Some(k) == sim.firewall && w >= 16 {
                    surf.draw_text(x, ly, "◇", Some(pal.v), None, ATTR_BOLD);
                    x += 2;
                }
                let inf = town_inf.get(k).copied().unwrap_or(0);
                if inf > 0 && w >= 24 {
                    let s = format!("!{inf}");
                    surf.draw_text(x, ly, &s, Some(pal.i), None, ATTR_BOLD);
                }
            }
        }
    }

    fn draw_chart(&self, surf: &mut Surface, sim: &Sim, r: Rect) {
        if r.w < 2 || r.h < 1 {
            return;
        }
        let h = r.h as f64;
        for c in 0..r.w {
            let age = (r.w - 1 - c) as usize;
            let Some(s) = sim.sample(age) else {
                continue;
            };
            // Stack from the bottom: I, R, V, S.
            let order = [1usize, 2, 3, 0];
            let mut bounds = [0.0f64; 4];
            let mut acc = 0.0;
            for (k, &st) in order.iter().enumerate() {
                acc += s[st] as f64 / 1000.0;
                bounds[k] = acc * h;
            }
            let x = r.x + c;
            let fade = 0.55 + 0.45 * (c as f64 / r.w as f64);
            for row in 0..r.h {
                let mid = row as f64 + 0.5;
                let seg = bounds.iter().position(|&b| mid < b).unwrap_or(3);
                let (g, fg, attrs, _) = self.state_style(order[seg]);
                surf.set_glyph(x, r.y + r.h - 1 - row, g, Some(scale_rgb(fg, fade)), attrs);
            }
            // Small infected fractions still show as a partial block.
            let i_h = bounds[0];
            if i_h > 0.02 && i_h < 0.5 {
                let e = ((i_h * 8.0).round() as usize).clamp(1, 7);
                surf.set_glyph(
                    x,
                    r.y + r.h - 1,
                    LOW_EIGHTHS[e],
                    Some(self.pal.i),
                    ATTR_BOLD,
                );
            }
        }
    }

    fn draw_bar(&self, surf: &mut Surface, x: i32, y: i32, w: i32, st: usize, sim: &Sim) {
        let count = sim.counts[st];
        let n = sim.agents.len() as u32;
        let (_, fg, attrs, label) = self.state_style(st);
        surf.draw_text(x, y, label, Some(fg), None, ATTR_BOLD);
        let bw = (w - 8).max(1);
        let frac = count as f64 / n.max(1) as f64;
        let cells = frac * bw as f64;
        let full = cells.floor() as i32;
        for k in 0..bw {
            let (g, a) = if k < full {
                ('█', attrs)
            } else if k == full {
                (LEFT_EIGHTHS[((cells.fract() * 8.0) as usize).min(7)], attrs)
            } else {
                ('·', ATTR_DIM)
            };
            let c = if g == '·' {
                scale_rgb(self.pal.wall, 0.8)
            } else {
                fg
            };
            if g != ' ' {
                surf.set_glyph(x + 2 + k, y, g, Some(c), a);
            }
        }
        let s = format!("{count:>4}");
        surf.draw_text(
            x + 2 + bw + 1,
            y,
            &s,
            Some(self.pal.text),
            None,
            ATTR_NORMAL,
        );
    }

    fn draw_panel(&self, surf: &mut Surface, sim: &Sim, r: Rect, t: f64) {
        let pal = &self.pal;
        surf.draw_box(
            r.x,
            r.y,
            r.w,
            r.h,
            Some(pal.wall),
            None,
            ATTR_DIM,
            BoxStyle::Rounded,
            false,
        );
        surf.draw_text(
            r.x + 2,
            r.y,
            "╴outbreak monitor╶",
            Some(pal.text),
            None,
            ATTR_NORMAL,
        );
        let day = sim.step / STEPS_PER_DAY;
        let rt = sim.rt();
        let trend = if rt > 1.0 { '▲' } else { '▼' };
        let rt_col = if rt > 1.0 { pal.i } else { pal.r };
        let blink = sim.counts[1] > 0 && tick(t, 3.0) % 2 == 0;
        let ix = r.x + 2;
        let iw = r.w - 4;
        let vertical = r.h >= 16;
        if vertical {
            let mut y = r.y + 1;
            surf.draw_text(
                ix,
                y,
                &format!("day {day}"),
                Some(pal.text),
                None,
                ATTR_BOLD,
            );
            let ob = format!("wave #{}", sim.outbreak);
            surf.draw_text(
                r.x + r.w - 2 - ob.chars().count() as i32,
                y,
                &ob,
                Some(pal.text),
                None,
                ATTR_DIM,
            );
            y += 1;
            surf.draw_text(
                ix,
                y,
                &format!("R0 {:.1}", sim.r0),
                Some(pal.text),
                None,
                ATTR_NORMAL,
            );
            surf.draw_text(
                ix + 9,
                y,
                &format!("Rt {rt:.2}"),
                Some(rt_col),
                None,
                ATTR_BOLD,
            );
            surf.set_glyph(
                ix + 17,
                y,
                trend,
                Some(rt_col),
                if blink { ATTR_BOLD } else { ATTR_NORMAL },
            );
            y += 2;
            for (k, st) in [0usize, 1, 2, 3].iter().enumerate() {
                self.draw_bar(surf, ix, y + k as i32, iw, *st, sim);
            }
            y += 5;
            surf.draw_text(
                ix,
                y,
                &format!("peak {} infected", sim.peak),
                Some(pal.text),
                None,
                ATTR_DIM,
            );
            y += 2;
            let chart_h = r.y + r.h - 3 - y;
            if chart_h >= 2 {
                surf.draw_text(
                    ix,
                    y - 1,
                    "S·I·R·V over time",
                    Some(pal.text),
                    None,
                    ATTR_DIM,
                );
                self.draw_chart(
                    surf,
                    sim,
                    Rect {
                        x: ix,
                        y,
                        w: iw,
                        h: chart_h,
                    },
                );
                let ay = y + chart_h;
                for x in ix..ix + iw {
                    surf.set_glyph(x, ay, '─', Some(pal.wall), ATTR_DIM);
                }
                let span = format!("{} days", iw as u64 * HIST_EVERY / STEPS_PER_DAY);
                surf.draw_text(ix, ay, "←", Some(pal.text), None, ATTR_DIM);
                surf.draw_text(ix + 2, ay, &span, Some(pal.text), None, ATTR_DIM);
                surf.draw_text(ix + iw - 3, ay, "now", Some(pal.text), None, ATTR_DIM);
            }
            self.draw_legend(surf, ix, r.y + r.h - 2);
        } else {
            // Wide, short panel: stats on the left, chart on the right.
            let sw = 30.min(r.w - 4);
            let mut y = r.y + 1;
            let head = format!("day {day}  wave #{}", sim.outbreak);
            surf.draw_text(ix, y, &head, Some(pal.text), None, ATTR_BOLD);
            y += 1;
            surf.draw_text(
                ix,
                y,
                &format!("R0 {:.1}", sim.r0),
                Some(pal.text),
                None,
                ATTR_NORMAL,
            );
            surf.draw_text(
                ix + 9,
                y,
                &format!("Rt {rt:.2}"),
                Some(rt_col),
                None,
                ATTR_BOLD,
            );
            surf.set_glyph(
                ix + 17,
                y,
                trend,
                Some(rt_col),
                if blink { ATTR_BOLD } else { ATTR_NORMAL },
            );
            y += 1;
            for (k, st) in [0usize, 1, 2, 3].iter().enumerate() {
                if y + (k as i32) < r.y + r.h - 1 {
                    self.draw_bar(surf, ix, y + k as i32, sw - 2, *st, sim);
                }
            }
            let cx = ix + sw;
            if r.w - sw - 6 >= 8 {
                for yy in r.y + 1..r.y + r.h - 1 {
                    surf.set_glyph(cx, yy, '│', Some(pal.wall), ATTR_DIM);
                }
                self.draw_chart(
                    surf,
                    sim,
                    Rect {
                        x: cx + 2,
                        y: r.y + 1,
                        w: r.w - sw - 6,
                        h: r.h - 2,
                    },
                );
                if r.w >= 70 {
                    self.draw_legend(surf, r.x + r.w - 24, r.y + r.h - 1);
                }
            }
        }
    }

    fn draw_legend(&self, surf: &mut Surface, x: i32, y: i32) {
        let p = &self.pal;
        let items: [(char, Rgb, &str); 4] = [
            ('·', p.s, "S  "),
            ('!', p.i, "I  "),
            ('+', p.r, "R  "),
            ('◇', p.v, "V "),
        ];
        surf.set_glyph(x - 1, y, ' ', None, ATTR_NORMAL);
        let mut cx = x;
        for (g, c, l) in items {
            surf.set_glyph(cx, y, g, Some(c), ATTR_BOLD);
            surf.draw_text(cx + 1, y, l, Some(p.text), None, ATTR_DIM);
            cx += 1 + l.chars().count() as i32;
        }
    }

    fn draw_title(&self, surf: &mut Surface, sim: &Sim) {
        let pal = &self.pal;
        let cols = self.layout.cols;
        if self.layout.title {
            let name = if cols >= 70 {
                " SIR CONTAGION · spatial epidemic"
            } else {
                " SIR CONTAGION"
            };
            surf.draw_text(0, 0, name, Some(pal.text), None, ATTR_BOLD);
            let right = if sim.event_ttl > 0 {
                format!("{} ", sim.event)
            } else {
                format!("day {} ", sim.step / STEPS_PER_DAY)
            };
            let len = right.chars().count() as i32;
            let x = cols - len;
            if x > name.chars().count() as i32 + 1 {
                let fresh = sim.event_ttl > EVENT_STEPS - 12;
                let (fg, attrs) = if sim.event_ttl == 0 {
                    (pal.text, ATTR_DIM)
                } else if fresh {
                    (pal.hot, ATTR_BOLD)
                } else {
                    (pal.i, ATTR_NORMAL)
                };
                surf.draw_text(x, 0, &right, Some(fg), None, attrs);
            }
        }
        if let Some(y) = self.layout.status_row {
            let s = format!(
                " S {}  I {}  R {}  R0 {:.1}  day {}",
                sim.counts[0],
                sim.counts[1],
                sim.counts[2],
                sim.r0,
                sim.step / STEPS_PER_DAY
            );
            surf.draw_text(0, y, &s, Some(pal.text), None, ATTR_NORMAL);
            surf.draw_text(
                3,
                y,
                &sim.counts[0].to_string(),
                Some(pal.s),
                None,
                ATTR_DIM,
            );
        }
    }
}

impl Animation for EpidemicAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 12 || surf.rows < 6 {
            return;
        }
        let target = sim_target(t, SIM_RATE, 0);
        if surf.cols != self.cols || surf.rows != self.rows {
            self.cols = surf.cols;
            self.rows = surf.rows;
            self.layout = build_layout(surf.cols as i32, surf.rows as i32);
            self.sim = None;
        }
        let stale = match &self.sim {
            Some(s) => target < s.step || target - s.step > CATCHUP_CAP,
            None => true,
        };
        if stale {
            self.sim = Some(Sim::new(&self.layout, target));
        }
        let Some(mut sim) = self.sim.take() else {
            return;
        };
        let owed = target - sim.step;
        let lay = &self.layout;
        run_budgeted(owed, || sim.step(lay));
        let alpha = if sim.step == target && t.is_finite() && t > 0.0 {
            (t * SIM_RATE).fract() as f32
        } else {
            1.0
        };
        self.draw_field(surf, &sim, t, alpha);
        if let Some(p) = self.layout.panel {
            self.draw_panel(surf, &sim, p, t);
        }
        self.draw_title(surf, &sim);
        self.sim = Some(sim);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(EpidemicAnim::new(palette)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gates_open_every_wall() {
        for &(c, r) in &[(80, 24), (120, 36), (200, 60), (40, 12)] {
            let lay = build_layout(c, r);
            for g in &lay.gates {
                assert!(lay.is_open(g.x, g.y), "{c}x{r} gate at {},{}", g.x, g.y);
            }
        }
    }

    #[test]
    fn outbreaks_recur() {
        let lay = build_layout(80, 24);
        let mut sim = Sim::new(&lay, 0);
        for _ in 0..4000 {
            sim.step(&lay);
        }
        assert!(sim.outbreak >= 2);
    }
}
