//! Triangle meshes for the wind tunnel: OBJ/STL loaders, presets, normalization.
//!
//! Internal frame: y is up, wind blows toward +x. `prepare` scales every model
//! to a unit bounding box and places it in the tunnel; the loaders only parse,
//! sanitize and (optionally) re-orient from z-up.

use std::collections::{HashMap, HashSet};
use std::env;
use std::f64::consts::PI;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub type Vec3 = (f64, f64, f64);
pub type Tri = (usize, usize, usize);

pub const MAX_TRIS: usize = 8000;
/// Maximum raw model file size accepted by `load_model_file` (256 MiB).
pub const MAX_MODEL_FILE_BYTES: u64 = 256 * 1024 * 1024;
/// Maximum raw vertices accepted during OBJ/STL parsing.
pub const MAX_RAW_VERTS: usize = 2_000_000;
/// Maximum raw triangles accepted during OBJ/STL parsing.
pub const MAX_RAW_TRIS: usize = 2_000_000;
const START_GRID: usize = 128;

const N_HALF: usize = 24;

// NACA 4417: 4% camber at 40% chord, 17% thickness.
const CAMBER_M: f64 = 0.04;
const CAMBER_P: f64 = 0.40;
const THICK_TC: f64 = 0.17;

#[derive(Clone, Debug)]
pub struct Mesh {
    pub name: String,
    pub verts: Vec<Vec3>,
    pub tris: Vec<Tri>,
}

// ---------------------------------------------------------------------------
// Loading
// ---------------------------------------------------------------------------

fn finish(path: &str, verts: &[Vec3], tris: &[Tri]) -> Result<(Vec<Vec3>, Vec<Tri>), String> {
    let n = verts.len();
    let mut ok = vec![false; n];
    for (i, &(x, y, z)) in verts.iter().enumerate() {
        if x.is_finite() && y.is_finite() && z.is_finite() {
            ok[i] = true;
        }
    }
    let mut remap = vec![-1_isize; n];
    let mut out_verts: Vec<Vec3> = Vec::new();
    let mut out_tris: Vec<Tri> = Vec::new();
    for &(a, b, c) in tris {
        if a == b || b == c || a == c {
            continue;
        }
        if a >= n || b >= n || c >= n {
            continue;
        }
        if !(ok[a] && ok[b] && ok[c]) {
            continue;
        }
        let mut t = [0usize; 3];
        for (slot, &i) in [a, b, c].iter().enumerate() {
            let mut j = remap[i];
            if j < 0 {
                j = out_verts.len() as isize;
                remap[i] = j;
                out_verts.push(verts[i]);
            }
            t[slot] = j as usize;
        }
        out_tris.push((t[0], t[1], t[2]));
    }
    if out_tris.is_empty() {
        return Err(format!("model {path} has no triangles"));
    }
    Ok((out_verts, out_tris))
}

fn parse_obj(data: &[u8]) -> Result<(Vec<Vec3>, Vec<Tri>), String> {
    let mut verts: Vec<Vec3> = Vec::new();
    let mut tris: Vec<Tri> = Vec::new();
    let mut idx: Vec<usize> = Vec::new();
    for raw_line in data.split(|&b| b == b'\n') {
        let mut line = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
        while let Some(&b) = line.first() {
            if b == b' ' || b == b'\t' {
                line = &line[1..];
            } else {
                break;
            }
        }
        let Some(&c0) = line.first() else {
            continue;
        };
        let c1 = line.get(1).copied();
        if c0 == b'v' {
            if !matches!(c1, Some(b' ' | b'\t')) {
                continue;
            }
            if verts.len() >= MAX_RAW_VERTS {
                return Err(format!(
                    "OBJ model exceeds maximum vertex count ({MAX_RAW_VERTS})"
                ));
            }
            let parsed = std::str::from_utf8(line).ok().and_then(|s| {
                let mut it = s.split_whitespace().skip(1);
                let x = it.next()?.parse::<f64>().ok()?;
                let y = it.next()?.parse::<f64>().ok()?;
                let z = it.next()?.parse::<f64>().ok()?;
                Some((x, y, z))
            });
            verts.push(parsed.unwrap_or((f64::NAN, f64::NAN, f64::NAN)));
        } else if c0 == b'f' {
            if !matches!(c1, Some(b' ' | b'\t')) {
                continue;
            }
            let body_bytes = line.split(|&b| b == b'#').next().unwrap_or(b"");
            let Ok(body) = std::str::from_utf8(body_bytes) else {
                continue;
            };
            let n = verts.len() as isize;
            idx.clear();
            let mut ok = true;
            for tok in body.split_whitespace().skip(1) {
                let first_part = tok.split('/').next().unwrap_or("");
                let Ok(i) = first_part.parse::<isize>() else {
                    ok = false;
                    break;
                };
                let j = if i < 0 { n + i } else { i - 1 };
                if j < 0 || j >= n {
                    ok = false;
                    break;
                }
                idx.push(j as usize);
            }
            if !ok || idx.len() < 3 {
                continue;
            }
            let new_tris = idx.len() - 2;
            if tris.len().saturating_add(new_tris) > MAX_RAW_TRIS {
                return Err(format!(
                    "OBJ model exceeds maximum triangle count ({MAX_RAW_TRIS})"
                ));
            }
            let first = idx[0];
            for k in 1..(idx.len() - 1) {
                tris.push((first, idx[k], idx[k + 1]));
            }
        }
    }
    Ok((verts, tris))
}

