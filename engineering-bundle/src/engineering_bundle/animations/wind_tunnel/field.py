"""View-independent flow field: voxel occupancy, velocity, streamlines, surface Cp and Cd.

The model is a heuristic, not a solver: surface-normal deflection plus a shadow
wake shaped to read like CFD output. Cp and Cd are illustrative only.
"""

from __future__ import annotations

import math
from dataclasses import dataclass
from typing import TYPE_CHECKING

from engineering_bundle.engine import hash2d, smoothstep, value_noise2d

if TYPE_CHECKING:
    from .mesh import Mesh

X0, X1 = -1.1, 2.3
Y0, Y1 = 0.0, 1.3
Z0, Z1 = -0.9, 0.9
H = 0.05
NX = round((X1 - X0) / H)
NY = round((Y1 - Y0) / H)
NZ = round((Z1 - Z0) / H)
NYZ = NY * NZ
N = NX * NYZ

_INV_H = 1.0 / H
_DIST_CAP = 12
_STEP = 0.04
_MAX_STEPS = 300
_SEEDS_Y, _SEEDS_Z = 9, 13
_LIGHT = (-0.5, 0.8, 0.35)
_LL = math.sqrt(sum(c * c for c in _LIGHT))
LIGHT = (_LIGHT[0] / _LL, _LIGHT[1] / _LL, _LIGHT[2] / _LL)
_CP_FLANK = 1.0 - 2.25 * (1.0 - 0.17**2)
_CP_BASE = -0.4
# Skin friction, so streamlined bodies whose pressure terms cancel (d'Alembert) still read a small positive Cd.
_CF = 0.004

Point = tuple[float, float, float, float, float]


@dataclass
class Flow:
    solid: bytearray
    streamlines: list[list[Point]]
    corner_cp: list[tuple[float, float, float]]
    corner_lum: list[tuple[float, float, float]]
    cd: float
    a_ref: float


def _voxel(x: float, y: float, z: float) -> int:
    """Flat index of the voxel containing the point, or -1 outside the domain."""
    if x < X0 or y < Y0 or z < Z0:
        return -1
    i = int((x - X0) * _INV_H)
    j = int((y - Y0) * _INV_H)
    k = int((z - Z0) * _INV_H)
    if i >= NX or j >= NY or k >= NZ:
        return -1
    return (i * NY + j) * NZ + k


def _surface_voxels(mesh: Mesh) -> bytearray:
    surf = bytearray(N)
    verts = mesh.verts
    lim = 0.5 * H
    for a, b, c in mesh.tris:
        x0, y0, z0 = verts[a]
        x1, y1, z1 = verts[b]
        x2, y2, z2 = verts[c]
        ax, ay, az = x1 - x0, y1 - y0, z1 - z0
        bx, by, bz = x2 - x0, y2 - y0, z2 - z0
        cx, cy, cz = x2 - x1, y2 - y1, z2 - z1
        longest = math.sqrt(max(ax * ax + ay * ay + az * az, bx * bx + by * by + bz * bz, cx * cx + cy * cy + cz * cz))
        n = max(1, math.ceil(longest / lim))
        inv = 1.0 / n
        ax, ay, az = ax * inv, ay * inv, az * inv
        bx, by, bz = bx * inv, by * inv, bz * inv
        for s in range(n + 1):
            px, py, pz = x0 + ax * s, y0 + ay * s, z0 + az * s
            for t in range(n + 1 - s):
                idx = _voxel(px + bx * t, py + by * t, pz + bz * t)
                if idx >= 0:
                    surf[idx] = 1
    return surf


# Padded grid: one wall layer around the domain so BFS neighbours never need bounds checks.
_PY, _PZ = NY + 2, NZ + 2
_PYZ = _PY * _PZ
_P = (NX + 2) * _PYZ


def _rows():
    """(unpadded row start, padded row start) for every (i, j) row of NZ voxels."""
    for i in range(NX):
        for j in range(NY):
            yield (i * NY + j) * NZ, ((i + 1) * _PY + j + 1) * _PZ + 1


_ROWS = tuple(_rows())


