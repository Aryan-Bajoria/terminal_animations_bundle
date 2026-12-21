//! Character-art renderer for the wind tunnel (`--render glyph`).
//!
//! The scene is sampled at 2×4 points per cell. The body becomes solid, pressure-coloured cells
//! whose outline cells pick the block-element glyph (`▄ ▌ ▐ ▖ ▗ ▙ ▟ ▂ ▆ ▔ …`) that best matches
//! the covered samples. Streamlines become line glyphs (`─ ╲ │ ╱`, `~` in the turbulent wake)
//! and arrow-headed comets (`→ ↘ ↗ …`) glide along them, faster where the air is faster.
//! Like `raster::View`, all projection happens on build; `write` copies the cached cells and
//! stamps the moving comets.

use std::f64::consts::{FRAC_PI_4, PI};

use anim_core::{
    hash2d, lerp_rgb, scale_rgb, AnimCell, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
    EMPTY_CELL,
};

use super::camera::{Camera, Pt};
use super::field::{Flow, X0, X1};
use super::mesh::Mesh;
use super::native::pick_lines_with;
use super::raster::rasterize_body;

/// Samples per cell, horizontally and vertically (square samples in a 1:2 cell).
const SX: usize = 2;
const SY: usize = 4;

// Streamline selection: few enough lines that each one reads as a line.
const MAX_FOCUS: usize = 22;
const MAX_CONTEXT: usize = 6;
const SEED_GAP: f64 = 0.14;
const CONTEXT_GAP: f64 = 0.32;
const CONTEXT_ALPHA: f64 = 0.55;

/// Resting streamline brightness relative to a comet head.
const LINE_GAIN: f64 = 0.38;
/// How much the farthest streamlines fade.
const DEPTH_FADE: f64 = 0.45;
/// Wake strength above which a streamline is drawn as turbulent `~`.
const WAKE: f64 = 0.15;
const FLOOR_GAIN: f64 = 0.5;
const WHITE: Rgb = (255, 255, 255);

// Comet spacing and speed in samples per 180 sample columns. Time runs with the local flow
// speed, so comets bunch up where the air slows and spread out where it speeds up.
const COMET_SPACING: f64 = 38.0;
const COMET_SPEED: f64 = 34.0;

/// Arrowheads by screen direction, clockwise from "right" (screen y points down).
const HEADS: [char; 8] = ['→', '↘', '↓', '↙', '←', '↖', '↑', '↗'];

/// Outline glyphs and the 2×4 samples they cover (bit = row * 2 + column). `▀` is left out:
/// the bundle's ANSI style never draws upper half blocks.
const EDGE_GLYPHS: [(char, u8); 17] = [
    ('█', 0xFF),
    ('▄', 0xF0),
    ('▌', 0x55),
    ('▐', 0xAA),
    ('▆', 0xFC),
    ('▂', 0xC0),
    ('▔', 0x03),
    ('▙', 0xF5),
    ('▟', 0xFA),
    ('▛', 0x5F),
    ('▜', 0xAF),
    ('▖', 0x50),
    ('▗', 0xA0),
    ('▘', 0x05),
    ('▝', 0x0A),
    ('▚', 0xA5),
    ('▞', 0x5A),
];

#[inline]
fn luma(c: Rgb) -> u32 {
    2 * c.0 as u32 + 5 * c.1 as u32 + c.2 as u32
}

/// The outline glyph whose shape is closest to the covered samples.
fn edge_glyph(mask: u8) -> char {
    let mut best = EDGE_GLYPHS[0];
    let mut best_d = u32::MAX;
    for &(g, m) in &EDGE_GLYPHS {
        let d = (m ^ mask).count_ones();
        if d < best_d {
            best_d = d;
            best = (g, m);
        }
    }
    best.0
}

