use anim_core::{
    braille_char, build_oklab_lut, hash2d, smoothstep, tick, AirflowOpts, AnimError, Animation,
    AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL, BRAILLE_BIT,
};

pub const META: AnimationMeta = AnimationMeta {
    slug: "dotrain",
    title: "Braille Rain",
    description: "High-resolution digital rain using Unicode Braille patterns (U+2800..28FF) creating smooth sub-character waterfalls and ripples at the bottom.",
    modality: "Braille Sub-Pixel Art",
    bundle: "matrixes",
    palettes: &["viridian", "monsoon", "ultraviolet"],
    palette_swatches: &[
        [(16, 118, 68), (58, 236, 138), (228, 255, 240)],
        [(24, 96, 168), (72, 206, 252), (232, 248, 255)],
        [(88, 44, 158), (186, 112, 255), (246, 232, 255)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

struct PaletteSpec {
    ramp: &'static [Rgb],
    head: Rgb,
    ripple: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "monsoon" => PaletteSpec {
            ramp: &[(12, 36, 68), (24, 96, 168), (72, 206, 252), (176, 238, 255)],
            head: (240, 252, 255),
            ripple: (146, 234, 255),
        },
        "ultraviolet" => PaletteSpec {
            ramp: &[
                (38, 18, 72),
                (88, 44, 158),
                (186, 112, 255),
                (232, 188, 255),
            ],
            head: (250, 240, 255),
            ripple: (218, 168, 255),
        },
        _ => PaletteSpec {
            ramp: &[(10, 44, 28), (16, 118, 68), (58, 236, 138), (172, 255, 206)],
            head: (240, 255, 246),
            ripple: (142, 250, 192),
        },
    }
}

#[derive(Clone, Copy)]
struct SubDrop {
    sx: i32,
    speed: f64,
    trail_sub: f64,
    phase: f64,
}

struct Layout {
    cols: usize,
    rows: usize,
    drops: Vec<SubDrop>,
    mask_buf: Vec<u8>,
    energy_buf: Vec<f64>,
    head_buf: Vec<u8>,
}

fn build_layout(cols_u: usize, rows_u: usize) -> Layout {
    let sub_w = (cols_u * 2) as i32;
    let floor_sub_y = ((rows_u as f64 - 1.5).max(2.0)) * 4.0;
    let mut drops = Vec::with_capacity(sub_w as usize * 2);

    for sx in 0..sub_w {
        // Primary waterfall stream on ~82% of sub-columns
        if hash2d(sx, 7, 401) < 0.82 {
            let speed = 34.0 + hash2d(sx, 19, 401) * 38.0;
            let trail_sub = 12.0 + hash2d(sx, 31, 401) * 20.0;
            let wrap = floor_sub_y + trail_sub + 22.0;
            let phase = hash2d(sx, 43, 401) * wrap / speed;
            drops.push(SubDrop {
                sx,
                speed,
                trail_sub,
                phase,
            });
        }

        // Secondary staggered stream on ~42% of sub-columns for dense sheets
        if hash2d(sx, 59, 607) < 0.42 {
            let speed = 44.0 + hash2d(sx, 71, 607) * 34.0;
            let trail_sub = 10.0 + hash2d(sx, 83, 607) * 16.0;
            let wrap = floor_sub_y + trail_sub + 22.0;
            let phase = hash2d(sx, 97, 607) * wrap / speed;
            drops.push(SubDrop {
                sx,
                speed,
                trail_sub,
                phase,
            });
        }
    }

    let cell_count = cols_u * rows_u;
    Layout {
        cols: cols_u,
        rows: rows_u,
        drops,
        mask_buf: vec![0; cell_count],
        energy_buf: vec![0.0; cell_count],
        head_buf: vec![0; cell_count],
    }
}

#[inline]
fn plot_subpixel(
    layout: &mut Layout,
    sub_x: i32,
    sub_y: i32,
    energy: f64,
    is_head: bool,
    is_ripple: bool,
) {
    if sub_x < 0 || sub_y < 0 {
        return;
    }
    let cx = (sub_x as usize) / 2;
    let cy = (sub_y as usize) / 4;
    if cx >= layout.cols || cy >= layout.rows {
        return;
    }
    let lx = (sub_x as usize) % 2;
    let ly = (sub_y as usize) % 4;
    let idx = cy * layout.cols + cx;
    layout.mask_buf[idx] |= BRAILLE_BIT[ly][lx];
    if energy > layout.energy_buf[idx] {
        layout.energy_buf[idx] = energy;
    }
    if is_head {
        layout.head_buf[idx] |= 1;
    }
    if is_ripple {
        layout.head_buf[idx] |= 2;
    }
}

struct BrailleRain {
    lut: Vec<Rgb>,
    head_fg: Rgb,
    ripple_fg: Rgb,
    cached_layout: Option<Layout>,
}

impl BrailleRain {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        Self {
            // L6: 16 OKLab stops keep the 4-stop rain ramp smooth across 3..8-row
            // trails while reducing per-frame SGR colour transitions.
            lut: build_oklab_lut(spec.ramp, 16),
            head_fg: spec.head,
            ripple_fg: spec.ripple,
            cached_layout: None,
        }
    }
}

impl Animation for BrailleRain {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols == 0 || surf.rows == 0 {
            return;
        }

        let cols_u = surf.cols;
        let rows_u = surf.rows;
        let layout = match &mut self.cached_layout {
            Some(l) if l.cols == cols_u && l.rows == rows_u => l,
            slot => slot.insert(build_layout(cols_u, rows_u)),
        };

        layout.mask_buf.fill(0);
        layout.energy_buf.fill(0.0);
        layout.head_buf.fill(0);

        let sub_w = (cols_u * 2) as i32;
        let sub_h = (rows_u * 4) as i32;
        let floor_sub_y = ((rows_u as f64 - 1.5).max(2.0)) * 4.0;

        // Ambient shimmering pool surface at the bottom
        for sx in 0..sub_w {
            let wave =
                (sx as f64 * 0.19 - t * 3.8).sin() * 0.9 + (sx as f64 * 0.07 + t * 2.1).cos() * 0.7;
            let py = (floor_sub_y + wave).round() as i32;
            if py >= 0 && py < sub_h {
                plot_subpixel(layout, sx, py, 0.22, false, true);
            }
        }

        // Waterfall drops + expanding sub-pixel ripples on floor impact
        // Iterate by index so we can mutate layout buffers without cloning drops
        let taper_tick = tick(t, 16.0);
        let num_drops = layout.drops.len();
        for i in 0..num_drops {
            let d = layout.drops[i];
            let wrap = floor_sub_y + d.trail_sub + 22.0;
            let dist_total = (t + d.phase) * d.speed;
            let head_sub = dist_total.rem_euclid(wrap);
            let head_iy = head_sub.floor() as i32;

            // Waterfall body above floor
            let min_sy = (head_iy - d.trail_sub.ceil() as i32).max(0);
            let max_sy = head_iy.min(floor_sub_y as i32);
            for sy in min_sy..=max_sy {
                let dist = head_sub - sy as f64;
                if dist < 0.0 || dist > d.trail_sub {
                    continue;
                }
                let norm = (1.0 - dist / d.trail_sub).clamp(0.0, 1.0);
                // Taper trailing tail bits slightly for organic droplet separation
                if norm < 0.30 && hash2d(d.sx, sy, taper_tick) > norm * 2.8 {
                    continue;
                }
                let is_head = dist < 2.2;
                let energy = if is_head {
                    1.0
                } else {
                    0.18 + 0.78 * norm * norm
                };
                plot_subpixel(layout, d.sx, sy, energy, is_head, false);
            }

            // Impact ripple & upward splash arcs when head crosses floor
            if head_sub >= floor_sub_y {
                let impact_age = (head_sub - floor_sub_y) / d.speed;
                if impact_age < 0.68 {
                    let fade = 1.0 - smoothstep(0.08, 0.68, impact_age);
                    let radius = impact_age * 15.5;
                    let r_max = radius.ceil() as i32;
                    for dx in -r_max..=r_max {
                        let adx = dx.abs() as f64;
                        let ring_dist = (adx - radius).abs();
                        if ring_dist <= 1.25 {
                            let ring_e = fade * (1.0 - ring_dist / 1.35) * 0.92;
                            let ripple_y_off = ((adx / radius.max(1.0)) * 1.4).round() as i32;
                            plot_subpixel(
                                layout,
                                d.sx + dx,
                                floor_sub_y as i32 + ripple_y_off,
                                ring_e,
                                false,
                                true,
                            );
                            if impact_age < 0.35 && ring_dist < 0.8 {
                                plot_subpixel(
                                    layout,
                                    d.sx + dx,
                                    floor_sub_y as i32 - 1,
                                    ring_e * 0.75,
                                    false,
                                    true,
                                );
                            }
                        }
                    }

                    // Tiny symmetric splash droplets
                    if impact_age < 0.42 {
                        let splash_h = 18.0 * impact_age - 38.0 * impact_age * impact_age;
                        if splash_h > 0.0 {
                            let spread = (impact_age * 11.0).round() as i32;
                            let sy_up = (floor_sub_y - splash_h).round() as i32;
                            let se = fade * 0.95;
                            plot_subpixel(layout, d.sx - spread, sy_up, se, true, true);
                            plot_subpixel(layout, d.sx + spread, sy_up, se, true, true);
                        }
                    }
                }
            }
        }

        // Flush Braille cell buffers to Surface
        let lut_max = self.lut.len() - 1;
        for cy in 0..rows_u {
            for cx in 0..cols_u {
                let idx = cy * cols_u + cx;
                let mask = layout.mask_buf[idx];
                if mask == 0 {
                    continue;
                }
                let energy = layout.energy_buf[idx].clamp(0.0, 1.0);
                let flags = layout.head_buf[idx];
                let ch = braille_char(mask);

                let (fg, attrs) = if (flags & 1) != 0 {
                    (self.head_fg, ATTR_BOLD)
                } else if (flags & 2) != 0 && energy > 0.55 {
                    (self.ripple_fg, ATTR_BOLD)
                } else {
                    let l_idx = ((energy * lut_max as f64) as usize).min(lut_max);
                    let attrs = if energy > 0.72 {
                        ATTR_BOLD
                    } else if energy > 0.34 {
                        ATTR_NORMAL
                    } else {
                        ATTR_DIM
                    };
                    (self.lut[l_idx], attrs)
                };

                surf.set_glyph(cx as i32, cy as i32, ch, Some(fg), attrs);
            }
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(BrailleRain::new(palette)))
}
