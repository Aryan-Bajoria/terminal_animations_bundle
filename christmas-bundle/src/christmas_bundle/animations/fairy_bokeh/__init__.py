#!/usr/bin/env python3
"""Fairy-Light Bokeh Curtain animation (ANSI Character Art + Shaded Blocks)."""

from __future__ import annotations

import math
from dataclasses import dataclass
from typing import Callable

from christmas_bundle.engine import (
    SHADE_BLOCKS,
    SPARKLE_GLYPHS,
    DiffSurface,
    build_oklab_lut,
    clamp,
    hash2d,
    run_standalone,
    scale_rgb,
    smoothstep,
)

SLUG = "bokeh"
TITLE = "Fairy-Light Bokeh Curtain"
DESCRIPTION = (
    "Dreamy ANSI fairy-light curtain with draped catenary wires, Matrix light strands, "
    "and circular bokeh across three parallax depth planes."
)
MODALITY = "ANSI Character Art + Shaded Blocks"
PALETTES = ("warm", "festive", "arctic")

_LUT_SIZE = 48
_TWINKLE_STEPS = 18
_TAU = math.tau

# 4x4 Bayer ordered dithering offsets in [-0.5, +0.5) for crisp shade transitions.
_BAYER4: tuple[tuple[float, ...], ...] = (
    (0.0 / 16.0 - 0.5, 8.0 / 16.0 - 0.5, 2.0 / 16.0 - 0.5, 10.0 / 16.0 - 0.5),
    (12.0 / 16.0 - 0.5, 4.0 / 16.0 - 0.5, 14.0 / 16.0 - 0.5, 6.0 / 16.0 - 0.5),
    (3.0 / 16.0 - 0.5, 11.0 / 16.0 - 0.5, 1.0 / 16.0 - 0.5, 9.0 / 16.0 - 0.5),
    (15.0 / 16.0 - 0.5, 7.0 / 16.0 - 0.5, 13.0 / 16.0 - 0.5, 5.0 / 16.0 - 0.5),
)

RGB = tuple[int, int, int]

_PALETTE_SPECS: dict[str, dict[str, object]] = {
    "warm": {
        "wire": (118, 88, 68),
        "families": (
            [(36, 18, 6), (168, 96, 20), (248, 192, 68), (255, 246, 208)],
            [(46, 18, 10), (188, 78, 28), (252, 148, 64), (255, 236, 198)],
            [(48, 20, 26), (182, 72, 84), (246, 152, 156), (255, 234, 232)],
            [(42, 32, 20), (158, 130, 88), (236, 210, 158), (255, 252, 238)],
        ),
    },
    "festive": {
        "wire": (96, 86, 116),
        "families": (
            [(50, 10, 18), (194, 34, 56), (255, 116, 132), (255, 226, 228)],
            [(10, 44, 28), (24, 162, 92), (102, 240, 162), (226, 255, 238)],
            [(44, 22, 6), (182, 114, 20), (252, 200, 74), (255, 248, 212)],
            [(48, 12, 38), (182, 46, 128), (246, 134, 202), (255, 226, 244)],
        ),
    },
    "arctic": {
        "wire": (74, 102, 136),
        "families": (
            [(12, 40, 74), (30, 154, 222), (126, 232, 255), (236, 252, 255)],
            [(22, 28, 82), (86, 106, 222), (176, 192, 255), (242, 246, 255)],
            [(12, 48, 58), (36, 172, 176), (136, 242, 236), (236, 255, 254)],
            [(34, 44, 68), (126, 152, 194), (208, 228, 252), (250, 253, 255)],
        ),
    },
}

_NEAR_CORES = ("●", "▓", "*", "✧", "✦")
_SHADE_SOFT = SHADE_BLOCKS[1]   # ░
_SHADE_MID = SHADE_BLOCKS[2]    # ▒
_SHADE_DENSE = SHADE_BLOCKS[3]  # ▓


