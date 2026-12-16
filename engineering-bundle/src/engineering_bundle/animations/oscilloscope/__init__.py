"""Phosphor Lissajous & Harmonic Oscilloscope ANSI terminal animation."""

from __future__ import annotations

import math
from typing import Callable

from ...engine import (
    BRAILLE_BIT,
    BRAILLE_LUT,
    DiffSurface,
    build_oklab_lut,
    clamp,
    ease_in_out_cubic,
    lerp_rgb,
    run_standalone,
)

SLUG = "scope"
TITLE = "Phosphor Lissajous & Harmonic Oscilloscope"
DESCRIPTION = (
    "Phosphor CRT Lissajous harmonic oscilloscope in 2x4 Braille with "
    "exponential persistence decay and live CH1/CH2 traces."
)
MODALITY = "ANSI Braille + Character Art"
PALETTES = ("phosphor", "amber", "ice")

_PALETTE_STOPS: dict[str, list[tuple[int, int, int]]] = {
    "phosphor": [(10, 48, 22), (22, 138, 64), (82, 236, 138), (226, 255, 238)],
    "amber": [(58, 26, 6), (168, 86, 14), (246, 172, 42), (255, 242, 198)],
    "ice": [(16, 46, 84), (24, 140, 198), (110, 234, 252), (238, 252, 255)],
}

_CH2_TINT: dict[str, tuple[int, int, int]] = {
    "phosphor": (96, 242, 206),
    "amber": (255, 136, 72),
    "ice": (152, 176, 255),
}

_PHOSPHOR_CODE: dict[str, str] = {
    "phosphor": "P31 PHOSPHOR",
    "amber": "P3 AMBER CRT",
    "ice": "P11 ICE CYAN",
}

_RATIOS: tuple[tuple[int, int], ...] = (
    (1, 2),
    (2, 3),
    (3, 4),
    (3, 5),
    (4, 5),
)

_STAGE_DURATION = 3.2
_DWELL_DURATION = 2.3
_MORPH_DURATION = 0.9
_BEAM_OMEGA = 3.4
_TRAIL_SPAN = 2.25 * math.pi
_CURVE_SAMPLES = 280


def _plot_braille_segment(
    mask_buf: list[int],
    energy_buf: list[float],
    touched: list[int],
    w_cells: int,
    h_cells: int,
    x0: int,
    y0: int,
    x1: int,
    y1: int,
    energy: float,
) -> None:
    """Plot a continuous subpixel segment into 2x4 Braille buffers."""
    dx = x1 - x0
    dy = y1 - y0
    steps = max(abs(dx), abs(dy))
    if steps > 18:
        steps = 18
    if steps <= 0:
        cx = x1 >> 1
        cy = y1 >> 2
        if 0 <= cx < w_cells and 0 <= cy < h_cells:
            idx = cy * w_cells + cx
            if mask_buf[idx] == 0:
                touched.append(idx)
            mask_buf[idx] |= BRAILLE_BIT[y1 & 3][x1 & 1]
            if energy > energy_buf[idx]:
                energy_buf[idx] = energy
        return

    inv_steps = 1.0 / steps
    for s in range(1, steps + 1):
        frac = s * inv_steps
        px = int(x0 + dx * frac + 0.5)
        py = int(y0 + dy * frac + 0.5)
        cx = px >> 1
        cy = py >> 2
        if 0 <= cx < w_cells and 0 <= cy < h_cells:
            idx = cy * w_cells + cx
            if mask_buf[idx] == 0:
                touched.append(idx)
            mask_buf[idx] |= BRAILLE_BIT[py & 3][px & 1]
            if energy > energy_buf[idx]:
                energy_buf[idx] = energy


