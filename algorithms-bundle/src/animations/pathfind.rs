//! Pathfinding race: a seeded maze or open field with weighted terrain (plain, forest,
//! water) is searched by A*, Dijkstra, BFS and greedy best-first in rotation. On wide
//! terminals two algorithms race side by side on the same map.
//!
//! The open-set frontier glows, closed cells shade by g-cost through a gradient, and the
//! node being expanded flashes. When the goal is popped the path is traced back from the
//! goal in heavy box drawing, then a runner travels along it. Everything advances in fixed
//! 30 Hz steps with capped catch-up, and the runner interpolates between steps.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, scale_rgb, tick, value_noise2d, AirflowOpts, AnimError,
    Animation, AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL, TICK_PERIOD,
};

use super::util::{resync_seed, run_budgeted, sim_target, SeededRng};

const RATE: f64 = 30.0;
const REVEAL_STEPS: u32 = 24;
/// Steps a full-map flood should take (~8 s); expansions per step scale with map size.
const SEARCH_TARGET_STEPS: usize = 240;
const TRACE_STEPS: u32 = 30;
const HOLD_STEPS: u32 = 66;
/// Safety stop for a round's search phase.
const SEARCH_MAX_STEPS: u32 = 2400;
const CATCHUP_CAP: u64 = 600;
const NONE: u32 = u32::MAX;

