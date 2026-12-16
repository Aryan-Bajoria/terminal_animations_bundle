"""Native-pixel RGBA wind tunnel for terminals that display images (Kitty graphics protocol).

`PixelView` renders the static scene once per camera and model: a translucent floor plate with a
soft cast shadow and grid, the pressure-shaded body with anti-aliased silhouettes, and depth-tested
stream tubes. `overlay(t)` paints only the moving tracer packets and wake smoke into one reused
transparent buffer, clearing just the pixels the previous frame touched.

Both buffers are tightly packed straight-alpha RGBA, `width * height * 4` bytes, top row first.
"""

from __future__ import annotations

import math
import sys
from array import array
from bisect import bisect_left
from math import ceil, exp, floor, sqrt
from typing import TYPE_CHECKING

from ...engine import hash2d
from .camera import Camera
from .field import H as VOXEL
from .field import LIGHT, NX, NY, NZ, X0, X1, Z0, Z1

if TYPE_CHECKING:
    from .field import Flow
    from .mesh import Mesh

RGB = tuple[int, int, int]

_U32 = "I" if array("I").itemsize == 4 else "L"
_SR, _SG, _SB, _SA = (0, 8, 16, 24) if sys.byteorder == "little" else (24, 16, 8, 0)
_INF = float("inf")
_NEAR = 0.08

# Surface shading table: pressure levels x diffuse levels, plus a separate highlight channel.
_NC = 256
_NS = 64
_S_MAX = 1.3
_NW = 32
_BANDS = 12
_BAND_MIX = 0.2
_FILL = (0.55, 0.25, -0.8)
_SKY = 0.14

_SUBROWS = (0.125, 0.375, 0.625, 0.875)
_SHADOW_UP = 4
_SHADOW_LEVELS = 32

# Streamlines, arrowheads and wake smoke. Times are flight times along a streamline.
_MAX_TUBES = 48
_MAX_CONTEXT = 12
_FOCUS_SCORE = 0.05
_SEED_GAP = 0.09
_CONTEXT_GAP = 0.24
_CONTEXT_ALPHA = 0.5
_LINE_ALPHA = 0.85
_FRONT = 0.28
_ARROW_ALPHA = 1.0
_ARROW_SPACING = 86.0
_ARROW_SPEED = 64.0
_ARROW_LEN = 6.5
_ARROW_ANGLE = 0.62
_ARROW_BINS = 16
_OVERLAY_SCALE = 3
_RATE = 0.62
_PUFF_PERIOD = 0.55
_JITTER = 0.03
_ALPHA_LEVELS = 64
_SMOKE = (214, 224, 236)
_WHITE = (255, 255, 255)


def _pack(r: int, g: int, b: int, a: int) -> int:
    return r << _SR | g << _SG | b << _SB | a << _SA


def _over(img: array, i: int, r: float, g: float, b: float, a: float) -> None:
    """Composite a straight-alpha color (a in 0..1) over pixel i."""
    d = img[i]
    da = (d >> _SA & 255) * (1.0 / 255.0)
    if da <= 0.0:
        img[i] = _pack(int(r + 0.5), int(g + 0.5), int(b + 0.5), int(a * 255.0 + 0.5))
        return
    oa = a + da * (1.0 - a)
    k = a / oa
    dr, dg, db = d >> _SR & 255, d >> _SG & 255, d >> _SB & 255
    img[i] = _pack(
        int(dr + (r - dr) * k + 0.5), int(dg + (g - dg) * k + 0.5), int(db + (b - db) * k + 0.5),
        int(oa * 255.0 + 0.5),
    )


def _mix(p: int, q: int, w: float) -> int:
    """Premultiplied blend of packed pixels: p * (1 - w) + q * w."""
    pa = (p >> _SA & 255) * (1.0 - w)
    qa = (q >> _SA & 255) * w
    oa = pa + qa
    if oa < 0.5:
        return 0
    kp, kq = pa / oa, qa / oa
    return _pack(
        int((p >> _SR & 255) * kp + (q >> _SR & 255) * kq + 0.5),
        int((p >> _SG & 255) * kp + (q >> _SG & 255) * kq + 0.5),
        int((p >> _SB & 255) * kp + (q >> _SB & 255) * kq + 0.5),
        int(oa + 0.5),
    )


def _lerp(a: RGB, b: RGB, t: float) -> tuple[float, float, float]:
    return (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t)


def _ramp_at(lut: list[RGB], u: float) -> tuple[float, float, float]:
    m = len(lut) - 1
    x = min(max(u, 0.0), 1.0) * m
    k = min(int(x), m - 1)
    return _lerp(lut[k], lut[k + 1], x - k)


def _norm3(x: float, y: float, z: float) -> tuple[float, float, float]:
    n = sqrt(x * x + y * y + z * z) or 1.0
    return (x / n, y / n, z / n)


# ---------------------------------------------------------------------------
# Caches keyed by object identity: per palette, per mesh, per flow
# ---------------------------------------------------------------------------

_SHADE_CACHE: dict[tuple, array] = {}
_MESH_CACHE: list[tuple[Mesh, tuple]] = []
_SHADOW_CACHE: list[tuple[Flow, tuple]] = []


def _shade_table(lut: list[RGB]) -> array:
    """Packed opaque colors indexed by pressure level * _NS + diffuse level.

    The pressure ramp mixes in a little of its own quantized value, the banded look of CFD contours.
    """
    key = tuple(lut)
    tbl = _SHADE_CACHE.get(key)
    if tbl is not None:
        return tbl
    tbl = array(_U32, bytes(4 * _NC * _NS))
    step = _S_MAX / _NS
    for ci in range(_NC):
        u = (ci + 0.5) / _NC
        c = _ramp_at(lut, u)
        q = _ramp_at(lut, (min(int(u * _BANDS), _BANDS - 1) + 0.5) / _BANDS)
        r, g, b = _lerp(c, q, _BAND_MIX)
        base = ci * _NS
        for si in range(_NS):
            s = (si + 0.5) * step
            tbl[base + si] = _pack(min(255, int(r * s + 0.5)), min(255, int(g * s + 0.5)),
                                   min(255, int(b * s + 0.5)), 255)
    _SHADE_CACHE.clear()
    _SHADE_CACHE[key] = tbl
    return tbl


def _mesh_data(mesh: Mesh) -> tuple:
    for m, data in _MESH_CACHE:
        if m is mesh:
            return data
    data = _analyse(mesh)
    _MESH_CACHE.insert(0, (mesh, data))
    del _MESH_CACHE[4:]
    return data


