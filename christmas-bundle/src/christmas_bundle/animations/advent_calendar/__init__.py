"""Visual Advent Calendar Reveal animation for christmas-bundle."""

from __future__ import annotations

import math
from typing import Callable

from christmas_bundle.engine import (
    SPARKLE_GLYPHS,
    DiffSurface,
    build_oklab_lut,
    clamp,
    ease_in_out_cubic,
    ease_out_cubic,
    hash2d,
    lerp_rgb,
    run_standalone,
)

SLUG = "advent"
TITLE = "Visual Advent Calendar Reveal"
DESCRIPTION = (
    "Grand Alpine chalet 24-door Advent cabinet with draping Christmas string lights, "
    "animated surrounding presents, snow-capped roof, and 24 high-detail animated gifts."
)
MODALITY = "ANSI Character Art + Shaded Blocks"
PALETTES = ("heirloom", "nordic", "evergreen")

RGB = tuple[int, int, int]

# Timeline constants (seconds)
_OPEN_START = 0.25
_DOOR_STAGGER = 0.80
_DOOR_SWING_DUR = 0.65
_SPARKLE_DUR = 0.92
_HOLD_END = _OPEN_START + 23 * _DOOR_STAGGER + _DOOR_SWING_DUR + 4.20
_CLOSE_START = _HOLD_END
_CLOSE_STAGGER = 0.055
_CLOSE_DUR = 0.45
_CYCLE_DUR = _CLOSE_START + 23 * _CLOSE_STAGGER + _CLOSE_DUR + 0.65

# Semantic color palette shared across all 24 miniature holiday icons
_ICON_COLORS: dict[str, RGB] = {
    "Y": (255, 246, 178),  # Starlight buttercream
    "G": (255, 206, 74),   # Warm heirloom gold
    "A": (255, 148, 46),   # Candlelight amber
    "R": (236, 58, 68),    # Holly crimson
    "P": (255, 142, 160),  # Berry / velvet highlight
    "E": (68, 202, 104),   # Evergreen pine
    "C": (136, 236, 255),  # Ice cyan
    "W": (246, 250, 255),  # Crisp snow white
    "B": (202, 138, 82),   # Cocoa / wood / gingerbread
    "O": (238, 176, 84),   # Soft warm recess aura
}

# Theme definitions for the 3 selectable palettes
_THEMES: dict[str, dict[str, object]] = {
    "heirloom": {
        "frame_stops": [(118, 66, 36), (198, 142, 62), (255, 228, 144)],
        "wood_fg": (142, 86, 46),
        "trim_fg": (182, 128, 54),
        "mullion_fg": (124, 78, 40),
        "crest_fg": (255, 226, 138),
        "sub_fg": (212, 170, 118),
        "door_stops": [(116, 32, 38), (174, 48, 54), (236, 98, 88)],
        "num_fg": (252, 228, 160),
        "num_hi": (255, 248, 212),
        "glow_stops": [(98, 40, 14), (212, 114, 32), (255, 192, 78), (255, 244, 194)],
        "pine_stops": [(28, 84, 48), (52, 150, 82), (108, 212, 128)],
        "snow_stops": [(76, 104, 148), (150, 188, 232), (222, 240, 255), (250, 252, 255)],
        "drift_fg": (170, 198, 230),
        "fairy_colors": [(255, 232, 110), (246, 68, 78), (74, 216, 118), (118, 228, 255), (255, 164, 58)],
    },
    "nordic": {
        "frame_stops": [(78, 116, 166), (152, 194, 236), (234, 248, 255)],
        "wood_fg": (94, 128, 174),
        "trim_fg": (128, 168, 214),
        "mullion_fg": (76, 108, 152),
        "crest_fg": (236, 246, 255),
        "sub_fg": (162, 196, 232),
        "door_stops": [(48, 86, 144), (78, 128, 198), (138, 188, 244)],
        "num_fg": (232, 244, 255),
        "num_hi": (255, 246, 200),
        "glow_stops": [(94, 54, 18), (212, 136, 46), (255, 206, 102), (255, 248, 214)],
        "pine_stops": [(38, 96, 104), (72, 158, 168), (144, 222, 232)],
        "snow_stops": [(56, 122, 158), (120, 208, 240), (204, 246, 255), (248, 252, 255)],
        "drift_fg": (174, 220, 246),
        "fairy_colors": [(255, 242, 176), (124, 226, 255), (236, 246, 255), (156, 196, 255), (255, 188, 118)],
    },
    "evergreen": {
        "frame_stops": [(118, 68, 36), (202, 132, 62), (255, 216, 132)],
        "wood_fg": (132, 82, 46),
        "trim_fg": (158, 118, 66),
        "mullion_fg": (96, 84, 52),
        "crest_fg": (255, 222, 138),
        "sub_fg": (164, 206, 174),
        "door_stops": [(36, 96, 56), (58, 144, 84), (102, 202, 128)],
        "num_fg": (250, 228, 156),
        "num_hi": (255, 248, 208),
        "glow_stops": [(104, 42, 16), (218, 122, 36), (255, 198, 82), (255, 246, 200)],
        "pine_stops": [(26, 86, 46), (48, 156, 78), (112, 222, 128)],
        "snow_stops": [(66, 120, 106), (134, 204, 184), (210, 246, 234), (248, 255, 250)],
        "drift_fg": (164, 212, 196),
        "fairy_colors": [(255, 226, 104), (240, 66, 74), (255, 246, 212), (92, 224, 132), (255, 156, 58)],
    },
}

