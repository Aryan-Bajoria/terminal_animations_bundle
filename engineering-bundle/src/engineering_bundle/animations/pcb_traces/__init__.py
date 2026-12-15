"""Full-screen Live PCB & Ultra-Detailed Open Internal CPU Core animation.

Combines a full-screen motherboard PCB (corner CLK, I/O, ALU, MEM chips,
SMT decoupling passives, fiducials, silkscreen bus labels, 45-degree chamfered
copper traces, solder vias, differential clock rail, and concentric DMA bus)
with a scaled-up, shell-less open internal CPU core (PC/Prefetch queue,
Decode/Control micro-op matrix, Pipeline/Forwarding unit, Register File with
bit LEDs, V-notched Exec unit with live full-adder carry-ripple arrows & flags,
and concentric Writeback loop) carrying real binary `1`/`0` bit shapes.
"""

from __future__ import annotations

from dataclasses import dataclass
import math
from typing import Callable

from ...engine import (
    DiffSurface,
    build_oklab_lut,
    clamp,
    run_standalone,
)

SLUG = "circuit"
TITLE = "Live CPU Datapath & Logic Bus"
DESCRIPTION = (
    "Full-screen PCB (CLK, I/O, ALU, MEM, SMT passives, chamfered buses) wired into an "
    "ultra-detailed open CPU core (Prefetch, Decode, Reg File, V-notched carry-ripple ALU)."
)
MODALITY = "ANSI Character Art + Shaded Blocks"
PALETTES = ("solder", "amber", "cyber")

_PALETTE_STOPS: dict[str, dict[str, list[tuple[int, int, int]]]] = {
    "solder": {
        "trace": [(18, 66, 40), (32, 138, 82), (96, 232, 152), (232, 255, 240)],
        "bit1": [(72, 62, 18), (196, 168, 42), (250, 236, 112), (255, 252, 224)],
        "bit0": [(18, 56, 44), (36, 112, 86), (86, 182, 144), (168, 228, 202)],
        "clock": [(22, 86, 68), (52, 198, 152), (144, 248, 212), (240, 255, 248)],
        "ic": [(40, 78, 64), (108, 170, 146), (210, 240, 226)],
        "alu": [(44, 96, 78), (92, 206, 158), (248, 232, 128), (255, 252, 232)],
    },
    "amber": {
        "trace": [(74, 34, 10), (164, 82, 20), (242, 164, 48), (255, 238, 192)],
        "bit1": [(98, 32, 14), (222, 92, 32), (255, 202, 78), (255, 248, 224)],
        "bit0": [(64, 34, 14), (126, 72, 28), (192, 128, 56), (232, 186, 124)],
        "clock": [(88, 52, 12), (206, 134, 34), (255, 224, 108), (255, 250, 228)],
        "ic": [(92, 54, 24), (186, 132, 68), (252, 222, 168)],
        "alu": [(108, 46, 14), (218, 118, 34), (255, 206, 84), (255, 250, 228)],
    },
    "cyber": {
        "trace": [(20, 52, 92), (32, 136, 196), (102, 228, 252), (236, 252, 255)],
        "bit1": [(54, 36, 112), (144, 84, 236), (122, 246, 255), (246, 252, 255)],
        "bit0": [(24, 48, 86), (44, 96, 156), (92, 166, 224), (176, 224, 252)],
        "clock": [(24, 78, 104), (48, 188, 206), (152, 248, 255), (242, 254, 255)],
        "ic": [(42, 68, 108), (116, 168, 214), (222, 242, 255)],
        "alu": [(38, 62, 126), (96, 148, 242), (138, 244, 255), (248, 254, 255)],
    },
}

_OP_SYM = {
    "ADD": "+",
    "SUB": "-",
    "XOR": "⊕",
    "AND": "&",
    "OR": "|",
    "SHL": "«",
    "ROL": "↻",
}

_OP_CODE = {
    "ADD": 0b001,
    "SUB": 0b010,
    "XOR": 0b011,
    "AND": 0b100,
    "OR": 0b101,
    "SHL": 0b110,
    "ROL": 0b111,
}

_PROGRAM: tuple[tuple[str, int, int, int], ...] = (
    ("ADD", 2, 0, 1),
    ("XOR", 3, 2, 1),
    ("SHL", 1, 3, 0),
    ("SUB", 0, 2, 3),
    ("AND", 2, 0, 1),
    ("OR", 3, 2, 0),
    ("ADD", 1, 3, 2),
    ("ROL", 0, 1, 3),
    ("XOR", 2, 0, 3),
    ("ADD", 3, 1, 2),
    ("SUB", 1, 3, 0),
    ("AND", 0, 1, 2),
    ("OR", 2, 0, 3),
    ("SHL", 3, 2, 1),
    ("ADD", 0, 3, 1),
    ("XOR", 1, 0, 2),
)

_PIN_GLYPH = {"up": "┴", "down": "┬", "left": "┤", "right": "├"}


@dataclass(frozen=True)
class _StepState:
    pc: int
    op: str
    rd: int
    rs1: int
    rs2: int
    val_a: int
    val_b: int
    result: int
    carry: int
    carry_bits: tuple[int, int, int, int]  # carry-out per bit slice (b3..b0)
    zero: int
    neg: int
    ovf: int
    inst_word: int
    regs_before: tuple[int, int, int, int]
    regs_after: tuple[int, int, int, int]
    mem_before: tuple[int, int, int, int]
    mem_after: tuple[int, int, int, int]


def _build_trace_program() -> tuple[_StepState, ...]:
    regs = [0b1011, 0b0110, 0b1101, 0b0011]
    mem = [0b1011, 0b0110, 0b1101, 0b0011]
    steps: list[_StepState] = []
    for i in range(32):
        op, rd, rs1, rs2 = _PROGRAM[i % len(_PROGRAM)]
        a = regs[rs1] & 0xF
        b = regs[rs2] & 0xF
        carry = 0
        ovf = 0
        c_out = [0, 0, 0, 0]  # [b3, b2, b1, b0]
        if op == "ADD":
            c = 0
            for bit in range(4):
                ab = (a >> bit) & 1
                bb = (b >> bit) & 1
                c = 1 if (ab + bb + c) >= 2 else 0
                c_out[3 - bit] = c
            raw = a + b
            res = raw & 0xF
            carry = 1 if raw > 0xF else 0
            ovf = 1 if ((~(a ^ b) & (a ^ res)) & 0x8) else 0
        elif op == "SUB":
            raw = a - b
            res = raw & 0xF
            carry = 1 if a >= b else 0
            ovf = 1 if (((a ^ b) & (a ^ res)) & 0x8) else 0
            for bit in range(4):
                c_out[3 - bit] = 1 if ((a >> bit) & 1) < ((b >> bit) & 1) else 0
        elif op == "XOR":
            res = (a ^ b) & 0xF
        elif op == "AND":
            res = (a & b) & 0xF
        elif op == "OR":
            res = (a | b) & 0xF
        elif op == "SHL":
            carry = (a >> 3) & 1
            res = ((a << 1) | (b & 1)) & 0xF
            c_out = [carry, (a >> 2) & 1, (a >> 1) & 1, a & 1]
        else:
            carry = (a >> 3) & 1
            res = (((a << 1) | carry) & 0xF)
            c_out = [carry, (a >> 2) & 1, (a >> 1) & 1, a & 1]

        if res == 0 and op not in ("SUB", "AND"):
            res = ((a ^ 0b0101) + 1) & 0xF

        zero = 1 if res == 0 else 0
        neg = (res >> 3) & 1
        inst_word = ((_OP_CODE[op] & 0x7) << 5) | ((rd & 0x3) << 3) | ((rs1 & 0x3) << 1) | (rs2 & 1)

        rb = (regs[0], regs[1], regs[2], regs[3])
        mb = (mem[0], mem[1], mem[2], mem[3])
        regs[rd] = res
        mem[rd] = res
        ra = (regs[0], regs[1], regs[2], regs[3])
        ma = (mem[0], mem[1], mem[2], mem[3])

        steps.append(
            _StepState(
                pc=(i * 4) & 0xFF,
                op=op,
                rd=rd,
                rs1=rs1,
                rs2=rs2,
                val_a=a,
                val_b=b,
                result=res,
                carry=carry,
                carry_bits=(c_out[0], c_out[1], c_out[2], c_out[3]),
                zero=zero,
                neg=neg,
                ovf=ovf,
                inst_word=inst_word,
                regs_before=rb,
                regs_after=ra,
                mem_before=mb,
                mem_after=ma,
            )
        )
    return tuple(steps)


_EXEC_TRACE = _build_trace_program()


@dataclass(frozen=True)
class _Box:
    name: str
    x: int
    y: int
    w: int
    h: int
    role: str  # "periph" | "core"


@dataclass(frozen=True)
class _BitTrace:
    points: tuple[tuple[int, int], ...]
    glyphs: tuple[str, ...]
    vias: frozenset[tuple[int, int]]
    src: str
    dst: str
    src_pin: tuple[int, int] | None
    dst_pin: tuple[int, int] | None
    stage: str
    bit_idx: int
    speed: float
    period: float
    phase: float
    trail_len: float


