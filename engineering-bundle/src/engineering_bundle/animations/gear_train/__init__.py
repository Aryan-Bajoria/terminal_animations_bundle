"""Interlocking Mechanical Gear Train ANSI terminal animation."""

from __future__ import annotations

import math
from dataclasses import dataclass
from typing import Callable

from ...engine import (
    BAYER4,
    SHADE_BLOCKS,
    SPARKLE_GLYPHS,
    Color,
    DiffSurface,
    build_oklab_lut,
    clamp,
    hash2d,
    run_standalone,
    smoothstep,
)

SLUG = "gears"
TITLE = "Interlocking Mechanical Gear Train"
DESCRIPTION = (
    "Phase-locked 4-gear spur train with 1:2 aspect-corrected involute teeth, "
    "revolving spokes, metallic Bayer bevels, and kinetic mesh sparks."
)
MODALITY = "ANSI Character Art + Shaded Blocks"
PALETTES = ("blueprint", "brass", "titanium")

_TWO_PI = math.tau
_PI = math.pi
_HALF_PI = math.pi * 0.5
_HEX_CHARS = "0123456789ABCDEF"

# Base tooth counts & spoke counts: G0(12) -> G1(18) -> G2(10) -> G3(16)
_GEAR_SPECS: tuple[tuple[int, int], ...] = (
    (12, 4),
    (18, 6),
    (10, 4),
    (16, 5),
)

# Line-of-centers angles (radians, in aspect-corrected row-unit space)
_MESH_ANGLES: tuple[float, ...] = (0.45, -0.35, 0.62)

# Base input angular velocity: 12.0 RPM = 0.2 rev/s = 0.4 * pi rad/s
_OMEGA_INPUT = 0.4 * _PI

_PALETTE_STOPS: dict[str, dict[str, object]] = {
    "blueprint": {
        "metal": [(22, 62, 118), (44, 134, 210), (116, 214, 250), (232, 248, 255)],
        "accent": [(32, 92, 154), (72, 182, 236), (176, 238, 255), (255, 255, 255)],
        "spark": [(92, 146, 216), (242, 178, 64), (255, 224, 128), (255, 252, 236)],
        "ui_dim": (88, 152, 204),
        "ui_hi": (176, 232, 255),
    },
    "brass": {
        "metal": [(72, 46, 16), (166, 114, 34), (232, 184, 78), (255, 240, 188)],
        "accent": [(98, 48, 20), (192, 98, 42), (244, 162, 88), (255, 236, 202)],
        "spark": [(182, 112, 36), (255, 178, 56), (255, 226, 126), (255, 252, 236)],
        "ui_dim": (164, 126, 62),
        "ui_hi": (246, 206, 116),
    },
    "titanium": {
        "metal": [(52, 62, 76), (114, 132, 152), (186, 206, 226), (244, 250, 255)],
        "accent": [(42, 86, 118), (76, 164, 198), (146, 224, 244), (238, 252, 255)],
        "spark": [(86, 164, 224), (128, 222, 255), (206, 246, 255), (255, 255, 255)],
        "ui_dim": (124, 142, 160),
        "ui_hi": (208, 226, 244),
    },
}


@dataclass(frozen=True, slots=True)
class _GearCell:
    x: int
    y: int
    idx: int
    r: float
    ang: float
    cos_a: float
    sin_a: float
    light: float
    bayer: float
    rim_glyph: str
    rad_glyph: str


@dataclass(slots=True)
class _GearGeom:
    gear_id: int
    z: int
    spokes: int
    ux: float
    uy: float
    cx: int
    cy: int
    rp: float
    r_root: float
    r_tip: float
    r_rim_in: float
    r_hub: float
    r_axle: float
    omega: float
    phi0: float
    cells: list[_GearCell]


@dataclass(frozen=True, slots=True)
class _MeshPoint:
    gear_idx: int
    alpha: float
    z: int
    mx: float
    my: float
    tx: float
    ty: float
    nx: float
    ny: float


@dataclass(slots=True)
class _LayoutCache:
    cols: int
    rows: int
    gears: list[_GearGeom]
    meshes: list[_MeshPoint]
    corners: list[tuple[int, int, str]]
    header_pos: tuple[int, int]
    footer_y: int


