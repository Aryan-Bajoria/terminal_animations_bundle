use anim_core::{
    build_oklab_lut, AirflowOpts, AnimError, Animation, AnimationMeta, Rgb, Surface, ATTR_BOLD,
    ATTR_DIM, ATTR_NORMAL, BAYER4,
};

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

struct PlasmaWave {
    cycle_lut: Vec<Rgb>,
    crest_fg: Rgb,
}

impl PlasmaWave {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        Self {
            cycle_lut: build_oklab_lut(spec.cycle, 96),
            crest_fg: spec.crest,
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
        let ramp_max = RAMP.len() - 1;
        let hue_scroll = t * 0.16;

        for y in 0..rows {
            let ny = (y as f64 - half_h) * scale;
            let row_bayer = BAYER4[(y as usize) & 3];
            for x in 0..cols {
                let nx = (x as f64 - half_w) * 0.52 * scale;

                let v1 = (nx * 0.55 + t * 1.45).sin();
                let v2 = (ny * 0.62 - t * 1.18 + (nx * 0.25 + t * 0.4).sin() * 0.7).sin();
                let d1 = (nx - cx1).hypot(ny - cy1);
                let d2 = (nx - cx2).hypot(ny - cy2);
                let v3 = (d1 * 0.82 - t * 2.15).sin();
                let v4 = (d2 * 0.74 + t * 1.65).sin();

                let raw = (v1 + v2 + v3 + v4) * 0.25;
                let energy = (0.5 + 0.5 * raw).clamp(0.0, 1.0);

                let dither = row_bayer[(x as usize) & 3] * 0.085;
                let dithered = (energy + dither).clamp(0.0, 1.0);
                let idx = ((dithered * ramp_max as f64).round() as usize).min(ramp_max);
                let ch = RAMP[idx];
                if ch == ' ' {
                    continue;
                }

                let color_phase = (energy * 0.65 + (v1 - v3) * 0.14 + hue_scroll).rem_euclid(1.0);
                let lut_idx = ((color_phase * (lut_len - 1) as f64) as usize).min(lut_len - 1);

                let (fg, attrs) = if idx >= 8 {
                    (self.crest_fg, ATTR_BOLD)
                } else if idx >= 7 {
                    (self.cycle_lut[lut_idx], ATTR_BOLD)
                } else if idx >= 3 {
                    (self.cycle_lut[lut_idx], ATTR_NORMAL)
                } else {
                    (self.cycle_lut[lut_idx], ATTR_DIM)
                };

                surf.set_glyph(x, y, ch, Some(fg), attrs);
            }
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(PlasmaWave::new(palette)))
}
