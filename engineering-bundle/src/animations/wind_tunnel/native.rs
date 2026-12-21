//! Native-pixel RGBA wind tunnel for terminals that display images (Kitty graphics protocol).
//!
//! `PixelView` renders the static scene once per camera and model: a translucent floor plate with a
//! soft cast shadow and grid, the pressure-shaded body with anti-aliased silhouettes, and depth-tested
//! stream tubes. `overlay(t)` paints only the moving tracer packets and wake smoke into one reused
//! transparent buffer, clearing just the pixels the previous frame touched.
//!
//! Both buffers are tightly packed straight-alpha RGBA, `width * height * 4` bytes, top row first.

use std::collections::HashMap;
use std::f64::consts::TAU;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use anim_core::{hash2d, Rgb};

use super::camera::{Camera, Pt};
use super::field::{Flow, H as VOXEL, LIGHT, NX, NY, NZ, X0, X1, Z0, Z1};
use super::mesh::Mesh;

const NEAR: f64 = 0.08;

// Surface shading table: pressure levels x diffuse levels, plus a separate highlight channel.
const NC: usize = 256;
const NS: usize = 64;
const S_MAX: f64 = 1.3;
const NW: usize = 32;
const BANDS: usize = 12;
const BAND_MIX: f64 = 0.2;
const FILL: (f64, f64, f64) = (0.55, 0.25, -0.8);
const SKY: f64 = 0.14;

const SUBROWS: [f64; 4] = [0.125, 0.375, 0.625, 0.875];
const SHADOW_UP: usize = 4;
const SHADOW_LEVELS: usize = 32;

// Streamlines, arrowheads and wake smoke. Times are flight times along a streamline.
const MAX_TUBES: usize = 48;
const MAX_CONTEXT: usize = 12;
const FOCUS_SCORE: f64 = 0.05;
const SEED_GAP: f64 = 0.09;
const CONTEXT_GAP: f64 = 0.24;
const CONTEXT_ALPHA: f64 = 0.5;
const LINE_ALPHA: f64 = 0.85;
const FRONT: f64 = 0.28;
const ARROW_SPACING: f64 = 86.0;
const ARROW_SPEED: f64 = 64.0;
const ARROW_LEN: f64 = 6.5;
const ARROW_ANGLE: f64 = 0.62;
const ARROW_BINS: usize = 16;
const OVERLAY_SCALE: usize = 3;
const RATE: f64 = 0.62;
const PUFF_PERIOD: f64 = 0.55;
const JITTER: f64 = 0.03;
const ALPHA_LEVELS: usize = 64;
const SMOKE: Rgb = (214, 224, 236);
const WHITE: Rgb = (255, 255, 255);

static NEXT_VIEW_ID: AtomicU64 = AtomicU64::new(1);

#[inline]
fn pack(r: u8, g: u8, b: u8, a: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16) | ((a as u32) << 24)
}

#[inline]
fn unpack_rgba(p: u32) -> (u8, u8, u8, u8) {
    (
        (p & 255) as u8,
        ((p >> 8) & 255) as u8,
        ((p >> 16) & 255) as u8,
        ((p >> 24) & 255) as u8,
    )
}

#[inline]
fn over(img: &mut [u32], i: usize, r: f64, g: f64, b: f64, a: f64) {
    let d = img[i];
    let (dr, dg, db, da_u8) = unpack_rgba(d);
    let da = da_u8 as f64 * (1.0 / 255.0);
    if da <= 0.0 {
        img[i] = pack(
            (r + 0.5) as u8,
            (g + 0.5) as u8,
            (b + 0.5) as u8,
            (a * 255.0 + 0.5) as u8,
        );
        return;
    }
    let oa = a + da * (1.0 - a);
    let k = a / oa;
    img[i] = pack(
        (dr as f64 + (r - dr as f64) * k + 0.5) as u8,
        (dg as f64 + (g - dg as f64) * k + 0.5) as u8,
        (db as f64 + (b - db as f64) * k + 0.5) as u8,
        (oa * 255.0 + 0.5) as u8,
    );
}

#[inline]
fn mix(p: u32, q: u32, w: f64) -> u32 {
    let (pr, pg, pb, pa_u8) = unpack_rgba(p);
    let (qr, qg, qb, qa_u8) = unpack_rgba(q);
    let pa = pa_u8 as f64 * (1.0 - w);
    let qa = qa_u8 as f64 * w;
    let oa = pa + qa;
    if oa < 0.5 {
        return 0;
    }
    let kp = pa / oa;
    let kq = qa / oa;
    pack(
        (pr as f64 * kp + qr as f64 * kq + 0.5) as u8,
        (pg as f64 * kp + qg as f64 * kq + 0.5) as u8,
        (pb as f64 * kp + qb as f64 * kq + 0.5) as u8,
        (oa + 0.5) as u8,
    )
}

#[inline]
fn lerp_f(a: (f64, f64, f64), b: (f64, f64, f64), t: f64) -> (f64, f64, f64) {
    (
        a.0 + (b.0 - a.0) * t,
        a.1 + (b.1 - a.1) * t,
        a.2 + (b.2 - a.2) * t,
    )
}

#[inline]
fn rgb_f(c: Rgb) -> (f64, f64, f64) {
    (c.0 as f64, c.1 as f64, c.2 as f64)
}

#[inline]
fn ramp_at(lut: &[Rgb], u: f64) -> (f64, f64, f64) {
    let m = lut.len() - 1;
    let x = u.clamp(0.0, 1.0) * m as f64;
    let k = (x as usize).min(m - 1);
    lerp_f(rgb_f(lut[k]), rgb_f(lut[k + 1]), x - k as f64)
}

#[inline]
fn norm3(x: f64, y: f64, z: f64) -> (f64, f64, f64) {
    let n = (x * x + y * y + z * z).sqrt();
    if n == 0.0 {
        (x, y, z)
    } else {
        (x / n, y / n, z / n)
    }
}

// ---------------------------------------------------------------------------
// Caches keyed by object identity: per palette, per mesh, per flow
// ---------------------------------------------------------------------------

struct MeshData {
    unit: Vec<(f64, f64, f64)>,
    corners: Vec<[(f64, f64, f64); 3]>,
    edges: Vec<(usize, usize, Vec<usize>)>,
}

struct ShadowGrid {
    grid: Vec<u8>,
    gu: usize,
    gv: usize,
    bounds: (usize, usize, usize, usize),
}

type ArrowPixels = Vec<Vec<Vec<(isize, Vec<u32>)>>>;
type ArrowStamps = (Vec<Vec<(isize, f64)>>, usize);

type ShadeCacheEntry = Option<(Vec<Rgb>, Arc<Vec<u32>>)>;
type MeshCacheEntry = (Arc<Mesh>, Arc<MeshData>);
type ShadowCacheEntry = (Arc<Flow>, Arc<ShadowGrid>);
type StampCacheEntry = Option<((i32, usize), Arc<ArrowStamps>)>;
type CoverageRow = (usize, usize, usize, Vec<(usize, f64)>);

fn shade_cache() -> &'static Mutex<ShadeCacheEntry> {
    static CACHE: OnceLock<Mutex<ShadeCacheEntry>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn mesh_cache() -> &'static Mutex<Vec<MeshCacheEntry>> {
    static CACHE: OnceLock<Mutex<Vec<MeshCacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Vec::new()))
}

fn shadow_cache() -> &'static Mutex<Vec<ShadowCacheEntry>> {
    static CACHE: OnceLock<Mutex<Vec<ShadowCacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Vec::new()))
}

fn stamp_cache() -> &'static Mutex<StampCacheEntry> {
    static CACHE: OnceLock<Mutex<StampCacheEntry>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn puff_stamps_all() -> &'static Vec<Vec<(i32, i32, f64)>> {
    static STAMPS: OnceLock<Vec<Vec<(i32, i32, f64)>>> = OnceLock::new();
    STAMPS.get_or_init(|| build_puff_stamps(6))
}

fn build_puff_stamps(max_radius: i32) -> Vec<Vec<(i32, i32, f64)>> {
    let mut out = Vec::new();
    for r in 0..=max_radius {
        let rr = r.max(1) as f64 + 0.5;
        let rr2 = rr * rr;
        let mut pts = Vec::new();
        for dy in -r..=r {
            for dx in -r..=r {
                let d = (dx * dx + dy * dy) as f64 / rr2;
                if d < 1.0 {
                    pts.push((dx, dy, (1.0 - d) * (1.0 - d)));
                }
            }
        }
        out.push(pts);
    }
    out
}

fn shade_table(lut: &[Rgb]) -> Arc<Vec<u32>> {
    let mut guard = shade_cache().lock().unwrap_or_else(|e| e.into_inner());
    if let Some((ref key, ref tbl)) = *guard {
        if key.as_slice() == lut {
            return Arc::clone(tbl);
        }
    }
    let mut tbl = vec![0u32; NC * NS];
    let step = S_MAX / NS as f64;
    for ci in 0..NC {
        let u = (ci as f64 + 0.5) / NC as f64;
        let c = ramp_at(lut, u);
        let q_u = (((u * BANDS as f64) as usize).min(BANDS - 1) as f64 + 0.5) / BANDS as f64;
        let q = ramp_at(lut, q_u);
        let (r, g, b) = lerp_f(c, q, BAND_MIX);
        let base = ci * NS;
        for si in 0..NS {
            let s = (si as f64 + 0.5) * step;
            tbl[base + si] = pack(
                ((r * s + 0.5) as usize).min(255) as u8,
                ((g * s + 0.5) as usize).min(255) as u8,
                ((b * s + 0.5) as usize).min(255) as u8,
                255,
            );
        }
    }
    let arc = Arc::new(tbl);
    *guard = Some((lut.to_vec(), Arc::clone(&arc)));
    arc
}

