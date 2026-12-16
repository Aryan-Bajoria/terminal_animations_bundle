#!/usr/bin/env python3
"""Zero-dependency 60 FPS ANSI differential terminal animation engine.

Provides:
- DEC Mode 2026 synchronized output + single-syscall `os.write` frame flush
- Double-buffered differential `DiffSurface` with CUP / cursor-forward coalescing
- Virtual pen SGR deduplication (`22`/`39`/`49` delta updates) + truecolor / 256 / ANSI-16 / `NO_COLOR`
- 3-tier ANSI intensity (`attrs`: 1=bold highlight, 0=normal, 2=dim trail/shadow)
- OKLab perceptual foreground LUT builder, 4x4 Bayer dithering, Braille/quadrant LUTs, noise & easing
- Monotonic deadline-paced `run_loop` with SIGWINCH resize and guaranteed TTY/signal restore
"""

from __future__ import annotations

import argparse
import math
import os
import select
import shutil
import signal
import sys
import termios
import time
import tty
from typing import Callable, Sequence

Color = tuple[int, int, int] | None
Cell = tuple[str, Color, Color, int]  # (glyph, fg, bg, attrs: 0=normal, 1=bold, 2=dim)

EMPTY_CELL: Cell = (" ", None, None, 0)
SENTINEL_CELL: Cell = ("", (-1, -1, -1), (-1, -1, -1), -1)

SHADE_BLOCKS = (" ", "░", "▒", "▓", "█")
SPARKLE_GLYPHS = ("·", ".", "+", "*", "✧", "✦")

BAYER4 = (
    (0.0 / 16.0 - 0.5, 8.0 / 16.0 - 0.5, 2.0 / 16.0 - 0.5, 10.0 / 16.0 - 0.5),
    (12.0 / 16.0 - 0.5, 4.0 / 16.0 - 0.5, 14.0 / 16.0 - 0.5, 6.0 / 16.0 - 0.5),
    (3.0 / 16.0 - 0.5, 11.0 / 16.0 - 0.5, 1.0 / 16.0 - 0.5, 9.0 / 16.0 - 0.5),
    (15.0 / 16.0 - 0.5, 7.0 / 16.0 - 0.5, 13.0 / 16.0 - 0.5, 5.0 / 16.0 - 0.5),
)

BRAILLE_LUT = tuple(chr(0x2800 + i) for i in range(256))
BRAILLE_BIT = (
    (0x01, 0x08),
    (0x02, 0x10),
    (0x04, 0x20),
    (0x40, 0x80),
)
QUADRANT_LUT = " ▘▝▀▖▌▞▛▗▚▐▜▄▙▟█"

_BOX_STYLES: dict[str, tuple[str, str, str, str, str, str]] = {
    "single": ("┌", "┐", "└", "┘", "─", "│"),
    "double": ("╔", "╗", "╚", "╝", "═", "║"),
    "rounded": ("╭", "╮", "╰", "╯", "─", "│"),
}

_ANSI16_RGB: tuple[tuple[int, int, int, int], ...] = (
    (0, 0, 0, 30),
    (170, 0, 0, 31),
    (0, 170, 0, 32),
    (170, 170, 0, 33),
    (0, 0, 170, 34),
    (170, 0, 170, 35),
    (0, 170, 170, 36),
    (170, 170, 170, 37),
    (85, 85, 85, 90),
    (255, 85, 85, 91),
    (85, 255, 85, 92),
    (255, 255, 85, 93),
    (85, 85, 255, 94),
    (255, 85, 255, 95),
    (85, 255, 255, 96),
    (255, 255, 255, 97),
)


def clamp(v: float, lo: float = 0.0, hi: float = 1.0) -> float:
    return lo if v < lo else (hi if v > hi else v)


def smoothstep(edge0: float, edge1: float, x: float) -> float:
    if edge0 == edge1:
        return 0.0 if x < edge0 else 1.0
    t = clamp((x - edge0) / (edge1 - edge0))
    return t * t * (3.0 - 2.0 * t)


def ease_out_cubic(t: float) -> float:
    u = 1.0 - clamp(t)
    return 1.0 - u * u * u


def ease_in_out_cubic(t: float) -> float:
    t = clamp(t)
    return 4.0 * t * t * t if t < 0.5 else 1.0 - ((-2.0 * t + 2.0) ** 3) * 0.5


