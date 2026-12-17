//! View-independent flow field: voxel occupancy, velocity, streamlines, surface Cp and Cd.
//!
//! The model is a heuristic, not a solver: surface-normal deflection plus a shadow
//! wake shaped to read like CFD output. Cp and Cd are illustrative only.

use anim_core::{hash2d, smoothstep, value_noise2d};

use super::mesh::Mesh;

pub const X0: f64 = -1.1;
pub const X1: f64 = 2.3;
pub const Y0: f64 = 0.0;
pub const Y1: f64 = 1.3;
pub const Z0: f64 = -0.9;
pub const Z1: f64 = 0.9;
pub const H: f64 = 0.05;
pub const NX: usize = 68; // round((X1 - X0) / H)
pub const NY: usize = 26; // round((Y1 - Y0) / H)
pub const NZ: usize = 36; // round((Z1 - Z0) / H)
pub const NYZ: usize = NY * NZ;
pub const N: usize = NX * NYZ;

const INV_H: f64 = 1.0 / H;
const DIST_CAP: usize = 12;
const STEP: f64 = 0.04;
const MAX_STEPS: usize = 300;
const SEEDS_Y: usize = 9;
const SEEDS_Z: usize = 13;

pub const LIGHT: (f64, f64, f64) = {
    let lx = -0.5;
    let ly = 0.8;
    let lz = 0.35;
    // sqrt(-0.5^2 + 0.8^2 + 0.35^2) = sqrt(1.0125) = 1.0062305898749053
    let ll = 1.0062305898749053;
    (lx / ll, ly / ll, lz / ll)
};

const CP_FLANK: f64 = 1.0 - 2.25 * (1.0 - 0.17 * 0.17);
const CP_BASE: f64 = -0.4;
const CF: f64 = 0.004;

pub type FlowPoint = (f64, f64, f64, f64, f64);

#[derive(Clone, Debug)]
pub struct Flow {
    pub solid: Vec<u8>,
    pub streamlines: Vec<Vec<FlowPoint>>,
    pub corner_cp: Vec<(f64, f64, f64)>,
    pub corner_lum: Vec<(f64, f64, f64)>,
    pub cd: f64,
    pub a_ref: f64,
}

#[inline]
fn voxel(x: f64, y: f64, z: f64) -> Option<usize> {
    if x < X0 || y < Y0 || z < Z0 {
        return None;
    }
    let i = ((x - X0) * INV_H) as usize;
    let j = ((y - Y0) * INV_H) as usize;
    let k = ((z - Z0) * INV_H) as usize;
    if i >= NX || j >= NY || k >= NZ {
        return None;
    }
    Some((i * NY + j) * NZ + k)
}

fn surface_voxels(mesh: &Mesh) -> Vec<u8> {
    let mut surf = vec![0u8; N];
    let verts = &mesh.verts;
    let lim = 0.5 * H;
    for &(a, b, c) in &mesh.tris {
        let (x0, y0, z0) = verts[a];
        let (x1, y1, z1) = verts[b];
        let (x2, y2, z2) = verts[c];
        let (ax, ay, az) = (x1 - x0, y1 - y0, z1 - z0);
        let (bx, by, bz) = (x2 - x0, y2 - y0, z2 - z0);
        let (cx, cy, cz) = (x2 - x1, y2 - y1, z2 - z1);
        let longest = (ax * ax + ay * ay + az * az)
            .max(bx * bx + by * by + bz * bz)
            .max(cx * cx + cy * cy + cz * cz)
            .sqrt();
        let n = ((longest / lim).ceil() as usize).max(1);
        let inv = 1.0 / n as f64;
        let (ax, ay, az) = (ax * inv, ay * inv, az * inv);
        let (bx, by, bz) = (bx * inv, by * inv, bz * inv);
        for s in 0..=n {
            let (px, py, pz) = (x0 + ax * s as f64, y0 + ay * s as f64, z0 + az * s as f64);
            for t in 0..=(n - s) {
                if let Some(idx) = voxel(px + bx * t as f64, py + by * t as f64, pz + bz * t as f64)
                {
                    surf[idx] = 1;
                }
            }
        }
    }
    surf
}

const PY: usize = NY + 2;
const PZ: usize = NZ + 2;
const PYZ: usize = PY * PZ;
const P: usize = (NX + 2) * PYZ;

