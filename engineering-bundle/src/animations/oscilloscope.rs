use std::f64::consts::PI;

use anim_core::{
    braille_char, build_oklab_lut, ease_in_out_cubic, lerp_rgb, AirflowOpts, AnimError, Animation,
    AnimationMeta, BoxStyle, Rgb, Surface, BRAILLE_BIT,
};

pub const META: AnimationMeta = AnimationMeta {
    slug: "scope",
    title: "Phosphor Lissajous & Harmonic Oscilloscope",
    description: "Phosphor CRT Lissajous harmonic oscilloscope in 2x4 Braille with exponential persistence decay, live CH1/CH2 traces, FFT spectrum, and phasor telemetry.",
    modality: "ANSI Braille + Character Art",
    bundle: "engineering",
    palettes: &["phosphor", "amber", "ice"],
    palette_swatches: &[
        [(22, 138, 64), (82, 236, 138), (96, 242, 206)],
        [(168, 86, 14), (246, 172, 42), (255, 136, 72)],
        [(24, 140, 198), (110, 234, 252), (152, 176, 255)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

struct PaletteSpec {
    stops: [Rgb; 4],
    ch2_tint: Rgb,
    phosphor_code: &'static str,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "amber" => PaletteSpec {
            stops: [(58, 26, 6), (168, 86, 14), (246, 172, 42), (255, 242, 198)],
            ch2_tint: (255, 136, 72),
            phosphor_code: "P3 AMBER CRT",
        },
        "ice" => PaletteSpec {
            stops: [
                (16, 46, 84),
                (24, 140, 198),
                (110, 234, 252),
                (238, 252, 255),
            ],
            ch2_tint: (152, 176, 255),
            phosphor_code: "P11 ICE CYAN",
        },
        _ => PaletteSpec {
            stops: [(10, 48, 22), (22, 138, 64), (82, 236, 138), (226, 255, 238)],
            ch2_tint: (96, 242, 206),
            phosphor_code: "P31 PHOSPHOR",
        },
    }
}

const RATIOS: [(i32, i32); 5] = [(1, 2), (2, 3), (3, 4), (3, 5), (4, 5)];
const STAGE_DURATION: f64 = 3.2;
const DWELL_DURATION: f64 = 2.3;
const MORPH_DURATION: f64 = 0.9;
const BEAM_OMEGA: f64 = 3.4;
const TRAIL_SPAN: f64 = 2.25 * PI;
const CURVE_SAMPLES: usize = 280;

const BARS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
const PH_ARROWS: [char; 8] = ['→', '↗', '↑', '↖', '←', '↙', '↓', '↘'];
const DIAL_CHARS: [char; 8] = ['↑', '↗', '→', '↘', '↓', '↙', '←', '↖'];

#[derive(Clone, Copy, PartialEq, Eq)]
enum LayoutMode {
    Split,
    Stacked,
    Minimal,
}

struct ScopeLayout {
    cols: usize,
    rows: usize,
    bx: i32,
    by: i32,
    bw: i32,
    bh: i32,
    iy0: i32,
    ih: i32,
    mode: LayoutMode,
    scope_x: i32,
    scope_y: i32,
    scope_w: i32,
    scope_h: i32,
    sub_w: i32,
    sub_h: i32,
    half_px: f64,
    scx: i32,
    scy: i32,
    gx: i32,
    gy: i32,
    div_x: i32,
    panel_x: i32,
    panel_inner_w: i32,
    wave_w: i32,
    wave_h: i32,
    scope_mask: Vec<u8>,
    scope_energy: Vec<f64>,
    scope_touched: Vec<usize>,
    wave_mask: Vec<u8>,
    wave_energy: Vec<f64>,
    wave_touched: Vec<usize>,
}

impl ScopeLayout {
    fn new(cols: usize, rows: usize) -> Self {
        let cols_i = cols as i32;
        let rows_i = rows as i32;
        let (bx, by, bw, bh) = if cols_i >= 76 && rows_i >= 22 {
            let bx = if cols_i < 96 { 1 } else { 2 };
            let by = if rows_i < 26 { 0 } else { 1 };
            (bx, by, cols_i - 2 * bx, rows_i - 2 * by)
        } else {
            (0, 0, cols_i, rows_i)
        };

        let ix0 = bx + 1;
        let iy0 = by + 1;
        let iw = (bw - 2).max(10);
        let ih = (bh - 2).max(6);

        let (
            mode,
            scope_w,
            scope_h,
            scope_x,
            scope_y,
            div_x,
            panel_x,
            panel_inner_w,
            wave_w,
            wave_h,
        ) = if iw >= 66 && ih >= 16 {
            let panel_w = ((iw as f64 * 0.33) as i32).clamp(27, 34);
            let scope_w = iw - panel_w - 1;
            let div_x = ix0 + scope_w;
            let panel_x = div_x + 2;
            let panel_inner_w = (panel_w - 2).max(12);
            let wave_w = panel_inner_w.max(12);
            let wave_h = if ih >= 26 { 5 } else { 4 };
            (
                LayoutMode::Split,
                scope_w,
                ih,
                ix0,
                iy0,
                div_x,
                panel_x,
                panel_inner_w,
                wave_w,
                wave_h,
            )
        } else if ih >= 13 && iw >= 34 {
            let panel_inner_w = (iw - 2).max(12);
            let wave_w = ((panel_inner_w - 4) / 2).max(10);
            (
                LayoutMode::Stacked,
                iw,
                ih - 4,
                ix0,
                iy0,
                -1,
                ix0 + 1,
                panel_inner_w,
                wave_w,
                2,
            )
        } else {
            (
                LayoutMode::Minimal,
                iw,
                (ih - 1).max(4),
                ix0,
                iy0,
                -1,
                ix0 + 1,
                (iw - 2).max(8),
                0,
                0,
            )
        };

        let sub_w = scope_w * 2;
        let sub_h = scope_h * 4;
        let half_px = ((sub_w - 8).min(sub_h - 8) as f64 * 0.45).max(6.0);

        let scx = scope_x + scope_w / 2;
        let scy = scope_y + scope_h / 2;
        let gx = ((half_px * 0.5).round() as i32).min(scope_w / 2 - 2).max(4);
        let gy = ((half_px * 0.25).round() as i32)
            .min(scope_h / 2 - 1)
            .max(2);

        let scope_len = (scope_w * scope_h) as usize;
        let wave_len = (wave_w * wave_h.max(1)).max(1) as usize;

        Self {
            cols,
            rows,
            bx,
            by,
            bw,
            bh,
            iy0,
            ih,
            mode,
            scope_x,
            scope_y,
            scope_w,
            scope_h,
            sub_w,
            sub_h,
            half_px,
            scx,
            scy,
            gx,
            gy,
            div_x,
            panel_x,
            panel_inner_w,
            wave_w,
            wave_h,
            scope_mask: vec![0; scope_len],
            scope_energy: vec![0.0; scope_len],
            scope_touched: Vec::new(),
            wave_mask: vec![0; wave_len],
            wave_energy: vec![0.0; wave_len],
            wave_touched: Vec::new(),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn plot_braille_segment(
    mask_buf: &mut [u8],
    energy_buf: &mut [f64],
    touched: &mut Vec<usize>,
    w_cells: i32,
    h_cells: i32,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    energy: f64,
) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let steps = dx.abs().max(dy.abs()).min(18);
    if steps <= 0 {
        let cx = x1 >> 1;
        let cy = y1 >> 2;
        if cx >= 0 && cx < w_cells && cy >= 0 && cy < h_cells {
            let idx = (cy * w_cells + cx) as usize;
            if mask_buf[idx] == 0 {
                touched.push(idx);
            }
            mask_buf[idx] |= BRAILLE_BIT[(y1 & 3) as usize][(x1 & 1) as usize];
            if energy > energy_buf[idx] {
                energy_buf[idx] = energy;
            }
        }
        return;
    }

    let inv_steps = 1.0 / steps as f64;
    for s in 1..=steps {
        let frac = s as f64 * inv_steps;
        let px = (x0 as f64 + dx as f64 * frac + 0.5) as i32;
        let py = (y0 as f64 + dy as f64 * frac + 0.5) as i32;
        let cx = px >> 1;
        let cy = py >> 2;
        if cx >= 0 && cx < w_cells && cy >= 0 && cy < h_cells {
            let idx = (cy * w_cells + cx) as usize;
            if mask_buf[idx] == 0 {
                touched.push(idx);
            }
            mask_buf[idx] |= BRAILLE_BIT[(py & 3) as usize][(px & 1) as usize];
            if energy > energy_buf[idx] {
                energy_buf[idx] = energy;
            }
        }
    }
}

fn take_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

struct OscilloscopeAnim {
    phosphor_code: &'static str,
    lut: Vec<Rgb>,
    ch2_lut: Vec<Rgb>,
    head_fg: Rgb,
    label_fg: Rgb,
    bezel_fg: Rgb,
    grat_fg: Rgb,
    dim_text_fg: Rgb,
    cache: Option<ScopeLayout>,
}

impl OscilloscopeAnim {
    fn draw_graticule(&self, surf: &mut Surface, cfg: &ScopeLayout) {
        let scx = cfg.scx;
        let scy = cfg.scy;
        let gx = cfg.gx;
        let gy = cfg.gy;
        let step_x = if gx >= 18 { 6 } else { 4 };
        let step_y = if gy >= 9 { 3 } else { 2 };

        let mut dx = -gx;
        while dx <= gx {
            if dx != 0 {
                let glyph = if dx.abs() % step_x == 0 { '+' } else { '·' };
                surf.set_glyph(scx + dx, scy, glyph, Some(self.grat_fg), 2);
            }
            dx += 2;
        }

        for dy in -gy..=gy {
            if dy != 0 {
                let glyph = if dy.abs() % step_y == 0 { '+' } else { '·' };
                surf.set_glyph(scx, scy + dy, glyph, Some(self.grat_fg), 2);
            }
        }

        surf.set_glyph(scx, scy, '┼', Some(self.grat_fg), 2);

        let x_l = (scx - gx - 1).max(cfg.scope_x + 1);
        let x_r = (scx + gx + 1).min(cfg.scope_x + cfg.scope_w - 2);
        let y_t = (scy - gy - 1).max(cfg.scope_y + 1);
        let y_b = (scy + gy + 1).min(cfg.scope_y + cfg.scope_h - 2);
        surf.set_glyph(x_l, y_t, '┌', Some(self.grat_fg), 2);
        surf.set_glyph(x_r, y_t, '┐', Some(self.grat_fg), 2);
        surf.set_glyph(x_l, y_b, '└', Some(self.grat_fg), 2);
        surf.set_glyph(x_r, y_b, '┘', Some(self.grat_fg), 2);

        for sx in [-gx / 2, gx / 2] {
            for sy in [-gy / 2, gy / 2] {
                surf.set_glyph(scx + sx, scy + sy, '·', Some(self.grat_fg), 2);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_waveform_strip(
        surf: &mut Surface,
        w_mask: &mut [u8],
        w_energy: &mut [f64],
        w_touched: &mut Vec<usize>,
        grat_fg: Rgb,
        head_fg: Rgb,
        wx: i32,
        wy: i32,
        ww: i32,
        wh: i32,
        freq: f64,
        phase: f64,
        t: f64,
        wave_lut: &[Rgb],
        sweep_speed: f64,
    ) {
        if ww < 8 || wh < 2 {
            return;
        }
        for &idx in w_touched.iter() {
            w_mask[idx] = 0;
            w_energy[idx] = 0.0;
        }
        w_touched.clear();

        let mid_row = wy + wh / 2;
        for x in (wx..(wx + ww)).step_by(2) {
            surf.set_glyph(x, mid_row, '·', Some(grat_fg), 2);
        }

        let sub_w = ww * 2;
        let sub_h = wh * 4;
        let sweep_x = (t * sweep_speed).rem_euclid(1.0);
        let sweep_px = (sweep_x * (sub_w - 1) as f64 + 0.5) as i32;
        let mut sweep_py = 0;

        let inv_span = 1.0 / (sub_w - 1).max(1) as f64;
        let mut prev_px = 0;
        let mut prev_py = 0;
        for px in 0..sub_w {
            let xn = px as f64 * inv_span;
            let age = (sweep_x - xn).rem_euclid(1.0);
            let energy = (-age * 2.15).exp();
            let val = (freq * (xn * 4.0 * PI) + phase).sin();
            let py = (((0.5 - 0.41 * val) * (sub_h - 1) as f64 + 0.5) as i32).clamp(0, sub_h - 1);

            if px == 0 {
                prev_px = px;
                prev_py = py;
                plot_braille_segment(w_mask, w_energy, w_touched, ww, wh, px, py, px, py, energy);
            } else {
                plot_braille_segment(
                    w_mask, w_energy, w_touched, ww, wh, prev_px, prev_py, px, py, energy,
                );
                prev_px = px;
                prev_py = py;
            }
            if px == sweep_px {
                sweep_py = py;
            }
        }

        let w_max = wave_lut.len() - 1;
        for &idx in w_touched.iter() {
            let mask = w_mask[idx];
            if mask == 0 {
                continue;
            }
            let e = w_energy[idx];
            let (attrs, fg) = if e >= 0.78 {
                (1u8, wave_lut[((e * w_max as f64) as usize).min(w_max)])
            } else if e >= 0.34 {
                (0u8, wave_lut[((e * w_max as f64) as usize).min(w_max)])
            } else {
                (
                    2u8,
                    wave_lut[((e * 1.15 * w_max as f64) as usize).max(2).min(w_max)],
                )
            };
            let cx = wx + (idx as i32 % ww);
            let cy = wy + (idx as i32 / ww);
            surf.set_glyph(cx, cy, braille_char(mask), Some(fg), attrs);
        }

        let hx = wx + (sweep_px >> 1);
        let hy = wy + (sweep_py >> 2);
        surf.set_glyph(hx, hy, '●', Some(head_fg), 1);
    }
}

impl Animation for OscilloscopeAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        let cols = surf.cols;
        let rows = surf.rows;

        if self
            .cache
            .as_ref()
            .is_none_or(|c| c.cols != cols || c.rows != rows)
        {
            self.cache = Some(ScopeLayout::new(cols, rows));
        }

        let max_idx = self.lut.len() - 1;
        let ch2_max = self.ch2_lut.len() - 1;

        let n_ratios = RATIOS.len();
        let stage_pos = (t / STAGE_DURATION).rem_euclid(n_ratios as f64);
        let idx0 = (stage_pos as usize) % n_ratios;
        let idx1 = (idx0 + 1) % n_ratios;
        let local_t = (stage_pos - idx0 as f64) * STAGE_DURATION;
        let morph = if local_t <= DWELL_DURATION {
            0.0
        } else {
            ease_in_out_cubic((local_t - DWELL_DURATION) / MORPH_DURATION)
        };

        let (a0, b0) = RATIOS[idx0];
        let (a1, b1) = RATIOS[idx1];
        let a = a0 as f64 + (a1 - a0) as f64 * morph;
        let b = b0 as f64 + (b1 - b0) as f64 * morph;
        let delta = t * 0.68 + 0.14 * (t * 0.37).sin();

        let mut cfg = match self.cache.take() {
            Some(c) if c.cols == cols && c.rows == rows => c,
            _ => ScopeLayout::new(cols, rows),
        };

        // 1. Rounded instrument bezel on native transparent background
        surf.draw_box(
            cfg.bx,
            cfg.by,
            cfg.bw,
            cfg.bh,
            Some(self.bezel_fg),
            None,
            2,
            BoxStyle::Rounded,
            false,
        );

        if cfg.bw >= 34 {
            surf.draw_text(
                cfg.bx + 2,
                cfg.by,
                " CRT-2026 · XY SCOPE ",
                Some(self.label_fg),
                None,
                0,
            );
        }
        let trig_pulse = (((t * 3.2) as i32) & 1) == 0;
        let trig_badge = if trig_pulse {
            " ● TRIG AUTO "
        } else {
            " ○ TRIG AUTO "
        };
        let trig_len = trig_badge.chars().count() as i32;
        if cfg.bw >= 52 {
            surf.draw_text(
                cfg.bx + cfg.bw - trig_len - 2,
                cfg.by,
                trig_badge,
                Some(if trig_pulse {
                    self.head_fg
                } else {
                    self.dim_text_fg
                }),
                None,
                if trig_pulse { 1 } else { 2 },
            );
        }

        if cfg.bw >= 44 && cfg.bh >= 12 {
            let footer = format!(" {} · 2x4 BRAILLE ", self.phosphor_code);
            surf.draw_text(
                cfg.bx + 2,
                cfg.by + cfg.bh - 1,
                &footer,
                Some(self.dim_text_fg),
                None,
                2,
            );
        }

        // 2. Graticule inside X-Y CRT viewport
        self.draw_graticule(surf, &cfg);

        // 3. Primary Braille 2x4 Lissajous phosphor trace with exponential persistence
        for &idx in &cfg.scope_touched {
            cfg.scope_mask[idx] = 0;
            cfg.scope_energy[idx] = 0.0;
        }
        cfg.scope_touched.clear();

        let center_px = cfg.sub_w as f64 * 0.5;
        let center_py = cfg.sub_h as f64 * 0.5;
        let u_head = t * BEAM_OMEGA;

        let mut prev_px = 0;
        let mut prev_py = 0;
        let mut head_px = 0;
        let mut head_py = 0;

        for i in 0..=CURVE_SAMPLES {
            let age = 1.0 - (i as f64 / CURVE_SAMPLES as f64);
            let u = u_head - age * TRAIL_SPAN;
            let energy = (-age * 2.75).exp();

            let px = (center_px + (a * u + delta).sin() * cfg.half_px + 0.5) as i32;
            let py = (center_py + (b * u).sin() * cfg.half_px + 0.5) as i32;

            if i == 0 {
                prev_px = px;
                prev_py = py;
                plot_braille_segment(
                    &mut cfg.scope_mask,
                    &mut cfg.scope_energy,
                    &mut cfg.scope_touched,
                    cfg.scope_w,
                    cfg.scope_h,
                    px,
                    py,
                    px,
                    py,
                    energy,
                );
            } else {
                plot_braille_segment(
                    &mut cfg.scope_mask,
                    &mut cfg.scope_energy,
                    &mut cfg.scope_touched,
                    cfg.scope_w,
                    cfg.scope_h,
                    prev_px,
                    prev_py,
                    px,
                    py,
                    energy,
                );
                prev_px = px;
                prev_py = py;
            }
            if i == CURVE_SAMPLES {
                head_px = px;
                head_py = py;
            }
        }

        for &idx in &cfg.scope_touched {
            let mask = cfg.scope_mask[idx];
            if mask == 0 {
                continue;
            }
            let e = cfg.scope_energy[idx];
            let (attrs, fg) = if e >= 0.76 {
                (
                    1u8,
                    self.lut[((e.clamp(0.0, 1.0) * max_idx as f64) as usize).min(max_idx)],
                )
            } else if e >= 0.30 {
                (
                    0u8,
                    self.lut[((e.clamp(0.0, 1.0) * max_idx as f64) as usize).min(max_idx)],
                )
            } else {
                (
                    2u8,
                    self.lut[(((e * 1.2).clamp(0.0, 1.0) * max_idx as f64) as usize)
                        .max(2)
                        .min(max_idx)],
                )
            };
            let cx = cfg.scope_x + (idx as i32 % cfg.scope_w);
            let cy = cfg.scope_y + (idx as i32 / cfg.scope_w);
            surf.set_glyph(cx, cy, braille_char(mask), Some(fg), attrs);
        }

        let beam_cx = cfg.scope_x + (head_px >> 1);
        let beam_cy = cfg.scope_y + (head_py >> 2);
        if beam_cx >= cfg.scope_x
            && beam_cx < cfg.scope_x + cfg.scope_w
            && beam_cy >= cfg.scope_y
            && beam_cy < cfg.scope_y + cfg.scope_h
        {
            surf.set_glyph(beam_cx, beam_cy, '✦', Some(self.head_fg), 1);
        }

        // 4. Side Telemetry Panel / Bottom CH1-CH2 Trace Strip
        let deg = (delta.to_degrees()).rem_euclid(360.0);
        let ratio_str = if morph < 0.05 {
            format!("{a0}:{b0}")
        } else {
            format!("{a0}:{b0}→{a1}:{b1}")
        };

        match cfg.mode {
            LayoutMode::Split => {
                let div_x = cfg.div_x;
                let px0 = cfg.panel_x;
                let pw = cfg.panel_inner_w;
                let pw_u = pw.max(0) as usize;
                let wave_w = cfg.wave_w;
                let wave_h = cfg.wave_h;

                surf.set_glyph(div_x, cfg.by, '┬', Some(self.bezel_fg), 2);
                surf.set_glyph(div_x, cfg.by + cfg.bh - 1, '┴', Some(self.bezel_fg), 2);
                for y in cfg.iy0..(cfg.iy0 + cfg.ih) {
                    surf.set_glyph(div_x, y, '│', Some(self.bezel_fg), 2);
                }

                let bar_pos = if morph > 0.0 {
                    (morph * 4.0).round() as usize
                } else {
                    0
                };
                let bar: String = (0..5)
                    .map(|k| if k == bar_pos { '●' } else { '─' })
                    .collect();
                let sep_line: String = "─".repeat(pw_u);

                if cfg.ih >= 26 {
                    surf.draw_text(
                        px0,
                        cfg.iy0,
                        &take_chars("HARMONIC X-Y ANALYZER", pw_u),
                        Some(self.label_fg),
                        None,
                        1,
                    );
                    let r_pad = {
                        let c_len = ratio_str.chars().count();
                        if c_len < 7 {
                            format!("{ratio_str}{}", " ".repeat(7 - c_len))
                        } else {
                            ratio_str.clone()
                        }
                    };
                    surf.draw_text(
                        px0,
                        cfg.iy0 + 1,
                        &take_chars(&format!("RATIO {r_pad} {bar}"), pw_u),
                        Some(if morph > 0.02 {
                            self.head_fg
                        } else {
                            self.label_fg
                        }),
                        None,
                        0,
                    );
                    surf.draw_text(
                        px0,
                        cfg.iy0 + 2,
                        &take_chars(&format!("Δφ {deg:5.1}°  ω {a:.2}:{b:.2}"), pw_u),
                        Some(self.dim_text_fg),
                        None,
                        0,
                    );
                    surf.draw_text(px0, cfg.iy0 + 3, &sep_line, Some(self.bezel_fg), None, 2);

                    let ch1_y = cfg.iy0 + 4;
                    surf.draw_text(
                        px0,
                        ch1_y,
                        &take_chars(&format!("CH1 X(t)  1V  {a:4.2}kHz"), pw_u),
                        Some(self.label_fg),
                        None,
                        0,
                    );
                    Self::draw_waveform_strip(
                        surf,
                        &mut cfg.wave_mask,
                        &mut cfg.wave_energy,
                        &mut cfg.wave_touched,
                        self.grat_fg,
                        self.head_fg,
                        px0,
                        ch1_y + 1,
                        wave_w,
                        wave_h,
                        a,
                        delta,
                        t,
                        &self.lut,
                        0.58,
                    );

                    let ch2_y = ch1_y + 1 + wave_h;
                    surf.draw_text(
                        px0,
                        ch2_y,
                        &take_chars(&format!("CH2 Y(t)  1V  {b:4.2}kHz"), pw_u),
                        Some(self.ch2_lut[self.ch2_lut.len() - 4]),
                        None,
                        0,
                    );
                    Self::draw_waveform_strip(
                        surf,
                        &mut cfg.wave_mask,
                        &mut cfg.wave_energy,
                        &mut cfg.wave_touched,
                        self.grat_fg,
                        self.head_fg,
                        px0,
                        ch2_y + 1,
                        wave_w,
                        wave_h,
                        b,
                        0.0,
                        t,
                        &self.ch2_lut,
                        0.58,
                    );

                    let foot_y = cfg.iy0 + cfg.ih - 3;
                    let mut cur_y = ch2_y + 1 + wave_h;
                    let mut avail = (foot_y - 1) - cur_y;

                    let x_inst = (a * u_head + delta).sin();
                    let y_inst = (b * u_head).sin();
                    let vx_inst = a * (a * u_head + delta).cos();
                    let vy_inst = b * (b * u_head).cos();
                    let vel_mag = vx_inst.hypot(vy_inst);

                    // Module A: Live FFT Harmonic Spectrum Analyzer
                    if avail >= 6 {
                        surf.draw_text(px0, cur_y, &sep_line, Some(self.bezel_fg), None, 2);
                        cur_y += 1;
                        let peak_db = -3.2 + 1.4 * (t * 2.1).sin();
                        surf.draw_text(
                            px0,
                            cur_y,
                            &take_chars(&format!("FFT SPECTRUM  PK {peak_db:+4.1}dB"), pw_u),
                            Some(self.label_fg),
                            None,
                            1,
                        );
                        cur_y += 1;
                        let spec_h = 3i32;
                        let n_bins = pw.min(28);
                        for bi in 0..n_bins {
                            let f_khz = 0.5 + (bi as f64 / (n_bins - 1).max(1) as f64) * 5.5;
                            let d_a = (f_khz - a).abs();
                            let d_b = (f_khz - b).abs();
                            let d_sum = (f_khz - ((a - b).abs() + 0.5).min(5.8)).abs();
                            let p_a = (-d_a * d_a * 14.0).exp()
                                * (0.88 + 0.12 * (t * 5.0 + bi as f64).sin());
                            let p_b = (-d_b * d_b * 14.0).exp()
                                * (0.85 + 0.15 * (t * 4.4 + bi as f64).cos());
                            let p_side = (-d_sum * d_sum * 18.0).exp() * 0.34;
                            let noise =
                                0.06 + 0.06 * (0.5 + 0.5 * (bi as f64 * 7.3 + t * 9.0).sin());
                            let amp = (p_a.max(p_b).max(p_side) + noise).clamp(0.0, 1.0);
                            let is_ch2 = p_b > p_a && p_b > 0.25;
                            let level_px = amp * spec_h as f64;
                            for row_off in 0..spec_h {
                                let ry = cur_y + (spec_h - 1 - row_off);
                                let cell_fill = (level_px - row_off as f64).clamp(0.0, 1.0);
                                if cell_fill <= 0.04 {
                                    continue;
                                }
                                let g_idx = ((cell_fill * 8.0 + 0.5) as usize).clamp(1, 8);
                                let fg_b = if is_ch2 {
                                    self.ch2_lut[(((0.35 + amp * 0.65).clamp(0.0, 1.0)
                                        * ch2_max as f64)
                                        as usize)
                                        .min(ch2_max)]
                                } else {
                                    self.lut
                                        [(((0.30 + amp * 0.70).clamp(0.0, 1.0) * max_idx as f64)
                                            as usize)
                                            .min(max_idx)]
                                };
                                let attrs = if amp > 0.72 && row_off == spec_h - 1 {
                                    1
                                } else {
                                    0
                                };
                                surf.set_glyph(px0 + bi, ry, BARS[g_idx], Some(fg_b), attrs);
                            }
                        }
                        cur_y += spec_h;
                        surf.draw_text(
                            px0,
                            cur_y,
                            &take_chars("1k   2k   3k   4k   5k   6k", pw_u),
                            Some(self.grat_fg),
                            None,
                            2,
                        );
                        cur_y += 1;
                        avail = (foot_y - 1) - cur_y;
                    }

                    // Module B: Live Signal Telemetry & Bipolar Level Meters
                    if avail >= 6 {
                        surf.draw_text(px0, cur_y, &sep_line, Some(self.bezel_fg), None, 2);
                        cur_y += 1;
                        surf.draw_text(
                            px0,
                            cur_y,
                            &take_chars("SIGNAL TELEMETRY", pw_u),
                            Some(self.label_fg),
                            None,
                            1,
                        );
                        cur_y += 1;
                        surf.draw_text(
                            px0,
                            cur_y,
                            &take_chars(&format!("X:{x_inst:+5.2}V   Y:{y_inst:+5.2}V"), pw_u),
                            Some(self.head_fg),
                            None,
                            0,
                        );
                        cur_y += 1;
                        surf.draw_text(
                            px0,
                            cur_y,
                            &take_chars(&format!("Vpp:2.00V  |v|:{vel_mag:4.2}"), pw_u),
                            Some(self.dim_text_fg),
                            None,
                            0,
                        );
                        cur_y += 1;

                        let m_w = (pw - 7).clamp(8, 19);
                        let mid_m = m_w / 2;
                        let ch2_fg = self.ch2_lut[self.ch2_lut.len() - 4];
                        for (m_lbl, m_val, m_fg) in
                            [("CH1", x_inst, self.label_fg), ("CH2", y_inst, ch2_fg)]
                        {
                            let pos = (((m_val * 0.5 + 0.5) * (m_w - 1) as f64).round() as i32)
                                .clamp(0, m_w - 1);
                            surf.draw_text(
                                px0,
                                cur_y,
                                &format!("{m_lbl} ["),
                                Some(self.dim_text_fg),
                                None,
                                2,
                            );
                            for mi in 0..m_w {
                                if mi == pos {
                                    surf.set_glyph(px0 + 5 + mi, cur_y, '●', Some(self.head_fg), 1);
                                } else if mi >= mid_m.min(pos) && mi <= mid_m.max(pos) {
                                    surf.set_glyph(px0 + 5 + mi, cur_y, '━', Some(m_fg), 0);
                                } else if mi == mid_m {
                                    surf.set_glyph(px0 + 5 + mi, cur_y, '┼', Some(self.grat_fg), 2);
                                } else {
                                    surf.set_glyph(px0 + 5 + mi, cur_y, '─', Some(self.grat_fg), 2);
                                }
                            }
                            surf.set_glyph(px0 + 5 + m_w, cur_y, ']', Some(self.dim_text_fg), 2);
                            cur_y += 1;
                        }
                        avail = (foot_y - 1) - cur_y;
                    }

                    // Module C: Live Phasor Vector Gauge & Harmonic Coherence
                    if avail >= 4 {
                        surf.draw_text(px0, cur_y, &sep_line, Some(self.bezel_fg), None, 2);
                        cur_y += 1;
                        surf.draw_text(
                            px0,
                            cur_y,
                            &take_chars("PHASOR · COHERENCE", pw_u),
                            Some(self.label_fg),
                            None,
                            1,
                        );
                        cur_y += 1;
                        let p_ang = ((deg / 45.0).rem_euclid(8.0) as usize) % 8;
                        let q_val = 0.96 - 0.14 * morph;
                        let cos_d = delta.cos();
                        let sin_d = delta.sin();
                        surf.draw_text(
                            px0,
                            cur_y,
                            &take_chars(
                                &format!(
                                    "VEC({})  cos:{cos_d:+.2} sin:{sin_d:+.2}",
                                    PH_ARROWS[p_ang]
                                ),
                                pw_u,
                            ),
                            Some(self.ch2_lut[self.ch2_lut.len() - 4]),
                            None,
                            0,
                        );
                        cur_y += 1;
                        surf.draw_text(
                            px0,
                            cur_y,
                            &take_chars(&format!("LOBES:{a0}x{b0}  Q:{q_val:.2}  τ:275ms"), pw_u),
                            Some(self.dim_text_fg),
                            None,
                            2,
                        );
                        cur_y += 1;
                        avail = (foot_y - 1) - cur_y;
                    }

                    // Module D: Rotary Dial Controls, Status LEDs & Harmonic Queue
                    if avail >= 2 {
                        if avail >= 3 {
                            surf.draw_text(px0, cur_y, &sep_line, Some(self.bezel_fg), None, 2);
                            cur_y += 1;
                        }
                        let d_gain = DIAL_CHARS[((t * 0.7).rem_euclid(8.0) as usize) % 8];
                        let d_phase = DIAL_CHARS[((deg / 45.0).rem_euclid(8.0) as usize) % 8];
                        let d_decay =
                            DIAL_CHARS[((2.0 + morph * 4.0).rem_euclid(8.0) as usize) % 8];
                        surf.draw_text(
                            px0,
                            cur_y,
                            &take_chars(
                                &format!("({d_gain})GAIN  ({d_phase})PHASE  ({d_decay})DEC"),
                                pw_u,
                            ),
                            Some(self.label_fg),
                            None,
                            0,
                        );
                        cur_y += 1;
                        let pll_on = morph < 0.05;
                        let s1 = if pll_on {
                            "● PLL LOCK  "
                        } else {
                            "○ SLEWING   "
                        };
                        let s2 = if !pll_on { "● MORPH" } else { "● PERSIST" };
                        let status_line =
                            format!("{s1}{}", take_chars(s2, pw_u.saturating_sub(12)));
                        surf.draw_text(
                            px0,
                            cur_y,
                            &status_line,
                            Some(if pll_on {
                                self.head_fg
                            } else {
                                self.ch2_lut[self.ch2_lut.len() - 4]
                            }),
                            None,
                            if !pll_on { 1 } else { 0 },
                        );
                        cur_y += 1;
                        if cur_y < foot_y - 1 {
                            let mut qx = px0;
                            for (ri, &(ra, rb)) in RATIOS.iter().enumerate() {
                                let tag = if ri == idx0 {
                                    format!("[{ra}:{rb}]")
                                } else {
                                    format!("{ra}:{rb}")
                                };
                                let tag_len = tag.chars().count() as i32;
                                if qx + tag_len <= px0 + pw {
                                    surf.draw_text(
                                        qx,
                                        cur_y,
                                        &tag,
                                        Some(if ri == idx0 {
                                            self.head_fg
                                        } else {
                                            self.dim_text_fg
                                        }),
                                        None,
                                        if ri == idx0 { 1 } else { 2 },
                                    );
                                    qx += tag_len + 1;
                                }
                            }
                        }
                    }

                    if foot_y > ch2_y + wave_h + 1 {
                        surf.draw_text(px0, foot_y - 1, &sep_line, Some(self.bezel_fg), None, 2);
                    }
                    surf.draw_text(
                        px0,
                        foot_y,
                        &take_chars("TRIG: CH2 ↑   SLOPE +", pw_u),
                        Some(self.dim_text_fg),
                        None,
                        2,
                    );
                    surf.draw_text(
                        px0,
                        foot_y + 1,
                        &take_chars("TB: 2.0ms/div  DC CPL", pw_u),
                        Some(self.dim_text_fg),
                        None,
                        2,
                    );
                    surf.draw_text(
                        px0,
                        foot_y + 2,
                        &take_chars(&format!("CUR: {a0}:{b0}  NEXT: {a1}:{b1}"), pw_u),
                        Some(self.label_fg),
                        None,
                        2,
                    );
                } else {
                    let r_pad = {
                        let c_len = ratio_str.chars().count();
                        if c_len < 7 {
                            format!("{ratio_str}{}", " ".repeat(7 - c_len))
                        } else {
                            ratio_str.clone()
                        }
                    };
                    surf.draw_text(
                        px0,
                        cfg.iy0,
                        &take_chars(&format!("RATIO {r_pad} Δφ {deg:5.1}°"), pw_u),
                        Some(self.label_fg),
                        None,
                        1,
                    );
                    surf.draw_text(px0, cfg.iy0 + 1, &sep_line, Some(self.bezel_fg), None, 2);

                    let ch1_y = cfg.iy0 + 2;
                    surf.draw_text(
                        px0,
                        ch1_y,
                        &take_chars(&format!("CH1 X(t) {a:4.2}kHz"), pw_u),
                        Some(self.label_fg),
                        None,
                        0,
                    );
                    Self::draw_waveform_strip(
                        surf,
                        &mut cfg.wave_mask,
                        &mut cfg.wave_energy,
                        &mut cfg.wave_touched,
                        self.grat_fg,
                        self.head_fg,
                        px0,
                        ch1_y + 1,
                        wave_w,
                        wave_h,
                        a,
                        delta,
                        t,
                        &self.lut,
                        0.58,
                    );

                    let ch2_y = ch1_y + 1 + wave_h + 1;
                    surf.draw_text(
                        px0,
                        ch2_y,
                        &take_chars(&format!("CH2 Y(t) {b:4.2}kHz"), pw_u),
                        Some(self.ch2_lut[self.ch2_lut.len() - 4]),
                        None,
                        0,
                    );
                    Self::draw_waveform_strip(
                        surf,
                        &mut cfg.wave_mask,
                        &mut cfg.wave_energy,
                        &mut cfg.wave_touched,
                        self.grat_fg,
                        self.head_fg,
                        px0,
                        ch2_y + 1,
                        wave_w,
                        wave_h,
                        b,
                        0.0,
                        t,
                        &self.ch2_lut,
                        0.58,
                    );

                    let foot_y = (ch2_y + 1 + wave_h + 1).min(cfg.iy0 + cfg.ih - 2);
                    if foot_y > ch2_y + wave_h + 1 {
                        surf.draw_text(px0, foot_y - 1, &sep_line, Some(self.bezel_fg), None, 2);
                    }
                    surf.draw_text(
                        px0,
                        foot_y,
                        &take_chars(&format!("TRIG CH2↑  {bar}  {a1}:{b1}"), pw_u),
                        Some(self.dim_text_fg),
                        None,
                        2,
                    );
                    if foot_y + 1 < cfg.iy0 + cfg.ih {
                        surf.draw_text(
                            px0,
                            foot_y + 1,
                            &take_chars("TB 2.0ms  CH1/2 1V", pw_u),
                            Some(self.dim_text_fg),
                            None,
                            2,
                        );
                    }
                }
            }
            LayoutMode::Stacked => {
                let px0 = cfg.panel_x;
                let pw_u = cfg.panel_inner_w.max(0) as usize;
                let wave_w = cfg.wave_w;
                let strip_y = cfg.iy0 + cfg.ih - 3;
                surf.draw_text(
                    px0,
                    strip_y - 1,
                    &take_chars(
                        &format!("RATIO {ratio_str} · Δφ {deg:5.1}° · TRIG CH2↑"),
                        pw_u,
                    ),
                    Some(self.label_fg),
                    None,
                    1,
                );
                surf.draw_text(px0, strip_y, "X", Some(self.label_fg), None, 0);
                Self::draw_waveform_strip(
                    surf,
                    &mut cfg.wave_mask,
                    &mut cfg.wave_energy,
                    &mut cfg.wave_touched,
                    self.grat_fg,
                    self.head_fg,
                    px0 + 2,
                    strip_y,
                    wave_w - 2,
                    2,
                    a,
                    delta,
                    t,
                    &self.lut,
                    0.58,
                );
                let ch2_x = px0 + wave_w + 2;
                surf.draw_text(
                    ch2_x,
                    strip_y,
                    "Y",
                    Some(self.ch2_lut[self.ch2_lut.len() - 4]),
                    None,
                    0,
                );
                Self::draw_waveform_strip(
                    surf,
                    &mut cfg.wave_mask,
                    &mut cfg.wave_energy,
                    &mut cfg.wave_touched,
                    self.grat_fg,
                    self.head_fg,
                    ch2_x + 2,
                    strip_y,
                    wave_w - 2,
                    2,
                    b,
                    0.0,
                    t,
                    &self.ch2_lut,
                    0.58,
                );
            }
            LayoutMode::Minimal => {
                let px0 = cfg.panel_x;
                let pw_u = cfg.panel_inner_w.max(0) as usize;
                surf.draw_text(
                    px0,
                    cfg.iy0 + cfg.ih - 1,
                    &take_chars(&format!("XY {ratio_str}  φ {deg:4.0}°"), pw_u),
                    Some(self.label_fg),
                    None,
                    1,
                );
            }
        }

        self.cache = Some(cfg);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    let spec = palette_spec(palette);
    let lut = build_oklab_lut(&spec.stops, 64);
    let max_idx = lut.len() - 1;
    let ch2_stops = [
        lerp_rgb(spec.stops[0], spec.ch2_tint, 0.25),
        lerp_rgb(spec.stops[1], spec.ch2_tint, 0.45),
        lerp_rgb(spec.stops[2], spec.ch2_tint, 0.55),
        spec.stops[3],
    ];
    let ch2_lut = build_oklab_lut(&ch2_stops, 48);

    let head_fg = lut[max_idx];
    let label_fg = lut[(max_idx as f64 * 0.72) as usize];
    let bezel_fg = lut[(max_idx as f64 * 0.34) as usize];
    let grat_fg = lut[(max_idx as f64 * 0.26) as usize];
    let dim_text_fg = lut[(max_idx as f64 * 0.44) as usize];

    Ok(Box::new(OscilloscopeAnim {
        phosphor_code: spec.phosphor_code,
        lut,
        ch2_lut,
        head_fg,
        label_fg,
        bezel_fg,
        grat_fg,
        dim_text_fg,
        cache: None,
    }))
}