#[inline]
fn f64_key(v: f64) -> u64 {
    if v == 0.0 {
        0.0_f64.to_bits()
    } else {
        v.to_bits()
    }
}

#[inline]
fn vec3_key(v: Vec3) -> (u64, u64, u64) {
    (f64_key(v.0), f64_key(v.1), f64_key(v.2))
}

fn index_triangles(
    corners: impl Iterator<Item = (Vec3, Vec3, Vec3)>,
) -> Result<(Vec<Vec3>, Vec<Tri>), String> {
    let mut index: HashMap<(u64, u64, u64), usize> = HashMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    let mut tris: Vec<Tri> = Vec::new();
    for (a, b, c) in corners {
        if tris.len() >= MAX_RAW_TRIS {
            return Err(format!(
                "STL model exceeds maximum triangle count ({MAX_RAW_TRIS})"
            ));
        }
        let mut ids = [0usize; 3];
        for (slot, v) in [a, b, c].into_iter().enumerate() {
            let k = vec3_key(v);
            ids[slot] = if let Some(&id) = index.get(&k) {
                id
            } else {
                if verts.len() >= MAX_RAW_VERTS {
                    return Err(format!(
                        "STL model exceeds maximum vertex count ({MAX_RAW_VERTS})"
                    ));
                }
                let id = verts.len();
                index.insert(k, id);
                verts.push(v);
                id
            };
        }
        tris.push((ids[0], ids[1], ids[2]));
    }
    Ok((verts, tris))
}

#[inline]
fn read_f32_le(b: &[u8]) -> f64 {
    f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64
}

fn stl_binary(data: &[u8], n: usize) -> Result<(Vec<Vec3>, Vec<Tri>), String> {
    if n > MAX_RAW_TRIS {
        return Err(format!(
            "binary STL triangle count ({n}) exceeds limit ({MAX_RAW_TRIS})"
        ));
    }
    let slice = &data[84..84 + 50 * n];
    let iter = slice.as_chunks::<50>().0.iter().map(|r| {
        let a = (
            read_f32_le(&r[12..16]),
            read_f32_le(&r[16..20]),
            read_f32_le(&r[20..24]),
        );
        let b = (
            read_f32_le(&r[24..28]),
            read_f32_le(&r[28..32]),
            read_f32_le(&r[32..36]),
        );
        let c = (
            read_f32_le(&r[36..40]),
            read_f32_le(&r[40..44]),
            read_f32_le(&r[44..48]),
        );
        (a, b, c)
    });
    index_triangles(iter)
}

