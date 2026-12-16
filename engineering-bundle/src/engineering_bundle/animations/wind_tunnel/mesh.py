"""Triangle meshes for the wind tunnel: OBJ/STL loaders, presets, normalization.

Internal frame: y is up, wind blows toward +x.  ``prepare`` scales every model
to a unit bounding box and places it in the tunnel; the loaders only parse,
sanitize and (optionally) re-orient from z-up.
"""

from __future__ import annotations

import math
import os
import re
import struct
from collections.abc import Callable, Iterable
from dataclasses import dataclass
from pathlib import Path

Vec3 = tuple[float, float, float]
Tri = tuple[int, int, int]

MAX_TRIS = 8000
_START_GRID = 128

_N_HALF = 24
_U_COS = tuple(0.5 * (1.0 - math.cos(math.pi * i / _N_HALF)) for i in range(_N_HALF + 1))

# NACA 4417: 4% camber at 40% chord, 17% thickness.
_CAMBER_M = 0.04
_CAMBER_P = 0.40
_THICK_TC = 0.17


class ModelError(ValueError):
    """A model file cannot be used."""


@dataclass
class Mesh:
    name: str
    verts: list[Vec3]
    tris: list[Tri]


# ---------------------------------------------------------------------------
# Loading
# ---------------------------------------------------------------------------


def _finish(path: str, verts: list[Vec3], tris: Iterable[Tri]) -> tuple[list[Vec3], list[Tri]]:
    """Drop bad triangles (range, repeated index, non-finite) and unused vertices."""
    n = len(verts)
    isfinite = math.isfinite
    ok = bytearray(n)
    for i, (x, y, z) in enumerate(verts):
        if isfinite(x) and isfinite(y) and isfinite(z):
            ok[i] = 1
    remap = [-1] * n
    out_verts: list[Vec3] = []
    out_tris: list[Tri] = []
    for a, b, c in tris:
        if a == b or b == c or a == c:
            continue
        if not (0 <= a < n and 0 <= b < n and 0 <= c < n):
            continue
        if not (ok[a] and ok[b] and ok[c]):
            continue
        t = []
        for i in (a, b, c):
            j = remap[i]
            if j < 0:
                j = remap[i] = len(out_verts)
                out_verts.append(verts[i])
            t.append(j)
        out_tris.append((t[0], t[1], t[2]))
    if not out_tris:
        raise ModelError(f"model {path} has no triangles")
    return out_verts, out_tris


def _parse_obj(data: bytes) -> tuple[list[Vec3], list[Tri]]:
    nan = math.nan
    verts: list[Vec3] = []
    tris: list[Tri] = []
    for line in data.decode("utf-8", errors="replace").splitlines():
        c0 = line[:1]
        if c0 in (" ", "\t"):
            line = line.lstrip()
            c0 = line[:1]
        if c0 == "v":
            if line[1:2] not in (" ", "\t"):
                continue
            parts = line.split()
            try:
                verts.append((float(parts[1]), float(parts[2]), float(parts[3])))
            except (ValueError, IndexError):
                verts.append((nan, nan, nan))
        elif c0 == "f":
            if line[1:2] not in (" ", "\t"):
                continue
            n = len(verts)
            idx: list[int] = []
            try:
                for tok in line.partition("#")[0].split()[1:]:
                    i = int(tok.split("/", 1)[0])
                    j = n + i if i < 0 else i - 1
                    if not 0 <= j < n:
                        raise ValueError
                    idx.append(j)
            except ValueError:
                continue
            if len(idx) < 3:
                continue
            first = idx[0]
            for k in range(1, len(idx) - 1):
                tris.append((first, idx[k], idx[k + 1]))
    return verts, tris


def _index_triangles(corners: Iterable[tuple[Vec3, Vec3, Vec3]]) -> tuple[list[Vec3], list[Tri]]:
    """Dedupe exactly-equal vertices; exact keys keep tiny/huge models intact."""
    index: dict[Vec3, int] = {}
    tris: list[Tri] = []
    setdefault = index.setdefault
    for a, b, c in corners:
        tris.append((setdefault(a, len(index)), setdefault(b, len(index)), setdefault(c, len(index))))
    return list(index), tris