pub const META: AnimationMeta = AnimationMeta {
    slug: "pathfind",
    title: "Pathfinding Search Race",
    description: "A*, Dijkstra, BFS and greedy best-first search flood seeded mazes and weighted terrain fields, their glowing frontiers spreading over g-cost-shaded explored cells until the goal is found, the path is traced back in heavy box drawing and a runner sprints along it, two algorithms racing side by side on wide screens.",
    modality: "ANSI Character Art + Box Drawing Paths",
    bundle: "algorithms",
    palettes: &["neon", "topo", "infrared"],
    palette_swatches: &[
        [(70, 236, 255), (176, 80, 255), (255, 214, 92)],
        [(126, 196, 92), (232, 170, 70), (220, 64, 52)],
        [(255, 250, 220), (230, 70, 50), (80, 210, 255)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Algo {
    AStar,
    Dijkstra,
    Bfs,
    Greedy,
}

impl Algo {
    fn name(self) -> &'static str {
        match self {
            Algo::AStar => "A*",
            Algo::Dijkstra => "DIJKSTRA",
            Algo::Bfs => "BFS",
            Algo::Greedy => "GREEDY",
        }
    }
    fn formula(self) -> &'static str {
        match self {
            Algo::AStar => "f=g+h",
            Algo::Dijkstra => "f=g",
            Algo::Bfs => "FIFO",
            Algo::Greedy => "f=h",
        }
    }
}

const SINGLE_ORDER: [Algo; 4] = [Algo::AStar, Algo::Dijkstra, Algo::Bfs, Algo::Greedy];
const PAIRS: [(Algo, Algo); 4] = [
    (Algo::AStar, Algo::Dijkstra),
    (Algo::Greedy, Algo::Bfs),
    (Algo::AStar, Algo::Greedy),
    (Algo::Dijkstra, Algo::Bfs),
];

struct Pal {
    wall: Rgb,
    plain: Rgb,
    forest: Rgb,
    water: Rgb,
    closed: [Rgb; 3],
    frontier: Rgb,
    current: Rgb,
    path: Rgb,
    runner: Rgb,
    start: Rgb,
    goal: Rgb,
    hud: Rgb,
    text: Rgb,
}

fn palette(name: &str) -> Pal {
    match name {
        "topo" => Pal {
            wall: (122, 104, 86),
            plain: (128, 122, 104),
            forest: (92, 160, 78),
            water: (82, 140, 200),
            closed: [(60, 110, 72), (176, 176, 80), (226, 140, 66)],
            frontier: (255, 236, 150),
            current: (255, 255, 240),
            path: (232, 64, 52),
            runner: (255, 255, 255),
            start: (110, 220, 255),
            goal: (255, 92, 72),
            hud: (236, 190, 100),
            text: (160, 148, 124),
        },
        "infrared" => Pal {
            wall: (78, 72, 96),
            plain: (104, 96, 122),
            forest: (120, 150, 110),
            water: (90, 120, 190),
            closed: [(70, 20, 110), (196, 44, 60), (250, 170, 50)],
            frontier: (255, 248, 210),
            current: (255, 255, 255),
            path: (80, 214, 255),
            runner: (200, 255, 255),
            start: (130, 255, 170),
            goal: (255, 230, 90),
            hud: (255, 140, 80),
            text: (150, 136, 160),
        },
        _ => Pal {
            wall: (70, 84, 130),
            plain: (90, 104, 140),
            forest: (60, 190, 120),
            water: (60, 130, 230),
            closed: [(56, 40, 150), (150, 64, 230), (240, 90, 200)],
            frontier: (80, 240, 255),
            current: (255, 255, 255),
            path: (255, 214, 92),
            runner: (255, 255, 255),
            start: (120, 255, 160),
            goal: (255, 90, 120),
            hud: (90, 230, 255),
            text: (130, 140, 180),
        },
    }
}

struct Map {
    w: usize,
    h: usize,
    wall: Vec<bool>,
    interior: Vec<bool>,
    weight: Vec<u8>,
    start: usize,
    goal: usize,
    open_cells: usize,
    maze: bool,
}

impl Map {
    fn neighbors(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        let (x, y) = (i % self.w, i / self.w);
        let w = self.w;
        [
            (y > 0).then(|| i - w),
            (x + 1 < w).then_some(i + 1),
            (y + 1 < self.h).then_some(i + w),
            (x > 0).then(|| i - 1),
        ]
        .into_iter()
        .flatten()
        .filter(move |&n| !self.wall[n])
    }

    fn h(&self, i: usize) -> u32 {
        let (x, y) = ((i % self.w) as i64, (i / self.w) as i64);
        let (gx, gy) = ((self.goal % self.w) as i64, (self.goal / self.w) as i64);
        ((x - gx).abs() + (y - gy).abs()) as u32
    }

    fn generate(w: usize, h: usize, seed: u64, maze: bool) -> Map {
        let n = w * h;
        let mut rng = SeededRng::from_seed(seed);
        let mut wall = vec![false; n];
        let s = (seed & 0x7fff) as i32;
        if maze && w >= 5 && h >= 5 {
            wall.iter_mut().for_each(|c| *c = true);
            let (mw, mh) = ((w - 1) / 2, (h - 1) / 2);
            let mut seen = vec![false; mw * mh];
            let mut stack = vec![(0usize, 0usize)];
            seen[0] = true;
            wall[w + 1] = false;
            while let Some(&(cx, cy)) = stack.last() {
                let mut opts = [(0usize, 0usize); 4];
                let mut k = 0;
                if cx > 0 && !seen[cy * mw + cx - 1] {
                    opts[k] = (cx - 1, cy);
                    k += 1;
                }
                if cx + 1 < mw && !seen[cy * mw + cx + 1] {
                    opts[k] = (cx + 1, cy);
                    k += 1;
                }
                if cy > 0 && !seen[(cy - 1) * mw + cx] {
                    opts[k] = (cx, cy - 1);
                    k += 1;
                }
                if cy + 1 < mh && !seen[(cy + 1) * mw + cx] {
                    opts[k] = (cx, cy + 1);
                    k += 1;
                }
                if k == 0 {
                    stack.pop();
                    continue;
                }
                let (nx, ny) = opts[rng.gen_index(k)];
                seen[ny * mw + nx] = true;
                let (ax, ay) = (2 * cx + 1, 2 * cy + 1);
                let (bx, by) = (2 * nx + 1, 2 * ny + 1);
                wall[by * w + bx] = false;
                wall[((ay + by) / 2) * w + (ax + bx) / 2] = false;
                stack.push((nx, ny));
            }
            // Braid: knock out some walls between corridors to create loops.
            for y in 1..h - 1 {
                for x in 1..w - 1 {
                    let i = y * w + x;
                    if !wall[i] || (x + y) % 2 == 0 {
                        continue;
                    }
                    let horiz = !wall[i - 1] && !wall[i + 1];
                    let vert = !wall[i - w] && !wall[i + w];
                    if (horiz || vert) && rng.gen_f64() < 0.14 {
                        wall[i] = false;
                    }
                }
            }
        } else {
            for y in 0..h {
                for x in 0..w {
                    let v = value_noise2d(x as f64 * 0.16, y as f64 * 0.3, s);
                    let v2 = value_noise2d(x as f64 * 0.5, y as f64 * 0.9, s + 17);
                    wall[y * w + x] = v * 0.8 + v2 * 0.2 > 0.66;
                }
            }
            // A few straight barrier walls with gaps.
            let bars = (w / 16).max(1);
            for b in 0..bars {
                let x = (b * 2 + 1) * w / (bars * 2) + rng.gen_index(3);
                let gap = rng.gen_index(h);
                let gap2 = rng.gen_index(h);
                for y in 0..h {
                    let open =
                        (y as i64 - gap as i64).abs() <= 1 || (y as i64 - gap2 as i64).abs() <= 1;
                    if x < w && !open {
                        wall[y * w + x] = true;
                    }
                }
            }
        }
        let mut weight = vec![1u8; n];
        for y in 0..h {
            for x in 0..w {
                let v = value_noise2d(x as f64 * 0.12 + 40.0, y as f64 * 0.22, s + 5);
                weight[y * w + x] = if v > 0.78 {
                    5
                } else if v > 0.62 {
                    3
                } else {
                    1
                };
            }
        }
        // Start on the left, goal on the right among cells reachable from the start.
        let pick = |wall: &[bool], col_lo: usize, col_hi: usize, ty: usize| -> Option<usize> {
            let mut best = None;
            let mut best_d = i64::MAX;
            for y in 0..h {
                for x in col_lo..col_hi.min(w) {
                    let i = y * w + x;
                    if !wall[i] {
                        let d = (y as i64 - ty as i64).abs() + x as i64 - col_lo as i64;
                        if d < best_d {
                            best_d = d;
                            best = Some(i);
                        }
                    }
                }
            }
            best
        };
        let ty = rng.gen_index(h);
        let start = pick(&wall, 0, (w / 4).max(1), ty).unwrap_or_else(|| {
            wall[0] = false;
            0
        });
        wall[start] = false;
        weight[start] = 1;
        // Flood from the start; the goal is the reachable cell farthest right near a random row.
        let mut dist = vec![u32::MAX; n];
        let mut q = std::collections::VecDeque::new();
        dist[start] = 0;
        q.push_back(start);
        let mut open_cells = 0;
        while let Some(i) = q.pop_front() {
            open_cells += 1;
            let (x, y) = (i % w, i / w);
            let cand = [
                (y > 0).then(|| i - w),
                (x + 1 < w).then_some(i + 1),
                (y + 1 < h).then_some(i + w),
                (x > 0).then(|| i - 1),
            ];
            for nb in cand.into_iter().flatten() {
                if !wall[nb] && dist[nb] == u32::MAX {
                    dist[nb] = dist[i] + 1;
                    q.push_back(nb);
                }
            }
        }
        let gy = rng.gen_index(h) as i64;
        let mut goal = start;
        let mut best = i64::MIN;
        for (i, &d) in dist.iter().enumerate() {
            if d != u32::MAX {
                let score = (i % w) as i64 * 4 - ((i / w) as i64 - gy).abs();
                if score > best {
                    best = score;
                    goal = i;
                }
            }
        }
        weight[goal] = 1;
        // Unreachable pockets become walls so the map reads cleanly.
        for i in 0..n {
            if dist[i] == u32::MAX {
                wall[i] = true;
            }
        }
        let interior = (0..n)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                wall[i]
                    && (x == 0 || wall[i - 1])
                    && (x + 1 >= w || wall[i + 1])
                    && (y == 0 || wall[i - w])
                    && (y + 1 >= h || wall[i + w])
            })
            .collect();
        Map {
            w,
            h,
            wall,
            interior,
            weight,
            start,
            goal,
            open_cells,
            maze,
        }
    }
}