fn stl_ascii(data: &[u8]) -> Result<(Vec<Vec3>, Vec<Tri>), String> {
    let mut floats: Vec<f64> = Vec::new();
    let max_floats = MAX_RAW_TRIS * 9;
    let len = data.len();
    let mut i = 0usize;
    while i + 6 <= len {
        if &data[i..i + 6] == b"vertex" {
            let mut p = i + 6;
            if p < len && data[p].is_ascii_whitespace() {
                let mut toks = [0usize; 6]; // (start, end) * 3
                let mut count = 0usize;
                while count < 3 {
                    while p < len && data[p].is_ascii_whitespace() {
                        p += 1;
                    }
                    if p >= len {
                        break;
                    }
                    let start = p;
                    while p < len && !data[p].is_ascii_whitespace() {
                        p += 1;
                    }
                    toks[count * 2] = start;
                    toks[count * 2 + 1] = p;
                    count += 1;
                }
                if count == 3 {
                    if floats.len() + 3 > max_floats {
                        return Err(format!(
                            "ASCII STL exceeds maximum triangle count ({MAX_RAW_TRIS})"
                        ));
                    }
                    for k in 0..3 {
                        let s =
                            std::str::from_utf8(&data[toks[k * 2]..toks[k * 2 + 1]]).unwrap_or("");
                        floats.push(s.parse::<f64>().unwrap_or(f64::NAN));
                    }
                    i = p;
                    continue;
                }
            }
        }
        i += 1;
    }

    let n_pts = floats.len() / 3;
    let n_tris = n_pts / 3;
    let iter = (0..n_tris).map(|t| {
        let base = t * 9;
        (
            (floats[base], floats[base + 1], floats[base + 2]),
            (floats[base + 3], floats[base + 4], floats[base + 5]),
            (floats[base + 6], floats[base + 7], floats[base + 8]),
        )
    });
    index_triangles(iter)
}

fn parse_stl(data: &[u8]) -> Result<(Vec<Vec3>, Vec<Tri>), String> {
    if data.len() >= 84 {
        let n = u32::from_le_bytes([data[80], data[81], data[82], data[83]]) as usize;
        if let Some(total) = n.checked_mul(50).and_then(|v| v.checked_add(84)) {
            if total == data.len() {
                return stl_binary(data, n);
            }
        }
    }
    let (verts, tris) = stl_ascii(data)?;
    if tris.is_empty() && data.len() >= 84 {
        let n = u32::from_le_bytes([data[80], data[81], data[82], data[83]]) as usize;
        if n > 0 {
            if let Some(total) = n.checked_mul(50).and_then(|v| v.checked_add(84)) {
                if total <= data.len() {
                    return stl_binary(data, n);
                }
            }
        }
    }
    Ok((verts, tris))
}

fn read_bounded(path: &Path, path_str: &str, max_bytes: u64) -> Result<Vec<u8>, String> {
    let meta = fs::metadata(path).map_err(|e| format!("cannot stat model {path_str}: {e}"))?;
    if meta.len() > max_bytes {
        return Err(format!(
            "model {path_str} exceeds {} MB limit ({} bytes)",
            max_bytes / (1024 * 1024),
            meta.len()
        ));
    }
    let file = fs::File::open(path).map_err(|e| format!("cannot open model {path_str}: {e}"))?;
    let mut data = Vec::with_capacity((meta.len() as usize).min(16 * 1024 * 1024));
    file.take(max_bytes + 1)
        .read_to_end(&mut data)
        .map_err(|e| format!("cannot read model {path_str}: {e}"))?;
    if data.len() as u64 > max_bytes {
        return Err(format!(
            "model {path_str} exceeds {} MB limit",
            max_bytes / (1024 * 1024)
        ));
    }
    Ok(data)
}

pub fn load_model_file(path: &Path, up: Option<&str>) -> Result<Mesh, String> {
    let path_str = path.display().to_string();
    if !path.is_file() {
        return Err(format!("model file not found: {path_str}"));
    }
    let suffix = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| format!(".{s}"))
        .unwrap_or_default();
    let kind = suffix.to_lowercase();
    if kind != ".obj" && kind != ".stl" {
        return Err(format!(
            "unsupported model format {:?} (use .obj or .stl)",
            suffix
        ));
    }
    if let Some(u) = up {
        let ul = u.to_lowercase();
        if ul != "y" && ul != "z" {
            return Err(format!("unknown up axis {:?} (use y or z)", u));
        }
    }
    let data = read_bounded(path, &path_str, MAX_MODEL_FILE_BYTES)?;
    let (verts, tris) = if kind == ".obj" {
        parse_obj(&data)?
    } else {
        parse_stl(&data)?
    };
    let (mut verts, tris) = finish(&path_str, &verts, &tris)?;

    let default_axis = if kind == ".stl" { "z" } else { "y" };
    let axis = up.unwrap_or(default_axis).to_lowercase();
    if axis == "z" {
        verts = verts.into_iter().map(|(x, y, z)| (x, z, -y)).collect();
    }
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("model")
        .to_string();
    Ok(Mesh { name, verts, tris })
}

// ---------------------------------------------------------------------------
// Primitive builders
// ---------------------------------------------------------------------------

#[inline]
fn spow(c: f64, e: f64) -> f64 {
    if e == 1.0 {
        c
    } else {
        c.abs().powf(e).copysign(c)
    }
}

