"""Visual Advent Calendar Reveal animation for christmas-bundle."""

from __future__ import annotations

import math
from typing import Callable

from christmas_bundle.engine import (
    SHADE_BLOCKS,
    SPARKLE_GLYPHS,
    DiffSurface,
    build_oklab_lut,
    clamp,
    ease_in_out_cubic,
    ease_out_cubic,
    hash2d,
    lerp_rgb,
    run_standalone,
    scale_rgb,
    smoothstep,
)

SLUG = "advent"
TITLE = "Visual Advent Calendar Reveal"
DESCRIPTION = (
    "Heirloom ANSI box-drawn 24-door Advent cabinet with perspective-hinged "
    "reveals, candlelit OKLab glow, Matrix snow, and 24 animated holiday icons."
)
MODALITY = "ANSI Character Art + Shaded Blocks"
PALETTES = ("heirloom", "nordic", "evergreen")

RGB = tuple[int, int, int]

# Timeline constants (seconds)
_OPEN_START = 0.25
_DOOR_STAGGER = 0.80
_DOOR_SWING_DUR = 0.65
_SPARKLE_DUR = 0.88
_HOLD_END = _OPEN_START + 23 * _DOOR_STAGGER + _DOOR_SWING_DUR + 4.00
_CLOSE_START = _HOLD_END
_CLOSE_STAGGER = 0.055
_CLOSE_DUR = 0.45
_CYCLE_DUR = _CLOSE_START + 23 * _CLOSE_STAGGER + _CLOSE_DUR + 0.65

# Semantic color palette shared across all 24 miniature holiday icons
_ICON_COLORS: dict[str, RGB] = {
    "Y": (255, 246, 178),  # Starlight buttercream
    "G": (255, 204, 68),   # Warm heirloom gold
    "A": (255, 146, 42),   # Candlelight amber
    "R": (232, 54, 62),    # Holly crimson
    "P": (255, 136, 152),  # Berry / velvet highlight
    "E": (64, 194, 98),    # Evergreen pine
    "C": (132, 232, 255),  # Ice cyan
    "W": (246, 250, 255),  # Crisp snow white
    "B": (196, 132, 76),   # Cocoa / wood / gingerbread
    "O": (238, 172, 78),   # Soft warm recess aura
}

# Theme definitions for the 3 selectable palettes
_THEMES: dict[str, dict[str, object]] = {
    "heirloom": {
        "frame_stops": [(118, 66, 36), (192, 138, 58), (255, 224, 138)],
        "trim_fg": (176, 122, 48),
        "crest_fg": (255, 222, 132),
        "sub_fg": (198, 156, 108),
        "door_stops": [(112, 30, 36), (168, 46, 50), (228, 92, 82)],
        "num_fg": (250, 224, 154),
        "num_hi": (255, 246, 206),
        "glow_stops": [(96, 38, 12), (206, 108, 28), (255, 186, 72), (255, 242, 188)],
        "snow_stops": [(72, 98, 142), (144, 182, 226), (218, 238, 255), (250, 252, 255)],
        "drift_fg": (156, 184, 218),
    },
    "nordic": {
        "frame_stops": [(76, 114, 162), (148, 190, 232), (232, 246, 255)],
        "trim_fg": (122, 162, 208),
        "crest_fg": (232, 244, 255),
        "sub_fg": (152, 186, 222),
        "door_stops": [(46, 82, 138), (74, 122, 192), (132, 182, 238)],
        "num_fg": (228, 242, 255),
        "num_hi": (255, 244, 196),
        "glow_stops": [(94, 52, 16), (208, 132, 42), (255, 202, 96), (255, 246, 208)],
        "snow_stops": [(52, 118, 152), (114, 204, 236), (198, 244, 255), (248, 252, 255)],
        "drift_fg": (164, 212, 242),
    },
    "evergreen": {
        "frame_stops": [(118, 68, 36), (198, 128, 58), (255, 212, 128)],
        "trim_fg": (154, 112, 62),
        "crest_fg": (255, 218, 134),
        "sub_fg": (158, 198, 166),
        "door_stops": [(34, 92, 54), (54, 138, 80), (96, 194, 122)],
        "num_fg": (248, 226, 152),
        "num_hi": (255, 248, 204),
        "glow_stops": [(102, 40, 14), (214, 118, 32), (255, 194, 78), (255, 244, 196)],
        "snow_stops": [(62, 116, 102), (128, 198, 178), (206, 244, 230), (246, 255, 248)],
        "drift_fg": (154, 204, 188),
    },
}

