use std::f64::consts::TAU;

use anim_core::{
    build_oklab_lut, AirflowOpts, AnimError, Animation, AnimationMeta, Rgb, Surface, ATTR_BOLD,
    ATTR_DIM, ATTR_NORMAL, BAYER4,
};

const SIN_LUT_LEN: usize = 2048;
const SIN_LUT_MASK: usize = SIN_LUT_LEN - 1;
const SIN_LUT_SCALE: f64 = SIN_LUT_LEN as f64 / TAU;

pub const META: AnimationMeta = AnimationMeta {
    slug: "plasma",
    title: "ASCII Plasma & Wave Interference",
    description: "Full-screen mathematical sine-wave interference grid using density ramp .:-=+*#%@ and shifting OKLab palette colors for liquid wave patterns.",
    modality: "ASCII Wave Shader",
    bundle: "matrixes",
    palettes: &["prism", "aurora", "solar"],
    palette_swatches: &[
        [(24, 184, 152), (112, 92, 242), (242, 232, 138)],
        [(36, 178, 168), (164, 72, 224), (168, 250, 226)],
        [(212, 52, 42), (252, 156, 48), (255, 244, 178)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const RAMP: [char; 10] = [' ', '.', ':', '-', '=', '+', '*', '#', '%', '@'];

struct PaletteSpec {
    cycle: &'static [Rgb],
    crest: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "aurora" => PaletteSpec {
            cycle: &[
                (22, 52, 118),
                (36, 178, 168),
                (142, 248, 206),
                (164, 72, 224),
                (48, 86, 188),
                (22, 52, 118),
            ],
            crest: (236, 255, 248),
        },
        "solar" => PaletteSpec {
            cycle: &[
                (92, 18, 28),
                (212, 52, 42),
                (252, 156, 48),
                (255, 234, 128),
                (224, 74, 48),
                (92, 18, 28),
            ],
            crest: (255, 250, 224),
        },
        _ => PaletteSpec {
            cycle: &[
                (16, 76, 98),
                (24, 184, 152),
                (112, 242, 178),
                (112, 92, 242),
                (242, 198, 92),
                (16, 76, 98),
            ],
            crest: (246, 255, 248),
        },
    }
}

/// Per-column terms that depend only on x (and t): recomputed each frame into
/// a buffer that is only reallocated when the column count changes.
#[derive(Clone, Copy, Default)]
struct ColTerms {
    v1: f64,
    /// sin/cos of the column part of the v2 argument (angle-addition split).
    b_sin: f64,
    b_cos: f64,
    dx1_sq: f64,
    dx2_sq: f64,
}

struct PlasmaWave {
    cycle_lut: Vec<Rgb>,
    crest_fg: Rgb,
    sin_lut: Box<[f64; SIN_LUT_LEN]>,
    col_terms: Vec<ColTerms>,
}

impl PlasmaWave {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        let mut sin_lut = Box::new([0.0_f64; SIN_LUT_LEN]);
        for (i, slot) in sin_lut.iter_mut().enumerate() {
            *slot = (i as f64 * (TAU / SIN_LUT_LEN as f64)).sin();
        }
        Self {
            // L6: 24 OKLab stops keep the 5-segment gradient visually smooth while
            // letting adjacent cells share SGR colour sequences.
            cycle_lut: build_oklab_lut(spec.cycle, 24),
            crest_fg: spec.crest,
            sin_lut,
            col_terms: Vec::new(),
        }
    }
}

impl Animation for PlasmaWave {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols == 0 || surf.rows == 0 {
            return;
        }

        let cols = surf.cols as i32;
        let rows = surf.rows as i32;
        let half_w = cols as f64 * 0.5;
        let half_h = rows as f64 * 0.5;
        let scale = 18.0 / (half_w * 0.52).min(half_h).max(6.0);

        // Two orbiting circular wave emitters
        let cx1 = (t * 0.73).sin() * 6.5;
        let cy1 = (t * 0.51).cos() * 4.5;
        let cx2 = (t * 0.61 + 2.1).cos() * 7.2;
        let cy2 = (t * 0.87 + 1.1).sin() * 5.0;

        let lut_len = self.cycle_lut.len();
        let lut_max = lut_len - 1;
        let ramp_max = RAMP.len() - 1;
        let hue_scroll = (t * 0.16).rem_euclid(1.0);
        let phase1 = (t * 1.45).rem_euclid(TAU);
        let phase2 = (t * 1.18).rem_euclid(TAU);
        let phase2b = (t * 0.4).rem_euclid(TAU);
        let phase3 = (t * 2.15).rem_euclid(TAU);
        let phase4 = (t * 1.65).rem_euclid(TAU);
        let phase3_bias = TAU - phase3;

        // L1: hoist every term that depends only on x out of the cell loop.
        if self.col_terms.len() != surf.cols {
            self.col_terms.resize(surf.cols, ColTerms::default());
        }
        for (x, ct) in self.col_terms.iter_mut().enumerate() {
            let nx = (x as f64 - half_w) * 0.52 * scale;
            let (b_sin, b_cos) = ((nx * 0.25 + phase2b).sin() * 0.7).sin_cos();
            let dx1 = nx - cx1;
            let dx2 = nx - cx2;
            *ct = ColTerms {
                v1: (nx * 0.55 + phase1).sin(),
                b_sin,
                b_cos,
                dx1_sq: dx1 * dx1,
                dx2_sq: dx2 * dx2,
            };
        }

        let sin_lut = &*self.sin_lut;
        let cycle_lut = &self.cycle_lut;
        let crest_fg = self.crest_fg;

        for y in 0..rows {
            let ny = (y as f64 - half_h) * scale;
            let row_bayer = BAYER4[(y as usize) & 3];
            // v2 = sin(a + b) with a per row, b per column.
            let (a_sin, a_cos) = (ny * 0.62 - phase2).sin_cos();
            let dy1 = ny - cy1;
            let dy2 = ny - cy2;
            let dy1_sq = dy1 * dy1;
            let dy2_sq = dy2 * dy2;

            for x in 0..cols {
                let ct = self.col_terms[x as usize];
                let v1 = ct.v1;
                let v2 = a_sin * ct.b_cos + a_cos * ct.b_sin;
                let d1 = (ct.dx1_sq + dy1_sq).sqrt();
                let d2 = (ct.dx2_sq + dy2_sq).sqrt();
                let v3 =
                    sin_lut[((d1 * 0.82 + phase3_bias) * SIN_LUT_SCALE) as usize & SIN_LUT_MASK];
                let v4 = sin_lut[((d2 * 0.74 + phase4) * SIN_LUT_SCALE) as usize & SIN_LUT_MASK];

                let raw = (v1 + v2 + v3 + v4) * 0.25;
                let energy = (0.5 + 0.5 * raw).clamp(0.0, 1.0);

                let dither = row_bayer[(x as usize) & 3] * 0.085;
                let dithered = (energy + dither).clamp(0.0, 1.0);
                let idx = ((dithered * ramp_max as f64).round() as usize).min(ramp_max);
                let ch = RAMP[idx];
                if ch == ' ' {
                    continue;
                }

                let mut color_phase = energy * 0.65 + (v1 - v3) * 0.14 + hue_scroll;
                if color_phase < 0.0 {
                    color_phase += 1.0;
                } else if color_phase >= 1.0 {
                    color_phase -= 1.0;
                }
                let lut_idx = ((color_phase * lut_max as f64) as usize).min(lut_max);

                let (fg, attrs) = if idx >= 8 {
                    (crest_fg, ATTR_BOLD)
                } else if idx >= 7 {
                    (cycle_lut[lut_idx], ATTR_BOLD)
                } else if idx >= 3 {
                    (cycle_lut[lut_idx], ATTR_NORMAL)
                } else {
                    (cycle_lut[lut_idx], ATTR_DIM)
                };

                surf.set_glyph(x, y, ch, Some(fg), attrs);
            }
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(PlasmaWave::new(palette)))
}
