//! Camera, z-buffer rasterizer, streamline overlay and cell compositors for the wind tunnel.
//!
//! A `View` is built once per (flow, terminal size, camera, render mode). Building does all
//! heavy work (projection, body raster, silhouette, floor grid, streamline projection and base
//! cells). `View::write` only copies the cached base rows and recomposes the cells touched by
//! the animated streamline packets.

use anim_core::{
    braille_char, hash2d, lerp_rgb, scale_rgb, AnimCell, Rgb, Surface, BRAILLE_BIT, EMPTY_CELL,
};

use super::camera::{Camera, Pt};
use super::field::{Flow, X0, X1};
use super::mesh::Mesh;
use super::native::pick_lines_with;

const PACKET: usize = 10;
const BRIGHT_FROM: usize = 7;
const SOLID_BODY_DOTS: u8 = 3;
const WHITE: Rgb = (255, 255, 255);

// Streamline selection for character cells (coarser than the native-pixel view).
const MAX_FOCUS: usize = 30;
const MAX_CONTEXT: usize = 8;
const SEED_GAP: f64 = 0.13;
const CONTEXT_GAP: f64 = 0.3;
const CONTEXT_ALPHA: f64 = 0.5;

// Brightness of the resting streamline and of a comet's tail compared with its head, and how
// much far lines fade.
const LINE_GAIN: f64 = 0.17;
const TAIL_GAIN: f64 = 0.3;
const DEPTH_FADE: f64 = 0.5;
const GAIN_LEVELS: usize = 8;

// Glowing comets ride the streamlines; distances are in pixels per 180 columns and time
// follows the local flow speed, so comets bunch up where the air slows and stretch out where
// it speeds up.
const COMET_SPACING: f64 = 34.0;
const COMET_SPEED: f64 = 36.0;
const COMET_TRAIL: f64 = 12.0;

struct LineData {
    pix: Vec<isize>,
    ramps: Vec<usize>, // index into self.tbl
    xs: Vec<i32>,
    ys: Vec<i32>,
    zs: Vec<f64>,
    wks: Vec<f64>,
    tau: Vec<f64>,
    phase: f64,
}

#[inline]
fn luma(c: Rgb) -> u32 {
    2 * c.0 as u32 + 5 * c.1 as u32 + c.2 as u32
}

#[inline]
fn hb_cell(top: Option<Rgb>, bot: Option<Rgb>) -> AnimCell {
    match (top, bot) {
        (None, None) => EMPTY_CELL,
        (None, Some(b)) => AnimCell {
            glyph: '▄',
            fg: Some(b),
            bg: None,
            attrs: 0,
        },
        (Some(t), None) => AnimCell {
            glyph: '▀',
            fg: Some(t),
            bg: None,
            attrs: 0,
        },
        (Some(t), Some(b)) if t == b => AnimCell {
            glyph: '█',
            fg: Some(t),
            bg: None,
            attrs: 0,
        },
        (Some(t), Some(b)) => AnimCell {
            glyph: '▄',
            fg: Some(b),
            bg: Some(t),
            attrs: 0,
        },
    }
}