@dataclass(slots=True)
class _StrandSpec:
    x_frac: float
    y_end_frac: float
    sway_amp: float
    sway_freq: float
    phase: float
    pulse_speed: float
    pulse_period: float
    pulse_phase: float
    family: int


@dataclass(slots=True)
class _OrbSpec:
    plane: int           # 0=far, 1=mid aperture ring, 2=near sparkling bulb
    strand_idx: int      # >=0 if hung on a curtain strand, else -1
    u: float             # vertical drop fraction along strand or canvas
    x_frac: float
    radius: float        # in aspect-compensated units (dx * 0.5, dy)
    family: int
    freq: float
    twinkle_freq: float
    phase: float
    sway_amp: float
    sway_freq: float
    has_tail: bool


class _SceneCache:
    """Geometry and flat scratch buffers cached per terminal size."""

    def __init__(self, cols: int, rows: int) -> None:
        self.cols = cols
        self.rows = rows
        self.n_cells = cols * rows
        # Maintain circularity and clean proportions at both 80x24 and 110x36.
        self.scale = clamp(min((cols * 0.5) / 55.0, rows / 36.0), 0.72, 1.25)
        self.n_swags = 3 if cols >= 68 else 2
        self.sag_rows = clamp(rows * 0.11, 2.2, 4.4)

        self.strands = self._build_strands()
        self.orbs = self._build_orbs(len(self.strands))

        self.acc_r = [0] * self.n_cells
        self.acc_g = [0] * self.n_cells
        self.acc_b = [0] * self.n_cells
        self.best_plane = [-1] * self.n_cells
        self.best_prio = [0.0] * self.n_cells
        self.best_glyph = [" "] * self.n_cells
        self.best_attrs = [0] * self.n_cells
        self.touched: list[int] = []

    def _build_strands(self) -> tuple[_StrandSpec, ...]:
        n_strands = 13 if self.cols >= 92 else 10
        strands: list[_StrandSpec] = []
        for i in range(n_strands):
            u = (i + 0.5) / n_strands
            jitter = (hash2d(i, 11, 101) - 0.5) * (0.35 / n_strands)
            x_frac = clamp(0.06 + u * 0.88 + jitter, 0.05, 0.95)
            # Rhythmic alternating curtain hem (short / medium / long drops).
            hem_wave = 0.5 + 0.5 * math.sin(i * 1.65 + 0.4)
            y_end_frac = 0.38 + hem_wave * 0.46 + hash2d(i, 23, 101) * 0.06
            strands.append(
                _StrandSpec(
                    x_frac=x_frac,
                    y_end_frac=clamp(y_end_frac, 0.34, 0.90),
                    sway_amp=0.55 + hash2d(i, 31, 101) * 0.85,
                    sway_freq=0.55 + hash2d(i, 41, 101) * 0.45,
                    phase=hash2d(i, 53, 101) * _TAU,
                    pulse_speed=4.2 + hash2d(i, 61, 101) * 4.0,
                    pulse_period=18.0 + hash2d(i, 71, 101) * 14.0,
                    pulse_phase=hash2d(i, 83, 101) * 24.0,
                    family=i % 4,
                )
            )
        return tuple(strands)

    def _build_orbs(self, n_strands: int) -> tuple[_OrbSpec, ...]:
        orbs: list[_OrbSpec] = []
        s = self.scale

        # Plane 0: 9 large/medium out-of-focus background halos.
        far_count = 9 if self.cols >= 88 else 7
        for i in range(far_count):
            gx = (i + 0.5) / far_count
            gy = ((i * 0.6180339887) % 1.0)
            x_frac = clamp(0.08 + gx * 0.84 + (hash2d(i, 5, 202) - 0.5) * 0.06, 0.07, 0.93)
            y_frac = clamp(0.20 + gy * 0.64, 0.18, 0.86)
            orbs.append(
                _OrbSpec(
                    plane=0,
                    strand_idx=-1,
                    u=y_frac,
                    x_frac=x_frac,
                    radius=(2.6 + hash2d(i, 9, 202) * 1.45) * s,
                    family=(i * 3 + 1) % 4,
                    freq=0.24 + hash2d(i, 13, 202) * 0.22,
                    twinkle_freq=0.45 + hash2d(i, 17, 202) * 0.35,
                    phase=hash2d(i, 21, 202) * _TAU,
                    sway_amp=0.35,
                    sway_freq=0.42 + hash2d(i, 29, 202) * 0.25,
                    has_tail=False,
                )
            )

        # Plane 1: 10 crisp optical lens-aperture bokeh rings.
        mid_count = 10 if self.cols >= 88 else 8
        for i in range(mid_count):
            gx = (i + 0.42) / mid_count
            gy = ((i * 0.3819660113 + 0.23) % 1.0)
            attach = i % 2 == 0
            s_idx = (i * 3 + 1) % n_strands if attach else -1
            orbs.append(
                _OrbSpec(
                    plane=1,
                    strand_idx=s_idx,
                    u=0.22 + gy * 0.68 if attach else 0.19 + gy * 0.67,
                    x_frac=clamp(0.08 + gx * 0.84 + (hash2d(i, 7, 303) - 0.5) * 0.05, 0.06, 0.94),
                    radius=(1.95 + hash2d(i, 15, 303) * 1.05) * s,
                    family=(i + 2) % 4,
                    freq=0.34 + hash2d(i, 19, 303) * 0.28,
                    twinkle_freq=0.70 + hash2d(i, 27, 303) * 0.55,
                    phase=hash2d(i, 33, 303) * _TAU,
                    sway_amp=0.55 + hash2d(i, 39, 303) * 0.35,
                    sway_freq=0.55 + hash2d(i, 45, 303) * 0.30,
                    has_tail=False,
                )
            )

        # Plane 2: 9 bright sparkling fairy-light bulbs anchored to curtain strands.
        near_count = 9 if self.cols >= 88 else 7
        for i in range(near_count):
            s_idx = int((i + 0.5) * n_strands / near_count) % n_strands
            gy = ((i * 0.6180339887 + 0.14) % 1.0)
            orbs.append(
                _OrbSpec(
                    plane=2,
                    strand_idx=s_idx,
                    u=clamp(0.24 + gy * 0.68, 0.20, 0.94),
                    x_frac=0.5,
                    radius=(1.35 + hash2d(i, 12, 404) * 0.65) * s,
                    family=(i * 5 + 2) % 4,
                    freq=0.45 + hash2d(i, 18, 404) * 0.35,
                    twinkle_freq=1.05 + hash2d(i, 24, 404) * 0.85,
                    phase=hash2d(i, 30, 404) * _TAU,
                    sway_amp=0.75,
                    sway_freq=0.65,
                    has_tail=True,
                )
            )

        return tuple(orbs)