/// Line glyph for a streamline heading at screen angle `ang` (screen y points down).
fn line_glyph(ang: f64) -> char {
    let deg = ang.rem_euclid(PI).to_degrees(); // 0 = horizontal, 90 = vertical
    if !(28.0..=152.0).contains(&deg) {
        '─'
    } else if (72.0..=108.0).contains(&deg) {
        '│'
    } else if deg < 90.0 {
        '╲' // right-and-down or left-and-up
    } else {
        '╱'
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Empty,
    Body,
    Floor,
    Line,
}

struct Line {
    /// Visible cell in the flow area for each step along the line, or -1 when hidden.
    cells: Vec<isize>,
    /// Travel time to reach each step (pixel distance divided by local speed).
    tau: Vec<f64>,
    trail: Vec<char>,
    head: Vec<char>,
    color: Vec<Rgb>,
    phase: f64,
}

pub struct GlyphView {
    cols: usize,
    area_rows: usize,
    w: usize,
    base: Vec<AnimCell>,
    /// Solid body colour behind a cell, kept as background when a comet passes in front.
    under: Vec<Option<Rgb>>,
    lines: Vec<Line>,
    trail_len: usize,
    rank: Vec<u32>,
    stamp: Vec<u32>,
    gen: u32,
}

struct Rec {
    cell: isize,
    ang: f64,
    z: f64,
    ci: usize,
    wake: f64,
    tau: f64,
}

impl GlyphView {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        mesh: &Mesh,
        flow: &Flow,
        cols: usize,
        rows: usize,
        az: f64,
        el: f64,
        zoom: f64,
        surface_lut: &[Rgb],
        stream_lut: &[Rgb],
        frame: Rgb,
    ) -> Self {
        let area_rows = rows.saturating_sub(2);
        let (w, h) = (cols * SX, area_rows * SY);
        let cam = Camera::new(w, h, az, el, zoom);
        let n_cells = cols * area_rows;

        let mut zbuf = vec![f64::INFINITY; w * h];
        let mut col = vec![None; w * h];
        let mut cp = vec![0u8; w * h];
        rasterize_body(
            &cam,
            mesh,
            flow,
            surface_lut,
            w,
            h,
            &mut zbuf,
            &mut col,
            &mut cp,
        );

        let mut view = Self {
            cols,
            area_rows,
            w,
            base: vec![EMPTY_CELL; n_cells],
            under: vec![None; n_cells],
            lines: Vec::new(),
            trail_len: ((cols as f64 / 26.0).round() as usize).clamp(2, 6),
            rank: vec![0; n_cells],
            stamp: vec![0; n_cells],
            gen: 0,
        };
        let mut kind = vec![Kind::Empty; n_cells];
        view.build_body(&col, &mut kind);
        view.build_floor(&cam, &zbuf, frame, &mut kind);
        view.build_lines(&cam, flow, &zbuf, stream_lut, &mut kind);
        view
    }

    fn build_body(&mut self, col: &[Option<Rgb>], kind: &mut [Kind]) {
        let w = self.w;
        for r in 0..self.area_rows {
            for c in 0..self.cols {
                let mut mask = 0u8;
                let (mut sr, mut sg, mut sb, mut n) = (0u32, 0u32, 0u32, 0u32);
                for dy in 0..SY {
                    for dx in 0..SX {
                        if let Some(p) = col[(r * SY + dy) * w + c * SX + dx] {
                            mask |= 1 << (dy * SX + dx);
                            sr += p.0 as u32;
                            sg += p.1 as u32;
                            sb += p.2 as u32;
                            n += 1;
                        }
                    }
                }
                if n < 2 {
                    continue;
                }
                let avg = ((sr / n) as u8, (sg / n) as u8, (sb / n) as u8);
                let i = r * self.cols + c;
                let glyph = if mask == 0xFF {
                    '█'
                } else {
                    edge_glyph(mask)
                };
                self.base[i] = AnimCell {
                    glyph,
                    fg: Some(avg),
                    bg: None,
                    attrs: ATTR_NORMAL,
                };
                if mask == 0xFF {
                    self.under[i] = Some(avg);
                }
                kind[i] = Kind::Body;
            }
        }
    }

    /// Visit every cell along the projected 3D segment `a`-`b`.
    fn walk(cam: &Camera, a: Pt, b: Pt, w: usize, h: usize, mut f: impl FnMut(f64, f64, f64)) {
        let (Some(pa), Some(pb)) = (cam.project(a), cam.project(b)) else {
            return;
        };
        if !(pa.0.is_finite() && pa.1.is_finite() && pb.0.is_finite() && pb.1.is_finite()) {
            return;
        }
        let dx = pb.0 - pa.0;
        let dy = pb.1 - pa.1;
        let span = dx.abs().max(dy.abs());
        if !span.is_finite() || span > (8 * (w + h)) as f64 {
            return;
        }
        let n = (span * 2.0) as usize + 1;
        for i in 0..=n {
            let t = i as f64 / n as f64;
            f(pa.0 + dx * t, pa.1 + dy * t, pa.2 + (pb.2 - pa.2) * t);
        }
    }

    fn build_floor(&mut self, cam: &Camera, zbuf: &[f64], frame: Rgb, kind: &mut [Kind]) {
        let (w, h, cols, rows) = (self.w, self.area_rows * SY, self.cols, self.area_rows);
        let color = scale_rgb(frame, FLOOR_GAIN);
        let mut segs = Vec::new();
        for i in 0..14 {
            let x = -1.0 + 0.25 * i as f64;
            segs.push(((x, 0.0, -0.9), (x, 0.0, 0.9)));
        }
        for i in 0..7 {
            let z = -0.75 + 0.25 * i as f64;
            segs.push(((X0, 0.0, z), (X1, 0.0, z)));
        }
        for (a, b) in segs {
            Self::walk(cam, a, b, w, h, |x, y, z| {
                if x < 0.0 || y < 0.0 {
                    return;
                }
                let (cx, cy) = ((x as usize) / SX, (y as usize) / SY);
                if cx >= cols || cy >= rows {
                    return;
                }
                let q = (y as usize) * w + x as usize;
                let i = cy * cols + cx;
                if kind[i] == Kind::Empty && z < zbuf[q] {
                    kind[i] = Kind::Floor;
                    self.base[i] = AnimCell {
                        glyph: '·',
                        fg: Some(color),
                        bg: None,
                        attrs: ATTR_DIM,
                    };
                }
            });
        }
    }

    fn build_lines(
        &mut self,
        cam: &Camera,
        flow: &Flow,
        zbuf: &[f64],
        lut: &[Rgb],
        kind: &mut [Kind],
    ) {
        let (w, h, cols, rows) = (self.w, self.area_rows * SY, self.cols, self.area_rows);
        let maxi = lut.len() - 1;
        let limit = 4.0 * (w + h) as f64;
        let max_focus = (rows * 2 / 3).clamp(8, MAX_FOCUS);
        let picked = pick_lines_with(
            &flow.streamlines,
            max_focus,
            MAX_CONTEXT,
            SEED_GAP,
            CONTEXT_GAP,
            CONTEXT_ALPHA,
        );

        let mut traced: Vec<(usize, f64, Vec<Rec>)> = Vec::new();
        let (mut zmin, mut zmax) = (f64::INFINITY, f64::NEG_INFINITY);
        for (li, tier) in picked {
            let line = &flow.streamlines[li];
            let pts: Vec<Option<Pt>> = line.iter().map(|p| cam.project((p.0, p.1, p.2))).collect();
            let mut recs: Vec<Rec> = Vec::new();
            let mut last = (i64::MIN, i64::MIN);
            let mut tau = 0.0;
            for a in 0..line.len().saturating_sub(1) {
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
                let n = (dx.abs().max(dy.abs()) * 2.0) as usize + 1;
                let speed = line[a].3;
                let ci = (((speed - 0.2) / 1.2).clamp(0.0, 1.0) * maxi as f64) as usize;
                let dtau = dx.hypot(dy) / n as f64 / speed.max(0.15);
                let ang = dy.atan2(dx);
                for i in 0..n {
                    let t = i as f64 / n as f64;
                    let x = pa.0 + dx * t;
                    let y = pa.1 + dy * t;
                    let z = pa.2 + (pb.2 - pa.2) * t;
                    tau += dtau;
                    let cx = (x / SX as f64).floor() as i64;
                    let cy = (y / SY as f64).floor() as i64;
                    if (cx, cy) == last {
                        continue;
                    }
                    last = (cx, cy);
                    let mut cell = -1;
                    if cx >= 0 && (cx as usize) < cols && cy >= 0 && (cy as usize) < rows {
                        let q = (y as usize).min(h - 1) * w + (x as usize).min(w - 1);
                        let zb = zbuf[q];
                        if zb.is_infinite() || z < zb - 0.01 {
                            cell = (cy as usize * cols + cx as usize) as isize;
                            zmin = zmin.min(z);
                            zmax = zmax.max(z);
                        }
                    }
                    recs.push(Rec {
                        cell,
                        ang,
                        z,
                        ci,
                        wake: line[a].4,
                        tau,
                    });
                }
            }
            if recs.len() >= 2 {
                traced.push((li, tier, recs));
            }
        }

        let zspan = if zmax > zmin { zmax - zmin } else { 1.0 };
        let mut lines = Vec::with_capacity(traced.len());
        for (li, tier, recs) in traced {
            let n = recs.len();
            let mut line = Line {
                cells: Vec::with_capacity(n),
                tau: Vec::with_capacity(n),
                trail: Vec::with_capacity(n),
                head: Vec::with_capacity(n),
                color: Vec::with_capacity(n),
                phase: hash2d(li as i32, 7, 3),
            };
            for r in &recs {
                let trail = if r.wake > WAKE {
                    '~'
                } else {
                    line_glyph(r.ang)
                };
                let dir = ((r.ang / FRAC_PI_4).round() as i64).rem_euclid(8) as usize;
                let depth = ((r.z - zmin) / zspan).clamp(0.0, 1.0);
                let color = scale_rgb(lut[r.ci], tier * (1.0 - DEPTH_FADE * depth));

                if r.cell >= 0 {
                    let i = r.cell as usize;
                    let rest = scale_rgb(color, LINE_GAIN);
                    let replace = match kind[i] {
                        Kind::Empty | Kind::Floor => true,
                        Kind::Line => self.base[i].fg.is_none_or(|o| luma(rest) > luma(o)),
                        Kind::Body => false,
                    };
                    if replace {
                        kind[i] = Kind::Line;
                        self.base[i] = AnimCell {
                            glyph: trail,
                            fg: Some(rest),
                            bg: None,
                            attrs: ATTR_NORMAL,
                        };
                    }
                }
                line.cells.push(r.cell);
                line.tau.push(r.tau);
                line.trail.push(trail);
                line.head.push(HEADS[dir]);
                line.color.push(color);
            }
            lines.push(line);
        }
        self.lines = lines;
    }

    pub fn write(&mut self, surf: &mut Surface, t: f64) {
        let cols = self.cols;
        let n_cells = self.area_rows * cols;
        if surf.cols != cols || surf.rows != self.area_rows + 2 {
            return;
        }
        surf.cells[cols..cols + n_cells].copy_from_slice(&self.base);
        if !t.is_finite() {
            return;
        }
        self.gen = self.gen.wrapping_add(1);
        if self.gen == 0 {
            self.stamp.fill(0);
            self.gen = 1;
        }
        let gen = self.gen;

        let k = self.w as f64 / 180.0;
        let speed = COMET_SPEED * k;
        let spacing = (COMET_SPACING * k).max(10.0);
        let travel = (t * speed).rem_euclid(spacing * 1024.0);
        let trail_len = self.trail_len;

        for line in &self.lines {
            let total = *line.tau.last().unwrap_or(&0.0);
            let mut pos = (travel + line.phase * spacing).rem_euclid(spacing);
            while pos < total {
                let head = line.tau.partition_point(|&v| v < pos);
                if head >= line.tau.len() {
                    break;
                }
                for back in 0..trail_len.min(head + 1) {
                    let j = head - back;
                    let Ok(cell) = usize::try_from(line.cells[j]) else {
                        continue;
                    };
                    // In front of the body only the arrowhead shows, so tails don't scratch it.
                    if back > 0 && self.under[cell].is_some() {
                        continue;
                    }
                    // Heads outrank trails; nearer the head outranks farther back.
                    let heat = 1.0 - back as f64 / trail_len as f64;
                    let rank = (heat * 1000.0) as u32 + 1;
                    if self.stamp[cell] == gen && self.rank[cell] >= rank {
                        continue;
                    }
                    self.stamp[cell] = gen;
                    self.rank[cell] = rank;
                    let c = line.color[j];
                    let (glyph, fg, attrs) = if back == 0 {
                        (line.head[j], lerp_rgb(c, WHITE, 0.3), ATTR_BOLD)
                    } else {
                        (
                            line.trail[j],
                            scale_rgb(c, LINE_GAIN + (1.0 - LINE_GAIN) * heat),
                            ATTR_NORMAL,
                        )
                    };
                    surf.cells[cols + cell] = AnimCell {
                        glyph,
                        fg: Some(fg),
                        bg: self.under[cell],
                        attrs,
                    };
                }
                pos += spacing;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_glyph_matches_shapes() {
        assert_eq!(edge_glyph(0xFF), '█');
        assert_eq!(edge_glyph(0xF0), '▄');
        assert_eq!(edge_glyph(0x55), '▌');
        assert_eq!(edge_glyph(0xC0), '▂');
        // Upper half has no exact glyph (▀ is never drawn) and falls back to a close shape.
        assert_ne!(edge_glyph(0x0F), '\u{2580}');
    }

    #[test]
    fn line_glyphs_follow_direction() {
        assert_eq!(line_glyph(0.0), '─');
        assert_eq!(line_glyph(0.1), '─');
        assert_eq!(line_glyph(PI), '─');
        assert_eq!(line_glyph(0.7), '╲');
        assert_eq!(line_glyph(-0.7), '╱');
        assert_eq!(line_glyph(PI / 2.0), '│');
    }
}