const NEIGH: [isize; 6] = [
    1,
    -1,
    PZ as isize,
    -(PZ as isize),
    PYZ as isize,
    -(PYZ as isize),
];

fn solid_from_surface(surf: &[u8]) -> Vec<u8> {
    let mut state = vec![1u8; P];
    for i in 0..NX {
        for j in 0..NY {
            let u = (i * NY + j) * NZ;
            let p = ((i + 1) * PY + j + 1) * PZ + 1;
            state[p..p + NZ].copy_from_slice(&surf[u..u + NZ]);
        }
    }

    let mut stack: Vec<usize> = Vec::new();
    for i in 0..NX {
        for j in 0..NY {
            let edge_ij = i == 0 || i == NX - 1 || j == 0 || j == NY - 1;
            let base = ((i + 1) * PY + j + 1) * PZ + 1;
            if edge_ij {
                for p in base..base + NZ {
                    if state[p] == 0 {
                        state[p] = 2;
                        stack.push(p);
                    }
                }
            } else {
                for p in [base, base + NZ - 1] {
                    if state[p] == 0 {
                        state[p] = 2;
                        stack.push(p);
                    }
                }
            }
        }
    }

    while let Some(p) = stack.pop() {
        for &d in &NEIGH {
            let q = (p as isize + d) as usize;
            if state[q] == 0 {
                state[q] = 2;
                stack.push(q);
            }
        }
    }

    let mut solid = vec![0u8; N];
    for i in 0..NX {
        for j in 0..NY {
            let u = (i * NY + j) * NZ;
            let p = ((i + 1) * PY + j + 1) * PZ + 1;
            for k in 0..NZ {
                solid[u + k] = if state[p + k] == 2 { 0 } else { 1 };
            }
        }
    }
    solid
}

fn distance(solid: &[u8]) -> Vec<f64> {
    const FAR: u8 = 255;
    const WALL: u8 = 254;
    let mut state = vec![WALL; P];
    let mut frontier: Vec<usize> = Vec::new();
    for i in 0..NX {
        for j in 0..NY {
            let u = (i * NY + j) * NZ;
            let p = ((i + 1) * PY + j + 1) * PZ + 1;
            for k in 0..NZ {
                if solid[u + k] != 0 {
                    state[p + k] = 0;
                    frontier.push(p + k);
                } else {
                    state[p + k] = FAR;
                }
            }
        }
    }

    for level in 1..DIST_CAP {
        let mut nxt: Vec<usize> = Vec::new();
        for &p in &frontier {
            for &d in &NEIGH {
                let q = (p as isize + d) as usize;
                if state[q] == FAR {
                    state[q] = level as u8;
                    nxt.push(q);
                }
            }
        }
        if nxt.is_empty() {
            break;
        }
        frontier = nxt;
    }

    let mut out = vec![0.0; N];
    for i in 0..NX {
        for j in 0..NY {
            let u = (i * NY + j) * NZ;
            let p = ((i + 1) * PY + j + 1) * PZ + 1;
            for k in 0..NZ {
                let v = state[p + k];
                out[u + k] = if v >= WALL {
                    DIST_CAP as f64
                } else {
                    v as f64
                };
            }
        }
    }
    out
}

fn shifted(a: &[f64], stride: usize, period: usize) -> (Vec<f64>, Vec<f64>) {
    let mut plus = Vec::with_capacity(a.len());
    let mut minus = Vec::with_capacity(a.len());
    for s in (0..a.len()).step_by(period) {
        let blk = &a[s..s + period];
        plus.extend_from_slice(&blk[stride..]);
        plus.extend_from_slice(&blk[period - stride..]);
        minus.extend_from_slice(&blk[..stride]);
        minus.extend_from_slice(&blk[..period - stride]);
    }
    (plus, minus)
}

const AXES: [(usize, usize); 3] = [(NYZ, N), (NZ, NYZ), (1, NZ)];

fn blur3(mut a: Vec<f64>) -> Vec<f64> {
    for &(stride, period) in &AXES {
        let (plus, minus) = shifted(&a, stride, period);
        for i in 0..a.len() {
            a[i] = (minus[i] + a[i] + plus[i]) / 3.0;
        }
    }
    a
}

