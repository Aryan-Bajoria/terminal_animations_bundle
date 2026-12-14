"""Live PCB Signal & Logic Bus animation over a native transparent terminal background."""

from __future__ import annotations

from dataclasses import dataclass
import math
from typing import Callable

from ...engine import (
    DiffSurface,
    build_oklab_lut,
    clamp,
    hash2d,
    run_standalone,
)

SLUG = "circuit"
TITLE = "Live PCB Signal & Logic Bus"
DESCRIPTION = (
    "Multi-chip PCB schematic with routed copper buses, solder vias, and "
    "Matrix-style living logic packets pulsing between CLK, CPU, ALU, MEM, and I/O."
)
MODALITY = "ANSI Character Art + Shaded Blocks"
PALETTES = ("solder", "amber", "cyber")

_PALETTE_STOPS: dict[str, dict[str, list[tuple[int, int, int]]]] = {
    "solder": {
        "trace": [(18, 66, 40), (32, 138, 82), (96, 232, 152), (232, 255, 240)],
        "signal": [(72, 62, 18), (196, 168, 42), (250, 236, 112), (255, 252, 224)],
        "clock": [(22, 86, 68), (52, 198, 152), (144, 248, 212), (240, 255, 248)],
        "ic": [(40, 78, 64), (108, 170, 146), (210, 240, 226)],
    },
    "amber": {
        "trace": [(74, 34, 10), (164, 82, 20), (242, 164, 48), (255, 238, 192)],
        "signal": [(98, 32, 14), (222, 92, 32), (255, 202, 78), (255, 248, 224)],
        "clock": [(88, 52, 12), (206, 134, 34), (255, 224, 108), (255, 250, 228)],
        "ic": [(92, 54, 24), (186, 132, 68), (252, 222, 168)],
    },
    "cyber": {
        "trace": [(20, 52, 92), (32, 136, 196), (102, 228, 252), (236, 252, 255)],
        "signal": [(54, 36, 112), (144, 84, 236), (122, 246, 255), (246, 252, 255)],
        "clock": [(24, 78, 104), (48, 188, 206), (152, 248, 255), (242, 254, 255)],
        "ic": [(42, 68, 108), (116, 168, 214), (222, 242, 255)],
    },
}

_DATA_HEADS = ("█", "▓", "✦", "0", "1", "F", "A", "E", "C", "9")
_DATA_BODY = ("▓", "▒", "0", "1", "F", "A", "7", "3", "C", "E")
_CLK_HEADS = ("✦", "█", "◈", "1", "0")
_ALU_OPS = ("ADD", "XOR", "SHL", "MUL", "AND", "CMP", "ROL", "SUB")

_PIN_GLYPH_SINGLE = {
    "up": "┴",
    "down": "┬",
    "left": "┤",
    "right": "├",
}
_PIN_GLYPH_DOUBLE = {
    "up": "╧",
    "down": "╤",
    "left": "╢",
    "right": "╟",
}


@dataclass(frozen=True)
class _Chip:
    name: str
    x: int
    y: int
    w: int
    h: int
    double: bool
    tag: str


@dataclass(frozen=True)
class _Trace:
    points: tuple[tuple[int, int], ...]
    glyphs: tuple[str, ...]
    vias: frozenset[tuple[int, int]]
    src_ic: str
    dst_ic: str
    src_pin: tuple[int, int]
    dst_pin: tuple[int, int]
    kind: str  # "clk" | "addr" | "data" | "alu" | "io"
    speed: float
    period: float
    phase: float
    trail_len: float


@dataclass(frozen=True)
class _BoardLayout:
    cols: int
    rows: int
    chips: dict[str, _Chip]
    pins: tuple[tuple[int, int, str, str], ...]  # (x, y, glyph, ic_name)
    traces: tuple[_Trace, ...]
    static_cells: tuple[tuple[int, int, str, str, int], ...]  # (x, y, glyph, role, attrs)
    compact: bool


def _append_segment(pts: list[tuple[int, int]], x0: int, y0: int, x1: int, y1: int) -> None:
    """Append integer grid points from (x0, y0) to (x1, y1) along axis or 45-deg diagonal."""
    dx = x1 - x0
    dy = y1 - y0
    steps = max(abs(dx), abs(dy))
    if steps == 0:
        if not pts or pts[-1] != (x0, y0):
            pts.append((x0, y0))
        return
    sx = 0 if dx == 0 else (1 if dx > 0 else -1)
    sy = 0 if dy == 0 else (1 if dy > 0 else -1)
    start = 1 if (pts and pts[-1] == (x0, y0)) else 0
    for s in range(start, steps + 1):
        pts.append((x0 + sx * s, y0 + sy * s))


