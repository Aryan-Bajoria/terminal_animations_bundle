use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, math, smoothstep, value_noise2d, AirflowOpts, AnimError,
    Animation, AnimationMeta, Rgb, Surface, BAYER4, SHADE_BLOCKS, SPARKLE_GLYPHS,
};
use std::f64::consts::{PI, TAU};

pub const META: AnimationMeta = AnimationMeta {
    slug: "bauble",
    title: "Swinging Glass Bauble Caustics",
    description: "Trio of swinging blown-glass ornaments at staggered heights with 3D directional contours, window-pane speculars, rotating filigree belts, caustic shimmer, and falling snow.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "christmas",
    palettes: &["ruby", "emerald", "sapphire"],
    palette_swatches: &[
        [(174, 24, 56), (244, 206, 106), (255, 198, 144)],
        [(24, 154, 80), (246, 212, 112), (196, 252, 178)],
        [(36, 112, 222), (242, 218, 146), (178, 244, 255)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

struct PaletteDef {
    glass: &'static [Rgb],
    caustic: &'static [Rgb],
    gold: &'static [Rgb],
    spec: &'static [Rgb],
}

const RUBY_DEF: PaletteDef = PaletteDef {
    glass: &[(62, 12, 26), (174, 24, 56), (242, 78, 108), (255, 228, 234)],
    caustic: &[
        (118, 24, 42),
        (236, 92, 104),
        (255, 198, 144),
        (255, 248, 234),
    ],
    gold: &[
        (88, 58, 18),
        (186, 134, 42),
        (244, 206, 106),
        (255, 248, 214),
    ],
    spec: &[(212, 208, 218), (244, 242, 248), (255, 255, 255)],
};

const EMERALD_DEF: PaletteDef = PaletteDef {
    glass: &[(14, 56, 32), (24, 154, 80), (96, 238, 154), (228, 255, 238)],
    caustic: &[
        (24, 92, 58),
        (72, 218, 134),
        (196, 252, 178),
        (246, 255, 236),
    ],
    gold: &[
        (92, 64, 20),
        (192, 142, 46),
        (246, 212, 112),
        (255, 248, 218),
    ],
    spec: &[(208, 224, 214), (240, 252, 244), (255, 255, 255)],
};

const SAPPHIRE_DEF: PaletteDef = PaletteDef {
    glass: &[
        (18, 38, 96),
        (36, 112, 222),
        (112, 208, 255),
        (236, 250, 255),
    ],
    caustic: &[
        (28, 72, 148),
        (76, 190, 250),
        (178, 244, 255),
        (246, 254, 255),
    ],
    gold: &[
        (86, 70, 34),
        (184, 154, 78),
        (242, 218, 146),
        (255, 250, 228),
    ],
    spec: &[(210, 224, 244), (242, 248, 255), (255, 255, 255)],
};

fn palette_def(palette: &str) -> &'static PaletteDef {
    match palette {
        "emerald" => &EMERALD_DEF,
        "sapphire" => &SAPPHIRE_DEF,
        _ => &RUBY_DEF,
    }
}

#[inline]
fn contour_glyph(nx: f64, ny: f64) -> char {
    let ang = ny.atan2(nx);
    if (-0.40..=0.40).contains(&ang) {
        ')'
    } else if ang >= 2.74 || ang <= -2.74 {
        '('
    } else if (-2.08..=-1.06).contains(&ang) {
        '‾'
    } else if (1.06..=2.08).contains(&ang) {
        '_'
    } else if -2.74 < ang && ang < -2.08 {
        '/'
    } else if -1.06 < ang && ang < -0.40 {
        '\\'
    } else if 0.40 < ang && ang < 1.06 {
        '/'
    } else {
        '\\'
    }
}

struct DustSeed {
    sx_f: f64,
    sy_f: f64,
    speed: f64,
    tw_freq: f64,
    tw_off: f64,
    glyph_idx: usize,
}

struct SnowSeed {
    sx_f: f64,
    sy_f: f64,
    layer: u8,
    fall_spd: f64,
    sway_freq: f64,
    sway_off: f64,
    idx: usize,
}

struct BaubleParams {
    ax_frac: f64,
    cord_frac: f64,
    swing_amp: f64,
    swing_freq: f64,
    swing_phase: f64,
    spin_speed: f64,
    spin_off: f64,
    belt_style: i32,
    show_floor_pool: bool,
}

#[derive(Clone, Copy, Default)]
struct RenderedBauble {
    cx: f64,
    cy: f64,
    ax: f64,
    sin_th: f64,
    pivot_len: f64,
    radius: f64,
}

struct GlassBaubleAnim {
    glass_lut: Vec<Rgb>,
    caustic_lut: Vec<Rgb>,
    gold_lut: Vec<Rgb>,
    spec_lut: Vec<Rgb>,
    dust_seeds: Vec<DustSeed>,
    snow_seeds: Vec<SnowSeed>,
}

impl GlassBaubleAnim {
    #[allow(clippy::too_many_arguments)]
    fn draw_bauble(
        &self,
        surf: &mut Surface,
        t: f64,
        cols: i32,
        rows: i32,
        ax: f64,
        radius: f64,
        cord_frac: f64,
        swing_amp: f64,
        swing_freq: f64,
        swing_phase: f64,
        spin_speed: f64,
        spin_off: f64,
        belt_style: i32,
        show_floor_pool: bool,
    ) -> RenderedBauble {
        let g_max = (self.glass_lut.len() - 1) as f64;
        let c_max = (self.caustic_lut.len() - 1) as f64;
        let m_max = (self.gold_lut.len() - 1) as f64;
        let s_max = (self.spec_lut.len() - 1) as f64;

        let cap_h = (radius * 0.28).clamp(2.0, 3.0);
        let max_cord = (rows as f64 - 2.0 * radius - cap_h - 2.2).max(1.2);
        let cord_len = (rows as f64 * cord_frac).clamp(1.2, max_cord);
        let pivot_len = cord_len + cap_h + radius;

        // Harmonic pendulum swing + gentle axial spin
        let theta = swing_amp * (swing_freq * t + swing_phase).sin();
        let sin_th = theta.sin();
        let cos_th = theta.cos();
        let spin_phase = t * spin_speed + spin_off + 0.14 * (swing_freq * t + swing_phase).sin();

        let ay = 0.2;
        let cx = ax + pivot_len * sin_th * 2.0;
        let cy = ay + pivot_len * cos_th;

        // Local tilted basis vectors
        let ux_down = sin_th;
        let uy_down = cos_th;
        let ux_right = cos_th;
        let uy_right = -sin_th;

        // Top ceiling mount + unbroken row-by-row braided suspension cord
        let mount_x = ax.round() as i32;
        surf.set_glyph(
            mount_x - 1,
            0,
            '═',
            Some(self.gold_lut[(m_max * 0.35) as usize]),
            2,
        );
        surf.set_glyph(
            mount_x,
            0,
            '╤',
            Some(self.gold_lut[(m_max * 0.80) as usize]),
            1,
        );
        surf.set_glyph(
            mount_x + 1,
            0,
            '═',
            Some(self.gold_lut[(m_max * 0.35) as usize]),
            2,
        );

        let cap_bot_row = 3.max((cy - radius).ceil() as i32);
        let cap_top_row = cap_bot_row - 2;
        let ring_row = cap_top_row - 1;
        let tan_th = theta.tan();
        let ring_x = cx - (cy - ring_row as f64) * tan_th * 2.0;
        let ring_col = ring_x.round() as i32;

        let cord_tilt = if theta < -0.055 {
            '/'
        } else if theta > 0.055 {
            '\\'
        } else {
            '|'
        };
        let span_y = (ring_row as f64 - 0.3).max(0.5);
        for gy in 1..rows.min(ring_row) {
            let frac = (gy as f64 - 0.3) / span_y;
            let gx = (ax + (ring_x - ax) * frac).round() as i32;
            let braid = gy
                .wrapping_add(math::tick(t, 2.2))
                .wrapping_add(belt_style)
                .rem_euclid(3);
            let ch = if braid == 0 {
                ':'
            } else if braid == 1 {
                cord_tilt
            } else if theta.abs() < 0.09 {
                '¦'
            } else {
                cord_tilt
            };
            let glint = 0.5 + 0.5 * (gy as f64 * 1.35 - t * 3.2 + swing_phase).sin();
            if glint > 0.85 {
                surf.set_glyph(gx, gy, ch, Some(self.gold_lut[m_max as usize]), 1);
            } else if glint > 0.35 {
                surf.set_glyph(gx, gy, ch, Some(self.gold_lut[(m_max * 0.64) as usize]), 0);
            } else {
                surf.set_glyph(gx, gy, ch, Some(self.gold_lut[(m_max * 0.34) as usize]), 2);
            }
        }

        if 1 <= ring_row && ring_row < rows {
            surf.set_glyph(
                ring_col,
                ring_row,
                '◎',
                Some(self.gold_lut[m_max as usize]),
                1,
            );
        }

        // Tight bounding box around sphere
        let inv_r = 1.0 / radius;
        let inv_r2 = inv_r * inv_r;

        let pane_hw = (1.55 * inv_r).max(0.22);
        let pane_hh = (1.35 * inv_r).max(0.20);
        let mullion_w = (0.32 * inv_r).max(0.042);
        let win_cx = -0.40 + 0.07 * sin_th;
        let win_cy = -0.44;

        let belt_half = ((1.40 * inv_r).max(0.19)).clamp(0.19, 0.25);
        // L1: |asin(y)| <= b  <=>  |y| <= sin(b) for b in [0, pi/2], so the asin is
        // only evaluated for cells that are actually on the belt.
        let sin_belt_half = belt_half.sin();
        let caustic_cx = 0.14 + 0.17 * sin_th;
        let caustic_cy = 0.56;

        let min_x = 0.max((cx - radius * 2.0 - 2.0).floor() as i32);
        let max_x = (cols - 1).min((cx + radius * 2.0 + 2.0).ceil() as i32);
        let min_y = 1.max((cy - radius - 1.0).floor() as i32);
        let max_y = (rows - 1).min((cy + radius + 1.5).ceil() as i32);

        for y in min_y..=max_y {
            let vy = y as f64 - cy;
            let vy_up = vy - 1.0;
            let vy_dn = vy + 1.0;
            let bayer_row = &BAYER4[(y & 3) as usize];
            for x in min_x..=max_x {
                let vx = (x as f64 - cx) * 0.5;
                let lx = vx * ux_right + vy * uy_right;
                let ly = vx * ux_down + vy * uy_down;

                let nx = vx * inv_r;
                let ny = vy * inv_r;
                let r2 = nx * nx + ny * ny;
                if r2 > 1.0 {
                    continue;
                }

                let nz = (1.0 - r2).max(0.0).sqrt();

                let ndotl = (-0.52 * nx - 0.54 * ny + 0.66 * nz).clamp(0.0, 1.0);
                // L1: powf only for the belt / glass paths that use it (not rim cells).
                let fresnel = || (1.0 - nz).powf(2.2);

                // 2a. Exact 1-cell-thin directional contour rim via 4-neighbor boundary test
                let vx_l = vx - 0.5;
                let vx_r = vx + 0.5;
                let is_rim = (vx_l * vx_l + vy * vy) * inv_r2 > 1.0
                    || (vx_r * vx_r + vy * vy) * inv_r2 > 1.0
                    || (vx * vx + vy_up * vy_up) * inv_r2 > 1.0
                    || (vx * vx + vy_dn * vy_dn) * inv_r2 > 1.0;
                if is_rim {
                    let ch = contour_glyph(nx, ny);
                    let caustic_rim = smoothstep(0.15, 0.90, ny) * smoothstep(-0.2, 0.65, nx);
                    let rim_bright = (0.45 + 0.55 * ndotl + 0.42 * caustic_rim).clamp(0.0, 1.0);
                    let fg = if caustic_rim > 0.38 {
                        lerp_rgb(
                            self.glass_lut[(rim_bright * g_max) as usize],
                            self.caustic_lut[c_max as usize],
                            caustic_rim * 0.65,
                        )
                    } else {
                        self.glass_lut[(rim_bright * g_max) as usize]
                    };
                    let attrs = if ndotl > 0.28 || caustic_rim > 0.42 {
                        1
                    } else if rim_bright > 0.55 {
                        0
                    } else {
                        2
                    };
                    surf.set_glyph(x, y, ch, Some(fg), attrs);
                    continue;
                }

                // 2b. Curved window-pane specular reflection in upper-left quadrant
                let wx = (nx - win_cx) * 1.02 + 0.08 * ny;
                let wy = (ny - win_cy) * 1.08 - 0.08 * nx;
                if wx.abs() <= pane_hw && wy.abs() <= pane_hh && nz > 0.34 {
                    if wx.abs() >= mullion_w && wy.abs() >= mullion_w {
                        let edge_u = (wx.abs() / pane_hw).max(wy.abs() / pane_hh);
                        let glint_pulse = 0.5 + 0.5 * (theta * 3.0 + t * 2.2 + swing_phase).cos();
                        if wx < -pane_hw * 0.35 && wy < -pane_hh * 0.35 && glint_pulse > 0.72 {
                            let ch = if glint_pulse > 0.90 { '✦' } else { '✧' };
                            surf.set_glyph(x, y, ch, Some(self.spec_lut[s_max as usize]), 1);
                        } else if edge_u > 0.80 {
                            surf.set_glyph(
                                x,
                                y,
                                '▒',
                                Some(self.spec_lut[(s_max * 0.52) as usize]),
                                0,
                            );
                        } else if edge_u > 0.52 {
                            surf.set_glyph(
                                x,
                                y,
                                '▓',
                                Some(self.spec_lut[(s_max * 0.82) as usize]),
                                1,
                            );
                        } else {
                            surf.set_glyph(x, y, '█', Some(self.spec_lut[s_max as usize]), 1);
                        }
                        continue;
                    }
                    surf.set_glyph(x, y, '·', Some(self.glass_lut[(g_max * 0.28) as usize]), 2);
                    continue;
                }

                // 2c. Rotating equatorial ornate filigree belt
                let lnx = lx * inv_r;
                let lny = ly * inv_r;
                let lny_c = lny.clamp(-1.0, 1.0);
                let lat = if lny_c.abs() <= sin_belt_half {
                    lny_c.asin()
                } else {
                    f64::INFINITY
                };
                if lat.abs() <= belt_half {
                    let lon = lnx.atan2(nz.max(0.04)) + spin_phase;
                    let u = (lon * 3.0 / PI).rem_euclid(1.0);
                    let du = (u - 0.5).abs() * 2.0;
                    let belt_lit = (0.28 + 0.72 * ndotl + 0.18 * fresnel()).clamp(0.0, 1.0);
                    let fg = self.gold_lut[(belt_lit * m_max) as usize];

                    let (ch, attrs) = if belt_style == 1 {
                        if lat.abs() > belt_half * 0.62 {
                            (
                                if ((u * 8.0) as i32 & 1) == 0 {
                                    '='
                                } else {
                                    '-'
                                },
                                if nz > 0.50 { 0 } else { 2 },
                            )
                        } else if du < 0.26 && lat.abs() < belt_half * 0.44 {
                            ('*', if nz > 0.52 { 1 } else { 0 })
                        } else if du < 0.52 {
                            (
                                if lat.abs() < belt_half * 0.48 {
                                    '+'
                                } else {
                                    '·'
                                },
                                if nz > 0.70 && ndotl > 0.42 {
                                    1
                                } else if nz > 0.42 {
                                    0
                                } else {
                                    2
                                },
                            )
                        } else {
                            (
                                if lat.abs() < belt_half * 0.30 {
                                    '-'
                                } else {
                                    '·'
                                },
                                if nz > 0.48 { 0 } else { 2 },
                            )
                        }
                    } else if belt_style == 2 {
                        if lat.abs() > belt_half * 0.62 {
                            (
                                if ((u * 6.0) as i32 & 1) == 0 {
                                    '═'
                                } else {
                                    '─'
                                },
                                if nz > 0.52 { 0 } else { 2 },
                            )
                        } else if du < 0.24 && lat.abs() < belt_half * 0.46 {
                            ('◇', if nz > 0.54 { 1 } else { 0 })
                        } else if du < 0.48 {
                            (
                                if lat.abs() < belt_half * 0.42 {
                                    '·'
                                } else {
                                    '*'
                                },
                                if nz > 0.72 && ndotl > 0.45 {
                                    1
                                } else if nz > 0.42 {
                                    0
                                } else {
                                    2
                                },
                            )
                        } else {
                            (
                                if lat.abs() < belt_half * 0.32 {
                                    '~'
                                } else {
                                    '+'
                                },
                                if nz > 0.48 { 0 } else { 2 },
                            )
                        }
                    } else if lat.abs() > belt_half * 0.64 {
                        (
                            if ((u * 8.0) as i32 & 1) == 0 {
                                '~'
                            } else {
                                '-'
                            },
                            if nz > 0.52 { 0 } else { 2 },
                        )
                    } else if du < 0.24 && lat.abs() < belt_half * 0.46 {
                        ('◆', if nz > 0.55 { 1 } else { 0 })
                    } else if du < 0.46 {
                        (
                            if lat.abs() < belt_half * 0.48 {
                                '◇'
                            } else {
                                '*'
                            },
                            if nz > 0.72 && ndotl > 0.45 {
                                1
                            } else if nz > 0.42 {
                                0
                            } else {
                                2
                            },
                        )
                    } else {
                        (
                            if lat.abs() < belt_half * 0.32 {
                                '~'
                            } else if du > 0.82 {
                                '*'
                            } else {
                                '-'
                            },
                            if nz > 0.48 { 0 } else { 2 },
                        )
                    };
                    surf.set_glyph(x, y, ch, Some(fg), attrs);
                    continue;
                }

                // 2d. Translucent glass interior + luminous lower-arc caustic crescent
                let d_caustic = ((nx - caustic_cx) * 0.78).hypot((ny - caustic_cy) * 1.42);
                let caustic_mask = smoothstep(0.55, 0.04, d_caustic) * smoothstep(0.06, 0.44, nz);
                // L1: caustic <= caustic_mask, so the noise/ripple only matter when the
                // mask can push it over the 0.16 draw threshold.
                let caustic = if caustic_mask > 0.16 {
                    let n_wave =
                        value_noise2d(nx * 3.2 + t * 0.45 + spin_off, ny * 3.2 - t * 0.25, 11);
                    let ripple = 0.5
                        + 0.5 * (nx * 9.0 - ny * 7.0 + t * 2.6 + n_wave * 2.4 + swing_phase).sin();
                    caustic_mask * (0.58 + 0.42 * ripple)
                } else {
                    0.0
                };

                // L1: per-cell twinkle hashes only for the paths that read them.
                let twinkle = || {
                    let tw_rate = 2.0 + 3.2 * hash2d(x, y, 7);
                    let tw_phase = hash2d(x, y, 13) * TAU;
                    0.5 + 0.5 * (t * tw_rate + tw_phase).sin()
                };
                let bayer = bayer_row[(x & 3) as usize];

                if caustic > 0.16 {
                    let tw = twinkle();
                    let c_dither = (caustic + bayer * 0.18).clamp(0.0, 1.0);
                    let fg = self.caustic_lut[(c_dither * c_max) as usize];
                    let (ch, attrs) = if caustic > 0.62 && tw > 0.80 {
                        (if tw > 0.93 { '✦' } else { '✧' }, 1)
                    } else if caustic > 0.52 {
                        let ch = if tw > 0.64 {
                            '*'
                        } else {
                            SHADE_BLOCKS[3.min(2.max((c_dither * 3.9) as usize))]
                        };
                        (ch, if c_dither > 0.74 { 1 } else { 0 })
                    } else if caustic > 0.30 {
                        let ch = if tw > 0.76 {
                            if tw > 0.88 {
                                '+'
                            } else {
                                ':'
                            }
                        } else {
                            SHADE_BLOCKS[if c_dither > 0.42 { 2 } else { 1 }]
                        };
                        (ch, 0)
                    } else {
                        (if tw > 0.68 { '·' } else { '░' }, 2)
                    };
                    surf.set_glyph(x, y, ch, Some(fg), attrs);
                    continue;
                }

                // Translucent hollow interior with Fresnel glass veil & rare Matrix motes
                let refract_wave = 0.5 + 0.5 * (nx * 4.5 + ny * 3.8 - t * 1.15 + spin_off).sin();
                let glass_density = fresnel() * 0.68 + ndotl * 0.14 + 0.09 * refract_wave;
                let dithered = (glass_density + bayer * 0.20).clamp(0.0, 1.0);

                if dithered > 0.30 {
                    let idx = if dithered > 0.60 { 2 } else { 1 };
                    let fg =
                        self.glass_lut[((0.18 + dithered * 0.72).clamp(0.0, 1.0) * g_max) as usize];
                    let attrs = if dithered > 0.52 { 0 } else { 2 };
                    surf.set_glyph(x, y, SHADE_BLOCKS[idx], Some(fg), attrs);
                } else {
                    let tw = twinkle();
                    if tw > 0.93 && hash2d(x, y, 59) > 0.58 {
                        let ch = if tw > 0.98 {
                            '+'
                        } else if tw < 0.955 {
                            '·'
                        } else {
                            ':'
                        };
                        let fg = self.glass_lut[((0.45 + 0.45 * ndotl) * g_max) as usize];
                        surf.set_glyph(x, y, ch, Some(fg), 2);
                    }
                }
            }
        }

        // 2e. Sculpted metallic brass crown/cap seated cleanly over north pole
        let cap_hc = 2.max(5.min((radius * 0.44).round() as i32));
        for (row_idx, gy) in [cap_top_row, cap_top_row + 1, cap_bot_row]
            .into_iter()
            .enumerate()
        {
            if gy <= 0 || gy >= rows {
                continue;
            }
            let row_cx = (cx - (cy - gy as f64) * tan_th * 2.0).round() as i32;
            let hc = cap_hc + if row_idx == 2 && cap_hc >= 3 { 1 } else { 0 };
            for dx_col in -hc..=hc {
                let gx = row_cx + dx_col;
                let u = dx_col as f64 / 1.max(hc) as f64;
                let shade = (0.68 - 0.42 * u + 0.10 * cos_th).clamp(0.0, 1.0);
                let fg = self.gold_lut[(shade * m_max) as usize];
                let (ch, attrs) = if row_idx == 0 {
                    if dx_col == -hc {
                        ('╔', 1)
                    } else if dx_col == hc {
                        ('╗', 0)
                    } else if dx_col == 0 {
                        ('╦', 1)
                    } else {
                        ('═', if dx_col < 0 { 1 } else { 0 })
                    }
                } else if row_idx == 1 {
                    if dx_col == -hc {
                        ('█', 1)
                    } else if dx_col == hc {
                        ('║', 2)
                    } else if dx_col < -hc / 2 {
                        ('▓', 1)
                    } else if dx_col > hc / 2 {
                        ('▒', if dx_col == hc - 1 { 2 } else { 0 })
                    } else {
                        (if (dx_col & 1) == 0 { '▓' } else { '█' }, 0)
                    }
                } else if dx_col == -hc {
                    ('╚', 0)
                } else if dx_col == hc {
                    ('╝', 2)
                } else if dx_col == 0 {
                    ('╩', 0)
                } else {
                    (
                        if (dx_col & 1) != 0 { '═' } else { '▓' },
                        if dx_col <= 0 { 0 } else { 2 },
                    )
                };
                surf.set_glyph(gx, gy, ch, Some(fg), attrs);
            }
        }

        // 3. Subtle swinging caustic light pool below bauble
        if show_floor_pool {
            let floor_y = (cy + radius + 1.9).round() as i32;
            if 1 < floor_y && floor_y < rows - 1 {
                let pool_cx = cx + (0.22 * radius + 0.18 * radius * sin_th) * 2.0;
                let pool_hw = 2.2_f64.max(radius * 0.55);
                let px0 = 1.max((pool_cx - pool_hw * 2.0).floor() as i32);
                let px1 = (cols - 2).min((pool_cx + pool_hw * 2.0).ceil() as i32);
                for px in px0..=px1 {
                    let pd = ((px as f64 - pool_cx) * 0.5).abs() / pool_hw;
                    if pd > 1.0 {
                        continue;
                    }
                    let glow = (1.0 - pd * pd)
                        * (0.65 + 0.35 * (px as f64 * 0.8 - t * 2.4 + swing_phase).sin());
                    if glow < 0.24 {
                        continue;
                    }
                    let (ch, attrs) = if glow > 0.78 {
                        ('✧', 0)
                    } else if glow > 0.52 {
                        ('░', 2)
                    } else {
                        ('·', 2)
                    };
                    surf.set_glyph(
                        px,
                        floor_y,
                        ch,
                        Some(self.caustic_lut[(glow * c_max) as usize]),
                        attrs,
                    );
                }
            }
        }

        RenderedBauble {
            cx,
            cy,
            ax,
            sin_th,
            pivot_len,
            radius,
        }
    }
}

impl Animation for GlassBaubleAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        let cols = surf.cols as i32;
        let rows = surf.rows as i32;
        if cols < 20 || rows < 10 {
            return;
        }

        // L3: at most 3 baubles; a fixed array avoids a per-frame Vec.
        let mut rendered_buf = [RenderedBauble::default(); 3];
        let mut n_rendered = 0usize;
        if cols >= 66 && rows >= 16 {
            let radius = ((rows as f64 * 0.23).min(cols as f64 * 0.056)).clamp(3.8, 8.8);
            const SPECS: [BaubleParams; 3] = [
                BaubleParams {
                    ax_frac: 0.215,
                    cord_frac: 0.23,
                    swing_amp: 0.12,
                    swing_freq: 1.24,
                    swing_phase: 1.85,
                    spin_speed: -0.62,
                    spin_off: 2.1,
                    belt_style: 1,
                    show_floor_pool: false,
                },
                BaubleParams {
                    ax_frac: 0.500,
                    cord_frac: 0.08,
                    swing_amp: 0.17,
                    swing_freq: 1.65,
                    swing_phase: 0.00,
                    spin_speed: 0.78,
                    spin_off: 0.0,
                    belt_style: 0,
                    show_floor_pool: true,
                },
                BaubleParams {
                    ax_frac: 0.785,
                    cord_frac: 0.27,
                    swing_amp: 0.11,
                    swing_freq: 1.16,
                    swing_phase: 3.70,
                    spin_speed: 0.56,
                    spin_off: 4.3,
                    belt_style: 2,
                    show_floor_pool: false,
                },
            ];
            for sp in &SPECS {
                rendered_buf[n_rendered] = self.draw_bauble(
                    surf,
                    t,
                    cols,
                    rows,
                    cols as f64 * sp.ax_frac,
                    radius,
                    sp.cord_frac,
                    sp.swing_amp,
                    sp.swing_freq,
                    sp.swing_phase,
                    sp.spin_speed,
                    sp.spin_off,
                    sp.belt_style,
                    sp.show_floor_pool,
                );
                n_rendered += 1;
            }
        } else {
            let radius = ((rows as f64 * 0.30).min((cols as f64 * 0.5) * 0.34)).clamp(4.0, 11.2);
            rendered_buf[0] = self.draw_bauble(
                surf,
                t,
                cols,
                rows,
                cols as f64 * 0.5,
                radius,
                0.12,
                0.23,
                1.65,
                0.0,
                0.78,
                0.0,
                0,
                true,
            );
            n_rendered = 1;
        }
        let rendered = &rendered_buf[..n_rendered];

        let g_max = (self.glass_lut.len() - 1) as f64;
        let c_max = (self.caustic_lut.len() - 1) as f64;
        let m_max = (self.gold_lut.len() - 1) as f64;
        let s_max = (self.spec_lut.len() - 1) as f64;

        // 4. Gentle two-layer falling snow in open bg=None space behind ornaments
        let snow_far_fg = self.spec_lut[(s_max * 0.36) as usize];
        let snow_mid_fg = self.spec_lut[(s_max * 0.82) as usize];
        let snow_bright_fg = self.spec_lut[s_max as usize];
        for sn in &self.snow_seeds {
            let sway_amp = if sn.layer == 0 { 1.6 } else { 2.8 };
            let wind_drift = (if sn.layer == 0 { 0.35 } else { 0.70 }) * t;
            let mx = (sn.sx_f * cols as f64
                + wind_drift
                + (t * sn.sway_freq + sn.sway_off).sin() * sway_amp)
                .rem_euclid(cols as f64) as i32;
            let my = (sn.sy_f * rows as f64 + t * sn.fall_spd).rem_euclid(rows as f64) as i32;
            if my <= 0 || my >= rows - 1 {
                continue;
            }
            let mut blocked = false;
            for b in rendered {
                let dvx = (mx as f64 - b.cx) * 0.5;
                let dvy = my as f64 - b.cy;
                if dvx.hypot(dvy) < b.radius + 1.4 {
                    blocked = true;
                    break;
                }
                if (mx as f64 - b.ax).abs() < 3.0 + b.sin_th.abs() * b.pivot_len * 2.0
                    && my as f64 <= b.cy - b.radius + 1.0
                {
                    blocked = true;
                    break;
                }
            }
            if blocked {
                continue;
            }

            if sn.layer == 0 {
                let ch = if (sn.idx & 1) == 0 { '·' } else { '.' };
                surf.set_glyph(mx, my, ch, Some(snow_far_fg), 2);
            } else {
                let glint = 0.5 + 0.5 * (t * 2.4 + sn.sway_off).sin();
                if glint > 0.88 {
                    surf.set_glyph(mx, my, '*', Some(snow_bright_fg), 1);
                } else if (sn.idx % 3) == 0 {
                    surf.set_glyph(mx, my, '∗', Some(snow_mid_fg), 0);
                } else if (sn.idx % 3) == 1 {
                    surf.set_glyph(mx, my, '+', Some(snow_mid_fg), 0);
                } else {
                    surf.set_glyph(mx, my, '·', Some(snow_mid_fg), 0);
                }
            }
        }

        // 5. Sparse floating dust sparkles in quiet open bg=None space
        for ds in &self.dust_seeds {
            let mx = (ds.sx_f * cols as f64 + (t * 0.42 + ds.tw_off).sin() * 2.2)
                .rem_euclid(cols as f64) as i32;
            let my = (ds.sy_f * rows as f64 + t * ds.speed).rem_euclid(rows as f64) as i32;
            if my <= 0 || my >= rows - 1 {
                continue;
            }
            let mut blocked = false;
            for b in rendered {
                let dvx = (mx as f64 - b.cx) * 0.5;
                let dvy = my as f64 - b.cy;
                if dvx.hypot(dvy) < b.radius + 1.8 {
                    blocked = true;
                    break;
                }
                if (mx as f64 - b.ax).abs() < 3.5 + b.sin_th.abs() * b.pivot_len * 2.0
                    && my as f64 <= b.cy - b.radius + 1.0
                {
                    blocked = true;
                    break;
                }
            }
            if blocked {
                continue;
            }

            let tw = 0.5 + 0.5 * (t * ds.tw_freq + ds.tw_off).sin();
            if tw < 0.22 {
                continue;
            }
            let (ch, fg, attrs) = if tw > 0.84 {
                let ch = SPARKLE_GLYPHS[(SPARKLE_GLYPHS.len() - 1).min(3 + (ds.glyph_idx & 1))];
                let fg = if (ds.glyph_idx & 1) == 0 {
                    self.gold_lut[m_max as usize]
                } else {
                    self.caustic_lut[c_max as usize]
                };
                (ch, fg, 1)
            } else if tw > 0.52 {
                let ch = SPARKLE_GLYPHS[ds.glyph_idx % 4];
                let fg = if (ds.glyph_idx % 3) == 0 {
                    self.gold_lut[(m_max * 0.72) as usize]
                } else {
                    self.glass_lut[(g_max * 0.72) as usize]
                };
                (ch, fg, 0)
            } else {
                let ch = if (ds.glyph_idx & 1) == 0 { '·' } else { '.' };
                (ch, self.glass_lut[(g_max * 0.42) as usize], 2)
            };
            surf.set_glyph(mx, my, ch, Some(fg), attrs);
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    let pdef = palette_def(palette);
    let glass_lut = build_oklab_lut(pdef.glass, 64);
    let caustic_lut = build_oklab_lut(pdef.caustic, 48);
    let gold_lut = build_oklab_lut(pdef.gold, 48);
    let spec_lut = build_oklab_lut(pdef.spec, 24);

    let dust_seeds = (0..34)
        .map(|i| {
            let ii = i as i32;
            DustSeed {
                sx_f: hash2d(ii, 13, 5),
                sy_f: hash2d(ii, 29, 11),
                speed: 0.25 + hash2d(ii, 47, 17) * 0.45,
                tw_freq: 1.6 + hash2d(ii, 71, 23) * 2.6,
                tw_off: hash2d(ii, 97, 31) * TAU,
                glyph_idx: i % SPARKLE_GLYPHS.len(),
            }
        })
        .collect();

    let snow_seeds = (0..28)
        .map(|i| {
            let ii = i as i32;
            let far = i < 16;
            SnowSeed {
                sx_f: hash2d(ii, 17, 41),
                sy_f: hash2d(ii, 37, 53),
                layer: if far { 0 } else { 1 },
                fall_spd: if far {
                    1.6 + hash2d(ii, 61, 67) * 1.1
                } else {
                    2.9 + hash2d(ii, 61, 67) * 1.6
                },
                sway_freq: if far {
                    0.55 + hash2d(ii, 79, 83) * 0.45
                } else {
                    0.85 + hash2d(ii, 79, 83) * 0.55
                },
                sway_off: hash2d(ii, 101, 107) * TAU,
                idx: i,
            }
        })
        .collect();

    Ok(Box::new(GlassBaubleAnim {
        glass_lut,
        caustic_lut,
        gold_lut,
        spec_lut,
        dust_seeds,
        snow_seeds,
    }))
}
