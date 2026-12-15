"""Camera, z-buffer rasterizer, streamline overlay and cell compositors for the wind tunnel.

A `View` is built once per (flow, terminal size, camera, render mode). Building does all
heavy work (projection, body raster, silhouette, floor grid, streamline projection and base
cells). `View.write` only copies the cached base rows and recomposes the cells touched by
the animated streamline packets.
"""

from __future__ import annotations

import math
from bisect import bisect_left
from math import ceil, floor
from typing import TYPE_CHECKING

from ...engine import (
    BRAILLE_BIT,
    BRAILLE_LUT,
    EMPTY_CELL,
    Cell,
    Color,
    clamp,
    hash2d,
    lerp_rgb,
    scale_rgb,
)
from .camera import Camera
from .field import X0, X1

if TYPE_CHECKING:
    from ...engine import DiffSurface
    from .field import Flow
    from .mesh import Mesh

_INF = float("inf")

_PACKET = 10
_BRIGHT_FROM = 8
_SOLID_BODY_DOTS = 3
_WHITE = (255, 255, 255)

# Moving arrowheads along the streamlines, in pixel units per 180 columns.
_ARROW_SPACING = 26.0
_ARROW_SPEED = 20.0
_ARROW_LEN = 3.2
_ARROW_ANGLE = 0.62
_ARROW_BINS = 16

_Line = tuple[
    list[int], list[int], list[list[tuple[int, int, int]]], list[int], list[int], list[float], list[float], float,
    list[float], list[int],
]
_STAMP_CACHE: dict[int, list[list[tuple[int, int]]]] = {}


def _arrow_stamps(length: float) -> list[list[tuple[int, int]]]:
    """Chevron arrowheads for every screen direction, as pixel offsets around the tip."""
    length = max(2.0, length)
    key = int(length * 16.0)
    cached = _STAMP_CACHE.get(key)
    if cached is not None:
        return cached
    out: list[list[tuple[int, int]]] = []
    steps = max(3, int(length * 2.5))
    for b in range(_ARROW_BINS):
        ang = b * 2.0 * math.pi / _ARROW_BINS
        hits: dict[tuple[int, int], float] = {}
        for side in (-1.0, 1.0):
            bx = -math.cos(ang + side * _ARROW_ANGLE)
            by = -math.sin(ang + side * _ARROW_ANGLE)
            for i in range(steps + 1):
                t = length * i / steps
                x, y = bx * t, by * t
                x0, y0 = floor(x), floor(y)
                fx, fy = x - x0, y - y0
                for ox, wx in ((0, 1.0 - fx), (1, fx)):
                    for oy, wy in ((0, 1.0 - fy), (1, fy)):
                        w = wx * wy * (2.2 / max(1.0, length))
                        if w > 0.02:
                            k = (int(x0) + ox, int(y0) + oy)
                            hits[k] = hits.get(k, 0.0) + w
        out.append([(dx, dy) for (dx, dy), w in hits.items() if w > 0.3])
    _STAMP_CACHE.clear()
    _STAMP_CACHE[key] = out
    return out


def _hb_cell(top: Color, bot: Color) -> Cell:
    if top is None:
        return EMPTY_CELL if bot is None else ("▄", bot, None, 0)
    if bot is None:
        return ("▀", top, None, 0)
    if top == bot:
        return ("█", top, None, 0)
    return ("▄", bot, top, 0)