fn normals(dist: &[f64]) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let mut grads: [Vec<f64>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for (ax, &(stride, period)) in AXES.iter().enumerate() {
        let (plus, minus) = shifted(dist, stride, period);
        grads[ax] = plus
            .iter()
            .zip(minus.iter())
            .map(|(p, m)| p - m)
            .collect();
    }
    let mut nx = Vec::with_capacity(N);
    let mut ny = Vec::with_capacity(N);
    let mut nz = Vec::with_capacity(N);
    for idx in 0..N {
        let gx = grads[0][idx];
        let gy = grads[1][idx];
        let gz = grads[2][idx];
        let l2 = gx * gx + gy * gy + gz * gz;
        if l2 < 1e-12 {
            nx.push(0.0);
            ny.push(0.0);
            nz.push(0.0);
        } else {
            let inv = 1.0 / l2.sqrt();
            nx.push(gx * inv);
            ny.push(gy * inv);
            nz.push(gz * inv);
        }
    }
    (nx, ny, nz)
}

fn box3x3(a: &[f64]) -> Vec<f64> {
    let mut out = vec![0.0; NYZ];
    for j in 0..NY {
        let j0 = j.saturating_sub(1);
        let j1 = (j + 2).min(NY);
        for k in 0..NZ {
            let k0 = k.saturating_sub(1);
            let k1 = (k + 2).min(NZ);
            let mut s = 0.0;
            for jj in j0..j1 {
                let row = jj * NZ;
                for kk in k0..k1 {
                    s += a[row + kk];
                }
            }
            out[j * NZ + k] = s / 9.0;
        }
    }
    out
}

fn wake(solid: &[u8]) -> (Vec<f64>, usize) {
    let mut first = vec![-1_isize; NYZ];
    let mut last = vec![-1_isize; NYZ];
    for i in 0..NX {
        let base = i * NYZ;
        let slice = &solid[base..base + NYZ];
        if !slice.contains(&1) {
            continue;
        }
        for jk in 0..NYZ {
            if slice[jk] != 0 {
                if first[jk] < 0 {
                    first[jk] = i as isize;
                }
                last[jk] = i as isize;
            }
        }
    }
    let shadow: Vec<f64> = first
        .iter()
        .map(|&f| if f >= 0 { 1.0 } else { 0.0 })
        .collect();
    let shadowed = first.iter().filter(|&&f| f >= 0).count();
    let sb = box3x3(&box3x3(&shadow));

    for _ in 0..2 {
        let mut nf = first.clone();
        let mut nl = last.clone();
        for j in 0..NY {
            let j0 = j.saturating_sub(1);
            let j1 = (j + 2).min(NY);
            for k in 0..NZ {
                let jk = j * NZ + k;
                if first[jk] >= 0 {
                    continue;
                }
                let k0 = k.saturating_sub(1);
                let k1 = (k + 2).min(NZ);
                for jj in j0..j1 {
                    for kk in k0..k1 {
                        let nidx = jj * NZ + kk;
                        let f = first[nidx];
                        if f >= 0 {
                            if nf[jk] < 0 || f < nf[jk] {
                                nf[jk] = f;
                            }
                            nl[jk] = nl[jk].max(last[nidx]);
                        }
                    }
                }
            }
        }
        first = nf;
        last = nl;
    }

    let mut wk = vec![0.0; N];
    for jk in 0..NYZ {
        let s = sb[jk];
        if s <= 0.0 || first[jk] < 0 {
            continue;
        }
        let xl = X0 + (last[jk] as f64 + 0.5) * H;
        for i in (first[jk] as usize + 1)..NX {
            let x = X0 + (i as f64 + 0.5) * H;
            wk[i * NYZ + jk] = s * (-(x - xl).max(0.0) / 1.4).exp();
        }
    }
    (wk, shadowed)
}

