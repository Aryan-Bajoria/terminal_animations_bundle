"""Festive Pine and Holly Wreath ANSI character-art animation."""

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
    value_noise2d,
)

SLUG = "wreath"
TITLE = "Festive Pine and Holly Wreath"
DESCRIPTION = (
    "Circular evergreen pine wreath with directional needles, crimson holly berry "
    "clusters, twinkling fairy lights, and a wind-rippled velvet bow."
)
MODALITY = "ANSI Character Art + Shaded Blocks"
PALETTES = ("traditional", "winterberry", "gilded")

_BAYER4: tuple[tuple[float, ...], ...] = (
    (-0.5000, 0.0000, -0.3750, 0.1250),
    (0.2500, -0.2500, 0.3750, -0.1250),
    (-0.3125, 0.1875, -0.4375, 0.0625),
    (0.4375, -0.0625, 0.3125, -0.1875),
)

_PALETTE_SPECS: dict[str, dict[str, list[tuple[int, int, int]]]] = {
    "traditional": {
        "pine": [(10, 44, 24), (22, 108, 48), (48, 166, 78), (154, 224, 148)],
        "berry": [(84, 10, 20), (186, 20, 38), (242, 48, 64), (255, 198, 206)],
        "light": [(168, 98, 22), (248, 196, 68), (255, 248, 214)],
        "snow": [(142, 182, 220), (236, 246, 255)],
    },
    "winterberry": {
        "pine": [(14, 44, 52), (28, 114, 118), (82, 182, 174), (204, 246, 244)],
        "berry": [(86, 14, 54), (190, 32, 96), (246, 86, 142), (255, 214, 236)],
        "light": [(164, 196, 232), (218, 238, 255), (252, 254, 255)],
        "snow": [(148, 212, 252), (240, 250, 255)],
    },
    "gilded": {
        "pine": [(24, 46, 18), (56, 104, 36), (126, 158, 60), (216, 214, 134)],
        "berry": [(102, 42, 14), (176, 48, 30), (238, 146, 44), (255, 238, 182)],
        "light": [(194, 128, 26), (255, 212, 70), (255, 250, 222)],
        "snow": [(228, 192, 108), (255, 246, 214)],
    },
}

_SNOW_GLYPHS = ("·", ".", "*", "❄")


def _directional_needle(ang: float, dx: float, dy: float, seed_val: float) -> str:
    """Choose a directional pine needle glyph aligned with radial bough spray."""
    splay = ang + (seed_val - 0.5) * 0.52
    a = splay % math.pi
    if a < math.pi * 0.14 or a >= math.pi * 0.86:
        if seed_val > 0.62:
            return ">" if dx >= 0.0 else "<"
        return "~" if seed_val < 0.25 else "-"
    if a < math.pi * 0.36:
        return "\\"
    if a < math.pi * 0.64:
        if seed_val > 0.58:
            return "^" if dy < 0.0 else "v"
        return "|"
    return "/"


