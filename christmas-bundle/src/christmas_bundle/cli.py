"""Command-line interface and transparent ANSI TUI picker for Christmas Bundle."""

from __future__ import annotations

import argparse
import math
import random
import sys
import textwrap
import time
from typing import Sequence

from .animations import AnimationEntry, available_slugs, list_animations, load_animation
from .engine import (
    DiffSurface,
    SPARKLE_GLYPHS,
    build_oklab_lut,
    hash2d,
    lerp_rgb,
    run_loop,
)

_SNOW_LUT = build_oklab_lut([(110, 140, 185), (185, 215, 245), (242, 250, 255)], 32)
_GOLD = (248, 214, 114)
_CREAM = (242, 238, 224)
_SILVER = (196, 206, 222)
_MUTED = (132, 146, 172)
_PINE = (78, 212, 134)
_CRIMSON = (242, 82, 96)
_CYAN = (114, 228, 248)
_BORDER = (86, 132, 178)


def _format_list(entries: Sequence[AnimationEntry]) -> str:
    lines: list[str] = [
        "Christmas Terminal Animations Bundle (ANSI Edition)",
        "=" * 78,
        f"{'SLUG':<10} {'TITLE':<32} {'MODALITY':<34}",
        "-" * 78,
    ]
    for entry in entries:
        lines.append(f"{entry.slug:<10} {entry.title:<32} {entry.modality}")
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
        renderer = entry.create_renderer(chosen_palette)
        reason = run_loop(renderer, fps=fps, duration=step_dur, on_key=_shuffle_on_key)
        if reason == "quit":
            break
        if reason == "prev":
            idx = (idx - 1) % len(entries)
        else:
            idx = (idx + 1) % len(entries)
    return 0


