use std::f64::consts::PI;

use anim_core::math::tick;
use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, AirflowOpts, AnimError, Animation, AnimationMeta, BoxStyle,
    Rgb, Surface, BAYER4, SHADE_BLOCKS, SPARKLE_GLYPHS,
};

use super::{take_chars, StackStr};

pub const META: AnimationMeta = AnimationMeta {
    slug: "truss",
    title: "Structural Bridge Truss & Load-Path Stress",
    description: "CAD-grade multi-bay Pratt steel bridge truss FEA workstation with live M(x)/V(x) diagrams, heavy rolling locomotive load, dynamic reaction vectors, and canyon river.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "engineering",
    palettes: &["fea", "blueprint", "monolith"],
    palette_swatches: &[
        [(198, 48, 38), (248, 138, 38), (58, 228, 174)],
        [(168, 58, 138), (104, 224, 254), (255, 224, 186)],
        [(170, 100, 44), (242, 186, 76), (176, 222, 226)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const BARS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

struct PaletteSpec {
    comp: [Rgb; 4],
    tens: [Rgb; 4],
    steel: [Rgb; 4],
    pier: [Rgb; 4],
    load: [Rgb; 4],
    water: [Rgb; 4],
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "blueprint" => PaletteSpec {
            comp: [
                (64, 34, 98),
                (168, 58, 138),
                (242, 118, 96),
                (255, 224, 186),
            ],
            tens: [
                (22, 48, 104),
                (44, 128, 224),
                (104, 224, 254),
                (236, 250, 255),
            ],
            steel: [
                (38, 68, 118),
                (74, 132, 198),
                (142, 196, 246),
                (224, 242, 255),
            ],
            pier: [(30, 52, 90), (58, 94, 148), (98, 144, 200), (158, 198, 242)],
            load: [
                (142, 178, 228),
                (202, 230, 255),
                (255, 236, 162),
                (255, 252, 228),
            ],
            water: [(18, 36, 78), (36, 78, 146), (78, 152, 226), (174, 224, 255)],
        },
        "monolith" => PaletteSpec {
            comp: [
                (70, 44, 30),
                (170, 100, 44),
                (242, 186, 76),
                (255, 246, 216),
            ],
            tens: [
                (46, 60, 68),
                (100, 138, 154),
                (176, 222, 226),
                (240, 252, 254),
            ],
            steel: [
                (50, 52, 58),
                (100, 104, 114),
                (164, 170, 180),
                (228, 232, 240),
            ],
            pier: [(42, 44, 48), (80, 84, 92), (124, 130, 140), (174, 180, 190)],
            load: [
                (168, 156, 128),
                (226, 210, 166),
                (255, 242, 194),
                (255, 252, 238),
            ],
            water: [(32, 40, 48), (62, 78, 92), (112, 134, 148), (192, 212, 222)],
        },
        _ => PaletteSpec {
            comp: [(92, 26, 32), (198, 48, 38), (248, 138, 38), (255, 228, 136)],
            tens: [
                (18, 66, 84),
                (28, 152, 192),
                (58, 228, 174),
                (210, 255, 232),
            ],
            steel: [
                (54, 66, 82),
                (104, 124, 148),
                (170, 190, 212),
                (232, 242, 252),
            ],
            pier: [
                (48, 56, 68),
                (86, 96, 112),
                (132, 144, 160),
                (184, 196, 210),
            ],
            load: [
                (204, 138, 46),
                (250, 198, 74),
                (255, 240, 162),
                (255, 252, 230),
            ],
            water: [(18, 42, 68), (32, 86, 128), (68, 154, 196), (164, 228, 248)],
        },
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum MemberKind {
    EndL = 0,
    EndR = 1,
    #[default]
    Bot = 2,
    Top = 3,
    Vert = 4,
    DiagL = 5,
    DiagR = 6,
}

const MEMBER_KIND_COUNT: usize = 7;

#[derive(Default)]
struct TrussForces {
    stride: usize,
    values: Vec<f64>,
    present: Vec<bool>,
    loads: Vec<f64>,
    peak: (MemberKind, usize, f64),
}

impl TrussForces {
    fn reset(&mut self, n_bays: usize) {
        self.stride = n_bays + 1;
        let total = MEMBER_KIND_COUNT * self.stride;
        self.values.clear();
        self.values.resize(total, 0.0);
        self.present.clear();
        self.present.resize(total, false);
        self.loads.clear();
        self.loads.resize(n_bays + 1, 0.0);
        self.peak = (MemberKind::Bot, 0, 0.0);
    }

    #[inline]
    fn set(&mut self, kind: MemberKind, idx: usize, val: f64) {
        let slot = (kind as usize) * self.stride + idx;
        self.values[slot] = val;
        self.present[slot] = true;
        if val.abs() > self.peak.2.abs() {
            self.peak = (kind, idx, val);
        }
    }

    #[inline]
    fn get(&self, kind: MemberKind, idx: usize) -> f64 {
        self.values[(kind as usize) * self.stride + idx]
    }

    fn max_abs(&self) -> f64 {
        self.values
            .iter()
            .zip(self.present.iter())
            .filter_map(|(&v, &p)| p.then_some(v.abs()))
            .fold(0.5_f64, f64::max)
    }
}

fn member_label(kind: MemberKind, idx: usize) -> StackStr<24> {
    match kind {
        MemberKind::Top => StackStr::fmt(format_args!("TOP-CHORD #{idx}")),
        MemberKind::Bot => StackStr::fmt(format_args!("BOT-CHORD #{}", idx + 1)),
        MemberKind::Vert => StackStr::fmt(format_args!("VERTICAL #{idx}")),
        MemberKind::EndL => StackStr::fmt(format_args!("END-POST L")),
        MemberKind::EndR => StackStr::fmt(format_args!("END-POST R")),
        MemberKind::DiagL | MemberKind::DiagR => StackStr::fmt(format_args!("DIAGONAL #{idx}")),
    }
}

fn beam_deflection(s: f64, u: f64) -> f64 {
    let s = s.clamp(0.0, 1.0);
    let u = u.clamp(0.02, 0.98);
    let b = 1.0 - u;
    let w = if s <= u {
        b * s * (1.0 - b * b - s * s)
    } else {
        let sx = 1.0 - s;
        u * sx * (1.0 - u * u - sx * sx)
    };
    let live_norm = (w / 0.125).clamp(0.0, 1.15);
    let dead_sag = 0.14 * (4.0 * s * (1.0 - s));
    live_norm + dead_sag
}

fn solve_pratt_truss_into(
    n_bays: usize,
    h_phys: f64,
    u_load: f64,
    p_live: f64,
    p_dead: f64,
    forces: &mut TrussForces,
) -> (f64, f64) {
    forces.reset(n_bays);
    forces.loads.fill(p_dead);
    forces.loads[0] = p_dead * 0.5;
    forces.loads[n_bays] = p_dead * 0.5;

    let u_bay = u_load.clamp(0.0, 1.0) * n_bays as f64;
    let k = (u_bay as usize).min(n_bays - 1);
    let frac = u_bay - k as f64;
    forces.loads[k] += p_live * (1.0 - frac);
    forces.loads[k + 1] += p_live * frac;

    let r_a: f64 = forces
        .loads
        .iter()
        .enumerate()
        .map(|(i, &l)| l * (1.0 - i as f64 / n_bays as f64))
        .sum();
    let r_b: f64 = forces
        .loads
        .iter()
        .enumerate()
        .map(|(i, &l)| l * (i as f64 / n_bays as f64))
        .sum();

    let diag_len = 1.0_f64.hypot(h_phys);
    let cos_t = 1.0 / diag_len;
    let sin_t = h_phys / diag_len;

    let mid = n_bays / 2;

    let f_end_l = -(r_a - forces.loads[0]) / sin_t;
    forces.set(MemberKind::EndL, 0, f_end_l);
    let mut f_bot = -f_end_l * cos_t;
    forces.set(MemberKind::Bot, 0, f_bot);

    let f_v1 = forces.loads[1];
    forces.set(MemberKind::Vert, 1, f_v1);
    forces.set(MemberKind::Bot, 1, f_bot);

    let mut f_diag = -(f_end_l * sin_t + f_v1) / sin_t;
    forces.set(MemberKind::DiagL, 1, f_diag);
    let mut f_top = f_end_l * cos_t - f_diag * cos_t;
    forces.set(MemberKind::Top, 1, f_top);

    for i in 2..mid {
        let f_v = forces.loads[i] - f_diag * sin_t;
        forces.set(MemberKind::Vert, i, f_v);
        f_bot += f_diag * cos_t;
        forces.set(MemberKind::Bot, i, f_bot);
        f_diag = -f_v / sin_t;
        forces.set(MemberKind::DiagL, i, f_diag);
        f_top -= f_diag * cos_t;
        forces.set(MemberKind::Top, i, f_top);
    }

    forces.set(MemberKind::Vert, mid, -0.04);

    let f_end_r = -(r_b - forces.loads[n_bays]) / sin_t;
    forces.set(MemberKind::EndR, n_bays - 1, f_end_r);
    let mut f_bot_r = -f_end_r * cos_t;
    forces.set(MemberKind::Bot, n_bays - 1, f_bot_r);

    let f_vn = forces.loads[n_bays - 1];
    forces.set(MemberKind::Vert, n_bays - 1, f_vn);
    forces.set(MemberKind::Bot, n_bays - 2, f_bot_r);

    let mut f_diag_r = -(f_end_r * sin_t + f_vn) / sin_t;
    forces.set(MemberKind::DiagR, n_bays - 1, f_diag_r);
    let mut f_top_r = f_end_r * cos_t - f_diag_r * cos_t;
    forces.set(MemberKind::Top, n_bays - 2, f_top_r);

    for j in 2..mid {
        let idx = n_bays - j;
        let f_v = forces.loads[idx] - f_diag_r * sin_t;
        forces.set(MemberKind::Vert, idx, f_v);
        f_bot_r += f_diag_r * cos_t;
        forces.set(MemberKind::Bot, idx - 1, f_bot_r);
        f_diag_r = -f_v / sin_t;
        forces.set(MemberKind::DiagR, idx, f_diag_r);
        f_top_r -= f_diag_r * cos_t;
        forces.set(MemberKind::Top, idx - 1, f_top_r);
    }

    (r_a, r_b)
}

struct PierCell {
    x: i32,
    y: i32,
    ch: char,
    density: f64,
    attrs: u8,
}

struct TrussLayout {
    cols: usize,
    rows: usize,
    bx: i32,
    by: i32,
    bw: i32,
    bh: i32,
    has_fea_plots: bool,
    fea_top_y: i32,
    fea_h: i32,
    n_bays: usize,
    bay_w: i32,
    span: i32,
    left_x: i32,
    right_x: i32,
    deck_y: i32,
    top_y: i32,
    truss_h: i32,
    h_phys: f64,
    pier_w: i32,
    pier_top_y: i32,
    water_top_y: i32,
    pier_bot_y: i32,
    max_sag: f64,
    f_ref: f64,
    pier_cells: Vec<PierCell>,
}

fn build_layout(cols: usize, rows: usize) -> TrussLayout {
    let cols_i = cols as i32;
    let rows_i = rows as i32;
    let bx = if cols_i >= 84 { 1 } else { 0 };
    let by = 0;
    let bw = cols_i - 2 * bx;
    let bh = rows_i;

    let n_bays: usize = if cols_i >= 96 { 8 } else { 6 };
    let pier_w: i32 = if cols_i >= 110 {
        8
    } else if cols_i >= 88 {
        6
    } else {
        4
    };
    let margin_x = bx + 2;

    let avail_span = (cols_i - 2 * (margin_x + pier_w)).max(n_bays as i32 * 4);
    let bay_w = (avail_span / n_bays as i32).max(4);
    let span = bay_w * n_bays as i32;
    let left_x = ((cols_i - span) / 2).max(margin_x + pier_w);
    let right_x = left_x + span;

    let has_fea_plots = rows_i >= 28 && cols_i >= 84;
    let fea_top_y = by + 2;
    let fea_h = if rows_i >= 34 {
        6
    } else if has_fea_plots {
        5
    } else {
        0
    };

    let (top_y, deck_y, truss_h, pier_top_y, water_top_y, pier_bot_y, max_sag) = if rows_i <= 12 {
        // Small-rows fallback (L20): keep the truss upright (top_y < deck_y) and uncollapsed
        // when rows <= 12 instead of letting water/margin clamps invert or squash it.
        let water_rows = if rows_i >= 8 { 1 } else { 0 };
        let pier_bot_y = (rows_i - 1).max(0);
        let water_top_y = if water_rows > 0 {
            pier_bot_y - water_rows + 1
        } else {
            rows_i
        };
        let top_y = if rows_i >= 9 {
            2
        } else if rows_i >= 6 {
            1
        } else {
            0
        };
        let deck_y = if rows_i <= 1 {
            0
        } else {
            let bot_margin = if rows_i >= 10 {
                3
            } else if rows_i >= 6 {
                2
            } else {
                1
            };
            (rows_i - bot_margin).max(top_y + 1).min(rows_i - 1)
        };
        let truss_h = (deck_y - top_y).max(1);
        let pier_top_y = (deck_y + 2).min(rows_i);
        let max_sag = if truss_h <= 2 { 0.0 } else { 0.35 };
        (
            top_y,
            deck_y,
            truss_h,
            pier_top_y,
            water_top_y,
            pier_bot_y,
            max_sag,
        )
    } else {
        let mut truss_h = ((rows_i as f64 * 0.24) as i32).clamp(5, 10);
        let min_top_y = if has_fea_plots {
            fea_top_y + fea_h + 3
        } else {
            (by + 3).max(3)
        };
        let water_rows = if rows_i >= 28 { 3 } else { 2 };
        let pier_bot_y = rows_i - 2;
        let water_top_y = pier_bot_y - water_rows + 1;

        let usable_h = (water_top_y - min_top_y).max(truss_h + 4);
        let mut top_y = min_top_y + ((usable_h - truss_h) / 3).max(0);
        let deck_y = (top_y + truss_h).min(water_top_y - 4);
        top_y = (deck_y - truss_h).max(min_top_y);
        truss_h = (deck_y - top_y).max(5);
        let pier_top_y = deck_y + 2;
        let max_sag = if rows_i >= 34 {
            1.40
        } else if rows_i >= 26 {
            1.10
        } else {
            0.85
        };
        (
            top_y,
            deck_y,
            truss_h,
            pier_top_y,
            water_top_y,
            pier_bot_y,
            max_sag,
        )
    };

    let h_phys = truss_h as f64 / (bay_w as f64 * 0.5).max(1.0);

    let mut ref_forces = TrussForces::default();
    solve_pratt_truss_into(n_bays, h_phys, 0.5, 1.0, 0.11, &mut ref_forces);
    let f_ref = ref_forces.max_abs();

    let mut pier_cells = Vec::new();
    for (side, anchor_x) in [(-1i32, left_x), (1i32, right_x)] {
        let px_start = if side == -1 {
            (anchor_x - pier_w + 1).max(bx + 1)
        } else {
            anchor_x
        };
        let px_end = if side == -1 {
            anchor_x + 1
        } else {
            (anchor_x + pier_w).min(cols_i - bx - 1)
        };
        for py in pier_top_y..=pier_bot_y {
            let depth_t = (py - pier_top_y) as f64 / (pier_bot_y - pier_top_y).max(1) as f64;
            let bank_extra = if depth_t > 0.35 {
                2
            } else if depth_t > 0.15 {
                1
            } else {
                0
            };
            let foot_extra = if depth_t > 0.72 { 1 } else { 0 };
            let x_lo = (px_start - if side == -1 { bank_extra } else { foot_extra }).max(bx + 1);
            let x_hi =
                (px_end + if side == 1 { bank_extra } else { foot_extra }).min(cols_i - bx - 1);
            for px in x_lo..x_hi {
                let is_course = (py - pier_top_y).rem_euclid(2) == 0;
                let is_mortar =
                    ((px + if is_course { 2 } else { 0 }).rem_euclid(4) == 0) && depth_t > 0.08;
                let edge_dist = (px - x_lo).min(x_hi - 1 - px);
                let noise = hash2d(px, py, 19);
                let density = (0.86
                    - depth_t * 0.24
                    - if edge_dist == 0 { 0.14 } else { 0.0 }
                    - if is_mortar { 0.18 } else { 0.0 }
                    + (noise - 0.5) * 0.18)
                    .clamp(0.0, 1.0);
                let dithered =
                    (density + BAYER4[(py as usize) & 3][(px as usize) & 3] * 0.18).clamp(0.0, 1.0);
                let idx = ((dithered * 4.99) as usize).clamp(1, 4);
                let ch = if is_mortar { '▒' } else { SHADE_BLOCKS[idx] };
                let attrs = if dithered > 0.48 { 0 } else { 2 };
                pier_cells.push(PierCell {
                    x: px,
                    y: py,
                    ch,
                    density: dithered,
                    attrs,
                });
            }
        }
    }

    TrussLayout {
        cols,
        rows,
        bx,
        by,
        bw,
        bh,
        has_fea_plots,
        fea_top_y,
        fea_h,
        n_bays,
        bay_w,
        span,
        left_x,
        right_x,
        deck_y,
        top_y,
        truss_h,
        h_phys,
        pier_w,
        pier_top_y,
        water_top_y,
        pier_bot_y,
        max_sag,
        f_ref,
        pier_cells,
    }
}

/// Draws a repeated horizontal glyph run without allocating a `String` (M11).
fn draw_hline(surf: &mut Surface, x: i32, y: i32, len: i32, ch: char, fg: Rgb, attrs: u8) {
    for dx in 0..len.max(0) {
        surf.set_glyph(x + dx, y, ch, Some(fg), attrs);
    }
}

#[derive(Clone, Copy)]
enum ElemKind {
    Horiz,
    Vert,
    Diag,
}

struct StressTrussAnim {
    comp_lut: Vec<Rgb>,
    tens_lut: Vec<Rgb>,
    pier_lut: Vec<Rgb>,
    water_lut: Vec<Rgb>,
    grid_steel: Rgb,
    dim_steel: Rgb,
    mid_steel: Rgb,
    hi_steel: Rgb,
    load_head: Rgb,
    load_mid: Rgb,
    cache: Option<TrussLayout>,
    forces: TrussForces,
}

impl StressTrussAnim {
    fn stress_style(&self, norm_force: f64) -> (Rgb, u8, f64) {
        let mag = (norm_force.abs()).clamp(0.0, 1.0);
        if mag < 0.055 {
            return (self.dim_steel, 2, mag);
        }
        let attrs = if mag > 0.56 {
            1
        } else if mag > 0.18 {
            0
        } else {
            2
        };
        if norm_force < 0.0 {
            let idx =
                ((0.20 + mag * 0.80).clamp(0.0, 1.0) * (self.comp_lut.len() - 1) as f64) as usize;
            (self.comp_lut[idx], attrs, mag)
        } else {
            let idx =
                ((0.20 + mag * 0.80).clamp(0.0, 1.0) * (self.tens_lut.len() - 1) as f64) as usize;
            (self.tens_lut[idx], attrs, mag)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_member(
        &self,
        surf: &mut Surface,
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
        norm_force: f64,
        flow_dir: i32,
        t: f64,
        seed: i32,
        kind: ElemKind,
        heavy: bool,
    ) {
        let (base_fg, base_attrs, mag) = self.stress_style(norm_force);
        let is_comp = norm_force < 0.0;
        let lut = if is_comp {
            &self.comp_lut
        } else {
            &self.tens_lut
        };
        let lut_max = lut.len() - 1;

        let dx_c = x1 - x0;
        let dy_c = y1 - y0;
        let dx = dx_c.abs();
        let dy = -dy_c.abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        // Bresenham advances the major axis by 1 on every step, so total points is max(|dx|,|dy|)+1.
        let n_pts = dx.max(-dy).max(1) as usize;

        let has_pulse = mag > 0.14;
        let pulse_speed = (0.58 + 0.95 * mag) * if flow_dir >= 0 { 1.0 } else { -1.0 };
        let phase_off = (seed as f64 * 0.37).rem_euclid(1.0);
        let p1 = (t * pulse_speed + phase_off).rem_euclid(1.0);
        let p2 = (p1 + 0.5).rem_euclid(1.0);

        let (arrow, base_glyph) = match kind {
            ElemKind::Horiz => (
                if flow_dir >= 0 { '▸' } else { '◂' },
                if heavy { '═' } else { '─' },
            ),
            ElemKind::Vert => (
                if flow_dir >= 0 { '▾' } else { '▴' },
                if heavy { '║' } else { '│' },
            ),
            ElemKind::Diag => {
                let arr = if (dx_c.abs() as f64) >= (dy_c.abs() as f64) * 1.4 {
                    if dx_c * flow_dir >= 0 {
                        '▸'
                    } else {
                        '◂'
                    }
                } else if dy_c * flow_dir >= 0 {
                    '▾'
                } else {
                    '▴'
                };
                let bg = if dx_c * dy_c > 0 { '\\' } else { '/' };
                (arr, bg)
            }
        };

        let mut err = dx + dy;
        let mut px = x0;
        let mut py = y0;
        let mut idx_pt = 0usize;
        loop {
            let s = idx_pt as f64 / n_pts as f64;
            let dp1 = (s - p1).abs().min(1.0 - (s - p1).abs());
            let dp2 = if heavy {
                (s - p2).abs().min(1.0 - (s - p2).abs())
            } else {
                1.0
            };
            let dp = dp1.min(dp2);

            let mut glyph = base_glyph;
            let mut fg = base_fg;
            let mut attrs = base_attrs;

            if has_pulse && dp < 0.068 {
                glyph = if mag > 0.24 { arrow } else { '✦' };
                let idx =
                    (((0.80 + mag * 0.20).clamp(0.0, 1.0) * lut_max as f64) as usize).min(lut_max);
                fg = lut[idx];
                attrs = 1;
            } else if has_pulse && dp < 0.16 {
                let idx =
                    (((0.60 + mag * 0.35).clamp(0.0, 1.0) * lut_max as f64) as usize).min(lut_max);
                fg = lut[idx];
                attrs = if mag > 0.46 { 1 } else { 0 };
            } else if mag > 0.64 {
                let bayer = BAYER4[(py as usize) & 3][(px as usize) & 3];
                if is_comp && (mag + bayer * 0.28) > 0.76 {
                    glyph = if mag > 0.84 { '▓' } else { '▒' };
                } else if !is_comp && matches!(kind, ElemKind::Horiz) && (mag + bayer * 0.24) > 0.74
                {
                    glyph = if mag > 0.84 { '▒' } else { '═' };
                }
            }

            surf.set_glyph(px, py, glyph, Some(fg), attrs);
            if heavy && matches!(kind, ElemKind::Diag) && idx_pt > 0 && idx_pt < n_pts {
                let off_x = if dx_c > 0 { 1 } else { -1 };
                surf.set_glyph(
                    px + off_x,
                    py,
                    base_glyph,
                    Some(lerp_rgb(self.dim_steel, fg, 0.55)),
                    2,
                );
            }

            if px == x1 && py == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                px += sx;
            }
            if e2 <= dx {
                err += dx;
                py += sy;
            }
            idx_pt += 1;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_fea_diagrams(
        &self,
        surf: &mut Surface,
        bx: i32,
        bw: i32,
        fea_top_y: i32,
        fea_h: i32,
        u_load: f64,
        r_a: f64,
        r_b: f64,
        sigma_mpa: f64,
        delta_mm: f64,
        peak_label: &str,
    ) {
        let inner_x = bx + 2;
        let inner_w = bw - 4;
        if inner_w < 72 || fea_h < 5 {
            return;
        }

        let comp_max = self.comp_lut.len() - 1;
        let tens_max = self.tens_lut.len() - 1;

        let tel_w = (inner_w / 4).clamp(24, 30);
        let rem_w = inner_w - tel_w - 4;
        let m_w = rem_w / 2;
        let v_w = rem_w - m_w;

        let m_x = inner_x;
        let v_x = m_x + m_w + 2;
        let tel_x = v_x + v_w + 2;
        let plot_h = fea_h - 2;

        for ry in fea_top_y..(fea_top_y + fea_h) {
            surf.set_glyph(v_x - 1, ry, '│', Some(self.dim_steel), 2);
            surf.set_glyph(tel_x - 1, ry, '│', Some(self.dim_steel), 2);
        }
        draw_hline(surf, bx + 1, fea_top_y + fea_h, bw - 2, '─', self.dim_steel, 2);
        surf.set_glyph(v_x - 1, fea_top_y + fea_h, '┴', Some(self.dim_steel), 2);
        surf.set_glyph(tel_x - 1, fea_top_y + fea_h, '┴', Some(self.dim_steel), 2);

        // 1. Bending Moment M(x) Diagram
        let m_max_knm = 120.0 * 48.0 * u_load * (1.0 - u_load) + 185.0;
        let m_hdr = sfmt!("BENDING MOMENT M(x)   PK {m_max_knm:5.0} kN·m");
        surf.draw_text(
            m_x,
            fea_top_y,
            take_chars(&m_hdr, m_w as usize),
            Some(self.comp_lut[(comp_max as f64 * 0.82) as usize]),
            None,
            1,
        );
        for i in 0..m_w {
            let s = i as f64 / (m_w - 1).max(1) as f64;
            let m_live = if s <= u_load {
                (1.0 - u_load) * s
            } else {
                u_load * (1.0 - s)
            };
            let m_dead = 0.05 * 4.0 * s * (1.0 - s);
            let val = ((m_live + m_dead) / 0.30).clamp(0.0, 1.0);
            let px_h = val * plot_h as f64;
            for r_off in 0..plot_h {
                let ry = fea_top_y + 1 + (plot_h - 1 - r_off);
                let fill = (px_h - r_off as f64).clamp(0.0, 1.0);
                if fill <= 0.05 {
                    continue;
                }
                let g_i = ((fill * 8.0 + 0.5) as usize).clamp(1, 8);
                let fg =
                    self.comp_lut[((0.22 + val * 0.78).clamp(0.0, 1.0) * comp_max as f64) as usize];
                surf.set_glyph(
                    m_x + i,
                    ry,
                    BARS[g_i],
                    Some(fg),
                    if val > 0.72 && r_off == plot_h - 1 {
                        1
                    } else {
                        0
                    },
                );
            }
        }
        let ml_x = m_x + (u_load * (m_w - 1) as f64).round() as i32;
        draw_hline(surf, m_x, fea_top_y + fea_h - 1, m_w, '─', self.grid_steel, 2);
        surf.set_glyph(ml_x, fea_top_y + fea_h - 1, '▲', Some(self.load_head), 1);

        // 2. Shear Force V(x) Diagram
        let v_max_kn = r_a.max(r_b) * 120.0;
        let v_hdr = sfmt!("SHEAR FORCE V(x)     MAX {v_max_kn:5.1} kN");
        surf.draw_text(
            v_x,
            fea_top_y,
            take_chars(&v_hdr, v_w as usize),
            Some(self.tens_lut[(tens_max as f64 * 0.82) as usize]),
            None,
            1,
        );
        let mid_row = fea_top_y + 1 + plot_h / 2;
        let total_r = (r_a + r_b).max(0.01);
        for i in 0..v_w {
            let s = i as f64 / (v_w - 1).max(1) as f64;
            surf.set_glyph(v_x + i, mid_row, '·', Some(self.grid_steel), 2);
            let v_val = if s <= u_load {
                r_a / total_r
            } else {
                -(r_b / total_r)
            };
            let mag = (v_val.abs()).clamp(0.0, 1.0);
            if v_val >= 0.0 {
                let fg =
                    self.tens_lut[((0.28 + mag * 0.72).clamp(0.0, 1.0) * tens_max as f64) as usize];
                let h_up = (mag * (mid_row - (fea_top_y + 1)).max(1) as f64).round() as i32;
                let top_r = (mid_row - h_up.max(1)).max(fea_top_y + 1);
                for ry in top_r..=mid_row {
                    surf.set_glyph(
                        v_x + i,
                        ry,
                        if ry == top_r { '▒' } else { '░' },
                        Some(fg),
                        if ry == top_r && mag > 0.55 { 1 } else { 0 },
                    );
                }
            } else {
                let fg =
                    self.comp_lut[((0.28 + mag * 0.72).clamp(0.0, 1.0) * comp_max as f64) as usize];
                let h_dn = (mag * ((fea_top_y + plot_h) - mid_row).max(1) as f64).round() as i32;
                let bot_r = (mid_row + h_dn.max(1)).min(fea_top_y + plot_h);
                for ry in mid_row..=bot_r {
                    surf.set_glyph(
                        v_x + i,
                        ry,
                        if ry == bot_r { '▒' } else { '░' },
                        Some(fg),
                        if ry == bot_r && mag > 0.55 { 1 } else { 0 },
                    );
                }
            }
        }
        let vl_x = v_x + (u_load * (v_w - 1) as f64).round() as i32;
        draw_hline(surf, v_x, fea_top_y + fea_h - 1, v_w, '─', self.grid_steel, 2);
        surf.set_glyph(vl_x, fea_top_y + fea_h - 1, '▲', Some(self.load_head), 1);

        // 3. Real-Time Solver Telemetry & Utilization Card
        let fos = (250.0 / sigma_mpa.max(18.0)).clamp(1.05, 9.99);
        let util = (sigma_mpa / 250.0).clamp(0.0, 1.0);
        let bar_w = (tel_w - 12).clamp(8, 14);
        let filled = (util * bar_w as f64).round() as i32;
        let util_fg = if util > 0.55 {
            self.comp_lut[((0.35 + util * 0.65).clamp(0.0, 1.0) * comp_max as f64) as usize]
        } else {
            self.tens_lut[(tens_max as f64 * 0.8) as usize]
        };

        let tel_u = tel_w as usize;
        surf.draw_text(
            tel_x,
            fea_top_y,
            take_chars("STRUCTURAL TELEMETRY", tel_u),
            Some(self.hi_steel),
            None,
            1,
        );
        let l1 = sfmt!("σ_vm {sigma_mpa:5.1}MPa  FoS {fos:4.2}");
        surf.draw_text(
            tel_x,
            fea_top_y + 1,
            take_chars(&l1, tel_u),
            Some(util_fg),
            None,
            0,
        );
        let l2 = sfmt!("δ_max {delta_mm:4.1}mm  x/L {u_load:4.2}");
        surf.draw_text(
            tel_x,
            fea_top_y + 2,
            take_chars(&l2, tel_u),
            Some(self.mid_steel),
            None,
            0,
        );
        if fea_h >= 5 {
            let l3 = sfmt!("PEAK {peak_label}");
            surf.draw_text(
                tel_x,
                fea_top_y + 3,
                take_chars(&l3, tel_u),
                Some(self.load_mid),
                None,
                0,
            );
            surf.draw_text(
                tel_x,
                fea_top_y + 4,
                "UTIL [",
                Some(self.dim_steel),
                None,
                2,
            );
            for bi in 0..bar_w {
                surf.set_glyph(
                    tel_x + 6 + bi,
                    fea_top_y + 4,
                    if bi < filled { '█' } else { '░' },
                    Some(if bi < filled {
                        util_fg
                    } else {
                        self.grid_steel
                    }),
                    if bi < filled { 1 } else { 2 },
                );
            }
            let util_pct = sfmt!("] {:2}%", (util * 100.0) as i32);
            surf.draw_text(
                tel_x + 6 + bar_w,
                fea_top_y + 4,
                &util_pct,
                Some(self.dim_steel),
                None,
                2,
            );
        }
    }

    fn draw_locomotive(
        &self,
        surf: &mut Surface,
        load_x: i32,
        deck_load_y: i32,
        moving_right: bool,
        t: f64,
        cols: i32,
    ) {
        let wheel_ch = ['◎', '◐', '◉', '◑'][tick(t, 14.0).rem_euclid(4) as usize];
        let head_fg = self.load_head;
        let body_fg = self.load_mid;
        let cab_fg = self.comp_lut[((self.comp_lut.len() - 1) as f64 * 0.78) as usize];

        let y_wheel = deck_load_y - 1;
        let y_body = deck_load_y - 2;
        let y_roof = deck_load_y - 3;

        let body_len = 12i32;
        let lx = (load_x - 6).min(cols - body_len - 2).max(2);

        let (roof, body, whls) = if moving_right {
            let roof = " ╭───╔═══╗  ";
            let body = "╔╧═══╣▓▒▓╠═╗";
            let whls = StackStr::<48>::fmt(format_args!(
                "╰{wheel_ch}─{wheel_ch}─┴─▼─{wheel_ch}─{wheel_ch}╯"
            ));
            let beam_x = lx + body_len;
            for (bi, bch) in ['─', '─', '▸', '·'].into_iter().enumerate() {
                let bi_i = bi as i32;
                if beam_x + bi_i < cols - 2 {
                    surf.set_glyph(
                        beam_x + bi_i,
                        y_body,
                        bch,
                        Some(if bi < 2 { head_fg } else { body_fg }),
                        if bi < 2 { 1 } else { 2 },
                    );
                }
            }
            for si in 0..2 {
                let sy = y_roof - 1 - si;
                if sy >= 2 {
                    let drift = -si - tick(t, 3.0).rem_euclid(2);
                    let sch = ['~', '∿', '·']
                        [tick(t, 5.0).wrapping_add(si).rem_euclid(3) as usize];
                    surf.set_glyph(lx + 2 + drift, sy, sch, Some(self.mid_steel), 2);
                }
            }
            (roof, body, whls)
        } else {
            let roof = "  ╔═══╗───╮ ";
            let body = "╔═╣▓▒▓╠═══╧╗";
            let whls = StackStr::<48>::fmt(format_args!(
                "╰{wheel_ch}─{wheel_ch}─▼─┴─{wheel_ch}─{wheel_ch}╯"
            ));
            let beam_x = lx - 1;
            for (bi, bch) in ['─', '─', '◂', '·'].into_iter().enumerate() {
                let bi_i = bi as i32;
                if beam_x - bi_i >= 2 {
                    surf.set_glyph(
                        beam_x - bi_i,
                        y_body,
                        bch,
                        Some(if bi < 2 { head_fg } else { body_fg }),
                        if bi < 2 { 1 } else { 2 },
                    );
                }
            }
            for si in 0..2 {
                let sy = y_roof - 1 - si;
                if sy >= 2 {
                    let drift = si + tick(t, 3.0).rem_euclid(2);
                    let sch = ['~', '∿', '·']
                        [tick(t, 5.0).wrapping_add(si).rem_euclid(3) as usize];
                    surf.set_glyph(lx + 9 + drift, sy, sch, Some(self.mid_steel), 2);
                }
            }
            (roof, body, whls)
        };

        if y_roof >= 2 {
            surf.draw_text(lx, y_roof, roof, Some(body_fg), None, 0);
            if y_roof >= 4 {
                let load_lbl = "P=120kN";
                let lbl_len = load_lbl.chars().count() as i32;
                surf.draw_text(
                    (load_x - lbl_len / 2).min(cols - lbl_len - 2).max(2),
                    y_roof - 1,
                    load_lbl,
                    Some(head_fg),
                    None,
                    1,
                );
            }
        }
        if y_body >= 2 {
            surf.draw_text(lx, y_body, body, Some(cab_fg), None, 1);
        }
        if y_wheel >= 2 {
            surf.draw_text(lx, y_wheel, &whls, Some(head_fg), None, 1);
            surf.set_glyph(load_x, y_wheel, '▼', Some(head_fg), 1);
        }

        let sp = tick(t, 12.0).rem_euclid(SPARKLE_GLYPHS.len() as i32);
        if sp >= 3 {
            surf.set_glyph(load_x - 1, y_wheel, '✦', Some(head_fg), 1);
            surf.set_glyph(load_x + 1, y_wheel, '·', Some(body_fg), 2);
        }
    }
}

impl Animation for StressTrussAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        let cols = surf.cols;
        let rows = surf.rows;
        let cols_i = cols as i32;
        let rows_i = rows as i32;

        let lc = match &self.cache {
            Some(c) if c.cols == cols && c.rows == rows => c,
            _ => self.cache.insert(build_layout(cols, rows)),
        };

        let comp_max = self.comp_lut.len() - 1;
        let tens_max = self.tens_lut.len() - 1;
        let pier_max = self.pier_lut.len() - 1;
        let water_max = self.water_lut.len() - 1;

        let phase_load = t * 0.62 + 0.72;
        let u_load = 0.50 - 0.40 * phase_load.cos();
        let moving_right = phase_load.sin() >= 0.0;
        let load_x_f = lc.left_x as f64 + u_load * lc.span as f64;
        let load_x = load_x_f.round() as i32;

        let speed_norm = phase_load.sin().abs();
        let vib = 0.045 * speed_norm * (t * 14.0).sin();

        let n_bays = lc.n_bays;
        let h_phys = lc.h_phys;
        let inv_ref = 1.0 / lc.f_ref;
        let (r_a, r_b) =
            solve_pratt_truss_into(n_bays, h_phys, u_load, 1.0, 0.11, &mut self.forces);
        let (peak_kind, peak_idx, peak_force) = self.forces.peak;
        let Some(lc) = self.cache.as_ref() else {
            return;
        };
        let forces = &self.forces;
        let total_load = (r_a + r_b).max(0.01);
        let ra_share = r_a / total_load;
        let rb_share = r_b / total_load;
        let peak_stress_norm = peak_force.abs() * inv_ref;
        let sag_at_load = beam_deflection(u_load, u_load) * lc.max_sag + vib * (PI * u_load).sin();
        let delta_mm = sag_at_load * 12.4;
        let sigma_mpa = peak_stress_norm * 195.0;

        // 0. CAD Workstation Outer Bezel & Blueprint Coordinate Crosshairs
        if lc.bw >= 24 && lc.bh >= 12 {
            surf.draw_box(
                lc.bx,
                lc.by,
                lc.bw,
                lc.bh,
                Some(self.dim_steel),
                None,
                2,
                BoxStyle::Rounded,
                false,
            );
            let title_tag = sfmt!(" FEA-2026 · PRATT TRUSS ({}-BAY) ", lc.n_bays);
            if lc.bw >= title_tag.chars().count() as i32 + 18 {
                surf.draw_text(lc.bx + 2, lc.by, &title_tag, Some(self.hi_steel), None, 1);
            }
            let live_pulse = (tick(t, 3.0) & 1) == 0;
            let badge = if live_pulse {
                " ● FEA LIVE "
            } else {
                " ○ FEA LIVE "
            };
            let badge_len = badge.chars().count() as i32;
            if lc.bw >= 44 {
                surf.draw_text(
                    lc.bx + lc.bw - badge_len - 2,
                    lc.by,
                    badge,
                    Some(if live_pulse {
                        self.tens_lut[tens_max]
                    } else {
                        self.dim_steel
                    }),
                    None,
                    if live_pulse { 1 } else { 2 },
                );
            }
        }

        let grid_y0 = if lc.has_fea_plots {
            lc.fea_top_y + lc.fea_h + 1
        } else {
            lc.by + 2
        };
        for gy in ((grid_y0 + 1)..lc.water_top_y).step_by(4) {
            for gx in ((lc.bx + 4)..(lc.bx + lc.bw - 4)).step_by(12) {
                surf.set_glyph(gx, gy, '+', Some(self.grid_steel), 2);
            }
        }

        // 1. Upper Live FEA Analytical Diagrams
        if lc.has_fea_plots {
            let pk_lbl = member_label(peak_kind, peak_idx);
            self.draw_fea_diagrams(
                surf,
                lc.bx,
                lc.bw,
                lc.fea_top_y,
                lc.fea_h,
                u_load,
                r_a,
                r_b,
                sigma_mpa,
                delta_mm,
                &pk_lbl,
            );
        }

        // CAD span dimension callout directly above the top chord
        let dim_y = lc.top_y - 2;
        let min_dim_y = if lc.has_fea_plots {
            lc.fea_top_y + lc.fea_h
        } else {
            lc.by + 1
        };
        if dim_y > min_dim_y && lc.span >= 36 {
            let dim_lbl = sfmt!(
                " SPAN L = 48.0m · {}-BAY PRATT · H = {:.1}m ",
                lc.n_bays,
                lc.truss_h as f64 * 0.6
            );
            let lbl_len = dim_lbl.chars().count() as i32;
            let dim_cx = lc.left_x + lc.span / 2;
            let lbl_x = dim_cx - lbl_len / 2;
            surf.set_glyph(lc.left_x, dim_y, '├', Some(self.dim_steel), 2);
            surf.set_glyph(lc.right_x, dim_y, '┤', Some(self.dim_steel), 2);
            for dx_i in (lc.left_x + 1)..lc.right_x {
                if dx_i == lc.left_x + 1 {
                    surf.set_glyph(dx_i, dim_y, '◂', Some(self.dim_steel), 2);
                } else if dx_i == lc.right_x - 1 {
                    surf.set_glyph(dx_i, dim_y, '▸', Some(self.dim_steel), 2);
                } else if dx_i < lbl_x || dx_i >= lbl_x + lbl_len {
                    surf.set_glyph(dx_i, dim_y, '─', Some(self.grid_steel), 2);
                }
            }
            surf.draw_text(lbl_x, dim_y, &dim_lbl, Some(self.dim_steel), None, 2);
        }

        // Compute deflected integer joint coordinates (n_bays is 6 or 8, so 9 slots suffice).
        let mut bot_nodes = [(0i32, 0i32); 9];
        let mut top_nodes = [(0i32, 0i32); 9];
        for i in 0..=lc.n_bays {
            let nx = lc.left_x + i as i32 * lc.bay_w;
            let s = i as f64 / lc.n_bays as f64;
            let mut sag = beam_deflection(s, u_load) * lc.max_sag;
            if i > 0 && i < lc.n_bays {
                sag += vib * (PI * s).sin();
            }
            bot_nodes[i] = (nx, (lc.deck_y as f64 + sag).round() as i32);
            top_nodes[i] = (nx, (lc.top_y as f64 + sag * 0.90).round() as i32);
        }

        // 2. Animated Shimmering Canyon River Beneath the Bridge
        let water_end = (rows_i - 1).min(lc.pier_bot_y + 1);
        for wy in lc.water_top_y..water_end {
            let depth_w =
                (wy - lc.water_top_y) as f64 / (lc.pier_bot_y - lc.water_top_y).max(1) as f64;
            for wx in (lc.bx + 2)..(lc.bx + lc.bw - 2) {
                let wave = (wx as f64 * 0.24 - t * (1.8 + 0.5 * depth_w) + wy as f64 * 1.7).sin();
                let wave2 = (wx as f64 * 0.13 + t * 1.1 - wy as f64 * 0.9).cos();
                let comb = 0.5 + 0.32 * wave + 0.18 * wave2;
                if comb < 0.28 {
                    continue;
                }
                let dist_load = (wx - load_x).abs() as f64;
                let refl = (1.0 - dist_load / 14.0).clamp(0.0, 1.0)
                    * if wy == lc.water_top_y { 0.45 } else { 0.22 };
                let wi =
                    ((comb * (1.0 - depth_w * 0.35)).clamp(0.0, 1.0) * water_max as f64) as usize;
                let base_w = self.water_lut[wi];
                let fg_w = if refl > 0.08 {
                    lerp_rgb(base_w, self.load_mid, refl)
                } else {
                    base_w
                };
                let (ch_w, at_w) = if comb > 0.80 && wy == lc.water_top_y {
                    ('≈', 0)
                } else if comb > 0.58 {
                    ('~', if wy == lc.water_top_y { 0 } else { 2 })
                } else {
                    (if (wx & 1) == 0 { '─' } else { '·' }, 2)
                };
                surf.set_glyph(wx, wy, ch_w, Some(fg_w), at_w);
            }
        }

        // Approach roadway embankments leading onto both bridge abutments
        for ex in (lc.bx + 1)..lc.left_x {
            surf.set_glyph(ex, lc.deck_y, '═', Some(self.mid_steel), 0);
            if lc.deck_y + 1 < rows_i - 1 {
                surf.set_glyph(
                    ex,
                    lc.deck_y + 1,
                    '▓',
                    Some(self.pier_lut[(pier_max as f64 * 0.55) as usize]),
                    2,
                );
            }
        }
        for ex in (lc.right_x + 1)..(lc.bx + lc.bw - 1) {
            surf.set_glyph(ex, lc.deck_y, '═', Some(self.mid_steel), 0);
            if lc.deck_y + 1 < rows_i - 1 {
                surf.set_glyph(
                    ex,
                    lc.deck_y + 1,
                    '▓',
                    Some(self.pier_lut[(pier_max as f64 * 0.55) as usize]),
                    2,
                );
            }
        }

        // Heavy masonry abutment piers
        for pc in &lc.pier_cells {
            let is_left = pc.x <= lc.left_x + 1;
            let share = if is_left { ra_share } else { rb_share };
            let base_c = self.pier_lut[(pc.density * pier_max as f64) as usize];
            if pc.y == lc.pier_top_y {
                let warm_c = self.comp_lut[(share.clamp(0.0, 1.0) * comp_max as f64) as usize];
                let fg = lerp_rgb(base_c, warm_c, (share * 0.65).clamp(0.0, 1.0));
                surf.set_glyph(pc.x, pc.y, pc.ch, Some(fg), 0);
            } else {
                surf.set_glyph(pc.x, pc.y, pc.ch, Some(base_c), pc.attrs);
            }
        }

        // Steel pin (left) & roller (right) bearings + dynamic upward reaction vector arrows
        let left_plate_fg = lerp_rgb(
            self.mid_steel,
            self.comp_lut[((ra_share * 1.1).clamp(0.0, 1.0) * comp_max as f64) as usize],
            0.62,
        );
        let right_plate_fg = lerp_rgb(
            self.mid_steel,
            self.comp_lut[((rb_share * 1.1).clamp(0.0, 1.0) * comp_max as f64) as usize],
            0.62,
        );

        draw_hline(
            surf,
            (lc.left_x - lc.pier_w + 1).max(lc.bx + 1),
            lc.pier_top_y - 1,
            lc.pier_w,
            '═',
            self.mid_steel,
            0,
        );
        surf.set_glyph(lc.left_x, lc.deck_y + 1, '▲', Some(left_plate_fg), 1);
        surf.set_glyph(lc.left_x - 1, lc.deck_y + 1, '═', Some(self.dim_steel), 2);
        surf.set_glyph(lc.left_x + 1, lc.deck_y + 1, '═', Some(self.dim_steel), 2);

        let right_cap_len = lc.pier_w.min(lc.bx + lc.bw - 1 - lc.right_x).max(0);
        draw_hline(
            surf,
            lc.right_x,
            lc.pier_top_y - 1,
            right_cap_len,
            '═',
            self.mid_steel,
            0,
        );
        surf.set_glyph(lc.right_x, lc.deck_y + 1, '▲', Some(right_plate_fg), 1);
        surf.set_glyph(lc.right_x + 1, lc.deck_y + 1, '◎', Some(right_plate_fg), 0);
        if lc.right_x - 1 > lc.left_x {
            surf.set_glyph(lc.right_x - 1, lc.deck_y + 1, '◎', Some(right_plate_fg), 0);
        }

        // Dynamic vertical reaction force arrows
        let max_vec_h = (lc.water_top_y - lc.pier_top_y - 1).clamp(2, 6);
        for (is_left, share, plate_fg) in [
            (true, ra_share, left_plate_fg),
            (false, rb_share, right_plate_fg),
        ] {
            let vec_h = (share * max_vec_h as f64).round() as i32;
            let vec_h = vec_h.max(1);
            let vx = if is_left {
                lc.left_x + 2
            } else {
                lc.right_x - 2
            };
            for vi in 0..vec_h {
                let vy = lc.pier_top_y + vi;
                if vy < lc.water_top_y {
                    surf.set_glyph(
                        vx,
                        vy,
                        if vi == 0 { '▲' } else { '┃' },
                        Some(plate_fg),
                        if share > 0.52 { 1 } else { 0 },
                    );
                }
            }
            let lbl = if is_left {
                sfmt!(
                    "R1 {:2}% ({:4.0}kN)",
                    (ra_share * 100.0).round() as i32,
                    r_a * 120.0
                )
            } else {
                sfmt!(
                    "({:4.0}kN) {:2}% R2",
                    r_b * 120.0,
                    (rb_share * 100.0).round() as i32
                )
            };
            let lbl_len = lbl.chars().count() as i32;
            let lx = if is_left {
                lc.left_x + 4
            } else {
                lc.right_x - 3 - lbl_len
            };
            if lc.pier_top_y < lc.water_top_y && lc.left_x + 4 < lc.right_x - 4 {
                surf.draw_text(
                    lx,
                    lc.pier_top_y,
                    &lbl,
                    Some(plate_fg),
                    None,
                    if share > 0.55 { 1 } else { 0 },
                );
            }
            if lc.pier_top_y + 1 < lc.water_top_y {
                let sup_lbl = if is_left {
                    "PIN SUPPORT (A)"
                } else {
                    "ROLLER SUPPORT (B)"
                };
                let sup_len = sup_lbl.chars().count() as i32;
                let slx = if is_left {
                    lc.left_x + 4
                } else {
                    lc.right_x - 3 - sup_len
                };
                if lc.left_x + 4 + 20 < lc.right_x - 20 {
                    surf.draw_text(
                        slx,
                        lc.pier_top_y + 1,
                        sup_lbl,
                        Some(self.dim_steel),
                        None,
                        2,
                    );
                }
            }
        }

        // Structural elevation datum markers & river waterline label
        if lc.water_top_y - 1 > lc.pier_top_y + 2 && lc.span >= 40 {
            surf.draw_text(
                lc.left_x + 4,
                lc.water_top_y - 1,
                "WL 0.0m ─ RIVER DATUM",
                Some(self.water_lut[(water_max as f64 * 0.62) as usize]),
                None,
                2,
            );
            let right_el = "EL +12.0m DECK";
            let rel_len = right_el.chars().count() as i32;
            surf.draw_text(
                lc.right_x - 3 - rel_len,
                lc.water_top_y - 1,
                right_el,
                Some(self.dim_steel),
                None,
                2,
            );
        }

        // 3. Heavy Structural Steel Truss Members & Force-Flow Pulses
        let mid = lc.n_bays / 2;

        for i in 0..lc.n_bays {
            let (x0, y0) = bot_nodes[i];
            let (x1, y1) = bot_nodes[i + 1];
            let cx_mid = (x0 + x1) as f64 * 0.5;
            let flow_dir = if cx_mid < load_x_f { -1 } else { 1 };
            self.draw_member(
                surf,
                x0,
                y0,
                x1,
                y1,
                forces.get(MemberKind::Bot, i) * inv_ref,
                flow_dir,
                t,
                10 + i as i32,
                ElemKind::Horiz,
                true,
            );
        }

        for i in 1..(lc.n_bays - 1) {
            let (x0, y0) = top_nodes[i];
            let (x1, y1) = top_nodes[i + 1];
            let cx_mid = (x0 + x1) as f64 * 0.5;
            let flow_dir = if cx_mid < load_x_f { -1 } else { 1 };
            self.draw_member(
                surf,
                x0,
                y0,
                x1,
                y1,
                forces.get(MemberKind::Top, i) * inv_ref,
                flow_dir,
                t,
                30 + i as i32,
                ElemKind::Horiz,
                true,
            );
        }

        self.draw_member(
            surf,
            top_nodes[1].0,
            top_nodes[1].1,
            bot_nodes[0].0,
            bot_nodes[0].1,
            forces.get(MemberKind::EndL, 0) * inv_ref,
            1,
            t,
            51,
            ElemKind::Diag,
            true,
        );
        self.draw_member(
            surf,
            top_nodes[lc.n_bays - 1].0,
            top_nodes[lc.n_bays - 1].1,
            bot_nodes[lc.n_bays].0,
            bot_nodes[lc.n_bays].1,
            forces.get(MemberKind::EndR, lc.n_bays - 1) * inv_ref,
            1,
            t,
            52,
            ElemKind::Diag,
            true,
        );

        for i in 1..lc.n_bays {
            let (bx_n, by_n) = bot_nodes[i];
            let (tx_n, ty_n) = top_nodes[i];
            let f_v = forces.get(MemberKind::Vert, i) * inv_ref;
            let flow_dir = if f_v < 0.0 { 1 } else { -1 };
            self.draw_member(
                surf,
                tx_n,
                ty_n,
                bx_n,
                by_n,
                f_v,
                flow_dir,
                t,
                70 + i as i32,
                ElemKind::Vert,
                true,
            );
        }

        for i in 1..mid {
            let (tx_n, ty_n) = top_nodes[i];
            let (bx_n, by_n) = bot_nodes[i + 1];
            let f_d = forces.get(MemberKind::DiagL, i) * inv_ref;
            let flow_dir = if f_d >= 0.0 { -1 } else { 1 };
            self.draw_member(
                surf,
                tx_n,
                ty_n,
                bx_n,
                by_n,
                f_d,
                flow_dir,
                t,
                90 + i as i32,
                ElemKind::Diag,
                false,
            );
        }

        for i in (mid + 1)..lc.n_bays {
            let (tx_n, ty_n) = top_nodes[i];
            let (bx_n, by_n) = bot_nodes[i - 1];
            let f_d = forces.get(MemberKind::DiagR, i) * inv_ref;
            let flow_dir = if f_d >= 0.0 { -1 } else { 1 };
            self.draw_member(
                surf,
                tx_n,
                ty_n,
                bx_n,
                by_n,
                f_d,
                flow_dir,
                t,
                110 + i as i32,
                ElemKind::Diag,
                false,
            );
        }

        // 4. Riveted Gusset Joint Plates
        let pick_peak = |acc: f64, val: f64| if val.abs() > acc.abs() { val } else { acc };
        for (i, &(bx_n, by_n)) in bot_nodes.iter().enumerate().take(lc.n_bays + 1) {
            let mut peak = 0.0_f64;
            if i < lc.n_bays {
                peak = pick_peak(peak, forces.get(MemberKind::Bot, i) * inv_ref);
            }
            if i > 0 {
                peak = pick_peak(peak, forces.get(MemberKind::Bot, i - 1) * inv_ref);
            }
            if i > 0 && i < lc.n_bays {
                peak = pick_peak(peak, forces.get(MemberKind::Vert, i) * inv_ref);
            }
            if i == 0 {
                peak = pick_peak(peak, forces.get(MemberKind::EndL, 0) * inv_ref);
            } else if i == lc.n_bays {
                peak = pick_peak(peak, forces.get(MemberKind::EndR, lc.n_bays - 1) * inv_ref);
            }
            let (fg, attrs, mag) = self.stress_style(peak);
            let node_ch = if i == 0 || i == lc.n_bays {
                '◆'
            } else if mag > 0.60 {
                '●'
            } else {
                '◎'
            };
            surf.set_glyph(
                bx_n,
                by_n,
                node_ch,
                Some(fg),
                if i == 0 || i == lc.n_bays || mag > 0.55 {
                    1
                } else {
                    attrs
                },
            );
            if i >= 1
                && i < lc.n_bays
                && lc.bay_w >= 8
                && by_n + 1 < lc.water_top_y - 1
                && !((i == 1 || i == lc.n_bays - 1) && by_n + 1 == lc.pier_top_y)
            {
                let l_lbl = StackStr::<8>::fmt(format_args!("L{i}"));
                surf.draw_text(
                    bx_n - 1,
                    by_n + 1,
                    &l_lbl,
                    Some(self.dim_steel),
                    None,
                    2,
                );
            }
        }

        let min_u_y = if lc.has_fea_plots {
            lc.fea_top_y + lc.fea_h
        } else {
            lc.by + 1
        };
        for (i, &(tx_n, ty_n)) in top_nodes.iter().enumerate().take(lc.n_bays).skip(1) {
            let mut peak_t = forces.get(MemberKind::Vert, i) * inv_ref;
            if i < lc.n_bays - 1 {
                peak_t = pick_peak(peak_t, forces.get(MemberKind::Top, i) * inv_ref);
            }
            if i > 1 {
                peak_t = pick_peak(peak_t, forces.get(MemberKind::Top, i - 1) * inv_ref);
            }
            if i == 1 {
                peak_t = pick_peak(peak_t, forces.get(MemberKind::EndL, 0) * inv_ref);
            } else if i == lc.n_bays - 1 {
                peak_t = pick_peak(
                    peak_t,
                    forces.get(MemberKind::EndR, lc.n_bays - 1) * inv_ref,
                );
            }
            let (fg_t, attrs_t, mag_t) = self.stress_style(peak_t);
            let node_ch_t = if mag_t > 0.68 { '◆' } else { '◎' };
            surf.set_glyph(
                tx_n,
                ty_n,
                node_ch_t,
                Some(fg_t),
                if mag_t > 0.55 { 1 } else { attrs_t },
            );
            if lc.bay_w >= 8 && ty_n - 1 > min_u_y {
                let u_lbl = StackStr::<8>::fmt(format_args!("U{i}"));
                surf.draw_text(
                    tx_n - 1,
                    ty_n - 1,
                    &u_lbl,
                    Some(self.dim_steel),
                    None,
                    2,
                );
            }
        }

        // Chord & web role callout labels
        if lc.bay_w >= 10 && lc.span >= 64 {
            let mid_top_x = (top_nodes[2].0 + top_nodes[3].0) / 2;
            let mid_top_y = top_nodes[2].1.min(top_nodes[3].1) - 2;
            let min_lbl_y = if lc.has_fea_plots {
                lc.fea_top_y + lc.fea_h + 1
            } else {
                lc.by + 2
            };
            if mid_top_y > min_lbl_y {
                surf.draw_text(
                    mid_top_x - 7,
                    mid_top_y,
                    "TOP CHORD [C]",
                    Some(self.comp_lut[(comp_max as f64 * 0.62) as usize]),
                    None,
                    2,
                );
            }
            let mid_bot_x = (bot_nodes[mid].0 + bot_nodes[mid + 1].0) / 2;
            let mid_bot_y = bot_nodes[mid].1.max(bot_nodes[mid + 1].1) + 2;
            if mid_bot_y < lc.water_top_y - 1 {
                surf.draw_text(
                    mid_bot_x - 7,
                    mid_bot_y,
                    "BOT CHORD [T]",
                    Some(self.tens_lut[(tens_max as f64 * 0.62) as usize]),
                    None,
                    2,
                );
            }
        }

        // 5. Detailed Heavy Freight Locomotive Rolling Across the Deflected Deck
        let deck_load_y = (lc.deck_y as f64 + sag_at_load).round() as i32;
        self.draw_locomotive(surf, load_x, deck_load_y, moving_right, t, cols_i);

        // 6. Bottom Bezel Engineering Legend
        let legend_y = lc.by + lc.bh - 1;
        let comp_swatch = self.comp_lut[(comp_max as f64 * 0.85) as usize];
        let tens_swatch = self.tens_lut[(tens_max as f64 * 0.85) as usize];
        let telem = sfmt!("  │  δ_max {delta_mm:4.1}mm  │  σ_peak {sigma_mpa:5.1}MPa ");
        let segs: [(&str, Rgb, u8); 7] = [
            (" COMP ", self.dim_steel, 2),
            ("▓", comp_swatch, 1),
            ("  TENS ", self.dim_steel, 2),
            ("▒", tens_swatch, 1),
            ("  LOAD ", self.dim_steel, 2),
            ("▼ 120kN", self.load_head, 1),
            (&telem, self.mid_steel, 0),
        ];
        let total_w: i32 = segs.iter().map(|s| s.0.chars().count() as i32).sum();
        if total_w + 4 <= lc.bw {
            let mut lx = lc.bx + (lc.bw - total_w) / 2;
            for &(text, fg, attrs) in &segs {
                surf.draw_text(lx, legend_y, text, Some(fg), None, attrs);
                lx += text.chars().count() as i32;
            }
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    let spec = palette_spec(palette);
    let comp_lut = build_oklab_lut(&spec.comp, 64);
    let tens_lut = build_oklab_lut(&spec.tens, 64);
    let steel_lut = build_oklab_lut(&spec.steel, 48);
    let pier_lut = build_oklab_lut(&spec.pier, 48);
    let load_lut = build_oklab_lut(&spec.load, 48);
    let water_lut = build_oklab_lut(&spec.water, 48);

    let steel_max = steel_lut.len() - 1;
    let load_max = load_lut.len() - 1;

    let grid_steel = steel_lut[(steel_max as f64 * 0.14) as usize];
    let dim_steel = steel_lut[(steel_max as f64 * 0.28) as usize];
    let mid_steel = steel_lut[(steel_max as f64 * 0.62) as usize];
    let hi_steel = steel_lut[steel_max];
    let load_head = load_lut[load_max];
    let load_mid = load_lut[(load_max as f64 * 0.64) as usize];

    Ok(Box::new(StressTrussAnim {
        comp_lut,
        tens_lut,
        pier_lut,
        water_lut,
        grid_steel,
        dim_steel,
        mid_steel,
        hi_steel,
        load_head,
        load_mid,
        cache: None,
        forces: TrussForces::default(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_rows_fallback_never_inverts_or_collapses() {
        for cols in [1usize, 10, 40, 80, 120] {
            for rows in 2..=12usize {
                let lc = build_layout(cols, rows);
                assert!(
                    lc.top_y < lc.deck_y,
                    "inverted/collapsed truss at {cols}x{rows}: top_y={} deck_y={}",
                    lc.top_y,
                    lc.deck_y
                );
                assert!(
                    lc.deck_y < rows as i32,
                    "deck out of bounds at {cols}x{rows}: deck_y={}",
                    lc.deck_y
                );
                assert!(lc.truss_h >= 1);
            }
        }
    }
}