fn mesh_data(mesh: &Arc<Mesh>) -> Arc<MeshData> {
    {
        let guard = mesh_cache().lock().unwrap_or_else(|e| e.into_inner());
        for (m, data) in guard.iter() {
            if Arc::ptr_eq(m, mesh) {
                return Arc::clone(data);
            }
        }
    }
    let data = Arc::new(analyse(mesh));
    let mut guard = mesh_cache().lock().unwrap_or_else(|e| e.into_inner());
    guard.insert(0, (Arc::clone(mesh), Arc::clone(&data)));
    guard.truncate(4);
    data
}

fn analyse(mesh: &Mesh) -> MeshData {
    let verts = &mesh.verts;
    let tris = &mesh.tris;
    let mut raw: Vec<(f64, f64, f64)> = Vec::with_capacity(tris.len());
    let mut unit: Vec<(f64, f64, f64)> = Vec::with_capacity(tris.len());
    let mut vfaces: Vec<Vec<usize>> = vec![Vec::new(); verts.len()];
    let mut adj: HashMap<(usize, usize), Vec<usize>> = HashMap::new();

    for (t, &(a, b, c)) in tris.iter().enumerate() {
        let (x0, y0, z0) = verts[a];
        let (x1, y1, z1) = verts[b];
        let (x2, y2, z2) = verts[c];
        let (ux, uy, uz) = (x1 - x0, y1 - y0, z1 - z0);
        let (vx, vy, vz) = (x2 - x0, y2 - y0, z2 - z0);
        let cx = uy * vz - uz * vy;
        let cy = uz * vx - ux * vz;
        let cz = ux * vy - uy * vx;
        let l = (cx * cx + cy * cy + cz * cz).sqrt();
        raw.push((cx, cy, cz));
        unit.push(if l > 1e-15 {
            (cx / l, cy / l, cz / l)
        } else {
            (0.0, 0.0, 0.0)
        });
        vfaces[a].push(t);
        vfaces[b].push(t);
        vfaces[c].push(t);
        for (p, q, o) in [(a, b, c), (b, c, a), (c, a, b)] {
            let key = if p < q { (p, q) } else { (q, p) };
            adj.entry(key).or_default().push(o);
        }
    }

    let mut corners = Vec::with_capacity(tris.len());
    for (t, &(a, b, c)) in tris.iter().enumerate() {
        let (ux, uy, uz) = unit[t];
        let mut cn = [(0.0, 0.0, 0.0); 3];
        for (slot, &v) in [a, b, c].iter().enumerate() {
            let mut sx = 0.0;
            let mut sy = 0.0;
            let mut sz = 0.0;
            for &f in &vfaces[v] {
                let (fx, fy, fz) = unit[f];
                let d = fx * ux + fy * uy + fz * uz;
                if d >= 0.5 {
                    let (rx, ry, rz) = raw[f];
                    sx += rx;
                    sy += ry;
                    sz += rz;
                } else if d <= -0.5 {
                    let (rx, ry, rz) = raw[f];
                    sx -= rx;
                    sy -= ry;
                    sz -= rz;
                }
            }
            let l = (sx * sx + sy * sy + sz * sz).sqrt();
            cn[slot] = if l > 1e-15 {
                (sx / l, sy / l, sz / l)
            } else {
                (ux, uy, uz)
            };
        }
        corners.push(cn);
    }
    let edges = adj.into_iter().map(|((p, q), opp)| (p, q, opp)).collect();
    MeshData {
        unit,
        corners,
        edges,
    }
}

fn blur_grid(mut a: Vec<f64>, nu: usize, nv: usize, passes: usize) -> Vec<f64> {
    let mut b = vec![0.0; nu * nv];
    for _ in 0..passes {
        for u in 0..nu {
            let row = u * nv;
            for v in 0..nv {
                let lo = if v > 0 { v - 1 } else { v };
                let hi = if v + 1 < nv { v + 1 } else { v };
                b[row + v] = (a[row + lo] + a[row + v] + a[row + hi]) * (1.0 / 3.0);
            }
        }
        for u in 0..nu {
            let lo = (if u > 0 { u - 1 } else { u }) * nv;
            let hi = (if u + 1 < nu { u + 1 } else { u }) * nv;
            let mid = u * nv;
            for v in 0..nv {
                a[mid + v] = (b[lo + v] + b[mid + v] + b[hi + v]) * (1.0 / 3.0);
            }
        }
    }
    a
}

fn shadow_grid(flow: &Arc<Flow>) -> Arc<ShadowGrid> {
    {
        let guard = shadow_cache().lock().unwrap_or_else(|e| e.into_inner());
        for (f, data) in guard.iter() {
            if Arc::ptr_eq(f, flow) {
                return Arc::clone(data);
            }
        }
    }
    let data = Arc::new(build_shadow(flow));
    let mut guard = shadow_cache().lock().unwrap_or_else(|e| e.into_inner());
    guard.insert(0, (Arc::clone(flow), Arc::clone(&data)));
    guard.truncate(4);
    data
}

fn build_shadow(flow: &Flow) -> ShadowGrid {
    let solid = &flow.solid;
    let (lx, ly, lz) = LIGHT;
    let (kx, kz) = (-lx / ly, -lz / ly);
    let mut cast = vec![0.0; NX * NZ];
    let mut contact = vec![0.0; NX * NZ];
    let nyz = NY * NZ;
    let inv = 1.0 / VOXEL;

    for (idx, &val) in solid.iter().enumerate() {
        if val != 1 {
            continue;
        }
        let i = idx / nyz;
        let rem = idx % nyz;
        let j = rem / NZ;
        let k = rem % NZ;
        let y = (j as f64 + 0.5) * VOXEL;
        let ci = (i as f64 + 0.5 + y * kx * inv).floor() as isize;
        let ck = (k as f64 + 0.5 + y * kz * inv).floor() as isize;
        if ci >= 0 && ci < NX as isize && ck >= 0 && ck < NZ as isize {
            let v = (-1.5 * y).exp();
            let c = ci as usize * NZ + ck as usize;
            if v > cast[c] {
                cast[c] = v;
            }
        }
        if j < 3 {
            let c = i * NZ + k;
            let v = 1.0 - j as f64 / 3.0;
            if v > contact[c] {
                contact[c] = v;
            }
        }
    }

    let cast = blur_grid(cast, NX, NZ, 3);
    let contact = blur_grid(contact, NX, NZ, 1);
    let base: Vec<f64> = cast
        .iter()
        .zip(contact.iter())
        .map(|(&a, &b)| (0.62 * a + 0.5 * b).min(1.0))
        .collect();

    let up = SHADOW_UP;
    let gu = NX * up;
    let gv = NZ * up;
    let mut grid = vec![0u8; gu * gv];
    let top = (SHADOW_LEVELS - 1) as f64;
    let mut umin = gu;
    let mut umax: isize = -1;
    let mut vmin = gv;
    let mut vmax: isize = -1;

    for u in 0..gu {
        let x = (u as f64 + 0.5) / up as f64 - 0.5;
        let i0 = (x.floor() as isize).clamp(0, NX as isize - 1) as usize;
        let i1 = (i0 + 1).min(NX - 1);
        let fx = (x - i0 as f64).clamp(0.0, 1.0);
        let (r0, r1) = (i0 * NZ, i1 * NZ);
        for v in 0..gv {
            let z = (v as f64 + 0.5) / up as f64 - 0.5;
            let k0 = (z.floor() as isize).clamp(0, NZ as isize - 1) as usize;
            let k1 = (k0 + 1).min(NZ - 1);
            let fz = (z - k0 as f64).clamp(0.0, 1.0);
            let a = base[r0 + k0] + (base[r1 + k0] - base[r0 + k0]) * fx;
            let b = base[r0 + k1] + (base[r1 + k1] - base[r0 + k1]) * fx;
            let lvl = ((a + (b - a) * fz) * top + 0.5) as u8;
            if lvl > 0 {
                grid[u * gv + v] = lvl;
                umin = umin.min(u);
                umax = umax.max(u as isize);
                vmin = vmin.min(v);
                vmax = vmax.max(v as isize);
            }
        }
    }

    ShadowGrid {
        grid,
        gu,
        gv,
        bounds: (umin, (umax + 1) as usize, vmin, (vmax + 1) as usize),
    }
}

// ---------------------------------------------------------------------------
// Geometry helpers
// ---------------------------------------------------------------------------

fn clip_polygon(poly: &[Pt], eye: Pt, fwd: Pt) -> Vec<Pt> {
    let depth = |p: Pt| -> f64 {
        (p.0 - eye.0) * fwd.0 + (p.1 - eye.1) * fwd.1 + (p.2 - eye.2) * fwd.2 - NEAR
    };
    let mut out = Vec::new();
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let da = depth(a);
        let db = depth(b);
        if da >= 0.0 {
            out.push(a);
        }
        if (da >= 0.0) != (db >= 0.0) {
            let t = da / (da - db);
            out.push((
                a.0 + (b.0 - a.0) * t,
                a.1 + (b.1 - a.1) * t,
                a.2 + (b.2 - a.2) * t,
            ));
        }
    }
    out
}

fn clip_segment(a: Pt, b: Pt, eye: Pt, fwd: Pt) -> Option<(Pt, Pt)> {
    let da = (a.0 - eye.0) * fwd.0 + (a.1 - eye.1) * fwd.1 + (a.2 - eye.2) * fwd.2 - NEAR;
    let db = (b.0 - eye.0) * fwd.0 + (b.1 - eye.1) * fwd.1 + (b.2 - eye.2) * fwd.2 - NEAR;
    if da < 0.0 && db < 0.0 {
        return None;
    }
    if da < 0.0 || db < 0.0 {
        let t = da / (da - db);
        let m = (
            a.0 + (b.0 - a.0) * t,
            a.1 + (b.1 - a.1) * t,
            a.2 + (b.2 - a.2) * t,
        );
        Some(if da < 0.0 { (m, b) } else { (a, m) })
    } else {
        Some((a, b))
    }
}

