"""Glowing Evergreen Christmas Tree — ANSI character art & shaded-block animation."""

from __future__ import annotations

import math
from dataclasses import dataclass
from typing import Callable

from christmas_bundle.engine import (
    DiffSurface,
    add_rgb,
    build_oklab_lut,
    clamp,
    hash2d,
    lerp_rgb,
    run_standalone,
    scale_rgb,
    smoothstep,
)

SLUG = "tree"
TITLE = "Glowing Evergreen Christmas Tree"
DESCRIPTION = (
    "Multi-tiered ANSI pine tree adorned with chasing fairy lights and needle-glow "
    "halos, flickering clip-on candles, ribbon bows, glass baubles, candy canes, "
    "jingle bells, glistening bough icicles, animated gifts, and Matrix snowfall."
)
MODALITY = "ANSI Character Art + Shaded Blocks"
PALETTES = ("classic", "frost", "hearth")

RGB = tuple[int, int, int]


@dataclass(frozen=True)
class _PaletteSpec:
    pine_stops: tuple[RGB, ...]
    star_core: RGB
    star_ray: RGB
    star_halo: RGB
    tinsel_stops: tuple[RGB, ...]
    light_colors: tuple[RGB, ...]
    ornament_colors: tuple[RGB, ...]
    trunk_dark: RGB
    trunk_mid: RGB
    trunk_light: RGB
    snow_stops: tuple[RGB, ...]
    gift_schemes: tuple[tuple[RGB, RGB], ...]  # (box_fg, ribbon_fg)
    sky_star_fg: RGB


_PALETTE_SPECS: dict[str, _PaletteSpec] = {
    "classic": _PaletteSpec(
        pine_stops=((12, 46, 26), (20, 108, 52), (56, 188, 90), (146, 238, 168)),
        star_core=(255, 250, 206),
        star_ray=(255, 210, 74),
        star_halo=(202, 138, 34),
        tinsel_stops=((148, 114, 48), (242, 198, 92), (255, 246, 208)),
        light_colors=(
            (255, 76, 88),
            (255, 214, 78),
            (74, 216, 255),
            (102, 248, 152),
            (255, 118, 214),
        ),
        ornament_colors=(
            (238, 58, 72),
            (246, 196, 62),
            (66, 182, 248),
            (218, 86, 224),
        ),
        trunk_dark=(68, 42, 22),
        trunk_mid=(112, 68, 34),
        trunk_light=(156, 98, 48),
        snow_stops=((98, 138, 182), (186, 218, 246), (242, 250, 255)),
        gift_schemes=(
            ((220, 56, 68), (255, 216, 86)),
            ((68, 162, 242), (234, 244, 255)),
            ((54, 186, 104), (255, 212, 84)),
        ),
        sky_star_fg=(142, 174, 214),
    ),
    "frost": _PaletteSpec(
        pine_stops=((14, 42, 68), (28, 108, 146), (92, 196, 226), (204, 246, 255)),
        star_core=(246, 252, 255),
        star_ray=(126, 232, 255),
        star_halo=(132, 154, 238),
        tinsel_stops=((110, 164, 214), (190, 234, 255), (250, 254, 255)),
        light_colors=(
            (108, 242, 255),
            (158, 174, 255),
            (216, 158, 255),
            (242, 250, 255),
            (96, 255, 214),
        ),
        ornament_colors=(
            (96, 226, 255),
            (164, 156, 255),
            (232, 244, 255),
            (116, 248, 206),
        ),
        trunk_dark=(62, 56, 68),
        trunk_mid=(96, 88, 102),
        trunk_light=(138, 128, 146),
        snow_stops=((92, 138, 198), (184, 224, 252), (244, 252, 255)),
        gift_schemes=(
            ((108, 152, 248), (240, 250, 255)),
            ((78, 214, 238), (218, 246, 255)),
            ((164, 134, 242), (236, 248, 255)),
        ),
        sky_star_fg=(154, 196, 244),
    ),
    "hearth": _PaletteSpec(
        pine_stops=((32, 42, 18), (58, 102, 38), (114, 174, 62), (214, 192, 92)),
        star_core=(255, 242, 186),
        star_ray=(255, 176, 54),
        star_halo=(214, 98, 32),
        tinsel_stops=((158, 92, 34), (244, 172, 64), (255, 236, 174)),
        light_colors=(
            (255, 196, 68),
            (250, 78, 58),
            (255, 142, 58),
            (255, 236, 184),
            (226, 68, 112),
        ),
        ornament_colors=(
            (242, 72, 56),
            (252, 184, 58),
            (232, 118, 48),
            (218, 68, 106),
        ),
        trunk_dark=(76, 38, 18),
        trunk_mid=(124, 64, 30),
        trunk_light=(174, 96, 44),
        snow_stops=((128, 116, 122), (212, 196, 184), (252, 242, 226)),
        gift_schemes=(
            ((224, 64, 54), (255, 206, 82)),
            ((232, 148, 46), (255, 238, 186)),
            ((82, 158, 72), (255, 196, 78)),
        ),
        sky_star_fg=(212, 168, 124),
    ),
}


@dataclass(frozen=True)
class _NeedleCell:
    x: int
    y: int
    glyph: str
    fg: RGB
    attrs: int
    is_tip: bool
    tip_phase: float
    alt_glyph: str


@dataclass(frozen=True)
class _TinselCell:
    x: int
    y: int
    u: float
    garland_idx: int


@dataclass(frozen=True)
class _FairyLight:
    x: int
    y: int
    color_idx: int
    phase: float
    freq: float
    halo_cells: tuple[tuple[int, int, int], ...]  # (x, y, dist_sq)