# 24 high-detail 13x5 animated holiday gift icons for XL / XXL doors (door_w >= 15, door_h >= 6)
_XL_ICON_DEFS: tuple[tuple[tuple[str, ...], tuple[str, ...]], ...] = (
    # 01: Radiant Bethlehem Star
    (
        ("   ·  │  ·   ", "  ✧ \\ ✦ / ✧  ", " ── ✦ ★ ✦ ── ", "  ✧ / ✦ \\ ✧  ", "   ·  │  ·   "),
        ("...C..G..C...", "..Y.G.Y.G.Y..", ".GG.Y.Y.Y.GG.", "..Y.G.Y.G.Y..", "...C..G..C..."),
    ),
    # 02: Decorated Evergreen Tree with Presents
    (
        ("      ★      ", "    /o▲*\\    ", "   /•▓~▓o\\   ", "  /o▓*▓•▓*\\  ", "  ◫  ░║░  ◫  "),
        ("......Y......", "....EREYR....", "...ECEGECE...", "..EREYRECRE..", "..R..GBG..G.."),
    ),
    # 03: Dripping Heirloom Pillar Candle
    (
        ("    · ✧ ·    ", "    ░▒▓▒░    ", "    │▓▓▓│    ", "   ╭│░▓▓│╮   ", "  ═╧═════╧═  "),
        ("....O.Y.O....", "....OAAAO....", "....WWWWW....", "...GWWWWWG...", "..GGGGGGGGG.."),
    ),
    # 04: Twin Jingle Bells with Crimson Ribbon & Chimes
    (
        ("  ♪ ╭⋈_⋈╮ ♫  ", "   /▒▓▒▓▒\\   ", "  /▓▓▒▓▒▓▓\\  ", "  ╰═══o═══╯  ", "     ·✧·     "),
        ("..Y.GRYRG.Y..", "...GGGYGGG...", "..GGGYGYGGG..", "..GGGGYGGGG..", ".....CYC....."),
    ),
    # 05: Crystalline Fractal Snowflake
    (
        ("  ✧ \\ │ / ✧  ", "   ╲ ╲│╱ ╱   ", " ──══ ❄ ══── ", "   ╱ ╱│╲ ╲   ", "  ✧ / │ \\ ✧  "),
        ("..Y.C.W.C.Y..", "...C.CWC.C...", ".CCWW.W.WWCC.", "...C.CWC.C...", "..Y.C.W.C.Y.."),
    ),
    # 06: Plush Silk-Bowed Gift Box
    (
        ("   ╭─⋈_⋈─╮   ", "  ┌───┼───┐  ", "  │▒░▒│▒░▒│  ", "  ├───┼───┤  ", "  └───◫───┘  "),
        ("...GGGYGGG...", "..RRRRGRRRR..", "..RPPPGPPPR..", "..GGGGYGGGG..", "..RRRRGRRRR.."),
    ),
    # 07: Striped Peppermint Candy Cane with Holly
    (
        ("    ╭▓▓▓╮    ", "   ╭▒   ▓╮   ", "   ▓♣●  ╵    ", "   ▒         ", "   ▓·        "),
        ("....RWRWR....", "...RW...RW...", "...WER..R....", "...W.........", "...RC........"),
    ),
    # 08: Sculpted Holly Leaves & Glossy Berries
    (
        ("   ♣ ╭●╮ ♣   ", "  ♣╱•●◉●•╲♣  ", "   ╲♣╰●╯♣╱   ", "    ~♣~♣~    ", "     ·✧·     "),
        ("...E.ERE.E...", "..EEPRPRPEE..", "...EEEREEE...", "....EEEEE....", ".....CYC....."),
    ),
    # 09: Festive Snowman with Top Hat & Scarf
    (
        ("    ┌───┐    ", "   ═╧═══╧═   ", "    (°·°)    ", "  ╲╭(═▓═)╮╱  ", "   (░▒•▒░)   "),
        ("....WWWWW....", "...RRRRRRR...", "....WWAWW....", "..BWRRRRWRB..", "...WWWAWWW..."),
    ),
    # 10: Crescent Moon & Starlight Cloud
    (
        ("  ✧  ╭─╮  ✦  ", "    (▒▓   ·  ", "   (▓▓  ✧    ", "    ╰▓▒╮  ·  ", "  ·  ╰──╯ ✧  "),
        ("..C..YYY..Y..", "....YGG...C..", "...YGG..Y....", "....YGGY..C..", "..C..GGGG.Y.."),
    ),
    # 11: Wrought-Iron Chalet Lantern
    (
        ("     ╭∩╮     ", "   ╭═╧═╧═╮   ", "   │░▒◈▒░│   ", "   │░▒▓▒░│   ", "   ╰═════╯   "),
        (".....GGG.....", "...GGGGGGG...", "...GOAYOAG...", "...GOAAOAG...", "...GGGGGGG..."),
    ),
    # 12: Knitted Fair-Isle Fireplace Stocking
    (
        ("    ╭▓▓▓╮    ", "    │▒*▒│    ", "    │▓◇▓│    ", "  ╭─┘▒▒▒│    ", "  ╰▓▓▓▓▓╯    "),
        ("....WWWWW....", "....RRYRR....", "....RRGRR....", "..RRRRRRR....", "..RRRRRRR...."),
    ),
    # 13: Candlelit Evergreen Wreath
    (
        ("   ╭♣✧♣✧♣╮   ", "  ♣│•   •│♣  ", "  ♣│  ·  │♣  ", "  ♣│•   •│♣  ", "   ╰♣╭⋈╮♣╯   "),
        ("...EEYEYEE...", "..EEP...PEE..", "..EE..Y..EE..", "..EEP...PEE..", "...EERRREE..."),
    ),
    # 14: Blazing Holiday Comet
    (
        ("  · ✧  ·     ", " ···───══✦   ", "  ··───═══☄✧ ", "    ··──═✧   ", "       · ✦   "),
        ("..C.Y..C.....", ".CCCGGGGGY...", "..CCGGGGGGYY.", "....CCGGGY...", ".......C.Y..."),
    ),
    # 15: Steaming Hot Cocoa Mug with Marshmallows
    (
        ("   ~  ∿  ~   ", "  ╭░▓░▓░▓╮   ", "  │▓▓❄▓▓▓├─╮ ", "  │▓▓▓▓▓▓├─╯ ", "  ╰══════╯   "),
        ("...W..W..W...", "..RWBWBWBR...", "..RBBWBBBRRR.", "..RBBBBBBBRR.", "..RRRRRRRR..."),
    ),
    # 16: Suspended Blown-Glass Bauble
    (
        ("     ╭╨╮     ", "   ╭─═══─╮   ", "  (✧ ◉ ▒ ░)  ", "  (═◆═◇═◆═)  ", "   ╰─░░░─╯   "),
        (".....GYG.....", "...RRGGGRR...", "..RY.P.R.RR..", "..RGYGYGYGR..", "...RRPPPRR..."),
    ),
    # 17: Cozy Nordic Knitted Mitten
    (
        ("   ╭─────╮   ", "  ╭┤ ░❄░ │   ", "  ││ ▒▓▒ │   ", "  ╰┤ ░▒░ │   ", "   ╰▓▓▓▓▓╯   "),
        ("...RRRRRRR...", "..RR.CWC.R...", "..RR.RPR.R...", "..RR.RRR.R...", "...WWWWWWW..."),
    ),
    # 18: Santa's Sleigh Loaded with Gifts
    (
        ("  ✦  ◫ ◫ ╭─╮ ", "  ✧ ╭┴─┴─┘ │ ", "   ╰─▓▓▓▓▓▓╮ ", "    ══╩══╩══ ", "   ·  ✧  ·   "),
        ("..Y..E.G.RRR.", "..C.RRRRRRRR.", "...RRRRRRRRR.", "....GGGGGGGG.", "...C..Y..C..."),
    ),
    # 19: Soaring Peace Dove with Olive Sprig
    (
        ("  \\  · ✦  /  ", "   ╲ ╭❦╮ ╱   ", "  ──═▓▓▓═──  ", "    ╱ ♣ ╲    ", "   ·  ✧  ·   "),
        ("..C..C.Y..C..", "...W.WWW.W...", "..WWWWWWWWW..", "....W.E.W....", "...C..Y..C..."),
    ),
    # 20: Snow-Capped Gingerbread Cottage
    (
        ("     /▲\\  ~  ", "   /░═⌂═░\\   ", "  /▓▓───▓▓\\  ", "  │▒▓███▓▒│  ", "  ╰═══╧═══╯  "),
        (".....RRR..W..", "...RWRYRWR...", "..RWWWWWWWR..", "..BGGYYYGBB..", "..BBBBBBBBB.."),
    ),
    # 21: Eight-Point North Star Burst
    (
        ("   ·  ✦  ·   ", "  ✧ ╲ │ ╱ ✧  ", " ✦ ── + ── ✦ ", "  ✧ ╱ │ ╲ ✧  ", "   ·  ✦  ·   "),
        ("...C..Y..C...", "..Y.G.Y.G.Y..", ".Y.GG.Y.GG.Y.", "..Y.G.Y.G.Y..", "...C..Y..C..."),
    ),
    # 22: Faceted Diamond Ice Prism
    (
        ("     /◆\\     ", "   /░▒▓▒░\\   ", "  < ▒ ❖ ▒ >  ", "   \\░▒▓▒░/   ", "     \\◆/     "),
        (".....CCC.....", "...CCWWCCC...", "..C.C.W.C.C..", "...CCWWCCC...", ".....CCC....."),
    ),
    # 23: Plush Crimson Velvet Ribbon Bow
    (
        ("  ╭──●─●──╮  ", "  │▒░╰◈╯░▒│  ", "  ╰──═⋈═──╯  ", "    ╱ · ╲    ", "   ╱  ✧  ╲   "),
        ("..RRRPRPRRR..", "..RPPGYGPPR..", "..RRRGGGRRR..", "....R.Y.R....", "...R..Y..R..."),
    ),
    # 24: Grand Day-24 Nativity Starburst
    (
        (" ✦  \\ ✧ /  ✦ ", "  ✧ \\│✦│/ ✧  ", " ──═✦ ★ ✦═── ", "  ✧ /│✦│\\ ✧  ", " ✦  / ✧ \\  ✦ "),
        (".Y..G.Y.G..Y.", "..Y.GGYGG.Y..", ".GGYY.Y.YYGG.", "..Y.GGYGG.Y..", ".Y..G.Y.G..Y."),
    ),
)

