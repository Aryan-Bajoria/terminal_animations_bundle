#!/usr/bin/env python3
"""Structural Bridge Truss & Load-Path Stress FEA ANSI terminal animation."""

from __future__ import annotations

import math
from typing import Callable

from engineering_bundle.engine import (
    BAYER4,
    SHADE_BLOCKS,
    SPARKLE_GLYPHS,
    Color,
    DiffSurface,
    build_oklab_lut,
    clamp,
    hash2d,
    lerp_rgb,
    run_standalone,
    smoothstep,
)

SLUG = "truss"
TITLE = "Structural Bridge Truss & Load-Path Stress"
DESCRIPTION = (
    "Multi-bay Pratt bridge truss FEA simulation with rolling live load, "
    "elastic deflection, and OKLab stress-ramped force-flow pulses"
)
MODALITY = "ANSI Character Art + Shaded Blocks"
PALETTES = ("fea", "blueprint", "monolith")

_PALETTE_STOPS: dict[str, dict[str, list[tuple[int, int, int]]]] = {
    "fea": {
        "comp": [(88, 24, 30), (192, 46, 38), (244, 134, 36), (255, 222, 128)],
        "tens": [(18, 62, 78), (28, 146, 184), (56, 222, 168), (206, 255, 228)],
        "steel": [(58, 68, 82), (104, 122, 142), (168, 186, 206), (228, 238, 248)],
        "pier": [(48, 54, 64), (84, 92, 106), (128, 138, 152), (178, 188, 200)],
        "load": [(198, 136, 48), (246, 194, 72), (255, 238, 156), (255, 250, 224)],
    },
    "blueprint": {
        "comp": [(64, 34, 98), (164, 56, 134), (240, 114, 94), (255, 220, 182)],
        "tens": [(22, 48, 104), (42, 124, 218), (102, 220, 252), (234, 250, 255)],
        "steel": [(38, 68, 118), (72, 128, 194), (138, 192, 242), (220, 240, 255)],
        "pier": [(30, 52, 90), (58, 92, 144), (96, 140, 196), (154, 194, 238)],
        "load": [(142, 178, 228), (198, 228, 255), (255, 234, 158), (255, 252, 226)],
    },
    "monolith": {
        "comp": [(68, 44, 30), (166, 98, 44), (238, 182, 74), (255, 244, 212)],
        "tens": [(46, 58, 66), (98, 134, 148), (172, 218, 222), (238, 250, 252)],
        "steel": [(50, 52, 58), (98, 102, 110), (160, 166, 176), (224, 228, 236)],
        "pier": [(42, 44, 48), (78, 82, 88), (120, 126, 134), (168, 174, 184)],
        "load": [(164, 152, 126), (222, 206, 162), (255, 240, 190), (255, 252, 236)],
    },
}


def _beam_deflection(s: float, u: float) -> float:
    """Normalized Euler-Bernoulli simply-supported beam deflection at s in [0, 1] for load at u."""
    s = clamp(s, 0.0, 1.0)
    u = clamp(u, 0.02, 0.98)
    b = 1.0 - u
    if s <= u:
        w = b * s * (1.0 - b * b - s * s)
    else:
        sx = 1.0 - s
        w = u * sx * (1.0 - u * u - sx * sx)
    # Peak at s=0.5, u=0.5 is 0.125; add light dead-load parabolic sag
    live_norm = clamp(w / 0.125, 0.0, 1.15)
    dead_sag = 0.14 * (4.0 * s * (1.0 - s))
    return live_norm + dead_sag