def _analyse(mesh: Mesh) -> tuple:
    """Face normals, crease-aware corner normals and edge adjacency, all independent of the view.

    Winding may be inconsistent across a model file, so neighbouring normals are sign-aligned to the
    face before smoothing and lighting later faces each triangle toward the eye.
    """
    verts, tris = mesh.verts, mesh.tris
    raw: list[tuple[float, float, float]] = []
    unit: list[tuple[float, float, float]] = []
    vfaces: list[list[int]] = [[] for _ in verts]
    adj: dict[tuple[int, int], list[int]] = {}
    for t, (a, b, c) in enumerate(tris):
        x0, y0, z0 = verts[a]
        x1, y1, z1 = verts[b]
        x2, y2, z2 = verts[c]
        ux, uy, uz = x1 - x0, y1 - y0, z1 - z0
        vx, vy, vz = x2 - x0, y2 - y0, z2 - z0
        cx, cy, cz = uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx
        l = sqrt(cx * cx + cy * cy + cz * cz)
        raw.append((cx, cy, cz))
        unit.append((cx / l, cy / l, cz / l) if l > 1e-15 else (0.0, 0.0, 0.0))
        vfaces[a].append(t)
        vfaces[b].append(t)
        vfaces[c].append(t)
        for p, q, o in ((a, b, c), (b, c, a), (c, a, b)):
            key = (p, q) if p < q else (q, p)
            opp = adj.get(key)
            if opp is None:
                adj[key] = [o]
            else:
                opp.append(o)
    corners: list[tuple[tuple[float, float, float], ...]] = []
    for t, tri in enumerate(tris):
        ux, uy, uz = unit[t]
        cn = []
        for v in tri:
            sx = sy = sz = 0.0
            for f in vfaces[v]:
                fx, fy, fz = unit[f]
                d = fx * ux + fy * uy + fz * uz
                if d >= 0.5:
                    rx, ry, rz = raw[f]
                    sx += rx
                    sy += ry
                    sz += rz
                elif d <= -0.5:
                    rx, ry, rz = raw[f]
                    sx -= rx
                    sy -= ry
                    sz -= rz
            l = sqrt(sx * sx + sy * sy + sz * sz)
            cn.append((sx / l, sy / l, sz / l) if l > 1e-15 else (ux, uy, uz))
        corners.append(tuple(cn))
    edges = [(p, q, opp) for (p, q), opp in adj.items()]
    return unit, corners, edges


def _blur_grid(a: list[float], nu: int, nv: int, passes: int) -> list[float]:
    for _ in range(passes):
        b = [0.0] * (nu * nv)
        for u in range(nu):
            row = u * nv
            for v in range(nv):
                lo = v - 1 if v else v
                hi = v + 1 if v < nv - 1 else v
                b[row + v] = (a[row + lo] + a[row + v] + a[row + hi]) * (1.0 / 3.0)
        a = [0.0] * (nu * nv)
        for u in range(nu):
            lo = (u - 1 if u else u) * nv
            hi = (u + 1 if u < nu - 1 else u) * nv
            mid = u * nv
            for v in range(nv):
                a[mid + v] = (b[lo + v] + b[mid + v] + b[hi + v]) * (1.0 / 3.0)
    return a


def _shadow_grid(flow: Flow) -> tuple:
    for f, data in _SHADOW_CACHE:
        if f is flow:
            return data
    data = _build_shadow(flow)
    _SHADOW_CACHE.insert(0, (flow, data))
    del _SHADOW_CACHE[4:]
    return data


def _build_shadow(flow: Flow) -> tuple:
    """Floor shadow levels on a grid _SHADOW_UP times finer than the voxels, plus its occupied box.

    Each solid voxel casts along the key light, fainter the higher it floats; voxels resting on the
    floor add a tight contact shadow.
    """
    solid = flow.solid
    lx, ly, lz = LIGHT
    kx, kz = -lx / ly, -lz / ly
    cast = [0.0] * (NX * NZ)
    contact = [0.0] * (NX * NZ)
    nyz = NY * NZ
    inv = 1.0 / VOXEL
    idx = solid.find(1)
    while idx >= 0:
        i, rem = divmod(idx, nyz)
        j, k = divmod(rem, NZ)
        y = (j + 0.5) * VOXEL
        ci = floor(i + 0.5 + y * kx * inv)
        ck = floor(k + 0.5 + y * kz * inv)
        if 0 <= ci < NX and 0 <= ck < NZ:
            v = exp(-1.5 * y)
            c = ci * NZ + ck
            if v > cast[c]:
                cast[c] = v
        if j < 3:
            c = i * NZ + k
            v = 1.0 - j / 3.0
            if v > contact[c]:
                contact[c] = v
        idx = solid.find(1, idx + 1)
    cast = _blur_grid(cast, NX, NZ, 3)
    contact = _blur_grid(contact, NX, NZ, 1)
    base = [min(1.0, 0.62 * a + 0.5 * b) for a, b in zip(cast, contact)]

    up = _SHADOW_UP
    gu, gv = NX * up, NZ * up
    grid = bytearray(gu * gv)
    top = _SHADOW_LEVELS - 1
    umin, umax, vmin, vmax = gu, -1, gv, -1
    for u in range(gu):
        x = (u + 0.5) / up - 0.5
        i0 = min(max(int(floor(x)), 0), NX - 1)
        i1 = min(i0 + 1, NX - 1)
        fx = min(max(x - i0, 0.0), 1.0)
        r0, r1 = i0 * NZ, i1 * NZ
        for v in range(gv):
            z = (v + 0.5) / up - 0.5
            k0 = min(max(int(floor(z)), 0), NZ - 1)
            k1 = min(k0 + 1, NZ - 1)
            fz = min(max(z - k0, 0.0), 1.0)
            a = base[r0 + k0] + (base[r1 + k0] - base[r0 + k0]) * fx
            b = base[r0 + k1] + (base[r1 + k1] - base[r0 + k1]) * fx
            lvl = int((a + (b - a) * fz) * top + 0.5)
            if lvl:
                grid[u * gv + v] = lvl
                umin, umax = min(umin, u), max(umax, u)
                vmin, vmax = min(vmin, v), max(vmax, v)
    return grid, gu, gv, (umin, umax + 1, vmin, vmax + 1)