def _route_chamfer_h(
    x0: int,
    y0: int,
    x1: int,
    y1: int,
    diag_left_x: int,
) -> list[tuple[int, int]]:
    """Route horizontal -> 45-degree chamfer -> horizontal using canonical left-to-right geometry."""
    if x0 > x1:
        rev = _route_chamfer_h(x1, y1, x0, y0, diag_left_x)
        rev.reverse()
        return rev

    pts: list[tuple[int, int]] = []
    dy = y1 - y0
    ady = abs(dy)
    if ady == 0:
        _append_segment(pts, x0, y0, x1, y1)
        return pts

    if x1 - x0 <= ady + 1:
        mid_x = (x0 + x1) // 2
        _append_segment(pts, x0, y0, mid_x, y0)
        _append_segment(pts, mid_x, y0, mid_x, y1)
        _append_segment(pts, mid_x, y1, x1, y1)
        return pts

    dlx = max(x0, min(diag_left_x, x1 - ady - 1))
    drx = dlx + ady
    _append_segment(pts, x0, y0, dlx, y0)
    _append_segment(pts, dlx, y0, drx, y1)
    _append_segment(pts, drx, y1, x1, y1)
    return pts


def _route_ortho(waypoints: list[tuple[int, int]]) -> list[tuple[int, int]]:
    """Route orthogonal polyline through waypoints."""
    pts: list[tuple[int, int]] = []
    for i in range(len(waypoints) - 1):
        _append_segment(pts, waypoints[i][0], waypoints[i][1], waypoints[i + 1][0], waypoints[i + 1][1])
    return pts


def _glyphs_for_path(
    pts: list[tuple[int, int]],
    src_pin: tuple[int, int] | None = None,
    dst_pin: tuple[int, int] | None = None,
) -> list[str]:
    """Select crisp PCB trace glyphs (─, │, ┌, ┐, └, ┘, /, \\) for each point in a path."""
    n = len(pts)
    if n == 0:
        return []
    # Canonicalize left-to-right when endpoints differ horizontally so 45-deg chamfers look identical.
    if n >= 2 and pts[0][0] > pts[-1][0]:
        rev_glyphs = _glyphs_for_path(list(reversed(pts)), dst_pin, src_pin)
        rev_glyphs.reverse()
        return rev_glyphs

    def _step_glyph(dx0: int, dy0: int, dx1: int, dy1: int) -> str:
        if dx0 != 0 and dy0 != 0:
            return "\\" if dx0 * dy0 > 0 else "/"
        if dx1 != 0 and dy1 != 0:
            return "─" if dx0 != 0 else "│"
        if dx0 == dx1 and dy0 == dy1:
            return "─" if dx0 != 0 else "│"
        dirs = {(-dx0, -dy0), (dx1, dy1)}
        if dirs == {(1, 0), (0, 1)}:
            return "┌"
        if dirs == {(-1, 0), (0, 1)}:
            return "┐"
        if dirs == {(1, 0), (0, -1)}:
            return "└"
        if dirs == {(-1, 0), (0, -1)}:
            return "┘"
        return "─" if dx1 != 0 else "│"

    out: list[str] = []
    for i in range(n):
        if i == 0:
            if n == 1:
                out.append("─")
                continue
            dx1 = pts[1][0] - pts[0][0]
            dy1 = pts[1][1] - pts[0][1]
            if src_pin is not None:
                dx0 = pts[0][0] - src_pin[0]
                dy0 = pts[0][1] - src_pin[1]
                out.append(_step_glyph(dx0, dy0, dx1, dy1))
            elif dx1 != 0 and dy1 != 0:
                out.append("\\" if dx1 * dy1 > 0 else "/")
            else:
                out.append("─" if dx1 != 0 else "│")
        elif i == n - 1:
            dx0 = pts[-1][0] - pts[-2][0]
            dy0 = pts[-1][1] - pts[-2][1]
            if dst_pin is not None:
                dx1 = dst_pin[0] - pts[-1][0]
                dy1 = dst_pin[1] - pts[-1][1]
                out.append(_step_glyph(dx0, dy0, dx1, dy1))
            elif dx0 != 0 and dy0 != 0:
                out.append("\\" if dx0 * dy0 > 0 else "/")
            else:
                out.append("─" if dx0 != 0 else "│")
        else:
            dx0 = pts[i][0] - pts[i - 1][0]
            dy0 = pts[i][1] - pts[i - 1][1]
            dx1 = pts[i + 1][0] - pts[i][0]
            dy1 = pts[i + 1][1] - pts[i][1]
            out.append(_step_glyph(dx0, dy0, dx1, dy1))
    return out