fn blob(center: Vec3, radii: Vec3, e: f64, lon: usize, lat: usize, name: &str) -> Mesh {
    let (cx, cy, cz) = center;
    let (rx, ry, rz) = radii;
    let mut verts: Vec<Vec3> = vec![(cx, cy + ry, cz)];
    let ring: Vec<(f64, f64)> = (0..lon)
        .map(|j| {
            let a = 2.0 * PI * j as f64 / lon as f64;
            (spow(a.cos(), e), spow(a.sin(), e))
        })
        .collect();
    for i in 1..lat {
        let th = PI / 2.0 - PI * i as f64 / lat as f64;
        let ct = spow(th.cos(), e);
        let st = spow(th.sin(), e);
        for &(cph, sph) in &ring {
            verts.push((cx + rx * ct * cph, cy + ry * st, cz + rz * ct * sph));
        }
    }
    let south = verts.len();
    verts.push((cx, cy - ry, cz));

    let mut tris: Vec<Tri> = Vec::new();
    for j in 0..lon {
        let j1 = (j + 1) % lon;
        tris.push((0, 1 + j1, 1 + j));
        let base = 1 + (lat - 2) * lon;
        tris.push((south, base + j, base + j1));
    }
    for r in 0..(lat - 2) {
        let u = 1 + r * lon;
        let lo = u + lon;
        for j in 0..lon {
            let j1 = (j + 1) % lon;
            tris.push((lo + j, u + j, lo + j1));
            tris.push((lo + j1, u + j, u + j1));
        }
    }
    Mesh {
        name: name.to_string(),
        verts,
        tris,
    }
}

fn cylinder(p0: Vec3, p1: Vec3, r: f64, segs: usize, name: &str) -> Mesh {
    let ax = (p1.0 - p0.0, p1.1 - p0.1, p1.2 - p0.2);
    let length = (ax.0 * ax.0 + ax.1 * ax.1 + ax.2 * ax.2).sqrt();
    let w = (ax.0 / length, ax.1 / length, ax.2 / length);
    let h = if w.0.abs() < 0.9 {
        (1.0, 0.0, 0.0)
    } else {
        (0.0, 1.0, 0.0)
    };
    let u_raw = (
        h.1 * w.2 - h.2 * w.1,
        h.2 * w.0 - h.0 * w.2,
        h.0 * w.1 - h.1 * w.0,
    );
    let ul = (u_raw.0 * u_raw.0 + u_raw.1 * u_raw.1 + u_raw.2 * u_raw.2).sqrt();
    let u = (u_raw.0 / ul, u_raw.1 / ul, u_raw.2 / ul);
    let v = (
        w.1 * u.2 - w.2 * u.1,
        w.2 * u.0 - w.0 * u.2,
        w.0 * u.1 - w.1 * u.0,
    );

    let mut verts: Vec<Vec3> = Vec::new();
    for p in [p0, p1] {
        for k in 0..segs {
            let a = 2.0 * PI * k as f64 / segs as f64;
            let c = r * a.cos();
            let s = r * a.sin();
            verts.push((
                p.0 + c * u.0 + s * v.0,
                p.1 + c * u.1 + s * v.1,
                p.2 + c * u.2 + s * v.2,
            ));
        }
    }
    let cb = verts.len();
    verts.push(p0);
    let ct = verts.len();
    verts.push(p1);

    let mut tris: Vec<Tri> = Vec::new();
    for k in 0..segs {
        let k1 = (k + 1) % segs;
        tris.push((k, k1, segs + k));
        tris.push((k1, segs + k1, segs + k));
        tris.push((cb, k1, k));
        tris.push((ct, segs + k, segs + k1));
    }
    Mesh {
        name: name.to_string(),
        verts,
        tris,
    }
}

fn merge(name: &str, parts: Vec<Mesh>) -> Mesh {
    let mut verts: Vec<Vec3> = Vec::new();
    let mut tris: Vec<Tri> = Vec::new();
    for part in parts {
        let off = verts.len();
        verts.extend(part.verts);
        tris.extend(
            part.tris
                .into_iter()
                .map(|(a, b, c)| (a + off, b + off, c + off)),
        );
    }
    Mesh {
        name: name.to_string(),
        verts,
        tris,
    }
}

// ---------------------------------------------------------------------------
// Presets
// ---------------------------------------------------------------------------