def ease_out_back(t: float) -> float:
    c1 = 1.70158
    c3 = c1 + 1.0
    u = clamp(t) - 1.0
    return 1.0 + c3 * u * u * u + c1 * u * u


def lerp_rgb(c1: tuple[int, int, int], c2: tuple[int, int, int], t: float) -> tuple[int, int, int]:
    t = clamp(t)
    return (
        int(c1[0] + (c2[0] - c1[0]) * t + 0.5),
        int(c1[1] + (c2[1] - c1[1]) * t + 0.5),
        int(c1[2] + (c2[2] - c1[2]) * t + 0.5),
    )


def scale_rgb(c: tuple[int, int, int], factor: float) -> tuple[int, int, int]:
    f = max(0.0, factor)
    return (
        min(255, int(c[0] * f + 0.5)),
        min(255, int(c[1] * f + 0.5)),
        min(255, int(c[2] * f + 0.5)),
    )


def add_rgb(
    base: tuple[int, int, int],
    glow: tuple[int, int, int],
    strength: float = 1.0,
) -> tuple[int, int, int]:
    return (
        min(255, max(0, int(base[0] + glow[0] * strength + 0.5))),
        min(255, max(0, int(base[1] + glow[1] * strength + 0.5))),
        min(255, max(0, int(base[2] + glow[2] * strength + 0.5))),
    )


def hash2d(ix: int, iy: int, seed: int = 0) -> float:
    n = (ix * 374761393 + iy * 668265263 + seed * 1442695041) & 0xFFFFFFFF
    n = ((n ^ (n >> 13)) * 1274126177) & 0xFFFFFFFF
    n ^= n >> 16
    return n / 4294967296.0


def value_noise2d(x: float, y: float, seed: int = 0) -> float:
    ix = math.floor(x)
    iy = math.floor(y)
    fx = x - ix
    fy = y - iy
    ux = fx * fx * (3.0 - 2.0 * fx)
    uy = fy * fy * (3.0 - 2.0 * fy)
    a = hash2d(ix, iy, seed)
    b = hash2d(ix + 1, iy, seed)
    c = hash2d(ix, iy + 1, seed)
    d = hash2d(ix + 1, iy + 1, seed)
    return a + (b - a) * ux + (c - a) * uy + (a - b - c + d) * ux * uy


def _srgb_to_lin(c: float) -> float:
    c /= 255.0
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def _lin_to_srgb(c: float) -> int:
    c = 0.0 if c < 0.0 else (1.0 if c > 1.0 else c)
    v = 12.92 * c if c <= 0.0031308 else 1.055 * (c ** (1.0 / 2.4)) - 0.055
    return int(v * 255.0 + 0.5)


def build_oklab_lut(stops: Sequence[tuple[int, int, int]], size: int = 256) -> list[tuple[int, int, int]]:
    """Precompute a perceptual OKLab color ramp LUT from sRGB stops."""
    if not stops:
        return [(255, 255, 255)] * max(1, size)
    if len(stops) == 1 or size <= 1:
        return [stops[0]] * max(1, size)

    labs: list[tuple[float, float, float]] = []
    for r, g, b in stops:
        lr, lg, lb = _srgb_to_lin(r), _srgb_to_lin(g), _srgb_to_lin(b)
        l = (0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb) ** (1.0 / 3.0)
        m = (0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb) ** (1.0 / 3.0)
        s = (0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb) ** (1.0 / 3.0)
        labs.append((
            0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
            1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
            0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
        ))
    n_seg = len(labs) - 1
    lut: list[tuple[int, int, int]] = []
    for i in range(size):
        t = (i / (size - 1)) * n_seg
        idx = min(int(t), n_seg - 1)
        f = t - idx
        L = labs[idx][0] + (labs[idx + 1][0] - labs[idx][0]) * f
        a = labs[idx][1] + (labs[idx + 1][1] - labs[idx][1]) * f
        b_ = labs[idx][2] + (labs[idx + 1][2] - labs[idx][2]) * f
        l = (L + 0.3963377774 * a + 0.2158037573 * b_) ** 3
        m = (L - 0.1055613458 * a - 0.0638541728 * b_) ** 3
        s = (L - 0.0894841775 * a - 1.2914855480 * b_) ** 3
        lut.append((
            _lin_to_srgb(+4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s),
            _lin_to_srgb(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s),
            _lin_to_srgb(-0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s),
        ))
    return lut