fn velocity(
    solid: &[u8],
    dist: &[f64],
    normals: &(Vec<f64>, Vec<f64>, Vec<f64>),
    wake: &[f64],
) -> (Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>) {
    let (nx_, ny_, nz_) = normals;
    let mut vx = vec![0.0; N];
    let mut vy = vec![0.0; N];
    let mut vz = vec![0.0; N];
    let mut sp = vec![0.0; N];

    let mut noise_y = Vec::with_capacity(NX * NZ);
    for i in 0..NX {
        let x = (X0 + (i as f64 + 0.5) * H) * 3.1;
        for k in 0..NZ {
            let z = (Z0 + (k as f64 + 0.5) * H) * 3.1;
            noise_y.push(value_noise2d(x, z, 11) - 0.5);
        }
    }
    let mut noise_z = Vec::with_capacity(NX * NY);
    for i in 0..NX {
        let x = (X0 + (i as f64 + 0.5) * H) * 3.1;
        for j in 0..NY {
            let y = (Y0 + (j as f64 + 0.5) * H) * 3.1;
            noise_z.push(value_noise2d(x, y, 23) - 0.5);
        }
    }

    let far = DIST_CAP as f64 - 1e-6;
    for idx in 0..N {
        if solid[idx] != 0 {
            continue;
        }
        let w_ = wake[idx];
        let dd = dist[idx];
        if dd >= far && w_ == 0.0 {
            vx[idx] = 1.0;
            sp[idx] = 1.0;
            continue;
        }
        let (n0, n1, n2) = (nx_[idx], ny_[idx], nz_[idx]);
        let w = (-dd * H / 0.12).exp();
        let un = n0;
        let f = if un < 0.0 { w * un } else { 0.5 * w * un };
        let mut a = 1.0 - f * n0;
        let mut b = -f * n1;
        let mut c = -f * n2;
        let g = 1.0 + 0.55 * w * (1.0 - un * un);
        a *= g;
        b *= g;
        c *= g;
        if w_ > 0.0 {
            let i = idx / NYZ;
            let jk = idx % NYZ;
            let j = jk / NZ;
            let k = jk % NZ;
            a *= 1.0 - 0.8 * w_;
            b += w_ * 0.7 * noise_y[i * NZ + k];
            c += w_ * 0.7 * noise_z[i * NY + j];
        }
        vx[idx] = a;
        vy[idx] = b;
        vz[idx] = c;
        sp[idx] = (a * a + b * b + c * c).sqrt();
    }
    (vx, vy, vz, sp)
}

struct Sampler<'a> {
    f0: &'a [f64],
    f1: &'a [f64],
    f2: &'a [f64],
    f3: &'a [f64],
    f4: &'a [f64],
}

impl<'a> Sampler<'a> {
    #[inline]
    fn sample(&self, x: f64, y: f64, z: f64) -> FlowPoint {
        let hi_x = (NX - 1) as f64;
        let hi_y = (NY - 1) as f64;
        let hi_z = (NZ - 1) as f64;
        let fx = ((x - X0) * INV_H - 0.5).clamp(0.0, hi_x);
        let fy = ((y - Y0) * INV_H - 0.5).clamp(0.0, hi_y);
        let fz = ((z - Z0) * INV_H - 0.5).clamp(0.0, hi_z);
        let i = (fx as usize).min(NX - 2);
        let j = (fy as usize).min(NY - 2);
        let k = (fz as usize).min(NZ - 2);
        let tx = fx - i as f64;
        let ty = fy - j as f64;
        let tz = fz - k as f64;
        let sx = 1.0 - tx;
        let sy = 1.0 - ty;
        let sz = 1.0 - tz;
        let b0 = (i * NY + j) * NZ + k;
        let b1 = b0 + NZ;
        let b2 = b0 + NYZ;
        let b3 = b2 + NZ;
        let w0 = sx * sy * sz;
        let w1 = sx * sy * tz;
        let w2 = sx * ty * sz;
        let w3 = sx * ty * tz;
        let w4 = tx * sy * sz;
        let w5 = tx * sy * tz;
        let w6 = tx * ty * sz;
        let w7 = tx * ty * tz;
        let eval = |f: &[f64]| -> f64 {
            f[b0] * w0
                + f[b0 + 1] * w1
                + f[b1] * w2
                + f[b1 + 1] * w3
                + f[b2] * w4
                + f[b2 + 1] * w5
                + f[b3] * w6
                + f[b3 + 1] * w7
        };
        (
            eval(self.f0),
            eval(self.f1),
            eval(self.f2),
            eval(self.f3),
            eval(self.f4),
        )
    }
}