def _run_tui_picker(entries: Sequence[AnimationEntry], fps: int) -> int:
    if not entries:
        return 1

    selected = 0
    palette_idx = [0] * len(entries)
    snow_flakes: list[tuple[float, float, float, float, str]] = [
        (
            hash2d(i, 1, 91),
            hash2d(i, 2, 91),
            0.035 + hash2d(i, 3, 91) * 0.045,
            hash2d(i, 4, 91) * 6.283,
            "❄" if hash2d(i, 5, 91) > 0.65 else ("*" if hash2d(i, 5, 91) > 0.30 else "·"),
        )
        for i in range(34)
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
            if len(ch) == 1 and b"1" <= ch <= b"6":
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

            box_w = min(cols - 4, 78)
            box_h = min(rows - 2, 18)
            x0 = max(1, (cols - box_w) // 2)
            y0 = max(1, (rows - box_h) // 2)
            x1 = x0 + box_w - 1
            y1 = y0 + box_h - 1

            # Subtle animated falling snow & Matrix-style dim wake in native transparent margin
            max_snow = len(_SNOW_LUT) - 1
            for sx, sy, spd, phase, glyph in snow_flakes:
                fx = int((sx * cols + math.sin(t * 0.85 + phase) * 1.8) % cols)
                fy = int(((sy + t * spd) % 1.0) * rows)
                if not (x0 <= fx <= x1 and y0 <= fy <= y1):
                    twinkle = 0.5 + 0.5 * math.sin(t * 2.4 + phase)
                    fg = _SNOW_LUT[int(twinkle * max_snow)]
                    surf.set_glyph(fx, fy, glyph, fg=fg, attrs=1 if glyph == "❄" else 0)
                    trail_y = (fy - 1) % rows
                    if not (x0 <= fx <= x1 and y0 <= trail_y <= y1):
                        surf.set_glyph(fx, trail_y, "·" if glyph != "·" else ".", fg=_SNOW_LUT[4], attrs=2)

            # Crisp double-line ANSI box frame over transparent background
            if box_w >= 4 and box_h >= 4:
                surf.draw_box(x0, y0, box_w, box_h, fg=_BORDER, bg=None, attrs=0, style="double")

            # Header
            pulse = 0.5 + 0.5 * math.sin(t * 2.6)
            star_c = lerp_rgb(_GOLD, (255, 250, 214), pulse)
            spark = SPARKLE_GLYPHS[4 + (int(t * 3.0) & 1)]
            title = "CHRISTMAS TERMINAL ANIMATIONS · ANSI"
            if len(title) > box_w - 8:
                title = "CHRISTMAS ANIMATIONS · ANSI"
            tx = x0 + max(2, (box_w - len(title)) // 2)
            if tx >= x0 + 3:
                surf.set_glyph(tx - 2, y0 + 1, spark, fg=star_c, attrs=1)
                surf.set_glyph(tx + len(title) + 1, y0 + 1, spark, fg=star_c, attrs=1)
            surf.draw_text(tx, y0 + 1, title, fg=_GOLD, bg=None, attrs=1)

            subtitle = "60 FPS Differential ANSI · Native Transparent BG · Zero Dependencies"
            if len(subtitle) > box_w - 4:
                subtitle = "60 FPS Differential ANSI · Transparent BG"
            if len(subtitle) <= box_w - 4:
                surf.draw_text(x0 + (box_w - len(subtitle)) // 2, y0 + 2, subtitle, fg=_MUTED, bg=None, attrs=2)

            if box_w >= 6:
                surf.draw_text(x0 + 2, y0 + 3, "─" * (box_w - 4), fg=_BORDER, bg=None, attrs=2)

            # Animation list
            list_top = y0 + 4
            for idx, entry in enumerate(entries):
                ry = list_top + idx
                if ry >= y1 - 3:
                    break
                is_sel = idx == selected
                if is_sel:
                    surf.draw_text(x0 + 2, ry, "▶", fg=_CRIMSON, bg=None, attrs=1)
                num_label = f"[{idx + 1}]"
                surf.draw_text(x0 + 4, ry, num_label, fg=_PINE if is_sel else _MUTED, bg=None, attrs=1 if is_sel else 2)

                pal_name = entry.palettes[palette_idx[idx]]
                pal_str = f"◀ {pal_name} ▶" if is_sel else pal_name
                max_title = max(12, box_w - 10 - len(pal_str) - 3)
                t_str = entry.title[:max_title]
                surf.draw_text(x0 + 8, ry, t_str, fg=_CREAM if is_sel else _SILVER, bg=None, attrs=1 if is_sel else 0)

                pal_x = x1 - 2 - len(pal_str)
                leader_start = x0 + 8 + len(t_str) + 1
                if pal_x > leader_start + 1:
                    if is_sel:
                        dots = "·" * (pal_x - leader_start - 1)
                        surf.draw_text(leader_start, ry, dots, fg=_BORDER, bg=None, attrs=2)
                    surf.draw_text(pal_x, ry, pal_str, fg=_CYAN if is_sel else _MUTED, bg=None, attrs=1 if is_sel else 2)

            # Highlighted entry details
            info_y = list_top + len(entries) + 1
            if info_y < y1 - 2:
                surf.draw_text(x0 + 2, info_y - 1, "─" * (box_w - 4), fg=_BORDER, bg=None, attrs=2)
                cur = entries[selected]
                mod_line = f"Slug: {cur.slug}   Style: {cur.modality}"
                surf.draw_text(x0 + 3, info_y, mod_line[: box_w - 6], fg=_PINE, bg=None, attrs=0)
                desc_lines = textwrap.wrap(cur.description, width=max(20, box_w - 6))
                for di, dline in enumerate(desc_lines[:2]):
                    if info_y + 1 + di < y1 - 1:
                        surf.draw_text(x0 + 3, info_y + 1 + di, dline, fg=_CREAM, bg=None, attrs=2)

            # Controls footer
            footer = "↑/↓ j/k 1-6: Select │ ←/→ p: Palette │ Enter: Play │ s: Shuffle │ r: Random │ q: Quit"
            if len(footer) > box_w - 4:
                footer = "↑/↓: Select │ ←/→ p: Palette │ Enter: Play │ s: Shuffle │ r: Random │ q: Quit"
            if len(footer) > box_w - 4:
                footer = "↑↓ Select │ ←→ Palette │ Enter Play │ s Shuffle │ r Random │ q Quit"
            fx_pos = x0 + max(2, (box_w - len(footer)) // 2)
            surf.draw_text(fx_pos, y1 - 1, footer[: box_w - 4], fg=_GOLD, bg=None, attrs=0)

        reason = run_loop(_render_picker, fps=min(30, fps), on_key=_on_key)
        if reason == "quit" or action is None:
            return 0
        if action == "launch":
            entry = entries[selected]
            pal = entry.palettes[palette_idx[selected]]
            renderer = entry.create_renderer(pal)
            run_loop(renderer, fps=fps)
        elif action == "shuffle":
            _run_shuffle(entries, fps=fps, interval=15.0, total_duration=None, palette=None)
        elif action == "random":
            entry = random.choice(entries)
            renderer = entry.create_renderer(entry.palettes[0])
            run_loop(renderer, fps=fps)


def _build_parser(slugs: Sequence[str]) -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="xmas-anim",
        description="60 FPS ANSI character-art festive terminal animations bundle.",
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
    return parser


def main(argv: Sequence[str] | None = None) -> int:
    """CLI entrypoint for ``xmas-anim`` and ``christmas-bundle``."""
    slugs = available_slugs()
    parser = _build_parser(slugs)
    args = parser.parse_args(argv)
    fps = max(1, args.fps)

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
        renderer = entry.create_renderer(args.palette if args.palette else entry.palettes[0])
        run_loop(renderer, fps=fps, duration=args.duration)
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
        )

    if args.random:
        pool = entries
        if args.palette is not None:
            matching = [e for e in entries if args.palette in e.palettes]
            if not matching:
                parser.error(f"No animation supports palette {args.palette!r}")
            pool = matching
        chosen = random.choice(pool)
        renderer = chosen.create_renderer(args.palette if args.palette else chosen.palettes[0])
        run_loop(renderer, fps=fps, duration=args.duration)
        return 0

    if sys.stdin.isatty() and sys.stdout.isatty():
        return _run_tui_picker(entries, fps=fps)

    parser.print_help()
    print()
    print(_format_list(entries))
    return 0


__all__ = ["main"]