struct Search {
    algo: Algo,
    g: Vec<u32>,
    parent: Vec<u32>,
    /// 0 unseen, 1 open, 2 closed.
    state: Vec<u8>,
    order: Vec<u32>,
    heap: BinaryHeap<Reverse<(u32, u32, u32, u32)>>,
    counter: u32,
    expanded: u32,
    open_count: u32,
    current: u32,
    done: bool,
    path: Vec<u32>,
    cost: u32,
    max_g: u32,
    post: u32,
}

impl Search {
    fn new(algo: Algo, map: &Map) -> Self {
        let n = map.w * map.h;
        let mut s = Search {
            algo,
            g: vec![u32::MAX; n],
            parent: vec![NONE; n],
            state: vec![0; n],
            order: vec![0; n],
            heap: BinaryHeap::new(),
            counter: 0,
            expanded: 0,
            open_count: 0,
            current: NONE,
            done: false,
            path: Vec::new(),
            cost: 0,
            max_g: 1,
            post: 0,
        };
        s.g[map.start] = 0;
        s.push(map, map.start, 0);
        s
    }

    fn push(&mut self, map: &Map, i: usize, g: u32) {
        let h = map.h(i);
        let c = self.counter;
        self.counter = self.counter.wrapping_add(1);
        let key = match self.algo {
            Algo::AStar => (g + h, h, c),
            Algo::Dijkstra => (g, 0, c),
            Algo::Bfs => (c, 0, 0),
            Algo::Greedy => (h, 0, c),
        };
        if self.state[i] == 0 {
            self.open_count += 1;
        }
        self.state[i] = 1;
        self.heap.push(Reverse((key.0, key.1, key.2, i as u32)));
    }