fn streamlines(
    sampler: &Sampler<'_>,
    solid: &[u8],
    normals: &(Vec<f64>, Vec<f64>, Vec<f64>),
) -> Vec<Vec<FlowPoint>> {
    let (nx_, ny_, nz_) = normals;
    let sy = (1.15 - 0.03) / (SEEDS_Y - 1) as f64;
    let sz = 1.5 / (SEEDS_Z - 1) as f64;
    let half = 0.5 * STEP;
    let mut lines = Vec::new();
    for a in 0..SEEDS_Y {
        for b in 0..SEEDS_Z {
            let mut x = X0 + 0.05;
            let mut y = 0.03 + a as f64 * sy + (hash2d(a as i32, b as i32, 5) - 0.5) * sy * 0.6;
            let mut z = -0.75 + b as f64 * sz + (hash2d(a as i32, b as i32, 6) - 0.5) * sz * 0.6;
            let mut pts: Vec<FlowPoint> = Vec::new();
            for _ in 0..=MAX_STEPS {
                let (vx, vy, vz, spd, w) = sampler.sample(x, y, z);
                pts.push((x, y, z, spd, w));
                if spd < 0.05 || x >= X1 - 0.05 {
                    break;
                }
                let l = (vx * vx + vy * vy + vz * vz).sqrt();
                if l < 1e-9 {
                    break;
                }
                let l = half / l;
                let (mx, my, mz) = (x + vx * l, y + vy * l, z + vz * l);
                let (vx, vy, vz, _, _) = sampler.sample(mx, my, mz);
                let l = (vx * vx + vy * vy + vz * vz).sqrt();
                if l < 1e-9 {
                    break;
                }
                let l = STEP / l;
                x += vx * l;
                y = (y + vy * l).max(0.01);
                z += vz * l;
                let mut stuck = true;
                for push in 0..4 {
                    match voxel(x, y, z) {
                        Some(idx) if solid[idx] != 0 => {
                            if push == 3 {
                                break;
                            }
                            x += nx_[idx] * H;
                            y = (y + ny_[idx] * H).max(0.01);
                            z += nz_[idx] * H;
                        }
                        _ => {
                            stuck = false;
                            break;
                        }
                    }
                }
                if stuck || y > Y1 || z < Z0 || z > Z1 {
                    break;
                }
            }
            if pts.len() >= 2 {
                lines.push(pts);
            }
        }
    }
    lines
}