def _contour_glyph_from_normal(nx: float, ny: float, curved: bool = True) -> str:
    """Select crisp directional ASCII/Unicode contour from outward edge normal."""
    ta = math.atan2(nx, -ny) % _PI
    if ta < _PI * 0.125 or ta >= _PI * 0.875:
        if ny > 0.35:
            return "_"
        if ny < -0.35:
            return "-"
        return "─"
    if ta < _PI * 0.375:
        return "/"
    if ta < _PI * 0.625:
        if curved:
            if nx < -0.35:
                return "("
            if nx > 0.35:
                return ")"
        return "│"
    return "\\"


def _radial_glyph(cos_a: float, sin_a: float) -> str:
    """Select directional glyph aligned with a radial vector (cos_a, sin_a)."""
    ang = math.atan2(sin_a, cos_a) % _PI
    if ang < _PI * 0.125 or ang >= _PI * 0.875:
        return "─"
    if ang < _PI * 0.375:
        return "\\"
    if ang < _PI * 0.625:
        return "│"
    return "/"


def _build_layout(cols: int, rows: int) -> _LayoutCache:
    """Precompute responsive aspect-corrected gear geometry & polar cell LUTs."""
    w_u = cols * 0.5
    h_u = float(rows)

    # Reference geometry in unit module m_ref = 0.68
    m_ref = 0.68
    raw_centers: list[tuple[float, float]] = [(0.0, 0.0)]
    raw_rp = [0.5 * m_ref * z for z, _ in _GEAR_SPECS]
    for i, alpha in enumerate(_MESH_ANGLES):
        px, py = raw_centers[i]
        dist = raw_rp[i] + raw_rp[i + 1]
        raw_centers.append((px + dist * math.cos(alpha), py + dist * math.sin(alpha)))

    min_x = min(c[0] - (rp + 0.72 * m_ref) for c, rp in zip(raw_centers, raw_rp))
    max_x = max(c[0] + (rp + 0.72 * m_ref) for c, rp in zip(raw_centers, raw_rp))
    min_y = min(c[1] - (rp + 0.72 * m_ref) for c, rp in zip(raw_centers, raw_rp))
    max_y = max(c[1] + (rp + 0.72 * m_ref) for c, rp in zip(raw_centers, raw_rp))

    span_x = max(1.0, max_x - min_x)
    span_y = max(1.0, max_y - min_y)

    margin_x = 1.6
    reserve_top = 1.4
    reserve_bot = 2.0
    avail_w = max(8.0, w_u - 2.0 * margin_x)
    avail_h = max(6.0, h_u - reserve_top - reserve_bot)
    scale = min(avail_w / span_x, avail_h / span_y)

    m = m_ref * scale
    ha = 0.72 * m
    hf = 0.92 * m

    ref_mid_x = 0.5 * (min_x + max_x)
    ref_mid_y = 0.5 * (min_y + max_y)
    target_mid_x = w_u * 0.5
    target_mid_y = reserve_top + avail_h * 0.5

    gears: list[_GearGeom] = []
    phi = 0.18
    omega = _OMEGA_INPUT

    for idx, (z, spokes) in enumerate(_GEAR_SPECS):
        ux = target_mid_x + (raw_centers[idx][0] - ref_mid_x) * scale
        uy = target_mid_y + (raw_centers[idx][1] - ref_mid_y) * scale
        rp = 0.5 * m * z
        r_root = rp - hf
        r_tip = rp + ha
        r_rim_in = max(1.6, r_root * 0.66)
        r_hub = clamp(r_rim_in * 0.44, 1.05, 2.4)
        r_axle = 0.30

        if idx > 0:
            prev = gears[idx - 1]
            alpha = _MESH_ANGLES[idx - 1]
            # Exact phase lock: P_{i-1}(t) + P_i(t) = pi (mod 2*pi)
            phi = (prev.z / z) * (alpha - prev.phi0) + alpha + _PI * (z - 1) / z
            omega = -prev.omega * (prev.z / z)

        x0 = max(0, int(math.floor((ux - r_tip - 0.8) * 2.0)))
        x1 = min(cols - 1, int(math.ceil((ux + r_tip + 0.8) * 2.0)))
        y0 = max(0, int(math.floor(uy - r_tip - 0.8)))
        y1 = min(rows - 1, int(math.ceil(uy + r_tip + 0.8)))

        max_r_check = r_tip + 0.45
        cells: list[_GearCell] = []
        for y in range(y0, y1 + 1):
            dy = y - uy
            bayer_row = BAYER4[y & 3]
            row_off = y * cols
            for x in range(x0, x1 + 1):
                dx = x * 0.5 - ux
                r = math.hypot(dx, dy)
                if r > max_r_check:
                    continue
                if r > 1e-6:
                    inv_r = 1.0 / r
                    cos_a = dx * inv_r
                    sin_a = dy * inv_r
                    ang = math.atan2(dy, dx)
                else:
                    cos_a = 1.0
                    sin_a = 0.0
                    ang = 0.0

                # Upper-left directional studio lighting
                light = 0.54 + 0.30 * (-0.64 * cos_a - 0.77 * sin_a)
                cells.append(
                    _GearCell(
                        x=x,
                        y=y,
                        idx=row_off + x,
                        r=r,
                        ang=ang,
                        cos_a=cos_a,
                        sin_a=sin_a,
                        light=light,
                        bayer=bayer_row[x & 3],
                        rim_glyph=_contour_glyph_from_normal(cos_a, sin_a),
                        rad_glyph=_radial_glyph(cos_a, sin_a),
                    )
                )

        gears.append(
            _GearGeom(
                gear_id=idx,
                z=z,
                spokes=spokes,
                ux=ux,
                uy=uy,
                cx=int(round(ux * 2.0)),
                cy=int(round(uy)),
                rp=rp,
                r_root=r_root,
                r_tip=r_tip,
                r_rim_in=r_rim_in,
                r_hub=r_hub,
                r_axle=r_axle,
                omega=omega,
                phi0=phi,
                cells=cells,
            )
        )

    meshes: list[_MeshPoint] = []
    for idx, alpha in enumerate(_MESH_ANGLES):
        g0 = gears[idx]
        g1 = gears[idx + 1]
        nx = math.cos(alpha)
        ny = math.sin(alpha)
        mx = g0.ux + g0.rp * nx
        my = g0.uy + g0.rp * ny
        # Tangential direction of tooth motion at pitch contact
        sign = 1.0 if g0.omega >= 0.0 else -1.0
        tx = -ny * sign
        ty = nx * sign
        meshes.append(
            _MeshPoint(
                gear_idx=idx,
                alpha=alpha,
                z=g0.z,
                mx=mx,
                my=my,
                tx=tx,
                ty=ty,
                nx=nx,
                ny=ny,
            )
        )

    corners = [
        (1, 0, "┌"),
        (cols - 2, 0, "┐"),
        (1, rows - 1, "└"),
        (cols - 2, rows - 1, "┘"),
    ]
    header_pos = (3, 0)
    footer_y = rows - 1

    return _LayoutCache(
        cols=cols,
        rows=rows,
        gears=gears,
        meshes=meshes,
        corners=corners,
        header_pos=header_pos,
        footer_y=footer_y,
    )