@dataclass(frozen=True)
class _Ornament:
    x: int
    y: int
    color_idx: int
    glyph: str
    phase: float


@dataclass(frozen=True)
class _DetailedDecor:
    kind: str  # "candle", "bow", "bauble", "cane", "bell"
    x: int
    y: int
    color_idx: int
    phase: float
    halo_cells: tuple[tuple[int, int, int], ...]


@dataclass(frozen=True)
class _IcicleDrop:
    x: int
    y: int
    length: int
    phase: float


@dataclass(frozen=True)
class _StaticCell:
    x: int
    y: int
    glyph: str
    fg: RGB
    attrs: int


@dataclass(frozen=True)
class _GiftBox:
    x: int
    y: int
    w: int
    h: int
    scheme_idx: int
    phase: float


@dataclass(frozen=True)
class _SkyStar:
    x: int
    y: int
    phase: float
    freq: float


@dataclass(frozen=True)
class _SnowColumn:
    x: int
    speed: float
    phase: float
    drift_amp: float
    trail_len: int


@dataclass
class _SceneCache:
    cols: int
    rows: int
    cx: int
    star_y: int
    tree_top: int
    tree_bot: int
    needles: tuple[_NeedleCell, ...]
    needle_lookup: dict[tuple[int, int], _NeedleCell]
    tinsel: tuple[_TinselCell, ...]
    lights: tuple[_FairyLight, ...]
    ornaments: tuple[_Ornament, ...]
    detailed_decor: tuple[_DetailedDecor, ...]
    icicles: tuple[_IcicleDrop, ...]
    trunk_cells: tuple[_StaticCell, ...]
    snow_cells: tuple[_StaticCell, ...]
    gifts: tuple[_GiftBox, ...]
    sky_stars: tuple[_SkyStar, ...]
    snow_columns: tuple[_SnowColumn, ...]
    occupied: frozenset[tuple[int, int]]