def _solve_pratt_truss(
    n_bays: int,
    h_phys: float,
    u_load: float,
    p_live: float = 1.0,
    p_dead: float = 0.11,
) -> tuple[float, float, dict[tuple[str, int], float]]:
    """Compute exact axial member forces (+ tension, - compression) for an even-bay Pratt truss."""
    # Nodal vertical downward loads P[0..n_bays]
    loads = [p_dead * 0.5 if (i == 0 or i == n_bays) else p_dead for i in range(n_bays + 1)]
    u_bay = clamp(u_load, 0.0, 1.0) * n_bays
    k = min(n_bays - 1, max(0, int(u_bay)))
    frac = u_bay - k
    loads[k] += p_live * (1.0 - frac)
    loads[k + 1] += p_live * frac

    r_a = sum(loads[i] * (1.0 - i / n_bays) for i in range(n_bays + 1))
    r_b = sum(loads[i] * (i / n_bays) for i in range(n_bays + 1))

    diag_len = math.hypot(1.0, h_phys)
    cos_t = 1.0 / diag_len
    sin_t = h_phys / diag_len

    forces: dict[tuple[str, int], float] = {}
    mid = n_bays // 2

    # March inward from left support B_0 to midspan
    f_end_l = -(r_a - loads[0]) / sin_t
    forces[("end_l", 0)] = f_end_l
    f_bot = -f_end_l * cos_t
    forces[("bot", 0)] = f_bot

    f_v1 = loads[1]
    forces[("vert", 1)] = f_v1
    forces[("bot", 1)] = f_bot

    f_diag = -(f_end_l * sin_t + f_v1) / sin_t
    forces[("diag_l", 1)] = f_diag
    f_top = f_end_l * cos_t - f_diag * cos_t
    forces[("top", 1)] = f_top

    for i in range(2, mid):
        f_v = loads[i] - f_diag * sin_t
        forces[("vert", i)] = f_v
        f_bot = f_bot + f_diag * cos_t
        forces[("bot", i)] = f_bot
        f_diag = -f_v / sin_t
        forces[("diag_l", i)] = f_diag
        f_top = f_top - f_diag * cos_t
        forces[("top", i)] = f_top

    # Center vertical carries minor upper wind/roof dead tie load or near-zero
    forces[("vert", mid)] = -0.04

    # March inward from right support B_N to midspan (mirrored)
    f_end_r = -(r_b - loads[n_bays]) / sin_t
    forces[("end_r", n_bays - 1)] = f_end_r
    f_bot_r = -f_end_r * cos_t
    forces[("bot", n_bays - 1)] = f_bot_r

    f_vn = loads[n_bays - 1]
    forces[("vert", n_bays - 1)] = f_vn
    forces[("bot", n_bays - 2)] = f_bot_r

    f_diag_r = -(f_end_r * sin_t + f_vn) / sin_t
    forces[("diag_r", n_bays - 1)] = f_diag_r
    f_top_r = f_end_r * cos_t - f_diag_r * cos_t
    forces[("top", n_bays - 2)] = f_top_r

    for j in range(2, mid):
        idx = n_bays - j
        f_v = loads[idx] - f_diag_r * sin_t
        forces[("vert", idx)] = f_v
        f_bot_r = f_bot_r + f_diag_r * cos_t
        forces[("bot", idx - 1)] = f_bot_r
        f_diag_r = -f_v / sin_t
        forces[("diag_r", idx)] = f_diag_r
        f_top_r = f_top_r - f_diag_r * cos_t
        forces[("top", idx - 1)] = f_top_r

    return r_a, r_b, forces