fn naca_profile(u: f64) -> (f64, f64) {
    let u = u.clamp(0.0, 1.0);
    let yc = if u < CAMBER_P {
        (CAMBER_M / (CAMBER_P * CAMBER_P)) * (2.0 * CAMBER_P * u - u * u)
    } else {
        let one_m_p = 1.0 - CAMBER_P;
        (CAMBER_M / (one_m_p * one_m_p)) * ((1.0 - 2.0 * CAMBER_P) + 2.0 * CAMBER_P * u - u * u)
    };
    let u2 = u * u;
    let yt = 5.0
        * THICK_TC
        * (0.2969 * u.sqrt() - 0.1260 * u - 0.3516 * u2 + 0.2843 * u2 * u - 0.1036 * u2 * u2);
    (yc, yt)
}

pub fn wing() -> Mesh {
    let half_span = 1.1;
    let pitch = 8.0_f64.to_radians();
    let (ca, sa) = (pitch.cos(), pitch.sin());
    let u_cos: Vec<f64> = (0..=N_HALF)
        .map(|i| 0.5 * (1.0 - (PI * i as f64 / N_HALF as f64).cos()))
        .collect();

    let mut ring: Vec<(f64, f64)> = Vec::new();
    for &u in &u_cos {
        let (yc, yt) = naca_profile(u);
        ring.push((u - 0.25, yc + yt));
    }
    for i in (1..N_HALF).rev() {
        let u = u_cos[i];
        let (yc, yt) = naca_profile(u);
        ring.push((u - 0.25, yc - yt));
    }
    let m = ring.len();
    for pt in &mut ring {
        let (x, y) = *pt;
        *pt = (x * ca + y * sa, -x * sa + y * ca);
    }
    let (yc3, _) = naca_profile(0.3);
    let cx = (0.3 - 0.25) * ca + yc3 * sa;
    let cy = -(0.3 - 0.25) * sa + yc3 * ca;

    let mut verts: Vec<Vec3> = Vec::new();
    let mut tris: Vec<Tri> = Vec::new();
    for z in [-half_span, half_span] {
        verts.extend(ring.iter().map(|&(x, y)| (x, y, z)));
    }
    for i in 0..m {
        let a0 = i;
        let b0 = (i + 1) % m;
        let a1 = a0 + m;
        let b1 = b0 + m;
        tris.push((a0, b1, b0));
        tris.push((a0, a1, b1));
    }
    for (z, flip) in [(-half_span, false), (half_span, true)] {
        let base = verts.len();
        verts.extend(ring.iter().map(|&(x, y)| (x, y, z)));
        let center = verts.len();
        verts.push((cx, cy, z));
        for i in 0..m {
            let a = base + i;
            let b = base + (i + 1) % m;
            tris.push(if flip { (center, b, a) } else { (center, a, b) });
        }
    }
    Mesh {
        name: "wing".to_string(),
        verts,
        tris,
    }
}

pub fn cow() -> Mesh {
    let mut parts = vec![
        blob((0.0, 1.0, 0.0), (0.85, 0.38, 0.33), 0.85, 16, 10, "blob"),
        blob((-0.78, 1.12, 0.0), (0.3, 0.22, 0.18), 1.0, 16, 10, "blob"),
        blob((-1.05, 1.15, 0.0), (0.28, 0.2, 0.16), 1.0, 16, 10, "blob"),
        blob((-1.28, 1.02, 0.0), (0.14, 0.13, 0.14), 1.0, 16, 10, "blob"),
        blob((0.35, 0.62, 0.0), (0.16, 0.1, 0.14), 1.0, 16, 10, "blob"),
        blob((0.9, 0.85, 0.0), (0.04, 0.3, 0.04), 1.0, 16, 10, "blob"),
    ];
    for s in [-1.0, 1.0] {
        parts.push(blob(
            (-0.98, 1.33, 0.2 * s),
            (0.06, 0.04, 0.12),
            1.0,
            16,
            10,
            "blob",
        ));
        parts.push(blob(
            (-1.0, 1.38, 0.1 * s),
            (0.03, 0.08, 0.03),
            1.0,
            16,
            10,
            "blob",
        ));
    }
    for x in [-0.55, 0.55] {
        for z in [-0.18, 0.18] {
            parts.push(cylinder((x, 0.0, z), (x, 0.8, z), 0.08, 10, "cylinder"));
        }
    }
    merge("cow", parts)
}