# 24 distinct animated miniature holiday ANSI icons.
# Each entry: (anim_kind, large_9x3_glyphs, large_9x3_roles, compact_6x3_glyphs, compact_6x3_roles, tiny_glyph, tiny_role)
_ICON_DEFS: tuple[
    tuple[str, tuple[str, ...], tuple[str, ...], tuple[str, ...], tuple[str, ...], str, str],
    ...,
] = (
    (
        "star",
        ("  \\ ✧ /  ", " ─  ★  ─ ", "  / | \\  "),
        ("..G.Y.G..", ".G..Y..G.", "..G.G.G.."),
        (" \\✦/  ", " ─★─  ", " /|\\  "),
        (".GYG..", ".GYG..", ".GGG.."),
        "★",
        "Y",
    ),
    (
        "pine",
        ("    ★    ", "   /▲\\   ", "  /o▓*\\  "),
        ("....Y....", "...EEE...", "..EREYR.."),
        ("  ★   ", " /▲\\  ", "/o▓*\\ "),
        ("..Y...", ".EEE..", "EREYR."),
        "▲",
        "E",
    ),
    (
        "candle",
        ("    ✧    ", "   ░▓░   ", "  ═▒█▒═  "),
        ("....Y....", "...OAO...", "..GWWWG.."),
        ("  ✧   ", " ░▓░  ", " ═█═  "),
        ("..Y...", ".OAO..", ".GWG.."),
        "i",
        "A",
    ),
    (
        "bell",
        ("   _∩_   ", "  /▒▓▒\\  ", "    o    "),
        ("...RGR...", "..GGYGG..", "....Y...."),
        (" _∩_  ", "/▒▓▒\\ ", "  o   "),
        (".RGR..", "GGYGG.", "..Y..."),
        "∩",
        "G",
    ),
    (
        "snowflake",
        ("  \\ │ /  ", "  ─ ❄ ─  ", "  / │ \\  "),
        ("..C.W.C..", "..C.W.C..", "..C.W.C.."),
        (" \\│/  ", " ─❄─  ", " /│\\  "),
        (".CWC..", ".CWC..", ".CWC.."),
        "❄",
        "C",
    ),
    (
        "gift",
        ("   ⋈_⋈   ", "  ┌─┼─┐  ", "  └─◫─┘  "),
        ("...GYG...", "..RGYGR..", "..RGRGR.."),
        ("  ⋈   ", "┌─┼─┐ ", "└─◫─┘ "),
        ("..G...", "RGYGR.", "RGRGR."),
        "◫",
        "R",
    ),
    (
        "cane",
        ("   ╭▓╮   ", "   ▒ ╵   ", "   ▓     "),
        ("...RWR...", "...W.R...", "...R....."),
        (" ╭▓╮  ", " ▒ ╵  ", " ▓    "),
        (".RWR..", ".W.R..", ".R...."),
        "J",
        "R",
    ),
    (
        "holly",
        ("  ♣ ● ♣  ", "  \\ • /  ", "   ~♣~   "),
        ("..E.R.E..", "..E.P.E..", "...EEE..."),
        (" ♣●♣  ", " \\•/  ", "  ♣   "),
        (".ERE..", ".EPE..", "..E..."),
        "♣",
        "E",
    ),
    (
        "snowman",
        ("   _▲_   ", "  (°·°)  ", "  (░▓░)  "),
        ("...RWR...", "..WWAWW..", "..WRWRW.."),
        (" _▲_  ", "(°·°) ", "(░▓░) "),
        (".RWR..", "WWAWW.", "WRWRW."),
        "°",
        "W",
    ),
    (
        "moon",
        ("  · ☾ ✦  ", "   (▒    ", "  ✧ ╰─·  "),
        ("..C.Y.Y..", "...YG....", "..C.GGY.."),
        (" ·☾✦  ", " (▒   ", " ✧╰·  "),
        (".CYY..", ".YG...", ".CGC.."),
        "☾",
        "Y",
    ),
    (
        "lantern",
        ("   ╭∩╮   ", "  │ ◈ │  ", "  ╰─═─╯  "),
        ("...GGG...", "..G.Y.G..", "..GAAAG.."),
        (" ╭∩╮  ", " │◈│  ", " ╰═╯  "),
        (".GGG..", ".GYG..", ".GAG.."),
        "◈",
        "A",
    ),
    (
        "stocking",
        ("   ▓▓▓   ", "   ▒▒▒   ", "  ╰▓▓▓┘  "),
        ("...WWW...", "...RRR...", "..RRRRR.."),
        (" ▓▓▓  ", " ▒▒   ", "╰▓▓┘  "),
        (".WWW..", ".RR...", "RRRR.."),
        "┘",
        "R",
    ),
    (
        "wreath",
        ("  ╭♣◎♣╮  ", "  │• •│  ", "  ╰─⋈─╯  "),
        ("..EEYEE..", "..EP.PE..", "..EGRGE.."),
        ("╭♣◎♣╮ ", "│• •│ ", "╰─⋈─╯ "),
        ("EEYEE.", "EP.PE.", "EGRGE."),
        "◎",
        "E",
    ),
    (
        "comet",
        (" ···══✦  ", "  ··──☄  ", "    ·✧   "),
        (".CCCGGY..", "..CCGGY..", "....CY..."),
        (" ·═✦  ", " ·─☄  ", "  ·✧  "),
        (".CGY..", ".CGY..", "..CY.."),
        "☄",
        "Y",
    ),
    (
        "mug",
        ("  ~  ∿   ", "  │▓▓├─╮ ", "  ╰──┴─╯ "),
        ("..W..W...", "..RBBBRR.", "..RRRRRR."),
        (" ~ ∿  ", "│▓├─╮ ", "╰─┴─╯ "),
        (".W.W..", "RBBBR.", "RRRRR."),
        "⊔",
        "B",
    ),
    (
        "bauble",
        ("   ╭╨╮   ", "  (✧◉▒)  ", "   ╰─╯   "),
        ("...GYG...", "..RYPRP..", "...RRR..."),
        ("  ╨   ", "(✧◉▒) ", " ╰─╯  "),
        ("..G...", "RYPRP.", ".RRR.."),
        "◉",
        "R",
    ),
    (
        "mitten",
        ("  ╭───╮  ", " ╭┤♠▓▒│  ", "  ╰▓▓▓╯  "),
        ("..RRRRR..", ".RRWRRR..", "..WWWWW.."),
        (" ╭──╮ ", "╭┤♠▒│ ", " ╰▓▓╯ "),
        (".RRRR.", "RRWRR.", ".WWWW."),
        "♠",
        "R",
    ),
    (
        "sleigh",
        ("  ✦ ╭─╮  ", "  ╰─▓▓▓╮ ", "  ═╩═══╩ "),
        ("..Y.RRR..", "..RRRRRR.", "..GGGGGG."),
        (" ✦╭─╮ ", "╰─▓▓╮ ", "═╩══╩ "),
        (".YRRR.", "RRRRR.", "GGGGG."),
        "═",
        "R",
    ),
    (
        "dove",
        ("  \\ ❦ /  ", "  ─═▓═─  ", "   · ✦   "),
        ("..C.W.C..", "..WWWWW..", "...Y.Y..."),
        (" \\❦/  ", " ─▓─  ", "  ✦   "),
        (".CWC..", ".WWW..", "..Y..."),
        "❦",
        "W",
    ),
    (
        "house",
        ("   /▲\\   ", "  /─⌂─\\  ", "  │▒█▒│  "),
        ("...RRR...", "..RRYRR..", "..BGYGB.."),
        (" /▲\\  ", "/─⌂─\\ ", "│▒█▒│ "),
        (".RRR..", "RRYRR.", "BGYGB."),
        "⌂",
        "B",
    ),
    (
        "sparkle",
        ("  · ✦ ·  ", " ✧─ + ─✧ ", "  · ✦ ·  "),
        ("..C.Y.C..", ".YG.Y.GY.", "..C.Y.C.."),
        (" ·✦·  ", "✧─+─✧ ", " ·✦·  "),
        (".CYC..", "YGYGY.", ".CYC.."),
        "✦",
        "Y",
    ),
    (
        "crystal",
        ("   /◆\\   ", "  < ❖ >  ", "   \\◆/   "),
        ("...CCC...", "..C.W.C..", "...CCC..."),
        (" /◆\\  ", " <❖>  ", " \\◆/  "),
        (".CCC..", ".CWC..", ".CCC.."),
        "❖",
        "C",
    ),
    (
        "bow",
        ("  ╭─●─╮  ", "  ╰─⋈─╯  ", "   / \\   "),
        ("..RRPRR..", "..RRGRR..", "...R.R..."),
        ("╭─●─╮ ", "╰─⋈─╯ ", " / \\  "),
        ("RRPRR.", "RRGRR.", ".R.R.."),
        "⋈",
        "R",
    ),
    (
        "grand_star",
        (" ✧ \\│/ ✧ ", " ── ★ ── ", " ✦ /│\\ ✦ "),
        (".Y.GYG.Y.", ".GG.Y.GG.", ".Y.GYG.Y."),
        ("✧\\│/✧ ", "──★── ", "✦/│\\✦ "),
        ("YGYGY.", "GGYGG.", "YGYGY."),
        "★",
        "Y",
    ),
)