    fn step(&mut self, map: &Map) {
        if self.done {
            return;
        }
        let cur = loop {
            match self.heap.pop() {
                None => {
                    self.done = true;
                    self.current = NONE;
                    return;
                }
                Some(Reverse((_, _, _, i))) if self.state[i as usize] != 2 => break i as usize,
                Some(_) => {}
            }
        };
        self.state[cur] = 2;
        self.open_count = self.open_count.saturating_sub(1);
        self.order[cur] = self.expanded;
        self.expanded += 1;
        self.current = cur as u32;
        self.max_g = self.max_g.max(self.g[cur]);
        if cur == map.goal {
            self.done = true;
            self.cost = self.g[cur];
            let mut p = cur as u32;
            while p != NONE {
                self.path.push(p);
                p = self.parent[p as usize];
                if self.path.len() > map.w * map.h {
                    break;
                }
            }
            self.path.reverse();
            return;
        }
        let gc = self.g[cur];
        let relax_all = matches!(self.algo, Algo::AStar | Algo::Dijkstra);
        let nbs: [Option<usize>; 4] = {
            let mut a = [None; 4];
            for (k, nb) in map.neighbors(cur).enumerate() {
                a[k] = Some(nb);
            }
            a
        };
        for nb in nbs.into_iter().flatten() {
            if self.state[nb] == 2 {
                continue;
            }
            let ng = gc + map.weight[nb] as u32;
            let better = if relax_all {
                ng < self.g[nb]
            } else {
                self.state[nb] == 0
            };
            if better {
                self.g[nb] = ng;
                self.parent[nb] = cur as u32;
                self.push(map, nb, ng);
            }
        }
    }

    fn travel_steps(&self) -> u32 {
        (self.path.len() as u32).clamp(40, 110)
    }

    fn finished(&self) -> bool {
        self.done && self.post >= TRACE_STEPS + self.travel_steps()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Reveal,
    Run,
    Hold,
}

#[derive(Clone, Copy, Default)]
struct Geo {
    hud: bool,
    dual: bool,
    map_y: i32,
    panel_x: [i32; 2],
    panel_w: i32,
    gw: usize,
    gh: usize,
}

struct PathAnim {
    pal: Pal,
    lut: Vec<Rgb>,
    cols: usize,
    rows: usize,
    geo: Geo,
    step: u64,
    seed: u64,
    round: u64,
    map: Option<Map>,
    searches: Vec<Search>,
    per_step: usize,
    phase: Phase,
    phase_step: u32,
}

impl PathAnim {
    fn new(name: &str) -> Self {
        let pal = palette(name);
        let lut = build_oklab_lut(&pal.closed, 96);
        Self {
            pal,
            lut,
            cols: 0,
            rows: 0,
            geo: Geo::default(),
            step: 0,
            seed: 0x00A5_7A12,
            round: 0,
            map: None,
            searches: Vec::new(),
            per_step: 1,
            phase: Phase::Reveal,
            phase_step: 0,
        }
    }