_STL_VERTEX = re.compile(rb"vertex\s+(\S+)\s+(\S+)\s+(\S+)")


def _stl_binary(data: bytes, n: int) -> tuple[list[Vec3], list[Tri]]:
    records = struct.iter_unpack("<12fH", memoryview(data)[84 : 84 + 50 * n])
    return _index_triangles((r[3:6], r[6:9], r[9:12]) for r in records)


def _stl_ascii(data: bytes) -> tuple[list[Vec3], list[Tri]]:
    flat = [tok for m in _STL_VERTEX.findall(data) for tok in m]
    try:
        floats = list(map(float, flat))
    except ValueError:
        floats = []
        for tok in flat:
            try:
                floats.append(float(tok))
            except ValueError:
                floats.append(math.nan)
    it = iter(floats)
    points = list(zip(it, it, it))
    corners = zip(points[0::3], points[1::3], points[2::3])
    return _index_triangles(corners)


def _parse_stl(data: bytes) -> tuple[list[Vec3], list[Tri]]:
    if len(data) >= 84:
        n = struct.unpack_from("<I", data, 80)[0]
        if 84 + 50 * n == len(data):
            return _stl_binary(data, n)
    verts, tris = _stl_ascii(data)
    if not tris and len(data) >= 84:
        n = struct.unpack_from("<I", data, 80)[0]
        if 0 < n and 84 + 50 * n <= len(data):
            return _stl_binary(data, n)
    return verts, tris


def load_model_file(path: str, up: str | None = None) -> Mesh:
    """Load an ``.obj`` or ``.stl`` file.  ``up`` is ``"y"`` or ``"z"`` (default by format)."""
    p = Path(path)
    if not p.is_file():
        raise ModelError(f"model file not found: {path}")
    suffix = p.suffix
    kind = suffix.lower()
    if kind not in (".obj", ".stl"):
        raise ModelError(f"unsupported model format {suffix!r} (use .obj or .stl)")
    if up is not None and up.lower() not in ("y", "z"):
        raise ModelError(f"unknown up axis {up!r} (use y or z)")
    try:
        data = p.read_bytes()
    except OSError as exc:
        raise ModelError(f"cannot read model {path}: {exc}") from exc

    verts, tris = _parse_obj(data) if kind == ".obj" else _parse_stl(data)
    verts, tris = _finish(path, verts, tris)

    axis = (up or ("z" if kind == ".stl" else "y")).lower()
    if axis == "z":
        verts = [(x, z, -y) for x, y, z in verts]
    return Mesh(p.stem, verts, tris)


# ---------------------------------------------------------------------------
# Primitive builders
# ---------------------------------------------------------------------------


def _spow(c: float, e: float) -> float:
    return c if e == 1.0 else math.copysign(abs(c) ** e, c)


def _blob(center: Vec3, radii: Vec3, e: float = 1.0, lon: int = 16, lat: int = 10, name: str = "blob") -> Mesh:
    """Superellipsoid (e=1 is an ellipsoid), outward-wound, with single pole vertices."""
    cx, cy, cz = center
    rx, ry, rz = radii
    verts: list[Vec3] = [(cx, cy + ry, cz)]
    ring = [(_spow(math.cos(2.0 * math.pi * j / lon), e), _spow(math.sin(2.0 * math.pi * j / lon), e)) for j in range(lon)]
    for i in range(1, lat):
        th = math.pi / 2.0 - math.pi * i / lat
        ct = _spow(math.cos(th), e)
        st = _spow(math.sin(th), e)
        for cph, sph in ring:
            verts.append((cx + rx * ct * cph, cy + ry * st, cz + rz * ct * sph))
    south = len(verts)
    verts.append((cx, cy - ry, cz))

    tris: list[Tri] = []
    for j in range(lon):
        j1 = (j + 1) % lon
        tris.append((0, 1 + j1, 1 + j))
        base = 1 + (lat - 2) * lon
        tris.append((south, base + j, base + j1))
    for r in range(lat - 2):
        u = 1 + r * lon
        lo = u + lon
        for j in range(lon):
            j1 = (j + 1) % lon
            tris.append((lo + j, u + j, lo + j1))
            tris.append((lo + j1, u + j, u + j1))
    return Mesh(name, verts, tris)


