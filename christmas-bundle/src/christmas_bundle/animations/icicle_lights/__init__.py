"""Cascading Icicle Lights — Matrix-meets-winter ANSI terminal animation."""

from __future__ import annotations

import math
from dataclasses import dataclass
from typing import Callable

from christmas_bundle.engine import (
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

SLUG = "icicles"
TITLE = "Cascading Icicle Lights"
DESCRIPTION = (
    "Snow-capped winter eaves with tapered ANSI icicles, golden-ratio "
    "cascading Matrix LED pulses, and luminous falling ice droplets."
)
MODALITY = "ANSI Character Art + Shaded Blocks"
PALETTES = ("glacial", "aurora", "candlelight")

_PHI_INV = 0.6180339887498949

_MATRIX_ICE_GLYPHS = ("▓", "▒", "┃", "│", "╎", "+", "*", ":")
_TAIL_GLYPHS = ("▒", "░", "│", "╎", ":")

_PALETTE_SPECS: dict[str, dict[str, list[tuple[int, int, int]]]] = {
    "glacial": {
        "dormant": [(26, 56, 98), (52, 116, 174), (116, 188, 232), (206, 238, 255)],
        "pulse": [(32, 92, 166), (48, 190, 240), (146, 246, 255), (246, 253, 255)],
        "snow": [(54, 76, 112), (104, 146, 188), (176, 214, 242), (236, 248, 255)],
        "eave": [(32, 42, 68), (64, 84, 122)],
    },
    "aurora": {
        "dormant": [(24, 62, 82), (42, 124, 140), (98, 194, 190), (192, 242, 236)],
        "pulse": [(84, 58, 176), (38, 194, 158), (140, 250, 190), (242, 255, 246)],
        "snow": [(52, 66, 102), (88, 136, 156), (164, 220, 218), (232, 250, 246)],
        "eave": [(34, 44, 72), (62, 86, 118)],
    },
    "candlelight": {
        "dormant": [(46, 48, 78), (88, 98, 138), (148, 160, 196), (218, 224, 242)],
        "pulse": [(122, 48, 20), (224, 128, 36), (252, 210, 112), (255, 250, 228)],
        "snow": [(62, 60, 82), (118, 112, 134), (190, 182, 194), (244, 238, 230)],
        "eave": [(46, 38, 52), (86, 70, 84)],
    },
}


@dataclass(frozen=True)
class _Icicle:
    center_x: int
    base_width: int
    root_y: int
    length: int
    tip_y: int
    period: float
    phase_offset: float
    pulse_speed: float
    trail_len: float
    drop_v0: float
    rows_cols: tuple[tuple[int, ...], ...]
    root_span: tuple[int, int]


@dataclass(frozen=True)
class _Layout:
    cols: int
    rows: int
    eave_rows: int
    icicles: tuple[_Icicle, ...]
    root_lookup: dict[int, int]
    stars: tuple[tuple[int, int, float], ...]


def _build_icicle_rows(
    center_x: int,
    base_width: int,
    length: int,
    cols: int,
    seed: int,
) -> tuple[tuple[int, ...], ...]:
    """Compute per-row column spans tapering from base_width down to 1 at the tip."""
    rows_cols: list[tuple[int, ...]] = []
    skew = -1 if hash2d(seed, 5, 19) < 0.5 else 0
    for i in range(length):
        rel = i / max(1, length - 1)
        if base_width >= 3:
            if rel < 0.28:
                span = (center_x - 1, center_x, center_x + 1)
            elif rel < 0.68:
                span = (center_x - 1, center_x) if skew < 0 else (center_x, center_x + 1)
            else:
                span = (center_x,)
        elif base_width == 2:
            if rel < 0.46:
                span = (center_x, center_x + 1) if skew == 0 else (center_x - 1, center_x)
            else:
                span = (center_x,)
        else:
            span = (center_x,)
        clamped = tuple(x for x in span if 1 <= x < cols - 1)
        rows_cols.append(clamped or (clamp_x(center_x, cols),))
    return tuple(rows_cols)


def clamp_x(x: int, cols: int) -> int:
    return 1 if x < 1 else (cols - 2 if x >= cols - 1 else x)


def _build_layout(cols: int, rows: int) -> _Layout:
    eave_rows = 2 if rows < 14 else 3
    root_y = eave_rows
    max_icicle_len = max(3, rows - root_y - 3)
    min_icicle_len = max(3, min(max_icicle_len, int(round(rows * 0.30))))
    upper_icicle_len = max(min_icicle_len, min(max_icicle_len, int(round(rows * 0.65))))

    # Target ~16-24 icicles across standard widths (80..110+)
    usable_w = max(8, cols - 4)
    target_count = max(6, min(24, int(usable_w / 4.6)))
    step = usable_w / max(1, target_count)

    icicles: list[_Icicle] = []
    root_lookup: dict[int, int] = {}
    last_right = -2

    for idx in range(target_count):
        slot_center = 2.0 + (idx + 0.5) * step
        jitter = (hash2d(idx, 13, 29) - 0.5) * min(1.8, step * 0.45)
        cx = int(round(slot_center + jitter))
        cx = max(2, min(cols - 3, cx))

        # Curtain length envelope: rhythmic clusters of hero + needle icicles
        curtain = 0.5 + 0.5 * math.sin(idx * 1.15 + 0.6)
        len_mix = clamp(curtain * 0.55 + hash2d(idx, 23, 37) * 0.45)
        length = int(round(min_icicle_len + len_mix * (upper_icicle_len - min_icicle_len)))
        length = max(3, min(max_icicle_len, length))

        if length >= int(rows * 0.48) and cols >= 50:
            base_width = 3
        elif length >= int(rows * 0.36):
            base_width = 2
        else:
            base_width = 1

        left_reach = 1 if (base_width >= 3 or (base_width == 2 and hash2d(idx, 5, 19) < 0.5)) else 0
        right_reach = 1 if (base_width >= 3 or (base_width == 2 and left_reach == 0)) else 0

        # Ensure at least 1 empty gap column between adjacent icicle roots
        if cx - left_reach <= last_right + 1:
            shift = (last_right + 2 + left_reach) - cx
            cx += shift
            if cx + right_reach >= cols - 1:
                if base_width > 1:
                    base_width = 1
                    left_reach = 0
                    right_reach = 0
                    cx = min(cols - 2, last_right + 2)
                if cx >= cols - 1:
                    continue

        rows_cols = _build_icicle_rows(cx, base_width, length, cols, idx)
        top_span = rows_cols[0]
        last_right = max(top_span)
        for rx in top_span:
            root_lookup[rx] = idx

        period = 2.8 + hash2d(idx, 41, 53) * 1.6
        phase_frac = (idx * _PHI_INV + hash2d(idx, 61, 71) * 0.14) % 1.0
        phase_offset = phase_frac * period
        pulse_speed = 11.5 + hash2d(idx, 83, 97) * 5.8
        trail_len = 4.6 + length * 0.36
        drop_v0 = pulse_speed * 0.48

        icicles.append(
            _Icicle(
                center_x=cx,
                base_width=base_width,
                root_y=root_y,
                length=length,
                tip_y=root_y + length - 1,
                period=period,
                phase_offset=phase_offset,
                pulse_speed=pulse_speed,
                trail_len=trail_len,
                drop_v0=drop_v0,
                rows_cols=rows_cols,
                root_span=(min(top_span), max(top_span)),
            )
        )

    # Sparse quiet night-sky frost stars strictly below the eave
    stars: list[tuple[int, int, float]] = []
    star_target = max(8, min(24, (cols * rows) // 170))
    for s in range(star_target * 3):
        if len(stars) >= star_target:
            break
        sx = int(hash2d(s, 7, 307) * (cols - 4)) + 2
        sy = int(hash2d(s, 19, 307) * max(1, rows - root_y - 3)) + root_y + 1
        # Skip columns directly inside icicle droplet lanes to keep lanes pristine
        if any(ic.root_span[0] <= sx <= ic.root_span[1] for ic in icicles):
            continue
        stars.append((sx, sy, hash2d(s, 31, 307) * 6.28318))

    return _Layout(
        cols=cols,
        rows=rows,
        eave_rows=eave_rows,
        icicles=tuple(icicles),
        root_lookup=root_lookup,
        stars=tuple(stars),
    )


def create_renderer(palette: str = PALETTES[0]) -> Callable[[DiffSurface, float, float], None]:
    """Create the 60 FPS Cascading Icicle Lights renderer for the given palette."""
    spec = _PALETTE_SPECS.get(palette, _PALETTE_SPECS[PALETTES[0]])
    dormant_lut = build_oklab_lut(spec["dormant"], size=64)
    pulse_lut = build_oklab_lut(spec["pulse"], size=64)
    snow_lut = build_oklab_lut(spec["snow"], size=48)
    eave_lut = build_oklab_lut(spec["eave"], size=16)

    d_max = len(dormant_lut) - 1
    p_max = len(pulse_lut) - 1
    s_max = len(snow_lut) - 1

    head_fg = pulse_lut[-1]
    snow_hi_fg = snow_lut[-1]
    snow_mid_fg = snow_lut[int(s_max * 0.62)]
    snow_dim_fg = snow_lut[int(s_max * 0.28)]
    eave_dim_fg = eave_lut[5]
    eave_collar_fg = dormant_lut[int(d_max * 0.68)]
    star_dim_fg = dormant_lut[int(d_max * 0.25)]
    star_mid_fg = dormant_lut[int(d_max * 0.55)]

    layout_cache: dict[tuple[int, int], _Layout] = {}

    def _render(surf: DiffSurface, t: float, _dt: float) -> None:
        surf.clear_back(bg=None)
        cols, rows = surf.cols, surf.rows
        key = (cols, rows)
        layout = layout_cache.get(key)
        if layout is None:
            layout = _build_layout(cols, rows)
            layout_cache[key] = layout

        eave_rows = layout.eave_rows
        tick = int(t * 10.0)
        slow_tick = int(t * 2.5)

        # Layer 1: Quiet twinkling winter sky motes in open negative space
        for sx, sy, phase in layout.stars:
            twinkle = 0.5 + 0.5 * math.sin(t * 1.4 + phase)
            if twinkle > 0.84:
                surf.set_glyph(sx, sy, "·", fg=star_mid_fg, attrs=2)
            elif twinkle > 0.35:
                surf.set_glyph(sx, sy, ".", fg=star_dim_fg, attrs=2)

        # Layer 2: Snow-capped dark roof eave cornice along top rows (zero half-block ▀)
        fascia_y = eave_rows - 1
        for x in range(cols):
            ridge = value_noise2d(x * 0.14, 1.3, 41)
            fine = value_noise2d(x * 0.42, 3.7, 73)
            drift = 0.5 + 0.5 * math.sin(x * 0.17 + ridge * 2.6)

            # Top snow crest row (y = 0)
            crest = clamp(ridge * 0.58 + drift * 0.30 + fine * 0.12)
            if crest > 0.74:
                glint = hash2d(x, slow_tick, 88) > 0.968
                ch = "✦" if glint else ("▓" if crest > 0.86 else "▒")
                surf.set_glyph(x, 0, ch, fg=snow_hi_fg, attrs=1 if (glint or crest > 0.86) else 0)
            elif crest > 0.50:
                ch = "▒" if crest > 0.62 else "▄"
                surf.set_glyph(x, 0, ch, fg=snow_mid_fg, attrs=0)
            elif crest > 0.28:
                ch = "░" if crest > 0.40 else ("~" if fine > 0.5 else "_")
                surf.set_glyph(x, 0, ch, fg=snow_dim_fg, attrs=2)

            # Heavy snowpack ledge (y = 1 when eave_rows >= 3)
            if eave_rows >= 3:
                pack = clamp(0.40 + ridge * 0.44 + fine * 0.16)
                if pack > 0.74:
                    ch = "█" if pack > 0.88 else "▓"
                    surf.set_glyph(x, 1, ch, fg=snow_hi_fg, attrs=1 if pack > 0.86 else 0)
                elif pack > 0.46:
                    ch = "▓" if pack > 0.62 else "▒"
                    surf.set_glyph(x, 1, ch, fg=snow_mid_fg, attrs=0)
                else:
                    ch = "▄" if pack > 0.34 else "░"
                    surf.set_glyph(x, 1, ch, fg=snow_dim_fg, attrs=2)

            # Dark timber/slate eave fascia with crystalline icicle root collars
            ic_idx = layout.root_lookup.get(x)
            if ic_idx is not None:
                ic = layout.icicles[ic_idx]
                if x == ic.center_x:
                    ch = "┳" if ic.base_width >= 2 else "┬"
                elif x == ic.root_span[0]:
                    ch = "▓"
                else:
                    ch = "▒"
                surf.set_glyph(x, fascia_y, ch, fg=eave_collar_fg, attrs=0)
            else:
                ch = "═" if (x % 6 == 0) else ("─" if ridge > 0.42 else "░")
                surf.set_glyph(x, fascia_y, ch, fg=eave_dim_fg, attrs=2)

        # Layer 3: Tapered hanging ANSI icicles + Matrix meteor pulses + detached droplets
        gravity = 8.5
        for k, ic in enumerate(layout.icicles):
            phase_t = t + ic.phase_offset
            cycle_idx = math.floor(phase_t / ic.period)
            cascade_dur = ic.length / ic.pulse_speed
            active_pulse_window = cascade_dur + ic.trail_len / ic.pulse_speed

            # Evaluate current and previous pulse cycles so overlapping tails/droplets stay seamless
            ages = (
                phase_t - cycle_idx * ic.period,
                phase_t - (cycle_idx - 1) * ic.period,
            )

            # Tip detachment flare when a pulse crosses the tip
            tip_flare = 0.0
            for age in ages:
                if cascade_dur <= age < cascade_dur + 0.28:
                    f = 1.0 - (age - cascade_dur) / 0.28
                    if f > tip_flare:
                        tip_flare = f

            # Render sculpted icicle body row-by-row
            for row_off, span in enumerate(ic.rows_cols):
                y = ic.root_y + row_off
                if y >= rows:
                    break

                # Compute max Matrix pulse energy at this row from active cycles
                energy = 0.0
                head_dist_min = 999.0
                for age in ages:
                    if 0.0 <= age <= active_pulse_window:
                        head_y = ic.root_y + age * ic.pulse_speed
                        dist = head_y - y
                        if 0.0 <= dist <= ic.trail_len:
                            e = math.exp(-dist * (2.6 / ic.trail_len))
                            if e > energy:
                                energy = e
                            if dist < head_dist_min:
                                head_dist_min = dist

                if y == ic.tip_y and tip_flare > energy:
                    energy = max(energy, tip_flare * 0.95)
                    if tip_flare > 0.45:
                        head_dist_min = min(head_dist_min, 0.35)

                row_w = len(span)
                rel_y = row_off / max(1, ic.length - 1)
                shimmer = 0.5 + 0.5 * math.sin(row_off * 0.55 - t * 1.35 + k * 1.618)

                for col_idx, x in enumerate(span):
                    is_tip = y == ic.tip_y
                    is_left_spec = col_idx == 0

                    # Dormant crystalline shading with crisp left-edge specular highlight
                    if is_left_spec:
                        d_norm = clamp(0.62 + 0.24 * shimmer - 0.14 * rel_y)
                    elif row_w == 3 and col_idx == 2:
                        d_norm = clamp(0.16 + 0.12 * shimmer)
                    else:
                        d_norm = clamp(0.36 + 0.18 * shimmer - 0.10 * rel_y)

                    dormant_fg = dormant_lut[int(d_norm * d_max)]

                    if energy > 0.84 or head_dist_min < 1.15:
                        # Bold white-hot/cyan/gold Matrix pulse head
                        if is_tip:
                            ch = "✦" if (head_dist_min < 0.7 or tip_flare > 0.35) else "*"
                        elif row_w == 1:
                            ch = SPARKLE_GLYPHS[4 + ((tick + k + row_off) & 1)] if head_dist_min < 0.55 else "█"
                        elif is_left_spec:
                            ch = "✦" if ((tick + k + row_off) % 5 == 0) else "█"
                        else:
                            ch = "▓" if ((tick + x + row_off) & 1) == 0 else "*"
                        surf.set_glyph(x, y, ch, fg=head_fg, attrs=1)

                    elif energy >= 0.36:
                        # Normal saturated glowing mid-body with Matrix character mutation
                        fg = pulse_lut[int(clamp(energy) * p_max)]
                        if is_tip:
                            ch = "+" if energy > 0.55 else "v"
                        elif is_left_spec:
                            ch = "▓" if energy > 0.62 else "┃"
                        else:
                            mut = int(hash2d(x, y, tick // 2 + k) * len(_MATRIX_ICE_GLYPHS))
                            ch = _MATRIX_ICE_GLYPHS[mut]
                        surf.set_glyph(x, y, ch, fg=fg, attrs=0)

                    elif energy > 0.08:
                        # Dim exponentially decaying trailing tail melting back into frost
                        blend = smoothstep(0.08, 0.36, energy)
                        tail_col = pulse_lut[int(energy * p_max)]
                        fg = lerp_rgb(dormant_fg, tail_col, blend)
                        if is_tip:
                            ch = "v" if energy < 0.20 else "·"
                        elif is_left_spec:
                            ch = "▒" if energy > 0.22 else "│"
                        else:
                            t_idx = min(len(_TAIL_GLYPHS) - 1, int((1.0 - blend) * len(_TAIL_GLYPHS)))
                            ch = _TAIL_GLYPHS[t_idx]
                        surf.set_glyph(x, y, ch, fg=fg, attrs=2)

                    else:
                        # Sculpted dormant translucent ice
                        if is_tip:
                            ch = "v" if shimmer > 0.35 else "·"
                            surf.set_glyph(x, y, ch, fg=dormant_fg, attrs=0 if shimmer > 0.88 else 2)
                        elif row_w == 1:
                            ch = "┃" if rel_y < 0.55 else ("│" if rel_y < 0.82 else "╎")
                            surf.set_glyph(x, y, ch, fg=dormant_fg, attrs=0 if shimmer > 0.72 else 2)
                        elif is_left_spec:
                            if row_off < 2:
                                ch = "▓" if shimmer > 0.4 else "┃"
                            else:
                                ch = "┃" if shimmer < 0.78 else "▓"
                            surf.set_glyph(x, y, ch, fg=dormant_fg, attrs=1 if shimmer > 0.94 else 0)
                        elif row_w == 3 and col_idx == 2:
                            ch = "░" if row_off < 2 else "╎"
                            surf.set_glyph(x, y, ch, fg=dormant_fg, attrs=2)
                        else:
                            ch = "▒" if row_off < 3 else ("░" if ((row_off + k) & 1) == 0 else "│")
                            surf.set_glyph(x, y, ch, fg=dormant_fg, attrs=2)

            # Layer 4: Luminous Matrix-style droplets detaching from icicle tip
            drop_x = ic.rows_cols[-1][0]
            for age in ages:
                if age < cascade_dur:
                    continue
                drop_t = age - cascade_dur
                drop_y = ic.tip_y + 0.65 + ic.drop_v0 * drop_t + 0.5 * gravity * drop_t * drop_t
                trail_span = 3.0 + min(2.4, drop_t * 2.0)
                if drop_y - trail_span >= rows:
                    continue

                fade_bottom = 1.0 - smoothstep(rows - 3.2, rows - 0.3, drop_y)
                if fade_bottom <= 0.05:
                    continue

                head_iy = int(drop_y)
                if ic.tip_y < head_iy < rows:
                    if drop_t < 0.22:
                        d_glyph = "✦"
                    elif ((tick + k) & 1) == 0:
                        d_glyph = "✦"
                    else:
                        d_glyph = "*"
                    if fade_bottom < 0.34:
                        d_glyph = "·"
                    d_fg = pulse_lut[int(clamp(0.45 + 0.55 * fade_bottom) * p_max)]
                    surf.set_glyph(
                        drop_x,
                        head_iy,
                        d_glyph,
                        fg=head_fg if fade_bottom > 0.72 else d_fg,
                        attrs=1 if fade_bottom > 0.52 else 0,
                    )

                max_wake = int(trail_span) + 1
                for w_off in range(1, max_wake):
                    wy = head_iy - w_off
                    if wy <= ic.tip_y or wy >= rows:
                        continue
                    w_energy = math.exp(-w_off * 0.74) * fade_bottom
                    if w_energy <= 0.11:
                        continue
                    w_fg = pulse_lut[int(clamp(w_energy) * p_max)]
                    if w_energy > 0.44:
                        w_glyph = "+" if w_off == 1 else "·"
                        surf.set_glyph(drop_x, wy, w_glyph, fg=w_fg, attrs=0)
                    else:
                        w_glyph = ":" if w_energy > 0.24 else "."
                        surf.set_glyph(drop_x, wy, w_glyph, fg=w_fg, attrs=2)

    return _render


def main() -> None:
    run_standalone(create_renderer, TITLE, DESCRIPTION, PALETTES)
