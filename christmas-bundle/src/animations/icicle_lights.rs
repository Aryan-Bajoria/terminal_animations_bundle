use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, math, smoothstep, value_noise2d, AirflowOpts, AnimError,
    Animation, AnimationMeta, Rgb, Surface, SPARKLE_GLYPHS,
};

pub const META: AnimationMeta = AnimationMeta {
    slug: "icicles",
    title: "Cascading Icicle Lights",
    description: "Snow-capped winter eaves with tapered ANSI icicles, golden-ratio cascading Matrix LED pulses, and luminous falling ice droplets.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "christmas",
    palettes: &["glacial", "aurora", "candlelight"],
    palette_swatches: &[
        [(48, 190, 240), (146, 246, 255), (236, 248, 255)],
        [(84, 58, 176), (38, 194, 158), (140, 250, 190)],
        [(224, 128, 36), (252, 210, 112), (218, 224, 242)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const PHI_INV: f64 = 0.6180339887498949;
/// Droplet gravity in rows/s^2.
const GRAVITY: f64 = 8.5;
/// Longest droplet wake (`3.0 + 2.4`) in rows.
const MAX_DROP_TRAIL: f64 = 5.4;
/// Sanity cap on tracked pulse cycle ages per icicle (M12).
const MAX_AGES: usize = 64;

const MATRIX_ICE_GLYPHS: [char; 8] = ['▓', '▒', '┃', '│', '╎', '+', '*', ':'];
const TAIL_GLYPHS: [char; 5] = ['▒', '░', '│', '╎', ':'];

struct PaletteSpec {
    dormant: &'static [Rgb],
    pulse: &'static [Rgb],
    snow: &'static [Rgb],
    eave: &'static [Rgb],
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "aurora" => PaletteSpec {
            dormant: &[
                (24, 62, 82),
                (42, 124, 140),
                (98, 194, 190),
                (192, 242, 236),
            ],
            pulse: &[
                (84, 58, 176),
                (38, 194, 158),
                (140, 250, 190),
                (242, 255, 246),
            ],
            snow: &[
                (52, 66, 102),
                (88, 136, 156),
                (164, 220, 218),
                (232, 250, 246),
            ],
            eave: &[(34, 44, 72), (62, 86, 118)],
        },
        "candlelight" => PaletteSpec {
            dormant: &[
                (46, 48, 78),
                (88, 98, 138),
                (148, 160, 196),
                (218, 224, 242),
            ],
            pulse: &[
                (122, 48, 20),
                (224, 128, 36),
                (252, 210, 112),
                (255, 250, 228),
            ],
            snow: &[
                (62, 60, 82),
                (118, 112, 134),
                (190, 182, 194),
                (244, 238, 230),
            ],
            eave: &[(46, 38, 52), (86, 70, 84)],
        },
        _ => PaletteSpec {
            dormant: &[
                (26, 56, 98),
                (52, 116, 174),
                (116, 188, 232),
                (206, 238, 255),
            ],
            pulse: &[
                (32, 92, 166),
                (48, 190, 240),
                (146, 246, 255),
                (246, 253, 255),
            ],
            snow: &[
                (54, 76, 112),
                (104, 146, 188),
                (176, 214, 242),
                (236, 248, 255),
            ],
            eave: &[(32, 42, 68), (64, 84, 122)],
        },
    }
}

struct Icicle {
    center_x: i32,
    base_width: i32,
    root_y: i32,
    length: i32,
    tip_y: i32,
    period: f64,
    phase_offset: f64,
    pulse_speed: f64,
    trail_len: f64,
    drop_v0: f64,
    /// Number of pulse cycle ages that can still be visible at once (M12):
    /// `ceil(window / period) + 1`, where the window covers the pulse cascade,
    /// tip flare and the droplet fall to the bottom edge.
    n_ages: usize,
    rows_cols: Vec<Vec<i32>>,
    root_span: (i32, i32),
}

struct Layout {
    cols: usize,
    rows: usize,
    eave_rows: i32,
    icicles: Vec<Icicle>,
    root_lookup: Vec<Option<usize>>,
    stars: Vec<(i32, i32, f64)>,
    /// Per-column eave terms `(ridge, fine, drift)`; they depend only on x (L1).
    eave_cols: Vec<(f64, f64, f64)>,
}

fn clamp_x(x: i32, cols: i32) -> i32 {
    if x < 1 {
        1
    } else if x >= cols - 1 {
        (cols - 2).max(1)
    } else {
        x
    }
}

/// Compute per-row column spans tapering from base_width down to 1 at the tip.
fn build_icicle_rows(
    center_x: i32,
    base_width: i32,
    length: i32,
    cols: i32,
    seed: i32,
) -> Vec<Vec<i32>> {
    let mut rows_cols = Vec::with_capacity(length as usize);
    let skew = if hash2d(seed, 5, 19) < 0.5 { -1 } else { 0 };
    let denom = (length - 1).max(1) as f64;

    for i in 0..length {
        let rel = i as f64 / denom;
        let span: Vec<i32> = if base_width >= 3 {
            if rel < 0.28 {
                vec![center_x - 1, center_x, center_x + 1]
            } else if rel < 0.68 {
                if skew < 0 {
                    vec![center_x - 1, center_x]
                } else {
                    vec![center_x, center_x + 1]
                }
            } else {
                vec![center_x]
            }
        } else if base_width == 2 {
            if rel < 0.46 {
                if skew == 0 {
                    vec![center_x, center_x + 1]
                } else {
                    vec![center_x - 1, center_x]
                }
            } else {
                vec![center_x]
            }
        } else {
            vec![center_x]
        };

        let mut clamped: Vec<i32> = span
            .into_iter()
            .filter(|&x| x >= 1 && x < cols - 1)
            .collect();
        if clamped.is_empty() {
            clamped.push(clamp_x(center_x, cols));
        }
        rows_cols.push(clamped);
    }

    rows_cols
}

fn build_layout(cols_u: usize, rows_u: usize) -> Layout {
    let cols = cols_u as i32;
    let rows = rows_u as i32;
    let eave_rows = if rows < 14 { 2 } else { 3 };
    let root_y = eave_rows;
    let max_icicle_len = (rows - root_y - 3).max(3);
    let min_icicle_len = 3.max(max_icicle_len.min((rows as f64 * 0.30).round() as i32));
    let upper_icicle_len =
        min_icicle_len.max(max_icicle_len.min((rows as f64 * 0.65).round() as i32));

    let usable_w = (cols - 4).max(8);
    let target_count = ((usable_w as f64 / 4.6) as i32).clamp(6, 24);
    let step = usable_w as f64 / target_count.max(1) as f64;

    let mut icicles: Vec<Icicle> = Vec::new();
    let mut root_lookup: Vec<Option<usize>> = vec![None; cols_u];
    let mut last_right: i32 = -2;

    for idx in 0..target_count {
        let slot_center = 2.0 + (idx as f64 + 0.5) * step;
        let jitter = (hash2d(idx, 13, 29) - 0.5) * (step * 0.45).min(1.8);
        let mut cx = (slot_center + jitter).round() as i32;
        cx = cx.clamp(2, (cols - 3).max(2));

        let curtain = 0.5 + 0.5 * (idx as f64 * 1.15 + 0.6).sin();
        let len_mix = (curtain * 0.55 + hash2d(idx, 23, 37) * 0.45).clamp(0.0, 1.0);
        let mut length = (min_icicle_len as f64
            + len_mix * (upper_icicle_len - min_icicle_len) as f64)
            .round() as i32;
        length = length.clamp(3, max_icicle_len);

        let mut base_width = if length >= (rows as f64 * 0.48) as i32 && cols >= 50 {
            3
        } else if length >= (rows as f64 * 0.36) as i32 {
            2
        } else {
            1
        };

        let left_reach = if base_width >= 3 || (base_width == 2 && hash2d(idx, 5, 19) < 0.5) {
            1
        } else {
            0
        };
        let right_reach = if base_width >= 3 || (base_width == 2 && left_reach == 0) {
            1
        } else {
            0
        };

        if cx - left_reach <= last_right + 1 {
            let shift = (last_right + 2 + left_reach) - cx;
            cx += shift;
            if cx + right_reach >= cols - 1 {
                if base_width > 1 {
                    base_width = 1;
                    cx = (cols - 2).min(last_right + 2);
                }
                // Fallback could not make room: skip rather than overlap the
                // previous icicle or run off the right edge (L23).
                if cx >= cols - 1 || cx <= last_right + 1 {
                    continue;
                }
            }
        }

        let rows_cols = build_icicle_rows(cx, base_width, length, cols, idx);
        let top_span = &rows_cols[0];
        let min_top = *top_span.iter().min().unwrap_or(&cx);
        let max_top = *top_span.iter().max().unwrap_or(&cx);
        last_right = max_top;

        let ic_index = icicles.len();
        for &rx in top_span {
            if let Some(slot) = usize::try_from(rx)
                .ok()
                .and_then(|i| root_lookup.get_mut(i))
            {
                *slot = Some(ic_index);
            }
        }

        let period = 2.8 + hash2d(idx, 41, 53) * 1.6;
        let phase_frac = (idx as f64 * PHI_INV + hash2d(idx, 61, 71) * 0.14).rem_euclid(1.0);
        let phase_offset = phase_frac * period;
        let pulse_speed = 11.5 + hash2d(idx, 83, 97) * 5.8;
        let trail_len = 4.6 + length as f64 * 0.36;
        let drop_v0 = pulse_speed * 0.48;
        let tip_y = root_y + length - 1;

        // M12: how long a single pulse cycle can stay visible.
        let cascade_dur = length as f64 / pulse_speed;
        let pulse_window = cascade_dur + trail_len / pulse_speed;
        let fall_dist = (rows as f64 + MAX_DROP_TRAIL - tip_y as f64 - 0.65).max(0.0);
        let fall_time =
            (-drop_v0 + (drop_v0 * drop_v0 + 2.0 * GRAVITY * fall_dist).sqrt()) / GRAVITY;
        let window = pulse_window
            .max(cascade_dur + 0.28)
            .max(cascade_dur + fall_time);
        let n_ages = ((window / period).ceil() as usize + 1).clamp(2, MAX_AGES);

        icicles.push(Icicle {
            center_x: cx,
            base_width,
            root_y,
            length,
            tip_y,
            period,
            phase_offset,
            pulse_speed,
            trail_len,
            drop_v0,
            n_ages,
            rows_cols,
            root_span: (min_top, max_top),
        });
    }

    let mut stars: Vec<(i32, i32, f64)> = Vec::new();
    let star_target = ((cols_u * rows_u) / 170).clamp(8, 24);
    for s in 0..(star_target as i32 * 3) {
        if stars.len() >= star_target {
            break;
        }
        let sx = (hash2d(s, 7, 307) * (cols - 4).max(1) as f64) as i32 + 2;
        let sy = (hash2d(s, 19, 307) * (rows - root_y - 3).max(1) as f64) as i32 + root_y + 1;
        if icicles
            .iter()
            .any(|ic| ic.root_span.0 <= sx && sx <= ic.root_span.1)
        {
            continue;
        }
        stars.push((sx, sy, hash2d(s, 31, 307) * std::f64::consts::TAU));
    }

    let eave_cols = (0..cols)
        .map(|x| {
            let ridge = value_noise2d(x as f64 * 0.14, 1.3, 41);
            let fine = value_noise2d(x as f64 * 0.42, 3.7, 73);
            let drift = 0.5 + 0.5 * (x as f64 * 0.17 + ridge * 2.6).sin();
            (ridge, fine, drift)
        })
        .collect();

    Layout {
        cols: cols_u,
        rows: rows_u,
        eave_rows,
        icicles,
        root_lookup,
        stars,
        eave_cols,
    }
}

struct IcicleLights {
    dormant_lut: Vec<Rgb>,
    pulse_lut: Vec<Rgb>,
    head_fg: Rgb,
    snow_hi_fg: Rgb,
    snow_mid_fg: Rgb,
    snow_dim_fg: Rgb,
    eave_dim_fg: Rgb,
    eave_collar_fg: Rgb,
    star_dim_fg: Rgb,
    star_mid_fg: Rgb,
    cached_layout: Option<Layout>,
}

impl IcicleLights {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        let dormant_lut = build_oklab_lut(spec.dormant, 64);
        let pulse_lut = build_oklab_lut(spec.pulse, 64);
        let snow_lut = build_oklab_lut(spec.snow, 48);
        let eave_lut = build_oklab_lut(spec.eave, 16);

        let d_max = dormant_lut.len() - 1;
        let p_max = pulse_lut.len() - 1;
        let s_max = snow_lut.len() - 1;

        let head_fg = pulse_lut[p_max];
        let snow_hi_fg = snow_lut[s_max];
        let snow_mid_fg = snow_lut[(s_max as f64 * 0.62) as usize];
        let snow_dim_fg = snow_lut[(s_max as f64 * 0.28) as usize];
        let eave_dim_fg = eave_lut[5];
        let eave_collar_fg = dormant_lut[(d_max as f64 * 0.68) as usize];
        let star_dim_fg = dormant_lut[(d_max as f64 * 0.25) as usize];
        let star_mid_fg = dormant_lut[(d_max as f64 * 0.55) as usize];

        Self {
            dormant_lut,
            pulse_lut,
            head_fg,
            snow_hi_fg,
            snow_mid_fg,
            snow_dim_fg,
            eave_dim_fg,
            eave_collar_fg,
            star_dim_fg,
            star_mid_fg,
            cached_layout: None,
        }
    }
}

impl Animation for IcicleLights {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        let cols_u = surf.cols;
        let rows_u = surf.rows;

        let layout = match &self.cached_layout {
            Some(l) if l.cols == cols_u && l.rows == rows_u => l,
            _ => self.cached_layout.insert(build_layout(cols_u, rows_u)),
        };
        let cols = cols_u as i32;
        let rows = rows_u as i32;
        let eave_rows = layout.eave_rows;
        let tick = math::tick(t, 10.0);
        let slow_tick = math::tick(t, 2.5);

        let d_max = self.dormant_lut.len() - 1;
        let p_max = self.pulse_lut.len() - 1;

        // Layer 1: Quiet twinkling winter sky motes in open negative space
        for &(sx, sy, phase) in &layout.stars {
            let twinkle = 0.5 + 0.5 * (t * 1.4 + phase).sin();
            if twinkle > 0.84 {
                surf.set_glyph(sx, sy, '·', Some(self.star_mid_fg), 2);
            } else if twinkle > 0.35 {
                surf.set_glyph(sx, sy, '.', Some(self.star_dim_fg), 2);
            }
        }

        // Layer 2: Snow-capped dark roof eave cornice along top rows (zero half-block ▀)
        let fascia_y = eave_rows - 1;
        for (x, &(ridge, fine, drift)) in (0..cols).zip(layout.eave_cols.iter()) {
            // Top snow crest row (y = 0)
            let crest = (ridge * 0.58 + drift * 0.30 + fine * 0.12).clamp(0.0, 1.0);
            if crest > 0.74 {
                let glint = hash2d(x, slow_tick, 88) > 0.968;
                let ch = if glint {
                    '✦'
                } else if crest > 0.86 {
                    '▓'
                } else {
                    '▒'
                };
                surf.set_glyph(
                    x,
                    0,
                    ch,
                    Some(self.snow_hi_fg),
                    if glint || crest > 0.86 { 1 } else { 0 },
                );
            } else if crest > 0.50 {
                let ch = if crest > 0.62 { '▒' } else { '▄' };
                surf.set_glyph(x, 0, ch, Some(self.snow_mid_fg), 0);
            } else if crest > 0.28 {
                let ch = if crest > 0.40 {
                    '░'
                } else if fine > 0.5 {
                    '~'
                } else {
                    '_'
                };
                surf.set_glyph(x, 0, ch, Some(self.snow_dim_fg), 2);
            }

            // Heavy snowpack ledge (y = 1 when eave_rows >= 3)
            if eave_rows >= 3 {
                let pack = (0.40 + ridge * 0.44 + fine * 0.16).clamp(0.0, 1.0);
                if pack > 0.74 {
                    let ch = if pack > 0.88 { '█' } else { '▓' };
                    surf.set_glyph(
                        x,
                        1,
                        ch,
                        Some(self.snow_hi_fg),
                        if pack > 0.86 { 1 } else { 0 },
                    );
                } else if pack > 0.46 {
                    let ch = if pack > 0.62 { '▓' } else { '▒' };
                    surf.set_glyph(x, 1, ch, Some(self.snow_mid_fg), 0);
                } else {
                    let ch = if pack > 0.34 { '▄' } else { '░' };
                    surf.set_glyph(x, 1, ch, Some(self.snow_dim_fg), 2);
                }
            }

            // Dark timber/slate eave fascia with crystalline icicle root collars
            if let Some(ic_idx) = usize::try_from(x)
                .ok()
                .and_then(|i| layout.root_lookup.get(i).copied().flatten())
            {
                let ic = &layout.icicles[ic_idx];
                let ch = if x == ic.center_x {
                    if ic.base_width >= 2 {
                        '┳'
                    } else {
                        '┬'
                    }
                } else if x == ic.root_span.0 {
                    '▓'
                } else {
                    '▒'
                };
                surf.set_glyph(x, fascia_y, ch, Some(self.eave_collar_fg), 0);
            } else {
                let ch = if x % 6 == 0 {
                    '═'
                } else if ridge > 0.42 {
                    '─'
                } else {
                    '░'
                };
                surf.set_glyph(x, fascia_y, ch, Some(self.eave_dim_fg), 2);
            }
        }

        // Layer 3: Tapered hanging ANSI icicles + Matrix meteor pulses + detached droplets
        for (k_u, ic) in layout.icicles.iter().enumerate() {
            let k = k_u as i32;
            let phase_t = t + ic.phase_offset;
            let cycle_idx = (phase_t / ic.period).floor();
            let cascade_dur = ic.length as f64 / ic.pulse_speed;
            let active_pulse_window = cascade_dur + ic.trail_len / ic.pulse_speed;

            // M12: every cycle age that can still be visible (no allocation).
            let ages = (0..ic.n_ages).map(|j| phase_t - (cycle_idx - j as f64) * ic.period);

            // Tip detachment flare when a pulse crosses the tip
            let mut tip_flare = 0.0_f64;
            for age in ages.clone() {
                if age >= cascade_dur && age < cascade_dur + 0.28 {
                    let f = 1.0 - (age - cascade_dur) / 0.28;
                    if f > tip_flare {
                        tip_flare = f;
                    }
                }
            }

            // Render sculpted icicle body row-by-row
            for (row_off_u, span) in ic.rows_cols.iter().enumerate() {
                let row_off = row_off_u as i32;
                let y = ic.root_y + row_off;
                if y >= rows {
                    break;
                }

                // Compute max Matrix pulse energy at this row from active cycles
                let mut energy = 0.0_f64;
                let mut head_dist_min = 999.0_f64;
                for age in ages.clone() {
                    if age >= 0.0 && age <= active_pulse_window {
                        let head_y = ic.root_y as f64 + age * ic.pulse_speed;
                        let dist = head_y - y as f64;
                        if dist >= 0.0 && dist <= ic.trail_len {
                            let e = (-dist * (2.6 / ic.trail_len)).exp();
                            if e > energy {
                                energy = e;
                            }
                            if dist < head_dist_min {
                                head_dist_min = dist;
                            }
                        }
                    }
                }

                if y == ic.tip_y && tip_flare > energy {
                    energy = energy.max(tip_flare * 0.95);
                    if tip_flare > 0.45 {
                        head_dist_min = head_dist_min.min(0.35);
                    }
                }

                let row_w = span.len();
                let rel_y = row_off as f64 / (ic.length - 1).max(1) as f64;
                let shimmer =
                    0.5 + 0.5 * (row_off as f64 * 0.55 - t * 1.35 + k as f64 * 1.618).sin();

                for (col_idx, &x) in span.iter().enumerate() {
                    let is_tip = y == ic.tip_y;
                    let is_left_spec = col_idx == 0;

                    let d_norm = if is_left_spec {
                        (0.62 + 0.24 * shimmer - 0.14 * rel_y).clamp(0.0, 1.0)
                    } else if row_w == 3 && col_idx == 2 {
                        (0.16 + 0.12 * shimmer).clamp(0.0, 1.0)
                    } else {
                        (0.36 + 0.18 * shimmer - 0.10 * rel_y).clamp(0.0, 1.0)
                    };

                    let dormant_fg =
                        self.dormant_lut[((d_norm * d_max as f64) as usize).min(d_max)];

                    if energy > 0.84 || head_dist_min < 1.15 {
                        let ch = if is_tip {
                            if head_dist_min < 0.7 || tip_flare > 0.35 {
                                '✦'
                            } else {
                                '*'
                            }
                        } else if row_w == 1 {
                            if head_dist_min < 0.55 {
                                SPARKLE_GLYPHS[4
                                    + ((tick.wrapping_add(k).wrapping_add(row_off) & 1) as usize)]
                            } else {
                                '█'
                            }
                        } else if is_left_spec {
                            if tick.wrapping_add(k).wrapping_add(row_off) % 5 == 0 {
                                '✦'
                            } else {
                                '█'
                            }
                        } else if (tick.wrapping_add(x).wrapping_add(row_off) & 1) == 0 {
                            '▓'
                        } else {
                            '*'
                        };
                        surf.set_glyph(x, y, ch, Some(self.head_fg), 1);
                    } else if energy >= 0.36 {
                        let fg = self.pulse_lut
                            [((energy.clamp(0.0, 1.0) * p_max as f64) as usize).min(p_max)];
                        let ch = if is_tip {
                            if energy > 0.55 {
                                '+'
                            } else {
                                'v'
                            }
                        } else if is_left_spec {
                            if energy > 0.62 {
                                '▓'
                            } else {
                                '┃'
                            }
                        } else {
                            let mut_idx = ((hash2d(x, y, (tick / 2).wrapping_add(k))
                                * MATRIX_ICE_GLYPHS.len() as f64)
                                as usize)
                                .min(MATRIX_ICE_GLYPHS.len() - 1);
                            MATRIX_ICE_GLYPHS[mut_idx]
                        };
                        surf.set_glyph(x, y, ch, Some(fg), 0);
                    } else if energy > 0.08 {
                        let blend = smoothstep(0.08, 0.36, energy);
                        let tail_col =
                            self.pulse_lut[((energy * p_max as f64) as usize).min(p_max)];
                        let fg = lerp_rgb(dormant_fg, tail_col, blend);
                        let ch = if is_tip {
                            if energy < 0.20 {
                                'v'
                            } else {
                                '·'
                            }
                        } else if is_left_spec {
                            if energy > 0.22 {
                                '▒'
                            } else {
                                '│'
                            }
                        } else {
                            let t_idx = ((1.0 - blend) * TAIL_GLYPHS.len() as f64) as usize;
                            TAIL_GLYPHS[t_idx.min(TAIL_GLYPHS.len() - 1)]
                        };
                        surf.set_glyph(x, y, ch, Some(fg), 2);
                    } else if is_tip {
                        let ch = if shimmer > 0.35 { 'v' } else { '·' };
                        surf.set_glyph(
                            x,
                            y,
                            ch,
                            Some(dormant_fg),
                            if shimmer > 0.88 { 0 } else { 2 },
                        );
                    } else if row_w == 1 {
                        let ch = if rel_y < 0.55 {
                            '┃'
                        } else if rel_y < 0.82 {
                            '│'
                        } else {
                            '╎'
                        };
                        surf.set_glyph(
                            x,
                            y,
                            ch,
                            Some(dormant_fg),
                            if shimmer > 0.72 { 0 } else { 2 },
                        );
                    } else if is_left_spec {
                        let ch = if row_off < 2 {
                            if shimmer > 0.4 {
                                '▓'
                            } else {
                                '┃'
                            }
                        } else if shimmer < 0.78 {
                            '┃'
                        } else {
                            '▓'
                        };
                        surf.set_glyph(
                            x,
                            y,
                            ch,
                            Some(dormant_fg),
                            if shimmer > 0.94 { 1 } else { 0 },
                        );
                    } else if row_w == 3 && col_idx == 2 {
                        let ch = if row_off < 2 { '░' } else { '╎' };
                        surf.set_glyph(x, y, ch, Some(dormant_fg), 2);
                    } else {
                        let ch = if row_off < 3 {
                            '▒'
                        } else if ((row_off + k) & 1) == 0 {
                            '░'
                        } else {
                            '│'
                        };
                        surf.set_glyph(x, y, ch, Some(dormant_fg), 2);
                    }
                }
            }

            // Layer 4: Luminous Matrix-style droplets detaching from icicle tip
            let drop_x = ic
                .rows_cols
                .last()
                .and_then(|r| r.first().copied())
                .unwrap_or(ic.center_x);
            for age in ages {
                if age < cascade_dur {
                    continue;
                }
                let drop_t = age - cascade_dur;
                let drop_y =
                    ic.tip_y as f64 + 0.65 + ic.drop_v0 * drop_t + 0.5 * GRAVITY * drop_t * drop_t;
                let trail_span = 3.0 + (drop_t * 2.0).min(2.4);
                if drop_y - trail_span >= rows as f64 {
                    continue;
                }

                let fade_bottom = 1.0 - smoothstep(rows as f64 - 3.2, rows as f64 - 0.3, drop_y);
                if fade_bottom <= 0.05 {
                    continue;
                }

                let head_iy = drop_y as i32;
                if head_iy > ic.tip_y && head_iy < rows {
                    let mut d_glyph = if drop_t < 0.22 || (tick.wrapping_add(k) & 1) == 0 {
                        '✦'
                    } else {
                        '*'
                    };
                    if fade_bottom < 0.34 {
                        d_glyph = '·';
                    }
                    let d_fg = self.pulse_lut[(((0.45 + 0.55 * fade_bottom).clamp(0.0, 1.0)
                        * p_max as f64) as usize)
                        .min(p_max)];
                    surf.set_glyph(
                        drop_x,
                        head_iy,
                        d_glyph,
                        Some(if fade_bottom > 0.72 {
                            self.head_fg
                        } else {
                            d_fg
                        }),
                        if fade_bottom > 0.52 { 1 } else { 0 },
                    );
                }

                let max_wake = trail_span as i32 + 1;
                for w_off in 1..max_wake {
                    let wy = head_iy - w_off;
                    if wy <= ic.tip_y || wy >= rows {
                        continue;
                    }
                    let w_energy = (-(w_off as f64) * 0.74).exp() * fade_bottom;
                    if w_energy <= 0.11 {
                        continue;
                    }
                    let w_fg = self.pulse_lut
                        [((w_energy.clamp(0.0, 1.0) * p_max as f64) as usize).min(p_max)];
                    if w_energy > 0.44 {
                        let w_glyph = if w_off == 1 { '+' } else { '·' };
                        surf.set_glyph(drop_x, wy, w_glyph, Some(w_fg), 0);
                    } else {
                        let w_glyph = if w_energy > 0.24 { ':' } else { '.' };
                        surf.set_glyph(drop_x, wy, w_glyph, Some(w_fg), 2);
                    }
                }
            }
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(IcicleLights::new(palette)))
}