def create_renderer(palette: str = PALETTES[0]) -> Callable[[DiffSurface, float, float], None]:
    """Create a 60 FPS differential renderer for the interlocking mechanical gear train."""
    pal_key = palette if palette in _PALETTE_STOPS else PALETTES[0]
    spec = _PALETTE_STOPS[pal_key]

    metal_lut = build_oklab_lut(spec["metal"], size=64)  # type: ignore[arg-type]
    accent_lut = build_oklab_lut(spec["accent"], size=64)  # type: ignore[arg-type]
    spark_lut = build_oklab_lut(spec["spark"], size=64)  # type: ignore[arg-type]
    ui_dim: Color = spec["ui_dim"]  # type: ignore[assignment]
    ui_hi: Color = spec["ui_hi"]  # type: ignore[assignment]

    lut_max = 63
    cache: _LayoutCache | None = None
    best_sdf: list[float] = []

    def render_frame(surf: DiffSurface, t: float, _dt: float) -> None:
        nonlocal cache, best_sdf

        cols = surf.cols
        rows = surf.rows
        if cache is None or cache.cols != cols or cache.rows != rows:
            cache = _build_layout(cols, rows)
            best_sdf = [99.0] * (cols * rows)

        surf.clear_back(None)
        total_cells = cols * rows
        best_sdf[:] = [99.0] * total_cells

        back = surf.back

        # 1. Subtle CAD corner registration ticks (quiet negative space)
        for cx, cy, ch in cache.corners:
            if 0 <= cx < cols and 0 <= cy < rows:
                back[cy][cx] = (ch, ui_dim, None, 2)

        # 2. Render all 4 phase-locked spur gears
        thetas: list[float] = []
        for g in cache.gears:
            theta = g.phi0 + g.omega * t
            thetas.append(theta)

            z = g.z
            spokes = g.spokes
            r_root = g.r_root
            r_tip = g.r_tip
            inv_tooth_h = 1.0 / max(0.05, r_tip - r_root)
            r_rim_in = g.r_rim_in
            r_hub = g.r_hub
            r_axle = g.r_axle
            r_bolt = 0.5 * (r_rim_in + r_root)
            inv_z = 1.0 / z
            inv_sp = 1.0 / spokes

            for cell in g.cells:
                r = cell.r
                rel_ang = cell.ang - theta

                # Center axle & hub core
                if cell.x == g.cx and cell.y == g.cy:
                    best_sdf[cell.idx] = -2.5
                    back[cell.y][cell.x] = ("◎", accent_lut[62], None, 1)
                    continue

                if r <= r_axle:
                    best_sdf[cell.idx] = -2.0
                    back[cell.y][cell.x] = ("●", accent_lut[52], None, 1)
                    continue

                if r <= r_hub:
                    # Rotating keyway slot along rel_ang ~ 0
                    key_u = rel_ang % _TWO_PI
                    if key_u > _PI:
                        key_u -= _TWO_PI
                    if abs(key_u) * r <= 0.22 and r > r_axle + 0.15:
                        glyph = "░"
                        c_hub = accent_lut[14]
                        attrs = 2
                    elif abs(r - r_hub) <= 0.22:
                        glyph = cell.rim_glyph
                        tone = clamp(cell.light + 0.14, 0.15, 0.99)
                        c_hub = accent_lut[int(tone * lut_max)]
                        attrs = 1 if tone > 0.68 else 0
                    else:
                        tone = clamp(cell.light + 0.10 + cell.bayer * 0.18, 0.15, 0.99)
                        glyph = SHADE_BLOCKS[min(4, max(2, int(tone * 4.99)))]
                        c_hub = accent_lut[int(tone * lut_max)]
                        attrs = 1 if tone > 0.78 else (0 if tone >= 0.36 else 2)
                    best_sdf[cell.idx] = -1.5
                    back[cell.y][cell.x] = (glyph, c_hub, None, attrs)
                    continue

                # Tooth SDF evaluation
                u = (rel_ang * z) % _TWO_PI
                if u > _PI:
                    u -= _TWO_PI
                au = abs(u)

                s_tooth = clamp((r - r_root) * inv_tooth_h, 0.0, 1.0)
                half_w = (0.58 - 0.22 * s_tooth) * _PI
                d_tip = r - r_tip
                d_flank = (au - half_w) * (r * inv_z)
                d_tooth = d_tip if d_tip > d_flank else d_flank
                d_root = r - r_root
                d_outer = d_root if d_root < d_tooth else d_tooth

                # Skip empty space outside teeth (strict boundary avoids floating fragments)
                if d_outer > 0.04:
                    continue

                # Hollow spoked web region (r_hub < r < r_rim_in)
                if r < r_rim_in - 0.18:
                    sp_u = (rel_ang * spokes) % _TWO_PI
                    if sp_u > _PI:
                        sp_u -= _TWO_PI
                    d_spoke = abs(sp_u) * (r * inv_sp)
                    w_spoke = 0.56 - 0.10 * ((r - r_hub) / max(0.5, r_rim_in - r_hub))
                    if d_spoke > w_spoke:
                        continue

                    if d_spoke - w_spoke >= best_sdf[cell.idx]:
                        continue
                    best_sdf[cell.idx] = d_spoke - w_spoke

                    tone = clamp(cell.light + 0.05 + cell.bayer * 0.16, 0.12, 0.98)
                    if d_spoke <= 0.24:
                        glyph = cell.rad_glyph
                        attrs = 1 if tone > 0.64 else 0
                    else:
                        glyph = "▓" if tone > 0.62 else ("▒" if tone > 0.32 else "░")
                        attrs = 0 if tone > 0.34 else 2
                    back[cell.y][cell.x] = (glyph, metal_lut[int(tone * lut_max)], None, attrs)
                    continue

                # Arbitration against mating gear in tiny pitch overlap zone
                if d_outer >= best_sdf[cell.idx]:
                    continue
                best_sdf[cell.idx] = d_outer

                # Inner rim wall contour
                if abs(r - r_rim_in) <= 0.19:
                    tone = clamp(cell.light + 0.08, 0.18, 0.98)
                    attrs = 1 if tone > 0.72 else (0 if tone >= 0.36 else 2)
                    back[cell.y][cell.x] = (
                        cell.rim_glyph,
                        metal_lut[int(tone * lut_max)],
                        None,
                        attrs,
                    )
                    continue

                # Outer tooth / root silhouette contour
                if d_outer >= -0.11:
                    if r > r_root + 0.12 and d_flank > d_tip:
                        # Tooth flank normal is tangential to the circle (straight edges)
                        flank_sign = 1.0 if u >= 0.0 else -1.0
                        fnx = -cell.sin_a * flank_sign
                        fny = cell.cos_a * flank_sign
                        glyph = _contour_glyph_from_normal(fnx, fny, curved=False)
                    elif r > r_root + 0.12:
                        glyph = _contour_glyph_from_normal(cell.cos_a, cell.sin_a, curved=False)
                    else:
                        glyph = cell.rim_glyph

                    # Bevel highlight stronger on tooth tips & upper-left edges
                    tip_boost = 0.18 if r >= r_root else 0.06
                    tone = clamp(cell.light + tip_boost, 0.18, 0.99)
                    attrs = 1 if tone > 0.68 else (0 if tone >= 0.35 else 2)
                    back[cell.y][cell.x] = (
                        glyph,
                        metal_lut[int(tone * lut_max)],
                        None,
                        attrs,
                    )
                    continue

                # Rim fasteners / rivets aligned with spokes
                if abs(r - r_bolt) <= 0.36:
                    sp_u = (rel_ang * spokes) % _TWO_PI
                    if sp_u > _PI:
                        sp_u -= _TWO_PI
                    if abs(sp_u) * r <= 0.36:
                        tone = clamp(cell.light + 0.20, 0.25, 0.99)
                        glyph = "●" if tone > 0.62 else "○"
                        back[cell.y][cell.x] = (
                            glyph,
                            accent_lut[int(tone * lut_max)],
                            None,
                            1 if tone > 0.70 else 0,
                        )
                        continue

                # Shaded metallic rim & tooth body (Bayer 4x4 + brushed sheen)
                sheen = 0.12 * math.cos(2.0 * (cell.ang + 0.55))
                bevel = 0.12 if r > r_root - 0.35 else (-0.06 if r < r_rim_in + 0.45 else 0.0)
                density = clamp(cell.light + sheen + bevel, 0.10, 0.98)
                dithered = clamp(density + cell.bayer * 0.22, 0.08, 0.99)
                blk_idx = min(4, max(1, int(dithered * 4.99)))
                glyph = SHADE_BLOCKS[blk_idx]
                c_body = metal_lut[int(density * lut_max)]
                attrs = 1 if density > 0.80 else (0 if density >= 0.35 else 2)
                back[cell.y][cell.x] = (glyph, c_body, None, attrs)

            # Enforce crisp center axle cell on every gear even on small terminals
            if 0 <= g.cx < cols and 0 <= g.cy < rows:
                back[g.cy][g.cx] = ("◎", accent_lut[62], None, 1)

        # 3. Kinetic torque spark glints at active mesh contact points + dim motion trails
        for m_idx, mp in enumerate(cache.meshes):
            theta_i = thetas[mp.gear_idx]
            p_phase = (mp.z * (mp.alpha - theta_i)) % _TWO_PI
            # Peak twice per tooth engagement (entering & pitch contact)
            engage = max(0.0, math.cos(p_phase))
            pulse = engage * engage * engage

            if pulse > 0.25:
                sx = int(round(mp.mx * 2.0))
                sy = int(round(mp.my))
                if 0 <= sx < cols and 0 <= sy < rows:
                    sp_idx = min(5, 3 + int(pulse * 2.9))
                    c_sp = spark_lut[min(lut_max, int((0.55 + 0.45 * pulse) * lut_max))]
                    back[sy][sx] = (SPARKLE_GLYPHS[sp_idx], c_sp, None, 1)

            # Two short tangential micro-sparks ejecting along the pitch line of action
            cycle = (p_phase / _TWO_PI)
            for p_k in range(2):
                prog = (cycle + p_k * 0.5 + m_idx * 0.17) % 1.0
                if prog > 0.72:
                    continue
                life = prog / 0.72
                dist = 0.75 + life * 1.9
                lat = (hash2d(m_idx * 7 + p_k, int((mp.z * (mp.alpha - theta_i)) / _TWO_PI)) - 0.5) * 0.7
                px_u = mp.mx + mp.tx * dist + mp.nx * lat
                py_u = mp.my + mp.ty * dist + mp.ny * lat
                px = int(round(px_u * 2.0))
                py = int(round(py_u))
                if 0 <= px < cols and 0 <= py < rows and best_sdf[py * cols + px] > 0.10:
                    fade = 1.0 - life
                    if fade > 0.65:
                        ch = "*"
                        attrs = 1
                    elif fade > 0.35:
                        ch = "+"
                        attrs = 0
                    else:
                        ch = "·"
                        attrs = 2
                    back[py][px] = (ch, spark_lut[int(fade * lut_max)], None, attrs)

                # Dim '░' wake trail one step behind active spark
                if 0.18 < life < 0.75:
                    tx_u = mp.mx + mp.tx * (dist - 0.65) + mp.nx * lat
                    ty_u = mp.my + mp.ty * (dist - 0.65) + mp.ny * lat
                    tx_i = int(round(tx_u * 2.0))
                    ty_i = int(round(ty_u))
                    if 0 <= tx_i < cols and 0 <= ty_i < rows and best_sdf[ty_i * cols + tx_i] > 0.15:
                        if back[ty_i][tx_i][0] == " ":
                            back[ty_i][tx_i] = ("░", spark_lut[18], None, 2)

        # Subtle dim '░' / '·' rotational air-wake wisps outside fastest pinions (G0, G2)
        for fast_idx in (0, 2):
            fg_gear = cache.gears[fast_idx]
            theta = thetas[fast_idx]
            sgn = 1.0 if fg_gear.omega >= 0.0 else -1.0
            for w_k in range(3):
                w_ang = theta * 1.0 + w_k * (_TWO_PI / 3.0)
                for step_i, (r_off, ch, col_i) in enumerate(((0.55, "·", 24), (0.62, "░", 14))):
                    ang_s = w_ang - sgn * (0.14 + step_i * 0.13)
                    wx = int(round((fg_gear.ux + (fg_gear.r_tip + r_off) * math.cos(ang_s)) * 2.0))
                    wy = int(round(fg_gear.uy + (fg_gear.r_tip + r_off) * math.sin(ang_s)))
                    if 0 <= wx < cols and 0 <= wy < rows and best_sdf[wy * cols + wx] > 0.20:
                        if back[wy][wx][0] == " ":
                            back[wy][wx] = (ch, metal_lut[col_i], None, 2)

        # 4. Minimal floating engineering telemetry readout in quiet negative space
        hx, hy = cache.header_pos
        if cols >= 54:
            surf.draw_text(hx, hy, "SPUR TRAIN // Z12·18·10·16", ui_dim, None, 2)

        in_rpm = abs(_OMEGA_INPUT) * 60.0 / _TWO_PI
        out_rpm = in_rpm * (_GEAR_SPECS[0][0] / _GEAR_SPECS[-1][0])
        phase_byte = int(((thetas[0] % _TWO_PI) / _TWO_PI) * 255.0) & 0xFF
        phase_hex = f"{_HEX_CHARS[phase_byte >> 4]}{_HEX_CHARS[phase_byte & 0x0F]}"

        if cols >= 72:
            segments = [
                ("RPM ", ui_dim, 2),
                (f"{in_rpm:4.1f}→{out_rpm:3.1f}", ui_hi, 0),
                ("  ·  RATIO ", ui_dim, 2),
                ("1:1.33", ui_hi, 0),
                ("  ·  MESH ", ui_dim, 2),
                ("3/3 LOCK", ui_hi, 1),
                ("  ·  φ ", ui_dim, 2),
                (f"0x{phase_hex}", ui_hi, 0),
            ]
        else:
            segments = [
                ("RPM ", ui_dim, 2),
                (f"{in_rpm:.0f}→{out_rpm:.1f}", ui_hi, 0),
                (" · ", ui_dim, 2),
                ("1:1.33", ui_hi, 0),
                (" · ", ui_dim, 2),
                ("LOCK", ui_hi, 1),
            ]

        total_len = sum(len(s[0]) for s in segments)
        fx = max(3, (cols - total_len) // 2)
        fy = cache.footer_y
        cur_x = fx
        for txt, fg_c, attr in segments:
            surf.draw_text(cur_x, fy, txt, fg_c, None, attr)
            cur_x += len(txt)

    return render_frame


def main() -> None:
    """Run the standalone interlocking gear train animation."""
    run_standalone(create_renderer, TITLE, DESCRIPTION, PALETTES)
