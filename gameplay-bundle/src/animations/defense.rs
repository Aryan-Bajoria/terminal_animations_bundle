//! Zero-player tower defense: enemies march along a walled road from a spawn portal to a
//! fortress while blaster and laser turrets track and shoot them.
//!
//! The map (road, auto-tiled walls, forest, fortress and portal frames) is built once per
//! terminal size into a static cell layer; each frame copies it and draws the moving pieces
//! on top, interpolated between the 18 Hz simulation steps.

use std::f64::consts::{PI, TAU};

use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, scale_rgb, tick, value_noise2d, AirflowOpts, AnimCell,
    AnimError, Animation, AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
    EMPTY_CELL,
};

use super::{run_budgeted, sim_target, SeededRng};

/// Simulation steps per second.
const SIM_RATE: f64 = 18.0;
/// Max catch-up steps per frame before resyncing (H4-style).
const DEFENSE_CATCHUP_CAP: u64 = 480;
/// Steps replayed after a resync so the first creeps of the wave are on the road.
const DEFENSE_WARMUP: u64 = 60;
/// M13: creep hp stops growing at this value so the fixed turret DPS stays relevant.
const CREEP_MAX_HP: i32 = 12;
/// M13: after this many waves the campaign restarts at wave 1 (score is kept).
const WAVES_PER_CAMPAIGN: u32 = 24;

/// Turret range in cells (rows count double, matching the 1:2 cell aspect).
const TURRET_RANGE: f64 = 14.0;
const BLASTER_COOLDOWN: u8 = 7;
const LASER_COOLDOWN: u8 = 13;
const LASER_DAMAGE: i32 = 2;
const BOLT_SPEED: f64 = 2.0;
const BEAM_STEPS: u8 = 3;
const MAX_BOLTS: usize = 48;
const MAX_PARTICLES: usize = 160;
const MAX_POPUPS: usize = 12;
const POPUP_STEPS: u8 = 16;
const BANNER_STEPS: u16 = 44;

/// Neighbour offsets clockwise from east (screen y points down).
const DIRS8: [(i32, i32); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];
/// Barrel glyph for each of `DIRS8`.
const BARRELS: [char; 8] = ['━', '╲', '┃', '╱', '━', '╲', '┃', '╱'];
/// Turret housing glyph for each of `DIRS8` (the ring around the core).
const RING: [char; 8] = ['│', '╯', '─', '╰', '│', '╭', '─', '╮'];

