"""Swinging Glass Bauble Caustics — ANSI character art & shaded-block animation."""

from __future__ import annotations

import math
from typing import Callable

from christmas_bundle.engine import (
    SHADE_BLOCKS,
    SPARKLE_GLYPHS,
    DiffSurface,
    build_oklab_lut,
    clamp,
    hash2d,
    lerp_rgb,
    run_standalone,
    smoothstep,
    value_noise2d,
)

SLUG = "bauble"
TITLE = "Swinging Glass Bauble Caustics"
DESCRIPTION = (
    "Trio of swinging blown-glass ornaments at staggered heights with 3D directional "
    "contours, window-pane speculars, rotating filigree belts, and caustic shimmer."
)
MODALITY = "ANSI Character Art + Shaded Blocks"
PALETTES = ("ruby", "emerald", "sapphire")

_BAYER4: tuple[tuple[float, ...], ...] = (
    (0.0 / 16.0 - 0.5, 8.0 / 16.0 - 0.5, 2.0 / 16.0 - 0.5, 10.0 / 16.0 - 0.5),
    (12.0 / 16.0 - 0.5, 4.0 / 16.0 - 0.5, 14.0 / 16.0 - 0.5, 6.0 / 16.0 - 0.5),
    (3.0 / 16.0 - 0.5, 11.0 / 16.0 - 0.5, 1.0 / 16.0 - 0.5, 9.0 / 16.0 - 0.5),
    (15.0 / 16.0 - 0.5, 7.0 / 16.0 - 0.5, 13.0 / 16.0 - 0.5, 5.0 / 16.0 - 0.5),
)

_PALETTE_DEFS: dict[str, dict[str, list[tuple[int, int, int]]]] = {
    "ruby": {
        "glass": [(62, 12, 26), (174, 24, 56), (242, 78, 108), (255, 228, 234)],
        "caustic": [(118, 24, 42), (236, 92, 104), (255, 198, 144), (255, 248, 234)],
        "gold": [(88, 58, 18), (186, 134, 42), (244, 206, 106), (255, 248, 214)],
        "spec": [(212, 208, 218), (244, 242, 248), (255, 255, 255)],
    },
    "emerald": {
        "glass": [(14, 56, 32), (24, 154, 80), (96, 238, 154), (228, 255, 238)],
        "caustic": [(24, 92, 58), (72, 218, 134), (196, 252, 178), (246, 255, 236)],
        "gold": [(92, 64, 20), (192, 142, 46), (246, 212, 112), (255, 248, 218)],
        "spec": [(208, 224, 214), (240, 252, 244), (255, 255, 255)],
    },
    "sapphire": {
        "glass": [(18, 38, 96), (36, 112, 222), (112, 208, 255), (236, 250, 255)],
        "caustic": [(28, 72, 148), (76, 190, 250), (178, 244, 255), (246, 254, 255)],
        "gold": [(86, 70, 34), (184, 154, 78), (242, 218, 146), (255, 250, 228)],
        "spec": [(210, 224, 244), (242, 248, 255), (255, 255, 255)],
    },
}


def _contour_glyph(nx: float, ny: float) -> str:
    """Select directional ASCII/Unicode rim glyph from outward 2D sphere normal."""
    ang = math.atan2(ny, nx)
    if -0.40 <= ang <= 0.40:
        return ")"
    if ang >= 2.74 or ang <= -2.74:
        return "("
    if -2.08 <= ang <= -1.06:
        return "‾"
    if 1.06 <= ang <= 2.08:
        return "_"
    if -2.74 < ang < -2.08:
        return "/"
    if -1.06 < ang < -0.40:
        return "\\"
    if 0.40 < ang < 1.06:
        return "/"
    return "\\"