def _add_box_cells(
    cells: list[tuple[int, int, str, str, int]],
    chip: _Chip,
    pin_map: dict[tuple[int, int], str],
) -> None:
    """Emit crisp box-drawn IC package cells with pin stubs and subtle die core."""
    tl, tr, bl, br, hz, vt = ("╔", "╗", "╚", "╝", "═", "║") if chip.double else ("┌", "┐", "└", "┘", "─", "│")
    x0, y0 = chip.x, chip.y
    x1, y1 = x0 + chip.w - 1, y0 + chip.h - 1

    cells.append((x0, y0, tl, "ic_frame", 0))
    cells.append((x1, y0, tr, "ic_frame", 0))
    cells.append((x0, y1, bl, "ic_frame", 0))
    cells.append((x1, y1, br, "ic_frame", 0))

    for cx in range(x0 + 1, x1):
        top_g = pin_map.get((cx, y0), hz)
        bot_g = pin_map.get((cx, y1), hz)
        cells.append((cx, y0, top_g, "ic_pin" if (cx, y0) in pin_map else "ic_frame", 0))
        cells.append((cx, y1, bot_g, "ic_pin" if (cx, y1) in pin_map else "ic_frame", 0))

    for cy in range(y0 + 1, y1):
        left_g = pin_map.get((x0, cy), vt)
        right_g = pin_map.get((x1, cy), vt)
        cells.append((x0, cy, left_g, "ic_pin" if (x0, cy) in pin_map else "ic_frame", 0))
        cells.append((x1, cy, right_g, "ic_pin" if (x1, cy) in pin_map else "ic_frame", 0))

    # Subtle silicon die / heatsink matrix inside IC, keeping label & status rows clean.
    mid_y = y0 + chip.h // 2
    for cy in range(y0 + 2, y1):
        if cy == mid_y or (chip.double and cy == mid_y + 1):
            continue
        for cx in range(x0 + 2, x1 - 1):
            if (cx + cy) % 2 == 0:
                cells.append((cx, cy, "░", "ic_dim", 2))
            elif chip.double and (x0 + 3 <= cx <= x1 - 3):
                cells.append((cx, cy, "▒", "ic_dim", 2))