@dataclass(frozen=True)
class _FullLayout:
    cols: int
    rows: int
    mode: str  # "wide" | "std" | "compact"
    boxes: dict[str, _Box]
    alu_x: int
    alu_y: int
    alu_w: int
    alu_h: int
    alu_notch_y: int
    traces: tuple[_BitTrace, ...]
    static_cells: tuple[tuple[int, int, str, str, int], ...]


def _append_seg(pts: list[tuple[int, int]], x0: int, y0: int, x1: int, y1: int) -> None:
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


def _route_chamfer_h(x0: int, y0: int, x1: int, y1: int, diag_left_x: int) -> list[tuple[int, int]]:
    if x0 > x1:
        rev = _route_chamfer_h(x1, y1, x0, y0, diag_left_x)
        rev.reverse()
        return rev
    pts: list[tuple[int, int]] = []
    ady = abs(y1 - y0)
    if ady == 0:
        _append_seg(pts, x0, y0, x1, y1)
        return pts
    if x1 - x0 <= ady + 1:
        mid_x = (x0 + x1) // 2
        _append_seg(pts, x0, y0, mid_x, y0)
        _append_seg(pts, mid_x, y0, mid_x, y1)
        _append_seg(pts, mid_x, y1, x1, y1)
        return pts
    dlx = max(x0, min(diag_left_x, x1 - ady - 1))
    drx = dlx + ady
    _append_seg(pts, x0, y0, dlx, y0)
    _append_seg(pts, dlx, y0, drx, y1)
    _append_seg(pts, drx, y1, x1, y1)
    return pts


def _route_ortho(waypoints: list[tuple[int, int]]) -> list[tuple[int, int]]:
    pts: list[tuple[int, int]] = []
    for i in range(len(waypoints) - 1):
        _append_seg(pts, waypoints[i][0], waypoints[i][1], waypoints[i + 1][0], waypoints[i + 1][1])
    return pts


def _glyphs_for_path(
    pts: list[tuple[int, int]],
    src_pin: tuple[int, int] | None = None,
    dst_pin: tuple[int, int] | None = None,
    single_glyph: str = "─",
) -> list[str]:
    n = len(pts)
    if n == 0:
        return []
    if n == 1:
        return [single_glyph]
    if pts[0][0] > pts[-1][0]:
        rev = _glyphs_for_path(list(reversed(pts)), dst_pin, src_pin, single_glyph)
        rev.reverse()
        return rev

    def _step(dx0: int, dy0: int, dx1: int, dy1: int) -> str:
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
            dx1, dy1 = pts[1][0] - pts[0][0], pts[1][1] - pts[0][1]
            if src_pin is not None:
                out.append(_step(pts[0][0] - src_pin[0], pts[0][1] - src_pin[1], dx1, dy1))
            elif dx1 != 0 and dy1 != 0:
                out.append("\\" if dx1 * dy1 > 0 else "/")
            else:
                out.append("─" if dx1 != 0 else "│")
        elif i == n - 1:
            dx0, dy0 = pts[-1][0] - pts[-2][0], pts[-1][1] - pts[-2][1]
            if dst_pin is not None:
                out.append(_step(dx0, dy0, dst_pin[0] - pts[-1][0], dst_pin[1] - pts[-1][1]))
            elif dx0 != 0 and dy0 != 0:
                out.append("\\" if dx0 * dy0 > 0 else "/")
            else:
                out.append("─" if dx0 != 0 else "│")
        else:
            out.append(_step(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1], pts[i + 1][0] - pts[i][0], pts[i + 1][1] - pts[i][1]))
    return out