    fn relayout(&mut self, cols: usize, rows: usize) {
        self.cols = cols;
        self.rows = rows;
        let (c, r) = (cols as i32, rows as i32);
        let hud = r >= 12 && c >= 36;
        let dual = c >= 110 && r >= 16;
        let map_y = if hud { 2 } else { 0 };
        let map_h = if hud { r - 3 } else { r };
        let (panel_x, panel_w) = if dual {
            let pw = (c - 5) / 2;
            ([1, c - 1 - pw], pw)
        } else {
            ([(c % 2) / 2, 0], c)
        };
        let gw = (panel_w / 2).max(0) as usize;
        let gh = map_h.max(0) as usize;
        self.geo = Geo {
            hud,
            dual,
            map_y,
            panel_x,
            panel_w,
            gw,
            gh,
        };
        self.new_round();
    }

    fn new_round(&mut self) {
        let (w, h) = (self.geo.gw, self.geo.gh);
        self.phase = Phase::Reveal;
        self.phase_step = 0;
        self.searches.clear();
        if w < 3 || h < 2 {
            self.map = None;
            return;
        }
        let maze = self.round.is_multiple_of(2);
        let seed = self.seed ^ self.round.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x51;
        let map = Map::generate(w, h, seed, maze);
        let algos: Vec<Algo> = if self.geo.dual {
            let (a, b) = PAIRS[(self.round % 4) as usize];
            vec![a, b]
        } else {
            vec![SINGLE_ORDER[(self.round % 4) as usize]]
        };
        self.searches = algos.into_iter().map(|a| Search::new(a, &map)).collect();
        self.per_step = map.open_cells.div_ceil(SEARCH_TARGET_STEPS).max(1);
        self.map = Some(map);
    }

    fn resync(&mut self, target: u64) {
        self.seed = resync_seed(0x00A5_7A12, self.cols, self.rows, target);
        self.round = target / 700;
        self.step = target;
        self.new_round();
    }

    fn step_sim(&mut self) {
        self.step += 1;
        self.phase_step = self.phase_step.saturating_add(1);
        let Some(map) = self.map.as_ref() else {
            return;
        };
        match self.phase {
            Phase::Reveal => {
                if self.phase_step >= REVEAL_STEPS {
                    self.phase = Phase::Run;
                    self.phase_step = 0;
                }
            }
            Phase::Run => {
                for s in &mut self.searches {
                    if s.done {
                        s.post += 1;
                    } else {
                        for _ in 0..self.per_step {
                            s.step(map);
                            if s.done {
                                break;
                            }
                        }
                    }
                }
                let all = self.searches.iter().all(|s| s.finished());
                if all || self.phase_step > SEARCH_MAX_STEPS {
                    self.phase = Phase::Hold;
                    self.phase_step = 0;
                }
            }
            Phase::Hold => {
                if self.phase_step >= HOLD_STEPS {
                    self.round = self.round.wrapping_add(1);
                    self.new_round();
                }
            }
        }
    }

