//! Sorting showcase: a shuffled array of eighth-block bars is sorted by eight classic
//! algorithms in rotation (bubble, insertion, selection, quick, merge, heap, shell, radix).
//!
//! Each episode records the chosen algorithm's full operation trace up front (compares,
//! swaps, writes, pivots, partitions) and replays it at a fixed 30 Hz step rate, so every
//! algorithm takes a similar wall time while the counters show how much work it really did.
//! Bars ease toward their values between steps; swaps flash with an arc, compared pairs get
//! markers, sorted regions settle into a calm tone and a final sweep verifies the order.

use anim_core::{
    build_oklab_lut, lerp_rgb, scale_rgb, AirflowOpts, AnimError, Animation, AnimationMeta, Rgb,
    Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
};

use super::util::{resync_seed, run_budgeted, sim_target, SeededRng};

/// Simulation steps per second.
const RATE: f64 = 30.0;
/// Target number of playback steps for the sorting phase (~11 s).
const SORT_STEPS: usize = 330;
const SHUFFLE_STEPS: u32 = 40;
const VERIFY_STEPS: u32 = 50;
const HOLD_STEPS: u32 = 60;
/// Max catch-up steps per frame before resyncing to a fresh episode.
const CATCHUP_CAP: u64 = 900;
/// Steps a swap flash stays visible.
const FLASH_STEPS: f64 = 7.0;
const MAX_BARS: usize = 72;
const RACE_W: i32 = 30;

const EIGHTHS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
const HBAR: [char; 8] = ['▏', '▎', '▍', '▌', '▋', '▊', '▉', '█'];

