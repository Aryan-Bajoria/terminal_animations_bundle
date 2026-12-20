use anim_core::{
    build_oklab_lut, lerp_rgb, smoothstep, tick, AirflowOpts, AnimError, Animation, AnimationMeta,
    Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
};

use super::{resync_seed, run_budgeted, sim_target, SeededRng};

const DUNGEON_SEED: u64 = 0xD046_E041_9A2B_77C3;
/// Max catch-up steps per frame before resyncing (H4).
const DUNGEON_CATCHUP_CAP: u64 = 480;
/// Steps simulated after a resync so the hero is already exploring the new floor.
const DUNGEON_WARMUP: u64 = 12;
/// Upper bound on rooms per floor (L19: room count scales with map area up to this).
const MAX_ROOMS: usize = 36;
/// Upper bound on torch sconces (one per room).
const MAX_TORCHES: usize = MAX_ROOMS;
/// Torch light radius in cells (aspect-corrected distance).
const TORCH_RADIUS: f64 = 8.5;

pub const META: AnimationMeta = AnimationMeta {
    slug: "dungeon",
    title: "Zero-Player Dungeon Crawler",
    description: "Autonomous @ adventurer navigating procedural stone mazes, battling goblin (g) and slime (s) foes with combat sparks while collecting * treasure.",
    modality: "ANSI Character Art + Box Drawing",
    bundle: "gameplay",
    palettes: &["torchlight", "crypt", "emerald"],
    palette_swatches: &[
        [(255, 198, 88), (242, 108, 52), (108, 186, 128)],
        [(112, 224, 255), (176, 114, 244), (242, 212, 112)],
        [(92, 246, 168), (54, 178, 224), (255, 214, 96)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tile {
    Void,
    Wall,
    Floor,
    Door,
    Stairs,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EnemyKind {
    Goblin,
    Slime,
}

#[derive(Clone, Copy)]
struct Enemy {
    kind: EnemyKind,
    x: i32,
    y: i32,
    hp: i32,
    flash_ticks: u8,
    alive: bool,
}

#[derive(Clone, Copy)]
struct Treasure {
    x: i32,
    y: i32,
    value: u32,
    collected: bool,
}

#[derive(Clone, Copy)]
struct Spark {
    x: i32,
    y: i32,
    ttl: u8,
    glyph: char,
    is_gold: bool,
}

#[derive(Clone, Copy)]
struct Room {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Room {
    fn cx(self) -> i32 {
        self.x + self.w / 2
    }
    fn cy(self) -> i32 {
        self.y + self.h / 2
    }
}

struct PaletteSpec {
    wall: [Rgb; 4],
    floor: [Rgb; 3],
    hero: Rgb,
    goblin: Rgb,
    slime: Rgb,
    gold: Rgb,
    spark: Rgb,
    hud: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "crypt" => PaletteSpec {
            wall: [
                (44, 48, 76),
                (76, 86, 134),
                (118, 138, 198),
                (176, 206, 246),
            ],
            floor: [(36, 40, 66), (68, 82, 128), (112, 148, 208)],
            hero: (112, 224, 255),
            goblin: (236, 118, 168),
            slime: (176, 114, 244),
            gold: (242, 212, 112),
            spark: (255, 244, 218),
            hud: (158, 186, 232),
        },
        "emerald" => PaletteSpec {
            wall: [(34, 54, 48), (58, 98, 84), (92, 152, 126), (156, 220, 188)],
            floor: [(28, 46, 42), (56, 94, 82), (96, 158, 132)],
            hero: (92, 246, 168),
            goblin: (246, 132, 86),
            slime: (54, 178, 224),
            gold: (255, 214, 96),
            spark: (244, 255, 210),
            hud: (146, 218, 182),
        },
        _ => PaletteSpec {
            wall: [(58, 46, 42), (108, 78, 56), (168, 116, 68), (232, 176, 98)],
            floor: [(46, 38, 36), (92, 68, 50), (158, 114, 68)],
            hero: (255, 234, 152),
            goblin: (242, 108, 52),
            slime: (108, 186, 128),
            gold: (255, 198, 88),
            spark: (255, 246, 214),
            hud: (224, 182, 118),
        },
    }
}

struct DungeonAnim {
    wall_lut: Vec<Rgb>,
    floor_lut: Vec<Rgb>,
    hero_fg: Rgb,
    goblin_fg: Rgb,
    slime_fg: Rgb,
    gold_fg: Rgb,
    spark_fg: Rgb,
    hud_fg: Rgb,

    cols: usize,
    rows: usize,
    map_w: usize,
    map_h: usize,

    grid: Vec<Tile>,
    wall_glyphs: Vec<char>,
    light_map: Vec<f32>,
    bfs_dist: Vec<i32>,
    bfs_parent: Vec<i32>,
    bfs_queue: Vec<usize>,
    bfs_goal: Vec<bool>,
    rooms: Vec<Room>,
    torches: Vec<(i32, i32, f64)>,
    enemies: Vec<Enemy>,
    treasures: Vec<Treasure>,
    sparks: Vec<Spark>,

    max_treasures: usize,
    max_enemies: usize,
    hero_x: i32,
    hero_y: i32,
    hero_hp: i32,
    hero_max_hp: i32,
    hero_flash: u8,
    gold: u32,
    kills: u32,
    floor_num: u32,
    floor_steps: u64,
    sim_step: u64,
    rng: SeededRng,
}

impl DungeonAnim {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        Self {
            wall_lut: build_oklab_lut(&spec.wall, 32),
            floor_lut: build_oklab_lut(&spec.floor, 24),
            hero_fg: spec.hero,
            goblin_fg: spec.goblin,
            slime_fg: spec.slime,
            gold_fg: spec.gold,
            spark_fg: spec.spark,
            hud_fg: spec.hud,

            cols: 0,
            rows: 0,
            map_w: 0,
            map_h: 0,

            grid: Vec::new(),
            wall_glyphs: Vec::new(),
            light_map: Vec::new(),
            bfs_dist: Vec::new(),
            bfs_parent: Vec::new(),
            bfs_queue: Vec::new(),
            bfs_goal: Vec::new(),
            rooms: Vec::with_capacity(MAX_ROOMS),
            torches: Vec::with_capacity(MAX_TORCHES),
            enemies: Vec::with_capacity(MAX_ROOMS * 2),
            treasures: Vec::with_capacity(MAX_ROOMS * 2),
            sparks: Vec::with_capacity(32),

            max_treasures: 14,
            max_enemies: 12,
            hero_x: 2,
            hero_y: 2,
            hero_hp: 12,
            hero_max_hp: 12,
            hero_flash: 0,
            gold: 0,
            kills: 0,
            floor_num: 1,
            floor_steps: 0,
            sim_step: 0,
            rng: SeededRng::from_seed(DUNGEON_SEED),
        }
    }

    fn reset_sim(&mut self, cols: usize, rows: usize) {
        self.cols = cols;
        self.rows = rows;
        self.map_w = cols.max(1);
        self.map_h = rows.saturating_sub(1).max(1);
        let len = self.map_w * self.map_h;

        self.grid.resize(len, Tile::Void);
        self.wall_glyphs.resize(len, ' ');
        self.light_map.resize(len, 0.0);
        self.bfs_dist.resize(len, -1);
        self.bfs_parent.resize(len, -1);
        self.bfs_queue.resize(len, 0);
        self.bfs_goal.resize(len, false);

        self.hero_hp = 12;
        self.hero_max_hp = 12;
        self.hero_flash = 0;
        self.gold = 0;
        self.kills = 0;
        self.floor_num = 1;
        self.floor_steps = 0;
        self.sim_step = 0;
        self.rng = SeededRng::from_seed(DUNGEON_SEED ^ ((cols as u64) << 16) ^ (rows as u64));
        self.generate_floor();
    }

    /// Rebuilds the map for a new size (or a resync) while keeping the run's HUD
    /// stats, so a resize looks like descending to a fresh floor. With `resync_step`
    /// the floor is regenerated deterministically for that step (H4).
    fn regen_keep_stats(&mut self, cols: usize, rows: usize, resync_step: Option<u64>) {
        let (gold, kills, floor_num) = (self.gold, self.kills, self.floor_num);
        let had_run = self.cols != 0;
        self.reset_sim(cols, rows);
        if let Some(step) = resync_step {
            self.rng = SeededRng::from_seed(resync_seed(DUNGEON_SEED, cols, rows, step));
            self.generate_floor();
            self.sim_step = step;
        }
        if had_run {
            self.gold = gold;
            self.kills = kills;
            self.floor_num = floor_num.saturating_add(1);
        }
    }

    fn idx(&self, x: i32, y: i32) -> Option<usize> {
        if x >= 0 && y >= 0 && (x as usize) < self.map_w && (y as usize) < self.map_h {
            Some(y as usize * self.map_w + x as usize)
        } else {
            None
        }
    }

    fn is_walkable(&self, x: i32, y: i32) -> bool {
        matches!(
            self.idx(x, y).map(|i| self.grid[i]),
            Some(Tile::Floor | Tile::Door | Tile::Stairs)
        )
    }

    fn generate_floor(&mut self) {
        self.grid.fill(Tile::Void);
        self.wall_glyphs.fill(' ');
        self.rooms.clear();
        self.torches.clear();
        self.enemies.clear();
        self.treasures.clear();
        self.sparks.clear();
        self.floor_steps = 0;

        let w = self.map_w as i32;
        let h = self.map_h as i32;
        if w < 8 || h < 5 {
            for y in 0..h {
                for x in 0..w {
                    let i = y as usize * self.map_w + x as usize;
                    let border = x == 0 || y == 0 || x == w - 1 || y == h - 1;
                    self.grid[i] = if border { Tile::Wall } else { Tile::Floor };
                }
            }
            self.hero_x = w / 2;
            self.hero_y = h / 2;
            self.compute_wall_glyphs();
            return;
        }

        // L19: room count (and the per-floor content caps) scale with map area.
        let target_rooms = ((w * h) / 220).clamp(4, MAX_ROOMS as i32) as usize;
        self.max_treasures = (target_rooms * 3 / 2).max(14);
        self.max_enemies = (target_rooms * 6 / 5).max(12);
        let max_rw = (w / 4).clamp(5, 15);
        let max_rh = (h / 3).clamp(4, 9);

        for _ in 0..(target_rooms * 8).max(64) {
            if self.rooms.len() >= target_rooms {
                break;
            }
            let rw = 4 + self.rng.gen_index((max_rw - 3).max(1) as usize) as i32;
            let rh = 3 + self.rng.gen_index((max_rh - 2).max(1) as usize) as i32;
            if w - rw - 2 <= 1 || h - rh - 2 <= 1 {
                continue;
            }
            let rx = 1 + self.rng.gen_index((w - rw - 2) as usize) as i32;
            let ry = 1 + self.rng.gen_index((h - rh - 2) as usize) as i32;

            let overlaps = self.rooms.iter().any(|r| {
                rx < r.x + r.w + 2 && rx + rw + 2 > r.x && ry < r.y + r.h + 2 && ry + rh + 2 > r.y
            });
            if !overlaps {
                let room = Room {
                    x: rx,
                    y: ry,
                    w: rw,
                    h: rh,
                };
                for y in ry..(ry + rh) {
                    for x in rx..(rx + rw) {
                        if let Some(i) = self.idx(x, y) {
                            self.grid[i] = Tile::Floor;
                        }
                    }
                }
                self.rooms.push(room);
            }
        }

        if self.rooms.is_empty() {
            let room = Room {
                x: 2,
                y: 2,
                w: (w - 4).max(3),
                h: (h - 4).max(3),
            };
            for y in room.y..(room.y + room.h) {
                for x in room.x..(room.x + room.w) {
                    if let Some(i) = self.idx(x, y) {
                        self.grid[i] = Tile::Floor;
                    }
                }
            }
            self.rooms.push(room);
        }

        // Connect consecutive rooms with L-shaped corridors
        for r_idx in 1..self.rooms.len() {
            let prev = self.rooms[r_idx - 1];
            let curr = self.rooms[r_idx];
            let (mut x, mut y) = (prev.cx(), prev.cy());
            let (tx, ty) = (curr.cx(), curr.cy());
            let horiz_first = (self.rng.next_u64() & 1) == 0;
            if horiz_first {
                while x != tx {
                    if let Some(i) = self.idx(x, y) {
                        self.grid[i] = Tile::Floor;
                    }
                    x += if tx > x { 1 } else { -1 };
                }
                while y != ty {
                    if let Some(i) = self.idx(x, y) {
                        self.grid[i] = Tile::Floor;
                    }
                    y += if ty > y { 1 } else { -1 };
                }
            } else {
                while y != ty {
                    if let Some(i) = self.idx(x, y) {
                        self.grid[i] = Tile::Floor;
                    }
                    y += if ty > y { 1 } else { -1 };
                }
                while x != tx {
                    if let Some(i) = self.idx(x, y) {
                        self.grid[i] = Tile::Floor;
                    }
                    x += if tx > x { 1 } else { -1 };
                }
            }
            if let Some(i) = self.idx(tx, ty) {
                self.grid[i] = Tile::Floor;
            }
        }

        // Surround floor cells with stone walls
        for y in 0..h {
            for x in 0..w {
                let Some(i) = self.idx(x, y) else { continue };
                if self.grid[i] != Tile::Void {
                    continue;
                }
                let mut touches_floor = false;
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        if let Some(ni) = self.idx(x + dx, y + dy) {
                            if self.grid[ni] == Tile::Floor {
                                touches_floor = true;
                                break;
                            }
                        }
                    }
                    if touches_floor {
                        break;
                    }
                }
                if touches_floor {
                    self.grid[i] = Tile::Wall;
                }
            }
        }

        // Place occasional doors at narrow corridor choke points
        for y in 1..(h - 1) {
            for x in 1..(w - 1) {
                let Some(i) = self.idx(x, y) else { continue };
                if self.grid[i] != Tile::Floor {
                    continue;
                }
                let n = self.grid[self.idx(x, y - 1).unwrap_or(0)] == Tile::Wall;
                let s = self.grid[self.idx(x, y + 1).unwrap_or(0)] == Tile::Wall;
                let e = self.grid[self.idx(x + 1, y).unwrap_or(0)] == Tile::Wall;
                let we = self.grid[self.idx(x - 1, y).unwrap_or(0)] == Tile::Wall;
                if ((n && s && !e && !we) || (e && we && !n && !s)) && self.rng.gen_index(11) == 0 {
                    self.grid[i] = Tile::Door;
                }
            }
        }

        self.compute_wall_glyphs();

        // Hero starts in first room; stairs in last room
        let start_room = self.rooms[0];
        self.hero_x = start_room.cx();
        self.hero_y = start_room.cy();

        let last_room = self.rooms[self.rooms.len() - 1];
        if let Some(si) = self.idx(last_room.cx(), last_room.cy()) {
            self.grid[si] = Tile::Stairs;
        }

        // Add wall sconces (torches) & treasures & enemies in rooms
        for (r_idx, &room) in self.rooms.iter().enumerate() {
            if self.torches.len() < MAX_TORCHES {
                let phase = self.rng.gen_f64() * std::f64::consts::TAU;
                self.torches.push((room.x, room.y, phase));
            }
            if r_idx == 0 {
                continue;
            }
            // Spawn 1-2 treasures per room
            let t_count = 1 + self.rng.gen_index(2);
            for _ in 0..t_count {
                if self.treasures.len() >= self.max_treasures {
                    break;
                }
                let tx = room.x + self.rng.gen_index(room.w as usize) as i32;
                let ty = room.y + self.rng.gen_index(room.h as usize) as i32;
                if (tx == self.hero_x && ty == self.hero_y)
                    || self.idx(tx, ty).map(|i| self.grid[i]) == Some(Tile::Stairs)
                {
                    continue;
                }
                if !self.treasures.iter().any(|t| t.x == tx && t.y == ty) {
                    self.treasures.push(Treasure {
                        x: tx,
                        y: ty,
                        value: 10 + (self.rng.gen_index(3) as u32) * 5,
                        collected: false,
                    });
                }
            }

            // Spawn 1-2 enemies per room
            let e_count = 1 + self.rng.gen_index(2);
            for _ in 0..e_count {
                if self.enemies.len() >= self.max_enemies {
                    break;
                }
                let ex = room.x + self.rng.gen_index(room.w as usize) as i32;
                let ey = room.y + self.rng.gen_index(room.h as usize) as i32;
                if (ex - self.hero_x).abs() + (ey - self.hero_y).abs() <= 2 {
                    continue;
                }
                if !self.enemies.iter().any(|e| e.x == ex && e.y == ey) {
                    let kind = if self.rng.gen_index(2) == 0 {
                        EnemyKind::Goblin
                    } else {
                        EnemyKind::Slime
                    };
                    self.enemies.push(Enemy {
                        kind,
                        x: ex,
                        y: ey,
                        hp: if kind == EnemyKind::Goblin { 2 } else { 3 },
                        flash_ticks: 0,
                        alive: true,
                    });
                }
            }
        }
    }

    fn compute_wall_glyphs(&mut self) {
        let w = self.map_w as i32;
        let h = self.map_h as i32;
        for y in 0..h {
            for x in 0..w {
                let Some(i) = self.idx(x, y) else { continue };
                if self.grid[i] != Tile::Wall {
                    continue;
                }
                let is_wall = |nx: i32, ny: i32| -> bool {
                    self.idx(nx, ny).map(|ni| self.grid[ni]) == Some(Tile::Wall)
                };
                let n = is_wall(x, y - 1);
                let s = is_wall(x, y + 1);
                let e = is_wall(x + 1, y);
                let we = is_wall(x - 1, y);
                let mask = (n as u8) | ((e as u8) << 1) | ((s as u8) << 2) | ((we as u8) << 3);
                self.wall_glyphs[i] = match mask {
                    0 => '▓',
                    1 | 4 | 5 => '│',
                    2 | 8 | 10 => '─',
                    3 => '└',
                    6 => '┌',
                    9 => '┘',
                    12 => '┐',
                    7 => '├',
                    11 => '┴',
                    13 => '┤',
                    14 => '┬',
                    15 => '┼',
                    _ => '▒',
                };
            }
        }
    }

    fn spawn_spark(&mut self, x: i32, y: i32, glyph: char, is_gold: bool) {
        if self.sparks.len() >= 32 {
            self.sparks.remove(0);
        }
        self.sparks.push(Spark {
            x,
            y,
            ttl: 3,
            glyph,
            is_gold,
        });
    }

    fn bfs_next_step(&mut self) -> Option<(i32, i32)> {
        let start_idx = self.idx(self.hero_x, self.hero_y)?;
        self.bfs_dist.fill(-1);
        self.bfs_parent.fill(-1);

        let mut head = 0usize;
        let mut tail = 0usize;
        self.bfs_dist[start_idx] = 0;
        self.bfs_queue[tail] = start_idx;
        tail += 1;

        let all_cleared =
            self.treasures.iter().all(|t| t.collected) && self.enemies.iter().all(|e| !e.alive);

        self.bfs_goal.fill(false);
        if !all_cleared {
            for t in &self.treasures {
                if !t.collected {
                    if let Some(i) = self.idx(t.x, t.y) {
                        self.bfs_goal[i] = true;
                    }
                }
            }
            for e in &self.enemies {
                if e.alive {
                    if let Some(i) = self.idx(e.x, e.y) {
                        self.bfs_goal[i] = true;
                    }
                }
            }
        }

        let mut goal_idx: Option<usize> = None;
        let dirs = [(1, 0), (-1, 0), (0, 1), (0, -1)];

        while head < tail {
            let cur = self.bfs_queue[head];
            head += 1;
            let cx = (cur % self.map_w) as i32;
            let cy = (cur / self.map_w) as i32;

            if cur != start_idx {
                let is_goal = if all_cleared {
                    self.grid[cur] == Tile::Stairs
                } else {
                    self.bfs_goal[cur]
                };
                if is_goal {
                    goal_idx = Some(cur);
                    break;
                }
            }

            let d = self.bfs_dist[cur];
            for &(dx, dy) in &dirs {
                let nx = cx + dx;
                let ny = cy + dy;
                if !self.is_walkable(nx, ny) {
                    continue;
                }
                let Some(ni) = self.idx(nx, ny) else { continue };
                if self.bfs_dist[ni] == -1 {
                    self.bfs_dist[ni] = d + 1;
                    self.bfs_parent[ni] = cur as i32;
                    if tail < self.bfs_queue.len() {
                        self.bfs_queue[tail] = ni;
                        tail += 1;
                    }
                }
            }
        }

        let mut step_idx = goal_idx?;
        while self.bfs_parent[step_idx] != start_idx as i32 {
            let p = self.bfs_parent[step_idx];
            if p < 0 {
                return None;
            }
            step_idx = p as usize;
        }
        Some((
            (step_idx % self.map_w) as i32,
            (step_idx / self.map_w) as i32,
        ))
    }

    fn step_sim(&mut self) {
        self.sim_step += 1;
        self.floor_steps += 1;
        if self.hero_flash > 0 {
            self.hero_flash -= 1;
        }
        for s in &mut self.sparks {
            if s.ttl > 0 {
                s.ttl -= 1;
            }
        }
        self.sparks.retain(|s| s.ttl > 0);

        for e in &mut self.enemies {
            if e.flash_ticks > 0 {
                e.flash_ticks -= 1;
            }
        }

        // Check if adjacent to an alive enemy -> attack
        let mut hit_idx: Option<usize> = None;
        for (i, e) in self.enemies.iter().enumerate() {
            if e.alive && (e.x - self.hero_x).abs() + (e.y - self.hero_y).abs() == 1 {
                hit_idx = Some(i);
                break;
            }
        }

        if let Some(i) = hit_idx {
            self.enemies[i].hp -= 1;
            self.enemies[i].flash_ticks = 3;
            self.hero_flash = 2;
            let ex = self.enemies[i].x;
            let ey = self.enemies[i].y;
            self.spawn_spark(ex, ey, '✦', false);
            self.spawn_spark((ex + self.hero_x) / 2, (ey + self.hero_y) / 2, '*', false);
            if self.enemies[i].hp <= 0 {
                self.enemies[i].alive = false;
                self.kills = self.kills.saturating_add(1);
                self.gold = self.gold.saturating_add(15);
                self.spawn_spark(ex, ey, '+', true);
                if self.hero_hp < self.hero_max_hp && self.kills.is_multiple_of(2) {
                    self.hero_hp += 1;
                }
            }
        } else if let Some((nx, ny)) = self.bfs_next_step() {
            let blocked_by_enemy = self
                .enemies
                .iter()
                .any(|e| e.alive && e.x == nx && e.y == ny);
            if !blocked_by_enemy {
                self.hero_x = nx;
                self.hero_y = ny;
            }
        } else if self.floor_steps > 24 {
            // Unreachable remainder or cleared: descend
            self.floor_num = self.floor_num.saturating_add(1);
            self.generate_floor();
            return;
        }

        // Collect treasure
        let hx = self.hero_x;
        let hy = self.hero_y;
        let mut collected_val = 0u32;
        for t in &mut self.treasures {
            if !t.collected && t.x == hx && t.y == hy {
                t.collected = true;
                collected_val = collected_val.saturating_add(t.value);
            }
        }
        if collected_val > 0 {
            self.gold = self.gold.saturating_add(collected_val);
            self.spawn_spark(hx, hy, '✧', true);
        }

        // Descend stairs if cleared or floor took too long
        let all_cleared =
            self.treasures.iter().all(|t| t.collected) && self.enemies.iter().all(|e| !e.alive);
        if (all_cleared && self.idx(hx, hy).map(|i| self.grid[i]) == Some(Tile::Stairs))
            || self.floor_steps > 220
        {
            self.floor_num = self.floor_num.saturating_add(1);
            self.hero_hp = (self.hero_hp + 2).min(self.hero_max_hp);
            self.generate_floor();
            return;
        }

        // Enemies take turns
        for i in 0..self.enemies.len() {
            if !self.enemies[i].alive {
                continue;
            }
            let e = self.enemies[i];
            if e.kind == EnemyKind::Slime && (self.sim_step % 2 == 1) {
                continue;
            }
            let dist = (e.x - self.hero_x).abs() + (e.y - self.hero_y).abs();
            if dist == 1 {
                if self.rng.gen_index(3) == 0 {
                    self.hero_hp = (self.hero_hp - 1).max(3);
                    self.hero_flash = 2;
                    self.spawn_spark(self.hero_x, self.hero_y, '*', false);
                }
                continue;
            }
            if dist <= 8 {
                let dx = (self.hero_x - e.x).signum();
                let dy = (self.hero_y - e.y).signum();
                let candidates = if (self.hero_x - e.x).abs() > (self.hero_y - e.y).abs() {
                    [(e.x + dx, e.y), (e.x, e.y + dy)]
                } else {
                    [(e.x, e.y + dy), (e.x + dx, e.y)]
                };
                for &(cx, cy) in &candidates {
                    if self.is_walkable(cx, cy)
                        && !(cx == self.hero_x && cy == self.hero_y)
                        && !self
                            .enemies
                            .iter()
                            .enumerate()
                            .any(|(j, o)| j != i && o.alive && o.x == cx && o.y == cy)
                    {
                        self.enemies[i].x = cx;
                        self.enemies[i].y = cy;
                        break;
                    }
                }
            }
        }
    }
}

impl Animation for DungeonAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 4 || surf.rows < 3 {
            return;
        }

        if self.cols != surf.cols || self.rows != surf.rows {
            self.regen_keep_stats(surf.cols, surf.rows, None);
        }

        let target_step = sim_target(t, 9.0, 0);
        if target_step < self.sim_step {
            self.reset_sim(surf.cols, surf.rows);
        }
        if target_step - self.sim_step > DUNGEON_CATCHUP_CAP {
            // H4: floors are independent, so regenerate one deterministically for
            // this step instead of replaying the whole debt.
            self.regen_keep_stats(surf.cols, surf.rows, Some(target_step - DUNGEON_WARMUP));
        }
        let catchup = (target_step - self.sim_step).min(DUNGEON_CATCHUP_CAP);
        run_budgeted(catchup, || self.step_sim());

        // Row 0: Transparent HUD
        let alive_foes = self.enemies.iter().filter(|e| e.alive).count();
        let hp_filled = ((self.hero_hp * 6) / self.hero_max_hp.max(1)).clamp(0, 6) as usize;
        let mut hud_buf = [0u8; 96];
        let hud_str = {
            use std::io::Write;
            let mut cursor = std::io::Cursor::new(&mut hud_buf[..]);
            let _ = write!(
                cursor,
                "FLR {:02}  HP [{}{}]  GOLD {:04}  FOES {}",
                self.floor_num,
                &"██████"[..hp_filled * 3],
                &"░░░░░░"[..(6 - hp_filled) * 3],
                self.gold,
                alive_foes
            );
            let len = cursor.position() as usize;
            std::str::from_utf8(&hud_buf[..len]).unwrap_or("")
        };
        let hud_x = ((surf.cols as i32 - hud_str.chars().count() as i32) / 2).max(1);
        surf.draw_text(hud_x, 0, hud_str, Some(self.hud_fg), None, ATTR_NORMAL);

        let w_max = self.wall_lut.len() - 1;
        let f_max = self.floor_lut.len() - 1;

        // L1: stamp hero lantern + each torch into a preallocated light_map over only
        // their bounded influence boxes (O(torches) instead of O(cells * torches)),
        // and evaluate each torch's sin() flicker once per frame.
        self.light_map.fill(0.0);
        let mw = self.map_w as i32;
        let mh = self.map_h as i32;

        // Hero lantern (radius 12.5, y scaled by 1.8 -> |dy| <= 6)
        let hx0 = (self.hero_x - 12).max(0);
        let hx1 = (self.hero_x + 12).min(mw - 1);
        let hy0 = (self.hero_y - 7).max(0);
        let hy1 = (self.hero_y + 7).min(mh - 1);
        for y in hy0..=hy1 {
            let dy = ((y - self.hero_y) as f64) * 1.8;
            let dy2 = dy * dy;
            let row = y as usize * self.map_w;
            for x in hx0..=hx1 {
                let dx = (x - self.hero_x) as f64;
                let d2 = dx * dx + dy2;
                if d2 < 12.5 * 12.5 {
                    let l = ((1.0 - smoothstep(2.0, 12.5, d2.sqrt())) * 0.95) as f32;
                    self.light_map[row + x as usize] = l;
                }
            }
        }

        // Wall torches (radius TORCH_RADIUS=8.5, y scaled by 1.8 -> |dy| <= 4)
        let r_sq = TORCH_RADIUS * TORCH_RADIUS;
        for &(tx, ty, phase) in &self.torches {
            let flicker = 0.85 + 0.15 * (t * 7.5 + phase).sin();
            let scale = 0.72 * flicker;
            let tx0 = (tx - 8).max(0);
            let tx1 = (tx + 8).min(mw - 1);
            let ty0 = (ty - 4).max(0);
            let ty1 = (ty + 4).min(mh - 1);
            for y in ty0..=ty1 {
                let tdy = ((y - ty) as f64) * 1.8;
                let tdy2 = tdy * tdy;
                let row = y as usize * self.map_w;
                for x in tx0..=tx1 {
                    let tdx = (x - tx) as f64;
                    let d2 = tdx * tdx + tdy2;
                    if d2 < r_sq {
                        let tl = ((1.0 - smoothstep(1.0, TORCH_RADIUS, d2.sqrt())) * scale) as f32;
                        let cell = &mut self.light_map[row + x as usize];
                        if tl > *cell {
                            *cell = tl;
                        }
                    }
                }
            }
        }

        for y in 0..mh {
            let sy = y + 1;
            let row = y as usize * self.map_w;
            for x in 0..mw {
                let i = row + x as usize;
                let tile = self.grid[i];
                if tile == Tile::Void {
                    continue;
                }
                let light = self.light_map[i] as f64;

                match tile {
                    Tile::Wall => {
                        let l_norm = (0.14 + light * 0.86).clamp(0.0, 1.0);
                        let fg = self.wall_lut[((l_norm * w_max as f64) as usize).min(w_max)];
                        let attrs = if light > 0.62 {
                            ATTR_BOLD
                        } else if light > 0.25 {
                            ATTR_NORMAL
                        } else {
                            ATTR_DIM
                        };
                        surf.set_glyph(x, sy, self.wall_glyphs[i], Some(fg), attrs);
                    }
                    Tile::Floor => {
                        if light > 0.08 {
                            let fg = self.floor_lut[((light * f_max as f64) as usize).min(f_max)];
                            let ch = if light > 0.55 { '·' } else { '.' };
                            let attrs = if light > 0.45 { ATTR_NORMAL } else { ATTR_DIM };
                            surf.set_glyph(x, sy, ch, Some(fg), attrs);
                        }
                    }
                    Tile::Door => {
                        let l_norm = (0.25 + light * 0.75).clamp(0.0, 1.0);
                        let fg = self.wall_lut[((l_norm * w_max as f64) as usize).min(w_max)];
                        surf.set_glyph(
                            x,
                            sy,
                            '+',
                            Some(fg),
                            if light > 0.4 { ATTR_NORMAL } else { ATTR_DIM },
                        );
                    }
                    Tile::Stairs => {
                        surf.set_glyph(x, sy, '>', Some(self.gold_fg), ATTR_BOLD);
                    }
                    Tile::Void => {}
                }
            }
        }

        // Draw flickering wall torches
        for &(tx, ty, phase) in &self.torches {
            let flicker = 0.5 + 0.5 * (t * 9.0 + phase).sin();
            let ch = if flicker > 0.55 { '✧' } else { '*' };
            surf.set_glyph(
                tx,
                ty + 1,
                ch,
                Some(self.gold_fg),
                if flicker > 0.5 {
                    ATTR_BOLD
                } else {
                    ATTR_NORMAL
                },
            );
        }

        // Draw treasures
        let twinkle_tick = tick(t, 4.0);
        for tr in &self.treasures {
            if !tr.collected {
                let twinkle = twinkle_tick.wrapping_add(tr.x).wrapping_add(tr.y) & 3 == 0;
                surf.set_glyph(
                    tr.x,
                    tr.y + 1,
                    if twinkle { '✦' } else { '*' },
                    Some(self.gold_fg),
                    ATTR_BOLD,
                );
            }
        }

        // Draw enemies
        for e in &self.enemies {
            if !e.alive {
                continue;
            }
            let (ch, base_fg) = match e.kind {
                EnemyKind::Goblin => ('g', self.goblin_fg),
                EnemyKind::Slime => ('s', self.slime_fg),
            };
            let fg = if e.flash_ticks > 0 {
                lerp_rgb(base_fg, self.spark_fg, 0.8)
            } else {
                base_fg
            };
            let attrs = if e.flash_ticks > 0 {
                ATTR_BOLD
            } else {
                ATTR_NORMAL
            };
            surf.set_glyph(e.x, e.y + 1, ch, Some(fg), attrs);
        }

        // Draw hero
        let hero_fg = if self.hero_flash > 0 {
            self.spark_fg
        } else {
            self.hero_fg
        };
        surf.set_glyph(self.hero_x, self.hero_y + 1, '@', Some(hero_fg), ATTR_BOLD);

        // Draw combat / pickup sparks
        for sp in &self.sparks {
            let fg = if sp.is_gold {
                self.gold_fg
            } else {
                self.spark_fg
            };
            surf.set_glyph(sp.x, sp.y + 1, sp.glyph, Some(fg), ATTR_BOLD);
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(DungeonAnim::new(palette)))
}
