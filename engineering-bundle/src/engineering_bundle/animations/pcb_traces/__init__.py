"""Live CPU Datapath & Bit-Flow animation over a native transparent terminal background.

Depicts the scaled-up internal microarchitecture of a pipelined CPU without an outer
shell: PC -> I-CACHE -> DECODE/CTRL -> REG FILE -> V-notched ALU -> L1 CACHE + WB.
Real 4-bit binary operands and computed results travel as distinct HIGH (`1`/`█`/`▓`)
and LOW (`0`/`○`/`·`) bit shapes along parallel copper bit-lanes.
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
    "Scaled-up internal CPU microarchitecture (PC, I-Cache, Decode, Reg File, "
    "V-notched ALU, and L1/Writeback) with live binary bit shapes flowing across parallel buses."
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

# Deterministic 16-instruction micro-program executed on 4-bit registers R0..R3.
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
    zero: int
    neg: int
    ovf: int
    inst_word: int  # 8-bit encoded instruction
    regs_before: tuple[int, int, int, int]
    regs_after: tuple[int, int, int, int]
    cache_before: tuple[int, int, int, int]
    cache_after: tuple[int, int, int, int]


def _build_trace_program() -> tuple[_StepState, ...]:
    """Precompute a 32-step deterministic register & cache execution trace."""
    regs = [0b1011, 0b0110, 0b1101, 0b0011]
    cache = [0b1011, 0b0110, 0b1101, 0b0011]
    steps: list[_StepState] = []
    for i in range(32):
        op, rd, rs1, rs2 = _PROGRAM[i % len(_PROGRAM)]
        a = regs[rs1] & 0xF
        b = regs[rs2] & 0xF
        carry = 0
        ovf = 0
        if op == "ADD":
            raw = a + b
            res = raw & 0xF
            carry = 1 if raw > 0xF else 0
            ovf = 1 if ((~(a ^ b) & (a ^ res)) & 0x8) else 0
        elif op == "SUB":
            raw = a - b
            res = raw & 0xF
            carry = 1 if a >= b else 0
            ovf = 1 if (((a ^ b) & (a ^ res)) & 0x8) else 0
        elif op == "XOR":
            res = (a ^ b) & 0xF
        elif op == "AND":
            res = (a & b) & 0xF
        elif op == "OR":
            res = (a | b) & 0xF
        elif op == "SHL":
            carry = (a >> 3) & 1
            res = ((a << 1) | (b & 1)) & 0xF
        else:  # ROL
            carry = (a >> 3) & 1
            res = (((a << 1) | carry) & 0xF)

        if res == 0 and op not in ("SUB", "AND"):
            res = ((a ^ 0b0101) + 1) & 0xF

        zero = 1 if res == 0 else 0
        neg = (res >> 3) & 1
        inst_word = ((_OP_CODE[op] & 0x7) << 5) | ((rd & 0x3) << 3) | ((rs1 & 0x3) << 1) | (rs2 & 1)

        regs_before = (regs[0], regs[1], regs[2], regs[3])
        cache_before = (cache[0], cache[1], cache[2], cache[3])
        regs[rd] = res
        cache[rd] = res
        regs_after = (regs[0], regs[1], regs[2], regs[3])
        cache_after = (cache[0], cache[1], cache[2], cache[3])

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
                zero=zero,
                neg=neg,
                ovf=ovf,
                inst_word=inst_word,
                regs_before=regs_before,
                regs_after=regs_after,
                cache_before=cache_before,
                cache_after=cache_after,
            )
        )
    return tuple(steps)


_EXEC_TRACE = _build_trace_program()


@dataclass(frozen=True)
class _UnitBox:
    name: str
    x: int
    y: int
    w: int
    h: int


@dataclass(frozen=True)
class _BitBus:
    """A single 1-bit wire lane carrying a real bit value along its path."""

    points: tuple[tuple[int, int], ...]
    glyphs: tuple[str, ...]
    vias: frozenset[tuple[int, int]]
    stage: str  # "pc" | "if" | "ctrl" | "op_a" | "op_b" | "res" | "wb"
    bit_idx: int  # 0..3 (3 = MSB, 0 = LSB)


@dataclass(frozen=True)
class _CpuLayout:
    cols: int
    rows: int
    mode: str  # "wide" | "std" | "compact"
    ox: int
    oy: int
    clk_y: int
    units: dict[str, _UnitBox]
    alu_x: int
    alu_y: int
    alu_w: int
    alu_h: int
    alu_notch_y: int
    buses: tuple[_BitBus, ...]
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


def _route_poly(waypoints: list[tuple[int, int]]) -> list[tuple[int, int]]:
    pts: list[tuple[int, int]] = []
    for i in range(len(waypoints) - 1):
        _append_seg(pts, waypoints[i][0], waypoints[i][1], waypoints[i + 1][0], waypoints[i + 1][1])
    return pts


def _glyphs_for_poly(pts: list[tuple[int, int]], single_glyph: str = "─") -> list[str]:
    n = len(pts)
    if n == 0:
        return []
    if n == 1:
        return [single_glyph]
    out: list[str] = []
    for i in range(n):
        if i == 0:
            dx = pts[1][0] - pts[0][0]
            dy = pts[1][1] - pts[0][1]
            out.append("─" if dx != 0 and dy == 0 else ("│" if dy != 0 and dx == 0 else ("\\" if dx * dy > 0 else "/")))
        elif i == n - 1:
            dx = pts[-1][0] - pts[-2][0]
            dy = pts[-1][1] - pts[-2][1]
            out.append("─" if dx != 0 and dy == 0 else ("│" if dy != 0 and dx == 0 else ("\\" if dx * dy > 0 else "/")))
        else:
            dx0 = pts[i][0] - pts[i - 1][0]
            dy0 = pts[i][1] - pts[i - 1][1]
            dx1 = pts[i + 1][0] - pts[i][0]
            dy1 = pts[i + 1][1] - pts[i][1]
            if dx0 == dx1 and dy0 == dy1:
                out.append("─" if dx0 != 0 and dy0 == 0 else ("│" if dy0 != 0 and dx0 == 0 else ("\\" if dx0 * dy0 > 0 else "/")))
            else:
                dirs = {(-dx0, -dy0), (dx1, dy1)}
                if dirs == {(1, 0), (0, 1)}:
                    out.append("┌")
                elif dirs == {(-1, 0), (0, 1)}:
                    out.append("┐")
                elif dirs == {(1, 0), (0, -1)}:
                    out.append("└")
                elif dirs == {(-1, 0), (0, -1)}:
                    out.append("┘")
                else:
                    out.append("─" if dx1 != 0 else "│")
    return out


def _add_unit_frame(
    cells: list[tuple[int, int, str, str, int]],
    u: _UnitBox,
    title: str,
) -> None:
    x0, y0 = u.x, u.y
    x1, y1 = x0 + u.w - 1, y0 + u.h - 1
    cells.append((x0, y0, "┌", "unit_frame", 0))
    cells.append((x1, y0, "┐", "unit_frame", 0))
    cells.append((x0, y1, "└", "unit_frame", 0))
    cells.append((x1, y1, "┘", "unit_frame", 0))
    label = f" {title} "
    if len(label) > u.w - 2:
        label = title[: max(1, u.w - 2)]
    lx = x0 + max(1, (u.w - len(label)) // 2)
    for cx in range(x0 + 1, x1):
        if lx <= cx < lx + len(label):
            cells.append((cx, y0, label[cx - lx], "unit_label", 1))
        else:
            cells.append((cx, y0, "─", "unit_frame", 0))
        cells.append((cx, y1, "─", "unit_frame", 0))
    for cy in range(y0 + 1, y1):
        cells.append((x0, cy, "│", "unit_frame", 0))
        cells.append((x1, cy, "│", "unit_frame", 0))


def _add_alu_wedge(
    cells: list[tuple[int, int, str, str, int]],
    ax: int,
    ay: int,
    aw: int,
    ah: int,
) -> int:
    """Build classic V-notched ALU wedge silhouette (not a plain rectangle)."""
    mid_y = ay + ah // 2
    x1 = ax + aw - 1
    y1 = ay + ah - 1
    taper = max(2, ah // 4)
    notch_d = max(2, min(3, aw // 6))

    # Top angled slope: from (ax, ay) rightwards then 45-deg single-stroke bevel to (x1, ay + taper)
    flat_top_end = x1 - taper
    cells.append((ax, ay, "┌", "alu_frame", 1))
    for cx in range(ax + 1, flat_top_end + 1):
        cells.append((cx, ay, "─", "alu_frame", 1))
    for step in range(1, taper):
        cells.append((flat_top_end + step, ay + step, "╲", "alu_frame", 1))
    cells.append((x1, ay + taper, "┐", "alu_frame", 1))

    # Bottom angled slope: from (ax, y1) rightwards then 45-deg single-stroke bevel to (x1, y1 - taper)
    cells.append((ax, y1, "└", "alu_frame", 1))
    for cx in range(ax + 1, flat_top_end + 1):
        cells.append((cx, y1, "─", "alu_frame", 1))
    for step in range(1, taper):
        cells.append((flat_top_end + step, y1 - step, "╱", "alu_frame", 1))
    cells.append((x1, y1 - taper, "┘", "alu_frame", 1))

    # Right output edge (vertical between tapered corners)
    for cy in range(ay + taper + 1, y1 - taper):
        cells.append((x1, cy, "│", "alu_frame", 1))

    # Left input edge with unmistakable central V-notch!
    notch_top = mid_y - 2 if ah >= 11 else mid_y - 1
    notch_bot = mid_y + 2 if ah >= 11 else mid_y + 1
    for cy in range(ay + 1, notch_top):
        cells.append((ax, cy, "│", "alu_frame", 1))
    for cy in range(notch_bot + 1, y1):
        cells.append((ax, cy, "│", "alu_frame", 1))

    # V-notch inward jaws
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

    # Subtle internal silicon shading only on quiet top/bottom margin rows inside the ALU
    for cy in (ay + 1, y1 - 1):
        for cx in range(ax + 2, flat_top_end):
            if (cx + cy) % 2 == 0:
                cells.append((cx, cy, "░", "alu_dim", 2))

    return mid_y


def _build_layout(cols: int, rows: int) -> _CpuLayout:
    static_cells: list[tuple[int, int, str, str, int]] = []
    buses: list[_BitBus] = []

    def add_bus(
        waypoints: list[tuple[int, int]],
        stage: str,
        bit_idx: int,
        via_fracs: tuple[float, ...] = (),
    ) -> None:
        pts = _route_poly(waypoints)
        if not pts:
            return
        single_g = "│" if stage in ("pc", "ctrl") else "─"
        gl = _glyphs_for_poly(pts, single_glyph=single_g)
        vias: set[tuple[int, int]] = set()
        for frac in via_fracs:
            idx = int(len(pts) * frac)
            if 1 <= idx < len(pts) - 1:
                gl[idx] = "◎"
                vias.add(pts[idx])
        buses.append(_BitBus(tuple(pts), tuple(gl), frozenset(vias), stage, bit_idx))

    if cols >= 96 and rows >= 30:
        mode = "wide"
        total_w = 98
        total_h = 27
        ox = max(2, (cols - total_w) // 2)
        oy = max(1, (rows - total_h) // 2)
        clk_y = oy

        pc_u = _UnitBox("PC", ox, oy + 3, 15, 5)
        ic_u = _UnitBox("I-CACHE", ox, oy + 10, 15, 11)
        dec_u = _UnitBox("DECODE", ox + 22, oy + 3, 20, 6)
        reg_u = _UnitBox("REG FILE", ox + 22, oy + 10, 20, 13)
        alu_x, alu_y, alu_w, alu_h = ox + 52, oy + 10, 22, 13
        l1_u = _UnitBox("L1 CACHE", ox + 82, oy + 11, 16, 11)
        units = {"PC": pc_u, "I-CACHE": ic_u, "DECODE": dec_u, "REG FILE": reg_u, "L1 CACHE": l1_u}

        # 1. PC -> I-CACHE (2-bit address drop)
        for bi in range(2):
            px = pc_u.x + 5 + bi * 4
            add_bus([(px, pc_u.y + pc_u.h), (px, ic_u.y - 1)], "pc", bi)

        # 2. I-CACHE -> DECODE (4-bit instruction bus with clean stair-step)
        for bi in range(4):
            bit_idx = 3 - bi
            sy = ic_u.y + 2 + bi
            dy = dec_u.y + 1 + bi
            bend_x = ic_u.x + ic_u.w + 1 + bi
            add_bus(
                [(ic_u.x + ic_u.w, sy), (bend_x, sy), (bend_x, dy), (dec_u.x - 1, dy)],
                "if",
                bit_idx,
                via_fracs=(0.5,) if bi in (0, 3) else (),
            )

        # 3. DECODE -> REG FILE (register select drop) & DECODE -> ALU (opcode control rail)
        for bi in range(2):
            sx = dec_u.x + 6 + bi * 6
            add_bus([(sx, dec_u.y + dec_u.h), (sx, reg_u.y - 1)], "ctrl", bi)
        ctrl_y = dec_u.y + 3
        alu_ctrl_x = alu_x + 7
        add_bus(
            [(dec_u.x + dec_u.w, ctrl_y), (alu_ctrl_x, ctrl_y), (alu_ctrl_x, alu_y - 1)],
            "ctrl",
            2,
            via_fracs=(0.45,),
        )

        # 4. REG FILE -> ALU Operand Bus A (upper 4 parallel bit lanes, b3..b0)
        for bi in range(4):
            bit_idx = 3 - bi
            ly = alu_y + 1 + bi
            add_bus(
                [(reg_u.x + reg_u.w, ly), (alu_x - 1, ly)],
                "op_a",
                bit_idx,
                via_fracs=(0.5,) if bi == 0 else (),
            )

        # 5. REG FILE -> ALU Operand Bus B (lower 4 parallel bit lanes, b3..b0)
        for bi in range(4):
            bit_idx = 3 - bi
            ly = alu_y + alu_h - 5 + bi
            add_bus(
                [(reg_u.x + reg_u.w, ly), (alu_x - 1, ly)],
                "op_b",
                bit_idx,
                via_fracs=(0.5,) if bi == 3 else (),
            )

        # 6. ALU -> L1 CACHE (4-bit parallel result bus exiting ALU apex)
        res_y0 = alu_y + (alu_h // 2) - 2
        for bi in range(4):
            bit_idx = 3 - bi
            ly = res_y0 + bi
            add_bus(
                [(alu_x + alu_w, ly), (l1_u.x - 1, ly)],
                "res",
                bit_idx,
                via_fracs=(0.5,) if bi in (0, 3) else (),
            )

        # 7. Writeback (WB) Feedback Bus: 2 nested concentric lanes (zero crossings!)
        for bi in range(2):
            tap_x = alu_x + alu_w + 2 + bi * 3
            tap_y = res_y0 + 3
            bot_y = alu_y + alu_h + 1 + bi
            reg_in_x = reg_u.x + 11 - bi * 4
            if bot_y < rows - 2:
                add_bus(
                    [(tap_x, tap_y + 1), (tap_x, bot_y), (reg_in_x, bot_y), (reg_in_x, reg_u.y + reg_u.h)],
                    "wb",
                    3 - bi * 2,
                    via_fracs=(0.35, 0.72),
                )

    elif cols >= 72 and rows >= 22:
        mode = "std"
        total_w = 76
        total_h = 20
        ox = max(1, (cols - total_w) // 2)
        oy = max(1, (rows - total_h) // 2)
        clk_y = oy

        pc_u = _UnitBox("PC", ox, oy + 2, 11, 4)
        ic_u = _UnitBox("I-MEM", ox, oy + 7, 11, 8)
        dec_u = _UnitBox("DECODE", ox + 16, oy + 2, 15, 4)
        reg_u = _UnitBox("REG FILE", ox + 16, oy + 7, 15, 11)
        alu_x, alu_y, alu_w, alu_h = ox + 38, oy + 7, 17, 11
        l1_u = _UnitBox("L1 MEM", ox + 62, oy + 8, 14, 9)
        units = {"PC": pc_u, "I-CACHE": ic_u, "DECODE": dec_u, "REG FILE": reg_u, "L1 CACHE": l1_u}

        # PC -> I-MEM
        px = pc_u.x + pc_u.w // 2
        add_bus([(px, pc_u.y + pc_u.h), (px, ic_u.y - 1)], "pc", 0)

        # I-MEM -> DECODE (2 lanes)
        for bi in range(2):
            sy = ic_u.y + 2 + bi
            dy = dec_u.y + 1 + bi
            bx = ic_u.x + ic_u.w + 1 + bi
            add_bus([(ic_u.x + ic_u.w, sy), (bx, sy), (bx, dy), (dec_u.x - 1, dy)], "if", 3 - bi * 2)

        # DECODE -> REG & ALU ctrl
        add_bus([(dec_u.x + 7, dec_u.y + dec_u.h), (dec_u.x + 7, reg_u.y - 1)], "ctrl", 0)
        add_bus([(dec_u.x + dec_u.w, dec_u.y + 2), (alu_x + 5, dec_u.y + 2), (alu_x + 5, alu_y - 1)], "ctrl", 2, (0.5,))

        # REG -> ALU Operand A (4 lanes upper) & B (4 lanes lower)
        for bi in range(3):
            add_bus([(reg_u.x + reg_u.w, alu_y + 1 + bi), (alu_x - 1, alu_y + 1 + bi)], "op_a", 3 - bi)
        for bi in range(3):
            add_bus([(reg_u.x + reg_u.w, alu_y + alu_h - 4 + bi), (alu_x - 1, alu_y + alu_h - 4 + bi)], "op_b", 3 - bi)

        # ALU -> L1 MEM (3 result lanes)
        res_y0 = alu_y + (alu_h // 2) - 1
        for bi in range(3):
            add_bus([(alu_x + alu_w, res_y0 + bi), (l1_u.x - 1, res_y0 + bi)], "res", 3 - bi)

        # WB feedback bus
        bot_y = min(rows - 2, alu_y + alu_h + 1)
        if bot_y > reg_u.y + reg_u.h:
            tap_x = alu_x + alu_w + 3
            reg_in_x = reg_u.x + 7
            add_bus([(tap_x, res_y0 + 3), (tap_x, bot_y), (reg_in_x, bot_y), (reg_in_x, reg_u.y + reg_u.h)], "wb", 3, (0.5,))
    else:
        mode = "compact"
        ox = 1
        oy = 1
        clk_y = 0
        rw = max(11, min(14, cols // 4))
        rh = max(6, min(8, rows - 6))
        cy = max(2, (rows - rh) // 2)
        reg_u = _UnitBox("REG", 2, cy, rw, rh)
        alu_w = max(11, min(15, cols // 3))
        alu_h = max(7, min(9, rows - 5))
        alu_x = max(reg_u.x + reg_u.w + 4, (cols - alu_w) // 2)
        alu_y = max(2, (rows - alu_h) // 2)
        l1_x = min(cols - rw - 2, alu_x + alu_w + 4)
        l1_u = _UnitBox("L1", l1_x, cy, rw, rh)
        units = {"REG FILE": reg_u, "L1 CACHE": l1_u}
        add_bus([(reg_u.x + reg_u.w, alu_y + 1), (alu_x - 1, alu_y + 1)], "op_a", 3)
        add_bus([(reg_u.x + reg_u.w, alu_y + alu_h - 2), (alu_x - 1, alu_y + alu_h - 2)], "op_b", 2)
        add_bus([(alu_x + alu_w, alu_y + alu_h // 2), (l1_u.x - 1, alu_y + alu_h // 2)], "res", 3)

    # Emit static copper bus traces (dim resting state) & vias
    for bus in buses:
        for (px, py), g in zip(bus.points, bus.glyphs):
            if (px, py) in bus.vias:
                static_cells.append((px, py, g, "via", 0))
            else:
                static_cells.append((px, py, g, "trace_dim", 2))

    # Emit unit frames (open datapath units — no outer shell!)
    for u in units.values():
        _add_unit_frame(static_cells, u, u.name)

    # Emit iconic V-notched ALU wedge
    alu_notch_y = _add_alu_wedge(static_cells, alu_x, alu_y, alu_w, alu_h)

    return _CpuLayout(
        cols=cols,
        rows=rows,
        mode=mode,
        ox=ox,
        oy=oy,
        clk_y=clk_y,
        units=units,
        alu_x=alu_x,
        alu_y=alu_y,
        alu_w=alu_w,
        alu_h=alu_h,
        alu_notch_y=alu_notch_y,
        buses=tuple(buses),
        static_cells=tuple(static_cells),
    )


def create_renderer(palette: str = PALETTES[0]) -> Callable[[DiffSurface, float, float], None]:
    """Create a cached OKLab-colored internal CPU datapath renderer."""
    spec = _PALETTE_STOPS.get(palette, _PALETTE_STOPS[PALETTES[0]])
    trace_lut = build_oklab_lut(spec["trace"], size=48)
    bit1_lut = build_oklab_lut(spec["bit1"], size=48)
    bit0_lut = build_oklab_lut(spec["bit0"], size=48)
    clk_lut = build_oklab_lut(spec["clock"], size=48)
    ic_lut = build_oklab_lut(spec["ic"], size=48)
    alu_lut = build_oklab_lut(spec["alu"], size=48)

    b1_max = len(bit1_lut) - 1
    b0_max = len(bit0_lut) - 1
    alu_max = len(alu_lut) - 1

    role_colors = {
        "trace_dim": trace_lut[10],
        "via": trace_lut[34],
        "unit_frame": ic_lut[22],
        "unit_label": ic_lut[40],
        "alu_frame": alu_lut[26],
        "alu_dim": alu_lut[8],
    }

    cached_layout: _CpuLayout | None = None
    cycle_sec = 2.0

    def _render(surf: DiffSurface, t: float, _dt: float) -> None:
        nonlocal cached_layout
        surf.clear_back(bg=None)
        cols, rows = surf.cols, surf.rows

        if cached_layout is None or cached_layout.cols != cols or cached_layout.rows != rows:
            cached_layout = _build_layout(cols, rows)

        layout = cached_layout
        back = surf.back

        # 1. Stamp static CPU functional units, V-notched ALU, and resting copper lanes.
        for x, y, glyph, role, attrs in layout.static_cells:
            if 0 <= x < cols and 0 <= y < rows:
                back[y][x] = (glyph, role_colors[role], None, attrs)

        # 2. Advance real deterministic CPU instruction pipeline.
        step_idx = int(t // cycle_sec) % len(_EXEC_TRACE)
        phase = (t % cycle_sec) / cycle_sec  # 0.0 .. 1.0 within current clock cycle
        cur = _EXEC_TRACE[step_idx]
        nxt = _EXEC_TRACE[(step_idx + 1) % len(_EXEC_TRACE)]
        prv = _EXEC_TRACE[(step_idx - 1) % len(_EXEC_TRACE)]

        # Pipeline stage activity envelopes (overlapping like a real pipelined CPU):
        # IF: 0.00..0.38 | ID/CTRL: 0.16..0.52 | OP->ALU: 0.25..0.68 | EX(ALU): 0.48..0.84 | RES/WB: 0.65..1.00
        def _stage_progress(p: float, start: float, end: float) -> float:
            if p < start or p > end:
                return -1.0
            return (p - start) / max(1e-6, end - start)

        # Also wrap WB from previous instruction during early phase (0.00..0.32) for continuous flow!
        if_prog = _stage_progress(phase, 0.00, 0.42)
        pc_prog = _stage_progress(phase, 0.00, 0.28)
        ctrl_prog = _stage_progress(phase, 0.18, 0.56)
        op_prog = _stage_progress(phase, 0.24, 0.68)
        ex_prog = _stage_progress(phase, 0.50, 0.86)
        res_prog = _stage_progress(phase, 0.66, 0.98)
        wb_prog = _stage_progress(phase, 0.72, 1.00)
        wb_prev_prog = _stage_progress(phase, 0.00, 0.28)

        # 3. Animate real binary bit shapes (`1`/`█`/`▓` vs `0`/`○`/`·`) along every parallel bus!
        for bus in layout.buses:
            pts = bus.points
            n_pts = len(pts)
            if n_pts == 0:
                continue

            if bus.stage == "pc":
                prog = pc_prog
                bit_val = (cur.pc >> (bus.bit_idx + 2)) & 1
            elif bus.stage == "if":
                prog = if_prog
                bit_val = (cur.inst_word >> (bus.bit_idx + 4)) & 1
            elif bus.stage == "ctrl":
                prog = ctrl_prog
                bit_val = (_OP_CODE[cur.op] >> (bus.bit_idx % 3)) & 1
            elif bus.stage == "op_a":
                prog = op_prog
                bit_val = (cur.val_a >> bus.bit_idx) & 1
            elif bus.stage == "op_b":
                prog = op_prog
                bit_val = (cur.val_b >> bus.bit_idx) & 1
            elif bus.stage == "res":
                prog = res_prog
                bit_val = (cur.result >> bus.bit_idx) & 1
            else:  # wb
                if wb_prog >= 0.0:
                    prog = wb_prog * 0.55
                    bit_val = (cur.result >> bus.bit_idx) & 1
                elif wb_prev_prog >= 0.0:
                    prog = 0.55 + wb_prev_prog * 0.45
                    bit_val = (prv.result >> bus.bit_idx) & 1
                else:
                    prog = -1.0
                    bit_val = 0

            if prog < 0.0:
                continue

            trail_len = max(3.0, min(7.0, n_pts * 0.48))
            head_pos = prog * (n_pts + trail_len * 0.65)
            i_start = max(0, int(head_pos - trail_len))
            i_end = min(n_pts - 1, int(head_pos))

            is_high = bit_val == 1
            lut = bit1_lut if is_high else bit0_lut
            max_i = b1_max if is_high else b0_max

            for i in range(i_start, i_end + 1):
                px, py = pts[i]
                if not (0 <= px < cols and 0 <= py < rows):
                    continue
                dist = head_pos - i
                if dist < 0.0 or dist > trail_len:
                    continue
                energy = 1.0 - dist / trail_len
                is_via = (px, py) in bus.vias

                if dist < 1.15:
                    # Distinct bit shape at pulse head: bold `1` for HIGH, crisp `0` for LOW
                    glyph = "●" if (is_via and is_high) else ("1" if is_high else "0")
                    back[py][px] = (glyph, lut[-1], None, 1 if is_high else 0)
                elif energy >= 0.45:
                    if is_high:
                        glyph = "█" if energy > 0.78 else ("▓" if energy > 0.60 else "▒")
                        attrs = 1 if energy > 0.78 else 0
                    else:
                        glyph = "○" if energy > 0.70 else "─"
                        attrs = 0 if energy > 0.70 else 2
                    fg = lut[min(max_i, max(12, int(energy * max_i)))]
                    back[py][px] = (glyph, fg, None, attrs)
                elif energy >= 0.12:
                    glyph = "░" if (is_high and energy > 0.25) else "·"
                    fg = lut[min(max_i, max(5, int(energy * 0.72 * max_i)))]
                    back[py][px] = (glyph, fg, None, 2)

        # 4. Top Clock Square-Wave Rail & Pipeline Stage Indicator
        if layout.mode != "compact" and 0 <= layout.clk_y < rows:
            wave_pat = "┌─┐_┌─┐_┌─┐_┌─┐_"
            shift = int(t * 10.0) % 4
            wave_str = (wave_pat[shift:] + wave_pat[:shift])[:16]
            clk_hi = (int(t * 10.0) % 4) < 2
            clk_fg = clk_lut[-1] if clk_hi else clk_lut[30]
            surf.draw_text(layout.ox, layout.clk_y, "CLK ", fg=ic_lut[34], bg=None, attrs=0)
            surf.draw_text(layout.ox + 4, layout.clk_y, wave_str, fg=clk_fg, bg=None, attrs=1 if clk_hi else 0)

            # Pipeline stage badges
            stage_x = layout.ox + (24 if layout.mode == "wide" else 22)
            stages = (
                ("IF", if_prog >= 0.0),
                ("ID", ctrl_prog >= 0.0),
                ("EX", ex_prog >= 0.0),
                ("WB", wb_prog >= 0.0 or wb_prev_prog >= 0.0),
            )
            sx = stage_x
            for st_name, active in stages:
                badge = f"[{st_name}]"
                surf.draw_text(
                    sx,
                    layout.clk_y,
                    badge,
                    fg=bit1_lut[-1] if active else ic_lut[16],
                    bg=None,
                    attrs=1 if active else 2,
                )
                sx += len(badge) + 1

            # Active decoded instruction on right of clock rail
            asm = f"{cur.op:<3} R{cur.rd},R{cur.rs1},R{cur.rs2}"
            asm_x = layout.ox + (78 if layout.mode == "wide" else 56)
            if asm_x + len(asm) < cols - 1:
                surf.draw_text(asm_x, layout.clk_y, asm, fg=alu_lut[-1], bg=None, attrs=1)

        # 5. Dynamic Functional Unit Interiors (PC, I-CACHE, DECODE, REG FILE, L1 CACHE)
        if "PC" in layout.units:
            u = layout.units["PC"]
            pc_hi = pc_prog >= 0.0
            surf.draw_text(
                u.x + 2,
                u.y + 1,
                f"0x{cur.pc:02X}",
                fg=clk_lut[-1] if pc_hi else ic_lut[34],
                bg=None,
                attrs=1 if pc_hi else 0,
            )
            if u.h >= 5:
                bits = f"{cur.pc & 0xF:04b}"
                for bi, ch in enumerate(bits):
                    b_hi = ch == "1"
                    surf.set_glyph(
                        u.x + 2 + bi * 2,
                        u.y + 2,
                        ch,
                        fg=bit1_lut[-1] if (b_hi and pc_hi) else (bit1_lut[34] if b_hi else bit0_lut[26]),
                        attrs=1 if (b_hi and pc_hi) else (0 if b_hi else 2),
                    )
                surf.draw_text(u.x + 2, u.y + 3, "+4 NEXT", fg=ic_lut[18], bg=None, attrs=2)

        if "I-CACHE" in layout.units:
            u = layout.units["I-CACHE"]
            n_rows = u.h - 2
            active_row = step_idx % max(1, n_rows)
            for ri in range(n_rows):
                ry = u.y + 1 + ri
                s_item = _EXEC_TRACE[(step_idx - active_row + ri) % len(_EXEC_TRACE)]
                is_cur = ri == active_row
                w_bits = f"{s_item.inst_word:08b}" if u.w >= 14 else f"{s_item.inst_word >> 4:04b}"
                prefix = "▸" if is_cur else "░"
                surf.set_glyph(u.x + 1, ry, prefix, fg=bit1_lut[-1] if is_cur else ic_lut[14], attrs=1 if is_cur else 2)
                for ci, ch in enumerate(w_bits[: max(1, u.w - 4)]):
                    is_one = ch == "1"
                    if is_cur:
                        fg = bit1_lut[-1] if is_one else bit0_lut[34]
                        at = 1 if is_one else 0
                    else:
                        fg = trace_lut[22] if is_one else ic_lut[14]
                        at = 2
                    surf.set_glyph(u.x + 3 + ci, ry, ch, fg=fg, attrs=at)

        if "DECODE" in layout.units:
            u = layout.units["DECODE"]
            id_hi = ctrl_prog >= 0.0
            asm = f"{cur.op:<3} R{cur.rd},R{cur.rs1},R{cur.rs2}"
            surf.draw_text(
                u.x + 2,
                u.y + 1,
                asm[: u.w - 3],
                fg=bit1_lut[-1] if id_hi else ic_lut[36],
                bg=None,
                attrs=1 if id_hi else 0,
            )
            if u.h >= 5:
                op_bits = f"OP:{_OP_CODE[cur.op]:03b} WE:1"
                surf.draw_text(
                    u.x + 2,
                    u.y + 2,
                    op_bits[: u.w - 3],
                    fg=clk_lut[38] if id_hi else ic_lut[22],
                    bg=None,
                    attrs=0 if id_hi else 2,
                )
            if u.h >= 6:
                sel_txt = f"S1:R{cur.rs1} S2:R{cur.rs2} D:R{cur.rd}"
                surf.draw_text(
                    u.x + 2,
                    u.y + 4,
                    sel_txt[: u.w - 3],
                    fg=trace_lut[40] if id_hi else ic_lut[18],
                    bg=None,
                    attrs=0 if id_hi else 2,
                )

        if "REG FILE" in layout.units:
            u = layout.units["REG FILE"]
            # Show updated register values once writeback hits
            regs_now = cur.regs_after if phase >= 0.90 else cur.regs_before
            wb_flash = phase >= 0.88 or (wb_prev_prog >= 0.75)
            wb_reg = cur.rd if phase >= 0.88 else prv.rd
            row_step = 2 if u.h >= 10 else 1
            start_y = u.y + (2 if u.h >= 10 else 1)

            for r_idx in range(4):
                ry = start_y + r_idx * row_step
                if ry >= u.y + u.h - 1:
                    break
                val = regs_now[r_idx]
                is_src = (op_prog >= 0.0 and op_prog < 0.45) and (r_idx == cur.rs1 or r_idx == cur.rs2)
                is_wb = wb_flash and (r_idx == wb_reg)
                tag = "▸" if is_src else ("✦" if is_wb else " ")
                surf.set_glyph(
                    u.x + 1,
                    ry,
                    tag,
                    fg=bit1_lut[-1] if (is_src or is_wb) else ic_lut[16],
                    attrs=1 if (is_src or is_wb) else 2,
                )
                r_lbl = f"R{r_idx}"
                surf.draw_text(
                    u.x + 2,
                    ry,
                    r_lbl,
                    fg=alu_lut[-1] if is_wb else (bit1_lut[-1] if is_src else ic_lut[30]),
                    bg=None,
                    attrs=1 if (is_src or is_wb) else 0,
                )
                bits_str = f"{val:04b}"
                bx = u.x + 5
                for bi, ch in enumerate(bits_str):
                    if bx + bi >= u.x + u.w - 1:
                        break
                    is_one = ch == "1"
                    if is_src or is_wb:
                        fg = bit1_lut[-1] if is_one else bit0_lut[34]
                        at = 1 if is_one else 0
                    else:
                        fg = bit1_lut[34] if is_one else bit0_lut[22]
                        at = 0 if is_one else 2
                    surf.set_glyph(bx + bi, ry, ch, fg=fg, attrs=at)
                if u.w >= 18:
                    hex_str = f"0x{val:X}"
                    surf.draw_text(
                        u.x + u.w - 5,
                        ry,
                        hex_str,
                        fg=trace_lut[42] if (is_src or is_wb) else ic_lut[18],
                        bg=None,
                        attrs=0 if (is_src or is_wb) else 2,
                    )

        # 6. Iconic V-Notched ALU Live Bit-Slice Ripple & Flags
        ax, ay, aw, ah = layout.alu_x, layout.alu_y, layout.alu_w, layout.alu_h
        mid_y = layout.alu_notch_y
        alu_active = ex_prog >= 0.0
        ex_energy = math.sin(clamp(ex_prog) * math.pi) if alu_active else 0.0

        # Operation header inside ALU
        op_label = f"{_OP_SYM[cur.op]} {cur.op}" if aw >= 16 else cur.op
        op_x = ax + (6 if aw >= 20 else 4)
        surf.draw_text(
            op_x,
            ay + 2,
            op_label,
            fg=alu_lut[-1] if alu_active else alu_lut[30],
            bg=None,
            attrs=1 if alu_active else 0,
        )

        # Internal 4-bit adder / logic bit-slice visualization (A op B => RES with carry ripple!)
        if aw >= 16 and ah >= 11:
            slice_x = ax + (6 if aw >= 20 else 5)
            # Show live Operand A bits entering upper half, Operand B entering lower half,
            # and carry-ripple shaded wave + computed Result bits emerging at center!
            a_bits = f"{cur.val_a:04b}"
            b_bits = f"{cur.val_b:04b}"
            r_bits = f"{cur.result:04b}"

            surf.draw_text(slice_x, ay + 3, "A:", fg=ic_lut[24], bg=None, attrs=2)
            surf.draw_text(slice_x, ay + ah - 4, "B:", fg=ic_lut[24], bg=None, attrs=2)
            for bi in range(4):
                a_one = a_bits[bi] == "1"
                b_one = b_bits[bi] == "1"
                surf.set_glyph(
                    slice_x + 2 + bi * 2,
                    ay + 3,
                    a_bits[bi],
                    fg=bit1_lut[-1] if (a_one and (alu_active or op_prog > 0.6)) else (bit1_lut[30] if a_one else bit0_lut[22]),
                    attrs=1 if (a_one and alu_active) else (0 if a_one else 2),
                )
                surf.set_glyph(
                    slice_x + 2 + bi * 2,
                    ay + ah - 4,
                    b_bits[bi],
                    fg=bit1_lut[-1] if (b_one and (alu_active or op_prog > 0.6)) else (bit1_lut[30] if b_one else bit0_lut[22]),
                    attrs=1 if (b_one and alu_active) else (0 if b_one else 2),
                )

            # Center ripple-carry / result bar right across mid_y
            ripple_col = int(clamp(ex_prog) * 4.5) if alu_active else -1
            for bi in range(4):
                rx = slice_x + 2 + bi * 2
                # Right-to-left carry ripple (LSB bit 3 first -> MSB bit 0 last)
                ripple_idx = 3 - bi
                r_one = r_bits[bi] == "1"
                if alu_active and ripple_idx == ripple_col:
                    surf.set_glyph(rx, mid_y, "█" if r_one else "▒", fg=alu_lut[-1], attrs=1)
                elif (alu_active and ripple_idx < ripple_col) or res_prog >= 0.0:
                    surf.set_glyph(
                        rx,
                        mid_y,
                        r_bits[bi],
                        fg=bit1_lut[-1] if r_one else bit0_lut[32],
                        attrs=1 if r_one else 0,
                    )
                else:
                    surf.set_glyph(rx, mid_y, "░", fg=alu_lut[14], attrs=2)
            surf.draw_text(slice_x, mid_y, "=", fg=alu_lut[38] if alu_active else ic_lut[20], bg=None, attrs=1 if alu_active else 0)

            # Live ALU status flags (Z N C V)
            flags_y = ay + ah - 3
            flags_str = f"Z{cur.zero} N{cur.neg} C{cur.carry} V{cur.ovf}"
            if slice_x + len(flags_str) < ax + aw - 2:
                fx = slice_x
                for f_ch, f_val in (("Z", cur.zero), ("N", cur.neg), ("C", cur.carry), ("V", cur.ovf)):
                    f_hi = f_val == 1 and (alu_active or res_prog >= 0.0)
                    surf.draw_text(
                        fx,
                        flags_y,
                        f"{f_ch}{f_val}",
                        fg=bit1_lut[-1] if f_hi else ic_lut[18],
                        bg=None,
                        attrs=1 if f_hi else 2,
                    )
                    fx += 3
        else:
            # Compact ALU interior
            surf.draw_text(
                ax + 3,
                mid_y,
                f"{cur.result:04b}",
                fg=alu_lut[min(alu_max, int(20 + ex_energy * (alu_max - 20)))],
                bg=None,
                attrs=1 if alu_active else 0,
            )

        # 7. L1 D-CACHE Live Lines
        if "L1 CACHE" in layout.units:
            u = layout.units["L1 CACHE"]
            c_now = cur.cache_after if phase >= 0.90 else cur.cache_before
            hit_now = res_prog >= 0.65
            row_step = 2 if u.h >= 10 else 1
            start_y = u.y + (2 if u.h >= 10 else 1)
            for ci in range(4):
                ry = start_y + ci * row_step
                if ry >= u.y + u.h - 1:
                    break
                is_hit = hit_now and ci == cur.rd
                val = c_now[ci]
                mark = "▓" if is_hit else "░"
                surf.set_glyph(u.x + 1, ry, mark, fg=bit1_lut[-1] if is_hit else trace_lut[18], attrs=1 if is_hit else 2)
                surf.draw_text(
                    u.x + 3,
                    ry,
                    f"L{ci}",
                    fg=bit1_lut[-1] if is_hit else ic_lut[26],
                    bg=None,
                    attrs=1 if is_hit else 2,
                )
                b_str = f"{val:04b}"
                for bi, ch in enumerate(b_str):
                    if u.x + 6 + bi >= u.x + u.w - 1:
                        break
                    is_one = ch == "1"
                    surf.set_glyph(
                        u.x + 6 + bi,
                        ry,
                        ch,
                        fg=bit1_lut[-1] if (is_hit and is_one) else (bit1_lut[34] if is_one else bit0_lut[22]),
                        attrs=1 if (is_hit and is_one) else (0 if is_one else 2),
                    )

        # 8. Compact bottom telemetry line
        if rows >= 14:
            telem = (
                f"PC 0x{cur.pc:02X} · {cur.op} R{cur.rd} = "
                f"{cur.val_a:04b} {_OP_SYM[cur.op]} {cur.val_b:04b} -> {cur.result:04b} "
                f"(C={cur.carry} Z={cur.zero})"
            )
            if len(telem) < cols - 4:
                tx = (cols - len(telem)) // 2
                surf.draw_text(tx, rows - 1, telem, fg=ic_lut[22], bg=None, attrs=2)
                res_tok = f"-> {cur.result:04b}"
                rpos = telem.find(res_tok)
                if rpos >= 0:
                    surf.draw_text(tx + rpos, rows - 1, res_tok, fg=bit1_lut[-1], bg=None, attrs=1)

    return _render


def main() -> None:
    """Run Live CPU Datapath & Logic Bus as a standalone terminal animation."""
    run_standalone(create_renderer, TITLE, DESCRIPTION, PALETTES)