# 24 distinct animated miniature holiday ANSI icons (9x3 large, 6x3 compact, tiny fallback).
_ICON_DEFS: tuple[
    tuple[str, tuple[str, ...], tuple[str, ...], tuple[str, ...], tuple[str, ...], str, str],
    ...,
] = (
    (
        "star",
        ("  \\ ✧ /  ", " ─ ✦★✦ ─ ", "  / │ \\  "),
        ("..G.Y.G..", ".G.YYY.G.", "..G.G.G.."),
        (" \\✦/  ", " ─★─  ", " /│\\  "),
        (".GYG..", ".GYG..", ".GGG.."),
        "★",
        "Y",
    ),
    (
        "pine",
        ("    ★    ", "  /o▲*\\  ", " /•▓o▓*\\ "),
        ("....Y....", "..EREYR..", ".ECEGYRE."),
        ("  ★   ", " /▲\\  ", "/o▓*\\ "),
        ("..Y...", ".EEE..", "EREYR."),
        "▲",
        "E",
    ),
    (
        "candle",
        ("   ·✧·   ", "   ░▓░   ", " ═▒███▒═ "),
        ("...OYO...", "...OAO...", ".GWWWWWG."),
        ("  ✧   ", " ░▓░  ", " ═█═  "),
        ("..Y...", ".OAO..", ".GWG.."),
        "i",
        "A",
    ),
    (
        "bell",
        ("  ♪_∩_   ", "  /▒▓▒\\  ", "  ╰─o─╯  "),
        ("..YRGR...", "..GGYGG..", "..GGYGG.."),
        (" _∩_  ", "/▒▓▒\\ ", "  o   "),
        (".RGR..", "GGYGG.", "..Y..."),
        "∩",
        "G",
    ),
    (
        "snowflake",
        (" ✧\\ │ /✧ ", " ── ❄ ── ", " ✧/ │ \\✧ "),
        (".CC.W.CC.", ".CC.W.CC.", ".CC.W.CC."),
        (" \\│/  ", " ─❄─  ", " /│\\  "),
        (".CWC..", ".CWC..", ".CWC.."),
        "❄",
        "C",
    ),
    (
        "gift",
        ("  ╭⋈_⋈╮  ", "  ┌─┼─┐  ", "  └─◫─┘  "),
        ("..GGYGG..", "..RGYGR..", "..RGRGR.."),
        ("  ⋈   ", "┌─┼─┐ ", "└─◫─┘ "),
        ("..G...", "RGYGR.", "RGRGR."),
        "◫",
        "R",
    ),
    (
        "cane",
        ("   ╭▓╮   ", "  ·▒ ╵·  ", "   ▓▒    "),
        ("...RWR...", "..CW.RC..", "...RW...."),
        (" ╭▓╮  ", " ▒ ╵  ", " ▓    "),
        (".RWR..", ".W.R..", ".R...."),
        "J",
        "R",
    ),
    (
        "holly",
        ("  ♣ ● ♣  ", " ♣\\•●•/♣ ", "   ~♣~   "),
        ("..E.R.E..", ".EEPRPEE.", "...EEE..."),
        (" ♣●♣  ", " \\•/  ", "  ♣   "),
        (".ERE..", ".EPE..", "..E..."),
        "♣",
        "E",
    ),
    (
        "snowman",
        ("   _▲_   ", "  (°·°)  ", " ╰(░▓░)╯ "),
        ("...RWR...", "..WWAWW..", ".BWRWRWB."),
        (" _▲_  ", "(°·°) ", "(░▓░) "),
        (".RWR..", "WWAWW.", "WRWRW."),
        "°",
        "W",
    ),
    (
        "moon",
        ("  · ☾ ✦  ", "  ✧(▒ ·  ", "   ╰──✧  "),
        ("..C.Y.Y..", "..CYG.C..", "...GGGY.."),
        (" ·☾✦  ", " (▒   ", " ✧╰·  "),
        (".CYY..", ".YG...", ".CGC.."),
        "☾",
        "Y",
    ),
    (
        "lantern",
        ("   ╭∩╮   ", "  │░◈░│  ", "  ╰═▓═╯  "),
        ("...GGG...", "..GOYOG..", "..GAAAG.."),
        (" ╭∩╮  ", " │◈│  ", " ╰═╯  "),
        (".GGG..", ".GYG..", ".GAG.."),
        "◈",
        "A",
    ),
    (
        "stocking",
        ("   ▓▓▓   ", "   ▒*▒   ", "  ╰▓▓▓┘  "),
        ("...WWW...", "...RYR...", "..RRRRR.."),
        (" ▓▓▓  ", " ▒▒   ", "╰▓▓┘  "),
        (".WWW..", ".RR...", "RRRR.."),
        "┘",
        "R",
    ),
    (
        "wreath",
        ("  ╭♣◎♣╮  ", "  │• •│  ", "  ╰♣⋈♣╯  "),
        ("..EEYEE..", "..EP.PE..", "..EEREE.."),
        ("╭♣◎♣╮ ", "│• •│ ", "╰─⋈─╯ "),
        ("EEYEE.", "EP.PE.", "EGRGE."),
        "◎",
        "E",
    ),
    (
        "comet",
        (" ···══✦  ", "  ··──☄✧ ", "    ·✧   "),
        (".CCCGGY..", "..CCGGYY.", "....CY..."),
        (" ·═✦  ", " ·─☄  ", "  ·✧  "),
        (".CGY..", ".CGY..", "..CY.."),
        "☄",
        "Y",
    ),
    (
        "mug",
        ("  ~ ∿ ~  ", "  │▓▓├─╮ ", "  ╰══┴─╯ "),
        ("..W.W.W..", "..RBBBRR.", "..RGRRRR."),
        (" ~ ∿  ", "│▓├─╮ ", "╰─┴─╯ "),
        (".W.W..", "RBBBR.", "RRRRR."),
        "⊔",
        "B",
    ),
    (
        "bauble",
        ("   ╭╨╮   ", "  (✧◉▒)  ", "  ·╰─╯·  "),
        ("...GYG...", "..RYPRP..", "..CRRRG.."),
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
        ("   /▲\\~  ", "  /─⌂─\\  ", "  │▒█▒│  "),
        ("...RRRW..", "..RRYRR..", "..BGYGB.."),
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
        ("  ·/◆\\·  ", "  < ❖ >  ", "  ·\\◆/·  "),
        ("..CCCCW..", "..C.W.C..", "..WCCCC.."),
        (" /◆\\  ", " <❖>  ", " \\◆/  "),
        (".CCC..", ".CWC..", ".CCC.."),
        "❖",
        "C",
    ),
    (
        "bow",
        ("  ╭─●─╮  ", "  ╰─⋈─╯  ", "  / · \\  "),
        ("..RRPRR..", "..RRGRR..", "..R.Y.R.."),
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

_SNOW_HEADS = ("*", "∗", "✦", "✧", "·")
_SPARK_BURST_GLYPHS = ("✦", "✧", "+", "·")


def _build_layout(cols: int, rows: int) -> dict[str, int]:
    """Compute grand responsive chalet cabinet and 6x4 door geometry."""
    if cols >= 118 and rows >= 38:
        # XXL showcase cabinet (17x7 doors -> 113x35 cabinet, or 15x7 if tight horizontally)
        door_w = 17 if cols >= 134 else 15
        door_h, gap_x, gap_y, pad_x, pad_y, mode = 7, 1, 1, 3, 2, 4
    elif cols >= 104 and rows >= 34:
        # XL cabinet (15x6 doors -> 101x31 cabinet, full 13x5 detailed icons!)
        door_w = 16 if cols >= 122 else 15
        door_h, gap_x, gap_y, pad_x, pad_y, mode = 6, 1, 1, 3, 2, 3
    elif cols >= 92 and rows >= 30:
        door_w, door_h, gap_x, gap_y, pad_x, pad_y, mode = 13, 5, 1, 1, 3, 2, 2
    elif cols >= 66 and rows >= 22:
        door_w, door_h, gap_x, gap_y, pad_x, pad_y, mode = 9, 4, 1, 1, 2, 1, 1
    elif cols >= 42 and rows >= 16:
        door_w, door_h, gap_x, gap_y, pad_x, pad_y, mode = 6, 3, 0, 0, 1, 1, 1
    else:
        door_w = max(4, (cols - 4) // 6)
        door_h = 3 if rows >= 15 else 2
        gap_x, gap_y, pad_x, pad_y, mode = 0, 0, 1, 1, 0

    cab_w = 6 * door_w + 5 * gap_x + 2 * pad_x
    cab_h = 4 * door_h + 3 * gap_y + 2 * pad_y
    if cab_w > cols and door_w > 6:
        door_w = max(6, (cols - 5 * gap_x - 2 * pad_x) // 6)
        cab_w = 6 * door_w + 5 * gap_x + 2 * pad_x
    cab_x = max(0, (cols - cab_w) // 2)

    # Reserve headroom for overhead Christmas string lights + snow-capped chalet roof
    extra_h = rows - cab_h
    if extra_h >= 9:
        roof_h = 5
        bottom_h = 3
        cab_y = max(roof_h, (rows - cab_h - roof_h - bottom_h) // 2 + roof_h)
    elif extra_h >= 6:
        roof_h = 4
        bottom_h = 2
        cab_y = max(roof_h, (rows - cab_h - roof_h - bottom_h) // 2 + roof_h)
    elif extra_h >= 4:
        roof_h = 2
        bottom_h = 2
        cab_y = max(roof_h, (rows - cab_h - roof_h - bottom_h) // 2 + roof_h)
    elif extra_h >= 2:
        roof_h = 1
        bottom_h = 1
        cab_y = max(1, (extra_h // 2) + 1)
    else:
        roof_h = 0
        bottom_h = 0
        cab_y = max(0, extra_h // 2)

    if cab_y + cab_h + bottom_h > rows and rows >= cab_h + bottom_h:
        cab_y = max(roof_h, rows - cab_h - bottom_h)
    if cab_y + cab_h > rows and rows > cab_h:
        cab_y = rows - cab_h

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
        "roof_h": roof_h,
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
    wood_fg: RGB,
) -> None:
    """Render the candlelit wooden niche and animated miniature holiday gift."""
    kind, l_glyphs, l_roles, c_glyphs, c_roles, tiny_g, tiny_r = _ICON_DEFS[idx]
    is_grand = idx == 23
    glow_max = len(glow_lut) - 1

    pulse = 0.5 + 0.5 * math.sin(t * (3.0 if is_grand else 1.8) + idx * 0.7)
    aura_idx = int(clamp(0.28 + 0.34 * pulse + (0.22 if is_grand else 0.0)) * glow_max)
    aura_fg = glow_lut[aura_idx]
    niche_fg = glow_lut[int(clamp(0.18 + 0.24 * pulse) * glow_max)]
    aura_attrs = 1 if (is_grand and pulse > 0.65) else (0 if pulse > 0.45 or is_grand else 2)

    if mode >= 2:
        day_tag = f"{idx + 1:02d}"
        surf.set_glyph(dx, dy, "╭", fg=aura_fg if is_grand else wood_fg, attrs=aura_attrs if is_grand else 2)
        surf.set_glyph(dx + dw - 1, dy, "╮", fg=aura_fg if is_grand else wood_fg, attrs=aura_attrs if is_grand else 2)
        surf.set_glyph(dx, dy + dh - 1, "╰", fg=aura_fg if is_grand else wood_fg, attrs=aura_attrs if is_grand else 2)
        surf.set_glyph(dx + dw - 1, dy + dh - 1, "╯", fg=aura_fg if is_grand else wood_fg, attrs=aura_attrs if is_grand else 2)

        for x in range(dx + 1, dx + dw - 1):
            rel = x - dx
            if is_grand:
                top_ch = "✦" if ((x + int(t * 4)) % 3 == 0) else "═"
                bot_ch = "✧" if ((x + int(t * 4)) % 3 == 1) else "═"
                surf.set_glyph(x, dy, top_ch, fg=aura_fg, attrs=aura_attrs)
                surf.set_glyph(x, dy + dh - 1, bot_ch, fg=aura_fg, attrs=aura_attrs)
            else:
                if rel in (1, 2):
                    surf.set_glyph(x, dy, day_tag[rel - 1], fg=niche_fg, attrs=2)
                elif rel == dw // 2:
                    surf.set_glyph(x, dy, "·", fg=aura_fg, attrs=2)
                else:
                    surf.set_glyph(x, dy, "─", fg=wood_fg, attrs=2)
                bot_ch = "░" if rel in (1, dw - 2) else ("·" if rel == dw // 2 else "─")
                surf.set_glyph(x, dy + dh - 1, bot_ch, fg=aura_fg if bot_ch != "─" else wood_fg, attrs=2)

        for ry in range(dy + 1, dy + dh - 1):
            is_mid = (ry - dy) in (dh // 2, dh // 2 - (1 if dh >= 6 else 0))
            side_ch = "▒" if is_grand else ("░" if is_mid else "│")
            side_fg = aura_fg if (is_grand or side_ch == "░") else wood_fg
            surf.set_glyph(dx, ry, side_ch, fg=side_fg, attrs=aura_attrs if is_grand else 2)
            surf.set_glyph(dx + dw - 1, ry, side_ch, fg=side_fg, attrs=aura_attrs if is_grand else 2)

        # Use rich 13x5 gift art whenever door interior fits (dw >= 15 and dh >= 7, or 13x4 trimmed for dh == 6)
        if dw >= 15 and dh >= 7:
            xl_glyphs, xl_roles = _XL_ICON_DEFS[idx]
            ix = dx + (dw - 13) // 2
            iy = dy + (dh - 5) // 2
            iw, ih = 13, 5
            glyph_rows, role_rows = xl_glyphs, xl_roles
        elif dw >= 15 and dh >= 6:
            xl_glyphs, xl_roles = _XL_ICON_DEFS[idx]
            ix = dx + (dw - 13) // 2
            iy = dy + 1
            iw, ih = 13, 4
            glyph_rows, role_rows = xl_glyphs[:4], xl_roles[:4]
        else:
            ix = dx + (dw - 9) // 2
            iy = dy + (dh - 3) // 2
            iw, ih = 9, 3
            glyph_rows, role_rows = l_glyphs, l_roles
    elif mode == 1 and dh >= 3 and dw >= 8:
        for ry in range(dy, dy + dh):
            ch = "▒" if is_grand and (ry == dy + dh // 2) else "░"
            surf.set_glyph(dx, ry, ch, fg=aura_fg, attrs=aura_attrs)
            surf.set_glyph(dx + dw - 1, ry, ch, fg=aura_fg, attrs=aura_attrs)
        ix = dx + (dw - 6) // 2
        iy = dy + (dh - 3) // 2
        iw, ih = 6, 3
        glyph_rows, role_rows = c_glyphs, c_roles
    elif dh >= 3 and dw >= 6:
        ix, iy, iw, ih = dx, dy, 6, 3
        glyph_rows, role_rows = c_glyphs, c_roles
    else:
        fg = _ICON_COLORS.get(tiny_r, (255, 224, 140))
        surf.set_glyph(dx + dw // 2, dy + dh // 2, tiny_g, fg=fg, attrs=1)
        return

    if reveal < 0.28:
        return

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
                    ch = ("✦", "✧", "*", "+")[(step4 + rx + ry) % 4]
                elif ch == "★":
                    attrs = 1 if step2 == 0 else 0
            elif kind == "pine":
                if ch in ("o", "*", "•"):
                    palette_cycle = ("R", "C", "Y", "G")
                    fg = _ICON_COLORS[palette_cycle[(step4 + rx + ry) % 4]]
                    attrs = 1 if ((step4 + rx) & 1) == 0 else 0
                elif ch == "★":
                    fg = _ICON_COLORS["Y" if step2 == 0 else "G"]
                    attrs = 1
            elif kind == "candle":
                if ry == 0 and ch == "✧":
                    ch = ("✧", "✦", "^", "*")[step4]
                    fg = _ICON_COLORS["Y" if step2 == 0 else "A"]
                    attrs = 1
                elif ch in ("░", "·"):
                    attrs = 2 if step2 else 0
            elif kind == "bell":
                if ch == "o":
                    shift = (-1, 0, 1, 0)[step4]
                    if shift != 0:
                        surf.set_glyph(ix + rx + shift, iy + ry, "o", fg=_ICON_COLORS["Y"], attrs=1)
                        continue
                elif ch in ("♪", "♫"):
                    fg = _ICON_COLORS["Y" if ((step2 + rx) & 1) == 0 else "G"]
                    attrs = 1 if ((step2 + rx) & 1) == 0 else 2
            elif kind == "snowflake":
                if ch == "❄":
                    ch = ("❄", "❅", "❆")[step3]
                    attrs = 1
                elif ch in ("\\", "/", "╲", "╱", "│", "─", "✧"):
                    attrs = 1 if ((step4 + rx + ry) & 1) == 0 else 0
            elif kind == "gift":
                if ch in ("⋈", "╭", "╮", "┼"):
                    fg = _ICON_COLORS["Y" if ((step2 + rx) & 1) == 0 else "G"]
                    attrs = 1
            elif kind == "cane":
                if ch in ("▓", "▒"):
                    is_red = ((ry + rx + step3) & 1) == 0
                    fg = _ICON_COLORS["R" if is_red else "W"]
                    attrs = 1 if not is_red else 0
            elif kind == "holly":
                if ch in ("●", "◉", "•"):
                    fg = _ICON_COLORS["P" if ((step4 + rx) & 1) == 0 else "R"]
                    attrs = 1
            elif kind == "snowman":
                if ch == "▓":
                    fg = _ICON_COLORS["R" if step2 == 0 else "G"]
                elif ch == "·":
                    fg = _ICON_COLORS["A" if step2 == 0 else "Y"]
                elif ch in ("╲", "╱"):
                    ch = ("╲", "╱")[(rx > iw // 2) ^ step2] if step2 == 0 else "─"
            elif kind == "moon":
                if ch in ("✦", "✧", "·"):
                    ch = ("✦", "✧", "·")[(step3 + ry + rx) % 3]
                    attrs = 1 if ch == "✦" else 2
            elif kind == "lantern":
                if ch == "◈":
                    ch = ("◈", "❖", "✦")[step3]
                    fg = _ICON_COLORS["Y" if step2 == 0 else "A"]
                    attrs = 1
                elif ch == "░":
                    attrs = 2 if step2 else 0
            elif kind == "stocking":
                if ry == 0:
                    attrs = 1
                elif ch in ("*", "◇"):
                    fg = _ICON_COLORS["Y" if step2 == 0 else "G"]
                    attrs = 1
            elif kind == "wreath":
                if ch in ("•", "◎", "✧"):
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
                elif ch == "❄":
                    fg = _ICON_COLORS["W" if step2 == 0 else "C"]
                    attrs = 1
            elif kind == "bauble":
                if ch in ("✧", "◉", "◆", "◇"):
                    fg = _ICON_COLORS["Y" if ((step2 + rx) & 1) == 0 else "P"]
                    attrs = 1
            elif kind == "mitten":
                if ch in ("♠", "❄"):
                    fg = _ICON_COLORS["W" if step2 == 0 else "C"]
                    attrs = 1
            elif kind == "sleigh":
                if ch in ("✦", "✧"):
                    ch = ("✦", "✧", "·")[(step3 + ry) % 3]
                    attrs = 1
            elif kind == "dove":
                if ry == 0 and ch in ("\\", "/"):
                    ch = ("\\", "/")[(rx > iw // 2) ^ step2] if step2 == 0 else "~"
                    attrs = 1
            elif kind == "house":
                if ch == "█":
                    fg = _ICON_COLORS["Y" if step2 == 0 else "A"]
                    attrs = 1
                elif ch == "~":
                    ch = ("~", "∿", "·")[step3]
                    attrs = 2
            elif kind == "sparkle":
                if ch in ("✦", "✧", "+"):
                    ch = ("✦", "✧", "+", "*")[((step4 + rx + ry) % 4)]
                    attrs = 1
            elif kind == "crystal":
                if ch in ("❖", "◆"):
                    fg = _ICON_COLORS["W" if ((step3 + ry) == 2) else "C"]
                    attrs = 1
            elif kind == "bow":
                if ch in ("●", "⋈", "◈"):
                    fg = _ICON_COLORS["Y" if (ch in ("⋈", "◈") and step2 == 0) else "P"]
                    attrs = 1
            elif kind == "grand_star":
                if ch in ("✦", "✧"):
                    ch = ("✦", "✧", "*", "+")[(step4 + rx + ry) % 4]
                    attrs = 1
                elif ch == "★":
                    fg = _ICON_COLORS["Y"]
                    attrs = 1
                elif ch in ("\\", "/", "│", "─", "═"):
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
    wood_fg: RGB,
    num_fg: RGB,
    num_hi: RGB,
) -> None:
    """Draw a closed, shimmering, foreshortening-hinged, or open Advent door."""
    open_amt, age = _door_open_amount(idx, tc)
    is_grand = idx == 23
    label = f"{idx + 1:02d}"
    door_mid = door_lut[len(door_lut) // 2]
    door_dark = door_lut[0]
    door_bright = door_lut[-1]
    glow_mid = glow_lut[len(glow_lut) // 2]
    glow_bright = glow_lut[-1]

    # Case 1: Fully closed door
    if open_amt <= 0.01:
        shimmer = 0.0
        if is_next or is_grand:
            shimmer = 0.5 + 0.5 * math.sin(t * (5.2 if is_next else 2.6))

        if is_grand:
            border_fg = lerp_rgb(glow_mid, glow_bright, 0.30 + 0.55 * shimmer)
            border_attrs = 1 if shimmer > 0.45 else 0
            box_style = "double"
        else:
            border_fg = lerp_rgb(door_mid, door_bright, 0.35 + 0.65 * shimmer) if is_next else door_mid
            border_attrs = 1 if (is_next and shimmer > 0.55) else 0
            box_style = "single"

        surf.draw_box(dx, dy, dw, dh, fg=border_fg, bg=None, attrs=border_attrs, style=box_style)

        # Left brass hinge pins on closed doors
        if dh >= 5:
            hinge_fg = num_hi if (is_next or is_grand) else wood_fg
            hinge_ch = "╠" if is_grand else "╞"
            surf.set_glyph(dx, dy + 1, hinge_ch, fg=hinge_fg, attrs=0 if (is_next or is_grand) else 2)
            surf.set_glyph(dx, dy + dh - 2, hinge_ch, fg=hinge_fg, attrs=0 if (is_next or is_grand) else 2)

        # Carved inner panel & corner filigree
        if dh >= 5 and dw >= 10:
            filigree = "✦" if is_grand else ("✧" if (is_next and shimmer > 0.72) else "·")
            fil_fg = num_hi if (is_next or is_grand) else door_bright
            surf.set_glyph(dx + 2, dy + 1, filigree, fg=fil_fg, attrs=1 if is_grand else (0 if is_next else 2))
            surf.set_glyph(dx + dw - 3, dy + 1, filigree, fg=fil_fg, attrs=1 if is_grand else (0 if is_next else 2))
            surf.set_glyph(dx + 2, dy + dh - 2, "░", fg=door_dark if not is_grand else glow_mid, attrs=2)
            surf.set_glyph(dx + dw - 3, dy + dh - 2, "░", fg=door_dark if not is_grand else glow_mid, attrs=2)
            mid_x = dx + dw // 2
            surf.set_glyph(mid_x, dy + 1, "★" if is_grand else "─", fg=fil_fg, attrs=1 if is_grand else 2)
            surf.set_glyph(mid_x, dy + dh - 2, "★" if is_grand else "─", fg=fil_fg, attrs=1 if is_grand else 2)

        num_x = dx + (dw - 2) // 2
        num_y = dy + dh // 2
        n_fg = lerp_rgb(num_fg, num_hi, shimmer) if (is_next or is_grand) else num_fg
        surf.draw_text(num_x, num_y, label, fg=n_fg, bg=None, attrs=1 if (is_next or is_grand) else 0)

        if dw >= 7 and dh >= 3:
            knob = "◈" if is_grand else ("✦" if (is_next and shimmer > 0.68) else "•")
            surf.set_glyph(
                dx + dw - 2,
                num_y,
                knob,
                fg=num_hi if (is_next or is_grand) else door_bright,
                attrs=1 if (is_next or is_grand) else 2,
            )
        return

    # Case 2: Swinging open (perspective foreshortening around left hinge)
    if open_amt < 0.99:
        cos_a = math.cos(open_amt * math.pi * 0.5)
        leaf_w = max(0, int(round(dw * cos_a)))

        _draw_animated_icon(surf, idx, dx, dy, dw, dh, mode, t, open_amt, glow_lut, wood_fg)

        if leaf_w >= 4:
            surf.draw_box(dx, dy, leaf_w, dh, fg=door_bright, bg=None, attrs=0, style="single")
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
        _draw_animated_icon(surf, idx, dx, dy, dw, dh, mode, t, 1.0, glow_lut, wood_fg)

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
            for k in range(8):
                ang = k * (math.pi / 4.0) + idx * 0.45 + u * 0.7
                sx = int(round(cx + math.cos(ang) * rad))
                sy = int(round(cy + math.sin(ang) * (rad * 0.55)))
                if dx - 1 <= sx <= dx + dw and dy - 1 <= sy <= dy + dh:
                    if not (dx + 1 <= sx <= dx + dw - 2 and dy + 1 <= sy <= dy + dh - 2):
                        g = _SPARK_BURST_GLYPHS[(k + int(u * 4)) % len(_SPARK_BURST_GLYPHS)]
                        surf.set_glyph(sx, sy, g, fg=sp_fg, attrs=sp_attrs)


def _draw_christmas_lights_top(
    surf: DiffSurface,
    cab_x: int,
    cab_y: int,
    cab_w: int,
    roof_h: int,
    t: float,
    wood_fg: RGB,
    fairy_colors: list[RGB],
) -> None:
    """Drape animated catenary Christmas string lights across the top sky & eaves."""
    cols = surf.cols
    if cols < 30 or cab_y < 1:
        return

    chase = int(t * 3.8)
    # Full-width festive catenary wire draped across row 0..1 above the chalet
    if roof_h >= 4 and cab_y >= 5:
        span_l = max(1, cab_x - 14)
        span_r = min(cols - 2, cab_x + cab_w + 13)
        swag_len = 16
        for x in range(span_l, span_r + 1):
            phase = ((x - span_l) % swag_len) / float(swag_len)
            sag = 1 if 0.22 <= phase <= 0.78 else 0
            wire_y = sag
            # Wire cord
            if phase < 0.12 or phase > 0.88:
                wire_ch = "┬" if (x - span_l) % swag_len == 0 else "─"
            elif 0.18 <= phase <= 0.24:
                wire_ch = "╲"
            elif 0.76 <= phase <= 0.82:
                wire_ch = "╱"
            else:
                wire_ch = "─"
            surf.set_glyph(x, wire_y, wire_ch, fg=wood_fg, attrs=2)

            # Hanging colorful glowing Christmas bulbs every 4 columns
            if (x - span_l) % 4 == 2 and wire_y + 1 < cab_y - 3:
                bulb_idx = (x - span_l) // 4
                c_fg = fairy_colors[(bulb_idx + (chase // 3)) % len(fairy_colors)]
                lit = ((bulb_idx + chase) % 3) != 0
                bright = ((bulb_idx + chase) % 5) == 0
                bulb_y = wire_y + 1
                if bright:
                    surf.set_glyph(x, bulb_y, "✦", fg=c_fg, attrs=1)
                elif lit:
                    surf.set_glyph(x, bulb_y, "●", fg=c_fg, attrs=1)
                else:
                    surf.set_glyph(x, bulb_y, "•", fg=c_fg, attrs=2)
                # Soft halo sparkle directly under brightest bulbs
                if bright and bulb_y + 1 < cab_y - 3:
                    surf.set_glyph(x, bulb_y + 1, "·", fg=c_fg, attrs=2)


def _draw_chalet_roof(
    surf: DiffSurface,
    cab_x: int,
    cab_y: int,
    cab_w: int,
    roof_h: int,
    t: float,
    frame_mid: RGB,
    wood_fg: RGB,
    crest_fg: RGB,
    snow_hi: RGB,
    snow_mid: RGB,
    pine_mid: RGB,
    pine_hi: RGB,
    fairy_colors: list[RGB],
) -> None:
    """Draw snow-capped Alpine chalet gable roof, chimney smoke, and twinkling Christmas lights."""
    if roof_h <= 0 or cab_y < 1:
        return

    center_x = cab_x + cab_w // 2
    twinkle = int(t * 3.4)

    if roof_h >= 4 and cab_w >= 64:
        eave_l = max(0, cab_x - 3)
        eave_r = min(surf.cols - 1, cab_x + cab_w + 2)
        apex_y = cab_y - 4

        # Glowing Bethlehem star finial at apex
        if apex_y >= 0:
            star_l = "✦" if (twinkle & 1) == 0 else "✧"
            star_r = "✧" if (twinkle & 1) == 0 else "✦"
            finial = f"{star_l} ★ {star_r}"
            surf.draw_text(center_x - len(finial) // 2, apex_y, finial, fg=crest_fg, bg=None, attrs=1)

        # Sloped roof beams from apex down to eaves (purely visual, no title text)
        slope_rows = 3
        half_span = (eave_r - eave_l) // 2
        for step in range(1, slope_rows + 1):
            ry = apex_y + step
            if ry < 0 or ry >= cab_y:
                continue
            frac = step / slope_rows
            dx_span = max(6, int(round(half_span * (0.34 + 0.66 * frac))))
            lx = max(eave_l, center_x - dx_span)
            rx = min(eave_r, center_x + dx_span)

            # Snow-frosted outer slopes with twinkling eave lights
            eave_c_l = fairy_colors[(step + twinkle) % len(fairy_colors)]
            eave_c_r = fairy_colors[(step + twinkle + 2) % len(fairy_colors)]
            surf.set_glyph(lx - 1, ry, "●" if ((step + twinkle) & 1) == 0 else "░", fg=eave_c_l if ((step + twinkle) & 1) == 0 else snow_mid, attrs=1 if ((step + twinkle) & 1) == 0 else 2)
            surf.set_glyph(lx, ry, "/", fg=snow_hi, attrs=1)
            surf.set_glyph(lx + 1, ry, "/", fg=frame_mid, attrs=0)
            surf.set_glyph(rx - 1, ry, "\\", fg=frame_mid, attrs=0)
            surf.set_glyph(rx, ry, "\\", fg=snow_hi, attrs=1)
            surf.set_glyph(rx + 1, ry, "●" if ((step + twinkle + 1) & 1) == 0 else "░", fg=eave_c_r if ((step + twinkle + 1) & 1) == 0 else snow_mid, attrs=1 if ((step + twinkle + 1) & 1) == 0 else 2)

            if step == 1:
                for x in range(lx + 2, rx - 1):
                    ch = "▓" if ((x + step) % 3 == 0) else "▒"
                    surf.set_glyph(x, ry, ch, fg=snow_hi if ch == "▓" else snow_mid, attrs=0)
            elif step == 2:
                # Carved wooden trusswork & central glowing rosette medallion + mini lights
                for x in range(lx + 2, rx - 1):
                    rel = x - lx
                    if rel % 6 == 0:
                        c_fg = fairy_colors[(rel // 6 + twinkle) % len(fairy_colors)]
                        surf.set_glyph(x, ry, "●" if ((rel // 6 + twinkle) & 1) == 0 else "◈", fg=c_fg, attrs=1)
                    elif rel % 3 == 0:
                        surf.set_glyph(x, ry, "─", fg=wood_fg, attrs=2)
                s_l = "✦" if (twinkle & 1) == 0 else "✧"
                s_r = "✧" if (twinkle & 1) == 0 else "✦"
                rosette = f"─── {s_l} ❖ {s_r} ───"
                surf.draw_text(center_x - len(rosette) // 2, ry, rosette, fg=crest_fg, bg=None, attrs=1)
            elif step == 3:
                # Lush evergreen pine garland draped along the eave with bright chasing Christmas lights
                for x in range(lx + 2, rx - 1):
                    k = x - lx
                    if k % 4 == 0:
                        c_idx = (k // 4 + twinkle) % len(fairy_colors)
                        lit = ((k // 4 + twinkle) % 3) != 0
                        surf.set_glyph(x, ry, "✦" if ((k // 4 + twinkle) % 5 == 0) else ("●" if lit else "•"), fg=fairy_colors[c_idx], attrs=1 if lit else 2)
                    elif k % 4 == 2:
                        surf.set_glyph(x, ry, "♣", fg=pine_hi, attrs=0)
                    else:
                        surf.set_glyph(x, ry, "~" if (k & 1) else "«", fg=pine_mid, attrs=2)

        # Brick chimney seated cleanly on right roof slope + curling smoke wisps
        chim_x = min(eave_r - 7, center_x + int(half_span * 0.64))
        if apex_y >= 1:
            surf.draw_text(chim_x, apex_y, "╔═╗", fg=snow_hi, bg=None, attrs=1)
            surf.draw_text(chim_x, apex_y + 1, "║▓║", fg=wood_fg, bg=None, attrs=0)
            for si in range(2):
                sy = apex_y - 1 - si
                if sy >= 0:
                    drift = int(round(math.sin(t * 1.9 + si * 1.3) * 1.1))
                    ch = ("~", "∿", "·")[(twinkle + si) % 3]
                    surf.set_glyph(chim_x + 1 + drift, sy, ch, fg=snow_mid, attrs=2)
    elif roof_h >= 2 and cab_w >= 44:
        ry_top = cab_y - 2
        ry_bot = cab_y - 1
        star_l = "✦" if (twinkle & 1) == 0 else "✧"
        star_r = "✧" if (twinkle & 1) == 0 else "✦"
        if ry_top >= 0:
            finial = f"░/{star_l} ★ {star_r}\\░"
            surf.draw_text(center_x - len(finial) // 2, ry_top, finial, fg=crest_fg, bg=None, attrs=1)
        if ry_bot >= 0:
            for x in range(cab_x + 1, cab_x + cab_w - 1):
                k = x - cab_x
                if k % 4 == 0:
                    c_idx = (k // 4 + twinkle) % len(fairy_colors)
                    surf.set_glyph(x, ry_bot, "●", fg=fairy_colors[c_idx], attrs=1)
                elif k % 4 == 2:
                    surf.set_glyph(x, ry_bot, "♣", fg=pine_hi, attrs=0)
                else:
                    surf.set_glyph(x, ry_bot, "~", fg=pine_mid, attrs=2)
    else:
        for x in range(cab_x + 1, cab_x + cab_w - 1):
            k = x - cab_x
            if k % 4 == 0:
                surf.set_glyph(x, cab_y - 1, "●", fg=fairy_colors[(k // 4 + twinkle) % len(fairy_colors)], attrs=1)
            elif k % 4 == 2:
                surf.set_glyph(x, cab_y - 1, "♣", fg=pine_hi, attrs=0)
            else:
                surf.set_glyph(x, cab_y - 1, "~", fg=pine_mid, attrs=2)


def _draw_animated_present(
    surf: DiffSurface,
    px: int,
    py: int,
    pw: int,
    ph: int,
    wrap_fg: RGB,
    ribbon_fg: RGB,
    accent_fg: RGB,
    t: float,
    phase: float,
) -> None:
    """Draw a richly detailed animated gift box with bobbing bow, ribbon shimmer, and sparkle."""
    if pw < 5 or ph < 3:
        return
    # Gentle playful gift bounce / bow wiggle every few seconds
    cycle = (t * 0.95 + phase) % 4.0
    bob = -1 if 0.0 <= cycle < 0.28 else 0
    by = py + bob
    mid_x = px + pw // 2
    mid_y = by + ph // 2
    glint = int(t * 3.5 + phase * 3.0) & 3

    # Silk ribbon bow perched on top of the lid
    bow_y = by - 1
    if bow_y >= 0:
        bow_ch = "✦" if bob < 0 else "⋈"
        surf.set_glyph(mid_x - 1, bow_y, "╭", fg=ribbon_fg, attrs=1)
        surf.set_glyph(mid_x, bow_y, bow_ch, fg=accent_fg if bob < 0 else ribbon_fg, attrs=1)
        surf.set_glyph(mid_x + 1, bow_y, "╮", fg=ribbon_fg, attrs=1)
        if bob < 0 and bow_y >= 1:
            surf.set_glyph(mid_x - 2, bow_y - 1, "✧", fg=accent_fg, attrs=1)
            surf.set_glyph(mid_x + 2, bow_y - 1, "✦", fg=accent_fg, attrs=1)

    # Box outer border & patterned wrapping paper
    surf.draw_box(px, by, pw, ph, fg=wrap_fg, bg=None, attrs=0, style="single")
    for ry in range(by + 1, by + ph - 1):
        for rx in range(px + 1, px + pw - 1):
            if rx == mid_x:
                surf.set_glyph(rx, ry, "║", fg=ribbon_fg, attrs=1)
            elif ry == mid_y:
                surf.set_glyph(rx, ry, "═", fg=ribbon_fg, attrs=1)
            else:
                pat = "▒" if ((rx + ry + glint) % 3 == 0) else "░"
                surf.set_glyph(rx, ry, pat, fg=wrap_fg, attrs=2)

    # Ribbon junctions on lid, base, sides, and center knot
    surf.set_glyph(mid_x, by, "╦", fg=ribbon_fg, attrs=1)
    surf.set_glyph(mid_x, by + ph - 1, "╩", fg=ribbon_fg, attrs=1)
    surf.set_glyph(px, mid_y, "╠", fg=ribbon_fg, attrs=1)
    surf.set_glyph(px + pw - 1, mid_y, "╣", fg=ribbon_fg, attrs=1)
    surf.set_glyph(mid_x, mid_y, "✦" if glint == 0 else "╬", fg=accent_fg if glint == 0 else ribbon_fg, attrs=1)


def _draw_side_scenery(
    surf: DiffSurface,
    cab_x: int,
    cab_y: int,
    cab_w: int,
    cab_h: int,
    t: float,
    frame_mid: RGB,
    wood_fg: RGB,
    glow_lut: list[RGB],
    pine_mid: RGB,
    pine_hi: RGB,
    snow_hi: RGB,
    fairy_colors: list[RGB],
) -> None:
    """Draw flanking chalet lanterns, snow-dusted pines, and animated presents around cabinet."""
    cols, rows = surf.cols, surf.rows
    cab_x1 = cab_x + cab_w - 1
    cab_y1 = cab_y + cab_h - 1
    glow_max = len(glow_lut) - 1
    tw = int(t * 3.0)

    # Warm hanging wall lanterns bolted to upper-left & upper-right cabinet walls
    if cab_x >= 6 and cab_x1 + 6 < cols and cab_h >= 12:
        lan_y = cab_y + 3
        pulse = 0.5 + 0.5 * math.sin(t * 3.4)
        flame_fg = glow_lut[int(clamp(0.65 + 0.35 * pulse) * glow_max)]
        halo_fg = glow_lut[int(clamp(0.25 + 0.30 * pulse) * glow_max)]

        lx = cab_x - 3
        surf.draw_text(lx, lan_y, "╭─═", fg=frame_mid, bg=None, attrs=0)
        surf.set_glyph(lx, lan_y + 1, "◈", fg=flame_fg, attrs=1)
        surf.set_glyph(lx - 1, lan_y + 1, "░", fg=halo_fg, attrs=2)
        surf.set_glyph(lx + 1, lan_y + 1, "░", fg=halo_fg, attrs=2)
        surf.set_glyph(lx, lan_y + 2, "┴", fg=frame_mid, attrs=0)

        rx = cab_x1 + 3
        surf.draw_text(cab_x1 + 1, lan_y, "═─╮", fg=frame_mid, bg=None, attrs=0)
        surf.set_glyph(rx, lan_y + 1, "◈", fg=flame_fg, attrs=1)
        surf.set_glyph(rx - 1, lan_y + 1, "░", fg=halo_fg, attrs=2)
        surf.set_glyph(rx + 1, lan_y + 1, "░", fg=halo_fg, attrs=2)
        surf.set_glyph(rx, lan_y + 2, "┴", fg=frame_mid, attrs=0)

    # Animated stacked presents flanking the left & right sides of the cabinet
    gold_fg = _ICON_COLORS["G"]
    star_fg = _ICON_COLORS["Y"]
    red_fg = _ICON_COLORS["R"]
    cyan_fg = _ICON_COLORS["C"]
    emerald_fg = _ICON_COLORS["E"]
    pink_fg = _ICON_COLORS["P"]

    if cab_x >= 9 and cab_x1 + 9 < cols and cab_y1 >= 10:
        # Left side: large crimson/gold base present + stacked emerald/gold top present
        lx_base = cab_x - 8
        ly_base = cab_y1 - 3
        _draw_animated_present(surf, lx_base, ly_base, 7, 4, red_fg, gold_fg, star_fg, t, 0.2)
        if ly_base >= 6:
            _draw_animated_present(surf, lx_base + 1, ly_base - 4, 5, 3, emerald_fg, star_fg, gold_fg, t, 1.7)

        # Right side: large cyan/gold base present + stacked pink/crimson top present
        rx_base = cab_x1 + 2
        ry_base = cab_y1 - 3
        _draw_animated_present(surf, rx_base, ry_base, 7, 4, cyan_fg, gold_fg, star_fg, t, 2.5)
        if ry_base >= 6:
            _draw_animated_present(surf, rx_base + 1, ry_base - 4, 5, 3, red_fg, pink_fg, star_fg, t, 0.9)

        # Extra outer pine trees & mini gifts when wide side margins allow (cols >= cab_w + 26)
        if cab_x >= 16 and cab_x1 + 16 < cols:
            tree_rows = (
                "   ★   ",
                "  /▲\\  ",
                " /o▓*\\ ",
                "/•▓▓▓o\\",
                "  ░║░  ",
            )
            base_y = cab_y1 - 4
            for side_idx, tx in enumerate((cab_x - 16, cab_x1 + 10)):
                if base_y < 1 or base_y + len(tree_rows) > rows:
                    continue
                for r_i, line in enumerate(tree_rows):
                    gy = base_y + r_i
                    for c_i, ch in enumerate(line):
                        if ch == " ":
                            continue
                        gx = tx + c_i
                        if ch == "★":
                            fg = glow_lut[glow_max]
                            attrs = 1
                        elif ch in ("o", "*", "•"):
                            fg = fairy_colors[(c_i + r_i + tw + side_idx) % len(fairy_colors)]
                            attrs = 1 if ((tw + c_i + side_idx) & 1) == 0 else 0
                        elif ch == "║":
                            fg = wood_fg
                            attrs = 0
                        elif ch == "░":
                            fg = snow_hi
                            attrs = 2
                        elif ch in ("/", "\\") and r_i in (1, 2):
                            fg = snow_hi if ((c_i + r_i) & 1) == 0 else pine_hi
                            attrs = 0
                        else:
                            fg = pine_hi if r_i <= 2 else pine_mid
                            attrs = 0
                        surf.set_glyph(gx, gy, ch, fg=fg, attrs=attrs)

    # Animated mini wrapped gifts nestled along the bottom snowbank beneath the cabinet
    if cab_y1 + 2 < rows and cab_w >= 46:
        py_bot = cab_y1 + 1
        mini_specs = (
            (cab_x + 9, red_fg, gold_fg, 0.4),
            (cab_x + cab_w // 2 - 2, emerald_fg, star_fg, 1.9),
            (cab_x1 - 13, cyan_fg, gold_fg, 3.1),
        )
        for mx, w_fg, r_fg, ph in mini_specs:
            tw_b = int(t * 3.0 + ph * 2.0) & 3
            bow = "✦" if tw_b == 0 else "⋈"
            surf.set_glyph(mx + 1, py_bot, "╭", fg=r_fg, attrs=1)
            surf.set_glyph(mx + 2, py_bot, bow, fg=star_fg if tw_b == 0 else r_fg, attrs=1)
            surf.set_glyph(mx + 3, py_bot, "╮", fg=r_fg, attrs=1)
            if py_bot + 1 < rows:
                surf.draw_text(mx, py_bot + 1, "└", fg=w_fg, bg=None, attrs=0)
                surf.draw_text(mx + 1, py_bot + 1, "▒", fg=w_fg, bg=None, attrs=2)
                surf.draw_text(mx + 2, py_bot + 1, "╬", fg=r_fg, bg=None, attrs=1)
                surf.draw_text(mx + 3, py_bot + 1, "▒", fg=w_fg, bg=None, attrs=2)
                surf.draw_text(mx + 4, py_bot + 1, "┘", fg=w_fg, bg=None, attrs=0)


def create_renderer(palette: str = PALETTES[0]) -> Callable[[DiffSurface, float, float], None]:
    """Build the Advent Calendar renderer bound to the selected palette."""
    theme = _THEMES.get(palette, _THEMES[PALETTES[0]])

    frame_lut = build_oklab_lut(theme["frame_stops"], size=48)  # type: ignore[arg-type]
    door_lut = build_oklab_lut(theme["door_stops"], size=48)    # type: ignore[arg-type]
    glow_lut = build_oklab_lut(theme["glow_stops"], size=48)    # type: ignore[arg-type]
    pine_lut = build_oklab_lut(theme["pine_stops"], size=32)    # type: ignore[arg-type]
    snow_lut = build_oklab_lut(theme["snow_stops"], size=48)    # type: ignore[arg-type]

    wood_fg: RGB = theme["wood_fg"]            # type: ignore[assignment]
    trim_fg: RGB = theme["trim_fg"]            # type: ignore[assignment]
    mullion_fg: RGB = theme["mullion_fg"]      # type: ignore[assignment]
    crest_fg: RGB = theme["crest_fg"]          # type: ignore[assignment]
    sub_fg: RGB = theme["sub_fg"]              # type: ignore[assignment]
    num_fg: RGB = theme["num_fg"]              # type: ignore[assignment]
    num_hi: RGB = theme["num_hi"]              # type: ignore[assignment]
    drift_fg: RGB = theme["drift_fg"]          # type: ignore[assignment]
    fairy_colors: list[RGB] = theme["fairy_colors"]  # type: ignore[assignment]

    frame_mid = frame_lut[len(frame_lut) // 2]
    frame_hi = frame_lut[-1]
    pine_mid = pine_lut[len(pine_lut) // 2]
    pine_hi = pine_lut[-1]
    snow_head_fg = snow_lut[-1]
    snow_mid_fg = snow_lut[int(len(snow_lut) * 0.62)]
    snow_dim_fg = snow_lut[int(len(snow_lut) * 0.24)]

    star_seeds = tuple(
        (
            hash2d(i, 19, 7),
            hash2d(i, 31, 13),
            1.4 + hash2d(i, 53, 29) * 2.4,
            hash2d(i, 73, 41) * math.tau,
            i,
        )
        for i in range(28)
    )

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
        roof_h = L["roof_h"]
        mode = L["mode"]

        cab_x1 = cab_x + cab_w - 1
        cab_y1 = cab_y + cab_h - 1
        roof_top_y = max(0, cab_y - roof_h)
        tc = t % _CYCLE_DUR

        # ------------------------------------------------------------------
        # Layer 1: Starlit Winter Sky + Layered Drifting Snowfall (bg=None)
        # ------------------------------------------------------------------
        for sx_f, sy_f, tw_freq, tw_off, idx in star_seeds:
            sx = int(sx_f * cols)
            sy = int(sy_f * rows)
            if sy <= 2 or sy >= rows - 1:
                continue
            if cab_x - 9 <= sx <= cab_x1 + 9 and roof_top_y - 1 <= sy <= cab_y1 + 2:
                continue
            tw = 0.5 + 0.5 * math.sin(t * tw_freq + tw_off)
            if tw < 0.35:
                continue
            if tw > 0.88:
                surf.set_glyph(sx, sy, "✦" if (idx & 1) == 0 else "✧", fg=crest_fg, attrs=1)
            elif tw > 0.62:
                surf.set_glyph(sx, sy, "+", fg=snow_mid_fg, attrs=0)
            else:
                surf.set_glyph(sx, sy, "·", fg=snow_dim_fg, attrs=2)

        snow_tick = int(t * 2.5)
        for x in range(0, cols):
            in_cab_x = cab_x - 3 <= x <= cab_x1 + 3
            if hash2d(x, 11, 7) < (0.72 if in_cab_x else 0.56):
                continue
            speed = 2.4 + hash2d(x, 23, 13) * 3.2
            trail_len = 2.2 + hash2d(x, 37, 17) * 2.4
            phase = hash2d(x, 59, 19) * (rows + trail_len)
            head_y = (phase + t * speed) % (rows + trail_len)
            sway = int(round(math.sin(t * 0.85 + x * 0.45) * 0.85))
            sx = x + sway
            if not (0 <= sx < cols):
                continue

            for y in range(2, rows):
                if cab_x - 8 <= sx <= cab_x1 + 8 and roof_top_y <= y <= cab_y1 + 1:
                    continue
                dist = head_y - y
                if dist < 0.0 or dist > trail_len:
                    continue
                energy = 1.0 - dist / trail_len
                if dist < 1.0:
                    glyph = _SNOW_HEADS[int(hash2d(x, y, snow_tick // 3) * len(_SNOW_HEADS))]
                    surf.set_glyph(sx, y, glyph, fg=snow_head_fg, attrs=1 if energy > 0.85 else 0)
                elif energy > 0.45:
                    surf.set_glyph(sx, y, "·", fg=snow_mid_fg, attrs=0)
                else:
                    surf.set_glyph(sx, y, ".", fg=snow_dim_fg, attrs=2)

        # Sculpted snowbank & frost sparkle along bottom beneath cabinet
        drift_y = cab_y1 + 2
        if drift_y < rows:
            span_l = max(1, cab_x - 14)
            span_r = min(cols - 1, cab_x1 + 15)
            mid_x = cab_x + cab_w * 0.5
            half_w = max(1.0, (span_r - span_l) * 0.52)
            for x in range(span_l, span_r):
                rel = abs((x - mid_x) / half_w)
                if rel < 1.0:
                    crest_h = math.cos(rel * math.pi * 0.5)
                    if hash2d(x, drift_y, 41) < crest_h * 0.92:
                        if crest_h > 0.72 and ((x + int(t * 2)) % 11 == 0):
                            surf.set_glyph(x, drift_y, "✧", fg=snow_head_fg, attrs=1)
                        elif crest_h > 0.55:
                            surf.set_glyph(x, drift_y, "▒" if (x & 1) == 0 else "░", fg=drift_fg, attrs=0)
                        else:
                            surf.set_glyph(x, drift_y, "~" if (x & 1) == 0 else "_", fg=drift_fg, attrs=2)
                    if drift_y + 1 < rows and rel < 0.82 and hash2d(x, drift_y + 1, 53) > rel * 0.65:
                        surf.set_glyph(x, drift_y + 1, "░" if rel < 0.45 else "·", fg=snow_dim_fg, attrs=2)

        # ------------------------------------------------------------------
        # Layer 2: Top Christmas Lights, Chalet Roof, Presents & Frame
        # ------------------------------------------------------------------
        _draw_christmas_lights_top(surf, cab_x, cab_y, cab_w, roof_h, t, wood_fg, fairy_colors)
        _draw_chalet_roof(
            surf, cab_x, cab_y, cab_w, roof_h, t,
            frame_mid, wood_fg, crest_fg,
            snow_head_fg, snow_mid_fg, pine_mid, pine_hi, fairy_colors,
        )
        _draw_side_scenery(
            surf, cab_x, cab_y, cab_w, cab_h, t,
            frame_mid, wood_fg, glow_lut, pine_mid, pine_hi, snow_head_fg, fairy_colors,
        )

        surf.draw_box(cab_x, cab_y, cab_w, cab_h, fg=frame_mid, bg=None, attrs=0, style="double")
        for cx, cy in ((cab_x, cab_y), (cab_x1, cab_y), (cab_x, cab_y1), (cab_x1, cab_y1)):
            corner_ch = surf.back[cy][cx][0]
            surf.set_glyph(cx, cy, corner_ch, fg=frame_hi, attrs=1)

        if cab_y1 + 1 < rows:
            foot_l = cab_x + 3
            foot_r = cab_x1 - 3
            if foot_r > foot_l + 6:
                surf.draw_text(foot_l - 1, cab_y1 + 1, "╚╩╝", fg=frame_mid, bg=None, attrs=0)
                surf.draw_text(foot_r - 1, cab_y1 + 1, "╚╩╝", fg=frame_mid, bg=None, attrs=0)

        if pad_x >= 2:
            for ry in range(cab_y + 1, cab_y1):
                mod = (ry - cab_y) % 6
                trim_ch = "◈" if mod == 3 else ("▒" if mod == 0 else "░")
                trim_at = 0 if trim_ch == "◈" else 2
                surf.set_glyph(cab_x + 1, ry, trim_ch, fg=frame_hi if trim_ch == "◈" else trim_fg, attrs=trim_at)
                surf.set_glyph(cab_x1 - 1, ry, trim_ch, fg=frame_hi if trim_ch == "◈" else trim_fg, attrs=trim_at)
        if pad_y >= 2:
            for rx in range(cab_x + 2, cab_x1 - 1):
                trim_ch = "·" if ((rx - cab_x) % 4 == 0) else "░"
                surf.set_glyph(rx, cab_y + 1, trim_ch, fg=trim_fg, attrs=2)
                surf.set_glyph(rx, cab_y1 - 1, trim_ch, fg=trim_fg, attrs=2)

        # Internal recessed wood/brass grid mullions between cubbies
        start_x = cab_x + pad_x
        start_y = cab_y + pad_y
        if gap_x == 1 and gap_y == 1:
            grid_x0 = start_x
            grid_x1 = start_x + 6 * door_w + 5 * gap_x - 1
            grid_y0 = start_y
            grid_y1 = start_y + 4 * door_h + 3 * gap_y - 1
            for col_sep in range(1, 6):
                mx = start_x + col_sep * (door_w + gap_x) - 1
                for ry in range(grid_y0, grid_y1 + 1):
                    surf.set_glyph(mx, ry, "│", fg=mullion_fg, attrs=2)
            for row_sep in range(1, 4):
                my = start_y + row_sep * (door_h + gap_y) - 1
                for rx in range(grid_x0, grid_x1 + 1):
                    surf.set_glyph(rx, my, "─", fg=mullion_fg, attrs=2)
            for row_sep in range(1, 4):
                my = start_y + row_sep * (door_h + gap_y) - 1
                for col_sep in range(1, 6):
                    mx = start_x + col_sep * (door_w + gap_x) - 1
                    surf.set_glyph(mx, my, "┼", fg=frame_mid, attrs=2)

        # ------------------------------------------------------------------
        # Layer 3: Compact Day Counter Plaque & Embedded Progress Bar
        # ------------------------------------------------------------------
        opened_count = 0
        next_idx = -1
        for i in range(24):
            oa, _ = _door_open_amount(i, tc)
            if oa > 0.5:
                opened_count += 1
            elif next_idx == -1 and oa <= 0.01 and tc < _CLOSE_START:
                next_idx = i

        plaque = f"╡ ✦ {opened_count:02d}/24 ✦ ╞"
        if len(plaque) + 6 <= cab_w:
            px = cab_x + (cab_w - len(plaque)) // 2
            surf.draw_text(px, cab_y, plaque, fg=sub_fg, bg=None, attrs=1)

        if cab_w >= 44:
            bar_w = 24
            filled = opened_count
            bar_len = bar_w + 4
            bx = cab_x + (cab_w - bar_len) // 2
            surf.draw_text(bx, cab_y1, "╡ ", fg=frame_hi, bg=None, attrs=1)
            if filled > 0:
                surf.draw_text(bx + 2, cab_y1, "━" * filled, fg=crest_fg, bg=None, attrs=1)
            if filled < bar_w:
                surf.draw_text(bx + 2 + filled, cab_y1, "─" * (bar_w - filled), fg=wood_fg, bg=None, attrs=2)
            surf.draw_text(bx + 2 + bar_w, cab_y1, " ╞", fg=frame_hi, bg=None, attrs=1)

        # ------------------------------------------------------------------
        # Layer 4: 6x4 Grid of 24 Doors
        # ------------------------------------------------------------------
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
                    wood_fg=wood_fg,
                    num_fg=num_fg,
                    num_hi=num_hi,
                )

    return _render


def main() -> None:
    """CLI entry point for standalone Advent Calendar execution."""
    run_standalone(create_renderer, TITLE, DESCRIPTION, PALETTES)