pub const META: AnimationMeta = AnimationMeta {
    slug: "sorting",
    title: "Sorting Algorithm Parade",
    description: "A shuffled row of gradient bars is sorted by bubble, insertion, selection, quick, merge, heap, shell and radix sort in turn, with compared pairs marked, swaps flashing under arcs, pivots and partitions bracketed, a live access heat strip, and a final green sweep verifying the order.",
    modality: "Eighth-Block Bars + Box Drawing HUD",
    bundle: "algorithms",
    palettes: &["spectrum", "ember", "glacier"],
    palette_swatches: &[
        [(146, 92, 255), (64, 214, 226), (250, 204, 72)],
        [(150, 30, 42), (246, 128, 40), (255, 226, 150)],
        [(36, 64, 140), (70, 190, 210), (226, 246, 255)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

struct AlgoInfo {
    name: &'static str,
    short: &'static str,
    big_o: &'static str,
}

const ALGOS: [AlgoInfo; 8] = [
    AlgoInfo {
        name: "BUBBLE SORT",
        short: "bubble",
        big_o: "O(n²) time · O(1) space · stable",
    },
    AlgoInfo {
        name: "INSERTION SORT",
        short: "insertion",
        big_o: "O(n²) worst · O(n) best · stable",
    },
    AlgoInfo {
        name: "SELECTION SORT",
        short: "selection",
        big_o: "O(n²) always · O(n) swaps",
    },
    AlgoInfo {
        name: "QUICKSORT",
        short: "quick",
        big_o: "O(n log n) avg · O(n²) worst · Lomuto",
    },
    AlgoInfo {
        name: "MERGE SORT",
        short: "merge",
        big_o: "O(n log n) · O(n) aux · stable",
    },
    AlgoInfo {
        name: "HEAPSORT",
        short: "heap",
        big_o: "O(n log n) · in-place · max-heap",
    },
    AlgoInfo {
        name: "SHELL SORT",
        short: "shell",
        big_o: "≈O(n^1.3) · Ciura gap sequence",
    },
    AlgoInfo {
        name: "RADIX SORT",
        short: "radix",
        big_o: "O(d·(n+b)) · LSD base 4 · 0 compares",
    },
];

/// One recorded step of an algorithm's trace.
#[derive(Clone, Copy, Debug)]
enum Op {
    Cmp(u16, u16),
    Swap(u16, u16),
    Set(u16, u16),
    Read(u16),
    Pivot(u16),
    NoPivot,
    Range(u16, u16),
    Sorted(u16),
    SortedAll,
    Gap(u16),
    Digit(u16),
}

impl Op {
    fn costly(self) -> bool {
        matches!(
            self,
            Op::Cmp(..) | Op::Swap(..) | Op::Set(..) | Op::Read(..)
        )
    }
}

/// Records operations while running an algorithm on a scratch array.
struct Rec {
    a: Vec<u16>,
    ops: Vec<Op>,
}

impl Rec {
    /// Records a compare and returns `a[i] > a[j]`.
    fn gt(&mut self, i: usize, j: usize) -> bool {
        self.ops.push(Op::Cmp(i as u16, j as u16));
        self.a[i] > self.a[j]
    }
    fn swap(&mut self, i: usize, j: usize) {
        if i != j {
            self.ops.push(Op::Swap(i as u16, j as u16));
            self.a.swap(i, j);
        }
    }
    fn set(&mut self, i: usize, v: u16) {
        self.ops.push(Op::Set(i as u16, v));
        self.a[i] = v;
    }
    fn push(&mut self, op: Op) {
        self.ops.push(op);
    }
}

fn rec_bubble(r: &mut Rec) {
    let n = r.a.len();
    for i in 0..n {
        let mut swapped = false;
        for j in 0..n - 1 - i {
            if r.gt(j, j + 1) {
                r.swap(j, j + 1);
                swapped = true;
            }
        }
        r.push(Op::Sorted((n - 1 - i) as u16));
        if !swapped {
            break;
        }
    }
}

fn rec_insertion(r: &mut Rec) {
    let n = r.a.len();
    for i in 1..n {
        r.push(Op::Range(0, i as u16));
        let mut j = i;
        while j > 0 && r.gt(j - 1, j) {
            r.swap(j - 1, j);
            j -= 1;
        }
    }
}

fn rec_selection(r: &mut Rec) {
    let n = r.a.len();
    for i in 0..n.saturating_sub(1) {
        let mut m = i;
        r.push(Op::Pivot(m as u16));
        for j in i + 1..n {
            if r.gt(m, j) {
                m = j;
                r.push(Op::Pivot(m as u16));
            }
        }
        r.swap(i, m);
        r.push(Op::Sorted(i as u16));
    }
}

fn rec_quick(r: &mut Rec, lo: usize, hi: usize) {
    if lo >= hi {
        if lo == hi {
            r.push(Op::Sorted(lo as u16));
        }
        return;
    }
    r.push(Op::Range(lo as u16, hi as u16));
    // Median-of-three pivot moved to `hi`, then Lomuto partition.
    let mid = lo + (hi - lo) / 2;
    if r.gt(lo, mid) {
        r.swap(lo, mid);
    }
    if r.gt(mid, hi) {
        r.swap(mid, hi);
        if r.gt(lo, mid) {
            r.swap(lo, mid);
        }
    }
    r.swap(mid, hi);
    r.push(Op::Pivot(hi as u16));
    let mut i = lo;
    for j in lo..hi {
        if r.gt(hi, j) {
            r.swap(i, j);
            i += 1;
        }
    }
    r.swap(i, hi);
    r.push(Op::NoPivot);
    r.push(Op::Sorted(i as u16));
    if i > lo {
        rec_quick(r, lo, i - 1);
    }
    rec_quick(r, i + 1, hi);
}

fn rec_merge(r: &mut Rec, lo: usize, hi: usize) {
    if hi <= lo {
        return;
    }
    let mid = lo + (hi - lo) / 2;
    rec_merge(r, lo, mid);
    rec_merge(r, mid + 1, hi);
    r.push(Op::Range(lo as u16, hi as u16));
    let left: Vec<u16> = r.a[lo..=mid].to_vec();
    let right: Vec<u16> = r.a[mid + 1..=hi].to_vec();
    let (mut i, mut j, mut k) = (0, 0, lo);
    while i < left.len() && j < right.len() {
        r.push(Op::Cmp(k as u16, (mid + 1 + j).min(hi) as u16));
        if left[i] <= right[j] {
            r.set(k, left[i]);
            i += 1;
        } else {
            r.set(k, right[j]);
            j += 1;
        }
        k += 1;
    }
    for &v in left[i..].iter().chain(&right[j..]) {
        r.set(k, v);
        k += 1;
    }
}

fn rec_heap(r: &mut Rec) {
    let n = r.a.len();
    fn sift(r: &mut Rec, mut i: usize, len: usize) {
        loop {
            let l = 2 * i + 1;
            if l >= len {
                break;
            }
            let mut c = l;
            if l + 1 < len && r.gt(l + 1, l) {
                c = l + 1;
            }
            if r.gt(c, i) {
                r.swap(i, c);
                i = c;
            } else {
                break;
            }
        }
    }
    r.push(Op::Range(0, (n - 1) as u16));
    for i in (0..n / 2).rev() {
        r.push(Op::Pivot(i as u16));
        sift(r, i, n);
    }
    r.push(Op::NoPivot);
    for end in (1..n).rev() {
        r.swap(0, end);
        r.push(Op::Sorted(end as u16));
        r.push(Op::Range(0, (end - 1) as u16));
        sift(r, 0, end);
    }
}

fn rec_shell(r: &mut Rec) {
    let n = r.a.len();
    for &gap in &[701usize, 301, 132, 57, 23, 10, 4, 1] {
        if gap >= n {
            continue;
        }
        r.push(Op::Gap(gap as u16));
        for i in gap..n {
            let mut j = i;
            while j >= gap && r.gt(j - gap, j) {
                r.swap(j - gap, j);
                j -= gap;
            }
        }
    }
}

fn rec_radix(r: &mut Rec) {
    let n = r.a.len();
    let max = r.a.iter().copied().max().unwrap_or(0) as u32;
    let mut div = 1u32;
    let mut d = 0u16;
    while div <= max {
        r.push(Op::Digit(d));
        let mut buckets: [Vec<u16>; 4] = Default::default();
        for i in 0..n {
            r.push(Op::Read(i as u16));
            let v = r.a[i];
            buckets[((v as u32 / div) % 4) as usize].push(v);
        }
        let mut k = 0;
        for b in &buckets {
            for &v in b {
                r.set(k, v);
                k += 1;
            }
        }
        div = div.saturating_mul(4);
        d += 1;
    }
}

/// Runs algorithm `algo` on `arr` and returns its trace (always ending in `SortedAll`).
fn record(algo: usize, arr: &[u16]) -> Vec<Op> {
    let mut r = Rec {
        a: arr.to_vec(),
        ops: Vec::with_capacity(arr.len() * arr.len()),
    };
    let n = arr.len();
    if n >= 2 {
        match algo % ALGOS.len() {
            0 => rec_bubble(&mut r),
            1 => rec_insertion(&mut r),
            2 => rec_selection(&mut r),
            3 => rec_quick(&mut r, 0, n - 1),
            4 => rec_merge(&mut r, 0, n - 1),
            5 => rec_heap(&mut r),
            6 => rec_shell(&mut r),
            _ => rec_radix(&mut r),
        }
    }
    r.ops.push(Op::SortedAll);
    r.ops
}

struct Pal {
    stops: [Rgb; 4],
    calm: Rgb,
    cmp: Rgb,
    flash: Rgb,
    pivot: Rgb,
    ok: Rgb,
    hud: Rgb,
    text: Rgb,
}

fn palette(name: &str) -> Pal {
    match name {
        "ember" => Pal {
            stops: [
                (120, 24, 40),
                (214, 64, 38),
                (246, 150, 44),
                (255, 228, 156),
            ],
            calm: (150, 118, 96),
            cmp: (120, 220, 255),
            flash: (255, 255, 236),
            pivot: (196, 120, 255),
            ok: (150, 236, 120),
            hud: (255, 176, 76),
            text: (172, 140, 118),
        },
        "glacier" => Pal {
            stops: [
                (34, 56, 128),
                (46, 128, 196),
                (86, 206, 214),
                (222, 246, 255),
            ],
            calm: (112, 138, 160),
            cmp: (255, 196, 92),
            flash: (255, 255, 255),
            pivot: (255, 112, 150),
            ok: (130, 255, 196),
            hud: (120, 220, 255),
            text: (124, 150, 176),
        },
        _ => Pal {
            stops: [
                (120, 70, 240),
                (54, 170, 240),
                (96, 230, 150),
                (252, 206, 70),
            ],
            calm: (128, 122, 150),
            cmp: (255, 92, 140),
            flash: (255, 255, 255),
            pivot: (255, 150, 40),
            ok: (110, 250, 150),
            hud: (180, 150, 255),
            text: (140, 136, 170),
        },
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Shuffle,
    Sort,
    Verify,
    Hold,
}

/// Per-size geometry.
#[derive(Clone, Copy, Default)]
struct Layout {
    n: usize,
    slot: i32,
    bar_w: i32,
    plot_x: i32,
    plot_top: i32,
    plot_bot: i32,
    hud: bool,
    footer: bool,
    race: bool,
    race_x: i32,
}

struct SortAnim {
    pal: Pal,
    lut: Vec<Rgb>,
    cols: usize,
    rows: usize,
    lay: Layout,
    step: u64,
    episode: u64,
    seed: u64,
    // episode state
    algo: usize,
    arr: Vec<u16>,
    disp: Vec<f64>,
    ops: Vec<Op>,
    op_pos: usize,
    per_step: usize,
    phase: Phase,
    phase_step: u32,
    cmps: u32,
    writes: u32,
    cmp_pair: Option<(u16, u16)>,
    swap: Option<(u16, u16, u64)>,
    pivot: Option<u16>,
    range: Option<(u16, u16)>,
    sorted: Vec<bool>,
    heat: Vec<f64>,
    note: String,
    race: [Option<u32>; 8],
    snap: bool,
}

impl SortAnim {
    fn new(palette_name: &str) -> Self {
        let pal = palette(palette_name);
        let lut = build_oklab_lut(&pal.stops, 128);
        Self {
            pal,
            lut,
            cols: 0,
            rows: 0,
            lay: Layout::default(),
            step: 0,
            episode: 0,
            seed: 0x50A7_1E55,
            algo: 0,
            arr: Vec::new(),
            disp: Vec::new(),
            ops: Vec::new(),
            op_pos: 0,
            per_step: 1,
            phase: Phase::Shuffle,
            phase_step: 0,
            cmps: 0,
            writes: 0,
            cmp_pair: None,
            swap: None,
            pivot: None,
            range: None,
            sorted: Vec::new(),
            heat: Vec::new(),
            note: String::new(),
            race: [None; 8],
            snap: true,
        }
    }

    fn relayout(&mut self, cols: usize, rows: usize) {
        self.cols = cols;
        self.rows = rows;
        let (c, r) = (cols as i32, rows as i32);
        let hud = r >= 12 && c >= 30;
        let footer = r >= 10;
        let race = c >= 110 && r >= 16;
        let plot_top = if hud { 3 } else { 1 };
        let plot_bot = if footer { r - 5 } else { r - 1 };
        let avail = if race { c - RACE_W - 4 } else { c - 4 }.max(1);
        let slot0 = if avail >= 150 { 3 } else { 2 };
        let n = ((avail / slot0) as usize).clamp(6, MAX_BARS);
        let slot = (avail / n as i32).max(1);
        let bar_w = if slot >= 2 { slot - 1 } else { 1 };
        let used = slot * n as i32;
        let plot_x = 2 + (avail - used).max(0) / 2;
        self.lay = Layout {
            n,
            slot,
            bar_w,
            plot_x,
            plot_top,
            plot_bot,
            hud,
            footer,
            race,
            race_x: c - RACE_W - 1,
        };
        self.race = [None; 8];
        self.disp = (1..=n).map(|v| v as f64).collect();
        self.new_episode();
    }

    fn new_episode(&mut self) {
        let n = self.lay.n;
        self.algo = (self.episode % ALGOS.len() as u64) as usize;
        let mut rng =
            SeededRng::from_seed(self.seed ^ self.episode.wrapping_mul(0x2545_F491_4F6C_DD1D));
        let mut arr: Vec<u16> = (1..=n as u16).collect();
        for i in (1..n).rev() {
            let j = rng.gen_index(i + 1);
            arr.swap(i, j);
        }
        self.ops = record(self.algo, &arr);
        let costly = self.ops.iter().filter(|o| o.costly()).count();
        self.per_step = costly.div_ceil(SORT_STEPS).max(1);
        self.arr = arr;
        if self.disp.len() != n {
            self.disp = (1..=n).map(|v| v as f64).collect();
        }
        self.op_pos = 0;
        self.phase = Phase::Shuffle;
        self.phase_step = 0;
        self.cmps = 0;
        self.writes = 0;
        self.cmp_pair = None;
        self.swap = None;
        self.pivot = None;
        self.range = None;
        self.sorted = vec![false; n];
        self.heat = vec![0.0; n];
        self.note.clear();
    }

    fn resync(&mut self, target: u64) {
        self.seed = resync_seed(0x50A7_1E55, self.cols, self.rows, target);
        self.episode = target / 400;
        self.step = target;
        self.new_episode();
        self.snap = true;
    }

    fn touch(&mut self, i: u16) {
        if let Some(h) = self.heat.get_mut(i as usize) {
            *h += 1.0;
        }
    }

    fn apply(&mut self, op: Op) {
        match op {
            Op::Cmp(i, j) => {
                self.cmps += 1;
                self.cmp_pair = Some((i, j));
                self.touch(i);
                self.touch(j);
            }
            Op::Swap(i, j) => {
                self.writes += 1;
                self.arr.swap(i as usize, j as usize);
                self.swap = Some((i, j, self.step));
                self.touch(i);
                self.touch(j);
            }
            Op::Set(i, v) => {
                self.writes += 1;
                self.arr[i as usize] = v;
                self.swap = Some((i, i, self.step));
                self.touch(i);
            }
            Op::Read(i) => {
                self.cmp_pair = Some((i, i));
                self.touch(i);
            }
            Op::Pivot(p) => self.pivot = Some(p),
            Op::NoPivot => self.pivot = None,
            Op::Range(a, b) => self.range = Some((a, b)),
            Op::Sorted(i) => {
                if let Some(s) = self.sorted.get_mut(i as usize) {
                    *s = true;
                }
            }
            Op::SortedAll => {
                self.sorted.iter_mut().for_each(|s| *s = true);
                self.range = None;
                self.pivot = None;
                self.cmp_pair = None;
            }
            Op::Gap(g) => self.note = format!("gap h = {g}"),
            Op::Digit(d) => self.note = format!("digit {} · 4 buckets", d + 1),
        }
    }

    fn step_sim(&mut self) {
        self.step += 1;
        self.phase_step += 1;
        for h in &mut self.heat {
            *h *= 0.9;
        }
        match self.phase {
            Phase::Shuffle => {
                if self.phase_step >= SHUFFLE_STEPS {
                    self.phase = Phase::Sort;
                    self.phase_step = 0;
                }
            }
            Phase::Sort => {
                let mut spent = 0;
                while spent < self.per_step && self.op_pos < self.ops.len() {
                    let op = self.ops[self.op_pos];
                    self.op_pos += 1;
                    if op.costly() {
                        spent += 1;
                    }
                    self.apply(op);
                }
                if self.op_pos >= self.ops.len() {
                    self.phase = Phase::Verify;
                    self.phase_step = 0;
                    self.race[self.algo] = Some(self.cmps);
                }
            }
            Phase::Verify => {
                if self.phase_step >= VERIFY_STEPS {
                    self.phase = Phase::Hold;
                    self.phase_step = 0;
                }
            }
            Phase::Hold => {
                if self.phase_step >= HOLD_STEPS {
                    self.episode = self.episode.wrapping_add(1);
                    self.new_episode();
                }
            }
        }
    }

    /// Value the bar at `i` is easing toward this frame.
    fn bar_target(&self, i: usize) -> f64 {
        if self.phase == Phase::Shuffle {
            let n = self.lay.n.max(1) as u32;
            let reveal = (self.phase_step * n * 3 / (SHUFFLE_STEPS * 2)) as usize;
            if i >= reveal {
                return (i + 1) as f64;
            }
        }
        self.arr[i] as f64
    }

    fn bar_x(&self, i: usize) -> i32 {
        self.lay.plot_x + i as i32 * self.lay.slot
    }

    fn bar_h8(&self, v: f64) -> i32 {
        let ph = (self.lay.plot_bot - self.lay.plot_top + 1).max(1);
        let n = self.lay.n.max(1) as f64;
        ((v / n) * (ph * 8) as f64)
            .round()
            .clamp(1.0, (ph * 8) as f64) as i32
    }

    fn draw(&self, surf: &mut Surface, alpha: f64) {
        let lay = self.lay;
        let p = &self.pal;
        let n = lay.n;
        let verify_pos = match self.phase {
            Phase::Verify => {
                ((self.phase_step as f64 + alpha) / VERIFY_STEPS as f64 * (n as f64 + 2.0)) as usize
            }
            Phase::Hold => n + 2,
            _ => 0,
        };
        let flash = |i: usize| -> f64 {
            match self.swap {
                Some((a, b, s)) if a as usize == i || b as usize == i => {
                    let age = self.step.saturating_sub(s) as f64 + alpha;
                    (1.0 - age / FLASH_STEPS).max(0.0)
                }
                _ => 0.0,
            }
        };
        let in_range = |i: usize| match self.range {
            Some((a, b)) if self.phase == Phase::Sort => (a as usize..=b as usize).contains(&i),
            _ => true,
        };
        let cmp_hit = |i: usize| match self.cmp_pair {
            Some((a, b)) if self.phase == Phase::Sort => a as usize == i || b as usize == i,
            _ => false,
        };

        // Bars
        for i in 0..n {
            let v = self.disp[i];
            let h8 = self.bar_h8(v);
            let x0 = self.bar_x(i);
            let li = ((v / n as f64) * (self.lut.len() - 1) as f64).clamp(0.0, 127.0) as usize;
            let base = self.lut[li];
            let f = flash(i);
            let verified = i < verify_pos;
            let (col, attr) = if self.phase == Phase::Verify && i + 1 == verify_pos.min(n) {
                (p.flash, ATTR_BOLD)
            } else if verified {
                let settle = if self.phase == Phase::Hold {
                    (self.phase_step as f64 / HOLD_STEPS as f64).min(1.0)
                } else {
                    0.0
                };
                (
                    lerp_rgb(
                        lerp_rgb(base, p.ok, 0.55),
                        lerp_rgb(base, p.calm, 0.45),
                        settle,
                    ),
                    ATTR_NORMAL,
                )
            } else if f > 0.0 {
                (lerp_rgb(base, p.flash, 0.4 + 0.6 * f), ATTR_BOLD)
            } else if self.pivot == Some(i as u16) && self.phase == Phase::Sort {
                (p.pivot, ATTR_BOLD)
            } else if cmp_hit(i) {
                (p.cmp, ATTR_BOLD)
            } else if self.sorted.get(i).copied().unwrap_or(false) {
                (lerp_rgb(base, p.calm, 0.6), ATTR_NORMAL)
            } else if !in_range(i) {
                (scale_rgb(base, 0.55), ATTR_DIM)
            } else {
                (base, ATTR_NORMAL)
            };
            let full = h8 / 8;
            let rem = h8 % 8;
            let ph = (lay.plot_bot - lay.plot_top + 1).max(1);
            for row in 0..full {
                let y = lay.plot_bot - row;
                // Slight vertical gradient: bodies darken toward the floor.
                let shade = 0.62 + 0.38 * (row as f64 + 1.0) / ph as f64;
                let c = if attr == ATTR_BOLD {
                    col
                } else {
                    scale_rgb(col, shade)
                };
                for dx in 0..lay.bar_w {
                    surf.set_glyph(x0 + dx, y, '█', Some(c), attr);
                }
            }
            if rem > 0 {
                for dx in 0..lay.bar_w {
                    surf.set_glyph(
                        x0 + dx,
                        lay.plot_bot - full,
                        EIGHTHS[(rem - 1) as usize],
                        Some(col),
                        attr,
                    );
                }
            }
        }

        // Swap arc above the taller bar.
        if self.phase == Phase::Sort {
            if let Some((a, b, _)) = self.swap {
                let (a, b) = (a.min(b) as usize, a.max(b) as usize);
                let f = flash(a).max(flash(b));
                if f > 0.0 && a != b && b < n {
                    let top_a = lay.plot_bot - (self.bar_h8(self.disp[a]) + 7) / 8;
                    let top_b = lay.plot_bot - (self.bar_h8(self.disp[b]) + 7) / 8;
                    let y = top_a.min(top_b).max(lay.plot_top) - 1;
                    let xa = self.bar_x(a) + (lay.bar_w - 1) / 2;
                    let xb = self.bar_x(b) + (lay.bar_w - 1) / 2;
                    let col = lerp_rgb(p.cmp, p.flash, f);
                    let attr = if f > 0.5 { ATTR_BOLD } else { ATTR_NORMAL };
                    if xb - xa >= 2 {
                        surf.set_glyph(xa, y, '╭', Some(col), attr);
                        surf.set_glyph(xb, y, '╮', Some(col), attr);
                        for x in xa + 1..xb {
                            surf.set_glyph(x, y, '─', Some(col), attr);
                        }
                        let mid = (xa + xb) / 2;
                        surf.set_glyph(mid, y, '⇄', Some(p.flash), ATTR_BOLD);
                        for (x, top) in [(xa, top_a), (xb, top_b)] {
                            for yy in y + 1..top {
                                surf.set_glyph(x, yy, '┊', Some(scale_rgb(col, 0.6)), ATTR_DIM);
                            }
                        }
                    } else {
                        surf.set_glyph(xa, y, '⇄', Some(col), attr);
                    }
                }
            }
        }

        // Baseline, range bracket, markers and heat strip.
        if lay.footer {
            let base_y = lay.plot_bot + 1;
            let x_end = self.bar_x(n) - (lay.slot - lay.bar_w);
            for x in lay.plot_x - 1..=x_end {
                surf.set_glyph(x, base_y, '─', Some(scale_rgb(p.text, 0.6)), ATTR_DIM);
            }
            if let (Some((a, b)), Phase::Sort) = (self.range, self.phase) {
                let xa = self.bar_x(a as usize);
                let xb = self.bar_x(b as usize) + lay.bar_w - 1;
                for x in xa..=xb {
                    surf.set_glyph(x, base_y, '━', Some(p.hud), ATTR_NORMAL);
                }
                surf.set_glyph(xa, base_y, '┗', Some(p.hud), ATTR_BOLD);
                surf.set_glyph(xb, base_y, '┛', Some(p.hud), ATTR_BOLD);
            }
            let mark_y = base_y + 1;
            if self.phase == Phase::Sort {
                if let Some((a, b)) = self.cmp_pair {
                    for i in [a, b] {
                        let x = self.bar_x(i as usize) + (lay.bar_w - 1) / 2;
                        surf.set_glyph(x, mark_y, '▲', Some(p.cmp), ATTR_BOLD);
                    }
                }
                if let Some(pv) = self.pivot {
                    let x = self.bar_x(pv as usize) + (lay.bar_w - 1) / 2;
                    surf.set_glyph(x, mark_y, '◆', Some(p.pivot), ATTR_BOLD);
                }
            } else if self.phase == Phase::Verify && verify_pos > 0 {
                let i = (verify_pos - 1).min(n - 1);
                let x = self.bar_x(i) + (lay.bar_w - 1) / 2;
                surf.set_glyph(x, mark_y, '✓', Some(p.ok), ATTR_BOLD);
            }
            let heat_y = mark_y + 1;
            surf.draw_text(lay.plot_x - 2, heat_y, "▸", Some(p.text), None, ATTR_DIM);
            let peak = self.heat.iter().copied().fold(1.5, f64::max);
            for i in 0..n {
                let h = (self.heat[i] / peak).min(1.0);
                let lvl = (h * 7.0).round() as usize;
                let col = lerp_rgb(scale_rgb(p.text, 0.5), p.cmp, h);
                let attr = if h > 0.7 {
                    ATTR_BOLD
                } else if h > 0.15 {
                    ATTR_NORMAL
                } else {
                    ATTR_DIM
                };
                for dx in 0..lay.bar_w {
                    surf.set_glyph(self.bar_x(i) + dx, heat_y, EIGHTHS[lvl], Some(col), attr);
                }
            }
            self.draw_footer(surf, heat_y + 1);
        }
        if lay.hud {
            self.draw_hud(surf);
        }
        if lay.race {
            self.draw_race(surf);
        }
    }

    fn draw_hud(&self, surf: &mut Surface) {
        let p = &self.pal;
        let info = &ALGOS[self.algo];
        surf.draw_text(1, 0, "SORT", Some(p.text), None, ATTR_DIM);
        surf.draw_text(6, 0, "◆", Some(p.hud), None, ATTR_BOLD);
        surf.draw_text(8, 0, info.name, Some(p.hud), None, ATTR_BOLD);
        let x = 9 + info.name.chars().count() as i32;
        surf.draw_text(
            x,
            0,
            &format!("n={}", self.lay.n),
            Some(p.text),
            None,
            ATTR_DIM,
        );
        // Rotation dots, current one bright.
        let dots_x = self.cols as i32 - 2 - ALGOS.len() as i32 * 2;
        let name_end = x + 6;
        for k in 0..ALGOS.len() {
            if dots_x < name_end {
                break;
            }
            let (g, c, a) = if k == self.algo {
                ('●', p.hud, ATTR_BOLD)
            } else if self.race[k].is_some() {
                ('●', scale_rgb(p.text, 0.8), ATTR_DIM)
            } else {
                ('○', p.text, ATTR_DIM)
            };
            surf.set_glyph(dots_x + k as i32 * 2, 0, g, Some(c), a);
        }
        match self.phase {
            Phase::Verify | Phase::Hold => {
                let msg = format!(
                    "✓ sorted · {} comparisons · {} {}",
                    self.cmps,
                    self.writes,
                    if self.algo == 4 || self.algo == 7 {
                        "writes"
                    } else {
                        "swaps"
                    }
                );
                surf.draw_text(1, 1, &msg, Some(p.ok), None, ATTR_BOLD);
            }
            Phase::Shuffle => {
                surf.draw_text(1, 1, "shuffling…", Some(p.text), None, ATTR_NORMAL);
            }
            Phase::Sort => {
                surf.draw_text(1, 1, info.big_o, Some(p.text), None, ATTR_NORMAL);
                if !self.note.is_empty() {
                    let x = 2 + info.big_o.chars().count() as i32;
                    surf.draw_text(x, 1, "·", Some(p.text), None, ATTR_DIM);
                    surf.draw_text(x + 2, 1, &self.note, Some(p.pivot), None, ATTR_NORMAL);
                }
            }
        }
    }

    fn draw_footer(&self, surf: &mut Surface, y: i32) {
        let p = &self.pal;
        let writes_label = if self.algo == 4 || self.algo == 7 {
            "writes"
        } else {
            "swaps"
        };
        let mut x = 1;
        for (label, val, col) in [
            ("cmp", self.cmps, p.cmp),
            (writes_label, self.writes, p.flash),
        ] {
            surf.draw_text(x, y, label, Some(p.text), None, ATTR_DIM);
            x += label.chars().count() as i32 + 1;
            let s = format!("{val:>5}");
            surf.draw_text(x, y, &s, Some(col), None, ATTR_BOLD);
            x += s.len() as i32 + 3;
        }
        let total = self.ops.len().max(1);
        let frac = match self.phase {
            Phase::Shuffle => 0.0,
            Phase::Sort => self.op_pos as f64 / total as f64,
            _ => 1.0,
        };
        let bar_w = (self.cols as i32 - x - 8).min(40);
        if bar_w >= 6 {
            surf.set_glyph(x, y, '▕', Some(p.text), ATTR_DIM);
            let fill = frac * bar_w as f64;
            for k in 0..bar_w {
                let kf = k as f64;
                let (g, a) = if kf + 1.0 <= fill {
                    ('█', ATTR_NORMAL)
                } else if kf < fill {
                    (
                        HBAR[((fill - kf) * 8.0).floor().clamp(0.0, 7.0) as usize],
                        ATTR_NORMAL,
                    )
                } else {
                    ('·', ATTR_DIM)
                };
                let c = if a == ATTR_DIM {
                    scale_rgb(p.text, 0.6)
                } else {
                    p.hud
                };
                surf.set_glyph(x + 1 + k, y, g, Some(c), a);
            }
            surf.set_glyph(x + 1 + bar_w, y, '▏', Some(p.text), ATTR_DIM);
            let pct = format!("{:>3}%", (frac * 100.0).round() as i32);
            surf.draw_text(x + 3 + bar_w, y, &pct, Some(p.hud), None, ATTR_NORMAL);
        }
    }

    fn draw_race(&self, surf: &mut Surface) {
        let p = &self.pal;
        let x0 = self.lay.race_x;
        let y0 = self.lay.plot_top;
        let max_rows = (self.lay.plot_bot - y0 + 1).max(0);
        let spacing = if max_rows >= 20 { 2 } else { 1 };
        surf.draw_text(x0, y0, "COMPARISONS RACE", Some(p.hud), None, ATTR_BOLD);
        for x in x0..x0 + RACE_W - 1 {
            surf.set_glyph(x, y0 + 1, '─', Some(scale_rgb(p.text, 0.6)), ATTR_DIM);
        }
        let live = |k: usize| -> Option<u32> {
            if k == self.algo && self.phase == Phase::Sort {
                Some(self.cmps)
            } else {
                self.race[k]
            }
        };
        let max = (0..ALGOS.len()).filter_map(live).max().unwrap_or(1).max(1) as f64;
        let bar_max = (RACE_W - 17) as f64;
        for (k, info) in ALGOS.iter().enumerate() {
            let y = y0 + 2 + k as i32 * spacing;
            if y > self.lay.plot_bot + 3 {
                break;
            }
            let cur = k == self.algo;
            let name_c = if cur { p.hud } else { p.text };
            let name_a = if cur { ATTR_BOLD } else { ATTR_NORMAL };
            surf.draw_text(x0, y, info.short, Some(name_c), None, name_a);
            match live(k) {
                Some(v) => {
                    let w = v as f64 / max * bar_max;
                    let col = self.lut[(k * 127) / (ALGOS.len() - 1)];
                    let whole = w.floor() as i32;
                    for b in 0..whole {
                        surf.set_glyph(x0 + 10 + b, y, '█', Some(col), ATTR_NORMAL);
                    }
                    let frac = ((w - w.floor()) * 8.0).floor() as usize;
                    if frac > 0 {
                        surf.set_glyph(x0 + 10 + whole, y, HBAR[frac - 1], Some(col), ATTR_NORMAL);
                    }
                    let s = format!("{v:>5}");
                    surf.draw_text(x0 + RACE_W - 6, y, &s, Some(name_c), None, name_a);
                }
                None => {
                    surf.draw_text(x0 + 10, y, "·", Some(p.text), None, ATTR_DIM);
                    surf.draw_text(x0 + RACE_W - 6, y, "    —", Some(p.text), None, ATTR_DIM);
                }
            }
        }
    }
}

impl Animation for SortAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, dt: f64) {
        surf.clear_back(None);
        if surf.cols < 8 || surf.rows < 4 {
            return;
        }
        if surf.cols != self.cols || surf.rows != self.rows {
            self.relayout(surf.cols, surf.rows);
            self.snap = true;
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
        // Ease displayed heights toward their targets (snap after resets).
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.25)
        } else {
            0.0
        };
        let k = if self.snap {
            1.0
        } else {
            1.0 - (-dt * 20.0).exp()
        };
        self.snap = false;
        for i in 0..self.lay.n {
            let tgt = self.bar_target(i);
            self.disp[i] += (tgt - self.disp[i]) * k;
        }
        self.draw(surf, alpha);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(SortAnim::new(palette)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_trace_sorts_the_array() {
        let mut rng = SeededRng::from_seed(7);
        for n in [2usize, 3, 6, 17, 40, 72] {
            let mut arr: Vec<u16> = (1..=n as u16).collect();
            for i in (1..n).rev() {
                let j = rng.gen_index(i + 1);
                arr.swap(i, j);
            }
            for algo in 0..ALGOS.len() {
                let mut a = arr.clone();
                for op in record(algo, &arr) {
                    match op {
                        Op::Swap(i, j) => a.swap(i as usize, j as usize),
                        Op::Set(i, v) => a[i as usize] = v,
                        _ => {}
                    }
                }
                assert!(a.windows(2).all(|w| w[0] <= w[1]), "algo {algo} n {n}");
            }
        }
    }
}