def create_renderer(palette: str = PALETTES[0]) -> Callable[[DiffSurface, float, float], None]:
    """Create the swinging glass bauble renderer for the requested palette."""
    pdef = _PALETTE_DEFS.get(palette, _PALETTE_DEFS[PALETTES[0]])
    glass_lut = build_oklab_lut(pdef["glass"], size=64)
    caustic_lut = build_oklab_lut(pdef["caustic"], size=48)
    gold_lut = build_oklab_lut(pdef["gold"], size=48)
    spec_lut = build_oklab_lut(pdef["spec"], size=24)

    g_max = len(glass_lut) - 1
    c_max = len(caustic_lut) - 1
    m_max = len(gold_lut) - 1
    s_max = len(spec_lut) - 1

    dust_seeds = tuple(
        (
            hash2d(i, 13, 5),
            hash2d(i, 29, 11),
            0.25 + hash2d(i, 47, 17) * 0.45,
            1.6 + hash2d(i, 71, 23) * 2.6,
            hash2d(i, 97, 31) * math.tau,
            i % len(SPARKLE_GLYPHS),
        )
        for i in range(34)
    )

    # Gentle two-depth falling snowfall (far soft dots + mid drifting flakes)
    snow_seeds = tuple(
        (
            hash2d(i, 17, 41),
            hash2d(i, 37, 53),
            # layer 0 = far/slow, layer 1 = mid/crisp
            0 if i < 16 else 1,
            (1.6 + hash2d(i, 61, 67) * 1.1) if i < 16 else (2.9 + hash2d(i, 61, 67) * 1.6),
            (0.55 + hash2d(i, 79, 83) * 0.45) if i < 16 else (0.85 + hash2d(i, 79, 83) * 0.55),
            hash2d(i, 101, 107) * math.tau,
            i,
        )
        for i in range(28)
    )

    def _draw_bauble(
        surf: DiffSurface,
        t: float,
        cols: int,
        rows: int,
        ax: float,
        radius: float,
        cord_frac: float,
        swing_amp: float,
        swing_freq: float,
        swing_phase: float,
        spin_speed: float,
        spin_off: float,
        belt_style: int,
        show_floor_pool: bool,
    ) -> tuple[float, float, float, float, float, float]:
        cap_h = clamp(radius * 0.28, 2.0, 3.0)
        max_cord = max(1.2, rows - 2.0 * radius - cap_h - 2.2)
        cord_len = clamp(rows * cord_frac, 1.2, max_cord)
        pivot_len = cord_len + cap_h + radius

        # Harmonic pendulum swing + gentle axial spin
        theta = swing_amp * math.sin(swing_freq * t + swing_phase)
        sin_th = math.sin(theta)
        cos_th = math.cos(theta)
        spin_phase = t * spin_speed + spin_off + 0.14 * math.sin(swing_freq * t + swing_phase)

        ay = 0.2
        cx = ax + pivot_len * sin_th * 2.0
        cy = ay + pivot_len * cos_th

        # Local tilted basis vectors (down along cord, right perpendicular to cord)
        ux_down = sin_th
        uy_down = cos_th
        ux_right = cos_th
        uy_right = -sin_th

        # Top ceiling mount + unbroken row-by-row braided suspension cord
        mount_x = int(round(ax))
        surf.set_glyph(mount_x - 1, 0, "═", fg=gold_lut[int(m_max * 0.35)], attrs=2)
        surf.set_glyph(mount_x, 0, "╤", fg=gold_lut[int(m_max * 0.80)], attrs=1)
        surf.set_glyph(mount_x + 1, 0, "═", fg=gold_lut[int(m_max * 0.35)], attrs=2)

        cap_bot_row = max(3, int(math.ceil(cy - radius)))
        cap_top_row = cap_bot_row - 2
        ring_row = cap_top_row - 1
        ring_x = cx - (cy - ring_row) * math.tan(theta) * 2.0
        ring_col = int(round(ring_x))

        cord_tilt = "/" if theta < -0.055 else ("\\" if theta > 0.055 else "|")
        span_y = max(0.5, ring_row - 0.3)
        for gy in range(1, min(rows, ring_row)):
            frac = (gy - 0.3) / span_y
            gx = int(round(ax + (ring_x - ax) * frac))
            braid = (gy + int(t * 2.2) + belt_style) % 3
            if braid == 0:
                ch = ":"
            elif braid == 1:
                ch = cord_tilt
            else:
                ch = "¦" if abs(theta) < 0.09 else cord_tilt
            glint = 0.5 + 0.5 * math.sin(gy * 1.35 - t * 3.2 + swing_phase)
            if glint > 0.85:
                surf.set_glyph(gx, gy, ch, fg=gold_lut[m_max], attrs=1)
            elif glint > 0.35:
                surf.set_glyph(gx, gy, ch, fg=gold_lut[int(m_max * 0.64)], attrs=0)
            else:
                surf.set_glyph(gx, gy, ch, fg=gold_lut[int(m_max * 0.34)], attrs=2)

        if 1 <= ring_row < rows:
            surf.set_glyph(ring_col, ring_row, "◎", fg=gold_lut[m_max], attrs=1)

        # Tight bounding box around sphere
        inv_r = 1.0 / radius
        inv_r2 = inv_r * inv_r

        pane_hw = max(0.22, 1.55 * inv_r)
        pane_hh = max(0.20, 1.35 * inv_r)
        mullion_w = max(0.042, 0.32 * inv_r)
        win_cx = -0.40 + 0.07 * sin_th
        win_cy = -0.44

        belt_half = clamp(max(0.19, 1.40 * inv_r), 0.19, 0.25)
        caustic_cx = 0.14 + 0.17 * sin_th
        caustic_cy = 0.56

        min_x = max(0, int(math.floor(cx - radius * 2.0 - 2.0)))
        max_x = min(cols - 1, int(math.ceil(cx + radius * 2.0 + 2.0)))
        min_y = max(1, int(math.floor(cy - radius - 1.0)))
        max_y = min(rows - 1, int(math.ceil(cy + radius + 1.5)))

        for y in range(min_y, max_y + 1):
            vy = y - cy
            vy_up = vy - 1.0
            vy_dn = vy + 1.0
            bayer_row = _BAYER4[y & 3]
            for x in range(min_x, max_x + 1):
                vx = (x - cx) * 0.5
                lx = vx * ux_right + vy * uy_right
                ly = vx * ux_down + vy * uy_down

                # Analytical 3D sphere normals (nx, ny, nz)
                nx = vx * inv_r
                ny = vy * inv_r
                r2 = nx * nx + ny * ny
                if r2 > 1.0:
                    continue

                nz = math.sqrt(max(0.0, 1.0 - r2))

                # Key light from upper-left; caustic fill from lower-right
                ndotl = clamp(-0.52 * nx - 0.54 * ny + 0.66 * nz)
                fresnel = (1.0 - nz) ** 2.2

                # 2a. Exact 1-cell-thin directional contour rim via 4-neighbor boundary test
                vx_l = vx - 0.5
                vx_r = vx + 0.5
                is_rim = (
                    (vx_l * vx_l + vy * vy) * inv_r2 > 1.0
                    or (vx_r * vx_r + vy * vy) * inv_r2 > 1.0
                    or (vx * vx + vy_up * vy_up) * inv_r2 > 1.0
                    or (vx * vx + vy_dn * vy_dn) * inv_r2 > 1.0
                )
                if is_rim:
                    ch = _contour_glyph(nx, ny)
                    caustic_rim = smoothstep(0.15, 0.90, ny) * smoothstep(-0.2, 0.65, nx)
                    rim_bright = clamp(0.45 + 0.55 * ndotl + 0.42 * caustic_rim)
                    if caustic_rim > 0.38:
                        fg = lerp_rgb(glass_lut[int(rim_bright * g_max)], caustic_lut[c_max], caustic_rim * 0.65)
                    else:
                        fg = glass_lut[int(rim_bright * g_max)]
                    attrs = 1 if (ndotl > 0.28 or caustic_rim > 0.42) else (0 if rim_bright > 0.55 else 2)
                    surf.set_glyph(x, y, ch, fg=fg, attrs=attrs)
                    continue

                # 2b. Curved window-pane specular reflection in upper-left quadrant
                wx = (nx - win_cx) * 1.02 + 0.08 * ny
                wy = (ny - win_cy) * 1.08 - 0.08 * nx
                if abs(wx) <= pane_hw and abs(wy) <= pane_hh and nz > 0.34:
                    if abs(wx) >= mullion_w and abs(wy) >= mullion_w:
                        edge_u = max(abs(wx) / pane_hw, abs(wy) / pane_hh)
                        glint_pulse = 0.5 + 0.5 * math.cos(theta * 3.0 + t * 2.2 + swing_phase)
                        if wx < -pane_hw * 0.35 and wy < -pane_hh * 0.35 and glint_pulse > 0.72:
                            ch = "✦" if glint_pulse > 0.90 else "✧"
                            surf.set_glyph(x, y, ch, fg=spec_lut[s_max], attrs=1)
                        elif edge_u > 0.80:
                            surf.set_glyph(x, y, "▒", fg=spec_lut[int(s_max * 0.52)], attrs=0)
                        elif edge_u > 0.52:
                            surf.set_glyph(x, y, "▓", fg=spec_lut[int(s_max * 0.82)], attrs=1)
                        else:
                            surf.set_glyph(x, y, "█", fg=spec_lut[s_max], attrs=1)
                        continue
                    # Crisp translucent mullion gap between the 4 panes
                    surf.set_glyph(x, y, "·", fg=glass_lut[int(g_max * 0.28)], attrs=2)
                    continue

                # 2c. Rotating equatorial ornate filigree belt (atan2 longitude + latitude)
                lnx = lx * inv_r
                lny = ly * inv_r
                lat = math.asin(clamp(lny, -1.0, 1.0))
                if abs(lat) <= belt_half:
                    lon = math.atan2(lnx, max(0.04, nz)) + spin_phase
                    u = (lon * 3.0 / math.pi) % 1.0
                    du = abs(u - 0.5) * 2.0
                    belt_lit = clamp(0.28 + 0.72 * ndotl + 0.18 * fresnel)
                    fg = gold_lut[int(belt_lit * m_max)]

                    if belt_style == 1:
                        # Left ornament: beaded chevron & starlight lace band
                        if abs(lat) > belt_half * 0.62:
                            ch = "=" if (int(u * 8.0) & 1) == 0 else "-"
                            attrs = 0 if nz > 0.50 else 2
                        elif du < 0.26 and abs(lat) < belt_half * 0.44:
                            ch = "*"
                            attrs = 1 if nz > 0.52 else 0
                        elif du < 0.52:
                            ch = "+" if abs(lat) < belt_half * 0.48 else "·"
                            attrs = 1 if (nz > 0.70 and ndotl > 0.42) else (0 if nz > 0.42 else 2)
                        else:
                            ch = "-" if abs(lat) < belt_half * 0.30 else "·"
                            attrs = 0 if nz > 0.48 else 2
                    elif belt_style == 2:
                        # Right ornament: double-ringed medallion & dot filigree band
                        if abs(lat) > belt_half * 0.62:
                            ch = "═" if (int(u * 6.0) & 1) == 0 else "─"
                            attrs = 0 if nz > 0.52 else 2
                        elif du < 0.24 and abs(lat) < belt_half * 0.46:
                            ch = "◇"
                            attrs = 1 if nz > 0.54 else 0
                        elif du < 0.48:
                            ch = "·" if abs(lat) < belt_half * 0.42 else "*"
                            attrs = 1 if (nz > 0.72 and ndotl > 0.45) else (0 if nz > 0.42 else 2)
                        else:
                            ch = "~" if abs(lat) < belt_half * 0.32 else "+"
                            attrs = 0 if nz > 0.48 else 2
                    else:
                        # Center ornament: classic diamond filigree band
                        if abs(lat) > belt_half * 0.64:
                            ch = "~" if (int(u * 8.0) & 1) == 0 else "-"
                            attrs = 0 if nz > 0.52 else 2
                        elif du < 0.24 and abs(lat) < belt_half * 0.46:
                            ch = "◆"
                            attrs = 1 if nz > 0.55 else 0
                        elif du < 0.46:
                            ch = "◇" if abs(lat) < belt_half * 0.48 else "*"
                            attrs = 1 if (nz > 0.72 and ndotl > 0.45) else (0 if nz > 0.42 else 2)
                        else:
                            ch = "~" if abs(lat) < belt_half * 0.32 else ("*" if du > 0.82 else "-")
                            attrs = 0 if nz > 0.48 else 2
                    surf.set_glyph(x, y, ch, fg=fg, attrs=attrs)
                    continue

                # 2d. Translucent glass interior + luminous lower-arc caustic crescent
                d_caustic = math.hypot((nx - caustic_cx) * 0.78, (ny - caustic_cy) * 1.42)
                caustic_mask = smoothstep(0.55, 0.04, d_caustic) * smoothstep(0.06, 0.44, nz)
                n_wave = value_noise2d(nx * 3.2 + t * 0.45 + spin_off, ny * 3.2 - t * 0.25, 11)
                ripple = 0.5 + 0.5 * math.sin(nx * 9.0 - ny * 7.0 + t * 2.6 + n_wave * 2.4 + swing_phase)
                caustic = caustic_mask * (0.58 + 0.42 * ripple)

                tw_rate = 2.0 + 3.2 * hash2d(x, y, 7)
                tw_phase = hash2d(x, y, 13) * math.tau
                tw = 0.5 + 0.5 * math.sin(t * tw_rate + tw_phase)
                bayer = bayer_row[x & 3]

                if caustic > 0.16:
                    c_dither = clamp(caustic + bayer * 0.18)
                    fg = caustic_lut[int(c_dither * c_max)]
                    if caustic > 0.62 and tw > 0.80:
                        ch = "✦" if tw > 0.93 else "✧"
                        attrs = 1
                    elif caustic > 0.52:
                        ch = "*" if tw > 0.64 else SHADE_BLOCKS[min(3, max(2, int(c_dither * 3.9)))]
                        attrs = 1 if c_dither > 0.74 else 0
                    elif caustic > 0.30:
                        if tw > 0.76:
                            ch = "+" if tw > 0.88 else ":"
                        else:
                            ch = SHADE_BLOCKS[2 if c_dither > 0.42 else 1]
                        attrs = 0
                    else:
                        ch = "·" if tw > 0.68 else "░"
                        attrs = 2
                    surf.set_glyph(x, y, ch, fg=fg, attrs=attrs)
                    continue

                # Translucent hollow interior with Fresnel glass veil & rare Matrix motes
                refract_wave = 0.5 + 0.5 * math.sin(nx * 4.5 + ny * 3.8 - t * 1.15 + spin_off)
                glass_density = fresnel * 0.68 + ndotl * 0.14 + 0.09 * refract_wave
                dithered = clamp(glass_density + bayer * 0.20)

                if dithered > 0.30:
                    idx = 2 if dithered > 0.60 else 1
                    fg = glass_lut[int(clamp(0.18 + dithered * 0.72) * g_max)]
                    attrs = 0 if dithered > 0.52 else 2
                    surf.set_glyph(x, y, SHADE_BLOCKS[idx], fg=fg, attrs=attrs)
                elif tw > 0.93 and hash2d(x, y, 59) > 0.58:
                    ch = "+" if tw > 0.98 else ("·" if tw < 0.955 else ":")
                    fg = glass_lut[int((0.45 + 0.45 * ndotl) * g_max)]
                    surf.set_glyph(x, y, ch, fg=fg, attrs=2)

        # 2e. Sculpted metallic brass crown/cap seated cleanly over north pole
        cap_hc = max(2, min(5, int(round(radius * 0.44))))
        tan_th = math.tan(theta)
        for row_idx, gy in enumerate((cap_top_row, cap_top_row + 1, cap_bot_row)):
            if gy <= 0 or gy >= rows:
                continue
            row_cx = int(round(cx - (cy - gy) * tan_th * 2.0))
            hc = cap_hc + (1 if row_idx == 2 and cap_hc >= 3 else 0)
            for dx_col in range(-hc, hc + 1):
                gx = row_cx + dx_col
                u = dx_col / max(1, hc)
                shade = clamp(0.68 - 0.42 * u + 0.10 * cos_th)
                fg = gold_lut[int(shade * m_max)]
                if row_idx == 0:
                    if dx_col == -hc:
                        ch, attrs = "╔", 1
                    elif dx_col == hc:
                        ch, attrs = "╗", 0
                    elif dx_col == 0:
                        ch, attrs = "╦", 1
                    else:
                        ch = "═"
                        attrs = 1 if dx_col < 0 else 0
                elif row_idx == 1:
                    if dx_col == -hc:
                        ch, attrs = "█", 1
                    elif dx_col == hc:
                        ch, attrs = "║", 2
                    elif dx_col < -hc // 2:
                        ch, attrs = "▓", 1
                    elif dx_col > hc // 2:
                        ch, attrs = "▒", 2 if dx_col == hc - 1 else 0
                    else:
                        ch = "▓" if (dx_col & 1) == 0 else "█"
                        attrs = 0
                else:
                    if dx_col == -hc:
                        ch, attrs = "╚", 0
                    elif dx_col == hc:
                        ch, attrs = "╝", 2
                    elif dx_col == 0:
                        ch, attrs = "╩", 0
                    else:
                        ch = "═" if (dx_col & 1) else "▓"
                        attrs = 0 if dx_col <= 0 else 2
                surf.set_glyph(gx, gy, ch, fg=fg, attrs=attrs)

        # 3. Subtle swinging caustic light pool below bauble
        if show_floor_pool:
            floor_y = int(round(cy + radius + 1.9))
            if 1 < floor_y < rows - 1:
                pool_cx = cx + (0.22 * radius + 0.18 * radius * sin_th) * 2.0
                pool_hw = max(2.2, radius * 0.55)
                px0 = max(1, int(math.floor(pool_cx - pool_hw * 2.0)))
                px1 = min(cols - 2, int(math.ceil(pool_cx + pool_hw * 2.0)))
                for px in range(px0, px1 + 1):
                    pd = abs((px - pool_cx) * 0.5) / pool_hw
                    if pd > 1.0:
                        continue
                    glow = (1.0 - pd * pd) * (0.65 + 0.35 * math.sin(px * 0.8 - t * 2.4 + swing_phase))
                    if glow < 0.24:
                        continue
                    if glow > 0.78:
                        ch, attrs = "✧", 0
                    elif glow > 0.52:
                        ch, attrs = "░", 2
                    else:
                        ch, attrs = "·", 2
                    surf.set_glyph(px, floor_y, ch, fg=caustic_lut[int(glow * c_max)], attrs=attrs)

        return (cx, cy, ax, sin_th, pivot_len, radius)

    def _render(surf: DiffSurface, t: float, _dt: float) -> None:
        surf.clear_back(bg=None)
        cols = surf.cols
        rows = surf.rows
        if cols < 20 or rows < 10:
            return

        rendered: list[tuple[float, float, float, float, float, float]] = []
        if cols >= 66 and rows >= 16:
            # Trio layout: center hangs high; left & right hang lower on longer cords
            radius = clamp(min(rows * 0.23, cols * 0.056), 3.8, 8.8)
            specs = (
                # (ax_frac, cord_frac, swing_amp, swing_freq, swing_phase, spin_speed, spin_off, belt_style, floor_pool)
                (0.215, 0.23, 0.12, 1.24, 1.85, -0.62, 2.1, 1, False),
                (0.500, 0.08, 0.17, 1.65, 0.00, 0.78, 0.0, 0, True),
                (0.785, 0.27, 0.11, 1.16, 3.70, 0.56, 4.3, 2, False),
            )
            for ax_f, c_f, s_amp, s_freq, s_ph, sp_spd, sp_off, b_style, f_pool in specs:
                rendered.append(
                    _draw_bauble(
                        surf, t, cols, rows, cols * ax_f, radius,
                        c_f, s_amp, s_freq, s_ph, sp_spd, sp_off, b_style, f_pool,
                    )
                )
        else:
            # Narrow terminal fallback: single centered bauble
            radius = clamp(min(rows * 0.30, (cols * 0.5) * 0.34), 4.0, 11.2)
            rendered.append(
                _draw_bauble(surf, t, cols, rows, cols * 0.5, radius, 0.12, 0.23, 1.65, 0.0, 0.78, 0.0, 0, True)
            )

        # 4. Gentle two-layer falling snow in open bg=None space behind ornaments
        snow_far_fg = spec_lut[int(s_max * 0.36)]
        snow_mid_fg = spec_lut[int(s_max * 0.82)]
        snow_bright_fg = spec_lut[s_max]
        for sx_f, sy_f, layer, fall_spd, sway_freq, sway_off, idx in snow_seeds:
            sway_amp = 1.6 if layer == 0 else 2.8
            wind_drift = (0.35 if layer == 0 else 0.70) * t
            mx = int((sx_f * cols + wind_drift + math.sin(t * sway_freq + sway_off) * sway_amp) % cols)
            my = int((sy_f * rows + t * fall_spd) % rows)
            if my <= 0 or my >= rows - 1:
                continue
            blocked = False
            for cx, cy, ax, sin_th, pivot_len, radius in rendered:
                dvx = (mx - cx) * 0.5
                dvy = my - cy
                if math.hypot(dvx, dvy) < radius + 1.4:
                    blocked = True
                    break
                if abs(mx - ax) < 3.0 + abs(sin_th) * pivot_len * 2.0 and my <= cy - radius + 1.0:
                    blocked = True
                    break
            if blocked:
                continue

            if layer == 0:
                ch = "·" if (idx & 1) == 0 else "."
                surf.set_glyph(mx, my, ch, fg=snow_far_fg, attrs=2)
            else:
                glint = 0.5 + 0.5 * math.sin(t * 2.4 + sway_off)
                if glint > 0.88:
                    surf.set_glyph(mx, my, "*", fg=snow_bright_fg, attrs=1)
                elif (idx % 3) == 0:
                    surf.set_glyph(mx, my, "∗", fg=snow_mid_fg, attrs=0)
                elif (idx % 3) == 1:
                    surf.set_glyph(mx, my, "+", fg=snow_mid_fg, attrs=0)
                else:
                    surf.set_glyph(mx, my, "·", fg=snow_mid_fg, attrs=0)

        # 5. Sparse floating dust sparkles in quiet open bg=None space
        for sx_f, sy_f, speed, tw_freq, tw_off, glyph_idx in dust_seeds:
            mx = int((sx_f * cols + math.sin(t * 0.42 + tw_off) * 2.2) % cols)
            my = int((sy_f * rows + t * speed) % rows)
            if my <= 0 or my >= rows - 1:
                continue
            # Keep clear of all bauble spheres & cord/cap bounding corridors
            blocked = False
            for cx, cy, ax, sin_th, pivot_len, radius in rendered:
                dvx = (mx - cx) * 0.5
                dvy = my - cy
                if math.hypot(dvx, dvy) < radius + 1.8:
                    blocked = True
                    break
                if abs(mx - ax) < 3.5 + abs(sin_th) * pivot_len * 2.0 and my <= cy - radius + 1.0:
                    blocked = True
                    break
            if blocked:
                continue

            tw = 0.5 + 0.5 * math.sin(t * tw_freq + tw_off)
            if tw < 0.22:
                continue
            if tw > 0.84:
                ch = SPARKLE_GLYPHS[min(len(SPARKLE_GLYPHS) - 1, 3 + (glyph_idx & 1))]
                fg = gold_lut[m_max] if (glyph_idx & 1) == 0 else caustic_lut[c_max]
                attrs = 1
            elif tw > 0.52:
                ch = SPARKLE_GLYPHS[glyph_idx % 4]
                fg = gold_lut[int(m_max * 0.72)] if (glyph_idx % 3) == 0 else glass_lut[int(g_max * 0.72)]
                attrs = 0
            else:
                ch = "·" if (glyph_idx & 1) == 0 else "."
                fg = glass_lut[int(g_max * 0.42)]
                attrs = 2
            surf.set_glyph(mx, my, ch, fg=fg, attrs=attrs)

    return _render


def main() -> None:
    """Run Swinging Glass Bauble Caustics standalone."""
    run_standalone(create_renderer, TITLE, DESCRIPTION, PALETTES)