def _boundary_padded() -> list[int]:
    out = []
    for i in range(NX):
        for j in range(NY):
            edge_ij = i in (0, NX - 1) or j in (0, NY - 1)
            base = ((i + 1) * _PY + j + 1) * _PZ + 1
            if edge_ij:
                out.extend(range(base, base + NZ))
            else:
                out.append(base)
                out.append(base + NZ - 1)
    return out


_BOUNDARY = tuple(_boundary_padded())
_NEIGH = (1, -1, _PZ, -_PZ, _PYZ, -_PYZ)


def _solid_from_surface(surf: bytearray) -> bytearray:
    """Solid = every voxel the exterior flood fill cannot reach (0 free, 1 wall, 2 exterior)."""
    state = bytearray(b"\x01") * _P
    for u, p in _ROWS:
        state[p : p + NZ] = surf[u : u + NZ]
    stack = [p for p in _BOUNDARY if not state[p]]
    for p in stack:
        state[p] = 2
    pop, push = stack.pop, stack.append
    while stack:
        p = pop()
        for d in _NEIGH:
            q = p + d
            if not state[q]:
                state[q] = 2
                push(q)
    to_solid = bytes((1, 1, 0) + (0,) * 253)
    solid = bytearray(N)
    for u, p in _ROWS:
        solid[u : u + NZ] = state[p : p + NZ].translate(to_solid)
    return solid


def _distance(solid: bytearray) -> list[float]:
    """6-neighbour BFS distance from the solid in voxels, capped at _DIST_CAP."""
    far, wall = 255, 254
    state = bytearray([wall]) * _P
    frontier = []
    for u, p in _ROWS:
        row = solid[u : u + NZ]
        state[p : p + NZ] = row.translate(bytes((far, 0) + (0,) * 254))
        if 1 in row:
            frontier.extend(p + k for k in range(NZ) if row[k])
    for level in range(1, _DIST_CAP):
        nxt = []
        push = nxt.append
        for p in frontier:
            for d in _NEIGH:
                q = p + d
                if state[q] == far:
                    state[q] = level
                    push(q)
        if not nxt:
            break
        frontier = nxt
    cap = bytes(range(254)) + bytes((_DIST_CAP, _DIST_CAP))
    out = bytearray(N)
    for u, p in _ROWS:
        out[u : u + NZ] = state[p : p + NZ].translate(cap)
    return [float(v) for v in out]


def _shifted(a: list[float], stride: int, period: int) -> tuple[list[float], list[float]]:
    """Neighbour arrays a[idx+stride] and a[idx-stride] along one axis, clamped at the edges."""
    plus: list[float] = []
    minus: list[float] = []
    for s in range(0, len(a), period):
        blk = a[s : s + period]
        plus += blk[stride:]
        plus += blk[-stride:]
        minus += blk[:stride]
        minus += blk[:-stride]
    return plus, minus


_AXES = ((NYZ, N), (NZ, NYZ), (1, NZ))


def _blur3(a: list[float]) -> list[float]:
    for stride, period in _AXES:
        plus, minus = _shifted(a, stride, period)
        a = [(m + c + p) / 3.0 for m, c, p in zip(minus, a, plus)]
    return a


def _normals(dist: list[float]) -> tuple[list[float], list[float], list[float]]:
    grads = []
    for stride, period in _AXES:
        plus, minus = _shifted(dist, stride, period)
        grads.append([p - m for p, m in zip(plus, minus)])
    nx: list[float] = []
    ny: list[float] = []
    nz: list[float] = []
    for gx, gy, gz in zip(*grads):
        l2 = gx * gx + gy * gy + gz * gz
        if l2 < 1e-12:
            nx.append(0.0)
            ny.append(0.0)
            nz.append(0.0)
        else:
            inv = 1.0 / math.sqrt(l2)
            nx.append(gx * inv)
            ny.append(gy * inv)
            nz.append(gz * inv)
    return nx, ny, nz


def _box3x3(a: list[float]) -> list[float]:
    out = [0.0] * NYZ
    for j in range(NY):
        for k in range(NZ):
            s = 0.0
            for jj in range(max(0, j - 1), min(NY, j + 2)):
                row = jj * NZ
                for kk in range(max(0, k - 1), min(NZ, k + 2)):
                    s += a[row + kk]
            out[j * NZ + k] = s / 9.0
    return out


