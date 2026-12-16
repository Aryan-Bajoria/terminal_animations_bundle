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
)

SLUG = "truss"
TITLE = "Structural Bridge Truss & Load-Path Stress"
DESCRIPTION = (
    "CAD-grade multi-bay Pratt steel bridge truss FEA workstation with live M(x)/V(x) "
    "diagrams, heavy rolling locomotive load, dynamic reaction vectors, and canyon river."
)
MODALITY = "ANSI Character Art + Shaded Blocks"
PALETTES = ("fea", "blueprint", "monolith")

_PALETTE_STOPS: dict[str, dict[str, list[tuple[int, int, int]]]] = {
    "fea": {
        "comp": [(92, 26, 32), (198, 48, 38), (248, 138, 38), (255, 228, 136)],
        "tens": [(18, 66, 84), (28, 152, 192), (58, 228, 174), (210, 255, 232)],
        "steel": [(54, 66, 82), (104, 124, 148), (170, 190, 212), (232, 242, 252)],
        "pier": [(48, 56, 68), (86, 96, 112), (132, 144, 160), (184, 196, 210)],
        "load": [(204, 138, 46), (250, 198, 74), (255, 240, 162), (255, 252, 230)],
        "water": [(18, 42, 68), (32, 86, 128), (68, 154, 196), (164, 228, 248)],
    },
    "blueprint": {
        "comp": [(64, 34, 98), (168, 58, 138), (242, 118, 96), (255, 224, 186)],
        "tens": [(22, 48, 104), (44, 128, 224), (104, 224, 254), (236, 250, 255)],
        "steel": [(38, 68, 118), (74, 132, 198), (142, 196, 246), (224, 242, 255)],
        "pier": [(30, 52, 90), (58, 94, 148), (98, 144, 200), (158, 198, 242)],
        "load": [(142, 178, 228), (202, 230, 255), (255, 236, 162), (255, 252, 228)],
        "water": [(18, 36, 78), (36, 78, 146), (78, 152, 226), (174, 224, 255)],
    },
    "monolith": {
        "comp": [(70, 44, 30), (170, 100, 44), (242, 186, 76), (255, 246, 216)],
        "tens": [(46, 60, 68), (100, 138, 154), (176, 222, 226), (240, 252, 254)],
        "steel": [(50, 52, 58), (100, 104, 114), (164, 170, 180), (228, 232, 240)],
        "pier": [(42, 44, 48), (80, 84, 92), (124, 130, 140), (174, 180, 190)],
        "load": [(168, 156, 128), (226, 210, 166), (255, 242, 194), (255, 252, 238)],
        "water": [(32, 40, 48), (62, 78, 92), (112, 134, 148), (192, 212, 222)],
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

    forces[("vert", mid)] = -0.04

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
    """Compute responsive CAD viewport, truss geometry & masonry abutment cache."""
    bx = 1 if cols >= 84 else 0
    by = 0
    bw = cols - 2 * bx
    bh = rows

    n_bays = 8 if cols >= 96 else 6
    pier_w = 8 if cols >= 110 else (6 if cols >= 88 else 4)
    margin_x = bx + 2

    avail_span = max(n_bays * 4, cols - 2 * (margin_x + pier_w))
    bay_w = max(4, avail_span // n_bays)
    span = bay_w * n_bays
    left_x = max(margin_x + pier_w, (cols - span) // 2)
    right_x = left_x + span

    # Reserve top band for live M(x)/V(x) FEA plots when rows >= 28
    has_fea_plots = rows >= 28 and cols >= 84
    fea_top_y = by + 2
    fea_h = 6 if rows >= 34 else (5 if has_fea_plots else 0)

    # Keep truss sleek & well-proportioned; center it vertically with tall canyon pillars
    truss_h = max(5, min(10, int(rows * 0.24)))
    min_top_y = (fea_top_y + fea_h + 3) if has_fea_plots else max(3, by + 3)
    water_rows = 3 if rows >= 28 else 2
    pier_bot_y = rows - 2
    water_top_y = pier_bot_y - water_rows + 1

    # Position the bridge deck near vertical center so tall masonry pillars anchor the gorge
    usable_h = max(truss_h + 4, water_top_y - min_top_y)
    top_y = min_top_y + max(0, (usable_h - truss_h) // 3)
    deck_y = min(water_top_y - 4, top_y + truss_h)
    top_y = max(min_top_y, deck_y - truss_h)
    truss_h = max(5, deck_y - top_y)
    pier_top_y = deck_y + 2

    h_phys = truss_h / max(1.0, bay_w * 0.5)
    max_sag = 1.40 if rows >= 34 else (1.10 if rows >= 26 else 0.85)

    _, _, ref_forces = _solve_pratt_truss(n_bays, h_phys, 0.5)
    f_ref = max(0.5, max(abs(v) for v in ref_forces.values()))

    # Precompute heavy ashlar masonry abutments + stepped canyon footings
    pier_cells: list[tuple[int, int, str, float, int]] = []
    for side, anchor_x in ((-1, left_x), (1, right_x)):
        px_start = max(bx + 1, anchor_x - pier_w + 1) if side == -1 else anchor_x
        px_end = anchor_x + 1 if side == -1 else min(cols - bx - 1, anchor_x + pier_w)
        for py in range(pier_top_y, pier_bot_y + 1):
            depth_t = (py - pier_top_y) / max(1, pier_bot_y - pier_top_y)
            # Step abutment masonry outward toward canyon banks & footing
            bank_extra = 2 if depth_t > 0.35 else (1 if depth_t > 0.15 else 0)
            foot_extra = 1 if depth_t > 0.72 else 0
            x_lo = max(bx + 1, px_start - (bank_extra if side == -1 else foot_extra))
            x_hi = min(cols - bx - 1, px_end + (bank_extra if side == 1 else foot_extra))
            for px in range(x_lo, x_hi):
                # Ashlar brick courses with subtle mortar seams
                is_course = (py - pier_top_y) % 2 == 0
                is_mortar = ((px + (2 if is_course else 0)) % 4 == 0) and depth_t > 0.08
                edge_dist = min(px - x_lo, x_hi - 1 - px)
                noise = hash2d(px, py, 19)
                density = clamp(
                    0.86 - depth_t * 0.24 - (0.14 if edge_dist == 0 else 0.0)
                    - (0.18 if is_mortar else 0.0) + (noise - 0.5) * 0.18
                )
                dithered = clamp(density + BAYER4[py & 3][px & 3] * 0.18)
                idx = min(4, max(1, int(dithered * 4.99)))
                ch = "▒" if is_mortar else SHADE_BLOCKS[idx]
                attrs = 0 if dithered > 0.48 else 2
                pier_cells.append((px, py, ch, dithered, attrs))

    return {
        "cols": cols,
        "rows": rows,
        "bx": bx,
        "by": by,
        "bw": bw,
        "bh": bh,
        "has_fea_plots": has_fea_plots,
        "fea_top_y": fea_top_y,
        "fea_h": fea_h,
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
        "water_top_y": water_top_y,
        "pier_bot_y": pier_bot_y,
        "max_sag": max_sag,
        "f_ref": f_ref,
        "pier_cells": pier_cells,
    }


def _member_label(key: tuple[str, int]) -> str:
    kind, idx = key
    if kind == "top":
        return f"TOP-CHORD #{idx}"
    if kind == "bot":
        return f"BOT-CHORD #{idx + 1}"
    if kind == "vert":
        return f"VERTICAL #{idx}"
    if kind in ("end_l", "end_r"):
        return "END-POST L" if kind == "end_l" else "END-POST R"
    return f"DIAGONAL #{idx}"


def create_renderer(palette: str = PALETTES[0]) -> Callable[[DiffSurface, float, float], None]:
    """Create a stateful 60 FPS ANSI FEA bridge truss workstation renderer."""
    stops = _PALETTE_STOPS.get(palette, _PALETTE_STOPS[PALETTES[0]])
    comp_lut = build_oklab_lut(stops["comp"], size=64)
    tens_lut = build_oklab_lut(stops["tens"], size=64)
    steel_lut = build_oklab_lut(stops["steel"], size=48)
    pier_lut = build_oklab_lut(stops["pier"], size=48)
    load_lut = build_oklab_lut(stops["load"], size=48)
    water_lut = build_oklab_lut(stops["water"], size=48)

    comp_max = len(comp_lut) - 1
    tens_max = len(tens_lut) - 1
    steel_max = len(steel_lut) - 1
    pier_max = len(pier_lut) - 1
    load_max = len(load_lut) - 1
    water_max = len(water_lut) - 1

    grid_steel = steel_lut[int(steel_max * 0.14)]
    dim_steel = steel_lut[int(steel_max * 0.28)]
    mid_steel = steel_lut[int(steel_max * 0.62)]
    hi_steel = steel_lut[-1]
    load_head = load_lut[-1]
    load_mid = load_lut[int(load_max * 0.64)]

    layout_cache: dict[str, object] = {}

    def _stress_style(norm_force: float) -> tuple[Color, int, float]:
        mag = clamp(abs(norm_force))
        if mag < 0.055:
            return dim_steel, 2, mag
        if norm_force < 0.0:
            idx = int(clamp(0.20 + mag * 0.80) * comp_max)
            attrs = 1 if mag > 0.56 else (0 if mag > 0.18 else 2)
            return comp_lut[idx], attrs, mag
        idx = int(clamp(0.20 + mag * 0.80) * tens_max)
        attrs = 1 if mag > 0.56 else (0 if mag > 0.18 else 2)
        return tens_lut[idx], attrs, mag

    def _member_points(x0: int, y0: int, x1: int, y1: int) -> list[tuple[int, int]]:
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
        heavy: bool = False,
    ) -> None:
        """Render a steel structural member with OKLab stress ramp and dual force-flow pulses."""
        base_fg, base_attrs, mag = _stress_style(norm_force)
        is_comp = norm_force < 0.0
        lut = comp_lut if is_comp else tens_lut
        lut_max = comp_max if is_comp else tens_max

        dx_c = x1 - x0
        dy_c = y1 - y0
        pts = _member_points(x0, y0, x1, y1)
        n_pts = max(1, len(pts) - 1)

        has_pulse = mag > 0.14
        pulse_speed = (0.58 + 0.95 * mag) * (1 if flow_dir >= 0 else -1)
        phase_off = (seed * 0.37) % 1.0
        p1 = (t * pulse_speed + phase_off) % 1.0
        p2 = (p1 + 0.5) % 1.0

        if kind == "horiz":
            arrow = "▸" if flow_dir >= 0 else "◂"
            base_glyph = "═" if heavy else "─"
        elif kind == "vert":
            arrow = "▾" if flow_dir >= 0 else "▴"
            base_glyph = "║" if heavy else "│"
        else:
            if abs(dx_c) >= abs(dy_c) * 1.4:
                arrow = "▸" if (dx_c * flow_dir) >= 0 else "◂"
            else:
                arrow = "▾" if (dy_c * flow_dir) >= 0 else "▴"
            base_glyph = "\\" if (dx_c * dy_c) > 0 else "/"

        for idx_pt, (px, py) in enumerate(pts):
            s = idx_pt / n_pts
            dp1 = min(abs(s - p1), 1.0 - abs(s - p1))
            dp2 = min(abs(s - p2), 1.0 - abs(s - p2)) if heavy else 1.0
            dp = min(dp1, dp2)

            glyph = base_glyph
            fg = base_fg
            attrs = base_attrs

            if has_pulse and dp < 0.068:
                glyph = arrow if mag > 0.24 else "✦"
                fg = lut[min(lut_max, int(clamp(0.80 + mag * 0.20) * lut_max))]
                attrs = 1
            elif has_pulse and dp < 0.16:
                fg = lut[min(lut_max, int(clamp(0.60 + mag * 0.35) * lut_max))]
                attrs = 1 if mag > 0.46 else 0
            elif mag > 0.64:
                bayer = BAYER4[py & 3][px & 3]
                if is_comp and (mag + bayer * 0.28) > 0.76:
                    glyph = "▓" if mag > 0.84 else "▒"
                elif (not is_comp) and kind == "horiz" and (mag + bayer * 0.24) > 0.74:
                    glyph = "▒" if mag > 0.84 else "═"

            surf.set_glyph(px, py, glyph, fg=fg, attrs=attrs)
            # Double-beam thickness for heavy inclined end-posts
            if heavy and kind == "diag" and 0 < idx_pt < n_pts:
                off_x = 1 if dx_c > 0 else -1
                surf.set_glyph(px + off_x, py, base_glyph, fg=lerp_rgb(dim_steel, fg, 0.55), attrs=2)

    def _draw_fea_diagrams(
        surf: DiffSurface,
        bx: int,
        bw: int,
        fea_top_y: int,
        fea_h: int,
        u_load: float,
        r_a: float,
        r_b: float,
        peak_stress_norm: float,
        sigma_mpa: float,
        delta_mm: float,
        peak_label: str,
        t: float,
    ) -> None:
        """Render live Bending Moment M(x), Shear Force V(x), and Factor-of-Safety HUD."""
        inner_x = bx + 2
        inner_w = bw - 4
        if inner_w < 72 or fea_h < 5:
            return

        # Divide top strip into 3 engineering cards: [M(x) Moment] | [V(x) Shear] | [SOLVER TELEMETRY]
        tel_w = min(30, max(24, inner_w // 4))
        rem_w = inner_w - tel_w - 4
        m_w = rem_w // 2
        v_w = rem_w - m_w

        m_x = inner_x
        v_x = m_x + m_w + 2
        tel_x = v_x + v_w + 2
        plot_h = fea_h - 2
        bars = " ▁▂▃▄▅▆▇█"

        # Dividers
        for ry in range(fea_top_y, fea_top_y + fea_h):
            surf.set_glyph(v_x - 1, ry, "│", fg=dim_steel, attrs=2)
            surf.set_glyph(tel_x - 1, ry, "│", fg=dim_steel, attrs=2)
        surf.draw_text(bx + 1, fea_top_y + fea_h, "─" * (bw - 2), fg=dim_steel, attrs=2)
        surf.set_glyph(v_x - 1, fea_top_y + fea_h, "┴", fg=dim_steel, attrs=2)
        surf.set_glyph(tel_x - 1, fea_top_y + fea_h, "┴", fg=dim_steel, attrs=2)

        # 1. Bending Moment M(x) Diagram (triangular peak tracking live load u_load)
        m_max_knm = 120.0 * 48.0 * u_load * (1.0 - u_load) + 185.0
        surf.draw_text(m_x, fea_top_y, f"BENDING MOMENT M(x)   PK {m_max_knm:5.0f} kN·m"[:m_w], fg=comp_lut[int(comp_max * 0.82)], attrs=1)
        m_peak_norm = max(0.01, u_load * (1.0 - u_load))
        for i in range(m_w):
            s = i / max(1, m_w - 1)
            m_live = (1.0 - u_load) * s if s <= u_load else u_load * (1.0 - s)
            m_dead = 0.05 * 4.0 * s * (1.0 - s)
            val = clamp((m_live + m_dead) / (0.25 + 0.05), 0.0, 1.0)
            px_h = val * plot_h
            for r_off in range(plot_h):
                ry = fea_top_y + 1 + (plot_h - 1 - r_off)
                fill = clamp(px_h - r_off, 0.0, 1.0)
                if fill <= 0.05:
                    continue
                g_i = min(8, max(1, int(fill * 8 + 0.5)))
                fg = comp_lut[int(clamp(0.22 + val * 0.78) * comp_max)]
                surf.set_glyph(m_x + i, ry, bars[g_i], fg=fg, attrs=1 if val > 0.72 and r_off == plot_h - 1 else 0)
        # Load marker along M(x) baseline
        ml_x = m_x + int(round(u_load * (m_w - 1)))
        surf.draw_text(m_x, fea_top_y + fea_h - 1, "─" * m_w, fg=grid_steel, attrs=2)
        surf.set_glyph(ml_x, fea_top_y + fea_h - 1, "▲", fg=load_head, attrs=1)

        # 2. Shear Force V(x) Diagram (signed step from +R_A to -R_B across load!)
        v_max_kn = max(r_a, r_b) * 120.0
        surf.draw_text(v_x, fea_top_y, f"SHEAR FORCE V(x)     MAX {v_max_kn:5.1f} kN"[:v_w], fg=tens_lut[int(tens_max * 0.82)], attrs=1)
        mid_row = fea_top_y + 1 + plot_h // 2
        total_r = max(0.01, r_a + r_b)
        for i in range(v_w):
            s = i / max(1, v_w - 1)
            surf.set_glyph(v_x + i, mid_row, "·", fg=grid_steel, attrs=2)
            v_val = (r_a / total_r) if s <= u_load else -(r_b / total_r)
            mag = clamp(abs(v_val), 0.0, 1.0)
            if v_val >= 0.0:
                fg = tens_lut[int(clamp(0.28 + mag * 0.72) * tens_max)]
                top_r = max(fea_top_y + 1, mid_row - max(1, int(round(mag * max(1, mid_row - (fea_top_y + 1))))))
                for ry in range(top_r, mid_row + 1):
                    surf.set_glyph(v_x + i, ry, "▒" if ry == top_r else "░", fg=fg, attrs=1 if ry == top_r and mag > 0.55 else 0)
            else:
                fg = comp_lut[int(clamp(0.28 + mag * 0.72) * comp_max)]
                bot_r = min(fea_top_y + plot_h, mid_row + max(1, int(round(mag * max(1, (fea_top_y + plot_h) - mid_row)))))
                for ry in range(mid_row, bot_r + 1):
                    surf.set_glyph(v_x + i, ry, "▒" if ry == bot_r else "░", fg=fg, attrs=1 if ry == bot_r and mag > 0.55 else 0)
        vl_x = v_x + int(round(u_load * (v_w - 1)))
        surf.draw_text(v_x, fea_top_y + fea_h - 1, "─" * v_w, fg=grid_steel, attrs=2)
        surf.set_glyph(vl_x, fea_top_y + fea_h - 1, "▲", fg=load_head, attrs=1)

        # 3. Real-Time Solver Telemetry & Utilization Card
        fos = clamp(250.0 / max(18.0, sigma_mpa), 1.05, 9.99)
        util = clamp(sigma_mpa / 250.0, 0.0, 1.0)
        bar_w = max(8, min(14, tel_w - 12))
        filled = int(round(util * bar_w))
        util_fg = comp_lut[int(clamp(0.35 + util * 0.65) * comp_max)] if util > 0.55 else tens_lut[int(tens_max * 0.8)]

        surf.draw_text(tel_x, fea_top_y, "STRUCTURAL TELEMETRY"[:tel_w], fg=hi_steel, attrs=1)
        surf.draw_text(tel_x, fea_top_y + 1, f"σ_vm {sigma_mpa:5.1f}MPa  FoS {fos:4.2f}"[:tel_w], fg=util_fg, attrs=0)
        surf.draw_text(tel_x, fea_top_y + 2, f"δ_max {delta_mm:4.1f}mm  x/L {u_load:4.2f}"[:tel_w], fg=mid_steel, attrs=0)
        if fea_h >= 5:
            surf.draw_text(tel_x, fea_top_y + 3, f"PEAK {peak_label}"[:tel_w], fg=load_mid, attrs=0)
            surf.draw_text(tel_x, fea_top_y + 4, "UTIL [", fg=dim_steel, attrs=2)
            for bi in range(bar_w):
                surf.set_glyph(tel_x + 6 + bi, fea_top_y + 4, "█" if bi < filled else "░", fg=util_fg if bi < filled else grid_steel, attrs=1 if bi < filled else 2)
            surf.draw_text(tel_x + 6 + bar_w, fea_top_y + 4, f"] {int(util * 100):2d}%", fg=dim_steel, attrs=2)

    def _draw_locomotive(
        surf: DiffSurface,
        load_x: int,
        deck_load_y: int,
        moving_right: bool,
        t: float,
        cols: int,
    ) -> None:
        """Draw a detailed rolling heavy freight locomotive with headlight beam & spinning bogies."""
        wheel_ch = ("◎", "◐", "◉", "◑")[int(t * 14.0) % 4]
        head_fg = load_head
        body_fg = load_mid
        cab_fg = comp_lut[int(comp_max * 0.78)]

        # 3-row heavy locomotive centered on load_x resting directly on deck_load_y - 1
        y_wheel = deck_load_y - 1
        y_body = deck_load_y - 2
        y_roof = deck_load_y - 3

        if moving_right:
            roof = " ╭───╔═══╗  "
            body = "╔╧═══╣▓▒▓╠═╗"
            whls = f"╰{wheel_ch}─{wheel_ch}─┴─▼─{wheel_ch}─{wheel_ch}╯"
            lx = max(2, min(cols - len(body) - 2, load_x - 6))
            # Headlight beam ahead of nose
            beam_x = lx + len(body)
            for bi, bch in enumerate(("─", "─", "▸", "·")):
                if beam_x + bi < cols - 2:
                    surf.set_glyph(beam_x + bi, y_body, bch, fg=head_fg if bi < 2 else body_fg, attrs=1 if bi < 2 else 2)
            # Exhaust stack steam puff behind cab
            for si in range(2):
                sy = y_roof - 1 - si
                if sy >= 2:
                    drift = -si - int((t * 3.0) % 2)
                    surf.set_glyph(lx + 2 + drift, sy, ("~", "∿", "·")[(int(t * 5) + si) % 3], fg=mid_steel, attrs=2)
        else:
            roof = "  ╔═══╗───╮ "
            body = "╔═╣▓▒▓╠═══╧╗"
            whls = f"╰{wheel_ch}─{wheel_ch}─▼─┴─{wheel_ch}─{wheel_ch}╯"
            lx = max(2, min(cols - len(body) - 2, load_x - 6))
            beam_x = lx - 1
            for bi, bch in enumerate(("─", "─", "◂", "·")):
                if beam_x - bi >= 2:
                    surf.set_glyph(beam_x - bi, y_body, bch, fg=head_fg if bi < 2 else body_fg, attrs=1 if bi < 2 else 2)
            for si in range(2):
                sy = y_roof - 1 - si
                if sy >= 2:
                    drift = si + int((t * 3.0) % 2)
                    surf.set_glyph(lx + 9 + drift, sy, ("~", "∿", "·")[(int(t * 5) + si) % 3], fg=mid_steel, attrs=2)

        if y_roof >= 2:
            surf.draw_text(lx, y_roof, roof, fg=body_fg, attrs=0)
            if y_roof - 1 >= 3:
                load_lbl = "P=120kN"
                surf.draw_text(max(2, min(cols - len(load_lbl) - 2, load_x - len(load_lbl) // 2)), y_roof - 1, load_lbl, fg=head_fg, attrs=1)
        if y_body >= 2:
            surf.draw_text(lx, y_body, body, fg=cab_fg, attrs=1)
        if y_wheel >= 2:
            surf.draw_text(lx, y_wheel, whls, fg=head_fg, attrs=1)
            # Highlight live point-load contact triangle directly at load_x
            surf.set_glyph(load_x, y_wheel, "▼", fg=head_fg, attrs=1)

        # Kinetic wheel-rail sparks under contact
        sp = int(t * 12.0) % len(SPARKLE_GLYPHS)
        if sp >= 3:
            surf.set_glyph(load_x - 1, y_wheel, "✦", fg=head_fg, attrs=1)
            surf.set_glyph(load_x + 1, y_wheel, "·", fg=body_fg, attrs=2)

    def _render(surf: DiffSurface, t: float, _dt: float) -> None:
        surf.clear_back(bg=None)
        cols, rows = surf.cols, surf.rows

        if not layout_cache or layout_cache.get("cols") != cols or layout_cache.get("rows") != rows:
            layout_cache.clear()
            layout_cache.update(_build_layout(cols, rows))

        bx: int = layout_cache["bx"]  # type: ignore[assignment]
        by: int = layout_cache["by"]  # type: ignore[assignment]
        bw: int = layout_cache["bw"]  # type: ignore[assignment]
        bh: int = layout_cache["bh"]  # type: ignore[assignment]
        has_fea_plots: bool = layout_cache["has_fea_plots"]  # type: ignore[assignment]
        fea_top_y: int = layout_cache["fea_top_y"]  # type: ignore[assignment]
        fea_h: int = layout_cache["fea_h"]  # type: ignore[assignment]
        n_bays: int = layout_cache["n_bays"]  # type: ignore[assignment]
        bay_w: int = layout_cache["bay_w"]  # type: ignore[assignment]
        span: int = layout_cache["span"]  # type: ignore[assignment]
        left_x: int = layout_cache["left_x"]  # type: ignore[assignment]
        right_x: int = layout_cache["right_x"]  # type: ignore[assignment]
        deck_y: int = layout_cache["deck_y"]  # type: ignore[assignment]
        top_y: int = layout_cache["top_y"]  # type: ignore[assignment]
        truss_h: int = layout_cache["truss_h"]  # type: ignore[assignment]
        h_phys: float = layout_cache["h_phys"]  # type: ignore[assignment]
        pier_w: int = layout_cache["pier_w"]  # type: ignore[assignment]
        pier_top_y: int = layout_cache["pier_top_y"]  # type: ignore[assignment]
        water_top_y: int = layout_cache["water_top_y"]  # type: ignore[assignment]
        pier_bot_y: int = layout_cache["pier_bot_y"]  # type: ignore[assignment]
        max_sag: float = layout_cache["max_sag"]  # type: ignore[assignment]
        f_ref: float = layout_cache["f_ref"]  # type: ignore[assignment]
        pier_cells: list[tuple[int, int, str, float, int]] = layout_cache["pier_cells"]  # type: ignore[assignment]

        # Smooth reciprocating live locomotive position across span [0.10 .. 0.90]
        phase_load = t * 0.62 + 0.72
        u_load = 0.50 - 0.40 * math.cos(phase_load)
        moving_right = math.sin(phase_load) >= 0.0
        load_x_f = left_x + u_load * span
        load_x = int(round(load_x_f))

        speed_norm = abs(math.sin(phase_load))
        vib = 0.045 * speed_norm * math.sin(t * 14.0)

        r_a, r_b, forces = _solve_pratt_truss(n_bays, h_phys, u_load)
        total_load = max(0.01, r_a + r_b)
        ra_share = r_a / total_load
        rb_share = r_b / total_load
        inv_ref = 1.0 / f_ref

        peak_key = max(forces, key=lambda k: abs(forces[k]))
        peak_stress_norm = abs(forces[peak_key]) * inv_ref
        sag_at_load = _beam_deflection(u_load, u_load) * max_sag + vib * math.sin(math.pi * u_load)
        delta_mm = sag_at_load * 12.4
        sigma_mpa = peak_stress_norm * 195.0

        # 0. CAD Workstation Outer Bezel & Subtle Blueprint Coordinate Crosshairs
        if bw >= 24 and bh >= 12:
            surf.draw_box(bx, by, bw, bh, fg=dim_steel, bg=None, attrs=2, style="rounded")
            title_tag = f" FEA-2026 · PRATT TRUSS ({n_bays}-BAY) "
            if bw >= len(title_tag) + 18:
                surf.draw_text(bx + 2, by, title_tag, fg=hi_steel, attrs=1)
            live_pulse = (int(t * 3.0) & 1) == 0
            badge = " ● FEA LIVE " if live_pulse else " ○ FEA LIVE "
            if bw >= 44:
                surf.draw_text(bx + bw - len(badge) - 2, by, badge, fg=tens_lut[-1] if live_pulse else dim_steel, attrs=1 if live_pulse else 2)

        # Sparse blueprint drafting grid marks behind the bridge
        grid_y0 = (fea_top_y + fea_h + 1) if has_fea_plots else (by + 2)
        for gy in range(grid_y0 + 1, water_top_y, 4):
            for gx in range(bx + 4, bx + bw - 4, 12):
                surf.set_glyph(gx, gy, "+", fg=grid_steel, attrs=2)

        # 1. Upper Live FEA Analytical Diagrams (M(x), V(x), Structural Telemetry)
        if has_fea_plots:
            _draw_fea_diagrams(
                surf, bx, bw, fea_top_y, fea_h, u_load, r_a, r_b,
                peak_stress_norm, sigma_mpa, delta_mm, _member_label(peak_key), t,
            )

        # CAD span dimension callout directly above the top chord
        dim_y = top_y - 2
        if dim_y > (fea_top_y + fea_h if has_fea_plots else by + 1) and span >= 36:
            dim_lbl = f" SPAN L = 48.0m · {n_bays}-BAY PRATT · H = {truss_h * 0.6:.1f}m "
            dim_cx = left_x + span // 2
            lbl_x = dim_cx - len(dim_lbl) // 2
            surf.set_glyph(left_x, dim_y, "├", fg=dim_steel, attrs=2)
            surf.set_glyph(right_x, dim_y, "┤", fg=dim_steel, attrs=2)
            for dx_i in range(left_x + 1, right_x):
                if dx_i == left_x + 1:
                    surf.set_glyph(dx_i, dim_y, "◂", fg=dim_steel, attrs=2)
                elif dx_i == right_x - 1:
                    surf.set_glyph(dx_i, dim_y, "▸", fg=dim_steel, attrs=2)
                elif dx_i < lbl_x or dx_i >= lbl_x + len(dim_lbl):
                    surf.set_glyph(dx_i, dim_y, "─", fg=grid_steel, attrs=2)
            surf.draw_text(lbl_x, dim_y, dim_lbl, fg=dim_steel, attrs=2)

        # Compute deflected integer joint coordinates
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

        # 2. Animated Shimmering Canyon River Beneath the Bridge
        for wy in range(water_top_y, min(rows - 1, pier_bot_y + 1)):
            depth_w = (wy - water_top_y) / max(1, (pier_bot_y - water_top_y))
            for wx in range(bx + 2, bx + bw - 2):
                wave = math.sin(wx * 0.24 - t * (1.8 + 0.5 * depth_w) + wy * 1.7)
                wave2 = math.cos(wx * 0.13 + t * 1.1 - wy * 0.9)
                comb = 0.5 + 0.32 * wave + 0.18 * wave2
                if comb < 0.28:
                    continue
                # Subtle warm reflection glint directly beneath the moving locomotive load
                dist_load = abs(wx - load_x)
                refl = clamp(1.0 - dist_load / 14.0, 0.0, 1.0) * (0.45 if wy == water_top_y else 0.22)
                base_w = water_lut[int(clamp(comb * (1.0 - depth_w * 0.35)) * water_max)]
                fg_w = lerp_rgb(base_w, load_mid, refl) if refl > 0.08 else base_w
                if comb > 0.80 and wy == water_top_y:
                    ch_w, at_w = "≈", 0
                elif comb > 0.58:
                    ch_w, at_w = "~", 0 if wy == water_top_y else 2
                else:
                    ch_w, at_w = "─" if (wx & 1) == 0 else "·", 2
                surf.set_glyph(wx, wy, ch_w, fg=fg_w, attrs=at_w)

        # Approach roadway embankments leading onto both bridge abutments
        for ex in range(bx + 1, left_x):
            surf.set_glyph(ex, deck_y, "═", fg=mid_steel, attrs=0)
            if deck_y + 1 < rows - 1:
                surf.set_glyph(ex, deck_y + 1, "▓", fg=pier_lut[int(pier_max * 0.55)], attrs=2)
        for ex in range(right_x + 1, bx + bw - 1):
            surf.set_glyph(ex, deck_y, "═", fg=mid_steel, attrs=0)
            if deck_y + 1 < rows - 1:
                surf.set_glyph(ex, deck_y + 1, "▓", fg=pier_lut[int(pier_max * 0.55)], attrs=2)

        # Heavy masonry abutment piers
        for px, py, ch, density, attrs in pier_cells:
            is_left = px <= left_x + 1
            share = ra_share if is_left else rb_share
            base_c = pier_lut[int(density * pier_max)]
            if py == pier_top_y:
                warm_c = comp_lut[int(clamp(share) * comp_max)]
                fg = lerp_rgb(base_c, warm_c, clamp(share * 0.65))
                surf.set_glyph(px, py, ch, fg=fg, attrs=0)
            else:
                surf.set_glyph(px, py, ch, fg=base_c, attrs=attrs)

        # Steel pin (left) & roller (right) bearings + dynamic upward reaction vector arrows
        left_plate_fg = lerp_rgb(mid_steel, comp_lut[int(clamp(ra_share * 1.1) * comp_max)], 0.62)
        right_plate_fg = lerp_rgb(mid_steel, comp_lut[int(clamp(rb_share * 1.1) * comp_max)], 0.62)

        surf.draw_text(max(bx + 1, left_x - pier_w + 1), pier_top_y - 1, "═" * pier_w, fg=mid_steel, attrs=0)
        surf.set_glyph(left_x, deck_y + 1, "▲", fg=left_plate_fg, attrs=1)
        surf.set_glyph(left_x - 1, deck_y + 1, "═", fg=dim_steel, attrs=2)
        surf.set_glyph(left_x + 1, deck_y + 1, "═", fg=dim_steel, attrs=2)

        surf.draw_text(right_x, pier_top_y - 1, "═" * min(pier_w, bx + bw - 1 - right_x), fg=mid_steel, attrs=0)
        surf.set_glyph(right_x, deck_y + 1, "▲", fg=right_plate_fg, attrs=1)
        surf.set_glyph(right_x + 1, deck_y + 1, "◎", fg=right_plate_fg, attrs=0)
        if right_x - 1 > left_x:
            surf.set_glyph(right_x - 1, deck_y + 1, "◎", fg=right_plate_fg, attrs=0)

        # Dynamic vertical reaction force arrows (height proportional to R1 / R2)
        max_vec_h = max(2, min(6, water_top_y - pier_top_y - 1))
        for is_left, share, plate_fg in ((True, ra_share, left_plate_fg), (False, rb_share, right_plate_fg)):
            vec_h = max(1, int(round(share * max_vec_h)))
            vx = (left_x + 2) if is_left else (right_x - 2)
            for vi in range(vec_h):
                vy = pier_top_y + vi
                if vy < water_top_y:
                    surf.set_glyph(vx, vy, "▲" if vi == 0 else "┃", fg=plate_fg, attrs=1 if share > 0.52 else 0)
            lbl = f"R1 {int(round(ra_share * 100)):2d}% ({r_a * 120:4.0f}kN)" if is_left else f"({r_b * 120:4.0f}kN) {int(round(rb_share * 100)):2d}% R2"
            lx = (left_x + 4) if is_left else (right_x - 3 - len(lbl))
            if pier_top_y < water_top_y and left_x + 4 < right_x - 4:
                surf.draw_text(lx, pier_top_y, lbl, fg=plate_fg, attrs=1 if share > 0.55 else 0)
            # Support type callouts tucked neatly beneath reaction readouts
            if pier_top_y + 1 < water_top_y:
                sup_lbl = "PIN SUPPORT (A)" if is_left else "ROLLER SUPPORT (B)"
                slx = (left_x + 4) if is_left else (right_x - 3 - len(sup_lbl))
                if left_x + 4 + 20 < right_x - 20:
                    surf.draw_text(slx, pier_top_y + 1, sup_lbl, fg=dim_steel, attrs=2)

        # Structural elevation datum markers & river waterline label
        if water_top_y - 1 > pier_top_y + 2 and span >= 40:
            surf.draw_text(left_x + 4, water_top_y - 1, "WL 0.0m ─ RIVER DATUM", fg=water_lut[int(water_max * 0.62)], attrs=2)
            right_el = "EL +12.0m DECK"
            surf.draw_text(right_x - 3 - len(right_el), water_top_y - 1, right_el, fg=dim_steel, attrs=2)

        # 3. Heavy Structural Steel Truss Members & Force-Flow Pulses
        mid = n_bays // 2

        # Bottom tension chords (heavy double-flange steel beam)
        for i in range(n_bays):
            x0, y0 = bot_nodes[i]
            x1, y1 = bot_nodes[i + 1]
            cx_mid = (x0 + x1) * 0.5
            flow_dir = -1 if cx_mid < load_x_f else 1
            _draw_member(
                surf, x0, y0, x1, y1,
                forces[("bot", i)] * inv_ref,
                flow_dir, t, seed=10 + i, kind="horiz", heavy=True,
            )

        # Top compression chords (heavy steel box chord)
        for i in range(1, n_bays - 1):
            x0, y0 = top_nodes[i]
            x1, y1 = top_nodes[i + 1]
            cx_mid = (x0 + x1) * 0.5
            flow_dir = -1 if cx_mid < load_x_f else 1
            _draw_member(
                surf, x0, y0, x1, y1,
                forces[("top", i)] * inv_ref,
                flow_dir, t, seed=30 + i, kind="horiz", heavy=True,
            )

        # Heavy double-thickness inclined end posts
        _draw_member(
            surf, top_nodes[1][0], top_nodes[1][1], bot_nodes[0][0], bot_nodes[0][1],
            forces[("end_l", 0)] * inv_ref, 1, t, seed=51, kind="diag", heavy=True,
        )
        _draw_member(
            surf, top_nodes[n_bays - 1][0], top_nodes[n_bays - 1][1],
            bot_nodes[n_bays][0], bot_nodes[n_bays][1],
            forces[("end_r", n_bays - 1)] * inv_ref, 1, t, seed=52, kind="diag", heavy=True,
        )

        # Vertical steel I-beam posts
        for i in range(1, n_bays):
            bx_n, by_n = bot_nodes[i]
            tx_n, ty_n = top_nodes[i]
            f_v = forces[("vert", i)] * inv_ref
            flow_dir = 1 if f_v < 0.0 else -1
            _draw_member(surf, tx_n, ty_n, bx_n, by_n, f_v, flow_dir, t, seed=70 + i, kind="vert", heavy=True)

        # Pratt web diagonals
        for i in range(1, mid):
            tx_n, ty_n = top_nodes[i]
            bx_n, by_n = bot_nodes[i + 1]
            f_d = forces[("diag_l", i)] * inv_ref
            flow_dir = -1 if f_d >= 0.0 else 1
            _draw_member(surf, tx_n, ty_n, bx_n, by_n, f_d, flow_dir, t, seed=90 + i, kind="diag")

        for i in range(mid + 1, n_bays):
            tx_n, ty_n = top_nodes[i]
            bx_n, by_n = bot_nodes[i - 1]
            f_d = forces[("diag_r", i)] * inv_ref
            flow_dir = -1 if f_d >= 0.0 else 1
            _draw_member(surf, tx_n, ty_n, bx_n, by_n, f_d, flow_dir, t, seed=110 + i, kind="diag")

        # 4. Riveted Gusset Joint Plates (◆ / ● / ◎ with flank rivets)
        for i in range(n_bays + 1):
            bx_n, by_n = bot_nodes[i]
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
            node_ch = "◆" if (i == 0 or i == n_bays) else ("●" if mag > 0.60 else "◎")
            surf.set_glyph(bx_n, by_n, node_ch, fg=fg, attrs=1 if (i in (0, n_bays) or mag > 0.55) else attrs)
            # Lower chord joint ID labels (L1..L7) cleanly below interior gussets
            if 1 <= i <= n_bays - 1 and bay_w >= 8 and by_n + 1 < water_top_y - 1:
                lbl_b = f"L{i}"
                # Keep clear of reaction vector text near abutments
                if not (i in (1, n_bays - 1) and by_n + 1 == pier_top_y):
                    surf.draw_text(bx_n - 1, by_n + 1, lbl_b, fg=dim_steel, attrs=2)

        for i in range(1, n_bays):
            tx_n, ty_n = top_nodes[i]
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
            node_ch_t = "◆" if mag_t > 0.68 else "◎"
            surf.set_glyph(tx_n, ty_n, node_ch_t, fg=fg_t, attrs=1 if mag_t > 0.55 else attrs_t)
            # Upper chord joint ID labels (U1..U7) right above top gussets
            if bay_w >= 8 and ty_n - 1 > (fea_top_y + fea_h if has_fea_plots else by + 1):
                surf.draw_text(tx_n - 1, ty_n - 1, f"U{i}", fg=dim_steel, attrs=2)

        # Chord & web role callout labels when span has breathing room
        if bay_w >= 10 and span >= 64:
            mid_top_x = (top_nodes[2][0] + top_nodes[3][0]) // 2
            mid_top_y = min(top_nodes[2][1], top_nodes[3][1]) - 2
            if mid_top_y > (fea_top_y + fea_h + 1 if has_fea_plots else by + 2):
                surf.draw_text(mid_top_x - 7, mid_top_y, "TOP CHORD [C]", fg=comp_lut[int(comp_max * 0.62)], attrs=2)
            mid_bot_x = (bot_nodes[mid][0] + bot_nodes[mid + 1][0]) // 2
            mid_bot_y = max(bot_nodes[mid][1], bot_nodes[mid + 1][1]) + 2
            if mid_bot_y < water_top_y - 1:
                surf.draw_text(mid_bot_x - 7, mid_bot_y, "BOT CHORD [T]", fg=tens_lut[int(tens_max * 0.62)], attrs=2)

        # 5. Detailed Heavy Freight Locomotive Rolling Across the Deflected Deck
        deck_load_y = int(round(deck_y + sag_at_load))
        _draw_locomotive(surf, load_x, deck_load_y, moving_right, t, cols)

        # 6. Bottom Bezel Engineering Legend
        legend_y = by + bh - 1
        comp_swatch = comp_lut[int(comp_max * 0.85)]
        tens_swatch = tens_lut[int(tens_max * 0.85)]
        segs: list[tuple[str, Color, int]] = [
            (" COMP ", dim_steel, 2),
            ("▓", comp_swatch, 1),
            ("  TENS ", dim_steel, 2),
            ("▒", tens_swatch, 1),
            ("  LOAD ", dim_steel, 2),
            ("▼ 120kN", load_head, 1),
            (f"  │  δ_max {delta_mm:4.1f}mm  │  σ_peak {sigma_mpa:5.1f}MPa ", mid_steel, 0),
        ]
        total_w = sum(len(text) for text, _, _ in segs)
        if total_w + 4 <= bw:
            lx = bx + (bw - total_w) // 2
            for text, fg, attrs in segs:
                surf.draw_text(lx, legend_y, text, fg=fg, attrs=attrs)
                lx += len(text)

    return _render


def main() -> None:
    """Run the structural bridge truss animation standalone."""
    run_standalone(create_renderer, TITLE, DESCRIPTION, PALETTES)