def _add_box_frame(
    cells: list[tuple[int, int, str, str, int]],
    box: _Box,
    pin_map: dict[tuple[int, int], str],
) -> None:
    x0, y0 = box.x, box.y
    x1, y1 = x0 + box.w - 1, y0 + box.h - 1
    frame_role = "ic_frame" if box.role == "periph" else "core_frame"
    label_role = "ic_label" if box.role == "periph" else "core_label"

    cells.append((x0, y0, "┌", frame_role, 0))
    cells.append((x1, y0, "┐", frame_role, 0))
    cells.append((x0, y1, "└", frame_role, 0))
    cells.append((x1, y1, "┘", frame_role, 0))

    label = f" {box.name} "
    if len(label) > box.w - 2:
        label = box.name[: max(1, box.w - 2)]
    lx = x0 + max(1, (box.w - len(label)) // 2)

    for cx in range(x0 + 1, x1):
        if (cx, y0) in pin_map:
            cells.append((cx, y0, pin_map[(cx, y0)], "ic_pin", 0))
        elif lx <= cx < lx + len(label):
            cells.append((cx, y0, label[cx - lx], label_role, 1))
        else:
            cells.append((cx, y0, "─", frame_role, 0))
        bot_g = pin_map.get((cx, y1), "─")
        cells.append((cx, y1, bot_g, "ic_pin" if (cx, y1) in pin_map else frame_role, 0))

    for cy in range(y0 + 1, y1):
        lg = pin_map.get((x0, cy), "│")
        rg = pin_map.get((x1, cy), "│")
        cells.append((x0, cy, lg, "ic_pin" if (x0, cy) in pin_map else frame_role, 0))
        cells.append((x1, cy, rg, "ic_pin" if (x1, cy) in pin_map else frame_role, 0))


def _add_exec_wedge(
    cells: list[tuple[int, int, str, str, int]],
    ax: int,
    ay: int,
    aw: int,
    ah: int,
) -> int:
    """Emit the iconic V-notched internal CPU EXEC/ALU wedge (single-stroke bevels)."""
    mid_y = ay + ah // 2
    x1 = ax + aw - 1
    y1 = ay + ah - 1
    taper = max(2, ah // 4)
    notch_d = max(2, min(3, aw // 6))
    flat_top_end = x1 - taper

    cells.append((ax, ay, "┌", "alu_frame", 1))
    for cx in range(ax + 1, flat_top_end + 1):
        cells.append((cx, ay, "─", "alu_frame", 1))
    for step in range(1, taper):
        cells.append((flat_top_end + step, ay + step, "╲", "alu_frame", 1))
    cells.append((x1, ay + taper, "┐", "alu_frame", 1))

    cells.append((ax, y1, "└", "alu_frame", 1))
    for cx in range(ax + 1, flat_top_end + 1):
        cells.append((cx, y1, "─", "alu_frame", 1))
    for step in range(1, taper):
        cells.append((flat_top_end + step, y1 - step, "╱", "alu_frame", 1))
    cells.append((x1, y1 - taper, "┘", "alu_frame", 1))

    for cy in range(ay + taper + 1, y1 - taper):
        cells.append((x1, cy, "│", "alu_frame", 1))

    notch_top = mid_y - 2 if ah >= 11 else mid_y - 1
    notch_bot = mid_y + 2 if ah >= 11 else mid_y + 1
    for cy in range(ay + 1, notch_top):
        cells.append((ax, cy, "│", "alu_frame", 1))
    for cy in range(notch_bot + 1, y1):
        cells.append((ax, cy, "│", "alu_frame", 1))

    if ah >= 11:
        cells.append((ax, notch_top, "└", "alu_frame", 1))
        cells.append((ax + 1, notch_top, "╲", "alu_frame", 1))
        cells.append((ax + 2, mid_y - 1, "╲", "alu_frame", 1))
        cells.append((ax + min(notch_d, 3), mid_y, ">", "alu_frame", 1))
        cells.append((ax + 2, mid_y + 1, "╱", "alu_frame", 1))
        cells.append((ax + 1, notch_bot, "╱", "alu_frame", 1))
        cells.append((ax, notch_bot, "┌", "alu_frame", 1))
    else:
        cells.append((ax, notch_top, "╲", "alu_frame", 1))
        cells.append((ax + 1, mid_y, ">", "alu_frame", 1))
        cells.append((ax, notch_bot, "╱", "alu_frame", 1))

    # Subtle ALU silicon label on top bevel
    alu_tag = " EXEC·ALU "
    tx = ax + 3
    for i, ch in enumerate(alu_tag):
        if tx + i < flat_top_end:
            cells.append((tx + i, ay, ch, "core_label", 1))

    for cy in (ay + 1, y1 - 1):
        for cx in range(ax + 2, flat_top_end):
            if (cx + cy) % 2 == 0:
                cells.append((cx, cy, "░", "alu_dim", 2))

    return mid_y


def _add_silkscreen_text(
    cells: list[tuple[int, int, str, str, int]],
    occupied: set[tuple[int, int]],
    x: int,
    y: int,
    text: str,
    cols: int,
    rows: int,
    role: str = "board_dim",
) -> None:
    if not (1 <= y < rows - 1):
        return
    for i, ch in enumerate(text):
        px = x + i
        if 2 <= px < cols - 2 and (px, y) not in occupied:
            cells.append((px, y, ch, role, 2))


def _build_layout(cols: int, rows: int) -> _FullLayout:
    static_cells: list[tuple[int, int, str, str, int]] = []
    traces: list[_BitTrace] = []
    pin_map: dict[tuple[int, int], str] = {}

    def add_pin(px: int, py: int, direction: str) -> tuple[int, int]:
        pin_map[(px, py)] = _PIN_GLYPH[direction]
        return (px, py)

    def add_trace(
        pts: list[tuple[int, int]],
        vias_frac: tuple[float, ...],
        src: str,
        dst: str,
        src_pin: tuple[int, int] | None,
        dst_pin: tuple[int, int] | None,
        stage: str,
        bit_idx: int,
        speed: float = 26.0,
        period: float = 1.6,
        phase: float = 0.0,
        trail_len: float = 5.5,
        single_glyph: str = "─",
    ) -> None:
        if not pts:
            return
        gl = _glyphs_for_path(pts, src_pin, dst_pin, single_glyph)
        vias: set[tuple[int, int]] = set()
        for frac in vias_frac:
            idx = int(len(pts) * frac)
            if 1 <= idx < len(pts) - 1:
                gl[idx] = "◎"
                vias.add(pts[idx])
        traces.append(
            _BitTrace(
                points=tuple(pts),
                glyphs=tuple(gl),
                vias=frozenset(vias),
                src=src,
                dst=dst,
                src_pin=src_pin,
                dst_pin=dst_pin,
                stage=stage,
                bit_idx=bit_idx,
                speed=speed,
                period=period,
                phase=phase,
                trail_len=trail_len,
            )
        )

    def bundle_diag(x_left: int, x_right: int, dy_abs: int, lane: int, n_lanes: int, rising: bool) -> int:
        center = (x_left + x_right) // 2 - dy_abs // 2
        if rising:
            return center - (n_lanes - 1) + lane * 2
        return center + (n_lanes - 1) - lane * 2

    silkscreen_labels: list[tuple[int, int, str]] = []
    passives: list[tuple[int, int, str]] = []

    if cols >= 96 and rows >= 30:
        mode = "wide"
        lx = 2
        pw = 16 if cols >= 108 else 15
        rx = cols - 2 - pw

        clk = _Box("CLK", lx, 4, pw, 9, "periph")
        io_b = _Box("I/O", lx, rows - 13, pw, 9, "periph")
        alu_ext = _Box("ALU", rx, 4, pw, 9, "periph")
        mem_ext = _Box("MEM", rx, rows - 13, pw, 9, "periph")

        center_l = lx + pw + 6
        center_r = rx - 6
        core_w = center_r - center_l + 1
        cx0 = center_l + max(0, (core_w - 60) // 2)
        cy0 = max(5, (rows - 23) // 2)

        pc_b = _Box("PC / FETCH", cx0, cy0, 17, 6, "core")
        dec_b = _Box("DECODE / CTRL", cx0 + 21, cy0, 22, 6, "core")
        pipe_b = _Box("PIPELINE", cx0 + 47, cy0, 13, 6, "core")
        reg_b = _Box("REG FILE", cx0, cy0 + 8, 21, 13, "core")
        alu_x, alu_y, alu_w, alu_h = cx0 + 30, cy0 + 8, 22, 13

        boxes = {
            "CLK": clk,
            "I/O": io_b,
            "ALU": alu_ext,
            "MEM": mem_ext,
            "PC": pc_b,
            "DECODE": dec_b,
            "PIPE": pipe_b,
            "REG": reg_b,
        }

        # --- Outer PCB Peripheral Buses ---
        clk_tx = clk.x + 2
        alu_tx = alu_ext.x + alu_ext.w - 3
        sp = add_pin(clk_tx, clk.y, "up")
        dp = add_pin(alu_tx, alu_ext.y, "up")
        pts = _route_ortho([(clk_tx, clk.y - 1), (clk_tx, 2), (alu_tx, 2), (alu_tx, alu_ext.y - 1)])
        add_trace(pts, (0.28, 0.50, 0.72), "CLK", "ALU", sp, dp, "clk", 0, 38.0, 1.0, 0.15, 8.0)

        clk_drop_x = clk.x + 2
        sp = add_pin(clk_drop_x, clk.y + clk.h - 1, "down")
        dp = add_pin(clk_drop_x, io_b.y, "up")
        pts = _route_ortho([(clk_drop_x, clk.y + clk.h), (clk_drop_x, io_b.y - 1)])
        add_trace(pts, (0.5,), "CLK", "I/O", sp, dp, "clk", 1, 24.0, 1.0, 0.45, 5.5, "│")

        for lane, vx in enumerate((alu_ext.x + 2, alu_ext.x + alu_ext.w - 3)):
            sp = add_pin(vx, alu_ext.y + alu_ext.h - 1, "down")
            dp = add_pin(vx, mem_ext.y, "up")
            pts = _route_ortho([(vx, alu_ext.y + alu_ext.h), (vx, mem_ext.y - 1)])
            add_trace(pts, (0.5,), "ALU", "MEM", sp, dp, "alu_mem", 3 - lane * 2, 22.0, 1.4, 0.30 + lane * 0.5, 5.0, "│")

        base_by = max(io_b.y + io_b.h, mem_ext.y + mem_ext.h)
        for lane in range(2):
            by = base_by + lane
            if by >= rows - 1:
                continue
            ix = io_b.x + io_b.w - 4 - lane * 4
            mx = mem_ext.x + 3 + lane * 4
            if lane == 0:
                sp = add_pin(ix, io_b.y + io_b.h - 1, "down")
                dp = add_pin(mx, mem_ext.y + mem_ext.h - 1, "down")
                pts = _route_ortho([(ix, io_b.y + io_b.h), (ix, by), (mx, by), (mx, mem_ext.y + mem_ext.h)])
                add_trace(pts, (0.30, 0.70), "I/O", "MEM", sp, dp, "dma", 3, 38.0, 1.8, 0.20, 8.0)
            else:
                sp = add_pin(mx, mem_ext.y + mem_ext.h - 1, "down")
                dp = add_pin(ix, io_b.y + io_b.h - 1, "down")
                pts = _route_ortho([(mx, mem_ext.y + mem_ext.h), (mx, by), (ix, by), (ix, io_b.y + io_b.h)])
                add_trace(pts, (0.50,), "MEM", "I/O", sp, dp, "dma", 1, 36.0, 1.8, 0.95, 8.0)

        # --- Peripheral <-> Open CPU Core Chamfered Buses ---
        for lane in range(2):
            sy = clk.y + 3 + lane
            dy = pc_b.y + 2 + lane
            sp = add_pin(clk.x + clk.w - 1, sy, "right")
            dp = add_pin(pc_b.x, dy, "left")
            dlx = bundle_diag(clk.x + clk.w, pc_b.x - 1, abs(dy - sy), lane, 2, rising=False)
            pts = _route_chamfer_h(sp[0] + 1, sy, dp[0] - 1, dy, dlx)
            add_trace(pts, (0.5,) if lane == 0 else (), "CLK", "PC", sp, dp, "clk", lane, 26.0, 1.0, 0.10 + lane * 0.35, 5.0)

        for lane in range(3):
            iy = io_b.y + 2 + lane
            ry = reg_b.y + reg_b.h - 4 + lane
            dlx = bundle_diag(io_b.x + io_b.w, reg_b.x - 1, abs(ry - iy), lane, 3, rising=True)
            if lane != 1:
                sp = add_pin(io_b.x + io_b.w - 1, iy, "right")
                dp = add_pin(reg_b.x, ry, "left")
                pts = _route_chamfer_h(sp[0] + 1, iy, dp[0] - 1, ry, dlx)
                add_trace(pts, (0.5,) if lane == 0 else (), "I/O", "REG", sp, dp, "io_ext", 3 - lane, 26.0, 1.6, 0.25 + lane * 0.30, 5.0)
            else:
                sp = add_pin(reg_b.x, ry, "left")
                dp = add_pin(io_b.x + io_b.w - 1, iy, "right")
                pts = _route_chamfer_h(sp[0] - 1, ry, dp[0] + 1, iy, dlx)
                add_trace(pts, (), "REG", "I/O", sp, dp, "io_ext", 2, 26.0, 1.6, 0.80, 5.0)

        for lane in range(3):
            sy = alu_y + 3 + lane
            ay = alu_ext.y + 3 + lane
            dlx = bundle_diag(alu_x + alu_w, alu_ext.x - 1, abs(ay - sy), lane, 3, rising=True)
            if lane != 1:
                sp = (alu_x + alu_w - 1, sy)
                dp = add_pin(alu_ext.x, ay, "left")
                pts = _route_chamfer_h(alu_x + alu_w, sy, dp[0] - 1, ay, dlx)
                add_trace(pts, (0.5,) if lane == 0 else (), "EXEC", "ALU", sp, dp, "alu_ext", 3 - lane, 28.0, 1.6, 0.0, 6.0)
            else:
                sp = add_pin(alu_ext.x, ay, "left")
                dp = (alu_x + alu_w - 1, sy)
                pts = _route_chamfer_h(sp[0] - 1, ay, alu_x + alu_w, sy, dlx)
                add_trace(pts, (), "ALU", "EXEC", sp, dp, "alu_ext", 2, 26.0, 1.6, 0.55, 5.5)

        for lane in range(3):
            sy = alu_y + alu_h - 6 + lane
            my = mem_ext.y + 2 + lane
            dlx = bundle_diag(alu_x + alu_w, mem_ext.x - 1, abs(my - sy), lane, 3, rising=False)
            if lane != 1:
                sp = (alu_x + alu_w - 1, sy)
                dp = add_pin(mem_ext.x, my, "left")
                pts = _route_chamfer_h(alu_x + alu_w, sy, dp[0] - 1, my, dlx)
                add_trace(pts, (0.5,) if lane == 2 else (), "EXEC", "MEM", sp, dp, "mem_ext", 3 - lane, 28.0, 1.6, 0.0, 6.0)
            else:
                sp = add_pin(mem_ext.x, my, "left")
                dp = (alu_x + alu_w - 1, sy)
                pts = _route_chamfer_h(sp[0] - 1, my, alu_x + alu_w, sy, dlx)
                add_trace(pts, (), "MEM", "EXEC", sp, dp, "mem_ext", 1, 26.0, 1.6, 0.65, 5.5)

        # --- Internal Open CPU Core Datapath Buses ---
        for bi in range(4):
            ly = pc_b.y + 1 + bi
            sp = add_pin(pc_b.x + pc_b.w - 1, ly, "right")
            dp = add_pin(dec_b.x, ly, "left")
            pts = _route_ortho([(sp[0] + 1, ly), (dp[0] - 1, ly)])
            add_trace(pts, (), "PC", "DECODE", sp, dp, "pc_dec", 3 - bi)

        for bi in range(2):
            ly = dec_b.y + 2 + bi
            sp = add_pin(dec_b.x + dec_b.w - 1, ly, "right")
            dp = add_pin(pipe_b.x, ly, "left")
            pts = _route_ortho([(sp[0] + 1, ly), (dp[0] - 1, ly)])
            add_trace(pts, (), "DECODE", "PIPE", sp, dp, "ctrl", bi)

        for bi, tx in enumerate((reg_b.x + 15, alu_x + 5)):
            sy = dec_b.y + dec_b.h
            dy = (reg_b.y if bi == 0 else alu_y) - 1
            if dec_b.x < tx < dec_b.x + dec_b.w - 1:
                sp = add_pin(tx, dec_b.y + dec_b.h - 1, "down")
                pts = _route_ortho([(tx, sy), (tx, dy)])
            else:
                sx = dec_b.x + 3 if bi == 0 else dec_b.x + dec_b.w - 4
                sp = add_pin(sx, dec_b.y + dec_b.h - 1, "down")
                pts = _route_ortho([(sx, sy), (tx, sy), (tx, dy)])
            add_trace(pts, (), "DECODE", "REG" if bi == 0 else "EXEC", sp, None, "ctrl", bi + 1, single_glyph="│")

        for bi in range(4):
            ly = alu_y + 1 + bi
            sp = add_pin(reg_b.x + reg_b.w - 1, ly, "right")
            pts = _route_ortho([(sp[0] + 1, ly), (alu_x - 1, ly)])
            add_trace(pts, (0.5,) if bi == 0 else (), "REG", "EXEC", sp, None, "op_a", 3 - bi)

        for bi in range(4):
            ly = alu_y + alu_h - 5 + bi
            sp = add_pin(reg_b.x + reg_b.w - 1, ly, "right")
            pts = _route_ortho([(sp[0] + 1, ly), (alu_x - 1, ly)])
            add_trace(pts, (0.5,) if bi == 3 else (), "REG", "EXEC", sp, None, "op_b", 3 - bi)

        for bi in range(2):
            tap_x = alu_x + alu_w - 6 + bi * 3
            bot_y = alu_y + alu_h + 1 + bi
            reg_in_x = reg_b.x + 12 - bi * 4
            if bot_y < base_by - 1:
                dp = add_pin(reg_in_x, reg_b.y + reg_b.h - 1, "down")
                pts = _route_ortho([(tap_x, alu_y + alu_h), (tap_x, bot_y), (reg_in_x, bot_y), (reg_in_x, reg_b.y + reg_b.h)])
                add_trace(pts, (0.4, 0.72), "EXEC", "REG", None, dp, "wb", 3 - bi * 2)

        # Silkscreen bus labels & SMT decoupling passives in open substrate pockets!
        silkscreen_labels.extend([
            (cx0 + 18, 3, "CLK_RAIL 48MHz"),
            (reg_b.x + reg_b.w + 1, alu_y, "OP_A 4b"),
            (reg_b.x + reg_b.w + 1, alu_y + alu_h - 1, "OP_B 4b"),
            (reg_b.x + 15, alu_y + alu_h + 1, "WB[3:0]"),
            (cols // 2 - 4, base_by - 1, "DMA[3:0]"),
            (lx + 6, clk.y + clk.h + 2, "C1 ┤├"),
            (lx + 6, clk.y + clk.h + 4, "R1 ▒▒"),
            (lx + 6, io_b.y - 3, "C2 ┤├"),
            (rx + 4, alu_ext.y + alu_ext.h + 2, "C3 ┤├"),
            (rx + 4, mem_ext.y - 3, "R2 ▒▒"),
        ])
        passives.extend([
            (lx + 1, clk.y + clk.h + 3, "⊕"),
            (rx + pw, alu_ext.y + alu_ext.h + 3, "⊕"),
            (cx0 - 2, cy0 - 1, "┌"),
            (cx0 + 61, cy0 - 1, "┐"),
            (cx0 - 2, alu_y + alu_h, "└"),
            (cx0 + 61, alu_y + alu_h, "┘"),
        ])

    elif cols >= 74 and rows >= 22:
        mode = "std"
        lx = 1
        pw = 11
        rx = cols - 1 - pw

        clk = _Box("CLK", lx, 3, pw, 5, "periph")
        io_b = _Box("I/O", lx, rows - 8, pw, 5, "periph")
        alu_ext = _Box("ALU", rx, 3, pw, 5, "periph")
        mem_ext = _Box("MEM", rx, rows - 8, pw, 5, "periph")

        center_l = lx + pw + 4
        center_r = rx - 4
        core_w = center_r - center_l + 1
        cx0 = center_l + max(0, (core_w - 44) // 2)
        cy0 = 3

        pc_b = _Box("PC", cx0, cy0, 12, 4, "core")
        dec_b = _Box("DECODE", cx0 + 16, cy0, 16, 4, "core")
        reg_b = _Box("REG FILE", cx0, cy0 + 6, 15, 11, "core")
        alu_x, alu_y, alu_w, alu_h = cx0 + 23, cy0 + 6, 17, 11

        boxes = {
            "CLK": clk,
            "I/O": io_b,
            "ALU": alu_ext,
            "MEM": mem_ext,
            "PC": pc_b,
            "DECODE": dec_b,
            "REG": reg_b,
        }

        clk_tx = clk.x + 2
        alu_tx = alu_ext.x + alu_ext.w - 3
        sp = add_pin(clk_tx, clk.y, "up")
        dp = add_pin(alu_tx, alu_ext.y, "up")
        add_trace(_route_ortho([(clk_tx, clk.y - 1), (clk_tx, 1), (alu_tx, 1), (alu_tx, alu_ext.y - 1)]), (0.35, 0.65), "CLK", "ALU", sp, dp, "clk", 0, 32.0, 1.0, 0.15, 6.0)

        sp = add_pin(clk_tx, clk.y + clk.h - 1, "down")
        dp = add_pin(clk_tx, io_b.y, "up")
        add_trace(_route_ortho([(clk_tx, clk.y + clk.h), (clk_tx, io_b.y - 1)]), (0.5,), "CLK", "I/O", sp, dp, "clk", 1, 20.0, 1.0, 0.45, 4.5, "│")

        sp = add_pin(alu_tx, alu_ext.y + alu_ext.h - 1, "down")
        dp = add_pin(alu_tx, mem_ext.y, "up")
        add_trace(_route_ortho([(alu_tx, alu_ext.y + alu_ext.h), (alu_tx, mem_ext.y - 1)]), (0.5,), "ALU", "MEM", sp, dp, "alu_mem", 3, 20.0, 1.4, 0.35, 4.5, "│")

        by = rows - 2
        ix, mx = io_b.x + io_b.w - 3, mem_ext.x + 2
        sp = add_pin(ix, io_b.y + io_b.h - 1, "down")
        dp = add_pin(mx, mem_ext.y + mem_ext.h - 1, "down")
        add_trace(_route_ortho([(ix, io_b.y + io_b.h), (ix, by), (mx, by), (mx, mem_ext.y + mem_ext.h)]), (0.5,), "I/O", "MEM", sp, dp, "dma", 3, 32.0, 1.7, 0.25, 6.0)

        sp = add_pin(clk.x + clk.w - 1, clk.y + 2, "right")
        dp = add_pin(pc_b.x, pc_b.y + 2, "left")
        add_trace(_route_ortho([(sp[0] + 1, sp[1]), (dp[0] - 1, dp[1])]), (), "CLK", "PC", sp, dp, "clk", 0, 22.0, 1.0, 0.1, 4.0)

        for lane in range(2):
            iy = io_b.y + 1 + lane
            ry = reg_b.y + reg_b.h - 3 + lane
            sp = add_pin(io_b.x + io_b.w - 1, iy, "right")
            dp = add_pin(reg_b.x, ry, "left")
            dlx = bundle_diag(io_b.x + io_b.w, reg_b.x - 1, abs(ry - iy), lane, 2, rising=True)
            add_trace(_route_chamfer_h(sp[0] + 1, iy, dp[0] - 1, ry, dlx), (), "I/O", "REG", sp, dp, "io_ext", 3 - lane, 22.0, 1.6, 0.3 + lane * 0.4, 4.5)

        for lane in range(2):
            sy = alu_y + 2 + lane
            ay = alu_ext.y + 2 + lane
            dp = add_pin(alu_ext.x, ay, "left")
            dlx = bundle_diag(alu_x + alu_w, alu_ext.x - 1, abs(ay - sy), lane, 2, rising=True)
            add_trace(_route_chamfer_h(alu_x + alu_w, sy, dp[0] - 1, ay, dlx), (), "EXEC", "ALU", None, dp, "alu_ext", 3 - lane, 24.0, 1.6, 0.0, 4.5)

        for lane in range(2):
            sy = alu_y + alu_h - 4 + lane
            my = mem_ext.y + 1 + lane
            dp = add_pin(mem_ext.x, my, "left")
            dlx = bundle_diag(alu_x + alu_w, mem_ext.x - 1, abs(my - sy), lane, 2, rising=False)
            add_trace(_route_chamfer_h(alu_x + alu_w, sy, dp[0] - 1, my, dlx), (), "EXEC", "MEM", None, dp, "mem_ext", 3 - lane, 24.0, 1.6, 0.0, 4.5)

        for bi in range(2):
            ly = pc_b.y + 1 + bi
            sp = add_pin(pc_b.x + pc_b.w - 1, ly, "right")
            dp = add_pin(dec_b.x, ly, "left")
            add_trace(_route_ortho([(sp[0] + 1, ly), (dp[0] - 1, ly)]), (), "PC", "DECODE", sp, dp, "pc_dec", 3 - bi * 2)

        sp = add_pin(dec_b.x + 8, dec_b.y + dec_b.h - 1, "down")
        add_trace(_route_ortho([(dec_b.x + 8, dec_b.y + dec_b.h), (dec_b.x + 8, alu_y - 1)]), (), "DECODE", "EXEC", sp, None, "ctrl", 2, single_glyph="│")

        for bi in range(3):
            ly = alu_y + 1 + bi
            sp = add_pin(reg_b.x + reg_b.w - 1, ly, "right")
            add_trace(_route_ortho([(sp[0] + 1, ly), (alu_x - 1, ly)]), (), "REG", "EXEC", sp, None, "op_a", 3 - bi)
        for bi in range(3):
            ly = alu_y + alu_h - 4 + bi
            sp = add_pin(reg_b.x + reg_b.w - 1, ly, "right")
            add_trace(_route_ortho([(sp[0] + 1, ly), (alu_x - 1, ly)]), (), "REG", "EXEC", sp, None, "op_b", 3 - bi)

        wb_y = alu_y + alu_h + 1
        if wb_y < by:
            dp = add_pin(reg_b.x + 7, reg_b.y + reg_b.h - 1, "down")
            add_trace(_route_ortho([(alu_x + 8, alu_y + alu_h), (alu_x + 8, wb_y), (reg_b.x + 7, wb_y), (reg_b.x + 7, reg_b.y + reg_b.h)]), (0.5,), "EXEC", "REG", None, dp, "wb", 3)

        silkscreen_labels.extend([
            (lx + 4, clk.y + clk.h + 2, "C1┤├"),
            (rx + 2, alu_ext.y + alu_ext.h + 2, "R1▒▒"),
        ])
    else:
        mode = "compact"
        rw = max(11, min(14, cols // 4))
        rh = max(6, min(8, rows - 6))
        cy = max(2, (rows - rh) // 2)
        reg_b = _Box("REG", 2, cy, rw, rh, "core")
        alu_w = max(11, min(15, cols // 3))
        alu_h = max(7, min(9, rows - 5))
        alu_x = max(reg_b.x + reg_b.w + 4, (cols - alu_w) // 2)
        alu_y = max(2, (rows - alu_h) // 2)
        mem_ext = _Box("MEM", min(cols - rw - 2, alu_x + alu_w + 4), cy, rw, rh, "periph")
        boxes = {"REG": reg_b, "MEM": mem_ext}
        add_trace(_route_ortho([(reg_b.x + reg_b.w, alu_y + 1), (alu_x - 1, alu_y + 1)]), (), "REG", "EXEC", None, None, "op_a", 3)
        add_trace(_route_ortho([(reg_b.x + reg_b.w, alu_y + alu_h - 2), (alu_x - 1, alu_y + alu_h - 2)]), (), "REG", "EXEC", None, None, "op_b", 2)
        add_trace(_route_ortho([(alu_x + alu_w, alu_y + alu_h // 2), (mem_ext.x - 1, alu_y + alu_h // 2)]), (), "EXEC", "MEM", None, None, "mem_ext", 3)

    # Track occupied cells so silkscreen/passives never collide with traces or chips
    occupied: set[tuple[int, int]] = set()
    for tr in traces:
        occupied.update(tr.points)
    for b in boxes.values():
        for py in range(b.y, b.y + b.h):
            for px in range(b.x, b.x + b.w):
                occupied.add((px, py))
    for py in range(alu_y, alu_y + alu_h):
        for px in range(alu_x, alu_x + alu_w):
            occupied.add((px, py))

    # Full-screen PCB mounting brackets, holes, edge-connector pads, and silkscreen
    for cx, cy, corner in ((1, 0, "┌"), (cols - 2, 0, "┐"), (1, rows - 1, "└"), (cols - 2, rows - 1, "┘")):
        static_cells.append((cx, cy, corner, "board_dim", 2))
    for cx, cy in ((3, 0), (cols - 4, 0), (3, rows - 1), (cols - 4, rows - 1)):
        static_cells.append((cx, cy, "◎", "board_via", 0))

    header = " PCB-REV5 · OPEN CPU CORE · 4-BIT PIPELINE " if mode == "wide" else " PCB-REV5 · CPU CORE "
    for idx, ch in enumerate(header):
        tx = 6 + idx
        if tx < cols - 14:
            static_cells.append((tx, 0, ch, "board_dim", 2))
    if mode == "wide" and cols >= 100:
        for idx, ch in enumerate("VDD 1.2V · GND"):
            tx = cols - 20 + idx
            if tx > 6 + len(header) + 2:
                static_cells.append((tx, 0, ch, "board_dim", 2))

    # Edge-connector gold fingers on top-right / bottom-left perimeter
    if mode == "wide":
        for gx in range(cols - 18, cols - 6, 2):
            if (gx, rows - 1) not in occupied:
                static_cells.append((gx, rows - 1, "╤", "board_via", 2))
        for gx in range(6, 18, 2):
            if (gx, rows - 1) not in occupied:
                static_cells.append((gx, rows - 1, "╤", "board_via", 2))

    for sx, sy, stext in silkscreen_labels:
        _add_silkscreen_text(static_cells, occupied, sx, sy, stext, cols, rows)
    for px, py, pg in passives:
        if 1 <= px < cols - 1 and 1 <= py < rows - 1 and (px, py) not in occupied:
            static_cells.append((px, py, pg, "board_dim", 2))

    # Static copper traces & vias
    for tr in traces:
        for (px, py), g in zip(tr.points, tr.glyphs):
            if (px, py) in tr.vias:
                static_cells.append((px, py, g, "via", 0))
            else:
                static_cells.append((px, py, g, "trace_dim", 2))

    for b in boxes.values():
        _add_box_frame(static_cells, b, pin_map)

    alu_notch_y = _add_exec_wedge(static_cells, alu_x, alu_y, alu_w, alu_h)

    return _FullLayout(
        cols=cols,
        rows=rows,
        mode=mode,
        boxes=boxes,
        alu_x=alu_x,
        alu_y=alu_y,
        alu_w=alu_w,
        alu_h=alu_h,
        alu_notch_y=alu_notch_y,
        traces=tuple(traces),
        static_cells=tuple(static_cells),
    )


def create_renderer(palette: str = PALETTES[0]) -> Callable[[DiffSurface, float, float], None]:
    """Create a cached OKLab-colored full-screen PCB + detailed open CPU core renderer."""
    spec = _PALETTE_STOPS.get(palette, _PALETTE_STOPS[PALETTES[0]])
    trace_lut = build_oklab_lut(spec["trace"], size=48)
    bit1_lut = build_oklab_lut(spec["bit1"], size=48)
    bit0_lut = build_oklab_lut(spec["bit0"], size=48)
    clk_lut = build_oklab_lut(spec["clock"], size=48)
    ic_lut = build_oklab_lut(spec["ic"], size=48)
    alu_lut = build_oklab_lut(spec["alu"], size=48)

    b1_max = len(bit1_lut) - 1
    b0_max = len(bit0_lut) - 1
    clk_max = len(clk_lut) - 1
    alu_max = len(alu_lut) - 1

    role_colors = {
        "trace_dim": trace_lut[10],
        "via": trace_lut[34],
        "board_dim": ic_lut[10],
        "board_via": trace_lut[30],
        "ic_frame": ic_lut[22],
        "ic_label": ic_lut[38],
        "ic_pin": trace_lut[36],
        "core_frame": trace_lut[28],
        "core_label": bit1_lut[40],
        "alu_frame": alu_lut[28],
        "alu_dim": alu_lut[8],
    }

    cached_layout: _FullLayout | None = None
    cycle_sec = 2.0

    def _render(surf: DiffSurface, t: float, _dt: float) -> None:
        nonlocal cached_layout
        surf.clear_back(bg=None)
        cols, rows = surf.cols, surf.rows

        if cached_layout is None or cached_layout.cols != cols or cached_layout.rows != rows:
            cached_layout = _build_layout(cols, rows)

        layout = cached_layout
        back = surf.back

        # 1. Stamp static PCB, SMT passives, silkscreen, peripherals, open CPU core, and EXEC wedge.
        for x, y, glyph, role, attrs in layout.static_cells:
            if 0 <= x < cols and 0 <= y < rows:
                back[y][x] = (glyph, role_colors[role], None, attrs)

        # 2. Deterministic real CPU instruction pipeline
        step_idx = int(t // cycle_sec) % len(_EXEC_TRACE)
        phase = (t % cycle_sec) / cycle_sec
        cur = _EXEC_TRACE[step_idx]
        nxt = _EXEC_TRACE[(step_idx + 1) % len(_EXEC_TRACE)]
        prv = _EXEC_TRACE[(step_idx - 1) % len(_EXEC_TRACE)]

        def _prog(p: float, s: float, e: float) -> float:
            if p < s or p > e:
                return -1.0
            return (p - s) / max(1e-6, e - s)

        if_prog = _prog(phase, 0.00, 0.42)
        ctrl_prog = _prog(phase, 0.16, 0.56)
        op_prog = _prog(phase, 0.24, 0.68)
        ex_prog = _prog(phase, 0.48, 0.85)
        res_prog = _prog(phase, 0.64, 0.98)
        wb_prog = _prog(phase, 0.72, 1.00)
        wb_prev = _prog(phase, 0.00, 0.30)

        ic_pulse: dict[str, float] = {k: 0.0 for k in layout.boxes}
        pin_pulse: dict[tuple[int, int], tuple[float, bool]] = {}
        clk_beat = clamp(1.0 - ((t % 0.45) / 0.22))
        if "CLK" in ic_pulse:
            ic_pulse["CLK"] = clk_beat * 0.9

        # 3. Animate real binary bit shapes (`1`/`█`/`▓` vs `0`/`○`/`·`) & pin sparks on all buses!
        active_pkts = 0
        for tr_idx, tr in enumerate(layout.traces):
            pts = tr.points
            n_pts = len(pts)
            if n_pts == 0:
                continue

            is_clk = tr.stage == "clk"
            if tr.stage == "pc_dec":
                prog = if_prog
                bit_val = (cur.inst_word >> (tr.bit_idx + 4)) & 1
            elif tr.stage == "ctrl":
                prog = ctrl_prog
                bit_val = (_OP_CODE[cur.op] >> (tr.bit_idx % 3)) & 1
            elif tr.stage == "op_a":
                prog = op_prog
                bit_val = (cur.val_a >> tr.bit_idx) & 1
            elif tr.stage == "op_b":
                prog = op_prog
                bit_val = (cur.val_b >> tr.bit_idx) & 1
            elif tr.stage in ("alu_ext", "mem_ext") and tr.src == "EXEC":
                prog = res_prog
                bit_val = (cur.result >> tr.bit_idx) & 1
            elif tr.stage == "wb":
                if wb_prog >= 0.0:
                    prog = wb_prog * 0.55
                    bit_val = (cur.result >> tr.bit_idx) & 1
                elif wb_prev >= 0.0:
                    prog = 0.55 + wb_prev * 0.45
                    bit_val = (prv.result >> tr.bit_idx) & 1
                else:
                    prog = -1.0
                    bit_val = 0
            else:
                cyc = (t + tr.phase) % tr.period
                travel = (n_pts + tr.trail_len) / tr.speed
                if cyc >= travel:
                    continue
                prog = cyc / travel
                if is_clk:
                    bit_val = 1
                else:
                    word = cur.result if tr.stage in ("alu_mem", "dma") else cur.val_a
                    bit_val = (word >> (tr.bit_idx % 4)) & 1

            if prog < 0.0:
                continue

            active_pkts += 1
            if prog < 0.22:
                s = 1.0 - prog / 0.22
                if tr.src in ic_pulse:
                    ic_pulse[tr.src] = max(ic_pulse[tr.src], s * 0.8)
                if tr.src_pin is not None:
                    prev_p = pin_pulse.get(tr.src_pin)
                    if prev_p is None or s > prev_p[0]:
                        pin_pulse[tr.src_pin] = (s, is_clk)
            if prog > 0.76:
                s = 1.0 - (prog - 0.76) / 0.24
                if tr.dst in ic_pulse:
                    ic_pulse[tr.dst] = max(ic_pulse[tr.dst], s)
                if tr.dst_pin is not None:
                    prev_p = pin_pulse.get(tr.dst_pin)
                    if prev_p is None or s > prev_p[0]:
                        pin_pulse[tr.dst_pin] = (s, is_clk)

            trail = min(tr.trail_len, max(2.8, n_pts * 0.48))
            head_pos = prog * (n_pts + trail * 0.65)
            i_start = max(0, int(head_pos - trail))
            i_end = min(n_pts - 1, int(head_pos))

            is_high = bit_val == 1
            if is_clk:
                lut, max_i = clk_lut, clk_max
            elif is_high:
                lut, max_i = bit1_lut, b1_max
            else:
                lut, max_i = bit0_lut, b0_max

            for i in range(i_start, i_end + 1):
                px, py = pts[i]
                if not (0 <= px < cols and 0 <= py < rows):
                    continue
                dist = head_pos - i
                if dist < 0.0 or dist > trail:
                    continue
                energy = 1.0 - dist / trail
                is_via = (px, py) in tr.vias

                if dist < 1.15:
                    if is_clk:
                        glyph = "✦" if (int(t * 10 + tr_idx) & 1) else "█"
                    elif is_via:
                        glyph = "●" if is_high else "○"
                    else:
                        glyph = "1" if is_high else "0"
                    back[py][px] = (glyph, lut[-1], None, 1 if (is_high or is_clk) else 0)
                elif energy >= 0.44:
                    if is_high or is_clk:
                        glyph = "█" if energy > 0.78 else ("▓" if energy > 0.60 else "▒")
                        attrs = 1 if energy > 0.78 else 0
                    else:
                        glyph = "○" if energy > 0.70 else "─"
                        attrs = 0 if energy > 0.70 else 2
                    fg = lut[min(max_i, max(12, int(energy * max_i)))]
                    back[py][px] = (glyph, fg, None, attrs)
                elif energy >= 0.12:
                    glyph = "░" if ((is_high or is_clk) and energy > 0.25) else "·"
                    fg = lut[min(max_i, max(5, int(energy * 0.72 * max_i)))]
                    back[py][px] = (glyph, fg, None, 2)

        # Crisp pin launch/arrival sparks
        for (px, py), (strength, is_clk_pin) in pin_pulse.items():
            if not (0 <= px < cols and 0 <= py < rows) or strength < 0.25:
                continue
            lut = clk_lut if is_clk_pin else bit1_lut
            if strength > 0.65:
                back[py][px] = ("✦", lut[-1], None, 1)
            else:
                back[py][px] = ("●", lut[-4], None, 1)

        # 4. Peripheral Chip Interiors (CLK, I/O, ALU, MEM)
        tick = int(t * 10.0)
        cyc_num = int(t * 24.0) & 0xFFFF
        if "CLK" in layout.boxes:
            b = layout.boxes["CLK"]
            p = ic_pulse["CLK"]
            xtal = "✦" if p > 0.55 else ("◈" if p > 0.25 else "○")
            txt = f"{xtal} 48.0MHz" if b.w >= 14 else f"{xtal} 48M"
            surf.draw_text(b.x + 2, b.y + 1, txt[: b.w - 3], fg=clk_lut[-1] if p > 0.45 else clk_lut[34], bg=None, attrs=1 if p > 0.45 else 0)
            if b.h >= 8:
                surf.draw_text(b.x + 2, b.y + 2, "XTAL ┤█├ PLL●"[: b.w - 3], fg=trace_lut[36] if p > 0.35 else ic_lut[20], bg=None, attrs=0 if p > 0.35 else 2)
                wave_hi = "┌─┐_┌─┐_┌─┐_┌─┐_"
                wave_lo = "└─┘‾└─┘‾└─┘‾└─┘‾"
                sh = tick % 4
                w_len = max(4, b.w - 4)
                surf.draw_text(b.x + 2, b.y + 4, (wave_hi[sh:] + wave_hi[:sh])[:w_len], fg=clk_lut[-1] if p > 0.35 else clk_lut[26], bg=None, attrs=1 if p > 0.45 else 0)
                surf.draw_text(b.x + 2, b.y + 5, (wave_lo[sh:] + wave_lo[:sh])[:w_len], fg=clk_lut[24], bg=None, attrs=2)
                surf.draw_text(b.x + 2, b.y + 7, f"CYC:{cyc_num:04X}"[: b.w - 3], fg=ic_lut[22], bg=None, attrs=2)

        if "I/O" in layout.boxes:
            b = layout.boxes["I/O"]
            p = ic_pulse["I/O"]
            tx_on = (tick % 6) < 3 or p > 0.4
            rx_on = ((tick + 3) % 6) < 3 or p > 0.3
            io_str = f"{'●' if tx_on else '○'}TX {'●' if rx_on else '○'}RX"
            surf.draw_text(b.x + 2, b.y + 1, io_str[: b.w - 3], fg=bit1_lut[-1] if p > 0.4 else trace_lut[36], bg=None, attrs=1 if p > 0.4 else 0)
            if b.h >= 8:
                irq_on = cur.carry == 1 and ex_prog >= 0.0
                surf.draw_text(b.x + 2, b.y + 2, f"IRQ:{'●' if irq_on else '○'} DMA:●"[: b.w - 3], fg=bit1_lut[-1] if irq_on else ic_lut[22], bg=None, attrs=1 if irq_on else 2)
                surf.draw_text(b.x + 2, b.y + 4, f"IN  {cur.val_a:04b}"[: b.w - 3], fg=bit1_lut[36] if p > 0.3 else ic_lut[26], bg=None, attrs=0 if p > 0.3 else 2)
                surf.draw_text(b.x + 2, b.y + 5, f"OUT {cur.result:04b}"[: b.w - 3], fg=trace_lut[40] if p > 0.3 else ic_lut[22], bg=None, attrs=0 if p > 0.3 else 2)
                lvl = int(clamp(p + 0.25) * 4)
                bar = "▓" * lvl + "░" * (4 - lvl)
                surf.draw_text(b.x + 2, b.y + 7, f"FIFO {bar}"[: b.w - 3], fg=trace_lut[34], bg=None, attrs=2)

        if "ALU" in layout.boxes:
            b = layout.boxes["ALU"]
            p = ic_pulse["ALU"]
            op_s = f"{_OP_SYM[cur.op]} {cur.op} FPU" if b.w >= 13 else f"{_OP_SYM[cur.op]} {cur.op}"
            surf.draw_text(b.x + 2, b.y + 1, op_s[: b.w - 3], fg=alu_lut[-1] if p > 0.35 else alu_lut[34], bg=None, attrs=1 if p > 0.35 else 0)
            if b.h >= 8:
                v0 = "".join("▓" if ((cur.val_a >> (3 - i)) & 1) else "░" for i in range(4))
                v1 = "".join("▓" if ((cur.val_b >> (3 - i)) & 1) else "░" for i in range(4))
                vo = "".join("█" if ((cur.result >> (3 - i)) & 1) else "░" for i in range(4))
                surf.draw_text(b.x + 2, b.y + 3, f"V0  {v0}"[: b.w - 3], fg=bit1_lut[34], bg=None, attrs=0)
                surf.draw_text(b.x + 2, b.y + 4, f"V1  {v1}"[: b.w - 3], fg=bit0_lut[34], bg=None, attrs=0)
                surf.draw_text(b.x + 2, b.y + 5, f"RES {vo}"[: b.w - 3], fg=bit1_lut[-1] if p > 0.35 else trace_lut[40], bg=None, attrs=1 if p > 0.35 else 0)
                surf.draw_text(b.x + 2, b.y + 7, f"OUT 0x{cur.result:X} C{cur.carry}"[: b.w - 3], fg=ic_lut[24], bg=None, attrs=2)

        if "MEM" in layout.boxes:
            b = layout.boxes["MEM"]
            p = ic_pulse["MEM"]
            m_now = cur.mem_after if phase >= 0.88 else cur.mem_before
            if b.h >= 8:
                we_on = res_prog >= 0.55
                surf.draw_text(b.x + 2, b.y + 1, f"A:0x0{cur.rd} W{'●' if we_on else '○'}"[: b.w - 3], fg=bit1_lut[-1] if we_on else ic_lut[24], bg=None, attrs=1 if we_on else 2)
                for mi in range(4):
                    ry = b.y + 3 + mi
                    hit = (mi == cur.rd) and (we_on or p > 0.35)
                    mark = "▸" if hit else "░"
                    surf.set_glyph(b.x + 1, ry, mark, fg=bit1_lut[-1] if hit else trace_lut[18], attrs=1 if hit else 2)
                    lbl = f"M{mi} {m_now[mi]:04b} {m_now[mi]:X}"
                    surf.draw_text(b.x + 3, ry, lbl[: b.w - 4], fg=bit1_lut[-1] if hit else ic_lut[28], bg=None, attrs=1 if hit else 0)
                surf.draw_text(b.x + 2, b.y + 7, "SRAM 4x4B"[: b.w - 3], fg=ic_lut[18], bg=None, attrs=2)
            else:
                for mi in range(min(3, b.h - 2)):
                    ry = b.y + 1 + mi
                    hit = (mi == cur.rd) and (res_prog >= 0.65 or p > 0.35)
                    surf.draw_text(b.x + 2, ry, f"{mi}:{m_now[mi]:04b}"[: b.w - 3], fg=bit1_lut[-1] if hit else ic_lut[28], bg=None, attrs=1 if hit else 0)

        # 5. Open Internal CPU Core Units (PC/FETCH, DECODE/CTRL, PIPELINE, REG FILE)
        if "PC" in layout.boxes:
            b = layout.boxes["PC"]
            hi = if_prog >= 0.0
            surf.draw_text(b.x + 2, b.y + 1, f"PC:0x{cur.pc:02X}"[: b.w - 3], fg=clk_lut[-1] if hi else ic_lut[36], bg=None, attrs=1 if hi else 0)
            if b.h >= 5:
                ibits = f"{cur.inst_word:08b}" if b.w >= 14 else f"{cur.inst_word >> 4:04b}"
                for bi, ch in enumerate(ibits[: max(1, b.w - 4)]):
                    is_one = ch == "1"
                    # First 3 bits = opcode (cyan), rest = regs (gold)
                    base_lut = clk_lut if bi < 3 else bit1_lut
                    surf.set_glyph(b.x + 2 + bi, b.y + 2, ch, fg=base_lut[-1] if (is_one and hi) else (base_lut[32] if is_one else bit0_lut[24]), attrs=1 if (is_one and hi) else (0 if is_one else 2))
                surf.draw_text(b.x + 2, b.y + 3, f"Q0:{cur.op} Q1:{nxt.op}"[: b.w - 3], fg=trace_lut[36] if hi else ic_lut[20], bg=None, attrs=0 if hi else 2)
                surf.draw_text(b.x + 2, b.y + 4, f"NEXT ▸ 0x{(cur.pc + 4) & 0xFF:02X}"[: b.w - 3], fg=ic_lut[18], bg=None, attrs=2)

        if "DECODE" in layout.boxes:
            b = layout.boxes["DECODE"]
            hi = ctrl_prog >= 0.0
            asm = f"{cur.op:<3} R{cur.rd},R{cur.rs1},R{cur.rs2}"
            surf.draw_text(b.x + 2, b.y + 1, asm[: b.w - 3], fg=bit1_lut[-1] if hi else ic_lut[38], bg=None, attrs=1 if hi else 0)
            if b.h >= 5:
                surf.draw_text(b.x + 2, b.y + 2, f"OP:{_OP_CODE[cur.op]:03b} WE:1 ALU:1"[: b.w - 3], fg=clk_lut[40] if hi else ic_lut[22], bg=None, attrs=0 if hi else 2)
                # Micro-op control bit bar
                uop = "".join("▓" if (((cur.inst_word >> i) & 1) and hi) else ("▒" if ((cur.inst_word >> i) & 1) else "░") for i in range(7, -1, -1))
                surf.draw_text(b.x + 2, b.y + 3, f"uOP {uop}"[: b.w - 3], fg=bit1_lut[38] if hi else ic_lut[20], bg=None, attrs=0 if hi else 2)
                surf.draw_text(b.x + 2, b.y + 4, f"S1:R{cur.rs1} S2:R{cur.rs2} D:R{cur.rd}"[: b.w - 3], fg=trace_lut[40] if hi else ic_lut[18], bg=None, attrs=0 if hi else 2)

        if "PIPE" in layout.boxes:
            b = layout.boxes["PIPE"]
            stages = (
                ("IF", if_prog),
                ("ID", ctrl_prog),
                ("EX", ex_prog),
                ("WB", wb_prog if wb_prog >= 0.0 else wb_prev),
            )
            for si, (sname, pval) in enumerate(stages):
                ry = b.y + 1 + si
                if ry >= b.y + b.h - 1:
                    break
                active = pval >= 0.0
                filled = int(clamp(pval) * 4.0) if active else 0
                bar = "█" * filled + ("▓" if (active and filled < 4) else "")
                bar = (bar + "░░░░")[:4]
                surf.draw_text(b.x + 2, ry, f"{sname} {bar}"[: b.w - 3], fg=bit1_lut[-1] if active else ic_lut[18], bg=None, attrs=1 if active else 2)

        if "REG" in layout.boxes:
            b = layout.boxes["REG"]
            regs_now = cur.regs_after if phase >= 0.90 else cur.regs_before
            wb_flash = phase >= 0.88 or wb_prev >= 0.72
            wb_reg = cur.rd if phase >= 0.88 else prv.rd
            step_y = 2 if b.h >= 11 else 1
            start_y = b.y + (2 if b.h >= 11 else 1)
            for r_idx in range(4):
                ry = start_y + r_idx * step_y
                if ry >= b.y + b.h - 1:
                    break
                val = regs_now[r_idx]
                is_a = (0.0 <= op_prog < 0.48) and (r_idx == cur.rs1)
                is_b = (0.0 <= op_prog < 0.48) and (r_idx == cur.rs2)
                is_src = is_a or is_b
                is_wb = wb_flash and (r_idx == wb_reg)
                tag = "A" if is_a else ("B" if is_b else ("✦" if is_wb else " "))
                surf.set_glyph(b.x + 1, ry, tag, fg=bit1_lut[-1] if (is_src or is_wb) else ic_lut[16], attrs=1 if (is_src or is_wb) else 2)
                surf.draw_text(b.x + 2, ry, f"R{r_idx}", fg=alu_lut[-1] if is_wb else (bit1_lut[-1] if is_src else ic_lut[32]), bg=None, attrs=1 if (is_src or is_wb) else 0)
                b_str = f"{val:04b}"
                for bi, ch in enumerate(b_str):
                    if b.x + 5 + bi >= b.x + b.w - 1:
                        break
                    is_one = ch == "1"
                    if is_src or is_wb:
                        fg, at = (bit1_lut[-1], 1) if is_one else (bit0_lut[34], 0)
                    else:
                        fg, at = (bit1_lut[34], 0) if is_one else (bit0_lut[22], 2)
                    surf.set_glyph(b.x + 5 + bi, ry, ch, fg=fg, attrs=at)
                if b.w >= 19:
                    leds = "".join("▓" if ((val >> (3 - i)) & 1) else "░" for i in range(4))
                    surf.draw_text(b.x + 10, ry, leds, fg=trace_lut[40] if (is_src or is_wb) else trace_lut[18], bg=None, attrs=0 if (is_src or is_wb) else 2)
                    surf.draw_text(b.x + b.w - 4, ry, f"x{val:X}", fg=trace_lut[42] if (is_src or is_wb) else ic_lut[18], bg=None, attrs=0 if (is_src or is_wb) else 2)
            if b.h >= 12:
                surf.draw_text(b.x + 2, b.y + b.h - 2, f"SP:0x{(0xFC - (step_idx % 8) * 2):02X}  WB:R{wb_reg}"[: b.w - 3], fg=ic_lut[20], bg=None, attrs=2)

        # 6. Super-Detailed V-Notched Internal EXEC Core with Live Carry-Ripple Arrows!
        ax, ay, aw, ah = layout.alu_x, layout.alu_y, layout.alu_w, layout.alu_h
        mid_y = layout.alu_notch_y
        alu_active = ex_prog >= 0.0
        ex_energy = math.sin(clamp(ex_prog) * math.pi) if alu_active else 0.0

        op_label = f"{_OP_SYM[cur.op]} {cur.op}" if aw >= 16 else cur.op
        surf.draw_text(ax + (6 if aw >= 20 else 4), ay + 2, op_label, fg=alu_lut[-1] if alu_active else alu_lut[32], bg=None, attrs=1 if alu_active else 0)

        if aw >= 16 and ah >= 11:
            slice_x = ax + (6 if aw >= 20 else 5)
            a_bits, b_bits, r_bits = f"{cur.val_a:04b}", f"{cur.val_b:04b}", f"{cur.result:04b}"
            surf.draw_text(slice_x, ay + 3, "A:", fg=ic_lut[24], bg=None, attrs=2)
            surf.draw_text(slice_x, ay + ah - 4, "B:", fg=ic_lut[24], bg=None, attrs=2)
            for bi in range(4):
                a_one, b_one = a_bits[bi] == "1", b_bits[bi] == "1"
                surf.set_glyph(slice_x + 2 + bi * 2, ay + 3, a_bits[bi], fg=bit1_lut[-1] if (a_one and (alu_active or op_prog > 0.6)) else (bit1_lut[30] if a_one else bit0_lut[22]), attrs=1 if (a_one and alu_active) else (0 if a_one else 2))
                surf.set_glyph(slice_x + 2 + bi * 2, ay + ah - 4, b_bits[bi], fg=bit1_lut[-1] if (b_one and (alu_active or op_prog > 0.6)) else (bit1_lut[30] if b_one else bit0_lut[22]), attrs=1 if (b_one and alu_active) else (0 if b_one else 2))

            # Live 4-bit Full-Adder / Logic Gate Row + Right-to-Left Carry-Ripple Arrows (←)
            ripple_col = int(clamp(ex_prog) * 4.5) if alu_active else -1
            if ah >= 13:
                gate_y = mid_y - 1
                op_ch = _OP_SYM[cur.op]
                for bi in range(4):
                    gx = slice_x + 2 + bi * 2
                    r_idx = 3 - bi
                    g_hit = alu_active and r_idx == ripple_col
                    surf.set_glyph(gx, gate_y, op_ch, fg=alu_lut[-1] if g_hit else trace_lut[24], attrs=1 if g_hit else 2)
                    if bi < 3:
                        # Carry arrow propagating left from slice (bi+1) to slice (bi)
                        c_bit = cur.carry_bits[bi + 1]
                        c_hit = alu_active and (3 - (bi + 1)) <= ripple_col and c_bit == 1
                        surf.set_glyph(gx + 1, gate_y, "←" if c_bit else "·", fg=bit1_lut[-1] if c_hit else ic_lut[16], attrs=1 if c_hit else 2)

            surf.draw_text(slice_x, mid_y, "=", fg=alu_lut[38] if alu_active else ic_lut[20], bg=None, attrs=1 if alu_active else 0)
            for bi in range(4):
                rx = slice_x + 2 + bi * 2
                r_idx = 3 - bi
                r_one = r_bits[bi] == "1"
                if alu_active and r_idx == ripple_col:
                    surf.set_glyph(rx, mid_y, "█" if r_one else "▒", fg=alu_lut[-1], attrs=1)
                elif (alu_active and r_idx < ripple_col) or res_prog >= 0.0:
                    surf.set_glyph(rx, mid_y, r_bits[bi], fg=bit1_lut[-1] if r_one else bit0_lut[32], attrs=1 if r_one else 0)
                else:
                    surf.set_glyph(rx, mid_y, "░", fg=alu_lut[14], attrs=2)

            flags_y = ay + ah - 3
            if slice_x + 11 < ax + aw - 2:
                fx = slice_x
                for fch, fv in (("Z", cur.zero), ("N", cur.neg), ("C", cur.carry), ("V", cur.ovf)):
                    f_hi = fv == 1 and (alu_active or res_prog >= 0.0)
                    surf.draw_text(fx, flags_y, f"{fch}{fv}", fg=bit1_lut[-1] if f_hi else ic_lut[18], bg=None, attrs=1 if f_hi else 2)
                    fx += 3
        else:
            surf.draw_text(ax + 3, mid_y, f"{cur.result:04b}", fg=alu_lut[min(alu_max, int(20 + ex_energy * (alu_max - 20)))], bg=None, attrs=1 if alu_active else 0)

        # 7. Bottom telemetry readout centered on bottom rail
        if rows >= 14:
            telem = f"PC 0x{cur.pc:02X} · {cur.op} R{cur.rd} = {cur.val_a:04b} {_OP_SYM[cur.op]} {cur.val_b:04b} -> {cur.result:04b} · PKT {active_pkts:02d}"
            if len(telem) < cols - 12:
                tx = (cols - len(telem)) // 2
                surf.draw_text(tx, rows - 1, telem, fg=ic_lut[20], bg=None, attrs=2)
                rtok = f"-> {cur.result:04b}"
                rp = telem.find(rtok)
                if rp >= 0:
                    surf.draw_text(tx + rp, rows - 1, rtok, fg=bit1_lut[-1], bg=None, attrs=1)

    return _render


def main() -> None:
    """Run Live CPU Datapath & Logic Bus as a standalone terminal animation."""
    run_standalone(create_renderer, TITLE, DESCRIPTION, PALETTES)