def _cylinder(p0: Vec3, p1: Vec3, r: float, segs: int = 10, name: str = "cylinder") -> Mesh:
    """Capped cylinder along p0 -> p1, outward-wound."""
    ax = (p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2])
    length = math.sqrt(ax[0] ** 2 + ax[1] ** 2 + ax[2] ** 2)
    w = (ax[0] / length, ax[1] / length, ax[2] / length)
    h = (1.0, 0.0, 0.0) if abs(w[0]) < 0.9 else (0.0, 1.0, 0.0)
    u = (h[1] * w[2] - h[2] * w[1], h[2] * w[0] - h[0] * w[2], h[0] * w[1] - h[1] * w[0])
    ul = math.sqrt(u[0] ** 2 + u[1] ** 2 + u[2] ** 2)
    u = (u[0] / ul, u[1] / ul, u[2] / ul)
    v = (w[1] * u[2] - w[2] * u[1], w[2] * u[0] - w[0] * u[2], w[0] * u[1] - w[1] * u[0])

    verts: list[Vec3] = []
    for p in (p0, p1):
        for k in range(segs):
            a = 2.0 * math.pi * k / segs
            c, s = r * math.cos(a), r * math.sin(a)
            verts.append(
                (p[0] + c * u[0] + s * v[0], p[1] + c * u[1] + s * v[1], p[2] + c * u[2] + s * v[2])
            )
    cb = len(verts)
    verts.append(p0)
    ct = len(verts)
    verts.append(p1)

    tris: list[Tri] = []
    for k in range(segs):
        k1 = (k + 1) % segs
        tris.append((k, k1, segs + k))
        tris.append((k1, segs + k1, segs + k))
        tris.append((cb, k1, k))
        tris.append((ct, segs + k, segs + k1))
    return Mesh(name, verts, tris)


def _merge(name: str, parts: Iterable[Mesh]) -> Mesh:
    verts: list[Vec3] = []
    tris: list[Tri] = []
    for part in parts:
        off = len(verts)
        verts.extend(part.verts)
        tris.extend((a + off, b + off, c + off) for a, b, c in part.tris)
    return Mesh(name, verts, tris)


# ---------------------------------------------------------------------------
# Presets
# ---------------------------------------------------------------------------


def _naca_profile(u: float) -> tuple[float, float]:
    """Return (camber yc, half-thickness yt) at dimensionless chord u in [0, 1]."""
    u = min(1.0, max(0.0, u))
    if u < _CAMBER_P:
        yc = (_CAMBER_M / (_CAMBER_P * _CAMBER_P)) * (2.0 * _CAMBER_P * u - u * u)
    else:
        one_m_p = 1.0 - _CAMBER_P
        yc = (_CAMBER_M / (one_m_p * one_m_p)) * ((1.0 - 2.0 * _CAMBER_P) + 2.0 * _CAMBER_P * u - u * u)
    yt = 5.0 * _THICK_TC * (
        0.2969 * math.sqrt(u)
        - 0.1260 * u
        - 0.3516 * u * u
        + 0.2843 * u * u * u
        - 0.1036 * u * u * u * u
    )
    return yc, yt


def _wing() -> Mesh:
    half_span = 1.1
    pitch = math.radians(8.0)
    ca, sa = math.cos(pitch), math.sin(pitch)

    ring: list[tuple[float, float]] = []
    for i in range(_N_HALF + 1):
        yc, yt = _naca_profile(_U_COS[i])
        ring.append((_U_COS[i] - 0.25, yc + yt))
    for i in range(_N_HALF - 1, 0, -1):
        yc, yt = _naca_profile(_U_COS[i])
        ring.append((_U_COS[i] - 0.25, yc - yt))
    m = len(ring)
    ring = [(x * ca + y * sa, -x * sa + y * ca) for x, y in ring]
    yc3, _ = _naca_profile(0.3)
    cx, cy = (0.3 - 0.25) * ca + yc3 * sa, -(0.3 - 0.25) * sa + yc3 * ca

    verts: list[Vec3] = []
    tris: list[Tri] = []
    for z in (-half_span, half_span):
        verts.extend((x, y, z) for x, y in ring)
    for i in range(m):
        a0, b0 = i, (i + 1) % m
        a1, b1 = a0 + m, b0 + m
        tris.append((a0, b1, b0))
        tris.append((a0, a1, b1))
    for z, flip in ((-half_span, False), (half_span, True)):
        base = len(verts)
        verts.extend((x, y, z) for x, y in ring)
        center = len(verts)
        verts.append((cx, cy, z))
        for i in range(m):
            a, b = base + i, base + (i + 1) % m
            tris.append((center, b, a) if flip else (center, a, b))
    return Mesh("wing", verts, tris)


