"""Aerodynamic Wind-Tunnel Streamlines ANSI terminal animation."""

from __future__ import annotations

import math
from typing import Callable

from engineering_bundle.engine import (
    BAYER4,
    SHADE_BLOCKS,
    SPARKLE_GLYPHS,
    DiffSurface,
    build_oklab_lut,
    clamp,
    hash2d,
    lerp_rgb,
    run_standalone,
    smoothstep,
)

SLUG = "airflow"
TITLE = "Aerodynamic Wind-Tunnel Streamlines"
DESCRIPTION = (
    "Cambered NACA airfoil pitching in laminar potential flow with Matrix smoke-rake "
    "tracers, upper-surface suction acceleration, and shedding Karman vortices."
)
MODALITY = "ANSI Character Art + Shaded Blocks"
PALETTES = ("tunnel", "schlieren", "thermal")

_PALETTE_DEFS: dict[str, dict[str, object]] = {
    "tunnel": {
        "flow": [(22, 68, 124), (34, 152, 212), (98, 232, 250), (236, 252, 255)],
        "wing": [(48, 66, 88), (108, 134, 162), (176, 202, 224), (235, 246, 255)],
        "frame": (64, 102, 142),
        "vortex": [(28, 84, 136), (62, 186, 232), (182, 244, 255)],
    },
    "schlieren": {
        "flow": [(24, 78, 68), (38, 174, 132), (164, 236, 128), (255, 248, 206)],
        "wing": [(52, 62, 74), (96, 116, 132), (154, 178, 194), (226, 238, 246)],
        "frame": (74, 112, 92),
        "vortex": [(34, 104, 82), (118, 214, 136), (252, 244, 182)],
    },
    "thermal": {
        "flow": [(58, 36, 128), (174, 48, 118), (246, 132, 52), (255, 242, 186)],
        "wing": [(62, 50, 76), (118, 92, 134), (178, 152, 192), (240, 226, 248)],
        "frame": (108, 66, 124),
        "vortex": [(92, 42, 138), (218, 76, 104), (255, 222, 148)],
    },
}

_N_HALF = 24
_U_COS = tuple(0.5 * (1.0 - math.cos(math.pi * i / _N_HALF)) for i in range(_N_HALF + 1))

# NACA 4417 cambered airfoil constants (m=0.045, p=0.40, t_c=0.17)
_CAMBER_M = 0.045
_CAMBER_P = 0.40
_THICK_TC = 0.17


def _naca_profile(u: float) -> tuple[float, float]:
    """Return (camber yc, half-thickness yt) at dimensionless chord u in [0, 1]."""
    u = clamp(u, 0.0, 1.0)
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


_PROFILE_UPPER = tuple(_naca_profile(u) for u in _U_COS)


def _point_in_poly(px: float, py: float, poly: list[tuple[float, float]]) -> bool:
    inside = False
    n = len(poly)
    x0, y0 = poly[-1]
    for i in range(n):
        x1, y1 = poly[i]
        if (y1 > py) != (y0 > py):
            x_int = x1 + (py - y1) * (x0 - x1) / (y0 - y1)
            if px < x_int:
                inside = not inside
        x0, y0 = x1, y1
    return inside


def _closest_edge_info(
    px: float, py: float, poly: list[tuple[float, float]]
) -> tuple[float, float, float]:
    """Return (min_dist, outward_nx, outward_ny) from (px, py) to closed CCW/CW polygon."""
    best_d2 = 1e18
    best_nx = 0.0
    best_ny = -1.0
    n = len(poly)
    ax, ay = poly[-1]
    for i in range(n):
        bx, by = poly[i]
        ex = bx - ax
        ey = by - ay
        elen2 = ex * ex + ey * ey
        if elen2 > 1e-12:
            proj = clamp(((px - ax) * ex + (py - ay) * ey) / elen2, 0.0, 1.0)
            cx = ax + proj * ex
            cy = ay + proj * ey
            dx = px - cx
            dy = py - cy
            d2 = dx * dx + dy * dy
            if d2 < best_d2:
                best_d2 = d2
                inv_len = 1.0 / math.sqrt(elen2)
                # Polygon walks LE -> upper -> TE -> lower -> LE; in screen coords (+y down),
                # upper edge goes +x, so outward normal (upward, -y) is (ey, -ex).
                best_nx = ey * inv_len
                best_ny = -ex * inv_len
        ax, ay = bx, by
    return math.sqrt(best_d2), best_nx, best_ny