def create_renderer(palette: str = PALETTES[0]) -> Callable[[DiffSurface, float, float], None]:
    """Create a stateful 60 FPS phosphor oscilloscope renderer for the chosen palette."""
    pal_key = palette if palette in _PALETTE_STOPS else PALETTES[0]
    lut = build_oklab_lut(_PALETTE_STOPS[pal_key], size=64)
    max_idx = len(lut) - 1

    ch2_target = _CH2_TINT[pal_key]
    ch2_lut = build_oklab_lut(
        [
            lerp_rgb(_PALETTE_STOPS[pal_key][0], ch2_target, 0.25),
            lerp_rgb(_PALETTE_STOPS[pal_key][1], ch2_target, 0.45),
            lerp_rgb(_PALETTE_STOPS[pal_key][2], ch2_target, 0.55),
            _PALETTE_STOPS[pal_key][3],
        ],
        size=48,
    )
    ch2_max = len(ch2_lut) - 1

    head_fg = lut[-1]
    label_fg = lut[int(max_idx * 0.72)]
    bezel_fg = lut[int(max_idx * 0.34)]
    grat_fg = lut[int(max_idx * 0.26)]
    dim_text_fg = lut[int(max_idx * 0.44)]

    # Cached layout & scratch buffers keyed by terminal dimensions
    cache: dict[str, object] = {
        "cols": -1,
        "rows": -1,
        "scope_mask": [],
        "scope_energy": [],
        "scope_touched": [],
        "wave_mask": [],
        "wave_energy": [],
        "wave_touched": [],
    }

    def _ensure_layout(cols: int, rows: int) -> dict[str, object]:
        if cache["cols"] == cols and cache["rows"] == rows:
            return cache

        if cols >= 76 and rows >= 22:
            bx = 1 if cols < 96 else 2
            by = 0 if rows < 26 else 1
            bw = cols - 2 * bx
            bh = rows - 2 * by
        else:
            bx = 0
            by = 0
            bw = cols
            bh = rows

        ix0 = bx + 1
        iy0 = by + 1
        iw = max(10, bw - 2)
        ih = max(6, bh - 2)

        if iw >= 66 and ih >= 16:
            mode = "split"
            panel_w = min(34, max(27, int(iw * 0.33)))
            scope_w = iw - panel_w - 1
            scope_h = ih
            scope_x = ix0
            scope_y = iy0
            div_x = ix0 + scope_w
            panel_x = div_x + 2
            panel_inner_w = max(12, panel_w - 2)
            wave_w = max(12, panel_inner_w)
            wave_h = 5 if ih >= 26 else 4
        elif ih >= 13 and iw >= 34:
            mode = "stacked"
            scope_w = iw
            scope_h = ih - 4
            scope_x = ix0
            scope_y = iy0
            div_x = -1
            panel_x = ix0 + 1
            panel_inner_w = max(12, iw - 2)
            wave_w = max(10, (panel_inner_w - 4) // 2)
            wave_h = 2
        else:
            mode = "minimal"
            scope_w = iw
            scope_h = max(4, ih - 1)
            scope_x = ix0
            scope_y = iy0
            div_x = -1
            panel_x = ix0 + 1
            panel_inner_w = max(8, iw - 2)
            wave_w = 0
            wave_h = 0

        # Square 1:1 subpixel radius (Braille subpixels are 2x4 per 1:2 cell -> ~1:1)
        sub_w = scope_w * 2
        sub_h = scope_h * 4
        half_px = max(6.0, min(sub_w - 8, sub_h - 8) * 0.45)

        scx = scope_x + scope_w // 2
        scy = scope_y + scope_h // 2
        gx = max(4, min(scope_w // 2 - 2, int(round(half_px * 0.5))))
        gy = max(2, min(scope_h // 2 - 1, int(round(half_px * 0.25))))

        scope_len = scope_w * scope_h
        wave_len = max(1, wave_w * max(1, wave_h))

        cache.update(
            {
                "cols": cols,
                "rows": rows,
                "bx": bx,
                "by": by,
                "bw": bw,
                "bh": bh,
                "ix0": ix0,
                "iy0": iy0,
                "iw": iw,
                "ih": ih,
                "mode": mode,
                "scope_x": scope_x,
                "scope_y": scope_y,
                "scope_w": scope_w,
                "scope_h": scope_h,
                "sub_w": sub_w,
                "sub_h": sub_h,
                "half_px": half_px,
                "scx": scx,
                "scy": scy,
                "gx": gx,
                "gy": gy,
                "div_x": div_x,
                "panel_x": panel_x,
                "panel_inner_w": panel_inner_w,
                "wave_w": wave_w,
                "wave_h": wave_h,
                "scope_mask": [0] * scope_len,
                "scope_energy": [0.0] * scope_len,
                "scope_touched": [],
                "wave_mask": [0] * wave_len,
                "wave_energy": [0.0] * wave_len,
                "wave_touched": [],
            }
        )
        return cache

    def _draw_graticule(surf: DiffSurface, cfg: dict[str, object]) -> None:
        scx: int = cfg["scx"]  # type: ignore[assignment]
        scy: int = cfg["scy"]  # type: ignore[assignment]
        gx: int = cfg["gx"]  # type: ignore[assignment]
        gy: int = cfg["gy"]  # type: ignore[assignment]
        step_x = 6 if gx >= 18 else 4
        step_y = 3 if gy >= 9 else 2

        # Sparse dotted crosshair axes + major tick '+' intersections
        for dx in range(-gx, gx + 1, 2):
            if dx == 0:
                continue
            glyph = "+" if (abs(dx) % step_x == 0) else "·"
            surf.set_glyph(scx + dx, scy, glyph, fg=grat_fg, attrs=2)

        for dy in range(-gy, gy + 1):
            if dy == 0:
                continue
            glyph = "+" if (abs(dy) % step_y == 0) else "·"
            surf.set_glyph(scx, scy + dy, glyph, fg=grat_fg, attrs=2)

        surf.set_glyph(scx, scy, "┼", fg=grat_fg, attrs=2)

        # Calibrated full-scale corner brackets & subtle quadrant ticks
        scope_x: int = cfg["scope_x"]  # type: ignore[assignment]
        scope_y: int = cfg["scope_y"]  # type: ignore[assignment]
        scope_w: int = cfg["scope_w"]  # type: ignore[assignment]
        scope_h: int = cfg["scope_h"]  # type: ignore[assignment]
        x_l = max(scope_x + 1, scx - gx - 1)
        x_r = min(scope_x + scope_w - 2, scx + gx + 1)
        y_t = max(scope_y + 1, scy - gy - 1)
        y_b = min(scope_y + scope_h - 2, scy + gy + 1)
        surf.set_glyph(x_l, y_t, "┌", fg=grat_fg, attrs=2)
        surf.set_glyph(x_r, y_t, "┐", fg=grat_fg, attrs=2)
        surf.set_glyph(x_l, y_b, "└", fg=grat_fg, attrs=2)
        surf.set_glyph(x_r, y_b, "┘", fg=grat_fg, attrs=2)

        for sx in (-gx // 2, gx // 2):
            for sy in (-gy // 2, gy // 2):
                surf.set_glyph(scx + sx, scy + sy, "·", fg=grat_fg, attrs=2)

    def _draw_waveform_strip(
        surf: DiffSurface,
        cfg: dict[str, object],
        wx: int,
        wy: int,
        ww: int,
        wh: int,
        freq: float,
        phase: float,
        t: float,
        wave_lut: list[tuple[int, int, int]],
        sweep_speed: float,
    ) -> None:
        if ww < 8 or wh < 2:
            return
        w_mask: list[int] = cfg["wave_mask"]  # type: ignore[assignment]
        w_energy: list[float] = cfg["wave_energy"]  # type: ignore[assignment]
        w_touched: list[int] = cfg["wave_touched"]  # type: ignore[assignment]

        for idx in w_touched:
            w_mask[idx] = 0
            w_energy[idx] = 0.0
        w_touched.clear()

        # Subtle zero-volt center baseline
        mid_row = wy + wh // 2
        for x in range(wx, wx + ww, 2):
            surf.set_glyph(x, mid_row, "·", fg=grat_fg, attrs=2)

        sub_w = ww * 2
        sub_h = wh * 4
        sweep_x = (t * sweep_speed) % 1.0
        sweep_px = int(sweep_x * (sub_w - 1) + 0.5)
        sweep_py = 0

        inv_span = 1.0 / max(1, sub_w - 1)
        prev_px = 0
        prev_py = 0
        for px in range(sub_w):
            xn = px * inv_span
            age = (sweep_x - xn) % 1.0
            energy = math.exp(-age * 2.15)
            val = math.sin(freq * (xn * 4.0 * math.pi) + phase)
            py = int((0.5 - 0.41 * val) * (sub_h - 1) + 0.5)
            if py < 0:
                py = 0
            elif py >= sub_h:
                py = sub_h - 1

            if px == 0:
                prev_px, prev_py = px, py
                _plot_braille_segment(w_mask, w_energy, w_touched, ww, wh, px, py, px, py, energy)
            else:
                _plot_braille_segment(w_mask, w_energy, w_touched, ww, wh, prev_px, prev_py, px, py, energy)
                prev_px, prev_py = px, py

            if px == sweep_px:
                sweep_py = py

        w_max = len(wave_lut) - 1
        for idx in w_touched:
            mask = w_mask[idx]
            if mask == 0:
                continue
            e = w_energy[idx]
            if e >= 0.78:
                attrs = 1
                fg = wave_lut[min(w_max, int(e * w_max))]
            elif e >= 0.34:
                attrs = 0
                fg = wave_lut[min(w_max, int(e * w_max))]
            else:
                attrs = 2
                fg = wave_lut[min(w_max, max(2, int(e * 1.15 * w_max)))]
            cx = wx + (idx % ww)
            cy = wy + (idx // ww)
            surf.set_glyph(cx, cy, BRAILLE_LUT[mask], fg=fg, attrs=attrs)

        # Incandescent sweep beam dot
        hx = wx + (sweep_px >> 1)
        hy = wy + (sweep_py >> 2)
        surf.set_glyph(hx, hy, "●", fg=head_fg, attrs=1)

    def _render(surf: DiffSurface, t: float, _dt: float) -> None:
        surf.clear_back(bg=None)
        cfg = _ensure_layout(surf.cols, surf.rows)

        bx: int = cfg["bx"]  # type: ignore[assignment]
        by: int = cfg["by"]  # type: ignore[assignment]
        bw: int = cfg["bw"]  # type: ignore[assignment]
        bh: int = cfg["bh"]  # type: ignore[assignment]
        mode: str = cfg["mode"]  # type: ignore[assignment]

        # Harmonic ratio schedule + smooth morphing
        n_ratios = len(_RATIOS)
        stage_pos = (t / _STAGE_DURATION) % n_ratios
        idx0 = int(stage_pos)
        idx1 = (idx0 + 1) % n_ratios
        local_t = (stage_pos - idx0) * _STAGE_DURATION
        if local_t <= _DWELL_DURATION:
            morph = 0.0
        else:
            morph = ease_in_out_cubic((local_t - _DWELL_DURATION) / _MORPH_DURATION)

        a0, b0 = _RATIOS[idx0]
        a1, b1 = _RATIOS[idx1]
        a = a0 + (a1 - a0) * morph
        b = b0 + (b1 - b0) * morph
        delta = t * 0.68 + 0.14 * math.sin(t * 0.37)

        # 1. Rounded instrument bezel on native transparent background
        surf.draw_box(bx, by, bw, bh, fg=bezel_fg, attrs=2, style="rounded")

        if bw >= 34:
            surf.draw_text(bx + 2, by, " CRT-2026 · XY SCOPE ", fg=label_fg, attrs=0)
        trig_pulse = (int(t * 3.2) & 1) == 0
        trig_badge = " ● TRIG AUTO " if trig_pulse else " ○ TRIG AUTO "
        if bw >= 52:
            surf.draw_text(bx + bw - len(trig_badge) - 2, by, trig_badge, fg=head_fg if trig_pulse else dim_text_fg, attrs=1 if trig_pulse else 2)

        if bw >= 44 and bh >= 12:
            footer = f" {_PHOSPHOR_CODE[pal_key]} · 2x4 BRAILLE "
            surf.draw_text(bx + 2, by + bh - 1, footer, fg=dim_text_fg, attrs=2)

        # 2. Graticule inside X-Y CRT viewport
        _draw_graticule(surf, cfg)

        # 3. Primary Braille 2x4 Lissajous phosphor trace with exponential persistence
        scope_x: int = cfg["scope_x"]  # type: ignore[assignment]
        scope_y: int = cfg["scope_y"]  # type: ignore[assignment]
        scope_w: int = cfg["scope_w"]  # type: ignore[assignment]
        scope_h: int = cfg["scope_h"]  # type: ignore[assignment]
        sub_w: int = cfg["sub_w"]  # type: ignore[assignment]
        sub_h: int = cfg["sub_h"]  # type: ignore[assignment]
        half_px: float = cfg["half_px"]  # type: ignore[assignment]

        s_mask: list[int] = cfg["scope_mask"]  # type: ignore[assignment]
        s_energy: list[float] = cfg["scope_energy"]  # type: ignore[assignment]
        s_touched: list[int] = cfg["scope_touched"]  # type: ignore[assignment]

        for idx in s_touched:
            s_mask[idx] = 0
            s_energy[idx] = 0.0
        s_touched.clear()

        center_px = sub_w * 0.5
        center_py = sub_h * 0.5
        u_head = t * _BEAM_OMEGA

        prev_px = 0
        prev_py = 0
        head_px = 0
        head_py = 0

        for i in range(_CURVE_SAMPLES + 1):
            # Walk oldest (age=1.0) -> newest beam head (age=0.0)
            age = 1.0 - (i / _CURVE_SAMPLES)
            u = u_head - age * _TRAIL_SPAN
            energy = math.exp(-age * 2.75)

            px = int(center_px + math.sin(a * u + delta) * half_px + 0.5)
            py = int(center_py + math.sin(b * u) * half_px + 0.5)

            if i == 0:
                prev_px, prev_py = px, py
                _plot_braille_segment(s_mask, s_energy, s_touched, scope_w, scope_h, px, py, px, py, energy)
            else:
                _plot_braille_segment(s_mask, s_energy, s_touched, scope_w, scope_h, prev_px, prev_py, px, py, energy)
                prev_px, prev_py = px, py

            if i == _CURVE_SAMPLES:
                head_px, head_py = px, py

        for idx in s_touched:
            mask = s_mask[idx]
            if mask == 0:
                continue
            e = s_energy[idx]
            if e >= 0.76:
                attrs = 1
                fg = lut[min(max_idx, int(clamp(e) * max_idx))]
            elif e >= 0.30:
                attrs = 0
                fg = lut[min(max_idx, int(clamp(e) * max_idx))]
            else:
                attrs = 2
                fg = lut[min(max_idx, max(2, int(clamp(e * 1.2) * max_idx)))]

            cx = scope_x + (idx % scope_w)
            cy = scope_y + (idx // scope_w)
            surf.set_glyph(cx, cy, BRAILLE_LUT[mask], fg=fg, attrs=attrs)

        # Incandescent electron beam spot racing along curve tip
        beam_cx = scope_x + (head_px >> 1)
        beam_cy = scope_y + (head_py >> 2)
        if scope_x <= beam_cx < scope_x + scope_w and scope_y <= beam_cy < scope_y + scope_h:
            surf.set_glyph(beam_cx, beam_cy, "✦", fg=head_fg, attrs=1)

        # 4. Side Telemetry Panel / Bottom CH1-CH2 Trace Strip
        deg = (math.degrees(delta)) % 360.0
        ratio_str = f"{a0}:{b0}" if morph < 0.05 else f"{a0}:{b0}→{a1}:{b1}"
        iy0: int = cfg["iy0"]  # type: ignore[assignment]
        ih: int = cfg["ih"]  # type: ignore[assignment]

        if mode == "split":
            div_x: int = cfg["div_x"]  # type: ignore[assignment]
            px0: int = cfg["panel_x"]  # type: ignore[assignment]
            pw: int = cfg["panel_inner_w"]  # type: ignore[assignment]
            wave_w: int = cfg["wave_w"]  # type: ignore[assignment]
            wave_h: int = cfg["wave_h"]  # type: ignore[assignment]

            surf.set_glyph(div_x, by, "┬", fg=bezel_fg, attrs=2)
            surf.set_glyph(div_x, by + bh - 1, "┴", fg=bezel_fg, attrs=2)
            for y in range(iy0, iy0 + ih):
                surf.set_glyph(div_x, y, "│", fg=bezel_fg, attrs=2)

            # Morph bar (5 segments)
            bar_pos = int(round(morph * 4)) if morph > 0.0 else 0
            bar = "".join("●" if k == bar_pos else "─" for k in range(5))

            if ih >= 26:
                surf.draw_text(px0, iy0, "HARMONIC X-Y ANALYZER"[:pw], fg=label_fg, attrs=1)
                surf.draw_text(px0, iy0 + 1, f"RATIO {ratio_str:<7} {bar}"[:pw], fg=head_fg if morph > 0.02 else label_fg, attrs=0)
                surf.draw_text(px0, iy0 + 2, f"Δφ {deg:5.1f}°  ω {a:.2f}:{b:.2f}"[:pw], fg=dim_text_fg, attrs=0)
                surf.draw_text(px0, iy0 + 3, "─" * pw, fg=bezel_fg, attrs=2)

                ch1_y = iy0 + 4
                surf.draw_text(px0, ch1_y, f"CH1 X(t)  1V  {a:4.2f}kHz"[:pw], fg=label_fg, attrs=0)
                _draw_waveform_strip(surf, cfg, px0, ch1_y + 1, wave_w, wave_h, a, delta, t, lut, 0.58)

                ch2_y = ch1_y + 1 + wave_h
                surf.draw_text(px0, ch2_y, f"CH2 Y(t)  1V  {b:4.2f}kHz"[:pw], fg=ch2_lut[-4], attrs=0)
                _draw_waveform_strip(surf, cfg, px0, ch2_y + 1, wave_w, wave_h, b, 0.0, t, ch2_lut, 0.58)

                foot_y = iy0 + ih - 3
                cur_y = ch2_y + 1 + wave_h
                avail = (foot_y - 1) - cur_y

                # Live beam instant values for sidebar telemetry modules
                x_inst = math.sin(a * u_head + delta)
                y_inst = math.sin(b * u_head)
                vx_inst = a * math.cos(a * u_head + delta)
                vy_inst = b * math.cos(b * u_head)
                vel_mag = math.hypot(vx_inst, vy_inst)

                # Module A: Live FFT Harmonic Spectrum Analyzer
                if avail >= 6:
                    surf.draw_text(px0, cur_y, "─" * pw, fg=bezel_fg, attrs=2)
                    cur_y += 1
                    peak_db = -3.2 + 1.4 * math.sin(t * 2.1)
                    surf.draw_text(px0, cur_y, f"FFT SPECTRUM  PK {peak_db:+4.1f}dB"[:pw], fg=label_fg, attrs=1)
                    cur_y += 1
                    spec_h = 3
                    n_bins = min(pw, 28)
                    bars = " ▁▂▃▄▅▆▇█"
                    for bi in range(n_bins):
                        f_khz = 0.5 + (bi / max(1, n_bins - 1)) * 5.5
                        d_a = abs(f_khz - a)
                        d_b = abs(f_khz - b)
                        d_sum = abs(f_khz - min(5.8, abs(a - b) + 0.5))
                        p_a = math.exp(-(d_a * d_a) * 14.0) * (0.88 + 0.12 * math.sin(t * 5.0 + bi))
                        p_b = math.exp(-(d_b * d_b) * 14.0) * (0.85 + 0.15 * math.cos(t * 4.4 + bi))
                        p_side = math.exp(-(d_sum * d_sum) * 18.0) * 0.34
                        noise = 0.06 + 0.06 * (0.5 + 0.5 * math.sin(bi * 7.3 + t * 9.0))
                        amp = clamp(max(p_a, p_b, p_side) + noise, 0.0, 1.0)
                        is_ch2 = p_b > p_a and p_b > 0.25
                        level_px = amp * spec_h
                        for row_off in range(spec_h):
                            ry = cur_y + (spec_h - 1 - row_off)
                            cell_fill = clamp(level_px - row_off, 0.0, 1.0)
                            if cell_fill <= 0.04:
                                continue
                            g_idx = min(8, max(1, int(cell_fill * 8 + 0.5)))
                            if is_ch2:
                                fg_b = ch2_lut[min(ch2_max, int(clamp(0.35 + amp * 0.65) * ch2_max))]
                            else:
                                fg_b = lut[min(max_idx, int(clamp(0.30 + amp * 0.70) * max_idx))]
                            surf.set_glyph(px0 + bi, ry, bars[g_idx], fg=fg_b, attrs=1 if amp > 0.72 and row_off == spec_h - 1 else 0)
                    cur_y += spec_h
                    axis_str = "1k   2k   3k   4k   5k   6k"[:pw]
                    surf.draw_text(px0, cur_y, axis_str, fg=grat_fg, attrs=2)
                    cur_y += 1
                    avail = (foot_y - 1) - cur_y

                # Module B: Live Signal Telemetry & Bipolar Level Meters
                if avail >= 6:
                    surf.draw_text(px0, cur_y, "─" * pw, fg=bezel_fg, attrs=2)
                    cur_y += 1
                    surf.draw_text(px0, cur_y, "SIGNAL TELEMETRY"[:pw], fg=label_fg, attrs=1)
                    cur_y += 1
                    surf.draw_text(px0, cur_y, f"X:{x_inst:+5.2f}V   Y:{y_inst:+5.2f}V"[:pw], fg=head_fg, attrs=0)
                    cur_y += 1
                    surf.draw_text(px0, cur_y, f"Vpp:2.00V  |v|:{vel_mag:4.2f}"[:pw], fg=dim_text_fg, attrs=0)
                    cur_y += 1

                    m_w = max(8, min(19, pw - 7))
                    mid_m = m_w // 2
                    for m_lbl, m_val, m_fg in (("CH1", x_inst, label_fg), ("CH2", y_inst, ch2_lut[-4])):
                        pos = int(round((m_val * 0.5 + 0.5) * (m_w - 1)))
                        pos = max(0, min(m_w - 1, pos))
                        surf.draw_text(px0, cur_y, f"{m_lbl} [", fg=dim_text_fg, attrs=2)
                        for mi in range(m_w):
                            if mi == pos:
                                surf.set_glyph(px0 + 5 + mi, cur_y, "●", fg=head_fg, attrs=1)
                            elif min(mid_m, pos) <= mi <= max(mid_m, pos):
                                surf.set_glyph(px0 + 5 + mi, cur_y, "━", fg=m_fg, attrs=0)
                            elif mi == mid_m:
                                surf.set_glyph(px0 + 5 + mi, cur_y, "┼", fg=grat_fg, attrs=2)
                            else:
                                surf.set_glyph(px0 + 5 + mi, cur_y, "─", fg=grat_fg, attrs=2)
                        surf.set_glyph(px0 + 5 + m_w, cur_y, "]", fg=dim_text_fg, attrs=2)
                        cur_y += 1
                    avail = (foot_y - 1) - cur_y

                # Module C: Live Phasor Vector Gauge & Harmonic Coherence
                if avail >= 4:
                    surf.draw_text(px0, cur_y, "─" * pw, fg=bezel_fg, attrs=2)
                    cur_y += 1
                    surf.draw_text(px0, cur_y, "PHASOR · COHERENCE"[:pw], fg=label_fg, attrs=1)
                    cur_y += 1
                    ph_arrows = ("→", "↗", "↑", "↖", "←", "↙", "↓", "↘")
                    p_ang = int((deg / 45.0) % 8)
                    q_val = 0.96 - 0.14 * morph
                    cos_d = math.cos(delta)
                    sin_d = math.sin(delta)
                    surf.draw_text(px0, cur_y, f"VEC({ph_arrows[p_ang]})  cos:{cos_d:+.2f} sin:{sin_d:+.2f}"[:pw], fg=ch2_lut[-4], attrs=0)
                    cur_y += 1
                    surf.draw_text(px0, cur_y, f"LOBES:{a0}x{b0}  Q:{q_val:.2f}  τ:275ms"[:pw], fg=dim_text_fg, attrs=2)
                    cur_y += 1
                    avail = (foot_y - 1) - cur_y

                # Module D: Rotary Dial Controls, Status LEDs & Harmonic Queue
                if avail >= 2:
                    if avail >= 3:
                        surf.draw_text(px0, cur_y, "─" * pw, fg=bezel_fg, attrs=2)
                        cur_y += 1
                    dial_chars = ("↑", "↗", "→", "↘", "↓", "↙", "←", "↖")
                    d_gain = dial_chars[int((t * 0.7) % 8)]
                    d_phase = dial_chars[int((deg / 45.0) % 8)]
                    d_decay = dial_chars[int((2 + morph * 4) % 8)]
                    surf.draw_text(
                        px0,
                        cur_y,
                        f"({d_gain})GAIN  ({d_phase})PHASE  ({d_decay})DEC"[:pw],
                        fg=label_fg,
                        attrs=0,
                    )
                    cur_y += 1
                    pll_on = morph < 0.05
                    surf.draw_text(
                        px0,
                        cur_y,
                        ("● PLL LOCK  " if pll_on else "○ SLEWING   ") + ("● MORPH" if not pll_on else "● PERSIST")[: max(0, pw - 12)],
                        fg=head_fg if pll_on else ch2_lut[-4],
                        attrs=1 if not pll_on else 0,
                    )
                    cur_y += 1
                    if cur_y < foot_y - 1:
                        qx = px0
                        for ri, (ra, rb) in enumerate(_RATIOS):
                            tag = f"[{ra}:{rb}]" if ri == idx0 else f"{ra}:{rb}"
                            if qx + len(tag) <= px0 + pw:
                                surf.draw_text(qx, cur_y, tag, fg=head_fg if ri == idx0 else dim_text_fg, attrs=1 if ri == idx0 else 2)
                                qx += len(tag) + 1

                if foot_y > ch2_y + wave_h + 1:
                    surf.draw_text(px0, foot_y - 1, "─" * pw, fg=bezel_fg, attrs=2)
                surf.draw_text(px0, foot_y, "TRIG: CH2 ↑   SLOPE +"[:pw], fg=dim_text_fg, attrs=2)
                surf.draw_text(px0, foot_y + 1, "TB: 2.0ms/div  DC CPL"[:pw], fg=dim_text_fg, attrs=2)
                surf.draw_text(px0, foot_y + 2, f"CUR: {a0}:{b0}  NEXT: {a1}:{b1}"[:pw], fg=label_fg, attrs=2)
            else:
                # 80x24 split layout (ih ~ 22)
                surf.draw_text(px0, iy0, f"RATIO {ratio_str:<7} Δφ {deg:5.1f}°"[:pw], fg=label_fg, attrs=1)
                surf.draw_text(px0, iy0 + 1, "─" * pw, fg=bezel_fg, attrs=2)

                ch1_y = iy0 + 2
                surf.draw_text(px0, ch1_y, f"CH1 X(t) {a:4.2f}kHz"[:pw], fg=label_fg, attrs=0)
                _draw_waveform_strip(surf, cfg, px0, ch1_y + 1, wave_w, wave_h, a, delta, t, lut, 0.58)

                ch2_y = ch1_y + 1 + wave_h + 1
                surf.draw_text(px0, ch2_y, f"CH2 Y(t) {b:4.2f}kHz"[:pw], fg=ch2_lut[-4], attrs=0)
                _draw_waveform_strip(surf, cfg, px0, ch2_y + 1, wave_w, wave_h, b, 0.0, t, ch2_lut, 0.58)

                foot_y = min(iy0 + ih - 2, ch2_y + 1 + wave_h + 1)
                if foot_y > ch2_y + wave_h + 1:
                    surf.draw_text(px0, foot_y - 1, "─" * pw, fg=bezel_fg, attrs=2)
                surf.draw_text(px0, foot_y, f"TRIG CH2↑  {bar}  {a1}:{b1}"[:pw], fg=dim_text_fg, attrs=2)
                if foot_y + 1 < iy0 + ih:
                    surf.draw_text(px0, foot_y + 1, "TB 2.0ms  CH1/2 1V"[:pw], fg=dim_text_fg, attrs=2)

        elif mode == "stacked":
            px0 = cfg["panel_x"]  # type: ignore[assignment]
            pw = cfg["panel_inner_w"]  # type: ignore[assignment]
            wave_w = cfg["wave_w"]  # type: ignore[assignment]
            strip_y = iy0 + ih - 3
            surf.draw_text(px0, strip_y - 1, f"RATIO {ratio_str} · Δφ {deg:5.1f}° · TRIG CH2↑"[:pw], fg=label_fg, attrs=1)
            surf.draw_text(px0, strip_y, "X", fg=label_fg, attrs=0)
            _draw_waveform_strip(surf, cfg, px0 + 2, strip_y, wave_w - 2, 2, a, delta, t, lut, 0.58)
            ch2_x = px0 + wave_w + 2
            surf.draw_text(ch2_x, strip_y, "Y", fg=ch2_lut[-4], attrs=0)
            _draw_waveform_strip(surf, cfg, ch2_x + 2, strip_y, wave_w - 2, 2, b, 0.0, t, ch2_lut, 0.58)
        else:
            px0 = cfg["panel_x"]  # type: ignore[assignment]
            pw = cfg["panel_inner_w"]  # type: ignore[assignment]
            surf.draw_text(px0, iy0 + ih - 1, f"XY {ratio_str}  φ {deg:4.0f}°"[:pw], fg=label_fg, attrs=1)

    return _render


def main() -> None:
    """Run the oscilloscope animation standalone."""
    run_standalone(create_renderer, TITLE, DESCRIPTION, PALETTES)