def _cow() -> Mesh:
    parts = [
        _blob((0.0, 1.0, 0.0), (0.85, 0.38, 0.33), e=0.85),
        _blob((-0.78, 1.12, 0.0), (0.3, 0.22, 0.18)),
        _blob((-1.05, 1.15, 0.0), (0.28, 0.2, 0.16)),
        _blob((-1.28, 1.02, 0.0), (0.14, 0.13, 0.14)),
        _blob((0.35, 0.62, 0.0), (0.16, 0.1, 0.14)),
        _blob((0.9, 0.85, 0.0), (0.04, 0.3, 0.04)),
    ]
    for s in (-1.0, 1.0):
        parts.append(_blob((-0.98, 1.33, 0.2 * s), (0.06, 0.04, 0.12)))
        parts.append(_blob((-1.0, 1.38, 0.1 * s), (0.03, 0.08, 0.03)))
    for x in (-0.55, 0.55):
        for z in (-0.18, 0.18):
            parts.append(_cylinder((x, 0.0, z), (x, 0.8, z), 0.08))
    return _merge("cow", parts)


def _car() -> Mesh:
    parts = [
        _blob((0.0, 0.42, 0.0), (1.0, 0.22, 0.45), e=0.35, lon=24, lat=12),
        _blob((0.1, 0.74, 0.0), (0.55, 0.18, 0.4), e=0.5),
    ]
    for x in (-0.62, 0.62):
        for s in (-1.0, 1.0):
            parts.append(_cylinder((x, 0.2, 0.37 * s), (x, 0.2, 0.53 * s), 0.2, segs=14))
    return _merge("car", parts)


def _sphere() -> Mesh:
    return _blob((0.0, 0.0, 0.0), (0.5, 0.5, 0.5), lon=32, lat=16, name="sphere")


PRESETS: dict[str, tuple[Callable[[], Mesh], bool]] = {
    "wing": (_wing, False),
    "cow": (_cow, True),
    "car": (_car, True),
    "sphere": (_sphere, False),
}


# ---------------------------------------------------------------------------
# Preparation
# ---------------------------------------------------------------------------


def _cluster(verts: list[Vec3], unit: list[Vec3], tris: list[Tri], g: int) -> tuple[list[Vec3], list[Tri]]:
    """Merge vertices into g^3 grid cells (cell means); drop collapsed/duplicate tris."""
    gm = g - 1
    slot_of: dict[int, int] = {}
    sums: list[list[float]] = []
    cell = [0] * len(verts)
    for i, (ux, uy, uz) in enumerate(unit):
        ix, iy, iz = int(ux * g), int(uy * g), int(uz * g)
        key = ((ix if ix < gm else gm) * g + (iy if iy < gm else gm)) * g + (iz if iz < gm else gm)
        s = slot_of.get(key)
        if s is None:
            s = slot_of[key] = len(sums)
            sums.append([0.0, 0.0, 0.0, 0.0])
        acc = sums[s]
        x, y, z = verts[i]
        acc[0] += x
        acc[1] += y
        acc[2] += z
        acc[3] += 1.0
        cell[i] = s

    seen: set[Tri] = set()
    kept: list[Tri] = []
    for a, b, c in tris:
        a, b, c = cell[a], cell[b], cell[c]
        if a == b or b == c or a == c:
            continue
        canon = tuple(sorted((a, b, c)))
        if canon in seen:
            continue
        seen.add(canon)
        kept.append((a, b, c))

    remap = [-1] * len(sums)
    out_verts: list[Vec3] = []
    out_tris: list[Tri] = []
    for a, b, c in kept:
        t = []
        for s in (a, b, c):
            j = remap[s]
            if j < 0:
                j = remap[s] = len(out_verts)
                acc = sums[s]
                n = acc[3]
                out_verts.append((acc[0] / n, acc[1] / n, acc[2] / n))
            t.append(j)
        out_tris.append((t[0], t[1], t[2]))
    return out_verts, out_tris


