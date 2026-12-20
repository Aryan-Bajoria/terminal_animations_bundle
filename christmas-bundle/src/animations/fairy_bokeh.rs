use anim_core::{
    build_oklab_lut, hash2d, math, scale_rgb, smoothstep, AirflowOpts, AnimError, Animation,
    AnimationMeta, Rgb, Surface, BAYER4, SHADE_BLOCKS, SPARKLE_GLYPHS,
};
use std::f64::consts::TAU;

pub const META: AnimationMeta = AnimationMeta {
    slug: "bokeh",
    title: "Fairy-Light Bokeh Curtain",
    description: "Dreamy ANSI fairy-light curtain with draped catenary wires, Matrix light strands, and circular bokeh across three parallax depth planes.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "christmas",
    palettes: &["warm", "festive", "arctic"],
    palette_swatches: &[
        [(248, 192, 68), (252, 148, 64), (246, 152, 156)],
        [(255, 116, 132), (102, 240, 162), (252, 200, 74)],
        [(126, 232, 255), (176, 192, 255), (136, 242, 236)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const LUT_SIZE: usize = 48;
const TWINKLE_STEPS: usize = 18;

struct PaletteSpec {
    wire: Rgb,
    families: [[Rgb; 4]; 4],
}

const WARM_SPEC: PaletteSpec = PaletteSpec {
    wire: (118, 88, 68),
    families: [
        [(36, 18, 6), (168, 96, 20), (248, 192, 68), (255, 246, 208)],
        [(46, 18, 10), (188, 78, 28), (252, 148, 64), (255, 236, 198)],
        [
            (48, 20, 26),
            (182, 72, 84),
            (246, 152, 156),
            (255, 234, 232),
        ],
        [
            (42, 32, 20),
            (158, 130, 88),
            (236, 210, 158),
            (255, 252, 238),
        ],
    ],
};

const FESTIVE_SPEC: PaletteSpec = PaletteSpec {
    wire: (96, 86, 116),
    families: [
        [
            (50, 10, 18),
            (194, 34, 56),
            (255, 116, 132),
            (255, 226, 228),
        ],
        [
            (10, 44, 28),
            (24, 162, 92),
            (102, 240, 162),
            (226, 255, 238),
        ],
        [(44, 22, 6), (182, 114, 20), (252, 200, 74), (255, 248, 212)],
        [
            (48, 12, 38),
            (182, 46, 128),
            (246, 134, 202),
            (255, 226, 244),
        ],
    ],
};

const ARCTIC_SPEC: PaletteSpec = PaletteSpec {
    wire: (74, 102, 136),
    families: [
        [
            (12, 40, 74),
            (30, 154, 222),
            (126, 232, 255),
            (236, 252, 255),
        ],
        [
            (22, 28, 82),
            (86, 106, 222),
            (176, 192, 255),
            (242, 246, 255),
        ],
        [
            (12, 48, 58),
            (36, 172, 176),
            (136, 242, 236),
            (236, 255, 254),
        ],
        [
            (34, 44, 68),
            (126, 152, 194),
            (208, 228, 252),
            (250, 253, 255),
        ],
    ],
};

fn palette_spec(palette: &str) -> &'static PaletteSpec {
    match palette {
        "festive" => &FESTIVE_SPEC,
        "arctic" => &ARCTIC_SPEC,
        _ => &WARM_SPEC,
    }
}

const NEAR_CORES: [char; 5] = ['●', '▓', '*', '✧', '✦'];
const SHADE_SOFT: char = SHADE_BLOCKS[1]; // ░
const SHADE_MID: char = SHADE_BLOCKS[2]; // ▒
const SHADE_DENSE: char = SHADE_BLOCKS[3]; // ▓

struct StrandSpec {
    x_frac: f64,
    y_end_frac: f64,
    sway_amp: f64,
    sway_freq: f64,
    phase: f64,
    pulse_speed: f64,
    pulse_period: f64,
    pulse_phase: f64,
    family: usize,
}

struct OrbSpec {
    plane: i8,
    strand_idx: isize,
    u: f64,
    x_frac: f64,
    radius: f64,
    family: usize,
    freq: f64,
    twinkle_freq: f64,
    phase: f64,
    sway_amp: f64,
    sway_freq: f64,
    has_tail: bool,
}

struct SceneCache {
    cols: usize,
    rows: usize,
    n_swags: i32,
    sag_rows: f64,
    strands: Vec<StrandSpec>,
    orbs: Vec<OrbSpec>,
    acc_r: Vec<i32>,
    acc_g: Vec<i32>,
    acc_b: Vec<i32>,
    best_plane: Vec<i8>,
    best_prio: Vec<f64>,
    best_glyph: Vec<char>,
    best_attrs: Vec<u8>,
    touched: Vec<usize>,
    /// Per-frame strand anchor/top/bottom, reused across frames (L3).
    strand_top: Vec<(f64, f64, f64)>,
}

impl SceneCache {
    fn new(cols: usize, rows: usize) -> Self {
        let n_cells = cols * rows;
        let scale = (((cols as f64 * 0.5) / 55.0).min(rows as f64 / 36.0)).clamp(0.72, 1.25);
        let n_swags = if cols >= 68 { 3 } else { 2 };
        let sag_rows = (rows as f64 * 0.11).clamp(2.2, 4.4);

        let strands = Self::build_strands(cols);
        let orbs = Self::build_orbs(cols, scale, strands.len());
        let n_strands_cap = strands.len();

        Self {
            cols,
            rows,
            n_swags,
            sag_rows,
            strands,
            orbs,
            acc_r: vec![0; n_cells],
            acc_g: vec![0; n_cells],
            acc_b: vec![0; n_cells],
            best_plane: vec![-1; n_cells],
            best_prio: vec![0.0; n_cells],
            best_glyph: vec![' '; n_cells],
            best_attrs: vec![0; n_cells],
            touched: Vec::with_capacity(n_cells),
            strand_top: Vec::with_capacity(n_strands_cap),
        }
    }

    fn build_strands(cols: usize) -> Vec<StrandSpec> {
        let n_strands = if cols >= 92 { 13 } else { 10 };
        let mut strands = Vec::with_capacity(n_strands);
        for i in 0..n_strands {
            let ii = i as i32;
            let u = (i as f64 + 0.5) / n_strands as f64;
            let jitter = (hash2d(ii, 11, 101) - 0.5) * (0.35 / n_strands as f64);
            let x_frac = (0.06 + u * 0.88 + jitter).clamp(0.05, 0.95);
            let hem_wave = 0.5 + 0.5 * (i as f64 * 1.65 + 0.4).sin();
            let y_end_frac = 0.38 + hem_wave * 0.46 + hash2d(ii, 23, 101) * 0.06;
            strands.push(StrandSpec {
                x_frac,
                y_end_frac: y_end_frac.clamp(0.34, 0.90),
                sway_amp: 0.55 + hash2d(ii, 31, 101) * 0.85,
                sway_freq: 0.55 + hash2d(ii, 41, 101) * 0.45,
                phase: hash2d(ii, 53, 101) * TAU,
                pulse_speed: 4.2 + hash2d(ii, 61, 101) * 4.0,
                pulse_period: 18.0 + hash2d(ii, 71, 101) * 14.0,
                pulse_phase: hash2d(ii, 83, 101) * 24.0,
                family: i % 4,
            });
        }
        strands
    }

    fn build_orbs(cols: usize, scale: f64, n_strands: usize) -> Vec<OrbSpec> {
        let mut orbs = Vec::new();

        // Plane 0: large/medium out-of-focus background halos
        let far_count = if cols >= 88 { 9 } else { 7 };
        for i in 0..far_count {
            let ii = i as i32;
            let gx = (i as f64 + 0.5) / far_count as f64;
            let gy = (i as f64 * 0.6180339887) % 1.0;
            let x_frac = (0.08 + gx * 0.84 + (hash2d(ii, 5, 202) - 0.5) * 0.06).clamp(0.07, 0.93);
            let y_frac = (0.20 + gy * 0.64).clamp(0.18, 0.86);
            orbs.push(OrbSpec {
                plane: 0,
                strand_idx: -1,
                u: y_frac,
                x_frac,
                radius: (2.6 + hash2d(ii, 9, 202) * 1.45) * scale,
                family: (i * 3 + 1) % 4,
                freq: 0.24 + hash2d(ii, 13, 202) * 0.22,
                twinkle_freq: 0.45 + hash2d(ii, 17, 202) * 0.35,
                phase: hash2d(ii, 21, 202) * TAU,
                sway_amp: 0.35,
                sway_freq: 0.42 + hash2d(ii, 29, 202) * 0.25,
                has_tail: false,
            });
        }

        // Plane 1: crisp optical lens-aperture bokeh rings
        let mid_count = if cols >= 88 { 10 } else { 8 };
        for i in 0..mid_count {
            let ii = i as i32;
            let gx = (i as f64 + 0.42) / mid_count as f64;
            let gy = (i as f64 * 0.3819660113 + 0.23) % 1.0;
            let attach = i % 2 == 0;
            let s_idx = if attach {
                ((i * 3 + 1) % n_strands) as isize
            } else {
                -1
            };
            orbs.push(OrbSpec {
                plane: 1,
                strand_idx: s_idx,
                u: if attach {
                    0.22 + gy * 0.68
                } else {
                    0.19 + gy * 0.67
                },
                x_frac: (0.08 + gx * 0.84 + (hash2d(ii, 7, 303) - 0.5) * 0.05).clamp(0.06, 0.94),
                radius: (1.95 + hash2d(ii, 15, 303) * 1.05) * scale,
                family: (i + 2) % 4,
                freq: 0.34 + hash2d(ii, 19, 303) * 0.28,
                twinkle_freq: 0.70 + hash2d(ii, 27, 303) * 0.55,
                phase: hash2d(ii, 33, 303) * TAU,
                sway_amp: 0.55 + hash2d(ii, 39, 303) * 0.35,
                sway_freq: 0.55 + hash2d(ii, 45, 303) * 0.30,
                has_tail: false,
            });
        }

        // Plane 2: bright sparkling fairy-light bulbs anchored to curtain strands
        let near_count = if cols >= 88 { 9 } else { 7 };
        for i in 0..near_count {
            let ii = i as i32;
            let s_idx = ((((i as f64 + 0.5) * n_strands as f64 / near_count as f64) as usize)
                % n_strands) as isize;
            let gy = (i as f64 * 0.6180339887 + 0.14) % 1.0;
            orbs.push(OrbSpec {
                plane: 2,
                strand_idx: s_idx,
                u: (0.24 + gy * 0.68).clamp(0.20, 0.94),
                x_frac: 0.5,
                radius: (1.35 + hash2d(ii, 12, 404) * 0.65) * scale,
                family: (i * 5 + 2) % 4,
                freq: 0.45 + hash2d(ii, 18, 404) * 0.35,
                twinkle_freq: 1.05 + hash2d(ii, 24, 404) * 0.85,
                phase: hash2d(ii, 30, 404) * TAU,
                sway_amp: 0.75,
                sway_freq: 0.65,
                has_tail: true,
            });
        }

        orbs
    }

    #[allow(clippy::too_many_arguments)]
    fn splat(
        &mut self,
        x: i32,
        y: i32,
        plane: i8,
        prio: f64,
        glyph: char,
        rgb: Rgb,
        attrs: u8,
        add_light: bool,
    ) {
        if x < 0 || y < 0 || (x as usize) >= self.cols || (y as usize) >= self.rows {
            return;
        }
        let idx = y as usize * self.cols + x as usize;
        if self.best_plane[idx] == -1 {
            self.touched.push(idx);
            self.best_plane[idx] = plane;
            self.best_prio[idx] = prio;
            self.best_glyph[idx] = glyph;
            self.best_attrs[idx] = attrs;
        } else if plane > self.best_plane[idx]
            || (plane == self.best_plane[idx] && prio > self.best_prio[idx])
        {
            self.best_plane[idx] = plane;
            self.best_prio[idx] = prio;
            self.best_glyph[idx] = glyph;
            self.best_attrs[idx] = attrs;
        }

        if add_light {
            self.acc_r[idx] += rgb.0 as i32;
            self.acc_g[idx] += rgb.1 as i32;
            self.acc_b[idx] += rgb.2 as i32;
        }
    }
}

#[inline]
fn catenary_y(
    x: i32,
    cols: i32,
    n_swags: i32,
    sag_rows: f64,
    y_base: f64,
    t: f64,
    phase_shift: f64,
) -> (f64, f64, f64) {
    let u_total = (x as f64 + 0.5) / cols as f64;
    let pos = u_total * n_swags as f64 + phase_shift;
    let swag_u = pos - pos.floor();
    let wind = (t * 0.85 + u_total * 5.2 + phase_shift * 2.0).sin() * 0.16;
    let y = y_base + sag_rows * 4.0 * swag_u * (1.0 - swag_u) + wind;
    let span_cols = (cols as f64 / n_swags as f64).max(1.0);
    let dy_dx = 4.0 * sag_rows * (1.0 - 2.0 * swag_u) / span_cols;
    (y, swag_u, dy_dx * 2.0)
}

#[inline]
fn catenary_glyph(swag_u: f64, slope_vis: f64, is_bg: bool, is_peak: bool) -> char {
    if is_peak {
        return if is_bg { '·' } else { '┬' };
    }
    if slope_vis > 0.55 {
        return '\\';
    }
    if slope_vis < -0.55 {
        return '/';
    }
    if (0.36..=0.64).contains(&swag_u) {
        return if is_bg { '-' } else { '_' };
    }
    if !is_bg {
        '~'
    } else {
        '-'
    }
}

#[inline]
fn quantize_rgb(r: i32, g: i32, b: i32) -> Rgb {
    (
        255.min((r + 4) & !7) as u8,
        255.min((g + 4) & !7) as u8,
        255.min((b + 4) & !7) as u8,
    )
}

struct FairyBokehAnim {
    wire_rgb: Rgb,
    wire_dim: Rgb,
    wire_bg: Rgb,
    luts: [Vec<Rgb>; 4],
    cache: Option<SceneCache>,
}

impl Animation for FairyBokehAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        let cols_u = surf.cols;
        let rows_u = surf.rows;
        let sc = match &mut self.cache {
            Some(c) if c.cols == cols_u && c.rows == rows_u => c,
            _ => self.cache.insert(SceneCache::new(cols_u, rows_u)),
        };
        let cols = cols_u as i32;
        let rows = rows_u as i32;
        let lut_max = (LUT_SIZE - 1) as f64;
        let n_swags = sc.n_swags;
        let sag_rows = sc.sag_rows;

        // 1. Draped ASCII catenary wires across the upper canopy
        let peak_step = 0.5 * n_swags as f64 / 1.max(cols) as f64;
        for x in 0..cols {
            let (y_bg, su_bg, sl_bg) = catenary_y(x, cols, n_swags, sag_rows * 1.15, 0.85, t, 0.5);
            let iy_bg = y_bg.round() as i32;
            if 0 <= iy_bg && iy_bg < rows {
                let is_peak_bg = su_bg < peak_step || su_bg > 1.0 - peak_step;
                let g_bg = if x % 5 == 0 && !is_peak_bg {
                    ':'
                } else {
                    catenary_glyph(su_bg, sl_bg, true, is_peak_bg)
                };
                sc.splat(x, iy_bg, 0, 0.08, g_bg, self.wire_bg, 2, true);
            }

            let (y_fg, su_fg, sl_fg) = catenary_y(x, cols, n_swags, sag_rows, 0.25, t, 0.0);
            let iy_fg = y_fg.round() as i32;
            if 0 <= iy_fg && iy_fg < rows {
                let is_peak_fg = su_fg < peak_step || su_fg > 1.0 - peak_step;
                let g_fg = catenary_glyph(su_fg, sl_fg, false, is_peak_fg);
                let fg_wire = if is_peak_fg {
                    self.wire_rgb
                } else {
                    self.wire_dim
                };
                sc.splat(
                    x,
                    iy_fg,
                    2,
                    0.34,
                    g_fg,
                    fg_wire,
                    if is_peak_fg { 0 } else { 2 },
                    true,
                );
            }
        }

        // 2. Vertical Matrix-style hanging fairy-light curtain strands
        let n_strands = sc.strands.len();
        sc.strand_top.clear();
        for s_idx in 0..n_strands {
            let (
                x_frac,
                y_end_frac,
                sway_amp,
                sway_freq,
                phase,
                pulse_speed,
                pulse_period,
                pulse_phase,
                family,
            ) = {
                let st = &sc.strands[s_idx];
                (
                    st.x_frac,
                    st.y_end_frac,
                    st.sway_amp,
                    st.sway_freq,
                    st.phase,
                    st.pulse_speed,
                    st.pulse_period,
                    st.pulse_phase,
                    st.family,
                )
            };

            let anchor_x = x_frac * (cols - 1) as f64;
            // min>max safe even when cols == 0 (theme-2 clamp).
            let ax_int = anchor_x.round().min((cols - 1) as f64).max(0.0) as i32;
            let (y_wire, _, _) = catenary_y(ax_int, cols, n_swags, sag_rows, 0.25, t, 0.0);
            let y_start = y_wire.round() as i32 + 1;
            let y_end = (rows - 1).min((y_end_frac * rows as f64).round() as i32);
            let span = ((y_end - y_start) as f64).max(1.0);
            sc.strand_top.push((anchor_x, y_start as f64, y_end as f64));

            let lut = &self.luts[family];
            let pulse_pos = (t * pulse_speed + pulse_phase).rem_euclid(pulse_period) - 2.0;

            for y in y_start..=y_end {
                let frac = (y - y_start) as f64 / span;
                let sway = (t * sway_freq + phase - frac * 1.35).sin() * sway_amp * frac.powf(1.15);
                let x = (anchor_x + sway).round() as i32;
                let dist_pulse = pulse_pos - (y - y_start) as f64;

                if (0.0..1.1).contains(&dist_pulse) {
                    let head_glyph = if (math::tick(t, 6.0).wrapping_add(s_idx as i32) & 1) == 0 {
                        '✧'
                    } else {
                        '✦'
                    };
                    sc.splat(x, y, 1, 0.44, head_glyph, lut[LUT_SIZE - 5], 1, true);
                } else if (1.1..5.0).contains(&dist_pulse) {
                    let decay = 1.0 - (dist_pulse - 1.1) / 3.9;
                    let q_idx = (decay.clamp(0.0, 1.0) * (lut_max * 0.65)) as usize;
                    let tail_glyph = if decay > 0.55 {
                        ':'
                    } else if decay > 0.25 {
                        '·'
                    } else {
                        '.'
                    };
                    sc.splat(
                        x,
                        y,
                        1,
                        0.30 + decay * 0.1,
                        tail_glyph,
                        scale_rgb(lut[q_idx], 0.72),
                        2,
                        true,
                    );
                } else if (y + s_idx as i32).rem_euclid(2) == 0 || frac < 0.18 {
                    let fil_glyph = if (y - y_start) < 2 {
                        '|'
                    } else if y.rem_euclid(3) != 0 {
                        ':'
                    } else {
                        '·'
                    };
                    sc.splat(x, y, 1, 0.14, fil_glyph, self.wire_dim, 2, true);
                }
            }
        }

        // 3. Three parallax depth planes of circular optical bokeh discs
        let n_orbs = sc.orbs.len();
        for o_idx in 0..n_orbs {
            let (
                plane,
                strand_idx,
                orb_u,
                x_frac,
                radius,
                family,
                freq,
                twinkle_freq,
                phase,
                sway_amp,
                sway_freq,
                has_tail,
            ) = {
                let orb = &sc.orbs[o_idx];
                (
                    orb.plane,
                    orb.strand_idx,
                    orb.u,
                    orb.x_frac,
                    orb.radius,
                    orb.family,
                    orb.freq,
                    orb.twinkle_freq,
                    orb.phase,
                    orb.sway_amp,
                    orb.sway_freq,
                    orb.has_tail,
                )
            };

            let (cx, cy) = if strand_idx >= 0 {
                let s_idx = strand_idx as usize;
                let (ax, y0, y1) = sc.strand_top[s_idx];
                let span = (y1 - y0).max(1.0);
                let cy = y0 + orb_u * span;
                let st = &sc.strands[s_idx];
                let sway = (t * st.sway_freq + st.phase - orb_u * 1.35).sin()
                    * st.sway_amp
                    * orb_u.powf(1.15);
                (ax + sway, cy)
            } else {
                let cx = x_frac * (cols - 1) as f64 + (t * sway_freq + phase).sin() * sway_amp;
                let cy = orb_u * (rows - 1) as f64 + (t * sway_freq * 0.7 + phase).cos() * 0.22;
                (cx, cy)
            };

            let breath = 0.5 + 0.5 * (t * freq + phase).sin();
            let twinkle = 0.5 + 0.5 * (t * twinkle_freq + phase * 1.7).sin();
            let energy_raw = 0.38 + 0.44 * breath + 0.18 * (twinkle * twinkle);
            let energy = (energy_raw * TWINKLE_STEPS as f64).round() / TWINKLE_STEPS as f64;

            let r_eff = radius * (0.94 + 0.08 * breath);
            let inv_r = 1.0 / r_eff.max(0.5);
            let rx = (r_eff * 2.0).ceil() as i32 + 1;
            let ry = r_eff.ceil() as i32 + 1;
            let cx_i = cx.round() as i32;
            let cy_i = cy.round() as i32;
            let x_min = 0.max(cx_i - rx);
            let x_max = (cols - 1).min(cx_i + rx);
            let y_min = 0.max(cy_i - ry);
            let y_max = (rows - 1).min(cy_i + ry);

            let lut = &self.luts[family];

            if plane == 0 {
                // Far plane: soft dim ░ and · halos breathing slowly
                let base_idx = ((0.28 + energy * 0.40).clamp(0.0, 1.0) * lut_max) as usize;
                let halo_rgb = scale_rgb(lut[base_idx], 0.44);
                let inner_rgb = scale_rgb(lut[base_idx.saturating_sub(6)], 0.30);
                for y in y_min..=y_max {
                    let dy = y as f64 - cy;
                    let b_row = &BAYER4[(y & 3) as usize];
                    for x in x_min..=x_max {
                        let dx = (x as f64 - cx) * 0.5;
                        let nr = dx.hypot(dy) * inv_r;
                        if nr > 1.06 {
                            continue;
                        }
                        let b_off = b_row[(x & 3) as usize];
                        let ring_density =
                            smoothstep(1.06, 0.65, nr) * (0.36 + 0.42 * smoothstep(0.15, 0.78, nr));
                        let dithered = ring_density + b_off * 0.34;
                        if dithered > 0.38 {
                            let glyph = if dithered > 0.55 { SHADE_SOFT } else { '·' };
                            let rgb = if nr > 0.55 { halo_rgb } else { inner_rgb };
                            sc.splat(x, y, 0, 0.25 + energy * 0.25, glyph, rgb, 2, true);
                        }
                    }
                }
            } else if plane == 1 {
                // Mid plane: crisp circular optical lens-aperture bokeh rings
                let rim_idx = ((0.45 + energy * 0.44).clamp(0.0, 1.0) * lut_max) as usize;
                let rim_rgb = scale_rgb(lut[rim_idx], 0.76);
                let feather_rgb = scale_rgb(lut[rim_idx.saturating_sub(10)], 0.46);
                let core_rgb = scale_rgb(lut[rim_idx.saturating_sub(16)], 0.24);
                for y in y_min..=y_max {
                    let dy = y as f64 - cy;
                    let b_row = &BAYER4[(y & 3) as usize];
                    for x in x_min..=x_max {
                        let dx = (x as f64 - cx) * 0.5;
                        let nr = dx.hypot(dy) * inv_r;
                        if nr > 1.04 {
                            continue;
                        }
                        if nr >= 0.66 {
                            let ring_val = 1.0 - (nr - 0.86).abs() / 0.22;
                            if ring_val + b_row[(x & 3) as usize] * 0.28 < 0.22 {
                                continue;
                            }
                            let adx = dx.abs();
                            let ady = dy.abs();
                            let glyph = if nr >= 0.90 && adx > ady * 1.35 {
                                if dx < 0.0 {
                                    '('
                                } else {
                                    ')'
                                }
                            } else if nr >= 0.92 && adx < 0.70 && dy != 0.0 {
                                if energy > 0.62 {
                                    '~'
                                } else {
                                    '─'
                                }
                            } else if ring_val > 0.68 {
                                if energy > 0.56 {
                                    SHADE_MID
                                } else {
                                    '○'
                                }
                            } else if ring_val > 0.42 {
                                if (x + y).rem_euclid(3) == 0 {
                                    '◦'
                                } else {
                                    SHADE_SOFT
                                }
                            } else {
                                SHADE_SOFT
                            };
                            let attrs = if ring_val > 0.52 && energy > 0.52 {
                                0
                            } else {
                                2
                            };
                            let rgb = if attrs == 0 { rim_rgb } else { feather_rgb };
                            sc.splat(x, y, 1, 0.62 + ring_val * 0.28, glyph, rgb, attrs, true);
                        } else if b_row[(x & 3) as usize] > 0.26 && energy > 0.55 {
                            let glyph = if nr < 0.35 { '·' } else { SHADE_SOFT };
                            sc.splat(x, y, 1, 0.48, glyph, core_rgb, 2, true);
                        }
                    }
                }
            } else {
                // Near plane: bright bold sparkling bulbs + vertical Matrix light-trail tails
                let core_idx = ((0.70 + energy * 0.30).clamp(0.0, 1.0) * lut_max) as usize;
                let mid_idx = core_idx.saturating_sub(10);
                let outer_idx = core_idx.saturating_sub(20);
                let core_rgb = lut[core_idx];
                let corona_rgb = scale_rgb(lut[mid_idx], 0.85);
                let halo_rgb = scale_rgb(lut[outer_idx], 0.52);

                let shimmer_tick =
                    ((t.rem_euclid(anim_core::TICK_PERIOD) * 4.5) + (o_idx * 3) as f64) as i32;
                let peak_twinkle = twinkle > 0.72 && breath > 0.52;

                for y in y_min..=y_max {
                    let dy = y as f64 - cy;
                    let b_row = &BAYER4[(y & 3) as usize];
                    for x in x_min..=x_max {
                        let dx = (x as f64 - cx) * 0.5;
                        let nr = dx.hypot(dy) * inv_r;
                        if nr > 1.15 {
                            continue;
                        }
                        if nr <= 0.38 {
                            let glyph = if peak_twinkle {
                                if (shimmer_tick & 1) == 0 {
                                    SPARKLE_GLYPHS[5]
                                } else {
                                    SPARKLE_GLYPHS[4]
                                }
                            } else {
                                NEAR_CORES[shimmer_tick
                                    .wrapping_add(x)
                                    .wrapping_add(y)
                                    .rem_euclid(NEAR_CORES.len() as i32)
                                    as usize]
                            };
                            sc.splat(x, y, 2, 0.96, glyph, core_rgb, 1, true);
                        } else if nr <= 0.74 {
                            let glyph = if dx.abs() < 0.28 || dy.abs() < 0.45 {
                                if peak_twinkle {
                                    '+'
                                } else {
                                    SHADE_DENSE
                                }
                            } else if nr > 0.55 {
                                SHADE_MID
                            } else {
                                SHADE_DENSE
                            };
                            let attrs = if peak_twinkle && nr < 0.56 { 1 } else { 0 };
                            sc.splat(x, y, 2, 0.78, glyph, corona_rgb, attrs, true);
                        } else {
                            if (1.15 - nr) + b_row[(x & 3) as usize] * 0.30 < 0.16 {
                                continue;
                            }
                            let adx = dx.abs();
                            let ady = dy.abs();
                            let glyph = if adx > ady * 1.45 && nr > 0.92 {
                                if dx < 0.0 {
                                    '('
                                } else {
                                    ')'
                                }
                            } else if nr < 0.98 {
                                SHADE_SOFT
                            } else {
                                '·'
                            };
                            sc.splat(x, y, 2, 0.56, glyph, halo_rgb, 2, true);
                        }
                    }
                }

                // Diffraction cross-rays on twinkle peaks outside the bulb corona
                if peak_twinkle {
                    let ray_rgb = scale_rgb(core_rgb, 0.78);
                    let ray_dx = 2.max(rx);
                    let ray_dy = 1.max(ry);
                    sc.splat(cx_i - ray_dx, cy_i, 2, 0.50, '-', ray_rgb, 0, false);
                    sc.splat(cx_i + ray_dx, cy_i, 2, 0.50, '-', ray_rgb, 0, false);
                    sc.splat(cx_i, cy_i - ray_dy, 2, 0.50, '|', ray_rgb, 0, false);
                }

                // Subtle vertical Matrix light-trail tail below near-plane bulbs
                if has_tail {
                    let tail_len = if energy > 0.68 { 3 } else { 2 };
                    for dy_t in 1..=tail_len {
                        let ty = cy_i + ry + dy_t - 1;
                        if ty >= rows {
                            break;
                        }
                        let fade = 1.0 - (dy_t - 1) as f64 / 1.max(tail_len) as f64;
                        let t_glyph = if fade > 0.6 {
                            ':'
                        } else if fade > 0.3 {
                            '·'
                        } else {
                            '.'
                        };
                        let t_rgb = scale_rgb(lut[mid_idx], 0.48 * fade);
                        sc.splat(cx_i, ty, 2, 0.42, t_glyph, t_rgb, 2, false);
                    }
                }
            }
        }

        // 4. Flush active cells onto transparent native terminal background and reset scratch state
        surf.clear_back(None);
        for &idx in &sc.touched {
            let glyph = sc.best_glyph[idx];
            if glyph != ' ' {
                let fg = quantize_rgb(sc.acc_r[idx], sc.acc_g[idx], sc.acc_b[idx]);
                surf.set_glyph(
                    (idx % cols_u) as i32,
                    (idx / cols_u) as i32,
                    glyph,
                    Some(fg),
                    sc.best_attrs[idx],
                );
            }
            sc.best_plane[idx] = -1;
            sc.acc_r[idx] = 0;
            sc.acc_g[idx] = 0;
            sc.acc_b[idx] = 0;
        }
        sc.touched.clear();
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    let spec = palette_spec(palette);
    let wire_rgb = spec.wire;
    let wire_dim = scale_rgb(wire_rgb, 0.72);
    let wire_bg = scale_rgb(wire_rgb, 0.45);
    let luts = [
        build_oklab_lut(&spec.families[0], LUT_SIZE),
        build_oklab_lut(&spec.families[1], LUT_SIZE),
        build_oklab_lut(&spec.families[2], LUT_SIZE),
        build_oklab_lut(&spec.families[3], LUT_SIZE),
    ];

    Ok(Box::new(FairyBokehAnim {
        wire_rgb,
        wire_dim,
        wire_bg,
        luts,
        cache: None,
    }))
}