#[inline]
fn px_range(lo: f64, hi: f64, max: usize) -> std::ops::Range<usize> {
    if !lo.is_finite() || !hi.is_finite() || max == 0 {
        return 0..0;
    }
    let a = (lo - 0.5).ceil();
    let b = (hi - 0.5).ceil();
    let fmax = max as f64;
    if b <= 0.0 || a >= fmax {
        return 0..0;
    }
    let start = if a <= 0.0 { 0 } else { a.min(fmax) as usize };
    let end = if b <= 0.0 { 0 } else { b.min(fmax) as usize };
    if start >= end {
        0..0
    } else {
        start..end
    }
}

#[inline]
fn floor_ceil_range(lo: f64, hi: f64, max: usize) -> std::ops::Range<usize> {
    if !lo.is_finite() || !hi.is_finite() || max == 0 {
        return 0..0;
    }
    let a = lo.floor();
    let b = hi.ceil();
    let fmax = max as f64;
    if b <= 0.0 || a >= fmax {
        return 0..0;
    }
    let start = if a <= 0.0 { 0 } else { a.min(fmax) as usize };
    let end = if b <= 0.0 { 0 } else { b.min(fmax) as usize };
    if start >= end {
        0..0
    } else {
        start..end
    }
}

fn coverage_rows(poly: &[(f64, f64)], w: usize, h: usize) -> Vec<CoverageRow> {
    let mut edges = Vec::new();
    let n = poly.len();
    for i in 0..n {
        let (mut ax, mut ay) = poly[i];
        let (mut bx, mut by) = poly[(i + 1) % n];
        if !(ax.is_finite() && ay.is_finite() && bx.is_finite() && by.is_finite()) || ay == by {
            continue;
        }
        if ay > by {
            std::mem::swap(&mut ax, &mut bx);
            std::mem::swap(&mut ay, &mut by);
        }
        edges.push((ay, by, ax, (bx - ax) / (by - ay)));
    }
    let min_y = poly.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let max_y = poly.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    let y_range = floor_ceil_range(min_y, max_y, h);
    if y_range.is_empty() {
        return Vec::new();
    }
    let fw = w as f64;
    let nsub = SUBROWS.len() as f64;
    let mut rows = Vec::new();

    for y in y_range {
        let mut spans: Vec<(f64, f64)> = Vec::with_capacity(SUBROWS.len());
        for &sub in &SUBROWS {
            let py = y as f64 + sub;
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            for &(ay, by, ax, k) in &edges {
                if ay <= py && py < by {
                    let x = ax + (py - ay) * k;
                    if x < lo {
                        lo = x;
                    }
                    if x > hi {
                        hi = x;
                    }
                }
            }
            lo = lo.max(0.0);
            hi = hi.min(fw);
            if hi > lo {
                spans.push((lo, hi));
            }
        }
        if spans.is_empty() {
            continue;
        }
        let ps = spans
            .iter()
            .map(|s| s.0)
            .fold(f64::INFINITY, f64::min)
            .floor() as usize;
        let pe = spans
            .iter()
            .map(|s| s.1)
            .fold(f64::NEG_INFINITY, f64::max)
            .ceil() as usize;
        let mut fs = pe;
        let mut fe = pe;
        if spans.len() == SUBROWS.len() {
            let a = spans
                .iter()
                .map(|s| s.0)
                .fold(f64::NEG_INFINITY, f64::max)
                .ceil() as usize;
            let b = spans
                .iter()
                .map(|s| s.1)
                .fold(f64::INFINITY, f64::min)
                .floor() as usize;
            if b > a {
                fs = a;
                fe = b;
            }
        }
        let mut partial = Vec::new();
        for x in (ps..fs).chain(fe..pe) {
            let mut cov = 0.0;
            for &(lo, hi) in &spans {
                let o = hi.min(x as f64 + 1.0) - lo.max(x as f64);
                if o > 0.0 {
                    cov += o;
                }
            }
            if cov > 0.0 {
                partial.push((x, cov / nsub));
            }
        }
        rows.push((y, fs, fe, partial));
    }
    rows
}