def _catenary_y(
    x: int,
    cols: int,
    n_swags: int,
    sag_rows: float,
    y_base: float,
    t: float,
    phase_shift: float = 0.0,
) -> tuple[float, float, float]:
    """Return (y, swag_u, aspect-compensated slope) along the top draped wire."""
    u_total = (x + 0.5) / cols
    pos = u_total * n_swags + phase_shift
    swag_u = pos - math.floor(pos)
    wind = math.sin(t * 0.85 + u_total * 5.2 + phase_shift * 2.0) * 0.16
    y = y_base + sag_rows * 4.0 * swag_u * (1.0 - swag_u) + wind
    span_cols = max(1.0, cols / n_swags)
    dy_dx = 4.0 * sag_rows * (1.0 - 2.0 * swag_u) / span_cols
    return y, swag_u, dy_dx * 2.0


def _catenary_glyph(swag_u: float, slope_vis: float, is_bg: bool, is_peak: bool) -> str:
    if is_peak:
        return "·" if is_bg else "┬"
    if slope_vis > 0.55:
        return "\\"
    if slope_vis < -0.55:
        return "/"
    if 0.36 <= swag_u <= 0.64:
        return "-" if is_bg else "_"
    return "~" if not is_bg else "-"


def _quantize_rgb(r: int, g: int, b: int) -> RGB:
    return (
        min(255, (r + 4) & ~7),
        min(255, (g + 4) & ~7),
        min(255, (b + 4) & ~7),
    )