class View:
    """Rendered wind-tunnel frame source for one camera and render mode."""

    def __init__(
        self,
        mesh: Mesh,
        flow: Flow,
        cols: int,
        rows: int,
        az: float,
        el: float,
        zoom: float,
        mode: str,
        surface_lut: list[tuple[int, int, int]],
        stream_lut: list[tuple[int, int, int]],
        frame: tuple[int, int, int],
    ) -> None:
        self.cols = cols
        self.braille = mode == "braille"
        self.area_rows = rows - 2
        sx, sy = (2, 4) if self.braille else (1, 2)
        self.W = cols * sx
        self.H = self.area_rows * sy
        self.amp = sx
        self._ov_bits: list[int] = []
        self._ov_keys: list[int] = []
        self._hot: set[int] = set()

        W, H = self.W, self.H
        self.kind = bytearray(W * H)
        self.zbuf: list[float] = [_INF] * (W * H)
        self.col: list[Color] = [None] * (W * H)

        self._project = Camera(W, H, az, el, zoom).project
        self._stamps = _arrow_stamps(_ARROW_LEN * cols / 180.0)
        self._build_body(mesh, flow, surface_lut)
        self._silhouette()
        self._build_floor(frame)
        self._build_packet_table(stream_lut)
        self._build_cell_tables()
        self._build_streams(flow, stream_lut)
        self._build_base_cells()

    # -------------------------------------------------------------------- body

    def _build_body(self, mesh: Mesh, flow: Flow, lut: list[tuple[int, int, int]]) -> None:
        W, H = self.W, self.H
        zbuf, kind, col = self.zbuf, self.kind, self.col
        maxi = len(lut) - 1
        cp_scale = maxi / 2.2
        proj = [self._project(v) for v in mesh.verts]
        corner_cp = flow.corner_cp
        corner_lum = flow.corner_lum
        eps = 1e-7

        for ti, (ia, ib, ic) in enumerate(mesh.tris):
            pa, pb, pc = proj[ia], proj[ib], proj[ic]
            if pa is None or pb is None or pc is None:
                continue
            x0, y0, z0 = pa
            x1, y1, z1 = pb
            x2, y2, z2 = pc
            ymin = min(y0, y1, y2)
            ymax = max(y0, y1, y2)
            ry0 = max(0, int(ceil(ymin - 0.5)))
            ry1 = min(H - 1, int(floor(ymax - 0.5)))
            if ry0 > ry1 or max(x0, x1, x2) < 0.0 or min(x0, x1, x2) > W:
                continue
            area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0)
            if -1e-12 < area < 1e-12:
                continue
            inv = 1.0 / area
            a1 = (y2 - y0) * inv
            b1 = -(x2 - x0) * inv
            c1 = (y0 * (x2 - x0) - x0 * (y2 - y0)) * inv
            a2 = -(y1 - y0) * inv
            b2 = (x1 - x0) * inv
            c2 = (x0 * (y1 - y0) - y0 * (x1 - x0)) * inv
            a0 = -(a1 + a2)
            b0 = -(b1 + b2)
            c0 = 1.0 - c1 - c2

            cps = corner_cp[ti]
            lums = corner_lum[ti]
            # attribute planes: v = pa*px + pb*py + pc
            za = a0 * z0 + a1 * z1 + a2 * z2
            zb_ = b0 * z0 + b1 * z1 + b2 * z2
            zc_ = c0 * z0 + c1 * z1 + c2 * z2
            k0, k1, k2 = (cps[0] + 1.2) * cp_scale, (cps[1] + 1.2) * cp_scale, (cps[2] + 1.2) * cp_scale
            pa_ = a0 * k0 + a1 * k1 + a2 * k2
            pb_ = b0 * k0 + b1 * k1 + b2 * k2
            pc_ = c0 * k0 + c1 * k1 + c2 * k2
            la = a0 * lums[0] + a1 * lums[1] + a2 * lums[2]
            lb = b0 * lums[0] + b1 * lums[1] + b2 * lums[2]
            lc = c0 * lums[0] + c1 * lums[1] + c2 * lums[2]

            for y in range(ry0, ry1 + 1):
                py = y + 0.5
                lo = -_INF
                hi = _INF
                ok = True
                for a, b, c in ((a0, b0, c0), (a1, b1, c1), (a2, b2, c2)):
                    base = b * py + c + eps
                    if a > 1e-12:
                        v = -base / a
                        if v > lo:
                            lo = v
                    elif a < -1e-12:
                        v = -base / a
                        if v < hi:
                            hi = v
                    elif base < 0.0:
                        ok = False
                        break
                if not ok or lo > hi:
                    continue
                xs = max(0, int(ceil(lo - 0.5))) if lo > -_INF else 0
                xe = min(W - 1, int(floor(hi - 0.5))) if hi < _INF else W - 1
                if xs > xe:
                    continue
                px = xs + 0.5
                z = za * px + zb_ * py + zc_
                ci = pa_ * px + pb_ * py + pc_
                lm = la * px + lb * py + lc
                row = y * W
                for x in range(xs, xe + 1):
                    idx = row + x
                    if z < zbuf[idx]:
                        zbuf[idx] = z
                        kind[idx] = 1
                        i = int(ci)
                        if i < 0:
                            i = 0
                        elif i > maxi:
                            i = maxi
                        c3 = lut[i]
                        l = lm if lm < 1.0 else 1.0
                        if l < 0.0:
                            l = 0.0
                        col[idx] = (int(c3[0] * l + 0.5), int(c3[1] * l + 0.5), int(c3[2] * l + 0.5))
                    z += za
                    ci += pa_
                    lm += la

    def _silhouette(self) -> None:
        W, H = self.W, self.H
        zbuf, kind, col = self.zbuf, self.kind, self.col
        for y in range(H):
            row = y * W
            for x in range(W):
                idx = row + x
                if kind[idx] != 1:
                    continue
                z = zbuf[idx]
                lim = 0.08 * z
                edge = False
                if x > 0:
                    n = idx - 1
                    edge = kind[n] != 1 or abs(z - zbuf[n]) > lim
                if not edge and x < W - 1:
                    n = idx + 1
                    edge = kind[n] != 1 or abs(z - zbuf[n]) > lim
                if not edge and y > 0:
                    n = idx - W
                    edge = kind[n] != 1 or abs(z - zbuf[n]) > lim
                if not edge and y < H - 1:
                    n = idx + W
                    edge = kind[n] != 1 or abs(z - zbuf[n]) > lim
                if edge:
                    c = col[idx]
                    col[idx] = (int(c[0] * 0.6 + 0.5), int(c[1] * 0.6 + 0.5), int(c[2] * 0.6 + 0.5))

    # ------------------------------------------------------------------- floor

    def _floor_segment(self, a: _Pt, b: _Pt, color: tuple[int, int, int]) -> None:
        pa = self._project(a)
        pb = self._project(b)
        if pa is None or pb is None:
            return
        W, H = self.W, self.H
        dx = pb[0] - pa[0]
        dy = pb[1] - pa[1]
        n = int(max(abs(dx), abs(dy))) + 1
        if n > 8 * (W + H):
            return
        kind, col = self.kind, self.col
        last = -1
        for i in range(n + 1):
            t = i / n
            x = int(floor(pa[0] + dx * t))
            y = int(floor(pa[1] + dy * t))
            if 0 <= x < W and 0 <= y < H:
                idx = y * W + x
                if idx != last and kind[idx] == 0:
                    kind[idx] = 2
                    col[idx] = color
                last = idx

    def _build_floor(self, frame: tuple[int, int, int]) -> None:
        color = scale_rgb(frame, 0.43)
        for i in range(14):
            x = -1.0 + 0.25 * i
            self._floor_segment((x, 0.0, -0.9), (x, 0.0, 0.9), color)
        for i in range(7):
            z = -0.75 + 0.25 * i
            self._floor_segment((X0, 0.0, z), (X1, 0.0, z), color)

    # ----------------------------------------------------------------- streams

    def _build_streams(self, flow: Flow, lut: list[tuple[int, int, int]]) -> None:
        W, H = self.W, self.H
        zbuf, kind, col = self.zbuf, self.kind, self.col
        maxi = len(lut) - 1
        limit = 4 * (W + H)
        tbl, pk = self._tbl, self._pk
        base_colors = [scale_rgb(c, gain) for c in lut for gain in (0.16, 0.27)]
        lines: list[_Line] = []
        for li, line in enumerate(flow.streamlines):
            if li % 3 and not any(abs(p[3] - 1.0) > 0.13 or p[4] > 0.16 for p in line):
                continue
            pts = [self._project((p[0], p[1], p[2])) for p in line]
            pix: list[int] = []
            xs: list[int] = []
            ys: list[int] = []
            zs: list[float] = []
            cis: list[int] = []
            wks: list[float] = []
            last = (-(10**9), -(10**9))
            for a in range(len(line) - 1):
                pa, pb = pts[a], pts[a + 1]
                if pa is None or pb is None:
                    continue
                dx = pb[0] - pa[0]
                dy = pb[1] - pa[1]
                if abs(dx) + abs(dy) > limit:
                    continue
                n = int(max(abs(dx), abs(dy))) + 1
                speed, wk = line[a][3:5]
                ci = 2 * int(clamp((speed - 0.2) / 1.2) * maxi)
                active = abs(speed - 1.0) > 0.09 or wk > 0.10
                dz = pb[2] - pa[2]
                for i in range(n + 1 if a == len(line) - 2 else n):
                    t = i / n
                    x = int(floor(pa[0] + dx * t))
                    y = int(floor(pa[1] + dy * t))
                    if (x, y) == last:
                        continue
                    last = (x, y)
                    z = pa[2] + dz * t
                    idx = -1
                    if 0 <= x < W and 0 <= y < H:
                        zb = zbuf[y * W + x]
                        if zb == _INF or z < zb - 0.01:
                            idx = y * W + x
                    pix.append(idx)
                    xs.append(x)
                    ys.append(y)
                    zs.append(z)
                    cis.append(ci + (active and idx >= 0 and kind[idx] != 1))
                    wks.append(wk)
            if len(pix) < 2:
                continue
            for j, idx in enumerate(pix):
                if idx >= 0 and kind[idx] != 1:
                    kind[idx] = 2
                    col[idx] = base_colors[cis[j]]
            sk = [
                -1 if idx < 0 else (-2 if wks[j] > 0.05 else (pk[idx] if pk else idx))
                for j, idx in enumerate(pix)
            ]
            ramps = [tbl[ci] for ci in cis]
            n_pts = len(xs)
            cum = [0.0]
            bins: list[int] = []
            ang = 2.0 * math.pi / _ARROW_BINS
            for j in range(n_pts):
                if j:
                    cum.append(cum[-1] + math.hypot(xs[j] - xs[j - 1], ys[j] - ys[j - 1]))
                a = j - 2 if j > 1 else 0
                b = j + 2 if j < n_pts - 2 else n_pts - 1
                tx, ty = xs[b] - xs[a], ys[b] - ys[a]
                if tx == 0 and ty == 0:
                    bins.append(bins[-1] if bins else 0)
                else:
                    bins.append(int(round(math.atan2(ty, tx) / ang)) % _ARROW_BINS)
            lines.append((pix, sk, ramps, xs, ys, zs, wks, hash2d(li, 7, 3) * _ARROW_SPACING, cum, bins))
        self._lines = lines

    def _build_packet_table(self, lut: list[tuple[int, int, int]]) -> None:
        tbl: list[list[tuple[int, int, int]]] = []
        for c in lut:
            for gain in (0.49, 0.93):
                ramp = []
                for k in range(_PACKET):
                    e = (k + 1) / _PACKET
                    s = lerp_rgb(c, _WHITE, gain * 0.24) if k >= _BRIGHT_FROM else c
                    ramp.append(scale_rgb(s, gain * (0.47 + 0.53 * e)))
                tbl.append(ramp)
        self._tbl = tbl

    def _build_cell_tables(self) -> None:
        """Pixel -> cell lookups so the per-frame overlay never divides."""
        W, cols = self.W, self.cols
        self._pk: list[int] = []
        self._ptop: list[int] = []
        if self.braille:
            pk = [0] * (W * self.H)
            for p in range(W * self.H):
                y, x = divmod(p, W)
                pk[p] = (((y >> 2) * cols + (x >> 1)) << 8) | BRAILLE_BIT[y & 3][x & 1]
            self._pk = pk
            self._ov_bits = [0] * (cols * self.area_rows)
        else:
            self._ptop = [(p // (2 * W)) * 2 * W + p % W for p in range(W * self.H)]

    # ------------------------------------------------------------ base cells

    def _build_base_cells(self) -> None:
        W, cols = self.W, self.cols
        col, kind = self.col, self.kind
        base: list[list[Cell]] = []
        if not self.braille:
            for r in range(self.area_rows):
                t0 = 2 * r * W
                b0 = t0 + W
                base.append([_hb_cell(col[t0 + c], col[b0 + c]) for c in range(cols)])
            self._bdots = []
            self._lbits = []
        else:
            bdots = [0] * (cols * self.area_rows)
            lbits_all = [0] * (cols * self.area_rows)
            self._lbits = lbits_all
            for r in range(self.area_rows):
                out: list[Cell] = []
                for c in range(cols):
                    body_n = 0
                    body_bits = 0
                    line_bits = 0
                    br = bg = bb = 0
                    lr = lg = lb = 0
                    ln = 0
                    for dy in range(4):
                        rowi = (r * 4 + dy) * W + c * 2
                        for dx in range(2):
                            idx = rowi + dx
                            k = kind[idx]
                            if k == 1:
                                p = col[idx]
                                body_n += 1
                                body_bits |= BRAILLE_BIT[dy][dx]
                                br += p[0]
                                bg += p[1]
                                bb += p[2]
                            elif k == 2:
                                p = col[idx]
                                ln += 1
                                line_bits |= BRAILLE_BIT[dy][dx]
                                lr += p[0]
                                lg += p[1]
                                lb += p[2]
                    bdots[r * cols + c] = body_n
                    lbits_all[r * cols + c] = line_bits
                    if body_n >= 6:
                        out.append(("█", (br // body_n, bg // body_n, bb // body_n), None, 0))
                    elif body_n:
                        out.append((BRAILLE_LUT[body_bits], (br // body_n, bg // body_n, bb // body_n), None, 0))
                    elif ln:
                        out.append((BRAILLE_LUT[line_bits], (lr // ln, lg // ln, lb // ln), None, 2))
                    else:
                        out.append(EMPTY_CELL)
                base.append(out)
            self._bdots = bdots
        self._base = base

    # ---------------------------------------------------------------- animate

    def _animate(self, t: float) -> dict[int, Color]:
        """Moving arrowhead pixels at time `t`.

        Keyed by pixel index in half-block mode and by cell index in braille mode, where the
        dot bits of each cell accumulate in `self._ov_bits`.
        """
        out: dict[int, Color] = {}
        bits = self._ov_bits
        for key in self._ov_keys:
            bits[key] = 0
        hot = self._hot
        hot.clear()
        braille = self.braille
        pk = self._pk
        W, H = self.W, self.H
        zbuf = self.zbuf
        amp = self.amp
        stamps = self._stamps
        sin, cos = math.sin, math.cos
        k = W / 180.0
        speed = _ARROW_SPEED * k
        spacing = max(8.0, _ARROW_SPACING * k)
        for li, (pix, sk, ramps, xs, ys, zs, wks, phase, cum, bins) in enumerate(self._lines):
            total = cum[-1]
            n = len(cum)
            pos = (t * speed + phase) % spacing
            while pos < total:
                s = bisect_left(cum, pos)
                if s >= n:
                    break
                if sk[s] != -1:
                    x0, y0 = xs[s], ys[s]
                    wobble = wks[s]
                    if wobble > 0.05:
                        x0 += round(wobble * 2.2 * amp * sin(t * 5.3 + s * 0.45 + li))
                        y0 += round(wobble * 1.6 * amp * cos(t * 4.1 + s * 0.38 + li * 1.7))
                    z = zs[s]
                    color = ramps[s][_PACKET - 1]
                    for dx, dy in stamps[bins[s]]:
                        ox, oy = x0 + dx, y0 + dy
                        if 0 <= ox < W and 0 <= oy < H:
                            q = oy * W + ox
                            zb = zbuf[q]
                            if zb == _INF or z < zb - 0.01:
                                if braille:
                                    v = pk[q]
                                    key = v >> 8
                                    bits[key] |= v & 255
                                    hot.add(key)
                                else:
                                    key = q
                                out[key] = color
                pos += spacing
        self._ov_keys = list(out) if braille else []
        return out

    # ------------------------------------------------------------------ write

    def write(self, surf: DiffSurface, t: float) -> None:
        """Draw only the interior rows, leaving the HUD untouched."""
        back = surf.back
        for r, row in enumerate(self._base, 1):
            back[r][:] = row
        ov = self._animate(t)
        if not ov:
            return
        if self.braille:
            self._compose_braille(back, ov)
        else:
            self._compose_halfblock(back, ov)

    def _compose_halfblock(self, back: list[list[Cell]], ov: dict[int, Color]) -> None:
        W = self.W
        col = self.col
        ptop = self._ptop
        seen: set[int] = set()
        add = seen.add
        get = ov.get
        for p in ov:
            top = ptop[p]
            if top in seen:
                continue
            add(top)
            bot = top + W
            r, x = divmod(top, 2 * W)
            back[1 + r][x] = _hb_cell(get(top, col[top]), get(bot, col[bot]))

    def _compose_braille(self, back: list[list[Cell]], ov: dict[int, Color]) -> None:
        cols = self.cols
        lbits = self._lbits
        bdots = self._bdots
        hot = self._hot
        bits = self._ov_bits
        for key in ov:
            if bdots[key] >= _SOLID_BODY_DOTS:
                continue
            b = bits[key]
            r, c = divmod(key, cols)
            back[1 + r][c] = (BRAILLE_LUT[b | lbits[key]], ov[key], None, 1 if key in hot else 0)