    fn draw_panel(&self, surf: &mut Surface, k: usize, alpha: f64, tn: f64) {
        let Some(map) = self.map.as_ref() else {
            return;
        };
        let s = &self.searches[k];
        let p = &self.pal;
        let x0 = self.geo.panel_x[k];
        let y0 = self.geo.map_y;
        let reveal = if self.phase == Phase::Reveal {
            ((self.phase_step as f64 + alpha) / REVEAL_STEPS as f64 * (map.w as f64 + 4.0)) as i64
        } else {
            i64::MAX
        };
        let max_g = s.max_g.max(1) as f64;
        let recent = (self.per_step as u32 * 10).max(12);
        for cy in 0..map.h {
            for cx in 0..map.w {
                if cx as i64 > reveal {
                    continue;
                }
                let i = cy * map.w + cx;
                let x = x0 + 2 * cx as i32;
                let y = y0 + cy as i32;
                if cx as i64 == reveal {
                    surf.set_glyph(x, y, '▐', Some(p.hud), ATTR_BOLD);
                    surf.set_glyph(x + 1, y, '▌', Some(p.hud), ATTR_BOLD);
                    continue;
                }
                if map.wall[i] {
                    let v = hash2d(cx as i32, cy as i32, 7);
                    let c = scale_rgb(p.wall, 0.82 + 0.3 * v);
                    // Field rocks: solid rims, darker stippled interiors.
                    let interior = !map.maze && map.interior[i];
                    let (g, c, a) = if interior {
                        ('▓', scale_rgb(c, 0.7), ATTR_DIM)
                    } else {
                        ('█', c, ATTR_NORMAL)
                    };
                    surf.set_glyph(x, y, g, Some(c), a);
                    surf.set_glyph(x + 1, y, g, Some(c), a);
                    continue;
                }
                let w = map.weight[i];
                let terrain = match w {
                    5 => p.water,
                    3 => p.forest,
                    _ => p.plain,
                };
                let (ga, gb) = match w {
                    5 => ('≈', '≈'),
                    3 => ('♣', ' '),
                    _ => ('·', ' '),
                };
                match s.state[i] {
                    2 => {
                        let f = s.g[i] as f64 / max_g;
                        let mut c = lerp_rgb(
                            self.lut[(f * 95.0).clamp(0.0, 95.0) as usize],
                            terrain,
                            0.22,
                        );
                        let age = s.expanded.saturating_sub(s.order[i]);
                        let attr = if age < recent {
                            c = lerp_rgb(c, p.frontier, 0.35 * (1.0 - age as f64 / recent as f64));
                            ATTR_BOLD
                        } else {
                            ATTR_NORMAL
                        };
                        let (a, b) = match w {
                            5 => ('≈', '≈'),
                            3 => ('♣', '░'),
                            _ => ('░', '░'),
                        };
                        surf.set_glyph(x, y, a, Some(c), attr);
                        surf.set_glyph(x + 1, y, b, Some(c), attr);
                    }
                    1 => {
                        let ph = hash2d(cx as i32, cy as i32, 3) * std::f64::consts::TAU;
                        let pulse = 0.5 + 0.5 * (tn * 7.0 + ph).sin();
                        let c = lerp_rgb(p.frontier, (255, 255, 255), 0.45 * pulse);
                        surf.set_glyph(x, y, '▒', Some(c), ATTR_BOLD);
                        surf.set_glyph(x + 1, y, '▒', Some(c), ATTR_BOLD);
                    }
                    _ => {
                        let c = scale_rgb(terrain, 0.85);
                        surf.set_glyph(x, y, ga, Some(c), ATTR_DIM);
                        if gb != ' ' {
                            surf.set_glyph(x + 1, y, gb, Some(c), ATTR_DIM);
                        }
                    }
                }
            }
        }
        if reveal != i64::MAX {
            return;
        }
        // Current node.
        if !s.done && s.current != NONE {
            let c = s.current as usize;
            let (x, y) = (x0 + 2 * (c % map.w) as i32, y0 + (c / map.w) as i32);
            surf.set_glyph(x, y, '█', Some(p.current), ATTR_BOLD);
            surf.set_glyph(x + 1, y, '█', Some(p.current), ATTR_BOLD);
        }
        self.draw_path(surf, k, alpha, tn);
        // Start and goal markers.
        let pulse = 0.5 + 0.5 * (tn * 4.0).sin();
        for (idx, g, col) in [(map.start, '◉', p.start), (map.goal, '★', p.goal)] {
            let (x, y) = (x0 + 2 * (idx % map.w) as i32, y0 + (idx / map.w) as i32);
            let c = lerp_rgb(col, (255, 255, 255), 0.35 * pulse);
            surf.set_glyph(x, y, g, Some(c), ATTR_BOLD);
        }
    }