# ---------------------------------------------------------------------------
# Geometry helpers
# ---------------------------------------------------------------------------


def _clip_polygon(poly: list, eye: tuple, fwd: tuple) -> list:
    """Sutherland-Hodgman clip of a world polygon to the camera's near plane."""

    def depth(p: tuple) -> float:
        return (p[0] - eye[0]) * fwd[0] + (p[1] - eye[1]) * fwd[1] + (p[2] - eye[2]) * fwd[2] - _NEAR

    out = []
    n = len(poly)
    for i in range(n):
        a, b = poly[i], poly[(i + 1) % n]
        da, db = depth(a), depth(b)
        if da >= 0.0:
            out.append(a)
        if (da >= 0.0) != (db >= 0.0):
            t = da / (da - db)
            out.append((a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t))
    return out


def _clip_segment(a: tuple, b: tuple, eye: tuple, fwd: tuple) -> tuple | None:
    da = (a[0] - eye[0]) * fwd[0] + (a[1] - eye[1]) * fwd[1] + (a[2] - eye[2]) * fwd[2] - _NEAR
    db = (b[0] - eye[0]) * fwd[0] + (b[1] - eye[1]) * fwd[1] + (b[2] - eye[2]) * fwd[2] - _NEAR
    if da < 0.0 and db < 0.0:
        return None
    if da < 0.0 or db < 0.0:
        t = da / (da - db)
        m = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t)
        return (m, b) if da < 0.0 else (a, m)
    return a, b


def _coverage_rows(poly: list[tuple[float, float]], w: int, h: int):
    """Yield (y, full_start, full_end, partial) covering a convex screen polygon.

    Pixels in [full_start, full_end) are fully inside; `partial` lists (x, coverage) for edge pixels,
    with coverage measured exactly per sub-scanline over four sub-scanlines.
    """
    edges = []
    n = len(poly)
    for i in range(n):
        (ax, ay), (bx, by) = poly[i], poly[(i + 1) % n]
        if ay == by:
            continue
        if ay > by:
            ax, ay, bx, by = bx, by, ax, ay
        edges.append((ay, by, ax, (bx - ax) / (by - ay)))
    ys = [p[1] for p in poly]
    fw = float(w)
    nsub = len(_SUBROWS)
    for y in range(max(0, int(floor(min(ys)))), min(h, int(ceil(max(ys))))):
        spans = []
        for sub in _SUBROWS:
            py = y + sub
            lo, hi = _INF, -_INF
            for ay, by, ax, k in edges:
                if ay <= py < by:
                    x = ax + (py - ay) * k
                    if x < lo:
                        lo = x
                    if x > hi:
                        hi = x
            lo = max(lo, 0.0)
            hi = min(hi, fw)
            if hi > lo:
                spans.append((lo, hi))
        if not spans:
            continue
        ps = int(floor(min(s[0] for s in spans)))
        pe = int(ceil(max(s[1] for s in spans)))
        fs, fe = pe, pe
        if len(spans) == nsub:
            a = int(ceil(max(s[0] for s in spans)))
            b = int(floor(min(s[1] for s in spans)))
            if b > a:
                fs, fe = a, b
        partial = []
        for x in (*range(ps, fs), *range(fe, pe)):
            cov = 0.0
            for lo, hi in spans:
                o = min(x + 1.0, hi) - max(float(x), lo)
                if o > 0.0:
                    cov += o
            if cov > 0.0:
                partial.append((x, cov / nsub))
        yield y, fs, fe, partial


def _homography(src: list[tuple[float, float]], dst: list[tuple[float, float]]) -> list[float]:
    """3x3 projective map (h8 = 1) taking four src points to four dst points."""
    m = []
    for (u, v), (x, z) in zip(src, dst):
        m.append([u, v, 1.0, 0.0, 0.0, 0.0, -u * x, -v * x, x])
        m.append([0.0, 0.0, 0.0, u, v, 1.0, -u * z, -v * z, z])
    for c in range(8):
        p = max(range(c, 8), key=lambda r: abs(m[r][c]))
        m[c], m[p] = m[p], m[c]
        piv = m[c][c]
        for r in range(8):
            if r != c and m[r][c]:
                f = m[r][c] / piv
                rr, rc = m[r], m[c]
                for k in range(c, 9):
                    rr[k] -= f * rc[k]
    return [m[r][8] / m[r][r] for r in range(8)] + [1.0]


def _wu_line(img: array, w: int, h: int, p: tuple, q: tuple, rgb: RGB, a0: float, a1: float) -> None:
    """One-pixel anti-aliased line with alpha interpolated from a0 to a1."""
    x0, y0 = p[0], p[1]
    x1, y1 = q[0], q[1]
    steep = abs(y1 - y0) > abs(x1 - x0)
    if steep:
        x0, y0, x1, y1 = y0, x0, y1, x1
    if x0 > x1:
        x0, y0, x1, y1, a0, a1 = x1, y1, x0, y0, a1, a0
    dx = x1 - x0
    if dx < 1e-9:
        return
    g = (y1 - y0) / dx
    major, minor = (h, w) if steep else (w, h)
    r, gg, b = rgb
    for m in range(max(int(ceil(x0 - 0.5)), 0), min(int(ceil(x1 - 0.5)), major)):
        t = (m + 0.5 - x0) / dx
        c = y0 + g * (m + 0.5 - x0) - 0.5
        i0 = floor(c)
        f = c - i0
        a = a0 + (a1 - a0) * t
        for mi, wt in ((i0, 1.0 - f), (i0 + 1, f)):
            if 0 <= mi < minor and wt > 0.03:
                _over(img, m * w + mi if steep else mi * w + m, r, gg, b, a * wt)


# ---------------------------------------------------------------------------
# The view
# ---------------------------------------------------------------------------