_SNOW_HEADS = ("❄", "*", "✦", "✧")
_SPARK_BURST_GLYPHS = ("✦", "✧", "+", "·")


def _build_layout(cols: int, rows: int) -> dict[str, int]:
    """Compute responsive cabinet and 6x4 door geometry for the current viewport."""
    if cols >= 92 and rows >= 30:
        door_w, door_h, gap_x, gap_y, pad_x, pad_y, mode = 11, 5, 1, 1, 3, 2, 2
    elif cols >= 66 and rows >= 22:
        door_w, door_h, gap_x, gap_y, pad_x, pad_y, mode = 8, 3, 1, 1, 2, 1, 1
    elif cols >= 42 and rows >= 16:
        door_w, door_h, gap_x, gap_y, pad_x, pad_y, mode = 6, 3, 0, 0, 1, 1, 1
    else:
        door_w = max(4, (cols - 4) // 6)
        door_h = 3 if rows >= 15 else 2
        gap_x, gap_y, pad_x, pad_y, mode = 0, 0, 1, 1, 0

    cab_w = 6 * door_w + 5 * gap_x + 2 * pad_x
    cab_h = 4 * door_h + 3 * gap_y + 2 * pad_y
    cab_x = max(0, (cols - cab_w) // 2)
    # Leave room at top for header crest (1-2 rows) and snow drift below
    top_space = rows - cab_h
    cab_y = max(1 if rows >= 18 else 0, (top_space // 2) + (1 if top_space >= 5 else 0))
    if cab_y + cab_h >= rows and rows > cab_h:
        cab_y = rows - cab_h - 1

    return {
        "cols": cols,
        "rows": rows,
        "door_w": door_w,
        "door_h": door_h,
        "gap_x": gap_x,
        "gap_y": gap_y,
        "pad_x": pad_x,
        "pad_y": pad_y,
        "cab_w": cab_w,
        "cab_h": cab_h,
        "cab_x": cab_x,
        "cab_y": cab_y,
        "mode": mode,
    }


def _door_open_amount(idx: int, tc: float) -> tuple[float, float]:
    """Return (open_amount in [0, 1], age_since_open_start) for door idx (0..23)."""
    t_open = _OPEN_START + idx * _DOOR_STAGGER
    t_close = _CLOSE_START + idx * _CLOSE_STAGGER

    if tc < t_open:
        return 0.0, -1.0
    if tc < t_open + _DOOR_SWING_DUR:
        u = (tc - t_open) / _DOOR_SWING_DUR
        return ease_in_out_cubic(u), tc - t_open
    if tc < t_close:
        return 1.0, tc - t_open
    if tc < t_close + _CLOSE_DUR:
        u = (tc - t_close) / _CLOSE_DUR
        return 1.0 - ease_in_out_cubic(u), -1.0
    return 0.0, -1.0


def _draw_animated_icon(
    surf: DiffSurface,
    idx: int,
    dx: int,
    dy: int,
    dw: int,
    dh: int,
    mode: int,
    t: float,
    reveal: float,
    glow_lut: list[RGB],
) -> None:
    """Render the glowing alcove and animated miniature holiday icon inside an open door."""
    kind, l_glyphs, l_roles, c_glyphs, c_roles, tiny_g, tiny_r = _ICON_DEFS[idx]
    is_grand = idx == 23
    glow_max = len(glow_lut) - 1

    # Subtle pulsing warmth for the glowing recess
    pulse = 0.5 + 0.5 * math.sin(t * (3.0 if is_grand else 1.8) + idx * 0.7)
    aura_idx = int(clamp(0.28 + 0.35 * pulse + (0.20 if is_grand else 0.0)) * glow_max)
    aura_fg = glow_lut[aura_idx]
    aura_attrs = 1 if (is_grand and pulse > 0.65) else (0 if pulse > 0.45 or is_grand else 2)

    if mode == 2:
        # 11x5 door: draw glowing ░/▒ alcove border on rows 0 & 4 and edge cols
        for x in range(dx, dx + dw):
            edge_ch = "▒" if (is_grand and ((x + int(t * 4)) & 1 == 0)) else "░"
            if x == dx:
                surf.set_glyph(x, dy, "╭" if is_grand else "░", fg=aura_fg, attrs=aura_attrs)
                surf.set_glyph(x, dy + dh - 1, "╰" if is_grand else "░", fg=aura_fg, attrs=aura_attrs)
            elif x == dx + dw - 1:
                surf.set_glyph(x, dy, "╮" if is_grand else "░", fg=aura_fg, attrs=aura_attrs)
                surf.set_glyph(x, dy + dh - 1, "╯" if is_grand else "░", fg=aura_fg, attrs=aura_attrs)
            elif (x - dx) in (1, dw - 2) or is_grand:
                surf.set_glyph(x, dy, edge_ch, fg=aura_fg, attrs=aura_attrs)
                surf.set_glyph(x, dy + dh - 1, edge_ch, fg=aura_fg, attrs=aura_attrs)
            elif is_grand or ((x - dx) == dw // 2):
                spark = SPARKLE_GLYPHS[int(t * 4 + x) % len(SPARKLE_GLYPHS)] if is_grand else "·"
                surf.set_glyph(x, dy, spark, fg=aura_fg, attrs=2)
                surf.set_glyph(x, dy + dh - 1, spark, fg=aura_fg, attrs=2)
        for ry in range(dy + 1, dy + dh - 1):
            surf.set_glyph(dx, ry, "▒" if is_grand else "░", fg=aura_fg, attrs=aura_attrs)
            surf.set_glyph(dx + dw - 1, ry, "▒" if is_grand else "░", fg=aura_fg, attrs=aura_attrs)
        ix, iy, iw, ih = dx + 1, dy + 1, 9, 3
        glyph_rows, role_rows = l_glyphs, l_roles
    elif mode == 1 and dh >= 3 and dw >= 8:
        # 8x3 door: left/right ░ glow margins, 6x3 icon canvas in center
        for ry in range(dy, dy + dh):
            ch = "▒" if is_grand and (ry == dy + 1) else "░"
            surf.set_glyph(dx, ry, ch, fg=aura_fg, attrs=aura_attrs)
            surf.set_glyph(dx + dw - 1, ry, ch, fg=aura_fg, attrs=aura_attrs)
        ix, iy, iw, ih = dx + 1, dy, 6, 3
        glyph_rows, role_rows = c_glyphs, c_roles
    elif dh >= 3 and dw >= 6:
        # Tight 6x3 door: direct 6x3 icon canvas
        ix, iy, iw, ih = dx, dy, 6, 3
        glyph_rows, role_rows = c_glyphs, c_roles
    else:
        # Micro fallback
        fg = _ICON_COLORS.get(tiny_r, (255, 224, 140))
        surf.set_glyph(dx + dw // 2, dy + dh // 2, tiny_g, fg=fg, attrs=1)
        return

    if reveal < 0.28:
        return

    # Animated phase clocks (quantized cleanly so steady-state diff bytes stay compact)
    step4 = int(t * 4.5 + idx * 0.6) % 4
    step3 = int(t * 3.6 + idx * 0.8) % 3
    step2 = int(t * 2.5 + idx * 0.5) & 1
    bright_mix = clamp((reveal - 0.25) / 0.55)

    for ry in range(ih):
        grow = glyph_rows[ry]
        rrow = role_rows[ry]
        for rx in range(iw):
            ch = grow[rx]
            role = rrow[rx]
            if ch == " " or role == ".":
                continue

            fg = _ICON_COLORS.get(role, (255, 224, 140))
            attrs = 1 if role in ("Y", "G", "A", "W") else 0

            # Per-icon subtle live animation
            if kind == "star":
                if ch in ("✧", "✦"):
                    ch = ("✦", "✧", "*", "+")[step4]
                elif ch == "★":
                    attrs = 1 if step2 == 0 else 0
            elif kind == "pine":
                if ch in ("o", "*"):
                    palette_cycle = ("R", "C", "Y", "G")
                    fg = _ICON_COLORS[palette_cycle[(step4 + rx) % 4]]
                    attrs = 1 if ((step4 + rx) & 1) == 0 else 0
                elif ch == "★":
                    fg = _ICON_COLORS["Y" if step2 == 0 else "G"]
                    attrs = 1
            elif kind == "candle":
                if ry == 0 and ch == "✧":
                    ch = ("✧", "✦", "^", "*")[step4]
                    fg = _ICON_COLORS["Y" if step2 == 0 else "A"]
                    attrs = 1
                elif ch == "░":
                    attrs = 2 if step2 else 0
            elif kind == "bell":
                if ry == 2 and ch == "o":
                    shift = (-1, 0, 1, 0)[step4]
                    if shift != 0:
                        surf.set_glyph(ix + rx + shift, iy + ry, "o", fg=_ICON_COLORS["Y"], attrs=1)
                        continue
            elif kind == "snowflake":
                if ch == "❄":
                    ch = ("❄", "❅", "❆")[step3]
                    attrs = 1
                elif ch in ("\\", "/", "│", "─"):
                    attrs = 1 if ((step4 + rx + ry) & 1) == 0 else 0
            elif kind == "gift":
                if ch == "⋈":
                    fg = _ICON_COLORS["Y" if step2 == 0 else "G"]
                    attrs = 1
            elif kind == "cane":
                if ch in ("▓", "▒"):
                    is_red = ((ry + step3) & 1) == 0
                    fg = _ICON_COLORS["R" if is_red else "W"]
                    attrs = 1 if not is_red else 0
            elif kind == "holly":
                if ch in ("●", "•"):
                    fg = _ICON_COLORS["P" if ((step4 + rx) & 1) == 0 else "R"]
                    attrs = 1
            elif kind == "snowman":
                if ry == 2 and ch == "▓":
                    fg = _ICON_COLORS["R" if step2 == 0 else "G"]
                elif ry == 1 and ch == "·":
                    fg = _ICON_COLORS["A" if step2 == 0 else "Y"]
            elif kind == "moon":
                if ch in ("✦", "✧", "·"):
                    ch = ("✦", "✧", "·")[(step3 + ry) % 3]
                    attrs = 1 if ch == "✦" else 2
            elif kind == "lantern":
                if ch == "◈":
                    ch = ("◈", "❖", "✦")[step3]
                    fg = _ICON_COLORS["Y" if step2 == 0 else "A"]
                    attrs = 1
            elif kind == "stocking":
                if ry == 0:
                    attrs = 1
                elif ry == 2 and rx == (iw // 2):
                    attrs = 1 if step2 == 0 else 0
            elif kind == "wreath":
                if ch in ("•", "◎"):
                    fg = _ICON_COLORS["Y" if ((step4 + rx) & 1) == 0 else "R"]
                    attrs = 1
            elif kind == "comet":
                if ch in ("·", "─", "═"):
                    attrs = 1 if ((rx + step4) % 3 == 0) else 2
                elif ch in ("☄", "✦", "✧"):
                    attrs = 1
            elif kind == "mug":
                if ry == 0 and ch in ("~", "∿"):
                    ch = ("~", "∿", "·")[(step3 + rx) % 3]
                    attrs = 2 if step2 else 0
            elif kind == "bauble":
                if ch in ("✧", "◉"):
                    fg = _ICON_COLORS["Y" if (ch == "✧" and step2 == 0) else ("P" if ch == "◉" and step2 else role)]
                    attrs = 1
            elif kind == "mitten":
                if ch == "♠":
                    fg = _ICON_COLORS["W" if step2 == 0 else "C"]
                    attrs = 1
            elif kind == "sleigh":
                if ch == "✦":
                    ch = ("✦", "✧", "·")[step3]
                    attrs = 1
            elif kind == "dove":
                if ry == 0 and ch in ("\\", "/"):
                    ch = ("\\", "/")[(rx > iw // 2) ^ step2] if step2 == 0 else "~"
                    attrs = 1
            elif kind == "house":
                if ch == "█":
                    fg = _ICON_COLORS["Y" if step2 == 0 else "A"]
                    attrs = 1
            elif kind == "sparkle":
                if ch in ("✦", "✧", "+"):
                    ch = ("✦", "✧", "+", "*")[((step4 + rx + ry) % 4)]
                    attrs = 1
            elif kind == "crystal":
                if ch in ("❖", "◆"):
                    fg = _ICON_COLORS["W" if ((step3 + ry) == 2) else "C"]
                    attrs = 1
            elif kind == "bow":
                if ch in ("●", "⋈"):
                    fg = _ICON_COLORS["Y" if (ch == "⋈" and step2 == 0) else "P"]
                    attrs = 1
            elif kind == "grand_star":
                if ch in ("✦", "✧"):
                    ch = ("✦", "✧", "*", "+")[(step4 + rx + ry) % 4]
                    attrs = 1
                elif ch == "★":
                    fg = _ICON_COLORS["Y"]
                    attrs = 1
                elif ch in ("\\", "/", "│", "─"):
                    fg = _ICON_COLORS["Y" if ((step4 + rx + ry) & 1) == 0 else "G"]
                    attrs = 1 if ((step4 + rx + ry) & 1) == 0 else 0

            if bright_mix < 1.0:
                fg = lerp_rgb(glow_lut[int(glow_max * 0.5)], fg, bright_mix)
            surf.set_glyph(ix + rx, iy + ry, ch, fg=fg, attrs=attrs)


def _draw_door(
    surf: DiffSurface,
    idx: int,
    dx: int,
    dy: int,
    dw: int,
    dh: int,
    mode: int,
    t: float,
    tc: float,
    is_next: bool,
    door_lut: list[RGB],
    glow_lut: list[RGB],
    num_fg: RGB,
    num_hi: RGB,
) -> None:
    """Draw a closed, shimmering, foreshortening-hinged, or open Advent door."""
    open_amt, age = _door_open_amount(idx, tc)
    label = f"{idx + 1:02d}"
    door_mid = door_lut[len(door_lut) // 2]
    door_dark = door_lut[0]
    door_bright = door_lut[-1]
    glow_mid = glow_lut[len(glow_lut) // 2]
    glow_bright = glow_lut[-1]

    # Case 1: Fully closed door
    if open_amt <= 0.01:
        shimmer = 0.0
        if is_next:
            shimmer = 0.5 + 0.5 * math.sin(t * 5.2)
        border_fg = lerp_rgb(door_mid, door_bright, 0.35 + 0.65 * shimmer) if is_next else door_mid
        border_attrs = 1 if (is_next and shimmer > 0.55) else 0
        surf.draw_box(dx, dy, dw, dh, fg=border_fg, bg=None, attrs=border_attrs, style="single")

        # Subtle corner filigree & number
        if dh >= 5 and dw >= 10:
            filigree = "✧" if (is_next and shimmer > 0.72) else "·"
            fil_fg = num_hi if is_next else door_bright
            surf.set_glyph(dx + 2, dy + 1, filigree, fg=fil_fg, attrs=2 if not is_next else 0)
            surf.set_glyph(dx + dw - 3, dy + 1, filigree, fg=fil_fg, attrs=2 if not is_next else 0)
            surf.set_glyph(dx + 2, dy + dh - 2, "░", fg=door_dark, attrs=2)
            surf.set_glyph(dx + dw - 3, dy + dh - 2, "░", fg=door_dark, attrs=2)

        num_x = dx + (dw - 2) // 2
        num_y = dy + dh // 2
        n_fg = lerp_rgb(num_fg, num_hi, shimmer) if is_next else num_fg
        surf.draw_text(num_x, num_y, label, fg=n_fg, bg=None, attrs=1 if is_next else 0)

        # Brass latch knob on right interior edge
        if dw >= 7 and dh >= 3:
            knob = "✦" if (is_next and shimmer > 0.68) else "•"
            surf.set_glyph(dx + dw - 2, num_y, knob, fg=num_hi if is_next else door_bright, attrs=1 if is_next else 2)
        return

    # Case 2: Swinging open (perspective foreshortening around left hinge)
    if open_amt < 0.99:
        cos_a = math.cos(open_amt * math.pi * 0.5)
        leaf_w = max(0, int(round(dw * cos_a)))

        # Draw revealed glowing interior behind the swinging leaf
        _draw_animated_icon(surf, idx, dx, dy, dw, dh, mode, t, open_amt, glow_lut)

        # Overlay foreshortened 3D swinging door leaf on the left [dx .. dx + leaf_w - 1]
        if leaf_w >= 4:
            surf.draw_box(dx, dy, leaf_w, dh, fg=door_bright, bg=None, attrs=0, style="single")
            # Thick 3D vertical edge on right side of foreshortened leaf
            edge_ch = "▓" if leaf_w >= 6 else "▒"
            for ry in range(dy + 1, dy + dh - 1):
                surf.set_glyph(dx + leaf_w - 1, ry, edge_ch, fg=door_bright, attrs=1)
            if leaf_w >= 6:
                surf.draw_text(dx + (leaf_w - 2) // 2, dy + dh // 2, label, fg=num_fg, bg=None, attrs=0)
        elif leaf_w == 3:
            for ry in range(dy, dy + dh):
                surf.set_glyph(dx, ry, "█", fg=door_mid, attrs=0)
                surf.set_glyph(dx + 1, ry, "▓", fg=door_bright, attrs=1)
                surf.set_glyph(dx + 2, ry, "▒", fg=glow_mid, attrs=0)
        elif leaf_w == 2:
            for ry in range(dy, dy + dh):
                surf.set_glyph(dx, ry, "▓", fg=door_bright, attrs=1)
                surf.set_glyph(dx + 1, ry, "░", fg=glow_mid, attrs=0)
        elif leaf_w == 1:
            for ry in range(dy, dy + dh):
                surf.set_glyph(dx, ry, "▒", fg=door_bright, attrs=1)
    else:
        # Case 3: Fully open door
        _draw_animated_icon(surf, idx, dx, dy, dw, dh, mode, t, 1.0, glow_lut)

    # Short ASCII sparkle burst around newly opened door perimeter
    if 0.18 <= age <= _SPARKLE_DUR:
        u = (age - 0.18) / (_SPARKLE_DUR - 0.18)
        fade = 1.0 - ease_out_cubic(u)
        if fade > 0.12:
            cx = dx + dw * 0.5
            cy = dy + dh * 0.5
            max_r = (dw * 0.48) + 1.5
            rad = (0.45 + 0.75 * ease_out_cubic(u)) * max_r
            sp_fg = lerp_rgb(glow_mid, glow_bright, fade)
            sp_attrs = 1 if fade > 0.55 else (0 if fade > 0.28 else 2)
            for k in range(6):
                ang = k * (math.pi / 3.0) + idx * 0.45 + u * 0.7
                sx = int(round(cx + math.cos(ang) * rad))
                sy = int(round(cy + math.sin(ang) * (rad * 0.55)))
                # Keep burst just around the door perimeter / gap so neighboring icons stay clean
                if dx - 1 <= sx <= dx + dw and dy - 1 <= sy <= dy + dh:
                    if not (dx + 1 <= sx <= dx + dw - 2 and dy + 1 <= sy <= dy + dh - 2):
                        g = _SPARK_BURST_GLYPHS[(k + int(u * 4)) % len(_SPARK_BURST_GLYPHS)]
                        surf.set_glyph(sx, sy, g, fg=sp_fg, attrs=sp_attrs)


def create_renderer(palette: str = PALETTES[0]) -> Callable[[DiffSurface, float, float], None]:
    """Build the Advent Calendar renderer bound to the selected palette."""
    theme = _THEMES.get(palette, _THEMES[PALETTES[0]])

    frame_lut = build_oklab_lut(theme["frame_stops"], size=48)  # type: ignore[arg-type]
    door_lut = build_oklab_lut(theme["door_stops"], size=48)    # type: ignore[arg-type]
    glow_lut = build_oklab_lut(theme["glow_stops"], size=48)    # type: ignore[arg-type]
    snow_lut = build_oklab_lut(theme["snow_stops"], size=48)    # type: ignore[arg-type]

    trim_fg: RGB = theme["trim_fg"]    # type: ignore[assignment]
    crest_fg: RGB = theme["crest_fg"]  # type: ignore[assignment]
    sub_fg: RGB = theme["sub_fg"]      # type: ignore[assignment]
    num_fg: RGB = theme["num_fg"]      # type: ignore[assignment]
    num_hi: RGB = theme["num_hi"]      # type: ignore[assignment]
    drift_fg: RGB = theme["drift_fg"]  # type: ignore[assignment]

    frame_mid = frame_lut[len(frame_lut) // 2]
    frame_hi = frame_lut[-1]
    snow_head_fg = snow_lut[-1]
    snow_mid_fg = snow_lut[int(len(snow_lut) * 0.62)]
    snow_dim_fg = snow_lut[int(len(snow_lut) * 0.22)]

    cached_layout: dict[str, int] = {}

    def _render(surf: DiffSurface, t: float, _dt: float) -> None:
        surf.clear_back(bg=None)
        cols, rows = surf.cols, surf.rows

        if cached_layout.get("cols") != cols or cached_layout.get("rows") != rows:
            cached_layout.clear()
            cached_layout.update(_build_layout(cols, rows))

        L = cached_layout
        cab_x, cab_y, cab_w, cab_h = L["cab_x"], L["cab_y"], L["cab_w"], L["cab_h"]
        door_w, door_h = L["door_w"], L["door_h"]
        gap_x, gap_y = L["gap_x"], L["gap_y"]
        pad_x, pad_y = L["pad_x"], L["pad_y"]
        mode = L["mode"]

        cab_x1 = cab_x + cab_w - 1
        cab_y1 = cab_y + cab_h - 1
        tc = t % _CYCLE_DUR

        # ------------------------------------------------------------------
        # Layer 1: Gentle Matrix-style falling snow in the open bg=None sky
        # ------------------------------------------------------------------
        snow_tick = int(t * 2.5)
        for x in range(0, cols):
            in_cab_x = cab_x - 1 <= x <= cab_x1 + 1
            # Sparse deterministic snow columns
            if hash2d(x, 11, 7) < (0.72 if in_cab_x else 0.58):
                continue
            speed = 2.6 + hash2d(x, 23, 13) * 3.4
            trail_len = 2.4 + hash2d(x, 37, 17) * 2.6
            phase = hash2d(x, 59, 19) * (rows + trail_len)
            head_y = (phase + t * speed) % (rows + trail_len)
            sway = int(round(math.sin(t * 0.9 + x * 0.5) * 0.65))
            sx = x + sway
            if not (0 <= sx < cols):
                continue

            for y in range(0, rows):
                # Never overwrite cabinet interior or header crest row
                if cab_x - 1 <= sx <= cab_x1 + 1 and cab_y - 1 <= y <= cab_y1:
                    continue
                if cab_y >= 1 and y == cab_y - 1 and cab_x <= sx <= cab_x1:
                    continue
                dist = head_y - y
                if dist < 0.0 or dist > trail_len:
                    continue
                energy = 1.0 - dist / trail_len
                if dist < 1.0:
                    glyph = _SNOW_HEADS[int(hash2d(x, y, snow_tick // 3) * len(_SNOW_HEADS))]
                    surf.set_glyph(sx, y, glyph, fg=snow_head_fg, attrs=1 if energy > 0.85 else 0)
                elif energy > 0.42:
                    surf.set_glyph(sx, y, "·", fg=snow_mid_fg, attrs=0)
                else:
                    surf.set_glyph(sx, y, ".", fg=snow_dim_fg, attrs=2)

        # Gentle curved snowdrift along bottom margin beneath cabinet
        drift_y = cab_y1 + 2
        if drift_y < rows:
            for x in range(max(1, cab_x - 6), min(cols - 1, cab_x1 + 7)):
                rel = abs((x - (cab_x + cab_w * 0.5)) / max(1.0, cab_w * 0.6))
                if rel < 1.0 and hash2d(x, drift_y, 41) > rel * 0.55:
                    ch = "░" if rel < 0.45 else ("~" if (x & 1) == 0 else "_")
                    surf.set_glyph(x, drift_y, ch, fg=drift_fg, attrs=2)

        # ------------------------------------------------------------------
        # Layer 2: Double-line Heirloom Cabinet Frame & Carved ░/▒ Trim
        # ------------------------------------------------------------------
        surf.draw_box(cab_x, cab_y, cab_w, cab_h, fg=frame_mid, bg=None, attrs=0, style="double")
        # Bold brass corner joints
        for cx, cy in ((cab_x, cab_y), (cab_x1, cab_y), (cab_x, cab_y1), (cab_x1, cab_y1)):
            corner_ch = surf.back[cy][cx][0]
            surf.set_glyph(cx, cy, corner_ch, fg=frame_hi, attrs=1)

        # Cabinet plinth feet along bottom exterior if room
        if cab_y1 + 1 < rows:
            foot_l = cab_x + 3
            foot_r = cab_x1 - 3
            if foot_r > foot_l + 4:
                surf.draw_text(foot_l - 1, cab_y + cab_h, "╚╩╝", fg=frame_mid, bg=None, attrs=0)
                surf.draw_text(foot_r - 1, cab_y + cab_h, "╚╩╝", fg=frame_mid, bg=None, attrs=0)

        # Subtle carved ░ / ▒ trim pilasters inside cabinet borders
        if pad_x >= 2:
            for ry in range(cab_y + 1, cab_y1):
                trim_ch = "▒" if ((ry - cab_y) % 4 == 0) else "░"
                surf.set_glyph(cab_x + 1, ry, trim_ch, fg=trim_fg, attrs=2)
                surf.set_glyph(cab_x1 - 1, ry, trim_ch, fg=trim_fg, attrs=2)
        if pad_y >= 2:
            for rx in range(cab_x + 2, cab_x1 - 1):
                trim_ch = "·" if ((rx - cab_x) % 4 == 0) else "░"
                surf.set_glyph(rx, cab_y + 1, trim_ch, fg=trim_fg, attrs=2)
                surf.set_glyph(rx, cab_y1 - 1, trim_ch, fg=trim_fg, attrs=2)

        # ------------------------------------------------------------------
        # Layer 3: Festive Header Crest & Day Progress Plaque
        # ------------------------------------------------------------------
        opened_count = 0
        next_idx = -1
        for i in range(24):
            oa, _ = _door_open_amount(i, tc)
            if oa > 0.5:
                opened_count += 1
            elif next_idx == -1 and oa <= 0.01 and tc < _CLOSE_START:
                next_idx = i

        twinkle = int(t * 3.0) & 1
        star_l = "✦" if twinkle == 0 else "✧"
        star_r = "✧" if twinkle == 0 else "✦"
        if cab_y >= 1:
            if cab_w >= 54:
                crest = f"{star_l} *  A D V E N T   C A L E N D A R  * {star_r}"
            else:
                crest = f"{star_l} * ADVENT * {star_r}"
            crest_x = cab_x + (cab_w - len(crest)) // 2
            surf.draw_text(crest_x, cab_y - 1, crest, fg=crest_fg, bg=None, attrs=1)

        plaque = f"╡ ✦ 24 DAYS · {opened_count:02d}/24 ✦ ╞"
        if len(plaque) + 6 <= cab_w:
            px = cab_x + (cab_w - len(plaque)) // 2
            surf.draw_text(px, cab_y, plaque, fg=sub_fg, bg=None, attrs=1)
        elif cab_w >= 20:
            mini_p = f"╡ {opened_count:02d}/24 ╞"
            surf.draw_text(cab_x + (cab_w - len(mini_p)) // 2, cab_y, mini_p, fg=sub_fg, bg=None, attrs=1)

        # ------------------------------------------------------------------
        # Layer 4: 6x4 Grid of 24 Doors
        # ------------------------------------------------------------------
        start_x = cab_x + pad_x
        start_y = cab_y + pad_y
        for row_i in range(4):
            dy = start_y + row_i * (door_h + gap_y)
            for col_i in range(6):
                idx = row_i * 6 + col_i
                dx = start_x + col_i * (door_w + gap_x)
                _draw_door(
                    surf=surf,
                    idx=idx,
                    dx=dx,
                    dy=dy,
                    dw=door_w,
                    dh=door_h,
                    mode=mode,
                    t=t,
                    tc=tc,
                    is_next=(idx == next_idx),
                    door_lut=door_lut,
                    glow_lut=glow_lut,
                    num_fg=num_fg,
                    num_hi=num_hi,
                )

    return _render


def main() -> None:
    """CLI entry point for standalone Advent Calendar execution."""
    run_standalone(create_renderer, TITLE, DESCRIPTION, PALETTES)