def _wake(solid: bytearray) -> tuple[list[float], int]:
    """Wake strength per voxel and the count of shadowed (j, k) columns."""
    first = [-1] * NYZ
    last = [-1] * NYZ
    for i in range(NX):
        base = i * NYZ
        if 1 not in solid[base : base + NYZ]:
            continue
        for jk in range(NYZ):
            if solid[base + jk]:
                if first[jk] < 0:
                    first[jk] = i
                last[jk] = i
    shadow = [1.0 if f >= 0 else 0.0 for f in first]
    shadowed = sum(1 for f in first if f >= 0)
    sb = _box3x3(_box3x3(shadow))
    # Two blurs spread the shadow two columns, so borrow first/last from neighbours twice.
    for _ in range(2):
        nf, nl = first[:], last[:]
        for j in range(NY):
            for k in range(NZ):
                jk = j * NZ + k
                if first[jk] >= 0:
                    continue
                for jj in range(max(0, j - 1), min(NY, j + 2)):
                    for kk in range(max(0, k - 1), min(NZ, k + 2)):
                        f = first[jj * NZ + kk]
                        if f >= 0:
                            if nf[jk] < 0 or f < nf[jk]:
                                nf[jk] = f
                            nl[jk] = max(nl[jk], last[jj * NZ + kk])
        first, last = nf, nl
    wake = [0.0] * N
    for jk in range(NYZ):
        s = sb[jk]
        if s <= 0.0 or first[jk] < 0:
            continue
        xl = X0 + (last[jk] + 0.5) * H
        for i in range(first[jk] + 1, NX):
            x = X0 + (i + 0.5) * H
            wake[i * NYZ + jk] = s * math.exp(-max(0.0, x - xl) / 1.4)
    return wake, shadowed


def _velocity(solid: bytearray, dist: list[float], normals, wake: list[float]):
    nx_, ny_, nz_ = normals
    vx = [0.0] * N
    vy = [0.0] * N
    vz = [0.0] * N
    sp = [0.0] * N
    exp = math.exp
    noise_y = [value_noise2d((X0 + (i + 0.5) * H) * 3.1, (Z0 + (k + 0.5) * H) * 3.1, 11) - 0.5 for i in range(NX) for k in range(NZ)]
    noise_z = [value_noise2d((X0 + (i + 0.5) * H) * 3.1, (Y0 + (j + 0.5) * H) * 3.1, 23) - 0.5 for i in range(NX) for j in range(NY)]
    far = _DIST_CAP - 1e-6
    for idx in range(N):
        if solid[idx]:
            continue
        w_ = wake[idx]
        dd = dist[idx]
        if dd >= far and w_ == 0.0:
            vx[idx] = 1.0
            sp[idx] = 1.0
            continue
        n0, n1, n2 = nx_[idx], ny_[idx], nz_[idx]
        w = exp(-dd * H / 0.12)
        un = n0
        f = w * un if un < 0.0 else 0.5 * w * un
        a = 1.0 - f * n0
        b = -f * n1
        c = -f * n2
        g = 1.0 + 0.55 * w * (1.0 - un * un)
        a *= g
        b *= g
        c *= g
        if w_ > 0.0:
            i, jk = divmod(idx, NYZ)
            j, k = divmod(jk, NZ)
            a *= 1.0 - 0.8 * w_
            b += w_ * 0.7 * noise_y[i * NZ + k]
            c += w_ * 0.7 * noise_z[i * NY + j]
        vx[idx] = a
        vy[idx] = b
        vz[idx] = c
        sp[idx] = math.sqrt(a * a + b * b + c * c)
    return vx, vy, vz, sp