fn surface_cp_lum(
    mesh: &Mesh,
    solid: &[u8],
    sampler: &Sampler<'_>,
) -> (Vec<(f64, f64, f64)>, Vec<(f64, f64, f64)>, f64) {
    let verts = &mesh.verts;
    let tris = &mesh.tris;
    let nt = tris.len();
    let probe = 1.5 * H;

    let solid_at = |x: f64, y: f64, z: f64| -> bool {
        voxel(x, y, z).is_some_and(|idx| solid[idx] == 1)
    };

    let mut raw: Vec<(f64, f64, f64)> = Vec::with_capacity(nt);
    let mut unit: Vec<(f64, f64, f64)> = Vec::with_capacity(nt);
    let mut area: Vec<f64> = Vec::with_capacity(nt);
    let mut cent: Vec<(f64, f64, f64)> = Vec::with_capacity(nt);
    let mut side: Vec<i8> = Vec::with_capacity(nt);
    let mut vote = 0.0;

    for &(a, b, c) in tris {
        let (x0, y0, z0) = verts[a];
        let (x1, y1, z1) = verts[b];
        let (x2, y2, z2) = verts[c];
        let (ux, uy, uz) = (x1 - x0, y1 - y0, z1 - z0);
        let (vx, vy, vz) = (x2 - x0, y2 - y0, z2 - z0);
        let cx = uy * vz - uz * vy;
        let cy = uz * vx - ux * vz;
        let cz = ux * vy - uy * vx;
        let l = (cx * cx + cy * cy + cz * cz).sqrt();
        let (px, py, pz) = (
            (x0 + x1 + x2) / 3.0,
            (y0 + y1 + y2) / 3.0,
            (z0 + z1 + z2) / 3.0,
        );
        raw.push((cx, cy, cz));
        area.push(0.5 * l);
        cent.push((px, py, pz));
        if l < 1e-15 {
            unit.push((0.0, 0.0, 0.0));
            side.push(0);
            continue;
        }
        let (nx, ny, nz) = (cx / l, cy / l, cz / l);
        unit.push((nx, ny, nz));
        let fwd = solid_at(px + nx * probe, py + ny * probe, pz + nz * probe);
        let back = solid_at(px - nx * probe, py - ny * probe, pz - nz * probe);
        if fwd && back {
            side.push(2);
        } else if fwd {
            side.push(-1);
            vote -= l;
        } else if back {
            side.push(1);
            vote += l;
        } else {
            side.push(0);
        }
    }

    for t in 0..nt {
        let s = side[t];
        let flip = if s == 0 || s == 2 {
            vote < 0.0 || (vote == 0.0 && unit[t].0 > 0.0)
        } else {
            s == -1
        };
        if flip {
            let (cx, cy, cz) = raw[t];
            raw[t] = (-cx, -cy, -cz);
            let (nx, ny, nz) = unit[t];
            unit[t] = (-nx, -ny, -nz);
        }
    }

    let mut cps = Vec::with_capacity(nt);
    let mut force = 0.0;
    let shadow = 2.0 * H;
    for t in 0..nt {
        let (nx, ny, nz) = unit[t];
        let c = -nx;
        let mut cp = if c >= -0.17 {
            1.0 - 2.25 * (1.0 - c * c)
        } else {
            CP_FLANK + (CP_BASE - CP_FLANK) * smoothstep(0.17, 0.5, -c)
        };
        let (px, py, pz) = cent[t];
        let w = sampler
            .sample(px + nx * shadow, py + ny * shadow, pz + nz * shadow)
            .4;
        cp += (CP_BASE - cp) * 0.85 * w;
        cps.push(cp);
        if side[t] != 2 {
            force += area[t] * (CF * (1.0 - nx * nx) - cp * nx);
        }
    }

    let mut vfaces: Vec<Vec<usize>> = vec![Vec::new(); verts.len()];
    for (t, &(a, b, c)) in tris.iter().enumerate() {
        vfaces[a].push(t);
        vfaces[b].push(t);
        vfaces[c].push(t);
    }

    let (lx, ly, lz) = LIGHT;
    let mut corner_cp = Vec::with_capacity(nt);
    let mut corner_lum = Vec::with_capacity(nt);
    for (t, &(a, b, c)) in tris.iter().enumerate() {
        let (ux, uy, uz) = unit[t];
        let mut pressures = [0.0; 3];
        let mut lums = [0.0; 3];
        for (slot, &v) in [a, b, c].iter().enumerate() {
            let mut sx = 0.0;
            let mut sy = 0.0;
            let mut sz = 0.0;
            let mut pc = 0.0;
            let mut weight = 0.0;
            for &f in &vfaces[v] {
                let (fx, fy, fz) = unit[f];
                if fx * ux + fy * uy + fz * uz >= 0.5 {
                    let (rx, ry, rz) = raw[f];
                    sx += rx;
                    sy += ry;
                    sz += rz;
                    weight += area[f];
                    pc += cps[f] * area[f];
                }
            }
            let l = (sx * sx + sy * sy + sz * sz).sqrt();
            let d = if l > 1e-15 {
                (sx * lx + sy * ly + sz * lz) / l
            } else {
                0.0
            };
            pressures[slot] = if weight != 0.0 { pc / weight } else { cps[t] };
            lums[slot] = 0.45 + 0.55 * d.max(0.0);
        }
        corner_cp.push((pressures[0], pressures[1], pressures[2]));
        corner_lum.push((lums[0], lums[1], lums[2]));
    }
    (corner_cp, corner_lum, force)
}

pub fn build_flow(mesh: &Mesh) -> Flow {
    let solid = solid_from_surface(&surface_voxels(mesh));
    let dist = blur3(distance(&solid));
    let norms = normals(&dist);
    let (wk, shadowed) = wake(&solid);
    let (vx, vy, vz, sp) = velocity(&solid, &dist, &norms, &wk);
    let sampler = Sampler {
        f0: &vx,
        f1: &vy,
        f2: &vz,
        f3: &sp,
        f4: &wk,
    };
    let lines = streamlines(&sampler, &solid, &norms);
    let (corner_cp, corner_lum, force) = surface_cp_lum(mesh, &solid, &sampler);
    let a_ref = shadowed as f64 * H * H;
    let cd = if a_ref > 0.0 { force / a_ref } else { 0.0 };
    Flow {
        solid,
        streamlines: lines,
        corner_cp,
        corner_lum,
        cd,
        a_ref,
    }
}