def _build_layout(cols: int, rows: int) -> _BoardLayout:
    """Compute and cache the complete PCB geometry, chips, pins, traces, and static cells."""
    compact = cols < 58 or rows < 20
    static_cells: list[tuple[int, int, str, str, int]] = []
    traces: list[_Trace] = []
    pins: list[tuple[int, int, str, str]] = []

    if compact:
        cw = max(7, min(11, (cols - 10) // 3))
        ch = max(4, min(6, rows - 6))
        cy = max(2, (rows - ch) // 2)
        clk = _Chip("CLK", 2, cy, cw, ch, False, "OSC")
        cpu = _Chip("CPU", max(cw + 5, (cols - cw) // 2), cy, cw + 2, ch, True, "CORE")
        mem = _Chip("MEM", max(cpu.x + cpu.w + 4, cols - cw - 3), cy, cw, ch, False, "RAM")
        chips = {"CLK": clk, "CPU": cpu, "MEM": mem}
        mid_y = cy + ch // 2
        p1 = (clk.x + clk.w - 1, mid_y)
        p2 = (cpu.x, mid_y)
        p3 = (cpu.x + cpu.w - 1, mid_y)
        p4 = (mem.x, mid_y)
        pins.extend([
            (p1[0], p1[1], "├", "CLK"),
            (p2[0], p2[1], "╢", "CPU"),
            (p3[0], p3[1], "╟", "CPU"),
            (p4[0], p4[1], "┤", "MEM"),
        ])
        for src, dst, sp, dp, kind, ph in (
            ("CLK", "CPU", p1, p2, "clk", 0.15),
            ("CPU", "MEM", p3, p4, "data", 0.45),
        ):
            pts = _route_ortho([(sp[0] + 1, sp[1]), (dp[0] - 1, dp[1])])
            if pts:
                gl = _glyphs_for_path(pts)
                traces.append(
                    _Trace(
                        tuple(pts), tuple(gl), frozenset(),
                        src, dst, sp, dp, kind, 18.0, 1.1, ph, 4.5,
                    )
                )
        pin_map = {(px, py): pg for px, py, pg, _ in pins}
        for chip in chips.values():
            _add_box_cells(static_cells, chip, pin_map)
        return _BoardLayout(cols, rows, chips, tuple(pins), tuple(traces), tuple(static_cells), True)

    wide = cols >= 95 and rows >= 29
    lx = 5 if wide else 4
    rx_end = cols - 1 - lx

    clk_w, clk_h = (16, 7) if wide else (13, 5)
    io_w, io_h = (18, 8) if wide else (14, 5)
    alu_w, alu_h = (19, 8) if wide else (15, 6)
    mem_w, mem_h = (19, 9) if wide else (15, 6)
    cpu_w, cpu_h = (23, 11) if wide else (17, 7)

    top_y = 4 if wide else 3
    bot_end = rows - (5 if wide else 4)

    clk_y = top_y
    alu_y = top_y
    io_y = bot_end - io_h + 1
    mem_y = bot_end - mem_h + 1
    cpu_x = (cols - cpu_w) // 2
    cpu_y = max(top_y + 2, (rows - cpu_h) // 2)

    chips = {
        "CLK": _Chip("CLK", lx, clk_y, clk_w, clk_h, False, "48MHz"),
        "I/O": _Chip("I/O", lx, io_y, io_w, io_h, False, "BUS"),
        "CPU": _Chip("CPU", cpu_x, cpu_y, cpu_w, cpu_h, True, "CORE"),
        "ALU": _Chip("ALU", rx_end - alu_w + 1, alu_y, alu_w, alu_h, False, "FPU"),
        "MEM": _Chip("MEM", rx_end - mem_w + 1, mem_y, mem_w, mem_h, False, "SRAM"),
    }

    clk, io_c, cpu, alu, mem = chips["CLK"], chips["I/O"], chips["CPU"], chips["ALU"], chips["MEM"]
    pin_records: list[tuple[int, int, str, str]] = []

    def add_pin(px: int, py: int, direction: str, ic_name: str) -> tuple[int, int]:
        table = _PIN_GLYPH_DOUBLE if chips[ic_name].double else _PIN_GLYPH_SINGLE
        pin_records.append((px, py, table[direction], ic_name))
        return (px, py)

    def make_trace(
        pts: list[tuple[int, int]],
        via_indices: tuple[int, ...],
        src_ic: str,
        dst_ic: str,
        src_pin: tuple[int, int],
        dst_pin: tuple[int, int],
        kind: str,
        speed: float,
        period: float,
        phase: float,
        trail_len: float,
    ) -> None:
        if not pts:
            return
        gl = _glyphs_for_path(pts, src_pin, dst_pin)
        vias_set: set[tuple[int, int]] = set()
        for idx in via_indices:
            if 0 <= idx < len(pts):
                gl[idx] = "◎"
                vias_set.add(pts[idx])
        traces.append(
            _Trace(
                points=tuple(pts),
                glyphs=tuple(gl),
                vias=frozenset(vias_set),
                src_ic=src_ic,
                dst_ic=dst_ic,
                src_pin=src_pin,
                dst_pin=dst_pin,
                kind=kind,
                speed=speed,
                period=period,
                phase=phase,
                trail_len=trail_len,
            )
        )

    def bundle_diag_left(x_left: int, x_right: int, dy_abs: int, lane: int, n_lanes: int, rising: bool) -> int:
        """Compute non-overlapping world diag_left_x for parallel 45-degree chamfered bundles."""
        center_x = (x_left + x_right) // 2 - dy_abs // 2
        if rising:
            # Top lane (0) bends earlier (left), bottom lane bends later (right), 2-cell step -> 3-col clearance.
            return center_x - (n_lanes - 1) + lane * 2
        # Top lane (0) bends later (right), bottom lane bends earlier (left).
        return center_x + (n_lanes - 1) - lane * 2

    # 1. CLK -> CPU (2-lane chamfered clock distribution, falling \)
    left_x0 = clk.x + clk.w
    left_x1 = cpu.x - 1
    clk_cpu_dy = (cpu.y + 2) - (clk.y + clk.h - 3)
    for lane in range(2):
        sy = clk.y + clk.h - 3 + lane
        dy = cpu.y + 2 + lane
        sp = add_pin(clk.x + clk.w - 1, sy, "right", "CLK")
        dp = add_pin(cpu.x, dy, "left", "CPU")
        dlx = bundle_diag_left(left_x0, left_x1, abs(clk_cpu_dy), lane, 2, rising=False)
        pts = _route_chamfer_h(sp[0] + 1, sy, dp[0] - 1, dy, dlx)
        vias = (len(pts) // 2,) if lane == 0 else ()
        make_trace(pts, vias, "CLK", "CPU", sp, dp, "clk", 28.0, 0.90, 0.15 + lane * 0.45, 6.0)

    # 2. CLK -> ALU (top-corridor clock rail)
    clk_top_x = clk.x + clk.w // 2
    alu_top_x = alu.x + alu.w // 2
    top_rail_y = max(2, clk.y - (2 if wide else 1))
    sp = add_pin(clk_top_x, clk.y, "up", "CLK")
    dp = add_pin(alu_top_x, alu.y, "up", "ALU")
    pts = _route_ortho([(clk_top_x, clk.y - 1), (clk_top_x, top_rail_y), (alu_top_x, top_rail_y), (alu_top_x, alu.y - 1)])
    via_mid = len(pts) // 2
    make_trace(pts, (via_mid - 7, via_mid + 7), "CLK", "ALU", sp, dp, "clk", 36.0, 0.90, 0.28, 7.5)

    # 3. CLK -> I/O (left vertical clock drop)
    clk_io_x = clk.x + clk.w // 2
    sp = add_pin(clk_io_x, clk.y + clk.h - 1, "down", "CLK")
    dp = add_pin(clk_io_x, io_c.y, "up", "I/O")
    pts = _route_ortho([(clk_io_x, clk.y + clk.h), (clk_io_x, io_c.y - 1)])
    make_trace(pts, (len(pts) // 2,), "CLK", "I/O", sp, dp, "clk", 22.0, 0.90, 0.55, 5.0)

    # 4. CPU <-> ALU (upper-right 2 or 3 lane execute bus, rising /)
    right_x0 = cpu.x + cpu.w
    right_x1 = alu.x - 1
    alu_lanes = 3 if wide else 2
    alu_base_cy = cpu.y + 2
    alu_base_ay = alu.y + alu.h - 1 - alu_lanes
    alu_dy_abs = abs(alu_base_ay - alu_base_cy)
    for lane in range(alu_lanes):
        cy = alu_base_cy + lane
        ay = alu_base_ay + lane
        dlx = bundle_diag_left(right_x0, right_x1, alu_dy_abs, lane, alu_lanes, rising=True)
        if lane % 2 == 0:
            sp = add_pin(cpu.x + cpu.w - 1, cy, "right", "CPU")
            dp = add_pin(alu.x, ay, "left", "ALU")
            pts = _route_chamfer_h(sp[0] + 1, cy, dp[0] - 1, ay, dlx)
            make_trace(pts, (2,) if lane == 0 else (), "CPU", "ALU", sp, dp, "alu", 30.0, 1.15, 0.25 + lane * 0.35, 6.5)
        else:
            sp = add_pin(alu.x, ay, "left", "ALU")
            dp = add_pin(cpu.x + cpu.w - 1, cy, "right", "CPU")
            pts = _route_chamfer_h(sp[0] - 1, ay, dp[0] + 1, cy, dlx)
            make_trace(pts, (len(pts) - 3,), "ALU", "CPU", sp, dp, "data", 28.0, 1.25, 0.65, 6.0)

    # 5. CPU <-> MEM (lower-right 2 or 3 lane address/data bus, falling \)
    mem_lanes = 3 if wide else 2
    mem_base_cy = cpu.y + cpu.h - 1 - mem_lanes
    mem_base_my = mem.y + 2
    mem_dy_abs = abs(mem_base_my - mem_base_cy)
    for lane in range(mem_lanes):
        cy = mem_base_cy + lane
        my = mem_base_my + lane
        dlx = bundle_diag_left(right_x0, right_x1, mem_dy_abs, lane, mem_lanes, rising=False)
        if lane != 1:
            sp = add_pin(cpu.x + cpu.w - 1, cy, "right", "CPU")
            dp = add_pin(mem.x, my, "left", "MEM")
            pts = _route_chamfer_h(sp[0] + 1, cy, dp[0] - 1, my, dlx)
            make_trace(pts, (len(pts) // 2,) if lane == 0 else (), "CPU", "MEM", sp, dp, "addr", 29.0, 1.20, 0.10 + lane * 0.40, 6.5)
        else:
            sp = add_pin(mem.x, my, "left", "MEM")
            dp = add_pin(cpu.x + cpu.w - 1, cy, "right", "CPU")
            pts = _route_chamfer_h(sp[0] - 1, my, dp[0] + 1, cy, dlx)
            make_trace(pts, (), "MEM", "CPU", sp, dp, "data", 27.0, 1.20, 0.72, 6.5)

    # 6. ALU <-> MEM (right vertical writeback bus)
    wb_lanes = 2
    for lane in range(wb_lanes):
        vx = alu.x + 5 + lane * 5
        sp = add_pin(vx, alu.y + alu.h - 1, "down", "ALU")
        dp = add_pin(vx, mem.y, "up", "MEM")
        pts = _route_ortho([(vx, alu.y + alu.h), (vx, mem.y - 1)])
        make_trace(pts, (len(pts) // 2,), "ALU", "MEM", sp, dp, "alu" if lane == 0 else "data", 22.0, 1.35, 0.40 + lane * 0.50, 5.0)

    # 7. CPU <-> I/O (lower-left 2 or 3 lane system bus, rising from I/O to CPU /)
    io_lanes = 3 if wide else 2
    io_base_cy = cpu.y + cpu.h - 1 - io_lanes
    io_base_iy = io_c.y + 2
    io_dy_abs = abs(io_base_iy - io_base_cy)
    for lane in range(io_lanes):
        cy = io_base_cy + lane
        iy = io_base_iy + lane
        dlx = bundle_diag_left(left_x0, left_x1, io_dy_abs, lane, io_lanes, rising=True)
        if lane % 2 == 0:
            sp = add_pin(cpu.x, cy, "left", "CPU")
            dp = add_pin(io_c.x + io_c.w - 1, iy, "right", "I/O")
            pts = _route_chamfer_h(sp[0] - 1, cy, dp[0] + 1, iy, dlx)
            make_trace(pts, (2,) if lane == 0 else (), "CPU", "I/O", sp, dp, "io", 27.0, 1.40, 0.35 + lane * 0.45, 6.0)
        else:
            sp = add_pin(io_c.x + io_c.w - 1, iy, "right", "I/O")
            dp = add_pin(cpu.x, cy, "left", "CPU")
            pts = _route_chamfer_h(sp[0] + 1, iy, dp[0] - 1, cy, dlx)
            make_trace(pts, (), "I/O", "CPU", sp, dp, "data", 26.0, 1.40, 0.85, 6.0)

    # 8. I/O <-> MEM (bottom-corridor nested concentric DMA bus, zero crossing)
    dma_lanes = 2 if wide else 1
    base_by = max(io_c.y + io_c.h, mem.y + mem.h)
    for lane in range(dma_lanes):
        # Inner lane (0) is shallower (by=base_by) and uses inner pins; outer lane (1) wraps outside.
        ix = io_c.x + io_c.w - 5 - lane * 4
        mx = mem.x + 4 + lane * 4
        by = base_by + lane
        if by >= rows - 2:
            continue
        if lane == 0:
            sp = add_pin(ix, io_c.y + io_c.h - 1, "down", "I/O")
            dp = add_pin(mx, mem.y + mem.h - 1, "down", "MEM")
            pts = _route_ortho([(ix, io_c.y + io_c.h), (ix, by), (mx, by), (mx, mem.y + mem.h)])
            make_trace(pts, (len(pts) // 3, (len(pts) * 2) // 3), "I/O", "MEM", sp, dp, "io", 35.0, 1.55, 0.50, 7.5)
        else:
            sp = add_pin(mx, mem.y + mem.h - 1, "down", "MEM")
            dp = add_pin(ix, io_c.y + io_c.h - 1, "down", "I/O")
            pts = _route_ortho([(mx, mem.y + mem.h), (mx, by), (ix, by), (ix, io_c.y + io_c.h)])
            make_trace(pts, (len(pts) // 2,), "MEM", "I/O", sp, dp, "data", 34.0, 1.55, 1.05, 7.5)

    # Subtle PCB mounting holes, corner brackets & silkscreen header on outer rows (0 and rows-1).
    for cx, cy, corner in (
        (1, 0, "┌"),
        (cols - 2, 0, "┐"),
        (1, rows - 1, "└"),
        (cols - 2, rows - 1, "┘"),
    ):
        static_cells.append((cx, cy, corner, "board_dim", 2))
    for cx, cy in ((3, 0), (cols - 4, 0), (3, rows - 1), (cols - 4, rows - 1)):
        static_cells.append((cx, cy, "◎", "board_via", 0))

    title_bar = " PCB-REV4 · SYNC LOGIC BUS " if wide else " PCB-REV4 · LOGIC BUS "
    for idx, ch in enumerate(title_bar):
        tx = 6 + idx
        if tx < cols - 6:
            static_cells.append((tx, 0, ch, "board_dim", 2))

    # Sparse decorative ground-plane test points in open substrate margins.
    fiducials = (
        (cols // 2, 2 if wide else 1),
        (cols // 2 - 14, rows - 2),
        (cols // 2 + 14, rows - 2),
        (lx + 1, cpu.y + cpu.h // 2),
        (rx_end - 1, cpu.y + cpu.h // 2),
    )
    occupied: set[tuple[int, int]] = set()
    for tr in traces:
        occupied.update(tr.points)
    for chip in chips.values():
        for py in range(chip.y, chip.y + chip.h):
            for px in range(chip.x, chip.x + chip.w):
                occupied.add((px, py))

    for fx, fy in fiducials:
        if 4 <= fx < cols - 4 and 1 <= fy < rows - 1 and (fx, fy) not in occupied:
            static_cells.append((fx, fy, "○", "board_dim", 2))

    # Emit static copper traces (dim resting intensity) and solder vias.
    for tr in traces:
        for (px, py), glyph in zip(tr.points, tr.glyphs):
            if (px, py) in tr.vias:
                static_cells.append((px, py, glyph, "via", 0))
            else:
                static_cells.append((px, py, glyph, "trace_dim", 2))

    # Emit IC packages with pin stubs.
    pin_map = {(px, py): pg for px, py, pg, _ in pin_records}
    for chip in chips.values():
        _add_box_cells(static_cells, chip, pin_map)

    return _BoardLayout(
        cols=cols,
        rows=rows,
        chips=chips,
        pins=tuple(pin_records),
        traces=tuple(traces),
        static_cells=tuple(static_cells),
        compact=False,
    )


def create_renderer(palette: str = PALETTES[0]) -> Callable[[DiffSurface, float, float], None]:
    """Create a cached, OKLab-colored PCB & digital logic bus renderer."""
    spec = _PALETTE_STOPS.get(palette, _PALETTE_STOPS[PALETTES[0]])
    trace_lut = build_oklab_lut(spec["trace"], size=64)
    sig_lut = build_oklab_lut(spec["signal"], size=64)
    clk_lut = build_oklab_lut(spec["clock"], size=64)
    ic_lut = build_oklab_lut(spec["ic"], size=48)

    sig_max = len(sig_lut) - 1
    clk_max = len(clk_lut) - 1

    role_colors = {
        "trace_dim": trace_lut[12],
        "via": trace_lut[42],
        "board_dim": ic_lut[8],
        "board_via": trace_lut[34],
        "ic_frame": ic_lut[26],
        "ic_pin": trace_lut[38],
        "ic_dim": ic_lut[10],
    }

    ic_label_fg = ic_lut[36]
    ic_pulse_fg = sig_lut[-1]
    clk_pulse_fg = clk_lut[-1]
    pin_pulse_fg = sig_lut[-1]
    telemetry_dim = ic_lut[18]
    telemetry_val = trace_lut[48]

    cached_layout: _BoardLayout | None = None

    def _render(surf: DiffSurface, t: float, _dt: float) -> None:
        nonlocal cached_layout
        surf.clear_back(bg=None)
        cols, rows = surf.cols, surf.rows

        if cached_layout is None or cached_layout.cols != cols or cached_layout.rows != rows:
            cached_layout = _build_layout(cols, rows)

        layout = cached_layout
        back = surf.back

        # 1. Stamp cached static PCB board, traces, vias, and IC packages (bg=None).
        for x, y, glyph, role, attrs in layout.static_cells:
            if 0 <= x < cols and 0 <= y < rows:
                back[y][x] = (glyph, role_colors[role], None, attrs)

        # 2. Animate Matrix-inspired signal packets along routed copper traces.
        ic_pulse: dict[str, float] = {name: 0.0 for name in layout.chips}
        ic_kind: dict[str, str] = {}
        pin_pulse: dict[tuple[int, int], tuple[float, str]] = {}
        active_packets = 0

        clk_beat = clamp(1.0 - ((t % 0.45) / 0.22))
        if "CLK" in ic_pulse:
            ic_pulse["CLK"] = max(ic_pulse["CLK"], clk_beat * 0.85)
            ic_kind["CLK"] = "clk"

        tick = int(t * 14.0)

        for tr_idx, tr in enumerate(layout.traces):
            pts = tr.points
            n_pts = len(pts)
            if n_pts == 0:
                continue

            lut = clk_lut if tr.kind == "clk" else sig_lut
            max_i = clk_max if tr.kind == "clk" else sig_max
            head_fg = lut[-1]

            cycle_t = (t + tr.phase) % tr.period
            travel_time = (n_pts + tr.trail_len) / tr.speed
            arrive_t = max(0.0, (n_pts - 1) / tr.speed)

            if 0.0 <= cycle_t < 0.20:
                l_strength = 1.0 - cycle_t / 0.20
                if l_strength > ic_pulse.get(tr.src_ic, 0.0):
                    ic_pulse[tr.src_ic] = l_strength * 0.75
                    ic_kind[tr.src_ic] = tr.kind
                prev_p = pin_pulse.get(tr.src_pin)
                if prev_p is None or l_strength > prev_p[0]:
                    pin_pulse[tr.src_pin] = (l_strength, tr.kind)

            if arrive_t <= cycle_t < arrive_t + 0.30:
                a_strength = 1.0 - (cycle_t - arrive_t) / 0.30
                if a_strength > ic_pulse.get(tr.dst_ic, 0.0):
                    ic_pulse[tr.dst_ic] = a_strength
                    ic_kind[tr.dst_ic] = tr.kind
                prev_p = pin_pulse.get(tr.dst_pin)
                if prev_p is None or a_strength > prev_p[0]:
                    pin_pulse[tr.dst_pin] = (a_strength, tr.kind)

            if cycle_t >= travel_time:
                continue

            active_packets += 1
            head_pos = cycle_t * tr.speed
            i_start = max(0, int(head_pos - tr.trail_len))
            i_end = min(n_pts - 1, int(head_pos))

            for i in range(i_start, i_end + 1):
                px, py = pts[i]
                if not (0 <= px < cols and 0 <= py < rows):
                    continue
                dist = head_pos - i
                if dist < 0.0 or dist > tr.trail_len:
                    continue
                energy = 1.0 - (dist / tr.trail_len)
                is_via = (px, py) in tr.vias

                if dist < 1.15:
                    if is_via:
                        glyph = "●"
                    elif tr.kind == "clk":
                        glyph = _CLK_HEADS[(tick + tr_idx) % len(_CLK_HEADS)]
                    else:
                        h_idx = int(hash2d(px, py, tick + tr_idx * 7) * len(_DATA_HEADS))
                        glyph = _DATA_HEADS[h_idx]
                    back[py][px] = (glyph, head_fg, None, 1)
                elif energy >= 0.40:
                    if is_via:
                        glyph = "●"
                    elif tr.kind == "clk":
                        glyph = "▓" if energy > 0.68 else "▒"
                    else:
                        b_idx = int(hash2d(px, py, (tick // 2) + tr_idx * 13) * len(_DATA_BODY))
                        glyph = _DATA_BODY[b_idx]
                    fg = lut[min(max_i, max(16, int(energy * max_i)))]
                    back[py][px] = (glyph, fg, None, 0)
                elif energy >= 0.10:
                    if is_via:
                        glyph = "◎"
                    elif energy > 0.25:
                        glyph = "░"
                    elif energy > 0.16:
                        glyph = ":"
                    else:
                        glyph = "·"
                    fg = lut[min(max_i, max(6, int(energy * 0.78 * max_i)))]
                    back[py][px] = (glyph, fg, None, 2)

        # 3. Crisp pin arrival / launch pulses.
        for (px, py), (strength, kind) in pin_pulse.items():
            if not (0 <= px < cols and 0 <= py < rows) or strength < 0.15:
                continue
            lut = clk_lut if kind == "clk" else sig_lut
            max_i = clk_max if kind == "clk" else sig_max
            if strength > 0.58:
                back[py][px] = ("✦", lut[-1], None, 1)
            elif strength > 0.30:
                back[py][px] = ("●", lut[int(max_i * 0.85)], None, 1)
            else:
                orig = back[py][px][0]
                back[py][px] = (orig, lut[int(max_i * 0.65)], None, 0)

        # 4. Dynamic IC core displays & status pulses.
        bus_byte = int((math.sin(t * 2.3) * 0.5 + 0.5) * 240 + (tick % 16)) & 0xFF
        op_idx = int(t * 2.2) % len(_ALU_OPS)
        mem_bank = int(t * 3.5) % 8

        for name, chip in layout.chips.items():
            pulse = ic_pulse.get(name, 0.0)
            p_kind = ic_kind.get(name, "data")
            p_fg = clk_pulse_fg if p_kind == "clk" else ic_pulse_fg
            label_attrs = 1 if pulse > 0.45 else 0
            label_fg = p_fg if pulse > 0.45 else ic_label_fg

            lx = chip.x + max(1, (chip.w - len(name)) // 2)
            ly = chip.y + 1
            surf.draw_text(lx, ly, name, fg=label_fg, bg=None, attrs=label_attrs)

            if layout.compact:
                continue

            mid_y = chip.y + chip.h // 2
            if name == "CLK":
                xtal = "✦" if pulse > 0.60 else ("◈" if pulse > 0.25 else "○")
                txt = f"{xtal} 48M" if chip.w >= 12 else f"{xtal}CLK"
                tx = chip.x + max(2, (chip.w - len(txt)) // 2)
                surf.draw_text(tx, mid_y, txt, fg=clk_pulse_fg if pulse > 0.45 else trace_lut[44], bg=None, attrs=1 if pulse > 0.5 else 0)
            elif name == "CPU":
                reg_str = f"PC:{bus_byte:02X}"
                tx = chip.x + max(2, (chip.w - len(reg_str)) // 2)
                surf.draw_text(tx, mid_y, reg_str, fg=p_fg if pulse > 0.40 else ic_label_fg, bg=None, attrs=1 if pulse > 0.40 else 0)
                if chip.h >= 9:
                    core_txt = "█ SYNC" if pulse > 0.55 else "▓ RUN "
                    cx = chip.x + max(2, (chip.w - len(core_txt)) // 2)
                    surf.draw_text(cx, mid_y + 1, core_txt, fg=trace_lut[52] if pulse > 0.4 else trace_lut[34], bg=None, attrs=0 if pulse > 0.4 else 2)
            elif name == "ALU":
                op_str = _ALU_OPS[op_idx]
                tx = chip.x + max(2, (chip.w - len(op_str)) // 2)
                surf.draw_text(tx, mid_y, op_str, fg=pin_pulse_fg if pulse > 0.42 else ic_label_fg, bg=None, attrs=1 if pulse > 0.42 else 0)
            elif name == "MEM":
                bank_w = min(8, chip.w - 4)
                bx = chip.x + (chip.w - bank_w) // 2
                for bi in range(bank_w):
                    hit = (bi == mem_bank % bank_w) and pulse > 0.25
                    ch = "▓" if hit else ("▒" if (bi + mem_bank) % 3 == 0 else "░")
                    cfg = sig_lut[-1] if hit else trace_lut[34 if (bi + mem_bank) % 3 == 0 else 18]
                    cattrs = 1 if hit else 2
                    surf.set_glyph(bx + bi, mid_y, ch, fg=cfg, attrs=cattrs)
            elif name == "I/O":
                tx_on = (tick % 6) < 3 or pulse > 0.5
                rx_on = ((tick + 3) % 6) < 3 or pulse > 0.3
                io_str = f"{'●' if tx_on else '○'}TX {'●' if rx_on else '○'}RX"
                ix = chip.x + max(2, (chip.w - len(io_str)) // 2)
                surf.draw_text(ix, mid_y, io_str, fg=sig_lut[48] if pulse > 0.35 else trace_lut[40], bg=None, attrs=1 if pulse > 0.5 else 0)

        # 5. Compact bottom telemetry readout centered on bottom rail.
        if rows >= 14:
            telem_y = rows - 1
            telem = f"CLK 48MHz · BUS 0x{bus_byte:02X} · ALU {_ALU_OPS[op_idx]} · PKT {active_packets:02d}"
            if len(telem) < cols - 14:
                tx = (cols - len(telem)) // 2
                surf.draw_text(tx, telem_y, telem, fg=telemetry_dim, bg=None, attrs=2)
                bus_pos = telem.find("0x")
                if bus_pos >= 0:
                    surf.draw_text(tx + bus_pos, telem_y, f"0x{bus_byte:02X}", fg=telemetry_val, bg=None, attrs=0)

    return _render


def main() -> None:
    """Run Live PCB Signal & Logic Bus as a standalone terminal animation."""
    run_standalone(create_renderer, TITLE, DESCRIPTION, PALETTES)