def _contour_glyph(tx: float, ty: float, u_chord: float, ny: float) -> str:
    """Select directional ASCII/Unicode contour glyph from local edge tangent."""
    if u_chord < 0.045 and abs(tx) < 0.55:
        return "("
    if u_chord > 0.945:
        return ">" if ty > -0.2 else "-"
    ang = math.atan2(ty, tx) % math.pi
    if ang < 0.14 * math.pi or ang >= 0.86 * math.pi:
        return "_" if (ny > 0.62 and u_chord > 0.16) else "─"
    if ang < 0.38 * math.pi:
        return "\\"
    if ang < 0.62 * math.pi:
        return "(" if u_chord < 0.25 else "│"
    return "/"


def _flow_contour_glyph(dy_dx: float) -> str:
    """Select directional glyph for curved potential-flow streamline."""
    if dy_dx < -0.28:
        return "/"
    if dy_dx > 0.28:
        return "\\"
    return "─"


def create_renderer(palette: str = PALETTES[0]) -> Callable[[DiffSurface, float, float], None]:
    """Create the aerodynamic wind-tunnel renderer for the chosen palette."""
    pdef = _PALETTE_DEFS.get(palette, _PALETTE_DEFS[PALETTES[0]])
    flow_lut = build_oklab_lut(pdef["flow"], size=64)  # type: ignore[arg-type]
    wing_lut = build_oklab_lut(pdef["wing"], size=48)  # type: ignore[arg-type]
    vortex_lut = build_oklab_lut(pdef["vortex"], size=48)  # type: ignore[arg-type]
    frame_fg = pdef["frame"]  # type: ignore[assignment]

    flow_max = len(flow_lut) - 1
    wing_max = len(wing_lut) - 1
    vortex_max = len(vortex_lut) - 1
    head_fg = flow_lut[-1]
    label_dim_fg = lerp_rgb(frame_fg, flow_lut[int(flow_max * 0.45)], 0.35)  # type: ignore[arg-type]
    value_fg = flow_lut[int(flow_max * 0.85)]

    def _render(surf: DiffSurface, t: float, _dt: float) -> None:
        surf.clear_back(bg=None)
        cols = surf.cols
        rows = surf.rows
        if cols < 24 or rows < 10:
            return

        # Tunnel geometry & quarter-chord wing pivot (1:2 cell aspect compensation)
        top_rail = 1
        bot_rail = rows - 2
        inlet_x = 5 if cols >= 70 else 3
        piv_col = cols * 0.36
        piv_row = rows * 0.49
        piv_x = piv_col * 0.5
        piv_y = piv_row

        chord_phys = clamp(min(cols * 0.5 * 0.34, rows * 0.58), 7.0, 18.5)
        aoa_deg = 6.2 + 7.2 * math.sin(t * 0.54)
        alpha = math.radians(aoa_deg)
        cos_a = math.cos(alpha)
        sin_a = math.sin(alpha)

        le_x = piv_x - 0.25 * chord_phys * cos_a
        le_y = piv_y - 0.25 * chord_phys * sin_a
        te_x = piv_x + 0.75 * chord_phys * cos_a
        te_y = piv_y + 0.75 * chord_phys * sin_a

        # Build closed 48-vertex NACA airfoil polygon in physical space
        poly: list[tuple[float, float]] = []
        for i in range(_N_HALF + 1):
            u = _U_COS[i]
            yc, yt = _PROFILE_UPPER[i]
            v = yc + yt
            wx = le_x + (u * cos_a + v * sin_a) * chord_phys
            wy = le_y + (u * sin_a - v * cos_a) * chord_phys
            poly.append((wx, wy))
        for i in range(_N_HALF - 1, 0, -1):
            u = _U_COS[i]
            yc, yt = _PROFILE_UPPER[i]
            v = yc - yt
            wx = le_x + (u * cos_a + v * sin_a) * chord_phys
            wy = le_y + (u * sin_a - v * cos_a) * chord_phys
            poly.append((wx, wy))

        # Aerodynamic coefficients & potential-flow singularity parameters
        cl = 2.0 * math.pi * math.sin(alpha + 0.082)
        v_inf = 42.0 + 3.2 * math.sin(t * 0.37)
        gamma = 0.25 * chord_phys * math.sin(alpha + 0.082)

        # Rankine source/sink pair + wall-bounded potential decay
        src_x = le_x + 0.13 * chord_phys * cos_a
        src_y = le_y + 0.13 * chord_phys * sin_a
        snk_x = le_x + 0.84 * chord_phys * cos_a
        snk_y = le_y + 0.84 * chord_phys * sin_a
        q_rankine = 0.15 * chord_phys
        r_src2 = (0.14 * chord_phys) ** 2
        r_snk2 = (0.17 * chord_phys) ** 2
        r_vort2 = (0.16 * chord_phys) ** 2
        tunnel_half_h = max(3.5, (bot_rail - top_rail) * 0.5)
        inv_far2 = 1.0 / ((0.85 * chord_phys) ** 2)

        def _velocity(px_w: float, py_w: float) -> tuple[float, float]:
            vx = 1.0
            vy = 0.0

            # Tunnel wall normal damping so streamlines stay smooth along upper/lower rails
            wall_dist = min(py_w - top_rail, bot_rail - py_w)
            wall_damp = smoothstep(0.5, min(3.8, tunnel_half_h * 0.45), wall_dist)

            # Bound Kutta circulation (faster above, slower below, upwash/downwash)
            rx = px_w - piv_x
            ry = py_w - piv_y
            r2v = rx * rx + ry * ry + r_vort2
            far_env = math.exp(-(rx * rx + ry * ry) * inv_far2 * 0.45)
            vx -= gamma * ry / r2v
            vy += (gamma * rx / r2v) * far_env * wall_damp

            # Rankine source (nose displacement) & sink (trailing closure)
            dx_s = px_w - src_x
            dy_s = py_w - src_y
            r2s = dx_s * dx_s + dy_s * dy_s + r_src2
            vx += q_rankine * dx_s / r2s
            vy += (q_rankine * dy_s / r2s) * wall_damp

            dx_k = px_w - snk_x
            dy_k = py_w - snk_y
            r2k = dx_k * dx_k + dy_k * dy_k + r_snk2
            vx -= q_rankine * dx_k / r2k
            vy -= (q_rankine * dy_k / r2k) * wall_damp

            # Gentle Karman wake oscillation downstream of trailing edge
            dx_te = px_w - te_x
            if dx_te > 0.0:
                dy_te = py_w - te_y
                wake_env = smoothstep(0.0, 2.2, dx_te) * math.exp(-abs(dy_te) * 0.45)
                vy += 0.16 * wake_env * wall_damp * math.sin(dx_te * 1.15 - t * 6.4)

            return vx, vy

        # ------------------------------------------------------------------
        # Layer 1: Subtle Dim Wind-Tunnel Rails, Contracting Nozzle & Rake
        # ------------------------------------------------------------------
        for x in range(inlet_x, cols - 1):
            tick = (x - inlet_x) % 10 == 5
            surf.set_glyph(x, top_rail, "┬" if tick else "─", fg=frame_fg, attrs=2)  # type: ignore[arg-type]
            surf.set_glyph(x, bot_rail, "┴" if tick else "─", fg=frame_fg, attrs=2)  # type: ignore[arg-type]

        # Crisp contracting bellmouth nozzle on left edge
        if inlet_x >= 4:
            surf.set_glyph(inlet_x - 3, top_rail - 1, "─", fg=frame_fg, attrs=2)  # type: ignore[arg-type]
            surf.set_glyph(inlet_x - 2, top_rail - 1, "\\", fg=frame_fg, attrs=2)  # type: ignore[arg-type]
            surf.set_glyph(inlet_x - 1, top_rail, "┬", fg=frame_fg, attrs=2)  # type: ignore[arg-type]
            surf.set_glyph(inlet_x - 3, bot_rail + 1, "─", fg=frame_fg, attrs=2)  # type: ignore[arg-type]
            surf.set_glyph(inlet_x - 2, bot_rail + 1, "/", fg=frame_fg, attrs=2)  # type: ignore[arg-type]
            surf.set_glyph(inlet_x - 1, bot_rail, "┴", fg=frame_fg, attrs=2)  # type: ignore[arg-type]

        # Smoke-rake vertical manifold bar at inlet_x - 1
        rake_col = max(1, inlet_x - 1)
        for ry in range(top_rail + 1, bot_rail):
            surf.set_glyph(rake_col, ry, "│", fg=frame_fg, attrs=2)  # type: ignore[arg-type]

        # ------------------------------------------------------------------
        # Layer 2: Laminar Potential-Flow Streamlines + Matrix Tracer Packets
        # ------------------------------------------------------------------
        usable_rows = max(4, bot_rail - top_rail - 2)
        n_streams = 9 if rows >= 30 else (7 if rows >= 20 else 5)
        y_start_lo = top_rail + 2.0
        y_start_hi = bot_rail - 2.0
        y_span = max(1.0, y_start_hi - y_start_lo)

        # Airfoil bounding box in cell coordinates for quick exclusion
        min_wx = min(p[0] for p in poly)
        max_wx = max(p[0] for p in poly)
        min_wy = min(p[1] for p in poly)
        max_wy = max(p[1] for p in poly)
        box_x0 = max(1, int(math.floor(min_wx * 2.0)) - 1)
        box_x1 = min(cols - 2, int(math.ceil(max_wx * 2.0)) + 1)
        box_y0 = max(top_rail + 1, int(math.floor(min_wy)) - 1)
        box_y1 = min(bot_rail - 1, int(math.ceil(max_wy)) + 1)

        packet_period = 14.5
        packet_len = 5.4
        adv_speed = 7.4 + 0.55 * (v_inf - 42.0)

        for si in range(n_streams):
            frac = si / max(1, n_streams - 1)
            y_cur = y_start_lo + frac * y_span

            # Smoke-rake injector nozzle tick
            iy0 = int(round(y_cur))
            if top_rail < iy0 < bot_rail:
                surf.set_glyph(rake_col, iy0, "├", fg=frame_fg, attrs=0)  # type: ignore[arg-type]
                surf.set_glyph(rake_col + 1, iy0, "▸", fg=flow_lut[int(flow_max * 0.72)], attrs=0)

            tau = 0.0
            stream_phase = hash2d(si, 13, 7) * packet_period

            for x in range(inlet_x + 1, cols - 1):
                px_w = x * 0.5
                vx, vy = _velocity(px_w, y_cur)
                spd = math.hypot(vx, vy)
                slope = clamp(vy / max(0.28, vx), -1.1, 1.1)

                # Soft boundary guard so streamlines never pierce inside the airfoil
                if (min_wx - 0.7) <= px_w <= (max_wx + 0.7) and (min_wy - 0.9) <= y_cur <= (max_wy + 0.9):
                    in_wing = _point_in_poly(px_w, y_cur, poly)
                    d_wing, nx, ny = _closest_edge_info(px_w, y_cur, poly)
                    if in_wing:
                        push = d_wing + 0.62
                        y_cur += ny * push
                    elif d_wing < 0.58:
                        y_cur += ny * (0.58 - d_wing)

                y_cur = clamp(y_cur, top_rail + 1.15, bot_rail - 1.15)
                iy = int(round(y_cur))

                if top_rail < iy < bot_rail:
                    # Suction-peak acceleration highlight over upper camber
                    suction = clamp((spd - 1.03) / 0.52)
                    dist_behind = (t * adv_speed + stream_phase - tau) % packet_period
                    near_wing = (min_wx - 3.5) <= px_w <= (max_wx + 4.0)

                    if dist_behind < 0.70:
                        # Bright Matrix smoke-rake packet head
                        if suction > 0.42:
                            head_ch = SPARKLE_GLYPHS[5] if (x + int(t * 10)) % 3 == 0 else "*"
                        else:
                            head_ch = ">" if abs(slope) < 0.35 else _flow_contour_glyph(slope)
                        surf.set_glyph(x, iy, head_ch, fg=head_fg, attrs=1)
                    elif dist_behind < 2.55:
                        # Active mid-body streak
                        energy = 1.0 - (dist_behind - 0.70) / (packet_len - 0.70)
                        if abs(slope) > 0.28:
                            ch = _flow_contour_glyph(slope)
                        else:
                            mut = int(hash2d(x, si, int(t * 8.0)) * 4.0)
                            ch = ("─", "~", ">", "=")[mut]
                        c_idx = int(clamp(0.46 + 0.40 * energy + 0.22 * suction) * flow_max)
                        surf.set_glyph(x, iy, ch, fg=flow_lut[c_idx], attrs=0)
                    elif dist_behind < packet_len:
                        # Decaying dim wake
                        if abs(slope) > 0.34:
                            ch = _flow_contour_glyph(slope)
                        else:
                            ch = ":" if dist_behind < 3.8 else "·"
                        c_idx = int(clamp(0.16 + 0.28 * suction) * flow_max)
                        surf.set_glyph(x, iy, ch, fg=flow_lut[c_idx], attrs=2)
                    elif near_wing or suction > 0.18 or ((x + si * 2) & 1) == 0:
                        # Ambient streamline guide (continuous near wing, airy dotted far-field)
                        if near_wing or suction > 0.18:
                            ch = _flow_contour_glyph(slope)
                            c_idx = int(clamp(0.12 + 0.44 * suction) * flow_max)
                            attrs = 0 if suction > 0.55 else 2
                        else:
                            ch = "·"
                            c_idx = int(0.12 * flow_max)
                            attrs = 2
                        surf.set_glyph(x, iy, ch, fg=flow_lut[c_idx], attrs=attrs)

                # Advance streamline by 1 column (dx_phys = 0.5)
                y_next = y_cur + slope * 0.5
                ds = math.hypot(0.5, y_next - y_cur)
                tau += ds / max(0.45, spd)
                y_cur = y_next

        # ------------------------------------------------------------------
        # Layer 3: Alternating Karman Trailing Vortex Eddies
        # ------------------------------------------------------------------
        shed_interval = 0.46
        latest_idx = int(t / shed_interval)
        v_convect = 6.6
        for idx in range(max(0, latest_idx - 6), latest_idx + 1):
            age = t - idx * shed_interval
            if age < 0.0:
                continue
            vx_w = te_x + 0.45 + age * v_convect
            if vx_w * 2.0 >= cols - 2:
                continue
            sgn = 1.0 if (idx & 1) == 0 else -1.0
            vy_w = te_y + sgn * (0.48 + 0.68 * smoothstep(0.0, 1.3, age)) + 0.18 * math.sin(age * 3.4)
            energy = math.exp(-age * 0.58)
            if energy < 0.15:
                continue

            r_eddy = 0.80 + 0.72 * smoothstep(0.0, 2.1, age)
            cx_cell = int(round(vx_w * 2.0))
            cy_cell = int(round(vy_w))

            ex0 = max(inlet_x + 1, cx_cell - 4)
            ex1 = min(cols - 2, cx_cell + 4)
            ey0 = max(top_rail + 1, cy_cell - 2)
            ey1 = min(bot_rail - 1, cy_cell + 2)

            for y in range(ey0, ey1 + 1):
                dy = y - vy_w
                for x in range(ex0, ex1 + 1):
                    dx = x * 0.5 - vx_w
                    r = math.hypot(dx, dy)
                    if r > r_eddy + 0.35:
                        continue
                    if r < 0.42:
                        core_ch = "@" if energy > 0.56 else ("○" if energy > 0.32 else "◌")
                        c_idx = int(clamp(energy * 1.15) * vortex_max)
                        surf.set_glyph(x, y, core_ch, fg=vortex_lut[c_idx], attrs=1 if energy > 0.62 else 0)
                    else:
                        ang = math.atan2(dy, dx)
                        swirl = math.sin(ang * 2.0 - sgn * t * 6.2 + r * 2.3)
                        if swirl < 0.08:
                            continue
                        tang_ang = math.atan2(sgn * dx, -sgn * dy) % math.pi
                        if energy < 0.34:
                            wisp = "░" if swirl > 0.55 else "·"
                        elif tang_ang < 0.16 * math.pi or tang_ang >= 0.84 * math.pi:
                            wisp = "~" if swirl > 0.45 else "─"
                        elif tang_ang < 0.38 * math.pi:
                            wisp = "\\"
                        elif tang_ang < 0.62 * math.pi:
                            wisp = "(" if dx < 0.0 else ")"
                        else:
                            wisp = "/"
                        ring_e = energy * (1.0 - smoothstep(0.4, r_eddy + 0.35, r) * 0.45)
                        c_idx = int(clamp(ring_e) * vortex_max)
                        surf.set_glyph(x, y, wisp, fg=vortex_lut[c_idx], attrs=0 if ring_e > 0.52 else 2)

        # ------------------------------------------------------------------
        # Layer 4: Cambered NACA Airfoil (Directional Contours + Volume Shade)
        # ------------------------------------------------------------------
        for y in range(box_y0, box_y1 + 1):
            bayer_row = BAYER4[y & 3]
            for x in range(box_x0, box_x1 + 1):
                px_w = x * 0.5
                py_w = float(y)

                # Local chordwise & normal coordinates for fast exclusion & spar shading
                dx_le = px_w - le_x
                dy_le = py_w - le_y
                u_c = (dx_le * cos_a + dy_le * sin_a) / chord_phys
                v_c = (dx_le * sin_a - dy_le * cos_a) / chord_phys
                if u_c < -0.10 or u_c > 1.08 or abs(v_c) > 0.25:
                    continue

                inside = _point_in_poly(px_w, py_w, poly)
                dist_edge, nx, ny = _closest_edge_info(px_w, py_w, poly)
                sd = -dist_edge if inside else dist_edge
                skin_thresh = 0.27 + 0.15 * abs(ny)

                if abs(sd) <= skin_thresh:
                    # Crisp directional airfoil contour skin
                    tx, ty = -ny, nx
                    ch = _contour_glyph(tx, ty, clamp(u_c), ny)
                    is_upper = ny < -0.15
                    is_nose = u_c < 0.08
                    if is_nose or (is_upper and 0.12 <= u_c <= 0.55):
                        fg = lerp_rgb(wing_lut[-1], head_fg, 0.32 if is_upper else 0.18)
                        attrs = 1
                    elif is_upper:
                        fg = wing_lut[int(wing_max * 0.82)]
                        attrs = 1
                    else:
                        fg = wing_lut[int(wing_max * 0.46)]
                        attrs = 0
                    surf.set_glyph(x, y, ch, fg=fg, attrs=attrs)
                elif inside:
                    # Interior shaded volume (composite █ ▓ ▒ ░ + structural spar cue)
                    is_spar = abs(u_c - 0.25) < 0.028 or abs(u_c - 0.62) < 0.022
                    depth = clamp(dist_edge / (0.11 * chord_phys))
                    illum = clamp(0.36 + 0.34 * clamp(v_c * 6.0 + 0.5) + 0.28 * depth + bayer_row[x & 3] * 0.18)
                    if is_spar:
                        ch = "▓" if illum > 0.5 else "▒"
                        c_idx = int(clamp(illum * 0.9 + 0.1) * wing_max)
                        surf.set_glyph(x, y, ch, fg=wing_lut[c_idx], attrs=0)
                    else:
                        s_idx = min(4, max(1, int(illum * 4.99)))
                        attrs = 1 if illum > 0.80 else (2 if illum < 0.34 else 0)
                        c_idx = int(illum * wing_max)
                        surf.set_glyph(x, y, SHADE_BLOCKS[s_idx], fg=wing_lut[c_idx], attrs=attrs)

        # ------------------------------------------------------------------
        # Layer 5: Minimal Telemetry HUD
        # ------------------------------------------------------------------
        title_badge = " NACA-4417 · WIND TUNNEL "
        if cols > len(title_badge) + 12:
            tx_pos = max(inlet_x + 2, (cols - len(title_badge)) // 2)
            surf.draw_text(tx_pos, 0, title_badge, fg=label_dim_fg, attrs=2)

        aoa_sign = "+" if aoa_deg >= 0 else ""
        if cols >= 92:
            telem_pairs = (
                ("AoA ", f"{aoa_sign}{aoa_deg:4.1f}°  "),
                ("V∞ ", f"{v_inf:4.1f} m/s  "),
                ("Cl ", f"{cl:4.2f}  "),
                ("Re ", "2.4e5"),
            )
        else:
            telem_pairs = (
                ("AoA ", f"{aoa_sign}{aoa_deg:4.1f}° "),
                ("V∞ ", f"{v_inf:4.1f} "),
                ("Cl ", f"{cl:4.2f}"),
            )

        hud_len = sum(len(k) + len(v) for k, v in telem_pairs)
        hx = max(inlet_x + 1, cols - hud_len - 2)
        hy = rows - 1
        for k, v in telem_pairs:
            surf.draw_text(hx, hy, k, fg=label_dim_fg, attrs=2)
            hx += len(k)
            surf.draw_text(hx, hy, v, fg=value_fg, attrs=0)
            hx += len(v)

    return _render


def main() -> None:
    """Run the Aerodynamic Wind-Tunnel Streamlines animation standalone."""
    run_standalone(create_renderer, TITLE, DESCRIPTION, PALETTES)