def _rgb_to_256(r: int, g: int, b: int) -> int:
    if r == g == b:
        if r < 8:
            return 16
        if r > 248:
            return 231
        return round(((r - 8) / 247.0) * 24) + 232
    return 16 + 36 * round(r / 255.0 * 5) + 6 * round(g / 255.0 * 5) + round(b / 255.0 * 5)


def _rgb_to_ansi16(r: int, g: int, b: int, is_bg: bool = False) -> int:
    best_code = 37
    best_dist = 1 << 30
    for ar, ag, ab, code in _ANSI16_RGB:
        dr = r - ar
        dg = g - ag
        db = b - ab
        dist = dr * dr + dg * dg + db * db
        if dist < best_dist:
            best_dist = dist
            best_code = code
    return best_code + 10 if is_bg else best_code


class DiffSurface:
    """Double-buffered ANSI terminal surface with SGR pen deduplication & DEC-2026 flush."""

    def __init__(self) -> None:
        self.no_color = bool(os.environ.get("NO_COLOR", ""))
        ct = os.environ.get("COLORTERM", "").lower()
        term = os.environ.get("TERM", "").lower()
        if self.no_color:
            self.truecolor = False
            self.color256 = False
        elif "truecolor" in ct or "24bit" in ct:
            self.truecolor = True
            self.color256 = False
        elif "256color" in term or "256" in ct:
            self.truecolor = False
            self.color256 = True
        elif ct == "" and term not in ("ansi", "vt100", "xterm", "linux", "dumb"):
            self.truecolor = True
            self.color256 = False
        else:
            self.truecolor = False
            self.color256 = False
        self.cols = 0
        self.rows = 0
        self.front: list[list[Cell]] = []
        self.back: list[list[Cell]] = []
        self._needs_resize = False
        self._clear_pending = False
        self._graphics = b""
        self._graphics_cleanup = b""
        self.resize_epoch = 0
        self.resize()

    def mark_resized(self, *_args: object) -> None:
        self._needs_resize = True

    def resize(self) -> None:
        size = shutil.get_terminal_size((100, 32))
        self.cols = max(20, size.columns)
        self.rows = max(8, size.lines)
        self.front = [[SENTINEL_CELL] * self.cols for _ in range(self.rows)]
        self.back = [[EMPTY_CELL] * self.cols for _ in range(self.rows)]
        self.resize_epoch += 1

    def begin_frame(self) -> None:
        if self._needs_resize:
            self._needs_resize = False
            self.resize()
            self._clear_pending = True

    def set_graphics(self, frame: bytes, cleanup: bytes) -> None:
        """Queue an image update and its owned-resource cleanup for this terminal."""
        self._graphics, self._graphics_cleanup = frame, cleanup

    def clear_back(self, bg: Color = None) -> None:
        """Reset back buffer, defaulting to native transparent terminal background (`bg=None`)."""
        cell: Cell = (" ", None, bg, 0)
        cols = self.cols
        for y in range(self.rows):
            self.back[y] = [cell] * cols

    def set_cell(
        self,
        x: int,
        y: int,
        glyph: str,
        fg: Color = None,
        bg: Color = None,
        attrs: int = 0,
    ) -> None:
        if 0 <= x < self.cols and 0 <= y < self.rows:
            self.back[y][x] = (glyph, fg, bg, attrs)

    def set_glyph(
        self,
        x: int,
        y: int,
        glyph: str,
        fg: Color = None,
        attrs: int = 0,
        bg: Color = None,
    ) -> None:
        """Place a foreground glyph onto the native transparent background (`bg=None` by default)."""
        if 0 <= x < self.cols and 0 <= y < self.rows:
            self.back[y][x] = (glyph, fg, bg, attrs)

    def draw_text(
        self,
        x: int,
        y: int,
        text: str,
        fg: Color = None,
        bg: Color = None,
        attrs: int = 0,
    ) -> None:
        if not (0 <= y < self.rows):
            return
        row = self.back[y]
        cols = self.cols
        for i, ch in enumerate(text):
            cx = x + i
            if 0 <= cx < cols:
                row[cx] = (ch, fg, bg, attrs)

    def draw_box(
        self,
        x: int,
        y: int,
        w: int,
        h: int,
        fg: Color = None,
        bg: Color = None,
        attrs: int = 0,
        style: str = "single",
        fill: bool = False,
    ) -> None:
        if w < 2 or h < 2:
            return
        tl, tr, bl, br, hz, vt = _BOX_STYLES.get(style, _BOX_STYLES["single"])
        x1 = x + w - 1
        y1 = y + h - 1
        self.set_cell(x, y, tl, fg, bg, attrs)
        self.set_cell(x1, y, tr, fg, bg, attrs)
        self.set_cell(x, y1, bl, fg, bg, attrs)
        self.set_cell(x1, y1, br, fg, bg, attrs)
        for cx in range(x + 1, x1):
            self.set_cell(cx, y, hz, fg, bg, attrs)
            self.set_cell(cx, y1, hz, fg, bg, attrs)
        for cy in range(y + 1, y1):
            self.set_cell(x, cy, vt, fg, bg, attrs)
            self.set_cell(x1, cy, vt, fg, bg, attrs)
            if fill:
                for cx in range(x + 1, x1):
                    self.set_cell(cx, cy, " ", fg, bg, attrs)

    def draw_line(
        self,
        x0: int,
        y0: int,
        x1: int,
        y1: int,
        glyph: str | None = None,
        fg: Color = None,
        bg: Color = None,
        attrs: int = 0,
    ) -> None:
        """Draw a Bresenham line; auto-selects directional contour glyph when `glyph=None`."""
        dx_total = x1 - x0
        dy_total = y1 - y0
        if glyph is None:
            adx = abs(dx_total) * 0.5  # 1:2 terminal cell aspect compensation
            ady = abs(dy_total)
            if adx < 0.35 * max(1.0, ady):
                glyph = "│"
            elif ady < 0.35 * max(1.0, adx):
                glyph = "─"
            elif (dx_total > 0 and dy_total > 0) or (dx_total < 0 and dy_total < 0):
                glyph = "\\"
            else:
                glyph = "/"

        dx = abs(dx_total)
        dy = -abs(dy_total)
        sx = 1 if x0 < x1 else -1
        sy = 1 if y0 < y1 else -1
        err = dx + dy
        x, y = x0, y0
        while True:
            self.set_cell(x, y, glyph, fg, bg, attrs)
            if x == x1 and y == y1:
                break
            e2 = 2 * err
            if e2 >= dy:
                err += dy
                x += sx
            if e2 <= dx:
                err += dx
                y += sy

    def _sgr_fg(self, fg: tuple[int, int, int]) -> str:
        if self.truecolor:
            return f"38;2;{fg[0]};{fg[1]};{fg[2]}"
        if self.color256:
            return f"38;5;{_rgb_to_256(*fg)}"
        return str(_rgb_to_ansi16(*fg, is_bg=False))

    def _sgr_bg(self, bg: tuple[int, int, int]) -> str:
        if self.truecolor:
            return f"48;2;{bg[0]};{bg[1]};{bg[2]}"
        if self.color256:
            return f"48;5;{_rgb_to_256(*bg)}"
        return str(_rgb_to_ansi16(*bg, is_bg=True))

    def flush(self) -> int:
        out: list[str] = ["\x1b[?2026h"]
        if self._clear_pending:
            out.append("\x1b[0m\x1b[2J")
            self._clear_pending = False

        cur_fg: Color = (-2, -2, -2)
        cur_bg: Color = (-2, -2, -2)
        cur_attrs = -1
        cur_x = -1
        cur_y = -1
        changed = 0

        for y in range(self.rows):
            frow = self.front[y]
            brow = self.back[y]
            for x in range(self.cols):
                cell = brow[x]
                if cell == frow[x]:
                    continue
                frow[x] = cell
                changed += 1
                glyph, fg, bg, attrs = cell

                if cur_y != y or cur_x != x:
                    if cur_y == y and 0 < (x - cur_x) <= 4:
                        out.append(f"\x1b[{x - cur_x}C")
                    else:
                        out.append(f"\x1b[{y + 1};{x + 1}H")

                sgr_parts: list[str] = []
                if attrs != cur_attrs:
                    if cur_attrs == -1:
                        sgr_parts.append("0")
                        cur_fg = None
                        cur_bg = None
                    else:
                        # Delta reset bold/dim intensity (SGR 22) without clobbering active fg/bg
                        sgr_parts.append("22")
                    if attrs & 1:
                        sgr_parts.append("1")
                    if attrs & 2:
                        sgr_parts.append("2")
                    cur_attrs = attrs

                if not self.no_color:
                    if fg is not None and fg != cur_fg:
                        if glyph != " ":
                            sgr_parts.append(self._sgr_fg(fg))
                            cur_fg = fg
                    elif fg is None and glyph != " " and cur_fg is not None:
                        sgr_parts.append("39")
                        cur_fg = None

                    if bg != cur_bg:
                        if bg is None:
                            sgr_parts.append("49")
                        else:
                            sgr_parts.append(self._sgr_bg(bg))
                        cur_bg = bg

                if sgr_parts:
                    out.append(f"\x1b[{';'.join(sgr_parts)}m")

                out.append(glyph)
                cur_x = x + 1
                cur_y = y

        graphics, self._graphics = self._graphics, b""
        if changed == 0 and len(out) == 1 and not graphics:
            return 0

        if graphics:
            payload = b"".join(("".join(out).encode("utf-8"), graphics, b"\x1b[?2026l"))
        else:
            out.append("\x1b[?2026l")
            payload = "".join(out).encode("utf-8")
        fd = sys.stdout.fileno()
        written = os.write(fd, payload)
        if written < len(payload):
            rest = memoryview(payload)
            while written < len(payload):
                written += os.write(fd, rest[written:])
        return written