def _build_scene_cache(
    cols: int,
    rows: int,
    spec: _PaletteSpec,
    pine_lut: list[RGB],
    snow_lut: list[RGB],
) -> _SceneCache:
    cx = cols // 2
    star_y = max(2, int(rows * 0.11))
    ground_y = rows - max(2, int(rows * 0.08))
    trunk_h = 3 if rows < 28 else 4
    tree_top = star_y + (2 if rows >= 22 else 1)
    tree_bot = max(tree_top + 6, ground_y - trunk_h - 1)
    tree_h = max(6, tree_bot - tree_top + 1)

    max_hw = int(clamp(min(cols * 0.23, tree_h * 0.92), 9, 25))
    num_tiers = 5 if tree_h >= 18 else 4

    pine_max = len(pine_lut) - 1
    snow_max = len(snow_lut) - 1

    # 1. Build tiered conical pine silhouette and directional needle glyphs
    needles: list[_NeedleCell] = []
    needle_lookup: dict[tuple[int, int], _NeedleCell] = {}
    row_halfwidths: dict[int, int] = {}
    occupied_set: set[tuple[int, int]] = set()

    for y in range(tree_top, tree_bot + 1):
        v = (y - tree_top) / max(1, tree_bot - tree_top)
        tier_pos = v * num_tiers
        tier_idx = min(num_tiers - 1, int(tier_pos))
        tier_u = tier_pos - tier_idx

        cone_w = 1.1 + (max_hw - 1.1) * (v ** 0.88)
        # Scalloped tier flare: narrower tuck at top of each tier, broad bough skirt near bottom
        flare = 0.66 + 0.40 * math.sin(min(1.0, tier_u * 1.08) * (math.pi * 0.62))
        if tier_idx == 0:
            flare = 0.58 + 0.44 * tier_u
        jitter = (hash2d(y, tier_idx, 101) - 0.5) * 1.1
        if y == tree_top and tree_h >= 12:
            row_hw = 0
        elif y == tree_top + 1 and tree_h >= 14:
            row_hw = 1
        else:
            row_hw = max(0 if v < 0.03 else 1, int(round(cone_w * flare + jitter)))
        row_halfwidths[y] = row_hw

        for x in range(cx - row_hw, cx + row_hw + 1):
            if not (0 <= x < cols and 0 <= y < rows):
                continue
            dx = x - cx
            u = dx / max(1, row_hw) if row_hw > 0 else 0.0
            au = abs(u)
            h = hash2d(x, y, 211)
            h2 = hash2d(x, y, 307)

            # Depth gradient: darker inside core & under upper tier, brighter at tips & skirts
            depth = 0.22 + 0.46 * (au ** 0.85) + 0.24 * tier_u + (h - 0.5) * 0.18
            if row_hw <= 1:
                depth = max(depth, 0.72)
            depth = clamp(depth, 0.05, 0.96)

            is_edge = abs(dx) == row_hw
            is_skirt = tier_u > 0.78 and au > 0.42
            is_tip = is_edge or (is_skirt and h > 0.55)

            if y == tree_top and dx == 0:
                glyph = "^"
                alt_glyph = "*"
                attrs = 1
                depth = 0.92
            elif is_edge:
                if dx < 0:
                    glyph = "/" if h > 0.22 else "*"
                    alt_glyph = "~" if h > 0.5 else "/"
                else:
                    glyph = "\\" if h > 0.22 else "*"
                    alt_glyph = "~" if h > 0.5 else "\\"
                attrs = 0 if depth < 0.78 else 1
            elif is_skirt:
                glyph = "^" if h > 0.6 else ("v" if h > 0.3 else "~")
                alt_glyph = "*" if h > 0.5 else "^"
                attrs = 0
            elif depth < 0.34:
                # Deep interior bough shadow with selective shaded blocks
                glyph = "░" if h > 0.42 else "▒"
                alt_glyph = glyph
                attrs = 2
            elif depth < 0.56:
                if h < 0.26:
                    glyph = "▒"
                elif dx < 0:
                    glyph = "/" if h2 > 0.45 else "^"
                elif dx > 0:
                    glyph = "\\" if h2 > 0.45 else "^"
                else:
                    glyph = "^" if h2 > 0.5 else "*"
                alt_glyph = glyph
                attrs = 0
            else:
                if h < 0.14:
                    glyph = "*"
                elif h < 0.34:
                    glyph = "~"
                elif dx < 0:
                    glyph = "/" if h2 > 0.35 else "^"
                elif dx > 0:
                    glyph = "\\" if h2 > 0.35 else "^"
                else:
                    glyph = "^"
                alt_glyph = "*" if glyph != "*" else "~"
                attrs = 1 if depth > 0.84 and h2 > 0.6 else 0

            fg = pine_lut[int(depth * pine_max)]
            nc = _NeedleCell(
                x=x,
                y=y,
                glyph=glyph,
                fg=fg,
                attrs=attrs,
                is_tip=is_tip,
                tip_phase=hash2d(x, y, 409) * math.tau,
                alt_glyph=alt_glyph,
            )
            needles.append(nc)
            needle_lookup[(x, y)] = nc
            occupied_set.add((x, y))

    # 2. Shimmering diagonal tinsel & pearl-bead garlands draping across tiers
    tinsel_cells: list[_TinselCell] = []
    tinsel_coords: set[tuple[int, int]] = set()
    num_garlands = 5 if tree_h >= 18 else (4 if tree_h >= 14 else 3)
    for g in range(num_garlands):
        v_start = 0.14 + g * (0.72 / max(1, num_garlands - 1))
        y_base = tree_top + v_start * (tree_bot - tree_top)
        slope = (2.5 if g % 2 == 0 else -2.5) * (tree_h / 22.0)
        sag = 1.65 * (tree_h / 22.0)
        steps = max(28, max_hw * 3)
        for s in range(steps + 1):
            u = -0.88 + 1.76 * (s / steps)
            gy = int(round(y_base + slope * u + sag * (1.0 - u * u)))
            hw = row_halfwidths.get(gy)
            if hw is None or hw < 2:
                continue
            gx = int(round(cx + u * (hw - 0.6)))
            if (gx, gy) in needle_lookup and (gx, gy) not in tinsel_coords:
                tinsel_coords.add((gx, gy))
                tinsel_cells.append(_TinselCell(x=gx, y=gy, u=u, garland_idx=g))

    # 3a. Multi-cell detailed lighted decorations (clip-on candles, bows, baubles, candy canes, bells)
    detailed_decor: list[_DetailedDecor] = []
    decor_footprint: set[tuple[int, int]] = set()
    decor_kinds = ("candle", "bow", "bauble", "bell", "cane")
    target_detailed = 12 if tree_h >= 18 else (7 if tree_h >= 13 else 4)

    decor_candidates: list[tuple[int, int]] = []
    for y in range(tree_top + 4, tree_bot - 1):
        hw = row_halfwidths.get(y, 0)
        if hw < 5:
            continue
        for x in range(cx - hw + 2, cx + hw - 1):
            if (x, y) in needle_lookup and (x, y) not in tinsel_coords:
                decor_candidates.append((x, y))
    decor_candidates.sort(key=lambda p: hash2d(p[0], p[1], 521))

    placed_detailed: list[tuple[int, int]] = []
    for x, y in decor_candidates:
        if len(detailed_decor) >= target_detailed:
            break
        # Ensure clean 3x2 / 3x3 breathing room from other detailed pieces
        too_close = False
        for px, py in placed_detailed:
            dx = (x - px) * 0.45
            dy = y - py
            if dx * dx + dy * dy < 11.5:
                too_close = True
                break
        if too_close:
            continue
        # Verify surrounding cells are inside the tree foliage
        if (x - 1, y) not in needle_lookup or (x + 1, y) not in needle_lookup or (x, y - 1) not in needle_lookup:
            continue

        idx = len(detailed_decor)
        kind = decor_kinds[idx % len(decor_kinds)]
        halo: list[tuple[int, int, int]] = []
        if kind in ("candle", "bauble", "bell"):
            for oy in range(-2, 2):
                for ox in range(-3, 4):
                    if ox == 0 and oy == 0:
                        continue
                    nx, ny = x + ox, y + oy
                    if (nx, ny) in needle_lookup and (nx, ny) not in tinsel_coords:
                        dsq = ox * ox + oy * oy * 2
                        if dsq <= 6:
                            halo.append((nx, ny, dsq))

        detailed_decor.append(
            _DetailedDecor(
                kind=kind,
                x=x,
                y=y,
                color_idx=idx % len(spec.ornament_colors),
                phase=hash2d(x, y, 547) * math.tau,
                halo_cells=tuple(halo),
            )
        )
        placed_detailed.append((x, y))
        for fy in range(y - 1, y + 2):
            for fx in range(x - 1, x + 2):
                decor_footprint.add((fx, fy))

    # 3b. Glistening crystal icicle drops hanging off outer tier bough tips
    icicles: list[_IcicleDrop] = []
    for y in range(tree_top + 4, tree_bot):
        hw = row_halfwidths.get(y, 0)
        hw_next = row_halfwidths.get(y + 1, 0)
        # Detect scalloped tier bough tips (where width steps inward right below)
        if hw >= 5 and hw_next < hw:
            for side in (-1, 1):
                ix = cx + side * hw
                iy = y + 1
                if 1 <= ix < cols - 1 and 1 <= iy < tree_bot and (ix, iy) not in needle_lookup:
                    drop_len = 2 if (tree_h >= 18 and (y % 2 == 0) and (ix, iy + 1) not in needle_lookup) else 1
                    icicles.append(_IcicleDrop(x=ix, y=iy, length=drop_len, phase=hash2d(ix, iy, 587) * math.tau))
                    for d in range(drop_len):
                        occupied_set.add((ix, iy + d))

    # 3c. Dense chasing fairy lights with additive needle halos + glossy miniature ornaments
    lights: list[_FairyLight] = []
    ornaments: list[_Ornament] = []
    used_decor: set[tuple[int, int]] = set(tinsel_coords) | decor_footprint

    target_lights = 36 if tree_h >= 18 else 22
    target_ornaments = 14 if tree_h >= 18 else 8
    candidates: list[tuple[int, int]] = []
    for y in range(tree_top + 2, tree_bot):
        hw = row_halfwidths.get(y, 0)
        if hw < 2:
            continue
        for x in range(cx - hw + 1, cx + hw):
            if (x, y) in needle_lookup and (x, y) not in used_decor:
                candidates.append((x, y))

    # Deterministic stratified selection for balanced sparkling distribution
    candidates.sort(key=lambda p: hash2d(p[0], p[1], 613))
    min_dist_sq = 3.8 if tree_h >= 18 else 3.2
    placed: list[tuple[int, int]] = []

    for x, y in candidates:
        too_close = False
        for px, py in placed:
            dx = (x - px) * 0.55
            dy = y - py
            if dx * dx + dy * dy < min_dist_sq:
                too_close = True
                break
        if too_close:
            continue
        placed.append((x, y))

        if len(lights) < target_lights and (len(placed) % 4 != 0 or len(ornaments) >= target_ornaments):
            halo = []
            for oy in range(-1, 2):
                for ox in range(-2, 3):
                    if ox == 0 and oy == 0:
                        continue
                    nx, ny = x + ox, y + oy
                    if (nx, ny) in needle_lookup and (nx, ny) not in tinsel_coords:
                        dsq = ox * ox + oy * oy * 2
                        if dsq <= 4:
                            halo.append((nx, ny, dsq))
            idx = len(lights)
            lights.append(
                _FairyLight(
                    x=x,
                    y=y,
                    color_idx=idx % len(spec.light_colors),
                    phase=hash2d(x, y, 701) * math.tau,
                    freq=2.2 + hash2d(x, y, 733) * 2.1,
                    halo_cells=tuple(halo),
                )
            )
        elif len(ornaments) < target_ornaments:
            idx = len(ornaments)
            orn_glyph = ("●", "◎", "◈", "○")[idx % 4]
            ornaments.append(
                _Ornament(
                    x=x,
                    y=y,
                    color_idx=idx % len(spec.ornament_colors),
                    glyph=orn_glyph,
                    phase=hash2d(x, y, 809) * math.tau,
                )
            )
        if len(lights) >= target_lights and len(ornaments) >= target_ornaments:
            break

    # 4. Sculpted trunk
    trunk_cells: list[_StaticCell] = []
    trunk_hw = 2 if max_hw >= 16 else 1
    trunk_top = tree_bot + 1
    trunk_bot = ground_y - 1
    for y in range(trunk_top, trunk_bot + 1):
        is_shadow = y == trunk_top
        for dx in range(-trunk_hw, trunk_hw + 1):
            x = cx + dx
            if not (0 <= x < cols and 0 <= y < rows):
                continue
            adx = abs(dx)
            if trunk_hw == 2 and adx == 2:
                glyph = "░"
                fg = spec.trunk_dark
                attrs = 2
            elif adx == 1:
                glyph = "▓"
                fg = spec.trunk_dark if is_shadow else spec.trunk_mid
                attrs = 2 if is_shadow else 0
            else:
                glyph = "█"
                fg = spec.trunk_mid if is_shadow else spec.trunk_light
                attrs = 0
            trunk_cells.append(_StaticCell(x=x, y=y, glyph=glyph, fg=fg, attrs=attrs))
            occupied_set.add((x, y))

    # 5. Curved moonlit snowdrift base
    snow_cells: list[_StaticCell] = []
    drift_hw = min(cols // 2 - 2, max_hw + 11)
    for x in range(cx - drift_hw, cx + drift_hw + 1):
        if not (0 <= x < cols):
            continue
        nx = (x - cx) / max(1, drift_hw)
        # Gentle central mound tapering smoothly to edges
        mound = math.cos(nx * math.pi * 0.5)
        crest_y = int(round(ground_y - 0.8 * mound + 0.35 * math.sin(nx * 5.0)))
        crest_y = max(trunk_bot + 1, min(rows - 1, crest_y))
        edge_fade = 1.0 - smoothstep(0.75, 1.0, abs(nx))
        if edge_fade <= 0.08:
            continue

        for y in range(crest_y, rows):
            if y == crest_y:
                slope = -math.sin(nx * math.pi * 0.5)
                if abs(nx) > 0.84:
                    glyph = "." if hash2d(x, y, 911) > 0.4 else "_"
                    attrs = 2
                    fg = snow_lut[int(0.45 * snow_max)]
                else:
                    glyph = "_" if abs(slope) < 0.35 else "~"
                    attrs = 1 if abs(nx) < 0.55 else 0
                    fg = snow_lut[snow_max]
            else:
                depth = y - crest_y
                if abs(nx) > 0.86:
                    continue
                if depth == 1:
                    glyph = "▒" if abs(nx) < 0.62 else "░"
                    attrs = 0 if abs(nx) < 0.55 else 2
                    fg = snow_lut[int(0.68 * snow_max)]
                else:
                    glyph = "░"
                    attrs = 2
                    fg = snow_lut[int(0.32 * snow_max)]
            snow_cells.append(_StaticCell(x=x, y=y, glyph=glyph, fg=fg, attrs=attrs))
            occupied_set.add((x, y))

    # 6. Wrapped animated gift boxes resting cleanly on the snowdrift beside the trunk
    gifts: list[_GiftBox] = []
    gift_specs: list[tuple[int, int, int, int]] = []  # (offset_x, w, h, scheme)
    if cols >= 96 and rows >= 28:
        gift_specs = [
            (-trunk_hw - 16, 5, 2, 2),
            (-trunk_hw - 9, 7, 3, 0),
            (trunk_hw + 3, 7, 3, 1),
            (trunk_hw + 12, 5, 2, 2),
        ]
    elif cols >= 78 and rows >= 24:
        gift_specs = [
            (-trunk_hw - 9, 7, 3, 0),
            (trunk_hw + 3, 5, 3, 1),
            (trunk_hw + 10, 5, 2, 2),
        ]
    else:
        gift_specs = [
            (-trunk_hw - 7, 5, 2, 0),
            (trunk_hw + 3, 5, 2, 1),
        ]
    for idx, (ox, gw, gh, scheme_idx) in enumerate(gift_specs):
        gx = cx + ox
        gy_bot = ground_y
        gy_top = gy_bot - gh + 1
        if gx >= 1 and gx + gw < cols - 1 and gy_top > tree_bot:
            gifts.append(
                _GiftBox(
                    x=gx,
                    y=gy_top,
                    w=gw,
                    h=gh,
                    scheme_idx=scheme_idx % len(spec.gift_schemes),
                    phase=idx * 1.9,
                )
            )
            for gy in range(gy_top - 1, gy_bot + 1):
                for gxx in range(gx, gx + gw):
                    occupied_set.add((gxx, gy))

    # Star footprint reservation
    for sy in range(max(0, star_y - 2), min(rows, star_y + 3)):
        for sx in range(max(0, cx - 3), min(cols, cx + 4)):
            occupied_set.add((sx, sy))

    # 7. Sparse twinkling background stars in quiet sky (outside tree/snow/gifts)
    sky_stars: list[_SkyStar] = []
    for y in range(1, max(2, ground_y - 2)):
        for x in range(1, cols - 1):
            if (x, y) in occupied_set:
                continue
            # Keep comfortable breathing room around tree
            hw_here = row_halfwidths.get(y, 0)
            if tree_top - 1 <= y <= tree_bot + 1 and abs(x - cx) <= hw_here + 3:
                continue
            if hash2d(x, y, 1103) > 0.990:
                sky_stars.append(
                    _SkyStar(
                        x=x,
                        y=y,
                        phase=hash2d(x, y, 1201) * math.tau,
                        freq=0.9 + hash2d(x, y, 1217) * 1.4,
                    )
                )

    # 8. Gentle Matrix-style falling snow columns in open negative space
    snow_cols: list[_SnowColumn] = []
    for x in range(1, cols - 1):
        if hash2d(x, 19, 1301) < 0.72:
            continue
        snow_cols.append(
            _SnowColumn(
                x=x,
                speed=2.4 + hash2d(x, 37, 1319) * 2.8,
                phase=hash2d(x, 59, 1361) * (rows + 8),
                drift_amp=0.6 + hash2d(x, 73, 1381) * 0.8,
                trail_len=2 if hash2d(x, 97, 1409) > 0.45 else 1,
            )
        )

    return _SceneCache(
        cols=cols,
        rows=rows,
        cx=cx,
        star_y=star_y,
        tree_top=tree_top,
        tree_bot=tree_bot,
        needles=tuple(needles),
        needle_lookup=needle_lookup,
        tinsel=tuple(tinsel_cells),
        lights=tuple(lights),
        ornaments=tuple(ornaments),
        detailed_decor=tuple(detailed_decor),
        icicles=tuple(icicles),
        trunk_cells=tuple(trunk_cells),
        snow_cells=tuple(snow_cells),
        gifts=tuple(gifts),
        sky_stars=tuple(sky_stars),
        snow_columns=tuple(snow_cols),
        occupied=frozenset(occupied_set),
    )


def _draw_detailed_decor(surf: DiffSurface, d: _DetailedDecor, spec: _PaletteSpec, t: float) -> None:
    """Draw multi-cell animated lighted decorations directly on pine boughs."""
    x, y = d.x, d.y
    col = spec.ornament_colors[d.color_idx]
    gold = spec.star_ray
    core = spec.star_core
    pulse = 0.5 + 0.5 * math.sin(t * 3.4 + d.phase)
    step = int(t * 4.0 + d.phase) % 4

    if d.kind == "candle":
        # Flickering clip-on tree candle: warm flame above, white wax column, brass clip
        flame_ch = ("✦", "✧", "^", "*")[step]
        flame_fg = lerp_rgb(gold, core, 0.45 + 0.55 * pulse)
        surf.set_glyph(x, y - 1, flame_ch, flame_fg, 1)
        if pulse > 0.65:
            surf.set_glyph(x - 1, y - 1, "·", gold, 2)
            surf.set_glyph(x + 1, y - 1, "·", gold, 2)
        surf.set_glyph(x, y, "│", (248, 250, 255), 1)
        surf.set_glyph(x, y + 1, "╧", gold, 0)
    elif d.kind == "bow":
        # Velvet ribbon bow tied on bough with shimmering gold knot
        knot_ch = "✦" if pulse > 0.72 else "⋈"
        knot_fg = core if pulse > 0.72 else gold
        surf.set_glyph(x - 1, y, "╭", col, 1 if pulse > 0.5 else 0)
        surf.set_glyph(x, y, knot_ch, knot_fg, 1)
        surf.set_glyph(x + 1, y, "╮", col, 1 if pulse > 0.5 else 0)
        surf.set_glyph(x - 1, y + 1, "╱", scale_rgb(col, 0.82), 0)
        surf.set_glyph(x + 1, y + 1, "╲", scale_rgb(col, 0.82), 0)
    elif d.kind == "bauble":
        # Hanging glossy glass ornament with brass cap & specular highlight
        hi = add_rgb(col, (255, 255, 255), 0.35 + 0.35 * pulse)
        surf.set_glyph(x, y - 1, "┬", gold, 1)
        surf.set_glyph(x - 1, y, "(", scale_rgb(col, 0.88), 0)
        surf.set_glyph(x, y, "✧" if pulse > 0.76 else "◉", hi if pulse > 0.76 else col, 1)
        surf.set_glyph(x + 1, y, ")", scale_rgb(col, 0.88), 0)
    elif d.kind == "bell":
        # Golden brass jingle bell with swinging clapper & chime glint
        clapper_dx = (-1, 0, 1, 0)[step]
        surf.set_glyph(x, y - 1, "∩", gold, 1)
        surf.set_glyph(x - 1, y, "/", gold, 0)
        surf.set_glyph(x, y, "▓", lerp_rgb(gold, core, 0.35 + 0.45 * pulse), 1)
        surf.set_glyph(x + 1, y, "\\", gold, 0)
        surf.set_glyph(x + clapper_dx, y + 1, "o", core, 1)
    elif d.kind == "cane":
        # Striped peppermint candy cane with scrolling red/white stripes
        red_top = (step & 1) == 0
        c_a = (242, 62, 72) if red_top else (246, 250, 255)
        c_b = (246, 250, 255) if red_top else (242, 62, 72)
        surf.set_glyph(x, y - 1, "╭", c_a, 1)
        surf.set_glyph(x + 1, y - 1, "╮", c_b, 1)
        surf.set_glyph(x, y, "▓", c_b, 1 if not red_top else 0)
        surf.set_glyph(x, y + 1, "▒", c_a, 1 if red_top else 0)


def _draw_gift(surf: DiffSurface, gift: _GiftBox, spec: _PaletteSpec, t: float) -> None:
    box_fg, ribbon_fg = spec.gift_schemes[gift.scheme_idx]
    x, y, w, h = gift.x, gift.y, gift.w, gift.h
    mid_x = x + w // 2
    ribbon_shimmer = 0.5 + 0.5 * math.sin(t * 2.8 + gift.phase)
    bow_attrs = 1 if ribbon_shimmer > 0.4 else 0
    glint = int(t * 3.5 + gift.phase) & 3

    # Plush ribbon bow tucked cleanly above the lid with twinkle
    if y - 1 >= 0:
        surf.set_glyph(mid_x - 1, y - 1, "╭", ribbon_fg, bow_attrs)
        surf.set_glyph(mid_x, y - 1, "✦" if ribbon_shimmer > 0.68 else "⋈", spec.star_core if ribbon_shimmer > 0.68 else ribbon_fg, 1)
        surf.set_glyph(mid_x + 1, y - 1, "╮", ribbon_fg, bow_attrs)

    # Crisp box-drawn gift body with central ribbon cross
    surf.draw_box(x, y, w, h, fg=box_fg, bg=None, attrs=0, style="single", fill=False)
    surf.set_glyph(mid_x, y, "╦", ribbon_fg, 1)
    surf.set_glyph(mid_x, y + h - 1, "╩", ribbon_fg, 1)
    for ry in range(y + 1, y + h - 1):
        surf.set_glyph(mid_x, ry, "✦" if (glint == 0 and ry == y + h // 2) else "║", spec.star_core if (glint == 0 and ry == y + h // 2) else ribbon_fg, 1)
        for rx in range(x + 1, x + w - 1):
            if rx != mid_x:
                pat = "▒" if ((rx + ry + glint) % 3 == 0) else "░"
                surf.set_glyph(rx, ry, pat, scale_rgb(box_fg, 0.76), 2)


def _draw_star_topper(surf: DiffSurface, cx: int, sy: int, spec: _PaletteSpec, t: float) -> None:
    pulse = 0.5 + 0.5 * math.sin(t * 2.8)
    core_glyph = "★" if pulse > 0.32 else "✦"
    core_fg = lerp_rgb(spec.star_ray, spec.star_core, 0.55 + 0.45 * pulse)
    ray_fg = lerp_rgb(spec.star_halo, spec.star_ray, 0.45 + 0.55 * pulse)
    outer_fg = spec.star_halo

    # 8 diffraction rays around the core
    surf.set_glyph(cx, sy, core_glyph, core_fg, 1)
    surf.set_glyph(cx, sy - 1, "|", ray_fg, 1 if pulse > 0.5 else 0)
    surf.set_glyph(cx, sy + 1, "|", ray_fg, 1 if pulse > 0.5 else 0)
    surf.set_glyph(cx - 1, sy, "-", ray_fg, 1 if pulse > 0.5 else 0)
    surf.set_glyph(cx + 1, sy, "-", ray_fg, 1 if pulse > 0.5 else 0)

    diag_attrs = 1 if pulse > 0.62 else 0
    diag_fg = ray_fg if pulse > 0.45 else outer_fg
    surf.set_glyph(cx - 1, sy - 1, "\\", diag_fg, diag_attrs)
    surf.set_glyph(cx + 1, sy - 1, "/", diag_fg, diag_attrs)
    surf.set_glyph(cx - 1, sy + 1, "/", diag_fg, diag_attrs)
    surf.set_glyph(cx + 1, sy + 1, "\\", diag_fg, diag_attrs)

    # Outer breathing ray tips
    if pulse > 0.35:
        tip_attrs = 0 if pulse > 0.72 else 2
        tip_ch = "✧" if pulse > 0.80 else "·"
        surf.set_glyph(cx - 2, sy, tip_ch, outer_fg, tip_attrs)
        surf.set_glyph(cx + 2, sy, tip_ch, outer_fg, tip_attrs)
        if sy >= 2:
            surf.set_glyph(cx, sy - 2, "·", outer_fg, tip_attrs)
    if pulse > 0.68:
        surf.set_glyph(cx - 3, sy, "·", outer_fg, 2)
        surf.set_glyph(cx + 3, sy, "·", outer_fg, 2)


def create_renderer(palette: str = PALETTES[0]) -> Callable[[DiffSurface, float, float], None]:
    """Create the stateful ANSI Christmas tree frame renderer."""
    spec = _PALETTE_SPECS.get(palette, _PALETTE_SPECS[PALETTES[0]])
    pine_lut = build_oklab_lut(spec.pine_stops, size=64)
    tinsel_lut = build_oklab_lut(spec.tinsel_stops, size=48)
    snow_lut = build_oklab_lut(spec.snow_stops, size=48)
    tinsel_max = len(tinsel_lut) - 1
    snow_max = len(snow_lut) - 1

    cache: _SceneCache | None = None

    def render(surf: DiffSurface, t: float, _dt: float) -> None:
        nonlocal cache
        if cache is None or cache.cols != surf.cols or cache.rows != surf.rows:
            cache = _build_scene_cache(surf.cols, surf.rows, spec, pine_lut, snow_lut)

        surf.clear_back(bg=None)
        cols = cache.cols
        rows = cache.rows

        # Layer 1: Quiet twinkling background sky stars
        for st in cache.sky_stars:
            tw = 0.5 + 0.5 * math.sin(t * st.freq + st.phase)
            if tw < 0.25:
                continue
            ch = "+" if tw > 0.88 else ("·" if tw > 0.5 else ".")
            attrs = 0 if tw > 0.82 else 2
            fg = scale_rgb(spec.sky_star_fg, 0.55 + 0.45 * tw)
            surf.set_glyph(st.x, st.y, ch, fg, attrs)

        # Layer 2: Gentle Matrix-style falling snow columns in open negative space
        flake_fg = snow_lut[snow_max]
        trail_fg = snow_lut[int(snow_max * 0.48)]
        for sc in cache.snow_columns:
            span = rows + 6
            head_f = (sc.phase + t * sc.speed) % span
            hy = int(head_f)
            sway = int(round(math.sin(t * 1.15 + sc.phase) * sc.drift_amp))
            hx = sc.x + sway
            if 0 <= hx < cols and 0 <= hy < rows and (hx, hy) not in cache.occupied:
                flake_ch = "❄" if (sc.x % 7 == 0) else ("*" if (sc.x % 3 == 0) else "·")
                flake_attrs = 1 if (sc.x % 5 == 0) else 0
                surf.set_glyph(hx, hy, flake_ch, flake_fg, flake_attrs)
            for d in range(1, sc.trail_len + 1):
                ty = hy - d
                if 0 <= hx < cols and 0 <= ty < rows and (hx, ty) not in cache.occupied:
                    tr_ch = "'" if d == 1 else "."
                    surf.set_glyph(hx, ty, tr_ch, trail_fg, 2)

        # Layer 3: Multi-tiered pine foliage with subtle wind shimmer on outer tips
        # Compute fairy-light + candle/bauble halo illumination map for lush additive needle glow
        halo_glow: dict[tuple[int, int], tuple[RGB, float]] = {}
        active_lights: list[tuple[_FairyLight, float, RGB]] = []
        for lt in cache.lights:
            # Blend independent twinkle with a gentle top-to-bottom chasing light wave
            tw = 0.5 + 0.5 * math.sin(t * lt.freq + lt.phase)
            chase = 0.5 + 0.5 * math.sin(lt.y * 0.45 - t * 3.1 + lt.x * 0.12)
            comb = 0.62 * tw + 0.38 * chase
            power = comb * comb * (0.35 + 0.65 * comb)
            base_c = spec.light_colors[lt.color_idx]
            active_lights.append((lt, power, base_c))
            if power > 0.44:
                halo_str = (power - 0.44) * 1.25
                for hx, hy, dsq in lt.halo_cells:
                    falloff = halo_str * (0.65 if dsq <= 2 else 0.36)
                    prev = halo_glow.get((hx, hy))
                    if prev is None or falloff > prev[1]:
                        halo_glow[(hx, hy)] = (base_c, falloff)

        # Warm candle & lit ornament halos cast onto surrounding pine needles
        for d in cache.detailed_decor:
            if not d.halo_cells:
                continue
            dp = 0.5 + 0.5 * math.sin(t * 3.4 + d.phase)
            dcol = spec.star_ray if d.kind in ("candle", "bell") else spec.ornament_colors[d.color_idx]
            dstr = (0.55 + 0.45 * dp) if d.kind == "candle" else (0.30 + 0.35 * dp)
            for hx, hy, dsq in d.halo_cells:
                falloff = dstr * (0.58 if dsq <= 2 else (0.34 if dsq <= 4 else 0.20))
                prev = halo_glow.get((hx, hy))
                if prev is None or falloff > prev[1]:
                    halo_glow[(hx, hy)] = (dcol, falloff)

        for nc in cache.needles:
            ch = nc.glyph
            fg = nc.fg
            attrs = nc.attrs

            if nc.is_tip:
                breeze = math.sin(nc.y * 0.28 - t * 1.6 + nc.tip_phase)
                if breeze > 0.82:
                    ch = nc.alt_glyph
                    if attrs == 0:
                        attrs = 1
            glow_info = halo_glow.get((nc.x, nc.y))
            if glow_info is not None:
                gcol, gstr = glow_info
                fg = add_rgb(fg, gcol, gstr * 0.65)
                if ch in ("░", "▒") and gstr > 0.28:
                    ch = "░"
                    attrs = 2 if gstr < 0.48 else 0
                elif attrs == 2 and gstr > 0.38:
                    attrs = 0

            surf.set_glyph(nc.x, nc.y, ch, fg, attrs)

        # Layer 4: Shimmering diagonal tinsel & glowing beaded garlands
        for idx_tc, tc in enumerate(cache.tinsel):
            wave = 0.5 + 0.5 * math.sin(tc.u * 8.5 - t * 3.8 + tc.garland_idx * 2.1)
            fg = tinsel_lut[int(clamp(wave) * tinsel_max)]
            if idx_tc % 5 == 0 and wave > 0.62:
                # Glowing pearl/fairy bead woven along the tinsel strand
                bead_c = spec.light_colors[(idx_tc // 5 + tc.garland_idx) % len(spec.light_colors)]
                surf.set_glyph(tc.x, tc.y, "●" if wave < 0.85 else "✦", lerp_rgb(bead_c, spec.star_core, 0.35), 1)
                continue
            if wave > 0.88:
                ch = "✦"
                attrs = 1
            elif wave > 0.68:
                ch = "✧"
                attrs = 1
            elif wave > 0.36:
                ch = "≈"
                attrs = 0
            else:
                ch = "~" if (tc.x + tc.y) % 2 == 0 else "·"
                attrs = 2
            surf.set_glyph(tc.x, tc.y, ch, fg, attrs)

        # Layer 5: Glossy ornaments, multi-cell lighted decorations, fairy lights & bough icicles
        for orn in cache.ornaments:
            glint = 0.5 + 0.5 * math.sin(t * 2.1 + orn.phase)
            col = spec.ornament_colors[orn.color_idx]
            if glint > 0.88:
                surf.set_glyph(orn.x, orn.y, "✦" if (orn.x & 1) == 0 else "◎", add_rgb(col, (255, 255, 255), 0.42), 1)
            else:
                surf.set_glyph(orn.x, orn.y, orn.glyph, col, 1 if glint > 0.52 else 0)

        for d in cache.detailed_decor:
            _draw_detailed_decor(surf, d, spec, t)

        for lt, power, base_c in active_lights:
            if power > 0.76:
                ch = "✦" if (lt.x + lt.y) % 2 == 0 else "●"
                fg = lerp_rgb(base_c, (255, 252, 236), 0.45)
                attrs = 1
            elif power > 0.50:
                ch = "*" if (lt.x % 2 == 0) else "O"
                fg = base_c
                attrs = 1
            elif power > 0.24:
                ch = "o"
                fg = scale_rgb(base_c, 0.80)
                attrs = 0
            else:
                ch = "·"
                fg = scale_rgb(base_c, 0.54)
                attrs = 2
            surf.set_glyph(lt.x, lt.y, ch, fg, attrs)

        # Glistening crystal icicles hanging off scalloped outer bough tips
        for ic in cache.icicles:
            sh = 0.5 + 0.5 * math.sin(t * 2.6 + ic.phase)
            for d_i in range(ic.length):
                iy = ic.y + d_i
                is_tip = d_i == ic.length - 1
                if is_tip and sh > 0.76:
                    surf.set_glyph(ic.x, iy, "✧", snow_lut[snow_max], 1)
                else:
                    ch = "╷" if is_tip else "│"
                    surf.set_glyph(ic.x, iy, ch, snow_lut[int(snow_max * (0.65 + 0.35 * sh))], 0 if sh > 0.55 else 2)

        # Layer 6: Trunk, curved snowdrift, wrapped gifts, and 8-ray star topper
        for cell in cache.trunk_cells:
            surf.set_glyph(cell.x, cell.y, cell.glyph, cell.fg, cell.attrs)
        for cell in cache.snow_cells:
            surf.set_glyph(cell.x, cell.y, cell.glyph, cell.fg, cell.attrs)
        for gift in cache.gifts:
            _draw_gift(surf, gift, spec, t)
        _draw_star_topper(surf, cache.cx, cache.star_y, spec, t)

    return render


def main() -> None:
    """Launch the standalone Christmas tree ANSI animation."""
    run_standalone(create_renderer, TITLE, DESCRIPTION, PALETTES)