def create_renderer(palette: str = PALETTES[0]) -> Callable[[DiffSurface, float, float], None]:
    """Create a stateful 60 FPS ANSI renderer for the Fairy-Light Bokeh Curtain."""
    spec = _PALETTE_SPECS.get(palette, _PALETTE_SPECS[PALETTES[0]])
    wire_rgb: RGB = spec["wire"]  # type: ignore[assignment]
    wire_dim = scale_rgb(wire_rgb, 0.72)
    wire_bg = scale_rgb(wire_rgb, 0.45)

    family_stops = spec["families"]  # type: ignore[assignment]
    luts = tuple(build_oklab_lut(stops, size=_LUT_SIZE) for stops in family_stops)

    cache: _SceneCache | None = None

    def _splat(
        sc: _SceneCache,
        x: int,
        y: int,
        plane: int,
        prio: float,
        glyph: str,
        rgb: RGB,
        attrs: int,
        add_light: bool = True,
    ) -> None:
        if not (0 <= x < sc.cols and 0 <= y < sc.rows):
            return
        idx = y * sc.cols + x
        if sc.best_plane[idx] == -1:
            sc.touched.append(idx)
            sc.best_plane[idx] = plane
            sc.best_prio[idx] = prio
            sc.best_glyph[idx] = glyph
            sc.best_attrs[idx] = attrs
        elif plane > sc.best_plane[idx] or (plane == sc.best_plane[idx] and prio > sc.best_prio[idx]):
            sc.best_plane[idx] = plane
            sc.best_prio[idx] = prio
            sc.best_glyph[idx] = glyph
            sc.best_attrs[idx] = attrs

        if add_light:
            sc.acc_r[idx] += rgb[0]
            sc.acc_g[idx] += rgb[1]
            sc.acc_b[idx] += rgb[2]

    def render_frame(surf: DiffSurface, t: float, _dt: float) -> None:
        nonlocal cache
        cols = surf.cols
        rows = surf.rows
        if cache is None or cache.cols != cols or cache.rows != rows:
            cache = _SceneCache(cols, rows)

        sc = cache
        lut_max = _LUT_SIZE - 1
        n_swags = sc.n_swags
        sag_rows = sc.sag_rows

        # 1. Draped ASCII catenary wires across the upper canopy (foreground + soft shadow swag).
        peak_step = 0.5 * n_swags / max(1, cols)
        for x in range(cols):
            y_bg, su_bg, sl_bg = _catenary_y(x, cols, n_swags, sag_rows * 1.15, 0.85, t, 0.5)
            iy_bg = int(round(y_bg))
            if 0 <= iy_bg < rows:
                is_peak_bg = su_bg < peak_step or su_bg > 1.0 - peak_step
                g_bg = ":" if (x % 5 == 0 and not is_peak_bg) else _catenary_glyph(su_bg, sl_bg, True, is_peak_bg)
                _splat(sc, x, iy_bg, 0, 0.08, g_bg, wire_bg, 2)

            y_fg, su_fg, sl_fg = _catenary_y(x, cols, n_swags, sag_rows, 0.25, t, 0.0)
            iy_fg = int(round(y_fg))
            if 0 <= iy_fg < rows:
                is_peak_fg = su_fg < peak_step or su_fg > 1.0 - peak_step
                g_fg = _catenary_glyph(su_fg, sl_fg, False, is_peak_fg)
                fg_wire = wire_rgb if is_peak_fg else wire_dim
                _splat(sc, x, iy_fg, 2, 0.34, g_fg, fg_wire, 0 if is_peak_fg else 2)

        # 2. Vertical Matrix-style hanging fairy-light curtain strands.
        strand_top_xy: list[tuple[float, float, float]] = []
        for s_idx, strand in enumerate(sc.strands):
            anchor_x = strand.x_frac * (cols - 1)
            ax_int = clamp(int(round(anchor_x)), 0, cols - 1)
            y_wire, _, _ = _catenary_y(int(ax_int), cols, n_swags, sag_rows, 0.25, t, 0.0)
            y_start = int(round(y_wire)) + 1
            y_end = min(rows - 1, int(round(strand.y_end_frac * rows)))
            span = max(1.0, float(y_end - y_start))
            strand_top_xy.append((anchor_x, float(y_start), float(y_end)))

            lut = luts[strand.family]
            pulse_pos = ((t * strand.pulse_speed + strand.pulse_phase) % strand.pulse_period) - 2.0

            for y in range(y_start, y_end + 1):
                frac = (y - y_start) / span
                sway = math.sin(t * strand.sway_freq + strand.phase - frac * 1.35) * strand.sway_amp * (frac ** 1.15)
                x = int(round(anchor_x + sway))
                dist_pulse = pulse_pos - (y - y_start)

                if 0.0 <= dist_pulse < 1.1:
                    # Bright Matrix-style light-drop head traveling down the filament.
                    head_glyph = "✧" if (int(t * 6.0 + s_idx) & 1) == 0 else "✦"
                    _splat(sc, x, y, 1, 0.44, head_glyph, lut[lut_max - 4], 1)
                elif 1.1 <= dist_pulse < 5.0:
                    decay = 1.0 - (dist_pulse - 1.1) / 3.9
                    q_idx = int(clamp(decay, 0.0, 1.0) * (lut_max * 0.65))
                    tail_glyph = ":" if decay > 0.55 else ("·" if decay > 0.25 else ".")
                    _splat(sc, x, y, 1, 0.30 + decay * 0.1, tail_glyph, scale_rgb(lut[q_idx], 0.72), 2)
                else:
                    # Airy dark-space-friendly vertical wire filament.
                    if (y + s_idx) % 2 == 0 or frac < 0.18:
                        fil_glyph = "|" if (y - y_start) < 2 else (":" if (y % 3 != 0) else "·")
                        _splat(sc, x, y, 1, 0.14, fil_glyph, wire_dim, 2)

        # 3. Three parallax depth planes of circular optical bokeh discs.
        for o_idx, orb in enumerate(sc.orbs):
            if orb.strand_idx >= 0:
                ax, y0, y1 = strand_top_xy[orb.strand_idx]
                span = max(1.0, y1 - y0)
                cy = y0 + orb.u * span
                strand = sc.strands[orb.strand_idx]
                sway = math.sin(t * strand.sway_freq + strand.phase - orb.u * 1.35) * strand.sway_amp * (orb.u ** 1.15)
                cx = ax + sway
            else:
                cx = orb.x_frac * (cols - 1) + math.sin(t * orb.sway_freq + orb.phase) * orb.sway_amp
                cy = orb.u * (rows - 1) + math.cos(t * orb.sway_freq * 0.7 + orb.phase) * 0.22

            # Asynchronous breathing + subtle secondary twinkle quantized for low PTY churn.
            breath = 0.5 + 0.5 * math.sin(t * orb.freq + orb.phase)
            twinkle = 0.5 + 0.5 * math.sin(t * orb.twinkle_freq + orb.phase * 1.7)
            energy_raw = 0.38 + 0.44 * breath + 0.18 * (twinkle * twinkle)
            energy = round(energy_raw * _TWINKLE_STEPS) / _TWINKLE_STEPS

            r_eff = orb.radius * (0.94 + 0.08 * breath)
            inv_r = 1.0 / max(0.5, r_eff)
            rx = int(math.ceil(r_eff * 2.0)) + 1
            ry = int(math.ceil(r_eff)) + 1
            cx_i = int(round(cx))
            cy_i = int(round(cy))
            x_min = max(0, cx_i - rx)
            x_max = min(cols - 1, cx_i + rx)
            y_min = max(0, cy_i - ry)
            y_max = min(rows - 1, cy_i + ry)

            lut = luts[orb.family]
            plane = orb.plane

            if plane == 0:
                # Far plane: soft dim ░ and · halos breathing slowly.
                base_idx = int(clamp(0.28 + energy * 0.40, 0.0, 1.0) * lut_max)
                halo_rgb = scale_rgb(lut[base_idx], 0.44)
                inner_rgb = scale_rgb(lut[max(0, base_idx - 6)], 0.30)
                for y in range(y_min, y_max + 1):
                    dy = y - cy
                    b_row = _BAYER4[y & 3]
                    for x in range(x_min, x_max + 1):
                        dx = (x - cx) * 0.5
                        nr = math.hypot(dx, dy) * inv_r
                        if nr > 1.06:
                            continue
                        b_off = b_row[x & 3]
                        # Soft porous halo with airy open center.
                        ring_density = smoothstep(1.06, 0.65, nr) * (0.36 + 0.42 * smoothstep(0.15, 0.78, nr))
                        dithered = ring_density + b_off * 0.34
                        if dithered > 0.38:
                            glyph = _SHADE_SOFT if dithered > 0.55 else "·"
                            rgb = halo_rgb if nr > 0.55 else inner_rgb
                            _splat(sc, x, y, 0, 0.25 + energy * 0.25, glyph, rgb, 2)

            elif plane == 1:
                # Mid plane: crisp circular optical lens-aperture bokeh rings.
                rim_idx = int(clamp(0.45 + energy * 0.44, 0.0, 1.0) * lut_max)
                rim_rgb = scale_rgb(lut[rim_idx], 0.76)
                feather_rgb = scale_rgb(lut[max(0, rim_idx - 10)], 0.46)
                core_rgb = scale_rgb(lut[max(0, rim_idx - 16)], 0.24)
                for y in range(y_min, y_max + 1):
                    dy = y - cy
                    b_row = _BAYER4[y & 3]
                    for x in range(x_min, x_max + 1):
                        dx = (x - cx) * 0.5
                        nr = math.hypot(dx, dy) * inv_r
                        if nr > 1.04:
                            continue
                        if nr >= 0.66:
                            # Crisp aperture ring perimeter.
                            ring_val = 1.0 - abs(nr - 0.86) / 0.22
                            if ring_val + b_row[x & 3] * 0.28 < 0.22:
                                continue
                            adx = abs(dx)
                            ady = abs(dy)
                            if nr >= 0.90 and adx > ady * 1.35:
                                glyph = "(" if dx < 0.0 else ")"
                            elif nr >= 0.92 and adx < 0.70 and dy != 0.0:
                                glyph = "~" if energy > 0.62 else "─"
                            elif ring_val > 0.68:
                                glyph = _SHADE_MID if energy > 0.56 else "○"
                            elif ring_val > 0.42:
                                glyph = "◦" if (x + y) % 3 == 0 else _SHADE_SOFT
                            else:
                                glyph = _SHADE_SOFT
                            attrs = 0 if ring_val > 0.52 and energy > 0.52 else 2
                            rgb = rim_rgb if attrs == 0 else feather_rgb
                            _splat(sc, x, y, 1, 0.62 + ring_val * 0.28, glyph, rgb, attrs)
                        else:
                            # Translucent hollow interior so background bokeh shines through.
                            if b_row[x & 3] > 0.26 and energy > 0.55:
                                glyph = "·" if nr < 0.35 else _SHADE_SOFT
                                _splat(sc, x, y, 1, 0.48, glyph, core_rgb, 2)

            else:
                # Near plane: bright bold sparkling bulbs + vertical Matrix light-trail tails.
                core_idx = int(clamp(0.70 + energy * 0.30, 0.0, 1.0) * lut_max)
                mid_idx = max(0, core_idx - 10)
                outer_idx = max(0, core_idx - 20)
                core_rgb = lut[core_idx]
                corona_rgb = scale_rgb(lut[mid_idx], 0.85)
                halo_rgb = scale_rgb(lut[outer_idx], 0.52)

                shimmer_tick = int(t * 4.5 + o_idx * 3)
                peak_twinkle = twinkle > 0.72 and breath > 0.52

                for y in range(y_min, y_max + 1):
                    dy = y - cy
                    b_row = _BAYER4[y & 3]
                    for x in range(x_min, x_max + 1):
                        dx = (x - cx) * 0.5
                        nr = math.hypot(dx, dy) * inv_r
                        if nr > 1.15:
                            continue
                        if nr <= 0.38:
                            if peak_twinkle:
                                glyph = SPARKLE_GLYPHS[5] if (shimmer_tick & 1) == 0 else SPARKLE_GLYPHS[4]
                            else:
                                glyph = _NEAR_CORES[(shimmer_tick + x + y) % len(_NEAR_CORES)]
                            _splat(sc, x, y, 2, 0.96, glyph, core_rgb, 1)
                        elif nr <= 0.74:
                            if abs(dx) < 0.28 or abs(dy) < 0.45:
                                glyph = "+" if peak_twinkle else _SHADE_DENSE
                            else:
                                glyph = _SHADE_MID if nr > 0.55 else _SHADE_DENSE
                            attrs = 1 if (peak_twinkle and nr < 0.56) else 0
                            _splat(sc, x, y, 2, 0.78, glyph, corona_rgb, attrs)
                        else:
                            if (1.15 - nr) + b_row[x & 3] * 0.30 < 0.16:
                                continue
                            adx = abs(dx)
                            ady = abs(dy)
                            if adx > ady * 1.45 and nr > 0.92:
                                glyph = "(" if dx < 0.0 else ")"
                            else:
                                glyph = _SHADE_SOFT if nr < 0.98 else "·"
                            _splat(sc, x, y, 2, 0.56, glyph, halo_rgb, 2)

                # Diffraction cross-rays on twinkle peaks outside the bulb corona.
                if peak_twinkle:
                    ray_rgb = scale_rgb(core_rgb, 0.78)
                    ray_dx = max(2, rx)
                    ray_dy = max(1, ry)
                    _splat(sc, cx_i - ray_dx, cy_i, 2, 0.50, "-", ray_rgb, 0, add_light=False)
                    _splat(sc, cx_i + ray_dx, cy_i, 2, 0.50, "-", ray_rgb, 0, add_light=False)
                    _splat(sc, cx_i, cy_i - ray_dy, 2, 0.50, "|", ray_rgb, 0, add_light=False)

                # Subtle vertical Matrix light-trail tail below near-plane bulbs.
                if orb.has_tail:
                    tail_len = 3 if energy > 0.68 else 2
                    for dy_t in range(1, tail_len + 1):
                        ty = cy_i + ry + dy_t - 1
                        if ty >= rows:
                            break
                        fade = 1.0 - (dy_t - 1) / max(1, tail_len)
                        t_glyph = ":" if fade > 0.6 else ("·" if fade > 0.3 else ".")
                        t_rgb = scale_rgb(lut[mid_idx], 0.48 * fade)
                        _splat(sc, cx_i, ty, 2, 0.42, t_glyph, t_rgb, 2, add_light=False)

        # 4. Flush active cells onto transparent native terminal background and reset scratch state.
        surf.clear_back(None)
        for idx in sc.touched:
            glyph = sc.best_glyph[idx]
            if glyph != " ":
                fg = _quantize_rgb(sc.acc_r[idx], sc.acc_g[idx], sc.acc_b[idx])
                surf.set_glyph(idx % cols, idx // cols, glyph, fg, sc.best_attrs[idx])
            sc.best_plane[idx] = -1
            sc.acc_r[idx] = 0
            sc.acc_g[idx] = 0
            sc.acc_b[idx] = 0
        sc.touched.clear()

    return render_frame


def main() -> None:
    run_standalone(create_renderer, TITLE, DESCRIPTION, PALETTES)