def _sampler(fields):
    """Trilinear sampler over voxel-centred flat fields, clamped to the domain."""
    f0, f1, f2, f3, f4 = fields
    hi_x, hi_y, hi_z = NX - 1.0, NY - 1.0, NZ - 1.0

    def sample(x: float, y: float, z: float) -> Point:
        fx = min(max((x - X0) * _INV_H - 0.5, 0.0), hi_x)
        fy = min(max((y - Y0) * _INV_H - 0.5, 0.0), hi_y)
        fz = min(max((z - Z0) * _INV_H - 0.5, 0.0), hi_z)
        i = min(int(fx), NX - 2)
        j = min(int(fy), NY - 2)
        k = min(int(fz), NZ - 2)
        tx, ty, tz = fx - i, fy - j, fz - k
        sx, sy, sz = 1.0 - tx, 1.0 - ty, 1.0 - tz
        b0 = (i * NY + j) * NZ + k
        b1 = b0 + NZ
        b2 = b0 + NYZ
        b3 = b2 + NZ
        w0, w1 = sx * sy * sz, sx * sy * tz
        w2, w3 = sx * ty * sz, sx * ty * tz
        w4, w5 = tx * sy * sz, tx * sy * tz
        w6, w7 = tx * ty * sz, tx * ty * tz
        out = []
        for f in (f0, f1, f2, f3, f4):
            out.append(
                f[b0] * w0 + f[b0 + 1] * w1 + f[b1] * w2 + f[b1 + 1] * w3
                + f[b2] * w4 + f[b2 + 1] * w5 + f[b3] * w6 + f[b3 + 1] * w7
            )
        return out[0], out[1], out[2], out[3], out[4]

    return sample


def _streamlines(sample, solid: bytearray, normals) -> list[list[Point]]:
    nx_, ny_, nz_ = normals
    sy = (1.15 - 0.03) / (_SEEDS_Y - 1)
    sz = 1.5 / (_SEEDS_Z - 1)
    half = 0.5 * _STEP
    lines = []
    for a in range(_SEEDS_Y):
        for b in range(_SEEDS_Z):
            x = X0 + 0.05
            y = 0.03 + a * sy + (hash2d(a, b, 5) - 0.5) * sy * 0.6
            z = -0.75 + b * sz + (hash2d(a, b, 6) - 0.5) * sz * 0.6
            pts: list[Point] = []
            for _ in range(_MAX_STEPS + 1):
                vx, vy, vz, spd, w = sample(x, y, z)
                pts.append((x, y, z, spd, w))
                if spd < 0.05 or x >= X1 - 0.05:
                    break
                l = math.sqrt(vx * vx + vy * vy + vz * vz)
                if l < 1e-9:
                    break
                l = half / l
                mx, my, mz = x + vx * l, y + vy * l, z + vz * l
                vx, vy, vz, _, _ = sample(mx, my, mz)
                l = math.sqrt(vx * vx + vy * vy + vz * vz)
                if l < 1e-9:
                    break
                l = _STEP / l
                x, y, z = x + vx * l, max(0.01, y + vy * l), z + vz * l
                stuck = True
                for push in range(4):
                    idx = _voxel(x, y, z)
                    if idx < 0 or not solid[idx]:
                        stuck = False
                        break
                    if push == 3:
                        break
                    x += nx_[idx] * H
                    y = max(0.01, y + ny_[idx] * H)
                    z += nz_[idx] * H
                if stuck or y > Y1 or z < Z0 or z > Z1:
                    break
            if len(pts) >= 2:
                lines.append(pts)
    return lines