/// Z-buffer the body's triangles into a `w`×`h` sample grid: depth into `zbuf`, lit pressure
/// colour into `col` and the pressure ramp index (0..`lut.len()`) into `cp`. Samples the body
/// does not cover keep `zbuf = ∞` and `col = None`.
#[allow(clippy::too_many_arguments)]
pub(super) fn rasterize_body(
    cam: &Camera,
    mesh: &Mesh,
    flow: &Flow,
    lut: &[Rgb],
    w: usize,
    h: usize,
    zbuf: &mut [f64],
    col: &mut [Option<Rgb>],
    cp: &mut [u8],
) {
    let maxi = lut.len() - 1;
    let cp_scale = maxi as f64 / 2.2;
    let proj: Vec<Option<Pt>> = mesh.verts.iter().map(|&v| cam.project(v)).collect();
    let eps = 1e-7;

    for (ti, &(ia, ib, ic)) in mesh.tris.iter().enumerate() {
        let (Some(pa), Some(pb), Some(pc)) = (proj[ia], proj[ib], proj[ic]) else {
            continue;
        };
        let (x0, y0, z0) = pa;
        let (x1, y1, z1) = pb;
        let (x2, y2, z2) = pc;
        let ymin = y0.min(y1).min(y2);
        let ymax = y0.max(y1).max(y2);
        let ry0 = ((ymin - 0.5).ceil() as isize).max(0);
        let ry1 = ((ymax - 0.5).floor() as isize).min(h as isize - 1);
        if ry0 > ry1 || x0.max(x1).max(x2) < 0.0 || x0.min(x1).min(x2) > w as f64 {
            continue;
        }
        let area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0);
        if area > -1e-12 && area < 1e-12 {
            continue;
        }
        let inv = 1.0 / area;
        let a1 = (y2 - y0) * inv;
        let b1 = -(x2 - x0) * inv;
        let c1 = (y0 * (x2 - x0) - x0 * (y2 - y0)) * inv;
        let a2 = -(y1 - y0) * inv;
        let b2 = (x1 - x0) * inv;
        let c2 = (x0 * (y1 - y0) - y0 * (x1 - x0)) * inv;
        let a0 = -(a1 + a2);
        let b0 = -(b1 + b2);
        let c0 = 1.0 - c1 - c2;

        let cps = flow.corner_cp[ti];
        let lums = flow.corner_lum[ti];
        let za = a0 * z0 + a1 * z1 + a2 * z2;
        let zb_ = b0 * z0 + b1 * z1 + b2 * z2;
        let zc_ = c0 * z0 + c1 * z1 + c2 * z2;
        let k0 = (cps.0 + 1.2) * cp_scale;
        let k1 = (cps.1 + 1.2) * cp_scale;
        let k2 = (cps.2 + 1.2) * cp_scale;
        let pa_ = a0 * k0 + a1 * k1 + a2 * k2;
        let pb_ = b0 * k0 + b1 * k1 + b2 * k2;
        let pc_ = c0 * k0 + c1 * k1 + c2 * k2;
        let la = a0 * lums.0 + a1 * lums.1 + a2 * lums.2;
        let lb = b0 * lums.0 + b1 * lums.1 + b2 * lums.2;
        let lc = c0 * lums.0 + c1 * lums.1 + c2 * lums.2;

        let edges = [(a0, b0, c0), (a1, b1, c1), (a2, b2, c2)];
        for y in ry0..=ry1 {
            let py = y as f64 + 0.5;
            let mut lo = f64::NEG_INFINITY;
            let mut hi = f64::INFINITY;
            let mut ok = true;
            for &(a, b, c) in &edges {
                let base = b * py + c + eps;
                if a > 1e-12 {
                    let v = -base / a;
                    if v > lo {
                        lo = v;
                    }
                } else if a < -1e-12 {
                    let v = -base / a;
                    if v < hi {
                        hi = v;
                    }
                } else if base < 0.0 {
                    ok = false;
                    break;
                }
            }
            if !ok || lo > hi {
                continue;
            }
            let xs = if lo > f64::NEG_INFINITY {
                ((lo - 0.5).ceil() as isize).max(0)
            } else {
                0
            };
            let xe = if hi < f64::INFINITY {
                ((hi - 0.5).floor() as isize).min(w as isize - 1)
            } else {
                w as isize - 1
            };
            if xs > xe {
                continue;
            }
            let px = xs as f64 + 0.5;
            let mut z = za * px + zb_ * py + zc_;
            let mut ci = pa_ * px + pb_ * py + pc_;
            let mut lm = la * px + lb * py + lc;
            let row = y as usize * w;
            for x in xs..=xe {
                let idx = row + x as usize;
                if z < zbuf[idx] {
                    zbuf[idx] = z;
                    let i = (ci as isize).clamp(0, maxi as isize) as usize;
                    cp[idx] = i.min(255) as u8;
                    let c3 = lut[i];
                    let l = lm.clamp(0.0, 1.0);
                    col[idx] = Some((
                        (c3.0 as f64 * l + 0.5) as u8,
                        (c3.1 as f64 * l + 0.5) as u8,
                        (c3.2 as f64 * l + 0.5) as u8,
                    ));
                }
                z += za;
                ci += pa_;
                lm += la;
            }
        }
    }
}