def run_loop(
    render_fn: Callable[[DiffSurface, float, float], None],
    fps: int = 60,
    duration: float | None = None,
    on_key: Callable[[bytes], str | None] | None = None,
) -> str:
    """Run deadline-paced animation loop with guaranteed TTY/signal restoration."""
    surface = DiffSurface()
    stop = False

    def _handle_stop(*_args: object) -> None:
        nonlocal stop
        stop = True

    old_sigint = signal.signal(signal.SIGINT, _handle_stop)
    old_sigterm = signal.signal(signal.SIGTERM, _handle_stop)
    old_sigwinch = signal.signal(signal.SIGWINCH, surface.mark_resized)

    stdin_fd = sys.stdin.fileno() if sys.stdin.isatty() else None
    old_termios = None
    exit_reason = "quit"

    try:
        if stdin_fd is not None:
            old_termios = termios.tcgetattr(stdin_fd)
            tty.setcbreak(stdin_fd)

        os.write(sys.stdout.fileno(), b"\x1b[?1049h\x1b[?25l\x1b[?7l\x1b[2J")

        frame_budget = 1.0 / max(1, fps)
        t0 = time.perf_counter()
        prev = t0
        next_deadline = t0

        while not stop:
            now = time.perf_counter()
            t = now - t0
            if duration is not None and t >= duration:
                exit_reason = "duration"
                break
            dt = min(0.1, now - prev)
            prev = now

            surface.begin_frame()
            render_fn(surface, t, dt)
            surface.flush()

            next_deadline += frame_budget
            sleep_for = next_deadline - time.perf_counter()
            if sleep_for < -frame_budget:
                next_deadline = time.perf_counter()
                sleep_for = 0.0

            if stdin_fd is not None:
                rlist, _, _ = select.select([stdin_fd], [], [], max(0.0, sleep_for))
                if rlist:
                    ch = os.read(stdin_fd, 8)
                    if ch == b"\x03":
                        exit_reason = "quit"
                        break
                    if on_key is not None:
                        result = on_key(ch)
                        if result is not None:
                            exit_reason = result
                            break
                    if ch in (b"q", b"Q", b"\x1b"):
                        exit_reason = "quit"
                        break
            elif sleep_for > 0:
                time.sleep(sleep_for)
    finally:
        try:
            os.write(sys.stdout.fileno(), surface._graphics_cleanup + b"\x1b[?2026l\x1b[0m\x1b[?7h\x1b[?25h\x1b[?1049l")
        finally:
            if stdin_fd is not None and old_termios is not None:
                termios.tcsetattr(stdin_fd, termios.TCSADRAIN, old_termios)
            signal.signal(signal.SIGINT, old_sigint)
            signal.signal(signal.SIGTERM, old_sigterm)
            signal.signal(signal.SIGWINCH, old_sigwinch)

    return exit_reason


