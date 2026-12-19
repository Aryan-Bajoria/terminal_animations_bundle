use std::f64::consts::TAU;

use anim_core::{
    build_oklab_lut, hash2d, AirflowOpts, AnimError, Animation, AnimationMeta, Rgb, Surface,
    ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
};

pub const META: AnimationMeta = AnimationMeta {
    slug: "radar",
    title: "Telemetry Radar Sweep",
    description: "Rotating green/cyan radar beam sweeping across a coordinate grid, illuminating temporary blips that slowly decay in phosphor brightness.",
    modality: "ANSI Character Art",
    bundle: "matrixes",
    palettes: &["sonar", "tactical", "infrared"],
    palette_swatches: &[
        [(18, 122, 68), (56, 242, 168), (232, 255, 244)],
        [(24, 118, 164), (72, 232, 252), (255, 228, 146)],
        [(138, 42, 28), (252, 138, 54), (255, 242, 212)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

struct PaletteSpec {
    sweep: &'static [Rgb],
    beam_head: Rgb,
    grid: Rgb,
    bezel: Rgb,
    blip_hot: Rgb,
    blip_fade: &'static [Rgb],
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "tactical" => PaletteSpec {
            sweep: &[(12, 42, 68), (24, 118, 164), (72, 232, 252)],
            beam_head: (224, 252, 255),
            grid: (26, 68, 92),
            bezel: (48, 136, 174),
            blip_hot: (255, 236, 168),
            blip_fade: &[(32, 86, 118), (218, 152, 54), (255, 228, 146)],
        },
        "infrared" => PaletteSpec {
            sweep: &[(56, 18, 18), (158, 56, 28), (252, 154, 58)],
            beam_head: (255, 244, 218),
            grid: (78, 32, 24),
            bezel: (168, 72, 42),
            blip_hot: (255, 248, 228),
            blip_fade: &[(92, 30, 26), (228, 68, 58), (255, 198, 108)],
        },
        _ => PaletteSpec {
            sweep: &[(10, 44, 28), (18, 122, 68), (56, 242, 168)],
            beam_head: (232, 255, 244),
            grid: (20, 74, 48),
            bezel: (40, 156, 102),
            blip_hot: (242, 255, 246),
            blip_fade: &[(16, 68, 42), (48, 224, 138), (192, 255, 218)],
        },
    }
}

#[derive(Clone, Copy)]
struct BlipSpec {
    r_frac: f64,
    base_theta: f64,
    ang_speed: f64,
    radial_phase: f64,
    tag: [char; 2],
}

struct Layout {
    cols: usize,
    rows: usize,
    blips: [BlipSpec; 9],
}

fn build_layout(cols_u: usize, rows_u: usize) -> Layout {
    let tag_prefixes = ['A', 'B', 'C', 'K', 'M', 'R', 'T', 'V', 'X'];
    let mut blips = [BlipSpec {
        r_frac: 0.5,
        base_theta: 0.0,
        ang_speed: 0.05,
        radial_phase: 0.0,
        tag: ['T', '0'],
    }; 9];

    for (i, blip) in blips.iter_mut().enumerate() {
        let ii = i as i32;
        let r_frac = 0.24 + hash2d(ii, 11, 313) * 0.64;
        let base_theta = (i as f64 / 9.0) * TAU + hash2d(ii, 23, 313) * 0.45;
        let ang_speed = (hash2d(ii, 37, 313) - 0.5) * 0.14;
        let radial_phase = hash2d(ii, 47, 313) * TAU;
        let digit = char::from_digit((i as u32 + 1) % 10, 10).unwrap_or('1');
        *blip = BlipSpec {
            r_frac,
            base_theta,
            ang_speed,
            radial_phase,
            tag: [tag_prefixes[i], digit],
        };
    }

    Layout {
        cols: cols_u,
        rows: rows_u,
        blips,
    }
}

#[inline]
fn draw_3digits(surf: &mut Surface, x: i32, y: i32, val: i32, fg: Rgb, attrs: u8) {
    let v = val.rem_euclid(1000);
    let d2 = char::from_digit((v / 100) as u32, 10).unwrap_or('0');
    let d1 = char::from_digit(((v / 10) % 10) as u32, 10).unwrap_or('0');
    let d0 = char::from_digit((v % 10) as u32, 10).unwrap_or('0');
    surf.set_glyph(x, y, d2, Some(fg), attrs);
    surf.set_glyph(x + 1, y, d1, Some(fg), attrs);
    surf.set_glyph(x + 2, y, d0, Some(fg), attrs);
}

struct TelemetryRadar {
    sweep_lut: Vec<Rgb>,
    blip_lut: Vec<Rgb>,
    beam_head: Rgb,
    grid_fg: Rgb,
    bezel_fg: Rgb,
    blip_hot: Rgb,
    cached_layout: Option<Layout>,
}

impl TelemetryRadar {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        Self {
            sweep_lut: build_oklab_lut(spec.sweep, 48),
            blip_lut: build_oklab_lut(spec.blip_fade, 48),
            beam_head: spec.beam_head,
            grid_fg: spec.grid,
            bezel_fg: spec.bezel,
            blip_hot: spec.blip_hot,
            cached_layout: None,
        }
    }
}

impl Animation for TelemetryRadar {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 12 || surf.rows < 6 {
            return;
        }

        let cols_u = surf.cols;
        let rows_u = surf.rows;
        let layout = match &self.cached_layout {
            Some(l) if l.cols == cols_u && l.rows == rows_u => l,
            _ => self.cached_layout.insert(build_layout(cols_u, rows_u)),
        };

        let cols = cols_u as i32;
        let rows = rows_u as i32;
        let cx = cols as f64 * 0.5;
        let cy = rows as f64 * 0.5;
        let cx_i = cx.round() as i32;
        let cy_i = cy.round() as i32;

        // Aspect ratio correction so circle looks truly circular in terminal cells
        let aspect_x = 0.52;
        let radius = ((cols as f64 * aspect_x * 0.45).min(rows as f64 * 0.44)).max(4.5);

        let sweep_speed = 1.65;
        let sweep_angle = (t * sweep_speed - std::f64::consts::FRAC_PI_2).rem_euclid(TAU);

        let s_max = self.sweep_lut.len() - 1;
        let b_max = self.blip_lut.len() - 1;

        // Layer 1 & 2: Coordinate grid, range rings, bezel, and rotating sweep phosphor wedge
        for y in 0..rows {
            let dy = y as f64 - cy;
            for x in 0..cols {
                let dx = (x as f64 - cx) * aspect_x;
                let r = dx.hypot(dy);
                if r > radius + 0.65 {
                    continue;
                }

                let cell_angle = dy.atan2(dx).rem_euclid(TAU);
                let lag = (sweep_angle - cell_angle).rem_euclid(TAU);

                let on_bezel = (r - radius).abs() < 0.52;
                let on_ring1 = (r - radius * 0.34).abs() < 0.36;
                let on_ring2 = (r - radius * 0.68).abs() < 0.36;
                let on_cross = x == cx_i || y == cy_i;
                let on_grid = (x - cx_i).rem_euclid(6) == 0 && (y - cy_i).rem_euclid(3) == 0;

                // Rotating radar sweep line + decaying angular wedge
                if r <= radius + 0.1 && r >= 0.6 && lag < 0.09 {
                    let adx = dx.abs();
                    let ady = dy.abs();
                    let beam_ch = if adx < 0.35 * ady {
                        '│'
                    } else if ady < 0.35 * adx {
                        '─'
                    } else if (dx > 0.0 && dy > 0.0) || (dx < 0.0 && dy < 0.0) {
                        '\\'
                    } else {
                        '/'
                    };
                    surf.set_glyph(x, y, beam_ch, Some(self.beam_head), ATTR_BOLD);
                    continue;
                }

                let wedge_span = 1.15;
                if r <= radius - 0.3 && r >= 0.8 && lag < wedge_span {
                    let w = (1.0 - lag / wedge_span).powf(2.1);
                    let s_idx = ((w * s_max as f64) as usize).min(s_max);
                    let fg = self.sweep_lut[s_idx];
                    let ch = if on_ring1 || on_ring2 {
                        '·'
                    } else if w > 0.62 {
                        '▒'
                    } else if w > 0.32 {
                        '░'
                    } else if w > 0.14 {
                        ':'
                    } else {
                        '·'
                    };
                    let attr = if w > 0.45 { ATTR_NORMAL } else { ATTR_DIM };
                    surf.set_glyph(x, y, ch, Some(fg), attr);
                    continue;
                }

                // Static coordinate substrate
                if on_bezel {
                    let ch = if x == cx_i && y < cy_i {
                        'N'
                    } else if x == cx_i && y > cy_i {
                        'S'
                    } else if y == cy_i && x > cx_i {
                        'E'
                    } else if y == cy_i && x < cx_i {
                        'W'
                    } else if (cell_angle * 12.0 / TAU).fract() < 0.18 {
                        '∘'
                    } else {
                        '·'
                    };
                    let is_cardinal = ch == 'N' || ch == 'S' || ch == 'E' || ch == 'W';
                    surf.set_glyph(
                        x,
                        y,
                        ch,
                        Some(if is_cardinal {
                            self.beam_head
                        } else {
                            self.bezel_fg
                        }),
                        if is_cardinal { ATTR_BOLD } else { ATTR_NORMAL },
                    );
                } else if x == cx_i && y == cy_i {
                    surf.set_glyph(x, y, '┼', Some(self.bezel_fg), ATTR_NORMAL);
                } else if on_cross {
                    let ch = if x == cx_i { '│' } else { '─' };
                    surf.set_glyph(x, y, ch, Some(self.grid_fg), ATTR_DIM);
                } else if on_ring1 || on_ring2 {
                    surf.set_glyph(x, y, '·', Some(self.grid_fg), ATTR_DIM);
                } else if on_grid {
                    surf.set_glyph(x, y, '+', Some(self.grid_fg), ATTR_DIM);
                }
            }
        }

        // Layer 3: Telemetry blips illuminated by sweep and decaying slowly
        for blip in &layout.blips {
            let br = radius * (blip.r_frac + 0.04 * (t * 0.45 + blip.radial_phase).sin());
            let btheta = (blip.base_theta + t * blip.ang_speed).rem_euclid(TAU);

            let bx = (cx + (br * btheta.cos()) / aspect_x).round() as i32;
            let by = (cy + br * btheta.sin()).round() as i32;

            let blip_lag = (sweep_angle - btheta).rem_euclid(TAU);
            let decay = (-blip_lag * 0.72).exp();
            if decay <= 0.07 {
                continue;
            }

            let (ch, fg, attr) = if decay > 0.76 {
                ('◉', self.blip_hot, ATTR_BOLD)
            } else if decay > 0.46 {
                let idx = ((decay * b_max as f64) as usize).min(b_max);
                ('◈', self.blip_lut[idx], ATTR_BOLD)
            } else if decay > 0.22 {
                let idx = ((decay * b_max as f64) as usize).min(b_max);
                ('○', self.blip_lut[idx], ATTR_NORMAL)
            } else {
                let idx = ((decay * b_max as f64) as usize).min(b_max);
                ('·', self.blip_lut[idx], ATTR_DIM)
            };

            surf.set_glyph(bx, by, ch, Some(fg), attr);

            // Ping ring right after sweep strikes a blip
            if blip_lag < 0.34 {
                let ring_fg = self.blip_lut[b_max];
                for &(ox, oy, rch) in &[(1, 0, '·'), (-1, 0, '·'), (0, 1, '·'), (0, -1, '·')] {
                    surf.set_glyph(bx + ox, by + oy, rch, Some(ring_fg), ATTR_NORMAL);
                }
            }

            // Target ID tag when recently swept
            if decay > 0.38 && cols >= 60 {
                let tag_fg = self.blip_lut[((decay * b_max as f64) as usize).min(b_max)];
                let tag_attr = if decay > 0.72 { ATTR_NORMAL } else { ATTR_DIM };
                if bx + 3 < cols {
                    surf.set_glyph(bx + 2, by, blip.tag[0], Some(tag_fg), tag_attr);
                    surf.set_glyph(bx + 3, by, blip.tag[1], Some(tag_fg), tag_attr);
                }
            }
        }

        // Layer 4: Minimal corner telemetry HUD on spacious screens (100% transparent bg)
        if cols >= 74 && rows >= 18 {
            let azm_deg = ((sweep_angle + std::f64::consts::FRAC_PI_2).rem_euclid(TAU) * 360.0
                / TAU)
                .round() as i32;
            surf.draw_text(
                2,
                1,
                "RADAR // TELEMETRY",
                Some(self.bezel_fg),
                None,
                ATTR_BOLD,
            );
            surf.draw_text(2, 2, "AZM ", Some(self.grid_fg), None, ATTR_DIM);
            draw_3digits(surf, 6, 2, azm_deg, self.beam_head, ATTR_BOLD);
            surf.set_glyph(9, 2, '°', Some(self.bezel_fg), ATTR_NORMAL);

            let rx = cols - 15;
            surf.draw_text(
                rx,
                1,
                "SWP  15.8 RPM",
                Some(self.bezel_fg),
                None,
                ATTR_NORMAL,
            );
            surf.draw_text(rx, 2, "RNG  16.0 KM", Some(self.grid_fg), None, ATTR_DIM);

            surf.draw_text(
                2,
                rows - 2,
                "TRK  09 ACTIVE",
                Some(self.bezel_fg),
                None,
                ATTR_NORMAL,
            );
            surf.draw_text(
                rx,
                rows - 2,
                "GAIN  +12 dB",
                Some(self.grid_fg),
                None,
                ATTR_DIM,
            );
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(TelemetryRadar::new(palette)))
}