pub struct View {
    cols: usize,
    braille: bool,
    area_rows: usize,
    w: usize,
    h: usize,
    amp: f64,
    kind: Vec<u8>,
    zbuf: Vec<f64>,
    col: Vec<Option<Rgb>>,
    cam: Camera,
    tbl: Vec<[Rgb; PACKET]>,
    pk: Vec<usize>,
    ptop: Vec<usize>,
    lines: Vec<LineData>,
    base: Vec<AnimCell>,
    bdots: Vec<u8>,
    lbits: Vec<u8>,
    ov_bits: Vec<u8>,
    ov_col: Vec<Option<Rgb>>,
    ov_keys: Vec<usize>,
    seen_stamp: Vec<u32>,
    stamp_gen: u32,
}

impl View {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        mesh: &Mesh,
        flow: &Flow,
        cols: usize,
        rows: usize,
        az: f64,
        el: f64,
        zoom: f64,
        mode: &str,
        surface_lut: &[Rgb],
        stream_lut: &[Rgb],
        frame: Rgb,
    ) -> Self {
        let braille = mode == "braille";
        let area_rows = rows.saturating_sub(2);
        let (sx, sy) = if braille { (2, 4) } else { (1, 2) };
        let w = cols * sx;
        let h = area_rows * sy;
        let amp = sx as f64;
        let cam = Camera::new(w, h, az, el, zoom);

        let mut view = Self {
            cols,
            braille,
            area_rows,
            w,
            h,
            amp,
            kind: vec![0u8; w * h],
            zbuf: vec![f64::INFINITY; w * h],
            col: vec![None; w * h],
            cam,
            tbl: Vec::new(),
            pk: Vec::new(),
            ptop: Vec::new(),
            lines: Vec::new(),
            base: Vec::new(),
            bdots: Vec::new(),
            lbits: Vec::new(),
            ov_bits: Vec::new(),
            ov_col: vec![None; if braille { cols * area_rows } else { w * h }],
            ov_keys: Vec::new(),
            seen_stamp: if braille {
                Vec::new()
            } else {
                vec![0u32; w * h]
            },
            stamp_gen: 0,
        };

        view.build_body(mesh, flow, surface_lut);
        view.silhouette();
        view.build_floor(frame);
        view.build_packet_table(stream_lut);
        view.build_cell_tables();
        view.build_streams(flow, stream_lut);
        view.build_base_cells();
        view
    }

    fn build_body(&mut self, mesh: &Mesh, flow: &Flow, lut: &[Rgb]) {
        let (w, h) = (self.w, self.h);
        let mut cp = vec![0u8; w * h];
        rasterize_body(
            &self.cam,
            mesh,
            flow,
            lut,
            w,
            h,
            &mut self.zbuf,
            &mut self.col,
            &mut cp,
        );
        for (kind, z) in self.kind.iter_mut().zip(&self.zbuf) {
            if z.is_finite() {
                *kind = 1;
            }
        }
    }

    fn silhouette(&mut self) {
        let (w, h) = (self.w, self.h);
        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                let idx = row + x;
                if self.kind[idx] != 1 {
                    continue;
                }
                let z = self.zbuf[idx];
                let lim = 0.08 * z;
                let mut edge = false;
                if x > 0 {
                    let n = idx - 1;
                    edge = self.kind[n] != 1 || (z - self.zbuf[n]).abs() > lim;
                }
                if !edge && x < w - 1 {
                    let n = idx + 1;
                    edge = self.kind[n] != 1 || (z - self.zbuf[n]).abs() > lim;
                }
                if !edge && y > 0 {
                    let n = idx - w;
                    edge = self.kind[n] != 1 || (z - self.zbuf[n]).abs() > lim;
                }
                if !edge && y < h - 1 {
                    let n = idx + w;
                    edge = self.kind[n] != 1 || (z - self.zbuf[n]).abs() > lim;
                }
                if edge {
                    if let Some(c) = self.col[idx] {
                        self.col[idx] = Some((
                            (c.0 as f64 * 0.6 + 0.5) as u8,
                            (c.1 as f64 * 0.6 + 0.5) as u8,
                            (c.2 as f64 * 0.6 + 0.5) as u8,
                        ));
                    }
                }
            }
        }
    }

    fn floor_segment(&mut self, a: Pt, b: Pt, color: Rgb) {
        let (Some(pa), Some(pb)) = (self.cam.project(a), self.cam.project(b)) else {
            return;
        };
        if !(pa.0.is_finite() && pa.1.is_finite() && pb.0.is_finite() && pb.1.is_finite()) {
            return;
        }
        let (w, h) = (self.w, self.h);
        let dx = pb.0 - pa.0;
        let dy = pb.1 - pa.1;
        let span = dx.abs().max(dy.abs());
        if !span.is_finite() || span > (8 * (w + h)) as f64 {
            return;
        }
        let n = (span as usize) + 1;
        let mut last: isize = -1;
        for i in 0..=n {
            let t = i as f64 / n as f64;
            let x = (pa.0 + dx * t).floor() as isize;
            let y = (pa.1 + dy * t).floor() as isize;
            if x >= 0 && x < w as isize && y >= 0 && y < h as isize {
                let idx = (y as usize * w + x as usize) as isize;
                if idx != last && self.kind[idx as usize] == 0 {
                    self.kind[idx as usize] = 2;
                    self.col[idx as usize] = Some(color);
                }
                last = idx;
            }
        }
    }

    fn build_floor(&mut self, frame: Rgb) {
        let color = scale_rgb(frame, 0.3);
        for i in 0..14 {
            let x = -1.0 + 0.25 * i as f64;
            self.floor_segment((x, 0.0, -0.9), (x, 0.0, 0.9), color);
        }
        for i in 0..7 {
            let z = -0.75 + 0.25 * i as f64;
            self.floor_segment((X0, 0.0, z), (X1, 0.0, z), color);
        }
    }

    fn build_packet_table(&mut self, lut: &[Rgb]) {
        // One comet ramp per (stream colour, gain level): a dim tail that brightens towards a
        // white-hot head.
        let mut tbl = Vec::with_capacity(lut.len() * GAIN_LEVELS);
        for &c in lut {
            for g in 0..GAIN_LEVELS {
                let gain = (g + 1) as f64 / GAIN_LEVELS as f64;
                let mut ramp = [(0, 0, 0); PACKET];
                for (k, slot) in ramp.iter_mut().enumerate() {
                    let e = (k + 1) as f64 / PACKET as f64;
                    let s = if k >= BRIGHT_FROM {
                        let hot = (k + 1 - BRIGHT_FROM) as f64 / (PACKET - BRIGHT_FROM) as f64;
                        lerp_rgb(c, WHITE, 0.32 * hot * gain)
                    } else {
                        c
                    };
                    *slot = scale_rgb(s, gain * (TAIL_GAIN + (1.0 - TAIL_GAIN) * e * e));
                }
                tbl.push(ramp);
            }
        }
        self.tbl = tbl;
    }

    fn build_cell_tables(&mut self) {
        let (w, cols) = (self.w, self.cols);
        if self.braille {
            let total = w * self.h;
            let mut pk = vec![0usize; total];
            for (p, slot) in pk.iter_mut().enumerate() {
                let y = p / w;
                let x = p % w;
                *slot = (((y >> 2) * cols + (x >> 1)) << 8) | BRAILLE_BIT[y & 3][x & 1] as usize;
            }
            self.pk = pk;
            self.ov_bits = vec![0u8; cols * self.area_rows];
        } else {
            let total = w * self.h;
            let two_w = 2 * w;
            self.ptop = (0..total).map(|p| (p / two_w) * two_w + (p % w)).collect();
        }
    }

    fn build_streams(&mut self, flow: &Flow, lut: &[Rgb]) {
        let (w, h) = (self.w, self.h);
        let maxi = lut.len() - 1;
        let limit = 4.0 * (w + h) as f64;
        let max_focus = (h / 4).clamp(10, MAX_FOCUS);

        struct Raw {
            li: usize,
            tier: f64,
            pix: Vec<isize>,
            xs: Vec<i32>,
            ys: Vec<i32>,
            zs: Vec<f64>,
            cis: Vec<usize>,
            wks: Vec<f64>,
            tau: Vec<f64>,
        }
        let mut raws: Vec<Raw> = Vec::new();
        let (mut zmin, mut zmax) = (f64::INFINITY, f64::NEG_INFINITY);

        let picked = pick_lines_with(
            &flow.streamlines,
            max_focus,
            MAX_CONTEXT,
            SEED_GAP,
            CONTEXT_GAP,
            CONTEXT_ALPHA,
        );
        for (li, tier) in picked {
            let line = &flow.streamlines[li];
            let pts: Vec<Option<Pt>> = line
                .iter()
                .map(|p| self.cam.project((p.0, p.1, p.2)))
                .collect();
            let mut raw = Raw {
                li,
                tier,
                pix: Vec::new(),
                xs: Vec::new(),
                ys: Vec::new(),
                zs: Vec::new(),
                cis: Vec::new(),
                wks: Vec::new(),
                tau: Vec::new(),
            };
            let mut last = (-1_000_000_000_i32, -1_000_000_000_i32);
            let mut tau = 0.0;

            for a in 0..(line.len() - 1) {
                let (Some(pa), Some(pb)) = (pts[a], pts[a + 1]) else {
                    continue;
                };
                if !(pa.0.is_finite() && pa.1.is_finite() && pb.0.is_finite() && pb.1.is_finite()) {
                    continue;
                }
                if pa.0.abs() > 1e7 || pa.1.abs() > 1e7 || pb.0.abs() > 1e7 || pb.1.abs() > 1e7 {
                    continue;
                }
                let dx = pb.0 - pa.0;
                let dy = pb.1 - pa.1;
                if !dx.is_finite() || !dy.is_finite() || dx.abs() + dy.abs() > limit {
                    continue;
                }
                let n = (dx.abs().max(dy.abs()) as usize) + 1;
                let speed = line[a].3;
                let wk = line[a].4;
                let ci = (((speed - 0.2) / 1.2).clamp(0.0, 1.0) * maxi as f64) as usize;
                // Pixel step divided by the local speed: comets advance uniformly in `tau`.
                let dtau = dx.hypot(dy) / n as f64 / speed.max(0.15);
                let dz = pb.2 - pa.2;
                let end_i = if a == line.len() - 2 { n + 1 } else { n };
                for i in 0..end_i {
                    let t = i as f64 / n as f64;
                    let x = (pa.0 + dx * t).floor() as i32;
                    let y = (pa.1 + dy * t).floor() as i32;
                    tau += dtau;
                    if (x, y) == last {
                        continue;
                    }
                    last = (x, y);
                    let z = pa.2 + dz * t;
                    let mut idx: isize = -1;
                    if x >= 0 && x < w as i32 && y >= 0 && y < h as i32 {
                        let q = y as usize * w + x as usize;
                        let zb = self.zbuf[q];
                        if zb.is_infinite() || z < zb - 0.01 {
                            idx = q as isize;
                            zmin = zmin.min(z);
                            zmax = zmax.max(z);
                        }
                    }
                    raw.pix.push(idx);
                    raw.xs.push(x);
                    raw.ys.push(y);
                    raw.zs.push(z);
                    raw.cis.push(ci);
                    raw.wks.push(wk);
                    raw.tau.push(tau);
                }
            }
            if raw.pix.len() >= 2 {
                raws.push(raw);
            }
        }

        let zspan = if zmax > zmin { zmax - zmin } else { 1.0 };
        let mut lines = Vec::with_capacity(raws.len());
        for raw in raws {
            let mut ramps = Vec::with_capacity(raw.pix.len());
            for (j, &idx) in raw.pix.iter().enumerate() {
                // Near lines bright, far lines faded; context lines dimmer still.
                let depth = ((raw.zs[j] - zmin) / zspan).clamp(0.0, 1.0);
                let gain = raw.tier * (1.0 - DEPTH_FADE * depth);
                let g = ((gain * GAIN_LEVELS as f64).ceil() as usize).clamp(1, GAIN_LEVELS) - 1;
                let ramp = raw.cis[j] * GAIN_LEVELS + g;
                ramps.push(ramp);
                if idx >= 0 && self.kind[idx as usize] != 1 {
                    let q = idx as usize;
                    let c = scale_rgb(lut[raw.cis[j]], LINE_GAIN * gain);
                    let keep = self.kind[q] == 2 && self.col[q].is_some_and(|o| luma(o) >= luma(c));
                    if !keep {
                        self.kind[q] = 2;
                        self.col[q] = Some(c);
                    }
                }
            }
            lines.push(LineData {
                pix: raw.pix,
                ramps,
                xs: raw.xs,
                ys: raw.ys,
                zs: raw.zs,
                wks: raw.wks,
                tau: raw.tau,
                phase: hash2d(raw.li as i32, 7, 3),
            });
        }
        self.lines = lines;
    }

    fn build_base_cells(&mut self) {
        let (w, cols) = (self.w, self.cols);
        let mut base = Vec::with_capacity(self.area_rows * cols);
        if !self.braille {
            for r in 0..self.area_rows {
                let t0 = 2 * r * w;
                let b0 = t0 + w;
                for c in 0..cols {
                    base.push(hb_cell(self.col[t0 + c], self.col[b0 + c]));
                }
            }
        } else {
            let total_cells = cols * self.area_rows;
            let mut bdots = vec![0u8; total_cells];
            let mut lbits_all = vec![0u8; total_cells];
            for r in 0..self.area_rows {
                for c in 0..cols {
                    let mut body_n = 0u32;
                    let mut body_bits = 0u8;
                    let mut line_bits = 0u8;
                    let (mut br, mut bg, mut bb) = (0u32, 0u32, 0u32);
                    let (mut lr, mut lg, mut lb) = (0u32, 0u32, 0u32);
                    let mut ln = 0u32;
                    for (dy, bit_row) in BRAILLE_BIT.iter().enumerate() {
                        let rowi = (r * 4 + dy) * w + c * 2;
                        for (dx, &bit) in bit_row.iter().enumerate() {
                            let idx = rowi + dx;
                            let k = self.kind[idx];
                            if k == 1 {
                                let p = self.col[idx].unwrap_or((0, 0, 0));
                                body_n += 1;
                                body_bits |= bit;
                                br += p.0 as u32;
                                bg += p.1 as u32;
                                bb += p.2 as u32;
                            } else if k == 2 {
                                let p = self.col[idx].unwrap_or((0, 0, 0));
                                ln += 1;
                                line_bits |= bit;
                                lr += p.0 as u32;
                                lg += p.1 as u32;
                                lb += p.2 as u32;
                            }
                        }
                    }
                    let cell_idx = r * cols + c;
                    bdots[cell_idx] = body_n as u8;
                    lbits_all[cell_idx] = line_bits;
                    if body_n >= 6 {
                        base.push(AnimCell {
                            glyph: '█',
                            fg: Some((
                                (br / body_n) as u8,
                                (bg / body_n) as u8,
                                (bb / body_n) as u8,
                            )),
                            bg: None,
                            attrs: 0,
                        });
                    } else if let Some(n) = (body_n > 0).then_some(body_n) {
                        base.push(AnimCell {
                            glyph: braille_char(body_bits),
                            fg: Some(((br / n) as u8, (bg / n) as u8, (bb / n) as u8)),
                            bg: None,
                            attrs: 0,
                        });
                    } else if let Some(n) = (ln > 0).then_some(ln) {
                        base.push(AnimCell {
                            glyph: braille_char(line_bits),
                            fg: Some(((lr / n) as u8, (lg / n) as u8, (lb / n) as u8)),
                            bg: None,
                            attrs: 2,
                        });
                    } else {
                        base.push(EMPTY_CELL);
                    }
                }
            }
            self.bdots = bdots;
            self.lbits = lbits_all;
        }
        self.base = base;
    }

    fn animate(&mut self, t: f64) {
        if self.braille {
            for &key in &self.ov_keys {
                self.ov_bits[key] = 0;
                self.ov_col[key] = None;
            }
        } else {
            for &key in &self.ov_keys {
                self.ov_col[key] = None;
            }
        }
        self.ov_keys.clear();
        if !t.is_finite() {
            return;
        }

        let (w, h) = (self.w, self.h);
        let k = w as f64 / 180.0;
        let speed = COMET_SPEED * k;
        let spacing = (COMET_SPACING * k).max(10.0);
        let trail = ((COMET_TRAIL * k).round() as usize).clamp(4, 3 * PACKET);
        let travel = (t * speed).rem_euclid(spacing * 1024.0);

        for (li, line) in self.lines.iter().enumerate() {
            let total = *line.tau.last().unwrap_or(&0.0);
            let n = line.tau.len();
            let mut pos = (travel + line.phase * spacing).rem_euclid(spacing);
            while pos < total {
                let head = line.tau.partition_point(|&v| v < pos);
                if head >= n {
                    break;
                }
                let first = head.saturating_sub(trail - 1);
                for j in first..=head {
                    // Head is the hottest slot of the ramp, the tail end the coolest.
                    let behind = (head - j) as f64 / (trail - 1) as f64;
                    let slot =
                        (((1.0 - behind) * (PACKET - 1) as f64).round() as usize).min(PACKET - 1);
                    let color = self.tbl[line.ramps[j]][slot];
                    let wobble = line.wks[j];
                    let q = if wobble > 0.05 {
                        // Turbulent wake: comets shiver around their streamline.
                        let x = line.xs[j].saturating_add(
                            (wobble
                                * 2.2
                                * self.amp
                                * (t * 5.3 + j as f64 * 0.45 + li as f64).sin())
                            .round() as i32,
                        );
                        let y = line.ys[j].saturating_add(
                            (wobble
                                * 1.6
                                * self.amp
                                * (t * 4.1 + j as f64 * 0.38 + li as f64 * 1.7).cos())
                            .round() as i32,
                        );
                        if x < 0 || x >= w as i32 || y < 0 || y >= h as i32 {
                            continue;
                        }
                        let q = y as usize * w + x as usize;
                        let zb = self.zbuf[q];
                        if !(zb.is_infinite() || line.zs[j] < zb - 0.01) {
                            continue;
                        }
                        q
                    } else if line.pix[j] >= 0 {
                        line.pix[j] as usize
                    } else {
                        continue;
                    };
                    let key = if self.braille {
                        let v = self.pk[q];
                        let cell_key = v >> 8;
                        self.ov_bits[cell_key] |= (v & 255) as u8;
                        cell_key
                    } else {
                        q
                    };
                    // Lighten blend: comets glow over the body and other lines, never darken them.
                    let under = match self.ov_col[key] {
                        Some(prev) => prev,
                        None => {
                            self.ov_keys.push(key);
                            if self.braille {
                                (0, 0, 0)
                            } else {
                                self.col[q].unwrap_or((0, 0, 0))
                            }
                        }
                    };
                    self.ov_col[key] = Some((
                        under.0.max(color.0),
                        under.1.max(color.1),
                        under.2.max(color.2),
                    ));
                }
                pos += spacing;
            }
        }
    }

    pub fn write(&mut self, surf: &mut Surface, t: f64) {
        let cols = self.cols;
        let interior_cells = self.area_rows * cols;
        if surf.cols != cols || surf.rows != self.area_rows + 2 {
            return;
        }
        surf.cells[cols..cols + interior_cells].copy_from_slice(&self.base);
        self.animate(t);
        if self.ov_keys.is_empty() {
            return;
        }
        if self.braille {
            for &key in &self.ov_keys {
                if self.bdots[key] >= SOLID_BODY_DOTS {
                    continue;
                }
                let b = self.ov_bits[key];
                let r = key / cols;
                let c = key % cols;
                surf.cells[(1 + r) * cols + c] = AnimCell {
                    glyph: braille_char(b | self.lbits[key]),
                    fg: self.ov_col[key],
                    bg: None,
                    attrs: 1,
                };
            }
        } else {
            let w = self.w;
            let two_w = 2 * w;
            self.stamp_gen = self.stamp_gen.wrapping_add(1);
            if self.stamp_gen == 0 {
                self.seen_stamp.fill(0);
                self.stamp_gen = 1;
            }
            let gen = self.stamp_gen;
            for &p in &self.ov_keys {
                let top = self.ptop[p];
                if self.seen_stamp[top] == gen {
                    continue;
                }
                self.seen_stamp[top] = gen;
                let bot = top + w;
                let r = top / two_w;
                let x = top % two_w;
                let tc = self.ov_col[top].or(self.col[top]);
                let bc = self.ov_col[bot].or(self.col[bot]);
                surf.cells[(1 + r) * cols + x] = hb_cell(tc, bc);
            }
        }
    }
}
