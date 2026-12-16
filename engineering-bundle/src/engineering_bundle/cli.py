"""Command-line interface and transparent ANSI TUI picker for Engineering Bundle."""

from __future__ import annotations

import argparse
import math
import random
import sys
import textwrap
import time
from typing import Callable, Sequence

from .animations import AnimationEntry, available_slugs, list_animations, load_animation
from .engine import (
    DiffSurface,
    SPARKLE_GLYPHS,
    build_oklab_lut,
    hash2d,
    lerp_rgb,
    run_loop,
)

_RAIL_LUT = build_oklab_lut([(24, 62, 108), (44, 148, 212), (126, 236, 255)], 32)
_BLUEPRINT_CYAN = (108, 224, 252)
_PHOSPHOR_GREEN = (92, 234, 146)
_AMBER_GOLD = (248, 196, 82)
_CRISP_WHITE = (236, 244, 252)
_STEEL = (176, 194, 214)
_MUTED = (114, 134, 162)
_BORDER = (64, 132, 188)
_ALERT_ORANGE = (248, 132, 64)

_Renderer = Callable[[DiffSurface, float, float], None]
_RendererFactory = Callable[[AnimationEntry, str | None], _Renderer]


def _format_list(entries: Sequence[AnimationEntry]) -> str:
    lines: list[str] = [
        "Engineering Terminal Animations Bundle (ANSI Edition)",
        "=" * 78,
        f"{'SLUG':<10} {'TITLE':<36} {'MODALITY'}",
        "-" * 78,
    ]
    for entry in entries:
        lines.append(f"{entry.slug:<10} {entry.title:<36} {entry.modality}")
        lines.append(f"           Palettes: {', '.join(entry.palettes)}")
        if entry.description:
            for wline in textwrap.wrap(entry.description, width=66):
                lines.append(f"           {wline}")
        lines.append("")
    return "\n".join(lines).rstrip()


def _shuffle_on_key(ch: bytes) -> str | None:
    if ch in (b"n", b"N", b"\x1b[C", b"\x1bOC"):
        return "next"
    if ch in (b"p", b"P", b"\x1b[D", b"\x1bOD"):
        return "prev"
    return None


def _run_shuffle(
    entries: Sequence[AnimationEntry],
    fps: int,
    interval: float,
    total_duration: float | None,
    palette: str | None,
    create_renderer: _RendererFactory,
) -> int:
    if not entries:
        return 1
    interval = max(0.1, interval)
    start_time = time.perf_counter()
    idx = 0
    while True:
        entry = entries[idx]
        step_dur = interval
        if total_duration is not None:
            remaining = total_duration - (time.perf_counter() - start_time)
            if remaining <= 0.02:
                break
            step_dur = min(interval, remaining)
        chosen_palette = palette if (palette is not None and palette in entry.palettes) else None
        renderer = create_renderer(entry, chosen_palette)
        renderer_on_key = getattr(renderer, "on_key", None)

        def on_key(key: bytes) -> str | None:
            action = _shuffle_on_key(key)
            if action is None and renderer_on_key is not None:
                return renderer_on_key(key)
            return action

        reason = run_loop(renderer, fps=fps, duration=step_dur, on_key=on_key)
        if reason == "quit":
            break
        if reason == "prev":
            idx = (idx - 1) % len(entries)
        else:
            idx = (idx + 1) % len(entries)
    return 0