pub const META: AnimationMeta = AnimationMeta {
    slug: "defense",
    title: "Tower Defense Micro-Loop",
    description: "Waves of scouts, grunts and brutes march down a walled road from a spawn portal to a fortress while rotating blaster and laser turrets track, shoot and burst them into sparks.",
    modality: "ANSI Character Art + Box Drawing",
    bundle: "gameplay",
    palettes: &["tactical", "ember", "cyber"],
    palette_swatches: &[
        [(98, 232, 162), (255, 198, 72), (255, 92, 108)],
        [(255, 168, 68), (112, 224, 255), (244, 86, 86)],
        [(86, 244, 255), (255, 98, 212), (178, 255, 98)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum TurretKind {
    Blaster,
    Laser,
}

#[derive(Clone, Copy)]
struct Turret {
    x: i32,
    y: i32,
    kind: TurretKind,
    cooldown: u8,
    flash: u8,
    aim: usize,
    idle: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CreepKind {
    Scout,
    Grunt,
    Brute,
}

#[derive(Clone, Copy)]
struct Creep {
    progress: f64,
    speed: f64,
    hp: i32,
    max_hp: i32,
    flash: u8,
    alive: bool,
    kind: CreepKind,
    lane: i32,
}

#[derive(Clone, Copy)]
struct Bolt {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    ttl: u8,
    active: bool,
}

#[derive(Clone, Copy)]
struct Beam {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    ttl: u8,
}

#[derive(Clone, Copy)]
struct Particle {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    ttl: u8,
    max: u8,
    color: Rgb,
}

#[derive(Clone, Copy)]
struct Popup {
    x: i32,
    y: f64,
    ttl: u8,
    value: u32,
}

/// Fortress rectangle (inclusive) and its gate row.
#[derive(Clone, Copy)]
struct Fort {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    gate_y: i32,
}

struct PaletteSpec {
    road: Rgb,
    wall: Rgb,
    turret: Rgb,
    bolt: Rgb,
    laser: Rgb,
    creep: [Rgb; 2],
    brute: Rgb,
    base: Rgb,
    grass: Rgb,
    tree: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "ember" => PaletteSpec {
            road: (112, 98, 82),
            wall: (176, 134, 84),
            turret: (112, 224, 255),
            bolt: (255, 168, 68),
            laser: (255, 236, 150),
            creep: [(244, 86, 86), (255, 186, 102)],
            brute: (206, 118, 255),
            base: (120, 246, 172),
            grass: (104, 82, 58),
            tree: (168, 104, 52),
        },
        "cyber" => PaletteSpec {
            road: (84, 96, 140),
            wall: (112, 148, 218),
            turret: (86, 244, 255),
            bolt: (178, 255, 98),
            laser: (255, 98, 212),
            creep: [(255, 98, 212), (255, 198, 246)],
            brute: (255, 172, 64),
            base: (116, 248, 214),
            grass: (58, 66, 112),
            tree: (90, 104, 196),
        },
        _ => PaletteSpec {
            road: (96, 110, 100),
            wall: (122, 156, 136),
            turret: (98, 232, 162),
            bolt: (255, 198, 72),
            laser: (126, 226, 255),
            creep: [(255, 92, 108), (255, 194, 118)],
            brute: (214, 122, 255),
            base: (118, 224, 255),
            grass: (58, 96, 66),
            tree: (52, 138, 78),
        },
    }
}

/// Index into `DIRS8` closest to the screen direction (`dx`, `dy`), with rows weighted 2:1.
fn dir8(dx: f64, dy: f64) -> usize {
    let a = (dy * 2.0).atan2(dx);
    ((a / (PI / 4.0)).round() as i64).rem_euclid(8) as usize
}

/// Line glyph for a beam heading (`dx`, `dy`) in cells.
fn beam_glyph(dx: i32, dy: i32) -> char {
    let deg = ((dy * 2) as f64)
        .atan2(dx as f64)
        .to_degrees()
        .rem_euclid(180.0);
    if !(25.0..=155.0).contains(&deg) {
        '─'
    } else if (65.0..=115.0).contains(&deg) {
        '│'
    } else if deg < 90.0 {
        '╲'
    } else {
        '╱'
    }
}

/// Wall glyph for a wall cell from which of its N/E/S/W neighbours are walls.
fn wall_glyph(n: bool, e: bool, s: bool, w: bool) -> char {
    match (n, e, s, w) {
        (false, false, false, false) => '·',
        (_, false, _, false) => '│',
        (false, _, false, _) => '─',
        (false, true, true, false) => '╭',
        (false, false, true, true) => '╮',
        (true, true, false, false) => '╰',
        (true, false, false, true) => '╯',
        (true, true, true, false) => '├',
        (true, false, true, true) => '┤',
        (false, true, true, true) => '┬',
        (true, true, false, true) => '┴',
        (true, true, true, true) => '┼',
    }
}

/// Screen position of a creep `extra` path steps ahead of its current progress, offset into
/// its lane perpendicular to the road. Returns (x, y, heading index into `DIRS8`).
fn creep_xy(path: &[(i32, i32)], c: &Creep, extra: f64) -> (f64, f64, usize) {
    let last = path.len().saturating_sub(1);
    let p = (c.progress + extra).clamp(0.0, last as f64);
    let i = (p as usize).min(last);
    let j = (i + 1).min(last);
    let f = p - i as f64;
    let (ax, ay) = path[i];
    let (bx, by) = path[j];
    let (dx, dy) = if j > i {
        (bx - ax, by - ay)
    } else if i > 0 {
        (ax - path[i - 1].0, ay - path[i - 1].1)
    } else {
        (1, 0)
    };
    let x = ax as f64 + (bx - ax) as f64 * f - (dy * c.lane) as f64;
    let y = ay as f64 + (by - ay) as f64 * f + (dx * c.lane) as f64;
    let heading = match (dx.signum(), dy.signum()) {
        (0, 1) => 2,
        (-1, _) => 4,
        (0, -1) => 6,
        _ => 0,
    };
    (x, y, heading)
}

struct DefenseAnim {
    road_fg: Rgb,
    wall_fg: Rgb,
    turret_fg: Rgb,
    bolt_fg: Rgb,
    laser_fg: Rgb,
    creep_lut: Vec<Rgb>,
    brute_fg: Rgb,
    base_fg: Rgb,
    grass_fg: Rgb,
    tree_fg: Rgb,

    cols: usize,
    rows: usize,
    road_half: i32,
    path: Vec<(i32, i32)>,
    road_mask: Vec<bool>,
    /// Wall cells, derived once per layout: every lookup would otherwise scan 9 road cells.
    wall_mask: Vec<bool>,
    fort: Option<Fort>,
    portal: Option<(i32, i32)>,
    static_layer: Vec<AnimCell>,
    turrets: Vec<Turret>,
    creeps: Vec<Creep>,
    bolts: Vec<Bolt>,
    beams: Vec<Beam>,
    particles: Vec<Particle>,
    popups: Vec<Popup>,

    wave: u32,
    wave_remaining: u32,
    wave_spawned: u32,
    spawn_cd: u8,
    banner: u16,
    base_hp: i32,
    base_max_hp: i32,
    base_flash: u8,
    score: u32,
    kills: u32,
    sim_step: u64,
    rng: SeededRng,
}

impl DefenseAnim {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        Self {
            road_fg: spec.road,
            wall_fg: spec.wall,
            turret_fg: spec.turret,
            bolt_fg: spec.bolt,
            laser_fg: spec.laser,
            creep_lut: build_oklab_lut(&spec.creep, 8),
            brute_fg: spec.brute,
            base_fg: spec.base,
            grass_fg: spec.grass,
            tree_fg: spec.tree,

            cols: 0,
            rows: 0,
            road_half: 0,
            path: Vec::with_capacity(256),
            road_mask: Vec::new(),
            wall_mask: Vec::new(),
            fort: None,
            portal: None,
            static_layer: Vec::new(),
            turrets: Vec::with_capacity(10),
            creeps: Vec::with_capacity(32),
            bolts: Vec::with_capacity(MAX_BOLTS),
            beams: Vec::with_capacity(16),
            particles: Vec::with_capacity(MAX_PARTICLES),
            popups: Vec::with_capacity(MAX_POPUPS),

            wave: 1,
            wave_remaining: 9,
            wave_spawned: 0,
            spawn_cd: 0,
            banner: BANNER_STEPS,
            base_hp: 10,
            base_max_hp: 10,
            base_flash: 0,
            score: 0,
            kills: 0,
            sim_step: 0,
            rng: SeededRng::from_seed(0x70FE_DEFE_45E1_88A1),
        }
    }

    fn reset_sim(&mut self, cols: usize, rows: usize) {
        self.cols = cols;
        self.rows = rows;
        self.road_mask.clear();
        self.road_mask.resize(cols * rows, false);
        self.wall_mask.clear();
        self.path.clear();
        self.turrets.clear();
        self.creeps.clear();
        self.bolts.clear();
        self.beams.clear();
        self.particles.clear();
        self.popups.clear();
        self.fort = None;
        self.portal = None;

        self.wave = 1;
        self.wave_remaining = 9;
        self.wave_spawned = 0;
        self.spawn_cd = 0;
        self.banner = BANNER_STEPS;
        self.base_hp = 10;
        self.base_max_hp = 10;
        self.base_flash = 0;
        self.score = 0;
        self.kills = 0;
        self.sim_step = 0;
        self.rng =
            SeededRng::from_seed(0x70FE_DEFE_45E1_88A1 ^ ((cols as u64) << 16) ^ (rows as u64));
        self.build_layout();
        self.build_wall_mask();
        self.place_turrets();
        self.build_static_layer();
    }

    /// M13: start a fresh campaign at wave 1 (after the base falls or after
    /// `WAVES_PER_CAMPAIGN` waves). Layout and score are kept.
    fn restart_campaign(&mut self) {
        self.creeps.clear();
        self.bolts.clear();
        self.beams.clear();
        self.wave = 1;
        self.wave_remaining = 9;
        self.wave_spawned = 0;
        self.spawn_cd = 8;
        self.banner = BANNER_STEPS;
        self.base_hp = self.base_max_hp;
        self.base_flash = 6;
        if let Some(&(bx, by)) = self.path.last() {
            self.spark_burst(bx as f64, by as f64, self.base_fg, 10, 1.4);
        }
    }

    fn in_bounds(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && (x as usize) < self.cols && (y as usize) < self.rows
    }

    fn is_road(&self, x: i32, y: i32) -> bool {
        self.in_bounds(x, y) && self.road_mask[y as usize * self.cols + x as usize]
    }

    fn in_fort(&self, x: i32, y: i32) -> bool {
        self.fort
            .is_some_and(|f| x >= f.x0 && x <= f.x1 && y >= f.y0 && y <= f.y1)
    }

    /// The fortress plus room for its battlements, flag and a clear verge.
    fn near_fort(&self, x: i32, y: i32) -> bool {
        self.fort
            .is_some_and(|f| x >= f.x0 - 2 && x <= f.x1 + 2 && y >= f.y0 - 3 && y <= f.y1 + 1)
    }

    fn push_segment(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        let (mut x, mut y) = (x0, y0);
        while x != x1 || y != y1 {
            self.add_path_cell(x, y);
            if x != x1 {
                x += (x1 - x).signum();
            } else {
                y += (y1 - y).signum();
            }
        }
        self.add_path_cell(x1, y1);
    }

    fn add_path_cell(&mut self, x: i32, y: i32) {
        if x >= 0
            && y >= 1
            && (x as usize) < self.cols
            && (y as usize) < self.rows
            && self.path.last().copied() != Some((x, y))
        {
            self.path.push((x, y));
        }
    }

    fn build_layout(&mut self) {
        let w = self.cols as i32;
        let h = self.rows as i32;
        if w < 16 || h < 8 {
            self.road_half = 0;
            let cy = (h / 2).max(1);
            self.push_segment(2, cy, (w - 3).max(2), cy);
            self.paint_road();
            return;
        }

        let rw = i32::from(w >= 70 && h >= 22);
        self.road_half = rw;
        let big = w >= 48 && h >= 14;
        // Keep the bottom row free for the legend / wave banner on bigger maps.
        let y_top = 2 + rw;
        let y_bot = (h - 2 - rw - i32::from(big)).max(y_top + 2);
        let y_mid = (y_top + y_bot) / 2;

        let fort_w = if big { 9 } else { 0 };
        let x0 = 2 + rw + i32::from(big);
        let x1 = (w as f64 * 0.22).round() as i32;
        let x2 = (w as f64 * 0.40).round() as i32;
        let x3 = (w as f64 * 0.58).round() as i32;
        let x4 = (w as f64 * 0.74).round() as i32;
        let x5 = if big {
            (w - fort_w - 2).max(x4 + rw + 3)
        } else {
            (w - 4).max(x4 + 2)
        };

        self.push_segment(x0, y_mid, x1, y_mid);
        self.push_segment(x1, y_mid, x1, y_top);
        self.push_segment(x1, y_top, x2, y_top);
        self.push_segment(x2, y_top, x2, y_bot);
        self.push_segment(x2, y_bot, x3, y_bot);
        self.push_segment(x3, y_bot, x3, y_top);
        self.push_segment(x3, y_top, x4, y_top);
        self.push_segment(x4, y_top, x4, y_mid);
        self.push_segment(x4, y_mid, x5, y_mid);
        self.paint_road();

        if big {
            self.fort = Some(Fort {
                x0: x5 + 1,
                y0: y_mid - rw - 2,
                x1: x5 + fort_w,
                y1: y_mid + rw + 2,
                gate_y: y_mid,
            });
            self.portal = Some((x0 - rw - 1, y_mid));
        }
    }

    fn paint_road(&mut self) {
        let rw = self.road_half;
        let path = std::mem::take(&mut self.path);
        for &(px, py) in &path {
            for dy in -rw..=rw {
                for dx in -rw..=rw {
                    let (x, y) = (px + dx, py + dy);
                    if self.in_bounds(x, y) && y >= 1 {
                        self.road_mask[y as usize * self.cols + x as usize] = true;
                    }
                }
            }
        }
        self.path = path;
    }

    /// Run after `build_layout`, which settles the road, fortress and portal.
    fn build_wall_mask(&mut self) {
        let (cols, rows) = (self.cols as i32, self.rows as i32);
        let mask = (0..rows)
            .flat_map(|y| (0..cols).map(move |x| (x, y)))
            .map(|(x, y)| self.touches_road(x, y))
            .collect();
        self.wall_mask = mask;
    }

    fn is_wall(&self, x: i32, y: i32) -> bool {
        self.in_bounds(x, y) && self.wall_mask[y as usize * self.cols + x as usize]
    }

    /// Whether the layout puts a wall here: beside the road, outside the fortress and portal.
    fn touches_road(&self, x: i32, y: i32) -> bool {
        if !self.in_bounds(x, y) || y < 1 || self.is_road(x, y) || self.in_fort(x, y) {
            return false;
        }
        if let Some((px, py)) = self.portal {
            if x == px && (y - py).abs() <= self.road_half {
                return false;
            }
        }
        (-1..=1).any(|dy| (-1..=1).any(|dx| self.is_road(x + dx, y + dy)))
    }

    /// Free for scenery or a turret: not road, wall, fortress, HUD or legend row.
    fn is_open(&self, x: i32, y: i32) -> bool {
        self.in_bounds(x, y)
            && y >= 1
            && (y as usize) + 1 < self.rows
            && !self.is_road(x, y)
            && !self.is_wall(x, y)
            && !self.in_fort(x, y)
            && self.portal.is_none_or(|(px, _)| x > px + 1)
    }

    /// Greedy turret placement: open 3×3 housings with a clear margin, scored by how much of
    /// the road they cover, kept apart, alternating blaster and laser.
    fn place_turrets(&mut self) {
        if self.path.len() < 4 {
            return;
        }
        let (w, h) = (self.cols as i32, self.rows as i32);
        let max_turrets = ((self.cols * self.rows) / 420).clamp(2, 9);
        let stride = (self.path.len() / 160).max(1);
        let mut cands: Vec<(usize, i32, i32)> = Vec::new();
        let mut y = 2;
        while y < h - 2 {
            let mut x = 2;
            while x < w - 2 {
                let clear = (-2..=2).all(|dy| {
                    (-2..=2).all(|dx| {
                        let (cx, cy) = (x + dx, y + dy);
                        if dx.abs() <= 1 && dy.abs() <= 1 {
                            self.is_open(cx, cy)
                        } else {
                            !self.is_road(cx, cy) && !self.is_wall(cx, cy) && !self.in_fort(cx, cy)
                        }
                    })
                });
                if clear {
                    let cover = self
                        .path
                        .iter()
                        .step_by(stride)
                        .filter(|&&(px, py)| {
                            let dx = (px - x) as f64;
                            let dy = (py - y) as f64 * 2.0;
                            dx * dx + dy * dy <= TURRET_RANGE * TURRET_RANGE
                        })
                        .count();
                    // Tie-break deterministically by position hash.
                    let jitter = (hash2d(x, y, 4242) * 3.0) as usize;
                    cands.push((cover * 4 + jitter, x, y));
                }
                x += 2;
            }
            y += 1;
        }
        cands.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        for (cover, x, y) in cands {
            if self.turrets.len() >= max_turrets || cover < 8 {
                break;
            }
            let spaced = self.turrets.iter().all(|t| {
                let dx = (t.x - x) as f64;
                let dy = (t.y - y) as f64 * 2.0;
                dx * dx + dy * dy >= 13.0 * 13.0
            });
            if spaced {
                let kind = if self.turrets.len().is_multiple_of(2) {
                    TurretKind::Blaster
                } else {
                    TurretKind::Laser
                };
                self.turrets.push(Turret {
                    x,
                    y,
                    kind,
                    cooldown: (self.turrets.len() as u8 * 3) % 7,
                    flash: 0,
                    aim: 4,
                    idle: 0,
                });
            }
        }
    }

    /// Walls, forest, fortress and portal frames: everything that only depends on the layout.
    fn build_static_layer(&mut self) {
        let (cols, rows) = (self.cols, self.rows);
        let mut layer = vec![EMPTY_CELL; cols * rows];
        let near_turret = |x: i32, y: i32, turrets: &[Turret]| {
            turrets
                .iter()
                .any(|t| (t.x - x).abs() <= 2 && (t.y - y).abs() <= 1)
        };

        for y in 1..rows as i32 {
            for x in 0..cols as i32 {
                let i = y as usize * cols + x as usize;
                if self.is_wall(x, y) {
                    let glyph = wall_glyph(
                        self.is_wall(x, y - 1),
                        self.is_wall(x + 1, y),
                        self.is_wall(x, y + 1),
                        self.is_wall(x - 1, y),
                    );
                    layer[i] = AnimCell {
                        glyph,
                        fg: Some(self.wall_fg),
                        bg: None,
                        attrs: ATTR_NORMAL,
                    };
                    continue;
                }
                if !self.is_open(x, y) || near_turret(x, y, &self.turrets) || self.near_fort(x, y) {
                    continue;
                }
                // Keep a one-cell verge between the walls and the scenery.
                if (-1..=1).any(|dy| (-1..=1).any(|dx| self.is_wall(x + dx, y + dy))) {
                    continue;
                }
                let forest = value_noise2d(x as f64 * 0.11, y as f64 * 0.23, 77);
                let r = hash2d(x, y, 911);
                let cell = if forest > 0.66 && r > 0.25 {
                    let tone = 0.55 + 0.45 * hash2d(x, y, 313);
                    let glyph = if r > 0.8 { '♠' } else { '♣' };
                    Some((glyph, scale_rgb(self.tree_fg, tone), ATTR_NORMAL))
                } else if forest > 0.56 && r > 0.7 {
                    Some(('♣', scale_rgb(self.tree_fg, 0.55), ATTR_DIM))
                } else if r > 0.955 {
                    let glyph = [',', '\'', '`', '"'][(hash2d(x, y, 5) * 4.0) as usize % 4];
                    Some((glyph, self.grass_fg, ATTR_DIM))
                } else {
                    None
                };
                if let Some((glyph, fg, attrs)) = cell {
                    layer[i] = AnimCell {
                        glyph,
                        fg: Some(fg),
                        bg: None,
                        attrs,
                    };
                }
            }
        }

        if let Some(f) = self.fort {
            let stone = lerp_rgb(self.wall_fg, self.base_fg, 0.35);
            let rw = self.road_half;
            let mut put = |x: i32, y: i32, glyph: char, fg: Rgb| {
                if x >= 0 && y >= 1 && (x as usize) < cols && (y as usize) < rows {
                    layer[y as usize * cols + x as usize] = AnimCell {
                        glyph,
                        fg: Some(fg),
                        bg: None,
                        attrs: ATTR_NORMAL,
                    };
                }
            };
            for y in f.y0..=f.y1 {
                for x in f.x0..=f.x1 {
                    let top = y == f.y0;
                    let bot = y == f.y1;
                    let left = x == f.x0;
                    let right = x == f.x1;
                    let gate = left && (y - f.gate_y).abs() <= rw;
                    let glyph = match (top, bot, left, right) {
                        (true, _, true, _) => '╔',
                        (true, _, _, true) => '╗',
                        (_, true, true, _) => '╚',
                        (_, true, _, true) => '╝',
                        (true, _, _, _) | (_, true, _, _) => '═',
                        _ if gate => continue,
                        (_, _, true, _) if (y - f.gate_y).abs() == rw + 1 => {
                            if y < f.gate_y {
                                '╩'
                            } else {
                                '╦'
                            }
                        }
                        (_, _, true, _) | (_, _, _, true) => '║',
                        _ => continue,
                    };
                    put(x, y, glyph, stone);
                }
            }
            // Battlements along the roof, towers at the corners.
            if f.y0 >= 2 {
                for x in f.x0..=f.x1 {
                    if (x - f.x0) % 2 == 0 {
                        put(x, f.y0 - 1, '▄', stone);
                    }
                }
            }
            // Flag over the keep.
            let keep_x = (f.x0 + f.x1) / 2;
            if f.y0 >= 3 {
                put(keep_x, f.y0 - 2, '⚑', self.creep_lut[0]);
            }
        }
        self.static_layer = layer;
    }

    fn spark_burst(&mut self, x: f64, y: f64, color: Rgb, count: usize, speed: f64) {
        for k in 0..count {
            if self.particles.len() >= MAX_PARTICLES {
                self.particles.remove(0);
            }
            let ang = k as f64 * TAU / count as f64 + self.rng.gen_f64() * 0.6;
            let v = speed * (0.6 + 0.6 * self.rng.gen_f64());
            let ttl = 5 + self.rng.gen_index(5) as u8;
            self.particles.push(Particle {
                x,
                y,
                vx: ang.cos() * v * 1.6,
                vy: ang.sin() * v * 0.8,
                ttl,
                max: ttl,
                color,
            });
        }
    }

    fn creep_color(&self, c: &Creep) -> Rgb {
        if c.flash > 0 {
            return (255, 255, 255);
        }
        let ratio = (c.hp as f64 / c.max_hp.max(1) as f64).clamp(0.0, 1.0);
        let base = self.creep_lut
            [((ratio * (self.creep_lut.len() - 1) as f64) as usize).min(self.creep_lut.len() - 1)];
        match c.kind {
            CreepKind::Brute => lerp_rgb(self.brute_fg, base, 1.0 - ratio),
            CreepKind::Scout => lerp_rgb(base, (255, 255, 255), 0.15),
            CreepKind::Grunt => base,
        }
    }

    fn kill(&mut self, ci: usize) {
        let c = self.creeps[ci];
        self.creeps[ci].alive = false;
        let value = match c.kind {
            CreepKind::Scout => 10,
            CreepKind::Grunt => 20,
            CreepKind::Brute => 40,
        };
        self.score = self.score.saturating_add(value);
        self.kills = self.kills.saturating_add(1);
        let (x, y, _) = creep_xy(&self.path, &c, 0.0);
        let color = if c.kind == CreepKind::Brute {
            self.brute_fg
        } else {
            self.creep_lut[0]
        };
        self.spark_burst(x, y, color, 8, 1.1);
        if self.popups.len() >= MAX_POPUPS {
            self.popups.remove(0);
        }
        self.popups.push(Popup {
            x: x.round() as i32,
            y: y - 1.0,
            ttl: POPUP_STEPS,
            value,
        });
    }

    fn spawn_creep(&mut self) {
        let idx = self.wave_spawned;
        let grunt_hp = (3 + (self.wave as i32 * 2 / 3)).min(CREEP_MAX_HP);
        let pace = (self.wave as f64 * 0.03).min(0.25);
        let kind = if self.wave >= 3 && idx % 5 == 4 {
            CreepKind::Brute
        } else if self.rng.gen_f64() < 0.35 {
            CreepKind::Scout
        } else {
            CreepKind::Grunt
        };
        let (hp, speed, cd) = match kind {
            CreepKind::Scout => (((grunt_hp + 1) / 2).max(1), 0.72 + pace, 3),
            CreepKind::Grunt => (grunt_hp, 0.52 + pace, 4),
            CreepKind::Brute => ((grunt_hp * 2).min(CREEP_MAX_HP), 0.36 + pace * 0.5, 7),
        };
        let rw = self.road_half;
        let lane = self.rng.gen_index((2 * rw + 1) as usize) as i32 - rw;
        self.creeps.push(Creep {
            progress: 0.0,
            speed,
            hp,
            max_hp: hp,
            flash: 0,
            alive: true,
            kind,
            lane,
        });
        self.wave_spawned += 1;
        self.wave_remaining -= 1;
        self.spawn_cd = cd;
    }

    fn step_sim(&mut self) {
        self.sim_step += 1;
        self.base_flash = self.base_flash.saturating_sub(1);
        self.banner = self.banner.saturating_sub(1);
        for p in &mut self.particles {
            p.x += p.vx;
            p.y += p.vy;
            p.vx *= 0.8;
            p.vy *= 0.8;
            p.ttl = p.ttl.saturating_sub(1);
        }
        self.particles.retain(|p| p.ttl > 0);
        for p in &mut self.popups {
            p.y -= 0.18;
            p.ttl = p.ttl.saturating_sub(1);
        }
        self.popups.retain(|p| p.ttl > 0);
        for b in &mut self.beams {
            b.ttl = b.ttl.saturating_sub(1);
        }
        self.beams.retain(|b| b.ttl > 0);

        if self.path.is_empty() {
            return;
        }

        // Spawn waves
        if self.wave_remaining > 0 {
            if self.spawn_cd == 0 {
                self.spawn_creep();
            } else {
                self.spawn_cd -= 1;
            }
        } else if self.creeps.iter().all(|c| !c.alive) {
            if self.wave >= WAVES_PER_CAMPAIGN {
                self.restart_campaign();
                return;
            }
            self.wave += 1;
            self.wave_remaining = 10 + 2 * self.wave.min(10);
            self.wave_spawned = 0;
            self.spawn_cd = 10;
            self.banner = BANNER_STEPS;
            if self.base_hp < self.base_max_hp {
                self.base_hp += 1;
            }
        }

        // Advance creeps along the road
        let max_path = (self.path.len() - 1) as f64;
        let mut base_lost = false;
        let mut leaked = 0;
        for c in &mut self.creeps {
            if !c.alive {
                continue;
            }
            c.flash = c.flash.saturating_sub(1);
            c.progress += c.speed;
            if c.progress >= max_path {
                c.alive = false;
                leaked += 1;
            }
        }
        if leaked > 0 {
            self.base_hp -= leaked;
            base_lost = self.base_hp <= 0;
            self.base_flash = 6;
            if let Some(&(bx, by)) = self.path.last() {
                let red = self.creep_lut[0];
                self.spark_burst(bx as f64 + 1.0, by as f64, red, 6, 0.9);
            }
        }
        if base_lost {
            // M13: the base falls -> the campaign restarts instead of every creep
            // leaking forever against a base pinned at 3 hp.
            self.restart_campaign();
            return;
        }

        // Turrets track the nearest creep in range and fire
        let range_sq = TURRET_RANGE * TURRET_RANGE;
        for ti in 0..self.turrets.len() {
            let t = &mut self.turrets[ti];
            t.flash = t.flash.saturating_sub(1);
            let mut best: Option<(f64, usize, f64, f64)> = None;
            for (ci, c) in self.creeps.iter().enumerate() {
                if !c.alive {
                    continue;
                }
                let (cx, cy, _) = creep_xy(&self.path, c, 0.0);
                let dx = cx - t.x as f64;
                let dy = (cy - t.y as f64) * 2.0;
                let d2 = dx * dx + dy * dy;
                if d2 <= range_sq && best.is_none_or(|(bd, ..)| d2 < bd) {
                    best = Some((d2, ci, cx, cy));
                }
            }
            let Some((_, ci, cx, cy)) = best else {
                // Idle: sweep the barrel slowly.
                t.cooldown = t.cooldown.saturating_sub(1);
                t.idle = t.idle.wrapping_add(1);
                if t.idle.is_multiple_of(9) {
                    t.aim = (t.aim + 1) % 8;
                }
                continue;
            };
            let dx = cx - t.x as f64;
            let dy = cy - t.y as f64;
            t.aim = dir8(dx, dy);
            if t.cooldown > 0 {
                t.cooldown -= 1;
                continue;
            }
            t.flash = 2;
            let (ox, oy) = DIRS8[t.aim];
            let (mx, my) = (t.x + ox, t.y + oy);
            match t.kind {
                TurretKind::Blaster => {
                    t.cooldown = BLASTER_COOLDOWN;
                    if self.bolts.len() < MAX_BOLTS {
                        let dist = (dx * dx + dy * dy).sqrt().max(0.1);
                        self.bolts.push(Bolt {
                            x: mx as f64,
                            y: my as f64,
                            vx: dx / dist * BOLT_SPEED,
                            vy: dy / dist * BOLT_SPEED,
                            ttl: 10,
                            active: true,
                        });
                    }
                }
                TurretKind::Laser => {
                    t.cooldown = LASER_COOLDOWN;
                    self.beams.push(Beam {
                        x0: mx,
                        y0: my,
                        x1: cx.round() as i32,
                        y1: cy.round() as i32,
                        ttl: BEAM_STEPS,
                    });
                    let c = &mut self.creeps[ci];
                    c.hp -= LASER_DAMAGE;
                    c.flash = 2;
                    if c.hp <= 0 {
                        self.kill(ci);
                    } else {
                        let laser = self.laser_fg;
                        self.spark_burst(cx, cy, laser, 3, 0.7);
                    }
                }
            }
        }

        // Advance bolts & check interception
        for i in 0..self.bolts.len() {
            if !self.bolts[i].active {
                continue;
            }
            self.bolts[i].x += self.bolts[i].vx;
            self.bolts[i].y += self.bolts[i].vy;
            if self.bolts[i].ttl == 0 {
                self.bolts[i].active = false;
                continue;
            }
            self.bolts[i].ttl -= 1;

            let (bx, by) = (self.bolts[i].x, self.bolts[i].y);
            let hit = self.creeps.iter().position(|c| {
                if !c.alive {
                    return false;
                }
                let (cx, cy, _) = creep_xy(&self.path, c, 0.0);
                (bx - cx).abs() <= 1.4 && (by - cy).abs() <= 1.1
            });
            if let Some(ci) = hit {
                self.bolts[i].active = false;
                self.creeps[ci].hp -= 1;
                self.creeps[ci].flash = 2;
                if self.creeps[ci].hp <= 0 {
                    self.kill(ci);
                } else {
                    let bolt = self.bolt_fg;
                    self.spark_burst(bx, by, bolt, 3, 0.6);
                }
            }
        }

        self.creeps.retain(|c| c.alive);
        self.bolts.retain(|b| b.active);
    }

    fn draw_hud(&self, surf: &mut Surface) {
        let cols = surf.cols as i32;
        let hud = self.base_fg;
        let muted = scale_rgb(self.wall_fg, 0.9);
        let hp = self.base_hp.clamp(0, self.base_max_hp) as usize;
        let max = self.base_max_hp.max(1) as usize;

        let mut wave_buf = [0u8; 32];
        let wave = fmt_buf(
            &mut wave_buf,
            format_args!("⚑ WAVE {:02}/{}", self.wave, WAVES_PER_CAMPAIGN),
        );
        let mut score_buf = [0u8; 48];
        let score = fmt_buf(
            &mut score_buf,
            format_args!("SCORE {:06}  KILLS {:04}", self.score, self.kills),
        );
        let bar_len = 7 + max as i32;
        let total = wave.chars().count() as i32 + bar_len + score.chars().count() as i32 + 6;
        if total <= cols {
            surf.draw_text(1, 0, wave, Some(hud), None, ATTR_BOLD);
            let left_end = 1 + wave.chars().count() as i32 + 2;
            let right_start = cols - 1 - score.chars().count() as i32;
            let bx =
                ((cols - bar_len) / 2).clamp(left_end, (right_start - bar_len - 2).max(left_end));
            surf.draw_text(bx, 0, "BASE ", Some(muted), None, ATTR_NORMAL);
            let hp_color = if self.base_flash > 0 && self.base_flash.is_multiple_of(2) {
                self.creep_lut[0]
            } else {
                lerp_rgb(self.creep_lut[0], hud, hp as f64 / max as f64)
            };
            for k in 0..max {
                let (glyph, fg, attrs) = if k < hp {
                    ('■', hp_color, ATTR_BOLD)
                } else {
                    ('□', muted, ATTR_DIM)
                };
                surf.set_glyph(bx + 5 + k as i32, 0, glyph, Some(fg), attrs);
            }
            let sx = cols - 1 - score.chars().count() as i32;
            surf.draw_text(sx, 0, score, Some(hud), None, ATTR_NORMAL);
        } else {
            let mut buf = [0u8; 48];
            let short = fmt_buf(
                &mut buf,
                format_args!("W{:02} ♥{} {:05}", self.wave, hp, self.score),
            );
            let x = ((cols - short.chars().count() as i32) / 2).max(0);
            surf.draw_text(x, 0, short, Some(hud), None, ATTR_NORMAL);
        }

        // Bottom row: wave banner while a wave starts, legend otherwise.
        if self.fort.is_none() || surf.rows < 3 {
            return;
        }
        let y = surf.rows as i32 - 1;
        if self.banner > 0 {
            let mut buf = [0u8; 64];
            let text = fmt_buf(
                &mut buf,
                format_args!("━━━━  ⚠  WAVE {:02} INCOMING  ⚠  ━━━━", self.wave),
            );
            let x = (cols - text.chars().count() as i32) / 2;
            let blink = (self.banner / 4).is_multiple_of(2);
            let fg = if blink {
                self.creep_lut[0]
            } else {
                self.creep_lut[self.creep_lut.len() - 1]
            };
            surf.draw_text(x, y, text, Some(fg), None, ATTR_BOLD);
        } else {
            let items: [(char, &str, Rgb); 5] = [
                ('◉', "BLASTER", self.turret_fg),
                ('◈', "LASER", self.laser_fg),
                ('▸', "SCOUT", self.creep_lut[self.creep_lut.len() - 1]),
                ('▶', "GRUNT", self.creep_lut[0]),
                ('■', "BRUTE", self.brute_fg),
            ];
            let width: i32 = items.iter().map(|(_, s, _)| s.len() as i32 + 4).sum();
            if width > cols {
                return;
            }
            let mut x = (cols - width) / 2;
            for (glyph, label, fg) in items {
                surf.set_glyph(x, y, glyph, Some(fg), ATTR_BOLD);
                surf.draw_text(x + 2, y, label, Some(muted), None, ATTR_DIM);
                x += label.len() as i32 + 4;
            }
        }
    }

    fn draw_turret(&self, surf: &mut Surface, t: &Turret) {
        let housing = lerp_rgb(self.wall_fg, self.turret_fg, 0.35);
        for (k, &(dx, dy)) in DIRS8.iter().enumerate() {
            surf.set_glyph(t.x + dx, t.y + dy, RING[k], Some(housing), ATTR_NORMAL);
        }
        let (ox, oy) = DIRS8[t.aim];
        let accent = match t.kind {
            TurretKind::Blaster => self.bolt_fg,
            TurretKind::Laser => self.laser_fg,
        };
        surf.set_glyph(
            t.x + ox,
            t.y + oy,
            BARRELS[t.aim],
            Some(self.turret_fg),
            ATTR_BOLD,
        );
        let core = match t.kind {
            TurretKind::Blaster => '◉',
            TurretKind::Laser => '◈',
        };
        let core_fg = if t.flash > 0 {
            lerp_rgb(accent, (255, 255, 255), 0.6)
        } else {
            self.turret_fg
        };
        surf.set_glyph(t.x, t.y, core, Some(core_fg), ATTR_BOLD);
        if t.flash > 1 && t.kind == TurretKind::Blaster {
            let (mx, my) = (t.x + 2 * ox, t.y + 2 * oy);
            if !self.is_wall(mx, my) {
                surf.set_glyph(mx, my, '✸', Some(accent), ATTR_BOLD);
            }
        }
    }

    fn draw_fort_and_portal(&self, surf: &mut Surface, t: f64) {
        let pulse = 0.5 + 0.5 * (t * 3.0).sin();
        if let Some(f) = self.fort {
            let cx = (f.x0 + f.x1) / 2 + 1;
            let hp = self.base_hp.clamp(0, self.base_max_hp) as f64 / self.base_max_hp as f64;
            let core = if self.base_flash > 0 {
                self.creep_lut[0]
            } else {
                lerp_rgb(
                    scale_rgb(self.base_fg, 0.45 + 0.35 * hp),
                    self.base_fg,
                    pulse * hp,
                )
            };
            surf.set_glyph(cx, f.gate_y, '◆', Some(core), ATTR_BOLD);
            let glow = scale_rgb(core, 0.55 + 0.3 * pulse);
            for (dx, dy, g) in [(-1, 0, '·'), (1, 0, '·'), (0, -1, '·'), (0, 1, '·')] {
                if !self.in_fort(cx + dx, f.gate_y + dy)
                    || cx + dx >= f.x1
                    || f.gate_y + dy <= f.y0
                    || f.gate_y + dy >= f.y1
                {
                    continue;
                }
                surf.set_glyph(cx + dx, f.gate_y + dy, g, Some(glow), ATTR_NORMAL);
            }
        }
        if let Some((px, py)) = self.portal {
            let frames = ['·', '∘', '○', '◎', '◉', '◎', '○', '∘'];
            let rw = self.road_half;
            for dy in -rw..=rw {
                let k = (tick(t, 10.0).wrapping_add(dy * 2)).rem_euclid(frames.len() as i32);
                let fg = lerp_rgb(self.creep_lut[0], (255, 255, 255), 0.4 * pulse);
                surf.set_glyph(px, py + dy, frames[k as usize], Some(fg), ATTR_BOLD);
            }
            let edge = scale_rgb(self.creep_lut[0], 0.7);
            surf.set_glyph(px, py - rw - 1, '╻', Some(edge), ATTR_NORMAL);
            surf.set_glyph(px, py + rw + 1, '╹', Some(edge), ATTR_NORMAL);
        }
    }
}

/// Formats into a stack buffer and returns the written prefix as `&str`.
fn fmt_buf<'a>(buf: &'a mut [u8], args: std::fmt::Arguments<'_>) -> &'a str {
    use std::io::Write;
    let mut cursor = std::io::Cursor::new(&mut buf[..]);
    let _ = cursor.write_fmt(args);
    let len = cursor.position() as usize;
    // A truncated multi-byte char would be invalid: back off to the last valid boundary.
    match std::str::from_utf8(&buf[..len]) {
        Ok(s) => s,
        Err(e) => std::str::from_utf8(&buf[..e.valid_up_to()]).unwrap_or(""),
    }
}

impl Animation for DefenseAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 8 || surf.rows < 4 {
            return;
        }

        if self.cols != surf.cols || self.rows != surf.rows {
            self.reset_sim(surf.cols, surf.rows);
        }

        let target_step = sim_target(t, SIM_RATE, 6);
        if target_step < self.sim_step {
            self.reset_sim(surf.cols, surf.rows);
        }
        if target_step - self.sim_step > DEFENSE_CATCHUP_CAP {
            // Skip the debt: restart the campaign a short warmup before the target.
            self.restart_campaign();
            self.base_flash = 0;
            self.particles.clear();
            self.sim_step = target_step - DEFENSE_WARMUP;
        }
        let catchup = (target_step - self.sim_step).min(DEFENSE_CATCHUP_CAP);
        run_budgeted(catchup, || self.step_sim());
        // Fraction of the way to the next sim step, for smooth motion between steps.
        let alpha = if self.sim_step == target_step && t.is_finite() && t > 0.0 {
            (t * SIM_RATE).fract()
        } else {
            0.0
        };

        surf.cells.copy_from_slice(&self.static_layer);

        // Road: faint dots drifting toward the fortress.
        let drift = tick(t, 4.0);
        for (i, &(px, py)) in self.path.iter().enumerate() {
            if (i as i32).wrapping_sub(drift).rem_euclid(4) == 0 {
                surf.set_glyph(px, py, '·', Some(self.road_fg), ATTR_DIM);
            }
        }

        self.draw_fort_and_portal(surf, t);

        // Laser beams
        for b in &self.beams {
            let (dx, dy) = (b.x1 - b.x0, b.y1 - b.y0);
            let steps = dx.abs().max(dy.abs()).max(1);
            let glyph = beam_glyph(dx, dy);
            let heat = b.ttl as f64 / BEAM_STEPS as f64;
            let fg = lerp_rgb(
                scale_rgb(self.laser_fg, 0.5),
                lerp_rgb(self.laser_fg, (255, 255, 255), 0.5),
                heat,
            );
            let attrs = if b.ttl == BEAM_STEPS {
                ATTR_BOLD
            } else {
                ATTR_NORMAL
            };
            for s in 0..=steps {
                let x = b.x0 + (dx * s + steps / 2 * dx.signum()) / steps;
                let y = b.y0 + (dy * s + steps / 2 * dy.signum()) / steps;
                if !self.is_wall(x, y) {
                    surf.set_glyph(x, y, glyph, Some(fg), attrs);
                }
            }
            surf.set_glyph(b.x1, b.y1, '✺', Some(fg), ATTR_BOLD);
        }

        // Creeps, pointing the way they march
        for c in &self.creeps {
            if !c.alive {
                continue;
            }
            let (x, y, heading) = creep_xy(&self.path, c, c.speed * alpha);
            let glyph = match (c.kind, heading) {
                (CreepKind::Brute, _) => '■',
                (CreepKind::Scout, 2) => '▾',
                (CreepKind::Scout, 4) => '◂',
                (CreepKind::Scout, 6) => '▴',
                (CreepKind::Scout, _) => '▸',
                (CreepKind::Grunt, 2) => '▼',
                (CreepKind::Grunt, 4) => '◀',
                (CreepKind::Grunt, 6) => '▲',
                (CreepKind::Grunt, _) => '▶',
            };
            let fg = self.creep_color(c);
            surf.set_glyph(
                x.round() as i32,
                y.round() as i32,
                glyph,
                Some(fg),
                ATTR_BOLD,
            );
        }

        // Blaster bolts with a short tail
        for b in &self.bolts {
            if !b.active {
                continue;
            }
            let (x, y) = (b.x + b.vx * alpha, b.y + b.vy * alpha);
            let tail = scale_rgb(self.bolt_fg, 0.55);
            surf.set_glyph(
                (x - b.vx * 0.5).round() as i32,
                (y - b.vy * 0.5).round() as i32,
                '•',
                Some(tail),
                ATTR_NORMAL,
            );
            let head = lerp_rgb(self.bolt_fg, (255, 255, 255), 0.35);
            surf.set_glyph(
                x.round() as i32,
                y.round() as i32,
                '●',
                Some(head),
                ATTR_BOLD,
            );
        }

        for tr in &self.turrets {
            self.draw_turret(surf, tr);
        }

        // Sparks
        for p in &self.particles {
            let (x, y) = (p.x + p.vx * alpha, p.y + p.vy * alpha);
            let life = p.ttl as f64 / p.max.max(1) as f64;
            let (glyph, attrs) = if life > 0.7 {
                ('✦', ATTR_BOLD)
            } else if life > 0.4 {
                ('*', ATTR_NORMAL)
            } else {
                ('·', ATTR_DIM)
            };
            let fg = lerp_rgb(
                scale_rgb(p.color, 0.5),
                lerp_rgb(p.color, (255, 255, 255), 0.4),
                life,
            );
            let (ix, iy) = (x.round() as i32, y.round() as i32);
            if iy >= 1 && !self.is_wall(ix, iy) {
                surf.set_glyph(ix, iy, glyph, Some(fg), attrs);
            }
        }

        // Score pop-ups
        for p in &self.popups {
            let mut buf = [0u8; 8];
            let text = fmt_buf(&mut buf, format_args!("+{}", p.value));
            let life = p.ttl as f64 / POPUP_STEPS as f64;
            let fg = lerp_rgb(scale_rgb(self.bolt_fg, 0.45), self.bolt_fg, life);
            let y = (p.y - 0.18 * alpha).round() as i32;
            let n = text.chars().count() as i32;
            if y >= 1 && (0..n).all(|k| !self.is_wall(p.x - 1 + k, y)) {
                let attrs = if life > 0.5 { ATTR_BOLD } else { ATTR_DIM };
                surf.draw_text(p.x - 1, y, text, Some(fg), None, attrs);
            }
        }

        self.draw_hud(surf);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(DefenseAnim::new(palette)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// M13: a 90-simulated-minute run must keep the score moving (it used to
    /// freeze around minute 10 once creep hp outgrew the fixed turret DPS).
    #[test]
    fn long_run_keeps_score_changing() {
        let mut anim = DefenseAnim::new("tactical");
        anim.reset_sim(100, 32);
        let steps_per_min = 18 * 60;
        let mut last_score = anim.score;
        let mut max_wave = 0;
        for minute in 1..=90 {
            for _ in 0..steps_per_min {
                anim.step_sim();
                max_wave = max_wave.max(anim.wave);
            }
            if minute % 5 == 0 {
                assert_ne!(
                    anim.score,
                    last_score,
                    "score frozen at {} during minutes {}..{} (wave {})",
                    anim.score,
                    minute - 5,
                    minute,
                    anim.wave
                );
                last_score = anim.score;
            }
            assert!(anim.creeps.iter().all(|c| c.max_hp <= CREEP_MAX_HP));
            assert!(anim.base_hp > 0 && anim.base_hp <= anim.base_max_hp);
        }
        assert!(max_wave <= WAVES_PER_CAMPAIGN);
    }

    #[test]
    fn layout_has_turrets_fort_and_closed_walls() {
        let mut anim = DefenseAnim::new("tactical");
        anim.reset_sim(120, 34);
        assert!(
            anim.turrets.len() >= 4,
            "only {} turrets",
            anim.turrets.len()
        );
        assert!(anim.turrets.iter().any(|t| t.kind == TurretKind::Laser));
        assert!(anim.fort.is_some() && anim.portal.is_some());
        // Every road cell's walls connect: no wall cell is isolated.
        for y in 1..34 {
            for x in 0..120 {
                if anim.is_wall(x, y) {
                    let g = anim.static_layer[y as usize * 120 + x as usize].glyph;
                    assert_ne!(g, '·', "isolated wall at {x},{y}");
                }
            }
        }
    }

    #[test]
    fn glyph_helpers() {
        assert_eq!(dir8(1.0, 0.0), 0);
        assert_eq!(dir8(0.0, 1.0), 2);
        assert_eq!(dir8(-1.0, 0.0), 4);
        assert_eq!(dir8(0.0, -1.0), 6);
        assert_eq!(beam_glyph(10, 0), '─');
        assert_eq!(beam_glyph(0, 5), '│');
        assert_eq!(beam_glyph(4, 2), '╲');
        assert_eq!(beam_glyph(4, -2), '╱');
        assert_eq!(wall_glyph(false, true, true, false), '╭');
        assert_eq!(wall_glyph(true, false, true, false), '│');
    }
}