class PixelView:
    """Static RGBA scene plus a per-frame transparent tracer overlay for one camera and model."""

    def __init__(
        self,
        mesh: Mesh,
        flow: Flow,
        width: int,
        height: int,
        az: float,
        el: float,
        zoom: float,
        surface_lut: list[RGB],
        stream_lut: list[RGB],
        frame: RGB,
    ) -> None:
        self.width = width
        self.height = height
        cam = Camera(width, height, az, el, zoom)
        n = width * height
        img = array(_U32, bytes(4 * n))
        zbuf = array("d", [_INF]) * n
        self._floor(img, cam, flow, frame)
        proj = [cam.project(v) for v in mesh.verts]
        self._body(img, zbuf, cam, mesh, flow, proj, surface_lut)
        self._silhouettes(img, zbuf, mesh, proj)
        self._streams(img, zbuf, cam, flow, stream_lut)
        self.rgba = img.tobytes()

        # The moving overlay is kept at half resolution and scaled up by the terminal, which
        # cuts both the per-frame drawing and the compressed upload to a quarter.
        self._ovw = max(1, width // _OVERLAY_SCALE)
        self._ovh = max(1, height // _OVERLAY_SCALE)
        self.ov_width, self.ov_height = self._ovw, self._ovh
        self._ov = bytearray(4 * self._ovw * self._ovh)
        self._ov32 = memoryview(self._ov).cast(_U32)
        self._touched: list[int] = []
        self._ov_table = self._overlay_table(stream_lut)
        stamps, self._stamp_margin = _arrow_stamps(self._ovw / 1200.0, self._ovw)
        self._stamps = _arrow_pixels(stamps, self._ov_table, len(stream_lut))

    # ------------------------------------------------------------------ floor

    def _floor(self, img: array, cam: Camera, flow: Flow, frame: RGB) -> None:
        w, h = self.width, self.height
        eye, fwd = cam.eye, cam.forward
        plate = _clip_polygon([(X0, 0.0, Z0), (X1, 0.0, Z0), (X1, 0.0, Z1), (X0, 0.0, Z1)], eye, fwd)
        if len(plate) < 3:
            return
        pts = [cam.project(p) for p in plate]
        near = max(pts, key=lambda p: p[1])
        far = min(pts, key=lambda p: p[1])
        if near[1] - far[1] < 1.0:
            return
        zmin, zmax = min(p[2] for p in pts), max(p[2] for p in pts)
        inv_near, inv_far = 1.0 / near[2], 1.0 / far[2]
        dinv = (inv_far - inv_near) / (far[1] - near[1])
        zspan = max(zmax - zmin, 1e-6)

        hom = self._floor_homography(cam)
        grid, gu, gv, (umin, umax, vmin, vmax) = _shadow_grid(flow)
        cell = VOXEL / _SHADOW_UP
        top = _SHADOW_LEVELS - 1
        dark = _lerp(frame, (0, 0, 0), 0.68)
        far_rgb = _lerp(frame, (0, 0, 0), 0.8)

        for y, fs, fe, partial in _coverage_rows([(p[0], p[1]) for p in pts], w, h):
            py = y + 0.5
            zc = 1.0 / (inv_near + (py - near[1]) * dinv)
            t = min(max((zc - zmin) / zspan, 0.0), 1.0)
            r, g, b = _lerp(dark, far_rgb, t)
            alpha = 0.62 - 0.4 * t
            row = y * w
            if fe > fs:
                img[row + fs:row + fe] = array(_U32, [_pack(int(r), int(g), int(b), int(alpha * 255))]) * (fe - fs)
            for x, cov in partial:
                img[row + x] = _pack(int(r), int(g), int(b), int(alpha * cov * 255 + 0.5))
            if hom is None or fe <= fs or umax <= umin:
                continue
            # Plane coordinates are affine along a row: depth is constant across it.
            gx0, gz0 = self._plane_at(hom, fs + 0.5, py)
            gx1, gz1 = self._plane_at(hom, fe - 0.5, py)
            n = fe - fs
            su0, sv0 = (gx0 - X0) / cell, (gz0 - Z0) / cell
            dsu = ((gx1 - X0) / cell - su0) / max(n - 1, 1)
            dsv = ((gz1 - Z0) / cell - sv0) / max(n - 1, 1)
            lo, hi = 0, n
            for s0, ds, a, bnd in ((su0, dsu, umin, umax), (sv0, dsv, vmin, vmax)):
                if abs(ds) < 1e-12:
                    if not a <= s0 < bnd:
                        lo = hi
                    continue
                e0, e1 = (a - s0) / ds, (bnd - s0) / ds
                if e0 > e1:
                    e0, e1 = e1, e0
                lo = max(lo, int(ceil(e0)))
                hi = min(hi, int(ceil(e1)))
            if lo >= hi:
                continue
            shades = [
                _pack(int(r * (1.0 - 0.8 * s)), int(g * (1.0 - 0.8 * s)), int(b * (1.0 - 0.8 * s)),
                      int((alpha + (0.93 - alpha) * 0.75 * s) * 255))
                for s in (k / top for k in range(_SHADOW_LEVELS))
            ]
            su, sv = su0 + dsu * lo, sv0 + dsv * lo
            gmax_u, gmax_v = gu - 1, gv - 1
            for i in range(row + fs + lo, row + fs + hi):
                iu, iv = int(su), int(sv)
                if 0 <= iu <= gmax_u and 0 <= iv <= gmax_v:
                    lvl = grid[iu * gv + iv]
                    if lvl:
                        img[i] = shades[lvl]
                su += dsu
                sv += dsv

        line = _lerp(frame, _WHITE, 0.15)
        rgb = (int(line[0]), int(line[1]), int(line[2]))
        segments = [((-1.0 + 0.25 * i, 0.0, Z0), (-1.0 + 0.25 * i, 0.0, Z1), 0.34) for i in range(14)]
        segments += [((X0, 0.0, -0.75 + 0.25 * i), (X1, 0.0, -0.75 + 0.25 * i), 0.34) for i in range(7)]
        segments += [((X0, 0.0, Z0), (X1, 0.0, Z0), 0.6), ((X0, 0.0, Z1), (X1, 0.0, Z1), 0.6),
                     ((X0, 0.0, Z0), (X0, 0.0, Z1), 0.6), ((X1, 0.0, Z0), (X1, 0.0, Z1), 0.6)]
        for a, b, strength in segments:
            seg = _clip_segment(a, b, eye, fwd)
            if seg is None:
                continue
            pa, pb = cam.project(seg[0]), cam.project(seg[1])
            fa = 1.0 - 0.75 * min(max((pa[2] - zmin) / zspan, 0.0), 1.0)
            fb = 1.0 - 0.75 * min(max((pb[2] - zmin) / zspan, 0.0), 1.0)
            _wu_line(img, w, h, pa, pb, rgb, strength * fa, strength * fb)

    @staticmethod
    def _floor_homography(cam: Camera) -> list[float] | None:
        """Screen -> floor (x, z) map from a small square around the floor point at screen centre."""
        eye, fwd = cam.eye, cam.forward
        if fwd[1] > -1e-4 or eye[1] <= 0.0:
            return None
        t = -eye[1] / fwd[1]
        cx, cz = eye[0] + fwd[0] * t, eye[2] + fwd[2] * t
        s = 0.2 * t
        world = [(cx - s, cz - s), (cx + s, cz - s), (cx + s, cz + s), (cx - s, cz + s)]
        screen = []
        for x, z in world:
            p = cam.project((x, 0.0, z))
            if p is None:
                return None
            screen.append((p[0], p[1]))
        return _homography(screen, world)

    @staticmethod
    def _plane_at(hm: list[float], u: float, v: float) -> tuple[float, float]:
        d = hm[6] * u + hm[7] * v + 1.0
        return (hm[0] * u + hm[1] * v + hm[2]) / d, (hm[3] * u + hm[4] * v + hm[5]) / d

    # ------------------------------------------------------------------- body

    def _body(self, img: array, zbuf: array, cam: Camera, mesh: Mesh, flow: Flow, proj: list,
              surface_lut: list[RGB]) -> None:
        """Gouraud-shaded z-buffer raster; pressure, diffuse and highlight interpolate per pixel."""
        w, h = self.width, self.height
        tbl = _shade_table(surface_lut)
        unit, corners, _edges = _mesh_data(mesh)
        verts = mesh.verts
        corner_cp = flow.corner_cp
        ex, ey, ez = cam.eye
        lx, ly, lz = LIGHT
        fx_, fy_, fz_ = _norm3(*_FILL)
        n = w * h
        cbuf = bytearray(n)
        sbuf = bytearray(n)
        wbuf = bytearray(n)
        rmin = [w] * h
        rmax = [-1] * h
        c_scale = (_NC - 1.0) / 2.2
        s_scale = _NS / _S_MAX
        w_top = _NW - 0.01

        for ti, (ia, ib, ic) in enumerate(mesh.tris):
            pa, pb, pc = proj[ia], proj[ib], proj[ic]
            if pa is None or pb is None or pc is None:
                continue
            x0, y0, z0 = pa
            x1, y1, z1 = pb
            x2, y2, z2 = pc
            if max(x0, x1, x2) < 0.0 or min(x0, x1, x2) > w or max(y0, y1, y2) < 0.0 or min(y0, y1, y2) > h:
                continue
            area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0)
            if area == 0.0:
                continue

            # Light each corner with its normal turned toward the eye (consistently per face).
            ux, uy, uz = unit[ti]
            vx0, vy0, vz0 = verts[ia]
            flip = ux * (ex - vx0) + uy * (ey - vy0) + uz * (ez - vz0) < 0.0
            attrs = []
            for (nx, ny, nz), vi in zip(corners[ti], (ia, ib, ic)):
                if flip:
                    nx, ny, nz = -nx, -ny, -nz
                px, py, pz = verts[vi]
                vx, vy, vz = _norm3(ex - px, ey - py, ez - pz)
                ndl = nx * lx + ny * ly + nz * lz
                s = 0.3 + _SKY * ny + 0.72 * (ndl if ndl > 0.0 else 0.0)
                nf = nx * fx_ + ny * fy_ + nz * fz_
                if nf > 0.0:
                    s += 0.2 * nf
                hx, hy, hz = _norm3(lx + vx, ly + vy, lz + vz)
                nh = nx * hx + ny * hy + nz * hz
                spec = 0.55 * nh**28 if nh > 0.0 else 0.0
                ndv = nx * vx + ny * vy + nz * vz
                rim = 1.0 - (ndv if ndv > 0.0 else 0.0)
                hl = spec + 0.2 * rim * rim * rim
                attrs.append((s, hl if hl < 1.0 else 1.0))
            cps = corner_cp[ti]
            a0 = min(max((cps[0] + 1.2) * c_scale, 0.0), _NC - 1.0)
            a1 = min(max((cps[1] + 1.2) * c_scale, 0.0), _NC - 1.0)
            a2 = min(max((cps[2] + 1.2) * c_scale, 0.0), _NC - 1.0)
            s0 = min(attrs[0][0] * s_scale, _NS - 0.01)
            s1 = min(attrs[1][0] * s_scale, _NS - 0.01)
            s2 = min(attrs[2][0] * s_scale, _NS - 0.01)
            h0, h1, h2 = attrs[0][1] * w_top, attrs[1][1] * w_top, attrs[2][1] * w_top

            if abs(area) < 0.5:
                # Sub-pixel triangle: flat attributes keep interpolation inside the table range.
                zx = zy = cx_ = cy_ = sx_ = sy_ = hx_ = hy_ = 0.0
                zb0 = (z0 + z1 + z2) / 3.0
                cb0, sb0, hb0 = (a0 + a1 + a2) / 3.0, (s0 + s1 + s2) / 3.0, (h0 + h1 + h2) / 3.0
                ox, oy = x0, y0
            else:
                inv = 1.0 / area
                e1x, e1y, e2x, e2y = x1 - x0, y1 - y0, x2 - x0, y2 - y0

                def grad(v0: float, v1: float, v2: float) -> tuple[float, float]:
                    d1, d2 = v1 - v0, v2 - v0
                    return (d1 * e2y - d2 * e1y) * inv, (d2 * e1x - d1 * e2x) * inv

                zx, zy = grad(z0, z1, z2)
                cx_, cy_ = grad(a0, a1, a2)
                sx_, sy_ = grad(s0, s1, s2)
                hx_, hy_ = grad(h0, h1, h2)
                zb0, cb0, sb0, hb0 = z0, a0, s0, h0
                ox, oy = x0, y0

            # Scanline walk over vertices sorted by y; pixel centres, half-open spans.
            (xa, ya), (xb, yb), (xc, yc) = sorted(((x0, y0), (x1, y1), (x2, y2)), key=lambda p: p[1])
            if yc - ya <= 0.0:
                continue
            kac = (xc - xa) / (yc - ya)
            kab = (xb - xa) / (yb - ya) if yb > ya else 0.0
            kbc = (xc - xb) / (yc - yb) if yc > yb else 0.0
            for y in range(max(0, int(ceil(ya - 0.5))), min(h, int(ceil(yc - 0.5)))):
                py = y + 0.5
                xl = xa + (py - ya) * kac
                xr = xa + (py - ya) * kab if py < yb else xb + (py - yb) * kbc
                if xl > xr:
                    xl, xr = xr, xl
                xs = int(ceil(xl - 0.5))
                xe = int(ceil(xr - 0.5))
                if xs < 0:
                    xs = 0
                if xe > w:
                    xe = w
                if xs >= xe:
                    continue
                if xs < rmin[y]:
                    rmin[y] = xs
                if xe > rmax[y]:
                    rmax[y] = xe
                dxp = xs + 0.5 - ox
                dyp = py - oy
                z = zb0 + zx * dxp + zy * dyp
                c = cb0 + cx_ * dxp + cy_ * dyp
                s = sb0 + sx_ * dxp + sy_ * dyp
                hh = hb0 + hx_ * dxp + hy_ * dyp
                row = y * w
                for i in range(row + xs, row + xe):
                    if z < zbuf[i]:
                        zbuf[i] = z
                        cbuf[i] = int(c)
                        sbuf[i] = int(s)
                        wbuf[i] = int(hh)
                    z += zx
                    c += cx_
                    s += sx_
                    hh += hx_

        hl_scale = 0.9 / (_NW - 1)
        for y in range(h):
            if rmax[y] < 0:
                continue
            row = y * w
            for i in range(row + rmin[y], row + rmax[y]):
                if zbuf[i] == _INF:
                    continue
                v = tbl[cbuf[i] * _NS + sbuf[i]]
                k = wbuf[i]
                if k:
                    f = k * hl_scale
                    r, g, b = v >> _SR & 255, v >> _SG & 255, v >> _SB & 255
                    v = _pack(int(r + (255 - r) * f), int(g + (255 - g) * f), int(b + (255 - b) * f), 255)
                img[i] = v

    # ------------------------------------------------------------ silhouettes

    def _silhouettes(self, img: array, zbuf: array, mesh: Mesh, proj: list) -> None:
        """Geometric post-process AA: blend each pixel a silhouette edge crosses by its exact coverage.

        An edge is a silhouette when both neighbouring faces project to the same side of it (or it
        borders fewer or more than two faces); the depth check skips edges hidden behind the body.
        """
        w, h = self.width, self.height
        src = array(_U32, img)
        for p, q, opp in _mesh_data(mesh)[2]:
            pa, pb = proj[p], proj[q]
            if pa is None or pb is None:
                continue
            ax, ay, az_ = pa
            bx, by, bz = pb
            dx, dy = bx - ax, by - ay
            if len(opp) == 2:
                o1, o2 = proj[opp[0]], proj[opp[1]]
                if o1 is None or o2 is None:
                    continue
                if (dx * (o1[1] - ay) - dy * (o1[0] - ax)) * (dx * (o2[1] - ay) - dy * (o2[0] - ax)) < 0.0:
                    continue
            steep = abs(dy) > abs(dx)
            if steep:
                ax, ay, bx, by = ay, ax, by, bx
            if ax > bx:
                ax, ay, az_, bx, by, bz = bx, by, bz, ax, ay, az_
            span = bx - ax
            if span < 1e-9:
                continue
            g = (by - ay) / span
            gz = (bz - az_) / span
            major, minor = (h, w) if steep else (w, h)
            for m in range(max(int(ceil(ax - 0.5)), 0), min(int(ceil(bx - 0.5)), major)):
                cm = m + 0.5
                yl = ay + (cm - ax) * g
                cell = int(floor(yl))
                off = yl - (cell + 0.5)
                wt = 0.5 - abs(off)
                if wt < 0.02:
                    continue
                other = cell + 1 if off > 0.0 else cell - 1
                if not (0 <= cell < minor and 0 <= other < minor):
                    continue
                if steep:
                    pi, ni = m * w + cell, m * w + other
                else:
                    pi, ni = cell * w + m, other * w + m
                ze = az_ + (cm - ax) * gz
                tol = 0.04 * ze + 0.02
                if abs(zbuf[pi] - ze) > tol and abs(zbuf[ni] - ze) > tol:
                    continue
                img[pi] = _mix(src[pi], src[ni], wt)

    # ---------------------------------------------------------------- streams

    def _streams(self, img: array, zbuf: array, cam: Camera, flow: Flow, stream_lut: list[RGB]) -> None:
        """Depth-tested thin streamlines; samples kept for moving arrowheads and wake smoke."""
        w, h = self.width, self.height
        focal = cam.focal
        maxi = len(stream_lut) - 1
        n = w * h
        rcov = array("f", bytes(4 * n))
        rcol = [0] * n
        touched: list[int] = []
        lines = []
        lo_x, hi_x, lo_y, hi_y = 1.0, w - 1.0, 1.0, h - 1.0

        for li, tier in _pick_lines(flow.streamlines):
            line = flow.streamlines[li]
            proj = [cam.project((p[0], p[1], p[2])) for p in line]
            times = [0.0]
            for a in range(len(line) - 1):
                p, q = line[a], line[a + 1]
                ds = sqrt((q[0] - p[0]) ** 2 + (q[1] - p[1]) ** 2 + (q[2] - p[2]) ** 2)
                times.append(times[-1] + ds / max(p[3], 0.15))
            t_end = times[-1]
            sx: list[float] = []
            sy: list[float] = []
            st: list[float] = []
            sv: list[float] = []
            sc: list[int] = []
            sw: list[float] = []
            sa: list[float] = []
            sh: list[bool] = []
            for a in range(len(line) - 1):
                pa, pb = proj[a], proj[a + 1]
                if pa is None or pb is None:
                    continue
                dx, dy = pb[0] - pa[0], pb[1] - pa[1]
                # Liang-Barsky: only step the part of the segment that lands on screen.
                t0, t1 = 0.0, 1.0
                for p0, d, lo_b, hi_b in ((pa[0], dx, lo_x, hi_x), (pa[1], dy, lo_y, hi_y)):
                    if d == 0.0:
                        if not lo_b <= p0 < hi_b:
                            t0, t1 = 1.0, 0.0
                        continue
                    e0, e1 = (lo_b - p0) / d, (hi_b - p0) / d
                    if e0 > e1:
                        e0, e1 = e1, e0
                    t0, t1 = max(t0, e0), min(t1, e1)
                if t0 >= t1:
                    continue
                steps = int(max(abs(dx), abs(dy))) + 1
                horiz = abs(dx) >= abs(dy)
                la, lb = line[a], line[a + 1]
                ta, tb = times[a], times[a + 1]
                za, dz = pa[2], pb[2] - pa[2]
                for k in range(int(t0 * steps), min(steps, int(ceil(t1 * steps)) + 1)):
                    t = k / steps
                    fx = pa[0] + dx * t
                    fy = pa[1] + dy * t
                    if not (lo_x <= fx < hi_x and lo_y <= fy < hi_y):
                        continue
                    z = za + dz * t
                    speed = la[3] + (lb[3] - la[3]) * t
                    wake = la[4] + (lb[4] - la[4]) * t
                    ft = ta + (tb - ta) * t
                    # Lines fade in at the inlet and out at the outlet instead of ending abruptly.
                    fade = tier * min(1.0, ft * 4.0, (t_end - ft) * 1.6)
                    u = (speed - 0.2) * (1.0 / 1.2)
                    ci = 0 if u <= 0.0 else (maxi if u >= 1.0 else int(u * maxi))
                    # One-pixel line: two anti-aliased pixels across the minor axis, depth tested.
                    ix, iy = int(fx), int(fy)
                    if horiz:
                        wy = fy - iy
                        i1 = iy * w + ix
                        pair = ((i1, 1.0 - wy), (i1 + w, wy))
                    else:
                        wx = fx - ix
                        i1 = iy * w + ix
                        pair = ((i1, 1.0 - wx), (i1 + 1, wx))
                    vis = 0.0
                    for i, wgt in pair:
                        if wgt <= 0.02:
                            continue
                        zb = zbuf[i]
                        if zb == _INF:
                            att = fade
                        elif z < zb - 0.01:
                            att = _FRONT * fade
                        else:
                            continue
                        if att > vis:
                            vis = att
                        e = wgt * att
                        if e > rcov[i]:
                            if not rcov[i]:
                                touched.append(i)
                            rcov[i] = e
                            rcol[i] = ci
                    if k % 3:
                        continue
                    sx.append(fx)
                    sy.append(fy)
                    st.append(ft)
                    sv.append(vis)
                    sc.append(ci)
                    sw.append(wake)
                    sa.append(wake * _JITTER * focal / z if wake > 0.05 else 0.0)
                    sh.append(True)
            if len(st) > 8:
                lines.append(_TracerPath(li, sx, sy, st, sv, sc, sw, sa, sh, w))

        inv255 = 1.0 / 255.0
        for i in touched:
            r, g, b = stream_lut[rcol[i]]
            a = rcov[i] * _LINE_ALPHA
            d = img[i]
            da = (d >> _SA & 255) * inv255
            oa = a + da * (1.0 - a)
            k = a / oa
            dr, dg, db = d >> _SR & 255, d >> _SG & 255, d >> _SB & 255
            img[i] = ((int(dr + (r - dr) * k + 0.5) << _SR) | (int(dg + (g - dg) * k + 0.5) << _SG)
                      | (int(db + (b - db) * k + 0.5) << _SB) | (int(oa * 255.0 + 0.5) << _SA))
        self._paths = lines

    # ---------------------------------------------------------------- overlay

    @staticmethod
    def _overlay_table(stream_lut: list[RGB]) -> list[int]:
        """Packed RGBA for (stream color * 4 + tone) * _ALPHA_LEVELS + alpha level.

        Tones: 0 packet tail, 1 packet body, 2 packet head, 3 wake smoke.
        """
        out = []
        for c in stream_lut:
            for tone in (_lerp(c, _WHITE, 0.3), _lerp(c, _WHITE, 0.55), _lerp(c, _WHITE, 0.88), _lerp(c, _SMOKE, 0.6)):
                r, g, b = int(tone[0]), int(tone[1]), int(tone[2])
                for k in range(_ALPHA_LEVELS):
                    out.append(_pack(r, g, b, int(k / (_ALPHA_LEVELS - 1) * 255 + 0.5)))
        return out

    def overlay(self, t: float) -> bytearray:
        """Transparent RGBA of the moving arrowheads and wake smoke at time `t` (seconds)."""
        w, h = self._ovw, self._ovh
        ov = self._ov32
        for i in self._touched:
            ov[i] = 0
        touched: list[int] = []
        add = touched.append
        stamps = self._stamps
        margin = self._stamp_margin
        hi_x, hi_y = w - margin, h - margin
        k = w / 600.0
        speed = _ARROW_SPEED * k
        spacing = max(12.0, _ARROW_SPACING * k)
        for path in self._paths:
            cum, bins = path.cum, path.bins
            hx, hy, vis, ci = path.ovx, path.ovy, path.vis, path.ci
            total = path.length
            pos = (t * speed + path.phase) % spacing
            while pos < total:
                s = bisect_left(cum, pos)
                if s >= len(cum):
                    break
                v = vis[s]
                if v:
                    ix, iy = hx[s], hy[s]
                    if margin <= ix < hi_x and margin <= iy < hi_y:
                        centre = iy * w + ix
                        ci_s = ci[s]
                        stamp = stamps[bins[s]][0 if v < 0.35 else (1 if v < 0.6 else (2 if v < 0.85 else 3))]
                        for off, cols in stamp:
                            q = centre + off
                            if not ov[q]:
                                add(q)
                            ov[q] = cols[ci_s]
                pos += spacing
            if path.puffs:
                self._puffs(path, t, ov, add)

        self._touched = touched
        return self._ov

    def _puffs(self, path: _TracerPath, t: float, ov, add) -> None:
        """Soft smoke puffs that drift down the wake, swelling and fading as they go."""
        w, h = self._ovw, self._ovh
        table = self._ov_table
        st = path.t
        start, stop = path.puffs
        t0, t1 = st[start], st[stop - 1]
        life = max(t1 - t0, 1e-6)
        clock = t * _RATE * 0.8 + path.phase
        pos = t0 + (clock % _PUFF_PERIOD)
        sin, cos = math.sin, math.cos
        while pos < t1:
            s = bisect_left(st, pos, start, stop)
            if s >= stop:
                break
            age = (pos - t0) / life
            vis = path.vis[s]
            if vis:
                amp = path.amp[s] * (1.6 / _OVERLAY_SCALE)
                k = int(pos * 7.0)
                cx = path.ovx[s] + amp * sin(t * 2.3 + k)
                cy = path.ovy[s] + amp * cos(t * 1.9 + k * 1.3)
                radius = path.r0 + path.r1 * age
                ri = max(1, min(int(radius), len(_STAMPS) - 1))
                strength = 0.45 * path.wake[s] * (1.0 - age) * vis
                ix, iy = int(cx), int(cy)
                if strength > 0.01 and ri <= ix < w - ri and ri <= iy < h - ri:
                    centre = iy * w + ix
                    base = (path.ci[s] * 4 + 3) * _ALPHA_LEVELS
                    for dx, dy, wt in _STAMPS[ri]:
                        q = centre + dy * w + dx
                        if not ov[q]:
                            add(q)
                        ov[q] = table[base + int(wt * strength * 63.0 + 0.5)]
            pos += _PUFF_PERIOD


def _stamps(max_radius: int) -> list[list[tuple[int, int, float]]]:
    out = []
    for r in range(max_radius + 1):
        rr = max(r, 1) + 0.5
        pts = []
        for dy in range(-r, r + 1):
            for dx in range(-r, r + 1):
                d = (dx * dx + dy * dy) / (rr * rr)
                if d < 1.0:
                    pts.append((dx, dy, (1.0 - d) ** 2))
        out.append(pts)
    return out


_STAMPS = _stamps(6)
_STAMP_CACHE: dict[tuple[int, int], tuple[list[list[tuple[int, float]]], int]] = {}


def _arrow_stamps(scale: float, width: int) -> tuple[list[list[tuple[int, float]]], int]:
    """Chevron arrowheads for every screen direction, as (flat offset, weight) from the tip."""
    length = max(2.5, _ARROW_LEN * scale)
    key = (int(length * 16.0), width)
    cached = _STAMP_CACHE.get(key)
    if cached is not None:
        return cached
    out: list[list[tuple[int, float]]] = []
    steps = max(3, int(length * 2.5))
    for b in range(_ARROW_BINS):
        ang = b * 2.0 * math.pi / _ARROW_BINS
        acc: dict[tuple[int, int], float] = {}
        for side in (-1.0, 1.0):
            bx = -math.cos(ang + side * _ARROW_ANGLE)
            by = -math.sin(ang + side * _ARROW_ANGLE)
            for i in range(steps + 1):
                t = length * i / steps
                x = bx * t
                y = by * t
                x0, y0 = floor(x), floor(y)
                fx, fy = x - x0, y - y0
                for ox, wx in ((0, 1.0 - fx), (1, fx)):
                    for oy, wy in ((0, 1.0 - fy), (1, fy)):
                        w = wx * wy * (2.2 / max(1.0, length))
                        if w > 0.02:
                            k = (int(x0) + ox, int(y0) + oy)
                            acc[k] = acc.get(k, 0.0) + w
        out.append([(dy * width + dx, 1.0 if v > 1.0 else v) for (dx, dy), v in acc.items()])
    result = (out, int(length) + 1)
    _STAMP_CACHE.clear()
    _STAMP_CACHE[key] = result
    return result


def _arrow_pixels(stamps, table: list[int], ncolors: int):
    """Per direction and fade level, each stamp pixel as (offset, packed RGBA per color).

    Then a frame just looks up one integer per pixel instead of blending.
    """
    out = []
    for stamp in stamps:
        levels = []
        for lv in (0.25, 0.5, 0.75, 1.0):
            entries = []
            for off, wt in stamp:
                a = int(wt * lv * 63.0 + 0.5)
                entries.append((off, tuple(table[(c * 4 + 1) * _ALPHA_LEVELS + a] for c in range(ncolors))))
            levels.append(entries)
        out.append(levels)
    return out


def _pick_lines(lines: list) -> list[tuple[int, float]]:
    """(index, opacity) of the tubes to draw.

    The most disturbed streamlines draw at full strength; a sparse few undisturbed ones draw faintly
    for context. Seed spacing keeps tubes from crowding each other.
    """
    scored = []
    for li, line in enumerate(lines):
        if len(line) < 4:
            continue
        dev = max(abs(p[3] - 1.0) for p in line)
        wake = max(p[4] for p in line)
        scored.append((dev + 1.5 * wake, li, line[0][1], line[0][2]))
    scored.sort(reverse=True)
    chosen: list[tuple[int, float, float, float]] = []
    counts = {True: 0, False: 0}
    for score, li, y, z in scored:
        key = score >= _FOCUS_SCORE
        if counts[key] == (_MAX_TUBES if key else _MAX_CONTEXT):
            continue
        gap = _SEED_GAP if key else _CONTEXT_GAP
        if all((y - cy) ** 2 + (z - cz) ** 2 >= gap * gap for _, cy, cz, _ in chosen):
            chosen.append((li, y, z, 1.0 if key else _CONTEXT_ALPHA))
            counts[key] += 1
    return sorted((li, tier) for li, _, _, tier in chosen)


class _TracerPath:
    """Screen samples along one streamline, about one pixel apart, with overlay-space lookups."""

    __slots__ = ("li", "x", "y", "t", "vis", "ci", "wake", "amp", "horiz", "ovx", "ovy", "bins", "cum",
                 "length", "phase", "puffs", "r0", "r1")

    def __init__(self, li, xs, ys, ts, vis, ci, wake, amp, horiz, width) -> None:
        self.li = li
        self.x, self.y, self.t, self.vis, self.ci = xs, ys, ts, vis, ci
        self.wake, self.amp, self.horiz = wake, amp, horiz
        self.phase = hash2d(li, 7, 3) * _ARROW_SPACING
        inv = 1.0 / _OVERLAY_SCALE
        self.ovx = [int(x * inv) for x in xs]
        self.ovy = [int(y * inv) for y in ys]
        n = len(xs)
        ang = 2.0 * math.pi / _ARROW_BINS
        bins: list[int] = []
        cum = [0.0]
        for i in range(n):
            a = i - 2 if i > 1 else 0
            b = i + 2 if i < n - 2 else n - 1
            dx, dy = xs[b] - xs[a], ys[b] - ys[a]
            if dx == 0.0 and dy == 0.0:
                bins.append(bins[-1] if bins else 0)
            else:
                bins.append(int(round(math.atan2(dy, dx) / ang)) % _ARROW_BINS)
            if i:
                cum.append(cum[-1] + math.hypot(xs[i] - xs[i - 1], ys[i] - ys[i - 1]))
        self.bins = bins
        self.cum = cum
        self.length = cum[-1]
        wake_at = [i for i, k in enumerate(wake) if k > 0.15]
        self.puffs = (wake_at[0], wake_at[-1] + 1) if len(wake_at) > 12 else None
        scale = width / (1200.0 * _OVERLAY_SCALE)
        self.r0, self.r1 = max(1.2, 1.5 * scale), 6.0 * scale