    fn draw_path(&self, surf: &mut Surface, k: usize, alpha: f64, tn: f64) {
        let Some(map) = self.map.as_ref() else {
            return;
        };
        let s = &self.searches[k];
        let len = s.path.len();
        if !s.done || len < 2 {
            return;
        }
        let p = &self.pal;
        let x0 = self.geo.panel_x[k];
        let y0 = self.geo.map_y;
        let post = if self.phase == Phase::Hold {
            u32::MAX / 2
        } else {
            s.post
        };
        let trace_f = ((post as f64 + alpha) / TRACE_STEPS as f64).min(1.0);
        let shown = ((trace_f * len as f64).ceil() as usize).clamp(1, len);
        let first = len - shown;
        let travel = s.travel_steps();
        let run_f = if post >= TRACE_STEPS {
            ((post - TRACE_STEPS) as f64 + alpha) / travel as f64
        } else {
            0.0
        }
        .min(1.0);
        let runner = run_f * (len - 1) as f64;
        let ants = tick(tn, 10.0);
        let xy = |c: u32| ((c as usize % map.w) as i32, (c as usize / map.w) as i32);
        for j in first..len {
            let (cx, cy) = xy(s.path[j]);
            let mut mask = 0u8;
            for nj in [j.wrapping_sub(1), j + 1] {
                if nj < first || nj >= len {
                    continue;
                }
                let (nx, ny) = xy(s.path[nj]);
                mask |= match (nx - cx, ny - cy) {
                    (0, -1) => 1,
                    (1, 0) => 2,
                    (0, 1) => 4,
                    _ => 8,
                };
            }
            let g = match mask {
                5 => '┃',
                10 => '━',
                3 => '┗',
                9 => '┛',
                6 => '┏',
                12 => '┓',
                1 => '╹',
                2 => '╺',
                4 => '╻',
                8 => '╸',
                _ => '╋',
            };
            let behind = post >= TRACE_STEPS && (j as f64) <= runner;
            let ant = (j as i32).wrapping_sub(ants).rem_euclid(6) == 0;
            let (c, a) = if behind {
                (lerp_rgb(p.path, p.runner, 0.25), ATTR_BOLD)
            } else if ant && post >= TRACE_STEPS {
                (lerp_rgb(p.path, p.runner, 0.5), ATTR_BOLD)
            } else {
                (p.path, ATTR_NORMAL)
            };
            let x = x0 + 2 * cx;
            let y = y0 + cy;
            surf.set_glyph(x, y, g, Some(c), a);
            if mask & 2 != 0 {
                surf.set_glyph(x + 1, y, '━', Some(c), a);
            }
        }
        if shown < len {
            let (cx, cy) = xy(s.path[first]);
            surf.set_glyph(x0 + 2 * cx, y0 + cy, '◆', Some(p.runner), ATTR_BOLD);
        }
        if post >= TRACE_STEPS {
            let i = (runner.floor() as usize).min(len - 1);
            let f = runner - i as f64;
            let (ax, ay) = xy(s.path[i]);
            let (bx, by) = xy(s.path[(i + 1).min(len - 1)]);
            let x = x0 + (2.0 * (ax as f64 + (bx - ax) as f64 * f)).round() as i32;
            let y = y0 + (ay as f64 + (by - ay) as f64 * f).round() as i32;
            surf.set_glyph(x, y, '●', Some(p.runner), ATTR_BOLD);
        }
    }

    fn draw_header(&self, surf: &mut Surface, k: usize) {
        let s = &self.searches[k];
        let p = &self.pal;
        let x0 = self.geo.panel_x[k];
        let w = self.geo.panel_w.max(0) as usize;
        let y = self.geo.map_y - 1;
        let mut x = x0;
        let name = s.algo.name();
        surf.draw_text(x, y, name, Some(p.hud), None, ATTR_BOLD);
        x += name.chars().count() as i32 + 1;
        surf.draw_text(x, y, s.algo.formula(), Some(p.text), None, ATTR_DIM);
        x += s.algo.formula().len() as i32 + 1;
        let status = if s.done {
            if s.path.is_empty() {
                "✗ no path".to_string()
            } else {
                format!("✓ path {} · cost {}", s.path.len(), s.cost)
            }
        } else {
            format!("open {}", s.open_count)
        };
        let stats = format!("│ expanded {} │ {}", s.expanded, status);
        let room = (x0 + w as i32 - x).max(0) as usize;
        let clipped: String = stats.chars().take(room).collect();
        let col = if s.done { p.start } else { p.text };
        surf.draw_text(x, y, &clipped, Some(col), None, ATTR_NORMAL);
    }