pub fn car() -> Mesh {
    let mut parts = vec![
        blob((0.0, 0.42, 0.0), (1.0, 0.22, 0.45), 0.35, 24, 12, "blob"),
        blob((0.1, 0.74, 0.0), (0.55, 0.18, 0.4), 0.5, 16, 10, "blob"),
    ];
    for x in [-0.62, 0.62] {
        for s in [-1.0, 1.0] {
            parts.push(cylinder(
                (x, 0.2, 0.37 * s),
                (x, 0.2, 0.53 * s),
                0.2,
                14,
                "cylinder",
            ));
        }
    }
    merge("car", parts)
}

pub fn sphere() -> Mesh {
    blob((0.0, 0.0, 0.0), (0.5, 0.5, 0.5), 1.0, 32, 16, "sphere")
}

pub const PRESET_NAMES: [&str; 4] = ["wing", "cow", "car", "sphere"];

pub fn get_preset(name: &str) -> Option<(fn() -> Mesh, bool)> {
    match name {
        "wing" => Some((wing, false)),
        "cow" => Some((cow, true)),
        "car" => Some((car, true)),
        "sphere" => Some((sphere, false)),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Preparation
// ---------------------------------------------------------------------------

fn cluster(verts: &[Vec3], unit: &[Vec3], tris: &[Tri], g: usize) -> (Vec<Vec3>, Vec<Tri>) {
    let gm = g - 1;
    let mut slot_of: HashMap<usize, usize> = HashMap::new();
    let mut sums: Vec<[f64; 4]> = Vec::new();
    let mut cell = vec![0usize; verts.len()];
    for (i, &(ux, uy, uz)) in unit.iter().enumerate() {
        let ix = ((ux * g as f64) as usize).min(gm);
        let iy = ((uy * g as f64) as usize).min(gm);
        let iz = ((uz * g as f64) as usize).min(gm);
        let key = (ix * g + iy) * g + iz;
        let s = if let Some(&s) = slot_of.get(&key) {
            s
        } else {
            let s = sums.len();
            slot_of.insert(key, s);
            sums.push([0.0, 0.0, 0.0, 0.0]);
            s
        };
        let acc = &mut sums[s];
        let (x, y, z) = verts[i];
        acc[0] += x;
        acc[1] += y;
        acc[2] += z;
        acc[3] += 1.0;
        cell[i] = s;
    }

    let mut seen: HashSet<Tri> = HashSet::new();
    let mut kept: Vec<Tri> = Vec::new();
    for &(a, b, c) in tris {
        let (a, b, c) = (cell[a], cell[b], cell[c]);
        if a == b || b == c || a == c {
            continue;
        }
        let mut arr = [a, b, c];
        arr.sort_unstable();
        let canon = (arr[0], arr[1], arr[2]);
        if !seen.insert(canon) {
            continue;
        }
        kept.push((a, b, c));
    }

    let mut remap = vec![-1_isize; sums.len()];
    let mut out_verts: Vec<Vec3> = Vec::new();
    let mut out_tris: Vec<Tri> = Vec::new();
    for (a, b, c) in kept {
        let mut t = [0usize; 3];
        for (slot, s) in [a, b, c].into_iter().enumerate() {
            let mut j = remap[s];
            if j < 0 {
                j = out_verts.len() as isize;
                remap[s] = j;
                let acc = sums[s];
                let n = acc[3];
                out_verts.push((acc[0] / n, acc[1] / n, acc[2] / n));
            }
            t[slot] = j as usize;
        }
        out_tris.push((t[0], t[1], t[2]));
    }
    (out_verts, out_tris)
}

fn decimate(verts: &[Vec3], tris: &[Tri], target: usize) -> (Vec<Vec3>, Vec<Tri>) {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut min_z = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut max_z = f64::NEG_INFINITY;
    for &(x, y, z) in verts {
        if x < min_x {
            min_x = x;
        }
        if y < min_y {
            min_y = y;
        }
        if z < min_z {
            min_z = z;
        }
        if x > max_x {
            max_x = x;
        }
        if y > max_y {
            max_y = y;
        }
        if z > max_z {
            max_z = z;
        }
    }
    let ext = (max_x - min_x).max(max_y - min_y).max(max_z - min_z);
    if !(ext > 0.0 && ext.is_finite()) {
        return (verts.to_vec(), tris.to_vec());
    }
    let inv = 1.0 / ext;
    let unit: Vec<Vec3> = verts
        .iter()
        .map(|&(x, y, z)| ((x - min_x) * inv, (y - min_y) * inv, (z - min_z) * inv))
        .collect();

    let mut best: Option<(Vec<Vec3>, Vec<Tri>)> = None;
    let mut g = START_GRID;
    loop {
        let res = cluster(verts, &unit, tris, g);
        if res.1.is_empty() {
            break;
        }
        let count = res.1.len();
        best = Some(res);
        if count <= target || g <= 2 {
            break;
        }
        let g1 = (g as f64 * 0.8) as usize;
        let g2 = (g as f64 * (target as f64 / count as f64).sqrt() * 0.95) as usize;
        g = g1.min(g2).max(2);
    }
    let (mut out_verts, mut out_tris) = best.unwrap_or_else(|| (verts.to_vec(), tris.to_vec()));
    if out_tris.len() > target {
        out_tris.truncate(target);
        if let Ok((fv, ft)) = finish("decimated", &out_verts, &out_tris) {
            out_verts = fv;
            out_tris = ft;
        }
    }
    (out_verts, out_tris)
}

pub fn prepare(mesh: &Mesh, on_floor: bool, yaw_deg: f64) -> Result<Mesh, String> {
    let mut verts = mesh.verts.clone();
    let mut tris = mesh.tris.clone();

    let yaw = yaw_deg.rem_euclid(360.0);
    if yaw != 0.0 {
        let (c, s) = if (yaw - 90.0).abs() == 0.0 {
            (0.0, 1.0)
        } else if (yaw - 180.0).abs() == 0.0 {
            (-1.0, 0.0)
        } else if (yaw - 270.0).abs() == 0.0 {
            (0.0, -1.0)
        } else {
            let rad = yaw.to_radians();
            (rad.cos(), rad.sin())
        };
        verts = verts
            .into_iter()
            .map(|(x, y, z)| (x * c + z * s, y, -x * s + z * c))
            .collect();
    }

    if tris.len() > MAX_TRIS {
        let (dv, dt) = decimate(&verts, &tris, MAX_TRIS);
        verts = dv;
        tris = dt;
    }

    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut min_z = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut max_z = f64::NEG_INFINITY;
    for &(x, y, z) in &verts {
        if x < min_x {
            min_x = x;
        }
        if y < min_y {
            min_y = y;
        }
        if z < min_z {
            min_z = z;
        }
        if x > max_x {
            max_x = x;
        }
        if y > max_y {
            max_y = y;
        }
        if z > max_z {
            max_z = z;
        }
    }
    let ext = (max_x - min_x).max(max_y - min_y).max(max_z - min_z);
    if !(ext > 0.0 && ext.is_finite()) || !(1.0 / ext).is_finite() {
        return Err(format!("model {} has no usable size", mesh.name));
    }
    let s = 1.0 / ext;
    let cx = min_x * 0.5 + max_x * 0.5;
    let cz = min_z * 0.5 + max_z * 0.5;
    let (y0, yoff) = if on_floor {
        (min_y, 0.0)
    } else {
        (min_y * 0.5 + max_y * 0.5, 0.6)
    };
    verts = verts
        .into_iter()
        .map(|(x, y, z)| ((x - cx) * s, (y - y0) * s + yoff, (z - cz) * s))
        .collect();

    let mut kept: Vec<Tri> = Vec::with_capacity(tris.len());
    for &(ta, tb, tc) in &tris {
        let a = verts[ta];
        let b = verts[tb];
        let c = verts[tc];
        let (ux, uy, uz) = (b.0 - a.0, b.1 - a.1, b.2 - a.2);
        let (vx, vy, vz) = (c.0 - a.0, c.1 - a.1, c.2 - a.2);
        if (uy * vz - uz * vy) != 0.0 || (uz * vx - ux * vz) != 0.0 || (ux * vy - uy * vx) != 0.0 {
            kept.push((ta, tb, tc));
        }
    }
    if kept.len() != tris.len() {
        if kept.is_empty() {
            return Err(format!("model {} has no triangles", mesh.name));
        }
        let (fv, ft) = finish(&mesh.name, &verts, &kept)?;
        verts = fv;
        kept = ft;
    }

    Ok(Mesh {
        name: mesh.name.clone(),
        verts,
        tris: kept,
    })
}

// ---------------------------------------------------------------------------
// User model discovery
// ---------------------------------------------------------------------------

pub fn user_model_dir() -> PathBuf {
    let root = match env::var_os("XDG_DATA_HOME") {
        Some(val) if !val.is_empty() => PathBuf::from(val),
        _ => {
            let home = env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
            home.join(".local").join("share")
        }
    };
    root.join("eng-anim").join("models")
}

pub fn discover_user_models() -> Vec<PathBuf> {
    let d = user_model_dir();
    let Ok(entries) = fs::read_dir(d) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| matches!(s.to_lowercase().as_str(), "obj" | "stl"))
        })
        .collect();
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_obj_handles_malformed_nan_and_invalid_utf8() {
        let mut data: Vec<u8> = Vec::new();
        data.extend_from_slice(b"v 0 0 0\n");
        data.extend_from_slice(b"v \xff\xfe bad_utf8\n"); // index 2 -> NaN placeholder
        data.extend_from_slice(b"v 1 0 0\n");
        data.extend_from_slice(b"v 0 1 0\n");
        data.extend_from_slice(b"v NaN inf -inf\n");
        // Face referencing the invalid-UTF-8 vertex (2) should be dropped by finish,
        // while face (1, 3, 4) keeps aligned indices!
        data.extend_from_slice(b"f 1 2 3\n");
        data.extend_from_slice(b"f 1 3 4 # trailing comment\n");
        data.extend_from_slice(b"f 1 5 3\n");
        data.extend_from_slice(b"f 999 1000 1001\n");
        data.extend_from_slice(b"f not_an_int 1 3\n");

        let (verts, tris) = parse_obj(&data).expect("parse_obj should succeed");
        assert_eq!(verts.len(), 5);
        assert!(verts[1].0.is_nan());
        let (fverts, ftris) = finish("test.obj", &verts, &tris).expect("finish should succeed");
        assert_eq!(fverts.len(), 3);
        assert_eq!(ftris.len(), 1);
    }

    #[test]
    fn parse_stl_rejects_huge_triangle_count_and_malformed_inputs() {
        // Binary STL header claiming MAX_RAW_TRIS + 1 triangles, with truncated body:
        // must not panic or OOM; falls through to ASCII which finds 0 tris -> finish errs.
        let mut trunc_bin = vec![0u8; 84];
        let huge = (MAX_RAW_TRIS as u32) + 1;
        trunc_bin[80..84].copy_from_slice(&huge.to_le_bytes());
        let (v, t) = parse_stl(&trunc_bin).expect("truncated binary falls back cleanly");
        assert!(finish("trunc.stl", &v, &t).is_err());

        // Direct stl_binary call with huge n returns an Err immediately.
        assert!(stl_binary(&trunc_bin, MAX_RAW_TRIS + 1).is_err());

        // ASCII STL with NaN/malformed vertices
        let bad_ascii = b"solid bad\nfacet normal 0 0 1\nouter loop\nvertex NaN 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid\n";
        let (v, t) = parse_stl(bad_ascii).expect("ascii stl parses NaN");
        assert!(finish("bad_ascii.stl", &v, &t).is_err());
    }

    #[test]
    fn decimate_never_exceeds_max_tris() {
        // Construct a synthetic mesh with > MAX_TRIS triangles all clustered tightly
        // so that even at coarse grid sizes, clustering could otherwise exceed MAX_TRIS
        // or return original if all degenerate.
        let n = 100usize;
        let mut verts = Vec::with_capacity((n + 1) * (n + 1));
        for j in 0..=n {
            for i in 0..=n {
                verts.push((
                    i as f64 / n as f64,
                    j as f64 / n as f64,
                    ((i ^ j) & 1) as f64 * 0.01,
                ));
            }
        }
        let mut tris = Vec::with_capacity(n * n * 2);
        for j in 0..n {
            for i in 0..n {
                let a = j * (n + 1) + i;
                let b = a + 1;
                let c = a + (n + 1);
                let d = c + 1;
                tris.push((a, b, c));
                tris.push((b, d, c));
            }
        }
        assert!(tris.len() > MAX_TRIS);
        let mesh = Mesh {
            name: "dense".to_string(),
            verts,
            tris,
        };
        let prepped = prepare(&mesh, true, 0.0).expect("prepare dense mesh");
        assert!(
            prepped.tris.len() <= MAX_TRIS,
            "tris {} exceeded MAX_TRIS {}",
            prepped.tris.len(),
            MAX_TRIS
        );
    }

    #[test]
    fn read_bounded_rejects_oversized_file() {
        let dir = std::env::temp_dir();
        let path = dir.join(format!("wind_tunnel_oversize_{}.obj", std::process::id()));
        fs::write(&path, vec![b'a'; 128]).unwrap();
        let res = read_bounded(&path, "oversize.obj", 64);
        let _ = fs::remove_file(&path);
        assert!(res.is_err());
    }
}
