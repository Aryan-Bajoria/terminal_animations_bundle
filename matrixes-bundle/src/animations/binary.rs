use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, AirflowOpts, AnimError, Animation, AnimationMeta, Rgb,
    Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
};

pub const META: AnimationMeta = AnimationMeta {
    slug: "binary",
    title: "Binary Cascade",
    description: "Multi-depth falling columns of 0s and 1s with bright white leading bits, neon phosphor trails, and parallax column speeds.",
    modality: "ANSI Character Art",
    bundle: "matrixes",
    palettes: &["phosphor", "cyanide", "amber"],
    palette_swatches: &[
        [(18, 128, 52), (56, 242, 118), (236, 255, 242)],
        [(18, 114, 158), (54, 224, 248), (238, 252, 255)],
        [(154, 82, 16), (250, 186, 48), (255, 248, 224)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

struct PaletteSpec {
    trail: &'static [Rgb],
    head: Rgb,
    spark: Rgb,
    mote: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "cyanide" => PaletteSpec {
            trail: &[
                (10, 40, 62),
                (18, 114, 158),
                (54, 224, 248),
                (168, 250, 255),
            ],
            head: (242, 254, 255),
            spark: (224, 255, 250),
            mote: (24, 82, 112),
        },
        "amber" => PaletteSpec {
            trail: &[(58, 26, 8), (154, 82, 16), (250, 186, 48), (255, 232, 154)],
            head: (255, 250, 232),
            spark: (255, 244, 196),
            mote: (98, 54, 18),
        },
        _ => PaletteSpec {
            trail: &[(10, 44, 20), (18, 128, 52), (56, 242, 118), (172, 255, 198)],
            head: (244, 255, 248),
            spark: (220, 255, 232),
            mote: (22, 86, 40),
        },
    }
}

#[derive(Clone, Copy)]
struct StreamSlot {
    col: i32,
    layer: u8,
    speed: f64,
    trail_len: f64,
    phase: f64,
    seed: i32,
}

struct Layout {
    cols: usize,
    rows: usize,
    streams: Vec<StreamSlot>,
    motes: Vec<(i32, i32, f64)>,
}

fn build_layout(cols_u: usize, rows_u: usize) -> Layout {
    let cols = cols_u as i32;
    let rows = rows_u as i32;
    let mut streams = Vec::with_capacity(cols_u * 2);

    for x in 0..cols {
        // Far parallax layer on ~60% of columns
        if hash2d(x, 11, 101) < 0.60 {
            let speed = 5.5 + hash2d(x, 23, 101) * 4.5;
            let trail_len = (rows as f64 * 0.25).clamp(4.0, 9.0) + hash2d(x, 37, 101) * 4.0;
            let wrap = rows as f64 + trail_len + 6.0;
            let phase = hash2d(x, 47, 101) * wrap / speed;
            streams.push(StreamSlot {
                col: x,
                layer: 0,
                speed,
                trail_len,
                phase,
                seed: x * 17 + 3,
            });
        }

        // Mid parallax layer on ~78% of columns
        if hash2d(x, 53, 211) < 0.78 {
            let speed = 11.0 + hash2d(x, 67, 211) * 7.0;
            let trail_len = (rows as f64 * 0.38).clamp(6.0, 14.0) + hash2d(x, 79, 211) * 5.0;
            let wrap = rows as f64 + trail_len + 5.0;
            let phase = hash2d(x, 89, 211) * wrap / speed;
            streams.push(StreamSlot {
                col: x,
                layer: 1,
                speed,
                trail_len,
                phase,
                seed: x * 31 + 19,
            });
        }

        // Near fast foreground layer on ~52% of columns (staggered)
        if hash2d(x, 97, 307) < 0.52 {
            let speed = 19.5 + hash2d(x, 103, 307) * 10.5;
            let trail_len = (rows as f64 * 0.48).clamp(8.0, 18.0) + hash2d(x, 113, 307) * 6.0;
            let wrap = rows as f64 + trail_len + 4.0;
            let phase = hash2d(x, 127, 307) * wrap / speed;
            streams.push(StreamSlot {
                col: x,
                layer: 2,
                speed,
                trail_len,
                phase,
                seed: x * 59 + 41,
            });
        }
    }

    let mote_target = ((cols * rows) / 140).clamp(6, 28) as usize;
    let mut motes = Vec::with_capacity(mote_target);
    for i in 0..mote_target as i32 {
        let mx = (hash2d(i, 5, 509) * cols.max(1) as f64) as i32;
        let my = (hash2d(i, 17, 509) * rows.max(1) as f64) as i32;
        let mp = hash2d(i, 29, 509) * std::f64::consts::TAU;
        motes.push((mx, my, mp));
    }

    Layout {
        cols: cols_u,
        rows: rows_u,
        streams,
        motes,
    }
}

struct BinaryCascade {
    trail_lut: Vec<Rgb>,
    head_fg: Rgb,
    spark_fg: Rgb,
    mote_fg: Rgb,
    cached_layout: Option<Layout>,
}

impl BinaryCascade {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        let trail_lut = build_oklab_lut(spec.trail, 64);
        Self {
            trail_lut,
            head_fg: spec.head,
            spark_fg: spec.spark,
            mote_fg: spec.mote,
            cached_layout: None,
        }
    }
}

impl Animation for BinaryCascade {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols == 0 || surf.rows == 0 {
            return;
        }
        let cols_u = surf.cols;
        let rows_u = surf.rows;

        let layout = match &self.cached_layout {
            Some(l) if l.cols == cols_u && l.rows == rows_u => l,
            _ => self.cached_layout.insert(build_layout(cols_u, rows_u)),
        };

        let rows = rows_u as i32;
        let lut_max = self.trail_lut.len() - 1;

        // Subtle drifting bit motes in open space
        for &(mx, my, mp) in &layout.motes {
            let pulse = 0.5 + 0.5 * (t * 1.8 + mp).sin();
            if pulse > 0.72 {
                let ch = if hash2d(mx, my, (t * 1.5) as i32) > 0.5 {
                    '·'
                } else {
                    ':'
                };
                surf.set_glyph(mx, my, ch, Some(self.mote_fg), ATTR_DIM);
            }
        }

        // Draw parallax layers in order: far (0), mid (1), near (2)
        for layer in 0..=2u8 {
            let layer_gain = match layer {
                0 => 0.38,
                1 => 0.72,
                _ => 1.0,
            };

            for s in &layout.streams {
                if s.layer != layer {
                    continue;
                }

                let wrap = rows as f64 + s.trail_len + if layer == 2 { 4.0 } else { 6.0 };
                let dist_total = (t + s.phase) * s.speed;
                let cycle = (dist_total / wrap).floor() as i32;
                let head_y = dist_total.rem_euclid(wrap);
                let head_iy = head_y.floor() as i32;

                let min_y = (head_iy - s.trail_len.ceil() as i32).max(0);
                let max_y = head_iy.min(rows - 1);
                if min_y > max_y {
                    continue;
                }

                for y in min_y..=max_y {
                    let dist = head_y - y as f64;
                    if dist < 0.0 || dist > s.trail_len {
                        continue;
                    }

                    let norm = (1.0 - dist / s.trail_len).clamp(0.0, 1.0);
                    let intensity = (norm * norm * 0.75 + norm * 0.25) * layer_gain;

                    // Bit mutation rate varies by position and time for living digital shimmer
                    let mut_rate = if dist < 1.5 {
                        14.0
                    } else if layer == 2 {
                        5.5
                    } else {
                        2.5
                    };
                    let bit_tick = (t * mut_rate + hash2d(s.col, y, s.seed) * 4.0) as i32;
                    let bit = if hash2d(s.col, y + cycle * 7, s.seed + bit_tick) > 0.5 {
                        '1'
                    } else {
                        '0'
                    };

                    if layer == 2 && dist < 1.05 {
                        // Crisp bright white leading bit on foreground streams
                        surf.set_glyph(s.col, y, bit, Some(self.head_fg), ATTR_BOLD);
                    } else if layer == 1 && dist < 0.95 {
                        let mid_head = lerp_rgb(self.trail_lut[lut_max], self.head_fg, 0.70);
                        surf.set_glyph(s.col, y, bit, Some(mid_head), ATTR_BOLD);
                    } else {
                        let lut_idx = ((intensity * lut_max as f64) as usize).min(lut_max);
                        let mut fg = self.trail_lut[lut_idx];

                        // Occasional bit-flip spark along foreground trails
                        let is_spark = layer == 2
                            && dist > 1.5
                            && dist < s.trail_len * 0.65
                            && hash2d(s.col, y, (t * 8.0) as i32 + s.seed) > 0.965;

                        let attrs = if is_spark {
                            fg = self.spark_fg;
                            ATTR_BOLD
                        } else if layer == 2 && norm > 0.78 {
                            ATTR_BOLD
                        } else if intensity > 0.42 {
                            ATTR_NORMAL
                        } else {
                            ATTR_DIM
                        };

                        let glyph = if layer == 0 && norm < 0.28 { '·' } else { bit };

                        surf.set_glyph(s.col, y, glyph, Some(fg), attrs);
                    }
                }
            }
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(BinaryCascade::new(palette)))
}