def _surface(mesh: Mesh, solid: bytearray, wake_at) -> tuple[
    list[tuple[float, float, float]], list[tuple[float, float, float]], float
]:
    """Per-corner pressure and luminance, plus the integrated drag force."""
    verts = mesh.verts
    tris = mesh.tris
    nt = len(tris)
    probe = 1.5 * H

    def solid_at(x: float, y: float, z: float) -> bool:
        idx = _voxel(x, y, z)
        return idx >= 0 and solid[idx] == 1

    raw: list[tuple[float, float, float]] = []
    unit: list[tuple[float, float, float]] = []
    area: list[float] = []
    cent: list[tuple[float, float, float]] = []
    side: list[int] = []  # +1 winding faces out, -1 faces in, 0 undecided, 2 buried inside other solid
    vote = 0.0
    for a, b, c in tris:
        x0, y0, z0 = verts[a]
        x1, y1, z1 = verts[b]
        x2, y2, z2 = verts[c]
        ux, uy, uz = x1 - x0, y1 - y0, z1 - z0
        vx, vy, vz = x2 - x0, y2 - y0, z2 - z0
        cx = uy * vz - uz * vy
        cy = uz * vx - ux * vz
        cz = ux * vy - uy * vx
        l = math.sqrt(cx * cx + cy * cy + cz * cz)
        px, py, pz = (x0 + x1 + x2) / 3.0, (y0 + y1 + y2) / 3.0, (z0 + z1 + z2) / 3.0
        raw.append((cx, cy, cz))
        area.append(0.5 * l)
        cent.append((px, py, pz))
        if l < 1e-15:
            unit.append((0.0, 0.0, 0.0))
            side.append(0)
            continue
        nx, ny, nz = cx / l, cy / l, cz / l
        unit.append((nx, ny, nz))
        fwd = solid_at(px + nx * probe, py + ny * probe, pz + nz * probe)
        back = solid_at(px - nx * probe, py - ny * probe, pz - nz * probe)
        if fwd and back:
            side.append(2)
        elif fwd:
            side.append(-1)
            vote -= l
        elif back:
            side.append(1)
            vote += l
        else:
            side.append(0)
    # Faces the voxel probe cannot decide (thin parts) follow the mesh's majority winding; with no
    # evidence at all (an open sheet) they face upstream, so a plate reads as stagnation, not wake.
    for t in range(nt):
        s = side[t]
        if s in (0, 2):
            flip = vote < 0.0 or (vote == 0.0 and unit[t][0] > 0.0)
        else:
            flip = s == -1
        if flip:
            cx, cy, cz = raw[t]
            raw[t] = (-cx, -cy, -cz)
            nx, ny, nz = unit[t]
            unit[t] = (-nx, -ny, -nz)

    cps = []
    force = 0.0
    shadow = 2.0 * H
    for t in range(nt):
        nx, ny, nz = unit[t]
        c = -nx
        if c >= -0.17:
            cp = 1.0 - 2.25 * (1.0 - c * c)
        else:
            cp = _CP_FLANK + (_CP_BASE - _CP_FLANK) * smoothstep(0.17, 0.5, -c)
        px, py, pz = cent[t]
        w = wake_at(px + nx * shadow, py + ny * shadow, pz + nz * shadow)
        cp += (_CP_BASE - cp) * 0.85 * w
        cps.append(cp)
        if side[t] != 2:
            force += area[t] * (_CF * (1.0 - nx * nx) - cp * nx)

    vfaces: list[list[int]] = [[] for _ in verts]
    for t, tri in enumerate(tris):
        for v in tri:
            vfaces[v].append(t)

    lx, ly, lz = LIGHT
    corner_cp = []
    corner_lum = []
    for t, tri in enumerate(tris):
        ux, uy, uz = unit[t]
        pressures = []
        lums = []
        for v in tri:
            sx = sy = sz = pc = weight = 0.0
            for f in vfaces[v]:
                fx, fy, fz = unit[f]
                if fx * ux + fy * uy + fz * uz >= 0.5:
                    rx, ry, rz = raw[f]
                    sx += rx
                    sy += ry
                    sz += rz
                    weight += area[f]
                    pc += cps[f] * area[f]
            l = math.sqrt(sx * sx + sy * sy + sz * sz)
            d = (sx * lx + sy * ly + sz * lz) / l if l > 1e-15 else 0.0
            pressures.append(pc / weight if weight else cps[t])
            lums.append(0.45 + 0.55 * max(0.0, d))
        corner_cp.append((pressures[0], pressures[1], pressures[2]))
        corner_lum.append((lums[0], lums[1], lums[2]))
    return corner_cp, corner_lum, force


def build_flow(mesh: Mesh) -> Flow:
    solid = _solid_from_surface(_surface_voxels(mesh))
    dist = _blur3(_distance(solid))
    normals = _normals(dist)
    wake, shadowed = _wake(solid)
    vx, vy, vz, sp = _velocity(solid, dist, normals, wake)
    sample = _sampler((vx, vy, vz, sp, wake))
    streamlines = _streamlines(sample, solid, normals)

    def wake_at(x: float, y: float, z: float) -> float:
        return sample(x, y, z)[4]

    corner_cp, corner_lum, force = _surface(mesh, solid, wake_at)
    a_ref = shadowed * H * H
    cd = force / a_ref if a_ref > 0.0 else 0.0
    return Flow(solid, streamlines, corner_cp, corner_lum, cd, a_ref)
