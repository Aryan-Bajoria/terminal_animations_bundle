use std::f64::consts::{PI, TAU};

use anim_core::{
    build_oklab_lut, hash2d, AirflowOpts, AnimError, Animation, AnimationMeta, Rgb, Surface,
    BAYER4, SHADE_BLOCKS, SPARKLE_GLYPHS,
};

use super::StackStr;

pub const META: AnimationMeta = AnimationMeta {
    slug: "gears",
    title: "Interlocking Mechanical Gear Train",
    description: "Phase-locked 4-gear spur train with 1:2 aspect-corrected involute teeth, revolving spokes, metallic Bayer bevels, and kinetic mesh sparks.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "engineering",
    palettes: &["blueprint", "brass", "titanium"],
    palette_swatches: &[
        [(44, 134, 210), (116, 214, 250), (255, 224, 128)],
        [(166, 114, 34), (232, 184, 78), (255, 178, 56)],
        [(114, 132, 152), (186, 206, 226), (128, 222, 255)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const HEX_CHARS: [char; 16] = [
    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'A', 'B', 'C', 'D', 'E', 'F',
];

// Base tooth counts & spoke counts: G0(12) -> G1(18) -> G2(10) -> G3(16)
const GEAR_SPECS: [(usize, usize); 4] = [(12, 4), (18, 6), (10, 4), (16, 5)];

// Line-of-centers angles (radians, in aspect-corrected row-unit space)
const MESH_ANGLES: [f64; 3] = [0.45, -0.35, 0.62];

// Base input angular velocity: 12.0 RPM = 0.2 rev/s = 0.4 * pi rad/s
const OMEGA_INPUT: f64 = 0.4 * PI;

struct PaletteSpec {
    metal: [Rgb; 4],
    accent: [Rgb; 4],
    spark: [Rgb; 4],
    ui_dim: Rgb,
    ui_hi: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "brass" => PaletteSpec {
            metal: [
                (72, 46, 16),
                (166, 114, 34),
                (232, 184, 78),
                (255, 240, 188),
            ],
            accent: [(98, 48, 20), (192, 98, 42), (244, 162, 88), (255, 236, 202)],
            spark: [
                (182, 112, 36),
                (255, 178, 56),
                (255, 226, 126),
                (255, 252, 236),
            ],
            ui_dim: (164, 126, 62),
            ui_hi: (246, 206, 116),
        },
        "titanium" => PaletteSpec {
            metal: [
                (52, 62, 76),
                (114, 132, 152),
                (186, 206, 226),
                (244, 250, 255),
            ],
            accent: [
                (42, 86, 118),
                (76, 164, 198),
                (146, 224, 244),
                (238, 252, 255),
            ],
            spark: [
                (86, 164, 224),
                (128, 222, 255),
                (206, 246, 255),
                (255, 255, 255),
            ],
            ui_dim: (124, 142, 160),
            ui_hi: (208, 226, 244),
        },
        _ => PaletteSpec {
            metal: [
                (22, 62, 118),
                (44, 134, 210),
                (116, 214, 250),
                (232, 248, 255),
            ],
            accent: [
                (32, 92, 154),
                (72, 182, 236),
                (176, 238, 255),
                (255, 255, 255),
            ],
            spark: [
                (92, 146, 216),
                (242, 178, 64),
                (255, 224, 128),
                (255, 252, 236),
            ],
            ui_dim: (88, 152, 204),
            ui_hi: (176, 232, 255),
        },
    }
}

#[derive(Clone, Copy)]
struct GearCell {
    x: i32,
    y: i32,
    idx: usize,
    r: f64,
    ang: f64,
    cos_a: f64,
    sin_a: f64,
    light: f64,
    /// Brushed-metal sheen; depends only on the cell angle, so it is cached per layout (L1).
    sheen: f64,
    bayer: f64,
    rim_glyph: char,
    rad_glyph: char,
}

struct GearGeom {
    z: usize,
    spokes: usize,
    ux: f64,
    uy: f64,
    cx: i32,
    cy: i32,
    rp: f64,
    r_root: f64,
    r_tip: f64,
    r_rim_in: f64,
    r_hub: f64,
    r_axle: f64,
    omega: f64,
    phi0: f64,
    cells: Vec<GearCell>,
}

struct MeshPoint {
    gear_idx: usize,
    alpha: f64,
    z: usize,
    mx: f64,
    my: f64,
    tx: f64,
    ty: f64,
    nx: f64,
    ny: f64,
}

struct LayoutCache {
    cols: usize,
    rows: usize,
    gears: Vec<GearGeom>,
    meshes: Vec<MeshPoint>,
    corners: [(i32, i32, char); 4],
    header_pos: (i32, i32),
    footer_y: i32,
}

fn contour_glyph_from_normal(nx: f64, ny: f64, curved: bool) -> char {
    let ta = (nx.atan2(-ny)).rem_euclid(PI);
    if ta < PI * 0.125 || ta >= PI * 0.875 {
        if ny > 0.35 {
            return '_';
        }
        if ny < -0.35 {
            return '-';
        }
        return '─';
    }
    if ta < PI * 0.375 {
        return '/';
    }
    if ta < PI * 0.625 {
        if curved {
            if nx < -0.35 {
                return '(';
            }
            if nx > 0.35 {
                return ')';
            }
        }
        return '│';
    }
    '\\'
}

fn radial_glyph(cos_a: f64, sin_a: f64) -> char {
    let ang = (sin_a.atan2(cos_a)).rem_euclid(PI);
    if ang < PI * 0.125 || ang >= PI * 0.875 {
        '─'
    } else if ang < PI * 0.375 {
        '\\'
    } else if ang < PI * 0.625 {
        '│'
    } else {
        '/'
    }
}

fn build_layout(cols: usize, rows: usize) -> LayoutCache {
    let w_u = cols as f64 * 0.5;
    let h_u = rows as f64;

    let m_ref = 0.68;
    let mut raw_centers: Vec<(f64, f64)> = vec![(0.0, 0.0)];
    let raw_rp: Vec<f64> = GEAR_SPECS
        .iter()
        .map(|&(z, _)| 0.5 * m_ref * z as f64)
        .collect();
    for (i, &alpha) in MESH_ANGLES.iter().enumerate() {
        let (px, py) = raw_centers[i];
        let dist = raw_rp[i] + raw_rp[i + 1];
        raw_centers.push((px + dist * alpha.cos(), py + dist * alpha.sin()));
    }

    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for (c, &rp) in raw_centers.iter().zip(raw_rp.iter()) {
        let ext = rp + 0.72 * m_ref;
        min_x = min_x.min(c.0 - ext);
        max_x = max_x.max(c.0 + ext);
        min_y = min_y.min(c.1 - ext);
        max_y = max_y.max(c.1 + ext);
    }

    let span_x = (max_x - min_x).max(1.0);
    let span_y = (max_y - min_y).max(1.0);

    let margin_x = 1.6;
    let reserve_top = 1.4;
    let reserve_bot = 2.0;
    let avail_w = (w_u - 2.0 * margin_x).max(8.0);
    let avail_h = (h_u - reserve_top - reserve_bot).max(6.0);
    let scale = (avail_w / span_x).min(avail_h / span_y);

    let m = m_ref * scale;
    let ha = 0.72 * m;
    let hf = 0.92 * m;

    let ref_mid_x = 0.5 * (min_x + max_x);
    let ref_mid_y = 0.5 * (min_y + max_y);
    let target_mid_x = w_u * 0.5;
    let target_mid_y = reserve_top + avail_h * 0.5;

    let mut gears: Vec<GearGeom> = Vec::with_capacity(GEAR_SPECS.len());
    let mut phi = 0.18;
    let mut omega = OMEGA_INPUT;

    for (idx, &(z, spokes)) in GEAR_SPECS.iter().enumerate() {
        let ux = target_mid_x + (raw_centers[idx].0 - ref_mid_x) * scale;
        let uy = target_mid_y + (raw_centers[idx].1 - ref_mid_y) * scale;
        let rp = 0.5 * m * z as f64;
        let r_root = rp - hf;
        let r_tip = rp + ha;
        let r_rim_in = (r_root * 0.66).max(1.6);
        let r_hub = (r_rim_in * 0.44).clamp(1.05, 2.4);
        let r_axle = 0.30;

        if idx > 0 {
            let prev = &gears[idx - 1];
            let alpha = MESH_ANGLES[idx - 1];
            let ratio = prev.z as f64 / z as f64;
            phi = ratio * (alpha - prev.phi0) + alpha + PI * (z as f64 - 1.0) / z as f64;
            omega = -prev.omega * ratio;
        }

        let x0 = ((ux - r_tip - 0.8) * 2.0).floor().max(0.0) as i32;
        let x1 = ((ux + r_tip + 0.8) * 2.0)
            .ceil()
            .min((cols as i32 - 1) as f64) as i32;
        let y0 = (uy - r_tip - 0.8).floor().max(0.0) as i32;
        let y1 = (uy + r_tip + 0.8).ceil().min((rows as i32 - 1) as f64) as i32;

        let max_r_check = r_tip + 0.45;
        let mut cells = Vec::new();
        for y in y0..=y1 {
            let dy = y as f64 - uy;
            let bayer_row = BAYER4[(y as usize) & 3];
            let row_off = y as usize * cols;
            for x in x0..=x1 {
                let dx = x as f64 * 0.5 - ux;
                let r = dx.hypot(dy);
                if r > max_r_check {
                    continue;
                }
                let (cos_a, sin_a, ang) = if r > 1e-6 {
                    let inv_r = 1.0 / r;
                    (dx * inv_r, dy * inv_r, dy.atan2(dx))
                } else {
                    (1.0, 0.0, 0.0)
                };

                let light = 0.54 + 0.30 * (-0.64 * cos_a - 0.77 * sin_a);
                cells.push(GearCell {
                    x,
                    y,
                    idx: row_off + x as usize,
                    r,
                    ang,
                    cos_a,
                    sin_a,
                    light,
                    sheen: 0.12 * (2.0 * (ang + 0.55)).cos(),
                    bayer: bayer_row[(x as usize) & 3],
                    rim_glyph: contour_glyph_from_normal(cos_a, sin_a, true),
                    rad_glyph: radial_glyph(cos_a, sin_a),
                });
            }
        }

        gears.push(GearGeom {
            z,
            spokes,
            ux,
            uy,
            cx: (ux * 2.0).round() as i32,
            cy: uy.round() as i32,
            rp,
            r_root,
            r_tip,
            r_rim_in,
            r_hub,
            r_axle,
            omega,
            phi0: phi,
            cells,
        });
    }

    let mut meshes = Vec::with_capacity(MESH_ANGLES.len());
    for (idx, &alpha) in MESH_ANGLES.iter().enumerate() {
        let g0 = &gears[idx];
        let nx = alpha.cos();
        let ny = alpha.sin();
        let mx = g0.ux + g0.rp * nx;
        let my = g0.uy + g0.rp * ny;
        let sign = if g0.omega >= 0.0 { 1.0 } else { -1.0 };
        let tx = -ny * sign;
        let ty = nx * sign;
        meshes.push(MeshPoint {
            gear_idx: idx,
            alpha,
            z: g0.z,
            mx,
            my,
            tx,
            ty,
            nx,
            ny,
        });
    }

    let cols_i = cols as i32;
    let rows_i = rows as i32;
    LayoutCache {
        cols,
        rows,
        gears,
        meshes,
        corners: [
            (1, 0, '┌'),
            (cols_i - 2, 0, '┐'),
            (1, rows_i - 1, '└'),
            (cols_i - 2, rows_i - 1, '┘'),
        ],
        header_pos: (3, 0),
        footer_y: rows_i - 1,
    }
}

struct GearTrainAnim {
    metal_lut: Vec<Rgb>,
    accent_lut: Vec<Rgb>,
    spark_lut: Vec<Rgb>,
    ui_dim: Rgb,
    ui_hi: Rgb,
    cache: Option<LayoutCache>,
    best_sdf: Vec<f64>,
}

impl Animation for GearTrainAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        let cols = surf.cols;
        let rows = surf.rows;
        let rebuild = match &self.cache {
            Some(c) => c.cols != cols || c.rows != rows,
            None => true,
        };
        if rebuild {
            self.best_sdf.resize(cols * rows, 99.0);
        }
        let cache = match &self.cache {
            Some(c) if c.cols == cols && c.rows == rows => c,
            _ => self.cache.insert(build_layout(cols, rows)),
        };
        let lut_max = 63usize;

        surf.clear_back(None);
        self.best_sdf.fill(99.0);

        // 1. Subtle CAD corner registration ticks (quiet negative space)
        for &(cx, cy, ch) in &cache.corners {
            surf.set_glyph(cx, cy, ch, Some(self.ui_dim), 2);
        }

        // 2. Render all 4 phase-locked spur gears
        let mut thetas = [0.0f64; 4];
        for (gi, g) in cache.gears.iter().enumerate() {
            let theta = g.phi0 + g.omega * t;
            thetas[gi] = theta;

            let z = g.z as f64;
            let spokes = g.spokes as f64;
            let r_root = g.r_root;
            let r_tip = g.r_tip;
            let inv_tooth_h = 1.0 / (r_tip - r_root).max(0.05);
            let r_rim_in = g.r_rim_in;
            let r_hub = g.r_hub;
            let r_axle = g.r_axle;
            let r_bolt = 0.5 * (r_rim_in + r_root);
            let inv_z = 1.0 / z;
            let inv_sp = 1.0 / spokes;

            for cell in &g.cells {
                let r = cell.r;
                let rel_ang = cell.ang - theta;

                if cell.x == g.cx && cell.y == g.cy {
                    self.best_sdf[cell.idx] = -2.5;
                    surf.set_glyph(cell.x, cell.y, '◎', Some(self.accent_lut[62]), 1);
                    continue;
                }

                if r <= r_axle {
                    self.best_sdf[cell.idx] = -2.0;
                    surf.set_glyph(cell.x, cell.y, '●', Some(self.accent_lut[52]), 1);
                    continue;
                }

                if r <= r_hub {
                    let mut key_u = rel_ang.rem_euclid(TAU);
                    if key_u > PI {
                        key_u -= TAU;
                    }
                    let (glyph, c_hub, attrs) = if key_u.abs() * r <= 0.22 && r > r_axle + 0.15 {
                        ('░', self.accent_lut[14], 2)
                    } else if (r - r_hub).abs() <= 0.22 {
                        let tone = (cell.light + 0.14).clamp(0.15, 0.99);
                        let c = self.accent_lut[(tone * lut_max as f64) as usize];
                        (cell.rim_glyph, c, if tone > 0.68 { 1 } else { 0 })
                    } else {
                        let tone = (cell.light + 0.10 + cell.bayer * 0.18).clamp(0.15, 0.99);
                        let blk = ((tone * 4.99) as usize).clamp(2, 4);
                        let c = self.accent_lut[(tone * lut_max as f64) as usize];
                        let attrs = if tone > 0.78 {
                            1
                        } else if tone >= 0.36 {
                            0
                        } else {
                            2
                        };
                        (SHADE_BLOCKS[blk], c, attrs)
                    };
                    self.best_sdf[cell.idx] = -1.5;
                    surf.set_glyph(cell.x, cell.y, glyph, Some(c_hub), attrs);
                    continue;
                }

                // Tooth SDF evaluation
                let mut u = (rel_ang * z).rem_euclid(TAU);
                if u > PI {
                    u -= TAU;
                }
                let au = u.abs();

                let s_tooth = ((r - r_root) * inv_tooth_h).clamp(0.0, 1.0);
                let half_w = (0.58 - 0.22 * s_tooth) * PI;
                let d_tip = r - r_tip;
                let d_flank = (au - half_w) * (r * inv_z);
                let d_tooth = d_tip.max(d_flank);
                let d_root = r - r_root;
                let d_outer = d_root.min(d_tooth);

                if d_outer > 0.04 {
                    continue;
                }

                // Hollow spoked web region (r_hub < r < r_rim_in)
                if r < r_rim_in - 0.18 {
                    let mut sp_u = (rel_ang * spokes).rem_euclid(TAU);
                    if sp_u > PI {
                        sp_u -= TAU;
                    }
                    let d_spoke = sp_u.abs() * (r * inv_sp);
                    let w_spoke = 0.56 - 0.10 * ((r - r_hub) / (r_rim_in - r_hub).max(0.5));
                    if d_spoke > w_spoke {
                        continue;
                    }

                    if d_spoke - w_spoke >= self.best_sdf[cell.idx] {
                        continue;
                    }
                    self.best_sdf[cell.idx] = d_spoke - w_spoke;

                    let tone = (cell.light + 0.05 + cell.bayer * 0.16).clamp(0.12, 0.98);
                    let (glyph, attrs) = if d_spoke <= 0.24 {
                        (cell.rad_glyph, if tone > 0.64 { 1 } else { 0 })
                    } else {
                        let g = if tone > 0.62 {
                            '▓'
                        } else if tone > 0.32 {
                            '▒'
                        } else {
                            '░'
                        };
                        (g, if tone > 0.34 { 0 } else { 2 })
                    };
                    surf.set_glyph(
                        cell.x,
                        cell.y,
                        glyph,
                        Some(self.metal_lut[(tone * lut_max as f64) as usize]),
                        attrs,
                    );
                    continue;
                }

                // Arbitration against mating gear in tiny pitch overlap zone
                if d_outer >= self.best_sdf[cell.idx] {
                    continue;
                }
                self.best_sdf[cell.idx] = d_outer;

                // Inner rim wall contour
                if (r - r_rim_in).abs() <= 0.19 {
                    let tone = (cell.light + 0.08).clamp(0.18, 0.98);
                    let attrs = if tone > 0.72 {
                        1
                    } else if tone >= 0.36 {
                        0
                    } else {
                        2
                    };
                    surf.set_glyph(
                        cell.x,
                        cell.y,
                        cell.rim_glyph,
                        Some(self.metal_lut[(tone * lut_max as f64) as usize]),
                        attrs,
                    );
                    continue;
                }

                // Outer tooth / root silhouette contour
                if d_outer >= -0.11 {
                    let glyph = if r > r_root + 0.12 && d_flank > d_tip {
                        let flank_sign = if u >= 0.0 { 1.0 } else { -1.0 };
                        let fnx = -cell.sin_a * flank_sign;
                        let fny = cell.cos_a * flank_sign;
                        contour_glyph_from_normal(fnx, fny, false)
                    } else if r > r_root + 0.12 {
                        contour_glyph_from_normal(cell.cos_a, cell.sin_a, false)
                    } else {
                        cell.rim_glyph
                    };

                    let tip_boost = if r >= r_root { 0.18 } else { 0.06 };
                    let tone = (cell.light + tip_boost).clamp(0.18, 0.99);
                    let attrs = if tone > 0.68 {
                        1
                    } else if tone >= 0.35 {
                        0
                    } else {
                        2
                    };
                    surf.set_glyph(
                        cell.x,
                        cell.y,
                        glyph,
                        Some(self.metal_lut[(tone * lut_max as f64) as usize]),
                        attrs,
                    );
                    continue;
                }

                // Rim fasteners / rivets aligned with spokes
                if (r - r_bolt).abs() <= 0.36 {
                    let mut sp_u = (rel_ang * spokes).rem_euclid(TAU);
                    if sp_u > PI {
                        sp_u -= TAU;
                    }
                    if sp_u.abs() * r <= 0.36 {
                        let tone = (cell.light + 0.20).clamp(0.25, 0.99);
                        let glyph = if tone > 0.62 { '●' } else { '○' };
                        surf.set_glyph(
                            cell.x,
                            cell.y,
                            glyph,
                            Some(self.accent_lut[(tone * lut_max as f64) as usize]),
                            if tone > 0.70 { 1 } else { 0 },
                        );
                        continue;
                    }
                }

                // Shaded metallic rim & tooth body (Bayer 4x4 + brushed sheen)
                let sheen = cell.sheen;
                let bevel = if r > r_root - 0.35 {
                    0.12
                } else if r < r_rim_in + 0.45 {
                    -0.06
                } else {
                    0.0
                };
                let density = (cell.light + sheen + bevel).clamp(0.10, 0.98);
                let dithered = (density + cell.bayer * 0.22).clamp(0.08, 0.99);
                let blk_idx = ((dithered * 4.99) as usize).clamp(1, 4);
                let glyph = SHADE_BLOCKS[blk_idx];
                let c_body = self.metal_lut[(density * lut_max as f64) as usize];
                let attrs = if density > 0.80 {
                    1
                } else if density >= 0.35 {
                    0
                } else {
                    2
                };
                surf.set_glyph(cell.x, cell.y, glyph, Some(c_body), attrs);
            }

            // Enforce crisp center axle cell on every gear even on small terminals
            surf.set_glyph(g.cx, g.cy, '◎', Some(self.accent_lut[62]), 1);
        }

        // 3. Kinetic torque spark glints at active mesh contact points + dim motion trails
        let cols_i = cols as i32;
        let rows_i = rows as i32;
        for (m_idx, mp) in cache.meshes.iter().enumerate() {
            let theta_i = thetas[mp.gear_idx];
            let p_phase = (mp.z as f64 * (mp.alpha - theta_i)).rem_euclid(TAU);
            let engage = p_phase.cos().max(0.0);
            let pulse = engage * engage * engage;

            if pulse > 0.25 {
                let sx = (mp.mx * 2.0).round() as i32;
                let sy = mp.my.round() as i32;
                let sp_idx = (3 + (pulse * 2.9) as usize).min(5);
                let c_sp = self.spark_lut
                    [(((0.55 + 0.45 * pulse) * lut_max as f64) as usize).min(lut_max)];
                surf.set_glyph(sx, sy, SPARKLE_GLYPHS[sp_idx], Some(c_sp), 1);
            }

            let cycle = p_phase / TAU;
            for p_k in 0..2 {
                let prog = (cycle + p_k as f64 * 0.5 + m_idx as f64 * 0.17).rem_euclid(1.0);
                if prog > 0.72 {
                    continue;
                }
                let life = prog / 0.72;
                let dist = 0.75 + life * 1.9;
                // Truncated remainder keeps the seed identical for |v| < TICK_PERIOD and
                // stops it saturating (freezing the wisps) on very long runs (M3).
                let seed_y =
                    (((mp.z as f64 * (mp.alpha - theta_i)) / TAU) % anim_core::math::TICK_PERIOD)
                        as i32;
                let lat = (hash2d((m_idx * 7 + p_k) as i32, seed_y, 0) - 0.5) * 0.7;
                let px_u = mp.mx + mp.tx * dist + mp.nx * lat;
                let py_u = mp.my + mp.ty * dist + mp.ny * lat;
                let px = (px_u * 2.0).round() as i32;
                let py = py_u.round() as i32;
                if px >= 0
                    && px < cols_i
                    && py >= 0
                    && py < rows_i
                    && self.best_sdf[py as usize * cols + px as usize] > 0.10
                {
                    let fade = 1.0 - life;
                    let (ch, attrs) = if fade > 0.65 {
                        ('*', 1)
                    } else if fade > 0.35 {
                        ('+', 0)
                    } else {
                        ('·', 2)
                    };
                    surf.set_glyph(
                        px,
                        py,
                        ch,
                        Some(self.spark_lut[(fade * lut_max as f64) as usize]),
                        attrs,
                    );
                }

                if life > 0.18 && life < 0.75 {
                    let tx_u = mp.mx + mp.tx * (dist - 0.65) + mp.nx * lat;
                    let ty_u = mp.my + mp.ty * (dist - 0.65) + mp.ny * lat;
                    let tx_i = (tx_u * 2.0).round() as i32;
                    let ty_i = ty_u.round() as i32;
                    if tx_i >= 0
                        && tx_i < cols_i
                        && ty_i >= 0
                        && ty_i < rows_i
                        && self.best_sdf[ty_i as usize * cols + tx_i as usize] > 0.15
                        && surf.get(tx_i, ty_i).is_some_and(|c| c.glyph == ' ')
                    {
                        surf.set_glyph(tx_i, ty_i, '░', Some(self.spark_lut[18]), 2);
                    }
                }
            }
        }

        // Subtle dim '░' / '·' rotational air-wake wisps outside fastest pinions (G0, G2)
        for fast_idx in [0usize, 2usize] {
            let fg_gear = &cache.gears[fast_idx];
            let theta = thetas[fast_idx];
            let sgn = if fg_gear.omega >= 0.0 { 1.0 } else { -1.0 };
            for w_k in 0..3 {
                let w_ang = theta + w_k as f64 * (TAU / 3.0);
                for (step_i, &(r_off, ch, col_i)) in [(0.55, '·', 24usize), (0.62, '░', 14usize)]
                    .iter()
                    .enumerate()
                {
                    let ang_s = w_ang - sgn * (0.14 + step_i as f64 * 0.13);
                    let wx =
                        ((fg_gear.ux + (fg_gear.r_tip + r_off) * ang_s.cos()) * 2.0).round() as i32;
                    let wy = (fg_gear.uy + (fg_gear.r_tip + r_off) * ang_s.sin()).round() as i32;
                    if wx >= 0
                        && wx < cols_i
                        && wy >= 0
                        && wy < rows_i
                        && self.best_sdf[wy as usize * cols + wx as usize] > 0.20
                        && surf.get(wx, wy).is_some_and(|c| c.glyph == ' ')
                    {
                        surf.set_glyph(wx, wy, ch, Some(self.metal_lut[col_i]), 2);
                    }
                }
            }
        }

        // 4. Minimal floating engineering telemetry readout in quiet negative space
        let (hx, hy) = cache.header_pos;
        if cols >= 54 {
            surf.draw_text(
                hx,
                hy,
                "SPUR TRAIN // Z12·18·10·16",
                Some(self.ui_dim),
                None,
                2,
            );
        }

        let in_rpm = OMEGA_INPUT.abs() * 60.0 / TAU;
        let out_rpm = in_rpm * (GEAR_SPECS[0].0 as f64 / GEAR_SPECS[3].0 as f64);
        let phase_byte = (((thetas[0]).rem_euclid(TAU) / TAU) * 255.0) as usize & 0xFF;
        // Footer is formatted into stack buffers: zero heap allocation per frame (M11).
        let phase_hex = StackStr::<8>::fmt(format_args!(
            "0x{}{}",
            HEX_CHARS[phase_byte >> 4],
            HEX_CHARS[phase_byte & 0x0F]
        ));

        let wide = cols >= 72;
        let rpm = if wide {
            StackStr::<24>::fmt(format_args!("{in_rpm:4.1}→{out_rpm:3.1}"))
        } else {
            StackStr::<24>::fmt(format_args!("{in_rpm:.0}→{out_rpm:.1}"))
        };
        let wide_segments: [(&str, Rgb, u8); 8] = [
            ("RPM ", self.ui_dim, 2),
            (&rpm, self.ui_hi, 0),
            ("  ·  RATIO ", self.ui_dim, 2),
            ("1:1.33", self.ui_hi, 0),
            ("  ·  MESH ", self.ui_dim, 2),
            ("3/3 LOCK", self.ui_hi, 1),
            ("  ·  φ ", self.ui_dim, 2),
            (&phase_hex, self.ui_hi, 0),
        ];
        let narrow_segments: [(&str, Rgb, u8); 6] = [
            ("RPM ", self.ui_dim, 2),
            (&rpm, self.ui_hi, 0),
            (" · ", self.ui_dim, 2),
            ("1:1.33", self.ui_hi, 0),
            (" · ", self.ui_dim, 2),
            ("LOCK", self.ui_hi, 1),
        ];
        let segments: &[(&str, Rgb, u8)] = if wide {
            &wide_segments
        } else {
            &narrow_segments
        };

        let total_len: usize = segments.iter().map(|s| s.0.chars().count()).sum();
        let fx = ((cols_i - total_len as i32) / 2).max(3);
        let fy = cache.footer_y;
        let mut cur_x = fx;
        for &(txt, fg_c, attr) in segments {
            surf.draw_text(cur_x, fy, txt, Some(fg_c), None, attr);
            cur_x += txt.chars().count() as i32;
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    let spec = palette_spec(palette);
    Ok(Box::new(GearTrainAnim {
        metal_lut: build_oklab_lut(&spec.metal, 64),
        accent_lut: build_oklab_lut(&spec.accent, 64),
        spark_lut: build_oklab_lut(&spec.spark, 64),
        ui_dim: spec.ui_dim,
        ui_hi: spec.ui_hi,
        cache: None,
        best_sdf: Vec::new(),
    }))
}
