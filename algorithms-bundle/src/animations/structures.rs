//! Data structures in motion: an AVL tree, a chained hash table, a stack beside a queue, a
//! singly linked list and a binary min-heap take turns performing seeded random operations.
//!
//! Each scene is generated up front as a script of keyframes: every keyframe holds the
//! boxed nodes (by stable id), the pointer edges between them, static decorations and a
//! caption (`insert 42`, `rotate left @ 30`, `h(17) = 17 mod 5 = 2`). Playback tweens each
//! node from its previous keyframe position with an ease curve, and edges are re-routed
//! every frame between the interpolated boxes, so rotations, rehashes and relinks glide.

use anim_core::{
    ease_in_out_cubic, lerp_rgb, scale_rgb, AirflowOpts, AnimError, Animation, AnimationMeta, Rgb,
    Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
};

use super::util::{resync_seed, run_budgeted, sim_target, SeededRng};

const RATE: f64 = 30.0;
const CATCHUP_CAP: u64 = 900;
/// Fraction of a keyframe spent tweening; the rest holds the pose.
const TWEEN_SHARE: f64 = 0.65;
const SCENES: usize = 5;

pub const META: AnimationMeta = AnimationMeta {
    slug: "structures",
    title: "Data Structures in Motion",
    description: "Boxed nodes glide through classic data structure operations in rotation: AVL inserts with left and right rotations, keys hashing into chained buckets until a resize rehashes them all, a stack and a queue pushing and dequeuing side by side, linked-list pointers re-routing on insert and delete, and a min-heap sifting in both tree and array form.",
    modality: "Box Drawing Nodes + Routed Pointer Arrows",
    bundle: "algorithms",
    palettes: &["blueprint", "candy", "phosphor"],
    palette_swatches: &[
        [(110, 170, 255), (255, 196, 84), (110, 240, 220)],
        [(255, 130, 190), (120, 240, 190), (255, 236, 120)],
        [(90, 230, 120), (210, 255, 160), (255, 190, 70)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

struct Pal {
    frame: Rgb,
    label: Rgb,
    hot: Rgb,
    cmp: Rgb,
    new: Rgb,
    ghost: Rgb,
    edge: Rgb,
    hud: Rgb,
    text: Rgb,
}

fn palette(name: &str) -> Pal {
    match name {
        "candy" => Pal {
            frame: (236, 130, 196),
            label: (255, 236, 246),
            hot: (120, 240, 190),
            cmp: (130, 200, 255),
            new: (255, 236, 120),
            ghost: (130, 100, 130),
            edge: (200, 150, 210),
            hud: (255, 150, 200),
            text: (180, 150, 176),
        },
        "phosphor" => Pal {
            frame: (70, 200, 100),
            label: (200, 255, 200),
            hot: (255, 190, 70),
            cmp: (210, 255, 160),
            new: (120, 255, 255),
            ghost: (50, 110, 60),
            edge: (60, 170, 90),
            hud: (110, 255, 140),
            text: (90, 160, 100),
        },
        _ => Pal {
            frame: (100, 150, 230),
            label: (230, 240, 255),
            hot: (255, 196, 84),
            cmp: (255, 120, 150),
            new: (110, 240, 220),
            ghost: (80, 96, 130),
            edge: (110, 140, 200),
            hud: (120, 190, 255),
            text: (130, 150, 190),
        },
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sty {
    Node,
    Hot,
    Cmp,
    New,
    Ghost,
    /// Hash bucket slot.
    Bucket,
    /// Bare text pointer label (`head`, `top ▸`, `cur▾`).
    Ptr,
    /// Bare dim annotation text.
    Note,
}

#[derive(Clone, Debug)]
struct Spr {
    id: u32,
    label: String,
    /// Left edge column.
    x: f64,
    /// Middle row.
    y: f64,
    sty: Sty,
    spawn: Option<(f64, f64)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EKind {
    Tree,
    Arrow,
}

#[derive(Clone, Copy, Debug)]
struct Edge {
    a: u32,
    b: u32,
    kind: EKind,
}

#[derive(Clone, Debug)]
enum Deco {
    Text(i32, i32, String, Sty),
    HLine(i32, i32, i32, char),
    VLine(i32, i32, i32, char),
}

#[derive(Clone, Debug)]
struct Key {
    cap: String,
    sprs: Vec<Spr>,
    edges: Vec<Edge>,
    decos: Vec<Deco>,
    dur: u32,
}

struct Script {
    title: &'static str,
    sub: String,
    tall: bool,
    keys: Vec<Key>,
}

#[derive(Clone, Copy, Default, Debug)]
struct Area {
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
}

impl Area {
    fn x1(&self) -> i32 {
        self.x0 + self.w - 1
    }
    fn y1(&self) -> i32 {
        self.y0 + self.h - 1
    }
}

/// Width in cells of a sprite as drawn.
fn spr_w(s: &Spr, tall: bool) -> i32 {
    let l = s.label.chars().count() as i32;
    match s.sty {
        Sty::Ptr | Sty::Note => l,
        _ if tall => l + 4,
        _ => l + 2,
    }
}

fn box_w(label_len: usize, tall: bool) -> i32 {
    label_len as i32 + if tall { 4 } else { 2 }
}

fn spr(id: u32, label: String, x: f64, y: f64, sty: Sty) -> Spr {
    Spr {
        id,
        label,
        x,
        y,
        sty,
        spawn: None,
    }
}

/// Collects keyframes for one scene.
#[derive(Default)]
struct Sb {
    keys: Vec<Key>,
}

impl Sb {
    fn push(&mut self, cap: String, sprs: Vec<Spr>, edges: Vec<Edge>, decos: Vec<Deco>, dur: u32) {
        self.keys.push(Key {
            cap,
            sprs,
            edges,
            decos,
            dur: dur.max(1),
        });
    }
}

fn apply_hl(sprs: &mut [Spr], hl: &[(u32, Sty)]) {
    for s in sprs.iter_mut() {
        if let Some(&(_, st)) = hl.iter().find(|(id, _)| *id == s.id) {
            s.sty = st;
        }
    }
}

// ───────────────────────────── AVL tree ─────────────────────────────

#[derive(Clone, Copy)]
struct ANode {
    key: u8,
    l: Option<usize>,
    r: Option<usize>,
    p: Option<usize>,
    h: i32,
}

struct Avl {
    n: Vec<ANode>,
    root: Option<usize>,
}

impl Avl {
    fn ht(&self, o: Option<usize>) -> i32 {
        o.map_or(0, |i| self.n[i].h)
    }
    fn fix(&mut self, i: usize) {
        self.n[i].h = 1 + self.ht(self.n[i].l).max(self.ht(self.n[i].r));
    }
    fn bf(&self, i: usize) -> i32 {
        self.ht(self.n[i].l) - self.ht(self.n[i].r)
    }
    fn replace_child(&mut self, parent: Option<usize>, old: usize, new: usize) {
        match parent {
            None => self.root = Some(new),
            Some(p) => {
                if self.n[p].l == Some(old) {
                    self.n[p].l = Some(new);
                } else {
                    self.n[p].r = Some(new);
                }
            }
        }
        self.n[new].p = parent;
    }
    fn rot_left(&mut self, x: usize) -> usize {
        let Some(y) = self.n[x].r else { return x };
        let b = self.n[y].l;
        let parent = self.n[x].p;
        self.n[x].r = b;
        if let Some(b) = b {
            self.n[b].p = Some(x);
        }
        self.replace_child(parent, x, y);
        self.n[y].l = Some(x);
        self.n[x].p = Some(y);
        self.fix(x);
        self.fix(y);
        y
    }
    fn rot_right(&mut self, x: usize) -> usize {
        let Some(y) = self.n[x].l else { return x };
        let b = self.n[y].r;
        let parent = self.n[x].p;
        self.n[x].l = b;
        if let Some(b) = b {
            self.n[b].p = Some(x);
        }
        self.replace_child(parent, x, y);
        self.n[y].r = Some(x);
        self.n[x].p = Some(y);
        self.fix(x);
        self.fix(y);
        y
    }
    /// In-order list of (node, depth).
    fn inorder(&self) -> Vec<(usize, i32)> {
        let mut out = Vec::with_capacity(self.n.len());
        let mut stack: Vec<(usize, i32)> = Vec::new();
        let mut cur = self.root.map(|r| (r, 0));
        loop {
            while let Some((c, d)) = cur {
                stack.push((c, d));
                cur = self.n[c].l.map(|l| (l, d + 1));
            }
            let Some((c, d)) = stack.pop() else { break };
            out.push((c, d));
            cur = self.n[c].r.map(|r| (r, d + 1));
        }
        out
    }
}

struct TreeGeo {
    area: Area,
    tall: bool,
    dy: i32,
}

impl TreeGeo {
    fn node_xy(&self, slot: f64, slots: f64, depth: i32, label_len: usize) -> (f64, f64) {
        let cx = self.area.x0 as f64 + (slot + 0.5) * self.area.w as f64 / slots.max(1.0);
        let w = box_w(label_len, self.tall) as f64;
        let y = self.area.y0 + depth * self.dy + i32::from(self.tall);
        ((cx - w / 2.0).round(), y as f64)
    }
}

fn avl_frame(t: &Avl, g: &TreeGeo, hl: &[(u32, Sty)], extra: &[Spr]) -> (Vec<Spr>, Vec<Edge>) {
    let order = t.inorder();
    let slots = order.len() as f64;
    let mut sprs: Vec<Spr> = order
        .iter()
        .enumerate()
        .map(|(k, &(i, d))| {
            let (x, y) = g.node_xy(k as f64, slots, d, 2);
            spr(i as u32 + 1, format!("{:>2}", t.n[i].key), x, y, Sty::Node)
        })
        .collect();
    apply_hl(&mut sprs, hl);
    let mut edges = Vec::new();
    for &(i, _) in &order {
        for c in [t.n[i].l, t.n[i].r].into_iter().flatten() {
            edges.push(Edge {
                a: i as u32 + 1,
                b: c as u32 + 1,
                kind: EKind::Tree,
            });
        }
    }
    sprs.extend_from_slice(extra);
    (sprs, edges)
}

fn tree_geo(area: Area, levels_needed: i32) -> (TreeGeo, i32) {
    let tall = area.h >= (levels_needed - 1) * 4 + 3 && area.w >= 60;
    let dy = if tall {
        (area.h - 3) / (levels_needed - 1).max(1)
    } else {
        (area.h - 1) / (levels_needed - 1).max(1)
    }
    .clamp(if tall { 4 } else { 2 }, if tall { 6 } else { 4 });
    let box_h = if tall { 3 } else { 1 };
    let levels = ((area.h - box_h) / dy + 1).max(1);
    (TreeGeo { area, tall, dy }, levels)
}

fn script_avl(area: Area, rng: &mut SeededRng) -> Script {
    let (g, levels) = tree_geo(area, 5);
    let by_levels = [1usize, 1, 3, 6, 11, 15][levels.clamp(0, 5) as usize];
    let n_max = by_levels.min((area.w / 5).max(1) as usize).max(1);
    let mut t = Avl {
        n: Vec::new(),
        root: None,
    };
    let mut sb = Sb::default();
    let stage = (
        (area.x1() - box_w(2, g.tall) - 1) as f64,
        (area.y0 + i32::from(g.tall)) as f64,
    );
    let mut used = [false; 100];
    // Seed a balanced three-node tree (middle, low, high) so the scene opens populated.
    if n_max >= 6 {
        let mid = 40 + rng.gen_index(20) as u8;
        let lo = 15 + rng.gen_index(20) as u8;
        let hi = 65 + rng.gen_index(25) as u8;
        t.n.push(ANode {
            key: mid,
            l: Some(1),
            r: Some(2),
            p: None,
            h: 2,
        });
        t.n.push(ANode {
            key: lo,
            l: None,
            r: None,
            p: Some(0),
            h: 1,
        });
        t.n.push(ANode {
            key: hi,
            l: None,
            r: None,
            p: Some(0),
            h: 1,
        });
        t.root = Some(0);
        for k in [mid, lo, hi] {
            used[k as usize] = true;
        }
    }
    let seeded = t.n.len();
    for _ in seeded..n_max {
        let mut key = 10 + rng.gen_index(90) as u8;
        while used[key as usize] {
            key = 10 + (key - 9) % 90;
        }
        used[key as usize] = true;
        let id = t.n.len() as u32 + 1;
        let label = format!("{key:>2}");
        let mut newbie = spr(id, label.clone(), stage.0, stage.1, Sty::New);
        newbie.spawn = Some((stage.0 + 8.0, stage.1));
        let (s, e) = avl_frame(&t, &g, &[], std::slice::from_ref(&newbie));
        sb.push(format!("insert {key}"), s, e, Vec::new(), 16);
        // Descend, hovering beside each compared node.
        let mut cur = t.root;
        let mut parent = None;
        let mut left = false;
        while let Some(c) = cur {
            let (s0, _) = avl_frame(&t, &g, &[], &[]);
            let pos = s0
                .iter()
                .find(|s| s.id == c as u32 + 1)
                .map_or(stage, |s| (s.x + box_w(2, g.tall) as f64 + 1.0, s.y));
            left = key < t.n[c].key;
            let hover = spr(id, label.clone(), pos.0, pos.1, Sty::New);
            let (s, e) = avl_frame(&t, &g, &[(c as u32 + 1, Sty::Cmp)], &[hover]);
            let cap = format!(
                "{key} {} {} → {}",
                if left { "<" } else { ">" },
                t.n[c].key,
                if left { "left" } else { "right" }
            );
            sb.push(cap, s, e, Vec::new(), 13);
            parent = Some(c);
            cur = if left { t.n[c].l } else { t.n[c].r };
        }
        let ni = t.n.len();
        t.n.push(ANode {
            key,
            l: None,
            r: None,
            p: parent,
            h: 1,
        });
        match parent {
            None => t.root = Some(ni),
            Some(p) if left => t.n[p].l = Some(ni),
            Some(p) => t.n[p].r = Some(ni),
        }
        let (s, e) = avl_frame(&t, &g, &[(id, Sty::New)], &[]);
        let cap = match parent {
            None => format!("{key} becomes the root"),
            Some(p) => format!(
                "attach {key} as {} child of {}",
                if left { "left" } else { "right" },
                t.n[p].key
            ),
        };
        sb.push(cap, s, e, Vec::new(), 18);
        // Walk up fixing heights; rebalance the first unbalanced ancestor.
        let mut up = parent;
        while let Some(z) = up {
            t.fix(z);
            let bf = t.bf(z);
            if bf.abs() > 1 {
                let zid = z as u32 + 1;
                let (s, e) = avl_frame(&t, &g, &[(zid, Sty::Hot)], &[]);
                sb.push(
                    format!("bf({}) = {bf:+} → unbalanced", t.n[z].key),
                    s,
                    e,
                    Vec::new(),
                    16,
                );
                let mut rots: Vec<(usize, bool)> = Vec::new();
                if bf > 1 {
                    let l = t.n[z].l.unwrap_or(z);
                    if t.bf(l) < 0 {
                        rots.push((l, true));
                    }
                    rots.push((z, false));
                } else {
                    let r = t.n[z].r.unwrap_or(z);
                    if t.bf(r) > 0 {
                        rots.push((r, false));
                    }
                    rots.push((z, true));
                }
                for (node, is_left) in rots {
                    let k = t.n[node].key;
                    let top = if is_left {
                        t.rot_left(node)
                    } else {
                        t.rot_right(node)
                    };
                    let (s, e) = avl_frame(
                        &t,
                        &g,
                        &[(node as u32 + 1, Sty::Hot), (top as u32 + 1, Sty::Cmp)],
                        &[],
                    );
                    let dir = if is_left { "left" } else { "right" };
                    sb.push(format!("rotate {dir} @ {k}"), s, e, Vec::new(), 24);
                }
                // Heights above are restored by the rotation for inserts.
                let mut a = t.n[z].p;
                while let Some(x) = a {
                    t.fix(x);
                    a = t.n[x].p;
                }
                break;
            }
            up = t.n[z].p;
        }
    }
    // Two lookups: one hit, one miss.
    for want_hit in [true, false] {
        let key = if want_hit {
            t.n[rng.gen_index(t.n.len())].key
        } else {
            let mut k = 10 + rng.gen_index(90) as u8;
            while used[k as usize] {
                k = 10 + (k - 9) % 90;
            }
            k
        };
        let mut cur = t.root;
        let mut trail: Vec<(u32, Sty)> = Vec::new();
        while let Some(c) = cur {
            let ck = t.n[c].key;
            let mut hl = trail.clone();
            hl.push((c as u32 + 1, Sty::Cmp));
            let (s, e) = avl_frame(&t, &g, &hl, &[]);
            let cap = if ck == key {
                format!("search {key}: found ✓")
            } else {
                format!(
                    "search {key}: {key} {} {ck}",
                    if key < ck { "<" } else { ">" }
                )
            };
            let hit = ck == key;
            sb.push(cap, s, e, Vec::new(), if hit { 30 } else { 12 });
            if hit {
                break;
            }
            trail.push((c as u32 + 1, Sty::Ghost));
            cur = if key < ck { t.n[c].l } else { t.n[c].r };
        }
        if cur.is_none() {
            let (s, e) = avl_frame(&t, &g, &trail, &[]);
            sb.push(
                format!("search {key}: null → not found ✗"),
                s,
                e,
                Vec::new(),
                30,
            );
        }
    }
    let h = t.ht(t.root);
    let (s, e) = avl_frame(&t, &g, &[], &[]);
    sb.push(
        format!("n = {} · height {h} · every |bf| ≤ 1 ✓", t.n.len()),
        s,
        e,
        Vec::new(),
        50,
    );
    Script {
        title: "AVL TREE",
        sub: "self-balancing BST · |height(L) − height(R)| ≤ 1 · O(log n)".into(),
        tall: g.tall,
        keys: sb.keys,
    }
}

// ───────────────────────────── Hash table ─────────────────────────────

struct HashGeo {
    area: Area,
    tall: bool,
}

impl HashGeo {
    fn bucket_y(&self, i: usize, m: usize) -> f64 {
        let span = (self.area.h - 1 - 2 * i32::from(self.tall)).max(0) as f64;
        let max_step = if self.tall { 4.0 } else { 3.0 };
        let step = if m > 1 {
            (span / (m - 1) as f64).min(max_step)
        } else {
            0.0
        };
        let used = step * (m.max(1) - 1) as f64;
        let top = (self.area.y0 + i32::from(self.tall)) as f64 + ((span - used) / 2.0).floor();
        top + (i as f64 * step).round()
    }
    fn key_x(&self, j: usize) -> f64 {
        let bw = box_w(2, self.tall);
        (self.area.x0 + 5 + bw + 4 + j as i32 * (box_w(2, self.tall) + 4)) as f64
    }
}

fn hash_frame(
    g: &HashGeo,
    m: usize,
    chains: &[Vec<(u32, u8)>],
    hl: &[(u32, Sty)],
    extra: &[Spr],
    link: bool,
) -> (Vec<Spr>, Vec<Edge>, Vec<Deco>) {
    let mut sprs = Vec::new();
    let mut edges = Vec::new();
    let mut decos = Vec::new();
    for b in 0..m {
        let y = g.bucket_y(b, m);
        sprs.push(spr(
            1000 + b as u32,
            format!("{b:>2}"),
            (g.area.x0 + 4) as f64,
            y,
            Sty::Bucket,
        ));
        let chain = chains.get(b).map_or(&[][..], |c| &c[..]);
        if chain.is_empty() || !link {
            decos.push(Deco::Text(
                g.area.x0 + 5 + box_w(2, g.tall),
                y as i32,
                "╶∅".into(),
                Sty::Ghost,
            ));
        }
        let mut prev = 1000 + b as u32;
        for (j, &(id, k)) in chain.iter().enumerate() {
            sprs.push(spr(id, format!("{k:>2}"), g.key_x(j), y, Sty::Node));
            if link {
                edges.push(Edge {
                    a: prev,
                    b: id,
                    kind: EKind::Arrow,
                });
            }
            prev = id;
        }
    }
    apply_hl(&mut sprs, hl);
    sprs.extend_from_slice(extra);
    (sprs, edges, decos)
}

fn script_hash(area: Area, rng: &mut SeededRng) -> Script {
    let tall = area.h >= 33 && area.w >= 70;
    let g = HashGeo { area, tall };
    let rows_per = if tall { 3 } else { 1 };
    let m_big = ((area.h / rows_per) as usize).clamp(2, 11);
    let m_small = (m_big / 2).max(2) | 1;
    let m_big = (m_small * 2 + 1).min(m_big.max(m_small + 1));
    let max_chain = ((area.w - 14) / (box_w(2, tall) + 4)).max(1) as usize;
    let mut m = m_small;
    let mut chains: Vec<Vec<(u32, u8)>> = vec![Vec::new(); m];
    let mut sb = Sb::default();
    let stage = (
        (area.x1() - box_w(2, tall) - 2) as f64,
        (area.y0 + i32::from(tall)) as f64,
    );
    let mut used = [false; 100];
    let mut next_id = 1u32;
    let mut resized = false;
    let total = (m_big * 3 / 2).max(m_small * 2 + 2).min(m_big * max_chain);
    let mut n = 0usize;
    for _ in 0..total {
        let mut key = 10 + rng.gen_index(90) as u8;
        while used[key as usize] {
            key = 10 + (key - 9) % 90;
        }
        used[key as usize] = true;
        let b = key as usize % m;
        if chains[b].len() >= max_chain {
            continue;
        }
        let id = next_id;
        next_id += 1;
        let mut newbie = spr(id, format!("{key:>2}"), stage.0, stage.1, Sty::New);
        newbie.spawn = Some((stage.0 + 8.0, stage.1));
        let (s, e, d) = hash_frame(&g, m, &chains, &[], std::slice::from_ref(&newbie), true);
        sb.push(format!("insert {key}"), s, e, d, 12);
        let mut hot = newbie.clone();
        hot.sty = Sty::Hot;
        hot.spawn = None;
        let bid = 1000 + b as u32;
        let (s, e, d) = hash_frame(&g, m, &chains, &[(bid, Sty::Hot)], &[hot], true);
        sb.push(format!("h({key}) = {key} mod {m} = {b}"), s, e, d, 18);
        chains[b].push((id, key));
        n += 1;
        let (s, e, d) = hash_frame(
            &g,
            m,
            &chains,
            &[(bid, Sty::Hot), (id, Sty::New)],
            &[],
            true,
        );
        let cap = if chains[b].len() > 1 {
            format!("collision → chain {key} at bucket {b}")
        } else {
            format!("bucket {b} ← {key}")
        };
        sb.push(cap, s, e, d, 16);
        if !resized && n > 2 * m && m_big > m {
            resized = true;
            let all: Vec<(u32, Sty)> = (0..m).map(|i| (1000 + i as u32, Sty::Hot)).collect();
            let (s, e, d) = hash_frame(&g, m, &chains, &all, &[], true);
            sb.push(
                format!("load α = {n}/{m} = {:.2} > 2 → grow", n as f64 / m as f64),
                s,
                e,
                d,
                22,
            );
            // New bucket array laid out; keys keep their old spots, unlinked.
            let old = hash_frame(&g, m, &chains, &[], &[], false).0;
            let m2 = m_big;
            let empty: Vec<Vec<(u32, u8)>> = vec![Vec::new(); m2];
            let (mut s, _, d) = hash_frame(&g, m2, &empty, &[], &[], false);
            for o in old.iter().filter(|o| o.id < 1000) {
                let mut o = o.clone();
                o.sty = Sty::Ghost;
                s.push(o);
            }
            for sp in s
                .iter_mut()
                .filter(|sp| sp.id >= 1000 + m as u32 && sp.id < 2000)
            {
                sp.sty = Sty::New;
            }
            sb.push(format!("allocate {m2} buckets"), s, Vec::new(), d, 22);
            let mut fresh: Vec<Vec<(u32, u8)>> = vec![Vec::new(); m2];
            for c in &chains {
                for &(id, k) in c {
                    let nb = k as usize % m2;
                    if fresh[nb].len() < max_chain {
                        fresh[nb].push((id, k));
                    }
                }
            }
            chains = fresh;
            m = m2;
            let (s, e, d) = hash_frame(&g, m, &chains, &[], &[], true);
            sb.push(format!("rehash every key: h(k) = k mod {m}"), s, e, d, 34);
        }
    }
    // Lookup walk along one chain.
    if let Some(b) = (0..m).max_by_key(|&b| chains[b].len()) {
        if let Some(&(_, key)) = chains[b].last() {
            let bid = 1000 + b as u32;
            let (s, e, d) = hash_frame(&g, m, &chains, &[(bid, Sty::Hot)], &[], true);
            sb.push(format!("find {key}: h({key}) = {b}"), s, e, d, 18);
            for j in 0..chains[b].len() {
                let (id, k) = chains[b][j];
                let mut hl = vec![(bid, Sty::Hot)];
                hl.extend(chains[b][..j].iter().map(|&(i, _)| (i, Sty::Ghost)));
                hl.push((id, Sty::Cmp));
                let (s, e, d) = hash_frame(&g, m, &chains, &hl, &[], true);
                let hit = k == key;
                let cap = if hit {
                    format!("find {key}: found after {} probe(s) ✓", j + 1)
                } else {
                    format!("find {key}: {k} ≠ {key} → next")
                };
                sb.push(cap, s, e, d, if hit { 36 } else { 12 });
            }
        }
    }
    let (s, e, d) = hash_frame(&g, m, &chains, &[], &[], true);
    sb.push(
        format!(
            "n = {n} · m = {m} · α = {:.2} · O(1) expected",
            n as f64 / m.max(1) as f64
        ),
        s,
        e,
        d,
        40,
    );
    Script {
        title: "HASH TABLE",
        sub: "separate chaining · h(k) = k mod m · grow when α = n/m > 2".into(),
        tall,
        keys: sb.keys,
    }
}

// ───────────────────────────── Stack & queue ─────────────────────────────

const ITEM_W: i32 = 6;

struct SqGeo {
    sx: i32,
    s_bot: i32,
    qx0: i32,
    qx1: i32,
    qy: i32,
    top_y: i32,
}

fn sq_frame(
    g: &SqGeo,
    stack: &[(u32, u8)],
    queue: &[(u32, u8)],
    hl: &[(u32, Sty)],
    extra: &[Spr],
) -> (Vec<Spr>, Vec<Edge>, Vec<Deco>) {
    let mut sprs = Vec::new();
    for (i, &(id, v)) in stack.iter().enumerate() {
        sprs.push(spr(
            id,
            format!(" {v:>2} "),
            g.sx as f64,
            (g.s_bot - i as i32) as f64,
            Sty::Node,
        ));
    }
    for (i, &(id, v)) in queue.iter().enumerate() {
        let x = g.qx0 + 1 + i as i32 * (ITEM_W + 1);
        sprs.push(spr(
            id,
            format!(" {v:>2} "),
            x as f64,
            g.qy as f64,
            Sty::Node,
        ));
    }
    apply_hl(&mut sprs, hl);
    // Pointer labels.
    let top_y = g.s_bot - stack.len() as i32 + 1;
    let (tl, ty) = if stack.is_empty() {
        ("top ▸ ∅", g.s_bot)
    } else {
        ("top ▸", top_y)
    };
    let tlen = tl.chars().count() as i32;
    sprs.push(spr(
        900,
        tl.into(),
        (g.sx - tlen - 1) as f64,
        ty as f64,
        Sty::Ptr,
    ));
    if !queue.is_empty() {
        sprs.push(spr(
            901,
            "▴front".into(),
            (g.qx0 + 1) as f64,
            (g.qy + 2) as f64,
            Sty::Ptr,
        ));
        let rx = g.qx0 + 1 + (queue.len() as i32 - 1) * (ITEM_W + 1) + ITEM_W - 5;
        sprs.push(spr(
            902,
            "rear▴".into(),
            rx as f64,
            (g.qy + 3) as f64,
            Sty::Ptr,
        ));
    }
    sprs.extend_from_slice(extra);
    // Containers.
    let mut decos = vec![
        Deco::VLine(g.sx - 1, g.top_y, g.s_bot, '│'),
        Deco::VLine(g.sx + ITEM_W, g.top_y, g.s_bot, '│'),
        Deco::HLine(g.sx - 1, g.sx + ITEM_W, g.s_bot + 1, '─'),
        Deco::Text(g.sx - 1, g.s_bot + 1, "└".into(), Sty::Node),
        Deco::Text(g.sx + ITEM_W, g.s_bot + 1, "┘".into(), Sty::Node),
        Deco::Text(g.sx, g.s_bot + 2, "STACK".into(), Sty::Ptr),
        Deco::Text(g.sx + 6, g.s_bot + 2, "LIFO".into(), Sty::Ghost),
        Deco::HLine(g.qx0, g.qx1, g.qy - 1, '═'),
        Deco::HLine(g.qx0, g.qx1, g.qy + 1, '═'),
        Deco::Text(g.qx0, g.qy - 3, "QUEUE".into(), Sty::Ptr),
        Deco::Text(g.qx0 + 6, g.qy - 3, "FIFO".into(), Sty::Ghost),
        Deco::Text(g.qx0 - 2, g.qy, "◂".into(), Sty::Ghost),
        Deco::Text(g.qx1 + 2, g.qy, "◂".into(), Sty::Ghost),
        Deco::Text(g.qx0, g.qy - 2, "◂ dequeue".into(), Sty::Ghost),
        Deco::Text(g.qx1 - 8, g.qy - 2, "enqueue ◂".into(), Sty::Ghost),
    ];
    // Faint slot ticks inside the stack so its capacity reads.
    for y in g.top_y..=g.s_bot {
        decos.push(Deco::Text(g.sx + ITEM_W / 2 - 1, y, "··".into(), Sty::Note));
    }
    (sprs, Vec::new(), decos)
}

fn script_stackq(area: Area, rng: &mut SeededRng) -> Script {
    let s_cap = ((area.h - 4).max(1) as usize).min(8);
    let s_bot = area.y1() - 2;
    let sx = area.x0 + (area.w / 6).max(9);
    let rx0 = sx + ITEM_W + 10;
    let region = (area.x1() - 3 - rx0).max(ITEM_W + 2);
    let q_cap = (((region - 1) / (ITEM_W + 1)).max(1) as usize).min(7);
    let pipe = q_cap as i32 * (ITEM_W + 1) + 1;
    let qx0 = rx0 + (region - pipe) / 2;
    let qx1 = qx0 + pipe;
    let qy = area.y0 + area.h / 2;
    let g = SqGeo {
        sx,
        s_bot,
        qx0,
        qx1,
        qy,
        top_y: s_bot - s_cap as i32 + 1,
    };
    let mut stack: Vec<(u32, u8)> = Vec::new();
    let mut queue: Vec<(u32, u8)> = Vec::new();
    let mut sb = Sb::default();
    let mut next = 1u32;
    for _ in 0..s_cap.min(3) {
        stack.push((next, 1 + rng.gen_index(99) as u8));
        next += 1;
    }
    for _ in 0..2 {
        queue.push((next, 1 + rng.gen_index(99) as u8));
        next += 1;
    }
    let ops = 22;
    for k in 0..ops {
        let on_stack = k % 2 == 0;
        let v = 1 + rng.gen_index(99) as u8;
        if on_stack {
            let fill = stack.len() as f64 / s_cap as f64;
            let push = stack.is_empty() || (stack.len() < s_cap && rng.gen_f64() > fill * 0.8);
            if push {
                let id = next;
                next += 1;
                let mut item = spr(id, format!(" {v:>2} "), sx as f64, area.y0 as f64, Sty::New);
                item.spawn = Some((sx as f64, (area.y0 - 2) as f64));
                let (s, e, d) = sq_frame(&g, &stack, &queue, &[], &[item]);
                sb.push(format!("push {v}"), s, e, d, 12);
                stack.push((id, v));
                let (s, e, d) = sq_frame(&g, &stack, &queue, &[(id, Sty::New)], &[]);
                sb.push(format!("push {v} → top = {v}"), s, e, d, 16);
            } else if let Some(&(id, tv)) = stack.last() {
                let (s, e, d) = sq_frame(&g, &stack, &queue, &[(id, Sty::Hot)], &[]);
                sb.push(format!("pop → {tv}"), s, e, d, 12);
                stack.pop();
                let out = spr(
                    id,
                    format!(" {tv:>2} "),
                    (sx + ITEM_W + 4) as f64,
                    area.y0 as f64,
                    Sty::Ghost,
                );
                let (s, e, d) = sq_frame(&g, &stack, &queue, &[], &[out]);
                sb.push(format!("pop → {tv} (LIFO)"), s, e, d, 16);
            }
        } else {
            let fill = queue.len() as f64 / q_cap as f64;
            let enq = queue.is_empty() || (queue.len() < q_cap && rng.gen_f64() > fill * 0.8);
            if enq {
                let id = next;
                next += 1;
                let mut item = spr(
                    id,
                    format!(" {v:>2} "),
                    (qx1 + 4) as f64,
                    qy as f64,
                    Sty::New,
                );
                item.spawn = Some(((qx1 + 10) as f64, qy as f64));
                let (s, e, d) = sq_frame(&g, &stack, &queue, &[], &[item]);
                sb.push(format!("enqueue {v}"), s, e, d, 10);
                queue.push((id, v));
                let (s, e, d) = sq_frame(&g, &stack, &queue, &[(id, Sty::New)], &[]);
                sb.push(format!("enqueue {v} at rear"), s, e, d, 18);
            } else {
                let (id, fv) = queue[0];
                let (s, e, d) = sq_frame(&g, &stack, &queue, &[(id, Sty::Hot)], &[]);
                sb.push(format!("dequeue → {fv}"), s, e, d, 12);
                queue.remove(0);
                let out = spr(
                    id,
                    format!(" {fv:>2} "),
                    (qx0 - ITEM_W - 4) as f64,
                    qy as f64,
                    Sty::Ghost,
                );
                let (s, e, d) = sq_frame(&g, &stack, &queue, &[], &[out]);
                sb.push(format!("dequeue → {fv} (FIFO), shift"), s, e, d, 20);
            }
        }
    }
    let (s, e, d) = sq_frame(&g, &stack, &queue, &[], &[]);
    sb.push(
        format!(
            "stack depth {} · queue length {} · all ops O(1)",
            stack.len(),
            queue.len()
        ),
        s,
        e,
        d,
        40,
    );
    Script {
        title: "STACK & QUEUE",
        sub: "push/pop at the top (LIFO) · enqueue at rear, dequeue at front (FIFO)".into(),
        tall: false,
        keys: sb.keys,
    }
}

// ───────────────────────────── Linked list ─────────────────────────────

const HEAD_ID: u32 = 800;
const NULL_ID: u32 = 801;
const CUR_ID: u32 = 802;

struct ListGeo {
    x0: i32,
    y: i32,
    step: i32,
    tall: bool,
    drop: i32,
    addr_seed: u64,
}

impl ListGeo {
    fn node_x(&self, i: usize) -> f64 {
        (self.x0 + 7 + i as i32 * self.step) as f64
    }
}

/// `slots[i]` is the column slot of list node `i` (lets the generator open gaps).
fn list_frame(
    g: &ListGeo,
    list: &[(u32, u8)],
    slots: &[usize],
    links: &[(u32, u32)],
    hl: &[(u32, Sty)],
    extra: &[Spr],
    cur: Option<usize>,
) -> (Vec<Spr>, Vec<Edge>, Vec<Deco>) {
    let mut sprs = vec![spr(
        HEAD_ID,
        "head".into(),
        g.x0 as f64,
        g.y as f64,
        Sty::Ptr,
    )];
    for (i, &(id, v)) in list.iter().enumerate() {
        let x = g.node_x(slots.get(i).copied().unwrap_or(i));
        sprs.push(spr(id, format!("{v:>2}"), x, g.y as f64, Sty::Node));
    }
    let last_slot = slots.last().map_or(0, |&s| s + 1);
    sprs.push(spr(
        NULL_ID,
        "∅".into(),
        g.node_x(last_slot),
        g.y as f64,
        Sty::Ptr,
    ));
    apply_hl(&mut sprs, hl);
    if let Some(c) = cur {
        let x = g.node_x(slots.get(c).copied().unwrap_or(c)) + box_w(2, g.tall) as f64 / 2.0 - 3.0;
        let y = g.y - if g.tall { 2 } else { 1 };
        sprs.push(spr(CUR_ID, "cur▾".into(), x.round(), y as f64, Sty::Ptr));
    }
    sprs.extend_from_slice(extra);
    let edges = links
        .iter()
        .map(|&(a, b)| Edge {
            a,
            b,
            kind: EKind::Arrow,
        })
        .collect();
    // Heap addresses ride under each node.
    let mut addrs = Vec::new();
    for s in sprs.iter().filter(|s| s.id < 800) {
        let a = (u64::from(s.id).wrapping_mul(0x9E37_79B9) ^ g.addr_seed) & 0xfff;
        let y = s.y + if g.tall { 2.0 } else { 1.0 };
        let x = s.x + if g.tall { 1.0 } else { 0.0 };
        addrs.push(spr(3000 + s.id, format!("@{a:03x}"), x, y, Sty::Note));
    }
    sprs.extend(addrs);
    (sprs, edges, Vec::new())
}

fn chain_links(list: &[(u32, u8)]) -> Vec<(u32, u32)> {
    let mut v = Vec::with_capacity(list.len() + 1);
    let mut prev = HEAD_ID;
    for &(id, _) in list {
        v.push((prev, id));
        prev = id;
    }
    v.push((prev, NULL_ID));
    v
}

fn script_list(area: Area, rng: &mut SeededRng) -> Script {
    let tall = area.h >= 14 && area.w >= 70;
    let step = box_w(2, tall) + 6;
    let g = ListGeo {
        x0: area.x0 + 1,
        y: area.y0 + area.h / 2 - if tall { 2 } else { 1 },
        step,
        tall,
        drop: if tall { 4 } else { 3 },
        addr_seed: rng.next_u64(),
    };
    let cap = (((area.w - 12) / step) as usize).clamp(2, 9);
    let mut list: Vec<(u32, u8)> = Vec::new();
    let mut next = 1u32;
    let mut used = [false; 100];
    let mut fresh = |rng: &mut SeededRng| {
        let mut v = 1 + rng.gen_index(99) as u8;
        while used[v as usize] {
            v = v % 99 + 1;
        }
        used[v as usize] = true;
        v
    };
    for _ in 0..(cap / 2).max(2).min(cap) {
        list.push((next, fresh(rng)));
        next += 1;
    }
    let mut sb = Sb::default();
    let seq = |n: usize| (0..n).collect::<Vec<usize>>();
    {
        let (s, e, d) = list_frame(
            &g,
            &list,
            &seq(list.len()),
            &chain_links(&list),
            &[],
            &[],
            None,
        );
        sb.push("head → … → ∅".into(), s, e, d, 24);
    }
    let drop_y = (g.y + g.drop) as f64;
    for op in 0..8 {
        let insert = list.len() < 3 || (list.len() < cap && (op % 2 == 0 || rng.gen_f64() < 0.3));
        if insert {
            let v = fresh(rng);
            let at = 1 + rng.gen_index(list.len());
            let id = next;
            next += 1;
            // Walk to the predecessor.
            for c in 0..at {
                let hl = [(list[c].0, Sty::Cmp)];
                let (s, e, d) = list_frame(
                    &g,
                    &list,
                    &seq(list.len()),
                    &chain_links(&list),
                    &hl,
                    &[],
                    Some(c),
                );
                let cap = if c + 1 == at {
                    format!("insert {v} at index {at}: cur = {}", list[c].1)
                } else {
                    format!("insert {v} at index {at}: walk cur → next")
                };
                sb.push(cap, s, e, d, 10);
            }
            // Open a gap and create the node beneath it.
            let slots: Vec<usize> = (0..list.len())
                .map(|i| if i >= at { i + 1 } else { i })
                .collect();
            let mut node = spr(id, format!("{v:>2}"), g.node_x(at), drop_y, Sty::New);
            node.spawn = Some((g.node_x(at), drop_y + 3.0));
            let pred = list[at - 1].0;
            let hl = [(pred, Sty::Cmp)];
            let (s, e, d) = list_frame(
                &g,
                &list,
                &slots,
                &chain_links(&list),
                &hl,
                std::slice::from_ref(&node),
                Some(at - 1),
            );
            sb.push(format!("new node {v}"), s, e, d, 18);
            let succ = list.get(at).map_or(NULL_ID, |n| n.0);
            let mut links = chain_links(&list);
            links.push((id, succ));
            let (s, e, d) = list_frame(
                &g,
                &list,
                &slots,
                &links,
                &hl,
                std::slice::from_ref(&node),
                Some(at - 1),
            );
            sb.push(format!("{v}.next = cur.next"), s, e, d, 18);
            for l in links.iter_mut() {
                if l.0 == pred {
                    l.1 = id;
                }
            }
            let (s, e, d) = list_frame(
                &g,
                &list,
                &slots,
                &links,
                &[(pred, Sty::Hot)],
                std::slice::from_ref(&node),
                Some(at - 1),
            );
            sb.push(format!("cur.next = {v}"), s, e, d, 18);
            list.insert(at, (id, v));
            let (s, e, d) = list_frame(
                &g,
                &list,
                &seq(list.len()),
                &chain_links(&list),
                &[(id, Sty::New)],
                &[],
                None,
            );
            sb.push(
                format!("inserted {v} · O(1) relink after O(n) walk"),
                s,
                e,
                d,
                20,
            );
        } else {
            let at = 1 + rng.gen_index(list.len() - 1);
            let (tid, tv) = list[at];
            for c in 0..at {
                let hl = [(list[c].0, Sty::Cmp), (tid, Sty::Hot)];
                let (s, e, d) = list_frame(
                    &g,
                    &list,
                    &seq(list.len()),
                    &chain_links(&list),
                    &hl,
                    &[],
                    Some(c),
                );
                sb.push(format!("delete {tv}: cur = {}", list[c].1), s, e, d, 10);
            }
            let pred = list[at - 1].0;
            let succ = list.get(at + 1).map_or(NULL_ID, |n| n.0);
            let slots = seq(list.len());
            let rest: Vec<(u32, u8)> = list.iter().copied().filter(|n| n.0 != tid).collect();
            let rest_slots: Vec<usize> = (0..list.len()).filter(|&i| i != at).collect();
            let mut links = chain_links(&rest);
            links.push((tid, succ));
            let ghost = spr(
                tid,
                format!("{tv:>2}"),
                g.node_x(slots[at]),
                drop_y,
                Sty::Ghost,
            );
            let (s, e, d) = list_frame(
                &g,
                &rest,
                &rest_slots,
                &links,
                &[(pred, Sty::Hot)],
                std::slice::from_ref(&ghost),
                Some(at - 1),
            );
            sb.push(format!("cur.next = {tv}.next (bypass)"), s, e, d, 20);
            let gone = spr(
                tid,
                format!("{tv:>2}"),
                g.node_x(slots[at]),
                drop_y + 4.0,
                Sty::Ghost,
            );
            list.remove(at);
            let (s, e, d) = list_frame(
                &g,
                &list,
                &seq(list.len()),
                &chain_links(&list),
                &[],
                std::slice::from_ref(&gone),
                None,
            );
            sb.push(format!("free {tv} · close the gap"), s, e, d, 20);
        }
    }
    let (s, e, d) = list_frame(
        &g,
        &list,
        &seq(list.len()),
        &chain_links(&list),
        &[],
        &[],
        None,
    );
    sb.push(
        format!("length {} · access O(n) · splice O(1)", list.len()),
        s,
        e,
        d,
        40,
    );
    Script {
        title: "LINKED LIST",
        sub: "singly linked · each node holds a value and a next pointer".into(),
        tall,
        keys: sb.keys,
    }
}

// ───────────────────────────── Binary heap ─────────────────────────────

struct HeapGeo {
    tree: TreeGeo,
    ax0: i32,
    ay: i32,
    astep: i32,
}

fn heap_frame(
    g: &HeapGeo,
    h: &[(u32, u8)],
    hl: &[(u32, Sty)],
    extra: &[Spr],
) -> (Vec<Spr>, Vec<Edge>, Vec<Deco>) {
    let mut sprs = Vec::new();
    let mut edges = Vec::new();
    let mut decos = Vec::new();
    for (i, &(id, v)) in h.iter().enumerate() {
        let level = (usize::BITS - (i + 1).leading_zeros() - 1) as i32;
        let first = (1usize << level) - 1;
        let j = i - first;
        let (x, y) = g.tree.node_xy(j as f64, (1usize << level) as f64, level, 2);
        sprs.push(spr(id, format!("{v:>2}"), x, y, Sty::Node));
        sprs.push(spr(
            500 + id,
            format!("{v:>2}"),
            (g.ax0 + i as i32 * g.astep) as f64,
            g.ay as f64,
            Sty::Node,
        ));
        if i > 0 {
            edges.push(Edge {
                a: h[(i - 1) / 2].0,
                b: id,
                kind: EKind::Tree,
            });
        }
    }
    let n = h.len().max(1);
    let below = if g.tree.tall { 2 } else { 1 };
    for i in 0..n.max(8) {
        decos.push(Deco::Text(
            g.ax0 + i as i32 * g.astep + g.astep / 2 - 1,
            g.ay + below,
            format!("{i:<2}"),
            Sty::Note,
        ));
    }
    decos.push(Deco::Text(g.ax0 - 3, g.ay, "a".into(), Sty::Ptr));
    let mut hl2: Vec<(u32, Sty)> = hl.to_vec();
    hl2.extend(hl.iter().map(|&(id, s)| (500 + id, s)));
    apply_hl(&mut sprs, &hl2);
    for e in extra {
        sprs.push(e.clone());
        let mut twin = e.clone();
        twin.id += 500;
        sprs.push(twin);
    }
    (sprs, edges, decos)
}

fn script_heap(area: Area, rng: &mut SeededRng) -> Script {
    let tree_area = Area {
        x0: area.x0,
        y0: area.y0,
        w: area.w,
        h: (area.h - 6).max(1),
    };
    let (tree, levels) = tree_geo(tree_area, 4);
    let by_levels = [1usize, 1, 3, 7, 15][levels.clamp(0, 4) as usize];
    let astep = box_w(2, tree.tall) + 1;
    let n_max = by_levels
        .min(((area.w - 6) / astep).max(1) as usize)
        .min(15);
    let ax0 = area.x0 + ((area.w - n_max.max(8) as i32 * astep) / 2).max(3);
    let ay = area.y1() - if tree.tall { 2 } else { 1 };
    let stage_x = (area.x1() - box_w(2, tree.tall) - 1) as f64;
    let stage = (stage_x, (area.y0 + i32::from(tree.tall)) as f64);
    let g = HeapGeo {
        tree,
        ax0,
        ay,
        astep,
    };
    let mut h: Vec<(u32, u8)> = Vec::new();
    let mut sb = Sb::default();
    let mut next = 1u32;
    if n_max >= 7 {
        let a = 5 + rng.gen_index(20) as u8;
        for v in [
            a,
            a + 20 + rng.gen_index(30) as u8,
            a + 25 + rng.gen_index(30) as u8,
        ] {
            h.push((next, v));
            next += 1;
        }
    }
    let fill = (n_max * 3 / 4).max(1).saturating_sub(h.len());
    let mut ops: Vec<bool> = vec![true; fill];
    for k in 0..6 {
        ops.push(k % 2 == 0);
    }
    for insert in ops {
        if insert && h.len() < n_max {
            let v = 1 + rng.gen_index(98) as u8;
            let id = next;
            next += 1;
            h.push((id, v));
            let mut i = h.len() - 1;
            let mut hl = vec![(id, Sty::New)];
            let (mut s, e, d) = heap_frame(&g, &h, &hl, &[]);
            for sp in s.iter_mut().filter(|sp| sp.id == id) {
                sp.spawn = Some(stage);
            }
            sb.push(format!("insert {v} → a[{i}]"), s, e, d, 16);
            while i > 0 {
                let p = (i - 1) / 2;
                hl = vec![(h[i].0, Sty::Cmp), (h[p].0, Sty::Cmp)];
                let (s, e, d) = heap_frame(&g, &h, &hl, &[]);
                let smaller = h[i].1 < h[p].1;
                sb.push(
                    format!(
                        "sift-up: a[{i}]={} {} parent a[{p}]={}",
                        h[i].1,
                        if smaller { "<" } else { "≥" },
                        h[p].1
                    ),
                    s,
                    e,
                    d,
                    12,
                );
                if !smaller {
                    break;
                }
                h.swap(i, p);
                let (s, e, d) = heap_frame(&g, &h, &[(h[p].0, Sty::Hot)], &[]);
                sb.push(format!("swap a[{i}] ↔ a[{p}]"), s, e, d, 16);
                i = p;
            }
        } else if !h.is_empty() {
            let (rid, rv) = h[0];
            let (s, e, d) = heap_frame(&g, &h, &[(rid, Sty::Hot)], &[]);
            sb.push(format!("extract-min → {rv}"), s, e, d, 14);
            let last = h.len() - 1;
            h.swap(0, last);
            h.pop();
            let mut out = spr(rid, format!("{rv:>2}"), stage.0, stage.1, Sty::Ghost);
            out.spawn = None;
            let hl: Vec<(u32, Sty)> = h
                .first()
                .map(|&(id, _)| (id, Sty::Hot))
                .into_iter()
                .collect();
            let (mut s, e, d) = heap_frame(&g, &h, &hl, &[]);
            s.push(out.clone());
            let mut twin = out;
            twin.id += 500;
            twin.y = (g.ay - 2) as f64;
            s.push(twin);
            sb.push("move last into a[0]".to_string(), s, e, d, 18);
            let mut i = 0;
            loop {
                let l = 2 * i + 1;
                if l >= h.len() {
                    break;
                }
                let r = l + 1;
                let c = if r < h.len() && h[r].1 < h[l].1 { r } else { l };
                let mut hl = vec![(h[i].0, Sty::Hot), (h[l].0, Sty::Cmp)];
                if r < h.len() {
                    hl.push((h[r].0, Sty::Cmp));
                }
                let (s, e, d) = heap_frame(&g, &h, &hl, &[]);
                let swap = h[c].1 < h[i].1;
                sb.push(
                    format!(
                        "sift-down: {} vs min child {}{}",
                        h[i].1,
                        h[c].1,
                        if swap { " → swap" } else { " → stop" }
                    ),
                    s,
                    e,
                    d,
                    12,
                );
                if !swap {
                    break;
                }
                h.swap(i, c);
                let (s, e, d) = heap_frame(&g, &h, &[(h[c].0, Sty::Hot)], &[]);
                sb.push(format!("swap a[{i}] ↔ a[{c}]"), s, e, d, 16);
                i = c;
            }
        }
    }
    let (s, e, d) = heap_frame(&g, &h, &[], &[]);
    sb.push(
        format!(
            "min-heap of {} · parent(i) = (i−1)/2 · children 2i+1, 2i+2",
            h.len()
        ),
        s,
        e,
        d,
        44,
    );
    Script {
        title: "BINARY MIN-HEAP",
        sub: "complete tree stored in an array · insert / extract-min O(log n)".into(),
        tall: g.tree.tall,
        keys: sb.keys,
    }
}

// ───────────────────────────── Player ─────────────────────────────

struct StructAnim {
    pal: Pal,
    cols: usize,
    rows: usize,
    area: Area,
    hud: bool,
    step: u64,
    seed: u64,
    scene: u64,
    script: Script,
    key: usize,
    key_step: u32,
}

fn empty_script() -> Script {
    Script {
        title: "",
        sub: String::new(),
        tall: false,
        keys: vec![Key {
            cap: String::new(),
            sprs: Vec::new(),
            edges: Vec::new(),
            decos: Vec::new(),
            dur: 120,
        }],
    }
}

impl StructAnim {
    fn new(name: &str) -> Self {
        Self {
            pal: palette(name),
            cols: 0,
            rows: 0,
            area: Area::default(),
            hud: false,
            step: 0,
            seed: 0x57A7_0C75,
            scene: 0,
            script: empty_script(),
            key: 0,
            key_step: 0,
        }
    }

    fn relayout(&mut self, cols: usize, rows: usize) {
        self.cols = cols;
        self.rows = rows;
        let (c, r) = (cols as i32, rows as i32);
        self.hud = r >= 14 && c >= 44;
        self.area = if self.hud {
            Area {
                x0: 2,
                y0: 3,
                w: c - 4,
                h: r - 6,
            }
        } else {
            Area {
                x0: 1,
                y0: 0,
                w: c - 2,
                h: r - 2,
            }
        };
        self.load_scene();
    }

    fn load_scene(&mut self) {
        let mut rng =
            SeededRng::from_seed(self.seed ^ self.scene.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let a = self.area;
        self.script = if a.w < 24 || a.h < 6 {
            empty_script()
        } else {
            match self.scene % SCENES as u64 {
                0 => script_avl(a, &mut rng),
                1 => script_hash(a, &mut rng),
                2 => script_stackq(a, &mut rng),
                3 => script_list(a, &mut rng),
                _ => script_heap(a, &mut rng),
            }
        };
        if self.script.keys.is_empty() {
            self.script = empty_script();
        }
        self.key = 0;
        self.key_step = 0;
    }

    fn resync(&mut self, target: u64) {
        self.seed = resync_seed(0x57A7_0C75, self.cols, self.rows, target);
        self.scene = target / 1500;
        self.step = target;
        self.load_scene();
    }

    fn step_sim(&mut self) {
        self.step += 1;
        self.key_step += 1;
        if self.key_step >= self.script.keys[self.key].dur {
            self.key_step = 0;
            self.key += 1;
            if self.key >= self.script.keys.len() {
                self.scene = self.scene.wrapping_add(1);
                self.load_scene();
            }
        }
    }

    fn style(&self, sty: Sty) -> (Rgb, Rgb, u8) {
        let p = &self.pal;
        match sty {
            Sty::Node => (p.frame, p.label, ATTR_NORMAL),
            Sty::Hot => (p.hot, p.hot, ATTR_BOLD),
            Sty::Cmp => (p.cmp, p.cmp, ATTR_BOLD),
            Sty::New => (p.new, p.new, ATTR_BOLD),
            Sty::Ghost => (p.ghost, p.ghost, ATTR_DIM),
            Sty::Bucket => (scale_rgb(p.frame, 0.75), p.hud, ATTR_NORMAL),
            Sty::Ptr => (p.text, p.hud, ATTR_NORMAL),
            Sty::Note => (p.ghost, scale_rgb(p.text, 0.8), ATTR_DIM),
        }
    }

    fn draw(&self, surf: &mut Surface, alpha: f64) {
        let key = &self.script.keys[self.key];
        let prev = self.key.checked_sub(1).map(|k| &self.script.keys[k]);
        let tall = self.script.tall;
        let p = &self.pal;
        let prog = (self.key_step as f64 + alpha) / (key.dur as f64 * TWEEN_SHARE);
        let f = ease_in_out_cubic(prog.clamp(0.0, 1.0));
        // Interpolated sprite positions.
        let mut placed: Vec<(i32, i32, i32, &Spr, bool)> = Vec::with_capacity(key.sprs.len());
        for s in &key.sprs {
            let from = prev
                .and_then(|pk| pk.sprs.iter().find(|q| q.id == s.id))
                .map(|q| (q.x, q.y));
            let fresh = from.is_none();
            let (fx, fy) = from.or(s.spawn).unwrap_or((s.x, s.y));
            let x = (fx + (s.x - fx) * f).round() as i32;
            let y = (fy + (s.y - fy) * f).round() as i32;
            placed.push((
                x,
                y,
                spr_w(s, tall),
                s,
                fresh && s.spawn.is_none() && f < 0.5,
            ));
        }
        let find = |id: u32| placed.iter().find(|q| q.3.id == id);

        // Decorations.
        let deco_c = scale_rgb(p.frame, 0.7);
        for d in &key.decos {
            match d {
                Deco::Text(x, y, s, sty) => {
                    let (_, c, a) = self.style(*sty);
                    let a = if *sty == Sty::Node { ATTR_NORMAL } else { a };
                    let c = if *sty == Sty::Node { deco_c } else { c };
                    surf.draw_text(*x, *y, s, Some(c), None, a);
                }
                Deco::HLine(x0, x1, y, ch) => {
                    for x in *x0..=*x1 {
                        surf.set_glyph(x, *y, *ch, Some(deco_c), ATTR_NORMAL);
                    }
                }
                Deco::VLine(x, y0, y1, ch) => {
                    for y in *y0..=*y1 {
                        surf.set_glyph(*x, y, *ch, Some(deco_c), ATTR_NORMAL);
                    }
                }
            }
        }

        // Edges.
        let mut junctions: Vec<(i32, i32, u8, bool)> = Vec::new();
        for e in &key.edges {
            let (Some(a), Some(b)) = (find(e.a), find(e.b)) else {
                continue;
            };
            let calm = |s: Sty| matches!(s, Sty::Node | Sty::Bucket | Sty::Ptr | Sty::Note);
            let hot = !calm(a.3.sty) || !calm(b.3.sty);
            let ghost = a.3.sty == Sty::Ghost || b.3.sty == Sty::Ghost;
            let (c, attr) = if ghost {
                (p.ghost, ATTR_DIM)
            } else if hot {
                (lerp_rgb(p.edge, p.hot, 0.6), ATTR_BOLD)
            } else {
                (p.edge, ATTR_NORMAL)
            };
            match e.kind {
                EKind::Tree => {
                    let ax = a.0 + a.2 / 2;
                    let bx = b.0 + b.2 / 2;
                    let r0 = a.1 + if tall { 2 } else { 1 };
                    let btop = b.1 - if tall { 1 } else { 0 };
                    if btop - 1 < r0 {
                        continue;
                    }
                    let (lo, hi) = (ax.min(bx), ax.max(bx));
                    for x in lo + 1..hi {
                        surf.set_glyph(x, r0, '─', Some(c), attr);
                    }
                    let corner = match bx.cmp(&ax) {
                        std::cmp::Ordering::Greater => '╮',
                        std::cmp::Ordering::Less => '╭',
                        std::cmp::Ordering::Equal => '│',
                    };
                    if bx != ax {
                        surf.set_glyph(bx, r0, corner, Some(c), attr);
                    }
                    for y in r0 + 1..btop {
                        surf.set_glyph(bx, y, '│', Some(c), attr);
                    }
                    let bit = match bx.cmp(&ax) {
                        std::cmp::Ordering::Greater => 2,
                        std::cmp::Ordering::Less => 1,
                        std::cmp::Ordering::Equal => 4,
                    };
                    if let Some(j) = junctions.iter_mut().find(|j| j.0 == ax && j.1 == r0) {
                        j.2 |= bit;
                        j.3 |= hot;
                    } else {
                        junctions.push((ax, r0, bit, hot));
                    }
                }
                EKind::Arrow => {
                    let ax = a.0 + a.2;
                    let ay = a.1;
                    let end = b.0 - 1;
                    let by = b.1;
                    if ay == by {
                        if end > ax {
                            for x in ax..end {
                                surf.set_glyph(x, ay, '─', Some(c), attr);
                            }
                            surf.set_glyph(end, ay, '▶', Some(c), attr);
                        }
                    } else if end - ax >= 2 {
                        let mx = (ax + end) / 2;
                        for x in ax..mx {
                            surf.set_glyph(x, ay, '─', Some(c), attr);
                        }
                        let down = by > ay;
                        surf.set_glyph(mx, ay, if down { '╮' } else { '╯' }, Some(c), attr);
                        let (y0, y1) = (ay.min(by), ay.max(by));
                        for y in y0 + 1..y1 {
                            surf.set_glyph(mx, y, '│', Some(c), attr);
                        }
                        surf.set_glyph(mx, by, if down { '╰' } else { '╭' }, Some(c), attr);
                        for x in mx + 1..end {
                            surf.set_glyph(x, by, '─', Some(c), attr);
                        }
                        surf.set_glyph(end, by, '▶', Some(c), attr);
                    }
                }
            }
        }
        for (x, y, mask, hot) in junctions {
            let g = match mask {
                3 => '┴',
                1 => '┘',
                2 => '└',
                4 => '│',
                5 => '┤',
                6 => '├',
                _ => '┼',
            };
            let (c, a) = if hot {
                (lerp_rgb(p.edge, p.hot, 0.6), ATTR_BOLD)
            } else {
                (p.edge, ATTR_NORMAL)
            };
            surf.set_glyph(x, y, g, Some(c), a);
        }

        // Sprites: ghosts first, highlighted last so they sit on top.
        let rank = |s: Sty| match s {
            Sty::Ghost | Sty::Note => 0,
            Sty::Ptr => 1,
            Sty::Node | Sty::Bucket => 2,
            _ => 3,
        };
        let mut order: Vec<usize> = (0..placed.len()).collect();
        order.sort_by_key(|&i| rank(placed[i].3.sty));
        for i in order {
            let (x, y, w, s, fading) = placed[i];
            let (fc, lc, mut a) = self.style(s.sty);
            if fading {
                a = ATTR_DIM;
            }
            if matches!(s.sty, Sty::Ptr | Sty::Note) {
                surf.draw_text(x, y, &s.label, Some(lc), None, a);
                continue;
            }
            let label_a = if a == ATTR_NORMAL { ATTR_BOLD } else { a };
            if tall {
                surf.set_glyph(x, y - 1, '╭', Some(fc), a);
                surf.set_glyph(x + w - 1, y - 1, '╮', Some(fc), a);
                surf.set_glyph(x, y + 1, '╰', Some(fc), a);
                surf.set_glyph(x + w - 1, y + 1, '╯', Some(fc), a);
                for xx in x + 1..x + w - 1 {
                    surf.set_glyph(xx, y - 1, '─', Some(fc), a);
                    surf.set_glyph(xx, y + 1, '─', Some(fc), a);
                }
                surf.set_glyph(x, y, '│', Some(fc), a);
                surf.set_glyph(x + w - 1, y, '│', Some(fc), a);
                surf.draw_text(x + 2, y, &s.label, Some(lc), None, label_a);
            } else {
                let (l, r) = if (1000..2000).contains(&s.id) {
                    ('▕', '▏')
                } else {
                    ('[', ']')
                };
                surf.set_glyph(x, y, l, Some(fc), a);
                surf.set_glyph(x + w - 1, y, r, Some(fc), a);
                surf.draw_text(x + 1, y, &s.label, Some(lc), None, label_a);
            }
        }
    }

    fn draw_hud(&self, surf: &mut Surface, alpha: f64) {
        let p = &self.pal;
        let cols = self.cols as i32;
        let rows = self.rows as i32;
        surf.draw_text(1, 0, "DATA STRUCTURES", Some(p.text), None, ATTR_DIM);
        surf.draw_text(17, 0, "◆", Some(p.hud), None, ATTR_BOLD);
        surf.draw_text(19, 0, self.script.title, Some(p.hud), None, ATTR_BOLD);
        surf.draw_text(1, 1, &self.script.sub, Some(p.text), None, ATTR_NORMAL);
        let names = ["AVL", "hash", "stack·queue", "list", "heap"];
        let total: i32 = names.iter().map(|n| n.chars().count() as i32 + 3).sum();
        let mut x = cols - total;
        if x > 21 + self.script.title.chars().count() as i32 {
            let cur = (self.scene % SCENES as u64) as usize;
            for (k, n) in names.iter().enumerate() {
                let (g, c, a) = if k == cur {
                    ('●', p.hud, ATTR_BOLD)
                } else {
                    ('○', p.text, ATTR_DIM)
                };
                surf.set_glyph(x, 0, g, Some(c), a);
                surf.draw_text(x + 1, 0, n, Some(c), None, a);
                x += n.chars().count() as i32 + 3;
            }
        }
        for xx in 1..cols - 1 {
            surf.set_glyph(xx, 2, '─', Some(scale_rgb(p.text, 0.45)), ATTR_DIM);
            surf.set_glyph(xx, rows - 3, '─', Some(scale_rgb(p.text, 0.45)), ATTR_DIM);
        }
        // Caption with a typewriter reveal, then a short history trail.
        let key = &self.script.keys[self.key];
        let typed = ((self.key_step as f64 + alpha) * 2.5) as usize + 1;
        let cap: String = key.cap.chars().take(typed).collect();
        let y = rows - 2;
        surf.draw_text(1, y, "▸", Some(p.hot), None, ATTR_BOLD);
        surf.draw_text(3, y, &cap, Some(p.label), None, ATTR_BOLD);
        let mut x = 3 + key.cap.chars().count() as i32 + 3;
        let mut last = key.cap.as_str();
        let mut shown = 0;
        for k in (0..self.key).rev() {
            let c = self.script.keys[k].cap.as_str();
            if c == last {
                continue;
            }
            last = c;
            let w = c.chars().count() as i32;
            if x + w + 2 >= cols || shown >= 3 {
                break;
            }
            let col = scale_rgb(p.text, 0.9 - 0.2 * shown as f64);
            surf.draw_text(x, y, "‹", Some(p.text), None, ATTR_DIM);
            surf.draw_text(x + 2, y, c, Some(col), None, ATTR_DIM);
            x += w + 5;
            shown += 1;
        }
        // Scene progress bar.
        let total_steps: u32 = self.script.keys.iter().map(|k| k.dur).sum();
        let done: u32 = self.script.keys[..self.key]
            .iter()
            .map(|k| k.dur)
            .sum::<u32>()
            + self.key_step;
        let frac = done as f64 / total_steps.max(1) as f64;
        let bw = cols - 2;
        let filled = (frac * bw as f64).round() as i32;
        for xx in 0..bw {
            let (g, c, a) = if xx < filled {
                ('━', scale_rgb(p.hud, 0.8), ATTR_NORMAL)
            } else {
                ('─', scale_rgb(p.text, 0.35), ATTR_DIM)
            };
            surf.set_glyph(1 + xx, rows - 1, g, Some(c), a);
        }
    }
}

impl Animation for StructAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 8 || surf.rows < 4 {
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
        self.draw(surf, alpha);
        if self.hud {
            self.draw_hud(surf, alpha);
        } else {
            let key = &self.script.keys[self.key];
            let y = self.rows as i32 - 1;
            surf.draw_text(0, y, "▸", Some(self.pal.hot), None, ATTR_BOLD);
            surf.draw_text(2, y, &key.cap, Some(self.pal.label), None, ATTR_NORMAL);
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(StructAnim::new(palette)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_avl(t: &Avl, i: Option<usize>) -> i32 {
        let Some(i) = i else { return 0 };
        let l = check_avl(t, t.n[i].l);
        let r = check_avl(t, t.n[i].r);
        assert!((l - r).abs() <= 1, "unbalanced at {}", t.n[i].key);
        1 + l.max(r)
    }

    #[test]
    fn avl_rotations_keep_order_and_balance() {
        let mut t = Avl {
            n: Vec::new(),
            root: None,
        };
        let mut rng = SeededRng::from_seed(3);
        for _ in 0..40 {
            let key = rng.gen_index(250) as u8;
            let mut cur = t.root;
            let mut parent = None;
            let mut left = false;
            while let Some(c) = cur {
                left = key < t.n[c].key;
                parent = Some(c);
                cur = if left { t.n[c].l } else { t.n[c].r };
            }
            let ni = t.n.len();
            t.n.push(ANode {
                key,
                l: None,
                r: None,
                p: parent,
                h: 1,
            });
            match parent {
                None => t.root = Some(ni),
                Some(p) if left => t.n[p].l = Some(ni),
                Some(p) => t.n[p].r = Some(ni),
            }
            let mut up = parent;
            while let Some(z) = up {
                t.fix(z);
                let bf = t.bf(z);
                if bf > 1 {
                    let l = t.n[z].l.unwrap();
                    if t.bf(l) < 0 {
                        t.rot_left(l);
                    }
                    t.rot_right(z);
                } else if bf < -1 {
                    let r = t.n[z].r.unwrap();
                    if t.bf(r) > 0 {
                        t.rot_right(r);
                    }
                    t.rot_left(z);
                }
                up = t.n[z].p;
            }
        }
        check_avl(&t, t.root);
        let keys: Vec<u8> = t.inorder().iter().map(|&(i, _)| t.n[i].key).collect();
        assert!(keys.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(keys.len(), 40);
    }
}