def _build_scene_cache(cols: int, rows: int) -> dict[str, object]:
    """Precompute circular aspect-compensated wreath geometry for `(cols, rows)`."""
    cx = cols * 0.5
    cy = rows * 0.44
    scale = min(cols * 0.5, float(rows))
    r_out = max(3.2, scale * 0.38)
    r_in = r_out * 0.48
    r_mid = (r_in + r_out) * 0.5

    # Bow anchor nestled along the lower rim of the wreath ring
    bx = cx
    by = cy + r_mid * 1.16
    loop_rx = max(2.8, r_out * 0.42)
    loop_ry = max(1.6, r_out * 0.23)
    tail_len = max(3, int(round(r_out * 0.44)))
    tail_w = 2 if r_out < 10.5 else 3

    x_min = max(1, int(math.floor(cx - r_out * 2.25)))
    x_max = min(cols - 2, int(math.ceil(cx + r_out * 2.25)))
    y_min = max(1, int(math.floor(cy - r_out * 1.2)))
    y_max = min(rows - 2, int(math.ceil(cy + r_out * 1.25)))

    # Pine cells: (x, y, glyph, alt_glyph, lut_norm, base_attrs, is_tip, phase, is_shade)
    pine_cells: list[tuple[int, int, str, str, float, int, bool, float, bool]] = []
    pine_lookup: dict[tuple[int, int], int] = {}
    occupied: set[tuple[int, int]] = set()

    for y in range(y_min, y_max + 1):
        dy = y - cy
        bayer_row = _BAYER4[y & 3]
        for x in range(x_min, x_max + 1):
            dx = (x - cx) * 0.5
            r = math.hypot(dx, dy)
            if r < r_in * 0.72 or r > r_out * 1.22:
                continue

            ang = math.atan2(dy, dx)
            tuft = (
                0.045 * math.cos(ang * 8.0)
                + 0.032 * math.sin(ang * 14.0 - 0.6)
                + 0.05 * (value_noise2d(dx * 0.55 + 7.3, dy * 0.55 + 3.1, seed=19) - 0.5)
            )
            jitter = (hash2d(x, y, 43) - 0.5) * 0.05
            r_eff_in = r_in * (1.0 - tuft * 0.65 + jitter)
            r_eff_out = r_out * (1.0 + tuft + jitter)
            span = max(0.8, r_eff_out - r_eff_in)
            u = (r - r_eff_in) / span
            if u < 0.0 or u > 1.0:
                continue

            core_dist = abs(u - 0.46) / 0.54
            bough_wave = 0.5 + 0.5 * math.sin(ang * 12.0 - u * 3.4)
            depth = clamp(1.0 - core_dist * 0.82 + (bough_wave - 0.5) * 0.34)

            h_val = hash2d(x, y, 71)
            is_tip = core_dist > 0.68
            is_shade = False

            if core_dist < 0.35 and h_val < 0.58:
                dithered = clamp(depth + bayer_row[x & 3] * 0.22)
                s_idx = min(3, max(1, int(dithered * 3.6)))
                ch = SHADE_BLOCKS[s_idx]
                alt_ch = ch
                attrs = 0 if s_idx >= 2 else 2
                is_shade = True
            else:
                out_dir = 1.0 if u >= 0.46 else -1.0
                spray_ang = ang + (0.24 if out_dir > 0 else -0.24)
                ch = _directional_needle(spray_ang, dx * out_dir, dy * out_dir, h_val)
                if is_tip and h_val > 0.72:
                    ch = "※" if h_val > 0.86 else "*"
                    alt_ch = "~" if h_val > 0.86 else ch
                elif is_tip:
                    alt_ch = "*" if ch in ("/", "\\", "^", "v") else ch
                else:
                    alt_ch = ch
                attrs = 2 if depth < 0.36 else 0

            lut_norm = clamp(0.14 + depth * 0.72)
            phase = ang * 2.0 + dx * 0.24
            idx = len(pine_cells)
            pine_cells.append((x, y, ch, alt_ch, lut_norm, attrs, is_tip, phase, is_shade))
            pine_lookup[(x, y)] = idx
            occupied.add((x, y))

    # Reserve bow footprint so holly berries and fairy lights never collide with the bow
    bow_zone: set[tuple[int, int]] = set()
    bow_y_top = int(math.floor(by - loop_ry - 1.2))
    bow_y_bot = min(rows - 1, int(math.ceil(by + tail_len + 1.0)))
    bow_x_half = int(math.ceil(loop_rx * 2.0 + 3.0))
    for yy in range(max(0, bow_y_top), bow_y_bot + 1):
        for xx in range(max(0, int(bx) - bow_x_half), min(cols, int(bx) + bow_x_half + 1)):
            bow_zone.add((xx, yy))
            occupied.add((xx, yy))

    # Holly leaf accents + plump crimson berry clusters around the ring (avoiding bow)
    n_clusters = 9 if r_out >= 11.0 else 7
    berry_cells: list[tuple[int, int, str, float, int, int]] = []  # x, y, ch, norm, attrs, cid
    holly_leaves: list[tuple[int, int, str, int]] = []
    berry_pos: set[tuple[int, int]] = set()

    start_ang = math.pi * 0.72
    end_ang = math.pi * 2.28
    for i in range(n_clusters):
        frac = (i + 0.5) / n_clusters
        ang = start_ang + frac * (end_ang - start_ang)
        rad = r_in + (r_out - r_in) * (0.42 + 0.14 * math.sin(i * 2.1 + 0.4))
        hx = int(round(cx + math.cos(ang) * rad * 2.0))
        hy = int(round(cy + math.sin(ang) * rad))
        if not (1 <= hx < cols - 1 and 1 <= hy < rows - 1):
            continue
        if (hx, hy) in bow_zone:
            continue

        # Flanking holly leaves (♣, ♠, <, >)
        leaf_offsets = ((-2, 0, "<"), (2, 0, ">"), (0, -1, "♣"))
        for ldx, ldy, lch in leaf_offsets:
            lx, ly = hx + ldx, hy + ldy
            if 1 <= lx < cols - 1 and 1 <= ly < rows - 1 and (lx, ly) not in bow_zone:
                holly_leaves.append((lx, ly, lch, 1 if lch == "♣" else 0))

        # Tight 3-berry cluster
        side = 1 if (i & 1) == 0 else -1
        triad = (
            (0, 0, "●", 0.78, 1),
            (side, 0, "●", 0.52, 0),
            (0, 1, "•", 0.62, 0),
        )
        for bdx, bdy, bch, bnorm, battrs in triad:
            bx_c, by_c = hx + bdx, hy + bdy
            if 1 <= bx_c < cols - 1 and 1 <= by_c < rows - 1 and (bx_c, by_c) not in bow_zone:
                berry_cells.append((bx_c, by_c, bch, bnorm, battrs, i))
                berry_pos.add((bx_c, by_c))

    # Fairy light buds + neighboring pine halo cells
    n_lights = 16 if r_out >= 11.0 else 12
    lights: list[tuple[int, int, float, float, list[tuple[int, float]]]] = []
    light_pos: set[tuple[int, int]] = set()
    for i in range(n_lights):
        frac = (i + 0.35) / n_lights
        ang = math.pi * 0.64 + frac * (math.pi * 1.72)
        u_l = 0.25 + 0.52 * hash2d(i, 19, 101)
        rad = r_in + (r_out - r_in) * u_l
        lx = int(round(cx + math.cos(ang) * rad * 2.0))
        ly = int(round(cy + math.sin(ang) * rad))
        if not (1 <= lx < cols - 1 and 1 <= ly < rows - 1):
            continue
        if (lx, ly) in bow_zone or (lx, ly) in berry_pos or (lx, ly) in light_pos:
            continue
        light_pos.add((lx, ly))

        # Find adjacent pine cells for soft warm halo glow
        neighbors: list[tuple[int, float]] = []
        for ny in range(ly - 1, ly + 2):
            for nx in range(lx - 2, lx + 3):
                if (nx, ny) == (lx, ly) or (nx, ny) in berry_pos or (nx, ny) in bow_zone:
                    continue
                p_idx = pine_lookup.get((nx, ny))
                if p_idx is None:
                    continue
                dist = math.hypot((nx - lx) * 0.5, ny - ly)
                if dist <= 1.45:
                    neighbors.append((p_idx, clamp(1.0 - dist / 1.55)))

        freq = 1.85 + 1.15 * hash2d(i, 37, 203)
        phase = hash2d(i, 53, 307) * math.tau
        lights.append((lx, ly, freq, phase, neighbors))

    # Sparse negative-space snow & starlight motes
    n_snow = max(14, min(26, (cols * rows) // 160))
    snow_motes: list[tuple[float, float, float, float, int, str]] = []
    for i in range(n_snow):
        sx0 = hash2d(i, 11, 401) * max(1, cols - 2) + 1.0
        sy0 = hash2d(i, 23, 409) * max(1, rows - 2) + 1.0
        vy = 1.8 + hash2d(i, 31, 419) * 2.2
        phase = hash2d(i, 47, 421) * math.tau
        attrs = 2 if hash2d(i, 59, 431) < 0.62 else 0
        glyph = _SNOW_GLYPHS[int(hash2d(i, 67, 433) * len(_SNOW_GLYPHS)) % len(_SNOW_GLYPHS)]
        snow_motes.append((sx0, sy0, vy, phase, attrs, glyph))

    n_stars = max(10, min(18, (cols * rows) // 220))
    star_motes: list[tuple[int, int, float, float]] = []
    for i in range(n_stars * 3):
        if len(star_motes) >= n_stars:
            break
        sx = int(1 + hash2d(i, 73, 503) * max(1, cols - 2))
        sy = int(1 + hash2d(i, 83, 509) * max(1, rows - 2))
        if (sx, sy) in occupied:
            continue
        # Keep stars at least 1 cell away from wreath needles for crisp negative space
        if any((sx + ox, sy + oy) in pine_lookup for ox in (-1, 0, 1) for oy in (-1, 0, 1)):
            continue
        freq = 1.3 + hash2d(i, 97, 521) * 1.4
        phase = hash2d(i, 103, 523) * math.tau
        star_motes.append((sx, sy, freq, phase))

    return {
        "cols": cols,
        "rows": rows,
        "cx": cx,
        "cy": cy,
        "bx": bx,
        "by": by,
        "loop_rx": loop_rx,
        "loop_ry": loop_ry,
        "tail_len": tail_len,
        "tail_w": tail_w,
        "pine_cells": pine_cells,
        "holly_leaves": holly_leaves,
        "berry_cells": berry_cells,
        "lights": lights,
        "snow_motes": snow_motes,
        "star_motes": star_motes,
    }


def create_renderer(palette: str = PALETTES[0]) -> Callable[[DiffSurface, float, float], None]:
    """Create the 60 FPS ANSI Holly Wreath renderer for the requested palette."""
    spec = _PALETTE_SPECS.get(palette, _PALETTE_SPECS[PALETTES[0]])
    pine_lut = build_oklab_lut(spec["pine"], size=64)
    berry_lut = build_oklab_lut(spec["berry"], size=64)
    light_lut = build_oklab_lut(spec["light"], size=48)
    snow_lut = build_oklab_lut(spec["snow"], size=32)

    pine_max = len(pine_lut) - 1
    berry_max = len(berry_lut) - 1
    light_max = len(light_lut) - 1
    snow_max = len(snow_lut) - 1

    leaf_fg = pine_lut[int(pine_max * 0.42)]
    leaf_bold_fg = pine_lut[int(pine_max * 0.68)]
    warm_glow_fg = light_lut[int(light_max * 0.68)]

    velvet_hi = berry_lut[int(berry_max * 0.86)]
    velvet_mid = berry_lut[int(berry_max * 0.60)]
    velvet_dark = berry_lut[int(berry_max * 0.30)]
    velvet_crease = berry_lut[int(berry_max * 0.14)]

    cache: dict[str, object] = {}

    def _render_bow(surf: DiffSurface, scene: dict[str, object], t: float) -> None:
        bx: float = scene["bx"]  # type: ignore[assignment]
        by: float = scene["by"]  # type: ignore[assignment]
        loop_rx: float = scene["loop_rx"]  # type: ignore[assignment]
        loop_ry: float = scene["loop_ry"]  # type: ignore[assignment]
        tail_len: int = scene["tail_len"]  # type: ignore[assignment]
        tail_w: int = scene["tail_w"]  # type: ignore[assignment]

        cols, rows = surf.cols, surf.rows
        kx = int(round(bx))
        ky = int(round(by))

        # 1. Left & right velvet butterfly loops
        x0 = max(1, int(math.floor(bx - loop_rx * 2.0 - 1)))
        x1 = min(cols - 2, int(math.ceil(bx + loop_rx * 2.0 + 1)))
        y0 = max(1, int(math.floor(by - loop_ry - 1)))
        y1 = min(rows - 2, int(math.ceil(by + loop_ry + 1)))

        for y in range(y0, y1 + 1):
            ly = y - by
            for x in range(x0, x1 + 1):
                lx = (x - bx) * 0.5
                ax = abs(lx)
                if ax < 0.45 or ax > loop_rx:
                    continue
                tx = ax / loop_rx
                flutter = 0.08 * math.sin(t * 2.2 + (0.6 if lx > 0 else -0.6))
                half_h = loop_ry * (0.42 + 0.58 * math.sin(tx * math.pi * 0.88)) * (1.0 + flutter)
                ay = abs(ly)
                if ay > half_h:
                    continue

                if ax > loop_rx - 0.55:
                    ch = ")" if lx > 0 else "("
                    surf.set_glyph(x, y, ch, fg=velvet_hi, attrs=1)
                elif ay > half_h - 0.50:
                    # Directional contour along top & bottom edges of each bow loop
                    if (lx > 0 and ly < 0) or (lx < 0 and ly > 0):
                        ch = "\\" if tx > 0.42 else "/"
                    else:
                        ch = "/" if tx > 0.42 else "\\"
                    surf.set_glyph(x, y, ch, fg=velvet_hi if ly < 0 else velvet_mid, attrs=1 if ly < 0 else 0)
                elif ay < 0.24 * half_h and ax < loop_rx * 0.78:
                    surf.set_glyph(x, y, "▒", fg=velvet_crease, attrs=2)
                else:
                    shimmer = 0.5 + 0.5 * math.sin(tx * 3.1 - t * 2.0)
                    ch = "▓" if shimmer > 0.25 else "▒"
                    fg = velvet_hi if (ly < 0 and shimmer > 0.55) else velvet_mid
                    attrs = 1 if (ly < 0 and shimmer > 0.65) else 0
                    surf.set_glyph(x, y, ch, fg=fg, attrs=attrs)

        # 2. Central sculpted velvet knot (▓█▓)
        for dx_k, ch_k, fg_k in ((-1, "▓", velvet_mid), (0, "█", velvet_hi), (1, "▓", velvet_mid)):
            surf.set_glyph(kx + dx_k, ky, ch_k, fg=fg_k, attrs=1)
        if loop_ry >= 1.8:
            for dx_k, ch_k, fg_k in ((-1, "▒", velvet_mid), (0, "▓", velvet_hi), (1, "▒", velvet_mid)):
                surf.set_glyph(kx + dx_k, ky - 1, ch_k, fg=fg_k, attrs=1)
                surf.set_glyph(kx + dx_k, ky + 1, ch_k, fg=velvet_dark, attrs=0)

        # 3. Two notched ribbon tails rippling under travelling sine wind wave sin(y*k - t*w)
        k_wave = 0.82
        w_wave = 3.4
        for dy_i in range(1, tail_len + 1):
            ty = ky + dy_i
            if ty >= rows - 1:
                break
            p = dy_i / tail_len
            is_tip = dy_i == tail_len

            for side, phase_off in ((-1.0, 0.0), (1.0, 0.75)):
                wave = math.sin(ty * k_wave - t * w_wave + phase_off)
                slope = math.cos(ty * k_wave - t * w_wave + phase_off)
                amp = 0.42 + 0.62 * p
                center_x = bx + side * (1.25 + p * loop_rx * 0.78) + wave * amp * 1.35
                cx_i = int(round(center_x))
                edge_ch = "\\" if slope > 0.3 else ("/" if slope < -0.3 else ("\\" if side > 0 else "/"))
                sheen = 0.5 + 0.5 * slope
                fg_body = velvet_hi if sheen > 0.68 else (velvet_mid if sheen > 0.28 else velvet_dark)
                attrs_body = 1 if sheen > 0.72 else 0

                if tail_w >= 3:
                    cols_tail = (cx_i - 1, cx_i, cx_i + 1)
                    if is_tip:
                        surf.set_glyph(cols_tail[0], ty, "\\", fg=fg_body, attrs=1)
                        surf.set_glyph(cols_tail[1], ty, "v", fg=velvet_dark, attrs=0)
                        surf.set_glyph(cols_tail[2], ty, "/", fg=fg_body, attrs=1)
                    else:
                        surf.set_glyph(cols_tail[0], ty, edge_ch, fg=velvet_mid, attrs=0)
                        surf.set_glyph(cols_tail[1], ty, "▓" if sheen > 0.32 else "▒", fg=fg_body, attrs=attrs_body)
                        surf.set_glyph(cols_tail[2], ty, edge_ch, fg=velvet_mid, attrs=0)
                else:
                    if is_tip:
                        surf.set_glyph(cx_i, ty, "\\", fg=fg_body, attrs=1)
                        surf.set_glyph(cx_i + 1, ty, "/", fg=fg_body, attrs=1)
                    else:
                        surf.set_glyph(cx_i, ty, "▓" if sheen > 0.35 else "▒", fg=fg_body, attrs=attrs_body)
                        surf.set_glyph(cx_i + 1, ty, edge_ch, fg=velvet_mid, attrs=0)

    def _render(surf: DiffSurface, t: float, _dt: float) -> None:
        surf.clear_back(bg=None)
        cols, rows = surf.cols, surf.rows
        if cache.get("cols") != cols or cache.get("rows") != rows:
            cache.clear()
            cache.update(_build_scene_cache(cols, rows))

        pine_cells: list[tuple[int, int, str, str, float, int, bool, float, bool]] = cache["pine_cells"]  # type: ignore[assignment]
        holly_leaves: list[tuple[int, int, str, int]] = cache["holly_leaves"]  # type: ignore[assignment]
        berry_cells: list[tuple[int, int, str, float, int, int]] = cache["berry_cells"]  # type: ignore[assignment]
        lights: list[tuple[int, int, float, float, list[tuple[int, float]]]] = cache["lights"]  # type: ignore[assignment]
        snow_motes: list[tuple[float, float, float, float, int, str]] = cache["snow_motes"]  # type: ignore[assignment]
        star_motes: list[tuple[int, int, float, float]] = cache["star_motes"]  # type: ignore[assignment]

        # Layer 1: Sparse drifting snow & twinkling background starlight in quiet open space
        for sx0, sy0, vy, phase, s_attrs, s_glyph in snow_motes:
            sy = int(1 + (sy0 + t * vy) % max(1, rows - 2))
            sx = int(round(sx0 + math.sin(t * 1.15 + phase) * 1.6)) % max(1, cols - 2)
            if sx <= 0:
                sx = 1
            if surf.back[sy][sx][0] == " ":
                s_fg = snow_lut[int((0.4 + 0.55 * (0.5 + 0.5 * math.sin(t + phase))) * snow_max)]
                surf.set_glyph(sx, sy, s_glyph, fg=s_fg, attrs=s_attrs)

        for sx, sy, freq, phase in star_motes:
            tw = 0.5 + 0.5 * math.sin(t * freq + phase)
            if tw < 0.16:
                continue
            sp_idx = min(len(SPARKLE_GLYPHS) - 1, int(tw * (len(SPARKLE_GLYPHS) - 0.1)))
            s_attrs = 1 if tw > 0.78 else (2 if tw < 0.42 else 0)
            s_fg = light_lut[int(tw * light_max)]
            surf.set_glyph(sx, sy, SPARKLE_GLYPHS[sp_idx], fg=s_fg, attrs=s_attrs)

        # Layer 2: Accumulate warm fairy-light halo glow onto neighboring pine cells
        halo_boost: dict[int, float] = {}
        bulb_states: list[tuple[int, int, float]] = []
        for lx, ly, freq, phase, neighbors in lights:
            tw = 0.5 + 0.5 * math.sin(t * freq + phase)
            glow = tw * tw
            bulb_states.append((lx, ly, glow))
            if glow > 0.30:
                for p_idx, weight in neighbors:
                    amt = glow * weight
                    if amt > halo_boost.get(p_idx, 0.0):
                        halo_boost[p_idx] = amt

        # Layer 3: Evergreen pine torus with wind-shimmer tips & warm halo tinting
        wind_t = t * 2.35
        for idx, (x, y, ch, alt_ch, lut_norm, base_attrs, is_tip, phase, is_shade) in enumerate(pine_cells):
            norm = lut_norm
            attrs = base_attrs
            glyph = ch
            if is_tip:
                breeze = 0.5 + 0.5 * math.sin(phase - wind_t)
                norm = clamp(norm + (breeze - 0.45) * 0.24)
                if breeze > 0.80:
                    attrs = 1
                    glyph = alt_ch
                elif breeze < 0.26:
                    attrs = 2

            fg = pine_lut[int(norm * pine_max)]
            g_amt = halo_boost.get(idx, 0.0)
            if g_amt > 0.0:
                fg = lerp_rgb(fg, warm_glow_fg, clamp(g_amt * 0.62))
                if g_amt > 0.62 and not is_tip and is_shade:
                    glyph = "░"
                    attrs = 2

            surf.set_glyph(x, y, glyph, fg=fg, attrs=attrs)

        # Layer 4: Holly leaves & plump crimson holly berry clusters
        for lx, ly, lch, lattrs in holly_leaves:
            surf.set_glyph(lx, ly, lch, fg=leaf_bold_fg if lattrs else leaf_fg, attrs=lattrs)

        for bx_c, by_c, bch, bnorm, battrs, cid in berry_cells:
            glint = 0.5 + 0.5 * math.sin(t * 2.2 + cid * 1.85)
            norm = bnorm
            attrs = battrs
            glyph = bch
            if bch == "●" and battrs == 1 and glint > 0.86:
                norm = 0.96
            elif bch == "•" and glint > 0.75:
                glyph = "o"
                attrs = 1
            surf.set_glyph(bx_c, by_c, glyph, fg=berry_lut[int(norm * berry_max)], attrs=attrs)

        # Layer 5: Twinkling fairy-light buds
        for lx, ly, glow in bulb_states:
            if glow > 0.78:
                ch = "✦"
                attrs = 1
            elif glow > 0.48:
                ch = "✧"
                attrs = 1
            elif glow > 0.22:
                ch = "*"
                attrs = 0
            else:
                ch = "+"
                attrs = 2
            surf.set_glyph(lx, ly, ch, fg=light_lut[int(clamp(glow) * light_max)], attrs=attrs)

        # Layer 6: Sculpted velvet bow & wind-rippled notched ribbon tails
        _render_bow(surf, cache, t)

    return _render


def main() -> None:
    """Run the Festive Pine and Holly Wreath animation standalone."""
    run_standalone(create_renderer, TITLE, DESCRIPTION, PALETTES)