fn homography(src: &[(f64, f64); 4], dst: &[(f64, f64); 4]) -> [f64; 9] {
    let mut m = [[0.0_f64; 9]; 8];
    for i in 0..4 {
        let (u, v) = src[i];
        let (x, z) = dst[i];
        m[2 * i] = [u, v, 1.0, 0.0, 0.0, 0.0, -u * x, -v * x, x];
        m[2 * i + 1] = [0.0, 0.0, 0.0, u, v, 1.0, -u * z, -v * z, z];
    }
    for c in 0..8 {
        let mut p = c;
        let mut best = m[c][c].abs();
        for (r, row) in m.iter().enumerate().skip(c + 1) {
            let v = row[c].abs();
            if v > best {
                best = v;
                p = r;
            }
        }
        m.swap(c, p);
        let piv = m[c][c];
        for r in 0..8 {
            if r != c && m[r][c] != 0.0 {
                let f = m[r][c] / piv;
                let rc = m[c];
                for (k, val) in rc.iter().enumerate().skip(c) {
                    m[r][k] -= f * val;
                }
            }
        }
    }
    let mut out = [1.0_f64; 9];
    for r in 0..8 {
        out[r] = m[r][8] / m[r][r];
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn wu_line(img: &mut [u32], w: usize, h: usize, p: Pt, q: Pt, rgb: Rgb, mut a0: f64, mut a1: f64) {
    if !(p.0.is_finite() && p.1.is_finite() && q.0.is_finite() && q.1.is_finite()) {
        return;
    }
    let fw = w as f64;
    let fh = h as f64;
    if (p.0 < -1.0 && q.0 < -1.0)
        || (p.0 > fw + 1.0 && q.0 > fw + 1.0)
        || (p.1 < -1.0 && q.1 < -1.0)
        || (p.1 > fh + 1.0 && q.1 > fh + 1.0)
    {
        return;
    }
    let (mut x0, mut y0) = (p.0, p.1);
    let (mut x1, mut y1) = (q.0, q.1);
    let steep = (y1 - y0).abs() > (x1 - x0).abs();
    if steep {
        std::mem::swap(&mut x0, &mut y0);
        std::mem::swap(&mut x1, &mut y1);
    }
    if x0 > x1 {
        std::mem::swap(&mut x0, &mut x1);
        std::mem::swap(&mut y0, &mut y1);
        std::mem::swap(&mut a0, &mut a1);
    }
    let dx = x1 - x0;
    if dx < 1e-9 {
        return;
    }
    let g = (y1 - y0) / dx;
    let (major, minor) = if steep { (h, w) } else { (w, h) };
    let range = px_range(x0, x1, major);
    if range.is_empty() {
        return;
    }
    let minor_f = minor as f64;
    let (r, gg, b) = (rgb.0 as f64, rgb.1 as f64, rgb.2 as f64);
    for m in range {
        let t = (m as f64 + 0.5 - x0) / dx;
        let c = y0 + g * (m as f64 + 0.5 - x0) - 0.5;
        if !c.is_finite() || c < -2.0 || c > minor_f + 1.0 {
            continue;
        }
        let i0 = c.floor() as isize;
        let f = c - i0 as f64;
        let a = a0 + (a1 - a0) * t;
        for (mi, wt) in [(i0, 1.0 - f), (i0 + 1, f)] {
            if mi >= 0 && mi < minor as isize && wt > 0.03 {
                let idx = if steep {
                    m * w + mi as usize
                } else {
                    mi as usize * w + m
                };
                over(img, idx, r, gg, b, a * wt);
            }
        }
    }
}

fn arrow_stamps(scale: f64, width: usize) -> Arc<ArrowStamps> {
    let length = (ARROW_LEN * scale).max(2.5);
    let key = ((length * 16.0) as i32, width);
    {
        let guard = stamp_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some((k, ref cached)) = *guard {
            if k == key {
                return Arc::clone(cached);
            }
        }
    }
    let mut out = Vec::with_capacity(ARROW_BINS);
    let steps = ((length * 2.5) as usize).max(3);
    for b in 0..ARROW_BINS {
        let ang = b as f64 * TAU / ARROW_BINS as f64;
        let mut acc: HashMap<(i32, i32), f64> = HashMap::new();
        for side in [-1.0_f64, 1.0] {
            let bx = -(ang + side * ARROW_ANGLE).cos();
            let by = -(ang + side * ARROW_ANGLE).sin();
            for i in 0..=steps {
                let t = length * i as f64 / steps as f64;
                let x = bx * t;
                let y = by * t;
                let x0 = x.floor();
                let y0 = y.floor();
                let fx = x - x0;
                let fy = y - y0;
                let ix0 = x0 as i32;
                let iy0 = y0 as i32;
                for (ox, wx) in [(0_i32, 1.0 - fx), (1_i32, fx)] {
                    for (oy, wy) in [(0_i32, 1.0 - fy), (1_i32, fy)] {
                        let w = wx * wy * (2.2 / length.max(1.0));
                        if w > 0.02 {
                            *acc.entry((ix0 + ox, iy0 + oy)).or_insert(0.0) += w;
                        }
                    }
                }
            }
        }
        let entries = acc
            .into_iter()
            .map(|((dx, dy), v)| (dy as isize * width as isize + dx as isize, v.min(1.0)))
            .collect();
        out.push(entries);
    }
    let res = Arc::new((out, length as usize + 1));
    let mut guard = stamp_cache().lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some((key, Arc::clone(&res)));
    res
}

fn arrow_pixels(stamps: &[Vec<(isize, f64)>], table: &[u32], ncolors: usize) -> ArrowPixels {
    let mut out = Vec::with_capacity(stamps.len());
    for stamp in stamps {
        let mut levels = Vec::with_capacity(4);
        for lv in [0.25_f64, 0.5, 0.75, 1.0] {
            let mut entries = Vec::with_capacity(stamp.len());
            for &(off, wt) in stamp {
                let a = (wt * lv * 63.0 + 0.5) as usize;
                let colors = (0..ncolors)
                    .map(|c| table[(c * 4 + 1) * ALPHA_LEVELS + a])
                    .collect();
                entries.push((off, colors));
            }
            levels.push(entries);
        }
        out.push(levels);
    }
    out
}

fn pick_lines(lines: &[Vec<super::field::FlowPoint>]) -> Vec<(usize, f64)> {
    pick_lines_with(
        lines,
        MAX_TUBES,
        MAX_CONTEXT,
        SEED_GAP,
        CONTEXT_GAP,
        CONTEXT_ALPHA,
    )
}

/// Pick the streamlines worth drawing: "focus" lines that the body deflects or that run
/// through the wake (up to `max_focus`, seeds at least `seed_gap` apart in y-z), plus a few
/// undisturbed "context" lines (up to `max_context`, `context_gap` apart) drawn at
/// `context_alpha`. Returns `(line index, tier alpha)` sorted by line index.
pub(super) fn pick_lines_with(
    lines: &[Vec<super::field::FlowPoint>],
    max_focus: usize,
    max_context: usize,
    seed_gap: f64,
    context_gap: f64,
    context_alpha: f64,
) -> Vec<(usize, f64)> {
    let mut scored: Vec<(f64, usize, f64, f64)> = Vec::new();
    for (li, line) in lines.iter().enumerate() {
        if line.len() < 4 {
            continue;
        }
        let dev = line
            .iter()
            .map(|p| (p.3 - 1.0).abs())
            .fold(0.0_f64, f64::max);
        let wake = line.iter().map(|p| p.4).fold(0.0_f64, f64::max);
        scored.push((dev + 1.5 * wake, li, line[0].1, line[0].2));
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| b.1.cmp(&a.1)));

    let mut chosen: Vec<(usize, f64, f64, f64)> = Vec::new();
    let mut count_focus = 0usize;
    let mut count_context = 0usize;
    for (score, li, y, z) in scored {
        let focus = score >= FOCUS_SCORE;
        if focus {
            if count_focus == max_focus {
                continue;
            }
        } else if count_context == max_context {
            continue;
        }
        let gap = if focus { seed_gap } else { context_gap };
        let gap2 = gap * gap;
        if chosen
            .iter()
            .all(|&(_, cy, cz, _)| (y - cy) * (y - cy) + (z - cz) * (z - cz) >= gap2)
        {
            chosen.push((li, y, z, if focus { 1.0 } else { context_alpha }));
            if focus {
                count_focus += 1;
            } else {
                count_context += 1;
            }
        }
    }
    chosen.sort_by_key(|c| c.0);
    chosen
        .into_iter()
        .map(|(li, _, _, tier)| (li, tier))
        .collect()
}

struct TracerPath {
    t: Vec<f64>,
    vis: Vec<f64>,
    ci: Vec<usize>,
    wake: Vec<f64>,
    amp: Vec<f64>,
    ovx: Vec<isize>,
    ovy: Vec<isize>,
    bins: Vec<usize>,
    cum: Vec<f64>,
    length: f64,
    phase: f64,
    puffs: Option<(usize, usize)>,
    r0: f64,
    r1: f64,
}

impl TracerPath {
    #[allow(clippy::too_many_arguments)]
    fn new(
        li: usize,
        xs: Vec<f64>,
        ys: Vec<f64>,
        ts: Vec<f64>,
        vis: Vec<f64>,
        ci: Vec<usize>,
        wake: Vec<f64>,
        amp: Vec<f64>,
        width: usize,
    ) -> Self {
        let phase = hash2d(li as i32, 7, 3) * ARROW_SPACING;
        let inv = 1.0 / OVERLAY_SCALE as f64;
        let ovx: Vec<isize> = xs.iter().map(|&x| (x * inv) as isize).collect();
        let ovy: Vec<isize> = ys.iter().map(|&y| (y * inv) as isize).collect();
        let n = xs.len();
        let ang = TAU / ARROW_BINS as f64;
        let mut bins = Vec::with_capacity(n);
        let mut cum = Vec::with_capacity(n);
        cum.push(0.0);
        for i in 0..n {
            let a = if i > 1 { i - 2 } else { 0 };
            let b = if i + 2 < n { i + 2 } else { n - 1 };
            let dx = xs[b] - xs[a];
            let dy = ys[b] - ys[a];
            if dx == 0.0 && dy == 0.0 {
                bins.push(bins.last().copied().unwrap_or(0));
            } else {
                let raw_bin = (dy.atan2(dx) / ang).round() as i32;
                bins.push(raw_bin.rem_euclid(ARROW_BINS as i32) as usize);
            }
            if i > 0 {
                cum.push(cum[i - 1] + (xs[i] - xs[i - 1]).hypot(ys[i] - ys[i - 1]));
            }
        }
        let length = *cum.last().unwrap_or(&0.0);
        let mut wake_count = 0usize;
        let mut first_wake = 0usize;
        let mut last_wake = 0usize;
        for (i, &k) in wake.iter().enumerate() {
            if k > 0.15 {
                if wake_count == 0 {
                    first_wake = i;
                }
                last_wake = i;
                wake_count += 1;
            }
        }
        let puffs = if wake_count > 12 {
            Some((first_wake, last_wake + 1))
        } else {
            None
        };
        let scale = width as f64 / (1200.0 * OVERLAY_SCALE as f64);
        let r0 = (1.5 * scale).max(1.2);
        let r1 = 6.0 * scale;
        Self {
            t: ts,
            vis,
            ci,
            wake,
            amp,
            ovx,
            ovy,
            bins,
            cum,
            length,
            phase,
            puffs,
            r0,
            r1,
        }
    }
}

#[derive(Default)]
struct PixelScratch {
    img: Vec<u32>,
    zbuf: Vec<f32>,
    cbuf: Vec<u8>,
    sbuf: Vec<u8>,
    wbuf: Vec<u8>,
    rmin: Vec<usize>,
    rmax: Vec<isize>,
    src: Vec<u32>,
    rcov: Vec<f32>,
    rcol: Vec<u8>,
    touched: Vec<usize>,
    proj: Vec<Option<Pt>>,
}

fn lut_hash(lut: &[Rgb]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &(r, g, b) in lut {
        let v = ((r as u64) << 16) | ((g as u64) << 8) | (b as u64);
        h ^= v;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h ^ (lut.len() as u64)
}

pub struct PixelView {
    pub id: u64,
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
    ovw: usize,
    ovh: usize,
    pub ov_width: usize,
    pub ov_height: usize,
    ov: Vec<u8>,
    touched: Vec<usize>,
    prev_ov: Vec<(usize, u32)>,
    curr_ov: Vec<(usize, u32)>,
    ov_changed: bool,
    ov_table: Vec<u32>,
    ov_table_lut: u64,
    stamp_key: Option<(usize, u64)>,
    stamp_margin: usize,
    stamps: ArrowPixels,
    paths: Vec<TracerPath>,
    scratch: PixelScratch,
}

impl PixelView {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        mesh: &Arc<Mesh>,
        flow: &Arc<Flow>,
        width: usize,
        height: usize,
        az: f64,
        el: f64,
        zoom: f64,
        surface_lut: &[Rgb],
        stream_lut: &[Rgb],
        frame: Rgb,
    ) -> Self {
        let mut view = Self {
            id: 0,
            width: 0,
            height: 0,
            rgba: Vec::new(),
            ovw: 0,
            ovh: 0,
            ov_width: 0,
            ov_height: 0,
            ov: Vec::new(),
            touched: Vec::new(),
            prev_ov: Vec::new(),
            curr_ov: Vec::new(),
            ov_changed: true,
            ov_table: Vec::new(),
            ov_table_lut: 0,
            stamp_key: None,
            stamp_margin: 0,
            stamps: Vec::new(),
            paths: Vec::new(),
            scratch: PixelScratch::default(),
        };
        view.rebuild(
            mesh,
            flow,
            width,
            height,
            az,
            el,
            zoom,
            surface_lut,
            stream_lut,
            frame,
        );
        view
    }

    #[allow(clippy::too_many_arguments)]
    pub fn rebuild(
        &mut self,
        mesh: &Arc<Mesh>,
        flow: &Arc<Flow>,
        width: usize,
        height: usize,
        az: f64,
        el: f64,
        zoom: f64,
        surface_lut: &[Rgb],
        stream_lut: &[Rgb],
        frame: Rgb,
    ) {
        let cam = Camera::new(width, height, az, el, zoom);
        let n = width * height;
        let sc = &mut self.scratch;
        sc.img.clear();
        sc.img.resize(n, 0);
        sc.zbuf.clear();
        sc.zbuf.resize(n, f32::INFINITY);
        sc.cbuf.resize(n, 0);
        sc.sbuf.resize(n, 0);
        sc.wbuf.resize(n, 0);
        sc.rmin.clear();
        sc.rmin.resize(height, width);
        sc.rmax.clear();
        sc.rmax.resize(height, -1);
        sc.rcov.resize(n, 0.0);
        sc.rcol.resize(n, 0);
        sc.touched.clear();
        sc.proj.clear();
        sc.proj.extend(mesh.verts.iter().map(|&v| cam.project(v)));

        Self::render_floor(&mut sc.img, width, height, &cam, flow, frame);
        Self::render_body(
            &mut sc.img,
            &mut sc.zbuf,
            &mut sc.cbuf,
            &mut sc.sbuf,
            &mut sc.wbuf,
            &mut sc.rmin,
            &mut sc.rmax,
            width,
            height,
            &cam,
            mesh,
            flow,
            &sc.proj,
            surface_lut,
        );
        sc.src.clear();
        sc.src.extend_from_slice(&sc.img);
        Self::render_silhouettes(
            &mut sc.img,
            &sc.src,
            &sc.zbuf,
            width,
            height,
            mesh,
            &sc.proj,
        );
        let paths = Self::render_streams(
            &mut sc.img,
            &sc.zbuf,
            &mut sc.rcov,
            &mut sc.rcol,
            &mut sc.touched,
            width,
            height,
            &cam,
            flow,
            stream_lut,
        );
        for &i in &sc.touched {
            sc.rcov[i] = 0.0;
        }
        sc.touched.clear();

        self.rgba.resize(n * 4, 0);
        for (dst, &px) in self
            .rgba
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(sc.img.iter())
        {
            *dst = px.to_le_bytes();
        }

        let ovw = (width / OVERLAY_SCALE).max(1);
        let ovh = (height / OVERLAY_SCALE).max(1);
        if self.ovw != ovw || self.ovh != ovh || self.ov.len() != 4 * ovw * ovh {
            self.ovw = ovw;
            self.ovh = ovh;
            self.ov_width = ovw;
            self.ov_height = ovh;
            self.ov.clear();
            self.ov.resize(4 * ovw * ovh, 0);
            self.touched.clear();
        } else {
            for &i in &self.touched {
                let base = i * 4;
                self.ov[base] = 0;
                self.ov[base + 1] = 0;
                self.ov[base + 2] = 0;
                self.ov[base + 3] = 0;
            }
            self.touched.clear();
        }
        self.prev_ov.clear();
        self.curr_ov.clear();
        self.ov_changed = true;

        let lh = lut_hash(stream_lut);
        if self.ov_table.is_empty() || self.ov_table_lut != lh {
            self.ov_table = Self::overlay_table(stream_lut);
            self.ov_table_lut = lh;
        }
        let sk = (ovw, lh);
        if self.stamp_key != Some(sk) {
            let raw_stamps = arrow_stamps(ovw as f64 / 1200.0, ovw);
            self.stamp_margin = raw_stamps.1;
            self.stamps = arrow_pixels(&raw_stamps.0, &self.ov_table, stream_lut.len());
            self.stamp_key = Some(sk);
        }

        self.id = NEXT_VIEW_ID.fetch_add(1, Ordering::Relaxed);
        self.width = width;
        self.height = height;
        self.paths = paths;
    }

    pub fn overlay_changed(&self) -> bool {
        self.ov_changed
    }

    pub fn overlay_bytes(&self) -> &[u8] {
        &self.ov
    }

    fn render_floor(
        img: &mut [u32],
        w: usize,
        h: usize,
        cam: &Camera,
        flow: &Arc<Flow>,
        frame: Rgb,
    ) {
        let eye = cam.eye;
        let fwd = cam.forward;
        let plate = clip_polygon(
            &[(X0, 0.0, Z0), (X1, 0.0, Z0), (X1, 0.0, Z1), (X0, 0.0, Z1)],
            eye,
            fwd,
        );
        if plate.len() < 3 {
            return;
        }
        let pts: Vec<Pt> = plate.into_iter().filter_map(|p| cam.project(p)).collect();
        if pts.len() < 3 {
            return;
        }
        let (Some(&near), Some(&far)) = (
            pts.iter().max_by(|a, b| a.1.total_cmp(&b.1)),
            pts.iter().min_by(|a, b| a.1.total_cmp(&b.1)),
        ) else {
            return;
        };
        if near.1 - far.1 < 1.0 {
            return;
        }
        let zmin = pts.iter().map(|p| p.2).fold(f64::INFINITY, f64::min);
        let zmax = pts.iter().map(|p| p.2).fold(f64::NEG_INFINITY, f64::max);
        let inv_near = 1.0 / near.2;
        let inv_far = 1.0 / far.2;
        let dinv = (inv_far - inv_near) / (far.1 - near.1);
        let zspan = (zmax - zmin).max(1e-6);

        let hom = Self::floor_homography(cam);
        let sgrid = shadow_grid(flow);
        let (umin, umax, vmin, vmax) = sgrid.bounds;
        let cell = VOXEL / SHADOW_UP as f64;
        let top = (SHADOW_LEVELS - 1) as f64;
        let dark = lerp_f(rgb_f(frame), (0.0, 0.0, 0.0), 0.68);
        let far_rgb = lerp_f(rgb_f(frame), (0.0, 0.0, 0.0), 0.8);
        let poly2d: Vec<(f64, f64)> = pts.iter().map(|p| (p.0, p.1)).collect();

        for (y, fs, fe, partial) in coverage_rows(&poly2d, w, h) {
            let py = y as f64 + 0.5;
            let zc = 1.0 / (inv_near + (py - near.1) * dinv);
            let t = ((zc - zmin) / zspan).clamp(0.0, 1.0);
            let (r, g, b) = lerp_f(dark, far_rgb, t);
            let alpha = 0.62 - 0.4 * t;
            let row = y * w;
            if fe > fs {
                let px = pack(r as u8, g as u8, b as u8, (alpha * 255.0) as u8);
                img[row + fs..row + fe].fill(px);
            }
            for (x, cov) in partial {
                img[row + x] = pack(r as u8, g as u8, b as u8, (alpha * cov * 255.0 + 0.5) as u8);
            }
            let Some(ref hm) = hom else {
                continue;
            };
            if fe <= fs || umax <= umin {
                continue;
            }
            let (gx0, gz0) = Self::plane_at(hm, fs as f64 + 0.5, py);
            let (gx1, gz1) = Self::plane_at(hm, fe as f64 - 0.5, py);
            let n = fe - fs;
            let su0 = (gx0 - X0) / cell;
            let sv0 = (gz0 - Z0) / cell;
            let denom = (n.saturating_sub(1)).max(1) as f64;
            let dsu = ((gx1 - X0) / cell - su0) / denom;
            let dsv = ((gz1 - Z0) / cell - sv0) / denom;
            let mut lo: isize = 0;
            let mut hi: isize = n as isize;
            for (s0, ds, a, bnd) in [
                (su0, dsu, umin as f64, umax as f64),
                (sv0, dsv, vmin as f64, vmax as f64),
            ] {
                if ds.abs() < 1e-12 {
                    if !(a <= s0 && s0 < bnd) {
                        lo = hi;
                    }
                    continue;
                }
                let mut e0 = (a - s0) / ds;
                let mut e1 = (bnd - s0) / ds;
                if !e0.is_finite() || !e1.is_finite() {
                    lo = hi;
                    continue;
                }
                if e0 > e1 {
                    std::mem::swap(&mut e0, &mut e1);
                }
                let e0c = e0.ceil().clamp(0.0, n as f64) as isize;
                let e1c = e1.ceil().clamp(0.0, n as f64) as isize;
                lo = lo.max(e0c);
                hi = hi.min(e1c);
            }
            if lo >= hi {
                continue;
            }
            let mut shades = [0u32; SHADOW_LEVELS];
            for (k, shade) in shades.iter_mut().enumerate() {
                let s = k as f64 / top;
                *shade = pack(
                    (r * (1.0 - 0.8 * s)) as u8,
                    (g * (1.0 - 0.8 * s)) as u8,
                    (b * (1.0 - 0.8 * s)) as u8,
                    ((alpha + (0.93 - alpha) * 0.75 * s) * 255.0) as u8,
                );
            }
            let mut su = su0 + dsu * lo as f64;
            let mut sv = sv0 + dsv * lo as f64;
            let gmax_u = (sgrid.gu - 1) as f64;
            let gmax_v = (sgrid.gv - 1) as f64;
            for px in &mut img[(row + fs + lo as usize)..(row + fs + hi as usize)] {
                if su >= 0.0 && su <= gmax_u && sv >= 0.0 && sv <= gmax_v {
                    let iu = su as usize;
                    let iv = sv as usize;
                    let lvl = sgrid.grid[iu * sgrid.gv + iv];
                    if lvl > 0 {
                        *px = shades[lvl as usize];
                    }
                }
                su += dsu;
                sv += dsv;
            }
        }

        let line_f = lerp_f(rgb_f(frame), rgb_f(WHITE), 0.15);
        let rgb = (line_f.0 as u8, line_f.1 as u8, line_f.2 as u8);
        let mut segments: Vec<(Pt, Pt, f64)> = Vec::new();
        for i in 0..14 {
            let x = -1.0 + 0.25 * i as f64;
            segments.push(((x, 0.0, Z0), (x, 0.0, Z1), 0.34));
        }
        for i in 0..7 {
            let z = -0.75 + 0.25 * i as f64;
            segments.push(((X0, 0.0, z), (X1, 0.0, z), 0.34));
        }
        segments.push(((X0, 0.0, Z0), (X1, 0.0, Z0), 0.6));
        segments.push(((X0, 0.0, Z1), (X1, 0.0, Z1), 0.6));
        segments.push(((X0, 0.0, Z0), (X0, 0.0, Z1), 0.6));
        segments.push(((X1, 0.0, Z0), (X1, 0.0, Z1), 0.6));

        for (a, b, strength) in segments {
            let Some((sa, sb)) = clip_segment(a, b, eye, fwd) else {
                continue;
            };
            let (Some(pa), Some(pb)) = (cam.project(sa), cam.project(sb)) else {
                continue;
            };
            let fa = 1.0 - 0.75 * ((pa.2 - zmin) / zspan).clamp(0.0, 1.0);
            let fb = 1.0 - 0.75 * ((pb.2 - zmin) / zspan).clamp(0.0, 1.0);
            wu_line(img, w, h, pa, pb, rgb, strength * fa, strength * fb);
        }
    }

    fn floor_homography(cam: &Camera) -> Option<[f64; 9]> {
        let (eye, fwd) = (cam.eye, cam.forward);
        if fwd.1 > -1e-4 || eye.1 <= 0.0 {
            return None;
        }
        let t = -eye.1 / fwd.1;
        let cx = eye.0 + fwd.0 * t;
        let cz = eye.2 + fwd.2 * t;
        let s = 0.2 * t;
        let world = [
            (cx - s, cz - s),
            (cx + s, cz - s),
            (cx + s, cz + s),
            (cx - s, cz + s),
        ];
        let mut screen = [(0.0, 0.0); 4];
        for (i, &(x, z)) in world.iter().enumerate() {
            let p = cam.project((x, 0.0, z))?;
            screen[i] = (p.0, p.1);
        }
        Some(homography(&screen, &world))
    }

    #[inline]
    fn plane_at(hm: &[f64; 9], u: f64, v: f64) -> (f64, f64) {
        let d = hm[6] * u + hm[7] * v + 1.0;
        (
            (hm[0] * u + hm[1] * v + hm[2]) / d,
            (hm[3] * u + hm[4] * v + hm[5]) / d,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_body(
        img: &mut [u32],
        zbuf: &mut [f32],
        cbuf: &mut [u8],
        sbuf: &mut [u8],
        wbuf: &mut [u8],
        rmin: &mut [usize],
        rmax: &mut [isize],
        w: usize,
        h: usize,
        cam: &Camera,
        mesh: &Arc<Mesh>,
        flow: &Flow,
        proj: &[Option<Pt>],
        surface_lut: &[Rgb],
    ) {
        let tbl = shade_table(surface_lut);
        let mdata = mesh_data(mesh);
        let verts = &mesh.verts;
        let (ex, ey, ez) = cam.eye;
        let (lx, ly, lz) = LIGHT;
        let (fx_, fy_, fz_) = norm3(FILL.0, FILL.1, FILL.2);
        let c_scale = (NC as f64 - 1.0) / 2.2;
        let s_scale = NS as f64 / S_MAX;
        let w_top = NW as f64 - 0.01;
        let c_max = (NC - 1) as f64;
        let s_max_idx = (NS - 1) as f64;
        let w_max_idx = (NW - 1) as f64;

        for (ti, &(ia, ib, ic)) in mesh.tris.iter().enumerate() {
            let (Some(pa), Some(pb), Some(pc)) = (proj[ia], proj[ib], proj[ic]) else {
                continue;
            };
            let (x0, y0, z0) = pa;
            let (x1, y1, z1) = pb;
            let (x2, y2, z2) = pc;
            if !(x0.is_finite()
                && y0.is_finite()
                && z0.is_finite()
                && x1.is_finite()
                && y1.is_finite()
                && z1.is_finite()
                && x2.is_finite()
                && y2.is_finite()
                && z2.is_finite())
            {
                continue;
            }
            if x0.max(x1).max(x2) < 0.0
                || x0.min(x1).min(x2) > w as f64
                || y0.max(y1).max(y2) < 0.0
                || y0.min(y1).min(y2) > h as f64
            {
                continue;
            }
            let area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0);
            if area == 0.0 {
                continue;
            }

            let (ux, uy, uz) = mdata.unit[ti];
            let (vx0, vy0, vz0) = verts[ia];
            let flip = ux * (ex - vx0) + uy * (ey - vy0) + uz * (ez - vz0) < 0.0;
            let mut attrs = [(0.0_f64, 0.0_f64); 3];
            for (slot, (&(mut nx, mut ny, mut nz), &vi)) in mdata.corners[ti]
                .iter()
                .zip([ia, ib, ic].iter())
                .enumerate()
            {
                if flip {
                    nx = -nx;
                    ny = -ny;
                    nz = -nz;
                }
                let (px, py, pz) = verts[vi];
                let (vx, vy, vz) = norm3(ex - px, ey - py, ez - pz);
                let ndl = nx * lx + ny * ly + nz * lz;
                let mut s = 0.3 + SKY * ny + 0.72 * ndl.max(0.0);
                let nf = nx * fx_ + ny * fy_ + nz * fz_;
                if nf > 0.0 {
                    s += 0.2 * nf;
                }
                let (hx, hy, hz) = norm3(lx + vx, ly + vy, lz + vz);
                let nh = nx * hx + ny * hy + nz * hz;
                let spec = if nh > 0.0 { 0.55 * nh.powi(28) } else { 0.0 };
                let ndv = nx * vx + ny * vy + nz * vz;
                let rim = 1.0 - ndv.max(0.0);
                let hl = (spec + 0.2 * rim * rim * rim).min(1.0);
                attrs[slot] = (s, hl);
            }

            let cps = flow.corner_cp[ti];
            let a0 = ((cps.0 + 1.2) * c_scale).clamp(0.0, NC as f64 - 1.0);
            let a1 = ((cps.1 + 1.2) * c_scale).clamp(0.0, NC as f64 - 1.0);
            let a2 = ((cps.2 + 1.2) * c_scale).clamp(0.0, NC as f64 - 1.0);
            let s0 = (attrs[0].0 * s_scale).min(NS as f64 - 0.01);
            let s1 = (attrs[1].0 * s_scale).min(NS as f64 - 0.01);
            let s2 = (attrs[2].0 * s_scale).min(NS as f64 - 0.01);
            let h0 = attrs[0].1 * w_top;
            let h1 = attrs[1].1 * w_top;
            let h2 = attrs[2].1 * w_top;

            let (zx, zy, cx_, cy_, sx_, sy_, hx_, hy_, zb0, cb0, sb0, hb0, ox, oy);
            if area.abs() < 0.5 {
                zx = 0.0;
                zy = 0.0;
                cx_ = 0.0;
                cy_ = 0.0;
                sx_ = 0.0;
                sy_ = 0.0;
                hx_ = 0.0;
                hy_ = 0.0;
                zb0 = (z0 + z1 + z2) / 3.0;
                cb0 = (a0 + a1 + a2) / 3.0;
                sb0 = (s0 + s1 + s2) / 3.0;
                hb0 = (h0 + h1 + h2) / 3.0;
                ox = x0;
                oy = y0;
            } else {
                let inv = 1.0 / area;
                let (e1x, e1y, e2x, e2y) = (x1 - x0, y1 - y0, x2 - x0, y2 - y0);
                let grad = |v0: f64, v1: f64, v2: f64| -> (f64, f64) {
                    let (d1, d2) = (v1 - v0, v2 - v0);
                    ((d1 * e2y - d2 * e1y) * inv, (d2 * e1x - d1 * e2x) * inv)
                };
                (zx, zy) = grad(z0, z1, z2);
                (cx_, cy_) = grad(a0, a1, a2);
                (sx_, sy_) = grad(s0, s1, s2);
                (hx_, hy_) = grad(h0, h1, h2);
                zb0 = z0;
                cb0 = a0;
                sb0 = s0;
                hb0 = h0;
                ox = x0;
                oy = y0;
            }

            let mut sorted = [(x0, y0), (x1, y1), (x2, y2)];
            sorted.sort_by(|p, q| p.1.total_cmp(&q.1));
            let [(xa, ya), (xb, yb), (xc, yc)] = sorted;
            if yc - ya <= 0.0 {
                continue;
            }
            let kac = (xc - xa) / (yc - ya);
            let kab = if yb > ya { (xb - xa) / (yb - ya) } else { 0.0 };
            let kbc = if yc > yb { (xc - xb) / (yc - yb) } else { 0.0 };
            let ry_range = px_range(ya, yc, h);
            if ry_range.is_empty() {
                continue;
            }
            for y in ry_range {
                let py = y as f64 + 0.5;
                let mut xl = xa + (py - ya) * kac;
                let mut xr = if py < yb {
                    xa + (py - ya) * kab
                } else {
                    xb + (py - yb) * kbc
                };
                if xl > xr {
                    std::mem::swap(&mut xl, &mut xr);
                }
                let x_range = px_range(xl, xr, w);
                if x_range.is_empty() {
                    continue;
                }
                let xs = x_range.start;
                let xe = x_range.end;
                if xs < rmin[y] {
                    rmin[y] = xs;
                }
                if xe as isize > rmax[y] {
                    rmax[y] = xe as isize;
                }
                let dxp = xs as f64 + 0.5 - ox;
                let dyp = py - oy;
                let mut z = zb0 + zx * dxp + zy * dyp;
                let mut c = cb0 + cx_ * dxp + cy_ * dyp;
                let mut s = sb0 + sx_ * dxp + sy_ * dyp;
                let mut hh = hb0 + hx_ * dxp + hy_ * dyp;
                let row = y * w;
                for i in (row + xs)..(row + xe) {
                    let zf = z as f32;
                    if zf < zbuf[i] {
                        zbuf[i] = zf;
                        cbuf[i] = c.clamp(0.0, c_max) as u8;
                        sbuf[i] = s.clamp(0.0, s_max_idx) as u8;
                        wbuf[i] = hh.clamp(0.0, w_max_idx) as u8;
                    }
                    z += zx;
                    c += cx_;
                    s += sx_;
                    hh += hx_;
                }
            }
        }

        let hl_scale = 0.9 / (NW - 1) as f64;
        for y in 0..h {
            if rmax[y] < 0 {
                continue;
            }
            let row = y * w;
            for i in (row + rmin[y])..(row + rmax[y] as usize) {
                if zbuf[i].is_infinite() {
                    continue;
                }
                let mut v = tbl[cbuf[i] as usize * NS + sbuf[i] as usize];
                let k = wbuf[i];
                if k > 0 {
                    let f = k as f64 * hl_scale;
                    let (r, g, b, _) = unpack_rgba(v);
                    v = pack(
                        (r as f64 + (255 - r) as f64 * f) as u8,
                        (g as f64 + (255 - g) as f64 * f) as u8,
                        (b as f64 + (255 - b) as f64 * f) as u8,
                        255,
                    );
                }
                img[i] = v;
            }
        }
    }

    fn render_silhouettes(
        img: &mut [u32],
        src: &[u32],
        zbuf: &[f32],
        w: usize,
        h: usize,
        mesh: &Arc<Mesh>,
        proj: &[Option<Pt>],
    ) {
        let mdata = mesh_data(mesh);
        let fw = w as f64;
        let fh = h as f64;
        for &(p, q, ref opp) in &mdata.edges {
            let (Some(pa), Some(pb)) = (proj[p], proj[q]) else {
                continue;
            };
            if !(pa.0.is_finite()
                && pa.1.is_finite()
                && pa.2.is_finite()
                && pb.0.is_finite()
                && pb.1.is_finite()
                && pb.2.is_finite())
            {
                continue;
            }
            if (pa.0 < -1.0 && pb.0 < -1.0)
                || (pa.0 > fw + 1.0 && pb.0 > fw + 1.0)
                || (pa.1 < -1.0 && pb.1 < -1.0)
                || (pa.1 > fh + 1.0 && pb.1 > fh + 1.0)
            {
                continue;
            }
            let (mut ax, mut ay, mut az_) = pa;
            let (mut bx, mut by, mut bz) = pb;
            let dx = bx - ax;
            let dy = by - ay;
            if opp.len() == 2 {
                let (Some(o1), Some(o2)) = (proj[opp[0]], proj[opp[1]]) else {
                    continue;
                };
                if (dx * (o1.1 - ay) - dy * (o1.0 - ax)) * (dx * (o2.1 - ay) - dy * (o2.0 - ax))
                    < 0.0
                {
                    continue;
                }
            }
            let steep = dy.abs() > dx.abs();
            if steep {
                std::mem::swap(&mut ax, &mut ay);
                std::mem::swap(&mut bx, &mut by);
            }
            if ax > bx {
                std::mem::swap(&mut ax, &mut bx);
                std::mem::swap(&mut ay, &mut by);
                std::mem::swap(&mut az_, &mut bz);
            }
            let span = bx - ax;
            if span < 1e-9 {
                continue;
            }
            let g = (by - ay) / span;
            let gz = (bz - az_) / span;
            let (major, minor) = if steep { (h, w) } else { (w, h) };
            let range = px_range(ax, bx, major);
            if range.is_empty() {
                continue;
            }
            let minor_f = minor as f64;
            for m in range {
                let cm = m as f64 + 0.5;
                let yl = ay + (cm - ax) * g;
                if !yl.is_finite() || yl < -2.0 || yl > minor_f + 1.0 {
                    continue;
                }
                let cell = yl.floor() as isize;
                let off = yl - (cell as f64 + 0.5);
                let wt = 0.5 - off.abs();
                if wt < 0.02 {
                    continue;
                }
                let other = if off > 0.0 { cell + 1 } else { cell - 1 };
                if cell < 0 || cell >= minor as isize || other < 0 || other >= minor as isize {
                    continue;
                }
                let (pi, ni) = if steep {
                    (m * w + cell as usize, m * w + other as usize)
                } else {
                    (cell as usize * w + m, other as usize * w + m)
                };
                let ze = az_ + (cm - ax) * gz;
                let tol = 0.04 * ze + 0.02;
                if (zbuf[pi] as f64 - ze).abs() > tol && (zbuf[ni] as f64 - ze).abs() > tol {
                    continue;
                }
                img[pi] = mix(src[pi], src[ni], wt);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_streams(
        img: &mut [u32],
        zbuf: &[f32],
        rcov: &mut [f32],
        rcol: &mut [u8],
        touched: &mut Vec<usize>,
        w: usize,
        h: usize,
        cam: &Camera,
        flow: &Flow,
        stream_lut: &[Rgb],
    ) -> Vec<TracerPath> {
        let focal = cam.focal;
        let maxi = stream_lut.len() - 1;
        let mut paths = Vec::new();
        let (lo_x, hi_x, lo_y, hi_y) = (1.0, w as f64 - 1.0, 1.0, h as f64 - 1.0);
        if hi_x <= lo_x || hi_y <= lo_y {
            return paths;
        }

        for (li, tier) in pick_lines(&flow.streamlines) {
            let line = &flow.streamlines[li];
            let proj: Vec<Option<Pt>> = line.iter().map(|p| cam.project((p.0, p.1, p.2))).collect();
            let mut times = Vec::with_capacity(line.len());
            times.push(0.0);
            for a in 0..(line.len() - 1) {
                let p = line[a];
                let q = line[a + 1];
                let ds = ((q.0 - p.0).powi(2) + (q.1 - p.1).powi(2) + (q.2 - p.2).powi(2)).sqrt();
                times.push(times[a] + ds / p.3.max(0.15));
            }
            let t_end = times.last().copied().unwrap_or(0.0);
            let mut sx = Vec::new();
            let mut sy = Vec::new();
            let mut st = Vec::new();
            let mut sv = Vec::new();
            let mut sc = Vec::new();
            let mut sw = Vec::new();
            let mut sa = Vec::new();

            for a in 0..(line.len() - 1) {
                let (Some(pa), Some(pb)) = (proj[a], proj[a + 1]) else {
                    continue;
                };
                if !(pa.0.is_finite()
                    && pa.1.is_finite()
                    && pa.2.is_finite()
                    && pb.0.is_finite()
                    && pb.1.is_finite()
                    && pb.2.is_finite())
                {
                    continue;
                }
                let (dx, dy) = (pb.0 - pa.0, pb.1 - pa.1);
                let mut t0 = 0.0_f64;
                let mut t1 = 1.0_f64;
                for (p0, d, lo_b, hi_b) in [(pa.0, dx, lo_x, hi_x), (pa.1, dy, lo_y, hi_y)] {
                    if d == 0.0 {
                        if !(lo_b <= p0 && p0 < hi_b) {
                            t0 = 1.0;
                            t1 = 0.0;
                        }
                        continue;
                    }
                    let mut e0 = (lo_b - p0) / d;
                    let mut e1 = (hi_b - p0) / d;
                    if e0 > e1 {
                        std::mem::swap(&mut e0, &mut e1);
                    }
                    t0 = t0.max(e0);
                    t1 = t1.min(e1);
                }
                if t0 >= t1 || !t0.is_finite() || !t1.is_finite() {
                    continue;
                }
                let clipped_span = ((t1 - t0) * dx.abs().max(dy.abs())).min((w + h) as f64 * 2.0);
                if !clipped_span.is_finite() {
                    continue;
                }
                let clipped_steps = (clipped_span as usize) + 1;
                let horiz = dx.abs() >= dy.abs();
                let (la, lb) = (line[a], line[a + 1]);
                let (ta, tb) = (times[a], times[a + 1]);
                let (za, dz) = (pa.2, pb.2 - pa.2);
                let dt_seg = (t1 - t0) / clipped_steps as f64;
                for k in 0..clipped_steps {
                    let t = t0 + dt_seg * k as f64;
                    let fx = pa.0 + dx * t;
                    let fy = pa.1 + dy * t;
                    if !(lo_x <= fx && fx < hi_x && lo_y <= fy && fy < hi_y) {
                        continue;
                    }
                    let z = za + dz * t;
                    let speed = la.3 + (lb.3 - la.3) * t;
                    let wake = la.4 + (lb.4 - la.4) * t;
                    let ft = ta + (tb - ta) * t;
                    let fade = tier * 1.0_f64.min(ft * 4.0).min((t_end - ft) * 1.6);
                    let u = (speed - 0.2) * (1.0 / 1.2);
                    let ci = if u <= 0.0 {
                        0
                    } else if u >= 1.0 {
                        maxi
                    } else {
                        (u * maxi as f64) as usize
                    };
                    let (ix, iy) = (fx as usize, fy as usize);
                    let pair = if horiz {
                        let wy = fy - iy as f64;
                        let i1 = iy * w + ix;
                        [(i1, 1.0 - wy), (i1 + w, wy)]
                    } else {
                        let wx = fx - ix as f64;
                        let i1 = iy * w + ix;
                        [(i1, 1.0 - wx), (i1 + 1, wx)]
                    };
                    let mut vis = 0.0_f64;
                    for (i, wgt) in pair {
                        if wgt <= 0.02 {
                            continue;
                        }
                        let zb = zbuf[i] as f64;
                        let att = if zb.is_infinite() {
                            fade
                        } else if z < zb - 0.01 {
                            FRONT * fade
                        } else {
                            continue;
                        };
                        if att > vis {
                            vis = att;
                        }
                        let e = (wgt * att) as f32;
                        if e > rcov[i] {
                            if rcov[i] == 0.0 {
                                touched.push(i);
                            }
                            rcov[i] = e;
                            rcol[i] = ci as u8;
                        }
                    }
                    if k % 3 != 0 {
                        continue;
                    }
                    sx.push(fx);
                    sy.push(fy);
                    st.push(ft);
                    sv.push(vis);
                    sc.push(ci);
                    sw.push(wake);
                    sa.push(if wake > 0.05 {
                        wake * JITTER * focal / z
                    } else {
                        0.0
                    });
                }
            }
            if st.len() > 8 {
                paths.push(TracerPath::new(li, sx, sy, st, sv, sc, sw, sa, w));
            }
        }

        let inv255 = 1.0 / 255.0;
        for &i in touched.iter() {
            let (r, g, b) = stream_lut[rcol[i] as usize];
            let a = rcov[i] as f64 * LINE_ALPHA;
            let d = img[i];
            let (dr, dg, db, da_u8) = unpack_rgba(d);
            let da = da_u8 as f64 * inv255;
            let oa = a + da * (1.0 - a);
            let k = a / oa;
            img[i] = pack(
                (dr as f64 + (r as f64 - dr as f64) * k + 0.5) as u8,
                (dg as f64 + (g as f64 - dg as f64) * k + 0.5) as u8,
                (db as f64 + (b as f64 - db as f64) * k + 0.5) as u8,
                (oa * 255.0 + 0.5) as u8,
            );
        }
        paths
    }

    fn overlay_table(stream_lut: &[Rgb]) -> Vec<u32> {
        let mut out = Vec::with_capacity(stream_lut.len() * 4 * ALPHA_LEVELS);
        for &c in stream_lut {
            let cf = rgb_f(c);
            let wf = rgb_f(WHITE);
            let sf = rgb_f(SMOKE);
            for tone in [
                lerp_f(cf, wf, 0.3),
                lerp_f(cf, wf, 0.55),
                lerp_f(cf, wf, 0.88),
                lerp_f(cf, sf, 0.6),
            ] {
                let (r, g, b) = (tone.0 as u8, tone.1 as u8, tone.2 as u8);
                for k in 0..ALPHA_LEVELS {
                    out.push(pack(
                        r,
                        g,
                        b,
                        (k as f64 / (ALPHA_LEVELS - 1) as f64 * 255.0 + 0.5) as u8,
                    ));
                }
            }
        }
        out
    }

    #[inline]
    fn ov_is_zero(ov: &[u8], q: usize) -> bool {
        let base = q * 4;
        ov[base] == 0 && ov[base + 1] == 0 && ov[base + 2] == 0 && ov[base + 3] == 0
    }

    #[inline]
    fn ov_write(ov: &mut [u8], q: usize, px: u32) {
        let base = q * 4;
        ov[base..base + 4].copy_from_slice(&px.to_le_bytes());
    }

    pub fn overlay(&mut self, t: f64) -> &[u8] {
        for &i in &self.touched {
            let base = i * 4;
            self.ov[base] = 0;
            self.ov[base + 1] = 0;
            self.ov[base + 2] = 0;
            self.ov[base + 3] = 0;
        }
        self.touched.clear();

        let (w, h) = (self.ovw, self.ovh);
        let margin = self.stamp_margin as isize;
        let hi_x = w as isize - margin;
        let hi_y = h as isize - margin;
        let k = w as f64 / 600.0;
        let speed = ARROW_SPEED * k;
        let spacing = (ARROW_SPACING * k).max(12.0);
        let puff_stamps = puff_stamps_all();

        for path in &self.paths {
            let total = path.length;
            let mut pos = (t * speed + path.phase).rem_euclid(spacing);
            while pos < total {
                let s = path.cum.partition_point(|&v| v < pos);
                if s >= path.cum.len() {
                    break;
                }
                let v = path.vis[s];
                if v != 0.0 {
                    let ix = path.ovx[s];
                    let iy = path.ovy[s];
                    if margin <= ix && ix < hi_x && margin <= iy && iy < hi_y {
                        let centre = iy * w as isize + ix;
                        let ci_s = path.ci[s];
                        let lv = if v < 0.35 {
                            0
                        } else if v < 0.6 {
                            1
                        } else if v < 0.85 {
                            2
                        } else {
                            3
                        };
                        for &(off, ref cols) in &self.stamps[path.bins[s]][lv] {
                            let q = (centre + off) as usize;
                            if Self::ov_is_zero(&self.ov, q) {
                                self.touched.push(q);
                            }
                            Self::ov_write(&mut self.ov, q, cols[ci_s]);
                        }
                    }
                }
                pos += spacing;
            }
            if let Some((start, stop)) = path.puffs {
                Self::render_puffs(
                    path,
                    start,
                    stop,
                    t,
                    w,
                    h,
                    &self.ov_table,
                    puff_stamps,
                    &mut self.ov,
                    &mut self.touched,
                );
            }
        }
        self.curr_ov.clear();
        for &q in &self.touched {
            let base = q * 4;
            let px = u32::from_le_bytes([
                self.ov[base],
                self.ov[base + 1],
                self.ov[base + 2],
                self.ov[base + 3],
            ]);
            self.curr_ov.push((q, px));
        }
        self.ov_changed = self.curr_ov != self.prev_ov;
        std::mem::swap(&mut self.prev_ov, &mut self.curr_ov);
        &self.ov
    }

    #[allow(clippy::too_many_arguments)]
    fn render_puffs(
        path: &TracerPath,
        start: usize,
        stop: usize,
        t: f64,
        w: usize,
        h: usize,
        table: &[u32],
        puff_stamps: &[Vec<(i32, i32, f64)>],
        ov: &mut [u8],
        touched: &mut Vec<usize>,
    ) {
        let st = &path.t;
        let t0 = st[start];
        let t1 = st[stop - 1];
        let life = (t1 - t0).max(1e-6);
        let clock = t * RATE * 0.8 + path.phase;
        let mut pos = t0 + clock.rem_euclid(PUFF_PERIOD);
        while pos < t1 {
            let s = start + st[start..stop].partition_point(|&v| v < pos);
            if s >= stop {
                break;
            }
            let age = (pos - t0) / life;
            let vis = path.vis[s];
            if vis != 0.0 {
                let amp = path.amp[s] * (1.6 / OVERLAY_SCALE as f64);
                let k = (pos * 7.0) as i32 as f64;
                let cx = path.ovx[s] as f64 + amp * (t * 2.3 + k).sin();
                let cy = path.ovy[s] as f64 + amp * (t * 1.9 + k * 1.3).cos();
                let radius = path.r0 + path.r1 * age;
                let ri = (radius as usize).clamp(1, puff_stamps.len() - 1);
                let strength = 0.45 * path.wake[s] * (1.0 - age) * vis;
                let ix = cx as i32;
                let iy = cy as i32;
                let ri_i = ri as i32;
                if strength > 0.01
                    && ri_i <= ix
                    && ix < w as i32 - ri_i
                    && ri_i <= iy
                    && iy < h as i32 - ri_i
                {
                    let centre = iy as isize * w as isize + ix as isize;
                    let base = (path.ci[s] * 4 + 3) * ALPHA_LEVELS;
                    for &(dx, dy, wt) in &puff_stamps[ri] {
                        let q = (centre + dy as isize * w as isize + dx as isize) as usize;
                        if Self::ov_is_zero(ov, q) {
                            touched.push(q);
                        }
                        Self::ov_write(ov, q, table[base + (wt * strength * 63.0 + 0.5) as usize]);
                    }
                }
            }
            pos += PUFF_PERIOD;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animations::wind_tunnel::field::build_flow;
    use crate::animations::wind_tunnel::mesh::{get_preset, prepare, PRESET_NAMES};
    use anim_core::build_oklab_lut;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    #[test]
    fn pixel_view_c1_sweep_no_panic_no_hang() {
        let surface_lut = Arc::new(build_oklab_lut(&[(65, 62, 202), (252, 58, 60)], 64));
        let stream_lut = Arc::new(build_oklab_lut(&[(89, 110, 250), (255, 187, 84)], 64));
        let frame = (113, 145, 170);

        // Generous per-render budget in debug, tighter in release.
        let budget = if cfg!(debug_assertions) {
            Duration::from_secs(3)
        } else {
            Duration::from_millis(250)
        };

        // Precompute meshes & flows for all presets once.
        let prepared: Vec<(&'static str, Arc<Mesh>, Arc<Flow>)> = PRESET_NAMES
            .iter()
            .map(|&name| {
                let (factory, on_floor) = get_preset(name).unwrap();
                let mesh = Arc::new(prepare(&factory(), on_floor, 0.0).unwrap());
                let flow = Arc::new(build_flow(&mesh));
                (name, mesh, flow)
            })
            .collect();

        // Spawn one worker thread per (preset, zoom) pair for fast parallel sweep.
        let zooms = [1.0_f64, 1.5, 2.5];
        let els = [2.0_f64, 12.0, 30.0, 60.0];
        let mut handles = Vec::new();
        for &(name, ref mesh, ref flow) in &prepared {
            for &zoom in &zooms {
                let mesh = Arc::clone(mesh);
                let flow = Arc::clone(flow);
                let surface_lut = Arc::clone(&surface_lut);
                let stream_lut = Arc::clone(&stream_lut);
                let (tx, rx) = mpsc::channel::<Result<(f64, f64, Duration), String>>();
                let handle = std::thread::spawn(move || {
                    let mut pv: Option<PixelView> = None;
                    for az_i in (0..360).step_by(5) {
                        let az = az_i as f64;
                        for &el in &els {
                            let t0 = Instant::now();
                            if let Some(ref mut v) = pv {
                                v.rebuild(
                                    &mesh,
                                    &flow,
                                    640,
                                    360,
                                    az,
                                    el,
                                    zoom,
                                    &surface_lut,
                                    &stream_lut,
                                    frame,
                                );
                            } else {
                                pv = Some(PixelView::new(
                                    &mesh,
                                    &flow,
                                    640,
                                    360,
                                    az,
                                    el,
                                    zoom,
                                    &surface_lut,
                                    &stream_lut,
                                    frame,
                                ));
                            }
                            let dt = t0.elapsed();
                            let _ = tx.send(Ok((az, el, dt)));
                        }
                    }
                    // Also sweep the two historical C1 trigger angles (az=71 el=2, az=131 el=60)
                    // plus odd dimensions.
                    for &(w, h, az, el) in &[
                        (640, 360, 71.0, 2.0),
                        (640, 360, 131.0, 60.0),
                        (641, 361, 71.0, 2.0),
                        (319, 179, 131.0, 60.0),
                        (101, 53, 215.0, 45.0),
                    ] {
                        let t0 = Instant::now();
                        if let Some(ref mut v) = pv {
                            v.rebuild(
                                &mesh,
                                &flow,
                                w,
                                h,
                                az,
                                el,
                                zoom,
                                &surface_lut,
                                &stream_lut,
                                frame,
                            );
                        }
                        let dt = t0.elapsed();
                        let _ = tx.send(Ok((az, el, dt)));
                    }
                });
                handles.push((name, zoom, rx, handle));
            }
        }

        let expected = 72 * els.len() + 5;
        for (name, zoom, rx, handle) in handles {
            for _ in 0..expected {
                match rx.recv_timeout(budget) {
                    Ok(Ok((az, el, dt))) => {
                        assert!(
                            dt <= budget,
                            "preset={name} zoom={zoom} az={az} el={el} exceeded budget: {dt:?} > {budget:?}"
                        );
                    }
                    Ok(Err(e)) => panic!("preset={name} zoom={zoom} error: {e}"),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        panic!("preset={name} zoom={zoom} HUNG (> {budget:?})");
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        panic!("preset={name} zoom={zoom} PANICKED");
                    }
                }
            }
            handle.join().expect("worker thread panicked");
        }
    }
}