    fn draw_hud(&self, surf: &mut Surface) {
        let p = &self.pal;
        let Some(map) = self.map.as_ref() else {
            return;
        };
        let cols = self.cols as i32;
        let title = format!(
            "PATHFINDING ◆ {} #{}",
            if map.maze { "maze" } else { "field" },
            self.round % 1000
        );
        surf.draw_text(1, 0, &title, Some(p.hud), None, ATTR_BOLD);
        // Terrain weights legend, right aligned.
        let items: [(&str, Rgb); 4] = [
            ("· 1", p.plain),
            ("♣ 3", p.forest),
            ("≈ 5", p.water),
            ("█ wall", p.wall),
        ];
        let total: i32 = items
            .iter()
            .map(|(s, _)| s.chars().count() as i32 + 2)
            .sum();
        let mut x = cols - total - 1;
        if x > title.chars().count() as i32 + 3 {
            for (s, c) in items {
                surf.draw_text(x, 0, s, Some(c), None, ATTR_NORMAL);
                x += s.chars().count() as i32 + 2;
            }
        }
        let by = self.rows as i32 - 1;
        if self.phase == Phase::Hold {
            let msg = self.result_line();
            surf.draw_text(1, by, &msg, Some(p.start), None, ATTR_BOLD);
        } else {
            let legend: [(&str, Rgb, u8); 6] = [
                ("◉ start", p.start, ATTR_BOLD),
                ("★ goal", p.goal, ATTR_BOLD),
                ("▒ frontier", p.frontier, ATTR_BOLD),
                ("░ closed by g", self.lut[60], ATTR_NORMAL),
                ("█ current", p.current, ATTR_NORMAL),
                ("━ path", p.path, ATTR_NORMAL),
            ];
            let mut x = 1;
            for (s, c, a) in legend {
                let wlen = s.chars().count() as i32;
                if x + wlen >= cols {
                    break;
                }
                surf.draw_text(x, by, s, Some(c), None, a);
                x += wlen + 3;
            }
        }
    }

    fn result_line(&self) -> String {
        match self.searches.as_slice() {
            [a, b] => {
                let (win, lose) = if a.expanded <= b.expanded {
                    (a, b)
                } else {
                    (b, a)
                };
                let ratio = lose.expanded as f64 / win.expanded.max(1) as f64;
                let cost_note = if a.cost == b.cost {
                    format!("same cost {}", a.cost)
                } else {
                    format!("cost {} vs {}", win.cost, lose.cost)
                };
                format!(
                    "✓ {} expanded {} · {} expanded {} ({:.1}× more) · {}",
                    win.algo.name(),
                    win.expanded,
                    lose.algo.name(),
                    lose.expanded,
                    ratio,
                    cost_note
                )
            }
            [a] => format!(
                "✓ {} · path {} cells · cost {} · expanded {} of {} open cells",
                a.algo.name(),
                a.path.len(),
                a.cost,
                a.expanded,
                self.map.as_ref().map_or(0, |m| m.open_cells)
            ),
            _ => String::new(),
        }
    }
}

impl Animation for PathAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 8 || surf.rows < 3 {
            return;
        }
        if surf.cols != self.cols || surf.rows != self.rows {
            self.relayout(surf.cols, surf.rows);
        }
        let target = sim_target(t, RATE, 0);
        if target < self.step || target - self.step > CATCHUP_CAP {
            self.resync(target);
        }
        let owed = target - self.step;
        run_budgeted(owed, || self.step_sim());
        let alpha = if self.step == target && t.is_finite() && t > 0.0 {
            (t * RATE).fract()
        } else {
            0.0
        };
        let tn = if t.is_finite() {
            t.rem_euclid(TICK_PERIOD)
        } else {
            0.0
        };
        if self.map.is_none() {
            return;
        }
        for k in 0..self.searches.len() {
            self.draw_panel(surf, k, alpha, tn);
            if self.geo.hud {
                self.draw_header(surf, k);
            }
        }
        if self.geo.dual {
            let x = (self.geo.panel_x[0] + self.geo.panel_w + self.geo.panel_x[1]) / 2;
            for y in self.geo.map_y - 1..self.rows as i32 - 1 {
                surf.set_glyph(x, y, '│', Some(scale_rgb(self.pal.text, 0.6)), ATTR_DIM);
            }
        }
        if self.geo.hud {
            self.draw_hud(surf);
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(PathAnim::new(palette)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optimal_algorithms_agree_on_cost() {
        for seed in 1..6u64 {
            for maze in [true, false] {
                let map = Map::generate(31, 17, seed, maze);
                let mut costs = Vec::new();
                for algo in [Algo::AStar, Algo::Dijkstra] {
                    let mut s = Search::new(algo, &map);
                    while !s.done {
                        s.step(&map);
                    }
                    assert!(!s.path.is_empty());
                    assert_eq!(s.path[0] as usize, map.start);
                    assert_eq!(*s.path.last().unwrap() as usize, map.goal);
                    costs.push(s.cost);
                }
                assert_eq!(costs[0], costs[1]);
            }
        }
    }
}