def _decimate(verts: list[Vec3], tris: list[Tri], target: int) -> tuple[list[Vec3], list[Tri]]:
    xs, ys, zs = zip(*verts)
    mn = (min(xs), min(ys), min(zs))
    ext = max(max(xs) - mn[0], max(ys) - mn[1], max(zs) - mn[2])
    if not (ext > 0.0 and math.isfinite(ext)):
        return verts, tris
    inv = 1.0 / ext
    unit = [((x - mn[0]) * inv, (y - mn[1]) * inv, (z - mn[2]) * inv) for x, y, z in verts]

    best: tuple[list[Vec3], list[Tri]] | None = None
    g = _START_GRID
    while True:
        res = _cluster(verts, unit, tris, g)
        if not res[1]:
            break
        best = res
        count = len(res[1])
        if count <= target or g <= 2:
            break
        # triangle count scales ~g^2; jump close to the target instead of crawling by 0.8x
        g = max(2, min(int(g * 0.8), int(g * math.sqrt(target / count) * 0.95)))
    return best if best is not None else (verts, tris)


def prepare(mesh: Mesh, on_floor: bool, yaw_deg: float) -> Mesh:
    """Yaw about y, decimate to <= 8000 tris, scale to a unit bbox and place in the tunnel."""
    verts = mesh.verts
    tris = mesh.tris

    yaw = float(yaw_deg) % 360.0
    if yaw:
        exact = {90.0: (0.0, 1.0), 180.0: (-1.0, 0.0), 270.0: (0.0, -1.0)}
        c, s = exact.get(yaw) or (math.cos(math.radians(yaw)), math.sin(math.radians(yaw)))
        verts = [(x * c + z * s, y, -x * s + z * c) for x, y, z in verts]

    if len(tris) > MAX_TRIS:
        verts, tris = _decimate(verts, tris, MAX_TRIS)

    xs, ys, zs = zip(*verts)
    lo = (min(xs), min(ys), min(zs))
    hi = (max(xs), max(ys), max(zs))
    ext = max(hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2])
    if not (ext > 0.0 and math.isfinite(ext)) or not math.isfinite(1.0 / ext):
        raise ModelError(f"model {mesh.name} has no usable size")
    s = 1.0 / ext
    cx = lo[0] * 0.5 + hi[0] * 0.5
    cz = lo[2] * 0.5 + hi[2] * 0.5
    if on_floor:
        y0, yoff = lo[1], 0.0
    else:
        y0, yoff = lo[1] * 0.5 + hi[1] * 0.5, 0.6
    verts = [((x - cx) * s, (y - y0) * s + yoff, (z - cz) * s) for x, y, z in verts]

    # exactly flat triangles carry no normal; drop them and any vertex left unused
    kept = []
    for t in tris:
        a, b, c = verts[t[0]], verts[t[1]], verts[t[2]]
        ux, uy, uz = b[0] - a[0], b[1] - a[1], b[2] - a[2]
        vx, vy, vz = c[0] - a[0], c[1] - a[1], c[2] - a[2]
        if (uy * vz - uz * vy) or (uz * vx - ux * vz) or (ux * vy - uy * vx):
            kept.append(t)
    if len(kept) != len(tris):
        if not kept:
            raise ModelError(f"model {mesh.name} has no triangles")
        verts, kept = _finish(mesh.name, verts, kept)
    return Mesh(mesh.name, verts, kept)


# ---------------------------------------------------------------------------
# User model discovery
# ---------------------------------------------------------------------------


def user_model_dir() -> Path:
    base = os.environ.get("XDG_DATA_HOME")
    root = Path(base) if base else Path.home() / ".local" / "share"
    return root / "eng-anim" / "models"


def discover_user_models() -> list[Path]:
    d = user_model_dir()
    try:
        found = [p for p in d.iterdir() if p.suffix.lower() in (".obj", ".stl") and p.is_file()]
    except OSError:
        return []
    return sorted(found)