def _build_layout(cols: int, rows: int) -> dict[str, object]:
    """Compute responsive truss geometry & cached pier texture for (cols, rows)."""
    n_bays = 8 if cols >= 96 else 6
    pier_w = 5 if cols >= 96 else 4
    margin_x = 3 if cols >= 96 else 2

    avail_span = max(n_bays * 4, cols - 2 * (margin_x + pier_w))
    bay_w = max(4, avail_span // n_bays)
    span = bay_w * n_bays
    left_x = max(pier_w + 1, (cols - span) // 2)
    right_x = left_x + span

    deck_y = min(rows - 6, max(9, int(rows * 0.61)))
    truss_h = max(4, min(11, int(rows * 0.28)))
    top_y = max(3, deck_y - truss_h)
    truss_h = deck_y - top_y

    pier_top_y = deck_y + 2
    pier_bot_y = min(rows - 3, pier_top_y + max(3, int(rows * 0.21)))

    # Aspect-compensated physical truss height relative to 1 bay width
    h_phys = truss_h / max(1.0, bay_w * 0.5)
    max_sag = 1.35 if rows >= 30 else 0.95

    # Reference midspan chord force for fixed physical stress scaling
    _, _, ref_forces = _solve_pratt_truss(n_bays, h_phys, 0.5)
    f_ref = max(0.5, max(abs(v) for v in ref_forces.values()))

    # Precompute static abutment pier block cells (glyph, shade_t, attrs)
    pier_cells: list[tuple[int, int, str, float, int]] = []
    for side, anchor_x in ((-1, left_x), (1, right_x)):
        px_start = anchor_x - pier_w + 1 if side == -1 else anchor_x
        px_end = anchor_x + 1 if side == -1 else anchor_x + pier_w
        for py in range(pier_top_y, pier_bot_y + 1):
            depth_t = (py - pier_top_y) / max(1, pier_bot_y - pier_top_y)
            # Step footing outward near bottom
            extra = 1 if depth_t > 0.72 else 0
            x_lo = max(1, px_start - (extra if side == -1 else 0))
            x_hi = min(cols - 1, px_end + (extra if side == 1 else 0))
            for px in range(x_lo, x_hi):
                edge_dist = min(px - x_lo, x_hi - 1 - px)
                noise = hash2d(px, py, 19)
                density = clamp(0.88 - depth_t * 0.26 - (0.14 if edge_dist == 0 else 0.0) + (noise - 0.5) * 0.22)
                dithered = clamp(density + BAYER4[py & 3][px & 3] * 0.20)
                idx = min(4, max(1, int(dithered * 4.99)))
                attrs = 0 if dithered > 0.48 else 2
                pier_cells.append((px, py, SHADE_BLOCKS[idx], dithered, attrs))

    return {
        "cols": cols,
        "rows": rows,
        "n_bays": n_bays,
        "bay_w": bay_w,
        "span": span,
        "left_x": left_x,
        "right_x": right_x,
        "deck_y": deck_y,
        "top_y": top_y,
        "truss_h": truss_h,
        "h_phys": h_phys,
        "pier_w": pier_w,
        "pier_top_y": pier_top_y,
        "pier_bot_y": pier_bot_y,
        "max_sag": max_sag,
        "f_ref": f_ref,
        "pier_cells": pier_cells,
    }


def create_renderer(palette: str = PALETTES[0]) -> Callable[[DiffSurface, float, float], None]:
    """Create a stateful 60 FPS ANSI FEA bridge truss renderer for the chosen palette."""
    stops = _PALETTE_STOPS.get(palette, _PALETTE_STOPS[PALETTES[0]])
    comp_lut = build_oklab_lut(stops["comp"], size=64)
    tens_lut = build_oklab_lut(stops["tens"], size=64)
    steel_lut = build_oklab_lut(stops["steel"], size=48)
    pier_lut = build_oklab_lut(stops["pier"], size=48)
    load_lut = build_oklab_lut(stops["load"], size=48)

    comp_max = len(comp_lut) - 1
    tens_max = len(tens_lut) - 1
    steel_max = len(steel_lut) - 1
    pier_max = len(pier_lut) - 1
    load_max = len(load_lut) - 1

    dim_steel = steel_lut[int(steel_max * 0.25)]
    mid_steel = steel_lut[int(steel_max * 0.58)]
    hi_steel = steel_lut[-1]
    load_head = load_lut[-1]
    load_mid = load_lut[int(load_max * 0.62)]

    layout_cache: dict[str, object] = {}

    def _stress_style(norm_force: float) -> tuple[Color, int, float]:
        """Map signed normalized axial force [-1, 1] to (OKLab fg, attrs, |stress|)."""
        mag = clamp(abs(norm_force))
        if mag < 0.055:
            return dim_steel, 2, mag
        if norm_force < 0.0:
            idx = int(clamp(0.18 + mag * 0.82) * comp_max)
            attrs = 1 if mag > 0.62 else (0 if mag > 0.20 else 2)
            return comp_lut[idx], attrs, mag
        idx = int(clamp(0.18 + mag * 0.82) * tens_max)
        attrs = 1 if mag > 0.62 else (0 if mag > 0.20 else 2)
        return tens_lut[idx], attrs, mag

    def _member_points(x0: int, y0: int, x1: int, y1: int) -> list[tuple[int, int]]:
        """Generate crisp 1-cell-thin Bresenham coordinates connecting (x0, y0) to (x1, y1)."""
        pts: list[tuple[int, int]] = []
        dx = abs(x1 - x0)
        dy = -abs(y1 - y0)
        sx = 1 if x0 < x1 else -1
        sy = 1 if y0 < y1 else -1
        err = dx + dy
        x, y = x0, y0
        while True:
            pts.append((x, y))
            if x == x1 and y == y1:
                break
            e2 = 2 * err
            if e2 >= dy:
                err += dy
                x += sx
            if e2 <= dx:
                err += dx
                y += sy
        return pts

    def _draw_member(
        surf: DiffSurface,
        x0: int,
        y0: int,
        x1: int,
        y1: int,
        norm_force: float,
        flow_dir: int,
        t: float,
        seed: int,
        kind: str,
    ) -> None:
        """Render a structural strut with OKLab stress ramp, Bayer blocks, and force-flow pulses."""
        base_fg, base_attrs, mag = _stress_style(norm_force)
        is_comp = norm_force < 0.0
        lut = comp_lut if is_comp else tens_lut
        lut_max = comp_max if is_comp else tens_max

        dx_c = x1 - x0
        dy_c = y1 - y0
        pts = _member_points(x0, y0, x1, y1)
        n_pts = max(1, len(pts) - 1)

        # Single crisp force-flow pulse per active member so truss silhouette stays sharp
        has_pulse = mag > 0.16
        pulse_speed = (0.55 + 0.95 * mag) * (1 if flow_dir >= 0 else -1)
        phase_off = (seed * 0.37) % 1.0
        p1 = (t * pulse_speed + phase_off) % 1.0

        # Select directional pulse arrow
        if kind == "horiz":
            arrow = "▸" if flow_dir >= 0 else "◂"
        elif kind == "vert":
            arrow = "▾" if flow_dir >= 0 else "▴"
        else:
            if abs(dx_c) >= abs(dy_c) * 1.4:
                arrow = "▸" if (dx_c * flow_dir) >= 0 else "◂"
            else:
                arrow = "▾" if (dy_c * flow_dir) >= 0 else "▴"

        # Base directional structural glyph
        if kind == "horiz":
            base_glyph = "─"
        elif kind == "vert":
            base_glyph = "│"
        else:
            base_glyph = "\\" if (dx_c * dy_c) > 0 else "/"

        for idx_pt, (px, py) in enumerate(pts):
            s = idx_pt / n_pts
            dp = abs(s - p1)
            dp = min(dp, 1.0 - dp)

            glyph = base_glyph
            fg = base_fg
            attrs = base_attrs

            if has_pulse and dp < 0.065:
                glyph = arrow if mag > 0.25 else "✦"
                fg = lut[min(lut_max, int(clamp(0.78 + mag * 0.22) * lut_max))]
                attrs = 1
            elif has_pulse and dp < 0.16:
                # Glowing energy wake preserving structural line direction
                fg = lut[min(lut_max, int(clamp(0.58 + mag * 0.36) * lut_max))]
                attrs = 1 if mag > 0.48 else 0
            elif mag > 0.66:
                # High-stress selective shaded blocks via 4x4 Bayer dithering
                bayer = BAYER4[py & 3][px & 3]
                if is_comp and (mag + bayer * 0.28) > 0.78:
                    glyph = "▓" if mag > 0.85 else "▒"
                elif (not is_comp) and kind == "horiz" and (mag + bayer * 0.24) > 0.76:
                    glyph = "▒" if mag > 0.85 else "═"

            surf.set_glyph(px, py, glyph, fg=fg, attrs=attrs)

    def _render(surf: DiffSurface, t: float, _dt: float) -> None:
        surf.clear_back(bg=None)
        cols, rows = surf.cols, surf.rows

        if not layout_cache or layout_cache.get("cols") != cols or layout_cache.get("rows") != rows:
            layout_cache.clear()
            layout_cache.update(_build_layout(cols, rows))

        n_bays: int = layout_cache["n_bays"]  # type: ignore[assignment]
        bay_w: int = layout_cache["bay_w"]  # type: ignore[assignment]
        span: int = layout_cache["span"]  # type: ignore[assignment]
        left_x: int = layout_cache["left_x"]  # type: ignore[assignment]
        right_x: int = layout_cache["right_x"]  # type: ignore[assignment]
        deck_y: int = layout_cache["deck_y"]  # type: ignore[assignment]
        top_y: int = layout_cache["top_y"]  # type: ignore[assignment]
        h_phys: float = layout_cache["h_phys"]  # type: ignore[assignment]
        pier_w: int = layout_cache["pier_w"]  # type: ignore[assignment]
        pier_top_y: int = layout_cache["pier_top_y"]  # type: ignore[assignment]
        pier_bot_y: int = layout_cache["pier_bot_y"]  # type: ignore[assignment]
        max_sag: float = layout_cache["max_sag"]  # type: ignore[assignment]
        f_ref: float = layout_cache["f_ref"]  # type: ignore[assignment]
        pier_cells: list[tuple[int, int, str, float, int]] = layout_cache["pier_cells"]  # type: ignore[assignment]

        # Smooth reciprocating live load position across span [0.08 .. 0.92]
        # Phase offset starts sweep moving toward midspan within the first 1.5s
        u_load = 0.50 - 0.42 * math.cos(t * 0.68 + 0.72)
        load_x_f = left_x + u_load * span
        load_x = int(round(load_x_f))

        # Subtle dynamic bridge micro-oscillation proportional to trolley speed
        speed_norm = abs(math.sin(t * 0.68 + 0.72))
        vib = 0.045 * speed_norm * math.sin(t * 14.0)

        # Solve real-time Pratt truss axial forces
        r_a, r_b, forces = _solve_pratt_truss(n_bays, h_phys, u_load)
        total_load = max(0.01, r_a + r_b)
        ra_share = r_a / total_load
        rb_share = r_b / total_load

        # Compute deflected integer joint coordinates so every member lands cleanly on its gusset
        bot_nodes: list[tuple[int, int]] = []
        top_nodes: list[tuple[int, int]] = []
        for i in range(n_bays + 1):
            nx = left_x + i * bay_w
            s = i / n_bays
            sag = _beam_deflection(s, u_load) * max_sag
            if 0 < i < n_bays:
                sag += vib * math.sin(math.pi * s)
            bot_nodes.append((nx, int(round(deck_y + sag))))
            top_nodes.append((nx, int(round(top_y + sag * 0.90))))

        # Layer 1: Sparse unloaded neutral-axis datum (clear of trolley) + abutment piers
        for x in range(left_x + 3, right_x - 2, 4):
            if abs(x - load_x) > 5:
                surf.set_glyph(x, deck_y, "·", fg=dim_steel, attrs=2)

        for px, py, ch, density, attrs in pier_cells:
            # Cap stones warm slightly under higher support reaction
            is_left = px <= left_x + 1
            share = ra_share if is_left else rb_share
            base_c = pier_lut[int(density * pier_max)]
            if py == pier_top_y:
                warm_c = comp_lut[int(clamp(share) * comp_max)]
                fg = lerp_rgb(base_c, warm_c, clamp(share * 0.65))
                surf.set_glyph(px, py, ch, fg=fg, attrs=0)
            else:
                surf.set_glyph(px, py, ch, fg=base_c, attrs=attrs)

        # Bearing plates & pin / roller supports at abutments
        left_plate_fg = lerp_rgb(mid_steel, comp_lut[int(clamp(ra_share * 1.1) * comp_max)], 0.55)
        right_plate_fg = lerp_rgb(mid_steel, comp_lut[int(clamp(rb_share * 1.1) * comp_max)], 0.55)

        surf.draw_text(left_x - pier_w + 1, pier_top_y - 1, "═" * pier_w, fg=dim_steel, attrs=0)
        surf.set_glyph(left_x, deck_y + 1, "△", fg=left_plate_fg, attrs=1)
        surf.set_glyph(left_x - 1, deck_y + 1, "═", fg=dim_steel, attrs=2)
        surf.set_glyph(left_x + 1, deck_y + 1, "═", fg=dim_steel, attrs=2)

        surf.draw_text(right_x, pier_top_y - 1, "═" * pier_w, fg=dim_steel, attrs=0)
        surf.set_glyph(right_x, deck_y + 1, "△", fg=right_plate_fg, attrs=1)
        surf.set_glyph(right_x + 1, deck_y + 1, "◎", fg=right_plate_fg, attrs=0)
        if right_x - 1 > left_x:
            surf.set_glyph(right_x - 1, deck_y + 1, "◎", fg=right_plate_fg, attrs=0)

        # Upward support reaction indicators along pier faces
        ra_y = pier_top_y + 1
        if ra_y <= pier_bot_y:
            ra_txt = f"▴R1 {int(round(ra_share * 100)):2d}%"
            rb_txt = f"R2 {int(round(rb_share * 100)):2d}%▴"
            if left_x + 2 + len(ra_txt) < right_x - len(rb_txt) - 2:
                surf.draw_text(left_x + 2, ra_y, ra_txt, fg=left_plate_fg, attrs=1 if ra_share > 0.55 else 2)
                surf.draw_text(right_x - 1 - len(rb_txt), ra_y, rb_txt, fg=right_plate_fg, attrs=1 if rb_share > 0.55 else 2)

        # Subtle chasm water/ground datum ticks far below bridge (quiet & dim)
        if pier_bot_y + 1 < rows - 2:
            water_y = pier_bot_y
            for wx in range(left_x + 3, right_x - 2, 7):
                phase = math.sin(t * 1.4 + wx * 0.25)
                if phase > 0.25:
                    surf.set_glyph(wx, water_y, "~", fg=dim_steel, attrs=2)

        # Layer 2: Truss members (flow direction radiates from load toward supports)
        inv_ref = 1.0 / f_ref
        mid = n_bays // 2

        # Bottom tension chords
        for i in range(n_bays):
            x0, y0 = bot_nodes[i]
            x1, y1 = bot_nodes[i + 1]
            cx_mid = (x0 + x1) * 0.5
            flow_dir = -1 if cx_mid < load_x_f else 1
            _draw_member(
                surf, x0, y0, x1, y1,
                forces[("bot", i)] * inv_ref,
                flow_dir, t, seed=10 + i, kind="horiz",
            )

        # Top compression chords
        for i in range(1, n_bays - 1):
            x0, y0 = top_nodes[i]
            x1, y1 = top_nodes[i + 1]
            cx_mid = (x0 + x1) * 0.5
            flow_dir = -1 if cx_mid < load_x_f else 1
            _draw_member(
                surf, x0, y0, x1, y1,
                forces[("top", i)] * inv_ref,
                flow_dir, t, seed=30 + i, kind="horiz",
            )

        # Inclined end posts (push down/out into abutments)
        _draw_member(
            surf, top_nodes[1][0], top_nodes[1][1], bot_nodes[0][0], bot_nodes[0][1],
            forces[("end_l", 0)] * inv_ref, 1, t, seed=51, kind="diag",
        )
        _draw_member(
            surf, top_nodes[n_bays - 1][0], top_nodes[n_bays - 1][1],
            bot_nodes[n_bays][0], bot_nodes[n_bays][1],
            forces[("end_r", n_bays - 1)] * inv_ref, 1, t, seed=52, kind="diag",
        )

        # Vertical posts
        for i in range(1, n_bays):
            bx, by = bot_nodes[i]
            tx, ty = top_nodes[i]
            f_v = forces[("vert", i)] * inv_ref
            # Compression pushes down (+1), tension hangers pull up (-1)
            flow_dir = 1 if f_v < 0.0 else -1
            _draw_member(surf, tx, ty, bx, by, f_v, flow_dir, t, seed=70 + i, kind="vert")

        # Pratt web diagonals (left half: T_i -> B_{i+1}; right half: T_i -> B_{i-1})
        for i in range(1, mid):
            tx, ty = top_nodes[i]
            bx, by = bot_nodes[i + 1]
            f_d = forces[("diag_l", i)] * inv_ref
            flow_dir = -1 if f_d >= 0.0 else 1
            _draw_member(surf, tx, ty, bx, by, f_d, flow_dir, t, seed=90 + i, kind="diag")

        for i in range(mid + 1, n_bays):
            tx, ty = top_nodes[i]
            bx, by = bot_nodes[i - 1]
            f_d = forces[("diag_r", i)] * inv_ref
            flow_dir = -1 if f_d >= 0.0 else 1
            _draw_member(surf, tx, ty, bx, by, f_d, flow_dir, t, seed=110 + i, kind="diag")

        # Layer 3: Gusset joint nodes (◎, ●, ◆) colored by peak incident stress
        for i in range(n_bays + 1):
            bx, by = bot_nodes[i]
            incident: list[float] = []
            if i < n_bays:
                incident.append(forces[("bot", i)] * inv_ref)
            if i > 0:
                incident.append(forces[("bot", i - 1)] * inv_ref)
            if 0 < i < n_bays:
                incident.append(forces[("vert", i)] * inv_ref)
            if i == 0:
                incident.append(forces[("end_l", 0)] * inv_ref)
            elif i == n_bays:
                incident.append(forces[("end_r", n_bays - 1)] * inv_ref)
            peak = max(incident, key=abs) if incident else 0.0
            fg, attrs, mag = _stress_style(peak)
            if i == 0 or i == n_bays:
                node_ch = "◆"
                attrs = 1
            elif mag > 0.65:
                node_ch = "●"
                attrs = 1
            else:
                node_ch = "◎"
            surf.set_glyph(bx, int(round(by)), node_ch, fg=fg, attrs=attrs)

        for i in range(1, n_bays):
            tx, ty = top_nodes[i]
            incident_t: list[float] = [forces[("vert", i)] * inv_ref]
            if i < n_bays - 1:
                incident_t.append(forces[("top", i)] * inv_ref)
            if i > 1:
                incident_t.append(forces[("top", i - 1)] * inv_ref)
            if i == 1:
                incident_t.append(forces[("end_l", 0)] * inv_ref)
            elif i == n_bays - 1:
                incident_t.append(forces[("end_r", n_bays - 1)] * inv_ref)
            peak_t = max(incident_t, key=abs)
            fg_t, attrs_t, mag_t = _stress_style(peak_t)
            node_ch_t = "◆" if mag_t > 0.72 else "◎"
            surf.set_glyph(tx, int(round(ty)), node_ch_t, fg=fg_t, attrs=1 if mag_t > 0.58 else attrs_t)

        # Layer 4: Rolling live moving load trolley ([ LOAD ] / ▼) on deflected deck
        sag_at_load = _beam_deflection(u_load, u_load) * max_sag + vib * math.sin(math.pi * u_load)
        deck_load_y = int(round(deck_y + sag_at_load))

        badge = "[ LOAD ]"
        badge_x = max(1, min(cols - len(badge) - 1, load_x - len(badge) // 2))
        surf.draw_text(badge_x, deck_load_y - 2, badge, fg=load_head, attrs=1)
        surf.set_glyph(load_x - 2, deck_load_y - 1, "◎", fg=load_mid, attrs=0)
        surf.set_glyph(load_x + 2, deck_load_y - 1, "◎", fg=load_mid, attrs=0)
        surf.set_glyph(load_x, deck_load_y - 1, "▼", fg=load_head, attrs=1)

        # Subtle kinetic load-transfer spark right beneath wheel contact
        spark_idx = int(t * 10.0) % len(SPARKLE_GLYPHS)
        if spark_idx >= 3:
            surf.set_glyph(load_x - 1, deck_load_y - 1, "·", fg=load_mid, attrs=2)
            surf.set_glyph(load_x + 1, deck_load_y - 1, "·", fg=load_mid, attrs=2)

        # Layer 5: Minimalist FEA telemetry header & dim strain-gauge legend
        peak_stress_norm = max(abs(v) for v in forces.values()) * inv_ref
        delta_mm = sag_at_load * 12.4
        sigma_mpa = peak_stress_norm * 195.0

        if cols >= 92:
            hdr = (
                f"FEA PRATT TRUSS ({n_bays}-BAY)  │  "
                f"LOAD x/L={u_load:.2f}  │  "
                f"δ_max={delta_mm:4.1f}mm  │  "
                f"σ_peak={sigma_mpa:5.1f}MPa"
            )
        else:
            hdr = (
                f"FEA TRUSS  │  x/L={u_load:.2f}  │  "
                f"δ={delta_mm:4.1f}mm  │  σ={sigma_mpa:5.1f}MPa"
            )
        hdr_x = max(1, (cols - len(hdr)) // 2)
        surf.draw_text(hdr_x, 1, hdr, fg=hi_steel if peak_stress_norm > 0.78 else mid_steel, attrs=0)

        # Dim strain-gauge legend at bottom row (open bg=None space)
        legend_y = rows - 2
        if legend_y > pier_bot_y or rows >= 22:
            comp_swatch = comp_lut[int(comp_max * 0.85)]
            tens_swatch = tens_lut[int(tens_max * 0.85)]
            # Build compact legend segments so colors match live stress ramps
            segs: list[tuple[str, Color, int]] = [
                ("COMP [", dim_steel, 2),
                ("▓", comp_swatch, 1),
                ("]  TENS [", dim_steel, 2),
                ("▒", tens_swatch, 1),
                ("]  LOAD ", dim_steel, 2),
                ("▼", load_head, 1),
                (f" · δ_max {delta_mm:4.1f}mm", dim_steel, 2),
            ]
            if cols >= 92:
                segs.append(("  │  FLOW ▸◂  [q] quit", dim_steel, 2))
            total_w = sum(len(text) for text, _, _ in segs)
            lx = max(1, (cols - total_w) // 2)
            for text, fg, attrs in segs:
                surf.draw_text(lx, legend_y, text, fg=fg, attrs=attrs)
                lx += len(text)

        # Tiny live deflection bar tucked at top-right if wide enough
        if cols >= 100:
            bar_w = 10
            filled = int(round(clamp(sag_at_load / max(0.1, max_sag)) * bar_w))
            bar = "▓" * filled + "░" * (bar_w - filled)
            bx = right_x - bar_w
            by = top_y - 2
            if by >= 3:
                surf.draw_text(bx - 7, by, "STRAIN ", fg=dim_steel, attrs=2)
                bar_fg = comp_lut[int(clamp(peak_stress_norm) * comp_max)]
                surf.draw_text(bx, by, bar, fg=bar_fg, attrs=0)

    return _render


def main() -> None:
    """Run the structural bridge truss animation standalone."""
    run_standalone(create_renderer, TITLE, DESCRIPTION, PALETTES)
