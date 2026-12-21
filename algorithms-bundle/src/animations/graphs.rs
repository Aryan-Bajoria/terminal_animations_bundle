//! Graph algorithms on a freshly grown planar-ish graph: a force-settled layout of labelled
//! nodes joined by weighted Braille edges, then BFS, Dijkstra, Kruskal, DFS and Prim in
//! rotation. Signals travel along edges, visit orders and tentative distances tick up at the
//! nodes, tree edges brighten, and a side panel shows the queue / stack / heap / edge list.

use super::util::SeededRng;
use anim_core::{
    braille_char, ease_in_out_cubic, ease_out_back, lerp_rgb, scale_rgb, smoothstep, AirflowOpts,
    AnimError, Animation, AnimationMeta, BoxStyle, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
    BRAILLE_BIT, TICK_PERIOD,
};
use std::collections::VecDeque;

pub const META: AnimationMeta = AnimationMeta {
    slug: "graphs",
    title: "Graph Algorithms",
    description: "A weighted graph settles into place, then BFS, Dijkstra, Kruskal, DFS and Prim take turns: signals race along Braille edges, visit orders and tentative distances tick up at the nodes, tree edges blaze bold and union-find sets bloom in colour beside a live queue, heap and edge list.",
    modality: "2×4 Braille Edges + ANSI Glyph Nodes",
    bundle: "algorithms",
    palettes: &["neon", "blueprint", "ember"],
    palette_swatches: &[
        [(80, 255, 200), (255, 90, 220), (255, 200, 70)],
        [(240, 248, 255), (120, 180, 255), (255, 190, 70)],
        [(255, 210, 120), (255, 120, 60), (200, 70, 50)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

/// Seconds per graph (settle, run, hold, fade).
const EPISODE: f64 = 24.0;
/// Seconds the force-directed layout takes to settle at the start of each episode.
const SETTLE: f64 = 1.6;
/// Seconds of fade-out at the end of each episode.
const FADE: f64 = 0.7;
/// Minimum seconds held on the finished result.
const HOLD_MIN: f64 = 2.6;
/// Step duration bounds (seconds per algorithm step).
const STEP_MIN: f64 = 0.28;
const STEP_MAX: f64 = 0.85;
/// Fraction of a step after which the active edge's signal has arrived.
const ARRIVE: f64 = 0.62;

#[derive(Clone, Copy)]
struct Pal {
    grid: Rgb,
    edge_idle: Rgb,
    edge_cand: Rgb,
    edge_tree: Rgb,
    flash: Rgb,
    reject: Rgb,
    node_idle: Rgb,
    frontier: Rgb,
    current: Rgb,
    done: Rgb,
    text: Rgb,
    accent: Rgb,
    sets: [Rgb; 6],
}

fn palette(name: &str) -> Pal {
    match name {
        "blueprint" => Pal {
            grid: (38, 58, 98),
            edge_idle: (74, 104, 156),
            edge_cand: (150, 190, 240),
            edge_tree: (240, 248, 255),
            flash: (255, 190, 70),
            reject: (226, 98, 82),
            node_idle: (112, 142, 192),
            frontier: (255, 190, 70),
            current: (255, 236, 150),
            done: (196, 224, 255),
            text: (220, 232, 250),
            accent: (120, 180, 255),
            sets: [
                (255, 190, 70),
                (120, 220, 255),
                (255, 130, 160),
                (160, 240, 150),
                (200, 160, 255),
                (255, 240, 200),
            ],
        },
        "ember" => Pal {
            grid: (68, 38, 30),
            edge_idle: (112, 66, 48),
            edge_cand: (226, 136, 62),
            edge_tree: (255, 214, 128),
            flash: (255, 84, 52),
            reject: (150, 88, 110),
            node_idle: (156, 112, 92),
            frontier: (255, 150, 50),
            current: (255, 244, 200),
            done: (255, 192, 84),
            text: (250, 226, 202),
            accent: (255, 120, 60),
            sets: [
                (255, 92, 60),
                (255, 196, 70),
                (236, 120, 170),
                (190, 220, 110),
                (255, 150, 110),
                (210, 170, 255),
            ],
        },
        _ => Pal {
            grid: (34, 52, 72),
            edge_idle: (62, 92, 124),
            edge_cand: (92, 172, 224),
            edge_tree: (80, 255, 200),
            flash: (255, 90, 220),
            reject: (200, 70, 92),
            node_idle: (112, 132, 164),
            frontier: (255, 200, 70),
            current: (255, 90, 220),
            done: (80, 240, 200),
            text: (220, 236, 255),
            accent: (0, 220, 255),
            sets: [
                (255, 90, 220),
                (0, 220, 255),
                (255, 200, 70),
                (140, 255, 120),
                (190, 130, 255),
                (255, 130, 90),
            ],
        },
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Algo {
    Bfs,
    Dfs,
    Dijkstra,
    Prim,
    Kruskal,
}

impl Algo {
    fn from_index(i: u64) -> Self {
        match i % 5 {
            0 => Self::Bfs,
            1 => Self::Dijkstra,
            2 => Self::Kruskal,
            3 => Self::Dfs,
            _ => Self::Prim,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Bfs => "Breadth-First Search",
            Self::Dfs => "Depth-First Search",
            Self::Dijkstra => "Dijkstra Shortest Paths",
            Self::Prim => "Prim's Minimum Spanning Tree",
            Self::Kruskal => "Kruskal's Minimum Spanning Tree",
        }
    }
    fn short(self) -> &'static str {
        match self {
            Self::Bfs => "BFS",
            Self::Dfs => "DFS",
            Self::Dijkstra => "DIJKSTRA",
            Self::Prim => "PRIM",
            Self::Kruskal => "KRUSKAL",
        }
    }
    fn panel_title(self) -> &'static str {
        match self {
            Self::Bfs => " QUEUE ",
            Self::Dfs => " STACK ",
            Self::Dijkstra | Self::Prim => " MIN-HEAP ",
            Self::Kruskal => " SORTED EDGES ",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum NodeSt {
    Idle,
    Frontier,
    Current,
    Done,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EdgeSt {
    Idle,
    Considered,
    Candidate,
    Tree,
    Rejected,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ann {
    Blank,
    Num(u32),
    Inf,
}

/// Panel line styles.
const LN_NORMAL: u8 = 0;
const LN_HI: u8 = 1;
const LN_DIM: u8 = 2;
const LN_GOOD: u8 = 3;
const LN_BAD: u8 = 4;

#[derive(Clone)]
struct Snap {
    node: Vec<NodeSt>,
    ann: Vec<Ann>,
    set: Vec<usize>,
    edge: Vec<EdgeSt>,
    /// (edge, from, to): a signal travels along this edge during the step.
    active: Option<(usize, usize, usize)>,
    panel: Vec<(String, u8)>,
    stat: String,
    status: String,
}

struct Graph {
    pos: Vec<(f64, f64)>,
    edges: Vec<(usize, usize, u32)>,
    adj: Vec<Vec<(usize, usize)>>,
}

fn lab(i: usize) -> char {
    (b'A' + (i % 26) as u8) as char
}

fn seg_cross(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)) -> bool {
    let o = |p: (f64, f64), q: (f64, f64), r: (f64, f64)| {
        (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0)
    };
    let d1 = o(c, d, a);
    let d2 = o(c, d, b);
    let d3 = o(a, b, c);
    let d4 = o(a, b, d);
    d1 * d2 < 0.0 && d3 * d4 < 0.0
}

fn seg_dist(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let l2 = vx * vx + vy * vy;
    let t = if l2 > 1e-12 {
        (((p.0 - a.0) * vx + (p.1 - a.1) * vy) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (qx, qy) = (a.0 + vx * t, a.1 + vy * t);
    ((p.0 - qx).powi(2) + (p.1 - qy).powi(2)).sqrt()
}

/// Generates a connected planar-ish weighted graph in `[0,aspect]×[0,1]` (aspect-corrected
/// space, so distances are visual distances). Nodes are labelled left to right.
fn gen_graph(seed: u64, n: usize, aspect: f64) -> Graph {
    let n = n.max(2);
    let mut rng = SeededRng::from_seed(seed);
    let aspect = if aspect.is_finite() {
        aspect.clamp(0.2, 20.0)
    } else {
        1.0
    };
    // Jittered grid seeding so the nodes cover the whole pane.
    let gc = ((n as f64 * aspect).sqrt().round() as usize).clamp(1, n);
    let gr = n.div_ceil(gc);
    let mut slots: Vec<usize> = (0..gc * gr).collect();
    for i in (1..slots.len()).rev() {
        let j = rng.gen_index(i + 1);
        slots.swap(i, j);
    }
    let mut pos: Vec<(f64, f64)> = slots[..n]
        .iter()
        .map(|&s| {
            let (sx, sy) = ((s % gc) as f64, (s / gc) as f64);
            let jx = (rng.gen_f64() - 0.5) * 0.7;
            let jy = (rng.gen_f64() - 0.5) * 0.7;
            (
                (sx + 0.5 + jx) / gc as f64 * aspect,
                (sy + 0.5 + jy) / gr as f64,
            )
        })
        .collect();
    // Short force-directed settle: pairwise repulsion inside the box until nodes are spread.
    let spacing = (aspect / n as f64).sqrt();
    for it in 0..120 {
        let cool = 1.0 - it as f64 / 140.0;
        let mut f = vec![(0.0f64, 0.0f64); n];
        for i in 0..n {
            for j in i + 1..n {
                let dx = pos[i].0 - pos[j].0;
                let dy = pos[i].1 - pos[j].1;
                let d = (dx * dx + dy * dy).sqrt().max(1e-4);
                if d < spacing * 1.15 {
                    let push = (spacing * 1.15 - d) / d * 0.25 * cool;
                    f[i].0 += dx * push;
                    f[i].1 += dy * push;
                    f[j].0 -= dx * push;
                    f[j].1 -= dy * push;
                }
            }
        }
        for (p, d) in pos.iter_mut().zip(&f) {
            p.0 = (p.0 + d.0).clamp(0.0, aspect);
            p.1 = (p.1 + d.1).clamp(0.0, 1.0);
        }
    }
    pos.sort_by(|a, b| a.0.total_cmp(&b.0));

    let dist =
        |a: usize, b: usize| ((pos[a].0 - pos[b].0).powi(2) + (pos[a].1 - pos[b].1).powi(2)).sqrt();
    // Euclidean MST (planar, connects everything).
    let mut edges: Vec<(usize, usize, u32)> = Vec::new();
    let mut in_tree = vec![false; n];
    let mut best = vec![(f64::INFINITY, 0usize); n];
    in_tree[0] = true;
    for (v, b) in best.iter_mut().enumerate().skip(1) {
        *b = (dist(0, v), 0);
    }
    for _ in 1..n {
        let mut pick = None;
        for v in 0..n {
            if !in_tree[v] && pick.is_none_or(|p: usize| best[v].0 < best[p].0) {
                pick = Some(v);
            }
        }
        let Some(v) = pick else { break };
        in_tree[v] = true;
        edges.push((best[v].1.min(v), best[v].1.max(v), 0));
        for u in 0..n {
            if !in_tree[u] && dist(v, u) < best[u].0 {
                best[u] = (dist(v, u), v);
            }
        }
    }
    // Extra short, non-crossing edges for cycles.
    let mut deg = vec![0usize; n];
    for &(a, b, _) in &edges {
        deg[a] += 1;
        deg[b] += 1;
    }
    let mut cands: Vec<(f64, usize, usize)> = Vec::new();
    for a in 0..n {
        for b in a + 1..n {
            cands.push((dist(a, b), a, b));
        }
    }
    cands.sort_by(|x, y| x.0.total_cmp(&y.0));
    let target = n + n / 2 + rng.gen_index(n / 3 + 1);
    for &(d, a, b) in &cands {
        if edges.len() >= target {
            break;
        }
        if d > spacing * 2.4 || deg[a] >= 4 || deg[b] >= 4 {
            continue;
        }
        if edges.iter().any(|&(x, y, _)| x == a && y == b) {
            continue;
        }
        if edges.iter().any(|&(x, y, _)| {
            x != a && x != b && y != a && y != b && seg_cross(pos[a], pos[b], pos[x], pos[y])
        }) {
            continue;
        }
        if (0..n).any(|k| k != a && k != b && seg_dist(pos[k], pos[a], pos[b]) < spacing * 0.3) {
            continue;
        }
        edges.push((a, b, 0));
        deg[a] += 1;
        deg[b] += 1;
    }
    for e in edges.iter_mut() {
        e.2 = 1 + rng.gen_index(9) as u32;
    }
    let mut adj = vec![Vec::new(); n];
    for (i, &(a, b, _)) in edges.iter().enumerate() {
        adj[a].push((b, i));
        adj[b].push((a, i));
    }
    for l in adj.iter_mut() {
        l.sort_unstable();
    }
    Graph { pos, edges, adj }
}

struct Rec {
    cur: Snap,
    snaps: Vec<Snap>,
}

impl Rec {
    fn new(n: usize, m: usize, ann: Ann) -> Self {
        Self {
            cur: Snap {
                node: vec![NodeSt::Idle; n],
                ann: vec![ann; n],
                set: (0..n).collect(),
                edge: vec![EdgeSt::Idle; m],
                active: None,
                panel: Vec::new(),
                stat: String::new(),
                status: String::new(),
            },
            snaps: Vec::new(),
        }
    }
    fn snap(&mut self, status: String) {
        let mut s = self.cur.clone();
        s.status = status;
        self.snaps.push(s);
        self.cur.active = None;
        for e in self.cur.edge.iter_mut() {
            if *e == EdgeSt::Considered {
                *e = EdgeSt::Idle;
            }
        }
    }
}

fn trace_bfs(g: &Graph) -> Vec<Snap> {
    let n = g.pos.len();
    let mut r = Rec::new(n, g.edges.len(), Ann::Blank);
    let mut seen = vec![false; n];
    let mut depth = vec![0u32; n];
    let mut q = VecDeque::new();
    let mut order = 1;
    seen[0] = true;
    q.push_back(0);
    r.cur.node[0] = NodeSt::Frontier;
    r.cur.ann[0] = Ann::Num(1);
    let panel = |q: &VecDeque<usize>, depth: &[u32], head: Option<usize>| {
        let mut p = Vec::new();
        if let Some(h) = head {
            p.push((format!("→ {}  depth {}", lab(h), depth[h]), LN_HI));
        }
        for &v in q {
            p.push((format!("  {}  depth {}", lab(v), depth[v]), LN_NORMAL));
        }
        p
    };
    r.cur.panel = panel(&q, &depth, None);
    r.cur.stat = format!("visited 1/{n}");
    r.snap("enqueue A as the start node".into());
    while let Some(u) = q.pop_front() {
        r.cur.node[u] = NodeSt::Current;
        r.cur.panel = panel(&q, &depth, Some(u));
        r.snap(format!("dequeue {} · scan its neighbours", lab(u)));
        for &(v, e) in &g.adj[u] {
            if seen[v] {
                continue;
            }
            seen[v] = true;
            order += 1;
            depth[v] = depth[u] + 1;
            q.push_back(v);
            r.cur.ann[v] = Ann::Num(order);
            r.cur.node[v] = NodeSt::Frontier;
            r.cur.edge[e] = EdgeSt::Tree;
            r.cur.active = Some((e, u, v));
            r.cur.panel = panel(&q, &depth, Some(u));
            r.cur.stat = format!("visited {order}/{n}");
            r.snap(format!(
                "discover {} from {} · visit #{} · depth {}",
                lab(v),
                lab(u),
                order,
                depth[v]
            ));
        }
        r.cur.node[u] = NodeSt::Done;
    }
    r.cur.panel = vec![("(empty)".into(), LN_DIM)];
    let maxd = depth.iter().copied().max().unwrap_or(0);
    r.snap(format!(
        "BFS tree complete · {n} nodes reached · {maxd} levels deep"
    ));
    r.snaps
}

fn trace_dfs(g: &Graph) -> Vec<Snap> {
    let n = g.pos.len();
    let mut r = Rec::new(n, g.edges.len(), Ann::Blank);
    let mut seen = vec![false; n];
    let mut parent_e = vec![usize::MAX; n];
    let mut stack = vec![0usize];
    let mut order = 1;
    seen[0] = true;
    r.cur.node[0] = NodeSt::Current;
    r.cur.ann[0] = Ann::Num(1);
    let panel = |s: &[usize]| {
        s.iter()
            .rev()
            .enumerate()
            .map(|(i, &v)| {
                if i == 0 {
                    (format!("▸ {}  top", lab(v)), LN_HI)
                } else {
                    (format!("  {}", lab(v)), LN_NORMAL)
                }
            })
            .collect::<Vec<_>>()
    };
    r.cur.panel = panel(&stack);
    r.cur.stat = format!("visited 1/{n}");
    r.snap("push A · start the descent".into());
    while let Some(&u) = stack.last() {
        let next = g.adj[u].iter().find(|&&(v, _)| !seen[v]).copied();
        if let Some((v, e)) = next {
            seen[v] = true;
            order += 1;
            parent_e[v] = e;
            stack.push(v);
            r.cur.node[u] = NodeSt::Frontier;
            r.cur.node[v] = NodeSt::Current;
            r.cur.ann[v] = Ann::Num(order);
            r.cur.edge[e] = EdgeSt::Tree;
            r.cur.active = Some((e, u, v));
            r.cur.panel = panel(&stack);
            r.cur.stat = format!("visited {order}/{n} · depth {}", stack.len() - 1);
            r.snap(format!(
                "descend {} → {} · visit #{}",
                lab(u),
                lab(v),
                order
            ));
        } else {
            stack.pop();
            r.cur.node[u] = NodeSt::Done;
            if let Some(&p) = stack.last() {
                r.cur.node[p] = NodeSt::Current;
                if parent_e[u] != usize::MAX {
                    r.cur.active = Some((parent_e[u], u, p));
                }
                r.cur.panel = panel(&stack);
                r.snap(format!("{} exhausted · backtrack to {}", lab(u), lab(p)));
            }
        }
    }
    r.cur.panel = vec![("(empty)".into(), LN_DIM)];
    r.snap(format!(
        "DFS tree complete · {n} nodes · {} tree edges",
        n - 1
    ));
    r.snaps
}

/// Dijkstra (`prim == false`) or Prim (`prim == true`): identical heap discipline, different key.
fn trace_heap(g: &Graph, prim: bool) -> Vec<Snap> {
    let n = g.pos.len();
    let mut r = Rec::new(n, g.edges.len(), Ann::Inf);
    let mut key = vec![u32::MAX; n];
    let mut done = vec![false; n];
    let mut parent_e = vec![usize::MAX; n];
    key[0] = 0;
    r.cur.ann[0] = Ann::Num(0);
    r.cur.node[0] = NodeSt::Frontier;
    let panel = |key: &[u32], done: &[bool], cur: Option<usize>| {
        let mut items: Vec<(u32, usize)> = (0..key.len())
            .filter(|&v| !done[v] && key[v] != u32::MAX && Some(v) != cur)
            .map(|v| (key[v], v))
            .collect();
        items.sort_unstable();
        let mut p = Vec::new();
        if let Some(c) = cur {
            p.push((format!("→ {}  {:>3}", lab(c), key[c]), LN_HI));
        }
        for (k, v) in items {
            p.push((format!("  {}  {:>3}", lab(v), k), LN_NORMAL));
        }
        if p.is_empty() {
            p.push(("(empty)".into(), LN_DIM));
        }
        p
    };
    let mut settled = 0;
    let mut total = 0u32;
    r.cur.panel = panel(&key, &done, None);
    r.cur.stat = format!("settled 0/{n}");
    r.snap(if prim {
        "grow the tree from A · key 0".into()
    } else {
        "source A · distance 0, all others ∞".into()
    });
    loop {
        let mut pick: Option<usize> = None;
        for v in 0..n {
            if !done[v] && key[v] != u32::MAX && pick.is_none_or(|p| key[v] < key[p]) {
                pick = Some(v);
            }
        }
        let Some(u) = pick else { break };
        done[u] = true;
        settled += 1;
        r.cur.node[u] = NodeSt::Current;
        if parent_e[u] != usize::MAX {
            r.cur.edge[parent_e[u]] = EdgeSt::Tree;
            total += g.edges[parent_e[u]].2;
        }
        r.cur.panel = panel(&key, &done, Some(u));
        r.cur.stat = if prim {
            format!("tree {settled}/{n} · Σw {total}")
        } else {
            format!("settled {settled}/{n}")
        };
        r.snap(if prim {
            format!("extract-min {} · key {} joins the tree", lab(u), key[u])
        } else {
            format!("extract-min {} · distance {} is final", lab(u), key[u])
        });
        for &(v, e) in &g.adj[u] {
            if done[v] {
                continue;
            }
            let w = g.edges[e].2;
            let nk = if prim { w } else { key[u].saturating_add(w) };
            r.cur.active = Some((e, u, v));
            let old = key[v];
            if nk < old {
                if parent_e[v] != usize::MAX {
                    r.cur.edge[parent_e[v]] = EdgeSt::Idle;
                }
                parent_e[v] = e;
                key[v] = nk;
                r.cur.edge[e] = EdgeSt::Candidate;
                r.cur.ann[v] = Ann::Num(nk);
                r.cur.node[v] = NodeSt::Frontier;
                r.cur.panel = panel(&key, &done, Some(u));
                let olds = if old == u32::MAX {
                    "∞".to_string()
                } else {
                    old.to_string()
                };
                r.snap(if prim {
                    format!(
                        "edge {}–{} weight {} < {} · new key for {}",
                        lab(u),
                        lab(v),
                        w,
                        olds,
                        lab(v)
                    )
                } else {
                    format!(
                        "relax {}→{}: {}+{} = {} < {} · update",
                        lab(u),
                        lab(v),
                        key[u],
                        w,
                        nk,
                        olds
                    )
                });
            } else {
                r.cur.edge[e] = EdgeSt::Considered;
                r.snap(if prim {
                    format!(
                        "edge {}–{} weight {} ≥ key {} · skip",
                        lab(u),
                        lab(v),
                        w,
                        old
                    )
                } else {
                    format!(
                        "relax {}→{}: {}+{} = {} ≥ {} · keep",
                        lab(u),
                        lab(v),
                        key[u],
                        w,
                        nk,
                        old
                    )
                });
            }
        }
        r.cur.node[u] = NodeSt::Done;
    }
    r.cur.panel = vec![("(empty)".into(), LN_DIM)];
    if prim {
        r.snap(format!("minimum spanning tree · total weight {total}"));
    } else {
        let far = (0..n).max_by_key(|&v| key[v]).unwrap_or(0);
        r.snap(format!(
            "shortest-path tree done · farthest {} at {}",
            lab(far),
            key[far]
        ));
    }
    r.snaps
}

fn find(p: &mut [usize], mut x: usize) -> usize {
    while p[x] != x {
        p[x] = p[p[x]];
        x = p[x];
    }
    x
}

fn trace_kruskal(g: &Graph) -> Vec<Snap> {
    let n = g.pos.len();
    let m = g.edges.len();
    let mut r = Rec::new(n, m, Ann::Blank);
    let mut order: Vec<usize> = (0..m).collect();
    order.sort_by_key(|&e| (g.edges[e].2, e));
    let mut parent: Vec<usize> = (0..n).collect();
    let mut size = vec![1usize; n];
    let mut mark = vec![0u8; m];
    let mut accepted = 0;
    let mut total = 0;
    let mut sets = n;
    let panel = |mark: &[u8], cur: Option<usize>| {
        order
            .iter()
            .map(|&e| {
                let (a, b, w) = g.edges[e];
                let (tag, st) = match mark[e] {
                    1 => ("✓", LN_GOOD),
                    2 => ("✗", LN_BAD),
                    _ => (" ", LN_DIM),
                };
                let st = if Some(e) == cur { LN_HI } else { st };
                (
                    format!(
                        "{}{}–{} {:>2} {}",
                        if Some(e) == cur { "▸" } else { " " },
                        lab(a),
                        lab(b),
                        w,
                        tag
                    ),
                    st,
                )
            })
            .collect::<Vec<_>>()
    };
    r.cur.panel = panel(&mark, None);
    r.cur.stat = format!("{sets} sets · weight 0");
    r.snap("sort edges by weight · every node is its own set".into());
    for &e in &order {
        if accepted + 1 >= n {
            break;
        }
        let (a, b, w) = g.edges[e];
        let ra = find(&mut parent, a);
        let rb = find(&mut parent, b);
        r.cur.active = Some((e, a, b));
        if ra != rb {
            let (big, small) = if size[ra] >= size[rb] {
                (ra, rb)
            } else {
                (rb, ra)
            };
            parent[small] = big;
            size[big] += size[small];
            accepted += 1;
            total += w;
            sets -= 1;
            mark[e] = 1;
            r.cur.edge[e] = EdgeSt::Tree;
            for v in 0..n {
                r.cur.set[v] = find(&mut parent, v);
                r.cur.node[v] = if size[r.cur.set[v]] > 1 {
                    NodeSt::Done
                } else {
                    NodeSt::Idle
                };
            }
            r.cur.panel = panel(&mark, Some(e));
            r.cur.stat = format!("{sets} sets · weight {total}");
            r.snap(format!(
                "{}–{} ({}) joins two sets · union",
                lab(a),
                lab(b),
                w
            ));
        } else {
            mark[e] = 2;
            r.cur.edge[e] = EdgeSt::Rejected;
            r.cur.panel = panel(&mark, Some(e));
            r.snap(format!(
                "{}–{} ({}) same set · would close a cycle",
                lab(a),
                lab(b),
                w
            ));
        }
    }
    r.cur.panel = panel(&mark, None);
    r.snap(format!(
        "minimum spanning tree · {} edges · total weight {}",
        accepted, total
    ));
    r.snaps
}

struct Episode {
    idx: u64,
    algo: Algo,
    graph: Graph,
    snaps: Vec<Snap>,
    step_dur: f64,
    /// Tree edges oriented away from the root: (edge, from, depth).
    glint: Vec<(usize, usize, u32)>,
}

fn make_episode(idx: u64, n: usize, aspect: f64) -> Episode {
    let seed = idx.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5EED_6A11;
    let graph = gen_graph(seed, n, aspect);
    let algo = Algo::from_index(idx);
    let snaps = match algo {
        Algo::Bfs => trace_bfs(&graph),
        Algo::Dfs => trace_dfs(&graph),
        Algo::Dijkstra => trace_heap(&graph, false),
        Algo::Prim => trace_heap(&graph, true),
        Algo::Kruskal => trace_kruskal(&graph),
    };
    let run = EPISODE - SETTLE - FADE - HOLD_MIN;
    let step_dur = (run / snaps.len().max(1) as f64).clamp(STEP_MIN, STEP_MAX);
    // Orient the final tree from the root for the hold-phase glint.
    let mut glint = Vec::new();
    if let Some(last) = snaps.last() {
        let nn = graph.pos.len();
        let mut seen = vec![false; nn];
        let mut q = VecDeque::new();
        seen[0] = true;
        q.push_back((0usize, 0u32));
        while let Some((u, d)) = q.pop_front() {
            for &(v, e) in &graph.adj[u] {
                if !seen[v] && last.edge[e] == EdgeSt::Tree {
                    seen[v] = true;
                    glint.push((e, u, d));
                    q.push_back((v, d + 1));
                }
            }
        }
    }
    Episode {
        idx,
        algo,
        graph,
        snaps,
        step_dur,
        glint,
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Layout {
    cols: usize,
    rows: usize,
    hud: bool,
    /// Usable node area (cells).
    ux0: i32,
    uy0: i32,
    ux1: i32,
    uy1: i32,
    gx0: i32,
    gy0: i32,
    gx1: i32,
    gy1: i32,
    panel: Option<(i32, i32, i32, i32)>,
}

impl Layout {
    fn new(cols: usize, rows: usize) -> Self {
        let c = cols as i32;
        let r = rows as i32;
        let hud = rows >= 12 && cols >= 36;
        let top = if hud { 2 } else { 0 };
        let bot = if hud { 3 } else { 0 };
        let panel = if cols >= 70 && rows >= 16 {
            let w = (c / 4).clamp(20, 30);
            Some((c - w - 1, top, w, r - top - bot))
        } else {
            None
        };
        let gx0 = 1;
        let gy0 = top;
        let gx1 = panel.map_or(c - 2, |p| p.0 - 2);
        let gy1 = r - 1 - bot;
        let ux0 = gx0 + 2;
        let ux1 = (gx1 - 4).max(ux0);
        let uy0 = gy0 + 1;
        let uy1 = (gy1 - 1).max(uy0);
        Self {
            cols,
            rows,
            hud,
            ux0,
            uy0,
            ux1,
            uy1,
            gx0,
            gy0,
            gx1,
            gy1,
            panel,
        }
    }
    fn aspect(&self) -> f64 {
        ((self.ux1 - self.ux0) as f64 * 0.5).max(0.5) / ((self.uy1 - self.uy0) as f64).max(1.0)
    }
    fn node_count(&self) -> usize {
        let area = ((self.ux1 - self.ux0) * (self.uy1 - self.uy0)).max(0) as usize;
        (area / 80).clamp(4, 15)
    }
}

struct GraphsAnim {
    pal: Pal,
    layout: Option<Layout>,
    ep: Option<Episode>,
    mask: Vec<u8>,
    prio: Vec<u8>,
    col: Vec<Rgb>,
    attr: Vec<u8>,
    trail: Vec<usize>,
}

fn edge_style(p: &Pal, st: EdgeSt, flash: f64) -> (Rgb, u8, u8) {
    match st {
        EdgeSt::Idle => (p.edge_idle, ATTR_DIM, 1),
        EdgeSt::Rejected => (p.reject, ATTR_DIM, 2),
        EdgeSt::Candidate => (p.edge_cand, ATTR_NORMAL, 3),
        EdgeSt::Considered => (lerp_rgb(p.edge_cand, p.flash, flash), ATTR_BOLD, 4),
        EdgeSt::Tree => (p.edge_tree, ATTR_BOLD, 5),
    }
}

impl GraphsAnim {
    fn new(name: &str) -> Self {
        Self {
            pal: palette(name),
            layout: None,
            ep: None,
            mask: Vec::new(),
            prio: Vec::new(),
            col: Vec::new(),
            attr: Vec::new(),
            trail: Vec::new(),
        }
    }

    /// Rasterises one edge into the Braille buffers; returns cells in from→to order if `record`.
    fn raster(
        &mut self,
        cols: usize,
        rows: usize,
        a: (f64, f64),
        b: (f64, f64),
        style: (Rgb, u8, u8),
        record: bool,
    ) {
        let (ax, ay) = (a.0 * 2.0 + 1.0, a.1 * 4.0 + 2.0);
        let (bx, by) = (b.0 * 2.0 + 1.0, b.1 * 4.0 + 2.0);
        let steps = ((bx - ax).abs().max((by - ay).abs()).ceil() as usize).clamp(1, 4000);
        if record {
            self.trail.clear();
        }
        let (w, h) = (cols as i64 * 2, rows as i64 * 4);
        for i in 0..=steps {
            let f = i as f64 / steps as f64;
            let px = (ax + (bx - ax) * f).floor() as i64;
            let py = (ay + (by - ay) * f).floor() as i64;
            if px < 0 || py < 0 || px >= w || py >= h {
                continue;
            }
            let idx = (py / 4) as usize * cols + (px / 2) as usize;
            self.mask[idx] |= BRAILLE_BIT[(py % 4) as usize][(px % 2) as usize];
            if style.2 >= self.prio[idx] {
                self.prio[idx] = style.2;
                self.col[idx] = style.0;
                self.attr[idx] = style.1;
            }
            if record && self.trail.last() != Some(&idx) {
                self.trail.push(idx);
            }
        }
    }

    fn ensure(&mut self, cols: usize, rows: usize, idx: u64) {
        let lay = Layout::new(cols, rows);
        if self.layout != Some(lay) {
            self.layout = Some(lay);
            self.ep = None;
            let n = cols * rows;
            self.mask = vec![0; n];
            self.prio = vec![0; n];
            self.col = vec![(0, 0, 0); n];
            self.attr = vec![0; n];
        }
        if self.ep.as_ref().is_none_or(|e| e.idx != idx) {
            self.ep = Some(make_episode(idx, lay.node_count(), lay.aspect()));
        }
    }
}

impl Animation for GraphsAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        let (cols, rows) = (surf.cols, surf.rows);
        if cols < 16 || rows < 6 {
            return;
        }
        let tt = if t.is_finite() && t > 0.0 { t } else { 0.0 };
        let ep_idx = (tt / EPISODE).floor() as u64;
        let local = tt.rem_euclid(EPISODE);
        let tn = if t.is_finite() {
            t.rem_euclid(TICK_PERIOD)
        } else {
            0.0
        };
        self.ensure(cols, rows, ep_idx);
        let Some(lay) = self.layout else { return };
        let Some(ep) = self.ep.take() else { return };
        let pal = self.pal;
        let p = &pal;

        let fade = 1.0 - smoothstep(EPISODE - FADE, EPISODE, local) * 0.85;
        let fc = |c: Rgb| scale_rgb(c, fade);

        // Background lattice.
        for y in (lay.gy0 + 1..=lay.gy1).step_by(2) {
            for x in (lay.gx0 + 1..=lay.gx1).step_by(6) {
                let off = if (y / 2) % 2 == 0 { 0 } else { 3 };
                surf.set_glyph(x + off, y, '·', Some(fc(p.grid)), ATTR_DIM);
            }
        }

        // Node positions (settling at the start of the episode).
        let n = ep.graph.pos.len();
        let aspect = lay.aspect();
        let (uw, uh) = ((lay.ux1 - lay.ux0) as f64, (lay.uy1 - lay.uy0) as f64);
        let (cx, cy) = (aspect * 0.5, 0.5);
        let mut fpos: Vec<(f64, f64)> = Vec::with_capacity(n);
        for (i, &(x, y)) in ep.graph.pos.iter().enumerate() {
            let s = ((local - i as f64 * 0.04) / SETTLE).clamp(0.0, 1.0);
            let e = ease_out_back(s);
            let ang = (1.0 - e) * 1.1;
            let (dx, dy) = (x - cx, y - cy);
            let (rx, ry) = (
                dx * ang.cos() - dy * ang.sin(),
                dx * ang.sin() + dy * ang.cos(),
            );
            let k = 0.18 + 0.82 * e;
            let (px, py) = (cx + rx * k, cy + ry * k);
            fpos.push((lay.ux0 as f64 + px / aspect * uw, lay.uy0 as f64 + py * uh));
        }
        let cell = |q: (f64, f64)| (q.0.round() as i32, q.1.round() as i32);

        // Which step are we on?
        let run_t = local - SETTLE;
        let nsteps = ep.snaps.len();
        let (k, frac) = if run_t < 0.0 {
            (0usize, 0.0)
        } else {
            let s = run_t / ep.step_dur;
            let k = (s.floor() as usize).min(nsteps.saturating_sub(1));
            (
                k,
                if (s as usize) < nsteps {
                    s.fract()
                } else {
                    1.0
                },
            )
        };
        let finished = run_t >= nsteps as f64 * ep.step_dur;
        let started = run_t >= 0.0;
        let snap = &ep.snaps[k.min(nsteps - 1)];
        let prev = if k > 0 { &ep.snaps[k - 1] } else { snap };
        let arrived = frac >= ARRIVE || finished;
        let flash = 0.5 + 0.5 * (tn * 9.0).sin();

        // Edges into Braille buffers.
        self.mask.fill(0);
        self.prio.fill(0);
        let edge_alpha = smoothstep(SETTLE * 0.45, SETTLE, local);
        let mut active_trail: Vec<usize> = Vec::new();
        for (ei, &(a, b, _)) in ep.graph.edges.iter().enumerate() {
            let mut st = if started { snap.edge[ei] } else { EdgeSt::Idle };
            let is_active = started && snap.active.is_some_and(|ac| ac.0 == ei) && !finished;
            if is_active && !arrived {
                st = if prev.edge[ei] == EdgeSt::Tree {
                    EdgeSt::Tree
                } else {
                    EdgeSt::Considered
                };
            }
            let (c, at, pr) = edge_style(p, st, flash);
            let c = scale_rgb(c, fade * (0.25 + 0.75 * edge_alpha));
            let (from, to) = match snap.active {
                Some((_, f, t2)) if is_active && f == b && t2 == a => (fpos[b], fpos[a]),
                _ => (fpos[a], fpos[b]),
            };
            self.raster(cols, rows, from, to, (c, at, pr), is_active);
            if is_active {
                active_trail = std::mem::take(&mut self.trail);
            }
        }
        // Hold-phase glint: light flowing outward along the finished tree.
        if finished {
            let phase = tn * 3.2;
            for &(e, from, depth) in &ep.glint {
                let (a, b, _) = ep.graph.edges[e];
                let to = if from == a { b } else { a };
                self.raster(
                    cols,
                    rows,
                    fpos[from],
                    fpos[to],
                    (p.edge_tree, ATTR_BOLD, 5),
                    true,
                );
                let len = self.trail.len().max(1) as f64;
                for (i, &ci) in self.trail.iter().enumerate() {
                    let u = depth as f64 + i as f64 / len;
                    let g = (0.5 + 0.5 * (phase - u * 2.4).sin()).powi(3);
                    self.col[ci] = fc(lerp_rgb(
                        scale_rgb(p.edge_tree, 0.65),
                        (255, 255, 255),
                        g * 0.55,
                    ));
                    self.col[ci] = lerp_rgb(self.col[ci], fc(p.edge_tree), 1.0 - g);
                }
            }
        }
        for (i, &m) in self.mask.iter().enumerate() {
            if m != 0 {
                let (x, y) = ((i % cols) as i32, (i / cols) as i32);
                surf.set_glyph(x, y, braille_char(m), Some(self.col[i]), self.attr[i]);
            }
        }
        // Signal travelling along the active edge.
        if !active_trail.is_empty() && !arrived {
            let f = ease_in_out_cubic(frac / ARRIVE);
            let head = ((active_trail.len() - 1) as f64 * f).round() as usize;
            for back in 0..5usize {
                let Some(j) = head.checked_sub(back) else {
                    break;
                };
                let ci = active_trail[j];
                let (x, y) = ((ci % cols) as i32, (ci / cols) as i32);
                if back == 0 {
                    surf.set_glyph(x, y, '●', Some(fc(p.flash)), ATTR_BOLD);
                } else {
                    let g = surf.get(x, y).map_or('·', |c| c.glyph);
                    let c = lerp_rgb(p.flash, p.edge_cand, back as f64 / 5.0);
                    surf.set_glyph(x, y, g, Some(fc(c)), ATTR_BOLD);
                }
            }
        }
        // Weights at midpoints.
        if edge_alpha > 0.3 {
            for (ei, &(a, b, w)) in ep.graph.edges.iter().enumerate() {
                let (ax, ay) = cell(fpos[a]);
                let (bx, by) = cell(fpos[b]);
                let (mx, my) = ((ax + bx).div_euclid(2), (ay + by).div_euclid(2));
                let near_node = fpos.iter().any(|&q| {
                    let (qx, qy) = cell(q);
                    qy == my && (mx - qx) >= -2 && (mx - qx) <= 3
                });
                if near_node {
                    continue;
                }
                let st = if started { snap.edge[ei] } else { EdgeSt::Idle };
                let (c, at) = match st {
                    EdgeSt::Tree => (p.edge_tree, ATTR_BOLD),
                    EdgeSt::Candidate | EdgeSt::Considered => (p.edge_cand, ATTR_NORMAL),
                    EdgeSt::Rejected => (p.reject, ATTR_NORMAL),
                    EdgeSt::Idle => (lerp_rgb(p.edge_idle, p.text, 0.35), ATTR_NORMAL),
                };
                let ch = char::from_digit(w.min(9), 10).unwrap_or('?');
                if st == EdgeSt::Rejected {
                    surf.set_glyph(mx, my, '✗', Some(fc(p.reject)), ATTR_BOLD);
                } else {
                    surf.set_glyph(mx, my, ch, Some(fc(c)), at);
                }
            }
        }

        // Nodes.
        let pulse = 0.5 + 0.5 * (tn * 5.0).sin();
        for i in 0..n {
            let (x, y) = cell(fpos[i]);
            let use_prev = started
                && !arrived
                && snap.active.is_some_and(|ac| ac.2 == i)
                && prev.node.len() == n;
            let src = if use_prev { prev } else { snap };
            let st = if started { src.node[i] } else { NodeSt::Idle };
            let ann = if started { src.ann[i] } else { Ann::Blank };
            let set_col = if ep.algo == Algo::Kruskal && st == NodeSt::Done {
                Some(p.sets[src.set[i] % p.sets.len()])
            } else {
                None
            };
            let (g, c, at) = match st {
                NodeSt::Idle => ('○', p.node_idle, ATTR_NORMAL),
                NodeSt::Frontier => (
                    '◎',
                    lerp_rgb(p.frontier, (255, 255, 255), pulse * 0.25),
                    if pulse > 0.5 { ATTR_BOLD } else { ATTR_NORMAL },
                ),
                NodeSt::Current => (
                    '◉',
                    lerp_rgb(p.current, (255, 255, 255), pulse * 0.3),
                    ATTR_BOLD,
                ),
                NodeSt::Done => ('◉', set_col.unwrap_or(p.done), ATTR_BOLD),
            };
            let ann_s = match ann {
                Ann::Blank => String::new(),
                Ann::Inf => "∞".to_string(),
                Ann::Num(v) => v.to_string(),
            };
            let alen = ann_s.chars().count() as i32;
            surf.set_glyph(x - 2, y, ' ', None, ATTR_NORMAL);
            surf.set_glyph(x + 1 + alen, y, ' ', None, ATTR_NORMAL);
            let lc = if st == NodeSt::Idle {
                lerp_rgb(p.node_idle, p.text, 0.3)
            } else {
                p.text
            };
            surf.set_glyph(x - 1, y, lab(i), Some(fc(lc)), ATTR_BOLD);
            surf.set_glyph(x, y, g, Some(fc(c)), at);
            let (acol, aat) = match ann {
                Ann::Inf => (p.node_idle, ATTR_DIM),
                _ if st == NodeSt::Current => (p.current, ATTR_BOLD),
                _ => (lerp_rgb(c, p.text, 0.4), ATTR_NORMAL),
            };
            surf.draw_text(x + 1, y, &ann_s, Some(fc(acol)), None, aat);
            if st == NodeSt::Current && rows >= 14 {
                let ring = if pulse > 0.5 { '⌃' } else { '˄' };
                surf.set_glyph(x, y + 1, ring, Some(fc(p.current)), ATTR_DIM);
            }
        }

        // Side panel.
        if let Some((px, py, pw, ph)) = lay.panel {
            surf.draw_box(
                px,
                py,
                pw,
                ph,
                Some(fc(scale_rgb(p.accent, 0.55))),
                None,
                ATTR_DIM,
                BoxStyle::Rounded,
                false,
            );
            surf.draw_text(
                px + 2,
                py,
                ep.algo.panel_title(),
                Some(fc(p.accent)),
                None,
                ATTR_BOLD,
            );
            let inner_w = (pw - 4).max(0) as usize;
            let legend = if ph >= 16 { 4 } else { 0 };
            let stat_rows = 2;
            let list_h = (ph - 2 - legend - stat_rows).max(0) as usize;
            let lines = if started {
                &snap.panel
            } else {
                &ep.snaps[0].panel
            };
            let hi = lines.iter().position(|l| l.1 == LN_HI).unwrap_or(0);
            let start = if lines.len() <= list_h {
                0
            } else {
                hi.saturating_sub(list_h / 2).min(lines.len() - list_h)
            };
            for (row, (txt, st)) in lines.iter().skip(start).take(list_h).enumerate() {
                let (c, at) = match *st {
                    LN_HI => (p.current, ATTR_BOLD),
                    LN_GOOD => (p.edge_tree, ATTR_NORMAL),
                    LN_BAD => (p.reject, ATTR_DIM),
                    LN_DIM => (p.node_idle, ATTR_DIM),
                    _ => (p.text, ATTR_NORMAL),
                };
                let s: String = txt.chars().take(inner_w).collect();
                surf.draw_text(px + 2, py + 1 + row as i32, &s, Some(fc(c)), None, at);
            }
            if lines.len() > list_h && list_h > 0 {
                let more = if start + list_h < lines.len() {
                    '▾'
                } else {
                    '▴'
                };
                surf.set_glyph(
                    px + pw - 2,
                    py + list_h as i32,
                    more,
                    Some(fc(p.accent)),
                    ATTR_DIM,
                );
            }
            let sy = py + 1 + list_h as i32;
            for x in px + 1..px + pw - 1 {
                surf.set_glyph(x, sy, '┄', Some(fc(scale_rgb(p.accent, 0.4))), ATTR_DIM);
            }
            let stat = if started {
                snap.stat.as_str()
            } else {
                "laying out…"
            };
            let s: String = stat.chars().take(inner_w).collect();
            surf.draw_text(px + 2, sy + 1, &s, Some(fc(p.accent)), None, ATTR_BOLD);
            if legend > 0 {
                let ly = py + ph - 1 - legend;
                for x in px + 1..px + pw - 1 {
                    surf.set_glyph(x, ly, '┄', Some(fc(scale_rgb(p.accent, 0.4))), ATTR_DIM);
                }
                let items: [(char, Rgb, &str, char, Rgb, &str); 3] = [
                    ('◉', p.done, "done", '◎', p.frontier, "open"),
                    ('○', p.node_idle, "new", '●', p.flash, "pulse"),
                    ('⠶', p.edge_tree, "tree", '⠶', p.edge_idle, "edge"),
                ];
                for (j, it) in items.iter().enumerate() {
                    let y = ly + 1 + j as i32;
                    let half = (inner_w / 2).max(8) as i32;
                    surf.set_glyph(px + 2, y, it.0, Some(fc(it.1)), ATTR_BOLD);
                    surf.draw_text(px + 4, y, it.2, Some(fc(p.node_idle)), None, ATTR_DIM);
                    if half * 2 <= inner_w as i32 + 1 {
                        surf.set_glyph(px + 2 + half, y, it.3, Some(fc(it.4)), ATTR_BOLD);
                        surf.draw_text(
                            px + 4 + half,
                            y,
                            it.5,
                            Some(fc(p.node_idle)),
                            None,
                            ATTR_DIM,
                        );
                    }
                }
            }
        }

        // HUD, progress bar and status line.
        if lay.hud {
            let w = cols as i32;
            let name = ep.algo.name();
            let nx = if cols >= 64 {
                surf.draw_text(
                    1,
                    0,
                    "◆ GRAPH ALGORITHMS",
                    Some(fc(p.accent)),
                    None,
                    ATTR_BOLD,
                );
                surf.draw_text(21, 0, "│", Some(fc(p.grid)), None, ATTR_DIM);
                21
            } else {
                surf.set_glyph(1, 0, '◆', Some(fc(p.accent)), ATTR_BOLD);
                1
            };
            surf.draw_text(nx + 2, 0, name, Some(fc(p.text)), None, ATTR_BOLD);
            let info = format!(
                "graph #{} · {} nodes · {} edges",
                ep.idx + 1,
                n,
                ep.graph.edges.len()
            );
            let ix = nx + 4 + name.chars().count() as i32;
            if ix + info.chars().count() as i32 + 2 < w {
                surf.draw_text(ix, 0, &info, Some(fc(p.node_idle)), None, ATTR_DIM);
            }
            // Rotation strip on the right.
            let algos = [
                Algo::Bfs,
                Algo::Dijkstra,
                Algo::Kruskal,
                Algo::Dfs,
                Algo::Prim,
            ];
            let strip_len: i32 = algos.iter().map(|a| a.short().len() as i32 + 1).sum();
            let mut sx = w - strip_len - 1;
            if sx > ix + info.chars().count() as i32 + 3 {
                for a in algos {
                    let on = a == ep.algo;
                    let c = if on { p.accent } else { p.grid };
                    surf.draw_text(
                        sx,
                        0,
                        a.short(),
                        Some(fc(c)),
                        None,
                        if on { ATTR_BOLD } else { ATTR_DIM },
                    );
                    sx += a.short().len() as i32 + 1;
                }
            }
            for x in 0..w {
                surf.set_glyph(x, 1, '─', Some(fc(scale_rgb(p.grid, 1.3))), ATTR_DIM);
            }
            // Progress bar.
            let by = rows as i32 - 2;
            let bw = (w - 18).max(4);
            let prog = if !started {
                0.0
            } else {
                ((run_t / ep.step_dur) / nsteps as f64).clamp(0.0, 1.0)
            };
            let filled = (prog * bw as f64).round() as i32;
            for x in 0..bw {
                let (ch, c, at) = if x < filled {
                    ('━', p.accent, ATTR_BOLD)
                } else {
                    ('─', p.grid, ATTR_DIM)
                };
                surf.set_glyph(1 + x, by, ch, Some(fc(c)), at);
            }
            let stepinfo = if !started {
                "settling".to_string()
            } else {
                format!("step {}/{}", (k + 1).min(nsteps), nsteps)
            };
            surf.draw_text(bw + 3, by, &stepinfo, Some(fc(p.text)), None, ATTR_NORMAL);
            let status = if !started {
                "force-directed layout settling · springs relax, nodes repel".to_string()
            } else {
                snap.status.clone()
            };
            surf.draw_text(1, rows as i32 - 1, "▸", Some(fc(p.flash)), None, ATTR_BOLD);
            let s: String = status.chars().take(cols.saturating_sub(4)).collect();
            surf.draw_text(3, rows as i32 - 1, &s, Some(fc(p.text)), None, ATTR_NORMAL);
        }
        self.ep = Some(ep);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(GraphsAnim::new(palette)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connected(g: &Graph) -> bool {
        let n = g.pos.len();
        let mut seen = vec![false; n];
        let mut st = vec![0];
        seen[0] = true;
        while let Some(u) = st.pop() {
            for &(v, _) in &g.adj[u] {
                if !seen[v] {
                    seen[v] = true;
                    st.push(v);
                }
            }
        }
        seen.iter().all(|&s| s)
    }

    #[test]
    fn graphs_are_connected_and_traces_finish() {
        for idx in 0..25u64 {
            for &(n, asp) in &[(4usize, 1.0f64), (9, 1.4), (15, 2.8)] {
                let ep = make_episode(idx, n, asp);
                assert!(connected(&ep.graph));
                let last = ep.snaps.last().unwrap();
                let trees = last.edge.iter().filter(|&&e| e == EdgeSt::Tree).count();
                assert_eq!(trees, n - 1, "{:?} tree edges", ep.algo);
                assert_eq!(ep.glint.len(), n - 1);
            }
        }
    }
}