def _run_tui_picker(
    entries: Sequence[AnimationEntry], fps: int, create_renderer: _RendererFactory,
    selected: int = 0,
) -> int:
    if not entries:
        return 1

    palette_idx = [0] * len(entries)
    # Deterministic blueprint signal pulses drifting in the transparent outer margin
    signal_traces: list[tuple[float, float, float, int]] = [
        (
            hash2d(i, 1, 137),
            hash2d(i, 2, 137),
            0.09 + hash2d(i, 3, 137) * 0.14,
            1 if i % 2 == 0 else -1,
        )
        for i in range(18)
    ]

    while True:
        action: str | None = None

        def _on_key(ch: bytes) -> str | None:
            nonlocal selected, action
            if ch in (b"\x1b[A", b"\x1bOA", b"k", b"K"):
                selected = (selected - 1) % len(entries)
                return None
            if ch in (b"\x1b[B", b"\x1bOB", b"j", b"J"):
                selected = (selected + 1) % len(entries)
                return None
            if ch in (b"\x1b[C", b"\x1bOC", b"p", b"P"):
                p_len = len(entries[selected].palettes)
                palette_idx[selected] = (palette_idx[selected] + 1) % p_len
                return None
            if ch in (b"\x1b[D", b"\x1bOD"):
                p_len = len(entries[selected].palettes)
                palette_idx[selected] = (palette_idx[selected] - 1) % p_len
                return None
            if len(ch) == 1 and b"1" <= ch <= b"5":
                idx = int(ch.decode("ascii")) - 1
                if idx < len(entries):
                    selected = idx
                return None
            if ch in (b"\r", b"\n"):
                action = "launch"
                return "launch"
            if ch in (b"s", b"S"):
                action = "shuffle"
                return "shuffle"
            if ch in (b"r", b"R"):
                action = "random"
                return "random"
            return None

        def _render_picker(surf: DiffSurface, t: float, _dt: float) -> None:
            surf.clear_back(bg=None)
            cols, rows = surf.cols, surf.rows

            box_w = min(cols - 4, 80)
            box_h = min(rows - 2, len(entries) + 6)
            x0 = max(1, (cols - box_w) // 2)
            y0 = max(1, (rows - box_h) // 2)
            x1 = x0 + box_w - 1
            y1 = y0 + box_h - 1

            # Subtle animated blueprint registration ticks & signal pulses in open bg=None margin
            max_rail = len(_RAIL_LUT) - 1
            for gx in range(4, cols - 2, 12):
                for gy in range(2, rows - 1, 6):
                    if not (x0 <= gx <= x1 and y0 <= gy <= y1):
                        surf.set_glyph(gx, gy, "┼", fg=_RAIL_LUT[3], attrs=2)

            for idx_t, (sx, sy, spd, direction) in enumerate(signal_traces):
                ry = int(sy * rows) % rows
                head_x = int(((sx + t * spd * direction) % 1.0) * cols)
                if not (x0 <= head_x <= x1 and y0 <= ry <= y1):
                    pulse_c = _RAIL_LUT[max_rail] if (idx_t + int(t * 4)) % 3 else _PHOSPHOR_GREEN
                    surf.set_glyph(head_x, ry, "◈" if idx_t % 4 == 0 else "▸" if direction > 0 else "◂", fg=pulse_c, attrs=1)
                for step in range(1, 6):
                    tx = (head_x - step * direction) % cols
                    if not (x0 <= tx <= x1 and y0 <= ry <= y1):
                        e = 1.0 - step / 6.0
                        fg = _RAIL_LUT[int(e * max_rail * 0.75)]
                        ch = "─" if step < 4 else "·"
                        surf.set_glyph(tx, ry, ch, fg=fg, attrs=0 if step < 3 else 2)

            # Double-line schematic box frame over transparent background
            if box_w >= 4 and box_h >= 4:
                surf.draw_box(x0, y0, box_w, box_h, fg=_BORDER, bg=None, attrs=0, style="double")
                # Caliper corner ticks
                if x0 > 0:
                    surf.set_glyph(x0 - 1, y0, "─", fg=_BORDER, attrs=2)
                    surf.set_glyph(x0 - 1, y1, "─", fg=_BORDER, attrs=2)
                if x1 + 1 < cols:
                    surf.set_glyph(x1 + 1, y0, "─", fg=_BORDER, attrs=2)
                    surf.set_glyph(x1 + 1, y1, "─", fg=_BORDER, attrs=2)

            # Header with subtle animated engineering signal pulse
            pulse = 0.5 + 0.5 * math.sin(t * 3.0)
            beacon_c = lerp_rgb(_BLUEPRINT_CYAN, _CRISP_WHITE, pulse)
            spark = SPARKLE_GLYPHS[4 + (int(t * 3.0) & 1)]
            title = "ENGINEERING TERMINAL ANIMATIONS"
            if len(title) > box_w - 8:
                title = "ENGINEERING ANIMATIONS"
            tx = x0 + max(2, (box_w - len(title)) // 2)
            if tx >= x0 + 3:
                surf.set_glyph(tx - 2, y0 + 1, spark, fg=beacon_c, attrs=1)
                surf.set_glyph(tx + len(title) + 1, y0 + 1, spark, fg=beacon_c, attrs=1)
            surf.draw_text(tx, y0 + 1, title, fg=_BLUEPRINT_CYAN, bg=None, attrs=1)

            if box_w >= 6:
                surf.draw_text(x0 + 2, y0 + 2, "─" * (box_w - 4), fg=_BORDER, bg=None, attrs=2)

            # Animation list (1-5)
            list_top = y0 + 3
            for idx, entry in enumerate(entries):
                ry = list_top + idx
                if ry >= y1 - 2:
                    break
                is_sel = idx == selected
                if is_sel:
                    surf.draw_text(x0 + 2, ry, "▶", fg=_ALERT_ORANGE, bg=None, attrs=1)
                num_label = f"[{idx + 1}]"
                surf.draw_text(
                    x0 + 4,
                    ry,
                    num_label,
                    fg=_PHOSPHOR_GREEN if is_sel else _MUTED,
                    bg=None,
                    attrs=1 if is_sel else 2,
                )

                pal_name = entry.palettes[palette_idx[idx]]
                pal_str = f"◀ {pal_name} ▶" if is_sel else pal_name
                max_title = max(12, box_w - 10 - len(pal_str) - 3)
                t_str = entry.title[:max_title]
                surf.draw_text(
                    x0 + 8,
                    ry,
                    t_str,
                    fg=_CRISP_WHITE if is_sel else _STEEL,
                    bg=None,
                    attrs=1 if is_sel else 0,
                )

                pal_x = x1 - 2 - len(pal_str)
                leader_start = x0 + 8 + len(t_str) + 1
                if pal_x > leader_start + 1:
                    if is_sel:
                        dots = "·" * (pal_x - leader_start - 1)
                        surf.draw_text(leader_start, ry, dots, fg=_BORDER, bg=None, attrs=2)
                    surf.draw_text(
                        pal_x,
                        ry,
                        pal_str,
                        fg=_AMBER_GOLD if is_sel else _MUTED,
                        bg=None,
                        attrs=1 if is_sel else 2,
                    )

            # Bottom divider above footer
            if box_w >= 6 and y1 - 2 > list_top:
                surf.draw_text(x0 + 2, y1 - 2, "─" * (box_w - 4), fg=_BORDER, bg=None, attrs=2)

            # Controls footer
            footer = "↑/↓ j/k 1-5: Select │ ←/→ p: Palette │ Enter: Play │ s: Shuffle │ r: Random │ q: Quit"
            if len(footer) > box_w - 4:
                footer = "↑/↓: Select │ ←/→ p: Palette │ Enter: Play │ s: Shuffle │ r: Random │ q: Quit"
            if len(footer) > box_w - 4:
                footer = "↑↓ Select │ ←→ Palette │ Enter Play │ s Shuffle │ r Random │ q Quit"
            fx_pos = x0 + max(2, (box_w - len(footer)) // 2)
            surf.draw_text(fx_pos, y1 - 1, footer[: box_w - 4], fg=_BLUEPRINT_CYAN, bg=None, attrs=0)

        reason = run_loop(_render_picker, fps=min(30, fps), on_key=_on_key)
        if reason == "quit" or action is None:
            return 0
        if action == "launch":
            entry = entries[selected]
            pal = entry.palettes[palette_idx[selected]]
            renderer = create_renderer(entry, pal)
            run_loop(renderer, fps=fps, on_key=getattr(renderer, "on_key", None))
        elif action == "shuffle":
            _run_shuffle(entries, fps=fps, interval=15.0, total_duration=None, palette=None,
                         create_renderer=create_renderer)
        elif action == "random":
            renderer = create_renderer(random.choice(entries), None)
            run_loop(renderer, fps=fps, on_key=getattr(renderer, "on_key", None))


def _build_parser(slugs: Sequence[str]) -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="eng-anim",
        description="60 FPS ANSI character-art engineering terminal animations bundle.",
    )
    parser.add_argument(
        "slug",
        nargs="?",
        help=f"Animation slug to launch ({', '.join(slugs)})",
    )
    parser.add_argument("--list", action="store_true", help="List all bundled animations and exit")
    parser.add_argument("--random", action="store_true", help="Play a randomly selected animation")
    parser.add_argument(
        "--shuffle",
        action="store_true",
        help="Cycle through all animations automatically (n/p to skip, q/Esc to quit)",
    )
    parser.add_argument(
        "--interval",
        type=float,
        default=15.0,
        help="Seconds per animation in --shuffle mode (default: 15.0)",
    )
    parser.add_argument("--fps", type=int, default=60, help="Target frame rate (default: 60)")
    parser.add_argument(
        "--duration",
        type=float,
        default=None,
        help="Auto-exit after DURATION seconds",
    )
    parser.add_argument("--palette", type=str, default=None, help="Color palette name")
    airflow = parser.add_argument_group("airflow options")
    airflow.add_argument("--model", metavar="NAME_OR_PATH", help="wing, cow, car, sphere, or an OBJ/STL file")
    from .animations.wind_tunnel import RENDER_MODES

    airflow.add_argument("--render", choices=RENDER_MODES, help="Display mode (auto uses native pixels where supported)")
    airflow.add_argument("--up", choices=("y", "z"), help="Imported model's vertical axis (OBJ: y; STL: z)")
    return parser


def main(argv: Sequence[str] | None = None) -> int:
    """CLI entrypoint for ``eng-anim`` and ``engineering-bundle``."""
    slugs = available_slugs()
    parser = _build_parser(slugs)
    args = parser.parse_args(argv)
    fps = max(1, args.fps)
    airflow_opts = {
        key: getattr(args, key) for key in ("model", "render", "up")
        if getattr(args, key) is not None
    }

    def create_renderer(entry: AnimationEntry, palette: str | None) -> _Renderer:
        options = airflow_opts if entry.slug == "airflow" else {}
        try:
            return entry.create_renderer(palette, **options)
        except ValueError as exc:
            parser.error(str(exc))

    if args.slug is not None and not (args.list or args.shuffle or args.random):
        try:
            entry = load_animation(args.slug)
        except KeyError as exc:
            parser.error(str(exc))
        if args.palette is not None and args.palette not in entry.palettes:
            parser.error(
                f"Invalid palette {args.palette!r} for {entry.slug!r}. "
                f"Choose from: {', '.join(entry.palettes)}"
            )
        if airflow_opts and entry.slug != "airflow":
            parser.error("--model/--render/--up apply only to the airflow animation")
        renderer = create_renderer(entry, args.palette)
        run_loop(renderer, fps=fps, duration=args.duration, on_key=getattr(renderer, "on_key", None))
        return 0

    entries = list_animations()

    if args.list:
        print(_format_list(entries))
        return 0

    if args.shuffle:
        return _run_shuffle(
            entries,
            fps=fps,
            interval=args.interval,
            total_duration=args.duration,
            palette=args.palette,
            create_renderer=create_renderer,
        )

    if args.random:
        pool = entries
        if args.palette is not None:
            matching = [e for e in entries if args.palette in e.palettes]
            if not matching:
                parser.error(f"No animation supports palette {args.palette!r}")
            pool = matching
        chosen = random.choice(pool)
        renderer = create_renderer(chosen, args.palette)
        run_loop(renderer, fps=fps, duration=args.duration, on_key=getattr(renderer, "on_key", None))
        return 0

    if sys.stdin.isatty() and sys.stdout.isatty():
        selected = slugs.index("airflow") if airflow_opts else 0
        return _run_tui_picker(entries, fps, create_renderer, selected)

    parser.print_help()
    print()
    print(_format_list(entries))
    return 0


__all__ = ["main"]