def run_standalone(
    create_renderer: Callable[[str], Callable[[DiffSurface, float, float], None]],
    title: str,
    description: str,
    palettes: Sequence[str],
) -> None:
    """Standard CLI runner supporting --fps, --duration, and --palette."""
    parser = argparse.ArgumentParser(prog=title, description=description)
    parser.add_argument("--fps", type=int, default=60, help="Target frame rate (default: 60)")
    parser.add_argument("--duration", type=float, default=None, help="Auto-exit after N seconds")
    parser.add_argument("--palette", choices=list(palettes), default=palettes[0], help="Color palette")
    args = parser.parse_args()
    run_loop(create_renderer(args.palette), fps=max(1, args.fps), duration=args.duration)


if __name__ == "__main__":
    _DEMO_PALETTES: dict[str, list[tuple[int, int, int]]] = {
        "blueprint": [(16, 48, 86), (26, 132, 206), (116, 226, 252), (236, 250, 255)],
        "oscilloscope": [(14, 54, 28), (24, 152, 74), (104, 242, 146), (230, 255, 238)],
        "amber": [(66, 32, 8), (174, 90, 18), (248, 172, 46), (255, 240, 192)],
    }

    def _create_demo_renderer(palette: str = "blueprint") -> Callable[[DiffSurface, float, float], None]:
        stops = _DEMO_PALETTES.get(palette, _DEMO_PALETTES["blueprint"])
        lut = build_oklab_lut(stops, size=64)
        max_idx = len(lut) - 1
        head_fg = lut[-1]
        frame_fg = lut[int(max_idx * 0.45)]
        contour_fg = lut[int(max_idx * 0.78)]

        def _render(surf: DiffSurface, t: float, _dt: float) -> None:
            surf.clear_back(bg=None)
            cols, rows = surf.cols, surf.rows
            cx = cols * 0.5
            cy = rows * 0.5
            inv_scale = 1.0 / max(1.0, min(cols * 0.5, rows) * 0.44)

            for y in range(2, rows - 2):
                dy = (y - cy) * inv_scale
                bayer_row = BAYER4[y & 3]
                for x in range(2, cols - 2):
                    dx = ((x - cx) * 0.5) * inv_scale
                    r = math.hypot(dx, dy)
                    if r > 0.90:
                        continue
                    ang = math.atan2(dy, dx)
                    wave = 0.5 + 0.5 * math.sin(r * 10.0 - t * 3.6 + math.cos(ang * 4.0 - t * 1.4))
                    density = (1.0 - smoothstep(0.18, 0.88, r)) * (0.40 + 0.60 * wave)
                    if density < 0.16:
                        continue
                    if 0.68 <= r <= 0.84 and wave > 0.55:
                        tang = (ang + math.pi * 0.5) % math.pi
                        if tang < math.pi * 0.125 or tang >= math.pi * 0.875:
                            ch = "─"
                        elif tang < math.pi * 0.375:
                            ch = "\\"
                        elif tang < math.pi * 0.625:
                            ch = "│"
                        else:
                            ch = "/"
                        surf.set_glyph(x, y, ch, fg=contour_fg, attrs=1 if wave > 0.82 else 0)
                    else:
                        dithered = clamp(density + bayer_row[x & 3] * 0.18)
                        idx = min(4, max(1, int(dithered * 4.99)))
                        attrs = 1 if dithered > 0.78 else (2 if dithered < 0.34 else 0)
                        surf.set_glyph(x, y, SHADE_BLOCKS[idx], fg=lut[int(clamp(dithered) * max_idx)], attrs=attrs)

            surf.draw_box(0, 0, cols, rows, fg=frame_fg, attrs=2, style="rounded")
            title_txt = " ENGINEERING ENGINE · HARMONIC CORE "
            if cols > len(title_txt) + 4:
                surf.draw_text((cols - len(title_txt)) // 2, 0, title_txt, fg=head_fg, attrs=1)
            for i in range(6):
                ang = t * 0.9 + i * (math.pi / 3.0)
                sx = int(round(cx + math.cos(ang) * (0.74 / inv_scale) * 2.0))
                sy = int(round(cy + math.sin(ang) * (0.74 / inv_scale)))
                sp = SPARKLE_GLYPHS[(i + int(t * 6.0)) % len(SPARKLE_GLYPHS)]
                surf.set_glyph(sx, sy, sp, fg=head_fg, attrs=1)

        return _render

    run_standalone(
        _create_demo_renderer,
        title="eng-engine-demo",
        description="Engineering Bundle differential ANSI engine verification demo",
        palettes=("blueprint", "oscilloscope", "amber"),
    )
